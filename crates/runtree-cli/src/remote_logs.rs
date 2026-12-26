use serde_json::json;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::AsyncReadExt;

use runtree_core::command::worktree_arg;
use runtree_core::config::load_config;
use runtree_daemon::client::DaemonClient;
use runtree_daemon::live::resolve_service_context;
use runtree_daemon::observation::{
    EventClock, LineFramingProcessor, StoredEvent, StoredLogEntry, compile_regexes,
    current_utc_timestamp, event_searchable_text, extract_traceparent_trace_id,
    lookback_utc_timestamps, query_ephemeral_logs,
};
use runtree_daemon::orchestrator::collect_caller_env;
use runtree_daemon::probes::{
    build_interpreter_command, kill_process_group, terminate_child_process_group,
};
use runtree_protocol::{
    ConfirmMode, DeploymentKey, ExitCode, LogQueryRequest, RepoContext, ResolvedService,
    ResolvedServiceLogs, RunRecord, RuntreeError, RuntreeResult, SensitiveValues, ServiceScope,
    TrafficQueryRequest, TrafficRecord, WorktreeInfo, parse_duration_ms,
};

use crate::lifecycle::{ConfirmationPrompt, enforce_or_prompt_confirmation};
use crate::logs::LogsCmdOptions;
use crate::output::{self, should_emit_json};
use crate::{is_tty_interactive, selector_arg};

const DEFAULT_SINCE_SPEC: &str = "5m";
const DEFAULT_SINCE_MS: u64 = 5 * 60 * 1_000;
const DEFAULT_REMOTE_ENV_LINES: usize = 200;
const DEFAULT_DISPLAY_LINES: usize = 80;
const DEFAULT_MAX_LINE_BYTES: usize = 2048;
const MAX_PULL_CAPTURE_BYTES: usize = 8 * 1024 * 1024;
const MAX_ERROR_TAIL_BYTES: usize = 64 * 1024;
const MAX_ERROR_EXCERPT_LINES: usize = 25;
const MAX_ERROR_EXCERPT_BYTES: usize = 8 * 1024;

struct ProcessGroupGuard(Option<u32>);

impl ProcessGroupGuard {
    fn disarm(&mut self) {
        self.0 = None;
    }
}

impl Drop for ProcessGroupGuard {
    fn drop(&mut self) {
        if let Some(pid) = self.0 {
            kill_process_group(pid, true);
        }
    }
}

async fn wait_for_interrupt() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut sigterm = signal(SignalKind::terminate()).ok();
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = async {
                match sigterm.as_mut() {
                    Some(s) => { let _ = s.recv().await; }
                    None => std::future::pending::<()>().await,
                }
            } => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

fn validate_remote_log_flags(service_id: &str, opts: &LogsCmdOptions) -> RuntreeResult<()> {
    let mut unsupported: Vec<&'static str> = Vec::new();
    if opts.after.is_some() {
        unsupported.push("--after");
    }
    if opts.before.is_some() {
        unsupported.push("--before");
    }
    if opts.since_mark.is_some() {
        unsupported.push("--since-mark");
    }
    if opts.until_mark.is_some() {
        unsupported.push("--until-mark");
    }
    if opts.between.is_some() {
        unsupported.push("--between");
    }
    if opts.around_seq.is_some() {
        unsupported.push("--around-seq");
    }
    if opts.around_time.is_some() {
        unsupported.push("--around-time");
    }
    if opts.window.is_some() {
        unsupported.push("--window");
    }
    if opts.since_restart {
        unsupported.push("--since-restart");
    }
    if opts.pane.is_some() {
        unsupported.push("--pane");
    }
    if opts.include_proxy {
        unsupported.push("--include-proxy");
    }
    if opts.include_lifecycle {
        unsupported.push("--include-lifecycle");
    }
    if opts.wait_for.is_some() {
        unsupported.push("--wait-for");
    }
    if opts.wait_quiet.is_some() {
        unsupported.push("--wait-quiet");
    }
    if opts.timeout.is_some() {
        unsupported.push("--timeout");
    }
    if !unsupported.is_empty() {
        return Err(RuntreeError::new(
            "INVALID_ARGS",
            format!(
                "Flag(s) {} are not supported for on-demand remote logs on service \"{service_id}\"",
                unsupported.join(", ")
            ),
            ExitCode::InvalidArgs,
        )
        .with_detail("unsupportedFlags", json!(unsupported))
        .with_hint(
            "Supported flags for on-demand remote logs: --since, -n, --request-id, --grep, --exclude, -B/-A/-C, --collapse, --no-collapse, --count, --max-bytes, --no-truncate-lines, -f, --plain, --compact, --text, --json.",
        ));
    }
    if opts.follow && (opts.before_context > 0 || opts.after_context > 0) {
        return Err(RuntreeError::new(
            "INVALID_ARGS",
            "`-B`, `-A`, and `-C` context lines cannot be combined with `-f`",
            ExitCode::InvalidArgs,
        )
        .with_hint("Omit `-f` to pull logs with surrounding context lines."));
    }
    Ok(())
}

