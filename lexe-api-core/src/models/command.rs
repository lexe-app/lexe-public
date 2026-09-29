use std::{collections::BTreeSet, time::Duration};

use anyhow::{bail, ensure};
use bitcoin::{NetworkKind, address::NetworkUnchecked, base58, bip32::Xpub};
#[cfg(doc)]
use lexe_common::api::fiat_rates::FiatRates;
#[cfg(doc)]
use lexe_common::root_seed::RootSeed;
#[cfg(any(test, feature = "test-utils"))]
use lexe_common::test_utils::arbitrary;
use lexe_common::{
    api::{
        fiat_rates::IsoCurrencyCode,
        user::{NodePk, UserPk},
    },
    ln::{
        amount::Amount,
        balance::{LightningBalance, OnchainBalance},
        channel::{ChannelId, LxChannelDetails, UserChannelId},
        hashes::Txid,
        network::Network,
        priority::ConfirmationPriority,
        route::LxRoute,
    },
    ppm::Ppm,
    time::TimestampMs,
};
use lexe_enclave::enclave::Measurement;
use lexe_serde::{
    hexstr_or_bytes,
    optopt::{self, none},
};
#[cfg(any(test, feature = "test-utils"))]
use proptest_derive::Arbitrary;
use serde::{Deserialize, Serialize};

use crate::{
    types::{
        bolt12_invoice::Bolt12Invoice,
        bounded_string::BoundedString,
        continuation::LdkRouteContinuation,
        invoice::Invoice,
        offer::{MaxQuantity, Offer},
        payer_proof::PayerProof,
        payments::{
            ClientPaymentId, OpaqueMetadata, PaymentCreatedIndex, PaymentId,
            PaymentKind, PaymentUpdatedIndex,
        },
        username::Username,
    },
    vfs::{SINGLETON_DIRECTORY, VfsFileId},
};

// --- General --- //

/// Information about the Lexe node.
#[derive(Debug, Serialize, Deserialize)]
pub struct NodeInfo {
    pub version: semver::Version,
    pub measurement: Measurement,
    pub user_pk: UserPk,
    pub node_pk: NodePk,
    pub num_peers: usize,

    pub num_usable_channels: usize,
    pub num_channels: usize,
    /// Our lightning channel balance.
    pub lightning_balance: LightningBalance,

    /// Our on-chain wallet balance.
    pub onchain_balance: OnchainBalance,

    /// The channel manager's best synced block height.
    pub best_block_height: u32,
}

/// Diagnostic information for debugging purposes.
#[derive(Debug, Serialize, Deserialize)]
pub struct DebugInfo {
    /// Output descriptors for the on-chain wallet.
    pub descriptors: OnchainDescriptors,
    /// Legacy descriptors for wallets created <= node-v0.9.2.
    /// `None` if the node doesn't have a legacy wallet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legacy_descriptors: Option<OnchainDescriptors>,

    /// The total # of UTXOs tracked by BDK.
    pub num_utxos: usize,
    /// The # of confirmed UTXOs tracked by BDK.
    // TODO(max): LSP metrics should warn if this drops too low, as opening
    // zeroconf with unconfirmed inputs risks double spending of channel funds.
    pub num_confirmed_utxos: usize,
    /// The # of unconfirmed UTXOs tracked by BDK.
    pub num_unconfirmed_utxos: usize,

    /// The number of pending channel monitor updates.
    /// If this isn't 0, it's likely that at least one channel is paused.
    // TODO(max): This field is in the wrong place and should be removed.
    // To my knowledge it is only used by integration tests (in a hacky way) to
    // wait for a node to reach a quiescent state. The polling should be done
    // inside the server handler rather than by the client in the test harness.
    // This field is `Option` precisely so we can easily remove it later.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_monitor_updates: Option<usize>,
}

/// BIP84 wpkh output descriptors for the on-chain wallet.
///
/// Descriptor strings include origin info and checksum. Example:
/// "wpkh([be83839f/84'/0'/0']xpub6DCQ1YcqvZtSwGWMrwHELPehjWV3f2MGZ69yBADTxFEUAoLwb5Mp5GniQK6tTp3AgbngVz9zEFbBJUPVnkG7LFYt8QMTfbrNqs6FNEwAPKA/0/*)#dwvchw0k"
///
/// These are copy-pasteable into other wallets like Sparrow.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OnchainDescriptors {
    /// BIP389 multipath descriptor for all keychains:
    /// `wpkh([fp/84'/0'/0']xpub.../<0;1;2>/*)#checksum`
    /// (`<0;1>` for a legacy wallet).
    pub multipath_descriptor: String,

    /// External (receive) keychain descriptor.
    pub external_descriptor: String,

    /// Internal (change) keychain descriptor.
    pub internal_descriptor: String,

    /// Single-use keychain descriptor. `None` iff this is a legacy wallet.
    // compat: Added in node-v0.10.9
    #[serde(skip_serializing_if = "Option::is_none")]
    pub single_use_descriptor: Option<String>,

    /// Account-level xpub at `m/84'/{coin}'/0'` for legacy tools.
    pub account_xpub: Xpub,
}

