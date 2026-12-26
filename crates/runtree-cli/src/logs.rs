use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use clap::Subcommand;
use serde_json::json;
use std::io::{self, IsTerminal, Write};
use std::path::Path;

use runtree_core::config::load_config;
use runtree_core::resolver::get_default_env_name;
use runtree_daemon::client::DaemonClient;
use runtree_protocol::{
    DeploymentKey, EventStreamRequest, ExitCode, LogQueryRequest, RepoContext, RpcPushEvent,
    RunRecord, RuntreeError, RuntreeResult, ServiceOrigin, ServiceScope, WorktreeInfo,
    parse_duration_ms,
};

use crate::output::{self, outln, should_emit_json};
use crate::{find_target_pane_id, is_tty_interactive, prompts, remote_logs};

#[derive(Subcommand, Debug)]
pub(crate) enum LogsAction {
    /// Record a named checkpoint cursor in the run's observation timeline
    Mark {
        /// Optional checkpoint name (auto-generated if omitted)
        name: Option<String>,
        /// Optional note explaining what this checkpoint brackets
        #[arg(long)]
        note: Option<String>,
    },
    /// List explicit and automatic checkpoint marks for the run
    Marks,
}

pub(crate) struct LogsCmdOptions {
    pub(crate) action: Option<LogsAction>,
    pub(crate) services: Vec<String>,
    pub(crate) summary: bool,
    pub(crate) all: bool,
    pub(crate) after: Option<u64>,
    pub(crate) before: Option<u64>,
    pub(crate) since_mark: Option<String>,
    pub(crate) until_mark: Option<String>,
    pub(crate) between: Option<String>,
    pub(crate) around_seq: Option<u64>,
    pub(crate) around_time: Option<String>,
    pub(crate) window: Option<String>,
    pub(crate) since_restart: bool,
    pub(crate) since: Option<String>,
    pub(crate) request_id: Option<String>,
    pub(crate) lines: Option<usize>,
    pub(crate) max_bytes: Option<usize>,
    pub(crate) no_truncate_lines: bool,
    pub(crate) grep: Vec<String>,
    pub(crate) exclude: Vec<String>,
    pub(crate) before_context: u32,
    pub(crate) after_context: u32,
    pub(crate) count: bool,
    pub(crate) collapse_explicit: bool,
    pub(crate) no_collapse: bool,
    pub(crate) include_proxy: bool,
    pub(crate) include_lifecycle: bool,
    pub(crate) wait_for: Option<String>,
    pub(crate) wait_quiet: Option<String>,
    pub(crate) timeout: Option<String>,
    pub(crate) follow: bool,
    pub(crate) plain: bool,
    pub(crate) pane: Option<String>,
    pub(crate) yes: bool,
    pub(crate) compact: bool,
    pub(crate) json_flag: bool,
    pub(crate) explicit_id: Option<String>,
}

fn validate_mark_name(raw: &str) -> RuntreeResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_whitespace) {
        return Err(RuntreeError::new(
            "INVALID_ARGS",
            format!(
                "Invalid mark name \"{raw}\": mark names cannot be empty or contain whitespace"
            ),
            ExitCode::InvalidArgs,
        )
        .with_hint("Use a short label like `repro-1` or `before-test`."));
    }
    if trimmed.parse::<u64>().is_ok() {
        return Err(RuntreeError::new(
            "INVALID_ARGS",
            format!(
                "Invalid mark name \"{trimmed}\": numeric names are reserved for sequence cursors"
            ),
            ExitCode::InvalidArgs,
        )
        .with_hint("Include at least one non-digit character, e.g. `mark-1` or `repro-1`."));
    }
    if trimmed.contains("..") {
        return Err(RuntreeError::new(
            "INVALID_ARGS",
            format!("Invalid mark name \"{trimmed}\": mark names cannot contain `..`"),
            ExitCode::InvalidArgs,
        )
        .with_hint("`..` is reserved for `--between A..B` range separators."));
    }
    Ok(trimmed.to_string())
}

