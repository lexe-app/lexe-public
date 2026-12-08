//! The Rust native app state. The interfaces here should look like standard
//! Rust, without any FFI weirdness.

use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{Context, bail};
use lexe::{
    config::{
        WalletEnv, WalletEnvConfig, WalletEnvDbConfig, WalletUserConfig,
        WalletUserDbConfig,
    },
    ffs::{DiskFs, fsext},
    payments_db::PaymentsDb,
    types::{
        auth::{CredentialsRef, NodePk, RootSeed as SdkRootSeed, UserPk},
        command::PaymentSyncSummary,
    },
    wallet::LexeWallet,
    wallet_db::WalletDb,
};
use lexe_api::{
    def::UserNodeRunApi, models::command::SetupGDrive, types::Empty,
};
use lexe_common::{api::user::NodePkProof, env::DeployEnv};
use lexe_node_client::client::{GatewayClient, NodeClient};
use lexe_payment_uri::{bip353, lnurl};
use tokio::sync::watch;
use tracing::{info, instrument, warn};

use crate::{
    app_data::AppDataRs, db::WritebackDb, secret_store::SecretStore,
    settings::SettingsRs,
};

pub struct App {
    wallet: LexeWallet,
    app_db: AppDb,

    wallet_user: WalletUser,
    user_config: WalletUserConfig,
    user_db_config: WalletUserDbConfig,
    use_mock_secret_store: bool,

    /// Whether we've called [`LexeWallet::provision`] yet.
    is_provisioned: watch::Sender<bool>,
}

/// App-specific databases.
pub struct AppDb {
    app_data_db: Arc<WritebackDb<AppDataRs>>,
    settings_db: Arc<WritebackDb<SettingsRs>>,
}

/// Basic info about a wallet user.
#[derive(Clone)]
pub struct WalletUser {
    user_pk: UserPk,
    node_pk: NodePk,
    /// Currently, this is only used to support account deletion requests.
    node_pk_proof: NodePkProof,
}

// --- impl App --- //

impl App {
    /// Signup a new user.
    ///
    /// - `backup_password`: set to `Some` if the user is signing up with active
    ///   Google Drive backup. This is the user's backup password, used to
    ///   encrypt their `RootSeed` backup on Google Drive.
    /// - `google_auth_code`: set to `Some` if the user is signing up with
    ///   active Google Drive backup. This is the server auth code passed to the
    ///   node enclave during provisioning.
    #[instrument(skip_all, name = "(signup)")]
    pub async fn signup(
        env_config: WalletEnvConfig,
        env_db_config: WalletEnvDbConfig,
        use_mock_secret_store: bool,
        root_seed: &SdkRootSeed,
        partner_pk: Option<UserPk>,
        backup_password: Option<&str>,
        google_auth_code: Option<String>,
    ) -> anyhow::Result<Self> {
        let wallet_user = WalletUser::from_seed(root_seed);

        let user_db_config =
            WalletUserDbConfig::new(env_db_config.clone(), wallet_user.user_pk);

        // Create fresh wallet
        let credentials = CredentialsRef::from(root_seed);
        let wallet = LexeWallet::fresh(
            env_config.clone(),
            credentials,
            Some(env_db_config.lexe_data_dir().clone()),
        )
        .context("Failed to init LexeWallet")?;
        let user_config = wallet.user_config().clone();

        let app_db =
            AppDb::fresh(&user_db_config).context("Failed to init AppDb")?;

        // Signup and provision
        let allow_gvfs_access: bool = true;
        wallet
            .signup_custom(
                root_seed,
                partner_pk,
                allow_gvfs_access,
                backup_password,
                google_auth_code,
            )
            .await
            .context("Signup failed")?;

        // We've successfully signed up and provisioned our node; we can finally
        // "commit" and persist our root seed
        let secret_store = SecretStore::new(
            use_mock_secret_store,
            env_config.wallet_env,
            user_db_config.env_db_dir(),
        );
        secret_store
            .write_root_seed(root_seed)
            .context("Failed to persist root seed")?;

        info!(
            user_pk = %wallet_user.user_pk,
            node_pk = %wallet_user.node_pk,
            "New user signed up; node provisioned"
        );

        Ok(Self {
            wallet,
            app_db,
            wallet_user,
            user_config,
            user_db_config,
            use_mock_secret_store,
            is_provisioned: watch::Sender::new(true),
        })
    }

