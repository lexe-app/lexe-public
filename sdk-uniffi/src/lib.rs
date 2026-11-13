//! Lexe SDK foreign language bindings.
//!
//! This crate is the [UniFFI] base for generating Lexe SDK bindings in
//! languages like Python, Javascript, Swift, and Kotlin.
//!
//! For Rust projects, use the [`lexe`] crate directly.
//!
//! [UniFFI]: https://mozilla.github.io/uniffi-rs/

use std::{
    collections::{BTreeSet, HashMap},
    fmt,
    path::PathBuf,
    str::FromStr,
    sync::Arc,
    time::Duration,
};

use anyhow::{Context, anyhow, bail, ensure};
use lexe::{
    bip39::Mnemonic,
    bitcoin::address::Address as SdkAddress,
    blocking_wallet::BlockingLexeWallet as SdkBlockingLexeWallet,
    config::{
        DeployEnv as SdkDeployEnv, Network as SdkNetwork,
        WalletEnvConfig as SdkWalletEnvConfig,
    },
    rust_decimal::Decimal,
    types::{
        auth::{
            ClientCredentials as SdkClientCredentials,
            CredentialsRef as SdkCredentialsRef, RootSeed as SdkRootSeed,
            Scope as SdkScope, UserPk,
        },
        bitcoin::{
            Amount as SdkAmount, ChannelId as SdkChannelId,
            ClaimMethod as SdkClaimMethod,
            ConfirmationPriority as SdkConfirmationPriority, DescriptionHash,
            Invoice as SdkInvoice, LnurlPayRequest as SdkLnurlPayRequest,
            LnurlPayRequestMetadata as SdkLnurlPayRequestMetadata,
            LnurlWithdrawRequest as SdkLnurlWithdrawRequest, Offer as SdkOffer,
            OutPoint as SdkOutPoint, PaymentMethod as SdkPaymentMethod,
            UserChannelId as SdkUserChannelId,
        },
        command::{
            AnalyzeRequest as SdkAnalyzeRequest,
            AnalyzeResponse as SdkAnalyzeResponse,
            AutoWithdrawDestination as SdkAutoWithdrawDestination,
            BitcoinOrFiat as SdkBitcoinOrFiat, Budget as SdkBudget,
            BudgetInfo as SdkBudgetInfo, BudgetReset as SdkBudgetReset,
            BudgetResetInterval as SdkBudgetResetInterval,
            CancelPaymentRequest as SdkCancelPaymentRequest,
            CashAppBuyRequest as SdkCashAppBuyRequest,
            CashAppBuyResponse as SdkCashAppBuyResponse,
            ChannelDetails as SdkChannelDetails,
            CheckAddressResponse as SdkCheckAddressResponse,
            ClaimableDetails as SdkClaimableDetails,
            ClientInfo as SdkClientInfo,
            CloseChannelRequest as SdkCloseChannelRequest,
            CreateClientRequest as SdkCreateClientRequest,
            CreateClientResponse as SdkCreateClientResponse,
            CreateInvoiceRequest as SdkCreateInvoiceRequest,
            CreateInvoiceResponse as SdkCreateInvoiceResponse,
            CreateOfferRequest as SdkCreateOfferRequest,
            CreateOfferResponse as SdkCreateOfferResponse,
            CreatePayerProofRequest as SdkCreatePayerProofRequest,
            CreatePayerProofResponse as SdkCreatePayerProofResponse,
            CredentialKind as SdkCredentialKind,
            GetClientInfoResponse as SdkGetClientInfoResponse,
            GetExclusiveAddressResponse as SdkGetExclusiveAddressResponse,
            GetHumanBitcoinAddressResponse as SdkGetHumanBitcoinAddressResponse,
            GetNextUnusedAddressResponse as SdkGetNextUnusedAddressResponse,
            GetPaymentByIdRequest as SdkGetPaymentByIdRequest,
            GetPaymentRequest as SdkGetPaymentRequest,
            GetUpdatedPaymentsRequest as SdkGetUpdatedPaymentsRequest,
            GetUpdatedPaymentsResponse as SdkGetUpdatedPaymentsResponse,
            NodeInfo as SdkNodeInfo,
            OpenChannelRequest as SdkOpenChannelRequest,
            OpenChannelResponse as SdkOpenChannelResponse,
            PayInvoiceRequest as SdkPayInvoiceRequest,
            PayLnurlRequest as SdkPayLnurlRequest,
            PayOfferRequest as SdkPayOfferRequest,
            PayOnchainPreflightRequest as SdkPayOnchainPreflightRequest,
            PayOnchainPreflightResponse as SdkPayOnchainPreflightResponse,
            PayOnchainRequest as SdkPayOnchainRequest,
            PayRequest as SdkPayRequest, PayableDetails as SdkPayableDetails,
            PayerProofDisclosures as SdkPayerProofDisclosures,
            PaymentSyncSummary as SdkPaymentSyncSummary,
            RevokeClientRequest as SdkRevokeClientRequest,
            UpdateClientRequest as SdkUpdateClientRequest,
            UpdatePersonalNoteRequest,
            UpdateUserSettingsRequest as SdkUpdateUserSettingsRequest,
            UserSettings as SdkUserSettings,
            WaitForNextPaymentRequest as SdkWaitForNextPaymentRequest,
            WaitForNextPaymentResponse as SdkWaitForNextPaymentResponse,
            WithdrawLnurlRequest as SdkWithdrawLnurlRequest,
        },
        payment::{
            ClientPaymentId as SdkClientPaymentId, OpaqueMetadata,
            Payment as SdkPayment,
            PaymentCreatedIndex as SdkPaymentCreatedIndex,
            PaymentDirection as SdkPaymentDirection, PaymentId as SdkPaymentId,
            PaymentKind as SdkPaymentKind, PaymentRail as SdkPaymentRail,
            PaymentStatus as SdkPaymentStatus,
            PaymentUpdatedIndex as SdkPaymentUpdatedIndex,
        },
        util::{Ppm, TimestampMs},
    },
    util::{ByteArray, ed25519},
    wallet::LexeWallet as SdkLexeWallet,
};
use lexe_api_core::error::GatewayApiError as GatewayApiErrorRs;
use secrecy::Zeroize;

uniffi::setup_scaffolding!("lexe");

// ================== //
// --- Global API --- //
// ================== //

/// Returns the default Lexe data directory (`~/.lexe`).
#[uniffi::export]
pub fn default_lexe_data_dir() -> Result<String, FfiError> {
    lexe::default_lexe_data_dir()
        .map(|p| p.to_string_lossy().into_owned())
        .map_err(FfiError::from)
}

/// Initialize the Lexe logger with the given default log level.
///
/// Call this once at startup to enable logging. Valid levels are:
/// `"trace"`, `"debug"`, `"info"`, `"warn"`, `"error"`.
#[uniffi::export(default(default_level = "info"))]
pub fn init_logger(default_level: String) {
    lexe::init_logger(&default_level);
}

// ===================== //
// --- FFI Internals --- //
// ===================== //

/// Error type returned by SDK methods.
#[derive(Debug, uniffi::Object)]
#[uniffi::export(Display)]
pub struct FfiError {
    message: String,
}

#[uniffi::export]
impl FfiError {
    /// Get the error message.
    pub fn message(&self) -> String {
        self.message.clone()
    }
}

impl std::error::Error for FfiError {}

impl From<anyhow::Error> for FfiError {
    fn from(err: anyhow::Error) -> Self {
        Self {
            message: format!("{err:#}"),
        }
    }
}

impl From<GatewayApiErrorRs> for FfiError {
    fn from(err: GatewayApiErrorRs) -> Self {
        Self {
            message: format!("{err:#}"),
        }
    }
}

impl fmt::Display for FfiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}

/// Error type for seedphrase file operations.
///
/// Returned by [`RootSeed`] file I/O methods.
#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum SeedFileError {
    /// The seedphrase file was not found at the given path.
    #[error("Seedphrase file not found: {path}")]
    NotFound { path: String },
    /// The seedphrase file could not be parsed (e.g. invalid mnemonic).
    #[error("Failed to parse seedphrase: {message}")]
    ParseError { message: String },
    /// A seedphrase file already exists at the given path.
    #[error("Seedphrase file already exists: {path}")]
    AlreadyExists { path: String },
    /// An I/O error occurred during the file operation.
    #[error("I/O error: {message}")]
    IoError { message: String },
}

/// Error type for wallet loading operations.
///
/// Returned by [`AsyncLexeWallet::load`] and [`BlockingLexeWallet::load`].
#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum LoadWalletError {
    /// No local wallet data exists for this user and environment.
    #[error("No local wallet data found")]
    NotFound,
    /// Failed to load the wallet (e.g. corrupted data, invalid seed).
    #[error("Failed to load wallet: {message}")]
    LoadFailed { message: String },
}

// ===================== //
// --- Configuration --- //
// ===================== //

/// Deployment environment for a wallet.
#[derive(Clone, uniffi::Enum)]
pub enum DeployEnv {
    /// Development environment.
    Dev,
    /// Staging environment.
    Staging,
    /// Production environment.
    Prod,
}

impl From<DeployEnv> for SdkDeployEnv {
    fn from(env: DeployEnv) -> Self {
        match env {
            DeployEnv::Dev => Self::Dev,
            DeployEnv::Staging => Self::Staging,
            DeployEnv::Prod => Self::Prod,
        }
    }
}

/// Bitcoin network to use.
#[derive(Clone, uniffi::Enum)]
pub enum Network {
    /// Bitcoin mainnet.
    Mainnet,
    /// Bitcoin testnet3.
    Testnet3,
    /// Bitcoin testnet4.
    Testnet4,
    /// Bitcoin signet.
    Signet,
    /// Bitcoin regtest.
    Regtest,
}

impl From<Network> for SdkNetwork {
    fn from(network: Network) -> Self {
        match network {
            Network::Mainnet => Self::Mainnet,
            Network::Testnet3 => Self::Testnet3,
            Network::Testnet4 => Self::Testnet4,
            Network::Signet => Self::Signet,
            Network::Regtest => Self::Regtest,
        }
    }
}

impl From<SdkNetwork> for Network {
    fn from(network: SdkNetwork) -> Self {
        match network {
            SdkNetwork::Mainnet => Self::Mainnet,
            SdkNetwork::Testnet3 => Self::Testnet3,
            SdkNetwork::Testnet4 => Self::Testnet4,
            SdkNetwork::Signet => Self::Signet,
            SdkNetwork::Regtest => Self::Regtest,
        }
    }
}

/// Configuration for a wallet environment.
#[derive(uniffi::Object)]
pub struct WalletConfig {
    deploy_env: DeployEnv,
    network: Network,
    use_sgx: bool,
    gateway_url: Option<String>,
}

#[uniffi::export]
impl WalletConfig {
    /// Create config for Bitcoin mainnet.
    #[uniffi::constructor]
    pub fn mainnet() -> Arc<Self> {
        Arc::new(Self {
            deploy_env: DeployEnv::Prod,
            network: Network::Mainnet,
            use_sgx: true,
            gateway_url: None,
        })
    }

    /// Create config for Bitcoin testnet3.
    #[uniffi::constructor]
    pub fn testnet3() -> Arc<Self> {
        Arc::new(Self {
            deploy_env: DeployEnv::Staging,
            network: Network::Testnet3,
            use_sgx: true,
            gateway_url: None,
        })
    }

    /// Create config for local development (regtest).
    #[uniffi::constructor(default(use_sgx = false, gateway_url = None))]
    pub fn regtest(use_sgx: bool, gateway_url: Option<String>) -> Arc<Self> {
        Arc::new(Self {
            deploy_env: DeployEnv::Dev,
            network: Network::Regtest,
            use_sgx,
            gateway_url,
        })
    }

    /// Get the configured deployment environment.
    pub fn deploy_env(&self) -> DeployEnv {
        self.deploy_env.clone()
    }

    /// Get the configured Bitcoin network.
    pub fn network(&self) -> Network {
        self.network.clone()
    }

    /// Whether SGX is enabled for this config.
    pub fn use_sgx(&self) -> bool {
        self.use_sgx
    }

    /// Get the gateway URL for this environment.
    /// For dev, returns the configured override if present.
    /// For staging/prod, returns the canonical deploy-environment URL.
    pub fn gateway_url(&self) -> Option<String> {
        match self.deploy_env {
            DeployEnv::Dev => self.gateway_url.clone(),
            DeployEnv::Staging =>
                Some(SdkDeployEnv::Staging.gateway_url(None).into_owned()),
            DeployEnv::Prod =>
                Some(SdkDeployEnv::Prod.gateway_url(None).into_owned()),
        }
    }

    /// Returns the path to the seedphrase file for this environment.
    ///
    /// - Mainnet: `<lexe_data_dir>/seedphrase.txt`
    /// - Other environments: `<lexe_data_dir>/seedphrase.<env>.txt`
    ///
    /// `lexe_data_dir` defaults to `~/.lexe` if not specified.
    #[uniffi::method(default(lexe_data_dir = None))]
    pub fn seedphrase_path(
        &self,
        lexe_data_dir: Option<String>,
    ) -> Result<String, FfiError> {
        let dir = lexe_data_dir.map(Ok).unwrap_or_else(|| {
            lexe::default_lexe_data_dir()
                .map(|p| p.to_string_lossy().into_owned())
        })?;
        let path = self
            .to_rs()
            .seedphrase_path(dir.as_ref())
            .to_string_lossy()
            .into_owned();
        Ok(path)
    }
}

impl WalletConfig {
    // TODO(max): Could all of these to_rs be `From` impls?
    fn to_rs(&self) -> SdkWalletEnvConfig {
        match self.deploy_env {
            DeployEnv::Prod => SdkWalletEnvConfig::mainnet(),
            DeployEnv::Staging => SdkWalletEnvConfig::testnet3(),
            DeployEnv::Dev => SdkWalletEnvConfig::regtest(
                self.use_sgx,
                self.gateway_url.clone(),
            ),
        }
        // Final user agent: e.g. "sdk-uniffi/0.0.0 lexe/0.1.21 node/0.10.3"
        .with_user_agent_prefix(lexe::user_agent_to_lexe!())
    }
}

// =================== //
// --- Credentials --- //
// =================== //

/// The secret root seed for deriving all user keys and credentials.
#[derive(uniffi::Object)]
pub struct RootSeed {
    sdk: SdkRootSeed,
}

#[uniffi::export]
impl RootSeed {
    // --- Constructors & File I/O --- //

    /// Generate a new random root seed.
    #[uniffi::constructor]
    pub fn generate() -> Arc<Self> {
        Arc::new(Self {
            sdk: SdkRootSeed::generate(),
        })
    }

    /// Reads a root seed from `~/.lexe/seedphrase[.env].txt`.
    ///
    /// Raises [`SeedFileError::NotFound`] if the file doesn't exist,
    /// or [`SeedFileError::ParseError`] if the file can't be parsed.
    #[uniffi::constructor]
    pub fn read(
        env_config: Arc<WalletConfig>,
    ) -> Result<Arc<Self>, SeedFileError> {
        let wallet_env = env_config.to_rs().wallet_env;
        let sdk = match SdkRootSeed::read(&wallet_env) {
            Ok(Some(sdk)) => sdk,
            Ok(None) => {
                let data_dir = default_lexe_data_dir().unwrap_or_default();
                let path = env_config
                    .seedphrase_path(Some(data_dir))
                    .unwrap_or_default();
                return Err(SeedFileError::NotFound { path });
            }
            Err(e) =>
                return Err(SeedFileError::ParseError {
                    message: format!("{e:#}"),
                }),
        };
        Ok(Arc::new(Self { sdk }))
    }

    /// Writes this root seed's mnemonic to `~/.lexe/seedphrase[.env].txt`.
    ///
    /// Creates parent directories if needed. Raises
    /// [`SeedFileError::AlreadyExists`] if the file already exists.
    pub fn write(
        &self,
        env_config: Arc<WalletConfig>,
    ) -> Result<(), SeedFileError> {
        let wallet_env = env_config.to_rs().wallet_env;
        self.as_sdk().write(&wallet_env).map_err(|e| {
            // Check if the root cause is an "already exists" IO error.
            for cause in e.chain() {
                if let Some(io_err) = cause.downcast_ref::<std::io::Error>()
                    && io_err.kind() == std::io::ErrorKind::AlreadyExists
                {
                    let data_dir = default_lexe_data_dir().unwrap_or_default();
                    let path = env_config
                        .seedphrase_path(Some(data_dir))
                        .unwrap_or_default();
                    return SeedFileError::AlreadyExists { path };
                }
            }
            SeedFileError::IoError {
                message: format!("{e:#}"),
            }
        })
    }

    /// Reads a root seed from a seed file at a specific path, containing
    /// either a BIP39 mnemonic or 64 hex characters.
    ///
    /// Raises [`SeedFileError::NotFound`] if the file doesn't exist,
    /// or [`SeedFileError::ParseError`] if the file can't be parsed.
    #[uniffi::constructor]
    pub fn read_from_path(path: String) -> Result<Arc<Self>, SeedFileError> {
        let sdk = match SdkRootSeed::read_from_path(path.as_ref()) {
            Ok(Some(sdk)) => sdk,
            Ok(None) => return Err(SeedFileError::NotFound { path }),
            Err(e) =>
                return Err(SeedFileError::ParseError {
                    message: format!("{e:#}"),
                }),
        };

        Ok(Arc::new(Self { sdk }))
    }

    /// Writes this root seed's mnemonic to a seedphrase file at a specific
    /// path.
    ///
    /// Creates parent directories if needed. Raises
    /// [`SeedFileError::AlreadyExists`] if the file already exists.
    pub fn write_to_path(&self, path: String) -> Result<(), SeedFileError> {
        self.as_sdk().write_to_path(path.as_ref()).map_err(|e| {
            // Check if the root cause is an "already exists" IO error.
            for cause in e.chain() {
                if let Some(io_err) = cause.downcast_ref::<std::io::Error>()
                    && io_err.kind() == std::io::ErrorKind::AlreadyExists
                {
                    return SeedFileError::AlreadyExists { path: path.clone() };
                }
            }
            SeedFileError::IoError {
                message: format!("{e:#}"),
            }
        })
    }

    /// Construct a root seed from a BIP39 mnemonic string.
    #[uniffi::constructor]
    pub fn from_mnemonic(mnemonic: String) -> Result<Arc<Self>, FfiError> {
        let mnemonic = Mnemonic::from_str(&mnemonic)
            .map_err(|e| anyhow!("Invalid mnemonic: {e}"))?;
        let sdk = SdkRootSeed::from_mnemonic(mnemonic)?;
        Ok(Arc::new(Self { sdk }))
    }

    /// Construct a root seed from raw bytes.
    ///
    /// The seed must be exactly 32 bytes.
    #[uniffi::constructor]
    pub fn from_bytes(mut seed_bytes: Vec<u8>) -> Result<Arc<Self>, FfiError> {
        let sdk = SdkRootSeed::try_from(seed_bytes.as_slice())?;
        seed_bytes.zeroize();
        Ok(Arc::new(Self { sdk }))
    }

    /// Construct a root seed from a 64-character hex string.
    #[uniffi::constructor]
    pub fn from_hex(hex_string: String) -> Result<Arc<Self>, FfiError> {
        let sdk = SdkRootSeed::from_hex(&hex_string)?;
        Ok(Arc::new(Self { sdk }))
    }

    // --- Serialization --- //

    /// Return the 32-byte root seed.
    pub fn to_bytes(&self) -> Vec<u8> {
        self.sdk.as_bytes().to_vec()
    }

    /// Encode the root secret as a 64-character hex string.
    pub fn to_hex(&self) -> String {
        self.sdk.to_hex()
    }

    /// Return this root seed's mnemonic as a space-separated string.
    pub fn to_mnemonic(&self) -> String {
        self.sdk.to_mnemonic().to_string()
    }

    // --- Derived Identity --- //

    /// Derive the user's public key.
    pub fn derive_user_pk(&self) -> String {
        self.sdk.derive_user_pk().to_string()
    }

    /// Derive the node public key.
    pub fn derive_node_pk(&self) -> String {
        self.sdk.derive_node_pk().to_string()
    }

    // --- Encryption --- //

    /// Encrypt this root seed under the given password.
    pub fn password_encrypt(
        &self,
        password: String,
    ) -> Result<Vec<u8>, FfiError> {
        self.sdk.password_encrypt(&password).map_err(FfiError::from)
    }

    /// Decrypt a password-encrypted root seed.
    #[uniffi::constructor]
    pub fn password_decrypt(
        password: String,
        encrypted: Vec<u8>,
    ) -> Result<Arc<Self>, FfiError> {
        let sdk = SdkRootSeed::password_decrypt(&password, encrypted)?;
        Ok(Arc::new(Self { sdk }))
    }
}

impl RootSeed {
    fn as_sdk(&self) -> &SdkRootSeed {
        &self.sdk
    }
}

/// Scoped and revocable credentials for controlling a Lexe user node.
///
/// These are useful when you want node access without exposing the user's
/// [`RootSeed`], which is irrevocable.
/// Wrap into [`Credentials`] to use with wallet constructors.
#[derive(uniffi::Object)]
pub struct ClientCredentials {
    sdk: SdkClientCredentials,
}

#[uniffi::export]
impl ClientCredentials {
    /// Parse client credentials from a string.
    #[uniffi::constructor]
    pub fn from_string(s: String) -> Result<Arc<Self>, FfiError> {
        let sdk = SdkClientCredentials::from_string(&s)?;
        Ok(Arc::new(Self { sdk }))
    }

    /// Export these credentials as a portable string.
    ///
    /// The returned string can be passed to [`ClientCredentials::from_string`]
    /// to reconstruct the credentials.
    pub fn export_string(&self) -> String {
        self.sdk.export_string()
    }
}

impl ClientCredentials {
    fn as_sdk(&self) -> &SdkClientCredentials {
        &self.sdk
    }
}

/// Credentials for authenticating with a Lexe user node.
///
/// Create from a [`RootSeed`] or [`ClientCredentials`], then pass to
/// wallet constructors and [`provision`](AsyncLexeWallet::provision).
//
// Language-agnostic adaptation of the Rust SDK's `CredentialsRef<'_>`.
// Root-seed-only APIs like `signup` intentionally still take `RootSeed`.
#[derive(uniffi::Object)]
pub struct Credentials {
    inner: CredentialsInner,
}

enum CredentialsInner {
    RootSeed(Arc<RootSeed>),
    ClientCredentials(Arc<ClientCredentials>),
}

#[uniffi::export]
impl Credentials {
    /// Create credentials from a root seed.
    #[uniffi::constructor]
    pub fn from_root_seed(root_seed: Arc<RootSeed>) -> Arc<Self> {
        Arc::new(Self {
            inner: CredentialsInner::RootSeed(root_seed),
        })
    }

    /// Create credentials from client credentials.
    #[uniffi::constructor]
    pub fn from_client_credentials(
        client_credentials: Arc<ClientCredentials>,
    ) -> Arc<Self> {
        Arc::new(Self {
            inner: CredentialsInner::ClientCredentials(client_credentials),
        })
    }
}

impl Credentials {
    fn as_sdk(&self) -> SdkCredentialsRef<'_> {
        match &self.inner {
            CredentialsInner::RootSeed(rs) =>
                SdkCredentialsRef::from(rs.as_sdk()),
            CredentialsInner::ClientCredentials(cc) =>
                SdkCredentialsRef::from(cc.as_sdk()),
        }
    }
}

// ================= //
// --- Node Info --- //
// ================= //

/// Information about a Lexe node.
#[derive(Clone, uniffi::Record)]
pub struct NodeInfo {
    /// The node's current semver version, e.g. "0.6.9".
    pub version: String,
    /// Hex-encoded SGX measurement of the current node.
    pub measurement: String,
    /// Hex-encoded ed25519 user public key for this Lexe user.
    pub user_pk: String,
    /// Hex-encoded secp256k1 node public key ("node_id").
    pub node_pk: String,
    /// Total balance in sats (Lightning + on-chain).
    pub balance_sats: u64,
    /// Total Lightning balance in sats.
    pub lightning_balance_sats: u64,
    /// Estimated Lightning sendable balance in sats.
    pub lightning_sendable_balance_sats: u64,
    /// Maximum Lightning sendable balance in sats.
    pub lightning_max_sendable_balance_sats: u64,
    /// Total on-chain balance in sats (includes unconfirmed).
    pub onchain_balance_sats: u64,
    /// Trusted on-chain balance in sats.
    pub onchain_trusted_balance_sats: u64,
    /// Total number of Lightning channels.
    pub num_channels: u64,
    /// Number of usable Lightning channels.
    pub num_usable_channels: u64,
}

