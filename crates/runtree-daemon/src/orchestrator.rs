use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;
use std::path::Path;
use std::time::Duration;
use tokio::process::Command;

pub use crate::stop::{stop_all_deployments, stop_deployment, stop_selection};
use runtree_core::detector::RuntimeSnapshot;
use runtree_core::process_probe::{SystemProcessSnapshot, parse_tcp_port};
use runtree_core::resolver::{
    ResolveOptions, contains_unallocated_port, env_cmd_scope_service, resolve_deployment,
    resolve_task, with_resolution_context,
};
use runtree_core::state::{register_shared_owner, release_shared_owner};
use runtree_protocol::{
    DeploymentKey, DeploymentStatus, ExitCode, PaneKind, RepoContext, ResolvedDeployment,
    ResolvedExec, ResolvedLink, ResolvedService, ResolvedTask, RouteMode, RouteRegistrationSpec,
    RpcMethod, RunRecord, RuntreeConfig, RuntreeError, RuntreeResult, ServiceOrigin, ServiceScope,
    ServiceState, SplitLaunchSpec, StartServiceRequest, StopServiceRequest, WorktreeInfo,
};

use crate::client::DaemonClient;
use crate::diagnostics::task_output;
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
    #[serde(flatten)]
    pub observation: ServiceObservation,
}

#[derive(Debug, Clone, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceObservation {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<ServiceState>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub readiness: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub health: Option<runtree_protocol::ServiceHealthState>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub process_exit_code: Option<i32>,
    #[serde(flatten)]
    pub logs: Option<runtree_protocol::LogExcerpt>,
}

impl ServiceObservation {
    fn new(svc: &ResolvedService, wait: bool, state: ServiceState) -> Self {
        Self {
            logs: None,
            health: None,
            process_exit_code: None,
            state: Some(state),
            readiness: Some(if svc.ready.is_none() {
                "not-configured"
            } else if wait {
                "passed"
            } else {
                "skipped"
            }),
        }
    }
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskExecutionResult {
    pub status: &'static str,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<u64>,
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
    /// External reuse can be prohibited; daemon-managed starts remain idempotent.
    pub no_reuse: bool,
    pub proxy_override: Option<bool>,
    /// Optional runtime TLS override (`--no-tls` -> `Some(false)`).
    pub tls_override: Option<bool>,
    pub preset: Option<String>,
    /// Additional invoking-shell env variable names to forward (`--env-passthrough`).
    pub env_passthrough: Vec<String>,
    /// Optional progress sink for lock-wait notices (interactive human mode).
    pub progress: runtree_core::worktrees::ProgressSink,
    /// Force bypassing daemon RAM cache for `envCommand:` entries (`--refresh-env`).
    pub refresh_env: bool,
}

/// Evaluates the selected service environments' `envCommand:` entries.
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
    let selection = runtree_core::composition::catalog(config).resolve(env_name)?;
    let selection_key = selection.key();
    let wt_path = Path::new(&worktree.path);
    let root_path = Path::new(repo_root);
    let mut specs = Vec::new();