    /// Try to load the root seed from the platform secret store and app state
    /// from the local storage. Returns `None` if this is the first run.
    #[instrument(skip_all, name = "(load)")]
    pub async fn load(
        env_config: WalletEnvConfig,
        env_db_config: WalletEnvDbConfig,
        use_mock_secret_store: bool,
    ) -> anyhow::Result<Option<Self>> {
        let secret_store = SecretStore::new(
            use_mock_secret_store,
            env_config.wallet_env,
            env_db_config.env_db_dir(),
        );
        let maybe_root_seed = secret_store
            .read_root_seed()
            .context("Failed to read root seed from SecretStore")?;

        // If there's nothing in the secret store, this must be a fresh install;
        // we can just return here.
        let root_seed = match maybe_root_seed {
            Some(s) => s,
            None => return Ok(None),
        };

        let wallet_user = WalletUser::from_seed(&root_seed);
        let user_db_config =
            WalletUserDbConfig::new(env_db_config.clone(), wallet_user.user_pk);

        // Load the wallet.
        let credentials = CredentialsRef::from(&root_seed);
        let maybe_wallet = LexeWallet::load(
            env_config.clone(),
            credentials,
            Some(env_db_config.lexe_data_dir().clone()),
        )
        .context("Failed to build LexeWallet")?;
        let wallet = match maybe_wallet {
            Some(w) => w,
            // This is a weird case: our seed exists but our local data doesn't.
            // Maybe the user manually deleted their local data? In any case,
            // we don't want to send the user back to the signup / restore
            // flows, so just create a fresh wallet instance.
            None => LexeWallet::fresh(
                env_config.clone(),
                credentials,
                Some(env_db_config.lexe_data_dir().clone()),
            )
            .context("Failed to build fresh LexeWallet")?,
        };
        let user_config = wallet.user_config().clone();

        let app_db =
            AppDb::load(&user_db_config).context("Failed to load AppDb")?;

        Ok(Some(Self {
            wallet,
            app_db,
            wallet_user,
            user_config,
            user_db_config,
            use_mock_secret_store,
            is_provisioned: watch::Sender::new(false),
        }))
    }

    /// Restore wallet from backup.
    ///
    /// `google_auth_code`: see [`NodeProvisionRequest::google_auth_code`]
    ///
    /// [`NodeProvisionRequest::google_auth_code`]: lexe_common::api::provision::NodeProvisionRequest::google_auth_code
    #[instrument(skip_all, name = "(restore)")]
    pub async fn restore(
        env_config: WalletEnvConfig,
        env_db_config: WalletEnvDbConfig,
        use_mock_secret_store: bool,
        google_auth_code: Option<String>,
        root_seed: &SdkRootSeed,
    ) -> anyhow::Result<Self> {
        let wallet_user = WalletUser::from_seed(root_seed);
        let user_db_config =
            WalletUserDbConfig::new(env_db_config.clone(), wallet_user.user_pk);

        // Init a fresh LexeWallet
        let credentials = CredentialsRef::from(root_seed);
        let wallet = LexeWallet::fresh(
            env_config.clone(),
            credentials,
            Some(env_db_config.lexe_data_dir().clone()),
        )
        .context("Failed to build LexeWallet")?;
        let user_config = wallet.user_config().clone();

        // Potentially restore app db
        let app_db =
            AppDb::load(&user_db_config).context("Failed to load AppDb")?;

        // Ensure we are provisioned to the latest enclaves.
        let allow_gvfs_access = true;
        let credentials = CredentialsRef::from(root_seed);
        let encrypted_seed = None;
        wallet
            .provision_custom(
                credentials,
                allow_gvfs_access,
                encrypted_seed,
                google_auth_code,
            )
            .await
            .context("Re-provision failed")?;
        info!("Successfully re-provisioned to latest releases");

        // We've successfully restored and provisioned our node; we can finally
        // "commit" and persist our root seed
        let secret_store = SecretStore::new(
            use_mock_secret_store,
            env_config.wallet_env,
            user_db_config.env_db_dir(),
        );
        secret_store
            .write_root_seed(root_seed)
            .context("Failed to persist root seed")?;

        info!(
            user_pk = %wallet_user.user_pk, node_pk = %wallet_user.node_pk,
            "Restored user"
        );

        Ok(Self {
            wallet,
            app_db,
            wallet_user,
            user_config,
            user_db_config,
            use_mock_secret_store,
            is_provisioned: watch::Sender::new(true),
        })
    }

