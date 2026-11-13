use std::{
    cmp::Ordering, collections::HashMap, path::PathBuf, sync::Mutex,
    time::Duration,
};

use anyhow::{Context, anyhow, ensure};
use bitcoin::address::NetworkUnchecked;
use lexe_api::{
    def::{UserBackendApi, UserGatewayApi, UserNodeRunApi},
    models::command::{self, GetUpdatedPayments, PaymentIdStruct},
    revocable_clients,
    types::{
        bounded_string::BoundedString,
        payments::{
            PaymentCreatedIndex, PaymentDirection, PaymentId, PaymentKind,
            PaymentRail, PaymentStatus,
        },
        username::{Username, UsernameStruct},
    },
};
use lexe_common::{
    api::{
        auth::{
            UserSignupRequestWire, UserSignupRequestWireV1,
            UserSignupRequestWireV2,
        },
        user::NodePkProof,
    },
    constants::{self, timeout::user_node_run_api::pay},
    ln::{amount::Amount, channel::UserChannelId, network::Network},
};
use lexe_crypto::rng::SysRng;
use lexe_node_client::client::{GatewayClient, NodeClient};
use lexe_payment_uri::{
    self, Bip321Uri, ClaimMethod, EmailLikeAddress, Lnurl, PaymentMethod,
    PaymentUri, PaymentUriMethod, PaymentUriMethods,
    bip353::{self, Bip353Client},
    lnurl::LnurlClient,
};
use tokio::sync::OnceCell;
use tracing::{debug, info, instrument, warn};

use crate::{
    config::{
        WalletEnvConfig, WalletEnvDbConfig, WalletUserConfig,
        WalletUserDbConfig,
    },
    payments_bus::{PaymentsBus, WalletUpdatesApi},
    types::{
        auth::{ClientCredentials, CredentialsRef, RootSeed, UserPk},
        command::{
            AnalyzeRequest, AnalyzeResponse, BudgetInfo, CancelPaymentRequest,
            CashAppBuyRequest, CashAppBuyResponse, ChannelDetails,
            CheckAddressResponse, ClaimableDetails, ClientInfo,
            ClientInfoResponse, CloseChannelRequest, CreateClientRequest,
            CreateClientResponse, CreateInvoiceRequest, CreateInvoiceResponse,
            CreateOfferRequest, CreateOfferResponse, CreatePayerProofRequest,
            CreatePayerProofResponse, GetClientInfoResponse,
            GetExclusiveAddressResponse, GetHumanBitcoinAddressResponse,
            GetNextUnusedAddressResponse, GetPaymentByIdRequest,
            GetPaymentRequest, GetPaymentResponse, GetUpdatedPaymentsRequest,
            GetUpdatedPaymentsResponse, ListChannelsResponse,
            ListClientsResponse, ListPaymentsResponse, NodeInfo,
            OpenChannelRequest, OpenChannelResponse, PayInvoiceRequest,
            PayLnurlRequest, PayOfferRequest, PayOnchainPreflightRequest,
            PayOnchainPreflightResponse, PayOnchainRequest, PayRequest,
            PayableDetails, PaymentSyncSummary, RevokeClientRequest,
            UpdateClientRequest, UpdatePersonalNoteRequest,
            UpdateUserSettingsRequest, UserSettings, WaitForNextPaymentRequest,
            WaitForNextPaymentResponse, WaitForPaymentUpdateRequest,
            WithdrawLnurlRequest,
        },
        payment::{
            OpaqueMetadata, Order, Payment, PaymentFilter, PaymentUpdatedIndex,
        },
    },
    unstable::{
        ffs::DiskFs, payments_db::PaymentsDb, provision, wallet_db::WalletDb,
    },
    wallet::payment_cache::PaymentCache,
};

/// Default number of payments per page.
const DEFAULT_LIST_LIMIT: usize = 100;

/// Top-level handle to a Lexe wallet.
pub struct LexeWallet {
    user_config: WalletUserConfig,

    store: WalletStore,
    payments_bus: OnceCell<PaymentsBus>,

    /// In-memory cache for [`Self::get_next_unused_address`].
    next_unused_address: Mutex<Option<CachedUnusedAddress>>,

    gateway_client: GatewayClient,
    node_client: NodeClient,
    bip353_client: Bip353Client,
    lnurl_client: LnurlClient,
}

/// Local stores for a wallet. If persistence is enabled, `Db` is used;
/// otherwise `Cache` is used.
enum WalletStore {
    /// A persisted local DB. Used by wallets created via `fresh`, `load`, or
    /// `load_or_fresh`.
    Db(Box<WalletDb<DiskFs>>),
    /// In-memory caches. Used by wallets created via `without_db`.
    Cache(Box<WalletCache>),
}

/// The in-memory stores of a wallet without local persistence.
struct WalletCache {
    payments: tokio::sync::RwLock<PaymentCache>,
    /// Each checked address's `synced_block_height`, kept only for this
    /// wallet's lifetime.
    address_synced_block_heights: Mutex<HashMap<bitcoin::Address, u32>>,
}

impl WalletStore {
    /// The `synced_block_height` from `address`'s last `check_address`.
    fn address_synced_block_height(
        &self,
        address: &bitcoin::Address,
    ) -> Option<u32> {
        match self {
            Self::Db(db) =>
                db.address_synced_block_height(&address.to_string()),
            Self::Cache(cache) => cache
                .address_synced_block_heights
                .lock()
                .unwrap()
                .get(address)
                .copied(),
        }
    }

    /// Record `address`'s `synced_block_height`, persisting it if this store
    /// is persistent.
    fn set_address_synced_block_height(
        &self,
        address: bitcoin::Address,
        synced_block_height: u32,
    ) -> anyhow::Result<()> {
        match self {
            Self::Db(db) => db.set_address_synced_block_height(
                &address.to_string(),
                synced_block_height,
            ),
            Self::Cache(cache) => {
                cache
                    .address_synced_block_heights
                    .lock()
                    .unwrap()
                    .insert(address, synced_block_height);
                Ok(())
            }
        }
    }
}

/// A cached [`get_next_unused_address`] result, along with the latest payment
/// update index at fetch time.
///
/// [`get_next_unused_address`]: LexeWallet::get_next_unused_address
struct CachedUnusedAddress {
    address: bitcoin::Address<bitcoin::address::NetworkUnchecked>,
    latest_update: Option<PaymentUpdatedIndex>,
}

// TODO(max): Consider what happens if someone provides *both* a client
// credential and a root seed for the same user. Do we need locks for the dbs?

impl LexeWallet {
    // --- Constructors --- //

    /// Create a fresh [`LexeWallet`], deleting any existing database state for
    /// this user. Data for other users and environments is not affected.
    ///
    /// It is recommended to always pass the same `lexe_data_dir`,
    /// regardless of which environment we're in (dev/staging/prod) and which
    /// user this [`LexeWallet`] is for. Users and environments will not
    /// interfere with each other as all data is namespaced internally.
    /// Defaults to `~/.lexe` if not specified.
    #[instrument(skip_all, name = "(fresh)")]
    pub fn fresh(
        env_config: WalletEnvConfig,
        credentials: CredentialsRef<'_>,
        lexe_data_dir: Option<PathBuf>,
    ) -> anyhow::Result<Self> {
        let lexe_data_dir =
            lexe_data_dir.map_or_else(crate::default_lexe_data_dir, Ok)?;
        let env_db_config =
            WalletEnvDbConfig::new(env_config.wallet_env, lexe_data_dir);
        let user_db_config =
            WalletUserDbConfig::from_credentials(credentials, env_db_config)?;

        let db = WalletDb::fresh(user_db_config)
            .context("Failed to create fresh wallet db")?;

        let (
            user_config,
            gateway_client,
            node_client,
            bip353_client,
            lnurl_client,
        ) = Self::build_clients(env_config, credentials)?;

        Ok(Self {
            user_config,
            store: WalletStore::Db(Box::new(db)),
            payments_bus: OnceCell::new(),
            next_unused_address: Mutex::new(None),
            gateway_client,
            node_client,
            bip353_client,
            lnurl_client,
        })
    }

    /// Load an existing [`LexeWallet`] with persistence from `lexe_data_dir`.
    /// Returns [`None`] if no local data exists, in which case you should use
    /// [`fresh`] to create the wallet and local data cache.
    ///
    /// If you are authenticating with [`RootSeed`]s and this returns [`None`],
    /// you should call [`signup`] after creating the wallet if you're not sure
    /// whether the user has been signed up with Lexe.
    ///
    /// It is recommended to always pass the same `lexe_data_dir`,
    /// regardless of which environment we're in (dev/staging/prod) and which
    /// user this [`LexeWallet`] is for. Users and environments will not
    /// interfere with each other as all data is namespaced internally.
    /// Defaults to `~/.lexe` if not specified.
    ///
    /// [`fresh`]: LexeWallet::fresh
    /// [`signup`]: LexeWallet::signup
    #[instrument(skip_all, name = "(load)")]
    pub fn load(
        env_config: WalletEnvConfig,
        credentials: CredentialsRef<'_>,
        lexe_data_dir: Option<PathBuf>,
    ) -> anyhow::Result<Option<Self>> {
        let lexe_data_dir =
            lexe_data_dir.map_or_else(crate::default_lexe_data_dir, Ok)?;
        let env_db_config =
            WalletEnvDbConfig::new(env_config.wallet_env, lexe_data_dir);
        let user_db_config =
            WalletUserDbConfig::from_credentials(credentials, env_db_config)?;

        let maybe_db = WalletDb::load(user_db_config)
            .context("Failed to load wallet db")?;
        let db = match maybe_db {
            Some(d) => d,
            None => return Ok(None),
        };

        let (
            user_config,
            gateway_client,
            node_client,
            bip353_client,
            lnurl_client,
        ) = Self::build_clients(env_config, credentials)?;

        Ok(Some(Self {
            user_config,
            store: WalletStore::Db(Box::new(db)),
            payments_bus: OnceCell::new(),
            next_unused_address: Mutex::new(None),
            gateway_client,
            node_client,
            bip353_client,
            lnurl_client,
        }))
    }

