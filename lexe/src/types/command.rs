//! Lexe SDK API request and response types.

use std::{
    borrow::Cow,
    collections::{BTreeSet, HashMap},
    num::NonZeroU8,
    str::FromStr,
    time::Duration,
};

use anyhow::{Context, anyhow, bail, ensure};
use bitcoin::address::NetworkUnchecked;
use chrono::Local;
use lexe_api::{
    budget::models::{BudgetCurrency, BudgetParams, UpdateBudgetParams},
    models::command,
    revocable_clients,
    revocable_clients::scopes::{self, ClientPermissions},
    types::{
        bounded_string::BoundedString,
        invoice::{DescriptionHash, Invoice},
        lnurl::LnurlPayRequest,
        payments::{
            ClientPaymentId, PaymentCreatedIndex, PaymentHash, PaymentId,
            PaymentKind, PaymentSecret, PaymentUpdatedIndex,
            deserialize_optional_metadata,
        },
    },
};
use lexe_common::{
    api::fiat_rates::IsoCurrencyCode,
    constants::{self, timeout::user_node_run_api::pay},
    ln::{amount::Amount, channel::LxChannelDetails},
    ppm::Ppm,
    time::TimestampMs,
};
use lexe_payment_uri::{ClaimMethod, LnurlWithdrawRequest, PaymentMethod};
use lexe_std::const_assert_usize_eq;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::{
    types::{
        auth::{ClientCredentials, Measurement, NodePk, Scope, UserPk},
        bitcoin::{
            ChannelId, ConfirmationPriority, Offer, OutPoint, PayerProof,
            UserChannelId,
        },
        payment::{OpaqueMetadata, Payment},
    },
    util::{ByteArray, ed25519},
};

/// Re-exports that are part of the SDK's public API.
/// Wrapped in a module so `rustfmt` doesn't merge them with regular imports.
mod reexports {
    pub use lexe_api::{
        budget::models::BudgetResetInterval,
        models::command::{AutoWithdrawDestination, PayerProofDisclosures},
    };
}
pub use reexports::*;

// --- Node management --- //

/// Information about a Lexe node.
// Simple version of `lexe_api::models::command::NodeInfo`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NodeInfo {
    /// The node's current semver version, e.g. `0.6.9`.
    pub version: semver::Version,
    /// The hex-encoded SGX 'measurement' of the current node.
    /// The measurement is the hash of the enclave binary.
    pub measurement: Measurement,
    /// The hex-encoded ed25519 user public key used to identify a Lexe user.
    /// The user keypair is derived from the root seed.
    pub user_pk: UserPk,
    /// The hex-encoded secp256k1 Lightning node public key; the `node_id`.
    pub node_pk: NodePk,

    /// The sum of our `lightning_balance` and our `onchain_balance`.
    pub balance: Amount,

    /// Total Lightning balance, summed over all of our channels.
    pub lightning_balance: Amount,
    /// An estimated upper bound on how much of our Lightning balance
    /// we can send to most recipients on the Lightning Network, accounting for
    /// Lightning limits such as our channel reserve, pending HTLCs, fees, etc.
    /// You should usually be able to spend this amount.
    // User-facing name for `LightningBalance::sendable`
    pub lightning_sendable_balance: Amount,
    /// A hard upper bound on how much of our Lightning balance can be spent
    /// right now. This is always >= `lightning_sendable_balance`.
    /// Generally it is only possible to spend exactly this amount if the
    /// recipient is a Lexe user.
    // User-facing name for `LightningBalance::max_sendable`
    pub lightning_max_sendable_balance: Amount,

    /// Total on-chain balance, including unconfirmed funds.
    // `OnchainBalance::total`
    pub onchain_balance: Amount,
    /// Trusted on-chain balance, including only confirmed funds and
    /// unconfirmed outputs originating from our own wallet.
    // Equivalent to BDK's `trusted_spendable`, but with a better name.
    pub onchain_trusted_balance: Amount,

    /// The total number of Lightning channels.
    pub num_channels: usize,
    /// The number of channels which are currently usable, i.e. `channel_ready`
    /// messages have been exchanged and the channel peer is online.
    /// Is always less than or equal to `num_channels`.
    pub num_usable_channels: usize,
}

impl From<command::NodeInfo> for NodeInfo {
    fn from(info: command::NodeInfo) -> Self {
        let lightning_balance = info.lightning_balance.total();
        let onchain_balance = Amount::try_from(info.onchain_balance.total())
            .expect("We're unreasonably rich!");
        let onchain_trusted_balance =
            Amount::try_from(info.onchain_balance.trusted_spendable())
                .expect("We're unreasonably rich!");
        let balance = lightning_balance.saturating_add(onchain_balance);

        Self {
            version: info.version,
            measurement: Measurement::from_unstable(info.measurement),
            user_pk: UserPk::from_unstable(info.user_pk),
            node_pk: NodePk::from_unstable(info.node_pk),

            balance,

            lightning_balance,
            lightning_sendable_balance: info.lightning_balance.sendable,
            lightning_max_sendable_balance: info.lightning_balance.max_sendable,
            onchain_balance,
            onchain_trusted_balance,
            num_channels: info.num_channels,
            num_usable_channels: info.num_usable_channels,
        }
    }
}

// --- Paying and receiving Bitcoin --- //

/// A request to analyze the contents of a Bitcoin or Lightning payment string.
/// Reveals all payment methods encoded in the string, and gives payment-related
/// details on each. See [`PayableDetails`] for more info.
#[derive(Serialize, Deserialize)]
pub struct AnalyzeRequest {
    /// The Bitcoin or Lightning payment string to analyze.
    pub payment_string: String,
}

/// The response to a string analysis request.
pub struct AnalyzeResponse {
    /// The valid payment routes encoded in the analyzed string, ordered
    /// by most recommended payment route first, and least recommended payment
    /// route last.
    ///
    /// "Payable" indicates an outbound payment flow.
    pub payables: Vec<PayableDetails>,

    /// The valid claim routes encoded in the analyzed string.
    ///
    /// "Claimable" indicates an inbound payment flow.
    pub claimables: Vec<ClaimableDetails>,
}

/// Describes basic information for a payable string.
pub struct PayableDetails {
    /// The payable string encoding the payment method.
    pub payable: String,
    /// The deserialized payment method.
    pub method: PaymentMethod,

    /// The description encoded in the `payable`, if any.
    pub description: Option<String>,

    /// The amount that should be paid to the `payable`; if `None`, the payer
    /// should specify an amount to pay.
    ///
    /// This will be `None` if `min_amount` or `max_amount` are specified.
    pub amount: Option<Amount>,
    /// The minimum amount that can be paid to the `payable`.
    ///
    /// This will be `None` if `amount` is specified.
    pub min_amount: Option<Amount>,
    /// The maximum amount that can be paid to the `payable`.
    ///
    /// This will be `None` if `amount` is specified.
    pub max_amount: Option<Amount>,

    /// The payable expiration time, in milliseconds since the UNIX epoch.
    pub expires_at: Option<TimestampMs>,
}

/// Describes basic information for a claimable string.
pub struct ClaimableDetails {
    /// The claimable string encoding the claim method.
    pub claimable: String,
    /// The deserialized claim method.
    pub method: ClaimMethod,

    /// The description encoded in the `claimable`, if any.
    pub description: Option<String>,

    // /// The amount that should be received from the `claimable`; if `None`,
    // /// the claimer should specify an amount to claim.
    // ///
    // /// This will be `None` if `min_amount` or `max_amount` are specified.
    // pub amount: Option<Amount>,
    ///
    /// The minimum amount that can be received from the `claimable`.
    ///
    /// This will be `None` if `amount` is specified.
    pub min_amount: Option<Amount>,
    /// The maximum amount that can be received from the `claimable`.
    ///
    /// This will be `None` if `amount` is specified.
    pub max_amount: Option<Amount>,
    //
    // /// The claimable expiration time, in milliseconds since the UNIX epoch.
    // pub expires_at: Option<TimestampMs>,
}

/// A catch-all request to pay a Bitcoin or Lightning payment string.
///
/// The following encodings are supported:
///   - BIP 321 URI: `bitcoin:bc1...`
///   - Lightning URI: `lightning:ln...`
///   - BOLT 11 invoice: `lnbc1...`
///   - BOLT 12 offer: `lno1...`
///   - Onchain bitcoin address: `bc1...`
///   - Human Bitcoin Address: `₿username@lexe.app`
///   - Lightning Address: `username@lexe.app`
///   - LNURL: `lnurl1...` or `lnurlp://domain.com/path`
///   - Lexe link: `https://lexe.app/pay?to=...` or `lexe:...`
///
/// See [`PaymentMethod`] for more details on supported payment methods.
///
/// If there exist multiple encoded payment methods, the best recommended
/// payment method will be chosen.
#[derive(Serialize, Deserialize)]
pub struct PayRequest {
    /// The string we will pay.
    pub payable: String,

    /// The amount we will attempt to pay.
    /// If the payable specifies an amount, this field is optional.
    pub amount: Option<Amount>,

    /// An optional message to send to the recipient, supported if sending to:
    ///
    /// - BOLT 12 offers
    /// - Human Bitcoin Addresses which point to an offer
    /// - LNURL recipients whose wallets accept LUD-12 comments
    /// - Lightning Addresses to a wallet that accepts LUD-12 comments
    ///
    /// If the payable doesn't support messages, this will be ignored.
    ///
    /// If provided, it must be non-empty and no longer than 200 chars / 512
    /// UTF-8 bytes.
    pub message: Option<String>,

    /// An optional personal note for this payment.
    ///
    /// The receiver will not see this note.
    ///
    /// If provided, it must be non-empty and no longer than 200 chars /
    /// 512 UTF-8 bytes.
    pub personal_note: Option<String>,

    /// Optional opaque JSON to store with this payment, returned as-is in
    /// [`Payment::metadata`]. The receiver will not see it.
    ///
    /// Must be at most 4096 bytes.
    #[serde(default, deserialize_with = "deserialize_optional_metadata")]
    pub metadata: Option<OpaqueMetadata>,

    /// The most this payment may pay in total fees, as reported in the
    /// payment's `fees`. The payment fails if it can't be sent within this
    /// limit.
    ///
    /// If `None`, Lightning payments limit routing fees to 100 sats + 1% of
    /// the amount, and on-chain payments have no limit.
    pub fee_limit: Option<Amount>,
}

/// A request to create a BOLT 11 invoice.
#[derive(Default, Serialize, Deserialize)]
pub struct CreateInvoiceRequest {
    /// The expiration duration, in seconds, to encode into the invoice.
    /// If no duration is provided, the expiration defaults to 86400
    /// (1 day).
    ///
    /// Maximum: 604800 (1 week)
    pub expiration_secs: Option<u32>,

