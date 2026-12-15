use chrono::Utc;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use runtree_protocol::{
    DaemonInfo, DeploymentKey, DeploymentStatus, PaneInfo, PaneKind, RepoContext, RepoStatusSnapshot,
    ResolvedDeployment, ResolvedService, RouteInfo, RuntreeConfig, RuntreeResult, ServiceOrigin,
    ServiceRuntimeStatus, ServiceScope, ServiceState, WorktreeStatusGroup, ExitCode, RouteMode, RuntreeError,
};

use crate::config::{LoadedConfig, load_config};
use crate::process_probe::{
    SystemProcessSnapshot, matches_process_pattern, tcp_probe_sync,
};
use crate::resolver::{
    ResolveOptions, extract_live_allocated_ports, get_default_env_name, resolve_deployment,
};
use crate::state::{load_shared_state, shared_service_key};

/// Optional pre-filter applied before resolving worktrees/deployments inside
/// `build_workspace_snapshot` (avoids loading unrelated worktrees for targeted queries).
#[derive(Debug, Clone, Default)]
pub struct StatusSnapshotFilter {
    pub worktree_slug: Option<String>,
    pub env_name: Option<String>,
    pub active_only: bool,
    /// An open TUI must discard stale action inputs even if its last config disappears.
    pub allow_empty_workspace: bool,
}

/// Runtime signals shared by targeted operations and repository-wide observation.
/// Keep all managed process trees out of external detection, but only match panes
/// from this repository (deployment IDs alone are not globally unique).
pub struct RuntimeSnapshot {
    sys_snap: SystemProcessSnapshot,
    managed_pid_tree: BTreeSet<u32>,
    panes_by_svc: BTreeMap<(DeploymentKey, String), Vec<PaneInfo>>,
    routes_by_svc: BTreeMap<(String, String, String, String), RouteInfo>,
    shared_owners: BTreeMap<String, Vec<String>>,
}

impl RuntimeSnapshot {
    pub fn process_probe(&self) -> &SystemProcessSnapshot {
        &self.sys_snap
    }

    /// Use the same ownership and detection rules as start. Never include a
    /// process command line in diagnostics: argv can contain credentials.
    pub fn external_services(&self, resolved: &ResolvedDeployment) -> BTreeMap<String, String> {
        self.evaluate(resolved).services.into_iter()
            .filter(|s| s.origin == ServiceOrigin::External)
            .map(|s| {
                let description = match (s.pid, s.port) {
                    (Some(pid), Some(port)) => format!("external PID {pid} on :{port}"),
                    (_, Some(port)) => format!("external listener on :{port}"),
                    (Some(pid), _) => format!("external PID {pid}"),
                    _ => "external process".into(),
                };
                (s.id, description)
            }).collect()
    }

    pub fn capture(
        config: &RuntreeConfig,
        repo_root: &str,
        panes: &[PaneInfo],
        routes: &[RouteInfo],
    ) -> Self {
        Self::from_configs(std::iter::once(config), repo_root, panes, routes)
    }

