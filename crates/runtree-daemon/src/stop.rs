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
use std::time::{Duration, Instant};

/// Computes the per-wave stop timeout budget from remaining total shutdown time
/// and the number of stop waves still left (including the current wave).
pub(crate) fn compute_wave_budget_ms(remaining_ms: u64, remaining_waves: usize) -> u64 {
    let waves = remaining_waves.max(1) as u64;
    remaining_ms
        .saturating_div(waves)
        .max(250)
        .min(remaining_ms.max(100))
}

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
    config_path: &Path,
    worktree: &WorktreeInfo,
    selector: &str,
    opts: &StopOptions,
) -> RuntreeResult<StopDeploymentResult> {
    stop_deployment_bounded(ctx, config, config_path, worktree, selector, opts, None).await
}

pub async fn stop_deployment_bounded(
    ctx: &RepoContext,
    config: &RuntreeConfig,
    _config_path: &Path,
    worktree: &WorktreeInfo,
    selector: &str,
    opts: &StopOptions,
    timeout_override_ms: Option<u64>,
) -> RuntreeResult<StopDeploymentResult> {
    let key = runtree_core::composition::catalog(config)
        .resolve(selector)?
        .key();
    stop_selection_bounded(ctx, worktree, &key, Some(config), opts, timeout_override_ms).await
}

const CANCEL_WAIT_LOCK_MS: u64 = 10_000;
const MAX_STOP_TIMEOUT_MS: u64 = 365 * 24 * 60 * 60 * 1_000;

fn bounded_deadline_ms(ms: u64) -> Instant {
    Instant::now()
        .checked_add(Duration::from_millis(ms.min(MAX_STOP_TIMEOUT_MS)))
        .unwrap_or_else(Instant::now)
}

fn cancellation_in_progress_error(
    run_id: &str,
    err: RuntreeError,
    wait_timeout_ms: u64,
) -> RuntreeError {
    let elapsed_ms = err
        .details
        .as_ref()
        .and_then(|d| d.get("elapsedMs"))
        .and_then(|v| v.as_u64());
    let message = match elapsed_ms {
        Some(ms) => format!(
            "Cancellation for run {run_id} was accepted, but cleanup is still in progress ({ms}ms elapsed)"
        ),
        None => {
            format!("Cancellation for run {run_id} was accepted, but cleanup is still in progress")
        }
    };
    let mut out = RuntreeError::new("DEPLOYMENT_BUSY", message, ExitCode::Conflict)
        .with_detail("id", serde_json::json!(run_id))
        .with_detail("cancellationAccepted", serde_json::json!(true))
        .with_detail("cleanupInProgress", serde_json::json!(true))
        .with_detail("waitTimeoutMs", serde_json::json!(wait_timeout_ms))
        .with_hint(
            "Wait for the pending `start` command to finish and report `START_CANCELLED`. Cleanup (including process stop timeouts and teardown hooks) may outlive the run's entry in `runtree status --active`.",
        );
    if let Some(details) = err.details {
        for field in ["key", "holdingOp", "elapsedMs"] {
            if let Some(val) = details.get(field) {
                out = out.with_detail(field, val.clone());
            }
        }
    }
    out
}

async fn cancel_pending_start(
    client: &mut DaemonClient,
    run: RunRecord,
    opts: &StopOptions,
    timeout_override_ms: Option<u64>,
) -> RuntreeResult<StopDeploymentResult> {
    let deadline = timeout_override_ms.map(bounded_deadline_ms);
    let cancel_lock_wait_ms = deadline
        .map(|dl| {
            let rem = dl.saturating_duration_since(Instant::now()).as_millis() as u64;
            rem.min(CANCEL_WAIT_LOCK_MS)
        })
        .unwrap_or(CANCEL_WAIT_LOCK_MS);
    let cancel_resp = client.cancel_start(run.key.clone()).await?;
    if !cancel_resp.cancelled {
        // The pending start may have finished committing right before cancel arrived.
        client
            .acquire_op_lock(&run.key.lock_key(), "stop", cancel_lock_wait_ms)
            .await?;
        if let Some(committed) = client
            .ping()
            .await?
            .runs
            .into_iter()
            .find(|r| r.key == run.key && !r.starting)
        {
            let remaining_ms =
                deadline.map(|dl| dl.saturating_duration_since(Instant::now()).as_millis() as u64);
            return stop_locked_with_timeout(client, committed, opts, remaining_ms).await;
        }
        return Ok(StopDeploymentResult {
            deployment_id: run.id,
            worktree_slug: run.worktree_slug,
            env_name: run.key.env_name,
            cleaned_panes: 0,
            services: vec![],
        });
    }

    finish_cancelled_pending_start(client, cancel_resp, Some(run), opts, deadline).await
}

