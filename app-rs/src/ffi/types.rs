use std::{borrow::Cow, num::NonZeroU8, path::PathBuf, str::FromStr};

use anyhow::{Context, anyhow, ensure};
use flutter_rust_bridge::RustOpaqueNom;
use lexe::{
    config::{WalletEnv, WalletEnvConfig, WalletEnvDbConfig},
    rust_decimal::Decimal,
    types::{
        auth::{RootSeed as SdkRootSeed, Scope as ScopeRs},
        bitcoin::LnurlWithdrawRequest as LnurlWithdrawRequestRs,
        command::{
            BitcoinOrFiat as BitcoinOrFiatRs, Budget as BudgetRs,
            BudgetInfo as BudgetInfoRs, BudgetReset as BudgetResetRs,
            BudgetResetInfo as BudgetResetInfoRs,
            BudgetResetInterval as BudgetResetIntervalRs,
            ClientInfo as ClientInfoRs,
        },
        payment::Payment as PaymentRs,
    },
};
use lexe_api::{
    models::command::{
        BackupInfo as BackupInfoRs, GDriveStatus as GDriveStatusRs,
    },
    revocable_clients::scopes::{
        ClientPermissions as ClientPermissionsRs, Permission as PermissionRs,
        Scope as ScopeInternalRs,
    },
    types::{
        invoice::{DescriptionHash, Invoice as InvoiceRs},
        lnurl::{
            LnurlPayRequest as LnurlPayRequestRs,
            LnurlPayRequestMetadata as LnurlPayRequestMetadataRs,
        },
        offer::Offer as OfferRs,
        payments::{
            BasicPaymentV2 as BasicPaymentV2Rs,
            ClientPaymentId as ClientPaymentIdRs,
            PaymentCreatedIndex as PaymentCreatedIndexRs,
            PaymentDirection as PaymentDirectionRs,
            PaymentKind as PaymentKindRs, PaymentRail as PaymentRailRs,
            PaymentStatus as PaymentStatusRs,
            PaymentUpdatedIndex as PaymentUpdatedIndexRs,
        },
        username::Username as UsernameRs,
    },
};
use lexe_common::{
    ByteArray,
    api::fiat_rates::SUPPORTED_FIAT_CURRENCIES,
    env::DeployEnv as DeployEnvRs,
    ln::{
        amount::Amount as AmountRs,
        channel::{
            LxChannelDetails as LxChannelDetailsRs,
            UserChannelId as UserChannelIdRs,
        },
        network::Network as NetworkRs,
        priority::ConfirmationPriority as ConfirmationPriorityRs,
    },
    time::TimestampMs,
};
use lexe_connect::{
    request::{
        BudgetCurrency, BudgetResetInterval as ConnectBudgetResetInterval,
        CredentialRequest as CredentialRequestRs, CredentialRequestParams,
    },
    wallet::{
        RequesterBranding as RequesterBrandingRs,
        RequesterDisplay as RequesterDisplayRs,
    },
};
use lexe_crypto::rng::SysRng;

/// See [`lexe_common::constants::HBA_CLAIM_MIN_BALANCE_SATS`]
pub const HBA_CLAIM_MIN_BALANCE_SATS: u32 =
    lexe_common::constants::HBA_CLAIM_MIN_BALANCE_SATS;

/// See [`lexe_common::env::DeployEnv`]
///
/// flutter_rust_bridge:dart_metadata=("freezed")
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum DeployEnv {
    Dev,
    Staging,
    Prod,
}

impl DeployEnv {
    /// flutter_rust_bridge:sync
    pub fn from_str(s: &str) -> anyhow::Result<Self> {
        DeployEnvRs::from_str(s).map(DeployEnv::from)
    }

    /// Returns the gateway URL for this deploy environment.
    ///
    /// A custom gateway URL (e.g. from env) can be provided for dev.
    ///
    /// flutter_rust_bridge:sync
    pub fn gateway_url(&self, dev_gateway_url: Option<String>) -> String {
        DeployEnvRs::from(*self)
            .gateway_url(dev_gateway_url.map(Cow::Owned))
            .into_owned()
    }
}

impl From<DeployEnvRs> for DeployEnv {
    fn from(env: DeployEnvRs) -> Self {
        match env {
            DeployEnvRs::Dev => Self::Dev,
            DeployEnvRs::Staging => Self::Staging,
            DeployEnvRs::Prod => Self::Prod,
        }
    }
}

impl From<DeployEnv> for DeployEnvRs {
    fn from(env: DeployEnv) -> Self {
        match env {
            DeployEnv::Dev => Self::Dev,
            DeployEnv::Staging => Self::Staging,
            DeployEnv::Prod => Self::Prod,
        }
    }
}

/// See [`lexe_common::ln::network::Network`]
#[derive(Copy, Clone, Debug)]
pub enum Network {
    Mainnet,
    Testnet3,
    Testnet4,
    Regtest,
}

impl Network {
    /// flutter_rust_bridge:sync
    pub fn from_str(s: &str) -> anyhow::Result<Network> {
        NetworkRs::from_str(s).and_then(Network::try_from)
    }
}

impl From<Network> for NetworkRs {
    fn from(network: Network) -> Self {
        match network {
            Network::Mainnet => NetworkRs::Mainnet,
            Network::Testnet3 => NetworkRs::Testnet3,
            Network::Testnet4 => NetworkRs::Testnet4,
            Network::Regtest => NetworkRs::Regtest,
        }
    }
}

impl TryFrom<NetworkRs> for Network {
    type Error = anyhow::Error;

    fn try_from(network: NetworkRs) -> anyhow::Result<Self> {
        match network {
            NetworkRs::Mainnet => Ok(Self::Mainnet),
            NetworkRs::Testnet3 => Ok(Self::Testnet3),
            NetworkRs::Testnet4 => Ok(Self::Testnet4),
            NetworkRs::Regtest => Ok(Self::Regtest),
            _ => Err(anyhow!("unsupported NETWORK: '{network}'")),
        }
    }
}

/// Dart-serializable configuration we get from the flutter side.
///
/// flutter_rust_bridge:dart_metadata=("freezed")
pub struct Config {
    pub deploy_env: DeployEnv,
    pub network: Network,
    pub gateway_url: String,
    pub use_sgx: bool,
    pub lexe_data_dir: String,
    pub use_mock_secret_store: bool,
    /// "app-ios/0.10.7+62"
    pub user_agent: String,
}

impl Config {
    /// Validates the config combination. Panics if the combination is invalid.
    pub fn validate(&self) {
        use DeployEnv::*;
        use Network::*;

        let (deploy_env, network) = (self.deploy_env, self.network);
        let (use_sgx, use_mock_secret_store) =
            (self.use_sgx, self.use_mock_secret_store);

        match (deploy_env, network, use_sgx, use_mock_secret_store) {
            (Prod, Mainnet, true, false) => (),
            (Staging, Testnet3, true, false) => (),
            (Staging, Testnet4, true, false) => (),
            (Dev, Testnet3, _, _)
            | (Dev, Testnet4, _, _)
            | (Dev, Regtest, _, _) => (),
            _ => {
                let wallet_env = self.wallet_env();
                panic!(
                    "Unsupported app config combination: \
                     {wallet_env:?}, use_mock_secret_store={use_mock_secret_store}"
                );
            }
        }
    }