    fn from_configs<'a>(
        configs: impl Iterator<Item = &'a RuntreeConfig>,
        repo_root: &str,
        panes: &[PaneInfo],
        routes: &[RouteInfo],
    ) -> Self {
        let needs_sys_probe = panes.iter().any(|p| p.running)
            || configs.flat_map(|cfg| cfg.services.values()).any(|s| s.detect.is_some());
        let sys_snap = if needs_sys_probe {
            SystemProcessSnapshot::capture()
        } else {
            SystemProcessSnapshot::default()
        };
        let managed_root_pids: Vec<u32> = panes
            .iter()
            .filter(|p| p.running)
            .filter_map(|p| p.pid)
            .collect();
        let managed_pid_tree = sys_snap.collect_descendants(&managed_root_pids);
        let mut panes_by_svc: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for p in panes.iter().filter(|p| p.repo_root == repo_root) {
            panes_by_svc
                .entry((p.deployment_key(), p.service_id.clone()))
                .or_default()
                .push(p.clone());
        }
        let mut routes_by_svc = BTreeMap::new();
        for r in routes.iter().filter(|r| r.repo_root == repo_root) {
            routes_by_svc
                .entry((
                    r.repo_root.clone(),
                    r.worktree_slug.clone(),
                    r.env_name.clone(),
                    r.service_id.clone(),
                ))
                .or_insert_with(|| r.clone());
        }
        Self {
            sys_snap,
            managed_pid_tree,
            panes_by_svc,
            routes_by_svc,
            shared_owners: load_shared_state().unwrap_or_default().shared_owners,
        }
    }

    pub fn evaluate(&self, resolved: &ResolvedDeployment) -> DeploymentStatus {
        evaluate_deployment_status(
            resolved,
            &self.panes_by_svc,
            &self.routes_by_svc,
            &self.sys_snap,
            &self.managed_pid_tree,
            &self.shared_owners,
        )
    }

    /// Resolve ownership before assigning ports. A single observed listener
    /// cannot identify multiple dynamic endpoints or install a proxy route.
    pub fn external_ports(
        initial: &ResolvedDeployment,
        observed: &DeploymentStatus,
        inputs: &mut ResolveOptions,
        selected: impl Fn(&str) -> bool,
    ) -> RuntreeResult<()> {
        for (svc, status) in initial.services.iter().zip(&observed.services) {
            if status.origin != ServiceOrigin::External || !selected(&svc.id) { continue; }
            let port = status.port;
            let conflict = |reason: &str| RuntreeError::new("EXTERNAL_ENDPOINT_CONFLICT",
                format!("Cannot reuse `{}`: {reason}", svc.id), ExitCode::Conflict)
                .with_detail("service", serde_json::json!(svc.id))
                .with_detail("detectedPort", serde_json::json!(port))
                .with_hint("Use detect.port with one direct route or named port, declare fixed ports, or run `runtree start --no-reuse`.");
            let dynamic = svc.named_ports.iter().filter(|(_, p)| p.is_none()).collect::<Vec<_>>();
            if let Some(route) = &svc.route {
                if route.mode == RouteMode::Proxy {
                    return Err(conflict("external processes have no managed proxy route; use route.mode: direct"));
                }
                let port = port.ok_or_else(|| conflict("no unique listening port"))?;
                if route.app_port.is_some_and(|fixed| fixed != port) || !dynamic.is_empty() {
                    return Err(conflict("the listener does not identify all route and named ports"));
                }
                inputs.allocated_ports.insert(svc.id.clone(), port);
            } else if !dynamic.is_empty() {
                let port = port.ok_or_else(|| conflict("no unique listening port"))?;
                if svc.named_ports.len() != 1 {
                    return Err(conflict("cannot infer a dynamic port among multiple named ports"));
                }
                inputs.allocated_named_ports.insert((svc.id.clone(), dynamic[0].0.clone()), port);
            } else if !svc.named_ports.is_empty() && port.is_some()
                && !svc.named_ports.values().any(|fixed| *fixed == port) {
                return Err(conflict("the detected listener does not match the declared ports"));
            }
        }
        Ok(())
    }
}

/// Keep the action inputs alongside, but never serialized into, the public status.
/// Key by checkout path so changes to Git's worktree order cannot retarget actions.
pub struct WorkspaceSnapshot {
    pub status: RepoStatusSnapshot,
    pub configs: BTreeMap<String, LoadedConfig>,
}

