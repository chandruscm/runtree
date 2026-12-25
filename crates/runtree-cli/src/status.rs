use serde_json::json;
use std::collections::BTreeMap;
use std::path::Path;

use runtree_core::detector::{StatusSnapshotFilter, build_workspace_snapshot};
use runtree_core::process_probe::format_bytes_compact;

use runtree_daemon::client::DaemonClient;
use runtree_protocol::{
    DeploymentStatus, ExitCode, PaneKind, PaneTransport, RepoContext, RunRecord, RuntreeError,
    RuntreeResult, ServiceOrigin, ServiceState,
};

use crate::daemon_cmd::summarize_daemon_runs;
use crate::output::{self, outln, print_json_ok, should_emit_json};
use crate::{is_tty_interactive, prompts};

pub(crate) fn build_compact_deployment_json(dep: &DeploymentStatus) -> serde_json::Value {
    let mut services_map = serde_json::Map::new();
    for svc in &dep.services {
        let mut s_obj = output::compact_service_fields(
            svc.port,
            &svc.allocated_ports,
            svc.url.as_deref(),
            svc.origin_url.as_deref(),
            svc.pid,
        );
        s_obj.insert("state".into(), json!(svc.state));
        s_obj.insert("environment".into(), json!(svc.environment));
        s_obj.insert("ownership".into(), json!(svc.ownership));
        s_obj.insert("scope".into(), json!(svc.scope));
        if svc.transport == Some(PaneTransport::Pipe) {
            s_obj.insert("transport".into(), json!("pipe"));
        }
        if svc.stale {
            s_obj.insert("stale".into(), json!(true));
            if !svc.stale_tasks.is_empty() {
                s_obj.insert("staleTasks".into(), json!(svc.stale_tasks));
            }
        }
        if let Some(ref t) = svc.telemetry {
            s_obj.insert("rssBytes".into(), json!(t.rss_bytes));
            s_obj.insert("cpuPercent".into(), json!(t.cpu_percent));
            s_obj.insert("processCount".into(), json!(t.process_count));
            if t.memory_limit_exceeded {
                s_obj.insert("memoryLimitExceeded".into(), json!(true));
            }
        }
        if let Some(health) = svc.health {
            s_obj.insert("health".into(), json!(health));
        }
        if svc.consecutive_failures > 0 {
            s_obj.insert(
                "consecutiveFailures".into(),
                json!(svc.consecutive_failures),
            );
        }
        if let Some(ref ts) = svc.last_healthy_at {
            s_obj.insert("lastHealthyAt".into(), json!(ts));
        }
        if let Some(ref err) = svc.last_health_error {
            s_obj.insert("lastHealthError".into(), json!(err));
        }
        if svc.restart_count > 0 {
            s_obj.insert("restartCount".into(), json!(svc.restart_count));
        }
        if let Some(ref readiness) = svc.startup_readiness {
            s_obj.insert("startupReadiness".into(), json!(readiness));
        }
        services_map.insert(svc.id.clone(), serde_json::Value::Object(s_obj));
    }
    let mut compact = json!({
        "worktree": dep.worktree_slug,
        "id": dep.deployment_id,
        "selections": dep.selections,
        "active": dep.active,
        "runningCount": dep.running_count,
        "totalCount": dep.total_count,
        "services": serde_json::Value::Object(services_map),
    });
    if dep.starting {
        compact["starting"] = json!(true);
        compact["state"] = json!("starting");
    }
    if let Some(ref preset) = dep.preset {
        compact["preset"] = json!(preset);
    }
    if let Some(ref lv) = dep.last_verify {
        compact["lastVerify"] = json!(lv);
    }
    if let Some(cursor) = dep.cursor {
        compact["cursor"] = json!(cursor);
    }
    if !dep.tasks.is_empty() {
        compact["tasks"] = json!(dep.tasks);
    }
    if !dep.missing_required_env_files.is_empty() {
        compact["missingRequiredEnvFiles"] = json!(dep.missing_required_env_files);
    }
    if !dep.missing_required_env_vars.is_empty() {
        compact["missingRequiredEnvVars"] = json!(dep.missing_required_env_vars);
    }
    compact
}