struct BoundedFramedRing {
    framer: LineFramingProcessor,
    entries: VecDeque<StoredLogEntry>,
    approx_bytes: usize,
    max_bytes: usize,
    max_entries: Option<usize>,
    dropped_entries: u64,
}

impl BoundedFramedRing {
    fn new(
        sensitive: SensitiveValues,
        service: String,
        max_bytes: usize,
        max_entries: Option<usize>,
    ) -> Self {
        let pane_id = format!("remote:{service}");
        Self {
            framer: LineFramingProcessor::new(sensitive, service, "runner".to_string(), pane_id, 0),
            entries: VecDeque::new(),
            approx_bytes: 0,
            max_bytes,
            max_entries,
            dropped_entries: 0,
        }
    }

    fn push_bytes(&mut self, data: &[u8], clock: &EventClock) {
        let entries = self.framer.push(data, clock);
        self.push_entries(entries);
    }

    fn finish(&mut self, clock: &EventClock) {
        let entries = self.framer.finish(clock);
        self.push_entries(entries);
    }

    fn push_entries(&mut self, entries: Vec<StoredLogEntry>) {
        for entry in entries {
            self.push_entry(entry);
        }
    }

    fn push_entry(&mut self, entry: StoredLogEntry) {
        let sz = entry.approx_bytes.max(1);
        self.approx_bytes = self.approx_bytes.saturating_add(sz);
        self.entries.push_back(entry);
        while self.entries.len() > 1
            && (self.approx_bytes > self.max_bytes
                || self.max_entries.is_some_and(|max| self.entries.len() > max))
        {
            if let Some(evicted) = self.entries.pop_front() {
                self.approx_bytes = self
                    .approx_bytes
                    .saturating_sub(evicted.approx_bytes.max(1));
                self.dropped_entries = self.dropped_entries.saturating_add(1);
            }
        }
    }

    fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn format_excerpt(&self) -> String {
        if self.entries.is_empty() {
            return String::new();
        }
        let start = self.entries.len().saturating_sub(MAX_ERROR_EXCERPT_LINES);
        let lines: Vec<String> = self
            .entries
            .iter()
            .skip(start)
            .map(|e| e.payload.as_searchable_string().into_owned())
            .collect();
        let mut joined = lines.join("\n");
        if joined.len() > MAX_ERROR_EXCERPT_BYTES {
            let mut cut = joined.len() - MAX_ERROR_EXCERPT_BYTES;
            while cut < joined.len() && !joined.is_char_boundary(cut) {
                cut += 1;
            }
            joined = joined[cut..].to_string();
        }
        joined.trim().to_string()
    }
}

fn format_redacted_excerpt_rings(
    stderr_ring: &BoundedFramedRing,
    stdout_ring: &BoundedFramedRing,
) -> String {
    if !stderr_ring.is_empty() {
        stderr_ring.format_excerpt()
    } else {
        stdout_ring.format_excerpt()
    }
}

fn is_w3c_trace_id(raw: &str) -> Option<String> {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.len() == 32
        && trimmed
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && !trimmed.bytes().all(|b| b == b'0')
    {
        Some(trimmed)
    } else {
        None
    }
}

struct RemoteLogsEnvSpec<'a> {
    mode: &'a str,
    since_spec: &'a str,
    since_explicit: bool,
    since_ms: u64,
    env_lines: usize,
    request_id: Option<&'a str>,
    trace_id: Option<&'a str>,
}

fn build_remote_logs_env(
    svc: &ResolvedService,
    spec: &RemoteLogsEnvSpec<'_>,
) -> BTreeMap<String, String> {
    let (caller_path, mut env) = collect_caller_env(svc, &[]);
    if let Some(p) = caller_path {
        env.entry("PATH".to_string()).or_insert(p);
    }
    for (k, v) in &svc.env {
        env.insert(k.clone(), v.clone());
    }

    // Ensure optional RUNTREE_LOGS_* variables cannot leak in from inherited shell or service env.
    env.remove("RUNTREE_LOGS_SINCE_EXPLICIT");
    env.remove("RUNTREE_LOGS_REQUEST_ID");
    env.remove("RUNTREE_LOGS_TRACE_ID");

    let (cutoff_rfc3339, cutoff_epoch_s, cutoff_epoch_ms) = lookback_utc_timestamps(spec.since_ms);
    let since_secs = if spec.since_ms > 0 {
        (spec.since_ms / 1_000).max(1)
    } else {
        0
    };

    env.insert("RUNTREE_LOGS_SERVICE".into(), svc.id.clone());
    env.insert("RUNTREE_LOGS_ENVIRONMENT".into(), svc.environment.clone());
    env.insert("RUNTREE_LOGS_MODE".into(), spec.mode.into());
    env.insert("RUNTREE_LOGS_SINCE".into(), spec.since_spec.into());
    if spec.since_explicit {
        env.insert("RUNTREE_LOGS_SINCE_EXPLICIT".into(), "1".into());
    }
    env.insert("RUNTREE_LOGS_SINCE_SECONDS".into(), since_secs.to_string());
    env.insert("RUNTREE_LOGS_SINCE_MS".into(), spec.since_ms.to_string());
    env.insert("RUNTREE_LOGS_SINCE_RFC3339".into(), cutoff_rfc3339);
    env.insert(
        "RUNTREE_LOGS_SINCE_EPOCH_S".into(),
        cutoff_epoch_s.to_string(),
    );
    env.insert(
        "RUNTREE_LOGS_SINCE_EPOCH_MS".into(),
        cutoff_epoch_ms.to_string(),
    );
    env.insert("RUNTREE_LOGS_LINES".into(), spec.env_lines.to_string());
    if let Some(rid) = spec.request_id {
        env.insert("RUNTREE_LOGS_REQUEST_ID".into(), rid.into());
    }
    if let Some(tid) = spec.trace_id {
        env.insert("RUNTREE_LOGS_TRACE_ID".into(), tid.into());
    }
    env
}

