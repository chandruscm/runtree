use nix::fcntl::{Flock, FlockArg};
use runtree_core::timestamp::{now_utc_ms, now_utc_rfc3339, parse_rfc3339_ms};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{Notify, broadcast, watch};

const DEFAULT_IDLE_TIMEOUT_SECS: u64 = 300;
const DEFAULT_RECONCILE_INTERVAL_SECS: u64 = 30;
const SUBSCRIBER_WRITE_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_RPC_LINE_BYTES: usize = 16 * 1024 * 1024;
const MAX_ALLOCATE_PORTS_COUNT: usize = 128;

use runtree_core::config::load_config;
use runtree_core::paths::{
    daemon_lock_path, daemon_meta_path, daemon_socket_path_info, ensure_secure_dir,
    remove_scratch_dir_if_exists, runs_scratch_root, runtree_home_dir,
};
use runtree_core::state::{
    load_shared_state, release_all_shared_owners_for_worktree, release_shared_owner,
    release_worktree_slot, shared_service_key,
};
use runtree_core::worktree_state::{load_worktree_state, remove_worktree_state};
use runtree_protocol::{
    DaemonInfo, ExitCode, RpcMethod, RpcPushEvent, RpcRequest, RpcResponse, RpcResultData,
    RuntreeError, RuntreeResult, ServerFrame, ServiceOrigin, ServiceScope, StopServiceRequest,
};

use crate::observation::{
    LiveEvent, ObservationStore, StoredEvent, compile_regexes, event_searchable_text,
    wait_for_observation_with_rescan,
};
use crate::proxy::{ProxyManager, TrafficRunScope, matches_traffic_filter, validate_status_spec};
use crate::pty_manager::{LogStream, PtyManager};

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DaemonMetaFile {
    pub pid: u32,
    pub version: String,
    pub socket_path: String,
    pub started_at: String,
}

#[derive(Debug, Clone)]
struct LockEntry {
    conn_id: u64,
    op: String,
    acquired_at: Instant,
}

/// Connection-scoped per-deployment operation lock manager inside `runtree-daemon`.
/// Locks are automatically released when the holding client disconnects (EOF/crash),
/// preventing stale lockfiles while eliminating `stop`/`start` race conditions.
#[derive(Default)]
pub struct OpLockManager {
    locks: Mutex<HashMap<String, LockEntry>>,
    notify: Notify,
}

impl OpLockManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn acquire(
        &self,
        conn_id: u64,
        key: &str,
        op: &str,
        wait_ms: u64,
    ) -> RuntreeResult<()> {
        const MAX_LOCK_WAIT_MS: u64 = 365 * 24 * 60 * 60 * 1_000;
        let deadline = tokio::time::Instant::now()
            .checked_add(Duration::from_millis(wait_ms.min(MAX_LOCK_WAIT_MS)))
            .unwrap_or_else(tokio::time::Instant::now);
        loop {
            let notified = self.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            let blocker = {
                let mut guard = self.locks.lock().unwrap_or_else(|e| e.into_inner());
                match guard.get(key) {
                    None => {
                        guard.insert(
                            key.to_string(),
                            LockEntry {
                                conn_id,
                                op: op.to_string(),
                                acquired_at: Instant::now(),
                            },
                        );
                        return Ok(());
                    }
                    Some(existing) if existing.conn_id == conn_id => {
                        // Reentrant on the same connection
                        return Ok(());
                    }
                    Some(existing) => (
                        existing.op.clone(),
                        existing.acquired_at.elapsed().as_millis() as u64,
                    ),
                }
            };

            let (holding_op, elapsed_ms) = blocker;
            let now = tokio::time::Instant::now();
            if wait_ms == 0 || now >= deadline {
                return Err(RuntreeError::new(
                    "DEPLOYMENT_BUSY",
                    format!(
                        "Another `{holding_op}` operation is already in progress for \"{key}\" ({elapsed_ms}ms elapsed)"
                    ),
                    ExitCode::Conflict,
                )
                .with_detail("key", serde_json::json!(key))
                .with_detail("holdingOp", serde_json::json!(holding_op))
                .with_detail("elapsedMs", serde_json::json!(elapsed_ms))
                .with_hint("Wait for the in-flight operation to finish and re-run."));
            }

            let remaining = deadline.saturating_duration_since(now);
            let _ = tokio::time::timeout(remaining, notified).await;
        }
    }

    pub fn release(&self, conn_id: u64, key: &str) {
        let mut removed = false;
        {
            let mut guard = self.locks.lock().unwrap_or_else(|e| e.into_inner());
            if guard
                .get(key)
                .map(|e| e.conn_id == conn_id)
                .unwrap_or(false)
            {
                guard.remove(key);
                removed = true;
            }
        }
        if removed {
            self.notify.notify_waiters();
        }
    }

    pub fn release_all_for_conn(&self, conn_id: u64) {
        let removed = {
            let mut guard = self.locks.lock().unwrap_or_else(|e| e.into_inner());
            let before = guard.len();
            guard.retain(|_, v| v.conn_id != conn_id);
            guard.len() != before
        };
        if removed {
            self.notify.notify_waiters();
        }
    }

    pub fn is_empty(&self) -> bool {
        self.locks
            .lock()
            .map(|guard| guard.is_empty())
            .unwrap_or(true)
    }
}

const MAX_ENV_COMMAND_CACHE_ENTRIES: usize = 64;

struct CachedEnvEntry {
    vars: std::collections::BTreeMap<String, String>,
    fetched_at: String,
    expires_at: Instant,
    expires_at_wall: std::time::SystemTime,
    inserted_at: Instant,
}

/// Strictly RAM-only bounded cache for `envCommand:` outputs.
/// Never serialized to disk; automatically purged when the daemon shuts down.
/// Checks both monotonic and wall-clock expiry so tokens expire properly across VM suspend/resume.
pub(crate) struct EnvCommandCache {
    entries: Mutex<HashMap<String, CachedEnvEntry>>,
}

impl EnvCommandCache {
    pub(crate) fn new() -> Self {
        Self {
            entries: Mutex::new(HashMap::new()),
        }
    }

    pub(crate) fn get(
        &self,
        key: &str,
    ) -> Option<(std::collections::BTreeMap<String, String>, String)> {
        self.get_at(key, Instant::now(), std::time::SystemTime::now())
    }

    pub(crate) fn get_at(
        &self,
        key: &str,
        now: Instant,
        now_wall: std::time::SystemTime,
    ) -> Option<(std::collections::BTreeMap<String, String>, String)> {
        let mut guard = self.entries.lock().ok()?;
        if let Some(entry) = guard.get(key) {
            if now < entry.expires_at && now_wall < entry.expires_at_wall {
                return Some((entry.vars.clone(), entry.fetched_at.clone()));
            }
            guard.remove(key);
        }
        None
    }

    pub(crate) fn insert(
        &self,
        key: String,
        vars: std::collections::BTreeMap<String, String>,
        fetched_at: String,
        ttl_ms: u64,
    ) {
        self.insert_at(
            key,
            vars,
            fetched_at,
            ttl_ms,
            Instant::now(),
            std::time::SystemTime::now(),
        );
    }

    pub(crate) fn insert_at(
        &self,
        key: String,
        vars: std::collections::BTreeMap<String, String>,
        fetched_at: String,
        ttl_ms: u64,
        now: Instant,
        now_wall: std::time::SystemTime,
    ) {
        if ttl_ms == 0 {
            return;
        }
        const MAX_ENV_CACHE_TTL_MS: u64 = 30 * 86_400_000;
        let ttl = Duration::from_millis(ttl_ms.min(MAX_ENV_CACHE_TTL_MS));
        let (Some(expires_at), Some(expires_at_wall)) =
            (now.checked_add(ttl), now_wall.checked_add(ttl))
        else {
            return;
        };
        let Ok(mut guard) = self.entries.lock() else {
            return;
        };
        guard.retain(|_, v| now < v.expires_at && now_wall < v.expires_at_wall);
        if guard.len() >= MAX_ENV_COMMAND_CACHE_ENTRIES
            && !guard.contains_key(&key)
            && let Some(oldest_key) = guard
                .iter()
                .min_by_key(|(_, v)| v.inserted_at)
                .map(|(k, _)| k.clone())
        {
            guard.remove(&oldest_key);
        }
        guard.insert(
            key,
            CachedEnvEntry {
                vars,
                fetched_at,
                expires_at,
                expires_at_wall,
                inserted_at: now,
            },
        );
    }

    pub(crate) fn clear(&self) {
        if let Ok(mut guard) = self.entries.lock() {
            guard.clear();
        }
    }
}

struct PendingStartEntry {
    token: u64,
    conn_id: u64,
    run: runtree_protocol::RunRecord,
    cancelled: bool,
    acquired_shared: Vec<(runtree_protocol::DeploymentKey, String)>,
    launched_services: Vec<(runtree_protocol::DeploymentKey, String)>,
}

struct DaemonCtx {
    workers: Mutex<crate::triggers::Workers>,
    runs: Mutex<BTreeMap<runtree_protocol::DeploymentKey, runtree_protocol::RunRecord>>,
    pending_starts: Mutex<BTreeMap<runtree_protocol::DeploymentKey, PendingStartEntry>>,
    run_last_activity: Mutex<BTreeMap<runtree_protocol::DeploymentKey, Instant>>,
    idle_stopping_runs: Mutex<BTreeSet<runtree_protocol::DeploymentKey>>,
    next_conn_id: Arc<AtomicU64>,
    next_start_token: AtomicU64,
    version: String,
    socket_path: PathBuf,
    socket_fallback: bool,
    started_at: String,
    proxy: Arc<ProxyManager>,
    pty: Arc<PtyManager>,
    observation: Arc<ObservationStore>,
    locks: Arc<OpLockManager>,
    env_cache: Arc<EnvCommandCache>,
    events_tx: broadcast::Sender<RpcPushEvent>,
    /// Monotonic counter bumped on non-output run/pane lifecycle changes so `WaitSettled`
    /// never subscribes to `events_tx` (avoiding base64 broadcast overhead on idle PTY output).
    state_changed_tx: watch::Sender<u64>,
    shutdown_tx: watch::Sender<bool>,
    teardown_done_rx: watch::Receiver<bool>,
    active_connections: AtomicUsize,
    active_stream_watchers: AtomicUsize,
    last_activity: Mutex<Instant>,
}

impl DaemonCtx {
    fn notify_state_changed(&self) {
        let next = self.state_changed_tx.borrow().wrapping_add(1);
        let _ = self.state_changed_tx.send(next);
    }

    fn touch_activity(&self) {
        if let Ok(mut g) = self.last_activity.lock() {
            *g = Instant::now();
        }
    }

    fn touch_run_activity(&self, key: &runtree_protocol::DeploymentKey) {
        self.run_last_activity
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key.clone(), Instant::now());
    }

    fn touch_all_runs_activity(&self) {
        let keys: Vec<runtree_protocol::DeploymentKey> = self
            .runs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .keys()
            .cloned()
            .collect();
        if keys.is_empty() {
            return;
        }
        let now = Instant::now();
        let mut activity = self
            .run_last_activity
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        for key in keys {
            activity.insert(key, now);
        }
    }

    fn touch_run_by_pane_id(&self, pane_id: &str) {
        let Some(pane) = self
            .pty
            .list_panes()
            .into_iter()
            .find(|p| p.pane_id == pane_id)
        else {
            return;
        };
        let pane_key = pane.deployment_key();
        let matching_keys: Vec<runtree_protocol::DeploymentKey> = {
            let runs = self.runs.lock().unwrap_or_else(|e| e.into_inner());
            runs.values()
                .filter(|run| {
                    run.key == pane_key
                        || run
                            .try_service_key(&pane.service_id)
                            .is_some_and(|k| k == pane_key)
                })
                .map(|run| run.key.clone())
                .collect()
        };
        if !matching_keys.is_empty() {
            let now = Instant::now();
            let mut activity = self
                .run_last_activity
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            for key in matching_keys {
                activity.insert(key, now);
            }
        }
    }

    fn remove_run_activity(&self, key: &runtree_protocol::DeploymentKey) {
        self.run_last_activity
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(key);
    }

    fn prune_stale_run_activity(&self) {
        let runs = self.runs.lock().unwrap_or_else(|e| e.into_inner());
        let pending = self
            .pending_starts
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut activity = self
            .run_last_activity
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        activity.retain(|k, _| runs.contains_key(k) || pending.contains_key(k));
    }

    fn has_active_subscriber(&self) -> bool {
        self.events_tx.receiver_count() > 0
            || self.active_stream_watchers.load(Ordering::Relaxed) > 0
    }
}

struct StreamWatchGuard {
    ctx: Arc<DaemonCtx>,
}

impl StreamWatchGuard {
    fn new(ctx: &Arc<DaemonCtx>) -> Self {
        ctx.active_stream_watchers.fetch_add(1, Ordering::Relaxed);
        Self {
            ctx: Arc::clone(ctx),
        }
    }
}

impl Drop for StreamWatchGuard {
    fn drop(&mut self) {
        self.ctx
            .active_stream_watchers
            .fetch_sub(1, Ordering::Relaxed);
    }
}

struct ActiveConnGuard {
    ctx: Arc<DaemonCtx>,
    conn_id: u64,
}

impl Drop for ActiveConnGuard {
    fn drop(&mut self) {
        {
            let runs = self.ctx.runs.lock().unwrap_or_else(|e| e.into_inner());
            let mut pending = self
                .ctx
                .pending_starts
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let mut dropped_keys = Vec::new();
            pending.retain(|k, entry| {
                if entry.conn_id == self.conn_id {
                    dropped_keys.push(k.clone());
                    false
                } else {
                    true
                }
            });
            if !dropped_keys.is_empty() {
                let mut activity = self
                    .ctx
                    .run_last_activity
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                for key in dropped_keys {
                    if !runs.contains_key(&key) {
                        activity.remove(&key);
                    }
                }
            }
        }
        self.ctx.locks.release_all_for_conn(self.conn_id);
        self.ctx.active_connections.fetch_sub(1, Ordering::Relaxed);
        self.ctx.touch_activity();
    }
}

fn configured_idle_timeout() -> Duration {
    match std::env::var("RUNTREE_DAEMON_IDLE_TIMEOUT_SECS") {
        Ok(raw) => match raw.trim().parse::<u64>() {
            Ok(secs) => Duration::from_secs(secs),
            Err(_) => Duration::from_secs(DEFAULT_IDLE_TIMEOUT_SECS),
        },
        Err(_) => Duration::from_secs(DEFAULT_IDLE_TIMEOUT_SECS),
    }
}

fn configured_watchdog_interval(
    idle_timeout: Duration,
    machine_idle_timeout_secs: Option<u64>,
) -> Duration {
    if let Ok(raw) = std::env::var("RUNTREE_DAEMON_WATCHDOG_MS")
        && let Ok(ms) = raw.trim().parse::<u64>()
    {
        return Duration::from_millis(ms.clamp(100, 30_000));
    }
    if !idle_timeout.is_zero() && idle_timeout <= Duration::from_secs(5) {
        return Duration::from_millis(500);
    }
    if machine_idle_timeout_secs.is_some_and(|secs| (1..=10).contains(&secs)) {
        Duration::from_millis(500)
    } else {
        Duration::from_secs(5)
    }
}

fn configured_reconcile_interval() -> Duration {
    if let Ok(raw) = std::env::var("RUNTREE_DAEMON_RECONCILE_MS")
        && let Ok(ms) = raw.trim().parse::<u64>()
    {
        return Duration::from_millis(ms.clamp(100, 600_000));
    }
    Duration::from_secs(DEFAULT_RECONCILE_INTERVAL_SECS)
}