/// Discover config independently for each Git checkout, then sample the daemon
/// and OS signals once. Observation never runs bootstrap commands or `envCommand`.
pub fn build_workspace_snapshot(
    ctx: &RepoContext,
    explicit_config: Option<&Path>,
    daemon_info: Option<&DaemonInfo>,
    panes: &[PaneInfo],
    routes: &[RouteInfo],
    filter: &StatusSnapshotFilter,
) -> RuntreeResult<WorkspaceSnapshot> {
    let mut configs = BTreeMap::new();
    let mut worktree_groups = Vec::new();
    for wt in &ctx.worktrees {
        if filter.worktree_slug.as_ref().is_some_and(|slug| slug != &wt.slug)
            || (!wt.is_main && (wt.is_prunable || !Path::new(&wt.path).is_dir()))
        {
            continue;
        }
        let mut group = WorktreeStatusGroup {
            worktree: wt.clone(),
            config_path: None,
            config_error: None,
            project: None,
            default_env: None,
            available_envs: vec![],
            deployments: vec![],
            has_active_deployments: false,
        };
        match load_config(Path::new(&wt.path), Path::new(&ctx.repo_root), explicit_config) {
            Ok(loaded) => {
                group.config_path = Some(loaded.config_path.to_string_lossy().into_owned());
                group.project = Some(loaded.config.project.clone());
                group.default_env = Some(get_default_env_name(&loaded.config));
                group.available_envs = loaded.config.environments.keys().cloned().collect();
                configs.insert(wt.path.clone(), loaded);
            }
            Err(err) if filter.worktree_slug.is_some() => return Err(err),
            Err(err) => group.config_error = Some(err),
        }
        worktree_groups.push(group);
    }
    let runtime = RuntimeSnapshot::from_configs(
        configs.values().map(|loaded| &loaded.config),
        &ctx.repo_root,
        panes,
        routes,
    );
    let mut active_deployment_count = 0;
    for group in &mut worktree_groups {
        let wt = &group.worktree;
        let Some(loaded) = configs.get(&wt.path) else { continue };
        let config = &loaded.config;
        // Include exited panes too: their logs and cleanup remain available until stop.
        let mut envs_to_check: BTreeSet<String> = BTreeSet::new();
        if let Some(ref wanted_env) = filter.env_name {
            envs_to_check.insert(wanted_env.clone());
        } else {
            envs_to_check.insert(get_default_env_name(config));
            for p in panes.iter().filter(|p| p.repo_root == ctx.repo_root) {
                // A shared pane belongs to its original launcher, even after that
                // worktree has stopped. Other owners may have no local panes.
                let owns_shared = p.scope == ServiceScope::Shared
                    && runtime.shared_owners
                        .get(&shared_service_key(&ctx.repo_root, &p.env_name, &p.service_id))
                        .is_some_and(|owners| owners.contains(&format!("{}@{}", wt.slug, p.env_name)));
                if p.worktree_slug == wt.slug || owns_shared {
                    envs_to_check.insert(p.env_name.clone());
                }
            }
        }

        for env_name in envs_to_check {
            if !config.environments.contains_key(&env_name) {
                continue;
            }
            let (live_route_ports, live_named_ports) = extract_live_allocated_ports(
                config,
                &ctx.repo_root,
                &wt.slug,
                &env_name,
                panes,
                routes,
            );
            let mut inputs = ResolveOptions {
                allocated_ports: live_route_ports,
                allocated_named_ports: live_named_ports,
                allow_missing_required_env: true,
                ..Default::default()
            };
            let resolved = match resolve_deployment(config, wt, &env_name, &ctx.repo_root, &inputs) {
                Ok(resolved) => resolved,
                Err(err) if filter.worktree_slug.is_some() => return Err(err),
                Err(err) => {
                    group.config_error = Some(err);
                    continue;
                }
            };
            let previous = (inputs.allocated_ports.len(), inputs.allocated_named_ports.len());
            // Observation must remain available even for a non-reusable endpoint.
            let observed = runtime.evaluate(&resolved);
            for svc in observed.services.iter().filter(|s| s.origin == ServiceOrigin::External) {
                let _ = RuntimeSnapshot::external_ports(&resolved, &observed, &mut inputs, |id| id == svc.id);
            }
            let dep_status = if previous != (inputs.allocated_ports.len(), inputs.allocated_named_ports.len()) {
                runtime.evaluate(&resolve_deployment(config, wt, &env_name, &ctx.repo_root, &inputs)?)
            } else { observed };
            if dep_status.active {
                active_deployment_count += 1;
                group.has_active_deployments = true;
            }
            if !filter.active_only || dep_status.active {
                group.deployments.push(dep_status);
            }
        }
        group.deployments.sort_by_key(|dep| !dep.active);
    }

    // Keep the legacy top-level summary for callers with one configuration.
    // It is informational only; actions always use the selected group's config.
    let primary = worktree_groups.iter()
        .filter(|g| g.config_path.is_some())
        .min_by_key(|g| (g.worktree.path != ctx.current_worktree_path, !g.has_active_deployments));
    if primary.is_none() && !filter.allow_empty_workspace {
        return Err(worktree_groups.into_iter()
            .filter_map(|g| g.config_error)
            .min_by_key(|err| err.code == "CONFIG_NOT_FOUND")
            .unwrap_or_else(|| runtree_protocol::RuntreeError::new(
                "WORKTREE_NOT_FOUND", "Worktree is no longer available", runtree_protocol::ExitCode::NotFound,
            ).with_hint("Run `runtree wt list` to see available checkouts.")));
    }
    let project = primary.and_then(|g| g.project.clone()).unwrap_or_else(|| ctx.repo_name.clone());
    let config_path = primary.and_then(|g| g.config_path.clone()).unwrap_or_default();
    let default_env = primary.and_then(|g| g.default_env.clone()).unwrap_or_default();
    let available_envs = primary.map(|g| g.available_envs.clone()).unwrap_or_default();
    let routing_port = primary.map(|g| configs[&g.worktree.path].config.routing.effective_port());
    if filter.active_only {
        worktree_groups.retain(|group| group.has_active_deployments);
    }
    // Parser diagnostics may include literal values from a sibling's local config.
    // Keep details on the explicit, targeted error path only.
    for group in &mut worktree_groups {
        if let Some(err) = &mut group.config_error {
            err.message = if err.code == "CONFIG_NOT_FOUND" {
                "Not configured".into()
            } else {
                format!("{}: run `runtree status -w {}` for details", err.code, group.worktree.slug)
            };
            err.hint = None;
            err.details = None;
        }
    }
    let proxy_url = daemon_info.and_then(|d| {
        if d.proxy_listening {
            let port = d.proxy_port.or(routing_port)?;
            let scheme = if d.proxy_https { "https" } else { "http" };
            let bind = d.proxy_bind.as_deref().unwrap_or("127.0.0.1");
            Some(format!("{scheme}://{bind}:{port}"))
        } else {
            None
        }
    });

    let status = RepoStatusSnapshot {
        project,
        repo_root: ctx.repo_root.clone(),
        config_path,
        default_env,
        available_envs,
        daemon_running: daemon_info.is_some(),
        daemon_pid: daemon_info.map(|d| d.pid),
        proxy_listening: daemon_info.map(|d| d.proxy_listening).unwrap_or(false),
        proxy_url,
        worktrees: worktree_groups,
        active_deployment_count,
        shared_owners: runtime.shared_owners,
        checked_at: Utc::now().to_rfc3339(),
    };
    Ok(WorkspaceSnapshot { status, configs })
}

