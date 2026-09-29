use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    iter, slice,
    sync::{Arc, RwLock},
    time::Duration,
};

use anyhow::{Context, anyhow, bail, ensure};
use lexe_api::{
    budget::{
        BitcoinBudgetInfo, Budget, BudgetExceeded, BudgetPaymentStatus,
        BudgetPolicy, ClientBudgets, ClientPk, GetClientBudgetPolicy,
        PersistedBudget,
        models::{BudgetInfo, UpdateBudgetParams},
    },
    def::FiatRatesBackendApi,
    models::command::{GetFiatRatesRequest, UpdatePersonalNote},
    types::{
        bolt12_invoice::Bolt12Invoice,
        bounded_string::BoundedString,
        invoice::Invoice,
        payments::{
            LnClaimId, OfferId, PaymentCreatedIndex, PaymentDirection,
            PaymentHash, PaymentId, PaymentKind, PaymentPreimage,
            PaymentStatus,
        },
        retries::Retries,
    },
    vfs::{UpsertOrDeleteFileBatchRequest, Vfs, VfsFile},
};
use lexe_common::{
    api::{
        fiat_rates::{FiatRates, IsoCurrencyCode},
        test_event::TestEvent,
    },
    ln::{amount::Amount, fees::FirstHopFeePolicy, hashes::Txid},
    time::TimestampMs,
};
use lexe_logger::debug_panic_release_log;
use lexe_tokio::{
    events_bus::{EventsBus, EventsRx},
    notify,
    notify_once::NotifyOnce,
    task::LxTask,
};
#[cfg(doc)]
use lightning::events::Event::PaymentFailed;
use lightning::{
    blinded_path::payment::BlindedPaymentPath,
    events::PaymentPurpose,
    ln::{
        channelmanager::{FailureCode, RecentPaymentDetails},
        outbound_payment::RetryableSendFailure,
    },
    routing::router::{BlindedTail, Path},
};
use tokio::{sync::MutexGuard, time::Instant};
use tracing::{debug, error, info, info_span, instrument, warn};

use crate::{
    esplora::{LexeEsplora, TxConfStatus},
    payments::{
        PaymentMetadataUpdate, PaymentV2, PaymentWithMetadata,
        inbound::{
            ClaimableError, InboundInvoicePaymentStatus,
            InboundOfferReusablePaymentV2, InboundSpontaneousPaymentV2,
            LnClaimCtx,
        },
        onchain::{OnchainReceiveV2, OnchainSendStatus},
        outbound::{
            DEFAULT_MAX_RETRY_ATTEMPTS, ExpireError, LxOutboundPaymentFailure,
        },
    },
    persister::{NodeState, PaymentsPersisterMethods},
    route::{self, LexeRouter, RouteTarget, RoutingContext, RoutingResult},
    test_event::TestEventSender,
    traits::{LexeChannelManager, LexeFiatRatesApi, LexePaymentsPersister},
    tx_broadcaster::TxBroadcaster,
    wallet::OnchainWallet,
};

/// The interval at which we check our pending payments for expired
/// invoices/offers.
const PAYMENT_EXPIRY_CHECK_INTERVAL: Duration = Duration::from_secs(120);
/// The interval at which we check our onchain payments for confirmations.
const ONCHAIN_PAYMENT_CHECK_INTERVAL: Duration = Duration::from_secs(120);
const PAYMENT_EXPIRY_CHECK_DELAY: Duration = Duration::from_secs(1);
const ONCHAIN_PAYMENT_CHECK_DELAY: Duration = Duration::from_secs(2);
/// How long after an onchain send's `created_at` we keep retrying to broadcast
/// it before giving up and canceling it.
const CREATED_SEND_REBROADCAST_TIMEOUT: Duration =
    Duration::from_secs(48 * 60 * 60);
/// The minimum time between checks of our spendable failed onchain payments.
const SPENDABLE_FAILED_ONCHAIN_PAYMENTS_CHECK_INTERVAL: Duration =
    Duration::from_secs(14 * 24 * 60 * 60);

/// Annotates that a given [`PaymentV2`] was returned by a `check_*` method
/// which successfully validated a proposed state transition.
/// [`CheckedPayment`]s should be persisted in order to transform into
/// [`PersistedPayment`]s.
#[must_use]
#[cfg_attr(test, derive(Debug, Eq, PartialEq))]
// TODO(max): This should be PaymentV2
// pub struct CheckedPayment(pub PaymentV2);
pub struct CheckedPayment(pub PaymentWithMetadata);

/// Annotates that a given [`PaymentV2`] was successfully persisted.
/// [`PersistedPayment`]s should be committed to the local payments state.
#[must_use]
pub struct PersistedPayment {
    // TODO(max): This should be PaymentV2
    // pub payment: PaymentV2,
    pub pwm: PaymentWithMetadata,
}

/// A pending payment just completed or failed.
///
/// Subscribe with [`PaymentsManager::subscribe_finalized`].
#[derive(Copy, Clone, Debug)]
pub struct PaymentFinalized {
    pub id: PaymentId,
    pub status: PaymentStatus,
}

/// The top-level, cloneable actor which exposes the main entrypoints for
/// various payment actions, including creating, updating, and finalizing
/// payments.
///
/// The primary responsibility of the [`PaymentsManager`] is to manage shared
/// access to the underlying payments state machine, and to coordinate callers,
/// the persister, and LDK to ensure that state updates are in sync, and that
/// there are no update / persist races.
#[derive(Clone)]
pub struct PaymentsManager<CM, PS, FRA> {
    data: Arc<tokio::sync::Mutex<PaymentsData>>,
    persister: PS,
    channel_manager: CM,
    router: Arc<LexeRouter>,
    fiat_rates_api: FRA,

    /// The user's current Human Bitcoin Address offer IDs.
    /// Payments to these offers will have `PaymentKind::HumanBitcoinAddress`.
    //
    // TODO(max): Minor bug if/when we later allow primary HBAs to expire: if a
    // custom primary lapses, payments to the generated fallback will not be
    // labelled as HBA until the node restarts.
    //
    // - Fix option 1 (interim workaround): Fetch all of our HBA offers from
    //   the backend at node start and check against `HashSet<OfferId>` when we
    //   receive an inbound offer payment. Works even if the HBA expires while
    //   we're running. If a new HBA is claimed, just insert into the set.
    // - Fix option 2 (proper fix): Implement out-of-line offers storage.
    //   Whenever an HBA offer is created, we set `is_hba == true` in the DB.
    //   When we receive an inbound offer payment, simply look up the offer by
    //   ID (which is also cacheable), and mark as HBA if the offer `is_hba`.
    hba_offer_ids: Arc<RwLock<HashSet<OfferId>>>,

    finalized_bus: EventsBus<PaymentFinalized>,

    test_event_tx: TestEventSender,
}

/// The main payments state machine, exposing private methods available only to
/// the [`PaymentsManager`].
///
/// Each state update consists of three stages:
///
/// 1) Check: We validate the proposed state transition, returning a
///    [`CheckedPayment`] if everything is OK. This is handled by the `check_*`
///    methods, which in turn delegate the heavy lifting to the corresponding
///    `check_*` methods available on each specific payment type.
/// 2) Persist: We persist the validated state transition, returning a
///    [`PersistedPayment`] if persistence succeeded. This is handled by the
///    [`upsert_payment`] and [`upsert_payment_batch`] methods.
/// 3) Commit: We commit the validated + persisted state transition to the local
///    state. This is done by [`PaymentsData::commit`].
///
/// Stages 2 and 3 MUST go through [`persist_and_commit`] or
/// [`persist_and_commit_batch`], which also publish [`PaymentFinalized`]
/// events. A payment committed any other way finalizes silently.
///
/// To prevent update and persist races, a (Tokio) lock to the [`PaymentsData`]
/// struct (or at least the [`PaymentId`] of the payment) should be held
/// throughout the entirety of the state update, including the all of the check,
/// persist, and commit stages. TODO(max): If this turns out to be a performance
/// bottleneck, we should switch to per-payment or per-payment-type locks.
///
/// A budgeted payment (one sent by a client) also updates its client's
/// [`Budget`]:
///
/// - [`new_payment`] registers it, persisting the budget with the payment.
/// - [`retry_payment`] re-checks the re-routed amount and fees.
/// - Finalization records its final status, persisting the budget with the
///   payment.
///
/// Persisting with the payment is atomic.
///
/// [`upsert_payment`]: PaymentsPersisterMethods::upsert_payment
/// [`upsert_payment_batch`]: PaymentsPersisterMethods::upsert_payment_batch
/// [`persist_and_commit`]: PaymentsManager::persist_and_commit
/// [`persist_and_commit_batch`]: PaymentsManager::persist_and_commit_batch
/// [`new_payment`]: PaymentsManager::new_payment
/// [`retry_payment`]: PaymentsManager::retry_payment
#[cfg_attr(test, derive(Clone, Debug))]
struct PaymentsData {
    pending: HashMap<PaymentId, PaymentWithMetadata>,
    /// A non-exhaustive cache of finalized payments.
    finalized_payments_cache:
        quick_cache::unsync::Cache<PaymentId, PaymentWithMetadata>,
    /// In-memory retry state for outbound payments currently in-flight.
    in_flight: HashMap<PaymentId, InFlightRetryState>,
    /// The spending budgets of clients.
    ///
    /// Every stored client has an entry, even if it can spend without limit.
    /// Revoked clients keep theirs until they are evicted.
    //
    // TODO(nicole): Store an entry for each NWC client.
    budgets: ClientBudgets,
}

/// In-memory state for an outbound payment that is currently being retried.
#[cfg_attr(test, derive(Clone, Debug))]
pub(crate) struct InFlightRetryState {
    /// Maximum number of retry attempts for this payment.
    pub max_attempts: u8,
    /// Number of send attempts so far, counting the current one.
    pub attempts_count: u8,
    /// SCIDs of channels that failed during previous attempts.
    /// Used to exclude these channels when computing retry routes.
    pub failed_channel_scids: HashSet<u64>,
    /// Indexes of the invoice's blinded paths that failed during previous
    /// attempts.
    pub failed_blinded_path_idxs: HashSet<u64>,
    pub invoice: LnInvoice,
    /// The amount the payee should receive, excluding fees. Routes may
    /// deliver more to satisfy `htlc_minimum_msat`.
    pub amount: Amount,
    /// The policy for the extra fee we pay our first hop.
    pub first_hop_fee_policy: FirstHopFeePolicy,
    /// The caller's bound on the total fees, if any.
    pub fee_limit: Option<Amount>,
    /// The extra fee our latest route actually pays our first hop. In MPP,
    /// routing reassigns the fee proportionally across shards, where the
    /// assigned amount is truncated. Re-routing may produce a different
    /// number of shards or change how the fee is proportioned, leading to
    /// variance due to truncation behavior. Thus, the first-hop fee is only
    /// final once the payment is no longer pending.
    pub latest_first_hop_fee: Amount,
}

/// What [`PaymentsManager::new_payment`] needs to retry a payment's sends.
pub struct RetryParams {
    pub invoice: LnInvoice,
    /// The amount the payee should receive, excluding fees.
    pub amount: Amount,
    pub first_hop_fee_policy: FirstHopFeePolicy,
    /// The caller's bound on the total fees, if any.
    pub fee_limit: Option<Amount>,
    /// The extra fee the first route pays our first hop.
    pub first_hop_fee: Amount,
}

/// A lightning invoice (BOLT11 or BOLT12).
#[derive(Clone, Debug)]
pub enum LnInvoice {
    Bolt11(Arc<Invoice>),
    Bolt12 {
        invoice: Arc<Bolt12Invoice>,
        // `invoice.payment_paths()`, but possibly advanced by one hop to
        // support LSP->Usernode offer payments.
        blinded_paths: Vec<BlindedPaymentPath>,
    },
}

impl LnInvoice {
    pub fn route_target(&self) -> RouteTarget<'_> {
        match self {
            Self::Bolt11(invoice) => RouteTarget::Bolt11(invoice),
            Self::Bolt12 {
                invoice,
                blinded_paths,
            } => RouteTarget::Bolt12 {
                invoice,
                blinded_paths,
            },
        }
    }

    pub fn payment_hash(&self) -> lightning::types::payment::PaymentHash {
        match self {
            Self::Bolt11(invoice) => invoice.payment_hash().into(),
            Self::Bolt12 {
                invoice,
                blinded_paths: _,
            } => invoice.0.payment_hash(),
        }
    }
}

/// The part of a failed payment path to avoid when retrying.
pub enum FailedPathPart<'a> {
    Channel(u64),
    BlindedPath(&'a BlindedTail),
}

impl<'a> FailedPathPart<'a> {
    /// From the fields of a [`PaymentPathFailed`] event.
    ///
    /// [`PaymentPathFailed`]: lightning::events::Event::PaymentPathFailed
    pub fn from_event(
        short_channel_id: Option<u64>,
        failed_within_blinded_path: bool,
        path: &'a Path,
    ) -> Option<Self> {
        match short_channel_id {
            Some(scid) => Some(Self::Channel(scid)),
            None if failed_within_blinded_path =>
                path.blinded_tail.as_ref().map(Self::BlindedPath),
            None => None,
        }
    }
}

/// The outcome of [`PaymentsManager::new_payment`]. Communicates whether the
/// payment in the `new_payment` registration attempt is actually new or
/// already exists.
pub enum NewPaymentResult {
    New(PaymentCreatedIndex),
    Exists(PaymentCreatedIndex),
}

/// Data required for a single payment send retry attempt.
struct RetryInfo {
    index: PaymentCreatedIndex,
    invoice: LnInvoice,
    amount: Amount,
    first_hop_fee_policy: FirstHopFeePolicy,
    fee_limit: Option<Amount>,
    failed_channel_scids: Vec<u64>,
    failed_blinded_path_idxs: Vec<u64>,
    /// The paying client, if the payment is budgeted.
    client_pk: Option<ClientPk>,
}

