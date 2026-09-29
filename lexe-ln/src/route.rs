//! Payment routing.

use std::{
    cmp::{max, min},
    fmt,
    sync::{Arc, Mutex},
};

use anyhow::{Context, anyhow, ensure};
use bitcoin::secp256k1;
use cfg_if::cfg_if;
use lexe_api::{
    cli::LspInfo,
    types::{bolt12_invoice::Bolt12Invoice, invoice::Invoice},
};
use lexe_common::{
    api::user::{NodePk, Scid},
    constants::{
        DEFAULT_ROUTING_FEE_LIMIT_BASE_MSAT, DEFAULT_ROUTING_FEE_LIMIT_PROP,
    },
    ln::{amount::Amount, fees::FirstHopFeePolicy},
    rng::SysRngDerefHack,
    time::DisplayMs,
};
use lexe_logger::debug_panic_release_log;
use lexe_std::const_assert;
use lightning::{
    blinded_path::payment::{
        BlindedPaymentPath, ForwardTlvs, PaymentConstraints,
        PaymentForwardNode, PaymentRelay, ReceiveTlvs,
    },
    ln::{
        channel_state::ChannelDetails, outbound_payment::RecipientOnionFields,
    },
    routing::{
        router::{
            BlindedTail, DefaultRouter, InFlightHtlcs,
            MAX_PATH_LENGTH_ESTIMATE, Path, Payee, PaymentParameters, Route,
            RouteParameters, RouteParametersConfig, Router,
        },
        scoring::ProbabilisticScoringFeeParameters,
    },
    sign::ReceiveAuthKey,
    types::features::BlindedHopFeatures,
    util::hash_tables::new_hash_map,
};
use lightning_invoice::{
    DEFAULT_MIN_FINAL_CLTV_EXPIRY_DELTA, RouteHint, RouteHintHop, RoutingFees,
};
use tracing::{debug, info};

use crate::{
    alias::NetworkGraphType,
    logger::LexeTracingLogger,
    scorer::LexeScorer,
    traits::{LexeChannelManager, LexePersister},
};

/// The default LDK [`Router`] impl with concrete Lexe types filled in.
type DefaultRouterType = DefaultRouter<
    Arc<NetworkGraphType>,
    LexeTracingLogger,
    SysRngDerefHack,
    Arc<Mutex<LexeScorer>>,
    ProbabilisticScoringFeeParameters,
    LexeScorer,
>;

/// The Lexe payment [`Router`] impl for both the Lexe LSP and our user nodes.
///
/// Ideally these variants would be separated into different impls, but the
/// resulting generics hell is absolutely not worth it.
pub enum LexeRouter {
    Node {
        default_router: DefaultRouterType,
        lsp_info: LspInfo,
        intercept_scids: Vec<Scid>,
    },
    Lsp {
        default_router: DefaultRouterType,
    },
}

impl LexeRouter {
    /// Create a new [`LexeRouter`] for user nodes.
    pub fn new_user_node(
        network_graph: Arc<NetworkGraphType>,
        logger: LexeTracingLogger,
        scorer: Arc<Mutex<LexeScorer>>,
        lsp_info: LspInfo,
        intercept_scids: Vec<Scid>,
    ) -> Self {
        let default_router = DefaultRouter::new(
            network_graph,
            logger,
            SysRngDerefHack::new(),
            scorer,
            Self::payment_scoring_fee_params(),
        );
        Self::Node {
            default_router,
            lsp_info,
            intercept_scids,
        }
    }

    /// Create a new [`LexeRouter`] for the LSP's normal payment routing.
    pub fn new_lsp(
        network_graph: Arc<NetworkGraphType>,
        logger: LexeTracingLogger,
        scorer: Arc<Mutex<LexeScorer>>,
    ) -> Self {
        let default_router = DefaultRouter::new(
            network_graph,
            logger,
            SysRngDerefHack::new(),
            scorer,
            Self::payment_scoring_fee_params(),
        );
        Self::Lsp { default_router }
    }

    /// Create a new [`LexeRouter`] for the LSP's background payment prober.
    pub fn new_lsp_prober(
        network_graph: Arc<NetworkGraphType>,
        logger: LexeTracingLogger,
        scorer: Arc<Mutex<LexeScorer>>,
    ) -> Self {
        let default_router = DefaultRouter::new(
            network_graph,
            logger,
            SysRngDerefHack::new(),
            scorer,
            Self::prober_scoring_fee_params(),
        );
        Self::Lsp { default_router }
    }

