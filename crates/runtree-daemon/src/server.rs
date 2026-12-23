use chrono::Utc;
use nix::fcntl::{Flock, FlockArg};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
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
    daemon_meta_path, daemon_socket_path, ensure_secure_dir, runtree_home_dir,
};
use runtree_core::state::{
    load_shared_state, release_all_shared_owners_for_worktree, release_worktree_slot,
    shared_service_key,
};
use runtree_core::worktree_state::{load_worktree_state, remove_worktree_state};
use runtree_protocol::{
    DaemonInfo, ExitCode, RpcMethod, RpcPushEvent, RpcRequest, RpcResponse, RpcResultData,
    RuntreeError, RuntreeResult, ServerFrame, ServiceScope,
};

use crate::proxy::ProxyManager;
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
        let deadline = tokio::time::Instant::now() + Duration::from_millis(wait_ms);
        loop {
            let notified = self.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            let blocker = {
                let mut guard = self.locks.lock().expect("op locks mutex");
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
                let hint = if op == "stop" {
                    "Wait for the in-flight operation to finish, or pass `--force` to stop immediately."
                } else {
                    "Wait for the in-flight operation to finish and re-run."
                };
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
                .with_hint(hint));
            }

            let remaining = deadline.saturating_duration_since(now);
            let _ = tokio::time::timeout(remaining, notified).await;
        }
    }

    pub fn release(&self, conn_id: u64, key: &str) {
        let mut removed = false;
        {
            let mut guard = self.locks.lock().expect("op locks mutex");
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
            let mut guard = self.locks.lock().expect("op locks mutex");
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
    inserted_at: Instant,
}

/// Strictly RAM-only bounded cache for `envCommand:` outputs.
/// Never serialized to disk; automatically purged when the daemon shuts down.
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
        let now = Instant::now();
        let mut guard = self.entries.lock().ok()?;
        if let Some(entry) = guard.get(key) {
            if now < entry.expires_at {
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
        if ttl_ms == 0 {
            return;
        }
        let now = Instant::now();
        let Ok(mut guard) = self.entries.lock() else {
            return;
        };
        guard.retain(|_, v| now < v.expires_at);
        if guard.len() >= MAX_ENV_COMMAND_CACHE_ENTRIES && !guard.contains_key(&key) {
            if let Some(oldest_key) = guard
                .iter()
                .min_by_key(|(_, v)| v.inserted_at)
                .map(|(k, _)| k.clone())
            {
                guard.remove(&oldest_key);
            }
        }
        guard.insert(
            key,
            CachedEnvEntry {
                vars,
                fetched_at,
                expires_at: now + Duration::from_millis(ttl_ms),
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
    next_start_token: AtomicU64,
    version: String,
    socket_path: PathBuf,
    started_at: String,
    proxy: Arc<ProxyManager>,
    pty: Arc<PtyManager>,
    locks: Arc<OpLockManager>,
    env_cache: Arc<EnvCommandCache>,
    events_tx: broadcast::Sender<RpcPushEvent>,
    shutdown_tx: watch::Sender<bool>,
    teardown_done_rx: watch::Receiver<bool>,
    active_connections: AtomicUsize,
    last_activity: Mutex<Instant>,
}

impl DaemonCtx {
    fn touch_activity(&self) {
        if let Ok(mut g) = self.last_activity.lock() {
            *g = Instant::now();
        }
    }
}

struct ActiveConnGuard {
    ctx: Arc<DaemonCtx>,
    conn_id: u64,
}

impl Drop for ActiveConnGuard {
    fn drop(&mut self) {
        self.ctx
            .pending_starts
            .lock()
            .unwrap()
            .retain(|_, entry| entry.conn_id != self.conn_id);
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

fn configured_watchdog_interval(idle_timeout: Duration) -> Duration {
    if let Ok(raw) = std::env::var("RUNTREE_DAEMON_WATCHDOG_MS") {
        if let Ok(ms) = raw.trim().parse::<u64>() {
            return Duration::from_millis(ms.clamp(100, 30_000));
        }
    }
    if !idle_timeout.is_zero() && idle_timeout <= Duration::from_secs(5) {
        Duration::from_millis(500)
    } else {
        Duration::from_secs(5)
    }
}

fn configured_reconcile_interval() -> Duration {
    if let Ok(raw) = std::env::var("RUNTREE_DAEMON_RECONCILE_MS") {
        if let Ok(ms) = raw.trim().parse::<u64>() {
            return Duration::from_millis(ms.clamp(100, 600_000));
        }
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
                    for spid in shared_panes {
                        if pty.stop_and_remove_pane(&spid, false).await.is_ok() {
                            stopped_total += 1;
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
        }
    }

    stopped_total
}

/// Runs the persistent `runtree` background PTY & reverse-proxy daemon on `~/.runtree/daemon.sock`.
pub async fn run_daemon_server(version: String) -> RuntreeResult<()> {
    let home = runtree_home_dir()?;
    ensure_secure_dir(&home)?;

    let sock_path = daemon_socket_path()?;
    if let Some(parent) = sock_path.parent() {
        ensure_secure_dir(parent)?;
    }

    // Acquire a non-blocking exclusive flock before touching `daemon.sock` so concurrent
    // `connect_or_spawn()` races never unlink a live daemon's socket and orphan it.
    let lock_path = sock_path.with_extension("lock");
    let lock_file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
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
    let _ = fs::set_permissions(&lock_path, fs::Permissions::from_mode(0o600));
    let _daemon_flock = match Flock::lock(lock_file, FlockArg::LockExclusiveNonblock) {
        Ok(guard) => guard,
        Err((_, nix::errno::Errno::EWOULDBLOCK)) => {
            // Another daemon already owns this state directory; exit cleanly without disrupting it.
            return Ok(());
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
    };

    runtree_core::state::reset_daemon_owners()?;
    // Remove stale socket file if present (safe now that we exclusively own `daemon.lock`)
    if sock_path.exists() {
        let _ = fs::remove_file(&sock_path);
    }

    let listener = UnixListener::bind(&sock_path).map_err(|e| {
        RuntreeError::new(
            "DAEMON_BIND_FAILED",
            format!("Failed to bind daemon socket {}: {e}", sock_path.display()),
            ExitCode::GeneralError,
        )
    })?;
    let _ = fs::set_permissions(&sock_path, fs::Permissions::from_mode(0o600));
    let bound_sock_id: Option<(u64, u64)> =
        fs::metadata(&sock_path).ok().map(|m| (m.dev(), m.ino()));

    let started_at = Utc::now().to_rfc3339();
    let meta = DaemonMetaFile {
        pid: std::process::id(),
        version: version.clone(),
        socket_path: sock_path.to_string_lossy().to_string(),
        started_at: started_at.clone(),
    };
    let meta_path = daemon_meta_path()?;
    if let Ok(json) = serde_json::to_string_pretty(&meta) {
        let _ = fs::write(&meta_path, json);
        let _ = fs::set_permissions(&meta_path, fs::Permissions::from_mode(0o600));
    }

    let (events_tx, _) = broadcast::channel::<RpcPushEvent>(2048);
    let proxy = Arc::new(ProxyManager::new());
    let (lifecycle_tx, mut lifecycle_rx) = tokio::sync::mpsc::unbounded_channel();
    let pty = Arc::new(
        PtyManager::new(Arc::clone(&proxy), events_tx.clone()).with_lifecycle_tx(lifecycle_tx),
    );
    let locks = Arc::new(OpLockManager::new());
    let env_cache = Arc::new(EnvCommandCache::new());
    let (shutdown_tx, mut shutdown_rx) = watch::channel(false);
    let (teardown_done_tx, teardown_done_rx) = watch::channel(false);
    let next_conn_id = Arc::new(AtomicU64::new(1));

    let ctx = Arc::new(DaemonCtx {
        version,
        socket_path: sock_path.clone(),
        started_at,
        proxy,
        pty,
        locks,
        env_cache,
        runs: Mutex::default(),
        pending_starts: Mutex::default(),
        next_start_token: AtomicU64::new(1),
        workers: Mutex::default(),
        events_tx,
        shutdown_tx: shutdown_tx.clone(),
        teardown_done_rx,
        active_connections: AtomicUsize::new(0),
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
                        let mut runs = ctx.runs.lock().unwrap();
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
                    }
                }
            }
        });
    }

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
    let watchdog_period = configured_watchdog_interval(idle_timeout);
    let reconcile_period = configured_reconcile_interval();
    let mut last_reconcile = Instant::now();
    let reconcile_running = Arc::new(AtomicBool::new(false));
    let mut watchdog_tick = tokio::time::interval(watchdog_period);
    watchdog_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    // Consume the immediate initial tick
    watchdog_tick.tick().await;

    loop {
        tokio::select! {
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    break;
                }
            }
            _ = watchdog_tick.tick() => {
                // Release abandoned pre-launch leases even if no more clients allocate ports.
                ctx.proxy.reconcile_port_leases();
                // 1. Socket-inode liveness watchdog: if our socket file was unlinked or replaced
                // (e.g. TempDir removed or state dir wiped), exit immediately instead of running forever.
                if let Some(expected_id) = bound_sock_id {
                    let still_ours = fs::metadata(&sock_path)
                        .ok()
                        .map(|m| (m.dev(), m.ino()) == expected_id)
                        .unwrap_or(false);
                    if !still_ours {
                        break;
                    }
                }

                // 2. Deleted-worktree reconciler (single-flight, non-blocking):
                // automatically stops orphaned panes & routes when a harness deletes a worktree externally.
                if (ctx.pty.pane_count() > 0 || !ctx.runs.lock().unwrap().is_empty())
                    && last_reconcile.elapsed() >= reconcile_period
                    && !reconcile_running.swap(true, Ordering::SeqCst)
                {
                    last_reconcile = Instant::now();
                    let rec_ctx = Arc::clone(&ctx);
                    let rec_flag = Arc::clone(&reconcile_running);
                    tokio::spawn(async move {
                        let cleaned = reconcile_deleted_worktrees(&rec_ctx.pty, &rec_ctx.locks).await;
                        rec_ctx.runs.lock().unwrap().retain(|key, run| {
                            let missing = key.worktree_path.as_ref().is_some_and(|p| matches!(Path::new(p).try_exists(), Ok(false)));
                            if missing { rec_ctx.workers.lock().unwrap().forget(&run.id); }
                            !missing
                        });
                        if cleaned > 0 {
                            rec_ctx.touch_activity();
                        }
                        rec_flag.store(false, Ordering::SeqCst);
                    });
                }

                // 3. Idle auto-shutdown: exit cleanly when completely idle for `idle_timeout`.
                if !idle_timeout.is_zero()
                    && ctx.pty.pane_count() == 0
                    && ctx.runs.lock().unwrap().is_empty()
                    && ctx.pending_starts.lock().unwrap().is_empty()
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
                        let conn_ctx = Arc::clone(&ctx);
                        let conn_id = next_conn_id.fetch_add(1, Ordering::Relaxed);
                        conn_ctx.active_connections.fetch_add(1, Ordering::Relaxed);
                        conn_ctx.touch_activity();
                        tokio::spawn(async move {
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
    *ctx.workers.lock().unwrap() = Default::default();
    ctx.runs.lock().unwrap().clear();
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

async fn handle_connection(stream: UnixStream, ctx: Arc<DaemonCtx>, conn_id: u64) {
    let _conn_guard = ActiveConnGuard {
        ctx: Arc::clone(&ctx),
        conn_id,
    };
    let (reader_half, mut writer_half) = stream.into_split();
    let mut reader = BufReader::new(reader_half);
    let mut line_buf: Vec<u8> = Vec::new();
    let mut event_rx: Option<broadcast::Receiver<RpcPushEvent>> = None;
    let mut filter_panes: HashSet<String> = HashSet::new();
    let mut include_lifecycle = false;
    let mut status_only = false;
    let mut log_streams = None;
    let mut subscribed = false;
    let mut teardown_rx = ctx.teardown_done_rx.clone();

    loop {
        if subscribed {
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
                                | RpcPushEvent::StartCancelled { .. } => true,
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
            let _ = write_frame(writer, &ServerFrame::Response(resp)).await;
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
            Ok(RpcResultData::Pong(DaemonInfo {
                runs: {
                    let runs = ctx.runs.lock().unwrap();
                    let pending = ctx.pending_starts.lock().unwrap();
                    let workers = ctx.workers.lock().unwrap();
                    let mut combined: BTreeMap<
                        runtree_protocol::DeploymentKey,
                        runtree_protocol::RunRecord,
                    > = BTreeMap::new();
                    for (k, r) in runs.iter() {
                        combined.insert(k.clone(), workers.snapshot(r.clone()));
                    }
                    for (k, entry) in pending.iter() {
                        if !entry.cancelled {
                            combined.insert(k.clone(), entry.run.clone());
                        }
                    }
                    combined.into_values().collect()
                },
                protocol_version: runtree_protocol::PROTOCOL_VERSION,
                pid: std::process::id(),
                version: ctx.version.clone(),
                socket_path: ctx.socket_path.to_string_lossy().to_string(),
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
            if !run.scopes.keys().all(|k| run.selections.contains_key(k)) {
                Err(RuntreeError::new(
                    "INVALID_RUN_RECORD",
                    "Run record scopes reference services absent from selections",
                    ExitCode::InvalidArgs,
                ))
            } else {
                let runs = ctx.runs.lock().unwrap();
                let mut pending = ctx.pending_starts.lock().unwrap();
                if runs.values().any(|r| r.id == run.id && r.key != run.key)
                    || pending
                        .values()
                        .any(|p| !p.cancelled && p.run.id == run.id && p.run.key != run.key)
                {
                    Err(RuntreeError::new(
                        "RUN_ID_CONFLICT",
                        "The run ID is already in use",
                        ExitCode::Conflict,
                    ))
                } else {
                    let token = ctx.next_start_token.fetch_add(1, Ordering::Relaxed);
                    run.starting = true;
                    run.tasks.clear();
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
            }
        }
        RpcMethod::UpdatePendingStart {
            key,
            token,
            mut run,
            acquired_shared,
            launched_services,
        } => {
            let mut pending = ctx.pending_starts.lock().unwrap();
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
            let mut pending = ctx.pending_starts.lock().unwrap();
            if pending.get(&key).is_some_and(|entry| entry.token == token) {
                pending.remove(&key);
            }
            Ok(RpcResultData::Ok)
        }
        RpcMethod::CancelStart { key } => {
            let (resp, notify_token) = {
                let mut pending = ctx.pending_starts.lock().unwrap();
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
            .unwrap()
            .check(&run_id, &subscription, reconcile)
            .map(|_| RpcResultData::Ok),
        RpcMethod::RecordRun {
            mut run,
            subscriptions,
            start_token,
        } => {
            if !run.scopes.keys().all(|k| run.selections.contains_key(k)) {
                Err(RuntreeError::new(
                    "INVALID_RUN_RECORD",
                    "Run record scopes reference services absent from selections",
                    ExitCode::InvalidArgs,
                ))
            } else {
                let mut runs = ctx.runs.lock().unwrap();
                let mut pending = ctx.pending_starts.lock().unwrap();
                if let Some(tok) = start_token
                    && !pending
                        .get(&run.key)
                        .is_some_and(|entry| entry.token == tok && !entry.cancelled)
                {
                    Err(RuntreeError::new(
                        "START_CANCELLED",
                        "Start operation was cancelled",
                        ExitCode::Conflict,
                    ))
                } else if runs.values().any(|r| r.id == run.id && r.key != run.key) {
                    Err(RuntreeError::new(
                        "RUN_ID_CONFLICT",
                        "The run ID is already in use",
                        ExitCode::Conflict,
                    ))
                } else {
                    run.starting = false;
                    run.tasks.clear();
                    ctx.workers
                        .lock()
                        .unwrap()
                        .update(&run, subscriptions)
                        .map(|()| {
                            if start_token.is_some() {
                                pending.remove(&run.key);
                            }
                            runs.insert(run.key.clone(), run);
                            RpcResultData::Ok
                        })
                }
            }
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
            }
            Ok(RpcResultData::Ok)
        }
        RpcMethod::ForgetRun(key) => {
            if let Some(run) = ctx.runs.lock().unwrap().remove(&key) {
                ctx.workers.lock().unwrap().forget(&run.id);
            }
            Ok(RpcResultData::Ok)
        }
        RpcMethod::CheckLaunch(req) => ctx.pty.check_launch(&req).map(|_| RpcResultData::Ok),
        RpcMethod::ListPanes => Ok(RpcResultData::Panes(ctx.pty.list_panes())),
        RpcMethod::ListRoutes => Ok(RpcResultData::Routes(ctx.proxy.list_routes())),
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
        RpcMethod::StartService(s_req) => ctx
            .pty
            .start_service(*s_req)
            .await
            .map(RpcResultData::Started),
        RpcMethod::StopService(stop_req) => ctx
            .pty
            .stop_service(&stop_req)
            .await
            .map(|()| RpcResultData::Ok),
        RpcMethod::CreateSplit(split_req) => {
            ctx.pty.create_split(*split_req).map(RpcResultData::Pane)
        }
        RpcMethod::ClosePane { pane_id } => ctx
            .pty
            .stop_and_remove_pane(&pane_id, false)
            .await
            .map(|()| RpcResultData::Ok),
        RpcMethod::SendInput { pane_id, data_b64 } => ctx
            .pty
            .send_input(&pane_id, &data_b64)
            .map(|()| RpcResultData::Ok),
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
                *event_rx = Some(rx);
                *filter_panes = pane_ids.into_iter().collect();
                *log_streams = Some(streams);
                *include_lifecycle = false;
                *status_only = false;
                *subscribed = true;
                RpcResultData::LogSnapshots(snapshots)
            })
        }
        RpcMethod::SnapshotPane { pane_id } => {
            ctx.pty.snapshot_pane(&pane_id).map(RpcResultData::Snapshot)
        }
        RpcMethod::Subscribe {
            pane_ids,
            include_lifecycle: inc_lc,
            status_only: st_only,
        } => {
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
            if !refresh && ttl_ms > 0 {
                if let Some((vars, fetched_at)) = ctx.env_cache.get(&cache_key) {
                    return write_frame(
                        writer,
                        &ServerFrame::Response(RpcResponse {
                            id: req_id,
                            ok: true,
                            result: Some(RpcResultData::EnvCommandResult {
                                vars,
                                cached: true,
                                fetched_at,
                            }),
                            error: None,
                        }),
                    )
                    .await
                    .is_ok();
                }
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
                    let fetched_at = Utc::now().to_rfc3339();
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

    write_frame(writer, &ServerFrame::Response(resp))
        .await
        .is_ok()
}
