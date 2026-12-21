//! Resolve a user action against a run, without starting a daemon or a service.
use crate::{client::DaemonClient, orchestrator::resolve_env_commands_for_config};
use runtree_core::{
    detector::RuntimeSnapshot,
    resolver::{
        EnvironmentTrace, ResolveOptions, extract_live_allocated_ports, planned_route_overrides,
        resolve_inputs,
    },
};
use runtree_protocol::{ResolvedDeployment, RuntreeConfig, RuntreeResult, WorktreeInfo};

/// Service shells and exec see final environment overrides for managed routes.
/// Tasks, links and checks use configured values with live endpoint bindings.
pub async fn resolve_service_context(
    config: &RuntreeConfig,
    repo_root: &str,
    wt: &WorktreeInfo,
    selector: &str,
    refresh: bool,
    configured: bool,
) -> RuntreeResult<ResolvedDeployment> {
    resolve_service_context_inner(
        config, repo_root, wt, selector, refresh, configured, false, None,
    )
    .await
}

/// Inspection variant (`runtree env [--explain]`) that also overlays planned route
/// overrides (including symbolic `<svc-port>` previews) when tracing provenance (`--explain`)
/// for stopped managed services with `configured == false`. Plain `runtree env` keeps
/// concrete configured values until the service has a live allocated port.
pub async fn resolve_service_context_with_trace(
    config: &RuntreeConfig,
    repo_root: &str,
    wt: &WorktreeInfo,
    selector: &str,
    refresh: bool,
    configured: bool,
    trace: Option<&mut EnvironmentTrace>,
) -> RuntreeResult<ResolvedDeployment> {
    let include_planned = trace.is_some();
    resolve_service_context_inner(
        config,
        repo_root,
        wt,
        selector,
        refresh,
        configured,
        include_planned,
        trace,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn resolve_service_context_inner(
    config: &RuntreeConfig,
    repo_root: &str,
    wt: &WorktreeInfo,
    selector: &str,
    refresh: bool,
    configured: bool,
    include_planned_route_overrides: bool,
    mut trace: Option<&mut EnvironmentTrace>,
) -> RuntreeResult<ResolvedDeployment> {
    let mut client = DaemonClient::try_connect().await?;
    let (panes, routes) = match &mut client {
        Some(c) => (c.list_panes().await?, c.list_routes().await?),
        None => (vec![], vec![]),
    };
    let (allocated_ports, allocated_named_ports) =
        extract_live_allocated_ports(config, repo_root, &wt.path, selector, &panes, &routes);
    // External direct routes may be added below. They supply a port, but
    // runtree never injected PORT/HOST into the external process.
    let managed: std::collections::BTreeSet<_> = allocated_ports.keys().cloned().collect();
    let (env_command_values, missing_env_commands) = resolve_env_commands_for_config(
        config,
        repo_root,
        wt,
        selector,
        refresh,
        false,
        client.as_mut(),
    )
    .await?;
    let mut inputs = ResolveOptions {
        allocated_ports,
        allocated_named_ports,
        env_command_values,
        missing_env_commands,
        ..Default::default()
    };
    let mut resolved = resolve_inputs(
        config,
        wt,
        selector,
        repo_root,
        &inputs,
        None,
        trace.as_deref_mut(),
    )?;
    let mut external_reused = std::collections::BTreeSet::new();
    if resolved.services.iter().any(|svc| svc.detect.is_some()) {
        let observed =
            RuntimeSnapshot::capture(config, repo_root, &panes, &routes).evaluate(&resolved);
        for st in &observed.services {
            if st.origin == runtree_protocol::ServiceOrigin::External {
                external_reused.insert(st.id.clone());
            }
        }
        RuntimeSnapshot::external_ports(&resolved, &observed, &mut inputs, |_| true)?;
        resolved = resolve_inputs(
            config,
            wt,
            selector,
            repo_root,
            &inputs,
            None,
            trace.as_deref_mut(),
        )?;
    }
    if !configured {
        for svc in resolved.services.iter_mut() {
            if managed.contains(&svc.id) {
                if let (Some(route), Some(&port)) =
                    (&svc.route, inputs.allocated_ports.get(&svc.id))
                {
                    let port_text = port.to_string();
                    for (key, (val, _, prop)) in planned_route_overrides(
                        &port_text,
                        route.mode,
                        &route.hostname,
                        route.bind_host.as_deref(),
                        route.port_var.as_deref(),
                        route.host_var.as_deref(),
                    ) {
                        if let Some(t) = trace.as_deref_mut() {
                            t.route_override(&svc.id, &key, prop);
                        }
                        svc.env.insert(key, val);
                    }
                }
            } else if include_planned_route_overrides
                && svc.managed
                && !external_reused.contains(&svc.id)
                && let Some(route) = &svc.route
            {
                let port_text = match route.allocated_port.or(route.app_port) {
                    Some(p) => p.to_string(),
                    None => format!("<{}-port>", svc.id),
                };
                for (key, (val, _, prop)) in planned_route_overrides(
                    &port_text,
                    route.mode,
                    &route.hostname,
                    route.bind_host.as_deref(),
                    route.port_var.as_deref(),
                    route.host_var.as_deref(),
                ) {
                    if let Some(t) = trace.as_deref_mut() {
                        t.planned_route_override(&svc.id, &key, prop);
                    }
                    svc.env.insert(key, val);
                }
            }
        }
    }
    Ok(resolved)
}