    /// Optionally include an amount to encode into the invoice.
    /// If no amount is provided, the payer will specify how much to pay.
    pub amount: Option<Amount>,

    /// The description to be encoded into the invoice.
    /// The payer will see this description when they scan the invoice.
    ///
    /// Only one of `description` or `description_hash` can be set.
    //
    // If both this and `description_hash` are `None`, the invoice's
    // description is the empty string (""), as BOLT11 requires one of the two.
    pub description: Option<String>,

    /// A SHA-256 hash to encode as the invoice's description hash (BOLT11
    /// `h` tag). Some protocols require the invoice to commit to a payload
    /// this way, e.g. LNURL-pay (LUD-06), Nostr zaps (NIP-57), and x402.
    ///
    /// Only one of `description` or `description_hash` can be set.
    pub description_hash: Option<DescriptionHash>,

    /// An optional personal note for this invoice.
    ///
    /// The payer will not see this note.
    ///
    /// If provided, it must be non-empty and no longer than 200 chars /
    /// 512 UTF-8 bytes.
    // Added in `node-v0.9.10`
    pub personal_note: Option<String>,

    /// The partner's user_pk, if the partner is setting the fee for this
    /// payment instead of using Lexe's default fees.
    ///
    /// This must be set in order for `partner_prop_fee` and `partner_base_fee`
    /// to take effect.
    ///
    /// The total fee (`partner_base_fee + partner_prop_fee * amount`) must be
    /// at least 0.5% (5000 ppm) and less than 50% (500,000 ppm) of the payment
    /// amount.
    // Added in `node-v0.9.6`
    pub partner_pk: Option<UserPk>,

    /// The partner-chosen proportional fee to charge on this payment.
    /// If `partner_pk` is set, this must be set to [`Some`].
    // Added in `node-v0.9.6`
    pub partner_prop_fee: Option<Ppm>,

    /// The partner-chosen base fee to charge on this payment.
    ///
    /// If this is set, the invoice `amount` must also be set.
    // Added in `node-v0.9.6`
    pub partner_base_fee: Option<Amount>,

    /// Optional opaque JSON to store with this payment, returned as-is in
    /// [`Payment::metadata`]. The payer will not see it.
    ///
    /// Must be at most 4096 bytes.
    #[serde(default, deserialize_with = "deserialize_optional_metadata")]
    pub metadata: Option<OpaqueMetadata>,
}

/// The response to a BOLT 11 invoice request.
#[derive(Serialize, Deserialize)]
pub struct CreateInvoiceResponse {
    /// The index of this inbound invoice payment.
    pub index: PaymentCreatedIndex,
    /// The BOLT 11 invoice.
    pub invoice: Invoice,
    /// The description encoded in the invoice, if one was provided.
    pub description: Option<String>,
    /// The description hash encoded in the invoice, if one was provided.
    pub description_hash: Option<DescriptionHash>,
    /// The amount encoded in the invoice, if there was one.
    /// Returning `None` means we created an amountless invoice.
    pub amount: Option<Amount>,
    /// The invoice creation time, in milliseconds since the UNIX epoch.
    pub created_at: TimestampMs,
    /// The invoice expiration time, in milliseconds since the UNIX epoch.
    pub expires_at: TimestampMs,
    /// The hex-encoded payment hash of the invoice.
    pub payment_hash: PaymentHash,
    /// The payment secret of the invoice.
    pub payment_secret: PaymentSecret,
}

impl CreateInvoiceResponse {
    /// Build a [`CreateInvoiceResponse`] from an index and invoice.
    pub fn new(index: PaymentCreatedIndex, invoice: Invoice) -> Self {
        let description = invoice.description_str().map(|s| s.to_owned());
        let description_hash = invoice.description_hash();
        let amount_sats = invoice.amount();
        let created_at = invoice.saturating_created_at();
        let expires_at = invoice.saturating_expires_at();
        let payment_hash = invoice.payment_hash();
        let payment_secret = invoice.payment_secret();

        Self {
            index,
            invoice,
            description,
            description_hash,
            amount: amount_sats,
            created_at,
            expires_at,
            payment_hash,
            payment_secret,
        }
    }
}

impl TryFrom<CreateInvoiceRequest> for command::CreateInvoiceRequest {
    type Error = anyhow::Error;

    fn try_from(req: CreateInvoiceRequest) -> anyhow::Result<Self> {
        /// The default expiration we use if none is provided.
        const DEFAULT_EXPIRATION_SECS: u32 = 60 * 60 * 24; // 1 day

        Ok(Self {
            expiration_secs: req
                .expiration_secs
                .unwrap_or(DEFAULT_EXPIRATION_SECS),
            amount: req.amount,
            description: req.description,
            description_hash: req.description_hash.map(|h| h.to_array()),
            lud12_comment: None,
            personal_note: req
                .personal_note
                .map(BoundedString::new)
                .transpose()?,
            // We intentionally do not expose the payment kind in the Lexe SDK.
            kind: PaymentKind::Invoice,
            partner_pk: req.partner_pk.map(|pk| pk.unstable()),
            partner_prop_fee: req.partner_prop_fee,
            partner_base_fee: req.partner_base_fee,
            metadata: req.metadata,
        })
    }
}

/// A request to pay a BOLT 11 invoice.
#[derive(Serialize, Deserialize)]
pub struct PayInvoiceRequest {
    /// The invoice we want to pay. Retries with the same
    /// `invoice.payment_hash` are idempotent and will return the existing
    /// payment, even if it failed.
    pub invoice: Invoice,
    /// Specifies the amount we will pay if the invoice to be paid is
    /// amountless. This field must be set if the invoice is amountless.
    pub fallback_amount: Option<Amount>,
    /// A LUD-12 comment the caller already sent when requesting this invoice
    /// over LNURL-pay. Stored with the payment as its `message`; nothing is
    /// sent to the recipient.
    /// If provided, it must be non-empty and no longer than 200 chars /
    /// 512 UTF-8 bytes.
    pub lud12_comment: Option<String>,
    /// An optional personal note for this payment.
    /// The receiver will not see this note.
    /// If provided, it must be non-empty and no longer than 200 chars /
    /// 512 UTF-8 bytes.
    pub personal_note: Option<String>,

    /// The partner's user_pk, if the partner is setting the fee for this
    /// payment instead of using Lexe's default fees.
    ///
    /// This must be set in order for `partner_prop_fee` and `partner_base_fee`
    /// to take effect.
    ///
    /// The total fee (`partner_base_fee + partner_prop_fee * amount`) must be
    /// at least 0.5% (5000 ppm) and less than 50% (500,000 ppm) of the payment
    /// amount.
    pub partner_pk: Option<UserPk>,

    /// The partner-chosen proportional fee to charge on this payment, paid on
    /// top of the routing fees.
    pub partner_prop_fee: Option<Ppm>,

    /// The partner-chosen base fee to charge on this payment, paid on top of
    /// the routing fees.
    pub partner_base_fee: Option<Amount>,

    /// Optional opaque JSON to store with this payment, returned as-is in
    /// [`Payment::metadata`]. The receiver will not see it.
    ///
    /// Must be at most 4096 bytes.
    #[serde(default, deserialize_with = "deserialize_optional_metadata")]
    pub metadata: Option<OpaqueMetadata>,

    /// The most this payment may pay in total fees, as reported in the
    /// payment's `fees`. The payment fails if it can't be sent within this
    /// limit.
    ///
    /// If `None`, routing fees are limited to 100 sats + 1% of the amount.
    pub fee_limit: Option<Amount>,
}

impl TryFrom<PayInvoiceRequest> for command::PayInvoiceRequest {
    type Error = anyhow::Error;

    fn try_from(req: PayInvoiceRequest) -> anyhow::Result<Self> {
        Ok(Self {
            invoice: req.invoice,
            fallback_amount: req.fallback_amount,
            lud12_comment: req
                .lud12_comment
                .map(BoundedString::new)
                .transpose()
                .context("Invalid LUD-12 comment")?,
            personal_note: req
                .personal_note
                .map(BoundedString::new)
                .transpose()
                .context("Invalid personal note")?,
            // We intentionally do not expose the payment kind in the Lexe SDK.
            kind: PaymentKind::Invoice,
            // TODO(nicole): expose preflight endpoints
            ldk_route: None,
            partner_pk: req.partner_pk.map(|pk| pk.unstable()),
            partner_prop_fee: req.partner_prop_fee,
            partner_base_fee: req.partner_base_fee,
            metadata: req.metadata,
            // The SDK returns the finalized payment, so let the node wait
            wait_timeout: Some(pay::CLIENT_WAIT),
            fee_limit: req.fee_limit,
        })
    }
}

/// A request to create a BOLT 12 offer to receive Lightning payments.
///
/// Unlike invoices, offers are reusable: multiple payments can be made to
/// it, including from multiple payers.
#[derive(Default, Serialize, Deserialize)]
pub struct CreateOfferRequest {
    /// An optional description to encode into the offer.
    ///
    /// The sender will see this description when they scan the offer.
    ///
    /// If provided, it must be non-empty and no longer than 200 chars /
    /// 512 UTF-8 bytes.
    pub description: Option<String>,

    /// An optional minimum payment size for payments to this offer.
    /// If not set, the payer can send any amount.
    pub min_amount: Option<Amount>,

    /// An optional expiration for the offer, in seconds from now.
    pub expiration_secs: Option<u32>,
}

impl TryFrom<CreateOfferRequest> for command::CreateOfferRequest {
    type Error = anyhow::Error;

    fn try_from(req: CreateOfferRequest) -> anyhow::Result<Self> {
        let description = req
            .description
            .map(BoundedString::new)
            .transpose()
            .context("Invalid description")?;

        Ok(Self {
            description,
            min_amount: req.min_amount,
            expiry_secs: req.expiration_secs,
            max_quantity: None,
            issuer: None,
        })
    }
}

/// The response to a BOLT 12 offer creation request.
#[derive(Serialize, Deserialize)]
pub struct CreateOfferResponse {
    /// The BOLT 12 offer.
    pub offer: Offer,
}

/// A request to pay a BOLT 12 offer over Lightning.
#[derive(Serialize, Deserialize)]
pub struct PayOfferRequest {
    /// The offer we want to pay.
    pub offer: Offer,
    /// The amount we will pay. If the offer specifies a minimum amount,
    /// this value must satisfy that minimum.
    pub amount: Amount,
    /// An optional client-generated ID that also serves as an idempotency key.
    ///
    /// Use a fresh ID for each new payment. Reuse the same ID for retries.
    ///
    /// If `None`, each `pay_offer` will generate a random ID. Separate calls
    /// will not be idempotent.
    pub client_payment_id: Option<ClientPaymentId>,
    /// An optional message (sent as a BOLT 12 `payer_note`) included with the
    /// invoice request and visible to the recipient. If provided, it must be
    /// non-empty and no longer than 200 chars / 512 UTF-8 bytes.
    pub message: Option<String>,
    /// An optional personal note for this payment.
    /// The receiver will not see this note.
    /// If provided, it must be non-empty and no longer than 200 chars /
    /// 512 UTF-8 bytes.
    pub personal_note: Option<String>,

