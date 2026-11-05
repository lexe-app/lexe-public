use std::{
    collections::HashSet,
    net::TcpListener,
    sync::{Arc, Mutex, RwLock},
    time::{Duration, Instant},
};

use anyhow::{Context, anyhow, bail, ensure};
use bitcoin::{consensus::Encodable, secp256k1};
use futures::future::FutureExt;
use gdrive::gvfs::GvfsRootName;
use lexe_api::{
    auth::BearerAuthenticator,
    budget::ClientBudgets,
    cli::LspInfo,
    def::{NodeBackendApi, NodeLspApi, NodeRunnerApi},
    error::MegaApiError,
    models::{
        command::{
            GDriveStatus, UpsertCustomHumanBitcoinAddress,
            UpsertGeneratedHumanBitcoinAddress, UserSettings,
        },
        runner::UserLeaseRenewalRequest,
    },
    revocable_clients::{RevocableClients, RevocableClientsHandle},
    server::{LayerConfig, ServerConfig},
    types::{
        payments::OfferId, ports::RunPorts, retries::Retries,
        sealed_seed::SealedSeedId,
    },
    vfs::{self, Vfs, VfsFileId},
};
use lexe_byte_array::ByteArray;
use lexe_common::{
    api::{
        models::BroadcastedTx,
        user::{GetNewScidsRequest, NodePk, User, UserPk},
    },
    constants::{self, timeout},
    env::DeployEnv,
    ln::{balance::OnchainBalance, hashes::Txid, network::Network},
    net,
    root_seed::RootSeed,
    time::TimestampMs,
};
use lexe_crypto::{ed25519, rng::Crng};
use lexe_enclave::enclave::{MachineId, Measurement};
use lexe_ln::{
    BoxedAnyhowFuture,
    alias::{
        BroadcasterType, BumpTransactionEventHandlerType,
        EsploraSyncClientType, FeeEstimatorType, LexeOnionMessengerType,
        NetworkGraphType,
    },
    background_processor,
    channel_monitor::ChannelMonitorPersister,
    esplora::LexeEsplora,
    event,
    keys_manager::LexeKeysManager,
    logger::LexeTracingLogger,
    message_router::LexeMessageRouter,
    migrations::{self, Migrations},
    offers::OffersHandler,
    payments::manager::PaymentsManager,
    persister::{NodeState, PaymentsPersisterMethods},
    route::LexeRouter,
    scorer::LexeScorer,
    sync::{self, BdkSyncRequest},
    test_event,
    tx_broadcaster::TxBroadcaster,
    wallet::{
        self, AddressScanParams, LexeCoinSelector, OnchainWallet, legacy_sweep,
    },
};
use lexe_std::{Apply, const_assert};
use lexe_tls::shared_seed::certs::{
    EphemeralIssuingCaCert, RevocableIssuingCaCert,
};
use lexe_tokio::{
    DEFAULT_CHANNEL_SIZE, SMALLER_CHANNEL_SIZE,
    events_bus::EventsBus,
    notify,
    notify_once::NotifyOnce,
    task::{self, LxTask},
};
use lightning::{
    chain::chainmonitor::ChainMonitor,
    ln::peer_handler::IgnoringMessageHandler,
    sign::{NodeSigner, Recipient},
    util::wallet_utils,
};
use lightning_transaction_sync::EsploraSyncClient;
use tokio::sync::{mpsc, oneshot};
use tracing::{debug, error, info, info_span, trace, warn};

use crate::{
    alias::{ChainMonitorType, OnionMessengerType, PaymentsManagerType},
    auto_withdraw::{self, AutoWithdrawCtx},
    backup_persister::{BackupPersister, BackupStore},
    channel_manager::NodeChannelManager,
    client::{NodeBackendClient, RunnerClient},
    context::{MegaContext, UserContext},
    event_handler::{self, NodeEventHandler},
    gdrive_setup::{self, GoogleVfsInitError},
    nwc::{self, NwcClients, NwcMasterKey},
    p2p,
    peer_manager::NodePeerManager,
    persister::{self, NodePersister},
    server::{self, RouterState},
    vss_persister::VssPersister,
};

/// The minimum # of intercept scids we want (for inserting into invoices).
///
/// See NOTE above [`lexe_ln::command::MAX_INTERCEPT_HINTS`] for why this is 1.
const MIN_INTERCEPT_SCIDS: usize = 1;
// Ensure we don't request more than we'll ever use.
const_assert!(MIN_INTERCEPT_SCIDS <= lexe_ln::command::MAX_INTERCEPT_HINTS);

/// Run a user node
#[derive(Clone, Debug)]
#[cfg_attr(test, derive(Eq, PartialEq))]
#[allow(dead_code)] // TODO(phlip9): most of these fields are unused?
pub(crate) struct RunArgs {
    /// protocol://host:port of the backend.
    pub backend_url: String,

    /// Maximum duration for user node leases (in seconds).
    pub lease_lifetime_secs: u64,

    /// Interval at which user nodes should renew their leases (in seconds).
    pub lease_renewal_interval_secs: u64,

    /// info relating to Lexe's LSP.
    pub lsp: LspInfo,

    /// protocol://host:port of the runner.
    pub runner_url: String,

    /// whether the node should shut down after completing sync and other
    /// maintenance tasks. Can be used to start nodes for maintenance purposes.
    pub shutdown_after_sync: bool,

    /// The current deploy environment passed to us by Lexe (or someone in
    /// Lexe's cloud). This input should be treated as untrusted.
    pub untrusted_deploy_env: DeployEnv,

    /// Esplora urls which someone in Lexe's infra says we should use.
    /// We'll only use urls contained in our whitelist.
    pub untrusted_esplora_urls: Vec<String>,

    /// bitcoin, testnet, regtest, or signet.
    pub untrusted_network: Network,

    /// How long the usernode can remain inactive (in seconds) before it gets
    /// evicted by the UserRunner.
    pub user_inactivity_secs: u64,

    /// the Lexe user pk used in queries to the persistence API
    pub user_pk: UserPk,
}

/// A user's node.
#[allow(dead_code)] // Many unread fields are used as type annotations
pub struct UserNode {
    // --- General --- //
    args: RunArgs,
    deploy_env: DeployEnv,
    run_ports: RunPorts,
    static_tasks: Vec<LxTask<()>>,
    eph_tasks_tx: mpsc::Sender<LxTask<()>>,
    shutdown: NotifyOnce,
    user_pk: UserPk,
    runner_api: Arc<RunnerClient>,

    // --- Actors --- //
    chain_monitor: Arc<ChainMonitorType>,
    channel_manager: NodeChannelManager,
    esplora: Arc<LexeEsplora>,
    wallet: OnchainWallet,
    fee_estimates: Arc<FeeEstimatorType>,
    tx_broadcaster: BroadcasterType,
    keys_manager: Arc<LexeKeysManager>,
    logger: LexeTracingLogger,
    network_graph: Arc<NetworkGraphType>,
    onion_messenger: Arc<OnionMessengerType>,
    payments_manager: PaymentsManagerType,
    peer_manager: NodePeerManager,
    persister: Arc<NodePersister>,
    router: Arc<LexeRouter>,
    scorer: Arc<Mutex<LexeScorer>>,
}