impl<CM, PS, FRA> PaymentsManager<CM, PS, FRA>
where
    CM: LexeChannelManager<PS>,
    PS: LexePaymentsPersister,
    FRA: LexeFiatRatesApi,
{
    /// Instantiates a new [`PaymentsManager`] and spawns associated tasks.
    pub fn new(
        persister: PS,
        channel_manager: CM,
        router: Arc<LexeRouter>,
        fiat_rates_api: FRA,
        hba_offer_ids: Arc<RwLock<HashSet<OfferId>>>,
        finalized_cache_capacity: usize,
        esplora: Arc<LexeEsplora>,
        pending_payments: Vec<PaymentWithMetadata>,
        client_budgets: ClientBudgets,
        wallet: OnchainWallet,
        tx_broadcaster: TxBroadcaster,
        onchain_recv_rx: notify::Receiver,
        test_event_tx: TestEventSender,
        shutdown: NotifyOnce,
    ) -> (Self, [LxTask<()>; 2]) {
        let pending = pending_payments
            .into_iter()
            // Check that payments are indeed pending before adding to hashmap
            .filter_map(|pwm| {
                let id = pwm.payment.id();
                let status = pwm.payment.status();

                if matches!(status, PaymentStatus::Pending) {
                    Some((id, pwm))
                } else if cfg!(debug_assertions) {
                    panic!("Payment {id} should've been pending, was {status}");
                } else {
                    error!("Payment {id} should've been pending, was {status}");
                    None
                }
            })
            .collect::<HashMap<PaymentId, PaymentWithMetadata>>();

        let finalized_payments_cache =
            quick_cache::unsync::Cache::new(finalized_cache_capacity);

        let data = Arc::new(tokio::sync::Mutex::new(PaymentsData {
            pending,
            finalized_payments_cache,
            in_flight: HashMap::new(),
            budgets: client_budgets,
        }));

        let this = Self {
            data,
            persister,
            channel_manager,
            router,
            fiat_rates_api,
            hba_offer_ids,
            finalized_bus: EventsBus::new(),
            test_event_tx,
        };

        let payments_tasks = [
            this.spawn_payment_expiry_checker(shutdown.clone()),
            this.spawn_onchain_checker(
                esplora,
                wallet,
                tx_broadcaster,
                onchain_recv_rx,
                shutdown.clone(),
            ),
        ];

        (this, payments_tasks)
    }

    fn spawn_payment_expiry_checker(
        &self,
        mut shutdown: NotifyOnce,
    ) -> LxTask<()> {
        let payman = self.clone();
        LxTask::spawn_with_span(
            "payment expiry checker",
            info_span!("(payment-expiry-checker)"),
            async move {
                let mut check_timer = tokio::time::interval_at(
                    Instant::now() + PAYMENT_EXPIRY_CHECK_DELAY,
                    PAYMENT_EXPIRY_CHECK_INTERVAL,
                );

                loop {
                    tokio::select! {
                        _ = check_timer.tick() => (),
                        () = shutdown.recv() => break,
                    }

                    let check_result = tokio::select! {
                        res = payman.check_payment_expiries() => res,
                        () = shutdown.recv() => break,
                    };

                    if let Err(e) = check_result {
                        error!("Error checking payment expiries: {e:#}");
                    }
                }

                info!("Invoice payment checker task shutting down");
            },
        )
    }

    /// Spawns a task that calls `check_onchain` periodically, or when notified
    /// by BDK sync completion.
    ///
    /// We only check for new / previously unknown payments after a successful
    /// BDK sync.
    fn spawn_onchain_checker(
        &self,
        esplora: Arc<LexeEsplora>,
        wallet: OnchainWallet,
        tx_broadcaster: TxBroadcaster,
        mut onchain_recv_rx: notify::Receiver,
        mut shutdown: NotifyOnce,
    ) -> LxTask<()> {
        let payman = self.clone();
        LxTask::spawn_with_span(
            "onchain checker",
            info_span!("(onchain-checker)"),
            async move {
                let mut timer = tokio::time::interval_at(
                    Instant::now() + ONCHAIN_PAYMENT_CHECK_DELAY,
                    ONCHAIN_PAYMENT_CHECK_INTERVAL,
                );
                loop {
                    // only check for new payments after BDK sync
                    let check_new = tokio::select! {
                        // triggered when we complete an on-chain BDK sync
                        () = onchain_recv_rx.recv() => {
                            timer.reset();
                            true
                        },
                        // triggered periodically. don't try to look for new
                        // onchain recvs until we complete the next sync.
                        _ = timer.tick() => false,
                        () = shutdown.recv() => break,
                    };

                    let res = tokio::select! {
                        res = payman.check_onchain(
                            &esplora,
                            &wallet,
                            &tx_broadcaster,
                            check_new,
                        ) => res,
                        () = shutdown.recv() => break,
                    };

                    if let Err(e) = res {
                        error!("Error checking onchain: {e:#}");
                    }
                }

                info!("Onchain receive checker task shutting down");
            },
        )
    }

    /// Spawns an ephemeral task which runs
    /// `check_spendable_failed_onchain_payments` if it last ran over
    /// `SPENDABLE_FAILED_ONCHAIN_PAYMENTS_CHECK_INTERVAL` ago.
    pub fn spawn_spendable_failed_onchain_payments_checker(
        &self,
        esplora: Arc<LexeEsplora>,
        node_state: Arc<tokio::sync::Mutex<NodeState>>,
        mut shutdown: NotifyOnce,
    ) -> LxTask<()> {
        let payman = self.clone();
        let check_if_due = async move {
            // Hold the lock across the check and persist so that concurrent
            // `NodeState` updates can't clobber each other.
            let mut locked_state = node_state.lock().await;

            let now = TimestampMs::now();
            let is_due = locked_state
                .latest_spendable_failed_onchain_payments_check
                .is_none_or(|latest_check| {
                    now.saturating_duration_since(latest_check)
                        > SPENDABLE_FAILED_ONCHAIN_PAYMENTS_CHECK_INTERVAL
                });
            if !is_due {
                return Ok(());
            }

            payman
                .check_spendable_failed_onchain_payments(&esplora)
                .await?;

            locked_state.latest_spendable_failed_onchain_payments_check =
                Some(now);
            let retries = Retries::from_count(1);
            payman
                .persister
                .persist_json(
                    NodeState::VFS_FILE_ID.clone(),
                    &*locked_state,
                    retries,
                )
                .await
                .context("Couldn't persist node state")?;

            anyhow::Ok(())
        };

        LxTask::spawn_with_span(
            "spendable failed onchain payments checker",
            info_span!("(spendable-failed-onchain-payments-checker)"),
            async move {
                let result = tokio::select! {
                    res = check_if_due => res,
                    () = shutdown.recv() => return,
                };
                if let Err(e) = result {
                    error!("Error checking spendable failed payments: {e:#}");
                }
            },
        )
    }

    /// Attempts to initiate one retry of a failed outbound invoice payment.
    ///
    /// Gets the in-flight state, computes a new route avoiding previously
    /// failed channels, and sends the payment again.
    ///
    /// NOTE: This performs full routing and should only be called from
    /// out-of-line `Event` handlers.
    ///
    /// Returns `Ok(())` if the payment was sent or is already in-flight.
    /// Returns `Err(failure)` if the payment should be failed permanently; the
    /// caller is responsible for persisting the failure.
    //
    // Event sources:
    // - `payment_failed` handler (after PaymentFailed event)
    #[instrument(skip_all, name = "(retry-payment)", fields(%retry.index.id))]
    async fn retry_payment(
        &self,
        retry: RetryInfo,
    ) -> Result<(), LxOutboundPaymentFailure> {
        debug!("Attempting retry");

        let target = retry.invoice.route_target();
        // TODO(a-mpch): Review if we should compute `num_usable_channels`
        let num_usable_channels = None;
        let mut payment_params = match route::build_payment_params(
            target,
            num_usable_channels,
            retry.failed_channel_scids,
        ) {
            Ok(params) => params,
            // Failed to build params (unlikely).
            Err(_) => return Err(LxOutboundPaymentFailure::LexeErr),
        };

        payment_params.previously_failed_blinded_path_idxs =
            retry.failed_blinded_path_idxs;

        // Create routing context and find a new route.
        let routing_context = RoutingContext::from_payment_params(
            &self.channel_manager,
            payment_params,
        );

        // TODO(nicole): Budget-limit-aware retry routing. Niche, so can wait.
        let route_result = routing_context.find_route(
            &self.router,
            retry.amount,
            retry.first_hop_fee_policy,
            retry.fee_limit,
        );
        let RoutingResult {
            route,
            first_hop_fee,
            ..
        } = match route_result {
            Ok(r) => r,
            Err(_) => {
                // No route found, give up immediately.
                debug!("No route found, no more retries");
                return Err(LxOutboundPaymentFailure::NoRoute);
            }
        };

        // The retry re-routed, so its amount and fees may differ from those
        // reserved when the payment was registered. Re-check them against the
        // paying client's budget before sending.
        if let Some(client_pk) = retry.client_pk {
            let mut locked_data = self.data.lock().await;

            let maybe_budget = locked_data.budgets.get(&client_pk).cloned();
            let mut budget = match maybe_budget {
                Some(b) => b,
                None => {
                    // Very rarely, the client was evicted before the retry.
                    let id = retry.index.id;
                    warn!(
                        "Retried payment {id}'s client {client_pk} has no budget"
                    );
                    return Err(LxOutboundPaymentFailure::LexeErr);
                }
            };

            let total =
                route::amount(&route).saturating_add(route::fees(&route));
            if let Err(e) = budget.update_pending_payment(retry.index, total) {
                warn!("Retry rejected by the client's budget: {e:#}");
                let over_budget =
                    e.chain().any(|cause| cause.is::<BudgetExceeded>());
                return Err(if over_budget {
                    LxOutboundPaymentFailure::BudgetExceeded
                } else {
                    LxOutboundPaymentFailure::NoRoute
                });
            }
            let persist_result =
                ClientBudgets::persist(&*self.persister, client_pk, budget)
                    .await;
            let persisted_budget = match persist_result {
                Ok(b) => b,
                Err(e) => {
                    warn!("Failed to persist the updated budget: {e:#}");
                    return Err(LxOutboundPaymentFailure::LexeErr);
                }
            };
            locked_data.budgets.commit(persisted_budget);
        }

        let recipient_fields = target.recipient_onion(route.get_total_amount());
        let payment_hash = retry.invoice.payment_hash();
        let Some(payment_id) = retry.index.id.ldk_outbound_id() else {
            return Err(LxOutboundPaymentFailure::LexeErr);
        };

        let send_result = self.channel_manager.send_payment_with_route(
            route,
            payment_hash,
            recipient_fields,
            payment_id,
        );

        match send_result {
            Ok(()) => {
                self.data
                    .lock()
                    .await
                    .increment_attempt(&retry.index.id, first_hop_fee);
                info!("Retry send succeeded, waiting for events");
                return Ok(());
            }
            Err(RetryableSendFailure::DuplicatePayment) => {
                // Payment is already in-flight with LDK. We'll receive
                // PaymentSent or PaymentFailed events when it completes.
                debug!("Payment already in-flight, waiting for events");
                return Ok(());
            }
            Err(RetryableSendFailure::PaymentExpired) => {
                return Err(LxOutboundPaymentFailure::Expired);
            }
            Err(RetryableSendFailure::RouteNotFound) => {
                // Shouldn't happen after find_route succeeded.
                return Err(LxOutboundPaymentFailure::NoRoute);
            }
            Err(RetryableSendFailure::OnionPacketSizeExceeded) => {
                return Err(LxOutboundPaymentFailure::MetadataTooLarge);
            }
        }
    }

    /// Register a new, globally-unique payment.
    ///
    /// Returns [`NewPaymentResult::Exists`] with the existing index if already
    /// registered. Used for payment idempotency.
    ///
    /// A budgeted payment (one sent by a client) is registered in its client's
    /// budget first, valued at the latest fiat rate; a payment which doesn't
    /// fit the budget is never created.
    ///
    /// With `retry`, a new payment also starts its in-flight retry state so
    /// its LDK events always find it. This state is in-memory only, so
    /// payments fail fast after a restart.
    #[instrument(skip_all, name = "(new-payment)")]
    pub async fn new_payment(
        &self,
        payment: PaymentWithMetadata,
        retry: Option<RetryParams>,
    ) -> anyhow::Result<NewPaymentResult> {
        let mut locked_data = self.data.lock().await;
        self.new_payment_inner(&mut locked_data, payment, retry)
            .await
    }

    /// [`Self::new_payment`] with a pre-acquired lock.
    async fn new_payment_inner(
        &self,
        locked_data: &mut MutexGuard<'_, PaymentsData>,
        mut payment: PaymentWithMetadata,
        retry: Option<RetryParams>,
    ) -> anyhow::Result<NewPaymentResult> {
        let id = payment.payment.id();
        info!(%id, "Registering new payment");

        let existing_payment = self
            .get_cow_payment(locked_data, &id)
            .await
            .context("Could not get existing payment")?;

        // Idempotency: return payment if already exists.
        if let Some(pwm) = existing_payment {
            let created_at = pwm
                .payment
                .created_at()
                .expect("All persisted payments must have a created_at set");
            let index = PaymentCreatedIndex { created_at, id };
            return Ok(NewPaymentResult::Exists(index));
        }

        let created_at = payment
            .payment
            .set_created_at_idempotent(TimestampMs::now());
        let index = PaymentCreatedIndex { created_at, id };

        // Check. Ensure a client's outbound payment fits its budget.
        let is_outbound =
            payment.payment.direction() == PaymentDirection::Outbound;
        let updated_budget =
            if is_outbound && let Some(client_pk) = payment.metadata.client() {
                let amount = payment
                    .payment
                    .amount()
                    .context("Budgeted payment has no amount")?;
                let total = amount.saturating_add(payment.payment.fee());

                let mut budget =
                    locked_data.budgets.get(&client_pk).cloned().with_context(
                        || format!("No budget for client {client_pk}"),
                    )?;

                // Price the payment in the budget's currency.
                let fiat_rates =
                    self.fetch_fiat_rate(budget.fiat_currency()).await?;
                budget.register_new_payment(index, total, &fiat_rates)?;
                Some((client_pk, budget))
            } else {
                None
            };
        let checked = CheckedPayment(payment);

        // Persist and commit
        self.persist_and_commit(locked_data, checked, updated_budget)
            .await?;

        if let Some(retry) = retry {
            debug!(%id, "Starting in-flight retry tracking");
            let state = InFlightRetryState {
                max_attempts: DEFAULT_MAX_RETRY_ATTEMPTS,
                attempts_count: 1,
                failed_channel_scids: HashSet::new(),
                failed_blinded_path_idxs: HashSet::new(),
                invoice: retry.invoice,
                amount: retry.amount,
                first_hop_fee_policy: retry.first_hop_fee_policy,
                fee_limit: retry.fee_limit,
                latest_first_hop_fee: retry.first_hop_fee,
            };
            locked_data.start_in_flight(id, state);
        }

        Ok(NewPaymentResult::New(index))
    }

    /// Get a [`PaymentWithMetadata`] by its [`PaymentId`].
    /// Returns the in-memory payment if cached, fetches from the DB otherwise.
    pub async fn get_payment(
        &self,
        id: &PaymentId,
    ) -> anyhow::Result<Option<PaymentWithMetadata>> {
        let mut locked_data = self.data.lock().await;
        self.get_cow_payment(&mut locked_data, id)
            .await
            .map(|maybe_payment| maybe_payment.map(|p| p.into_owned()))
    }

    /// Subscribe to [`PaymentFinalized`] events published from now on.
    pub fn subscribe_finalized(&self) -> EventsRx<PaymentFinalized> {
        self.finalized_bus.subscribe()
    }

    /// Wait until a payment finalizes or the `deadline` passes, then return
    /// its latest state, which is still pending if the deadline passed first.
    pub async fn wait_for_finalized(
        &self,
        id: &PaymentId,
        deadline: Instant,
    ) -> anyhow::Result<PaymentWithMetadata> {
        // Subscribe before reading, so we can't miss the event.
        let mut finalized_rx = self.subscribe_finalized();
        let pwm = self.get_payment(id).await?.context("Payment not found")?;
        if pwm.payment.status().is_finalized() {
            return Ok(pwm);
        }

        // A lagging receiver may miss the event and wait out the deadline, but
        // the read below still returns the latest state.
        let finalized = finalized_rx.recv_filtered(|event| event.id == *id);
        let _ = tokio::time::timeout_at(deadline, finalized).await;

        self.get_payment(id).await?.context("Payment not found")
    }

    /// Given a locked [`PaymentsData`], get either a reference to an in-memory
    /// payment or an owned payment fetched from the DB, if it exists.
    async fn get_cow_payment<'param>(
        &self,
        locked_data: &'param mut MutexGuard<'_, PaymentsData>,
        id: &PaymentId,
    ) -> anyhow::Result<Option<Cow<'param, PaymentWithMetadata>>> {
        // Check if payment exists WITHOUT borrowing the data. This convinces
        // the borrow checker that the code paths are mutually exclusive:
        //
        // - If in_memory=true: we only do an immutable borrow (get ref, return)
        // - If in_memory=false: we only do mutable borrows (insert into cache)
        //
        // Without this, the compiler can't prove the borrows don't overlap.
        let in_memory = locked_data.pending.contains_key(id)
            || locked_data.finalized_payments_cache.contains_key(id);

        if in_memory {
            let payment = locked_data
                .pending
                .get(id)
                .or_else(|| locked_data.finalized_payments_cache.get(id))
                .expect("Just checked it exists above");
            return Ok(Some(Cow::Borrowed(payment)));
        }

        let maybe_pwm =
            self.persister.get_payment_with_metadata_by_id(*id).await?;

        if let Some(ref pwm) = maybe_pwm {
            locked_data
                .finalized_payments_cache
                .insert(*id, pwm.clone());
        }

        Ok(maybe_pwm.map(Cow::Owned))
    }

    /// Attempt to update the personal note on a payment.
    #[instrument(skip_all, name = "(update-personal-note)")]
    pub async fn update_personal_note(
        &self,
        update: UpdatePersonalNote,
    ) -> anyhow::Result<()> {
        let id = update.index.id;
        info!(%id, "Updating payment note");
        let mut locked_data = self.data.lock().await;

        // TODO(max): During the payments v2 logic migration, we have to hold
        // the lock for consistency. Once we move to payments v2 persistence,
        // this method should not exist; the `update_personal_note` API handler
        // should call into the `PaymentMetadataManager` which manages all
        // payment metadata reads/writes.
        //
        // For now, we intentionally *don't* read from our PaymentsData cache,
        // since the note won't be in the PaymentV2 type in the future.

        // Update
        let mut pwm = self
            .persister
            .get_payment_with_metadata_by_id(update.index.id)
            .await
            .context("Could not get payment to update note")?
            .context("Payment not found")?;
        pwm.metadata.personal_note =
            update.personal_note.map(BoundedString::into_inner);

        // Persist and commit
        let budget = None;
        self.persist_and_commit(&mut locked_data, CheckedPayment(pwm), budget)
            .await?;

        debug!(%id, "Successfully updated payment note");
        Ok(())
    }

    /// Cancels a payment at the user's request.
    /// Idempotent: Returns [`Ok`] if the payment was already canceled.
    ///
    /// - Inbound invoice payments can be canceled until we begin claiming.
    /// - Other payment types cannot be canceled; e.g. in-flight outbound
    ///   Lightning payments fail on their own once retries are exhausted.
    //
    // Event sources:
    // - `cancel_payment` API
    #[instrument(skip_all, name = "(cancel-payment)", fields(%id))]
    pub async fn cancel_payment(&self, id: PaymentId) -> anyhow::Result<()> {
        use InboundInvoicePaymentStatus::*;

        info!("Canceling payment");
        let mut locked_data = self.data.lock().await;

        let pwm = self
            .get_cow_payment(&mut locked_data, &id)
            .await
            .context("Could not get payment")?
            .context("Payment not found")?;

        // Only inbound invoice payments can be canceled.
        // Keep in sync with `LexeWallet::cancel_payment` and the app's
        // `ShortPaymentExt.isCancelable`.
        let iip = match &pwm.payment {
            PaymentV2::InboundInvoice(iip) => iip,
            _ => bail!("Only inbound invoice payments can be canceled"),
        };

        match iip.status {
            InvoiceGenerated | Claiming => (),
            Completed => bail!("Payment already completed"),
            Expired => bail!("Payment already expired"),
            // Idempotency: canceling an already-canceled payment returns Ok.
            Canceled => return Ok(()),
        }

        // Check
        let checked_iip = iip
            .check_cancel(TimestampMs::now())
            .context("Invalid state transition")?;
        let iipwm = PaymentWithMetadata {
            payment: checked_iip,
            metadata: pwm.metadata.clone(),
        };
        let checked = CheckedPayment(iipwm.into_enum());

        // Persist and commit
        let budget = None;
        self.persist_and_commit(&mut locked_data, checked, budget)
            .await?;

        Ok(())
    }

    // --- Client budgets --- //

    /// Every stored client budget, as of now. [`None`] means no spending
    /// limit.
    pub async fn budget_infos(&self) -> HashMap<ClientPk, Option<BudgetInfo>> {
        let now = TimestampMs::now();
        self.data
            .lock()
            .await
            .budgets
            .iter()
            .map(|(client_pk, budget)| (*client_pk, budget.info(now)))
            .collect()
    }

    /// A client's budget, as of now. [`None`] means no spending limit.
    pub async fn budget_info(
        &self,
        client_pk: &ClientPk,
    ) -> anyhow::Result<Option<BudgetInfo>> {
        let locked_data = self.data.lock().await;
        let budget = locked_data
            .budgets
            .get(client_pk)
            .with_context(|| format!("No budget for client {client_pk}"))?;
        Ok(budget.info(TimestampMs::now()))
    }

    /// A client's budget as of now, priced in bitcoin at the current rate.
    /// [`None`] if the client has no budget or no spending limit.
    pub async fn bitcoin_budget_info(
        &self,
        client_pk: &ClientPk,
    ) -> anyhow::Result<Option<BitcoinBudgetInfo>> {
        let maybe_budget =
            self.data.lock().await.budgets.get(client_pk).cloned();
        let Some(budget) = maybe_budget else {
            return Ok(None);
        };

        let btc_price = if budget.has_fiat_limit() {
            let fiat_rates =
                self.fetch_fiat_rate(budget.fiat_currency()).await?;
            Some(budget.btc_price(&fiat_rates)?)
        } else {
            None
        };
        budget.bitcoin_info(TimestampMs::now(), btc_price)
    }

    /// Check that [`Self::upsert_budget`] would accept `update`, without
    /// persisting it.
    pub async fn check_upsert_budget(
        &self,
        client_pk: &ClientPk,
        update: UpdateBudgetParams,
        default_fiat_currency: IsoCurrencyCode,
    ) -> anyhow::Result<()> {
        let (budget, is_new) = {
            let locked_data = self.data.lock().await;
            let current = locked_data.budgets.get(client_pk);
            let now = TimestampMs::now();
            let budget =
                Budget::upsert(current, update, default_fiat_currency, now)?;
            (budget, current.is_none())
        };

        // Existing budgets cannot change fiat currency, so only check new
        // budgets for a supported BTC rate.
        // TODO(nicole): Hardcode the supported currencies client-side (and in
        // CLI flags), so an unsupported currency is rejected before reaching
        // the node.
        if is_new {
            self.fetch_fiat_rate(budget.fiat_currency())
                .await
                .context("Failed to create the client's budget")?;
        }
        Ok(())
    }

    /// Upsert a client's budget (see [`Budget::upsert`]), persisting it
    /// atomically with `upserts` and deleting budgets for `deletions`.
    pub async fn upsert_budget(
        &self,
        client_pk: ClientPk,
        update: UpdateBudgetParams,
        default_fiat_currency: IsoCurrencyCode,
        mut upserts: Vec<VfsFile>,
        deletions: Vec<ClientPk>,
    ) -> anyhow::Result<Option<BudgetInfo>> {
        let mut locked_data = self.data.lock().await;
        let current = locked_data.budgets.get(&client_pk);
        let now = TimestampMs::now();
        let budget =
            Budget::upsert(current, update, default_fiat_currency, now)?;
        let info = budget.info(now);

        upserts.push(ClientBudgets::encrypt(
            &*self.persister,
            client_pk,
            &budget,
        ));
        let deletes = deletions.iter().map(ClientBudgets::file_id).collect();
        let req = UpsertOrDeleteFileBatchRequest { upserts, deletes };
        self.persister
            .upsert_or_delete_file_batch(req)
            .await
            .context("Could not persist budgets")?;

        locked_data
            .budgets
            .commit(PersistedBudget { budget, client_pk });
        for client_pk in &deletions {
            locked_data.budgets.commit_removal(client_pk);
        }
        Ok(info)
    }

    /// Check whether a new payment costing `total`, its amount plus fees,
    /// would fit the client's budget, without registering it.
    pub async fn check_budget(
        &self,
        client_pk: ClientPk,
        total: Amount,
    ) -> anyhow::Result<()> {
        let locked_data = self.data.lock().await;
        let budget = locked_data
            .budgets
            .get(&client_pk)
            .with_context(|| format!("No budget for client {client_pk}"))?;
        if budget.policy().is_none() {
            // No spending limit
            return Ok(());
        }

        let fiat_rates = self.fetch_fiat_rate(budget.fiat_currency()).await?;
        let btc_price = budget.btc_price(&fiat_rates)?;
        let now = TimestampMs::now();
        budget.check_spendable(total, btc_price, now)
    }

    /// Fetch the BTC rate for `currency`.
    //
    // TODO(nicole): Maintain a `FiatRatesCache` at the meganode level, updated
    // via a websocket subscription to the backend, and pass it in place of
    // `fiat_rates_api`, removing the `FRA` generic.
    pub async fn fetch_fiat_rate(
        &self,
        currency: IsoCurrencyCode,
    ) -> anyhow::Result<FiatRates> {
        let req = GetFiatRatesRequest {
            currency_codes: Some(vec![currency]),
        };
        self.fiat_rates_api
            .get_fiat_rates(req)
            .await
            .with_context(|| format!("Could not fetch the BTC/{currency} rate"))
    }

    // --- Payment state machine --- //

    /// Handles a [`PaymentClaimable`] event.
    ///
    /// [`PaymentClaimable`]: lightning::events::Event::PaymentClaimable
    //
    // Event sources:
    // - `EventHandler` -> `Event::PaymentClaimable` (replayable)
    #[instrument(skip_all, name = "(payment-claimable)")]
    pub async fn payment_claimable(
        &self,
        purpose: PaymentPurpose,
        hash: PaymentHash,
        // TODO(phlip9): make non-Option once replaying events drain in prod
        claim_id: Option<LnClaimId>,
        amt_msat: u64,
        skimmed_fee: Option<Amount>,
    ) -> anyhow::Result<()> {
        // MUST call one of these before this function returns:
        // - `channel_manager.claim_funds*`
        // - `channel_manager.fail_htlc_backwards*`

        let now = TimestampMs::now();
        let amount = Amount::from_msat(amt_msat);
        info!(%amount, %hash, "Handling PaymentClaimable");

        // TODO(max): Get offer from out-of-line storage
        let offer = None;

        // The conversion can only fail if the preimage is unknown.
        let claim_ctx = LnClaimCtx::new(purpose, hash, claim_id, offer)
            .inspect_err(|_| {
                self.channel_manager.fail_htlc_backwards_with_reason(
                    &hash.into(),
                    FailureCode::IncorrectOrUnknownPaymentDetails,
                )
            })?;

        let preimage = claim_ctx.preimage();

        // If we're receiving to the user's active HBA,
        // label the payment with `PaymentKind::HumanBitcoinAddress`.
        let kind = match &claim_ctx {
            LnClaimCtx::Bolt12Offer(ctx)
                if self
                    .hba_offer_ids
                    .read()
                    .unwrap()
                    .contains(&ctx.offer_id) =>
                PaymentKind::HumanBitcoinAddress,
            _ => PaymentKind::Offer,
        };

        // NOTE: avoid touching the ChannelManager while holding the lock
        let handle_claimable = || async {
            let mut locked_data = self.data.lock().await;

            // The PaymentClaimable docs have a note that LDK will not stop an
            // inbound payment from being paid multiple times. We should fail
            // the payment in this case because:
            // - This messes up (or significantly complicates) our accounting
            // - This likely reflects an error on the receiver's part (reusing
            //   the same invoice for multiple payments, which would allow any
            //   nodes along the first payment path to steal later payments)
            // - We should not allow payments to go through, in order to teach
            //   users that this is not an acceptable way to use lightning,
            //   because it is not safe. It is not hard to imagine users
            //   developing the misconception that it is safe to reuse invoices
            //   if duplicate payments actually do succeed.
            let is_finalized = self
                .get_cow_payment(&mut locked_data, &claim_ctx.id())
                .await
                .context("Could not get payment")
                // Couldn't check if finalized; have to retry handling later.
                .map_err(ClaimableError::Replay)?
                .is_some_and(|p| p.payment.status().is_finalized());
            if is_finalized {
                warn!(%amount, %hash, "Already finalized");
                // Clear these pending HTLCs (if they still exist) so they don't
                // stick around until expiration
                return Err(ClaimableError::FailBackHtlcsTheirFault);
            }

            // Check
            let checked =
                // `check_payment_claimable` precondition: must not be finalized
                locked_data.check_payment_claimable(
                    claim_ctx, amount, skimmed_fee, kind, now,
                )?;

            // Persist and commit
            let budget = None;
            self.persist_and_commit(&mut locked_data, checked, budget)
                .await
                .map_err(ClaimableError::Persist)?;

            Ok::<(), ClaimableError>(())
        };

        // Callback into the channel manager
        let hash = hash.into();
        match handle_claimable().await {
            Ok(()) => {
                // Everything ok; claim the payment.
                self.channel_manager.claim_funds(preimage.into());
                self.test_event_tx.send(TestEvent::PaymentClaimable);
            }
            Err(ClaimableError::IgnoreAndReclaim) => {
                // Maybe we crashed before channel manager could persist;
                // re-claim the payment.
                self.channel_manager.claim_funds(preimage.into());
            }
            Err(ClaimableError::Replay(e)) => {
                self.channel_manager.fail_htlc_backwards_with_reason(
                    &hash,
                    FailureCode::IncorrectOrUnknownPaymentDetails,
                );
                return Err(e);
            }
            Err(ClaimableError::Persist(e)) => {
                warn!("Failed to persist payment after claimable: {e:#}");
                self.channel_manager.fail_htlc_backwards_with_reason(
                    &hash,
                    FailureCode::TemporaryNodeFailure,
                );
            }
            Err(ClaimableError::FailBackHtlcsTheirFault) => {
                self.channel_manager.fail_htlc_backwards_with_reason(
                    &hash,
                    FailureCode::IncorrectOrUnknownPaymentDetails,
                );
            }
        }

        // Q: What about if we handle a `PaymentClaimable` event, call
        // claim_funds, handle a `PaymentClaimed` event, then crash before the
        // channel manager is persisted? Wouldn't that mean that when we replay
        // the `PaymentClaimable` event upon restart, that the state transition
        // would be rejected because the `Payment` is persisted as already
        // `Completed`, when we actually need to call `claim_funds` again?
        //
        // A: `PaymentClaimable` will never appear in the same
        // `ChannelManager::pending_events` batch as the `PaymentClaimed` event,
        // since `claim_funds` generates `MessageSendEvent`s which the
        // `PeerManager` needs to handle before the payment is actually claimed
        // (source: claim_funds docs). After the event handler (which is what
        // calls this function) returns, the channel manager gets repersisted
        // (in the BGP). Thus, if a persisted `Payment` is already `Completed`,
        // then it must be true that the persisted channel manager is aware that
        // we have already called `claim_funds`, and thus it does not need to be
        // called again.

        info!("Handled PaymentClaimable");
        Ok(())
    }

    /// Handles a [`PaymentClaimed`] event.
    ///
    /// [`PaymentClaimed`]: lightning::events::Event::PaymentClaimed
    //
    // Event sources:
    // - `EventHandler` -> `Event::PaymentClaimed` (replayable)
    #[instrument(skip_all, name = "(payment-claimed)")]
    pub async fn payment_claimed(
        &self,
        purpose: PaymentPurpose,
        hash: PaymentHash,
        claim_id: Option<LnClaimId>,
        amt_msat: u64,
    ) -> anyhow::Result<()> {
        let amount = Amount::from_msat(amt_msat);
        info!(%amount, %hash, "Handling PaymentClaimed");

        // TODO(max): Get offer from out-of-line storage
        let offer = None;
        let claim_ctx = LnClaimCtx::new(purpose, hash, claim_id, offer)?;

        let mut locked_data = self.data.lock().await;

        // check_payment_claimed precondition: Must not be finalized
        let is_finalized = self
            .get_cow_payment(&mut locked_data, &claim_ctx.id())
            .await
            .context("Could not get payment")?
            .is_some_and(|p| p.payment.status().is_finalized());
        if is_finalized {
            warn!(%amount, %hash, "Already finalized");
            // Idempotency: If the payment was already finalized,
            //              we don't need to do anything.
            return Ok(());
        }

        // Check
        let checked = locked_data
            .check_payment_claimed(claim_ctx, amount)
            .context("Error validating PaymentClaimed")?;

        // Persist and commit
        let budget = None;
        self.persist_and_commit(&mut locked_data, checked, budget)
            .await?;

        // TODO(phlip9): test event is not the right approach for observing
        // a payment's status.
        self.test_event_tx.send(TestEvent::PaymentClaimed);

        Ok(())
    }

    /// Handles an `EventHandler` -> [`PaymentSent`] event (replayable).
    ///
    /// [`PaymentSent`]: lightning::events::Event::PaymentSent
    //
    // Event sources:
    // - `EventHandler` -> `Event::PaymentSent` (replayable)
    #[instrument(skip_all, name = "(payment-sent)", fields(%hash), err)]
    pub async fn payment_sent(
        &self,
        id: PaymentId,
        hash: PaymentHash,
        preimage: PaymentPreimage,
        maybe_amount_msat: Option<u64>,
        fees_paid_msat: u64,
        maybe_bolt12_invoice: Option<Arc<Bolt12Invoice>>,
    ) -> anyhow::Result<()> {
        let maybe_amount = maybe_amount_msat.map(Amount::from_msat);
        let fees_paid = Amount::from_msat(fees_paid_msat);
        info!(?maybe_amount, %fees_paid, "Handling PaymentSent");

        let mut locked_data = self.data.lock().await;

        // check_payment_sent precondition: Must not be finalized
        let is_finalized = self
            .get_cow_payment(&mut locked_data, &id)
            .await
            .context("Could not get payment")?
            .is_some_and(|p| p.payment.status().is_finalized());
        if is_finalized {
            warn!(%hash, "Already finalized");
            // Idempotency: If the payment was already finalized,
            //              we don't need to do anything.
            return Ok(());
        }

        let latest_first_hop_fee = locked_data
            .get_in_flight(&id)
            .map(|state| state.latest_first_hop_fee);

        // Check
        let checked = locked_data
            .check_payment_sent(
                id,
                hash,
                preimage,
                maybe_amount,
                fees_paid,
                latest_first_hop_fee,
                maybe_bolt12_invoice,
            )
            .context("Error validating PaymentSent")?;
        let updated_budget =
            budget_helpers::finalize(&locked_data.budgets, &checked)?;

        // Persist and commit
        self.persist_and_commit(&mut locked_data, checked, updated_budget)
            .await?;

        // Clean up in-flight retry state since payment succeeded
        locked_data.remove_in_flight(&id);

        // TODO(phlip9): test event is not the right approach for observing
        // a payment's status.
        self.test_event_tx.send(TestEvent::PaymentSent);

        Ok(())
    }

    /// Registers that an outbound Lightning payment has failed, retrying it if
    /// it has attempts left. Called in response to a [`PaymentFailed`] event.
    ///
    /// [`PaymentFailed`]: lightning::events::Event::PaymentFailed
    //
    // Event sources:
    // - `EventHandler` -> `Event::PaymentFailed` (replayable)
    #[instrument(skip_all, name = "(payment-failed)", fields(?failure, %id), err)]
    pub async fn payment_failed(
        &self,
        id: PaymentId,
        payment_hash: Option<PaymentHash>,
        failure: LxOutboundPaymentFailure,
    ) -> anyhow::Result<()> {
        warn!("handling PaymentFailed");

        if self.has_newer_attempt(&id, payment_hash) {
            warn!(%id, "Newer attempt in flight; ignoring stale failure");
            return Ok(());
        }

        let mut locked_data = self.data.lock().await;

        // Idempotency: if the payment is already finalized, do nothing.
        let is_finalized = self
            .get_cow_payment(&mut locked_data, &id)
            .await
            .context("Could not get payment")?
            .is_some_and(|p| p.payment.status().is_finalized());
        if is_finalized {
            warn!(%id, "Already finalized");
            return Ok(());
        }

        let maybe_retry = locked_data.maybe_acquire_retry(&id, &failure);
        // Don't hold the lock while routing or calling the channel manager.
        drop(locked_data);
        let final_failure = match maybe_retry {
            Some(retry) => match self.retry_payment(retry).await {
                // Retry started, payment is in-flight.
                Ok(()) => return Ok(()),
                // Retry failed, use this as the latest failure reason.
                Err(retry_failure) => retry_failure,
            },
            // No retry attempted, use the original failure.
            None => failure,
        };

        // Another handler may have retried since our first check, perhaps
        // using up the attempts we found exhausted. A retry records its
        // attempt only after LDK accepts its send, so LDK lists it by now.
        if self.has_newer_attempt(&id, payment_hash) {
            return Ok(());
        }

        let mut locked_data = self.data.lock().await;
        self.finalize_failed(&mut locked_data, id, final_failure)
            .await
    }

    /// Returns whether LDK has a pending or fulfilled attempt for this payment.
    ///
    /// LDK forgets a payment once it fails, so any pending or fulfilled
    /// attempt must be newer than a failure we're handling (for example, a
    /// replayed `PaymentFailed`). Call it without holding `self.data`, which we
    /// never hold while calling into the channel manager.
    fn has_newer_attempt(
        &self,
        id: &PaymentId,
        payment_hash: Option<PaymentHash>,
    ) -> bool {
        // Offers that fail before getting an invoice have no hash.
        let Some(payment_hash) = payment_hash else {
            return false;
        };
        let ldk_id = id.ldk_outbound_id();
        let ldk_hash =
            lightning::types::payment::PaymentHash::from(payment_hash);
        self.channel_manager
            .list_recent_payments()
            .iter()
            .any(|payment| {
                let (payment_id, payment_hash) = match payment {
                    RecentPaymentDetails::Pending {
                        payment_id,
                        payment_hash,
                        ..
                    } => (payment_id, Some(payment_hash)),
                    RecentPaymentDetails::Fulfilled {
                        payment_id,
                        payment_hash,
                        ..
                    } => (payment_id, payment_hash.as_ref()),
                    _ => return false,
                };
                Some(*payment_id) == ldk_id && payment_hash == Some(&ldk_hash)
            })
    }

    /// Registers that LDK rejected an outbound Lightning payment's initial
    /// send outright. LDK doesn't track the payment and won't emit a
    /// [`PaymentFailed`] or [`PaymentSent`] for it, so it fails without retry.
    ///
    /// [`PaymentSent`]: lightning::events::Event::PaymentSent
    /// [`PaymentFailed`]: lightning::events::Event::PaymentFailed
    //
    // Event sources:
    // - `pay_{invoice,offer}` API
    #[instrument(skip_all, name = "(send-failed)", fields(?failure, %id), err)]
    pub async fn send_failed(
        &self,
        id: PaymentId,
        failure: LxOutboundPaymentFailure,
    ) -> anyhow::Result<()> {
        warn!("handling failed send");
        let mut locked_data = self.data.lock().await;
        self.finalize_failed(&mut locked_data, id, failure).await
    }

    /// Persists a pending outbound payment as failed and stops retrying it.
    async fn finalize_failed(
        &self,
        locked_data: &mut PaymentsData,
        id: PaymentId,
        failure: LxOutboundPaymentFailure,
    ) -> anyhow::Result<()> {
        locked_data.remove_in_flight(&id);

        // Check
        let checked = locked_data
            .check_payment_failed(id, failure)
            .context("Error validating PaymentFailed")?;
        let updated_budget =
            budget_helpers::finalize(&locked_data.budgets, &checked)?;

        // Persist and commit
        self.persist_and_commit(locked_data, checked, updated_budget)
            .await?;

        // TODO(phlip9): test event is not the right approach for observing
        // a payment's status.
        self.test_event_tx.send(TestEvent::PaymentFailed);

        Ok(())
    }

    /// Records a path failure for an in-flight payment.
    ///
    /// Called in response to [`PaymentPathFailed`] events. Adds the failed
    /// part to those to avoid on retry. Silently ignores if the payment is not
    /// in-flight.
    ///
    /// [`PaymentPathFailed`]: lightning::events::Event::PaymentPathFailed
    pub async fn record_path_failure(
        &self,
        id: &PaymentId,
        failed: FailedPathPart<'_>,
    ) {
        let mut locked_data = self.data.lock().await;
        locked_data.record_path_failure(id, failed);
    }

    /// Times out any pending inbound or outbound payments that have expired.
    /// This function should be called regularly.
    //
    // Event sources:
    // - `PaymentsManager::spawn_payment_expiry_checker` task
    #[instrument(skip_all, name = "(check-payment-expiries)")]
    pub async fn check_payment_expiries(&self) -> anyhow::Result<()> {
        debug!("Checking payment expiries");

        // NOTE: avoid touching the ChannelManager while holding the lock
        let ops_to_abandon = {
            // Check
            let mut locked_data = self.data.lock().await;

            // Call TimestampMs::now() just once then pass it in everywhere.
            let now = TimestampMs::now();

            let (all_checked, ops_to_abandon) = locked_data
                .check_payment_expiries(now)
                .context("Error checking payment expiries")?;

            // Persist and commit
            let budgets = HashMap::new();
            self.persist_and_commit_batch(
                &mut locked_data,
                all_checked,
                budgets,
            )
            .await?;

            ops_to_abandon
        };

        // Abandon all expired outbound payments.
        // We'll also abandon any abandoning payments to handle the case where
        // we crash after persisting above, but before the channel manager
        // persists.
        for payment_id in ops_to_abandon {
            self.channel_manager.abandon_payment(payment_id);
        }

        debug!("Successfully checked payment expiries");
        Ok(())
    }

    /// Register the successful broadcast of an onchain send tx.
    #[instrument(skip_all, name = "(onchain-send-broadcasted)")]
    pub async fn onchain_send_broadcasted(
        &self,
        id: &PaymentId,
        txid: &Txid,
    ) -> anyhow::Result<()> {
        debug!(%id, "Registering that an onchain send has been broadcasted");
        let mut locked_data = self.data.lock().await;

        let pwm = self
            .get_cow_payment(&mut locked_data, id)
            .await
            .context("Could not get payment")?
            .context("Payment does not exist")?;

        // TODO(phlip9): races with sync after broadcast
        ensure!(
            !pwm.payment.status().is_finalized(),
            "Onchain send was already finalized",
        );
        // From here, we know the payment is pending.

        // Check
        let checked = match &pwm.payment {
            PaymentV2::OnchainSend(os) => os
                .broadcasted(txid)
                .map(|os_checked| {
                    let oswm = PaymentWithMetadata {
                        payment: os_checked,
                        metadata: pwm.metadata.clone(),
                    };
                    CheckedPayment(oswm.into_enum())
                })
                .context("Invalid state transition")?,
            _ => bail!("Payment was not an onchain send"),
        };

        // Persist and commit
        let budget = None;
        self.persist_and_commit(&mut locked_data, checked, budget)
            .await?;

        debug!("Successfully registered successful broadcast");
        Ok(())
    }

    /// After a BDK sync, or periodically, sync onchain state with the payment
    /// manager.
    ///
    /// These used to be driven by two separate tasks, but then we would have
    /// onchain confs potentially delayed, even though we just BDK sync'd a new
    /// block.
    async fn check_onchain(
        &self,
        esplora: &LexeEsplora,
        wallet: &OnchainWallet,
        tx_broadcaster: &TxBroadcaster,
        check_new: bool,
    ) -> anyhow::Result<()> {
        // if we completed a BDK sync, check wallet for any new onchain recvs
        if check_new {
            let synced_txids = &[];
            self.check_onchain_recvs(wallet, synced_txids)
                .await
                .context("recvs")?;
        }

        // query the conf status of our known, pending onchain payments, both
        // send and recv.
        self.check_onchain_confs(esplora).await.context("confs")?;

        // (re)broadcast any sends still stuck in the `Created` state, after
        // verifying that they're neither confirmed nor in the mempool
        self.rebroadcast_created_sends(tx_broadcaster)
            .await
            .context("rebroadcast")?;

        Ok(())
    }

    /// (Re)broadcasts any onchain sends still stuck in the [`Created`] state.
    ///
    /// A `Created` send is one that [`pay_onchain`] persisted but never
    /// advanced to [`Broadcasted`] -- typically because we crashed in the
    /// window between the two. The signed tx lives on the payment, so we simply
    /// rebroadcast it (harmless if it was already broadcasted) and advance it.
    ///
    /// If a send can't be broadcast within [`CREATED_SEND_REBROADCAST_TIMEOUT`]
    /// of its `created_at`, we give up and [`cancel`] it. Sends already visible
    /// on-chain are promoted by [`check_onchain_confs`] (which runs first), so
    /// any still-`Created` send here is not on-chain and safe to cancel.
    ///
    /// [`Created`]: OnchainSendStatus::Created
    /// [`Broadcasted`]: OnchainSendStatus::Broadcasted
    /// [`pay_onchain`]: crate::command::pay_onchain
    /// [`cancel`]: crate::payments::onchain::OnchainSendV2::cancel
    /// [`check_onchain_confs`]: Self::check_onchain_confs
    #[instrument(skip_all, name = "(rebroadcast-created-sends)")]
    async fn rebroadcast_created_sends(
        &self,
        tx_broadcaster: &TxBroadcaster,
    ) -> anyhow::Result<()> {
        // Collect all `Created` sends. We drop the lock before broadcasting so
        // off-chain payments can make progress.
        let onchain_sends_in_created_state = {
            let locked_data = self.data.lock().await;
            locked_data
                .pending
                .values()
                .filter_map(|pwm| match &pwm.payment {
                    PaymentV2::OnchainSend(os)
                        if os.status == OnchainSendStatus::Created =>
                    // This clone is cheap; the tx is behind an `Arc`.
                        Some(os.clone()),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };

        let now = TimestampMs::now();
        for os in onchain_sends_in_created_state {
            let id = os.id();
            match tx_broadcaster
                .broadcast_transaction(os.tx.as_ref().clone())
                .await
            {
                // Broadcast succeeded; advance the send to `Broadcasted`.
                Ok(()) => self
                    .onchain_send_broadcasted(&id, &os.txid)
                    .await
                    .with_context(|| format!("Couldn't register {id}"))?,
                // Broadcast failed. Keep retrying until the send times out,
                // then give up.
                Err(broadcast_err) => {
                    let stuck_for = os
                        .created_at
                        .map(|at| now.saturating_duration_since(at))
                        .unwrap_or_default();
                    if stuck_for <= CREATED_SEND_REBROADCAST_TIMEOUT {
                        warn!(%id, "Failed to rebroadcast, will retry later: {broadcast_err:#}");
                    } else {
                        warn!(%id, "Giving up on stuck onchain send: {broadcast_err:#}");
                        self.cancel_onchain_send(&id, now)
                            .await
                            .with_context(|| format!("Couldn't cancel {id}"))?;
                    }
                }
            }
        }

        Ok(())
    }

    /// Gives up on an onchain send stuck in `Created`, marking it failed.
    #[instrument(skip_all, name = "(cancel-onchain-send)")]
    async fn cancel_onchain_send(
        &self,
        id: &PaymentId,
        now: TimestampMs,
    ) -> anyhow::Result<()> {
        debug!(%id, "Canceling stuck onchain send");
        let mut locked_data = self.data.lock().await;

        let pwm = self
            .get_cow_payment(&mut locked_data, id)
            .await
            .context("Could not get payment")?
            .context("Payment does not exist")?;

        // Check
        let checked = match &pwm.payment {
            PaymentV2::OnchainSend(os) => os
                .cancel(now)
                .map(|os_canceled| {
                    let oswm = PaymentWithMetadata {
                        payment: os_canceled,
                        metadata: pwm.metadata.clone(),
                    };
                    CheckedPayment(oswm.into_enum())
                })
                .context("Invalid state transition")?,
            _ => bail!("Payment was not an onchain send"),
        };
        let updated_budget =
            budget_helpers::finalize(&locked_data.budgets, &checked)?;

        // Persist and commit
        self.persist_and_commit(&mut locked_data, checked, updated_budget)
            .await?;

        debug!("Successfully canceled onchain send");
        Ok(())
    }

    /// Checks the confirmation status of our onchain payments.
    /// This function should be called regularly.
    #[instrument(skip_all, name = "(check-onchain-confs)")]
    async fn check_onchain_confs(
        &self,
        // TODO(max): Since these checks aren't security critical, and since
        // there may be lots of API calls, this esplora client should point to
        // Lexe's 'internal' instance.
        esplora: &LexeEsplora,
    ) -> anyhow::Result<()> {
        debug!("Checking onchain confs");

        // We drop the lock here so that off-chain payments can make progress
        // while we make multiple Esplora API calls. It's okay if a new onchain
        // tx is added before the lock is reacquired because the onchain confs
        // checker will update the new tx the next time its timer ticks.
        let payment_ids_pending_queries = {
            let locked_data = self.data.lock().await;

            // Construct a `(PaymentId, TxConfQuery)` for every pending
            // onchain payment.
            locked_data
                .pending
                .values()
                .map(|pwm: &PaymentWithMetadata| -> anyhow::Result<_> {
                    match &pwm.payment {
                        PaymentV2::OnchainSend(os) => {
                            let tx_query = os
                                .to_tx_conf_query()
                                .context("OnchainSend::to_tx_conf_query")?;
                            Ok(Some((os.id(), tx_query)))
                        }
                        PaymentV2::OnchainReceive(or) => {
                            let tx_query = or
                                .to_tx_conf_query()
                                .context("OnchainReceive::to_tx_conf_query")?;
                            Ok(Some((or.id(), tx_query)))
                        }
                        _ => Ok(None),
                    }
                })
                .collect::<anyhow::Result<Vec<Option<_>>>>()?
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
        };

        // Determine the conf statuses of all our pending payments.
        let pending_queries =
            payment_ids_pending_queries.iter().map(|(_, q)| q);
        let tx_conf_statuses = esplora
            .get_tx_conf_statuses(pending_queries)
            .await
            .context("Error while computing conf statuses")?;

        // Check
        let ids = payment_ids_pending_queries.iter().map(|(id, _)| id);
        let mut locked_data = self.data.lock().await;
        let all_checked = locked_data
            .check_onchain_confs(ids, tx_conf_statuses)
            .context("Invalid tx conf state transition")?;
        let updated_budgets =
            budget_helpers::finalize_batch(&locked_data.budgets, &all_checked)?;

        // Persist and commit
        self.persist_and_commit_batch(
            &mut locked_data,
            all_checked,
            updated_budgets,
        )
        .await?;

        debug!("Successfully checked onchain confs");
        Ok(())
    }

    /// Queries the [`bdk_wallet::Wallet`] to see if there are any onchain
    /// receives that the [`PaymentsManager`] doesn't yet know about. If so,
    /// the [`OnchainReceiveV2`] is constructed and registered with the
    /// [`PaymentsManager`].
    ///
    /// Only unspent receives are found this way, so a caller that just synced
    /// specific txs passes their `synced_txids` to have them registered even
    /// if already spent.
    ///
    /// This function should be called regularly.
    #[instrument(skip_all, name = "(check-onchain-recvs)")]
    pub async fn check_onchain_recvs(
        &self,
        wallet: &OnchainWallet,
        synced_txids: &[bitcoin::Txid],
    ) -> anyhow::Result<()> {
        debug!("Checking for onchain recvs");
        let mut locked_data = self.data.lock().await;

        // The txids of receive UTXOs owned by us (from BDK's perspective),
        // plus the ones the caller just synced, which may already be spent.
        let mut recv_txids = wallet.get_recv_txids();
        recv_txids.extend(synced_txids);

        // Filter out txids we've already seen (already registered).
        let unseen_txids = {
            let mut unseen = Vec::new();
            for txid in &recv_txids {
                let id = PaymentId::OnchainRecv(Txid(*txid));
                let is_unseen_txid = self
                    .get_cow_payment(&mut locked_data, &id)
                    .await
                    .with_context(|| *txid)
                    .context("Could not check whether txid already exists")?
                    .is_none();
                if is_unseen_txid {
                    unseen.push(*txid);
                }
            }
            unseen
        };

        // Construct new `OnchainReceive`s for each unseen txid.
        let onchain_recvs = unseen_txids
            .into_iter()
            .map(|txid| {
                let recv_info = wallet
                    .get_recv_info(txid)
                    .context("Could not get recv info")?;
                let amount = Amount::try_from(recv_info.received)
                    .context("Overflowed")?;
                OnchainReceiveV2::new(
                    recv_info.tx,
                    recv_info.kind,
                    amount,
                    recv_info.address,
                )
                .context("Failed to create payment")
            })
            .collect::<anyhow::Result<Vec<_>>>()?;

        // Register all of the new onchain receives.
        for orwm in onchain_recvs {
            self.new_payment_inner(&mut locked_data, orwm.into_enum(), None)
                .await
                .context("Failed to register new onchain recv")?;
        }
        debug!("Successfully checked for and registered new onchain recvs");

        // The PaymentsData lock is finally dropped here.
        Ok(())
    }

    /// Checks whether any failed onchain payments whose txs are still
    /// spendable (`Dropped` or `Canceled`) have since been replaced or
    /// confirmed.
    #[instrument(skip_all, name = "(check-spendable-failed-onchain-payments)")]
    async fn check_spendable_failed_onchain_payments(
        &self,
        esplora: &LexeEsplora,
    ) -> anyhow::Result<()> {
        debug!("Checking spendable failed onchain payments");

        // Construct a `(PaymentId, TxConfQuery)` for every spendable failed
        // onchain payment.
        let (ids, queries) = self
            .persister
            .get_failed_onchain_payments()
            .await
            .context("Couldn't fetch failed onchain payments")?
            .into_iter()
            .filter_map(|payment| match payment {
                PaymentV2::OnchainSend(os)
                    if os.status.is_failed_but_spendable() =>
                    Some(
                        os.to_tx_conf_query()
                            .context("OnchainSend::to_tx_conf_query")
                            .map(|query| (os.id(), query)),
                    ),
                PaymentV2::OnchainReceive(or)
                    if or.status.is_failed_but_spendable() =>
                    Some(
                        or.to_tx_conf_query()
                            .context("OnchainReceive::to_tx_conf_query")
                            .map(|query| (or.id(), query)),
                    ),
                _ => None,
            })
            .collect::<anyhow::Result<(Vec<_>, Vec<_>)>>()?;
        if ids.is_empty() {
            return Ok(());
        }

        // Determine the conf statuses of all spendable failed payments.
        let tx_conf_statuses = esplora
            .get_tx_conf_statuses(queries.iter())
            .await
            .context("Error while computing conf statuses")?;

        // Check.
        //
        // The conf statuses were fetched without the `PaymentsData` lock, so a
        // payment's status may have changed since. However, no payment returns
        // to `Dropped`/`Canceled` after leaving them, so if a payment is still
        // in one of these statuses, its status predates the fetch.
        // `check_failed_onchain_conf` bails on every other status, so it only
        // applies a conf status that is newer than the payment's status.
        let mut locked_data = self.data.lock().await;
        let mut all_checked = Vec::new();
        for (id, conf_status) in iter::zip(ids, tx_conf_statuses) {
            // TODO(nicole): Batch fetch once we have a payman `get_payments`
            //               which doesn't also fetch every `PaymentMetadata`.
            let pwm = self
                .get_cow_payment(&mut locked_data, &id)
                .await
                .context("Could not get payment")?
                .context("Payment does not exist")?;
            let (maybe_checked, maybe_update) = match &pwm.payment {
                PaymentV2::OnchainSend(os) => os
                    .check_failed_onchain_conf(conf_status)
                    .map(|(maybe_os, update)| {
                        (maybe_os.map(PaymentV2::from), update)
                    }),
                PaymentV2::OnchainReceive(or) => or
                    .check_failed_onchain_conf(conf_status)
                    .map(|(maybe_or, update)| {
                        (maybe_or.map(PaymentV2::from), update)
                    }),
                _ => bail!("Payment was not an onchain payment"),
            }
            .context("Invalid tx conf state transition")?;
            let Some(checked) = maybe_checked else {
                continue;
            };

            // TODO(nicole): only fetch and update PaymentMetadata when needed
            //               once payments and metadata are split
            let mut metadata = pwm.metadata.clone();
            if let Some(update) = maybe_update {
                metadata = metadata.apply_update(update);
            }
            let checked_pwm = PaymentWithMetadata {
                payment: checked,
                metadata,
            };
            all_checked.push(CheckedPayment(checked_pwm));
        }
        let updated_budgets =
            budget_helpers::finalize_batch(&locked_data.budgets, &all_checked)?;

        // Persist and commit
        self.persist_and_commit_batch(
            &mut locked_data,
            all_checked,
            updated_budgets,
        )
        .await?;

        debug!("Successfully checked spendable failed onchain payments");
        Ok(())
    }

    // --- Helpers --- //

    /// Persist a payment atomically with its client's updated budget, if any,
    /// then commit both to memory. Publishes a [`PaymentFinalized`] event if
    /// this finalized the payment.
    ///
    /// This and [`Self::persist_and_commit_batch`] are the only ways to update
    /// payment state; see [`PaymentsData`].
    async fn persist_and_commit(
        &self,
        locked_data: &mut PaymentsData,
        checked: CheckedPayment,
        budget: Option<(ClientPk, Budget)>,
    ) -> anyhow::Result<()> {
        let (persisted, maybe_persisted_budget) = self
            .persister
            .upsert_payment(checked, budget)
            .await
            .context("Could not persist payment")?;
        let maybe_finalized = locked_data.commit(persisted);
        if let Some(persisted_budget) = maybe_persisted_budget {
            locked_data.budgets.commit(persisted_budget);
        }
        if let Some(finalized) = maybe_finalized {
            self.publish_finalized(finalized);
        }
        Ok(())
    }

    /// [`Self::persist_and_commit`] for a batch of payments and their clients'
    /// updated budgets.
    async fn persist_and_commit_batch(
        &self,
        locked_data: &mut PaymentsData,
        all_checked: Vec<CheckedPayment>,
        budgets: HashMap<ClientPk, Budget>,
    ) -> anyhow::Result<()> {
        let (all_persisted, persisted_budgets) = self
            .persister
            .upsert_payment_batch(all_checked, budgets)
            .await
            .context("Couldn't persist payment batch")?;
        let all_finalized = all_persisted
            .into_iter()
            .filter_map(|persisted| locked_data.commit(persisted))
            .collect::<Vec<_>>();
        for persisted_budget in persisted_budgets {
            locked_data.budgets.commit(persisted_budget);
        }
        for finalized in all_finalized {
            self.publish_finalized(finalized);
        }
        Ok(())
    }

    /// Publish a [`PaymentFinalized`] event once its payment is committed.
    ///
    /// Callers hold the [`PaymentsData`] lock. That's fine, since `send` never
    /// blocks or awaits; a receiver that then reads payment state just waits
    /// for the lock like any other caller.
    fn publish_finalized(&self, finalized: PaymentFinalized) {
        debug!(id = %finalized.id, status = %finalized.status, "Finalized");
        self.finalized_bus.send(finalized);
    }
}

impl<CM, PS, FRA> GetClientBudgetPolicy for PaymentsManager<CM, PS, FRA>
where
    CM: LexeChannelManager<PS>,
    PS: LexePaymentsPersister,
    FRA: LexeFiatRatesApi,
{
    async fn budget_policy(
        &self,
        client_pk: &ClientPk,
    ) -> anyhow::Result<Option<BudgetPolicy>> {
        let locked_data = self.data.lock().await;
        let budget = locked_data
            .budgets
            .get(client_pk)
            .with_context(|| format!("No budget for client {client_pk}"))?;
        Ok(budget.policy())
    }
}

impl PaymentsData {
    /// Commits a [`PersistedPayment`] to the local state. Returns a
    /// [`PaymentFinalized`] event if the payment was pending and is now
    /// finalized.
    fn commit(
        &mut self,
        persisted: PersistedPayment,
    ) -> Option<PaymentFinalized> {
        let pwm = persisted.pwm;
        let id = pwm.payment.id();
        let status = pwm.payment.status();

        pwm.payment.debug_assert_invariants();
        self.debug_assert_invariants();

        let finalized = match status {
            PaymentStatus::Pending => {
                self.pending.insert(id, pwm);
                None
            }
            PaymentStatus::Completed | PaymentStatus::Failed => {
                let was_pending = self.pending.remove(&id).is_some();
                // Callers often read a payment just after it finalizes
                self.finalized_payments_cache.insert(id, pwm);
                was_pending.then_some(PaymentFinalized { id, status })
            }
        };

        self.debug_assert_invariants();
        finalized
    }

    /// Assert invariants about the internal state of the [`PaymentsData`] when
    /// `cfg!(debug_assertions)` is enabled. This is a no-op in production.
    fn debug_assert_invariants(&self) {
        if cfg!(not(debug_assertions)) {
            return;
        }

        for (id, pwm) in &self.pending {
            assert_eq!(pwm.payment.id(), *id);
            assert_eq!(pwm.payment.status(), PaymentStatus::Pending);
            pwm.payment.debug_assert_invariants();
        }

        for (id, pwm) in self.finalized_payments_cache.iter() {
            assert_eq!(pwm.payment.id(), *id);
            assert!(pwm.payment.status().is_finalized());
            assert!(!self.pending.contains_key(id));
            pwm.payment.debug_assert_invariants();
        }
    }

    // --- In-flight retry state management ---

    /// Store retry state when a payment starts.
    fn start_in_flight(&mut self, id: PaymentId, state: InFlightRetryState) {
        self.in_flight.insert(id, state);
    }

    /// Get a reference to the in-flight retry state for a payment.
    fn get_in_flight(&self, id: &PaymentId) -> Option<&InFlightRetryState> {
        self.in_flight.get(id)
    }

    /// Get a mutable reference to the in-flight retry state for a payment.
    fn get_in_flight_mut(
        &mut self,
        id: &PaymentId,
    ) -> Option<&mut InFlightRetryState> {
        self.in_flight.get_mut(id)
    }

    /// Remove and return the in-flight retry state for a payment.
    fn remove_in_flight(
        &mut self,
        id: &PaymentId,
    ) -> Option<InFlightRetryState> {
        self.in_flight.remove(id)
    }

    /// Record a path failure for an in-flight payment.
    ///
    /// Adds the failed part to those to avoid on retry.
    /// Silently ignores if the payment is not in-flight.
    fn record_path_failure(
        &mut self,
        id: &PaymentId,
        failed: FailedPathPart<'_>,
    ) {
        let Some(state) = self.get_in_flight_mut(id) else {
            return;
        };
        match failed {
            FailedPathPart::Channel(scid) => {
                state.failed_channel_scids.insert(scid);
            }
            FailedPathPart::BlindedPath(tail) => {
                let idxs = state.invoice.route_target().blinded_path_idxs(tail);
                state.failed_blinded_path_idxs.extend(idxs);
            }
        }
    }

    /// Determines whether a failed payment should be retried.
    fn maybe_acquire_retry(
        &self,
        id: &PaymentId,
        failure: &LxOutboundPaymentFailure,
    ) -> Option<RetryInfo> {
        if failure.is_permanent() {
            return None;
        }

        let state = self.get_in_flight(id)?;
        if state.attempts_count >= state.max_attempts {
            return None;
        }

        // An in-flight payment is always pending and persisted.
        let Some(pwm) = self.pending.get(id) else {
            debug_panic_release_log!("In-flight payment {id} is not pending");
            return None;
        };
        let created_at = pwm
            .payment
            .created_at()
            .expect("All persisted payments must have a created_at set");

        let failed_channel_scids =
            state.failed_channel_scids.iter().copied().collect();
        let failed_blinded_path_idxs =
            state.failed_blinded_path_idxs.iter().copied().collect();
        Some(RetryInfo {
            index: PaymentCreatedIndex {
                created_at,
                id: *id,
            },
            invoice: state.invoice.clone(),
            amount: state.amount,
            first_hop_fee_policy: state.first_hop_fee_policy,
            fee_limit: state.fee_limit,
            failed_channel_scids,
            failed_blinded_path_idxs,
            client_pk: pwm.metadata.client(),
        })
    }

    /// Increments the attempt count for an in-flight payment, and records the
    /// first-hop fee that the attempt's route pays.
    fn increment_attempt(&mut self, id: &PaymentId, first_hop_fee: Amount) {
        if let Some(state) = self.get_in_flight_mut(id) {
            state.attempts_count = state.attempts_count.saturating_add(1);
            state.latest_first_hop_fee = first_hop_fee;
        }
    }

    /// Precondition: Payment must not be finalized (Completed | Failed).
    ///               It's OK for the payment to not exist (new payment).
    //
    // Event sources:
    // - `EventHandler` -> `Event::PaymentClaimable` (replayable)
    fn check_payment_claimable(
        &self,
        claim_ctx: LnClaimCtx,
        amount: Amount,
        skimmed_fee: Option<Amount>,
        kind: PaymentKind,
        now: TimestampMs,
    ) -> Result<CheckedPayment, ClaimableError> {
        let id = claim_ctx.id();

        let maybe_pending_payment = self.pending.get(&id);

        match maybe_pending_payment {
            // Pending payment exists; update it
            Some(pending_pwm) => pending_pwm.check_payment_claimable(
                claim_ctx,
                amount,
                skimmed_fee,
                now,
            ),
            None => match claim_ctx {
                LnClaimCtx::Bolt11Invoice { .. } =>
                    Err(ClaimableError::Replay(anyhow!(
                        "Tried to claim non-existent inbound invoice payment"
                    ))),
                LnClaimCtx::Bolt12Offer(ctx) => {
                    let iorpwm = InboundOfferReusablePaymentV2::new(
                        ctx,
                        kind,
                        amount,
                        skimmed_fee,
                    )
                    .map_err(ClaimableError::Replay)?;
                    Ok(CheckedPayment(iorpwm.into_enum()))
                }
                LnClaimCtx::Spontaneous {
                    hash,
                    preimage,
                    claim_id: _,
                } => {
                    // We just got a new spontaneous payment!
                    // Create the new payment.
                    let kind = PaymentKind::Spontaneous;
                    let ispwm = InboundSpontaneousPaymentV2::new(
                        hash,
                        preimage,
                        kind,
                        amount,
                        skimmed_fee,
                    )
                    .map_err(ClaimableError::Replay)?;
                    Ok(CheckedPayment(ispwm.into_enum()))
                }
            },
        }
    }

    /// Precondition: Payment must not be finalized (Completed | Failed).
    //
    // Event sources:
    // - `EventHandler` -> `Event::PaymentClaimed` (replayable)
    fn check_payment_claimed(
        &self,
        claim_ctx: LnClaimCtx,
        amount: Amount,
    ) -> anyhow::Result<CheckedPayment> {
        let id = claim_ctx.id();

        let pending_pwm = self
            .pending
            .get(&id)
            .context("Pending payment does not exist")?;

        let checked = match (&pending_pwm.payment, claim_ctx) {
            (
                PaymentV2::InboundInvoice(iip),
                LnClaimCtx::Bolt11Invoice {
                    preimage,
                    hash,
                    secret,
                    claim_id: _,
                },
            ) => {
                let checked_iip = iip
                    .check_payment_claimed(hash, secret, preimage, amount)
                    .context("Error finalizing inbound invoice payment")?;
                let iipwm = PaymentWithMetadata {
                    payment: checked_iip,
                    metadata: pending_pwm.metadata.clone(),
                };
                CheckedPayment(iipwm.into_enum())
            }
            (
                PaymentV2::InboundOfferReusable(iorp),
                LnClaimCtx::Bolt12Offer(ctx),
            ) => {
                let checked_iorp =
                    iorp.check_payment_claimed(ctx, amount).context(
                        "Error finalizing reusable inbound offer payment",
                    )?;
                let iorpwm = PaymentWithMetadata {
                    payment: checked_iorp,
                    metadata: pending_pwm.metadata.clone(),
                };
                CheckedPayment(iorpwm.into_enum())
            }
            (
                PaymentV2::InboundSpontaneous(isp),
                LnClaimCtx::Spontaneous {
                    preimage,
                    hash,
                    claim_id: _,
                },
            ) => {
                let checked_isp = isp
                    .check_payment_claimed(hash, preimage, amount)
                    .context("Error finalizing inbound spontaneous payment")?;
                let ispwm = PaymentWithMetadata {
                    payment: checked_isp,
                    metadata: pending_pwm.metadata.clone(),
                };
                CheckedPayment(ispwm.into_enum())
            }
            // TODO(phlip9): impl BOLT 12 refunds
            _ => bail!(
                "Not an inbound LN payment, or claim context didn't match"
            ),
        };

        Ok(checked)
    }

    /// Precondition: Payment must not be finalized (Completed | Failed).
    //
    // Event sources:
    // - `EventHandler` -> `Event::PaymentSent` (replayable)
    fn check_payment_sent(
        &self,
        id: PaymentId,
        hash: PaymentHash,
        preimage: PaymentPreimage,
        maybe_amount: Option<Amount>,
        fees_paid: Amount,
        latest_first_hop_fee: Option<Amount>,
        maybe_bolt12_invoice: Option<Arc<Bolt12Invoice>>,
    ) -> anyhow::Result<CheckedPayment> {
        let pending_pwm = self
            .pending
            .get(&id)
            .context("Pending payment does not exist")?;

        // Record the `bolt12_invoice`, if the event gave us one.
        let update = PaymentMetadataUpdate {
            bolt12_invoice: maybe_bolt12_invoice.map(Some),
            ..Default::default()
        };
        let metadata = pending_pwm.metadata.clone().apply_update(update);

        let checked = match &pending_pwm.payment {
            PaymentV2::OutboundInvoice(oip) => {
                let checked_oip = oip
                    .check_payment_sent(
                        hash,
                        preimage,
                        maybe_amount,
                        fees_paid,
                        latest_first_hop_fee,
                    )
                    .context("Error checking outbound invoice payment")?;
                let oipwm = PaymentWithMetadata {
                    payment: checked_oip,
                    metadata,
                };
                CheckedPayment(oipwm.into_enum())
            }
            PaymentV2::OutboundOffer(oop) => {
                let checked_oop = oop
                    .check_payment_sent(
                        hash,
                        preimage,
                        maybe_amount,
                        fees_paid,
                        latest_first_hop_fee,
                    )
                    .context("Error checking outbound offer payment")?;
                let oopwm = PaymentWithMetadata {
                    payment: checked_oop,
                    metadata,
                };
                CheckedPayment(oopwm.into_enum())
            }
            PaymentV2::OutboundSpontaneous(_) => todo!(),
            _ => bail!("Not an outbound Lightning payment"),
        };

        Ok(checked)
    }

    /// Precondition: Payment must not be finalized (Completed | Failed).
    //
    // Event sources:
    // - `EventHandler` -> `Event::PaymentFailed` (replayable)
    // - `pay_invoice` API
    fn check_payment_failed(
        &self,
        id: PaymentId,
        failure: LxOutboundPaymentFailure,
    ) -> anyhow::Result<CheckedPayment> {
        let pending_pwm = self
            .pending
            .get(&id)
            .context("Pending payment does not exist")?;

        let checked = match &pending_pwm.payment {
            PaymentV2::OutboundInvoice(oip) => {
                let checked_oip = oip
                    .check_payment_failed(id, failure)
                    .context("Error checking outbound invoice payment")?;
                let oipwm = PaymentWithMetadata {
                    payment: checked_oip,
                    metadata: pending_pwm.metadata.clone(),
                };
                CheckedPayment(oipwm.into_enum())
            }
            PaymentV2::OutboundOffer(oop) => {
                let checked_oop = oop
                    .check_payment_failed(failure)
                    .context("Error checking outbound offer payment")?;
                let oopwm = PaymentWithMetadata {
                    payment: checked_oop,
                    metadata: pending_pwm.metadata.clone(),
                };
                CheckedPayment(oopwm.into_enum())
            }
            PaymentV2::OutboundSpontaneous(_) => todo!(),
            _ => bail!("Not an outbound Lightning payment"),
        };

        Ok(checked)
    }

    /// Returns all _newly_ expired payments and the hashes of all outbound
    /// payments which should be passed to [`abandon_payment`].
    ///
    /// [`abandon_payment`]: lightning::ln::channelmanager::ChannelManager::abandon_payment
    //
    // Event sources:
    // - `PaymentsManager::spawn_payment_expiry_checker` task
    fn check_payment_expiries(
        &self,
        now: TimestampMs,
    ) -> anyhow::Result<(
        Vec<CheckedPayment>,
        Vec<lightning::ln::channelmanager::PaymentId>,
    )> {
        let mut ops_to_abandon = Vec::new();
        let all_expired = self
            .pending
            .values()
            .filter_map(|pwm| match &pwm.payment {
                // Precondition: payment is not finalized (Completed | Failed).
                PaymentV2::InboundInvoice(iip) =>
                    iip.check_invoice_expiry(now).map(|checked_iip| {
                        let iipwm = PaymentWithMetadata {
                            payment: checked_iip,
                            metadata: pwm.metadata.clone(),
                        };
                        CheckedPayment(iipwm.into_enum())
                    }),
                PaymentV2::OutboundInvoice(oip) => {
                    match oip.check_invoice_expiry(now) {
                        Ok(checked_oip) => {
                            ops_to_abandon.push(checked_oip.ldk_id());
                            let oipwm = PaymentWithMetadata {
                                payment: checked_oip,
                                metadata: pwm.metadata.clone(),
                            };
                            Some(CheckedPayment(oipwm.into_enum()))
                        }
                        Err(ExpireError::Ignore) => None,
                        Err(ExpireError::IgnoreAndAbandon) => {
                            ops_to_abandon.push(oip.ldk_id());
                            None
                        }
                    }
                }
                PaymentV2::OutboundOffer(oop) => {
                    match oop.check_offer_expiry(now) {
                        Ok(checked_oop) => {
                            ops_to_abandon.push(checked_oop.ldk_id());
                            let oopwm = PaymentWithMetadata {
                                payment: checked_oop,
                                metadata: pwm.metadata.clone(),
                            };
                            Some(CheckedPayment(oopwm.into_enum()))
                        }
                        Err(ExpireError::Ignore) => None,
                        Err(ExpireError::IgnoreAndAbandon) => {
                            ops_to_abandon.push(oop.ldk_id());
                            None
                        }
                    }
                }
                _ => None,
            })
            .collect::<Vec<_>>();

        Ok((all_expired, ops_to_abandon))
    }

    // Event sources:
    // - `PaymentsManager::spawn_onchain_confs_checker` task
    fn check_onchain_confs<'id>(
        &self,
        ids: impl Iterator<Item = &'id PaymentId>,
        conf_statuses: Vec<TxConfStatus>,
    ) -> anyhow::Result<Vec<CheckedPayment>> {
        ids.zip(conf_statuses)
            // Fetch the pending onchain payment by its id and call
            // `check_onchain_conf()` on it to validate the state transition.
            .map(|(id, conf_status)| {
                let pwm = self
                    .pending
                    .get(id)
                    .context("Received conf status but payment was missing")?;
                let maybe_checked = match &pwm.payment {
                    PaymentV2::OnchainSend(os) => os
                        .check_onchain_conf(conf_status)
                        .map(|(maybe_os, maybe_update)| {
                            maybe_os.map(|checked_os| {
                                let mut metadata = pwm.metadata.clone();
                                if let Some(update) = maybe_update {
                                    metadata = metadata.apply_update(update);
                                }
                                let oswm = PaymentWithMetadata {
                                    payment: checked_os,
                                    metadata,
                                };
                                CheckedPayment(oswm.into_enum())
                            })
                        })
                        .context("Error checking onchain send conf")?,
                    PaymentV2::OnchainReceive(or) => or
                        .check_onchain_conf(conf_status)
                        .map(|(maybe_or, maybe_update)| {
                            maybe_or.map(|checked_or| {
                                let mut metadata = pwm.metadata.clone();
                                if let Some(update) = maybe_update {
                                    metadata = metadata.apply_update(update);
                                }
                                let orwm = PaymentWithMetadata {
                                    payment: checked_or,
                                    metadata,
                                };
                                CheckedPayment(orwm.into_enum())
                            })
                        })
                        .context("Error checking onchain receive conf")?,
                    _ => bail!("Wasn't an onchain payment"),
                };
                Ok(maybe_checked)
            })
            // Filter `anyhow::Result<Option<T>>` to `anyhow::Result<T>`
            .filter_map(|maybe_checked| match maybe_checked {
                Ok(Some(checked)) => Some(Ok(checked)),
                Ok(None) => None,
                Err(e) => Some(Err(e)),
            })
            .collect::<anyhow::Result<Vec<CheckedPayment>>>()
            .context("Error while checking onchain confs in PaymentsData")
    }
}