impl OnchainDescriptors {
    /// [`Self::account_xpub`] in [SLIP-132] encoding: `zpub` on mainnet,
    /// `vpub` otherwise. Tools which import bare extended keys infer the
    /// script type from this prefix, and often treat `xpub` as P2PKH.
    ///
    /// [SLIP-132]: https://github.com/satoshilabs/slips/blob/master/slip-0132.md
    pub fn account_zpub(&self) -> String {
        // Version bytes, which base58check-encode to the `zpub`/`vpub` prefix.
        // NOTE: Not the ASCII bytes of the prefix!
        const ZPUB_VERSION: u32 = 0x04b2_4746;
        const VPUB_VERSION: u32 = 0x045f_1cf6;

        let version = match self.account_xpub.network {
            NetworkKind::Main => ZPUB_VERSION,
            NetworkKind::Test => VPUB_VERSION,
        };
        let mut bytes = self.account_xpub.encode();
        bytes[..4].copy_from_slice(&version.to_be_bytes());
        base58::encode_check(&bytes)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum GDriveStatus {
    Ok,
    Error(String),
    Disabled,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct BackupInfo {
    pub gdrive_status: GDriveStatus,
}

/// Request to query which node enclaves need provisioning, given the client's
/// trusted measurements.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
pub struct EnclavesToProvisionRequest {
    /// The enclave measurements the client trusts.
    /// Typically the `RELEASE_WINDOW_SIZE` latest from releases.json.
    pub trusted_measurements: BTreeSet<Measurement>,
}

/// A request for the current [`FiatRates`].
#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
pub struct GetFiatRatesRequest {
    /// `None` requests every rate we have; `Some` requests just those
    /// currencies. Fails if a code with no known rate is requested.
    pub currency_codes: Option<Vec<IsoCurrencyCode>>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(Arbitrary))]
pub struct SetupGDrive {
    /// The auth `code` which can used to obtain a set of GDrive credentials.
    /// - Applicable only in staging/prod.
    /// - If GDrive has not been setup, the node will acquire the full set of
    ///   GDrive credentials and persist them (encrypted ofc) in Lexe's DB.
    #[cfg_attr(test, proptest(strategy = "arbitrary::any_string()"))]
    pub google_auth_code: String,

    /// The password-encrypted [`RootSeed`] which can be backed up in
    /// GDrive.
    /// - Applicable only in staging/prod.
    /// - If Drive backup is not setup, instance will back up this encrypted
    ///   [`RootSeed`] in Google Drive. If a backup already exists, it is
    ///   overwritten.
    /// - We require the client to password-encrypt prior to sending the
    ///   provision request to prevent leaking the length of the password. It
    ///   also shifts the burden of running the 600K HMAC iterations from the
    ///   provision instance to the mobile app.
    #[serde(with = "hexstr_or_bytes")]
    pub encrypted_seed: Vec<u8>,
}

/// Lexe-related settings which the user configures on their node.
//
// A setting belongs here if it affects node behavior. Settings which only
// affect how the app presents things belong in the app's own `SettingsRs`
// (`app-rs/src/settings.rs`) instead.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
pub struct UserSettings {
    /// Where auto-withdrawals are sent.
    pub auto_withdraw_destination: Option<AutoWithdrawDestination>,
    /// Whether auto-withdrawal is paused. Auto-withdrawal runs only when it
    /// isn't paused and both the threshold and destination are set.
    // compat: Added in node-v0.10.11
    #[serde(default)]
    pub auto_withdraw_paused: bool,
    /// Withdraw all funds to [`Self::auto_withdraw_destination`] once the
    /// total balance, on-chain and Lightning, exceeds this amount.
    pub auto_withdraw_threshold: Option<Amount>,
    /// The user-preferred fiat currency. `None` if the user never set one.
    pub preferred_fiat_currency: Option<IsoCurrencyCode>,
}

impl UserSettings {
    pub const VFS_FILE_ID: &'static VfsFileId =
        &VfsFileId::new_const(SINGLETON_DIRECTORY, "user_settings");

    /// The fiat currency used when no preferred fiat currency is set.
    pub const DEFAULT_FIAT_CURRENCY: IsoCurrencyCode = IsoCurrencyCode::USD;

    /// The smallest allowed [`Self::auto_withdraw_threshold`], in sats.
    // TODO(nicole): Lower to 10,000 once we charge channel fees.
    pub const MIN_AUTO_WITHDRAW_THRESHOLD_SATS: u32 = 100_000;

    /// The user-preferred fiat currency, or [`Self::DEFAULT_FIAT_CURRENCY`]
    /// if the user never set one.
    pub fn fiat_currency(&self) -> IsoCurrencyCode {
        self.preferred_fiat_currency
            .unwrap_or(Self::DEFAULT_FIAT_CURRENCY)
    }

    /// Checks that these settings are valid for `network`.
    pub fn validate(&self, network: Network) -> anyhow::Result<()> {
        match &self.auto_withdraw_destination {
            Some(AutoWithdrawDestination::Address { address }) => ensure!(
                address.is_valid_for_network(network.to_bitcoin()),
                "Withdrawal address is for the wrong network"
            ),
            Some(AutoWithdrawDestination::Unknown) =>
                bail!("Unsupported auto-withdraw destination"),
            None => (),
        }

        if let Some(threshold) = self.auto_withdraw_threshold {
            let min_threshold =
                Amount::from_sats_u32(Self::MIN_AUTO_WITHDRAW_THRESHOLD_SATS);
            ensure!(
                threshold >= min_threshold,
                "Auto-withdrawal threshold must be at least {min_threshold} sats"
            );
        }

        Ok(())
    }
}

/// A partial update to the user's [`UserSettings`].
#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
pub struct UpdateUserSettingsRequest {
    /// The new auto-withdraw destination.
    ///
    /// `Some(None)` clears it.
    ///
    /// Setting a destination requires the `CloseChannel` and `PayOnchain`
    /// permissions, and a client with no spending limit.
    #[serde(default, skip_serializing_if = "none", with = "optopt")]
    pub auto_withdraw_destination: Option<Option<AutoWithdrawDestination>>,
    /// Whether to pause auto-withdrawal.
    ///
    /// Resuming (`Some(false)`) requires the `CloseChannel` and `PayOnchain`
    /// permissions, and a client with no spending limit.
    // compat: Added in node-v0.10.11
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_withdraw_paused: Option<bool>,
    /// The new auto-withdrawal threshold.
    ///
    /// `Some(None)` clears it.
    ///
    /// Setting a threshold requires the `CloseChannel` and `PayOnchain`
    /// permissions, and a client with no spending limit.
    #[serde(default, skip_serializing_if = "none", with = "optopt")]
    pub auto_withdraw_threshold: Option<Option<Amount>>,
    /// The new preferred fiat currency.
    pub preferred_fiat_currency: Option<IsoCurrencyCode>,
}

/// Where auto-withdrawals are sent.
//
// NOTE: This is exposed in the Rust SDK.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
pub enum AutoWithdrawDestination {
    /// A fixed on-chain address, valid for the node's network. Every
    /// withdrawal pays the same address.
    Address {
        #[cfg_attr(
            any(test, feature = "test-utils"),
            proptest(strategy = "arbitrary::any_mainnet_addr_unchecked()")
        )]
        address: bitcoin::Address<NetworkUnchecked>,
    },
    /// Any unrecognized destination; lets older clients deserialize settings
    /// written by newer nodes.
    #[serde(other)]
    Unknown,
}

// --- Channel Management --- //

#[derive(Serialize, Deserialize)]
pub struct ListChannelsResponse {
    pub channels: Vec<LxChannelDetails>,
}

/// The information required for the user node to open a channel to the LSP.
#[derive(Serialize, Deserialize)]
pub struct OpenChannelRequest {
    /// A user-provided id for this channel that's associated with the channel
    /// throughout its whole lifetime, as the Lightning protocol channel id is
    /// only known after negotiating the channel and creating the funding tx.
    ///
    /// This id is also used for idempotency. Retrying a request with the same
    /// `user_channel_id` won't accidentally open another channel.
    pub user_channel_id: UserChannelId,
    /// The value of the channel we want to open.
    pub value: Amount,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct OpenChannelResponse {
    /// The Lightning protocol channel id of the newly created channel.
    pub channel_id: ChannelId,
}

#[derive(Serialize, Deserialize)]
pub struct OpenChannelPreflightRequest {
    /// The value of the channel we want to open.
    pub value: Amount,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct OpenChannelPreflightResponse {
    /// The estimated on-chain fee required to execute the channel open.
    pub fee_estimate: Amount,
}

#[derive(Serialize, Deserialize)]
pub struct CloseChannelRequest {
    /// The id of the channel we want to close.
    pub channel_id: ChannelId,
    /// Set to true if the channel should be force closed (unilateral).
    /// Set to false if the channel should be cooperatively closed (bilateral).
    pub force_close: bool,
    /// The [`NodePk`] of our counterparty.
    ///
    /// If set to [`None`], the counterparty's [`NodePk`] will be determined by
    /// calling [`list_channels`]. Setting this to [`Some`] allows
    /// `close_channel` to avoid this relatively expensive [`Vec`] allocation.
    ///
    /// [`list_channels`]: lightning::ln::channelmanager::ChannelManager::list_channels
    pub maybe_counterparty: Option<NodePk>,
}

pub type CloseChannelPreflightRequest = CloseChannelRequest;

#[derive(Serialize, Deserialize)]
pub struct CloseChannelPreflightResponse {
    /// The estimated on-chain fee required to execute the channel close.
    pub fee_estimate: Amount,
}

// --- Syncing and updating payments data --- //

/// Upgradeable API struct for a [`PaymentId`].
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
pub struct PaymentIdStruct {
    /// The id of the payment to be fetched.
    pub id: PaymentId,
}

/// An upgradeable version of [`Vec<PaymentId>`].
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
pub struct VecPaymentId {
    pub ids: Vec<PaymentId>,
}

/// The index of the user's latest payment update, if they have any payments.
#[derive(Serialize, Deserialize)]
pub struct LatestPaymentUpdateResponse {
    /// The index of the latest payment update, or `None` if the user has no
    /// payments at all.
    pub latest_update: Option<PaymentUpdatedIndex>,
}

/// Sync a batch of new payments to local storage.
/// Results are returned in ascending `(created_at, payment_id)` order.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
pub struct GetNewPayments {
    /// Optional [`PaymentCreatedIndex`] at which the results should start,
    /// exclusive. Payments with an index less than or equal to this will
    /// not be returned.
    pub start_index: Option<PaymentCreatedIndex>,
    /// (Optional) the maximum number of results that can be returned.
    pub limit: Option<u16>,
}

/// Get a batch of payments in ascending `(updated_at, payment_id)` order.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
pub struct GetUpdatedPayments {
    /// `(updated_at, id)` index at which the results should start, exclusive.
    /// Payments with an index less than or equal to this will not be returned.
    pub start_index: Option<PaymentUpdatedIndex>,
    /// (Optional) the maximum number of results that can be returned.
    pub limit: Option<u16>,
}

/// Get a batch of payment metadata in asc `(updated_at, payment_id)` order.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
pub struct GetUpdatedPaymentMetadata {
    /// `(updated_at, id)` index at which the results should start, exclusive.
    /// Metadata with an index less than or equal to this will not be returned.
    pub start_index: Option<PaymentUpdatedIndex>,
    /// (Optional) the maximum number of results that can be returned.
    pub limit: Option<u16>,
}

/// Upgradeable API struct for a list of [`PaymentCreatedIndex`]s.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
pub struct PaymentCreatedIndexes {
    /// The string-serialized [`PaymentCreatedIndex`]s of the payments to be
    /// fetched. Typically, the ids passed here correspond to payments that
    /// the mobile client currently has stored locally as "pending"; the
    /// goal is to check whether any of these payments have been updated.
    pub indexes: Vec<PaymentCreatedIndex>,
}

/// A request to update the personal note on a payment. Pass `None` to clear.
#[derive(Clone, Serialize, Deserialize)]
pub struct UpdatePersonalNote {
    /// The index of the payment whose personal note should be updated.
    // TODO(max): The server side only needs the `PaymentId`.
    // This API should be changed to pass that instead.
    pub index: PaymentCreatedIndex,
    /// The updated note, or `None` to clear.
    // compat: Alias added in node-v0.9.7
    #[serde(rename = "note", alias = "personal_note")]
    pub personal_note: Option<BoundedString>,
}

/// A request to cancel a pending payment.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
pub struct CancelPaymentRequest {
    /// The id of the payment to cancel.
    pub id: PaymentId,
}

// --- BOLT11 Invoice Payments --- //

/// The default [`PaymentKind`] for invoice-rail request endpoints.
fn default_invoice_kind() -> PaymentKind {
    PaymentKind::Invoice
}

#[derive(Serialize, Deserialize)]
pub struct CreateInvoiceRequest {
    /// The invoice expiration duration, in seconds.
    /// Maximum: [`Self::MAX_EXPIRATION_SECS`].
    // compat: Alias added in node-v0.10.4
    #[serde(rename = "expiry_secs", alias = "expiration_secs")]
    pub expiration_secs: u32,

