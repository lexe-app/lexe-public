use std::{
    io::Cursor,
    sync::{Arc, Mutex},
    time::Duration,
};

use anyhow::{Context, anyhow, ensure};
use lexe_api::{
    cli::{
        OAuthConfig,
        node::{BlockstreamToken, VssProviderConfig},
    },
    def::NodeLspApi,
    types::{UserLeaseId, partners::PartnersInfo},
};
use lexe_common::{
    api::user::NodePk, constants::timeout, env::DeployEnv, ln::network::Network,
};
use lexe_crypto::rng::Crng;
use lexe_enclave::enclave;
use lexe_ln::{
    alias::{NetworkGraphType, ProbabilisticScorerType},
    esplora::{self, FeeEstimates, LexeEsplora},
    logger::LexeTracingLogger,
    scorer::{LexeScorer, LspLiquidity},
};
use lexe_tls_attest_server as tls_attest;
use lexe_tokio::{notify_once::NotifyOnce, task::LxTask};
use lightning::util::{config::UserConfig, ser::ReadableArgs};
use tokio::sync::mpsc;
use tracing::info;

use crate::{
    channel_manager,
    client::{NodeBackendClient, NodeLspClient, NodeRelayClient, RunnerClient},
    lsp_liquidity::LspLiquidityUpdater,
    runner::UserRunnerCommand,
    user_cache::UserCache,
    vss_persister::VssProvider,
};

/// Usernode-specific context initialized by the meganode.
pub(crate) struct UserContext {
    /// The lease ID for this user node.
    pub lease_id: UserLeaseId,
    /// Notifies this specific usernode that it should shut down.
    pub user_shutdown: NotifyOnce,
}

/// Run context shared between all usernodes running on this meganode.
#[derive(Clone)]
pub(crate) struct MegaContext {
    /// The backend API client for user nodes.
    /// NOTE: This uses NodeMode::Run so should not be used for provisioning.
    pub backend_api: Arc<NodeBackendClient>,
    /// The channel manager config for user nodes.
    pub config: Arc<UserConfig>,
    /// The configuration info for Google OAuth2.
    /// Required only if running in staging / prod.
    pub gdrive_oauth_config: Option<Arc<OAuthConfig>>,
    /// The Esplora client for blockchain data.
    /// NOTE: LexeEsplora can be shared but EsploraSyncClient can't because
    /// EsploraSyncClient holds state internally.
    pub esplora: Arc<LexeEsplora>,
    /// On-chain fee estimates, periodically updated by [`LexeEsplora`].
    pub fee_estimates: Arc<FeeEstimates>,
    /// The logger for user nodes.
    pub logger: LexeTracingLogger,
    /// The LSP API client for user nodes.
    /// NOTE: This uses NodeMode::Run so should not be used for provisioning.
    pub lsp_api: Arc<NodeLspClient>,
    /// The machine ID of the enclave.
    pub machine_id: enclave::MachineId,
    /// The measurement of the enclave.
    pub measurement: enclave::Measurement,
    /// The Lightning Network graph for routing.
    pub network_graph: Arc<NetworkGraphType>,
    /// Policy information for Lexe partners that user nodes need to know.
    /// Includes data like the revshare schedules.
    pub partners: Arc<PartnersInfo>,
    /// The nostr relay's API client for user nodes, if the relay is running.
    /// NOTE: This uses NodeMode::Run so should not be used for provisioning.
    pub relay_api: Option<Arc<NodeRelayClient>>,
    /// The runner API client for user nodes.
    /// NOTE: This uses NodeMode::Run so should not be used for provisioning.
    pub runner_api: Arc<RunnerClient>,
    /// Channel to send commands to the UserRunner.
    pub runner_tx: mpsc::Sender<UserRunnerCommand>,
    /// The scorer for pathfinding.
    pub scorer: Arc<Mutex<LexeScorer>>,
    /// Caches whether users exist.
    pub user_cache: Arc<UserCache>,
    /// BDK/LDK sync timeout for user nodes.
    pub usernode_sync_timeout: Duration,
    /// The untrusted deploy environment.
    pub untrusted_deploy_env: DeployEnv,
    /// The untrusted network.
    pub untrusted_network: Network,
    /// The semantic version of the node.
    pub version: semver::Version,
    /// Shared HTTP clients for VSS backups.
    pub vss_providers: Arc<[VssProvider]>,
}

impl MegaContext {
    const NODE_MODE: tls_attest::NodeMode = tls_attest::NodeMode::Run;