fn parse_between_spec(raw: &str) -> RuntreeResult<(String, String)> {
    let Some((a, b)) = raw.split_once("..") else {
        return Err(RuntreeError::new(
            "INVALID_ARGS",
            format!("Invalid --between range \"{raw}\"; expected `<start>..<end>`"),
            ExitCode::InvalidArgs,
        )
        .with_hint(
            "Pass two mark names or sequence cursors separated by `..`, e.g. `--between 100..250` or `--between last-start..repro`.",
        ));
    };
    let a = a.trim();
    let b = b.trim();
    if a.is_empty() || b.is_empty() {
        return Err(RuntreeError::new(
            "INVALID_ARGS",
            format!("Invalid --between range \"{raw}\"; both endpoints are required"),
            ExitCode::InvalidArgs,
        )
        .with_hint(
            "Pass two mark names or sequence cursors separated by `..`, e.g. `--between 100..250`.",
        ));
    }
    Ok((a.to_string(), b.to_string()))
}

fn pick_log_services(
    run: &RunRecord,
    explicit: &[String],
    all: bool,
    json_flag: bool,
    plain: bool,
) -> RuntreeResult<Option<Vec<String>>> {
    if !explicit.is_empty() {
        for svc_id in explicit {
            if !run.selections.contains_key(svc_id) {
                return Err(RuntreeError::new(
                    "SERVICE_NOT_FOUND",
                    format!("Service \"{svc_id}\" not found in run {}", run.id),
                    ExitCode::NotFound,
                )
                .with_hint(format!(
                    "Run `runtree logs --summary --id {}` to see services in this run.",
                    run.id
                )));
            }
        }
        return Ok(Some(explicit.to_vec()));
    }
    if all || json_flag || plain || output::is_force_text() || !io::stdout().is_terminal() {
        return Ok(Some(Vec::new()));
    }
    let managed: Vec<String> = run
        .origins
        .iter()
        .filter(|(_, origin)| **origin == ServiceOrigin::Runtree)
        .map(|(id, _)| id.clone())
        .collect();
    if managed.is_empty() {
        if !run.on_demand_logs.is_empty() {
            let names: Vec<&str> = run.on_demand_logs.keys().map(String::as_str).collect();
            outln!(
                "# run {} has no managed log streams; fetch on-demand remote logs explicitly with `runtree logs <service>` (available: {})",
                run.id,
                names.join(", ")
            );
        } else {
            outln!(
                "# run {} has no runtree-managed services with log streams",
                run.id
            );
        }
        return Ok(None);
    }
    if managed.len() > 1 && is_tty_interactive(json_flag) {
        let index_keys: Vec<String> = (0..managed.len()).map(|i| i.to_string()).collect();
        let mut options = Vec::with_capacity(managed.len() + 1);
        options.push(prompts::SelectOption::new(
            "all",
            "All services",
            "Merged chronological stream",
        ));
        for (idx, id) in managed.iter().enumerate() {
            let env_hint = run.selections.get(id).map(String::as_str).unwrap_or("");
            options.push(prompts::SelectOption::new(
                index_keys[idx].as_str(),
                id,
                env_hint,
            ));
        }
        let Some(chosen) = prompts::select_labeled(
            "Service",
            "Which service's logs would you like to view?",
            &options,
        )
        .map_err(|e| RuntreeError::new("PROMPT_ERROR", e.to_string(), ExitCode::GeneralError))?
        else {
            return Ok(None);
        };
        if chosen == "all" {
            return Ok(Some(Vec::new()));
        }
        if let Ok(idx) = chosen.parse::<usize>()
            && let Some(svc) = managed.get(idx)
        {
            return Ok(Some(vec![svc.clone()]));
        }
        return Ok(None);
    }
    Ok(Some(managed))
}

fn daemon_not_running_err() -> RuntreeError {
    RuntreeError::new(
        "DAEMON_NOT_RUNNING",
        "No services are currently running in runtree daemon",
        ExitCode::NotFound,
    )
    .with_hint(
        "Start a selection first with `runtree start -i` or `runtree start service=environment`.",
    )
}