/// Scans active managed panes and cleans up any worktree whose directory no longer exists on disk
/// (e.g. deleted externally by a coding agent UI or `rm -rf`).
///
/// Stops orphaned panes & proxy routes, releases shared-service ref-counts (stopping `runtree`-owned
/// shared services when their ref-count reaches `0`), and releases worktree slots & stamps unless
/// `worktree.postRemove` hooks are configured (in which case the stamp is preserved for `runtree wt gc`).
pub async fn reconcile_deleted_worktrees(pty: &PtyManager, locks: &OpLockManager) -> usize {
    let panes = pty.list_panes();
    if panes.is_empty() {
        return 0;
    }

    let mut vanished: BTreeMap<(String, String, String), Vec<String>> = BTreeMap::new();
    let state = load_shared_state().ok();
    let missing =
        |path: &str| !path.is_empty() && matches!(Path::new(path).try_exists(), Ok(false));
    for p in &panes {
        if p.scope == ServiceScope::Repository {
            let key = shared_service_key(&p.repo_root, &p.env_name, &p.service_id);
            if let Some(owners) = state.as_ref().and_then(|s| s.shared_owner_paths.get(&key)) {
                for path in owners.values().filter(|path| missing(path)) {
                    let slug = load_worktree_state(path)
                        .map(|state| state.worktree_slug)
                        .unwrap_or_default();
                    vanished
                        .entry((p.repo_root.clone(), slug, path.clone()))
                        .or_default();
                }
            }
            continue;
        }
        if missing(&p.worktree_path) {
            vanished
                .entry((
                    p.repo_root.clone(),
                    p.worktree_slug.clone(),
                    p.worktree_path.clone(),
                ))
                .or_default()
                .push(p.pane_id.clone());
        }
    }

    if vanished.is_empty() {
        return 0;
    }

    let mut stopped_total = 0usize;
    for ((repo_root, wt_slug, wt_path), pane_ids) in vanished {
        // Client connection IDs start at 1. The single-flight reconciler uses
        // zero and retries on its next tick rather than waiting on a startup.
        struct ReconcileGuard<'a>(&'a OpLockManager);
        impl Drop for ReconcileGuard<'_> {
            fn drop(&mut self) {
                self.0.release_all_for_conn(0);
            }
        }
        let _guard = ReconcileGuard(locks);
        let mut busy = false;
        for pane in panes.iter().filter(|p| {
            p.repo_root == repo_root
                && (p.scope == ServiceScope::Repository || p.worktree_path == wt_path)
        }) {
            let lock = if pane.scope == ServiceScope::Run {
                pane.deployment_key().lock_key()
            } else {
                runtree_protocol::DeploymentKey::shared_operation_lock(&repo_root)
            };
            if locks.acquire(0, &lock, "reconcile", 0).await.is_err() {
                busy = true;
                break;
            }
        }
        if busy || !missing(&wt_path) {
            continue;
        }
        for pid in pane_ids {
            if pty.stop_and_remove_pane(&pid, false).await.is_ok() {
                stopped_total += 1;
            }
        }

        if let Ok(affected) = release_all_shared_owners_for_worktree(&repo_root, &wt_path) {
            for (env_name, service_id, remaining) in affected {
                if remaining.is_empty() {
                    let shared_panes: Vec<String> = pty
                        .list_panes()
                        .into_iter()
                        .filter(|p| {
                            p.repo_root == repo_root
                                && p.scope == ServiceScope::Repository
                                && p.env_name == env_name
                                && p.service_id == service_id
                        })
                        .map(|p| p.pane_id)
                        .collect();
                    if !shared_panes.is_empty() {
                        if Path::new(&repo_root).is_dir() {
                            let stop_req = runtree_protocol::StopServiceRequest {
                                deployment: runtree_protocol::DeploymentKey::new(
                                    &repo_root,
                                    &env_name,
                                    "",
                                    ServiceScope::Repository,
                                ),
                                service_id: service_id.clone(),
                                force: false,
                                skip_hooks: false,
                                timeout_override_ms: None,
                            };
                            if pty.stop_service(&stop_req).await.is_ok() {
                                stopped_total += shared_panes.len();
                            }
                        } else {
                            for spid in shared_panes {
                                if pty.stop_and_remove_pane(&spid, false).await.is_ok() {
                                    stopped_total += 1;
                                }
                            }
                        }
                    }
                }
            }
        }

        let has_post_remove = load_config(Path::new(&repo_root), Path::new(&repo_root), None)
            .map(|l| !l.config.worktree.post_remove.is_empty())
            .unwrap_or(false);
        if !has_post_remove {
            if !wt_slug.is_empty() {
                release_worktree_slot(&repo_root, &wt_slug);
            }
            remove_worktree_state(&wt_path);
            let wt_for_prune = wt_path.clone();
            let _ = tokio::task::spawn_blocking(move || {
                if let Ok(data_dir) = runtree_core::paths::worktree_data_dir(&wt_for_prune) {
                    runtree_core::paths::remove_scratch_dir_if_exists(&data_dir);
                }
            })
            .await;
        }
    }

    stopped_total
}

/// Runs the persistent `runtree` background PTY & reverse-proxy daemon on `~/.runtree/daemon.sock`.
pub async fn run_daemon_server(version: String) -> RuntreeResult<()> {
    crate::subreaper::enable_if_requested();
    let home = runtree_home_dir()?;
    ensure_secure_dir(&home)?;

    let (sock_path, socket_fallback) = daemon_socket_path_info()?;
    if let Some(parent) = sock_path.parent() {
        ensure_secure_dir(parent)?;
    }

    // Acquire a non-blocking exclusive flock before touching `daemon.sock` so concurrent
    // `connect_or_spawn()` races never unlink a live daemon's socket and orphan it.
    // Retry briefly on EWOULDBLOCK so a polling client's transient `probe_lock_liveness`
    // cannot cause a freshly spawned daemon to exit prematurely.
    let lock_path = daemon_lock_path()?;
    if let Some(lock_parent) = lock_path.parent() {
        ensure_secure_dir(lock_parent)?;
    }
    let mut lock_file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .mode(0o600)
        .open(&lock_path)
        .map_err(|e| {
            RuntreeError::new(
                "DAEMON_LOCK_FAILED",
                format!(
                    "Failed opening daemon lockfile {}: {e}",
                    lock_path.display()
                ),
                ExitCode::GeneralError,
            )
        })?;
    fs::set_permissions(&lock_path, fs::Permissions::from_mode(0o600)).map_err(|e| {
        RuntreeError::new(
            "DAEMON_LOCK_FAILED",
            format!(
                "Failed setting permissions on daemon lockfile {}: {e}",
                lock_path.display()
            ),
            ExitCode::GeneralError,
        )
    })?;
    let mut flock_guard = None;
    for attempt in 0..10 {
        match Flock::lock(lock_file, FlockArg::LockExclusiveNonblock) {
            Ok(guard) => {
                flock_guard = Some(guard);
                break;
            }
            Err((f, nix::errno::Errno::EWOULDBLOCK)) => {
                if attempt == 9 {
                    // Another live daemon holds this state directory; exit cleanly without disrupting it.
                    return Ok(());
                }
                lock_file = f;
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            Err((_, e)) => {
                return Err(RuntreeError::new(
                    "DAEMON_LOCK_FAILED",
                    format!(
                        "Failed acquiring daemon lockfile {}: {e}",
                        lock_path.display()
                    ),
                    ExitCode::GeneralError,
                ));
            }
        }
    }
    let _daemon_flock = flock_guard.expect("loop exits with guard or returns");

    // Unlink any stale socket immediately after acquiring `daemon.lock` so polling clients
    // see `NotRunning` rather than `ConnectionRefused` while startup housekeeping runs.
    if sock_path.exists() {
        let _ = fs::remove_file(&sock_path);
    }

    runtree_core::state::reset_daemon_owners()?;
    // Prune any orphaned per-run scratch directories left behind after a crash or VM snapshot restore,
    // verifying both `<state-dir>` and `<state-dir>/runs` are non-symlink owned directories first.
    if let Ok(runs_root) = runs_scratch_root() {
        let home_for_prune = home.clone();
        let _ = tokio::task::spawn_blocking(move || {
            if runtree_core::paths::is_owned_non_symlink_dir(&home_for_prune)
                && runtree_core::paths::is_owned_non_symlink_dir(&runs_root)
                && let Ok(entries) = fs::read_dir(&runs_root)
            {
                for entry in entries.flatten() {
                    remove_scratch_dir_if_exists(&entry.path());
                }
            }
        })
        .await;
    }

    let listener = UnixListener::bind(&sock_path).map_err(|e| {
        RuntreeError::new(
            "DAEMON_BIND_FAILED",
            format!("Failed to bind daemon socket {}: {e}", sock_path.display()),
            ExitCode::GeneralError,
        )
    })?;
    fs::set_permissions(&sock_path, fs::Permissions::from_mode(0o600)).map_err(|e| {
        let _ = fs::remove_file(&sock_path);
        RuntreeError::new(
            "DAEMON_BIND_FAILED",
            format!(
                "Failed setting permissions on daemon socket {}: {e}",
                sock_path.display()
            ),
            ExitCode::GeneralError,
        )
    })?;
    let bound_sock_id: Option<(u64, u64)> =
        fs::metadata(&sock_path).ok().map(|m| (m.dev(), m.ino()));

    let started_at = now_utc_rfc3339();
    let meta = DaemonMetaFile {
        pid: std::process::id(),
        version: version.clone(),
        socket_path: sock_path.to_string_lossy().to_string(),
        started_at: started_at.clone(),
    };
    let meta_path = daemon_meta_path()?;
    if let Ok(json) = serde_json::to_string_pretty(&meta) {
        let meta_tmp = meta_path.with_extension(format!("json.tmp.{}", std::process::id()));
        let _ = fs::remove_file(&meta_tmp);
        if let Ok(mut tmp_file) = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&meta_tmp)
        {
            if tmp_file.write_all(json.as_bytes()).is_ok()
                && tmp_file
                    .set_permissions(fs::Permissions::from_mode(0o600))
                    .is_ok()
            {
                drop(tmp_file);
                if fs::rename(&meta_tmp, &meta_path).is_err() {
                    let _ = fs::remove_file(&meta_tmp);
                }
            } else {
                drop(tmp_file);
                let _ = fs::remove_file(&meta_tmp);
            }
        }
    }

    let (events_tx, _) = broadcast::channel::<RpcPushEvent>(2048);
    let (state_changed_tx, _) = watch::channel(0u64);
    let observation = Arc::new(ObservationStore::new());
    let proxy = Arc::new(ProxyManager::new().with_observation(Arc::clone(&observation)));
    let (lifecycle_tx, mut lifecycle_rx) = tokio::sync::mpsc::channel(1024);
    let pty = Arc::new(
        PtyManager::new(Arc::clone(&proxy), events_tx.clone())
            .with_observation(Arc::clone(&observation))
            .with_lifecycle_tx(lifecycle_tx),
    );
    let locks = Arc::new(OpLockManager::new());
    let env_cache = Arc::new(EnvCommandCache::new());
    let (shutdown_tx, mut shutdown_rx) = watch::channel(false);
    let (teardown_done_tx, teardown_done_rx) = watch::channel(false);
    let next_conn_id = Arc::new(AtomicU64::new(1));

    let ctx = Arc::new(DaemonCtx {
        version,
        socket_path: sock_path.clone(),
        socket_fallback,
        started_at,
        proxy,
        pty,
        observation,
        locks,
        env_cache,
        runs: Mutex::default(),
        pending_starts: Mutex::default(),
        run_last_activity: Mutex::default(),
        idle_stopping_runs: Mutex::default(),
        next_conn_id: Arc::clone(&next_conn_id),
        next_start_token: AtomicU64::new(1),
        workers: Mutex::default(),
        events_tx,
        state_changed_tx,
        shutdown_tx: shutdown_tx.clone(),
        teardown_done_rx,
        active_connections: AtomicUsize::new(0),
        active_stream_watchers: AtomicUsize::new(0),
        last_activity: Mutex::new(Instant::now()),
    });

    // Mark active runs' lastVerify stale via a dedicated lifecycle channel (never subscribing
    // to `events_tx`, so idle PTY output keeps `receiver_count() == 0` with zero broadcast overhead,
    // no `Lagged` loss, no `Arc<DaemonCtx>` leak, and no pane-removal race).
    {
        let weak_ctx = Arc::downgrade(&ctx);
        let mut watch_shutdown = shutdown_tx.subscribe();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = watch_shutdown.changed() => {
                        if *watch_shutdown.borrow() {
                            break;
                        }
                    }
                    ev = lifecycle_rx.recv() => {
                        let Some(ev) = ev else {
                            break;
                        };
                        let Some(ctx) = weak_ctx.upgrade() else {
                            break;
                        };
                        let runs_snapshot: Vec<runtree_protocol::RunRecord> = {
                            let mut runs = ctx.runs.lock().unwrap_or_else(|e| e.into_inner());
                            for run in runs.values_mut() {
                                if run.verify_observed_at.is_some()
                                    && !run.verify_observations.is_empty()
                                    && run.origins.get(&ev.service_id)
                                        == Some(&runtree_protocol::ServiceOrigin::Runtree)
                                    && run.try_service_key(&ev.service_id).as_ref()
                                        == Some(&ev.deployment)
                                {
                                    run.verify_stale_reason = Some(ev.reason.into());
                                }
                            }
                            if ev.reason == "service-restarted" {
                                runs.values().cloned().collect()
                            } else {
                                Vec::new()
                            }
                        };
                        if !runs_snapshot.is_empty() {
                            ctx.workers
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .clear_stale_for_matching_runs(
                                    &runs_snapshot,
                                    &ev.service_id,
                                    &ev.deployment,
                                );
                        }
                        ctx.notify_state_changed();
                    }
                }
            }
        });
    }

    // Background process-tree telemetry sampler & per-service memory watchdog.
    let _telemetry_handle =
        crate::telemetry::spawn_telemetry_loop(Arc::clone(&ctx.pty), shutdown_tx.subscribe());

    // Listen for SIGINT / SIGTERM to shut down cleanly
    let sig_tx = shutdown_tx.clone();
    tokio::spawn(async move {
        let mut sigterm =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).ok();
        let ctrl_c = tokio::signal::ctrl_c();
        tokio::select! {
            _ = ctrl_c => {}
            _ = async {
                if let Some(ref mut s) = sigterm {
                    s.recv().await;
                } else {
                    std::future::pending::<()>().await;
                }
            } => {}
        }
        let _ = sig_tx.send(true);
    });

    let idle_timeout = configured_idle_timeout();
    let initial_machine_idle =
        tokio::task::spawn_blocking(runtree_core::config::load_machine_config)
            .await
            .ok()
            .and_then(|res| res.ok())
            .and_then(|m| m.idle_timeout_secs);
    let observed_machine_idle_secs = Arc::new(AtomicU64::new(initial_machine_idle.unwrap_or(0)));
    let mut current_watchdog_period =
        configured_watchdog_interval(idle_timeout, initial_machine_idle);
    let reconcile_period = configured_reconcile_interval();
    let mut last_reconcile = Instant::now();
    let reconcile_running = Arc::new(AtomicBool::new(false));
    let idle_watchdog_running = Arc::new(AtomicBool::new(false));
    let mut watchdog_tick = tokio::time::interval(current_watchdog_period);
    watchdog_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    // Consume the immediate initial tick
    watchdog_tick.tick().await;

    const MAX_CONCURRENT_IPC_CONNS: usize = 256;
    let ipc_conn_limit = Arc::new(tokio::sync::Semaphore::new(MAX_CONCURRENT_IPC_CONNS));
    let expected_uid = nix::unistd::geteuid().as_raw();

    loop {
        tokio::select! {
            biased;
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    break;
                }
            }
            _ = watchdog_tick.tick() => {
                // Dynamically adapt watchdog cadence if machine `limits.idleTimeout` changed.
                let latest_machine_idle = match observed_machine_idle_secs.load(Ordering::Relaxed) {
                    0 => None,
                    secs => Some(secs),
                };
                let desired_period =
                    configured_watchdog_interval(idle_timeout, latest_machine_idle);
                if desired_period != current_watchdog_period {
                    current_watchdog_period = desired_period;
                    watchdog_tick = tokio::time::interval(current_watchdog_period);
                    watchdog_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                    watchdog_tick.tick().await;
                }

                // Release abandoned pre-launch leases even if no more clients allocate ports.
                ctx.proxy.reconcile_port_leases();
                // Prune any orphaned `run_last_activity` entries absent from both `runs` and `pending_starts`.
                ctx.prune_stale_run_activity();

                // 1. Socket-inode liveness watchdog: if our socket file was unlinked or replaced
                // (e.g. TempDir removed or state dir wiped), exit immediately instead of running forever.
                if let Some(expected_id) = bound_sock_id {
                    let sock_for_stat = sock_path.clone();
                    let still_ours = tokio::task::spawn_blocking(move || {
                        fs::metadata(&sock_for_stat)
                            .ok()
                            .map(|m| (m.dev(), m.ino()) == expected_id)
                            .unwrap_or(false)
                    })
                    .await
                    .unwrap_or(true);
                    if !still_ours {
                        break;
                    }
                }

                // 2. Deleted-worktree reconciler (single-flight, non-blocking):
                // automatically stops orphaned panes & routes when a harness deletes a worktree externally.
                if (ctx.pty.pane_count() > 0
                    || !ctx.runs.lock().unwrap_or_else(|e| e.into_inner()).is_empty())
                    && last_reconcile.elapsed() >= reconcile_period
                    && !reconcile_running.swap(true, Ordering::SeqCst)
                {
                    last_reconcile = Instant::now();
                    let rec_ctx = Arc::clone(&ctx);
                    let rec_flag = Arc::clone(&reconcile_running);
                    tokio::spawn(async move {
                        let cleaned = reconcile_deleted_worktrees(&rec_ctx.pty, &rec_ctx.locks).await;
                        let candidates: Vec<(runtree_protocol::DeploymentKey, String)> = {
                            let runs = rec_ctx.runs.lock().unwrap_or_else(|e| e.into_inner());
                            runs.keys()
                                .filter_map(|key| {
                                    key.worktree_path
                                        .as_ref()
                                        .map(|p| (key.clone(), p.clone()))
                                })
                                .collect()
                        };
                        let missing_keys: std::collections::BTreeSet<runtree_protocol::DeploymentKey> =
                            tokio::task::spawn_blocking(move || {
                                candidates
                                    .into_iter()
                                    .filter(|(_, p)| matches!(Path::new(p).try_exists(), Ok(false)))
                                    .map(|(key, _)| key)
                                    .collect()
                            })
                            .await
                            .unwrap_or_default();
                        if !missing_keys.is_empty() {
                            let mut removed_run_ids = Vec::new();
                            rec_ctx
                                .runs
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .retain(|key, run| {
                                    let missing = missing_keys.contains(key);
                                    if missing {
                                        rec_ctx
                                            .workers
                                            .lock()
                                            .unwrap_or_else(|e| e.into_inner())
                                            .forget(&run.id);
                                        rec_ctx.remove_run_activity(key);
                                        rec_ctx.observation.forget_timeline(key);
                                        removed_run_ids.push(run.id.clone());
                                    }
                                    !missing
                                });
                            if !removed_run_ids.is_empty() {
                                let mut cleared_default = false;
                                for rid in &removed_run_ids {
                                    if rec_ctx.proxy.clear_default_route_if_run(rid) {
                                        cleared_default = true;
                                    }
                                }
                                if cleared_default {
                                    let _ = rec_ctx.events_tx.send(RpcPushEvent::RoutesChanged);
                                }
                                rec_ctx.notify_state_changed();
                                let _ = tokio::task::spawn_blocking(move || {
                                    for rid in removed_run_ids {
                                        if let Ok(dir) = runtree_core::paths::run_scratch_dir(&rid)
                                        {
                                            runtree_core::paths::remove_scratch_dir_if_exists(&dir);
                                        }
                                    }
                                })
                                .await;
                            }
                        }
                        if cleaned > 0 {
                            rec_ctx.touch_activity();
                        }
                        rec_flag.store(false, Ordering::SeqCst);
                    });
                }

                // 2.5. Machine `limits.idleTimeout` watchdog (single-flight, non-blocking):
                // stop inactive runs when no interactive subscriber is attached and neither RPCs
                // nor monotonic proxy traffic kept them active.
                if ctx.has_active_subscriber() {
                    ctx.touch_all_runs_activity();
                } else if !idle_watchdog_running.swap(true, Ordering::SeqCst) {
                    let wd_ctx = Arc::clone(&ctx);
                    let wd_flag = Arc::clone(&idle_watchdog_running);
                    let wd_idle_secs = Arc::clone(&observed_machine_idle_secs);
                    tokio::spawn(async move {
                        struct ResetFlag(Arc<AtomicBool>);
                        impl Drop for ResetFlag {
                            fn drop(&mut self) {
                                self.0.store(false, Ordering::SeqCst);
                            }
                        }
                        let _reset = ResetFlag(wd_flag);
                        run_idle_timeout_check(&wd_ctx, &wd_idle_secs).await;
                    });
                }

                // 3. Idle auto-shutdown: exit cleanly when completely idle for `idle_timeout`.
                if !idle_timeout.is_zero()
                    && ctx.pty.pane_count() == 0
                    && ctx.runs.lock().unwrap_or_else(|e| e.into_inner()).is_empty()
                    && ctx
                        .pending_starts
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .is_empty()
                    && ctx.proxy.list_routes().is_empty()
                    && ctx.active_connections.load(Ordering::Relaxed) == 0
                    && ctx.locks.is_empty()
                {
                    let idle_for = ctx
                        .last_activity
                        .lock()
                        .map(|t| t.elapsed())
                        .unwrap_or_default();
                    if idle_for >= idle_timeout {
                        break;
                    }
                }
            }
            accepted = listener.accept() => {
                match accepted {
                    Ok((stream, _)) => {
                        let uid_ok = stream
                            .peer_cred()
                            .is_ok_and(|cred| cred.uid() == expected_uid);
                        if !uid_ok {
                            drop(stream);
                            continue;
                        }
                        let Ok(ipc_permit) = Arc::clone(&ipc_conn_limit).try_acquire_owned() else {
                            drop(stream);
                            continue;
                        };
                        let conn_ctx = Arc::clone(&ctx);
                        let conn_id = next_conn_id.fetch_add(1, Ordering::Relaxed);
                        conn_ctx.active_connections.fetch_add(1, Ordering::Relaxed);
                        conn_ctx.touch_activity();
                        tokio::spawn(async move {
                            let _ipc_permit = ipc_permit;
                            handle_connection(stream, conn_ctx, conn_id).await;
                        });
                    }
                    Err(_) => {
                        // Back off on transient accept errors (e.g. EMFILE) to prevent 100% CPU spin
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                }
            }
        }
    }

    // Graceful teardown: stop all child PTYs, clear ephemeral state, close reverse proxy, remove socket + meta
    drop(listener);
    ctx.pty.stop_all_panes().await;
    crate::subreaper::reap_orphaned_children();
    *ctx.workers.lock().unwrap_or_else(|e| e.into_inner()) = Default::default();
    ctx.runs.lock().unwrap_or_else(|e| e.into_inner()).clear();
    ctx.run_last_activity
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
    ctx.idle_stopping_runs
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
    ctx.observation.clear_all();
    ctx.proxy.clear_traffic();
    ctx.env_cache.clear();
    ctx.proxy.shutdown().await;
    let sock_still_ours = bound_sock_id
        .map(|expected_id| {
            fs::metadata(&sock_path)
                .ok()
                .map(|m| (m.dev(), m.ino()) == expected_id)
                .unwrap_or(false)
        })
        .unwrap_or(true);
    if sock_still_ours {
        let _ = fs::remove_file(&sock_path);
        let _ = fs::remove_file(&meta_path);
    }
    let _ = teardown_done_tx.send(true);

    Ok(())
}

