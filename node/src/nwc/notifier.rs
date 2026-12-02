//! Notifies NWC clients of their completed payments ([NWC-02]) by pushing
//! signed notification events to the nostr relay, which fans them out to the
//! clients' subscriptions.
//!
//! Delivery is best-effort, like Nostr's ephemeral events: we push each
//! notification once and drop it if the push fails.
//!
//! [NWC-02]: https://github.com/nostr-wallet-connect/nwc/blob/main/02.md

use std::{sync::Arc, time::Duration};

use anyhow::{Context, ensure};
use bytes::Bytes;
use futures::future;
use lexe_api::{
    def::NodeRelayApi,
    models::nwc::{
        NostrPk,
        nip47::{
            NwcNotificationPayload, NwcNotificationType, NwcTransactionType,
        },
    },
    types::payments::{PaymentId, PaymentStatus},
};
use lexe_common::time::TimestampMs;
use lexe_crypto::rng::SysRng;
use lexe_ln::payments::manager::PaymentFinalized;
use lexe_tokio::{events_bus::EventsRx, notify_once::NotifyOnce, task::LxTask};
use tracing::{debug, info, info_span, warn};

use crate::{
    alias::PaymentsManagerType,
    client::NodeRelayClient,
    nwc::{self, NwcClient, NwcClients},
};

/// How long the relay has to accept an event.
const PUSH_TIMEOUT: Duration = Duration::from_secs(10);

/// Spawn the task notifying NWC clients of completed payments. Subscribe
/// `finalized_rx` before payments start finalizing, so we miss none.
pub(crate) fn spawn_nwc_notifier_task(
    mut finalized_rx: EventsRx<PaymentFinalized>,
    payments_manager: PaymentsManagerType,
    nwc_clients: Arc<NwcClients>,
    relay_api: Arc<NodeRelayClient>,
    mut shutdown: NotifyOnce,
) -> LxTask<()> {
    LxTask::spawn_with_span(
        "nwc notifier",
        info_span!("(nwc-notifier)"),
        async move {
            loop {
                let finalized = tokio::select! {
                    finalized = finalized_rx.recv() => finalized,
                    () = shutdown.recv() => break,
                };
                if finalized.status != PaymentStatus::Completed {
                    continue;
                }

                let id = finalized.id;
                let notify =
                    notify(&payments_manager, &nwc_clients, &relay_api, &id);
                tokio::select! {
                    result = notify => if let Err(e) = result {
                        warn!(%id, "Failed to notify NWC clients: {e:#}");
                    },
                    () = shutdown.recv() => break,
                }
            }

            info!("NWC notifier task shutting down");
        },
    )
}

/// Notify the NWC clients that can see a completed payment of it.
async fn notify(
    payments_manager: &PaymentsManagerType,
    nwc_clients: &NwcClients,
    relay_api: &NodeRelayClient,
    id: &PaymentId,
) -> anyhow::Result<()> {
    // Most nodes have no clients to notify, so check before reading the
    // payment
    let now = TimestampMs::now();
    let candidates = nwc_clients
        .lock()
        .await
        .iter()
        .filter(|client| {
            client.is_valid_at(now) && !client.notification_types().is_empty()
        })
        .cloned()
        .collect::<Vec<_>>();
    if candidates.is_empty() {
        return Ok(());
    }

    let pwm = payments_manager
        .get_payment(id)
        .await?
        .context("Payment not found")?;
    let payer = pwm.metadata.nwc_client_pk;
    // NWC can't represent e.g. on-chain payments
    let Some(notification) = nwc::into_nwc_transaction(pwm) else {
        return Ok(());
    };
    let notification_type = match notification.transaction_type {
        NwcTransactionType::Incoming => NwcNotificationType::PaymentReceived,
        NwcTransactionType::Outgoing => NwcNotificationType::PaymentSent,
    };

    let recipients = candidates
        .into_iter()
        .filter(|client| {
            client.is_notified_of(&notification_type, payer.as_ref(), now)
        })
        .collect::<Vec<_>>();
    if recipients.is_empty() {
        return Ok(());
    }
    let num_recipients = recipients.len();
    debug!(%id, "Sending {notification_type} to {num_recipients} NWC clients");

    // Serialize once, then encrypt and sign for each recipient and scheme
    let payload = NwcNotificationPayload {
        notification_type,
        notification,
    };
    let json = serde_json::to_string(&payload)
        .expect("NwcNotificationPayload serialization cannot fail");
    ensure!(
        json.len() <= NwcClient::MAX_RESPONSE_LEN,
        "Notification too large to encrypt",
    );
    let mut rng = SysRng::new();
    let mut events = Vec::with_capacity(2 * recipients.len());
    for client in &recipients {
        for event in client.build_notifications(&mut rng, &json)? {
            let event_json = serde_json::to_vec(&event)
                .context("Failed to serialize notification event")?;
            events.push((client.client_nostr_pk(), Bytes::from(event_json)));
        }
    }

    let pushes = events.into_iter().map(|(client_nostr_pk, event)| {
        push(relay_api, client_nostr_pk, event)
    });
    future::join_all(pushes).await;

    Ok(())
}

/// Push a signed NWC event to the relay, logging any failure.
pub(super) async fn push(
    relay_api: &NodeRelayClient,
    client_nostr_pk: &NostrPk,
    event: Bytes,
) {
    let result =
        tokio::time::timeout(PUSH_TIMEOUT, relay_api.nwc_event(event)).await;
    match result {
        Ok(Ok(_)) => (),
        Ok(Err(e)) =>
            warn!(%client_nostr_pk, "Failed to push NWC event: {e:#}"),
        Err(_) => warn!(%client_nostr_pk, "Timed out pushing NWC event"),
    }
}
