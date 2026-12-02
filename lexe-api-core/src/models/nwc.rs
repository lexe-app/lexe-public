//! Nostr Wallet Connect ([NIP-47]) types.
//!
//! We mirror the few `nostr` crate types we need instead of depending on
//! `nostr`, which would add a deep dependency tree for every `lexe-api-core`
//! user. Crates that use `nostr` convert at the boundary.
//!
//! [NIP-47]: https://github.com/nostr-protocol/nips/blob/master/47.md

use std::{collections::BTreeSet, fmt, str::FromStr};

use anyhow::ensure;
use bytes::Bytes;
use lexe_byte_array::ByteArray;
#[cfg(any(test, feature = "test-utils"))]
use lexe_common::test_utils::arbitrary;
use lexe_common::{RefCast, time::TimestampMs};
use lexe_serde::{
    base64_or_bytes, hexstr_or_bytes,
    optopt::{self, none},
};
use lexe_std::const_utils;
#[cfg(any(test, feature = "test-utils"))]
use proptest_derive::Arbitrary;
use serde::{Deserialize, Serialize};
use serde_with::{DeserializeFromStr, SerializeDisplay};

use crate::{
    budget::models::{BudgetInfo, BudgetParams, UpdateBudgetParams},
    types::payments::{DbPaymentV2, PaymentDirection, PaymentStatus},
};

/// A Nostr x-only public key, serialized as a 64-character hex string. Like
/// `nostr::PublicKey`, it isn't validated as a curve point.
#[derive(Copy, Clone, Eq, Hash, PartialEq, RefCast)]
#[derive(Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
#[repr(transparent)]
pub struct NostrPk(#[serde(with = "hexstr_or_bytes")] pub [u8; 32]);

lexe_byte_array::impl_byte_array!(NostrPk, 32);
lexe_byte_array::impl_debug_display_as_hex!(NostrPk);
lexe_byte_array::impl_fromstr_fromhex!(NostrPk, 32);

impl NostrPk {
    pub const fn from_ref(bytes: &[u8; 32]) -> &Self {
        const_utils::const_ref_cast(bytes)
    }
}

/// Upgradeable API struct for a [`NostrPk`].
#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
pub struct NostrPkStruct {
    pub nostr_pk: NostrPk,
}

/// An NWC-08 `state` token from a client's auth URI, echoed in its info event.
/// Encoded as 16 to 64 bytes of lowercase hex.
#[derive(Clone, Debug, Eq, PartialEq)]
#[derive(SerializeDisplay, DeserializeFromStr)]
pub struct NwcAuthState(String);

impl NwcAuthState {
    /// Minimum allowed by NWC-08 (128 bits).
    const MIN_BYTES: usize = 16;
    const MAX_BYTES: usize = 64;

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for NwcAuthState {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> anyhow::Result<Self> {
        let is_lower_hex =
            s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        ensure!(is_lower_hex, "NWC auth state must be lowercase hex");
        let (min, max) = (Self::MIN_BYTES, Self::MAX_BYTES);
        let len = s.len();
        ensure!(
            len.is_multiple_of(2) && (2 * min..=2 * max).contains(&len),
            "NWC auth state must be {min} to {max} bytes",
        );
        Ok(Self(s.to_owned()))
    }
}

impl fmt::Display for NwcAuthState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(any(test, feature = "test-utils"))]
impl proptest::arbitrary::Arbitrary for NwcAuthState {
    type Parameters = ();
    type Strategy = proptest::strategy::BoxedStrategy<Self>;

    fn arbitrary_with(_args: Self::Parameters) -> Self::Strategy {
        use lexe_hex::hex;
        use proptest::{arbitrary::any, collection::vec, strategy::Strategy};

        vec(any::<u8>(), Self::MIN_BYTES..=Self::MAX_BYTES)
            .prop_map(|bytes| Self(hex::encode(&bytes)))
            .boxed()
    }
}

/// A NWC client as represented in the DB, minus the timestamp fields.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
pub struct DbNwcClientFields {
    /// The NWC client app's Nostr public key (identifies the caller).
    pub client_nostr_pk: NostrPk,
    /// The wallet service's Nostr public key (identifies this wallet).
    pub wallet_nostr_pk: NostrPk,
    /// VFS-encrypted client data (the label).
    #[serde(with = "base64_or_bytes")]
    pub ciphertext: Vec<u8>,
    /// The wallet-signed NIP-47 `13194` info event as JSON, served by the
    /// relay for capability discovery.
    #[serde(with = "base64_or_bytes")]
    pub info_event: Vec<u8>,
    /// Plaintext copies of the client's encrypted expiration and revocation,
    /// so the relay can skip invalid clients. The node only trusts the
    /// encrypted copies.
    pub expires_at: Option<TimestampMs>,
    pub is_revoked: bool,
}

/// Full NWC client record from the DB.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
pub struct DbNwcClient {
    #[serde(flatten)]
    pub fields: DbNwcClientFields,
    pub created_at: TimestampMs,
    pub updated_at: TimestampMs,
}

/// Information about an existing NWC client.
///
/// This is used for listing clients to the app.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
pub struct NwcClientInfo {
    /// The client public key (identifies the caller of this connection).
    pub client_nostr_pk: NostrPk,
    /// The wallet service public key (identifies this connection).
    pub wallet_nostr_pk: NostrPk,
    /// Human-readable label for this connection.
    #[cfg_attr(
        any(test, feature = "test-utils"),
        proptest(strategy = "arbitrary::any_string()")
    )]
    pub label: String,
    /// The NWC methods granted to this connection.
    pub methods: BTreeSet<nip47::NwcMethod>,
    /// The NWC notification types granted to this connection.
    pub notification_types: BTreeSet<nip47::NwcNotificationType>,
    /// The connection's budget. [`None`] means no spending limit.
    pub budget: Option<BudgetInfo>,
    /// When this connection was created.
    pub created_at: TimestampMs,
    /// When this connection expires. [`None`] means it never expires.
    pub expires_at: Option<TimestampMs>,
    /// Whether this connection has been revoked. Revocation is permanent.
    pub is_revoked: bool,
    /// When this connection was last updated.
    pub updated_at: TimestampMs,
}

// ---- Requests and responses App <-> Node ---- //

/// A request to list NWC clients.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Eq, PartialEq, Arbitrary))]
pub struct ListNwcClients {
    /// Whether to return only clients which are currently valid.
    pub valid_only: bool,
}

/// Response to list NWC clients.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
pub struct ListNwcClientResponse {
    pub clients: Vec<NwcClientInfo>,
}