    /// Route scoring parameters for normal user node and LSP payment routing.
    //
    // ## Scoring primer
    //
    // LDK routing looks for lowest "cost" path; both the actual, total
    // forwarding fee cost plus a synthetic cost, denominated in msats:
    //
    // ```
    // cost := ∑_hop (fee_hop + B(amount) + H(amount)*-log10(p_hop) + other)
    //       = fee_route + n*B(amount) + H(amount)*-log10(p_route)
    //
    // - n := number of hops
    // - p_route := Π_hop p_hop, the estimated success probability for the whole
    //   route
    // - other=0, for normal payment routing
    // ```
    //
    // Compactly, the two synthetic costs are:
    //
    // ```
    // B(amount) := cost of an additional hop
    //            = base_penalty_msat
    //              + (base_penalty_amount_multiplier_msat * amount / 2^30)
    // H(amount) := cost of one reduced decimal order of success probability
    //            = historical_liquidity_penalty_multiplier_msat
    //              + (historical_liquidity_penalty_amount_multiplier_msat * amount / 2^20)
    // ```
    //
    // The `B(amount)` and `H(amount)` synthetic costs allow us to bias routing
    // away from purely greedy min-fee routes and towards shorter paths and/or
    // more reliable hops. Since most channels have proportional fees, the
    // synthetic costs also have to scale with the payment amount.
    //
    // `B(amount)` is the base price per hop. Each additional hop always adds
    // some amount of reliability risk and latency. A larger `B(amount)` encodes
    // our preference to pay for shorter paths, which tend to be more reliable.
    //
    // `H(amount)` is the price of uncertainty or bad historical liquidity. LDK
    // estimates the success probability of each hop, `p_hop`, then charges
    // `H(amount) * -log10(p_hop)` for that hop. A larger `H(amount)` encodes
    // our preference to pay more for a route with good historical liquidity.
    //
    // Here are some concrete numbers for the `-log10(p)` term above:
    //
    // ```
    // p = 97.5% -> -log10(p) = 0.01
    // p = 80.0% -> -log10(p) = 0.10
    // p = 10.0% -> -log10(p) = 1.00
    // ```
    //
    // ## Overall approach
    //
    // User payments can pay more than LDK defaults for route reliability.
    // However, the synthetic score should not dominate so much that it chooses
    // bizarre routes or pays an excessive amount in fees.
    //
    // We set `B(amount) / H(amount) = 1/16`. This means an extra hop needs to
    // improve route success by `10^(1/16) - 1 = 15.5%` to be worth it. A route
    // that is 2x more likely to succeed can be up to `0.301*H(amount)` more
    // expensive (`0.301 = log10(2)`).
    //
    // ## Extra
    //
    // ```
    // network stats (2026-06-05):
    //   mean  0.08% + 0.8 sat
    //    P50  0.01% + 0.1 sat
    //
    // nodes (P50):
    //  Block  0.07% + 0.3 sat
    //  ACINQ  0.35% + 1.0 sat
    // Megali  0.16%
    //  LNBiG  0.01% + 1.0 sat
    // 100%Up  0.03% + 1.0 sat
    // Coindu  0.02% + 1.0 sat
    //  1sats  0.03% + 0.0 sat
    //  BitGo  0.02% + 1.0 sat
    //   LOOP  0.15% + 0.5 sat
    // Deenmo  0.02% + 0.1 sat
    // satsqu  0.01% + 1.0 sat
    // ```
    fn payment_scoring_fee_params() -> ProbabilisticScoringFeeParameters {
        ProbabilisticScoringFeeParameters {
            // Total penalties for a 1k sat payment over 5 hops:
            // @ 99% per hop ≈ 5 * ((2 + 0.3) + (0.14 + 0.02)) = 13 sat
            // @ 75% per hop ≈ 5 * ((2 + 0.3) + (4 + 0.6)) = 35 sat
            //
            // Total penalties for a 100k sat payment over 5 hops:
            // @ 99% per hop ≈ 5 * ((2 + 30) + (0.14 + 2)) = 170 sat
            // @ 75% per hop ≈ 5 * ((2 + 30) + (4 + 60)) = 478 sat
            //
            // Total penalties for a 1M sat payment over 5 hops:
            // @ 99% per hop ≈ 5 * ((2 + 298) + (0.14 + 21)) = 1605 sat
            // @ 75% per hop ≈ 5 * ((2 + 298) + (4 + 596)) = 4500 sat

            // External LN routing fees are currently negligible compared to
            // Lexe's 0.5% fee. We're willing to pay more routing fees in
            // exchange for higher success probability. We'll increase these
            // penalties to encourage shorter routes over channels with good
            // liquidity.
            //
            // The base penalty makes the router more willing to pay to avoid
            // extra hops, especially for larger payments.
            //
            // We're willing to pay a flat ~2 sat penalty per hop.
            //
            // LDK default: 1_024 msat
            base_penalty_msat: 2_048,
            // We're willing to pay a ~300 sat penalty per 1M sats sent, per
            // hop. (~0.3 sat per 1k sats sent, per hop)
            //
            // ≈ 300 sat penalty per hop @ 1M sats sent
            //
            // LDK default: 131_072 msat
            base_penalty_amount_multiplier_msat: 320_000,

            // Make historical scorer evidence matter more when choosing between
            // cheap but failure-prone channels and more expensive channels with
            // better liquidity.
            //
            // This is `base_penalty_msat * 16`.
            //
            // We're willing to pay a flat:
            // - ~33 sat penalty for a 10% success hop
            // - ~4 sat penalty for a 75% success hop
            // - ~0.14 sat penalty for a 99% success hop
            //
            // You can think of this value as a multiple of `base_penalty_msat`.
            // The multiple encodes when we equally prefer two high probability
            // hops over one lower probability hop (independent of amount). The
            // greater the multiple, the more we'll prefer longer but more
            // reliable paths over just shorter paths.
            //
            // For example, two 93% hops ≈ one 75% hop:
            //
            // multiple = 1/log10(p_2^2 / p_1)
            //          = 1/log10(0.93^2 / 0.75)
            //          ≈ 16
            //
            // Or two 80% hops ≈ one 50% hop.
            //
            // LDK default: 10_000 msat
            historical_liquidity_penalty_multiplier_msat: 32_768,
            // This is `base_penalty_amount_multiplier_msat * 16 / 1024`.
            //
            // We're willing to pay an amount-variable:
            // - 4.8 sat penalty per 1024 sats sent for a 10% success hop
            // - 0.6 sat penalty per 1024 sats sent for a 75% success hop
            // - 0.02 sat penalty per 1024 sats sent for a 99% success hop
            //
            // ≈ 596 sat @ 1M sent, 75% success
            // ≈ 21 sat @ 1M sent, 99% success
            //
            // LDK default: 1_250 msat
            historical_liquidity_penalty_amount_multiplier_msat: 5_000,

            // This param penalizes channels with
            // `htlc_maximum_msat >= channel_capacity/2`. Apparently a low
            // `htlc_maximum_msat` "makes balance discovery attacks harder to
            // execute" and a non-zero value encourages a low HTLC max. I would
            // rather have more reliable payments though.
            //
            // LDK default: 250 msat
            anti_probing_penalty_msat: 0,

            // LDK defaults. Leave the liquidity penalty model disabled.
            linear_success_probability: false,
            liquidity_penalty_amount_multiplier_msat: 0,
            liquidity_penalty_multiplier_msat: 0,
            manual_node_penalties: new_hash_map(),
            probing_diversity_penalty_msat: 0,
            #[allow(clippy::inconsistent_digit_grouping)]
            considered_impossible_penalty_msat: 1_0000_0000_000, // 1 BTC
        }
    }