    for svc_id in selection.selections.keys() {
        let base_svc = selection.environment(&config.services, svc_id);
        let base_root = match base_svc.scope {
            ServiceScope::Repository => root_path,
            ServiceScope::Run | ServiceScope::Worktree => wt_path,
        };
        let svc_cwd = if base_svc.dir == "." {
            base_root.to_string_lossy().to_string()
        } else {
            base_root.join(&base_svc.dir).to_string_lossy().to_string()
        };
        if let Some(ref ec) = base_svc.env_command {
            specs.push((
                env_cmd_scope_service(svc_id),
                format!(
                    "services.{svc_id}.environments.{}.envCommand",
                    selection.selections[svc_id]
                ),
                svc_cwd.clone(),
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
        let context = |err| {
            with_resolution_context(err, worktree, env_name, service_id, &label, "envCommand")
        };
        let ttl_ms = runtree_protocol::parse_duration_ms(ec.ttl()).map_err(context)?;
        let timeout_ms = runtree_protocol::parse_duration_ms(ec.timeout()).map_err(context)?;
        // Even an opaque executable can read relative files in its working directory.
        let cache_key = serde_json::json!([
            repo_root,
            cwd,
            selection_key,
            scope_key,
            ec.command(),
            ec.shell(),
            ec.format(),
            ttl_ms,
            caller_fingerprint
        ])
        .to_string();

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
    pub force: bool,
    /// Optional subset of service IDs to stop (empty stops the entire deployment).
    pub services: Vec<String>,
    /// Optional progress sink for per-service stopping notices (interactive human mode).
    pub progress: runtree_core::worktrees::ProgressSink,
}

const START_LOCK_WAIT_MS: u64 = 30_000;

fn deployment_key(dep: &ResolvedDeployment, scope: ServiceScope) -> DeploymentKey {
    DeploymentKey::new(&dep.repo_root, &dep.env_name, &dep.worktree.path, scope)
}

async fn acquire_op_lock_with_notice(
    client: &mut DaemonClient,
    key: &str,
    op: &str,
    wait_ms: u64,
    progress: &runtree_core::worktrees::ProgressSink,
) -> RuntreeResult<()> {
    if wait_ms == 0 {
        return client.acquire_op_lock(key, op, 0).await;
    }
    match client.acquire_op_lock(key, op, 0).await {
        Ok(()) => Ok(()),
        Err(err) if err.code == "DEPLOYMENT_BUSY" => {
            if progress.is_enabled() {
                let holding = err
                    .details
                    .as_ref()
                    .and_then(|d| d.get("holdingOp"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("operation");
                progress.emit_line(&format!("  waiting for in-flight `{holding}` on {key}..."));
            }
            client.acquire_op_lock(key, op, wait_ms).await
        }
        Err(err) => Err(err),
    }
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

fn task_error(task: &ResolvedTask, phase: &str, err: RuntreeError) -> RuntreeError {
    let field = match phase {
        "execution" if task.file.is_some() => "file",
        "execution" => "command",
        _ => "check",
    };
    task.sensitive
        .redact_error(err)
        .with_detail("task", task.id.clone().into())
        .with_detail("cwd", task.sensitive.redact(&task.cwd).into())
        .with_detail("phase", phase.into())
        .with_detail("field", format!("tasks.{}.{field}", task.id).into())
        .with_detail("scope", serde_json::json!(task.scope))
}

fn task_text(task: &ResolvedTask, stdout: &[u8], stderr: &[u8]) -> String {
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(stdout).trim_end(),
        String::from_utf8_lossy(stderr)
    );
    task.sensitive
        .redact(&runtree_protocol::strip_ansi_escapes(text.trim()))
}

async fn task_satisfied(task: &ResolvedTask, phase: &str) -> RuntreeResult<bool> {
    let Some(check) = &task.check else {
        return Ok(false);
    };
    let timeout = check
        .timeout
        .as_deref()
        .map(runtree_protocol::parse_duration_ms)
        .transpose()?
        .unwrap_or(task.timeout_ms);
    let failure = |why: &str| {
        task_error(task, phase, RuntreeError::new(
            "TASK_CHECK_FAILED",
            format!("Task `{}` {phase} failed: {why}", task.id),
            ExitCode::ServiceExited,
        ))
        .with_detail("skipOn", serde_json::json!(check.skip_on))
        .with_detail("runOn", serde_json::json!(check.run_on))
        .with_detail("timeoutMs", timeout.into())
        .with_hint("Inspect the check command, interpreter and skipOn/runOn mappings. Only map a known repairable condition to runOn.")
    };
    let mut cmd = build_interpreter_command(check.shell.as_deref(), &check.command)
        .map_err(|e| failure(&e.message))?;
    cmd.current_dir(&task.cwd).envs(&task.env);
    let output = crate::probes::capture_command(cmd, Duration::from_millis(timeout), true)
        .await
        .map_err(|e| match e {
            CommandTimeoutError::Spawn(_) => failure("could not start"),
            CommandTimeoutError::Wait(_) => failure("could not wait for command"),
            CommandTimeoutError::TimedOut { stdout, stderr } => {
                task_output(failure("timed out"), &task_text(task, &stdout, &stderr))
            }
        })?;
    let text = || task_text(task, &output.stdout, &output.stderr);
    let Some(code) = output.status.code() else {
        return Err(task_output(failure("terminated by signal"), &text()));
    };
    let code = code as u8;
    if check.skip_on.contains(&code) {
        return Ok(true);
    }
    let requested = check.run_on.contains(&code);
    if requested && phase == "check" {
        return Ok(false);
    }
    let err = if requested {
        task_error(
            task,
            phase,
            RuntreeError::new(
                "TASK_VALIDATION_FAILED",
                format!(
                    "Task `{}` completed but its check still requests execution",
                    task.id
                ),
                ExitCode::ServiceExited,
            ),
        )
        .with_hint("Inspect the check output and task results. The task was not retried.")
    } else {
        failure(&format!("unexpected exit code {code}"))
    }
    .with_detail("processExitCode", serde_json::json!(code));
    Err(task_output(err, &text()))
}

pub async fn prepare_selection(
    ctx: &RepoContext,
    config: &RuntreeConfig,
    wt: &WorktreeInfo,
    plan: &runtree_core::composition::Composition,
) -> RuntreeResult<Vec<TaskExecutionResult>> {
    Ok(
        prepare_with_progress(ctx, config, wt, plan, false, |_, _| {})
            .await?
            .results,
    )
}

/// Keep the scoped locks until the daemon commits the run. A worker already
/// executing finishes first; a queued worker cannot run obsolete commands in
/// the gap between the new check and the subscription swap.
#[derive(Default)]
pub struct Preparation {
    results: Vec<TaskExecutionResult>,
    locks: BTreeMap<String, runtree_core::worktree_state::WorktreeLockGuard>,
}

impl Preparation {
    pub fn into_results(self) -> Vec<TaskExecutionResult> {
        self.results
    }
}

/// Fails fast with `PORT_IN_USE` before running expensive `prepare` tasks when any
/// non-reused managed service in `plan` declares a fixed `route.appPort` or fixed named
/// `ports.<name>` already held by another runtree deployment or (unless eligible for
/// `reuseExternal`) an external local listener.
pub async fn preflight_start_fixed_ports(
    ctx: &RepoContext,
    config: &RuntreeConfig,
    wt: &WorktreeInfo,
    plan: &runtree_core::composition::Composition,
    no_reuse: bool,
) -> RuntreeResult<()> {
    let mut candidates = Vec::new();
    for svc_id in &plan.startup_order {
        let env_cfg = plan.environment(&config.services, svc_id);
        if env_cfg.url.is_some() || env_cfg.command.trim().is_empty() {
            continue;
        }
        let mut fixed_ports: Vec<(u16, Option<String>)> = Vec::new();
        if let Some(named) = &env_cfg.ports {
            for (name, port) in named.normalized_entries() {
                if let Some(p) = port {
                    fixed_ports.push((p, Some(name)));
                }
            }
        }
        if let Some(runtree_protocol::ServiceRouteConfig::Detailed(route)) = &env_cfg.route
            && let Some(p) = route.app_port
        {
            fixed_ports.push((p, None));
        }
        if !fixed_ports.is_empty() {
            candidates.push((svc_id.as_str(), env_cfg, fixed_ports));
        }
    }
    if candidates.is_empty() {
        return Ok(());
    }
    let panes = match DaemonClient::try_connect().await? {
        Some(mut client) => client.list_panes().await?,
        None => Vec::new(),
    };
    let selection = plan.key();
    for (svc_id, env_cfg, fixed_ports) in candidates {
        let env_name = &plan.selections[svc_id];
        let own_key = match env_cfg.scope {
            ServiceScope::Repository => DeploymentKey::new(
                &ctx.repo_root,
                env_name,
                &ctx.repo_root,
                ServiceScope::Repository,
            ),
            ServiceScope::Worktree => {
                DeploymentKey::new(&ctx.repo_root, env_name, &wt.path, ServiceScope::Worktree)
            }
            ServiceScope::Run => {
                DeploymentKey::new(&ctx.repo_root, &selection, &wt.path, ServiceScope::Run)
            }
        };
        let already_owned = panes.iter().any(|p| {
            p.running
                && p.kind == PaneKind::Runner
                && p.service_id == svc_id
                && p.deployment_key() == own_key
        });
        if already_owned {
            continue;
        }
        for (port, port_name) in &fixed_ports {
            let source = match port_name.as_deref() {
                Some(name) => crate::port_allocator::FixedPortSource::NamedPort(name),
                None => crate::port_allocator::FixedPortSource::RouteAppPort,
            };
            let eligible_external_reuse = !no_reuse
                && env_cfg
                    .detect
                    .as_ref()
                    .is_some_and(|d| d.port.is_none() || d.port == Some(*port));
            crate::port_allocator::check_fixed_port_available_with_options(
                &panes,
                Some((&own_key, svc_id)),
                svc_id,
                *port,
                source,
                !eligible_external_reuse,
            )
            .map_err(|err| err.with_detail("phase", "launch".into()))?;
        }
    }
    Ok(())
}

pub async fn prepare_with_progress(
    ctx: &RepoContext,
    config: &RuntreeConfig,
    wt: &WorktreeInfo,
    plan: &runtree_core::composition::Composition,
    launching: bool,
    progress: impl Fn(&str, &str),
) -> RuntreeResult<Preparation> {
    let selection = plan.key();
    let run_id = runtree_core::composition::run_id(&ctx.repo_root, &wt.path, &selection);
    let ids = plan.preparation(config);
    let mut all = ids.clone();
    if launching {
        for id in &plan.startup_order {
            let env = plan.environment(&config.services, id);
            all.extend(
                env.before_start
                    .iter()
                    .chain(&env.after_ready)
                    .map(String::as_str),
            );
        }
    }
    // Acquire in canonical order, independent of the requested execution order.
    let keys: BTreeSet<_> = all
        .into_iter()
        .map(|id| {
            runtree_core::resolver::task_lock_key(
                config.tasks[id].scope,
                id,
                &ctx.repo_root,
                wt,
                &run_id,
            )
        })
        .collect();
    let mut prepared = Preparation::default();
    for key in keys {
        prepared.locks.insert(key.clone(), lock_task(key).await?);
    }
    let resolve = |id: &str| {
        runtree_core::resolver::resolve_preparation(config, &ctx.repo_root, wt, &selection, id)
    };
    let mut client = if ids.is_empty() {
        None
    } else {
        DaemonClient::try_connect().await?
    };
    // Check the whole batch before the first mutation. Some tasks read files
    // generated by earlier tasks, so resolve again just before execution.
    if let Some(client) = &mut client {
        for id in &ids {
            if let Ok(task) = resolve(id) {
                crate::triggers::preflight(client, &run_id, config, &task, launching).await?;
            }
        }
    }
    if !ids.is_empty() {
        let wt_data_dir = runtree_core::paths::worktree_data_dir(&wt.path).ok();
        let need_run_dir = launching
            && ids.iter().any(|id| {
                config
                    .tasks
                    .get(*id)
                    .is_some_and(|t| t.scope == ServiceScope::Run)
            });
        let run_dir = need_run_dir
            .then(|| runtree_core::paths::run_scratch_dir(&run_id).ok())
            .flatten();
        if wt_data_dir.is_some() || run_dir.is_some() {
            tokio::task::spawn_blocking(move || {
                if let Some(ref dd) = wt_data_dir {
                    runtree_core::paths::ensure_scratch_dir(dd)?;
                }
                if let Some(ref rd) = run_dir {
                    runtree_core::paths::ensure_scratch_dir(rd)?;
                }
                Ok::<(), RuntreeError>(())
            })
            .await
            .map_err(|e| {
                RuntreeError::new(
                    "TASK_JOIN_ERROR",
                    format!("Scratch directory setup task panicked: {e}"),
                    ExitCode::GeneralError,
                )
            })??;
        }
    }
    for id in ids {
        let task = resolve(id)?;
        if let Some(client) = &mut client {
            crate::triggers::preflight(client, &run_id, config, &task, launching).await?;
        }
        let result = if let Some(guard) = prepared.locks.get(&task.lock_key) {
            evaluate_locked(guard, &task, false, |status| progress(id, status)).await
        } else {
            evaluate_task(&task, false, |status| progress(id, status)).await
        }
        .map_err(|error| {
            error
                .with_detail("trigger", "prepare".into())
                .with_detail("id", run_id.clone().into())
                .with_detail("worktree", wt.slug.clone().into())
        })?;
        progress(id, result.status);
        prepared.results.push(result);
    }
    Ok(prepared)
}

/// Evaluates an explicit deduplicated list of `prepare:` task IDs (used by `runtree prepare --all`)
/// without spawning the background daemon.
pub async fn prepare_task_ids_with_progress(
    ctx: &RepoContext,
    config: &RuntreeConfig,
    wt: &WorktreeInfo,
    ids: &[&str],
    progress: impl Fn(&str, &str),
) -> RuntreeResult<Vec<TaskExecutionResult>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    const PREPARE_ALL_SELECTION: &str = "";
    let run_id = runtree_core::composition::run_id(&ctx.repo_root, &wt.path, PREPARE_ALL_SELECTION);
    let mut keys = BTreeSet::new();
    for &id in ids {
        let task_cfg = config.tasks.get(id).ok_or_else(|| {
            RuntreeError::new(
                "TASK_NOT_FOUND",
                format!("Task \"{id}\" not found in config"),
                ExitCode::NotFound,
            )
            .with_hint("Check `tasks:` in the active configuration.")
        })?;
        keys.insert(runtree_core::resolver::task_lock_key(
            task_cfg.scope,
            id,
            &ctx.repo_root,
            wt,
            &run_id,
        ));
    }
    let mut locks = BTreeMap::new();
    for key in keys {
        locks.insert(key.clone(), lock_task(key).await?);
    }
    let mut client = DaemonClient::try_connect().await?;
    // Check the whole batch before the first mutation.
    if let Some(client) = &mut client {
        for &id in ids {
            if let Ok(task) = runtree_core::resolver::resolve_preparation(
                config,
                &ctx.repo_root,
                wt,
                PREPARE_ALL_SELECTION,
                id,
            ) {
                crate::triggers::preflight(client, &run_id, config, &task, false).await?;
            }
        }
    }
    if let Ok(wt_data_dir) = runtree_core::paths::worktree_data_dir(&wt.path) {
        tokio::task::spawn_blocking(move || runtree_core::paths::ensure_scratch_dir(&wt_data_dir))
            .await
            .map_err(|e| {
                RuntreeError::new(
                    "TASK_JOIN_ERROR",
                    format!("Scratch directory setup task panicked: {e}"),
                    ExitCode::GeneralError,
                )
            })??;
    }
    let mut results = Vec::with_capacity(ids.len());
    for &id in ids {
        let task = runtree_core::resolver::resolve_preparation(
            config,
            &ctx.repo_root,
            wt,
            PREPARE_ALL_SELECTION,
            id,
        )?;
        if let Some(client) = &mut client {
            crate::triggers::preflight(client, &run_id, config, &task, false).await?;
        }
        let result = if let Some(guard) = locks.get(&task.lock_key) {
            evaluate_locked(guard, &task, false, |status| progress(id, status)).await
        } else {
            evaluate_task(&task, false, |status| progress(id, status)).await
        }
        .map_err(|error| {
            error
                .with_detail("trigger", "prepare".into())
                .with_detail("id", run_id.clone().into())
                .with_detail("worktree", wt.slug.clone().into())
        })?;
        progress(id, result.status);
        results.push(result);
    }
    Ok(results)
}

/// Hold the same OS lock across check, execution and validation, even across clients.
pub async fn execute_task(task: &ResolvedTask) -> RuntreeResult<TaskExecutionResult> {
    evaluate_task(task, false, |_| {}).await
}

pub(crate) async fn evaluate_task(
    task: &ResolvedTask,
    notify_only: bool,
    progress: impl Fn(&str),
) -> RuntreeResult<TaskExecutionResult> {
    let guard = lock_task(task.lock_key.clone()).await?;
    evaluate_locked(&guard, task, notify_only, progress).await
}

async fn lock_task(key: String) -> RuntreeResult<runtree_core::worktree_state::WorktreeLockGuard> {
    tokio::task::spawn_blocking(move || runtree_core::worktree_state::acquire_worktree_lock(&key))
        .await
        .map_err(|e| RuntreeError::new("TASK_LOCK_FAILED", e.to_string(), ExitCode::GeneralError))?
}

async fn evaluate_maybe_locked(
    locks: &BTreeMap<String, runtree_core::worktree_state::WorktreeLockGuard>,
    task: &ResolvedTask,
) -> RuntreeResult<TaskExecutionResult> {
    if let Some(guard) = locks.get(&task.lock_key) {
        evaluate_locked(guard, task, false, |_| {}).await
    } else {
        evaluate_task(task, false, |_| {}).await
    }
}

async fn evaluate_locked(
    _guard: &runtree_core::worktree_state::WorktreeLockGuard,
    task: &ResolvedTask,
    notify_only: bool,
    progress: impl Fn(&str),
) -> RuntreeResult<TaskExecutionResult> {
    let started = std::time::Instant::now();
    if task.check.is_some() {
        progress("checking");
    }
    let satisfied = task_satisfied(task, "check").await?;
    if satisfied || notify_only {
        return Ok(TaskExecutionResult {
            status: if satisfied { "skipped" } else { "pending" },
            task_id: task.id.clone(),
            cwd: task.cwd.clone(),
            command: task.sensitive.redact(&task.command),
            exit_code: 0,
            duration_ms: started.elapsed().as_millis() as u64,
            output: String::new(),
        });
    }
    progress("running");
    let (code, scrubbed) = run_task_command(task).await.map_err(|mut err| {
        if err.hint.is_none() {
            err = err.with_hint(
                "Inspect the task command, working directory, inputs and timeout before retrying.",
            );
        }
        task_error(task, "execution", err)
    })?;
    if task.check.is_some() {
        progress("checking");
        task_satisfied(task, "validation").await?;
    }
    Ok(TaskExecutionResult {
        status: "completed",
        task_id: task.id.clone(),
        cwd: task.cwd.clone(),
        command: task.sensitive.redact(&task.command),
        exit_code: code,
        duration_ms: started.elapsed().as_millis() as u64,
        output: scrubbed,
    })
}

async fn run_task_command(task: &ResolvedTask) -> RuntreeResult<(i32, String)> {
    let mut cmd = if let Some(ref file_path) = task.file {
        let p = Path::new(file_path);
        if !p.is_file() {
            return Err(RuntreeError::new(
                "TASK_FILE_NOT_FOUND",
                format!("Task \"{}\" script file not found: {file_path}", task.id),
                ExitCode::NotFound,
            ));
        }
        if task.shell.is_some() {
            build_interpreter_command(task.shell.as_deref(), file_path)?
        } else {
            Command::new(p)
        }
    } else {
        build_interpreter_command(task.shell.as_deref(), &task.command)?
    };
    cmd.current_dir(&task.cwd).envs(&task.env);

    let output = crate::probes::capture_command(cmd, Duration::from_millis(task.timeout_ms), true)
        .await
        .map_err(|e| match e {
            CommandTimeoutError::Spawn(err) => RuntreeError::new(
                "TASK_SPAWN_FAILED",
                format!("Failed to start task \"{}\": {err}", task.id),
                ExitCode::GeneralError,
            ),
            CommandTimeoutError::TimedOut { stdout, stderr } => task_output(
                RuntreeError::new(
                    "TASK_TIMEOUT",
                    format!("Task \"{}\" timed out after {}ms", task.id, task.timeout_ms),
                    ExitCode::ReadyTimeout,
                )
                .with_detail("timeoutMs", task.timeout_ms.into())
                .with_hint(
                    "Increase `tasks.<id>.timeout` (default: 2m, e.g. `timeout: 10m`) for cold builds or installs.",
                ),
                &task_text(task, &stdout, &stderr),
            ),
            CommandTimeoutError::Wait(err) => RuntreeError::new(
                "TASK_WAIT_ERROR",
                format!("Failed waiting on task \"{}\": {err}", task.id),
                ExitCode::GeneralError,
            ),
        })?;

    let scrubbed = task_text(task, &output.stdout, &output.stderr);
    if !output.status.success() {
        let code = output.status.code();
        let reason = code.map_or_else(
            || "terminated by signal".into(),
            |code| format!("exited with code {code}"),
        );
        let err = RuntreeError::new(
            "TASK_FAILED",
            format!("Task \"{}\" {reason}", task.id),
            ExitCode::ServiceExited,
        )
        .with_detail("processExitCode", serde_json::json!(code));
        return Err(task_output(err, &scrubbed));
    }
    Ok((0, scrubbed))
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
    let mut cmd = build_exec_command(exec)?;
    let display_cmd = exec.sensitive.redact_argv(&exec.command).join(" ");

    match timeout_ms {
        None => {
            let status = cmd.status().await.map_err(|e| {
                RuntreeError::new(
                    "EXEC_SPAWN_FAILED",
                    format!("Failed to execute `{display_cmd}` in {}: {e}", exec.cwd),
                    ExitCode::GeneralError,
                )
                .with_hint("Check the working directory, executable permissions and PATH.")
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
                .with_hint("Check the working directory, executable permissions and PATH.")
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
                    .with_detail(
                "command",
                serde_json::json!(exec.sensitive.redact_argv(&exec.command)),
            )
                    .with_detail("cwd", serde_json::json!(exec.cwd))
                    .with_hint("Pass a larger `--timeout <duration>` (e.g. `--timeout 5m`) if this command is expected to run longer."))
                }
            }
        }
    }
}

/// Runs an ad-hoc `runtree exec` command capturing bounded, secret-scrubbed `stdout` and `stderr`
/// separately, returning `Ok(ExecResult)` regardless of exit status (only failing on spawn, wait, or timeout).
pub async fn execute_adhoc_captured_raw(
    exec: &ResolvedExec,
    timeout_ms: u64,
) -> RuntreeResult<ExecResult> {
    let started = std::time::Instant::now();
    let cmd = build_exec_command(exec)?;
    let display_cmd = exec.sensitive.redact_argv(&exec.command).join(" ");

    let output = run_command_with_timeout(cmd, Duration::from_millis(timeout_ms))
        .await
        .map_err(|e| match e {
            CommandTimeoutError::Spawn(err) => RuntreeError::new(
                "EXEC_SPAWN_FAILED",
                format!("Failed to execute `{display_cmd}` in {}: {err}", exec.cwd),
                ExitCode::GeneralError,
            )
            .with_hint("Check the working directory, executable permissions and PATH."),
            CommandTimeoutError::TimedOut { .. } => RuntreeError::new(
                "EXEC_TIMEOUT",
                format!("Command `{display_cmd}` timed out after {timeout_ms}ms"),
                ExitCode::ReadyTimeout,
            )
            .with_detail(
                "command",
                serde_json::json!(exec.sensitive.redact_argv(&exec.command)),
            )
            .with_detail("cwd", serde_json::json!(exec.cwd))
            .with_hint("Pass a larger `--timeout <duration>` (e.g. `--timeout 10m`) if this command is expected to run longer."),
            CommandTimeoutError::Wait(err) => RuntreeError::new(
                "EXEC_WAIT_ERROR",
                format!("Failed waiting on `{display_cmd}`: {err}"),
                ExitCode::GeneralError,
            ),
        })?;

    let stdout_clean = exec
        .sensitive
        .redact(String::from_utf8_lossy(&output.stdout).trim_end_matches('\n'));
    let stderr_clean = exec
        .sensitive
        .redact(String::from_utf8_lossy(&output.stderr).trim_end_matches('\n'));
    let code = exit_status_to_code(output.status);
    let duration_ms = started.elapsed().as_millis() as u64;

    Ok(ExecResult {
        service: exec.service_id.clone(),
        cwd: exec.cwd.clone(),
        command: exec.sensitive.redact_argv(&exec.command),
        shell: exec.shell.clone(),
        exit_code: code,
        duration_ms,
        stdout: stdout_clean,
        stderr: stderr_clean,
    })
}

/// Runs an ad-hoc `runtree exec --json` command capturing bounded, secret-scrubbed `stdout` and `stderr`
/// separately, reaping the full child process group on timeout and returning `EXEC_FAILED` on non-zero exit.
pub async fn execute_adhoc_captured(
    exec: &ResolvedExec,
    timeout_ms: u64,
) -> RuntreeResult<ExecResult> {
    let res = execute_adhoc_captured_raw(exec, timeout_ms).await?;
    if res.exit_code != 0 {
        let display_cmd = res.command.join(" ");
        return Err(RuntreeError::new(
            "EXEC_FAILED",
            format!("Command `{display_cmd}` exited with code {}", res.exit_code),
            ExitCode::ServiceExited,
        )
        .with_detail("service", serde_json::json!(res.service))
        .with_detail("cwd", serde_json::json!(res.cwd))
        .with_detail("command", serde_json::json!(res.command))
        .with_detail("shell", serde_json::json!(res.shell))
        .with_detail("processExitCode", serde_json::json!(res.exit_code))
        .with_detail("durationMs", serde_json::json!(res.duration_ms))
        .with_detail("stdout", serde_json::json!(res.stdout))
        .with_detail("stderr", serde_json::json!(res.stderr)));
    }
    Ok(res)
}

/// Pre-allocates loopback ports for all routed HTTP services AND arbitrary named TCP `ports:`
/// in a deployment so cross-service templates (`{{ services.<id>.internalUrl }}`, `{{ services.<id>.port }}`,
/// `{{ services.<id>.ports.<name> }}`) resolve to concrete ports before any service starts.
/// Preserve live endpoints: running consumers cannot receive updated environment variables.
async fn prepare_allocated_ports(
    client: &mut DaemonClient,
    existing_panes: &[runtree_protocol::PaneInfo],
    initial: &ResolvedDeployment,
    inputs: &mut ResolveOptions,
) -> RuntreeResult<()> {
    let route_ports = &mut inputs.allocated_ports;
    let named_ports = &mut inputs.allocated_named_ports;
    let mut needs_route_alloc: Vec<String> = Vec::new();
    let mut needs_named_alloc: Vec<(String, String)> = Vec::new();

    for svc in &initial.services {
        let key = initial.service_key(svc);
        let live = existing_panes.iter().find(|p| {
            p.running
                && p.kind == PaneKind::Runner
                && p.service_id == svc.id
                && p.deployment_key() == key
        });
        if let Some(route) = svc
            .route
            .as_ref()
            .filter(|_| !route_ports.contains_key(&svc.id))
        {
            if let Some(port) = route.app_port.or_else(|| live.and_then(|p| p.route_port)) {
                route_ports.insert(svc.id.clone(), port);
            } else {
                needs_route_alloc.push(svc.id.clone());
            }
        }

        for (name, fixed) in &svc.named_ports {
            let key = (svc.id.clone(), name.clone());
            if named_ports.contains_key(&key) {
                continue;
            }
            if let Some(port) =
                fixed.or_else(|| live.and_then(|p| p.allocated_ports.get(name).copied()))
            {
                named_ports.insert(key, port);
            } else {
                needs_named_alloc.push(key);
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

    Ok(())
}

async fn check_ownership(
    client: &mut DaemonClient,
    plan: &ResolvedDeployment,
) -> RuntreeResult<Option<RunRecord>> {
    let expected = plan.run_record();
    if let Some(run) = client
        .ping()
        .await?
        .runs
        .into_iter()
        .find(|r| r.key == expected.key)
    {
        for svc in &plan.services {
            let Some(origin) = run.origins.get(&svc.id) else {
                continue;
            };
            if run.scopes.get(&svc.id) != Some(&svc.scope)
                || svc.managed != matches!(origin, ServiceOrigin::Runtree | ServiceOrigin::External)
            {
                return Err(RuntreeError::new(
                    "SERVICE_CONFIG_CHANGED",
                    format!("Ownership changed for `{}` in run {}", svc.id, run.id),
                    ExitCode::Conflict,
                )
                .with_hint(format!(
                    "Run `runtree stop --id {}` before starting the changed configuration.",
                    run.id
                )));
            }
        }
        return Ok(Some(run));
    }
    Ok(None)
}

/// Check the final launch inputs before promising reuse or acquiring any new owners.
/// A preview uses the same read-only comparison without allocating ports or starting a daemon.
pub async fn check_managed_reuse(
    client: &mut DaemonClient,
    config: &RuntreeConfig,
    plan: &ResolvedDeployment,
    existing: &DeploymentStatus,
    passthrough: &[String],
) -> RuntreeResult<()> {
    check_ownership(client, plan).await?;
    for svc in &plan.services {
        if existing
            .services
            .iter()
            .any(|e| e.id == svc.id && e.origin == ServiceOrigin::Runtree)
        {
            let request = build_start_service_request(config, plan, svc, passthrough)?;
            client
                .call(RpcMethod::CheckLaunch(Box::new(request)))
                .await?;
        }
    }
    Ok(())
}

/// New claims and processes are provisional until the daemon records the run.
/// A replacement still serving a previous owner must survive a failed probe.
#[derive(Default)]
struct LaunchBatch<'a> {
    acquired: Vec<&'a ResolvedService>,
    launched: Vec<&'a ResolvedService>,
    launched_panes: Vec<(String, String)>,
}

/// One snapshot for the whole selection: a runner can exit while another
/// service starts. A missing observation is never evidence of a crash.
async fn observe_runners(
    client: &mut DaemonClient,
    actions: &mut [ServiceActionResult],
) -> RuntreeResult<()> {
    if !actions.iter().any(|a| a.runner_pane_id.is_some()) {
        return Ok(());
    }
    let panes = client.list_panes().await?;
    let mut exited = None;
    for action in actions {
        let Some(id) = &action.runner_pane_id else {
            continue;
        };
        let Some(runner) = panes
            .iter()
            .find(|p| p.pane_id == *id && p.kind == PaneKind::Runner)
        else {
            action.observation.state = None;
            action.pid = None;
            continue;
        };
        if !runner.running {
            action.pid = None;
            action.observation.state = Some(ServiceState::Stopped);
            action.observation.process_exit_code = runner.exit_code;
            exited.get_or_insert(runner);
            continue;
        }
        action.pid = runner.pid;
        action.observation.health = runner.health;
        action.observation.state = Some(
            if runner.health == Some(runtree_protocol::ServiceHealthState::Unhealthy) {
                ServiceState::Unhealthy
            } else {
                ServiceState::Running
            },
        );
    }
    if let Some(runner) = exited {
        return Err(crate::probes::build_early_exit_error(
            &runner.service_id,
            &runner.pane_id,
            runner.exit_code,
            client,
        )
        .await);
    }
    Ok(())
}

async fn startup_logs(client: &mut DaemonClient, actions: &mut [ServiceActionResult]) {
    for action in actions {
        if matches!(action.action.as_str(), "started" | "restarted")
            && let Some(id) = &action.runner_pane_id
        {
            action.observation.logs = client.recent_logs(id, 10).await;
        }
    }
}

async fn launch_error(
    client: &mut DaemonClient,
    plan: &ResolvedDeployment,
    mut error: RuntreeError,
) -> RuntreeError {
    if let Some(id) = error
        .details
        .as_ref()
        .and_then(|d| d.get("service"))
        .and_then(|v| v.as_str())
        && let Some(svc) = plan.services.iter().find(|s| s.id == id)
    {
        if let Ok(panes) = client.list_panes().await {
            let available = panes.iter().any(|p| {
                p.kind == PaneKind::Runner
                    && p.service_id == svc.id
                    && p.deployment_key() == plan.service_key(svc)
            });
            error = error.with_detail("runnerAvailable", available.into());
            if !available {
                let rollback_note = format!(
                    "The failed runner pane was rolled back; inspect `error.details.recentLogs`, or query the 15-minute in-RAM crash archive with `runtree logs --id {} --text` or `runtree prompt debug --id {}`.",
                    plan.deployment_id, plan.deployment_id
                );
                error.hint = Some(match error.hint.take() {
                    Some(existing) if !existing.is_empty() => format!("{existing} {rollback_note}"),
                    _ => rollback_note,
                });
            }
        }
        error = error.with_detail("environment", svc.environment.clone().into());
        if !error
            .details
            .as_ref()
            .is_some_and(|d| d.contains_key("cwd"))
        {
            error = error.with_detail("cwd", svc.cwd.clone().into());
        }
    }
    plan.sensitive.redact_error(
        error
            .with_detail("id", plan.deployment_id.clone().into())
            .with_detail("worktree", plan.worktree.slug.clone().into()),
    )
}

impl<'a> LaunchBatch<'a> {
    fn acquired_keys(&self, plan: &ResolvedDeployment) -> Vec<(DeploymentKey, String)> {
        self.acquired
            .iter()
            .map(|svc| (plan.service_key(svc), svc.id.clone()))
            .collect()
    }

    fn launched_keys(&self, plan: &ResolvedDeployment) -> Vec<(DeploymentKey, String)> {
        self.launched
            .iter()
            .map(|svc| (plan.service_key(svc), svc.id.clone()))
            .collect()
    }

    fn claim(&mut self, plan: &ResolvedDeployment, svc: &'a ResolvedService) -> RuntreeResult<()> {
        if svc.scope != ServiceScope::Run
            && register_shared_owner(
                &plan.repo_root,
                &plan.service_key(svc).owner_environment(),
                &svc.id,
                &plan.deployment_id,
                &plan.worktree.path,
            )?
        {
            self.acquired.push(svc);
        }
        Ok(())
    }

    async fn rollback(
        self,
        client: &mut DaemonClient,
        plan: &ResolvedDeployment,
        reason: Option<String>,
        archive: bool,
    ) {
        if archive && !self.launched_panes.is_empty() {
            let redacted_reason = reason.map(|r| plan.sensitive.redact(&r));
            let _ = client
                .archive_rollback(
                    plan.run_record().key,
                    plan.deployment_id.clone(),
                    self.launched_panes,
                    redacted_reason,
                )
                .await;
        }
        let mut retained = BTreeSet::new();
        for svc in self.acquired.into_iter().rev() {
            let remaining = release_shared_owner(
                &plan.repo_root,
                &plan.service_key(svc).owner_environment(),
                &svc.id,
                &plan.deployment_id,
            );
            if !remaining.is_ok_and(|owners| owners.is_empty()) {
                retained.insert(&svc.id);
            }
        }
        for svc in self.launched.into_iter().rev() {
            if !retained.contains(&svc.id) {
                let _ = client
                    .stop_service(StopServiceRequest {
                        deployment: plan.service_key(svc),
                        service_id: svc.id.clone(),
                        force: false,
                        skip_hooks: false,
                        timeout_override_ms: None,
                    })
                    .await;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn launch(
        &mut self,
        client: &mut DaemonClient,
        config: &RuntreeConfig,
        resolved: &ResolvedDeployment,
        svc: &'a ResolvedService,
        passthrough: &[String],
        wait_ready: bool,
        replacing_owned: bool,
        pending: Option<(&mut RunRecord, u64)>,
    ) -> RuntreeResult<ServiceActionResult> {
        let request = build_start_service_request(config, resolved, svc, passthrough)?;
        if !replacing_owned {
            self.launched.push(svc);
        }
        let started = match client.start_service(request).await {
            Ok(started) => started,
            Err(err) => {
                if !replacing_owned {
                    self.launched.pop();
                }
                return Err(err
                    .with_detail("service", svc.id.clone().into())
                    .with_detail("phase", "launch".into()));
            }
        };
        self.launched_panes
            .push((svc.id.clone(), started.runner_pane_id.clone()));
        self.claim(resolved, svc)?;
        let mut pending = pending;
        if let Some((pending_run, token)) = pending.as_mut() {
            pending_run
                .origins
                .insert(svc.id.clone(), ServiceOrigin::Runtree);
            client
                .update_pending_start(
                    pending_run.key.clone(),
                    *token,
                    pending_run.clone(),
                    self.acquired_keys(resolved),
                    self.launched_keys(resolved),
                )
                .await?;
        }
        let runner_pid = started
            .panes
            .iter()
            .find(|p| p.pane_id == started.runner_pane_id)
            .and_then(|p| p.pid);
        if wait_ready && let Some(ready) = &svc.ready {
            let allocated_port = started.allocated_port.or_else(|| svc.single_named_port());
            let loopback_rewrites = runtree_core::resolver::loopback_rewrites_for_routes(
                resolved.services.iter().filter_map(|s| s.route.as_ref()),
            );
            wait_for_service_ready(&ReadyProbeContext {
                service_id: &svc.id,
                runner_pane_id: Some(&started.runner_pane_id),
                runner_pid,
                allocated_port,
                proxy_port: resolved.routing_enabled.then_some(resolved.routing_port),
                proxy_https: resolved.routing_https,
                route_hostname: svc.route.as_ref().map(|r| r.hostname.as_str()),
                loopback_rewrites: &loopback_rewrites,
                routing_tld: &resolved.routing_tld,
                cwd: &svc.cwd,
                env: &svc.env,
                sensitive: &resolved.sensitive,
                ready,
            })
            .await?;
        }
        let wildcard_note =
            detect_wildcard_listener_warning(resolved, svc, runner_pid, started.allocated_port)
                .await;
        let observation = ServiceObservation::new(svc, wait_ready, ServiceState::Running);
        if let Some((pending_run, token)) = pending.as_mut()
            && let Some(readiness) = observation.readiness
        {
            pending_run
                .startup_readiness
                .insert(svc.id.clone(), readiness.to_string());
            client
                .update_pending_start(
                    pending_run.key.clone(),
                    *token,
                    pending_run.clone(),
                    self.acquired_keys(resolved),
                    self.launched_keys(resolved),
                )
                .await?;
        }
        let url = started
            .route
            .as_ref()
            .map(|r| &r.url)
            .or_else(|| svc.route.as_ref().map(|r| &r.url))
            .or_else(|| {
                svc.links
                    .iter()
                    .find(|l| !contains_unallocated_port(&l.url))
                    .map(|l| &l.url)
            });
        Ok(ServiceActionResult {
            service_id: svc.id.clone(),
            action: "started".into(),
            scope: svc.scope,
            origin: Some(ServiceOrigin::Runtree),
            note: wildcard_note,
            url: url.map(|url| resolved.sensitive.redact_http_target(url)),
            origin_url: svc.route.as_ref().map(|r| r.origin.clone()),
            allocated_port: started.allocated_port.or_else(|| svc.single_named_port()),
            allocated_ports: svc.allocated_ports.clone(),
            pid: runner_pid,
            runner_pane_id: Some(started.runner_pane_id),
            observation,
        })
    }
}

async fn wait_for_start_cancel(cancel_client: &mut DaemonClient, key: &DeploymentKey, token: u64) {
    while let Ok(Some(ev)) = cancel_client.next_event().await {
        if let runtree_protocol::RpcPushEvent::StartCancelled {
            key: ev_key,
            token: ev_token,
        } = ev
            && ev_key == *key
            && ev_token == token
        {
            return;
        }
    }
    std::future::pending::<()>().await;
}

/// Starts a full selection in one worktree:
/// ensures the background daemon + built-in reverse proxy are up, respects topological `dependsOn`,
/// executes `beforeStart` tasks, ref-counts/reuses `scope: repository` services, and races `ready` probes
/// against instant fail-fast crash events.
pub async fn start_deployment(
    ctx: &RepoContext,
    config: &RuntreeConfig,
    prepared: Preparation,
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
            tls_override: opts.tls_override,
            allow_missing_required_env: true,
            ..Default::default()
        },
    )?;

    Box::pin(start_prepared(
        ctx,
        config,
        &initial,
        opts,
        prepared,
        None,
        DaemonClient::connect_or_spawn().await?,
    ))
    .await
}

/// A full restart preflights its inputs before stopping anything. Carry those
/// inputs through port allocation without evaluating envCommand a second time.
async fn start_prepared(
    ctx: &RepoContext,
    config: &RuntreeConfig,
    initial: &ResolvedDeployment,
    opts: &StartOptions,
    prepared: Preparation,
    preflight: Option<ResolveOptions>,
    mut client: DaemonClient,
) -> RuntreeResult<StartDeploymentResult> {
    let worktree = &initial.worktree;
    let env_name = initial.env_name.as_str();
    let dep_lock = deployment_key(initial, ServiceScope::Run).lock_key();
    let shared_lock = deployment_key(initial, ServiceScope::Repository).operation_lock();
    acquire_op_lock_with_notice(
        &mut client,
        &dep_lock,
        "start",
        START_LOCK_WAIT_MS,
        &opts.progress,
    )
    .await?;

    // Serialize port selection as well as launch: another worktree may have
    // allocated shared ports while this one waited for the lock.
    let has_shared = initial
        .services
        .iter()
        .any(|s| s.scope != ServiceScope::Run);
    if has_shared {
        acquire_op_lock_with_notice(
            &mut client,
            &shared_lock,
            "start",
            START_LOCK_WAIT_MS,
            &opts.progress,
        )
        .await?;
    }
    let panes = client.list_panes().await?;
    let routes = client.list_routes().await?;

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
    inputs.tls_override = opts.tls_override;
    inputs.env_passthrough = opts.env_passthrough.clone();
    let runtime = RuntimeSnapshot::capture(config, &ctx.repo_root, &panes, &routes);
    let existing_dep = runtime.evaluate(initial);
    if !opts.no_reuse {
        RuntimeSnapshot::external_ports(initial, &existing_dep, &mut inputs, |_| true)?;
    }
    prepare_allocated_ports(&mut client, &panes, initial, &mut inputs).await?;

    let resolved = resolve_deployment(config, worktree, env_name, &ctx.repo_root, &inputs)?;
    check_managed_reuse(
        &mut client,
        config,
        &resolved,
        &existing_dep,
        &opts.env_passthrough,
    )
    .await?;

    let target_services = &resolved.services;
    let prev_run = client.ping().await.ok().and_then(|p| {
        p.runs
            .into_iter()
            .find(|r| r.key == deployment_key(&resolved, ServiceScope::Run) && !r.starting)
    });

    let mut cancel_client = DaemonClient::connect_or_spawn().await?;
    cancel_client
        .subscribe_with_options(vec![], true, true)
        .await?;

    let mut pending_run = resolved.run_record();
    pending_run.starting = true;
    if opts.preset.is_some() {
        pending_run.preset = opts.preset.clone();
    }
    let pending_key = pending_run.key.clone();
    let start_token = client.begin_start(pending_run.clone()).await?;

    let mut actions = Vec::new();
    let mut tasks_ran = prepared.results;
    let mut completed_tasks: BTreeSet<String> = resolved
        .services
        .iter()
        .flat_map(|s| {
            config.services[&s.id].environments[&s.environment]
                .prepare
                .iter()
                .cloned()
        })
        .collect();
    let mut batch = LaunchBatch::default();
    let launch_res: RuntreeResult<DeploymentKey> = {
        let launch_fut = async {
            // Materialize run and worktree scratch directories before beforeStart hooks or service launch.
            {
                let run_dir = resolved.run_dir.clone();
                let wt_data_dir = resolved.worktree_data_dir.clone();
                tokio::task::spawn_blocking(move || -> RuntreeResult<()> {
                    if let Some(ref rd) = run_dir {
                        runtree_core::paths::ensure_scratch_dir(std::path::Path::new(rd))?;
                    }
                    if let Some(ref wd) = wt_data_dir {
                        runtree_core::paths::ensure_scratch_dir(std::path::Path::new(wd))?;
                    }
                    Ok(())
                })
                .await
                .map_err(|e| {
                    RuntreeError::new(
                        "IO_ERROR",
                        format!("Scratch directory setup failed: {e}"),
                        ExitCode::GeneralError,
                    )
                })??;
            }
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
                    .ensure_proxy(crate::proxy::listener_settings(&resolved))
                    .await?;
            }

            let deployment_rewrites = runtree_core::resolver::loopback_rewrites_for_routes(
                resolved.services.iter().filter_map(|s| s.route.as_ref()),
            );
            for svc in target_services {
                let existing_svc = existing_dep.services.iter().find(|s| s.id == svc.id);

                if !svc.managed {
                    let provider = existing_svc.expect("every selected service has a status");
                    if opts.wait_ready
                        && let Some(ready) = &svc.ready
                    {
                        wait_for_service_ready(&ReadyProbeContext {
                            service_id: &svc.id,
                            runner_pane_id: None,
                            runner_pid: None,
                            allocated_port: None,
                            proxy_port: resolved.routing_enabled.then_some(resolved.routing_port),
                            proxy_https: resolved.routing_https,
                            route_hostname: None,
                            loopback_rewrites: &deployment_rewrites,
                            routing_tld: &resolved.routing_tld,
                            cwd: &svc.cwd,
                            env: &svc.env,
                            sensitive: &resolved.sensitive,
                            ready,
                        })
                        .await?;
                    }
                    let obs =
                        ServiceObservation::new(svc, opts.wait_ready, ServiceState::Configured);
                    pending_run.origins.insert(svc.id.clone(), provider.origin);
                    if let Some(readiness) = obs.readiness {
                        pending_run
                            .startup_readiness
                            .insert(svc.id.clone(), readiness.to_string());
                    }
                    client
                        .update_pending_start(
                            pending_key.clone(),
                            start_token,
                            pending_run.clone(),
                            batch.acquired_keys(&resolved),
                            batch.launched_keys(&resolved),
                        )
                        .await?;
                    actions.push(ServiceActionResult {
                        service_id: svc.id.clone(),
                        action: "configured".into(),
                        scope: svc.scope,
                        origin: Some(provider.origin),
                        url: svc
                            .endpoint
                            .as_ref()
                            .map(|u| resolved.sensitive.redact_http_target(u)),
                        origin_url: svc
                            .origin_url()
                            .map(|u| resolved.sensitive.redact_http_target(&u)),
                        allocated_port: None,
                        allocated_ports: BTreeMap::new(),
                        pid: None,
                        runner_pane_id: None,
                        observation: obs,
                        note: None,
                    });
                    continue;
                }
                if (!opts.no_reuse
                    || existing_svc.is_some_and(|s| s.origin == ServiceOrigin::Runtree))
                    && let Some(ex) = existing_svc
                {
                    let already_up = matches!(
                        ex.state,
                        ServiceState::Running | ServiceState::External | ServiceState::Unhealthy
                    );
                    if already_up {
                        if opts.wait_ready
                            && let Some(ready) = &svc.ready
                        {
                            let runner = ex.panes.iter().find(|p| {
                                ex.origin == ServiceOrigin::Runtree && p.kind == PaneKind::Runner
                            });
                            wait_for_service_ready(&ReadyProbeContext {
                                service_id: &svc.id,
                                runner_pane_id: runner.map(|p| p.pane_id.as_str()),
                                runner_pid: ex.pid,
                                allocated_port: ex.port,
                                proxy_port: resolved
                                    .routing_enabled
                                    .then_some(resolved.routing_port),
                                proxy_https: resolved.routing_https,
                                route_hostname: svc.route.as_ref().map(|r| r.hostname.as_str()),
                                loopback_rewrites: &deployment_rewrites,
                                routing_tld: &resolved.routing_tld,
                                cwd: &svc.cwd,
                                env: &svc.env,
                                sensitive: &resolved.sensitive,
                                ready,
                            })
                            .await?;
                        }
                        if ex.origin == ServiceOrigin::Runtree {
                            batch.claim(&resolved, svc)?;
                        }
                        pending_run.origins.insert(svc.id.clone(), ex.origin);
                        pending_run
                            .startup_readiness
                            .insert(svc.id.clone(), "reused".to_string());
                        client
                            .update_pending_start(
                                pending_key.clone(),
                                start_token,
                                pending_run.clone(),
                                batch.acquired_keys(&resolved),
                                batch.launched_keys(&resolved),
                            )
                            .await?;
                        let reuse_note = if ex.origin == ServiceOrigin::External {
                            match ex.pid {
                                Some(pid) => format!(
                                    "reused external PID {pid} — config command not executed"
                                ),
                                None => "reused external process — config command not executed"
                                    .to_string(),
                            }
                        } else {
                            "already running in runtree".to_string()
                        };
                        let live_url = svc
                            .route
                            .as_ref()
                            .map(|r| r.url.clone())
                            .or_else(|| ex.url.clone())
                            .or_else(|| {
                                svc.links
                                    .iter()
                                    .find(|l| !contains_unallocated_port(&l.url))
                                    .map(|l| l.url.clone())
                            });
                        actions.push(ServiceActionResult {
                            observation: ServiceObservation::new(svc, opts.wait_ready, ex.state),
                            service_id: svc.id.clone(),
                            action: "reused".into(),
                            scope: svc.scope,
                            origin: Some(ex.origin),
                            note: Some(reuse_note),
                            url: live_url.map(|url| resolved.sensitive.redact_http_target(&url)),
                            origin_url: svc.route.as_ref().map(|r| r.origin.clone()),
                            allocated_port: ex.port.or_else(|| svc.single_named_port()),
                            allocated_ports: if !ex.allocated_ports.is_empty() {
                                ex.allocated_ports.clone()
                            } else {
                                svc.allocated_ports.clone()
                            },
                            pid: ex.pid,
                            runner_pane_id: ex
                                .panes
                                .iter()
                                .find(|p| {
                                    ex.origin == ServiceOrigin::Runtree
                                        && p.kind == PaneKind::Runner
                                })
                                .map(|p| p.pane_id.clone()),
                        });
                        continue;
                    }
                }

                // Validate fixed port availability before running `beforeStart` tasks so
                // port conflicts fail fast before compilation or migrations execute.
                check_service_fixed_ports_available(&mut client, &resolved, svc).await?;

                // Run `beforeStart` one-shot tasks (once per deployment start)
                if opts.run_tasks {
                    for task_id in &svc.before_start {
                        if completed_tasks.insert(task_id.clone()) {
                            let task = resolve_task(config, &resolved, task_id)?;
                            crate::triggers::preflight(
                                &mut client,
                                &resolved.deployment_id,
                                config,
                                &task,
                                true,
                            )
                            .await?;
                            let res = evaluate_maybe_locked(&prepared.locks, &task)
                                .await
                                .map_err(|e| {
                                    e.with_detail("service", svc.id.clone().into())
                                        .with_detail("trigger", "beforeStart".into())
                                })?;
                            tasks_ran.push(res);
                        }
                    }
                }

                let replacing_owned = existing_svc
                    .and_then(|s| s.shared_owners.as_ref())
                    .is_some_and(|owners| !owners.is_empty());
                actions.push(
                    batch
                        .launch(
                            &mut client,
                            config,
                            &resolved,
                            svc,
                            &opts.env_passthrough,
                            opts.wait_ready,
                            replacing_owned,
                            Some((&mut pending_run, start_token)),
                        )
                        .await?,
                );
                if opts.wait_ready && opts.run_tasks {
                    for task_id in &svc.after_ready {
                        if completed_tasks.insert(task_id.clone()) {
                            let task = resolve_task(config, &resolved, task_id)?;
                            crate::triggers::preflight(
                                &mut client,
                                &resolved.deployment_id,
                                config,
                                &task,
                                true,
                            )
                            .await?;
                            tasks_ran.push(
                                evaluate_maybe_locked(&prepared.locks, &task)
                                    .await
                                    .map_err(|e| {
                                        e.with_detail("service", svc.id.clone().into())
                                            .with_detail("trigger", "afterReady".into())
                                    })?,
                            );
                        }
                    }
                }
            }

            if opts.wait_ready {
                observe_runners(&mut client, &mut actions).await?;
            }
            let mut record = resolved.run_record();
            let all_managed_reused = prev_run.is_some()
                && actions
                    .iter()
                    .filter(|a| a.origin == Some(ServiceOrigin::Runtree))
                    .all(|a| a.action == "reused");
            for action in &actions {
                if let Some(origin) = action.origin {
                    record.origins.insert(action.service_id.clone(), origin);
                }
                let readiness = if action.action == "reused" {
                    prev_run
                        .as_ref()
                        .and_then(|prev| prev.startup_readiness.get(&action.service_id).cloned())
                        .or_else(|| Some("reused".to_string()))
                } else {
                    action.observation.readiness.map(str::to_string)
                };
                if let Some(r) = readiness {
                    record
                        .startup_readiness
                        .insert(action.service_id.clone(), r);
                }
            }
            if !opts.run_verify && !resolved.verify.is_empty() {
                if all_managed_reused
                    && let Some(prev) = &prev_run
                    && prev.verify_observed_at.is_some()
                {
                    record.verify_observations = prev.verify_observations.clone();
                    record.verify_configured_count = prev.verify_configured_count;
                    record.verify_observed_at = prev.verify_observed_at.clone();
                    record.verify_stale_reason = prev.verify_stale_reason.clone();
                } else {
                    record.verify_observed_at = Some(runtree_core::timestamp::now_utc_rfc3339());
                }
            }
            if opts.preset.is_some() {
                record.preset = opts.preset.clone();
            }
            let run_key = record.key.clone();
            let subscriptions = opts
                .run_tasks
                .then(|| crate::triggers::subscriptions(config, &resolved, &record))
                .transpose()?;
            client
                .call(RpcMethod::RecordRun {
                    run: record,
                    subscriptions,
                    start_token: Some(start_token),
                    is_restart: false,
                })
                .await?;
            Ok(run_key)
        };
        tokio::select! {
            biased;
            _ = wait_for_start_cancel(&mut cancel_client, &pending_key, start_token) => {
                Err(RuntreeError::new(
                    "START_CANCELLED",
                    format!("Start for run {} was cancelled", resolved.deployment_id),
                    ExitCode::Conflict,
                )
                .with_detail("cancelled", serde_json::json!(true))
                .with_hint("Run `runtree start` again when ready."))
            }
            res = launch_fut => res,
        }
    };
    drop(cancel_client);
    let run_key = match launch_res {
        Ok(key) => key,
        Err(error) => {
            // If `launch_fut` was cancelled mid-RPC, `client`'s socket stream may contain a
            // partial frame; keep it alive until rollback finishes so its connection-scoped
            // op locks keep `stop` serialized behind rollback, then drop it to release them.
            let (mut rollback_client, aborted_client) = if error.code == "START_CANCELLED" {
                match DaemonClient::connect_or_spawn().await {
                    Ok(fresh) => (fresh, Some(client)),
                    Err(_) => return Err(error),
                }
            } else {
                (client, None)
            };
            // Release held task flocks before rollback runs teardown hooks that may share a task.
            drop(prepared.locks);
            batch
                .rollback(
                    &mut rollback_client,
                    &resolved,
                    Some(error.message.clone()),
                    true,
                )
                .await;
            let _ = rollback_client
                .forget_pending_start(pending_key, start_token)
                .await;
            if let Some(aborted) = aborted_client {
                drop(aborted);
            } else {
                if has_shared {
                    let _ = rollback_client.release_op_lock(&shared_lock).await;
                }
                let _ = rollback_client.release_op_lock(&dep_lock).await;
            }
            return Err(launch_error(&mut rollback_client, &resolved, error).await);
        }
    };
    if has_shared {
        let _ = client.release_op_lock(&shared_lock).await;
    }
    let _ = client.release_op_lock(&dep_lock).await;

    drop(prepared.locks);
    let verify_results = if opts.run_verify && !resolved.verify.is_empty() {
        let verify_start_cursor = client.current_cursor().await.ok();
        let checks = run_verify_checks(&resolved).await;
        let observed_at = runtree_core::timestamp::now_utc_rfc3339();
        let check_obs: BTreeMap<String, runtree_protocol::VerifyCheckObservation> = checks
            .iter()
            .map(|c| {
                (
                    c.id.clone(),
                    runtree_protocol::VerifyCheckObservation {
                        ok: c.ok,
                        observed_at: observed_at.clone(),
                    },
                )
            })
            .collect();
        let _ = client
            .call(RpcMethod::RecordVerify {
                key: run_key,
                checks: check_obs,
                configured_count: resolved.verify.len(),
                replace_all: true,
                observed_at,
                valid_ids: Some(resolved.verify.iter().map(|v| v.id.clone()).collect()),
            })
            .await;
        // A runner can exit during a check. Refresh the service rows while
        // preserving the check failure and its focused retry if both failed.
        let observed = observe_runners(&mut client, &mut actions).await;
        let failed_count = checks.iter().filter(|c| !c.ok).count();
        if let Some(first) = checks.iter().find(|c| !c.ok) {
            let first_err = first
                .error
                .as_deref()
                .unwrap_or("verification check failed");
            let logs = crate::diagnostics::verification_logs_since(
                &resolved,
                &checks,
                verify_start_cursor,
            )
            .await;
            let ordered_checks = prioritize_failed_checks(&checks);
            let exited_runners: Vec<(String, Option<i32>)> = actions
                .iter()
                .filter(|a| a.observation.state == Some(ServiceState::Stopped))
                .map(|a| (a.service_id.clone(), a.observation.process_exit_code))
                .collect();
            let (message, hint) = if exited_runners.is_empty() {
                (
                    format!(
                        "Post-start verification failed ({failed_count}/{} checks failed): {first_err}",
                        checks.len()
                    ),
                    format!(
                        "The run was retained. {}",
                        first.retry_hint(&resolved.deployment_id)
                    ),
                )
            } else {
                let exited_summary = crate::live::format_exited_services(&exited_runners);
                (
                    format!(
                        "Post-start verification failed ({failed_count}/{} checks failed): {first_err}; managed service(s) {exited_summary} exited",
                        checks.len()
                    ),
                    format!(
                        "The run was retained, but {exited_summary} exited. {}",
                        crate::live::exited_runner_verify_hint(
                            &resolved.deployment_id,
                            &exited_runners,
                            &resolved,
                            first.request_id.as_deref(),
                        )
                    ),
                )
            };
            let mut err = RuntreeError::new("VERIFY_FAILED", message, ExitCode::ReadyTimeout)
                .with_detail("id", serde_json::json!(resolved.deployment_id))
                .with_detail("phase", "verification".into())
                .with_detail("runRecorded", true.into())
                .with_detail("serviceLogs", serde_json::json!(logs))
                .with_detail("checks", serde_json::json!(ordered_checks))
                .with_detail("services", serde_json::json!(actions))
                .with_hint(hint);
            if !exited_runners.is_empty() {
                err = err.with_detail("runnerState", "exited".into()).with_detail(
                    "exitedServices",
                    crate::live::exited_services_json(&exited_runners),
                );
            }
            return Err(err);
        }
        // Verification runs after RecordRun. Keep the recorded selection
        // available for inspection, including any subsequently exited panes.
        if let Err(error) = observed {
            return Err(launch_error(&mut client, &resolved, error)
                .await
                .with_detail("runRecorded", true.into()));
        }
        checks
    } else {
        vec![]
    };

    startup_logs(&mut client, &mut actions).await;
    let cursor = client.current_cursor().await.ok();
    Ok(StartDeploymentResult {
        deployment_id: resolved.deployment_id,
        worktree_slug: worktree.slug.clone(),
        env_name: env_name.to_string(),
        tasks_ran,
        services: actions,
        links: resolved.sensitive.redact_links(&resolved.links),
        verify_results,
        cursor,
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
    if services.is_empty() && config.worktree.auto_hydrate {
        let args = (
            ctx.clone(),
            config.clone(),
            config_path.to_owned(),
            worktree.clone(),
        );
        tokio::task::spawn_blocking(move || {
            runtree_core::worktrees::hydrate_worktree(
                &args.0,
                &args.1,
                Some(&args.2),
                &args.3,
                &Default::default(),
            )
        })
        .await
        .map_err(|e| RuntreeError::new("SETUP_FAILED", e.to_string(), ExitCode::GeneralError))??;
    }
    Box::pin(restart_service_or_deployment_with_refresh(
        ctx,
        config,
        config_path,
        worktree,
        env_name,
        services,
        wait_ready,
        false,
    ))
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
    Box::pin(restart_service_or_deployment_with_options(
        ctx,
        config,
        config_path,
        worktree,
        env_name,
        services,
        wait_ready,
        refresh_env,
        None,
    ))
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn restart_service_or_deployment_with_options(
    ctx: &RepoContext,
    config: &RuntreeConfig,
    _config_path: &Path,
    worktree: &WorktreeInfo,
    env_name: &str,
    services: &[String],
    wait_ready: bool,
    refresh_env: bool,
    tls_override: Option<bool>,
) -> RuntreeResult<StartDeploymentResult> {
    let plan = runtree_core::composition::catalog(config).resolve(env_name)?;
    for id in services {
        if !plan.selections.contains_key(id) {
            return Err(RuntreeError::new(
                "SERVICE_NOT_FOUND",
                format!("Unknown service `{id}`"),
                ExitCode::NotFound,
            ));
        }
    }
    let initial = resolve_deployment(
        config,
        worktree,
        env_name,
        &ctx.repo_root,
        &ResolveOptions {
            allow_missing_required_env: true,
            tls_override,
            ..Default::default()
        },
    )?;
    let mut client = DaemonClient::connect_or_spawn().await?;

    let env_name = initial.env_name.as_str();
    if !services.is_empty() {
        validate_requested_services(&initial, services)?;
        // Reject unmanaged/external targets and ownership conflicts BEFORE running mutating `prepare` tasks.
        let _ = check_ownership(&mut client, &initial).await?;
        let wanted: BTreeSet<&str> = services.iter().map(String::as_str).collect();
        let pre_panes = client.list_panes().await?;
        let pre_runtime = RuntimeSnapshot::capture(config, &ctx.repo_root, &pre_panes, &[]);
        let pre_existing = pre_runtime.evaluate(&initial);
        for s in &pre_existing.services {
            if wanted.contains(s.id.as_str())
                && matches!(
                    s.origin,
                    ServiceOrigin::Remote | ServiceOrigin::Configuration | ServiceOrigin::External
                )
            {
                return Err(RuntreeError::new(
                    "SERVICE_NOT_MANAGED",
                    format!("runtree does not own `{}` ({})", s.id, s.ownership),
                    ExitCode::Conflict,
                )
                .with_hint(
                    "Only restart a managed service. Use `runtree verify` to check availability.",
                ));
            }
        }
        let mut prepared =
            prepare_with_progress(ctx, config, worktree, &plan, true, |_, _| {}).await?;
        let dep_lock = deployment_key(&initial, ServiceScope::Run).lock_key();
        let silent = runtree_core::worktrees::ProgressSink::default();
        acquire_op_lock_with_notice(
            &mut client,
            &dep_lock,
            "restart",
            START_LOCK_WAIT_MS,
            &silent,
        )
        .await?;
        let previous = match check_ownership(&mut client, &initial).await {
            Ok(prev) => prev,
            Err(e) => {
                let _ = client.release_op_lock(&dep_lock).await;
                return Err(e);
            }
        };
        let pending_start = if previous.is_none() {
            let pending_rec = initial.run_record();
            let pending_key = pending_rec.key.clone();
            match client.begin_start(pending_rec).await {
                Ok(tok) => Some((pending_key, tok)),
                Err(e) => {
                    let _ = client.release_op_lock(&dep_lock).await;
                    return Err(e);
                }
            }
        } else {
            None
        };
        // Hold the repository lock from snapshot through replacement, including
        // when a local restart consumes a shared endpoint.
        let shared_lock = if initial
            .services
            .iter()
            .any(|s| s.scope != ServiceScope::Run)
        {
            let key = deployment_key(&initial, ServiceScope::Repository).operation_lock();
            if let Err(e) = acquire_op_lock_with_notice(
                &mut client,
                &key,
                "restart",
                START_LOCK_WAIT_MS,
                &silent,
            )
            .await
            {
                if let Some((ref pk, tok)) = pending_start {
                    let _ = client.forget_pending_start(pk.clone(), tok).await;
                }
                let _ = client.release_op_lock(&dep_lock).await;
                return Err(e);
            }
            Some(key)
        } else {
            None
        };
        let preflight: RuntreeResult<(
            runtree_protocol::DeploymentStatus,
            ResolvedDeployment,
            RunRecord,
        )> = async {
            let existing_panes = client.list_panes().await?;
            let mut inputs = ResolveOptions {
                tls_override,
                ..Default::default()
            };
            let runtime = RuntimeSnapshot::capture(config, &ctx.repo_root, &existing_panes, &[]);
            let existing = runtime.evaluate(&initial);
            for s in &existing.services {
                if wanted.contains(s.id.as_str())
                    && matches!(
                        s.origin,
                        ServiceOrigin::Remote
                            | ServiceOrigin::Configuration
                            | ServiceOrigin::External
                    )
                {
                    return Err(RuntreeError::new(
                        "SERVICE_NOT_MANAGED",
                        format!("runtree does not own `{}` ({})", s.id, s.ownership),
                        ExitCode::Conflict,
                    )
                    .with_hint(
                        "Only restart a managed service. Use `runtree verify` to check availability.",
                    ));
                }
            }
            RuntimeSnapshot::external_ports(&initial, &existing, &mut inputs, |_| true)?;
            prepare_allocated_ports(&mut client, &existing_panes, &initial, &mut inputs).await?;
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
                    env_command_values,
                    missing_env_commands,
                    ..inputs
                },
            )?;
            let targets: Vec<&ResolvedService> = resolved
                .services
                .iter()
                .filter(|s| wanted.contains(s.id.as_str()))
                .collect();

            let owner = &resolved.deployment_id;
            for svc in &targets {
                let key = resolved.service_key(svc);
                if existing_panes.iter().any(|p| {
                    p.running
                        && p.kind == PaneKind::Runner
                        && p.service_id == svc.id
                        && p.deployment_key() == key
                        && (p.route_port != svc.route.as_ref().and_then(|r| r.allocated_port)
                            || p.allocated_ports != svc.allocated_ports)
                }) {
                    return Err(RuntreeError::new(
                        "SERVICE_ENDPOINT_CHANGED",
                        format!("Targeted restart would change live ports for `{}`", svc.id),
                        ExitCode::Conflict,
                    )
                    .with_detail("service", serde_json::json!(svc.id))
                    .with_hint("Restore the prior port settings or stop affected consumers before changing the service endpoints."));
                }
                // Restart may change a private launch. It must not silently rebind
                // another run's shared process to this caller's inputs.
                if svc.scope != ServiceScope::Run
                    && existing
                        .services
                        .iter()
                        .find(|s| s.id == svc.id)
                        .and_then(|s| s.shared_owners.as_ref())
                        .is_some_and(|owners| owners.iter().any(|o| o != owner))
                {
                    client
                        .call(RpcMethod::CheckLaunch(Box::new(
                            build_start_service_request(config, &resolved, svc, &[])?,
                        )))
                        .await?;
                }
            }

            let record = previous.clone().unwrap_or_else(|| resolved.run_record());
            let mut preview_record = record.clone();
            for svc in &targets {
                preview_record
                    .origins
                    .insert(svc.id.clone(), ServiceOrigin::Runtree);
                preview_record.scopes.insert(svc.id.clone(), svc.scope);
                preview_record
                    .dependencies
                    .insert(svc.id.clone(), svc.depends_on.clone());
            }
            // Preflight active subscriptions before stopping any targeted service.
            for spec in crate::triggers::subscriptions(config, &resolved, &preview_record)? {
                client
                    .call(RpcMethod::CheckTask {
                        run_id: preview_record.id.clone(),
                        reconcile: true,
                        subscription: Box::new(spec),
                    })
                    .await?;
            }
            if resolved.routing_enabled
                && targets.iter().any(|s| {
                    s.route
                        .as_ref()
                        .map(|r| r.mode == RouteMode::Proxy)
                        .unwrap_or(false)
                })
            {
                client
                    .ensure_proxy(crate::proxy::listener_settings(&resolved))
                    .await?;
            }
            {
                let run_dir_to_create = resolved.run_dir.clone();
                let wt_dir_to_create = resolved.worktree_data_dir.clone();
                tokio::task::spawn_blocking(move || {
                    if let Some(ref rd) = run_dir_to_create {
                        runtree_core::paths::ensure_scratch_dir(Path::new(rd))?;
                    }
                    if let Some(ref dd) = wt_dir_to_create {
                        runtree_core::paths::ensure_scratch_dir(Path::new(dd))?;
                    }
                    Ok::<(), RuntreeError>(())
                })
                .await
                .map_err(|e| {
                    RuntreeError::new(
                        "TASK_JOIN_ERROR",
                        format!("Scratch directory setup task panicked: {e}"),
                        ExitCode::GeneralError,
                    )
                })??;
            }
            Ok((existing, resolved, record))
        }
        .await;
        let (existing, resolved, mut record) = match preflight {
            Ok(ready) => ready,
            Err(e) => {
                if let Some((pk, tok)) = pending_start {
                    let _ = client.forget_pending_start(pk, tok).await;
                }
                if let Some(key) = &shared_lock {
                    let _ = client.release_op_lock(key).await;
                }
                let _ = client.release_op_lock(&dep_lock).await;
                return Err(e);
            }
        };
        let targets: Vec<&ResolvedService> = resolved
            .services
            .iter()
            .filter(|s| wanted.contains(s.id.as_str()))
            .collect();

        let mut results = Vec::new();
        let mut batch = LaunchBatch::default();
        let launch: RuntreeResult<()> = async {
            for svc in targets {
                let replacing_owned = record.origins.get(&svc.id) == Some(&ServiceOrigin::Runtree)
                    || existing
                        .services
                        .iter()
                        .find(|s| s.id == svc.id)
                        .and_then(|s| s.shared_owners.as_ref())
                        .is_some_and(|owners| !owners.is_empty());
                client
                    .stop_service(StopServiceRequest {
                        deployment: resolved.service_key(svc),
                        service_id: svc.id.clone(),
                        force: false,
                        skip_hooks: true,
                        timeout_override_ms: None,
                    })
                    .await?;
                let mut action = batch
                    .launch(
                        &mut client,
                        config,
                        &resolved,
                        svc,
                        &[],
                        wait_ready,
                        replacing_owned,
                        None,
                    )
                    .await?;
                action.action = "restarted".into();
                record.startup_readiness.remove(&svc.id);
                if let Some(r) = action.observation.readiness {
                    record
                        .startup_readiness
                        .insert(svc.id.clone(), r.to_string());
                }
                results.push(action);
                record
                    .origins
                    .insert(svc.id.clone(), ServiceOrigin::Runtree);
                record.scopes.insert(svc.id.clone(), svc.scope);
                record
                    .dependencies
                    .insert(svc.id.clone(), svc.depends_on.clone());
            }
            if record.verify_observed_at.is_some() && !record.verify_observations.is_empty() {
                record.verify_stale_reason = Some("service-restarted".into());
            }
            if wait_ready {
                observe_runners(&mut client, &mut results).await?;
            }
            let subscriptions = Some(crate::triggers::subscriptions(config, &resolved, &record)?);
            client
                .call(RpcMethod::RecordRun {
                    run: record.clone(),
                    subscriptions,
                    start_token: pending_start.as_ref().map(|(_, tok)| *tok),
                    is_restart: true,
                })
                .await?;
            Ok(())
        }
        .await;
        if let Err(error) = launch {
            // Release held task flocks before rollback runs teardown hooks that may share a task.
            prepared.locks.clear();
            // Preserve the active run's timeline/marks when rolling back a failed partial restart.
            let archive_whole_run = previous.is_none();
            batch
                .rollback(
                    &mut client,
                    &resolved,
                    Some(error.message.clone()),
                    archive_whole_run,
                )
                .await;
            if let Some((pk, tok)) = pending_start {
                let _ = client.forget_pending_start(pk, tok).await;
            }
            if let Some(mut prev_rec) = previous {
                for id in &wanted {
                    prev_rec.startup_readiness.remove(*id);
                }
                if prev_rec.verify_observed_at.is_some() && !prev_rec.verify_observations.is_empty()
                {
                    prev_rec.verify_stale_reason = Some("service-restarted".into());
                }
                let _ = client
                    .call(RpcMethod::RecordRun {
                        run: prev_rec,
                        subscriptions: None,
                        start_token: None,
                        is_restart: false,
                    })
                    .await;
            }
            if let Some(ref lock) = shared_lock {
                let _ = client.release_op_lock(lock).await;
            }
            let _ = client.release_op_lock(&dep_lock).await;
            return Err(launch_error(&mut client, &resolved, error).await);
        }
        if let Some(ref lock) = shared_lock {
            let _ = client.release_op_lock(lock).await;
        }
        let _ = client.release_op_lock(&dep_lock).await;

        startup_logs(&mut client, &mut results).await;
        let cursor = client.current_cursor().await.ok();
        return Ok(StartDeploymentResult {
            deployment_id: resolved.deployment_id,
            worktree_slug: worktree.slug.clone(),
            env_name: env_name.to_string(),
            tasks_ran: prepared.results,
            services: results,
            links: resolved.sensitive.redact_links(&resolved.links),
            verify_results: vec![],
            cursor,
        });
    }

    let mut prepared = prepare_with_progress(ctx, config, worktree, &plan, true, |_, _| {}).await?;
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
    let inputs = ResolveOptions {
        env_command_values,
        missing_env_commands,
        tls_override,
        ..Default::default()
    };
    let validated = resolve_deployment(config, worktree, env_name, &ctx.repo_root, &inputs)?;
    let key = validated.run_record().key;
    let silent = runtree_core::worktrees::ProgressSink::default();
    acquire_op_lock_with_notice(
        &mut client,
        &key.lock_key(),
        "restart",
        START_LOCK_WAIT_MS,
        &silent,
    )
    .await?;
    if let Some(record) = client.ping().await?.runs.into_iter().find(|r| r.key == key) {
        if record
            .scopes
            .values()
            .any(|scope| *scope != ServiceScope::Run)
        {
            let shared = deployment_key(&validated, ServiceScope::Repository).operation_lock();
            acquire_op_lock_with_notice(
                &mut client,
                &shared,
                "restart",
                START_LOCK_WAIT_MS,
                &silent,
            )
            .await?;
        }
        // Release held prepare task flocks before `stop_locked` runs teardown hooks that may share a task.
        prepared.locks.clear();
        crate::stop::stop_locked(&mut client, record, &StopOptions::default()).await?;
    }

    Box::pin(start_prepared(
        ctx,
        config,
        &validated,
        &StartOptions {
            wait_ready,
            run_tasks: true,
            run_verify: wait_ready,
            no_reuse: false,
            proxy_override: None,
            tls_override,
            preset: initial.preset.clone(),
            env_passthrough: vec![],
            progress: Default::default(),
            refresh_env,
        },
        prepared,
        Some(inputs),
        client,
    ))
    .await
}

/// Stably places failing checks ahead of passing checks and omits verbose HTTP
/// timing on passing checks so truncated failure outputs always surface the failing check first.
pub fn prioritize_failed_checks(checks: &[VerifyCheckResult]) -> Vec<VerifyCheckResult> {
    let mut ordered = Vec::with_capacity(checks.len());
    for c in checks.iter().filter(|c| !c.ok) {
        ordered.push(c.clone());
    }
    for c in checks.iter().filter(|c| c.ok) {
        let mut slim = c.clone();
        slim.timing = None;
        ordered.push(slim);
    }
    ordered
}

pub async fn record_verify_results(
    resolved: &ResolvedDeployment,
    checks: &[VerifyCheckResult],
    configured_count: usize,
    replace_all: bool,
    valid_ids: Vec<String>,
) {
    let Ok(Some(mut client)) = DaemonClient::try_connect().await else {
        return;
    };
    let observed_at = runtree_core::timestamp::now_utc_rfc3339();
    let check_obs: BTreeMap<String, runtree_protocol::VerifyCheckObservation> = checks
        .iter()
        .map(|c| {
            (
                c.id.clone(),
                runtree_protocol::VerifyCheckObservation {
                    ok: c.ok,
                    observed_at: observed_at.clone(),
                },
            )
        })
        .collect();
    let run_key = DeploymentKey::new(
        &resolved.repo_root,
        &resolved.env_name,
        &resolved.worktree.path,
        ServiceScope::Run,
    );
    let _ = client
        .call(RpcMethod::RecordVerify {
            key: run_key,
            checks: check_obs,
            configured_count,
            replace_all,
            observed_at,
            valid_ids: Some(valid_ids),
        })
        .await;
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
        let baseline = matches!(
            k.as_str(),
            "HOME"
                | "USER"
                | "LOGNAME"
                | "SHELL"
                | "LANG"
                | "NO_COLOR"
                | "TMPDIR"
                | "TMP"
                | "TEMP"
                | "TZ"
                | "XDG_RUNTIME_DIR"
                | "XDG_CONFIG_HOME"
                | "XDG_CACHE_HOME"
                | "XDG_DATA_HOME"
        ) || k.starts_with("LC_");
        let inherited = svc.inherit_env && k != "PORT" && k != "HOST" && !k.starts_with("RUNTREE_");
        if (baseline
            || inherited
            || svc.env_passthrough.contains(&k)
            || cli_passthrough.contains(&k))
            && !runtree_core::resolver::matches_env_exclude(&k, &svc.env_exclude)
        {
            caller_env.insert(k, v);
        }
    }

    (caller_path, caller_env)
}

fn resolve_teardown_hooks(
    config: &RuntreeConfig,
    resolved: &ResolvedDeployment,
    task_ids: &[String],
) -> RuntreeResult<Vec<runtree_protocol::TeardownHookSpec>> {
    let mut hooks = Vec::with_capacity(task_ids.len());
    let caller_path = std::env::var("PATH").ok();
    for task_id in task_ids {
        let mut task = resolve_task(config, resolved, task_id)?;
        if let Some(ref path) = caller_path {
            task.env
                .entry("PATH".into())
                .or_insert_with(|| path.clone());
        }
        let sensitive = task.sensitive.clone();
        hooks.push(runtree_protocol::TeardownHookSpec { task, sensitive });
    }
    Ok(hooks)
}

fn build_start_service_request(
    config: &RuntreeConfig,
    resolved: &ResolvedDeployment,
    svc: &ResolvedService,
    cli_passthrough: &[String],
) -> RuntreeResult<StartServiceRequest> {
    let eff_dep_id = match svc.scope {
        ServiceScope::Repository => {
            runtree_core::resolver::make_shared_deployment_id(&resolved.project, &svc.environment)
        }
        ServiceScope::Run => resolved.deployment_id.clone(),
        ServiceScope::Worktree => runtree_core::composition::run_id(
            &resolved.repo_root,
            &resolved.worktree.path,
            &svc.environment,
        ),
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
        public_hostname: r.public_hostname.clone(),
        paths: r.paths.clone(),
        url: r.url.clone(),
        https: r.https,
        proxy_port: r.proxy_port,
        proxy_bind: Some(resolved.routing_bind.clone()),
        proxy_tld: Some(resolved.routing_tld.clone()),
        bind_host: r.bind_host.clone(),
        is_default_fallback: r.is_default_fallback,
        port_var: r.port_var.clone(),
        host_var: r.host_var.clone(),
        app_port: r.app_port,
        allocated_port: r.allocated_port,
        cert_path: resolved.routing_cert.clone(),
        key_path: resolved.routing_key.clone(),
        cookie_domain: r.cookie_domain.clone(),
        public_cookie_domain: r
            .cookie_domain
            .as_ref()
            .and_then(|_| resolved.routing_public_domain.clone()),
    });

    let (caller_path, caller_env) = collect_caller_env(svc, cli_passthrough);
    let before_stop = resolve_teardown_hooks(config, resolved, &svc.before_stop)?;
    let after_stop = resolve_teardown_hooks(config, resolved, &svc.after_stop)?;

    let sensitive = resolved.sensitive.relevant_to(&format!(
        "{}\n{}\n{}\n{}\n{}",
        svc.command,
        svc.env.values().cloned().collect::<Vec<_>>().join("\n"),
        caller_env.values().cloned().collect::<Vec<_>>().join("\n"),
        splits
            .iter()
            .filter_map(|s| s.command.as_deref())
            .collect::<Vec<_>>()
            .join("\n"),
        serde_json::to_string(&svc.health).expect("serializable health check")
    ));
    Ok(StartServiceRequest {
        sensitive,
        deployment_id: eff_dep_id,
        repo_root: resolved.repo_root.clone(),
        worktree_slug: resolved.worktree.slug.clone(),
        worktree_path: resolved.worktree.path.clone(),
        env_name: resolved.service_key(svc).env_name,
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
        stdio: svc.stdio,
        limits: svc.limits.clone(),
        before_stop,
        after_stop,
        cols: 100,
        rows: 30,
    })
}

async fn check_service_fixed_ports_available(
    client: &mut DaemonClient,
    resolved: &ResolvedDeployment,
    svc: &ResolvedService,
) -> RuntreeResult<()> {
    let mut fixed_ports: Vec<(u16, crate::port_allocator::FixedPortSource<'_>)> = Vec::new();
    for (name, fixed) in &svc.named_ports {
        if let Some(port) = fixed {
            fixed_ports.push((
                *port,
                crate::port_allocator::FixedPortSource::NamedPort(name),
            ));
        }
    }
    if let Some(port) = svc.route.as_ref().and_then(|r| r.app_port) {
        fixed_ports.push((port, crate::port_allocator::FixedPortSource::RouteAppPort));
    }
    if fixed_ports.is_empty() {
        return Ok(());
    }
    let panes = client.list_panes().await?;
    let own_key = resolved.service_key(svc);
    let service_id = svc.id.clone();
    let owned_ports: Vec<(u16, Option<String>)> = fixed_ports
        .into_iter()
        .map(|(port, source)| {
            let named = match source {
                crate::port_allocator::FixedPortSource::NamedPort(name) => Some(name.to_string()),
                crate::port_allocator::FixedPortSource::RouteAppPort => None,
            };
            (port, named)
        })
        .collect();
    tokio::task::spawn_blocking(move || {
        for (port, named) in owned_ports {
            let source = match named.as_deref() {
                Some(name) => crate::port_allocator::FixedPortSource::NamedPort(name),
                None => crate::port_allocator::FixedPortSource::RouteAppPort,
            };
            crate::port_allocator::check_fixed_port_available_against_panes(
                &panes,
                Some((&own_key, service_id.as_str())),
                &service_id,
                port,
                source,
            )
            .map_err(|err| err.with_detail("phase", "launch".into()))?;
        }
        Ok(())
    })
    .await
    .map_err(|e| {
        RuntreeError::new(
            "PORT_CHECK_ERROR",
            format!("Port availability check task failed: {e}"),
            ExitCode::GeneralError,
        )
    })??;
    Ok(())
}

fn is_loopback_host(host: &str) -> bool {
    let trimmed = host.trim().trim_matches(['[', ']']);
    trimmed.eq_ignore_ascii_case("localhost")
        || trimmed.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

fn expects_loopback_bind(resolved: &ResolvedDeployment, svc: &ResolvedService) -> bool {
    if !is_loopback_host(&resolved.routing_bind) {
        return false;
    }
    if let Some(route) = &svc.route
        && let Some(ref bind_host) = route.bind_host
    {
        return is_loopback_host(bind_host);
    }
    true
}

fn expected_service_ports(
    svc: &ResolvedService,
    started_allocated_port: Option<u16>,
) -> BTreeSet<u16> {
    let mut ports = BTreeSet::new();
    if let Some(p) = started_allocated_port {
        ports.insert(p);
    }
    if let Some(p) = svc
        .route
        .as_ref()
        .and_then(|r| r.allocated_port.or(r.app_port))
    {
        ports.insert(p);
    }
    ports.extend(svc.allocated_ports.values().copied());
    ports.extend(svc.named_ports.values().flatten().copied());
    if ports.is_empty()
        && let Some(ready) = &svc.ready
    {
        if let Some(ref tcp) = ready.tcp
            && let Some((host, _)) = tcp.rsplit_once(':')
            && is_loopback_host(host)
            && let Some(p) = parse_tcp_port(tcp)
        {
            ports.insert(p);
        }
        if let Some(ref http) = ready.http
            && let Ok(parsed) = url::Url::parse(http)
            && parsed.host_str().is_some_and(is_loopback_host)
            && let Some(p) = parsed.port_or_known_default()
        {
            ports.insert(p);
        }
    }
    ports
}

fn wildcard_listener_warning_from_snapshot(
    resolved: &ResolvedDeployment,
    svc: &ResolvedService,
    runner_pid: Option<u32>,
    started_allocated_port: Option<u16>,
    snapshot: &SystemProcessSnapshot,
) -> Option<String> {
    let pid = runner_pid?;
    if !expects_loopback_bind(resolved, svc) {
        return None;
    }
    let expected_ports = expected_service_ports(svc, started_allocated_port);
    if expected_ports.is_empty() {
        return None;
    }
    let wildcard_endpoints: BTreeSet<String> = snapshot
        .find_listening_sockets_for_tree(pid)
        .into_iter()
        .filter(|sock| sock.is_wildcard && expected_ports.contains(&sock.port))
        .map(|sock| {
            let addr = sock.bind_addr.as_deref().unwrap_or("*");
            if addr.contains(':') {
                format!("[{addr}]:{}", sock.port)
            } else {
                format!("{addr}:{}", sock.port)
            }
        })
        .collect();
    if wildcard_endpoints.is_empty() {
        return None;
    }
    let list = wildcard_endpoints
        .into_iter()
        .collect::<Vec<_>>()
        .join(", ");
    Some(format!(
        "warning: listening on wildcard address {list} while loopback-only binding is expected — bind to 127.0.0.1 or set routing.bind / route.bindHost if remote access is intended"
    ))
}

async fn detect_wildcard_listener_warning(
    resolved: &ResolvedDeployment,
    svc: &ResolvedService,
    runner_pid: Option<u32>,
    started_allocated_port: Option<u16>,
) -> Option<String> {
    let pid = runner_pid?;
    if !expects_loopback_bind(resolved, svc) {
        return None;
    }
    if expected_service_ports(svc, started_allocated_port).is_empty() {
        return None;
    }
    let snapshot = tokio::task::spawn_blocking(SystemProcessSnapshot::capture)
        .await
        .ok()?;
    wildcard_listener_warning_from_snapshot(
        resolved,
        svc,
        Some(pid),
        started_allocated_port,
        &snapshot,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use runtree_core::process_probe::{ListeningSocket, OsProcessInfo};
    use runtree_protocol::{AgentOrigin, RuntreeConfig};

    fn resolve_fixture(value: serde_json::Value) -> ResolvedDeployment {
        let cfg: RuntreeConfig = serde_json::from_value(value).unwrap();
        cfg.validate().unwrap();
        let wt = WorktreeInfo {
            path: "/tmp/repo".into(),
            head: "abc".into(),
            branch: Some("main".into()),
            slug: "main".into(),
            is_main: true,
            is_detached: false,
            is_locked: false,
            is_prunable: false,
            origin: AgentOrigin::Main,
        };
        let mut opts = ResolveOptions::default();
        opts.allocated_ports.insert("app".into(), 4123);
        resolve_deployment(&cfg, &wt, "app=local", "/tmp/repo", &opts).unwrap()
    }

    #[test]
    fn wildcard_listener_warning_fires_for_loopback_service_and_skips_remote_config() {
        let dep = resolve_fixture(serde_json::json!({
            "version": 1,
            "project": "demo",
            "services": {
                "app": {
                    "environments": {
                        "local": {
                            "command": "run-server",
                            "route": true
                        }
                    }
                }
            }
        }));
        let svc = &dep.services[0];

        let mut procs = BTreeMap::new();
        procs.insert(
            100,
            OsProcessInfo {
                pid: 100,
                ppid: Some(1),
                command: "sh -c run-server".into(),
                cwd: None,
            },
        );
        procs.insert(
            101,
            OsProcessInfo {
                pid: 101,
                ppid: Some(100),
                command: "run-server".into(),
                cwd: None,
            },
        );

        // Descendant bound to 0.0.0.0 on the allocated port triggers warning.
        let wildcard_snap = SystemProcessSnapshot {
            processes: procs.clone(),
            listeners: vec![ListeningSocket {
                pid: 101,
                port: 4123,
                process_name: "run-server".into(),
                bind_addr: Some("0.0.0.0".into()),
                is_wildcard: true,
            }],
            probe_restricted: false,
            probe_warning: None,
        };
        let note = wildcard_listener_warning_from_snapshot(
            &dep,
            svc,
            Some(100),
            Some(4123),
            &wildcard_snap,
        )
        .expect("expected wildcard listener warning");
        assert!(note.contains("0.0.0.0:4123"), "{note}");
        assert!(note.contains("loopback-only"), "{note}");

        // IPv6 wildcard `::` also triggers warning with bracketed formatting.
        let wildcard_v6_snap = SystemProcessSnapshot {
            processes: procs.clone(),
            listeners: vec![ListeningSocket {
                pid: 101,
                port: 4123,
                process_name: "run-server".into(),
                bind_addr: Some("::".into()),
                is_wildcard: true,
            }],
            probe_restricted: false,
            probe_warning: None,
        };
        let v6_note = wildcard_listener_warning_from_snapshot(
            &dep,
            svc,
            Some(100),
            Some(4123),
            &wildcard_v6_snap,
        )
        .expect("expected IPv6 wildcard listener warning");
        assert!(v6_note.contains("[::]:4123"), "{v6_note}");

        // Loopback bind produces no warning.
        let loopback_snap = SystemProcessSnapshot {
            processes: procs,
            listeners: vec![ListeningSocket {
                pid: 101,
                port: 4123,
                process_name: "run-server".into(),
                bind_addr: Some("127.0.0.1".into()),
                is_wildcard: false,
            }],
            probe_restricted: false,
            probe_warning: None,
        };
        assert!(
            wildcard_listener_warning_from_snapshot(
                &dep,
                svc,
                Some(100),
                Some(4123),
                &loopback_snap,
            )
            .is_none()
        );

        // Explicit remote `routing.bind: "0.0.0.0"` suppresses the warning.
        let remote_dep = resolve_fixture(serde_json::json!({
            "version": 1,
            "project": "demo",
            "routing": {
                "bind": "0.0.0.0"
            },
            "services": {
                "app": {
                    "environments": {
                        "local": {
                            "command": "run-server",
                            "route": true
                        }
                    }
                }
            }
        }));
        assert!(
            wildcard_listener_warning_from_snapshot(
                &remote_dep,
                &remote_dep.services[0],
                Some(100),
                Some(4123),
                &wildcard_snap,
            )
            .is_none()
        );

        // Explicit `route.bindHost: "0.0.0.0"` suppresses the warning.
        let bind_host_dep = resolve_fixture(serde_json::json!({
            "version": 1,
            "project": "demo",
            "services": {
                "app": {
                    "environments": {
                        "local": {
                            "command": "run-server",
                            "route": {
                                "bindHost": "0.0.0.0"
                            }
                        }
                    }
                }
            }
        }));
        assert!(
            wildcard_listener_warning_from_snapshot(
                &bind_host_dep,
                &bind_host_dep.services[0],
                Some(100),
                Some(4123),
                &wildcard_snap,
            )
            .is_none()
        );
    }
}
