use std::{
    borrow::Cow, collections::HashMap, convert::Infallible, fmt,
    num::NonZeroU64, pin::Pin, sync::Arc, time::Duration,
};

use anyhow::{Context, anyhow, bail, ensure};
use bitcoin::hashes::{Hash as _, sha256};
use futures::Future;
use lexe_api::{
    budget::{ClientPk, models::UpdateBudgetParams},
    cli::{LspFees, LspInfo},
    error::CommonApiError,
    models::command::{
        CloseChannelPreflightRequest, CloseChannelPreflightResponse,
        CloseChannelRequest, CreateInvoiceRequest, CreateInvoiceResponse,
        CreateOfferRequest, CreateOfferResponse, CreatePayerProofRequest,
        CreatePayerProofResponse, ListChannelsResponse, NodeInfo,
        OpenChannelPreflightRequest, OpenChannelPreflightResponse,
        OpenChannelResponse, PayInvoicePreflightRequest, PayInvoiceRequest,
        PayInvoiceResponse, PayOfferPreflightRequest, PayOfferRequest,
        PayOfferResponse, PayOnchainPreflightRequest,
        PayOnchainPreflightResponse, PayOnchainRequest, PayOnchainResponse,
        PayerProofDisclosures, ResyncRequest,
    },
    revocable_clients::{
        RevocableClient, RevocableClients, RevocableClientsHandle,
        models::{
            CreateRevocableClientRequest, CreateRevocableClientResponse,
            CredentialKind, GetClientInfoResponse, ListRevocableClients,
            ListRevocableClientsResponse, RevocableClientWithBudget,
            UpdateClientResponse, UpdateClientWithBudgetRequest,
        },
        scopes::{ClientPermissions, Scope},
    },
    server::client_authz::VerifiedClientAuthorization,
    types::{
        Empty,
        bolt12_invoice::Bolt12Invoice,
        bounded_string::BoundedString,
        continuation::LdkRouteValues,
        invoice::Invoice,
        offer::{MaxQuantity, Offer},
        partners::PartnersInfo,
        payer_proof::{PayerProof, tlv_type},
        payments::{
            OpaqueMetadata, PartnerFeeFields, PaymentDirection, PaymentId,
            PaymentKind, PaymentRail,
        },
        retries::Retries,
        username::Username,
    },
    vfs::Vfs,
};
use lexe_common::{
    api::{
        auth::BearerAuthToken,
        fiat_rates::IsoCurrencyCode,
        user::{NodePk, Scid, UserPk},
    },
    constants::timeout::{self, user_node_run_api::MAX_PAYMENT_WAIT},
    ln::{
        amount::Amount,
        channel::{ChannelId, LxChannelDetails, UserChannelId},
        fees::FirstHopFeePolicy,
        network::Network,
        route::LxRoute,
    },
    ppm::Ppm,
    secp256k1_ctx::SECP256K1,
    time::TimestampMs,
};
use lexe_crypto::{ed25519, rng::SysRng};
use lexe_enclave::enclave::Measurement;
use lexe_logger::debug_panic_release_log;
use lexe_std::{Apply, const_assert};
use lexe_tls::{
    shared_seed::{
        ClientCertKind,
        certs::{RevocableClientCert, RevocableIssuingCaCert},
    },
    types::LxCertificateDer,
};
use lexe_tokio::events_bus::{EventsBus, EventsRx};
use lightning::{
    blinded_path::{IntroductionNode, payment::BlindedPaymentPath},
    ln::{
        channel_state::ChannelDetails, channelmanager::provided_init_features,
        msgs::RoutingMessageHandler, outbound_payment::RetryableSendFailure,
        peer_handler::PeerDetails,
    },
    offers::payer_proof::PaidBolt12Invoice,
    routing::{
        gossip::NodeId,
        router::{Payee, Route},
    },
    sign::{NodeSigner, Recipient},
    util::config::UserConfig,
};
use lightning_invoice::{Bolt11Invoice, Currency, InvoiceBuilder};
use tokio::{
    sync::{mpsc, oneshot},
    time::Instant,
};
use tracing::{debug, error, info, instrument, warn};

use crate::{
    alias::{LexeChainMonitorType, NetworkGraphType, RouterType},
    balance,
    channel::ChannelEvent,
    close_fee, constants,
    esplora::FeeEstimates,
    keys_manager::LexeKeysManager,
    offers::OffersHandler,
    payments::{
        PaymentV2, PaymentWithMetadata,
        inbound::InboundInvoicePaymentV2,
        manager::{LnInvoice, NewPaymentResult, PaymentsManager, RetryParams},
        outbound::{
            LxOutboundPaymentFailure, OutboundInvoicePaymentStatus,
            OutboundInvoicePaymentV2, OutboundOfferPaymentV2,
        },
    },
    persister,
    route::{self, LastHopHint, RouteTarget, RoutingContext},
    sync::BdkSyncRequest,
    traits::{
        LexeChannelManager, LexeFiatRatesApi, LexePaymentsPersister,
        LexePeerManager, LexePersister,
    },
    tx_broadcaster::TxBroadcaster,
    wallet::OnchainWallet,
};

/// The max # of route hints containing intercept scids we'll add to invoices.
// NOTE: We previously had issues failing to route Lexe -> Lexe MPPs with only
// one route hint because LDK's routing algorithm includes a hack which disables
// the central hop in any found routes for subsequent MPP iterations, which
// happens to be the LSP -> Payee hop in a two hop path. A lot of work was done
// to migrate to multiple SCIDs per user, but it turns out we can just comment
// out the hack in LDK to fix the Lexe -> Lexe MPP routing issue. Removing the
// hack should also make Lexe user -> External MPPs more reliable as well, as
// multiple shards can use the same (reliable) path, instead of being forced to
// diversify to longer, higher cost, less liquid paths.
//
// Issue: https://github.com/lightningdevkit/rust-lightning/issues/3685
pub const MAX_INTERCEPT_HINTS: usize = 1;

/// How long a command waits for a sync it requested before giving up.
pub const SYNC_TIMEOUT: Duration = Duration::from_secs(27);
const_assert!(
    SYNC_TIMEOUT.as_millis() < timeout::client::DEFAULT_TIMEOUT.as_millis()
);

/// Async closure that checks whether a user with the given [`UserPk`] exists.
pub type UserExistsFn = Arc<
    dyn Fn(UserPk) -> Pin<Box<dyn Future<Output = anyhow::Result<bool>> + Send>>
        + Send
        + Sync,
>;

/// Specifies whether it is the user node or the LSP calling the
/// [`create_invoice`] fn. There are some differences between how the user node
/// and LSP generate invoices which this tiny enum makes clearer.
pub enum CreateInvoiceCaller<'a> {
    /// When a user node calls [`create_invoice`], it must provide an
    /// [`LspInfo`], which is required for generating a [`RouteHintHop`] for
    /// receiving a payment (possibly while offline, or over a JIT channel)
    /// routed to us by the LSP.
    ///
    /// [`RouteHintHop`]: lightning::routing::router::RouteHintHop
    UserNode {
        lsp_info: &'a LspInfo,
        intercept_scids: &'a [Scid],
        /// Async closure to check whether a given [`UserPk`] exists.
        user_exists_fn: &'a UserExistsFn,
        partners: &'a PartnersInfo,
    },
    Lsp,
}

/// Whether the user node or the LSP is paying. Only the user node can charge
/// a partner fee.
pub enum PayCaller<'a> {
    UserNode {
        /// Our first hop.
        lsp_info: &'a LspInfo,
        /// Async closure to check whether a given [`UserPk`] exists.
        user_exists_fn: &'a UserExistsFn,
        partners: &'a PartnersInfo,
        /// The payer, used to validate the partner fee fields.
        user_pk: &'a UserPk,
    },
    Lsp,
}

impl PayCaller<'_> {
    /// The LSP, if a user node is paying through it.
    fn lsp_info(&self) -> Option<&LspInfo> {
        match self {
            Self::UserNode {
                lsp_info,
                user_exists_fn: _,
                partners: _,
                user_pk: _,
            } => Some(lsp_info),
            Self::Lsp => None,
        }
    }

    fn offer_first_hop_fees(
        &self,
        blinded_paths: &[BlindedPaymentPath],
        network_graph: &NetworkGraphType,
    ) -> FirstHopFeePolicy {
        // LSP doesn't pay first-hop fees
        let Some(lsp_info) = self.lsp_info() else {
            return FirstHopFeePolicy::ZERO;
        };

        // When the LSP introduces a blinded path, it forwards what it receives
        // less its relay fee, so it can't keep a first-hop fee.
        // TODO(phlip9): Charge Lexe-to-Lexe offers a fee, which the payer tells
        // the LSP to subtract when it intercepts the payment.
        let lsp_node_pk = &lsp_info.node_pk;
        let lsp_node_id = NodeId::from_pubkey(&lsp_node_pk.0);
        let graph = network_graph.read_only();
        let lsp_introduces_path =
            blinded_paths
                .iter()
                .any(|path| match path.introduction_node() {
                    IntroductionNode::NodeId(node_id) =>
                        node_id == lsp_node_pk.as_inner(),
                    IntroductionNode::DirectedShortChannelId(..) =>
                        path.public_introduction_node_id(&graph)
                            == Some(&lsp_node_id),
                });

        if lsp_introduces_path {
            FirstHopFeePolicy::ZERO
        } else {
            FirstHopFeePolicy::DEFAULT
        }
    }

    async fn validate_and_compute_first_hop_fees(
        &self,
        partner_pk: Option<&UserPk>,
        partner_prop_fee: Option<Ppm>,
        partner_base_fee: Option<Amount>,
        amount: Amount,
        payee_node_pk: NodePk,
    ) -> anyhow::Result<(Option<PartnerFeeFields>, FirstHopFeePolicy)> {
        match self {
            // LSP doesn't pay first-hop fees
            Self::Lsp => {
                ensure!(
                    partner_pk.is_none()
                        && partner_prop_fee.is_none()
                        && partner_base_fee.is_none(),
                    "Partner fees are unsupported for the LSP"
                );
                Ok((None, FirstHopFeePolicy::ZERO))
            }
            Self::UserNode {
                lsp_info,
                user_exists_fn,
                partners,
                user_pk,
            } => {
                match partner_pk {
                    Some(partner_pk) => {
                        if payee_node_pk == lsp_info.node_pk {
                            bail!("Can't set a partner fee when paying LSP");
                        }
                        let pff = validate::outbound_partner_fee(
                            user_exists_fn,
                            partners,
                            amount,
                            user_pk,
                            partner_pk,
                            partner_prop_fee,
                            partner_base_fee,
                        )
                        .await?;
                        let policy = FirstHopFeePolicy {
                            base_fee: partner_base_fee.unwrap_or(Amount::ZERO),
                            prop_fee: partner_prop_fee.unwrap_or(Ppm::ZERO),
                            // Lexe's minimum fee still applies.
                            min_fee: FirstHopFeePolicy::DEFAULT.min_fee,
                        };
                        Ok((Some(pff), policy))
                    }
                    None => {
                        ensure!(
                            partner_prop_fee.is_none()
                                && partner_base_fee.is_none(),
                            "Must include a `partner_pk` in order to set \
                            partner fees"
                        );
                        if payee_node_pk == lsp_info.node_pk {
                            return Ok((None, FirstHopFeePolicy::ZERO));
                        }
                        Ok((None, FirstHopFeePolicy::DEFAULT))
                    }
                }
            }
        }
    }
}

#[instrument(skip_all, name = "(node-info)")]
pub fn node_info<CM, PM, PS, RMH>(
    version: semver::Version,
    measurement: Measurement,
    user_pk: UserPk,
    channel_manager: &CM,
    peer_manager: &PM,
    wallet: &OnchainWallet,
    chain_monitor: &LexeChainMonitorType<PS>,
    channels: &[ChannelDetails],
    lsp_fees: Option<LspFees>,
) -> NodeInfo
where
    CM: LexeChannelManager<PS>,
    PM: LexePeerManager<CM, PS, RMH>,
    PS: LexePersister,
    RMH: RoutingMessageHandler,
{
    let node_pk = NodePk(channel_manager.get_our_node_id());
    let num_peers = peer_manager.list_peers().len();
    let num_channels = channels.len();

    let (lightning_balance, num_usable_channels) =
        balance::all_channel_balances(chain_monitor, channels, lsp_fees);

    let onchain_balance = wallet.get_balance();
    let best_block_height = channel_manager.current_best_block().height;

    NodeInfo {
        version,
        measurement,
        user_pk,
        node_pk,
        num_peers,
        num_usable_channels,
        num_channels,
        lightning_balance,
        onchain_balance,
        best_block_height,
    }
}

#[instrument(skip_all, name = "(list-channels)")]
pub fn list_channels<PS: LexePersister>(
    network_graph: &NetworkGraphType,
    chain_monitor: &LexeChainMonitorType<PS>,
    channels: impl IntoIterator<Item = ChannelDetails>,
) -> anyhow::Result<ListChannelsResponse> {
    let read_only_network_graph = network_graph.read_only();

    let channels = channels
        .into_iter()
        .map(|channel| {
            let channel_id = channel.channel_id;
            let channel_balance =
                balance::balance_from_channel(chain_monitor, &channel)?;

            let counterparty_node_id =
                NodeId::from_pubkey(&channel.counterparty.node_id);
            let counterparty_alias = read_only_network_graph
                .node(&counterparty_node_id)
                .and_then(|node_info| node_info.announcement_info.as_ref())
                // The Display impl here handles non-printable chars safely.
                .map(|ann_info| ann_info.alias().to_string());

            LxChannelDetails::from_ldk(
                channel,
                channel_balance,
                counterparty_alias,
            )
            .context(channel_id)
        })
        .collect::<anyhow::Result<Vec<LxChannelDetails>>>()
        .context("Error listing channel details")?;
    Ok(ListChannelsResponse { channels })
}

/// Channel reserve policy for an outbound channel's counterparty.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum CounterpartyReserve {
    /// Use LDK's normal reserve policy.
    Normal,
    /// Grant zero reserve if the peer supports zero-fee commitments.
    ZeroIfSupported,
}