async fn read_bounded_line<R: tokio::io::AsyncBufRead + Unpin>(
    reader: &mut R,
    line_buf: &mut Vec<u8>,
    max_bytes: usize,
) -> std::io::Result<Option<String>> {
    loop {
        let available = reader.fill_buf().await?;
        if available.is_empty() {
            if line_buf.is_empty() {
                return Ok(None);
            }
            let raw = std::mem::take(line_buf);
            return String::from_utf8(raw)
                .map(Some)
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e));
        }
        if let Some(pos) = available.iter().position(|&b| b == b'\n') {
            if line_buf.len() + pos > max_bytes {
                line_buf.clear();
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "RPC frame exceeds maximum size",
                ));
            }
            line_buf.extend_from_slice(&available[..pos]);
            reader.consume(pos + 1);
            if line_buf.last() == Some(&b'\r') {
                line_buf.pop();
            }
            let raw = std::mem::take(line_buf);
            return String::from_utf8(raw)
                .map(Some)
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e));
        }
        if line_buf.len() + available.len() > max_bytes {
            line_buf.clear();
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "RPC frame exceeds maximum size",
            ));
        }
        let n = available.len();
        line_buf.extend_from_slice(available);
        reader.consume(n);
    }
}

struct EventStreamState {
    _watch_guard: StreamWatchGuard,
    rx: broadcast::Receiver<LiveEvent>,
    key: runtree_protocol::DeploymentKey,
    service_keys: BTreeMap<String, runtree_protocol::DeploymentKey>,
    traffic_scope: TrafficRunScope,
    pane_ids: std::collections::BTreeSet<String>,
    services: std::collections::BTreeSet<String>,
    running_services: std::collections::BTreeSet<String>,
    hoisted_service: Option<String>,
    base_ts_ms: i64,
    last_seq: u64,
    grep: Vec<regex::Regex>,
    exclude: Vec<regex::Regex>,
    include_proxy: bool,
    include_lifecycle: bool,
    max_line_bytes: Option<usize>,
}

impl EventStreamState {
    fn handle_live(
        &mut self,
        live: LiveEvent,
    ) -> (Option<runtree_protocol::ObservationEvent>, bool) {
        let mut all_exited = false;
        if let StoredEvent::Lifecycle(ref lc) = live.event
            && lc.event == "exited"
            && let Some(ref svc) = lc.service
            && live.key.as_ref() == self.service_keys.get(svc)
            && (self.services.is_empty() || self.services.contains(svc))
        {
            self.running_services.remove(svc);
            if self.running_services.is_empty() {
                all_exited = true;
            }
        }
        let obs = self.match_and_convert(live);
        (obs, all_exited)
    }

    fn match_and_convert(&mut self, live: LiveEvent) -> Option<runtree_protocol::ObservationEvent> {
        if live.event.seq() <= self.last_seq {
            return None;
        }
        let matches_scope = match &live.event {
            StoredEvent::Log(l) => {
                let pane_ok = self.pane_ids.contains(&l.pane_id);
                let svc_ok = self.services.is_empty() || self.services.contains(&l.service);
                pane_ok && svc_ok
            }
            StoredEvent::Lifecycle(lc) => {
                if !self.include_lifecycle {
                    false
                } else if live.key.as_ref() == Some(&self.key) {
                    self.services.is_empty()
                        || lc
                            .service
                            .as_deref()
                            .is_none_or(|s| self.services.contains(s))
                } else {
                    lc.service.as_deref().is_some_and(|svc| {
                        live.key.as_ref() == self.service_keys.get(svc)
                            && (self.services.is_empty() || self.services.contains(svc))
                    })
                }
            }
            StoredEvent::Mark(_) => self.include_lifecycle && live.key.as_ref() == Some(&self.key),
            StoredEvent::Proxy(r) => {
                self.include_proxy
                    && self.traffic_scope.matches(r)
                    && (self.services.is_empty()
                        || r.service
                            .as_deref()
                            .is_some_and(|s| self.services.contains(s)))
            }
        };
        if !matches_scope {
            return None;
        }
        let text = event_searchable_text(&live.event);
        if self.exclude.iter().any(|re| re.is_match(&text)) {
            return None;
        }
        if !self.grep.is_empty() && !self.grep.iter().any(|re| re.is_match(&text)) {
            return None;
        }
        self.last_seq = live.event.seq();
        Some(live.event.to_observation_event(
            self.base_ts_ms,
            self.hoisted_service.as_deref(),
            self.max_line_bytes,
        ))
    }
}

struct TrafficStreamState {
    _watch_guard: StreamWatchGuard,
    rx: broadcast::Receiver<runtree_protocol::TrafficRecord>,
    scope: Option<TrafficRunScope>,
    deployment_id: Option<String>,
    service: Option<String>,
    status_spec: Option<String>,
    errors_only: bool,
    request_id: Option<String>,
    trace_id: Option<String>,
    include_probes: bool,
    last_seq: u64,
}

impl TrafficStreamState {
    fn match_record(
        &mut self,
        rec: runtree_protocol::TrafficRecord,
    ) -> Option<runtree_protocol::TrafficRecord> {
        if rec.seq <= self.last_seq {
            return None;
        }
        if !matches_traffic_filter(
            &rec,
            self.scope.as_ref(),
            self.deployment_id.as_deref(),
            self.service.as_deref(),
            self.status_spec.as_deref(),
            self.errors_only,
            self.request_id.as_deref(),
            self.trace_id.as_deref(),
            self.include_probes,
        ) {
            return None;
        }
        self.last_seq = rec.seq;
        Some(rec)
    }
}

fn run_service_keys(
    run: &runtree_protocol::RunRecord,
) -> BTreeMap<String, runtree_protocol::DeploymentKey> {
    let mut keys = BTreeMap::new();
    for svc_id in run.selections.keys() {
        if let Some(k) = run.try_service_key(svc_id) {
            keys.insert(svc_id.clone(), k);
        }
    }
    keys
}

fn run_traffic_scope(ctx: &DaemonCtx, run: &runtree_protocol::RunRecord) -> TrafficRunScope {
    let mut scope = TrafficRunScope::default();
    scope.deployment_ids.insert(run.id.clone());
    let mut wanted_keys: BTreeMap<(runtree_protocol::DeploymentKey, String), ()> = BTreeMap::new();
    for (svc_id, svc_env) in &run.selections {
        scope.service_pairs.insert((run.id.clone(), svc_id.clone()));
        let svc_scope = run.scopes.get(svc_id).copied().unwrap_or(ServiceScope::Run);
        if svc_scope == ServiceScope::Worktree
            && let Some(wt_path) = run.key.worktree_path.as_deref()
        {
            let wt_dep_id = runtree_core::composition::run_id(&run.key.repo_root, wt_path, svc_env);
            scope.service_pairs.insert((wt_dep_id, svc_id.clone()));
        }
        if let Some(svc_key) = run.try_service_key(svc_id) {
            wanted_keys.insert((svc_key, svc_id.clone()), ());
        }
    }
    for pane in ctx.pty.list_panes() {
        if wanted_keys.contains_key(&(pane.deployment_key(), pane.service_id.clone())) {
            scope.pane_ids.insert(pane.pane_id.clone());
            scope
                .service_pairs
                .insert((pane.deployment_id.clone(), pane.service_id.clone()));
        }
    }
    for route in ctx.proxy.list_routes() {
        let Some(svc_env) = run.selections.get(&route.service_id) else {
            continue;
        };
        let svc_scope = run
            .scopes
            .get(&route.service_id)
            .copied()
            .unwrap_or(ServiceScope::Run);
        let matches_route = route.repo_root == run.key.repo_root
            && match svc_scope {
                ServiceScope::Run => route.deployment_id.as_deref() == Some(run.id.as_str()),
                ServiceScope::Worktree => {
                    route.env_name == *svc_env && route.worktree_slug == run.worktree_slug
                }
                ServiceScope::Repository => route.env_name == *svc_env,
            };
        if matches_route {
            if let Some(ref pid) = route.pane_id {
                scope.pane_ids.insert(pid.clone());
            }
            if let Some(ref dep_id) = route.deployment_id {
                scope
                    .service_pairs
                    .insert((dep_id.clone(), route.service_id.clone()));
            }
        }
    }
    scope
}