    /// flutter_rust_bridge:ignore
    pub fn wallet_env(&self) -> WalletEnv {
        WalletEnv {
            deploy_env: DeployEnvRs::from(self.deploy_env),
            network: NetworkRs::from(self.network),
            use_sgx: self.use_sgx,
        }
    }

    /// flutter_rust_bridge:ignore
    pub fn env_config(&self) -> WalletEnvConfig {
        WalletEnvConfig::new(
            self.wallet_env(),
            Cow::Owned(self.gateway_url.clone()),
        )
        // Final user agent: e.g. "app-ios/0.10.7+62 lexe/0.1.25 node/0.10.6"
        .with_user_agent_prefix(&self.user_agent)
    }

    /// flutter_rust_bridge:ignore
    pub fn env_db_config(&self) -> WalletEnvDbConfig {
        let wallet_env = self.wallet_env();
        // The Lexe data directory.
        // See: dart fn `path_provider.getApplicationSupportDirectory()`
        // https://pub.dev/documentation/path_provider/latest/path_provider/getApplicationSupportDirectory.html
        let lexe_data_dir = PathBuf::from(&self.lexe_data_dir);
        WalletEnvDbConfig::new(wallet_env, lexe_data_dir)
    }
}

/// The user's root seed from which we derive all child secrets.
pub struct RootSeed {
    pub(crate) sdk: RustOpaqueNom<SdkRootSeed>,
}

impl RootSeed {
    /// Generate a new RootSeed from the secure system RNG.
    ///
    /// flutter_rust_bridge:sync
    pub fn generate() -> Self {
        Self {
            sdk: RustOpaqueNom::new(SdkRootSeed::generate()),
        }
    }

    /// Hex-encode the root seed secret. Should only be used for debugging.
    ///
    /// flutter_rust_bridge:sync
    pub fn expose_secret_hex(&self) -> String {
        self.sdk.to_hex()
    }

    /// Return the 24-word BIP-39 seed phrase for this root seed.
    ///
    /// flutter_rust_bridge:sync
    pub fn seed_phrase(&self) -> Vec<String> {
        let mnemonic = self.sdk.to_mnemonic();
        assert_eq!(mnemonic.word_count(), 24);
        mnemonic.words().map(|w| w.to_owned()).collect::<Vec<_>>()
    }

    /// flutter_rust_bridge:sync
    pub fn from_mnemonic(mnemonic: Vec<String>) -> anyhow::Result<Self> {
        let words = mnemonic.join(" ");
        let mnemonic = bip39::Mnemonic::parse_in_normalized(
            bip39::Language::English,
            words.as_str(),
        )
        .map_err(|e| anyhow::anyhow!("Failed to parse mnemonic: {e}"))?;

        let root_seed = SdkRootSeed::from_mnemonic(mnemonic)?;
        Ok(Self::from(root_seed))
    }
}

impl From<SdkRootSeed> for RootSeed {
    fn from(sdk: SdkRootSeed) -> Self {
        Self {
            sdk: RustOpaqueNom::new(sdk),
        }
    }
}

pub struct GDriveSignupCredentials {
    /// The user's backup password, used to encrypt their [`RootSeed`] backup
    /// on Google Drive.
    pub backup_password: String,
    /// The google auth code passed to the node enclave during provisioning.
    pub google_auth_code: String,
}

/// Some assorted user/node info. This is kinda hacked together currently just
/// to support account deletion requests.
///
/// flutter_rust_bridge:dart_metadata=("freezed")
pub struct AppUserInfo {
    pub user_pk: String,
    pub node_pk: String,
    pub node_pk_proof: String,
}

// See `crate::app::AppUserInfo::to_ffi` for the conversion. Can't figure out
// why frb keeps RustAutoOpaque'ing this type if I impl the conversion here.

pub enum PaymentDirection {
    Inbound,
    Outbound,
    Info,
}

impl From<PaymentDirectionRs> for PaymentDirection {
    fn from(value: PaymentDirectionRs) -> Self {
        match value {
            PaymentDirectionRs::Inbound => Self::Inbound,
            PaymentDirectionRs::Outbound => Self::Outbound,
            PaymentDirectionRs::Info => Self::Info,
        }
    }
}

pub enum PaymentStatus {
    Pending,
    Completed,
    Failed,
}

impl From<PaymentStatusRs> for PaymentStatus {
    fn from(value: PaymentStatusRs) -> Self {
        match value {
            PaymentStatusRs::Pending => Self::Pending,
            PaymentStatusRs::Completed => Self::Completed,
            PaymentStatusRs::Failed => Self::Failed,
        }
    }
}

#[derive(Clone)]
pub enum PaymentKind {
    Onchain,
    Invoice,
    Offer,
    Spontaneous,
    WaivedChannelFee,
    WaivedLiquidityFee,
    BuyCashApp,
    LightningAddress,
    HumanBitcoinAddress,
    PartnerFeePayout,
    AutoWithdrawOnchain,
    ExclusiveAddress,
    Unknown(String),
}

impl From<PaymentKindRs> for PaymentKind {
    fn from(value: PaymentKindRs) -> Self {
        match value {
            PaymentKindRs::Onchain => Self::Onchain,
            PaymentKindRs::Invoice => Self::Invoice,
            PaymentKindRs::Offer => Self::Offer,
            PaymentKindRs::Spontaneous => Self::Spontaneous,
            PaymentKindRs::WaivedChannelFee => Self::WaivedChannelFee,
            PaymentKindRs::WaivedLiquidityFee => Self::WaivedLiquidityFee,
            PaymentKindRs::BuyCashApp => Self::BuyCashApp,
            PaymentKindRs::LightningAddress => Self::LightningAddress,
            PaymentKindRs::HumanBitcoinAddress => Self::HumanBitcoinAddress,
            PaymentKindRs::PartnerFeePayout => Self::PartnerFeePayout,
            PaymentKindRs::AutoWithdrawOnchain => Self::AutoWithdrawOnchain,
            PaymentKindRs::ExclusiveAddress => Self::ExclusiveAddress,
            PaymentKindRs::Unknown(s) => Self::Unknown(String::from(s)),
        }
    }
}

impl From<PaymentKind> for PaymentKindRs {
    fn from(value: PaymentKind) -> Self {
        match value {
            PaymentKind::Onchain => Self::Onchain,
            PaymentKind::Invoice => Self::Invoice,
            PaymentKind::Offer => Self::Offer,
            PaymentKind::Spontaneous => Self::Spontaneous,
            PaymentKind::WaivedChannelFee => Self::WaivedChannelFee,
            PaymentKind::WaivedLiquidityFee => Self::WaivedLiquidityFee,
            PaymentKind::BuyCashApp => Self::BuyCashApp,
            PaymentKind::LightningAddress => Self::LightningAddress,
            PaymentKind::HumanBitcoinAddress => Self::HumanBitcoinAddress,
            PaymentKind::PartnerFeePayout => Self::PartnerFeePayout,
            PaymentKind::AutoWithdrawOnchain => Self::AutoWithdrawOnchain,
            PaymentKind::ExclusiveAddress => Self::ExclusiveAddress,
            PaymentKind::Unknown(s) => Self::Unknown(Box::from(s)),
        }
    }
}

