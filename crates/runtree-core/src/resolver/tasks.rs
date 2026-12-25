use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use runtree_protocol::{
    EnvFileEntry, ExitCode, ResolvedDeployment, ResolvedExec, ResolvedTask, RuntreeConfig,
    RuntreeError, RuntreeResult, ServiceScope, WorktreeInfo, parse_duration_ms,
};

use super::env_files::{ResolvedEnvFiles, resolve_env_files};
use super::template_eval::{
    EnvEval, ServiceEndpointRef, ServiceExportTaints, TemplateCtx, apply_env_json_and_patch,
    interpolate_env_value, interpolate_probe_string, interpolate_string,
};
use super::{port_preview, with_resolution_context};
use crate::state::get_or_assign_worktree_slot;
use crate::worktrees::db_slug;

/// Resolves a one-shot task within a resolved deployment (inheriting `envFrom` service env if specified).
pub fn resolve_task(
    config: &RuntreeConfig,
    deployment: &ResolvedDeployment,
    task_id: &str,
) -> RuntreeResult<ResolvedTask> {
    resolve_task_with_overrides(config, deployment, task_id, &BTreeMap::new())
}

/// Resolves a one-shot task with optional CLI `--set KEY=VAL` environment overrides applied last.
pub fn resolve_task_with_overrides(
    config: &RuntreeConfig,
    deployment: &ResolvedDeployment,
    task_id: &str,
    env_overrides: &BTreeMap<String, String>,
) -> RuntreeResult<ResolvedTask> {
    resolve_task_context(
        config,
        &deployment.repo_root,
        &deployment.worktree,
        &deployment.env_name,
        Some(deployment),
        task_id,
        env_overrides,
    )
}

pub fn resolve_preparation(
    config: &RuntreeConfig,
    repo_root: &str,
    worktree: &WorktreeInfo,
    selection: &str,
    task_id: &str,
) -> RuntreeResult<ResolvedTask> {
    resolve_task_context(
        config,
        repo_root,
        worktree,
        selection,
        None,
        task_id,
        &BTreeMap::new(),
    )
}

pub fn task_lock_key(
    scope: ServiceScope,
    task_id: &str,
    repo_root: &str,
    worktree: &WorktreeInfo,
    run_id: &str,
) -> String {
    let owner = match scope {
        ServiceScope::Run => run_id,
        ServiceScope::Worktree => &worktree.path,
        ServiceScope::Repository => repo_root,
    };
    format!("task:{scope:?}:{task_id}:{owner}")
}