async fn handle_connection(stream: UnixStream, ctx: Arc<DaemonCtx>, conn_id: u64) {
    let _conn_guard = ActiveConnGuard {
        ctx: Arc::clone(&ctx),
        conn_id,
    };
    let (reader_half, mut writer_half) = stream.into_split();
    let mut reader = BufReader::new(reader_half);
    let mut line_buf: Vec<u8> = Vec::new();
    let mut event_rx: Option<broadcast::Receiver<RpcPushEvent>> = None;
    let mut obs_stream: Option<EventStreamState> = None;
    let mut traffic_stream: Option<TrafficStreamState> = None;
    let mut filter_panes: HashSet<String> = HashSet::new();
    let mut include_lifecycle = false;
    let mut status_only = false;
    let mut log_streams = None;
    let mut subscribed = false;
    let mut teardown_rx = ctx.teardown_done_rx.clone();

    loop {
        if let Some(t_state) = traffic_stream.as_mut() {
            tokio::select! {
                _ = teardown_rx.changed() => {
                    if *teardown_rx.borrow() {
                        break;
                    }
                }
                line_res = read_bounded_line(&mut reader, &mut line_buf, MAX_RPC_LINE_BYTES) => {
                    match line_res {
                        Ok(Some(line)) => {
                            ctx.touch_activity();
                            if !process_client_line(
                                &line,
                                &ctx,
                                conn_id,
                                &mut writer_half,
                                &mut subscribed,
                                &mut event_rx,
                                &mut obs_stream,
                                &mut traffic_stream,
                                &mut filter_panes,
                                &mut include_lifecycle,
                                &mut status_only,
                                &mut log_streams,
                            ).await {
                                break;
                            }
                        }
                        _ => break,
                    }
                }
                rec = t_state.rx.recv() => {
                    match rec {
                        Ok(record) => {
                            if let Some(matched) = t_state.match_record(record) {
                                let frame = ServerFrame::Event(RpcPushEvent::Traffic(Box::new(matched)));
                                match tokio::time::timeout(
                                    SUBSCRIBER_WRITE_TIMEOUT,
                                    write_frame(&mut writer_half, &frame),
                                ).await {
                                    Ok(Ok(())) => {}
                                    _ => break,
                                }
                            }
                        }
                        Err(broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(broadcast::error::RecvError::Closed) => break,
                    }
                }
            }
        } else if let Some(stream_state) = obs_stream.as_mut() {
            tokio::select! {
                _ = teardown_rx.changed() => {
                    if *teardown_rx.borrow() {
                        break;
                    }
                }
                line_res = read_bounded_line(&mut reader, &mut line_buf, MAX_RPC_LINE_BYTES) => {
                    match line_res {
                        Ok(Some(line)) => {
                            ctx.touch_activity();
                            if !process_client_line(
                                &line,
                                &ctx,
                                conn_id,
                                &mut writer_half,
                                &mut subscribed,
                                &mut event_rx,
                                &mut obs_stream,
                                &mut traffic_stream,
                                &mut filter_panes,
                                &mut include_lifecycle,
                                &mut status_only,
                                &mut log_streams,
                            ).await {
                                break;
                            }
                        }
                        _ => break,
                    }
                }
                live_ev = stream_state.rx.recv() => {
                    match live_ev {
                        Ok(live) => {
                            let (obs_opt, all_exited) = stream_state.handle_live(live);
                            if let Some(obs) = obs_opt {
                                let frame = ServerFrame::Event(RpcPushEvent::Observation(Box::new(obs)));
                                match tokio::time::timeout(
                                    SUBSCRIBER_WRITE_TIMEOUT,
                                    write_frame(&mut writer_half, &frame),
                                ).await {
                                    Ok(Ok(())) => {}
                                    _ => break,
                                }
                            }
                            if all_exited {
                                let done = ServerFrame::Event(RpcPushEvent::PaneStatus {
                                    pane_id: String::new(),
                                    running: false,
                                    pid: None,
                                    exit_code: None,
                                });
                                match tokio::time::timeout(
                                    SUBSCRIBER_WRITE_TIMEOUT,
                                    write_frame(&mut writer_half, &done),
                                )
                                .await
                                {
                                    Ok(Ok(())) => {}
                                    _ => break,
                                }
                                obs_stream = None;
                            }
                        }
                        Err(broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(broadcast::error::RecvError::Closed) => break,
                    }
                }
            }
        } else if subscribed {
            let rx = event_rx.as_mut().expect("event_rx set when subscribed");
            tokio::select! {
                _ = teardown_rx.changed() => {
                    if *teardown_rx.borrow() {
                        break;
                    }
                }
                line_res = read_bounded_line(&mut reader, &mut line_buf, MAX_RPC_LINE_BYTES) => {
                    match line_res {
                        Ok(Some(line)) => {
                            ctx.touch_activity();
                            if !process_client_line(
                                &line,
                                &ctx,
                                conn_id,
                                &mut writer_half,
                                &mut subscribed,
                                &mut event_rx,
                                &mut obs_stream,
                                &mut traffic_stream,
                                &mut filter_panes,
                                &mut include_lifecycle,
                                &mut status_only,
                                &mut log_streams,
                            ).await {
                                break;
                            }
                        }
                        _ => break,
                    }
                }
                ev = rx.recv() => {
                    match ev {
                        Ok(push) => {
                            let should_send = match &push {
                                RpcPushEvent::PaneOutput { pane_id, .. } => {
                                    if status_only {
                                        false
                                    } else {
                                        filter_panes.is_empty() || filter_panes.contains(pane_id)
                                    }
                                }
                                RpcPushEvent::PaneStatus { pane_id, .. }
                                | RpcPushEvent::PaneHealth { pane_id, .. }
                                | RpcPushEvent::PaneRemoved { pane_id } => {
                                    include_lifecycle
                                        || filter_panes.is_empty()
                                        || filter_panes.contains(pane_id)
                                }
                                RpcPushEvent::PaneAdded(info) => {
                                    include_lifecycle
                                        || filter_panes.is_empty()
                                        || filter_panes.contains(&info.pane_id)
                                }
                                RpcPushEvent::RoutesChanged
                                | RpcPushEvent::StartCancelled { .. }
                                | RpcPushEvent::Observation(_)
                                | RpcPushEvent::Traffic(_) => true,
                            };
                            if should_send {
                                let mut output = None;
                                let mut forward = true;
                                if let Some(streams) = &mut log_streams {
                                    if let RpcPushEvent::PaneOutput { pane_id, .. }
                                        | RpcPushEvent::PaneStatus { pane_id, .. }
                                        | RpcPushEvent::PaneRemoved { pane_id } = &push
                                    {
                                        output = streams.get_mut(pane_id).and_then(|s| s.output(&push));
                                    }
                                    forward = !matches!(push, RpcPushEvent::PaneOutput { .. });
                                }
                                match tokio::time::timeout(
                                    SUBSCRIBER_WRITE_TIMEOUT,
                                    async {
                                        if let Some(event) = output {
                                            write_frame(&mut writer_half, &ServerFrame::Event(event)).await?;
                                        }
                                        if forward {
                                            write_frame(&mut writer_half, &ServerFrame::Event(push)).await?;
                                        }
                                        Ok::<_, std::io::Error>(())
                                    },
                                )
                                .await
                                {
                                    Ok(Ok(())) => {}
                                    _ => break,
                                }
                            }
                        }
                        Err(broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(broadcast::error::RecvError::Closed) => break,
                    }
                }
            }
        } else {
            tokio::select! {
                _ = teardown_rx.changed() => {
                    if *teardown_rx.borrow() {
                        break;
                    }
                }
                line_res = read_bounded_line(&mut reader, &mut line_buf, MAX_RPC_LINE_BYTES) => {
                    match line_res {
                        Ok(Some(line)) => {
                            ctx.touch_activity();
                            if !process_client_line(
                                &line,
                                &ctx,
                                conn_id,
                                &mut writer_half,
                                &mut subscribed,
                                &mut event_rx,
                                &mut obs_stream,
                                &mut traffic_stream,
                                &mut filter_panes,
                                &mut include_lifecycle,
                                &mut status_only,
                                &mut log_streams,
                            )
                            .await
                            {
                                break;
                            }
                        }
                        _ => break,
                    }
                }
            }
        }
    }
}

fn find_active_or_pending_run(
    ctx: &DaemonCtx,
    key: &runtree_protocol::DeploymentKey,
    run_id: Option<&str>,
) -> Option<runtree_protocol::RunRecord> {
    let runs = ctx.runs.lock().unwrap();
    if let Some(id) = run_id {
        if let Some(r) = runs.values().find(|r| r.id == id) {
            return Some(r.clone());
        }
    } else if let Some(r) = runs.get(key) {
        return Some(r.clone());
    }
    drop(runs);
    let pending = ctx.pending_starts.lock().unwrap();
    if let Some(id) = run_id {
        if let Some(p) = pending.values().find(|p| !p.cancelled && p.run.id == id) {
            return Some(p.run.clone());
        }
    } else if let Some(p) = pending.get(key)
        && !p.cancelled
    {
        return Some(p.run.clone());
    }
    None
}

async fn write_frame(
    writer: &mut tokio::net::unix::OwnedWriteHalf,
    frame: &ServerFrame,
) -> std::io::Result<()> {
    let mut json = serde_json::to_string(frame).unwrap_or_default();
    json.push('\n');
    writer.write_all(json.as_bytes()).await?;
    writer.flush().await
}

#[allow(clippy::too_many_arguments)]
async fn process_client_line(
    line: &str,
    ctx: &Arc<DaemonCtx>,
    conn_id: u64,
    writer: &mut tokio::net::unix::OwnedWriteHalf,
    subscribed: &mut bool,
    event_rx: &mut Option<broadcast::Receiver<RpcPushEvent>>,
    obs_stream: &mut Option<EventStreamState>,
    traffic_stream: &mut Option<TrafficStreamState>,
    filter_panes: &mut HashSet<String>,
    include_lifecycle: &mut bool,
    status_only: &mut bool,
    log_streams: &mut Option<HashMap<String, LogStream>>,
) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return true;
    }
    let req: RpcRequest = match serde_json::from_str(trimmed) {
        Ok(r) => r,
        Err(e) => {
            let resp = RpcResponse {
                id: 0,
                ok: false,
                result: None,
                error: Some(RuntreeError::new(
                    "RPC_PARSE_ERROR",
                    format!("Malformed RPC request: {e}"),
                    ExitCode::InvalidArgs,
                )),
            };
            let _ = write_frame(writer, &ServerFrame::Response(Box::new(resp))).await;
            return true;
        }
    };

    let req_id = req.id;
    let outcome: RuntreeResult<RpcResultData> = match req.method {
        // Legacy `stop --force` edits the owner ledger after listing panes,
        // before sending any mutating RPC. Reject its snapshot request first.
        ref method
            if (method.requires_current_protocol() || matches!(method, RpcMethod::ListPanes))
                && req.protocol_version != runtree_protocol::PROTOCOL_VERSION =>
        {
            Err(RuntreeError::new(
                "DAEMON_PROTOCOL_MISMATCH",
                "This client cannot safely manage services on this daemon",
                ExitCode::Conflict,
            )
            .with_hint("Use the matching runtree binary or a separate --state-dir."))
        }
        RpcMethod::Ping => {
            let settings = ctx.proxy.settings().await;
            let (active_runs, cancelling_run_ids) = {
                let runs = ctx.runs.lock().unwrap_or_else(|e| e.into_inner());
                let pending = ctx.pending_starts.lock().unwrap_or_else(|e| e.into_inner());
                let workers = ctx.workers.lock().unwrap_or_else(|e| e.into_inner());
                let mut combined: BTreeMap<
                    runtree_protocol::DeploymentKey,
                    runtree_protocol::RunRecord,
                > = BTreeMap::new();
                let mut cancelling = Vec::new();
                let cur = ctx.observation.current_cursor();
                for (k, r) in runs.iter() {
                    let mut snap = workers.snapshot(r.clone());
                    snap.cursor = Some(cur);
                    combined.insert(k.clone(), snap);
                }
                for (k, entry) in pending.iter() {
                    if !entry.cancelled {
                        let mut snap = entry.run.clone();
                        snap.cursor = Some(cur);
                        combined.insert(k.clone(), snap);
                    } else {
                        cancelling.push(entry.run.id.clone());
                    }
                }
                (combined.into_values().collect(), cancelling)
            };
            Ok(RpcResultData::Pong(DaemonInfo {
                runs: active_runs,
                cancelling_run_ids,
                protocol_version: runtree_protocol::PROTOCOL_VERSION,
                pid: std::process::id(),
                version: ctx.version.clone(),
                socket_path: ctx.socket_path.to_string_lossy().to_string(),
                socket_fallback: ctx.socket_fallback,
                default_route_run_id: ctx.proxy.default_route_run_id(),
                started_at: ctx.started_at.clone(),
                pane_count: ctx.pty.pane_count(),
                route_count: ctx.proxy.list_routes().len(),
                proxy_listening: settings.is_some(),
                proxy_https: settings.as_ref().is_some_and(|s| s.https),
                proxy_port: settings.as_ref().map(|s| s.port),
                proxy_bind: settings.as_ref().and_then(|s| s.bind.clone()),
                proxy_settings: settings,
            }))
        }
        RpcMethod::BeginStart { mut run } => {
            async {
                validate_run_record_services(&run)?;
                let machine =
                    tokio::task::spawn_blocking(runtree_core::config::load_machine_config)
                        .await
                        .map_err(|e| {
                            RuntreeError::new(
                                "INTERNAL_ERROR",
                                format!("Failed loading machine config: {e}"),
                                ExitCode::GeneralError,
                            )
                        })??;

                let runs = ctx.runs.lock().unwrap_or_else(|e| e.into_inner());
                let mut pending = ctx.pending_starts.lock().unwrap_or_else(|e| e.into_inner());
                if runs.values().any(|r| r.id == run.id && r.key != run.key)
                    || pending
                        .values()
                        .any(|p| !p.cancelled && p.run.id == run.id && p.run.key != run.key)
                {
                    return Err(RuntreeError::new(
                        "RUN_ID_CONFLICT",
                        "The run ID is already in use",
                        ExitCode::Conflict,
                    ));
                }
                if let Some(max) = machine.max_active_runs {
                    check_active_run_limit(max, &run.key, &runs, &pending)?;
                }
                let token = ctx.next_start_token.fetch_add(1, Ordering::Relaxed);
                run.starting = true;
                run.tasks.clear();
                ctx.observation.record_lifecycle(
                    &run.key,
                    None,
                    None,
                    "starting".into(),
                    None,
                    None,
                );
                ctx.observation
                    .set_mark(&run.key, "last-start".into(), None, true);
                ctx.touch_run_activity(&run.key);
                pending.insert(
                    run.key.clone(),
                    PendingStartEntry {
                        token,
                        conn_id,
                        run,
                        cancelled: false,
                        acquired_shared: Vec::new(),
                        launched_services: Vec::new(),
                    },
                );
                Ok(RpcResultData::StartToken { token })
            }
            .await
        }
        RpcMethod::UpdatePendingStart {
            key,
            token,
            mut run,
            acquired_shared,
            launched_services,
        } => {
            let mut pending = ctx.pending_starts.lock().unwrap_or_else(|e| e.into_inner());
            match pending.get_mut(&key) {
                Some(entry) if entry.token == token && !entry.cancelled => {
                    run.starting = true;
                    run.tasks.clear();
                    entry.run = run;
                    entry.acquired_shared = acquired_shared;
                    entry.launched_services = launched_services;
                    Ok(RpcResultData::Ok)
                }
                _ => Err(RuntreeError::new(
                    "START_CANCELLED",
                    "Start operation was cancelled",
                    ExitCode::Conflict,
                )),
            }
        }
        RpcMethod::ForgetPendingStart { key, token } => {
            let removed_id = {
                let runs = ctx.runs.lock().unwrap_or_else(|e| e.into_inner());
                let mut pending = ctx.pending_starts.lock().unwrap_or_else(|e| e.into_inner());
                if pending.get(&key).is_some_and(|entry| entry.token == token) {
                    let removed = pending.remove(&key);
                    if !runs.contains_key(&key) {
                        ctx.remove_run_activity(&key);
                        ctx.observation.forget_timeline(&key);
                        removed.map(|e| e.run.id)
                    } else {
                        None
                    }
                } else {
                    None
                }
            };
            if let Some(run_id) = removed_id {
                let _ = tokio::task::spawn_blocking(move || {
                    if let Ok(dir) = runtree_core::paths::run_scratch_dir(&run_id) {
                        runtree_core::paths::remove_scratch_dir_if_exists(&dir);
                    }
                })
                .await;
            }
            Ok(RpcResultData::Ok)
        }
        RpcMethod::CancelStart { key } => {
            let (resp, notify_token) = {
                let mut pending = ctx.pending_starts.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(entry) = pending.get_mut(&key) {
                    let was_active = !entry.cancelled;
                    entry.cancelled = true;
                    let resp = runtree_protocol::CancelStartResponse {
                        cancelled: true,
                        run: Some(entry.run.clone()),
                        acquired_shared: entry.acquired_shared.clone(),
                        launched_services: entry.launched_services.clone(),
                    };
                    (resp, was_active.then_some(entry.token))
                } else {
                    (
                        runtree_protocol::CancelStartResponse {
                            cancelled: false,
                            run: None,
                            acquired_shared: Vec::new(),
                            launched_services: Vec::new(),
                        },
                        None,
                    )
                }
            };
            if let Some(token) = notify_token {
                let _ = ctx
                    .events_tx
                    .send(RpcPushEvent::StartCancelled { key, token });
            }
            Ok(RpcResultData::CancelStart(resp))
        }
        RpcMethod::CheckTask {
            run_id,
            reconcile,
            subscription,
        } => ctx
            .workers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .check(&run_id, &subscription, reconcile)
            .map(|_| RpcResultData::Ok),
        RpcMethod::RecordRun {
            mut run,
            subscriptions,
            start_token,
            is_restart,
        } => {
            async {
                validate_run_record_services(&run)?;
                let is_new_run = {
                    let runs = ctx.runs.lock().unwrap_or_else(|e| e.into_inner());
                    !runs.contains_key(&run.key)
                };
                let max_active_runs = if is_new_run {
                    tokio::task::spawn_blocking(runtree_core::config::load_machine_config)
                        .await
                        .map_err(|e| {
                            RuntreeError::new(
                                "INTERNAL_ERROR",
                                format!("Failed loading machine config: {e}"),
                                ExitCode::GeneralError,
                            )
                        })??
                        .max_active_runs
                } else {
                    None
                };
                // Fail fast on cancelled start, run-ID conflict, or active-run limit before opening OS file watchers.
                {
                    let runs = ctx.runs.lock().unwrap_or_else(|e| e.into_inner());
                    let pending = ctx.pending_starts.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(tok) = start_token
                        && !pending
                            .get(&run.key)
                            .is_some_and(|entry| entry.token == tok && !entry.cancelled)
                    {
                        return Err(RuntreeError::new(
                            "START_CANCELLED",
                            "Start operation was cancelled",
                            ExitCode::Conflict,
                        ));
                    }
                    if runs.values().any(|r| r.id == run.id && r.key != run.key) {
                        return Err(RuntreeError::new(
                            "RUN_ID_CONFLICT",
                            "The run ID is already in use",
                            ExitCode::Conflict,
                        ));
                    }
                    if let Some(max) = max_active_runs
                        && !runs.contains_key(&run.key)
                    {
                        check_active_run_limit(max, &run.key, &runs, &pending)?;
                    }
                }
                // Prepare native `notify` watchers off-lock inside `spawn_blocking` so recursive
                // directory watches never block Tokio workers or hold daemon state mutexes.
                let prepared_subs = match subscriptions {
                    Some(specs) => {
                        let flags = {
                            let workers = ctx.workers.lock().unwrap_or_else(|e| e.into_inner());
                            workers.plan_updates(&run.id, &specs)?
                        };
                        Some(crate::triggers::prepare_subscriptions(specs, flags).await?)
                    }
                    None => None,
                };
                let mut runs = ctx.runs.lock().unwrap_or_else(|e| e.into_inner());
                let mut pending = ctx.pending_starts.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(tok) = start_token
                    && !pending
                        .get(&run.key)
                        .is_some_and(|entry| entry.token == tok && !entry.cancelled)
                {
                    return Err(RuntreeError::new(
                        "START_CANCELLED",
                        "Start operation was cancelled",
                        ExitCode::Conflict,
                    ));
                }
                if runs.values().any(|r| r.id == run.id && r.key != run.key) {
                    return Err(RuntreeError::new(
                        "RUN_ID_CONFLICT",
                        "The run ID is already in use",
                        ExitCode::Conflict,
                    ));
                }
                if let Some(max) = max_active_runs
                    && !runs.contains_key(&run.key)
                {
                    check_active_run_limit(max, &run.key, &runs, &pending)?;
                }
                run.starting = false;
                run.tasks.clear();
                ctx.workers
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .apply_prepared(&run, prepared_subs)?;
                if start_token.is_some() {
                    pending.remove(&run.key);
                }
                ctx.observation
                    .clear_rollback_archive(&run.key, Some(&run.id));
                if start_token.is_some() || is_restart {
                    ctx.observation.record_lifecycle(
                        &run.key,
                        None,
                        None,
                        if is_restart { "restarted" } else { "started" }.into(),
                        None,
                        None,
                    );
                    ctx.observation.set_mark(
                        &run.key,
                        if is_restart {
                            "last-restart"
                        } else {
                            "last-start"
                        }
                        .into(),
                        None,
                        true,
                    );
                }
                ctx.touch_run_activity(&run.key);
                runs.insert(run.key.clone(), run);
                ctx.notify_state_changed();
                Ok(RpcResultData::Ok)
            }
            .await
        }
        RpcMethod::RecordVerify {
            key,
            checks,
            configured_count,
            replace_all,
            observed_at,
            valid_ids,
        } => {
            let panes = ctx.pty.list_panes();
            let mut runs = ctx.runs.lock().unwrap();
            if let Some(run) = runs.get_mut(&key) {
                let has_exited_runner = run.origins.iter().any(|(svc_id, origin)| {
                    *origin == runtree_protocol::ServiceOrigin::Runtree
                        && run.try_service_key(svc_id).is_some_and(|svc_key| {
                            panes.iter().any(|p| {
                                p.kind == runtree_protocol::PaneKind::Runner
                                    && p.service_id == *svc_id
                                    && p.deployment_key() == svc_key
                                    && !p.running
                            })
                        })
                });
                if replace_all {
                    run.verify_observations = checks;
                    run.verify_stale_reason = if has_exited_runner {
                        Some("service-exited".into())
                    } else {
                        None
                    };
                } else {
                    if let Some(valid) = valid_ids {
                        run.verify_observations
                            .retain(|id, _| valid.iter().any(|v| v == id));
                    }
                    let all_checked = configured_count > 0 && checks.len() >= configured_count;
                    for (id, obs) in checks {
                        run.verify_observations.insert(id, obs);
                    }
                    if has_exited_runner {
                        run.verify_stale_reason = Some("service-exited".into());
                    } else if all_checked {
                        run.verify_stale_reason = None;
                    }
                }
                run.verify_configured_count = configured_count;
                run.verify_observed_at = Some(observed_at);
                ctx.observation.record_lifecycle(
                    &key,
                    None,
                    None,
                    "verifyCompleted".into(),
                    None,
                    None,
                );
                ctx.observation
                    .set_mark(&key, "last-verify".into(), None, true);
                ctx.touch_run_activity(&key);
            }
            Ok(RpcResultData::Ok)
        }
        RpcMethod::ForgetRun(key) => {
            ctx.remove_run_activity(&key);
            let removed_id = if let Some(run) = ctx
                .runs
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&key)
            {
                ctx.workers
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .forget(&run.id);
                Some(run.id)
            } else {
                None
            };
            ctx.observation.forget_timeline(&key);
            ctx.observation
                .clear_rollback_archive(&key, removed_id.as_deref());
            if let Some(run_id) = removed_id {
                if ctx.proxy.clear_default_route_if_run(&run_id) {
                    let _ = ctx.events_tx.send(RpcPushEvent::RoutesChanged);
                }
                ctx.notify_state_changed();
                let _ = tokio::task::spawn_blocking(move || {
                    if let Ok(dir) = runtree_core::paths::run_scratch_dir(&run_id) {
                        runtree_core::paths::remove_scratch_dir_if_exists(&dir);
                    }
                })
                .await;
            }
            Ok(RpcResultData::Ok)
        }
        RpcMethod::CheckLaunch(req) => ctx.pty.check_launch(&req).map(|_| RpcResultData::Ok),
        RpcMethod::ListPanes => Ok(RpcResultData::Panes(ctx.pty.list_panes())),
        RpcMethod::ListRoutes => Ok(RpcResultData::Routes(ctx.proxy.list_routes())),
        RpcMethod::SetDefaultRoute { deployment_id } => match deployment_id {
            None => {
                ctx.proxy.set_default_route(None);
                let _ = ctx.events_tx.send(RpcPushEvent::RoutesChanged);
                Ok(RpcResultData::DefaultRoute {
                    deployment_id: None,
                })
            }
            Some(target_run_id) => 'default_route: {
                let run_opt = ctx
                    .runs
                    .lock()
                    .unwrap()
                    .values()
                    .find(|r| r.id == target_run_id)
                    .cloned();
                let Some(run) = run_opt else {
                    break 'default_route Err(RuntreeError::new(
                        "RUN_NOT_FOUND",
                        format!("No active run with ID `{target_run_id}`"),
                        ExitCode::NotFound,
                    )
                    .with_hint(
                        "Inspect active run IDs with `runtree daemon runs` or `runtree status --active`.",
                    ));
                };
                let scope = run_traffic_scope(ctx, &run);
                let override_target = crate::proxy::DefaultRouteOverride {
                    run_id: target_run_id,
                    service_targets: scope.service_pairs.into_iter().collect(),
                };
                let has_route = ctx
                    .proxy
                    .list_routes()
                    .iter()
                    .any(|r| override_target.matches(r));
                if !has_route {
                    break 'default_route Err(RuntreeError::new(
                        "NO_PROXY_ROUTE",
                        format!("Run `{}` has no active proxy routes", override_target.run_id),
                        ExitCode::InvalidArgs,
                    )
                    .with_hint(
                        "Choose a run with at least one active proxy-routed service (check `runtree daemon runs`).",
                    ));
                }
                let active_id = ctx.proxy.set_default_route(Some(override_target));
                let _ = ctx.events_tx.send(RpcPushEvent::RoutesChanged);
                Ok(RpcResultData::DefaultRoute {
                    deployment_id: active_id,
                })
            }
        },
        RpcMethod::WaitSettled(wait_req) => Box::pin(handle_wait_settled(ctx, wait_req))
            .await
            .map(RpcResultData::WaitSettled),
        RpcMethod::AllocatePorts { count } => {
            if count == 0 || count > MAX_ALLOCATE_PORTS_COUNT {
                Err(RuntreeError::new(
                    "INVALID_ARGS",
                    format!(
                        "AllocatePorts count must be between 1 and {MAX_ALLOCATE_PORTS_COUNT} (got {count})"
                    ),
                    ExitCode::InvalidArgs,
                ))
            } else {
                ctx.proxy
                    .reserve_ports(count)
                    .map(RpcResultData::AllocatedPorts)
            }
        }
        RpcMethod::EnsureProxy(p_req) => {
            ctx.pty
                .ensure_proxy(&p_req)
                .await
                .map(|(listening, https, port)| RpcResultData::ProxyReady {
                    listening,
                    https,
                    port,
                })
        }
        RpcMethod::StartService(s_req) => {
            let svc_id = s_req.service_id.clone();
            let dep_key = runtree_protocol::DeploymentKey::new(
                &s_req.repo_root,
                &s_req.env_name,
                &s_req.worktree_path,
                s_req.scope,
            );
            let res = ctx.pty.start_service(*s_req).await;
            if res.is_ok() {
                let runs_snapshot: Vec<runtree_protocol::RunRecord> =
                    ctx.runs.lock().unwrap().values().cloned().collect();
                ctx.workers.lock().unwrap().clear_stale_for_matching_runs(
                    &runs_snapshot,
                    &svc_id,
                    &dep_key,
                );
            }
            res.map(RpcResultData::Started)
        }
        RpcMethod::StopService(stop_req) => ctx
            .pty
            .stop_service(&stop_req)
            .await
            .map(|()| RpcResultData::Ok),
        RpcMethod::CreateSplit(split_req) => ctx
            .pty
            .create_split(*split_req)
            .await
            .map(RpcResultData::Pane),
        RpcMethod::ClosePane { pane_id } => ctx
            .pty
            .stop_and_remove_pane(&pane_id, false)
            .await
            .map(|()| RpcResultData::Ok),
        RpcMethod::SendInput { pane_id, data_b64 } => {
            ctx.touch_run_by_pane_id(&pane_id);
            ctx.pty
                .send_input_async(&pane_id, &data_b64)
                .await
                .map(|()| RpcResultData::Ok)
        }
        RpcMethod::ResizePane {
            pane_id,
            cols,
            rows,
        } => ctx
            .pty
            .resize_pane(&pane_id, cols, rows)
            .map(|()| RpcResultData::Ok),
        RpcMethod::RecentLogs { pane_id, lines } => ctx
            .pty
            .recent_logs(&pane_id, lines)
            .map(RpcResultData::RecentLogs),
        RpcMethod::ReadLogs {
            pane_id,
            lines,
            strip_ansi,
        } => ctx
            .pty
            .read_logs(&pane_id, lines, strip_ansi)
            .map(|content| RpcResultData::Logs { pane_id, content }),
        RpcMethod::FollowLogs { pane_ids, lines } => {
            // Subscribe first. Each stream drops events already included in its snapshot.
            let rx = ctx.events_tx.subscribe();
            let mut streams = HashMap::new();
            let snapshots = pane_ids
                .iter()
                .map(|id| {
                    let (snapshot, stream) = ctx.pty.follow_logs(id, lines)?;
                    streams.insert(id.clone(), stream);
                    Ok(snapshot)
                })
                .collect::<RuntreeResult<Vec<_>>>();
            snapshots.map(|snapshots| {
                *obs_stream = None;
                *traffic_stream = None;
                *event_rx = Some(rx);
                *filter_panes = pane_ids.into_iter().collect();
                *log_streams = Some(streams);
                *include_lifecycle = false;
                *status_only = false;
                *subscribed = true;
                RpcResultData::LogSnapshots(snapshots)
            })
        }
        RpcMethod::CurrentCursor => Ok(RpcResultData::Cursor {
            cursor: ctx.observation.current_cursor(),
        }),
        RpcMethod::QueryLogs(mut req) => {
            async {
                let mut settled = None;
                let mut settle_wait_ms = None;
                if req.wait_for.is_some() || req.wait_quiet_ms.is_some() {
                    let _watch_guard = StreamWatchGuard::new(ctx);
                    let wait_re = if let Some(ref pat) = req.wait_for {
                        Some(
                            compile_regexes(std::slice::from_ref(pat), "--wait-for")?
                                .into_iter()
                                .next()
                                .unwrap(),
                        )
                    } else {
                        None
                    };
                    // Subscribe to live events BEFORE scanning the ring to prevent TOCTOU misses.
                    let rx = ctx.observation.subscribe_live();
                    if let Some(run) =
                        find_active_or_pending_run(ctx, &req.key, req.run_id.as_deref())
                    {
                        let mut check_req = (*req).clone();
                        check_req.key = run.key.clone();
                        check_req.grep = req.wait_for.clone().into_iter().collect();
                        check_req.count_only = true;
                        check_req.wait_for = None;
                        check_req.wait_quiet_ms = None;
                        let svcs: std::collections::BTreeSet<String> =
                            if req.services.is_empty() || req.request_id.is_some() {
                                run.selections.keys().cloned().collect()
                            } else {
                                req.services.iter().cloned().collect()
                            };
                        let scope = run_traffic_scope(ctx, &run);
                        let svc_keys = run_service_keys(&run);
                        let panes = ctx
                            .pty
                            .snapshot_observations_for_run(&run, req.pane_name.as_deref());
                        let svc_filter: std::collections::BTreeSet<&str> =
                            req.services.iter().map(String::as_str).collect();
                        let already_matched = if wait_re.is_some() {
                            let recs = if req.include_proxy || req.request_id.is_some() {
                                ctx.proxy
                                    .records_for_run(&scope, &svcs, req.request_id.is_some())
                            } else {
                                Vec::new()
                            };
                            ctx.observation
                                .query_logs(
                                    &check_req,
                                    Some(run.id.clone()),
                                    panes.clone(),
                                    recs,
                                    &svc_keys,
                                    false,
                                )?
                                .counts
                                .iter()
                                .any(|c| c.count > 0)
                        } else {
                            false
                        };
                        let running_services: std::collections::BTreeSet<String> = panes
                            .iter()
                            .filter(|p| {
                                p.state == runtree_protocol::ServiceState::Running
                                    && (svc_filter.is_empty()
                                        || svc_filter.contains(p.service_id.as_str()))
                            })
                            .map(|p| p.service_id.clone())
                            .collect();
                        if already_matched && req.wait_quiet_ms.is_none() {
                            settled = Some(true);
                            settle_wait_ms = Some(0);
                        } else if running_services.is_empty() {
                            settled = Some(wait_re.is_none() || already_matched);
                            settle_wait_ms = Some(0);
                        } else {
                            let allowed_panes = ctx.pty.pane_ids_for_run(
                                &run,
                                &req.services,
                                req.pane_name.as_deref(),
                            );
                            let allowed_services: std::collections::BTreeSet<String> =
                                req.services.iter().cloned().collect();
                            let timeout_ms = req.timeout_ms.unwrap_or(10_000);
                            let rescan_run = run.clone();
                            let rescan_req = check_req.clone();
                            let rescan_svc_keys = svc_keys.clone();
                            let rescan_scope = scope.clone();
                            let rescan_svcs = svcs.clone();
                            let rescan_include_proxy =
                                req.include_proxy || req.request_id.is_some();
                            let rescan_include_probes = req.request_id.is_some();
                            let (ok, waited) = wait_for_observation_with_rescan(
                                rx,
                                &allowed_panes,
                                &allowed_services,
                                &svc_keys,
                                running_services,
                                wait_re.as_ref(),
                                already_matched,
                                req.wait_quiet_ms,
                                timeout_ms,
                                req.include_proxy,
                                move || {
                                    let fresh_panes = ctx.pty.snapshot_observations_for_run(
                                        &rescan_run,
                                        rescan_req.pane_name.as_deref(),
                                    );
                                    let fresh_recs = if rescan_include_proxy {
                                        ctx.proxy.records_for_run(
                                            &rescan_scope,
                                            &rescan_svcs,
                                            rescan_include_probes,
                                        )
                                    } else {
                                        Vec::new()
                                    };
                                    ctx.observation
                                        .query_logs(
                                            &rescan_req,
                                            Some(rescan_run.id.clone()),
                                            fresh_panes,
                                            fresh_recs,
                                            &rescan_svc_keys,
                                            false,
                                        )
                                        .is_ok_and(|r| r.counts.iter().any(|c| c.count > 0))
                                },
                            )
                            .await;
                            settled = Some(ok);
                            settle_wait_ms = Some(waited);
                        }
                    }
                }
                let active_run = find_active_or_pending_run(ctx, &req.key, req.run_id.as_deref());
                let snapshot_cursor = ctx.observation.current_cursor();
                let (active_run_id, panes, proxy_records, service_keys) = match active_run {
                    Some(run) => {
                        ctx.touch_run_activity(&run.key);
                        req.key = run.key.clone();
                        // When `--request-id` is supplied, include traffic from all services in the run
                        // so downstream service logs can correlate via the upstream route's `trace_id`.
                        let svcs: std::collections::BTreeSet<String> =
                            if req.services.is_empty() || req.request_id.is_some() {
                                run.selections.keys().cloned().collect()
                            } else {
                                req.services.iter().cloned().collect()
                            };
                        let scope = run_traffic_scope(ctx, &run);
                        let include_probes = req.request_id.is_some();
                        let recs = ctx.proxy.records_for_run(&scope, &svcs, include_probes);
                        let svc_keys = run_service_keys(&run);
                        (
                            Some(run.id.clone()),
                            ctx.pty
                                .snapshot_observations_for_run(&run, req.pane_name.as_deref()),
                            recs,
                            svc_keys,
                        )
                    }
                    None => (None, Vec::new(), Vec::new(), BTreeMap::new()),
                };
                ctx.observation
                    .query_logs_at_cursor(
                        &req,
                        active_run_id,
                        panes,
                        proxy_records,
                        &service_keys,
                        false,
                        Some(snapshot_cursor),
                    )
                    .map(|mut resp| {
                        resp.settled = settled;
                        resp.settle_wait_ms = settle_wait_ms;
                        RpcResultData::LogQuery(Box::new(resp))
                    })
            }
            .await
        }
        RpcMethod::SummarizeLogs {
            key,
            run_id,
            after_cursor,
        } => {
            let active_run = find_active_or_pending_run(ctx, &key, run_id.as_deref());
            let snapshot_cursor = ctx.observation.current_cursor();
            let (active_run_id, panes, proxy_summary, on_demand_logs) = match active_run {
                Some(run) => {
                    ctx.touch_run_activity(&run.key);
                    let svcs: std::collections::BTreeSet<String> =
                        run.selections.keys().cloned().collect();
                    let scope = run_traffic_scope(ctx, &run);
                    let ps = ctx.proxy.summarize_traffic(&scope, &svcs, after_cursor);
                    let active_on_demand: std::collections::BTreeMap<_, _> = run
                        .on_demand_logs
                        .iter()
                        .filter(|(svc_id, _)| run.starting || run.origins.contains_key(*svc_id))
                        .map(|(k, v)| (k.clone(), *v))
                        .collect();
                    (
                        Some(run.id.clone()),
                        ctx.pty.snapshot_observations_for_run(&run, None),
                        ps,
                        active_on_demand,
                    )
                }
                None => (
                    None,
                    Vec::new(),
                    runtree_protocol::ProxySummary::default(),
                    std::collections::BTreeMap::new(),
                ),
            };
            ctx.observation
                .summarize_run(
                    &key,
                    run_id.as_deref(),
                    active_run_id,
                    panes,
                    proxy_summary,
                    &on_demand_logs,
                    Some(snapshot_cursor),
                )
                .map(|s| RpcResultData::LogSummary(Box::new(s)))
        }
        RpcMethod::CreateLogMark {
            key,
            run_id: _,
            name,
            note,
            auto,
        } => {
            let mark = ctx.observation.set_mark(&key, name, note, auto);
            Ok(RpcResultData::LogMark(mark))
        }
        RpcMethod::ListLogMarks { key, run_id } => {
            let active_run = find_active_or_pending_run(ctx, &key, run_id.as_deref());
            match ctx.observation.list_marks(
                &key,
                run_id.as_deref(),
                active_run.as_ref().map(|r| r.id.as_str()),
            ) {
                Some(marks) => Ok(RpcResultData::LogMarks(marks)),
                None => Err(RuntreeError::new(
                    "RUN_NOT_FOUND",
                    "No active or recently rolled-back run found for log marks",
                    ExitCode::NotFound,
                )
                .with_hint("Run `runtree status --active --compact --json` to list active runs.")),
            }
        }
        RpcMethod::RecordLifecycleEvent {
            key,
            run_id: _,
            service,
            generation,
            event,
            exit_code,
            detail,
        } => {
            let cursor = ctx
                .observation
                .record_lifecycle(&key, service, generation, event, exit_code, detail);
            Ok(RpcResultData::Cursor { cursor })
        }
        RpcMethod::ArchiveRollback {
            key,
            run_id,
            service_panes,
            reason,
        } => {
            let panes = ctx
                .pty
                .snapshot_observations_for_service_panes(&service_panes);
            let mut scope = TrafficRunScope::default();
            scope.deployment_ids.insert(run_id.clone());
            let mut svcs = std::collections::BTreeSet::new();
            for (svc_id, pane_id) in &service_panes {
                scope.pane_ids.insert(pane_id.clone());
                scope.service_pairs.insert((run_id.clone(), svc_id.clone()));
                svcs.insert(svc_id.clone());
            }
            let proxy_records = ctx.proxy.records_for_run(&scope, &svcs, false);
            let proxy_summary = ctx.proxy.summarize_traffic(&scope, &svcs, None);
            ctx.observation.archive_rollback(
                key,
                run_id,
                panes,
                proxy_records,
                proxy_summary,
                reason,
            );
            Ok(RpcResultData::Ok)
        }
        RpcMethod::StreamEvents(req) => (|| -> RuntreeResult<RpcResultData> {
            let rx = ctx.observation.subscribe_live();
            let snapshot_cursor = ctx.observation.current_cursor();
            let grep = compile_regexes(&req.grep, "--grep")?;
            let exclude = compile_regexes(&req.exclude, "--exclude")?;
            let active_run = find_active_or_pending_run(ctx, &req.key, req.run_id.as_deref());
            let effective_key = active_run
                .as_ref()
                .map(|r| r.key.clone())
                .unwrap_or_else(|| req.key.clone());
            let (active_run_id, panes, pane_ids, proxy_records, service_keys, traffic_scope) =
                match active_run {
                    Some(run) => {
                        ctx.touch_run_activity(&run.key);
                        let svcs: std::collections::BTreeSet<String> = if req.services.is_empty() {
                            run.selections.keys().cloned().collect()
                        } else {
                            req.services.iter().cloned().collect()
                        };
                        let scope = run_traffic_scope(ctx, &run);
                        let recs = if req.include_proxy {
                            ctx.proxy.records_for_run(&scope, &svcs, false)
                        } else {
                            Vec::new()
                        };
                        let svc_keys = run_service_keys(&run);
                        (
                            Some(run.id.clone()),
                            ctx.pty
                                .snapshot_observations_for_run(&run, req.pane_name.as_deref()),
                            ctx.pty
                                .pane_ids_for_run(&run, &req.services, req.pane_name.as_deref()),
                            recs,
                            svc_keys,
                            scope,
                        )
                    }
                    None => (
                        None,
                        Vec::new(),
                        std::collections::BTreeSet::new(),
                        Vec::new(),
                        BTreeMap::new(),
                        TrafficRunScope::default(),
                    ),
                };
            let init_query = runtree_protocol::LogQueryRequest {
                key: effective_key.clone(),
                run_id: req.run_id.clone(),
                services: req.services.clone(),
                pane_name: req.pane_name.clone(),
                after_cursor: req.after_cursor,
                since_mark: req.since_mark.clone(),
                since_ms: req.since_ms,
                lines: req.lines,
                grep: req.grep.clone(),
                exclude: req.exclude.clone(),
                collapse: req.collapse,
                include_proxy: req.include_proxy,
                include_lifecycle: req.include_lifecycle,
                max_line_bytes: req.max_line_bytes,
                ..Default::default()
            };
            let running_services: std::collections::BTreeSet<String> = panes
                .iter()
                .filter(|p| {
                    p.state == runtree_protocol::ServiceState::Running
                        && (req.services.is_empty()
                            || req.services.iter().any(|s| s == &p.service_id))
                })
                .map(|p| p.service_id.clone())
                .collect();
            let distinct_target_services: std::collections::BTreeSet<&str> = panes
                .iter()
                .filter(|p| {
                    req.services.is_empty() || req.services.iter().any(|s| s == &p.service_id)
                })
                .map(|p| p.service_id.as_str())
                .collect();
            let disable_hoist = req.no_hoist_service
                || (req.services.len() != 1 && distinct_target_services.len() > 1);
            let mut init = ctx.observation.query_logs_at_cursor(
                &init_query,
                active_run_id,
                panes,
                proxy_records,
                &service_keys,
                disable_hoist,
                Some(snapshot_cursor),
            )?;
            let stream_last_seq = if req.zero_backfill {
                init.events.clear();
                init.next_cursor = snapshot_cursor;
                snapshot_cursor
            } else {
                init.events
                    .last()
                    .map(runtree_protocol::ObservationEvent::seq)
                    .unwrap_or(snapshot_cursor)
                    .min(snapshot_cursor)
            };
            let base_ts_ms = parse_rfc3339_ms(&init.base_ts).unwrap_or_else(|_| now_utc_ms());
            *subscribed = false;
            *event_rx = None;
            *log_streams = None;
            *traffic_stream = None;
            let hoisted_service = if disable_hoist {
                None
            } else {
                init.service.clone()
            };
            if !running_services.is_empty() {
                *obs_stream = Some(EventStreamState {
                    _watch_guard: StreamWatchGuard::new(ctx),
                    rx,
                    key: effective_key,
                    service_keys,
                    traffic_scope,
                    pane_ids,
                    services: req.services.into_iter().collect(),
                    running_services,
                    hoisted_service: hoisted_service.clone(),
                    base_ts_ms,
                    last_seq: stream_last_seq,
                    grep,
                    exclude,
                    include_proxy: req.include_proxy,
                    include_lifecycle: req.include_lifecycle,
                    max_line_bytes: match req.max_line_bytes {
                        Some(0) => None,
                        Some(n) => Some(n),
                        None => Some(2048),
                    },
                });
            } else {
                *obs_stream = None;
            }
            Ok(RpcResultData::EventStreamInit {
                run_id: init.run_id,
                service: hoisted_service,
                base_ts: init.base_ts,
                events: init.events,
                next_cursor: init.next_cursor,
            })
        })(),
        RpcMethod::QueryTraffic(req) => (|| -> RuntreeResult<RpcResultData> {
            if let Some(ref spec) = req.status_spec {
                validate_status_spec(spec)?;
            }
            let lookup_key = req.key.clone().unwrap_or_default();
            let active_run = if req.key.is_some() || req.deployment_id.is_some() {
                find_active_or_pending_run(ctx, &lookup_key, req.deployment_id.as_deref())
            } else {
                None
            };
            if let Some(ref run) = active_run {
                ctx.touch_run_activity(&run.key);
            } else if req.key.is_none() && req.deployment_id.is_none() {
                ctx.touch_all_runs_activity();
            }
            let mark_key = active_run
                .as_ref()
                .map(|r| r.key.clone())
                .unwrap_or_else(|| lookup_key.clone());
            let min_seq_from_mark = if let Some(ref mark_name) = req.since_mark {
                if let Ok(seq) = mark_name.trim().parse::<u64>() {
                    Some(seq)
                } else if req.key.is_some() || req.deployment_id.is_some() {
                    let marks = ctx
                        .observation
                        .list_marks(
                            &mark_key,
                            req.deployment_id.as_deref(),
                            active_run.as_ref().map(|r| r.id.as_str()),
                        )
                        .unwrap_or_default();
                    let found = marks
                        .iter()
                        .rev()
                        .find(|m| m.name == mark_name.trim())
                        .map(|m| m.cursor)
                        .ok_or_else(|| {
                            RuntreeError::new(
                                "MARK_NOT_FOUND",
                                format!("Log mark \"{mark_name}\" not found"),
                                ExitCode::NotFound,
                            )
                            .with_hint("Run `runtree logs marks` to list available checkpoints.")
                        })?;
                    Some(found)
                } else {
                    return Err(RuntreeError::new(
                        "MARK_NOT_FOUND",
                        format!("Log mark \"{mark_name}\" requires a target run"),
                        ExitCode::InvalidArgs,
                    )
                    .with_hint("Pass `--id <run-id>` or run from a checkout with an active run."));
                }
            } else {
                None
            };
            let scope = active_run.as_ref().map(|r| run_traffic_scope(ctx, r));
            let archived_records =
                if active_run.is_none() && (req.key.is_some() || req.deployment_id.is_some()) {
                    ctx.observation
                        .archived_proxy_records(&lookup_key, req.deployment_id.as_deref())
                } else {
                    None
                };
            ctx.proxy
                .query_traffic(
                    &req,
                    scope.as_ref(),
                    archived_records.as_deref(),
                    min_seq_from_mark,
                )
                .map(|resp| RpcResultData::TrafficQuery(Box::new(resp)))
        })(),
        RpcMethod::StreamTraffic(req) => (|| -> RuntreeResult<RpcResultData> {
            if let Some(ref spec) = req.status_spec {
                validate_status_spec(spec)?;
            }
            let lookup_key = req.key.clone().unwrap_or_default();
            let active_run = if req.key.is_some() || req.deployment_id.is_some() {
                find_active_or_pending_run(ctx, &lookup_key, req.deployment_id.as_deref())
            } else {
                None
            };
            if let Some(ref run) = active_run {
                ctx.touch_run_activity(&run.key);
            } else if req.key.is_none() && req.deployment_id.is_none() {
                ctx.touch_all_runs_activity();
            }
            let mark_key = active_run
                .as_ref()
                .map(|r| r.key.clone())
                .unwrap_or_else(|| lookup_key.clone());
            let min_seq_from_mark = if let Some(ref mark_name) = req.since_mark {
                if let Ok(seq) = mark_name.trim().parse::<u64>() {
                    Some(seq)
                } else if req.key.is_some() || req.deployment_id.is_some() {
                    let marks = ctx
                        .observation
                        .list_marks(
                            &mark_key,
                            req.deployment_id.as_deref(),
                            active_run.as_ref().map(|r| r.id.as_str()),
                        )
                        .unwrap_or_default();
                    let found = marks
                        .iter()
                        .rev()
                        .find(|m| m.name == mark_name.trim())
                        .map(|m| m.cursor)
                        .ok_or_else(|| {
                            RuntreeError::new(
                                "MARK_NOT_FOUND",
                                format!("Log mark \"{mark_name}\" not found"),
                                ExitCode::NotFound,
                            )
                            .with_hint("Run `runtree logs marks` to list available checkpoints.")
                        })?;
                    Some(found)
                } else {
                    return Err(RuntreeError::new(
                        "MARK_NOT_FOUND",
                        format!("Log mark \"{mark_name}\" requires a target run"),
                        ExitCode::InvalidArgs,
                    )
                    .with_hint("Pass `--id <run-id>` or run from a checkout with an active run."));
                }
            } else {
                None
            };
            let scope = active_run.as_ref().map(|r| run_traffic_scope(ctx, r));
            let rx = ctx.proxy.subscribe_traffic();
            let init_q = runtree_protocol::TrafficQueryRequest {
                key: req.key.clone(),
                deployment_id: req.deployment_id.clone(),
                service: req.service.clone(),
                status_spec: req.status_spec.clone(),
                errors_only: req.errors_only,
                request_id: req.request_id.clone(),
                trace_id: req.trace_id.clone(),
                after_cursor: req.after_cursor,
                since_mark: None,
                since_ms: req.since_ms,
                include_probes: req.include_probes,
                limit: req.limit,
            };
            let init = ctx
                .proxy
                .query_traffic(&init_q, scope.as_ref(), None, min_seq_from_mark)?;
            *subscribed = false;
            *event_rx = None;
            *log_streams = None;
            *obs_stream = None;
            *traffic_stream = Some(TrafficStreamState {
                _watch_guard: StreamWatchGuard::new(ctx),
                rx,
                scope,
                deployment_id: req.deployment_id,
                service: req.service,
                status_spec: req.status_spec,
                errors_only: req.errors_only,
                request_id: req.request_id,
                trace_id: req.trace_id,
                include_probes: req.include_probes,
                last_seq: init.next_cursor,
            });
            Ok(RpcResultData::TrafficStreamInit {
                records: init.records,
                next_cursor: init.next_cursor,
            })
        })(),
        RpcMethod::SnapshotPane { pane_id } => {
            ctx.pty.snapshot_pane(&pane_id).map(RpcResultData::Snapshot)
        }
        RpcMethod::Subscribe {
            pane_ids,
            include_lifecycle: inc_lc,
            status_only: st_only,
        } => {
            if pane_ids.is_empty() {
                ctx.touch_all_runs_activity();
            } else {
                for pid in &pane_ids {
                    ctx.touch_run_by_pane_id(pid);
                }
            }
            *obs_stream = None;
            *traffic_stream = None;
            *log_streams = None;
            *filter_panes = pane_ids.into_iter().collect();
            *include_lifecycle = inc_lc;
            *status_only = st_only;
            if event_rx.is_none() {
                *event_rx = Some(ctx.events_tx.subscribe());
            }
            *subscribed = true;
            Ok(RpcResultData::Ok)
        }
        RpcMethod::AcquireOpLock { key, op, wait_ms } => ctx
            .locks
            .acquire(conn_id, &key, &op, wait_ms)
            .await
            .map(|()| RpcResultData::Ok),
        RpcMethod::ReleaseOpLock { key } => {
            ctx.locks.release(conn_id, &key);
            Ok(RpcResultData::Ok)
        }
        RpcMethod::EvalEnvCommand {
            cache_key,
            command,
            shell,
            cwd,
            format,
            ttl_ms,
            timeout_ms,
            refresh,
            caller_path,
            caller_env,
            hint,
        } => {
            if !refresh
                && ttl_ms > 0
                && let Some((vars, fetched_at)) = ctx.env_cache.get(&cache_key)
            {
                return write_frame(
                    writer,
                    &ServerFrame::Response(Box::new(RpcResponse {
                        id: req_id,
                        ok: true,
                        result: Some(RpcResultData::EnvCommandResult {
                            vars,
                            cached: true,
                            fetched_at,
                        }),
                        error: None,
                    })),
                )
                .await
                .is_ok();
            }
            match crate::probes::eval_env_command_direct(
                &command,
                shell.as_deref(),
                &cwd,
                format,
                timeout_ms,
                caller_path.as_deref(),
                &caller_env,
                hint.as_deref(),
            )
            .await
            {
                Ok(vars) => {
                    let fetched_at = now_utc_rfc3339();
                    ctx.env_cache
                        .insert(cache_key, vars.clone(), fetched_at.clone(), ttl_ms);
                    Ok(RpcResultData::EnvCommandResult {
                        vars,
                        cached: false,
                        fetched_at,
                    })
                }
                Err(e) => Err(e),
            }
        }
        RpcMethod::Shutdown => {
            ctx.env_cache.clear();
            let _ = ctx.shutdown_tx.send(true);
            Ok(RpcResultData::Ok)
        }
    };

    let send_stream_done =
        matches!(outcome, Ok(RpcResultData::EventStreamInit { .. })) && obs_stream.is_none();
    let resp = match outcome {
        Ok(data) => RpcResponse {
            id: req_id,
            ok: true,
            result: Some(data),
            error: None,
        },
        Err(err) => RpcResponse {
            id: req_id,
            ok: false,
            result: None,
            error: Some(err),
        },
    };

    if write_frame(writer, &ServerFrame::Response(Box::new(resp)))
        .await
        .is_err()
    {
        return false;
    }
    if send_stream_done {
        let done = ServerFrame::Event(RpcPushEvent::PaneStatus {
            pane_id: String::new(),
            running: false,
            pid: None,
            exit_code: None,
        });
        if write_frame(writer, &done).await.is_err() {
            return false;
        }
    }
    true
}