impl PaymentKind {
    /// The coarse [`PaymentRail`] (protocol) this fine-grained kind maps to.
    /// Many kinds can share a rail (e.g. `lightning_address` -> `invoice`).
    ///
    /// flutter_rust_bridge:sync
    pub fn rail(&self) -> PaymentRail {
        PaymentRail::from(PaymentKindRs::from(self.clone()).rail())
    }
}

/// See [`lexe_api::types::payments::PaymentRail`].
#[derive(Clone)]
pub enum PaymentRail {
    Onchain,
    Invoice,
    Offer,
    Spontaneous,
    WaivedFee,
    Unknown(String),
}

impl From<PaymentRailRs> for PaymentRail {
    fn from(value: PaymentRailRs) -> Self {
        match value {
            PaymentRailRs::Onchain => Self::Onchain,
            PaymentRailRs::Invoice => Self::Invoice,
            PaymentRailRs::Offer => Self::Offer,
            PaymentRailRs::Spontaneous => Self::Spontaneous,
            PaymentRailRs::WaivedFee => Self::WaivedFee,
            PaymentRailRs::Unknown(s) => Self::Unknown(String::from(s)),
        }
    }
}

/// See [`lexe_api::types::payments::PaymentCreatedIndex`].
///
/// flutter_rust_bridge:dart_metadata=("freezed")
pub struct PaymentCreatedIndex(pub String);

impl From<PaymentCreatedIndexRs> for PaymentCreatedIndex {
    fn from(value: PaymentCreatedIndexRs) -> Self {
        Self(value.to_string())
    }
}

impl TryFrom<PaymentCreatedIndex> for PaymentCreatedIndexRs {
    type Error = anyhow::Error;
    fn try_from(value: PaymentCreatedIndex) -> Result<Self, Self::Error> {
        PaymentCreatedIndexRs::from_str(&value.0)
    }
}

/// See [`lexe_api::types::payments::PaymentUpdatedIndex`].
///
/// flutter_rust_bridge:dart_metadata=("freezed")
pub struct PaymentUpdatedIndex(pub String);

impl From<PaymentUpdatedIndexRs> for PaymentUpdatedIndex {
    fn from(value: PaymentUpdatedIndexRs) -> Self {
        Self(value.to_string())
    }
}

impl TryFrom<PaymentUpdatedIndex> for PaymentUpdatedIndexRs {
    type Error = anyhow::Error;
    fn try_from(value: PaymentUpdatedIndex) -> Result<Self, Self::Error> {
        PaymentUpdatedIndexRs::from_str(&value.0)
    }
}

/// Just the info we need to display an entry in the payments list UI.
///
/// flutter_rust_bridge:dart_metadata=("freezed")
pub struct ShortPayment {
    pub index: PaymentCreatedIndex,

    pub kind: PaymentKind,

    pub direction: PaymentDirection,

    /// The payment amount, exclusive of fees.
    pub amount_sats: Option<u64>,
    pub fees_sats: u64,

    pub status: PaymentStatus,

    pub description: Option<String>,
    pub message: Option<String>,
    pub personal_note: Option<String>,

    pub created_at: i64,
}

impl From<&BasicPaymentV2Rs> for ShortPayment {
    fn from(payment: &BasicPaymentV2Rs) -> Self {
        Self {
            index: PaymentCreatedIndex::from(payment.created_index()),

            kind: PaymentKind::from(payment.kind.clone()),

            direction: PaymentDirection::from(payment.direction),

            amount_sats: payment.amount.map(|amt| amt.sats_u64()),
            fees_sats: payment.fee.sats_u64(),

            status: PaymentStatus::from(payment.status),

            description: payment.description().map(String::from),
            message: payment.message.clone(),
            personal_note: payment.personal_note.as_deref().map(String::from),

            created_at: payment.created_at().to_i64(),
        }
    }
}

// TODO(nicole): we should change this to mirror `PaymentRs` as we move towards
// lexe-SDK-only dependencies
/// The complete payment info, used in the payment detail page. Mirrors the
/// [`BasicPaymentV2Rs`] type.
///
/// NOTE: If adding a new field here, also update:
/// - `PaymentExt.copyWith` in `public/app_rs_dart/lib/ffi/types.ext.dart`
/// - `paymentAllFields` in `public/app/test/payment_ext_test.dart`
///
/// flutter_rust_bridge:dart_metadata=("freezed")
pub struct Payment {
    pub index: PaymentCreatedIndex,

    pub kind: PaymentKind,
    pub direction: PaymentDirection,

    pub invoice: Option<Invoice>,

    pub offer_id: Option<String>,
    pub offer: Option<Offer>,

    pub preimage: Option<String>,
    pub hash: Option<String>,

    pub txid: Option<String>,
    pub replacement: Option<String>,

    /// The payment amount, exclusive of fees.
    pub amount_sats: Option<u64>,
    pub fees_sats: u64,

    /// Millisat-precision versions of `amount_sats`/`fees_sats`, used only by
    /// the payment detail page to display e.g. "123.456 sats".
    //
    // TODO(max): At some point, we may want to migrate the entire app to msat
    // precision.
    pub amount_msats: Option<u64>,
    pub fees_msats: u64,

    pub status: PaymentStatus,
    pub status_str: String,

    pub description: Option<String>,
    /// Hex-encoded public key of the Lexe SDK client which created this
    /// payment.
    pub client_pk: Option<String>,
    /// Hex-encoded public key of the NWC client which created this payment.
    pub nwc_client_pk: Option<String>,
    pub payer_name: Option<String>,
    pub message: Option<String>,
    pub personal_note: Option<String>,
    /// Opaque JSON attached to the payment by the client that created it.
    pub metadata: Option<String>,

    pub created_at: i64,
    pub updated_at: i64,
    pub finalized_at: Option<i64>,
}

impl Payment {
    /// flutter_rust_bridge:sync
    pub fn updated_index(&self) -> anyhow::Result<PaymentUpdatedIndex> {
        let index = PaymentCreatedIndexRs::from_str(&self.index.0)?;
        let updated_at = TimestampMs::try_from(self.updated_at)?;
        Ok(PaymentUpdatedIndex::from(PaymentUpdatedIndexRs {
            updated_at,
            id: index.id,
        }))
    }
}

impl From<&BasicPaymentV2Rs> for Payment {
    fn from(payment: &BasicPaymentV2Rs) -> Self {
        Self {
            index: PaymentCreatedIndex::from(payment.created_index()),

            kind: PaymentKind::from(payment.kind.clone()),
            direction: PaymentDirection::from(payment.direction),

            invoice: payment.invoice.as_deref().map(Invoice::from),

            offer_id: payment.offer_id.map(|id| id.to_string()),
            offer: payment.offer.as_deref().map(Offer::from),

            preimage: payment.preimage.map(|pi| pi.to_hex()),
            hash: payment.hash.map(|h| h.to_string()),

            txid: payment.txid.map(|txid| txid.to_string()),
            replacement: payment.replacement_txid.map(|txid| txid.to_string()),

            amount_sats: payment.amount.map(|amt| amt.sats_u64()),
            fees_sats: payment.fee.sats_u64(),

            amount_msats: payment.amount.map(|amt| amt.msat()),
            fees_msats: payment.fee.msat(),

            status: PaymentStatus::from(payment.status),
            status_str: payment.status_str.clone(),

            description: payment.description().map(String::from),
            client_pk: payment.client_pk.map(|pk| pk.to_string()),
            nwc_client_pk: payment.nwc_client_pk.map(|pk| pk.to_string()),
            payer_name: payment.payer_name.clone(),
            message: payment.message.clone(),
            personal_note: payment.personal_note.as_deref().map(String::from),
            metadata: payment.metadata.as_ref().map(|m| m.as_str().to_owned()),

            created_at: payment.created_at.to_i64(),
            updated_at: payment.updated_at.to_i64(),
            finalized_at: payment.finalized_at.map(|t| t.to_i64()),
        }
    }
}

