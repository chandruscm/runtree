use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::AsyncReadExt;

use runtree_core::config::load_config;
use runtree_daemon::client::DaemonClient;
use runtree_daemon::live::resolve_service_context;
use runtree_daemon::observation::{
    EventClock, LineFramingProcessor, StoredEvent, compile_regexes, current_utc_timestamp,
    event_searchable_text, extract_traceparent_trace_id, lookback_utc_timestamps,
    query_ephemeral_logs,
};
use runtree_daemon::orchestrator::collect_caller_env;
use runtree_daemon::probes::{
    build_interpreter_command, kill_process_group, terminate_child_process_group,
};
use runtree_protocol::{
    DeploymentKey, ExitCode, LogQueryRequest, ObservationEvent, RepoContext, ResolvedService,
    ResolvedServiceLogs, RunRecord, RuntreeError, RuntreeResult, SensitiveValues, ServiceScope,
    TrafficQueryRequest, TrafficRecord, WorktreeInfo, parse_duration_ms, strip_ansi_escapes,
};

use crate::logs::LogsCmdOptions;
use crate::output::{self, outln, should_emit_json};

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
            "Supported flags for on-demand remote logs: --since, -n, --request-id, --grep, --exclude, -B/-A/-C, --collapse, --no-collapse, --count, --max-bytes, --no-truncate-lines, -f, --plain, --json.",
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

fn push_tail_bytes(buf: &mut VecDeque<u8>, data: &[u8], cap: usize) {
    if data.len() >= cap {
        buf.clear();
        buf.extend(&data[data.len() - cap..]);
        return;
    }
    let overflow = (buf.len() + data.len()).saturating_sub(cap);
    if overflow > 0 {
        buf.drain(..overflow);
    }
    buf.extend(data);
}