    /// Load an existing [`LexeWallet`] with persistence from `lexe_data_dir`,
    /// or create a fresh one if no local data exists. If you are authenticating
    /// with client credentials, this is generally what you want to use.
    ///
    /// It is recommended to always pass the same `lexe_data_dir`,
    /// regardless of which environment we're in (dev/staging/prod) and which
    /// user this [`LexeWallet`] is for. Users and environments will not
    /// interfere with each other as all data is namespaced internally.
    /// Defaults to `~/.lexe` if not specified.
    #[instrument(skip_all, name = "(load-or-fresh)")]
    pub fn load_or_fresh(
        env_config: WalletEnvConfig,
        credentials: CredentialsRef<'_>,
        lexe_data_dir: Option<PathBuf>,
    ) -> anyhow::Result<Self> {
        let lexe_data_dir =
            lexe_data_dir.map_or_else(crate::default_lexe_data_dir, Ok)?;
        let env_db_config =
            WalletEnvDbConfig::new(env_config.wallet_env, lexe_data_dir);
        let user_db_config =
            WalletUserDbConfig::from_credentials(credentials, env_db_config)?;

        let db = WalletDb::load_or_fresh(user_db_config)
            .context("Failed to load or create wallet db")?;

        let (
            user_config,
            gateway_client,
            node_client,
            bip353_client,
            lnurl_client,
        ) = Self::build_clients(env_config, credentials)?;

        Ok(Self {
            user_config,
            store: WalletStore::Db(Box::new(db)),
            payments_bus: OnceCell::new(),
            next_unused_address: Mutex::new(None),
            gateway_client,
            node_client,
            bip353_client,
            lnurl_client,
        })
    }

    /// Create a [`LexeWallet`] without any persistence. It is recommended to
    /// use [`fresh`] or [`load`] instead, to initialize with persistence.
    ///
    /// Node operations (invoices, payments, node info) work normally.
    /// Local payment cache operations ([`sync_payments`], [`list_payments`],
    /// [`clear_payments`]) are not available and will return an error.
    ///
    /// [`fresh`]: LexeWallet::fresh
    /// [`load`]: LexeWallet::load
    /// [`sync_payments`]: LexeWallet::sync_payments
    /// [`list_payments`]: LexeWallet::list_payments
    /// [`clear_payments`]: LexeWallet::clear_payments
    #[instrument(skip_all, name = "(without-db)")]
    pub fn without_db(
        env_config: WalletEnvConfig,
        credentials: CredentialsRef<'_>,
    ) -> anyhow::Result<Self> {
        let (
            user_config,
            gateway_client,
            node_client,
            bip353_client,
            lnurl_client,
        ) = Self::build_clients(env_config, credentials)?;

        Ok(Self {
            user_config,
            store: WalletStore::Cache(Box::new(WalletCache {
                payments: tokio::sync::RwLock::new(PaymentCache::new()),
                address_synced_block_heights: Mutex::new(HashMap::new()),
            })),
            payments_bus: OnceCell::new(),
            next_unused_address: Mutex::new(None),
            gateway_client,
            node_client,
            bip353_client,
            lnurl_client,
        })
    }

    /// Helper to construct the required clients.
    fn build_clients(
        env_config: WalletEnvConfig,
        credentials: CredentialsRef<'_>,
    ) -> anyhow::Result<(
        WalletUserConfig,
        GatewayClient,
        NodeClient,
        Bip353Client,
        LnurlClient,
    )> {
        let user_pk = credentials.user_pk().context(
            "Client credentials are out of date. \
             Please create a new one from within the Lexe wallet app.",
        )?;

        let user_config = WalletUserConfig {
            user_pk,
            env_config: env_config.clone(),
        };

        let gateway_client = GatewayClient::new(
            env_config.wallet_env.deploy_env,
            env_config.gateway_url.clone(),
            env_config.user_agent.clone(),
        )
        .context("Failed to build GatewayClient")?;

        let mut rng = SysRng::new();
        let node_client = NodeClient::new(
            &mut rng,
            env_config.wallet_env.use_sgx,
            env_config.wallet_env.deploy_env,
            gateway_client.clone(),
            credentials.to_unstable(),
        )
        .context("Failed to build NodeClient")?;

        let bip353_client = Bip353Client::new(bip353::GOOGLE_DOH_ENDPOINT)
            .context("Failed to build BIP353 client")?;

        let lnurl_client = LnurlClient::new(env_config.wallet_env.deploy_env)
            .context("Failed to build LNURL client")?;

        Ok((
            user_config,
            gateway_client,
            node_client,
            bip353_client,
            lnurl_client,
        ))
    }

    // --- Store helpers --- //

    /// Returns a reference to the [`WalletDb`], or an error if local
    /// persistence is disabled for this wallet.
    fn require_db(&self) -> anyhow::Result<&WalletDb<DiskFs>> {
        match &self.store {
            WalletStore::Db(db) => Ok(db),
            WalletStore::Cache(_) =>
                Err(anyhow!("Local persistence is disabled for this wallet")),
        }
    }

    /// Returns a reference to the [`PaymentsDb`], or an error if local
    /// persistence is disabled for this wallet.
    fn require_payments_db(&self) -> anyhow::Result<&PaymentsDb<DiskFs>> {
        self.require_db().map(WalletDb::payments_db)
    }

    async fn payments_bus(&self) -> anyhow::Result<&PaymentsBus> {
        self.payments_bus
            .get_or_try_init(|| async {
                let latest_update = self.latest_payment_update().await?;
                Ok(PaymentsBus::new(latest_update))
            })
            .await
    }

    /// From the local db if we have one, otherwise from the gateway.
    async fn latest_payment_update(
        &self,
    ) -> anyhow::Result<Option<PaymentUpdatedIndex>> {
        match self.payments_db() {
            Some(payments_db) => Ok(payments_db.latest_updated_index()),
            None => self.node_client.latest_payment_update().await,
        }
    }

    // --- DB accessors (unstable) --- //

    /// Returns `true` if local persistence is enabled for this wallet.
    pub fn persistence_enabled(&self) -> bool {
        matches!(self.store, WalletStore::Db(_))
    }

    /// Get a reference to the [`WalletDb`].
    ///
    /// Returns [`None`] if local persistence is disabled for this wallet.
    #[cfg(feature = "unstable")]
    pub fn db(&self) -> Option<&WalletDb<DiskFs>> {
        self.require_db().ok()
    }

