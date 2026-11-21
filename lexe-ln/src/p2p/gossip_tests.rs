//! Tests for LDK [`PeerManager`] gossip forwarding behavior.

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use bitcoin::{
    Network,
    constants::ChainHash,
    hashes::{Hash, sha256d},
    secp256k1::{Message, PublicKey, SecretKey, ecdsa::Signature},
};
use lexe_common::{
    api::user::NodePk, ln::addr::LxSocketAddress, secp256k1_ctx::SECP256K1,
};
use lexe_tokio::{notify, notify_once::NotifyOnce, task::LxTask};
use lightning::{
    ln::{
        msgs::{
            BaseMessageHandler, ChannelAnnouncement, ChannelUpdate, Init,
            LightningError, MessageSendEvent, NodeAnnouncement,
            QueryChannelRange, QueryShortChannelIds, ReplyChannelRange,
            ReplyShortChannelIdsEnd, RoutingMessageHandler, SocketAddress,
            UnsignedChannelAnnouncement, UnsignedChannelUpdate,
        },
        peer_handler::{
            ErroringMessageHandler, IgnoringMessageHandler, PeerHandleError,
            PeerManager,
        },
    },
    routing::{
        gossip::{NodeId, P2PGossipSync},
        utxo::UtxoLookup,
    },
    sign::{KeysManager, NodeSigner, Recipient},
    types::features::{ChannelFeatures, InitFeatures, NodeFeatures},
    util::ser::Writeable,
};

use super::{
    Connection, ConnectionTx, PeerManagerTrait, ldk_test::make_tcp_connection,
    spawn_inbound, spawn_process_events_task,
};
use crate::{
    alias::NetworkGraphType,
    graph_sync::test_utils,
    logger::{self, LexeTracingLogger},
};

/// Verifies that the LSP forwards both relayed and local gossip to peers that
/// advertise `gossip_queries`, and never forwards gossip to user nodes.
#[tokio::test]
async fn lsp_never_forwards_gossip_to_user_nodes() {
    const SCID: u64 = 42;

    logger::init_for_testing();
    let shutdown = NotifyOnce::new();

    let lsp = TestPeer::spawn(
        1,
        Arc::new(gossip_sync(test_utils::new_graph())),
        &shutdown,
    );
    // User node stub: ignores routing messages and doesn't advertise
    // `gossip_queries`.
    let user = GossipRecorder::new(IgnoringMessageHandler {});
    let user_peer = TestPeer::spawn(2, user.clone(), &shutdown);
    // External peer stub: runs `P2PGossipSync` and receives gossip from the
    // LSP.
    let control = GossipRecorder::new(gossip_sync(test_utils::new_graph()));
    let control_peer = TestPeer::spawn(3, control.clone(), &shutdown);
    connect(&user_peer, &lsp).await;
    connect(&control_peer, &lsp).await;

    // External peer that pushes a channel announcement + update to the LSP.
    let (announcement, update) = channel_gossip(SCID);
    let source_graph = test_utils::new_graph();
    source_graph
        .update_channel_from_announcement_no_lookup(&announcement)
        .unwrap();
    source_graph.update_channel(&update).unwrap();
    let source_handler = Arc::new(gossip_sync(source_graph));
    let source = TestPeer::spawn(4, source_handler, &shutdown);
    connect(&source, &lsp).await;

    // Also have the LSP broadcast its own node announcement.
    lsp.peer_manager
        .broadcast_node_announcement([0; 3], [0; 32], Vec::new());
    lsp.notify_process_events_task();

    let expected = [
        Gossip::ChannelAnnouncement(SCID),
        Gossip::ChannelUpdate(SCID),
        Gossip::NodeAnnouncement(NodeId::from_pubkey(&lsp.node_pk.0)),
    ];
    eventually(|| {
        let received = control.received();
        expected.iter().all(|gossip| received.contains(gossip))
    })
    .await;
    // The user node should not have received any gossip.
    assert_eq!(user.received(), []);

    shutdown.send();
}

// --- Helpers --- //

type GossipSync = P2PGossipSync<
    Arc<NetworkGraphType>,
    Arc<dyn UtxoLookup + Send + Sync>,
    LexeTracingLogger,
>;

fn gossip_sync(graph: NetworkGraphType) -> GossipSync {
    P2PGossipSync::new(Arc::new(graph), None, LexeTracingLogger::new())
}

/// Connects `a` to `b` and waits until both complete the handshake.
async fn connect(a: &TestPeer, b: &TestPeer) {
    let (tcp_a, tcp_b) = make_tcp_connection().await;
    let addr_b = LxSocketAddress::try_from(tcp_a.peer_addr().unwrap()).unwrap();
    let (_conn_tx_a, conn_a) =
        Connection::setup_outbound(a, tcp_a, addr_b, &b.node_pk);
    LxTask::spawn_unnamed(conn_a.run()).detach();
    spawn_inbound(b, tcp_b).detach();
    eventually(|| a.is_connected(&b.node_pk) && b.is_connected(&a.node_pk))
        .await;
}