    /// The amount to encode into the invoice.
    pub amount: Option<Amount>,

    /// The description to be encoded into the invoice.
    ///
    /// If `None`, the `description` field inside the invoice will be an empty
    /// string (""), as lightning _requires_ a description (or description
    /// hash) to be set.
    /// NOTE: If both `description` and `description_hash` are set, node will
    /// return an error.
    pub description: Option<String>,

    /// A 256-bit hash. Commonly a hash of a long description.
    ///
    /// This field is used to associate description longer than 639 bytes to
    /// the invoice. Also known as '`h` tag in BOLT11'.
    ///
    /// This field is required to build invoices for the LNURL (LUD06)
    /// receiving flow. Not used in other flows.
    /// NOTE: If both `description` and `description_hash` are set, node will
    /// return an error.
    pub description_hash: Option<[u8; 32]>,

    /// The LUD-12 `comment` the payer already sent in the LNURL-pay callback
    /// that requested this invoice, stored with the inbound payment.
    // compat: Alias added in node-v0.10.8
    #[serde(rename = "payer_note", alias = "lud12_comment")]
    pub lud12_comment: Option<BoundedString>,

    /// An optional personal note for this invoice.
    /// Added in `node-v0.9.10`
    pub personal_note: Option<BoundedString>,

    /// The [`PaymentKind`] to label this inbound invoice payment with.
    /// `kind.rail()` must == `PaymentRail::Invoice` (or `kind` must be
    /// unknown), otherwise the request is rejected.
    ///
    /// Defaults to [`PaymentKind::Invoice`] if not set.
    // Added in `node-v0.9.11`
    #[serde(default = "default_invoice_kind")]
    pub kind: PaymentKind,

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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub partner_pk: Option<UserPk>,

    /// The partner-chosen proportional fee to charge on this payment.
    /// If `partner_pk` is set, this must be set to [`Some`].
    // Added in `node-v0.9.6`
    #[serde(skip_serializing_if = "Option::is_none")]
    pub partner_prop_fee: Option<Ppm>,

