use std::{
    collections::{HashMap, HashSet, VecDeque},
    fmt, mem,
    sync::{Arc, Mutex},
    time::Duration,
};

use anyhow::{Context, anyhow, ensure};
use futures::{StreamExt, stream::FuturesUnordered};
use lexe_common::ln::channel::{ChannelId, LxMonitorName};
use lexe_tokio::{notify_once::NotifyOnce, task::LxTask};
use lightning::{
    chain::{
        ChannelMonitorUpdateStatus, chainmonitor::LockedChannelMonitor,
        channelmonitor::ChannelMonitorUpdate,
    },
    util::persist::MonitorName,
};
use tokio::sync::{OnceCell, mpsc, oneshot};
use tracing::{debug, error, info, info_span, warn};

use crate::{
    alias::{ChannelMonitorType, LexeChainMonitorType, SignerType},
    logger::LexeTracingLogger,
    persister::{LightningPersisterMethods, persist_manager_and_flush},
    traits::{LexeChannelManager, LexePersister},
};

// --- Public API -- //

/// Shared implementation of the `Persist` trait's `persist_new_channel` /
/// `update_persisted_channel` callbacks for Lexe persisters: queue the monitor
/// update to the [`ChannelMonitorPersister`] task, then return `InProgress`,
/// which freezes the channel until the chain monitor is notified that
/// persistence completed. Triggers a shutdown if the update can't be queued.
/// Updates the [`ArchivedChannelAliasGuard`] refuses are never queued, so they
/// stay `InProgress` forever.
pub fn queue_monitor_persist(
    tx: &mpsc::Sender<ChannelMonitorPersisterCommand>,
    shutdown: &NotifyOnce,
    backlog_warn_threshold: usize,
    archived_channel_alias_guard: &ArchivedChannelAliasGuard,
    kind: ChannelMonitorUpdateKind,
    name: MonitorName,
    update: Option<&ChannelMonitorUpdate>,
    monitor: &ChannelMonitorType,
) -> ChannelMonitorUpdateStatus {
    let channel_id = ChannelId::from(monitor.channel_id());
    let name = LxMonitorName::from(name);
    let update_id = match kind {
        ChannelMonitorUpdateKind::New => Some(monitor.get_latest_update_id()),
        ChannelMonitorUpdateKind::Updated => update.map(|u| u.update_id),
    };
    let update = LxChannelMonitorUpdate::new(kind, channel_id, name, update_id);
    let update_span = update.span();

    update_span.in_scope(|| {
        if let Err(reason) =
            archived_channel_alias_guard.check(kind, channel_id)
        {
            error!("Refusing to persist channel monitor: {reason}");
            return;
        }

        info!("Persisting channel monitor");

        // Queue up the channel monitor update for persisting. Shut down if
        // we can't send the update for some reason.
        if let Err(e) = try_send_update(tx, update, backlog_warn_threshold) {
            // NOTE: Although failing to send the channel monitor update to
            // the channel monitor persistence task is a serious error, we
            // do not return a PermanentFailure here because that force
            // closes the channel.
            error!("Fatal: Couldn't send channel monitor update: {e:#}");
            shutdown.send();
        }
    });

    // As documented in the `Persist` trait docs, return `InProgress`,
    // which freezes the channel until persistence succeeds.
    ChannelMonitorUpdateStatus::InProgress
}

/// Queue a channel monitor update and warn if the queue is backed up.
fn try_send_update(
    tx: &mpsc::Sender<ChannelMonitorPersisterCommand>,
    update: LxChannelMonitorUpdate,
    backlog_warn_threshold: usize,
) -> Result<(), mpsc::error::TrySendError<()>> {
    tx.try_reserve()?
        .send(ChannelMonitorPersisterCommand::Update(update));

    let remaining_updates = tx.max_capacity() - tx.capacity();
    if remaining_updates > backlog_warn_threshold {
        warn!(
            "Channel monitor persist queue backlog: \
             {remaining_updates} updates remaining"
        );
    }

    Ok(())
}

/// Wait until every monitor update queued before this call has persisted.
///
/// Only one flush may be outstanding at a time.
pub async fn wait_flush(
    tx: &mpsc::Sender<ChannelMonitorPersisterCommand>,
) -> anyhow::Result<()> {
    let (flush_tx, flush_rx) = oneshot::channel();
    tx.send(ChannelMonitorPersisterCommand::Flush(flush_tx))
        .await
        .map_err(|_| anyhow!("Channel monitor persister queue closed"))?;
    flush_rx
        .await
        .map_err(|_| anyhow!("Channel monitor persister canceled flush"))
}

