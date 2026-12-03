use std::{collections::HashSet, num::NonZeroU64, sync::Arc};

use anyhow::ensure;
use lexe_api::{
    budget::ClientPk,
    types::{
        bolt12_invoice::Bolt12Invoice,
        bounded_string::BoundedString,
        invoice::Invoice,
        offer::Offer,
        payments::{
            ClientPaymentId, OfferId, OpaqueMetadata, PartnerFeeFields,
            PaymentHash, PaymentId, PaymentKind, PaymentPreimage, PaymentRail,
            PaymentSecret,
        },
    },
};
use lexe_common::{ByteArray, ln::amount::Amount, time::TimestampMs};
use lightning::events::PaymentFailureReason;
#[cfg(doc)] // Adding these imports significantly reduces doc comment noise
use lightning::{
    events::Event::{PaymentFailed, PaymentSent},
    events::PaymentPurpose,
    ln::channelmanager::ChannelManager,
};
#[cfg(test)]
use proptest_derive::Arbitrary;
use serde::{Deserialize, Serialize};
use tracing::{info, warn};

use crate::payments::{PaymentMetadata, PaymentWithMetadata};
#[cfg(doc)]
use crate::{
    command::{pay_invoice, pay_offer},
    payments::manager::PaymentsManager,
};

/// Default max retry attempts for Lexe-managed payment retries.
pub(crate) const DEFAULT_MAX_RETRY_ATTEMPTS: u8 = 5;

/// Errors that can occur when expiring an outbound invoice payment.
pub enum ExpireError {
    /// The payment is already finalized or expired. Do nothing.
    Ignore,
    /// The payment was marked to expire. We don't need to persist but we
    /// should re-abandon in case we're coming up after a crash.
    IgnoreAndAbandon,
}

// --- Outbound invoice payments --- //

/// A 'conventional' outbound payment where we pay an invoice provided to us by
/// our recipient.
///
/// ## Relevant events
///
/// - [`pay_invoice`] API
/// - [`PaymentFailed`] event
/// - [`PaymentSent`] event
/// - [`PaymentsManager::check_payment_expiries`] task
///
/// [`pay_invoice`]: crate::command::pay_invoice
/// [`PaymentsManager::check_payment_expiries`]: crate::payments::manager::PaymentsManager::check_payment_expiries
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct OutboundInvoicePaymentV2 {
    /// The payment hash encoded in the invoice.
    pub hash: PaymentHash,
    /// The payment secret encoded in the invoice.
    // BOLT11: "A writer: [...] MUST include exactly one `s` field."
    pub secret: PaymentSecret,
    /// The preimage, which serves as a proof-of-payment.
    /// This field is populated if and only if the status is `Completed`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preimage: Option<PaymentPreimage>,

    pub kind: PaymentKind,

    /// The amount sent in this payment, given by [`Route::get_total_amount`].
    ///
    /// [`Route::get_total_amount`]: lightning::routing::router::Route::get_total_amount
    pub amount: Amount,
    /// The Lightning routing fees for this payment, excluding
    /// [`Self::first_hop_fee`]. If the payment hasn't completed yet, this
    /// value is only an estimation based on a [`Route`] computed prior to the
    /// first send attempt, as the actual fees paid may vary somewhat due to
    /// retries occurring on different paths. If the payment is completed, then
    /// this field should reflect the actual fees paid.
    ///
    /// [`Route`]: lightning::routing::router::Route
    pub routing_fee: Amount,
    /// The amount added to this payment's first hop as an extra fee taken by
    /// our channel counterparty. Like [`Self::routing_fee`], this is only an
    /// estimate until the payment completes: Routing assigns fees
    /// proportionally across shards, so the exact msat amount may vary across
    /// re-routes.
    // compat: Added in node-v0.10.6.
    #[serde(default = "zero_amount")]
    pub first_hop_fee: Amount,
    /// Optional partner fees.
    // Added in node-v0.10.6
    #[serde(skip_serializing_if = "Option::is_none")]
    pub partner_fee: Option<PartnerFeeFields>,

    /// The current status of the payment.
    pub status: OutboundInvoicePaymentStatus,

    /// For a failed payment, the reason why it failed.
    // Is part of the core type because (1) it's small and
    // (2) it contains information possibly of interest for later analysis.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure: Option<LxOutboundPaymentFailure>,

    /// When we initiated this payment.
    /// Set to `Some(...)` on first persist.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_at: Option<TimestampMs>,
    /// When the invoice expires. Computed from the invoice's timestamp +
    /// expiry duration. `None` if the expiry timestamp overflows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<TimestampMs>,
    /// When this payment either `Completed` or `Failed`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finalized_at: Option<TimestampMs>,
}

/// For `serde(default = "zero_amount")`
fn zero_amount() -> Amount {
    Amount::ZERO
}