    /// Route scoring parameters for the LSP's background prober.
    fn prober_scoring_fee_params() -> ProbabilisticScoringFeeParameters {
        ProbabilisticScoringFeeParameters {
            // Encourage probing stale channels. We're willing to "pay" ~264
            // sats for a hop we just probed. Then penalty decays quadratically
            // over 24h.
            //
            // LDK default: 0 msat
            probing_diversity_penalty_msat: 264_576,

            ..Self::payment_scoring_fee_params()
        }
    }

    fn default_router(&self) -> &DefaultRouterType {
        match self {
            LexeRouter::Node { default_router, .. } => default_router,
            LexeRouter::Lsp { default_router } => default_router,
        }
    }
}

impl Router for LexeRouter {
    // Finds a `Route` for a payment between the given `payer` and a payee (in
    // the `RouteParameters`).
    fn find_route(
        &self,
        payer: &secp256k1::PublicKey,
        route_params: &RouteParameters,
        first_hops: Option<&[&ChannelDetails]>,
        inflight_htlcs: InFlightHtlcs,
    ) -> Result<Route, &'static str> {
        // Just delegate to the default LDK impl.
        Router::find_route(
            self.default_router(),
            payer,
            route_params,
            first_hops,
            inflight_htlcs,
        )
    }

    // Create a blinded _payment_ path back to us with payment forwarding info
    // for the payer to route with. This is roughly analogous to a BOLT11
    // invoice route hint.
    fn create_blinded_payment_paths<
        T: secp256k1::Signing + secp256k1::Verification,
    >(
        &self,
        recipient: secp256k1::PublicKey,
        receive_key: ReceiveAuthKey,
        first_hops: Vec<ChannelDetails>,
        tlvs: ReceiveTlvs,
        _amount_msats: Option<u64>,
        secp_ctx: &secp256k1::Secp256k1<T>,
    ) -> Result<Vec<BlindedPaymentPath>, ()> {
        let result = match self {
            // Node => create a blinded path from LSP -> Node, that includes
            // - our node's magic intercept SCID
            // - the LSP's payment forwarding info
            Self::Node {
                lsp_info,
                intercept_scids,
                ..
            } => {
                // If there are multiple intercept scids, just pick the last
                // one, as it is likely the most recently generated.
                let intercept_scid =
                    intercept_scids.last().ok_or(()).inspect_err(|()| {
                        debug_panic_release_log!("No intercept SCID provided")
                    })?;

                // Build the last hop hint for the payer to route with
                let last_hop_hint =
                    LastHopHint::new(lsp_info, *intercept_scid, &first_hops);
                let offer_route_hints = last_hop_hint.offer_route_hints(&tlvs);

                BlindedPaymentPath::new(
                    &offer_route_hints,
                    recipient,
                    receive_key,
                    tlvs,
                    last_hop_hint.htlc_maximum_msat,
                    crate::constants::USER_MIN_FINAL_CLTV_EXPIRY_DELTA,
                    SysRngDerefHack::new(),
                    secp_ctx,
                )
            }
            // LSP => just a one-hop "blinded" path to us.
            Self::Lsp { .. } => BlindedPaymentPath::one_hop(
                recipient,
                receive_key,
                tlvs,
                crate::constants::LSP_MIN_FINAL_CLTV_EXPIRY_DELTA,
                SysRngDerefHack::new(),
                secp_ctx,
            ),
        };

        result.map(|path| vec![path])
    }
}

/// Unified logic for building a last hop route hint from the LSP to a user node
/// for payers to route with. Supports both BOLT 11 invoices and BOLT 12 offers.
pub(crate) struct LastHopHint<'a> {
    lsp_info: &'a LspInfo,
    intercept_scid: Scid,
    base_fee_msat: u32,
    prop_fee_ppm: u32,
    htlc_minimum_msat: u64,
    htlc_maximum_msat: u64,
    cltv_expiry_delta: u16,
}

impl<'a> LastHopHint<'a> {
    /// Create a new last hop route hint for a payer to route a payment via the
    /// LSP to our user node.
    ///
    /// * base fee = max(base fee from channels, base fee from LSP)
    /// * prop fee = max(prop fee from channels, prop fee from LSP)
    /// * cltv delta = max(cltv delta from channels, cltv delta from LSP)
    /// * htlc min = min(htlc min from channels, htlc min from LSP)
    /// * htlc max = htlc max from LSP
    pub fn new(
        lsp_info: &'a LspInfo,
        scid: Scid,
        channels: &'a [ChannelDetails],
    ) -> Self {
        let base = Self {
            lsp_info,
            intercept_scid: scid,
            base_fee_msat: lsp_info.lsp_usernode_base_fee_msat,
            prop_fee_ppm: lsp_info.lsp_usernode_prop_fee.to_u32(),
            htlc_minimum_msat: lsp_info.htlc_minimum_msat,
            htlc_maximum_msat: lsp_info.htlc_maximum_msat,
            cltv_expiry_delta: lsp_info.cltv_expiry_delta,
        };

        channels.iter().fold(base, |acc, channel| {
            let fwd = &channel.counterparty.forwarding_info;

            // For the fee rates and CLTV delta to include in our route hint(s),
            // use the maximum of the values observed in our channels and the
            // LSP's configured value according to `LspInfo`, defaulting to the
            // `LspInfo` value if a value is not available from our channels.
            let base_fee_msat = max(
                acc.base_fee_msat,
                fwd.as_ref().map(|f| f.fee_base_msat).unwrap_or(0),
            );
            let prop_fee_ppm = max(
                acc.prop_fee_ppm,
                fwd.as_ref()
                    .map(|f| f.fee_proportional_millionths)
                    .unwrap_or(0),
            );
            let cltv_expiry_delta = max(
                acc.cltv_expiry_delta,
                fwd.as_ref().map(|f| f.cltv_expiry_delta).unwrap_or(0),
            );

            // Take the min HTLC minimum across all our channels and the LSP's
            // configured value, even though it's currently 1 msat everywhere.
            //
            // Rationale:
            // - If we have any channels open, we can most likely receive a
            //   value equal to the minimum of the `htlc_minimum_msat`s across
            //   our channels (unless we have absolutely 0 liquidity left).
            // - If we have no channels open, we have to use the LSP's
            //   configured value for JIT channels. This may come in play in a
            //   scerario where (1) Lexe *isn't* subsidizing channel open costs
            //   but (2) we haven't implemented Ark/Spark/etc for handling small
            //   amounts, and thus need the user's first receive to be beyond 3k
            //   sats or whatever the prevailing on-chain fee is. In this case,
            //   the JIT hint with a higher HTLC minimum would alert the sender
            //   that such a small payment is not routable.
            let htlc_minimum_msat = min(
                acc.htlc_minimum_msat,
                channel.inbound_htlc_minimum_msat.unwrap_or(u64::MAX),
            );

            // Our capacity to receive is effectively infinite, bounded only by
            // the largest HTLCs Lexe's LSP is willing to forward to us. An
            // alternative approach would set one intercept hint with the LSP's
            // HTLC maximum, with the remaining hints set to the largest
            // `inbound_capacity` amounts available in existing channels. But
            // we can't incentivize the sender to use our existing channels by
            // setting the feerate higher in the JIT hint, because this would
            // cause them to overpay fees if they actually do use the JIT hint.
            // Thus, we just uniformly use the LSP's configured HTLC maximum.
            let htlc_maximum_msat = acc.htlc_maximum_msat;

            Self {
                lsp_info: acc.lsp_info,
                intercept_scid: acc.intercept_scid,
                base_fee_msat,
                prop_fee_ppm,
                cltv_expiry_delta,
                htlc_minimum_msat,
                htlc_maximum_msat,
            }
        })
    }