async fn lookup_proxy_correlation(
    client: Option<&mut DaemonClient>,
    active_run: Option<&RunRecord>,
    request_id: Option<&str>,
) -> (Vec<TrafficRecord>, Option<String>) {
    let Some(rid) = request_id else {
        return (Vec::new(), None);
    };
    let extracted_tid = extract_traceparent_trace_id(rid).or_else(|| is_w3c_trace_id(rid));
    let mut records = Vec::new();
    let mut matched_tid = None;
    if let (Some(c), Some(run)) = (client, active_run) {
        let req = TrafficQueryRequest {
            key: Some(run.key.clone()),
            deployment_id: Some(run.id.clone()),
            service: None,
            status_spec: None,
            errors_only: false,
            request_id: Some(rid.to_string()),
            trace_id: None,
            after_cursor: None,
            since_mark: None,
            since_ms: None,
            include_probes: true,
            limit: Some(64),
        };
        if let Ok(resp) = c.query_traffic(req).await {
            for rec in resp.records {
                if matched_tid.is_none() && !rec.trace_id.is_empty() {
                    matched_tid = Some(rec.trace_id.clone());
                }
                records.push(rec);
            }
        }
        if matched_tid.is_none()
            && let Some(ref tid) = extracted_tid
        {
            let req = TrafficQueryRequest {
                key: Some(run.key.clone()),
                deployment_id: Some(run.id.clone()),
                service: None,
                status_spec: None,
                errors_only: false,
                request_id: None,
                trace_id: Some(tid.clone()),
                after_cursor: None,
                since_mark: None,
                since_ms: None,
                include_probes: true,
                limit: Some(64),
            };
            if let Ok(resp) = c.query_traffic(req).await {
                for rec in resp.records {
                    if matched_tid.is_none() && !rec.trace_id.is_empty() {
                        matched_tid = Some(rec.trace_id.clone());
                    }
                    records.push(rec);
                }
            }
        }
    }
    (records, matched_tid.or(extracted_tid))
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn handle_remote_logs(
    ctx: &RepoContext,
    wt: &WorktreeInfo,
    g_cfg: Option<&Path>,
    selector: &str,
    active_run: Option<&RunRecord>,
    daemon: Option<&mut DaemonClient>,
    service_id: &str,
    opts: LogsCmdOptions,
) -> RuntreeResult<ExitCode> {
    validate_remote_log_flags(service_id, &opts)?;

    // Validate regexes and `--since` before resolving or spawning external commands.
    let _ = compile_regexes(&opts.grep, "--grep")?;
    let _ = compile_regexes(&opts.exclude, "--exclude")?;
    let (since_spec, since_explicit, since_ms) = match opts.since.as_deref() {
        Some(raw) => {
            let trimmed = raw.trim();
            (trimmed.to_string(), true, parse_duration_ms(trimmed)?)
        }
        None => (DEFAULT_SINCE_SPEC.to_string(), false, DEFAULT_SINCE_MS),
    };

    let loaded = load_config(Path::new(&wt.path), Path::new(&ctx.repo_root), g_cfg)?;
    let plan = runtree_core::composition::catalog(&loaded.config).resolve(selector)?;
    if !plan.selections.contains_key(service_id) {
        return Err(RuntreeError::new(
            "SERVICE_NOT_FOUND",
            format!("Service \"{service_id}\" is not part of this selection"),
            ExitCode::NotFound,
        )
        .with_hint(
            "Run `runtree logs --summary` or check `--select` to view the services in this selection.",
        ));
    }
    if !plan.protected.is_empty()
        && (active_run.is_none() || loaded.machine.confirm_mode != ConfirmMode::AllowYes)
    {
        let subject = format!("Remote logs for \"{service_id}\" in \"{selector}\"");
        let hint = format!(
            "If authorized, re-run with `runtree logs {service_id} {} {} --yes`.",
            worktree_arg(&wt.path),
            selector_arg(selector)
        );
        let question = format!("Fetch logs for \"{service_id}\" in \"{selector}\"?");
        enforce_or_prompt_confirmation(&ConfirmationPrompt {
            confirm_mode: loaded.machine.confirm_mode,
            source: loaded.machine.confirm_mode_source.as_deref(),
            yes: opts.yes,
            interactive_tty: is_tty_interactive(opts.json_flag),
            subject: &subject,
            protected: &plan.protected,
            hint_cmd: &hint,
            question: &question,
            summary: "Fetch logs",
        })?;
    }
    let resolved =
        resolve_service_context(&loaded.config, &ctx.repo_root, wt, selector, false, true).await?;

    let svc = resolved
        .services
        .iter()
        .find(|s| s.id == service_id)
        .ok_or_else(|| {
            RuntreeError::new(
                "SERVICE_NOT_FOUND",
                format!("Service \"{service_id}\" is not part of this selection"),
                ExitCode::NotFound,
            )
            .with_hint(
                "Run `runtree logs --summary` or check `--select` to view the services in this selection.",
            )
        })?;

    let Some(logs_cfg) = svc.logs.as_ref() else {
        return Err(RuntreeError::new(
            "LOGS_NOT_CONFIGURED",
            format!(
                "Service \"{}\" ({}) declares `url:` without a `logs:` command",
                svc.id, svc.environment
            ),
            ExitCode::NotFound,
        )
        .with_detail("service", json!(svc.id))
        .with_detail("environment", json!(svc.environment))
        .with_hint(format!(
            "Configure `logs:` under `services.{}.environments.{}` to fetch logs on demand.",
            svc.id, svc.environment
        )));
    };

    let (mode, script) = if opts.follow {
        match logs_cfg.stream.as_deref() {
            Some(s) => ("stream", s),
            None => {
                return Err(RuntreeError::new(
                    "UNSUPPORTED_LOG_MODE",
                    format!(
                        "Service \"{}\" ({}) does not configure `logs.stream` for `-f` follow mode",
                        svc.id, svc.environment
                    ),
                    ExitCode::InvalidArgs,
                )
                .with_detail("service", json!(svc.id))
                .with_detail("environment", json!(svc.environment))
                .with_detail("mode", json!("stream"))
                .with_hint(format!(
                    "Omit `-f` to run a one-shot pull (`runtree logs {}`), or add `logs.stream` under `services.{}.environments.{}`.",
                    svc.id, svc.id, svc.environment
                )));
            }
        }
    } else {
        match logs_cfg.command.as_deref() {
            Some(c) => ("pull", c),
            None => {
                return Err(RuntreeError::new(
                    "UNSUPPORTED_LOG_MODE",
                    format!(
                        "Service \"{}\" ({}) only configures `logs.stream` and has no one-shot `logs.command`",
                        svc.id, svc.environment
                    ),
                    ExitCode::InvalidArgs,
                )
                .with_detail("service", json!(svc.id))
                .with_detail("environment", json!(svc.environment))
                .with_detail("mode", json!("pull"))
                .with_hint(format!(
                    "Pass `-f` to stream (`runtree logs {} -f`), or add `logs.command` under `services.{}.environments.{}`.",
                    svc.id, svc.id, svc.environment
                )));
            }
        }
    };

    let (proxy_records, trace_id) =
        lookup_proxy_correlation(daemon, active_run, opts.request_id.as_deref()).await;

    let env_lines = opts.lines.unwrap_or(DEFAULT_REMOTE_ENV_LINES);
    let child_env = build_remote_logs_env(
        svc,
        &RemoteLogsEnvSpec {
            mode,
            since_spec: &since_spec,
            since_explicit,
            since_ms,
            env_lines,
            request_id: opts.request_id.as_deref(),
            trace_id: trace_id.as_deref(),
        },
    );

    let run_id = active_run
        .map(|r| r.id.clone())
        .unwrap_or_else(|| resolved.deployment_id.clone());
    let run_key = active_run.map(|r| r.key.clone()).unwrap_or_else(|| {
        DeploymentKey::new(&ctx.repo_root, selector, &wt.path, ServiceScope::Run)
    });
    let json_mode = if opts.plain && !opts.json_flag {
        false
    } else {
        should_emit_json(opts.json_flag)
    };

    if opts.follow {
        run_remote_stream(
            svc,
            logs_cfg,
            script,
            &child_env,
            &resolved.sensitive,
            run_id,
            &proxy_records,
            trace_id.as_deref(),
            &opts,
            json_mode,
        )
        .await
    } else {
        run_remote_pull(
            svc,
            logs_cfg,
            script,
            &child_env,
            &resolved.sensitive,
            run_key,
            run_id,
            &proxy_records,
            &opts,
            json_mode,
        )
        .await
    }
}

fn spawn_remote_command(
    svc: &ResolvedService,
    logs_cfg: &ResolvedServiceLogs,
    script: &str,
    child_env: &BTreeMap<String, String>,
    sensitive: &SensitiveValues,
) -> RuntreeResult<tokio::process::Child> {
    let mut cmd = build_interpreter_command(logs_cfg.shell.as_deref(), script)?;
    cmd.env_clear()
        .current_dir(&logs_cfg.cwd)
        .envs(child_env)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(unix)]
    cmd.process_group(0);

    cmd.spawn().map_err(|e| {
        let mut err = RuntreeError::new(
            "LOG_COMMAND_FAILED",
            format!(
                "Failed to spawn on-demand log command for \"{}\" ({}): {}",
                svc.id,
                svc.environment,
                sensitive.redact(&e.to_string())
            ),
            ExitCode::ServiceExited,
        )
        .with_detail("service", json!(svc.id))
        .with_detail("environment", json!(svc.environment))
        .with_detail("output", json!(sensitive.redact(&e.to_string())));
        err = err.with_hint(logs_cfg.hint.clone().unwrap_or_else(|| {
            format!(
                "Check `services.{}.environments.{}.logs` and verify the command and working directory `{}`.",
                svc.id, svc.environment, logs_cfg.cwd
            )
        }));
        err
    })
}