/// Inputs to [`UserNode::sync`].
pub struct SyncContext {
    init_start: Instant,
    ldk_sync_client: Arc<EsploraSyncClientType>,
    sync_timeout: Duration,
    onchain_recv_tx: notify::Sender,
    bdk_resync_rx: mpsc::Receiver<BdkSyncRequest>,
    ldk_resync_rx: mpsc::Receiver<oneshot::Sender<()>>,
    lsp_connected: NotifyOnce,
}

/// Inputs to [`UserNode::run`].
pub struct RunContext {
    eph_tasks_rx: mpsc::Receiver<LxTask<()>>,
}

impl UserNode {
    // TODO(max): We can speed up initializing all the LDK actors by separating
    // into two stages: (1) fetch and (2) deserialize. Optimistically fetch all
    // the data in ~one roundtrip to the API, and then deserialize the data in
    // the required order.
    pub async fn init(
        rng: &mut impl Crng,
        args: RunArgs,
        mega_ctxt: MegaContext,
        user_ctxt: UserContext,
    ) -> anyhow::Result<(Self, SyncContext, RunContext)> {
        info!(%args.user_pk, "Initializing node");
        let init_start = Instant::now();

        let MegaContext {
            backend_api,
            config,
            gdrive_oauth_config,
            esplora,
            fee_estimates,
            logger,
            lsp_api,
            machine_id,
            measurement,
            network_graph,
            relay_api,
            runner_api,
            runner_tx,
            scorer,
            user_cache,
            usernode_sync_timeout,
            untrusted_deploy_env,
            untrusted_network,
            version,
            vss_providers,
            partners,
        } = mega_ctxt.clone();

        // Get user_pk
        let user_pk = args.user_pk;

        // Init channels
        let (channel_monitor_persister_tx, channel_monitor_persister_rx) =
            mpsc::channel(DEFAULT_CHANNEL_SIZE);
        let (bgp_control_tx, bgp_control_rx) =
            background_processor::control_channel();
        let (bdk_resync_tx, bdk_resync_rx) =
            mpsc::channel(SMALLER_CHANNEL_SIZE);
        let (ldk_resync_tx, ldk_resync_rx) =
            mpsc::channel(SMALLER_CHANNEL_SIZE);
        let (test_event_tx, test_event_rx) = test_event::channel("(node)");
        let test_event_rx = Arc::new(tokio::sync::Mutex::new(test_event_rx));
        let (eph_tasks_tx, eph_tasks_rx) = mpsc::channel(DEFAULT_CHANNEL_SIZE);
        let shutdown = user_ctxt.user_shutdown;

        // Fetch provisioned secrets
        let ProvisionedSecrets {
            user,
            root_seed,
            deploy_env,
            network,
            user_key_pair,
            node_key_pair: _,
        } = fetch_provisioned_secrets(
            backend_api.as_ref(),
            user_pk,
            measurement,
            machine_id,
        )
        .await
        .context("Failed to fetch provisioned secrets")?;

        // Validate deploy env and network
        if deploy_env.is_staging_or_prod() && cfg!(feature = "test-utils") {
            panic!("test-utils feature must be disabled in staging/prod!!");
        }
        ensure!(
            untrusted_deploy_env == deploy_env,
            "Mismatched deploy envs: {untrusted_deploy_env} != {deploy_env}"
        );
        ensure!(
            network == untrusted_network,
            "Unsealed network didn't match network from MegaContext: \
            {network}!={untrusted_network}",
        );
        // From here, `deploy_env` and `network` can be treated as trusted.

        let mut static_tasks = Vec::new();

        // If we're in staging or prod, init a GoogleVfs.
        let authenticator = Arc::new(BearerAuthenticator::new(user_key_pair));
        let vfs_master_key = Arc::new(root_seed.derive_vfs_master_key());
        let nwc_master_key = NwcMasterKey::from_root_seed(&root_seed);

        let (maybe_google_vfs, gdrive_status) =
            if deploy_env.is_staging_or_prod() {
                let gvfs_root_name = GvfsRootName {
                    deploy_env,
                    network,
                    use_sgx: cfg!(target_env = "sgx"),
                    user_pk,
                };

                let maybe_gvfs_and_task = gdrive_setup::maybe_init_google_vfs(
                    backend_api.clone(),
                    authenticator.clone(),
                    vfs_master_key.clone(),
                    gvfs_root_name,
                    shutdown.clone(),
                )
                .await;

                match maybe_gvfs_and_task {
                    Ok(None) => (None, GDriveStatus::Disabled),
                    Ok(Some((google_vfs, credentials_persister_task))) => {
                        static_tasks.push(credentials_persister_task);
                        (Some(google_vfs), GDriveStatus::Ok)
                    }
                    Err(GoogleVfsInitError::Google(e)) =>
                        (None, GDriveStatus::Error(format!("{e:#}"))),
                    Err(GoogleVfsInitError::Lexe(e)) => return Err(e),
                }
            } else {
                (None, GDriveStatus::Disabled)
            };

        // Initialize the configured backup stores.
        let backup_persister_shutdown = NotifyOnce::new();
        let mut backup_persisters = Vec::new();
        let mut backup_txs = Vec::new();
        if let Some(gvfs) = maybe_google_vfs {
            let (worker, tx) = BackupPersister::new(
                BackupStore::GDrive(Box::new(gvfs)),
                backup_persister_shutdown.clone(),
            );
            backup_persisters.push(worker);
            backup_txs.push(tx);
        }

        for provider in vss_providers.iter() {
            let vss = VssPersister::new(&root_seed, provider);
            let (worker, tx) = BackupPersister::new(
                BackupStore::Vss(vss),
                backup_persister_shutdown.clone(),
            );
            backup_persisters.push(worker);
            backup_txs.push(tx);
        }

        // Initialize Persister
        let persister = Arc::new(NodePersister::new(
            backend_api.clone(),
            authenticator.clone(),
            vfs_master_key.clone(),
            channel_monitor_persister_tx.clone(),
            backup_txs,
            eph_tasks_tx.clone(),
            shutdown.clone(),
        ));

        // Future that reads initial applied migrations
        let initial_migrations_fut = Migrations::read_once(&*persister);

        // A future which reads the approved versions list
        let read_maybe_approved_versions = persister::read_approved_versions(
            &backend_api,
            &authenticator,
            &vfs_master_key,
        );

        // Fetch pending payments to initialize payments manager with
        let initial_migrations_fut_clone = initial_migrations_fut.clone();
        let pending_payments_fut = async {
            // But first, migrate to payments v2 if needed
            persister
                .migrate_to_payments_v2(initial_migrations_fut_clone)
                .await
                .context("payments_v2 migration failed")?;

            persister
                .get_pending_payments_with_metadata()
                .await
                .context("Could not read pending payments")
        };

        // Read as much as possible concurrently to reduce init time
        #[rustfmt::skip] // Does not respect 80 char line width
        let (
            try_initial_migrations,
            try_maybe_approved_versions,
            try_maybe_changeset,
            try_existing_scids,
            try_pending_payments,
            try_maybe_settings,
            try_maybe_revocable_clients,
            try_nwc_clients,
            try_client_budgets,
            try_maybe_node_state,
            try_channel_monitor_bytes,
        ) = tokio::join!(
            initial_migrations_fut,
            read_maybe_approved_versions,
            persister.read_wallet_changeset(),
            persister.read_scids(),
            pending_payments_fut,
            persister.read_json::<UserSettings>(UserSettings::VFS_FILE_ID),
            persister.read_json::<RevocableClients>(RevocableClients::VFS_FILE_ID),
            NwcClients::load(
                persister.clone(),
                nwc_master_key,
                deploy_env,
                relay_api.clone(),
            ),
            ClientBudgets::read(persister.as_ref()),
            persister.read_json::<NodeState>(NodeState::VFS_FILE_ID),
            lexe_ln::persister::read_channel_monitor_bytes(&persister),
        );
        let initial_migrations = try_initial_migrations?;
        if deploy_env.is_staging_or_prod() {
            // Erroring here prevents an attacker with access to a target user's
            // gdrive from deleting the user's approved versions list in an
            // attempt to roll back the user to an older vulnerable version.
            let approved_versions = try_maybe_approved_versions
                .context("Couldn't read approved versions")?
                .context(
                    "No approved versions list found; we'll assume that \
                     *nothing* has been approved; shutting down.",
                )?;
            let current_version = crate::version();
            let approved_measurement =
                approved_versions.approved.get(&current_version).context(
                    "Current version not found in approved versions list; \
                     we are not authorized to run; shutting down.",
                )?;
            ensure!(
                *approved_measurement == measurement,
                "Current measurement doesn't match approved measurement: \
                {approved_measurement}",
            );
        }
        let maybe_changeset =
            try_maybe_changeset.context("Could not read wallet changeset")?;
        let existing_scids =
            try_existing_scids.context("Could not read scid")?;
        let intercept_scids = if existing_scids.len() < MIN_INTERCEPT_SCIDS {
            // We don't have enough scids; ask the LSP to give us enough.
            let req = GetNewScidsRequest {
                node_pk: user.node_pk,
                min_scids: MIN_INTERCEPT_SCIDS,
            };

            let scids_from_lsp = lsp_api
                .get_new_scids(&req)
                .await
                .context("Could not get new scid from LSP")?
                .scids;

            if scids_from_lsp.len() < MIN_INTERCEPT_SCIDS {
                warn!("LSP didn't give us enough scids; using what we have");
            }

            scids_from_lsp
        } else {
            existing_scids
        };
        let pending_payments = try_pending_payments?;
        let settings = Arc::new(tokio::sync::RwLock::new(
            try_maybe_settings
                .context("Could not read user settings")?
                .unwrap_or_default(),
        ));
        let revocable_clients = try_maybe_revocable_clients
            .context("Could not read revocable clients")?
            .unwrap_or_default()
            .apply(|rcs| Arc::new(RevocableClientsHandle::new(rcs)));
        let nwc_clients = try_nwc_clients
            .context("Could not read NWC clients")?
            .apply(Arc::new);
        let mut client_budgets =
            try_client_budgets.context("Could not read client budgets")?;
        let fiat_currency = settings.read().await.fiat_currency();
        // All clients should have a Budget. Give pre-budget clients a Budget.
        // compat: Added in node-v0.10.9.
        if !initial_migrations.is_applied(migrations::MARKER_CLIENT_BUDGETS) {
            lexe_ln::budget::create_missing_at_startup(
                &mut client_budgets,
                &revocable_clients,
                &pending_payments,
                fiat_currency,
                backend_api.as_ref(),
                &persister,
            )
            .await
            .context("Could not create missing client budgets")?;
            let res = Migrations::mark_applied(
                &*persister,
                migrations::MARKER_CLIENT_BUDGETS,
            )
            .await;
            if let Err(e) = res {
                warn!("Failed to mark client budgets migration: {e}");
            }
        }
        let node_state = Arc::new(tokio::sync::Mutex::new(
            try_maybe_node_state
                .context("Could not read node state")?
                .unwrap_or_default(),
        ));

        // Create a fresh EsploraSyncClient for this user node. The sync client
        // maintains internal state and cannot be shared between nodes, though
        // we can share the underlying LexeEsplora connection pool.
        let ldk_sync_client = Arc::new(EsploraSyncClient::from_client(
            esplora.client().clone(),
            logger.clone(),
        ));

        // Init BDK wallet; share esplora connection pool, spawn persister task
        let coin_selector = LexeCoinSelector::default();
        let bip39_master_xprv = root_seed.derive_bip32_master_xprv(network);

        // Compute onchain descriptors for the debug_info endpoint.
        let descriptors =
            wallet::derive_bip84_descriptors(network, bip39_master_xprv);
        let legacy_descriptors =
            if initial_migrations.is_applied(migrations::MARKER_LEGACY_BDK) {
                let xprv = root_seed.derive_legacy_master_xprv(network);
                Some(wallet::derive_legacy_bip84_descriptors(network, xprv))
            } else {
                None
            };

        let (wallet, wallet_persister_rx, wallet_created) = OnchainWallet::new(
            bip39_master_xprv,
            network,
            fee_estimates.clone(),
            coin_selector,
            maybe_changeset,
            AddressScanParams::default(),
        )
        .context("Could not init BDK wallet")?;
        static_tasks.push(wallet::spawn_wallet_persister_task(
            persister.clone(),
            wallet.clone(),
            wallet_persister_rx,
            shutdown.clone(),
        ));

        // Init tx broadcaster with a hook which logs into VFS all broadcasted
        // txs.
        let broadcast_hook = {
            let persister = persister.clone();
            Arc::new(move |txs: &[bitcoin::Transaction]| {
                let persister = persister.clone();
                let created_at = TimestampMs::now();
                let broadcasted_txs = txs
                    .iter()
                    .map(|tx| {
                        let mut tx_buf = Vec::new();
                        tx.consensus_encode(&mut tx_buf)
                            .context("Failed to consensus encode bitcoin tx")?;
                        Ok(BroadcastedTx {
                            txid: Txid(tx.compute_txid()),
                            tx: tx_buf,
                            created_at,
                        })
                    })
                    .collect::<anyhow::Result<Vec<_>>>();

                Box::pin(async move {
                    // TODO(phlip9): batch persist files
                    for broadcasted_tx in broadcasted_txs? {
                        debug!("Persisting broadcasted tx");
                        let file_id = VfsFileId::new(
                            vfs::BROADCASTED_TXS_DIR,
                            broadcasted_tx.txid.to_string(),
                        );

                        let file =
                            persister.encrypt_json(file_id, &broadcasted_tx);
                        let retries = Retries::from_count(1);
                        persister
                            .persist_file(file, retries)
                            .await
                            .context("Failed to persist broadcasted tx")?;
                    }

                    Ok::<_, anyhow::Error>(())
                }) as BoxedAnyhowFuture
            })
        };

        let (tx_broadcaster, broadcaster_task) = TxBroadcaster::start(
            esplora.clone(),
            wallet.clone(),
            Some(broadcast_hook),
            Some(test_event_tx.clone()),
            shutdown.clone(),
        );
        static_tasks.push(broadcaster_task);

        // Init keys manager.
        let keys_manager =
            LexeKeysManager::new(rng, &root_seed, wallet.clone())
                .map(Arc::new)
                .context("Failed to construct keys manager")?;
        let bump_transaction_handler = BumpTransactionEventHandlerType::new(
            tx_broadcaster.clone(),
            wallet_utils::Wallet::new(Arc::new(wallet.clone()), logger.clone()),
            keys_manager.clone(),
            logger.clone(),
        );

        // Initialize the chain monitor
        let chain_monitor = {
            // Defer monitor updates until after the channel manager has been
            // persisted, so a crash can't leave the persisted channel manager
            // stale relative to the monitors (which force closes channels on
            // the next boot). The BGP flushes the queued updates after each
            // channel manager persist.
            let deferred = true;

            Arc::new(ChainMonitor::new(
                Some(ldk_sync_client.clone()),
                tx_broadcaster.clone(),
                logger.clone(),
                fee_estimates.clone(),
                persister.clone(),
                keys_manager.clone(),
                keys_manager.get_peer_storage_key(),
                deferred,
            ))
        };

        // Deserialize channel monitors from previously fetched bytes
        let channel_monitor_bytes = try_channel_monitor_bytes
            .context("Could not fetch channel monitor bytes")?;
        let mut channel_monitors =
            lexe_ln::persister::deserialize_channel_monitors(
                channel_monitor_bytes,
                &keys_manager,
            )
            .context("Could not deserialize channel monitors")?;

        // Initialize Router
        let router = Arc::new(LexeRouter::new_user_node(
            network_graph.clone(),
            logger.clone(),
            scorer.clone(),
            args.lsp.clone(),
            intercept_scids.clone(),
        ));

        // Read channel manager
        let message_router = Arc::new(LexeMessageRouter::new_user_node(
            network_graph.clone(),
            args.lsp.clone(),
        ));
        let maybe_manager = lexe_ln::persister::read_channel_manager(
            &persister,
            (*config).clone(),
            &mut channel_monitors,
            keys_manager.clone(),
            fee_estimates.clone(),
            chain_monitor.clone(),
            tx_broadcaster.clone(),
            router.clone(),
            message_router.clone(),
            logger.clone(),
        )
        .await
        .context("Could not read channel manager")?;

        // Init the NodeChannelManager
        let (channel_manager, channel_manager_created) =
            NodeChannelManager::new(
                network,
                (*config).clone(),
                maybe_manager,
                keys_manager.clone(),
                fee_estimates.clone(),
                chain_monitor.clone(),
                tx_broadcaster.clone(),
                router.clone(),
                message_router.clone(),
                logger.clone(),
            )
            .context("Could not init NodeChannelManager")?;

        // A created wallet must discover its funds, unless the node itself is
        // new and so has none.
        if wallet_created && !channel_manager_created {
            wallet
                .full_sync(&esplora)
                .await
                .context("Failed to conduct initial full sync")?;
        }

        // The active HBA offer ID, cached so the payments manager can label
        // inbound receives to it with `PaymentKind::HumanBitcoinAddress`.
        // Populated by `hba_task` once any claim/migration completes.
        // Updated by the API server anytime the user updates their username.
        let hba_offer_ids = Arc::new(RwLock::new(HashSet::new()));

        // Spawn a task to claim a Human Bitcoin Address (HBA) concurrently.
        // This task is joined before `init` returns.
        //
        // NOTE: There is a potential TOCTTOU race condition here: two nodes
        // could call `get_generated_username` and receive the same username,
        // then one succeeds at claiming while the other fails. This is unlikely
        // in practice (requires two users with colliding petnames to register
        // simultaneously) and not worth the complexity to handle.
        let hba_task = helpers::spawn_hba_task(
            persister.clone(),
            channel_manager.clone(),
            initial_migrations.clone(),
            hba_offer_ids.clone(),
        );

        // Load the existing channel monitors into the chain monitor so that it
        // can watch the chain for closing transactions, fraudulent
        // transactions, etc.
        for (_best_block, monitor) in channel_monitors {
            // This should only error if we (1) somehow load a channel monitor
            // twice for a channel id or we (2) fail to "watch" a pre ldk-v0.1
            // channel monitor. We don't have any more channel monitors from
            // <=ldk-v0.0.125, so we can just forward the error here.
            let channel_id = monitor.channel_id();
            chain_monitor
                .load_existing_monitor(channel_id, monitor)
                .map_err(|()| {
                    anyhow!(
                        "Failed to load existing channel monitor: {channel_id}"
                    )
                })?;
        }

        // Used to wake the peer manager's process-events task.
        let (process_events_tx, process_events_rx) = notify::channel();

        // Init onion messenger
        let intercept_scid_lookup = None;
        let offers_handler = Arc::new(OffersHandler::new(
            channel_manager.clone(),
            intercept_scid_lookup,
            keys_manager.clone(),
            network.to_bitcoin(),
            process_events_tx.clone(),
        ));
        let async_payments_msg_handler = IgnoringMessageHandler {};
        let dns_resolver = IgnoringMessageHandler {};
        let custom_onion_msg_handler = IgnoringMessageHandler {};
        let onion_messenger = Arc::new(LexeOnionMessengerType::new(
            keys_manager.clone(),
            keys_manager.clone(),
            logger.clone(),
            channel_manager.clone(),
            message_router,
            offers_handler.clone(),
            async_payments_msg_handler,
            dns_resolver,
            custom_onion_msg_handler,
        ));

        // Initialize PeerManager
        let (peer_manager, process_events_task) = NodePeerManager::init(
            rng,
            keys_manager.clone(),
            channel_manager.clone(),
            onion_messenger.clone(),
            chain_monitor.clone(),
            logger.clone(),
            process_events_tx,
            process_events_rx,
            shutdown.clone(),
        );
        static_tasks.push(process_events_task);

        // Init payments manager
        let (onchain_recv_tx, onchain_recv_rx) = notify::channel();
        let finalized_cache_capacity = 64;
        let (payments_manager, payments_tasks) = PaymentsManager::new(
            persister.clone(),
            channel_manager.clone(),
            router.clone(),
            backend_api.clone(),
            hba_offer_ids.clone(),
            finalized_cache_capacity,
            pending_payments,
            client_budgets,
            wallet.clone(),
            tx_broadcaster.clone(),
            onchain_recv_rx,
            test_event_tx.clone(),
            shutdown.clone(),
        );
        static_tasks.extend(payments_tasks);

        // Notify NWC clients of completed payments, if we can reach the relay.
        // Subscribe now, before any payments finalize.
        if let Some(relay_api) = relay_api {
            static_tasks.push(nwc::notifier::spawn_nwc_notifier_task(
                payments_manager.subscribe_finalized(),
                payments_manager.clone(),
                nwc_clients.clone(),
                relay_api,
                shutdown.clone(),
            ));
        }

        // Initialize the event handler
        let channel_events_bus = EventsBus::new();
        let event_handler = NodeEventHandler {
            ctx: Arc::new(event_handler::EventCtx {
                user_pk,
                lsp: args.lsp.clone(),
                lsp_api: lsp_api.clone(),
                persister: persister.clone(),
                fee_estimates: fee_estimates.clone(),
                tx_broadcaster: tx_broadcaster.clone(),
                wallet: wallet.clone(),
                bump_transaction_handler,
                channel_manager: channel_manager.clone(),
                keys_manager: keys_manager.clone(),
                network_graph: network_graph.clone(),
                scorer: scorer.clone(),
                payments_manager: payments_manager.clone(),

                channel_events_bus: channel_events_bus.clone(),
                eph_tasks_tx: eph_tasks_tx.clone(),
                runner_tx: runner_tx.clone(),
                test_event_tx: test_event_tx.clone(),
                shutdown: shutdown.clone(),
            }),
        };

        // Spawn task to replay any unhandled events
        static_tasks
            .push(event::spawn_event_replayer_task(event_handler.clone()));

        // Set up the channel monitor persistence task
        let monitor_persister_shutdown = NotifyOnce::new();
        let max_active_persists = 4;
        let task = ChannelMonitorPersister::new(
            persister.clone(),
            channel_manager.clone(),
            chain_monitor.clone(),
            channel_monitor_persister_rx,
            shutdown.clone(),
            monitor_persister_shutdown.clone(),
            Some(backup_persister_shutdown),
            max_active_persists,
        )
        .spawn();
        static_tasks.push(task);

        for worker in backup_persisters {
            static_tasks.push(worker.spawn());
        }

        // Spawn the auto-withdrawal task.
        let lsp_connected = NotifyOnce::new();
        let auto_withdraw_ctx = AutoWithdrawCtx {
            chain_monitor: chain_monitor.clone(),
            channel_events_bus: channel_events_bus.clone(),
            channel_manager: channel_manager.clone(),
            fee_estimates: fee_estimates.clone(),
            network,
            payments_manager: payments_manager.clone(),
            settings: settings.clone(),
            tx_broadcaster: tx_broadcaster.clone(),
            wallet: wallet.clone(),
        };
        let auto_withdraw_task = auto_withdraw::spawn_auto_withdraw_task(
            auto_withdraw_ctx,
            lsp_connected.clone(),
            shutdown.clone(),
        );
        static_tasks.push(auto_withdraw_task);

        // Start the user API server.
        let lsp_info = args.lsp.clone();
        let eph_ca_cert = EphemeralIssuingCaCert::from_root_seed(&root_seed);
        let eph_ca_cert_der = eph_ca_cert
            .serialize_der_self_signed()
            .map(Arc::new)
            .context("Failed to serialize ephemeral issuing CA cert")?;
        let rev_ca_cert =
            Arc::new(RevocableIssuingCaCert::from_root_seed(&root_seed));
        let node_pk = keys_manager
            .get_node_id(Recipient::Node)
            .map_err(|_| anyhow!("Failed to get node public key"))?;

        let router_state = Arc::new(RouterState {
            // --- Info --- //
            user_pk,
            network,
            measurement,
            version: version.clone(),
            config: config.clone(),
            settings,
            fee_estimates: fee_estimates.clone(),
            lsp_info: lsp_info.clone(),
            eph_ca_cert_der: eph_ca_cert_der.clone(),
            rev_ca_cert: rev_ca_cert.clone(),
            revocable_clients: revocable_clients.clone(),
            nwc_clients,
            continuation_mac_key: root_seed.derive_continuation_mac_key(),
            intercept_scids,
            gdrive_status: Arc::new(tokio::sync::Mutex::new(gdrive_status)),
            gdrive_oauth_config,
            deploy_env,
            node_pk: NodePk(node_pk),
            descriptors,
            legacy_descriptors,
            user_cache,
            partners,
            hba_offer_ids: hba_offer_ids.clone(),
            // --- Actors --- //
            backend_api,
            esplora: esplora.clone(),
            channel_manager: channel_manager.clone(),
            peer_manager: peer_manager.clone(),
            offers_handler,
            keys_manager: keys_manager.clone(),
            payments_manager: payments_manager.clone(),
            network_graph: network_graph.clone(),
            persister: persister.clone(),
            chain_monitor: chain_monitor.clone(),
            router: router.clone(),
            wallet: wallet.clone(),
            // --- Channels --- //
            bgp_control_tx,
            tx_broadcaster: tx_broadcaster.clone(),
            channel_events_bus,
            eph_tasks_tx: eph_tasks_tx.clone(),
            runner_tx: runner_tx.clone(),
            bdk_resync_tx,
            ldk_resync_tx,
            test_event_rx,
            shutdown: shutdown.clone(),
        });
        let user_listener =
            TcpListener::bind(net::LOCALHOST_WITH_EPHEMERAL_PORT)
                .context("Failed to bind user listener")?;
        let user_port = user_listener
            .local_addr()
            .context("Couldn't get user addr")?
            .port();
        let user_layer_config = LayerConfig {
            handling_timeout: Some(
                timeout::user_node_run_api::SERVER_HANDLER_TIMEOUT,
            ),
            // NOTE(phlip9): tokio mpsc channels already pre-allocate in
            // 32-entry chunks, so might as well use that capacity.
            buffer_size: Some(32),
            concurrency: Some(2),
            ..LayerConfig::default()
        };
        let (user_tls_config, user_dns) =
            lexe_tls::shared_seed::node_run_server_config(
                rng,
                &eph_ca_cert,
                &eph_ca_cert_der,
                &rev_ca_cert,
                revocable_clients,
            )
            .context("Failed to build owner service TLS config")?;
        const USER_SERVER_SPAN_NAME: &str = "(user-node-run-server)";
        let (user_server_task, _user_url) =
            lexe_api::server::spawn_server_task_with_listener(
                user_listener,
                server::user_router(router_state.clone()),
                user_layer_config,
                ServerConfig::default(),
                Some((user_tls_config, &user_dns)),
                USER_SERVER_SPAN_NAME.into(),
                info_span!(USER_SERVER_SPAN_NAME),
                shutdown.clone(),
            )
            .context("Failed to spawn user node run server task")?;
        static_tasks.push(user_server_task);

        let lexe_listener =
            TcpListener::bind(net::LOCALHOST_WITH_EPHEMERAL_PORT)
                .context("Failed to bind lexe listener")?;
        let lexe_port = lexe_listener.local_addr()?.port();
        const LEXE_SERVER_SPAN_NAME: &str = "(lexe-node-run-server)";
        let lexe_tls_and_dns = None;
        let lexe_layer_config = LayerConfig {
            body_limit: Some(constants::NODE_LEXE_API_BODY_LIMIT),
            handling_timeout: Some(
                timeout::lexe_node_run_api::SERVER_HANDLER_TIMEOUT,
            ),
            buffer_size: Some(constants::NODE_LEXE_API_BUFFER_SIZE),
            concurrency: Some(constants::NODE_LEXE_API_CONCURRENCY),
            ..LayerConfig::default()
        };
        let (lexe_server_task, _lexe_url) =
            lexe_api::server::spawn_server_task_with_listener(
                lexe_listener,
                server::lexe_router(router_state),
                lexe_layer_config,
                ServerConfig::default(),
                lexe_tls_and_dns,
                LEXE_SERVER_SPAN_NAME.into(),
                info_span!(LEXE_SERVER_SPAN_NAME),
                shutdown.clone(),
            )
            .context("Failed to spawn lexe node run server task")?;
        static_tasks.push(lexe_server_task);

        // Prepare the ports that we'll notify the runner of once we're ready
        let run_ports = RunPorts {
            user_pk,
            user_port,
            lexe_port,
        };

        // Spawn a task which periodically logs the node's node_info.
        let node_info_task = {
            let lsp_info = lsp_info.clone();
            let channel_manager = channel_manager.clone();
            let peer_manager = peer_manager.clone();
            let wallet = wallet.clone();
            let chain_monitor = chain_monitor.clone();
            let mut shutdown = shutdown.clone();

            const SPAN_NAME: &str = "(node-info-logger)";
            LxTask::spawn_with_span(
                SPAN_NAME,
                info_span!(SPAN_NAME),
                async move {
                    const LOG_INTERVAL: Duration = Duration::from_secs(20);
                    let mut interval = tokio::time::interval(LOG_INTERVAL);

                    loop {
                        tokio::select! {
                            _ = interval.tick() => (),
                            () = shutdown.recv() => break,
                        }

                        let channels = channel_manager.list_channels();
                        let mut node_info = lexe_ln::command::node_info(
                            version.clone(),
                            measurement,
                            user_pk,
                            &channel_manager,
                            &peer_manager,
                            &wallet,
                            &chain_monitor,
                            &channels,
                            Some(lsp_info.lsp_fees()),
                        );
                        // For privacy, zero out the on-chain balance so we
                        // don't leak this info in logs. Lexe can derive all of
                        // our LN balances by nature of being our LSP so there's
                        // no point in redacting the rest.
                        node_info.onchain_balance = OnchainBalance::ZERO;
                        let node_info_json = serde_json::to_string(&node_info)
                            .expect("Failed to serialize node info");
                        info!(
                            "Node info (on-chain zeroed out): {node_info_json}"
                        );
                    }
                },
            )
        };
        static_tasks.push(node_info_task);

        // Spawn lease renewal task
        const SPAN_NAME: &str = "(lease-renewer)";
        let lease_id = user_ctxt.lease_id;
        let lease_renewal_span = info_span!(SPAN_NAME, %user_pk, %lease_id);
        let lease_renewal_task =
            LxTask::spawn_with_span(SPAN_NAME, lease_renewal_span, {
                let user_pk = args.user_pk;

                let lease_renewal_interval =
                    Duration::from_secs(args.lease_renewal_interval_secs);
                let mut renewal_timer =
                    tokio::time::interval(lease_renewal_interval);

                let runner_api = runner_api.clone();
                let mut shutdown = shutdown.clone();

                async move {
                    loop {
                        tokio::select! {
                            _ = renewal_timer.tick() => {
                                trace!("Renewing lease");

                                let req = UserLeaseRenewalRequest {
                                    lease_id,
                                    user_pk,
                                    timestamp: TimestampMs::now(),
                                };

                                match runner_api.renew_lease(&req).await {
                                    Ok(_) => trace!("Success: renewed lease"),
                                    Err(e) => {
                                        error!("Failed to renew lease: {e:#}");
                                        // If we fail to renew the lease for any
                                        // reason, we should shut down.
                                        return shutdown.send();
                                    }
                                }
                            }
                            () = shutdown.recv() => return,
                        }
                    }
                }
            });
        static_tasks.push(lease_renewal_task);

        // Init background processor. User nodes can't be observed from the
        // outside, so there is no point in having any forwarding delay.
        let forward_delay_range_ms = 0..1;
        let htlcs_forwarded_bus = EventsBus::new();
        let bgp_task = background_processor::start(
            channel_manager.clone(),
            peer_manager.clone(),
            persister.clone(),
            chain_monitor.clone(),
            channel_monitor_persister_tx,
            bgp_control_rx,
            event_handler,
            forward_delay_range_ms,
            htlcs_forwarded_bus,
            monitor_persister_shutdown,
            shutdown.clone(),
        );
        static_tasks.push(bgp_task);

        // Ensure channels are using the most up-to-date config.
        channel_manager.check_channel_configs(&config);

        // Wait for the HBA task to complete before finishing init.
        // A failure here should abort node startup since it indicates an issue
        // that requires investigation.
        hba_task
            .await
            .context("HBA task panicked")?
            .context("HBA task failed")?;

        // Spawn legacy wallet sweep task if migration marker exists.
        // This sweeps funds from the old non-BIP39-compatible derivation path
        // to the new BIP39-compatible wallet.
        if initial_migrations.is_applied(migrations::MARKER_LEGACY_BDK) {
            let legacy_master_xprv =
                root_seed.derive_legacy_master_xprv(network);
            let sweep_ctx = legacy_sweep::LegacySweepCtx {
                legacy_master_xprv,
                network,
                esplora: esplora.clone(),
                tx_broadcaster: tx_broadcaster.clone(),
                fee_estimates: fee_estimates.clone(),
                coin_selector: LexeCoinSelector::default(),
                payments_manager: payments_manager.clone(),
                persister: persister.clone(),
                new_wallet: wallet.clone(),
            };
            let sweep_task = legacy_sweep::spawn_legacy_sweep_task(sweep_ctx);
            let _ = eph_tasks_tx.try_send(sweep_task);
        }

        // Check our spendable failed onchain payments, if the check is due.
        let failed_payments_task = payments_manager
            .spawn_spendable_failed_onchain_payments_checker(
                esplora.clone(),
                node_state,
                shutdown.clone(),
            );
        let _ = eph_tasks_tx.try_send(failed_payments_task);

        let elapsed = init_start.elapsed().as_millis();
        info!("Node initialization complete. <{elapsed}ms>");

        // Build and return the UserNode
        let node = Self {
            // General
            args,
            deploy_env,
            run_ports,
            static_tasks,
            eph_tasks_tx,
            shutdown,
            user_pk,
            runner_api,

            // Actors
            chain_monitor,
            channel_manager,
            esplora,
            wallet,
            fee_estimates,
            tx_broadcaster,
            keys_manager,
            logger,
            network_graph,
            onion_messenger,
            payments_manager,
            peer_manager,
            persister,
            router,
            scorer,
        };
        let sync_ctx = SyncContext {
            init_start,
            ldk_sync_client,
            sync_timeout: usernode_sync_timeout,
            onchain_recv_tx,
            bdk_resync_rx,
            ldk_resync_rx,
            lsp_connected,
        };
        let run_ctx = RunContext { eph_tasks_rx };
        Ok((node, sync_ctx, run_ctx))
    }