    /// Return a BOLT 12 offer style last hop route hint.
    fn offer_route_hints(&self, tlvs: &ReceiveTlvs) -> Vec<PaymentForwardNode> {
        let max_cltv_expiry = tlvs
            .payment_constraints
            .max_cltv_expiry
            .saturating_add(u32::from(self.cltv_expiry_delta));

        let last_hop_hint = PaymentForwardNode {
            tlvs: ForwardTlvs {
                // Use our magic intercept SCID so LSP can JIT open channels
                short_channel_id: self.intercept_scid.0,
                payment_relay: PaymentRelay {
                    cltv_expiry_delta: self.cltv_expiry_delta,
                    // TODO(phlip9): don't charge payer Lexe fees, instead
                    // charge payee via skimmed value.
                    fee_proportional_millionths: self.prop_fee_ppm,
                    fee_base_msat: self.base_fee_msat,
                },
                payment_constraints: PaymentConstraints {
                    max_cltv_expiry,
                    htlc_minimum_msat: self.htlc_minimum_msat,
                },
                // TODO(phlip9): LDK value. do we need to get this from LSP?
                // why does LDK always set this to empty?
                features: BlindedHopFeatures::empty(),
                next_blinding_override: None,
            },
            node_id: self.lsp_info.node_pk.inner(),
            htlc_maximum_msat: self.htlc_maximum_msat,
        };
        vec![last_hop_hint]
    }

    /// Return a BOLT 11 invoice style last hop route hint.
    pub(crate) fn invoice_route_hints(&self) -> Vec<RouteHint> {
        let last_hop_hint = RouteHintHop {
            src_node_id: self.lsp_info.node_pk.inner(),
            short_channel_id: self.intercept_scid.0,
            // TODO(phlip9): don't charge payer Lexe fees, instead charge payee
            // via skimmed value.
            fees: RoutingFees {
                base_msat: self.base_fee_msat,
                proportional_millionths: self.prop_fee_ppm,
            },
            cltv_expiry_delta: self.cltv_expiry_delta,
            htlc_minimum_msat: Some(self.htlc_minimum_msat),
            htlc_maximum_msat: Some(self.htlc_maximum_msat),
        };
        vec![RouteHint(vec![last_hop_hint])]
    }
}

/// Omits the LSP's node pk and HTLC maximum, which don't vary per hint.
impl fmt::Display for LastHopHint<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let scid = self.intercept_scid;
        let base_fee_msat = self.base_fee_msat;
        let prop_fee_ppm = self.prop_fee_ppm;
        let cltv_expiry_delta = self.cltv_expiry_delta;
        let htlc_minimum_msat = self.htlc_minimum_msat;
        write!(
            f,
            "scid={scid} fee={base_fee_msat}msat+{prop_fee_ppm}ppm \
             cltv_delta={cltv_expiry_delta} htlc_min={htlc_minimum_msat}msat"
        )
    }
}

/// Amount-agnostic context for routing to a known payee.
/// (The payee is specified in [`PaymentParameters`]).
///
/// - Can be reused for multiple routing attempts to the given payee for a
///   single payment, e.g. within [`compute_max_flow_to_recipient`].
/// - However, since this caches `usable_channels` and `in_flight_htlcs`, it
///   should not be reused for multiple payments, nor for other payees.
pub struct RoutingContext {
    payment_params: PaymentParameters,
    payer_pk: NodePk,
    usable_channels: Vec<ChannelDetails>,
    in_flight_htlcs: InFlightHtlcs,
}

/// The outcome of [`RoutingContext::find_route`].
pub struct RoutingResult {
    pub route: Route,
    pub route_params: RouteParameters,
    /// The fee added to the [`Route`]'s first hop. Each path's share rounds
    /// down, so this can fall short of the theoretically owed fee by up to an
    /// msat per path.
    pub first_hop_fee: Amount,
}

impl RoutingContext {
    pub fn from_payment_params<CM, PS>(
        channel_manager: &CM,
        payment_params: PaymentParameters,
    ) -> Self
    where
        CM: LexeChannelManager<PS>,
        PS: LexePersister,
    {
        let payer_pk = NodePk(channel_manager.get_our_node_id());
        let usable_channels = channel_manager.list_usable_channels();
        let in_flight_htlcs = channel_manager.compute_inflight_htlcs();

        Self {
            payment_params,

            payer_pk,
            usable_channels,
            in_flight_htlcs,
        }
    }