/// Locks the monitor named `name` to persist it in full. Fails if LDK no
/// longer holds it, e.g. it was archived after its persist was queued, even if
/// a monitor the [`ArchivedChannelAliasGuard`] refused now has its channel ID.
pub fn lock_monitor_to_persist<'a, PS: LexePersister>(
    chain_monitor: &'a LexeChainMonitorType<PS>,
    archived_channel_alias_guard: &ArchivedChannelAliasGuard,
    name: &LxMonitorName,
) -> anyhow::Result<LockedChannelMonitor<'a, SignerType>> {
    let channel_id = name.channel_id();
    let monitor = chain_monitor
        .get_monitor(lightning::ln::types::ChannelId::from(channel_id))
        .map_err(|()| anyhow!("No monitor for this channel ID"))?;
    // LDK registers a new monitor only after `persist_new_channel` returns, so
    // while we hold its lock, the guard knows whether it was refused.
    ensure!(
        !archived_channel_alias_guard.is_refused(channel_id),
        "Monitor was refused"
    );
    let found = LxMonitorName::from(monitor.persistence_key());
    ensure!(found == *name, "Found monitor {found} instead");
    Ok(monitor)
}

// --- ArchivedChannelAliasGuard --- //

/// Refuses to persist a new channel monitor whose channel ID matches an
/// archived monitor's, as LDK's own persisters do.
///
/// A v1 channel ID is derived from the funding outpoint, which the funder
/// picks, so once we archive a monitor, any peer can open a channel with the
/// same ID without funding it. On startup, LDK's claim replay looks up monitors
/// by channel ID alone and would treat a persisted monitor for that channel as
/// the archived channel's, which can make the node panic on every startup.
///
/// A refused monitor's later writes are refused too, since a full write, e.g.
/// from chain sync, would persist it all the same.
pub struct ArchivedChannelAliasGuard {
    /// Set once `state.archived` includes the monitors archived before
    /// startup.
    loaded: OnceCell<()>,
    state: Mutex<ArchivedChannelAliasGuardState>,
}

struct ArchivedChannelAliasGuardState {
    /// Channel IDs of archived monitors.
    archived: HashSet<ChannelId>,
    /// Channel IDs of new monitors we refused to persist.
    refused: HashSet<ChannelId>,
}

impl ArchivedChannelAliasGuard {
    pub fn new() -> Self {
        Self {
            loaded: OnceCell::new(),
            state: Mutex::new(ArchivedChannelAliasGuardState {
                archived: HashSet::new(),
                refused: HashSet::new(),
            }),
        }
    }

    /// Adds the channel IDs that `list` yields, which must include every
    /// monitor archived before startup, unless an earlier call already did.
    /// Every new monitor is refused until then, so call this before opening or
    /// accepting a channel.
    pub async fn load_archived(
        &self,
        list: impl Future<Output = anyhow::Result<Vec<ChannelId>>>,
    ) -> anyhow::Result<()> {
        self.loaded
            .get_or_try_init(|| async {
                let channel_ids = list.await?;
                self.state.lock().unwrap().archived.extend(channel_ids);
                Ok(())
            })
            .await
            .copied()
    }

    /// Records a monitor LDK archived. Call it from
    /// `Persist::archive_persisted_channel` whether or not archiving the file
    /// then succeeds, as LDK no longer holds the monitor either way.
    pub fn insert_archived(&self, channel_id: ChannelId) {
        self.state.lock().unwrap().archived.insert(channel_id);
    }

    /// Returns why the update must not be persisted, if it mustn't.
    fn check(
        &self,
        kind: ChannelMonitorUpdateKind,
        channel_id: ChannelId,
    ) -> Result<(), &'static str> {
        use ChannelMonitorUpdateKind::{New, Updated};

        let mut state = self.state.lock().unwrap();
        let reason = match kind {
            New if !self.loaded.initialized() =>
                "archived monitors aren't loaded yet",
            New if state.archived.contains(&channel_id) =>
                "an archived monitor has the same channel ID",
            Updated if state.refused.contains(&channel_id) =>
                "we refused this monitor's initial persist",
            New | Updated => return Ok(()),
        };
        state.refused.insert(channel_id);
        Err(reason)
    }

    fn is_refused(&self, channel_id: ChannelId) -> bool {
        self.state.lock().unwrap().refused.contains(&channel_id)
    }
}

// --- ChannelMonitorPersister -- //