mod budget_helpers {
    use super::*;

    /// [`finalize_batch`] for a single payment.
    pub(super) fn finalize(
        budgets: &ClientBudgets,
        checked: &CheckedPayment,
    ) -> anyhow::Result<Option<(ClientPk, Budget)>> {
        let updated_budgets =
            finalize_batch(budgets, slice::from_ref(checked))?;
        Ok(updated_budgets.into_iter().next())
    }

    /// Record finalized payments' outcomes in their clients' budgets, returning
    /// only the budgets which changed.
    pub(super) fn finalize_batch(
        budgets: &ClientBudgets,
        checked: &[CheckedPayment],
    ) -> anyhow::Result<HashMap<ClientPk, Budget>> {
        let mut updated_budgets = HashMap::new();
        for CheckedPayment(pwm) in checked {
            let payment = &pwm.payment;
            let Some(client_pk) = pwm.metadata.client() else {
                continue;
            };
            if payment.direction() != PaymentDirection::Outbound
                || !payment.status().is_finalized()
            {
                continue;
            }
            let id = payment.id();
            // Several payments in the batch may update the same budget.
            let maybe_budget = updated_budgets
                .get(&client_pk)
                .or_else(|| budgets.get(&client_pk));
            let mut budget = match maybe_budget {
                Some(b) => b.clone(),
                None => {
                    // If the client was evicted before the payment finalized,
                    // then `client_pk` might not exist anymore.
                    info!(
                        "Finalized payment {id} made with client {client_pk}, \
                         but found no budget entry."
                    );
                    continue;
                }
            };

            let created_at = payment
                .created_at()
                .expect("All persisted payments must have a created_at set");
            let index = PaymentCreatedIndex { created_at, id };
            let amount = payment.amount().with_context(|| {
                format!("Budgeted payment {id} has no amount")
            })?;
            let total = amount.saturating_add(payment.fee());
            let status = budget_payment_status(payment);
            budget.finalize_payment(index, total, status)?;
            updated_budgets.insert(client_pk, budget);
        }
        Ok(updated_budgets)
    }