#[derive(Copy, Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(strum::VariantArray))]
#[serde(rename_all = "snake_case")]
pub enum OutboundInvoicePaymentStatus {
    /// We initiated the payment with [`pay_invoice`].
    Pending,
    /// The invoice expired and we called [`ChannelManager::abandon_payment`],
    /// but we haven't yet received a [`PaymentFailed`] (or [`PaymentSent`])
    /// event to finalize the payment.
    ///
    /// This state is "pending" (and not "finalized") because calling
    /// `abandon_payment` does not actually prevent the payment from
    /// succeeding. See the `abandon_payment` docs for more details.
    Abandoning,
    /// We received a [`PaymentSent`] event.
    Completed,
    /// We received a [`PaymentFailed`] event, or the initial send in
    /// [`pay_invoice`] "failed outright".
    // TODO(max): Reject the payment of invoices which have timed out
    Failed,
}

impl OutboundInvoicePaymentV2 {
    /// Create a new outbound invoice payment.
    ///
    /// - `amount` is the total amount paid, excluding fees. May be greater than
    ///   the invoiced amount if the payer had to reach `htlc_minimum_msat`
    ///   limits.
    /// - `routing_fee` is the total Lightning routing fees paid, excluding
    ///   `first_hop_fee`.
    /// - `first_hop_fee` is the fee added to the first hop for the LSP.
    //
    // Event sources:
    // - `pay_invoice` API
    pub fn new(
        invoice: Invoice,
        kind: PaymentKind,
        amount: Amount,
        routing_fee: Amount,
        first_hop_fee: Amount,
        partner_fee: Option<PartnerFeeFields>,
        lud12_comment: Option<BoundedString>,
        personal_note: Option<BoundedString>,
        client_pk: Option<ClientPk>,
        opaque_metadata: Option<OpaqueMetadata>,
    ) -> anyhow::Result<PaymentWithMetadata<Self>> {
        kind.expect_rail(PaymentRail::Invoice)?;

        let message = lud12_comment.map(BoundedString::into_inner);
        let personal_note = personal_note.map(BoundedString::into_inner);

        let hash = invoice.payment_hash();
        let secret = invoice.payment_secret();
        let expires_at = invoice.saturating_expires_at();
        let oip = Self {
            hash,
            secret,
            preimage: None,
            kind,
            amount,
            routing_fee,
            first_hop_fee,
            partner_fee,
            status: OutboundInvoicePaymentStatus::Pending,
            failure: None,
            created_at: None,
            expires_at: Some(expires_at),
            finalized_at: None,
        };

        let (client_pk, nwc_client_pk) =
            PaymentMetadata::client_fields(client_pk);
        let metadata = PaymentMetadata {
            id: oip.id(),
            related_ids: HashSet::new(),
            address: None,
            invoice: Some(Arc::new(invoice)),
            offer: None,
            bolt12_invoice: None,
            client_pk,
            nwc_client_pk,
            payer_name: None,
            message,
            personal_note,
            opaque_metadata,
            priority: None,
            quantity: None,
            replacement_txid: None,
        };

        Ok(PaymentWithMetadata {
            payment: oip,
            metadata,
        })
    }

    /// The total fees paid or expected to be paid for this payment.
    #[inline]
    pub fn total_fees(&self) -> Amount {
        self.routing_fee + self.first_hop_fee
    }

    #[inline]
    pub fn id(&self) -> PaymentId {
        PaymentId::Lightning(self.hash)
    }

    #[inline]
    pub fn ldk_id(&self) -> lightning::ln::channelmanager::PaymentId {
        lightning::ln::channelmanager::PaymentId(self.hash.to_array())
    }

    /// Handle a [`PaymentSent`] event for this payment.
    ///
    /// ## Precondition
    ///
    /// - The payment must not be finalized (Completed | Failed).
    //
    // Event sources:
    // - `EventHandler` -> `Event::PaymentSent` (replayable)
    pub(crate) fn check_payment_sent(
        &self,
        hash: PaymentHash,
        preimage: PaymentPreimage,
        maybe_amount: Option<Amount>,
        fees_paid: Amount,
        latest_first_hop_fee: Option<Amount>,
    ) -> anyhow::Result<Self> {
        use OutboundInvoicePaymentStatus::*;

        ensure!(hash == self.hash, "Hashes don't match");

        let computed_hash = preimage.compute_hash();
        ensure!(hash == computed_hash, "Preimage doesn't correspond to hash");

        // Outbound invoices always get an in-flight entry when first sent, so
        // we usually expect `InFlightRetryState::latest_first_hop_fee` to be
        // `Some`. However, in-flight state is memory-only, so it can be lost.
        if latest_first_hop_fee.is_none() {
            // Just warn; inaccuracy is bounded by number of shards,
            // which is default <= 10, so <= 10 msat of inaccuracy.
            warn!(
                "In-flight state lost for sent outbound invoice \
                 payment ({}); keeping the estimated fee. Routing fee \
                 calculations will be affected.",
                PaymentId::Lightning(hash)
            );
        }

        // `est_amount` and `est_fee` can be different if we e.g.
        // retry with a different path or need to increase the amount
        // to meet `htlc_minimum_msat`.
        let est_amount = self.amount;
        let amount = maybe_amount.unwrap_or(est_amount);
        let est_fee = self.routing_fee + self.first_hop_fee;
        let first_hop_fee = latest_first_hop_fee.unwrap_or(self.first_hop_fee);
        let routing_fee = fees_paid.saturating_sub(first_hop_fee);
        if fees_paid != est_fee || amount != est_amount {
            info!(
                %hash,
                "route estimate/actual: amt={est_amount}/{amount} \
                 fee={est_fee}/{fees_paid}"
            );
        }

        let status = self.status;
        match self.status {
            Pending => (),
            Abandoning =>
                warn!("Attempted to abandon this OIP but it succeeded anyway"),
            Completed | Failed => {
                let id = PaymentId::Lightning(hash);
                unreachable!(
                    "caller ensures payment is not already finalized. \
                     {id} is already {status:?}"
                );
            }
        }

        let mut clone = self.clone();
        clone.preimage = Some(preimage);
        clone.amount = amount;
        clone.routing_fee = routing_fee;
        clone.first_hop_fee = first_hop_fee;
        clone.status = Completed;
        clone.finalized_at = Some(TimestampMs::now());

        Ok(clone)
    }