fn resolve_task_context(
    config: &RuntreeConfig,
    repo_root: &str,
    worktree: &WorktreeInfo,
    selection: &str,
    deployment: Option<&ResolvedDeployment>,
    task_id: &str,
    env_overrides: &BTreeMap<String, String>,
) -> RuntreeResult<ResolvedTask> {
    let task_cfg = config.tasks.get(task_id).ok_or_else(|| {
        let available: Vec<String> = config.tasks.keys().cloned().collect();
        RuntreeError::new(
            "TASK_NOT_FOUND",
            format!("Task \"{task_id}\" not found in config"),
            ExitCode::NotFound,
        )
        .with_hint(if available.is_empty() {
            "No tasks are defined under `tasks:` in the active configuration.".to_string()
        } else {
            format!("Available tasks: {}", available.join(", "))
        })
    })?;

    let run_id = crate::composition::run_id(repo_root, &worktree.path, selection);
    let run_dir_str = deployment.and_then(|d| d.run_dir.clone()).or_else(|| {
        crate::paths::run_scratch_dir(&run_id)
            .ok()
            .map(|p| p.to_string_lossy().to_string())
    });
    let worktree_data_dir_str = deployment
        .and_then(|d| d.worktree_data_dir.clone())
        .or_else(|| {
            crate::paths::worktree_data_dir(&worktree.path)
                .ok()
                .map(|p| p.to_string_lossy().to_string())
        });
    let root_path = Path::new(repo_root);
    let wt_path = if task_cfg.scope == ServiceScope::Repository {
        root_path
    } else {
        Path::new(&worktree.path)
    };
    let services = deployment.map_or(&[][..], |d| d.services.as_slice());
    let task_cwd_path = if task_cfg.dir == "." {
        wt_path.to_path_buf()
    } else {
        wt_path.join(&task_cfg.dir)
    };
    let task_cwd = task_cwd_path.to_string_lossy().to_string();

    let mut env_map = if let Some(ref env_from) = task_cfg.env_from {
        services.iter().find(|s| &s.id == env_from).ok_or_else(||
            RuntreeError::new("SERVICE_NOT_SELECTED",
                format!("Task `{task_id}` requires `{env_from}` through envFrom"), ExitCode::InvalidArgs)
                .with_hint(format!("Choose a run containing `{env_from}` or pass --select {env_from}=<environment>.")))?.env.clone()
    } else {
        deployment
            .filter(|_| task_cfg.scope == ServiceScope::Run)
            .map(|d| d.env.clone())
            .unwrap_or_default()
    };

    let task_db_slug = db_slug(&worktree.slug);
    let task_slot_str = env_map
        .get("RUNTREE_WORKTREE_SLOT")
        .cloned()
        .unwrap_or_else(|| {
            get_or_assign_worktree_slot(repo_root, &worktree.slug, worktree.is_main).to_string()
        });

    if task_cfg.env_from.is_none() {
        env_map.insert("RUNTREE_PROJECT".into(), config.project.clone());
        env_map.insert("RUNTREE_MAIN_PATH".into(), repo_root.into());
        if task_cfg.scope != ServiceScope::Repository {
            env_map.insert("RUNTREE_WORKTREE_PATH".into(), worktree.path.clone());
            env_map.insert("RUNTREE_WORKTREE_SLUG".into(), worktree.slug.clone());
            env_map.insert("RUNTREE_WORKTREE_SLOT".into(), task_slot_str.clone());
            env_map.insert("RUNTREE_WORKTREE_DB_SLUG".into(), task_db_slug.clone());
        }
        if task_cfg.scope == ServiceScope::Run {
            env_map.insert("RUNTREE_RUN_ID".into(), run_id.clone());
        }
    }
    // Always reconcile scratch directory env vars against the task's own scope, even when
    // inheriting from a service with a broader or narrower scope via `envFrom`.
    match task_cfg.scope {
        ServiceScope::Repository => {
            env_map.remove("RUNTREE_RUN_DIR");
            env_map.remove("RUNTREE_WORKTREE_DATA_DIR");
        }
        ServiceScope::Worktree => {
            env_map.remove("RUNTREE_RUN_DIR");
            if let Some(ref dd) = worktree_data_dir_str {
                env_map.insert("RUNTREE_WORKTREE_DATA_DIR".into(), dd.clone());
            }
        }
        ServiceScope::Run => {
            if let Some(ref dd) = worktree_data_dir_str {
                env_map.insert("RUNTREE_WORKTREE_DATA_DIR".into(), dd.clone());
            }
            if let Some(ref rd) = run_dir_str {
                env_map.insert("RUNTREE_RUN_DIR".into(), rd.clone());
            }
        }
    }
    let mut service_endpoints = BTreeMap::new();
    for s in services {
        let mut ep_ports: BTreeMap<String, String> = BTreeMap::new();
        for (pname, fixed) in &s.named_ports {
            if let Some(p) = s.allocated_ports.get(pname).copied().or(*fixed) {
                ep_ports.insert(pname.clone(), p.to_string());
            } else {
                ep_ports.insert(pname.clone(), port_preview(&s.id, Some(pname)));
            }
        }
        let mut endpoint = ServiceEndpointRef::new(
            &s.id,
            s.route.as_ref(),
            ep_ports,
            s.detect.as_ref().and_then(|d| d.port),
        )
        .with_environment(&s.environment, s.endpoint.as_deref())?;
        endpoint.exports = s.exports.clone();
        service_endpoints.insert(s.id.clone(), endpoint);
    }

    let empty_task_env = BTreeMap::new();
    let empty_task_tainted = BTreeSet::new();
    let task_export_taint: ServiceExportTaints = services
        .iter()
        .filter(|s| !s.export_taint.is_empty())
        .map(|s| (s.id.clone(), s.export_taint.clone()))
        .collect();
    let env_from_svc = task_cfg
        .env_from
        .as_deref()
        .and_then(|id| services.iter().find(|s| s.id == id));
    let mut task_tainted: BTreeSet<String> = env_from_svc
        .map(|s| s.tainted_env_keys.clone())
        .unwrap_or_default();
    let mut task_json_taints: BTreeMap<String, crate::composition::ExportTaint> = env_from_svc
        .map(|s| s.json_taints.clone())
        .unwrap_or_default();
    let mut effective_task_secrets = task_cfg.secrets.clone();
    if let Some(src_svc) = env_from_svc {
        effective_task_secrets.extend(src_svc.secret_patterns.iter().cloned());
    }
    let sensitive =
        std::cell::RefCell::new(deployment.map(|d| d.sensitive.clone()).unwrap_or_default());
    if !effective_task_secrets.is_empty() {
        for (key, val) in &env_map {
            if runtree_protocol::matches_secret_pattern(key, &effective_task_secrets) {
                task_tainted.insert(key.clone());
                sensitive.borrow_mut().record_secret(val);
            }
        }
    }
    for key in &task_cfg.env_passthrough {
        if !env_map.contains_key(key)
            && let Ok(val) = std::env::var(key)
        {
            if runtree_protocol::matches_secret_pattern(key, &effective_task_secrets) {
                task_tainted.insert(key.clone());
                sensitive.borrow_mut().record_secret(&val);
            }
            env_map.insert(key.clone(), val);
        }
    }
    let source = task_cfg
        .env_from
        .as_ref()
        .and_then(|id| service_endpoints.get(id));
    // Both preparation and runtime tasks receive the canonical selection key.
    // No runtime inputs or new task ownership dimensions are needed.
    let bindings = if config.contexts.is_empty() || selection.is_empty() {
        Default::default()
    } else {
        let pairs = crate::composition::Request::parse_pairs(selection.split(','))?;
        crate::composition::catalog(config).bindings(&pairs)
    };
    let base_task_tctx = TemplateCtx {
        contexts: crate::composition::ContextInputs {
            definitions: &config.contexts,
            bindings: &bindings,
        },
        sensitive: &sensitive,
        run_id: &run_id,
        run_dir: run_dir_str.as_deref(),
        project: &config.project,
        scope: &format!("tasks.{task_id}"),
        service_id: task_cfg.env_from.as_deref(),
        worktree,
        worktree_data_dir: worktree_data_dir_str.as_deref(),
        worktree_db_slug: &task_db_slug,
        worktree_slot: &task_slot_str,
        env_name: selection,
        service_origin: source.and_then(|e| e.origin.as_deref()),
        service_ws_origin: source.and_then(|e| e.ws_origin.as_deref()),
        service_url: source.and_then(|e| e.url.as_deref()),
        service_local_url: source.and_then(|e| e.local_url.as_deref()),
        service_public_url: source.and_then(|e| e.public_url.as_deref()),
        service_hostname: source.and_then(|e| e.hostname.as_deref()),
        service_port: source.and_then(|e| e.port.as_deref()),
        service_internal_url: source.and_then(|e| e.internal_url.as_deref()),
        service_ports: source.map(|e| &e.ports),
        service_endpoints: &service_endpoints,
        env_map: &empty_task_env,
        env_tainted: &empty_task_tainted,
        env_json_taints: None,
        secret_patterns: &effective_task_secrets,
        service_export_taint: &task_export_taint,
        taint_flag: None,
        missing_required_vars: None,
    };
    let mut files = task_cfg.env_files.clone();
    for file in &mut files {
        let path = match file {
            EnvFileEntry::Path(p) => p,
            EnvFileEntry::Detailed(f) => &mut f.path,
        };
        *path = interpolate_string(
            path,
            &base_task_tctx.with_env_and_json(&env_map, &task_tainted, &task_json_taints),
        )?;
    }
    let ResolvedEnvFiles {
        vars: task_file_vars,
        secret_keys: task_file_secrets,
        ..
    } = resolve_env_files(
        &task_cwd_path,
        wt_path,
        &task_cfg.dir,
        &[wt_path, root_path],
        &files,
        false,
        &mut BTreeSet::new(),
        &mut BTreeMap::new(),
        &mut BTreeSet::new(),
        None,
        None,
        &sensitive.borrow(),
        None,
    )
    .map_err(|err| {
        with_resolution_context(
            sensitive.borrow().redact_error(err),
            worktree,
            selection,
            None,
            &format!("tasks.{task_id}.envFiles"),
            "resolve",
        )
    })?;
    for (k, v) in task_file_vars {
        if task_file_secrets.contains(&k)
            || runtree_protocol::matches_secret_pattern(&k, &effective_task_secrets)
        {
            task_tainted.insert(k.clone());
            sensitive.borrow_mut().record_secret(&v);
        } else {
            task_tainted.remove(&k);
        }
        task_json_taints.remove(&k);
        env_map.insert(k, v);
    }
    let mut task_explicit = BTreeSet::new();
    let mut task_warnings = Vec::new();
    let mut task_applied_patches = 0usize;
    let mut task_assumed_patches = Vec::new();
    for (k, v) in &task_cfg.env {
        let field = format!("tasks.{task_id}.env.{k}");
        if let EnvEval::Value {
            value,
            tainted: expr_tainted,
            mixed_json,
            json_taint,
            ..
        } = interpolate_env_value(
            v,
            &base_task_tctx.with_env_and_json(&env_map, &task_tainted, &task_json_taints),
            &field,
        )? {
            let key_is_secret =
                runtree_protocol::matches_secret_pattern(k, &effective_task_secrets);
            if key_is_secret {
                task_tainted.insert(k.clone());
                task_json_taints.remove(k);
                sensitive.borrow_mut().record_secret(&value);
            } else if let Some(jt) = json_taint {
                task_tainted.insert(k.clone());
                if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&value) {
                    jt.record_tainted_values(&parsed, &mut sensitive.borrow_mut());
                }
                task_json_taints.insert(k.clone(), jt);
            } else if expr_tainted {
                task_tainted.insert(k.clone());
                task_json_taints.remove(k);
                if !(mixed_json && value.trim().starts_with(['{', '['])) {
                    sensitive.borrow_mut().record_secret(&value);
                }
            } else {
                task_tainted.remove(k);
                task_json_taints.remove(k);
            }
            env_map.insert(k.clone(), value);
            task_explicit.insert(k.clone());
        }
    }
    apply_env_json_and_patch(
        &task_cfg.env_json,
        &task_cfg.env_json_patch,
        &mut env_map,
        &mut task_tainted,
        &mut task_json_taints,
        &mut task_explicit,
        &mut task_warnings,
        &mut task_applied_patches,
        &mut task_assumed_patches,
        task_id,
        &base_task_tctx,
        None,
    )?;

    for (k, v) in env_overrides {
        if runtree_protocol::matches_secret_pattern(k, &effective_task_secrets) {
            task_tainted.insert(k.clone());
            sensitive.borrow_mut().record_secret(v);
        } else {
            task_tainted.remove(k);
        }
        task_json_taints.remove(k);
        env_map.insert(k.clone(), v.clone());
    }

    let tctx = base_task_tctx.with_env_and_json(&env_map, &task_tainted, &task_json_taints);
    let (command, resolved_file) = if let Some(ref rel_file) = task_cfg.file {
        let trimmed = rel_file.trim();
        let candidate_in_dir = task_cwd_path.join(trimmed);
        let candidate_in_wt = wt_path.join(trimmed);
        let chosen = if candidate_in_dir.is_file() {
            candidate_in_dir
        } else {
            candidate_in_wt
        };
        let chosen_str = chosen.to_string_lossy().to_string();
        (format!("file:{trimmed}"), Some(chosen_str))
    } else {
        let raw_cmd = task_cfg.command.as_deref().unwrap_or_default();
        let rendered = if task_cfg.interpolate {
            interpolate_probe_string(raw_cmd, &tctx)?
        } else {
            raw_cmd.to_string()
        };
        (rendered, None)
    };
    let timeout_ms = parse_duration_ms(&task_cfg.timeout)?;

    let mut check = task_cfg.check.as_ref().map(|c| c.expanded());
    if let Some(c) = &mut check
        && task_cfg.interpolate
    {
        c.command = interpolate_probe_string(&c.command, &tctx)?;
    }
    Ok(ResolvedTask {
        scope: task_cfg.scope,
        lock_key: task_lock_key(task_cfg.scope, task_id, repo_root, worktree, &run_id),
        check,
        sensitive: sensitive.into_inner(),
        id: task_id.to_string(),
        dir: task_cfg.dir.clone(),
        cwd: task_cwd,
        command,
        shell: task_cfg.shell.clone(),
        file: resolved_file,
        description: task_cfg.description.clone(),
        env_from: task_cfg.env_from.clone(),
        depends_on: task_cfg.depends_on.clone(),
        env: env_map,
        tainted_env_keys: task_tainted,
        timeout_ms,
        confirm: task_cfg.confirm.unwrap_or_default() || deployment.is_some_and(|d| d.confirm),
    })
}