/// An actor which persists channel monitors. Channel monitors are persisted
/// serially per-channel, and concurrently across channels.
///
/// Updates to a single channel monitor are coalesced, meaning that if multiple
/// updates are queued for the same `channel_id`, we only persist the channel
/// monitor once, though we still have to notify the chain monitor for each
/// `update_id` in the batch.
///
/// A [`ChannelMonitorPersisterCommand::Flush`] command responds once every
/// update received in the same command batch or an earlier batch has completed.
/// In other words, a flush happens after its entire command batch, regardless
/// of the commands' ordering within the channel. Including later updates from
/// the same `recv_many` batch is intentional; it's simpler to handle and more
/// efficient.
///
/// The primary source for updates is the
/// `Persist<SignerType>::update_persisted_channel` trait, which is impl'd by a
/// [`LexePersister`] implementor. We receive these updates via the
/// `channel_monitor_persister_rx` channel.
///
/// # Shutdown
///
/// The shutdown sequence for this task is special. LDK has noted that it may be
/// possible to generate monitor updates to be persisted after disconnecting
/// from a peer. However, we also disconnect from all peers in our peer
/// connector task in response to a shutdown signal, meaning that if the monitor
/// persister task is scheduled first and shuts down immediately, it won't be
/// around anymore when those monitor updates are queued. Thus, we trigger
/// `monitor_persister_shutdown` only *after* the BGP has completed its shutdown
/// sequence (during which it repersists the channel manager).
///
/// <https://discord.com/channels/915026692102316113/1367736643100086374/1367952226269663262>
///
/// Since the user node's backup persister tasks must live at least as long as
/// this task, we trigger them only once the monitor persister task has shut
/// down.
///
/// To summarize, the *typical* (not always!) trigger order of shutdowns is:
///
/// 1) `shutdown`
/// 2) `monitor_persister_shutdown`
/// 3) `backup_persister_shutdown`
pub struct ChannelMonitorPersister<CM, PS>
where
    CM: LexeChannelManager<PS>,
    PS: LexePersister,
{
    persister: PS,
    channel_manager: CM,
    chain_monitor: Arc<LexeChainMonitorType<PS>>,
    channel_monitor_persister_rx:
        mpsc::Receiver<ChannelMonitorPersisterCommand>,
    rx_is_closed: bool,
    shutdown: NotifyOnce,
    monitor_persister_shutdown: NotifyOnce,
    backup_persister_shutdown: Option<NotifyOnce>,

    /// Used to receive a batch of commands from
    /// `channel_monitor_persister_rx`.
    commands_buf: Vec<ChannelMonitorPersisterCommand>,

    /// Updates extracted from `commands_buf`.
    updates_buf: Vec<LxChannelMonitorUpdate>,

    /// Tracks pending updates and the single supported flush waiter.
    flush_state: FlushState,

    /// Per-channel monitor persist state.
    chanmon_persist_states: HashMap<ChannelId, MonitorPersistState>,

    /// Active persist operations that are currently in-flight.
    active_persists: FuturesUnordered<LxTask<Result<UpdateBatch, FatalError>>>,

    /// The number of in-flight pending persists. This is
    /// `active_persists.len()` but doesn't require traversing the whole queue.
    num_active_persists: u32,

    /// The maximum number of concurrent channel monitor persists we allow at
    /// any given time.
    ///
    /// If this value is too large, we may overload the backend and persists
    /// will timeout, leading to immediate shutdown. If this value is too
    /// small, we may lose some perf.
    max_active_persists: u32,
}

/// Tracks the persist state for a specific channel monitor.
struct MonitorPersistState {
    /// Whether a persist operation is currently in-flight for this monitor.
    is_persisting: bool,
    /// Updates queued behind the in-flight persist, grouped by epoch.
    queued_batches: VecDeque<UpdateBatch>,
}

/// A batch of channel monitor updates for a single channel. Since we persist
/// the entire channel monitor, we can persist once and notify the chain monitor
/// for all updates in the batch.
struct UpdateBatch {
    channel_id: ChannelId,
    /// The flush epoch assigned when this command batch was received.
    epoch: u64,
    monitor_name: LxMonitorName,
    /// The number of [`LxChannelMonitorUpdate`]s in this batch.
    num_updates: usize,
    update_ids: Vec<u64>,
    span: tracing::Span,
}

/// Tracks state to determine when to trigger the outstanding flush waiter, if
/// any.
struct FlushState {
    /// Epoch assigned to newly received update batches. When a flush command
    /// is received, this is incremented after enqueuing all updates in the
    /// recv_many batch.
    current_epoch: u64,
    /// The number of updates received but not yet persisted, across all
    /// epochs. Increased after receiving a command batch and decreased when a
    /// persist batch completes.
    num_pending_updates: usize,
    waiter: Option<FlushWaiter>,
}

/// An outstanding flush waiter, waiting for earlier updates to complete.
struct FlushWaiter {
    /// This flush is waiting for all updates <= this epoch to persist.
    epoch: u64,
    /// The number of updates in <= this epoch that have not yet completed.
    /// Increased in [`FlushState::num_pending_updates`] and decreased when a
    /// persist in <= this epoch completes.
    num_pending_updates: usize,
    tx: oneshot::Sender<()>,
}