    pub async fn sync(&mut self, sync_ctx: SyncContext) -> anyhow::Result<()> {
        info!("Starting sync");

        // BDK: Do initial wallet sync
        let (first_bdk_sync_tx, first_bdk_sync_rx) = oneshot::channel();
        self.static_tasks.push(sync::spawn_bdk_sync_task(
            self.esplora.clone(),
            self.wallet.clone(),
            sync_ctx.onchain_recv_tx,
            first_bdk_sync_tx,
            sync_ctx.bdk_resync_rx,
            self.shutdown.clone(),
            sync_ctx.sync_timeout,
        ));
        let bdk_sync_fut = first_bdk_sync_rx
            .map(|res| res.context("Failed to recv result of first BDK sync"));

        // LDK: Do initial tx sync
        let (first_ldk_sync_tx, first_ldk_sync_rx) = oneshot::channel();
        self.static_tasks.push(sync::spawn_ldk_sync_task(
            self.channel_manager.clone(),
            self.chain_monitor.clone(),
            sync_ctx.ldk_sync_client,
            first_ldk_sync_tx,
            sync_ctx.ldk_resync_rx,
            self.shutdown.clone(),
            sync_ctx.sync_timeout,
        ));
        let ldk_sync_fut = first_ldk_sync_rx
            .map(|res| res.context("Failed to recv result of first LDK sync"));

        // Sync BDK and LDK concurrently
        let (try_first_bdk_sync, try_first_ldk_sync) =
            tokio::try_join!(bdk_sync_fut, ldk_sync_fut)?;
        try_first_bdk_sync.context("Initial BDK sync failed")?;
        try_first_ldk_sync.context("Initial LDK sync failed")?;

        // Notify runner of our successful sync.
        // We spawn in a task so as not to delay the ready callback.
        let sync_succ_task = {
            let runner_api = self.runner_api.clone();
            let user_pk = self.user_pk;

            const SPAN_NAME: &str = "(sync-success-notify)";
            LxTask::spawn_with_span(
                SPAN_NAME,
                info_span!(SPAN_NAME),
                async move {
                    match runner_api.sync_succ(user_pk).await {
                        Ok(_) => debug!("Notified runner of successful sync"),
                        Err(e) => warn!("Failed to notify sync success: {e:#}"),
                    }
                },
            )
        };
        let _ = self.eph_tasks_tx.send(sync_succ_task).await;

        // Reconnect to Lexe's LSP.
        // We only reconnect to the LSP *after* we have completed init + sync,
        // as it's our signal to the LSP that we are ready to receive messages.
        let connector_task = p2p::connect_to_lsp_then_spawn_connector_task(
            self.peer_manager.clone(),
            &self.args.lsp,
            self.eph_tasks_tx.clone(),
            self.shutdown.clone(),
        )
        .await
        .context("connect_to_lsp_then_spawn_connector_task failed")?;
        self.static_tasks.push(connector_task);
        sync_ctx.lsp_connected.send();

        let total_elapsed = sync_ctx.init_start.elapsed().as_millis();
        info!("Sync complete. Total init + sync time: <{total_elapsed}ms>");

        Ok(())
    }