    /// Find a [`Route`] paying `amount` to the payee, adding a first-hop fee
    /// (e.g. a sender fee) of `first_hop_fee_policy.fee(amount)` to our first
    /// hop. The amount of first-hop fee actually included in the [`Route`] is
    /// returned in the [`RoutingResult`].
    ///
    /// In MPP, the fee is divided proportional to the amount sent through each
    /// first hop channel and truncated, so the total fee amount may vary by a
    /// few msat.
    ///
    /// `fee_limit` bounds the total fees, including the first-hop fee, else
    /// the default routing fee limit applies.
    pub fn find_route(
        &self,
        router: &LexeRouter,
        amount: Amount,
        first_hop_fee_policy: FirstHopFeePolicy,
        fee_limit: Option<Amount>,
    ) -> anyhow::Result<RoutingResult> {
        let amount_msat = amount.msat();
        let first_hop_fee = first_hop_fee_policy.fee(amount)?;
        let first_hop_fee_msat = first_hop_fee.msat();
        let routing_fee_limit_msat =
            helpers::routing_fee_limit(amount, fee_limit, first_hop_fee)?
                .msat();
        let route_params = RouteParameters {
            payment_params: self.payment_params.clone(),
            final_value_msat: amount_msat,
            max_total_routing_fee_msat: Some(routing_fee_limit_msat),
        };

        // If charging a first-hop fee, reserve each first-hop channel's
        // largest possible share of the fee out of its outbound HTLC limit, so
        // that route-finding accounts for the fee-inflated first hop HTLCs.
        //
        // A path of value `v` will include a fee proportional to the total
        // amount (`fee * v / amount`), so scaling each channel HTLC limit by
        // `amount / (amount + fee)` guarantees the inflated HTLCs still fit.
        let scaled_channels = (first_hop_fee_msat > 0).then(|| {
            self.usable_channels
                .iter()
                .map(|channel| {
                    let limit_msat =
                        u128::from(channel.next_outbound_htlc_limit_msat);
                    let amount_msat = u128::from(amount_msat);
                    let first_hop_fee_msat = u128::from(first_hop_fee_msat);

                    let scaled_limit_msat = limit_msat * amount_msat
                        / (amount_msat + first_hop_fee_msat);

                    let mut channel = channel.clone();
                    channel.next_outbound_htlc_limit_msat =
                        u64::try_from(scaled_limit_msat)
                            .expect("scaled_limit <= limit");
                    channel
                })
                .collect::<Vec<_>>()
        });
        let usable_channels =
            scaled_channels.as_ref().unwrap_or(&self.usable_channels);
        let usable_channels_refs = usable_channels.iter().collect::<Vec<_>>();
        let first_hops = Some(usable_channels_refs.as_slice());

        let mut route = router
            .find_route(
                &self.payer_pk.0,
                &route_params,
                first_hops,
                self.in_flight_htlcs.clone(),
            )
            .map_err(anyhow::Error::msg)?;

        // Add the first hop fee to the routes and get the total first-hop fees
        // actually assigned.
        let first_hop_fee_msat =
            helpers::assign_first_hop_fees(&mut route, first_hop_fee_msat)?;

        // LDK re-checks the route's total fees against this limit when we
        // send, and we add our first-hop fee on top of the routing fees it
        // found, so raise the limit by exactly that fee.
        if let Some(params) = route.route_params.as_mut() {
            params.max_total_routing_fee_msat =
                Some(routing_fee_limit_msat + first_hop_fee_msat);
        }

        Ok(RoutingResult {
            route,
            route_params,
            first_hop_fee: Amount::from_msat(first_hop_fee_msat),
        })
    }

    /// The "high-level", "we handle everything" LDK channel manager payment
    /// APIs require a [`RouteParametersConfig`]. Until we fully migrate all
    /// payment paths off these APIs, add this helper so LDK-managed routing
    /// will at least use somewhat consistent routing configs.
    pub fn route_params_config(
        &self,
        payment_amount: Amount,
    ) -> RouteParametersConfig {
        RouteParametersConfig {
            max_total_routing_fee_msat: Some(
                helpers::default_routing_fee_limit(payment_amount).msat(),
            ),
            max_total_cltv_expiry_delta: self
                .payment_params
                .max_total_cltv_expiry_delta,
            max_path_count: self.payment_params.max_path_count,
            max_channel_saturation_power_of_half: self
                .payment_params
                .max_channel_saturation_power_of_half,
        }
    }
}

/// The amount `route` delivers to the payee, excluding fees. May exceed the
/// requested amount to reach `htlc_minimum_msat` limits.
pub fn amount(route: &Route) -> Amount {
    Amount::from_msat(route.get_total_amount())
}

/// The fees paid along `route`, excluding any overpay to the payee.
// Unlike `Route::get_total_fees`, which also counts the overpay that
// `amount` already includes.
pub fn fees(route: &Route) -> Amount {
    Amount::from_msat(route.paths.iter().map(Path::fee_msat).sum())
}

/// The amount sent over the channel of `path.hops[hop_idx]`, fees included.
/// `None` if `hop_idx` is past the end of `path.hops`.
pub(crate) fn hop_amount_msat(path: &Path, hop_idx: usize) -> Option<u64> {
    let hops = path.hops.get(hop_idx..)?;
    let unblinded = hops.iter().map(|hop| hop.fee_msat).sum::<u64>();
    let blinded = path
        .blinded_tail
        .as_ref()
        .map_or(0, |bt| bt.final_value_msat);
    Some(unblinded + blinded)
}

/// What a payment routes to.
#[derive(Copy, Clone)]
pub enum RouteTarget<'a> {
    /// A node we have no invoice for, e.g. a probe target.
    Node(NodePk),
    Bolt11(&'a Invoice),
    Bolt12 {
        invoice: &'a Bolt12Invoice,
        blinded_paths: &'a [BlindedPaymentPath],
    },
}