pub(crate) type RunnerLogs = BTreeMap<String, runtree_protocol::LogExcerpt>;

pub(crate) fn add_runner_details(
    value: &mut serde_json::Value,
    dep: &DeploymentStatus,
    logs: &RunnerLogs,
) {
    for svc in &dep.services {
        let Some(pane) = svc.runner() else { continue };
        let row = &mut value["services"][&svc.id];
        if !pane.running
            && let Some(code) = pane.exit_code
        {
            row["processExitCode"] = json!(code);
        }
        if let Some(excerpt) = logs.get(&pane.pane_id) {
            row["recentLogs"] = json!(excerpt.recent_logs);
            if excerpt.logs_truncated {
                row["logsTruncated"] = true.into();
            }
        }
    }
}

pub(crate) async fn handle_status_all_repos_cmd(
    show_routes: bool,
    compact: bool,
    json_flag: bool,
    quiet: bool,
) -> RuntreeResult<ExitCode> {
    let (info, panes, routes) = match DaemonClient::try_connect().await? {
        Some(mut c) => {
            let info = c.ping().await?;
            let panes = c.list_panes().await?;
            let routes = c.list_routes().await?;
            (Some(info), panes, routes)
        }
        None => (None, vec![], vec![]),
    };
    let summaries = summarize_daemon_runs(info.as_ref(), &panes, &routes);
    let default_route_run_id = info.as_ref().and_then(|d| d.default_route_run_id.clone());
    if should_emit_json(json_flag) {
        let runs_json: Vec<_> = summaries.iter().map(|s| s.to_json(compact)).collect();
        let mut payload = json!({
            "allRepos": true,
            "daemonRunning": info.is_some(),
            "runCount": runs_json.len(),
            "runs": runs_json,
        });
        if let Some(ref default_id) = default_route_run_id {
            payload["defaultRouteRunId"] = json!(default_id);
        }
        if compact {
            payload["compact"] = json!(true);
        }
        if show_routes {
            payload["routes"] = json!(routes);
        }
        print_json_ok(payload, &[]);
    } else if info.is_none() {
        if !quiet {
            outln!("runtree daemon is not running.");
        }
    } else if summaries.is_empty() {
        if !quiet {
            outln!("No active runs across repositories.");
        }
    } else {
        outln!(
            "runtree · active runs across repositories ({})",
            summaries.len()
        );
        let mut current_repo: Option<&str> = None;
        for run in &summaries {
            if current_repo != Some(run.repo_root.as_str()) {
                outln!("\n{}", run.repo_root);
                current_repo = Some(run.repo_root.as_str());
            }
            let sel = run
                .selections
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join(" ");
            let default_badge = if run.is_default_route {
                " [default-route]"
            } else {
                ""
            };
            let stale_badge = if run.stale_services.is_empty() {
                String::new()
            } else {
                format!(
                    " [stale: {}]",
                    run.stale_services
                        .keys()
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            };
            let url_str = if run.urls.is_empty() {
                String::new()
            } else {
                format!(
                    "  {}",
                    run.urls.values().cloned().collect::<Vec<_>>().join(", ")
                )
            };
            outln!(
                "  {}  {}  ({}/{})  {}{}{}{}",
                run.id,
                run.worktree_slug,
                run.running_count,
                run.total_count,
                sel,
                default_badge,
                stale_badge,
                url_str
            );
        }
        if show_routes {
            outln!("\nActive Reverse-Proxy Routes:");
            if routes.is_empty() {
                outln!("  (none)");
            } else {
                for r in &routes {
                    outln!(
                        "  {:<42} -> 127.0.0.1:{:<5}  ({}/{} · {})",
                        r.url,
                        r.target_port,
                        r.worktree_slug,
                        r.service_id,
                        r.env_name
                    );
                }
            }
        }
    }
    Ok(ExitCode::Ok)
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn handle_status_cmd(
    ctx: &RepoContext,
    explicit_config: Option<&Path>,
    worktree_filter: Option<&str>,
    env_filter: Option<&str>,
    show_routes: bool,
    compact: bool,
    active_only: bool,
    log_lines: Option<u32>,
    json_flag: bool,
) -> RuntreeResult<ExitCode> {
    let (mut daemon_client, info, panes, routes) = match DaemonClient::try_connect().await? {
        Some(mut c) => {
            let info = c.ping().await?;
            let panes = c.list_panes().await?;
            let routes = c.list_routes().await?;
            (Some(c), Some(info), panes, routes)
        }
        None => (None, None, vec![], vec![]),
    };

    let snap = build_workspace_snapshot(
        ctx,
        explicit_config,
        info.as_ref(),
        &panes,
        &routes,
        &StatusSnapshotFilter {
            worktree_path: worktree_filter.map(str::to_string),
            env_name: env_filter.map(str::to_string),
            active_only,
            ..Default::default()
        },
    )?
    .status;

    let mut logs = RunnerLogs::new();
    if let Some(lines) = log_lines
        && let Some(ref mut client) = daemon_client
    {
        for svc in snap
            .worktrees
            .iter()
            .flat_map(|w| &w.deployments)
            .flat_map(|d| &d.services)
        {
            if let Some(pane) = svc.runner()
                && !logs.contains_key(&pane.pane_id)
                && let Some(excerpt) = client.recent_logs(&pane.pane_id, lines as usize).await
            {
                logs.insert(pane.pane_id.clone(), excerpt);
            }
        }
    }

    let repo_routes: Vec<_> = routes
        .into_iter()
        .filter(|r| r.repo_root == ctx.repo_root)
        .collect();

    if should_emit_json(json_flag) {
        if compact {
            let mut flat_deps = Vec::new();
            let mut issues = BTreeMap::new();
            for group in &snap.worktrees {
                if let Some(err) = &group.config_error {
                    issues.insert(&group.worktree.slug, &err.code);
                }
                for dep in &group.deployments {
                    let mut value = build_compact_deployment_json(dep);
                    add_runner_details(&mut value, dep, &logs);
                    value["project"] = json!(group.project.as_ref().unwrap_or(&snap.project));
                    flat_deps.push(value);
                }
            }
            let mut payload = json!({
                "activeDeploymentCount": snap.active_deployment_count,
                "deployments": flat_deps,
                "compact": true,
                "daemonRunning": snap.daemon_running,
                "project": snap.project,
            });
            if !issues.is_empty() {
                payload["worktreeIssues"] = json!(issues);
            }
            if !active_only && env_filter.is_none() {
                let idle: Vec<_> = snap
                    .worktrees
                    .iter()
                    .filter(|g| g.config_error.is_none() && g.deployments.is_empty())
                    .map(|g| &g.worktree.slug)
                    .collect();
                if !idle.is_empty() {
                    payload["idleWorktrees"] = json!(idle);
                }
            }
            if show_routes && let serde_json::Value::Object(ref mut map) = payload {
                map.insert("routes".into(), serde_json::to_value(&repo_routes).unwrap());
            }
            print_json_ok(payload, &[]);
        } else {
            let mut val = serde_json::to_value(&snap).unwrap();
            for (group, wg) in val["worktrees"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .zip(&snap.worktrees)
            {
                for (dep, status) in group["deployments"]
                    .as_array_mut()
                    .unwrap()
                    .iter_mut()
                    .zip(&wg.deployments)
                {
                    *dep = output::deployment_json(dep.take());
                    add_runner_details(dep, status, &logs);
                }
            }
            if let serde_json::Value::Object(ref mut map) = val {
                map.insert("routes".into(), serde_json::to_value(&repo_routes).unwrap());
            }
            print_json_ok(val, &[]);
        }
    } else {
        outln!(
            "runtree · {}  [daemon: {} | proxy: {}]",
            snap.project,
            if snap.daemon_running {
                "running"
            } else {
                "idle"
            },
            snap.proxy_url.as_deref().unwrap_or("idle")
        );
        for wg in &snap.worktrees {
            if let Some(err) = &wg.config_error {
                outln!("\n{} — {}", wg.worktree.slug, err.message);
            } else if wg.deployments.is_empty() && !active_only && env_filter.is_none() {
                outln!(
                    "\n{} · idle — choose services with `runtree start -i -w {}`",
                    wg.worktree.slug,
                    wg.worktree.slug
                );
            }
            for dep in &wg.deployments {
                let status_str = if dep.starting {
                    "STARTING"
                } else if dep.active {
                    "ACTIVE"
                } else {
                    "idle"
                };
                outln!(
                    "\n{} · {} [{}] — {}/{} running",
                    wg.worktree.slug,
                    dep.deployment_id,
                    status_str,
                    dep.running_count,
                    dep.total_count
                );
                if let Some(ref lv) = dep.last_verify {
                    let stale_note = if lv.stale {
                        format!(
                            " (stale: {})",
                            lv.stale_reason.as_deref().unwrap_or("changed")
                        )
                    } else {
                        String::new()
                    };
                    let failed_note = if lv.failed_checks.is_empty() {
                        String::new()
                    } else {
                        format!(" [failed: {}]", lv.failed_checks.join(", "))
                    };
                    outln!(
                        "    lastVerify: {} ({}/{} passed, observed {}){}{}",
                        lv.status,
                        lv.passed,
                        lv.configured,
                        lv.observed_at,
                        failed_note,
                        stale_note,
                    );
                }
                for (id, task) in &dep.tasks {
                    outln!(
                        "    task {id}: {}{} {}",
                        task.status,
                        task.failure_phase
                            .as_ref()
                            .map(|p| format!(" ({p})"))
                            .unwrap_or_default(),
                        task.error_code.as_deref().unwrap_or_default()
                    );
                    if let Some(err) = &task.failure {
                        let output = err.diagnostic_output();
                        if output.is_empty() {
                            outln!("      {}", err.message);
                        } else {
                            outln!("      {}\n{output}", err.message);
                        }
                    }
                }
                if !dep.missing_required_env_files.is_empty() {
                    outln!(
                        "    missing required envFiles: {}",
                        dep.missing_required_env_files.join(", ")
                    );
                }
                if !dep.missing_required_env_vars.is_empty() {
                    outln!(
                        "    unresolved required variables: {}",
                        dep.missing_required_env_vars.join(", ")
                    );
                }
                for svc in &dep.services {
                    let dot = match svc.state {
                        ServiceState::Running
                            if svc.health
                                == Some(runtree_protocol::ServiceHealthState::Degraded) =>
                        {
                            "▲"
                        }
                        ServiceState::Running => "●",
                        ServiceState::Configured => "↗",
                        ServiceState::External => "◆",
                        ServiceState::Unhealthy => "✖",
                        _ => "○",
                    };
                    let state_label = match (svc.state, svc.health) {
                        (
                            ServiceState::Running,
                            Some(runtree_protocol::ServiceHealthState::Degraded),
                        ) => "degraded",
                        _ => svc.state.as_str(),
                    };
                    let extra = svc
                        .url
                        .as_deref()
                        .or(svc.external_command.as_deref())
                        .unwrap_or("");
                    let health_note = match svc.health {
                        Some(runtree_protocol::ServiceHealthState::Degraded) => {
                            format!(" [health: {} failure(s)]", svc.consecutive_failures)
                        }
                        Some(runtree_protocol::ServiceHealthState::Unhealthy) => svc
                            .last_health_error
                            .as_deref()
                            .map(|e| format!(" [health: {e}]"))
                            .unwrap_or_else(|| " [unhealthy]".into()),
                        _ => String::new(),
                    };
                    let transport_note = if svc.transport == Some(PaneTransport::Pipe) {
                        " [pipe]"
                    } else {
                        ""
                    };
                    let stale_note = if svc.stale {
                        if svc.stale_tasks.is_empty() {
                            " [stale]".to_string()
                        } else {
                            format!(" [stale: {}]", svc.stale_tasks.join(", "))
                        }
                    } else {
                        String::new()
                    };
                    let telemetry_note = svc.telemetry.as_ref().map_or_else(String::new, |t| {
                        let limit_flag = if t.memory_limit_exceeded { "!" } else { "" };
                        format!(
                            " ({}{} · {:.1}%)",
                            format_bytes_compact(t.rss_bytes),
                            limit_flag,
                            t.cpu_percent
                        )
                    });
                    let port_s = svc.port.map(|p| format!(":{p}")).unwrap_or_default();
                    outln!(
                        "  {dot} {:<20} {:<10} {:<13} {:<6} {}{}{}{}{}",
                        format!("{}={}", svc.id, svc.environment),
                        state_label,
                        svc.ownership,
                        port_s,
                        extra,
                        health_note,
                        transport_note,
                        stale_note,
                        telemetry_note
                    );
                    if let Some(pane) = svc.runner() {
                        if !pane.running
                            && let Some(code) = pane.exit_code
                        {
                            outln!("    exit: {code}");
                        }
                        if let Some(excerpt) = logs.get(&pane.pane_id) {
                            for line in &excerpt.recent_logs {
                                outln!("    {line}");
                            }
                        }
                    }
                }
            }
        }
        if show_routes {
            outln!("\nActive Reverse-Proxy Routes:");
            if repo_routes.is_empty() {
                outln!("  (none)");
            } else {
                for r in &repo_routes {
                    outln!(
                        "  {:<42} -> 127.0.0.1:{:<5}  ({}/{} · {})",
                        r.url,
                        r.target_port,
                        r.worktree_slug,
                        r.service_id,
                        r.env_name
                    );
                }
            }
        }
    }
    Ok(ExitCode::Ok)
}

pub(crate) fn pick_observed_service(
    run: &RunRecord,
    prompt: &str,
    explicit: Option<&str>,
    json_flag: bool,
) -> RuntreeResult<Option<String>> {
    if let Some(id) = explicit {
        return Ok(Some(id.to_string()));
    }
    let options: Vec<_> = run
        .origins
        .iter()
        .filter(|(_, origin)| **origin == ServiceOrigin::Runtree)
        .map(|(id, _)| prompts::SelectOption::new(id, id, run.selections[id].as_str()))
        .collect();
    if options.len() > 1 && is_tty_interactive(json_flag) {
        return prompts::select(prompt, &options)
            .map_err(|e| RuntreeError::new("PROMPT_ERROR", e.to_string(), ExitCode::GeneralError));
    }
    let option = options.first().ok_or_else(|| {
        RuntreeError::new(
            "PANE_NOT_FOUND",
            "This run has no managed services",
            ExitCode::NotFound,
        )
    })?;
    Ok(Some(option.value.to_owned()))
}

pub(crate) async fn find_target_pane_id(
    run: &RunRecord,
    svc_id: &str,
    pane_name: Option<&str>,
) -> RuntreeResult<String> {
    let mut client = DaemonClient::try_connect().await?.ok_or_else(|| {
        RuntreeError::new(
            "DAEMON_NOT_RUNNING",
            "No services are currently running in runtree daemon",
            ExitCode::NotFound,
        )
        .with_hint("Start a selection first with `runtree start -i` or `runtree start service=environment`.")
    })?;
    if !run.selections.contains_key(svc_id) {
        return Err(RuntreeError::new(
            "SERVICE_NOT_FOUND",
            format!("Service \"{svc_id}\" not found in run {}", run.id),
            ExitCode::NotFound,
        ));
    }
    let deployment = run.service_key(svc_id);
    let panes = client.list_panes().await?;
    let mut matching = panes.iter().filter(|p| {
        run.origins.get(svc_id) == Some(&ServiceOrigin::Runtree)
            && p.deployment_key() == deployment
            && p.service_id == svc_id
    });
    let pane = match pane_name {
        Some(name) => matching.find(|p| p.name == name),
        None => matching.min_by_key(|p| p.kind != PaneKind::Runner),
    }
    .ok_or_else(|| {
        let msg = if run.starting {
            format!("Service \"{svc_id}\" is still starting and has no active PTY pane yet")
        } else {
            format!("Service \"{svc_id}\" has no active PTY pane (is it started?)")
        };
        RuntreeError::new("PANE_NOT_FOUND", msg, ExitCode::NotFound)
            .with_hint(format!("Inspect `runtree status --id {}`.", run.id))
    })?;

    Ok(pane.pane_id.clone())
}