    /// Handle a [`PaymentFailed`] event for this payment.
    ///
    /// ## Precondition
    ///
    /// - The payment must not be finalized (Completed | Failed).
    //
    // Event sources:
    // - `EventHandler` -> `Event::PaymentFailed` (replayable)
    // - `pay_invoice` API
    pub(crate) fn check_payment_failed(
        &self,
        id: PaymentId,
        failure: LxOutboundPaymentFailure,
    ) -> anyhow::Result<Self> {
        use OutboundInvoicePaymentStatus::*;

        ensure!(
            matches!(id, PaymentId::Lightning(hash) if hash == self.hash),
            "Id doesn't match hash",
        );

        let status = self.status;
        match status {
            Pending | Abandoning => (),
            Completed | Failed => unreachable!(
                "caller ensures payment is not already finalized. \
                 {id} is already {status:?}"
            ),
        }

        let mut clone = self.clone();
        clone.status = Failed;
        clone.failure = Some(failure);
        clone.finalized_at = Some(TimestampMs::now());

        Ok(clone)
    }

    /// Checks whether this payment's invoice has expired. If so, and if the
    /// state transition to `Abandoning` is valid, returns a clone with the
    /// state transition applied.
    ///
    /// ## Precondition
    /// - The payment must not be finalized (Completed | Failed).
    //
    // Event sources:
    // - `PaymentsManager::spawn_payment_expiry_checker` task
    pub(crate) fn check_invoice_expiry(
        &self,
        now: TimestampMs,
    ) -> Result<Self, ExpireError> {
        use OutboundInvoicePaymentStatus::*;

        // If not expired yet, do nothing.
        let is_expired =
            self.expires_at.is_some_and(|expires_at| expires_at < now);
        if !is_expired {
            return Err(ExpireError::Ignore);
        }

        match self.status {
            Pending => (),
            // We may crash after persisting the payment but before the channel
            // manager persists. Don't persist anything new, but re-abandon the
            // payment.
            Abandoning => return Err(ExpireError::IgnoreAndAbandon),
            Completed | Failed => unreachable!(
                "caller ensures payment is not already finalized. \
                 {id} is already {status:?}",
                id = self.id(),
                status = self.status,
            ),
        }

        // Validation complete; invoice newly expired

        let mut clone = self.clone();
        clone.status = Abandoning;

        Ok(clone)
    }
}

// --- Outbound offer payments --- //

/// An outbound payment for a BOLT12 offer.
///
/// ## Relevant events
///
/// - [`pay_offer`] API
/// - [`PaymentFailed`] event
/// - [`PaymentSent`] event
/// - [`PaymentsManager::check_payment_expiries`] task
///
/// [`pay_offer`]: crate::command::pay_offer
/// [`PaymentsManager::check_payment_expiries`]: crate::payments::manager::PaymentsManager::check_payment_expiries
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct OutboundOfferPaymentV2 {
    /// The unique idempotency id for this payment.
    // compat: Renamed in node-v0.10.5
    #[serde(rename = "client_id", alias = "client_payment_id")]
    pub client_payment_id: ClientPaymentId,
    /// The payment hash encoded in the BOLT12 invoice.
    // compat: Before node-v0.10.11, LDK fetched the invoice, and this was set
    // only once `Completed`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hash: Option<PaymentHash>,
    /// The payment preimage, which serves as proof-of-payment.
    /// This field is populated iff. the status is `Completed`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preimage: Option<PaymentPreimage>,
    /// Unique identifier for the original offer.
    pub offer_id: OfferId,

    pub kind: PaymentKind,

    /// The amount sent in this payment excluding fees. May be greater than the
    /// intended value to meet htlc min. limits along the route.
    pub amount: Amount,

    /// The routing fees paid for this payment, excluding
    /// [`Self::first_hop_fee`]. If the payment hasn't completed yet, then this
    /// is just an estimate based on the preflight route.
    pub routing_fee: Amount,
    /// The amount added to this payment's first hop as an extra fee taken by
    /// our channel counterparty. Like [`Self::routing_fee`], this is only an
    /// estimate until the payment completes.
    // compat: Added in node-v0.10.11.
    #[serde(default = "zero_amount")]
    pub first_hop_fee: Amount,

    /// The current status of the payment.
    pub status: OutboundOfferPaymentStatus,

    /// For a failed payment, the reason why it failed.
    // Is part of the core type because (1) it's small and
    // (2) it contains information possibly of interest for later analysis.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure: Option<LxOutboundPaymentFailure>,

    /// When we initiated this payment.
    /// Set to `Some(...)` on first persist.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_at: Option<TimestampMs>,
    /// When the invoice or offer expires, whichever is first.
    // compat: Before node-v0.10.11, this was the offer's expiry, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<TimestampMs>,
    /// When this payment either `Completed` or `Failed`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finalized_at: Option<TimestampMs>,
}

