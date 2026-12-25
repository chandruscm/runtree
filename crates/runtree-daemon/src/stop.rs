use crate::client::DaemonClient;
use crate::orchestrator::{ServiceActionResult, StopDeploymentResult, StopOptions};
use runtree_core::detector::RuntimeSnapshot;
use runtree_core::resolver::{ResolveOptions, resolve_deployment};
use runtree_core::state::release_shared_owner;
use runtree_protocol::{
    DeploymentKey, ExitCode, RepoContext, RpcMethod, RunRecord, RuntreeConfig, RuntreeError,
    RuntreeResult, ServiceOrigin, ServiceScope, StopServiceRequest, WorktreeInfo,
};
use std::collections::BTreeSet;
use std::path::Path;

/// Compute reverse startup waves from the graph at launch, not today's YAML.
fn stop_waves(run: &RunRecord, requested: &[String]) -> Vec<Vec<String>> {
    let mut remaining: BTreeSet<_> = run
        .origins
        .keys()
        .filter(|id| requested.is_empty() || requested.contains(id))
        .cloned()
        .collect();
    let mut waves = Vec::new();
    while !remaining.is_empty() {
        let dependencies: BTreeSet<_> = remaining
            .iter()
            .flat_map(|id| run.dependencies.get(id).into_iter().flatten().cloned())
            .collect();
        let wave: Vec<_> = remaining.difference(&dependencies).cloned().collect();
        if wave.is_empty() {
            waves.push(remaining.into_iter().collect());
            break;
        }
        for id in &wave {
            remaining.remove(id);
        }
        waves.push(wave);
    }
    waves
}

pub async fn stop_deployment(
    ctx: &RepoContext,
    config: &RuntreeConfig,
    _config_path: &Path,
    worktree: &WorktreeInfo,
    selector: &str,
    opts: &StopOptions,
) -> RuntreeResult<StopDeploymentResult> {
    let key = runtree_core::composition::catalog(config)
        .resolve(selector)?
        .key();
    stop_selection(ctx, worktree, &key, Some(config), opts).await
}

const CANCEL_WAIT_LOCK_MS: u64 = 10_000;