/// A command for the [`ChannelMonitorPersister`] actor.
pub enum ChannelMonitorPersisterCommand {
    /// Persist a channel monitor update.
    Update(LxChannelMonitorUpdate),
    /// Get notified once every update received in this command batch or earlier
    /// is persisted. There may only be one outstanding flush command.
    Flush(oneshot::Sender<()>),
}

/// Represents a channel monitor update requested by the `LexePersister`.
pub struct LxChannelMonitorUpdate {
    #[allow(dead_code)] // Conceptually part of the update.
    kind: ChannelMonitorUpdateKind,
    channel_id: ChannelId,
    monitor_name: LxMonitorName,
    /// The update to acknowledge once persisted:
    /// [`ChannelMonitorUpdate::update_id`], or for a new monitor,
    /// [`ChannelMonitor::get_latest_update_id`]. `None` for a full write from
    /// chain sync, which LDK doesn't track; acknowledging one could complete
    /// an update of a monitor that has since taken this channel ID.
    ///
    /// [`ChannelMonitorUpdate::update_id`]: lightning::chain::channelmonitor::ChannelMonitorUpdate::update_id
    /// [`ChannelMonitor::get_latest_update_id`]: lightning::chain::channelmonitor::ChannelMonitor::get_latest_update_id
    update_id: Option<u64>,
    span: tracing::Span,
}

/// Whether the [`LxChannelMonitorUpdate`] represents a new or updated channel.
#[derive(Copy, Clone, Debug)]
pub enum ChannelMonitorUpdateKind {
    New,
    Updated,
}

/// A fatal error that occurs during channel monitor persistence.
struct FatalError;

// --- impl ChannelMonitorPersister --- //