    cfg_if::cfg_if! {
        if #[cfg(feature = "unstable")] {
            /// Get a reference to the payments database.
            /// This is the primary data source for constructing a payments
            /// list UI.
            ///
            /// Returns [`None`] if local persistence is disabled for this
            /// wallet.
            pub fn payments_db(&self) -> Option<&PaymentsDb<DiskFs>> {
                match &self.store {
                    WalletStore::Db(db) => Some(db.payments_db()),
                    WalletStore::Cache(_) => None,
                }
            }
        } else {
            /// Get a reference to the payments database.
            /// This is the primary data source for constructing a payments
            /// list UI.
            ///
            /// Returns [`None`] if local persistence is disabled for this
            /// wallet.
            pub(crate) fn payments_db(&self) -> Option<&PaymentsDb<DiskFs>> {
                match &self.store {
                    WalletStore::Db(db) => Some(db.payments_db()),
                    WalletStore::Cache(_) => None,
                }
            }
        }
    }

    // --- Client accessors --- //

    /// Get a reference to the user's wallet configuration.
    pub fn user_config(&self) -> &WalletUserConfig {
        &self.user_config
    }

    /// Get a reference to the [`GatewayClient`].
    #[cfg(feature = "unstable")]
    pub fn gateway_client(&self) -> &GatewayClient {
        &self.gateway_client
    }

    /// Get a reference to the [`NodeClient`].
    #[cfg(feature = "unstable")]
    pub fn node_client(&self) -> &NodeClient {
        &self.node_client
    }

    /// Get a reference to the [`Bip353Client`].
    #[cfg(feature = "unstable")]
    pub fn bip353_client(&self) -> &Bip353Client {
        &self.bip353_client
    }

    /// Get a reference to the [`LnurlClient`].
    #[cfg(feature = "unstable")]
    pub fn lnurl_client(&self) -> &LnurlClient {
        &self.lnurl_client
    }

    // --- Node management --- //

    /// Registers this user with Lexe, then provisions the node.
    /// This method must be called after the user's [`LexeWallet`] has been
    /// created for the first time, otherwise subsequent requests will fail.
    ///
    /// It is only necessary to call this method once, ever, per user, but it
    /// is also okay to call this method even if the user has already been
    /// signed up; in other words, this method is idempotent.
    ///
    /// After a successful signup, make sure the user's root seed has been
    /// persisted somewhere! Without access to their root seed, your user will
    /// lose their funds forever. If adding Lexe to a broader wallet, a good
    /// strategy is to derive Lexe's [`RootSeed`] from your own root seed.
    ///
    /// - `partner_pk`: Set to your company's [`UserPk`] to earn a share of this
    ///   wallet's fees.
    #[instrument(skip_all, name = "(signup)")]
    pub async fn signup(
        &self,
        root_seed: &RootSeed,
        partner_pk: Option<UserPk>,
    ) -> anyhow::Result<()> {
        let allow_gvfs_access = false;
        let backup_password = None;
        let google_auth_code = None;

        self.signup_inner(
            root_seed,
            partner_pk,
            allow_gvfs_access,
            backup_password,
            google_auth_code,
        )
        .await
    }

    /// [`signup`](Self::signup) but with extra parameters generally only used
    /// by the Lexe App.
    #[cfg(feature = "unstable")]
    #[instrument(skip_all, name = "(signup-custom)")]
    pub async fn signup_custom(
        &self,
        root_seed: &RootSeed,
        partner_pk: Option<UserPk>,
        allow_gvfs_access: bool,
        backup_password: Option<&str>,
        google_auth_code: Option<String>,
    ) -> anyhow::Result<()> {
        self.signup_inner(
            root_seed,
            partner_pk,
            allow_gvfs_access,
            backup_password,
            google_auth_code,
        )
        .await
    }

    // Inner implementation shared by both stable and unstable APIs.
    #[cfg_attr(not(feature = "unstable"), allow(dead_code))]
    async fn signup_inner(
        &self,
        root_seed: &RootSeed,
        partner_pk: Option<UserPk>,
        allow_gvfs_access: bool,
        backup_password: Option<&str>,
        google_auth_code: Option<String>,
    ) -> anyhow::Result<()> {
        // Derive keys and build signup request
        let user_key_pair = root_seed.unstable().derive_user_key_pair();
        let node_key_pair = root_seed.unstable().derive_node_key_pair();
        let node_pk_proof = NodePkProof::sign(&node_key_pair);

        let signup_req = UserSignupRequestWire::V2(UserSignupRequestWireV2 {
            v1: UserSignupRequestWireV1::new(node_pk_proof),
            partner: partner_pk.map(UserPk::unstable),
        });
        let signed_signup_req = user_key_pair
            .sign_struct(&signup_req)
            .map(|(_buf, signed)| signed)
            .expect("Should never fail to serialize UserSignupRequestWire");

        // Register with backend
        self.gateway_client
            .signup_v2(&signed_signup_req)
            .await
            .context("Failed to signup user")?;

        // Encrypt seed if backup password provided.
        // NOTE: This is very slow; 600K HMAC iterations!
        let encrypted_seed = backup_password
            .map(|password| root_seed.password_encrypt(password))
            .transpose()
            .context("Could not encrypt root seed under password")?;

        // Initial provisioning
        let credentials = CredentialsRef::from(root_seed);
        self.provision_inner(
            credentials,
            allow_gvfs_access,
            encrypted_seed,
            google_auth_code,
        )
        .await
        .context("Initial provision failed")?;

        Ok(())
    }

    /// Ensures the wallet is provisioned to all recent trusted releases.
    /// This should be called every time the wallet is loaded, to ensure the
    /// node is running the most up-to-date enclave software.
    ///
    /// This fetches the current enclaves from the gateway, computes which
    /// releases need to be provisioned, and provisions them.
    #[instrument(skip_all, name = "(provision)")]
    pub async fn provision(
        &self,
        credentials: CredentialsRef<'_>,
    ) -> anyhow::Result<()> {
        self.provision_inner(
            credentials,
            false, // allow_gvfs_access
            None,  // encrypted_seed
            None,  // google_auth_code
        )
        .await
    }

    /// [`provision`](Self::provision) but with extra parameters generally only
    /// used by the Lexe App.
    #[cfg(feature = "unstable")]
    #[instrument(skip_all, name = "(provision-custom)")]
    pub async fn provision_custom(
        &self,
        credentials: CredentialsRef<'_>,
        allow_gvfs_access: bool,
        encrypted_seed: Option<Vec<u8>>,
        google_auth_code: Option<String>,
    ) -> anyhow::Result<()> {
        self.provision_inner(
            credentials,
            allow_gvfs_access,
            encrypted_seed,
            google_auth_code,
        )
        .await
    }

    // Inner implementation shared by both stable and unstable APIs.
    #[cfg_attr(not(feature = "unstable"), allow(dead_code))]
    async fn provision_inner(
        &self,
        credentials: CredentialsRef<'_>,
        allow_gvfs_access: bool,
        encrypted_seed: Option<Vec<u8>>,
        google_auth_code: Option<String>,
    ) -> anyhow::Result<()> {
        // Only RootSeed can sign; delegated provisioning not implemented yet.
        let CredentialsRef::RootSeed(_root_seed_ref) = credentials else {
            return Err(anyhow!(
                "Delegated provisioning is not implemented yet"
            ));
        };

        let wallet_env = self.user_config.env_config.wallet_env;

        // Get a bearer token for authentication.
        let token = self
            .node_client
            .get_gateway_proxy_token()
            .await
            .context("Could not get bearer token")?;

        // Build request with our trusted measurements.
        let req = command::EnclavesToProvisionRequest {
            trusted_measurements: provision::LATEST_TRUSTED_MEASUREMENTS
                .clone(),
        };

        let enclaves_to_provision = self
            .gateway_client
            .enclaves_to_provision(&req, token)
            .await
            .context("Could not fetch enclaves to provision")?;

        // Client-side verification: ensure backend only returned enclaves we
        // trust. Skip in dev mode since measurements are mocked.
        if wallet_env.deploy_env.is_staging_or_prod() {
            let all_trusted =
                enclaves_to_provision.enclaves.iter().all(|enclave| {
                    provision::LATEST_TRUSTED_MEASUREMENTS
                        .contains(&enclave.measurement)
                });
            ensure!(all_trusted, "Backend returned untrusted enclaves:");
        }

        if enclaves_to_provision.enclaves.is_empty() {
            debug!("Already provisioned to all recent releases");
            return Ok(());
        }

        info!("Provisioning enclaves: {enclaves_to_provision}");

        match credentials {
            CredentialsRef::RootSeed(root_seed_ref) => {
                let root_seed = provision::clone_root_seed(root_seed_ref);

                provision::provision_all(
                    self.node_client.clone(),
                    enclaves_to_provision.enclaves,
                    root_seed,
                    wallet_env,
                    google_auth_code,
                    allow_gvfs_access,
                    encrypted_seed,
                )
                .await
                .context("Root seed provision_all failed")?;
            }
            // TODO(max): Implement delegated provisioning
            CredentialsRef::ClientCredentials(_) =>
                return Err(anyhow!(
                    "Delegated provisioning is not implemented yet"
                )),
        }

        Ok(())
    }

    /// Get information about this Lexe node, including balance and channels.
    #[instrument(skip_all, name = "(node-info)")]
    pub async fn node_info(&self) -> anyhow::Result<NodeInfo> {
        self.node_client
            .node_info()
            .await
            .map(NodeInfo::from)
            .context("Failed to get node info")
    }

    // --- Paying and receiving Bitcoin --- //

    /// Get information about a Bitcoin or Lightning payment string, including:
    /// - `payable`: The payable string encoding the payment method.
    /// - `method`: The [`PaymentMethod`] struct encapsulating information
    ///   specific to the payment method (e.g. payment hash, metadata, etc...)
    /// - `amount`/`min_amount`/`max_amount`: The amount constraints requested
    ///   by the receiver.
    ///
    /// See [`PayableDetails`] for all fields.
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
    /// Within the encodings, the following payment methods are supported:
    ///   - BOLT 11 invoice
    ///   - BOLT 12 offer
    ///   - Bitcoin address
    ///   - Lightning Address
    ///   - LNURL
    // Sync the encodings list with `pay`
    #[instrument(skip_all, name = "(analyze)")]
    pub async fn analyze(
        &self,
        req: AnalyzeRequest,
    ) -> anyhow::Result<AnalyzeResponse> {
        let network = self.user_config().env_config.wallet_env.network;
        let payment_uri = PaymentUri::parse(&req.payment_string)?;

        let PaymentUriMethods {
            payment_methods,
            claim_methods,
            auth_methods,
        } = lexe_payment_uri::resolve(
            &self.bip353_client,
            &self.lnurl_client,
            network,
            payment_uri,
        )
        .await
        .context("Failed to resolve payment methods.")?;
        if payment_methods.is_empty() && claim_methods.is_empty() {
            let kind = auth_methods
                .first()
                .expect("resolve() ensures at least one method")
                .kind();
            return Err(anyhow!(
                "Not a payment string: it is a {kind} request"
            ));
        }

        let payables = payment_methods
            .into_iter()
            .map(|method| match &method {
                PaymentMethod::Onchain {
                    address,
                    amount,
                    label,
                    message,
                } => {
                    let amount = *amount;
                    let payable = if amount.is_some()
                        || label.is_some()
                        || message.is_some()
                    {
                        let bip_321_uri = Bip321Uri {
                            onchain: vec![address.clone().into_unchecked()],
                            amount,
                            label: label.clone(),
                            message: message.clone(),
                            ..Default::default()
                        };
                        bip_321_uri.to_string()
                    } else {
                        address.to_string()
                    };

                    let description = message.to_owned();
                    let min_amount = None;
                    let max_amount = None;
                    let expires_at = None;

                    PayableDetails {
                        payable,
                        method,
                        description,
                        amount,
                        min_amount,
                        max_amount,
                        expires_at,
                    }
                }
                PaymentMethod::Invoice {
                    invoice,
                    lud12_comment,
                } => {
                    // Keep the LUD-12 comment so `pay` records it
                    let payable = match lud12_comment {
                        None => invoice.to_string(),
                        Some(_) => {
                            let bip_321_uri = Bip321Uri {
                                invoice: Some(invoice.clone()),
                                lud12_comment: lud12_comment.clone(),
                                ..Default::default()
                            };
                            bip_321_uri.to_string()
                        }
                    };
                    let description =
                        invoice.description_str().map(str::to_owned);
                    let amount = invoice.amount();
                    let min_amount = None;
                    let max_amount = None;
                    let expires_at = invoice.expires_at().ok();

                    PayableDetails {
                        payable,
                        method,
                        description,
                        amount,
                        min_amount,
                        max_amount,
                        expires_at,
                    }
                }
                PaymentMethod::Offer {
                    offer,
                    bip321_amount,
                    human_bitcoin_address: _,
                } => {
                    let payable = match bip321_amount {
                        None => offer.to_string(),
                        Some(amount) => {
                            let bip_321_uri = Bip321Uri {
                                amount: Some(*amount),
                                offer: Some(offer.clone()),
                                ..Default::default()
                            };
                            bip_321_uri.to_string()
                        }
                    };

                    let description = offer.description().map(str::to_owned);
                    let amount = *bip321_amount;
                    let min_amount = amount
                        .is_none()
                        .then_some(offer.min_amount())
                        .flatten();
                    let max_amount = None;
                    let expires_at = offer.expires_at();

                    PayableDetails {
                        payable,
                        method,
                        description,
                        amount,
                        min_amount,
                        max_amount,
                        expires_at,
                    }
                }
                PaymentMethod::LnurlPay {
                    pay_request,
                    lnurl,
                    lightning_address: _,
                } => {
                    let payable = lnurl.to_string();
                    let description = pay_request
                        .metadata
                        .long_description
                        .to_owned()
                        .or_else(|| {
                            Some(pay_request.metadata.description.to_owned())
                        });
                    let amount = None;
                    let min_amount = Some(pay_request.min_sendable);
                    let max_amount = Some(pay_request.max_sendable);
                    let expires_at = None;

                    PayableDetails {
                        payable,
                        method,
                        description,
                        amount,
                        min_amount,
                        max_amount,
                        expires_at,
                    }
                }
            })
            .collect();

        let claimables = claim_methods
            .into_iter()
            .map(|method| match &method {
                ClaimMethod::LnurlWithdraw {
                    lnurl,
                    withdraw_request,
                } => {
                    let claimable = lnurl.to_string();
                    let description =
                        Some(withdraw_request.default_description.to_owned());
                    let min_amount = Some(withdraw_request.min_withdrawable);
                    let max_amount = Some(withdraw_request.max_withdrawable);

                    ClaimableDetails {
                        claimable,
                        method,
                        description,
                        min_amount,
                        max_amount,
                    }
                }
            })
            .collect();

        Ok(AnalyzeResponse {
            payables,
            claimables,
        })
    }

    /// Pay any string which encodes a Bitcoin or Lightning payment method.
    ///
    /// If there exist multiple encoded payment methods, one best recommended
    /// payment method will be chosen.
    ///
    /// Returns the resulting [`Payment`] once it reaches a terminal state
    /// (completed or failed). Exception: onchain sends return immediately with
    /// the payment still in `Pending` state, since on-chain confirmation takes
    /// ~1 hour.
    ///
    /// For finer control over how to pay, consider first using
    /// [`analyze`](Self::analyze) to resolve the contents of the
    /// payable string, then invoking the specific `pay` function for the
    /// payment method of choice: [`pay_invoice`](Self::pay_invoice),
    /// [`pay_offer`](Self::pay_offer), etc.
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
    // Sync the encodings list with `analyze`
    #[instrument(skip_all, name = "(pay)")]
    pub async fn pay(&self, req: PayRequest) -> anyhow::Result<Payment> {
        let PayRequest {
            payable,
            amount,
            message,
            personal_note,
            metadata,
            fee_limit,
        } = req;

        // Validate note fields against Lexe's limits before any resolution
        let message = message
            .map(BoundedString::new)
            .transpose()
            .context("Invalid message")?;
        let personal_note = personal_note
            .map(BoundedString::new)
            .transpose()
            .context("Invalid personal note")?;

        // Parse the string
        let payment_uri = PaymentUri::parse(&payable)
            .context("Failed to parse payable string")?;

        // Error messages tied to the method can appear unrelated to the og URI;
        // "I analyzed LNURL, why is it talking about BOLT11 invoice?"
        let uri_err_context = match &payment_uri {
            PaymentUri::Bip321Uri(_) => "Failed to pay BIP321 URL",
            PaymentUri::LightningUri(_) => "Failed to pay Lightning URI",
            PaymentUri::Invoice(_) => "Failed to pay invoice",
            PaymentUri::Offer(_) => "Failed to pay offer",
            PaymentUri::Address(_) => "Failed to pay onchain address",
            PaymentUri::EmailLikeAddress(_) =>
                "Failed to pay HBA or Lightning Address",
            PaymentUri::Lnurl(_) => "Failed to pay LNURL",
            PaymentUri::LexeConnect(_) =>
                return Err(anyhow!("A LexeConnect request is not payable")),
            PaymentUri::LexePayUrl(_) | PaymentUri::LexeUri(_) =>
                "Failed to pay Lexe link",
        };

        // Resolve into best payment method
        let bip353_client = &self.bip353_client;
        let lnurl_client = &self.lnurl_client;
        let network = self.user_config().env_config.wallet_env.network;
        let best_payment_method = lexe_payment_uri::resolve_best(
            bip353_client,
            lnurl_client,
            network,
            payment_uri,
        )
        .await?
        .payment_method
        .context("No payment method found")?;

        // Validate and pay via the method-specific `pay_*` function
        self.pay_inner(
            best_payment_method,
            amount,
            message,
            personal_note,
            metadata,
            fee_limit,
        )
        .await
        .context(uri_err_context)
    }

    /// Pay the given [`PaymentMethod`] and return the resulting [`Payment`].
    //
    // This fn is extracted only so we can add uri_err_context above.
    async fn pay_inner(
        &self,
        best_method: PaymentMethod,
        amount: Option<Amount>,
        message: Option<BoundedString>,
        personal_note: Option<BoundedString>,
        metadata: Option<OpaqueMetadata>,
        fee_limit: Option<Amount>,
    ) -> anyhow::Result<Payment> {
        match best_method {
            PaymentMethod::Invoice {
                invoice,
                lud12_comment,
            } => {
                let fallback_amount = match (invoice.amount(), amount) {
                    (Some(amt), Some(given)) if amt != given =>
                        return Err(anyhow!(
                            "Given amount ({given} sats) doesn't match invoice \
                             amount ({amt} sats)"
                        )),
                    (Some(_), _) => None,
                    (None, Some(amt)) => Some(amt),
                    (None, None) =>
                        return Err(anyhow!(
                            "A payment amount must be provided for amountless \
                             invoices"
                        )),
                };

                if message.is_some() {
                    warn!(
                        "BOLT 11 invoices do not support messages. \
                         The recipient will not see your message."
                    );
                }

                // TODO(nicole): Consider reusing the preflighted route by
                // having `analyze` return a `state` field for the caller to
                // pass back into `pay`.
                let req = PayInvoiceRequest {
                    invoice,
                    fallback_amount,
                    lud12_comment,
                    personal_note: personal_note.map(BoundedString::into_inner),
                    partner_pk: None,
                    partner_prop_fee: None,
                    partner_base_fee: None,
                    metadata,
                    fee_limit,
                };
                self.pay_invoice(req).await
            }
            PaymentMethod::LnurlPay {
                pay_request,
                lnurl: _,
                lightning_address: _,
            } => {
                let amount = amount.context(
                    "A payment amount must be provided for LNURL payments",
                )?;

                let pay_req = PayLnurlRequest {
                    lnurl: None,
                    pay_request: Some(pay_request),
                    amount,
                    message: message.map(BoundedString::into_inner),
                    personal_note: personal_note.map(BoundedString::into_inner),
                    partner_pk: None,
                    partner_prop_fee: None,
                    partner_base_fee: None,
                    metadata,
                    fee_limit,
                };
                self.pay_lnurl(pay_req).await
            }
            PaymentMethod::Offer {
                offer,
                bip321_amount,
                human_bitcoin_address: _,
            } => {
                let amount = match (bip321_amount, amount) {
                    (Some(amt), Some(given)) if amt != given =>
                        return Err(anyhow!(
                            "Given amount ({given} sats) doesn't match bip321 \
                             amount ({amt} sats)"
                        )),
                    (Some(amt), _) | (None, Some(amt)) => amt,
                    (None, None) =>
                        return Err(anyhow!(
                            "A payment amount must be provided for offers \
                             without a bip321-specified amount"
                        )),
                };

                if let Some(min_amount) = offer.min_amount() {
                    ensure!(
                        min_amount <= amount,
                        "Given amount ({amount} sats) should be higher than the \
                         receiver's requested minimum amount: {min_amount} sats"
                    );
                }

                let pay_req = PayOfferRequest {
                    offer,
                    amount,
                    client_payment_id: None,
                    message: message.map(BoundedString::into_inner),
                    personal_note: personal_note.map(BoundedString::into_inner),
                    metadata,
                    fee_limit,
                };
                self.pay_offer(pay_req).await
            }
            PaymentMethod::Onchain {
                amount: onchain_amount,
                address,
                ..
            } => {
                if message.is_some() {
                    warn!(
                        "On-chain payments do not support messages. \
                         The recipient will not see your message."
                    );
                }

                let amount = match (onchain_amount, amount) {
                    (Some(amt), Some(given)) if amt != given =>
                        return Err(anyhow!(
                            "Given amount ({given} sats) doesn't match bip321 \
                             amount ({amt} sats)"
                        )),
                    (Some(amt), _) | (None, Some(amt)) => amt,
                    (None, None) =>
                        return Err(anyhow!(
                            "A payment amount must be provided for on-chain \
                             methods that don't suggest an amount"
                        )),
                };

                let pay_req = PayOnchainRequest {
                    address: address.into_unchecked(),
                    amount,
                    priority: None,
                    client_payment_id: None,
                    personal_note: personal_note.map(BoundedString::into_inner),
                    metadata,
                    fee_limit,
                };
                self.pay_onchain(pay_req).await
            }
        }
    }

    /// Create a BOLT 11 invoice to receive a Lightning payment.
    #[instrument(skip_all, name = "(create-invoice)")]
    pub async fn create_invoice(
        &self,
        req: CreateInvoiceRequest,
    ) -> anyhow::Result<CreateInvoiceResponse> {
        let req = command::CreateInvoiceRequest::try_from(req)?;
        let resp = self
            .node_client
            .create_invoice(req)
            .await
            .context("Failed to create invoice")?;

        let index = resp.created_index.context("Node is out of date")?;

        Ok(CreateInvoiceResponse::new(index, resp.invoice))
    }

    /// Pay a BOLT 11 invoice over Lightning.
    ///
    /// Returns the resulting [`Payment`] once it reaches a terminal state
    /// (completed or failed).
    ///
    /// Idempotent: Safe to retry using the same `invoice.payment_hash`.
    /// If the payment already exists, it is returned.
    #[instrument(skip_all, name = "(pay-invoice)")]
    pub async fn pay_invoice(
        &self,
        req: PayInvoiceRequest,
    ) -> anyhow::Result<Payment> {
        let id = req.invoice.payment_id();
        let req = command::PayInvoiceRequest::try_from(req)?;
        let resp = self
            .node_client
            .pay_invoice(req)
            .await
            .context("Failed to pay invoice")?;

        let index = PaymentCreatedIndex {
            created_at: resp.created_at,
            id,
        };

        self.wait_for_payment(index, None).await
    }

    /// Create a BOLT 12 offer to receive Lightning payments.
    ///
    /// Unlike invoices, offers are reusable: multiple payments can be made to
    /// it, including from multiple payers.
    #[instrument(skip_all, name = "(create-offer)")]
    pub async fn create_offer(
        &self,
        req: CreateOfferRequest,
    ) -> anyhow::Result<CreateOfferResponse> {
        let req = command::CreateOfferRequest::try_from(req)?;
        let resp = self
            .node_client
            .create_offer(req)
            .await
            .context("Failed to create offer")?;

        Ok(CreateOfferResponse { offer: resp.offer })
    }

    /// Pay a BOLT 12 offer over Lightning.
    ///
    /// Returns the resulting [`Payment`] once it reaches a terminal state
    /// (completed or failed).
    ///
    /// Idempotent: Safe to retry using the same `client_payment_id`.
    /// If the payment already exists, it is returned.
    #[instrument(skip_all, name = "(pay-offer)")]
    pub async fn pay_offer(
        &self,
        req: PayOfferRequest,
    ) -> anyhow::Result<Payment> {
        let req = req.into_unstable()?;
        let id = PaymentId::OfferSend(req.client_payment_id);
        let resp = self
            .node_client
            .pay_offer(req)
            .await
            .context("Failed to pay offer")?;

        let index = PaymentCreatedIndex {
            created_at: resp.created_at,
            id,
        };
        self.wait_for_payment(index, None).await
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
    #[instrument(skip_all, name = "(get-next-unused-address)")]
    pub async fn get_next_unused_address(
        &self,
    ) -> anyhow::Result<GetNextUnusedAddressResponse> {
        // Ask the gateway for the latest payment update index. If it hasn't
        // moved since we cached an address, no payment can have used the
        // address, so return it without waking the node.
        let latest_update = self
            .node_client
            .latest_payment_update()
            .await
            .context("Failed to fetch latest payment update")?;

        {
            let cache = self.next_unused_address.lock().unwrap();
            if let Some(cached) = cache.as_ref()
                && cached.latest_update == latest_update
            {
                return Ok(GetNextUnusedAddressResponse {
                    address: cached.address.clone(),
                });
            }
        }

        let resp = self
            .node_client
            .get_next_unused_address()
            .await
            .context("Failed to get next unused address")?;
        let resp = GetNextUnusedAddressResponse::from(resp);

        *self.next_unused_address.lock().unwrap() = Some(CachedUnusedAddress {
            address: resp.address.clone(),
            latest_update,
        });

        Ok(resp)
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
    /// sent to one are detected only when you call [`check_address`], so poll
    /// it for as long as you still expect a payment.
    ///
    /// If you only want to avoid address reuse, or to receive a one-off
    /// payment, use [`get_next_unused_address`] instead. It rotates after each
    /// payment, and the node watches it indefinitely.
    ///
    /// [`check_address`]: Self::check_address
    /// [`get_next_unused_address`]: Self::get_next_unused_address
    //
    // TODO(max): Once Lexe watches exclusive addresses after issue, replace the
    // "does not watch" paragraph here and in the mirrored docs with: "Lexe
    // watches an exclusive address for about 24 hours after it is issued.
    // After that, funds sent to it are detected only when you call
    // `check_address`, so poll it for as long as you still expect a payment."
    #[instrument(skip_all, name = "(get-exclusive-address)")]
    pub async fn get_exclusive_address(
        &self,
    ) -> anyhow::Result<GetExclusiveAddressResponse> {
        let resp = self
            .node_client
            .get_exclusive_address()
            .await
            .context("Failed to get exclusive address")?;
        Ok(GetExclusiveAddressResponse::from(resp))
    }

    /// Check an address from [`get_exclusive_address`] for new payments,
    /// which the node does not otherwise detect. Records any payments to
    /// the address, then returns those that are unconfirmed, or confirmed
    /// at or after the previous check's block height (on the first check,
    /// all of them). A payment can thus be returned more than once.
    ///
    /// [`get_exclusive_address`]: Self::get_exclusive_address
    #[instrument(skip_all, name = "(check-address)")]
    pub async fn check_address(
        &self,
        address: bitcoin::Address<NetworkUnchecked>,
    ) -> anyhow::Result<CheckAddressResponse> {
        let network = self.user_config.env_config.wallet_env.network;
        let address = address
            .require_network(network.to_bitcoin())
            .with_context(|| format!("Address is not valid for {network}"))?;
        let synced_block_height =
            self.store.address_synced_block_height(&address);

        let req = command::CheckAddressRequest {
            address: address.as_unchecked().clone(),
            synced_block_height,
        };
        let token = self
            .node_client
            .get_gateway_proxy_token()
            .await
            .context("Could not get bearer token")?;
        let resp = self
            .gateway_client
            .check_address(&req, token)
            .await
            .context("Failed to check address")?;

        // We don't trust the gateway with payment data, so it reports only
        // ids and the payments themselves come from the node.
        let payments = match &self.store {
            WalletStore::Db(db) => {
                // We know the node has just recorded these payments, so skip
                // the latest_payment_update check and force a payment sync.
                if !resp.payment_ids.is_empty() {
                    db.force_sync_payments(
                        &self.node_client,
                        constants::DEFAULT_PAYMENTS_BATCH_SIZE,
                    )
                    .await?;
                }
                let payments_db = db.payments_db();
                resp.payment_ids
                    .iter()
                    .filter_map(|id| payments_db.get_payment_by_id(id))
                    .map(Payment::from)
                    .collect()
            }
            WalletStore::Cache(cache) => {
                let mut payment_cache = cache.payments.write().await;
                let mut payments = Vec::with_capacity(resp.payment_ids.len());
                for id in resp.payment_ids {
                    let payment = payment_cache
                        .get_or_fetch(id, &self.node_client)
                        .await?;
                    payments.extend(payment.cloned());
                }
                payments
            }
        };

        if let Err(e) = self
            .store
            .set_address_synced_block_height(address, resp.synced_block_height)
        {
            // The height is only a cache, so losing it just means a wider
            // rescan on the next check.
            warn!("Failed to persist synced block height: {e:#}");
        }

        Ok(CheckAddressResponse {
            payments,
            synced_block_height: resp.synced_block_height,
        })
    }

    /// Send Bitcoin on-chain to the given address.
    ///
    /// Returns the resulting [`Payment`] without waiting for confirmations.
    /// On-chain sends finalize after 6 confirmations (~1 hour).
    ///
    /// Idempotent: Safe to retry using the same `client_payment_id`.
    /// If the payment already exists, it is returned.
    #[instrument(skip_all, name = "(pay-onchain)")]
    pub async fn pay_onchain(
        &self,
        req: PayOnchainRequest,
    ) -> anyhow::Result<Payment> {
        let req = command::PayOnchainRequest::try_from(req)?;
        let id = PaymentId::OnchainSend(req.client_payment_id);
        let resp = self
            .node_client
            .pay_onchain(req)
            .await
            .context("Failed to pay on-chain")?;

        let index = PaymentCreatedIndex {
            created_at: resp.created_at,
            id,
        };
        self.get_payment(GetPaymentRequest { index })
            .await?
            .payment
            .context("Onchain payment missing right after creation")
    }

    /// Preflight an on-chain send: validate the address and amount and
    /// estimate the fee at every priority, without sending.
    ///
    /// Send via [`pay_onchain`](Self::pay_onchain) with the chosen priority.
    #[instrument(skip_all, name = "(pay-onchain-preflight)")]
    pub async fn pay_onchain_preflight(
        &self,
        req: PayOnchainPreflightRequest,
    ) -> anyhow::Result<PayOnchainPreflightResponse> {
        let req = command::PayOnchainPreflightRequest::from(req);
        let resp = self
            .node_client
            .pay_onchain_preflight(req)
            .await
            .context("Failed to preflight on-chain send")?;

        Ok(PayOnchainPreflightResponse {
            high_fees: resp.high.map(|est| est.amount),
            normal_fees: resp.normal.amount,
            background_fees: resp.background.amount,
        })
    }

    /// Pay an LNURL or Lightning Address via the LNURL `payRequest` flow.
    ///
    /// Returns the resulting [`Payment`] once it reaches a terminal state
    /// (completed or failed).
    ///
    /// `pay_lnurl` is not currently idempotent. Each call will fetch and pay a
    /// different invoice.
    #[instrument(skip_all, name = "(pay-lnurl)")]
    pub async fn pay_lnurl(
        &self,
        req: PayLnurlRequest,
    ) -> anyhow::Result<Payment> {
        let message = req
            .message
            .map(BoundedString::new)
            .transpose()
            .context("Invalid message")?;
        let personal_note = req
            .personal_note
            .map(BoundedString::new)
            .transpose()
            .context("Invalid personal note")?;

        // Get the pay request
        let pay_request = match (req.lnurl, req.pay_request) {
            (Some(s), None) => {
                // Try to parse as Lightning Address first
                let lnurl = if let Ok(e) = EmailLikeAddress::parse(&s) {
                    if e.bip353_prefix {
                        return Err(anyhow!(
                            "Expected a Lightning Address but found a \
                             ₿-prefixed BIP353 address: {s}"
                        ));
                    }
                    let http_url = e.lightning_address_url;
                    Lnurl::from_http_url(&http_url)?
                } else {
                    Lnurl::parse(&s)?
                };

                self.lnurl_client
                    .get_pay_request(&lnurl)
                    .await
                    .context("Failed to resolve LNURL into pay request")?
            }
            (None, Some(pay_request)) => pay_request,
            _ =>
                return Err(anyhow!(
                    "Exactly one of `pay_request` or `lnurl` must be provided"
                )),
        };

        // Truncate/remove the message based on `comment_allowed`
        let comment_allowed = pay_request.comment_allowed;
        let truncated_comment = message.and_then(|message| {
            let message_len = message.len();
            let Some(comment) = lexe_payment_uri::lnurl::fit_comment(
                message.into_inner(),
                comment_allowed,
            ) else {
                warn!(
                    "Recipient doesn't support LUD-12 comments; the recipient \
                     will not see your message."
                );
                return None;
            };

            if comment.len() < message_len {
                let receiver_limit = comment_allowed.unwrap_or_default();
                warn!(
                    "Message truncated to {receiver_limit} character limit \
                     specified by recipient: \"{comment}\""
                );
            }

            Some(BoundedString::new(comment).expect(
                "message was checked above and `fit_comment` only shortens \
                 it to a non-empty string, so it's still within bounds.",
            ))
        });

        // Make the LNURL callback to get the invoice
        let invoice = self
            .lnurl_client
            .resolve_pay_request(
                &pay_request,
                req.amount,
                truncated_comment.as_deref(),
            )
            .await
            .context("Failed to resolve LNURL pay request")?
            .invoice;

        // Pay invoice
        let id = invoice.payment_id();
        let invoice_req = command::PayInvoiceRequest {
            invoice,
            fallback_amount: None,
            lud12_comment: truncated_comment,
            personal_note,
            kind: PaymentKind::Invoice,
            ldk_route: None,
            partner_pk: req.partner_pk.map(|pk| pk.unstable()),
            partner_prop_fee: req.partner_prop_fee,
            partner_base_fee: req.partner_base_fee,
            metadata: req.metadata,
            wait_timeout: Some(pay::CLIENT_WAIT),
            fee_limit: req.fee_limit,
        };
        let invoice_resp = self
            .node_client
            .pay_invoice(invoice_req)
            .await
            .context("Failed to pay invoice from LNURL pay request")?;

        let index = PaymentCreatedIndex {
            created_at: invoice_resp.created_at,
            id,
        };

        self.wait_for_payment(index, None).await
    }

    /// Withdraw an LNURL via the `withdrawRequest` flow.
    ///
    /// Returns the resulting [`Payment`] once the withdrawal reaches a
    /// terminal state (completed or failed).
    #[instrument(skip_all, name = "(withdraw-lnurl)")]
    pub async fn withdraw_lnurl(
        &self,
        req: WithdrawLnurlRequest,
    ) -> anyhow::Result<Payment> {
        /// The amount of time to wait for the payment after making
        /// the LNURL callback.
        const TIMEOUT: Duration = Duration::from_secs(60);

        // Get the withdraw request
        let withdraw_request = match (req.lnurl, req.withdraw_request) {
            (Some(s), None) => {
                let lnurl = Lnurl::parse(&s)
                    .context("Failed to parse LNURL from string")?;

                self.lnurl_client
                    .get_withdraw_request(&lnurl)
                    .await
                    .context("Failed to resolve LNURL into withdraw request")?
            }
            (None, Some(withdraw_request)) => withdraw_request,
            _ =>
                return Err(anyhow!(
                    "Exactly one of `withdraw_request` or \
                     `lnurl` must be provided"
                )),
        };

        // Create an invoice according to the withdraw request.
        // A `None` amount withdraws the maximum allowed.
        let amount = match req.amount {
            Some(amt) => {
                // Ensure amount is within bounds
                ensure!(
                    withdraw_request.min_withdrawable <= amt,
                    "Given amount ({amt} sats) shouldn't be lower than the \
                     receiver's requested minimum amount: \
                     {} sats",
                    withdraw_request.min_withdrawable
                );
                ensure!(
                    amt <= withdraw_request.max_withdrawable,
                    "Given amount ({amt} sats) shouldn't be higher than the \
                     receiver's requested maximum amount: \
                     {} sats",
                    withdraw_request.max_withdrawable
                );
                amt
            }
            None => withdraw_request.max_withdrawable,
        };

        let invoice_req = CreateInvoiceRequest {
            expiration_secs: None,
            amount: Some(amount),
            description: Some(req.description.unwrap_or_else(|| {
                withdraw_request.default_description.to_owned()
            })),
            description_hash: None,
            personal_note: req.personal_note,
            partner_pk: None,
            partner_prop_fee: None,
            partner_base_fee: None,
            metadata: req.metadata,
        };
        let invoice_resp = self
            .create_invoice(invoice_req)
            .await
            .context("Failed to create invoice for withdrawal request")?;

        // Make the LNURL callback with the invoice
        self.lnurl_client
            .resolve_withdraw_request(&withdraw_request, invoice_resp.invoice)
            .await
            .context("Failed to make LNURL withdraw callback")?;

        // Wait for the payment
        self.wait_for_payment(invoice_resp.index, Some(TIMEOUT))
            .await
            .context("Couldn't receive withdrawal payment")
    }

    /// Buy Bitcoin with Cash App.
    ///
    /// Given an amount of Bitcoin that the user wants to buy, returns a Cash
    /// App URL that you can redirect your user to complete the purchase.
    /// Cash App buys are instant and land directly into Lexe wallet.
    ///
    /// For the smoothest user experience, you should encourage your user to
    /// open this URL on a device where Cash App is already set up.
    #[instrument(skip_all, name = "(buy-with-cash-app)")]
    pub async fn buy_with_cash_app(
        &self,
        req: CashAppBuyRequest,
    ) -> anyhow::Result<CashAppBuyResponse> {
        /// Cash App accepts smaller amounts, but we enforce a minimum for a
        /// good user experience.
        // TODO(max): Consider lowering this once we have better support for
        // small balances
        const MINIMUM_BUY_SATS: u32 = 5_000;
        /// The minted invoice's expiration, in seconds.
        const EXPIRATION_SECS: u32 = 60 * 60 * 2; // 2 hours

        // Cash App buys real Bitcoin, so they only make sense on mainnet.
        let network = self.user_config.env_config.wallet_env.network;
        ensure!(
            network == Network::Mainnet,
            "Cash App buys are only available on mainnet. \
             (Current network: {})",
            network.as_str(),
        );

        let amount = req.amount;
        let min_buy_amount = Amount::from_sats_u32(MINIMUM_BUY_SATS);
        ensure!(
            amount >= min_buy_amount,
            "Cash App buy amount ({amount} sats) must be at least \
             {min_buy_amount} sats"
        );

        // Create the invoice with our internal create_invoice API instead of
        // SDK create_invoice so we can label it with `PaymentKind::BuyCashApp`.
        let invoice_req = command::CreateInvoiceRequest {
            expiration_secs: EXPIRATION_SECS,
            amount: Some(amount),
            description: Some("Cash App Buy".to_owned()),
            description_hash: None,
            lud12_comment: None,
            personal_note: None,
            kind: PaymentKind::BuyCashApp,
            partner_pk: None,
            partner_prop_fee: None,
            partner_base_fee: None,
            metadata: None,
        };
        let resp = self
            .node_client
            .create_invoice(invoice_req)
            .await
            .context("Failed to create invoice")?;

        let index = resp.created_index.context("Node is out of date")?;
        let invoice = resp.invoice;
        let redirect_url =
            format!("https://cash.app/launch/lightning/{invoice}");

        Ok(CashAppBuyResponse {
            redirect_url,
            index,
        })
    }

    /// Get the user's Human Bitcoin Address.
    ///
    /// The Human Bitcoin Address (BIP 353), e.g. `₿username@lexe.app`, is a
    /// human-readable address which others can pay to send Bitcoin to this
    /// wallet. It also works as a Lightning Address (`username@lexe.app`) for
    /// senders which support LNURL but not BIP 353.
    #[instrument(skip_all, name = "(get-human-bitcoin-address)")]
    pub async fn get_human_bitcoin_address(
        &self,
    ) -> anyhow::Result<GetHumanBitcoinAddressResponse> {
        let resp = self
            .node_client
            .get_human_bitcoin_address()
            .await
            .context("Failed to get Human Bitcoin Address")?;
        Ok(GetHumanBitcoinAddressResponse::from(resp.hba))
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
    #[instrument(skip_all, name = "(update-human-bitcoin-address)")]
    pub async fn update_human_bitcoin_address(
        &self,
        username: &str,
    ) -> anyhow::Result<GetHumanBitcoinAddressResponse> {
        let username = Username::parse(username).context("Invalid username")?;
        let resp = self
            .node_client
            .upsert_custom_human_bitcoin_address(UsernameStruct { username })
            .await
            .context("Failed to update Human Bitcoin Address")?;
        Ok(GetHumanBitcoinAddressResponse::from(resp.hba))
    }

    /// Create a payer proof for a completed outbound offer payment.
    ///
    /// The returned proof (`lnp1...`) proves to any third party that the
    /// offer's invoice was paid.
    #[instrument(skip_all, name = "(create-payer-proof)")]
    pub async fn create_payer_proof(
        &self,
        req: CreatePayerProofRequest,
    ) -> anyhow::Result<CreatePayerProofResponse> {
        let req = command::CreatePayerProofRequest::try_from(req)?;
        let resp = self
            .node_client
            .create_payer_proof(req)
            .await
            .context("Failed to create payer proof")?;
        Ok(CreatePayerProofResponse { proof: resp.proof })
    }

    // --- Payment information and management --- //

    /// Sync payments from the user node to the local payments cache.
    ///
    /// Returns an error if local persistence is disabled for this wallet.
    #[instrument(skip_all, name = "(sync-payments)")]
    pub async fn sync_payments(&self) -> anyhow::Result<PaymentSyncSummary> {
        let db = self.require_db()?;

        // Get a bearer token for the update check with the gateway
        let auth = self
            .node_client
            .get_gateway_proxy_token()
            .await
            .context("Could not get bearer token")?;

        // This only wakes the node if there are actually updates to fetch.
        db.sync_payments(
            &self.gateway_client,
            &self.node_client,
            auth,
            constants::DEFAULT_PAYMENTS_BATCH_SIZE,
        )
        .await
    }

    /// List payments from local storage with cursor-based pagination.
    ///
    /// Defaults to descending order (newest first) with a limit of 100.
    ///
    /// To continue paginating, set `after` to the `next_index` from the
    /// previous response. `after` is an *exclusive* index.
    ///
    /// If needed, use [`sync_payments`] to fetch the latest data from the
    /// node before calling this method.
    ///
    /// Returns an error if local persistence is disabled for this wallet.
    ///
    /// [`sync_payments`]: Self::sync_payments
    #[instrument(skip_all, name = "(list-payments)")]
    pub fn list_payments(
        &self,
        filter: &PaymentFilter,
        order: Option<Order>,
        limit: Option<usize>,
        after: Option<&PaymentCreatedIndex>,
    ) -> anyhow::Result<ListPaymentsResponse> {
        let order = order.unwrap_or(Order::Desc);
        let limit = limit.unwrap_or(DEFAULT_LIST_LIMIT);
        let (basics, next_index) = self
            .require_payments_db()?
            .list_payments(filter, order, limit, after);
        let payments = basics.into_iter().map(Payment::from).collect();
        Ok(ListPaymentsResponse {
            payments,
            next_index,
        })
    }

    /// Clear all locally cached payment data for this wallet.
    ///
    /// Clears the local payment cache only. Remote data on the node is not
    /// affected. Call [`sync_payments`](Self::sync_payments) to re-populate.
    ///
    /// Returns an error if local persistence is disabled for this wallet.
    #[instrument(skip_all, name = "(clear-payments)")]
    pub fn clear_payments(&self) -> anyhow::Result<()> {
        self.require_payments_db()?
            .clear()
            .context("Failed to clear local payments")
    }

    /// Wait for a payment to reach a terminal state (completed or failed)
    /// and return the payment information.
    ///
    /// Blocks until the payment finalizes or the timeout is reached.
    /// A `None` timeout waits indefinitely.
    #[instrument(skip_all, name = "(wait-for-payment)")]
    pub async fn wait_for_payment(
        &self,
        index: PaymentCreatedIndex,
        timeout: Option<Duration>,
    ) -> anyhow::Result<Payment> {
        self.wait_for_payment_by_id(index.id, timeout).await
    }

    /// Like [`wait_for_payment`](Self::wait_for_payment), but takes the
    /// payment's id.
    #[instrument(skip_all, name = "(wait-for-payment-by-id)")]
    pub async fn wait_for_payment_by_id(
        &self,
        id: PaymentId,
        timeout: Option<Duration>,
    ) -> anyhow::Result<Payment> {
        helpers::with_timeout(timeout, "Payment did not complete", async {
            self.payments_bus()
                .await?
                .wait_for_payment_condition(self, id, |payment| {
                    payment.status.is_finalized()
                })
                .await
        })
        .await
    }

    /// Wait for an update on a specific payment, and return its latest state.
    ///
    /// To wait until a payment reaches some state, use
    /// [`wait_for_payment_condition`](Self::wait_for_payment_condition).
    /// Concurrent waiters share one poll loop.
    #[instrument(skip_all, name = "(wait-for-payment-update)")]
    pub async fn wait_for_payment_update(
        &self,
        req: WaitForPaymentUpdateRequest,
    ) -> anyhow::Result<Payment> {
        let WaitForPaymentUpdateRequest { id, after, timeout } = req;
        helpers::with_timeout(timeout, "No payment update", async {
            self.payments_bus()
                .await?
                .wait_for_payment_condition(self, id, |payment| {
                    // `Some(_) > None`, so `after: None` matches the
                    // current state.
                    Some(payment.updated_index()) > after
                })
                .await
        })
        .await
    }

    /// Wait until a payment satisfies `condition`, and return it.
    ///
    /// Intermediate states may be skipped. Concurrent waiters share one poll
    /// loop. A `None` timeout waits indefinitely.
    #[instrument(skip_all, name = "(wait-for-payment-condition)")]
    pub async fn wait_for_payment_condition(
        &self,
        id: PaymentId,
        timeout: Option<Duration>,
        condition: impl FnMut(&Payment) -> bool,
    ) -> anyhow::Result<Payment> {
        helpers::with_timeout(timeout, "Payment condition not met", async {
            self.payments_bus()
                .await?
                .wait_for_payment_condition(self, id, condition)
                .await
        })
        .await
    }

    /// Waits until we observe a payment updated later than `start_index`, then
    /// returns the payment. Useful for tailing payment updates one-by-one.
    ///
    /// - Handling should be idempotent. The same payment may be returned
    ///   multiple times due to receiving repeated updates.
    /// - If your application fails to handle a payment update, resuming from
    ///   the [`start_index`](WaitForNextPaymentRequest::start_index) that
    ///   yielded the failed update will *eventually* yield the same payment.
    ///
    /// If persistence is enabled, this will sync the local database.
    #[instrument(skip_all, name = "(wait-for-next-payment)")]
    pub async fn wait_for_next_payment(
        &self,
        req: WaitForNextPaymentRequest,
    ) -> anyhow::Result<WaitForNextPaymentResponse> {
        helpers::with_timeout(req.timeout, "No payment update", async {
            let start_index = match req.start_index {
                Some(start_index) => Some(start_index),
                None => self.latest_payment_update().await?,
            };

            self.payments_bus()
                .await?
                .wait_for_next_update(self, start_index)
                .await?;

            // This syncs the local db, if any.
            let req = GetUpdatedPaymentsRequest {
                start_index,
                limit: Some(1),
            };
            let payment = self
                .get_updated_payments(req)
                .await?
                .payments
                .into_iter()
                .next()
                .context(
                    "Internal error: Expected a payment update but found none.",
                )?;

            Ok(WaitForNextPaymentResponse {
                next_start_index: payment.updated_index(),
                payment,
            })
        })
        .await
    }

    /// Get information about a payment by its index.
    #[instrument(skip_all, name = "(get-payment)")]
    pub async fn get_payment(
        &self,
        req: GetPaymentRequest,
    ) -> anyhow::Result<GetPaymentResponse> {
        let req = GetPaymentByIdRequest { id: req.index.id };
        self.get_payment_by_id(req).await
    }

    /// Get information about a payment by its id.
    #[instrument(skip_all, name = "(get-payment-by-id)")]
    pub async fn get_payment_by_id(
        &self,
        req: GetPaymentByIdRequest,
    ) -> anyhow::Result<GetPaymentResponse> {
        let payment = match &self.store {
            WalletStore::Db(db) => {
                self.sync_payments().await?;
                db.payments_db()
                    .get_payment_by_id(&req.id)
                    .map(Payment::from)
            }
            WalletStore::Cache(cache) => cache
                .payments
                .write()
                .await
                .get_or_fetch(req.id, &self.node_client)
                .await?
                .cloned(),
        };

        Ok(GetPaymentResponse { payment })
    }

    /// Get a batch of payments in ascending `updated_at` order, starting from
    /// `start_index`, exclusive. If `None`, starts from the oldest-updated
    /// payment, inclusive.
    ///
    /// Useful for tailing / syncing payment updates as they occur and merging
    /// them into a local payments store.
    #[instrument(skip_all, name = "(get-updated-payments)")]
    pub async fn get_updated_payments(
        &self,
        req: GetUpdatedPaymentsRequest,
    ) -> anyhow::Result<GetUpdatedPaymentsResponse> {
        // Serve from the local db when we have one.
        if let Some(payments_db) = self.payments_db() {
            self.sync_payments().await?;

            let limit = req.limit.unwrap_or(usize::MAX);
            let payments = payments_db
                .get_updated_payments(req.start_index, limit)
                .into_iter()
                .map(Payment::from)
                .collect::<Vec<_>>();
            let updated_index = payments.last().map(Payment::updated_index);

            return Ok(GetUpdatedPaymentsResponse {
                payments,
                updated_index,
            });
        }
        // Otherwise, if there is no db...

        // Ask the gateway if there are new updates, and short circuit if none.
        // This avoids needlessly waking up the node. (If the gateway query is
        // failing we expect the node query to fail too.)
        let latest_update = self.node_client.latest_payment_update().await?;

        // Some > None
        if latest_update <= req.start_index {
            return Ok(GetUpdatedPaymentsResponse {
                payments: Vec::new(),
                updated_index: None,
            });
        }

        // Enforce node batch limit.
        let max_limit = constants::MAX_PAYMENTS_BATCH_SIZE;
        let limit = match req.limit {
            Some(limit) => {
                let limit = u16::try_from(limit).unwrap_or(u16::MAX);
                ensure!(
                    limit <= max_limit,
                    "Max limit of {max_limit} exceeded"
                );
                limit
            }
            None => max_limit,
        };
        let req = GetUpdatedPayments {
            start_index: req.start_index,
            limit: Some(limit),
        };
        let resp = self
            .node_client
            .get_updated_payments(req)
            .await
            .context("Failed to get updated payments")?;
        let updated_index = resp.payments.last().map(|p| p.updated_index());
        let payments = resp.payments.into_iter().map(Payment::from).collect();
        Ok(GetUpdatedPaymentsResponse {
            payments,
            updated_index,
        })
    }

    /// Update the personal note on an existing payment.
    /// The note is stored on the user node and is not visible to the
    /// counterparty.
    #[instrument(skip_all, name = "(update-personal-note)")]
    pub async fn update_personal_note(
        &self,
        req: UpdatePersonalNoteRequest,
    ) -> anyhow::Result<()> {
        let req = command::UpdatePersonalNote::try_from(req)?;

        // Update remote store first
        self.node_client
            .update_personal_note(req)
            .await
            .context("Failed to update personal note on user node")?;

        // Success. If persistence is enabled, sync the updated note into the
        // local payments store.
        if self.persistence_enabled() {
            self.sync_payments().await?;
        }

        Ok(())
    }

    /// Cancel an inbound invoice payment. Idempotent.
    #[instrument(skip_all, name = "(cancel-payment)")]
    pub async fn cancel_payment(
        &self,
        req: CancelPaymentRequest,
    ) -> anyhow::Result<()> {
        // Check locally-known payment state first, so the node is only woken
        // when there is actually something to cancel.
        let payment = self
            .get_payment(GetPaymentRequest { index: req.index })
            .await
            .context("Could not get payment")?
            .payment
            .context("Payment not found")?;

        match payment.status {
            PaymentStatus::Pending => (),
            // Idempotency: canceling an already-canceled payment returns Ok.
            PaymentStatus::Failed
                if payment.status_msg.contains("canceled") =>
                return Ok(()),
            PaymentStatus::Completed | PaymentStatus::Failed => {
                let status_msg = &payment.status_msg;
                return Err(anyhow!("Payment already finalized: {status_msg}"));
            }
        }

        // Keep this in sync with `PaymentsManager::cancel_payment`.
        let cancelable = matches!(
            (&payment.rail, payment.direction),
            (PaymentRail::Invoice, PaymentDirection::Inbound)
        );
        ensure!(cancelable, "Only inbound invoice payments can be canceled");

        // Cancel on the user node
        let req = command::CancelPaymentRequest::from(req);
        self.node_client
            .cancel_payment(req)
            .await
            .context("Failed to cancel payment on user node")?;

        // Success. If persistence is enabled, sync the updated payment status
        // into the local payments store.
        if self.persistence_enabled() {
            self.sync_payments().await?;
        }

        Ok(())
    }

    // --- Channel management --- //

    /// List this node's Lightning channels.
    ///
    /// All of this node's Lightning channels are connected to the Lexe LSP.
    #[instrument(skip_all, name = "(list-channels)")]
    pub async fn list_channels(&self) -> anyhow::Result<ListChannelsResponse> {
        let resp = self
            .node_client
            .list_channels()
            .await
            .context("Failed to list channels")?;
        let channels = resp
            .channels
            .into_iter()
            .map(ChannelDetails::from)
            .collect();

        Ok(ListChannelsResponse { channels })
    }

    /// Open a Lightning channel from this node to Lexe's LSP.
    ///
    /// Returns the channel id of the newly opened channel.
    #[instrument(skip_all, name = "(open-channel)")]
    pub async fn open_channel(
        &self,
        req: OpenChannelRequest,
    ) -> anyhow::Result<OpenChannelResponse> {
        // Use the caller's idempotency key if provided; otherwise generate a
        // fresh one, which still guards against duplicate opens on retries of
        // the resulting request.
        let user_channel_id = req
            .user_channel_id
            .unwrap_or_else(|| UserChannelId::from_rng(&mut SysRng::new()));
        let cmd_req = command::OpenChannelRequest {
            user_channel_id,
            value: req.value,
        };
        let resp = self
            .node_client
            .open_channel(cmd_req)
            .await
            .context("Failed to open channel")?;

        Ok(OpenChannelResponse {
            channel_id: resp.channel_id,
            user_channel_id,
        })
    }

    /// Close a Lightning channel between this node and Lexe's LSP.
    #[instrument(skip_all, name = "(close-channel)")]
    pub async fn close_channel(
        &self,
        req: CloseChannelRequest,
    ) -> anyhow::Result<()> {
        self.node_client
            .close_channel(command::CloseChannelRequest::from(req))
            .await
            .context("Failed to close channel")?;
        Ok(())
    }

    // --- Client credentials management --- //

    /// Get info about the credentials associated with this `LexeWallet`.
    ///
    /// Includes granted scopes and permissions, expiration, etc.
    #[instrument(skip_all, name = "(client-info)")]
    pub async fn client_info(&self) -> anyhow::Result<GetClientInfoResponse> {
        let resp = self.node_client.client_info().await?;
        GetClientInfoResponse::try_from(resp)
    }

    /// List the active clients for this node.
    ///
    /// Revoked and expired clients are not included.
    #[instrument(skip_all, name = "(list-clients)")]
    pub async fn list_clients(&self) -> anyhow::Result<ListClientsResponse> {
        let req = revocable_clients::models::ListRevocableClients {
            valid_only: true,
        };
        let clients = self
            .node_client
            .list_revocable_clients(req)
            .await?
            .clients
            .into_iter()
            .map(|(pk, rc)| ClientInfo::try_from(rc).map(|info| (pk, info)))
            .collect::<anyhow::Result<_>>()?;

        Ok(ListClientsResponse { clients })
    }

    /// Create new client credentials for this node.
    #[instrument(skip_all, name = "(create-client)")]
    pub async fn create_client(
        &self,
        req: CreateClientRequest,
    ) -> anyhow::Result<CreateClientResponse> {
        let req =
            revocable_clients::models::CreateRevocableClientRequest::try_from(
                req,
            )?;
        ensure!(
            !req.permissions.is_empty(),
            "Must grant at least one scope or permission"
        );
        let (client_with_budget, client_creds, effective_permissions) =
            self.node_client.create_client_credentials(req).await?;
        let budget = client_with_budget
            .budget
            .map(BudgetInfo::try_from)
            .transpose()?;

        Ok(CreateClientResponse {
            client_pk: client_creds.client_pk,
            client_credentials: ClientCredentials::from_unstable(client_creds),
            created_at: client_with_budget.client.created_at,
            effective_permissions,
            budget,
        })
    }

    /// Update a client's label, expiration, scopes, permissions, or budget.
    ///
    /// Omitted label, expiration, and budget fields are unchanged. If
    /// `new_scopes` or `new_permissions` is provided, together they replace
    /// the client's complete grant; an omitted set is treated as empty.
    #[instrument(skip_all, name = "(update-client)")]
    pub async fn update_client(
        &self,
        req: UpdateClientRequest,
    ) -> anyhow::Result<ClientInfoResponse> {
        if req.new_scopes.is_some() || req.new_permissions.is_some() {
            ensure!(
                req.new_scopes.as_ref().is_some_and(|x| !x.is_empty())
                    || req
                        .new_permissions
                        .as_ref()
                        .is_some_and(|x| !x.is_empty()),
                "Must grant at least one scope or permission",
            );
        }
        let req =
            revocable_clients::models::UpdateClientWithBudgetRequest::try_from(
                req,
            )?;
        let client =
            self.node_client.update_revocable_client(req).await?.client;
        Ok(ClientInfoResponse {
            client: ClientInfo::try_from(client)?,
        })
    }

    /// Permanently revoke a client, making its credentials invalid for
    /// authentication. This cannot be undone.
    #[instrument(skip_all, name = "(revoke-client)")]
    pub async fn revoke_client(
        &self,
        req: RevokeClientRequest,
    ) -> anyhow::Result<ClientInfoResponse> {
        let req = revocable_clients::models::UpdateClientRequest {
            pubkey: req.client_pk,
            is_revoked: Some(true),
            label: None,
            expires_at: None,
            permissions: None,
        };
        let req =
            revocable_clients::models::UpdateClientWithBudgetRequest::from(req);
        let client =
            self.node_client.update_revocable_client(req).await?.client;
        Ok(ClientInfoResponse {
            client: ClientInfo::try_from(client)?,
        })
    }

    // --- User settings --- //

    /// Get the node's [`UserSettings`].
    #[instrument(skip_all, name = "(get-user-settings)")]
    pub async fn get_user_settings(&self) -> anyhow::Result<UserSettings> {
        self.node_client
            .get_user_settings()
            .await
            .map(UserSettings::from)
            .context("Failed to get user settings")
    }

    /// Update the node's [`UserSettings`], returning the updated settings.
    /// Omitted fields are unchanged.
    #[instrument(skip_all, name = "(update-user-settings)")]
    pub async fn update_user_settings(
        &self,
        req: UpdateUserSettingsRequest,
    ) -> anyhow::Result<UserSettings> {
        let req = command::UpdateUserSettingsRequest::try_from(req)?;
        self.node_client
            .update_user_settings(req)
            .await
            .map(UserSettings::from)
            .context("Failed to update user settings")
    }
}

impl WalletUpdatesApi for LexeWallet {
    async fn get_updated_payments(
        &self,
        req: GetUpdatedPaymentsRequest,
    ) -> anyhow::Result<GetUpdatedPaymentsResponse> {
        LexeWallet::get_updated_payments(self, req).await
    }

    async fn get_payment_by_id(
        &self,
        req: GetPaymentByIdRequest,
    ) -> anyhow::Result<GetPaymentResponse> {
        LexeWallet::get_payment_by_id(self, req).await
    }
}

mod payment_cache {
    use std::collections::hash_map::Entry;

    use super::*;

    /// A nonexhaustive in-memory cache of payments.
    pub struct PaymentCache {
        payments: HashMap<PaymentId, Option<Payment>>,

        /// Entries in the payment cache are up to date as of the invalidation
        /// key's index. If the node's updates are ahead of this index, then
        /// assume the cached entries are stale.
        invalidation_key: Option<PaymentUpdatedIndex>,
    }

    impl PaymentCache {
        pub fn new() -> Self {
            Self {
                payments: HashMap::new(),
                invalidation_key: None,
            }
        }

        /// Get the payment, fetching it from the node if not cached. Clears
        /// the cache first if the node has newer updates.
        pub async fn get_or_fetch(
            &mut self,
            payment_id: PaymentId,
            node_client: &NodeClient,
        ) -> anyhow::Result<Option<&Payment>> {
            let latest_update = node_client.latest_payment_update().await?;

            // No payments at all, so there is nothing to look up or cache.
            if latest_update.is_none() {
                return Ok(None);
            }

            // Update the cache invalidation key if needed.
            match latest_update.cmp(&self.invalidation_key) {
                Ordering::Greater => {
                    // Case: cache is stale
                    // TODO(nicole): add `get_payment_batch` API that lets
                    // us update all cached payments; add eviction policy
                    self.payments.clear();
                    self.invalidation_key = latest_update;
                }
                // Case: cache is up-to-date
                Ordering::Equal => (),
                Ordering::Less =>
                    return Err(anyhow!(
                        "Lexe err: Payments cache became malformed. \
                         Node's latest_update is {latest_update:?} but \
                         cache's invalidation key is {:?}. Please report.",
                        self.invalidation_key
                    )),
            }

            // Fall back to the node if the payment isn't cached yet.
            let payment = match self.payments.entry(payment_id) {
                Entry::Occupied(entry) => entry.into_mut(),
                Entry::Vacant(entry) => {
                    let req = PaymentIdStruct { id: payment_id };
                    let payment = node_client
                        .get_payment_by_id(req)
                        .await?
                        .maybe_payment
                        .map(Payment::from);
                    entry.insert(payment)
                }
            };

            Ok(payment.as_ref())
        }
    }
}

mod helpers {
    use super::*;

    /// Await `fut`, or fail with "{what} within {timeout}s timeout" once the
    /// timeout (if any) elapses.
    pub(super) async fn with_timeout<T>(
        timeout: Option<Duration>,
        what: &str,
        fut: impl Future<Output = anyhow::Result<T>>,
    ) -> anyhow::Result<T> {
        let Some(timeout) = timeout else {
            return fut.await;
        };
        let timeout_secs = timeout.as_secs();
        tokio::time::timeout(timeout, fut)
            .await
            .map_err(|_| anyhow!("{what} within {timeout_secs}s timeout"))?
    }
}
