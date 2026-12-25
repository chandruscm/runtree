use std::collections::BTreeMap;
use std::path::Path;

use serde_json::json;

use runtree_daemon::client::DaemonClient;
use runtree_daemon::tls::{get_tls_status, trust_local_ca};
use runtree_protocol::{
    DaemonInfo, ExitCode, PaneInfo, PaneKind, RouteInfo, RunRecord, RuntreeError, RuntreeResult,
    ServiceOrigin,
};

use crate::cli_args::{DaemonCommands, TlsCommands};
use crate::output::{outln, print_json_ok, should_emit_json};

pub(crate) struct CrossRepoRunSummary {
    pub(crate) repo_root: String,
    pub(crate) id: String,
    pub(crate) worktree_path: String,
    pub(crate) worktree_slug: String,
    pub(crate) preset: Option<String>,
    pub(crate) selections: BTreeMap<String, String>,
    pub(crate) starting: bool,
    pub(crate) running_count: usize,
    pub(crate) total_count: usize,
    pub(crate) urls: BTreeMap<String, String>,
    pub(crate) stale_services: BTreeMap<String, Vec<String>>,
    pub(crate) is_default_route: bool,
}

impl CrossRepoRunSummary {
    pub(crate) fn to_json(&self, compact: bool) -> serde_json::Value {
        let mut obj = json!({
            "repoRoot": self.repo_root,
            "id": self.id,
            "worktree": self.worktree_slug,
            "selections": self.selections,
            "runningCount": self.running_count,
            "totalCount": self.total_count,
        });
        if !compact {
            obj["worktreePath"] = json!(self.worktree_path);
        }
        if let Some(ref preset) = self.preset {
            obj["preset"] = json!(preset);
        }
        if self.starting {
            obj["starting"] = json!(true);
        }
        if !self.urls.is_empty() {
            obj["urls"] = json!(self.urls);
        }
        if !self.stale_services.is_empty() {
            obj["staleServices"] = json!(self.stale_services);
        }
        if self.is_default_route {
            obj["defaultRoute"] = json!(true);
        }
        obj
    }
}

pub(crate) fn summarize_daemon_runs(
    info: Option<&DaemonInfo>,
    panes: &[PaneInfo],
    routes: &[RouteInfo],
) -> Vec<CrossRepoRunSummary> {
    let Some(info) = info else {
        return Vec::new();
    };
    let default_id = info.default_route_run_id.as_deref();
    let mut out: Vec<CrossRepoRunSummary> = info
        .runs
        .iter()
        .map(|run| summarize_run(run, panes, routes, default_id))
        .collect();
    out.sort_by(|a, b| {
        a.repo_root
            .cmp(&b.repo_root)
            .then_with(|| a.worktree_slug.cmp(&b.worktree_slug))
            .then_with(|| a.id.cmp(&b.id))
    });
    out
}