impl From<SdkNodeInfo> for NodeInfo {
    fn from(info: SdkNodeInfo) -> Self {
        Self {
            version: info.version.to_string(),
            measurement: info.measurement.to_string(),
            user_pk: info.user_pk.to_string(),
            node_pk: info.node_pk.to_string(),
            balance_sats: info.balance.sats_u64(),
            lightning_balance_sats: info.lightning_balance.sats_u64(),
            lightning_sendable_balance_sats: info
                .lightning_sendable_balance
                .sats_u64(),
            lightning_max_sendable_balance_sats: info
                .lightning_max_sendable_balance
                .sats_u64(),
            onchain_balance_sats: info.onchain_balance.sats_u64(),
            onchain_trusted_balance_sats: info
                .onchain_trusted_balance
                .sats_u64(),
            num_channels: info.num_channels as u64,
            num_usable_channels: info.num_usable_channels as u64,
        }
    }
}

// ======================= //
// --- AsyncLexeWallet --- //
// ======================= //

/// Top-level async handle to a Lexe wallet.
///
/// Exposes simple async APIs for managing a Lexe wallet.
/// For synchronous usage, use [`BlockingLexeWallet`].
#[derive(uniffi::Object)]
pub struct AsyncLexeWallet {
    inner: SdkLexeWallet,
}

#[uniffi::export(async_runtime = "tokio")]
impl AsyncLexeWallet {
    // --- Constructors --- //

    /// Create a fresh wallet, deleting any existing local state for this user.
    /// Data for other users and environments is not affected.
    ///
    /// It is recommended to always pass the same `lexe_data_dir`, regardless of
    /// environment (dev/staging/prod) or user. Data is namespaced internally,
    /// so users and environments do not interfere with each other.
    /// Defaults to `~/.lexe` if not specified.
    #[uniffi::constructor(default(lexe_data_dir = None))]
    pub fn fresh(
        env_config: Arc<WalletConfig>,
        credentials: Arc<Credentials>,
        lexe_data_dir: Option<String>,
    ) -> Result<Arc<Self>, FfiError> {
        let inner = SdkLexeWallet::fresh(
            env_config.to_rs(),
            credentials.as_sdk(),
            lexe_data_dir.map(PathBuf::from),
        )?;
        Ok(Arc::new(Self { inner }))
    }

    /// Load an existing wallet from local state.
    ///
    /// Raises [`LoadWalletError::NotFound`] if no local data exists for this
    /// user and environment. Use [`AsyncLexeWallet::fresh`] to create local
    /// state.
    ///
    /// If this returns [`LoadWalletError::NotFound`] and you are
    /// authenticating with [`RootSeed`]s, call [`signup`](Self::signup) after
    /// creating the wallet if you're not sure whether the user has been
    /// signed up with Lexe.
    ///
    /// It is recommended to always pass the same `lexe_data_dir`, regardless of
    /// environment (dev/staging/prod) or user. Data is namespaced internally,
    /// so users and environments do not interfere with each other.
    /// Defaults to `~/.lexe` if not specified.
    #[uniffi::constructor(default(lexe_data_dir = None))]
    pub fn load(
        env_config: Arc<WalletConfig>,
        credentials: Arc<Credentials>,
        lexe_data_dir: Option<String>,
    ) -> Result<Arc<Self>, LoadWalletError> {
        let maybe_wallet = SdkLexeWallet::load(
            env_config.to_rs(),
            credentials.as_sdk(),
            lexe_data_dir.map(PathBuf::from),
        )
        .map_err(|e| LoadWalletError::LoadFailed {
            message: format!("{e:#}"),
        })?;

        match maybe_wallet {
            Some(inner) => Ok(Arc::new(Self { inner })),
            None => Err(LoadWalletError::NotFound),
        }
    }

    /// Load an existing wallet, or create a fresh one if no local data exists.
    /// If you are authenticating with client credentials, this is generally
    /// what you want to use.
    ///
    /// It is recommended to always pass the same `lexe_data_dir`, regardless of
    /// environment (dev/staging/prod) or user. Data is namespaced internally,
    /// so users and environments do not interfere with each other.
    /// Defaults to `~/.lexe` if not specified.
    #[uniffi::constructor(default(lexe_data_dir = None))]
    pub fn load_or_fresh(
        env_config: Arc<WalletConfig>,
        credentials: Arc<Credentials>,
        lexe_data_dir: Option<String>,
    ) -> Result<Arc<Self>, FfiError> {
        let inner = SdkLexeWallet::load_or_fresh(
            env_config.to_rs(),
            credentials.as_sdk(),
            lexe_data_dir.map(PathBuf::from),
        )?;
        Ok(Arc::new(Self { inner }))
    }

    /// Create a wallet without local persistence.
    ///
    /// Node operations (invoices, payments, node info) work normally.
    /// Local payment cache operations (`sync_payments`, `list_payments`,
    /// `clear_payments`) are not available and will return an error if called.
    #[uniffi::constructor]
    pub fn without_db(
        env_config: Arc<WalletConfig>,
        credentials: Arc<Credentials>,
    ) -> Result<Arc<Self>, FfiError> {
        let inner = SdkLexeWallet::without_db(
            env_config.to_rs(),
            credentials.as_sdk(),
        )?;
        Ok(Arc::new(Self { inner }))
    }

    // --- Getters --- //

    /// Get the user's hex-encoded public key.
    pub fn user_pk(&self) -> String {
        self.inner.user_config().user_pk.to_string()
    }

    // --- Node management --- //

    /// Registers this user with Lexe and provisions their node.
    ///
    /// Call this after creating the wallet for the first time. It is
    /// idempotent, so calling it again for an already-signed-up user is safe.
    ///
    /// **Important**: After signup, ensure the user's root seed is persisted!
    /// Without their seed, users lose access to their funds permanently.
    ///
    /// - `partner_pk`: Optional hex-encoded [`UserPk`] of your company account.
    ///   Set this to earn a share of fees from wallets you sign up.
    #[uniffi::method(default(partner_pk = None))]
    pub async fn signup(
        &self,
        root_seed: Arc<RootSeed>,
        partner_pk: Option<String>,
    ) -> Result<(), FfiError> {
        let partner = partner_pk
            .as_deref()
            .map(UserPk::from_str)
            .transpose()
            .context("Invalid partner user_pk")?;

        self.inner.signup(root_seed.as_sdk(), partner).await?;
        Ok(())
    }

    /// Ensures the wallet is provisioned to all recent trusted releases.
    ///
    /// Call this every time the wallet is loaded to ensure the node is running
    /// the most up-to-date enclave software. Fetches current enclaves from the
    /// gateway and provisions any that need updating.
    pub async fn provision(
        &self,
        credentials: Arc<Credentials>,
    ) -> Result<(), FfiError> {
        self.inner.provision(credentials.as_sdk()).await?;
        Ok(())
    }

    /// Get information about the node.
    pub async fn node_info(&self) -> Result<NodeInfo, FfiError> {
        let info = self.inner.node_info().await?;
        Ok(NodeInfo::from(info))
    }

    // --- Paying and receiving Bitcoin --- //

    /// Analyze a Bitcoin or Lightning payment string.
    ///
    /// Returns the routes found (as `AnalyzeResponse`). `payables` holds
    /// outbound payment routes, sorted from most to least recommended; each
    /// `PayableDetails` includes the payable string, method type ("invoice",
    /// "offer", "onchain", or "lnurl-pay"), amount constraints, description,
    /// and expiration. `claimables` holds inbound claim routes (e.g.
    /// LNURL-withdraw); each `ClaimableDetails` includes the claimable string,
    /// claim method, description, and amount constraints.
    ///
    /// Supported encodings:
    /// - BIP 321 URI: `bitcoin:bc1...`
    /// - Lightning URI: `lightning:ln...`
    /// - BOLT 11 invoice: `lnbc1...`
    /// - BOLT 12 offer: `lno1...`
    /// - Onchain bitcoin address: `bc1...`
    /// - Human Bitcoin Address: `₿username@lexe.app`
    /// - Lightning Address: `username@lexe.app`
    /// - LNURL: `lnurl1...` or `lnurlp://domain.com/path`
    /// - Lexe link: `https://lexe.app/pay?to=...` or `lexe:...`
    ///
    /// Within the encodings, the following payment methods are supported:
    /// - BOLT 11 invoice
    /// - BOLT 12 offer
    /// - Bitcoin address
    /// - Lightning Address
    /// - LNURL
    ///
    /// `payable` is the string to analyze.
    #[uniffi::method]
    pub async fn analyze(
        &self,
        payable: String,
    ) -> Result<AnalyzeResponse, FfiError> {
        let req = SdkAnalyzeRequest {
            payment_string: payable,
        };
        let resp = self.inner.analyze(req).await?;
        Ok(AnalyzeResponse::from(resp))
    }