    /// Optional opaque JSON to store with this payment, returned as-is in
    /// [`Payment::metadata`]. The receiver will not see it.
    ///
    /// Must be at most 4096 bytes.
    #[serde(default, deserialize_with = "deserialize_optional_metadata")]
    pub metadata: Option<OpaqueMetadata>,
    /// The most this payment may pay in total fees, as reported in the
    /// payment's `fees`. The payment fails if it can't be sent within this
    /// limit.
    ///
    /// If `None`, routing fees are limited to 100 sats + 1% of the amount.
    pub fee_limit: Option<Amount>,
}

impl PayOfferRequest {
    /// Build a [`command::PayOfferRequest`] from this SDK request.
    pub(crate) fn into_unstable(
        self,
    ) -> anyhow::Result<command::PayOfferRequest> {
        let Self {
            offer,
            amount,
            client_payment_id,
            message,
            personal_note,
            metadata,
            fee_limit,
        } = self;
        let client_payment_id =
            client_payment_id.unwrap_or_else(ClientPaymentId::generate);

        Ok(command::PayOfferRequest {
            client_payment_id,
            offer,
            amount,
            payer_note: message
                .map(BoundedString::new)
                .transpose()
                .context("Invalid message")?,
            personal_note: personal_note
                .map(BoundedString::new)
                .transpose()
                .context("Invalid personal note")?,
            // We intentionally do not expose the payment kind in the Lexe SDK.
            kind: PaymentKind::Offer,
            invoice: None,
            ldk_route: None,
            metadata,
            // The SDK returns the finalized payment, so let the node wait
            wait_timeout: Some(pay::CLIENT_WAIT),
            fee_limit,
        })
    }
}

/// The response to a `get_next_unused_address` request.
#[derive(Serialize, Deserialize)]
pub struct GetNextUnusedAddressResponse {
    /// An unused Bitcoin address from the wallet's on-chain keychain.
    pub address: bitcoin::Address<NetworkUnchecked>,
}

impl From<command::GetNextUnusedAddressResponse>
    for GetNextUnusedAddressResponse
{
    fn from(resp: command::GetNextUnusedAddressResponse) -> Self {
        Self { address: resp.addr }
    }
}

/// A request to send Bitcoin on-chain.
#[derive(Serialize, Deserialize)]
pub struct PayOnchainRequest {
    /// The Bitcoin address to send to.
    /// Must be valid for the network this wallet is configured for.
    pub address: bitcoin::Address<NetworkUnchecked>,
    /// The amount we will send.
    pub amount: Amount,
    /// How quickly the transaction should confirm. A higher priority pays a
    /// higher on-chain fee. Defaults to `"normal"`.
    // TODO(max): An unset priority should preflight and default to high when
    // the high fee is affordable, once our fee estimation stops overpaying;
    // currently, normal typically confirms in the next block while still
    // overpaying.
    pub priority: Option<ConfirmationPriority>,
    /// An optional client-generated ID that also serves as an idempotency key.
    ///
    /// Use a fresh ID for each new payment. Reuse the same ID for retries.
    ///
    /// If `None`, each `pay_onchain` will generate a random ID. Separate calls
    /// will not be idempotent.
    pub client_payment_id: Option<ClientPaymentId>,
    /// An optional personal note for this payment.
    /// The receiver will not see this note.
    /// If provided, it must be non-empty and no longer than 200 chars /
    /// 512 UTF-8 bytes.
    pub personal_note: Option<String>,

    /// Optional opaque JSON to store with this payment, returned as-is in
    /// [`Payment::metadata`]. The receiver will not see it.
    ///
    /// Must be at most 4096 bytes.
    #[serde(default, deserialize_with = "deserialize_optional_metadata")]
    pub metadata: Option<OpaqueMetadata>,
    /// The most this payment may pay in on-chain fees. The send fails if the
    /// fee at the chosen `priority` exceeds this limit.
    ///
    /// If `None`, there is no limit.
    pub fee_limit: Option<Amount>,
}

impl TryFrom<PayOnchainRequest> for command::PayOnchainRequest {
    type Error = anyhow::Error;

    fn try_from(req: PayOnchainRequest) -> anyhow::Result<Self> {
        Ok(Self {
            client_payment_id: req
                .client_payment_id
                .unwrap_or_else(ClientPaymentId::generate),
            address: req.address,
            amount: req.amount,
            priority: req.priority.unwrap_or(ConfirmationPriority::Normal),
            personal_note: req
                .personal_note
                .map(BoundedString::new)
                .transpose()
                .context("Invalid personal note")?,
            metadata: req.metadata,
            fee_limit: req.fee_limit,
        })
    }
}

/// A request to preflight an on-chain send.
#[derive(Serialize, Deserialize)]
pub struct PayOnchainPreflightRequest {
    /// The Bitcoin address to send to.
    /// Must be valid for the network this wallet is configured for.
    pub address: bitcoin::Address<NetworkUnchecked>,
    /// The amount we will send.
    pub amount: Amount,
    /// The `client_payment_id` the send will use, if known. A preflight for
    /// an id that was already sent is rejected.
    pub client_payment_id: Option<ClientPaymentId>,
    /// The `fee_limit` the send will use, if any. The preflight fails if the
    /// normal or background fee exceeds this limit.
    pub fee_limit: Option<Amount>,
}

impl From<PayOnchainPreflightRequest> for command::PayOnchainPreflightRequest {
    fn from(req: PayOnchainPreflightRequest) -> Self {
        Self {
            client_payment_id: req.client_payment_id,
            address: req.address,
            amount: req.amount,
            fee_limit: req.fee_limit,
        }
    }
}

/// The response to a `pay_onchain_preflight` request.
#[derive(Serialize, Deserialize)]
pub struct PayOnchainPreflightResponse {
    /// The fee at `"high"` priority. `None` if the wallet cannot afford it,
    /// or if it exceeds the request's `fee_limit`.
    pub high_fees: Option<Amount>,
    /// The fee at `"normal"` priority.
    pub normal_fees: Amount,
    /// The fee at `"background"` priority.
    pub background_fees: Amount,
}

/// The response to a `get_exclusive_address` request.
#[derive(Serialize, Deserialize)]
pub struct GetExclusiveAddressResponse {
    /// A Bitcoin address which has never been issued before.
    pub address: bitcoin::Address<NetworkUnchecked>,
}

impl From<command::GetExclusiveAddressResponse>
    for GetExclusiveAddressResponse
{
    fn from(resp: command::GetExclusiveAddressResponse) -> Self {
        Self { address: resp.addr }
    }
}

/// The response to a `check_address` request.
#[derive(Serialize, Deserialize)]
pub struct CheckAddressResponse {
    /// The receives to the address since the previous check, or all of them
    /// on the first check. Track their status with the payment APIs.
    pub payments: Vec<Payment>,
    /// The block height this address was checked up to. The next check of
    /// this address reports payments at or after this height.
    pub synced_block_height: u32,
}

/// A request to pay to an LNURL-pay endpoint.
///
/// Use [`analyze`] to get the associated [`LnurlPayRequest`], which
/// contains information on amount constraints, message limits, and more.
///
/// [`analyze`]: crate::wallet::LexeWallet::analyze
pub struct PayLnurlRequest {
    /// The LNURL or Lightning Address to pay to.
    ///
    /// Exactly one of `lnurl` or `pay_request` should be provided.
    pub lnurl: Option<String>,
    /// The LNURL pay request to use.
    ///
    /// Exactly one of `lnurl` or `pay_request` should be provided.
    pub pay_request: Option<LnurlPayRequest>,
    /// The amount to pay. This value must satisfy the minimum and maximum
    /// limits set by the LNURL endpoint.
    pub amount: Amount,
    /// An optional message to include in the payment,
    /// visible to the recipient.
    ///
    /// Will only be sent if the LNURL endpoint supports it, and will be
    /// truncated to the LNURL endpoint's specified length limits if needed.
    pub message: Option<String>,
    /// An optional personal note for this payment.
    /// The receiver will not see this note.
    ///
    /// If provided, it must be non-empty and no longer than 200 chars /
    /// 512 UTF-8 bytes.
    pub personal_note: Option<String>,

    /// The partner's user_pk, if the partner is setting the fee for this
    /// payment instead of using Lexe's default fees.
    ///
    /// This must be set in order for `partner_prop_fee` and `partner_base_fee`
    /// to take effect.
    ///
    /// The total fee (`partner_base_fee + partner_prop_fee * amount`) must be
    /// at least 0.5% (5000 ppm) and less than 50% (500,000 ppm) of the payment
    /// amount.
    pub partner_pk: Option<UserPk>,

    /// The partner-chosen proportional fee to charge on this payment, paid on
    /// top of the routing fees.
    pub partner_prop_fee: Option<Ppm>,

    /// The partner-chosen base fee to charge on this payment, paid on top of
    /// the routing fees.
    pub partner_base_fee: Option<Amount>,

    /// Optional opaque JSON to store with this payment, returned as-is in
    /// [`Payment::metadata`]. The receiver will not see it.
    ///
    /// Must be at most 4096 bytes.
    pub metadata: Option<OpaqueMetadata>,

    /// The most this payment may pay in total fees, as reported in the
    /// payment's `fees`. The payment fails if it can't be sent within this
    /// limit.
    ///
    /// If `None`, routing fees are limited to 100 sats + 1% of the amount.
    pub fee_limit: Option<Amount>,
}

/// A request to withdraw from an LNURL-withdraw endpoint.
///
/// Use [`analyze`] to get the associated [`LnurlWithdrawRequest`], which
/// contains information on amount constraints, default description, and more.
///
/// [`analyze`]: crate::wallet::LexeWallet::analyze
pub struct WithdrawLnurlRequest {
    /// The LNURL to withdraw from.
    ///
    /// Exactly one of `lnurl` or `withdraw_request` should be provided.
    pub lnurl: Option<String>,
    /// The LNURL withdraw request to use.
    ///
    /// Exactly one of `lnurl` or `withdraw_request` should be provided.
    pub withdraw_request: Option<LnurlWithdrawRequest>,
    /// The amount to withdraw. This value must satisfy the minimum and maximum
    /// limits set by the LNURL endpoint.
    ///
    /// If `None`, the maximum amount will be withdrawn.
    pub amount: Option<Amount>,
    /// An optional description to encode into the withdrawal invoice,
    /// visible to the LNURL endpoint.
    ///
    /// If `None`, the description encoded will be the default description
    /// specified by the LNURL endpoint, if any.
    pub description: Option<String>,
    /// An optional personal note for this withdrawal.
    ///
    /// The LNURL endpoint will not see this note.
    ///
    /// If provided, it must be non-empty and no longer than 200 chars /
    /// 512 UTF-8 bytes.
    pub personal_note: Option<String>,
    /// Optional opaque JSON to store with this withdrawal, returned as-is in
    /// [`Payment::metadata`]. The LNURL endpoint will not see it.
    ///
    /// Must be at most 4096 bytes.
    pub metadata: Option<OpaqueMetadata>,
}