/// Open and fund a new channel with `channel_value` and `counterparty_node_pk`.
///
/// After checking that we have enough balance for the new channel, we'll await
/// on `ensure_counterparty_connected()`, which should proactively try to
/// connect to the new channel counterparty if we're not already connected.
///
/// Once the new channel is registered with LDK, we wait for the channel to
/// become `Pending` (success) or `Closed` (failure). If the new channel
/// `is_jit_channel` (an LSP->User JIT channel), it will wait for full channel
/// `Ready`.
#[instrument(skip_all, name = "(open-channel)")]
pub async fn open_channel<CM, PS, F>(
    channel_manager: &CM,
    persister: &PS,
    channel_events_bus: &EventsBus<ChannelEvent>,
    wallet: &OnchainWallet,
    ensure_counterparty_connected: impl FnOnce() -> F,
    user_channel_id: UserChannelId,
    channel_value: Amount,
    counterparty_node_pk: &NodePk,
    counterparty_reserve: CounterpartyReserve,
    user_config: UserConfig,
    is_jit_channel: bool,
    push_amount: Option<Amount>,
) -> anyhow::Result<OpenChannelResponse>
where
    CM: LexeChannelManager<PS>,
    PS: LexePersister,
    F: Future<Output = anyhow::Result<PeerDetails>>,
{
    info!(
        %counterparty_node_pk, %user_channel_id,
        %channel_value, ?push_amount, %is_jit_channel, ?counterparty_reserve,
        "Opening channel"
    );

    // Check if we've already opened a channel with this `user_channel_id`.
    //
    // NOTE(phlip9): The idempotency here is not perfect; there's still a race
    // if we send multiple `open_channel` requests with the same
    // `user_channel_id` concurrently. But we mostly care about serial retries,
    // for which this is good enough^tm.
    {
        // Start listening for channel events. Do this before we look at our
        // channels so we pick up any events that occur while we're looking.
        let mut channel_events_rx = channel_events_bus.subscribe();

        let uid = user_channel_id.to_u128();
        let maybe_channel = channel_manager
            .list_channels_with_counterparty(&counterparty_node_pk.0)
            .into_iter()
            .find(|channel| channel.user_channel_id == uid);

        // Check if there's an existing channel with this `user_channel_id`.
        if let Some(channel) = maybe_channel {
            let temp_channel_id = lightning::ln::types::ChannelId::from(
                user_channel_id.derive_temporary_channel_id(),
            );

            // If the channel doesn't have the `temp_channel_id` anymore, it
            // must be `Pending`. We can return it.
            let channel_id = channel.channel_id;
            if channel_id != temp_channel_id {
                // If it's a JIT channel, it also needs to be `Ready`
                #[allow(clippy::nonminimal_bool)] // More readable IMO
                if !is_jit_channel
                    || (is_jit_channel && channel.is_channel_ready)
                {
                    return Ok(OpenChannelResponse {
                        channel_id: ChannelId::from(channel_id),
                    });
                }
            }

            // Wait for the next relevant channel event with this
            // `user_channel_id`.
            return wait_for_our_channel_open_event(
                &mut channel_events_rx,
                is_jit_channel,
                &user_channel_id,
            )
            .await;
        }

        // No existing channel, proceed normally.
    }

    // Check if we actually have enough on-chain funds for this channel +
    // on-chain fees. This check isn't safety critical; it just lets us quickly
    // avoid a lot of unnecessary work.
    let _fees = wallet.preflight_channel_funding_tx(channel_value)?;

    // `ArchivedChannelAliasGuard` refuses the new channel's monitor until the
    // archived channel IDs are loaded, which is deferred to here to keep
    // startup fast.
    persister::load_archived_monitors(persister).await?;

    // Ensure channel counterparty is connected.
    let peer_details = ensure_counterparty_connected()
        .await
        .context("Failed to connect to channel counterparty")?;

    // Start listening for channel events. Do this before we notify LDK so we
    // definitely pick up any events.
    let mut channel_events_rx = channel_events_bus.subscribe();

    // Tell LDK to start the open channel process.
    let push_msat = push_amount.map(|a| a.msat()).unwrap_or(0);
    let temp_channel_id = lightning::ln::types::ChannelId::from(
        user_channel_id.derive_temporary_channel_id(),
    );
    // Whether to grant the remote peer zero channel reserve. This allows the
    // counterparty to spend their full balance, all the way to 0, and attempt
    // to force-close the channel with a revoked commitment *for free*, since
    // they have nothing at stake.
    let grant_zero_reserve = match counterparty_reserve {
        CounterpartyReserve::Normal => false,
        CounterpartyReserve::ZeroIfSupported => peer_details
            .init_features
            .supports_anchor_zero_fee_commitments(),
    };
    let create_channel_result = if grant_zero_reserve {
        channel_manager.create_channel_to_trusted_peer_0reserve(
            counterparty_node_pk.0,
            channel_value.sats_u64(),
            push_msat,
            user_channel_id.to_u128(),
            Some(temp_channel_id),
            Some(user_config),
        )
    } else {
        channel_manager.create_channel(
            counterparty_node_pk.0,
            channel_value.sats_u64(),
            push_msat,
            user_channel_id.to_u128(),
            Some(temp_channel_id),
            Some(user_config),
        )
    };
    create_channel_result
        .map_err(|e| anyhow!("Failed to create channel: {e:?}"))?;

    // Wait for the next relevant channel event with this `user_channel_id`.
    wait_for_our_channel_open_event(
        &mut channel_events_rx,
        is_jit_channel,
        &user_channel_id,
    )
    .await
}

/// Wait for the next relevant channel event for a new `open_channel` with this
/// `user_channel_id`.
///
/// For JIT channel opens, we specifically wait for `Ready` since the channel
/// opens quickly. For regular opens, we return on any channel event.
async fn wait_for_our_channel_open_event(
    channel_events_rx: &mut EventsRx<ChannelEvent>,
    is_jit_channel: bool,
    user_channel_id: &UserChannelId,
) -> anyhow::Result<OpenChannelResponse> {
    let channel_event = channel_events_rx
        .recv_filtered(|event| {
            if event.user_channel_id() != user_channel_id {
                return false;
            }

            if is_jit_channel {
                // JIT channels open quickly; skip Pending, wait for Ready
                matches!(
                    event,
                    ChannelEvent::Ready { .. } | ChannelEvent::Closed { .. }
                )
            } else {
                // Regular opens: return on any event
                true
            }
        })
        .apply(|fut| tokio::time::timeout(Duration::from_secs(15), fut))
        .await
        .context("Waiting for channel event")?;

    match channel_event {
        ChannelEvent::Pending { .. } =>
            debug!(%user_channel_id, "Received ChannelEvent::Pending"),
        ChannelEvent::Ready { .. } =>
            debug!(%user_channel_id, "Received ChannelEvent::Ready"),
        ChannelEvent::Closed { reason, .. } =>
            return Err(anyhow!("Channel open failed: {reason}")),
    }

    Ok(OpenChannelResponse {
        channel_id: *channel_event.channel_id(),
    })
}

/// Check if we actually have enough on-chain funds for this channel and return
/// the on-chain fees required.
pub async fn open_channel_preflight(
    wallet: &OnchainWallet,
    req: OpenChannelPreflightRequest,
) -> anyhow::Result<OpenChannelPreflightResponse> {
    let fee_estimate = wallet.preflight_channel_funding_tx(req.value)?;
    Ok(OpenChannelPreflightResponse { fee_estimate })
}

/// Close a channel and wait for the corresponding [`Event::ChannelClosed`].
///
/// For a co-operative channel close, we'll first call
/// `ensure_counterparty_connected`, which should proactively connect to the
/// counterparty (if not already connected).
///
/// If `req.force_close` is set, this will begin channel force closure, without
/// first trying to connect to the counterparty.
///
/// If `req.maybe_counterparty` is unset, we'll look it up from the channels
/// list. Note that this is somewhat expensive--ideally the caller should
/// provide the channel counterparty.
///
/// [`Event::ChannelClosed`]: lightning::events::Event::ChannelClosed
#[instrument(skip_all, name = "(close-channel)")]
pub async fn close_channel<CM, PS, F>(
    channel_manager: &CM,
    channel_events_bus: &EventsBus<ChannelEvent>,
    ensure_counterparty_connected: impl FnOnce(NodePk) -> F,
    req: CloseChannelRequest,
) -> anyhow::Result<()>
where
    CM: LexeChannelManager<PS>,
    PS: LexePersister,
    F: Future<Output = anyhow::Result<()>>,
{
    let CloseChannelRequest {
        channel_id,
        force_close,
        maybe_counterparty,
    } = req;
    let lx_channel_id = channel_id;
    let ln_channel_id = lightning::ln::types::ChannelId::from(lx_channel_id);

    info!(%channel_id, ?force_close, "closing channel");

    // Lookup the counterparty's NodePk from our channels, if the request
    // didn't specify.
    let counterparty = maybe_counterparty
        .or_else(|| {
            // TODO(phlip9): this is fairly inefficient...
            channel_manager
                .list_channels()
                .into_iter()
                .find(|c| c.channel_id.0 == channel_id.0)
                .map(|c| NodePk(c.counterparty.node_id))
        })
        .context("No channel exists with this channel id")?;

    // Before cooperatively closing the channel, we need to ensure we're
    // connected with the counterparty.
    if !force_close {
        ensure_counterparty_connected(counterparty)
            .await
            .with_context(|| format!("{counterparty}"))
            .context("Failed to connect to channel counterparty")?;
    }

    // Start subscribing to `ChannelEvent`s.
    let mut channel_events_rx = channel_events_bus.subscribe();

    // Tell the channel manager to begin co-op or forced channel close.
    if !force_close {
        // Co-operative close
        channel_manager
            .close_channel(&ln_channel_id, &counterparty.0)
            .map_err(|e| anyhow!("{e:?}"))
            .context("Channel manager failed to begin coop channel close")?;
    } else {
        // Force close
        let error_msg = "User-initiated force close".to_owned();
        channel_manager
            .force_close_broadcasting_latest_txn(
                &ln_channel_id,
                &counterparty.0,
                error_msg,
            )
            .map_err(|e| anyhow!("{e:?}"))
            .context("Channel manager failed to force close channel")?;
    }

    // Wait for the corresponding ChannelClosed event
    channel_events_rx
        .recv_filtered(|event| {
            matches!(
                event,
                ChannelEvent::Closed { channel_id, .. }
                    if channel_id == &lx_channel_id,
            )
        })
        .apply(|fut| tokio::time::timeout(Duration::from_secs(15), fut))
        .await
        .context("Waiting for channel close event")?;

    // TODO(phlip9): return txid so user can track close
    info!(%channel_id, "channel closed");

    Ok(())
}

/// Estimate the on-chain fees required to close this channel.
pub async fn close_channel_preflight<CM, PS>(
    channel_manager: &CM,
    chain_monitor: &LexeChainMonitorType<PS>,
    fee_estimates: &FeeEstimates,
    req: CloseChannelPreflightRequest,
) -> anyhow::Result<CloseChannelPreflightResponse>
where
    CM: LexeChannelManager<PS>,
    PS: LexePersister,
{
    let channels = match &req.maybe_counterparty {
        Some(counterparty) =>
            channel_manager.list_channels_with_counterparty(&counterparty.0),
        None => channel_manager.list_channels(),
    };
    let channel = channels
        .into_iter()
        .find(|chan| chan.channel_id.0 == req.channel_id.0)
        .context("No channel with this id")?;

    // If we haven't negotiated a funding_txo, the channel is free to close.
    let monitor = chain_monitor.get_monitor(channel.channel_id).ok();
    let monitor = match monitor {
        Some(x) => x,
        None =>
            return Ok(CloseChannelPreflightResponse {
                fee_estimate: Amount::ZERO,
            }),
    };

    // TODO(phlip9): handle force_close=true
    let fee_estimate =
        close_fee::our_close_tx_fees_sats(fee_estimates, &channel, monitor);
    let fee_estimate = Amount::try_from_sats_u64(fee_estimate)?;

    // TODO(phlip9): include est. blocks to confirmation? Esp. for force close.
    Ok(CloseChannelPreflightResponse { fee_estimate })
}

/// Uses the given `[bdk|ldk]_resync_tx` to retrigger BDK and LDK sync, and
/// returns once sync has either completed or timed out.
pub async fn resync(
    req: ResyncRequest,
    bdk_resync_tx: &mpsc::Sender<BdkSyncRequest>,
    ldk_resync_tx: &mpsc::Sender<oneshot::Sender<()>>,
) -> anyhow::Result<Empty> {
    let (bdk_tx, bdk_rx) = oneshot::channel();
    let bdk_sync_req = BdkSyncRequest {
        full_sync: req.full_sync,
        spk: None,
        tx: bdk_tx,
    };
    bdk_resync_tx
        .try_send(bdk_sync_req)
        .map_err(|_| anyhow!("Failed to retrigger BDK sync"))?;
    let (ldk_tx, ldk_rx) = oneshot::channel();
    ldk_resync_tx
        .try_send(ldk_tx)
        .map_err(|_| anyhow!("Failed to retrigger LDK sync"))?;

    let bdk_fut = tokio::time::timeout(SYNC_TIMEOUT, bdk_rx);
    let ldk_fut = tokio::time::timeout(SYNC_TIMEOUT, ldk_rx);
    let (try_bdk, try_ldk) = tokio::join!(bdk_fut, ldk_fut);
    try_bdk
        .context("BDK sync timed out")?
        .context("BDK recv errored")?;
    try_ldk
        .context("LDK sync timed out")?
        .context("LDK recv errored")?;

    debug!("resync successful");
    Ok(Empty {})
}