    /// The partner-chosen base fee to charge on this payment.
    ///
    /// If this is set, the invoice `amount` must also be set.
    // Added in `node-v0.9.6`
    #[serde(skip_serializing_if = "Option::is_none")]
    pub partner_base_fee: Option<Amount>,
    /// Opaque JSON to store with the payment, returned as its `metadata`.
    // compat: Added in node-v0.10.10
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<OpaqueMetadata>,
}

impl CreateInvoiceRequest {
    /// Maximum invoice expiration.
    /// Requests with `expiration_secs` greater than this value are rejected.
    pub const MAX_EXPIRATION_SECS: u32 = 7 * 24 * 60 * 60; // 1 week
}

impl Default for CreateInvoiceRequest {
    fn default() -> Self {
        Self {
            expiration_secs: 0,
            amount: None,
            description: None,
            description_hash: None,
            lud12_comment: None,
            personal_note: None,
            kind: default_invoice_kind(),
            partner_pk: None,
            partner_prop_fee: None,
            partner_base_fee: None,
            metadata: None,
        }
    }
}

#[derive(Serialize, Deserialize)]
pub struct CreateInvoiceResponse {
    pub invoice: Invoice,
    /// The [`PaymentCreatedIndex`] of the newly created invoice payment.
    ///
    /// Is always `Some` starting at `node-v0.8.10` and `lsp-v0.8.11`.
    //
    // TODO(max): Make non-Option once all servers are sufficiently upgraded.
    pub created_index: Option<PaymentCreatedIndex>,
}

#[derive(Serialize, Deserialize)]
pub struct PayInvoiceRequest {
    /// The invoice we want to pay.
    pub invoice: Invoice,
    /// Specifies the amount we will pay if the invoice to be paid is
    /// amountless. This field must be [`Some`] for amountless invoices.
    pub fallback_amount: Option<Amount>,
    /// The LUD-12 `comment` the payer already sent in the LNURL-pay callback
    /// that produced this invoice, persisted with the payment. The node sends
    /// nothing to the recipient.
    // compat: Alias added in node-v0.10.8
    #[serde(rename = "payer_note", alias = "lud12_comment")]
    pub lud12_comment: Option<BoundedString>,
    /// An optional personal note for this payment, useful if the
    /// receiver-provided description is insufficient.
    // compat: Alias added in node-v0.9.7
    #[serde(rename = "note", alias = "personal_note")]
    pub personal_note: Option<BoundedString>,
    /// The [`PaymentKind`] to label this outbound invoice payment with.
    /// `kind.rail()` must == `PaymentRail::Invoice` (or `kind` must be
    /// unknown), otherwise the request is rejected.
    ///
    /// Defaults to [`PaymentKind::Invoice`] if not set.
    // Added in `node-v0.9.11`
    #[serde(default = "default_invoice_kind")]
    pub kind: PaymentKind,
    /// The precomputed route from [`PayInvoicePreflightResponse`], which the
    /// caller should pass here to ensure that:
    ///
    /// 1) The preflighted fee that the user sees is actually what they pay
    /// 2) `pay_invoice` doesn't need to recompute the route, saving time and
    ///    compute.
    //
    // Added in `node-v0.9.12`
    pub ldk_route: Option<LdkRouteContinuation>,
    /// The partner's user_pk, if the partner is setting the fee for this
    /// payment instead of using Lexe's default fees.
    ///
    /// This must be set in order for `partner_prop_fee` and `partner_base_fee`
    /// to take effect.
    // Added in `node-v0.10.6`
    #[serde(skip_serializing_if = "Option::is_none")]
    pub partner_pk: Option<UserPk>,
    /// The partner-chosen proportional fee to charge on this payment, paid on
    /// top of the routing fees.
    // Added in `node-v0.10.6`
    #[serde(skip_serializing_if = "Option::is_none")]
    pub partner_prop_fee: Option<Ppm>,
    /// The partner-chosen base fee to charge on this payment, paid on top of
    /// the routing fees.
    // Added in `node-v0.10.6`
    #[serde(skip_serializing_if = "Option::is_none")]
    pub partner_base_fee: Option<Amount>,
    /// Opaque JSON to store with the payment, returned as its `metadata`.
    // compat: Added in node-v0.10.10
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<OpaqueMetadata>,
    /// If set, the node waits up to this long for the payment to finalize
    /// before responding, so the caller can then read the final payment
    /// without polling. The node caps the wait at [`MAX_PAYMENT_WAIT`] after
    /// receiving the request.
    ///
    /// [`MAX_PAYMENT_WAIT`]: lexe_common::constants::timeout::user_node_run_api::MAX_PAYMENT_WAIT
    // compat: Added in node-v0.10.10
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait_timeout: Option<Duration>,
    /// An absolute bound on the total fees for this payment, as reported in
    /// the payment's `fees`. Overrides the default fee limit in either
    /// direction.
    // compat: Added in node-v0.10.11
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fee_limit: Option<Amount>,
}

#[derive(Serialize, Deserialize)]
pub struct PayInvoiceResponse {
    /// When the node registered this payment.
    /// Used in the [`PaymentCreatedIndex`].
    pub created_at: TimestampMs,
}

#[derive(Serialize, Deserialize)]
pub struct PayInvoicePreflightRequest {
    /// The invoice we want to pay.
    pub invoice: Invoice,
    /// Specifies the amount we will pay if the invoice to be paid is
    /// amountless. This field must be [`Some`] for amountless invoices.
    pub fallback_amount: Option<Amount>,
    /// The [`PaymentKind`] the real payment will be labeled with.
    // Added in `node-v0.9.11`
    #[serde(default = "default_invoice_kind")]
    pub kind: PaymentKind,
    /// The partner's user_pk, if the partner is setting the fee for this
    /// payment instead of using Lexe's default fees.
    ///
    /// This must be set in order for `partner_prop_fee` and `partner_base_fee`
    /// to take effect.
    // Added in `node-v0.10.6`
    #[serde(skip_serializing_if = "Option::is_none")]
    pub partner_pk: Option<UserPk>,
    /// The partner-chosen proportional fee to charge on this payment, paid on
    /// top of the routing fees.
    // Added in `node-v0.10.6`
    #[serde(skip_serializing_if = "Option::is_none")]
    pub partner_prop_fee: Option<Ppm>,
    /// The partner-chosen base fee to charge on this payment, paid on top of
    /// the routing fees.
    // Added in `node-v0.10.6`
    #[serde(skip_serializing_if = "Option::is_none")]
    pub partner_base_fee: Option<Amount>,
    /// An absolute bound on the total fees for this payment, as reported in
    /// the payment's `fees`. Overrides the default fee limit in either
    /// direction.
    // compat: Added in node-v0.10.11
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fee_limit: Option<Amount>,
}

#[derive(Serialize, Deserialize)]
pub struct PayInvoicePreflightResponse {
    /// The total amount to-be-paid for the pre-flighted [`Invoice`],
    /// excluding the fees.
    ///
    /// This value may be different from the value originally requested if
    /// we had to reach `htlc_minimum_msat` for some intermediate hops.
    pub amount: Amount,
    /// The total amount of fees to-be-paid for the pre-flighted [`Invoice`].
    pub fees: Amount,
    /// The route used in the preflight, to be used for informational purposes.
    ///
    /// See `ldk_route` for how to pay the invoice along this route.
    // Added in `node-v0.7.8`
    pub route: LxRoute,
    /// A precomputed route that the caller should pass into
    /// [`PayInvoiceRequest`] to ensure that:
    ///
    /// 1) The preflighted fee that the user sees is actually what they pay
    /// 2) `pay_invoice` doesn't need to recompute the route, saving time and
    ///    compute.
    // Added in `node-v0.9.12`
    pub ldk_route: LdkRouteContinuation,
}

// --- BOLT12 Offer payments --- //

#[derive(Default, Serialize, Deserialize)]
pub struct CreateOfferRequest {
    /// The description to be encoded into the invoice.
    ///
    /// If `None`, the `description` field inside the invoice will be an empty
    /// string (""), as lightning _requires_ a description to be set.
    pub description: Option<BoundedString>,

    /// The `min_amount` we're requesting for payments using this offer.
    ///
    /// If `None`, the offer is variable amount and the payer can choose any
    /// value.
    ///
    /// If `Some`, the offer amount is lower-bounded and the payer must pay
    /// this value or higher (per item, see `max_quantity`). The offer amount
    /// must be a non-zero value if set.
    // Renamed in node-v0.9.4
    #[serde(alias = "amount")]
    pub min_amount: Option<Amount>,

    /// An optional expiration for the offer, in seconds from now.
    pub expiry_secs: Option<u32>,

    /// The max number of items that can be purchased in any one payment for
    /// the offer.
    ///
    /// NOTE: this is not related to single-use vs reusable offers.
    ///                                                                        
    /// The expected amount paid for this offer is `offer.min_amount *
    /// quantity`, where `offer.min_amount` is the value per item and
    /// `quantity` is the number of items chosen _by the payer_. The
    /// payer's chosen `quantity` must be in the range: `0 < quantity <=
    /// offer.max_quantity`.
    ///
    /// If `None`, defaults to `MaxQuantity::ONE`, i.e., the expected paid
    /// `amount` is just `offer.amount`.
    pub max_quantity: Option<MaxQuantity>,