async fn eventually(mut cond: impl FnMut() -> bool) {
    let poll = async {
        while !cond() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(10), poll)
        .await
        .expect("Timed out");
}

/// Builds a signed channel announcement and update between two test nodes.
fn channel_gossip(scid: u64) -> (ChannelAnnouncement, ChannelUpdate) {
    let chain_hash = ChainHash::using_genesis_block(Network::Regtest);

    // The nodes reuse their node keys as funding keys.
    let [key_1, key_2] =
        &[1, 2].map(|i| SecretKey::from_slice(&[i; 32]).unwrap());

    let contents = UnsignedChannelAnnouncement {
        features: ChannelFeatures::empty(),
        chain_hash,
        short_channel_id: scid,
        node_id_1: node_id(key_1),
        node_id_2: node_id(key_2),
        bitcoin_key_1: node_id(key_1),
        bitcoin_key_2: node_id(key_2),
        excess_data: Vec::new(),
    };
    let (sig_1, sig_2) = (sign(&contents, key_1), sign(&contents, key_2));
    let announcement = ChannelAnnouncement {
        node_signature_1: sig_1,
        node_signature_2: sig_2,
        bitcoin_signature_1: sig_1,
        bitcoin_signature_2: sig_2,
        contents,
    };

    // Direction 0 (node 1 -> node 2)
    let contents = UnsignedChannelUpdate {
        chain_hash,
        short_channel_id: scid,
        timestamp: test_utils::now_secs(),
        message_flags: 1,
        channel_flags: 0,
        cltv_expiry_delta: 144,
        htlc_minimum_msat: 1,
        htlc_maximum_msat: 1_000_000,
        fee_base_msat: 1000,
        fee_proportional_millionths: 100,
        excess_data: Vec::new(),
    };
    let update = ChannelUpdate {
        signature: sign(&contents, key_1),
        contents,
    };

    (announcement, update)
}

fn node_id(key: &SecretKey) -> NodeId {
    NodeId::from_pubkey(&PublicKey::from_secret_key(&SECP256K1, key))
}

fn sign(contents: &impl Writeable, key: &SecretKey) -> Signature {
    let hash = sha256d::Hash::hash(&contents.encode());
    SECP256K1.sign_ecdsa(&Message::from_digest(hash.to_byte_array()), key)
}

// --- Test peers --- //

/// Minimal LN peer that only handles gossip.
#[derive(Clone)]
struct TestPeer {
    node_pk: NodePk,
    peer_manager: Arc<TestPeerManager>,
    process_events_tx: notify::Sender,
}

type TestPeerManager = PeerManager<
    ConnectionTx,
    ErroringMessageHandler,
    Arc<dyn RoutingMessageHandler + Send + Sync>,
    IgnoringMessageHandler,
    LexeTracingLogger,
    IgnoringMessageHandler,
    Arc<KeysManager>,
    IgnoringMessageHandler,
>;

impl TestPeer {
    fn spawn(
        seed: u8,
        route_handler: Arc<dyn RoutingMessageHandler + Send + Sync>,
        shutdown: &NotifyOnce,
    ) -> Self {
        let node_signer = Arc::new(KeysManager::new(&[seed; 32], 0, 0, true));
        let node_pk = NodePk(node_signer.get_node_id(Recipient::Node).unwrap());
        let peer_manager = PeerManager::new_routing_only(
            route_handler,
            0,
            &[seed; 32],
            LexeTracingLogger::new(),
            node_signer,
        );
        let (process_events_tx, process_events_rx) = notify::channel();
        let peer = Self {
            node_pk,
            peer_manager: Arc::new(peer_manager),
            process_events_tx,
        };
        spawn_process_events_task(
            peer.clone(),
            process_events_rx,
            shutdown.clone(),
        )
        .detach();
        peer
    }
}

impl PeerManagerTrait for TestPeer {
    fn is_connected(&self, node_pk: &NodePk) -> bool {
        self.peer_manager.peer_by_node_id(&node_pk.0).is_some()
    }

    fn notify_process_events_task(&self) {
        self.process_events_tx.send();
    }

    fn new_outbound_connection(
        &self,
        node_pk: &NodePk,
        conn_tx: ConnectionTx,
        addr: Option<LxSocketAddress>,
    ) -> Result<Vec<u8>, PeerHandleError> {
        self.peer_manager.new_outbound_connection(
            node_pk.0,
            conn_tx,
            addr.map(SocketAddress::from),
        )
    }

    fn new_inbound_connection(
        &self,
        conn_tx: ConnectionTx,
        addr: Option<LxSocketAddress>,
    ) -> Result<(), PeerHandleError> {
        self.peer_manager
            .new_inbound_connection(conn_tx, addr.map(SocketAddress::from))
    }