impl<CM, PS> ChannelMonitorPersister<CM, PS>
where
    CM: LexeChannelManager<PS>,
    PS: LexePersister,
{
    pub fn new(
        persister: PS,
        channel_manager: CM,
        chain_monitor: Arc<LexeChainMonitorType<PS>>,
        channel_monitor_persister_rx: mpsc::Receiver<
            ChannelMonitorPersisterCommand,
        >,
        shutdown: NotifyOnce,
        monitor_persister_shutdown: NotifyOnce,
        backup_persister_shutdown: Option<NotifyOnce>,
        max_active_persists: u32,
    ) -> Self {
        assert!(max_active_persists > 0);

        Self {
            persister,
            channel_manager,
            chain_monitor,
            channel_monitor_persister_rx,
            rx_is_closed: false,
            shutdown,
            monitor_persister_shutdown,
            backup_persister_shutdown,
            commands_buf: Vec::with_capacity(max_active_persists as usize),
            updates_buf: Vec::with_capacity(max_active_persists as usize),
            flush_state: FlushState::new(),
            chanmon_persist_states: HashMap::new(),
            active_persists: FuturesUnordered::new(),
            num_active_persists: 0,
            max_active_persists,
        }
    }

    pub fn spawn(mut self) -> LxTask<()> {
        debug!("Starting channel monitor persister task");
        const SPAN_NAME: &str = "(chan-monitor-persister)";
        LxTask::spawn_with_span(SPAN_NAME, info_span!(SPAN_NAME), async move {
            self.run().await;
        })
    }

    async fn run(&mut self) {
        loop {
            let available_slots = self.available_slots();
            tokio::select! {
                num_commands = self.channel_monitor_persister_rx.recv_many(
                    &mut self.commands_buf,
                    available_slots,
                ), if self.rx_ready() => {
                    self.handle_commands(num_commands);
                }

                Some(res) = self.active_persists.next(),
                    if !self.active_persists.is_empty() =>
                {
                    let res = self.handle_persist_completion(res).await;
                    if let Err(FatalError) = res {
                        // Channel monitor persistence errors are fatal.
                        // Return immediately to prevent further monitor
                        // persists (which may skip the current monitor update
                        // if using incremental persist)
                        self.shutdown();
                        return;
                    }
                }

                () = self.monitor_persister_shutdown.recv() => {
                    debug!("channel monitor persister task shutting down");
                    break;
                }
            }
        }

        // Wait a short period for any outstanding channel monitor / channel
        // manager persists to finish up after `monitor_persister_shutdown`
        // triggers.
        self.shutdown_quiescence().await;
    }

    /// Returns the max number of commands we'll accept off
    /// `channel_monitor_persister_rx` in the next recv.
    #[inline]
    fn available_slots(&self) -> usize {
        (self.max_active_persists - self.num_active_persists) as usize
    }

    /// Returns `true` if we should poll `channel_monitor_persister_rx` for more
    /// commands.
    #[inline]
    fn rx_ready(&self) -> bool {
        !self.rx_is_closed && self.available_slots() > 0
    }

    /// Handle all channel monitor updates and flushes received on the channel.
    /// We batch and coalesce updates to the same `channel_id` so that we only
    /// persist the channel monitor once per `channel_id`, even if there are
    /// multiple updates for the same channel.
    fn handle_commands(&mut self, num_commands: usize) {
        // recv_many returns 0 if the channel is closed and there are no more
        // commands queued => stop polling it
        if num_commands == 0 {
            self.rx_is_closed = true;
            return;
        }

        let mut commands_buf = mem::take(&mut self.commands_buf);

        let mut updates_buf = mem::take(&mut self.updates_buf);
        // `updates_buf` should be empty anyway, but we'll clear it here to be
        // explicit.
        updates_buf.clear();

        let mut flush_tx = None;

        for command in commands_buf.drain(..) {
            match command {
                ChannelMonitorPersisterCommand::Update(update) => {
                    updates_buf.push(update);
                }
                ChannelMonitorPersisterCommand::Flush(tx) => {
                    debug_assert!(flush_tx.is_none(), "Only one flush waiter");
                    flush_tx = Some(tx);
                }
            }
        }
        let epoch = self.flush_state.push_updates(updates_buf.len());
        if let Some(tx) = flush_tx {
            self.flush_state.flush(tx);
        }

        let num_updates = updates_buf.len();
        let mut num_persists = 0;

        // Group and batch updates by `channel_id`.
        for batch in helpers::iter_update_batches(epoch, &mut updates_buf) {
            num_persists += 1;
            self.handle_update_batch(batch);
        }

        debug!(
            "spawned channel monitor persists: \
             {num_persists}/{num_updates} (persists/updates)"
        );

        // Clear and reuse the allocations.
        commands_buf.clear();
        updates_buf.clear();
        self.commands_buf = commands_buf;
        self.updates_buf = updates_buf;
    }

    /// Handle a single channel monitor update batch -> persist channel monitor
    /// request.
    fn handle_update_batch(&mut self, batch: UpdateBatch) {
        let state = self
            .chanmon_persist_states
            .entry(batch.channel_id)
            .or_insert_with(|| MonitorPersistState {
                is_persisting: false,
                queued_batches: VecDeque::new(),
            });

        if !state.is_persisting {
            // If there's no persist in-flight, start persisting immediately.
            state.is_persisting = true;
            self.spawn_persist(batch);
        } else {
            // Coalesce with queued updates from the same epoch, but don't
            // coalesce updates across a flush boundary.
            match state.queued_batches.back_mut() {
                Some(queued) if queued.epoch == batch.epoch => {
                    queued.monitor_name = batch.monitor_name;
                    queued.num_updates += batch.num_updates;
                    queued.update_ids.extend(batch.update_ids);
                    queued.span = batch.span;
                }
                _ => state.queued_batches.push_back(batch),
            }
        }
    }

    /// Spawn a task to persist a single channel monitor and notify the chain
    /// monitor.
    fn spawn_persist(&mut self, batch: UpdateBatch) {
        let task = LxTask::spawn_unlogged_with_span(
            "chanmon-persist",
            batch.span.clone(),
            Self::persist_monitor_batch(
                self.persister.clone(),
                self.chain_monitor.clone(),
                batch,
            ),
        );
        self.active_persists.push(task);
        self.num_active_persists += 1;
    }

    /// Handle the completion of a channel monitor persist task.
    async fn handle_persist_completion(
        &mut self,
        result: Result<Result<UpdateBatch, FatalError>, tokio::task::JoinError>,
    ) -> Result<(), FatalError> {
        self.num_active_persists -= 1;

        let batch = result.map_err(|_| FatalError).and_then(|r| r)?;
        let channel_id = batch.channel_id;
        self.flush_state
            .complete_updates(batch.epoch, batch.num_updates);

        // If there's another queued update for this channel, spawn another
        // persist task for it. Otherwise, reset `is_persisting` back to false.
        if let Some(state) = self.chanmon_persist_states.get_mut(&channel_id) {
            if let Some(batch) = state.queued_batches.pop_front() {
                // Keep is_persisting true since we're spawning another persist
                self.spawn_persist(batch);
            } else {
                state.is_persisting = false;
            }
        }
        Ok(())
    }

    /// After we've received a shutdown signal, ensure both the channel manager
    /// and channel monitors have reached a quiescent state. Wait for channel
    /// monitor updates or channel manager persists until neither do anything
    /// for a full 10ms. The 10ms delay allows other tasks which may trigger
    /// these persists to be scheduled.
    async fn shutdown_quiescence(&mut self) {
        const QUIESCENT_TIMEOUT: Duration = Duration::from_millis(10);

        let logger = LexeTracingLogger::new();
        loop {
            let available_slots = self.available_slots();
            tokio::select! {
                biased;

                () = self.channel_manager
                         .get_event_or_persistence_needed_future() =>
                {
                    if self.channel_manager.get_and_clear_needs_persistence() {
                        let try_persist = persist_manager_and_flush(
                            &self.channel_manager,
                            &self.chain_monitor,
                            &logger,
                            &self.persister,
                        )
                        .await;
                        if let Err(e) = try_persist {
                            error!("(Quiescence) manager persist error: {e:#}");
                            // Nothing to do if persist fails, so just shutdown.
                            break;
                        }
                    }
                }

                num_commands = self.channel_monitor_persister_rx.recv_many(
                    &mut self.commands_buf,
                    available_slots,
                ), if self.rx_ready() => {
                    self.handle_commands(num_commands);
                }

                Some(res) = self.active_persists.next(),
                    if !self.active_persists.is_empty() =>
                {
                    let res = self.handle_persist_completion(res).await;
                    if let Err(FatalError) = res {
                        // Fatal error during persist - exit immediately
                        break;
                    }
                }

                _ = tokio::time::sleep(QUIESCENT_TIMEOUT) => {
                    if self.active_persists.is_empty() {
                        info!("chanmgr and monitors quiescent; shutting down.");
                        break;
                    }
                }
            };
        }

        self.shutdown();
    }

    fn shutdown(&self) {
        self.shutdown.send();

        // For user nodes, trigger the backup persisters' shutdown now that the
        // monitor persister is completely done.
        // TODO(phlip9): OwnedLxTask.into_shutdown().await when that exists
        if let Some(shutdown) = &self.backup_persister_shutdown {
            shutdown.send();
        }
    }

    /// Persist a single channel monitor update batch and notify the chain
    /// monitor.
    async fn persist_monitor_batch(
        persister: PS,
        chain_monitor: Arc<LexeChainMonitorType<PS>>,
        batch: UpdateBatch,
    ) -> Result<UpdateBatch, FatalError> {
        debug!("Handling channel monitor update");

        let result = Self::persist_monitor_batch_inner(
            &persister,
            &chain_monitor,
            &batch,
        )
        .await;

        match result {
            Ok(()) => {
                info!("Success: persisted monitor");
                Ok(batch)
            }
            // LDK archived the monitor after this persist was queued, so
            // there's nothing left to persist.
            Err(e)
                if lock_monitor_to_persist(
                    &chain_monitor,
                    persister.archived_channel_alias_guard(),
                    &batch.monitor_name,
                )
                .is_err() =>
            {
                warn!("Monitor archived before persist completed: {e:#}");
                Ok(batch)
            }
            Err(e) => {
                error!("Fatal: Monitor persist error: {e:#}");
                Err(FatalError)
            }
        }
    }

    async fn persist_monitor_batch_inner(
        persister: &PS,
        chain_monitor: &LexeChainMonitorType<PS>,
        batch: &UpdateBatch,
    ) -> anyhow::Result<()> {
        // Persist the entire channel monitor.
        persister
            .persist_channel_monitor(chain_monitor, &batch.monitor_name)
            .await
            .context("persist_channel_monitor failed")?;

        // Notify the chain monitor for _each monitor update id separately_.
        // - This should trigger a log like "Completed off-chain monitor update"
        // - NOTE: After this update, there may still be more updates to
        //   persist. The LDK log message will say "all off-chain updates
        //   complete" or "still have pending off-chain updates" (common during
        //   payments)
        // - NOTE: Only after *all* channel monitor updates are handled will the
        //   channel be reenabled and the BGP woken to process events via the
        //   chain monitor future.
        for update_id in &batch.update_ids {
            chain_monitor
                .channel_monitor_updated(
                    lightning::ln::types::ChannelId::from(batch.channel_id),
                    *update_id,
                )
                .map_err(|e| {
                    anyhow!("channel_monitor_updated returned Err: {e:?}")
                })?;
        }

        Ok(())
    }
}

