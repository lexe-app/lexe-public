use std::{
    borrow::Cow,
    collections::HashSet,
    fmt::{self, Display},
    num::NonZeroU64,
    str::FromStr,
    sync::Arc,
};

use anyhow::{Context, anyhow, bail, ensure};
use bitcoin::{
    address::NetworkUnchecked,
    hashes::{Hash, sha256},
};
use lexe_byte_array::ByteArray;
#[cfg(any(test, feature = "test-utils"))]
use lexe_common::test_utils::arbitrary;
use lexe_common::{
    api::user::UserPk,
    ln::{amount::Amount, hashes::Txid, priority::ConfirmationPriority},
    ppm::Ppm,
    time::TimestampMs,
};
use lexe_crypto::{
    ed25519,
    rng::{RngCore, ThreadFastRng},
};
use lexe_logger::debug_panic_release_log;
use lexe_serde::{base64_or_bytes, hexstr_or_bytes};
use lexe_std::const_assert_mem_size;
#[cfg(any(test, feature = "test-utils"))]
use proptest::{
    option,
    prelude::Just,
    prop_oneof,
    strategy::{BoxedStrategy, Strategy, Union},
};
#[cfg(any(test, feature = "test-utils"))]
use proptest_derive::Arbitrary;
use ref_cast::RefCast;
use rust_decimal::Decimal;
use serde::{Deserialize, Deserializer, Serialize, de};
use serde_json::value::RawValue;
use serde_with::{DeserializeFromStr, SerializeDisplay};
#[cfg(test)]
use strum::VariantArray;
use tracing::warn;

use crate::{
    models::nwc::NostrPk,
    types::{invoice::Invoice, offer::Offer},
    vfs::VfsFile,
};

// --- Top-level payment types --- //

/// User-facing payment details for any kind of payment, as displayed in the
/// Lexe app and returned by Lexe APIs.
//
// Essentially the `Payment` type flattened out such that each field is the
// result of the corresponding `Payment` getter.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
pub struct BasicPaymentV2 {
    // --- Identifier and basic info fields --- //
    ///
    /// Payment identifier; globally unique from the user's perspective.
    pub id: PaymentId,

    /// The ids of payments related to this payment.
    #[cfg_attr(
        any(test, feature = "test-utils"),
        proptest(strategy = "arbitrary::any_hashset::<PaymentId>()")
    )]
    #[serde(default, skip_serializing_if = "HashSet::is_empty")]
    pub related_ids: HashSet<PaymentId>,

    /// Payment kind: Application-level purpose of this payment.
    pub kind: PaymentKind,

    /// The payment direction: `Inbound`, `Outbound`, or `Info`.
    pub direction: PaymentDirection,

    /// (Lightning payments only) The payment hash.
    //
    // Added in `node-v0.9.5`. `BasicPaymentV2`s fetched from or persisted by
    // older nodes may not have this field populated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hash: Option<PaymentHash>,

    /// (Lightning payments only) The payment preimage.
    /// Serves as proof-of-payment for outbound payments.
    /// For inbound payments, only populated if the payment succeeded.
    //
    // Added in `node-v0.9.5`. `BasicPaymentV2`s fetched from or persisted by
    // older nodes may not have this field populated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preimage: Option<PaymentPreimage>,

    /// (Offer payments only) The id of the BOLT12 offer used in this payment.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offer_id: Option<OfferId>,

    /// (Onchain payments only) The original txid.
    // NOTE: we're duplicating the txid here for onchain receives because its
    // less error prone to use, esp. for external API consumers.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub txid: Option<Txid>,

    // --- Amounts --- //
    ///
    /// The amount of this payment.
    ///
    /// - If this is a completed inbound invoice payment, this is the amount we
    ///   received.
    /// - If this is a pending or failed inbound inbound invoice payment, this
    ///   is the amount encoded in our invoice, which may be null.
    /// - For all other payment types, an amount is always included.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub amount: Option<Amount>,

    // --- Fees --- //
    ///
    /// The fees for this payment.
    ///
    /// Use this whenever you need a singular value to display.
    // Renamed in node-v0.8.10.
    // Can be removed only after *all* payments have migrated to payments v2.
    #[serde(rename = "fees", alias = "fee")]
    pub fee: Amount,

    /* TODO(max): Implement JIT channel fees
    /// (Inbound payments only) The portion of the skimmed amount that was used
    /// to cover the on-chain fees incurred by a JIT channel opened to receive
    /// this payment. Zero if no channel fees were incurred.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channel_fee: Option<Amount>,
    */
    /// The partner's user_pk, if the fees for this payment were set by a Lexe
    /// partner, instead of using Lexe's default fees.
    // Added in `node-v0.9.6`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub partner_pk: Option<UserPk>,

    /// The proportional fee set by the partner.
    // Added in `node-v0.9.6`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub partner_prop_fee: Option<Ppm>,

    /// The base fee set by the partner.
    // Added in `node-v0.9.6`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub partner_base_fee: Option<Amount>,

    // --- Status --- //
    ///
    /// General payment status: pending, completed, or failed.
    pub status: PaymentStatus,

    /// The payment status as a human-readable string. These strings are
    /// customized per payment type, e.g. "invoice generated", "timed out"
    #[cfg_attr(
        any(test, feature = "test-utils"),
        proptest(strategy = "arbitrary::any_string()")
    )]
    pub status_str: String,

    // --- Payment methods --- //
    ///
    /// (Onchain only) The address we sent to or received on.
    #[cfg_attr(
        any(test, feature = "test-utils"),
        proptest(
            strategy = "arbitrary::any_option_arc_mainnet_addr_unchecked()"
        )
    )]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub address: Option<Arc<bitcoin::Address<NetworkUnchecked>>>,

    /// (Invoice payments only) The BOLT11 invoice used in this payment.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invoice: Option<Arc<Invoice>>,

    /// (Outbound offer payments only) The BOLT12 offer used in this payment.
    /// Until we store offers out-of-line, this is not yet available for
    /// inbound offer payments.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offer: Option<Arc<Offer>>,

    /// The on-chain transaction, if there is one.
    /// Always [`Some`] for on-chain sends and receives.
    #[cfg_attr(
        any(test, feature = "test-utils"),
        proptest(strategy = "arbitrary::any_option_arc_raw_tx()")
    )]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tx: Option<Arc<bitcoin::Transaction>>,

    // --- Notes and sender/receiver identifiers --- //
    ///
    /// The Lexe SDK client which created this payment. (Inbound offer payments
    /// aren't tracked yet.) [`None`] means root seed authentication or an NWC
    /// client was used, or the client was never recorded.
    // Added in `node-v0.10.5`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_pk: Option<ed25519::PublicKey>,

    /// The NWC client which created this payment. Never set together with
    /// `client_pk`.
    // Added in `node-v0.10.10`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nwc_client_pk: Option<NostrPk>,

    /// (Offer payments only) The payer's self-reported human-readable name.
    #[cfg_attr(
        any(test, feature = "test-utils"),
        proptest(strategy = "arbitrary::any_option_simple_string()")
    )]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payer_name: Option<String>,

    /// (Offer payments, LNURL-pay invoices) A payer-provided message for this
    /// payment.
    #[cfg_attr(
        any(test, feature = "test-utils"),
        proptest(strategy = "arbitrary::any_option_simple_string()")
    )]
    #[serde(skip_serializing_if = "Option::is_none")]
    // compat: Alias added in node-v0.9.7
    #[serde(rename = "payer_note", alias = "message")]
    pub message: Option<String>,

    /// An optional personal note which a user can attach to any payment. A
    /// note can always be added or modified when a payment already exists,
    /// but this may not always be possible at creation time. These
    /// differences are documented below:
    ///
    /// - Onchain send: The user has the option to set this at creation time.
    /// - Onchain receive: The user can only add a note after the onchain
    ///   receive has been detected.
    ///
    /// - Inbound invoice payments: Since a user-provided description is
    ///   already required when creating an invoice, at invoice creation time
    ///   this field is not exposed to the user and is simply initialized to
    ///   [`None`]. Useful primarily if a user wants to update their note
    ///   later.
    /// - Inbound offer reusable payments and Inbound spontaneous payment:
    ///   There is no way for users to add the note at receive time, so this
    ///   field can only be added or updated later.
    ///
    /// - Outbound invoice payments: Since the receiver sets the invoice
    ///   description, which might just be a useless 🍆 emoji, the user has the
    ///   option to add this note at the time of invoice payment.
    /// - Outbound spontaneous payment: Since there is no invoice description
    ///   field, the user has the option to set this at payment creation time.
    #[cfg_attr(
        any(test, feature = "test-utils"),
        proptest(strategy = "arbitrary::any_option_string()")
    )]
    #[serde(skip_serializing_if = "Option::is_none")]
    // compat: Alias added in node-v0.9.7
    #[serde(rename = "note", alias = "personal_note")]
    pub personal_note: Option<String>,

    /// Opaque JSON the payment's creator attached, returned as-is.
    // compat: Added in node-v0.10.10
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<OpaqueMetadata>,

    // --- Other --- //
    ///
    /// (Onchain send only) The confirmation priority used for this payment.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub priority: Option<ConfirmationPriority>,

    /// (Inbound offer reusable only) The number of items the payer bought.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quantity: Option<NonZeroU64>,

    /// (Onchain payments only) The txid of the replacement tx, if one exists.
    #[serde(skip_serializing_if = "Option::is_none")]
    // Renamed in node-v0.8.10.
    // Can be removed only after *all* payments have migrated to payments v2.
    #[serde(rename = "replacement", alias = "replacement_txid")]
    pub replacement_txid: Option<Txid>,

    // --- Timestamps --- //
    ///
    /// The invoice or offer expiry time.
    /// `None` otherwise, or if the timestamp overflows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<TimestampMs>,

    /// When this payment was finalized (completed or failed).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finalized_at: Option<TimestampMs>,

    /// When this payment was created.
    pub created_at: TimestampMs,

    /// When this payment was last updated.
    pub updated_at: TimestampMs,
}

// Debug the size_of `BasicPaymentV2`
const_assert_mem_size!(BasicPaymentV2, 640);

/// An upgradeable version of [`Option<BasicPaymentV2>`].
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MaybeBasicPaymentV2 {
    pub maybe_payment: Option<BasicPaymentV2>,
}

/// An upgradeable version of [`Vec<BasicPaymentV2>`].
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct VecBasicPaymentV2 {
    pub payments: Vec<BasicPaymentV2>,
}