    /// Pay any string which encodes a Bitcoin or Lightning payment method.
    ///
    /// If multiple payment methods are encoded, the best recommended one is
    /// chosen. For finer control, use `analyze` first, then call
    /// `pay_invoice`, `pay_offer`, etc.
    ///
    /// Supported encodings:
    /// - BIP 321 URI: `bitcoin:bc1...`
    /// - Lightning URI: `lightning:ln...`
    /// - BOLT 11 invoice: `lnbc1...`
    /// - BOLT 12 offer: `lno1...`
    /// - Onchain bitcoin address: `bc1...`
    /// - Human Bitcoin Address: `₿username@lexe.app`
    /// - Lightning Address: `username@lexe.app`
    /// - LNURL: `lnurl1...` or `lnurlp://domain.com/path`
    /// - Lexe link: `https://lexe.app/pay?to=...` or `lexe:...`
    ///
    /// `payable` is the string to pay.
    /// `amount_sats` is required when the payable has no encoded amount. If
    /// both specify an amount, they must match. For LNURL payables, the
    /// amount must be within the receiver's [min_amount, max_amount] range.
    /// `message` is an optional message to the recipient (BOLT12, LNURL).
    /// `personal_note` is an optional personal note (not visible to recipient).
    /// `metadata` is optional opaque JSON text to store with this payment,
    /// returned as-is in `Payment.metadata`. The receiver will not see it. If
    /// provided, it must be at most 4096 bytes.
    /// `fee_limit_sats` is the most this payment may pay in total fees, as
    /// reported in `Payment.fees_sats`. The payment fails if it can't be sent
    /// within this limit. If `None`, Lightning payments limit routing fees to
    /// 100 sats + 1% of the amount, and on-chain payments have no limit.
    ///
    /// Returns the resulting `Payment` once it reaches a terminal state
    /// (completed or failed). Exception: onchain sends return immediately with
    /// the payment still in `Pending` state, since on-chain confirmation takes
    /// ~1 hour.
    #[uniffi::method(default(
        amount_sats = None,
        message = None,
        personal_note = None,
        metadata = None,
        fee_limit_sats = None,
    ))]
    pub async fn pay(
        &self,
        payable: String,
        amount_sats: Option<u64>,
        message: Option<String>,
        personal_note: Option<String>,
        metadata: Option<String>,
        fee_limit_sats: Option<u64>,
    ) -> Result<Payment, FfiError> {
        let amount = amount_sats
            .map(SdkAmount::try_from_sats_u64)
            .transpose()
            .map_err(|e| anyhow!("Invalid amount: {e}"))?;
        let metadata = metadata
            .as_deref()
            .map(OpaqueMetadata::parse_optional)
            .transpose()
            .context("Invalid metadata")?
            .flatten();
        let fee_limit = fee_limit_sats
            .map(SdkAmount::try_from_sats_u64)
            .transpose()
            .context("Invalid fee_limit")?;

        let req = SdkPayRequest {
            payable,
            amount,
            message,
            personal_note,
            metadata,
            fee_limit,
        };
        let resp = self.inner.pay(req).await?;
        Ok(Payment::from(resp))
    }

    /// Create a BOLT11 invoice.
    /// `expiration_secs` is the optional invoice expiration duration, in
    /// seconds, at most 604,800 (1 week); if `None`, it defaults to 86,400
    /// (1 day).
    /// `amount_sats` is optional; if `None`, the invoice is amountless.
    /// `description` is shown to the payer, if provided.
    /// `description_hash` is a hex-encoded SHA-256 hash (64 chars) to encode
    /// as the invoice's description hash, as required by e.g. LNURL-pay
    /// (LUD-06), Nostr zaps (NIP-57), and x402.
    /// Mutually exclusive with `description`.
    /// `personal_note` is a private note that the payer does not see.
    /// If provided, `personal_note` must be non-empty and at most 200 chars /
    /// 512 UTF-8 bytes.
    /// `partner_pk` is the partner's user_pk for partner-set fees; must be set
    /// in order for the other partner fee fields to take effect.
    /// `partner_prop_fee_ppm` is the partner proportional fee in ppm; must be
    /// set if `partner_pk` is set.
    /// `partner_base_fee_sats` is the partner base fee in satoshis. If this is
    /// set, the invoice `amount_sats` must also be set.
    /// The total partner fee must be at least 0.5% (5000 ppm) and less than 50%
    /// (500,000 ppm) of the payment amount.
    /// `metadata` is optional opaque JSON text to store with this payment,
    /// returned as-is in `Payment.metadata`. The payer will not see it. If
    /// provided, it must be at most 4096 bytes.
    #[uniffi::method(default(
        expiration_secs = None,
        amount_sats = None,
        description = None,
        description_hash = None,
        personal_note = None,
        partner_pk = None,
        partner_prop_fee_ppm = None,
        partner_base_fee_sats = None,
        metadata = None,
    ))]
    pub async fn create_invoice(
        &self,
        expiration_secs: Option<u32>,
        amount_sats: Option<u64>,
        description: Option<String>,
        description_hash: Option<String>,
        personal_note: Option<String>,
        partner_pk: Option<String>,
        partner_prop_fee_ppm: Option<i32>,
        partner_base_fee_sats: Option<u64>,
        metadata: Option<String>,
    ) -> Result<CreateInvoiceResponse, FfiError> {
        let amount = amount_sats
            .map(SdkAmount::try_from_sats_u64)
            .transpose()
            .context("Invalid amount")?;

        let description_hash = description_hash
            .as_deref()
            .map(DescriptionHash::from_str)
            .transpose()
            .context("Invalid description_hash")?;

        let partner_pk = partner_pk
            .as_deref()
            .map(UserPk::from_str)
            .transpose()
            .context("Invalid partner_pk")?;

        let partner_prop_fee = partner_prop_fee_ppm
            .map(Ppm::try_from)
            .transpose()
            .context("Invalid partner_prop_fee")?;

        let partner_base_fee = partner_base_fee_sats
            .map(SdkAmount::try_from_sats_u64)
            .transpose()
            .context("Invalid partner_base_fee")?;

        let metadata = metadata
            .as_deref()
            .map(OpaqueMetadata::parse_optional)
            .transpose()
            .context("Invalid metadata")?
            .flatten();

        let req = SdkCreateInvoiceRequest {
            expiration_secs,
            amount,
            description,
            description_hash,
            personal_note,
            partner_pk,
            partner_prop_fee,
            partner_base_fee,
            metadata,
        };
        let resp = self.inner.create_invoice(req).await?;
        Ok(CreateInvoiceResponse::from(resp))
    }

    /// Pay a BOLT11 invoice.
    /// `fallback_amount_sats` is required if the invoice is amountless.
    /// `personal_note` is a private note that the receiver does not see.
    /// If provided, `personal_note` must be non-empty and at most 200 chars /
    /// 512 UTF-8 bytes.
    /// `partner_pk` is the partner's user_pk for partner-set fees; must be set
    /// in order for the other partner fee fields to take effect.
    /// `partner_prop_fee_ppm` is the partner proportional fee in ppm.
    /// `partner_base_fee_sats` is the partner base fee in satoshis.
    /// The total partner fee must be at least 0.5% (5000 ppm) and less than 50%
    /// (500,000 ppm) of the payment amount.
    /// `lud12_comment` is a LUD-12 comment the caller already sent when
    /// requesting this invoice over LNURL-pay. It is stored with the payment
    /// as its `message`; nothing is sent to the recipient. If provided, it
    /// must be non-empty and at most 200 chars / 512 UTF-8 bytes.
    /// `metadata` is optional opaque JSON text to store with this payment,
    /// returned as-is in `Payment.metadata`. The receiver will not see it. If
    /// provided, it must be at most 4096 bytes.
    /// `fee_limit_sats` is the most this payment may pay in total fees, as
    /// reported in `Payment.fees_sats`. The payment fails if it can't be sent
    /// within this limit. If `None`, routing fees are limited to 100 sats + 1%
    /// of the amount.
    ///
    /// Returns the resulting `Payment` once it reaches a terminal state
    /// (completed or failed).
    ///
    /// Idempotency: retries with the same invoice payment hash will return
    /// the existing payment, even if it failed.
    #[uniffi::method(default(
        fallback_amount_sats = None,
        personal_note = None,
        partner_pk = None,
        partner_prop_fee_ppm = None,
        partner_base_fee_sats = None,
        lud12_comment = None,
        metadata = None,
        fee_limit_sats = None,
    ))]
    pub async fn pay_invoice(
        &self,
        invoice: String,
        fallback_amount_sats: Option<u64>,
        personal_note: Option<String>,
        partner_pk: Option<String>,
        partner_prop_fee_ppm: Option<i32>,
        partner_base_fee_sats: Option<u64>,
        lud12_comment: Option<String>,
        metadata: Option<String>,
        fee_limit_sats: Option<u64>,
    ) -> Result<Payment, FfiError> {
        let invoice =
            SdkInvoice::from_str(&invoice).context("Invalid invoice")?;
        let fallback_amount = fallback_amount_sats
            .map(SdkAmount::try_from_sats_u64)
            .transpose()
            .context("Invalid fallback amount")?;

        let partner_pk = partner_pk
            .as_deref()
            .map(UserPk::from_str)
            .transpose()
            .context("Invalid partner_pk")?;

        let partner_prop_fee = partner_prop_fee_ppm
            .map(Ppm::try_from)
            .transpose()
            .context("Invalid partner_prop_fee")?;

        let partner_base_fee = partner_base_fee_sats
            .map(SdkAmount::try_from_sats_u64)
            .transpose()
            .context("Invalid partner_base_fee")?;

        let metadata = metadata
            .as_deref()
            .map(OpaqueMetadata::parse_optional)
            .transpose()
            .context("Invalid metadata")?
            .flatten();

        let fee_limit = fee_limit_sats
            .map(SdkAmount::try_from_sats_u64)
            .transpose()
            .context("Invalid fee_limit")?;

        let req = SdkPayInvoiceRequest {
            invoice,
            fallback_amount,
            lud12_comment,
            personal_note,
            partner_pk,
            partner_prop_fee,
            partner_base_fee,
            metadata,
            fee_limit,
        };
        let resp = self.inner.pay_invoice(req).await?;
        Ok(Payment::from(resp))
    }

    /// Create a BOLT 12 offer to receive Lightning payments.
    ///
    /// Unlike invoices, offers are reusable: multiple payments can be made to
    /// it, including from multiple payers.
    ///
    /// `description` is shown to the sender when they scan the offer. If
    /// provided, it must be non-empty and no longer than 200 chars / 512
    /// UTF-8 bytes.
    /// `min_amount_sats` is an optional minimum payment size.
    /// `expiration_secs` is an optional expiration time in seconds from now.
    #[uniffi::method(default(
        description = None,
        min_amount_sats = None,
        expiration_secs = None,
    ))]
    pub async fn create_offer(
        &self,
        description: Option<String>,
        min_amount_sats: Option<u64>,
        expiration_secs: Option<u32>,
    ) -> Result<CreateOfferResponse, FfiError> {
        let min_amount = min_amount_sats
            .map(SdkAmount::try_from_sats_u64)
            .transpose()
            .context("Invalid min_amount")?;

        let req = SdkCreateOfferRequest {
            description,
            min_amount,
            expiration_secs,
        };
        let resp = self.inner.create_offer(req).await?;
        Ok(CreateOfferResponse::from(resp))
    }

    /// Pay a BOLT 12 offer over Lightning.
    ///
    /// `offer` is the BOLT 12 offer string to pay.
    /// `amount_sats` is the amount to pay in satoshis.
    /// `message` is a note visible to the receiver. If provided, it must
    /// be non-empty and no longer than 200 chars / 512 UTF-8 bytes.
    /// `personal_note` is a private note that the receiver does not see. If
    /// provided, it must be non-empty and no longer than 200 chars / 512 UTF-8
    /// bytes.
    /// `metadata` is optional opaque JSON text to store with this payment,
    /// returned as-is in `Payment.metadata`. The receiver will not see it. If
    /// provided, it must be at most 4096 bytes.
    /// `fee_limit_sats` is the most this payment may pay in total fees, as
    /// reported in `Payment.fees_sats`. The payment fails if it can't be sent
    /// within this limit. If `None`, routing fees are limited to 100 sats + 1%
    /// of the amount.
    ///
    /// Returns the resulting `Payment` once it reaches a terminal state
    /// (completed or failed).
    ///
    /// `client_payment_id` is an optional client-generated ID that also serves
    /// as an idempotency key.
    /// Use a fresh ID for each new payment. Reuse the same ID for retries.
    /// If `None`, each `pay_offer` will generate a random ID. Separate calls
    /// will not be idempotent.
    ///
    /// Idempotency: retries with the same `client_payment_id` will return the
    /// existing payment, even if it failed.
    #[uniffi::method(default(
        message = None,
        personal_note = None,
        client_payment_id = None,
        metadata = None,
        fee_limit_sats = None,
    ))]
    pub async fn pay_offer(
        &self,
        offer: String,
        amount_sats: u64,
        message: Option<String>,
        personal_note: Option<String>,
        client_payment_id: Option<Arc<ClientPaymentId>>,
        metadata: Option<String>,
        fee_limit_sats: Option<u64>,
    ) -> Result<Payment, FfiError> {
        let offer = SdkOffer::from_str(&offer).context("Invalid offer")?;
        let amount = SdkAmount::try_from_sats_u64(amount_sats)
            .context("Invalid amount")?;

        let client_payment_id = client_payment_id.map(|id| id.inner);

        let metadata = metadata
            .as_deref()
            .map(OpaqueMetadata::parse_optional)
            .transpose()
            .context("Invalid metadata")?
            .flatten();

        let fee_limit = fee_limit_sats
            .map(SdkAmount::try_from_sats_u64)
            .transpose()
            .context("Invalid fee_limit")?;

        let req = SdkPayOfferRequest {
            offer,
            amount,
            client_payment_id,
            message,
            personal_note,
            metadata,
            fee_limit,
        };
        let resp = self.inner.pay_offer(req).await?;
        Ok(Payment::from(resp))
    }

    /// Get an unused Bitcoin address which can be used to receive on-chain
    /// funds.
    ///
    /// Returns an address with no payments to it as of the node's latest sync.
    /// Repeated calls return the same address until a payment is detected, so
    /// the address may have been previously issued to a different caller.
    /// Sending to it thus carries a small chance of address reuse.
    ///
    /// The upside, however, is that the node can afford to sync and check for
    /// payments to this address indefinitely. This method is thus suitable for
    /// peer-to-peer payments or as a possibly-reused deposit address.
    pub async fn get_next_unused_address(
        &self,
    ) -> Result<GetNextUnusedAddressResponse, FfiError> {
        let resp = self.inner.get_next_unused_address().await?;
        Ok(GetNextUnusedAddressResponse::from(resp))
    }

    /// Get an exclusive Bitcoin address which can be used to receive on-chain
    /// funds.
    ///
    /// Every call returns a new address which has never been issued before, to
    /// this or any other client of this wallet, and never will be again. A
    /// payment to it can thus be attributed to exactly one caller, which suits
    /// per-invoice receives, e.g. a payment gateway issuing one address per
    /// invoice, or a service giving each customer their own deposit address.
    ///
    /// The node does not watch exclusive addresses for incoming payments. Funds
    /// sent to one are detected only when you call `check_address`, so poll it
    /// for as long as you still expect a payment.
    ///
    /// If you only want to avoid address reuse, or to receive a one-off
    /// payment, use `get_next_unused_address` instead. It rotates after each
    /// payment, and the node watches it indefinitely.
    pub async fn get_exclusive_address(
        &self,
    ) -> Result<GetExclusiveAddressResponse, FfiError> {
        let resp = self.inner.get_exclusive_address().await?;
        Ok(GetExclusiveAddressResponse::from(resp))
    }

    /// Check an address from `get_exclusive_address` for new payments, which
    /// the node does not otherwise detect. Records any payments to the
    /// address, then returns those that are unconfirmed, or confirmed at or
    /// after the previous check's block height (on the first check, all of
    /// them). A payment can thus be returned more than once.
    pub async fn check_address(
        &self,
        address: String,
    ) -> Result<CheckAddressResponse, FfiError> {
        let address =
            SdkAddress::from_str(&address).context("Invalid address")?;
        let resp = self.inner.check_address(address).await?;
        Ok(CheckAddressResponse::from(resp))
    }

    /// Send Bitcoin on-chain to the given address.
    ///
    /// `address` is the Bitcoin address to send to.
    /// `amount_sats` is the amount to send in satoshis.
    /// `priority` is how quickly the transaction should confirm; a higher
    /// priority pays a higher on-chain fee. Defaults to `Normal`.
    /// `personal_note` is a private note that the receiver does not see. If
    /// provided, it must be non-empty and no longer than 200 chars / 512 UTF-8
    /// bytes.
    /// `metadata` is optional opaque JSON text to store with this payment,
    /// returned as-is in `Payment.metadata`. The receiver will not see it. If
    /// provided, it must be at most 4096 bytes.
    /// `fee_limit_sats` is the most this payment may pay in on-chain fees. The
    /// send fails if the fee at the chosen `priority` exceeds this limit. If
    /// `None`, there is no limit.
    ///
    /// Returns the resulting `Payment` without waiting for confirmations.
    /// On-chain sends finalize after 6 confirmations (~1 hour).
    ///
    /// `client_payment_id` is an optional client-generated ID that also serves
    /// as an idempotency key.
    /// Use a fresh ID for each new payment. Reuse the same ID for retries.
    /// If `None`, each `pay_onchain` will generate a random ID. Separate calls
    /// will not be idempotent.
    ///
    /// Idempotency: retries with the same `client_payment_id` will return the
    /// existing payment, even if it failed.
    #[uniffi::method(default(
        priority = None,
        client_payment_id = None,
        personal_note = None,
        metadata = None,
        fee_limit_sats = None,
    ))]
    pub async fn pay_onchain(
        &self,
        address: String,
        amount_sats: u64,
        priority: Option<ConfirmationPriority>,
        client_payment_id: Option<Arc<ClientPaymentId>>,
        personal_note: Option<String>,
        metadata: Option<String>,
        fee_limit_sats: Option<u64>,
    ) -> Result<Payment, FfiError> {
        let address =
            SdkAddress::from_str(&address).context("Invalid address")?;
        let amount = SdkAmount::try_from_sats_u64(amount_sats)
            .context("Invalid amount")?;

        let client_payment_id = client_payment_id.map(|id| id.inner);

        let metadata = metadata
            .as_deref()
            .map(OpaqueMetadata::parse_optional)
            .transpose()
            .context("Invalid metadata")?
            .flatten();

        let fee_limit = fee_limit_sats
            .map(SdkAmount::try_from_sats_u64)
            .transpose()
            .context("Invalid fee_limit")?;

        let req = SdkPayOnchainRequest {
            address,
            amount,
            priority: priority.map(SdkConfirmationPriority::from),
            client_payment_id,
            personal_note,
            metadata,
            fee_limit,
        };
        let resp = self.inner.pay_onchain(req).await?;
        Ok(Payment::from(resp))
    }

    /// Preflight an on-chain send: validate the address and amount and
    /// estimate the fee at every priority, without sending.
    ///
    /// `address` is the Bitcoin address to send to.
    /// `amount_sats` is the amount to send in satoshis.
    /// `client_payment_id` is the ID the send will use, if known. A preflight
    /// for an ID that was already sent is rejected.
    /// `fee_limit_sats` is the fee limit the send will use, if any. The
    /// preflight fails if the normal or background fee exceeds it.
    ///
    /// Send via `pay_onchain` with the chosen priority.
    #[uniffi::method(default(
        client_payment_id = None,
        fee_limit_sats = None,
    ))]
    pub async fn pay_onchain_preflight(
        &self,
        address: String,
        amount_sats: u64,
        client_payment_id: Option<Arc<ClientPaymentId>>,
        fee_limit_sats: Option<u64>,
    ) -> Result<PayOnchainPreflightResponse, FfiError> {
        let address =
            SdkAddress::from_str(&address).context("Invalid address")?;
        let amount = SdkAmount::try_from_sats_u64(amount_sats)
            .context("Invalid amount")?;

        let client_payment_id = client_payment_id.map(|id| id.inner);

        let fee_limit = fee_limit_sats
            .map(SdkAmount::try_from_sats_u64)
            .transpose()
            .context("Invalid fee_limit")?;

        let req = SdkPayOnchainPreflightRequest {
            address,
            amount,
            client_payment_id,
            fee_limit,
        };
        let resp = self.inner.pay_onchain_preflight(req).await?;
        Ok(PayOnchainPreflightResponse::from(resp))
    }

    /// Pay an LNURL via the `payRequest` flow.
    ///
    /// Use `analyze` to get the associated LNURL pay request, which contains
    /// information on amount constraints, message limits, and more.
    ///
    /// `lnurl` is the LNURL string to pay to.
    /// `amount_sats` is the amount to pay in satoshis. If the LNURL endpoint
    /// specifies a minimum or maximum amount, this value must satisfy those
    /// limits.
    /// `message` is a note visible to the recipient. It is only sent if the
    /// LNURL endpoint supports it, and is truncated to the endpoint's length
    /// limit if needed.
    /// `personal_note` is a private note that the receiver does not see. If
    /// provided, it must be non-empty and no longer than 200 chars / 512 UTF-8
    /// bytes.
    /// `partner_pk` is the partner's user_pk for partner-set fees; must be set
    /// in order for the other partner fee fields to take effect.
    /// `partner_prop_fee_ppm` is the partner proportional fee in ppm.
    /// `partner_base_fee_sats` is the partner base fee in satoshis.
    /// The total partner fee must be at least 0.5% (5000 ppm) and less than 50%
    /// (500,000 ppm) of the payment amount.
    /// `metadata` is optional opaque JSON text to store with this payment,
    /// returned as-is in `Payment.metadata`. The receiver will not see it. If
    /// provided, it must be at most 4096 bytes.
    /// `fee_limit_sats` is the most this payment may pay in total fees, as
    /// reported in `Payment.fees_sats`. The payment fails if it can't be sent
    /// within this limit. If `None`, routing fees are limited to 100 sats + 1%
    /// of the amount.
    ///
    /// Returns the resulting `Payment` once it reaches a terminal state
    /// (completed or failed).
    ///
    /// `pay_lnurl` is not currently idempotent. Each call will fetch and pay a
    /// different invoice.
    #[uniffi::method(default(
        message = None,
        personal_note = None,
        partner_pk = None,
        partner_prop_fee_ppm = None,
        partner_base_fee_sats = None,
        metadata = None,
        fee_limit_sats = None,
    ))]
    pub async fn pay_lnurl(
        &self,
        lnurl: String,
        amount_sats: u64,
        message: Option<String>,
        personal_note: Option<String>,
        partner_pk: Option<String>,
        partner_prop_fee_ppm: Option<i32>,
        partner_base_fee_sats: Option<u64>,
        metadata: Option<String>,
        fee_limit_sats: Option<u64>,
    ) -> Result<Payment, FfiError> {
        let amount = SdkAmount::try_from_sats_u64(amount_sats)
            .context("Invalid amount")?;

        let partner_pk = partner_pk
            .as_deref()
            .map(UserPk::from_str)
            .transpose()
            .context("Invalid partner_pk")?;

        let partner_prop_fee = partner_prop_fee_ppm
            .map(Ppm::try_from)
            .transpose()
            .context("Invalid partner_prop_fee")?;

        let partner_base_fee = partner_base_fee_sats
            .map(SdkAmount::try_from_sats_u64)
            .transpose()
            .context("Invalid partner_base_fee")?;

        let metadata = metadata
            .as_deref()
            .map(OpaqueMetadata::parse_optional)
            .transpose()
            .context("Invalid metadata")?
            .flatten();

        let fee_limit = fee_limit_sats
            .map(SdkAmount::try_from_sats_u64)
            .transpose()
            .context("Invalid fee_limit")?;

        let req = SdkPayLnurlRequest {
            lnurl: Some(lnurl),
            pay_request: None,
            amount,
            message,
            personal_note,
            partner_pk,
            partner_prop_fee,
            partner_base_fee,
            metadata,
            fee_limit,
        };
        let resp = self.inner.pay_lnurl(req).await?;
        Ok(Payment::from(resp))
    }

    /// Withdraw an LNURL via the `withdrawRequest` flow.
    ///
    /// Use `analyze` to get the associated LNURL withdraw request, which
    /// contains information on amount constraints, default description,
    /// and more.
    ///
    /// `lnurl` is the LNURL string to withdraw from.
    /// `amount_sats` is the amount to withdraw in satoshis. It must satisfy the
    /// minimum and maximum limits set by the LNURL endpoint. If `None`, the
    /// maximum amount is withdrawn.
    /// `description` is encoded into the withdrawal invoice and visible to the
    /// LNURL endpoint. If `None`, the description specified by the LNURL
    /// endpoint (if any) is used.
    /// `personal_note` is a private note that the LNURL endpoint does not see.
    /// If provided, it must be non-empty and no longer than 200 chars / 512
    /// UTF-8 bytes.
    /// `metadata` is optional opaque JSON text to store with this withdrawal,
    /// returned as-is in `Payment.metadata`. The LNURL endpoint will not see
    /// it. If provided, it must be at most 4096 bytes.
    ///
    /// Returns the resulting `Payment` once the withdrawal reaches a terminal
    /// state (completed or failed).
    #[uniffi::method(default(
        amount_sats = None,
        description = None,
        personal_note = None,
        metadata = None,
    ))]
    pub async fn withdraw_lnurl(
        &self,
        lnurl: String,
        amount_sats: Option<u64>,
        description: Option<String>,
        personal_note: Option<String>,
        metadata: Option<String>,
    ) -> Result<Payment, FfiError> {
        let amount = amount_sats
            .map(SdkAmount::try_from_sats_u64)
            .transpose()
            .context("Invalid amount")?;

        let metadata = metadata
            .as_deref()
            .map(OpaqueMetadata::parse_optional)
            .transpose()
            .context("Invalid metadata")?
            .flatten();

        let req = SdkWithdrawLnurlRequest {
            lnurl: Some(lnurl),
            withdraw_request: None,
            amount,
            description,
            personal_note,
            metadata,
        };
        let resp = self.inner.withdraw_lnurl(req).await?;
        Ok(Payment::from(resp))
    }

    /// Buy Bitcoin with Cash App.
    ///
    /// Given `amount_sats` of Bitcoin that the user wants to buy, returns a
    /// `CashAppBuyResponse` with a Cash App URL that you can redirect your
    /// user to complete the purchase. Cash App buys are instant and land
    /// directly into Lexe wallet.
    ///
    /// For the smoothest user experience, you should encourage your user to
    /// open this URL on a device where Cash App is already set up.
    ///
    /// `amount_sats` must be at least 5000.
    pub async fn buy_with_cash_app(
        &self,
        amount_sats: u64,
    ) -> Result<CashAppBuyResponse, FfiError> {
        let amount = SdkAmount::try_from_sats_u64(amount_sats)
            .context("Invalid amount")?;
        let req = SdkCashAppBuyRequest { amount };

        let resp = self.inner.buy_with_cash_app(req).await?;

        Ok(CashAppBuyResponse::from(resp))
    }

    /// Get the user's Human Bitcoin Address.
    ///
    /// The Human Bitcoin Address (BIP 353), e.g. `₿username@lexe.app`, is a
    /// human-readable address which others can pay to send Bitcoin to this
    /// wallet. It also works as a Lightning Address (`username@lexe.app`) for
    /// senders which support LNURL but not BIP 353.
    pub async fn get_human_bitcoin_address(
        &self,
    ) -> Result<GetHumanBitcoinAddressResponse, FfiError> {
        let resp = self.inner.get_human_bitcoin_address().await?;
        Ok(GetHumanBitcoinAddressResponse::from(resp))
    }

    /// Claim or update the user's custom Human Bitcoin Address.
    ///
    /// Sets this wallet's Human Bitcoin Address to `₿{username}@lexe.app`
    /// and its Lightning Address to `{username}@lexe.app`. Usernames must
    /// be 6 to 24 characters of lowercase alphanumerics and hyphens, and
    /// must not start with, end with, or contain consecutive hyphens.
    ///
    /// Claiming requires a total wallet balance of at least 10000 sats. Once
    /// claimed, the username can be changed for 24 hours, then is frozen
    /// for 90 days.
    pub async fn update_human_bitcoin_address(
        &self,
        username: String,
    ) -> Result<GetHumanBitcoinAddressResponse, FfiError> {
        let resp = self.inner.update_human_bitcoin_address(&username).await?;
        Ok(GetHumanBitcoinAddressResponse::from(resp))
    }

    /// Create a payer proof for a completed outbound offer payment.
    ///
    /// The returned proof (`lnp1...`) proves to any third party that the
    /// offer's invoice was paid. `proof_note` is an optional note bound to the
    /// proof, readable by anyone the proof is shown to. If provided, it must be
    /// non-empty and no longer than 200 chars / 512 UTF-8 bytes.
    #[uniffi::method(default(disclosures = None, proof_note = None))]
    pub async fn create_payer_proof(
        &self,
        index: String,
        disclosures: Option<PayerProofDisclosures>,
        proof_note: Option<String>,
    ) -> Result<CreatePayerProofResponse, FfiError> {
        let index = SdkPaymentCreatedIndex::from_str(&index)?;
        let req = SdkCreatePayerProofRequest {
            index,
            disclosures: disclosures
                .map(SdkPayerProofDisclosures::from)
                .unwrap_or_default(),
            proof_note,
        };
        let resp = self.inner.create_payer_proof(req).await?;
        Ok(CreatePayerProofResponse::from(resp))
    }

    // --- Payment information and management --- //

    /// Sync payments from the user node to the local payments cache.
    ///
    /// Requires a wallet created with `fresh`, `load`, or `load_or_fresh`.
    /// Returns an error if local persistence is disabled for this wallet.
    pub async fn sync_payments(&self) -> Result<PaymentSyncSummary, FfiError> {
        let summary = self.inner.sync_payments().await?;
        Ok(PaymentSyncSummary::from(summary))
    }

    /// List payments from local storage with cursor-based pagination.
    ///
    /// Defaults to descending order (newest first) with a limit of 100.
    ///
    /// To continue paginating, set `after` to the `next_index` from the
    /// previous response. `after` is an *exclusive* index.
    ///
    /// If needed, use `sync_payments` to fetch the latest data from the
    /// node before calling this method.
    ///
    /// Requires a wallet created with `fresh`, `load`, or `load_or_fresh`.
    /// Returns an error if local persistence is disabled for this wallet.
    #[uniffi::method(default(order = None, limit = None, after = None))]
    pub fn list_payments(
        &self,
        filter: PaymentFilter,
        order: Option<Order>,
        limit: Option<u32>,
        after: Option<String>,
    ) -> Result<ListPaymentsResponse, FfiError> {
        let filter_rs = filter.to_rs();
        let order_rs = order.map(|o| o.to_rs());
        let limit_rs = limit.map(|l| l as usize);
        let after_rs = after
            .map(|s| SdkPaymentCreatedIndex::from_str(&s))
            .transpose()?;
        let resp = self.inner.list_payments(
            &filter_rs,
            order_rs,
            limit_rs,
            after_rs.as_ref(),
        )?;

        Ok(ListPaymentsResponse {
            payments: resp.payments.into_iter().map(Payment::from).collect(),
            next_index: resp.next_index.map(|idx| idx.to_string()),
        })
    }

    /// Clear all locally cached payment data for this wallet.
    ///
    /// Clears the local payment cache only. Remote data on the node is not
    /// affected. Call `sync_payments` to re-populate.
    ///
    /// Requires a wallet created with `fresh`, `load`, or `load_or_fresh`.
    /// Returns an error if local persistence is disabled for this wallet.
    pub fn clear_payments(&self) -> Result<(), FfiError> {
        self.inner.clear_payments()?;
        Ok(())
    }

    /// Wait for a payment to reach a terminal state (completed or failed)
    /// and return the payment information.
    ///
    /// Blocks until the payment finalizes or the timeout is reached.
    /// A `None` timeout waits indefinitely.
    #[uniffi::method(default(timeout_secs = None))]
    pub async fn wait_for_payment(
        &self,
        index: String,
        timeout_secs: Option<u32>,
    ) -> Result<Payment, FfiError> {
        let index = SdkPaymentCreatedIndex::from_str(&index)?;
        let timeout =
            timeout_secs.map(|secs| Duration::from_secs(u64::from(secs)));
        let payment = self.inner.wait_for_payment(index, timeout).await?;
        Ok(Payment::from(payment))
    }

    /// Waits until we observe a payment updated later than `start_index`, then
    /// returns the payment. Useful for tailing payment updates one-by-one.
    ///
    /// - Handling should be idempotent. The same payment may be returned
    ///   multiple times due to receiving repeated updates.
    /// - If your application fails to handle a payment update, resuming from
    ///   the `start_index` that yielded the failed update will *eventually*
    ///   yield the same payment.
    ///
    /// Pass the previous response's `next_start_index` as the next
    /// `start_index` to keep tailing. If `start_index` is `None`, waits for
    /// the next update unseen by either the wallet DB (if persistence
    /// enabled) or the user node (if persistence disabled). A `None` timeout
    /// waits indefinitely.
    ///
    /// If persistence is enabled, this will sync the local database.
    // Explicitly omit a `start_index` default: correct tailing means passing
    // the previous response's `next_start_index`, so `None` should be rare.
    #[uniffi::method(default(timeout_secs = None))]
    pub async fn wait_for_next_payment(
        &self,
        start_index: Option<String>,
        timeout_secs: Option<u32>,
    ) -> Result<WaitForNextPaymentResponse, FfiError> {
        let start_index = start_index
            .map(|s| SdkPaymentUpdatedIndex::from_str(&s))
            .transpose()?;
        let timeout =
            timeout_secs.map(|secs| Duration::from_secs(u64::from(secs)));
        let req = SdkWaitForNextPaymentRequest {
            start_index,
            timeout,
        };
        let resp = self.inner.wait_for_next_payment(req).await?;
        Ok(WaitForNextPaymentResponse::from(resp))
    }

    /// Get a payment by its `index` string.
    pub async fn get_payment(
        &self,
        index: String,
    ) -> Result<Option<Payment>, FfiError> {
        let index = SdkPaymentCreatedIndex::from_str(&index)?;
        let req = SdkGetPaymentRequest { index };
        let resp = self.inner.get_payment(req).await?;
        Ok(resp.payment.map(Payment::from))
    }

    /// Get a payment by its `id` string.
    ///
    /// The id is the part of the payment's `index` (or updated index) after
    /// the `-`, e.g. `ln_<payment_hash>` for a BOLT 11 invoice payment or
    /// `fs_<client_payment_id>` for a BOLT 12 offer send.
    pub async fn get_payment_by_id(
        &self,
        id: String,
    ) -> Result<Option<Payment>, FfiError> {
        let id = SdkPaymentId::from_str(&id)?;
        let req = SdkGetPaymentByIdRequest { id };
        let resp = self.inner.get_payment_by_id(req).await?;
        Ok(resp.payment.map(Payment::from))
    }

    /// Get a batch of payments in ascending `updated_at` order, starting
    /// from a given `updated_at` index.
    ///
    /// `start_index` is the cursor at which the results should start,
    /// exclusive. If `None`, starts from the oldest-updated payment,
    /// inclusive. `limit` caps the number of payments returned; if `None`,
    /// there is no limit, though wallets without persistence are capped at
    /// 100.
    #[uniffi::method(default(start_index = None, limit = None))]
    pub async fn get_updated_payments(
        &self,
        start_index: Option<String>,
        limit: Option<u32>,
    ) -> Result<GetUpdatedPaymentsResponse, FfiError> {
        let start_index = start_index
            .map(|s| SdkPaymentUpdatedIndex::from_str(&s))
            .transpose()?;
        let limit = limit
            .map(usize::try_from)
            .transpose()
            .context("Limit does not fit in a usize on this platform")?;
        let req = SdkGetUpdatedPaymentsRequest { start_index, limit };
        let resp = self.inner.get_updated_payments(req).await?;
        Ok(GetUpdatedPaymentsResponse::from(resp))
    }

    /// Update a payment's personal note.
    /// Call `sync_payments` first so the payment exists locally.
    /// If `personal_note` is `Some`, it must be non-empty and at most 200 chars
    /// / 512 UTF-8 bytes.
    pub async fn update_personal_note(
        &self,
        index: String,
        personal_note: Option<String>,
    ) -> Result<(), FfiError> {
        let index = SdkPaymentCreatedIndex::from_str(&index)?;
        let req = UpdatePersonalNoteRequest {
            index,
            personal_note,
        };
        self.inner.update_personal_note(req).await?;
        Ok(())
    }

    /// Cancel an inbound invoice payment. Idempotent.
    pub async fn cancel_payment(&self, index: String) -> Result<(), FfiError> {
        let index = SdkPaymentCreatedIndex::from_str(&index)?;
        let req = SdkCancelPaymentRequest { index };
        self.inner.cancel_payment(req).await?;
        Ok(())
    }

    // --- Channel management --- //

    /// List this node's Lightning channels.
    ///
    /// All of this node's Lightning channels are connected to the Lexe LSP.
    pub async fn list_channels(&self) -> Result<Vec<ChannelDetails>, FfiError> {
        let resp = self.inner.list_channels().await?;
        let channels = resp
            .channels
            .into_iter()
            .map(ChannelDetails::from)
            .collect();
        Ok(channels)
    }

    /// Open a Lightning channel from this node to Lexe's LSP.
    ///
    /// `value_sats` is the channel capacity in satoshis. `user_channel_id` is
    /// an optional idempotency key, serialized as a 32-character hex string (16
    /// bytes); retrying with the same id won't open a duplicate channel. A
    /// random id is generated if `None`.
    #[uniffi::method(default(user_channel_id = None))]
    pub async fn open_channel(
        &self,
        value_sats: u64,
        user_channel_id: Option<String>,
    ) -> Result<OpenChannelResponse, FfiError> {
        let value = SdkAmount::try_from_sats_u64(value_sats)
            .context("Invalid value")?;
        let user_channel_id = user_channel_id
            .map(|s| SdkUserChannelId::from_str(&s))
            .transpose()
            .context("Invalid user_channel_id")?;
        let req = SdkOpenChannelRequest {
            value,
            user_channel_id,
        };
        let resp = self.inner.open_channel(req).await?;
        Ok(OpenChannelResponse::from(resp))
    }

    /// Close a Lightning channel.
    ///
    /// `channel_id` is the id of the channel to close, serialized as a
    /// 64-character hex string (32 bytes).
    pub async fn close_channel(
        &self,
        channel_id: String,
    ) -> Result<(), FfiError> {
        let channel_id = SdkChannelId::from_str(&channel_id)
            .context("Invalid channel_id")?;
        let req = SdkCloseChannelRequest { channel_id };
        self.inner.close_channel(req).await?;
        Ok(())
    }

    // --- Client credentials management --- //

    /// Get info about the credentials associated with this `AsyncLexeWallet`.
    ///
    /// Includes granted scopes and permissions, expiration, etc.
    pub async fn client_info(&self) -> Result<GetClientInfoResponse, FfiError> {
        let resp = self.inner.client_info().await?;
        Ok(GetClientInfoResponse::from(resp))
    }

    /// List the clients authorized to control this node, keyed by each
    /// client's hex-encoded public key.
    ///
    /// Revoked and expired clients are not included.
    pub async fn list_clients(
        &self,
    ) -> Result<HashMap<String, ClientInfo>, FfiError> {
        let resp = self.inner.list_clients().await?;
        let clients = resp
            .clients
            .into_iter()
            .map(|(pk, info)| (pk.to_string(), ClientInfo::from(info)))
            .collect();
        Ok(clients)
    }

    /// Create a new client authorized to control this node, returning its
    /// public key and credentials.
    ///
    /// `scopes` is the set of permission scopes to grant. `permissions` adds
    /// explicit permission ids beyond those scopes, but permission ids are
    /// unstable and may be renamed, so prefer `scopes`. At least one scope or
    /// permission is required.
    ///
    /// `expires_at_ms` is the client's expiration (milliseconds since the UNIX
    /// epoch); `None` means the client never expires. Use carefully! `label`
    /// is an optional label of at most 64 UTF-8 bytes.
    ///
    /// `budget_limit` is the client's spending limit, including fees,
    /// denominated in `budget_currency`, as a decimal string. `budget_currency`
    /// is `"sats"`, or an uppercase ISO 4217 code like `"USD"`. `None` for both
    /// means the client can spend without limit.
    ///
    /// `budget_reset_interval` is how often the limit resets, at the start of
    /// the next day, week, month, or year; `None` means the limit applies to
    /// the client's total spending. `budget_interval_count` is the number of
    /// days, weeks, months, or years between resets (default 1), and
    /// `budget_utc_offset_mins` is the timezone the resets are computed in, as
    /// a UTC offset in minutes (default: this machine's).
    // Explicitly omit default expiration to force opting into no expiration
    #[allow(clippy::too_many_arguments)]
    #[uniffi::method(default(
        label = None,
        permissions = None,
        budget_limit = None,
        budget_currency = None,
        budget_reset_interval = None,
        budget_interval_count = None,
        budget_utc_offset_mins = None,
    ))]
    pub async fn create_client(
        &self,
        scopes: Vec<Scope>,
        expires_at_ms: Option<u64>,
        label: Option<String>,
        permissions: Option<Vec<String>>,
        budget_limit: Option<String>,
        budget_currency: Option<String>,
        budget_reset_interval: Option<BudgetResetInterval>,
        budget_interval_count: Option<u8>,
        budget_utc_offset_mins: Option<i32>,
    ) -> Result<CreateClientResponse, FfiError> {
        let scopes = scopes
            .into_iter()
            .map(SdkScope::from)
            .collect::<BTreeSet<_>>();
        let expires_at = expires_at_ms
            .map(TimestampMs::from_millis)
            .transpose()
            .context("expires_at_ms is too large")?;
        let budget = BudgetArgs {
            limit: budget_limit,
            currency: budget_currency,
            reset_interval: budget_reset_interval,
            interval_count: budget_interval_count,
            utc_offset_mins: budget_utc_offset_mins,
        }
        .budget()?;
        let req = SdkCreateClientRequest {
            expires_at,
            label,
            scopes,
            permissions: permissions.unwrap_or_default(),
            budget,
        };
        let resp = self.inner.create_client(req).await?;
        Ok(CreateClientResponse::from(resp))
    }

    /// Update a client's label, expiration, scopes, permissions, or budget.
    ///
    /// Set `clear_label` to remove an existing label (conflicts with `label`).
    /// Set `clear_expiration` to remove an existing expiration (conflicts with
    /// `expires_at_ms`). Use carefully!
    ///
    /// If either `scopes` or `permissions` is provided, together they replace
    /// the client's complete grant; an omitted set is treated as empty. The
    /// resulting grant must contain at least one scope or permission.
    /// Permission ids are unstable and may be renamed; prefer `scopes`.
    ///
    /// The `budget_*` params are as in `create_client`; omitted ones are left
    /// unchanged. Changing the limit keeps the client's existing reset
    /// schedule, if any, and a limit can't switch between different fiat
    /// currencies. Set `clear_budget` to remove the limit and any reset
    /// schedule (conflicts with every `budget_*` param). Set
    /// `clear_budget_reset` to stop the limit from resetting (conflicts with
    /// `budget_reset_interval`).
    #[allow(clippy::too_many_arguments)]
    #[uniffi::method(default(
        label = None,
        clear_label = false,
        expires_at_ms = None,
        clear_expiration = false,
        scopes = None,
        permissions = None,
        budget_limit = None,
        budget_currency = None,
        budget_reset_interval = None,
        budget_interval_count = None,
        budget_utc_offset_mins = None,
        clear_budget = false,
        clear_budget_reset = false,
    ))]
    pub async fn update_client(
        &self,
        client_pk: String,
        label: Option<String>,
        clear_label: bool,
        expires_at_ms: Option<u64>,
        clear_expiration: bool,
        scopes: Option<Vec<Scope>>,
        permissions: Option<Vec<String>>,
        budget_limit: Option<String>,
        budget_currency: Option<String>,
        budget_reset_interval: Option<BudgetResetInterval>,
        budget_interval_count: Option<u8>,
        budget_utc_offset_mins: Option<i32>,
        clear_budget: bool,
        clear_budget_reset: bool,
    ) -> Result<ClientInfo, FfiError> {
        let client_pk = ed25519::PublicKey::from_str(&client_pk)
            .context("Invalid client_pk")?;
        let expires_at = expires_at_ms
            .map(TimestampMs::from_millis)
            .transpose()
            .context("expires_at_ms is too large")?;
        let scopes = scopes.map(|scopes| {
            scopes
                .into_iter()
                .map(SdkScope::from)
                .collect::<BTreeSet<_>>()
        });
        let permissions = permissions.map(|permissions| {
            permissions.into_iter().collect::<BTreeSet<_>>()
        });

        let budget = BudgetArgs {
            limit: budget_limit,
            currency: budget_currency,
            reset_interval: budget_reset_interval,
            interval_count: budget_interval_count,
            utc_offset_mins: budget_utc_offset_mins,
        };
        let req = SdkUpdateClientRequest::new(
            client_pk,
            label,
            clear_label,
            expires_at,
            clear_expiration,
            budget.limit()?,
            clear_budget,
            budget.reset()?,
            clear_budget_reset,
            scopes,
            permissions,
        )?;
        let resp = self.inner.update_client(req).await?;
        Ok(ClientInfo::from(resp.client))
    }

    /// Permanently revoke a client, making its credentials invalid for
    /// authentication. This cannot be undone.
    pub async fn revoke_client(
        &self,
        client_pk: String,
    ) -> Result<ClientInfo, FfiError> {
        let client_pk = ed25519::PublicKey::from_str(&client_pk)
            .context("Invalid client_pk")?;
        let req = SdkRevokeClientRequest { client_pk };
        let resp = self.inner.revoke_client(req).await?;
        Ok(ClientInfo::from(resp.client))
    }

    // --- User settings --- //

    /// Get the node's [`UserSettings`].
    pub async fn get_user_settings(&self) -> Result<UserSettings, FfiError> {
        let resp = self.inner.get_user_settings().await?;
        Ok(UserSettings::from(resp))
    }

    /// Update the node's [`UserSettings`], returning the updated settings.
    /// Omitted settings are unchanged.
    ///
    /// Set `clear_auto_withdraw_destination` to remove the destination
    /// (conflicts with `auto_withdraw_destination`). Set
    /// `clear_auto_withdraw_threshold` to remove the threshold (conflicts with
    /// `auto_withdraw_threshold_sats`). Set `auto_withdraw_paused` to pause
    /// (`true`) or resume (`false`) auto-withdrawals. Setting
    /// `auto_withdraw_destination` or `auto_withdraw_threshold_sats`, or
    /// resuming, requires the `close_channel` and `pay_onchain` permissions,
    /// and a client with no spending limit.
    #[uniffi::method(default(
        auto_withdraw_destination = None,
        clear_auto_withdraw_destination = false,
        auto_withdraw_threshold_sats = None,
        clear_auto_withdraw_threshold = false,
        preferred_fiat_currency = None,
        auto_withdraw_paused = None,
    ))]
    pub async fn update_user_settings(
        &self,
        auto_withdraw_destination: Option<AutoWithdrawDestination>,
        clear_auto_withdraw_destination: bool,
        auto_withdraw_threshold_sats: Option<u64>,
        clear_auto_withdraw_threshold: bool,
        preferred_fiat_currency: Option<String>,
        auto_withdraw_paused: Option<bool>,
    ) -> Result<UserSettings, FfiError> {
        let auto_withdraw_destination = auto_withdraw_destination
            .map(SdkAutoWithdrawDestination::try_from)
            .transpose()?;
        let auto_withdraw_threshold = auto_withdraw_threshold_sats
            .map(SdkAmount::try_from_sats_u64)
            .transpose()
            .context("Invalid auto_withdraw_threshold")?;
        let req = SdkUpdateUserSettingsRequest::new(
            auto_withdraw_destination,
            clear_auto_withdraw_destination,
            auto_withdraw_paused,
            auto_withdraw_threshold,
            clear_auto_withdraw_threshold,
            preferred_fiat_currency,
        )?;
        let resp = self.inner.update_user_settings(req).await?;
        Ok(UserSettings::from(resp))
    }
}