#[derive(Copy, Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(test, derive(strum::VariantArray, Hash))]
pub enum OutboundOfferPaymentStatus {
    /// We initiated this payment with [`pay_offer`].
    Pending,
    /// The offer expired and we called [`ChannelManager::abandon_payment`],
    /// but we haven't yet received a [`PaymentFailed`] (or [`PaymentSent`])
    /// event to finalize the payment.
    Abandoning,
    /// We received a [`PaymentSent`] event.
    Completed,
    /// We received a [`PaymentFailed`] event, or the initial send in
    /// [`pay_offer`] "failed outright".
    Failed,
}

impl OutboundOfferPaymentV2 {
    /// Create a new outbound offer payment.
    ///
    /// - `amount` is the total amount paid, excluding fees. May be greater than
    ///   the invoiced amount if the payer had to reach `htlc_minimum_msat`
    ///   limits.
    /// - `routing_fee` is the total Lightning routing fees paid, excluding
    ///   `first_hop_fee`.
    /// - `first_hop_fee` is the fee added to the first hop for the LSP.
    //
    // Event sources:
    // - `pay_offer` API
    pub fn new(
        client_payment_id: ClientPaymentId,
        offer: Offer,
        invoice: Arc<Bolt12Invoice>,
        kind: PaymentKind,
        amount: Amount,
        quantity: Option<NonZeroU64>,
        routing_fee: Amount,
        first_hop_fee: Amount,
        payer_name: Option<String>,
        payer_note: Option<BoundedString>,
        personal_note: Option<BoundedString>,
        client_pk: Option<ClientPk>,
        opaque_metadata: Option<OpaqueMetadata>,
    ) -> anyhow::Result<PaymentWithMetadata<Self>> {
        kind.expect_rail(PaymentRail::Offer)?;

        let message = payer_note.map(BoundedString::into_inner);
        let personal_note = personal_note.map(BoundedString::into_inner);

        let offer_id = offer.id();
        let invoice_expires_at = invoice.saturating_expires_at();
        let expires_at = offer
            .expires_at()
            .map_or(invoice_expires_at, |at| at.min(invoice_expires_at));
        let oop = Self {
            client_payment_id,
            hash: Some(invoice.payment_hash()),
            preimage: None,
            offer_id,
            kind,
            amount,
            routing_fee,
            first_hop_fee,
            status: OutboundOfferPaymentStatus::Pending,
            failure: None,
            created_at: None,
            expires_at: Some(expires_at),
            finalized_at: None,
        };

        let (client_pk, nwc_client_pk) =
            PaymentMetadata::client_fields(client_pk);
        let metadata = PaymentMetadata {
            id: oop.id(),
            related_ids: HashSet::new(),
            address: None,
            invoice: None,
            offer: Some(Arc::new(offer)),
            bolt12_invoice: Some(invoice),
            client_pk,
            nwc_client_pk,
            payer_name,
            message,
            personal_note,
            opaque_metadata,
            priority: None,
            quantity,
            replacement_txid: None,
        };

        Ok(PaymentWithMetadata {
            payment: oop,
            metadata,
        })
    }

    /// The total fees paid or expected to be paid for this payment.
    #[inline]
    pub fn total_fees(&self) -> Amount {
        self.routing_fee + self.first_hop_fee
    }

    #[inline]
    pub fn id(&self) -> PaymentId {
        PaymentId::OfferSend(self.client_payment_id)
    }

    #[inline]
    pub fn ldk_id(&self) -> lightning::ln::channelmanager::PaymentId {
        lightning::ln::channelmanager::PaymentId(self.client_payment_id.0)
    }

    /// Handle a [`PaymentSent`] event for this payment.
    ///
    /// ## Precondition
    ///
    /// - The payment must not be finalized (Completed | Failed).
    //
    // Event sources:
    // - `EventHandler` -> `Event::PaymentSent` (replayable)
    pub(crate) fn check_payment_sent(
        &self,
        hash: PaymentHash,
        preimage: PaymentPreimage,
        maybe_amount: Option<Amount>,
        fees_paid: Amount,
        latest_first_hop_fee: Option<Amount>,
    ) -> anyhow::Result<Self> {
        use OutboundOfferPaymentStatus::*;

        let computed_hash = preimage.compute_hash();
        ensure!(hash == computed_hash, "Preimage doesn't correspond to hash");

        // In-flight state is memory-only, so it can be lost, which only
        // matters for a payment with a first-hop fee.
        if latest_first_hop_fee.is_none() && self.first_hop_fee != Amount::ZERO
        {
            warn!(
                "In-flight state lost for sent outbound offer payment ({}); \
                 keeping the estimated first-hop fee.",
                self.id(),
            );
        }

        let est_amount = self.amount;
        let est_fee = self.total_fees();
        // For offer payments, this is the authoritative amount
        let amount = maybe_amount.unwrap_or(est_amount);
        let first_hop_fee = latest_first_hop_fee.unwrap_or(self.first_hop_fee);
        let routing_fee = fees_paid.saturating_sub(first_hop_fee);
        if fees_paid != est_fee || amount != est_amount {
            info!(
                %hash,
                "route estimate/actual: amt={est_amount}/{amount} \
                 fee={est_fee}/{fees_paid}"
            );
        }

        let status = self.status;
        match self.status {
            Pending => (),
            Abandoning =>
                warn!("Attempted to abandon this OOP but it succeeded anyway"),
            Completed | Failed => unreachable!(
                "caller ensures payment is not already finalized. \
                 {} is already {status:?}",
                self.id(),
            ),
        }

        let mut clone = self.clone();
        clone.hash = Some(hash);
        clone.preimage = Some(preimage);
        clone.amount = amount;
        clone.routing_fee = routing_fee;
        clone.first_hop_fee = first_hop_fee;
        clone.status = Completed;
        clone.finalized_at = Some(TimestampMs::now());

        Ok(clone)
    }