fn validate_run_record_services(run: &runtree_protocol::RunRecord) -> RuntreeResult<()> {
    if !run.scopes.keys().all(|k| run.selections.contains_key(k))
        || !run.origins.keys().all(|k| run.selections.contains_key(k))
    {
        return Err(RuntreeError::new(
            "INVALID_RUN_RECORD",
            "Run record scopes or origins reference services absent from selections",
            ExitCode::InvalidArgs,
        ));
    }
    Ok(())
}

fn check_active_run_limit(
    max: usize,
    run_key: &runtree_protocol::DeploymentKey,
    runs: &BTreeMap<runtree_protocol::DeploymentKey, runtree_protocol::RunRecord>,
    pending: &BTreeMap<runtree_protocol::DeploymentKey, PendingStartEntry>,
) -> RuntreeResult<()> {
    let mut active_by_key: BTreeMap<
        &runtree_protocol::DeploymentKey,
        &runtree_protocol::RunRecord,
    > = BTreeMap::new();
    for (k, r) in runs.iter() {
        if k != run_key {
            active_by_key.insert(k, r);
        }
    }
    for (k, p) in pending.iter() {
        if !p.cancelled && k != run_key {
            active_by_key.entry(k).or_insert(&p.run);
        }
    }
    let active_count = active_by_key.len();
    if active_count >= max {
        let active_runs: Vec<serde_json::Value> = active_by_key
            .values()
            .map(|r| {
                serde_json::json!({
                    "id": r.id,
                    "repoRoot": r.key.repo_root,
                    "worktreeSlug": r.worktree_slug,
                })
            })
            .collect();
        let stop_cmds = active_by_key
            .values()
            .take(3)
            .map(|r| format!("`runtree stop --id {}`", r.id))
            .collect::<Vec<_>>()
            .join(", ");
        let hint = if stop_cmds.is_empty() {
            "Stop an active run with `runtree stop --id <id>` or raise `limits.maxActiveRuns` in `~/.runtree/config.yaml`."
                .to_string()
        } else {
            format!(
                "Stop an active run first (e.g. {stop_cmds}) or raise `limits.maxActiveRuns` in `~/.runtree/config.yaml`."
            )
        };
        return Err(RuntreeError::new(
            "ACTIVE_RUN_LIMIT_REACHED",
            format!("Active run limit reached ({active_count}/{max} active runs)"),
            ExitCode::Conflict,
        )
        .with_detail("maxActiveRuns", serde_json::json!(max))
        .with_detail("activeCount", serde_json::json!(active_count))
        .with_detail("activeRuns", serde_json::json!(active_runs))
        .with_hint(hint));
    }
    Ok(())
}