impl From<PaymentRs> for Payment {
    fn from(value: PaymentRs) -> Self {
        // TODO(nicole): offer currently unexposed in SDK; add offer desc later
        let description = value
            .invoice
            .as_deref()
            .and_then(InvoiceRs::description_str)
            .map(String::from);

        Self {
            index: PaymentCreatedIndex::from(value.index),
            kind: PaymentKind::from(value.kind),
            direction: PaymentDirection::from(value.direction),

            invoice: value.invoice.as_deref().map(Invoice::from),
            offer_id: value.offer_id.map(|id| id.to_string()),
            // TODO(nicole): offer currently unexposed in SDK
            offer: None,
            preimage: value.preimage.map(|pi| pi.to_hex()),
            hash: value.hash.map(|h| h.to_string()),
            txid: value.txid.map(|txid| txid.to_string()),
            // TODO(nicole): replacement_txid currently unexposed in SDK
            replacement: None,

            amount_sats: value.amount.map(|amt| amt.sats_u64()),
            fees_sats: value.fees.sats_u64(),

            amount_msats: value.amount.map(|amt| amt.msat()),
            fees_msats: value.fees.msat(),

            status: PaymentStatus::from(value.status),
            status_str: value.status_msg,

            description,
            client_pk: value.client_pk.map(|pk| pk.to_string()),
            nwc_client_pk: value.nwc_client_pk.map(|pk| pk.to_string()),
            payer_name: value.payer_name.as_deref().map(String::from),
            message: value.message.as_deref().map(String::from),
            personal_note: value.personal_note.as_deref().map(String::from),
            metadata: value.metadata.as_ref().map(|m| m.as_str().to_owned()),

            created_at: value.created_at.to_i64(),
            updated_at: value.updated_at.to_i64(),
            finalized_at: value.finalized_at.map(TimestampMs::to_i64),
        }
    }
}

/// A potential scanned/pasted payment.
// TODO(nicole): make structure resemble Rust PaymentMethod (no sub-types)
pub enum PaymentMethod {
    Onchain(Onchain),
    Invoice(Invoice),
    Offer(Offer),
    LnurlPay(LnurlPay),
}

impl From<lexe_payment_uri::PaymentMethod> for PaymentMethod {
    fn from(value: lexe_payment_uri::PaymentMethod) -> Self {
        match value {
            lexe_payment_uri::PaymentMethod::Onchain {
                address,
                amount,
                label,
                message,
            } => Self::Onchain(Onchain {
                address: address.to_string(),
                amount_sats: amount.map(|amt| amt.sats_u64()),
                label,
                message,
            }),
            lexe_payment_uri::PaymentMethod::Invoice {
                invoice,
                lud12_comment,
            } => Self::Invoice(Invoice {
                lud12_comment,
                ..Invoice::from(invoice)
            }),
            lexe_payment_uri::PaymentMethod::Offer {
                offer,
                bip321_amount,
                human_bitcoin_address,
            } => Self::Offer(Offer {
                bip321_amount_sats: bip321_amount.map(|amt| amt.sats_u64()),
                human_bitcoin_address,
                ..Offer::from(offer)
            }),
            lexe_payment_uri::PaymentMethod::LnurlPay {
                pay_request,
                lnurl,
                lightning_address,
            } => Self::LnurlPay(LnurlPay {
                pay_request: LnurlPayRequest::from(pay_request),
                lnurl,
                lightning_address,
            }),
        }
    }
}

pub enum ClaimMethod {
    LnurlWithdraw {
        /// The HTTP endpoint, for display purposes
        http_url: String,
        withdraw_request: LnurlWithdrawRequest,
    },
}

impl From<lexe_payment_uri::ClaimMethod> for ClaimMethod {
    fn from(value: lexe_payment_uri::ClaimMethod) -> Self {
        match value {
            lexe_payment_uri::ClaimMethod::LnurlWithdraw {
                lnurl,
                withdraw_request,
            } => {
                // This is unfortunate but we don't expose `Lnurl` type in SDK
                let http_url = lexe_payment_uri::Lnurl::parse(&lnurl)
                    .expect("lnurl field should be lnurl-parseable")
                    .http_url;

                Self::LnurlWithdraw {
                    http_url,
                    withdraw_request: LnurlWithdrawRequest::from(
                        withdraw_request,
                    ),
                }
            }
        }
    }
}

/// A scanned/pasted request for the wallet to vouch for the user without
/// moving money.
#[allow(clippy::large_enum_variant)]
pub enum AuthMethod {
    LnurlAuth(LnurlAuthRequest),
    LexeConnect(CredentialRequest),
}

impl TryFrom<lexe_payment_uri::AuthMethod> for AuthMethod {
    type Error = anyhow::Error;

    fn try_from(value: lexe_payment_uri::AuthMethod) -> anyhow::Result<Self> {
        match value {
            lexe_payment_uri::AuthMethod::LnurlAuth(request) =>
                LnurlAuthRequest::try_from(request).map(Self::LnurlAuth),
            lexe_payment_uri::AuthMethod::LexeConnect(request) => {
                let connection_string = request.to_string();
                let requester = RequesterDisplay::new(&request);
                let params = request.params;
                let can_spend = CredentialRequest::params_can_spend(&params);
                let budget = Budget::from_request(&params, can_spend)
                    .context("Invalid LexeConnect request")?;
                Ok(Self::LexeConnect(CredentialRequest {
                    connection_string,
                    requester,
                    account: params.account,
                    scopes: params.scopes.into_iter().collect(),
                    permissions: params.permissions.into_iter().collect(),
                    can_spend,
                    budget,
                    label: params.label,
                    expires_at: params.expires_at.map(TimestampMs::to_i64),
                }))
            }
        }
    }
}

/// A LUD-04 LNURL-auth request, for the user's approval.
pub struct LnurlAuthRequest {
    pub url: String,
    /// The service's domain, derived from `url`, for display purposes.
    pub domain: String,
    pub action: Option<LnurlAuthAction>,
}

impl TryFrom<lexe_payment_uri::LnurlAuthRequest> for LnurlAuthRequest {
    type Error = anyhow::Error;

    fn try_from(
        request: lexe_payment_uri::LnurlAuthRequest,
    ) -> anyhow::Result<Self> {
        let domain = request.domain()?;
        Ok(Self {
            url: request.url,
            domain,
            action: request.action.map(LnurlAuthAction::from),
        })
    }
}

