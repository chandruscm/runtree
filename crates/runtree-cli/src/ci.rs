//! Atomic ephemeral CI engine (`runtree ci` / `runtree start --ephemeral --exec`).
//!
//! Runs a complete hermetic lifecycle in a short temporary state directory with its
//! own private daemon, bounded startup + verification + optional command execution,
//! pre-teardown redacted diagnostics, signal-budgeted teardown, and CI reports
//! (JUnit XML + Markdown summary).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs::{self, DirBuilder};
use std::io::IsTerminal as _;
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, PermissionsExt as _};
use std::os::unix::process::ExitStatusExt as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::process::Command;
use tokio::signal::unix::{Signal, SignalKind, signal};

use runtree_core::config::load_config;
use runtree_core::resolver::{ResolveOptions, resolve_deployment, resolve_exec_target};
use runtree_core::worktrees::{
    HydrateOptions, discover_repo_context, hydrate_worktree, register_worktree_metadata,
    resolve_worktree,
};
use runtree_daemon::client::DaemonClient;
use runtree_daemon::live::resolve_service_context_with_options_and_reuse;
use runtree_daemon::orchestrator::{
    StartDeploymentResult, StartOptions, StopOptions, preflight_start_fixed_ports,
    prepare_with_progress, record_verify_results, start_deployment,
};
use runtree_daemon::probes::{VerifyCheckResult, run_verify_checks};
use runtree_daemon::stop::stop_selection_bounded;
use runtree_daemon::subreaper::{
    pid_is_alive, signal_pid_kill, signal_process_group_kill, signal_process_group_term,
};
use runtree_protocol::{
    ConfirmMode, DeploymentKey, ExitCode, LogQueryRequest, ProxyStatusCounts, ResolvedDeployment,
    ResolvedExec, RuntreeError, RuntreeResult, SensitiveValues, ServiceScope, StopServiceRequest,
    TrafficQueryRequest, TrafficRecord,
};

use crate::cli_args::MAX_TIMEOUT_MS;
use crate::lifecycle::{
    ConfirmationDecision, enforce_confirmation_policy, prompt_cli_confirmation,
};
use crate::output::{
    self, format_observation_event_plain_lines, print_json_status, should_emit_json,
    stderr_progress_sink,
};

pub(crate) const DEFAULT_CI_TIMEOUT_MS: u64 = 5 * 60 * 1_000;
pub(crate) const DEFAULT_SHUTDOWN_TIMEOUT_MS: u64 = 6_000;
const MAX_EXEC_CAPTURE_BYTES: usize = 256 * 1024;
const MAX_SHORT_XDG_DIR_LEN: usize = 24;
const MAX_EPHEMERAL_STATE_DIR_LEN: usize = 45;

/// Controls when `--diagnostics-dir` artifacts are collected before teardown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum DiagnosticsOn {
    /// Collect logs, traffic errors, and summary only when the CI run fails.
    #[default]
    Failure,
    /// Collect logs, traffic errors, and summary on both passing and failing runs.
    Always,
}

/// Typed options consumed by [`run_ephemeral_ci`].
#[derive(Debug, Clone)]
pub(crate) struct EphemeralCiOptions {
    pub config_path: Option<PathBuf>,
    pub worktree: Option<String>,
    pub preset: Option<String>,
    pub explicit_selections: Vec<String>,
    pub service: Option<String>,
    pub command: Vec<String>,
    pub timeout_ms: u64,
    pub shutdown_timeout_ms: u64,
    pub no_verify: bool,
    pub no_setup: bool,
    pub no_tls: bool,
    pub no_external_reuse: bool,
    pub yes: bool,
    pub non_interactive: bool,
    pub json_mode: bool,
    pub compact: bool,
    pub quiet: bool,
    pub junit_path: Option<PathBuf>,
    pub summary_markdown_path: Option<PathBuf>,
    pub diagnostics_dir: Option<PathBuf>,
    pub diagnostics_on: DiagnosticsOn,
    pub passthrough_env: Vec<String>,
    pub proxy: bool,
}