#[allow(clippy::too_many_arguments)]
async fn run_remote_pull(
    svc: &ResolvedService,
    logs_cfg: &ResolvedServiceLogs,
    script: &str,
    child_env: &BTreeMap<String, String>,
    sensitive: &SensitiveValues,
    run_key: DeploymentKey,
    run_id: String,
    proxy_records: &[TrafficRecord],
    opts: &LogsCmdOptions,
    json_mode: bool,
) -> RuntreeResult<ExitCode> {
    let mut child = spawn_remote_command(svc, logs_cfg, script, child_env, sensitive)?;
    let child_pid = child.id();
    let mut pgid_guard = ProcessGroupGuard(child_pid);

    let mut stdout = child.stdout.take();
    let mut stderr = child.stderr.take();
    let clock = EventClock::new();
    let mut stdout_ring = BoundedFramedRing::new(
        sensitive.clone(),
        svc.id.clone(),
        MAX_PULL_CAPTURE_BYTES,
        None,
    );
    let mut stderr_ring = BoundedFramedRing::new(
        sensitive.clone(),
        svc.id.clone(),
        MAX_PULL_CAPTURE_BYTES,
        None,
    );
    let mut out_buf = vec![0u8; 8192];
    let mut err_buf = vec![0u8; 8192];

    const MAX_PULL_TIMEOUT_MS: u64 = 365 * 24 * 60 * 60 * 1_000;
    let deadline = tokio::time::Instant::now()
        .checked_add(Duration::from_millis(
            logs_cfg.timeout_ms.clamp(1, MAX_PULL_TIMEOUT_MS),
        ))
        .unwrap_or_else(tokio::time::Instant::now);
    let mut exit_status: Option<std::process::ExitStatus> = None;
    let mut post_exit_deadline: Option<tokio::time::Instant> = None;
    let mut timed_out = false;
    let mut interrupted = false;
    let interrupt = wait_for_interrupt();
    tokio::pin!(interrupt);

    loop {
        if stdout.is_none() && stderr.is_none() && exit_status.is_some() {
            break;
        }
        let wake_at = match post_exit_deadline {
            Some(pe) if pe < deadline => pe,
            _ => deadline,
        };
        tokio::select! {
            _ = &mut interrupt => {
                interrupted = true;
                break;
            }
            _ = tokio::time::sleep_until(wake_at) => {
                if exit_status.is_some()
                    || post_exit_deadline.is_some_and(|pe| tokio::time::Instant::now() >= pe)
                {
                    // Child already exited; lingering descendant held a pipe open.
                    break;
                }
                timed_out = true;
                break;
            }
            res = async {
                match stdout.as_mut() {
                    Some(s) => s.read(&mut out_buf).await,
                    None => std::future::pending().await,
                }
            } => {
                match res {
                    Ok(0) | Err(_) => stdout = None,
                    Ok(n) => {
                        stdout_ring.push_bytes(&out_buf[..n], &clock);
                    }
                }
            }
            res = async {
                match stderr.as_mut() {
                    Some(s) => s.read(&mut err_buf).await,
                    None => std::future::pending().await,
                }
            } => {
                match res {
                    Ok(0) | Err(_) => stderr = None,
                    Ok(n) => {
                        stderr_ring.push_bytes(&err_buf[..n], &clock);
                    }
                }
            }
            res = async {
                if exit_status.is_none() {
                    child.wait().await
                } else {
                    std::future::pending().await
                }
            } => {
                match res {
                    Ok(st) => {
                        exit_status = Some(st);
                        post_exit_deadline = Some(tokio::time::Instant::now() + Duration::from_millis(200));
                    }
                    Err(_) => {
                        break;
                    }
                }
            }
        }
    }

    if interrupted {
        terminate_child_process_group(&mut child, child_pid).await;
        pgid_guard.disarm();
        return Err(RuntreeError::new(
            "INTERRUPTED",
            format!(
                "On-demand log pull for \"{}\" ({}) was interrupted",
                svc.id, svc.environment
            ),
            ExitCode::GeneralError,
        )
        .with_detail("service", json!(svc.id))
        .with_detail("environment", json!(svc.environment))
        .with_hint("Re-run the command to fetch logs, or pass `-f` to stream until interrupted."));
    }

    stdout_ring.finish(&clock);
    stderr_ring.finish(&clock);

    if timed_out {
        terminate_child_process_group(&mut child, child_pid).await;
        pgid_guard.disarm();
        let excerpt = format_redacted_excerpt_rings(&stderr_ring, &stdout_ring);
        let hint = logs_cfg.hint.clone().unwrap_or_else(|| {
            format!(
                "Increase `services.{}.environments.{}.logs.timeout` or narrow the `--since` window.",
                svc.id, svc.environment
            )
        });
        return Err(RuntreeError::new(
            "LOG_COMMAND_TIMEOUT",
            format!(
                "On-demand log command for \"{}\" ({}) timed out after {}ms",
                svc.id, svc.environment, logs_cfg.timeout_ms
            ),
            ExitCode::ReadyTimeout,
        )
        .with_detail("service", json!(svc.id))
        .with_detail("environment", json!(svc.environment))
        .with_detail("timeoutMs", json!(logs_cfg.timeout_ms))
        .with_detail("output", json!(excerpt))
        .with_hint(hint));
    }

    let status = match exit_status {
        Some(st) => st,
        None => child.wait().await.map_err(|e| {
            RuntreeError::new(
                "LOG_COMMAND_FAILED",
                format!(
                    "Failed waiting for on-demand log command on \"{}\" ({}): {}",
                    svc.id,
                    svc.environment,
                    sensitive.redact(&e.to_string())
                ),
                ExitCode::ServiceExited,
            )
            .with_hint(logs_cfg.hint.clone().unwrap_or_else(|| {
                format!(
                    "Verify `services.{}.environments.{}.logs.command` works directly from `{}`.",
                    svc.id, svc.environment, logs_cfg.cwd
                )
            }))
        })?,
    };
    if let Some(pid) = child_pid {
        kill_process_group(pid, true);
    }
    pgid_guard.disarm();

    if !status.success() {
        let code = status.code().unwrap_or(-1);
        let excerpt = format_redacted_excerpt_rings(&stderr_ring, &stdout_ring);
        let hint = logs_cfg.hint.clone().unwrap_or_else(|| {
            format!(
                "Verify `services.{}.environments.{}.logs.command` works directly from `{}`.",
                svc.id, svc.environment, logs_cfg.cwd
            )
        });
        return Err(RuntreeError::new(
            "LOG_COMMAND_FAILED",
            format!(
                "On-demand log command for \"{}\" ({}) exited with code {code}",
                svc.id, svc.environment
            ),
            ExitCode::ServiceExited,
        )
        .with_detail("service", json!(svc.id))
        .with_detail("environment", json!(svc.environment))
        .with_detail("exitCode", json!(code))
        .with_detail("output", json!(excerpt))
        .with_hint(hint));
    }

    let (entries, dropped_head) = if !stdout_ring.is_empty() || stdout_ring.dropped_entries > 0 {
        (Vec::from(stdout_ring.entries), stdout_ring.dropped_entries)
    } else {
        (Vec::from(stderr_ring.entries), stderr_ring.dropped_entries)
    };

    let plain_mode = opts.plain && !json_mode;
    let collapse = if opts.no_collapse {
        false
    } else if plain_mode {
        opts.collapse_explicit
    } else {
        true
    };
    let max_line_bytes = if opts.no_truncate_lines || plain_mode {
        Some(0)
    } else {
        None
    };
    let effective_lines = opts.lines.unwrap_or(DEFAULT_DISPLAY_LINES);
    let req = LogQueryRequest {
        key: run_key,
        run_id: Some(run_id.clone()),
        services: vec![svc.id.clone()],
        pane_name: None,
        after_cursor: None,
        before_cursor: None,
        since_ms: None,
        since_mark: None,
        until_mark: None,
        between: None,
        around_seq: None,
        around_ts: None,
        window_ms: None,
        since_restart: false,
        request_id: opts.request_id.clone(),
        grep: opts.grep.clone(),
        exclude: opts.exclude.clone(),
        before_context: opts.before_context,
        after_context: opts.after_context,
        count_only: opts.count,
        collapse,
        include_proxy: false,
        include_lifecycle: false,
        lines: Some(u32::try_from(effective_lines).unwrap_or(u32::MAX)),
        max_bytes: opts
            .max_bytes
            .unwrap_or(if plain_mode { 1024 * 1024 } else { 16 * 1024 }),
        max_line_bytes,
        wait_for: None,
        wait_quiet_ms: None,
        timeout_ms: None,
    };

    let mut resp = query_ephemeral_logs(&req, run_id, entries, proxy_records, false)?;
    if dropped_head > 0 {
        resp.truncated = true;
        resp.has_more = true;
        resp.omitted_count = Some(resp.omitted_count.unwrap_or(0).saturating_add(dropped_head));
        if resp.hint.is_none() {
            resp.hint = Some(
                "On-demand log output exceeded the 8 MiB capture buffer; narrow --since or filter with --grep / --exclude."
                    .to_string(),
            );
        }
    }
    if json_mode {
        output::print_json_ok_compact(
            serde_json::to_value(&resp).unwrap_or_else(|_| json!({})),
            &[],
            opts.compact,
        );
    } else if plain_mode {
        'outer: for ev in &resp.events {
            for raw_line in output::format_observation_event_plain_lines(ev) {
                if !output::writeln_stdout(&raw_line) {
                    break 'outer;
                }
            }
        }
    } else {
        output::print_log_query_text(&resp, opts.count);
    }
    Ok(ExitCode::Ok)
}