// ========================== //
// --- BlockingLexeWallet --- //
// ========================== //

/// Top-level synchronous handle to a Lexe wallet.
///
/// Exposes simple blocking APIs for managing a Lexe wallet.
/// For async usage, use [`AsyncLexeWallet`].
#[derive(uniffi::Object)]
pub struct BlockingLexeWallet {
    inner: SdkBlockingLexeWallet,
}

#[uniffi::export]
impl BlockingLexeWallet {
    // --- Constructors --- //

    /// Create a fresh wallet, deleting any existing local state for this user.
    /// Data for other users and environments is not affected.
    ///
    /// It is recommended to always pass the same `lexe_data_dir`, regardless of
    /// environment (dev/staging/prod) or user. Data is namespaced internally,
    /// so users and environments do not interfere with each other.
    /// Defaults to `~/.lexe` if not specified.
    #[uniffi::constructor(default(lexe_data_dir = None))]
    pub fn fresh(
        env_config: Arc<WalletConfig>,
        credentials: Arc<Credentials>,
        lexe_data_dir: Option<String>,
    ) -> Result<Arc<Self>, FfiError> {
        let inner = SdkBlockingLexeWallet::fresh(
            env_config.to_rs(),
            credentials.as_sdk(),
            lexe_data_dir.map(PathBuf::from),
        )?;
        Ok(Arc::new(Self { inner }))
    }

    /// Load an existing wallet from local state.
    ///
    /// Raises [`LoadWalletError::NotFound`] if no local data exists for this
    /// user and environment. Use [`BlockingLexeWallet::fresh`] to create local
    /// state.
    ///
    /// If this returns [`LoadWalletError::NotFound`] and you are
    /// authenticating with [`RootSeed`]s, call [`signup`](Self::signup) after
    /// creating the wallet if you're not sure whether the user has been
    /// signed up with Lexe.
    ///
    /// It is recommended to always pass the same `lexe_data_dir`, regardless of
    /// environment (dev/staging/prod) or user. Data is namespaced internally,
    /// so users and environments do not interfere with each other.
    /// Defaults to `~/.lexe` if not specified.
    #[uniffi::constructor(default(lexe_data_dir = None))]
    pub fn load(
        env_config: Arc<WalletConfig>,
        credentials: Arc<Credentials>,
        lexe_data_dir: Option<String>,
    ) -> Result<Arc<Self>, LoadWalletError> {
        let maybe_wallet = SdkBlockingLexeWallet::load(
            env_config.to_rs(),
            credentials.as_sdk(),
            lexe_data_dir.map(PathBuf::from),
        )
        .map_err(|e| LoadWalletError::LoadFailed {
            message: format!("{e:#}"),
        })?;

        match maybe_wallet {
            Some(inner) => Ok(Arc::new(Self { inner })),
            None => Err(LoadWalletError::NotFound),
        }
    }

    /// Load an existing wallet, or create a fresh one if no local data exists.
    /// If you are authenticating with client credentials, this is generally
    /// what you want to use.
    ///
    /// It is recommended to always pass the same `lexe_data_dir`, regardless of
    /// environment (dev/staging/prod) or user. Data is namespaced internally,
    /// so users and environments do not interfere with each other.
    /// Defaults to `~/.lexe` if not specified.
    #[uniffi::constructor(default(lexe_data_dir = None))]
    pub fn load_or_fresh(
        env_config: Arc<WalletConfig>,
        credentials: Arc<Credentials>,
        lexe_data_dir: Option<String>,
    ) -> Result<Arc<Self>, FfiError> {
        let inner = SdkBlockingLexeWallet::load_or_fresh(
            env_config.to_rs(),
            credentials.as_sdk(),
            lexe_data_dir.map(PathBuf::from),
        )?;
        Ok(Arc::new(Self { inner }))
    }

    /// Create a wallet without local persistence.
    ///
    /// Node operations (invoices, payments, node info) work normally.
    /// Local payment cache operations (`sync_payments`, `list_payments`,
    /// `clear_payments`) are not available and will return an error if called.
    #[uniffi::constructor]
    pub fn without_db(
        env_config: Arc<WalletConfig>,
        credentials: Arc<Credentials>,
    ) -> Result<Arc<Self>, FfiError> {
        let inner = SdkBlockingLexeWallet::without_db(
            env_config.to_rs(),
            credentials.as_sdk(),
        )?;
        Ok(Arc::new(Self { inner }))
    }

    // --- Client accessors --- //

    /// Get the user's hex-encoded public key.
    pub fn user_pk(&self) -> String {
        self.inner.user_config().user_pk.to_string()
    }

    // --- Node management --- //

    /// Registers this user with Lexe and provisions their node.
    ///
    /// Call this after creating the wallet for the first time. It is
    /// idempotent, so calling it again for an already-signed-up user is safe.
    ///
    /// **Important**: After signup, ensure the user's root seed is persisted!
    /// Without their seed, users lose access to their funds permanently.
    ///
    /// - `partner_pk`: Optional hex-encoded [`UserPk`] of your company account.
    ///   Set this to earn a share of fees from wallets you sign up.
    #[uniffi::method(default(partner_pk = None))]
    pub fn signup(
        &self,
        root_seed: Arc<RootSeed>,
        partner_pk: Option<String>,
    ) -> Result<(), FfiError> {
        let partner = partner_pk
            .as_deref()
            .map(UserPk::from_str)
            .transpose()
            .context("Invalid partner user_pk")?;

        self.inner.signup(root_seed.as_sdk(), partner)?;
        Ok(())
    }

    /// Ensures the wallet is provisioned to all recent trusted releases.
    ///
    /// Call this every time the wallet is loaded to ensure the node is running
    /// the most up-to-date enclave software. Fetches current enclaves from the
    /// gateway and provisions any that need updating.
    pub fn provision(
        &self,
        credentials: Arc<Credentials>,
    ) -> Result<(), FfiError> {
        self.inner.provision(credentials.as_sdk())?;
        Ok(())
    }

    /// Get information about the node.
    pub fn node_info(&self) -> Result<NodeInfo, FfiError> {
        let info = self.inner.node_info()?;
        Ok(NodeInfo::from(info))
    }

    // --- Paying and receiving Bitcoin --- //

    /// Analyze a Bitcoin or Lightning payment string.
    ///
    /// Returns the routes found (as `AnalyzeResponse`). `payables` holds
    /// outbound payment routes, sorted from most to least recommended; each
    /// `PayableDetails` includes the payable string, method type ("invoice",
    /// "offer", "onchain", or "lnurl-pay"), amount constraints, description,
    /// and expiration. `claimables` holds inbound claim routes (e.g.
    /// LNURL-withdraw); each `ClaimableDetails` includes the claimable string,
    /// claim method, description, and amount constraints.
    ///
    /// Supported encodings:
    /// - BIP 321 URI: `bitcoin:bc1...`
    /// - Lightning URI: `lightning:ln...`
    /// - BOLT 11 invoice: `lnbc1...`
    /// - BOLT 12 offer: `lno1...`
    /// - Onchain bitcoin address: `bc1...`
    /// - Human Bitcoin Address: `₿username@lexe.app`
    /// - Lightning Address: `username@lexe.app`
    /// - LNURL: `lnurl1...` or `lnurlp://domain.com/path`
    /// - Lexe link: `https://lexe.app/pay?to=...` or `lexe:...`
    ///
    /// Within the encodings, the following payment methods are supported:
    /// - BOLT 11 invoice
    /// - BOLT 12 offer
    /// - Bitcoin address
    /// - Lightning Address
    /// - LNURL
    ///
    /// `payable` is the string to analyze.
    #[uniffi::method]
    pub fn analyze(
        &self,
        payable: String,
    ) -> Result<AnalyzeResponse, FfiError> {
        let req = SdkAnalyzeRequest {
            payment_string: payable,
        };
        let resp = self.inner.analyze(req)?;
        Ok(AnalyzeResponse::from(resp))
    }