/// A request to buy Bitcoin with Cash App.
///
/// See [`buy_with_cash_app`](crate::wallet::LexeWallet::buy_with_cash_app).
#[derive(Serialize, Deserialize)]
pub struct CashAppBuyRequest {
    /// The amount of Bitcoin to buy, in sats. Must be at least 5000 sats.
    pub amount: Amount,
}

/// The response to a [`CashAppBuyRequest`].
#[derive(Serialize, Deserialize)]
pub struct CashAppBuyResponse {
    /// A Cash App URL that funds the purchase.
    ///
    /// Redirect your user to this URL to complete the purchase; for the
    /// smoothest experience, have them open it on a device where Cash App is
    /// already set up. The bought Bitcoin lands directly into Lexe wallet.
    pub redirect_url: String,
    /// The index of the inbound payment funding this buy. Use it to look up
    /// the payment (e.g. `get_payment`) once Cash App has funded it.
    pub index: PaymentCreatedIndex,
}

/// The user's Human Bitcoin Address.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GetHumanBitcoinAddressResponse {
    /// The Human Bitcoin Address (BIP 353), e.g. `₿username@lexe.app`.
    pub human_bitcoin_address: String,
    /// The Lightning Address, e.g. `username@lexe.app`.
    pub lightning_address: String,
    /// The BOLT 12 offer that the Human Bitcoin Address resolves to.
    pub offer: Offer,
    /// Whether the username can currently be changed. Usernames are
    /// updatable for 24 hours after being claimed, then frozen for 90 days.
    pub updatable: bool,
}

impl From<command::ActiveHumanBitcoinAddress>
    for GetHumanBitcoinAddressResponse
{
    fn from(active: command::ActiveHumanBitcoinAddress) -> Self {
        Self {
            human_bitcoin_address: active.hba.username.human_bitcoin_address(),
            lightning_address: active.hba.username.lightning_address(),
            offer: active.hba.offer,
            updatable: active.updatable,
        }
    }
}

/// A request to prove that an offer was paid. Specifically, it proves that a
/// BOLT 12 invoice was paid.
#[derive(Serialize, Deserialize)]
pub struct CreatePayerProofRequest {
    /// The index of the payment to create a proof for.
    /// Must be a completed outbound offer payment.
    pub index: PaymentCreatedIndex,
    /// Which of the paid invoice's optional fields the proof discloses.
    /// [Default](PayerProofDisclosures::default)s to disclosing
    /// `offer_description`, `invreq_payer_note`, `invoice_amount`, and
    /// `invoice_created_at`; use [`PayerProofDisclosures::EMPTY`] to disclose
    /// nothing.
    #[serde(default)]
    pub disclosures: PayerProofDisclosures,
    /// An optional note bound to the proof, readable by anyone the proof is
    /// shown to. If provided, it must be non-empty and no longer than 200
    /// chars / 512 UTF-8 bytes.
    pub proof_note: Option<String>,
}

impl TryFrom<CreatePayerProofRequest> for command::CreatePayerProofRequest {
    type Error = anyhow::Error;

    fn try_from(req: CreatePayerProofRequest) -> anyhow::Result<Self> {
        Ok(Self {
            id: req.index.id,
            disclosures: req.disclosures,
            proof_note: req
                .proof_note
                .map(BoundedString::new)
                .transpose()
                .context("Invalid proof note")?,
        })
    }
}

/// The response to a [`CreatePayerProofRequest`].
#[derive(Serialize, Deserialize)]
pub struct CreatePayerProofResponse {
    /// The payer proof. Serializes as bech32: `lnp1...`.
    pub proof: PayerProof,
}

// --- Payment information and management --- //

/// Summary of changes from a payment sync operation.
#[derive(Debug, Serialize, Deserialize)]
pub struct PaymentSyncSummary {
    /// The latest [`PaymentUpdatedIndex`] synced to the local payment db, or
    /// `None` if empty. If the caller's previous observed index is less than
    /// this one, new payments or payment updates have been synced.
    pub latest_updated_index: Option<PaymentUpdatedIndex>,
    /// Number of new payments added to the local database.
    pub num_new: usize,
    /// Number of existing payments that were updated.
    pub num_updated: usize,
}

/// Response from listing payments.
#[derive(Serialize, Deserialize)]
pub struct ListPaymentsResponse {
    /// Payments in the requested page.
    pub payments: Vec<Payment>,
    /// Cursor for fetching the next page. `None` when there are no more
    /// results. Pass this as the `after` argument to get the next page.
    pub next_index: Option<PaymentCreatedIndex>,
}

/// A request to wait for the payment information of the next updated payment.
#[derive(Serialize, Deserialize)]
pub struct WaitForNextPaymentRequest {
    /// The start index to begin waiting from. When tailing updates, this acts
    /// as a cursor, and callers should set `start_index` using the previous
    /// [`WaitForNextPaymentResponse::next_start_index`].
    ///
    /// If `Some`: The next payment will have `updated_at > start_index`, and
    /// there will not exist any other payments with an `updated_at` in
    /// between.
    ///
    /// If `None`, and:
    /// - Persistence is enabled: The next payment with an update that *hasn't
    ///   been recorded locally* will be returned.
    /// - Persistence is disabled: The next payment update received by the node
    ///   will be returned.
    pub start_index: Option<PaymentUpdatedIndex>,
    /// If given, this method will stop waiting after `timeout` duration has
    /// passed and return an error. If `None`, this method will wait
    /// indefinitely.
    pub timeout: Option<Duration>,
}

/// A response to a [`WaitForNextPaymentRequest`].
#[derive(Serialize, Deserialize)]
pub struct WaitForNextPaymentResponse {
    /// The newly updated or created payment.
    pub payment: Payment,
    /// The `updated_at` index of the returned payment.
    ///
    /// Pass this as `start_index` in the next request to get the next payment
    /// update.
    pub next_start_index: PaymentUpdatedIndex,
}

/// A request to wait for an update on a specific payment.
#[derive(Serialize, Deserialize)]
pub struct WaitForPaymentUpdateRequest {
    /// The payment's id.
    pub id: PaymentId,
    /// If `Some`: Returns the payment's latest state once
    /// `updated_index() > after`. Intermediate states may be skipped. To
    /// follow a payment's updates, pass each returned state's
    /// [`Payment::updated_index`] here.
    ///
    /// If `None`: Returns the payment's current state, waiting for the payment
    /// to exist if it doesn't yet.
    pub after: Option<PaymentUpdatedIndex>,
    /// If given, this method will stop waiting after `timeout` duration has
    /// passed and return an error. If `None`, this method will wait
    /// indefinitely.
    pub timeout: Option<Duration>,
}

/// A request to get information about a payment by its index.
#[derive(Serialize, Deserialize)]
pub struct GetPaymentRequest {
    /// The payment's index.
    pub index: PaymentCreatedIndex,
}

/// A request to get information about a payment by its id.
#[derive(Serialize, Deserialize)]
pub struct GetPaymentByIdRequest {
    /// The payment's id, i.e. its [`PaymentCreatedIndex`] or
    /// [`PaymentUpdatedIndex`] without the timestamp. For a BOLT 11 invoice
    /// payment, this is [`PaymentId::Lightning`] of its payment hash; for a
    /// BOLT 12 offer send, [`PaymentId::OfferSend`] of its client payment id.
    pub id: PaymentId,
}

/// A response to a [`GetPaymentRequest`] or [`GetPaymentByIdRequest`].
#[derive(Serialize, Deserialize)]
pub struct GetPaymentResponse {
    /// Information about this payment, if it exists.
    pub payment: Option<Payment>,
}

/// Get a batch of payments in ascending `updated_at` order, starting from
/// a given `updated_at` index.
///
/// Useful for tailing / syncing payment updates as they occur and merging them
/// into a local payments store.
#[derive(Serialize, Deserialize)]
pub struct GetUpdatedPaymentsRequest {
    /// The cursor at which the results should start, exclusive.
    ///
    /// Payments that were last updated earlier than or equal to this will not
    /// be returned.
    ///
    /// If `None`, starts from the oldest-updated payment, inclusive.
    pub start_index: Option<PaymentUpdatedIndex>,
    /// The maximum number of payments that can be returned.
    ///
    /// The maximum value:
    /// - with persistence enabled: `usize::MAX`
    /// - with persistence disabled: 100
    ///
    /// If `None`, defaults to the highest limit.
    pub limit: Option<usize>,
}

// If this breaks, update the docs above.
const_assert_usize_eq!(constants::MAX_PAYMENTS_BATCH_SIZE as usize, 100);

/// A response to a [`GetUpdatedPaymentsRequest`].
#[derive(Serialize, Deserialize)]
pub struct GetUpdatedPaymentsResponse {
    /// The updated payments, in ascending [`PaymentUpdatedIndex`] order.
    pub payments: Vec<Payment>,
    /// The `updated_at` index of the last payment in the returned batch.
    ///
    /// To continue syncing, pass this as `start_index` in the next request.
    pub updated_index: Option<PaymentUpdatedIndex>,
}

/// A request to update the personal note on an existing payment.
/// Pass `None` to clear the note.
#[derive(Serialize, Deserialize)]
pub struct UpdatePersonalNoteRequest {
    /// The index of the payment to update.
    pub index: PaymentCreatedIndex,
    /// The updated note, or `None` to clear.
    /// If provided, it must be non-empty and no longer than 200 chars /
    /// 512 UTF-8 bytes.
    // compat: Alias added in node-v0.9.7
    #[serde(rename = "note", alias = "personal_note")]
    pub personal_note: Option<String>,
}

impl TryFrom<UpdatePersonalNoteRequest> for command::UpdatePersonalNote {
    type Error = anyhow::Error;

    fn try_from(sdk: UpdatePersonalNoteRequest) -> anyhow::Result<Self> {
        Ok(Self {
            index: sdk.index,
            personal_note: sdk
                .personal_note
                .map(BoundedString::new)
                .transpose()
                .context("Invalid note")?,
        })
    }
}