    /// Handle a [`PaymentFailed`] event for this payment.
    ///
    /// ## Precondition
    ///
    /// - The payment must not be finalized (Completed | Failed).
    //
    // Event sources:
    // - `EventHandler` -> `Event::PaymentFailed` (replayable)
    // - `pay_offer` API
    pub(crate) fn check_payment_failed(
        &self,
        failure: LxOutboundPaymentFailure,
    ) -> anyhow::Result<Self> {
        use OutboundOfferPaymentStatus::*;

        let status = self.status;
        match status {
            Pending | Abandoning => (),
            Completed | Failed => unreachable!(
                "caller ensures payment is not already finalized. \
                 {} is already {status:?}",
                self.id(),
            ),
        }

        let mut clone = self.clone();
        clone.status = Failed;
        clone.failure = Some(failure);
        clone.finalized_at = Some(TimestampMs::now());

        Ok(clone)
    }

    /// Checks whether this payment's offer has expired. If so, and if the
    /// state transition to `Abandoning` is valid, returns a clone with the
    /// state transition applied.
    ///
    /// ## Precondition
    /// - The payment must not be finalized (Completed | Failed).
    //
    // Event sources:
    // - `PaymentsManager::spawn_payment_expiry_checker` task
    pub(crate) fn check_offer_expiry(
        &self,
        now: TimestampMs,
    ) -> Result<Self, ExpireError> {
        use OutboundOfferPaymentStatus::*;

        // If not expired yet, do nothing.
        let is_expired =
            self.expires_at.is_some_and(|expires_at| expires_at < now);
        if !is_expired {
            return Err(ExpireError::Ignore);
        }

        match self.status {
            Pending => (),
            // We may crash after persisting the payment but before the channel
            // manager persists. Don't persist anything new, but re-abandon the
            // payment.
            Abandoning => return Err(ExpireError::IgnoreAndAbandon),
            Completed | Failed => unreachable!(
                "caller ensures payment is not already finalized. \
                 {id} is already {status:?}",
                id = self.id(),
                status = self.status,
            ),
        }

        // Validation complete; offer newly expired

        let mut clone = self.clone();
        clone.status = Abandoning;

        Ok(clone)
    }
}

// --- Outbound spontaneous payments --- //

/// An outbound spontaneous (`keysend`) payment.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct OutboundSpontaneousPaymentV2 {
    /// The hash of this payment.
    pub hash: PaymentHash,
    /// The preimage used in this payment, which is generated by us, must match
    /// the hash of this payment, and which must be globally unique to ensure
    /// that intermediate nodes cannot steal funds.
    pub preimage: PaymentPreimage,

    pub kind: PaymentKind,

    /// The amount sent in this payment excluding fees.
    pub amount: Amount,
    /// The routing fees paid for this payment.
    pub routing_fee: Amount,

    /// The current status of the payment.
    pub status: OutboundSpontaneousPaymentStatus,

    /// When we initiated this payment.
    /// Set to `Some(...)` on first persist.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_at: Option<TimestampMs>,
    /// When this payment either `Completed` or `Failed`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finalized_at: Option<TimestampMs>,
}

#[derive(Copy, Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(test, derive(strum::VariantArray))]
pub enum OutboundSpontaneousPaymentStatus {
    /// We initiated the payment with `send_spontaneous_payment`.
    // TODO(max): Actually implement sending spontaneous payments
    Pending,
    /// We received a [`PaymentSent`] event.
    Completed,
    /// We received a [`PaymentFailed`] event.
    Failed,
}

impl OutboundSpontaneousPaymentV2 {
    #[inline]
    pub fn id(&self) -> PaymentId {
        PaymentId::Lightning(self.hash)
    }
}

// --- Outbound Payment Failure --- //