#[instrument(skip_all, name = "(create-invoice)")]
pub async fn create_invoice<CM, PS, FRA>(
    req: CreateInvoiceRequest,
    user_pk: &UserPk,
    channel_manager: &CM,
    keys_manager: &LexeKeysManager,
    payments_manager: &PaymentsManager<CM, PS, FRA>,
    caller: CreateInvoiceCaller<'_>,
    network: Network,
    client_pk: Option<ClientPk>,
) -> anyhow::Result<CreateInvoiceResponse>
where
    CM: LexeChannelManager<PS>,
    PS: LexePaymentsPersister,
    FRA: LexeFiatRatesApi,
{
    match req.amount {
        Some(amount) =>
            info!("Handling create_invoice command for {amount} sats"),
        None => info!("Handling create_invoice command for any amount"),
    }

    let cltv_expiry = match caller {
        CreateInvoiceCaller::UserNode { .. } =>
            constants::USER_MIN_FINAL_CLTV_EXPIRY_DELTA,
        CreateInvoiceCaller::Lsp => constants::LSP_MIN_FINAL_CLTV_EXPIRY_DELTA,
    };

    // Ensure that description and description_hash are mutually
    // exclusive. rust-lightning crate enforces this constraint.
    if req.description.is_some() && req.description_hash.is_some() {
        return Err(anyhow!(
            "Cannot specify both description and description_hash"
        ));
    }

    // Enforce maximum invoice expiration
    let max_expiration_secs = CreateInvoiceRequest::MAX_EXPIRATION_SECS;
    if req.expiration_secs > max_expiration_secs {
        let max_secs = max_expiration_secs;
        return Err(anyhow!(
            "Invoice expiration exceeds maximum duration of {max_secs}s"
        ));
    }
    let expiration_dur = Duration::from_secs(u64::from(req.expiration_secs));

    // We persist our own payment metadata, so we have no use for this.
    let payment_metadata = None;

    // We use ChannelManager::create_inbound_payment because this method allows
    // the channel manager to store the hash and preimage for us, instead of
    // having to manage a separate inbound payments storage outside of LDK.
    // NOTE that `handle_payment_claimable` will panic if the payment preimage
    // is not known by (and therefore cannot be provided by) LDK.
    let (hash, secret, empty_metadata) = channel_manager
        .create_inbound_payment(
            req.amount.map(|amt| amt.msat()),
            req.expiration_secs,
            Some(cltv_expiry),
            payment_metadata,
        )
        .map_err(|()| anyhow!("Supplied amount > total bitcoin supply!"))?;
    if empty_metadata.is_some() {
        debug_panic_release_log!("We don't attach any payment metadata");
    }

    let payment_metadata = None;
    let preimage = channel_manager
        .get_payment_preimage_decrypt_metadata(hash, secret, payment_metadata)
        .map_err(|e| anyhow!("Could not get preimage: {e:?}"))?;

    let currency = Currency::from(network);

    let our_node_pk = channel_manager.get_our_node_id();

    // Add most parts of the invoice, except for the route hints.
    // This is modeled after lightning_invoice's internal utility function
    // _create_invoice_from_channelmanager_and_duration_since_epoch_with_payment_hash
    let builder = InvoiceBuilder::new(currency); // <D, H, T, C, S>
    #[rustfmt::skip]
    let builder = if let Some(description_hash) = req.description_hash {
        let description_hash = sha256::Hash::from_slice(&description_hash)
            .expect("Should never fail with [u8;32]");
        builder.description_hash(description_hash)               // D: False -> True
    } else {
        builder.description(req.description.unwrap_or_default()) // D: False -> True
    };

    #[rustfmt::skip] // Nicer for the generic annotations to be aligned
    let mut builder = builder
        .payment_hash(hash)                                      // H: False -> True
        .current_timestamp()                                     // T: False -> True
        .min_final_cltv_expiry_delta(u64::from(cltv_expiry))     // C: False -> True
        .payment_secret(secret)                                  // S: False -> True
        .basic_mpp()                                             // S: _ -> True
        .expiry_time(expiration_dur)
        .payee_pub_key(our_node_pk);

    if let Some(amount) = req.amount {
        builder = builder.amount_milli_satoshis(amount.invoice_safe_msat()?);
    }

    if let CreateInvoiceCaller::UserNode {
        intercept_scids, ..
    } = &caller
    {
        ensure!(
            !intercept_scids.is_empty(),
            "User node must include intercept hints to receive payments"
        );
    }

    // Construct the route hint(s).
    let route_hints = match &caller {
        // If the LSP is calling create_invoice, include no hints and let
        // the sender route to us by looking at the lightning network graph.
        CreateInvoiceCaller::Lsp => Vec::new(),
        // If a user node is calling create_invoice, always include at least one
        // intercept hint. We do this even when the user already has a channel
        // with enough balance to service the payment, because it allows the LSP
        // to intercept the HTLC and wake the user if a payment comes in while
        // the user is offline.
        CreateInvoiceCaller::UserNode {
            lsp_info,
            intercept_scids,
            ..
        } => {
            let channels = channel_manager.list_channels();

            // If there are multiple intercept scids, just pick the last one, as
            // it is likely the most recently generated.
            let intercept_scid = intercept_scids
                .last()
                .context("No intercept SCID provided")
                .inspect_err(|err| debug_panic_release_log!("{err:#}"))?;

            // Build the last hop hint for the payer to route with.
            let last_hop_hint =
                LastHopHint::new(lsp_info, *intercept_scid, &channels);
            debug!("Including route hint: {last_hop_hint}");
            last_hop_hint.invoice_route_hints()
        }
    };
    for hint in route_hints {
        builder = builder.private_route(hint);
    }

    // Build, sign, and return the invoice
    let raw_invoice =
        builder.build_raw().context("Could not build raw invoice")?;
    let recipient = Recipient::Node;
    let raw_invoice_signature = keys_manager
        .sign_invoice(&raw_invoice, recipient)
        .map_err(|()| anyhow!("Failed to sign invoice"))?;
    let signed_raw_invoice = raw_invoice
        .sign(|_| Ok::<_, Infallible>(raw_invoice_signature))
        .expect("Infallible");
    let invoice = Bolt11Invoice::from_signed(signed_raw_invoice)
        .map(Invoice)
        .context("Invoice was semantically incorrect")?;

    // If a partner is setting the payment fee, validate and compute their
    // revshare.
    let partner_fee = match (&req.partner_pk, &caller) {
        (
            Some(partner_pk),
            CreateInvoiceCaller::UserNode {
                user_exists_fn,
                partners,
                ..
            },
        ) => {
            let partner_fee = validate::inbound_partner_fee(
                user_exists_fn,
                partners,
                req.amount,
                user_pk,
                partner_pk,
                req.partner_prop_fee,
                req.partner_base_fee,
            )
            .await?;
            Some(partner_fee)
        }
        (Some(_), CreateInvoiceCaller::Lsp) =>
            bail!("partner fees unsupported"),
        (None, _) => {
            ensure!(
                req.partner_prop_fee.is_none()
                    && req.partner_base_fee.is_none(),
                "You must include a `partner_pk` in order to set partner fees"
            );
            None
        }
    };

    req.kind.expect_rail_or_unknown(PaymentRail::Invoice)?;
    let iipwm = InboundInvoicePaymentV2::new(
        invoice.clone(),
        hash.into(),
        secret.into(),
        preimage.into(),
        req.kind,
        req.lud12_comment,
        req.personal_note,
        partner_fee,
        client_pk,
        req.metadata,
    )
    .context("Failed to create payment")?;
    let pwm = iipwm.into_enum();
    let retry = None;
    let new = payments_manager
        .new_payment(pwm, retry)
        .await
        .context("Could not register new payment")?;
    let created_index = match new {
        NewPaymentResult::New(index) => index,
        NewPaymentResult::Exists(_) =>
            return Err(anyhow!("Invoice already exists somehow??"))?,
    };

    info!(%hash, "Success: Generated invoice");

    Ok(CreateInvoiceResponse {
        invoice,
        created_index: Some(created_index),
    })
}

/// A mirror of [`PayInvoiceRequest`] without `ldk_route`, which is
/// deserialized, validated, and passed separately at the handler boundary.
pub struct PayInvoiceRequestInner {
    pub invoice: Invoice,
    pub fallback_amount: Option<Amount>,
    pub lud12_comment: Option<BoundedString>,
    pub personal_note: Option<BoundedString>,
    pub kind: PaymentKind,
    pub partner_pk: Option<UserPk>,
    pub partner_prop_fee: Option<Ppm>,
    pub partner_base_fee: Option<Amount>,
    pub metadata: Option<OpaqueMetadata>,
    pub wait_timeout: Option<Duration>,
    pub fee_limit: Option<Amount>,
}

impl From<PayInvoiceRequest> for PayInvoiceRequestInner {
    fn from(req: PayInvoiceRequest) -> Self {
        let PayInvoiceRequest {
            invoice,
            fallback_amount,
            lud12_comment,
            personal_note,
            kind,
            ldk_route: _,
            partner_pk,
            partner_prop_fee,
            partner_base_fee,
            metadata,
            wait_timeout,
            fee_limit,
        } = req;
        Self {
            invoice,
            fallback_amount,
            lud12_comment,
            personal_note,
            kind,
            partner_pk,
            partner_prop_fee,
            partner_base_fee,
            metadata,
            wait_timeout,
            fee_limit,
        }
    }
}

/// Pay an invoice. If `req.wait_timeout` is set, wait up to that long, capped
/// at [`MAX_PAYMENT_WAIT`] after starting, for the payment to finalize.
#[instrument(skip_all, name = "(pay-invoice)")]
pub async fn pay_invoice<CM, PS, FRA>(
    req: PayInvoiceRequestInner,
    caller: PayCaller<'_>,
    ldk_route: Option<LdkRouteValues>,
    router: &RouterType,
    channel_manager: &CM,
    payments_manager: &PaymentsManager<CM, PS, FRA>,
    network_graph: &NetworkGraphType,
    chain_monitor: &LexeChainMonitorType<PS>,
    client_pk: Option<ClientPk>,
) -> anyhow::Result<PayInvoiceResponse>
where
    CM: LexeChannelManager<PS>,
    PS: LexePaymentsPersister,
    FRA: LexeFiatRatesApi,
{
    let start = Instant::now();
    let id = PaymentId::Lightning(req.invoice.payment_hash());
    let wait_timeout = req.wait_timeout;
    let resp = pay_invoice_start(
        req,
        caller,
        ldk_route,
        router,
        channel_manager,
        payments_manager,
        network_graph,
        chain_monitor,
        client_pk,
    )
    .await?;
    wait_for_payment(payments_manager, &id, start, wait_timeout).await;
    Ok(resp)
}

/// Register and send an invoice payment, or find the existing one.
async fn pay_invoice_start<CM, PS, FRA>(
    req: PayInvoiceRequestInner,
    caller: PayCaller<'_>,
    ldk_route: Option<LdkRouteValues>,
    router: &RouterType,
    channel_manager: &CM,
    payments_manager: &PaymentsManager<CM, PS, FRA>,
    network_graph: &NetworkGraphType,
    chain_monitor: &LexeChainMonitorType<PS>,
    client_pk: Option<ClientPk>,
) -> anyhow::Result<PayInvoiceResponse>
where
    CM: LexeChannelManager<PS>,
    PS: LexePaymentsPersister,
    FRA: LexeFiatRatesApi,
{
    // Preflight the invoice payment (verify and route).
    let preflighted = pay_invoice_preflight_inner(
        req,
        caller,
        ldk_route,
        router,
        channel_manager,
        payments_manager,
        network_graph,
        chain_monitor,
        client_pk,
    )
    .await?;

    let (
        oipwm,
        intended_amount,
        ldk_route,
        first_hop_fee,
        first_hop_fee_policy,
        fee_limit,
    ) = match preflighted {
        PreflightedPayInvoice::Exists { oipwm } => {
            let created_at =
                oipwm.payment.created_at.context("Missing created_at")?;
            return Ok(PayInvoiceResponse { created_at });
        }
        PreflightedPayInvoice::Ready {
            oipwm,
            intended_amount,
            ldk_route,
            lx_route: _,
            first_hop_fee,
            first_hop_fee_policy,
            fee_limit,
        } => (
            oipwm,
            intended_amount,
            ldk_route,
            first_hop_fee,
            first_hop_fee_policy,
            fee_limit,
        ),
    };
    let id = oipwm.payment.id();

    // Extract invoice for retry state. For outbound invoice payments, the
    // invoice should always be present in metadata.
    let invoice = oipwm
        .metadata
        .invoice
        .clone()
        .map(LnInvoice::Bolt11)
        .expect("Outbound invoice payment must have invoice in metadata");

    // Pre-flight looks good, now we can register this payment in the Lexe
    // payments manager. This also checks the caller's budget.
    let pwm = oipwm.into_enum();
    let retry = RetryParams {
        invoice: invoice.clone(),
        amount: intended_amount,
        first_hop_fee_policy,
        fee_limit,
        first_hop_fee,
    };
    let new = payments_manager.new_payment(pwm, Some(retry)).await?;

    // Idempotency: return existing payment if already paid.
    let created_at = match new {
        NewPaymentResult::New(index) => index.created_at,
        NewPaymentResult::Exists(index) =>
            return Ok(PayInvoiceResponse {
                created_at: index.created_at,
            }),
    };

    send_first_attempt(
        channel_manager,
        payments_manager,
        id,
        &invoice,
        ldk_route,
    )
    .await?;
    Ok(PayInvoiceResponse { created_at })
}

/// Send a newly registered payment's first attempt with Lexe-managed retries.
/// If LDK rejects the send, it doesn't track the payment and won't emit
/// `PaymentFailed`, so we fail the payment here.
async fn send_first_attempt<CM, PS, FRA>(
    channel_manager: &CM,
    payments_manager: &PaymentsManager<CM, PS, FRA>,
    id: PaymentId,
    invoice: &LnInvoice,
    route: Route,
) -> anyhow::Result<()>
where
    CM: LexeChannelManager<PS>,
    PS: LexePaymentsPersister,
    FRA: LexeFiatRatesApi,
{
    // TODO(phlip9): handle the case where we crash before the channel
    // manager persists. We'll be left with a payment that gets stuck `Pending`
    // -> `Abandoning` forever, since the `channel_manager` doesn't know about
    // it and so won't emit a `PaymentFailed` event to finalize.
    //
    // Maybe we can check `channel_manager.list_recent_payments()` sometime
    // after startup to see if we have any `Pending` or `Abandoning` LN payments
    // that aren't tracked by the CM?
    //
    // With send_payment_with_route, we track in-flight state in-memory.
    // Handle crash scenario where payment is in-flight but status is `Pending`.

    // If this request is canceled at an `.await` before
    // `send_payment_with_route`, the registered payment stays unsent and never
    // finalizes.
    let ldk_id = id
        .ldk_outbound_id()
        .context("Not an outbound Lightning payment")?;

    let recipient_fields = invoice
        .route_target()
        .recipient_onion(route.get_total_amount());
    let send_result = channel_manager.send_payment_with_route(
        route,
        invoice.payment_hash(),
        recipient_fields,
        ldk_id,
    );
    let err = match send_result {
        Ok(()) => {
            info!(%id, "Success: payment initiated with Lexe-managed retries");
            return Ok(());
        }
        Err(err) => err,
    };

    let failure = match err {
        // This should never happen because we should have already checked
        // for uniqueness when registering the new payment. If it somehow
        // does, we should let the first payment follow its course, and wait
        // for a PaymentSent or PaymentFailed event.
        RetryableSendFailure::DuplicatePayment =>
            bail!("Somehow got DuplicatePayment error ({id})"),
        RetryableSendFailure::PaymentExpired =>
            LxOutboundPaymentFailure::Expired,
        // If the user wants to retry, they'll need to ask the recipient to
        // generate a new invoice. TODO(max): Is this really what we want?
        RetryableSendFailure::RouteNotFound =>
            LxOutboundPaymentFailure::NoRoute,
        RetryableSendFailure::OnionPacketSizeExceeded =>
            LxOutboundPaymentFailure::MetadataTooLarge,
    };
    payments_manager
        .send_failed(id, failure)
        .await
        .with_context(|| format!("({err:?}) Could not register failure"))?;
    Err(anyhow!("LDK returned {err:?} ({id})"))
}