/// A request to cancel a pending payment.
#[derive(Serialize, Deserialize)]
pub struct CancelPaymentRequest {
    /// The index of the payment to cancel.
    pub index: PaymentCreatedIndex,
}

impl From<CancelPaymentRequest> for command::CancelPaymentRequest {
    fn from(sdk: CancelPaymentRequest) -> Self {
        Self { id: sdk.index.id }
    }
}

// --- Channel management --- //

/// Details about one of this node's Lightning channels.
#[derive(Serialize, Deserialize)]
pub struct ChannelDetails {
    /// The id of the channel.
    pub channel_id: ChannelId,
    /// A user-provided id for this channel that's associated with the channel
    /// throughout its whole lifetime, as the Lightning protocol channel id is
    /// only known after negotiating the channel and creating the funding tx.
    pub user_channel_id: UserChannelId,
    /// The channel's funding transaction output, or `None` if the funding
    /// transaction has not yet been confirmed.
    pub funding_txo: Option<OutPoint>,
    /// Whether the channel is ready and its counterparty is online, so it can
    /// send and receive payments right now.
    pub is_usable: bool,

    /// The total value of the channel.
    pub channel_value: Amount,
    /// Our balance in the channel.
    pub our_balance: Amount,
    /// The counterparty's balance in the channel.
    pub their_balance: Amount,
    /// The portion of our balance that the counterparty requires us to keep in
    /// reserve as anti-cheating collateral. This is unspendable and does not
    /// count towards `outbound_capacity`.
    pub punishment_reserve: Amount,

    /// How much of our balance is currently available to send.
    pub outbound_capacity: Amount,
    /// How much of the counterparty's balance is available for us to receive.
    pub inbound_capacity: Amount,
}

impl From<LxChannelDetails> for ChannelDetails {
    fn from(details: LxChannelDetails) -> Self {
        Self {
            channel_id: details.channel_id,
            user_channel_id: details.user_channel_id,
            funding_txo: details.funding_txo,
            is_usable: details.is_usable,
            channel_value: details.channel_value,
            our_balance: details.our_balance,
            their_balance: details.their_balance,
            punishment_reserve: details.punishment_reserve,
            outbound_capacity: details.outbound_capacity,
            inbound_capacity: details.inbound_capacity,
        }
    }
}

/// The response to a request to list this node's Lightning channels.
///
/// All of this node's Lightning channels are connected to the Lexe LSP.
#[derive(Serialize, Deserialize)]
pub struct ListChannelsResponse {
    /// This node's Lightning channels. The counterparty is always the Lexe
    /// LSP.
    pub channels: Vec<ChannelDetails>,
}

/// A request to open a Lightning channel from this node to Lexe's LSP.
#[derive(Serialize, Deserialize)]
pub struct OpenChannelRequest {
    /// The value of the channel to open.
    pub value: Amount,
    /// A user-provided id for this channel that's associated with the channel
    /// throughout its whole lifetime, as the Lightning protocol channel id is
    /// only known after negotiating the channel and creating the funding tx.
    ///
    /// This id is also used for idempotency. Retrying a request with the same
    /// `user_channel_id` won't accidentally open another channel.
    ///
    /// If `None`, a random id is generated, which provides no idempotency
    /// across separate `open_channel` calls.
    pub user_channel_id: Option<UserChannelId>,
}

/// The response to a request to open a channel to the LSP.
#[derive(Serialize, Deserialize)]
pub struct OpenChannelResponse {
    /// The id of the newly opened channel.
    pub channel_id: ChannelId,
    /// A user-provided id for this channel that's associated with the channel
    /// throughout its whole lifetime, as the Lightning protocol channel id is
    /// only known after negotiating the channel and creating the funding tx.
    pub user_channel_id: UserChannelId,
}

/// A request to close a Lightning channel between this node and Lexe's LSP.
#[derive(Serialize, Deserialize)]
pub struct CloseChannelRequest {
    /// The id of the channel to close.
    pub channel_id: ChannelId,
}

impl From<CloseChannelRequest> for command::CloseChannelRequest {
    fn from(req: CloseChannelRequest) -> Self {
        Self {
            channel_id: req.channel_id,
            // Always coop close; unilateral force close should be exposed
            // in the CLI
            force_close: false,
            // Let the node determine the counterparty via `list_channels`.
            maybe_counterparty: None,
        }
    }
}

// --- Client credentials management --- //

/// The response to a `client_info` request: how this wallet is authenticated
/// and the authorization associated with those credentials.
#[derive(Serialize, Deserialize)]
pub struct GetClientInfoResponse {
    /// How this wallet is authenticated: root seed or client credentials.
    pub kind: CredentialKind,
    /// The user whose node served this request, as reported by the node.
    /// [`None`] if the node is too old to report it.
    pub user_pk: Option<UserPk>,
    /// The public key of the client.
    /// `Some` iff `kind` is [`CredentialKind::ClientCredentials`].
    pub client_pk: Option<ed25519::PublicKey>,
    /// The time at which the client was created,
    /// in milliseconds since the UNIX epoch.
    /// `Some` iff `kind` is [`CredentialKind::ClientCredentials`].
    pub created_at: Option<TimestampMs>,
    /// The time at which the client expires,
    /// in milliseconds since the UNIX epoch.
    ///
    /// [`None`] means that the client will never expire.
    /// Root seed clients never expire.
    pub expires_at: Option<TimestampMs>,
    /// The label for the client, if any.
    pub label: Option<String>,
    /// The scope aliases granted to this client.
    /// Root seed clients hold the `full` scope.
    pub scopes: Vec<String>,
    /// Extra permissions granted explicitly, beyond those from `scopes`.
    /// Each permission grants access to a single API endpoint,
    /// e.g. `"create_invoice"`.
    ///
    /// **Unstable**: permission ids are not part of the stable API and may be
    /// renamed. Avoid matching on specific ids; prefer `scopes` instead.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub permissions: Vec<String>,
    /// Every permission this client currently holds: the union of all
    /// `scopes`' permissions plus the explicit `permissions`.
    ///
    /// **Unstable**: permission ids are not part of the stable API and may be
    /// renamed. Avoid matching on specific ids; prefer `scopes` instead.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effective_permissions: Vec<String>,
    /// The client's budget.
    ///
    /// [`None`] means no spending limit. Root seed clients never have a
    /// spending limit.
    pub budget: Option<BudgetInfo>,
}

impl TryFrom<revocable_clients::models::GetClientInfoResponse>
    for GetClientInfoResponse
{
    type Error = anyhow::Error;

    fn try_from(
        value: revocable_clients::models::GetClientInfoResponse,
    ) -> anyhow::Result<Self> {
        let revocable_clients::models::GetClientInfoResponse {
            kind,
            pubkey,
            created_at,
            expires_at,
            label,
            permissions,
            effective_permissions,
            budget,
            user_pk,
        } = value;
        let ClientPermissions {
            scopes,
            permissions,
        } = permissions;

        Ok(Self {
            kind: CredentialKind::from(kind),
            user_pk: user_pk.map(UserPk::from_unstable),
            client_pk: pubkey,
            created_at,
            expires_at,
            label,
            scopes: scopes.iter().map(|s| s.as_str().to_owned()).collect(),
            permissions: permissions
                .iter()
                .map(|p| p.as_str().to_owned())
                .collect(),
            effective_permissions: effective_permissions
                .into_iter()
                .map(Cow::into_owned)
                .collect(),
            budget: budget.map(BudgetInfo::try_from).transpose()?,
        })
    }
}

/// How a wallet authenticates with its node: root seed or client credentials.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CredentialKind {
    /// The wallet authenticated with the root seed itself.
    RootSeed,
    /// The wallet authenticated with revocable client credentials.
    ClientCredentials,
}

impl From<revocable_clients::models::CredentialKind> for CredentialKind {
    fn from(value: revocable_clients::models::CredentialKind) -> Self {
        match value {
            revocable_clients::models::CredentialKind::RootSeed =>
                Self::RootSeed,
            revocable_clients::models::CredentialKind::ClientCredentials =>
                Self::ClientCredentials,
        }
    }
}

/// Information about a client that can authenticate with a Lexe node.
#[derive(Serialize, Deserialize)]
pub struct ClientInfo {
    /// The public key of the client.
    pub client_pk: ed25519::PublicKey,
    /// The time at which the client was created,
    /// in milliseconds since the UNIX epoch.
    pub created_at: TimestampMs,
    /// The time at which the client expires,
    /// in milliseconds since the UNIX epoch.
    ///
    /// [`None`] means that the client will never expire.
    pub expires_at: Option<TimestampMs>,
    /// An optional label for the client.
    pub label: Option<String>,
    /// The scope aliases granted to this client.
    pub scopes: Vec<String>,
    /// Extra permissions granted explicitly, beyond those from `scopes`.
    /// Each permission grants access to a single API endpoint,
    /// e.g. `"create_invoice"`.
    ///
    /// **Unstable**: permission ids are not part of the stable API and may be
    /// renamed. Avoid matching on specific ids; prefer `scopes` instead.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub permissions: Vec<String>,
    /// Every permission this client currently holds: the union of all
    /// `scopes`' permissions plus the explicit `permissions`.
    ///
    /// **Unstable**: permission ids are not part of the stable API and may be
    /// renamed. Avoid matching on specific ids; prefer `scopes` instead.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effective_permissions: Vec<String>,
    /// The client's budget.
    ///
    /// [`None`] means no spending limit.
    pub budget: Option<BudgetInfo>,
}

impl TryFrom<revocable_clients::models::RevocableClientWithBudget>
    for ClientInfo
{
    type Error = anyhow::Error;

    fn try_from(
        value: revocable_clients::models::RevocableClientWithBudget,
    ) -> anyhow::Result<Self> {
        let budget = value.budget.map(BudgetInfo::try_from).transpose()?;
        let value = value.client;
        let effective_permissions = value
            .permissions
            .resolve()
            .iter()
            .map(|p| p.as_str().to_owned())
            .collect();
        let ClientPermissions {
            scopes,
            permissions,
        } = value.permissions;

        Ok(Self {
            client_pk: value.pubkey,
            created_at: value.created_at,
            expires_at: value.expires_at,
            label: value.label,
            scopes: scopes.iter().map(|s| s.as_str().to_owned()).collect(),
            permissions: permissions
                .iter()
                .map(|p| p.as_str().to_owned())
                .collect(),
            effective_permissions,
            budget,
        })
    }
}