/// Contains a reason for why an outbound lightning payment failed.
///
/// Unfortunately, LDK's current error messages (via event handling) are not
/// particularly helpful -- all the useful info is emitted via the LDK logger.
/// But this is still better than just seeing "Failed failed" in the UI.
///
/// See: [`lightning::events::PaymentFailureReason`]
#[derive(Copy, Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(Arbitrary, strum::VariantArray))]
pub enum LxOutboundPaymentFailure {
    /// We exhausted all of our retry attempts.
    NoRetries,
    /// The intended recipient rejected our payment.
    Rejected,
    /// The user abandoned this payment via `ChannelManager::abandon_payment`.
    Abandoned,
    /// The payment expired while retrying.
    Expired,
    /// Failed to route the payment while retrying.
    NoRoute,
    /// The payment metadata is too large, causing us to exceed the maximum
    /// onion packet size.
    MetadataTooLarge,
    /// An invoice was received that required unknown features.
    UnknownFeatures,
    /// A BOLT 12 invoice was not received in time.
    InvoiceRequestExpired,
    /// The recipient rejected our BOLT 12 invoice request.
    InvoiceRequestRejected,
    /// Failed to find a reply route from the destination back to us.
    BlindedPathCreationFailed,
    /// Something about the BOLT12 offer was invalid.
    InvalidOffer,
    /// A retry's fees would exceed the paying client's budget.
    BudgetExceeded,
    /// API misuse error. Probably a bug in Lexe code.
    LexeErr,
    /// Any unrecognized variant we might deserialize. This variant is for
    /// forwards compatibility (old node reads new state).
    #[serde(other)]
    Unknown,
}

impl LxOutboundPaymentFailure {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::NoRetries => "no successful payment after all retry attempts",
            Self::Rejected => "the recipient rejected our payment",
            Self::Abandoned => "the payment was canceled",
            Self::Expired =>
                "the invoice expired before we could complete the payment",
            Self::NoRoute => "could not find usable route to send payment over",
            Self::MetadataTooLarge => "invalid payment metadata: too large",
            Self::UnknownFeatures => "invoice requires unknown features",
            Self::InvoiceRequestExpired =>
                "recipient did not respond with the invoice in time",
            Self::InvoiceRequestRejected =>
                "recipient rejected our invoice request",
            Self::BlindedPathCreationFailed =>
                "failed to find a reply route back to us",
            Self::InvalidOffer => "invalid offer",
            Self::BudgetExceeded =>
                "the payment would exceed the client's spending budget",
            Self::LexeErr => "probable bug in LEXE user node payment router",
            Self::Unknown => "unknown error, app is likely out-of-date",
        }
    }

    /// Returns `true` if this failure is permanent and should not be retried.
    pub fn is_permanent(&self) -> bool {
        match self {
            Self::Rejected => true,
            Self::Abandoned => true,
            Self::Expired => true,
            Self::InvoiceRequestExpired => true,
            Self::InvoiceRequestRejected => true,
            Self::MetadataTooLarge => true,
            Self::UnknownFeatures => true,
            Self::InvalidOffer => true,
            Self::BudgetExceeded => true,
            // LDK's `RetriesExhausted` maps here. Since we manage retries
            // with send_payment_with_route, we should continue retrying
            // if we have attempts remaining.
            Self::NoRetries => false,
            Self::NoRoute => false,
            Self::BlindedPathCreationFailed => false,
            Self::LexeErr => false,
            Self::Unknown => false,
        }
    }
}

impl From<PaymentFailureReason> for LxOutboundPaymentFailure {
    fn from(value: PaymentFailureReason) -> Self {
        use PaymentFailureReason::*;
        match value {
            RecipientRejected => Self::Rejected,
            UserAbandoned => Self::Abandoned,
            RetriesExhausted => Self::NoRetries,
            PaymentExpired => Self::Expired,
            RouteNotFound => Self::NoRoute,
            UnexpectedError => Self::LexeErr,
            UnknownRequiredFeatures => Self::UnknownFeatures,
            InvoiceRequestExpired => Self::InvoiceRequestExpired,
            InvoiceRequestRejected => Self::InvoiceRequestRejected,
            BlindedPathCreationFailed => Self::BlindedPathCreationFailed,
        }
    }
}

#[cfg(test)]
pub(crate) mod arbitrary_impl {
    use lexe_api::types::{
        invoice::arbitrary_impl::InvoiceParams, payments::PaymentPreimage,
    };
    use lexe_common::test_utils::arbitrary;
    use proptest::{
        arbitrary::{Arbitrary, any, any_with},
        option,
        strategy::{BoxedStrategy, Strategy},
    };

    use super::*;

    #[derive(Default)]
    pub struct OipParamsV2 {
        /// Whether to override the payment preimage to this value.
        pub payment_preimage: Option<PaymentPreimage>,
        /// Whether to only generate pending payments.
        pub pending_only: bool,
    }

    impl Arbitrary for OutboundInvoicePaymentV2 {
        type Parameters = OipParamsV2;
        type Strategy = BoxedStrategy<Self>;

