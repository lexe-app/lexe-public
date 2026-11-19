//! Lexe SDK payment types.

use std::sync::Arc;

use bitcoin::address::NetworkUnchecked;
use lexe_api::types::{invoice::Invoice, payments::BasicPaymentV2};
use lexe_common::{
    ln::{amount::Amount, hashes::Txid, priority::ConfirmationPriority},
    ppm::Ppm,
    time::TimestampMs,
};
use serde::{Deserialize, Serialize};

use crate::{
    types::auth::UserPk,
    util::{NostrPk, ed25519},
};

/// Re-exports that are part of the SDK's public API.
/// Wrapped in a module so `rustfmt` doesn't merge them with regular imports.
mod reexports {
    pub use lexe_api::types::payments::{
        ClientPaymentId, LnClaimId, OfferId, OpaqueMetadata,
        PaymentCreatedIndex, PaymentDirection, PaymentHash, PaymentId,
        PaymentKind, PaymentPreimage, PaymentRail, PaymentSecret,
        PaymentStatus, PaymentUpdatedIndex,
    };
}
pub use reexports::*;

/// Information about a payment.
#[derive(Clone, Serialize, Deserialize)]
pub struct Payment {
    /// The payment's index: its id prefixed with `created_at`.
    ///
    /// Prefer to use this as the primary identifier for the payment, as you
    /// can degenerate it into a `String` while retaining timestamp-based
    /// lexicographic sorting for free. e.g. use `BTreeMap<String, Payment>` or
    /// `BTreeMap<PaymentCreatedIndex, Payment>`.
    ///
    /// See [`PaymentCreatedIndex`] for more details.
    pub index: PaymentCreatedIndex,

    /// The technical 'rail' used to fulfill a payment:
    /// 'onchain', 'invoice', 'offer', 'spontaneous', 'waived_fee', etc.
    pub rail: PaymentRail,

    /// Application-level payment kind.
    pub kind: PaymentKind,

    /// The payment direction: `"inbound"`, `"outbound"`, or `"info"`.
    pub direction: PaymentDirection,

    /// (Lightning payments only) The payment hash.
    pub hash: Option<PaymentHash>,

    /// (Lightning payments only) The payment preimage. Serves as
    /// proof-of-payment for outbound payments. For inbound payments, only
    /// populated if the payment succeeded.
    pub preimage: Option<PaymentPreimage>,

    /// (Offer payments only) The id of the BOLT12 offer used in this payment.
    pub offer_id: Option<OfferId>,

    /// (Onchain payments only) The hex-encoded Bitcoin txid.
    pub txid: Option<Txid>,

    /// The amount of this payment.
    ///
    /// - If this is a completed inbound invoice payment, this is the amount we
    ///   received.
    /// - If this is a pending or failed inbound inbound invoice payment, this
    ///   is the amount encoded in our invoice, which may be null.
    /// - For all other payment types, an amount is always included.
    pub amount: Option<Amount>,

    /// The fees for this payment.
    ///
    /// - If `partner_pk` is set, this means that the partner, not Lexe,
    ///   determined the fee for this payment.
    pub fees: Amount,

    /// The partner's user_pk, if the fees for this payment were set by a Lexe
    /// partner, instead of using Lexe's default fees.
    pub partner_pk: Option<UserPk>,

    /// The proportional fee set by the partner.
    pub partner_prop_fee: Option<Ppm>,

    /// The base fee set by the partner.
    pub partner_base_fee: Option<Amount>,

    /// The status of this payment: ["pending", "completed", "failed"].
    pub status: PaymentStatus,

    /// The payment status as a human-readable message. These strings are
    /// customized per payment type, e.g. "invoice generated", "timed out"
    pub status_msg: String,

    /// (Onchain only) The address we sent to or received on.
    pub address: Option<Arc<bitcoin::Address<NetworkUnchecked>>>,

    /// (Invoice payments only) The BOLT 11 invoice used in this payment.
    pub invoice: Option<Arc<Invoice>>,

    /* TODO(max): Expose offer once we have out-of-line Offer storage.
    /// (Outbound offer payments only) The BOLT 12 offer used in this payment.
    /// Until we store offers out-of-line, this is not yet available for
    /// inbound offer payments.
    pub offer: Option<Arc<Offer>>,
    */
    /// The on-chain transaction, if there is one.
    /// Always [`Some`] for on-chain sends and receives.
    pub tx: Option<Arc<bitcoin::Transaction>>,