impl RouteTarget<'_> {
    /// The [`RecipientOnionFields`] for paying this target, telling the
    /// recipient to expect `total_mpp_amount_msat` across all MPP parts.
    pub fn recipient_onion(
        self,
        total_mpp_amount_msat: u64,
    ) -> RecipientOnionFields {
        match self {
            Self::Node(_) | Self::Bolt12 { .. } =>
                RecipientOnionFields::spontaneous_empty(total_mpp_amount_msat),
            Self::Bolt11(invoice) => {
                let payment_secret = invoice.payment_secret().into();
                let mut fields = RecipientOnionFields::secret_only(
                    payment_secret,
                    total_mpp_amount_msat,
                );
                fields.payment_metadata =
                    invoice.0.payment_metadata().map(|m| m.to_vec());
                fields
            }
        }
    }

    /// Returns the indices of the blinded paths matching `tail`, for
    /// [`PaymentParameters::previously_failed_blinded_path_idxs`].
    pub fn blinded_path_idxs(
        self,
        tail: &BlindedTail,
    ) -> impl Iterator<Item = u64> {
        let blinded_paths = match self {
            Self::Node(_) | Self::Bolt11(_) => &[],
            Self::Bolt12 {
                invoice: _,
                blinded_paths,
            } => blinded_paths,
        };
        blinded_paths
            .iter()
            .zip(0..)
            .filter(|(path, _)| {
                path.blinded_hops() == tail.hops.as_slice()
                    && path.blinding_point() == tail.blinding_point
            })
            .map(|(_, idx)| idx)
    }
}

/// Get a [`PaymentParameters`] for a [`RouteTarget`] in Lexe's default way.
/// Payment parameters are amount-agnostic.
// LDK's builder API is unergonomic and hides a lot of details, so we
// 'unbuilderify' it to make clear how each field modifies the final result.
pub fn build_payment_params(
    target: RouteTarget<'_>,
    num_usable_channels: Option<usize>,
    previously_failed_channels: Vec<u64>,
) -> anyhow::Result<PaymentParameters> {
    let (payee, expiry_time) = match target {
        RouteTarget::Node(node_pk) => {
            const_assert!(
                DEFAULT_MIN_FINAL_CLTV_EXPIRY_DELTA <= u32::MAX as u64
            );
            let final_cltv_expiry_delta =
                u32::try_from(DEFAULT_MIN_FINAL_CLTV_EXPIRY_DELTA)
                    .expect("Checked in const_assert");
            let payee = Payee::Clear {
                node_id: node_pk.0,
                route_hints: Vec::new(),
                features: None,
                final_cltv_expiry_delta,
            };
            (payee, None)
        }
        RouteTarget::Bolt11(invoice) => {
            let payee = Payee::Clear {
                node_id: invoice.payee_node_pk().0,
                route_hints: invoice.0.route_hints(),
                features: invoice.0.features().cloned(),
                final_cltv_expiry_delta: invoice
                    .min_final_cltv_expiry_delta_u32()?,
            };
            let expiry_time = invoice.expires_at()?.to_duration().as_secs();
            (payee, Some(expiry_time))
        }
        RouteTarget::Bolt12 {
            invoice,
            blinded_paths,
        } => {
            let invoice = &invoice.0;
            let payee = Payee::Blinded {
                route_hints: blinded_paths.to_vec(),
                features: Some(invoice.invoice_features().clone()),
            };
            let expiry_time = invoice
                .created_at()
                .saturating_add(invoice.relative_expiry())
                .as_secs();
            (payee, Some(expiry_time))
        }
    };

    // Hard limit: Don't allow more MPP paths than our # of usable channels.
    // Default to max 5 paths if num_usable_channels isn't supplied.
    // let max_path_count = num_usable_channels
    //     .map(|num_usable| u8::try_from(num_usable).unwrap_or(255))
    //     .unwrap_or(5);
    //
    // TODO(max): Our MPP smoketests currently break if we use the code just
    // above (which is what we want). I've opened an issue for this:
    // https://github.com/lightningdevkit/rust-lightning/issues/3727
    //
    // two_shard_two_hop_max_sendable_to_existing_channel:
    // "Error: Tried to pay 490974.155 sats. The maximum amount that you can
    // route to this recipient is 392564 sats. Consider adding to your Lightning
    // balance or sending a smaller amount."
    let _ = num_usable_channels;
    let max_path_count = lightning::routing::router::DEFAULT_MAX_PATH_COUNT;

    // One week (measured in blocks). This is also LDK's default.
    let max_total_cltv_expiry_delta = 1008;

    // Allow payment paths to saturate the channel's usable capacity.
    // The default value is 2, meaning we only use up to 1/4th of a channel's
    // capacity. But users often have quite small channels of around 50k sats.
    // This means that a simple payment of 50k sats may require 4 paths or
    // more, which drastically decreases payment reliability.
    let max_channel_saturation_power_of_half = 0;

    let payment_params = PaymentParameters {
        payee,
        expiry_time,
        max_path_count,
        max_total_cltv_expiry_delta,
        max_channel_saturation_power_of_half,

        // Everything else uses LDK defaults.
        max_path_length: MAX_PATH_LENGTH_ESTIMATE,
        previously_failed_channels,
        previously_failed_blinded_path_idxs: Vec::new(),
    };

    // `send_payment_with_route` shrinks `max_path_length` to leave room for
    // the final hop's onion payload and debug-asserts that the route's params
    // didn't change. Shrink it here too using a 4-byte block height (the
    // largest encoding) so the limit holds at any send-time height; the limit
    // doesn't depend on the amount or MPP total.
    const FOUR_BYTE_HEIGHT: u32 = 1 << 24;
    let recipient_onion = target.recipient_onion(0);
    let mut route_params =
        RouteParameters::from_payment_params_and_value(payment_params, 0);
    let is_keysend = false;
    route_params
        .set_max_path_length(&recipient_onion, is_keysend, FOUR_BYTE_HEIGHT)
        .map_err(|()| anyhow!("Invoice data is too large for an onion"))?;

    Ok(route_params.payment_params)
}