/// A mirror of [`PayInvoicePreflightResponse`] carrying a raw [`Route`],
/// which is serialized and signed at the handler boundary.
///
/// [`PayInvoicePreflightResponse`]: lexe_api::models::command::PayInvoicePreflightResponse
pub struct PayInvoicePreflightResponseInner {
    pub amount: Amount,
    pub fees: Amount,
    pub route: LxRoute,
    pub ldk_route: Route,
    pub first_hop_fee: Amount,
}

#[instrument(skip_all, name = "(pay-invoice-preflight)")]
pub async fn pay_invoice_preflight<CM, PS, FRA>(
    req: PayInvoicePreflightRequest,
    caller: PayCaller<'_>,
    router: &RouterType,
    channel_manager: &CM,
    payments_manager: &PaymentsManager<CM, PS, FRA>,
    network_graph: &NetworkGraphType,
    chain_monitor: &LexeChainMonitorType<PS>,
    client_pk: Option<ClientPk>,
) -> anyhow::Result<PayInvoicePreflightResponseInner>
where
    CM: LexeChannelManager<PS>,
    PS: LexePaymentsPersister,
    FRA: LexeFiatRatesApi,
{
    let req = PayInvoiceRequestInner {
        invoice: req.invoice,
        fallback_amount: req.fallback_amount,
        lud12_comment: None,
        // User note not relevant for pre-flight.
        personal_note: None,
        kind: req.kind,
        partner_pk: req.partner_pk,
        partner_prop_fee: req.partner_prop_fee,
        partner_base_fee: req.partner_base_fee,
        metadata: None,
        wait_timeout: None,
        fee_limit: req.fee_limit,
    };
    let ldk_route = None;
    let preflighted = pay_invoice_preflight_inner(
        req,
        caller,
        ldk_route,
        router,
        channel_manager,
        payments_manager,
        network_graph,
        chain_monitor,
        client_pk,
    )
    .await?;

    match preflighted {
        PreflightedPayInvoice::Exists { oipwm } => {
            use OutboundInvoicePaymentStatus::*;
            let msg = match oipwm.payment.status {
                Pending | Abandoning => "We're already paying this invoice.",
                Completed =>
                    "You already paid this invoice. \
                     Invoices can only be paid once.",
                Failed =>
                    "A previous attempt to pay this invoice failed. \
                     Please request a new invoice.",
            };
            Err(anyhow!(msg))
        }
        PreflightedPayInvoice::Ready {
            oipwm,
            ldk_route,
            lx_route,
            first_hop_fee,
            ..
        } => {
            let amount = oipwm.payment.amount;
            let fees = oipwm.payment.total_fees();

            // Reject up front if the payment wouldn't fit the caller's budget.
            if let Some(client_pk) = client_pk {
                let total = amount.saturating_add(fees);
                payments_manager.check_budget(client_pk, total).await?;
            }

            Ok(PayInvoicePreflightResponseInner {
                amount,
                fees,
                route: lx_route,
                ldk_route,
                first_hop_fee,
            })
        }
    }
}

/// Creates a [`CreateOfferRequest`] for an HBA (Human Bitcoin Address).
///
/// The resulting offer will have:
/// - Description: `"Pay to ₿{username}@lexe.app"`
/// - Issuer: `"₿{username}@lexe.app"`
pub fn hba_offer_request(
    username: &Username,
) -> anyhow::Result<CreateOfferRequest> {
    let issuer = BoundedString::new(username.human_bitcoin_address())
        .context("Issuer too long")?;
    let description = BoundedString::new(format!("Pay to {issuer}"))
        .context("Description too long")?;
    Ok(CreateOfferRequest {
        description: Some(description),
        min_amount: None,
        expiry_secs: None,
        max_quantity: None,
        issuer: Some(issuer),
    })
}

#[instrument(skip_all, name = "(create-offer)")]
pub async fn create_offer<CM, PS>(
    req: CreateOfferRequest,
    channel_manager: &CM,
) -> anyhow::Result<CreateOfferResponse>
where
    CM: LexeChannelManager<PS>,
    PS: LexePersister,
{
    // Create the initial `OfferBuilder` with:
    // + a blinded message path to us. built via
    //   `LexeMessageRouter::create_blinded_paths`.
    // + automatically derived offer metadata and signing keys.
    // + the given `max_quantity` (if unset, defaults to 1).
    let issuer = req
        .issuer
        .map(BoundedString::into_inner)
        .unwrap_or_else(|| "lexe.app".to_owned());
    let mut builder = channel_manager
        .create_offer_builder()
        .map_err(|e| anyhow!("Failed to create offer builder: {e:?}"))?
        .supported_quantity(req.max_quantity.unwrap_or(MaxQuantity::ONE).into())
        .issuer(issuer);

    // Set absolute expiry deadline if requested.
    if let Some(expiry_secs) = req.expiry_secs {
        let expiry = Duration::from_secs(u64::from(expiry_secs));
        let expires_at = TimestampMs::now().saturating_add(expiry);
        builder = builder.absolute_expiry(expires_at.to_duration());
    }

    // TODO(phlip9): don't add `chains` param when mainnet to save space

    // TODO(phlip9): can we condense the blinded path? default offer is ~489B.
    // right now the default offer blinded path has
    //   + ~  54B (1) introductory node pk (LSP NodePk, clear)
    //   + ~  54B (2) blinding point pk
    //   + ~  54B (3) blinded issuer signing pk (user NodePk, blinded)
    //   + ~ 137B (4) hop 1: blinded pk + 51 B encrypted payload
    //   + ~ 137B (5) hop 2: blinded pk + 51 B encrypted payload
    //   = ~ 436B blinded path overhead

    if let Some(min_amount) = req.min_amount {
        if min_amount == Amount::ZERO {
            return Err(anyhow!("Offer minimum amount can't be zero."));
        }
        builder = builder.amount_msats(min_amount.msat());
    }
    if let Some(description) = req.description {
        builder = builder.description(description.into_inner());
    }

    let offer = builder
        .build()
        .map(Offer)
        .map_err(|e| anyhow!("Failed to build offer: {e:?}"))?;

    Ok(CreateOfferResponse { offer })
}

/// Pay an offer. If `req.wait_timeout` is set, wait up to that long, capped at
/// [`MAX_PAYMENT_WAIT`] after starting, for the payment to finalize.
#[instrument(skip_all, name = "(pay-offer)")]
pub async fn pay_offer<CM, PS, FRA>(
    req: PayOfferRequest,
    caller: PayCaller<'_>,
    ldk_route: Option<LdkRouteValues>,
    router: &RouterType,
    channel_manager: &CM,
    offers_handler: &OffersHandler<CM>,
    payments_manager: &PaymentsManager<CM, PS, FRA>,
    network_graph: &NetworkGraphType,
    chain_monitor: &LexeChainMonitorType<PS>,
    client_pk: Option<ClientPk>,
) -> anyhow::Result<PayOfferResponse>
where
    CM: LexeChannelManager<PS>,
    PS: LexePaymentsPersister,
    FRA: LexeFiatRatesApi,
{
    let start = Instant::now();
    let id = PaymentId::OfferSend(req.client_payment_id);
    let wait_timeout = req.wait_timeout;
    let resp = pay_offer_start(
        req,
        caller,
        ldk_route,
        router,
        channel_manager,
        offers_handler,
        payments_manager,
        network_graph,
        chain_monitor,
        client_pk,
    )
    .await?;
    wait_for_payment(payments_manager, &id, start, wait_timeout).await;
    Ok(resp)
}

/// Register and send an offer payment, or find the existing one.
async fn pay_offer_start<CM, PS, FRA>(
    req: PayOfferRequest,
    caller: PayCaller<'_>,
    ldk_route: Option<LdkRouteValues>,
    router: &RouterType,
    channel_manager: &CM,
    offers_handler: &OffersHandler<CM>,
    payments_manager: &PaymentsManager<CM, PS, FRA>,
    network_graph: &NetworkGraphType,
    chain_monitor: &LexeChainMonitorType<PS>,
    client_pk: Option<ClientPk>,
) -> anyhow::Result<PayOfferResponse>
where
    CM: LexeChannelManager<PS>,
    PS: LexePaymentsPersister,
    FRA: LexeFiatRatesApi,
{
    let preflighted = pay_offer_preflight_inner(
        req,
        caller,
        ldk_route,
        router,
        channel_manager,
        offers_handler,
        payments_manager,
        network_graph,
        chain_monitor,
        client_pk,
    )
    .await?;

    let (
        oopwm,
        intended_amount,
        ldk_route,
        blinded_paths,
        first_hop_fee,
        first_hop_fee_policy,
        fee_limit,
    ) = match preflighted {
        PreflightedPayOffer::Exists { oopwm } => {
            let created_at =
                oopwm.payment.created_at.context("Missing created_at")?;
            return Ok(PayOfferResponse { created_at });
        }
        PreflightedPayOffer::Ready {
            oopwm,
            intended_amount,
            ldk_route,
            lx_route: _,
            blinded_paths,
            first_hop_fee,
            first_hop_fee_policy,
            fee_limit,
        } => (
            oopwm,
            intended_amount,
            ldk_route,
            blinded_paths,
            first_hop_fee,
            first_hop_fee_policy,
            fee_limit,
        ),
    };
    let id = oopwm.payment.id();
    let invoice = oopwm
        .metadata
        .bolt12_invoice
        .clone()
        .map(|invoice| LnInvoice::Bolt12 {
            invoice,
            blinded_paths,
        })
        .expect("Outbound offer payment must have invoice in metadata");

    // Pre-flight looks good, now we can register this payment in the Lexe
    // payments manager. This also checks the caller's budget.
    let pwm = oopwm.into_enum();
    let retry = RetryParams {
        invoice: invoice.clone(),
        amount: intended_amount,
        first_hop_fee_policy,
        fee_limit,
        first_hop_fee,
    };
    let new = payments_manager.new_payment(pwm, Some(retry)).await?;

    // Idempotency: return existing payment if already paid.
    let created_at = match new {
        NewPaymentResult::New(index) => index.created_at,
        NewPaymentResult::Exists(index) =>
            return Ok(PayOfferResponse {
                created_at: index.created_at,
            }),
    };

    send_first_attempt(
        channel_manager,
        payments_manager,
        id,
        &invoice,
        ldk_route,
    )
    .await?;
    Ok(PayOfferResponse { created_at })
}

/// If `wait_timeout` is set, wait for a just-paid payment to finalize, up to
/// [`MAX_PAYMENT_WAIT`] after `start`. A payment still pending at the deadline
/// doesn't fail the request: it was initiated, and callers can read its
/// current state.
async fn wait_for_payment<CM, PS, FRA>(
    payments_manager: &PaymentsManager<CM, PS, FRA>,
    id: &PaymentId,
    start: Instant,
    wait_timeout: Option<Duration>,
) where
    CM: LexeChannelManager<PS>,
    PS: LexePaymentsPersister,
    FRA: LexeFiatRatesApi,
{
    let Some(wait_timeout) = wait_timeout else {
        return;
    };
    let deadline = start + wait_timeout.min(MAX_PAYMENT_WAIT);
    // Bound the payment reads too, so we respond before the handler times out.
    let wait = payments_manager.wait_for_finalized(id, deadline);
    if let Ok(Err(err)) = tokio::time::timeout_at(deadline, wait).await {
        warn!(%id, "Failed to wait for payment: {err:#}");
    }
}

/// A mirror of [`PayOfferPreflightResponse`] carrying a raw [`Route`], which
/// is serialized and signed at the handler boundary.
///
/// [`PayOfferPreflightResponse`]: lexe_api::models::command::PayOfferPreflightResponse
pub struct PayOfferPreflightResponseInner {
    pub amount: Amount,
    pub fees: Amount,
    pub route: LxRoute,
    pub invoice: Bolt12Invoice,
    pub ldk_route: Route,
    pub first_hop_fee: Amount,
}

#[instrument(skip_all, name = "(pay-offer-preflight)")]
pub async fn pay_offer_preflight<CM, PS, FRA>(
    req: PayOfferPreflightRequest,
    caller: PayCaller<'_>,
    router: &RouterType,
    channel_manager: &CM,
    offers_handler: &OffersHandler<CM>,
    payments_manager: &PaymentsManager<CM, PS, FRA>,
    network_graph: &NetworkGraphType,
    chain_monitor: &LexeChainMonitorType<PS>,
    client_pk: Option<ClientPk>,
) -> anyhow::Result<PayOfferPreflightResponseInner>
where
    CM: LexeChannelManager<PS>,
    PS: LexePaymentsPersister,
    FRA: LexeFiatRatesApi,
{
    let req = PayOfferRequest {
        client_payment_id: req.client_payment_id,
        offer: req.offer,
        amount: req.amount,
        payer_note: req.payer_note,
        fee_limit: req.fee_limit,
        invoice: None,
        ldk_route: None,

        // User note, kind, metadata, and wait not relevant for pre-flight.
        personal_note: None,
        kind: PaymentKind::Offer,
        metadata: None,
        wait_timeout: None,
    };
    let ldk_route = None;

    let preflighted = pay_offer_preflight_inner(
        req,
        caller,
        ldk_route,
        router,
        channel_manager,
        offers_handler,
        payments_manager,
        network_graph,
        chain_monitor,
        client_pk,
    )
    .await?;

    match preflighted {
        PreflightedPayOffer::Exists { oopwm: _ } =>
            Err(anyhow!("This offer payment was already made")),
        PreflightedPayOffer::Ready {
            oopwm,
            intended_amount: _,
            ldk_route,
            lx_route,
            blinded_paths: _,
            first_hop_fee,
            first_hop_fee_policy: _,
            fee_limit: _,
        } => {
            let amount = oopwm.payment.amount;
            let fees = oopwm.payment.total_fees();

            // Reject up front if the payment wouldn't fit the caller's budget.
            if let Some(client_pk) = client_pk {
                let total = amount.saturating_add(fees);
                payments_manager.check_budget(client_pk, total).await?;
            }

            let invoice =
                oopwm.metadata.bolt12_invoice.as_deref().cloned().expect(
                    "Outbound offer payment must have invoice in metadata",
                );
            Ok(PayOfferPreflightResponseInner {
                amount,
                fees,
                route: lx_route,
                invoice,
                ldk_route,
                first_hop_fee,
            })
        }
    }
}