/// Resolves an ad-hoc `runtree exec` command target against a resolved deployment:
/// - With `service_id: Some(id)`: targets that service's `cwd`, full resolved `env`, and `envExclude`.
/// - With `service_id: None`: targets the worktree root with the run's built-in variables
///   and proxy settings. Service environment variables require a selected service.
/// - Applies optional `--cwd` override (relative to worktree root, or absolute) and `--set KEY=VAL` overrides last.
#[allow(clippy::too_many_arguments)]
pub fn resolve_exec_target(
    config: &RuntreeConfig,
    deployment: &ResolvedDeployment,
    service_id: Option<&str>,
    cwd_override: Option<&str>,
    shell: Option<String>,
    command: Vec<String>,
    env_overrides: &BTreeMap<String, String>,
) -> RuntreeResult<ResolvedExec> {
    if command.is_empty() || command[0].trim().is_empty() {
        return Err(RuntreeError::new(
            "INVALID_ARGS",
            "No command provided to `runtree exec`",
            ExitCode::InvalidArgs,
        )
        .with_hint(
            "Pass a command after `--`, e.g. `runtree exec -s api -- ./test` or `runtree exec -- env`.",
        ));
    }

    let (resolved_svc_id, default_cwd, mut env_map, mut tainted_env_keys, env_exclude, secret_pats) =
        match service_id {
            Some(id) => {
                let svc = deployment
                    .services
                    .iter()
                    .find(|s| s.id == id)
                    .ok_or_else(|| {
                        let available: Vec<&str> =
                            deployment.services.iter().map(|s| s.id.as_str()).collect();
                        RuntreeError::new(
                            "SERVICE_NOT_FOUND",
                            format!(
                                "Service \"{id}\" is not enabled in environment \"{}\"",
                                deployment.env_name
                            ),
                            ExitCode::NotFound,
                        )
                        .with_hint(if available.is_empty() {
                            "No services are enabled in this environment.".to_string()
                        } else {
                            format!(
                                "Enabled services in \"{}\": {}",
                                deployment.env_name,
                                available.join(", ")
                            )
                        })
                    })?;
                let excl = svc.env_exclude.clone();
                let pats = svc.secret_patterns.clone();
                let _ = config;
                (
                    Some(svc.id.clone()),
                    svc.cwd.clone(),
                    svc.env.clone(),
                    svc.effective_tainted_env_keys(false),
                    excl,
                    pats,
                )
            }
            None => (
                None,
                deployment.worktree.path.clone(),
                deployment.env.clone(),
                BTreeSet::new(),
                Vec::new(),
                Vec::new(),
            ),
        };

    let cwd = match cwd_override.map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => {
            let p = Path::new(raw);
            if p.is_absolute() {
                p.to_string_lossy().to_string()
            } else {
                Path::new(&deployment.worktree.path)
                    .join(p)
                    .to_string_lossy()
                    .to_string()
            }
        }
        None => default_cwd,
    };

    let mut sensitive = deployment.sensitive.clone();
    for (k, v) in env_overrides {
        if runtree_protocol::matches_secret_pattern(k, &secret_pats) {
            tainted_env_keys.insert(k.clone());
            sensitive.record_secret(v);
        } else {
            tainted_env_keys.remove(k);
        }
        env_map.insert(k.clone(), v.clone());
    }

    let normalized_shell = shell
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    Ok(ResolvedExec {
        sensitive,
        service_id: resolved_svc_id,
        cwd,
        command,
        shell: normalized_shell,
        env: env_map,
        tainted_env_keys,
        env_exclude,
        confirm: deployment.confirm,
    })
}
