//! Test helpers for building unsigned network graphs and comparing sync state.

use std::{collections::BTreeMap, sync::Arc};

use bitcoin::{
    Amount, TxOut,
    constants::ChainHash,
    secp256k1::{PublicKey, SecretKey},
};
use lexe_common::{secp256k1_ctx::SECP256K1, time::TimestampMs};
use lightning::{
    ln::{
        chan_utils,
        msgs::{
            LightningError, SocketAddress, UnsignedChannelAnnouncement,
            UnsignedChannelUpdate, UnsignedNodeAnnouncement,
        },
    },
    routing::{
        gossip::{
            ChannelInfo, NetworkGraph, NodeAlias, NodeAnnouncementInfo, NodeId,
        },
        utxo::{UtxoLookup, UtxoResult},
    },
    types::features::{ChannelFeatures, NodeFeatures},
    util::{
        ser::{LengthCalculatingWriter, MaybeReadable, Readable, ReadableArgs},
        wakers::Notifier,
    },
};

use super::{GraphUpdate, GraphUpdatesHeader};
use crate::{alias::NetworkGraphType, logger::LexeTracingLogger};

const NETWORK: bitcoin::Network = bitcoin::Network::Regtest;

pub fn new_graph() -> NetworkGraphType {
    NetworkGraph::new(NETWORK, LexeTracingLogger::new())
}

/// Round-trips `graph` through its routing-only snapshot encoding.
pub fn routing_only_snapshot(graph: &NetworkGraphType) -> NetworkGraphType {
    let mut len = LengthCalculatingWriter(0);
    graph.write_for_routing_only(&mut len).unwrap();
    let mut buf = Vec::with_capacity(len.0);
    graph.write_for_routing_only(&mut buf).unwrap();
    NetworkGraph::read(&mut buf.as_slice(), LexeTracingLogger::new()).unwrap()
}

/// Current unix timestamp in seconds (used for LDK gossip timestamps).
pub fn now_secs() -> u32 {
    u32::try_from(TimestampMs::now().to_secs()).unwrap()
}

pub fn node_pk(i: u8) -> PublicKey {
    let mut secret = [1; 32];
    secret[31] = i;
    let secret = SecretKey::from_slice(&secret).unwrap();
    PublicKey::from_secret_key(&SECP256K1, &secret)
}

pub fn node_id(i: u8) -> NodeId {
    NodeId::from_pubkey(&node_pk(i))
}

/// Adds an unchecked channel `scid` between nodes `a` and `b` (no UTXO lookup,
/// unknown capacity).
pub fn add_channel(
    graph: &NetworkGraphType,
    scid: u64,
    a: u8,
    b: u8,
    timestamp: u64,
) -> Result<(), LightningError> {
    graph.add_channel_from_partial_announcement(
        scid,
        None,
        timestamp,
        ChannelFeatures::empty(),
        node_id(a),
        node_id(b),
    )
}

/// Announces channel `scid` between nodes `a` and `b` with a verified
/// `capacity_sats` funding output.
pub fn announce_channel(
    graph: &NetworkGraphType,
    scid: u64,
    a: u8,
    b: u8,
    capacity_sats: u64,
) -> Result<(), LightningError> {
    let (pk_a, pk_b) = (node_pk(a), node_pk(b));
    let msg = UnsignedChannelAnnouncement {
        features: ChannelFeatures::empty(),
        chain_hash: ChainHash::using_genesis_block(NETWORK),
        short_channel_id: scid,
        node_id_1: NodeId::from_pubkey(&pk_a),
        node_id_2: NodeId::from_pubkey(&pk_b),
        bitcoin_key_1: NodeId::from_pubkey(&pk_a),
        bitcoin_key_2: NodeId::from_pubkey(&pk_b),
        excess_data: Vec::new(),
    };
    let funding_output = TxOut {
        value: Amount::from_sat(capacity_sats),
        script_pubkey: chan_utils::make_funding_redeemscript(&pk_a, &pk_b)
            .to_p2wsh(),
    };
    graph.update_channel_from_unsigned_announcement(
        &msg,
        &Some(FundingUtxo(funding_output)),
    )
}