    /// Creates a [`MegaContext`]; also returns spawned `static_tasks`.
    ///
    /// The returned `static_tasks` are expected to shutdown after
    /// `mega_shutdown` is notified. They are awaited on by the meganode itself.
    pub async fn init(
        rng: &mut impl Crng,
        backend_url: String,
        lsp_url: String,
        lsp_node_pk: NodePk,
        nostr_relay_url: Option<String>,
        runner_url: String,
        blockstream_token: Option<BlockstreamToken>,
        gdrive_oauth_config: Option<OAuthConfig>,
        partners: PartnersInfo,
        usernode_sync_timeout_secs: Option<u64>,
        untrusted_deploy_env: DeployEnv,
        untrusted_esplora_urls: Vec<String>,
        untrusted_network: Network,
        vss_providers: Vec<VssProviderConfig>,
        runner_tx: mpsc::Sender<UserRunnerCommand>,
        mega_shutdown: NotifyOnce,
    ) -> anyhow::Result<(Self, Vec<LxTask<()>>)> {
        let logger = LexeTracingLogger::new();

        let version = crate::version();
        let machine_id = enclave::machine_id();
        let measurement = enclave::measurement();

        // NOTE(phlip9): enclave::machine_id() implicitly ensures that we're on
        // a platform CPUSVN >= MinCpusvn::CURRENT.

        let config = channel_manager::get_config();

        let backend_api = NodeBackendClient::new(
            rng,
            untrusted_deploy_env,
            Self::NODE_MODE,
            backend_url,
        )
        .map(Arc::new)
        .context("Failed to init BackendClient")?;

        let runner_api = RunnerClient::new(
            rng,
            untrusted_deploy_env,
            Self::NODE_MODE,
            runner_url,
        )
        .map(Arc::new)
        .context("Failed to init RunnerClient")?;

        let lsp_api = NodeLspClient::new(
            rng,
            untrusted_deploy_env,
            Self::NODE_MODE,
            lsp_url,
        )
        .map(Arc::new)
        .context("Failed to init LspClient")?;

        let relay_api = nostr_relay_url
            .map(|relay_url| {
                NodeRelayClient::new(
                    rng,
                    untrusted_deploy_env,
                    Self::NODE_MODE,
                    relay_url,
                )
                .map(Arc::new)
            })
            .transpose()
            .context("Failed to init NodeRelayClient")?;

        let vss_providers = vss_providers
            .into_iter()
            .map(|config| {
                VssProvider::new(rng, &config, untrusted_deploy_env)
                    .with_context(|| {
                        format!("Failed to init VSS provider {:?}", config.name)
                    })
            })
            .collect::<anyhow::Result<Arc<[_]>>>()?;

        let mut static_tasks = Vec::with_capacity(20);

        // Only accept esplora urls whitelisted in the given `network`.
        let include_lexe = false;
        let esplora_urls = untrusted_esplora_urls
            .iter()
            .filter(|url| {
                esplora::url_is_whitelisted(
                    url,
                    untrusted_network,
                    include_lexe,
                )
            })
            .cloned()
            .collect::<Vec<String>>();
        ensure!(
            !esplora_urls.is_empty(),
            "None of the provided esplora urls were in whitelist: {urls:?}",
            urls = &untrusted_esplora_urls,
        );

        // Initialize esplora, network graph, and scorer concurrently
        #[rustfmt::skip] // Does not respect 80 char line width
        let (
            try_esplora_init,
            try_network_graph_bytes,
            try_scorer_bytes,
            try_external_channels,
        ) = tokio::join!(
            LexeEsplora::init_any(
                crate::client::USER_AGENT_EXTERNAL,
                esplora_urls,
                blockstream_token.as_ref().map(|token| token.0.as_str()),
                untrusted_network,
                mega_shutdown.clone(),
            ),
            lsp_api.get_network_graph(),
            lsp_api.get_prob_scorer(),
            lsp_api.get_external_channels(),
        );

        // Handle esplora initialization result
        let (esplora, fee_estimates, refresh_fees_task, esplora_url) =
            try_esplora_init.context("Failed to init esplora")?;
        info!(%esplora_url);
        static_tasks.push(refresh_fees_task);

        // Initialize network graph
        let network_graph = {
            let network_graph_bytes = try_network_graph_bytes
                .context("Could not fetch serialized network graph")?;
            let network_graph_size = network_graph_bytes.len();
            info!("Network graph binary size: {network_graph_size} bytes");
            let mut reader = Cursor::new(&network_graph_bytes);
            let read_args = logger.clone();
            NetworkGraphType::read(&mut reader, read_args)
                .map(Arc::new)
                .map_err(|e| anyhow!("Couldn't deser network graph: {e:#}"))?
        };

        // Initialize scorer
        let prob_scorer = {
            let scorer_bytes = try_scorer_bytes
                .context("Could not fetch serialized scorer")?;
            let decay_params = lexe_ln::constants::LEXE_SCORER_PARAMS;
            let read_args =
                (decay_params, network_graph.clone(), logger.clone());
            let mut reader = Cursor::new(&scorer_bytes);
            ProbabilisticScorerType::read(&mut reader, read_args)
                .map_err(|e| anyhow!("Couldn't deser prob scorer: {e:#}"))?
        };
        let external_channels = try_external_channels
            .context("Could not fetch LSP external channels")?;
        let scorer = Arc::new(Mutex::new(LexeScorer::new_user_node(
            prob_scorer,
            &lsp_node_pk,
            LspLiquidity::from_external_channels(&external_channels.channels),
        )));
        let lsp_liquidity_updater =
            LspLiquidityUpdater::new(lsp_api.clone(), scorer.clone());
        static_tasks.push(lsp_liquidity_updater.spawn(mega_shutdown));

        let gdrive_oauth_config = gdrive_oauth_config.map(Arc::new);
        let usernode_sync_timeout = usernode_sync_timeout_secs
            .map(Duration::from_secs)
            .unwrap_or(timeout::usernode::DEFAULT_SYNC_TIMEOUT);
        let user_cache = Arc::new(UserCache::new(backend_api.clone()));

        let partners = Arc::new(partners);

        let context = Self {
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
            partners,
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
        };

        Ok((context, static_tasks))
    }