/// Computes an accurate estimate of the maximum amount that is sendable to
/// this recipient specified in the given [`PaymentParameters`], given a
/// `starting_amount` which failed to find a route.
///
/// The estimate here is much more accurate than `max_sendable` since the
/// recipient is known.
// - TODO(max): We should actually compute the max flow to this recipient, but
//   there are significant complications because `Route` may be multi-path and
//   each `Path` does not expose the prop and base fee for each hop, so we'd
//   have to munge around the network graph. A dumb binary search should be good
//   enough to unblock us for now.
// - TODO(max): Expose an endpoint which computes the max flow and simply
//   returns it to the caller. We can then call this endpoint while the user is
//   presented with an amountless invoice to suggest an accurate maximum amount,
//   which they can also pay using a 'send all' button.
// - TODO(max): We should build out some prop tests for this function:
//   - This function never panics
//   - satoshi precision: For all "for all network graphs, for any two distinct
//     nodes, if this function finds a `max_flow`, routing to `max_flow` + 1
//     should fail"
//  - `max_flow` to a neighbor is just sum of `next_outbound_htlc_limit` over
//    all channels with this neighbor.
pub async fn compute_max_flow_to_recipient(
    router: &LexeRouter,
    routing_context: &RoutingContext,
    starting_amount: Amount,
    first_hop_fee_policy: FirstHopFeePolicy,
    fee_limit: Option<Amount>,
) -> anyhow::Result<Amount> {
    cfg_if! {
        if #[cfg(any(test, feature = "test-utils"))] {
            // Use satoshi-precise values in tests for better debugging.
            const MAX_ITERATIONS: usize = 30;
        } else {
            /// Max # of binary search iterations.
            // 10 iterations allows us to search ~1M amounts to an accuracy of
            // about 1000 sat.
            //
            // Some timing samples from prod (mainnet):
            // - best_succ=64604: 17 iters, 50.052s (2025-03-18)
            // - best_succ=87681: 17 iters, 47.668s (2025-03-18)
            const MAX_ITERATIONS: usize = 10;
        }
    }
    let start = tokio::time::Instant::now();

    info!(%starting_amount, "Computing max flow");

    let one_sat = Amount::from_sats_u32(1);

    ensure!(
        starting_amount >= one_sat,
        "`starting_amount` must be non-zero for binary search"
    );

    let mut low = one_sat;
    let mut high = starting_amount.round_sat();
    let mut best_succ: Option<Amount> = None;
    let mut last_err = anyhow!("Placeholder: initial error");

    let mut iter = 1;
    loop {
        debug!(%iter, %low, %high, ?best_succ, %last_err, "Max flow iteration");

        if low == high {
            break;
        }

        let mid = low.midpoint(high);

        let route_result = routing_context.find_route(
            router,
            mid,
            first_hop_fee_policy,
            fee_limit,
        );

        match route_result {
            Ok(_) => {
                // Successfully routed mid, store succ and try larger
                best_succ = Some(mid);
                low = mid.saturating_add(one_sat).min(high);
            }
            Err(e) => {
                // Could not route mid, store error and try smaller
                last_err = e;
                high = mid.saturating_sub(one_sat).max(low);
            }
        }

        if iter >= MAX_ITERATIONS {
            break;
        } else {
            iter += 1;

            // Each route found takes a few seconds.
            // Yield so that we don't starve other tasks of CPU time.
            tokio::task::yield_now().await;
        }
    }

    let max_flow_result = match best_succ {
        Some(succ) => Ok(succ.floor_sat()),
        // No route found at all
        None => Err(last_err),
    };

    let elapsed_ms = DisplayMs(start.elapsed());
    info!("Max flow result ({iter} iters) <{elapsed_ms}>: {max_flow_result:?}");

    max_flow_result
}

mod helpers {
    use super::*;

    /// The routing fee limit for a payment of `amount`: the caller's
    /// `fee_limit` less the `first_hop_fee` it must also cover, else the
    /// default routing fee limit. Errors if `fee_limit` can't cover the
    /// first-hop fee.
    //
    // NOTE: Only real routing fees count toward the limit. LDK's scorer
    // penalties affect which path gets picked, but not whether a path is
    // eligible.
    pub(super) fn routing_fee_limit(
        amount: Amount,
        fee_limit: Option<Amount>,
        first_hop_fee: Amount,
    ) -> anyhow::Result<Amount> {
        let Some(fee_limit) = fee_limit else {
            return Ok(default_routing_fee_limit(amount));
        };
        fee_limit.checked_sub(first_hop_fee).with_context(|| {
            format!(
                "`fee_limit` ({fee_limit} sats) must be at least the \
                 first-hop fee ({first_hop_fee} sats)"
            )
        })
    }

    /// The default routing fee limit for a payment of `amount`.
    pub(super) fn default_routing_fee_limit(amount: Amount) -> Amount {
        let base =
            Amount::from_msat(u64::from(DEFAULT_ROUTING_FEE_LIMIT_BASE_MSAT));
        base + DEFAULT_ROUTING_FEE_LIMIT_PROP * amount
    }