/// Request to create an NWC client, or replace an existing one with the same
/// `client_nostr_pk`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "test-utils"), derive(PartialEq, Arbitrary))]
pub struct CreateNwcClientRequest {
    /// Client-generated Nostr public key.
    pub client_nostr_pk: NostrPk,
    /// Optional `state` token from an NWC-08 auth URI.
    pub auth_state: Option<NwcAuthState>,
    /// Human-readable label for this client, at most 64 bytes.
    #[cfg_attr(
        any(test, feature = "test-utils"),
        proptest(strategy = "arbitrary::any_string()")
    )]
    pub label: String,
    /// The NWC methods to grant this client, besides `get_info`, which every
    /// client is granted. Must include another method. Each must be
    /// supported, and the caller must hold the permission to grant it.
    pub methods: BTreeSet<nip47::NwcMethod>,
    /// The NWC notification types to grant this client. Each must be
    /// supported. May be empty.
    pub notification_types: BTreeSet<nip47::NwcNotificationType>,
    /// The spending budget to enforce for this client.
    pub budget: BudgetParams,
    /// The time after which the node should reject this client.
    /// [`None`] indicates that the client will never expire (use carefully!).
    pub expires_at: Option<TimestampMs>,
}

/// Request to update an existing NWC client. Fields which are [`None`] are
/// not updated.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "test-utils"), derive(PartialEq, Arbitrary))]
pub struct UpdateNwcClientRequest {
    /// The client public key identifying the client to update.
    pub client_nostr_pk: NostrPk,
    /// Set this client's label, at most 64 bytes.
    #[cfg_attr(
        any(test, feature = "test-utils"),
        proptest(strategy = "arbitrary::any_option_string()")
    )]
    pub label: Option<String>,
    /// Set the NWC methods granted to this client, like
    /// [`CreateNwcClientRequest::methods`].
    pub methods: Option<BTreeSet<nip47::NwcMethod>>,
    /// Set the NWC notification types granted to this client, like
    /// [`CreateNwcClientRequest::notification_types`].
    pub notification_types: Option<BTreeSet<nip47::NwcNotificationType>>,
    /// Set this client's expiration (`Some(None)` means never expire).
    #[serde(default, skip_serializing_if = "none", with = "optopt")]
    pub expires_at: Option<Option<TimestampMs>>,
    /// Update the client's spending budget.
    #[serde(default)]
    pub budget: UpdateBudgetParams,
    /// Set this to revoke the client. Revocation is permanent, so you cannot
    /// unrevoke a client once it is revoked.
    pub is_revoked: Option<bool>,
}

impl UpdateNwcClientRequest {
    /// Whether this update changes the client's grant: its methods,
    /// notification types, expiration, or budget. Relabeling and revoking
    /// don't change the grant.
    pub fn changes_grant(&self) -> bool {
        self.methods.is_some()
            || self.notification_types.is_some()
            || self.expires_at.is_some()
            || !self.budget.is_noop()
    }
}

/// Response for creating an NWC client.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
pub struct CreateNwcClientResponse {
    /// Information about the created client.
    pub client_info: NwcClientInfo,
    /// Signed NIP-47 `13194` info event, which callers may publish to the
    /// client's relays.
    pub info_event: NostrSignedEvent,
    /// Relay URL where the wallet serves this client, e.g. for a
    /// `nostr+walletconnect://` URI.
    #[cfg_attr(
        any(test, feature = "test-utils"),
        proptest(strategy = "arbitrary::any_string()")
    )]
    pub relay_url: String,
    /// The user's Lightning Address, if shared with this client.
    #[cfg_attr(
        any(test, feature = "test-utils"),
        proptest(strategy = "arbitrary::any_option_string()")
    )]
    pub lud16: Option<String>,
}

/// Response for updating an existing NWC client.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
pub struct UpdateNwcClientResponse {
    /// Information about the updated NWC client.
    pub client_info: NwcClientInfo,
}

// ---- Requests and responses Node <-> Backend ---- //

/// Query parameters to search for NWC clients.
///
/// These params add optional filtering beyond the `user_pk`.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
pub struct GetNwcClients {
    /// Optionally filter by the client's Nostr PK.
    pub client_nostr_pk: Option<NostrPk>,
}

/// An upgradeable version of [`Vec<DbNwcClient>`].
#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
pub struct VecDbNwcClient {
    pub nwc_clients: Vec<DbNwcClient>,
}

/// Query for a page of the user's Lightning payments with a payment hash,
/// newest first, i.e. in descending `(created_at, id)` order. Only for NWC's
/// `list_transactions`, whose transactions all have a payment hash.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
pub struct NwcListPayments {
    /// Only payments created at or after this time.
    pub created_from: Option<TimestampMs>,
    /// Only payments created at or before this time.
    pub created_until: Option<TimestampMs>,
    /// Only payments in this direction.
    pub direction: Option<PaymentDirection>,
    /// Only payments with this status.
    pub status: Option<PaymentStatus>,
    /// The number of matching payments to skip.
    pub offset: u32,
    /// The max number of payments to return.
    pub limit: u16,
}

/// A page of [`NwcListPayments`] results.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct NwcListPaymentsResponse {
    pub payments: Vec<DbPaymentV2>,
    /// The number of payments matching the query, across all pages.
    pub total_count: u32,
}

// ---- Nostr events ---- //

/// A signed Nostr event in a JSON API message.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
pub struct NostrSignedEvent {
    /// The event, serialized as JSON.
    #[serde(with = "base64_or_bytes")]
    #[cfg_attr(
        any(test, feature = "test-utils"),
        proptest(strategy = "arbitrary::any_bytes()")
    )]
    pub event: Bytes,
}

/// NIP-47 protocol structures.
pub mod nip47 {
    use std::{convert::Infallible, fmt, str::FromStr};

    use bitcoin::BlockHash;
    use lexe_common::api::user::NodePk;
    #[cfg(any(test, feature = "test-utils"))]
    use lexe_common::test_utils::arbitrary;
    #[cfg(any(test, feature = "test-utils"))]
    use proptest::strategy::Strategy;
    #[cfg(any(test, feature = "test-utils"))]
    use proptest_derive::Arbitrary;
    use serde::{Deserialize, Serialize};
    use serde_json::value::RawValue;
    use serde_with::{DeserializeFromStr, SerializeDisplay};

    #[cfg(doc)]
    use crate::types::Empty;
    use crate::types::{
        invoice::{DescriptionHash, Invoice},
        payments::{OpaqueMetadata, PaymentHash, PaymentPreimage},
    };