    /// Pay any string which encodes a Bitcoin or Lightning payment method.
    ///
    /// If multiple payment methods are encoded, the best recommended one is
    /// chosen. For finer control, use `analyze` first, then call
    /// `pay_invoice`, `pay_offer`, etc.
    ///
    /// Supported encodings:
    /// - BIP 321 URI: `bitcoin:bc1...`
    /// - Lightning URI: `lightning:ln...`
    /// - BOLT 11 invoice: `lnbc1...`
    /// - BOLT 12 offer: `lno1...`
    /// - Onchain bitcoin address: `bc1...`
    /// - Human Bitcoin Address: `₿username@lexe.app`
    /// - Lightning Address: `username@lexe.app`
    /// - LNURL: `lnurl1...` or `lnurlp://domain.com/path`
    /// - Lexe link: `https://lexe.app/pay?to=...` or `lexe:...`
    ///
    /// `payable` is the string to pay.
    /// `amount_sats` is required when the payable has no encoded amount. If
    /// both specify an amount, they must match. For LNURL payables, the
    /// amount must be within the receiver's [min_amount, max_amount] range.
    /// `message` is an optional message to the recipient (BOLT12, LNURL).
    /// `personal_note` is an optional personal note (not visible to recipient).
    /// `metadata` is optional opaque JSON text to store with this payment,
    /// returned as-is in `Payment.metadata`. The receiver will not see it. If
    /// provided, it must be at most 4096 bytes.
    /// `fee_limit_sats` is the most this payment may pay in total fees, as
    /// reported in `Payment.fees_sats`. The payment fails if it can't be sent
    /// within this limit. If `None`, Lightning payments limit routing fees to
    /// 100 sats + 1% of the amount, and on-chain payments have no limit.
    ///
    /// Returns the resulting `Payment` once it reaches a terminal state
    /// (completed or failed). Exception: onchain sends return immediately with
    /// the payment still in `Pending` state, since on-chain confirmation takes
    /// ~1 hour.
    #[uniffi::method(default(
        amount_sats = None,
        message = None,
        personal_note = None,
        metadata = None,
        fee_limit_sats = None,
    ))]
    pub fn pay(
        &self,
        payable: String,
        amount_sats: Option<u64>,
        message: Option<String>,
        personal_note: Option<String>,
        metadata: Option<String>,
        fee_limit_sats: Option<u64>,
    ) -> Result<Payment, FfiError> {
        let amount = amount_sats
            .map(SdkAmount::try_from_sats_u64)
            .transpose()
            .map_err(|e| anyhow!("Invalid amount: {e}"))?;
        let metadata = metadata
            .as_deref()
            .map(OpaqueMetadata::parse_optional)
            .transpose()
            .context("Invalid metadata")?
            .flatten();
        let fee_limit = fee_limit_sats
            .map(SdkAmount::try_from_sats_u64)
            .transpose()
            .context("Invalid fee_limit")?;

        let req = SdkPayRequest {
            payable,
            amount,
            message,
            personal_note,
            metadata,
            fee_limit,
        };
        let resp = self.inner.pay(req)?;
        Ok(Payment::from(resp))
    }

    /// Create a BOLT11 invoice.
    /// `expiration_secs` is the optional invoice expiration duration, in
    /// seconds, at most 604,800 (1 week); if `None`, it defaults to 86,400
    /// (1 day).
    /// `amount_sats` is optional; if `None`, the invoice is amountless.
    /// `description` is shown to the payer, if provided.
    /// `description_hash` is a hex-encoded SHA-256 hash (64 chars) to encode
    /// as the invoice's description hash, as required by e.g. LNURL-pay
    /// (LUD-06), Nostr zaps (NIP-57), and x402.
    /// Mutually exclusive with `description`.
    /// `personal_note` is a private note that the payer does not see.
    /// If provided, `personal_note` must be non-empty and at most 200 chars /
    /// 512 UTF-8 bytes.
    /// `partner_pk` is the partner's user_pk for partner-set fees; must be set
    /// in order for the other partner fee fields to take effect.
    /// `partner_prop_fee_ppm` is the partner proportional fee in ppm; must be
    /// set if `partner_pk` is set.
    /// `partner_base_fee_sats` is the partner base fee in satoshis. If this is
    /// set, the invoice `amount_sats` must also be set.
    /// The total partner fee must be at least 0.5% (5000 ppm) and less than 50%
    /// (500,000 ppm) of the payment amount.
    /// `metadata` is optional opaque JSON text to store with this payment,
    /// returned as-is in `Payment.metadata`. The payer will not see it. If
    /// provided, it must be at most 4096 bytes.
    #[uniffi::method(default(
        expiration_secs = None,
        amount_sats = None,
        description = None,
        description_hash = None,
        personal_note = None,
        partner_pk = None,
        partner_prop_fee_ppm = None,
        partner_base_fee_sats = None,
        metadata = None,
    ))]
    pub fn create_invoice(
        &self,
        expiration_secs: Option<u32>,
        amount_sats: Option<u64>,
        description: Option<String>,
        description_hash: Option<String>,
        personal_note: Option<String>,
        partner_pk: Option<String>,
        partner_prop_fee_ppm: Option<i32>,
        partner_base_fee_sats: Option<u64>,
        metadata: Option<String>,
    ) -> Result<CreateInvoiceResponse, FfiError> {
        let amount = amount_sats
            .map(SdkAmount::try_from_sats_u64)
            .transpose()
            .context("Invalid amount")?;

        let description_hash = description_hash
            .as_deref()
            .map(DescriptionHash::from_str)
            .transpose()
            .context("Invalid description_hash")?;

        let partner_pk = partner_pk
            .as_deref()
            .map(UserPk::from_str)
            .transpose()
            .context("Invalid partner_pk")?;

        let partner_prop_fee = partner_prop_fee_ppm
            .map(Ppm::try_from)
            .transpose()
            .context("Invalid partner_prop_fee")?;

        let partner_base_fee = partner_base_fee_sats
            .map(SdkAmount::try_from_sats_u64)
            .transpose()
            .context("Invalid partner_base_fee")?;

        let metadata = metadata
            .as_deref()
            .map(OpaqueMetadata::parse_optional)
            .transpose()
            .context("Invalid metadata")?
            .flatten();

        let req = SdkCreateInvoiceRequest {
            expiration_secs,
            amount,
            description,
            description_hash,
            personal_note,
            partner_pk,
            partner_prop_fee,
            partner_base_fee,
            metadata,
        };
        let resp = self.inner.create_invoice(req)?;
        Ok(CreateInvoiceResponse::from(resp))
    }

    /// Pay a BOLT11 invoice.
    /// `fallback_amount_sats` is required if the invoice is amountless.
    /// `personal_note` is a private note that the receiver does not see.
    /// If provided, `personal_note` must be non-empty and at most 200 chars /
    /// 512 UTF-8 bytes.
    /// `partner_pk` is the partner's user_pk for partner-set fees; must be set
    /// in order for the other partner fee fields to take effect.
    /// `partner_prop_fee_ppm` is the partner proportional fee in ppm.
    /// `partner_base_fee_sats` is the partner base fee in satoshis.
    /// The total partner fee must be at least 0.5% (5000 ppm) and less than 50%
    /// (500,000 ppm) of the payment amount.
    /// `lud12_comment` is a LUD-12 comment the caller already sent when
    /// requesting this invoice over LNURL-pay. It is stored with the payment
    /// as its `message`; nothing is sent to the recipient. If provided, it
    /// must be non-empty and at most 200 chars / 512 UTF-8 bytes.
    /// `metadata` is optional opaque JSON text to store with this payment,
    /// returned as-is in `Payment.metadata`. The receiver will not see it. If
    /// provided, it must be at most 4096 bytes.
    /// `fee_limit_sats` is the most this payment may pay in total fees, as
    /// reported in `Payment.fees_sats`. The payment fails if it can't be sent
    /// within this limit. If `None`, routing fees are limited to 100 sats + 1%
    /// of the amount.
    ///
    /// Returns the resulting `Payment` once it reaches a terminal state
    /// (completed or failed).
    ///
    /// Idempotency: retries with the same invoice payment hash will return
    /// the existing payment, even if it failed.
    #[uniffi::method(default(
        fallback_amount_sats = None,
        personal_note = None,
        partner_pk = None,
        partner_prop_fee_ppm = None,
        partner_base_fee_sats = None,
        lud12_comment = None,
        metadata = None,
        fee_limit_sats = None,
    ))]
    pub fn pay_invoice(
        &self,
        invoice: String,
        fallback_amount_sats: Option<u64>,
        personal_note: Option<String>,
        partner_pk: Option<String>,
        partner_prop_fee_ppm: Option<i32>,
        partner_base_fee_sats: Option<u64>,
        lud12_comment: Option<String>,
        metadata: Option<String>,
        fee_limit_sats: Option<u64>,
    ) -> Result<Payment, FfiError> {
        let invoice =
            SdkInvoice::from_str(&invoice).context("Invalid invoice")?;
        let fallback_amount = fallback_amount_sats
            .map(SdkAmount::try_from_sats_u64)
            .transpose()
            .context("Invalid fallback amount")?;

        let partner_pk = partner_pk
            .as_deref()
            .map(UserPk::from_str)
            .transpose()
            .context("Invalid partner_pk")?;

        let partner_prop_fee = partner_prop_fee_ppm
            .map(Ppm::try_from)
            .transpose()
            .context("Invalid partner_prop_fee")?;

        let partner_base_fee = partner_base_fee_sats
            .map(SdkAmount::try_from_sats_u64)
            .transpose()
            .context("Invalid partner_base_fee")?;

        let metadata = metadata
            .as_deref()
            .map(OpaqueMetadata::parse_optional)
            .transpose()
            .context("Invalid metadata")?
            .flatten();

        let fee_limit = fee_limit_sats
            .map(SdkAmount::try_from_sats_u64)
            .transpose()
            .context("Invalid fee_limit")?;

        let req = SdkPayInvoiceRequest {
            invoice,
            fallback_amount,
            lud12_comment,
            personal_note,
            partner_pk,
            partner_prop_fee,
            partner_base_fee,
            metadata,
            fee_limit,
        };
        let resp = self.inner.pay_invoice(req)?;
        Ok(Payment::from(resp))
    }

    /// Create a BOLT 12 offer to receive Lightning payments.
    ///
    /// Unlike invoices, offers are reusable: multiple payments can be made to
    /// it, including from multiple payers.
    ///
    /// `description` is shown to the sender when they scan the offer. If
    /// provided, it must be non-empty and no longer than 200 chars / 512
    /// UTF-8 bytes.
    /// `min_amount_sats` is an optional minimum payment size.
    /// `expiration_secs` is an optional expiration time in seconds from now.
    #[uniffi::method(default(
        description = None,
        min_amount_sats = None,
        expiration_secs = None,
    ))]
    pub fn create_offer(
        &self,
        description: Option<String>,
        min_amount_sats: Option<u64>,
        expiration_secs: Option<u32>,
    ) -> Result<CreateOfferResponse, FfiError> {
        let min_amount = min_amount_sats
            .map(SdkAmount::try_from_sats_u64)
            .transpose()
            .context("Invalid min_amount")?;

        let req = SdkCreateOfferRequest {
            description,
            min_amount,
            expiration_secs,
        };
        let resp = self.inner.create_offer(req)?;
        Ok(CreateOfferResponse::from(resp))
    }

    /// Pay a BOLT 12 offer over Lightning.
    ///
    /// `offer` is the BOLT 12 offer string to pay.
    /// `amount_sats` is the amount to pay in satoshis.
    /// `message` is a note visible to the receiver. If provided, it must
    /// be non-empty and no longer than 200 chars / 512 UTF-8 bytes.
    /// `personal_note` is a private note that the receiver does not see. If
    /// provided, it must be non-empty and no longer than 200 chars / 512 UTF-8
    /// bytes.
    /// `metadata` is optional opaque JSON text to store with this payment,
    /// returned as-is in `Payment.metadata`. The receiver will not see it. If
    /// provided, it must be at most 4096 bytes.
    /// `fee_limit_sats` is the most this payment may pay in total fees, as
    /// reported in `Payment.fees_sats`. The payment fails if it can't be sent
    /// within this limit. If `None`, routing fees are limited to 100 sats + 1%
    /// of the amount.
    ///
    /// Returns the resulting `Payment` once it reaches a terminal state
    /// (completed or failed).
    ///
    /// Idempotency: retries with the same `client_payment_id` will return the
    /// existing payment, even if it failed.
    #[uniffi::method(default(
        message = None,
        personal_note = None,
        client_payment_id = None,
        metadata = None,
        fee_limit_sats = None,
    ))]
    pub fn pay_offer(
        &self,
        offer: String,
        amount_sats: u64,
        message: Option<String>,
        personal_note: Option<String>,
        client_payment_id: Option<Arc<ClientPaymentId>>,
        metadata: Option<String>,
        fee_limit_sats: Option<u64>,
    ) -> Result<Payment, FfiError> {
        let offer = SdkOffer::from_str(&offer).context("Invalid offer")?;
        let amount = SdkAmount::try_from_sats_u64(amount_sats)
            .context("Invalid amount")?;

        let client_payment_id = client_payment_id.map(|id| id.inner);

        let metadata = metadata
            .as_deref()
            .map(OpaqueMetadata::parse_optional)
            .transpose()
            .context("Invalid metadata")?
            .flatten();

        let fee_limit = fee_limit_sats
            .map(SdkAmount::try_from_sats_u64)
            .transpose()
            .context("Invalid fee_limit")?;

        let req = SdkPayOfferRequest {
            offer,
            amount,
            client_payment_id,
            message,
            personal_note,
            metadata,
            fee_limit,
        };
        let resp = self.inner.pay_offer(req)?;
        Ok(Payment::from(resp))
    }

    /// Get an unused Bitcoin address which can be used to receive on-chain
    /// funds.
    ///
    /// Returns an address with no payments to it as of the node's latest sync.
    /// Repeated calls return the same address until a payment is detected, so
    /// the address may have been previously issued to a different caller.
    /// Sending to it thus carries a small chance of address reuse.
    ///
    /// The upside, however, is that the node can afford to sync and check for
    /// payments to this address indefinitely. This method is thus suitable for
    /// peer-to-peer payments or as a possibly-reused deposit address.
    pub fn get_next_unused_address(
        &self,
    ) -> Result<GetNextUnusedAddressResponse, FfiError> {
        let resp = self.inner.get_next_unused_address()?;
        Ok(GetNextUnusedAddressResponse::from(resp))
    }

    /// Get an exclusive Bitcoin address which can be used to receive on-chain
    /// funds.
    ///
    /// Every call returns a new address which has never been issued before, to
    /// this or any other client of this wallet, and never will be again. A
    /// payment to it can thus be attributed to exactly one caller, which suits
    /// per-invoice receives, e.g. a payment gateway issuing one address per
    /// invoice, or a service giving each customer their own deposit address.
    ///
    /// The node does not watch exclusive addresses for incoming payments. Funds
    /// sent to one are detected only when you call `check_address`, so poll it
    /// for as long as you still expect a payment.
    ///
    /// If you only want to avoid address reuse, or to receive a one-off
    /// payment, use `get_next_unused_address` instead. It rotates after each
    /// payment, and the node watches it indefinitely.
    pub fn get_exclusive_address(
        &self,
    ) -> Result<GetExclusiveAddressResponse, FfiError> {
        let resp = self.inner.get_exclusive_address()?;
        Ok(GetExclusiveAddressResponse::from(resp))
    }

    /// Check an address from `get_exclusive_address` for new payments, which
    /// the node does not otherwise detect. Records any payments to the
    /// address, then returns those that are unconfirmed, or confirmed at or
    /// after the previous check's block height (on the first check, all of
    /// them). A payment can thus be returned more than once.
    pub fn check_address(
        &self,
        address: String,
    ) -> Result<CheckAddressResponse, FfiError> {
        let address =
            SdkAddress::from_str(&address).context("Invalid address")?;
        let resp = self.inner.check_address(address)?;
        Ok(CheckAddressResponse::from(resp))
    }

    /// Send Bitcoin on-chain to the given address.
    ///
    /// `address` is the Bitcoin address to send to.
    /// `amount_sats` is the amount to send in satoshis.
    /// `priority` is how quickly the transaction should confirm; a higher
    /// priority pays a higher on-chain fee. Defaults to `Normal`.
    /// `personal_note` is a private note that the receiver does not see. If
    /// provided, it must be non-empty and no longer than 200 chars / 512 UTF-8
    /// bytes.
    /// `metadata` is optional opaque JSON text to store with this payment,
    /// returned as-is in `Payment.metadata`. The receiver will not see it. If
    /// provided, it must be at most 4096 bytes.
    /// `fee_limit_sats` is the most this payment may pay in on-chain fees. The
    /// send fails if the fee at the chosen `priority` exceeds this limit. If
    /// `None`, there is no limit.
    ///
    /// Returns the resulting `Payment` without waiting for confirmations.
    /// On-chain sends finalize after 6 confirmations (~1 hour).
    ///
    /// `client_payment_id` is an optional client-generated ID that also serves
    /// as an idempotency key.
    /// Use a fresh ID for each new payment. Reuse the same ID for retries.
    /// If `None`, each `pay_onchain` will generate a random ID. Separate calls
    /// will not be idempotent.
    ///
    /// Idempotency: retries with the same `client_payment_id` will return the
    /// existing payment, even if it failed.
    #[uniffi::method(default(
        priority = None,
        client_payment_id = None,
        personal_note = None,
        metadata = None,
        fee_limit_sats = None,
    ))]
    pub fn pay_onchain(
        &self,
        address: String,
        amount_sats: u64,
        priority: Option<ConfirmationPriority>,
        client_payment_id: Option<Arc<ClientPaymentId>>,
        personal_note: Option<String>,
        metadata: Option<String>,
        fee_limit_sats: Option<u64>,
    ) -> Result<Payment, FfiError> {
        let address =
            SdkAddress::from_str(&address).context("Invalid address")?;
        let amount = SdkAmount::try_from_sats_u64(amount_sats)
            .context("Invalid amount")?;

        let client_payment_id = client_payment_id.map(|id| id.inner);

        let metadata = metadata
            .as_deref()
            .map(OpaqueMetadata::parse_optional)
            .transpose()
            .context("Invalid metadata")?
            .flatten();

        let fee_limit = fee_limit_sats
            .map(SdkAmount::try_from_sats_u64)
            .transpose()
            .context("Invalid fee_limit")?;

        let req = SdkPayOnchainRequest {
            address,
            amount,
            priority: priority.map(SdkConfirmationPriority::from),
            client_payment_id,
            personal_note,
            metadata,
            fee_limit,
        };
        let resp = self.inner.pay_onchain(req)?;
        Ok(Payment::from(resp))
    }

    /// Preflight an on-chain send: validate the address and amount and
    /// estimate the fee at every priority, without sending.
    ///
    /// `address` is the Bitcoin address to send to.
    /// `amount_sats` is the amount to send in satoshis.
    /// `client_payment_id` is the ID the send will use, if known. A preflight
    /// for an ID that was already sent is rejected.
    /// `fee_limit_sats` is the fee limit the send will use, if any. The
    /// preflight fails if the normal or background fee exceeds it.
    ///
    /// Send via `pay_onchain` with the chosen priority.
    #[uniffi::method(default(
        client_payment_id = None,
        fee_limit_sats = None,
    ))]
    pub fn pay_onchain_preflight(
        &self,
        address: String,
        amount_sats: u64,
        client_payment_id: Option<Arc<ClientPaymentId>>,
        fee_limit_sats: Option<u64>,
    ) -> Result<PayOnchainPreflightResponse, FfiError> {
        let address =
            SdkAddress::from_str(&address).context("Invalid address")?;
        let amount = SdkAmount::try_from_sats_u64(amount_sats)
            .context("Invalid amount")?;

        let client_payment_id = client_payment_id.map(|id| id.inner);

        let fee_limit = fee_limit_sats
            .map(SdkAmount::try_from_sats_u64)
            .transpose()
            .context("Invalid fee_limit")?;

        let req = SdkPayOnchainPreflightRequest {
            address,
            amount,
            client_payment_id,
            fee_limit,
        };
        let resp = self.inner.pay_onchain_preflight(req)?;
        Ok(PayOnchainPreflightResponse::from(resp))
    }

    /// Pay an LNURL via the `payRequest` flow.
    ///
    /// Use `analyze` to get the associated LNURL pay request, which contains
    /// information on amount constraints, message limits, and more.
    ///
    /// `lnurl` is the LNURL string to pay to.
    /// `amount_sats` is the amount to pay in satoshis. If the LNURL endpoint
    /// specifies a minimum or maximum amount, this value must satisfy those
    /// limits.
    /// `message` is a note visible to the recipient. It is only sent if the
    /// LNURL endpoint supports it, and is truncated to the endpoint's length
    /// limit if needed.
    /// `personal_note` is a private note that the receiver does not see. If
    /// provided, it must be non-empty and no longer than 200 chars / 512 UTF-8
    /// bytes.
    /// `partner_pk` is the partner's user_pk for partner-set fees; must be set
    /// in order for the other partner fee fields to take effect.
    /// `partner_prop_fee_ppm` is the partner proportional fee in ppm.
    /// `partner_base_fee_sats` is the partner base fee in satoshis.
    /// The total partner fee must be at least 0.5% (5000 ppm) and less than 50%
    /// (500,000 ppm) of the payment amount.
    /// `metadata` is optional opaque JSON text to store with this payment,
    /// returned as-is in `Payment.metadata`. The receiver will not see it. If
    /// provided, it must be at most 4096 bytes.
    /// `fee_limit_sats` is the most this payment may pay in total fees, as
    /// reported in `Payment.fees_sats`. The payment fails if it can't be sent
    /// within this limit. If `None`, routing fees are limited to 100 sats + 1%
    /// of the amount.
    ///
    /// Returns the resulting `Payment` once it reaches a terminal state
    /// (completed or failed).
    ///
    /// `pay_lnurl` is not currently idempotent. Each call will fetch and pay a
    /// different invoice.
    #[uniffi::method(default(
        message = None,
        personal_note = None,
        partner_pk = None,
        partner_prop_fee_ppm = None,
        partner_base_fee_sats = None,
        metadata = None,
        fee_limit_sats = None,
    ))]
    pub fn pay_lnurl(
        &self,
        lnurl: String,
        amount_sats: u64,
        message: Option<String>,
        personal_note: Option<String>,
        partner_pk: Option<String>,
        partner_prop_fee_ppm: Option<i32>,
        partner_base_fee_sats: Option<u64>,
        metadata: Option<String>,
        fee_limit_sats: Option<u64>,
    ) -> Result<Payment, FfiError> {
        let amount = SdkAmount::try_from_sats_u64(amount_sats)
            .context("Invalid amount")?;

        let partner_pk = partner_pk
            .as_deref()
            .map(UserPk::from_str)
            .transpose()
            .context("Invalid partner_pk")?;

        let partner_prop_fee = partner_prop_fee_ppm
            .map(Ppm::try_from)
            .transpose()
            .context("Invalid partner_prop_fee")?;

        let partner_base_fee = partner_base_fee_sats
            .map(SdkAmount::try_from_sats_u64)
            .transpose()
            .context("Invalid partner_base_fee")?;

        let metadata = metadata
            .as_deref()
            .map(OpaqueMetadata::parse_optional)
            .transpose()
            .context("Invalid metadata")?
            .flatten();

        let fee_limit = fee_limit_sats
            .map(SdkAmount::try_from_sats_u64)
            .transpose()
            .context("Invalid fee_limit")?;

        let req = SdkPayLnurlRequest {
            lnurl: Some(lnurl),
            pay_request: None,
            amount,
            message,
            personal_note,
            partner_pk,
            partner_prop_fee,
            partner_base_fee,
            metadata,
            fee_limit,
        };
        let resp = self.inner.pay_lnurl(req)?;
        Ok(Payment::from(resp))
    }

    /// Withdraw an LNURL via the `withdrawRequest` flow.
    ///
    /// Use `analyze` to get the associated LNURL withdraw request, which
    /// contains information on amount constraints, default description,
    /// and more.
    ///
    /// `lnurl` is the LNURL string to withdraw from.
    /// `amount_sats` is the amount to withdraw in satoshis. It must satisfy the
    /// minimum and maximum limits set by the LNURL endpoint. If `None`, the
    /// maximum amount is withdrawn.
    /// `description` is encoded into the withdrawal invoice and visible to the
    /// LNURL endpoint. If `None`, the description specified by the LNURL
    /// endpoint (if any) is used.
    /// `personal_note` is a private note that the LNURL endpoint does not see.
    /// If provided, it must be non-empty and no longer than 200 chars / 512
    /// UTF-8 bytes.
    /// `metadata` is optional opaque JSON text to store with this withdrawal,
    /// returned as-is in `Payment.metadata`. The LNURL endpoint will not see
    /// it. If provided, it must be at most 4096 bytes.
    ///
    /// Returns the resulting `Payment` once the withdrawal reaches a terminal
    /// state (completed or failed).
    #[uniffi::method(default(
        amount_sats = None,
        description = None,
        personal_note = None,
        metadata = None,
    ))]
    pub fn withdraw_lnurl(
        &self,
        lnurl: String,
        amount_sats: Option<u64>,
        description: Option<String>,
        personal_note: Option<String>,
        metadata: Option<String>,
    ) -> Result<Payment, FfiError> {
        let amount = amount_sats
            .map(SdkAmount::try_from_sats_u64)
            .transpose()
            .context("Invalid amount")?;

        let metadata = metadata
            .as_deref()
            .map(OpaqueMetadata::parse_optional)
            .transpose()
            .context("Invalid metadata")?
            .flatten();

        let req = SdkWithdrawLnurlRequest {
            lnurl: Some(lnurl),
            withdraw_request: None,
            amount,
            description,
            personal_note,
            metadata,
        };
        let resp = self.inner.withdraw_lnurl(req)?;
        Ok(Payment::from(resp))
    }

    /// Buy Bitcoin with Cash App.
    ///
    /// Given `amount_sats` of Bitcoin that the user wants to buy, returns a
    /// `CashAppBuyResponse` with a Cash App URL that you can redirect your
    /// user to complete the purchase. Cash App buys are instant and land
    /// directly into Lexe wallet.
    ///
    /// For the smoothest user experience, you should encourage your user to
    /// open this URL on a device where Cash App is already set up.
    ///
    /// `amount_sats` must be at least 5000.
    pub fn buy_with_cash_app(
        &self,
        amount_sats: u64,
    ) -> Result<CashAppBuyResponse, FfiError> {
        let amount = SdkAmount::try_from_sats_u64(amount_sats)
            .context("Invalid amount")?;
        let req = SdkCashAppBuyRequest { amount };

        let resp = self.inner.buy_with_cash_app(req)?;

        Ok(CashAppBuyResponse::from(resp))
    }

    /// Get the user's Human Bitcoin Address.
    ///
    /// The Human Bitcoin Address (BIP 353), e.g. `₿username@lexe.app`, is a
    /// human-readable address which others can pay to send Bitcoin to this
    /// wallet. It also works as a Lightning Address (`username@lexe.app`) for
    /// senders which support LNURL but not BIP 353.
    pub fn get_human_bitcoin_address(
        &self,
    ) -> Result<GetHumanBitcoinAddressResponse, FfiError> {
        let resp = self.inner.get_human_bitcoin_address()?;
        Ok(GetHumanBitcoinAddressResponse::from(resp))
    }

    /// Claim or update the user's custom Human Bitcoin Address.
    ///
    /// Sets this wallet's Human Bitcoin Address to `₿{username}@lexe.app`
    /// and its Lightning Address to `{username}@lexe.app`. Usernames must
    /// be 6 to 24 characters of lowercase alphanumerics and hyphens, and
    /// must not start with, end with, or contain consecutive hyphens.
    ///
    /// Claiming requires a total wallet balance of at least 10000 sats. Once
    /// claimed, the username can be changed for 24 hours, then is frozen
    /// for 90 days.
    pub fn update_human_bitcoin_address(
        &self,
        username: String,
    ) -> Result<GetHumanBitcoinAddressResponse, FfiError> {
        let resp = self.inner.update_human_bitcoin_address(&username)?;
        Ok(GetHumanBitcoinAddressResponse::from(resp))
    }

    /// Create a payer proof for a completed outbound offer payment.
    ///
    /// The returned proof (`lnp1...`) proves to any third party that the
    /// offer's invoice was paid. `proof_note` is an optional note bound to the
    /// proof, readable by anyone the proof is shown to. If provided, it must be
    /// non-empty and no longer than 200 chars / 512 UTF-8 bytes.
    #[uniffi::method(default(disclosures = None, proof_note = None))]
    pub fn create_payer_proof(
        &self,
        index: String,
        disclosures: Option<PayerProofDisclosures>,
        proof_note: Option<String>,
    ) -> Result<CreatePayerProofResponse, FfiError> {
        let index = SdkPaymentCreatedIndex::from_str(&index)?;
        let req = SdkCreatePayerProofRequest {
            index,
            disclosures: disclosures
                .map(SdkPayerProofDisclosures::from)
                .unwrap_or_default(),
            proof_note,
        };
        let resp = self.inner.create_payer_proof(req)?;
        Ok(CreatePayerProofResponse::from(resp))
    }

    // --- Payment information and management --- //

    /// Sync payments from the user node to the local payments cache.
    ///
    /// Requires a wallet created with `fresh`, `load`, or `load_or_fresh`.
    /// Returns an error if local persistence is disabled for this wallet.
    pub fn sync_payments(&self) -> Result<PaymentSyncSummary, FfiError> {
        let summary = self.inner.sync_payments()?;
        Ok(PaymentSyncSummary::from(summary))
    }

    /// List payments from local storage with cursor-based pagination.
    ///
    /// Defaults to descending order (newest first) with a limit of 100.
    ///
    /// To continue paginating, set `after` to the `next_index` from the
    /// previous response. `after` is an *exclusive* index.
    ///
    /// If needed, use `sync_payments` to fetch the latest data from the
    /// node before calling this method.
    ///
    /// Requires a wallet created with `fresh`, `load`, or `load_or_fresh`.
    /// Returns an error if local persistence is disabled for this wallet.
    #[uniffi::method(default(order = None, limit = None, after = None))]
    pub fn list_payments(
        &self,
        filter: PaymentFilter,
        order: Option<Order>,
        limit: Option<u32>,
        after: Option<String>,
    ) -> Result<ListPaymentsResponse, FfiError> {
        let filter_rs = filter.to_rs();
        let order_rs = order.map(|o| o.to_rs());
        let limit_rs = limit.map(|l| l as usize);
        let after_rs = after
            .map(|s| SdkPaymentCreatedIndex::from_str(&s))
            .transpose()?;
        let resp = self.inner.list_payments(
            &filter_rs,
            order_rs,
            limit_rs,
            after_rs.as_ref(),
        )?;

        Ok(ListPaymentsResponse {
            payments: resp.payments.into_iter().map(Payment::from).collect(),
            next_index: resp.next_index.map(|idx| idx.to_string()),
        })
    }

    /// Clear all locally cached payment data for this wallet.
    ///
    /// Clears the local payment cache only. Remote data on the node is not
    /// affected. Call `sync_payments` to re-populate.
    ///
    /// Requires a wallet created with `fresh`, `load`, or `load_or_fresh`.
    /// Returns an error if local persistence is disabled for this wallet.
    pub fn clear_payments(&self) -> Result<(), FfiError> {
        self.inner.clear_payments()?;
        Ok(())
    }

    /// Wait for a payment to reach a terminal state (completed or failed)
    /// and return the payment information.
    ///
    /// Blocks until the payment finalizes or the timeout is reached.
    /// A `None` timeout waits indefinitely.
    #[uniffi::method(default(timeout_secs = None))]
    pub fn wait_for_payment(
        &self,
        index: String,
        timeout_secs: Option<u32>,
    ) -> Result<Payment, FfiError> {
        let index = SdkPaymentCreatedIndex::from_str(&index)?;
        let timeout =
            timeout_secs.map(|secs| Duration::from_secs(u64::from(secs)));
        let payment = self.inner.wait_for_payment(index, timeout)?;
        Ok(Payment::from(payment))
    }

    /// Waits until we observe a payment updated later than `start_index`, then
    /// returns the payment. Useful for tailing payment updates one-by-one.
    ///
    /// - Handling should be idempotent. The same payment may be returned
    ///   multiple times due to receiving repeated updates.
    /// - If your application fails to handle a payment update, resuming from
    ///   the `start_index` that yielded the failed update will *eventually*
    ///   yield the same payment.
    ///
    /// Pass the previous response's `next_start_index` as the next
    /// `start_index` to keep tailing. If `start_index` is `None`, waits for
    /// the next update unseen by either the wallet DB (if persistence
    /// enabled) or the user node (if persistence disabled). A `None` timeout
    /// waits indefinitely.
    ///
    /// If persistence is enabled, this will sync the local database.
    // Explicitly omit a `start_index` default: correct tailing means passing
    // the previous response's `next_start_index`, so `None` should be rare.
    #[uniffi::method(default(timeout_secs = None))]
    pub fn wait_for_next_payment(
        &self,
        start_index: Option<String>,
        timeout_secs: Option<u32>,
    ) -> Result<WaitForNextPaymentResponse, FfiError> {
        let start_index = start_index
            .map(|s| SdkPaymentUpdatedIndex::from_str(&s))
            .transpose()?;
        let timeout =
            timeout_secs.map(|secs| Duration::from_secs(u64::from(secs)));
        let req = SdkWaitForNextPaymentRequest {
            start_index,
            timeout,
        };
        let resp = self.inner.wait_for_next_payment(req)?;
        Ok(WaitForNextPaymentResponse::from(resp))
    }

    /// Get a payment by its `index` string.
    pub fn get_payment(
        &self,
        index: String,
    ) -> Result<Option<Payment>, FfiError> {
        let index = SdkPaymentCreatedIndex::from_str(&index)?;
        let req = SdkGetPaymentRequest { index };
        let resp = self.inner.get_payment(req)?;
        Ok(resp.payment.map(Payment::from))
    }

    /// Get a payment by its `id` string.
    ///
    /// The id is the part of the payment's `index` (or updated index) after
    /// the `-`, e.g. `ln_<payment_hash>` for a BOLT 11 invoice payment or
    /// `fs_<client_payment_id>` for a BOLT 12 offer send.
    pub fn get_payment_by_id(
        &self,
        id: String,
    ) -> Result<Option<Payment>, FfiError> {
        let id = SdkPaymentId::from_str(&id)?;
        let req = SdkGetPaymentByIdRequest { id };
        let resp = self.inner.get_payment_by_id(req)?;
        Ok(resp.payment.map(Payment::from))
    }

    /// Get a batch of payments in ascending `updated_at` order, starting
    /// from a given `updated_at` index.
    ///
    /// `start_index` is the cursor at which the results should start,
    /// exclusive. If `None`, starts from the oldest-updated payment,
    /// inclusive. `limit` caps the number of payments returned; if `None`,
    /// there is no limit, though wallets without persistence are capped at
    /// 100.
    #[uniffi::method(default(start_index = None, limit = None))]
    pub fn get_updated_payments(
        &self,
        start_index: Option<String>,
        limit: Option<u32>,
    ) -> Result<GetUpdatedPaymentsResponse, FfiError> {
        let start_index = start_index
            .map(|s| SdkPaymentUpdatedIndex::from_str(&s))
            .transpose()?;
        let limit = limit
            .map(usize::try_from)
            .transpose()
            .context("Limit does not fit in a usize on this platform")?;
        let req = SdkGetUpdatedPaymentsRequest { start_index, limit };
        let resp = self.inner.get_updated_payments(req)?;
        Ok(GetUpdatedPaymentsResponse::from(resp))
    }

    /// Update a payment's personal note.
    /// Call `sync_payments` first so the payment exists locally.
    /// If `personal_note` is `Some`, it must be non-empty and at most 200 chars
    /// / 512 UTF-8 bytes.
    pub fn update_personal_note(
        &self,
        index: String,
        personal_note: Option<String>,
    ) -> Result<(), FfiError> {
        let index = SdkPaymentCreatedIndex::from_str(&index)?;
        let req = UpdatePersonalNoteRequest {
            index,
            personal_note,
        };
        self.inner.update_personal_note(req)?;
        Ok(())
    }

    /// Cancel an inbound invoice payment. Idempotent.
    pub fn cancel_payment(&self, index: String) -> Result<(), FfiError> {
        let index = SdkPaymentCreatedIndex::from_str(&index)?;
        let req = SdkCancelPaymentRequest { index };
        self.inner.cancel_payment(req)?;
        Ok(())
    }

    // --- Channel management --- //

    /// List this node's Lightning channels.
    ///
    /// All of this node's Lightning channels are connected to the Lexe LSP.
    pub fn list_channels(&self) -> Result<Vec<ChannelDetails>, FfiError> {
        let resp = self.inner.list_channels()?;
        let channels = resp
            .channels
            .into_iter()
            .map(ChannelDetails::from)
            .collect();
        Ok(channels)
    }

    /// Open a Lightning channel from this node to Lexe's LSP.
    ///
    /// `value_sats` is the channel capacity in satoshis. `user_channel_id` is
    /// an optional idempotency key, serialized as a 32-character hex string (16
    /// bytes); retrying with the same id won't open a duplicate channel. A
    /// random id is generated if `None`.
    #[uniffi::method(default(user_channel_id = None))]
    pub fn open_channel(
        &self,
        value_sats: u64,
        user_channel_id: Option<String>,
    ) -> Result<OpenChannelResponse, FfiError> {
        let value = SdkAmount::try_from_sats_u64(value_sats)
            .context("Invalid value")?;
        let user_channel_id = user_channel_id
            .map(|s| SdkUserChannelId::from_str(&s))
            .transpose()
            .context("Invalid user_channel_id")?;
        let req = SdkOpenChannelRequest {
            value,
            user_channel_id,
        };
        let resp = self.inner.open_channel(req)?;
        Ok(OpenChannelResponse::from(resp))
    }

    /// Close a Lightning channel.
    ///
    /// `channel_id` is the id of the channel to close, serialized as a
    /// 64-character hex string (32 bytes).
    pub fn close_channel(&self, channel_id: String) -> Result<(), FfiError> {
        let channel_id = SdkChannelId::from_str(&channel_id)
            .context("Invalid channel_id")?;
        let req = SdkCloseChannelRequest { channel_id };
        self.inner.close_channel(req)?;
        Ok(())
    }

    // --- Client credentials management --- //

    /// Get info about the credentials associated with this
    /// `BlockingLexeWallet`.
    ///
    /// Includes granted scopes and permissions, expiration, etc.
    pub fn client_info(&self) -> Result<GetClientInfoResponse, FfiError> {
        let resp = self.inner.client_info()?;
        Ok(GetClientInfoResponse::from(resp))
    }

    /// List the clients authorized to control this node, keyed by each
    /// client's hex-encoded public key.
    ///
    /// Revoked and expired clients are not included.
    pub fn list_clients(
        &self,
    ) -> Result<HashMap<String, ClientInfo>, FfiError> {
        let resp = self.inner.list_clients()?;
        let clients = resp
            .clients
            .into_iter()
            .map(|(pk, info)| (pk.to_string(), ClientInfo::from(info)))
            .collect();
        Ok(clients)
    }

    /// Create a new client authorized to control this node, returning its
    /// public key and credentials.
    ///
    /// `scopes` is the set of permission scopes to grant. `permissions` adds
    /// explicit permission ids beyond those scopes, but permission ids are
    /// unstable and may be renamed, so prefer `scopes`. At least one scope or
    /// permission is required.
    ///
    /// `expires_at_ms` is the client's expiration (milliseconds since the UNIX
    /// epoch); `None` means the client never expires. Use carefully! `label`
    /// is an optional label of at most 64 UTF-8 bytes.
    ///
    /// `budget_limit` is the client's spending limit, including fees,
    /// denominated in `budget_currency`, as a decimal string. `budget_currency`
    /// is `"sats"`, or an uppercase ISO 4217 code like `"USD"`. `None` for both
    /// means the client can spend without limit.
    ///
    /// `budget_reset_interval` is how often the limit resets, at the start of
    /// the next day, week, month, or year; `None` means the limit applies to
    /// the client's total spending. `budget_interval_count` is the number of
    /// days, weeks, months, or years between resets (default 1), and
    /// `budget_utc_offset_mins` is the timezone the resets are computed in, as
    /// a UTC offset in minutes (default: this machine's).
    // Explicitly omit default expiration to force opting into no expiration
    #[allow(clippy::too_many_arguments)]
    #[uniffi::method(default(
        label = None,
        permissions = None,
        budget_limit = None,
        budget_currency = None,
        budget_reset_interval = None,
        budget_interval_count = None,
        budget_utc_offset_mins = None,
    ))]
    pub fn create_client(
        &self,
        scopes: Vec<Scope>,
        expires_at_ms: Option<u64>,
        label: Option<String>,
        permissions: Option<Vec<String>>,
        budget_limit: Option<String>,
        budget_currency: Option<String>,
        budget_reset_interval: Option<BudgetResetInterval>,
        budget_interval_count: Option<u8>,
        budget_utc_offset_mins: Option<i32>,
    ) -> Result<CreateClientResponse, FfiError> {
        let scopes = scopes
            .into_iter()
            .map(SdkScope::from)
            .collect::<BTreeSet<_>>();
        let expires_at = expires_at_ms
            .map(TimestampMs::from_millis)
            .transpose()
            .context("expires_at_ms is too large")?;
        let budget = BudgetArgs {
            limit: budget_limit,
            currency: budget_currency,
            reset_interval: budget_reset_interval,
            interval_count: budget_interval_count,
            utc_offset_mins: budget_utc_offset_mins,
        }
        .budget()?;
        let req = SdkCreateClientRequest {
            expires_at,
            label,
            scopes,
            permissions: permissions.unwrap_or_default(),
            budget,
        };
        let resp = self.inner.create_client(req)?;
        Ok(CreateClientResponse::from(resp))
    }

    /// Update a client's label, expiration, scopes, permissions, or budget.
    ///
    /// Set `clear_label` to remove an existing label (conflicts with `label`).
    /// Set `clear_expiration` to remove an existing expiration (conflicts with
    /// `expires_at_ms`). Use carefully!
    ///
    /// If either `scopes` or `permissions` is provided, together they replace
    /// the client's complete grant; an omitted set is treated as empty. The
    /// resulting grant must contain at least one scope or permission.
    /// Permission ids are unstable and may be renamed; prefer `scopes`.
    ///
    /// The `budget_*` params are as in `create_client`; omitted ones are left
    /// unchanged. Changing the limit keeps the client's existing reset
    /// schedule, if any, and a limit can't switch between different fiat
    /// currencies. Set `clear_budget` to remove the limit and any reset
    /// schedule (conflicts with every `budget_*` param). Set
    /// `clear_budget_reset` to stop the limit from resetting (conflicts with
    /// `budget_reset_interval`).
    #[allow(clippy::too_many_arguments)]
    #[uniffi::method(default(
        label = None,
        clear_label = false,
        expires_at_ms = None,
        clear_expiration = false,
        scopes = None,
        permissions = None,
        budget_limit = None,
        budget_currency = None,
        budget_reset_interval = None,
        budget_interval_count = None,
        budget_utc_offset_mins = None,
        clear_budget = false,
        clear_budget_reset = false,
    ))]
    pub fn update_client(
        &self,
        client_pk: String,
        label: Option<String>,
        clear_label: bool,
        expires_at_ms: Option<u64>,
        clear_expiration: bool,
        scopes: Option<Vec<Scope>>,
        permissions: Option<Vec<String>>,
        budget_limit: Option<String>,
        budget_currency: Option<String>,
        budget_reset_interval: Option<BudgetResetInterval>,
        budget_interval_count: Option<u8>,
        budget_utc_offset_mins: Option<i32>,
        clear_budget: bool,
        clear_budget_reset: bool,
    ) -> Result<ClientInfo, FfiError> {
        let client_pk = ed25519::PublicKey::from_str(&client_pk)
            .context("Invalid client_pk")?;
        let expires_at = expires_at_ms
            .map(TimestampMs::from_millis)
            .transpose()
            .context("expires_at_ms is too large")?;
        let scopes = scopes.map(|scopes| {
            scopes
                .into_iter()
                .map(SdkScope::from)
                .collect::<BTreeSet<_>>()
        });
        let permissions = permissions.map(|permissions| {
            permissions.into_iter().collect::<BTreeSet<_>>()
        });

        let budget = BudgetArgs {
            limit: budget_limit,
            currency: budget_currency,
            reset_interval: budget_reset_interval,
            interval_count: budget_interval_count,
            utc_offset_mins: budget_utc_offset_mins,
        };
        let req = SdkUpdateClientRequest::new(
            client_pk,
            label,
            clear_label,
            expires_at,
            clear_expiration,
            budget.limit()?,
            clear_budget,
            budget.reset()?,
            clear_budget_reset,
            scopes,
            permissions,
        )?;
        let resp = self.inner.update_client(req)?;
        Ok(ClientInfo::from(resp.client))
    }

    /// Permanently revoke a client, making its credentials invalid for
    /// authentication. This cannot be undone.
    pub fn revoke_client(
        &self,
        client_pk: String,
    ) -> Result<ClientInfo, FfiError> {
        let client_pk = ed25519::PublicKey::from_str(&client_pk)
            .context("Invalid client_pk")?;
        let req = SdkRevokeClientRequest { client_pk };
        let resp = self.inner.revoke_client(req)?;
        Ok(ClientInfo::from(resp.client))
    }

    // --- User settings --- //

    /// Get the node's [`UserSettings`].
    pub fn get_user_settings(&self) -> Result<UserSettings, FfiError> {
        let resp = self.inner.get_user_settings()?;
        Ok(UserSettings::from(resp))
    }

    /// Update the node's [`UserSettings`], returning the updated settings.
    /// Omitted settings are unchanged.
    ///
    /// Set `clear_auto_withdraw_destination` to remove the destination
    /// (conflicts with `auto_withdraw_destination`). Set
    /// `clear_auto_withdraw_threshold` to remove the threshold (conflicts with
    /// `auto_withdraw_threshold_sats`). Set `auto_withdraw_paused` to pause
    /// (`true`) or resume (`false`) auto-withdrawals. Setting
    /// `auto_withdraw_destination` or `auto_withdraw_threshold_sats`, or
    /// resuming, requires the `close_channel` and `pay_onchain` permissions,
    /// and a client with no spending limit.
    #[uniffi::method(default(
        auto_withdraw_destination = None,
        clear_auto_withdraw_destination = false,
        auto_withdraw_threshold_sats = None,
        clear_auto_withdraw_threshold = false,
        preferred_fiat_currency = None,
        auto_withdraw_paused = None,
    ))]
    pub fn update_user_settings(
        &self,
        auto_withdraw_destination: Option<AutoWithdrawDestination>,
        clear_auto_withdraw_destination: bool,
        auto_withdraw_threshold_sats: Option<u64>,
        clear_auto_withdraw_threshold: bool,
        preferred_fiat_currency: Option<String>,
        auto_withdraw_paused: Option<bool>,
    ) -> Result<UserSettings, FfiError> {
        let auto_withdraw_destination = auto_withdraw_destination
            .map(SdkAutoWithdrawDestination::try_from)
            .transpose()?;
        let auto_withdraw_threshold = auto_withdraw_threshold_sats
            .map(SdkAmount::try_from_sats_u64)
            .transpose()
            .context("Invalid auto_withdraw_threshold")?;
        let req = SdkUpdateUserSettingsRequest::new(
            auto_withdraw_destination,
            clear_auto_withdraw_destination,
            auto_withdraw_paused,
            auto_withdraw_threshold,
            clear_auto_withdraw_threshold,
            preferred_fiat_currency,
        )?;
        let resp = self.inner.update_user_settings(req)?;
        Ok(UserSettings::from(resp))
    }
}