#[instrument(skip_all, name = "(pay-onchain)")]
pub async fn pay_onchain<CM, PS, FRA>(
    req: PayOnchainRequest,
    network: Network,
    wallet: &OnchainWallet,
    tx_broadcaster: &TxBroadcaster,
    payments_manager: &PaymentsManager<CM, PS, FRA>,
    client_pk: Option<ClientPk>,
) -> anyhow::Result<PayOnchainResponse>
where
    CM: LexeChannelManager<PS>,
    PS: LexePaymentsPersister,
    FRA: LexeFiatRatesApi,
{
    // Idempotency: return existing payment if already attempted.
    let payment_id = PaymentId::OnchainSend(req.client_payment_id);
    let maybe_existing_payment = payments_manager
        .get_payment(&payment_id)
        .await
        .context("Couldn't check for existing payment")?;
    if let Some(pwm) = maybe_existing_payment {
        match pwm.payment {
            PaymentV2::OnchainSend(os) => {
                let created_at = os.created_at.context("Missing created_at")?;
                let txid =
                    lexe_api::models::command::helpers::some_txid_compat();
                #[allow(deprecated)]
                return Ok(PayOnchainResponse { created_at, txid });
            }
            _ => bail!("Expected onchain send, found: {}", pwm.payment.rail()),
        }
    }

    // Create and sign the onchain send tx.
    let oswm = wallet
        .create_onchain_send(req, network, client_pk)
        .context("Error while creating outbound tx")?;
    let tx = oswm.payment.tx.clone();
    let id = oswm.payment.id();
    let txid = oswm.payment.txid;
    let pwm = oswm.into_enum();
    let retry = None;

    // Register the transaction. This also checks the caller's budget.
    let new = payments_manager
        .new_payment(pwm, retry)
        .await
        .context("Could not register new onchain send")?;

    // Idempotency: return existing payment if already paid.
    let created_at = match new {
        NewPaymentResult::New(index) => index.created_at,
        NewPaymentResult::Exists(index) => {
            let created_at = index.created_at;
            let txid = lexe_api::models::command::helpers::some_txid_compat();
            #[allow(deprecated)]
            return Ok(PayOnchainResponse { created_at, txid });
        }
    };

    // Broadcast.
    tx_broadcaster
        .broadcast_transaction(tx.as_ref().clone())
        .await
        .context("Failed to broadcast tx")?;

    // Register the successful broadcast.
    payments_manager
        .onchain_send_broadcasted(&id, &txid)
        .await
        .context("Could not register broadcast of tx")?;

    // NOTE: The reason why we call into the payments manager twice (and thus
    // persist the payment twice) instead of simply registering the new payment
    // after it has been successfully broadcast is so that we don't end up in a
    // situation where a payment is successfully sent but we have no record of
    // it; i.e. the broadcast succeeds but our registration doesn't. This also
    // ensures that the txid is unique before we broadcast in case there is a
    // txid collision for some reason (e.g. duplicate requests)

    let txid = lexe_api::models::command::helpers::some_txid_compat();
    #[allow(deprecated)]
    Ok(PayOnchainResponse { created_at, txid })
}

#[instrument(skip_all, name = "(pay-onchain-preflight)")]
pub async fn pay_onchain_preflight<CM, PS, FRA>(
    req: PayOnchainPreflightRequest,
    wallet: &OnchainWallet,
    network: Network,
    payments_manager: &PaymentsManager<CM, PS, FRA>,
    client_pk: Option<ClientPk>,
) -> anyhow::Result<PayOnchainPreflightResponse>
where
    CM: LexeChannelManager<PS>,
    PS: LexePaymentsPersister,
    FRA: LexeFiatRatesApi,
{
    // Reject if the onchain payment was already attempted.
    if let Some(client_payment_id) = req.client_payment_id {
        let payment_id = PaymentId::OnchainSend(client_payment_id);
        let maybe_existing_payment = payments_manager
            .get_payment(&payment_id)
            .await
            .context("Couldn't check for existing payment")?;
        ensure!(
            maybe_existing_payment.is_none(),
            "This onchain payment was already made"
        );
    }

    let amount = req.amount;
    let resp = wallet.pay_onchain_preflight(req, network)?;

    // Reject up front if the payment wouldn't fit the caller's budget even at
    // the cheapest priority; the send checks the fee actually chosen.
    if let Some(client_pk) = client_pk {
        let total = amount.saturating_add(resp.background.amount);
        payments_manager.check_budget(client_pk, total).await?;
    }

    Ok(resp)
}

/// An outbound invoice payment that we have preflighted.
//
// clippy: `Exists` is rare and not worth optimizing the enum size for.
#[allow(clippy::large_enum_variant)]
enum PreflightedPayInvoice {
    /// This invoice payment attempt is ready to send (validated and routed).
    Ready {
        oipwm: PaymentWithMetadata<OutboundInvoicePaymentV2>,
        /// The amount the payee should receive, excluding fees. Routes may
        /// deliver more to satisfy `htlc_minimum_msat`.
        intended_amount: Amount,
        /// The raw LDK route, needed for `send_payment_with_route`.
        ldk_route: Route,
        /// The Lexe route for client consumption.
        lx_route: LxRoute,
        /// The fee added to the route's first hop.
        first_hop_fee: Amount,
        /// The policy used to derive `first_hop_fee`.
        first_hop_fee_policy: FirstHopFeePolicy,
        /// The caller's bound on the total fees, if any.
        fee_limit: Option<Amount>,
    },
    /// This invoice payment attempt already exists (possibly paid).
    Exists {
        oipwm: PaymentWithMetadata<OutboundInvoicePaymentV2>,
    },
}

// Preflight (validate and route) a new potential BOLT11 invoice that we might
// pay.
async fn pay_invoice_preflight_inner<CM, PS, FRA>(
    req: PayInvoiceRequestInner,
    caller: PayCaller<'_>,
    ldk_route: Option<LdkRouteValues>,
    router: &RouterType,
    channel_manager: &CM,
    payments_manager: &PaymentsManager<CM, PS, FRA>,
    network_graph: &NetworkGraphType,
    chain_monitor: &LexeChainMonitorType<PS>,
    client_pk: Option<ClientPk>,
) -> anyhow::Result<PreflightedPayInvoice>
where
    CM: LexeChannelManager<PS>,
    PS: LexePaymentsPersister,
    FRA: LexeFiatRatesApi,
{
    let invoice = req.invoice;

    // Return the existing payment if already attempted.
    let payment_id = PaymentId::Lightning(invoice.payment_hash());
    let maybe_existing_payment = payments_manager
        .get_payment(&payment_id)
        .await
        .context("Couldn't check for existing payment")?;
    if let Some(pwm) = maybe_existing_payment {
        match pwm.payment {
            PaymentV2::OutboundInvoice(oip) => {
                return Ok(PreflightedPayInvoice::Exists {
                    oipwm: PaymentWithMetadata {
                        payment: oip,
                        metadata: pwm.metadata,
                    },
                });
            }
            _ if pwm.payment.direction() == PaymentDirection::Inbound =>
                bail!("We cannot pay ourselves"),
            _ => bail!(
                "Expected outbound invoice payment, found: {}",
                pwm.payment.rail()
            ),
        }
    }

    // Fail early if invoice is expired.
    ensure!(!invoice.is_expired(), "Invoice has expired");

    // If `invoice.amount()` is set, `fallback_amount` shouldn't be set.
    if invoice.amount().is_some() && req.fallback_amount.is_some() {
        return Err(anyhow!(
            "Only provide fallback amount for amountless invoices"
        ));
    }

    // Resolve the amount.
    let intended_amount = invoice
        .amount()
        .or(req.fallback_amount)
        .context("Missing fallback amount for amountless invoice")?;

    let (partner_fee, first_hop_fee_policy) = caller
        .validate_and_compute_first_hop_fees(
            req.partner_pk.as_ref(),
            req.partner_prop_fee,
            req.partner_base_fee,
            intended_amount,
            invoice.payee_node_pk(),
        )
        .await?;
    let fee_limit = req.fee_limit;

    // Reuse the caller's precomputed route if supplied.
    if let Some(LdkRouteValues {
        route: ldk_route,
        first_hop_fee,
    }) = ldk_route
    {
        let lx_route = LxRoute::from_ldk(ldk_route.clone(), network_graph);
        req.kind.expect_rail_or_unknown(PaymentRail::Invoice)?;

        // `route::fees` contains the `first_hop_fee`, so split that out
        // to compute the routing fee
        let routing_fee = route::fees(&ldk_route).saturating_sub(first_hop_fee);
        let oipwm = OutboundInvoicePaymentV2::new(
            invoice,
            req.kind,
            route::amount(&ldk_route),
            routing_fee,
            first_hop_fee,
            partner_fee,
            req.lud12_comment,
            req.personal_note,
            client_pk,
            req.metadata,
        )
        .context("Failed to create payment")?;
        return Ok(PreflightedPayInvoice::Ready {
            oipwm,
            intended_amount,
            ldk_route,
            lx_route,
            first_hop_fee,
            first_hop_fee_policy,
            fee_limit,
        });
    }

    // Compute Lightning balances
    let channels = channel_manager.list_channels();
    let num_channels = channels.len();
    let (lightning_balance, num_usable_channels) =
        balance::all_channel_balances(
            chain_monitor,
            &channels,
            caller.lsp_info().map(LspInfo::lsp_fees),
        );

    // Check that the user has at least one usable channel.
    validate::has_usable_channels(num_channels, num_usable_channels)?;

    // Construct payment parameters, which are amount-agnostic.
    let previously_failed_channels = Vec::new();
    let payment_params = route::build_payment_params(
        RouteTarget::Bolt11(&invoice),
        Some(num_usable_channels),
        previously_failed_channels,
    )
    .context("Couldn't build payment parameters")?;

    // Construct payment routing context
    let routing_context =
        RoutingContext::from_payment_params(channel_manager, payment_params);

    // `max_sendable` assumes User->LSP->X fees, but paying the LSP directly
    // costs no fees, so only our HTLC limits bound the amount.
    let pays_lsp = caller
        .lsp_info()
        .is_some_and(|lsp_info| invoice.payee_node_pk() == lsp_info.node_pk);
    let max_sendable = if pays_lsp {
        channels
            .iter()
            .filter(|channel| channel.is_usable)
            .map(|channel| {
                Amount::from_msat(channel.next_outbound_htlc_limit_msat)
            })
            .sum()
    } else {
        lightning_balance.max_sendable
    };
    validate::has_sendable_balance(
        intended_amount,
        lightning_balance.usable,
        max_sendable,
    )?;
    validate::outbound_lightning_amount(
        router,
        &routing_context,
        intended_amount,
        first_hop_fee_policy,
        fee_limit,
        max_sendable,
    )
    .await?;

    // Try to find a Route with the full intended amount.
    let validate::ValidatedRoute {
        ldk_route,
        lx_route,
        first_hop_fee,
    } = validate::can_route_amount(
        router,
        network_graph,
        &routing_context,
        intended_amount,
        first_hop_fee_policy,
        fee_limit,
    )
    .await?;

    req.kind.expect_rail_or_unknown(PaymentRail::Invoice)?;
    // `route::fees` contains the `first_hop_fee`, so split that out
    // to compute the routing fee
    let routing_fee = route::fees(&ldk_route).saturating_sub(first_hop_fee);
    let oipwm = OutboundInvoicePaymentV2::new(
        invoice,
        req.kind,
        route::amount(&ldk_route),
        routing_fee,
        first_hop_fee,
        partner_fee,
        req.lud12_comment,
        req.personal_note,
        client_pk,
        req.metadata,
    )
    .context("Failed to create payment")?;

    Ok(PreflightedPayInvoice::Ready {
        oipwm,
        intended_amount,
        ldk_route,
        lx_route,
        first_hop_fee,
        first_hop_fee_policy,
        fee_limit,
    })
}

/// An outbound offer payment that we have preflighted.
//
// clippy: `Exists` is rare and not worth optimizing the enum size for.
#[allow(clippy::large_enum_variant)]
enum PreflightedPayOffer {
    /// This offer payment attempt is ready to send (validated and routed).
    Ready {
        oopwm: PaymentWithMetadata<OutboundOfferPaymentV2>,
        /// The amount the payee should receive, excluding fees. Routes may
        /// deliver more to satisfy `htlc_minimum_msat`.
        intended_amount: Amount,
        /// The raw LDK route, needed for `send_payment_with_route`.
        ldk_route: Route,
        /// The Lexe route for client consumption.
        lx_route: LxRoute,
        /// The invoice's paths to route retries over.
        blinded_paths: Vec<BlindedPaymentPath>,
        /// The fee added to the route's first hop.
        first_hop_fee: Amount,
        /// The policy used to derive `first_hop_fee`.
        first_hop_fee_policy: FirstHopFeePolicy,
        /// The caller's bound on the total fees, if any.
        fee_limit: Option<Amount>,
    },
    /// This offer payment attempt already exists (possibly paid).
    Exists {
        oopwm: PaymentWithMetadata<OutboundOfferPaymentV2>,
    },
}

impl PreflightedPayOffer {
    fn new_ready(
        req: PayOfferRequest,
        invoice: Bolt12Invoice,
        blinded_paths: Vec<BlindedPaymentPath>,
        quantity: Option<NonZeroU64>,
        validated: validate::ValidatedRoute,
        first_hop_fee_policy: FirstHopFeePolicy,
        client_pk: Option<ClientPk>,
    ) -> anyhow::Result<Self> {
        let validate::ValidatedRoute {
            ldk_route,
            lx_route,
            first_hop_fee,
        } = validated;
        req.kind.expect_rail_or_unknown(PaymentRail::Offer)?;

        // `route::fees` includes `first_hop_fee`, so subtract it.
        let routing_fee = route::fees(&ldk_route).saturating_sub(first_hop_fee);
        // TODO(max): Include `payer_name` in `PayOfferRequest`
        let payer_name = None;
        let oopwm = OutboundOfferPaymentV2::new(
            req.client_payment_id,
            req.offer,
            Arc::new(invoice),
            req.kind,
            route::amount(&ldk_route),
            quantity,
            routing_fee,
            first_hop_fee,
            payer_name,
            req.payer_note,
            req.personal_note,
            client_pk,
            req.metadata,
        )
        .context("Failed to create payment")?;

        Ok(Self::Ready {
            oopwm,
            intended_amount: req.amount,
            ldk_route,
            lx_route,
            blinded_paths,
            first_hop_fee,
            first_hop_fee_policy,
            fee_limit: req.fee_limit,
        })
    }
}