    /// Assigns a first hop fee to each path in `route`, proportional to the
    /// path's value. Returns the total fee (in msat) actually assigned, which
    /// can fall short of `target_first_hop_fee_msat` by up to an msat per path
    /// due to per-shard scaled fee truncation.
    ///
    /// Assumes `route` was found with each first-hop channel's outbound HTLC
    /// limit scaled down by `A/(A+F)`, where `A` is the payment amount
    /// (exclusive of fees, i.e. `final_value_msat`) and `F` the target
    /// first-hop fee; see [`RoutingContext::find_route`]. Otherwise the
    /// assigned fees might exceed channel limits.
    ///
    /// Tested at: smoketest `user_pays_invoice_with_partner_fees`
    pub fn assign_first_hop_fees(
        route: &mut Route,
        target_first_hop_fee_msat: u64,
    ) -> anyhow::Result<u64> {
        if target_first_hop_fee_msat == 0 {
            return Ok(0);
        }

        // Add up the total amount of msat in the Route
        let mut total_routed_msat = 0;
        for path in route.paths.iter() {
            // Disallow fees when paying directly from User->LSP. Both parties
            // would bookkeep the fee as part of the final amount, and we
            // shouldn't have extra fees when paying the counterparty anyways.
            ensure!(
                path.hops.len() > 1 || path.blinded_tail.is_some(),
                "Cannot charge a first-hop fee when paying our first hop \
                 directly"
            );

            total_routed_msat += path_amount_msat(path);
        }
        ensure!(total_routed_msat > 0, "Route has no value");

        // Notation:
        //   A  = payment amount, exclusive of fees (`final_value_msat`).
        //   F  = target first-hop fee.
        //   Fi = path i's share of F.
        //   R  = A plus routing fees: what our first-hop HTLCs carry, summed
        //        over all paths, before the first-hop fee is added. R >= A.
        //   Ri = path i's share of R, i.e. its first-hop HTLC value before
        //        the first-hop fee.
        //   Li = original outbound HTLC limit of path i's first-hop channel.
        //   li = that channel's scaled-down limit used during routing:
        //        li = floor[Li * A/(A+F)]
        //
        // We assign each path a fee proportional to its share of R:
        //         Fi = floor[F * Ri/R]                                   (1)
        //
        // Claim: Ri + Fi <= Li, i.e. the fee-inflated HTLC still fits.
        //
        // Routing reserved this much capacity out of Li:
        //         Li - li = Li - floor[Li * A/(A+F)]
        //                 = ceil[Li - Li * A/(A+F)]
        //                 = ceil[Li * F/(A+F)]                           (resv)
        //
        // Routing kept Ri under the scaled limit, so:
        //         Ri <= li <= Li * A/(A+F)
        //     ==> F * Ri/A <= Li * F/(A+F)                               (2)
        //
        // Thus Fi fits in the reserved capacity:
        //         Fi <= F * Ri/R <= F * Ri/A <= Li * F/(A+F) <= Li - li
        //           (1)        (R>=A)       (2)            (resv)
        //
        // And since Ri <= li, Ri + Fi <= Li.
        //
        // Multiple shards on one channel reduce to the same argument: their
        // values sum to at most the one scaled limit, so by the same chain
        // their fees sum to at most the one (resv).
        //
        // NOTE: In the blinded tail case, fees are payee-controlled, so the LSP
        //       skims the fee itself. Thus, the LSP must calculate each shard's
        //       fee exactly as computed here. Allocating greedily, by filling
        //       each path's Li - li, would depend on our channel limits, which
        //       the LSP can't see. So we instead allocate proportionally to the
        //       shard amounts, which the LSP can see.
        let mut total_fee_msat: u64 = 0;
        for path in route.paths.iter_mut() {
            let path_msat = path_amount_msat(path);
            let fee_split = u64::try_from(
                u128::from(target_first_hop_fee_msat) * u128::from(path_msat)
                    / u128::from(total_routed_msat),
            )
            .expect("Path share <= target fee");

            let first_hop =
                path.hops.first_mut().context("Path has no hops")?;
            first_hop.fee_msat += fee_split;
            total_fee_msat += fee_split;
        }
        Ok(total_fee_msat)
    }

    /// The total amount (in msat) sent along `path`, fees included.
    fn path_amount_msat(path: &Path) -> u64 {
        hop_amount_msat(path, 0).expect("`hops[0..]` always exists")
    }
}

#[cfg(test)]
mod test {
    use std::time::Duration;

    use bitcoin::secp256k1::SecretKey;
    use lexe_common::secp256k1_ctx::SECP256K1;
    use lightning::types::payment::{PaymentHash, PaymentSecret};
    use lightning_invoice::{Currency, InvoiceBuilder};
    use proptest::{arbitrary::any, prop_assert, proptest};

    use super::*;

    #[test]
    fn blinded_path_idxs_match_route_hints() {
        proptest!(|(invoice in any::<Bolt12Invoice>())| {
            let target = RouteTarget::Bolt12 {
                invoice: &invoice,
                blinded_paths: invoice.0.payment_paths(),
            };
            let params =
                build_payment_params(target, None, Vec::new()).unwrap();
            let Payee::Blinded { route_hints: hints, .. } = &params.payee
            else {
                panic!("BOLT12 payee must be blinded");
            };
            prop_assert!(!hints.is_empty());

            for (hint, idx) in hints.iter().zip(0..) {
                let tail = BlindedTail {
                    trampoline_hops: Vec::new(),
                    hops: hint.blinded_hops().to_vec(),
                    blinding_point: hint.blinding_point(),
                    excess_final_cltv_expiry_delta: 0,
                    final_value_msat: 0,
                };
                prop_assert!(target.blinded_path_idxs(&tail).eq([idx]));
            }
        });
    }

    /// `send_payment_with_route` recomputes `max_path_length` from the actual
    /// amount, MPP total, and block height, and rejects the route if that
    /// shrinks it.
    #[test]
    fn max_path_length_survives_send() {
        // 597 bytes of metadata puts `max_path_length` on a block-height
        // boundary where it shrinks once the encoded CLTV (height + 1008)
        // reaches 3 bytes.
        for metadata in [None, Some(vec![0x42; 597]), Some(vec![0x42; 600])] {
            let invoice = invoice_with_metadata(metadata.clone());
            let target = RouteTarget::Bolt11(&invoice);
            let params =
                build_payment_params(target, None, Vec::new()).unwrap();

            // Large metadata leaves less room for hops.
            assert_eq!(
                params.max_path_length < MAX_PATH_LENGTH_ESTIMATE,
                metadata.is_some(),
            );

            let heights = [0, 64_527, 64_528, 900_000];
            let amounts_msat = [1, 21_000_000 * 100_000_000 * 1000];
            for (height, amount_msat) in heights
                .into_iter()
                .flat_map(|h| amounts_msat.map(|a| (h, a)))
            {
                let mut route_params =
                    RouteParameters::from_payment_params_and_value(
                        params.clone(),
                        amount_msat,
                    );
                let onion = target.recipient_onion(amount_msat);
                route_params
                    .set_max_path_length(&onion, false, height)
                    .unwrap();
                assert_eq!(route_params.payment_params, params);
            }
        }
    }

    fn invoice_with_metadata(metadata: Option<Vec<u8>>) -> Invoice {
        let node_sk = SecretKey::from_slice(&[0x69; 32]).unwrap();
        let builder = InvoiceBuilder::new(Currency::Regtest)
            .description(String::new())
            .payment_hash(PaymentHash([1; 32]))
            .payment_secret(PaymentSecret([2; 32]))
            .duration_since_epoch(Duration::from_secs(1_700_000_000))
            .min_final_cltv_expiry_delta(144)
            .basic_mpp();
        let sign = |msg: &_| SECP256K1.sign_ecdsa_recoverable(msg, &node_sk);
        let invoice = match metadata {
            Some(metadata) =>
                builder.payment_metadata(metadata).build_signed(sign),
            None => builder.build_signed(sign),
        };
        Invoice(invoice.unwrap())
    }
}