#[allow(clippy::too_many_arguments)]
async fn run_remote_stream(
    svc: &ResolvedService,
    logs_cfg: &ResolvedServiceLogs,
    script: &str,
    child_env: &BTreeMap<String, String>,
    sensitive: &SensitiveValues,
    run_id: String,
    proxy_records: &[TrafficRecord],
    resolved_trace_id: Option<&str>,
    opts: &LogsCmdOptions,
    json_mode: bool,
) -> RuntreeResult<ExitCode> {
    let grep_regexes = compile_regexes(&opts.grep, "--grep")?;
    let exclude_regexes = compile_regexes(&opts.exclude, "--exclude")?;

    let mut request_needles: BTreeSet<String> = BTreeSet::new();
    if let Some(ref rid) = opts.request_id {
        request_needles.insert(rid.clone());
        if let Some(tid) = extract_traceparent_trace_id(rid).or_else(|| is_w3c_trace_id(rid)) {
            request_needles.insert(tid);
        }
        for rec in proxy_records {
            if !rec.request_id.is_empty() {
                request_needles.insert(rec.request_id.clone());
            }
            if !rec.trace_id.is_empty() {
                request_needles.insert(rec.trace_id.clone());
            }
        }
        if let Some(tid) = resolved_trace_id {
            request_needles.insert(tid.to_string());
        }
    }

    let plain_mode = opts.plain && !json_mode;
    let effective_line_cap = if opts.no_truncate_lines || plain_mode {
        None
    } else {
        Some(DEFAULT_MAX_LINE_BYTES)
    };

    let mut child = spawn_remote_command(svc, logs_cfg, script, child_env, sensitive)?;
    let child_pid = child.id();
    let mut pgid_guard = ProcessGroupGuard(child_pid);

    let mut stdout = child.stdout.take();
    let mut stderr = child.stderr.take();
    let clock = EventClock::new();
    let mut framer = LineFramingProcessor::new(
        sensitive.clone(),
        svc.id.clone(),
        "runner".to_string(),
        format!("remote:{}", svc.id),
        0,
    );
    let mut stdout_excerpt_ring = BoundedFramedRing::new(
        sensitive.clone(),
        svc.id.clone(),
        MAX_ERROR_TAIL_BYTES,
        Some(MAX_ERROR_EXCERPT_LINES),
    );
    let mut stderr_excerpt_ring = BoundedFramedRing::new(
        sensitive.clone(),
        svc.id.clone(),
        MAX_ERROR_TAIL_BYTES,
        Some(MAX_ERROR_EXCERPT_LINES),
    );
    let mut out_buf = vec![0u8; 8192];
    let mut err_buf = vec![0u8; 8192];

    let (base_ts_ms, base_ts) = current_utc_timestamp();
    let mut header_emitted = false;
    let mut emitted_any = false;
    let mut broken_pipe = false;
    let mut interrupted = false;

    let emit_header = |emitted: &mut bool| -> bool {
        if *emitted {
            return true;
        }
        *emitted = true;
        if json_mode {
            let meta = json!({
                "kind": "meta",
                "runId": run_id,
                "baseTs": base_ts,
                "source": "on-demand",
            });
            output::writeln_stdout(&meta.to_string())
        } else if !plain_mode {
            output::writeln_stdout(&format!(
                "# run={} service={} base={} source=on-demand follow=true",
                run_id, svc.id, base_ts
            ))
        } else {
            true
        }
    };

    let process_entries = |entries: Vec<StoredLogEntry>,
                           header_emitted: &mut bool,
                           emitted_any: &mut bool|
     -> bool {
        for entry in entries {
            let stored = StoredEvent::Log(entry);
            let text = event_searchable_text(&stored);
            if !request_needles.is_empty() && !request_needles.iter().any(|n| text.contains(n)) {
                continue;
            }
            if !exclude_regexes.is_empty() && exclude_regexes.iter().any(|re| re.is_match(&text)) {
                continue;
            }
            if !grep_regexes.is_empty() && !grep_regexes.iter().any(|re| re.is_match(&text)) {
                continue;
            }
            let hoisted = if json_mode {
                None
            } else {
                Some(svc.id.as_str())
            };
            let ev = stored.to_observation_event(base_ts_ms, hoisted, effective_line_cap);
            if !emit_header(header_emitted) {
                return false;
            }
            *emitted_any = true;
            if json_mode {
                let line = serde_json::to_string(&ev).unwrap_or_default();
                if !output::writeln_stdout(&line) {
                    return false;
                }
            } else if plain_mode {
                for raw_line in output::format_observation_event_plain_lines(&ev) {
                    if !output::writeln_stdout(&raw_line) {
                        return false;
                    }
                }
            } else if !output::writeln_stdout(&output::format_observation_event_text(&ev)) {
                return false;
            }
        }
        true
    };

    let mut exit_status: Option<std::process::ExitStatus> = None;
    let mut post_exit_deadline: Option<tokio::time::Instant> = None;
    let interrupt = wait_for_interrupt();
    tokio::pin!(interrupt);

    loop {
        if stdout.is_none() && stderr.is_none() && exit_status.is_some() {
            break;
        }
        tokio::select! {
            _ = &mut interrupt => {
                interrupted = true;
                break;
            }
            _ = async {
                match post_exit_deadline {
                    Some(pe) => tokio::time::sleep_until(pe).await,
                    None => std::future::pending::<()>().await,
                }
            } => {
                break;
            }
            res = async {
                match stdout.as_mut() {
                    Some(s) => s.read(&mut out_buf).await,
                    None => std::future::pending().await,
                }
            } => {
                match res {
                    Ok(0) | Err(_) => stdout = None,
                    Ok(n) => {
                        let chunk = &out_buf[..n];
                        let entries = framer.push(chunk, &clock);
                        for entry in &entries {
                            stdout_excerpt_ring.push_entry(entry.clone());
                        }
                        if !process_entries(entries, &mut header_emitted, &mut emitted_any) {
                            broken_pipe = true;
                            break;
                        }
                    }
                }
            }
            res = async {
                match stderr.as_mut() {
                    Some(s) => s.read(&mut err_buf).await,
                    None => std::future::pending().await,
                }
            } => {
                match res {
                    Ok(0) | Err(_) => stderr = None,
                    Ok(n) => {
                        stderr_excerpt_ring.push_bytes(&err_buf[..n], &clock);
                    }
                }
            }
            res = async {
                if exit_status.is_none() {
                    child.wait().await
                } else {
                    std::future::pending().await
                }
            } => {
                match res {
                    Ok(st) => {
                        exit_status = Some(st);
                        post_exit_deadline = Some(tokio::time::Instant::now() + Duration::from_millis(200));
                    }
                    Err(_) => break,
                }
            }
        }
    }

    if interrupted || broken_pipe {
        terminate_child_process_group(&mut child, child_pid).await;
        pgid_guard.disarm();
        return Ok(ExitCode::Ok);
    }

    let status = match exit_status {
        Some(st) => st,
        None => child.wait().await.unwrap_or_else(|_| {
            #[cfg(unix)]
            {
                use std::os::unix::process::ExitStatusExt;
                std::process::ExitStatus::from_raw(1 << 8)
            }
            #[cfg(not(unix))]
            {
                std::process::ExitStatus::default()
            }
        }),
    };
    if let Some(pid) = child_pid {
        kill_process_group(pid, true);
    }
    pgid_guard.disarm();

    stderr_excerpt_ring.finish(&clock);
    let tail_entries = framer.finish(&clock);
    for entry in &tail_entries {
        stdout_excerpt_ring.push_entry(entry.clone());
    }

    if !status.success() {
        let code = status.code().unwrap_or(-1);
        let excerpt = format_redacted_excerpt_rings(&stderr_excerpt_ring, &stdout_excerpt_ring);
        let hint = logs_cfg.hint.clone().unwrap_or_else(|| {
            format!(
                "Verify `services.{}.environments.{}.logs.stream` works directly from `{}`.",
                svc.id, svc.environment, logs_cfg.cwd
            )
        });
        if !emitted_any {
            return Err(RuntreeError::new(
                "LOG_COMMAND_FAILED",
                format!(
                    "On-demand log stream for \"{}\" ({}) exited with code {code}",
                    svc.id, svc.environment
                ),
                ExitCode::ServiceExited,
            )
            .with_detail("service", json!(svc.id))
            .with_detail("environment", json!(svc.environment))
            .with_detail("exitCode", json!(code))
            .with_detail("output", json!(excerpt))
            .with_hint(hint));
        }
        // Flush any remaining trailing line before reporting the failure to stderr so stdout NDJSON stays valid.
        let _ = process_entries(tail_entries, &mut header_emitted, &mut emitted_any);
        output::err_outln!(
            "error: on-demand log stream for \"{}\" ({}) exited with code {code}",
            svc.id,
            svc.environment
        );
        if !excerpt.is_empty() {
            output::err_outln!("{excerpt}");
        }
        output::err_outln!("hint: {hint}");
        return Ok(ExitCode::ServiceExited);
    }

    // Flush any remaining trailing line without a newline.
    if !process_entries(tail_entries, &mut header_emitted, &mut emitted_any) {
        return Ok(ExitCode::Ok);
    }
    if !header_emitted && json_mode {
        let _ = emit_header(&mut header_emitted);
    }
    Ok(ExitCode::Ok)
}