    /// NWC request method, e.g. `"get_info"`. Ordered by spec: the NIP-47
    /// core, then NWC extensions by number.
    //
    // NIP-47 removed `multi_pay_invoice` and `multi_pay_keysend`, so they
    // parse as `Unknown`.
    #[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
    #[derive(SerializeDisplay, DeserializeFromStr)]
    #[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
    pub enum NwcMethod {
        GetInfo,
        GetBalance,
        MakeInvoice,
        LookupInvoice,
        PayInvoice,
        MakeHoldInvoice,
        CancelHoldInvoice,
        SettleHoldInvoice,
        PayKeysend,
        ListTransactions,
        LookupPayment,
        MakeOffer,
        GetBudget,
        Pay,
        Receive,
        /// Unknown variant, so we can properly handle requests for unsupported
        /// or unrecognized NWC methods.
        Unknown(
            #[cfg_attr(
                any(test, feature = "test-utils"),
                proptest(
                    strategy = "arbitrary::any_string().prop_map(Box::from)"
                )
            )]
            Box<str>,
        ),
    }

    impl NwcMethod {
        /// All non-unknown variants.
        pub const KNOWN_VARIANTS: &'static [Self] = const {
            // Trigger a compilation failure if a new variant is added.
            // If you added a new variant, add it to the array below.
            match Self::GetInfo {
                Self::GetInfo
                | Self::GetBalance
                | Self::MakeInvoice
                | Self::LookupInvoice
                | Self::PayInvoice
                | Self::MakeHoldInvoice
                | Self::CancelHoldInvoice
                | Self::SettleHoldInvoice
                | Self::PayKeysend
                | Self::ListTransactions
                | Self::LookupPayment
                | Self::MakeOffer
                | Self::GetBudget
                | Self::Pay
                | Self::Receive
                | Self::Unknown(_) => (),
            }

            &[
                Self::GetInfo,
                Self::GetBalance,
                Self::MakeInvoice,
                Self::LookupInvoice,
                Self::PayInvoice,
                Self::MakeHoldInvoice,
                Self::CancelHoldInvoice,
                Self::SettleHoldInvoice,
                Self::PayKeysend,
                Self::ListTransactions,
                Self::LookupPayment,
                Self::MakeOffer,
                Self::GetBudget,
                Self::Pay,
                Self::Receive,
            ]
        };

        pub fn as_str(&self) -> &str {
            match self {
                Self::GetInfo => "get_info",
                Self::GetBalance => "get_balance",
                Self::MakeInvoice => "make_invoice",
                Self::LookupInvoice => "lookup_invoice",
                Self::PayInvoice => "pay_invoice",
                Self::MakeHoldInvoice => "make_hold_invoice",
                Self::CancelHoldInvoice => "cancel_hold_invoice",
                Self::SettleHoldInvoice => "settle_hold_invoice",
                Self::PayKeysend => "pay_keysend",
                Self::ListTransactions => "list_transactions",
                Self::LookupPayment => "lookup_payment",
                Self::MakeOffer => "make_offer",
                Self::GetBudget => "get_budget",
                Self::Pay => "pay",
                Self::Receive => "receive",
                Self::Unknown(method) => method,
            }
        }

        /// The NWC extension spec defining this method, if any.
        pub fn extension(&self) -> Option<NwcExtension> {
            match self {
                Self::GetInfo
                | Self::GetBalance
                | Self::MakeInvoice
                | Self::LookupInvoice
                | Self::PayInvoice
                | Self::Unknown(_) => None,
                Self::MakeHoldInvoice
                | Self::CancelHoldInvoice
                | Self::SettleHoldInvoice => Some(NwcExtension::HoldInvoices),
                Self::PayKeysend => Some(NwcExtension::Keysend),
                Self::ListTransactions =>
                    Some(NwcExtension::TransactionHistory),
                Self::LookupPayment => Some(NwcExtension::PaymentLookup),
                Self::MakeOffer => Some(NwcExtension::Bolt12Offers),
                Self::GetBudget => Some(NwcExtension::ConnectionBudgets),
                Self::Pay | Self::Receive => Some(NwcExtension::Bip321Payments),
            }
        }
    }

    impl FromStr for NwcMethod {
        type Err = Infallible;
        fn from_str(s: &str) -> Result<Self, Self::Err> {
            let method = match s {
                "get_info" => Self::GetInfo,
                "get_balance" => Self::GetBalance,
                "make_invoice" => Self::MakeInvoice,
                "lookup_invoice" => Self::LookupInvoice,
                "pay_invoice" => Self::PayInvoice,
                "make_hold_invoice" => Self::MakeHoldInvoice,
                "cancel_hold_invoice" => Self::CancelHoldInvoice,
                "settle_hold_invoice" => Self::SettleHoldInvoice,
                "pay_keysend" => Self::PayKeysend,
                "list_transactions" => Self::ListTransactions,
                "lookup_payment" => Self::LookupPayment,
                "make_offer" => Self::MakeOffer,
                "get_budget" => Self::GetBudget,
                "pay" => Self::Pay,
                "receive" => Self::Receive,
                _ => Self::Unknown(Box::from(s)),
            };
            Ok(method)
        }
    }

    impl fmt::Display for NwcMethod {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str(self.as_str())
        }
    }

    /// A known [NWC extension spec], advertised by its number, e.g. `"05"`
    /// for NWC-05. Ordered by number.
    ///
    /// [NWC extension spec]: https://github.com/nostr-wallet-connect/nwc
    #[derive(Copy, Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
    pub enum NwcExtension {
        /// NWC-02: notifications.
        Notifications,
        /// NWC-03: hold invoices. Unsupported.
        HoldInvoices,
        /// NWC-04: keysend payments. Unsupported.
        Keysend,
        /// NWC-05: transaction history, i.e. `list_transactions`.
        TransactionHistory,
        /// NWC-06: payment `metadata` conventions.
        Metadata,
        /// NWC-07: deep links. Unsupported.
        DeepLinks,
        /// NWC-08: client-initiated connection creation.
        ClientInitiatedConnections,
        /// NWC-09: payment lookup, i.e. `lookup_payment`. Unsupported.
        PaymentLookup,
        /// NWC-12: BOLT 12 offers. Unsupported.
        Bolt12Offers,
        /// NWC-13: connection budgets, i.e. `get_budget`.
        ConnectionBudgets,
        /// NWC-321: BIP-321 Lightning payments. Unsupported.
        Bip321Payments,
    }

    impl NwcExtension {
        pub fn as_str(&self) -> &'static str {
            match self {
                Self::Notifications => "02",
                Self::HoldInvoices => "03",
                Self::Keysend => "04",
                Self::TransactionHistory => "05",
                Self::Metadata => "06",
                Self::DeepLinks => "07",
                Self::ClientInitiatedConnections => "08",
                Self::PaymentLookup => "09",
                Self::Bolt12Offers => "12",
                Self::ConnectionBudgets => "13",
                Self::Bip321Payments => "321",
            }
        }
    }

    impl fmt::Display for NwcExtension {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str(self.as_str())
        }
    }

    /// NWC notification type, e.g. `"payment_received"` ([NWC-02]). Ordered by
    /// spec number.
    ///
    /// [NWC-02]: https://github.com/nostr-wallet-connect/nwc/blob/main/02.md
    #[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
    #[derive(SerializeDisplay, DeserializeFromStr)]
    #[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
    pub enum NwcNotificationType {
        PaymentReceived,
        PaymentSent,
        HoldInvoiceAccepted,
        /// Unknown variant, so we can properly handle requests for unsupported
        /// or unrecognized NWC notification types.
        Unknown(
            #[cfg_attr(
                any(test, feature = "test-utils"),
                proptest(
                    strategy = "arbitrary::any_string().prop_map(Box::from)"
                )
            )]
            Box<str>,
        ),
    }

    impl NwcNotificationType {
        /// All non-unknown variants.
        pub const KNOWN_VARIANTS: &'static [Self] = const {
            // Trigger a compilation failure if a new variant is added.
            // If you added a new variant, add it to the array below.
            match Self::PaymentReceived {
                Self::PaymentReceived
                | Self::PaymentSent
                | Self::HoldInvoiceAccepted
                | Self::Unknown(_) => (),
            }

            &[
                Self::PaymentReceived,
                Self::PaymentSent,
                Self::HoldInvoiceAccepted,
            ]
        };

        pub fn as_str(&self) -> &str {
            match self {
                Self::PaymentReceived => "payment_received",
                Self::PaymentSent => "payment_sent",
                Self::HoldInvoiceAccepted => "hold_invoice_accepted",
                Self::Unknown(notification_type) => notification_type,
            }
        }

        /// The NWC extension spec defining this notification type, if any.
        pub fn extension(&self) -> Option<NwcExtension> {
            match self {
                Self::PaymentReceived | Self::PaymentSent =>
                    Some(NwcExtension::Notifications),
                Self::HoldInvoiceAccepted => Some(NwcExtension::HoldInvoices),
                Self::Unknown(_) => None,
            }
        }
    }

    impl FromStr for NwcNotificationType {
        type Err = Infallible;
        fn from_str(s: &str) -> Result<Self, Self::Err> {
            let notification_type = match s {
                "payment_received" => Self::PaymentReceived,
                "payment_sent" => Self::PaymentSent,
                "hold_invoice_accepted" => Self::HoldInvoiceAccepted,
                _ => Self::Unknown(Box::from(s)),
            };
            Ok(notification_type)
        }
    }

    impl fmt::Display for NwcNotificationType {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str(self.as_str())
        }
    }

    /// Decrypted NWC request payload. `params` are unparsed.
    #[derive(Deserialize)]
    pub struct NwcRequestPayload<'a> {
        pub method: NwcMethod,

        /// Some clients omit `params` for e.g. `get_info`.
        #[serde(borrow)]
        params: Option<&'a RawValue>,
    }

    impl<'a> NwcRequestPayload<'a> {
        /// Parse the params as `P`.
        ///
        /// Use [`Empty`] instead of `()` for methods that don't take
        /// parameters.
        pub fn params<P: Deserialize<'a>>(
            &self,
        ) -> Result<P, serde_json::Error> {
            let json = self.params.map(RawValue::get).unwrap_or("{}");
            serde_json::from_str(json)
        }
    }

    /// Response for the `get_info` method.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
    pub struct GetInfoResponse {
        /// LN node alias, e.g. the user's HBA, "satoshi@lexe.app".
        #[cfg_attr(
            any(test, feature = "test-utils"),
            proptest(strategy = "arbitrary::any_string()")
        )]
        pub alias: String,
        /// RGB hex string (e.g., "000000").
        #[cfg_attr(
            any(test, feature = "test-utils"),
            proptest(strategy = "arbitrary::any_string()")
        )]
        pub color: String,
        /// LN node public key.
        pub pubkey: NodePk,
        /// Network name: "mainnet", "testnet", "signet", or "regtest".
        #[cfg_attr(
            any(test, feature = "test-utils"),
            proptest(strategy = "arbitrary::any_string()")
        )]
        pub network: String,
        /// Current block height.
        pub block_height: u32,
        /// Current block hash.
        #[cfg_attr(
            any(test, feature = "test-utils"),
            proptest(strategy = "arbitrary::any_blockhash()")
        )]
        pub block_hash: BlockHash,
        /// List of supported NWC methods for this connection.
        pub methods: Vec<NwcMethod>,
        /// List of supported NWC extension specs for this connection, e.g.
        /// `"05"`.
        #[serde(default)]
        #[cfg_attr(
            any(test, feature = "test-utils"),
            proptest(strategy = "arbitrary::any_vec_simple_string()")
        )]
        pub extensions: Vec<String>,
        /// The NWC-02 notification types granted to this connection, if any.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub notifications: Vec<NwcNotificationType>,
        /// The user's Lightning Address (e.g., "satoshi@lexe.app"), if shared.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(
            any(test, feature = "test-utils"),
            proptest(strategy = "arbitrary::any_option_string()")
        )]
        pub lud16: Option<String>,
    }

    /// Response for the `get_balance` method.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
    pub struct GetBalanceResponse {
        /// Balance in millisats.
        #[serde(rename = "balance")]
        pub balance_msat: u64,
    }

    /// Response for the `get_budget` method ([NWC-13]).
    ///
    /// [NWC-13]: https://github.com/nostr-wallet-connect/nwc/blob/main/13.md
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
    pub struct GetBudgetResponse {
        /// The connection's budget. [`None`], serialized as `{}`, means no
        /// spending limit.
        #[serde(flatten)]
        pub budget: Option<NwcBudget>,
    }

    /// A connection's budget for its current period.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
    pub struct NwcBudget {
        /// The amount spent this period, including fees, in millisats.
        #[serde(rename = "used_budget")]
        pub used_budget_msat: u64,
        /// The spending limit for this period, including fees, in millisats.
        #[serde(rename = "total_budget")]
        pub total_budget_msat: u64,
        /// When the budget next renews, in seconds since the Unix epoch.
        /// [`None`] iff `renewal_period` is `never`.
        #[serde(rename = "renews_at", skip_serializing_if = "Option::is_none")]
        pub renews_at_secs: Option<u64>,
        pub renewal_period: NwcBudgetRenewalPeriod,
    }

    /// How often a connection's budget renews.
    #[derive(Copy, Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    #[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
    pub enum NwcBudgetRenewalPeriod {
        Daily,
        Weekly,
        Monthly,
        Yearly,
        Never,
    }

    /// Request for the `pay_invoice` method.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
    pub struct PayInvoiceRequest {
        pub invoice: Invoice,
        /// Amount in millisats, required for amountless invoices.
        #[serde(rename = "amount", skip_serializing_if = "Option::is_none")]
        pub amount_msat: Option<u64>,
        /// [`NwcTransaction::metadata`] to store with the payment.
        #[serde(
            default,
            deserialize_with = "OpaqueMetadata::deserialize_lossy",
            skip_serializing_if = "Option::is_none"
        )]
        pub metadata: Option<OpaqueMetadata>,
    }

    /// Response for the `pay_invoice` method.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
    pub struct PayInvoiceResponse {
        pub preimage: PaymentPreimage,
        /// Fees paid in millisats.
        #[serde(rename = "fees_paid")]
        pub fees_paid_msat: u64,
    }

    /// Request for the `make_invoice` method.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
    pub struct MakeInvoiceRequest {
        /// Amount in millisats.
        #[serde(rename = "amount")]
        pub amount_msat: u64,
        /// Invoice description.
        #[serde(skip_serializing_if = "Option::is_none")]
        #[cfg_attr(
            any(test, feature = "test-utils"),
            proptest(strategy = "arbitrary::any_option_string()")
        )]
        pub description: Option<String>,
        /// Invoice description hash.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub description_hash: Option<DescriptionHash>,
        /// Invoice expiry in seconds.
        #[serde(rename = "expiry", skip_serializing_if = "Option::is_none")]
        pub expiry_secs: Option<u32>,
        /// [`NwcTransaction::metadata`] to store with the invoice.
        #[serde(
            default,
            deserialize_with = "OpaqueMetadata::deserialize_lossy",
            skip_serializing_if = "Option::is_none"
        )]
        pub metadata: Option<OpaqueMetadata>,
    }

    /// Request for the `lookup_invoice` method. Clients send one of the fields.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
    pub struct LookupInvoiceRequest {
        #[serde(skip_serializing_if = "Option::is_none")]
        pub payment_hash: Option<PaymentHash>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub invoice: Option<Invoice>,
    }

    /// Request for the `list_transactions` method ([NWC-05]).
    ///
    /// [NWC-05]: https://github.com/nostr-wallet-connect/nwc/blob/main/05.md
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
    pub struct ListTransactionsRequest {
        /// Unix timestamp, inclusive.
        #[serde(rename = "from", skip_serializing_if = "Option::is_none")]
        pub from_secs: Option<u64>,
        /// Unix timestamp, inclusive.
        #[serde(rename = "until", skip_serializing_if = "Option::is_none")]
        pub until_secs: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub limit: Option<u32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub offset: Option<u32>,
        /// Whether to include unpaid transactions.
        #[serde(default)]
        pub unpaid: bool,
        /// `None` lists both incoming and outgoing transactions.
        #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
        pub transaction_type: Option<NwcTransactionType>,
    }

    /// Response for the `list_transactions` method: the page of transactions,
    /// newest first.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
    pub struct ListTransactionsResponse {
        pub transactions: Vec<NwcTransaction>,
        /// The number of transactions matching the request's filters, across
        /// all pages.
        pub total_count: u32,
    }

    /// A NIP-47 transaction: an invoice or a payment. The result of e.g.
    /// `make_invoice` and `lookup_invoice`.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
    pub struct NwcTransaction {
        #[serde(rename = "type")]
        pub transaction_type: NwcTransactionType,
        pub state: NwcTransactionState,
        /// `None` for e.g. keysend payments.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub invoice: Option<Invoice>,
        #[serde(skip_serializing_if = "Option::is_none")]
        #[cfg_attr(
            any(test, feature = "test-utils"),
            proptest(strategy = "arbitrary::any_option_string()")
        )]
        pub description: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub description_hash: Option<DescriptionHash>,
        /// `None` if unpaid.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub preimage: Option<PaymentPreimage>,
        pub payment_hash: PaymentHash,
        #[serde(rename = "amount")]
        pub amount_msat: u64,
        #[serde(rename = "fees_paid")]
        pub fees_paid_msat: u64,
        /// Unix timestamp.
        #[serde(rename = "created_at")]
        pub created_at_secs: u64,
        /// Unix timestamp. `None` if the transaction doesn't expire.
        #[serde(
            rename = "expires_at",
            skip_serializing_if = "Option::is_none"
        )]
        pub expires_at_secs: Option<u64>,
        /// Unix timestamp. `None` if unpaid.
        #[serde(
            rename = "settled_at",
            skip_serializing_if = "Option::is_none"
        )]
        pub settled_at_secs: Option<u64>,
        /// The `metadata` the client attached ([NWC-06]).
        ///
        /// [NWC-06]: https://github.com/nostr-wallet-connect/nwc/blob/main/06.md
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub metadata: Option<OpaqueMetadata>,
    }

    /// Whether a NIP-47 transaction is an invoice or a payment.
    #[derive(Copy, Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
    #[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
    #[cfg_attr(test, derive(strum::VariantArray))]
    #[serde(rename_all = "snake_case")]
    pub enum NwcTransactionType {
        Incoming,
        Outgoing,
    }

    /// The state of a NIP-47 transaction.
    #[derive(Copy, Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
    #[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
    #[cfg_attr(test, derive(strum::VariantArray))]
    #[serde(rename_all = "snake_case")]
    pub enum NwcTransactionState {
        Pending,
        Settled,
        /// An unpaid invoice which can no longer be paid.
        Expired,
        /// A payment which failed.
        Failed,
    }

    /// NWC error codes.
    #[derive(Copy, Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
    #[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
    #[cfg_attr(test, derive(strum::VariantArray))]
    #[serde(rename_all = "SCREAMING_SNAKE_CASE")]
    pub enum NwcErrorCode {
        RateLimited,
        NotImplemented,
        InsufficientBalance,
        QuotaExceeded,
        Restricted,
        Unauthorized,
        Internal,
        UnsupportedEncryption,
        Other,
        // Method-specific
        PaymentFailed,
        NotFound,
    }

    /// NWC error response.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
    pub struct NwcError {
        pub code: NwcErrorCode,
        #[cfg_attr(
            any(test, feature = "test-utils"),
            proptest(strategy = "arbitrary::any_string()")
        )]
        pub message: String,
    }

    impl NwcError {
        pub fn not_implemented(message: impl fmt::Display) -> Self {
            Self {
                code: NwcErrorCode::NotImplemented,
                message: format!("{message:#}"),
            }
        }

        pub fn restricted(message: impl fmt::Display) -> Self {
            Self {
                code: NwcErrorCode::Restricted,
                message: format!("{message:#}"),
            }
        }

        pub fn not_found(message: impl fmt::Display) -> Self {
            Self {
                code: NwcErrorCode::NotFound,
                message: format!("{message:#}"),
            }
        }

        pub fn insufficient_balance(message: impl fmt::Display) -> Self {
            Self {
                code: NwcErrorCode::InsufficientBalance,
                message: format!("{message:#}"),
            }
        }

        pub fn other(message: impl fmt::Display) -> Self {
            Self {
                code: NwcErrorCode::Other,
                message: format!("{message:#}"),
            }
        }

        pub fn internal(message: impl fmt::Display) -> Self {
            Self {
                code: NwcErrorCode::Internal,
                message: format!("{message:#}"),
            }
        }

        pub fn payment_failed(message: impl fmt::Display) -> Self {
            Self {
                code: NwcErrorCode::PaymentFailed,
                message: format!("{message:#}"),
            }
        }

        pub fn quota_exceeded(message: impl fmt::Display) -> Self {
            Self {
                code: NwcErrorCode::QuotaExceeded,
                message: format!("{message:#}"),
            }
        }

        pub fn unauthorized(message: impl fmt::Display) -> Self {
            Self {
                code: NwcErrorCode::Unauthorized,
                message: format!("{message:#}"),
            }
        }
    }

    /// NWC response payload (to be encrypted). NIP-47 requires the absent
    /// `result` or `error` to be null, so they're never omitted.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
    pub struct NwcResponsePayload<T> {
        pub result_type: NwcMethod,
        pub result: Option<T>,
        pub error: Option<NwcError>,
    }

    /// NWC-02 notification payload (to be encrypted).
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[cfg_attr(any(test, feature = "test-utils"), derive(Arbitrary))]
    pub struct NwcNotificationPayload {
        pub notification_type: NwcNotificationType,
        pub notification: NwcTransaction,
    }
}