/// The old version of [`BasicPaymentV2`]; see [`BasicPaymentV2`] for docs.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
pub struct BasicPaymentV1 {
    pub index: PaymentCreatedIndex,
    // What is now "payment rail" we used to refer to as "payment kind"
    #[serde(rename = "kind")]
    pub rail: PaymentRail,
    pub direction: PaymentDirection,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invoice: Option<Arc<Invoice>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offer_id: Option<OfferId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offer: Option<Arc<Offer>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub txid: Option<Txid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replacement: Option<Txid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub amount: Option<Amount>,
    pub fees: Amount,
    pub status: PaymentStatus,
    #[cfg_attr(
        any(test, feature = "test-utils"),
        proptest(strategy = "arbitrary::any_string()")
    )]
    pub status_str: String,
    #[cfg_attr(
        any(test, feature = "test-utils"),
        proptest(strategy = "arbitrary::any_option_string()")
    )]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finalized_at: Option<TimestampMs>,
}

// Debug the size_of `BasicPaymentV1`
const_assert_mem_size!(BasicPaymentV1, 296);

/// An upgradeable version of [`Vec<BasicPaymentV1>`].
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct VecBasicPaymentV1 {
    pub payments: Vec<BasicPaymentV1>,
}

/// An encrypted payment, as represented in the DB.
/// V1 has an extremely inefficient JSON encoding, so we're migrating from it.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct DbPaymentV1 {
    pub id: String,
    pub status: String,
    pub data: Vec<u8>,
    pub created_at: i64,
}

/// An upgradeable version of [`Vec<DbPaymentV1>`].
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct VecDbPaymentV1 {
    pub payments: Vec<DbPaymentV1>,
}

/// An encrypted payment, as represented in the DB.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct DbPaymentV2 {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<Cow<'static, str>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction: Option<Cow<'static, str>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amount: Option<Amount>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fee: Option<Amount>,
    // Conceptually, this struct is flattened when inserted into the DB
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub partner: Option<PartnerFeeFields>,
    pub status: Cow<'static, str>,
    #[serde(with = "base64_or_bytes")]
    pub data: Vec<u8>,
    /// (LN payments only) The plaintext payment preimage, which serves as a
    /// proof-of-payment. Serves LNURL-verify (LUD-21).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preimage: Option<PaymentPreimage>,
    #[serde(default = "default_version")]
    pub version: i16,
    pub created_at: i64,
    pub updated_at: i64,
}

fn default_version() -> i16 {
    1
}

/// An upgradeable version of [`Option<DbPaymentV2>`].
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MaybeDbPaymentV2 {
    pub maybe_payment: Option<DbPaymentV2>,
}

/// An upgradeable version of [`Vec<DbPaymentV2>`].
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct VecDbPaymentV2 {
    pub payments: Vec<DbPaymentV2>,
}

/// An encrypted payment metadata, as represented in the DB.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct DbPaymentMetadata {
    pub id: String,
    #[serde(with = "base64_or_bytes")]
    pub data: Vec<u8>,
    pub updated_at: i64,
}

/// An upgradeable version of [`Option<DbPaymentMetadata>`].
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MaybeDbPaymentMetadata {
    pub maybe_metadata: Option<DbPaymentMetadata>,
}

/// An upgradeable version of [`Vec<DbPaymentMetadata>`].
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct VecDbPaymentMetadata {
    pub metadatas: Vec<DbPaymentMetadata>,
}

/// A payment upsert with optional metadata.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct DbPaymentWithMetadata {
    pub payment: DbPaymentV2,
    /// If absent, any existing metadata is left unchanged.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata: Option<DbPaymentMetadata>,
}

/// Request to atomically upsert a payment, its optional metadata, and
/// optional VFS files.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct UpsertPaymentWithMetadataRequest {
    pub payment: DbPaymentV2,
    /// If absent, any existing metadata is left unchanged.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata: Option<DbPaymentMetadata>,
    /// VFS files to upsert atomically with the payment.
    // compat: Remove this `default` once all nodes are node-v0.10.8+.
    #[serde(default)]
    pub files: Vec<VfsFile>,
}

/// Request to atomically upsert a batch of payments, their optional
/// metadata, and optional VFS files.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct UpsertPaymentWithMetadataBatchRequest {
    pub payments: Vec<DbPaymentWithMetadata>,
    /// VFS files to upsert atomically with the payments.
    // compat: Remove this `default` once all nodes are node-v0.10.8+.
    #[serde(default)]
    pub files: Vec<VfsFile>,
}

/// The protocol used to fulfill a payment: `"onchain"`, `"invoice"`,
/// `"offer"`, `"spontaneous"`, etc.
#[derive(Clone, Debug, Eq, PartialEq, DeserializeFromStr)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
pub enum PaymentRail {
    Onchain,
    Invoice,
    Offer,
    Spontaneous,
    WaivedFee,
    /// Unknown rail; used for forward compatibility.
    Unknown(
        #[cfg_attr(
            any(test, feature = "test-utils"),
            proptest(strategy = "arbitrary::any_string().prop_map(Box::from)")
        )]
        Box<str>,
    ),
}

/// A fine-grained category for a payment. Useful for filtering payment history
/// and analytics (e.g. regular Lightning payments vs. waived channel fees).
///
/// Each [`PaymentKind`] maps to exactly one parent [`PaymentRail`] via
/// [`PaymentKind::rail()`].
//
// In Lexe's DB, payment information is encrypted, but this type is exposed.
// This is because without this type, the DB cannot identify which payments are
// relevant to application level queries like
//
// - "Show me my last N liquidity fee payments from this index"
// - "Show me my history of channel opens and closes"
// - "Show me the last N times I paid a channel fee."
//
// These payment kinds are also useful for accounting and analytics, allowing
// users to breakdown their payments history using fine-grained categories.
//
// When implementing new kind of payment flows, err on the side of adding a new
// [`PaymentKind`] for it, instead of incorporating it into an existing kind.
// We can always add another OR in a WHERE clause, but cannot easily separate
// out data once it has already been unified.
//
// NOTE: When adding a variant, add a representative mock payment for it in the
// app's `mocks.dart` so its list/detail UI can be previewed in design mode.
#[rustfmt::skip]
#[derive(Clone, Debug, Eq, PartialEq, DeserializeFromStr)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
pub enum PaymentKind {
    // --- Generic kind or Legacy --- //

    /// A regular on-chain send or receive.
    /// All v1 on-chain payments which had no kind are given this kind.
    Onchain, // rail: Onchain

    /// A regular Lightning send or receive.
    /// All v1 invoice payments which had no kind are given this kind.
    Invoice, // rail: Invoice

    /// A regular Lightning offer payment.
    /// All v1 offer payments which had no kind are given this kind.
    Offer, // rail: Offer

    /// A regular Lightning spontaneous payment.
    /// All v1 spontaneous payments which had no kind are given this kind.
    Spontaneous, // rail: Spontaneous

    // TODO(phlip9): splicing. Add a splice payment kind.
    // Splice, // rail: Splice

    // TODO(phlip9): splicing. Think about inbound vs outbound channel opens.
    // Post-splicing, it seems we should only worry about inbound channel
    // opens, since the user will never use on-chain funds to open a
    // second channel (they would only splice into an existing channel)?
    // <https://app.clickup.com/t/86a5nr7h9>
    //
    // /// A channel open.
    // ChannelOpen, // rail: Channel

    // /// A channel close.
    // ChannelClose, // rail: Channel

    // --- General --- //

    /// A channel fee that would have been paid but was waived.
    WaivedChannelFee, // rail: WaivedFee

    /// A liquidity fee that would have been paid but was waived.
    WaivedLiquidityFee, // rail: WaivedFee

    /// A buy funded via Cash App, where the app mints a BOLT11 invoice to
    /// receive the bought funds.
    BuyCashApp, // rail: Invoice

    /// A payment to or from a Lightning Address.
    LightningAddress, // rail: Invoice

    /// A payment to or from a BIP353 Human Bitcoin Address.
    HumanBitcoinAddress, // rail: Offer

    /// Revenue share paid out to a partner for the partner fees they charged.
    PartnerFeePayout, // rail: Invoice

    /// An auto-withdrawal sent as an on-chain sweep.
    AutoWithdrawOnchain, // rail: Onchain

    /// An on-chain receive to an exclusive address.
    ExclusiveAddress, // rail: Onchain

    // /// A routing fee that would have been paid but was waived.
    // WaivedRoutingFee, // rail: WaivedFee

    // /// A payment to cover the on-chain costs of an inbound channel.
    // ChannelFeePayment, // rail: Spontaneous

    // /// An interest payment on our current amount of inbound liquidity.
    // LiquidityFeePayment, // rail: Spontaneous

    // TODO(phlip9): splicing. Implement liquidity adjustment payments.
    // /// A payment to cover the on-chain costs of changing the size of our
    // /// channel, typically to adjust our amount of inbound liquidity.
    // ///
    // /// Paid when:
    // /// - We want to increase our inbound liquidity (LSP splices in)
    // /// - We want to decrease our inbound liquidity (LSP splices out)
    // LiquidityAdjustmentPayment, // rail: Spontaneous

    // /// Referral fees earned from users we referred.
    // ReferralFeePayout, // rail: Spontaneous

    // --- Fallback --- //

    /// Unknown kind; used for forward compatibility.
    Unknown(
        #[cfg_attr(
            any(test, feature = "test-utils"),
            proptest(strategy = "arbitrary::any_bounded_string(\
                PaymentKind::MAX_UNKNOWN_LEN).prop_map(Box::from)")
        )]
        Box<str>,
    ),
}

/// The direction of a payment: `"inbound"`, `"outbound"`, or `"info"`.
#[derive(Copy, Clone, Debug, Eq, PartialEq, DeserializeFromStr)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
#[cfg_attr(test, derive(VariantArray))]
pub enum PaymentDirection {
    /// Inbound payment; we received money and our balance increased.
    Inbound,
    /// Outbound payment; we spent money and our balance decreased.
    Outbound,
    /// A journal entry which didn't increase or decrease our balance.
    Info,
}

/// The status of a payment: `"pending"`, `"completed"`, or `"failed"`.
///
/// Useful for filtering payments in a list view. For a human-readable status
/// message specific to each payment type, use `Payment::status_msg`.
//
// Not suitable for getting detailed information about a specific payment; in
// this case, use the payment-specific status enum or `status_str()` instead.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[derive(DeserializeFromStr)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
#[cfg_attr(test, derive(VariantArray))]
pub enum PaymentStatus {
    Pending,
    Completed,
    Failed,
}

// --- Lexe newtypes --- //

/// A unique, ordered payment identifier: `(created_at, payment_id)`.
///
/// Essentially a `(TimestampMs, PaymentId)` which:
/// 1) retains uniqueness per payment, and
/// 2) is ordered first by `created_at` timestamp and then by [`PaymentId`].
///
/// String-serialized as `<created_at>-<id>`, e.g.:
///     "0002683862736062841-ln_003dd23aec576e7d0d85aa991ff9c2dc471fd7c863ff31b93bfbb02836eb56b5".
///
/// The string's lexicographic order matches the struct's [`Ord`].
///
/// Recommendation to SDK users: Prefer this as the primary identifier for a
/// payment, as you can degenerate it into a `String` while retaining
/// timestamp-based lexicographic sorting for free, e.g. `BTreeMap<String,
/// Payment>` or `BTreeMap<PaymentCreatedIndex, Payment>`. Fall back to the
/// inner [`PaymentId`] only if that's all you have, e.g. a BOLT 11 invoice's
/// payment hash.
//
// String-serialized ordering is equivalent to the unserialized ordering,
// since `created_at` is zero-padded to 19 digits.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
#[derive(SerializeDisplay, DeserializeFromStr)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
pub struct PaymentCreatedIndex {
    pub created_at: TimestampMs,
    pub id: PaymentId,
}