pub fn evaluate_deployment_status(
    resolved: &ResolvedDeployment,
    panes_by_svc: &BTreeMap<(DeploymentKey, String), Vec<PaneInfo>>,
    routes_by_svc: &BTreeMap<(String, String, String, String), RouteInfo>,
    sys_snap: &SystemProcessSnapshot,
    managed_pid_tree: &BTreeSet<u32>,
    shared_owners_map: &BTreeMap<String, Vec<String>>,
) -> DeploymentStatus {
    let mut svc_statuses = Vec::new();
    let mut running_count = 0usize;

    for svc in &resolved.services {
        let effective_dep_id = match svc.scope {
            ServiceScope::Shared => resolved.shared_deployment_id.clone(),
            ServiceScope::Worktree => resolved.deployment_id.clone(),
        };
        let status = evaluate_service_status(
            resolved,
            svc,
            &effective_dep_id,
            panes_by_svc,
            routes_by_svc,
            sys_snap,
            managed_pid_tree,
            shared_owners_map,
        );
        if matches!(status.state, ServiceState::Running | ServiceState::External) {
            running_count += 1;
        }
        svc_statuses.push(status);
    }

    // A deployment counts as active if any worktree-scoped service is running/starting
    // (or if all services are shared and at least one is managed by runtree for this owner).
    let owner_tag = format!("{}@{}", resolved.worktree.slug, resolved.env_name);
    let has_active_worktree_svc = svc_statuses.iter().any(|s| {
        s.scope == ServiceScope::Worktree
            && matches!(
                s.state,
                ServiceState::Running
                    | ServiceState::Starting
                    | ServiceState::External
                    | ServiceState::Unhealthy
            )
    });
    let owns_active_shared = svc_statuses.iter().any(|s| {
        s.scope == ServiceScope::Shared
            && s.origin == ServiceOrigin::Runtree
            && s.shared_owners
                .as_ref()
                .map(|owners| owners.iter().any(|o| o == &owner_tag))
                .unwrap_or(false)
    });
    let active = has_active_worktree_svc || owns_active_shared;

    DeploymentStatus {
        worktree_slug: resolved.worktree.slug.clone(),
        worktree_path: resolved.worktree.path.clone(),
        branch: resolved.worktree.branch.clone(),
        origin: resolved.worktree.origin,
        is_main: resolved.worktree.is_main,
        env_name: resolved.env_name.clone(),
        active,
        deployment_id: resolved.deployment_id.clone(),
        running_count,
        total_count: resolved.services.len(),
        services: svc_statuses,
        links: resolved.links.clone(),
        missing_required_env_files: resolved.missing_required_env_files.clone(),
        missing_required_env_vars: resolved.missing_required_env_vars.clone(),
    }
}