fn format_redacted_excerpt(
    stderr_tail: &VecDeque<u8>,
    stdout_tail: &VecDeque<u8>,
    sensitive: &SensitiveValues,
) -> String {
    let raw_bytes: Vec<u8> = if !stderr_tail.is_empty() {
        stderr_tail.iter().copied().collect()
    } else {
        stdout_tail.iter().copied().collect()
    };
    if raw_bytes.is_empty() {
        return String::new();
    }
    let mut redactor = sensitive.streaming_redactor();
    let mut redacted = String::new();
    redactor.push_utf8(&raw_bytes, &mut redacted);
    redactor.finish_utf8(&mut redacted);
    let cleaned = strip_ansi_escapes(&redacted);
    let all_lines: Vec<&str> = cleaned.lines().collect();
    let start_line = all_lines.len().saturating_sub(MAX_ERROR_EXCERPT_LINES);
    let mut joined = all_lines[start_line..].join("\n");
    if joined.len() > MAX_ERROR_EXCERPT_BYTES {
        let mut cut = joined.len() - MAX_ERROR_EXCERPT_BYTES;
        while cut < joined.len() && !joined.is_char_boundary(cut) {
            cut += 1;
        }
        joined = joined[cut..].to_string();
    }
    joined.trim().to_string()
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
    let extracted_tid = extract_traceparent_trace_id(rid);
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
            limit: 64,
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
                limit: 64,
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
    let run_key = active_run
        .map(|r| r.key.clone())
        .unwrap_or_else(|| {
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
    let mut stdout_raw: Vec<u8> = Vec::new();
    let mut stderr_raw: Vec<u8> = Vec::new();
    let mut stdout_tail: VecDeque<u8> = VecDeque::new();
    let mut stderr_tail: VecDeque<u8> = VecDeque::new();
    let mut out_buf = [0u8; 8192];
    let mut err_buf = [0u8; 8192];

    let deadline = tokio::time::Instant::now() + Duration::from_millis(logs_cfg.timeout_ms.max(1));
    let mut exit_status: Option<std::process::ExitStatus> = None;
    let mut post_exit_deadline: Option<tokio::time::Instant> = None;
    let mut timed_out = false;
    let mut interrupted = false;

    loop {
        if stdout.is_none() && stderr.is_none() && exit_status.is_some() {
            break;
        }
        let wake_at = match post_exit_deadline {
            Some(pe) if pe < deadline => pe,
            _ => deadline,
        };
        tokio::select! {
            _ = wait_for_interrupt() => {
                interrupted = true;
                break;
            }
            _ = tokio::time::sleep_until(wake_at) => {
                if post_exit_deadline.is_some_and(|pe| tokio::time::Instant::now() >= pe) {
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
                        let chunk = &out_buf[..n];
                        let take = MAX_PULL_CAPTURE_BYTES.saturating_sub(stdout_raw.len()).min(n);
                        stdout_raw.extend_from_slice(&chunk[..take]);
                        push_tail_bytes(&mut stdout_tail, chunk, MAX_ERROR_TAIL_BYTES);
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
                        let chunk = &err_buf[..n];
                        let take = MAX_PULL_CAPTURE_BYTES.saturating_sub(stderr_raw.len()).min(n);
                        stderr_raw.extend_from_slice(&chunk[..take]);
                        push_tail_bytes(&mut stderr_tail, chunk, MAX_ERROR_TAIL_BYTES);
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
        return Ok(ExitCode::Ok);
    }

    if timed_out {
        terminate_child_process_group(&mut child, child_pid).await;
        pgid_guard.disarm();
        let excerpt = format_redacted_excerpt(&stderr_tail, &stdout_tail, sensitive);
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
        })?,
    };
    if let Some(pid) = child_pid {
        kill_process_group(pid, true);
    }
    pgid_guard.disarm();

    if !status.success() {
        let code = status.code().unwrap_or(-1);
        let excerpt = format_redacted_excerpt(&stderr_tail, &stdout_tail, sensitive);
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

    let clock = EventClock::new();
    let mut framer = LineFramingProcessor::new(
        sensitive.clone(),
        svc.id.clone(),
        "runner".to_string(),
        format!("remote:{}", svc.id),
        0,
    );
    let raw_stream = if !stdout_raw.is_empty() {
        &stdout_raw
    } else {
        &stderr_raw
    };
    let mut entries = framer.push(raw_stream, &clock);
    entries.extend(framer.finish(&clock));

    let collapse = if opts.no_collapse {
        false
    } else if opts.plain {
        opts.collapse_explicit
    } else {
        true
    };
    let max_line_bytes = if opts.no_truncate_lines || opts.plain {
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
        lines: effective_lines as u32,
        max_bytes: opts
            .max_bytes
            .unwrap_or(if opts.plain { 1024 * 1024 } else { 16 * 1024 }),
        max_line_bytes,
        wait_for: None,
        wait_quiet_ms: None,
        timeout_ms: None,
    };

    let resp = query_ephemeral_logs(&req, run_id, entries, proxy_records, false)?;
    if json_mode {
        output::print_json_ok_compact(
            serde_json::to_value(&resp).unwrap_or_else(|_| json!({})),
            &[],
            opts.compact,
        );
    } else if opts.plain {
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
        if let Some(tid) = extract_traceparent_trace_id(rid) {
            request_needles.insert(tid);
        }
        for rec in proxy_records {
            if !rec.trace_id.is_empty() {
                request_needles.insert(rec.trace_id.clone());
            }
        }
        if let Some(tid) = resolved_trace_id {
            request_needles.insert(tid.to_string());
        }
    }

    let collapse = if opts.no_collapse {
        false
    } else if opts.plain {
        opts.collapse_explicit
    } else {
        true
    };
    let effective_line_cap = if opts.no_truncate_lines || opts.plain {
        None
    } else {
        Some(DEFAULT_MAX_LINE_BYTES)
    };

    let mut child = spawn_remote_command(svc, logs_cfg, script, child_env, sensitive)?;
    let child_pid = child.id();
    let mut pgid_guard = ProcessGroupGuard(child_pid);

    let mut stdout = child.stdout.take();
    let mut stderr = child.stderr.take();
    let mut stdout_tail: VecDeque<u8> = VecDeque::new();
    let mut stderr_tail: VecDeque<u8> = VecDeque::new();
    let mut out_buf = [0u8; 8192];
    let mut err_buf = [0u8; 8192];

    let clock = EventClock::new();
    let mut framer = LineFramingProcessor::new(
        sensitive.clone(),
        svc.id.clone(),
        "runner".to_string(),
        format!("remote:{}", svc.id),
        0,
    );

    let (base_ts_ms, base_ts) = current_utc_timestamp();
    let mut header_emitted = false;
    let mut emitted_any = false;
    let mut broken_pipe = false;
    let mut interrupted = false;
    type CollapseKey = (Option<String>, Option<Map<String, Value>>);
    let mut last_key: Option<CollapseKey> = None;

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
        } else if !opts.plain {
            outln!(
                "# run={} service={} base={} source=on-demand follow=true",
                run_id,
                svc.id,
                base_ts
            );
            true
        } else {
            true
        }
    };

    let mut process_entries = |entries: Vec<runtree_daemon::observation::StoredLogEntry>,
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
            let hoisted = if json_mode { None } else { Some(svc.id.as_str()) };
            let ev = stored.to_observation_event(base_ts_ms, hoisted, effective_line_cap);
            if collapse
                && let ObservationEvent::Log {
                    ref text, ref json, ..
                } = ev
            {
                let key = (text.clone(), json.clone());
                if last_key.as_ref() == Some(&key) {
                    continue;
                }
                last_key = Some(key);
            }
            if !emit_header(header_emitted) {
                return false;
            }
            *emitted_any = true;
            if json_mode {
                let line = serde_json::to_string(&ev).unwrap_or_default();
                if !output::writeln_stdout(&line) {
                    return false;
                }
            } else if opts.plain {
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

    loop {
        if stdout.is_none() && stderr.is_none() && exit_status.is_some() {
            break;
        }
        tokio::select! {
            _ = wait_for_interrupt() => {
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
                        push_tail_bytes(&mut stdout_tail, chunk, MAX_ERROR_TAIL_BYTES);
                        let entries = framer.push(chunk, &clock);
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
                        let chunk = &err_buf[..n];
                        push_tail_bytes(&mut stderr_tail, chunk, MAX_ERROR_TAIL_BYTES);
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

    if !status.success() && !emitted_any {
        let code = status.code().unwrap_or(-1);
        let excerpt = format_redacted_excerpt(&stderr_tail, &stdout_tail, sensitive);
        let hint = logs_cfg.hint.clone().unwrap_or_else(|| {
            format!(
                "Verify `services.{}.environments.{}.logs.stream` works directly from `{}`.",
                svc.id, svc.environment, logs_cfg.cwd
            )
        });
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

    // Flush any remaining trailing line without a newline.
    let tail_entries = framer.finish(&clock);
    if !process_entries(tail_entries, &mut header_emitted, &mut emitted_any) {
        return Ok(ExitCode::Ok);
    }
    if status.success() && !header_emitted && json_mode {
        let _ = emit_header(&mut header_emitted);
    }
    Ok(ExitCode::Ok)
}