/// Computes reverse startup waves from the daemon-recorded dependency graph.
fn idle_stop_waves(run: &runtree_protocol::RunRecord) -> Vec<Vec<String>> {
    let mut remaining: BTreeSet<String> = run.origins.keys().cloned().collect();
    let mut waves = Vec::new();
    while !remaining.is_empty() {
        let dependencies: BTreeSet<String> = remaining
            .iter()
            .flat_map(|id| run.dependencies.get(id).into_iter().flatten().cloned())
            .collect();
        let wave: Vec<String> = remaining.difference(&dependencies).cloned().collect();
        if wave.is_empty() {
            waves.push(remaining.into_iter().collect());
            break;
        }
        for id in &wave {
            remaining.remove(id);
        }
        waves.push(wave);
    }
    waves
}

fn latest_run_proxy_activity(
    ctx: &DaemonCtx,
    run: &runtree_protocol::RunRecord,
) -> Option<Instant> {
    let svcs: BTreeSet<String> = run.selections.keys().cloned().collect();
    let scope = run_traffic_scope(ctx, run);
    ctx.proxy.latest_activity_for_scope(&scope, &svcs)
}

async fn run_idle_timeout_check(ctx: &Arc<DaemonCtx>, observed_machine_idle_secs: &AtomicU64) {
    let active_non_starting: Vec<runtree_protocol::RunRecord> = {
        let runs = ctx.runs.lock().unwrap_or_else(|e| e.into_inner());
        runs.values().filter(|r| !r.starting).cloned().collect()
    };
    if active_non_starting.is_empty() {
        return;
    }
    let Ok(Ok(machine)) =
        tokio::task::spawn_blocking(runtree_core::config::load_machine_config).await
    else {
        return;
    };
    observed_machine_idle_secs.store(machine.idle_timeout_secs.unwrap_or(0), Ordering::Relaxed);
    let Some(idle_secs) = machine.idle_timeout_secs else {
        return;
    };
    if ctx.has_active_subscriber() {
        ctx.touch_all_runs_activity();
        return;
    }
    let idle_limit = Duration::from_secs(idle_secs);
    let now_mono = Instant::now();
    for run in active_non_starting {
        let mut last_act = {
            let mut map = ctx
                .run_last_activity
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            *map.entry(run.key.clone()).or_insert(now_mono)
        };
        if let Some(proxy_ts) = latest_run_proxy_activity(ctx, &run)
            && proxy_ts > last_act
        {
            last_act = proxy_ts;
            ctx.run_last_activity
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(run.key.clone(), proxy_ts);
        }
        if now_mono.saturating_duration_since(last_act) < idle_limit {
            continue;
        }
        let claimed = ctx
            .idle_stopping_runs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(run.key.clone());
        if claimed {
            let stop_ctx = Arc::clone(ctx);
            tokio::spawn(async move {
                stop_idle_run(stop_ctx, run, idle_limit).await;
            });
        }
    }
}