    /// Create a dummy MegaContext for testing purposes.
    /// This creates a minimal context suitable for unit tests that don't need
    /// actual network connectivity. Uses real clients with fake URLs.
    #[cfg(test)]
    #[allow(dead_code)] // TODO(claude): Remove when used in tests
    pub fn dummy() -> Self {
        use std::sync::Mutex;

        use lexe_api::cli::LspInfo;
        use lexe_common::{env::DeployEnv, ln::network::Network};
        use lexe_crypto::rng::SysRng;
        use lexe_ln::{esplora::LexeEsplora, logger::LexeTracingLogger};
        use lightning::routing::{
            gossip::NetworkGraph, scoring::ProbabilisticScorer,
        };

        let logger = LexeTracingLogger::new();
        let network = Network::Regtest;
        let deploy_env = DeployEnv::Dev;

        let mut rng = SysRng::new();
        let fake_backend_url = String::new();
        let fake_runner_url = String::new();
        let fake_lsp_url = String::new();

        let backend_api = NodeBackendClient::new(
            &mut rng,
            deploy_env,
            Self::NODE_MODE,
            fake_backend_url,
        )
        .map(Arc::new)
        .expect("Should create backend API with fake URL");

        let runner_api = RunnerClient::new(
            &mut rng,
            deploy_env,
            Self::NODE_MODE,
            fake_runner_url,
        )
        .map(Arc::new)
        .expect("Should create runner API with fake URL");

        let lsp_api = NodeLspClient::new(
            &mut rng,
            deploy_env,
            Self::NODE_MODE,
            fake_lsp_url,
        )
        .map(Arc::new)
        .expect("Should create LSP API with fake URL");

        // Create dummy esplora and fee estimates
        let esplora = LexeEsplora::dummy();
        let fee_estimates = esplora.fee_estimates();

        // Create empty network graph
        let network_graph =
            Arc::new(NetworkGraph::new(network.to_bitcoin(), logger.clone()));

        // Create empty scorer
        let decay_params = lexe_ln::constants::LEXE_SCORER_PARAMS;
        let scorer = ProbabilisticScorer::new(
            decay_params,
            network_graph.clone(),
            logger.clone(),
        );
        let scorer = Arc::new(Mutex::new(LexeScorer::new_user_node(
            scorer,
            &LspInfo::dummy().node_pk,
            LspLiquidity::empty(),
        )));

        // Create other required fields
        let config = channel_manager::get_config();
        let version = crate::version();
        let machine_id = enclave::machine_id();
        let measurement = enclave::measurement();

        // Create a dummy runner_tx channel
        let (runner_tx, _runner_rx) = mpsc::channel(16);

        let partners = Arc::new(PartnersInfo::current());

        let user_cache = Arc::new(UserCache::new(backend_api.clone()));

        Self {
            backend_api,
            config,
            gdrive_oauth_config: None,
            esplora,
            fee_estimates,
            logger,
            lsp_api,
            machine_id,
            measurement,
            network_graph,
            partners,
            relay_api: None,
            runner_api,
            runner_tx,
            scorer,
            user_cache,
            usernode_sync_timeout: timeout::usernode::DEFAULT_SYNC_TIMEOUT,
            untrusted_deploy_env: deploy_env,
            untrusted_network: network,
            version,
            vss_providers: Arc::default(),
        }
    }
}