#[cfg(test)]
mod test {
    use lexe_common::{
        ByteArray,
        api::user::NodePk,
        ln::network::Network,
        test_utils::{arbitrary, roundtrip},
    };
    use lexe_crypto::rng::FastRng;
    use proptest::arbitrary::any;

    use super::*;
    use crate::types::{
        Empty,
        invoice::{DescriptionHash, Invoice},
        payments::{PaymentHash, PaymentPreimage},
    };

    #[test]
    fn nwc_auth_state_roundtrip() {
        roundtrip::fromstr_display_roundtrip_proptest::<NwcAuthState>();
        roundtrip::fromstr_json_string_equiv::<NwcAuthState>();
    }

    #[test]
    fn nwc_auth_state_parse() {
        let ok = |s: &str| NwcAuthState::from_str(s).unwrap();
        let err = |s: &str| NwcAuthState::from_str(s).unwrap_err();
        let min = "0123456789abcdef".repeat(2);
        let max = "0123456789abcdef".repeat(8);
        assert_eq!(ok(&min).as_str(), min);
        assert_eq!(ok(&max).as_str(), max);
        err(&min[1..]);
        err(&min[2..]);
        err(&format!("{max}00"));
        err(&min.to_uppercase());
        err(&format!("0x{}", &min[2..]));
        err("");
    }