    /// The status of `payment` in its client's budget.
    ///
    /// A [`PaymentStatus::Failed`] payment can't always be treated as spending
    /// nothing, since a failed onchain send's signed tx may still confirm. Such
    /// a send is [`BudgetPaymentStatus::SpendableFailed`], which keeps
    /// counting against the limit, rather than
    /// [`BudgetPaymentStatus::Failed`], which doesn't.
    fn budget_payment_status(payment: &PaymentV2) -> BudgetPaymentStatus {
        match payment.status() {
            PaymentStatus::Pending => BudgetPaymentStatus::Pending,
            PaymentStatus::Completed => BudgetPaymentStatus::Completed,
            PaymentStatus::Failed => match payment {
                PaymentV2::OnchainSend(os)
                    if os.status.is_failed_but_spendable() =>
                    BudgetPaymentStatus::SpendableFailed,
                _ => BudgetPaymentStatus::Failed,
            },
        }
    }
}

#[cfg(test)]
mod arbitrary_impl {
    use proptest::{
        arbitrary::{Arbitrary, any},
        strategy::{BoxedStrategy, Strategy},
    };

    use super::*;

    impl Arbitrary for PaymentsData {
        type Parameters = ();
        type Strategy = BoxedStrategy<Self>;

        fn arbitrary_with(_args: Self::Parameters) -> Self::Strategy {
            proptest::collection::vec(any::<PaymentV2>(), 0..10)
                .prop_map(PaymentsData::from_vec)
                .boxed()
        }
    }
}