#[allow(clippy::too_many_arguments)]
fn evaluate_service_status(
    resolved: &ResolvedDeployment,
    svc: &ResolvedService,
    effective_dep_id: &str,
    panes_by_svc: &BTreeMap<(DeploymentKey, String), Vec<PaneInfo>>,
    routes_by_svc: &BTreeMap<(String, String, String, String), RouteInfo>,
    sys_snap: &SystemProcessSnapshot,
    managed_pid_tree: &BTreeSet<u32>,
    shared_owners_map: &BTreeMap<String, Vec<String>>,
) -> ServiceRuntimeStatus {
    let svc_panes = panes_by_svc
        .get(&(DeploymentKey::new(&resolved.repo_root, &resolved.env_name, &resolved.worktree.path, svc.scope), svc.id.clone()))
        .cloned()
        .unwrap_or_default();

    let runner_pane = svc_panes
        .iter()
        .find(|p| p.kind == PaneKind::Runner)
        .or_else(|| svc_panes.first());

    let route_info = routes_by_svc.get(&(
        resolved.repo_root.clone(),
        resolved.worktree.slug.clone(),
        resolved.env_name.clone(),
        svc.id.clone(),
    ));

    let shared_owners = if svc.scope == ServiceScope::Shared {
        let key = shared_service_key(&resolved.repo_root, &resolved.env_name, &svc.id);
        shared_owners_map.get(&key).cloned()
    } else {
        None
    };

    // Signal 1: Managed by runtree-daemon PTY
    if let Some(rp) = runner_pane {
        if rp.running {
            let mut port = route_info
                .map(|r| r.target_port)
                .or(rp.route_port)
                .or_else(|| rp.allocated_ports.values().next().copied());
            if port.is_none() {
                if let Some(pid) = rp.pid {
                    port = sys_snap.find_listening_port_for_tree(pid);
                }
            }
            let live_named_ports = if !rp.allocated_ports.is_empty() {
                rp.allocated_ports.clone()
            } else {
                svc.allocated_ports.clone()
            };

            let state = if rp.health == Some(runtree_protocol::ServiceHealthState::Unhealthy) {
                ServiceState::Unhealthy
            } else {
                ServiceState::Running
            };
            let rp_pid = rp.pid;
            let rp_health = rp.health;
            let rp_consecutive_failures = rp.consecutive_failures;
            let rp_last_healthy_at = rp.last_healthy_at.clone();
            let rp_last_health_error = rp.last_health_error.clone();
            let rp_restart_count = rp.restart_count;

            return ServiceRuntimeStatus {
                id: svc.id.clone(),
                scope: svc.scope,
                layout: svc.layout,
                state,
                origin: ServiceOrigin::Runtree,
                pid: rp_pid,
                port,
                allocated_ports: live_named_ports,
                url: route_info
                    .map(|r| r.url.clone())
                    .or_else(|| svc.route.as_ref().map(|r| r.url.clone())),
                origin_url: svc.route.as_ref().map(|r| r.origin.clone()),
                hostname: route_info
                    .map(|r| r.hostname.clone())
                    .or_else(|| svc.route.as_ref().map(|r| r.hostname.clone())),
                deployment_id: effective_dep_id.to_string(),
                panes: svc_panes,
                external_command: None,
                shared_owners,
                links: svc.links.clone(),
                health: rp_health,
                consecutive_failures: rp_consecutive_failures,
                last_healthy_at: rp_last_healthy_at,
                last_health_error: rp_last_health_error,
                restart_count: rp_restart_count,
            };
        }
    }

    // Signal 2 & 3: Detect externally started process (never matches our own managed PID tree)
    if let Some((ext_pid, ext_port, _)) =
        detect_external_service(svc, sys_snap, managed_pid_tree)
    {
        let direct = svc.route.as_ref().filter(|r| r.mode == RouteMode::Direct
            && ext_port.is_some() && r.allocated_port == ext_port);
        return ServiceRuntimeStatus {
            id: svc.id.clone(),
            scope: svc.scope,
            layout: svc.layout,
            state: ServiceState::External,
            origin: ServiceOrigin::External,
            pid: ext_pid,
            port: ext_port,
            allocated_ports: svc.allocated_ports.clone(),
            url: direct.map(|r| r.url.clone()),
            origin_url: direct.map(|r| r.origin.clone()),
            hostname: direct.map(|r| r.hostname.clone()),
            deployment_id: effective_dep_id.to_string(),
            panes: svc_panes,
            external_command: ext_pid.map(|pid| format!("external PID {pid}")),
            shared_owners,
            links: if svc.route.is_some() && direct.is_none() { Vec::new() } else { svc.links.clone() },
            health: None,
            consecutive_failures: 0,
            last_healthy_at: None,
            last_health_error: None,
            restart_count: 0,
        };
    }

    // Stopped
    let stopped_restarts = runner_pane.map(|p| p.restart_count).unwrap_or(0);
    ServiceRuntimeStatus {
        id: svc.id.clone(),
        scope: svc.scope,
        layout: svc.layout,
        state: ServiceState::Stopped,
        origin: ServiceOrigin::None,
        pid: None,
        port: None,
        allocated_ports: BTreeMap::new(),
        url: svc.route.as_ref().map(|r| r.url.clone()),
        origin_url: svc.route.as_ref().map(|r| r.origin.clone()),
        hostname: svc.route.as_ref().map(|r| r.hostname.clone()),
        deployment_id: effective_dep_id.to_string(),
        panes: svc_panes,
        external_command: None,
        shared_owners,
        links: svc.links.clone(),
        health: None,
        consecutive_failures: 0,
        last_healthy_at: None,
        last_health_error: None,
        restart_count: stopped_restarts,
    }
}