        fn arbitrary_with(args: Self::Parameters) -> Self::Strategy {
            let pending_only = args.pending_only;
            let status = any_with::<OutboundInvoicePaymentStatus>(pending_only);
            let preimage = any::<PaymentPreimage>().prop_map(move |preimage| {
                args.payment_preimage.unwrap_or(preimage)
            });
            let preimage_invoice = preimage.prop_ind_flat_map2(|preimage| {
                any_with::<Invoice>(InvoiceParams {
                    payment_preimage: Some(preimage),
                })
            });
            let kind = PaymentRail::Invoice.any_child_kind();

            let amount = any::<Amount>();
            let routing_fee = any::<Amount>();
            let first_hop_fee = any::<Amount>();
            let partner_fee = option::of(any::<PartnerFeeFields>());
            let failure = any::<LxOutboundPaymentFailure>();
            let maybe_created_at = any::<Option<TimestampMs>>();
            let created_at_fallback = any::<TimestampMs>();
            let finalized_after = arbitrary::any_duration();

            let gen_oip = move |(
                status,
                preimage_invoice,
                kind,
                amount,
                routing_fee,
                first_hop_fee,
                partner_fee,
                failure_val,
                maybe_created_at,
                created_at_fallback,
                finalized_after,
            )| {
                use OutboundInvoicePaymentStatus::*;
                let (preimage, invoice): (PaymentPreimage, Invoice) =
                    preimage_invoice;
                let preimage = (status == Completed).then_some(preimage);
                let hash = invoice.payment_hash();
                let secret = invoice.payment_secret();
                let expires_at = invoice.saturating_expires_at();
                let failure = (status == Failed).then_some(failure_val);

                // If finalized, ensure created_at and finalized_at are set
                let maybe_created_at: Option<TimestampMs> = maybe_created_at;
                let created_at = matches!(status, Completed | Failed)
                    .then(|| maybe_created_at.unwrap_or(created_at_fallback));

                let finalized_at = if pending_only {
                    None
                } else {
                    created_at
                        .map(|ts| ts.saturating_add(finalized_after))
                        .filter(|_| matches!(status, Completed | Failed))
                };

                OutboundInvoicePaymentV2 {
                    hash,
                    secret,
                    preimage,
                    kind,
                    amount,
                    routing_fee,
                    first_hop_fee,
                    partner_fee,
                    status,
                    failure,
                    created_at,
                    expires_at: Some(expires_at),
                    finalized_at,
                }
            };

            (
                status,
                preimage_invoice,
                kind,
                amount,
                routing_fee,
                first_hop_fee,
                partner_fee,
                failure,
                maybe_created_at,
                created_at_fallback,
                finalized_after,
            )
                .prop_map(gen_oip)
                .boxed()
        }
    }

    impl Arbitrary for OutboundInvoicePaymentStatus {
        // pending_only: whether to only generate pending payments.
        type Parameters = bool;
        type Strategy = BoxedStrategy<Self>;

        fn arbitrary_with(pending_only: Self::Parameters) -> Self::Strategy {
            use proptest::{prelude::Just, prop_oneof};
            use strum::VariantArray;

            if pending_only {
                prop_oneof![
                    Just(OutboundInvoicePaymentStatus::Pending),
                    Just(OutboundInvoicePaymentStatus::Abandoning),
                ]
                .boxed()
            } else {
                proptest::sample::select(OutboundInvoicePaymentStatus::VARIANTS)
                    .boxed()
            }
        }
    }

    impl Arbitrary for OutboundOfferPaymentV2 {
        // pending_only: whether to only generate pending payments.
        type Parameters = bool;
        type Strategy = BoxedStrategy<Self>;

        fn arbitrary_with(pending_only: Self::Parameters) -> Self::Strategy {
            let status = any_with::<OutboundOfferPaymentStatus>(pending_only);
            let client_payment_id = any::<ClientPaymentId>();
            let preimage = any::<PaymentPreimage>();
            let offer_id = any::<OfferId>();
            let kind = PaymentRail::Offer.any_child_kind();

            let amount = any::<Amount>();
            // Proptest tuples have at most 12 elements, so group the fee
            // fields.
            let fees = (any::<Amount>(), any::<Amount>());
            let failure = any::<LxOutboundPaymentFailure>();
            let maybe_created_at = any::<Option<TimestampMs>>();
            let created_at_fallback = any::<TimestampMs>();
            let expires_at = any::<Option<TimestampMs>>();
            let finalized_after = arbitrary::any_duration();

            let gen_oop = move |(
                status,
                client_payment_id,
                preimage,
                offer_id,
                kind,
                amount,
                (routing_fee, first_hop_fee),
                failure,
                maybe_created_at,
                created_at_fallback,
                expires_at,
                finalized_after,
            )| {
                use OutboundOfferPaymentStatus::*;
                let preimage: PaymentPreimage = preimage;
                let hash = matches!(status, Completed | Failed)
                    .then_some(preimage.compute_hash());
                let preimage = (status == Completed).then_some(preimage);
                let failure = (status == Failed).then_some(failure);

                // If finalized, ensure created_at and finalized_at are set
                let maybe_created_at: Option<TimestampMs> = maybe_created_at;
                let created_at = matches!(status, Completed | Failed)
                    .then(|| maybe_created_at.unwrap_or(created_at_fallback));

                let finalized_at = if pending_only {
                    None
                } else {
                    created_at
                        .map(|ts| ts.saturating_add(finalized_after))
                        .filter(|_| matches!(status, Completed | Failed))
                };

                OutboundOfferPaymentV2 {
                    client_payment_id,
                    hash,
                    preimage,
                    offer_id,
                    kind,
                    amount,
                    routing_fee,
                    first_hop_fee,
                    status,
                    failure,
                    created_at,
                    expires_at,
                    finalized_at,
                }
            };

            (
                status,
                client_payment_id,
                preimage,
                offer_id,
                kind,
                amount,
                fees,
                failure,
                maybe_created_at,
                created_at_fallback,
                expires_at,
                finalized_after,
            )
                .prop_map(gen_oop)
                .boxed()
        }
    }

