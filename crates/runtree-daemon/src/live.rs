//! Resolve a user action against a run, without starting a daemon or a service.
use crate::{client::DaemonClient, orchestrator::resolve_env_commands_for_config};
use runtree_core::{
    detector::RuntimeSnapshot,
    resolver::{
        EnvironmentTrace, ResolveOptions, apply_route_environment, extract_live_allocated_ports,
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
    resolve_service_context_with_trace(config, repo_root, wt, selector, refresh, configured, None)
        .await
}

pub async fn resolve_service_context_with_trace(
    config: &RuntreeConfig,
    repo_root: &str,
    wt: &WorktreeInfo,
    selector: &str,
    refresh: bool,
    configured: bool,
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
    // Runtree never injected PORT/HOST into the external process.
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
    if resolved.services.iter().any(|svc| svc.detect.is_some()) {
        let observed =
            RuntimeSnapshot::capture(config, repo_root, &panes, &routes).evaluate(&resolved);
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
        for svc in resolved
            .services
            .iter_mut()
            .filter(|s| managed.contains(&s.id))
        {
            if let (Some(route), Some(&port)) = (&svc.route, inputs.allocated_ports.get(&svc.id)) {
                let mut overrides = std::collections::BTreeMap::new();
                apply_route_environment(
                    &mut overrides,
                    port,
                    route.mode,
                    &route.hostname,
                    route.bind_host.as_deref(),
                    route.port_var.as_deref(),
                    route.host_var.as_deref(),
                );
                if let Some(t) = trace.as_deref_mut() {
                    for key in overrides.keys() {
                        let property = if key == route.port_var.as_deref().unwrap_or("PORT") {
                            "port"
                        } else {
                            "hostname"
                        };
                        t.route_override(&svc.id, key, property);
                    }
                }
                svc.env.extend(overrides);
            }
        }
    }
    Ok(resolved)
}