/// Info about a client's budget.
#[derive(Clone, Serialize, Deserialize)]
#[serde(into = "BudgetInfoWire", try_from = "BudgetInfoWire")]
pub struct BudgetInfo {
    /// The client's spending limit, including fees.
    pub limit: BitcoinOrFiat,
    /// When the limit resets.
    ///
    /// [`None`] means the limit never resets, so the limit applies to the
    /// client's total spending.
    pub reset: Option<BudgetResetInfo>,
    /// How much the client can spend right now. Uses the same denomination as
    /// `limit`.
    pub spendable: BitcoinOrFiat,
}

/// Info about a budget's reset schedule.
#[derive(Clone)]
pub struct BudgetResetInfo {
    /// How often the limit resets. Resets happen at the start of each day,
    /// week, month, or year, and weeks start on Sunday.
    pub interval: BudgetResetInterval,
    /// The number of days, weeks, months, or years between resets, whichever
    /// `interval` specifies. Always >= 1.
    pub interval_count: u8,
    /// The timezone in which resets are computed, as a UTC offset in minutes,
    /// e.g. `-300` for UTC-05:00.
    pub utc_offset_mins: i32,
    /// When the limit next resets, in milliseconds since the UNIX epoch.
    pub next_reset: TimestampMs,
}

impl TryFrom<lexe_api::budget::models::BudgetInfo> for BudgetInfo {
    type Error = anyhow::Error;

    fn try_from(
        info: lexe_api::budget::models::BudgetInfo,
    ) -> anyhow::Result<Self> {
        let lexe_api::budget::models::BudgetInfo {
            limit,
            currency,
            reset_interval,
            interval_count,
            utc_offset_mins,
            spendable,
            next_reset,
        } = info;
        let limit = BitcoinOrFiat::try_from_api(limit, currency)?;
        let spendable = BitcoinOrFiat::try_from_api(spendable, currency)?;
        let reset =
            match (reset_interval, interval_count, utc_offset_mins, next_reset)
            {
                (None, None, None, None) => None,
                (
                    Some(interval),
                    Some(interval_count),
                    Some(utc_offset_mins),
                    Some(next_reset),
                ) => Some(BudgetResetInfo {
                    interval,
                    interval_count: interval_count.get(),
                    utc_offset_mins,
                    next_reset,
                }),
                // Should be unreachable.
                _ => bail!("Node returned a partial budget reset schedule"),
            };
        Ok(Self {
            limit,
            reset,
            spendable,
        })
    }
}

/// A response containing information about a single client.
#[derive(Serialize, Deserialize)]
pub struct ClientInfoResponse {
    /// Information about the client.
    pub client: ClientInfo,
}

/// The response to a request listing the active clients on a Lexe node.
#[derive(Serialize, Deserialize)]
pub struct ListClientsResponse {
    /// The clients that can authenticate with this node, mapped from
    /// client public key to client information.
    pub clients: HashMap<ed25519::PublicKey, ClientInfo>,
}

/// A request to create a new client and client credentials
/// that can authenticate with a Lexe node.
#[derive(Serialize, Deserialize)]
pub struct CreateClientRequest {
    /// An optional expiration for the client.
    ///
    /// [`None`] indicates that the client should never expire. Use carefully!
    pub expires_at: Option<TimestampMs>,
    /// An optional label for the client.
    ///
    /// Must be at most 64 UTF-8 bytes if provided.
    pub label: Option<String>,
    /// The scopes to grant the client.
    /// Any overlapping permissions are unioned together.
    /// At least one of `scopes` or `permissions` must be non-empty.
    pub scopes: BTreeSet<Scope>,
    /// Extra permissions to grant explicitly, beyond those from `scopes`,
    /// by string id (e.g. `"create_invoice"`). Each permission grants access
    /// to a single API endpoint.
    ///
    /// **Unstable**: permission ids are not part of the stable API and may be
    /// renamed. Avoid matching on specific ids; prefer `scopes` instead.
    #[serde(default)]
    pub permissions: Vec<String>,
    /// An optional spending budget for the client.
    ///
    /// [`None`] indicates that the client can spend without limit.
    ///
    /// If the budget has a reset schedule, the first reset is at the start of
    /// the next day, week, month, or year.
    pub budget: Option<Budget>,
}

// If this breaks, update the docs above.
const_assert_usize_eq!(revocable_clients::RevocableClient::MAX_LABEL_LEN, 64);

impl TryFrom<CreateClientRequest>
    for revocable_clients::models::CreateRevocableClientRequest
{
    type Error = anyhow::Error;

    fn try_from(req: CreateClientRequest) -> anyhow::Result<Self> {
        let scopes = req.scopes.into_iter().map(scopes::Scope::from).collect();
        let permissions = req
            .permissions
            .iter()
            .map(|id| id.parse::<scopes::Permission>())
            .collect::<Result<BTreeSet<_>, _>>()
            .map_err(anyhow::Error::msg)?;

        Ok(Self {
            expires_at: req.expires_at,
            label: req.label,
            budget: req
                .budget
                .map(BudgetParams::try_from)
                .transpose()?
                .unwrap_or(BudgetParams::UNLIMITED),
            permissions: ClientPermissions {
                scopes,
                permissions,
            },
        })
    }
}

/// The response to a request to create a new client.
#[derive(Serialize, Deserialize)]
pub struct CreateClientResponse {
    /// The public key of the created client.
    pub client_pk: ed25519::PublicKey,
    /// The client credentials that can be used to authenticate as this client.
    pub client_credentials: ClientCredentials,
    /// The time at which the client was created,
    /// in milliseconds since the UNIX epoch.
    pub created_at: TimestampMs,
    /// Every permission this client currently holds.
    ///
    /// **Unstable**: permission ids are not part of the stable API and may be
    /// renamed. Avoid matching on specific ids; prefer `scopes` instead.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effective_permissions: Vec<String>,
    /// The client's budget.
    ///
    /// [`None`] means no spending limit.
    pub budget: Option<BudgetInfo>,
}

/// A request to update the properties of an existing client.
pub struct UpdateClientRequest {
    /// The public key of the client to update.
    pub client_pk: ed25519::PublicKey,
    /// The updated label for the client.
    ///
    /// - `None`: leave the label unchanged.
    /// - `Some(None)`: clear the label.
    /// - `Some(Some(label))`: set the label.
    pub new_label: Option<Option<String>>,
    /// The updated expiration for the client.
    ///
    /// - `None`: leave the expiration unchanged.
    /// - `Some(None)`: make the client never expire. Use carefully!
    /// - `Some(Some(expires_at))`: set the expiration.
    pub new_expires_at: Option<Option<TimestampMs>>,
    /// The updated scopes for the client.
    ///
    /// If either `new_permissions` or `new_scopes` is provided, together they
    /// replace the client's complete grant; an omitted set is treated as
    /// empty. The resulting grant must contain at least one scope or
    /// permission.
    pub new_scopes: Option<BTreeSet<Scope>>,
    /// The updated extra permissions for the client, by string id
    /// (e.g. `"create_invoice"`).
    ///
    /// If either `new_permissions` or `new_scopes` is provided, together they
    /// replace the client's complete grant; an omitted set is treated as
    /// empty. The resulting grant must contain at least one scope or
    /// permission.
    ///
    /// **Unstable**: permission ids are not part of the stable API and may be
    /// renamed. Avoid matching on specific ids; prefer `scopes` instead.
    pub new_permissions: Option<BTreeSet<String>>,
    /// The updated spending limit for the client.
    ///
    /// - `None`: leave the limit unchanged.
    /// - `Some(None)`: remove the limit, and with it any reset schedule.
    /// - `Some(Some(limit))`: set the limit. Any reset schedule is kept.
    ///
    /// A limit can't switch between different fiat currencies.
    pub new_budget_limit: Option<Option<BitcoinOrFiat>>,
    /// The updated reset schedule for the client's spending limit.
    ///
    /// - `None`: leave the reset schedule unchanged.
    /// - `Some(None)`: stop the limit from resetting.
    /// - `Some(Some(reset))`: set the reset schedule. The first reset is at
    ///   the start of the next day, week, month, or year. Requires a limit.
    pub new_budget_reset: Option<Option<BudgetReset>>,
}

impl UpdateClientRequest {
    /// Build a request from explicit set/clear flags, used by wrappers whose
    /// serialization can't express the `Option<Option<_>>` fields, such as the
    /// Sidecar's JSON API, UniFFI, and the CLI.
    ///
    /// - A value and its `clear_*` flag can't both be set, e.g. `expires_at`
    ///   and `clear_expiration`.
    /// - `new_scopes` and `new_permissions` follow the field semantics above.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        client_pk: ed25519::PublicKey,
        label: Option<String>,
        clear_label: bool,
        expires_at: Option<TimestampMs>,
        clear_expiration: bool,
        budget_limit: Option<BitcoinOrFiat>,
        clear_budget: bool,
        budget_reset: Option<BudgetReset>,
        clear_budget_reset: bool,
        new_scopes: Option<BTreeSet<Scope>>,
        new_permissions: Option<BTreeSet<String>>,
    ) -> anyhow::Result<Self> {
        let new_label = helpers::set_or_clear(
            label,
            clear_label,
            "`label` and `clear_label`",
        )?;
        let new_expires_at = helpers::set_or_clear(
            expires_at,
            clear_expiration,
            "the expiration and `clear_expiration`",
        )?;
        let new_budget_limit = helpers::set_or_clear(
            budget_limit,
            clear_budget,
            "`budget_limit` and `clear_budget`",
        )?;
        let new_budget_reset = helpers::set_or_clear(
            budget_reset,
            clear_budget_reset,
            "a reset schedule and `clear_budget_reset`",
        )?;

        Ok(Self {
            client_pk,
            new_label,
            new_expires_at,
            new_scopes,
            new_permissions,
            new_budget_limit,
            new_budget_reset,
        })
    }
}