    impl Arbitrary for OutboundOfferPaymentStatus {
        // pending_only: whether to only generate pending payments.
        type Parameters = bool;
        type Strategy = BoxedStrategy<Self>;

        fn arbitrary_with(pending_only: Self::Parameters) -> Self::Strategy {
            use proptest::{prelude::Just, prop_oneof};
            use strum::VariantArray;

            if pending_only {
                prop_oneof![
                    Just(OutboundOfferPaymentStatus::Pending),
                    Just(OutboundOfferPaymentStatus::Abandoning),
                ]
                .boxed()
            } else {
                proptest::sample::select(OutboundOfferPaymentStatus::VARIANTS)
                    .boxed()
            }
        }
    }

    impl Arbitrary for OutboundSpontaneousPaymentV2 {
        // pending_only: whether to only generate pending payments.
        type Parameters = bool;
        type Strategy = BoxedStrategy<Self>;

        fn arbitrary_with(pending_only: Self::Parameters) -> Self::Strategy {
            let status =
                any_with::<OutboundSpontaneousPaymentStatus>(pending_only);
            let preimage = any::<PaymentPreimage>();
            let kind = PaymentRail::Spontaneous.any_child_kind();
            let amount = any::<Amount>();
            let routing_fee = any::<Amount>();
            let maybe_created_at = any::<Option<TimestampMs>>();
            let created_at_fallback = any::<TimestampMs>();
            let finalized_after = arbitrary::any_duration();

            let gen_osp = move |(
                status,
                preimage,
                kind,
                amount,
                routing_fee,
                maybe_created_at,
                created_at_fallback,
                finalized_after,
            )| {
                use OutboundSpontaneousPaymentStatus::*;

                let preimage: PaymentPreimage = preimage; // provides type hint
                let hash = preimage.compute_hash();

                // If finalized, ensure created_at and finalized_at are set
                let maybe_created_at: Option<TimestampMs> = maybe_created_at;
                let created_at = matches!(status, Completed | Failed)
                    .then(|| maybe_created_at.unwrap_or(created_at_fallback));

                let finalized_at = if pending_only {
                    None
                } else {
                    created_at
                        .map(|ts| ts.saturating_add(finalized_after))
                        .filter(|_| matches!(status, Completed | Failed))
                };

                OutboundSpontaneousPaymentV2 {
                    hash,
                    preimage,
                    kind,
                    amount,
                    routing_fee,
                    status,
                    created_at,
                    finalized_at,
                }
            };

            (
                status,
                preimage,
                kind,
                amount,
                routing_fee,
                maybe_created_at,
                created_at_fallback,
                finalized_after,
            )
                .prop_map(gen_osp)
                .boxed()
        }
    }

    impl Arbitrary for OutboundSpontaneousPaymentStatus {
        // pending_only: whether to only generate pending payments.
        type Parameters = bool;
        type Strategy = BoxedStrategy<Self>;

        fn arbitrary_with(pending_only: Self::Parameters) -> Self::Strategy {
            use proptest::prelude::Just;
            use strum::VariantArray;

            if pending_only {
                Just(OutboundSpontaneousPaymentStatus::Pending).boxed()
            } else {
                proptest::sample::select(
                    OutboundSpontaneousPaymentStatus::VARIANTS,
                )
                .boxed()
            }
        }
    }
}

#[cfg(test)]
mod test {
    use lexe_common::test_utils::roundtrip::json_unit_enum_backwards_compat;

    use super::*;

    #[test]
    fn status_json_backward_compat() {
        let expected_ser = r#"["pending","abandoning","completed","failed"]"#;
        json_unit_enum_backwards_compat::<OutboundInvoicePaymentStatus>(
            expected_ser,
        );

        let expected_ser = r#"["pending","abandoning","completed","failed"]"#;
        json_unit_enum_backwards_compat::<OutboundOfferPaymentStatus>(
            expected_ser,
        );

        let expected_ser = r#"["pending","completed","failed"]"#;
        json_unit_enum_backwards_compat::<OutboundSpontaneousPaymentStatus>(
            expected_ser,
        );
    }

    #[test]
    fn lx_outbound_payment_failure_json_backwards_compat() {
        let expected_ser = r#"["NoRetries","Rejected","Abandoned","Expired","NoRoute","MetadataTooLarge","UnknownFeatures","InvoiceRequestExpired","InvoiceRequestRejected","BlindedPathCreationFailed","InvalidOffer","BudgetExceeded","LexeErr","Unknown"]"#;
        json_unit_enum_backwards_compat::<LxOutboundPaymentFailure>(
            expected_ser,
        );
    }

    // Old nodes will deserialize unrecognized failure variants as `Unknown`
    #[test]
    fn lx_outbound_payment_failure_json_forward_compat() {
        let s = "\"SomeNewVariant\"";
        let expected_de = LxOutboundPaymentFailure::Unknown;
        let actual_de =
            serde_json::from_str::<LxOutboundPaymentFailure>(s).unwrap();
        assert_eq!(actual_de, expected_de);
    }
}