// TODO(nicole): Integrate budgets and budget invariants into payman tests.
#[cfg(test)]
mod test {
    use lexe_common::{ByteArray, test_utils::arbitrary};
    use lexe_crypto::rng::FastRng;
    use proptest::{
        arbitrary::{any, any_with},
        prop_assert, prop_assert_eq, proptest,
    };

    use super::*;
    use crate::payments::{
        PaymentMetadata,
        inbound::{
            InboundInvoicePaymentV2, InboundOfferReusablePaymentV2,
            OfferClaimCtx,
        },
        outbound::{
            OutboundInvoicePaymentStatus, OutboundInvoicePaymentV2,
            OutboundOfferPaymentV2, arbitrary_impl::OipParamsV2,
        },
    };

    impl PaymentsData {
        pub(super) fn from_vec(mut payments: Vec<PaymentV2>) -> Self {
            // Remove duplicates
            payments.sort_unstable_by_key(PaymentV2::id);
            payments.dedup_by_key(|p| p.id());

            let pending = HashMap::default();
            let cache_capacity = 256;
            let finalized_payments_cache =
                quick_cache::unsync::Cache::new(cache_capacity);

            // Insert all payments
            let mut out = Self {
                pending,
                finalized_payments_cache,
                in_flight: HashMap::new(),
                budgets: ClientBudgets::empty(),
            };
            for payment in payments {
                let id = payment.id();
                // TODO(max): Eventually this will just use PaymentV2
                let pwm = PaymentWithMetadata {
                    payment,
                    metadata: PaymentMetadata::empty(id),
                };
                out.insert_payment(pwm);
            }

            // Check invariants
            out.debug_assert_invariants();

            out
        }