    pub async fn provision(&self) -> anyhow::Result<()> {
        let root_seed = self.read_root_seed()?;

        let credentials = CredentialsRef::from(&root_seed);
        let allow_gvfs_access = true;
        let encrypted_seed = None;
        let google_auth_code = None;
        self.wallet
            .provision_custom(
                credentials,
                allow_gvfs_access,
                encrypted_seed,
                google_auth_code,
            )
            .await?;
        self.is_provisioned.send_replace(true);
        Ok(())
    }

    pub async fn setup_gdrive(
        &self,
        backup_password: &str,
        google_auth_code: String,
    ) -> anyhow::Result<()> {
        let root_seed = self.read_root_seed()?;
        let encrypted_seed = root_seed
            .password_encrypt(backup_password)
            .context("Could not encrypt root seed under password")?;

        let req = SetupGDrive {
            encrypted_seed,
            google_auth_code,
        };
        self.node_client()?
            .setup_gdrive(req)
            .await
            .map(|Empty {}| ())
            .map_err(anyhow::Error::new)?;
        Ok(())
    }

    /// Returns the [`LexeWallet`] if the app is provisioned.
    pub fn wallet(&self) -> anyhow::Result<&LexeWallet> {
        if !*self.is_provisioned.borrow() {
            bail!("App is not provisioned");
        }
        Ok(&self.wallet)
    }

    /// Returns the [`LexeWallet`] once the app is provisioned.
    /// Errors if it takes too long.
    pub async fn wait_for_wallet(&self) -> anyhow::Result<&LexeWallet> {
        const TIMEOUT: Duration = Duration::from_secs(15);

        let mut is_provisioned = self.is_provisioned.subscribe();
        tokio::time::timeout(TIMEOUT, is_provisioned.wait_for(|p| *p))
            .await
            .context("Timed out waiting for the app to provision")?
            .expect("`self` holds the sender");
        Ok(&self.wallet)
    }

    /// Returns the [`NodeClient`] if the app is provisioned.
    pub fn node_client(&self) -> anyhow::Result<&NodeClient> {
        Ok(self.wallet()?.node_client())
    }

    pub fn gateway_client(&self) -> &GatewayClient {
        self.wallet.gateway_client()
    }

    pub fn bip353_client(&self) -> &bip353::Bip353Client {
        self.wallet.bip353_client()
    }

    pub fn lnurl_client(&self) -> &lnurl::LnurlClient {
        self.wallet.lnurl_client()
    }

    pub fn read_root_seed(&self) -> anyhow::Result<SdkRootSeed> {
        SecretStore::new(
            self.use_mock_secret_store,
            self.wallet_env(),
            self.user_db_config.env_db_dir(),
        )
        .read_root_seed()
        .context("Failed to read root seed from SecretStore")?
        .context("Couldn't find root seed in SecretStore")
    }

    fn wallet_env(&self) -> WalletEnv {
        self.user_config.env_config.wallet_env
    }

    pub fn deploy_env(&self) -> DeployEnv {
        self.wallet_env().deploy_env
    }

    pub fn db(&self) -> &WalletDb<DiskFs> {
        self.wallet.db().expect("We always use persistence")
    }

    pub fn payments_db(&self) -> &PaymentsDb<DiskFs> {
        self.db().payments_db()
    }

    #[cfg_attr(not(feature = "flutter"), allow(dead_code))]
    pub(crate) fn settings_db(&self) -> Arc<WritebackDb<SettingsRs>> {
        self.app_db.settings_db().clone()
    }

    #[cfg_attr(not(feature = "flutter"), allow(dead_code))]
    pub(crate) fn app_data_db(&self) -> Arc<WritebackDb<AppDataRs>> {
        self.app_db.app_data_db().clone()
    }

    // TODO(phlip9): unhack this API when I figure out how to make frb stop auto
    // opaque'ing `AppUserInfo`.
    #[cfg_attr(not(feature = "flutter"), allow(dead_code))]
    pub(crate) fn wallet_user(&self) -> (String, String, String) {
        self.wallet_user.to_ffi()
    }

    #[instrument(skip_all, name = "(sync-payments)")]
    pub async fn sync_payments(&self) -> anyhow::Result<PaymentSyncSummary> {
        let start = Instant::now();
        info!("start");

        let res = self.wallet()?.sync_payments().await;

        let elapsed = start.elapsed();
        match &res {
            Ok(summary) => info!("success: elapsed: {elapsed:?}, {summary:?}"),
            Err(err) => warn!("error: elapsed: {elapsed:?}, {err:#?}"),
        }

        res
    }
}