    fn socket_disconnected(&self, conn_tx: &ConnectionTx) {
        self.peer_manager.socket_disconnected(conn_tx)
    }

    fn read_event(
        &self,
        conn_tx: &mut ConnectionTx,
        data: &[u8],
    ) -> Result<(), PeerHandleError> {
        self.peer_manager.read_event(conn_tx, data)
    }

    fn process_events(&self) {
        self.peer_manager.process_events()
    }

    fn write_buffer_space_avail(
        &self,
        conn_tx: &mut ConnectionTx,
    ) -> Result<(), PeerHandleError> {
        self.peer_manager.write_buffer_space_avail(conn_tx)
    }
}

/// Wraps a [`RoutingMessageHandler`] and records all incoming gossip messages.
struct GossipRecorder<RM> {
    inner: RM,
    received: Mutex<Vec<Gossip>>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum Gossip {
    ChannelAnnouncement(u64),
    ChannelUpdate(u64),
    NodeAnnouncement(NodeId),
}

impl<RM> GossipRecorder<RM> {
    fn new(inner: RM) -> Arc<Self> {
        Arc::new(Self {
            inner,
            received: Mutex::new(Vec::new()),
        })
    }

    fn received(&self) -> Vec<Gossip> {
        self.received.lock().unwrap().clone()
    }

    fn record(&self, gossip: Gossip) {
        self.received.lock().unwrap().push(gossip);
    }
}

#[rustfmt::skip]
impl<RM: BaseMessageHandler> BaseMessageHandler for GossipRecorder<RM> {
    fn get_and_clear_pending_msg_events(&self) -> Vec<MessageSendEvent> { self.inner.get_and_clear_pending_msg_events() }
    fn peer_disconnected(&self, their_node_id: PublicKey) { self.inner.peer_disconnected(their_node_id) }
    fn provided_node_features(&self) -> NodeFeatures { self.inner.provided_node_features() }
    fn provided_init_features(&self, their_node_id: PublicKey) -> InitFeatures { self.inner.provided_init_features(their_node_id) }
    fn peer_connected(&self, their_node_id: PublicKey, msg: &Init, inbound: bool) -> Result<(), ()> { self.inner.peer_connected(their_node_id, msg, inbound) }
}

#[rustfmt::skip]
impl<RM: RoutingMessageHandler> RoutingMessageHandler for GossipRecorder<RM> {
    fn handle_node_announcement(&self, their_node_id: Option<PublicKey>, msg: &NodeAnnouncement) -> Result<bool, LightningError> {
        self.record(Gossip::NodeAnnouncement(msg.contents.node_id));
        self.inner.handle_node_announcement(their_node_id, msg)
    }
    fn handle_channel_announcement(&self, their_node_id: Option<PublicKey>, msg: &ChannelAnnouncement) -> Result<bool, LightningError> {
        self.record(Gossip::ChannelAnnouncement(msg.contents.short_channel_id));
        self.inner.handle_channel_announcement(their_node_id, msg)
    }
    fn handle_channel_update(&self, their_node_id: Option<PublicKey>, msg: &ChannelUpdate) -> Result<Option<(NodeId, NodeId)>, LightningError> {
        self.record(Gossip::ChannelUpdate(msg.contents.short_channel_id));
        self.inner.handle_channel_update(their_node_id, msg)
    }
    fn get_next_channel_announcement(&self, starting_point: u64) -> Option<(ChannelAnnouncement, Option<ChannelUpdate>, Option<ChannelUpdate>)> { self.inner.get_next_channel_announcement(starting_point) }
    fn get_next_node_announcement(&self, starting_point: Option<&NodeId>) -> Option<NodeAnnouncement> { self.inner.get_next_node_announcement(starting_point) }
    fn handle_reply_channel_range(&self, their_node_id: PublicKey, msg: ReplyChannelRange) -> Result<(), LightningError> { self.inner.handle_reply_channel_range(their_node_id, msg) }
    fn handle_reply_short_channel_ids_end(&self, their_node_id: PublicKey, msg: ReplyShortChannelIdsEnd) -> Result<(), LightningError> { self.inner.handle_reply_short_channel_ids_end(their_node_id, msg) }
    fn handle_query_channel_range(&self, their_node_id: PublicKey, msg: QueryChannelRange) -> Result<(), LightningError> { self.inner.handle_query_channel_range(their_node_id, msg) }
    fn handle_query_short_channel_ids(&self, their_node_id: PublicKey, msg: QueryShortChannelIds) -> Result<(), LightningError> { self.inner.handle_query_short_channel_ids(their_node_id, msg) }
    fn processing_queue_high(&self) -> bool { self.inner.processing_queue_high() }
}