impl TryFrom<LnurlAuthRequest> for lexe_payment_uri::LnurlAuthRequest {
    type Error = anyhow::Error;

    fn try_from(request: LnurlAuthRequest) -> anyhow::Result<Self> {
        lexe_payment_uri::Lnurl::from_http_url(&request.url)?.to_auth_request()
    }
}

/// An [`LnurlAuthRequest`]'s stated intent, for display purposes.
pub enum LnurlAuthAction {
    Register,
    Login,
    Link,
    Auth,
}

impl From<lexe_payment_uri::LnurlAuthAction> for LnurlAuthAction {
    fn from(action: lexe_payment_uri::LnurlAuthAction) -> Self {
        match action {
            lexe_payment_uri::LnurlAuthAction::Register => Self::Register,
            lexe_payment_uri::LnurlAuthAction::Login => Self::Login,
            lexe_payment_uri::LnurlAuthAction::Link => Self::Link,
            lexe_payment_uri::LnurlAuthAction::Auth => Self::Auth,
        }
    }
}

impl From<LnurlAuthAction> for lexe_payment_uri::LnurlAuthAction {
    fn from(action: LnurlAuthAction) -> Self {
        match action {
            LnurlAuthAction::Register => Self::Register,
            LnurlAuthAction::Login => Self::Login,
            LnurlAuthAction::Link => Self::Link,
            LnurlAuthAction::Auth => Self::Auth,
        }
    }
}

/// A LexeConnect credential request, for the user's approval.
pub struct CredentialRequest {
    /// The connection string, re-parsed once the user decides.
    pub connection_string: String,
    /// How the approval screen identifies the requester.
    pub requester: RequesterDisplay,
    /// The requester account being connected, e.g. `@janedoe`.
    pub account: Option<String>,
    pub scopes: Vec<String>,
    pub permissions: Vec<String>,
    /// Whether the requested `scopes` and `permissions` can spend funds.
    pub can_spend: bool,
    /// Prefills the budget. The user may change or remove the limit, but not
    /// the budget's currency or reset schedule. [`None`] leaves the budget to
    /// the user, if the request can spend.
    pub budget: Option<Budget>,
    /// Prefills the credential label.
    pub label: Option<String>,
    /// Prefills the credential expiration, in ms since the UNIX epoch.
    pub expires_at: Option<i64>,
}

impl CredentialRequest {
    fn params_can_spend(params: &CredentialRequestParams) -> bool {
        // Unknown ids can't be granted, so they can't spend.
        let requested = ClientPermissionsRs {
            scopes: params
                .scopes
                .iter()
                .filter_map(|id| ScopeInternalRs::from_str(id).ok())
                .collect(),
            permissions: params
                .permissions
                .iter()
                .filter_map(|id| PermissionRs::from_str(id).ok())
                .collect(),
        };
        requested.resolve().can_spend()
    }
}

/// The user's decision on a [`CredentialRequest`].
pub enum CredentialDecision {
    /// Create a credential with the requested scopes and permissions.
    Approve {
        label: Option<String>,
        /// In ms since the UNIX epoch. [`None`] never expires.
        expires_at: Option<i64>,
        /// [`None`] means no spending limit.
        budget: Option<Budget>,
    },
    Reject,
}

/// How the approval screen identifies the LexeConnect REQUESTER.
pub enum RequesterDisplay {
    /// The response goes to this domain, or to an app verified for it.
    Verified {
        domain: String,
        /// Set only for REQUESTERs verified out of band, per the spec.
        branding: Option<RequesterBranding>,
    },
    /// No receiving domain is known. `scheme_host` is the redirect uri's
    /// scheme and host, e.g. `myprotocol://`, if set.
    Unverified { scheme_host: Option<String> },
}

impl RequesterDisplay {
    fn new(request: &CredentialRequestRs) -> Self {
        match request.requester_display() {
            RequesterDisplayRs::Verified { domain } => Self::Verified {
                domain,
                branding: request
                    .requester_branding()
                    .map(RequesterBranding::from),
            },
            RequesterDisplayRs::Unverified { scheme_host } =>
                Self::Unverified { scheme_host },
        }
    }
}

/// A verified REQUESTER's own name and icon, from its `requester_name` and
/// `requester_icon` params.
pub struct RequesterBranding {
    pub name: String,
    pub icon_url: Option<String>,
}

impl From<RequesterBrandingRs> for RequesterBranding {
    fn from(value: RequesterBrandingRs) -> Self {
        Self {
            name: value.name,
            icon_url: value.icon_url,
        }
    }
}

impl Budget {
    /// The budget a LexeConnect request's `params` ask for.
    fn from_request(
        params: &CredentialRequestParams,
        can_spend: bool,
    ) -> anyhow::Result<Option<Self>> {
        let Some(budget) = &params.budget else {
            return Ok(None);
        };
        ensure!(
            can_spend,
            "Requests a budget without a scope or permission that can spend"
        );

        let limit = match budget.currency {
            BudgetCurrency::Sats => BitcoinOrFiatRs::Bitcoin(
                AmountRs::try_from_sats(budget.limit)
                    .context("Invalid sats limit")?,
            ),
            BudgetCurrency::Fiat(code) => {
                ensure!(
                    SUPPORTED_FIAT_CURRENCIES
                        .iter()
                        .any(|&(supported, _name)| supported == code),
                    "Unsupported budget currency: {code}"
                );
                BitcoinOrFiatRs::Fiat {
                    amount: budget.limit,
                    currency: code.as_str().to_owned(),
                }
            }
        };
        let reset = budget.reset.map(|reset| BudgetReset {
            interval: match reset.interval {
                ConnectBudgetResetInterval::Daily => BudgetResetInterval::Daily,
                ConnectBudgetResetInterval::Weekly =>
                    BudgetResetInterval::Weekly,
                ConnectBudgetResetInterval::Monthly =>
                    BudgetResetInterval::Monthly,
                ConnectBudgetResetInterval::Yearly =>
                    BudgetResetInterval::Yearly,
            },
            interval_count: reset.interval_count.map_or(1, NonZeroU8::get),
            utc_offset_mins: reset.utc_offset_mins,
        });
        Ok(Some(Self {
            limit: BitcoinOrFiat::from(limit),
            reset,
        }))
    }

    /// Checks that a LexeConnect request's `params` allow the user's
    /// `budget`.
    pub(crate) fn check_user_budget(
        params: &CredentialRequestParams,
        budget: Option<&Self>,
    ) -> anyhow::Result<()> {
        let can_spend = CredentialRequest::params_can_spend(params);
        let requested = Self::from_request(params, can_spend)
            .context("Invalid LexeConnect request")?;
        let Some(budget) = budget else {
            return Ok(());
        };
        ensure!(
            can_spend,
            "A budget requires a scope or permission that can spend"
        );
        let Some(requested) = requested else {
            return Ok(());
        };

        let same_currency = match (&budget.limit, &requested.limit) {
            (BitcoinOrFiat::Bitcoin { .. }, BitcoinOrFiat::Bitcoin { .. }) =>
                true,
            (
                BitcoinOrFiat::Fiat { currency, .. },
                BitcoinOrFiat::Fiat {
                    currency: requested_currency,
                    ..
                },
            ) => currency == requested_currency,
            _ => false,
        };
        ensure!(same_currency, "The request fixes the budget's currency");
        ensure!(
            budget.reset == requested.reset,
            "The request fixes the budget's reset schedule"
        );
        Ok(())
    }
}