/// Preflight (validate and route) a new potential offer payment, fetching its
/// invoice unless the caller supplied one.
async fn pay_offer_preflight_inner<CM, PS, FRA>(
    mut req: PayOfferRequest,
    caller: PayCaller<'_>,
    ldk_route: Option<LdkRouteValues>,
    router: &RouterType,
    channel_manager: &CM,
    offers_handler: &OffersHandler<CM>,
    payments_manager: &PaymentsManager<CM, PS, FRA>,
    network_graph: &NetworkGraphType,
    chain_monitor: &LexeChainMonitorType<PS>,
    client_pk: Option<ClientPk>,
) -> anyhow::Result<PreflightedPayOffer>
where
    CM: LexeChannelManager<PS>,
    PS: LexePaymentsPersister,
    FRA: LexeFiatRatesApi,
{
    let cid = req.client_payment_id;

    // Return early if we already tried paying with this client payment ID.
    let payment_id = PaymentId::OfferSend(cid);
    let maybe_existing_payment = payments_manager
        .get_payment(&payment_id)
        .await
        .context("Couldn't check for existing payment")?;
    if let Some(pwm) = maybe_existing_payment {
        match pwm.payment {
            PaymentV2::OutboundOffer(oop) => {
                return Ok(PreflightedPayOffer::Exists {
                    oopwm: PaymentWithMetadata {
                        payment: oop,
                        metadata: pwm.metadata,
                    },
                });
            }
            _ =>
                return Err(anyhow!(
                    "PaymentsManager corruption: expected Offer, found: {}",
                    pwm.payment.rail()
                )),
        }
    }

    let offer = &req.offer;

    // Fail early if offer is expired.
    ensure!(!offer.is_expired(), "Offer has expired");

    // We only support paying BTC-denominated offers at the moment.
    ensure!(
        !offer.is_fiat_denominated(),
        "Fiat-denominated offers are not supported yet"
    );

    // TODO(phlip9): support user choosing quantity. For now just assume
    // quantity=1, but in a way that works.
    let quantity = if offer.expects_quantity() {
        Some(const { NonZeroU64::new(1).unwrap() })
    } else {
        None
    };

    // Ensure that the to-be-paid amount >= min amount
    if let Some(min_amount) = offer.min_amount()
        && req.amount < min_amount
    {
        return Err(anyhow!(
            "Payment amount must be greater than the minimum amount \
             ({min_amount} sats) specified by the offer."
        ));
    }

    // TODO(phlip9): actual_amount = amount * quantity
    let amount = req.amount;

    // Reuse the caller's invoice and precomputed route if supplied.
    let supplied_invoice = req.invoice.take();
    if let Some(LdkRouteValues {
        route: ldk_route,
        first_hop_fee,
    }) = ldk_route
    {
        let invoice =
            supplied_invoice.context("`ldk_route` requires `invoice`")?;
        validate::offer_invoice(
            &invoice,
            &req,
            quantity,
            channel_manager,
            offers_handler,
        )?;
        // Retries route over the paths the preflight routed over.
        let blinded_paths = match ldk_route.route_params.as_ref() {
            Some(params) => match &params.payment_params.payee {
                Payee::Blinded { route_hints, .. } => route_hints.clone(),
                Payee::Clear { .. } => bail!("`ldk_route` isn't for an offer"),
            },
            None => bail!("`ldk_route` lacks its payment parameters"),
        };
        let first_hop_fee_policy =
            caller.offer_first_hop_fees(&blinded_paths, network_graph);
        let lx_route = LxRoute::from_ldk(ldk_route.clone(), network_graph);
        let validated = validate::ValidatedRoute {
            ldk_route,
            lx_route,
            first_hop_fee,
        };
        return PreflightedPayOffer::new_ready(
            req,
            invoice,
            blinded_paths,
            quantity,
            validated,
            first_hop_fee_policy,
            client_pk,
        );
    }

    // Compute Lightning balances
    let channels = channel_manager.list_channels();
    let num_channels = channels.len();
    let (lightning_balance, num_usable_channels) =
        balance::all_channel_balances(
            chain_monitor,
            &channels,
            caller.lsp_info().map(LspInfo::lsp_fees),
        );

    // Check that the user can send before we ask the payee for an invoice.
    validate::has_usable_channels(num_channels, num_usable_channels)?;
    validate::has_sendable_balance(
        amount,
        lightning_balance.usable,
        lightning_balance.max_sendable,
    )?;

    let invoice = match supplied_invoice {
        Some(invoice) => invoice,
        None => {
            // TODO(max): Set the invoice request's human-readable name if the
            // offer was resolved via BIP353.
            let payer_note = req.payer_note.as_deref().map(str::to_owned);
            offers_handler
                .fetch_invoice(
                    &mut SysRng::new(),
                    &req.offer.0,
                    amount,
                    quantity,
                    payer_note,
                    cid,
                )
                .await
                .map(Bolt12Invoice)
                .context("Couldn't fetch the offer's invoice")?
        }
    };
    validate::offer_invoice(
        &invoice,
        &req,
        quantity,
        channel_manager,
        offers_handler,
    )?;

    // Support LSP->Usernode offer payments
    let blinded_paths =
        offers_handler.maybe_advance_blinded_paths(&invoice.0).await;

    let first_hop_fee_policy =
        caller.offer_first_hop_fees(&blinded_paths, network_graph);
    let fee_limit = req.fee_limit;

    // Construct payment parameters, which are amount-agnostic.
    let previously_failed_channels = Vec::new();
    let payment_params = route::build_payment_params(
        RouteTarget::Bolt12 {
            invoice: &invoice,
            blinded_paths: &blinded_paths,
        },
        Some(num_usable_channels),
        previously_failed_channels,
    )
    .context("Couldn't build payment parameters")?;

    // Construct payment routing context
    let routing_context =
        RoutingContext::from_payment_params(channel_manager, payment_params);

    // Check that the amount is OK wrt `max_sendable`.
    validate::outbound_lightning_amount(
        router,
        &routing_context,
        amount,
        first_hop_fee_policy,
        fee_limit,
        lightning_balance.max_sendable,
    )
    .await?;

    let validated = validate::can_route_amount(
        router,
        network_graph,
        &routing_context,
        amount,
        first_hop_fee_policy,
        fee_limit,
    )
    .await?;

    PreflightedPayOffer::new_ready(
        req,
        invoice,
        blinded_paths,
        quantity,
        validated,
        first_hop_fee_policy,
        client_pk,
    )
}

/// Create a BOLT12 payer proof.
#[instrument(skip_all, name = "(create-payer-proof)")]
pub async fn create_payer_proof<CM, PS, FRA>(
    req: CreatePayerProofRequest,
    keys_manager: &LexeKeysManager,
    payments_manager: &PaymentsManager<CM, PS, FRA>,
) -> anyhow::Result<CreatePayerProofResponse>
where
    CM: LexeChannelManager<PS>,
    PS: LexePaymentsPersister,
    FRA: LexeFiatRatesApi,
{
    let pwm = payments_manager
        .get_payment(&req.id)
        .await
        .context("Could not fetch payment")?
        .context("No payment with this id")?;
    let PaymentV2::OutboundOffer(payment) = &pwm.payment else {
        bail!("Can only create a payer proof for outbound offer payments");
    };
    let preimage = payment
        .preimage
        .context("Payment hasn't completed; no preimage to prove it with")?;
    let invoice = pwm.metadata.bolt12_invoice.context(
        "Didn't find the BOLT12 invoice for this payment; \
         this payment may have been made to a static invoice, or using a \
         pre-0.10.2 version of Lexe, of which neither support payer proofs.",
    )?;

    // Our invoice requests derive the payer signing key from our
    // `ExpandedKey`, so `prove_payer_derived` can re-derive it.
    let paid_invoice = PaidBolt12Invoice::Bolt12Invoice(invoice.0.clone());
    let mut builder = paid_invoice
        .prove_payer_derived(
            lightning::types::payment::PaymentPreimage::from(preimage),
            &keys_manager.get_expanded_key(),
            payment.ldk_id(),
            &SECP256K1,
        )
        .map_err(|e| anyhow!("Couldn't build payer proof: {e:?}"))?;

    let PayerProofDisclosures {
        offer_description,
        offer_issuer,
        invreq_payer_note,
        invoice_amount,
        invoice_created_at,
        additional_disclosures,
    } = req.disclosures;
    if offer_description {
        builder = builder.include_offer_description();
    }
    if offer_issuer {
        builder = builder.include_offer_issuer();
    }
    if invreq_payer_note {
        builder = builder
            .include_type(tlv_type::INVREQ_PAYER_NOTE)
            .map_err(|e| anyhow!("Couldn't disclose payer note: {e:?}"))?;
    }
    if invoice_amount {
        builder = builder.include_invoice_amount();
    }
    if invoice_created_at {
        builder = builder.include_invoice_created_at();
    }
    for tlv_type in additional_disclosures {
        builder = builder.include_type(tlv_type).map_err(|e| {
            anyhow!("Couldn't disclose TLV type {tlv_type}: {e:?}")
        })?;
    }
    if let Some(proof_note) = req.proof_note {
        builder = builder.with_proof_note(proof_note.into_inner());
    }

    let proof = builder
        .build_and_sign()
        .map(PayerProof::from)
        .map_err(|e| anyhow!("Couldn't sign payer proof: {e:?}"))?;

    Ok(CreatePayerProofResponse { proof })
}

/// The Lightning balance can't cover a payment.
#[derive(Debug)]
pub enum InsufficientBalance {
    NoChannels,
    NoUsableChannels,
    NoUsableBalance,
    InChannelReserve {
        amount: Amount,
    },
    AboveMaxSendable {
        amount: Amount,
        max_sendable: Amount,
        /// The most we could route to this recipient, if we found a route.
        max_flow: Option<Amount>,
    },
}

impl fmt::Display for InsufficientBalance {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            // Noob error: Take the opportunity to teach the user about LN
            // channels.
            Self::NoChannels => write!(
                f,
                "You don't have any Lightning channels, which are required \
                 to send funds. Consider opening a new channel using on-chain \
                 funds, or receiving funds to your wallet via Lightning."
            ),
            // Maybe their channel is being closed or something.
            Self::NoUsableChannels => write!(
                f,
                "You don't have any usable Lightning channels. Consider \
                 opening a new channel using on-chain funds, or receiving \
                 funds to your wallet directly via Lightning."
            ),
            Self::NoUsableBalance => write!(
                f,
                "Insufficient balance: You have no usable Lightning balance. \
                 Add to your Lightning balance in order to send payments.",
            ),
            Self::InChannelReserve { amount } => write!(
                f,
                "Insufficient balance: Tried to pay {amount} sats, but all of \
                 your Lightning balance is tied up in the channel reserve. \
                 Consider adding to your Lightning balance in order to send \
                 this amount.",
            ),
            Self::AboveMaxSendable {
                amount,
                max_sendable,
                max_flow,
            } => {
                write!(
                    f,
                    "Insufficient balance: Tried to pay {amount} sats, but \
                     the maximum amount you can send is {max_sendable} sats, \
                     after accounting for the channel reserve. ",
                )?;
                if let Some(max_flow) = max_flow {
                    write!(
                        f,
                        "The maximum amount that you can route to this \
                         recipient is {max_flow} sats. ",
                    )?;
                }
                write!(
                    f,
                    "Consider adding to your Lightning balance or sending a \
                     smaller amount.",
                )
            }
        }
    }
}

impl std::error::Error for InsufficientBalance {}

/// Payments validation helpers.
mod validate {
    use lexe_api::types::partners::RevshareSchedule;

    use super::*;

    /// Check that the user has at least one usable channel.
    pub(super) fn has_usable_channels(
        num_channels: usize,
        num_usable_channels: usize,
    ) -> anyhow::Result<()> {
        if num_channels == 0 {
            return Err(InsufficientBalance::NoChannels.into());
        }
        if num_usable_channels == 0 {
            return Err(InsufficientBalance::NoUsableChannels.into());
        }
        Ok(())
    }

    /// Check that the user can send at all, so they get a balance error rather
    /// than a routing failure.
    pub(super) fn has_sendable_balance(
        amount: Amount,
        usable_lightning_balance: Amount,
        max_sendable: Amount,
    ) -> anyhow::Result<()> {
        // If the user has no usable Lightning balance, they can't send
        // anything. Not sure how the user can even get here tbh.
        if usable_lightning_balance == Amount::ZERO {
            warn!("User has usable channels but zero usable balance?");
            return Err(InsufficientBalance::NoUsableBalance.into());
        }

        // If they have a balance but not enough to exceed the channel reserve,
        // return a dedicated error message, instead of "cannot find route".
        if max_sendable == Amount::ZERO {
            return Err(InsufficientBalance::InChannelReserve { amount }.into());
        }

        Ok(())
    }

    /// If the amount the user is trying to send is greater than
    /// `max_sendable`, return an error telling them the maximum they can send,
    /// rather than a routing failure.
    pub(super) async fn outbound_lightning_amount(
        router: &RouterType,
        routing_context: &RoutingContext,
        amount: Amount,
        first_hop_fee_policy: FirstHopFeePolicy,
        fee_limit: Option<Amount>,
        max_sendable: Amount,
    ) -> anyhow::Result<()> {
        if amount <= max_sendable {
            return Ok(());
        }

        // Since we know the recipient, we can compute a more accurate maximum
        // sendable amount to this recipient (i.e. max flow) and expose that to
        // the user as a suggestion.
        //
        // TODO(max): We should also calculate the max flow from the *LSP*, so
        // we can tell whether (1) `max_flow` is limited by the user's balance
        // or (2) there simply isn't enough liquidity from LSP to recipient.
        let max_flow = route::compute_max_flow_to_recipient(
            router,
            routing_context,
            amount,
            first_hop_fee_policy,
            fee_limit,
        )
        .await
        .inspect_err(|e| warn!("Couldn't compute max flow: {e:#}"))
        .ok();

        Err(InsufficientBalance::AboveMaxSendable {
            amount,
            max_sendable,
            max_flow,
        }
        .into())
    }

    /// A [`Route`] that we validated and are ready to pay.
    pub(super) struct ValidatedRoute {
        /// The raw LDK route, needed for `send_payment_with_route`.
        pub ldk_route: Route,
        /// The Lexe route wrapper with node alias annotations.
        pub lx_route: LxRoute,
        /// The fee added to the route's first hop.
        pub first_hop_fee: Amount,
    }