pub fn detect_external_service(
    svc: &ResolvedService,
    sys_snap: &SystemProcessSnapshot,
    managed_pid_tree: &BTreeSet<u32>,
) -> Option<(Option<u32>, Option<u16>, Option<String>)> {
    let rule = svc.detect.as_ref()?;
    let detect_proc = rule.process.as_deref();
    let match_cwd = rule.match_cwd;
    if let Some(port) = rule.port {
        for listener in &sys_snap.listeners {
            if listener.port != port || managed_pid_tree.contains(&listener.pid) {
                continue;
            }
            let proc_info = sys_snap.processes.get(&listener.pid);
            let cmd = proc_info
                .map(|p| p.command.clone())
                .unwrap_or_else(|| listener.process_name.clone());

            if let Some(pat) = detect_proc {
                if !matches_process_pattern(&cmd, pat) {
                    continue;
                }
            }
            if match_cwd {
                let cwd_ok = proc_info
                    .and_then(|p| p.cwd.as_deref())
                    .map(|c| c == svc.cwd || c.starts_with(&format!("{}/", svc.cwd)))
                    .unwrap_or(false);
                if !cwd_ok {
                    continue;
                }
            }
            return Some((Some(listener.pid), Some(port), Some(cmd)));
        }

        // A TCP connection alone cannot prove identity or disprove managed ownership.
        if svc.scope == ServiceScope::Shared && detect_proc.is_none() && !match_cwd
            && managed_pid_tree.is_empty()
            && !sys_snap.listeners.iter().any(|l| l.port == port)
            && tcp_probe_sync(&format!("127.0.0.1:{port}"), 120) {
            return Some((None, Some(port), Some(format!("external listener :{port}"))));
        }
        return None;
    }

    // Process-only detection (e.g. background queue workers without a listening TCP port):
    // match by `detect.process` (+ `matchCwd`).
    if let Some(pat) = detect_proc {
        for proc_info in sys_snap.processes.values() {
            if managed_pid_tree.contains(&proc_info.pid) {
                continue;
            }
            if !matches_process_pattern(&proc_info.command, pat) {
                continue;
            }
            if match_cwd {
                let cwd_ok = proc_info
                    .cwd
                    .as_deref()
                    .map(|c| c == svc.cwd || c.starts_with(&format!("{}/", svc.cwd)))
                    .unwrap_or(false);
                if !cwd_ok {
                    continue;
                }
            }
            let ports = sys_snap.find_all_listening_ports_for_tree(proc_info.pid);
            let port = (ports.len() == 1).then(|| ports[0]);
            return Some((Some(proc_info.pid), port, Some(proc_info.command.clone())));
        }
    }

    None
}