    /// Spawns a task which responds to readiness waiters with our `RunPorts`.
    ///
    /// Must be called only after [`sync`] has completed, i.e. after we have
    /// reconnected to Lexe's LSP. This is because the LSP's HTLCIntercepted
    /// event handler might be waiting on the MegaRunner which is waiting on
    /// the UserRunner, with the intention of opening a JIT channel with us as
    /// soon as the usernode is ready. Thus, to ensure that the LSP is
    /// connected to us when it makes its open_channel request, we reconnect
    /// to the LSP *before* responding to any readiness waiters.
    ///
    /// [`sync`]: Self::sync
    pub fn spawn_ports_responder(
        &mut self,
        mut user_ready_waiter_rx: mpsc::Receiver<
            oneshot::Sender<Result<RunPorts, MegaApiError>>,
        >,
    ) {
        let run_ports = self.run_ports;
        let mut shutdown = self.shutdown.clone();

        const SPAN_NAME: &str = "(ports-responder)";
        let ports_responder_task = LxTask::spawn_with_span(
            SPAN_NAME,
            info_span!(SPAN_NAME),
            async move {
                loop {
                    tokio::select! {
                        biased;
                        Some(user_ready_waiter) =
                            user_ready_waiter_rx.recv() => {
                            let _ = user_ready_waiter.send(Ok(run_ports));
                        }
                        () = shutdown.recv() => return,
                    }
                }
            },
        );
        self.static_tasks.push(ports_responder_task);
    }