    /// The issuer of the offer.
    ///
    /// If `Some`, offer will encode the string. Bolt12 spec expects this tring
    /// to be a domain or a `user@domain` address.
    /// If `None`, offer issuer will encode "lexe.app" as the issuer.
    pub issuer: Option<BoundedString>,
    //
    // TODO(phlip9): add a `single_use` field to the offer request? right now
    // all offers are reusable.
}

#[derive(Serialize, Deserialize)]
pub struct CreateOfferResponse {
    pub offer: Offer,
}

#[derive(Serialize, Deserialize)]
pub struct PayOfferPreflightRequest {
    /// The user-provided idempotency id for this payment.
    // compat: Renamed in node-v0.10.5
    #[serde(rename = "cid", alias = "client_payment_id")]
    pub client_payment_id: ClientPaymentId,
    /// The offer we want to pay.
    pub offer: Offer,
    /// Specifies the amount we will pay. If the offer specifies a minimum
    /// amount, `amount` should satisfy that minimum.
    // Renamed and made non-optional in node-v0.9.4
    // The old `fallback_amount = None` is technically valid and incompatible
    // but rare, due to offers not setting amounts often
    #[serde(alias = "fallback_amount")]
    pub amount: Amount,
    /// An optional BOLT 12 `payer_note` included with the invoice request and
    /// visible to the recipient. Must match [`PayOfferRequest::payer_note`].
    // compat: Added in node-v0.10.11
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payer_note: Option<BoundedString>,
    /// An absolute bound on the total fees for this payment, as reported in
    /// the payment's `fees`. Overrides the default fee limit in either
    /// direction.
    // compat: Added in node-v0.10.11
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fee_limit: Option<Amount>,
}

#[derive(Serialize, Deserialize)]
pub struct PayOfferPreflightResponse {
    /// The total amount to-be-paid for the pre-flighted [`Offer`],
    /// excluding the fees.
    ///
    /// This value may be different from the value originally requested if
    /// we had to reach `htlc_minimum_msat` for some intermediate hops.
    pub amount: Amount,
    /// The total amount of fees to-be-paid for the pre-flighted [`Offer`].
    pub fees: Amount,
    /// The route used in the preflight, to be used for informational purposes.
    ///
    /// See `invoice` and `ldk_route` for how to pay the offer along this
    /// route.
    // Added in node,lsp-v0.7.8
    pub route: LxRoute,
    /// The invoice fetched for this payment, which the caller should pass into
    /// [`PayOfferRequest`] with `ldk_route`.
    // Added in node-v0.10.11
    pub invoice: Bolt12Invoice,
    /// A precomputed route to `invoice` that the caller should pass into
    /// [`PayOfferRequest`] to ensure that:
    ///
    /// 1) The preflighted fee that the user sees is actually what they pay
    /// 2) `pay_offer` doesn't need to fetch an invoice or recompute the route,
    ///    saving time and compute.
    // Added in node-v0.10.11
    pub ldk_route: LdkRouteContinuation,
}

/// The default [`PaymentKind`] for offer-rail request endpoints.
fn default_offer_kind() -> PaymentKind {
    PaymentKind::Offer
}

#[derive(Serialize, Deserialize)]
pub struct PayOfferRequest {
    /// The user-provided idempotency id for this payment.
    // compat: Renamed in node-v0.10.5
    #[serde(rename = "cid", alias = "client_payment_id")]
    pub client_payment_id: ClientPaymentId,
    /// The offer we want to pay.
    pub offer: Offer,
    /// Specifies the amount we will pay. If the offer specifies a minimum
    /// amount, `amount` should satisfy that minimum.
    // Renamed and made non-optional in node-v0.9.4
    // The old `fallback_amount = None` is technically valid and incompatible
    // but rare, due to offers not setting amounts often
    #[serde(alias = "fallback_amount")]
    pub amount: Amount,
    /// An optional BOLT 12 `payer_note` included with the invoice request and
    /// visible to the recipient.
    pub payer_note: Option<BoundedString>,
    /// An optional personal note for this payment, useful if the
    /// receiver-provided description is insufficient.
    // compat: Alias added in node-v0.9.7
    #[serde(rename = "note", alias = "personal_note")]
    pub personal_note: Option<BoundedString>,
    /// The [`PaymentKind`] to label this outbound offer payment with.
    /// `kind.rail()` must == `PaymentRail::Offer` (or `kind` must be unknown),
    /// otherwise the request is rejected.
    ///
    /// Defaults to [`PaymentKind::Offer`] if not set.
    // Added in `node-v0.9.11`
    #[serde(default = "default_offer_kind")]
    pub kind: PaymentKind,
    /// The invoice from [`PayOfferPreflightResponse`], to pay instead of
    /// fetching a new one. Must match this request's `client_payment_id`,
    /// `offer`, `amount`, and `payer_note`.
    // compat: Added in node-v0.10.11
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invoice: Option<Bolt12Invoice>,
    /// The precomputed route from [`PayOfferPreflightResponse`]. Requires
    /// `invoice`.
    // compat: Added in node-v0.10.11
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ldk_route: Option<LdkRouteContinuation>,
    /// Opaque JSON to store with the payment, returned as its `metadata`.
    // compat: Added in node-v0.10.10
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<OpaqueMetadata>,
    /// If set, the node waits up to this long for the payment to finalize
    /// before responding, so the caller can then read the final payment
    /// without polling. The node caps the wait at [`MAX_PAYMENT_WAIT`] after
    /// receiving the request.
    ///
    /// [`MAX_PAYMENT_WAIT`]: lexe_common::constants::timeout::user_node_run_api::MAX_PAYMENT_WAIT
    // compat: Added in node-v0.10.10
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait_timeout: Option<Duration>,
    /// An absolute bound on the total fees for this payment, as reported in
    /// the payment's `fees`. Overrides the default fee limit in either
    /// direction.
    // compat: Added in node-v0.10.11
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fee_limit: Option<Amount>,
}

#[derive(Serialize, Deserialize)]
pub struct PayOfferResponse {
    /// When the node registered this payment. Used in the
    /// [`PaymentCreatedIndex`].
    pub created_at: TimestampMs,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
pub struct CreatePayerProofRequest {
    /// The payment to prove. Must be a completed outbound offer payment.
    pub id: PaymentId,
    /// Invoice fields to disclose on top of the ones a proof always carries.
    pub disclosures: PayerProofDisclosures,
    /// An optional note to bind to the proof.
    pub proof_note: Option<BoundedString>,
}

/// The BOLT12 invoice fields to include in the [`PayerProof`].
///
/// Note that `invreq_payer_id`, `invoice_payment_hash`, `invoice_node_id`,
/// `signature`, and `invoice_features` (if it exists) are always included.
//
// NOTE: This is exposed in the Rust SDK.
#[derive(Clone, Debug, Eq, PartialEq)]
#[derive(Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
// Uses Default impl to fill in omitted fields. Allows JSON wire users to avoid
// specifying each field.
#[serde(default)]
pub struct PayerProofDisclosures {
    // The field docs below are copied verbatim from the corresponding
    // `PayerProof` getters.
    /// The offer's advertised description.
    ///
    /// TLV type: 10 (`offer_description`)
    pub offer_description: bool,
    /// The payee's self-reported human-readable name.
    ///
    /// TLV type: 18 (`offer_issuer`)
    pub offer_issuer: bool,
    /// The message the payer sent to the payee when paying the offer.
    ///
    /// TLV type: 89 (`invreq_payer_note`)
    pub invreq_payer_note: bool,
    /// The amount the payee's invoice asked for.
    ///
    /// TLV type: 170 (`invoice_amount`)
    pub invoice_amount: bool,
    /// The timestamp when the payee created the invoice. This is not the same
    /// as a Lexe payment's `created_at`.
    ///
    /// TLV type: 164 (`invoice_created_at`)
    pub invoice_created_at: bool,

    /// Raw BOLT12 TLV types to disclose beyond the fields named above.
    ///
    /// The request fails if a given TLV type cannot be disclosed.
    #[cfg_attr(
        any(test, feature = "test-utils"),
        proptest(strategy = "arbitrary_impl::any_additional_disclosures()")
    )]
    pub additional_disclosures: BTreeSet<u64>,
}

impl PayerProofDisclosures {
    /// Discloses nothing beyond the fields a proof always carries.
    /// Useful as a base to spread over: `..PayerProofDisclosures::EMPTY`.
    pub const EMPTY: Self = Self {
        offer_description: false,
        offer_issuer: false,
        invreq_payer_note: false,
        invoice_amount: false,
        invoice_created_at: false,
        additional_disclosures: BTreeSet::new(),
    };
}

impl Default for PayerProofDisclosures {
    /// Discloses `offer_description`, `invreq_payer_note`, `invoice_amount`,
    /// and `invoice_created_at` by default.
    fn default() -> Self {
        Self {
            offer_description: true,
            invreq_payer_note: true,
            invoice_amount: true,
            invoice_created_at: true,
            ..Self::EMPTY
        }
    }
}

#[derive(Serialize, Deserialize)]
pub struct CreatePayerProofResponse {
    pub proof: PayerProof,
}

// --- On-chain payments --- //

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
pub struct GetNextUnusedAddressResponse {
    #[cfg_attr(
        any(test, feature = "test-utils"),
        proptest(strategy = "arbitrary::any_mainnet_addr_unchecked()")
    )]
    pub addr: bitcoin::Address<NetworkUnchecked>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
pub struct GetExclusiveAddressResponse {
    #[cfg_attr(
        any(test, feature = "test-utils"),
        proptest(strategy = "arbitrary::any_mainnet_addr_unchecked()")
    )]
    pub addr: bitcoin::Address<NetworkUnchecked>,
}

/// A request to sync one of the wallet's addresses.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
pub struct NodeCheckAddressRequest {
    #[cfg_attr(
        any(test, feature = "test-utils"),
        proptest(strategy = "arbitrary::any_mainnet_addr_unchecked()")
    )]
    pub address: bitcoin::Address<NetworkUnchecked>,
    /// The `synced_block_height` from the previous check's response, or
    /// `None` on the first check.
    pub synced_block_height: Option<u32>,
}

