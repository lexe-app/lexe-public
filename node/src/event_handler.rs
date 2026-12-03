//! Event handling requirements are outlined in the doc comments for
//! [`EventsProvider::process_pending_events`], which we summarize and expand on
//! here because they are very important to understand clearly.
//!
//! - The channel manager internally contains a `pending_events` queue holding
//!   events which are released to our event handler when our BGP calls
//!   [`ChannelManager::process_pending_events_async`]. If the handler returns
//!   `Ok(())`, the event is lost when the BGP repersists the channel manager.
//! - On the other hand, if the event handler returns `Err(`[`ReplayEvent`]`)`,
//!   the event won't be removed from the queue and LDK will automatically
//!   replay it for us, but (as of 2024-11-18) the node won't be able to make
//!   progress on other events until the erroring event is successfully handled.
//! - In practice, depending on the event kind, sometimes we will handle the
//!   event 'inline' (without spawning a task), and sometimes we'll persist the
//!   event in our own queue and handle or replay it later.
//! - Event handling must be *idempotent* to varying degrees. Events handled
//!   inline must support that same event getting partially handled and then
//!   replayed after a crash. Events handled in a task must additionally support
//!   that same event getting replayed out-of-order and at a potentially much
//!   later date. See `NodeEventHandler::get_ldk_handler_future` for which
//!   events are handled inline vs in a task.
//! - The event handler must avoid reentrancy by avoiding direct calls to
//!   [`ChannelManager::process_pending_events_async`] or
//!   [`ChainMonitor::process_pending_events_async`]. Otherwise, there may be a
//!   deadlock.
//! - The event handler must not call [`Writeable::write`] on the channel
//!   manager, otherwise there will be a deadlock, because a read lock on the
//!   channel manager's `total_consistency_lock` is held for the duration of the
//!   event handling, and serializing the channel manager requires a write lock.
//!
//! [`EventsProvider::process_pending_events`]: lightning::events::EventsProvider::process_pending_events
//! [`Writeable::write`]: lightning::util::ser::Writeable::write
//! [`ChannelManager::process_pending_events_async`]: lightning::ln::channelmanager::ChannelManager::process_pending_events_async
//! [`ChainMonitor::process_pending_events_async`]: lightning::chain::chainmonitor::ChainMonitor::process_pending_events_async
//! [`ReplayEvent`]: lightning::events::ReplayEvent

use std::{
    future::Future,
    sync::{Arc, Mutex},
};

use anyhow::{Context, anyhow};
use lexe_api::{
    cli::LspInfo,
    def::NodeLspApi,
    types::{
        bolt12_invoice::Bolt12Invoice,
        payments::{LnClaimId, PaymentHash, PaymentId},
    },
};
use lexe_common::{
    api::{
        test_event::TestEvent,
        user::{NodePk, UserPk},
    },
    ln::{amount::Amount, channel::ChannelId},
};
use lexe_crypto::rng::{RngExt, ThreadFastRng};
use lexe_ln::{
    alias::{BumpTransactionEventHandlerType, NetworkGraphType},
    channel::ChannelEvent,
    esplora::FeeEstimates,
    event::{self, EventHandleError, EventId, LexeEventHandlerMethods},
    keys_manager::LexeKeysManager,
    payments::{manager::FailedPathPart, outbound::LxOutboundPaymentFailure},
    scorer::LexeScorer,
    test_event::TestEventSender,
    traits::LexePersister,
    tx_broadcaster::TxBroadcaster,
    wallet::OnchainWallet,
};
use lexe_logger::debug_panic_release_log;
use lexe_tokio::{
    events_bus::EventsBus, notify_once::NotifyOnce, task::LxTask,
};
use lightning::{
    events::{Event, InboundChannelFunds, PaymentFailureReason, ReplayEvent},
    ln::channelmanager::TrustedChannelFeatures,
    offers::payer_proof::PaidBolt12Invoice,
};
use tokio::sync::mpsc;
use tracing::{error, info, warn};

use crate::{
    alias::PaymentsManagerType, anonymize_path,
    channel_manager::NodeChannelManager, client::NodeLspClient,
    persister::NodePersister, runner::UserRunnerCommand,
};

#[derive(Clone)]
pub struct NodeEventHandler {
    pub(crate) ctx: Arc<EventCtx>,
}