// ================ //
// --- Payments --- //
// ================ //

/// A unique, client-generated ID used by `pay_offer` and `pay_onchain` for
/// idempotency.
///
/// Use a fresh ID for each new payment. Reuse the same ID for retries.
///
/// Its primary purpose is to prevent accidental double payments.
#[derive(uniffi::Object)]
pub struct ClientPaymentId {
    inner: SdkClientPaymentId,
}

#[uniffi::export]
impl ClientPaymentId {
    /// Generate a random [`ClientPaymentId`].
    #[uniffi::constructor]
    pub fn generate() -> Arc<Self> {
        Arc::new(Self {
            inner: SdkClientPaymentId::generate(),
        })
    }

    /// Construct a [`ClientPaymentId`] from a 64-character lowercase hex
    /// string.
    #[uniffi::constructor]
    pub fn from_hex(hex_string: String) -> Result<Arc<Self>, FfiError> {
        let inner = SdkClientPaymentId::from_hex(&hex_string)
            .context("Invalid client payment ID")?;
        Ok(Arc::new(Self { inner }))
    }

    /// Construct a [`ClientPaymentId`] from exactly 32 bytes.
    #[uniffi::constructor]
    pub fn from_bytes(id_bytes: Vec<u8>) -> Result<Arc<Self>, FfiError> {
        let inner = SdkClientPaymentId::try_from_slice(&id_bytes)
            .context("Client payment ID must be 32 bytes")?;
        Ok(Arc::new(Self { inner }))
    }

    /// Return the 32-byte id.
    pub fn to_bytes(&self) -> Vec<u8> {
        self.inner.0.to_vec()
    }

    /// Encode the id as a 64-character hex string.
    pub fn to_hex(&self) -> String {
        self.inner.to_string()
    }
}

/// Confirmation priority for on-chain sends.
#[derive(Clone, uniffi::Enum)]
pub enum ConfirmationPriority {
    /// Fastest confirmation (highest fees).
    High,
    /// Standard confirmation target.
    Normal,
    /// Lowest fees (slowest confirmation).
    Background,
}

impl From<ConfirmationPriority> for SdkConfirmationPriority {
    fn from(priority: ConfirmationPriority) -> Self {
        match priority {
            ConfirmationPriority::High => Self::High,
            ConfirmationPriority::Normal => Self::Normal,
            ConfirmationPriority::Background => Self::Background,
        }
    }
}

impl From<SdkConfirmationPriority> for ConfirmationPriority {
    fn from(priority: SdkConfirmationPriority) -> Self {
        match priority {
            SdkConfirmationPriority::High => Self::High,
            SdkConfirmationPriority::Normal => Self::Normal,
            SdkConfirmationPriority::Background => Self::Background,
        }
    }
}

/// Direction of a payment.
#[derive(Clone, uniffi::Enum)]
pub enum PaymentDirection {
    /// Incoming payment.
    Inbound,
    /// Outgoing payment.
    Outbound,
    /// Informational payment.
    Info,
}

impl From<SdkPaymentDirection> for PaymentDirection {
    fn from(direction: SdkPaymentDirection) -> Self {
        match direction {
            SdkPaymentDirection::Inbound => Self::Inbound,
            SdkPaymentDirection::Outbound => Self::Outbound,
            SdkPaymentDirection::Info => Self::Info,
        }
    }
}

/// Technical rail used to fulfill a payment.
#[derive(Clone, uniffi::Enum)]
pub enum PaymentRail {
    /// On-chain Bitcoin payment.
    Onchain,
    /// Lightning invoice payment.
    Invoice,
    /// Lightning offer payment.
    Offer,
    /// Spontaneous Lightning payment.
    Spontaneous,
    /// Waived fee payment.
    WaivedFee,
    /// Unknown rail from a newer version of node.
    Unknown,
}

impl From<SdkPaymentRail> for PaymentRail {
    fn from(rail: SdkPaymentRail) -> Self {
        match rail {
            SdkPaymentRail::Onchain => Self::Onchain,
            SdkPaymentRail::Invoice => Self::Invoice,
            SdkPaymentRail::Offer => Self::Offer,
            SdkPaymentRail::Spontaneous => Self::Spontaneous,
            SdkPaymentRail::WaivedFee => Self::WaivedFee,
            SdkPaymentRail::Unknown(_) => Self::Unknown,
        }
    }
}

/// Status of a payment.
#[derive(Clone, uniffi::Enum)]
pub enum PaymentStatus {
    /// Payment is pending.
    Pending,
    /// Payment completed successfully.
    Completed,
    /// Payment failed.
    Failed,
}

impl From<SdkPaymentStatus> for PaymentStatus {
    fn from(status: SdkPaymentStatus) -> Self {
        match status {
            SdkPaymentStatus::Pending => Self::Pending,
            SdkPaymentStatus::Completed => Self::Completed,
            SdkPaymentStatus::Failed => Self::Failed,
        }
    }
}

/// Filter for listing payments.
#[derive(Clone, uniffi::Enum)]
pub enum PaymentFilter {
    /// Include all payments.
    All,
    /// Include only pending payments.
    Pending,
    /// Include only completed payments.
    Completed,
    /// Include only failed payments.
    Failed,
    /// Include only finalized payments (completed or failed).
    Finalized,
}

impl PaymentFilter {
    fn to_rs(&self) -> lexe::types::payment::PaymentFilter {
        match self {
            Self::All => lexe::types::payment::PaymentFilter::All,
            Self::Pending => lexe::types::payment::PaymentFilter::Pending,
            Self::Completed => lexe::types::payment::PaymentFilter::Completed,
            Self::Failed => lexe::types::payment::PaymentFilter::Failed,
            Self::Finalized => lexe::types::payment::PaymentFilter::Finalized,
        }
    }
}

/// Sort order for listing results.
#[derive(Clone, uniffi::Enum)]
pub enum Order {
    /// Ascending order (oldest first).
    Asc,
    /// Descending order (newest first).
    Desc,
}

impl Order {
    fn to_rs(&self) -> lexe::types::payment::Order {
        match self {
            Self::Asc => lexe::types::payment::Order::Asc,
            Self::Desc => lexe::types::payment::Order::Desc,
        }
    }
}

/// Application-level kind for a payment.
#[derive(Clone, uniffi::Enum)]
pub enum PaymentKind {
    /// On-chain payment.
    Onchain,
    /// Lightning invoice payment.
    Invoice,
    /// Lightning offer payment.
    Offer,
    /// Spontaneous Lightning payment.
    Spontaneous,
    /// Waived channel fee payment.
    WaivedChannelFee,
    /// Waived liquidity fee payment.
    WaivedLiquidityFee,
    /// A buy funded via Cash App.
    BuyCashApp,
    /// A payment to or from a Lightning Address.
    LightningAddress,
    /// A payment to or from a BIP353 Human Bitcoin Address.
    HumanBitcoinAddress,
    /// Revenue share paid out to a partner for the partner fees they charged.
    PartnerFeePayout,
    /// An auto-withdrawal sent as an on-chain sweep.
    AutoWithdrawOnchain,
    /// An on-chain receive to an exclusive address.
    ExclusiveAddress,
    /// Unknown kind from a newer version of node.
    Unknown { inner: String },
}

impl From<SdkPaymentKind> for PaymentKind {
    fn from(kind: SdkPaymentKind) -> Self {
        match kind {
            SdkPaymentKind::Onchain => Self::Onchain,
            SdkPaymentKind::Invoice => Self::Invoice,
            SdkPaymentKind::Offer => Self::Offer,
            SdkPaymentKind::Spontaneous => Self::Spontaneous,
            SdkPaymentKind::WaivedChannelFee => Self::WaivedChannelFee,
            SdkPaymentKind::WaivedLiquidityFee => Self::WaivedLiquidityFee,
            SdkPaymentKind::BuyCashApp => Self::BuyCashApp,
            SdkPaymentKind::LightningAddress => Self::LightningAddress,
            SdkPaymentKind::HumanBitcoinAddress => Self::HumanBitcoinAddress,
            SdkPaymentKind::PartnerFeePayout => Self::PartnerFeePayout,
            SdkPaymentKind::AutoWithdrawOnchain => Self::AutoWithdrawOnchain,
            SdkPaymentKind::ExclusiveAddress => Self::ExclusiveAddress,
            SdkPaymentKind::Unknown(s) => Self::Unknown {
                inner: String::from(s),
            },
        }
    }
}

/// Information about a payment.
#[derive(Clone, uniffi::Record)]
pub struct Payment {
    /// Unique payment identifier, ordered by `created_at_ms`.
    /// Format: `<created_at_ms>-<payment_id>`.
    pub index: String,

    /// The technical 'rail' used to fulfill a payment:
    /// 'onchain', 'invoice', 'offer', 'spontaneous', 'waived_fee', etc.
    pub rail: PaymentRail,

    /// Application-level payment kind.
    pub kind: PaymentKind,

    /// The payment direction: `"inbound"`, `"outbound"`, or `"info"`.
    pub direction: PaymentDirection,

    /// (Lightning payments only) Hex-encoded payment hash.
    pub hash: Option<String>,

