use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Duration;
use tokio::process::Command;

use runtree_core::detector::{RuntimeSnapshot, build_workspace_snapshot};
use runtree_core::framework::preview_dry_run_command;
use runtree_core::resolver::{
    ENV_CMD_SCOPE_ROOT, ResolveOptions, contains_unallocated_port, env_cmd_scope_env,
    env_cmd_scope_override, env_cmd_scope_service, extract_live_allocated_ports, make_deployment_id,
    resolve_deployment, resolve_task, with_resolution_context,
};
use runtree_core::state::{clear_shared_owners, register_shared_owner, release_shared_owner};
use runtree_protocol::{
    EnsureProxyRequest, ExitCode, PaneKind, RepoContext, ResolvedDeployment, ResolvedExec,
    ResolvedLink, ResolvedService, ResolvedTask, RouteMode, RouteRegistrationSpec, RuntreeConfig,
    RuntreeError, RuntreeResult, ServiceOrigin, ServiceScope, ServiceState, SplitLaunchSpec,
    StartServiceRequest, StopServiceRequest, WorktreeInfo, scrub_text,
};

use crate::client::DaemonClient;
use crate::probes::{
    CommandTimeoutError, ReadyProbeContext, VerifyCheckResult, build_exec_command,
    build_interpreter_command, kill_child_process_group, run_command_with_timeout,
    run_verify_checks, wait_for_service_ready,
};

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceActionResult {
    pub service_id: String,
    pub action: String, // "started" | "reused" | "restarted" | "stopped" | "cleaned" | "kept-shared" | "kept-external"
    pub scope: ServiceScope,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<ServiceOrigin>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin_url: Option<String>,
    pub allocated_port: Option<u16>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub allocated_ports: BTreeMap<String, u16>,
    pub pid: Option<u32>,
    pub runner_pane_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effective_command: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub injected_flags: Vec<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskExecutionResult {
    pub task_id: String,
    pub cwd: String,
    pub command: String,
    pub exit_code: i32,
    pub duration_ms: u64,
    pub output: String,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecResult {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service: Option<String>,
    pub cwd: String,
    pub command: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell: Option<String>,
    pub exit_code: i32,
    pub duration_ms: u64,
    pub stdout: String,
    pub stderr: String,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StartDeploymentResult {
    pub deployment_id: String,
    pub worktree_slug: String,
    pub env_name: String,
    pub tasks_ran: Vec<TaskExecutionResult>,
    pub services: Vec<ServiceActionResult>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<ResolvedLink>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub verify_results: Vec<VerifyCheckResult>,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StopDeploymentResult {
    pub deployment_id: String,
    pub worktree_slug: String,
    pub env_name: String,
    pub cleaned_panes: usize,
    pub services: Vec<ServiceActionResult>,
}

#[derive(Debug, Clone, Default)]
pub struct StartOptions {
    pub wait_ready: bool,
    pub run_tasks: bool,
    pub run_verify: bool,
    /// When true, skips reusing already-running/external services and runs configured commands directly.
    pub no_reuse: bool,
    pub proxy_override: Option<bool>,
    /// Optional subset of service IDs to start (dependencies are included automatically).
    pub services: Vec<String>,
    /// Additional invoking-shell env variable names to forward (`--env-passthrough`).
    pub env_passthrough: Vec<String>,
    /// Emit concise progress notes on stderr when waiting on locks (interactive human mode).
    pub show_progress: bool,
    /// Force bypassing daemon RAM cache for `envCommand:` entries (`--refresh-env`).
    pub refresh_env: bool,
}

/// Evaluates all `envCommand:` entries active for `(config, worktree, env_name)` across
/// root, environment, enabled services, and environment overrides.
/// Uses the daemon's RAM-only cache when a `daemon_client` is provided, falling back to
/// direct in-process execution with zero plaintext secret files written to disk.
#[allow(clippy::too_many_arguments)]
pub async fn resolve_env_commands_for_config(
    config: &RuntreeConfig,
    repo_root: &str,
    worktree: &WorktreeInfo,
    env_name: &str,
    refresh: bool,
    allow_missing: bool,
    mut daemon_client: Option<&mut DaemonClient>,
) -> RuntreeResult<(BTreeMap<String, BTreeMap<String, String>>, Vec<String>)> {
    let Some(env_cfg) = config.environments.get(env_name) else {
        return Ok((BTreeMap::new(), Vec::new()));
    };

    let wt_path = Path::new(&worktree.path);
    let root_path = Path::new(repo_root);
    let mut specs = Vec::new();

    if let Some(ref ec) = config.env_command {
        specs.push((
            ENV_CMD_SCOPE_ROOT.to_string(),
            "envCommand".to_string(),
            worktree.path.clone(),
            None,
            ec,
        ));
    }
    if let Some(ref ec) = env_cfg.env_command {
        specs.push((
            env_cmd_scope_env(env_name),
            format!("environments.{env_name}.envCommand"),
            worktree.path.clone(),
            None,
            ec,
        ));
    }
    for svc_id in &env_cfg.services {
        let Some(base_svc) = config.services.get(svc_id) else {
            continue;
        };
        let base_root = match base_svc.scope {
            ServiceScope::Shared => root_path,
            ServiceScope::Worktree => wt_path,
        };
        let svc_cwd = if base_svc.dir == "." {
            base_root.to_string_lossy().to_string()
        } else {
            base_root.join(&base_svc.dir).to_string_lossy().to_string()
        };
        if let Some(ref ec) = base_svc.env_command {
            specs.push((
                env_cmd_scope_service(svc_id),
                format!("services.{svc_id}.envCommand"),
                svc_cwd.clone(),
                Some(svc_id.as_str()),
                ec,
            ));
        }
        if let Some(ec) = env_cfg
            .service_overrides
            .get(svc_id)
            .and_then(|o| o.env_command.as_ref())
        {
            specs.push((
                env_cmd_scope_override(env_name, svc_id),
                format!("environments.{env_name}.serviceOverrides.{svc_id}.envCommand"),
                svc_cwd,
                Some(svc_id.as_str()),
                ec,
            ));
        }
    }

    if specs.is_empty() {
        return Ok((BTreeMap::new(), Vec::new()));
    }

    let caller_path = std::env::var("PATH").ok();
    let caller_env: BTreeMap<String, String> = std::env::vars().collect();
    // Include inherited inputs without storing the caller's secrets in cache keys.
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    caller_env.hash(&mut hasher);
    let caller_fingerprint = hasher.finish();
    let mut out: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let mut missing: Vec<String> = Vec::new();

    for (scope_key, label, cwd, service_id, ec) in specs {
        let context = |err| with_resolution_context(
            err, worktree, env_name, service_id, &label, "envCommand",
        );
        let ttl_ms = runtree_protocol::parse_duration_ms(ec.ttl()).map_err(context)?;
        let timeout_ms = runtree_protocol::parse_duration_ms(ec.timeout()).map_err(context)?;
        // Even an opaque executable can read relative files in its working directory.
        let cache_key = serde_json::json!([
            repo_root, cwd, env_name, scope_key, ec.command(), ec.shell(), ec.format(),
            ttl_ms, caller_fingerprint
        ]).to_string();

        let eval_res = if let Some(client) = daemon_client.as_deref_mut() {
            client
                .eval_env_command(
                    cache_key,
                    ec.command().to_string(),
                    ec.shell().map(str::to_string),
                    cwd,
                    ec.format(),
                    ttl_ms,
                    timeout_ms,
                    refresh,
                    caller_path.clone(),
                    caller_env.clone(),
                    ec.hint().map(str::to_string),
                )
                .await
                .map(|(vars, _cached, _fetched)| vars)
        } else {
            crate::probes::eval_env_command_direct(
                ec.command(),
                ec.shell(),
                &cwd,
                ec.format(),
                timeout_ms,
                caller_path.as_deref(),
                &caller_env,
                ec.hint(),
            )
            .await
        };

        match eval_res {
            Ok(vars) => {
                out.insert(scope_key, vars);
            }
            Err(err) => {
                if allow_missing || !ec.is_required() {
                    missing.push(format!("{label}: {}", err.message));
                } else {
                    return Err(context(err));
                }
            }
        }
    }

    Ok((out, missing))
}

#[derive(Debug, Clone, Default)]
pub struct StopOptions {
    pub include_shared: bool,
    pub force: bool,
    /// Optional subset of service IDs to stop (empty stops the entire deployment).
    pub services: Vec<String>,
    /// Emit concise per-service stopping progress on stderr (interactive human mode).
    pub show_progress: bool,
}

const START_LOCK_WAIT_MS: u64 = 30_000;

fn lock_key(repo_root: &str, deployment: &str) -> String {
    format!("{repo_root}::{deployment}")
}

async fn acquire_op_lock_with_notice(
    client: &mut DaemonClient,
    key: &str,
    op: &str,
    wait_ms: u64,
    show_progress: bool,
) -> RuntreeResult<()> {
    if wait_ms == 0 {
        return client.acquire_op_lock(key, op, 0).await;
    }
    match client.acquire_op_lock(key, op, 0).await {
        Ok(()) => Ok(()),
        Err(err) if err.code == "DEPLOYMENT_BUSY" => {
            if show_progress {
                let holding = err
                    .details
                    .as_ref()
                    .and_then(|d| d.get("holdingOp"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("operation");
                eprintln!("  waiting for in-flight `{holding}` on {key}...");
            }
            client.acquire_op_lock(key, op, wait_ms).await
        }
        Err(err) => Err(err),
    }
}

/// Partitions `svcs` into reverse-topological stop waves: wave 0 has no dependents in the set,
/// wave 1 is depended on only by wave 0, etc. Services within the same wave can stop concurrently.
fn compute_reverse_stop_waves<'a>(svcs: &[&'a ResolvedService]) -> Vec<Vec<&'a ResolvedService>> {
    let mut remaining: Vec<&'a ResolvedService> = svcs.to_vec();
    let mut waves: Vec<Vec<&'a ResolvedService>> = Vec::new();
    while !remaining.is_empty() {
        let mut depended_on: BTreeSet<&str> = BTreeSet::new();
        for s in &remaining {
            for dep in &s.depends_on {
                depended_on.insert(dep.as_str());
            }
        }
        let mut wave = Vec::new();
        let mut next_remaining = Vec::new();
        for s in remaining {
            if !depended_on.contains(s.id.as_str()) {
                wave.push(s);
            } else {
                next_remaining.push(s);
            }
        }
        if wave.is_empty() {
            // Cycle safeguard: stop remaining in reverse order
            next_remaining.reverse();
            waves.push(next_remaining);
            break;
        }
        waves.push(wave);
        remaining = next_remaining;
    }
    waves
}

fn validate_requested_services(
    resolved: &ResolvedDeployment,
    requested: &[String],
) -> RuntreeResult<()> {
    let available: Vec<&str> = resolved.services.iter().map(|s| s.id.as_str()).collect();
    for id in requested {
        if !available.contains(&id.as_str()) {
            return Err(RuntreeError::new(
                "SERVICE_NOT_FOUND",
                format!(
                    "Service \"{id}\" is not enabled in environment \"{}\"",
                    resolved.env_name
                ),
                ExitCode::NotFound,
            )
            .with_hint(format!("Available services: {}", available.join(", "))));
        }
    }
    Ok(())
}

/// Expands `requested` transitively across `depends_on` within `resolved.services`.
pub fn expand_services_with_deps(
    resolved: &ResolvedDeployment,
    requested: &[String],
) -> RuntreeResult<BTreeSet<String>> {
    validate_requested_services(resolved, requested)?;
    let mut selected: BTreeSet<String> = BTreeSet::new();
    let mut stack: Vec<String> = requested.to_vec();
    while let Some(id) = stack.pop() {
        if selected.insert(id.clone()) {
            if let Some(svc) = resolved.services.iter().find(|s| s.id == id) {
                for dep in &svc.depends_on {
                    if !selected.contains(dep) {
                        stack.push(dep.clone());
                    }
                }
            }
        }
    }
    Ok(selected)
}

/// Executes a resolved one-shot task (`runtree run <task>` or `beforeStart`) to completion.
pub async fn execute_task(task: &ResolvedTask) -> RuntreeResult<TaskExecutionResult> {
    let started = std::time::Instant::now();
    let mut cmd = if let Some(ref file_path) = task.file {
        let p = Path::new(file_path);
        if !p.is_file() {
            return Err(RuntreeError::new(
                "TASK_FILE_NOT_FOUND",
                format!("Task \"{}\" script file not found: {file_path}", task.id),
                ExitCode::NotFound,
            ));
        }
        use std::os::unix::fs::PermissionsExt;
        let is_exec = std::fs::metadata(p)
            .map(|m| (m.permissions().mode() & 0o111) != 0)
            .unwrap_or(false);
        if is_exec {
            Command::new(p)
        } else {
            let ext = p
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let interpreter = match ext.as_str() {
                "mjs" | "js" | "cjs" => "node",
                "py" => "python3",
                "rb" => "ruby",
                "bash" => "bash",
                _ => "/bin/sh",
            };
            let mut c = Command::new(interpreter);
            c.arg(p);
            c
        }
    } else {
        build_interpreter_command(task.shell.as_deref(), &task.command)
    };
    cmd.current_dir(&task.cwd).envs(&task.env);

    let output = run_command_with_timeout(cmd, Duration::from_millis(task.timeout_ms))
        .await
        .map_err(|e| match e {
            CommandTimeoutError::Spawn(err) => RuntreeError::new(
                "TASK_SPAWN_FAILED",
                format!("Failed to start task \"{}\": {err}", task.id),
                ExitCode::GeneralError,
            ),
            CommandTimeoutError::TimedOut => RuntreeError::new(
                "TASK_TIMEOUT",
                format!(
                    "Task \"{}\" timed out after {}ms",
                    task.id, task.timeout_ms
                ),
                ExitCode::ReadyTimeout,
            ),
            CommandTimeoutError::Wait(err) => RuntreeError::new(
                "TASK_WAIT_ERROR",
                format!("Failed waiting on task \"{}\": {err}", task.id),
                ExitCode::GeneralError,
            ),
        })?;

    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let scrubbed = scrub_text(combined.trim());
    let code = output.status.code().unwrap_or(1);
    let duration_ms = started.elapsed().as_millis() as u64;

    if !output.status.success() {
        return Err(RuntreeError::new(
            "TASK_FAILED",
            format!("Task \"{}\" exited with code {code}", task.id),
            ExitCode::ServiceExited,
        )
        .with_detail("task", serde_json::json!(task.id))
        .with_detail("processExitCode", serde_json::json!(code))
        .with_detail("output", serde_json::json!(scrubbed)));
    }

    Ok(TaskExecutionResult {
        task_id: task.id.clone(),
        cwd: task.cwd.clone(),
        command: task.command.clone(),
        exit_code: code,
        duration_ms,
        output: scrubbed,
    })
}

fn exit_status_to_code(status: std::process::ExitStatus) -> i32 {
    if let Some(code) = status.code() {
        return code;
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(sig) = status.signal() {
            return 128 + sig;
        }
    }
    1
}

/// Runs an ad-hoc `runtree exec` command with inherited stdin/stdout/stderr (transparent passthrough,
/// preserving TTY colors, interactivity, pipe composability, and exact child exit codes `0..255`).
/// When `timeout_ms` is `Some`, spawns in its own process group and reaps the full tree on timeout.
pub async fn execute_adhoc_passthrough(
    exec: &ResolvedExec,
    timeout_ms: Option<u64>,
) -> RuntreeResult<i32> {
    let mut cmd = build_exec_command(exec);
    let display_cmd = exec.command.join(" ");

    match timeout_ms {
        None => {
            let status = cmd.status().await.map_err(|e| {
                RuntreeError::new(
                    "EXEC_SPAWN_FAILED",
                    format!("Failed to execute `{display_cmd}` in {}: {e}", exec.cwd),
                    ExitCode::GeneralError,
                )
                .with_hint(
                    "Verify the binary is installed and on PATH (run `runtree doctor --services`).",
                )
            })?;
            Ok(exit_status_to_code(status))
        }
        Some(ms) => {
            cmd.kill_on_drop(true);
            #[cfg(unix)]
            cmd.process_group(0);
            let mut child = cmd.spawn().map_err(|e| {
                RuntreeError::new(
                    "EXEC_SPAWN_FAILED",
                    format!("Failed to execute `{display_cmd}` in {}: {e}", exec.cwd),
                    ExitCode::GeneralError,
                )
                .with_hint(
                    "Verify the binary is installed and on PATH (run `runtree doctor --services`).",
                )
            })?;
            let child_pid = child.id();
            match tokio::time::timeout(Duration::from_millis(ms), child.wait()).await {
                Ok(Ok(status)) => Ok(exit_status_to_code(status)),
                Ok(Err(e)) => Err(RuntreeError::new(
                    "EXEC_WAIT_ERROR",
                    format!("Failed waiting on `{display_cmd}`: {e}"),
                    ExitCode::GeneralError,
                )),
                Err(_) => {
                    if let Some(pid) = child_pid {
                        kill_child_process_group(pid, nix::sys::signal::Signal::SIGTERM);
                    }
                    let exited = matches!(
                        tokio::time::timeout(Duration::from_millis(200), child.wait()).await,
                        Ok(Ok(_))
                    );
                    if !exited {
                        if let Some(pid) = child_pid {
                            kill_child_process_group(pid, nix::sys::signal::Signal::SIGKILL);
                        }
                        let _ = child.kill().await;
                        let _ = child.wait().await;
                    }
                    Err(RuntreeError::new(
                        "EXEC_TIMEOUT",
                        format!("Command `{display_cmd}` timed out after {ms}ms"),
                        ExitCode::ReadyTimeout,
                    )
                    .with_detail("command", serde_json::json!(exec.command))
                    .with_detail("cwd", serde_json::json!(exec.cwd))
                    .with_hint("Pass a larger `--timeout <duration>` (e.g. `--timeout 5m`) if this command is expected to run longer."))
                }
            }
        }
    }
}

/// Runs an ad-hoc `runtree exec --json` command capturing bounded, secret-scrubbed `stdout` and `stderr`
/// separately, reaping the full child process group on timeout.
pub async fn execute_adhoc_captured(
    exec: &ResolvedExec,
    timeout_ms: u64,
) -> RuntreeResult<ExecResult> {
    let started = std::time::Instant::now();
    let cmd = build_exec_command(exec);
    let display_cmd = exec.command.join(" ");

    let output = run_command_with_timeout(cmd, Duration::from_millis(timeout_ms))
        .await
        .map_err(|e| match e {
            CommandTimeoutError::Spawn(err) => RuntreeError::new(
                "EXEC_SPAWN_FAILED",
                format!("Failed to execute `{display_cmd}` in {}: {err}", exec.cwd),
                ExitCode::GeneralError,
            )
            .with_hint(
                "Verify the binary is installed and on PATH (run `runtree doctor --services`).",
            ),
            CommandTimeoutError::TimedOut => RuntreeError::new(
                "EXEC_TIMEOUT",
                format!("Command `{display_cmd}` timed out after {timeout_ms}ms"),
                ExitCode::ReadyTimeout,
            )
            .with_detail("command", serde_json::json!(exec.command))
            .with_detail("cwd", serde_json::json!(exec.cwd))
            .with_hint("Pass a larger `--timeout <duration>` (e.g. `--timeout 10m`) if this command is expected to run longer."),
            CommandTimeoutError::Wait(err) => RuntreeError::new(
                "EXEC_WAIT_ERROR",
                format!("Failed waiting on `{display_cmd}`: {err}"),
                ExitCode::GeneralError,
            ),
        })?;

    let stdout_clean = scrub_text(String::from_utf8_lossy(&output.stdout).trim_end_matches('\n'));
    let stderr_clean = scrub_text(String::from_utf8_lossy(&output.stderr).trim_end_matches('\n'));
    let code = exit_status_to_code(output.status);
    let duration_ms = started.elapsed().as_millis() as u64;

    if !output.status.success() {
        return Err(RuntreeError::new(
            "EXEC_FAILED",
            format!("Command `{display_cmd}` exited with code {code}"),
            ExitCode::ServiceExited,
        )
        .with_detail("service", serde_json::json!(exec.service_id))
        .with_detail("cwd", serde_json::json!(exec.cwd))
        .with_detail("command", serde_json::json!(exec.command))
        .with_detail("shell", serde_json::json!(exec.shell))
        .with_detail("processExitCode", serde_json::json!(code))
        .with_detail("durationMs", serde_json::json!(duration_ms))
        .with_detail("stdout", serde_json::json!(stdout_clean))
        .with_detail("stderr", serde_json::json!(stderr_clean)));
    }

    Ok(ExecResult {
        service: exec.service_id.clone(),
        cwd: exec.cwd.clone(),
        command: exec.command.clone(),
        shell: exec.shell.clone(),
        exit_code: code,
        duration_ms,
        stdout: stdout_clean,
        stderr: stderr_clean,
    })
}

/// Pre-allocates loopback ports for all routed HTTP services AND arbitrary named TCP `ports:`
/// in a deployment so cross-service templates (`{{ services.<id>.internalUrl }}`, `{{ services.<id>.port }}`,
/// `{{ services.<id>.ports.<name> }}`) resolve to concrete ports before any service starts.
/// Preserves live ports of already-running services unless explicitly listed in `force_fresh_ids`.
async fn prepare_allocated_ports(
    client: &mut DaemonClient,
    existing_routes: &[runtree_protocol::RouteInfo],
    existing_panes: &[runtree_protocol::PaneInfo],
    initial: &ResolvedDeployment,
    repo_root: &str,
    worktree_slug: &str,
    env_name: &str,
    force_fresh_ids: &BTreeSet<&str>,
) -> RuntreeResult<(BTreeMap<String, u16>, BTreeMap<(String, String), u16>)> {
    let mut route_ports = BTreeMap::new();
    let mut named_ports = BTreeMap::new();
    let mut needs_route_alloc: Vec<String> = Vec::new();
    let mut needs_named_alloc: Vec<(String, String)> = Vec::new();

    for svc in &initial.services {
        if let Some(ref route) = svc.route {
            if let Some(fixed) = route.app_port {
                route_ports.insert(svc.id.clone(), fixed);
            } else if !force_fresh_ids.contains(svc.id.as_str()) {
                let live_route_port = existing_routes
                    .iter()
                    .find(|r| {
                        r.repo_root == repo_root
                            && r.env_name == env_name
                            && r.service_id == svc.id
                            && (svc.scope == ServiceScope::Shared || r.worktree_slug == worktree_slug)
                    })
                    .map(|r| r.target_port)
                    .or_else(|| {
                        existing_panes
                            .iter()
                            .find(|p| {
                                p.running
                                    && p.kind == PaneKind::Runner
                                    && p.repo_root == repo_root
                                    && p.env_name == env_name
                                    && p.service_id == svc.id
                                    && (svc.scope == ServiceScope::Shared
                                        || p.worktree_slug == worktree_slug)
                            })
                            .and_then(|p| p.route_port)
                    });
                if let Some(live_port) = live_route_port {
                    route_ports.insert(svc.id.clone(), live_port);
                } else {
                    needs_route_alloc.push(svc.id.clone());
                }
            } else {
                needs_route_alloc.push(svc.id.clone());
            }
        }

        if !svc.named_ports.is_empty() {
            let live_pane_ports = if !force_fresh_ids.contains(svc.id.as_str()) {
                existing_panes
                    .iter()
                    .find(|p| {
                        p.running
                            && p.kind == PaneKind::Runner
                            && p.repo_root == repo_root
                            && p.env_name == env_name
                            && p.service_id == svc.id
                            && (svc.scope == ServiceScope::Shared
                                || p.worktree_slug == worktree_slug)
                    })
                    .map(|p| &p.allocated_ports)
            } else {
                None
            };

            for (pname, fixed_opt) in &svc.named_ports {
                if let Some(fixed) = fixed_opt {
                    named_ports.insert((svc.id.clone(), pname.clone()), *fixed);
                } else if let Some(live_p) = live_pane_ports.and_then(|m| m.get(pname).copied()) {
                    named_ports.insert((svc.id.clone(), pname.clone()), live_p);
                } else {
                    needs_named_alloc.push((svc.id.clone(), pname.clone()));
                }
            }
        }
    }

    let total_needed = needs_route_alloc.len() + needs_named_alloc.len();
    if total_needed > 0 {
        let mut fresh = client.allocate_ports(total_needed).await?.into_iter();
        for svc_id in needs_route_alloc {
            if let Some(port) = fresh.next() {
                route_ports.insert(svc_id, port);
            }
        }
        for key in needs_named_alloc {
            if let Some(port) = fresh.next() {
                named_ports.insert(key, port);
            }
        }
    }

    Ok((route_ports, named_ports))
}

/// Starts a full `(worktree, environment)` deployment:
/// ensures the background daemon + built-in reverse proxy are up, respects topological `dependsOn`,
/// executes `beforeStart` tasks, ref-counts/reuses `scope: shared` services, and races `ready` probes
/// against instant fail-fast crash events.
pub async fn start_deployment(
    ctx: &RepoContext,
    config: &RuntreeConfig,
    _config_path: &Path,
    worktree: &WorktreeInfo,
    env_name: &str,
    opts: &StartOptions,
) -> RuntreeResult<StartDeploymentResult> {
    let initial = resolve_deployment(
        config,
        worktree,
        env_name,
        &ctx.repo_root,
        &ResolveOptions {
            proxy_override: opts.proxy_override,
            allow_missing_required_env: true,
            ..Default::default()
        },
    )?;

    start_prepared(ctx, config, &initial, opts, None).await
}

/// A full restart preflights its inputs before stopping anything. Carry those
/// inputs through port allocation without evaluating envCommand a second time.
async fn start_prepared(
    ctx: &RepoContext,
    config: &RuntreeConfig,
    initial: &ResolvedDeployment,
    opts: &StartOptions,
    preflight: Option<ResolveOptions>,
) -> RuntreeResult<StartDeploymentResult> {
    let worktree = &initial.worktree;
    let env_name = initial.env_name.as_str();
    let selected_ids: Option<BTreeSet<String>> = if opts.services.is_empty() {
        None
    } else {
        Some(expand_services_with_deps(initial, &opts.services)?)
    };

    let mut client = DaemonClient::connect_or_spawn().await?;

    let dep_lock = lock_key(&ctx.repo_root, &initial.deployment_id);
    let shared_lock = lock_key(&ctx.repo_root, &initial.shared_deployment_id);
    acquire_op_lock_with_notice(
        &mut client,
        &dep_lock,
        "start",
        START_LOCK_WAIT_MS,
        opts.show_progress,
    )
    .await?;

    // Serialize port selection as well as launch: another worktree may have
    // allocated shared ports while this one waited for the lock.
    let last_shared = initial.services.iter().rev().find(|s| {
        s.scope == ServiceScope::Shared
            && selected_ids.as_ref().is_none_or(|ids| ids.contains(&s.id))
    }).map(|s| &s.id);
    if last_shared.is_some() {
        acquire_op_lock_with_notice(
            &mut client, &shared_lock, "start", START_LOCK_WAIT_MS, opts.show_progress,
        ).await?;
    }
    let panes = client.list_panes().await?;
    let routes = client.list_routes().await?;

    let (allocated_ports, allocated_named_ports) = prepare_allocated_ports(
        &mut client,
        &routes,
        &panes,
        initial,
        &ctx.repo_root,
        &worktree.slug,
        env_name,
        &BTreeSet::new(),
    )
    .await?;

    let mut inputs = match preflight {
        Some(inputs) => inputs,
        None => {
            let (env_command_values, missing_env_commands) = resolve_env_commands_for_config(
                config,
                &ctx.repo_root,
                worktree,
                env_name,
                opts.refresh_env,
                false,
                Some(&mut client),
            )
            .await?;
            ResolveOptions {
                env_command_values,
                missing_env_commands,
                ..Default::default()
            }
        }
    };
    inputs.proxy_override = opts.proxy_override;
    inputs.allocated_ports = allocated_ports;
    inputs.allocated_named_ports = allocated_named_ports;

    let resolved = resolve_deployment(config, worktree, env_name, &ctx.repo_root, &inputs)?;

    let target_services: Vec<&ResolvedService> = resolved
        .services
        .iter()
        .filter(|s| {
            selected_ids
                .as_ref()
                .map(|set| set.contains(&s.id))
                .unwrap_or(true)
        })
        .collect();

    // Ensure built-in reverse proxy is running ONLY when at least one targeted service uses `mode: proxy`
    if resolved.routing_enabled
        && target_services.iter().any(|s| {
            s.route
                .as_ref()
                .map(|r| r.mode == RouteMode::Proxy)
                .unwrap_or(false)
        })
    {
        client
            .ensure_proxy(EnsureProxyRequest {
                https: resolved.routing_https,
                port: resolved.routing_port,
                bind: Some(resolved.routing_bind.clone()),
                tld: Some(resolved.routing_tld.clone()),
                cert_path: resolved.routing_cert.clone(),
                key_path: resolved.routing_key.clone(),
            })
            .await?;
    }

    let existing_dep =
        RuntimeSnapshot::capture(config, &ctx.repo_root, &panes, &routes).evaluate(&resolved);

    let owner_tag = format!("{}@{}", worktree.slug, env_name);
    let mut actions = Vec::new();
    let mut tasks_ran = Vec::new();
    let mut completed_tasks: BTreeSet<String> = BTreeSet::new();

    for svc in target_services {
        let existing_svc = existing_dep
            .services
            .iter()
            .find(|s| s.id == svc.id);

        // Reuse running/external shared services (and already-running worktree services) unless --no-reuse
        if !opts.no_reuse {
            if let Some(ex) = existing_svc {
                let already_up = matches!(ex.state, ServiceState::Running | ServiceState::External);
                if already_up {
                    if opts.wait_ready {
                        if let Some(ready) = &svc.ready {
                            let runner = ex.panes.iter().find(|p| {
                                ex.origin == ServiceOrigin::Runtree && p.kind == PaneKind::Runner
                            });
                            wait_for_service_ready(&ReadyProbeContext {
                                service_id: &svc.id,
                                runner_pane_id: runner.map(|p| p.pane_id.as_str()),
                                runner_pid: ex.pid,
                                allocated_port: ex.port,
                                proxy_port: Some(resolved.routing_port),
                                proxy_https: resolved.routing_https,
                                route_hostname: svc.route.as_ref().map(|r| r.hostname.as_str()),
                                public_url: svc.route.as_ref().and_then(|r| r.public_url.as_deref())
                                    .or(resolved.routing_public_url.as_deref()),
                                routing_tld: &resolved.routing_tld,
                                cwd: &svc.cwd,
                                env: &svc.env,
                                ready,
                            }).await?;
                        }
                    }
                    if svc.scope == ServiceScope::Shared && ex.origin == ServiceOrigin::Runtree {
                        let _ = register_shared_owner(&ctx.repo_root, env_name, &svc.id, &owner_tag);
                    }
                    let reuse_note = if ex.origin == ServiceOrigin::External {
                        match ex.pid {
                            Some(pid) => format!(
                                "reused external PID {pid} — config command not executed"
                            ),
                            None => "reused external process — config command not executed".to_string(),
                        }
                    } else {
                        "already running in runtree".to_string()
                    };
                    let live_url = ex
                        .url
                        .clone()
                        .or_else(|| svc.route.as_ref().map(|r| r.url.clone()))
                        .or_else(|| {
                            svc.links
                                .iter()
                                .find(|l| !contains_unallocated_port(&l.url))
                                .map(|l| l.url.clone())
                        });
                    actions.push(ServiceActionResult {
                        service_id: svc.id.clone(),
                        action: "reused".into(),
                        scope: svc.scope,
                        origin: Some(ex.origin),
                        note: Some(reuse_note),
                        url: live_url,
                        origin_url: ex
                            .origin_url
                            .clone()
                            .or_else(|| svc.route.as_ref().map(|r| r.origin.clone())),
                        allocated_port: ex
                            .port
                            .or_else(|| svc.allocated_ports.values().next().copied()),
                        allocated_ports: if !ex.allocated_ports.is_empty() {
                            ex.allocated_ports.clone()
                        } else {
                            svc.allocated_ports.clone()
                        },
                        pid: ex.pid,
                        runner_pane_id: ex
                            .panes
                            .iter()
                            .find(|p| p.kind == PaneKind::Runner)
                            .map(|p| p.pane_id.clone()),
                        effective_command: None,
                        injected_flags: vec![],
                    });
                    if last_shared == Some(&svc.id) {
                        let _ = client.release_op_lock(&shared_lock).await;
                    }
                    continue;
                }
            }
        }

        // Run `beforeStart` one-shot tasks (once per deployment start)
        if opts.run_tasks {
            for task_id in &svc.before_start {
                if completed_tasks.insert(task_id.clone()) {
                    let task = resolve_task(config, &resolved, task_id)?;
                    let res = execute_task(&task).await?;
                    tasks_ran.push(res);
                }
            }
        }

        let start_req = build_start_service_request(&resolved, svc, &opts.env_passthrough);
        let started = client.start_service(start_req).await?;

        if svc.scope == ServiceScope::Shared {
            let _ = register_shared_owner(&ctx.repo_root, env_name, &svc.id, &owner_tag);
        }

        let runner_pid = started
            .panes
            .iter()
            .find(|p| p.pane_id == started.runner_pane_id)
            .and_then(|p| p.pid);

        let effective_allocated_port = started.allocated_port.or_else(|| {
            if svc.allocated_ports.len() == 1 {
                svc.allocated_ports.values().next().copied()
            } else {
                None
            }
        });

        if opts.wait_ready {
            if let Some(ref ready) = svc.ready {
                wait_for_service_ready(&ReadyProbeContext {
                    service_id: &svc.id,
                    runner_pane_id: Some(&started.runner_pane_id),
                    runner_pid,
                    allocated_port: effective_allocated_port,
                    proxy_port: Some(resolved.routing_port),
                    proxy_https: resolved.routing_https,
                    route_hostname: svc.route.as_ref().map(|r| r.hostname.as_str()),
                    public_url: svc
                        .route
                        .as_ref()
                        .and_then(|r| r.public_url.as_deref())
                        .or(resolved.routing_public_url.as_deref()),
                    routing_tld: &resolved.routing_tld,
                    cwd: &svc.cwd,
                    env: &svc.env,
                    ready,
                })
                .await?;
            }

            // Run `afterReady` one-shot tasks (e.g. `seed`) after the service passes readiness
            if opts.run_tasks {
                for task_id in &svc.after_ready {
                    if completed_tasks.insert(task_id.clone()) {
                        let task = resolve_task(config, &resolved, task_id)?;
                        let res = execute_task(&task).await?;
                        tasks_ran.push(res);
                    }
                }
            }
        }

        if last_shared == Some(&svc.id) {
            let _ = client.release_op_lock(&shared_lock).await;
        }

        let (eff_cmd, _, injected_flags) = preview_dry_run_command(svc);
        let effective_command = if !injected_flags.is_empty() {
            Some(eff_cmd)
        } else {
            None
        };

        let started_url = started
            .route
            .as_ref()
            .map(|r| r.url.clone())
            .or_else(|| svc.route.as_ref().map(|r| r.url.clone()))
            .or_else(|| {
                svc.links
                    .iter()
                    .find(|l| !contains_unallocated_port(&l.url))
                    .map(|l| l.url.clone())
            });

        actions.push(ServiceActionResult {
            service_id: svc.id.clone(),
            action: "started".into(),
            scope: svc.scope,
            origin: Some(ServiceOrigin::Runtree),
            note: None,
            url: started_url,
            origin_url: svc.route.as_ref().map(|r| r.origin.clone()),
            allocated_port: started
                .allocated_port
                .or_else(|| svc.allocated_ports.values().next().copied()),
            allocated_ports: svc.allocated_ports.clone(),
            pid: runner_pid,
            runner_pane_id: Some(started.runner_pane_id),
            effective_command,
            injected_flags,
        });
    }

    let _ = client.release_op_lock(&dep_lock).await;

    let verify_results =
        if opts.run_verify && opts.services.is_empty() && !resolved.verify.is_empty() {
            let checks = run_verify_checks(&resolved).await;
            let failed_count = checks.iter().filter(|c| !c.ok).count();
            if failed_count > 0 {
                let first_err = checks
                    .iter()
                    .find(|c| !c.ok)
                    .map(|c| {
                        format!(
                            "{}: {}",
                            c.id,
                            c.error.as_deref().unwrap_or("verification check failed")
                        )
                    })
                    .unwrap_or_default();
                return Err(RuntreeError::new(
                    "VERIFY_FAILED",
                    format!(
                        "Post-start verification failed ({failed_count}/{} checks failed): {first_err}",
                        checks.len()
                    ),
                    ExitCode::ReadyTimeout,
                )
                .with_detail("checks", serde_json::json!(checks))
                .with_detail("services", serde_json::json!(actions))
                .with_hint(
                    "Services remain running — inspect logs with `runtree logs <service> --plain --grep error`, fix the issue, and re-run `runtree verify`.",
                ));
            }
            checks
        } else {
            vec![]
        };

    Ok(StartDeploymentResult {
        deployment_id: resolved.deployment_id,
        worktree_slug: worktree.slug.clone(),
        env_name: env_name.to_string(),
        tasks_ran,
        services: actions,
        links: resolved.links,
        verify_results,
    })
}

/// Restarts specific service(s) (or entire deployment when `services` is empty).
pub async fn restart_service_or_deployment(
    ctx: &RepoContext,
    config: &RuntreeConfig,
    config_path: &Path,
    worktree: &WorktreeInfo,
    env_name: &str,
    services: &[String],
    wait_ready: bool,
) -> RuntreeResult<StartDeploymentResult> {
    restart_service_or_deployment_with_refresh(
        ctx,
        config,
        config_path,
        worktree,
        env_name,
        services,
        wait_ready,
        false,
    )
    .await
}

/// Restarts specific service(s) (or entire deployment when `services` is empty),
/// optionally bypassing the daemon RAM cache for `envCommand:` entries (`refresh_env`).
#[allow(clippy::too_many_arguments)]
pub async fn restart_service_or_deployment_with_refresh(
    ctx: &RepoContext,
    config: &RuntreeConfig,
    config_path: &Path,
    worktree: &WorktreeInfo,
    env_name: &str,
    services: &[String],
    wait_ready: bool,
    refresh_env: bool,
) -> RuntreeResult<StartDeploymentResult> {
    let initial = resolve_deployment(
        config,
        worktree,
        env_name,
        &ctx.repo_root,
        &ResolveOptions {
            allow_missing_required_env: true,
            ..Default::default()
        },
    )?;
    let mut client = DaemonClient::connect_or_spawn().await?;

    if !services.is_empty() {
        validate_requested_services(&initial, services)?;
        let dep_lock = lock_key(&ctx.repo_root, &initial.deployment_id);
        acquire_op_lock_with_notice(
            &mut client,
            &dep_lock,
            "restart",
            START_LOCK_WAIT_MS,
            false,
        )
        .await?;
        let wanted: BTreeSet<&str> = services.iter().map(String::as_str).collect();
        let existing_routes = client.list_routes().await.unwrap_or_default();
        let existing_panes = client.list_panes().await.unwrap_or_default();
        let (allocated_ports, allocated_named_ports) = prepare_allocated_ports(
            &mut client,
            &existing_routes,
            &existing_panes,
            &initial,
            &ctx.repo_root,
            &worktree.slug,
            env_name,
            &wanted,
        )
        .await?;
        let (env_command_values, missing_env_commands) = resolve_env_commands_for_config(
            config,
            &ctx.repo_root,
            worktree,
            env_name,
            refresh_env,
            false,
            Some(&mut client),
        )
        .await?;
        let resolved = resolve_deployment(
            config,
            worktree,
            env_name,
            &ctx.repo_root,
            &ResolveOptions {
                allocated_ports,
                allocated_named_ports,
                env_command_values,
                missing_env_commands,
                ..Default::default()
            },
        )?;
        let targets: Vec<&ResolvedService> = resolved
            .services
            .iter()
            .filter(|s| wanted.contains(s.id.as_str()))
            .collect();

        if resolved.routing_enabled
            && targets.iter().any(|s| {
                s.route
                    .as_ref()
                    .map(|r| r.mode == RouteMode::Proxy)
                    .unwrap_or(false)
            })
        {
            client
                .ensure_proxy(EnsureProxyRequest {
                    https: resolved.routing_https,
                    port: resolved.routing_port,
                    bind: Some(resolved.routing_bind.clone()),
                    tld: Some(resolved.routing_tld.clone()),
                    cert_path: resolved.routing_cert.clone(),
                    key_path: resolved.routing_key.clone(),
                })
                .await?;
        }

        let mut results = Vec::new();
        for svc in targets {
            let shared_lock = lock_key(&ctx.repo_root, &resolved.shared_deployment_id);
            if svc.scope == ServiceScope::Shared {
                acquire_op_lock_with_notice(&mut client, &shared_lock, "restart", START_LOCK_WAIT_MS, false).await?;
            }
            let eff_dep_id = match svc.scope {
                ServiceScope::Shared => resolved.shared_deployment_id.clone(),
                ServiceScope::Worktree => resolved.deployment_id.clone(),
            };
            client
                .stop_service(StopServiceRequest {
                    repo_root: ctx.repo_root.clone(),
                    deployment_id: eff_dep_id,
                    service_id: svc.id.clone(),
                    force: false,
                })
                .await?;

            let started = client
                .start_service(build_start_service_request(&resolved, svc, &[]))
                .await?;

            let runner_pid = started
                .panes
                .iter()
                .find(|p| p.pane_id == started.runner_pane_id)
                .and_then(|p| p.pid);

            let effective_allocated_port = started.allocated_port.or_else(|| {
                if svc.allocated_ports.len() == 1 {
                    svc.allocated_ports.values().next().copied()
                } else {
                    None
                }
            });

            if wait_ready {
                if let Some(ref ready) = svc.ready {
                    wait_for_service_ready(&ReadyProbeContext {
                        service_id: &svc.id,
                        runner_pane_id: Some(&started.runner_pane_id),
                        runner_pid,
                        allocated_port: effective_allocated_port,
                        proxy_port: Some(resolved.routing_port),
                        proxy_https: resolved.routing_https,
                        route_hostname: svc.route.as_ref().map(|r| r.hostname.as_str()),
                        public_url: svc
                            .route
                            .as_ref()
                            .and_then(|r| r.public_url.as_deref())
                            .or(resolved.routing_public_url.as_deref()),
                        routing_tld: &resolved.routing_tld,
                        cwd: &svc.cwd,
                        env: &svc.env,
                        ready,
                    })
                    .await?;
                }
            }

            let (eff_cmd, _, injected_flags) = preview_dry_run_command(svc);
            let effective_command = if !injected_flags.is_empty() {
                Some(eff_cmd)
            } else {
                None
            };
            if svc.scope == ServiceScope::Shared {
                client.release_op_lock(&shared_lock).await?;
            }
            let restarted_url = started
                .route
                .as_ref()
                .map(|r| r.url.clone())
                .or_else(|| svc.route.as_ref().map(|r| r.url.clone()))
                .or_else(|| {
                    svc.links
                        .iter()
                        .find(|l| !contains_unallocated_port(&l.url))
                        .map(|l| l.url.clone())
                });
            results.push(ServiceActionResult {
                service_id: svc.id.clone(),
                action: "restarted".into(),
                scope: svc.scope,
                origin: Some(ServiceOrigin::Runtree),
                note: None,
                url: restarted_url,
                origin_url: svc.route.as_ref().map(|r| r.origin.clone()),
                allocated_port: started
                    .allocated_port
                    .or_else(|| svc.allocated_ports.values().next().copied()),
                allocated_ports: svc.allocated_ports.clone(),
                pid: runner_pid,
                runner_pane_id: Some(started.runner_pane_id),
                effective_command,
                injected_flags,
            });
        }

        let _ = client.release_op_lock(&dep_lock).await;

        return Ok(StartDeploymentResult {
            deployment_id: resolved.deployment_id,
            worktree_slug: worktree.slug.clone(),
            env_name: env_name.to_string(),
            tasks_ran: vec![],
            services: results,
            links: resolved.links,
            verify_results: vec![],
        });
    }

    let (env_command_values, missing_env_commands) = resolve_env_commands_for_config(
        config, &ctx.repo_root, worktree, env_name, refresh_env, false, Some(&mut client),
    )
    .await?;
    let inputs = ResolveOptions {
        env_command_values,
        missing_env_commands,
        ..Default::default()
    };
    let validated = resolve_deployment(config, worktree, env_name, &ctx.repo_root, &inputs)?;
    let _ = stop_deployment(
        ctx,
        config,
        config_path,
        worktree,
        env_name,
        &StopOptions {
            include_shared: false,
            force: false,
            services: vec![],
            show_progress: false,
        },
    )
    .await?;

    start_prepared(
        ctx,
        config,
        &validated,
        &StartOptions {
            wait_ready,
            run_tasks: true,
            run_verify: wait_ready,
            no_reuse: false,
            proxy_override: None,
            services: vec![],
            env_passthrough: vec![],
            show_progress: false,
            refresh_env,
        },
        Some(inputs),
    )
    .await
}

/// Stops all managed services for a `(worktree, env)` deployment in reverse dependency order,
/// preserving externally started services and shared infra still referenced by other worktrees.
pub async fn stop_deployment(
    ctx: &RepoContext,
    config: &RuntreeConfig,
    _config_path: &Path,
    worktree: &WorktreeInfo,
    env_name: &str,
    opts: &StopOptions,
) -> RuntreeResult<StopDeploymentResult> {
    let mut client = DaemonClient::try_connect().await?;
    // Fail fast if a start is in flight, unless --force bypasses the deployment lock.
    let held_dep_lock = !opts.force;
    let (panes, routes) = if let Some(c) = client.as_mut() {
        if held_dep_lock {
            let id = make_deployment_id(&config.project, &worktree.slug, env_name);
            c.acquire_op_lock(&lock_key(&ctx.repo_root, &id), "stop", 0).await?;
        }
        (c.list_panes().await?, c.list_routes().await?)
    } else {
        (vec![], vec![])
    };
    let (allocated_ports, allocated_named_ports) = extract_live_allocated_ports(
        config, &ctx.repo_root, &worktree.slug, env_name, &panes, &routes,
    );
    let resolved = resolve_deployment(
        config,
        worktree,
        env_name,
        &ctx.repo_root,
        &ResolveOptions {
            allow_missing_required_env: true,
            allocated_ports,
            allocated_named_ports,
            ..Default::default()
        },
    )?;

    let Some(mut client) = client else {
        return Ok(StopDeploymentResult {
            deployment_id: resolved.deployment_id,
            worktree_slug: worktree.slug.clone(),
            env_name: env_name.to_string(),
            cleaned_panes: 0,
            services: vec![],
        });
    };

    let existing_dep =
        RuntimeSnapshot::capture(config, &ctx.repo_root, &panes, &routes).evaluate(&resolved);

    if !opts.services.is_empty() {
        validate_requested_services(&resolved, &opts.services)?;
    }
    let wanted_stop: Option<BTreeSet<&str>> = if opts.services.is_empty() {
        None
    } else {
        Some(opts.services.iter().map(String::as_str).collect())
    };

    let target_svcs: Vec<&ResolvedService> = resolved
        .services
        .iter()
        .filter(|s| {
            wanted_stop
                .as_ref()
                .map(|set| set.contains(s.id.as_str()))
                .unwrap_or(true)
        })
        .collect();
    let shared_lock = lock_key(&ctx.repo_root, &resolved.shared_deployment_id);
    let waves = compute_reverse_stop_waves(&target_svcs);

    let owner_tag = format!("{}@{}", worktree.slug, env_name);
    let mut actions = Vec::new();
    let mut cleaned_panes: usize = 0;

    // Stop services in reverse-topological waves (independent services within a wave stop concurrently)
    for wave in waves {
        let wave_has_managed_shared = wave.iter().any(|svc| {
            svc.scope == ServiceScope::Shared
                && !existing_dep.services.iter().find(|s| s.id == svc.id)
                    .map(|ex| ex.origin == ServiceOrigin::External)
                    .unwrap_or(false)
        });
        let mut held_shared = false;
        if wave_has_managed_shared && !opts.force {
            client
                .acquire_op_lock(&shared_lock, "stop", 0)
                .await?;
            held_shared = true;
        }

        let mut to_stop: Vec<(
            String,
            ServiceScope,
            String,
            usize,
            bool,
        )> = Vec::new();

        for svc in wave {
            let existing_svc = existing_dep.services.iter().find(|s| s.id == svc.id);
            if let Some(ex) = existing_svc {
                if ex.origin == ServiceOrigin::External {
                    actions.push(ServiceActionResult {
                        service_id: svc.id.clone(),
                        action: "kept-external".into(),
                        scope: svc.scope,
                        origin: Some(ServiceOrigin::External),
                        note: None,
                        url: ex.url.clone(),
                        origin_url: ex.origin_url.clone(),
                        allocated_port: ex.port,
                        allocated_ports: ex.allocated_ports.clone(),
                        pid: ex.pid,
                        runner_pane_id: None,
                        effective_command: None,
                        injected_flags: vec![],
                    });
                    continue;
                }
            }

            if svc.scope == ServiceScope::Shared {
                let remaining = release_shared_owner(&ctx.repo_root, env_name, &svc.id, &owner_tag)
                    .unwrap_or_default();
                if !remaining.is_empty() && !opts.include_shared {
                    actions.push(ServiceActionResult {
                        service_id: svc.id.clone(),
                        action: "kept-shared".into(),
                        scope: svc.scope,
                        origin: Some(ServiceOrigin::Runtree),
                        note: None,
                        url: None,
                        origin_url: None,
                        allocated_port: None,
                        allocated_ports: BTreeMap::new(),
                        pid: None,
                        runner_pane_id: None,
                        effective_command: None,
                        injected_flags: vec![],
                    });
                    continue;
                }
                if opts.include_shared {
                    let _ = clear_shared_owners(&ctx.repo_root, env_name, &svc.id);
                }
            }

            let pane_count = existing_svc.map(|s| s.panes.len()).unwrap_or(0);
            let service_was_running = existing_svc
                .map(|s| s.state == ServiceState::Running)
                .unwrap_or(false);
            let eff_dep_id = match svc.scope {
                ServiceScope::Shared => resolved.shared_deployment_id.clone(),
                ServiceScope::Worktree => resolved.deployment_id.clone(),
            };
            to_stop.push((
                svc.id.clone(),
                svc.scope,
                eff_dep_id,
                pane_count,
                service_was_running,
            ));
        }

        if to_stop.is_empty() {
            if held_shared {
                let _ = client.release_op_lock(&shared_lock).await;
            }
            continue;
        }

        if to_stop.len() == 1 {
            let (svc_id, scope, eff_dep_id, pane_count, was_running) = to_stop.remove(0);
            let t0 = std::time::Instant::now();
            if opts.show_progress && (was_running || pane_count > 0) {
                eprintln!("  stopping {svc_id}...");
            }
            client
                .stop_service(StopServiceRequest {
                    repo_root: ctx.repo_root.clone(),
                    deployment_id: eff_dep_id,
                    service_id: svc_id.clone(),
                    force: opts.force,
                })
                .await?;
            if pane_count > 0 || was_running {
                let action_label = if was_running {
                    "stopped"
                } else {
                    cleaned_panes += pane_count;
                    "cleaned"
                };
                if opts.show_progress {
                    eprintln!(
                        "  ✓ {action_label} {svc_id} ({}ms)",
                        t0.elapsed().as_millis()
                    );
                }
                actions.push(ServiceActionResult {
                    service_id: svc_id,
                    action: action_label.into(),
                    scope,
                    origin: Some(ServiceOrigin::Runtree),
                    note: None,
                    url: None,
                    origin_url: None,
                    allocated_port: None,
                    allocated_ports: BTreeMap::new(),
                    pid: None,
                    runner_pane_id: None,
                    effective_command: None,
                    injected_flags: vec![],
                });
            }
        } else {
            let mut join_set = tokio::task::JoinSet::new();
            let show_progress = opts.show_progress;
            let force = opts.force;
            for (svc_id, scope, eff_dep_id, pane_count, was_running) in to_stop {
                if show_progress && (was_running || pane_count > 0) {
                    eprintln!("  stopping {svc_id}...");
                }
                let repo_root = ctx.repo_root.clone();
                join_set.spawn(async move {
                    let t0 = std::time::Instant::now();
                    if let Some(mut sub_client) = DaemonClient::try_connect().await? {
                        sub_client
                            .stop_service(StopServiceRequest {
                                repo_root,
                                deployment_id: eff_dep_id,
                                service_id: svc_id.clone(),
                                force,
                            })
                            .await?;
                    }
                    Ok::<_, RuntreeError>((
                        svc_id,
                        scope,
                        pane_count,
                        was_running,
                        t0.elapsed().as_millis(),
                    ))
                });
            }
            while let Some(joined) = join_set.join_next().await {
                let (svc_id, scope, pane_count, was_running, elapsed_ms) = joined
                    .map_err(|e| {
                        RuntreeError::new(
                            "STOP_TASK_ERROR",
                            format!("Stop task join error: {e}"),
                            ExitCode::GeneralError,
                        )
                    })??;
                if pane_count == 0 && !was_running {
                    continue;
                }
                let action_label = if was_running {
                    "stopped"
                } else {
                    cleaned_panes += pane_count;
                    "cleaned"
                };
                if opts.show_progress {
                    eprintln!("  ✓ {action_label} {svc_id} ({elapsed_ms}ms)");
                }
                actions.push(ServiceActionResult {
                    service_id: svc_id,
                    action: action_label.into(),
                    scope,
                    origin: Some(ServiceOrigin::Runtree),
                    note: None,
                    url: None,
                    origin_url: None,
                    allocated_port: None,
                    allocated_ports: BTreeMap::new(),
                    pid: None,
                    runner_pane_id: None,
                    effective_command: None,
                    injected_flags: vec![],
                });
            }
        }

        if held_shared {
            let _ = client.release_op_lock(&shared_lock).await;
        }
    }

    if held_dep_lock {
        let _ = client.release_op_lock(&lock_key(&ctx.repo_root, &resolved.deployment_id)).await;
    }

    Ok(StopDeploymentResult {
        deployment_id: resolved.deployment_id,
        worktree_slug: worktree.slug.clone(),
        env_name: env_name.to_string(),
        cleaned_panes,
        services: actions,
    })
}

pub async fn stop_all_deployments(
    ctx: &RepoContext,
    explicit_config: Option<&Path>,
    opts: &StopOptions,
) -> RuntreeResult<Vec<StopDeploymentResult>> {
    let (panes, routes) = match DaemonClient::try_connect().await? {
        Some(mut client) => (client.list_panes().await?, client.list_routes().await?),
        None => (vec![], vec![]),
    };
    let workspace = build_workspace_snapshot(
        ctx, explicit_config, None, &panes, &routes, &Default::default(),
    )?;
    // Don't report a successful stop-all when a broken config hid managed panes.
    let visible: BTreeSet<_> = workspace.status.worktrees.iter()
        .flat_map(|group| &group.deployments)
        .flat_map(|dep| &dep.services)
        .flat_map(|svc| &svc.panes)
        .map(|pane| &pane.pane_id)
        .collect();
    if let Some(pane) = panes.iter().find(|p| {
        p.repo_root == ctx.repo_root && !visible.contains(&p.pane_id)
            && (opts.services.is_empty() || opts.services.contains(&p.service_id))
    }) {
        return Err(RuntreeError::new(
            "DEPLOYMENT_CONFIG_MISSING",
            format!("Cannot match managed service `{}` to its current configuration", pane.service_id),
            ExitCode::Conflict,
        ).with_hint(format!(
            "Check `runtree status -w {} -e {}` and restore the original configuration before stopping.",
            pane.worktree_slug, pane.env_name,
        )));
    }

    let mut results = Vec::new();
    for wg in &workspace.status.worktrees {
        let Some(loaded) = workspace.configs.get(&wg.worktree.path) else { continue };
        for dep in &wg.deployments {
            let has_panes = dep.services.iter().any(|s| !s.panes.is_empty());
            if dep.active || has_panes {
                let res = stop_deployment(
                    ctx,
                    &loaded.config,
                    &loaded.config_path,
                    &wg.worktree,
                    &dep.env_name,
                    opts,
                )
                .await?;
                results.push(res);
            }
        }
    }
    Ok(results)
}

pub fn collect_caller_env(
    svc: &ResolvedService,
    cli_passthrough: &[String],
) -> (Option<String>, BTreeMap<String, String>) {
    let caller_path = Some(std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".into()));
    let mut caller_env = BTreeMap::new();
    // Take even the OS defaults from this invocation, never the first
    // invocation that happened to launch the persistent daemon.
    for (k, v) in std::env::vars() {
        let baseline = matches!(k.as_str(), "HOME" | "USER" | "LOGNAME" | "SHELL" | "LANG"
            | "TMPDIR" | "TMP" | "TEMP" | "TZ" | "XDG_RUNTIME_DIR" | "XDG_CONFIG_HOME"
            | "XDG_CACHE_HOME" | "XDG_DATA_HOME") || k.starts_with("LC_");
        let inherited = svc.inherit_env && k != "PORT" && k != "HOST" && !k.starts_with("RUNTREE_");
        if (baseline || inherited || svc.env_passthrough.contains(&k) || cli_passthrough.contains(&k))
            && !runtree_core::resolver::matches_env_exclude(&k, &svc.env_exclude)
        {
            caller_env.insert(k, v);
        }
    }

    (caller_path, caller_env)
}

fn build_start_service_request(
    resolved: &ResolvedDeployment,
    svc: &ResolvedService,
    cli_passthrough: &[String],
) -> StartServiceRequest {
    let eff_dep_id = match svc.scope {
        ServiceScope::Shared => resolved.shared_deployment_id.clone(),
        ServiceScope::Worktree => resolved.deployment_id.clone(),
    };

    let splits: Vec<SplitLaunchSpec> = svc
        .splits
        .iter()
        .map(|sp| SplitLaunchSpec {
            name: sp.name.clone(),
            kind: if sp.run {
                PaneKind::Runner
            } else if sp.command.is_some() {
                PaneKind::Custom
            } else {
                PaneKind::Shell
            },
            cwd: sp.cwd.clone(),
            command: if sp.run {
                Some(svc.command.clone())
            } else {
                sp.command.clone()
            },
            size_pct: sp.size,
        })
        .collect();

    let route = svc.route.as_ref().map(|r| RouteRegistrationSpec {
        mode: r.mode,
        hostname: r.hostname.clone(),
        paths: r.paths.clone(),
        url: r.url.clone(),
        https: r.https,
        proxy_port: r.proxy_port,
        proxy_bind: Some(resolved.routing_bind.clone()),
        proxy_tld: Some(resolved.routing_tld.clone()),
        bind_host: r.bind_host.clone(),
        is_default_fallback: r.is_default_fallback,
        inject_flags: r.inject_flags,
        port_var: r.port_var.clone(),
        host_var: r.host_var.clone(),
        app_port: r.app_port,
        allocated_port: r.allocated_port,
        cert_path: resolved.routing_cert.clone(),
        key_path: resolved.routing_key.clone(),
        cookie_domain: r.cookie_domain.clone(),
    });

    let (caller_path, caller_env) = collect_caller_env(svc, cli_passthrough);

    StartServiceRequest {
        deployment_id: eff_dep_id,
        repo_root: resolved.repo_root.clone(),
        worktree_slug: resolved.worktree.slug.clone(),
        worktree_path: resolved.worktree.path.clone(),
        env_name: resolved.env_name.clone(),
        service_id: svc.id.clone(),
        scope: svc.scope,
        cwd: svc.cwd.clone(),
        command: svc.command.clone(),
        env: svc.env.clone(),
        caller_path,
        caller_env,
        splits,
        route,
        allocated_ports: svc.allocated_ports.clone(),
        stop_signal: svc.stop_signal,
        stop_timeout_ms: svc.stop_timeout_ms,
        restart: svc.restart,
        max_restarts: svc.max_restarts,
        health: svc.health.clone(),
        cols: 100,
        rows: 30,
    }
}