// --- impl WalletUser --- //

impl WalletUser {
    /// Derive a [`WalletUser`] from a [`SdkRootSeed`].
    pub fn from_seed(root_seed: &SdkRootSeed) -> Self {
        let user_pk = root_seed.derive_user_pk();
        let node_key_pair = root_seed.unstable().derive_node_key_pair();
        let node_pk = NodePk::from_unstable(node_key_pair.public_key().into());
        let node_pk_proof = NodePkProof::sign(&node_key_pair);
        Self {
            user_pk,
            node_pk,
            node_pk_proof,
        }
    }

    /// Convert to FFI-friendly strings.
    // NOTE(phlip9): I can't for the life of me figure out why frb keeps trying
    // to RustAutoOpaque wrap the ffi type. Impling the conversion here seems to
    // make it stop???
    pub fn to_ffi(&self) -> (String, String, String) {
        let user_pk = self.user_pk.to_string();
        let node_pk = self.node_pk.to_string();
        let node_pk_proof = self.node_pk_proof.to_hex_string();
        (user_pk, node_pk, node_pk_proof)
    }
}

// --- impl AppDb --- //

impl AppDb {
    /// Create fresh databases, deleting any existing data.
    pub fn fresh(user_db_config: &WalletUserDbConfig) -> anyhow::Result<Self> {
        let settings_db_dir = Self::settings_db_dir(user_db_config);
        let settings_ffs = DiskFs::create_clean_dir_all(settings_db_dir)
            .context("Could not create settings ffs")?;
        let settings_db = Arc::new(SettingsRs::load(settings_ffs));

        let app_data_db_dir = Self::app_data_db_dir(user_db_config);
        let app_data_ffs = DiskFs::create_clean_dir_all(app_data_db_dir)
            .context("Could not create app data ffs")?;
        let app_data_db = Arc::new(AppDataRs::load(app_data_ffs));

        // Delete the old app_data_db dir in case it exists.
        let old_dir = Self::old_app_data_db_dir(user_db_config);
        match fsext::remove_dir_all_idempotent(&old_dir) {
            Ok(true) => info!("Deleted old app_data_db dir: {old_dir:?}"),
            Ok(false) => (),
            Err(e) => warn!(?old_dir, "Couldn't delete old dir: {e:#}"),
        }

        Ok(Self {
            app_data_db,
            settings_db,
        })
    }

    /// Load existing databases (or create new ones if none exist).
    pub fn load(user_db_config: &WalletUserDbConfig) -> anyhow::Result<Self> {
        let settings_db_dir = Self::settings_db_dir(user_db_config);
        let settings_ffs = DiskFs::create_dir_all(settings_db_dir)
            .context("Could not create settings ffs")?;
        let settings_db = Arc::new(SettingsRs::load(settings_ffs));

        let app_data_db_dir = Self::app_data_db_dir(user_db_config);
        let app_data_ffs = DiskFs::create_dir_all(app_data_db_dir)
            .context("Could not create app data ffs")?;
        let app_data_db = Arc::new(AppDataRs::load(app_data_ffs));

        // If nothing was read, it's possible the user just upgraded to the
        // latest path. Delete the old dir just in case.
        if app_data_db.read() == AppDataRs::default() {
            let old_dir = Self::old_app_data_db_dir(user_db_config);
            match fsext::remove_dir_all_idempotent(&old_dir) {
                Ok(true) => info!("Deleted old app_data_db dir: {old_dir:?}"),
                Ok(false) => (),
                Err(e) => warn!(?old_dir, "Couldn't delete old dir: {e:#}"),
            }
        }

        Ok(Self {
            app_data_db,
            settings_db,
        })
    }

    pub(crate) fn app_data_db(&self) -> &Arc<WritebackDb<AppDataRs>> {
        &self.app_data_db
    }

    pub(crate) fn settings_db(&self) -> &Arc<WritebackDb<SettingsRs>> {
        &self.settings_db
    }

    fn app_data_db_dir(user_db_config: &WalletUserDbConfig) -> PathBuf {
        user_db_config.user_db_dir().join("app_data_db")
    }

    fn old_app_data_db_dir(user_db_config: &WalletUserDbConfig) -> PathBuf {
        user_db_config.user_db_dir().join("app_db")
    }

    fn settings_db_dir(user_db_config: &WalletUserDbConfig) -> PathBuf {
        user_db_config.user_db_dir().join("settings_db")
    }
}
