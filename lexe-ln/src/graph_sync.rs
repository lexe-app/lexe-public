//! Wire format for `GET /node/v1/graph_updates`, used by meganodes to keep
//! their network graph in sync with the LSP.
//!
//! A response body consists of a [`GraphUpdatesHeader`] followed by zero or
//! more [`GraphUpdate`] records until EOF. Each record carries the full
//! routing state of one channel or node, making updates idempotent. Applying a
//! channel can insert its endpoint nodes without announcements, so channel
//! updates are written before node updates.
//!
//! All records use LDK TLV encoding. Future versions must only add odd TLV
//! types and odd variant IDs so older meganodes can skip unknown fields and
//! variants.
//!
//! [`GraphUpdatesHeader`]: crate::graph_sync::GraphUpdatesHeader
//! [`GraphUpdate`]: crate::graph_sync::GraphUpdate

// LDK's TLV serialization macros drop non-`Drop` values.
#![allow(clippy::drop_non_drop)]

use lightning::{
    impl_writeable_tlv_based, impl_writeable_tlv_based_enum_upgradable, io,
    ln::msgs::DecodeError,
    routing::gossip::{
        ChannelInfo, NodeAnnouncementInfo, NodeId, ReadOnlyNetworkGraph,
    },
    util::ser::{
        LengthCalculatingWriter, MaybeReadable, Readable, Writeable, Writer,
    },
};

use crate::alias::NetworkGraphType;

/// Test helpers for building unsigned network graphs and comparing sync state.
#[cfg(any(test, feature = "test-utils"))]
pub mod test_utils;

// --- Public API --- //

/// Serializes `header` followed by the current routing state for `channels`
/// and `nodes`.
pub fn render(
    header: &GraphUpdatesHeader,
    graph: &ReadOnlyNetworkGraph<'_>,
    channels: impl Iterator<Item = u64> + Clone,
    nodes: impl Iterator<Item = NodeId> + Clone,
) -> Vec<u8> {
    // Pre-compute the exact buffer size (same two-pass pattern as
    // `Writeable::encode`).
    let mut len = LengthCalculatingWriter(0);
    helpers::write_body(
        &mut len,
        header,
        graph,
        channels.clone(),
        nodes.clone(),
    )
    .expect("Calculating length shouldn't fail");
    let mut buf = Vec::with_capacity(len.0);
    helpers::write_body(&mut buf, header, graph, channels, nodes)
        .expect("Serializing into in-memory buf shouldn't fail");
    buf
}

/// Decodes a `graph_updates` body and applies its updates to `graph`,
/// returning the header and the number of updates applied.
///
/// Updates are applied as they are decoded, so earlier records remain applied
/// if decoding fails partway through.
pub fn apply_updates(
    graph: &NetworkGraphType,
    mut body: &[u8],
) -> Result<(GraphUpdatesHeader, usize), DecodeError> {
    let header: GraphUpdatesHeader = Readable::read(&mut body)?;
    let mut num_applied: usize = 0;
    while !body.is_empty() {
        // Skip unknown odd-typed variants from newer LSP versions.
        if let Some(update) = GraphUpdate::read(&mut body)? {
            update.apply(graph);
            num_applied = num_applied.saturating_add(1);
        }
    }
    Ok((header, num_applied))
}

// --- Wire types --- //

/// Header at the start of a `graph_updates` response body.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GraphUpdatesHeader {
    /// Timestamp (unix ms) when the LSP rendered this response. Includes all
    /// graph changes up to this point.
    pub generated_at_ms: u64,
    /// Start of the covered window (unix ms). Includes all graph changes from
    /// this timestamp through `generated_at_ms`.
    pub covered_since_ms: u64,
}

impl_writeable_tlv_based!(GraphUpdatesHeader, {
    (0, generated_at_ms, required),
    (2, covered_since_ms, required),
});

/// Routing-only snapshot of a single channel or node in the LSP's graph.
#[allow(clippy::large_enum_variant)] // Streamed one record at a time
#[derive(Clone, Debug, PartialEq)]
pub enum GraphUpdate {
    Channel {
        scid: u64,
        /// `None` if the channel was removed from the graph.
        info: Option<ChannelInfo>,
    },
    Node {
        node_id: NodeId,
        /// `None` if the node has no announcement. Nodes are removed when
        /// their last channel is removed, so removed nodes have no
        /// update.
        info: Option<NodeAnnouncementInfo>,
    },
}