    #[test]
    fn db_nwc_client_fields_roundtrip() {
        roundtrip::json_value_roundtrip_proptest::<DbNwcClientFields>();
    }

    #[test]
    fn list_nwc_clients_roundtrip() {
        roundtrip::query_string_roundtrip_proptest::<ListNwcClients>();
    }

    #[test]
    fn create_nwc_client_request_roundtrip() {
        roundtrip::json_value_roundtrip_proptest::<CreateNwcClientRequest>();
    }

    #[test]
    fn update_nwc_client_request_roundtrip() {
        roundtrip::json_value_roundtrip_proptest::<UpdateNwcClientRequest>();
    }

    #[test]
    fn create_nwc_client_response_roundtrip() {
        roundtrip::json_value_roundtrip_proptest::<CreateNwcClientResponse>();
    }

    #[test]
    fn update_nwc_client_response_roundtrip() {
        roundtrip::json_value_roundtrip_proptest::<UpdateNwcClientResponse>();
    }

    #[test]
    fn nwc_client_roundtrip() {
        roundtrip::json_value_roundtrip_proptest::<DbNwcClient>();
    }

    #[test]
    fn nostr_client_pk_roundtrip() {
        roundtrip::json_value_roundtrip_proptest::<NostrPkStruct>();
    }