/// A unique, ordered payment identifier: `(updated_at, payment_id)`.
///
/// Like [`PaymentCreatedIndex`], but ordered by `updated_at`, which changes
/// on every update, so it serves as a cursor over updates rather than as a
/// key.
///
/// String-serialized as `u<updated_at>-<id>`, e.g.:
///     "u0002683862736062841-ln_003dd23aec576e7d0d85aa991ff9c2dc471fd7c863ff31b93bfbb02836eb56b5".
//
// String-serialized ordering is equivalent to the unserialized ordering.
// The 'u' prefix prevents confusing a PaymentUpdatedIndex with a
// PaymentCreatedIndex.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
#[derive(SerializeDisplay, DeserializeFromStr)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
pub struct PaymentUpdatedIndex {
    pub updated_at: TimestampMs,
    pub id: PaymentId,
}

/// A globally unique identifier for any payment (Lightning or on-chain).
/// Serialized as `"<prefix>_<hex>"`, e.g. `"ln_3ddc..."` or `"os_0a19..."`.
///
/// Prefixes: `ln` (Lightning), `or` (on-chain receive), `os` (on-chain send),
/// `fr` (offer receive), `fs` (offer send).
///
/// Most SDK APIs take a [`PaymentCreatedIndex`], which embeds this id and
/// should be preferred where available.
//
// - Lightning inbound+outbound invoice+spontaneous payments use their
//   [`PaymentHash`] as their id. TODO(phlip9): inbound spontaneous payments
//   should use `LnClaimId` as their id.
// - Lightning _reusable_ inbound offer payments use the [`LnClaimId`] as their
//   id.
// - Lightning _single-use_ inbound offer payments use the [`OfferId`] as their
//   id. TODO(phlip9): impl
// - Lightning outbound offer payments use a [`ClientPaymentId`] as their id.
// - On-chain sends use a [`ClientPaymentId`] as their id.
// - On-chain receives use their [`Txid`] as their id.
//
// NOTE that this is NOT a drop-in replacement for LDK's
// `lightning::ln::channelmanager::PaymentId`, since that type is
// Lightning-specific, whereas this `PaymentId` is not.
// TODO(phlip9): bolt12 refunds
#[derive(Copy, Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
#[derive(SerializeDisplay, DeserializeFromStr)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
pub enum PaymentId {
    // NOTE: the enum order is important. `PaymentId::prefix()` determines
    // the order ("fi" < .. < "os").
    // Added `Offer*` variants in `node-v0.7.8`
    // TODO(phlip9): single-use offer payments would require a different id
    // OfferRecvInvoice(OfferId),  // "fi"
    OfferRecvReusable(LnClaimId), // "fr"
    OfferSend(ClientPaymentId),   // "fs"
    Lightning(PaymentHash),       // "ln"
    OnchainRecv(Txid),            // "or"
    OnchainSend(ClientPaymentId), // "os"
}