/// The highest priority method of each kind, if any.
pub struct BestPaymentUriMethods {
    pub payment_method: Option<PaymentMethod>,
    pub claim_method: Option<ClaimMethod>,
    pub auth_method: Option<AuthMethod>,
}

/// A potential onchain Bitcoin payment.
///
/// flutter_rust_bridge:dart_metadata=("freezed")
pub struct Onchain {
    pub address: String,
    pub amount_sats: Option<u64>,
    pub label: Option<String>,
    pub message: Option<String>,
}

/// A lightning invoice with useful fields parsed out for the flutter frontend.
/// Mirrors the [`Invoice`] type.
///
/// flutter_rust_bridge:dart_metadata=("freezed")
pub struct Invoice {
    pub string: String,

    pub description: Option<String>,

    pub created_at: i64,
    pub expires_at: i64,

    pub amount_sats: Option<u64>,

    pub payee_pubkey: String,

    /// The LUD-12 comment the payer already sent in the LNURL-pay callback
    /// that produced this invoice, from the BIP321 URI containing it.
    pub lud12_comment: Option<String>,
}

impl From<&InvoiceRs> for Invoice {
    fn from(invoice: &InvoiceRs) -> Self {
        Self {
            string: invoice.to_string(),

            description: invoice.description_str().map(String::from),

            created_at: invoice.saturating_created_at().to_i64(),
            expires_at: invoice.saturating_expires_at().to_i64(),

            amount_sats: invoice.amount_sats(),

            payee_pubkey: invoice.payee_node_pk().to_string(),

            lud12_comment: None,
        }
    }
}

impl From<InvoiceRs> for Invoice {
    #[inline]
    fn from(value: InvoiceRs) -> Self {
        Self::from(&value)
    }
}

/// A lightning offer with useful fields parsed out for the flutter frontend.
/// Mirrors the [`OfferRs`] type.
///
/// flutter_rust_bridge:dart_metadata=("freezed")
pub struct Offer {
    /// The string-encoded offer.
    pub string: String,

    pub description: Option<String>,

    pub expires_at: Option<i64>,

    /// The minimum payable amount required by the offer, if non-zero.
    pub min_amount_sats: Option<u64>,

    /// The amount encoded in the BIP321 URI from which this offer was parsed.
    ///
    /// We treat this as the exact amount to pay, similar to how BIP321 amounts
    /// are used with on-chain addresses.
    ///
    /// If this field is less than `min_amount_sats`, we reject the offer.
    pub bip321_amount_sats: Option<u64>,

    /// The original Human Bitcoin Address this offer was resolved from, if
    /// it originated from one. Includes ₿ prefix: "₿user@domain".
    pub human_bitcoin_address: Option<String>,

    pub payee: Option<String>,
    pub payee_pubkey: Option<String>,
}

impl From<&OfferRs> for Offer {
    fn from(offer: &OfferRs) -> Self {
        Self {
            string: offer.to_string(),

            description: offer.description().map(String::from),

            expires_at: offer.expires_at().map(TimestampMs::to_i64),
            min_amount_sats: offer.min_amount().map(|amt| amt.sats_u64()),
            bip321_amount_sats: None,
            human_bitcoin_address: None,

            payee: offer.payee().map(String::from),
            payee_pubkey: offer.payee_node_pk().map(|pk| pk.to_string()),
        }
    }
}

impl From<OfferRs> for Offer {
    #[inline]
    fn from(value: OfferRs) -> Self {
        Self::from(&value)
    }
}

/// A resolved LNURL-pay payment method.
pub struct LnurlPay {
    pub pay_request: LnurlPayRequest,
    /// An LNURL-pay URI.
    pub lnurl: String,
    /// The Lightning Address (`user@domain`) this LNURL-pay endpoint was
    /// resolved from, if it originated from one rather than a raw LNURL.
    pub lightning_address: Option<String>,
}

pub struct LnurlPayRequest {
    pub callback: String,
    pub min_sendable_msat: u64,
    pub max_sendable_msat: u64,
    pub metadata: LnurlPayRequestMetadata,
    /// LUD-12: Max comment length in characters, if comments are supported.
    pub comment_allowed: Option<u16>,
}

pub struct LnurlPayRequestMetadata {
    pub description: String,
    pub long_description: Option<String>,
    pub image_png_base64: Option<String>,
    pub image_jpeg_base64: Option<String>,
    pub identifier: Option<String>,
    pub email: Option<String>,
    pub description_hash: [u8; 32],
    pub raw: String,
}

impl From<LnurlPayRequestRs> for LnurlPayRequest {
    fn from(value: LnurlPayRequestRs) -> Self {
        Self {
            callback: value.callback,
            min_sendable_msat: value.min_sendable.msat(),
            max_sendable_msat: value.max_sendable.msat(),
            metadata: LnurlPayRequestMetadata::from(value.metadata),
            comment_allowed: value.comment_allowed,
        }
    }
}

impl From<LnurlPayRequestMetadataRs> for LnurlPayRequestMetadata {
    fn from(value: LnurlPayRequestMetadataRs) -> Self {
        Self {
            description: value.description,
            long_description: value.long_description,
            image_png_base64: value.image_png_base64,
            image_jpeg_base64: value.image_jpeg_base64,
            identifier: value.identifier,
            email: value.email,
            description_hash: value.description_hash.to_array(),
            raw: value.raw,
        }
    }
}

impl From<LnurlPayRequest> for LnurlPayRequestRs {
    fn from(value: LnurlPayRequest) -> Self {
        LnurlPayRequestRs {
            callback: value.callback,
            min_sendable: AmountRs::from_msat(value.min_sendable_msat),
            max_sendable: AmountRs::from_msat(value.max_sendable_msat),
            metadata: LnurlPayRequestMetadataRs::from(value.metadata),
            comment_allowed: value.comment_allowed,
        }
    }
}

impl From<LnurlPayRequestMetadata> for LnurlPayRequestMetadataRs {
    fn from(value: LnurlPayRequestMetadata) -> Self {
        LnurlPayRequestMetadataRs {
            description: value.description,
            long_description: value.long_description,
            image_png_base64: value.image_png_base64,
            image_jpeg_base64: value.image_jpeg_base64,
            identifier: value.identifier,
            email: value.email,
            description_hash: DescriptionHash::from_array(
                value.description_hash,
            ),
            raw: value.raw,
        }
    }
}

pub struct LnurlWithdrawRequest {
    pub callback: String,
    pub k1: String,
    pub default_description: String,
    pub min_withdrawable_msat: u64,
    pub max_withdrawable_msat: u64,
}

impl From<LnurlWithdrawRequestRs> for LnurlWithdrawRequest {
    fn from(value: LnurlWithdrawRequestRs) -> Self {
        Self {
            callback: value.callback,
            k1: value.k1,
            default_description: value.default_description,
            min_withdrawable_msat: value.min_withdrawable.msat(),
            max_withdrawable_msat: value.max_withdrawable.msat(),
        }
    }
}

