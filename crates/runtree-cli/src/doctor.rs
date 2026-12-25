use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::net::{TcpListener, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::process::Command;

use runtree_core::command::{ServicePreflightResult, inspect_service_executable, shell_arg};
use runtree_core::config::ConfigPaths;
use runtree_core::detector::RuntimeSnapshot;
use runtree_core::paths::expand_tilde_path;
use runtree_core::process_probe::SystemProcessSnapshot;
use runtree_core::resolver::{
    ResolveOptions, extract_live_allocated_ports, get_default_env_name, resolve_deployment,
};
use runtree_core::runtime::detect_runtime_environment;

use runtree_core::skill::check_skill_sync;
use runtree_core::worktrees::find_missing_env_template_pairs;
use runtree_daemon::client::{DaemonClient, DaemonConnectProbe};
use runtree_daemon::probes::run_prerequisite_command;
use runtree_daemon::tls::get_tls_status;
use runtree_protocol::{
    ExitCode, RepoContext, ResolvedDeployment, RouteMode, RuntreeConfig, RuntreeError,
    RuntreeResult, WorktreeInfo, parse_duration_ms,
};

use crate::cli_args::VERSION;
use crate::output::{self, outln, print_json_status, should_emit_json};
use crate::prompt_cmd::CommandContext;
use crate::{init, selector_arg};

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PrerequisiteCheckResult {
    id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    selection: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    /// `"ok"` | `"skipped"` | `"failed"` | `"warning"`
    status: String,
    ok: bool,
    required: bool,
    duration_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    matched_in: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    warning: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hint: Option<String>,
}

fn is_valid_uri_scheme(s: &str) -> bool {
    let mut bytes = s.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    first.is_ascii_alphabetic()
        && bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
}

fn strip_default_port<'a>(scheme: &str, host_port: &'a str) -> &'a str {
    let default_port = match scheme {
        "http" | "ws" => Some("80"),
        "https" | "wss" => Some("443"),
        _ => None,
    };
    let Some(def) = default_port else {
        return host_port;
    };
    if let Some((host, port)) = host_port.rsplit_once(':')
        && (!host.contains(':') || host.ends_with(']'))
        && port == def
    {
        return host;
    }
    host_port
}

pub(crate) fn derive_link_origin(raw_url: &str, svc_origin: Option<String>) -> Option<String> {
    let trimmed = raw_url.trim();
    if let Some((scheme, rest)) = trimmed.split_once("://")
        && is_valid_uri_scheme(scheme)
    {
        let scheme_lower = scheme.to_ascii_lowercase();
        let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
        let host_port = authority.rsplit_once('@').map_or(authority, |(_, hp)| hp);
        if host_port.is_empty() {
            return None;
        }
        let normalized = strip_default_port(&scheme_lower, host_port);
        return Some(format!("{scheme_lower}://{normalized}"));
    }
    // Absolute URI without an authority (e.g. `mailto:...`) has no origin.
    if let Some((scheme, _)) = trimmed.split_once(':')
        && is_valid_uri_scheme(scheme)
        && !trimmed.starts_with('/')
    {
        return None;
    }
    // Protocol-relative URL (e.g. `//example.test/path`).
    if let Some(rest) = trimmed.strip_prefix("//") {
        let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
        let host_port = authority.rsplit_once('@').map_or(authority, |(_, hp)| hp);
        if !host_port.is_empty()
            && let Some((parent_scheme, _)) =
                svc_origin.as_deref().and_then(|o| o.split_once("://"))
        {
            let scheme_lower = parent_scheme.to_ascii_lowercase();
            let normalized = strip_default_port(&scheme_lower, host_port);
            return Some(format!("{scheme_lower}://{normalized}"));
        }
        return None;
    }
    svc_origin
}

pub(crate) fn format_shell_path_arg(raw: &str) -> String {
    if raw.is_empty()
        || raw.chars().any(|c| {
            c.is_whitespace()
                || matches!(
                    c,
                    '\'' | '"'
                        | '$'
                        | '`'
                        | '\\'
                        | ';'
                        | '&'
                        | '|'
                        | '('
                        | ')'
                        | '<'
                        | '>'
                        | '*'
                        | '?'
                        | '['
                        | ']'
                )
        })
    {
        shell_arg(raw)
    } else {
        raw.to_string()
    }
}