impl TryFrom<UpdateClientRequest>
    for revocable_clients::models::UpdateClientWithBudgetRequest
{
    type Error = anyhow::Error;

    fn try_from(req: UpdateClientRequest) -> anyhow::Result<Self> {
        let permissions = match (req.new_permissions, req.new_scopes) {
            (None, None) => None,
            (permissions, scopes) => Some(ClientPermissions {
                scopes: scopes
                    .unwrap_or_default()
                    .into_iter()
                    .map(scopes::Scope::from)
                    .collect(),
                permissions: permissions
                    .unwrap_or_default()
                    .into_iter()
                    .map(|id| id.parse::<scopes::Permission>())
                    .collect::<Result<_, _>>()
                    .map_err(anyhow::Error::msg)?,
            }),
        };
        let budget = match (req.new_budget_limit, req.new_budget_reset) {
            (Some(None), Some(Some(_))) => bail!(
                "Can't set a budget reset schedule while clearing the limit"
            ),
            // Clearing the limit clears its reset schedule too.
            (Some(None), _) => UpdateBudgetParams::CLEAR_BUDGET,
            (new_limit, new_reset) => {
                let (limit, currency) = match new_limit {
                    None => (None, None),
                    Some(Some(limit)) => {
                        let (limit, currency) = limit.try_into_api()?;
                        (Some(Some(limit)), Some(Some(currency)))
                    }
                    // Handled above.
                    Some(None) => unreachable!(),
                };
                let (reset_interval, interval_count, utc_offset_mins) =
                    match new_reset {
                        None => (None, None, None),
                        Some(None) => (Some(None), Some(None), Some(None)),
                        Some(Some(reset)) => {
                            let (interval, count, utc_offset_mins) =
                                reset.try_into_api()?;
                            (
                                Some(Some(interval)),
                                Some(Some(count)),
                                Some(Some(utc_offset_mins)),
                            )
                        }
                    };
                UpdateBudgetParams {
                    limit,
                    currency,
                    reset_interval,
                    interval_count,
                    utc_offset_mins,
                }
            }
        };
        Ok(Self {
            client: revocable_clients::models::UpdateClientRequest {
                pubkey: req.client_pk,
                expires_at: req.new_expires_at,
                label: req.new_label,
                permissions,
                is_revoked: None,
            },
            budget,
        })
    }
}

/// A request to permanently revoke a client, making its credentials invalid for
/// authentication. This cannot be undone.
#[derive(Serialize, Deserialize)]
pub struct RevokeClientRequest {
    /// The public key of the client to revoke.
    pub client_pk: ed25519::PublicKey,
}

/// A client's spending limit, including fees.
#[derive(Clone, Serialize, Deserialize)]
#[serde(into = "BudgetWire", try_from = "BudgetWire")]
pub struct Budget {
    /// How much the client may spend.
    pub limit: BitcoinOrFiat,
    /// When the limit resets.
    ///
    /// [`None`] means the limit never resets, so the limit applies to the
    /// client's total spending.
    pub reset: Option<BudgetReset>,
}

/// An amount, in either bitcoin or a fiat currency.
#[derive(Clone)]
pub enum BitcoinOrFiat {
    /// An amount of bitcoin.
    Bitcoin(Amount),
    /// A fiat amount.
    Fiat {
        /// The amount, e.g. `20.50`.
        amount: Decimal,
        /// The ISO 4217 currency code, e.g. `USD`. Must be uppercase.
        currency: String,
    },
}

/// A budget's reset schedule.
#[derive(Clone)]
pub struct BudgetReset {
    /// How often the limit resets. Resets happen at the start of each day,
    /// week, month, or year, and weeks start on Sunday.
    pub interval: BudgetResetInterval,
    /// The number of days, weeks, months, or years between resets, whichever
    /// `interval` specifies. Must be >= 1. For example, pass 2 with a
    /// `Weekly` `interval` to reset every other Sunday.
    ///
    /// Pass [`None`] to ignore this field, so that the limit resets every
    /// day, week, month, or year.
    pub interval_count: Option<u8>,
    /// The timezone in which resets are computed, as a UTC offset in minutes,
    /// e.g. `-300` for UTC-05:00.
    ///
    /// Pass [`None`] to use this machine's timezone.
    pub utc_offset_mins: Option<i32>,
}

impl BudgetReset {
    /// Converts into the API's reset interval, interval count, and UTC
    /// offset, applying the defaults.
    fn try_into_api(
        self,
    ) -> anyhow::Result<(BudgetResetInterval, NonZeroU8, i32)> {
        let interval_count =
            NonZeroU8::new(self.interval_count.unwrap_or(1))
                .context("Budget interval count must be at least 1")?;
        let utc_offset_mins = self
            .utc_offset_mins
            .unwrap_or_else(|| Local::now().offset().local_minus_utc() / 60);
        Ok((self.interval, interval_count, utc_offset_mins))
    }
}

/// The serialized form of [`Budget`]: the fields of [`BudgetParams`], but
/// with bitcoin amounts in sats and `"sats"` as their `currency`.
#[derive(Serialize, Deserialize)]
struct BudgetWire {
    limit: Decimal,
    currency: String,
    reset_interval: Option<BudgetResetInterval>,
    interval_count: Option<u8>,
    utc_offset_mins: Option<i32>,
}

/// The serialized form of [`BudgetInfo`]; see [`BudgetWire`].
#[derive(Serialize, Deserialize)]
struct BudgetInfoWire {
    limit: Decimal,
    currency: String,
    reset_interval: Option<BudgetResetInterval>,
    interval_count: Option<u8>,
    utc_offset_mins: Option<i32>,
    next_reset: Option<TimestampMs>,
    spendable: Decimal,
}

impl From<Budget> for BudgetWire {
    fn from(budget: Budget) -> Self {
        let (limit, currency) = budget.limit.into_wire();
        let (reset_interval, interval_count, utc_offset_mins) =
            match budget.reset {
                Some(reset) => {
                    let interval = Some(reset.interval);
                    (interval, reset.interval_count, reset.utc_offset_mins)
                }
                None => (None, None, None),
            };
        Self {
            limit,
            currency,
            reset_interval,
            interval_count,
            utc_offset_mins,
        }
    }
}

impl TryFrom<BudgetWire> for Budget {
    type Error = anyhow::Error;

    fn try_from(wire: BudgetWire) -> anyhow::Result<Self> {
        let BudgetWire {
            limit,
            currency,
            reset_interval,
            interval_count,
            utc_offset_mins,
        } = wire;
        let limit = BitcoinOrFiat::try_from_wire(limit, currency)?;
        let reset = match reset_interval {
            Some(interval) => Some(BudgetReset {
                interval,
                interval_count,
                utc_offset_mins,
            }),
            None => {
                ensure!(
                    interval_count.is_none() && utc_offset_mins.is_none(),
                    "interval_count and utc_offset_mins require reset_interval"
                );
                None
            }
        };
        Ok(Self { limit, reset })
    }
}

impl From<BudgetInfo> for BudgetInfoWire {
    fn from(info: BudgetInfo) -> Self {
        let (limit, currency) = info.limit.into_wire();
        let (spendable, _) = info.spendable.into_wire();
        let (reset_interval, interval_count, utc_offset_mins, next_reset) =
            match info.reset {
                Some(reset) => {
                    let interval = Some(reset.interval);
                    let count = Some(reset.interval_count);
                    let utc_offset_mins = Some(reset.utc_offset_mins);
                    let next_reset = Some(reset.next_reset);
                    (interval, count, utc_offset_mins, next_reset)
                }
                None => (None, None, None, None),
            };
        Self {
            limit,
            currency,
            reset_interval,
            interval_count,
            utc_offset_mins,
            next_reset,
            spendable,
        }
    }
}

impl TryFrom<BudgetInfoWire> for BudgetInfo {
    type Error = anyhow::Error;

    fn try_from(wire: BudgetInfoWire) -> anyhow::Result<Self> {
        let BudgetInfoWire {
            limit,
            currency,
            reset_interval,
            interval_count,
            utc_offset_mins,
            next_reset,
            spendable,
        } = wire;
        let spendable =
            BitcoinOrFiat::try_from_wire(spendable, currency.clone())?;
        let limit = BitcoinOrFiat::try_from_wire(limit, currency)?;
        let reset =
            match (reset_interval, interval_count, utc_offset_mins, next_reset)
            {
                (None, None, None, None) => None,
                (
                    Some(interval),
                    Some(interval_count),
                    Some(utc_offset_mins),
                    Some(next_reset),
                ) => Some(BudgetResetInfo {
                    interval,
                    interval_count,
                    utc_offset_mins,
                    next_reset,
                }),
                _ => bail!("Incomplete budget reset schedule"),
            };
        Ok(Self {
            limit,
            reset,
            spendable,
        })
    }
}

impl BitcoinOrFiat {
    /// Splits into a decimal and its currency: sats and `"sats"` for bitcoin,
    /// or the fiat amount and its ISO 4217 code.
    fn into_wire(self) -> (Decimal, String) {
        match self {
            Self::Bitcoin(amount) => (amount.sats(), "sats".to_owned()),
            Self::Fiat { amount, currency } => (amount, currency),
        }
    }

    /// The inverse of [`Self::into_wire`].
    fn try_from_wire(
        amount: Decimal,
        currency: String,
    ) -> anyhow::Result<Self> {
        if currency == "sats" {
            let sats =
                Amount::try_from_sats(amount).context("Invalid sats amount")?;
            return Ok(Self::Bitcoin(sats));
        }
        Ok(Self::Fiat { amount, currency })
    }

    /// Converts into the API's amount and [`BudgetCurrency`]. Bitcoin amounts
    /// are in BTC, not sats.
    fn try_into_api(self) -> anyhow::Result<(Decimal, BudgetCurrency)> {
        match self {
            Self::Bitcoin(amount) =>
                Ok((amount.btc(), BudgetCurrency::Bitcoin)),
            Self::Fiat { amount, currency } => {
                let code =
                    IsoCurrencyCode::from_str(&currency).map_err(|e| {
                        anyhow!("Invalid fiat currency {currency:?}: {e}")
                    })?;
                ensure!(
                    code != IsoCurrencyCode::BTC,
                    "\"BTC\" is not a fiat currency; \
                     denominate Bitcoin budgets in sats"
                );
                Ok((amount, BudgetCurrency::Fiat(code)))
            }
        }
    }

    /// The inverse of [`Self::try_into_api`].
    fn try_from_api(
        amount: Decimal,
        currency: BudgetCurrency,
    ) -> anyhow::Result<Self> {
        match currency {
            BudgetCurrency::Bitcoin => {
                // Converting from BTC leaves trailing zeros, so 0.001 BTC
                // would print as "100000.000" sats. Rebuilding from the whole
                // msat count drops them.
                let amount = Amount::try_from_btc(amount)
                    .context("Node returned an invalid BTC amount")?;
                Ok(Self::Bitcoin(Amount::from_msat(amount.msat())))
            }
            BudgetCurrency::Fiat(currency) => Ok(Self::Fiat {
                amount,
                currency: currency.to_string(),
            }),
        }
    }
}

impl TryFrom<Budget> for BudgetParams {
    type Error = anyhow::Error;

    fn try_from(budget: Budget) -> anyhow::Result<Self> {
        let (limit, currency) = budget.limit.try_into_api()?;
        let (reset_interval, interval_count, utc_offset_mins) =
            match budget.reset {
                Some(reset) => {
                    let (interval, count, utc_offset_mins) =
                        reset.try_into_api()?;
                    (Some(interval), Some(count), Some(utc_offset_mins))
                }
                None => (None, None, None),
            };
        Ok(Self {
            limit: Some(limit),
            currency: Some(currency),
            reset_interval,
            interval_count,
            utc_offset_mins,
        })
    }
}