/// The response to a [`NodeCheckAddressRequest`].
#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
pub struct NodeCheckAddressResponse {
    /// The ids of the receives to the address that are unconfirmed, or
    /// confirmed at or after the request's `synced_block_height`.
    pub payment_ids: Vec<PaymentId>,
    /// The chain tip height the address was synced to.
    pub synced_block_height: u32,
}

/// A request to check an address for on-chain activity.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
pub struct CheckAddressRequest {
    /// The address to check.
    #[cfg_attr(
        any(test, feature = "test-utils"),
        proptest(strategy = "arbitrary::any_mainnet_addr_unchecked()")
    )]
    pub address: bitcoin::Address<NetworkUnchecked>,
    /// The `synced_block_height` from the previous check's response, or
    /// `None` on the first check.
    pub synced_block_height: Option<u32>,
}

/// The response to a [`CheckAddressRequest`].
#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
pub struct CheckAddressResponse {
    /// The ids of the receives to the address that are unconfirmed, or
    /// confirmed at or after the request's `synced_block_height`. They are
    /// recorded before this returns.
    pub payment_ids: Vec<PaymentId>,
    /// The block height the address has been synced to. Pass it back as the
    /// next check's `synced_block_height`.
    pub synced_block_height: u32,
}

#[derive(Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary, Debug))]
pub struct PayOnchainRequest {
    /// The identifier to use for this payment.
    // compat: Renamed in node-v0.10.5
    #[serde(rename = "cid", alias = "client_payment_id")]
    pub client_payment_id: ClientPaymentId,
    /// The address we want to send funds to.
    #[cfg_attr(
        any(test, feature = "test-utils"),
        proptest(strategy = "arbitrary::any_mainnet_addr_unchecked()")
    )]
    pub address: bitcoin::Address<NetworkUnchecked>,
    /// How much Bitcoin we want to send.
    pub amount: Amount,
    /// How quickly we want our transaction to be confirmed.
    /// The higher the priority, the more fees we will pay.
    // See LexeEsplora for the conversion to the target number of blocks
    pub priority: ConfirmationPriority,
    /// An optional personal note for this payment.
    // compat: Alias added in node-v0.9.7
    #[serde(rename = "note", alias = "personal_note")]
    pub personal_note: Option<BoundedString>,
    /// Opaque JSON to store with the payment, returned as its `metadata`.
    // compat: Added in node-v0.10.10
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<OpaqueMetadata>,
    /// An absolute bound on the on-chain fee for this payment.
    // compat: Added in node-v0.10.11
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fee_limit: Option<Amount>,
}

#[derive(Serialize, Deserialize)]
pub struct PayOnchainResponse {
    /// When the node registered this payment. Used in the
    /// [`PaymentCreatedIndex`].
    pub created_at: TimestampMs,
    /// The Bitcoin txid for the transaction we just submitted to the mempool.
    //
    // compat: deprecated in node-v0.10.5. No clients are actually using this
    // field. They still require the field to deserialize, so return an all-zero
    // dummy value.
    //
    // TODO(phlip9): remove this field
    #[deprecated(note = "since node-v0.10.5 this is now a dummy field")]
    #[serde(
        default = "helpers::some_txid_compat",
        skip_serializing_if = "Option::is_none"
    )]
    pub txid: Option<Txid>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct PayOnchainPreflightRequest {
    /// The identifier to use for this payment.
    // compat: Added in node-v0.10.5. New clients always send `Some`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_payment_id: Option<ClientPaymentId>,
    /// The address we want to send funds to.
    pub address: bitcoin::Address<NetworkUnchecked>,
    /// How much Bitcoin we want to send.
    pub amount: Amount,
    /// An absolute bound on the on-chain fee for this payment. Preflight fails
    /// if the normal or background fee estimate exceeds the limit, while a
    /// high estimate over the limit is omitted.
    // compat: Added in node-v0.10.11
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fee_limit: Option<Amount>,
}

#[derive(Serialize, Deserialize)]
pub struct PayOnchainPreflightResponse {
    /// Corresponds with [`ConfirmationPriority::High`]
    ///
    /// The high estimate is optional--we don't want to block the user from
    /// sending if they only have enough for a normal tx fee.
    pub high: Option<FeeEstimate>,
    /// Corresponds with [`ConfirmationPriority::Normal`]
    pub normal: FeeEstimate,
    /// Corresponds with [`ConfirmationPriority::Background`]
    pub background: FeeEstimate,
}

#[derive(Serialize, Deserialize)]
pub struct FeeEstimate {
    /// The fee amount estimate.
    pub amount: Amount,
}

// --- Sync --- //

#[derive(Serialize, Deserialize)]
pub struct ResyncRequest {
    /// If true, the LSP will full sync the BDK wallet and do a normal LDK
    /// sync.
    pub full_sync: bool,
}

// --- Username --- //

/// Upserts the user's custom human Bitcoin address.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
pub struct UpsertCustomHumanBitcoinAddress {
    /// Username for BIP-353 and LNURL.
    pub username: Username,
    /// Offer to be used to fetch invoices on BIP-353.
    pub offer: Offer,
}

/// Claims a generated human Bitcoin address.
///
/// This endpoint is used during node initialization to claim an auto-generated
/// human Bitcoin address. The address will have `is_primary: false` and
/// `is_generated: true`.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
pub struct UpsertGeneratedHumanBitcoinAddress {
    /// Offer to be used to fetch invoices on BIP-353.
    pub offer: Offer,
    /// The username to claim. This must be the username returned by
    /// `get_generated_username`.
    pub username: Username,
}

/// Response for `get_generated_username` endpoint.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
pub struct GetGeneratedUsernameResponse {
    /// The generated username that can be used for claiming an HBA.
    pub username: Username,
    /// Whether this user already has a claimed generated HBA.
    /// If true, the caller should skip calling
    /// `upsert_generated_human_bitcoin_address`.
    pub already_claimed: bool,
}

/// Response for `get_human_bitcoin_address`.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
pub struct GetHumanBitcoinAddressResponse {
    /// The user's active HBA.
    pub hba: ActiveHumanBitcoinAddress,
}

/// Response for `upsert_custom_human_bitcoin_address`.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
pub struct UpsertHumanBitcoinAddressResponse {
    /// The active HBA that was just claimed, renamed, or refreshed.
    pub hba: ActiveHumanBitcoinAddress,
}

/// The user's active Human Bitcoin Address, paired with whether they may
/// currently change it. This is what `get`/`upsert_*_human_bitcoin_address`
/// serve back to the app.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
pub struct ActiveHumanBitcoinAddress {
    /// The active HBA itself.
    pub hba: HumanBitcoinAddress,
    /// Whether the user can currently claim a *different* custom username.
    /// `true` when the user has no active custom HBA (never claimed one, or
    /// theirs has lapsed), is within the 24h grace period, or is past the
    /// 90-day freeze; `false` while frozen with an active custom HBA.
    pub updatable: bool,
}

/// The user's active Human Bitcoin Address: the active (non-expired) primary
/// custom HBA if present, otherwise the generated fallback.
/// Aliases are never returned here.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
pub struct HumanBitcoinAddress {
    /// Username for BIP-353 and LNURL.
    pub username: Username,
    /// Offer for fetching invoices on BIP-353.
    pub offer: Offer,
    /// The last time this Human Bitcoin Address was updated.
    pub updated_at: TimestampMs,
    /// When this Human Bitcoin Address expires, if applicable.
    ///
    /// Custom HBAs may or may not expire; generated fallbacks never expire.
    pub expires_at: Option<TimestampMs>,
    /// Whether this is the user's generated fallback HBA.
    pub is_generated: bool,
}

/// The legacy flat HBA shape returned by the deprecated v1
/// `*_human_bitcoin_address` endpoints, built from the v2 types above.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
pub struct HumanBitcoinAddressV1 {
    /// Current username for BIP-353 and LNURL.
    pub username: Option<Username>,
    /// Current offer for fetching invoices on BIP-353.
    pub offer: Option<Offer>,
    /// Last time the human Bitcoin address was updated.
    pub updated_at: Option<TimestampMs>,
    /// Whether the human Bitcoin address can be updated. Always `true` for
    /// generated addresses; for claimed addresses, depends on time-based
    /// freeze rules.
    pub updatable: bool,
}