    #[test]
    fn nwc_list_payments_roundtrip() {
        roundtrip::query_string_roundtrip_proptest::<NwcListPayments>();
    }

    #[test]
    fn vec_nostr_client_pk_roundtrip() {
        roundtrip::json_value_roundtrip_proptest::<VecDbNwcClient>();
    }

    #[test]
    fn nostr_signed_event_roundtrip() {
        roundtrip::json_value_roundtrip_proptest::<NostrSignedEvent>();
    }

    #[test]
    fn nip47_roundtrips() {
        use nip47::*;
        roundtrip::json_value_roundtrip_proptest::<GetInfoResponse>();
        roundtrip::json_value_roundtrip_proptest::<GetBalanceResponse>();
        roundtrip::json_value_roundtrip_proptest::<GetBudgetResponse>();
        roundtrip::json_value_roundtrip_proptest::<PayInvoiceRequest>();
        roundtrip::json_value_roundtrip_proptest::<PayInvoiceResponse>();
        roundtrip::json_value_roundtrip_proptest::<MakeInvoiceRequest>();
        roundtrip::json_value_roundtrip_proptest::<LookupInvoiceRequest>();
        roundtrip::json_value_roundtrip_proptest::<ListTransactionsRequest>();
        roundtrip::json_value_roundtrip_proptest::<ListTransactionsResponse>();
        roundtrip::json_value_roundtrip_proptest::<NwcTransaction>();
        roundtrip::json_value_roundtrip_proptest::<
            NwcResponsePayload<NwcTransaction>,
        >();
    }