/// Applies an unsigned channel update for `scid` (`direction`: 0 for node
/// 1 -> 2, 1 for node 2 -> 1).
pub fn update_channel(
    graph: &NetworkGraphType,
    scid: u64,
    direction: u8,
    timestamp: u32,
    fee_base_msat: u32,
) -> Result<(), LightningError> {
    let msg = UnsignedChannelUpdate {
        chain_hash: ChainHash::using_genesis_block(NETWORK),
        short_channel_id: scid,
        timestamp,
        message_flags: 1,
        channel_flags: direction,
        cltv_expiry_delta: 144,
        htlc_minimum_msat: 1,
        htlc_maximum_msat: 1_000_000,
        fee_base_msat,
        fee_proportional_millionths: 100,
        excess_data: Vec::new(),
    };
    graph.update_channel_unsigned(&msg).map(|_| ())
}

/// Applies an unsigned node announcement with a dummy address for node `i`.
/// The node must already have a channel in `graph`.
pub fn announce_node(
    graph: &NetworkGraphType,
    i: u8,
    timestamp: u32,
) -> Result<(), LightningError> {
    let msg = UnsignedNodeAnnouncement {
        features: NodeFeatures::empty(),
        timestamp,
        node_id: node_id(i),
        rgb: [i; 3],
        alias: NodeAlias([i; 32]),
        addresses: vec![SocketAddress::TcpIpV4 {
            addr: [127, 0, 0, i],
            port: 9735,
        }],
        excess_address_data: Vec::new(),
        excess_data: Vec::new(),
    };
    graph.update_node_from_unsigned_announcement(&msg)
}

/// Decodes a `graph_updates` body, panicking on decode errors or unknown
/// variants.
pub fn decode_body(mut body: &[u8]) -> (GraphUpdatesHeader, Vec<GraphUpdate>) {
    let header = Readable::read(&mut body).unwrap();
    let mut updates = Vec::new();
    while !body.is_empty() {
        let update = GraphUpdate::read(&mut body).unwrap().unwrap();
        updates.push(update);
    }
    (header, updates)
}

/// Asserts that `replica` matches `source`'s routing-only graph state.
pub fn assert_replicates(
    source: &NetworkGraphType,
    replica: &NetworkGraphType,
) {
    assert_eq!(RoutingView::new(source), RoutingView::new(replica));
}

// --- Types --- //

/// Comparable routing-only view of a network graph's channels and nodes.
#[derive(Debug, PartialEq)]
pub struct RoutingView {
    channels: BTreeMap<u64, ChannelInfo>,
    /// Each node's sorted SCIDs and announcement.
    nodes: BTreeMap<NodeId, (Vec<u64>, Option<NodeAnnouncementInfo>)>,
}

impl RoutingView {
    pub fn new(graph: &NetworkGraphType) -> Self {
        let graph = graph.read_only();
        let channels = graph
            .channels()
            .unordered_iter()
            .map(|(scid, info)| (*scid, info.to_routing_only()))
            .collect::<BTreeMap<_, _>>();
        let nodes = graph
            .nodes()
            .unordered_iter()
            .map(|(node_id, node)| {
                let mut scids = node.channels.clone();
                scids.sort_unstable();
                let info = node
                    .announcement_info
                    .as_ref()
                    .map(NodeAnnouncementInfo::to_routing_only);
                (*node_id, (scids, info))
            })
            .collect::<BTreeMap<_, _>>();
        Self { channels, nodes }
    }
}

/// Stub [`UtxoLookup`] returning a fixed funding output.
struct FundingUtxo(TxOut);

impl UtxoLookup for FundingUtxo {
    fn get_utxo(
        &self,
        _chain_hash: &ChainHash,
        _scid: u64,
        _notifier: Arc<Notifier>,
    ) -> UtxoResult {
        UtxoResult::Sync(Ok(self.0.clone()))
    }
}
