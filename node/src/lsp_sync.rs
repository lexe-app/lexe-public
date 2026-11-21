use std::{
    io::Cursor,
    sync::{Arc, Mutex},
    time::Duration,
};

use anyhow::{Context, anyhow, ensure};
use lexe_api::def::NodeLspApi;
use lexe_common::time::{DisplayMs, TimestampMs};
use lexe_ln::{
    alias::NetworkGraphType,
    graph_sync,
    logger::LexeTracingLogger,
    scorer::{LexeScorer, LspLiquidity},
};
use lexe_tokio::{notify_once::NotifyOnce, task::LxTask};
use lightning::{routing::scoring::ScoreUpdate, util::ser::ReadableArgs};
use tokio::time::{self, Instant};
use tracing::{debug, info, info_span, warn};

use crate::client::NodeLspClient;

/// Fetches the LSP's network graph snapshot and applies any subsequent graph
/// updates. Returns the graph along with the latest update timestamp
/// (`generated_at_ms`) for [`LspSync::new`].
pub(crate) async fn fetch_network_graph(
    lsp_api: &NodeLspClient,
    logger: LexeTracingLogger,
) -> anyhow::Result<(NetworkGraphType, u64)> {
    let requested_at = Instant::now();
    let snapshot = lsp_api
        .get_network_graph()
        .await
        .context("Couldn't fetch serialized network graph")?;
    let snapshot_size = snapshot.len();
    info!("Network graph binary size: {snapshot_size} bytes");
    let network_graph =
        NetworkGraphType::read(&mut Cursor::new(&snapshot), logger)
            .map_err(|e| anyhow!("Couldn't deser network graph: {e:#}"))?;
    drop(snapshot);

    let body = lsp_api
        .get_graph_updates()
        .await
        .context("Couldn't fetch graph updates")?;
    let elapsed = requested_at.elapsed();
    let (header, _) = graph_sync::apply_updates(&network_graph, &body)
        .map_err(|e| anyhow!("Couldn't apply graph updates: {e:#}"))?;

    // Ensure the update window covers the time since we requested the snapshot;
    // otherwise we may have missed changes (e.g. if the LSP restarted or
    // startup stalled).
    let covered = Duration::from_millis(
        header
            .generated_at_ms
            .saturating_sub(header.covered_since_ms),
    );
    ensure!(
        elapsed <= covered,
        "Graph updates cover {covered:?}, but we requested the snapshot \
         {elapsed:?} ago",
    );

    Ok((network_graph, header.generated_at_ms))
}

// --- LspSync --- //

/// Periodically refreshes the meganode's routing state from the LSP (channel
/// liquidity and network graph updates) and decays the scorer.
pub(crate) struct LspSync {
    lsp_api: Arc<NodeLspClient>,
    network_graph: Arc<NetworkGraphType>,
    scorer: Arc<Mutex<LexeScorer>>,
    /// `generated_at_ms` from the last applied graph updates.
    graph_updated_at_ms: u64,
}

impl LspSync {
    /// How often to poll the LSP for external channel liquidity and graph
    /// updates. The LSP's update window is sized for this interval.
    const SYNC_INTERVAL: Duration = Duration::from_secs(30);
    /// How often to decay the scorer.
    const DECAY_INTERVAL: Duration = Duration::from_secs(15 * 60);

    /// Expects `scorer` to be freshly initialized from the LSP's external
    /// channels and `network_graph` from [`fetch_network_graph`].
    pub(crate) fn new(
        lsp_api: Arc<NodeLspClient>,
        network_graph: Arc<NetworkGraphType>,
        scorer: Arc<Mutex<LexeScorer>>,
        graph_updated_at_ms: u64,
    ) -> Self {
        Self {
            lsp_api,
            network_graph,
            scorer,
            graph_updated_at_ms,
        }
    }

    pub(crate) fn spawn(self, shutdown: NotifyOnce) -> LxTask<()> {
        const SPAN_NAME: &str = "(lsp-sync)";
        LxTask::spawn_with_span(
            SPAN_NAME,
            info_span!(SPAN_NAME),
            self.run(shutdown),
        )
    }

    async fn run(mut self, mut shutdown: NotifyOnce) {
        // Initial state was just fetched at startup, so skip the first ticks.
        let now = Instant::now();
        let mut sync_interval =
            time::interval_at(now + Self::SYNC_INTERVAL, Self::SYNC_INTERVAL);
        let mut decay_interval =
            time::interval_at(now + Self::DECAY_INTERVAL, Self::DECAY_INTERVAL);

        loop {
            tokio::select! {
                biased;
                () = shutdown.recv() => break,
                _ = sync_interval.tick() => (),
                _ = decay_interval.tick() => {
                    self.decay_scorer();
                    continue;
                }
            }

            tokio::select! {
                biased;
                () = shutdown.recv() => break,
                () = self.sync() => (),
            }
        }

        info!("LSP sync task complete");
    }

    async fn sync(&mut self) {
        // Fetch both concurrently, so a slow response can't delay applying the
        // other.
        let ((), graph_result) =
            tokio::join!(self.update_liquidity(), self.sync_graph());
        match graph_result {
            Ok(updated_at_ms) => self.graph_updated_at_ms = updated_at_ms,
            Err(e) => warn!("{e:#}"),
        }
    }

    async fn update_liquidity(&self) {
        match self.lsp_api.get_external_channels().await {
            Ok(external_channels) => {
                let channels = &external_channels.channels;
                let liquidity = LspLiquidity::from_external_channels(channels);
                self.scorer.lock().unwrap().set_lsp_liquidity(liquidity);
                let num_channels = channels.len();
                debug!(num_channels, "Updated LSP liquidity");
            }
            Err(e) => warn!("Couldn't fetch LSP external channels: {e:#}"),
        }
    }

    /// Fetches and applies graph updates from the LSP, returning
    /// `generated_at_ms`.
    async fn sync_graph(&self) -> anyhow::Result<u64> {
        let body = self
            .lsp_api
            .get_graph_updates()
            .await
            .context("Couldn't fetch graph updates")?;

        let start = Instant::now();
        let (header, num_applied) =
            graph_sync::apply_updates(&self.network_graph, &body)
                .map_err(|e| anyhow!("Couldn't apply graph updates: {e:#}"))?;
        let elapsed = DisplayMs(start.elapsed());

        let missed_ms = header
            .covered_since_ms
            .saturating_sub(self.graph_updated_at_ms);
        if missed_ms > 0 {
            warn!("Missed up to {missed_ms}ms of network graph updates");
        }

        let graph = self.network_graph.read_only();
        let num_channels = graph.channels().len();
        let num_nodes = graph.nodes().len();
        let num_bytes = body.len();
        debug!(
            num_bytes,
            num_applied,
            %elapsed,
            num_channels,
            num_nodes,
            "Applied graph updates",
        );
        Ok(header.generated_at_ms)
    }

    fn decay_scorer(&self) {
        let now = TimestampMs::now().to_duration();
        self.scorer.lock().unwrap().time_passed(now);
        debug!("Decayed scorer");
    }
}