/// A unique, client-generated ID used by `pay_offer` and `pay_onchain` for
/// idempotency.
///
/// Use a fresh ID for each new payment. Reuse the same ID for retries.
///
/// Its primary purpose is to prevent accidental double payments.
///
/// Serializes as a 64-character hex string.
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
#[derive(Copy, Clone, Eq, PartialEq, Hash, Ord, PartialOrd)]
#[derive(RefCast, Serialize, Deserialize)]
#[repr(transparent)]
pub struct ClientPaymentId(#[serde(with = "hexstr_or_bytes")] pub [u8; 32]);

/// The payment hash of a Lightning payment. Serialized as a 64-character hex
/// string.
//
// Newtype for LDK's `PaymentHash` which impls [`Serialize`] / [`Deserialize`].
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
#[derive(Copy, Clone, Eq, PartialEq, Hash, Ord, PartialOrd)]
#[derive(RefCast, Serialize, Deserialize)]
#[repr(transparent)]
pub struct PaymentHash(#[serde(with = "hexstr_or_bytes")] [u8; 32]);

/// Newtype for LDK's `PaymentPreimage` which impls [`Serialize`] /
/// [`Deserialize`].
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
#[derive(Copy, Clone, Eq, PartialEq, Hash, RefCast, Serialize, Deserialize)]
#[repr(transparent)]
pub struct PaymentPreimage(#[serde(with = "hexstr_or_bytes")] [u8; 32]);

/// The payment secret of a Lightning invoice, used to authenticate the payer.
/// Serialized as a 64-character hex string.
//
// Newtype for LDK's `PaymentSecret` which impls [`Serialize`] /
// [`Deserialize`].
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
#[derive(Copy, Clone, Eq, PartialEq, Hash, Ord, PartialOrd)]
#[derive(RefCast, Serialize, Deserialize)]
#[repr(transparent)]
pub struct PaymentSecret(#[serde(with = "hexstr_or_bytes")] [u8; 32]);

/// Newtype for LDK's `OfferId` which impls [`Serialize`] / [`Deserialize`].
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
#[derive(Copy, Clone, Eq, PartialEq, Hash, Ord, PartialOrd)]
#[derive(RefCast, Serialize, Deserialize)]
#[repr(transparent)]
pub struct OfferId(#[serde(with = "hexstr_or_bytes")] [u8; 32]);

/// Newtype for LDK's `lightning::ln::channelmanager::PaymentId` but used
/// specifically for inbound lightning payment idempotency.
///
/// It is the hash of the HTLC(s) paying for a specific payment hash. There can
/// be multiple `LnClaimId`s for a single payment hash if e.g. a payer
/// mistakenly pays the same invoice twice.
///
/// We get this value from LDK's [`PaymentClaimable`] and [`PaymentClaimed`]
/// events.
///
/// [`PaymentClaimable`]: lightning::events::Event::PaymentClaimable
/// [`PaymentClaimed`]: lightning::events::Event::PaymentClaimed
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
#[derive(Copy, Clone, Eq, PartialEq, Hash, Ord, PartialOrd)]
#[derive(RefCast, Serialize, Deserialize)]
#[repr(transparent)]
pub struct LnClaimId(#[serde(with = "hexstr_or_bytes")] [u8; 32]);

/// Information about the partner fees for a specific payment.
///
/// The total fee is calculated as:
///
///   `total_fee` (sats) = `base_fee` + `prop_fee` * `payment_value`
///
/// Where `payment_value` is the "sticker price" of the payment:
///
/// - Receives: `payment_value` := `recvd_amount` + `skimmed_fee`
/// - Sends: `payment_value` := `amount_sent`
///
/// The partner's revshare tier is determined by `total_fee / payment_value`,
/// which is converted to a concrete partner revshare proportion based on the
/// revshare schedule here: <https://docs.lexe.tech/partner-fees/>
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PartnerFeeFields {
    /// The user_pk of the partner setting this fee.
    pub user_pk: UserPk,

    /// The partner-chosen proportional fee.
    /// Values of [`None`] are currently not allowed.
    ///
    /// Minimum: 5000 ppm (`LSP_USERNODE_SKIM_FEE`)
    /// Maximum: 500,000 ppm (50%)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prop_fee: Option<Ppm>,

    /// The partner-chosen base fee.
    ///
    /// This base fee can be set for outbound payments or inbound invoice
    /// payments *with encoded payment amounts*. Due to technical reasons, base
    /// fees cannot be set on amountless inbound invoices.
    //
    // The technical reason: <https://discord.com/channels/915026692102316113/978829624635195422/1499199445185593364>
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_fee: Option<Amount>,

    /// The partner's proportion of the total fee, expressed as a decimal.
    ///
    /// Example: `0.8` represents an 80% partner share of `total_fee`.
    ///
    /// Currently, only four values are allowed: `[0.2, 0.5, 0.7, 0.8]`,
    /// but different revshare tiers may be adopted in the future.
    ///
    /// For inbound payments, this is populated during `PaymentClaimable`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revshare: Option<Decimal>,
}

/// Opaque JSON a client attaches to a payment, stored and returned as-is.
/// Never `null` or `{}`, and at most [`OpaqueMetadata::MAX_LEN`] bytes. Use
/// [`OpaqueMetadata::parse_optional`] to treat `null` and `{}` as no metadata.
#[derive(Clone, Debug, Serialize)]
#[serde(transparent)]
pub struct OpaqueMetadata(Box<RawValue>);

// --- impl OpaqueMetadata --- //

impl OpaqueMetadata {
    /// The max length of the JSON, in bytes.
    pub const MAX_LEN: usize = 4096;

    /// The raw JSON.
    pub fn as_str(&self) -> &str {
        self.0.get()
    }

    /// Parse JSON text, e.g. `{"order_id":"abc123"}`. Unlike [`FromStr`],
    /// `null` and `{}` are [`None`] rather than an error.
    pub fn parse_optional(json: &str) -> anyhow::Result<Option<Self>> {
        let json = serde_json::from_str::<Box<RawValue>>(json)
            .context("Invalid JSON")?;
        Self::try_from_optional(json)
    }

    /// Deserialize an optional field, dropping empty or invalid metadata rather
    /// than failing, e.g. as NWC-06 requires.
    pub(crate) fn deserialize_lossy<'de, D>(
        deserializer: D,
    ) -> Result<Option<Self>, D::Error>
    where
        D: Deserializer<'de>,
    {
        let Some(json) = Option::<Box<RawValue>>::deserialize(deserializer)?
        else {
            return Ok(None);
        };
        let metadata = Self::try_from_optional(json).unwrap_or_else(|e| {
            warn!("Dropping invalid metadata: {e:#}");
            None
        });
        Ok(metadata)
    }

    /// Like [`TryFrom`], but `null` and `{}` are [`None`].
    fn try_from_optional(json: Box<RawValue>) -> anyhow::Result<Option<Self>> {
        if Self::is_empty(&json) {
            return Ok(None);
        }
        Self::try_from(json).map(Some)
    }

    /// Whether `json` is `null` or `{}`.
    fn is_empty(json: &RawValue) -> bool {
        let trimmed = json.get().trim();
        let is_empty_obj = trimmed
            .strip_prefix('{')
            .and_then(|s| s.strip_suffix('}'))
            .is_some_and(|inner| inner.trim().is_empty());
        trimmed == "null" || is_empty_obj
    }
}

impl TryFrom<Box<RawValue>> for OpaqueMetadata {
    type Error = anyhow::Error;

    fn try_from(json: Box<RawValue>) -> anyhow::Result<Self> {
        let json_len = json.get().len();
        ensure!(
            json_len <= Self::MAX_LEN,
            "Metadata is too large: {json_len} > {} bytes",
            Self::MAX_LEN,
        );
        ensure!(!Self::is_empty(&json), "Metadata is empty");
        Ok(Self(json))
    }
}

impl FromStr for OpaqueMetadata {
    type Err = serde_json::Error;

    /// Parse JSON text, e.g. `{"order_id":"abc123"}`.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        serde_json::from_str(s)
    }
}

impl Display for OpaqueMetadata {
    /// The raw JSON.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for OpaqueMetadata {
    fn deserialize<D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Self, D::Error> {
        let json = Box::<RawValue>::deserialize(deserializer)?;
        Self::try_from(json).map_err(de::Error::custom)
    }
}

impl PartialEq for OpaqueMetadata {
    fn eq(&self, other: &Self) -> bool {
        self.as_str() == other.as_str()
    }
}

impl Eq for OpaqueMetadata {}

/// Deserialize an optional [`OpaqueMetadata`] field, treating `null` and `{}`
/// as [`None`], for SDK request types.
//
// Not an `OpaqueMetadata` method, since the SDK re-exports `OpaqueMetadata` but
// not `serde`.
pub fn deserialize_optional_metadata<'de, D>(
    deserializer: D,
) -> Result<Option<OpaqueMetadata>, D::Error>
where
    D: Deserializer<'de>,
{
    let Some(json) = Option::<Box<RawValue>>::deserialize(deserializer)? else {
        return Ok(None);
    };
    OpaqueMetadata::try_from_optional(json).map_err(de::Error::custom)
}

// --- impl BasicPaymentV2 --- //

impl BasicPaymentV2 {
    pub fn from_v1(v1: BasicPaymentV1, updated_at: TimestampMs) -> Self {
        let kind = match v1.rail {
            PaymentRail::Onchain => PaymentKind::Onchain,
            PaymentRail::Invoice => PaymentKind::Invoice,
            PaymentRail::Offer => PaymentKind::Offer,
            PaymentRail::Spontaneous => PaymentKind::Spontaneous,
            // V1 rails are supported exhaustively
            PaymentRail::Unknown(_) => unreachable!(),
            // V1 payments don't have these kinds
            PaymentRail::WaivedFee => unreachable!(),
        };

        Self {
            id: v1.index.id,
            related_ids: HashSet::new(),
            kind,
            direction: v1.direction,
            hash: None,
            preimage: None,
            offer_id: v1.offer_id,
            txid: v1.txid,
            amount: v1.amount,
            fee: v1.fees,
            // channel_fee: None,
            partner_pk: None,
            partner_prop_fee: None,
            partner_base_fee: None,
            status: v1.status,
            status_str: v1.status_str,
            address: None,
            invoice: v1.invoice,
            offer: v1.offer,
            tx: None,
            client_pk: None,
            nwc_client_pk: None,
            payer_name: None,
            message: None,
            personal_note: v1.note,
            metadata: None,
            priority: None,
            quantity: None,
            replacement_txid: v1.replacement,
            expires_at: None,
            finalized_at: v1.finalized_at,
            created_at: v1.index.created_at,
            updated_at,
        }
    }

    #[inline]
    pub fn payment_id(&self) -> PaymentId {
        self.id
    }

    /// The total amount of this payment, inclusive of fees.
    pub fn total(&self) -> Option<Amount> {
        self.amount.map(|amt| amt + self.fee)
    }

    #[inline]
    pub fn is_pending(&self) -> bool {
        use PaymentStatus::*;
        match self.status {
            Pending => true,
            Completed | Failed => false,
        }
    }

    #[inline]
    pub fn is_finalized(&self) -> bool {
        !self.is_pending()
    }

    pub fn is_pending_not_junk(&self) -> bool {
        self.is_pending() && !self.is_junk()
    }

    pub fn is_finalized_not_junk(&self) -> bool {
        self.is_finalized() && !self.is_junk()
    }

    /// "Junk" payments are unimportant, usually not-user-initiated payments
    /// that we don't display by default, unless a user explicitly opts-in to a
    /// a "show everything" filter for debugging.
    ///
    /// For example, the current receive UI generates a "junk" BOLT11 invoice on
    /// every page open, but we don't want this invoice to show up in the
    /// payments list unless it actually gets paid.
    pub fn is_junk(&self) -> bool {
        // Inbound BOLT11 invoices are junk unless paid when either:
        // - The amount or description is missing (e.g., the receive UI
        //   generates one of these on every page open), OR
        // - The invoice funds a buy via Cash App.
        //
        // TODO(phlip9): also don't show pending/failed "superseded" invoices,
        // where the user edited the amount/description.
        self.status != PaymentStatus::Completed
            && self.kind.rail() == PaymentRail::Invoice
            && self.direction == PaymentDirection::Inbound
            && (self.amount.is_none()
                || self.note_or_description().is_none()
                || self.kind == PaymentKind::BuyCashApp)
    }

    /// Returns the best one-line label for this payment. Prefers the user's
    /// personal note, then the counterparty-authored field: the payer's
    /// message for inbound payments, the recipient's invoice/offer
    /// description for outbound payments.
    //
    // Keep in sync with the Dart `_noteOrDescription` in
    // `public/app_rs_dart/lib/ffi/types.ext.dart`.
    pub fn note_or_description(&self) -> Option<&str> {
        let personal_note =
            self.personal_note.as_deref().filter(|s| !s.is_empty());
        let description = self.description();
        let message = self.message.as_deref().filter(|s| !s.is_empty());

        let (primary, fallback) = match self.direction {
            PaymentDirection::Inbound => (message, description),
            PaymentDirection::Outbound | PaymentDirection::Info =>
                (description, message),
        };
        personal_note.or(primary).or(fallback)
    }

    /// Returns the invoice or offer description if present.
    pub fn description(&self) -> Option<&str> {
        self.invoice
            .as_deref()
            .and_then(Invoice::description_str)
            .or_else(|| self.offer.as_deref().and_then(Offer::description))
    }

    #[inline]
    pub fn created_at(&self) -> TimestampMs {
        self.created_at
    }

    #[inline]
    pub fn updated_at(&self) -> TimestampMs {
        self.updated_at
    }

    #[inline]
    pub fn created_index(&self) -> PaymentCreatedIndex {
        PaymentCreatedIndex {
            created_at: self.created_at,
            id: self.id,
        }
    }

    #[inline]
    pub fn updated_index(&self) -> PaymentUpdatedIndex {
        PaymentUpdatedIndex {
            updated_at: self.updated_at,
            id: self.id,
        }
    }
}

// --- impl BasicPaymentV1 --- //

impl From<BasicPaymentV2> for BasicPaymentV1 {
    fn from(v2: BasicPaymentV2) -> Self {
        Self {
            index: PaymentCreatedIndex {
                created_at: v2.created_at,
                id: v2.id,
            },
            rail: v2.kind.rail(),
            direction: v2.direction,
            invoice: v2.invoice,
            offer_id: v2.offer_id,
            offer: v2.offer,
            txid: v2.txid,
            replacement: v2.replacement_txid,
            amount: v2.amount,
            fees: v2.fee,
            status: v2.status,
            status_str: v2.status_str,
            note: v2.personal_note,
            finalized_at: v2.finalized_at,
        }
    }
}

// --- impl DbPaymentV2 / DbPaymentV1 --- //

impl DbPaymentV2 {
    pub fn from_v1(v1: DbPaymentV1, updated_at: i64) -> Self {
        Self {
            id: v1.id,
            kind: None,
            direction: None,
            amount: None,
            fee: None,
            status: Cow::Owned(v1.status),
            data: v1.data,
            preimage: None,
            partner: None,
            version: 1,
            created_at: v1.created_at,
            updated_at,
        }
    }
}

#[cfg(any(test, feature = "test-utils"))]
impl PartialEq<DbPaymentV2> for DbPaymentV1 {
    fn eq(&self, other: &DbPaymentV2) -> bool {
        self.id == other.id
            && self.status == other.status
            && self.data == other.data
            && self.created_at == other.created_at
            && other.kind.is_none()
            && other.direction.is_none()
            && other.amount.is_none()
            && other.fee.is_none()
            && other.partner.is_none()
            && other.preimage.is_none()
    }
}
#[cfg(any(test, feature = "test-utils"))]
impl PartialEq<DbPaymentV1> for DbPaymentV2 {
    fn eq(&self, other: &DbPaymentV1) -> bool {
        self.id == other.id
            && self.status == other.status
            && self.data == other.data
            && self.created_at == other.created_at
            && self.kind.is_none()
            && self.direction.is_none()
            && self.amount.is_none()
            && self.fee.is_none()
            && self.partner.is_none()
            && self.preimage.is_none()
    }
}

impl From<DbPaymentV2> for DbPaymentV1 {
    fn from(v2: DbPaymentV2) -> Self {
        Self {
            id: v2.id,
            status: v2.status.into_owned(),
            data: v2.data,
            created_at: v2.created_at,
        }
    }
}

// --- impl PaymentCreatedIndex --- //

impl PaymentCreatedIndex {
    /// The index that is lexicographically <= all other indexes.
    pub const MIN: Self = Self {
        created_at: TimestampMs::MIN,
        id: PaymentId::MIN,
    };

    /// The index that is lexicographically >= all other indexes.
    pub const MAX: Self = Self {
        created_at: TimestampMs::MAX,
        id: PaymentId::MAX,
    };

    /// Quickly create a dummy index which can be used in tests.
    #[cfg(any(test, feature = "test-utils"))]
    pub fn from_u8(i: u8) -> Self {
        let created_at = TimestampMs::from_u8(i);
        let id = PaymentId::Lightning(PaymentHash([i; 32]));
        Self { created_at, id }
    }
}

impl PaymentUpdatedIndex {
    /// The index that is lexicographically <= all other indexes.
    pub const MIN: Self = Self {
        updated_at: TimestampMs::MIN,
        id: PaymentId::MIN,
    };

    /// The index that is lexicographically >= all other indexes.
    pub const MAX: Self = Self {
        updated_at: TimestampMs::MAX,
        id: PaymentId::MAX,
    };

    /// Quickly create a dummy index which can be used in tests.
    #[cfg(any(test, feature = "test-utils"))]
    pub fn from_u8(i: u8) -> Self {
        let updated_at = TimestampMs::from_u8(i);
        let id = PaymentId::from_u8(i);
        Self { updated_at, id }
    }
}

// --- impl PaymentId --- //

impl PaymentId {
    /// The `PaymentId` that is lexicographically <= all other ids.
    pub const MIN: Self = Self::OfferRecvReusable(LnClaimId([0; 32]));

    /// The `PaymentId` that is lexicographically >= all other ids.
    pub const MAX: Self = Self::OnchainSend(ClientPaymentId([255; 32]));

    /// Returns the prefix to use when serializing this payment id to a string.
    pub fn prefix(&self) -> &'static str {
        match self {
            Self::OfferRecvReusable(_) => "fr",
            Self::OfferSend(_) => "fs",
            Self::Lightning(_) => "ln",
            Self::OnchainRecv(_) => "or",
            Self::OnchainSend(_) => "os",
        }
    }

    /// Construct an [`PaymentId`] from LDK event fields.
    pub fn from_ldk_event(
        ldk_payment_id: Option<lightning::ln::channelmanager::PaymentId>,
        payment_hash: PaymentHash,
    ) -> Self {
        match ldk_payment_id {
            Some(ldk_payment_id) => {
                // BOLT11 invoice and spontaneous should always use the payment
                // hash as the payment id
                if &ldk_payment_id.0 == payment_hash.as_array() {
                    PaymentId::Lightning(payment_hash)
                } else {
                    PaymentId::OfferSend(ClientPaymentId(ldk_payment_id.0))
                }
            }
            None => {
                // We should always be setting a payment id, but maybe this is
                // just an ancient event?
                debug_panic_release_log!("event did not include a PaymentId");
                PaymentId::Lightning(payment_hash)
            }
        }
    }

    /// From the data we get in a `PaymentFailed` event, determine the payment
    /// id for this outbound lightning payment.
    pub fn from_payment_failed(
        ldk_payment_id: lightning::ln::channelmanager::PaymentId,
        payment_hash: Option<PaymentHash>,
    ) -> Self {
        match payment_hash {
            Some(payment_hash) => {
                // BOLT11 invoice and spontaneous should always use the payment
                // hash as the payment id
                if &ldk_payment_id.0 == payment_hash.as_array() {
                    PaymentId::Lightning(payment_hash)
                } else {
                    PaymentId::OfferSend(ClientPaymentId(ldk_payment_id.0))
                }
            }
            None => {
                // Payment hash is `None` if this was an offer payment and it
                // failed before we managed to fetch the BOLT12 invoice.
                PaymentId::OfferSend(ClientPaymentId(ldk_payment_id.0))
            }
        }
    }

    /// Returns the LDK payment id for an outbound Lightning payment, the
    /// inverse of [`Self::from_payment_failed`].
    pub fn ldk_outbound_id(
        &self,
    ) -> Option<lightning::ln::channelmanager::PaymentId> {
        match self {
            Self::Lightning(hash) =>
                Some(lightning::ln::channelmanager::PaymentId::from(*hash)),
            Self::OfferSend(cid) =>
                Some(lightning::ln::channelmanager::PaymentId(cid.0)),
            _ => None,
        }
    }

    /// Quickly create a dummy id which can be used in tests.
    #[cfg(any(test, feature = "test-utils"))]
    pub fn from_u8(i: u8) -> Self {
        Self::Lightning(PaymentHash([i; 32]))
    }
}

// --- impl ClientPaymentId --- //

impl ClientPaymentId {
    /// Generate a random [`ClientPaymentId`].
    pub fn generate() -> Self {
        let mut bytes = [0u8; 32];
        ThreadFastRng::new().fill_bytes(&mut bytes);
        Self(bytes)
    }

    /// Sample a random [`ClientPaymentId`] from the given rng.
    #[cfg(any(test, feature = "test-utils"))]
    pub fn from_rng(rng: &mut impl RngCore) -> Self {
        use lexe_crypto::rng::RngExt;
        Self(rng.gen_bytes())
    }
}

// --- impl PaymentPreimage --- //

impl PaymentPreimage {
    /// Computes the [`PaymentHash`] corresponding to this preimage.
    pub fn compute_hash(&self) -> PaymentHash {
        let sha256_hash = sha256::Hash::hash(&self.0);
        PaymentHash::from(sha256_hash)
    }
}

// --- Boilerplate: ByteArray / FromStr / Display / Debug --- //

lexe_byte_array::impl_byte_array!(ClientPaymentId, 32);
lexe_byte_array::impl_byte_array!(PaymentHash, 32);
lexe_byte_array::impl_byte_array!(PaymentPreimage, 32);
lexe_byte_array::impl_byte_array!(PaymentSecret, 32);
lexe_byte_array::impl_byte_array!(OfferId, 32);
lexe_byte_array::impl_byte_array!(LnClaimId, 32);

lexe_byte_array::impl_fromstr_fromhex!(ClientPaymentId, 32);
lexe_byte_array::impl_fromstr_fromhex!(PaymentHash, 32);
lexe_byte_array::impl_fromstr_fromhex!(PaymentPreimage, 32);
lexe_byte_array::impl_fromstr_fromhex!(PaymentSecret, 32);
lexe_byte_array::impl_fromstr_fromhex!(OfferId, 32);
lexe_byte_array::impl_fromstr_fromhex!(LnClaimId, 32);

lexe_byte_array::impl_debug_display_as_hex!(ClientPaymentId);
lexe_byte_array::impl_debug_display_as_hex!(PaymentHash);
lexe_byte_array::impl_debug_display_as_hex!(OfferId);
lexe_byte_array::impl_debug_display_as_hex!(LnClaimId);
// Redacted to prevent accidentally leaking secrets in logs
lexe_byte_array::impl_debug_display_redacted!(PaymentPreimage);
lexe_byte_array::impl_debug_display_redacted!(PaymentSecret);

// --- Newtype From impls --- //

// PaymentId -> ClientPaymentId / Txid / PaymentHash
impl TryFrom<PaymentId> for ClientPaymentId {
    type Error = anyhow::Error;
    fn try_from(id: PaymentId) -> anyhow::Result<Self> {
        use PaymentId::*;
        match id {
            OnchainSend(client_payment_id) | OfferSend(client_payment_id) =>
                Ok(client_payment_id),
            OfferRecvReusable(_) | OnchainRecv(_) | Lightning(_) =>
                bail!("Not an onchain send"),
        }
    }
}
impl TryFrom<PaymentId> for PaymentHash {
    type Error = anyhow::Error;
    fn try_from(id: PaymentId) -> anyhow::Result<Self> {
        use PaymentId::*;
        match id {
            Lightning(hash) => Ok(hash),
            OnchainSend(_) | OfferSend(_) | OfferRecvReusable(_)
            | OnchainRecv(_) => bail!("Not a lightning payment"),
        }
    }
}

// Bitcoin -> Lexe
impl From<sha256::Hash> for PaymentHash {
    fn from(hash: sha256::Hash) -> Self {
        Self(hash.to_byte_array())
    }
}

// LDK -> Lexe
impl From<lightning::types::payment::PaymentHash> for PaymentHash {
    fn from(hash: lightning::types::payment::PaymentHash) -> Self {
        Self(hash.0)
    }
}
impl From<lightning::types::payment::PaymentPreimage> for PaymentPreimage {
    fn from(preimage: lightning::types::payment::PaymentPreimage) -> Self {
        Self(preimage.0)
    }
}
impl From<lightning::types::payment::PaymentSecret> for PaymentSecret {
    fn from(secret: lightning::types::payment::PaymentSecret) -> Self {
        Self(secret.0)
    }
}
impl From<lightning::offers::offer::OfferId> for OfferId {
    fn from(id: lightning::offers::offer::OfferId) -> Self {
        Self(id.0)
    }
}
impl From<lightning::ln::channelmanager::PaymentId> for LnClaimId {
    fn from(id: lightning::ln::channelmanager::PaymentId) -> Self {
        Self(id.0)
    }
}

// Lexe -> LDK
impl From<PaymentHash> for lightning::types::payment::PaymentHash {
    fn from(hash: PaymentHash) -> Self {
        Self(hash.0)
    }
}
impl From<PaymentPreimage> for lightning::types::payment::PaymentPreimage {
    fn from(preimage: PaymentPreimage) -> Self {
        Self(preimage.0)
    }
}
impl From<PaymentSecret> for lightning::types::payment::PaymentSecret {
    fn from(secret: PaymentSecret) -> Self {
        Self(secret.0)
    }
}
impl From<OfferId> for lightning::offers::offer::OfferId {
    fn from(id: OfferId) -> Self {
        Self(id.0)
    }
}
impl From<LnClaimId> for lightning::ln::channelmanager::PaymentId {
    fn from(id: LnClaimId) -> Self {
        Self(id.0)
    }
}

impl From<PaymentHash> for lightning::ln::channelmanager::PaymentId {
    fn from(hash: PaymentHash) -> Self {
        Self(hash.0)
    }
}

impl From<ClientPaymentId> for lightning::ln::channelmanager::PaymentId {
    fn from(client_payment_id: ClientPaymentId) -> Self {
        Self(client_payment_id.0)
    }
}

// --- impl PaymentKind --- //

impl PaymentRail {
    /// All non-unknown variants.
    pub const KNOWN_VARIANTS: &'static [Self] = const {
        // Trigger a compilation failure if a new variant is added.
        // If you added a new variant, add it to the array below.
        match Self::Onchain {
            Self::Onchain
            | Self::Invoice
            | Self::Offer
            | Self::Spontaneous
            | Self::WaivedFee
            | Self::Unknown(_) => (),
        }

        &[
            Self::Onchain,
            Self::Invoice,
            Self::Offer,
            Self::Spontaneous,
            Self::WaivedFee,
        ]
    };

    pub fn to_str(&self) -> Cow<'static, str> {
        match self {
            Self::Onchain => Cow::Borrowed("onchain"),
            Self::Invoice => Cow::Borrowed("invoice"),
            Self::Offer => Cow::Borrowed("offer"),
            Self::Spontaneous => Cow::Borrowed("spontaneous"),
            Self::WaivedFee => Cow::Borrowed("waived_fee"),
            Self::Unknown(s) => Cow::Owned(s.to_string()),
        }
    }

    /// The [`PaymentKind`]s corresponding to this rail.
    pub fn child_kinds(&self) -> impl Iterator<Item = &'static PaymentKind> {
        PaymentKind::KNOWN_VARIANTS
            .iter()
            .filter(move |kind| kind.rail() == *self)
    }

    /// Returns a strategy generating [`PaymentKind`] variants matching this
    /// payment rail, uniformly distributed (weight 1 each).
    #[cfg(any(test, feature = "test-utils"))]
    pub fn any_child_kind(self) -> Union<Just<PaymentKind>> {
        Union::new(self.child_kinds().cloned().map(Just))
    }
}