impl From<LnurlWithdrawRequest> for LnurlWithdrawRequestRs {
    fn from(value: LnurlWithdrawRequest) -> Self {
        Self {
            callback: value.callback,
            k1: value.k1,
            default_description: value.default_description,
            min_withdrawable: AmountRs::from_msat(value.min_withdrawable_msat),
            max_withdrawable: AmountRs::from_msat(value.max_withdrawable_msat),
            pay_link: None,
        }
    }
}

/// A unique, client-generated id for payment types (onchain send,
/// ln spontaneous send) that need an extra id for idempotency.
///
/// flutter_rust_bridge:dart_metadata=("freezed")
pub struct ClientPaymentId {
    pub id: [u8; 32],
}

impl ClientPaymentId {
    /// flutter_rust_bridge:sync
    pub fn generate() -> Self {
        ClientPaymentId {
            id: ClientPaymentIdRs::generate().0,
        }
    }
}

impl From<ClientPaymentId> for ClientPaymentIdRs {
    fn from(value: ClientPaymentId) -> ClientPaymentIdRs {
        ClientPaymentIdRs(value.id)
    }
}

/// A unique, client-generated id for `open_channel`.
///
/// - Provides idempotency, to avoid opening duplicate channels on
///   `open_channel` retries.
/// - The `ChannelId` is only assigned when the channel finishes negotiation and
///   we build the channel funding txo.
///
/// flutter_rust_bridge:dart_metadata=("freezed")
pub struct UserChannelId {
    pub id: [u8; 16],
}

impl UserChannelId {
    /// flutter_rust_bridge:sync
    pub fn gen_new() -> Self {
        UserChannelId {
            id: UserChannelIdRs::from_rng(&mut SysRng::new()).0,
        }
    }
}

impl From<UserChannelId> for UserChannelIdRs {
    fn from(value: UserChannelId) -> UserChannelIdRs {
        UserChannelIdRs(value.id)
    }
}

pub enum ConfirmationPriority {
    High,
    Normal,
    Background,
}

impl From<ConfirmationPriority> for ConfirmationPriorityRs {
    fn from(value: ConfirmationPriority) -> Self {
        match value {
            ConfirmationPriority::High => Self::High,
            ConfirmationPriority::Normal => Self::Normal,
            ConfirmationPriority::Background => Self::Background,
        }
    }
}

pub struct LxChannelDetails {
    pub channel_id: String,
    pub counterparty_node_id: String,
    pub channel_value_sats: u64,

    pub is_usable: bool,

    pub our_balance_sats: u64,
    pub outbound_capacity_sats: u64,
    pub next_outbound_htlc_limit_sats: u64,

    pub their_balance_sats: u64,
    pub inbound_capacity_sats: u64,
    //
    // TODO(phlip9): how to handle proportional fee
    // pub our_base_fee_sats: u64,
    // pub our_prop_fee_percent: String,
}

impl From<LxChannelDetailsRs> for LxChannelDetails {
    fn from(value: LxChannelDetailsRs) -> Self {
        Self {
            channel_id: value.channel_id.to_string(),
            counterparty_node_id: value.counterparty_node_id.to_string(),
            channel_value_sats: value.channel_value.sats_u64(),
            is_usable: value.is_usable,
            our_balance_sats: value.our_balance.sats_u64(),
            outbound_capacity_sats: value.outbound_capacity.sats_u64(),
            next_outbound_htlc_limit_sats: value
                .next_outbound_htlc_limit
                .sats_u64(),
            their_balance_sats: value.their_balance.sats_u64(),
            inbound_capacity_sats: value.inbound_capacity.sats_u64(),
            // our_base_fee_sats: value.our_base_fee.sats_u64(),
            // our_prop_fee: value.our_prop_fee.satu,
        }
    }
}

/// A named authorization preset. Mirrors `lexe::types::auth::Scope`.
#[derive(Clone)]
pub enum Scope {
    ReadInfo,
    ReadPayments,
    Read,
    Receive,
    ManageChannels,
    Spend,
    Full,
}

impl From<Scope> for ScopeRs {
    fn from(value: Scope) -> Self {
        match value {
            Scope::ReadInfo => Self::ReadInfo,
            Scope::ReadPayments => Self::ReadPayments,
            Scope::Read => Self::Read,
            Scope::Receive => Self::Receive,
            Scope::ManageChannels => Self::ManageChannels,
            Scope::Spend => Self::Spend,
            Scope::Full => Self::Full,
        }
    }
}

impl From<ScopeRs> for Scope {
    fn from(scope: ScopeRs) -> Self {
        match scope {
            ScopeRs::ReadInfo => Self::ReadInfo,
            ScopeRs::ReadPayments => Self::ReadPayments,
            ScopeRs::Read => Self::Read,
            ScopeRs::Receive => Self::Receive,
            ScopeRs::ManageChannels => Self::ManageChannels,
            ScopeRs::Spend => Self::Spend,
            ScopeRs::Full => Self::Full,
        }
    }
}

impl Scope {
    /// The other scopes this scope fully covers; see `Scope::children` in
    /// the `lexe` SDK. The UI locks a child's checkbox while its parent is
    /// selected.
    ///
    /// flutter_rust_bridge:sync
    pub fn children(&self) -> Vec<Scope> {
        ScopeRs::from(self.clone())
            .children()
            .into_iter()
            .map(Scope::from)
            .collect()
    }

    /// Scopes recommended to be granted alongside this one, but not implied
    /// by it; see `Scope::recommended` in the `lexe` SDK. The UI uses this
    /// to pre-select companion scopes.
    ///
    /// flutter_rust_bridge:sync
    pub fn recommended(&self) -> Vec<Scope> {
        ScopeRs::from(self.clone())
            .recommended()
            .into_iter()
            .map(Scope::from)
            .collect()
    }

    /// Whether this scope can spend funds.
    ///
    /// flutter_rust_bridge:sync
    pub fn can_spend(&self) -> bool {
        ScopeInternalRs::from(ScopeRs::from(self.clone()))
            .permissions()
            .can_spend()
    }

    /// The canonical scope id, e.g. "read_info". Inverse of
    /// [`Self::from_string_id`].
    ///
    /// flutter_rust_bridge:sync
    pub fn to_string_id(&self) -> String {
        ScopeInternalRs::from(ScopeRs::from(self.clone()))
            .as_str()
            .to_owned()
    }

    /// Parse a canonical scope id. Returns [`None`] for ids meaningless to a
    /// user node, e.g. LSP-specific scopes.
    ///
    /// flutter_rust_bridge:sync
    pub fn from_string_id(s: String) -> Option<Self> {
        match s.as_str() {
            "read_info" => Some(Self::ReadInfo),
            "read_payments" => Some(Self::ReadPayments),
            "read" => Some(Self::Read),
            "receive" => Some(Self::Receive),
            "manage_channels" => Some(Self::ManageChannels),
            "spend" => Some(Self::Spend),
            "full" => Some(Self::Full),
            _ => None,
        }
    }
}