    // Ensure we can find a Route with the full intended amount.
    pub(super) async fn can_route_amount(
        router: &RouterType,
        network_graph: &NetworkGraphType,
        routing_context: &RoutingContext,
        amount: Amount,
        first_hop_fee_policy: FirstHopFeePolicy,
        fee_limit: Option<Amount>,
    ) -> anyhow::Result<ValidatedRoute> {
        let route_result = routing_context.find_route(
            router,
            amount,
            first_hop_fee_policy,
            fee_limit,
        );
        let (route, first_hop_fee) = match route_result {
            Ok(routing_result) =>
                (routing_result.route, routing_result.first_hop_fee),
            // This error is just "Failed to find a path to the given
            // destination", which is not helpful, so we don't include it in our
            // error message.
            Err(_) => {
                // We couldn't find a route with the full intended amount.
                // But since we know the recipient, we can compute a more
                // accurate maximum sendable amount to this recipient
                // (i.e. max flow).
                let max_flow_result = route::compute_max_flow_to_recipient(
                    router,
                    routing_context,
                    amount,
                    first_hop_fee_policy,
                    fee_limit,
                )
                .await;

                let error = match (max_flow_result, fee_limit) {
                    (Ok(max_flow), Some(fee_limit)) => anyhow!(
                        "Tried to pay {amount} sats. The maximum amount that \
                         you can route to this recipient within your fee \
                         limit ({fee_limit} sats) is {max_flow} sats. \
                         Consider raising your fee limit or sending a smaller \
                         amount.",
                    ),
                    (Ok(max_flow), None) => {
                        // TODO(max): We should also calculate the max flow from
                        // the *LSP*, so we can tell whether (1) `max_flow` is
                        // limited by the user's balance or (2) there simply
                        // isn't enough liquidity from the LSP to the recipient.
                        //
                        // This call to action could then be one of:
                        // 1) "You must add to your Lightning balance in order
                        //    to send this amount to this recipient"
                        // 2) "Consider sending a smaller amount or asking the
                        //    recipient to increase their inbound liquidity."
                        anyhow!(
                            "Tried to pay {amount} sats. The maximum amount \
                             that you can route to this recipient is {max_flow} \
                             sats, after accounting for the channel reserve. \
                             Consider adding to your Lightning balance or \
                             sending a smaller amount.",
                        )
                    }
                    (Err(e), Some(fee_limit)) => anyhow!(
                        "Couldn't route to this recipient with any amount \
                         within your fee limit ({fee_limit} sats): {e:#}"
                    ),
                    (Err(e), None) => anyhow!(
                        "Couldn't route to this recipient with any amount: {e:#}"
                    ),
                };

                return Err(error);
            }
        };

        let lx_route = LxRoute::from_ldk(route.clone(), network_graph);
        // TODO(max): Don't log for privacy; instead, expose in app.
        info!("Preflighted route: {lx_route}");
        Ok(ValidatedRoute {
            ldk_route: route,
            lx_route,
            first_hop_fee,
        })
    }

    /// Checks that `invoice` is valid to pay for `req`.
    ///
    /// A client can pass back an invoice from an earlier preflight of the same
    /// `cid`, which still passes [`OffersHandler::is_requested_invoice`], so
    /// this also checks that the invoice's fields match `req`.
    pub(super) fn offer_invoice<CM, PS>(
        invoice: &Bolt12Invoice,
        req: &PayOfferRequest,
        quantity: Option<NonZeroU64>,
        channel_manager: &CM,
        offers_handler: &OffersHandler<CM>,
    ) -> anyhow::Result<()>
    where
        CM: LexeChannelManager<PS>,
        PS: LexePersister,
    {
        let cid = req.client_payment_id;
        let invoice = &invoice.0;

        // The request and feature checks mirror LDK's on a received invoice:
        // <https://github.com/lexe-app/rust-lightning/blob/0cf6f80520d3b15aae886f29b9225ef13f20b326/lightning/src/offers/flow.rs#L506-L514>
        // <https://github.com/lexe-app/rust-lightning/blob/0cf6f80520d3b15aae886f29b9225ef13f20b326/lightning/src/ln/outbound_payment.rs#L1126-L1131>
        // <https://github.com/lexe-app/rust-lightning/blob/0cf6f80520d3b15aae886f29b9225ef13f20b326/lightning/src/ln/channelmanager.rs#L18281-L18283>
        ensure!(
            offers_handler.is_requested_invoice(invoice, cid),
            "Invoice wasn't requested for this payment"
        );
        let features =
            provided_init_features(&channel_manager.get_current_config())
                .to_context();
        ensure!(
            !invoice
                .invoice_features()
                .requires_unknown_bits_from(&features),
            "Invoice requires unknown features"
        );
        ensure!(!invoice.is_expired(), "Invoice has expired");

        ensure!(
            invoice.offer_id() == Some(req.offer.0.id()),
            "Invoice is for another offer"
        );
        ensure!(
            invoice.amount_msats() == req.amount.msat(),
            "Invoice amount doesn't match the payment's"
        );
        ensure!(
            invoice.quantity() == quantity.map(NonZeroU64::get),
            "Invoice quantity doesn't match the payment's"
        );
        let payer_note = invoice.payer_note().map(|note| note.0);
        ensure!(
            payer_note == req.payer_note.as_deref(),
            "Invoice payer note doesn't match the payment's"
        );

        // If these match, `PaymentId::from_ldk_event` mistakes the events for a
        // BOLT11 payment.
        ensure!(
            invoice.payment_hash().0 != cid.0,
            "Invoice payment hash collides with the payment id"
        );

        Ok(())
    }

    /// Validate the partner fee params on an inbound payment, computing the
    /// partner's revshare per the current [`RevshareSchedule`].
    pub(super) async fn inbound_partner_fee(
        user_exists_fn: &UserExistsFn,
        partners: &PartnersInfo,
        amount: Option<Amount>,
        user_pk: &UserPk,
        partner_pk: &UserPk,
        partner_prop_fee: Option<Ppm>,
        partner_base_fee: Option<Amount>,
    ) -> anyhow::Result<PartnerFeeFields> {
        // When partner_prop_fee is unset on an amountless invoice, the LSP's
        // HTLC intercept handler skims the default usernode fee, but the
        // revshare accounting below would treat the fee as zero. So require
        // partner_prop_fee to be set.
        ensure!(partner_prop_fee.is_some(), "partner_prop_fee must be set");

        let total_partner_fee = match amount {
            Some(amount) =>
                total_partner_fee(partner_prop_fee, partner_base_fee, amount)?,
            None => {
                // From a Lightning protocol standpoint, it's difficult for us
                // to charge a per-payment base fee on inbound payments. Since a
                // payment may be composed of multiple HTLCs and the LSP can't
                // see the sender-intended amount nor determine what retry the
                // HTLCs are associated with, it's non-trivial for the LSP to
                // reliably correlate all successful HTLCs in a payment in order
                // to charge a single base fee.
                ensure!(
                    partner_base_fee.is_none(),
                    "To include a partner_base_fee you must specify an amount \
                     to receive"
                );
                partner_prop_fee.unwrap_or(Ppm::ZERO)
            }
        };

        validate::partner_fee_and_resolve_revshare(
            user_exists_fn,
            partners,
            total_partner_fee,
            user_pk,
            partner_pk,
            partner_prop_fee,
            partner_base_fee,
        )
        .await
    }

    /// Validate the partner fee params on an outbound payment, computing the
    /// partner's revshare per the current [`RevshareSchedule`].
    pub(super) async fn outbound_partner_fee(
        user_exists_fn: &UserExistsFn,
        partners: &PartnersInfo,
        amount: Amount,
        user_pk: &UserPk,
        partner_pk: &UserPk,
        partner_prop_fee: Option<Ppm>,
        partner_base_fee: Option<Amount>,
    ) -> anyhow::Result<PartnerFeeFields> {
        ensure!(
            partner_prop_fee.is_some() || partner_base_fee.is_some(),
            "partner_prop_fee or partner_base_fee must be set"
        );
        let total_partner_fee =
            total_partner_fee(partner_prop_fee, partner_base_fee, amount)?;

        validate::partner_fee_and_resolve_revshare(
            user_exists_fn,
            partners,
            total_partner_fee,
            user_pk,
            partner_pk,
            partner_prop_fee,
            partner_base_fee,
        )
        .await
    }

    /// Compute partner's total fee as a proportion of the payment:
    /// `prop_fee + base_fee / amount`.
    fn total_partner_fee(
        partner_prop_fee: Option<Ppm>,
        partner_base_fee: Option<Amount>,
        amount: Amount,
    ) -> anyhow::Result<Ppm> {
        // Let's be defensive and avoid div-by-0
        ensure!(
            amount != Amount::ZERO,
            "Cannot charge a partner fee on a zero amount payment"
        );
        let partner_prop_fee = partner_prop_fee.unwrap_or(Ppm::ZERO);
        let partner_base_fee = partner_base_fee.unwrap_or(Amount::ZERO);
        let total_partner_fee = partner_prop_fee.to_decimal()
            + (partner_base_fee.sats() / amount.sats());
        Ppm::try_from(total_partner_fee).map_err(|_| {
            anyhow!(
                "Total partner fee ({total_partner_fee}) exceeds >100% \
                 of the payment value"
            )
        })
    }

    /// Check that the partner is a real Lexe user other than the payer, then
    /// resolve their revshare for an already-computed total fee.
    pub(super) async fn partner_fee_and_resolve_revshare(
        user_exists_fn: &UserExistsFn,
        partners: &PartnersInfo,
        total_partner_fee: Ppm,
        user_pk: &UserPk,
        partner_pk: &UserPk,
        partner_prop_fee: Option<Ppm>,
        partner_base_fee: Option<Amount>,
    ) -> anyhow::Result<PartnerFeeFields> {
        ensure!(
            partner_pk != user_pk,
            "Cannot set your own node as the partner public key"
        );

        // Ensure the partner_pk points to a real Lexe user.
        //
        // TODO(phlip9): A client credential should be tied to a single partner.
        // Here we could cross-check with the partner_pk registered with the
        // credential at creation time. Requires URI-redirect/QR-scan credential
        // request flow make this usable.
        let user_exists = user_exists_fn(*partner_pk)
            .await
            .context("Couldn't check if partner_pk exists")?;
        ensure!(user_exists, "No partner exists with the given partner_pk");

        // TODO(phlip9): support dynamic per-tier revshare. Partners would have
        // an associated by-partner/by-volume/by-promo/by-plan tier that
        // determines which revshare schedule they use.
        let schedule_name = RevshareSchedule::DEFAULT_NAME;

        // Lookup the partner's revshare from the corresponding partner
        // revshare schedule.
        let revshare = partners
            .revshare_for_partner_fee(schedule_name, total_partner_fee)
            .map_err(|err| anyhow!("{err}, total prop fee: {total_partner_fee} ppm"))?
            .with_context(|| anyhow!(
                "Failed to find revshare schedule with name: {schedule_name}"
            ))?;

        Ok(PartnerFeeFields {
            user_pk: *partner_pk,
            prop_fee: partner_prop_fee,
            base_fee: partner_base_fee,
            revshare: Some(revshare.to_decimal()),
        })
    }
}

/// `user_pk` is the user whose node is serving the request, if any.
pub async fn client_info<CM, PS, FRA>(
    authz: &VerifiedClientAuthorization,
    revocable_clients: &RevocableClientsHandle,
    payments_manager: &PaymentsManager<CM, PS, FRA>,
    user_pk: Option<UserPk>,
) -> Result<GetClientInfoResponse, CommonApiError>
where
    CM: LexeChannelManager<PS>,
    PS: LexePaymentsPersister,
    FRA: LexeFiatRatesApi,
{
    let effective_permissions = authz
        .permission_set()
        .iter()
        .map(|permission| Cow::Borrowed(permission.as_str()))
        .collect();

    match authz.cert_kind() {
        ClientCertKind::Ephemeral => Ok(GetClientInfoResponse {
            kind: CredentialKind::RootSeed,
            pubkey: None,
            created_at: None,
            expires_at: None,
            label: None,
            permissions: ClientPermissions::from_single_scope(Scope::Full),
            effective_permissions,
            budget: None,
            user_pk,
        }),
        ClientCertKind::Revocable { client_pk } => {
            // Get the budget before taking the `clients` lock below. Its guard
            // is sync, so it mustn't be held across this `.await`.
            let budget = payments_manager
                .budget_info(&ClientPk::Revocable(client_pk))
                .await
                .map_err(CommonApiError::general)?;

            let locked_clients = revocable_clients.read();
            let client =
                locked_clients.clients.get(&client_pk).ok_or_else(|| {
                    // The authz extractor just resolved this client, so it can
                    // only be missing if it was revoked in the meantime.
                    CommonApiError::general("Revocable client not found")
                })?;
            Ok(GetClientInfoResponse {
                kind: CredentialKind::ClientCredentials,
                pubkey: Some(client.pubkey),
                created_at: Some(client.created_at),
                expires_at: client.expires_at,
                label: client.label.clone(),
                permissions: client.permissions.clone(),
                effective_permissions,
                budget,
                user_pk,
            })
        }
    }
}

#[instrument(skip_all, name = "(list-revocable-clients)")]
pub async fn list_revocable_clients<CM, PS, FRA>(
    req: ListRevocableClients,
    revocable_clients: &RevocableClientsHandle,
    payments_manager: &PaymentsManager<CM, PS, FRA>,
) -> ListRevocableClientsResponse
where
    CM: LexeChannelManager<PS>,
    PS: LexePaymentsPersister,
    FRA: LexeFiatRatesApi,
{
    let RevocableClients { clients } = {
        let locked_revocable_clients = revocable_clients.read();
        if req.valid_only {
            let clients = locked_revocable_clients
                .iter_valid()
                .map(|(k, v)| (*k, v.clone()))
                .collect();
            RevocableClients { clients }
        } else {
            locked_revocable_clients.clone()
        }
    };

    // Pair each client with its budget. If somehow we find a client without
    // a budget, skip it rather than failing the whole list.
    let mut budget_infos = payments_manager.budget_infos().await;
    let clients = clients
        .into_iter()
        .filter_map(|(pk, client)| {
            let client_pk = ClientPk::Revocable(pk);
            let Some(budget) = budget_infos.remove(&client_pk) else {
                error!("Skipping client {client_pk}, which has no budget");
                return None;
            };
            Some((pk, RevocableClientWithBudget { client, budget }))
        })
        .collect();

    ListRevocableClientsResponse { clients }
}