fn summarize_run(
    run: &RunRecord,
    panes: &[PaneInfo],
    routes: &[RouteInfo],
    default_id: Option<&str>,
) -> CrossRepoRunSummary {
    let wt_path = run
        .key
        .worktree_path
        .clone()
        .unwrap_or_else(|| run.key.repo_root.clone());
    let wt_slug = if !run.worktree_slug.is_empty() {
        run.worktree_slug.clone()
    } else {
        Path::new(&wt_path)
            .file_name()
            .and_then(|s| s.to_str())
            .map(str::to_string)
            .unwrap_or_else(|| wt_path.clone())
    };
    let mut running_count = 0usize;
    let total_count = run.selections.len();
    let mut urls = BTreeMap::new();
    for svc_id in run.selections.keys() {
        let svc_key = run.service_key(svc_id);
        let runner_pane = panes.iter().find(|p| {
            p.kind == PaneKind::Runner && p.service_id == *svc_id && p.deployment_key() == svc_key
        });
        let is_running = match run.origins.get(svc_id) {
            Some(ServiceOrigin::Runtree) => runner_pane.is_some_and(|p| p.running),
            Some(ServiceOrigin::External) => true,
            Some(ServiceOrigin::Remote | ServiceOrigin::Configuration | ServiceOrigin::None)
            | None => false,
        };
        if is_running {
            running_count += 1;
        }
        let route = runner_pane
            .and_then(|p| {
                routes
                    .iter()
                    .find(|r| r.pane_id.as_deref() == Some(p.pane_id.as_str()))
            })
            .or_else(|| {
                let svc_dep_id = runtree_core::composition::run_id(
                    &svc_key.repo_root,
                    svc_key
                        .worktree_path
                        .as_deref()
                        .unwrap_or(&svc_key.repo_root),
                    &svc_key.env_name,
                );
                routes.iter().find(|r| {
                    r.service_id == *svc_id
                        && r.repo_root == run.key.repo_root
                        && (r.deployment_id.as_deref() == Some(run.id.as_str())
                            || r.deployment_id.as_deref() == Some(svc_dep_id.as_str())
                            || (r.env_name == svc_key.env_name && r.worktree_slug == wt_slug))
                })
            });
        if let Some(route) = route {
            urls.insert(svc_id.clone(), route.url.clone());
        }
    }
    CrossRepoRunSummary {
        repo_root: run.key.repo_root.clone(),
        id: run.id.clone(),
        worktree_path: wt_path,
        worktree_slug: wt_slug,
        preset: run.preset.clone(),
        selections: run.selections.clone(),
        starting: run.starting,
        running_count,
        total_count,
        urls,
        stale_services: run.stale_services.clone(),
        is_default_route: default_id == Some(run.id.as_str()),
    }
}