impl_writeable_tlv_based_enum_upgradable!(GraphUpdate,
    (0, Channel) => {
        (0, scid, required),
        (1, info, option),
    },
    (2, Node) => {
        (0, node_id, required),
        (1, info, option),
    },
);

impl GraphUpdate {
    fn apply(self, graph: &NetworkGraphType) {
        match self {
            Self::Channel {
                scid,
                info: Some(info),
            } => graph.set_channel(scid, info),
            Self::Channel { scid, info: None } =>
                graph.channel_failed_permanent(scid),
            Self::Node { node_id, info } =>
                graph.set_node_announcement(&node_id, info),
        }
    }
}

mod helpers {
    use super::*;

    pub(super) fn write_body<W: Writer>(
        writer: &mut W,
        header: &GraphUpdatesHeader,
        graph: &ReadOnlyNetworkGraph<'_>,
        channels: impl Iterator<Item = u64>,
        nodes: impl Iterator<Item = NodeId>,
    ) -> Result<(), io::Error> {
        header.write(writer)?;
        for scid in channels {
            let info = graph.channel(scid).map(ChannelInfo::to_routing_only);
            GraphUpdate::Channel { scid, info }.write(writer)?;
        }
        for node_id in nodes {
            let Some(node) = graph.node(&node_id) else {
                continue;
            };
            let info = node
                .announcement_info
                .as_ref()
                .map(NodeAnnouncementInfo::to_routing_only);
            GraphUpdate::Node { node_id, info }.write(writer)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod test {
    use lexe_hex::hex;
    use lightning::routing::gossip::GraphChanges;

    use super::*;

    const HEADER: GraphUpdatesHeader = GraphUpdatesHeader {
        generated_at_ms: 1_763_600_000_000,
        covered_since_ms: 1_763_599_910_000,
    };

    /// Golden wire-format test to catch accidental breaking changes.
    #[test]
    fn wire_format_golden() {
        // BigSize length, then TLVs 0 and 2 with 8-byte values
        let header_hex = "14\
            00080000019a9ec06400\
            02080000019a9ebf0470";
        assert_eq!(hex::encode(&HEADER.encode()), header_hex);

        // Variant id 0, BigSize length, then TLV 0 with an 8-byte value
        let removed_channel = GraphUpdate::Channel {
            scid: 42,
            info: None,
        };
        let removed_channel_hex = "000a0008000000000000002a";
        assert_eq!(hex::encode(&removed_channel.encode()), removed_channel_hex);

        // Variant id 2, BigSize length, then TLV 0 with a 33-byte node id
        let unannounced_node = GraphUpdate::Node {
            node_id: test_utils::node_id(1),
            info: None,
        };
        let node_id_hex = hex::encode(test_utils::node_id(1).as_slice());
        let unannounced_node_hex = format!("02230021{node_id_hex}");
        assert_eq!(
            hex::encode(&unannounced_node.encode()),
            unannounced_node_hex
        );

        // TLV 1 embeds LDK's record encoding. If an LDK fork update changes
        // these bytes, verify older meganodes can still decode them.
        let channel_hex = "00aa0008000000000000002a019e9d00020000010800000000\
            6b01093e0221031b84c5567b126440995d3ed5aaba0565d71e1834604819ff9c17\
            f5e9d5dd078f0436363400046b01093e0201010402009006080000000000000001\
            08090900000000000f42400a0d0c0004000003e80204000000640c0100062103c0\
            50c3f0b8d45b9e093a91cb96d097b24100e66585d0d8561e01c1231837493f0801\
            000a090900000000000027100c0100";
        let node_hex = "02590021031b84c5567b126440995d3ed5aaba0565d71e18346048\
            19ff9c17f5e9d5dd078f0134330002000002046b01093e04030101010620010101\
            01010101010101010101010101010101010101010101010101010101010a00";
        let decode = |update_hex: &str| -> GraphUpdate {
            let bytes = hex::decode(update_hex).unwrap();
            let update =
                GraphUpdate::read(&mut bytes.as_slice()).unwrap().unwrap();
            assert_eq!(hex::encode(&update.encode()), update_hex);
            update
        };
        let last_update = 1_795_230_014;

        let GraphUpdate::Channel {
            scid: 42,
            info: Some(channel),
        } = decode(channel_hex)
        else {
            panic!("Expected a present channel 42");
        };
        assert_eq!(channel.node_one, test_utils::node_id(1));
        assert_eq!(channel.node_two, test_utils::node_id(2));
        assert_eq!(channel.capacity_sats, Some(10_000));
        assert!(channel.two_to_one.is_none());
        let one_to_two = channel.one_to_two.unwrap();
        assert_eq!(one_to_two.last_update, last_update);
        assert_eq!(one_to_two.fees.base_msat, 1000);
        assert_eq!(one_to_two.fees.proportional_millionths, 100);
        assert_eq!(one_to_two.cltv_expiry_delta, 144);
        assert_eq!(one_to_two.htlc_minimum_msat, 1);
        assert_eq!(one_to_two.htlc_maximum_msat, 1_000_000);
        assert!(one_to_two.enabled);

        let GraphUpdate::Node {
            node_id: id,
            info: Some(NodeAnnouncementInfo::Local(node)),
        } = decode(node_hex)
        else {
            panic!("Expected a present node");
        };
        assert_eq!(id, test_utils::node_id(1));
        assert_eq!(node.last_update, last_update);
        assert_eq!(node.rgb, [1; 3]);
        assert_eq!(node.alias.0, [1; 32]);
        assert!(node.addresses.is_empty());
    }

    /// Verifies that older meganodes ignore unknown odd TLV types and variant
    /// IDs, and reject unknown even ones or truncated input.
    #[test]
    fn forward_compat() {
        struct HeaderV2 {
            generated_at_ms: u64,
            covered_since_ms: u64,
            new_field: u64,
        }
        impl_writeable_tlv_based!(HeaderV2, {
            (0, generated_at_ms, required),
            (2, covered_since_ms, required),
            (3, new_field, required),
        });

        #[allow(clippy::large_enum_variant)]
        enum UpdateV2 {
            Channel {
                scid: u64,
                info: Option<ChannelInfo>,
                new_field: u64,
            },
            New {
                new_field: u64,
            },
        }
        impl_writeable_tlv_based_enum_upgradable!(UpdateV2,
            (0, Channel) => {
                (0, scid, required),
                (1, info, option),
                (3, new_field, required),
            },
            (3, New) => {
                (0, new_field, required),
            },
        );

        let source = test_utils::new_graph();
        test_utils::announce_channel(&source, 1, 1, 2, 10_000).unwrap();
        test_utils::announce_node(&source, 1, test_utils::now_secs()).unwrap();
        let info = source.read_only().channel(1).unwrap().to_routing_only();
        let node_info = source
            .read_only()
            .node(&test_utils::node_id(1))
            .unwrap()
            .announcement_info
            .as_ref()
            .map(NodeAnnouncementInfo::to_routing_only);

        let header = HeaderV2 {
            generated_at_ms: HEADER.generated_at_ms,
            covered_since_ms: HEADER.covered_since_ms,
            new_field: 7,
        };
        let channel = UpdateV2::Channel {
            scid: 1,
            info: Some(info),
            new_field: 7,
        };
        let new_kind = UpdateV2::New { new_field: 7 };
        let node = GraphUpdate::Node {
            node_id: test_utils::node_id(1),
            info: node_info,
        };

        let mut body = header.encode();
        body.extend(channel.encode());
        body.extend(new_kind.encode());
        body.extend(node.encode());

        let replica = test_utils::new_graph();
        let (header, num_applied) = apply_updates(&replica, &body).unwrap();
        assert_eq!(header, HEADER);
        assert_eq!(num_applied, 2);
        test_utils::assert_replicates(&source, &replica);

        // Channel 2 with an unknown even TLV type 4
        let unknown_even_type = "000c000800000000000000020400";
        // An unknown even variant id 4
        let unknown_even_id = "04020000";
        for update_hex in [unknown_even_type, unknown_even_id] {
            let mut body = HEADER.encode();
            body.extend(hex::decode(update_hex).unwrap());
            assert_eq!(
                apply_updates(&replica, &body),
                Err(DecodeError::UnknownRequiredFeature),
            );
        }

        let truncated = &body[..body.len() - 1];
        assert!(apply_updates(&replica, truncated).is_err());
    }

    #[test]
    fn render_current_state() {
        let graph = test_utils::new_graph();
        test_utils::announce_channel(&graph, 1, 1, 2, 10_000).unwrap();
        test_utils::update_channel(&graph, 1, 0, test_utils::now_secs(), 1000)
            .unwrap();
        test_utils::announce_node(&graph, 1, test_utils::now_secs()).unwrap();

        let ro_graph = graph.read_only();
        let channels = [1, 2]; // 2 doesn't exist
        let nodes = [
            test_utils::node_id(1),
            test_utils::node_id(2),
            test_utils::node_id(3), // 3 doesn't exist
        ];
        let body =
            render(&HEADER, &ro_graph, channels.into_iter(), nodes.into_iter());
        assert_eq!(body.len(), body.capacity());

        let channel = ro_graph.channel(1).unwrap();
        let node = ro_graph.node(&test_utils::node_id(1)).unwrap();
        let node_info = node.announcement_info.as_ref().unwrap();
        assert!(!node_info.addresses().is_empty());
        let expected = vec![
            GraphUpdate::Channel {
                scid: 1,
                info: Some(channel.to_routing_only()),
            },
            GraphUpdate::Channel {
                scid: 2,
                info: None,
            },
            GraphUpdate::Node {
                node_id: test_utils::node_id(1),
                info: Some(node_info.to_routing_only()),
            },
            GraphUpdate::Node {
                node_id: test_utils::node_id(2),
                info: None,
            },
        ];
        assert_eq!(test_utils::decode_body(&body), (HEADER, expected));
    }

    #[test]
    fn apply_replicates_changes() {
        let mut lsp = test_utils::new_graph();
        lsp.enable_change_tracking();
        let now = test_utils::now_secs();
        test_utils::announce_channel(&lsp, 1, 1, 2, 10_000).unwrap();
        test_utils::update_channel(&lsp, 1, 0, now - 100, 1000).unwrap();
        test_utils::announce_node(&lsp, 1, now - 100).unwrap();
        test_utils::announce_channel(&lsp, 2, 2, 3, 10_000).unwrap();
        test_utils::announce_node(&lsp, 3, now - 100).unwrap();

        let mut meganode = test_utils::routing_only_snapshot(&lsp);
        meganode.enable_change_tracking();
        lsp.drain_changes();

        // Apply updates in both directions, a node announcement, an unchecked
        // channel, and a channel removal whose endpoints still have other
        // channels.
        test_utils::update_channel(&lsp, 1, 1, now - 50, 2000).unwrap();
        test_utils::update_channel(&lsp, 1, 0, now - 50, 1500).unwrap();
        test_utils::announce_node(&lsp, 2, now - 50).unwrap();
        test_utils::add_channel(&lsp, 3, 3, 4, u64::from(now)).unwrap();
        lsp.channel_failed_permanent(2);
        apply_updates(&meganode, &render_changes(&lsp)).unwrap();
        test_utils::assert_replicates(&lsp, &meganode);

        // Re-announce channel 1 on different endpoints (as in a reorg): node 2
        // loses its last channel and is removed, and node 1 loses its
        // announcement.
        test_utils::announce_channel(&lsp, 1, 1, 5, 20_000).unwrap();
        assert!(lsp.read_only().node(&test_utils::node_id(2)).is_none());
        let node_1 = lsp
            .read_only()
            .node(&test_utils::node_id(1))
            .cloned()
            .unwrap();
        assert!(node_1.announcement_info.is_none());
        // Replace an unchecked channel once its capacity is verified.
        test_utils::announce_channel(&lsp, 3, 3, 4, 30_000).unwrap();
        // Fail all channels of a node.
        lsp.node_failed_permanent(&test_utils::node_pk(3));
        let body = render_changes(&lsp);
        apply_updates(&meganode, &body).unwrap();
        test_utils::assert_replicates(&lsp, &meganode);

        // Re-applying the same update body is a no-op.
        meganode.drain_changes();
        apply_updates(&meganode, &body).unwrap();
        assert_eq!(meganode.drain_changes(), GraphChanges::default());
    }

    // --- Helpers --- //

    /// Drains and renders all pending changes from `graph`.
    fn render_changes(graph: &NetworkGraphType) -> Vec<u8> {
        let GraphChanges { channels, nodes } = graph.drain_changes();
        let graph = graph.read_only();
        render(
            &HEADER,
            &graph,
            channels.iter().copied(),
            nodes.iter().copied(),
        )
    }
}