async fn cancel_pending_start(
    client: &mut DaemonClient,
    run: RunRecord,
    opts: &StopOptions,
) -> RuntreeResult<StopDeploymentResult> {
    let cancel_resp = client.cancel_start(run.key.clone()).await?;
    if !cancel_resp.cancelled {
        // The pending start may have finished committing right before cancel arrived.
        client
            .acquire_op_lock(&run.key.lock_key(), "stop", CANCEL_WAIT_LOCK_MS)
            .await?;
        if let Some(committed) = client
            .ping()
            .await?
            .runs
            .into_iter()
            .find(|r| r.key == run.key && !r.starting)
        {
            return stop_locked(client, committed, opts).await;
        }
        return Ok(StopDeploymentResult {
            deployment_id: run.id,
            worktree_slug: run.worktree_slug,
            env_name: run.key.env_name,
            cleaned_panes: 0,
            services: vec![],
        });
    }

    let snapshot_run = cancel_resp.run.unwrap_or(run);
    // Wait for the aborted start to complete rollback and release its op locks.
    client
        .acquire_op_lock(&snapshot_run.key.lock_key(), "stop", CANCEL_WAIT_LOCK_MS)
        .await?;
    let has_shared = !cancel_resp.acquired_shared.is_empty()
        || snapshot_run
            .scopes
            .values()
            .any(|s| *s != ServiceScope::Run);
    if has_shared {
        client
            .acquire_op_lock(
                &DeploymentKey::shared_operation_lock(&snapshot_run.key.repo_root),
                "stop",
                CANCEL_WAIT_LOCK_MS,
            )
            .await?;
    }

    // Defensive owner-safe fallback cleanup in case the start process died before rolling back.
    let mut kept_shared = BTreeSet::new();
    for (svc_key, svc_id) in &cancel_resp.acquired_shared {
        let remaining = release_shared_owner(
            &snapshot_run.key.repo_root,
            &svc_key.owner_environment(),
            svc_id,
            &snapshot_run.id,
        )?;
        if !remaining.is_empty() {
            kept_shared.insert(svc_id.clone());
        }
    }
    let panes = client.list_panes().await?;
    let mut launched_ids = BTreeSet::new();
    for (svc_key, svc_id) in &cancel_resp.launched_services {
        launched_ids.insert(svc_id.clone());
        if kept_shared.contains(svc_id) {
            continue;
        }
        let still_exists = panes
            .iter()
            .any(|p| p.service_id == *svc_id && p.deployment_key() == *svc_key);
        if still_exists {
            let _ = client
                .stop_service(StopServiceRequest {
                    deployment: svc_key.clone(),
                    service_id: svc_id.clone(),
                    force: opts.force,
                    skip_hooks: opts.force,
                    timeout_override_ms: None,
                })
                .await;
        }
    }

    let mut actions = Vec::new();
    let mut handled = BTreeSet::new();
    for (_, svc_id) in &cancel_resp.acquired_shared {
        if !handled.insert(svc_id.clone()) {
            continue;
        }
        let scope = snapshot_run
            .scopes
            .get(svc_id)
            .copied()
            .unwrap_or(ServiceScope::Repository);
        let action = if kept_shared.contains(svc_id) {
            "kept-shared"
        } else if launched_ids.contains(svc_id) {
            "stopped"
        } else {
            "kept-shared"
        };
        actions.push(ServiceActionResult {
            service_id: svc_id.clone(),
            scope,
            origin: Some(ServiceOrigin::Runtree),
            action: action.into(),
            note: Some("cancelled pending start".into()),
            url: None,
            origin_url: None,
            allocated_port: None,
            allocated_ports: Default::default(),
            pid: None,
            runner_pane_id: None,
            observation: Default::default(),
        });
    }
    for (_, svc_id) in &cancel_resp.launched_services {
        if !handled.insert(svc_id.clone()) {
            continue;
        }
        let scope = snapshot_run
            .scopes
            .get(svc_id)
            .copied()
            .unwrap_or(ServiceScope::Run);
        actions.push(ServiceActionResult {
            service_id: svc_id.clone(),
            scope,
            origin: Some(ServiceOrigin::Runtree),
            action: "stopped".into(),
            note: Some("cancelled pending start".into()),
            url: None,
            origin_url: None,
            allocated_port: None,
            allocated_ports: Default::default(),
            pid: None,
            runner_pane_id: None,
            observation: Default::default(),
        });
    }
    for svc_id in snapshot_run.selections.keys() {
        if !handled.insert(svc_id.clone()) {
            continue;
        }
        let scope = snapshot_run
            .scopes
            .get(svc_id)
            .copied()
            .unwrap_or(ServiceScope::Run);
        actions.push(ServiceActionResult {
            service_id: svc_id.clone(),
            scope,
            origin: snapshot_run.origins.get(svc_id).copied(),
            action: "cancelled".into(),
            note: Some("cancelled pending start".into()),
            url: None,
            origin_url: None,
            allocated_port: None,
            allocated_ports: Default::default(),
            pid: None,
            runner_pane_id: None,
            observation: Default::default(),
        });
    }

    Ok(StopDeploymentResult {
        deployment_id: snapshot_run.id,
        worktree_slug: snapshot_run.worktree_slug,
        env_name: snapshot_run.key.env_name,
        cleaned_panes: 0,
        services: actions,
    })
}

async fn release_stop_locks(client: &mut DaemonClient, repo_root: &str, dep_lock: &str) {
    let shared_lock = DeploymentKey::shared_operation_lock(repo_root);
    let _ = client.release_op_lock(&shared_lock).await;
    let _ = client.release_op_lock(dep_lock).await;
}

pub async fn stop_selection(
    ctx: &RepoContext,
    wt: &WorktreeInfo,
    selection: &str,
    config: Option<&RuntreeConfig>,
    opts: &StopOptions,
) -> RuntreeResult<StopDeploymentResult> {
    let key = DeploymentKey::new(&ctx.repo_root, selection, &wt.path, ServiceScope::Run);
    if let Some(mut client) = DaemonClient::try_connect().await? {
        client.ensure_compatible().await?;
        let dep_lock = key.lock_key();
        let result = stop_selection_connected(
            &mut client,
            ctx,
            wt,
            selection,
            config,
            opts,
            &key,
            &dep_lock,
        )
        .await;
        release_stop_locks(&mut client, &ctx.repo_root, &dep_lock).await;
        return result;
    }
    Ok(StopDeploymentResult {
        deployment_id: runtree_core::composition::run_id(&ctx.repo_root, &wt.path, selection),
        worktree_slug: wt.slug.clone(),
        env_name: selection.into(),
        cleaned_panes: 0,
        services: vec![],
    })
}

