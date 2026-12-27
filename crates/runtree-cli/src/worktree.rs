use serde_json::json;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use runtree_core::command::worktree_arg;
use runtree_core::config::load_config;
use runtree_core::cow::disk_usage_bytes;

use runtree_core::state::{
    list_worktree_slots_for_repo, release_all_shared_owners_for_worktree, release_worktree_slot,
};
use runtree_core::worktree_state::{list_worktree_states_for_repo, remove_worktree_state};
use runtree_core::worktrees::{
    HydrateOptions, HydrateStepFilter, create_worktree_with_machine_base_dir, hydrate_worktree,
    inspect_worktree_activity_age_secs, inspect_worktree_git_cleanliness, prune_git_worktrees,
    remove_worktree, resolve_worktree, run_post_remove_hooks,
};
use runtree_daemon::client::DaemonClient;
use runtree_daemon::orchestrator::{StopOptions, stop_all_deployments};
use runtree_protocol::{
    ExitCode, RepoContext, RuntreeConfig, RuntreeError, RuntreeResult, ServiceScope, WorktreeInfo,
    parse_age_duration_secs,
};

use crate::cli_args::WtCommands;
use crate::lifecycle::{
    ConfirmationDecision, enforce_confirmation_policy, prompt_cli_confirmation,
};
use crate::output::{self, outln, print_json_ok, should_emit_json};
use crate::{is_tty_interactive, target};