fn is_remote_service_in_config(
    wt: &WorktreeInfo,
    ctx: &RepoContext,
    g_cfg: Option<&Path>,
    selections: &std::collections::BTreeMap<String, String>,
    svc_id: &str,
) -> bool {
    let Some(env_name) = selections.get(svc_id) else {
        return false;
    };
    load_config(Path::new(&wt.path), Path::new(&ctx.repo_root), g_cfg)
        .ok()
        .and_then(|loaded| {
            loaded
                .config
                .services
                .get(svc_id)
                .and_then(|s| s.environments.get(env_name))
                .map(|e| e.url.is_some())
        })
        .unwrap_or(false)
}

pub(crate) async fn handle_logs_cmd(
    ctx: &RepoContext,
    wt: &WorktreeInfo,
    g_cfg: Option<&Path>,
    active_run: Option<&RunRecord>,
    g_env: Option<&str>,
    opts: LogsCmdOptions,
) -> RuntreeResult<ExitCode> {
    let mut client_opt = DaemonClient::try_connect().await?;

    // On-demand `url:` service logs only execute when the caller explicitly names that service
    // (never during `mark`/`marks`, `--summary`, `--all`, or implicit multi-service queries).
    if opts.action.is_none() && !opts.summary && !opts.all && !opts.services.is_empty() {
        if let Some(run) = active_run {
            for svc_id in &opts.services {
                if !run.selections.contains_key(svc_id) {
                    return Err(RuntreeError::new(
                        "SERVICE_NOT_FOUND",
                        format!("Service \"{svc_id}\" not found in run {}", run.id),
                        ExitCode::NotFound,
                    ));
                }
            }
            let any_remote = opts.services.iter().any(|svc_id| {
                run.origins.get(svc_id) == Some(&ServiceOrigin::Remote)
                    || run.on_demand_logs.contains_key(svc_id)
                    || (run.starting
                        && is_remote_service_in_config(wt, ctx, g_cfg, &run.selections, svc_id))
            });
            if any_remote {
                if opts.services.len() > 1 {
                    let remote_name = opts
                        .services
                        .iter()
                        .find(|svc_id| {
                            run.origins.get(*svc_id) == Some(&ServiceOrigin::Remote)
                                || run.on_demand_logs.contains_key(*svc_id)
                                || is_remote_service_in_config(
                                    wt,
                                    ctx,
                                    g_cfg,
                                    &run.selections,
                                    svc_id,
                                )
                        })
                        .map(String::as_str)
                        .unwrap_or("<service>");
                    return Err(RuntreeError::new(
                        "INVALID_ARGS",
                        "Cannot combine an on-demand remote `url:` service with other services in one `runtree logs` command",
                        ExitCode::InvalidArgs,
                    )
                    .with_hint(format!(
                        "Query the on-demand service by itself: `runtree logs {remote_name}`."
                    )));
                }
                let service_id = opts.services[0].clone();
                return remote_logs::handle_remote_logs(
                    ctx,
                    wt,
                    g_cfg,
                    &run.key.env_name,
                    Some(run),
                    client_opt.as_mut(),
                    &service_id,
                    opts,
                )
                .await;
            }
        } else if opts.explicit_id.is_none()
            && let Ok(loaded) = load_config(Path::new(&wt.path), Path::new(&ctx.repo_root), g_cfg)
        {
            let raw_selector = g_env
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| get_default_env_name(&loaded.config));
            if !raw_selector.is_empty()
                && let Ok(plan) =
                    runtree_core::composition::catalog(&loaded.config).resolve(&raw_selector)
            {
                let any_remote = opts.services.iter().any(|svc_id| {
                    plan.selections.get(svc_id).is_some_and(|env_name| {
                        loaded
                            .config
                            .services
                            .get(svc_id)
                            .and_then(|s| s.environments.get(env_name))
                            .is_some_and(|e| e.url.is_some())
                    })
                });
                if any_remote {
                    for svc_id in &opts.services {
                        if !plan.selections.contains_key(svc_id) {
                            return Err(RuntreeError::new(
                                "SERVICE_NOT_FOUND",
                                format!("Service \"{svc_id}\" is not part of this selection"),
                                ExitCode::NotFound,
                            )
                            .with_hint(
                                "Check the selected services with `runtree explain` or pass `--select service=environment`.",
                            ));
                        }
                    }
                    if opts.services.len() > 1 {
                        let remote_name = opts
                            .services
                            .iter()
                            .find(|svc_id| {
                                plan.selections.get(*svc_id).is_some_and(|env_name| {
                                    loaded
                                        .config
                                        .services
                                        .get(*svc_id)
                                        .and_then(|s| s.environments.get(env_name))
                                        .is_some_and(|e| e.url.is_some())
                                })
                            })
                            .map(String::as_str)
                            .unwrap_or("<service>");
                        return Err(RuntreeError::new(
                            "INVALID_ARGS",
                            "Cannot combine an on-demand remote `url:` service with other services in one `runtree logs` command",
                            ExitCode::InvalidArgs,
                        )
                        .with_hint(format!(
                            "Query the on-demand service by itself: `runtree logs {remote_name}`."
                        )));
                    }
                    let service_id = opts.services[0].clone();
                    let selector_key = plan.key();
                    return remote_logs::handle_remote_logs(
                        ctx,
                        wt,
                        g_cfg,
                        &selector_key,
                        None,
                        client_opt.as_mut(),
                        &service_id,
                        opts,
                    )
                    .await;
                }
            }
        }
    }

    let mut client = client_opt.ok_or_else(daemon_not_running_err)?;

    let key = match active_run {
        Some(run) => run.key.clone(),
        None => DeploymentKey::new(
            &ctx.repo_root,
            g_env.unwrap_or_default(),
            &wt.path,
            ServiceScope::Run,
        ),
    };
    let run_id_opt = active_run
        .map(|r| r.id.clone())
        .or_else(|| opts.explicit_id.clone());

    let json_mode = if opts.plain && !opts.json_flag {
        false
    } else {
        should_emit_json(opts.json_flag)
    };

    // 1. Subcommands: `runtree logs mark [NAME] [--note TEXT]` / `runtree logs marks`
    if let Some(action) = opts.action {
        match action {
            LogsAction::Mark { name, note } => {
                let run = active_run.ok_or_else(|| {
                    RuntreeError::new(
                        "RUN_NOT_FOUND",
                        "No active run found to checkpoint",
                        ExitCode::NotFound,
                    )
                    .with_hint("List active runs with `runtree status --active --compact --json`.")
                })?;
                let mark_name = match name {
                    Some(raw) => validate_mark_name(&raw)?,
                    None => {
                        let millis = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map(|d| d.as_millis())
                            .unwrap_or(0);
                        format!("mark-{millis}")
                    }
                };
                let mark = client
                    .create_log_mark(run.key.clone(), run.id.clone(), mark_name, note, false)
                    .await?;
                if json_mode {
                    output::print_json_ok_compact(
                        json!({
                            "runId": run.id,
                            "mark": mark,
                        }),
                        &[],
                        opts.compact,
                    );
                } else {
                    let note_part = mark
                        .note
                        .as_deref()
                        .map(|n| format!(" ({n})"))
                        .unwrap_or_default();
                    outln!(
                        "mark {} cursor={} ts={}{note_part}",
                        mark.name,
                        mark.cursor,
                        mark.ts
                    );
                }
                return Ok(ExitCode::Ok);
            }
            LogsAction::Marks => {
                let marks = client.list_log_marks(key, run_id_opt.clone()).await?;
                if json_mode {
                    output::print_json_ok_compact(
                        json!({
                            "runId": run_id_opt,
                            "marks": marks,
                        }),
                        &[],
                        opts.compact,
                    );
                } else if marks.is_empty() {
                    outln!("# no marks recorded");
                } else {
                    if let Some(ref rid) = run_id_opt {
                        outln!("# run={rid} marks={}", marks.len());
                    }
                    for m in &marks {
                        let kind = if m.auto { "auto" } else { "user" };
                        let note = m
                            .note
                            .as_deref()
                            .map(|n| format!("  {n}"))
                            .unwrap_or_default();
                        outln!("{}\tcursor={}\t{}\t{}{note}", m.name, m.cursor, kind, m.ts);
                    }
                }
                return Ok(ExitCode::Ok);
            }
        }
    }

    // 2. `runtree logs --summary`
    if opts.summary {
        let summary = client.summarize_logs(key, run_id_opt, opts.after).await?;
        if json_mode {
            output::print_json_ok_compact(
                serde_json::to_value(&summary).unwrap_or_else(|_| json!({})),
                &[],
                opts.compact,
            );
        } else {
            output::print_log_summary_text(&summary);
        }
        return Ok(ExitCode::Ok);
    }

    // 3. Resolve service scope (interactive picker only in human TTY with >1 service & no explicit flags)
    let skip_picker = opts.all
        || opts.request_id.is_some()
        || opts.around_seq.is_some()
        || opts.around_time.is_some()
        || opts.between.is_some()
        || opts.since_mark.is_some()
        || opts.until_mark.is_some()
        || opts.since.is_some()
        || opts.after.is_some()
        || opts.before.is_some()
        || opts.count
        || opts.wait_for.is_some()
        || opts.wait_quiet.is_some();
    let selected_services = match active_run {
        Some(run) => {
            let Some(svcs) =
                pick_log_services(run, &opts.services, skip_picker, opts.json_flag, opts.plain)?
            else {
                return Ok(ExitCode::Ok);
            };
            svcs
        }
        None => opts.services.clone(),
    };

    // Parse optional durations & ranges
    let since_ms = opts.since.as_deref().map(parse_duration_ms).transpose()?;
    let window_ms = opts.window.as_deref().map(parse_duration_ms).transpose()?;
    let wait_quiet_ms = opts
        .wait_quiet
        .as_deref()
        .map(parse_duration_ms)
        .transpose()?;
    let timeout_ms = opts.timeout.as_deref().map(parse_duration_ms).transpose()?;
    let between = opts
        .between
        .as_deref()
        .map(parse_between_spec)
        .transpose()?;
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
    let effective_lines = opts.lines.unwrap_or(80);
    let zero_backfill = opts.lines == Some(0);

    // 4. Live follow mode (`-f / --follow`)
    if opts.follow {
        if opts.request_id.is_some() {
            return Err(RuntreeError::new(
                "INVALID_ARGS",
                "`--request-id` cannot be combined with `-f` for managed log rings",
                ExitCode::InvalidArgs,
            )
            .with_hint(
                "Omit `-f` to correlate a request ID across managed service logs and proxy records.",
            ));
        }
        // Pure interactive single-service ANSI follow (human TTY with no structured filters)
        let is_managed_single = active_run.is_some_and(|run| {
            selected_services.len() == 1
                && run.origins.get(&selected_services[0]) == Some(&ServiceOrigin::Runtree)
        });
        let pure_tty_ansi = !json_mode
            && !opts.plain
            && !output::is_force_text()
            && io::stdout().is_terminal()
            && is_managed_single
            && opts.grep.is_empty()
            && opts.exclude.is_empty()
            && !opts.include_proxy
            && !opts.include_lifecycle
            && opts.after.is_none()
            && opts.since_mark.is_none()
            && opts.since.is_none();
        if pure_tty_ansi && let Some(run) = active_run {
            let pane_id =
                find_target_pane_id(run, &selected_services[0], opts.pane.as_deref()).await?;
            let mut snapshots = client
                .follow_logs(vec![pane_id.clone()], effective_lines)
                .await?;
            let snapshot = snapshots.pop().ok_or_else(|| {
                RuntreeError::new("PANE_NOT_FOUND", "Missing log snapshot", ExitCode::NotFound)
                    .with_hint("Run `runtree status --active` to verify the service pane is still running.")
            })?;
            let initial =
                String::from_utf8_lossy(&B64.decode(snapshot.replay_b64).unwrap_or_default())
                    .into_owned();
            if !initial.is_empty() && !zero_backfill {
                outln!("{}", initial.trim_end_matches('\n'));
            }
            if !snapshot.pane.running {
                return Ok(ExitCode::Ok);
            }
            let mut stdout = io::stdout();
            while let Some(ev) = client.next_event().await? {
                match ev {
                    RpcPushEvent::PaneOutput {
                        pane_id: pid,
                        data_b64,
                        ..
                    } if pid == pane_id => {
                        if let Ok(bytes) = B64.decode(&data_b64)
                            && let Err(e) = stdout.write_all(&bytes).and_then(|_| stdout.flush())
                        {
                            if e.kind() == io::ErrorKind::BrokenPipe {
                                return Ok(ExitCode::Ok);
                            }
                            break;
                        }
                    }
                    RpcPushEvent::PaneStatus {
                        pane_id: pid,
                        running: false,
                        ..
                    }
                    | RpcPushEvent::PaneRemoved { pane_id: pid }
                        if pid == pane_id =>
                    {
                        break;
                    }
                    _ => {}
                }
            }
            return Ok(ExitCode::Ok);
        }

        // Structured live follow (`-f --json` NDJSON, `-f --text`, `-f --plain`, or multi-service/filtered TTY)
        let stream_req = EventStreamRequest {
            key,
            run_id: run_id_opt,
            services: selected_services,
            pane_name: opts.pane,
            after_cursor: opts.after,
            since_mark: opts.since_mark,
            since_ms,
            lines: Some(u32::try_from(effective_lines).unwrap_or(u32::MAX)),
            zero_backfill,
            no_hoist_service: json_mode,
            grep: opts.grep,
            exclude: opts.exclude,
            include_proxy: opts.include_proxy,
            include_lifecycle: opts.include_lifecycle,
            collapse,
            max_line_bytes,
        };
        let init = client.stream_events(stream_req).await?;
        let run_id = init.run_id;
        let base_ts = init.base_ts;
        let initial_events = init.events;
        if json_mode {
            let meta = json!({
                "kind": "meta",
                "runId": run_id,
                "baseTs": base_ts,
            });
            if !output::writeln_stdout(&meta.to_string()) {
                return Ok(ExitCode::Ok);
            }
        } else if !opts.plain {
            let svc_part = init
                .service
                .as_deref()
                .map(|s| format!(" service={s}"))
                .unwrap_or_default();
            outln!("# run={run_id}{svc_part} base={base_ts} follow=true");
        }
        let emit_event = |ev: &runtree_protocol::ObservationEvent| -> bool {
            if json_mode {
                let line = serde_json::to_string(ev).unwrap_or_default();
                output::writeln_stdout(&line)
            } else if opts.plain {
                for raw_line in output::format_observation_event_plain_lines(ev) {
                    if !output::writeln_stdout(&raw_line) {
                        return false;
                    }
                }
                true
            } else {
                output::writeln_stdout(&output::format_observation_event_text(ev))
            }
        };
        for ev in &initial_events {
            if !emit_event(ev) {
                return Ok(ExitCode::Ok);
            }
        }
        while let Some(push) = client.next_event().await? {
            match push {
                RpcPushEvent::Observation(ev) => {
                    if !emit_event(&ev) {
                        return Ok(ExitCode::Ok);
                    }
                }
                RpcPushEvent::PaneStatus { running: false, .. }
                | RpcPushEvent::PaneRemoved { .. } => {
                    break;
                }
                _ => {}
            }
        }
        return Ok(ExitCode::Ok);
    }

    // 5. One-shot query (`QueryLogs`)
    let query = LogQueryRequest {
        key,
        run_id: run_id_opt,
        services: selected_services,
        pane_name: opts.pane,
        after_cursor: opts.after,
        before_cursor: opts.before,
        since_ms,
        since_mark: opts.since_mark,
        until_mark: opts.until_mark,
        between,
        around_seq: opts.around_seq,
        around_ts: opts.around_time,
        window_ms,
        since_restart: opts.since_restart,
        request_id: opts.request_id,
        grep: opts.grep,
        exclude: opts.exclude,
        before_context: opts.before_context,
        after_context: opts.after_context,
        count_only: opts.count,
        collapse,
        include_proxy: opts.include_proxy,
        include_lifecycle: opts.include_lifecycle,
        lines: Some(u32::try_from(effective_lines).unwrap_or(u32::MAX)),
        max_bytes: opts
            .max_bytes
            .unwrap_or(if plain_mode { 1024 * 1024 } else { 16 * 1024 }),
        max_line_bytes,
        wait_for: opts.wait_for,
        wait_quiet_ms,
        timeout_ms,
    };
    let resp = client.query_logs(query).await?;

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