/// Allows all event handling context to be shared (e.g. spawned into a task)
/// with a single [`Arc`] clone.
pub(crate) struct EventCtx {
    pub user_pk: UserPk,
    pub lsp: LspInfo,
    pub lsp_api: Arc<NodeLspClient>,
    pub persister: Arc<NodePersister>,
    pub fee_estimates: Arc<FeeEstimates>,
    pub tx_broadcaster: TxBroadcaster,
    pub wallet: OnchainWallet,
    pub bump_transaction_handler: BumpTransactionEventHandlerType,
    pub channel_manager: NodeChannelManager,
    pub keys_manager: Arc<LexeKeysManager>,
    pub network_graph: Arc<NetworkGraphType>,
    pub scorer: Arc<Mutex<LexeScorer>>,
    pub payments_manager: PaymentsManagerType,

    pub channel_events_bus: EventsBus<ChannelEvent>,
    pub eph_tasks_tx: mpsc::Sender<LxTask<()>>,
    pub runner_tx: mpsc::Sender<UserRunnerCommand>,
    pub test_event_tx: TestEventSender,
    pub shutdown: NotifyOnce,
}

impl LexeEventHandlerMethods for NodeEventHandler {
    #[allow(clippy::manual_async_fn)] // Be more explicit re LDK's API.
    fn get_ldk_handler_future(
        &self,
        event: Event,
    ) -> impl Future<Output = Result<(), ReplayEvent>> {
        async {
            // All of these events may return `EventHandleError::Replay`, but
            // returning `ReplayEvent` to LDK causes LDK to immediately replay
            // the event. To avoid busylooping and potentially spamming our
            // infrastructure providers, we manage these events in our own
            // queue, and handle event replays with the event replayer task.
            //
            // - Take care that `Payment{Claimable,Claimed,Sent,Failed}` events
            //   are handled idempotently in the `PaymentsManager` and `Payment`
            //   state machines. See the reqs on `Payment`.
            if let Event::PaymentClaimable { .. }
            | Event::PaymentClaimed { .. }
            | Event::PaymentSent { .. }
            | Event::PaymentFailed { .. }
            | Event::SpendableOutputs { .. } = &event
            {
                self.persist_and_spawn_handler(event).await
            } else {
                self.handle_inline(event).await
            }
        }
    }

    fn handle_event(
        &self,
        event_id: &EventId,
        event: Event,
    ) -> impl Future<Output = Result<(), EventHandleError>> + Send {
        do_handle_event(&self.ctx, event_id, event)
    }

    fn eph_tasks_tx(&self) -> &mpsc::Sender<LxTask<()>> {
        &self.ctx.eph_tasks_tx
    }
    fn persister(&self) -> &impl LexePersister {
        &self.ctx.persister
    }
    fn shutdown(&self) -> &NotifyOnce {
        &self.ctx.shutdown
    }
}