impl From<GetHumanBitcoinAddressResponse> for HumanBitcoinAddressV1 {
    fn from(resp: GetHumanBitcoinAddressResponse) -> Self {
        Self::from(resp.hba)
    }
}

impl From<UpsertHumanBitcoinAddressResponse> for HumanBitcoinAddressV1 {
    fn from(resp: UpsertHumanBitcoinAddressResponse) -> Self {
        Self::from(resp.hba)
    }
}

impl From<ActiveHumanBitcoinAddress> for HumanBitcoinAddressV1 {
    fn from(active: ActiveHumanBitcoinAddress) -> Self {
        Self {
            username: Some(active.hba.username),
            offer: Some(active.hba.offer),
            updated_at: Some(active.hba.updated_at),
            updatable: active.updatable,
        }
    }
}

pub mod helpers {
    use bitcoin::hashes::Hash as _;

    use super::*;

    /// Return an all-zero Txid. Used to prevent old clients from failing to
    /// deserialize [`PayOnchainResponse`], even though they don't use the
    /// field.
    pub fn some_txid_compat() -> Option<Txid> {
        Some(Txid(bitcoin::Txid::from_byte_array([0u8; 32])))
    }
}

#[cfg(any(test, feature = "test-utils"))]
mod arbitrary_impl {
    use proptest::{
        arbitrary::{Arbitrary, any},
        strategy::{BoxedStrategy, Strategy},
    };

    use super::*;

    impl Arbitrary for PayOnchainPreflightRequest {
        type Parameters = ();
        type Strategy = BoxedStrategy<Self>;

        fn arbitrary_with(_args: Self::Parameters) -> Self::Strategy {
            (
                any::<Option<ClientPaymentId>>(),
                arbitrary::any_mainnet_addr_unchecked(),
                any::<Amount>(),
                any::<Option<Amount>>(),
            )
                .prop_map(|(client_payment_id, address, amount, fee_limit)| {
                    Self {
                        client_payment_id,
                        address,
                        amount,
                        fee_limit,
                    }
                })
                .boxed()
        }
    }

    /// The BOLT12 invoice TLV types a payer proof is allowed to disclose:
    /// the invoice's whole TLV stream minus `invreq_metadata` (0) and
    /// `signature` (240).
    ///
    /// Only feeds test data, so it's fine for this to fall behind the spec;
    /// a missing type just narrows what the proptest explores.
    #[rustfmt::skip]
    const DISCLOSABLE_TLV_TYPES: &[u64] = &[
        // offer
        2, 4, 6, 8, 10, 12, 14, 16, 18, 20, 22,
        // invoice request
        80, 82, 84, 86, 88, 89, 90, 91,
        // invoice
        160, 162, 164, 166, 168, 170, 172, 174, 176,
    ];

    /// An arbitrary subset of [`DISCLOSABLE_TLV_TYPES`].
    pub(super) fn any_additional_disclosures()
    -> impl Strategy<Value = BTreeSet<u64>> {
        let types = DISCLOSABLE_TLV_TYPES;
        proptest::sample::subsequence(types, 0..=types.len())
            .prop_map(BTreeSet::from_iter)
    }
}

#[cfg(test)]
mod test {
    use std::str::FromStr;

    use lexe_common::test_utils::roundtrip;

    use super::*;

    #[test]
    fn get_fiat_rates_request_roundtrip() {
        roundtrip::json_value_roundtrip_proptest::<GetFiatRatesRequest>();
    }

    #[test]
    fn user_settings_roundtrip() {
        roundtrip::json_value_roundtrip_proptest::<UserSettings>();
    }

    #[test]
    fn update_user_settings_request_roundtrip() {
        roundtrip::json_value_roundtrip_proptest::<UpdateUserSettingsRequest>();
    }

    #[test]
    fn pay_onchain_preflight_roundtrip() {
        roundtrip::json_value_roundtrip_proptest::<PayOnchainPreflightRequest>(
        );
    }

    #[test]
    fn payment_id_struct_roundtrip() {
        roundtrip::query_string_roundtrip_proptest::<PaymentIdStruct>();
    }

    #[test]
    fn get_new_payments_roundtrip() {
        roundtrip::query_string_roundtrip_proptest::<GetNewPayments>();
    }

    #[test]
    fn payment_indexes_roundtrip() {
        // This is serialized as JSON, not query strings.
        roundtrip::json_value_roundtrip_proptest::<PaymentCreatedIndexes>();
    }

    #[test]
    fn cancel_payment_request_roundtrip() {
        roundtrip::json_value_roundtrip_proptest::<CancelPaymentRequest>();
    }

    #[test]
    fn get_address_response_roundtrip() {
        roundtrip::json_value_roundtrip_proptest::<GetNextUnusedAddressResponse>(
        );
        roundtrip::json_value_roundtrip_proptest::<GetExclusiveAddressResponse>(
        );
    }

    #[test]
    fn node_check_address_roundtrip() {
        roundtrip::json_value_roundtrip_proptest::<NodeCheckAddressRequest>();
        // `BasicPaymentV2::related_ids` serializes in `HashSet` order.
        roundtrip::json_string_roundtrip_proptest::<NodeCheckAddressResponse>();
    }

    #[test]
    fn check_address_roundtrip() {
        roundtrip::json_value_roundtrip_proptest::<CheckAddressRequest>();
        // `BasicPaymentV2::related_ids` serializes in `HashSet` order.
        roundtrip::json_string_roundtrip_proptest::<CheckAddressResponse>();
    }

    #[test]
    fn setup_gdrive_request_roundtrip() {
        roundtrip::json_string_roundtrip_proptest::<SetupGDrive>();
    }

    #[test]
    fn upsert_custom_human_bitcoin_address_roundtrip() {
        roundtrip::json_value_roundtrip_proptest::<
            UpsertCustomHumanBitcoinAddress,
        >();
    }

    #[test]
    fn upsert_generated_human_bitcoin_address_request_roundtrip() {
        roundtrip::json_value_roundtrip_proptest::<
            UpsertGeneratedHumanBitcoinAddress,
        >();
    }

    #[test]
    fn get_generated_username_response_roundtrip() {
        roundtrip::json_value_roundtrip_proptest::<GetGeneratedUsernameResponse>(
        );
    }

    #[test]
    fn human_bitcoin_address_response_roundtrip() {
        roundtrip::json_value_roundtrip_proptest::<HumanBitcoinAddressV1>();
    }

    #[test]
    fn get_human_bitcoin_address_response_roundtrip() {
        roundtrip::json_value_roundtrip_proptest::<
            GetHumanBitcoinAddressResponse,
        >();
    }

    #[test]
    fn upsert_human_bitcoin_address_response_roundtrip() {
        roundtrip::json_value_roundtrip_proptest::<
            UpsertHumanBitcoinAddressResponse,
        >();
    }

    #[test]
    fn create_payer_proof_request_roundtrip() {
        roundtrip::json_value_roundtrip_proptest::<CreatePayerProofRequest>();
    }

    /// Check `account_zpub` against the BIP84 account 0 test vector.
    #[test]
    fn account_zpub_bip84_vector() {
        let zpub = "zpub6rFR7y4Q2AijBEqTUquhVz398htDFrtymD9xYYfG1m4wAcvPhXNfE3EfH1r1ADqtfSdVCToUG868RvUUkgDKf31mGDtKsAYz2oz2AGutZYs";

        // Swap in the BIP32 mainnet xpub version to get the plain xpub.
        const XPUB_VERSION: u32 = 0x0488_b21e;
        let mut bytes = base58::decode_check(zpub).unwrap();
        bytes[..4].copy_from_slice(&XPUB_VERSION.to_be_bytes());
        let account_xpub = Xpub::decode(&bytes).unwrap();

        let descriptors = OnchainDescriptors {
            multipath_descriptor: String::new(),
            external_descriptor: String::new(),
            internal_descriptor: String::new(),
            single_use_descriptor: None,
            account_xpub,
        };
        assert_eq!(descriptors.account_zpub(), zpub);
    }

