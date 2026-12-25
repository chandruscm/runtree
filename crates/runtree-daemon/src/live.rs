//! Resolve a user action against a run, without starting a daemon or a service.
use crate::{client::DaemonClient, orchestrator::resolve_env_commands_for_config};
use runtree_core::{
    command::worktree_arg,
    detector::RuntimeSnapshot,
    resolver::{
        EnvironmentTrace, ResolveOptions, contains_unallocated_port, extract_live_allocated_ports,
        planned_route_overrides, resolve_inputs,
    },
    state::{load_shared_state, shared_service_key},
};
use runtree_protocol::{
    DeploymentKey, ExitCode, PaneInfo, PaneKind, ResolvedDeployment, ResolvedVerifyCheck,
    RunRecord, RuntreeConfig, RuntreeError, RuntreeResult, ServiceOrigin, ServiceScope,
    WorktreeInfo,
};
use std::collections::{BTreeMap, BTreeSet};

struct ServiceContextFlags {
    refresh: bool,
    configured: bool,
    include_planned_route_overrides: bool,
    allow_external_reuse: bool,
}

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
    if !refresh && !configured {
        return resolve_service_context_with_options(
            config,
            repo_root,
            wt,
            selector,
            ResolveOptions::default(),
        )
        .await;
    }
    resolve_service_context_inner(
        config,
        repo_root,
        wt,
        selector,
        ResolveOptions::default(),
        ServiceContextFlags {
            refresh,
            configured,
            include_planned_route_overrides: false,
            allow_external_reuse: true,
        },
        None,
    )
    .await
}

/// Resolves live service context (including managed route overrides) while honoring
/// caller-supplied [`ResolveOptions`] such as `env_passthrough`, `proxy_override`,
/// and `tls_override`.
pub async fn resolve_service_context_with_options(
    config: &RuntreeConfig,
    repo_root: &str,
    worktree: &WorktreeInfo,
    env_name: &str,
    options: ResolveOptions,
) -> RuntreeResult<ResolvedDeployment> {
    resolve_service_context_with_options_and_reuse(
        config, repo_root, worktree, env_name, options, true,
    )
    .await
}

/// Variant of [`resolve_service_context_with_options`] that also lets the caller
/// disable external-process detection/reuse (e.g. `runtree ci --no-external-reuse`).
pub async fn resolve_service_context_with_options_and_reuse(
    config: &RuntreeConfig,
    repo_root: &str,
    worktree: &WorktreeInfo,
    env_name: &str,
    options: ResolveOptions,
    allow_external_reuse: bool,
) -> RuntreeResult<ResolvedDeployment> {
    resolve_service_context_inner(
        config,
        repo_root,
        worktree,
        env_name,
        options,
        ServiceContextFlags {
            refresh: false,
            configured: false,
            include_planned_route_overrides: false,
            allow_external_reuse,
        },
        None,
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
        ResolveOptions::default(),
        ServiceContextFlags {
            refresh,
            configured,
            include_planned_route_overrides: include_planned,
            allow_external_reuse: true,
        },
        trace,
    )
    .await
}