// --- impl FlushState --- //

impl FlushState {
    fn new() -> Self {
        Self {
            current_epoch: 0,
            num_pending_updates: 0,
            waiter: None,
        }
    }

    /// Record a newly received batch of updates and return its epoch.
    fn push_updates(&mut self, num_updates: usize) -> u64 {
        self.num_pending_updates += num_updates;
        self.current_epoch
    }

    /// Install a waiter for all updates in the current epoch and earlier, then
    /// advance the epoch for subsequently received updates.
    fn flush(&mut self, tx: oneshot::Sender<()>) {
        let epoch = self.current_epoch;
        self.current_epoch += 1;

        // Flush an empty queue, nothing to do.
        if self.num_pending_updates == 0 {
            let _ = tx.send(());
            return;
        }

        assert!(self.waiter.is_none(), "Only one flush waiter at a time");
        self.waiter = Some(FlushWaiter {
            epoch,
            num_pending_updates: self.num_pending_updates,
            tx,
        });
    }

    /// Record the completion of a persisted update batch.
    fn complete_updates(&mut self, epoch: u64, num_updates: usize) {
        self.num_pending_updates = self
            .num_pending_updates
            .checked_sub(num_updates)
            .expect("completed more channel monitor updates than pending");

        let Some(waiter) = &mut self.waiter else {
            return;
        };

        if epoch > waiter.epoch {
            return;
        }

        waiter.num_pending_updates = waiter
            .num_pending_updates
            .checked_sub(num_updates)
            .expect("completed more pre-flush updates than pending");
        if waiter.num_pending_updates == 0 {
            let waiter = self.waiter.take().expect("waiter is present");
            let _ = waiter.tx.send(());
        }
    }
}