pub(crate) async fn evaluate_prerequisites(
    config: &RuntreeConfig,
    wt_path: &Path,
    repo_root: &Path,
    target_env: &str,
    external_reused_services: &std::collections::BTreeSet<String>,
) -> Vec<PrerequisiteCheckResult> {
    let mut results = Vec::new();
    let wt_path_str = wt_path.to_string_lossy().to_string();

    let plan = runtree_core::composition::catalog(config)
        .resolve(target_env)
        .ok();
    let mut checks: Vec<_> = config
        .prerequisites
        .iter()
        .map(|(id, check)| (id.clone(), None, check))
        .collect();
    if let Some(plan) = &plan {
        for id in plan.selections.keys() {
            let environment = plan.environment(&config.services, id);
            checks.extend(environment.prerequisites.iter().map(|(name, check)| {
                (
                    format!("{id}.{name}"),
                    Some(format!("{id}={}", plan.selections[id])),
                    check,
                )
            }));
        }
    }
    for (id, selection, prereq) in checks {
        if !prereq.environments.is_empty()
            && !plan.as_ref().is_some_and(|p| {
                p.selections
                    .values()
                    .any(|e| prereq.environments.contains(e))
            })
        {
            continue;
        }
        let started = std::time::Instant::now();

        if let Some(ref skip_svc) = prereq.skip_if_reused
            && external_reused_services.contains(skip_svc)
        {
            results.push(PrerequisiteCheckResult {
                id: id.clone(),
                selection,
                description: prereq.description.clone(),
                status: "skipped".to_string(),
                ok: true,
                required: prereq.required,
                duration_ms: started.elapsed().as_millis() as u64,
                matched_in: None,
                warning: None,
                error: None,
                hint: Some(format!(
                    "Skipped because service \"{skip_svc}\" is already running externally."
                )),
            });
            continue;
        }

        let mut failure_err: Option<String> = None;
        let mut fallback_hint: Option<String> = None;
        let mut matched_in: Option<String> = None;
        let mut pass_warning: Option<String> = None;
        let mut pass_hint: Option<String> = None;

        if let Some(ref raw_file) = prereq.file {
            let expanded = expand_tilde_path(raw_file);
            let p = Path::new(&expanded);
            if p.is_absolute() {
                if p.exists() {
                    matched_in = Some("absolute".to_string());
                } else {
                    failure_err = Some(format!("Required path \"{raw_file}\" not found"));
                }
            } else if wt_path.join(p).exists() {
                matched_in = Some("worktree".to_string());
            } else if repo_root.join(p).exists() {
                matched_in = Some("main".to_string());
                let test_flag = if repo_root.join(p).is_dir() {
                    "-d"
                } else {
                    "-f"
                };
                let arg = format_shell_path_arg(raw_file);
                pass_warning = Some(format!(
                    "Path \"{raw_file}\" is missing in this worktree and only exists in the main checkout."
                ));
                pass_hint = Some(format!(
                    "Use `command: test {test_flag} {arg}` if each worktree needs its own copy."
                ));
            } else {
                failure_err = Some(format!("Required path \"{raw_file}\" not found"));
            }
        }

        if failure_err.is_none()
            && let Some(ref raw_host) = prereq.host
        {
            let host = raw_host.trim();
            match (host, 0u16).to_socket_addrs() {
                Ok(addrs) => {
                    let ips: Vec<std::net::IpAddr> = addrs.map(|a| a.ip()).collect();
                    if ips.is_empty() {
                        failure_err = Some(format!("Hostname \"{host}\" resolved to no addresses"));
                        fallback_hint = Some(format!(
                            "Add `127.0.0.1 {host}` to `/etc/hosts` or configure local DNS."
                        ));
                    } else if prereq.expect_loopback && !ips.iter().any(|ip| ip.is_loopback()) {
                        let joined: Vec<String> = ips.iter().map(ToString::to_string).collect();
                        failure_err = Some(format!(
                            "Hostname \"{host}\" resolved to [{}], expected loopback (127.0.0.1 / ::1)",
                            joined.join(", ")
                        ));
                        fallback_hint =
                            Some(format!("Point `{host}` to `127.0.0.1` in `/etc/hosts`."));
                    }
                }
                Err(e) => {
                    failure_err = Some(format!(
                        "Hostname \"{host}\" did not resolve via OS DNS ({e})"
                    ));
                    fallback_hint = Some(format!(
                        "Add `127.0.0.1 {host}` to `/etc/hosts` or configure local DNS."
                    ));
                }
            }
        }

        if failure_err.is_none()
            && let Some(ref cmd_str) = prereq.command
        {
            let timeout_ms = parse_duration_ms(&prereq.timeout).unwrap_or(10_000);
            if let Err(err_msg) = run_prerequisite_command(
                cmd_str,
                prereq.shell.as_deref(),
                &wt_path_str,
                std::time::Duration::from_millis(timeout_ms),
            )
            .await
            {
                failure_err = Some(err_msg);
            }
        }

        let duration_ms = started.elapsed().as_millis() as u64;
        if let Some(err_msg) = failure_err {
            results.push(PrerequisiteCheckResult {
                id: id.clone(),
                selection,
                description: prereq.description.clone(),
                status: if prereq.required {
                    "failed".to_string()
                } else {
                    "warning".to_string()
                },
                ok: false,
                required: prereq.required,
                duration_ms,
                matched_in,
                warning: None,
                error: Some(err_msg),
                hint: prereq.hint.clone().or(fallback_hint),
            });
        } else {
            results.push(PrerequisiteCheckResult {
                id: id.clone(),
                selection,
                description: prereq.description.clone(),
                status: "ok".to_string(),
                ok: true,
                required: prereq.required,
                duration_ms,
                matched_in,
                warning: pass_warning,
                error: None,
                hint: pass_hint,
            });
        }
    }

    results
}