    /// Sanity check the `DebugInfo` serialization against a hard-coded string.
    #[test]
    fn debug_info_serialization() {
        // Account-level xpub (from BDK tests)
        let account_xpub = Xpub::from_str(
            "xpub6DCQ1YcqvZtSwGWMrwHELPehjWV3f2MGZ69yBADTxFEUAoLwb5Mp5GniQK6tTp3AgbngVz9zEFbBJUPVnkG7LFYt8QMTfbrNqs6FNEwAPKA"
        ).unwrap();

        // Descriptors with real checksums (computed via miniscript)
        let descriptor = "wpkh([be83839f/84'/0'/0']xpub6DCQ1YcqvZtSwGWMrwHELPehjWV3f2MGZ69yBADTxFEUAoLwb5Mp5GniQK6tTp3AgbngVz9zEFbBJUPVnkG7LFYt8QMTfbrNqs6FNEwAPKA/<0;1;2>/*)#rfagqskt".to_owned();
        let external_descriptor = "wpkh([be83839f/84'/0'/0']xpub6DCQ1YcqvZtSwGWMrwHELPehjWV3f2MGZ69yBADTxFEUAoLwb5Mp5GniQK6tTp3AgbngVz9zEFbBJUPVnkG7LFYt8QMTfbrNqs6FNEwAPKA/0/*)#dwvchw0k".to_owned();
        let internal_descriptor = "wpkh([be83839f/84'/0'/0']xpub6DCQ1YcqvZtSwGWMrwHELPehjWV3f2MGZ69yBADTxFEUAoLwb5Mp5GniQK6tTp3AgbngVz9zEFbBJUPVnkG7LFYt8QMTfbrNqs6FNEwAPKA/1/*)#u6fe2mlw".to_owned();
        let single_use_descriptor = "wpkh([be83839f/84'/0'/0']xpub6DCQ1YcqvZtSwGWMrwHELPehjWV3f2MGZ69yBADTxFEUAoLwb5Mp5GniQK6tTp3AgbngVz9zEFbBJUPVnkG7LFYt8QMTfbrNqs6FNEwAPKA/2/*)#x0x6ydx0".to_owned();

        let debug_info = DebugInfo {
            descriptors: OnchainDescriptors {
                multipath_descriptor: descriptor.clone(),
                external_descriptor: external_descriptor.clone(),
                internal_descriptor: internal_descriptor.clone(),
                single_use_descriptor: Some(single_use_descriptor.clone()),
                account_xpub,
            },
            legacy_descriptors: None,
            num_utxos: 5,
            num_confirmed_utxos: 3,
            num_unconfirmed_utxos: 2,
            pending_monitor_updates: Some(0),
        };

        // Serialize and check against expected JSON.
        // NOTE: Do NOT remove this raw string check. We're sanity-checking how
        // it looks in serialized form.
        let json = serde_json::to_string_pretty(&debug_info).unwrap();
        let expected = r#"{
  "descriptors": {
    "multipath_descriptor": "wpkh([be83839f/84'/0'/0']xpub6DCQ1YcqvZtSwGWMrwHELPehjWV3f2MGZ69yBADTxFEUAoLwb5Mp5GniQK6tTp3AgbngVz9zEFbBJUPVnkG7LFYt8QMTfbrNqs6FNEwAPKA/<0;1;2>/*)#rfagqskt",
    "external_descriptor": "wpkh([be83839f/84'/0'/0']xpub6DCQ1YcqvZtSwGWMrwHELPehjWV3f2MGZ69yBADTxFEUAoLwb5Mp5GniQK6tTp3AgbngVz9zEFbBJUPVnkG7LFYt8QMTfbrNqs6FNEwAPKA/0/*)#dwvchw0k",
    "internal_descriptor": "wpkh([be83839f/84'/0'/0']xpub6DCQ1YcqvZtSwGWMrwHELPehjWV3f2MGZ69yBADTxFEUAoLwb5Mp5GniQK6tTp3AgbngVz9zEFbBJUPVnkG7LFYt8QMTfbrNqs6FNEwAPKA/1/*)#u6fe2mlw",
    "single_use_descriptor": "wpkh([be83839f/84'/0'/0']xpub6DCQ1YcqvZtSwGWMrwHELPehjWV3f2MGZ69yBADTxFEUAoLwb5Mp5GniQK6tTp3AgbngVz9zEFbBJUPVnkG7LFYt8QMTfbrNqs6FNEwAPKA/2/*)#x0x6ydx0",
    "account_xpub": "xpub6DCQ1YcqvZtSwGWMrwHELPehjWV3f2MGZ69yBADTxFEUAoLwb5Mp5GniQK6tTp3AgbngVz9zEFbBJUPVnkG7LFYt8QMTfbrNqs6FNEwAPKA"
  },
  "num_utxos": 5,
  "num_confirmed_utxos": 3,
  "num_unconfirmed_utxos": 2,
  "pending_monitor_updates": 0
}"#;
        assert_eq!(json, expected);

        // Verify deserialization roundtrips
        let back: DebugInfo = serde_json::from_str(&json).unwrap();
        assert_eq!(back.num_utxos, 5);
        assert_eq!(back.num_confirmed_utxos, 3);
        assert_eq!(back.num_unconfirmed_utxos, 2);
        assert_eq!(back.descriptors.multipath_descriptor, descriptor);
        assert_eq!(back.descriptors.external_descriptor, external_descriptor);
        assert_eq!(back.descriptors.internal_descriptor, internal_descriptor);
        assert_eq!(
            back.descriptors.single_use_descriptor,
            Some(single_use_descriptor)
        );
        assert_eq!(
            back.descriptors.account_xpub,
            debug_info.descriptors.account_xpub
        );
        assert!(back.legacy_descriptors.is_none());
        assert_eq!(back.pending_monitor_updates, Some(0));
    }

    /// Compat: a new node must accept a `PayInvoiceRequest` from an old client
    /// that predates (and so omits) the `ldk_route` field.
    #[test]
    fn pay_invoice_request_compat() {
        // A `PayInvoiceRequest` as serialized by a node-v0.9.11 client, which
        // predates the `ldk_route` field (added in node-v0.9.12).
        let json = r#"{
  "invoice": "lnbc1pn79l2rdqqpp5y3u8cttsjvusa34xnx9ceh8watmrvy99qw7pwpsvxjq3zl2mm8wscqpcsp5p4wrl7xfrgxj3w05ksjv2qtccyt0feg2c0suwcjc5pyrawxvlt0q9qyysgqxqyz5vqnp4q0vzagw8x7r9eyalw35t0u6syql8rtqf9tejep0z6xrwkqrua5advrzjqv22wafr68wtchd4vzq7mj7zf2uzpv67xsaxcemfzak7wp7p0r29wrf0egqqy2sqqcqqqqqqqqqqhwqqfqrzjqv22wafr68wtchd4vzq7mj7zf2uzpv67xsaxcemfzak7wp7p0r29wzmk4uqqj5sqqyqqqqqqqqqqhwqqfqrzjqv22wafr68wtchd4vzq7mj7zf2uzpv67xsaxcemfzak7wp7p0r29wz2g6uqqt5cqqcqqqqqqqqqqhwqqfqd5xs0luhzmmdmevhqtcyuwrcr43pq3xpmtdvdenvcsslg8vuhmfyqtcs3y54yxpsw8wlt5epz0y0y64ul7fc37zt5cklumx0u6at2dcphm9mhh",
  "fallback_amount": null,
  "payer_note": null,
  "note": null,
  "kind": "invoice"
}"#;
        let req = serde_json::from_str::<PayInvoiceRequest>(json).unwrap();
        assert!(req.ldk_route.is_none());
        assert!(req.wait_timeout.is_none());
    }
}