impl FromStr for PaymentRail {
    type Err = anyhow::Error;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "invoice" => Ok(Self::Invoice),
            "offer" => Ok(Self::Offer),
            "onchain" => Ok(Self::Onchain),
            "spontaneous" => Ok(Self::Spontaneous),
            "waived_fee" => Ok(Self::WaivedFee),
            _ => Ok(Self::Unknown(Box::from(s))),
        }
    }
}
impl Display for PaymentRail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_str())
    }
}
impl Serialize for PaymentRail {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        self.to_str().serialize(serializer)
    }
}

// --- impl PaymentKind --- //

impl PaymentKind {
    /// Max byte length of an [`Unknown`](Self::Unknown) kind string.
    /// Limits what a client can inject via an unrecognized `kind` field.
    pub const MAX_UNKNOWN_LEN: usize = 32;

    /// All non-unknown variants.
    pub const KNOWN_VARIANTS: &'static [Self] = const {
        // Trigger a compilation failure if a new variant is added.
        // If you added a new variant, add it to the array below.
        match Self::Onchain {
            Self::Onchain
            | Self::Invoice
            | Self::Offer
            | Self::Spontaneous
            | Self::WaivedChannelFee
            | Self::WaivedLiquidityFee
            | Self::BuyCashApp
            | Self::LightningAddress
            | Self::HumanBitcoinAddress
            | Self::PartnerFeePayout
            | Self::AutoWithdrawOnchain
            | Self::ExclusiveAddress
            | Self::Unknown(_) => (),
        }