    /// (Lightning payments only) Hex-encoded payment preimage. Serves as
    /// proof-of-payment for outbound payments. For inbound payments, only
    /// populated if the payment succeeded.
    pub preimage: Option<String>,

    /// (Offer payments only) Hex-encoded id of the BOLT12 offer used in this
    /// payment.
    pub offer_id: Option<String>,

    /// (Onchain payments only) Hex-encoded Bitcoin txid.
    pub txid: Option<String>,

    /// The amount of this payment, in satoshis.
    ///
    /// - If this is a completed inbound invoice payment, this is the amount we
    ///   received.
    /// - If this is a pending or failed inbound invoice payment, this is the
    ///   amount encoded in our invoice, which may be null.
    /// - For all other payment types, an amount is always included.
    pub amount_sats: Option<u64>,

    /// The fees for this payment, in satoshis.
    ///
    /// If `partner_pk` is set, this means that the partner, not Lexe,
    /// determined the fee for this payment.
    pub fees_sats: u64,

    /// Hex-encoded partner user_pk, if the fees for this payment were set by
    /// a Lexe partner, instead of using Lexe's default fees.
    pub partner_pk: Option<String>,

    /// The proportional fee set by the partner, in parts per million (ppm).
    pub partner_prop_fee_ppm: Option<u32>,

    /// The base fee set by the partner, in satoshis.
    pub partner_base_fee_sats: Option<u64>,

    /// The status of this payment: "pending", "completed", or "failed".
    pub status: PaymentStatus,

    /// The payment status as a human-readable message. These strings are
    /// customized per payment type, e.g. "invoice generated", "timed out".
    pub status_msg: String,

    /// (Onchain only) The address we sent to or received on.
    pub address: Option<String>,

    /// (Invoice payments only) The BOLT 11 invoice used in this payment.
    pub invoice: Option<Invoice>,

    /// Hex-encoded public key of the Lexe SDK client which created this
    /// payment. (Inbound offer payments aren't tracked yet.) `None` means root
    /// seed authentication or an NWC client was used, or the client was never
    /// recorded.
    pub client_pk: Option<String>,

    /// Hex-encoded public key of the NWC client which created this payment.
    /// Never set together with `client_pk`.
    pub nwc_client_pk: Option<String>,

    /// (Offer payments only) The payer's self-reported human-readable name.
    pub payer_name: Option<String>,

    /// (Offer payments, LNURL-pay invoices) A payer-provided message for this
    /// payment.
    pub message: Option<String>,

    /// An optional personal note which a user can attach to any payment.
    /// A personal note can always be added or modified when a payment already
    /// exists, but this may not always be possible at creation time.
    pub personal_note: Option<String>,

    /// Opaque JSON text attached when this payment was created, e.g. via
    /// `pay_invoice`'s `metadata`, returned as-is.
    pub metadata: Option<String>,

    /// (Onchain send only) The confirmation priority used for this payment.
    pub priority: Option<ConfirmationPriority>,

    /// The invoice or offer expiry time, in milliseconds since the UNIX epoch.
    /// `None` otherwise, or if the timestamp overflows.
    pub expires_at_ms: Option<u64>,

    /// If this payment is finalized, meaning it is "completed" or "failed",
    /// this is the time it was finalized, in milliseconds since the UNIX
    /// epoch.
    pub finalized_at_ms: Option<u64>,

    /// When this payment was created, in milliseconds since the UNIX epoch.
    pub created_at_ms: u64,

    /// When this payment was last updated, in milliseconds since the UNIX
    /// epoch.
    pub updated_at_ms: u64,
}

impl From<SdkPayment> for Payment {
    fn from(payment: SdkPayment) -> Self {
        // Destructure to get a compile error when a new field is added,
        // reminding us to include it in the conversion below.
        let SdkPayment {
            index,
            rail,
            kind,
            direction,
            hash,
            preimage,
            offer_id,
            txid,
            amount,
            fees,
            partner_pk,
            partner_prop_fee,
            partner_base_fee,
            status,
            status_msg,
            address,
            invoice,
            tx: _,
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
        } = payment;

        Self {
            index: index.to_string(),
            rail: PaymentRail::from(rail),
            kind: PaymentKind::from(kind),
            direction: PaymentDirection::from(direction),
            hash: hash.map(|h| h.to_hex()),
            preimage: preimage.map(|p| p.to_hex()),
            offer_id: offer_id.map(|o| o.to_hex()),
            txid: txid.map(|t| t.to_string()),
            amount_sats: amount.map(|a| a.sats_u64()),
            fees_sats: fees.sats_u64(),
            partner_pk: partner_pk.map(|pk| pk.to_hex()),
            partner_prop_fee_ppm: partner_prop_fee.map(|p| p.to_u32()),
            partner_base_fee_sats: partner_base_fee.map(|a| a.sats_u64()),
            status: PaymentStatus::from(status),
            status_msg,
            address: address
                .as_ref()
                .map(|a| a.assume_checked_ref().to_string()),
            invoice: invoice.map(|arc| Invoice::from(&*arc)),
            client_pk: client_pk.map(|pk| pk.to_string()),
            nwc_client_pk: nwc_client_pk.map(|pk| pk.to_string()),
            payer_name,
            message,
            personal_note,
            metadata: metadata.map(|m| m.to_string()),
            priority: priority.map(ConfirmationPriority::from),
            expires_at_ms: expires_at.map(|t| t.to_millis()),
            finalized_at_ms: finalized_at.map(|t| t.to_millis()),
            created_at_ms: created_at.to_millis(),
            updated_at_ms: updated_at.to_millis(),
        }
    }
}

/// Summary of a payment sync operation.
#[derive(Clone, uniffi::Record)]
pub struct PaymentSyncSummary {
    /// The latest payment `updated_index` index synced to the local payment
    /// db, or `None` if empty. If the caller's previous observed index is
    /// less than this one, new payments or payment updates have been
    /// synced.
    pub latest_updated_index: Option<String>,
    /// Number of new payments added to the local DB.
    pub num_new: u64,
    /// Number of existing payments that were updated.
    pub num_updated: u64,
}

impl From<SdkPaymentSyncSummary> for PaymentSyncSummary {
    fn from(summary: SdkPaymentSyncSummary) -> Self {
        Self {
            latest_updated_index: summary
                .latest_updated_index
                .map(|idx| idx.to_string()),
            num_new: summary.num_new as u64,
            num_updated: summary.num_updated as u64,
        }
    }
}

/// Response from listing payments.
#[derive(Clone, uniffi::Record)]
pub struct ListPaymentsResponse {
    /// Payments in the requested page.
    pub payments: Vec<Payment>,
    /// Cursor for fetching the next page. `None` when there are no more
    /// results. Pass this as the `after` argument to get the next page.
    pub next_index: Option<String>,
}

/// Response from getting updated payments.
#[derive(Clone, uniffi::Record)]
pub struct GetUpdatedPaymentsResponse {
    /// The updated payments which were fetched.
    pub payments: Vec<Payment>,
    /// Cursor for fetching the next page of updated payments.
    pub updated_index: Option<String>,
}

impl From<SdkGetUpdatedPaymentsResponse> for GetUpdatedPaymentsResponse {
    fn from(resp: SdkGetUpdatedPaymentsResponse) -> Self {
        Self {
            payments: resp.payments.into_iter().map(Payment::from).collect(),
            updated_index: resp.updated_index.map(|idx| idx.to_string()),
        }
    }
}

/// Response from waiting for the next payment update.
#[derive(Clone, uniffi::Record)]
pub struct WaitForNextPaymentResponse {
    /// The newly updated or created payment.
    pub payment: Payment,
    /// The `updated_at` index of the returned payment. Pass this as
    /// `start_index` in the next request to get the next payment update.
    pub next_start_index: String,
}

impl From<SdkWaitForNextPaymentResponse> for WaitForNextPaymentResponse {
    fn from(resp: SdkWaitForNextPaymentResponse) -> Self {
        Self {
            payment: Payment::from(resp.payment),
            next_start_index: resp.next_start_index.to_string(),
        }
    }
}

// =================== //
// --- Pay/Analyze --- //
// =================== //

/// A single "payment method" -- each variant corresponds with a single
/// linear (outbound) payment flow.
#[derive(Clone, uniffi::Enum)]
pub enum PaymentMethod {
    /// An onchain Bitcoin payment.
    Onchain {
        /// The onchain Bitcoin address.
        address: String,
        /// The amount to pay to the onchain address, if specified.
        /// Parsed from a BIP321 URI or
        /// BOLT11 invoice containing the onchain address.
        amount_sats: Option<u64>,
        /// A label for the onchain address. Parsed from a BIP321 URI
        /// containing the onchain address.
        label: Option<String>,
        /// A message describing the transaction. Parsed from a BIP321 URI
        /// or BOLT11 invoice containing the onchain address.
        message: Option<String>,
    },
    /// A BOLT11 Lightning invoice payment.
    Invoice {
        /// The BOLT 11 invoice.
        invoice: Invoice,
        /// The LUD-12 comment the payer already sent in the LNURL-pay
        /// callback that produced this invoice, to record as the payment's
        /// message. Parsed from a BIP321 URI containing the invoice.
        lud12_comment: Option<String>,
    },
    /// A BOLT12 offer payment.
    Offer {
        /// The full BOLT12 offer.
        offer: Offer,
        /// Amount from a BIP321 URI which contained the offer, in satoshis.
        bip321_amount_sats: Option<u64>,
        /// The original Human Bitcoin Address this offer was resolved from, if
        /// it originated from one. Includes ₿ prefix: "₿user@domain".
        human_bitcoin_address: Option<String>,
    },
    /// An LNURL-pay payment (LUD-06).
    LnurlPay {
        /// LNURL-pay request, which includes information about
        /// the amount constraints, callback, etc. associated with the LNURL.
        pay_request: LnurlPayRequest,
        /// An LNURL-pay URI.
        lnurl: String,
        /// The Lightning Address (`user@domain`) this LNURL-pay endpoint was
        /// resolved from, if it originated from one rather than a raw LNURL.
        lightning_address: Option<String>,
    },
}

impl From<SdkPaymentMethod> for PaymentMethod {
    fn from(method: SdkPaymentMethod) -> Self {
        match method {
            SdkPaymentMethod::Onchain {
                address,
                amount,
                label,
                message,
            } => Self::Onchain {
                address: address.to_string(),
                amount_sats: amount.map(|amt| amt.sats_u64()),
                label,
                message,
            },
            SdkPaymentMethod::Invoice {
                invoice,
                lud12_comment,
            } => Self::Invoice {
                invoice: Invoice::from(&invoice),
                lud12_comment,
            },
            SdkPaymentMethod::Offer {
                offer,
                bip321_amount,
                human_bitcoin_address,
            } => Self::Offer {
                offer: Offer::from(offer),
                bip321_amount_sats: bip321_amount.map(|amt| amt.sats_u64()),
                human_bitcoin_address,
            },
            SdkPaymentMethod::LnurlPay {
                pay_request,
                lnurl,
                lightning_address,
            } => Self::LnurlPay {
                pay_request: LnurlPayRequest::from(pay_request),
                lnurl,
                lightning_address,
            },
        }
    }
}

/// A single "claim method" -- each variant corresponds with a single
/// linear (inbound) payment flow.
#[derive(Clone, uniffi::Enum)]
pub enum ClaimMethod {
    /// An LNURL-withdraw claim (LUD-03).
    LnurlWithdraw {
        /// An LNURL-withdraw URI.
        lnurl: String,
        /// LNURL-withdraw request, which includes information about the amount
        /// constraints, callback, etc. associated with the LNURL.
        withdraw_request: LnurlWithdrawRequest,
    },
}

impl From<SdkClaimMethod> for ClaimMethod {
    fn from(method: SdkClaimMethod) -> Self {
        match method {
            SdkClaimMethod::LnurlWithdraw {
                lnurl,
                withdraw_request,
            } => Self::LnurlWithdraw {
                lnurl,
                withdraw_request: LnurlWithdrawRequest::from(withdraw_request),
            },
        }
    }
}

// TODO(nicole): move structs to an // --- Lnurl --- // section when added
/// The validated and parsed LNURL-pay request (tagged "payRequest").
#[derive(Clone, uniffi::Record)]
pub struct LnurlPayRequest {
    /// Callback URL to request invoice from.
    pub callback: String,
    /// Minimum sendable amount, in satoshis.
    pub min_sendable_sats: u64,
    /// Maximum sendable amount, in satoshis.
    pub max_sendable_sats: u64,
    /// Parsed metadata with description and description hash.
    pub metadata: LnurlPayRequestMetadata,
    /// LUD-12: Max comment length in characters, if comments are supported.
    pub comment_allowed: Option<u16>,
}

/// The metadata inside an [`LnurlPayRequest`].
#[derive(Clone, uniffi::Record)]
pub struct LnurlPayRequestMetadata {
    /// Short description from `text/plain` (required, LUD-06).
    pub description: String,
    /// Long description from `text/long-desc` (optional, LUD-06).
    /// Can be displayed to the user when prompting the user for an amount.
    pub long_description: Option<String>,
    /// PNG thumbnail from `image/png;base64` (optional, LUD-06).
    /// Can be displayed to the user when prompting the user for an amount.
    pub image_png_base64: Option<String>,
    /// JPEG thumbnail from `image/jpeg;base64` (optional, LUD-06).
    /// Can be displayed to the user when prompting the user for an amount.
    pub image_jpeg_base64: Option<String>,
    /// Internet identifier from `text/identifier` (LUD-16).
    /// LNURL-Pay via LUD-16 requires this or `text/email` to be set.
    pub identifier: Option<String>,
    /// Email address from `text/email` (LUD-16).
    /// LNURL-Pay via LUD-16 requires this or `text/identifier` to be set.
    pub email: Option<String>,
    /// Hex-encoded SHA256 hash of raw metadata for invoice validation.
    pub description_hash: String,
    /// The original unparsed metadata string.
    pub raw: String,
}

impl From<SdkLnurlPayRequest> for LnurlPayRequest {
    fn from(req: SdkLnurlPayRequest) -> Self {
        // Destructure to get a compile error when a new field is added,
        // reminding us to include it in the conversion below.
        let SdkLnurlPayRequest {
            callback,
            min_sendable,
            max_sendable,
            metadata,
            comment_allowed,
        } = req;

        Self {
            callback,
            min_sendable_sats: min_sendable.sats_u64(),
            max_sendable_sats: max_sendable.sats_u64(),
            metadata: LnurlPayRequestMetadata::from(metadata),
            comment_allowed,
        }
    }
}

impl From<SdkLnurlPayRequestMetadata> for LnurlPayRequestMetadata {
    fn from(metadata: SdkLnurlPayRequestMetadata) -> Self {
        // Destructure to get a compile error when a new field is added,
        // reminding us to include it in the conversion below.
        let SdkLnurlPayRequestMetadata {
            description,
            long_description,
            image_png_base64,
            image_jpeg_base64,
            identifier,
            email,
            description_hash,
            raw,
        } = metadata;

        Self {
            description,
            long_description,
            image_png_base64,
            image_jpeg_base64,
            identifier,
            email,
            description_hash: description_hash.to_string(),
            raw,
        }
    }
}

/// The validated and parsed LNURL-withdraw request (tagged "withdrawRequest").
#[derive(Clone, uniffi::Record)]
pub struct LnurlWithdrawRequest {
    /// The URL which will accept the withdraw request parameters.
    pub callback: String,
    /// A secret string which authorizes a withdrawal.
    ///
    /// WARNING: If leaked, anyone with this string can make a withdrawal.
    pub k1: String,
    /// A default description to be included in the invoice's description
    /// field.
    pub default_description: String,
    /// The minimum amount that can be withdrawn, in satoshis.
    pub min_withdrawable_sats: u64,
    /// The maximum amount that can be withdrawn, in satoshis.
    pub max_withdrawable_sats: u64,
    /// (LUD-19) An optional payment LNURL string.
    /// Should be a valid LNURL-pay endpoint. Caller is responsible for
    /// parsing and validating compatibility with LNURL-pay.
    pub pay_link: Option<String>,
}

impl From<SdkLnurlWithdrawRequest> for LnurlWithdrawRequest {
    fn from(req: SdkLnurlWithdrawRequest) -> Self {
        let SdkLnurlWithdrawRequest {
            callback,
            k1,
            default_description,
            min_withdrawable,
            max_withdrawable,
            pay_link,
        } = req;

        Self {
            callback,
            k1,
            default_description,
            min_withdrawable_sats: min_withdrawable.sats_u64(),
            max_withdrawable_sats: max_withdrawable.sats_u64(),
            pay_link,
        }
    }
}

/// Describes basic information for a payable string.
#[derive(Clone, uniffi::Record)]
pub struct PayableDetails {
    /// String encoding of the payable.
    pub payable: String,
    /// The deserialized payment method.
    pub method: PaymentMethod,

    /// Description encoded in the payable, if any.
    pub description: Option<String>,

    /// Amount encoded in the payable, in satoshis (if any).
    ///
    /// If no amount, the payer should specify an amount to pay.
    ///
    /// Won't be supplied if min_amount or max_amount are specified.
    pub amount_sats: Option<u64>,
    /// The minimum amount that can be paid to the payable.
    ///
    /// Won't be supplied if amount is specified.
    pub min_amount_sats: Option<u64>,
    /// Maximum amount that can be paid to the payable.
    ///
    /// Won't be supplied if amount is specified.
    pub max_amount_sats: Option<u64>,

    /// Payable expiration time (milliseconds since the UNIX epoch).
    pub expires_at_ms: Option<u64>,
}

impl From<SdkPayableDetails> for PayableDetails {
    fn from(resp: SdkPayableDetails) -> Self {
        Self {
            payable: resp.payable,
            method: PaymentMethod::from(resp.method),
            description: resp.description,
            amount_sats: resp.amount.map(|a| a.sats_u64()),
            min_amount_sats: resp.min_amount.map(|a| a.sats_u64()),
            max_amount_sats: resp.max_amount.map(|a| a.sats_u64()),
            expires_at_ms: resp.expires_at.map(|t| t.to_millis()),
        }
    }
}

/// Describes basic information for a claimable string.
#[derive(Clone, uniffi::Record)]
pub struct ClaimableDetails {
    /// String encoding of the claimable.
    pub claimable: String,
    /// The deserialized claim method.
    pub method: ClaimMethod,

    /// Description encoded in the claimable, if any.
    pub description: Option<String>,

    /// The minimum amount that can be claimed, in satoshis.
    pub min_amount_sats: Option<u64>,
    /// The maximum amount that can be claimed, in satoshis.
    pub max_amount_sats: Option<u64>,
}

impl From<SdkClaimableDetails> for ClaimableDetails {
    fn from(details: SdkClaimableDetails) -> Self {
        Self {
            claimable: details.claimable,
            method: ClaimMethod::from(details.method),
            description: details.description,
            min_amount_sats: details.min_amount.map(|a| a.sats_u64()),
            max_amount_sats: details.max_amount.map(|a| a.sats_u64()),
        }
    }
}

/// Response from analyzing a payment string.
#[derive(Clone, uniffi::Record)]
pub struct AnalyzeResponse {
    /// Valid payment routes encoded in the analyzed string, sorted from most
    /// to least recommended.
    ///
    /// "Payable" indicates an outbound payment flow.
    pub payables: Vec<PayableDetails>,

    /// Valid claim routes encoded in the analyzed string.
    ///
    /// "Claimable" indicates an inbound payment flow.
    pub claimables: Vec<ClaimableDetails>,
}

impl From<SdkAnalyzeResponse> for AnalyzeResponse {
    fn from(resp: SdkAnalyzeResponse) -> Self {
        let payables = resp
            .payables
            .into_iter()
            .map(PayableDetails::from)
            .collect();
        let claimables = resp
            .claimables
            .into_iter()
            .map(ClaimableDetails::from)
            .collect();
        Self {
            payables,
            claimables,
        }
    }
}

// ================ //
// --- Invoices --- //
// ================ //

/// A BOLT11 Lightning invoice.
#[derive(Clone, uniffi::Record)]
pub struct Invoice {
    /// The full invoice string (bech32 encoded).
    pub string: String,
    /// Invoice description, if present.
    pub description: Option<String>,
    /// Hex-encoded description hash, if present.
    pub description_hash: Option<String>,
    /// Creation timestamp (milliseconds since the UNIX epoch).
    pub created_at_ms: u64,
    /// Expiration timestamp (milliseconds since the UNIX epoch).
    pub expires_at_ms: u64,
    /// Amount in satoshis, if specified.
    pub amount_sats: Option<u64>,
    /// The payee's node public key (hex-encoded).
    pub payee_pubkey: String,
}

impl From<&SdkInvoice> for Invoice {
    fn from(invoice: &SdkInvoice) -> Self {
        Self {
            string: invoice.to_string(),
            description: invoice.description_str().map(String::from),
            description_hash: invoice.description_hash().map(|h| h.to_string()),
            created_at_ms: invoice.saturating_created_at().to_millis(),
            expires_at_ms: invoice.saturating_expires_at().to_millis(),
            amount_sats: invoice.amount_sats(),
            payee_pubkey: invoice.payee_node_pk().to_string(),
        }
    }
}

/// Response from creating an invoice.
#[derive(Clone, uniffi::Record)]
pub struct CreateInvoiceResponse {
    /// Unique payment identifier for this invoice.
    pub index: String,
    /// String-encoded BOLT11 invoice.
    pub invoice: String,
    /// Description encoded in the invoice, if provided.
    pub description: Option<String>,
    /// Hex-encoded description hash encoded in the invoice, if provided.
    pub description_hash: Option<String>,
    /// Amount encoded in the invoice, in satoshis (if any).
    pub amount_sats: Option<u64>,
    /// Invoice creation time (milliseconds since the UNIX epoch).
    pub created_at_ms: u64,
    /// Invoice expiration time (milliseconds since the UNIX epoch).
    pub expires_at_ms: u64,
    /// Hex-encoded payment hash.
    pub payment_hash: String,
    /// Payment secret for the invoice.
    pub payment_secret: String,
}

impl From<SdkCreateInvoiceResponse> for CreateInvoiceResponse {
    fn from(resp: SdkCreateInvoiceResponse) -> Self {
        Self {
            index: resp.index.to_string(),
            invoice: resp.invoice.to_string(),
            description: resp.description,
            description_hash: resp.description_hash.map(|h| h.to_string()),
            amount_sats: resp.amount.map(|a| a.sats_u64()),
            created_at_ms: resp.created_at.to_millis(),
            expires_at_ms: resp.expires_at.to_millis(),
            payment_hash: resp.payment_hash.to_string(),
            payment_secret: resp.payment_secret.to_string(),
        }
    }
}

// ============== //
// --- Offers --- //
// ============== //

/// A BOLT12 Lightning offer.
#[derive(Clone, uniffi::Record)]
pub struct Offer {
    /// The full BOLT12 offer string.
    pub string: String,
    /// Offer description, if present.
    pub description: Option<String>,
    /// Offer expiration time (milliseconds since the UNIX epoch).
    pub expires_at_ms: Option<u64>,
    /// Minimum payable amount, in satoshis.
    pub min_amount_sats: Option<u64>,
    /// Self-reported payee name.
    pub payee: Option<String>,
    /// Hex-encoded payee node public key.
    pub payee_pubkey: Option<String>,
}

impl From<SdkOffer> for Offer {
    fn from(offer: SdkOffer) -> Self {
        Self {
            string: offer.to_string(),
            description: offer.description().map(String::from),
            expires_at_ms: offer.expires_at().map(|t| t.to_millis()),
            min_amount_sats: offer.min_amount().map(|amt| amt.sats_u64()),
            payee: offer.payee().map(String::from),
            payee_pubkey: offer.payee_node_pk().map(|pk| pk.to_string()),
        }
    }
}

/// Response from creating a BOLT 12 offer.
#[derive(Clone, uniffi::Record)]
pub struct CreateOfferResponse {
    /// String-encoded BOLT 12 offer.
    pub offer: String,
}

impl From<SdkCreateOfferResponse> for CreateOfferResponse {
    fn from(resp: SdkCreateOfferResponse) -> Self {
        Self {
            offer: resp.offer.to_string(),
        }
    }
}

/// Response from getting the next unused on-chain Bitcoin address.
#[derive(Clone, uniffi::Record)]
pub struct GetNextUnusedAddressResponse {
    /// An unused Bitcoin address from the wallet's on-chain keychain.
    pub address: String,
}