pub(crate) fn print_cross_repo_runs_text(
    summaries: &[CrossRepoRunSummary],
    blank_before_repo: bool,
) {
    let mut current_repo: Option<&str> = None;
    for run in summaries {
        if current_repo != Some(run.repo_root.as_str()) {
            if blank_before_repo {
                outln!("\n{}", run.repo_root);
            } else {
                outln!("{}", run.repo_root);
            }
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
}

pub(crate) async fn handle_daemon_cmd(
    action: DaemonCommands,
    target_id: Option<&str>,
    json_flag: bool,
    quiet: bool,
) -> RuntreeResult<ExitCode> {
    match action {
        DaemonCommands::Status => {
            let info = match DaemonClient::try_connect().await? {
                Some(mut c) => Some(c.ping().await?),
                None => None,
            };
            if should_emit_json(json_flag) {
                print_json_ok(
                    json!({
                        "running": info.is_some(),
                        "daemon": info,
                    }),
                    &[],
                );
            } else if let Some(d) = info {
                outln!(
                    "runtree daemon running (PID {}, v{}, {} pane(s), {} route(s))",
                    d.pid,
                    d.version,
                    d.pane_count,
                    d.route_count
                );
                let fallback_note = if d.socket_fallback {
                    " (short fallback)"
                } else {
                    ""
                };
                outln!("  socket: {}{fallback_note}", d.socket_path);
                if d.proxy_listening {
                    let scheme = if d.proxy_https { "https" } else { "http" };
                    let bind = d.proxy_bind.as_deref().unwrap_or("127.0.0.1");
                    outln!(
                        "  proxy:  {scheme}://{bind}:{}",
                        d.proxy_port.unwrap_or(1356)
                    );
                } else {
                    outln!("  proxy:  idle");
                }
                if let Some(ref default_id) = d.default_route_run_id {
                    outln!("  default-route: {default_id}");
                }
            } else if !quiet {
                outln!("runtree daemon is not running.");
            }
            Ok(ExitCode::Ok)
        }
        DaemonCommands::Stop => {
            if let Some(mut c) = DaemonClient::try_connect().await? {
                let _ = c.shutdown().await;
                if should_emit_json(json_flag) {
                    print_json_ok(json!({ "stopped": true }), &[]);
                } else if !quiet {
                    outln!("Stopped runtree background daemon.");
                }
            } else if should_emit_json(json_flag) {
                print_json_ok(json!({ "stopped": false, "wasRunning": false }), &[]);
            } else if !quiet {
                outln!("runtree daemon was not running.");
            }
            Ok(ExitCode::Ok)
        }
        DaemonCommands::Runs {
            all_repos: _,
            compact,
        } => {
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
                print_json_ok(payload, &[]);
            } else if info.is_none() {
                if !quiet {
                    outln!("runtree daemon is not running.");
                }
            } else if summaries.is_empty() {
                if !quiet {
                    outln!("No active runs registered in runtree daemon.");
                }
            } else {
                print_cross_repo_runs_text(&summaries, false);
            }
            Ok(ExitCode::Ok)
        }
        DaemonCommands::Routes => {
            let routes = match DaemonClient::try_connect().await? {
                Some(mut c) => c.list_routes().await?,
                None => vec![],
            };
            if should_emit_json(json_flag) {
                print_json_ok(json!({ "routes": routes }), &[]);
            } else if routes.is_empty() {
                if !quiet {
                    outln!("No active reverse-proxy routes.");
                }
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
            Ok(ExitCode::Ok)
        }
        DaemonCommands::DefaultRoute { clear } => {
            if clear && target_id.is_some() {
                return Err(RuntreeError::new(
                    "INVALID_ARGS",
                    "Cannot combine `--clear` with `--id`",
                    ExitCode::InvalidArgs,
                )
                .with_hint(
                    "Use `runtree daemon default-route --id <run-id>` to set a target or `runtree daemon default-route --clear` to reset it.",
                ));
            }
            let Some(mut client) = DaemonClient::try_connect().await? else {
                if !clear && target_id.is_none() {
                    if should_emit_json(json_flag) {
                        print_json_ok(
                            json!({ "daemonRunning": false, "defaultRouteRunId": serde_json::Value::Null }),
                            &[],
                        );
                    } else if !quiet {
                        outln!("runtree daemon is not running.");
                    }
                    return Ok(ExitCode::Ok);
                }
                return Err(RuntreeError::new(
                    "DAEMON_NOT_RUNNING",
                    "runtree daemon is not running",
                    ExitCode::NotFound,
                )
                .with_hint(
                    "Start a run first with `runtree start` before modifying the default route.",
                ));
            };
            let updated = if clear {
                client.set_default_route(None).await?
            } else if let Some(id) = target_id {
                client.set_default_route(Some(id.to_string())).await?
            } else {
                client.ping().await?.default_route_run_id
            };
            if should_emit_json(json_flag) {
                print_json_ok(
                    json!({
                        "daemonRunning": true,
                        "defaultRouteRunId": updated,
                    }),
                    &[],
                );
            } else if !quiet {
                match updated {
                    Some(id) => outln!("Default proxy route run: {id}"),
                    None if clear => outln!("Cleared dynamic default proxy route override."),
                    None => outln!("No dynamic default proxy route override set."),
                }
            }
            Ok(ExitCode::Ok)
        }
        DaemonCommands::Tls { action } => match action {
            TlsCommands::Trust => {
                let path = trust_local_ca()?;
                let is_wsl = std::env::var("WSL_DISTRO_NAME").is_ok()
                    || std::env::var("WSL_INTEROP").is_ok();
                if should_emit_json(json_flag) {
                    print_json_ok(
                        json!({
                            "trusted": true,
                            "caCertPath": path.to_string_lossy(),
                            "wsl": is_wsl,
                        }),
                        &[],
                    );
                } else if !quiet {
                    outln!("✓ Trusted runtree local Root CA: {}", path.display());
                    #[cfg(not(target_os = "macos"))]
                    {
                        if is_wsl {
                            outln!(
                                "  Note (WSL2): Windows browsers use the Windows trust store — import {} into Windows Trusted Root Certification Authorities if using HTTPS from Windows.",
                                path.display()
                            );
                        } else {
                            outln!(
                                "  Note: Firefox uses its own NSS trust store unless `security.enterprise_roots.enabled` is true."
                            );
                        }
                    }
                }
                Ok(ExitCode::Ok)
            }
            TlsCommands::Status => {
                let status = get_tls_status()?;
                if should_emit_json(json_flag) {
                    print_json_ok(serde_json::to_value(&status).unwrap(), &[]);
                } else {
                    outln!(
                        "Local CA: {} (exists={}, trusted={})",
                        status.ca_cert_path,
                        status.ca_exists,
                        status.trusted
                    );
                    outln!(
                        "CA bundle: {} (exists={})",
                        status.ca_bundle_path,
                        status.ca_bundle_exists
                    );
                }
                Ok(ExitCode::Ok)
            }
        },
    }
}