        /// Insert a payment into `PaymentsData` without running through the
        /// full state machine.
        fn insert_payment(&mut self, pwm: PaymentWithMetadata) {
            let id = pwm.payment.id();
            if pwm.payment.status().is_pending() {
                self.pending.insert(id, pwm);
            } else {
                self.finalized_payments_cache.insert(id, pwm);
            }
        }

        /// Forcibly insert a payment into the `PaymentsData`, removing any
        /// existing payment with the same ID.
        fn force_insert_payment(&mut self, payment: PaymentV2) {
            let id = payment.id();
            self.pending.remove(&id);
            self.finalized_payments_cache.remove(&id);
            let pwm = PaymentWithMetadata {
                payment,
                metadata: PaymentMetadata::empty(id),
            };
            self.insert_payment(pwm);
            self.debug_assert_invariants();
        }
    }

    impl CheckedPayment {
        /// Assert that a `CheckedPayment` was persisted without actually
        /// persisting.
        fn persisted(self) -> PersistedPayment {
            PersistedPayment { pwm: self.0 }
        }
    }

    #[test]
    fn prop_inbound_spontaneous_payment_idempotency() {
        let pending_only = true;
        proptest!(|(
            mut data in any::<PaymentsData>(),
            // check_payment_claimable precondition: Must not be finalized
            //   check_payment_claimed precondition: Must not be finalized
            isp in any_with::<InboundSpontaneousPaymentV2>(pending_only),
            // currently does nothing for spontaneous payments, but could catch
            // an unintended change.
            claim_id in any::<Option<LnClaimId>>(),
            now in any::<TimestampMs>(),
        )| {
            let payment = PaymentV2::InboundSpontaneous(isp.clone());
            data.force_insert_payment(payment.clone());

            let amount = isp.amount;
            let claim_ctx = LnClaimCtx::Spontaneous {
                preimage: isp.preimage,
                hash: isp.hash,
                claim_id,
            };

            // NOTE: New payment duplicate check moved to manager/DB layer.
            let skimmed_fee = None;
            let _ = data
                .check_payment_claimable(
                    claim_ctx.clone(),
                    amount,
                    skimmed_fee,
                    PaymentKind::Offer,
                    now,
                )
                .inspect_err(|err| assert!(!err.is_replay()));

            let _ = data
                .check_payment_claimed(claim_ctx, amount)
                .unwrap();
        });
    }