        &[
            Self::Onchain,
            Self::Invoice,
            Self::Offer,
            Self::Spontaneous,
            Self::WaivedChannelFee,
            Self::WaivedLiquidityFee,
            Self::BuyCashApp,
            Self::LightningAddress,
            Self::HumanBitcoinAddress,
            Self::PartnerFeePayout,
            Self::AutoWithdrawOnchain,
            Self::ExclusiveAddress,
        ]
    };

    pub fn to_str(&self) -> Cow<'static, str> {
        match self {
            Self::Onchain => Cow::Borrowed("onchain"),
            Self::Invoice => Cow::Borrowed("invoice"),
            Self::Offer => Cow::Borrowed("offer"),
            Self::Spontaneous => Cow::Borrowed("spontaneous"),
            Self::WaivedChannelFee => Cow::Borrowed("waived_channel_fee"),
            Self::WaivedLiquidityFee => Cow::Borrowed("waived_liquidity_fee"),
            Self::BuyCashApp => Cow::Borrowed("buy_cash_app"),
            Self::LightningAddress => Cow::Borrowed("lightning_address"),
            Self::HumanBitcoinAddress => Cow::Borrowed("human_bitcoin_address"),
            Self::PartnerFeePayout => Cow::Borrowed("partner_fee_payout"),
            Self::AutoWithdrawOnchain => Cow::Borrowed("auto_withdraw_onchain"),
            Self::ExclusiveAddress => Cow::Borrowed("exclusive_address"),
            Self::Unknown(s) => Cow::Owned(s.to_string()),
        }
    }

    pub fn rail(&self) -> PaymentRail {
        match self {
            Self::Onchain => PaymentRail::Onchain,
            Self::Invoice => PaymentRail::Invoice,
            Self::Offer => PaymentRail::Offer,
            Self::Spontaneous => PaymentRail::Spontaneous,
            Self::WaivedChannelFee => PaymentRail::WaivedFee,
            Self::WaivedLiquidityFee => PaymentRail::WaivedFee,
            Self::BuyCashApp => PaymentRail::Invoice,
            Self::LightningAddress => PaymentRail::Invoice,
            Self::HumanBitcoinAddress => PaymentRail::Offer,
            Self::PartnerFeePayout => PaymentRail::Invoice,
            Self::AutoWithdrawOnchain => PaymentRail::Onchain,
            Self::ExclusiveAddress => PaymentRail::Onchain,
            Self::Unknown(s) => PaymentRail::Unknown(Box::from(format!(
                "(Unknown: parent of '{s}')"
            ))),
        }
    }

    /// Validates this payment kind against an expected parent rail.
    pub fn expect_rail(&self, expected: PaymentRail) -> anyhow::Result<()> {
        let actual = self.rail();

        ensure!(actual == expected, "Expected rail {expected}, got {actual}");

        Ok(())
    }

    /// Like [`expect_rail`], but also accepts [`Unknown`] kinds (from a newer
    /// client). Lets a rail-specific request endpoint reject a recognized kind
    /// on the wrong rail while still accepting forward-compatible kinds.
    ///
    /// [`expect_rail`]: Self::expect_rail
    /// [`Unknown`]: Self::Unknown
    pub fn expect_rail_or_unknown(
        &self,
        expected: PaymentRail,
    ) -> anyhow::Result<()> {
        if matches!(self, Self::Unknown(_)) {
            return Ok(());
        }
        self.expect_rail(expected)
    }
}
impl FromStr for PaymentKind {
    type Err = anyhow::Error;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let kind = match s {
            "invoice" => Self::Invoice,
            "offer" => Self::Offer,
            "onchain" => Self::Onchain,
            "spontaneous" => Self::Spontaneous,
            "waived_channel_fee" => Self::WaivedChannelFee,
            "waived_liquidity_fee" => Self::WaivedLiquidityFee,
            "buy_cash_app" => Self::BuyCashApp,
            "lightning_address" => Self::LightningAddress,
            "human_bitcoin_address" => Self::HumanBitcoinAddress,
            "partner_fee_payout" => Self::PartnerFeePayout,
            "auto_withdraw_onchain" => Self::AutoWithdrawOnchain,
            "exclusive_address" => Self::ExclusiveAddress,
            unknown => {
                let len = unknown.len();
                let max = Self::MAX_UNKNOWN_LEN;
                ensure!(len <= max, "Unknown kind too long: {len} > {max}");
                Self::Unknown(Box::from(unknown))
            }
        };
        Ok(kind)
    }
}
impl Display for PaymentKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_str())
    }
}
impl Serialize for PaymentKind {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        self.to_str().serialize(serializer)
    }
}

// --- impl PaymentDirection --- //

impl PaymentDirection {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Inbound => "inbound",
            Self::Outbound => "outbound",
            Self::Info => "info",
        }
    }
}
impl FromStr for PaymentDirection {
    type Err = anyhow::Error;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "inbound" => Ok(Self::Inbound),
            "outbound" => Ok(Self::Outbound),
            "info" => Ok(Self::Info),
            _ => Err(anyhow!("Must be inbound|outbound|info")),
        }
    }
}
impl Display for PaymentDirection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}
impl Serialize for PaymentDirection {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        self.as_str().serialize(serializer)
    }
}

// --- impl PaymentStatus --- //

impl PaymentStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Completed => "completed",
            Self::Failed => "failed",
        }
    }

    pub fn is_pending(&self) -> bool {
        match self {
            Self::Pending => true,
            Self::Completed | Self::Failed => false,
        }
    }

    pub fn is_finalized(&self) -> bool {
        match self {
            Self::Pending => false,
            Self::Completed | Self::Failed => true,
        }
    }
}
impl FromStr for PaymentStatus {
    type Err = anyhow::Error;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "pending" => Ok(Self::Pending),
            "completed" => Ok(Self::Completed),
            "failed" => Ok(Self::Failed),
            _ => Err(anyhow!("Must be pending|completed|failed")),
        }
    }
}
impl Display for PaymentStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}
impl Serialize for PaymentStatus {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        self.as_str().serialize(serializer)
    }
}

// --- PaymentCreatedIndex FromStr / Display impl --- //

/// `<created_at>-<id>`
// We use the - separator because PaymentId already uses _
impl FromStr for PaymentCreatedIndex {
    type Err = anyhow::Error;
    fn from_str(createdat_id: &str) -> anyhow::Result<Self> {
        let mut parts = createdat_id.split('-');

        let createdat_str = parts
            .next()
            .context("Missing created_at in <created_at>-<id>")?;
        let id_str = parts.next().context("Missing id in <created_at>-<id>")?;
        ensure!(
            parts.next().is_none(),
            "Wrong format; should be <created_at>-<id>"
        );

        let created_at = TimestampMs::from_str(createdat_str)
            .context("Invalid timestamp in <created_at>-<id>")?;
        let id = PaymentId::from_str(id_str)
            .context("Invalid payment id in <created_at>-<id>")?;

        Ok(Self { created_at, id })
    }
}

/// `<created_at>-<id>`
///
/// When serializing to string, pad the timestamp with leading zeroes (up to the
/// maximum number of digits in an [`i64`]) so that the lexicographic ordering
/// is equivalent to the non-serialized ordering.
// We use the - separator because PaymentId already uses _
impl Display for PaymentCreatedIndex {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let created_at = self.created_at.to_i64();
        let id = &self.id;
        // i64 contains a maximum of 19 digits in base 10.
        write!(f, "{created_at:019}-{id}")
    }
}

// --- PaymentUpdatedIndex FromStr / Display impl --- //
//
// Format: `u<updated_at>-<id>`
//
// - We use the '-' separator because PaymentId already uses '_'.
// - We require a 'u' prefix to so that no `PaymentCreatedIndex` can be
//   interpreted as a `PaymentUpdatedIndex` and vice versa.

/// `u<updated_at>-<id>`
impl FromStr for PaymentUpdatedIndex {
    type Err = anyhow::Error;
    fn from_str(s: &str) -> anyhow::Result<Self> {
        let updatedat_id = s.strip_prefix('u').context(
            "PaymentUpdatedIndex must start with 'u'. \
                 Did you accidentally supply a PaymentCreatedIndex? ",
        )?;

        let mut parts = updatedat_id.split('-');

        let updatedat_str = parts
            .next()
            .context("Missing updated_at in u<updated_at>-<id>")?;
        let id_str =
            parts.next().context("Missing id in u<updated_at>-<id>")?;
        ensure!(
            parts.next().is_none(),
            "Wrong format; should be u<updated_at>-<id>"
        );

        let updated_at = TimestampMs::from_str(updatedat_str)
            .context("Invalid timestamp in u<updated_at>-<id>")?;
        let id = PaymentId::from_str(id_str)
            .context("Invalid payment id in u<updated_at>-<id>")?;

        Ok(Self { updated_at, id })
    }
}

/// `u<updated_at>-<id>`
//
// When serializing to string, pad the timestamp with leading zeroes (up to the
// maximum number of digits in an [`i64`]) so that the lexicographic ordering
// is equivalent to the non-serialized ordering.
impl Display for PaymentUpdatedIndex {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let updated_at = self.updated_at.to_i64();
        let id = &self.id;
        // i64 contains a maximum of 19 digits in base 10.
        write!(f, "u{updated_at:019}-{id}")
    }
}

// --- PaymentId FromStr / Display impl --- //

/// `<kind>_<id>`
impl FromStr for PaymentId {
    type Err = anyhow::Error;
    fn from_str(kind_id: &str) -> anyhow::Result<Self> {
        let mut parts = kind_id.split('_');
        let kind_str = parts.next().context("Missing kind in <kind>_<id>")?;
        let id_str = parts.next().context("Missing id in <kind>_<id>")?;
        ensure!(
            parts.next().is_none(),
            "Wrong format; should be <kind>_<id>"
        );
        match kind_str {
            "fr" => LnClaimId::from_str(id_str)
                .map(Self::OfferRecvReusable)
                .context("Invalid claim id"),
            "fs" => ClientPaymentId::from_str(id_str)
                .map(Self::OfferSend)
                .context("Invalid ClientPaymentId"),
            "ln" => PaymentHash::from_str(id_str)
                .map(Self::Lightning)
                .context("Invalid payment hash"),
            "or" => Txid::from_str(id_str)
                .map(Self::OnchainRecv)
                .context("Invalid Txid"),
            "os" => ClientPaymentId::from_str(id_str)
                .map(Self::OnchainSend)
                .context("Invalid ClientPaymentId"),
            _ => bail!("<kind> should be fi|fr|fs|ln|or|os"),
        }
    }
}