impl Default for EphemeralCiOptions {
    fn default() -> Self {
        Self {
            config_path: None,
            worktree: None,
            preset: None,
            explicit_selections: Vec::new(),
            service: None,
            command: Vec::new(),
            timeout_ms: DEFAULT_CI_TIMEOUT_MS,
            shutdown_timeout_ms: DEFAULT_SHUTDOWN_TIMEOUT_MS,
            no_verify: false,
            no_setup: false,
            no_tls: false,
            no_external_reuse: false,
            yes: false,
            non_interactive: false,
            json_mode: false,
            compact: false,
            quiet: false,
            junit_path: None,
            summary_markdown_path: None,
            diagnostics_dir: None,
            diagnostics_on: DiagnosticsOn::Failure,
            passthrough_env: Vec::new(),
            proxy: false,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ServiceStartupOutcome {
    service: String,
    ok: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    aborted: bool,
    action: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    port: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pid: Option<u32>,
    duration_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ExecOutcome {
    ran: bool,
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    service: Option<String>,
    command: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    exit_code: Option<i32>,
    duration_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    stdout: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stderr: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    timed_out: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    signal: Option<i32>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct FailingRequestSummary {
    request_id: String,
    method: String,
    host: String,
    path: String,
    status: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    service: Option<String>,
    ttfb_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct CiReport {
    run_id: String,
    project: String,
    worktree: String,
    selection: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    preset: Option<String>,
    exit_code: i32,
    duration_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    interrupted_by_signal: Option<i32>,
    timed_out: bool,
    startup_ok: bool,
    startup_duration_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    startup_error: Option<String>,
    services: Vec<ServiceStartupOutcome>,
    verify_ok: bool,
    verify_skipped: bool,
    verify_duration_ms: u64,
    verify_checks: Vec<VerifyCheckResult>,
    #[serde(skip_serializing_if = "Option::is_none")]
    exec: Option<ExecOutcome>,
    failing_requests: Vec<FailingRequestSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    junit_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    summary_markdown_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    diagnostics_dir: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ExitCodeInputs {
    interrupted_signal: Option<i32>,
    startup_error_exit_code: Option<i32>,
    startup_timed_out: bool,
    verify_failed: bool,
    verify_timed_out: bool,
    exec_ran: bool,
    exec_exit_code: Option<i32>,
    exec_timed_out: bool,
    exec_spawn_failed: bool,
}

/// Maps ephemeral CI lifecycle outcomes to the CLI process exit code.
fn compute_ci_exit_code(inputs: ExitCodeInputs) -> i32 {
    if let Some(sig) = inputs.interrupted_signal {
        return 128 + sig;
    }
    if inputs.startup_timed_out {
        return ExitCode::ReadyTimeout.as_i32();
    }
    if let Some(code) = inputs.startup_error_exit_code {
        return code;
    }
    if inputs.verify_timed_out || inputs.verify_failed {
        return ExitCode::ReadyTimeout.as_i32();
    }
    if inputs.exec_ran {
        if inputs.exec_timed_out {
            return ExitCode::ReadyTimeout.as_i32();
        }
        if inputs.exec_spawn_failed {
            return ExitCode::GeneralError.as_i32();
        }
        return inputs
            .exec_exit_code
            .unwrap_or_else(|| ExitCode::GeneralError.as_i32());
    }
    ExitCode::Ok.as_i32()
}

/// RAII guard for a short `0o700` ephemeral state directory (`rt-eph-<rand>`).
pub(crate) struct EphemeralStateDir {
    path: PathBuf,
}

static EPHEMERAL_DIR_COUNTER: AtomicU64 = AtomicU64::new(0);

impl EphemeralStateDir {
    pub(crate) fn create() -> RuntreeResult<Self> {
        let xdg = std::env::var_os("XDG_RUNTIME_DIR")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from);
        let base = select_short_temp_base_dir(xdg.as_deref());
        match Self::create_in(&base) {
            Ok(dir) => Ok(dir),
            Err(_) if base != Path::new("/tmp") => Self::create_in(Path::new("/tmp")),
            Err(err) => Err(err),
        }
    }

    fn create_in(base: &Path) -> RuntreeResult<Self> {
        let pid = std::process::id() as u64;
        for attempt in 0..64u64 {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos() as u64)
                .unwrap_or(0);
            let seq = EPHEMERAL_DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
            // SplitMix64 avalanche for short 8-hex collision-resistant suffix.
            let mut z = nanos
                .wrapping_add(pid.wrapping_mul(0x9E37_79B9_7F4A_7C15))
                .wrapping_add(seq.wrapping_mul(0xBF58_476D_1CE4_E5B9))
                .wrapping_add(attempt);
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            let suffix = (z ^ (z >> 31)) as u32;
            let candidate = base.join(format!("rt-eph-{suffix:08x}"));
            if candidate.as_os_str().len() >= MAX_EPHEMERAL_STATE_DIR_LEN {
                return Err(RuntreeError::new(
                    "EPHEMERAL_STATE_DIR_TOO_LONG",
                    format!(
                        "Ephemeral state directory path exceeds {} bytes: {}",
                        MAX_EPHEMERAL_STATE_DIR_LEN,
                        candidate.display()
                    ),
                    ExitCode::GeneralError,
                ));
            }
            match DirBuilder::new().mode(0o700).create(&candidate) {
                Ok(()) => {
                    let _ = fs::set_permissions(&candidate, fs::Permissions::from_mode(0o700));
                    return Ok(Self { path: candidate });
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => {
                    return Err(RuntreeError::new(
                        "EPHEMERAL_STATE_DIR_FAILED",
                        format!(
                            "Failed creating ephemeral state directory {}: {e}",
                            candidate.display()
                        ),
                        ExitCode::GeneralError,
                    )
                    .with_hint("Ensure `/tmp` or `XDG_RUNTIME_DIR` is writable."));
                }
            }
        }
        Err(RuntreeError::new(
            "EPHEMERAL_STATE_DIR_FAILED",
            "Unable to allocate unique ephemeral state directory after 64 attempts",
            ExitCode::GeneralError,
        ))
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for EphemeralStateDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Chooses a short writable base directory for `rt-eph-<rand>` so the Unix domain socket
/// path stays well under macOS's 104-byte `SUN_LEN` limit.
fn select_short_temp_base_dir(xdg_runtime_dir: Option<&Path>) -> PathBuf {
    if let Some(xdg) = xdg_runtime_dir
        && xdg.is_absolute()
        && xdg.as_os_str().len() <= MAX_SHORT_XDG_DIR_LEN
        && !runtree_core::paths::is_wsl_drvfs_path(xdg)
        && runtree_core::paths::is_owned_non_symlink_dir(xdg)
        && let Ok(meta) = fs::symlink_metadata(xdg)
        && (meta.mode() & 0o022) == 0
        && is_writable_dir(xdg, meta.mode())
    {
        return xdg.to_path_buf();
    }
    PathBuf::from("/tmp")
}

fn is_writable_dir(dir: &Path, mode: u32) -> bool {
    // Check basic write/exec bits and verify with a non-mutating metadata lookup.
    // Final writeability is enforced by `DirBuilder::create` with fallback to `/tmp`.
    if (mode & 0o300) != 0o300 {
        return false;
    }
    fs::read_dir(dir).is_ok()
}

/// Evaluates `confirm` protection against the active machine `ConfirmMode`.
fn check_confirm_policy(
    env_key: &str,
    protected: &[String],
    confirm_mode: ConfirmMode,
    source: Option<&str>,
    yes: bool,
    is_tty: bool,
) -> RuntreeResult<ConfirmationDecision> {
    if protected.is_empty() {
        return Ok(ConfirmationDecision::Proceed);
    }
    enforce_confirmation_policy(
        confirm_mode,
        source,
        yes,
        is_tty,
        &format!("Selection \"{env_key}\""),
        protected,
        "If authorized, re-run with `--yes`.",
    )
}

struct EphemeralDaemon {
    child: tokio::process::Child,
    pid: Option<u32>,
}

impl EphemeralDaemon {
    async fn spawn(state_dir: &Path) -> RuntreeResult<Self> {
        let exe = std::env::current_exe().map_err(|e| {
            RuntreeError::new(
                "EXE_NOT_FOUND",
                format!("Failed locating current runtree binary: {e}"),
                ExitCode::GeneralError,
            )
        })?;

        let mut cmd = Command::new(exe);
        cmd.env_clear();
        for key in [
            "HOME",
            "PATH",
            "SHELL",
            "TMPDIR",
            "LANG",
            "SSL_CERT_FILE",
            "XDG_RUNTIME_DIR",
            "WSL_DISTRO_NAME",
            "WSL_INTEROP",
            "RUNTREE_DAEMON_TELEMETRY_MS",
        ] {
            if let Some(value) = std::env::var_os(key) {
                cmd.env(key, value);
            }
        }
        cmd.env("RUNTREE_HOME", state_dir);
        cmd.env("RUNTREE_SUBREAPER", "1");
        cmd.env("RUNTREE_DAEMON_IDLE_TIMEOUT_SECS", "0");
        cmd.arg("__daemon")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .kill_on_drop(true);

        let mut child = cmd.spawn().map_err(|e| {
            RuntreeError::new(
                "DAEMON_SPAWN_FAILED",
                format!("Failed spawning ephemeral runtree daemon: {e}"),
                ExitCode::GeneralError,
            )
        })?;
        let pid = child.id();

        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while tokio::time::Instant::now() < deadline {
            if let Ok(Some(status)) = child.try_wait() {
                return Err(RuntreeError::new(
                    "DAEMON_START_FAILED",
                    format!("Ephemeral runtree daemon exited early with status {status}"),
                    ExitCode::GeneralError,
                ));
            }
            if let Ok(Some(mut client)) = DaemonClient::try_connect().await
                && client.ping().await.is_ok()
            {
                return Ok(Self { child, pid });
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }

        if let Some(p) = pid {
            signal_process_group_kill(p);
            signal_pid_kill(p);
        }
        let _ = child.kill().await;
        let _ = child.wait().await;
        Err(RuntreeError::new(
            "DAEMON_START_TIMEOUT",
            format!(
                "Timed out waiting for ephemeral runtree daemon in {}",
                state_dir.display()
            ),
            ExitCode::GeneralError,
        ))
    }

    async fn shutdown(mut self, deadline: tokio::time::Instant) {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining >= Duration::from_millis(50) {
            let connect_budget = remaining.min(Duration::from_millis(200));
            if let Ok(Ok(Some(mut client))) =
                tokio::time::timeout(connect_budget, DaemonClient::try_connect()).await
            {
                let rpc_budget = deadline.saturating_duration_since(tokio::time::Instant::now());
                if !rpc_budget.is_zero() {
                    let _ = tokio::time::timeout(rpc_budget, client.shutdown()).await;
                }
            }
        }

        let wait_budget = deadline.saturating_duration_since(tokio::time::Instant::now());
        let exited = if wait_budget.is_zero() {
            matches!(self.child.try_wait(), Ok(Some(_)))
        } else {
            matches!(
                tokio::time::timeout(wait_budget, self.child.wait()).await,
                Ok(Ok(_))
            )
        };
        if !exited {
            if let Some(pid) = self.pid
                && pid_is_alive(pid)
            {
                signal_process_group_kill(pid);
                signal_pid_kill(pid);
            }
            let _ = self.child.kill().await;
            let _ = tokio::time::timeout(Duration::from_millis(150), self.child.wait()).await;
        }
    }
}

struct SignalWatcher {
    sigint: Option<Signal>,
    sigterm: Option<Signal>,
}

impl SignalWatcher {
    fn new() -> Self {
        Self {
            sigint: signal(SignalKind::interrupt()).ok(),
            sigterm: signal(SignalKind::terminate()).ok(),
        }
    }

    /// Waits for `SIGINT` (returns `2`) or `SIGTERM` (returns `15`).
    async fn recv_signal(&mut self) -> i32 {
        let int_fut = async {
            match self.sigint.as_mut() {
                Some(s) => {
                    s.recv().await;
                    2
                }
                None => std::future::pending::<i32>().await,
            }
        };
        let term_fut = async {
            match self.sigterm.as_mut() {
                Some(s) => {
                    s.recv().await;
                    15
                }
                None => std::future::pending::<i32>().await,
            }
        };
        tokio::select! {
            sig = int_fut => sig,
            sig = term_fut => sig,
        }
    }
}

fn bounded_deadline_from_ms(ms: u64, fallback_ms: u64) -> tokio::time::Instant {
    let clamped = ms.min(MAX_TIMEOUT_MS);
    tokio::time::Instant::now()
        .checked_add(Duration::from_millis(clamped))
        .unwrap_or_else(|| tokio::time::Instant::now() + Duration::from_millis(fallback_ms))
}

async fn refresh_sensitive_best_effort(
    config: &runtree_protocol::RuntreeConfig,
    repo_root: &str,
    wt: &runtree_protocol::WorktreeInfo,
    env_key: &str,
    opts: &EphemeralCiOptions,
    sensitive: &mut SensitiveValues,
) {
    let refresh_opts = ResolveOptions {
        env_passthrough: opts.passthrough_env.clone(),
        proxy_override: opts.proxy.then_some(true),
        tls_override: opts.no_tls.then_some(false),
        allow_missing_required_env: true,
        ..Default::default()
    };
    if let Ok(Ok(dep)) = tokio::time::timeout(
        Duration::from_millis(400),
        resolve_service_context_with_options_and_reuse(
            config,
            repo_root,
            wt,
            env_key,
            refresh_opts.clone(),
            !opts.no_external_reuse,
        ),
    )
    .await
    {
        *sensitive = sensitive.merge(&dep.sensitive);
        return;
    }
    if let Ok(dep) = resolve_deployment(config, wt, env_key, repo_root, &refresh_opts) {
        *sensitive = sensitive.merge(&dep.sensitive);
    }
}

async fn force_stop_surviving_panes(deadline: tokio::time::Instant) {
    let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
    if remaining < Duration::from_millis(40) {
        return;
    }
    let connect_budget = remaining.min(Duration::from_millis(200));
    let Ok(Ok(Some(mut client))) =
        tokio::time::timeout(connect_budget, DaemonClient::try_connect()).await
    else {
        return;
    };
    let list_budget = deadline
        .saturating_duration_since(tokio::time::Instant::now())
        .min(Duration::from_millis(250));
    if list_budget.is_zero() {
        return;
    }
    let Ok(Ok(panes)) = tokio::time::timeout(list_budget, client.list_panes()).await else {
        return;
    };
    let mut seen = BTreeSet::new();
    for pane in panes {
        if !pane.running {
            continue;
        }
        let deployment = DeploymentKey::new(
            &pane.repo_root,
            &pane.env_name,
            &pane.worktree_path,
            pane.scope,
        );
        let dedup_key = (
            deployment.repo_root.clone(),
            deployment.worktree_path.clone(),
            deployment.env_name.clone(),
            pane.service_id.clone(),
        );
        if !seen.insert(dedup_key) {
            continue;
        }
        let rem = deadline.saturating_duration_since(tokio::time::Instant::now());
        if rem.is_zero() {
            break;
        }
        let rem_ms = (rem.as_millis() as u64).max(1);
        let _ = tokio::time::timeout(
            rem,
            client.stop_service(StopServiceRequest {
                deployment,
                service_id: pane.service_id,
                force: true,
                skip_hooks: true,
                timeout_override_ms: Some(rem_ms),
            }),
        )
        .await;
    }
}

/// Runs the complete atomic ephemeral CI lifecycle:
/// hermetic state dir (pre-installed before Tokio starts) -> config/confirm ->
/// startup + verify -> optional exec -> pre-teardown redacted diagnostics ->
/// signal-budgeted teardown -> JUnit/Markdown/JSON output.
pub(crate) async fn run_ephemeral_ci(
    opts: EphemeralCiOptions,
    state_dir: EphemeralStateDir,
) -> RuntreeResult<i32> {
    Box::pin(run_ephemeral_ci_inner(opts, state_dir)).await
}

async fn run_ephemeral_ci_inner(
    opts: EphemeralCiOptions,
    state_dir: EphemeralStateDir,
) -> RuntreeResult<i32> {
    let run_started = Instant::now();
    let effective_json = should_emit_json(opts.json_mode);
    let timeout_ms = if opts.timeout_ms == 0 {
        DEFAULT_CI_TIMEOUT_MS
    } else {
        opts.timeout_ms.min(MAX_TIMEOUT_MS)
    };
    let shutdown_timeout_ms = if opts.shutdown_timeout_ms == 0 {
        DEFAULT_SHUTDOWN_TIMEOUT_MS
    } else {
        opts.shutdown_timeout_ms.min(MAX_TIMEOUT_MS)
    };

    if opts.preset.is_some() && !opts.explicit_selections.is_empty() {
        return Err(RuntreeError::new(
            "SELECTION_CONFLICT",
            "Cannot combine `--preset` with explicit `service=environment` selections",
            ExitCode::InvalidArgs,
        )
        .with_hint("Specify either `--preset <name>` or explicit `service=environment` pairs."));
    }

    // Step 2: Config discovery, selection composition, and confirm policy enforcement.
    let cwd = std::env::current_dir()
        .map_err(|e| RuntreeError::new("CWD_ERROR", e.to_string(), ExitCode::GeneralError))?;
    let ctx = discover_repo_context(&cwd)?;
    let wt = resolve_worktree(&ctx, opts.worktree.as_deref())?;
    let wt_path = PathBuf::from(&wt.path);
    let repo_root = PathBuf::from(&ctx.repo_root);
    let loaded = load_config(&wt_path, &repo_root, opts.config_path.as_deref())?;
    let catalog = runtree_core::composition::catalog(&loaded.config);
    let request = crate::target::composition_request(
        &catalog,
        opts.preset.as_deref(),
        Vec::new(),
        opts.explicit_selections.clone(),
    )?;
    let plan = catalog.compose(&request)?;
    let env_key = plan.key();

    if let Some(ref svc_id) = opts.service
        && !plan.selections.contains_key(svc_id)
    {
        let available: Vec<&str> = plan.selections.keys().map(String::as_str).collect();
        return Err(RuntreeError::new(
            "SERVICE_NOT_FOUND",
            format!("Service `{svc_id}` is not part of selection \"{env_key}\""),
            ExitCode::NotFound,
        )
        .with_hint(format!("Available services: {}", available.join(", "))));
    }

    let confirm_mode = loaded.machine.confirm_mode;
    let confirm_source = loaded.machine.confirm_mode_source.as_deref();
    let is_tty = !opts.non_interactive
        && std::io::stdin().is_terminal()
        && std::io::stdout().is_terminal()
        && !effective_json;
    match check_confirm_policy(
        &env_key,
        &plan.protected,
        confirm_mode,
        confirm_source,
        opts.yes,
        is_tty,
    )? {
        ConfirmationDecision::Proceed => {}
        ConfirmationDecision::PromptInteractive => {
            prompt_cli_confirmation(
                &format!("Start protected selection \"{env_key}\"?"),
                "Confirm selection",
                &plan.protected,
                &format!("Selection \"{env_key}\""),
            )?;
        }
    }

    // Build an initial fallback `SensitiveValues` so even early startup failures scrub secrets.
    let mut sensitive = resolve_deployment(
        &loaded.config,
        &wt,
        &env_key,
        &ctx.repo_root,
        &ResolveOptions {
            proxy_override: opts.proxy.then_some(true),
            tls_override: opts.no_tls.then_some(false),
            allow_missing_required_env: true,
            env_passthrough: opts.passthrough_env.clone(),
            ..Default::default()
        },
    )
    .map(|d| d.sensitive)
    .unwrap_or_default();

    let run_id = runtree_core::composition::run_id(&ctx.repo_root, &wt.path, &env_key);
    let run_key = DeploymentKey::new(&ctx.repo_root, &env_key, &wt.path, ServiceScope::Run);
    let mut signals = SignalWatcher::new();
    let global_deadline = bounded_deadline_from_ms(timeout_ms, DEFAULT_CI_TIMEOUT_MS);

    // Spawn private ephemeral daemon with `RUNTREE_SUBREAPER=1` in its own process group.
    let daemon = EphemeralDaemon::spawn(state_dir.path()).await?;

    let mut interrupted_signal: Option<i32> = None;
    let mut startup_ok = false;
    let mut startup_timed_out = false;
    let mut startup_error: Option<RuntreeError> = None;
    let mut startup_result: Option<StartDeploymentResult> = None;
    let mut resolved_dep: Option<ResolvedDeployment> = None;
    let mut service_outcomes: Vec<ServiceStartupOutcome> = Vec::new();
    let mut verify_results: Vec<VerifyCheckResult> = Vec::new();
    let mut verify_ok = true;
    let mut verify_skipped = opts.no_verify;
    let mut verify_timed_out = false;
    let mut verify_duration_ms = 0u64;
    let mut exec_outcome: Option<ExecOutcome> = None;

    // Step 3a: Optional worktree hydration + prepare + service startup under global timeout.
    let startup_started = Instant::now();
    let progress = stderr_progress_sink(!effective_json && !opts.quiet);

    if !opts.no_setup && loaded.config.worktree.auto_hydrate {
        let h_ctx = ctx.clone();
        let h_cfg = loaded.config.clone();
        let h_path = loaded.config_path.clone();
        let h_wt = wt.clone();
        let h_progress = progress.clone();
        let mut hydrate_handle = tokio::task::spawn_blocking(move || {
            hydrate_worktree(
                &h_ctx,
                &h_cfg,
                Some(h_path.as_path()),
                &h_wt,
                &HydrateOptions {
                    force: false,
                    only: None,
                    dry_run: false,
                    progress: h_progress,
                    allow_main: false,
                    from_example: false,
                },
            )
        });
        tokio::select! {
            sig = signals.recv_signal() => {
                interrupted_signal = Some(sig);
            }
            _ = tokio::time::sleep_until(global_deadline) => {
                startup_timed_out = true;
            }
            res = &mut hydrate_handle => {
                match res {
                    Ok(Ok(_)) => {}
                    Ok(Err(err)) => {
                        startup_error = Some(sensitive.redact_error(err));
                    }
                    Err(e) => {
                        startup_error = Some(RuntreeError::new(
                            "WORKTREE_SETUP_FAILED",
                            format!("Worktree setup task failed: {e}"),
                            ExitCode::GeneralError,
                        ));
                    }
                }
            }
        }
    } else if !wt.is_main {
        let r_ctx = ctx.clone();
        let r_cfg = loaded.config.clone();
        let r_path = loaded.config_path.clone();
        let r_wt = wt.clone();
        let mut reg_handle = tokio::task::spawn_blocking(move || {
            register_worktree_metadata(&r_ctx, &r_cfg, Some(r_path.as_path()), &r_wt);
        });
        tokio::select! {
            sig = signals.recv_signal() => {
                interrupted_signal = Some(sig);
            }
            _ = tokio::time::sleep_until(global_deadline) => {
                startup_timed_out = true;
            }
            _ = &mut reg_handle => {}
        }
    }

    if startup_error.is_none() && interrupted_signal.is_none() && !startup_timed_out {
        let start_opts = StartOptions {
            wait_ready: true,
            run_tasks: true,
            // Run verify explicitly in Step 3b so we capture full per-check timings
            // and pre-teardown diagnostics regardless of verify outcome.
            run_verify: false,
            no_reuse: opts.no_external_reuse,
            proxy_override: opts.proxy.then_some(true),
            tls_override: opts.no_tls.then_some(false),
            preset: plan.preset.clone(),
            env_passthrough: opts.passthrough_env.clone(),
            progress: progress.clone(),
            refresh_env: false,
        };

        let start_future = async {
            preflight_start_fixed_ports(&ctx, &loaded.config, &wt, &plan, opts.no_external_reuse)
                .await?;
            let prepared =
                prepare_with_progress(&ctx, &loaded.config, &wt, &plan, true, |id, status| {
                    if !effective_json && !opts.quiet && matches!(status, "checking" | "running") {
                        output::err_outln!("  {status} task {id}");
                    }
                })
                .await?;
            start_deployment(&ctx, &loaded.config, prepared, &wt, &env_key, &start_opts).await
        };

        tokio::select! {
            sig = signals.recv_signal() => {
                interrupted_signal = Some(sig);
            }
            _ = tokio::time::sleep_until(global_deadline) => {
                startup_timed_out = true;
            }
            res = Box::pin(start_future) => {
                match res {
                    Ok(res) => {
                        startup_ok = true;
                        startup_result = Some(res);
                    }
                    Err(err) => {
                        startup_error = Some(err);
                    }
                }
            }
        }
    }

    // Resolve live deployment context (captures live allocated ports + full `SensitiveValues`).
    if startup_ok && interrupted_signal.is_none() {
        let live_opts = ResolveOptions {
            env_passthrough: opts.passthrough_env.clone(),
            proxy_override: opts.proxy.then_some(true),
            tls_override: opts.no_tls.then_some(false),
            ..Default::default()
        };
        match resolve_service_context_with_options_and_reuse(
            &loaded.config,
            &ctx.repo_root,
            &wt,
            &env_key,
            live_opts,
            !opts.no_external_reuse,
        )
        .await
        {
            Ok(dep) => {
                sensitive = sensitive.merge(&dep.sensitive);
                resolved_dep = Some(dep);
            }
            Err(err) => {
                startup_ok = false;
                refresh_sensitive_best_effort(
                    &loaded.config,
                    &ctx.repo_root,
                    &wt,
                    &env_key,
                    &opts,
                    &mut sensitive,
                )
                .await;
                startup_error = Some(sensitive.redact_error(err));
            }
        }
    } else if !startup_ok {
        refresh_sensitive_best_effort(
            &loaded.config,
            &ctx.repo_root,
            &wt,
            &env_key,
            &opts,
            &mut sensitive,
        )
        .await;
        if let Some(err) = startup_error.take() {
            startup_error = Some(sensitive.redact_error(err));
        }
    }

    let startup_duration_ms = startup_started.elapsed().as_millis() as u64;
    if let Some(ref started) = startup_result {
        let svc_count = started.services.len().max(1) as u64;
        let per_svc_ms = startup_duration_ms / svc_count;
        for svc in &started.services {
            service_outcomes.push(ServiceStartupOutcome {
                service: svc.service_id.clone(),
                ok: true,
                aborted: false,
                action: svc.action.clone(),
                port: svc.allocated_port,
                url: svc.url.as_ref().map(|u| sensitive.redact(u)),
                pid: svc.pid,
                duration_ms: per_svc_ms,
                error: None,
            });
        }
    } else {
        let failed_svc = startup_error
            .as_ref()
            .and_then(|e| e.details.as_ref())
            .and_then(|d| d.get("service"))
            .and_then(Value::as_str)
            .map(str::to_string);
        let failure_msg = if let Some(sig) = interrupted_signal {
            format!("interrupted by signal {sig}")
        } else if startup_timed_out {
            format!("startup timed out after {timeout_ms}ms")
        } else {
            startup_error
                .as_ref()
                .map(|e| sensitive.redact(&e.message))
                .unwrap_or_else(|| "startup failed".to_string())
        };
        for svc_id in &plan.startup_order {
            let is_culprit = failed_svc
                .as_deref()
                .is_none_or(|culprit| culprit == svc_id.as_str());
            service_outcomes.push(ServiceStartupOutcome {
                service: svc_id.clone(),
                ok: false,
                aborted: !is_culprit,
                action: if is_culprit { "failed" } else { "aborted" }.to_string(),
                port: None,
                url: None,
                pid: None,
                duration_ms: if is_culprit { startup_duration_ms } else { 0 },
                error: is_culprit.then(|| failure_msg.clone()),
            });
        }
    }

    // Step 3b: Configured `verify:` checks under remaining global timeout.
    if startup_ok
        && interrupted_signal.is_none()
        && !opts.no_verify
        && let Some(ref dep) = resolved_dep
    {
        if dep.verify.is_empty() {
            verify_skipped = true;
        } else {
            let verify_started = Instant::now();
            let all_ids: Vec<String> = dep.verify.iter().map(|v| v.id.clone()).collect();
            let total_verify = all_ids.len();
            tokio::select! {
                sig = signals.recv_signal() => {
                    interrupted_signal = Some(sig);
                    verify_ok = false;
                }
                _ = tokio::time::sleep_until(global_deadline) => {
                    verify_timed_out = true;
                    verify_ok = false;
                }
                checks = Box::pin(run_verify_checks(dep)) => {
                    verify_ok = checks.iter().all(|c| c.ok);
                    record_verify_results(dep, &checks, total_verify, true, all_ids).await;
                    verify_results = checks;
                }
            }
            verify_duration_ms = verify_started.elapsed().as_millis() as u64;
        }
    }

    // Step 4: Optional `-- <CMD...>` execution under remaining global timeout & signal control.
    if startup_ok
        && verify_ok
        && interrupted_signal.is_none()
        && !opts.command.is_empty()
        && let Some(ref dep) = resolved_dep
    {
        match resolve_exec_target(
            &loaded.config,
            dep,
            opts.service.as_deref(),
            None,
            None,
            opts.command.clone(),
            &BTreeMap::new(),
        ) {
            Ok(resolved_exec) => {
                sensitive = sensitive.merge(&resolved_exec.sensitive);
                let exec_res = Box::pin(run_ci_exec_command(
                    &resolved_exec,
                    &sensitive,
                    effective_json,
                    global_deadline,
                    shutdown_timeout_ms,
                    &mut signals,
                ))
                .await;
                if let Some(sig) = exec_res.signal
                    && interrupted_signal.is_none()
                    && !exec_res.ran_to_completion
                {
                    interrupted_signal = Some(sig);
                }
                exec_outcome = Some(exec_res.outcome);
            }
            Err(err) => {
                let redacted = sensitive.redact_error(err);
                exec_outcome = Some(ExecOutcome {
                    ran: true,
                    ok: false,
                    service: opts.service.clone(),
                    command: sensitive.redact_argv(&opts.command),
                    exit_code: None,
                    duration_ms: 0,
                    stdout: None,
                    stderr: None,
                    error: Some(redacted.message),
                    timed_out: false,
                    signal: None,
                });
            }
        }
    }

    let exit_code = compute_ci_exit_code(ExitCodeInputs {
        interrupted_signal,
        startup_error_exit_code: startup_error.as_ref().map(|e| e.exit_code),
        startup_timed_out,
        verify_failed: !verify_ok && !verify_timed_out,
        verify_timed_out,
        exec_ran: exec_outcome.as_ref().is_some_and(|e| e.ran),
        exec_exit_code: exec_outcome.as_ref().and_then(|e| e.exit_code),
        exec_timed_out: exec_outcome.as_ref().is_some_and(|e| e.timed_out),
        exec_spawn_failed: exec_outcome
            .as_ref()
            .is_some_and(|e| e.ran && !e.timed_out && e.exit_code.is_none() && e.error.is_some()),
    });

    // Anchor a single unified teardown deadline for Steps 5 and 6.
    let teardown_deadline =
        bounded_deadline_from_ms(shutdown_timeout_ms, DEFAULT_SHUTDOWN_TIMEOUT_MS);

    // Step 5: Pre-teardown redacted diagnostics & failing traffic lookup (strictly bounded).
    let collect_diagnostics = opts.diagnostics_dir.is_some()
        && (exit_code != 0 || opts.diagnostics_on == DiagnosticsOn::Always);
    let need_traffic_errors = collect_diagnostics
        || opts.summary_markdown_path.is_some()
        || (effective_json && exit_code != 0);

    let mut failing_requests = Vec::new();
    let mut written_diagnostics_dir: Option<String> = None;

    if need_traffic_errors {
        let remaining_ms = teardown_deadline
            .saturating_duration_since(tokio::time::Instant::now())
            .as_millis() as u64;
        let diag_budget = Duration::from_millis((remaining_ms / 4).min(1_500));
        if !diag_budget.is_zero() {
            let managed_services: Vec<(String, Option<String>)> =
                if let Some(ref started) = startup_result {
                    started
                        .services
                        .iter()
                        .map(|s| (s.service_id.clone(), s.runner_pane_id.clone()))
                        .collect()
                } else {
                    plan.startup_order
                        .iter()
                        .map(|id| (id.clone(), None))
                        .collect()
                };

            let mut provisional_report = CiReport {
                run_id: run_id.clone(),
                project: loaded.config.project.clone(),
                worktree: wt.slug.clone(),
                selection: env_key.clone(),
                preset: plan.preset.clone(),
                exit_code,
                duration_ms: run_started.elapsed().as_millis() as u64,
                interrupted_by_signal: interrupted_signal,
                timed_out: startup_timed_out
                    || verify_timed_out
                    || exec_outcome.as_ref().is_some_and(|e| e.timed_out),
                startup_ok,
                startup_duration_ms,
                startup_error: startup_error.as_ref().map(|e| sensitive.redact(&e.message)),
                services: service_outcomes.clone(),
                verify_ok,
                verify_skipped,
                verify_duration_ms,
                verify_checks: verify_results.clone(),
                exec: exec_outcome.clone(),
                failing_requests: Vec::new(),
                junit_path: opts
                    .junit_path
                    .as_ref()
                    .map(|p| p.to_string_lossy().to_string()),
                summary_markdown_path: opts
                    .summary_markdown_path
                    .as_ref()
                    .map(|p| p.to_string_lossy().to_string()),
                diagnostics_dir: opts
                    .diagnostics_dir
                    .as_ref()
                    .map(|p| p.to_string_lossy().to_string()),
            };

            let diag_result = tokio::time::timeout(
                diag_budget,
                collect_pre_teardown_diagnostics(
                    &run_key,
                    &run_id,
                    &managed_services,
                    collect_diagnostics
                        .then_some(opts.diagnostics_dir.as_deref())
                        .flatten(),
                    &mut provisional_report,
                    &sensitive,
                ),
            )
            .await;

            if let Ok(collected) = diag_result {
                failing_requests = collected.failing_requests;
                written_diagnostics_dir = collected.written_dir;
            }
        }
    }

    // Step 6: Signal-budgeted teardown — ALWAYS executes on pass, fail, timeout, or signal.
    let remaining_after_diag_ms = teardown_deadline
        .saturating_duration_since(tokio::time::Instant::now())
        .as_millis() as u64;
    let daemon_reserve_ms = (remaining_after_diag_ms / 4).clamp(150, 800);
    let stop_budget_ms = remaining_after_diag_ms.saturating_sub(daemon_reserve_ms);
    if stop_budget_ms > 0 {
        let stop_opts = StopOptions {
            force: false,
            services: Vec::new(),
            progress: stderr_progress_sink(!effective_json && !opts.quiet),
        };
        let _ = tokio::time::timeout(
            Duration::from_millis(stop_budget_ms),
            stop_selection_bounded(
                &ctx,
                &wt,
                &env_key,
                Some(&loaded.config),
                &stop_opts,
                Some(stop_budget_ms),
            ),
        )
        .await;
    }

    // Force-stop any surviving managed panes (e.g. repository/worktree scope or timed-out beforeStop hooks).
    let sweep_deadline = teardown_deadline
        .checked_sub(Duration::from_millis(150))
        .unwrap_or(teardown_deadline);
    force_stop_surviving_panes(sweep_deadline).await;

    daemon.shutdown(teardown_deadline).await;
    drop(state_dir);

    // Step 7: Redacted CI reports (`--junit` and `--summary-markdown`).
    let mut report = CiReport {
        run_id,
        project: loaded.config.project.clone(),
        worktree: wt.slug.clone(),
        selection: env_key,
        preset: plan.preset.clone(),
        exit_code,
        duration_ms: run_started.elapsed().as_millis() as u64,
        interrupted_by_signal: interrupted_signal,
        timed_out: startup_timed_out
            || verify_timed_out
            || exec_outcome.as_ref().is_some_and(|e| e.timed_out),
        startup_ok,
        startup_duration_ms,
        startup_error: startup_error.as_ref().map(|e| sensitive.redact(&e.message)),
        services: service_outcomes,
        verify_ok,
        verify_skipped,
        verify_duration_ms,
        verify_checks: verify_results,
        exec: exec_outcome,
        failing_requests,
        junit_path: None,
        summary_markdown_path: None,
        diagnostics_dir: written_diagnostics_dir,
    };

    if let Some(ref junit_path) = opts.junit_path {
        let xml = render_junit_xml(&report, &sensitive);
        write_report_file(junit_path, &xml).await?;
        report.junit_path = Some(junit_path.to_string_lossy().to_string());
    }
    if let Some(ref md_path) = opts.summary_markdown_path {
        let md = render_summary_markdown(&report, &sensitive);
        write_report_file(md_path, &md).await?;
        report.summary_markdown_path = Some(md_path.to_string_lossy().to_string());
    }

    // Step 8: Structured JSON or human stderr summary + exact exit code contract.
    if effective_json {
        let mut payload = serde_json::to_value(&report).unwrap_or_else(|_| json!({}));
        if let Value::Object(ref mut map) = payload
            && opts.compact
        {
            map.insert("compact".to_string(), Value::Bool(true));
        }
        sensitive.redact_json_value(&mut payload);
        print_json_status(exit_code == 0, payload, &[]);
    } else if !opts.quiet {
        emit_text_summary(&report, &sensitive);
    }

    Ok(exit_code)
}

struct ExecRunResult {
    outcome: ExecOutcome,
    signal: Option<i32>,
    ran_to_completion: bool,
}

fn build_ci_exec_command(exec: &ResolvedExec) -> RuntreeResult<Command> {
    let mut cmd = if let Some(ref interp) = exec.shell {
        let script = if exec.command.len() == 1 {
            exec.command[0].clone()
        } else {
            exec.command.join(" ")
        };
        let parts: Vec<&str> = interp.split_whitespace().collect();
        let Some((bin, args)) = parts.split_first() else {
            return Err(RuntreeError::new(
                "INVALID_SHELL",
                "Shell interpreter cannot be empty",
                ExitCode::InvalidArgs,
            ));
        };
        let mut c = Command::new(bin);
        c.args(args);
        c.arg("-c").arg(script);
        c
    } else {
        let Some((bin, args)) = exec.command.split_first() else {
            return Err(RuntreeError::new(
                "INVALID_ARGS",
                "Command cannot be empty",
                ExitCode::InvalidArgs,
            ));
        };
        let program = Path::new(bin);
        let mut c = if program.is_relative() && bin.contains('/') {
            Command::new(Path::new(&exec.cwd).join(program))
        } else {
            Command::new(program)
        };
        c.args(args);
        c
    };
    cmd.current_dir(&exec.cwd);
    if !exec.env_exclude.is_empty() {
        for (host_key, _) in std::env::vars() {
            if runtree_core::resolver::matches_env_exclude(&host_key, &exec.env_exclude) {
                cmd.env_remove(&host_key);
            }
        }
    }
    cmd.envs(&exec.env);
    cmd.process_group(0);
    cmd.kill_on_drop(true);
    Ok(cmd)
}

#[derive(Clone, Copy)]
enum ForwardStream {
    Stdout,
    Stderr,
}

fn push_capped_utf8(buf: &mut String, piece: &str, cap: usize) {
    if piece.is_empty() || buf.len() >= cap {
        return;
    }
    let remaining = cap - buf.len();
    if piece.len() <= remaining {
        buf.push_str(piece);
    } else {
        let mut end = remaining;
        while end > 0 && !piece.is_char_boundary(end) {
            end -= 1;
        }
        buf.push_str(&piece[..end]);
    }
}

async fn write_forwarded(target: ForwardStream, text: &str) {
    if text.is_empty() {
        return;
    }
    match target {
        ForwardStream::Stdout => {
            let mut out = tokio::io::stdout();
            let _ = out.write_all(text.as_bytes()).await;
            let _ = out.flush().await;
        }
        ForwardStream::Stderr => {
            let mut err = tokio::io::stderr();
            let _ = err.write_all(text.as_bytes()).await;
            let _ = err.flush().await;
        }
    }
}

struct ExecChildGuard {
    child: tokio::process::Child,
    pgid: Option<u32>,
    reaped: bool,
}

impl ExecChildGuard {
    fn new(child: tokio::process::Child) -> Self {
        let pgid = child.id();
        Self {
            child,
            pgid,
            reaped: false,
        }
    }
}

impl Drop for ExecChildGuard {
    fn drop(&mut self) {
        if !self.reaped {
            if let Some(pgid) = self.pgid {
                signal_process_group_kill(pgid);
            }
            let _ = self.child.start_kill();
        }
    }
}

async fn drain_redacted_pipe<R: tokio::io::AsyncRead + Unpin>(
    mut reader: R,
    sensitive: SensitiveValues,
    forward: Option<ForwardStream>,
    captured: Arc<Mutex<String>>,
    cap: usize,
) {
    let mut redactor = sensitive.ansi_stream_redactor();
    let mut chunk = [0u8; 8192];
    loop {
        match reader.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                let scrubbed = redactor.push(&chunk[..n]);
                if let Some(target) = forward {
                    write_forwarded(target, &scrubbed).await;
                }
                let mut guard = captured.lock().unwrap_or_else(|e| e.into_inner());
                push_capped_utf8(&mut guard, &scrubbed, cap);
            }
        }
    }
    let tail = redactor.finish();
    if let Some(target) = forward {
        write_forwarded(target, &tail).await;
    }
    let mut guard = captured.lock().unwrap_or_else(|e| e.into_inner());
    push_capped_utf8(&mut guard, &tail, cap);
}

async fn run_ci_exec_command(
    exec: &ResolvedExec,
    sensitive: &SensitiveValues,
    capture_stdio: bool,
    global_deadline: tokio::time::Instant,
    shutdown_timeout_ms: u64,
    signals: &mut SignalWatcher,
) -> ExecRunResult {
    let started = Instant::now();
    let redacted_cmd = sensitive.redact_argv(&exec.command);
    let mut cmd = match build_ci_exec_command(exec) {
        Ok(c) => c,
        Err(err) => {
            return ExecRunResult {
                outcome: ExecOutcome {
                    ran: true,
                    ok: false,
                    service: exec.service_id.clone(),
                    command: redacted_cmd,
                    exit_code: None,
                    duration_ms: 0,
                    stdout: None,
                    stderr: None,
                    error: Some(sensitive.redact(&err.message)),
                    timed_out: false,
                    signal: None,
                },
                signal: None,
                ran_to_completion: false,
            };
        }
    };

    // Always isolate stdin and pipe redacted stdout/stderr under `process_group(0)` so
    // background commands never hang on `SIGTTIN`/`SIGTTOU` and raw secrets never leak.
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            return ExecRunResult {
                outcome: ExecOutcome {
                    ran: true,
                    ok: false,
                    service: exec.service_id.clone(),
                    command: redacted_cmd,
                    exit_code: None,
                    duration_ms: started.elapsed().as_millis() as u64,
                    stdout: None,
                    stderr: None,
                    error: Some(sensitive.redact(&format!("Failed spawning command: {e}"))),
                    timed_out: false,
                    signal: None,
                },
                signal: None,
                ran_to_completion: false,
            };
        }
    };

    let mut guard = ExecChildGuard::new(child);
    let forward_stdout = (!capture_stdio).then_some(ForwardStream::Stdout);
    let forward_stderr = (!capture_stdio).then_some(ForwardStream::Stderr);
    let stdout_buf = Arc::new(Mutex::new(String::new()));
    let stderr_buf = Arc::new(Mutex::new(String::new()));

    let mut stdout_task = guard.child.stdout.take().map(|s| {
        tokio::spawn(drain_redacted_pipe(
            s,
            sensitive.clone(),
            forward_stdout,
            Arc::clone(&stdout_buf),
            MAX_EXEC_CAPTURE_BYTES,
        ))
    });
    let mut stderr_task = guard.child.stderr.take().map(|s| {
        tokio::spawn(drain_redacted_pipe(
            s,
            sensitive.clone(),
            forward_stderr,
            Arc::clone(&stderr_buf),
            MAX_EXEC_CAPTURE_BYTES,
        ))
    });

    let mut timed_out = false;
    let mut interrupted_sig: Option<i32> = None;
    let mut exit_code: Option<i32> = None;
    let mut wait_err: Option<String> = None;
    let mut ran_to_completion = false;

    tokio::select! {
        sig = signals.recv_signal() => {
            interrupted_sig = Some(sig);
            terminate_exec_child(&mut guard, shutdown_timeout_ms).await;
        }
        _ = tokio::time::sleep_until(global_deadline) => {
            timed_out = true;
            terminate_exec_child(&mut guard, shutdown_timeout_ms).await;
        }
        res = guard.child.wait() => {
            ran_to_completion = true;
            guard.reaped = true;
            // Clean up any surviving background grandchildren still in this process group
            // immediately upon leader exit so they cannot linger or hold pipes open.
            if let Some(pgid) = guard.pgid {
                signal_process_group_kill(pgid);
            }
            match res {
                Ok(status) => {
                    exit_code = Some(
                        status
                            .code()
                            .or_else(|| status.signal().map(|s| 128 + s))
                            .unwrap_or(1),
                    );
                }
                Err(e) => {
                    wait_err = Some(format!("Failed waiting on command: {e}"));
                }
            }
        }
    }

    // Drain stdout and stderr concurrently under a single bounded deadline, aborting any
    // stuck reader tasks before returning so they cannot race with Step 8 `--json` output.
    let drain_deadline = tokio::time::Instant::now() + Duration::from_millis(250);
    async fn finish_pipe_task(
        task: Option<tokio::task::JoinHandle<()>>,
        deadline: tokio::time::Instant,
    ) {
        if let Some(mut handle) = task
            && tokio::time::timeout_at(deadline, &mut handle)
                .await
                .is_err()
        {
            handle.abort();
            let _ = handle.await;
        }
    }
    tokio::join!(
        finish_pipe_task(stdout_task.take(), drain_deadline),
        finish_pipe_task(stderr_task.take(), drain_deadline),
    );

    let stdout_str = Some(
        stdout_buf
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .trim_end_matches('\n')
            .to_string(),
    );
    let stderr_str = Some(
        stderr_buf
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .trim_end_matches('\n')
            .to_string(),
    );

    let error = if let Some(sig) = interrupted_sig {
        Some(format!("command interrupted by signal {sig}"))
    } else if timed_out {
        Some("command timed out under global CI timeout".to_string())
    } else if let Some(err) = wait_err {
        Some(sensitive.redact(&err))
    } else if exit_code.is_some_and(|c| c != 0) {
        Some(format!(
            "command exited with code {}",
            exit_code.unwrap_or(1)
        ))
    } else {
        None
    };

    let ok = ran_to_completion && exit_code == Some(0) && !timed_out && interrupted_sig.is_none();
    ExecRunResult {
        outcome: ExecOutcome {
            ran: true,
            ok,
            service: exec.service_id.clone(),
            command: redacted_cmd,
            exit_code,
            duration_ms: started.elapsed().as_millis() as u64,
            stdout: stdout_str,
            stderr: stderr_str,
            error,
            timed_out,
            signal: interrupted_sig,
        },
        signal: interrupted_sig,
        ran_to_completion,
    }
}

async fn terminate_exec_child(guard: &mut ExecChildGuard, shutdown_timeout_ms: u64) {
    if let Some(p) = guard.pgid {
        signal_process_group_term(p);
    }
    let grace_ms = (shutdown_timeout_ms / 4).clamp(100, 1_500);
    let exited = matches!(
        tokio::time::timeout(Duration::from_millis(grace_ms), guard.child.wait()).await,
        Ok(Ok(_))
    );
    if exited {
        guard.reaped = true;
        // Ensure any stubborn grandchildren in the process group that ignored SIGTERM are terminated.
        if let Some(p) = guard.pgid {
            signal_process_group_kill(p);
        }
    } else {
        // Child is still unreaped, so the OS cannot recycle `pgid` before `SIGKILL`.
        if let Some(p) = guard.pgid {
            signal_process_group_kill(p);
        }
        let _ = guard.child.kill().await;
        if matches!(
            tokio::time::timeout(Duration::from_millis(250), guard.child.wait()).await,
            Ok(Ok(_))
        ) {
            guard.reaped = true;
        }
    }
}

struct DiagnosticsCollection {
    failing_requests: Vec<FailingRequestSummary>,
    written_dir: Option<String>,
}

async fn collect_pre_teardown_diagnostics(
    run_key: &DeploymentKey,
    run_id: &str,
    managed_services: &[(String, Option<String>)],
    diagnostics_dir: Option<&Path>,
    report: &mut CiReport,
    sensitive: &SensitiveValues,
) -> DiagnosticsCollection {
    let mut failing_requests = Vec::new();
    let mut traffic_records: Vec<TrafficRecord> = Vec::new();
    let mut traffic_counts = ProxyStatusCounts::default();

    let Ok(Some(mut client)) = DaemonClient::try_connect().await else {
        return DiagnosticsCollection {
            failing_requests,
            written_dir: None,
        };
    };

    if let Ok(resp) = client
        .query_traffic(TrafficQueryRequest {
            key: Some(run_key.clone()),
            deployment_id: Some(run_id.to_string()),
            errors_only: true,
            include_probes: true,
            limit: Some(200),
            ..Default::default()
        })
        .await
    {
        for rec in &resp.records {
            failing_requests.push(FailingRequestSummary {
                request_id: sensitive.redact(&rec.request_id),
                method: sensitive.redact(&rec.method),
                host: sensitive.redact(&rec.host),
                path: sensitive.redact(&rec.path),
                status: rec.status,
                service: rec.service.clone(),
                ttfb_ms: rec.ttfb_ms,
            });
        }
        traffic_records = resp.records;
    }

    if let Ok(summary) = client
        .summarize_logs(run_key.clone(), Some(run_id.to_string()), None)
        .await
    {
        traffic_counts = summary.proxy.counts;
    }

    let Some(dir) = diagnostics_dir else {
        return DiagnosticsCollection {
            failing_requests,
            written_dir: None,
        };
    };

    let logs_dir = dir.join("logs");
    if tokio::fs::create_dir_all(&logs_dir).await.is_err() {
        return DiagnosticsCollection {
            failing_requests,
            written_dir: None,
        };
    }

    for (svc_id, pane_id_opt) in managed_services {
        let mut lines = Vec::new();
        if let Ok(log_resp) = client
            .query_logs(LogQueryRequest {
                key: run_key.clone(),
                run_id: Some(run_id.to_string()),
                services: vec![svc_id.clone()],
                lines: Some(2_000),
                max_bytes: 512 * 1024,
                include_proxy: false,
                ..Default::default()
            })
            .await
        {
            for ev in &log_resp.events {
                for line in format_observation_event_plain_lines(ev) {
                    lines.push(sensitive.redact(&line));
                }
            }
        }
        if lines.is_empty()
            && let Some(pane_id) = pane_id_opt
            && let Ok(raw) = client.read_logs(pane_id, 2_000, true).await
            && !raw.is_empty()
        {
            lines.push(sensitive.redact(&raw));
        }
        let log_path = logs_dir.join(format!("{svc_id}.log"));
        let content = if lines.is_empty() {
            String::new()
        } else {
            format!("{}\n", lines.join("\n"))
        };
        let _ = tokio::fs::write(log_path, content).await;
    }

    let mut traffic_val = json!({
        "counts": traffic_counts,
        "errors": traffic_records,
    });
    sensitive.redact_json_value(&mut traffic_val);
    if let Ok(traffic_json) = serde_json::to_string_pretty(&traffic_val) {
        let _ = tokio::fs::write(dir.join("traffic.json"), traffic_json).await;
    }

    report.failing_requests = failing_requests.clone();
    let mut summary_val = serde_json::to_value(&*report).unwrap_or_else(|_| json!({}));
    sensitive.redact_json_value(&mut summary_val);
    if let Ok(summary_json) = serde_json::to_string_pretty(&summary_val) {
        let _ = tokio::fs::write(dir.join("summary.json"), summary_json).await;
    }

    DiagnosticsCollection {
        failing_requests,
        written_dir: Some(dir.to_string_lossy().to_string()),
    }
}

async fn write_report_file(path: &Path, content: &str) -> RuntreeResult<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        tokio::fs::create_dir_all(parent).await.map_err(|e| {
            RuntreeError::new(
                "REPORT_WRITE_FAILED",
                format!("Failed creating parent directory {}: {e}", parent.display()),
                ExitCode::GeneralError,
            )
        })?;
    }
    tokio::fs::write(path, content).await.map_err(|e| {
        RuntreeError::new(
            "REPORT_WRITE_FAILED",
            format!("Failed writing report {}: {e}", path.display()),
            ExitCode::GeneralError,
        )
    })
}

/// Escapes a string for XML 1.0 element bodies, scrubbing secrets first
/// and stripping characters disallowed by the XML 1.0 specification.
fn xml_escape_redacted(raw: &str, sensitive: &SensitiveValues) -> String {
    let scrubbed = sensitive.redact(raw);
    let mut out = String::with_capacity(scrubbed.len() + 16);
    for ch in scrubbed.chars() {
        let code = ch as u32;
        let valid_xml_1_0 = matches!(
            code,
            0x09 | 0x0A | 0x0D | 0x20..=0xD7FF | 0xE000..=0xFFFD | 0x10000..=0x10FFFF
        );
        if !valid_xml_1_0 {
            continue;
        }
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
    out
}

/// Escapes a string for single-line XML 1.0 attributes (`message="..."`),
/// flattening `\r`/`\n` into single spaces after scrubbing secrets.
fn xml_escape_attr_redacted(raw: &str, sensitive: &SensitiveValues) -> String {
    let flattened = raw.replace("\r\n", " ").replace(['\r', '\n'], " ");
    xml_escape_redacted(&flattened, sensitive)
}

fn format_seconds(ms: u64) -> String {
    format!("{:.3}", (ms as f64) / 1000.0)
}

/// Renders a valid XML 1.0 JUnit report containing startup, verify, and optional exec testcases,
/// with all messages and bodies scrubbed through `sensitive`.
fn render_junit_xml(report: &CiReport, sensitive: &SensitiveValues) -> String {
    let mut tests = report.services.len() + report.verify_checks.len();
    let mut failures = report
        .services
        .iter()
        .filter(|s| !s.ok && !s.aborted && s.action != "aborted")
        .count()
        + report.verify_checks.iter().filter(|c| !c.ok).count();

    if let Some(ref exec) = report.exec
        && exec.ran
    {
        tests += 1;
        if !exec.ok {
            failures += 1;
        }
    }

    let synthetic_failure_msg = if report.exit_code != 0 && failures == 0 {
        tests += 1;
        failures += 1;
        Some(if let Some(sig) = report.interrupted_by_signal {
            format!("CI run interrupted by signal {sig}")
        } else if report.timed_out {
            "CI run timed out".to_string()
        } else if let Some(ref err) = report.startup_error {
            err.clone()
        } else {
            format!("CI run failed with exit code {}", report.exit_code)
        })
    } else {
        None
    };

    let suite_name = xml_escape_attr_redacted(&format!("runtree.{}", report.project), sensitive);
    let total_time = format_seconds(report.duration_ms);
    let mut xml = String::new();
    xml.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    let _ = writeln!(
        xml,
        "<testsuites tests=\"{tests}\" failures=\"{failures}\" errors=\"0\" time=\"{total_time}\">"
    );
    let _ = writeln!(
        xml,
        "  <testsuite name=\"{suite_name}\" tests=\"{tests}\" failures=\"{failures}\" errors=\"0\" time=\"{total_time}\">"
    );

    for svc in &report.services {
        let name = xml_escape_attr_redacted(&svc.service, sensitive);
        let time = format_seconds(svc.duration_ms);
        if svc.aborted || svc.action == "aborted" {
            let _ = writeln!(
                xml,
                "    <testcase classname=\"runtree.startup\" name=\"{name}\" time=\"{time}\">"
            );
            xml.push_str("      <skipped message=\"Aborted after earlier startup failure\"/>\n");
            xml.push_str("    </testcase>\n");
        } else if svc.ok {
            let _ = writeln!(
                xml,
                "    <testcase classname=\"runtree.startup\" name=\"{name}\" time=\"{time}\"/>"
            );
        } else {
            let msg = svc.error.as_deref().unwrap_or("service startup failed");
            let escaped_attr = xml_escape_attr_redacted(msg, sensitive);
            let escaped_body = xml_escape_redacted(msg, sensitive);
            let _ = writeln!(
                xml,
                "    <testcase classname=\"runtree.startup\" name=\"{name}\" time=\"{time}\">"
            );
            let _ = writeln!(
                xml,
                "      <failure message=\"{escaped_attr}\">{escaped_body}</failure>"
            );
            xml.push_str("    </testcase>\n");
        }
    }

    for chk in &report.verify_checks {
        let name = xml_escape_attr_redacted(&chk.id, sensitive);
        let time = format_seconds(chk.duration_ms);
        if chk.ok {
            let _ = writeln!(
                xml,
                "    <testcase classname=\"runtree.verify\" name=\"{name}\" time=\"{time}\"/>"
            );
        } else {
            let msg = chk.error.as_deref().unwrap_or("verify check failed");
            let escaped_attr = xml_escape_attr_redacted(msg, sensitive);
            let escaped_body = xml_escape_redacted(msg, sensitive);
            let _ = writeln!(
                xml,
                "    <testcase classname=\"runtree.verify\" name=\"{name}\" time=\"{time}\">"
            );
            let _ = writeln!(
                xml,
                "      <failure message=\"{escaped_attr}\">{escaped_body}</failure>"
            );
            xml.push_str("    </testcase>\n");
        }
    }

    if let Some(ref exec) = report.exec
        && exec.ran
    {
        let raw_name = exec
            .command
            .first()
            .cloned()
            .unwrap_or_else(|| "exec".to_string());
        let name = xml_escape_attr_redacted(&raw_name, sensitive);
        let time = format_seconds(exec.duration_ms);
        if exec.ok {
            let _ = writeln!(
                xml,
                "    <testcase classname=\"runtree.exec\" name=\"{name}\" time=\"{time}\"/>"
            );
        } else {
            let msg = exec.error.as_deref().unwrap_or("command failed");
            let escaped_msg = xml_escape_attr_redacted(msg, sensitive);
            let mut body_parts = vec![msg.to_string()];
            if let Some(ref stderr) = exec.stderr
                && !stderr.is_empty()
            {
                body_parts.push(stderr.clone());
            }
            if let Some(ref stdout) = exec.stdout
                && !stdout.is_empty()
            {
                body_parts.push(stdout.clone());
            }
            let escaped_body = xml_escape_redacted(&body_parts.join("\n"), sensitive);
            let _ = writeln!(
                xml,
                "    <testcase classname=\"runtree.exec\" name=\"{name}\" time=\"{time}\">"
            );
            let _ = writeln!(
                xml,
                "      <failure message=\"{escaped_msg}\">{escaped_body}</failure>"
            );
            xml.push_str("    </testcase>\n");
        }
    }

    if let Some(ref msg) = synthetic_failure_msg {
        let escaped_attr = xml_escape_attr_redacted(msg, sensitive);
        let escaped_body = xml_escape_redacted(msg, sensitive);
        let _ = writeln!(
            xml,
            "    <testcase classname=\"runtree.lifecycle\" name=\"run\" time=\"{total_time}\">"
        );
        let _ = writeln!(
            xml,
            "      <failure message=\"{escaped_attr}\">{escaped_body}</failure>"
        );
        xml.push_str("    </testcase>\n");
    }

    xml.push_str("  </testsuite>\n");
    xml.push_str("</testsuites>\n");
    xml
}

fn md_cell(raw: &str, sensitive: &SensitiveValues) -> String {
    sensitive
        .redact(raw)
        .replace('|', "\\|")
        .replace('`', "\\`")
        .replace(['\r', '\n'], " ")
}

fn md_code(raw: &str, sensitive: &SensitiveValues) -> String {
    let scrubbed = sensitive
        .redact(raw)
        .replace('|', "\\|")
        .replace(['\r', '\n'], " ");
    let mut max_run = 0usize;
    let mut current = 0usize;
    for ch in scrubbed.chars() {
        if ch == '`' {
            current += 1;
            max_run = max_run.max(current);
        } else {
            current = 0;
        }
    }
    if max_run == 0 {
        format!("`{scrubbed}`")
    } else {
        let fence = "`".repeat(max_run + 1);
        format!("{fence} {scrubbed} {fence}")
    }
}

/// Renders a concise Markdown CI summary, with all fields scrubbed through `sensitive`.
fn render_summary_markdown(report: &CiReport, sensitive: &SensitiveValues) -> String {
    let mut md = String::new();
    let status = if report.exit_code == 0 {
        "PASS"
    } else {
        "FAIL"
    };
    let project = md_cell(&report.project, sensitive);
    let worktree = md_cell(&report.worktree, sensitive);
    let selection = md_code(&report.selection, sensitive);

    let _ = writeln!(md, "## runtree CI Summary — {project} ({worktree})\n");
    let preset_note = report
        .preset
        .as_deref()
        .map(|p| format!(" · **Preset:** {}", md_code(p, sensitive)))
        .unwrap_or_default();
    let _ = writeln!(
        md,
        "**Status:** {status} (exit `{}`) · **Selection:** {selection}{preset_note} · **Duration:** {}ms\n",
        report.exit_code, report.duration_ms
    );

    if let Some(ref err) = report.startup_error {
        let _ = writeln!(md, "> Startup error: {}\n", md_cell(err, sensitive));
    }

    if !report.services.is_empty() {
        md.push_str("### Services\n\n");
        md.push_str("| Service | Status | Port | URL | Duration |\n");
        md.push_str("| --- | --- | --- | --- | --- |\n");
        for svc in &report.services {
            let state = if svc.aborted || svc.action == "aborted" {
                "aborted".to_string()
            } else if svc.ok {
                format!("pass ({})", svc.action)
            } else {
                format!("fail ({})", svc.action)
            };
            let port = svc
                .port
                .map(|p| p.to_string())
                .unwrap_or_else(|| "—".to_string());
            let url = svc
                .url
                .as_deref()
                .map(|u| md_cell(u, sensitive))
                .unwrap_or_else(|| "—".to_string());
            let _ = writeln!(
                md,
                "| {} | {} | {} | {} | {}ms |",
                md_code(&svc.service, sensitive),
                md_cell(&state, sensitive),
                port,
                url,
                svc.duration_ms
            );
        }
        md.push('\n');
    }

    if !report.verify_checks.is_empty() {
        md.push_str("### Verify Checks\n\n");
        md.push_str("| Check | Status | HTTP | Duration | Detail |\n");
        md.push_str("| --- | --- | --- | --- | --- |\n");
        for chk in &report.verify_checks {
            let st = if chk.ok { "pass" } else { "fail" };
            let http = chk
                .http_status
                .map(|c| c.to_string())
                .unwrap_or_else(|| "—".to_string());
            let detail = chk
                .error
                .as_deref()
                .map(|e| md_cell(e, sensitive))
                .unwrap_or_else(|| "—".to_string());
            let _ = writeln!(
                md,
                "| {} | {st} | {http} | {}ms | {detail} |",
                md_code(&chk.id, sensitive),
                chk.duration_ms
            );
        }
        md.push('\n');
    }

    if let Some(ref exec) = report.exec
        && exec.ran
    {
        let cmd_str = md_code(&exec.command.join(" "), sensitive);
        let code_str = exec
            .exit_code
            .map(|c| c.to_string())
            .unwrap_or_else(|| "—".to_string());
        let st = if exec.ok { "pass" } else { "fail" };
        md.push_str("### Command\n\n");
        let _ = writeln!(
            md,
            "- **Command:** {cmd_str}\n- **Result:** {st} (exit `{code_str}`, {}ms)\n",
            exec.duration_ms
        );
    }

    if !report.failing_requests.is_empty() {
        md.push_str("### Failing Proxy Requests\n\n");
        md.push_str("| X-Request-Id | Service | Request | Status | TTFB |\n");
        md.push_str("| --- | --- | --- | --- | --- |\n");
        for req in &report.failing_requests {
            let svc = req.service.as_deref().unwrap_or("—");
            let req_str = format!("{} {}", req.method, req.path);
            let _ = writeln!(
                md,
                "| {} | {} | {} | {} | {}ms |",
                md_code(&req.request_id, sensitive),
                md_code(svc, sensitive),
                md_code(&req_str, sensitive),
                req.status,
                req.ttfb_ms
            );
        }
        md.push('\n');
    }

    md
}

fn emit_text_summary(report: &CiReport, sensitive: &SensitiveValues) {
    let status = if report.exit_code == 0 {
        "PASS"
    } else {
        "FAIL"
    };
    output::err_outln!(
        "runtree ci {status} (exit {}) · {} ({}) · {}ms",
        report.exit_code,
        sensitive.redact(&report.project),
        sensitive.redact(&report.selection),
        report.duration_ms
    );
    if let Some(sig) = report.interrupted_by_signal {
        output::err_outln!("  interrupted by signal {sig}");
    } else if report.timed_out {
        output::err_outln!("  timed out under global CI timeout");
    }
    if let Some(ref err) = report.startup_error {
        output::err_outln!("  startup error: {}", sensitive.redact(err));
    }
    for chk in report.verify_checks.iter().filter(|c| !c.ok) {
        output::err_outln!(
            "  verify failed: {} — {}",
            chk.id,
            sensitive.redact(chk.error.as_deref().unwrap_or("failed"))
        );
    }
    if let Some(ref exec) = report.exec
        && exec.ran
        && !exec.ok
        && let Some(ref err) = exec.error
    {
        output::err_outln!("  command failed: {}", sensitive.redact(err));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_sensitive() -> SensitiveValues {
        let mut s = SensitiveValues::default();
        s.record_secret("top-secret-token-999");
        s.record_secret("db-pass-xyz");
        s
    }

    fn sample_report() -> CiReport {
        CiReport {
            run_id: "rt-demo-main-abc".into(),
            project: "demo".into(),
            worktree: "main".into(),
            selection: "api=local,db=local".into(),
            preset: Some("ci".into()),
            exit_code: 1,
            duration_ms: 1_520,
            interrupted_by_signal: None,
            timed_out: false,
            startup_ok: true,
            startup_duration_ms: 420,
            startup_error: None,
            services: vec![
                ServiceStartupOutcome {
                    service: "db".into(),
                    ok: true,
                    aborted: false,
                    action: "started".into(),
                    port: Some(5432),
                    url: Some("postgres://u:db-pass-xyz@127.0.0.1:5432/app".into()),
                    pid: Some(1001),
                    duration_ms: 210,
                    error: None,
                },
                ServiceStartupOutcome {
                    service: "api".into(),
                    ok: false,
                    aborted: false,
                    action: "failed".into(),
                    port: Some(4000),
                    url: Some("http://api.demo.localhost:1356".into()),
                    pid: None,
                    duration_ms: 210,
                    error: Some(
                        "bad <xml> & \"quotes\" 'apos' \x00\x07\x1b with top-secret-token-999"
                            .into(),
                    ),
                },
            ],
            verify_ok: false,
            verify_skipped: false,
            verify_duration_ms: 85,
            verify_checks: vec![
                VerifyCheckResult {
                    id: "api.health".into(),
                    description: None,
                    ok: true,
                    duration_ms: 20,
                    http_status: Some(200),
                    request_id: None,
                    timing: None,
                    error: None,
                    failure: None,
                },
                VerifyCheckResult {
                    id: "api.auth".into(),
                    description: None,
                    ok: false,
                    duration_ms: 65,
                    http_status: Some(500),
                    request_id: Some("req-fail-42".into()),
                    timing: None,
                    error: Some("Bearer top-secret-token-999 rejected <500>".into()),
                    failure: None,
                },
            ],
            exec: Some(ExecOutcome {
                ran: true,
                ok: false,
                service: Some("api".into()),
                command: vec!["run-tests".into(), "--token=top-secret-token-999".into()],
                exit_code: Some(1),
                duration_ms: 1_015,
                stdout: Some("test output".into()),
                stderr: Some("failed with db-pass-xyz & <boom>".into()),
                error: Some("command exited with code 1".into()),
                timed_out: false,
                signal: None,
            }),
            failing_requests: vec![FailingRequestSummary {
                request_id: "req-fail-42".into(),
                method: "GET".into(),
                host: "api.demo.localhost".into(),
                path: "/auth?tok=top-secret-token-999".into(),
                status: 500,
                service: Some("api".into()),
                ttfb_ms: 48,
            }],
            junit_path: None,
            summary_markdown_path: None,
            diagnostics_dir: None,
        }
    }

    #[test]
    fn junit_xml_escapes_special_chars_strips_control_chars_and_redacts_secrets() {
        let sensitive = sample_sensitive();
        let report = sample_report();
        let xml = render_junit_xml(&report, &sensitive);

        assert!(xml.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n"));
        assert!(xml.contains("name=\"runtree.demo\" tests=\"5\" failures=\"3\" errors=\"0\""));
        assert!(xml.contains("classname=\"runtree.startup\" name=\"db\""));
        assert!(xml.contains("classname=\"runtree.startup\" name=\"api\""));
        assert!(xml.contains("classname=\"runtree.verify\" name=\"api.health\""));
        assert!(xml.contains("classname=\"runtree.verify\" name=\"api.auth\""));
        assert!(xml.contains("classname=\"runtree.exec\" name=\"run-tests\""));
        // XML escaping works for all five predefined entities.
        assert!(xml.contains("&lt;xml&gt; &amp; &quot;quotes&quot; &apos;apos&apos;"));
        assert!(xml.contains("&lt;500&gt;"));
        assert!(xml.contains("&lt;boom&gt;"));
        // Invalid XML 1.0 control characters are stripped.
        assert!(!xml.contains('\x00'));
        assert!(!xml.contains('\x07'));
        assert!(!xml.contains('\x1b'));
        // Secrets are completely scrubbed everywhere.
        assert!(!xml.contains("top-secret-token-999"));
        assert!(!xml.contains("db-pass-xyz"));
        assert!(xml.contains(runtree_protocol::REDACTED));
    }

    #[test]
    fn summary_markdown_renders_tables_failing_request_ids_and_redacts_secrets() {
        let sensitive = sample_sensitive();
        let report = sample_report();
        let md = render_summary_markdown(&report, &sensitive);

        assert!(md.contains("## runtree CI Summary — demo (main)"));
        assert!(md.contains("**Status:** FAIL (exit `1`)"));
        assert!(md.contains("### Services"));
        assert!(md.contains("| `db` | pass (started) | 5432 |"));
        assert!(md.contains("### Verify Checks"));
        assert!(md.contains("| `api.auth` | fail | 500 |"));
        assert!(md.contains("### Command"));
        assert!(md.contains("### Failing Proxy Requests"));
        assert!(md.contains("`req-fail-42`"));
        assert!(!md.contains("top-secret-token-999"));
        assert!(!md.contains("db-pass-xyz"));
        assert!(md.contains(runtree_protocol::REDACTED));
    }

    #[test]
    fn short_temp_dir_selection_and_raii_cleanup() {
        // Missing or long XDG_RUNTIME_DIR falls back to /tmp.
        assert_eq!(select_short_temp_base_dir(None), PathBuf::from("/tmp"));
        let long_xdg = PathBuf::from("/tmp/this-xdg-runtime-dir-path-is-much-too-long");
        assert_eq!(
            select_short_temp_base_dir(Some(&long_xdg)),
            PathBuf::from("/tmp")
        );
        // Short writable existing directory is accepted.
        let short_base = EphemeralStateDir::create_in(Path::new("/tmp")).unwrap();
        let created_path = short_base.path().to_path_buf();
        assert!(created_path.exists());
        assert!(
            created_path.as_os_str().len() < MAX_EPHEMERAL_STATE_DIR_LEN,
            "path too long: {}",
            created_path.display()
        );
        let mode = fs::metadata(&created_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);
        // Verify socket path fits comfortably inside macOS's 104-byte SUN_LEN limit.
        let sock = created_path.join("daemon.sock");
        assert!(sock.as_os_str().len() < 100);
        drop(short_base);
        assert!(!created_path.exists(), "RAII drop must remove temp dir");
    }

    #[test]
    fn exit_code_mapping_covers_exec_verify_startup_timeout_and_signals() {
        let base = ExitCodeInputs {
            interrupted_signal: None,
            startup_error_exit_code: None,
            startup_timed_out: false,
            verify_failed: false,
            verify_timed_out: false,
            exec_ran: false,
            exec_exit_code: None,
            exec_timed_out: false,
            exec_spawn_failed: false,
        };
        // Passing verify-only
        assert_eq!(compute_ci_exit_code(base), 0);
        // Verify failed
        assert_eq!(
            compute_ci_exit_code(ExitCodeInputs {
                verify_failed: true,
                ..base
            }),
            ExitCode::ReadyTimeout.as_i32()
        );
        // Startup failure propagates semantic exit code
        assert_eq!(
            compute_ci_exit_code(ExitCodeInputs {
                startup_error_exit_code: Some(ExitCode::ServiceExited.as_i32()),
                ..base
            }),
            7
        );
        // Global timeout during startup
        assert_eq!(
            compute_ci_exit_code(ExitCodeInputs {
                startup_timed_out: true,
                ..base
            }),
            ExitCode::ReadyTimeout.as_i32()
        );
        // Command exact exit code (including 128 + sig)
        assert_eq!(
            compute_ci_exit_code(ExitCodeInputs {
                exec_ran: true,
                exec_exit_code: Some(42),
                ..base
            }),
            42
        );
        assert_eq!(
            compute_ci_exit_code(ExitCodeInputs {
                exec_ran: true,
                exec_exit_code: Some(137),
                ..base
            }),
            137
        );
        // Interrupted by SIGINT (130) / SIGTERM (143)
        assert_eq!(
            compute_ci_exit_code(ExitCodeInputs {
                interrupted_signal: Some(2),
                exec_ran: true,
                exec_exit_code: Some(0),
                ..base
            }),
            130
        );
        assert_eq!(
            compute_ci_exit_code(ExitCodeInputs {
                interrupted_signal: Some(15),
                ..base
            }),
            143
        );
    }

    #[test]
    fn confirm_policy_enforces_deny_all_tty_only_and_allow_yes() {
        let protected = vec!["db=prod".to_string()];
        // Unprotected always proceeds.
        assert_eq!(
            check_confirm_policy("db=local", &[], ConfirmMode::DenyAll, None, false, false)
                .unwrap(),
            ConfirmationDecision::Proceed
        );
        // DenyAll always rejects even with TTY + --yes.
        let err = check_confirm_policy(
            "db=prod",
            &protected,
            ConfirmMode::DenyAll,
            Some("/etc/runtree/config.yaml"),
            true,
            true,
        )
        .unwrap_err();
        assert_eq!(err.code, "CONFIRMATION_DENIED");
        assert_eq!(err.exit_code, ExitCode::ConfirmationRequired.as_i32());
        assert_eq!(
            err.details.as_ref().and_then(|d| d.get("policySource")),
            Some(&json!("/etc/runtree/config.yaml"))
        );

        // TtyOnly rejects non-TTY even with --yes.
        let err = check_confirm_policy(
            "db=prod",
            &protected,
            ConfirmMode::TtyOnly,
            Some("~/.runtree/config.yaml"),
            true,
            false,
        )
        .unwrap_err();
        assert_eq!(err.code, "CONFIRMATION_REQUIRED");
        assert_eq!(
            check_confirm_policy(
                "db=prod",
                &protected,
                ConfirmMode::TtyOnly,
                None,
                false,
                true
            )
            .unwrap(),
            ConfirmationDecision::PromptInteractive
        );
        // Under TtyOnly, even `--yes` in a TTY requires explicit interactive confirmation.
        assert_eq!(
            check_confirm_policy(
                "db=prod",
                &protected,
                ConfirmMode::TtyOnly,
                None,
                true,
                true
            )
            .unwrap(),
            ConfirmationDecision::PromptInteractive
        );

        // AllowYes accepts --yes in non-TTY and rejects without --yes in non-TTY.
        assert_eq!(
            check_confirm_policy(
                "db=prod",
                &protected,
                ConfirmMode::AllowYes,
                None,
                true,
                false
            )
            .unwrap(),
            ConfirmationDecision::Proceed
        );
        let err = check_confirm_policy(
            "db=prod",
            &protected,
            ConfirmMode::AllowYes,
            None,
            false,
            false,
        )
        .unwrap_err();
        assert_eq!(err.code, "CONFIRMATION_REQUIRED");
    }

    #[test]
    fn junit_and_markdown_handle_aborted_services_synthetic_failures_multiline_and_backticks() {
        let sensitive = sample_sensitive();
        let report = CiReport {
            run_id: "rt-demo-main-1".into(),
            project: "demo`proj".into(),
            worktree: "main".into(),
            selection: "api=local,db=local".into(),
            preset: None,
            exit_code: 6,
            duration_ms: 500,
            interrupted_by_signal: None,
            timed_out: true,
            startup_ok: true,
            startup_duration_ms: 100,
            startup_error: None,
            services: vec![
                ServiceStartupOutcome {
                    service: "db".into(),
                    ok: true,
                    aborted: false,
                    action: "started".into(),
                    port: Some(5432),
                    url: None,
                    pid: Some(10),
                    duration_ms: 50,
                    error: None,
                },
                ServiceStartupOutcome {
                    service: "api".into(),
                    ok: false,
                    aborted: true,
                    action: "aborted".into(),
                    port: None,
                    url: None,
                    pid: None,
                    duration_ms: 0,
                    error: None,
                },
            ],
            verify_ok: false,
            verify_skipped: false,
            verify_duration_ms: 400,
            verify_checks: vec![],
            exec: None,
            failing_requests: vec![],
            junit_path: None,
            summary_markdown_path: None,
            diagnostics_dir: None,
        };

        // Non-zero exit with zero explicit failures must emit a synthetic failing testcase.
        let xml = render_junit_xml(&report, &sensitive);
        assert!(
            xml.contains("tests=\"3\" failures=\"1\" errors=\"0\""),
            "{xml}"
        );
        assert!(
            xml.contains("<skipped message=\"Aborted after earlier startup failure\"/>"),
            "{xml}"
        );
        assert!(
            xml.contains("classname=\"runtree.lifecycle\" name=\"run\""),
            "{xml}"
        );

        let md = render_summary_markdown(&report, &sensitive);
        assert!(md.contains("| `api` | aborted |"), "{md}");
        assert!(!md.contains("pass (aborted)"), "{md}");
        assert!(md.contains("demo\\`proj"), "{md}");

        // Multiline error messages must flatten newlines in XML message="..." attribute.
        let mut multi = sample_report();
        multi.services[1].error = Some("line one\nline two\r\nline three".into());
        let xml_multi = render_junit_xml(&multi, &sensitive);
        assert!(
            xml_multi.contains("message=\"line one line two line three\""),
            "{xml_multi}"
        );
        assert!(
            xml_multi.contains(">line one\nline two\r\nline three</failure>"),
            "{xml_multi}"
        );

        // Backticks inside Markdown code spans use multi-backtick fencing.
        let fenced = md_code("run `cmd` --flag", &sensitive);
        assert_eq!(fenced, "`` run `cmd` --flag ``");
    }

    #[test]
    fn short_temp_base_dir_rejects_group_or_world_writable_xdg() {
        let dir = EphemeralStateDir::create_in(Path::new("/tmp")).unwrap();
        let path = dir.path().to_path_buf();
        assert_eq!(select_short_temp_base_dir(Some(&path)), path);

        // Group/world-writable directory must be rejected in favor of /tmp.
        fs::set_permissions(&path, fs::Permissions::from_mode(0o777)).unwrap();
        assert_eq!(
            select_short_temp_base_dir(Some(&path)),
            PathBuf::from("/tmp")
        );
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    }
}