    pub async fn run(self, run_ctx: RunContext) -> anyhow::Result<()> {
        info!("Running...");

        // Sync complete. Trigger shutdown if we were asked to do so after sync.
        if self.args.shutdown_after_sync {
            self.shutdown.send();
        }

        // --- Run --- //

        task::try_join_tasks_and_shutdown(
            self.static_tasks,
            run_ctx.eph_tasks_rx,
            self.shutdown.clone(),
            timeout::usernode::SHUTDOWN_TIMEOUT,
        )
        .await
        .context("Error awaiting tasks")?;

        Ok(())
    }
}

struct ProvisionedSecrets {
    user: User,
    root_seed: RootSeed,
    deploy_env: DeployEnv,
    network: Network,
    user_key_pair: ed25519::KeyPair,
    #[allow(unused)] // May be used to generate `NodePkProof`s later
    node_key_pair: secp256k1::Keypair,
}

/// Fetches and validates previously provisioned secrets from the API.
// Really this could just take `&dyn NodeBackendApi` but dyn upcasting is
// marked as incomplete and not yet safe to use as of 2023-02-01.
// https://github.com/rust-lang/rust/issues/65991
async fn fetch_provisioned_secrets(
    backend_api: &NodeBackendClient,
    user_pk: UserPk,
    measurement: Measurement,
    machine_id: MachineId,
) -> anyhow::Result<ProvisionedSecrets> {
    debug!(%user_pk, %measurement, %machine_id, "fetching provisioned secrets");
    let sealed_seed_id = SealedSeedId {
        user_pk,
        measurement,
        machine_id,
    };

    let (try_maybe_user, try_maybe_sealed_seed) = tokio::join!(
        backend_api.get_user(user_pk),
        backend_api.get_sealed_seed(&sealed_seed_id)
    );

    let maybe_user = try_maybe_user.context("Error while fetching user")?;
    let maybe_sealed_seed =
        try_maybe_sealed_seed.context("Error while fetching sealed seed")?;

    match (maybe_user.maybe_user, maybe_sealed_seed.maybe_seed) {
        (Some(user), Some(sealed_seed)) => {
            let db_user_pk = user.user_pk;
            let db_node_pk = user.node_pk;
            ensure!(
                db_user_pk == user_pk,
                "UserPk {db_user_pk} from DB didn't match {user_pk} from CLI"
            );

            let (root_seed, deploy_env, unsealed_network) = sealed_seed
                .unseal_and_validate(&sealed_seed_id)
                .context("Could not validate or unseal sealed seed")?;

            let user_key_pair = root_seed.derive_user_key_pair();
            let derived_user_pk =
                UserPk::from_ref(user_key_pair.public_key().as_array());
            let derived_node_key_pair = root_seed.derive_node_key_pair();
            let derived_node_pk = NodePk(derived_node_key_pair.public_key());

            ensure!(
                &user_pk == derived_user_pk,
                "The user_pk derived from the sealed seed {derived_user_pk} \
                doesn't match the user_pk from CLI {user_pk}"
            );
            ensure!(
                db_node_pk == derived_node_pk,
                "The node_pk derived from the sealed seed {derived_node_pk} \
                doesn't match the node_pk from CLI {db_node_pk}"
            );

            Ok(ProvisionedSecrets {
                user,
                root_seed,
                deploy_env,
                network: unsealed_network,
                user_key_pair,
                node_key_pair: derived_node_key_pair,
            })
        }
        (None, None) => bail!("User does not exist yet"),
        (Some(_), None) => bail!(
            "User account exists but this node version is not provisioned yet"
        ),
        (None, Some(_)) => bail!(
            "CORRUPT: somehow the User does not exist but this user node is \
             provisioned!!!"
        ),
    }
}