/// Gracefully stops an idle run in reverse dependency order, respecting shared-service
/// ref-counts and `beforeStop`/`afterStop` hooks and never stopping external processes.
async fn stop_idle_run(
    ctx: Arc<DaemonCtx>,
    run: runtree_protocol::RunRecord,
    idle_limit: Duration,
) {
    struct IdleStoppingGuard {
        ctx: Arc<DaemonCtx>,
        key: runtree_protocol::DeploymentKey,
    }
    impl Drop for IdleStoppingGuard {
        fn drop(&mut self) {
            self.ctx
                .idle_stopping_runs
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&self.key);
        }
    }
    let _stopping_guard = IdleStoppingGuard {
        ctx: Arc::clone(&ctx),
        key: run.key.clone(),
    };

    let op_conn_id = ctx.next_conn_id.fetch_add(1, Ordering::Relaxed);
    struct IdleLockGuard<'a> {
        locks: &'a OpLockManager,
        conn_id: u64,
    }
    impl Drop for IdleLockGuard<'_> {
        fn drop(&mut self) {
            self.locks.release_all_for_conn(self.conn_id);
        }
    }
    let _lock_guard = IdleLockGuard {
        locks: &ctx.locks,
        conn_id: op_conn_id,
    };

    if ctx
        .locks
        .acquire(op_conn_id, &run.key.lock_key(), "idle-stop", 0)
        .await
        .is_err()
    {
        return;
    }

    if ctx.has_active_subscriber() {
        return;
    }
    let current = {
        let runs = ctx.runs.lock().unwrap_or_else(|e| e.into_inner());
        match runs.get(&run.key) {
            Some(r) if !r.starting => r.clone(),
            _ => return,
        }
    };
    let now_mono = Instant::now();
    let mut last_act = ctx
        .run_last_activity
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&current.key)
        .copied();
    if let Some(proxy_ts) = latest_run_proxy_activity(&ctx, &current)
        && last_act.is_none_or(|prev| proxy_ts > prev)
    {
        last_act = Some(proxy_ts);
        ctx.run_last_activity
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(current.key.clone(), proxy_ts);
    }
    let still_idle = last_act.is_some_and(|t| now_mono.saturating_duration_since(t) >= idle_limit);
    if !still_idle {
        return;
    }

    let has_shared = current
        .scopes
        .values()
        .any(|scope| *scope != ServiceScope::Run);
    if has_shared {
        let shared_lock =
            runtree_protocol::DeploymentKey::shared_operation_lock(&current.key.repo_root);
        if ctx
            .locks
            .acquire(op_conn_id, &shared_lock, "idle-stop", 0)
            .await
            .is_err()
        {
            return;
        }
    }

    let panes = ctx.pty.list_panes();
    for wave in idle_stop_waves(&current) {
        let mut jobs = tokio::task::JoinSet::new();
        for svc_id in wave {
            if current.origins.get(&svc_id).copied() != Some(ServiceOrigin::Runtree) {
                continue;
            }
            let Some(deployment) = current.try_service_key(&svc_id) else {
                continue;
            };
            let scope = current
                .scopes
                .get(&svc_id)
                .copied()
                .unwrap_or(ServiceScope::Run);
            if scope != ServiceScope::Run {
                let repo_root = current.key.repo_root.clone();
                let owner_env = deployment.owner_environment();
                let svc_for_release = svc_id.clone();
                let run_id_for_release = current.id.clone();
                let remaining = tokio::task::spawn_blocking(move || {
                    release_shared_owner(
                        &repo_root,
                        &owner_env,
                        &svc_for_release,
                        &run_id_for_release,
                    )
                })
                .await;
                match remaining {
                    Ok(Ok(owners)) if !owners.is_empty() => continue,
                    Ok(Err(_)) | Err(_) => continue,
                    Ok(Ok(_)) => {}
                }
            }
            let has_owned_pane = panes
                .iter()
                .any(|p| p.service_id == svc_id && p.deployment_key() == deployment);
            if !has_owned_pane {
                continue;
            }
            let pty = Arc::clone(&ctx.pty);
            let req = StopServiceRequest {
                deployment,
                service_id: svc_id,
                force: false,
                skip_hooks: false,
                timeout_override_ms: None,
            };
            jobs.spawn(async move {
                let _ = pty.stop_service(&req).await;
            });
        }
        while jobs.join_next().await.is_some() {}
    }

    ctx.observation.record_lifecycle(
        &current.key,
        None,
        None,
        "stopped".into(),
        None,
        Some("idle-timeout".into()),
    );
    let removed_id = {
        let removed = ctx
            .runs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&current.key);
        if let Some(ref removed_run) = removed {
            ctx.workers
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .forget(&removed_run.id);
        }
        removed.map(|r| r.id)
    };
    ctx.remove_run_activity(&current.key);
    ctx.observation.forget_timeline(&current.key);
    ctx.observation
        .clear_rollback_archive(&current.key, removed_id.as_deref());
    if let Some(run_id) = removed_id {
        if ctx.proxy.clear_default_route_if_run(&run_id) {
            let _ = ctx.events_tx.send(RpcPushEvent::RoutesChanged);
        }
        ctx.notify_state_changed();
        ctx.touch_activity();
        let _ = tokio::task::spawn_blocking(move || {
            if let Ok(dir) = runtree_core::paths::run_scratch_dir(&run_id) {
                runtree_core::paths::remove_scratch_dir_if_exists(&dir);
            }
        })
        .await;
    }
}