#[allow(clippy::too_many_arguments)]
async fn stop_selection_connected(
    client: &mut DaemonClient,
    ctx: &RepoContext,
    wt: &WorktreeInfo,
    selection: &str,
    config: Option<&RuntreeConfig>,
    opts: &StopOptions,
    key: &DeploymentKey,
    dep_lock: &str,
) -> RuntreeResult<StopDeploymentResult> {
    if let Some(run) = client
        .ping()
        .await?
        .runs
        .into_iter()
        .find(|r| r.key == *key && r.starting)
    {
        return cancel_pending_start(client, run, opts).await;
    }
    match client.acquire_op_lock(dep_lock, "stop", 0).await {
        Ok(()) => {}
        Err(err)
            if err.code == "DEPLOYMENT_BUSY"
                && err
                    .details
                    .as_ref()
                    .and_then(|d| d.get("holdingOp"))
                    .and_then(|v| v.as_str())
                    == Some("start") =>
        {
            if let Some(run) = client
                .ping()
                .await?
                .runs
                .into_iter()
                .find(|r| r.key == *key && r.starting)
            {
                return cancel_pending_start(client, run, opts).await;
            }
            return Err(err);
        }
        Err(err) => return Err(err),
    }
    if let Some(run) = client
        .ping()
        .await?
        .runs
        .into_iter()
        .find(|r| r.key == *key)
    {
        return stop_locked(client, run, opts).await;
    }
    // A listener can be observed before any run is started. Never infer
    // shared ownership from a matching service in an unrelated run.
    if let Some(config) = config {
        let dep = resolve_deployment(
            config,
            wt,
            selection,
            &ctx.repo_root,
            &ResolveOptions {
                allow_missing_required_env: true,
                ..Default::default()
            },
        )?;
        let panes = client.list_panes().await?;
        let status = RuntimeSnapshot::capture(config, &ctx.repo_root, &panes, &[]).evaluate(&dep);
        let mut run = dep.run_record();
        for svc in status.services {
            if svc.origin == ServiceOrigin::External
                || (svc.scope == ServiceScope::Run && !svc.panes.is_empty())
            {
                run.origins.insert(svc.id, svc.origin);
            }
        }
        return stop_locked(client, run, opts).await;
    }
    Ok(StopDeploymentResult {
        deployment_id: runtree_core::composition::run_id(&ctx.repo_root, &wt.path, selection),
        worktree_slug: wt.slug.clone(),
        env_name: selection.into(),
        cleaned_panes: 0,
        services: vec![],
    })
}

/// The caller holds the exact run lock until disconnection (also across a full restart).
pub(crate) async fn stop_locked(
    client: &mut DaemonClient,
    mut run: RunRecord,
    opts: &StopOptions,
) -> RuntreeResult<StopDeploymentResult> {
    for id in &opts.services {
        if !run.selections.contains_key(id) {
            return Err(RuntreeError::new(
                "SERVICE_NOT_FOUND",
                format!("Service `{id}` is not in run {}", run.id),
                ExitCode::NotFound,
            )
            .with_hint("List services with `runtree status --active --compact --json`."));
        }
    }
    let waves = stop_waves(&run, &opts.services);
    if waves
        .iter()
        .flatten()
        .any(|id| run.scopes[id] != ServiceScope::Run)
    {
        client
            .acquire_op_lock(
                &runtree_protocol::DeploymentKey::shared_operation_lock(&run.key.repo_root),
                "stop",
                0,
            )
            .await?;
    }
    let panes = client.list_panes().await?;
    let mut actions = Vec::new();
    let mut cleaned_panes = 0;
    for wave in waves {
        let mut jobs = tokio::task::JoinSet::new();
        for id in wave {
            let scope = run.scopes[&id];
            let origin = run.origins[&id];
            let deployment = run.service_key(&id);
            let mut action = ServiceActionResult {
                service_id: id.clone(),
                scope,
                origin: Some(origin),
                action: String::new(),
                note: None,
                url: None,
                origin_url: None,
                allocated_port: None,
                allocated_ports: Default::default(),
                pid: None,
                runner_pane_id: None,
                observation: Default::default(),
            };
            if origin == ServiceOrigin::External {
                action.action = "kept-external".into();
            } else if origin != ServiceOrigin::Runtree {
                continue;
            } else if scope != ServiceScope::Run {
                let owners = release_shared_owner(
                    &run.key.repo_root,
                    &deployment.owner_environment(),
                    &id,
                    &run.id,
                )?;
                if !owners.is_empty() {
                    action.action = "kept-shared".into();
                }
            }
            if !action.action.is_empty() {
                actions.push(action);
                continue;
            }
            let owned: Vec<_> = panes
                .iter()
                .filter(|p| p.service_id == id && p.deployment_key() == deployment)
                .collect();
            if owned.is_empty() {
                continue;
            }
            if owned.iter().any(|p| p.running) {
                action.action = "stopped".into();
            } else {
                cleaned_panes += owned.len();
                action.action = "cleaned".into();
            }
            if opts.progress.is_enabled() {
                opts.progress.emit_line(&format!("  stopping {id}..."));
            }
            let request = StopServiceRequest {
                deployment,
                service_id: id,
                force: opts.force,
                skip_hooks: opts.force,
                timeout_override_ms: None,
            };
            jobs.spawn(async move {
                let mut connection = DaemonClient::try_connect().await?.ok_or_else(|| {
                    RuntreeError::new(
                        "DAEMON_DISCONNECTED",
                        "Lost daemon during stop",
                        ExitCode::GeneralError,
                    )
                })?;
                connection.stop_service(request).await?;
                Ok::<_, RuntreeError>(action)
            });
        }
        while let Some(joined) = jobs.join_next().await {
            let action = joined.map_err(|e| {
                RuntreeError::new("STOP_TASK_ERROR", e.to_string(), ExitCode::GeneralError)
            })??;
            if opts.progress.is_enabled() {
                opts.progress
                    .emit_line(&format!("  ✓ {} {}", action.action, action.service_id));
            }
            actions.push(action);
        }
    }
    run.origins
        .retain(|id, _| !opts.services.is_empty() && !opts.services.contains(id));
    if run.origins.is_empty() {
        client.call(RpcMethod::ForgetRun(run.key.clone())).await?;
    } else {
        run.startup_readiness
            .retain(|id, _| run.origins.contains_key(id));
        if run.verify_observed_at.is_some() && !run.verify_observations.is_empty() {
            run.verify_stale_reason = Some("service-stopped".into());
        }
        client
            .call(RpcMethod::RecordRun {
                run: run.clone(),
                subscriptions: None,
                start_token: None,
                is_restart: false,
            })
            .await?;
    }
    Ok(StopDeploymentResult {
        deployment_id: run.id,
        worktree_slug: run.worktree_slug,
        env_name: run.key.env_name,
        cleaned_panes,
        services: actions,
    })
}