#[instrument(skip_all, name = "(create-revocable-client)")]
pub async fn create_revocable_client<CM, PS, FRA>(
    authz: &VerifiedClientAuthorization,
    user_pk: UserPk,
    gateway_proxy_token: Option<BearerAuthToken>,
    persister: &impl LexePersister,
    payments_manager: &PaymentsManager<CM, PS, FRA>,
    eph_ca_cert_der: LxCertificateDer,
    rev_ca_cert: &RevocableIssuingCaCert,
    revocable_clients: &RevocableClientsHandle,
    default_fiat_currency: IsoCurrencyCode,
    req: CreateRevocableClientRequest,
) -> Result<CreateRevocableClientResponse, CommonApiError>
where
    CM: LexeChannelManager<PS>,
    PS: LexePaymentsPersister,
    FRA: LexeFiatRatesApi,
{
    let persist_lock = revocable_clients.persist_lock().await;
    authz.require_unlimited_budget(payments_manager).await?;

    let mut rng = SysRng::new();
    let rev_client_cert = RevocableClientCert::generate_from_rng(&mut rng);
    let pubkey = *rev_client_cert.public_key();
    let client_pk = ClientPk::Revocable(pubkey);

    if let Some(label) = &req.label
        && label.len() > RevocableClient::MAX_LABEL_LEN
    {
        return Err(CommonApiError::general(format!(
            "Label must not be longer than {} bytes",
            RevocableClient::MAX_LABEL_LEN
        )));
    }
    let budget_update = UpdateBudgetParams::from(req.budget);
    payments_manager
        .check_upsert_budget(
            &client_pk,
            budget_update.clone(),
            default_fiat_currency,
        )
        .await
        .map_err(CommonApiError::general)?;

    let now = TimestampMs::now();
    let revocable_client = RevocableClient {
        pubkey,
        created_at: now,
        expires_at: req.expires_at,
        label: req.label,
        permissions: req.permissions,
        is_revoked: false,
    };

    let rev_client_cert_der = rev_client_cert
        .serialize_der_ca_signed(rev_ca_cert)
        .context("Failed to serialize revocable client cert")
        .map_err(CommonApiError::general)?;
    let rev_client_cert_key_der = rev_client_cert.serialize_key_der();
    let effective_permissions = revocable_client
        .permissions
        .resolve()
        .iter()
        .map(|permission| Cow::Borrowed(permission.as_str()))
        .collect();

    let mut updated_clients = persist_lock.clients().read().unwrap().clone();

    authz.require_create_covered(&revocable_client, &updated_clients)?;

    // We don't allow more than `MAX_LEN` clients for DoS reasons. We also
    // don't delete revoked clients immediately. If we're above the limit,
    // we'll prune the oldest revoked client(s).
    let evicted = maybe_evict_revoked_clients(
        &mut updated_clients.clients,
        now,
        RevocableClients::MAX_LEN,
    )
    .map_err(CommonApiError::general)?;

    let existing = updated_clients.clients.insert(pubkey, revocable_client);

    if existing.is_some() {
        debug_panic_release_log!("Somehow overwrote existing client {pubkey}");
    }

    let clients_file = persister.encrypt_json::<RevocableClients>(
        RevocableClients::VFS_FILE_ID.clone(),
        &updated_clients,
    );

    // Persist the clients atomically with the new client's budget, deleting
    // the evicted clients' budgets. This also commits the budgets in memory.
    let upserts = vec![clients_file];
    let deletions = evicted.into_iter().map(ClientPk::Revocable).collect();
    let budget = payments_manager
        .upsert_budget(
            client_pk,
            budget_update,
            default_fiat_currency,
            upserts,
            deletions,
        )
        .await
        .context("Failed to persist the client and its budget")
        .map_err(CommonApiError::general)?;
    // Commit the new client in memory.
    *persist_lock.clients().write().unwrap() = updated_clients;

    Ok(CreateRevocableClientResponse {
        // Always `Some` since `node-v0.8.11`.
        user_pk: Some(user_pk),
        pubkey,
        created_at: now,
        effective_permissions,
        budget,
        eph_ca_cert_der: eph_ca_cert_der.0,
        rev_client_cert_der: rev_client_cert_der.0,
        rev_client_cert_key_der: rev_client_cert_key_der.0,
        gateway_proxy_token,
    })
}

/// Evicts old revoked/expired clients if we have too many, returning the
/// evicted clients' pubkeys. Returns an `Err` if we have too many clients and
/// can't evict any.
fn maybe_evict_revoked_clients(
    clients: &mut HashMap<ed25519::PublicKey, RevocableClient>,
    now: TimestampMs,
    limit: usize,
) -> anyhow::Result<Vec<ed25519::PublicKey>> {
    let mut evicted = Vec::new();
    if clients.len() < limit {
        return Ok(evicted);
    }

    // We'll almost never be at the limit, and if we are, we'll likely only
    // remove one client. However this while loop handles the case where we
    // reduce the limit and need to remove multiple clients.
    let target_len = limit.saturating_sub(1);
    while clients.len() > target_len {
        // Find the oldest revoked or expired clients
        let oldest_revoked_client = clients
            .values()
            .filter(|client| !client.is_valid_at(now))
            .min_by_key(|client| client.created_at)
            .map(|client| client.pubkey);

        match oldest_revoked_client {
            Some(pubkey) => {
                // Evict old, revoked client
                clients.remove(&pubkey).expect("Client should exist");
                evicted.push(pubkey);
            }
            None =>
                return Err(anyhow!(
                    "Reached maximum # of API clients. For more clients, please \
                 contact Lexe to explain why you need more than {} clients.",
                    RevocableClients::MAX_LEN,
                )),
        }
    }

    Ok(evicted)
}

/// Update an existing [`RevocableClient`] (revoke, set expiration, etc...).
#[instrument(skip_all, name = "(update-revocable-client)")]
pub async fn update_revocable_client<CM, PS, FRA>(
    authz: &VerifiedClientAuthorization,
    persister: &impl LexePersister,
    payments_manager: &PaymentsManager<CM, PS, FRA>,
    revocable_clients: &RevocableClientsHandle,
    default_fiat_currency: IsoCurrencyCode,
    req: UpdateClientWithBudgetRequest,
) -> Result<UpdateClientResponse, CommonApiError>
where
    CM: LexeChannelManager<PS>,
    PS: LexePaymentsPersister,
    FRA: LexeFiatRatesApi,
{
    let persist_lock = revocable_clients.persist_lock().await;
    if req.changes_grant() {
        authz.require_unlimited_budget(payments_manager).await?;
    }

    let client_pk = ClientPk::Revocable(req.client.pubkey);
    let budget_has_update = !req.budget.is_noop();
    if budget_has_update {
        payments_manager
            .check_upsert_budget(
                &client_pk,
                req.budget.clone(),
                default_fiat_currency,
            )
            .await
            .map_err(CommonApiError::general)?;
    }

    let mut updated_clients = persist_lock.clients().read().unwrap().clone();

    authz.require_update_covered(&req, &updated_clients)?;
    let UpdateClientWithBudgetRequest {
        client: client_update,
        budget: budget_update,
    } = req;

    // Get the client
    let pubkey = client_update.pubkey;
    let client = updated_clients.clients.get_mut(&pubkey).ok_or_else(|| {
        CommonApiError::general(format!("No revocable client with pk {pubkey}"))
    })?;

    // Update
    let updated_client = client
        .update(client_update)
        .map_err(CommonApiError::general)?;
    *client = updated_client.clone();

    // Generate the new file
    let clients_file = persister.encrypt_json::<RevocableClients>(
        RevocableClients::VFS_FILE_ID.clone(),
        &updated_clients,
    );

    let budget = if budget_has_update {
        // Persist the client atomically with its reconfigured budget. This
        // also commits the budget in memory.
        let upserts = vec![clients_file];
        let deletions = Vec::new();
        let budget = payments_manager
            .upsert_budget(
                client_pk,
                budget_update,
                default_fiat_currency,
                upserts,
                deletions,
            )
            .await
            .context("Failed to persist the client and its budget")
            .map_err(CommonApiError::general)?;
        // Commit the client in memory.
        *persist_lock.clients().write().unwrap() = updated_clients;
        budget
    } else {
        let retries = Retries::from_count(0);
        persister
            .persist_file(clients_file, retries)
            .await
            .context("Failed to persist updated RevocableClients")
            .map_err(CommonApiError::general)?;
        *persist_lock.clients().write().unwrap() = updated_clients;
        payments_manager
            .budget_info(&client_pk)
            .await
            .map_err(CommonApiError::general)?
    };

    Ok(UpdateClientResponse {
        client: RevocableClientWithBudget {
            client: updated_client,
            budget,
        },
    })
}

#[cfg(test)]
mod test {
    use futures::{FutureExt, future};
    use lexe_common::{ppm, sat, test_utils::arbitrary};
    use lexe_crypto::rng::FastRng;
    use proptest::{arbitrary::any, proptest};

    use super::*;
    use crate::graph_sync;

    #[test]
    fn test_maybe_evict_revoked_clients() {
        use proptest::{arbitrary::any, collection::vec};
        proptest!(|(
            clients in vec(any::<RevocableClient>(), 0..10),
            now: TimestampMs,
            limit in 0_usize..10,
        )| {
            // setup
            let mut clients = clients
                .into_iter()
                .map(|client| (client.pubkey, client))
                .collect::<HashMap<_, _>>();
            let num_before = clients.len();
            let num_evictable = clients
                .values()
                .filter(|client| !client.is_valid_at(now))
                .count();

            // evict bad clients
            let result = maybe_evict_revoked_clients(&mut clients, now, limit);

            // (rough) can't evict more than we expect
            let num_after = clients.len();
            let num_evicted = num_before - num_after;
            assert!(num_evicted <= num_evictable);

            // (precise) evict exactly what we expect
            let target_len = limit.saturating_sub(1);
            let expected_len = if num_before <= target_len {
                num_before
            } else {
                std::cmp::max(num_before - num_evictable, target_len)
            };
            assert_eq!(num_after, expected_len);

            // if we didn't evict enough, should return Err
            if num_after > target_len {
                result.unwrap_err();
            } else {
                assert_eq!(result.unwrap().len(), num_evicted);
            }
        });
    }

    #[test]
    fn test_validate_partner_fee() {
        let user_exists_fn: UserExistsFn =
            Arc::new(|_| future::ready(Ok(true)).boxed());
        let partners = PartnersInfo::current();
        let user_pk = UserPk::from_u64(123);
        let partner_pk = UserPk::from_u64(456);
        let inbound =
            |amount, prop_fee, base_fee| -> anyhow::Result<PartnerFeeFields> {
                futures::executor::block_on(validate::inbound_partner_fee(
                    &user_exists_fn,
                    &partners,
                    amount,
                    &user_pk,
                    &partner_pk,
                    prop_fee,
                    base_fee,
                ))
            };
        let outbound =
            |amount, prop_fee, base_fee| -> anyhow::Result<PartnerFeeFields> {
                futures::executor::block_on(validate::outbound_partner_fee(
                    &user_exists_fn,
                    &partners,
                    amount,
                    &user_pk,
                    &partner_pk,
                    prop_fee,
                    base_fee,
                ))
            };

        // ERR: no fees set
        inbound(Some(sat!(120_000)), None, None).unwrap_err();
        inbound(None, None, None).unwrap_err();
        outbound(sat!(120_000), None, None).unwrap_err();

        // ERR: base fee with amount=None
        inbound(None, Some(ppm!(0.50%)), Some(sat!(50))).unwrap_err();

        // Base fee only: fine for outbound, but not for inbound
        inbound(Some(sat!(120_000)), None, Some(sat!(10_000))).unwrap_err();
        outbound(sat!(120_000), None, Some(sat!(10_000)))
            .expect("Base-only fee is valid for outbound");

        // ERR: total fee too small
        inbound(Some(sat!(120_000)), Some(ppm!(0.49%)), None).unwrap_err();
        inbound(Some(sat!(120_000)), Some(ppm!(0.25%)), Some(sat!(100)))
            .unwrap_err();
        inbound(None, Some(ppm!(0.01%)), None).unwrap_err();
        inbound(None, Some(ppm!(0.49%)), None).unwrap_err();
        outbound(sat!(120_000), Some(ppm!(0.49%)), None).unwrap_err();

        // ERR: total fee too large
        inbound(Some(sat!(120_000)), Some(ppm!(50.0%)), None).unwrap_err();
        inbound(None, Some(ppm!(50.0%)), None).unwrap_err();
        inbound(None, Some(ppm!(99.0%)), None).unwrap_err();
        inbound(Some(sat!(120_000)), Some(ppm!(1.0%)), Some(sat!(59_000)))
            .unwrap_err();
        outbound(sat!(120_000), Some(ppm!(50.0%)), None).unwrap_err();

        // OK: amountless invoice with a prop fee
        assert_eq!(
            inbound(None, Some(ppm!(0.5%)), None).unwrap(),
            PartnerFeeFields {
                user_pk: partner_pk,
                prop_fee: Some(ppm!(0.5%)),
                base_fee: None,
                revshare: Some(ppm!(20.0%).to_decimal()),
            }
        );

        // OK: prop + base fee, inbound and outbound alike
        let expected = PartnerFeeFields {
            user_pk: partner_pk,
            prop_fee: Some(ppm!(0.5%)),
            base_fee: Some(sat!(1_200)),
            revshare: Some(ppm!(50.0%).to_decimal()),
        };
        assert_eq!(
            inbound(Some(sat!(120_000)), Some(ppm!(0.5%)), Some(sat!(1_200)))
                .unwrap(),
            expected
        );
        assert_eq!(
            outbound(sat!(120_000), Some(ppm!(0.5%)), Some(sat!(1_200)))
                .unwrap(),
            expected
        );
    }

    /// Offers whose paths start at the LSP have no first-hop fee; other offers
    /// use Lexe's default.
    #[test]
    fn offer_first_hop_fees() {
        let mut rng = FastRng::from_u64(20261203);
        let invoice = arbitrary::gen_value(&mut rng, any::<Bolt12Invoice>());
        let intro = match invoice.0.payment_paths()[0].introduction_node() {
            IntroductionNode::NodeId(node_id) => NodePk(*node_id),
            IntroductionNode::DirectedShortChannelId(..) =>
                panic!("Expected a node id"),
        };
        let other = arbitrary::gen_value(&mut rng, any::<NodePk>());

        let user_exists_fn: UserExistsFn =
            Arc::new(|_| future::ready(Ok(true)).boxed());
        let partners = PartnersInfo::current();
        let user_pk = UserPk::from_u64(123);
        let graph = graph_sync::test_utils::new_graph();
        let fees = |lsp_node_pk: &NodePk| {
            let lsp_info = LspInfo {
                node_pk: *lsp_node_pk,
                ..LspInfo::dummy()
            };
            let caller = PayCaller::UserNode {
                lsp_info: &lsp_info,
                user_exists_fn: &user_exists_fn,
                partners: &partners,
                user_pk: &user_pk,
            };
            caller.offer_first_hop_fees(invoice.0.payment_paths(), &graph)
        };

        // A Lexe user's offer
        assert_eq!(fees(&intro), FirstHopFeePolicy::ZERO);
        // An external offer
        assert_eq!(fees(&other), FirstHopFeePolicy::DEFAULT);
    }
}