/// Private helpers for the `node::run` module.
mod helpers {
    use super::*;

    /// Spawns a task to ensure that a Human Bitcoin Address (HBA) is claimed
    /// and migrated to v2 offer format if necessary, then writes the active
    /// offer ID into `hba_offer_ids`.
    pub(super) fn spawn_hba_task(
        persister: Arc<NodePersister>,
        channel_manager: NodeChannelManager,
        initial_migrations: Arc<Migrations>,
        hba_offer_ids: Arc<RwLock<HashSet<OfferId>>>,
    ) -> LxTask<anyhow::Result<()>> {
        const SPAN_NAME: &str = "(claim-human-bitcoin-address)";
        LxTask::spawn_with_span(SPAN_NAME, info_span!(SPAN_NAME), async move {
            let token = persister.get_token().await?;
            let generated_username = persister
                .backend_api()
                .get_generated_username(token.clone())
                .await
                .context("get_generated_username failed")?;

            if !generated_username.already_claimed {
                // - Fresh node: Claim HBA with v2 offer format. - //

                // Create a fresh offer, encoding the unclaimed generated
                // username into the offer
                let username = generated_username.username;
                let offer_req = lexe_ln::command::hba_offer_request(&username)
                    .context("Failed to build HBA offer request (fresh)")?;
                let offer_resp =
                    lexe_ln::command::create_offer(offer_req, &channel_manager)
                        .await
                        .context("Failed to create HBA offer")?;
                let offer_id = offer_resp.offer.id();

                // Claim the HBA with generated username and associated offer
                let req = UpsertGeneratedHumanBitcoinAddress {
                    offer: offer_resp.offer,
                    username,
                };
                persister
                    .backend_api()
                    .upsert_generated_human_bitcoin_address(req, token)
                    .await
                    .context("upsert_generated_human_bitcoin_address failed")?;

                // Mark migration applied since we just created a v2 offer.
                Migrations::mark_applied(
                    &*persister,
                    migrations::MARKER_HBA_OFFER_V2,
                )
                .await
                .context("Failed to mark HBA offer v2 migration")?;

                hba_offer_ids.write().unwrap().insert(offer_id);
            } else if !initial_migrations
                .is_applied(migrations::MARKER_HBA_OFFER_V2)
            {
                // - Existing node with v1 offer: Migrate to v2 format. - //

                // Get existing HBA
                let active = persister
                    .backend_api()
                    .get_human_bitcoin_address(token.clone())
                    .await
                    .context("get_human_bitcoin_address failed")?
                    .hba;

                // Regenerate the offer in v2 format
                let username = active.hba.username;
                info!("Migrating HBA offer to v2 format");

                let offer_req = lexe_ln::command::hba_offer_request(&username)
                    .context("Failed to build HBA offer request (regen)")?;
                let offer =
                    lexe_ln::command::create_offer(offer_req, &channel_manager)
                        .await
                        .context("Failed to create HBA offer")?;
                let offer_id = offer.offer.id();

                // Refresh through the endpoint matching the active HBA's kind.
                if active.hba.is_generated {
                    let req = UpsertGeneratedHumanBitcoinAddress {
                        offer: offer.offer,
                        username,
                    };
                    persister
                        .backend_api()
                        .upsert_generated_human_bitcoin_address(req, token)
                        .await
                        .context(
                            "upsert_generated_human_bitcoin_address failed",
                        )?;
                } else {
                    let req = UpsertCustomHumanBitcoinAddress {
                        username,
                        offer: offer.offer,
                    };
                    persister
                        .backend_api()
                        .upsert_custom_human_bitcoin_address(req, token)
                        .await
                        .context(
                            "upsert_custom_human_bitcoin_address failed",
                        )?;
                }

                hba_offer_ids.write().unwrap().insert(offer_id);

                // Migration complete
                Migrations::mark_applied(
                    &*persister,
                    migrations::MARKER_HBA_OFFER_V2,
                )
                .await
                .context("Failed to mark HBA offer v2 migration")?;
            } else {
                // - Already on v2: just cache the active HBA offer. - //
                let active = persister
                    .backend_api()
                    .get_human_bitcoin_address(token)
                    .await
                    .context("get_human_bitcoin_address failed")?
                    .hba;
                let offer_id = active.hba.offer.id();
                hba_offer_ids.write().unwrap().insert(offer_id);
            }

            anyhow::Ok(())
        })
    }
}