// --- User settings --- //

/// The user's node settings.
///
/// ## Supported settings
///
/// ### Auto-withdraw
///
/// Set `auto_withdraw_threshold` and `auto_withdraw_destination` to run
/// auto-withdrawals.
///
/// While online, the node periodically checks its total balance (on-chain and
/// Lightning), and once the balance exceeds `auto_withdraw_threshold`, the node
/// withdraws all funds to `auto_withdraw_destination`.
///
/// Auto-withdrawals wait while on-chain fees are high.
///
/// Set `auto_withdraw_paused` to pause auto-withdrawals.
///
/// ### Preferred fiat currency
///
/// Set a `preferred_fiat_currency` for the node to default to when needed.
/// Apps such as the Lexe app may also use it, e.g. to display fiat amounts.
#[derive(Serialize, Deserialize)]
pub struct UserSettings {
    /// Where auto-withdrawals are sent. `None` if not set.
    pub auto_withdraw_destination: Option<AutoWithdrawDestination>,
    /// Whether auto-withdrawals are paused.
    pub auto_withdraw_paused: bool,
    /// The total balance above which auto-withdrawal runs. At least 100,000
    /// sats. `None` if not set.
    pub auto_withdraw_threshold: Option<Amount>,
    /// The preferred fiat currency, as an ISO 4217 code. `None` if never set.
    pub preferred_fiat_currency: Option<String>,
}

impl From<command::UserSettings> for UserSettings {
    fn from(settings: command::UserSettings) -> Self {
        Self {
            auto_withdraw_destination: settings.auto_withdraw_destination,
            auto_withdraw_paused: settings.auto_withdraw_paused,
            auto_withdraw_threshold: settings.auto_withdraw_threshold,
            preferred_fiat_currency: settings
                .preferred_fiat_currency
                .map(|code| code.as_str().to_owned()),
        }
    }
}

/// A request to update the user's node settings. See [`UserSettings`] for the
/// supported settings.
pub struct UpdateUserSettingsRequest {
    /// The updated auto-withdraw destination.
    ///
    /// - `None`: leave the destination unchanged.
    /// - `Some(None)`: clear the destination.
    /// - `Some(Some(destination))`: set the destination. Requires the
    ///   `close_channel` and `pay_onchain` permissions, and a client with no
    ///   spending limit.
    pub new_auto_withdraw_destination: Option<Option<AutoWithdrawDestination>>,
    /// Pause or resume auto-withdrawals.
    ///
    /// - `None`: leave unchanged.
    /// - `Some(true)`: pause.
    /// - `Some(false)`: resume. Requires the `close_channel` and `pay_onchain`
    ///   permissions, and a client with no spending limit.
    pub new_auto_withdraw_paused: Option<bool>,
    /// The updated auto-withdraw threshold.
    ///
    /// - `None`: leave the threshold unchanged.
    /// - `Some(None)`: clear the threshold.
    /// - `Some(Some(threshold))`: set the threshold. Requires the
    ///   `close_channel` and `pay_onchain` permissions, and a client with no
    ///   spending limit.
    ///
    /// Must be at least 100,000 sats.
    pub new_auto_withdraw_threshold: Option<Option<Amount>>,
    /// The updated preferred fiat currency, as an ISO 4217 code, e.g. `"USD"`.
    /// Must be uppercase. `None` leaves it unchanged.
    pub new_preferred_fiat_currency: Option<String>,
}

// If this breaks, update the `UserSettings` and `UpdateUserSettingsRequest`
// docs above.
const_assert_usize_eq!(
    command::UserSettings::MIN_AUTO_WITHDRAW_THRESHOLD_SATS as usize,
    100_000
);

impl UpdateUserSettingsRequest {
    /// Build a request from explicit set/clear flags, for wrappers whose
    /// serialization can't express the `Option<Option<_>>` fields. A value and
    /// its `clear_*` flag can't both be set.
    pub fn new(
        auto_withdraw_destination: Option<AutoWithdrawDestination>,
        clear_auto_withdraw_destination: bool,
        new_auto_withdraw_paused: Option<bool>,
        auto_withdraw_threshold: Option<Amount>,
        clear_auto_withdraw_threshold: bool,
        new_preferred_fiat_currency: Option<String>,
    ) -> anyhow::Result<Self> {
        let new_auto_withdraw_destination = helpers::set_or_clear(
            auto_withdraw_destination,
            clear_auto_withdraw_destination,
            "the destination and `clear_auto_withdraw_destination`",
        )?;
        let new_auto_withdraw_threshold = helpers::set_or_clear(
            auto_withdraw_threshold,
            clear_auto_withdraw_threshold,
            "the threshold and `clear_auto_withdraw_threshold`",
        )?;

        Ok(Self {
            new_auto_withdraw_destination,
            new_auto_withdraw_paused,
            new_auto_withdraw_threshold,
            new_preferred_fiat_currency,
        })
    }
}

impl TryFrom<UpdateUserSettingsRequest> for command::UpdateUserSettingsRequest {
    type Error = anyhow::Error;

    fn try_from(req: UpdateUserSettingsRequest) -> anyhow::Result<Self> {
        let preferred_fiat_currency = req
            .new_preferred_fiat_currency
            .map(|code| code.parse::<IsoCurrencyCode>())
            .transpose()
            .context("Invalid fiat currency code")?;
        Ok(Self {
            auto_withdraw_destination: req.new_auto_withdraw_destination,
            auto_withdraw_paused: req.new_auto_withdraw_paused,
            auto_withdraw_threshold: req.new_auto_withdraw_threshold,
            preferred_fiat_currency,
        })
    }
}

mod helpers {
    use super::*;

    /// The `Option<Option<_>>` for a `value` and its `clear` flag:
    /// `Some(None)` clears the field and `None` leaves it unchanged. Errors if
    /// both are set, naming them `what`.
    pub(super) fn set_or_clear<T>(
        value: Option<T>,
        clear: bool,
        what: &str,
    ) -> anyhow::Result<Option<Option<T>>> {
        ensure!(!(clear && value.is_some()), "Set only one of {what}");
        Ok(if clear { Some(None) } else { value.map(Some) })
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn update_client_req_from_flags() {
        let pk = ed25519::PublicKey::from_str(
            "b484a4890b47358ee68684bcd502d2eefa1bc66cc0f8ac2e5f06384676be74eb",
        )
        .unwrap();
        let ts = TimestampMs::from_millis(1_772_349_163_000).unwrap();
        let build = |label, clear, expires_at, never| {
            UpdateClientRequest::new(
                pk, label, clear, expires_at, never, None, false, None, false,
                None, None,
            )
        };

        // Set: `Some(Some(_))`. Clear: `Some(None)`. Unchanged: `None`.
        let set = build(Some("hi".into()), false, Some(ts), false).unwrap();
        assert_eq!(set.new_label, Some(Some("hi".into())));
        assert_eq!(set.new_expires_at, Some(Some(ts)));

        let clear = build(None, true, None, true).unwrap();
        assert_eq!(clear.new_label, Some(None));
        assert_eq!(clear.new_expires_at, Some(None));

        let unchanged = build(None, false, None, false).unwrap();
        assert_eq!(unchanged.new_label, None);
        assert_eq!(unchanged.new_expires_at, None);

        // Conflicting set + clear flags are rejected.
        assert!(build(Some("hi".into()), true, None, false).is_err());
        assert!(build(None, false, Some(ts), true).is_err());
    }

    #[test]
    fn update_client_req_permissions() {
        let client_pk = ed25519::PublicKey::from_str(
            "b484a4890b47358ee68684bcd502d2eefa1bc66cc0f8ac2e5f06384676be74eb",
        )
        .unwrap();
        let build = |new_permissions, new_scopes| UpdateClientRequest {
            client_pk,
            new_expires_at: None,
            new_label: None,
            new_permissions,
            new_scopes,
            new_budget_limit: None,
            new_budget_reset: None,
        };
        let convert = |req| {
            revocable_clients::models::UpdateClientWithBudgetRequest::try_from(
                req,
            )
            .unwrap()
            .client
            .permissions
            .unwrap()
        };

        let req =
            build(Some(BTreeSet::from(["create_invoice".to_owned()])), None);
        let permissions = convert(req);
        assert!(permissions.scopes.is_empty());
        assert_eq!(
            permissions.permissions,
            BTreeSet::from([scopes::Permission::CreateInvoice]),
        );

        let req = build(
            Some(BTreeSet::from(["create_invoice".to_owned()])),
            Some(BTreeSet::from([Scope::ReadInfo])),
        );
        let permissions = convert(req);
        assert_eq!(
            permissions.scopes,
            BTreeSet::from([scopes::Scope::ReadInfo]),
        );
        assert_eq!(
            permissions.permissions,
            BTreeSet::from([scopes::Permission::CreateInvoice]),
        );

        let req = build(Some(BTreeSet::from(["invalid".to_owned()])), None);
        assert!(
            revocable_clients::models::UpdateClientWithBudgetRequest::try_from(
                req
            )
            .is_err()
        );
    }

    /// `pay_invoice` validates its `lud12_comment` like the other notes.
    #[test]
    fn pay_invoice_req_lud12_comment() {
        let invoice = Invoice::from_str(
            "lnbc1gcssw9pdqqpp54dkfmzgm5cqz4hzz24mpl7xtgz55dsuh430ap4rlugvywlm\
             4syhqsp5qqtk8n0x2wa6ajl32mp6hj8u9vs55s5lst4s2rws3he4622w08es9qyy\
             sgqcqypt3ffpp36sw424yacusmj3hy32df9g97nlwm0a3e0yxw4nd8uau2zdw85l\
             fl5w0h3mggd5g3qswxr9lje0el8g98vul9yec59gf0zxu3eg9rhda09ducxpupsf\
             h36ks9jez7aamsn7hpkxqpw2xyek",
        )
        .unwrap();
        let build = |lud12_comment: Option<&str>| PayInvoiceRequest {
            invoice: invoice.clone(),
            fallback_amount: Some(Amount::from_sats_u32(1000)),
            lud12_comment: lud12_comment.map(str::to_owned),
            personal_note: None,
            partner_pk: None,
            partner_prop_fee: None,
            partner_base_fee: None,
            metadata: None,
            fee_limit: None,
        };
        let convert = |req| command::PayInvoiceRequest::try_from(req);

        let req = convert(build(Some("hi"))).unwrap();
        assert_eq!(req.lud12_comment.as_deref(), Some("hi"));

        let req = convert(build(None)).unwrap();
        assert_eq!(req.lud12_comment, None);

        // Like other notes, an empty comment is rejected.
        assert!(convert(build(Some(""))).is_err());
    }
}