    #[test]
    fn prop_inbound_invoice_payment_idempotency() {
        let pending_only = true;
        proptest!(|(
            mut data in any::<PaymentsData>(),
            // check_payment_claimable precondition: Must not be finalized
            //   check_payment_claimed precondition: Must not be finalized
            iip in any_with::<InboundInvoicePaymentV2>(pending_only),
            recvd_amount in any::<Amount>(),
            claim_id in any::<Option<Option<LnClaimId>>>(),
            now in any::<TimestampMs>(),
        )| {
            let payment = PaymentV2::InboundInvoice(iip.clone());
            data.force_insert_payment(payment.clone());

            let recvd_amount = iip.recvd_amount.unwrap_or(recvd_amount);

            // Support 3 cases:
            // 1. same claim_id as the payment
            // 2. different claim_id from the payment
            // 3. pre- node-v0.7.0 with no claim_id
            let claim_id = claim_id.unwrap_or(iip.claim_id);

            let claim_ctx = LnClaimCtx::Bolt11Invoice {
                preimage: iip.preimage,
                hash: iip.hash,
                secret: iip.secret,
                claim_id,
            };

            // NOTE: New payment duplicate check moved to manager/DB layer.
            let skimmed_fee = None;
            let _ = data
                .check_payment_claimable(
                    claim_ctx.clone(),
                    recvd_amount,
                    skimmed_fee,
                    PaymentKind::Offer,
                    now,
                )
                .inspect_err(|err| assert!(!err.is_replay()));

            let _ = data
                .check_payment_claimed(claim_ctx, recvd_amount)
                .unwrap();

            data.check_payment_expiries(TimestampMs::MAX).unwrap();
        });
    }