pub(crate) fn task_phases(
    env: &runtree_protocol::EnvironmentConfig,
) -> [(&'static str, &[String]); 5] {
    [
        ("prepare", &env.prepare),
        ("beforeStart", &env.before_start),
        ("afterReady", &env.after_ready),
        ("beforeStop", &env.before_stop),
        ("afterStop", &env.after_stop),
    ]
}

pub(crate) fn task_preview(config: &RuntreeConfig, ids: &[&str]) -> Vec<serde_json::Value> {
    ids.iter()
        .map(|&id| {
            let t = &config.tasks[id];
            json!({"taskId":id,"scope":t.scope,"status":"planned",
            "watch": t.watch,"interval": t.interval,
            "check": t.check.as_ref().map(|_|"unevaluated")})
        })
        .collect()
}

pub(crate) async fn handle_wt_cmd(
    ctx: &RepoContext,
    explicit_cfg: Option<&Path>,
    target: &WorktreeInfo,
    action: WtCommands,
    selector: Option<&str>,
    json_flag: bool,
    quiet: bool,
) -> RuntreeResult<ExitCode> {
    if !ctx.is_git_repo {
        return Err(RuntreeError::new(
            "NOT_A_GIT_REPO",
            format!("Not inside a git repository: {}", ctx.repo_root),
            ExitCode::InvalidArgs,
        )
        .with_hint("Initialize git (`git init`) to manage parallel worktrees with `runtree wt`."));
    }
    let wt_path = PathBuf::from(&target.path);
    let repo_root = PathBuf::from(&ctx.repo_root);

    let require_unrestricted_git = |op: &str| -> RuntreeResult<()> {
        if ctx.git_sandbox_restricted {
            return Err(RuntreeError::new(
                "SANDBOX_GIT_BLOCKED",
                format!(
                    "Cannot run `runtree wt {op}` inside a restricted sandbox: git worktree metadata in {} is blocked.",
                    ctx.repo_root
                ),
                ExitCode::GeneralError,
            )
            .with_detail("sandboxRestricted", json!(true))
            .with_detail("mainRepoRoot", json!(ctx.repo_root))
            .with_detail("currentWorktree", json!(ctx.current_worktree))
            .with_hint(
                "Re-run unsandboxed so git can access the main repository's `.git/worktrees` directory.",
            ));
        }
        Ok(())
    };

    match action {
        WtCommands::List { disk } => {
            require_unrestricted_git("list")?;
            let mut disk_by_slug: BTreeMap<String, serde_json::Value> = BTreeMap::new();
            let mut total_apparent_bytes: u64 = 0;
            let mut total_allocated_bytes: u64 = 0;

            for wt in &ctx.worktrees {
                if disk {
                    let (apparent, allocated) = if Path::new(&wt.path).is_dir() {
                        disk_usage_bytes(Path::new(&wt.path))
                    } else {
                        (0, 0)
                    };
                    total_apparent_bytes = total_apparent_bytes.saturating_add(apparent);
                    total_allocated_bytes = total_allocated_bytes.saturating_add(allocated);
                    disk_by_slug.insert(
                        wt.slug.clone(),
                        json!({
                            "apparentBytes": apparent,
                            "allocatedBytes": allocated,
                        }),
                    );
                }
            }
            if should_emit_json(json_flag) {
                let mut payload = json!({ "worktrees": ctx.worktrees });
                if let Some(map) = payload.as_object_mut()
                    && disk
                {
                    map.insert("diskBySlug".into(), json!(disk_by_slug));
                    map.insert("totalApparentBytes".into(), json!(total_apparent_bytes));
                    map.insert("totalAllocatedBytes".into(), json!(total_allocated_bytes));
                }
                print_json_ok(payload, &[]);
            } else {
                for wt in &ctx.worktrees {
                    let cur = if wt.path == ctx.current_worktree_path {
                        "*"
                    } else {
                        " "
                    };
                    let disk_col = if disk {
                        let d = disk_by_slug.get(&wt.slug);
                        let apparent = d.and_then(|v| v["apparentBytes"].as_u64()).unwrap_or(0);
                        let allocated = d.and_then(|v| v["allocatedBytes"].as_u64()).unwrap_or(0);
                        format!(
                            "  [{:>9} / {:>9} on disk]",
                            format_bytes_human(apparent),
                            format_bytes_human(allocated)
                        )
                    } else {
                        String::new()
                    };
                    outln!(
                        "{cur} {:<24} [{:<11}] {}{}",
                        wt.slug,
                        wt.origin.as_str(),
                        wt.path,
                        disk_col
                    );
                }
                if disk && !ctx.worktrees.is_empty() {
                    outln!(
                        "Total across {} worktree(s): {} apparent / {} allocated on disk",
                        ctx.worktrees.len(),
                        format_bytes_human(total_apparent_bytes),
                        format_bytes_human(total_allocated_bytes)
                    );
                }
            }
            Ok(ExitCode::Ok)
        }
        WtCommands::Setup {
            services,
            yes,
            force,
            from_example,
            only,
            dry_run,
            compact,
        } => {
            let loaded = load_config(&wt_path, &repo_root, explicit_cfg)?;
            let catalog = runtree_core::composition::catalog(&loaded.config);
            let plan = match (selector, services.is_empty()) {
                (Some(_), false) => {
                    return Err(RuntreeError::new(
                        "SELECTION_CONFLICT",
                        "Specify a single selection",
                        ExitCode::InvalidArgs,
                    ));
                }
                (Some(s), true) => Some(catalog.resolve(s)?),
                (None, false) => Some(catalog.compose(&target::composition_request_with_hint(
                    &catalog,
                    None,
                    services,
                    vec![],
                    Some(runtree_core::composition::PresetHint::Flag {
                        command: "runtree wt setup",
                        suffix: if dry_run { "--dry-run" } else { "" },
                    }),
                )?)?),
                _ => None,
            };
            if !dry_run
                && let Some(ref p) = plan
                && !p.protected.is_empty()
            {
                let choices = p.key().replace(',', " ");
                let subject = format!("Worktree setup for \"{}\"", p.key());
                let decision = enforce_confirmation_policy(
                    loaded.machine.confirm_mode,
                    loaded.machine.confirm_mode_source.as_deref(),
                    yes,
                    is_tty_interactive(json_flag),
                    &subject,
                    &p.protected,
                    &format!(
                        "Review with `--dry-run`, or if authorized run `runtree wt setup {choices} {} --yes`.",
                        worktree_arg(&target.path)
                    ),
                )?;
                if decision == ConfirmationDecision::PromptInteractive {
                    prompt_cli_confirmation(
                        &format!("Set up protected selection \"{}\"?", p.key()),
                        "Confirm setup",
                        &p.protected,
                        &subject,
                    )?;
                }
            }
            let step_filter = match only {
                Some(ref raw) => Some(HydrateStepFilter::parse(raw).map_err(|msg| {
                    RuntreeError::new("INVALID_ARGS", msg, ExitCode::InvalidArgs)
                })?),
                None => None,
            };
            let res = hydrate_worktree(
                ctx,
                &loaded.config,
                Some(&loaded.config_path),
                target,
                &HydrateOptions {
                    force,
                    only: step_filter,
                    dry_run,
                    progress: output::stderr_progress_sink(!should_emit_json(json_flag) && !quiet),
                    allow_main: true,
                    from_example,
                },
            )?;
            let mut payload = serde_json::to_value(&res).unwrap();
            if let Some(plan) = &plan
                && step_filter.is_none()
            {
                let ids = plan.preparation(&loaded.config);
                payload["selections"] = json!(plan.selections);
                payload["protected"] = json!(plan.protected);
                if !plan.contexts.is_empty() {
                    payload["contexts"] = json!(plan.contexts);
                }
                payload["prepare"] = if dry_run {
                    json!(task_preview(&loaded.config, &ids))
                } else {
                    json!(
                        runtree_daemon::orchestrator::prepare_selection(
                            ctx,
                            &loaded.config,
                            target,
                            plan
                        )
                        .await?
                    )
                };
                if !should_emit_json(json_flag) && !quiet {
                    for task in payload["prepare"].as_array().unwrap() {
                        outln!("  task {} {}", task["taskId"], task["status"]);
                    }
                }
            }
            let choices = plan
                .as_ref()
                .map(|plan| plan.key().replace(',', " "))
                .unwrap_or_else(|| "-i".into());
            let next_actions = vec![format!(
                "runtree start {choices} {}",
                worktree_arg(&target.path)
            )];
            if should_emit_json(json_flag) {
                if compact {
                    let mut compact_payload = output::compact_setup(&res);
                    compact_payload["compact"] = json!(true);
                    compact_payload["worktree"] = json!(res.worktree_slug);
                    if let Some(sel) = payload.get("selections") {
                        compact_payload["selections"] = sel.clone();
                    }
                    if let Some(prep) = payload.get("prepare") {
                        compact_payload["prepare"] = prep.clone();
                    }
                    print_json_ok(compact_payload, &next_actions);
                } else {
                    print_json_ok(payload, &next_actions);
                }
            } else if !quiet {
                match res.status.as_str() {
                    "skipped-main" => {
                        outln!(
                            "`{}` is the main checkout. There are no files to bring over.",
                            res.worktree_slug
                        );
                    }
                    "not-configured" => {
                        outln!(
                            "No files to prepare. Use --from-example to create missing environment files from examples."
                        );
                    }
                    "already-hydrated" => {
                        outln!("No files changed in worktree `{}`.", res.worktree_slug);
                    }
                    "dry-run" => {
                        outln!(
                            "File setup preview for `{}`: {}",
                            res.worktree_slug,
                            if res.hydrated {
                                "no file changes planned"
                            } else {
                                "changes planned"
                            }
                        );
                        if !res.would_init_from_example.is_empty() {
                            outln!(
                                "  would create from examples: {}",
                                res.would_init_from_example.join(", ")
                            );
                        }
                        if !res.would_copy.is_empty() {
                            outln!(
                                "  would copy ({}): {}",
                                res.copy_source,
                                res.would_copy.join(", ")
                            );
                        }
                        if !res.would_clone.is_empty() {
                            outln!("  would clone: {}", res.would_clone.join(", "));
                        }
                        if !res.clone_skipped_unsupported.is_empty() {
                            outln!(
                                "  can't clone on this filesystem: {}",
                                res.clone_skipped_unsupported.join(", ")
                            );
                        }
                        if !res.would_symlink.is_empty() {
                            outln!("  would symlink: {}", res.would_symlink.join(", "));
                        }
                        if !res.git_visibility.is_empty() {
                            for issue in &res.git_visibility {
                                outln!(
                                    "  git visibility ({}): {} [{}]",
                                    issue.operation,
                                    issue.path,
                                    issue.status
                                );
                            }
                        }
                        if !res.skipped_existing.is_empty() {
                            outln!("  would skip existing: {}", res.skipped_existing.join(", "));
                        }
                        if !res.missing_sources.is_empty() {
                            outln!(
                                "  missing in the main checkout: {}",
                                res.missing_sources.join(", ")
                            );
                        }
                        for w in &res.warnings {
                            outln!("  ⚠ warning: {w}");
                        }
                    }
                    _ => {
                        outln!(
                            "File setup for worktree `{}` ({}ms):",
                            res.worktree_slug,
                            res.duration_ms
                        );
                        if !res.initialized_from_example.is_empty() {
                            outln!(
                                "  created from examples: {}",
                                res.initialized_from_example.join(", ")
                            );
                        }
                        if !res.copied.is_empty() {
                            outln!("  copied ({}): {}", res.copy_source, res.copied.join(", "));
                        }
                        if !res.cloned.is_empty() {
                            outln!("  cloned: {}", res.cloned.join(", "));
                        }
                        if !res.clone_skipped_unsupported.is_empty() {
                            outln!(
                                "  skipped because this filesystem can't clone: {}",
                                res.clone_skipped_unsupported.join(", ")
                            );
                        }
                        if !res.symlinked.is_empty() {
                            outln!("  symlinked: {}", res.symlinked.join(", "));
                        }
                        if !res.skipped_existing.is_empty() {
                            outln!("  skipped existing: {}", res.skipped_existing.join(", "));
                        }
                        if !res.missing_sources.is_empty() {
                            outln!(
                                "  missing in the main checkout: {}",
                                res.missing_sources.join(", ")
                            );
                        }
                        for w in &res.warnings {
                            outln!("  ⚠ warning: {w}");
                        }
                    }
                }
                outln!("Next: {}", next_actions[0]);
            }
            Ok(ExitCode::Ok)
        }
        WtCommands::New {
            branch,
            from,
            base_dir,
        } => {
            require_unrestricted_git("new")?;
            let loaded = load_config(&wt_path, &repo_root, explicit_cfg)?;
            let created = create_worktree_with_machine_base_dir(
                ctx,
                &loaded.config,
                Some(&loaded.config_path),
                &branch,
                from.as_deref(),
                base_dir.as_deref(),
                loaded.machine.worktree_base_dir.as_deref(),
            )?;
            if should_emit_json(json_flag) {
                print_json_ok(
                    json!({
                        "worktree": created.worktree,
                        "copied": created.copied,
                        "cloned": created.cloned,
                        "symlinked": created.symlinked,
                    }),
                    &[format!(
                        "runtree start -i {}",
                        worktree_arg(&created.worktree.path)
                    )],
                );
            } else if !quiet {
                outln!(
                    "✓ Created worktree `{}` at {}",
                    created.worktree.slug,
                    created.worktree.path
                );
            }
            Ok(ExitCode::Ok)
        }
        WtCommands::Rm { worktree, force } => {
            require_unrestricted_git("rm")?;
            let target = resolve_worktree(ctx, Some(&worktree))?;
            let loaded_cfg = load_config(Path::new(&target.path), &repo_root, explicit_cfg).ok();
            // Always stop managed services gracefully first so shell traps and
            // `beforeStop`/`afterStop` hooks run (escalating to SIGKILL only after
            // `stopTimeout`). `--force` applies to `git worktree remove --force`.
            stop_all_deployments(
                ctx,
                Some(&target.path),
                &StopOptions {
                    force: false,
                    ..Default::default()
                },
            )
            .await?;
            let ctx_c = ctx.clone();
            let cfg_c = loaded_cfg.as_ref().map(|l| l.config.clone());
            let target_c = target.clone();
            let pre_remove_ran = tokio::task::spawn_blocking(move || {
                remove_worktree(&ctx_c, cfg_c.as_ref(), &target_c, force)
            })
            .await
            .map_err(|e| {
                RuntreeError::new(
                    "WORKTREE_REMOVE_ERROR",
                    format!("Worktree removal task failed: {e}"),
                    ExitCode::GeneralError,
                )
            })??;
            if should_emit_json(json_flag) {
                print_json_ok(
                    json!({
                        "removed": target.slug,
                        "path": target.path,
                        "preRemoveRan": pre_remove_ran,
                    }),
                    &[],
                );
            } else if !quiet {
                outln!("✓ Removed worktree `{}` ({})", target.slug, target.path);
            }
            Ok(ExitCode::Ok)
        }
        WtCommands::Gc {
            dry_run,
            prune_git,
            stale,
            force,
        } => {
            require_unrestricted_git("gc")?;
            let stale_threshold_secs = match stale.as_deref() {
                Some(raw) => Some(parse_age_duration_secs(raw)?),
                None => None,
            };
            let loaded_cfg = load_config(&wt_path, &repo_root, explicit_cfg).ok();

            let live_slugs: std::collections::BTreeSet<String> = ctx
                .worktrees
                .iter()
                .filter(|w| Path::new(&w.path).is_dir())
                .map(|w| w.slug.clone())
                .collect();

            struct OrphanWorktree {
                slug: String,
                path: String,
                slot: u32,
                has_stamp: bool,
                orphan_pane_ids: Vec<String>,
            }

            let mut orphans: BTreeMap<String, OrphanWorktree> = BTreeMap::new();

            // 1. Stale cleanup records in `~/.runtree/worktrees/*.json` whose directories vanished
            for rec in list_worktree_states_for_repo(&ctx.repo_root) {
                if rec.worktree_path != ctx.repo_root && !Path::new(&rec.worktree_path).is_dir() {
                    orphans.insert(
                        rec.worktree_slug.clone(),
                        OrphanWorktree {
                            slug: rec.worktree_slug,
                            path: rec.worktree_path,
                            slot: rec.slot,
                            has_stamp: true,
                            orphan_pane_ids: vec![],
                        },
                    );
                }
            }

            // 2. Leaked numeric slots in `~/.runtree/state.json` not belonging to any live worktree
            for (slug, slot) in list_worktree_slots_for_repo(&ctx.repo_root) {
                if !live_slugs.contains(&slug) {
                    orphans
                        .entry(slug.clone())
                        .and_modify(|o| {
                            if o.slot == 0 {
                                o.slot = slot;
                            }
                        })
                        .or_insert(OrphanWorktree {
                            slug,
                            path: String::new(),
                            slot,
                            has_stamp: false,
                            orphan_pane_ids: vec![],
                        });
                }
            }

            // 3. Live daemon panes belonging to deleted worktree directories
            let mut daemon_client = DaemonClient::try_connect().await?;
            let (all_panes, runs) = match daemon_client.as_mut() {
                Some(c) => {
                    if !dry_run {
                        c.ensure_compatible().await?;
                    }
                    (c.list_panes().await?, c.ping().await?.runs)
                }
                None => (vec![], vec![]),
            };
            for pane in &all_panes {
                if pane.repo_root == ctx.repo_root
                    && pane.scope != ServiceScope::Repository
                    && !Path::new(&pane.worktree_path).is_dir()
                {
                    orphans
                        .entry(pane.worktree_slug.clone())
                        .and_modify(|o| {
                            if o.path.is_empty() {
                                o.path = pane.worktree_path.clone();
                            }
                            o.orphan_pane_ids.push(pane.pane_id.clone());
                        })
                        .or_insert(OrphanWorktree {
                            slug: pane.worktree_slug.clone(),
                            path: pane.worktree_path.clone(),
                            slot: 0,
                            has_stamp: false,
                            orphan_pane_ids: vec![pane.pane_id.clone()],
                        });
                }
            }

            let mut cleaned_reports: Vec<serde_json::Value> = Vec::new();
            let post_remove_progress =
                output::stderr_progress_sink(!should_emit_json(json_flag) && !quiet);

            let shared_lock =
                runtree_protocol::DeploymentKey::shared_operation_lock(&ctx.repo_root);
            for orphan in orphans.values() {
                if dry_run {
                    let would_run_post_remove = loaded_cfg
                        .as_ref()
                        .map(|l| l.config.worktree.post_remove.clone())
                        .unwrap_or_default();
                    cleaned_reports.push(json!({
                        "slug": orphan.slug,
                        "path": if orphan.path.is_empty() { serde_json::Value::Null } else { json!(orphan.path) },
                        "slot": orphan.slot,
                        "hasStamp": orphan.has_stamp,
                        "orphanPanes": orphan.orphan_pane_ids.len(),
                        "wouldRunPostRemove": would_run_post_remove,
                    }));
                    continue;
                }

                let mut stopped_panes = 0usize;
                if let Some(ref mut client) = daemon_client {
                    client.acquire_op_lock(&shared_lock, "gc", 0).await?;
                    for pid in &orphan.orphan_pane_ids {
                        if client.close_pane(pid).await.is_ok() {
                            stopped_panes += 1;
                        }
                    }
                }

                let mut stopped_shared_services: Vec<String> = Vec::new();
                if !orphan.path.is_empty() {
                    let affected =
                        release_all_shared_owners_for_worktree(&ctx.repo_root, &orphan.path)?;
                    for (env_name, service_id, remaining) in affected {
                        if remaining.is_empty()
                            && let Some(ref mut client) = daemon_client
                        {
                            let shared_pane_ids: Vec<String> = all_panes
                                .iter()
                                .filter(|p| {
                                    p.repo_root == ctx.repo_root
                                        && p.scope == ServiceScope::Repository
                                        && p.env_name == env_name
                                        && p.service_id == service_id
                                })
                                .map(|p| p.pane_id.clone())
                                .collect();
                            if !shared_pane_ids.is_empty() {
                                for spid in shared_pane_ids {
                                    let _ = client.close_pane(&spid).await;
                                }
                                stopped_shared_services.push(format!("{service_id}@{env_name}"));
                            }
                        }
                    }
                }

                if let Some(ref mut client) = daemon_client {
                    client.release_op_lock(&shared_lock).await?;
                }
                let post_remove_ran = if let Some(ref loaded) = loaded_cfg {
                    let cfg_c = loaded.config.clone();
                    let repo_root_c = ctx.repo_root.clone();
                    let slug_c = orphan.slug.clone();
                    let path_c = orphan.path.clone();
                    let slot = orphan.slot;
                    let progress_c = post_remove_progress.clone();
                    tokio::task::spawn_blocking(move || {
                        run_post_remove_hooks(
                            &cfg_c,
                            &repo_root_c,
                            &slug_c,
                            &path_c,
                            slot,
                            &progress_c,
                        )
                    })
                    .await
                    .map_err(|e| {
                        RuntreeError::new(
                            "HOOK_EXEC_ERROR",
                            format!("postRemove hook task failed: {e}"),
                            ExitCode::GeneralError,
                        )
                    })??
                } else {
                    vec![]
                };

                release_worktree_slot(&ctx.repo_root, &orphan.slug);
                if !orphan.path.is_empty() {
                    remove_worktree_state(&orphan.path);
                    if let Ok(data_dir) = runtree_core::paths::worktree_data_dir(&orphan.path) {
                        runtree_core::paths::remove_scratch_dir_if_exists(&data_dir);
                    }
                }

                cleaned_reports.push(json!({
                    "slug": orphan.slug,
                    "path": if orphan.path.is_empty() { serde_json::Value::Null } else { json!(orphan.path) },
                    "slotReleased": orphan.slot,
                    "stoppedPanes": stopped_panes,
                    "stoppedSharedServices": stopped_shared_services,
                    "postRemoveRan": post_remove_ran,
                }));
            }

            // 4. Optional stale linked-worktree sweep (`--stale <AGE>`)
            let mut stale_candidates: Vec<serde_json::Value> = Vec::new();
            let mut stale_removed: Vec<serde_json::Value> = Vec::new();
            let mut stale_skipped: Vec<serde_json::Value> = Vec::new();
            let mut reclaimed_bytes: u64 = 0;
            let mut reclaimed_apparent_bytes: u64 = 0;

            if let Some(threshold_secs) = stale_threshold_secs {
                let main_root_path = Path::new(&ctx.repo_root);
                for wt in &ctx.worktrees {
                    if wt.is_main || !Path::new(&wt.path).is_dir() {
                        continue;
                    }
                    let age_secs =
                        inspect_worktree_activity_age_secs(Path::new(&wt.path)).unwrap_or(0);
                    if age_secs < threshold_secs {
                        continue;
                    }

                    if wt.path == ctx.current_worktree_path && !force {
                        stale_skipped.push(json!({
                            "slug": wt.slug,
                            "path": wt.path,
                            "ageSecs": age_secs,
                            "reason": "current-worktree",
                        }));
                        continue;
                    }

                    let active_panes: Vec<String> = all_panes
                        .iter()
                        .filter(|p| {
                            p.repo_root == ctx.repo_root
                                && p.scope != ServiceScope::Repository
                                && p.worktree_path == wt.path
                        })
                        .map(|p| p.pane_id.clone())
                        .collect();
                    let has_run = runs.iter().any(|run| {
                        run.key.repo_root == ctx.repo_root
                            && run.key.worktree_path.as_ref() == Some(&wt.path)
                    });
                    if (has_run || !active_panes.is_empty()) && !force {
                        stale_skipped.push(json!({
                            "slug": wt.slug,
                            "path": wt.path,
                            "ageSecs": age_secs,
                            "reason": "active-services",
                            "activePanes": active_panes.len(),
                        }));
                        continue;
                    }

                    let (is_clean, has_unpushed) =
                        inspect_worktree_git_cleanliness(Path::new(&wt.path), Some(main_root_path));
                    if !force && !is_clean {
                        stale_skipped.push(json!({
                            "slug": wt.slug,
                            "path": wt.path,
                            "ageSecs": age_secs,
                            "reason": "dirty-working-tree",
                        }));
                        continue;
                    }
                    if !force && has_unpushed {
                        stale_skipped.push(json!({
                            "slug": wt.slug,
                            "path": wt.path,
                            "ageSecs": age_secs,
                            "reason": "unpushed-commits",
                        }));
                        continue;
                    }

                    let loaded_cfg =
                        load_config(Path::new(&wt.path), &repo_root, explicit_cfg).ok();
                    let (apparent_bytes, allocated_bytes) = disk_usage_bytes(Path::new(&wt.path));
                    if dry_run {
                        let would_run_pre_remove = loaded_cfg
                            .as_ref()
                            .map(|l| l.config.worktree.pre_remove.clone())
                            .unwrap_or_default();
                        stale_candidates.push(json!({
                            "slug": wt.slug,
                            "path": wt.path,
                            "ageSecs": age_secs,
                            "apparentBytes": apparent_bytes,
                            "allocatedBytes": allocated_bytes,
                            "isClean": is_clean,
                            "hasUnpushedCommits": has_unpushed,
                            "wouldRunPreRemove": would_run_pre_remove,
                        }));
                        continue;
                    }

                    if force
                        && (has_run || !active_panes.is_empty())
                        && let Some(client) = daemon_client.as_mut()
                    {
                        // Do not hold `shared_lock` across `stop_all_deployments`, which acquires
                        // the repository lock on its own daemon connection.
                        stop_all_deployments(
                            ctx,
                            Some(&wt.path),
                            &StopOptions {
                                force,
                                ..Default::default()
                            },
                        )
                        .await?;
                        // A manually opened pane can outlive its run record.
                        client.acquire_op_lock(&shared_lock, "gc", 0).await?;
                        let close_res: RuntreeResult<()> = async {
                            for pane in client.list_panes().await? {
                                if active_panes.contains(&pane.pane_id) {
                                    client.close_pane(&pane.pane_id).await?;
                                }
                            }
                            Ok(())
                        }
                        .await;
                        let _ = client.release_op_lock(&shared_lock).await;
                        close_res?;
                    }

                    let ctx_c = ctx.clone();
                    let cfg_c = loaded_cfg.as_ref().map(|l| l.config.clone());
                    let wt_c = wt.clone();
                    let rm_res = tokio::task::spawn_blocking(move || {
                        remove_worktree(&ctx_c, cfg_c.as_ref(), &wt_c, force)
                    })
                    .await
                    .unwrap_or_else(|e| {
                        Err(RuntreeError::new(
                            "WORKTREE_REMOVE_ERROR",
                            format!("Worktree removal task failed: {e}"),
                            ExitCode::GeneralError,
                        ))
                    });
                    match rm_res {
                        Ok(pre_remove_ran) => {
                            reclaimed_bytes = reclaimed_bytes.saturating_add(allocated_bytes);
                            reclaimed_apparent_bytes =
                                reclaimed_apparent_bytes.saturating_add(apparent_bytes);
                            stale_removed.push(json!({
                                "slug": wt.slug,
                                "path": wt.path,
                                "ageSecs": age_secs,
                                "apparentBytes": apparent_bytes,
                                "allocatedBytes": allocated_bytes,
                                "preRemoveRan": pre_remove_ran,
                            }));
                        }
                        Err(err) => {
                            stale_skipped.push(json!({
                                "slug": wt.slug,
                                "path": wt.path,
                                "ageSecs": age_secs,
                                "reason": err.code,
                                "message": err.message,
                            }));
                        }
                    }
                }
            }

            let mut git_pruned = false;
            if prune_git && !dry_run {
                prune_git_worktrees(&repo_root)?;
                git_pruned = true;
            }

            if should_emit_json(json_flag) {
                let mut payload = json!({
                    "dryRun": dry_run,
                    "cleanedCount": cleaned_reports.len(),
                    "orphans": cleaned_reports,
                    "gitPruned": git_pruned,
                });
                if let Some(threshold_secs) = stale_threshold_secs
                    && let Some(map) = payload.as_object_mut()
                {
                    map.insert("staleThresholdSecs".into(), json!(threshold_secs));
                    map.insert("staleCandidates".into(), json!(stale_candidates));
                    map.insert("staleRemoved".into(), json!(stale_removed));
                    map.insert("staleSkipped".into(), json!(stale_skipped));
                    map.insert("reclaimedBytes".into(), json!(reclaimed_bytes));
                    map.insert(
                        "reclaimedApparentBytes".into(),
                        json!(reclaimed_apparent_bytes),
                    );
                }
                print_json_ok(payload, &[]);
            } else if !quiet {
                let has_stale_activity = !stale_candidates.is_empty()
                    || !stale_removed.is_empty()
                    || !stale_skipped.is_empty();
                if cleaned_reports.is_empty() && !has_stale_activity {
                    outln!(
                        "No orphaned{} worktree state found{}.",
                        if stale_threshold_secs.is_some() {
                            " or stale"
                        } else {
                            ""
                        },
                        if git_pruned {
                            " (ran `git worktree prune`)"
                        } else {
                            ""
                        }
                    );
                } else {
                    if !cleaned_reports.is_empty() {
                        if dry_run {
                            outln!(
                                "Dry run — found {} orphaned worktree(s) to clean:",
                                cleaned_reports.len()
                            );
                            for rep in &cleaned_reports {
                                outln!(
                                    "  • {} (slot {}, {} orphan pane(s))",
                                    rep["slug"].as_str().unwrap_or("?"),
                                    rep["slot"].as_u64().unwrap_or(0),
                                    rep["orphanPanes"].as_u64().unwrap_or(0)
                                );
                            }
                        } else {
                            outln!(
                                "✓ Cleaned {} orphaned worktree(s){}:",
                                cleaned_reports.len(),
                                if git_pruned {
                                    " and ran `git worktree prune`"
                                } else {
                                    ""
                                }
                            );
                            for rep in &cleaned_reports {
                                outln!(
                                    "  • {} (stopped {} pane(s), released slot {})",
                                    rep["slug"].as_str().unwrap_or("?"),
                                    rep["stoppedPanes"].as_u64().unwrap_or(0),
                                    rep["slotReleased"].as_u64().unwrap_or(0)
                                );
                            }
                        }
                    }
                    if dry_run && !stale_candidates.is_empty() {
                        outln!(
                            "Dry run — found {} stale worktree(s) eligible for removal:",
                            stale_candidates.len()
                        );
                        for cand in &stale_candidates {
                            outln!(
                                "  • {} ({} / {} on disk)",
                                cand["slug"].as_str().unwrap_or("?"),
                                format_bytes_human(cand["apparentBytes"].as_u64().unwrap_or(0)),
                                format_bytes_human(cand["allocatedBytes"].as_u64().unwrap_or(0))
                            );
                        }
                    } else if !stale_removed.is_empty() {
                        outln!(
                            "✓ Removed {} stale worktree(s) (reclaimed {} on disk / {} apparent):",
                            stale_removed.len(),
                            format_bytes_human(reclaimed_bytes),
                            format_bytes_human(reclaimed_apparent_bytes)
                        );
                        for rem in &stale_removed {
                            outln!(
                                "  • {} ({})",
                                rem["slug"].as_str().unwrap_or("?"),
                                rem["path"].as_str().unwrap_or("")
                            );
                        }
                    }
                    if !stale_skipped.is_empty() {
                        outln!("Skipped {} stale worktree(s):", stale_skipped.len());
                        for skip in &stale_skipped {
                            outln!(
                                "  • {} ({})",
                                skip["slug"].as_str().unwrap_or("?"),
                                skip["reason"].as_str().unwrap_or("protected")
                            );
                        }
                    }
                }
            }
            Ok(ExitCode::Ok)
        }
    }
}

pub(crate) fn format_bytes_human(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.1} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}