// --- impl LxChannelMonitorUpdate --- //

impl LxChannelMonitorUpdate {
    pub fn new(
        kind: ChannelMonitorUpdateKind,
        channel_id: ChannelId,
        monitor_name: LxMonitorName,
        update_id: Option<u64>,
    ) -> Self {
        let span = info_span!(
            "(monitor-update)",
            %kind,
            %channel_id,
            update_id = tracing::field::Empty,
        );
        if let Some(update_id) = update_id {
            span.record("update_id", update_id);
        }

        Self {
            kind,
            channel_id,
            monitor_name,
            update_id,
            span,
        }
    }

    /// The span for this update which includes the full monitor update context.
    ///
    /// Logs related to this monitor update should be logged inside this span,
    /// to ensure the log information is associated with this update.
    pub fn span(&self) -> tracing::Span {
        self.span.clone()
    }
}

// --- impl ChannelMonitorUpdateKind --- //

impl fmt::Display for ChannelMonitorUpdateKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::New => write!(f, "new"),
            Self::Updated => write!(f, "updated"),
        }
    }
}

// --- helpers --- //

mod helpers {
    use super::*;

    /// Return an iterator over updates batched by channel id.
    pub(super) fn iter_update_batches(
        epoch: u64,
        updates: &mut [LxChannelMonitorUpdate],
    ) -> impl Iterator<Item = UpdateBatch> + '_ {
        // Technically we don't need to sort the update_ids, but it probably
        // helps keep us on the happy path.
        updates.sort_unstable_by_key(|u| (u.channel_id, u.update_id));
        updates.chunk_by(|a, b| a.channel_id == b.channel_id).map(
            move |chunk| {
                let last = chunk.last().expect("chunk is non-empty");
                let span = last.span();
                let update_ids = chunk
                    .iter()
                    .filter_map(|u| u.update_id)
                    .collect::<Vec<_>>();

                UpdateBatch {
                    channel_id: last.channel_id,
                    epoch,
                    monitor_name: last.monitor_name,
                    num_updates: chunk.len(),
                    update_ids,
                    span,
                }
            },
        )
    }
}

#[cfg(test)]
mod test {
    use bitcoin::{Txid, hashes::Hash};
    use lightning::chain::transaction::OutPoint;
    use tokio::sync::oneshot::error::TryRecvError;

    use super::*;

    #[tokio::test]
    async fn archived_channel_alias_guard_refuses_archived_channel_ids() {
        use ChannelMonitorUpdateKind::{New, Updated};

        // Flipping the same bit in the txid's last byte and in the output
        // index yields a distinct outpoint with the same v1 channel ID.
        let outpoint = OutPoint {
            txid: Txid::from_byte_array([7; 32]),
            index: 1,
        };
        let mut alias_txid = outpoint.txid.to_byte_array();
        alias_txid[31] ^= 1;
        let alias = OutPoint {
            txid: Txid::from_byte_array(alias_txid),
            index: outpoint.index ^ 1,
        };
        let archived = LxMonitorName::from(MonitorName::V1Channel(outpoint));
        let aliased = LxMonitorName::from(MonitorName::V1Channel(alias));
        assert_ne!(archived, aliased);
        let channel_id = aliased.channel_id();
        assert_eq!(archived.channel_id(), channel_id);
        let other_id = ChannelId([2; 32]);

        let guard = ArchivedChannelAliasGuard::new();
        let list = async { Ok(vec![archived.channel_id()]) };
        guard.load_archived(list).await.unwrap();
        assert!(!guard.is_refused(channel_id));
        assert!(guard.check(New, channel_id).is_err());
        assert!(guard.is_refused(channel_id));
        assert!(guard.check(Updated, channel_id).is_err());
        assert!(guard.check(New, other_id).is_ok());
        assert!(guard.check(Updated, other_id).is_ok());
        assert!(!guard.is_refused(other_id));

        // A monitor archived after startup is refused too.
        guard.insert_archived(other_id);
        assert!(guard.check(New, other_id).is_err());
    }