    /// Pin our NIP-47 field names and encodings to the spec's.
    #[test]
    fn nip47_wire_format() {
        use nip47::*;
        use serde_json::json;

        use crate::types::payments::OpaqueMetadata;

        let metadata =
            |json: &str| serde_json::from_str::<OpaqueMetadata>(json).unwrap();

        // The spec's `make_invoice` example. Empty `metadata` is `None`.
        let params = json!({
            "amount": 123,
            "description": "string",
            "description_hash": "42".repeat(32),
            "expiry": 213,
            "metadata": {},
        });
        let params = serde_json::from_value::<MakeInvoiceRequest>(params);
        let expected = MakeInvoiceRequest {
            amount_msat: 123,
            description: Some("string".to_owned()),
            description_hash: Some(DescriptionHash::from_array([0x42; 32])),
            expiry_secs: Some(213),
            metadata: None,
        };
        assert_eq!(params.unwrap(), expected);

        // LNbits sends a null `description_hash` when it has none.
        let params = json!({
            "amount": 123,
            "description": "memo",
            "description_hash": null,
        });
        let params = serde_json::from_value::<MakeInvoiceRequest>(params);
        let expected = MakeInvoiceRequest {
            amount_msat: 123,
            description: Some("memo".to_owned()),
            description_hash: None,
            expiry_secs: None,
            metadata: None,
        };
        assert_eq!(params.unwrap(), expected);

        let mut rng = FastRng::from_u64(20261013);
        let invoice = arbitrary::gen_value(&mut rng, any::<Invoice>());

        // The spec's `pay_invoice` example, with NWC-06 `metadata`.
        let params = json!({
            "invoice": invoice.to_string(),
            "amount": 123,
            "metadata": { "comment": "thanks!" },
        });
        let params = serde_json::from_value::<PayInvoiceRequest>(params);
        let expected = PayInvoiceRequest {
            invoice: invoice.clone(),
            amount_msat: Some(123),
            metadata: Some(metadata(r#"{"comment":"thanks!"}"#)),
        };
        assert_eq!(params.unwrap(), expected);
        let result = PayInvoiceResponse {
            preimage: PaymentPreimage::from_array([0x13; 32]),
            fees_paid_msat: 123,
        };
        let expected = json!({ "preimage": "13".repeat(32), "fees_paid": 123 });
        assert_eq!(serde_json::to_value(&result).unwrap(), expected);

        // `error` is null on success, and `result` is null on error.
        let resp = NwcResponsePayload {
            result_type: NwcMethod::PayInvoice,
            result: Some(result),
            error: None,
        };
        let expected = json!({
            "result_type": "pay_invoice",
            "result": { "preimage": "13".repeat(32), "fees_paid": 123 },
            "error": null,
        });
        assert_eq!(serde_json::to_value(resp).unwrap(), expected);
        let resp = NwcResponsePayload::<PayInvoiceResponse> {
            result_type: NwcMethod::PayInvoice,
            result: None,
            error: Some(NwcError::payment_failed("No route")),
        };
        let expected = json!({
            "result_type": "pay_invoice",
            "result": null,
            "error": { "code": "PAYMENT_FAILED", "message": "No route" },
        });
        assert_eq!(serde_json::to_value(resp).unwrap(), expected);

        // The spec's `lookup_invoice` params: either field.
        let params = json!({ "payment_hash": "69".repeat(32) });
        let params = serde_json::from_value::<LookupInvoiceRequest>(params);
        let expected = LookupInvoiceRequest {
            payment_hash: Some(PaymentHash::from_array([0x69; 32])),
            invoice: None,
        };
        assert_eq!(params.unwrap(), expected);
        let params = json!({ "invoice": invoice.to_string() });
        let params = serde_json::from_value::<LookupInvoiceRequest>(params);
        let expected = LookupInvoiceRequest {
            payment_hash: None,
            invoice: Some(invoice.clone()),
        };
        assert_eq!(params.unwrap(), expected);

        // The spec's `list_transactions` example, and its defaults.
        let params = json!({
            "from": 1693876973,
            "until": 1703225078,
            "limit": 10,
            "offset": 0,
            "unpaid": true,
            "type": "incoming",
        });
        let params = serde_json::from_value::<ListTransactionsRequest>(params);
        let expected = ListTransactionsRequest {
            from_secs: Some(1693876973),
            until_secs: Some(1703225078),
            limit: Some(10),
            offset: Some(0),
            unpaid: true,
            transaction_type: Some(NwcTransactionType::Incoming),
        };
        assert_eq!(params.unwrap(), expected);
        let params =
            serde_json::from_value::<ListTransactionsRequest>(json!({}));
        let expected = ListTransactionsRequest {
            from_secs: None,
            until_secs: None,
            limit: None,
            offset: None,
            unpaid: false,
            transaction_type: None,
        };
        assert_eq!(params.unwrap(), expected);

        let result = NwcTransaction {
            transaction_type: NwcTransactionType::Incoming,
            state: NwcTransactionState::Settled,
            invoice: Some(invoice.clone()),
            description: Some("string".to_owned()),
            description_hash: Some(DescriptionHash::from_array([0x42; 32])),
            preimage: Some(PaymentPreimage::from_array([0x13; 32])),
            payment_hash: PaymentHash::from_array([0x69; 32]),
            amount_msat: 123,
            fees_paid_msat: 0,
            created_at_secs: 1_700_000_000,
            expires_at_secs: Some(1_700_003_600),
            settled_at_secs: Some(1_700_000_060),
            metadata: Some(metadata(r#"{"comment":"thanks!"}"#)),
        };
        let expected = json!({
            "type": "incoming",
            "state": "settled",
            "invoice": invoice.to_string(),
            "description": "string",
            "description_hash": "42".repeat(32),
            "preimage": "13".repeat(32),
            "payment_hash": "69".repeat(32),
            "amount": 123,
            "fees_paid": 0,
            "created_at": 1_700_000_000,
            "expires_at": 1_700_003_600,
            "settled_at": 1_700_000_060,
            "metadata": { "comment": "thanks!" },
        });
        assert_eq!(serde_json::to_value(&result).unwrap(), expected);
        let result = ListTransactionsResponse {
            transactions: vec![result],
            total_count: 42,
        };
        let expected = json!({ "transactions": [expected], "total_count": 42 });
        assert_eq!(serde_json::to_value(result).unwrap(), expected);

        // The spec's `get_budget` example. A budget that never renews omits
        // `renews_at`, and no budget is `{}`, unlike a zero budget.
        let result = GetBudgetResponse {
            budget: Some(NwcBudget {
                used_budget_msat: 10000,
                total_budget_msat: 100000,
                renews_at_secs: Some(1693876973),
                renewal_period: NwcBudgetRenewalPeriod::Monthly,
            }),
        };
        let expected = json!({
            "used_budget": 10000,
            "total_budget": 100000,
            "renews_at": 1693876973,
            "renewal_period": "monthly",
        });
        assert_eq!(serde_json::to_value(result).unwrap(), expected);
        let result = GetBudgetResponse {
            budget: Some(NwcBudget {
                used_budget_msat: 0,
                total_budget_msat: 0,
                renews_at_secs: None,
                renewal_period: NwcBudgetRenewalPeriod::Never,
            }),
        };
        let expected = json!({
            "used_budget": 0,
            "total_budget": 0,
            "renewal_period": "never",
        });
        assert_eq!(serde_json::to_value(result).unwrap(), expected);
        let result = GetBudgetResponse { budget: None };
        assert_eq!(serde_json::to_value(result).unwrap(), json!({}));

        // Block hashes are in display order.
        let info = GetInfoResponse {
            alias: "lexe".to_owned(),
            color: "000000".to_owned(),
            pubkey: arbitrary::gen_value(&mut rng, any::<NodePk>()),
            network: "mainnet".to_owned(),
            block_height: 0,
            block_hash: Network::Mainnet.genesis_block_hash(),
            methods: vec![NwcMethod::GetInfo],
            extensions: Vec::new(),
            notifications: Vec::new(),
            lud16: Some("lexe@lexe.app".to_owned()),
        };
        let block_hash =
            serde_json::to_value(info).unwrap()["block_hash"].take();
        let genesis =
            "000000000019d6689c085ae165831e934ff763ae46a2a6c172b3f1b60a8ce26f";
        assert_eq!(block_hash, json!(genesis));
    }

    #[test]
    fn nwc_method_roundtrips() {
        use nip47::NwcMethod;
        let expected_ser = r#"["get_info","get_balance","make_invoice","lookup_invoice","pay_invoice","make_hold_invoice","cancel_hold_invoice","settle_hold_invoice","pay_keysend","list_transactions","lookup_payment","make_offer","get_budget","pay","receive"]"#;
        roundtrip::json_unit_enum_backwards_compat_with_unknown(
            NwcMethod::KNOWN_VARIANTS,
            expected_ser,
        );
        roundtrip::fromstr_display_roundtrip_proptest::<NwcMethod>();
        roundtrip::json_string_roundtrip_proptest::<NwcMethod>();
    }

    /// `NwcExtension`s sort by number, so advertised lists are sorted too.
    #[test]
    fn nwc_extension_order() {
        use nip47::NwcExtension::*;
        let extensions = [
            Notifications,
            HoldInvoices,
            Keysend,
            TransactionHistory,
            Metadata,
            DeepLinks,
            ClientInitiatedConnections,
            PaymentLookup,
            Bolt12Offers,
            ConnectionBudgets,
            Bip321Payments,
        ];
        assert!(extensions.is_sorted());
        let numbers = extensions.map(|e| e.as_str().parse::<u16>().unwrap());
        assert!(numbers.is_sorted());
    }

    #[test]
    fn nwc_notification_type_roundtrips() {
        use nip47::NwcNotificationType;
        let expected_ser =
            r#"["payment_received","payment_sent","hold_invoice_accepted"]"#;
        roundtrip::json_unit_enum_backwards_compat_with_unknown(
            NwcNotificationType::KNOWN_VARIANTS,
            expected_ser,
        );
        roundtrip::fromstr_display_roundtrip_proptest::<NwcNotificationType>();
        roundtrip::json_string_roundtrip_proptest::<NwcNotificationType>();
    }

    #[test]
    fn nwc_request_payload_params() {
        use nip47::{MakeInvoiceRequest, NwcMethod, NwcRequestPayload};
        let json = r#"{"method":"make_invoice","params":{"amount":123}}"#;
        let payload = serde_json::from_str::<NwcRequestPayload>(json).unwrap();
        assert_eq!(payload.method, NwcMethod::MakeInvoice);
        let params = payload.params::<MakeInvoiceRequest>().unwrap();
        assert_eq!(params.amount_msat, 123);
        payload.params::<Empty>().unwrap();
    }

    /// Requests we can't serve must still parse, so we can answer them.
    #[test]
    fn nwc_request_payload_lenient() {
        use nip47::{NwcMethod, NwcRequestPayload};
        for json in [
            r#"{"method":"get_balance"}"#,
            r#"{"method":"get_balance","params":null}"#,
        ] {
            let payload =
                serde_json::from_str::<NwcRequestPayload>(json).unwrap();
            assert_eq!(payload.method, NwcMethod::GetBalance);
            payload.params::<Empty>().unwrap();
        }

        let json = r#"{"method":"multi_pay_invoice","params":{}}"#;
        let payload = serde_json::from_str::<NwcRequestPayload>(json).unwrap();
        assert_eq!(
            payload.method,
            NwcMethod::Unknown("multi_pay_invoice".into())
        );
    }

    #[test]
    fn nwc_transaction_type_serde_backwards_compat() {
        let expected_ser = r#"["incoming","outgoing"]"#;
        roundtrip::json_unit_enum_backwards_compat::<nip47::NwcTransactionType>(
            expected_ser,
        );
    }

    #[test]
    fn nwc_transaction_state_serde_backwards_compat() {
        let expected_ser = r#"["pending","settled","expired","failed"]"#;
        roundtrip::json_unit_enum_backwards_compat::<nip47::NwcTransactionState>(
            expected_ser,
        );
    }

    #[test]
    fn nwc_error_code_serde_backwards_compat() {
        let expected_ser = r#"["RATE_LIMITED","NOT_IMPLEMENTED","INSUFFICIENT_BALANCE","QUOTA_EXCEEDED","RESTRICTED","UNAUTHORIZED","INTERNAL","UNSUPPORTED_ENCRYPTION","OTHER","PAYMENT_FAILED","NOT_FOUND"]"#;
        roundtrip::json_unit_enum_backwards_compat::<nip47::NwcErrorCode>(
            expected_ser,
        );
    }
}