pub(crate) async fn handle_doctor_cmd(
    ctx: &RepoContext,
    commands: &CommandContext,
    target_wt: &WorktreeInfo,
    env_sel: Option<&str>,
    check_services: bool,
    compact: bool,
    json_flag: bool,
) -> RuntreeResult<ExitCode> {
    let explicit_cfg = commands.explicit.as_deref();
    let wt_path = PathBuf::from(&target_wt.path);
    let repo_root = PathBuf::from(&ctx.repo_root);

    let git_version = Command::new("git")
        .arg("--version")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());

    let (daemon_info, daemon_permission_denied, panes, routes) =
        match DaemonClient::try_connect_probe().await? {
            DaemonConnectProbe::Connected(mut c) => (
                c.ping().await.ok(),
                None,
                c.list_panes().await.ok(),
                c.list_routes().await.unwrap_or_default(),
            ),
            DaemonConnectProbe::NotRunning => (None, None, Some(vec![]), vec![]),
            DaemonConnectProbe::PermissionDenied(msg) | DaemonConnectProbe::Unreachable(msg) => {
                (None, Some(msg), None, vec![])
            }
        };

    let inspection = ConfigPaths::inspect(&wt_path, &repo_root, explicit_cfg)?;
    let sources = inspection.report.sources;
    let user_config_warnings = inspection.report.user_config_warnings;
    let config_path_str = inspection
        .primary_path
        .map(|p| p.to_string_lossy().into_owned());
    let cfg_check = inspection.loaded;
    let preset_count = cfg_check
        .as_ref()
        .map_or(0, |loaded| loaded.config.presets.len());
    let mut env_error_details = BTreeMap::new();
    let default_routing_cfg = runtree_protocol::RoutingGlobalConfig::default();
    let runtime = cfg_check.as_ref().ok().map(|loaded| {
        RuntimeSnapshot::capture(
            &loaded.config,
            &ctx.repo_root,
            panes.as_deref().unwrap_or_default(),
            &routes,
        )
    });
    let empty_probe = SystemProcessSnapshot::default();
    let proc_probe_snap = runtime
        .as_ref()
        .map(RuntimeSnapshot::process_probe)
        .unwrap_or(&empty_probe);
    let mut tls_status = None;
    let (
        config_ok,
        config_err,
        link_warnings,
        env_warnings,
        detect_warnings,
        config_warnings,
        portability_warnings,
        missing_env_files_by_env,
        missing_env_templates,
        env_errors_by_env,
        unconfigured_envs,
        target_env_ok,
        skill_sync,
        runtime_env,
        proxy_port_check,
        proxy_port_conflict,
        proxy_permission_denied,
        service_checks,
        prereq_checks,
        service_check_env,
        wildcard_dns_ok,
        wildcard_dns_note,
        fresh_clone_hint,
        cookie_advisory,
        cookie_compact_warning,
    ) = match cfg_check {
        Ok(loaded) => {
            let target_env = env_sel
                .map(str::to_string)
                .unwrap_or_else(|| get_default_env_name(&loaded.config));

            let mut missing_by_env: BTreeMap<String, Vec<String>> = BTreeMap::new();
            let mut errors_by_env: BTreeMap<String, String> = BTreeMap::new();
            let mut unconfigured_by_env: BTreeMap<String, serde_json::Value> = BTreeMap::new();
            let mut target_resolved: Option<ResolvedDeployment> = None;

            if target_env.is_empty() && check_services {
                return Err(RuntreeError::new(
                    "SELECTION_REQUIRED",
                    "Choose the services to check.",
                    ExitCode::InvalidArgs,
                ).with_hint("Use `runtree doctor --services --select service=environment` (repeat --select for each provider) or run `runtree doctor` for repository checks."));
            }
            let mut profiles = BTreeSet::new();
            if !target_env.is_empty() {
                profiles.insert(&target_env);
            }
            profiles.extend(loaded.config.presets.keys());
            for env_key in profiles {
                let (allocated_ports, allocated_named_ports) = extract_live_allocated_ports(
                    &loaded.config,
                    &ctx.repo_root,
                    &target_wt.path,
                    env_key,
                    panes.as_deref().unwrap_or_default(),
                    &routes,
                );
                let mut inputs = ResolveOptions {
                    allocated_ports,
                    allocated_named_ports,
                    ..Default::default()
                };
                let resolution =
                    resolve_deployment(&loaded.config, target_wt, env_key, &ctx.repo_root, &inputs)
                        .and_then(|dep| {
                            if env_key == &target_env
                                && panes.is_some()
                                && dep.services.iter().any(|s| s.detect.is_some())
                            {
                                let observed =
                                    runtime.as_ref().expect("loaded config").evaluate(&dep);
                                RuntimeSnapshot::external_ports(
                                    &dep,
                                    &observed,
                                    &mut inputs,
                                    |_| true,
                                )?;
                                return resolve_deployment(
                                    &loaded.config,
                                    target_wt,
                                    env_key,
                                    &ctx.repo_root,
                                    &inputs,
                                );
                            }
                            Ok(dep)
                        });
                match resolution {
                    Ok(dep) => {
                        let mut missing_set: std::collections::BTreeSet<String> =
                            dep.missing_env_files.iter().cloned().collect();
                        for s in &dep.services {
                            for mf in &s.missing_env_files {
                                missing_set.insert(mf.clone());
                            }
                        }
                        if !missing_set.is_empty() {
                            missing_by_env
                                .insert(env_key.clone(), missing_set.into_iter().collect());
                        }
                        if env_key == &target_env {
                            target_resolved = Some(dep);
                        }
                    }
                    Err(err) => {
                        let is_expected_unconfigured = env_key != &target_env
                            && matches!(
                                err.code.as_str(),
                                "REQUIRED_ENV_MISSING" | "REQUIRED_ENV_FILE_MISSING"
                            );
                        if is_expected_unconfigured {
                            unconfigured_by_env.insert(
                                env_key.clone(),
                                json!({
                                    "code": err.code,
                                    "message": err.message,
                                    "details": err.details,
                                    "expectedLocally": true,
                                }),
                            );
                        } else {
                            errors_by_env.insert(env_key.clone(), err.message.clone());
                            env_error_details.insert(env_key.clone(), err);
                        }
                    }
                }
            }

            let target_ok = target_env.is_empty() || target_resolved.is_some();
            let link_warns = target_resolved
                .as_ref()
                .map(|r| r.link_warnings.clone())
                .unwrap_or_default();
            let env_warns = target_resolved
                .as_ref()
                .map(|r| r.env_warnings.clone())
                .unwrap_or_default();
            let detect_warns = target_resolved
                .as_ref()
                .map(|r| r.detect_warnings.clone())
                .unwrap_or_default();
            let mut config_warns = target_resolved
                .as_ref()
                .map(|r| r.config_warnings.clone())
                .unwrap_or_default();
            if let Some(ref dep) = target_resolved {
                let target_selections: runtree_protocol::Selections = dep
                    .services
                    .iter()
                    .map(|s| (s.id.clone(), s.environment.clone()))
                    .collect();
                for obs in runtree_core::inspect::selection_sharing_hazards(
                    &loaded.config,
                    &target_selections,
                ) {
                    if !config_warns.contains(&obs.message) {
                        config_warns.push(obs.message);
                    }
                }
            }
            let target_missing_templates = target_resolved
                .as_ref()
                .map(|r| r.missing_env_templates.clone())
                .unwrap_or_else(|| {
                    find_missing_env_template_pairs(&loaded.config, Path::new(&target_wt.path))
                });

            let reused = runtime
                .as_ref()
                .zip(target_resolved.as_ref())
                .filter(|_| check_services && panes.is_some())
                .map(|(snap, dep)| snap.external_services(dep))
                .unwrap_or_default();
            let svc_preflights: Option<Vec<ServicePreflightResult>> = if check_services {
                let caller_path = std::env::var("PATH").ok();
                Some(
                    target_resolved
                        .as_ref()
                        .map(|dep| {
                            dep.services
                                .iter()
                                .filter(|svc| svc.managed)
                                .map(|svc| {
                                    inspect_service_executable(
                                        &loaded.config,
                                        dep,
                                        svc,
                                        caller_path.as_deref(),
                                        reused.get(&svc.id).map(String::as_str),
                                    )
                                })
                                .collect()
                        })
                        .unwrap_or_default(),
                )
            } else {
                None
            };

            let prereq_results = if check_services
                && (!loaded.config.prerequisites.is_empty()
                    || loaded
                        .config
                        .environments()
                        .any(|e| !e.prerequisites.is_empty()))
            {
                Some(
                    evaluate_prerequisites(
                        &loaded.config,
                        Path::new(&target_wt.path),
                        &repo_root,
                        &target_env,
                        &reused.keys().cloned().collect(),
                    )
                    .await,
                )
            } else {
                None
            };

            let skill_st = if loaded.selection.merged() {
                init::repo_config(&wt_path, &repo_root, &loaded.selection.paths)
                    .ok()
                    .map(|cfg| check_skill_sync(&wt_path, &cfg))
            } else if loaded.selection.repository_active {
                Some(check_skill_sync(&wt_path, &loaded.agent_config()))
            } else {
                None
            };
            let rt_env = detect_runtime_environment(&loaded.config.routing);
            let target = target_resolved.as_ref();
            let port = target
                .map(|d| d.routing_port)
                .unwrap_or_else(|| loaded.config.routing.effective_port());
            let bind_ip = target
                .map(|d| d.routing_bind.clone())
                .unwrap_or_else(|| rt_env.effective_bind.clone());
            let uses_proxy_mode = target.is_some_and(|dep| {
                dep.routing_enabled
                    && dep.services.iter().any(|svc| {
                        svc.route
                            .as_ref()
                            .is_some_and(|r| r.mode == RouteMode::Proxy)
                    })
            });
            if uses_proxy_mode
                && target.is_some_and(|d| d.routing_https && d.routing_cert.is_none())
            {
                tls_status = get_tls_status().ok();
            }
            let proxy_already_ours = uses_proxy_mode
                && daemon_info
                    .as_ref()
                    .map(|d| d.proxy_listening && d.proxy_port == Some(port))
                    .unwrap_or(false);
            let admission_error = target.filter(|_| uses_proxy_mode).and_then(|dep| {
                use runtree_daemon::proxy::{
                    check_listener, check_route_admission_with_public, listener_settings,
                };
                if let Some(active) = daemon_info.as_ref().and_then(|d| d.proxy_settings.as_ref())
                    && let Err(err) =
                        check_listener(active, &listener_settings(dep), !routes.is_empty())
                {
                    return Some(err);
                }
                dep.services.iter().find_map(|svc| {
                    let route = svc.route.as_ref().filter(|r| r.mode == RouteMode::Proxy)?;
                    let key = dep.service_key(svc);
                    check_route_admission_with_public(
                        &routes,
                        panes.as_deref().unwrap_or_default(),
                        &key,
                        &svc.id,
                        &route.hostname,
                        route.public_hostname.as_deref(),
                        &route.paths,
                    )
                    .err()
                })
            });

            let (port_status, port_available, port_conflict, perm_denied, bind_err) = if !loaded
                .config
                .routing
                .enabled
            {
                ("disabled", true, false, false, None)
            } else if !uses_proxy_mode
                && target.is_some_and(|d| d.services.iter().any(|s| s.route.is_some()))
            {
                ("direct_mode", true, false, false, None)
            } else if !uses_proxy_mode {
                ("not_applicable", true, false, false, None)
            } else if let Some(err) = &admission_error {
                ("conflict", false, true, false, Some(err.message.clone()))
            } else if proxy_already_ours {
                ("owned_by_runtree", true, false, false, None)
            } else {
                match TcpListener::bind((bind_ip.as_str(), port)) {
                    Ok(_) => ("available", true, false, false, None),
                    Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                        ("permission_denied", false, false, true, Some(e.to_string()))
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
                        if daemon_permission_denied.is_some() {
                            (
                                "unverified_in_use",
                                false,
                                false,
                                true,
                                Some(format!(
                                    "Port {port} is in use while the daemon socket is blocked by sandbox permissions — likely owned by the host runtree daemon; re-run unsandboxed to confirm"
                                )),
                            )
                        } else {
                            ("port_in_use", false, true, false, Some(e.to_string()))
                        }
                    }
                    Err(e) => ("bind_error", false, true, false, Some(e.to_string())),
                }
            };

            // Check OS wildcard `*.localhost` resolution only when proxy mode with `tld: localhost` is active.
            let (dns_ok, dns_note) = if uses_proxy_mode
                && loaded.config.routing.tld.eq_ignore_ascii_case("localhost")
            {
                let resolves = ("runtree-check.localhost", port)
                    .to_socket_addrs()
                    .map(|mut it| it.next().is_some())
                    .unwrap_or(false);
                if resolves {
                    (Some(true), None)
                } else {
                    (
                        Some(false),
                        Some(
                            "The OS resolver could not resolve `*.localhost`. Clients using system DNS may need a loopback mapping for the routed hostnames even if browsers work."
                                .to_string(),
                        ),
                    )
                }
            } else {
                (None, None)
            };

            // Non-failing browser cookie scope advisory for direct mode or opt-in proxy shareCookies
            let mut direct_hosts: std::collections::BTreeSet<String> =
                std::collections::BTreeSet::new();
            let mut direct_route_count = 0usize;
            if let Some(ref dep) = target_resolved {
                for s in &dep.services {
                    if let Some(ref r) = s.route
                        && r.mode == RouteMode::Direct
                    {
                        direct_route_count += 1;
                        direct_hosts.insert(r.hostname.clone());
                    }
                }
            }
            let (cookie_note, cookie_compact_warning): (Option<String>, bool) =
                if direct_route_count > 0 {
                    let hosts = if direct_hosts.is_empty() {
                        loaded
                            .config
                            .routing
                            .host
                            .clone()
                            .unwrap_or_else(|| "localhost".into())
                    } else {
                        direct_hosts.into_iter().collect::<Vec<_>>().join(", ")
                    };
                    if direct_route_count == 1 {
                        (
                            Some(format!(
                                "Note: direct mode serves one routed service on `{hosts}`. If you run concurrent worktrees or additional services on `{hosts}`, browsers share cookies across ports (localStorage stays isolated per port)."
                            )),
                            false,
                        )
                    } else {
                        (
                            Some(format!(
                                "Direct mode on `{hosts}`: ports alone do not isolate cookies across services or worktrees on the same host. localStorage is origin-specific. Session reuse depends on browser policy and application state."
                            )),
                            true,
                        )
                    }
                } else if uses_proxy_mode && loaded.config.routing.share_cookies {
                    let shared_dom = format!(
                        "{}.{}",
                        runtree_core::worktrees::slugify(&loaded.config.project),
                        loaded.config.routing.tld
                    );
                    (
                        Some(format!(
                            "routing.shareCookies is enabled (rewriting eligible Set-Cookie headers to Domain={shared_dom}, skipping __Host- cookies). Session reuse depends on browser policy and application state."
                        )),
                        true,
                    )
                } else {
                    (None, false)
                };

            let clone_hint = if target_wt.is_main && !target_missing_templates.is_empty() {
                let selection = if target_env.is_empty() {
                    String::new()
                } else {
                    format!(" {}", selector_arg(&target_env))
                };
                let prefix = commands.for_worktree(Path::new(&target_wt.path));
                Some(format!(
                    "Preview missing environment files with `{prefix} wt setup --from-example{selection} --dry-run`. Omit --dry-run to apply the setup steps.",
                ))
            } else {
                None
            };

            (
                true,
                None,
                link_warns,
                env_warns,
                detect_warns,
                config_warns,
                loaded.portability_warnings,
                missing_by_env,
                target_missing_templates,
                errors_by_env,
                unconfigured_by_env,
                target_ok,
                skill_st,
                rt_env,
                json!({
                    "enabled": uses_proxy_mode,
                    "checked": uses_proxy_mode,
                    "mode": loaded.config.routing.mode,
                    "https": loaded.config.routing.https,
                    "bind": bind_ip,
                    "port": port,
                    "status": port_status,
                    "availableOrOwnedByRuntree": port_available,
                    "listening": proxy_already_ours,
                    "sandboxRestricted": perm_denied,
                    "error": bind_err,
                    "errorCode": admission_error.as_ref().map(|e| &e.code),
                    "hint": admission_error.as_ref().and_then(|e| e.hint.as_deref()),
                }),
                port_conflict,
                perm_denied,
                svc_preflights,
                prereq_results,
                (!target_env.is_empty()).then_some(target_env),
                dns_ok,
                dns_note,
                clone_hint,
                cookie_note,
                cookie_compact_warning,
            )
        }
        Err(e) => (
            false,
            Some(e),
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
            BTreeMap::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            false,
            None,
            detect_runtime_environment(&default_routing_cfg),
            json!({ "checked": false }),
            false,
            false,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            false,
        ),
    };

    let known_sandbox = daemon_permission_denied.is_some()
        || proxy_permission_denied
        || proc_probe_snap.probe_restricted
        || ctx.git_sandbox_restricted;
    let any_service_sandbox_restricted = service_checks
        .as_ref()
        .map(|list| list.iter().any(|s| s.sandbox_restricted))
        .unwrap_or(false);
    let sandbox_restricted = known_sandbox || any_service_sandbox_restricted;
    let sandbox_warning: Option<String> = if sandbox_restricted && service_checks.is_some() {
        let mut msg = "Running inside a restricted sandbox; service binary checks may be unreliable — re-run unsandboxed to verify.".to_string();
        if proc_probe_snap.probe_restricted {
            msg.push_str(" OS socket/process probing is also restricted, so external reuse detection may differ from an unsandboxed shell.");
        }
        Some(msg)
    } else if sandbox_restricted {
        let mut msg = if ctx.git_sandbox_restricted {
            "Running inside a restricted sandbox; main repo `.git/worktrees` metadata, daemon socket, or proxy port access is blocked — run unsandboxed for full worktree & daemon operations.".to_string()
        } else {
            "Running inside a restricted sandbox; daemon socket or proxy port access is blocked — run unsandboxed or pass --state-dir <writable-dir>.".to_string()
        };
        if let Some(ref pw) = proc_probe_snap.probe_warning {
            msg.push(' ');
            msg.push_str(pw);
        }
        Some(msg)
    } else {
        None
    };
    let services_all_ok = service_checks
        .as_ref()
        .map(|list| list.iter().all(|s| s.ok || s.sandbox_restricted))
        .unwrap_or(true);
    let prereqs_all_ok = prereq_checks
        .as_ref()
        .map(|list| list.iter().all(|p| p.ok || !p.required))
        .unwrap_or(true);
    let healthy =
        config_ok && target_env_ok && !proxy_port_conflict && services_all_ok && prereqs_all_ok;

    if compact {
        let target = service_check_env.as_deref().unwrap_or_default();
        let mut summary = output::DoctorSummary::default();
        if let Some(err) = config_err.as_ref() {
            let issue = summary.issue(true, &err.code, &err.message, err.hint.as_deref());
            issue.details = err.details.clone();
        } else {
            for (env_k, err) in &env_error_details {
                let blocking = env_k == target;
                let msg = if blocking {
                    err.message.clone()
                } else {
                    format!("{env_k}: {}", err.message)
                };
                let issue = summary.issue(blocking, &err.code, &msg, err.hint.as_deref());
                issue.selection = Some(env_k.clone());
            }
        }
        if proxy_port_conflict {
            summary.failure(
                proxy_port_check["errorCode"]
                    .as_str()
                    .unwrap_or("PROXY_PORT_CONFLICT"),
                proxy_port_check["error"]
                    .as_str()
                    .unwrap_or("Routing proxy port is in use"),
                proxy_port_check["hint"].as_str().or(Some(
                    "Check routing.port and stop the conflicting listener.",
                )),
            );
        }
        for svc in service_checks.iter().flatten().filter(|s| !s.ok) {
            let message = svc
                .error
                .as_deref()
                .unwrap_or("Service executable check failed");
            summary.issue(
                !svc.sandbox_restricted,
                "SERVICE_PREFLIGHT",
                &format!("{}: {message}", svc.service),
                svc.hint.as_deref(),
            );
        }
        for check in prereq_checks.iter().flatten().filter(|p| !p.ok) {
            let name = check.description.as_ref().unwrap_or(&check.id);
            let selection = check
                .selection
                .as_ref()
                .map(|s| format!("{s} · "))
                .unwrap_or_default();
            let error = check
                .error
                .as_deref()
                .unwrap_or("Prerequisite check failed");
            let issue = summary.issue(
                check.required,
                "PREREQUISITE_FAILED",
                &format!("{selection}{name}: {error}"),
                check.hint.as_deref(),
            );
            issue.check = Some(check.id.clone());
            issue.selection = check.selection.clone();
        }
        for check in prereq_checks
            .iter()
            .flatten()
            .filter(|p| p.ok && p.warning.is_some())
        {
            let name = check.description.as_ref().unwrap_or(&check.id);
            let selection = check
                .selection
                .as_ref()
                .map(|s| format!("{s} · "))
                .unwrap_or_default();
            let warning = check.warning.as_deref().unwrap_or_default();
            let issue = summary.issue(
                false,
                "PREREQUISITE_MAIN_FALLBACK",
                &format!("{selection}{name}: {warning}"),
                check.hint.as_deref(),
            );
            issue.check = Some(check.id.clone());
            issue.selection = check.selection.clone();
        }
        for (code, messages) in [
            ("LINK", &link_warnings),
            ("ENV", &env_warnings),
            ("DETECTION", &detect_warnings),
            ("CONFIG", &config_warnings),
            ("PORTABILITY", &portability_warnings),
            ("USER_CONFIG", &user_config_warnings),
        ] {
            for message in messages {
                summary.issue(false, code, message, None);
            }
        }
        for (code, message) in [
            ("SANDBOX", sandbox_warning),
            ("DNS", wildcard_dns_note),
            (
                "COOKIE_SCOPE",
                cookie_compact_warning.then_some(cookie_advisory).flatten(),
            ),
        ] {
            if let Some(message) = message {
                summary.issue(false, code, &message, None);
            }
        }
        if let Some(files) = missing_env_files_by_env.get(target) {
            summary.issue(
                false,
                "OPTIONAL_ENV_FILES_MISSING",
                &format!("Missing optional environment files: {}", files.join(", ")),
                None,
            );
        }
        if let Some(hint) = fresh_clone_hint {
            summary.issue(
                false,
                "SETUP_PENDING",
                "Some missing environment files have examples.",
                Some(&hint),
            );
        }
        if skill_sync.is_some_and(|s| s.exists && !s.in_sync) {
            summary.issue(
                false,
                "STALE_GUIDE",
                "The runtree guide needs an update.",
                Some("Run `runtree init --agents-only`."),
            );
        }
        summary.print(
            &target_wt.slug,
            target,
            preset_count,
            healthy,
            should_emit_json(json_flag),
        );
    } else {
        let pty_available =
            tokio::task::spawn_blocking(runtree_daemon::pty_manager::probe_pty_available)
                .await
                .unwrap_or(false);
        let socket_info = runtree_core::paths::daemon_socket_path_info().ok();
        let ca_bundle_info = runtree_core::paths::ca_bundle_path()
            .ok()
            .map(|p| (p.to_string_lossy().to_string(), p.is_file()));

        if should_emit_json(json_flag) {
            let mut checks_obj = json!({
                "git": {
                    "ok": git_version.is_some(),
                    "isGitRepo": ctx.is_git_repo,
                    "sandboxRestricted": ctx.git_sandbox_restricted,
                    "mainRepoRoot": ctx.repo_root,
                    "currentWorktree": {
                        "slug": ctx.current_worktree.slug,
                        "isMain": ctx.current_worktree.is_main,
                        "origin": ctx.current_worktree.origin,
                    },
                    "version": git_version,
                },
                "daemon": {
                    "running": daemon_info.is_some(),
                    "sandboxRestricted": daemon_permission_denied.is_some(),
                    "error": daemon_permission_denied,
                    "info": daemon_info,
                },
                "routingProxy": proxy_port_check,
                "processProbe": {
                    "restricted": proc_probe_snap.probe_restricted,
                    "warning": proc_probe_snap.probe_warning,
                },
                "tls": tls_status,
                "wildcardLocalhostDns": {
                    "ok": wildcard_dns_ok,
                    "note": wildcard_dns_note,
                },
                "config": {
                    "ok": config_ok,
                    "path": config_path_str,
                    "sources": sources,
                    "error": config_err.as_ref().map(|e| &e.message),
                    "validPresets": preset_count,
                },
                "linkWarnings": link_warnings,
                "envWarnings": env_warnings,
                "detectWarnings": detect_warnings,
                "configWarnings": config_warnings,
                "portabilityWarnings": portability_warnings,
                "userConfigWarnings": user_config_warnings,
                "missingEnvFilesByEnv": missing_env_files_by_env,
                "missingEnvTemplates": missing_env_templates,
                "envErrorsByEnv": env_errors_by_env,
                "unconfiguredEnvs": unconfigured_envs,
                "freshCloneHint": fresh_clone_hint,
                "cookieScope": cookie_advisory,
                "agentSkill": skill_sync,
            });
            if let Some(err) = &config_err {
                checks_obj["config"]["diagnostic"] = json!(err);
            }
            if !env_error_details.is_empty() {
                checks_obj["envErrorDetailsByEnv"] = json!(env_error_details);
            }
            if let Some(ref svc_list) = service_checks
                && let Some(map) = checks_obj.as_object_mut()
            {
                map.insert("services".into(), serde_json::to_value(svc_list).unwrap());
            }
            if let Some(ref prereq_list) = prereq_checks
                && let Some(map) = checks_obj.as_object_mut()
            {
                map.insert(
                    "prerequisites".into(),
                    serde_json::to_value(prereq_list).unwrap(),
                );
            }
            let mut runtime_json = serde_json::to_value(&runtime_env).unwrap_or_else(|_| json!({}));
            if let Some(map) = runtime_json.as_object_mut() {
                map.insert("ptyAvailable".into(), json!(pty_available));
                if let Some((ref sp, fb)) = socket_info {
                    map.insert("socketPath".into(), json!(sp.to_string_lossy().to_string()));
                    map.insert("socketFallback".into(), json!(fb));
                } else {
                    map.insert("socketFallback".into(), json!(false));
                }
                if let Some((ref cbp, exists)) = ca_bundle_info {
                    map.insert("caBundlePath".into(), json!(cbp));
                    map.insert("caBundleExists".into(), json!(exists));
                } else {
                    map.insert("caBundleExists".into(), json!(false));
                }
            }
            print_json_status(
                healthy,
                json!({
                    "version": VERSION,
                    "healthy": healthy,
                    "isGitRepo": ctx.is_git_repo,
                    "runtime": runtime_json,
                    "sandboxRestricted": sandbox_restricted,
                    "sandboxWarning": sandbox_warning,
                    "zeroExternalDependencies": true,
                    "checks": checks_obj,
                }),
                &[],
            );
        } else {
            outln!("runtree doctor (v{VERSION})");
            outln!(
                "  {} git: {}{}",
                if git_version.is_some() && ctx.is_git_repo && !ctx.git_sandbox_restricted {
                    "✓"
                } else if ctx.git_sandbox_restricted {
                    "!"
                } else {
                    "○"
                },
                git_version
                    .as_deref()
                    .unwrap_or("missing (optional in single-folder mode)"),
                if ctx.git_sandbox_restricted {
                    " (linked worktree; main .git blocked by sandbox)"
                } else if !ctx.is_git_repo {
                    " (non-git workspace)"
                } else {
                    ""
                }
            );
            outln!(
                "  proxy bind: {}{}",
                runtime_env.effective_bind,
                runtime_env
                    .public_url
                    .as_ref()
                    .map(|u| format!(", preview: {u}"))
                    .unwrap_or_default()
            );
            outln!(
                "  runtime: pty={}{}",
                if pty_available {
                    "available"
                } else {
                    "unavailable (pipe fallback)"
                },
                socket_info
                    .as_ref()
                    .map(|(p, fb)| if *fb {
                        format!(", socket={} (short fallback)", p.display())
                    } else {
                        format!(", socket={}", p.display())
                    })
                    .unwrap_or_default()
            );
            if let Some((ref bundle_path, exists)) = ca_bundle_info
                && exists
            {
                outln!("  ca bundle: {bundle_path}");
            }
            outln!(
                "  {} daemon: {}",
                if daemon_info.is_some() {
                    "✓"
                } else if daemon_permission_denied.is_some() {
                    "!"
                } else {
                    "○"
                },
                daemon_info
                    .as_ref()
                    .map(|d| format!(
                        "running (PID {}, {} panes, {} routes)",
                        d.pid, d.pane_count, d.route_count
                    ))
                    .or_else(|| {
                        daemon_permission_denied
                            .as_ref()
                            .map(|e| format!("permission denied ({e} — sandboxed shell?)"))
                    })
                    .unwrap_or_else(|| "idle (auto-starts on `runtree start` or `runtree`)".into())
            );
            if proxy_port_conflict {
                if let Some(hint) = proxy_port_check["hint"].as_str() {
                    outln!(
                        "  ✖ {}. {hint}",
                        proxy_port_check["error"]
                            .as_str()
                            .unwrap_or("Proxy conflict")
                    );
                } else {
                    outln!(
                        "  ✖ routing proxy port is already in use by another process — configure a different `routing.port`"
                    );
                }
            } else if proxy_permission_denied {
                let status_str = proxy_port_check
                    .get("status")
                    .and_then(|v| v.as_str())
                    .unwrap_or("permission_denied");
                if status_str == "unverified_in_use" {
                    outln!(
                        "  ! routing proxy port is in use (unverified — daemon socket blocked by sandbox; re-run unsandboxed to confirm)"
                    );
                } else {
                    outln!("  ! routing proxy port probe blocked by sandbox/OS permissions");
                }
            }
            outln!(
                "  {} config: {}",
                if config_ok { "✓" } else { "✖" },
                config_err
                    .as_ref()
                    .map(|e| e.message.as_str())
                    .or(config_path_str.as_deref())
                    .unwrap_or("not found")
            );
            if config_ok {
                outln!("  ✓ Valid presets: {preset_count}");
            } else if let Some(hint) = config_err.as_ref().and_then(|e| e.hint.as_deref()) {
                outln!("    → {hint}");
            }
            init::print_paths(&sources);
            if let Some(ref note) = wildcard_dns_note {
                outln!("  i dns: {note}");
            }
            if let Some(ref note) = cookie_advisory {
                outln!("  i cookies: {note}");
            }
            if let Some(ref svc_list) = service_checks {
                outln!(
                    "  Service setup checks ({}):",
                    service_check_env.as_deref().unwrap_or("default")
                );
                for s in svc_list {
                    if s.ok {
                        let ver = s
                            .reuse
                            .as_deref()
                            .map(|v| format!(" ({v})"))
                            .unwrap_or_default();
                        let p = s.resolved_path.as_deref().unwrap_or(&s.binary);
                        outln!("    ✓ {:<14} -> {p}{ver}", s.service);
                        if let Some(hint) = &s.hint {
                            outln!("      {hint}");
                        }
                    } else if s.sandbox_restricted {
                        outln!(
                            "    ! {:<14} -> {}",
                            s.service,
                            s.error
                                .as_deref()
                                .unwrap_or("blocked by sandbox permissions")
                        );
                    } else {
                        outln!(
                            "    ✖ {:<14} -> {}",
                            s.service,
                            s.error.as_deref().unwrap_or("binary check failed")
                        );
                        if let Some(hint) = &s.hint {
                            outln!("      {hint}");
                        }
                    }
                }
            }
            if let Some(ref prereq_list) = prereq_checks {
                outln!("  prerequisites:");
                for p in prereq_list {
                    if p.status == "skipped" {
                        outln!(
                            "    ○ {:<14} skipped ({})",
                            p.id,
                            p.hint.as_deref().unwrap_or("reused external service")
                        );
                    } else if p.ok {
                        if let Some(ref warn) = p.warning {
                            outln!("    ! {:<14} ok ({}ms) — {warn}", p.id, p.duration_ms);
                            if let Some(ref hint) = p.hint {
                                outln!("        hint: {hint}");
                            }
                        } else {
                            outln!("    ✓ {:<14} ok ({}ms)", p.id, p.duration_ms);
                        }
                    } else {
                        let icon = if p.required { "✖" } else { "!" };
                        outln!(
                            "    {icon} {:<14} {}",
                            p.selection
                                .as_ref()
                                .map_or_else(|| p.id.clone(), |s| format!("{s} · {}", p.id)),
                            p.error.as_deref().unwrap_or("prerequisite check failed")
                        );
                        if let Some(ref hint) = p.hint {
                            outln!("        hint: {hint}");
                        }
                    }
                }
            }
            if let Some(warn) = sandbox_warning {
                outln!("  ! sandbox: {warn}");
            }
            for w in &link_warnings {
                outln!("  ! link warning: {w}");
            }
            for w in &env_warnings {
                outln!("  ! env warning: {w}");
            }
            for w in &detect_warnings {
                outln!("  ! detect warning: {w}");
            }
            for w in &config_warnings {
                outln!("  ! config warning: {w}");
            }
            for w in &portability_warnings {
                outln!("  ! portability warning: {w}");
            }
            for w in &user_config_warnings {
                outln!("  ! user config warning: {w}");
            }
            for (dst, tpl) in &missing_env_templates {
                outln!(
                    "  i `{dst}` is missing. Use `runtree wt setup --from-example` to create it from `{tpl}`."
                );
            }
            for (env_k, files) in &missing_env_files_by_env {
                outln!(
                    "  i Missing optional environment files ({env_k}): {}",
                    files.join(", ")
                );
            }
            if let Some(ref hint) = fresh_clone_hint {
                outln!("  → {hint}");
            }
            for (env_k, err_msg) in &env_errors_by_env {
                let icon = if service_check_env.as_deref() == Some(env_k.as_str()) {
                    "✖"
                } else {
                    "i"
                };
                outln!("  {icon} Environment error ({env_k}): {err_msg}");
                if let Some(hint) = env_error_details.get(env_k).and_then(|e| e.hint.as_deref()) {
                    outln!("    → {hint}");
                }
            }
            for (env_k, info) in &unconfigured_envs {
                let msg = info
                    .get("message")
                    .and_then(|v| v.as_str())
                    .unwrap_or("missing environment settings");
                outln!("  i {env_k}: {msg}. Check this preset with `runtree doctor -p {env_k}`.");
            }
            if let Some(sk) = skill_sync
                && sk.exists
                && !sk.in_sync
            {
                outln!("  ! Update {} with `runtree init --agents-only`.", sk.path);
            }
        }
    }

    Ok(if healthy {
        ExitCode::Ok
    } else {
        ExitCode::GeneralError
    })
}