    /// The public key of the Lexe SDK client which created this payment.
    /// (Inbound offer payments aren't tracked yet.) [`None`] means root seed
    /// authentication or an NWC client was used, or the client was never
    /// recorded.
    pub client_pk: Option<ed25519::PublicKey>,

    /// The public key of the NWC client which created this payment. Never set
    /// together with `client_pk`.
    pub nwc_client_pk: Option<NostrPk>,

    /// (Offer payments only) The payer's self-reported human-readable name.
    pub payer_name: Option<String>,

    /// (Offer payments, LNURL-pay invoices) A payer-provided note for this
    /// payment.
    pub message: Option<String>,

    /// An optional personal note which a user can attach to any payment.
    /// A personal note can always be added or modified when a payment already
    /// exists, but this may not always be possible at creation time.
    pub personal_note: Option<String>,

    /// Opaque JSON attached when this payment was created, e.g. via
    /// [`PayInvoiceRequest::metadata`], returned as-is.
    ///
    /// [`PayInvoiceRequest::metadata`]: crate::types::command::PayInvoiceRequest::metadata
    pub metadata: Option<OpaqueMetadata>,

    /// (Onchain send only) The confirmation priority used for this payment.
    pub priority: Option<ConfirmationPriority>,

    /* TODO(max): Expose replacement_txid once someone cares about it.
    /// (Onchain payments only) The hex-encoded txid of the transaction that
    /// replaced this on-chain payment, if one exists.
    pub replacement_txid: Option<Txid>,
    */
    /// The invoice or offer expiry time.
    /// `None` otherwise, or if the timestamp overflows.
    pub expires_at: Option<TimestampMs>,

    /// If this payment is finalized, meaning it is "completed" or "failed",
    /// this is the time it was finalized, in milliseconds since the UNIX
    /// epoch.
    pub finalized_at: Option<TimestampMs>,

    /// When this payment was created.
    pub created_at: TimestampMs,

    /// When this payment was last updated.
    pub updated_at: TimestampMs,
}

/// Sort order for listing results.
#[derive(Copy, Clone, Debug, Serialize, Deserialize)]
pub enum Order {
    /// Ascending order (oldest first).
    #[serde(rename = "asc")]
    Asc,
    /// Descending order (newest first).
    #[serde(rename = "desc")]
    Desc,
}

/// Filter for listing payments.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum PaymentFilter {
    /// Include all payments.
    #[serde(rename = "all")]
    All,
    /// Include only pending payments.
    #[serde(rename = "pending")]
    Pending,
    /// Include only completed payments.
    #[serde(rename = "completed")]
    Completed,
    /// Include only failed payments.
    #[serde(rename = "failed")]
    Failed,
    /// Include only finalized payments (completed or failed).
    #[serde(rename = "finalized")]
    Finalized,
}

impl Payment {
    /// This payment's `updated_at` index.
    pub fn updated_index(&self) -> PaymentUpdatedIndex {
        PaymentUpdatedIndex {
            updated_at: self.updated_at,
            id: self.index.id,
        }
    }
}

impl From<BasicPaymentV2> for Payment {
    fn from(p: BasicPaymentV2) -> Self {
        let BasicPaymentV2 {
            id,
            related_ids: _,
            kind,
            direction,
            hash,
            preimage,
            offer_id,
            txid,
            amount,
            fee,
            partner_pk,
            partner_prop_fee,
            partner_base_fee,
            status,
            status_str,
            address,
            invoice,
            offer: _,
            tx,
            client_pk,
            nwc_client_pk,
            payer_name,
            message,
            personal_note,
            metadata,
            priority,
            quantity: _,
            replacement_txid: _,
            expires_at,
            finalized_at,
            created_at,
            updated_at,
        } = p;

        let index = PaymentCreatedIndex { created_at, id };

        Self {
            index,
            rail: kind.rail(),
            kind,
            direction,
            hash,
            preimage,
            offer_id,
            txid,
            amount,
            fees: fee,
            partner_pk: partner_pk.map(UserPk::from_unstable),
            partner_prop_fee,
            partner_base_fee,
            status,
            status_msg: status_str,
            address,
            invoice,
            tx,
            client_pk,
            nwc_client_pk,
            payer_name,
            message,
            personal_note,
            metadata,
            priority,
            expires_at,
            finalized_at,
            created_at,
            updated_at,
        }
    }
}