    #[test]
    fn prop_inbound_offer_reuse_payment_idempotency() {
        let pending_only = true;
        proptest!(|(
            mut data in any::<PaymentsData>(),
            // check_payment_claimable precondition: Must not be finalized
            //   check_payment_claimed precondition: Must not be finalized
            iorp in any_with::<InboundOfferReusablePaymentV2>(pending_only),
            now in any::<TimestampMs>(),
        )| {
            let payment = PaymentV2::InboundOfferReusable(iorp.clone());
            data.force_insert_payment(payment.clone());

            let claim_ctx = LnClaimCtx::Bolt12Offer(OfferClaimCtx {
                preimage: iorp.preimage,
                claim_id: iorp.claim_id,
                offer_id: iorp.offer_id,
                offer: None,
                payer_name: None,
                payer_note: None,
                quantity: None,
            });

            // NOTE: New payment duplicate check moved to manager/DB layer.
            let skimmed_fee = None;
            let _ = data
                .check_payment_claimable(
                    claim_ctx.clone(),
                    iorp.amount,
                    skimmed_fee,
                    PaymentKind::Offer,
                    now,
                )
                .inspect_err(|err| assert!(!err.is_replay()));

            let _ = data
                .check_payment_claimed(claim_ctx, iorp.amount)
                .unwrap();
        });
    }

    #[test]
    fn prop_outbound_invoice_payment_idempotency() {
        let preimage = PaymentPreimage::from_array([0x42; 32]);
        proptest!(|(
            mut data in any::<PaymentsData>(),
            //   check_payment_sent precondition: Must not be finalized
            // check_payment_failed precondition: Must not be finalized
            oip in any_with::<OutboundInvoicePaymentV2>(OipParamsV2 {
                payment_preimage: Some(preimage),
                pending_only: true,
            }),
            failure in any::<LxOutboundPaymentFailure>(),
        )| {
            let payment = PaymentV2::OutboundInvoice(oip.clone());
            let id = payment.id();
            data.force_insert_payment(payment);

            let latest_first_hop_fee = Some(Amount::ZERO);
            let maybe_bolt12_invoice = None;
            let _ = data
                .check_payment_sent(
                    id,
                    oip.hash,
                    preimage,
                    Some(oip.amount),
                    oip.routing_fee,
                    latest_first_hop_fee,
                    maybe_bolt12_invoice,
                )
                .unwrap();
            let _ = data.check_payment_failed(id, failure).unwrap();
            data.check_payment_expiries(TimestampMs::MAX).unwrap();
        });
    }

    #[test]
    fn prop_outbound_offer_payment_idempotency() {
        let pending_only = true;
        proptest!(|(
            mut data in any::<PaymentsData>(),
            //   check_payment_sent precondition: Must not be finalized
            // check_payment_failed precondition: Must not be finalized
            oop in any_with::<OutboundOfferPaymentV2>(pending_only),
            preimage in any::<PaymentPreimage>(),
            fees in any::<Amount>(),
            failure in any::<LxOutboundPaymentFailure>(),
        )| {
            let payment = PaymentV2::OutboundOffer(oop.clone());
            let id = payment.id();
            data.force_insert_payment(payment);

            let hash = preimage.compute_hash();
            let latest_first_hop_fee = None;
            let maybe_bolt12_invoice = None;
            let _ = data
                .check_payment_sent(
                    id,
                    hash,
                    preimage,
                    Some(oop.amount),
                    fees,
                    latest_first_hop_fee,
                    maybe_bolt12_invoice,
                )
                .unwrap();
            let _ = data.check_payment_failed(id, failure).unwrap();
            data.check_payment_expiries(TimestampMs::MAX).unwrap();
        });
    }

    #[test]
    fn prop_outbound_invoice_payment() {
        use OutboundInvoicePaymentStatus::*;

        let preimage = PaymentPreimage::from_array([0x42; 32]);
        proptest!(|(
            oip in any_with::<OutboundInvoicePaymentV2>(OipParamsV2 {
                payment_preimage: Some(preimage),
                //   check_payment_sent precondition: Must not be finalized
                // check_payment_failed precondition: Must not be finalized
                pending_only: true,
            }),
            failure in any::<LxOutboundPaymentFailure>(),
        )| {

            let hash = oip.hash;
            let fees = oip.routing_fee;
            let status = oip.status;

            let payment = PaymentV2::OutboundInvoice(oip.clone());
            let id = payment.id();
            let data = PaymentsData::from_vec(vec![payment]);

            let latest_first_hop_fee = Some(Amount::ZERO);
            let maybe_bolt12_invoice = None;

            // NOTE: New payment duplicate check moved to manager/DB layer.

            // (_, PaymentSent event) -> _
            let checked = data
                .check_payment_sent(
                    id,
                    hash,
                    preimage,
                    Some(oip.amount),
                    fees,
                    latest_first_hop_fee,
                    maybe_bolt12_invoice,
                )
                .unwrap();
            prop_assert_eq!(
                PaymentStatus::Completed,
                checked.0.payment.status()
            );
            data.clone().commit(checked.persisted());

            // (_, PaymentFailed event) -> _
            let checked = data.check_payment_failed(id, failure)
                .unwrap();
            prop_assert_eq!(PaymentStatus::Failed, checked.0.payment.status());
            data.clone().commit(checked.persisted());

            // (_, Invoice expires) -> _
            let (mut checked_payments, _ids) = data
                .check_payment_expiries(TimestampMs::MAX)
                .unwrap();
            match status {
                Pending => {
                    assert_eq!(1, checked_payments.len());
                    let checked = checked_payments.pop().unwrap();
                    match &checked.0.payment {
                        PaymentV2::OutboundInvoice(oip) =>
                            prop_assert_eq!(Abandoning, oip.status),
                        _ => unreachable!(),
                    }
                    data.clone().commit(checked.persisted());
                }
                Abandoning =>
                    prop_assert_eq!(0, checked_payments.len()),
                _ => unreachable!("pending_only was set to true"),
            }

            // [Idempotency]
            // (_, Invoice not expired) -> do nothing
            let expires_at = oip.expires_at.unwrap_or(TimestampMs::MAX);
            let (checked_payments, _ids) = data
                .check_payment_expiries(expires_at)
                .unwrap();
            prop_assert_eq!(0, checked_payments.len());
        });
    }

    /// `commit` returns a [`PaymentFinalized`] iff a pending payment finalizes,
    /// and caches the finalized payment.
    #[test]
    fn prop_commit_finalized() {
        let preimage = PaymentPreimage::from_array([0x42; 32]);
        proptest!(|(
            oip in any_with::<OutboundInvoicePaymentV2>(OipParamsV2 {
                payment_preimage: Some(preimage),
                pending_only: true,
            }),
            failure in any::<LxOutboundPaymentFailure>(),
        )| {
            let payment = PaymentV2::OutboundInvoice(oip.clone());
            let id = payment.id();
            let pwm = PaymentWithMetadata {
                payment: payment.clone(),
                metadata: PaymentMetadata::empty(id),
            };

            // New pending payment -> no event
            let mut empty = PaymentsData::from_vec(Vec::new());
            let new = CheckedPayment(pwm.clone()).persisted();
            prop_assert!(empty.commit(new).is_none());

            let data = PaymentsData::from_vec(vec![payment]);

            // Pending update -> no event
            let (mut expired, _) =
                data.check_payment_expiries(TimestampMs::MAX).unwrap();
            if let Some(checked) = expired.pop() {
                prop_assert!(checked.0.payment.status().is_pending());
                prop_assert!(data.clone().commit(checked.persisted()).is_none());
            }

            // Pending -> Completed -> event, cached
            let checked = data
                .check_payment_sent(
                    id,
                    oip.hash,
                    preimage,
                    Some(oip.amount),
                    oip.routing_fee,
                    Some(Amount::ZERO),
                    None,
                )
                .unwrap();
            let mut sent = data.clone();
            let completed = checked.0.clone();
            let finalized = sent.commit(checked.persisted()).unwrap();
            prop_assert_eq!(finalized.id, id);
            prop_assert_eq!(finalized.status, PaymentStatus::Completed);
            prop_assert!(sent.finalized_payments_cache.contains_key(&id));

            // Finalized update -> no event
            let update = CheckedPayment(completed).persisted();
            prop_assert!(sent.commit(update).is_none());

            // Pending -> Failed -> event
            let checked = data.check_payment_failed(id, failure).unwrap();
            let finalized = data.clone().commit(checked.persisted()).unwrap();
            prop_assert_eq!(finalized.id, id);
            prop_assert_eq!(finalized.status, PaymentStatus::Failed);
        });
    }

    #[test]
    fn prop_record_path_failure() {
        proptest!(|(
            id in any::<PaymentId>(),
            unknown_id in any::<PaymentId>(),
            invoice in any::<Invoice>(),
            amount in any::<Amount>(),
            scids in proptest::collection::vec(any::<u64>(), 1..10),
        )| {
            let mut data = PaymentsData::from_vec(vec![]);

            // Unknown ID is a silent no-op
            data.record_path_failure(
                &unknown_id,
                FailedPathPart::Channel(scids[0]),
            );
            assert!(data.get_in_flight(&unknown_id).is_none());

            // Start in-flight state
            let state = InFlightRetryState {
                max_attempts: 3,
                attempts_count: 1,
                failed_channel_scids: HashSet::new(),
                failed_blinded_path_idxs: HashSet::new(),
                invoice: LnInvoice::Bolt11(Arc::new(invoice)),
                amount,
                first_hop_fee_policy: FirstHopFeePolicy::ZERO,
                fee_limit: None,
                latest_first_hop_fee: Amount::ZERO,
            };
            data.start_in_flight(id, state);

            // Adding SCIDs accumulates them
            for scid in &scids {
                data.record_path_failure(&id, FailedPathPart::Channel(*scid));
            }

            let state = data.get_in_flight(&id).unwrap();
            let expected: HashSet<u64> = scids.into_iter().collect();
            assert_eq!(state.failed_channel_scids, expected);
        });
    }

    #[test]
    fn test_should_retry() {
        // Test invoice from lexe-api-core tests
        const TEST_INVOICE: &str = "lnbc1pnap4p0dqqpp5e6wxwnkvtsf9eehvqg3\
            q04wm0rv2vlmaswky4naakc083kxa439qcqpcsp5k8vexrcrthdcdyazfv3c7r8za\
            7mw3sl9c6hefwu0ll3ef8uwzu0q9qyysgqxqyz5vqnp4q0w73a6xytxxrhuuvqnqj\
            ckemyhv6avveuftl64zzm5878vq3zr4jrzjqv22wafr68wtchd4vzq7mj7zf2uzpv\
            67xsaxcemfzak7wp7p0r29wz0nfsqq0mgqqvqqqqqqqqqqhwqqfqawdgj4wyt2gcp\
            2k6yqwzdpymmlgearh5hu8vz24r5my73vdv3zuyyra8yxa9zkf26fvjf8ru3rfjam\
            q9agkw6ta9wect076du6p3mvcp9w4lu3";

        // A retry needs the pending, persisted payment it retries.
        let mut rng = FastRng::from_u64(202610011200);
        let mut oip = arbitrary::gen_value(
            &mut rng,
            any_with::<OutboundInvoicePaymentV2>(OipParamsV2 {
                payment_preimage: None,
                pending_only: true,
            }),
        );
        oip.created_at = Some(TimestampMs::from_secs_u32(1));
        let id = oip.id();
        let mut data =
            PaymentsData::from_vec(vec![PaymentV2::OutboundInvoice(oip)]);

        let unknown_id = PaymentId::from_u8(2);
        let invoice: Invoice = TEST_INVOICE.parse().unwrap();
        let amount = Amount::from_sats_u32(1000);
        let transient = LxOutboundPaymentFailure::NoRetries;
        let permanent = LxOutboundPaymentFailure::Rejected;

        // No in-flight state: should NOT retry
        assert!(data.maybe_acquire_retry(&unknown_id, &transient).is_none());

        // Start in-flight state with max_attempts=3, attempts_count=1
        let state = InFlightRetryState {
            max_attempts: 3,
            attempts_count: 1,
            failed_channel_scids: HashSet::new(),
            failed_blinded_path_idxs: HashSet::new(),
            invoice: LnInvoice::Bolt11(Arc::new(invoice)),
            amount,
            first_hop_fee_policy: FirstHopFeePolicy::ZERO,
            fee_limit: None,
            latest_first_hop_fee: Amount::ZERO,
        };
        data.start_in_flight(id, state);

        // Retries remaining + transient failure: should retry
        assert!(data.maybe_acquire_retry(&id, &transient).is_some());

        // Retries remaining + permanent failure: should NOT retry
        assert!(data.maybe_acquire_retry(&id, &permanent).is_none());

        // Max retries exceeded: should NOT retry
        data.get_in_flight_mut(&id).unwrap().attempts_count = 3;
        assert!(data.maybe_acquire_retry(&id, &transient).is_none());
    }
}