pub async fn stop_all_deployments(
    ctx: &RepoContext,
    worktree_path: Option<&str>,
    opts: &StopOptions,
) -> RuntreeResult<Vec<StopDeploymentResult>> {
    let Some(mut client) = DaemonClient::try_connect().await? else {
        return Ok(vec![]);
    };
    client.ensure_compatible().await?;
    let mut results = Vec::new();
    for run in client.ping().await?.runs {
        if run.key.repo_root != ctx.repo_root
            || worktree_path.is_some_and(|p| run.key.worktree_path.as_deref() != Some(p))
        {
            continue;
        }
        let mut selected = opts.clone();
        if run.starting {
            selected
                .services
                .retain(|id| run.selections.contains_key(id));
        } else {
            selected.services.retain(|id| run.origins.contains_key(id));
        }
        if !opts.services.is_empty() && selected.services.is_empty() {
            continue;
        }
        let Some(mut conn) = DaemonClient::try_connect().await? else {
            break;
        };
        conn.ensure_compatible().await?;
        let repo_root = run.key.repo_root.clone();
        let dep_lock = run.key.lock_key();
        let step_result = stop_single_run_in_batch(&mut conn, run, &selected, &dep_lock).await;
        // Explicitly release locks before the next iteration opens a fresh connection;
        // relying on socket EOF cleanup races with `acquire_op_lock(..., wait_ms: 0)`.
        release_stop_locks(&mut conn, &repo_root, &dep_lock).await;
        if let Some(stopped) = step_result? {
            results.push(stopped);
        }
    }
    Ok(results)
}

async fn stop_single_run_in_batch(
    conn: &mut DaemonClient,
    run: RunRecord,
    selected: &StopOptions,
    dep_lock: &str,
) -> RuntreeResult<Option<StopDeploymentResult>> {
    if run.starting {
        return cancel_pending_start(conn, run, selected).await.map(Some);
    }
    conn.acquire_op_lock(dep_lock, "stop", 0).await?;
    if let Some(current) = conn
        .ping()
        .await?
        .runs
        .into_iter()
        .find(|r| r.key == run.key)
    {
        if current.starting {
            cancel_pending_start(conn, current, selected)
                .await
                .map(Some)
        } else {
            stop_locked(conn, current, selected).await.map(Some)
        }
    } else {
        Ok(None)
    }
}