async fn resolve_service_context_inner(
    config: &RuntreeConfig,
    repo_root: &str,
    wt: &WorktreeInfo,
    selector: &str,
    mut inputs: ResolveOptions,
    flags: ServiceContextFlags,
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
        flags.refresh,
        inputs.allow_missing_required_env,
        client.as_mut(),
    )
    .await?;
    for (svc, port) in allocated_ports {
        inputs.allocated_ports.entry(svc).or_insert(port);
    }
    for (key, port) in allocated_named_ports {
        inputs.allocated_named_ports.entry(key).or_insert(port);
    }
    for (scope, vals) in env_command_values {
        inputs.env_command_values.entry(scope).or_insert(vals);
    }
    for scope in missing_env_commands {
        if !inputs.missing_env_commands.contains(&scope) {
            inputs.missing_env_commands.push(scope);
        }
    }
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
    if flags.allow_external_reuse && resolved.services.iter().any(|svc| svc.detect.is_some()) {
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
    if !flags.configured {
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
            } else if flags.include_planned_route_overrides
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

pub struct VerifyContext {
    pub resolved: ResolvedDeployment,
    pub recorded_run: Option<RunRecord>,
    pub panes: Vec<PaneInfo>,
}

/// Resolves verify context along with the daemon's recorded run and live panes in one pass.
/// Returns `RUN_STARTING` immediately if this target deployment is currently mid-startup.
pub async fn resolve_verify_context(
    config: &RuntreeConfig,
    repo_root: &str,
    wt: &WorktreeInfo,
    selector: &str,
) -> RuntreeResult<VerifyContext> {
    let mut client = DaemonClient::try_connect().await?;
    let (info, panes, routes) = match &mut client {
        Some(c) => (
            Some(c.ping().await?),
            c.list_panes().await?,
            c.list_routes().await?,
        ),
        None => (None, vec![], vec![]),
    };
    let (allocated_ports, allocated_named_ports) =
        extract_live_allocated_ports(config, repo_root, &wt.path, selector, &panes, &routes);
    let (env_command_values, missing_env_commands) = resolve_env_commands_for_config(
        config,
        repo_root,
        wt,
        selector,
        false,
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
    let mut resolved = resolve_inputs(config, wt, selector, repo_root, &inputs, None, None)?;
    if resolved.services.iter().any(|svc| svc.detect.is_some()) {
        let observed =
            RuntimeSnapshot::capture(config, repo_root, &panes, &routes).evaluate(&resolved);
        RuntimeSnapshot::external_ports(&resolved, &observed, &mut inputs, |_| true)?;
        resolved = resolve_inputs(config, wt, selector, repo_root, &inputs, None, None)?;
    }

    let run_key = DeploymentKey::new(
        &resolved.repo_root,
        &resolved.env_name,
        &resolved.worktree.path,
        ServiceScope::Run,
    );
    let recorded_run = info
        .as_ref()
        .and_then(|d| d.runs.iter().find(|r| r.key == run_key))
        .cloned();

    if let Some(ref run) = recorded_run
        && run.starting
    {
        return Err(RuntreeError::new(
            "RUN_STARTING",
            format!("Run {} is still starting", run.id),
            ExitCode::Conflict,
        )
        .with_detail("id", serde_json::json!(run.id))
        .with_detail("worktree", serde_json::json!(resolved.worktree.slug))
        .with_detail("env", serde_json::json!(resolved.env_name))
        .with_hint(format!(
            "Wait for startup to finish, inspect startup logs with `runtree logs --id {}`, or cancel with `runtree stop --id {}`.",
            run.id, run.id
        )));
    }

    Ok(VerifyContext {
        resolved,
        recorded_run,
        panes,
    })
}

fn json_contains_unallocated_port(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::String(s) => contains_unallocated_port(s),
        serde_json::Value::Array(items) => items.iter().any(json_contains_unallocated_port),
        serde_json::Value::Object(map) => map
            .iter()
            .any(|(k, v)| contains_unallocated_port(k) || json_contains_unallocated_port(v)),
        _ => false,
    }
}

pub fn verify_check_has_unallocated_port(chk: &ResolvedVerifyCheck) -> bool {
    chk.http.as_deref().is_some_and(contains_unallocated_port)
        || chk
            .command
            .as_deref()
            .is_some_and(contains_unallocated_port)
        || chk.body.as_deref().is_some_and(contains_unallocated_port)
        || chk.headers.values().any(|v| contains_unallocated_port(v))
        || chk
            .response_headers
            .values()
            .any(|v| contains_unallocated_port(v))
        || chk
            .body_contains
            .iter()
            .any(|v| contains_unallocated_port(v))
        || chk
            .body_not_contains
            .iter()
            .any(|v| contains_unallocated_port(v))
        || chk.json.values().any(json_contains_unallocated_port)
}

fn verify_start_hint(resolved: &ResolvedDeployment) -> String {
    let selector = if resolved.env_name.contains('=') {
        format!("--select {}", resolved.env_name)
    } else {
        format!("-p {}", resolved.env_name)
    };
    format!(
        "Start this selection first with `runtree start {} {}`, or inspect active runs with `runtree status --active --compact --json`.",
        worktree_arg(&resolved.worktree.path),
        selector
    )
}

/// Validates that every managed service targeted by each verify check is active/retained and
/// owned by this target deployment (including legitimate `scope: repository`/`worktree` shared
/// ownership), and rejects unresolved `<*-port>` placeholders upfront.
pub fn validate_verify_targets(
    resolved: &ResolvedDeployment,
    recorded_run: Option<&RunRecord>,
    panes: &[PaneInfo],
) -> RuntreeResult<()> {
    let shared_owners = load_shared_state().unwrap_or_default().shared_owners;
    validate_verify_targets_with_shared(resolved, recorded_run, panes, &shared_owners)
}

pub fn validate_verify_targets_with_shared(
    resolved: &ResolvedDeployment,
    recorded_run: Option<&RunRecord>,
    panes: &[PaneInfo],
    shared_owners: &BTreeMap<String, Vec<String>>,
) -> RuntreeResult<()> {
    let svc_by_id: BTreeMap<&str, _> = resolved
        .services
        .iter()
        .map(|s| (s.id.as_str(), s))
        .collect();

    for chk in &resolved.verify {
        let mut inactive_services = BTreeSet::new();
        for svc_id in &chk.related_services {
            let Some(svc) = svc_by_id.get(svc_id.as_str()) else {
                continue;
            };
            if !svc.managed {
                continue;
            }
            let owned = match recorded_run {
                Some(run) => match run.origins.get(&svc.id).copied() {
                    Some(ServiceOrigin::External) => true,
                    Some(ServiceOrigin::Runtree) => {
                        let svc_key = resolved.service_key(svc);
                        let has_pane = panes.iter().any(|p| {
                            p.kind == PaneKind::Runner
                                && p.service_id == svc.id
                                && p.deployment_key() == svc_key
                        });
                        if !has_pane {
                            false
                        } else if svc.scope != ServiceScope::Run {
                            let owner_key = shared_service_key(
                                &resolved.repo_root,
                                &svc_key.owner_environment(),
                                &svc.id,
                            );
                            shared_owners
                                .get(&owner_key)
                                .is_some_and(|owners| owners.contains(&resolved.deployment_id))
                        } else {
                            true
                        }
                    }
                    _ => false,
                },
                None => false,
            };
            if !owned {
                inactive_services.insert(svc.id.clone());
            }
        }

        if !inactive_services.is_empty() {
            let names: Vec<String> = inactive_services.into_iter().collect();
            return Err(RuntreeError::new(
                "SERVICE_NOT_RUNNING",
                format!(
                    "Cannot run verification check `{}`: managed service(s) {} are not running for {} ({})",
                    chk.id,
                    names.join(", "),
                    resolved.worktree.slug,
                    resolved.env_name
                ),
                ExitCode::NotFound,
            )
            .with_detail("check", serde_json::json!(chk.id))
            .with_detail("worktree", serde_json::json!(resolved.worktree.slug))
            .with_detail("env", serde_json::json!(resolved.env_name))
            .with_detail("inactiveServices", serde_json::json!(names))
            .with_detail("runRecorded", serde_json::json!(recorded_run.is_some()))
            .with_hint(verify_start_hint(resolved)));
        }

        if verify_check_has_unallocated_port(chk) {
            return Err(RuntreeError::new(
                "SERVICE_NOT_RUNNING",
                format!(
                    "Cannot run verification check `{}`: endpoint contains an unresolved port placeholder because the target service is not running",
                    chk.id
                ),
                ExitCode::NotFound,
            )
            .with_detail("check", serde_json::json!(chk.id))
            .with_detail("worktree", serde_json::json!(resolved.worktree.slug))
            .with_detail("env", serde_json::json!(resolved.env_name))
            .with_detail("runRecorded", serde_json::json!(recorded_run.is_some()))
            .with_hint(verify_start_hint(resolved)));
        }
    }

    Ok(())
}