async fn do_handle_event(
    ctx: &Arc<EventCtx>,
    event_id: &EventId,
    event: Event,
) -> Result<(), EventHandleError> {
    event::handle_network_graph_update(&ctx.network_graph, &event);
    event::handle_scorer_update(&ctx.scorer, &event);

    match event {
        // LDK generates this event for every inbound channel request.
        //
        // The event MUST be resolved by (a) rejecting the channel open request
        // by calling force_close_broadcasting_latest_txn() or (b) accepting the
        // request using accept_inbound_channel() or (c) accepting as trusted
        // zeroconf using accept_inbound_channel_from_trusted_peer().
        Event::OpenChannelRequest {
            temporary_channel_id,
            counterparty_node_id,
            inbound_channel_request_counter,
            funding_satoshis,
            channel_negotiation_type,
            channel_type: _,
            is_announced: _,
            params: _,
        } => {
            let handle_open_channel_request = async {
                // TODO(phlip9): splicing. Support dual-funded channels.
                if matches!(
                    channel_negotiation_type,
                    InboundChannelFunds::DualFunded
                ) {
                    return Err(anyhow!(
                        "We don't support dual-funded channels yet"
                    ));
                }

                // For sole- LSP-funded channels, the LSP may push money
                // directly to the user node on channel open.
                let lsp_pushed = match channel_negotiation_type {
                    InboundChannelFunds::PushMsat(m) => Amount::from_msat(m),
                    // Dual-funded channels don't allow starting with funds
                    // pushed to the other side, so always `push_msat=0`.
                    InboundChannelFunds::DualFunded => Amount::ZERO,
                };

                // Only accept inbound channels from Lexe's LSP
                let counterparty_node_pk = NodePk(counterparty_node_id);
                if counterparty_node_pk != ctx.lsp.node_pk {
                    // Lexe's proxy should have prevented non-Lexe nodes from
                    // connecting to us. Log an error and shut down.
                    error!(
                        "Received open channel request from non-Lexe node which \
                        the proxy should have prevented: {counterparty_node_pk}"
                    );

                    // Initiate a shutdown
                    ctx.shutdown.send();

                    return Err(anyhow!(
                        "User only accepts inbound channels from Lexe LSP"
                    ));
                }

                // `ArchivedChannelAliasGuard` refuses the new channel's monitor
                // until the archived channel IDs are loaded, which is deferred
                // to here to keep startup fast.
                lexe_ln::persister::load_archived_monitors(&ctx.persister)
                    .await?;

                // Checks passed, accept the (probably zero-conf) channel.
                let user_channel_id = ThreadFastRng::new().gen_u128();
                let channel_config_override = None;
                ctx.channel_manager
                    .accept_inbound_channel_from_trusted_peer(
                        &temporary_channel_id,
                        &counterparty_node_id,
                        inbound_channel_request_counter,
                        user_channel_id,
                        TrustedChannelFeatures::ZeroConf,
                        channel_config_override,
                    )
                    .inspect(|_| {
                        info!(
                            value = funding_satoshis, %lsp_pushed,
                            "Accepted 0conf channel from LSP",
                        )
                    })
                    .map_err(|e| anyhow!("accept inbound 0conf: {e:?}"))?;

                Ok::<(), anyhow::Error>(())
            };

            // Make sure we clean up and close the channel if something goes
            // wrong accepting the channel.
            if let Err(handle_err) = handle_open_channel_request.await {
                ctx.channel_manager
                    .force_close_broadcasting_latest_txn(
                        &temporary_channel_id,
                        &counterparty_node_id,
                        handle_err.to_string(),
                    )
                    .map_err(|close_err| {
                        anyhow!(
                            "Error closing channel from failed open request: \
                                 {close_err:?}; handle error: {handle_err:#}"
                        )
                    })
                    .map_err(EventHandleError::Discard)?;
            }
        }

        Event::FundingGenerationReady {
            temporary_channel_id,
            counterparty_node_id,
            channel_value_satoshis,
            output_script,
            user_channel_id: _,
        } => event::handle_funding_generation_ready(
            &ctx.wallet,
            &ctx.channel_manager,
            Some(&ctx.test_event_tx),
            temporary_channel_id,
            counterparty_node_id,
            channel_value_satoshis,
            output_script,
        )?,

        // This event is only emitted if we use
        // `ChannelManager::unsafe_manual_funding_transaction_generated`.
        Event::FundingTxBroadcastSafe {
            channel_id,
            funding_txo,
            counterparty_node_id,
            ..
        } => error!(
            %channel_id, %funding_txo, %counterparty_node_id,
            "Somehow received FundingTxBroadcastSafe"
        ),

        Event::ChannelPending {
            channel_id,
            user_channel_id,
            former_temporary_channel_id: _,
            counterparty_node_id,
            funding_txo,
            channel_type,
            // TODO(phlip9): splicing. Use this to calculate splice-in fees.
            funding_redeem_script: _,
        } => {
            event::log_channel_pending(
                channel_id.into(),
                user_channel_id.into(),
                counterparty_node_id,
                funding_txo,
                channel_type,
            );
            ctx.channel_events_bus.send(ChannelEvent::Pending {
                user_channel_id: user_channel_id.into(),
                channel_id: channel_id.into(),
                funding_txo,
            });
            ctx.test_event_tx.send(TestEvent::ChannelPending);
        }

        Event::ChannelReady {
            channel_id,
            user_channel_id,
            counterparty_node_id,
            channel_type,
            // TODO(phlip9): splicing. Update the channel's funding_txo after
            // a successful splice-in.
            funding_txo: _,
        } => {
            event::log_channel_ready(
                channel_id.into(),
                user_channel_id.into(),
                counterparty_node_id,
                channel_type,
            );
            ctx.channel_events_bus.send(ChannelEvent::Ready {
                user_channel_id: user_channel_id.into(),
                channel_id: channel_id.into(),
            });
            ctx.test_event_tx.send(TestEvent::ChannelReady);
        }

        Event::ChannelClosed {
            channel_id,
            user_channel_id,
            reason,
            counterparty_node_id,
            channel_capacity_sats,
            channel_funding_txo,
            last_local_balance_msat: _,
        } => {
            event::log_channel_closed(
                channel_id.into(),
                user_channel_id.into(),
                &reason,
                counterparty_node_id,
                channel_capacity_sats,
                channel_funding_txo,
            );
            ctx.channel_events_bus.send(ChannelEvent::Closed {
                user_channel_id: user_channel_id.into(),
                channel_id: channel_id.into(),
                reason,
            });
            ctx.test_event_tx.send(TestEvent::ChannelClosed);
        }

        Event::PaymentClaimable {
            payment_hash,
            amount_msat,
            purpose,
            counterparty_skimmed_fee_msat,
            onion_fields: _,
            receiver_node_id: _,
            receiving_channel_ids: _,
            claim_deadline: _,
            payment_id,
        } => {
            // If we received a BOLT 12 payment, the usernode should continue
            // running. Send an activity notification.
            let runner_cmd = UserRunnerCommand::UserActivity(ctx.user_pk);
            let _ = ctx.runner_tx.try_send(runner_cmd);

            // TODO(phlip9): unwrap once all replaying PaymentClaimable events
            // drain in prod.
            let claim_id = payment_id.map(LnClaimId::from);
            let skimmed_fee = if counterparty_skimmed_fee_msat > 0 {
                Some(Amount::from_msat(counterparty_skimmed_fee_msat))
            } else {
                None
            };
            // NOTE: must be handled idempotently
            ctx.payments_manager
                .payment_claimable(
                    purpose,
                    payment_hash.into(),
                    claim_id,
                    amount_msat,
                    skimmed_fee,
                )
                .await
                .context("Error handling PaymentClaimable")
                // Want to ensure we always claim funds
                .map_err(EventHandleError::Replay)?;
        }

        Event::PaymentClaimed {
            receiver_node_id: _,
            payment_hash,
            amount_msat,
            purpose,
            htlcs: _,
            // This field was added in rust-lightning#2478 which references the
            // PR description of rust-lightning#2062 for the reasoning behind
            // this value - something to do with overshooting MPPs.
            // Regardless, it looks like we can just ignore it.
            // https://github.com/lightningdevkit/rust-lightning/pull/2478#issuecomment-1673861044
            // https://github.com/lightningdevkit/rust-lightning/pull/2062
            sender_intended_total_msat: _,
            onion_fields: _,
            payment_id,
        } => {
            // TODO(phlip9): unwrap once all replaying PaymentClaimable events
            // drain in prod.
            let claim_id = payment_id.map(LnClaimId::from);
            // NOTE: must be handled idempotently
            ctx.payments_manager
                .payment_claimed(
                    purpose,
                    payment_hash.into(),
                    claim_id,
                    amount_msat,
                )
                .await
                .context("Error handling PaymentClaimed")
                // Don't want to end up with a 'hung' payment state
                .map_err(EventHandleError::Replay)?;
        }

        Event::ConnectionNeeded { node_id, addresses } => {
            // The only connection the user node should need is to the LSP.
            // Ignore the event but log an error.
            let node_pk = NodePk(node_id);
            let addrs = addresses
                .into_iter()
                .map(|addr| format!("{addr}"))
                .collect::<Vec<String>>();
            debug_panic_release_log!(
                "Unexpected `ConnectionNeeded` event: \
                node_pk={node_pk}, addrs={addrs:?}"
            );
        }

        // We don't enable `UserConfig::manually_handle_bolt12_invoices` so we
        // should never see this event.
        Event::InvoiceReceived { .. } =>
            debug_panic_release_log!("Unexpected InvoiceReceived event"),

        Event::PaymentSent {
            payment_id,
            payment_hash,
            payment_preimage,
            fee_paid_msat,
            // The total amount paid across all paths (minus fees).
            amount_msat,
            bolt12_invoice,
        } => {
            // NOTE: Err(Replay) ==> must be handled idempotently
            let hash = PaymentHash::from(payment_hash);
            let id = PaymentId::from_ldk_event(payment_id, hash);
            let maybe_bolt12_invoice = match bolt12_invoice {
                Some(PaidBolt12Invoice::Bolt12Invoice(invoice)) =>
                    Some(Arc::new(Bolt12Invoice::from(invoice))),
                // We don't track static invoices b/c they can't prove payment.
                Some(PaidBolt12Invoice::StaticInvoice(_)) | None => None,
            };
            // `None` for still-pending sends before 0.2
            let maybe_amount_msat = amount_msat;
            // NOTE: As of ldk-v0.2.2, their docs claim this can never be `None`
            // for events generated after v0.0.103, but this is NOT TRUE.
            //
            // LDK forgets the `fee_paid_msat` when a payment is marked
            // abandoned. If we expire and `cm.abandond_payment(id)`, then
            // restart the node with the HTLC still pending, then reconnect and
            // replay the pending HTLC, the `PaymentSent` event won't have a
            // `fee_paid_msat` field set.
            let fees_paid_msat = match fee_paid_msat {
                Some(f) => f,
                None => {
                    warn!(
                        "{id}.fee_paid_msat is 0, was this payment abandoned?"
                    );
                    0
                }
            };
            ctx.payments_manager
                .payment_sent(
                    id,
                    hash,
                    payment_preimage.into(),
                    maybe_amount_msat,
                    fees_paid_msat,
                    maybe_bolt12_invoice,
                )
                .await
                .context("Error handling PaymentSent")
                // Don't want to end up with a 'hung' payment state
                .map_err(EventHandleError::Replay)?;
        }

        Event::PaymentFailed {
            payment_id,
            reason,
            payment_hash,
        } => {
            let maybe_hash = payment_hash.map(PaymentHash::from);
            let id = PaymentId::from_payment_failed(payment_id, maybe_hash);

            // NOTE: Err(Replay) ==> must be handled idempotently
            let reason =
                reason.unwrap_or(PaymentFailureReason::RetriesExhausted);
            let failure = LxOutboundPaymentFailure::from(reason);

            ctx.payments_manager
                .payment_failed(id, maybe_hash, failure)
                .await
                .context("Error handling PaymentFailed")
                // Don't want to end up with a 'hung' payment state
                .map_err(EventHandleError::Replay)?;
        }

        // `handle_network_graph_update` and `handle_scorer_update` applied the
        // payment updates to our local network graph and scorer, respectively.
        // Here, we anonymize this info, then send it to the LSP.
        Event::PaymentPathSuccessful {
            payment_id,
            payment_hash,
            path,
            // The self-reported HTLC hold time (in 100s of ms) at each hop.
            // TODO(phlip9): use these metrics to improve route scoring.
            hold_times,
        } => {
            let maybe_event = anonymize_path::successful_path(
                &ctx.network_graph,
                payment_id,
                payment_hash,
                path,
                hold_times,
            );
            match maybe_event {
                Some(event) => {
                    info!("Sending anonymized succ path to LSP");
                    ctx.lsp_api
                        .payment_path(&event)
                        .await
                        .context("Failed to call /payment_path")
                        .map_err(EventHandleError::Discard)?;
                }
                None => info!("Failed to anonymize successful path; skipping"),
            }
        }
        Event::PaymentPathFailed {
            payment_id,
            payment_hash,
            payment_failed_permanently,
            failure,
            path,
            short_channel_id,
            failed_within_blinded_path,
            // The self-reported HTLC hold time at each hop.
            // TODO(phlip9): use these metrics to improve route scoring.
            hold_times,
        } => {
            // Record path failure for in-memory retry tracking.
            if let Some(failed) = FailedPathPart::from_event(
                short_channel_id,
                failed_within_blinded_path,
                &path,
            ) {
                let hash = PaymentHash::from(payment_hash);
                let id = PaymentId::from_ldk_event(payment_id, hash);
                ctx.payments_manager.record_path_failure(&id, failed).await;
            }

            let maybe_event = anonymize_path::failed_path(
                &ctx.network_graph,
                payment_id,
                payment_hash,
                payment_failed_permanently,
                failure,
                path,
                short_channel_id,
                hold_times,
            );
            match maybe_event {
                Some(event) => {
                    info!("Sending anonymized failed path to LSP");
                    ctx.lsp_api
                        .payment_path(&event)
                        .await
                        .context("Failed to call /payment_path")
                        .map_err(EventHandleError::Discard)?;
                }
                None => info!("Failed to anonymize failed path; skipping"),
            }
        }

        // The node doesn't send probes
        Event::ProbeSuccessful { .. } =>
            debug_panic_release_log!("Somehow received ProbeSuccessful"),
        Event::ProbeFailed { .. } =>
            debug_panic_release_log!("Somehow received ProbeFailed"),

        Event::PaymentForwarded {
            prev_htlcs,
            next_htlcs,
            total_fee_earned_msat,
            skimmed_fee_msat,
            claim_from_onchain_tx,
            outbound_amount_forwarded_msat,
        } => {
            // The user node doesn't forward payments
            debug_panic_release_log!(
                "Somehow received a PaymentForwarded event: \
                prev_htlcs={prev_htlcs:?}, \
                next_htlcs={next_htlcs:?}, \
                total_fee_earned_msat={total_fee_earned_msat:?}, \
                skimmed_fee_msat={skimmed_fee_msat:?}, \
                claim_from_onchain_tx={claim_from_onchain_tx}, \
                outbound_amount_forwarded_msat={outbound_amount_forwarded_msat:?}"
            );
        }

        Event::HTLCIntercepted { .. } => {
            unreachable!("htlc_interception_flags in UserConfig is 0")
        }

        Event::HTLCHandlingFailed { .. } => {}

        Event::SpendableOutputs {
            outputs,
            channel_id,
            counterparty_node_id,
        } => {
            let channel_id =
                ChannelId::from(channel_id.expect("Launched after v0.0.107"));
            event::handle_spendable_outputs(
                ctx.channel_manager.clone(),
                ctx.persister.clone(),
                &ctx.fee_estimates,
                &ctx.keys_manager,
                Some(&ctx.test_event_tx),
                &ctx.tx_broadcaster,
                &ctx.wallet,
                event_id,
                outputs,
                channel_id,
                counterparty_node_id,
            )
            .await?;
        }

        Event::BumpTransaction(event) =>
            ctx.bump_transaction_handler.handle_event(&event).await,

        Event::DiscardFunding { .. } => {
            // A "real" node should probably "lock" the UTXOs spent in funding
            // transactions until the funding transaction either confirms, or
            // this event is generated.
        }

        // TODO(phlip9): splicing. Handle these events.
        Event::FundingTransactionReadyForSigning { channel_id, .. } =>
            debug_panic_release_log!(
                "Unexpected `FundingTransactionReadyForSigning` event: \
                 channel_id={channel_id}"
            ),
        Event::SpliceNegotiated {
            counterparty_node_id,
            ..
        } => debug_panic_release_log!(
            "Unexpected `SpliceNegotiated` event: \
             counterparty_node_id={counterparty_node_id}"
        ),
        Event::SpliceNegotiationFailed {
            counterparty_node_id,
            ..
        } => debug_panic_release_log!(
            "Unexpected `SpliceNegotiationFailed` event: \
             counterparty_node_id={counterparty_node_id}"
        ),

        // User nodes don't support static invoices.
        Event::PersistStaticInvoice { .. } =>
            debug_panic_release_log!("Unexpected `PersistStaticInvoice` event"),
        Event::StaticInvoiceRequested { .. } => debug_panic_release_log!(
            "Unexpected `StaticInvoiceRequested` event"
        ),

        // We don't use this
        Event::OnionMessageIntercepted { next_hop, .. } =>
            debug_panic_release_log!(
                "Unexpected `OnionMessageIntercepted` event: \
                 next_hop={next_hop:?}"
            ),
        Event::OnionMessagePeerConnected { peer_node_id } =>
            debug_panic_release_log!(
                "Unexpected `OnionMessagePeerConnected`: \
                 peer_node_id={peer_node_id}"
            ),
    }

    Ok(())
}