/// `<kind>_<id>`
impl Display for PaymentId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let prefix = self.prefix();
        match self {
            Self::OfferRecvReusable(claim_id) =>
                write!(f, "{prefix}_{claim_id}"),
            Self::OfferSend(client_payment_id) =>
                write!(f, "{prefix}_{client_payment_id}"),
            Self::Lightning(hash) => write!(f, "{prefix}_{hash}"),
            Self::OnchainRecv(txid) => write!(f, "{prefix}_{txid}"),
            Self::OnchainSend(client_payment_id) =>
                write!(f, "{prefix}_{client_payment_id}"),
        }
    }
}

#[cfg(any(test, feature = "test-utils"))]
mod opaque_metadata_arbitrary_impl {
    use proptest::arbitrary::Arbitrary;

    use super::*;

    impl Arbitrary for OpaqueMetadata {
        type Parameters = ();
        type Strategy = BoxedStrategy<Self>;

        fn arbitrary_with(_args: Self::Parameters) -> Self::Strategy {
            // Compact, with sorted keys and no big numbers, so
            // `serde_json::Value` roundtrips are canonical.
            let json = prop_oneof![
                Just(r#"{"comment":"thanks!"}"#),
                Just(r#"{"n":[1,2.5],"payer_data":{"name":"satoshi"}}"#),
                Just(r#""string""#),
                Just("[1,true,null]"),
                Just("-42"),
            ];
            json.prop_map(|json| {
                Self(RawValue::from_string(json.to_owned()).unwrap())
            })
            .boxed()
        }
    }
}

#[cfg(any(test, feature = "test-utils"))]
mod partner_fee_arbitrary_impl {
    use lexe_common::dec;
    use proptest::arbitrary::{Arbitrary, any};

    use super::*;

    impl Arbitrary for PartnerFeeFields {
        type Parameters = ();
        type Strategy = BoxedStrategy<Self>;

        fn arbitrary_with(_args: Self::Parameters) -> Self::Strategy {
            use proptest::strategy::Strategy;

            let user_pk = any::<UserPk>();
            // 5000 ppm (0.5%) to 500_000 ppm (50%)
            let prop_fee =
                option::of((5_000i32..=500_000).prop_map(Ppm::const_new));
            // 0 to 10_000 sats
            let base_fee =
                option::of((0u32..=10_000).prop_map(Amount::from_sats_u32));
            // Revshare tiers: [0.2, 0.5, 0.7, 0.8]
            let revshare = option::of(prop_oneof![
                Just(dec!(0.2)),
                Just(dec!(0.5)),
                Just(dec!(0.7)),
                Just(dec!(0.8)),
            ]);

            (user_pk, prop_fee, base_fee, revshare)
                .prop_map(|(user_pk, prop_fee, base_fee, revshare)| Self {
                    user_pk,
                    prop_fee,
                    base_fee,
                    revshare,
                })
                .boxed()
        }
    }
}

#[cfg(test)]
mod test {
    use std::{cmp::Ordering, fs};

    use lexe_common::test_utils::{arbitrary, roundtrip, snapshot};
    use lexe_crypto::rng::FastRng;
    use proptest::{arbitrary::any, prop_assert, prop_assert_eq, proptest};

    use super::*;

    #[test]
    fn opaque_metadata_deserialize() {
        let strict = serde_json::from_str::<OpaqueMetadata>;

        // Any non-empty JSON is kept as-is, up to `MAX_LEN` bytes
        for json in [r#"{ "a": 1 }"#, r#""str""#, "[]", "123456789012345678901"]
        {
            assert_eq!(strict(json).unwrap().as_str(), json);
        }
        let max = format!(r#""{}""#, "a".repeat(OpaqueMetadata::MAX_LEN - 2));
        strict(&max).unwrap();
        let too_large = format!(r#""{}""#, "a".repeat(OpaqueMetadata::MAX_LEN));
        strict(&too_large).unwrap_err();
        for json in ["null", "{}", "{ }"] {
            strict(json).unwrap_err();
        }

        // Lossy fields drop empty and invalid metadata instead
        #[derive(Deserialize)]
        struct Lossy {
            #[serde(
                default,
                deserialize_with = "OpaqueMetadata::deserialize_lossy"
            )]
            metadata: Option<OpaqueMetadata>,
        }
        let lossy =
            |json: &str| serde_json::from_str::<Lossy>(json).unwrap().metadata;
        assert_eq!(lossy("{}"), None);
        for json in ["null", "{}", "{ }", &too_large] {
            let json = format!(r#"{{"metadata":{json}}}"#);
            assert_eq!(lossy(&json), None, "{json}");
        }
        let metadata = lossy(r#"{"metadata":[1]}"#).unwrap();
        assert_eq!(metadata.as_str(), "[1]");

        // Optional fields and `parse_optional` treat empty metadata as `None`,
        // but still reject invalid metadata
        #[derive(Deserialize)]
        struct Optional {
            #[serde(
                default,
                deserialize_with = "deserialize_optional_metadata"
            )]
            metadata: Option<OpaqueMetadata>,
        }
        let optional = |json: &str| {
            let json = format!(r#"{{"metadata":{json}}}"#);
            serde_json::from_str::<Optional>(&json).map(|o| o.metadata)
        };
        let parse = OpaqueMetadata::parse_optional;
        for json in ["null", "{}", "{ }"] {
            assert_eq!(optional(json).unwrap(), None, "{json}");
            assert_eq!(parse(json).unwrap(), None, "{json}");
        }
        optional(&too_large).unwrap_err();
        parse(&too_large).unwrap_err();
        parse("not json").unwrap_err();
        assert_eq!(optional("[1]").unwrap().unwrap().as_str(), "[1]");
        assert_eq!(parse("[1]").unwrap().unwrap().as_str(), "[1]");

        roundtrip::json_string_roundtrip_proptest::<OpaqueMetadata>();
    }

    #[test]
    fn enums_roundtrips() {
        // Unit enums: full backwards compat check
        let expected_ser = r#"["inbound","outbound","info"]"#;
        roundtrip::json_unit_enum_backwards_compat::<PaymentDirection>(
            expected_ser,
        );
        let expected_ser = r#"["pending","completed","failed"]"#;
        roundtrip::json_unit_enum_backwards_compat::<PaymentStatus>(
            expected_ser,
        );

        // PaymentRail and PaymentKind have Unknown variants
        let expected_ser =
            r#"["onchain","invoice","offer","spontaneous","waived_fee"]"#;
        roundtrip::json_unit_enum_backwards_compat_with_unknown(
            PaymentRail::KNOWN_VARIANTS,
            expected_ser,
        );
        let expected_ser = r#"["onchain","invoice","offer","spontaneous","waived_channel_fee","waived_liquidity_fee","buy_cash_app","lightning_address","human_bitcoin_address","partner_fee_payout","auto_withdraw_onchain","exclusive_address"]"#;
        roundtrip::json_unit_enum_backwards_compat_with_unknown(
            PaymentKind::KNOWN_VARIANTS,
            expected_ser,
        );

        // FromStr/Display roundtrip
        roundtrip::fromstr_display_roundtrip_proptest::<PaymentDirection>();
        roundtrip::fromstr_display_roundtrip_proptest::<PaymentStatus>();
        roundtrip::fromstr_display_roundtrip_proptest::<PaymentRail>();
        roundtrip::fromstr_display_roundtrip_proptest::<PaymentKind>();

        // JSON string roundtrip
        roundtrip::json_string_roundtrip_proptest::<PaymentDirection>();
        roundtrip::json_string_roundtrip_proptest::<PaymentStatus>();
        roundtrip::json_string_roundtrip_proptest::<PaymentRail>();
        roundtrip::json_string_roundtrip_proptest::<PaymentKind>();
    }

    #[test]
    fn newtype_serde_roundtrip() {
        roundtrip::json_string_roundtrip_proptest::<PaymentCreatedIndex>();
        roundtrip::json_string_roundtrip_proptest::<PaymentUpdatedIndex>();
        roundtrip::json_string_roundtrip_proptest::<PaymentId>();
        roundtrip::json_string_roundtrip_proptest::<PaymentHash>();
        roundtrip::json_string_roundtrip_proptest::<PaymentPreimage>();
        roundtrip::json_string_roundtrip_proptest::<PaymentSecret>();
        roundtrip::json_string_roundtrip_proptest::<OfferId>();
        roundtrip::json_string_roundtrip_proptest::<LnClaimId>();
    }

    #[test]
    fn newtype_fromstr_display_roundtrip() {
        roundtrip::fromstr_display_roundtrip_proptest::<PaymentCreatedIndex>();
        roundtrip::fromstr_display_roundtrip_proptest::<PaymentUpdatedIndex>();
        roundtrip::fromstr_display_roundtrip_proptest::<PaymentId>();
        roundtrip::fromstr_display_roundtrip_proptest::<PaymentHash>();
        roundtrip::fromstr_display_roundtrip_proptest::<OfferId>();
        roundtrip::fromstr_display_roundtrip_proptest::<LnClaimId>();
        // `Display` for `PaymentPreimage` and `PaymentSecret` are redacted
        // roundtrip::fromstr_display_roundtrip_proptest::<PaymentPreimage>();
        // roundtrip::fromstr_display_roundtrip_proptest::<PaymentSecret>();
    }

    #[test]
    fn payment_kind_expect_rail_or_unknown() {
        use PaymentKind::*;

        // A kind on the expected rail is accepted.
        assert!(Invoice.expect_rail_or_unknown(PaymentRail::Invoice).is_ok());
        assert!(
            BuyCashApp
                .expect_rail_or_unknown(PaymentRail::Invoice)
                .is_ok()
        );
        assert!(
            LightningAddress
                .expect_rail_or_unknown(PaymentRail::Invoice)
                .is_ok()
        );

        // An unknown kind is always accepted.
        let unknown = Unknown(Box::from("future_kind"));
        assert!(unknown.expect_rail_or_unknown(PaymentRail::Invoice).is_ok());

        // A recognized kind on a different rail is rejected.
        assert!(
            Onchain
                .expect_rail_or_unknown(PaymentRail::Invoice)
                .is_err()
        );
    }

    #[test]
    fn payment_index_createdat_precedence() {
        let time1 = TimestampMs::from_secs_u32(1);
        let time2 = TimestampMs::from_secs_u32(2);
        let id1 = PaymentId::Lightning(PaymentHash([1; 32]));
        let id2 = PaymentId::Lightning(PaymentHash([2; 32]));

        let index12 = PaymentCreatedIndex {
            created_at: time1,
            id: id2,
        };
        let index21 = PaymentCreatedIndex {
            created_at: time2,
            id: id1,
        };

        assert!(index12 < index21, "created_at should take precedence");
    }

    #[test]
    fn payment_index_updatedat_precedence() {
        let time1 = TimestampMs::from_secs_u32(1);
        let time2 = TimestampMs::from_secs_u32(2);
        let id1 = PaymentId::Lightning(PaymentHash([1; 32]));
        let id2 = PaymentId::Lightning(PaymentHash([2; 32]));

        let index12 = PaymentUpdatedIndex {
            updated_at: time1,
            id: id2,
        };
        let index21 = PaymentUpdatedIndex {
            updated_at: time2,
            id: id1,
        };

        assert!(index12 < index21, "updated_at should take precedence");
    }

    #[test]
    fn payment_created_index_ordering_equivalence() {
        proptest!(|(
            idx1 in any::<PaymentCreatedIndex>(),
            idx2 in any::<PaymentCreatedIndex>()
        )| {
            let idx1_str = idx1.to_string();
            let idx2_str = idx2.to_string();

            let unserialized_order = idx1.cmp(&idx2);
            let string_serialized_order = idx1_str.cmp(&idx2_str);
            prop_assert_eq!(unserialized_order, string_serialized_order);
        });
    }

    #[test]
    fn payment_updated_index_ordering_equivalence() {
        proptest!(|(
            idx1 in any::<PaymentUpdatedIndex>(),
            idx2 in any::<PaymentUpdatedIndex>()
        )| {
            let idx1_str = idx1.to_string();
            let idx2_str = idx2.to_string();

            let unserialized_order = idx1.cmp(&idx2);
            let string_serialized_order = idx1_str.cmp(&idx2_str);
            prop_assert_eq!(unserialized_order, string_serialized_order);
        });
    }

    // ∀ idx ∈ PaymentCreatedIndex, MIN <= idx <= MAX
    // ∀  id ∈ PaymentId , MIN <= id <= MAX
    #[test]
    fn payment_created_index_bounds() {
        fn assert_bounds(
            idx: PaymentCreatedIndex,
        ) -> Result<(), proptest::prelude::TestCaseError> {
            // PaymentCreatedIndex bounds
            prop_assert!(matches!(
                PaymentCreatedIndex::MIN.cmp(&idx),
                Ordering::Less | Ordering::Equal,
            ));
            prop_assert!(matches!(
                idx.cmp(&PaymentCreatedIndex::MAX),
                Ordering::Less | Ordering::Equal,
            ));

            // PaymentId bounds
            prop_assert!(matches!(
                PaymentId::MIN.cmp(&idx.id),
                Ordering::Less | Ordering::Equal,
            ));
            prop_assert!(matches!(
                idx.id.cmp(&PaymentId::MAX),
                Ordering::Less | Ordering::Equal,
            ));

            Ok(())
        }

        proptest!(|(idx in any::<PaymentCreatedIndex>())| {
            assert_bounds(idx)?;

            assert_bounds(PaymentCreatedIndex {
                created_at: TimestampMs::MIN,
                id: idx.id,
            })?;
            assert_bounds(PaymentCreatedIndex {
                created_at: TimestampMs::MAX,
                id: idx.id,
            })?;
            assert_bounds(PaymentCreatedIndex {
                created_at: idx.created_at,
                id: PaymentId::MIN,
            })?;
            assert_bounds(PaymentCreatedIndex {
                created_at: idx.created_at,
                id: PaymentId::MAX,
            })?;
        });
    }

    // ∀ idx ∈ PaymentUpdatedIndex, MIN <= idx <= MAX
    // ∀  id ∈ PaymentId , MIN <= id <= MAX
    #[test]
    fn payment_updated_index_bounds() {
        fn assert_bounds(
            idx: PaymentUpdatedIndex,
        ) -> Result<(), proptest::prelude::TestCaseError> {
            // PaymentUpdatedIndex bounds
            prop_assert!(matches!(
                PaymentUpdatedIndex::MIN.cmp(&idx),
                Ordering::Less | Ordering::Equal,
            ));
            prop_assert!(matches!(
                idx.cmp(&PaymentUpdatedIndex::MAX),
                Ordering::Less | Ordering::Equal,
            ));

            // PaymentId bounds
            prop_assert!(matches!(
                PaymentId::MIN.cmp(&idx.id),
                Ordering::Less | Ordering::Equal,
            ));
            prop_assert!(matches!(
                idx.id.cmp(&PaymentId::MAX),
                Ordering::Less | Ordering::Equal,
            ));

            Ok(())
        }

        proptest!(|(idx in any::<PaymentUpdatedIndex>())| {
            assert_bounds(idx)?;

            assert_bounds(PaymentUpdatedIndex {
                updated_at: TimestampMs::MIN,
                id: idx.id,
            })?;
            assert_bounds(PaymentUpdatedIndex {
                updated_at: TimestampMs::MAX,
                id: idx.id,
            })?;
            assert_bounds(PaymentUpdatedIndex {
                updated_at: idx.updated_at,
                id: PaymentId::MIN,
            })?;
            assert_bounds(PaymentUpdatedIndex {
                updated_at: idx.updated_at,
                id: PaymentId::MAX,
            })?;
        });
    }

    #[test]
    fn payment_index_incompatible() {
        // Parsing `PaymentCreatedIndex` from `PaymentUpdatedIndex` string fails
        proptest!(|(
            created_idx in any::<PaymentCreatedIndex>(),
        )| {
            let created_str = created_idx.to_string();
            let parsed_updated =
                PaymentUpdatedIndex::from_str(&created_str);
            prop_assert!(parsed_updated.is_err());
        });

        // Parsing `PaymentUpdatedIndex` from `PaymentCreatedIndex` string fails
        proptest!(|(
            updated_idx in any::<PaymentUpdatedIndex>(),
        )| {
            let updated_str = updated_idx.to_string();
            let parsed_created =
                PaymentCreatedIndex::from_str(&updated_str);
            prop_assert!(parsed_created.is_err());
        });
    }

    #[test]
    fn payment_id_ordering_equivalence() {
        proptest!(|(id1 in any::<PaymentId>(), id2 in any::<PaymentId>())| {
            let id1_str = id1.to_string();
            let id2_str = id2.to_string();

            let unserialized_order = id1.cmp(&id2);
            let string_serialized_order = id1_str.cmp(&id2_str);
            prop_assert_eq!(unserialized_order, string_serialized_order);
        });
    }

    // ```bash
    // cargo test -p lexe-api-core --lib -- payment_id_gen_sample_data --ignored --nocapture
    // ```
    #[ignore]
    #[test]
    fn payment_id_gen_sample_data() {
        let mut rng = FastRng::from_u64(202504212022);
        let mut ids = arbitrary::gen_values(&mut rng, any::<PaymentId>(), 100);
        // only need one of each prefix
        ids.sort_unstable();
        ids.dedup_by_key(|id| id.prefix());
        for id in ids {
            println!("{id}");
        }
    }

    #[test]
    fn payment_id_deser_compat() {
        let inputs = r#"
--- v1
ln_003690453dac3e6c29db4e930c80f797fe0a05bc43ed2d9cff2a62fb7407d3e0
or_3045b3cf002d40b2ae2e2f0f4b3d657cad3d2d8995988fb78ce488d9ec7d8f30
os_0a19f5f961bc67b109ce060743141b59dad6cd1edc28a7dd72241fe97da407b3
--- v2 (bolt12 offers)
fr_00e32fe42d1249bd1299a2839c017584b09a924f935a5da5b121346950d2676d
fs_00996e6b999900e8e7273934a7f272eb367fd2ac394f10b3ea1c7164d212c5c5
"#;
        for input in snapshot::parse_sample_data(inputs) {
            let value1 = PaymentId::from_str(input).unwrap();
            let output = value1.to_string();
            let value2 = PaymentId::from_str(&output).unwrap();
            assert_eq!(value1, value2);
        }
    }

    #[test]
    #[cfg_attr(target_env = "sgx", ignore = "Can't read files in SGX")]
    fn basic_payment_deser_compat() {
        let snapshot =
            fs::read_to_string("test_data/basic_payment_snapshot.txt").unwrap();

        for input in snapshot::parse_sample_data(&snapshot) {
            let value1: BasicPaymentV1 = serde_json::from_str(input).unwrap();
            let output = serde_json::to_string(&value1).unwrap();
            let value2: BasicPaymentV1 = serde_json::from_str(&output).unwrap();
            assert_eq!(value1, value2);
        }
    }

    // NOTE: see `lexe_ln::payments::test::take_basic_payment_v2_snapshot` to
    // generate new sample data.
    #[test]
    #[cfg_attr(target_env = "sgx", ignore = "Can't read files in SGX")]
    fn basic_payment_v2_deser_compat() {
        let snapshot =
            fs::read_to_string("test_data/basic_payment_v2_snapshot.txt")
                .unwrap();

        for input in snapshot::parse_sample_data(&snapshot) {
            let value1: BasicPaymentV2 = serde_json::from_str(input).unwrap();
            let output = serde_json::to_string(&value1).unwrap();
            let value2: BasicPaymentV2 = serde_json::from_str(&output).unwrap();
            assert_eq!(value1, value2);
        }
    }

    #[test]
    fn db_payment_v2_deser_compat() {
        let inputs = r#"
--- Current state
{"id":"ln_003690453dac3e6c29db4e930c80f797fe0a05bc43ed2d9cff2a62fb7407d3e0","kind":"invoice","direction":"inbound","amount":"10000.123","fee":"12.345","partner":{"user_pk":"52b999003dd3add63f4c1e0a2b23ecbbe2cf10cb1a9e5ea3fcf19dd63e7b6b7e","prop_fee":5000,"base_fee":"1.0","revshare":"0.8"},"status":"completed","data":"3q2+7w==","preimage":"e8d19c2f0ba8f5a3b7b0aa1c69dbe1e01cf6bd3d0e4e2fcd7c8c9b4a3f2e1d09","version":2,"created_at":1721000000000,"updated_at":1721000000001}
--- Before the partner fee + preimage fields were added
{"id":"ln_003690453dac3e6c29db4e930c80f797fe0a05bc43ed2d9cff2a62fb7407d3e0","kind":"invoice","direction":"inbound","amount":"10000.123","fee":"12.345","status":"completed","data":"3q2+7w==","version":2,"created_at":1721000000000,"updated_at":1721000000001}
--- A v1-format payment; also predates the `version` field
{"id":"os_0a19f5f961bc67b109ce060743141b59dad6cd1edc28a7dd72241fe97da407b3","status":"pending","data":"3q2+7w==","created_at":1721000000000,"updated_at":1721000000001}
"#;
        for input in snapshot::parse_sample_data(inputs) {
            let value1: DbPaymentV2 = serde_json::from_str(input).unwrap();
            let output = serde_json::to_string(&value1).unwrap();
            let value2: DbPaymentV2 = serde_json::from_str(&output).unwrap();
            assert_eq!(value1, value2);
        }
    }
}