/// See `lexe::types::command::ClientInfo`.
pub struct RevocableClient {
    pub pubkey: String,
    pub created_at: i64,
    /// In ms since the UNIX epoch. [`None`] never expires.
    pub expires_at: Option<i64>,
    pub label: Option<String>,
    /// The scope aliases granted to this client.
    pub scopes: Vec<Scope>,
    /// Extra permissions granted explicitly, beyond those from `scopes`,
    /// by string id.
    pub permissions: Vec<String>,
    /// Every permission this client currently holds: the union of all
    /// `scopes`' permissions plus the explicit `permissions`, by string id.
    pub effective_permissions: Vec<String>,
    /// [`None`] means no spending limit.
    pub budget: Option<BudgetInfo>,
}

impl From<ClientInfoRs> for RevocableClient {
    fn from(value: ClientInfoRs) -> Self {
        Self {
            pubkey: value.client_pk.to_string(),
            created_at: value.created_at.to_i64(),
            expires_at: value.expires_at.map(TimestampMs::to_i64),
            label: value.label,
            scopes: value
                .scopes
                .into_iter()
                .filter_map(Scope::from_string_id)
                .collect(),
            permissions: value.permissions,
            effective_permissions: value.effective_permissions,
            budget: value.budget.map(BudgetInfo::from),
        }
    }
}

/// See `lexe::types::command::BudgetInfo`.
pub struct BudgetInfo {
    pub limit: BitcoinOrFiat,
    pub reset: Option<BudgetResetInfo>,
    pub spendable: BitcoinOrFiat,
}

/// See `lexe::types::command::BudgetResetInfo`.
pub struct BudgetResetInfo {
    pub interval: BudgetResetInterval,
    pub interval_count: u8,
    pub utc_offset_mins: i32,
    /// In ms since the UNIX epoch.
    pub next_reset: i64,
}

/// See `lexe::types::command::Budget`.
pub struct Budget {
    pub limit: BitcoinOrFiat,
    pub reset: Option<BudgetReset>,
}

/// See `lexe::types::command::BitcoinOrFiat`.
pub enum BitcoinOrFiat {
    Bitcoin {
        amount_msats: u64,
    },
    Fiat {
        /// A decimal string, e.g. "20.50".
        amount: String,
        currency: String,
    },
}

/// See `lexe::types::command::BudgetReset`.
#[derive(Eq, PartialEq)]
pub struct BudgetReset {
    pub interval: BudgetResetInterval,
    pub interval_count: u8,
    pub utc_offset_mins: Option<i32>,
}

/// See `lexe::types::command::BudgetResetInterval`.
#[derive(Eq, PartialEq)]
pub enum BudgetResetInterval {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

impl From<BudgetInfoRs> for BudgetInfo {
    fn from(info: BudgetInfoRs) -> Self {
        Self {
            limit: BitcoinOrFiat::from(info.limit),
            reset: info.reset.map(BudgetResetInfo::from),
            spendable: BitcoinOrFiat::from(info.spendable),
        }
    }
}

impl From<BudgetResetInfoRs> for BudgetResetInfo {
    fn from(reset: BudgetResetInfoRs) -> Self {
        Self {
            interval: BudgetResetInterval::from(reset.interval),
            interval_count: reset.interval_count,
            utc_offset_mins: reset.utc_offset_mins,
            next_reset: reset.next_reset.to_i64(),
        }
    }
}

impl TryFrom<Budget> for BudgetRs {
    type Error = anyhow::Error;
    fn try_from(budget: Budget) -> anyhow::Result<Self> {
        Ok(Self {
            limit: BitcoinOrFiatRs::try_from(budget.limit)?,
            reset: budget.reset.map(BudgetResetRs::from),
        })
    }
}

impl TryFrom<BitcoinOrFiat> for BitcoinOrFiatRs {
    type Error = anyhow::Error;
    fn try_from(value: BitcoinOrFiat) -> anyhow::Result<Self> {
        match value {
            BitcoinOrFiat::Bitcoin { amount_msats } =>
                Ok(Self::Bitcoin(AmountRs::from_msat(amount_msats))),
            BitcoinOrFiat::Fiat { amount, currency } => {
                let amount = Decimal::from_str(&amount)
                    .map_err(|e| anyhow!("Invalid fiat amount: {e}"))?;
                Ok(Self::Fiat { amount, currency })
            }
        }
    }
}

impl From<BitcoinOrFiatRs> for BitcoinOrFiat {
    fn from(value: BitcoinOrFiatRs) -> Self {
        match value {
            BitcoinOrFiatRs::Bitcoin(amount) => Self::Bitcoin {
                amount_msats: amount.msat(),
            },
            BitcoinOrFiatRs::Fiat { amount, currency } => Self::Fiat {
                amount: amount.normalize().to_string(),
                currency,
            },
        }
    }
}

impl From<BudgetReset> for BudgetResetRs {
    fn from(reset: BudgetReset) -> Self {
        Self {
            interval: BudgetResetIntervalRs::from(reset.interval),
            interval_count: Some(reset.interval_count),
            utc_offset_mins: reset.utc_offset_mins,
        }
    }
}

impl From<BudgetResetInterval> for BudgetResetIntervalRs {
    fn from(value: BudgetResetInterval) -> Self {
        match value {
            BudgetResetInterval::Daily => Self::Daily,
            BudgetResetInterval::Weekly => Self::Weekly,
            BudgetResetInterval::Monthly => Self::Monthly,
            BudgetResetInterval::Yearly => Self::Yearly,
        }
    }
}

impl From<BudgetResetIntervalRs> for BudgetResetInterval {
    fn from(value: BudgetResetIntervalRs) -> Self {
        match value {
            BudgetResetIntervalRs::Daily => Self::Daily,
            BudgetResetIntervalRs::Weekly => Self::Weekly,
            BudgetResetIntervalRs::Monthly => Self::Monthly,
            BudgetResetIntervalRs::Yearly => Self::Yearly,
        }
    }
}

pub enum GDriveStatus {
    Ok,
    Error(String),
    Disabled,
}

impl From<GDriveStatusRs> for GDriveStatus {
    fn from(value: GDriveStatusRs) -> Self {
        match value {
            GDriveStatusRs::Ok => Self::Ok,
            GDriveStatusRs::Error(err) => Self::Error(err),
            GDriveStatusRs::Disabled => Self::Disabled,
        }
    }
}

pub struct BackupInfo {
    pub gdrive_status: GDriveStatus,
}

impl From<BackupInfoRs> for BackupInfo {
    fn from(value: BackupInfoRs) -> Self {
        Self {
            gdrive_status: GDriveStatus::from(value.gdrive_status),
        }
    }
}

pub struct Username(pub String);

impl Username {
    /// flutter_rust_bridge:sync
    pub fn parse(s: &str) -> anyhow::Result<Self> {
        UsernameRs::parse(s)
            .map(Username::from)
            .map_err(anyhow::Error::from)
    }

    /// flutter_rust_bridge:ignore
    pub(crate) fn into_inner(self) -> String {
        self.0
    }
}

impl From<UsernameRs> for Username {
    fn from(value: UsernameRs) -> Self {
        Self(value.to_string())
    }
}

impl TryFrom<Username> for UsernameRs {
    type Error = anyhow::Error;

    fn try_from(value: Username) -> Result<Self, Self::Error> {
        UsernameRs::try_from(value.into_inner()).map_err(Into::into)
    }
}
