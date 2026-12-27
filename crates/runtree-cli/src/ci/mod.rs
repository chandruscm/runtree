//! Atomic ephemeral CI engine (`runtree ci` / `runtree start --ephemeral --exec`).
//!
//! Runs a complete hermetic lifecycle in a short temporary state directory with its
//! own private daemon, bounded startup + verification + optional command execution,
//! pre-teardown redacted diagnostics, signal-budgeted teardown, and CI reports
//! (JUnit XML + Markdown summary).

mod diagnostics;
mod exec;
mod reports;
mod state_dir;

use std::collections::{BTreeMap, BTreeSet};
use std::io::IsTerminal as _;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;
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
use runtree_protocol::{
    ConfirmMode, DeploymentKey, ExitCode, ResolvedDeployment, RuntreeError, RuntreeResult,
    SensitiveValues, ServiceScope, StopServiceRequest,
};

use crate::cli_args::MAX_TIMEOUT_MS;
use crate::lifecycle::{
    ConfirmationDecision, enforce_confirmation_policy, prompt_cli_confirmation,
};
use crate::output::{self, should_emit_json, stderr_progress_sink};

use diagnostics::collect_pre_teardown_diagnostics;
use exec::run_ci_exec_command;
use reports::{
    emit_json_report, emit_text_summary, render_junit_xml, render_summary_markdown,
    write_report_file,
};
use state_dir::EphemeralDaemon;

pub(crate) use state_dir::EphemeralStateDir;

pub(crate) const DEFAULT_CI_TIMEOUT_MS: u64 = 5 * 60 * 1_000;
pub(crate) const DEFAULT_SHUTDOWN_TIMEOUT_MS: u64 = 6_000;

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
pub(super) struct ServiceStartupOutcome {
    pub(super) service: String,
    pub(super) ok: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) aborted: bool,
    pub(super) action: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) port: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) pid: Option<u32>,
    pub(super) duration_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ExecOutcome {
    pub(super) ran: bool,
    pub(super) ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) service: Option<String>,
    pub(super) command: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) exit_code: Option<i32>,
    pub(super) duration_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) stdout: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) stderr: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) error: Option<String>,
    pub(super) timed_out: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) signal: Option<i32>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct FailingRequestSummary {
    pub(super) request_id: String,
    pub(super) method: String,
    pub(super) host: String,
    pub(super) path: String,
    pub(super) status: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) service: Option<String>,
    pub(super) ttfb_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CiReport {
    pub(super) run_id: String,
    pub(super) project: String,
    pub(super) worktree: String,
    pub(super) selection: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) preset: Option<String>,
    pub(super) exit_code: i32,
    pub(super) duration_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) interrupted_by_signal: Option<i32>,
    pub(super) timed_out: bool,
    pub(super) startup_ok: bool,
    pub(super) startup_duration_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) startup_error: Option<String>,
    pub(super) services: Vec<ServiceStartupOutcome>,
    pub(super) verify_ok: bool,
    pub(super) verify_skipped: bool,
    pub(super) verify_duration_ms: u64,
    pub(super) verify_checks: Vec<VerifyCheckResult>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) exec: Option<ExecOutcome>,
    pub(super) failing_requests: Vec<FailingRequestSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) junit_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) summary_markdown_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) diagnostics_dir: Option<String>,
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

pub(super) struct SignalWatcher {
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
    pub(super) async fn recv_signal(&mut self) -> i32 {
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
    let request = crate::target::composition_request_with_hint(
        &catalog,
        opts.preset.as_deref(),
        Vec::new(),
        opts.explicit_selections.clone(),
        Some(runtree_core::composition::PresetHint::Flag {
            command: "runtree ci",
            suffix: "",
        }),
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
        match Box::pin(resolve_service_context_with_options_and_reuse(
            &loaded.config,
            &ctx.repo_root,
            &wt,
            &env_key,
            live_opts,
            !opts.no_external_reuse,
        ))
        .await
        {
            Ok(dep) => {
                sensitive = sensitive.merge(&dep.sensitive);
                resolved_dep = Some(dep);
            }
            Err(err) => {
                startup_ok = false;
                Box::pin(refresh_sensitive_best_effort(
                    &loaded.config,
                    &ctx.repo_root,
                    &wt,
                    &env_key,
                    &opts,
                    &mut sensitive,
                ))
                .await;
                startup_error = Some(sensitive.redact_error(err));
            }
        }
    } else if !startup_ok {
        Box::pin(refresh_sensitive_best_effort(
            &loaded.config,
            &ctx.repo_root,
            &wt,
            &env_key,
            &opts,
            &mut sensitive,
        ))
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
                Box::pin(collect_pre_teardown_diagnostics(
                    &run_key,
                    &run_id,
                    &managed_services,
                    collect_diagnostics
                        .then_some(opts.diagnostics_dir.as_deref())
                        .flatten(),
                    &mut provisional_report,
                    &sensitive,
                )),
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
            Box::pin(stop_selection_bounded(
                &ctx,
                &wt,
                &env_key,
                Some(&loaded.config),
                &stop_opts,
                Some(stop_budget_ms),
            )),
        )
        .await;
    }

    // Force-stop any surviving managed panes (e.g. repository/worktree scope or timed-out beforeStop hooks).
    let sweep_deadline = teardown_deadline
        .checked_sub(Duration::from_millis(150))
        .unwrap_or(teardown_deadline);
    Box::pin(force_stop_surviving_panes(sweep_deadline)).await;

    Box::pin(daemon.shutdown(teardown_deadline)).await;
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
        emit_json_report(&report, &sensitive, opts.compact);
    } else if !opts.quiet {
        emit_text_summary(&report, &sensitive);
    }

    Ok(exit_code)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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
}