async fn handle_wait_settled(
    ctx: &Arc<DaemonCtx>,
    req: runtree_protocol::WaitSettledRequest,
) -> RuntreeResult<runtree_protocol::WaitSettledResponse> {
    const MAX_WAIT_TIMEOUT_MS: u64 = 86_400_000;
    let _watch_guard = StreamWatchGuard::new(ctx);
    let started = Instant::now();
    let clamped_ms = req.timeout_ms.min(MAX_WAIT_TIMEOUT_MS);
    let deadline = started
        .checked_add(Duration::from_millis(clamped_ms))
        .unwrap_or(started);
    let mut settled_rx = ctx
        .workers
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .subscribe_settled();
    let mut state_rx = ctx.state_changed_tx.subscribe();
    let mut touched_activity = false;

    loop {
        let run_opt = {
            let runs = ctx.runs.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(r) = runs.get(&req.key) {
                Some(r.clone())
            } else {
                let pending = ctx.pending_starts.lock().unwrap_or_else(|e| e.into_inner());
                pending
                    .get(&req.key)
                    .filter(|e| !e.cancelled)
                    .map(|e| e.run.clone())
            }
        };
        let Some(run) = run_opt else {
            return Err(RuntreeError::new(
                "RUN_NOT_FOUND",
                format!("No active run found for selection `{}`", req.key.env_name),
                ExitCode::NotFound,
            )
            .with_hint(
                "Start the run first or check active runs with `runtree status --active`.",
            ));
        };
        if !touched_activity {
            ctx.touch_run_activity(&run.key);
            touched_activity = true;
        }

        // 1. Fail fast if any attached watch/scheduled task failed.
        let failed_tasks = ctx
            .workers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .failed_tasks_for_run(&run.id);
        if let Some((task_id, status)) = failed_tasks.into_iter().next() {
            if let Some(failure) = status.failure {
                return Err(*failure);
            }
            return Err(RuntreeError::new(
                "TASK_FAILED",
                format!("Watched task `{task_id}` failed"),
                ExitCode::GeneralError,
            )
            .with_detail("task", task_id.into())
            .with_detail("runId", run.id.into())
            .with_hint(
                "Inspect `runtree status --active --compact --json` and fix the failing task.",
            ));
        }

        // 2. Inspect owned managed runner panes for exits, vanished panes, or health degradation.
        let panes = ctx.pty.list_panes();
        let mut unsettled_services: Vec<String> = Vec::new();
        for (svc_id, origin) in &run.origins {
            if *origin != runtree_protocol::ServiceOrigin::Runtree {
                continue;
            }
            let Some(svc_key) = run.try_service_key(svc_id) else {
                continue;
            };
            let runner = panes.iter().find(|p| {
                p.kind == runtree_protocol::PaneKind::Runner
                    && p.service_id == *svc_id
                    && p.deployment_key() == svc_key
            });
            match runner {
                Some(pane) => {
                    if !pane.running {
                        let excerpt = ctx
                            .pty
                            .recent_logs(&pane.pane_id, 40)
                            .ok()
                            .map(|e| e.recent_logs);
                        let mut err = RuntreeError::new(
                            "SERVICE_EXITED",
                            format!(
                                "Service `{svc_id}` exited while waiting for run `{}` to settle (exit code {:?})",
                                run.id, pane.exit_code
                            ),
                            ExitCode::ServiceExited,
                        )
                        .with_detail("service", svc_id.clone().into())
                        .with_detail("runId", run.id.clone().into())
                        .with_detail("exitCode", serde_json::json!(pane.exit_code))
                        .with_hint(format!(
                            "Inspect logs with `runtree logs {svc_id} --tail 80` and fix the failure."
                        ));
                        if let Some(lines) = excerpt {
                            err = err.with_detail("recentLogs", serde_json::json!(lines));
                        }
                        return Err(err);
                    }
                    if matches!(
                        pane.health,
                        Some(
                            runtree_protocol::ServiceHealthState::Unhealthy
                                | runtree_protocol::ServiceHealthState::Degraded
                        )
                    ) {
                        unsettled_services.push(svc_id.clone());
                    }
                }
                None if !run.starting => {
                    return Err(RuntreeError::new(
                        "SERVICE_EXITED",
                        format!(
                            "Managed runner for service `{svc_id}` is no longer present in run `{}`",
                            run.id
                        ),
                        ExitCode::ServiceExited,
                    )
                    .with_detail("service", svc_id.clone().into())
                    .with_detail("runId", run.id.clone().into())
                    .with_hint(format!(
                        "Inspect status with `runtree status --id {}` or restart `{svc_id}`.",
                        run.id
                    )));
                }
                None => {}
            }
        }

        let (in_flight_tasks, stale_services) = {
            let workers = ctx.workers.lock().unwrap_or_else(|e| e.into_inner());
            (
                workers.in_flight_tasks_for_run(&run.id),
                workers.stale_services_for_run(&run.id),
            )
        };

        if !run.starting && in_flight_tasks.is_empty() && unsettled_services.is_empty() {
            return Ok(runtree_protocol::WaitSettledResponse {
                run_id: run.id,
                settled: true,
                waited_ms: started.elapsed().as_millis() as u64,
                stale: !stale_services.is_empty(),
                stale_services,
                cursor: ctx.observation.current_cursor(),
            });
        }

        let now = Instant::now();
        if now >= deadline {
            return Err(RuntreeError::new(
                "WAIT_TIMEOUT",
                format!(
                    "Timed out after {}ms waiting for run `{}` to settle",
                    req.timeout_ms, run.id
                ),
                ExitCode::ReadyTimeout,
            )
            .with_detail("runId", run.id.into())
            .with_detail("starting", serde_json::json!(run.starting))
            .with_detail("inFlightTasks", serde_json::json!(in_flight_tasks))
            .with_detail("unsettledServices", serde_json::json!(unsettled_services))
            .with_hint(
                "Inspect `runtree status --active --compact --json` or pass a longer `--timeout`.",
            ));
        }

        let remaining = deadline.saturating_duration_since(now);
        let slice = remaining.min(Duration::from_millis(150));
        tokio::select! {
            _ = settled_rx.changed() => {}
            _ = state_rx.changed() => {}
            _ = tokio::time::sleep(slice) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_command_cache_expires_when_wall_clock_jumps_past_ttl() {
        let cache = EnvCommandCache::new();
        let mono_t0 = Instant::now();
        let wall_t0 = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let vars = std::collections::BTreeMap::from([("TOKEN".to_string(), "fresh".to_string())]);
        cache.insert_at(
            "k1".into(),
            vars.clone(),
            "2026-01-01T00:00:00Z".into(),
            60_000,
            mono_t0,
            wall_t0,
        );

        // Before TTL on both clocks -> hit
        let hit = cache.get_at(
            "k1",
            mono_t0 + Duration::from_secs(10),
            wall_t0 + Duration::from_secs(10),
        );
        assert_eq!(hit.map(|(v, _)| v), Some(vars));

        // Simulate VM suspend/resume: monotonic clock barely moved, wall clock jumped 2 hours -> miss
        let miss = cache.get_at(
            "k1",
            mono_t0 + Duration::from_secs(11),
            wall_t0 + Duration::from_secs(7_200),
        );
        assert!(
            miss.is_none(),
            "cache entry must expire when wall clock exceeds TTL even if monotonic clock paused"
        );
    }

    #[test]
    fn idle_stop_waves_stops_dependents_before_dependencies() {
        let mut origins = BTreeMap::new();
        origins.insert("db".into(), runtree_protocol::ServiceOrigin::Runtree);
        origins.insert("api".into(), runtree_protocol::ServiceOrigin::Runtree);
        origins.insert("web".into(), runtree_protocol::ServiceOrigin::Runtree);
        let mut dependencies = BTreeMap::new();
        dependencies.insert("api".into(), vec!["db".into()]);
        dependencies.insert("web".into(), vec!["api".into()]);

        let run = runtree_protocol::RunRecord {
            tasks: BTreeMap::new(),
            stale_services: BTreeMap::new(),
            id: "run-1".into(),
            key: runtree_protocol::DeploymentKey::new(
                "/repo",
                "db=local,api=local,web=local",
                "/repo",
                ServiceScope::Run,
            ),
            worktree_slug: "main".into(),
            selections: BTreeMap::new(),
            scopes: BTreeMap::new(),
            origins,
            dependencies,
            preset: None,
            startup_readiness: BTreeMap::new(),
            verify_observations: BTreeMap::new(),
            verify_configured_count: 0,
            verify_observed_at: None,
            verify_stale_reason: None,
            starting: false,
            cursor: None,
            on_demand_logs: BTreeMap::new(),
        };

        let waves = idle_stop_waves(&run);
        assert_eq!(
            waves,
            vec![
                vec!["web".to_string()],
                vec!["api".to_string()],
                vec!["db".to_string()],
            ]
        );
    }

    fn sample_run(id: &str, repo: &str, wt: &str, slug: &str) -> runtree_protocol::RunRecord {
        runtree_protocol::RunRecord {
            tasks: BTreeMap::new(),
            stale_services: BTreeMap::new(),
            id: id.into(),
            key: runtree_protocol::DeploymentKey::new(repo, "app=local", wt, ServiceScope::Run),
            worktree_slug: slug.into(),
            selections: BTreeMap::from([("app".into(), "local".into())]),
            scopes: BTreeMap::from([("app".into(), ServiceScope::Run)]),
            origins: BTreeMap::from([("app".into(), ServiceOrigin::External)]),
            dependencies: BTreeMap::new(),
            preset: None,
            startup_readiness: BTreeMap::new(),
            verify_observations: BTreeMap::new(),
            verify_configured_count: 0,
            verify_observed_at: None,
            verify_stale_reason: None,
            starting: false,
            cursor: None,
            on_demand_logs: BTreeMap::new(),
        }
    }

    #[test]
    fn active_run_limit_counts_distinct_runs_and_pending_starts_excluding_self() {
        let r1 = sample_run("run-1", "/repo-a", "/repo-a", "main");
        let r2 = sample_run("run-2", "/repo-b", "/repo-b", "feat-1");
        let r3 = sample_run("run-3", "/repo-c", "/repo-c", "feat-2");

        let mut runs = BTreeMap::new();
        runs.insert(r1.key.clone(), r1.clone());
        let mut pending = BTreeMap::new();
        pending.insert(
            r2.key.clone(),
            PendingStartEntry {
                token: 1,
                conn_id: 1,
                run: r2.clone(),
                cancelled: false,
                acquired_shared: Vec::new(),
                launched_services: Vec::new(),
            },
        );

        // Restarting r1 does not count against itself (only r2 is distinct -> 1 < 2).
        check_active_run_limit(2, &r1.key, &runs, &pending).unwrap();

        // Starting r3 hits the limit (r1 + r2 = 2 >= 2).
        let err = check_active_run_limit(2, &r3.key, &runs, &pending).unwrap_err();
        assert_eq!(err.code, "ACTIVE_RUN_LIMIT_REACHED");
        assert_eq!(err.exit_code, ExitCode::Conflict as i32);
        let details = err.details.unwrap();
        assert_eq!(details["maxActiveRuns"], 2);
        assert_eq!(details["activeCount"], 2);
        assert_eq!(details["activeRuns"].as_array().unwrap().len(), 2);
        let hint = err.hint.unwrap();
        assert!(hint.contains("runtree stop --id run-1"));
        assert!(hint.contains("runtree stop --id run-2"));

        // Cancelled pending start does not count against the limit.
        pending.get_mut(&r2.key).unwrap().cancelled = true;
        check_active_run_limit(2, &r3.key, &runs, &pending).unwrap();
    }

    #[tokio::test]
    async fn stop_idle_run_respects_subscribers_and_emits_idle_timeout_observation() {
        let (events_tx, _) = broadcast::channel::<RpcPushEvent>(64);
        let (state_changed_tx, _) = watch::channel(0u64);
        let (shutdown_tx, _) = watch::channel(false);
        let (_teardown_done_tx, teardown_done_rx) = watch::channel(false);
        let observation = Arc::new(ObservationStore::new());
        let proxy = Arc::new(ProxyManager::new().with_observation(Arc::clone(&observation)));
        let pty = Arc::new(
            PtyManager::new(Arc::clone(&proxy), events_tx.clone())
                .with_observation(Arc::clone(&observation)),
        );
        let ctx = Arc::new(DaemonCtx {
            workers: Mutex::default(),
            runs: Mutex::default(),
            pending_starts: Mutex::default(),
            run_last_activity: Mutex::default(),
            idle_stopping_runs: Mutex::default(),
            next_conn_id: Arc::new(AtomicU64::new(1)),
            next_start_token: AtomicU64::new(1),
            version: "test".into(),
            socket_path: PathBuf::from("/tmp/test-idle.sock"),
            socket_fallback: false,
            started_at: now_utc_rfc3339(),
            proxy,
            pty,
            observation: Arc::clone(&observation),
            locks: Arc::new(OpLockManager::new()),
            env_cache: Arc::new(EnvCommandCache::new()),
            events_tx: events_tx.clone(),
            state_changed_tx,
            shutdown_tx,
            teardown_done_rx,
            active_connections: AtomicUsize::new(0),
            active_stream_watchers: AtomicUsize::new(0),
            last_activity: Mutex::new(Instant::now()),
        });

        let run = sample_run("idle-run-1", "/repo-idle", "/repo-idle", "main");
        ctx.runs
            .lock()
            .unwrap()
            .insert(run.key.clone(), run.clone());
        ctx.run_last_activity
            .lock()
            .unwrap()
            .insert(run.key.clone(), Instant::now() - Duration::from_secs(120));

        // 1. With an active subscriber (e.g. TUI), stop_idle_run must NOT stop the run.
        let sub = events_tx.subscribe();
        stop_idle_run(Arc::clone(&ctx), run.clone(), Duration::from_secs(60)).await;
        assert!(
            ctx.runs.lock().unwrap().contains_key(&run.key),
            "run must not be reaped while a subscriber is connected"
        );
        drop(sub);

        // 2. Once subscriber disconnects, stop_idle_run stops/forgets the run and emits stopped(idle-timeout).
        let mut live_rx = observation.subscribe_live();
        stop_idle_run(Arc::clone(&ctx), run.clone(), Duration::from_secs(60)).await;
        assert!(
            !ctx.runs.lock().unwrap().contains_key(&run.key),
            "idle run must be removed from active runs"
        );
        assert!(
            !ctx.run_last_activity.lock().unwrap().contains_key(&run.key),
            "idle run activity entry must be removed"
        );
        let ev = live_rx
            .try_recv()
            .expect("expected stopped lifecycle event");
        match ev.event {
            StoredEvent::Lifecycle(lc) => {
                assert_eq!(lc.event, "stopped");
                assert_eq!(lc.detail.as_deref(), Some("idle-timeout"));
            }
            other => panic!("expected lifecycle event, got {other:?}"),
        }
    }

    fn test_daemon_ctx() -> Arc<DaemonCtx> {
        let (events_tx, _) = broadcast::channel::<RpcPushEvent>(64);
        let (state_changed_tx, _) = watch::channel(0u64);
        let (shutdown_tx, _) = watch::channel(false);
        let (_teardown_done_tx, teardown_done_rx) = watch::channel(false);
        let observation = Arc::new(ObservationStore::new());
        let proxy = Arc::new(ProxyManager::new().with_observation(Arc::clone(&observation)));
        let pty = Arc::new(
            PtyManager::new(Arc::clone(&proxy), events_tx.clone())
                .with_observation(Arc::clone(&observation)),
        );
        Arc::new(DaemonCtx {
            workers: Mutex::default(),
            runs: Mutex::default(),
            pending_starts: Mutex::default(),
            run_last_activity: Mutex::default(),
            idle_stopping_runs: Mutex::default(),
            next_conn_id: Arc::new(AtomicU64::new(1)),
            next_start_token: AtomicU64::new(1),
            version: "test".into(),
            socket_path: PathBuf::from("/tmp/test-daemon-ctx.sock"),
            socket_fallback: false,
            started_at: now_utc_rfc3339(),
            proxy,
            pty,
            observation,
            locks: Arc::new(OpLockManager::new()),
            env_cache: Arc::new(EnvCommandCache::new()),
            events_tx,
            state_changed_tx,
            shutdown_tx,
            teardown_done_rx,
            active_connections: AtomicUsize::new(0),
            active_stream_watchers: AtomicUsize::new(0),
            last_activity: Mutex::new(Instant::now()),
        })
    }

    #[tokio::test]
    async fn run_last_activity_is_cleaned_on_conn_drop_prune_and_missing_wait_settled() {
        let ctx = test_daemon_ctx();
        let active_run = sample_run("run-active", "/repo", "/repo", "main");
        let pending_run = sample_run("run-pending", "/repo", "/repo-wt", "feat");
        let orphan_key = runtree_protocol::DeploymentKey::new(
            "/repo",
            "app=local",
            "/repo-gone",
            ServiceScope::Run,
        );

        ctx.runs
            .lock()
            .unwrap()
            .insert(active_run.key.clone(), active_run.clone());
        ctx.touch_run_activity(&active_run.key);
        ctx.touch_run_activity(&pending_run.key);
        ctx.touch_run_activity(&orphan_key);
        ctx.pending_starts.lock().unwrap().insert(
            pending_run.key.clone(),
            PendingStartEntry {
                token: 1,
                conn_id: 42,
                run: pending_run.clone(),
                cancelled: false,
                acquired_shared: Vec::new(),
                launched_services: Vec::new(),
            },
        );

        // 1. Prune removes entries absent from both `runs` and `pending_starts`.
        ctx.prune_stale_run_activity();
        {
            let act = ctx.run_last_activity.lock().unwrap();
            assert!(act.contains_key(&active_run.key));
            assert!(act.contains_key(&pending_run.key));
            assert!(!act.contains_key(&orphan_key));
        }

        // 2. Dropping the connection holding a pending start removes its `run_last_activity` entry.
        ctx.active_connections.store(1, Ordering::Relaxed);
        {
            let _guard = ActiveConnGuard {
                ctx: Arc::clone(&ctx),
                conn_id: 42,
            };
        }
        assert!(
            !ctx.run_last_activity
                .lock()
                .unwrap()
                .contains_key(&pending_run.key)
        );
        assert!(
            ctx.run_last_activity
                .lock()
                .unwrap()
                .contains_key(&active_run.key)
        );

        // 3. `handle_wait_settled` for a nonexistent run must not insert a leaked activity entry.
        let missing_key = runtree_protocol::DeploymentKey::new(
            "/repo",
            "missing=local",
            "/repo-missing",
            ServiceScope::Run,
        );
        let err = handle_wait_settled(
            &ctx,
            runtree_protocol::WaitSettledRequest {
                key: missing_key.clone(),
                timeout_ms: 100,
            },
        )
        .await
        .unwrap_err();
        assert_eq!(err.code, "RUN_NOT_FOUND");
        assert!(
            !ctx.run_last_activity
                .lock()
                .unwrap()
                .contains_key(&missing_key)
        );
    }

    #[tokio::test]
    async fn stop_idle_run_aborts_on_fresh_proxy_traffic_including_shared_services() {
        let ctx = test_daemon_ctx();
        let mut run = sample_run("idle-traffic-1", "/repo-t", "/repo-t", "main");
        run.selections.insert("api".into(), "shared".into());
        run.scopes.insert("api".into(), ServiceScope::Repository);
        run.origins.insert("api".into(), ServiceOrigin::External);

        ctx.runs
            .lock()
            .unwrap()
            .insert(run.key.clone(), run.clone());
        ctx.run_last_activity
            .lock()
            .unwrap()
            .insert(run.key.clone(), Instant::now() - Duration::from_secs(120));

        // Register a repository-scoped shared route owned by a shared deployment ID.
        let shared_route = runtree_protocol::RouteInfo {
            hostname: "shared.api.localhost".into(),
            public_hostname: None,
            path_prefix: None,
            url: "http://shared.api.localhost".into(),
            target_port: 4123,
            repo_root: "/repo-t".into(),
            worktree_slug: "main".into(),
            env_name: "shared".into(),
            service_id: "api".into(),
            pane_id: Some("pane-shared-api".into()),
            pid: None,
            https: false,
            is_default_fallback: false,
            cookie_domain: None,
            public_cookie_domain: None,
            deployment_id: Some("rt-repo-shared-shared".into()),
        };
        ctx.proxy.register_route(shared_route.clone());

        // Fresh real proxy traffic hits the shared service right before `stop_idle_run` checks idle state.
        ctx.proxy.traffic_store().record(
            "rt_fresh_1".into(),
            "a".repeat(32),
            runtree_protocol::TrafficSource::Traffic,
            "GET".into(),
            "shared.api.localhost".into(),
            "/ping",
            200,
            4,
            Some(&shared_route),
            None,
        );

        stop_idle_run(Arc::clone(&ctx), run.clone(), Duration::from_secs(60)).await;
        assert!(
            ctx.runs.lock().unwrap().contains_key(&run.key),
            "fresh proxy traffic on a shared service must abort stop_idle_run"
        );

        // Also verify `StreamWatchGuard` (held by wait loops) blocks idle reaping.
        ctx.run_last_activity
            .lock()
            .unwrap()
            .insert(run.key.clone(), Instant::now() - Duration::from_secs(120));
        ctx.proxy.clear_traffic();
        {
            let _watch = StreamWatchGuard::new(&ctx);
            stop_idle_run(Arc::clone(&ctx), run.clone(), Duration::from_secs(60)).await;
            assert!(
                ctx.runs.lock().unwrap().contains_key(&run.key),
                "StreamWatchGuard must prevent stop_idle_run from reaping active wait loop"
            );
        }
    }

    #[test]
    fn validate_run_record_rejects_origins_or_scopes_absent_from_selections() {
        let mut run = sample_run("bad-origins", "/repo-o", "/repo-o", "main");
        validate_run_record_services(&run).expect("valid run record should pass");

        run.origins.insert("ghost".into(), ServiceOrigin::External);
        let err = validate_run_record_services(&run).unwrap_err();
        assert_eq!(err.code, "INVALID_RUN_RECORD");

        run.origins.remove("ghost");
        run.scopes.insert("ghost".into(), ServiceScope::Run);
        let err = validate_run_record_services(&run).unwrap_err();
        assert_eq!(err.code, "INVALID_RUN_RECORD");
    }

    #[test]
    fn check_active_run_limit_blocks_new_run_at_cap_but_allows_existing_key() {
        let existing = sample_run("run-1", "/repo-l", "/repo-l", "main");
        let incoming = sample_run("run-2", "/repo-l", "/repo-l-wt", "feat");
        let mut runs = BTreeMap::new();
        runs.insert(existing.key.clone(), existing.clone());
        let pending = BTreeMap::new();

        // Updating an already-active key is allowed even at cap=1.
        check_active_run_limit(1, &existing.key, &runs, &pending)
            .expect("existing run should pass limit check");

        // Adding a distinct new run at cap=1 is rejected with ACTIVE_RUN_LIMIT.
        let err = check_active_run_limit(1, &incoming.key, &runs, &pending).unwrap_err();
        assert_eq!(err.code, "ACTIVE_RUN_LIMIT_REACHED");
    }
}