impl From<SdkGetNextUnusedAddressResponse> for GetNextUnusedAddressResponse {
    fn from(resp: SdkGetNextUnusedAddressResponse) -> Self {
        Self {
            address: resp.address.assume_checked_ref().to_string(),
        }
    }
}

/// The response to a `pay_onchain_preflight` request.
#[derive(Clone, uniffi::Record)]
pub struct PayOnchainPreflightResponse {
    /// The fee at `"high"` priority, in satoshis. `None` if the wallet cannot
    /// afford it, or if it exceeds the request's `fee_limit_sats`.
    pub high_fees_sats: Option<u64>,
    /// The fee at `"normal"` priority, in satoshis.
    pub normal_fees_sats: u64,
    /// The fee at `"background"` priority, in satoshis.
    pub background_fees_sats: u64,
}

impl From<SdkPayOnchainPreflightResponse> for PayOnchainPreflightResponse {
    fn from(resp: SdkPayOnchainPreflightResponse) -> Self {
        Self {
            high_fees_sats: resp.high_fees.map(|a| a.sats_u64()),
            normal_fees_sats: resp.normal_fees.sats_u64(),
            background_fees_sats: resp.background_fees.sats_u64(),
        }
    }
}

/// Response from getting an exclusive on-chain Bitcoin address.
#[derive(Clone, uniffi::Record)]
pub struct GetExclusiveAddressResponse {
    /// A Bitcoin address which has never been issued before.
    pub address: String,
}

impl From<SdkGetExclusiveAddressResponse> for GetExclusiveAddressResponse {
    fn from(resp: SdkGetExclusiveAddressResponse) -> Self {
        Self {
            address: resp.address.assume_checked_ref().to_string(),
        }
    }
}

/// Response from checking an exclusive address for new payments.
#[derive(Clone, uniffi::Record)]
pub struct CheckAddressResponse {
    /// The receives to the address since the previous check, or all of them
    /// on the first check. Track their status with the payment APIs.
    pub payments: Vec<Payment>,
    /// The block height this address was checked up to. The next check of
    /// this address reports payments at or after this height.
    pub synced_block_height: u32,
}

impl From<SdkCheckAddressResponse> for CheckAddressResponse {
    fn from(resp: SdkCheckAddressResponse) -> Self {
        Self {
            payments: resp.payments.into_iter().map(Payment::from).collect(),
            synced_block_height: resp.synced_block_height,
        }
    }
}

/// Response from buying Bitcoin with Cash App.
#[derive(Clone, uniffi::Record)]
pub struct CashAppBuyResponse {
    /// Redirect your user to this URL to complete the purchase; for the
    /// smoothest experience, have them open it on a device where Cash App is
    /// already set up. The bought Bitcoin lands directly into Lexe wallet.
    pub redirect_url: String,
    /// Identifier for the inbound payment funding this buy. Use it to look up
    /// the payment (e.g. `get_payment`) once Cash App has funded it.
    pub index: String,
}

impl From<SdkCashAppBuyResponse> for CashAppBuyResponse {
    fn from(resp: SdkCashAppBuyResponse) -> Self {
        Self {
            redirect_url: resp.redirect_url,
            index: resp.index.to_string(),
        }
    }
}

/// The user's Human Bitcoin Address.
#[derive(Clone, uniffi::Record)]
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

impl From<SdkGetHumanBitcoinAddressResponse>
    for GetHumanBitcoinAddressResponse
{
    fn from(resp: SdkGetHumanBitcoinAddressResponse) -> Self {
        Self {
            human_bitcoin_address: resp.human_bitcoin_address,
            lightning_address: resp.lightning_address,
            offer: Offer::from(resp.offer),
            updatable: resp.updatable,
        }
    }
}

/// The BOLT 12 invoice fields a payer proof discloses, on top of the payer id,
/// payment hash, payee node id, signature, and invoice features (if present)
/// it always carries.
///
/// Defaults to exposing `offer_description`, `invreq_payer_note`,
/// `invoice_amount`, and `invoice_created_at`.
#[derive(Clone, uniffi::Record)]
pub struct PayerProofDisclosures {
    /// The offer's advertised description. (TLV type 10)
    #[uniffi(default = true)]
    pub offer_description: bool,
    /// The payee's self-reported human-readable name. (TLV type 18)
    #[uniffi(default = false)]
    pub offer_issuer: bool,
    /// The message the payer sent when paying the offer. (TLV type 89)
    #[uniffi(default = true)]
    pub invreq_payer_note: bool,
    /// The amount the payee's invoice asked for. (TLV type 170)
    #[uniffi(default = true)]
    pub invoice_amount: bool,
    /// The timestamp when the payee created the invoice. (TLV type 164)
    #[uniffi(default = true)]
    pub invoice_created_at: bool,
    /// Raw BOLT 12 TLV types to disclose beyond the fields named above.
    /// Creating the proof fails if a given TLV type cannot be disclosed.
    #[uniffi(default = [])]
    pub additional_disclosures: Vec<u64>,
}

impl From<PayerProofDisclosures> for SdkPayerProofDisclosures {
    fn from(disclosures: PayerProofDisclosures) -> Self {
        Self {
            offer_description: disclosures.offer_description,
            offer_issuer: disclosures.offer_issuer,
            invreq_payer_note: disclosures.invreq_payer_note,
            invoice_amount: disclosures.invoice_amount,
            invoice_created_at: disclosures.invoice_created_at,
            additional_disclosures: disclosures
                .additional_disclosures
                .into_iter()
                .collect(),
        }
    }
}

/// Response from creating a payer proof.
#[derive(Clone, uniffi::Record)]
pub struct CreatePayerProofResponse {
    /// The bech32-encoded payer proof: `lnp1...`.
    pub proof: String,
}

impl From<SdkCreatePayerProofResponse> for CreatePayerProofResponse {
    fn from(resp: SdkCreatePayerProofResponse) -> Self {
        Self {
            proof: resp.proof.to_string(),
        }
    }
}

// ================ //
// --- Channels --- //
// ================ //

/// Details about one of this node's Lightning channels.
#[derive(Clone, uniffi::Record)]
pub struct ChannelDetails {
    /// Id of the channel, as a 64-character hex string (32 bytes).
    pub channel_id: String,
    /// A user-provided id for this channel that's associated with the channel
    /// throughout its whole lifetime, as the Lightning protocol channel id is
    /// only known after negotiating the channel and creating the funding tx.
    /// Serialized as a 32-character hex string (16 bytes).
    pub user_channel_id: String,
    /// The channel's funding transaction output, or `None` if the funding
    /// transaction has not yet been confirmed.
    pub funding_txo: Option<OutPoint>,
    /// Whether the channel can send and receive payments right now.
    pub is_usable: bool,
    /// The total value of the channel, in satoshis.
    pub channel_value_sats: u64,
    /// Our balance in the channel, in satoshis.
    pub our_balance_sats: u64,
    /// The counterparty's balance in the channel, in satoshis.
    pub their_balance_sats: u64,
    /// The portion of our balance that the counterparty requires us to keep in
    /// reserve as anti-cheating collateral, in satoshis. This is unspendable
    /// and does not count towards `outbound_capacity_sats`.
    pub punishment_reserve_sats: u64,
    /// How much of our balance is currently available to send, in satoshis.
    pub outbound_capacity_sats: u64,
    /// How much of the counterparty's balance is available for us to receive,
    /// in satoshis.
    pub inbound_capacity_sats: u64,
}

impl From<SdkChannelDetails> for ChannelDetails {
    fn from(details: SdkChannelDetails) -> Self {
        Self {
            channel_id: details.channel_id.to_string(),
            user_channel_id: details.user_channel_id.to_string(),
            funding_txo: details.funding_txo.map(OutPoint::from),
            is_usable: details.is_usable,
            channel_value_sats: details.channel_value.sats_u64(),
            our_balance_sats: details.our_balance.sats_u64(),
            their_balance_sats: details.their_balance.sats_u64(),
            punishment_reserve_sats: details.punishment_reserve.sats_u64(),
            outbound_capacity_sats: details.outbound_capacity.sats_u64(),
            inbound_capacity_sats: details.inbound_capacity.sats_u64(),
        }
    }
}

/// A transaction output, identified by transaction id and output index.
#[derive(Clone, uniffi::Record)]
pub struct OutPoint {
    /// Id of the transaction containing the output, as a 64-character hex
    /// string (32 bytes).
    pub txid: String,
    /// Index of the output within the transaction.
    pub index: u16,
}

impl From<SdkOutPoint> for OutPoint {
    fn from(outpoint: SdkOutPoint) -> Self {
        Self {
            txid: outpoint.txid.to_string(),
            index: outpoint.index,
        }
    }
}

/// Response from opening a Lightning channel.
#[derive(Clone, uniffi::Record)]
pub struct OpenChannelResponse {
    /// Id of the newly opened channel, as a 64-character hex string
    /// (32 bytes).
    pub channel_id: String,
    /// A user-provided id for this channel that's associated with the channel
    /// throughout its whole lifetime, as the Lightning protocol channel id is
    /// only known after negotiating the channel and creating the funding tx.
    /// Serialized as a 32-character hex string (16 bytes).
    pub user_channel_id: String,
}

impl From<SdkOpenChannelResponse> for OpenChannelResponse {
    fn from(resp: SdkOpenChannelResponse) -> Self {
        Self {
            channel_id: resp.channel_id.to_string(),
            user_channel_id: resp.user_channel_id.to_string(),
        }
    }
}

// ========================== //
// --- Client credentials --- //
// ========================== //

/// A named bundle of permissions to grant a client credential.
#[derive(Clone, uniffi::Enum)]
pub enum Scope {
    /// Read basic info: user identity, node version, balance, and channels.
    ReadInfo,
    /// Read all payments.
    ReadPayments,
    /// Read everything: `ReadInfo` + `ReadPayments`, plus on-chain
    /// descriptors, Lexe SDK clients, and other miscellaneous data.
    /// Cannot read any secrets that would allow spending funds.
    Read,
    /// Create invoices, offers, and addresses to receive to, resync the node,
    /// and cancel payments. Cannot determine if invoices or offers were
    /// actually paid.
    Receive,
    /// Open and close channels.
    ManageChannels,
    /// Pay invoices, offers, and on-chain addresses; update payment notes.
    Spend,
    /// Full admin access: every permission granted by other scopes, plus
    /// signing with the identity pubkey, managing and revoking SDK clients,
    /// reading encrypted files, and updating the user's Human Bitcoin
    /// Address and node settings.
    Full,
}

impl From<Scope> for SdkScope {
    fn from(scope: Scope) -> Self {
        match scope {
            Scope::ReadInfo => SdkScope::ReadInfo,
            Scope::ReadPayments => SdkScope::ReadPayments,
            Scope::Read => SdkScope::Read,
            Scope::Receive => SdkScope::Receive,
            Scope::ManageChannels => SdkScope::ManageChannels,
            Scope::Spend => SdkScope::Spend,
            Scope::Full => SdkScope::Full,
        }
    }
}

/// The response to a `client_info` request: how this wallet is authenticated
/// and the authorization associated with those credentials.
#[derive(Clone, uniffi::Record)]
pub struct GetClientInfoResponse {
    /// How this wallet is authenticated: root seed or client credentials.
    pub kind: CredentialKind,
    /// Hex-encoded user public key of the node that served this request.
    /// `None` if the node is too old to report it.
    pub user_pk: Option<String>,
    /// Hex-encoded public key of the client.
    /// `Some` iff `kind` is `CredentialKind::ClientCredentials`.
    pub client_pk: Option<String>,
    /// Client creation time (milliseconds since the UNIX epoch).
    /// `Some` iff `kind` is `CredentialKind::ClientCredentials`.
    pub created_at_ms: Option<u64>,
    /// Client expiration time (milliseconds since the UNIX epoch).
    /// `None` means the client never expires. Root seed clients never expire.
    pub expires_at_ms: Option<u64>,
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
    pub permissions: Vec<String>,
    /// Every permission this client currently holds: the union of all
    /// `scopes`' permissions plus the explicit `permissions`.
    ///
    /// **Unstable**: permission ids are not part of the stable API and may be
    /// renamed. Avoid matching on specific ids; prefer `scopes` instead.
    pub effective_permissions: Vec<String>,
    /// The client's budget. `None` means no spending limit. Root seed clients
    /// never have a spending limit.
    pub budget: Option<BudgetInfo>,
}

impl From<SdkGetClientInfoResponse> for GetClientInfoResponse {
    fn from(resp: SdkGetClientInfoResponse) -> Self {
        Self {
            kind: CredentialKind::from(resp.kind),
            user_pk: resp.user_pk.map(|pk| pk.to_string()),
            client_pk: resp.client_pk.map(|pk| pk.to_string()),
            created_at_ms: resp.created_at.map(|t| t.to_millis()),
            expires_at_ms: resp.expires_at.map(|t| t.to_millis()),
            label: resp.label,
            scopes: resp.scopes,
            permissions: resp.permissions,
            effective_permissions: resp.effective_permissions,
            budget: resp.budget.map(BudgetInfo::from),
        }
    }
}

/// How a wallet authenticates with its node: root seed or client credentials.
#[derive(Clone, uniffi::Enum)]
pub enum CredentialKind {
    /// The wallet authenticated with the root seed itself.
    RootSeed,
    /// The wallet authenticated with revocable client credentials.
    ClientCredentials,
}

impl From<SdkCredentialKind> for CredentialKind {
    fn from(kind: SdkCredentialKind) -> Self {
        match kind {
            SdkCredentialKind::RootSeed => Self::RootSeed,
            SdkCredentialKind::ClientCredentials => Self::ClientCredentials,
        }
    }
}

/// Information about a client authorized to control a Lexe node.
#[derive(Clone, uniffi::Record)]
pub struct ClientInfo {
    /// Hex-encoded public key of the client.
    pub client_pk: String,
    /// Client creation time (milliseconds since the UNIX epoch).
    pub created_at_ms: u64,
    /// Client expiration time (milliseconds since the UNIX epoch).
    /// `None` means the client never expires.
    pub expires_at_ms: Option<u64>,
    /// Optional label for the client.
    pub label: Option<String>,
    /// The scope aliases granted to this client.
    pub scopes: Vec<String>,
    /// Extra permissions granted explicitly, beyond those from `scopes`.
    /// Each permission grants access to a single API endpoint,
    /// e.g. `"create_invoice"`.
    ///
    /// **Unstable**: permission ids are not part of the stable API and may be
    /// renamed. Avoid matching on specific ids; prefer `scopes` instead.
    pub permissions: Vec<String>,
    /// Every permission this client currently holds: the union of all
    /// `scopes`' permissions plus the explicit `permissions`.
    ///
    /// **Unstable**: permission ids are not part of the stable API and may be
    /// renamed. Avoid matching on specific ids; prefer `scopes` instead.
    pub effective_permissions: Vec<String>,
    /// The client's budget. `None` means no spending limit.
    pub budget: Option<BudgetInfo>,
}

impl From<SdkClientInfo> for ClientInfo {
    fn from(info: SdkClientInfo) -> Self {
        Self {
            client_pk: info.client_pk.to_string(),
            created_at_ms: info.created_at.to_millis(),
            expires_at_ms: info.expires_at.map(|t| t.to_millis()),
            label: info.label,
            scopes: info.scopes,
            permissions: info.permissions,
            effective_permissions: info.effective_permissions,
            budget: info.budget.map(BudgetInfo::from),
        }
    }
}

/// Response from creating a new client.
#[derive(uniffi::Record)]
pub struct CreateClientResponse {
    /// Hex-encoded public key of the created client.
    pub client_pk: String,
    /// Client creation time (milliseconds since the UNIX epoch).
    pub created_at_ms: u64,
    /// The client credentials which authorize control of the node.
    pub client_credentials: Arc<ClientCredentials>,
    /// Every permission this client currently holds.
    ///
    /// **Unstable**: permission ids are not part of the stable API and may be
    /// renamed. Avoid matching on specific ids; prefer `scopes` instead.
    pub effective_permissions: Vec<String>,
    /// The client's budget. `None` means no spending limit.
    pub budget: Option<BudgetInfo>,
}

impl From<SdkCreateClientResponse> for CreateClientResponse {
    fn from(resp: SdkCreateClientResponse) -> Self {
        Self {
            client_pk: resp.client_pk.to_string(),
            created_at_ms: resp.created_at.to_millis(),
            client_credentials: Arc::new(ClientCredentials {
                sdk: resp.client_credentials,
            }),
            effective_permissions: resp.effective_permissions,
            budget: resp.budget.map(BudgetInfo::from),
        }
    }
}

/// Info about a client's budget.
#[derive(Clone, uniffi::Record)]
pub struct BudgetInfo {
    /// The client's spending limit, including fees, denominated in `currency`,
    /// as a decimal string.
    pub limit: String,
    /// The currency of `limit` and `spendable`: `"sats"` for bitcoin, or an
    /// ISO 4217 code like `"USD"`.
    pub currency: String,
    /// How often the limit resets. Resets happen at the start of each day,
    /// week, month, or year, and weeks start on Sunday. `None` means the
    /// limit never resets, so the limit applies to the client's total
    /// spending.
    pub reset_interval: Option<BudgetResetInterval>,
    /// The number of days, weeks, months, or years between resets, whichever
    /// `reset_interval` specifies. Always >= 1. `None` means the limit never
    /// resets.
    pub interval_count: Option<u8>,
    /// The timezone in which resets are computed, as a UTC offset in minutes,
    /// e.g. `-300` for UTC-05:00. `None` means the limit never resets.
    pub utc_offset_mins: Option<i32>,
    /// When the limit next resets (milliseconds since the UNIX epoch).
    /// `None` means the limit never resets.
    pub next_reset_ms: Option<u64>,
    /// How much the client can spend right now, denominated in `currency`, as
    /// a decimal string.
    pub spendable: String,
}

impl From<SdkBudgetInfo> for BudgetInfo {
    fn from(info: SdkBudgetInfo) -> Self {
        let (limit, currency) = flat_amount(info.limit);
        let (spendable, _) = flat_amount(info.spendable);
        let (reset_interval, interval_count, utc_offset_mins, next_reset_ms) =
            match info.reset {
                Some(reset) => (
                    Some(BudgetResetInterval::from(reset.interval)),
                    Some(reset.interval_count),
                    Some(reset.utc_offset_mins),
                    Some(reset.next_reset.to_millis()),
                ),
                None => (None, None, None, None),
            };
        Self {
            limit,
            currency,
            reset_interval,
            interval_count,
            utc_offset_mins,
            next_reset_ms,
            spendable,
        }
    }
}

/// A budget amount as a decimal string and its currency.
fn flat_amount(amount: SdkBitcoinOrFiat) -> (String, String) {
    match amount {
        SdkBitcoinOrFiat::Bitcoin(amount) =>
            (amount.sats().to_string(), "sats".to_owned()),
        SdkBitcoinOrFiat::Fiat { amount, currency } =>
            (amount.to_string(), currency),
    }
}

/// How often a budget's limit resets.
#[derive(Clone, uniffi::Enum)]
pub enum BudgetResetInterval {
    Daily,
    /// Weeks start on Sunday.
    Weekly,
    Monthly,
    Yearly,
}

impl From<BudgetResetInterval> for SdkBudgetResetInterval {
    fn from(interval: BudgetResetInterval) -> Self {
        match interval {
            BudgetResetInterval::Daily => Self::Daily,
            BudgetResetInterval::Weekly => Self::Weekly,
            BudgetResetInterval::Monthly => Self::Monthly,
            BudgetResetInterval::Yearly => Self::Yearly,
        }
    }
}

impl From<SdkBudgetResetInterval> for BudgetResetInterval {
    fn from(interval: SdkBudgetResetInterval) -> Self {
        match interval {
            SdkBudgetResetInterval::Daily => Self::Daily,
            SdkBudgetResetInterval::Weekly => Self::Weekly,
            SdkBudgetResetInterval::Monthly => Self::Monthly,
            SdkBudgetResetInterval::Yearly => Self::Yearly,
        }
    }
}

/// A budget as flat FFI params.
struct BudgetArgs {
    limit: Option<String>,
    currency: Option<String>,
    reset_interval: Option<BudgetResetInterval>,
    interval_count: Option<u8>,
    utc_offset_mins: Option<i32>,
}

impl BudgetArgs {
    fn budget(self) -> anyhow::Result<Option<SdkBudget>> {
        match (self.limit()?, self.reset()?) {
            (Some(limit), reset) => Ok(Some(SdkBudget { limit, reset })),
            (None, None) => Ok(None),
            (None, Some(_)) =>
                Err(anyhow!("budget_reset_interval requires budget_limit")),
        }
    }

    fn limit(&self) -> anyhow::Result<Option<SdkBitcoinOrFiat>> {
        let (limit, currency) = match (&self.limit, &self.currency) {
            (None, None) => return Ok(None),
            (Some(limit), Some(currency)) => (limit, currency),
            _ => bail!("Set budget_limit and budget_currency together"),
        };
        let limit = Decimal::from_str(limit)
            .map_err(|e| anyhow!("Invalid budget_limit: {e}"))?;
        if currency == "sats" {
            let sats = SdkAmount::try_from_sats(limit)
                .context("Invalid sats budget_limit")?;
            return Ok(Some(SdkBitcoinOrFiat::Bitcoin(sats)));
        }
        ensure!(
            currency != "BTC",
            "Bitcoin budgets are denominated in sats; pass budget_currency \
             \"sats\""
        );
        Ok(Some(SdkBitcoinOrFiat::Fiat {
            amount: limit,
            currency: currency.clone(),
        }))
    }

    fn reset(&self) -> anyhow::Result<Option<SdkBudgetReset>> {
        let Some(interval) = self.reset_interval.clone() else {
            ensure!(
                self.interval_count.is_none() && self.utc_offset_mins.is_none(),
                "budget_interval_count and budget_utc_offset_mins require \
                 budget_reset_interval"
            );
            return Ok(None);
        };
        Ok(Some(SdkBudgetReset {
            interval: SdkBudgetResetInterval::from(interval),
            interval_count: self.interval_count,
            utc_offset_mins: self.utc_offset_mins,
        }))
    }
}

// ===================== //
// --- User settings --- //
// ===================== //

/// The user's node settings.
#[derive(Clone, uniffi::Record)]
pub struct UserSettings {
    /// Where auto-withdrawals are sent. `None` if not set.
    pub auto_withdraw_destination: Option<AutoWithdrawDestination>,
    /// Whether auto-withdrawals are paused.
    pub auto_withdraw_paused: bool,
    /// The total balance, in satoshis, above which auto-withdrawal runs. At
    /// least 100,000. `None` if not set.
    pub auto_withdraw_threshold_sats: Option<u64>,
    /// The preferred fiat currency, as an ISO 4217 code. `None` if never set.
    pub preferred_fiat_currency: Option<String>,
}

impl From<SdkUserSettings> for UserSettings {
    fn from(settings: SdkUserSettings) -> Self {
        Self {
            auto_withdraw_destination: settings
                .auto_withdraw_destination
                .map(AutoWithdrawDestination::from),
            auto_withdraw_paused: settings.auto_withdraw_paused,
            auto_withdraw_threshold_sats: settings
                .auto_withdraw_threshold
                .map(|amt| amt.sats_u64()),
            preferred_fiat_currency: settings.preferred_fiat_currency,
        }
    }
}

/// Where auto-withdrawals are sent.
#[derive(Clone, uniffi::Enum)]
pub enum AutoWithdrawDestination {
    /// A fixed on-chain address, valid for the node's network. Every
    /// withdrawal pays the same address.
    Address { address: String },
    /// Unknown destination from a newer version of node.
    Unknown,
}

impl From<SdkAutoWithdrawDestination> for AutoWithdrawDestination {
    fn from(destination: SdkAutoWithdrawDestination) -> Self {
        match destination {
            SdkAutoWithdrawDestination::Address { address } => Self::Address {
                address: address.assume_checked_ref().to_string(),
            },
            SdkAutoWithdrawDestination::Unknown => Self::Unknown,
        }
    }
}

impl TryFrom<AutoWithdrawDestination> for SdkAutoWithdrawDestination {
    type Error = anyhow::Error;

    fn try_from(destination: AutoWithdrawDestination) -> anyhow::Result<Self> {
        match destination {
            AutoWithdrawDestination::Address { address } => {
                let address = SdkAddress::from_str(&address)
                    .context("Invalid address")?;
                Ok(Self::Address { address })
            }
            AutoWithdrawDestination::Unknown => Ok(Self::Unknown),
        }
    }
}