    #[tokio::test]
    async fn archived_channel_alias_guard_allows_updates_to_loaded_monitors() {
        use ChannelMonitorUpdateKind::Updated;

        // A monitor whose archive failed may be both archived and loaded at
        // startup without going through `New`.
        let channel_id = ChannelId([1; 32]);
        let guard = ArchivedChannelAliasGuard::new();
        guard
            .load_archived(async { Ok(vec![channel_id]) })
            .await
            .unwrap();
        assert!(guard.check(Updated, channel_id).is_ok());
    }

    #[tokio::test]
    async fn archived_channel_alias_guard_refuses_new_monitors_until_loaded() {
        use ChannelMonitorUpdateKind::{New, Updated};

        let early_id = ChannelId([1; 32]);
        let guard = ArchivedChannelAliasGuard::new();
        assert!(guard.check(New, early_id).is_err());

        // A failed listing leaves new monitors refused, and is retried.
        let failed = async { Err(anyhow!("backend down")) };
        assert!(guard.load_archived(failed).await.is_err());
        assert!(guard.check(New, ChannelId([2; 32])).is_err());

        guard.load_archived(async { Ok(vec![]) }).await.unwrap();
        assert!(guard.check(New, ChannelId([3; 32])).is_ok());
        assert!(guard.check(Updated, early_id).is_err());

        // Later calls don't list again.
        let relisted = async { panic!("listed archived monitors twice") };
        guard.load_archived(relisted).await.unwrap();
    }

    #[test]
    fn flush_ignores_updates_from_later_epochs() {
        let mut state = FlushState::new();
        let pre_flush_epoch = state.push_updates(2);

        let (tx, mut rx) = oneshot::channel();
        state.flush(tx);

        let post_flush_epoch = state.push_updates(1);
        assert!(post_flush_epoch > pre_flush_epoch);

        state.complete_updates(post_flush_epoch, 1);
        assert_eq!(rx.try_recv(), Err(TryRecvError::Empty));

        state.complete_updates(pre_flush_epoch, 1);
        assert_eq!(rx.try_recv(), Err(TryRecvError::Empty));

        state.complete_updates(pre_flush_epoch, 1);
        assert_eq!(rx.try_recv(), Ok(()));
    }

    #[test]
    fn flush_happens_after_all_updates_in_command_batch() {
        let mut state = FlushState::new();

        // These model updates ordered before and after the flush command.
        let epoch = state.push_updates(2);

        let (tx, mut rx) = oneshot::channel();
        state.flush(tx);

        state.complete_updates(epoch, 1);
        assert_eq!(rx.try_recv(), Err(TryRecvError::Empty));
        state.complete_updates(epoch, 1);
        assert_eq!(rx.try_recv(), Ok(()));
    }

    #[test]
    fn flush_without_pending_updates_responds_immediately() {
        let mut state = FlushState::new();
        let (tx, mut rx) = oneshot::channel();

        state.flush(tx);

        assert_eq!(rx.try_recv(), Ok(()));
        assert_eq!(state.push_updates(1), 1);
    }

    #[test]
    fn update_batches_group_by_channel() {
        fn update(
            channel: u8,
            update_id: Option<u64>,
        ) -> LxChannelMonitorUpdate {
            let channel_id = ChannelId([channel; 32]);
            LxChannelMonitorUpdate::new(
                ChannelMonitorUpdateKind::Updated,
                channel_id,
                LxMonitorName::V2Channel(channel_id),
                update_id,
            )
        }

        // Full writes from chain sync (`None`) count toward the flush but
        // aren't acknowledged.
        let mut updates = [
            update(1, Some(3)),
            update(1, Some(2)),
            update(2, Some(4)),
            update(1, None),
            update(1, Some(1)),
            update(3, None),
        ];

        let batches =
            helpers::iter_update_batches(7, &mut updates).collect::<Vec<_>>();

        assert_eq!(batches.len(), 3);
        assert_eq!(batches[0].epoch, 7);
        assert_eq!(batches[0].channel_id, ChannelId([1; 32]));
        assert_eq!(batches[0].num_updates, 4);
        assert_eq!(batches[0].update_ids, [1, 2, 3]);
        assert_eq!(batches[1].epoch, 7);
        assert_eq!(batches[1].channel_id, ChannelId([2; 32]));
        assert_eq!(batches[1].num_updates, 1);
        assert_eq!(batches[1].update_ids, [4]);
        assert_eq!(batches[2].channel_id, ChannelId([3; 32]));
        assert_eq!(batches[2].num_updates, 1);
        assert!(batches[2].update_ids.is_empty());
    }
}