async fn finish_cancelled_pending_start(
    client: &mut DaemonClient,
    cancel_resp: runtree_protocol::CancelStartResponse,
    fallback_run: Option<RunRecord>,
    opts: &StopOptions,
    deadline: Option<Instant>,
) -> RuntreeResult<StopDeploymentResult> {
    let snapshot_run = cancel_resp.run.or(fallback_run).ok_or_else(|| {
        RuntreeError::new(
            "INTERNAL_ERROR",
            "Missing run metadata for cancelled pending start",
            ExitCode::GeneralError,
        )
    })?;
    // Wait for the aborted start to complete rollback and release its op locks.
    let rollback_lock_wait_ms = deadline
        .map(|dl| {
            let rem = dl.saturating_duration_since(Instant::now()).as_millis() as u64;
            rem.min(CANCEL_WAIT_LOCK_MS)
        })
        .unwrap_or(CANCEL_WAIT_LOCK_MS);
    if let Err(err) = client
        .acquire_op_lock(&snapshot_run.key.lock_key(), "stop", rollback_lock_wait_ms)
        .await
    {
        if err.code == "DEPLOYMENT_BUSY" {
            return Err(cancellation_in_progress_error(
                &snapshot_run.id,
                err,
                rollback_lock_wait_ms,
            ));
        }
        return Err(err);
    }
    let has_shared = !cancel_resp.acquired_shared.is_empty()
        || snapshot_run
            .scopes
            .values()
            .any(|s| *s != ServiceScope::Run);
    if has_shared {
        let shared_lock_wait_ms = deadline
            .map(|dl| {
                let rem = dl.saturating_duration_since(Instant::now()).as_millis() as u64;
                rem.min(CANCEL_WAIT_LOCK_MS)
            })
            .unwrap_or(CANCEL_WAIT_LOCK_MS);
        if let Err(err) = client
            .acquire_op_lock(
                &DeploymentKey::shared_operation_lock(&snapshot_run.key.repo_root),
                "stop",
                shared_lock_wait_ms,
            )
            .await
        {
            if err.code == "DEPLOYMENT_BUSY" {
                return Err(cancellation_in_progress_error(
                    &snapshot_run.id,
                    err,
                    shared_lock_wait_ms,
                ));
            }
            return Err(err);
        }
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
    let total_launched = cancel_resp.launched_services.len().max(1);
    for (idx, (svc_key, svc_id)) in cancel_resp.launched_services.iter().enumerate() {
        launched_ids.insert(svc_id.clone());
        if kept_shared.contains(svc_id) {
            continue;
        }
        let still_exists = panes
            .iter()
            .any(|p| p.service_id == *svc_id && p.deployment_key() == *svc_key);
        if still_exists {
            let svc_timeout_override_ms = deadline.map(|dl| {
                let remaining_ms = dl.saturating_duration_since(Instant::now()).as_millis() as u64;
                compute_wave_budget_ms(remaining_ms, total_launched.saturating_sub(idx))
            });
            let _ = client
                .stop_service(StopServiceRequest {
                    deployment: svc_key.clone(),
                    service_id: svc_id.clone(),
                    force: opts.force,
                    skip_hooks: opts.force,
                    timeout_override_ms: svc_timeout_override_ms,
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
    stop_selection_bounded(ctx, wt, selection, config, opts, None).await
}

pub async fn stop_selection_bounded(
    ctx: &RepoContext,
    wt: &WorktreeInfo,
    selection: &str,
    config: Option<&RuntreeConfig>,
    opts: &StopOptions,
    timeout_override_ms: Option<u64>,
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
            timeout_override_ms,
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
    timeout_override_ms: Option<u64>,
) -> RuntreeResult<StopDeploymentResult> {
    if let Some(run) = client
        .ping()
        .await?
        .runs
        .into_iter()
        .find(|r| r.key == *key && r.starting)
    {
        return cancel_pending_start(client, run, opts, timeout_override_ms).await;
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
                return cancel_pending_start(client, run, opts, timeout_override_ms).await;
            }
            let cancel_resp = client.cancel_start(key.clone()).await?;
            if cancel_resp.cancelled {
                let deadline = timeout_override_ms.map(bounded_deadline_ms);
                return finish_cancelled_pending_start(client, cancel_resp, None, opts, deadline)
                    .await;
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
        return stop_locked_with_timeout(client, run, opts, timeout_override_ms).await;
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
        return stop_locked_with_timeout(client, run, opts, timeout_override_ms).await;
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
    run: RunRecord,
    opts: &StopOptions,
) -> RuntreeResult<StopDeploymentResult> {
    stop_locked_with_timeout(client, run, opts, None).await
}

pub(crate) async fn stop_locked_with_timeout(
    client: &mut DaemonClient,
    mut run: RunRecord,
    opts: &StopOptions,
    timeout_override_ms: Option<u64>,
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
    let deadline = timeout_override_ms.map(bounded_deadline_ms);
    let total_waves = waves.len();
    for (wave_idx, wave) in waves.into_iter().enumerate() {
        let remaining_waves = total_waves.saturating_sub(wave_idx).max(1);
        let wave_budget_ms = deadline.map(|dl| {
            let remaining_ms = dl.saturating_duration_since(Instant::now()).as_millis() as u64;
            compute_wave_budget_ms(remaining_ms, remaining_waves)
        });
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
                timeout_override_ms: wave_budget_ms,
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
    stop_all_deployments_bounded(ctx, worktree_path, opts, None).await
}

pub async fn stop_all_deployments_bounded(
    ctx: &RepoContext,
    worktree_path: Option<&str>,
    opts: &StopOptions,
    timeout_override_ms: Option<u64>,
) -> RuntreeResult<Vec<StopDeploymentResult>> {
    let Some(mut client) = DaemonClient::try_connect().await? else {
        return Ok(vec![]);
    };
    client.ensure_compatible().await?;
    let deadline = timeout_override_ms.map(bounded_deadline_ms);
    let matching_runs: Vec<(RunRecord, StopOptions)> = client
        .ping()
        .await?
        .runs
        .into_iter()
        .filter_map(|run| {
            if run.key.repo_root != ctx.repo_root
                || worktree_path.is_some_and(|p| run.key.worktree_path.as_deref() != Some(p))
            {
                return None;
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
                return None;
            }
            Some((run, selected))
        })
        .collect();
    let total_runs = matching_runs.len();
    let mut results = Vec::new();
    for (idx, (run, selected)) in matching_runs.into_iter().enumerate() {
        let Some(mut conn) = DaemonClient::try_connect().await? else {
            break;
        };
        conn.ensure_compatible().await?;
        let repo_root = run.key.repo_root.clone();
        let dep_lock = run.key.lock_key();
        let remaining_runs = total_runs.saturating_sub(idx);
        let run_budget_ms = deadline.map(|dl| {
            let remaining_ms = dl.saturating_duration_since(Instant::now()).as_millis() as u64;
            compute_wave_budget_ms(remaining_ms, remaining_runs)
        });
        let step_result =
            stop_single_run_in_batch(&mut conn, run, &selected, &dep_lock, run_budget_ms).await;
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
    timeout_override_ms: Option<u64>,
) -> RuntreeResult<Option<StopDeploymentResult>> {
    if run.starting {
        return cancel_pending_start(conn, run, selected, timeout_override_ms)
            .await
            .map(Some);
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
            cancel_pending_start(conn, current, selected, timeout_override_ms)
                .await
                .map(Some)
        } else {
            stop_locked_with_timeout(conn, current, selected, timeout_override_ms)
                .await
                .map(Some)
        }
    } else {
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wave_budget_splits_remaining_time_and_clamps_bounds() {
        assert_eq!(compute_wave_budget_ms(6_000, 3), 2_000);
        assert_eq!(compute_wave_budget_ms(4_000, 2), 2_000);
        assert_eq!(compute_wave_budget_ms(500, 1), 500);
        // Small per-wave slices respect the 250ms floor when total remaining allows it.
        assert_eq!(compute_wave_budget_ms(600, 4), 250);
        // Exhausted budgets still keep a 100ms minimum ceiling for forced termination.
        assert_eq!(compute_wave_budget_ms(120, 3), 120);
        assert_eq!(compute_wave_budget_ms(50, 2), 100);
        assert_eq!(compute_wave_budget_ms(0, 1), 100);
    }

    #[test]
    fn cancellation_in_progress_error_explains_cleanup_without_force_hint() {
        let busy = RuntreeError::new(
            "DEPLOYMENT_BUSY",
            "Another `start` operation is already in progress for \"k\" (10050ms elapsed)",
            ExitCode::Conflict,
        )
        .with_detail("key", serde_json::json!("k"))
        .with_detail("holdingOp", serde_json::json!("start"))
        .with_detail("elapsedMs", serde_json::json!(10_050));

        let err = cancellation_in_progress_error("abc123def456", busy, 10_000);
        assert_eq!(err.code, "DEPLOYMENT_BUSY");
        assert_eq!(err.exit_code, ExitCode::Conflict.as_i32());
        assert!(err.message.contains("abc123def456"));
        assert!(err.message.contains("10050ms"));
        let details = err.details.as_ref().unwrap();
        assert_eq!(details["id"], "abc123def456");
        assert_eq!(details["cancellationAccepted"], true);
        assert_eq!(details["cleanupInProgress"], true);
        assert_eq!(details["waitTimeoutMs"], 10_000);
        assert_eq!(details["holdingOp"], "start");
        let hint = err.hint.as_deref().unwrap_or("");
        assert!(hint.contains("START_CANCELLED"), "{hint}");
        assert!(hint.contains("status --active"), "{hint}");
        assert!(
            !hint.contains("--force"),
            "hint must never suggest repeating --force: {hint}"
        );
    }
}
