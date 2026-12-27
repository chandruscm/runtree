use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use runtree_protocol::strip_ansi_escapes;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, IsTerminal, Write};
use std::path::Path;

use runtree_core::command::{runner_command, shell_arg, worktree_arg};
use runtree_core::config::load_config;
use runtree_core::detector::RuntimeSnapshot;
use runtree_core::resolver::{
    EnvFilePreview, ResolveOptions, extract_live_allocated_ports, get_default_env_name,
    resolve_task_with_overrides,
};

use runtree_core::worktrees::{HydrateOptions, hydrate_worktree, register_worktree_metadata};
use runtree_daemon::client::DaemonClient;
use runtree_daemon::live::{
    resolve_service_context, resolve_verify_context, validate_verify_targets,
};
use runtree_daemon::orchestrator::{
    StartOptions, StopOptions, check_managed_reuse, execute_task, prepare_task_ids_with_progress,
    restart_service_or_deployment_with_options, start_deployment, stop_all_deployments,
    stop_deployment, stop_selection,
};
use runtree_daemon::probes::run_verify_checks;
use runtree_protocol::{
    ConfirmMode, ExitCode, RepoContext, ResolvedDeployment, RpcPushEvent, RuntreeConfig,
    RuntreeError, RuntreeResult, ServiceOrigin, ServiceState, StdioMode, WaitSettledRequest,
    WorktreeInfo, is_valid_env_key, parse_duration_ms,
};

use crate::output::{self, lifecycle_json, outln, print_json_ok, should_emit_json};

use crate::cli_args::Commands;
use crate::worktree::task_preview;
use crate::{RunContext, eval_env_commands_cli, is_tty_interactive, prompts, selector_arg, target};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ConfirmationDecision {
    Proceed,
    PromptInteractive,
}

/// Evaluates machine-wide `policy.confirmMode` (`deny-all`, `tty-only`, `allow-yes`) for a
/// protected operation across all CLI entry points.
#[allow(clippy::too_many_arguments)]
pub(crate) fn enforce_confirmation_policy(
    confirm_mode: ConfirmMode,
    source: Option<&str>,
    yes: bool,
    interactive_tty: bool,
    subject: &str,
    protected: &[String],
    hint_cmd: &str,
) -> RuntreeResult<ConfirmationDecision> {
    match confirm_mode {
        ConfirmMode::DenyAll => {
            let mut err = RuntreeError::new(
                "CONFIRMATION_DENIED",
                format!(
                    "{subject} requires confirmation, which is blocked by machine policy (`policy.confirmMode: deny-all`)."
                ),
                ExitCode::ConfirmationRequired,
            )
            .with_detail("confirmMode", json!(confirm_mode));
            if !protected.is_empty() {
                err = err.with_detail("protected", json!(protected));
            }
            if let Some(src) = source {
                err = err.with_detail("policySource", json!(src));
            }
            let hint = match source {
                Some(src) => format!(
                    "Choose a selection that does not require confirmation, or update `policy.confirmMode` in `{src}` (`~/.runtree/config.yaml` / `/etc/runtree/config.yaml`)."
                ),
                None => "Choose a selection that does not require confirmation, or update `policy.confirmMode` in `~/.runtree/config.yaml` or `/etc/runtree/config.yaml`.".to_string(),
            };
            Err(err.with_hint(hint))
        }
        ConfirmMode::TtyOnly => {
            if !interactive_tty {
                let mut err = RuntreeError::new(
                    "CONFIRMATION_REQUIRED",
                    format!(
                        "{subject} requires interactive terminal confirmation (`policy.confirmMode: tty-only`); `--yes` is not allowed in non-TTY sessions."
                    ),
                    ExitCode::ConfirmationRequired,
                )
                .with_detail("confirmMode", json!(confirm_mode));
                if !protected.is_empty() {
                    err = err.with_detail("protected", json!(protected));
                }
                if let Some(src) = source {
                    err = err.with_detail("policySource", json!(src));
                }
                let hint = match source {
                    Some(src) => format!(
                        "Run interactively in a TTY to confirm, choose a non-protected selection, or update `policy.confirmMode` in `{src}`."
                    ),
                    None => "Run interactively in a TTY to confirm, or choose a non-protected selection.".to_string(),
                };
                return Err(err.with_hint(hint));
            }
            // Even when `--yes` is passed in a TTY, `tty-only` requires explicit interactive approval.
            Ok(ConfirmationDecision::PromptInteractive)
        }
        ConfirmMode::AllowYes => {
            if yes {
                Ok(ConfirmationDecision::Proceed)
            } else if interactive_tty {
                Ok(ConfirmationDecision::PromptInteractive)
            } else {
                let mut err = RuntreeError::new(
                    "CONFIRMATION_REQUIRED",
                    format!("{subject} requires confirmation."),
                    ExitCode::ConfirmationRequired,
                )
                .with_detail("confirmMode", json!(confirm_mode));
                if !protected.is_empty() {
                    err = err.with_detail("protected", json!(protected));
                }
                if let Some(src) = source {
                    err = err.with_detail("policySource", json!(src));
                }
                Err(err.with_hint(hint_cmd))
            }
        }
    }
}

/// Prompts interactively for confirmation (defaulting to No) when `enforce_confirmation_policy`
/// returns [`ConfirmationDecision::PromptInteractive`].
pub(crate) fn prompt_cli_confirmation(
    question: &str,
    summary: &str,
    protected: &[String],
    subject: &str,
) -> RuntreeResult<()> {
    let mut flow = prompts::Flow::default();
    let context = if protected.is_empty() {
        vec![]
    } else {
        runtree_tui::menu::confirmation_targets(protected)
    };
    let confirmed = flow
        .confirm(question, summary, &context, false)
        .map_err(|e| RuntreeError::new("PROMPT_ERROR", e.to_string(), ExitCode::GeneralError))?
        .unwrap_or(false);
    flow.finish()
        .map_err(|e| RuntreeError::new("PROMPT_ERROR", e.to_string(), ExitCode::GeneralError))?;
    if !confirmed {
        let mut err = RuntreeError::new(
            "CONFIRMATION_REQUIRED",
            format!("{subject} was not confirmed."),
            ExitCode::ConfirmationRequired,
        );
        if !protected.is_empty() {
            err = err.with_detail("protected", json!(protected));
        }
        return Err(err);
    }
    Ok(())
}

pub(crate) struct ConfirmationPrompt<'a> {
    pub(crate) confirm_mode: ConfirmMode,
    pub(crate) source: Option<&'a str>,
    pub(crate) yes: bool,
    pub(crate) interactive_tty: bool,
    pub(crate) subject: &'a str,
    pub(crate) protected: &'a [String],
    pub(crate) hint_cmd: &'a str,
    pub(crate) question: &'a str,
    pub(crate) summary: &'a str,
}

pub(crate) fn enforce_or_prompt_confirmation(prompt: &ConfirmationPrompt<'_>) -> RuntreeResult<()> {
    let decision = enforce_confirmation_policy(
        prompt.confirm_mode,
        prompt.source,
        prompt.yes,
        prompt.interactive_tty,
        prompt.subject,
        prompt.protected,
        prompt.hint_cmd,
    )?;
    if decision == ConfirmationDecision::PromptInteractive {
        prompt_cli_confirmation(
            prompt.question,
            prompt.summary,
            prompt.protected,
            prompt.subject,
        )?;
    }
    Ok(())
}

pub(crate) async fn handle_prepare_cmd(
    run: RunContext<'_>,
    cmd: Commands,
) -> RuntreeResult<ExitCode> {
    let commands = run.commands();
    let RunContext {
        ctx,
        wt,
        wt_path,
        repo_root,
        g_env,
        g_json,
        g_quiet,
        g_cfg,
        select,
        ..
    } = run;

    let Commands::Prepare {
        services,
        all,
        dry_run,
        from_example,
        yes,
        compact,
    } = cmd
    else {
        unreachable!()
    };

    let loaded = load_config(wt_path, repo_root, g_cfg)?;
    let prefix = commands.for_worktree(wt_path);

    let (plan_opt, prep_ids): (Option<runtree_core::composition::Composition>, Vec<String>) = if all
    {
        let catalog = runtree_core::composition::catalog(&loaded.config);
        let mut seen = BTreeSet::new();
        let mut ids = Vec::new();
        let mut protected_envs = Vec::new();
        for (svc_id, svc) in &loaded.config.services {
            for (env_name, env_cfg) in &svc.environments {
                if !env_cfg.prepare.is_empty() && catalog.protected(env_cfg) {
                    protected_envs.push(format!("{svc_id}={env_name}"));
                }
                for task_id in &env_cfg.prepare {
                    if seen.insert(task_id.clone()) {
                        ids.push(task_id.clone());
                    }
                }
            }
        }
        if !dry_run {
            let protected_tasks: Vec<String> = ids
                .iter()
                .filter(|id| {
                    loaded
                        .config
                        .tasks
                        .get(*id)
                        .is_some_and(|t| t.confirm.unwrap_or(false))
                })
                .cloned()
                .collect();
            if !protected_envs.is_empty() || !protected_tasks.is_empty() {
                let mut targets = protected_envs.clone();
                targets.extend(protected_tasks.iter().map(|id| format!("task:{id}")));
                let decision = enforce_confirmation_policy(
                    loaded.machine.confirm_mode,
                    loaded.machine.confirm_mode_source.as_deref(),
                    yes,
                    is_tty_interactive(g_json),
                    "One or more environments or preparation tasks",
                    &targets,
                    &format!(
                        "Review with `{prefix} prepare --all --dry-run`, or if authorized run `{prefix} prepare --all --yes`."
                    ),
                )
                .map_err(|mut err| {
                    if !protected_envs.is_empty() {
                        err = err.with_detail("protected", json!(protected_envs));
                    } else if let Some(ref mut map) = err.details {
                        map.remove("protected");
                    }
                    if !protected_tasks.is_empty() {
                        err = err.with_detail("protectedTasks", json!(protected_tasks));
                    }
                    err
                })?;
                if decision == ConfirmationDecision::PromptInteractive {
                    prompt_cli_confirmation(
                        "Prepare all environments, including targets that require confirmation?",
                        "Prepare environments",
                        &targets,
                        "Preparation (--all)",
                    )?;
                }
            }
        }
        (None, ids)
    } else {
        let catalog = runtree_core::composition::catalog(&loaded.config);
        let request = target::composition_request_with_hint(
            &catalog,
            g_env,
            services,
            select,
            Some(runtree_core::composition::PresetHint::Flag {
                command: "runtree prepare",
                suffix: if dry_run { "--dry-run" } else { "" },
            }),
        )?;
        let plan = catalog.compose(&request)?;
        if !dry_run && !plan.protected.is_empty() {
            let selection = plan.key().replace(',', " ");
            let subject = format!("Selection \"{}\"", plan.key());
            let hint = format!(
                "Review with `{prefix} prepare {selection} --dry-run`, or if authorized run `{prefix} prepare {selection} --yes`."
            );
            let question = format!("Prepare selection \"{}\"?", plan.key());
            enforce_or_prompt_confirmation(&ConfirmationPrompt {
                confirm_mode: loaded.machine.confirm_mode,
                source: loaded.machine.confirm_mode_source.as_deref(),
                yes,
                interactive_tty: is_tty_interactive(g_json),
                subject: &subject,
                protected: &plan.protected,
                hint_cmd: &hint,
                question: &question,
                summary: "Prepare selection",
            })?;
        }
        let ids: Vec<String> = plan
            .preparation(&loaded.config)
            .into_iter()
            .map(str::to_string)
            .collect();
        (Some(plan), ids)
    };

    let setup_result = Some(hydrate_worktree(
        ctx,
        &loaded.config,
        Some(&loaded.config_path),
        wt,
        &HydrateOptions {
            force: false,
            only: None,
            dry_run,
            progress: output::stderr_progress_sink(
                !dry_run && !should_emit_json(g_json) && !g_quiet,
            ),
            allow_main: from_example,
            from_example,
        },
    )?)
    .filter(|r| r.status != "skipped-main");

    let id_refs: Vec<&str> = prep_ids.iter().map(String::as_str).collect();
    let tasks_ran = if dry_run {
        None
    } else if let Some(ref plan) = plan_opt {
        let prepared = runtree_daemon::orchestrator::prepare_with_progress(
            ctx,
            &loaded.config,
            wt,
            plan,
            false,
            |id, status| {
                if !should_emit_json(g_json) && !g_quiet && matches!(status, "checking" | "running")
                {
                    output::err_outln!("  {status} task {id}");
                }
            },
        )
        .await?;
        Some(prepared.into_results())
    } else {
        let results =
            prepare_task_ids_with_progress(ctx, &loaded.config, wt, &id_refs, |id, status| {
                if !should_emit_json(g_json) && !g_quiet && matches!(status, "checking" | "running")
                {
                    output::err_outln!("  {status} task {id}");
                }
            })
            .await?;
        Some(results)
    };

    let next_actions = match &plan_opt {
        Some(plan) => {
            let choices = plan.key().replace(',', " ");
            vec![format!("{prefix} start {choices}")]
        }
        None => vec![format!("{prefix} start -i")],
    };

    if should_emit_json(g_json) {
        let tasks_json = match (&tasks_ran, compact) {
            (None, _) => json!(task_preview(&loaded.config, &id_refs)),
            (Some(results), true) => json!(
                results
                    .iter()
                    .map(|t| json!({
                        "taskId": t.task_id,
                        "status": t.status,
                        "durationMs": t.duration_ms,
                    }))
                    .collect::<Vec<_>>()
            ),
            (Some(results), false) => json!(results),
        };
        let mut payload = json!({
            "dryRun": dry_run,
            "worktree": wt.slug,
            "all": all,
            "tasksRan": tasks_json,
        });
        if let Some(ref setup) = setup_result {
            payload["setup"] = if compact {
                output::compact_setup(setup)
            } else {
                json!(setup)
            };
        } else if !compact {
            payload["setup"] = serde_json::Value::Null;
        }
        if let Some(ref plan) = plan_opt {
            payload["selections"] = json!(plan.selections);
            if let Some(ref preset) = plan.preset {
                payload["preset"] = json!(preset);
            }
        }
        if compact {
            payload["compact"] = json!(true);
        }
        print_json_ok(payload, &next_actions);
    } else if !g_quiet {
        let label = if dry_run {
            "Dry run prepare"
        } else {
            "Prepared"
        };
        if all {
            outln!("{label} {} (--all)", wt.slug);
        } else if let Some(ref plan) = plan_opt {
            outln!("{label} {} ({})", wt.slug, plan.key());
        }
        if let Some(ref setup) = setup_result {
            if dry_run {
                if !setup.would_init_from_example.is_empty() {
                    outln!(
                        "  would create from examples: {}",
                        setup.would_init_from_example.join(", ")
                    );
                }
                if !setup.would_copy.is_empty() {
                    outln!("  would copy: {}", setup.would_copy.join(", "));
                }
                if !setup.would_clone.is_empty() {
                    outln!("  would clone: {}", setup.would_clone.join(", "));
                }
                if !setup.would_symlink.is_empty() {
                    outln!("  would symlink: {}", setup.would_symlink.join(", "));
                }
            } else if setup.status == "hydrated" {
                let example_note = if setup.initialized_from_example.is_empty() {
                    String::new()
                } else {
                    format!(", {} from example", setup.initialized_from_example.len())
                };
                outln!(
                    "  ✓ worktree file setup ({} copied, {} cloned, {} symlinked{example_note} · {}ms)",
                    setup.copied.len(),
                    setup.cloned.len(),
                    setup.symlinked.len(),
                    setup.duration_ms
                );
            }
            for warning in &setup.warnings {
                outln!("  ⚠ warning: {warning}");
            }
        }
        match &tasks_ran {
            None => {
                if prep_ids.is_empty() {
                    outln!("  (no prepare tasks configured)");
                } else {
                    for id in &prep_ids {
                        outln!("  would evaluate prepare task `{id}`");
                    }
                }
            }
            Some(results) => {
                if results.is_empty() {
                    outln!("  (no prepare tasks configured)");
                } else {
                    for t in results {
                        outln!("  ✓ task {} {} ({}ms)", t.task_id, t.status, t.duration_ms);
                    }
                }
            }
        }
    }
    Ok(ExitCode::Ok)
}

pub(crate) async fn handle_wait_cmd(run: RunContext<'_>, cmd: Commands) -> RuntreeResult<ExitCode> {
    let RunContext {
        ctx,
        wt,
        wt_path,
        repo_root,
        g_env,
        g_id,
        g_json,
        g_quiet,
        g_cfg,
        ..
    } = run;
    let Commands::Wait { timeout, compact } = cmd else {
        unreachable!()
    };
    let timeout_ms = parse_duration_ms(&timeout)?;
    let mut client = DaemonClient::try_connect().await?.ok_or_else(|| {
        RuntreeError::new(
            "DAEMON_NOT_RUNNING",
            "runtree daemon is not running",
            ExitCode::NotFound,
        )
        .with_hint("Start a run first with `runtree start` before waiting for settle.")
    })?;
    client.ensure_compatible().await?;
    let expected_key = match g_env {
        Some(sel) if sel.contains('=') => Some(sel.to_owned()),
        Some(preset) => {
            let loaded = load_config(wt_path, repo_root, g_cfg)?;
            Some(
                runtree_core::composition::catalog(&loaded.config)
                    .resolve(preset)?
                    .key(),
            )
        }
        None => None,
    };
    let mut matching: Vec<_> = client
        .ping()
        .await?
        .runs
        .into_iter()
        .filter(|r| {
            r.key.repo_root == ctx.repo_root
                && r.key.worktree_path.as_ref() == Some(&wt.path)
                && g_id.is_none_or(|id| r.id == id)
                && expected_key.as_ref().is_none_or(|k| r.key.env_name == *k)
        })
        .collect();
    let active_run = match matching.len() {
        0 => {
            return Err(
                RuntreeError::new("RUN_NOT_FOUND", "No matching run", ExitCode::NotFound)
                    .with_hint("List active IDs with `runtree status --active --compact --json`."),
            );
        }
        1 => matching.remove(0),
        _ => {
            return Err(RuntreeError::new(
                "AMBIGUOUS_RUN",
                "Multiple runs match this worktree",
                ExitCode::Conflict,
            )
            .with_detail("runs", json!(matching))
            .with_hint("Pass --id <id> from `runtree status --active --compact --json`."));
        }
    };
    let resp = client
        .wait_settled(WaitSettledRequest {
            key: active_run.key,
            timeout_ms,
        })
        .await?;
    if should_emit_json(g_json) {
        let mut payload = json!({
            "runId": resp.run_id,
            "settled": resp.settled,
            "waitedMs": resp.waited_ms,
            "stale": resp.stale,
            "staleServices": resp.stale_services,
            "cursor": resp.cursor,
        });
        if compact {
            payload["compact"] = json!(true);
        }
        print_json_ok(payload, &[]);
    } else if !g_quiet {
        let stale_note = if resp.stale {
            let names: Vec<&str> = resp.stale_services.keys().map(String::as_str).collect();
            format!(" [stale: {}]", names.join(", "))
        } else {
            String::new()
        };
        outln!(
            "Run {} settled ({}ms, cursor={}){stale_note}",
            resp.run_id,
            resp.waited_ms,
            resp.cursor
        );
    }
    Ok(ExitCode::Ok)
}

pub(crate) async fn handle_start_cmd(
    run: RunContext<'_>,
    cmd: Commands,
) -> RuntreeResult<ExitCode> {
    let commands = run.commands();
    let RunContext {
        ctx,
        wt,
        wt_path,
        repo_root,
        g_env,
        g_json,
        g_quiet,
        g_cfg,
        select,
        ..
    } = run;

    match cmd {
        Commands::Start {
            services,
            interactive,
            save_preset,
            dry_run,
            configured,
            allow_missing_env,
            compact,
            no_reuse,
            yes,
            no_wait,
            no_tasks,
            no_setup,
            no_verify,
            no_tls,
            proxy,
            foreground,
            env_passthrough,
            refresh_env,
            ephemeral: _,
            exec,
            non_interactive,
            ci,
            exec_cmd,
        } => {
            if exec || non_interactive || ci.any_set() || !exec_cmd.is_empty() {
                return Err(RuntreeError::new(
                    "INVALID_ARGS",
                    "`--exec`, `--non-interactive`, trailing `-- <CMD...>`, and CI reporting/timeout flags require `--ephemeral`.",
                    ExitCode::InvalidArgs,
                )
                .with_hint("Pass `--ephemeral` with `--exec` or use `runtree ci`."));
            }
            if allow_missing_env && !dry_run {
                return Err(RuntreeError::new(
                    "INVALID_ARGS",
                    "`--allow-missing-env` can only be used together with `--dry-run`.",
                    ExitCode::InvalidArgs,
                )
                .with_hint(
                    "Pass `--dry-run --allow-missing-env` to preview an environment's structure without local secrets.",
                ));
            }
            let loaded = load_config(wt_path, repo_root, g_cfg)?;
            let catalog = runtree_core::composition::catalog(&loaded.config);
            let supplied = g_env.is_some() || !services.is_empty() || !select.is_empty();
            let request = target::composition_request_with_hint(
                &catalog,
                g_env,
                services,
                select,
                Some(runtree_core::composition::PresetHint::Flag {
                    command: "runtree start",
                    suffix: if dry_run { "--dry-run" } else { "" },
                }),
            )?;
            let prefix = commands.for_worktree(wt_path);
            let launch_flags = || {
                let mut flags = String::new();
                for (enabled, flag) in [
                    (no_reuse, " --no-external-reuse"),
                    (no_setup, " --no-setup"),
                    (no_tasks, " --no-tasks"),
                    (no_wait, " --no-wait"),
                    (no_verify, " --no-verify"),
                    (no_tls, " --no-tls"),
                    (proxy, " --proxy"),
                    (refresh_env, " --refresh-env"),
                ] {
                    if enabled {
                        flags.push_str(flag);
                    }
                }
                for key in env_passthrough.iter().filter(|key| is_valid_env_key(key)) {
                    flags.push_str(&format!(" --env-passthrough {}", shell_arg(key)));
                }
                flags
            };
            let mut confirmed_in_composer = false;
            let plan = if interactive {
                let mut flags = launch_flags();
                for (enabled, flag) in [
                    (dry_run, " --dry-run"),
                    (allow_missing_env, " --allow-missing-env"),
                    (configured, " --configured"),
                    (foreground, " --foreground"),
                    (yes, " --yes"),
                ] {
                    if enabled {
                        flags.push_str(flag);
                    }
                }
                if let Some(name) = &save_preset {
                    flags.push_str(&format!(" --save-preset {}", shell_arg(name)));
                }
                // Under `tty-only`, require explicit interactive confirmation even if `--yes` was passed.
                let composer_yes = yes && loaded.machine.confirm_mode == ConfirmMode::AllowYes;
                let Some(plan) = runtree_tui::composer::interactive(
                    &loaded.config,
                    repo_root,
                    &wt.slug,
                    supplied.then_some(request),
                    runtree_tui::composer::StartCommand {
                        prefix: commands.prefix.clone(),
                        flags,
                        dry_run,
                    },
                    composer_yes,
                    loaded.machine.confirm_mode,
                    loaded.machine.confirm_mode_source.as_deref(),
                )?
                else {
                    if should_emit_json(g_json) {
                        let mut payload = json!({"cancelled": true});
                        if compact {
                            payload["compact"] = json!(true);
                        }
                        print_json_ok(payload, &[]);
                    }
                    return Ok(ExitCode::Ok);
                };
                if !dry_run && !composer_yes && !plan.protected.is_empty() {
                    // The editor only returns protected live selections after interactive confirmation.
                    confirmed_in_composer = true;
                }
                plan
            } else {
                catalog.compose(&request)?
            };
            let env = plan.key();

            let selection = env.replace(',', " ");
            // Confirm before setup or envCommand evaluation can run.
            let env_requires_confirm = !plan.protected.is_empty();
            if env_requires_confirm
                && (!dry_run || loaded.machine.confirm_mode == ConfirmMode::DenyAll)
            {
                let subject = format!("Selection \"{env}\"");
                let decision = enforce_confirmation_policy(
                    loaded.machine.confirm_mode,
                    loaded.machine.confirm_mode_source.as_deref(),
                    yes,
                    confirmed_in_composer || is_tty_interactive(g_json),
                    &subject,
                    &plan.protected,
                    &format!("If authorized, run `{prefix} start {selection} --yes`."),
                )?;
                if decision == ConfirmationDecision::PromptInteractive && !confirmed_in_composer {
                    prompt_cli_confirmation(
                        &format!("Start selection \"{env}\"?"),
                        "Start selection",
                        &plan.protected,
                        &subject,
                    )?;
                }
            }

            if let Some(name) = save_preset {
                runtree_core::config::save_personal_preset(
                    repo_root,
                    &loaded.config,
                    &name,
                    &plan,
                )?;
            }
            // BEFORE `resolve_deployment` so freshly copied `.env` files and updated dependencies are ready immediately.
            let wt_setup_result = if !no_setup && loaded.config.worktree.auto_hydrate {
                Some(hydrate_worktree(
                    ctx,
                    &loaded.config,
                    Some(&loaded.config_path),
                    wt,
                    &HydrateOptions {
                        force: false,
                        only: None,
                        dry_run,
                        progress: output::stderr_progress_sink(
                            !dry_run && !should_emit_json(g_json) && !g_quiet,
                        ),
                        allow_main: false,
                        from_example: false,
                    },
                )?)
                .filter(|r| r.status != "skipped-main")
            } else {
                if !dry_run && !wt.is_main {
                    register_worktree_metadata(ctx, &loaded.config, Some(&loaded.config_path), wt);
                }
                None
            };

            let preparation = if no_tasks {
                vec![]
            } else {
                plan.preparation(&loaded.config)
            };
            if !dry_run {
                runtree_daemon::orchestrator::preflight_start_fixed_ports(
                    ctx,
                    &loaded.config,
                    wt,
                    &plan,
                    no_reuse,
                )
                .await?;
            }
            let prepared = if !dry_run && !no_tasks {
                runtree_daemon::orchestrator::prepare_with_progress(
                    ctx,
                    &loaded.config,
                    wt,
                    &plan,
                    true,
                    |id, status| {
                        if !should_emit_json(g_json)
                            && !g_quiet
                            && matches!(status, "checking" | "running")
                        {
                            output::err_outln!("  {status} task {id}");
                        }
                    },
                )
                .await?
            } else {
                Default::default()
            };
            if dry_run {
                let (env_cmd_values, missing_env_cmds) = eval_env_commands_cli(
                    &loaded.config,
                    &ctx.repo_root,
                    wt,
                    &env,
                    refresh_env,
                    allow_missing_env,
                )
                .await?;

                // Use one daemon sample for reuse decisions and live port interpolation.
                let mut preview_client = DaemonClient::try_connect().await?;
                let (d_panes, d_routes) = match &mut preview_client {
                    Some(c) => (c.list_panes().await?, c.list_routes().await?),
                    None => (vec![], vec![]),
                };
                let (allocated_ports, allocated_named_ports) = extract_live_allocated_ports(
                    &loaded.config,
                    &ctx.repo_root,
                    &wt.path,
                    &env,
                    &d_panes,
                    &d_routes,
                );
                let mut preview = EnvFilePreview {
                    preparation_pending: !preparation.is_empty(),
                    setup: wt_setup_result.as_ref(),
                    ..Default::default()
                };
                let mut inputs = ResolveOptions {
                    proxy_override: if proxy { Some(true) } else { None },
                    tls_override: no_tls.then_some(false),
                    allocated_ports,
                    allocated_named_ports,
                    allow_missing_required_env: allow_missing_env,
                    env_command_values: env_cmd_values,
                    missing_env_commands: missing_env_cmds,
                    env_passthrough: env_passthrough.clone(),
                    ..Default::default()
                };
                let mut dry_trace = Some(runtree_core::resolver::EnvironmentTrace::default());
                let resolution = runtree_core::resolver::resolve_inputs(
                    &loaded.config,
                    wt,
                    &env,
                    &ctx.repo_root,
                    &inputs,
                    Some(&mut preview),
                    dry_trace.as_mut(),
                );
                let validation_status = if !preview.missing.is_empty() {
                    Some("missing")
                } else if !preview.unverified.is_empty() {
                    Some("unverified")
                } else if !preview.pending.is_empty() {
                    Some("deferred")
                } else {
                    None
                };
                let validation = validation_status.map(|status| {
                    json!({
                        "status": status,
                        "pendingEnvFiles": preview.pending,
                        "unverifiedEnvFiles": preview.unverified,
                        "missingEnvFiles": preview.missing,
                    })
                });
                let resolved = resolution.map_err(|mut err| {
                    if let Some(ref validation) = validation {
                        err = err.with_detail("validation", validation.clone());
                        if let Some(setup) = &wt_setup_result {
                            err = err.with_detail("worktreeSetup", json!(setup));
                        }
                        if !preview.unverified.is_empty() {
                            err = err.with_hint(format!(
                                "Setup is pending; its outputs cannot be verified in a dry run. Run `{prefix} wt setup {selection}` and retry, or preview with `--dry-run --allow-missing-env`."
                            ));
                        }
                    }
                    err
                })?;

                // Lightweight non-spawning detection so dry-run flags services that would be reused
                let existing_dep =
                    RuntimeSnapshot::capture(&loaded.config, &ctx.repo_root, &d_panes, &d_routes)
                        .evaluate(&resolved);
                let resolved = if !no_reuse
                    && existing_dep
                        .services
                        .iter()
                        .any(|s| s.origin == ServiceOrigin::External)
                {
                    RuntimeSnapshot::external_ports(&resolved, &existing_dep, &mut inputs, |_| {
                        true
                    })?;
                    runtree_core::resolver::resolve_inputs(
                        &loaded.config,
                        wt,
                        &env,
                        &ctx.repo_root,
                        &inputs,
                        Some(&mut preview),
                        dry_trace.as_mut(),
                    )?
                } else {
                    resolved
                };
                if let Some(client) = &mut preview_client {
                    check_managed_reuse(
                        client,
                        &loaded.config,
                        &resolved,
                        &existing_dep,
                        &env_passthrough,
                    )
                    .await?;
                }
                let reusable = |id: &str| {
                    existing_dep.services.iter().find(|st| {
                        st.id == id
                            && (!no_reuse || st.origin == ServiceOrigin::Runtree)
                            && matches!(
                                st.state,
                                ServiceState::Running
                                    | ServiceState::Unhealthy
                                    | ServiceState::External
                            )
                    })
                };

                if let Some(trace) = dry_trace.as_mut()
                    && !configured
                {
                    for s in &resolved.services {
                        let is_ext =
                            reusable(&s.id).is_some_and(|r| r.origin == ServiceOrigin::External);
                        if !is_ext {
                            for (k, ov) in &s.launch_overrides {
                                let prop = match ov.source.as_str() {
                                    "route.bindHost" => "bindHost",
                                    "route.hostVar" => "hostname",
                                    _ => "port",
                                };
                                trace.planned_route_override(&s.id, k, prop);
                            }
                        }
                    }
                }
                let mut detect_warnings = resolved.detect_warnings.clone();
                let dry_run_hasher = runtree_protocol::EphemeralHasher::new();
                let redacted_services: serde_json::Map<String, serde_json::Value> = resolved
                    .services
                    .iter()
                    .map(|s| {
                        let reuse = reusable(&s.id);
                        let would_reuse = reuse.map(|st| {
                            if st.origin == ServiceOrigin::External && st.port.is_none() {
                                let expected_port = s.detect.as_ref().and_then(|d| d.port).or_else(|| {
                                    s.ready
                                        .as_ref()
                                        .and_then(|r| r.tcp.as_deref())
                                        .and_then(runtree_core::process_probe::parse_tcp_port)
                                });
                                if let Some(ep) = expected_port {
                                    detect_warnings.push(format!(
                                        "Service \"{}\" matched external PID {:?} which is not listening on declared port {ep}.",
                                        s.id, st.pid
                                    ));
                                }
                            }
                            if compact {
                                return json!(true);
                            }
                            let note = if st.origin == ServiceOrigin::External {
                                format!(
                                    "External process detected (PID {:?}, port {:?}); configured command will NOT be executed during start (pass --no-external-reuse to force).",
                                    st.pid, st.port
                                )
                            } else {
                                "Already running in runtree; will be reused.".to_string()
                            };
                            json!({
                                "origin": st.origin,
                                "state": st.state,
                                "pid": st.pid,
                                "port": st.port,
                                "note": note,
                            })
                        });
                        let ownership = if s.endpoint.is_some() {
                            "remote"
                        } else if !s.managed {
                            "configuration"
                        } else if reuse.is_some_and(|r| r.origin == ServiceOrigin::External) {
                            "external"
                        } else {
                            ServiceOrigin::Runtree.ownership(s.scope)
                        };
                        let route = s.route.as_ref();
                        let url = s.endpoint.as_deref().or_else(|| route.map(|r| r.url.as_str()))
                            .map(|url| resolved.sensitive.redact_http_target(url));
                        let port = reuse.and_then(|r| r.port)
                            .or_else(|| route.and_then(|r| r.allocated_port.or(r.app_port)))
                            .or_else(|| s.single_named_port());
                        // Auto ports stay null until the selected run has an allocation.
                        let mut ports = s.named_ports.clone();
                        for (name, port) in &s.allocated_ports {
                            ports.insert(name.clone(), Some(*port));
                        }
                        let is_external = reuse.is_some_and(|r| r.origin == ServiceOrigin::External);
                        let mut preview_env = s.env.clone();
                        let mut launch_overrides_json = serde_json::Map::new();
                        if !is_external {
                            for (k, ov) in &s.launch_overrides {
                                let eff = resolved.sensitive.redact(&ov.effective);
                                let cfg_val = ov.configured.as_ref().map(|v| {
                                    if s.tainted_env_keys.contains(k) && !v.trim().is_empty() {
                                        runtree_protocol::REDACTED.to_string()
                                    } else {
                                        resolved.sensitive.redact(v)
                                    }
                                });
                                let mut entry = json!({
                                    "effective": eff,
                                    "source": ov.source,
                                    "provisional": ov.provisional,
                                });
                                if let Some(cv) = cfg_val {
                                    entry["configured"] = json!(cv);
                                }
                                launch_overrides_json.insert(k.clone(), entry);
                                if !configured {
                                    preview_env.insert(k.clone(), ov.effective.clone());
                                }
                            }
                        }
                        let origin_url = s
                            .origin_url()
                            .map(|origin| resolved.sensitive.redact_http_target(&origin))
                            .or_else(|| url.clone());
                        let mut row = if compact {
                            let mut obj = output::compact_service_fields(
                                port,
                                &ports,
                                url.as_deref(),
                                origin_url.as_deref(),
                                reuse.and_then(|r| r.pid),
                            );
                            obj.insert("environment".into(), json!(s.environment));
                            obj.insert("ownership".into(), json!(ownership));
                            obj.insert("scope".into(), json!(s.scope));
                            if let Some(wr) = would_reuse {
                                obj.insert("wouldReuse".into(), wr);
                            }
                            if !launch_overrides_json.is_empty() && !configured {
                                let keys: Vec<&String> = launch_overrides_json.keys().collect();
                                obj.insert("launchOverrides".into(), json!(keys));
                            }
                            if !s.runtime_notes.is_empty() {
                                obj.insert("runtimeNotes".into(), json!(s.runtime_notes));
                            }
                            if !s.missing_env_files.is_empty() {
                                obj.insert("missingEnvFiles".into(), json!(s.missing_env_files));
                            }
                            serde_json::Value::Object(obj)
                        } else {
                            let effective_tainted =
                                s.effective_tainted_env_keys(configured || is_external);
                            let redacted_env = resolved.sensitive.redact_env(
                                &preview_env,
                                &effective_tainted,
                                false,
                            );
                            let env_sources: BTreeMap<String, String> = dry_trace
                                .as_ref()
                                .map(|trace| {
                                    redacted_env
                                        .keys()
                                        .filter_map(|k| {
                                            trace
                                                .compact_source(&s.id, k, &resolved.sensitive)
                                                .map(|src| (k.clone(), src))
                                        })
                                        .collect()
                                })
                                .unwrap_or_default();
                            let loaded_files: Vec<String> = dry_trace
                                .as_ref()
                                .map(|trace| trace.loaded_files(&s.id).to_vec())
                                .unwrap_or_default();
                            let mut obj = json!({
                                "environment": s.environment,
                                "ownership": ownership,
                                "url": url,
                                "originUrl": origin_url,
                                "port": port,
                                "dir": s.dir,
                                "cwd": s.cwd,
                                "command": resolved.sensitive.redact(&s.command),
                                "effectiveCommand": resolved.sensitive.redact(runner_command(s)),
                                "scope": s.scope,
                                "layout": s.layout,
                                "dependsOn": s.depends_on,
                                "beforeStart": s.before_start,
                                "afterReady": s.after_ready,
                                "beforeStop": s.before_stop,
                                "afterStop": s.after_stop,
                                "route": s.route,
                                "ports": ports,
                                "restart": s.restart,
                                "maxRestarts": s.max_restarts,
                                "wouldReuse": would_reuse,
                                "env": redacted_env,
                                "envSources": env_sources,
                                "runtimeNotes": s.runtime_notes,
                                "missingEnvFiles": s.missing_env_files,
                                "links": resolved.sensitive.redact_links(&s.links),
                            });
                            if s.stdio != StdioMode::Auto {
                                obj["stdio"] = json!(s.stdio);
                            }
                            if let Some(ref limits) = s.limits {
                                obj["limits"] = json!(limits);
                            }
                            if !effective_tainted.is_empty() {
                                let digests: BTreeMap<String, String> = effective_tainted
                                    .iter()
                                    .filter_map(|k| {
                                        preview_env
                                            .get(k)
                                            .filter(|v| !v.trim().is_empty())
                                            .map(|v| (k.clone(), dry_run_hasher.digest_hex(v)))
                                    })
                                    .collect();
                                if !digests.is_empty() {
                                    obj["secretDigests"] = json!(digests);
                                }
                            }
                            if !loaded_files.is_empty() {
                                obj["loadedEnvFiles"] = json!(loaded_files);
                            }
                            if !s.exports.is_empty() {
                                let mut exp_map = serde_json::Map::new();
                                for (k, v) in &s.exports {
                                    let mut val = v.clone();
                                    if let Some(taint) = s.export_taint.get(k) {
                                        taint.redact_value(&mut val, &resolved.sensitive);
                                    } else {
                                        resolved.sensitive.redact_json_value(&mut val);
                                    }
                                    exp_map.insert(k.clone(), val);
                                }
                                obj["exports"] = serde_json::Value::Object(exp_map);
                            }
                            if !launch_overrides_json.is_empty() {
                                obj["launchOverrides"] =
                                    serde_json::Value::Object(launch_overrides_json);
                            }
                            obj
                        };
                        if let Some(value) = row.get_mut("runtimeNotes") {
                            resolved.sensitive.redact_json_value(value);
                        }
                        (s.id.clone(), row)
                    })
                    .collect();

                let (val_status, val_validated, val_assumed, val_unverified, mut dry_validation) =
                    build_dry_run_validation(
                        &loaded.config,
                        &plan,
                        &resolved,
                        &preview,
                        wt_setup_result.as_ref(),
                        preview_client.is_some(),
                        compact,
                    );
                resolved.sensitive.redact_json_value(&mut dry_validation);

                if should_emit_json(g_json) {
                    let mut payload = json!({
                        "dryRun": true,
                        "id": resolved.deployment_id,
                        "preset": plan.preset,
                        "selections": plan.selections,
                        "protected": plan.protected,
                        "prepare": task_preview(&loaded.config,&preparation),
                        "worktree": resolved.worktree.slug,
                        "confirmRequired": resolved.confirm,
                        "missingEnvFiles": resolved.missing_env_files,
                        "missingEnvTemplates": resolved.missing_env_templates,
                        "linkWarnings": resolved.link_warnings,
                        "envWarnings": resolved.env_warnings,
                        "detectWarnings": detect_warnings,
                        "configWarnings": resolved.config_warnings,
                        "portabilityWarnings": loaded.portability_warnings,
                        "userConfigWarnings": loaded.user_config_warnings,
                        "services": redacted_services,
                    });
                    if configured {
                        payload["configured"] = json!(true);
                    }
                    if !plan.contexts.is_empty() {
                        payload["contexts"] = json!(plan.contexts);
                    }
                    if !no_tasks {
                        let lifecycle: BTreeSet<_> = resolved
                            .services
                            .iter()
                            .flat_map(|s| {
                                s.before_start
                                    .iter()
                                    .chain(&s.after_ready)
                                    .chain(&s.before_stop)
                                    .chain(&s.after_stop)
                            })
                            .map(String::as_str)
                            .collect();
                        if !lifecycle.is_empty() {
                            payload["lifecycleTasks"] = json!(task_preview(
                                &loaded.config,
                                &lifecycle.into_iter().collect::<Vec<_>>()
                            ));
                        }
                    }
                    if ((!compact && allow_missing_env)
                        || !resolved.missing_required_env_files.is_empty()
                        || !resolved.missing_required_env_vars.is_empty()
                        || !resolved.missing_env_commands.is_empty())
                        && let Some(map) = payload.as_object_mut()
                    {
                        map.insert(
                            "missingRequiredEnvFiles".into(),
                            json!(resolved.missing_required_env_files),
                        );
                        map.insert(
                            "missingRequiredEnvVars".into(),
                            json!(resolved.missing_required_env_vars),
                        );
                        if !resolved.missing_env_commands.is_empty() {
                            map.insert(
                                "missingEnvCommands".into(),
                                json!(resolved.missing_env_commands),
                            );
                        }
                    }
                    if compact {
                        payload["compact"] = json!(true);
                        payload
                            .as_object_mut()
                            .unwrap()
                            .retain(|_, value| match value {
                                serde_json::Value::Null => false,
                                serde_json::Value::Array(items) => !items.is_empty(),
                                serde_json::Value::Object(items) => !items.is_empty(),
                                _ => true,
                            });
                        payload["verify"] = json!({"count": resolved.verify.len()});
                        if let Some(setup) = &wt_setup_result {
                            payload["setup"] = output::compact_setup(setup);
                        }
                    } else {
                        payload["env"] = json!(resolved.env_name);
                        payload["startupOrder"] = json!(plan.startup_order);
                        if let Some(ref run_dir) = resolved.run_dir {
                            payload["runDir"] = json!(run_dir);
                        }
                        if let Some(ref wt_data_dir) = resolved.worktree_data_dir {
                            payload["worktreeDataDir"] = json!(wt_data_dir);
                        }
                        let mut routing_json = json!({
                            "enabled": resolved.routing_enabled, "https": resolved.routing_https,
                            "port": resolved.routing_port, "tld": resolved.routing_tld,
                        });
                        if let Some(ref ca_bundle) = resolved.routing_ca_bundle {
                            routing_json["caBundle"] = json!(ca_bundle);
                        }
                        payload["routing"] = routing_json;
                        payload["verify"] = json!(resolved.verify.iter().map(|v| json!({
                            "id": v.id, "description": v.description,
                            "http": v.http.as_deref().map(|u| resolved.sensitive.redact_http_target(u)),
                            "method": v.method, "body": v.body.as_deref().map(|b| resolved.sensitive.redact(b)), "status": v.status,
                            "bodyContains": v.body_contains, "bodyNotContains": v.body_not_contains,
                            "json": v.json, "command": v.command.as_deref().map(|c| resolved.sensitive.redact(c)),
                            "shell": v.shell, "timeoutMs": v.timeout_ms,
                        })).collect::<Vec<_>>());
                        resolved.sensitive.redact_json_value(&mut payload["verify"]);
                        payload["links"] = json!(resolved.sensitive.redact_links(&resolved.links));
                        if let Some(setup) = &wt_setup_result {
                            payload["worktreeSetup"] = json!(setup);
                        }
                    }
                    payload["validation"] = dry_validation;
                    let confirm = if resolved.confirm { " --yes" } else { "" };
                    let next_start =
                        format!("{prefix} start {selection}{confirm}{}", launch_flags());
                    print_json_ok(payload, &[next_start]);
                } else if !g_quiet {
                    output::writeln_stdout(&format!(
                        "Dry run for {} ({}) [deployment: {}]",
                        wt.slug, env, resolved.deployment_id
                    ));
                    output::print_contexts(&plan);
                    output::writeln_stdout(&format!(
                        "  Startup order: {}",
                        plan.format_launch_waves()
                    ));
                    let non_proc = plan.non_process_services();
                    if !non_proc.is_empty() {
                        let items: Vec<String> = non_proc
                            .into_iter()
                            .map(|(id, kind)| format!("{id} ({kind})"))
                            .collect();
                        output::writeln_stdout(&format!(
                            "  No process to start: {}",
                            items.join(", ")
                        ));
                    }
                    if let Some(ref setup) = wt_setup_result
                        && (!setup.would_copy.is_empty()
                            || !setup.would_clone.is_empty()
                            || !setup.would_symlink.is_empty())
                    {
                        output::writeln_stdout("  Worktree files to prepare before startup:");
                        if !setup.would_copy.is_empty() {
                            output::writeln_stdout(&format!(
                                "    copy:    {}",
                                setup.would_copy.join(", ")
                            ));
                        }
                        if !setup.would_clone.is_empty() {
                            output::writeln_stdout(&format!(
                                "    clone:   {}",
                                setup.would_clone.join(", ")
                            ));
                        }
                        if !setup.would_symlink.is_empty() {
                            output::writeln_stdout(&format!(
                                "    symlink: {}",
                                setup.would_symlink.join(", ")
                            ));
                        }
                        output::writeln_stdout(
                            "    These files can change which certificates or environment settings services use at startup.",
                        );
                    }
                    output::writeln_stdout(&format!("  Validation coverage ({val_status}):"));
                    if let Some(inputs) = dry_validation.get("inputs").and_then(|v| v.as_object()) {
                        for (label, key) in [
                            ("Checked:   ", "checked"),
                            ("Configured:", "configured"),
                            ("Deferred:  ", "deferred"),
                            ("Unchecked: ", "unchecked"),
                        ] {
                            if let Some(items) = inputs.get(key).and_then(|v| v.as_array())
                                && !items.is_empty()
                            {
                                let joined: Vec<&str> =
                                    items.iter().filter_map(|v| v.as_str()).collect();
                                outln!(
                                    "    {label} {}",
                                    resolved.sensitive.redact(&joined.join("; "))
                                );
                            }
                        }
                    } else {
                        if !val_validated.is_empty() {
                            outln!(
                                "    Validated:  {}",
                                resolved.sensitive.redact(&val_validated.join(", "))
                            );
                        }
                        if !val_assumed.is_empty() {
                            outln!(
                                "    Assumed:    {}",
                                resolved.sensitive.redact(&val_assumed.join("; "))
                            );
                        }
                        if !val_unverified.is_empty() {
                            outln!(
                                "    Unverified: {}",
                                resolved.sensitive.redact(&val_unverified.join("; "))
                            );
                        }
                    }
                    if !preview.pending.is_empty() {
                        outln!(
                            "  validation deferred until setup (previewing main sources): {}",
                            preview
                                .pending
                                .iter()
                                .cloned()
                                .collect::<Vec<_>>()
                                .join(", ")
                        );
                    }
                    if !preview.unverified.is_empty() {
                        outln!(
                            "  unverified until setup: {}",
                            preview
                                .unverified
                                .iter()
                                .cloned()
                                .collect::<Vec<_>>()
                                .join(", ")
                        );
                    }
                    for task in &preparation {
                        output::writeln_stdout(&format!("  would evaluate prepare task `{task}`"));
                    }
                    if !resolved.missing_env_files.is_empty() {
                        outln!(
                            "  missing envFiles (skipped): {}",
                            resolved.missing_env_files.join(", ")
                        );
                    }
                    if !resolved.missing_env_templates.is_empty() {
                        let pairs: Vec<String> = resolved
                            .missing_env_templates
                            .iter()
                            .map(|(dst, tpl)| format!("{dst} (found {tpl})"))
                            .collect();
                        outln!(
                            "  Create missing environment files with `{prefix} wt setup --from-example {selection}`: {}",
                            pairs.join(", ")
                        );
                    }
                    if !resolved.missing_required_env_files.is_empty() {
                        outln!(
                            "  missing required envFiles (tolerated by --allow-missing-env): {}",
                            resolved.missing_required_env_files.join(", ")
                        );
                    }
                    if !resolved.missing_required_env_vars.is_empty() {
                        outln!(
                            "  missing required env vars (tolerated by --allow-missing-env): {}",
                            resolved.missing_required_env_vars.join(", ")
                        );
                    }
                    if !resolved.missing_env_commands.is_empty() {
                        outln!(
                            "  envCommand skipped/failed: {}",
                            resolved.missing_env_commands.join("; ")
                        );
                    }
                    for s in &resolved.services {
                        let url_part = s
                            .endpoint
                            .as_deref()
                            .map(|u| format!(" -> {}", resolved.sensitive.redact_http_target(u)))
                            .or_else(|| {
                                s.route.as_ref().map(|r| {
                                    if r.paths.is_empty() {
                                        format!(" -> {}", r.url)
                                    } else {
                                        format!(" -> {} [{}]", r.url, r.paths.join(", "))
                                    }
                                })
                            })
                            .unwrap_or_default();
                        let header_cmd = if s.endpoint.is_some() {
                            "remote".to_string()
                        } else if !s.managed {
                            "configuration".to_string()
                        } else {
                            format!("`{}`", resolved.sensitive.redact(runner_command(s)))
                        };
                        output::writeln_stdout(&format!(
                            "  - {}={} ({:?}): {}{}",
                            s.id, s.environment, s.scope, header_cmd, url_part
                        ));
                        if let Some(origin) = s.origin_url() {
                            let scrubbed_origin = resolved.sensitive.redact_http_target(&origin);
                            let display_url = s
                                .endpoint
                                .as_deref()
                                .or_else(|| s.route.as_ref().map(|r| r.url.as_str()))
                                .map(|u| resolved.sensitive.redact_http_target(u));
                            if display_url.as_deref() != Some(scrubbed_origin.as_str()) {
                                output::writeln_stdout(&format!(
                                    "      originUrl: {scrubbed_origin}"
                                ));
                            }
                        }
                        if !s.named_ports.is_empty() {
                            let port_list: Vec<String> = s
                                .named_ports
                                .iter()
                                .map(|(name, fixed)| {
                                    let val = s
                                        .allocated_ports
                                        .get(name)
                                        .copied()
                                        .or(*fixed)
                                        .map(|p| p.to_string())
                                        .unwrap_or_else(|| format!("<{}-{name}-port>", s.id));
                                    format!("{name}={val}")
                                })
                                .collect();
                            output::writeln_stdout(&format!(
                                "      ports: {}",
                                port_list.join(", ")
                            ));
                        }
                        if !s.before_start.is_empty() {
                            output::writeln_stdout(&format!(
                                "      beforeStart: [{}]",
                                s.before_start.join(", ")
                            ));
                        }
                        if !s.after_ready.is_empty() {
                            output::writeln_stdout(&format!(
                                "      afterReady:  [{}]",
                                s.after_ready.join(", ")
                            ));
                        }
                        if !s.before_stop.is_empty() {
                            output::writeln_stdout(&format!(
                                "      beforeStop:  [{}]",
                                s.before_stop.join(", ")
                            ));
                        }
                        if !s.after_stop.is_empty() {
                            output::writeln_stdout(&format!(
                                "      afterStop:   [{}]",
                                s.after_stop.join(", ")
                            ));
                        }
                        if let Some(st) = reusable(&s.id) {
                            if st.origin == ServiceOrigin::External {
                                output::writeln_stdout(&format!(
                                    "      wouldReuse: external PID {:?} (configured command will NOT run; pass --no-external-reuse to force)",
                                    st.pid
                                ));
                            } else {
                                output::writeln_stdout(
                                    "      wouldReuse: already running in runtree",
                                );
                            }
                        }
                        let is_external =
                            reusable(&s.id).is_some_and(|st| st.origin == ServiceOrigin::External);
                        if !configured && !is_external {
                            for (key, ov) in &s.launch_overrides {
                                let suffix = if ov.provisional {
                                    format!("{}, provisional", ov.source)
                                } else {
                                    ov.source.clone()
                                };
                                match &ov.configured {
                                    Some(prev) => {
                                        let redacted_prev = if s.tainted_env_keys.contains(key)
                                            && !prev.trim().is_empty()
                                        {
                                            runtree_protocol::REDACTED.to_string()
                                        } else {
                                            resolved.sensitive.redact(prev)
                                        };
                                        output::writeln_stdout(&format!(
                                            "      launch override: {key}={redacted_prev} (configured) → {} ({suffix})",
                                            resolved.sensitive.redact(&ov.effective),
                                        ));
                                    }
                                    None => {
                                        output::writeln_stdout(&format!(
                                            "      launch override: {key} → {} ({suffix})",
                                            resolved.sensitive.redact(&ov.effective),
                                        ));
                                    }
                                }
                            }
                        }
                        if !compact {
                            if !s.exports.is_empty() {
                                output::writeln_stdout("      exports:");
                                for (k, v) in &s.exports {
                                    let mut val = v.clone();
                                    if let Some(taint) = s.export_taint.get(k) {
                                        taint.redact_value(&mut val, &resolved.sensitive);
                                    } else {
                                        resolved.sensitive.redact_json_value(&mut val);
                                    }
                                    let rendered = match val {
                                        serde_json::Value::String(s) => s,
                                        other => serde_json::to_string(&other).unwrap_or_default(),
                                    };
                                    output::writeln_stdout(&format!("        {k}={rendered}"));
                                }
                            }
                            if let Some(trace) = dry_trace.as_ref() {
                                let loaded_files = trace.loaded_files(&s.id);
                                if !loaded_files.is_empty() {
                                    output::writeln_stdout(&format!(
                                        "      envFiles loaded: {}",
                                        loaded_files.join(", ")
                                    ));
                                }
                            }
                            if s.managed || !s.env.is_empty() {
                                let mut eff_env = s.env.clone();
                                if !configured && !is_external {
                                    for (k, ov) in &s.launch_overrides {
                                        eff_env.insert(k.clone(), ov.effective.clone());
                                    }
                                }
                                let effective_tainted =
                                    s.effective_tainted_env_keys(configured || is_external);
                                let redacted = resolved.sensitive.redact_env(
                                    &eff_env,
                                    &effective_tainted,
                                    false,
                                );
                                let mut injected_count = 0usize;
                                let mut visible_lines = Vec::new();
                                for (k, v) in &redacted {
                                    if dry_trace.as_ref().is_some_and(|t| t.is_injected(&s.id, k)) {
                                        injected_count += 1;
                                        continue;
                                    }
                                    let src = dry_trace
                                        .as_ref()
                                        .and_then(|t| {
                                            t.compact_source(&s.id, k, &resolved.sensitive)
                                        })
                                        .map(|label| format!("  [{label}]"))
                                        .unwrap_or_default();
                                    visible_lines.push(format!("        {k}={v}{src}"));
                                }
                                if !visible_lines.is_empty() || (s.managed && injected_count > 0) {
                                    let header = if configured {
                                        "      env (configured):"
                                    } else {
                                        "      env (effective):"
                                    };
                                    output::writeln_stdout(header);
                                    for line in visible_lines {
                                        output::writeln_stdout(&line);
                                    }
                                    if injected_count > 0 {
                                        output::writeln_stdout(&format!(
                                            "        (+{injected_count} RUNTREE_* auto-injected vars)"
                                        ));
                                    }
                                }
                            }
                        }
                        for note in &s.runtime_notes {
                            output::writeln_stdout(&format!(
                                "      note: {}",
                                resolved.sensitive.redact(note)
                            ));
                        }
                        if !s.missing_env_files.is_empty() {
                            output::writeln_stdout(&format!(
                                "      missing envFiles: {}",
                                s.missing_env_files.join(", ")
                            ));
                        }
                    }
                    output::writeln_stdout(
                        "  Boundary: shows inputs supplied by runtree; processes, wrapper scripts or host tools may also read unlisted files or defaults at runtime.",
                    );
                    for warn in &resolved.link_warnings {
                        outln!("  warning: {warn}");
                    }
                    for warn in &resolved.env_warnings {
                        outln!("  env warning: {warn}");
                    }
                    for warn in &detect_warnings {
                        outln!("  detect warning: {warn}");
                    }
                    for warn in &resolved.config_warnings {
                        outln!("  config warning: {warn}");
                    }
                    for warn in &loaded.portability_warnings {
                        outln!("  portability warning: {warn}");
                    }
                    for warn in &loaded.user_config_warnings {
                        outln!("  user config warning: {warn}");
                    }
                }
                return Ok(ExitCode::Ok);
            }

            if !should_emit_json(g_json) && !g_quiet {
                for warning in &loaded.user_config_warnings {
                    output::err_outln!("Warning: {warning}");
                }
            }
            let res = match start_deployment(
                ctx,
                &loaded.config,
                prepared,
                wt,
                &env,
                &StartOptions {
                    wait_ready: !no_wait,
                    run_tasks: !no_tasks,
                    run_verify: !no_wait && !no_verify,
                    no_reuse,
                    proxy_override: if proxy { Some(true) } else { None },
                    tls_override: no_tls.then_some(false),
                    preset: plan.preset.clone(),
                    env_passthrough: env_passthrough.clone(),
                    progress: output::stderr_progress_sink(!should_emit_json(g_json) && !g_quiet),
                    refresh_env,
                },
            )
            .await
            {
                Ok(r) => r,
                Err(mut err) => {
                    if wt.is_main
                        && matches!(
                            err.code.as_str(),
                            "SERVICE_EXITED" | "TASK_FAILED" | "SERVICE_READY_TIMEOUT"
                        )
                        && !runtree_core::worktrees::find_missing_env_template_pairs(
                            &loaded.config,
                            wt_path,
                        )
                        .is_empty()
                    {
                        let extra = format!(
                            "Review missing environment templates with `{prefix} wt setup --from-example {selection} --dry-run` before retrying."
                        );
                        err.hint = Some(match err.hint {
                            Some(existing) => format!("{existing}\n{extra}"),
                            None => extra,
                        });
                    }
                    return Err(err);
                }
            };

            if foreground {
                return run_foreground_log_stream(
                    ctx,
                    &loaded.config,
                    &loaded.config_path,
                    wt,
                    &env,
                    &[],
                    &res,
                    g_quiet,
                )
                .await;
            }

            let mut next_actions: Vec<String> = vec![
                prefix.clone(),
                format!(
                    "{prefix} status --id {} --compact --json",
                    res.deployment_id
                ),
            ];
            for link in res.links.iter().take(3) {
                next_actions.push(format!(
                    "{prefix} open {} --id {}",
                    link.id, res.deployment_id
                ));
            }

            if should_emit_json(g_json) {
                let mut val =
                    lifecycle_json(&res, wt_setup_result.as_ref(), &loaded.config, compact);
                if !loaded.user_config_warnings.is_empty() {
                    val["userConfigWarnings"] = json!(loaded.user_config_warnings);
                }
                if !compact || plan.preset.is_some() {
                    val["preset"] = json!(plan.preset);
                }
                print_json_ok(val, &next_actions);
            } else if !g_quiet {
                outln!(
                    "Started {} ({}) · Services: {} [id: {}]",
                    res.worktree_slug,
                    res.env_name,
                    res.services.len(),
                    res.deployment_id
                );
                if let Some(ref setup) = wt_setup_result {
                    if setup.status == "hydrated" {
                        let clone_note = if !setup.cloned.is_empty() {
                            format!(", {} cloned", setup.cloned.len())
                        } else {
                            String::new()
                        };
                        outln!(
                            "  ✓ worktree setup ({} copied{}, {} symlinked · {}ms)",
                            setup.copied.len(),
                            clone_note,
                            setup.symlinked.len(),
                            setup.duration_ms
                        );
                    }
                    for w in &setup.warnings {
                        outln!("  ⚠ worktree setup warning: {w}");
                    }
                }
                for t in &res.tasks_ran {
                    outln!("  ✓ task {} {} ({}ms)", t.task_id, t.status, t.duration_ms);
                }
                for s in &res.services {
                    let endpoint_str = match (s.url.as_deref(), s.allocated_port) {
                        (Some(u), _) => format!("  {u}"),
                        (None, Some(p)) => format!("  :{p}"),
                        (None, None) => String::new(),
                    };
                    let note_str = s
                        .note
                        .as_deref()
                        .map(|n| format!("  ({n})"))
                        .unwrap_or_default();
                    outln!(
                        "  ● {:<14} [{}]{}{}",
                        s.service_id,
                        s.action,
                        endpoint_str,
                        note_str
                    );
                }
                for v in &res.verify_results {
                    outln!("  ✓ verify {} ({}ms)", v.id, v.duration_ms);
                }
            }
            Ok(ExitCode::Ok)
        }

        _ => unreachable!(),
    }
}

pub(crate) async fn handle_stop_cmd(run: RunContext<'_>, cmd: Commands) -> RuntreeResult<ExitCode> {
    let RunContext {
        ctx,
        wt,
        wt_path,
        repo_root,
        g_env,
        g_json,
        g_quiet,
        g_cfg,
        ..
    } = run;

    match cmd {
        Commands::Stop {
            services,
            all,
            force,
            compact,
        } => {
            let opts = StopOptions {
                force,
                services,
                progress: output::stderr_progress_sink(!should_emit_json(g_json) && !g_quiet),
            };
            if all {
                let list = stop_all_deployments(ctx, None, &opts).await?;
                if should_emit_json(g_json) {
                    if compact {
                        print_json_ok(output::compact_stop_all_json(&list), &[]);
                    } else {
                        print_json_ok(
                            json!({ "stopped": list.iter().map(output::stop_json).collect::<Vec<_>>() }),
                            &[],
                        );
                    }
                } else if !g_quiet {
                    let stopped_deps = list
                        .iter()
                        .filter(|d| {
                            d.services
                                .iter()
                                .any(|s| matches!(s.action.as_str(), "stopped" | "cancelled"))
                        })
                        .count();
                    let cleaned_panes: usize = list.iter().map(|d| d.cleaned_panes).sum();
                    if stopped_deps == 0 && cleaned_panes == 0 {
                        outln!("No active deployments or panes to stop.");
                    } else if stopped_deps > 0 && cleaned_panes > 0 {
                        outln!(
                            "Stopped {stopped_deps} active deployment(s) and cleaned {cleaned_panes} leftover pane(s)."
                        );
                    } else if stopped_deps > 0 {
                        outln!("Stopped {stopped_deps} active deployment(s).");
                    } else {
                        outln!(
                            "Cleaned {cleaned_panes} leftover pane(s) from {} deployment(s).",
                            list.len()
                        );
                    }
                }
                return Ok(ExitCode::Ok);
            }
            let res = if let Some(key) = g_env.filter(|key| key.contains('=')) {
                stop_selection(ctx, wt, key, None, &opts).await?
            } else {
                let loaded = load_config(wt_path, repo_root, g_cfg)?;
                let env = g_env
                    .map(str::to_string)
                    .unwrap_or_else(|| get_default_env_name(&loaded.config));
                stop_deployment(ctx, &loaded.config, &loaded.config_path, wt, &env, &opts).await?
            };
            if should_emit_json(g_json) {
                if compact {
                    print_json_ok(output::compact_stop_json(&res), &[]);
                } else {
                    print_json_ok(output::stop_json(&res), &[]);
                }
            } else if !g_quiet {
                if res.services.is_empty() {
                    outln!(
                        "No running services or panes to stop for {} ({}).",
                        res.worktree_slug,
                        res.env_name
                    );
                } else {
                    let any_stopped = res.services.iter().any(|s| s.action == "stopped");
                    let any_cancelled = res.services.iter().any(|s| s.action == "cancelled");
                    if any_stopped {
                        outln!("Stopped {} ({}):", res.worktree_slug, res.env_name);
                    } else if any_cancelled {
                        outln!(
                            "Cancelled pending start for {} ({}):",
                            res.worktree_slug,
                            res.env_name
                        );
                    } else {
                        outln!(
                            "Cleaned {} ({}) ({} exited pane(s)):",
                            res.worktree_slug,
                            res.env_name,
                            res.cleaned_panes
                        );
                    }
                    for s in &res.services {
                        outln!("  ○ {:<14} [{}]", s.service_id, s.action);
                    }
                }
            }
            Ok(ExitCode::Ok)
        }

        _ => unreachable!(),
    }
}

pub(crate) async fn handle_restart_cmd(
    run: RunContext<'_>,
    cmd: Commands,
) -> RuntreeResult<ExitCode> {
    let RunContext {
        ctx,
        wt,
        wt_path,
        repo_root,
        g_env,
        g_json,
        g_quiet,
        g_cfg,
        ..
    } = run;

    match cmd {
        Commands::Restart {
            services,
            compact,
            no_wait,
            yes,
            no_tls,
            refresh_env,
        } => {
            let loaded = load_config(wt_path, repo_root, g_cfg)?;
            let env = g_env
                .map(str::to_string)
                .unwrap_or_else(|| get_default_env_name(&loaded.config));
            let plan = runtree_core::composition::catalog(&loaded.config).resolve(&env)?;
            let env_confirm = !plan.protected.is_empty();
            if env_confirm {
                let selected = services
                    .iter()
                    .map(|id| format!(" {}", shell_arg(id)))
                    .collect::<String>();
                let subject = format!("Selection \"{env}\"");
                let decision = enforce_confirmation_policy(
                    loaded.machine.confirm_mode,
                    loaded.machine.confirm_mode_source.as_deref(),
                    yes,
                    is_tty_interactive(g_json),
                    &subject,
                    &plan.protected,
                    &format!(
                        "If authorized, run `runtree restart{selected} {} {} --yes`.",
                        worktree_arg(&wt.path),
                        selector_arg(&env)
                    ),
                )?;
                if decision == ConfirmationDecision::PromptInteractive {
                    prompt_cli_confirmation(
                        &format!("Restart protected selection \"{env}\"?"),
                        "Confirm restart",
                        &plan.protected,
                        &subject,
                    )?;
                }
            }
            let wt_setup_result = if services.is_empty() && loaded.config.worktree.auto_hydrate {
                Some(hydrate_worktree(
                    ctx,
                    &loaded.config,
                    Some(&loaded.config_path),
                    wt,
                    &HydrateOptions {
                        force: false,
                        only: None,
                        dry_run: false,
                        progress: output::stderr_progress_sink(
                            !should_emit_json(g_json) && !g_quiet,
                        ),
                        allow_main: false,
                        from_example: false,
                    },
                )?)
                .filter(|r| r.status != "skipped-main")
            } else {
                None
            };
            let res = Box::pin(restart_service_or_deployment_with_options(
                ctx,
                &loaded.config,
                &loaded.config_path,
                wt,
                &env,
                &services,
                !no_wait,
                refresh_env,
                no_tls.then_some(false),
            ))
            .await?;
            if should_emit_json(g_json) {
                let mut val =
                    lifecycle_json(&res, wt_setup_result.as_ref(), &loaded.config, compact);
                if !compact || plan.preset.is_some() {
                    val["preset"] = json!(plan.preset);
                }
                print_json_ok(val, &[]);
            } else if !g_quiet {
                outln!("Restarted {} ({})", res.worktree_slug, res.env_name);
                if let Some(ref setup) = wt_setup_result {
                    if setup.status == "hydrated" {
                        let clone_note = if !setup.cloned.is_empty() {
                            format!(", {} cloned", setup.cloned.len())
                        } else {
                            String::new()
                        };
                        outln!(
                            "  ✓ worktree setup ({} copied{}, {} symlinked · {}ms)",
                            setup.copied.len(),
                            clone_note,
                            setup.symlinked.len(),
                            setup.duration_ms
                        );
                    }
                    for w in &setup.warnings {
                        outln!("  ⚠ worktree setup warning: {w}");
                    }
                }
                for s in &res.services {
                    outln!("  ● {:<14} [{}]", s.service_id, s.action);
                }
            }
            Ok(ExitCode::Ok)
        }

        _ => unreachable!(),
    }
}

pub(crate) async fn handle_verify_cmd(
    run: RunContext<'_>,
    cmd: Commands,
) -> RuntreeResult<ExitCode> {
    let commands = run.commands();
    let RunContext {
        ctx,
        wt,
        wt_path,
        repo_root,
        g_env,
        g_json,
        g_quiet,
        g_cfg,
        ..
    } = run;

    match cmd {
        Commands::Verify {
            check,
            yes,
            compact,
        } => {
            let loaded = load_config(wt_path, repo_root, g_cfg)?;
            let env = g_env
                .map(str::to_string)
                .unwrap_or_else(|| get_default_env_name(&loaded.config));
            let plan = runtree_core::composition::catalog(&loaded.config).resolve(&env)?;
            if !plan.protected.is_empty() {
                let has_active_run = if loaded.machine.confirm_mode == ConfirmMode::AllowYes {
                    let key = runtree_protocol::DeploymentKey::new(
                        &ctx.repo_root,
                        &plan.key(),
                        &wt.path,
                        runtree_protocol::ServiceScope::Run,
                    );
                    match DaemonClient::try_connect().await {
                        Ok(Some(mut c)) => c
                            .ping()
                            .await
                            .is_ok_and(|info| info.runs.iter().any(|r| r.key == key)),
                        _ => false,
                    }
                } else {
                    false
                };
                if !has_active_run {
                    let subject = format!("Environment \"{env}\"");
                    let hint = format!(
                        "If authorized, re-run with `{} verify {} --yes`.",
                        commands.for_worktree(wt_path),
                        selector_arg(&env)
                    );
                    let question = format!("Run verification checks for \"{env}\"?");
                    enforce_or_prompt_confirmation(&ConfirmationPrompt {
                        confirm_mode: loaded.machine.confirm_mode,
                        source: loaded.machine.confirm_mode_source.as_deref(),
                        yes,
                        interactive_tty: is_tty_interactive(g_json),
                        subject: &subject,
                        protected: &plan.protected,
                        hint_cmd: &hint,
                        question: &question,
                        summary: "Run checks",
                    })?;
                }
            }
            let verify_ctx =
                resolve_verify_context(&loaded.config, &ctx.repo_root, wt, &env).await?;
            let mut resolved = verify_ctx.resolved;
            let recorded_run = verify_ctx.recorded_run;
            let panes = verify_ctx.panes;

            let all_verify_ids: Vec<String> =
                resolved.verify.iter().map(|v| v.id.clone()).collect();
            let total_configured_verify = all_verify_ids.len();
            let is_targeted_check = check.is_some();
            if let Some(id) = check {
                if !resolved.verify.iter().any(|c| c.id == id) {
                    let ids: Vec<_> = resolved.verify.iter().map(|c| &c.id).collect();
                    return Err(RuntreeError::new(
                        "VERIFY_CHECK_NOT_FOUND",
                        format!("No verification check `{id}` in this selection"),
                        ExitCode::NotFound,
                    )
                    .with_detail("availableChecks", json!(ids))
                    .with_hint("Use the exact ID from `start --dry-run --json` for this selection, including the service prefix."));
                }
                resolved.verify.retain(|c| c.id == id);
            }
            if resolved.verify.is_empty() {
                if should_emit_json(g_json) {
                    let mut payload = json!({
                        "id": resolved.deployment_id,
                        "worktree": wt.slug,
                        "env": env,
                        "passed": 0,
                        "failed": 0,
                        "checks": [],
                    });
                    if compact {
                        payload["compact"] = json!(true);
                    }
                    print_json_ok(payload, &[]);
                } else if !g_quiet {
                    outln!(
                        "No `verify:` smoke checks configured for {} ({}).",
                        wt.slug,
                        env
                    );
                }
                return Ok(ExitCode::Ok);
            }

            validate_verify_targets(&resolved, recorded_run.as_ref(), &panes)?;

            let verify_start_cursor = match DaemonClient::try_connect().await {
                Ok(Some(mut c)) => c.current_cursor().await.ok(),
                _ => None,
            };
            let checks = run_verify_checks(&resolved).await;
            runtree_daemon::orchestrator::record_verify_results(
                &resolved,
                &checks,
                total_configured_verify,
                !is_targeted_check,
                all_verify_ids,
            )
            .await;
            let verify_end_cursor = match DaemonClient::try_connect().await {
                Ok(Some(mut c)) => c.current_cursor().await.ok(),
                _ => None,
            };
            let failed = checks.iter().filter(|c| !c.ok).count();
            let passed = checks.len() - failed;

            if let Some(first) = checks.iter().find(|c| !c.ok) {
                let exited_runners = if let Some(ref run) = recorded_run {
                    let latest_panes = match DaemonClient::try_connect().await {
                        Ok(Some(mut c)) => c.list_panes().await.unwrap_or_default(),
                        _ => vec![],
                    };
                    runtree_daemon::live::find_exited_run_services(&resolved, run, &latest_panes)
                } else {
                    vec![]
                };
                let retry = if !exited_runners.is_empty() {
                    let exited_summary =
                        runtree_daemon::live::format_exited_services(&exited_runners);
                    format!(
                        "Managed service(s) {exited_summary} exited. {}",
                        runtree_daemon::live::exited_runner_verify_hint(
                            &resolved.deployment_id,
                            &exited_runners,
                            &resolved,
                            first.request_id.as_deref(),
                        )
                    )
                } else if recorded_run.is_some() {
                    first.retry_hint(&resolved.deployment_id)
                } else {
                    format!(
                        "Retry this check with `runtree verify {} {} --check {}`.",
                        worktree_arg(&wt.path),
                        selector_arg(&env),
                        shell_arg(&first.id)
                    )
                };
                let logs = runtree_daemon::diagnostics::verification_logs_since(
                    &resolved,
                    &checks,
                    verify_start_cursor,
                )
                .await;
                let reported_checks =
                    runtree_daemon::orchestrator::prioritize_failed_checks(&checks);
                if should_emit_json(g_json) {
                    let message = if exited_runners.is_empty() {
                        format!(
                            "Verification failed for {} ({env}): {failed}/{} check(s) failed",
                            wt.slug,
                            checks.len()
                        )
                    } else {
                        format!(
                            "Verification failed for {} ({env}): {failed}/{} check(s) failed; managed service(s) {} exited",
                            wt.slug,
                            checks.len(),
                            runtree_daemon::live::format_exited_services(&exited_runners)
                        )
                    };
                    let mut err =
                        RuntreeError::new("VERIFY_FAILED", message, ExitCode::ReadyTimeout)
                            .with_detail("worktree", json!(wt.slug))
                            .with_detail("id", json!(resolved.deployment_id))
                            .with_detail("env", json!(env))
                            .with_detail("passed", json!(passed))
                            .with_detail("failed", json!(failed))
                            .with_detail("phase", "verification".into())
                            .with_detail("serviceLogs", json!(logs))
                            .with_detail("checks", json!(reported_checks))
                            .with_hint(retry);
                    if !exited_runners.is_empty() {
                        err = err.with_detail("runnerState", "exited".into()).with_detail(
                            "exitedServices",
                            runtree_daemon::live::exited_services_json(&exited_runners),
                        );
                    }
                    if let Some(c) = verify_end_cursor {
                        err = err.with_detail("cursor", json!(c));
                    }
                    return Err(err);
                }
                outln!(
                    "Verification failed for {} ({env}) — {passed}/{} passed:",
                    wt.slug,
                    checks.len()
                );
                for c in &reported_checks {
                    if c.ok {
                        outln!("  ✓ {:<18} ({}ms)", c.id, c.duration_ms);
                    } else {
                        let phase_note = c
                            .timing
                            .as_ref()
                            .map(|t| format!(" [phase: {}]", t.reached_phase))
                            .unwrap_or_default();
                        outln!(
                            "  ✖ {:<18} ({}ms){} — {}",
                            c.id,
                            c.duration_ms,
                            phase_note,
                            c.error.as_deref().unwrap_or("failed")
                        );
                    }
                }
                for (id, excerpt) in logs {
                    outln!("--- {id} ---\n{}", excerpt.recent_logs.join("\n"));
                }
                outln!("{retry}");
                return Ok(ExitCode::ReadyTimeout);
            }

            if should_emit_json(g_json) {
                if compact {
                    let compact_checks: Vec<_> = checks
                        .iter()
                        .map(|c| {
                            let mut cloned = c.clone();
                            cloned.timing = None;
                            cloned
                        })
                        .collect();
                    let mut payload = json!({
                        "compact": true,
                        "id": resolved.deployment_id,
                        "worktree": wt.slug,
                        "env": env,
                        "passed": passed,
                        "failed": 0,
                        "checks": compact_checks,
                    });
                    if let Some(c) = verify_end_cursor {
                        payload["cursor"] = json!(c);
                    }
                    print_json_ok(payload, &[]);
                } else {
                    let mut payload = json!({
                        "id": resolved.deployment_id,
                        "worktree": wt.slug,
                        "env": env,
                        "passed": passed,
                        "failed": 0,
                        "checks": checks,
                    });
                    if let Some(c) = verify_end_cursor {
                        payload["cursor"] = json!(c);
                    }
                    print_json_ok(payload, &[]);
                }
            } else if !g_quiet {
                outln!(
                    "Verified {} ({env}) — {passed}/{} check(s) passed:",
                    wt.slug,
                    checks.len()
                );
                for c in &checks {
                    outln!("  ✓ {:<18} ({}ms)", c.id, c.duration_ms);
                }
            }
            Ok(ExitCode::Ok)
        }

        _ => unreachable!(),
    }
}

pub(crate) async fn handle_run_cmd(run: RunContext<'_>, cmd: Commands) -> RuntreeResult<ExitCode> {
    let commands = run.commands();
    let RunContext {
        ctx,
        wt,
        wt_path,
        repo_root,
        g_env,
        g_json,
        g_quiet,
        g_cfg,
        ..
    } = run;

    match cmd {
        Commands::Run {
            task,
            dry_run,
            yes,
            set_env,
            refresh_env,
        } => {
            let mut env_overrides: BTreeMap<String, String> = BTreeMap::new();
            for pair in &set_env {
                let Some((k, v)) = pair.split_once('=') else {
                    return Err(RuntreeError::new(
                        "INVALID_ENV_OVERRIDE",
                        format!("Invalid --set \"{pair}\": expected KEY=VAL"),
                        ExitCode::InvalidArgs,
                    ));
                };
                if !is_valid_env_key(k) {
                    return Err(RuntreeError::new(
                        "INVALID_ENV_OVERRIDE",
                        format!("Invalid env key \"{k}\" in --set \"{pair}\""),
                        ExitCode::InvalidArgs,
                    ));
                }
                env_overrides.insert(k.to_string(), v.to_string());
            }
            let loaded = load_config(wt_path, repo_root, g_cfg)?;
            let env = g_env
                .map(str::to_string)
                .unwrap_or_else(|| get_default_env_name(&loaded.config));
            let cat = runtree_core::composition::catalog(&loaded.config);
            let _ = cat.resolve(&env)?;

            let picking = task.is_none() && is_tty_interactive(g_json);
            let mut flow = prompts::Flow::default();
            let prompt_error = |e: io::Error| {
                RuntreeError::new("PROMPT_ERROR", e.to_string(), ExitCode::GeneralError)
            };
            let task_id = loop {
                let task_id = match &task {
                    Some(t) => t.clone(),
                    None => {
                        if loaded.config.tasks.is_empty() {
                            return Err(RuntreeError::new(
                                "NO_TASKS_CONFIGURED",
                                "No tasks are defined under `tasks:` in the active configuration",
                                ExitCode::NotFound,
                            ));
                        }
                        if picking {
                            let items: Vec<(String, Option<String>)> = loaded
                                .config
                                .tasks
                                .iter()
                                .map(|(id, cfg)| {
                                    (
                                        id.clone(),
                                        cfg.description
                                            .clone()
                                            .or_else(|| cfg.command.clone())
                                            .or_else(|| {
                                                cfg.file.as_ref().map(|f| format!("file:{f}"))
                                            }),
                                    )
                                })
                                .collect();
                            let opts: Vec<prompts::SelectOption<'_>> = items
                                .iter()
                                .map(|(id, desc)| {
                                    prompts::SelectOption::new(id, id, desc.as_deref())
                                })
                                .collect();
                            let Some(chosen) = flow
                                .select("Which task would you like to run?", "Task", &opts, false)
                                .map_err(prompt_error)?
                            else {
                                return Ok(ExitCode::Ok);
                            };
                            chosen
                        } else {
                            let names: Vec<String> = loaded.config.tasks.keys().cloned().collect();
                            return Err(RuntreeError::new(
                                "TASK_REQUIRED",
                                "Task name is required when running non-interactively",
                                ExitCode::InvalidArgs,
                            )
                            .with_hint(format!("Available tasks: {}", names.join(", "))));
                        }
                    }
                };

                if picking && (!dry_run || loaded.machine.confirm_mode == ConfirmMode::DenyAll) {
                    let protected = cat.task_protected(&env, &task_id);
                    if !protected.is_empty() {
                        let subject = format!("Task \"{task_id}\" in environment \"{env}\"");
                        let decision = match enforce_confirmation_policy(
                            loaded.machine.confirm_mode,
                            loaded.machine.confirm_mode_source.as_deref(),
                            yes,
                            true,
                            &subject,
                            &protected,
                            &format!(
                                "If authorized, run `{} run {task_id} {} --yes`.",
                                commands.for_worktree(wt_path),
                                selector_arg(&env)
                            ),
                        ) {
                            Ok(d) => d,
                            Err(e) => {
                                let _ = flow.finish();
                                return Err(e);
                            }
                        };
                        if decision == ConfirmationDecision::PromptInteractive {
                            let context = runtree_tui::menu::confirmation_targets(&protected);
                            match flow
                                .confirm(
                                    &format!("Run task {task_id}?"),
                                    "Run task",
                                    &context,
                                    false,
                                )
                                .map_err(prompt_error)?
                            {
                                Some(true) => {}
                                None if flow.retry() => continue,
                                _ => {
                                    flow.finish().map_err(prompt_error)?;
                                    return Ok(ExitCode::Ok);
                                }
                            }
                        }
                    }
                }
                break task_id;
            };
            flow.finish().map_err(prompt_error)?;

            if !loaded.config.tasks.contains_key(&task_id) {
                let available: Vec<String> = loaded.config.tasks.keys().cloned().collect();
                return Err(RuntreeError::new(
                    "TASK_NOT_FOUND",
                    format!("Task \"{task_id}\" not found in config"),
                    ExitCode::NotFound,
                )
                .with_hint(if available.is_empty() {
                    "No tasks are defined under `tasks:` in the active configuration.".to_string()
                } else {
                    format!("Available tasks: {}", available.join(", "))
                }));
            }

            let prefix = commands.for_worktree(wt_path);
            if !picking && (!dry_run || loaded.machine.confirm_mode == ConfirmMode::DenyAll) {
                let protected = cat.task_protected(&env, &task_id);
                if !protected.is_empty() {
                    let subject = format!("Task \"{task_id}\" in environment \"{env}\"");
                    let hint = format!(
                        "If authorized, run `{prefix} run {task_id} {} --yes`.",
                        selector_arg(&env)
                    );
                    let question = format!("Run task {task_id}?");
                    enforce_or_prompt_confirmation(&ConfirmationPrompt {
                        confirm_mode: loaded.machine.confirm_mode,
                        source: loaded.machine.confirm_mode_source.as_deref(),
                        yes,
                        interactive_tty: is_tty_interactive(g_json),
                        subject: &subject,
                        protected: &protected,
                        hint_cmd: &hint,
                        question: &question,
                        summary: "Run task",
                    })?;
                }
            }

            let resolved_dep = resolve_service_context(
                &loaded.config,
                &ctx.repo_root,
                wt,
                &env,
                refresh_env,
                true,
            )
            .await?;
            let resolved_task = resolve_task_with_overrides(
                &loaded.config,
                &resolved_dep,
                &task_id,
                &env_overrides,
            )?;

            if dry_run {
                if should_emit_json(g_json) {
                    let confirm = if resolved_task.confirm { " --yes" } else { "" };
                    let next_run =
                        format!("{prefix} run {task_id} {}{confirm}", selector_arg(&env));
                    print_json_ok(
                        json!({
                            "dryRun": true,
                            "task": resolved_task.id,
                            "check": resolved_task.check.as_ref().map(|c| json!({"command":resolved_task.sensitive.redact(&c.command),"skipOn":c.skip_on,"runOn":c.run_on})),
                            "cwd": resolved_task.cwd,
                            "command": resolved_task.sensitive.redact(&resolved_task.command),
                            "shell": resolved_task.shell,
                            "file": resolved_task.file,
                            "confirmRequired": resolved_task.confirm,
                            "env": resolved_task.sensitive.redact_env(&resolved_task.env, &resolved_task.tainted_env_keys, false),
                        }),
                        &[next_run],
                    );
                } else if !g_quiet {
                    outln!(
                        "Dry run task `{}` in {} ({}): `{}`",
                        resolved_task.id,
                        resolved_task.cwd,
                        env,
                        resolved_task.sensitive.redact(&resolved_task.command)
                    );
                }
                return Ok(ExitCode::Ok);
            }

            let res = execute_task(&resolved_task).await?;
            if should_emit_json(g_json) {
                print_json_ok(serde_json::to_value(&res).unwrap(), &[]);
            } else if !g_quiet {
                outln!(
                    "✓ Task `{}` {} in {}ms",
                    res.task_id,
                    res.status,
                    res.duration_ms
                );
                if !res.output.is_empty() {
                    outln!("{}", res.output);
                }
            }
            Ok(ExitCode::Ok)
        }

        _ => unreachable!(),
    }
}

/// Streams ANSI-colored `[service]` prefixed live logs from all runner panes in the foreground
/// and shuts the deployment down cleanly on `SIGINT` or `SIGTERM` (Docker/CI/sandbox friendly).
#[allow(clippy::too_many_arguments)]
async fn run_foreground_log_stream(
    ctx: &RepoContext,
    config: &RuntreeConfig,
    config_path: &Path,
    wt: &WorktreeInfo,
    env_name: &str,
    services_filter: &[String],
    started: &runtree_daemon::orchestrator::StartDeploymentResult,
    quiet: bool,
) -> RuntreeResult<ExitCode> {
    let use_color = io::stdout().is_terminal() && runtree_tui::menu::TERMINAL.color;
    const ANSI_PALETTE: &[&str] = &[
        "\x1b[36m", // cyan
        "\x1b[32m", // green
        "\x1b[33m", // yellow
        "\x1b[35m", // magenta
        "\x1b[34m", // blue
        "\x1b[96m", // bright cyan
    ];

    let mut pane_to_label: BTreeMap<String, (String, String)> = BTreeMap::new();
    let mut pane_ids: Vec<String> = Vec::new();
    let mut max_name_len = 0usize;
    for (idx, svc) in started.services.iter().enumerate() {
        if let Some(ref pid) = svc.runner_pane_id {
            max_name_len = max_name_len.max(svc.service_id.len());
            let color = ANSI_PALETTE[idx % ANSI_PALETTE.len()].to_string();
            pane_to_label.insert(pid.clone(), (svc.service_id.clone(), color));
            pane_ids.push(pid.clone());
        }
    }

    if !quiet {
        outln!(
            "runtree foreground · {} ({}) — streaming {} service(s) (Ctrl+C / SIGTERM to stop):",
            started.worktree_slug,
            started.env_name,
            pane_ids.len()
        );
        for s in &started.services {
            if let Some(ref u) = s.url {
                outln!("  ● {:<14} {}", s.service_id, u);
            }
        }
    }

    if pane_ids.is_empty() {
        return Ok(ExitCode::Ok);
    }

    // Register SIGTERM and SIGINT handlers BEFORE emitting any initial output so fast callers /
    // CI tests sending a signal as soon as a boot line appears always trigger graceful shutdown.
    #[cfg(unix)]
    let mut sigterm =
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).ok();
    #[cfg(unix)]
    let mut sigint = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt()).ok();

    let mut sub = DaemonClient::connect_or_spawn().await?;
    let mut active_panes: std::collections::BTreeSet<String> = pane_ids.iter().cloned().collect();
    let mut any_nonzero_exit = false;

    let mut stdout = io::stdout();
    for snap in sub.follow_logs(pane_ids, 40).await? {
        let pid = &snap.pane.pane_id;
        let Some((svc_name, color)) = pane_to_label.get(pid) else {
            continue;
        };
        if let Ok(bytes) = B64.decode(snap.replay_b64) {
            for line in String::from_utf8_lossy(&bytes).lines() {
                let clean = strip_ansi_escapes(line);
                if !clean.trim().is_empty() {
                    write_prefixed_line(
                        &mut stdout,
                        svc_name,
                        color,
                        max_name_len,
                        use_color,
                        &clean,
                    );
                }
            }
        }
        if !snap.pane.running {
            let code = snap.pane.exit_code.unwrap_or(0);
            any_nonzero_exit |= code != 0;
            if !quiet {
                write_prefixed_line(
                    &mut stdout,
                    svc_name,
                    color,
                    max_name_len,
                    use_color,
                    &format!("exited with code {code}"),
                );
            }
            active_panes.remove(pid);
        }
    }
    let _ = stdout.flush();
    if active_panes.is_empty() {
        return Ok(if any_nonzero_exit {
            ExitCode::ServiceExited
        } else {
            ExitCode::Ok
        });
    }

    #[cfg(not(unix))]
    let ctrl_c = tokio::signal::ctrl_c();
    #[cfg(not(unix))]
    tokio::pin!(ctrl_c);

    loop {
        tokio::select! {
            biased;
            _ = async {
                #[cfg(unix)]
                {
                    if let Some(ref mut s) = sigint {
                        s.recv().await;
                        return;
                    }
                    std::future::pending::<()>().await;
                }
                #[cfg(not(unix))]
                {
                    let _ = (&mut ctrl_c).await;
                }
            } => {
                if !quiet {
                    outln!("\n[runtree] Received SIGINT — stopping {} ({})...", wt.slug, env_name);
                }
                let _ = stop_deployment(
                    ctx,
                    config,
                    config_path,
                    wt,
                    env_name,
                    &StopOptions {
                        force: false,
                        services: services_filter.to_vec(),
                        progress: Default::default(),
                    },
                )
                .await;
                return Ok(ExitCode::Ok);
            }
            _ = async {
                #[cfg(unix)]
                {
                    if let Some(ref mut s) = sigterm {
                        s.recv().await;
                        return;
                    }
                }
                std::future::pending::<()>().await;
            } => {
                if !quiet {
                    outln!("\n[runtree] Received SIGTERM — stopping {} ({})...", wt.slug, env_name);
                }
                let _ = stop_deployment(
                    ctx,
                    config,
                    config_path,
                    wt,
                    env_name,
                    &StopOptions {
                        force: false,
                        services: services_filter.to_vec(),
                        progress: Default::default(),
                    },
                )
                .await;
                return Ok(ExitCode::Ok);
            }
            ev_res = sub.next_event() => {
                match ev_res {
                    Ok(Some(RpcPushEvent::PaneOutput { pane_id, data_b64, .. })) => {
                        if let (Ok(bytes), Some((svc_name, color))) =
                            (B64.decode(&data_b64), pane_to_label.get(&pane_id))
                        {
                            for line in String::from_utf8_lossy(&bytes).lines() {
                                if !write_prefixed_line(&mut stdout, svc_name, color, max_name_len, use_color, line) {
                                    return Ok(if any_nonzero_exit {
                                        ExitCode::ServiceExited
                                    } else {
                                        ExitCode::Ok
                                    });
                                }
                            }
                            if let Err(e) = stdout.flush()
                                && e.kind() == io::ErrorKind::BrokenPipe
                            {
                                return Ok(if any_nonzero_exit {
                                    ExitCode::ServiceExited
                                } else {
                                    ExitCode::Ok
                                });
                            }
                        }
                    }
                    Ok(Some(RpcPushEvent::PaneStatus { pane_id, running: false, exit_code, .. })) => {
                        if !active_panes.remove(&pane_id) {
                            continue;
                        }
                        if let Some((svc_name, color)) = pane_to_label.get(&pane_id) {
                            let code = exit_code.unwrap_or(0);
                            if code != 0 {
                                any_nonzero_exit = true;
                            }
                            if !quiet {
                                write_prefixed_line(
                                    &mut stdout,
                                    svc_name,
                                    color,
                                    max_name_len,
                                    use_color,
                                    &format!("exited with code {code}"),
                                );
                                let _ = stdout.flush();
                            }
                        }
                        if active_panes.is_empty() {
                            return Ok(if any_nonzero_exit {
                                ExitCode::ServiceExited
                            } else {
                                ExitCode::Ok
                            });
                        }
                    }
                    Ok(Some(RpcPushEvent::PaneRemoved { pane_id })) => {
                        if active_panes.remove(&pane_id) && active_panes.is_empty() {
                            return Ok(if any_nonzero_exit {
                                ExitCode::ServiceExited
                            } else {
                                ExitCode::Ok
                            });
                        }
                    }
                    Ok(None) | Err(_) => {
                        return Ok(if any_nonzero_exit {
                            ExitCode::ServiceExited
                        } else {
                            ExitCode::Ok
                        });
                    }
                    _ => {}
                }
            }
        }
    }
}

fn write_prefixed_line(
    out: &mut io::Stdout,
    svc_name: &str,
    color: &str,
    width: usize,
    use_color: bool,
    line: &str,
) -> bool {
    let res = if use_color {
        writeln!(out, "{color}[{svc_name:<width$}]\x1b[0m {line}")
    } else {
        writeln!(out, "[{svc_name:<width$}] {line}")
    };
    !matches!(res, Err(e) if e.kind() == io::ErrorKind::BrokenPipe)
}

fn build_dry_run_validation(
    config: &RuntreeConfig,
    plan: &runtree_core::composition::Composition,
    resolved: &ResolvedDeployment,
    preview: &EnvFilePreview<'_>,
    wt_setup_result: Option<&runtree_core::worktrees::WorktreeHydrateResult>,
    daemon_connected: bool,
    compact: bool,
) -> (
    &'static str,
    Vec<String>,
    Vec<String>,
    Vec<String>,
    serde_json::Value,
) {
    let has_missing_inputs = !preview.missing.is_empty()
        || !resolved.missing_required_env_files.is_empty()
        || !resolved.missing_required_env_vars.is_empty()
        || !resolved.missing_env_commands.is_empty();
    let status = if !preview.missing.is_empty() {
        "missing"
    } else if !preview.unverified.is_empty() {
        "unverified"
    } else if !resolved.missing_required_env_files.is_empty()
        || !resolved.missing_required_env_vars.is_empty()
        || !resolved.missing_env_commands.is_empty()
    {
        "missing"
    } else if !preview.pending.is_empty() {
        "deferred"
    } else {
        "complete"
    };

    let mut validated = vec!["config".to_string(), "composition".to_string()];
    if plan
        .services
        .values()
        .any(|s| !s.compatible_with.is_empty())
    {
        validated.push("compatibility".to_string());
    }
    let any_env_files = plan
        .selections
        .keys()
        .any(|id| !plan.environment(&config.services, id).env_files.is_empty());
    let any_optional_missing = resolved
        .services
        .iter()
        .any(|s| !s.missing_env_files.is_empty());
    if any_env_files
        && !has_missing_inputs
        && preview.pending.is_empty()
        && preview.unverified.is_empty()
        && !any_optional_missing
    {
        validated.push("envFiles".to_string());
    } else if !resolved.loaded_env_files.is_empty() {
        validated.push(format!(
            "envFiles ({} loaded)",
            resolved.loaded_env_files.len()
        ));
    }
    let any_env_cmds = plan
        .selections
        .keys()
        .any(|id| plan.environment(&config.services, id).env_command.is_some());
    if any_env_cmds && resolved.missing_env_commands.is_empty() {
        validated.push("envCommands".to_string());
    }
    if !has_missing_inputs && preview.pending.is_empty() && preview.unverified.is_empty() {
        validated.push("templates".to_string());
    }
    if resolved.applied_json_patches > 0 && resolved.assumed_json_patch_targets.is_empty() {
        validated.push("jsonPatches".to_string());
    }
    if resolved
        .services
        .iter()
        .any(|s| s.route.is_some() || s.endpoint.is_some())
    {
        validated.push("routes".to_string());
    }
    if daemon_connected {
        validated.push("reuse".to_string());
    }

    let mut assumed = Vec::new();
    if !resolved.missing_required_env_files.is_empty() {
        assumed.push(format!(
            "missing required envFiles tolerated (--allow-missing-env): {}",
            resolved.missing_required_env_files.join(", ")
        ));
    }
    if !resolved.missing_required_env_vars.is_empty() {
        assumed.push(format!(
            "unset required env vars replaced with placeholders: {}",
            resolved.missing_required_env_vars.join(", ")
        ));
    }
    if !resolved.missing_env_commands.is_empty() {
        assumed.push(format!(
            "envCommand skipped/failed: {}",
            resolved.missing_env_commands.join("; ")
        ));
    }
    if !preview.pending.is_empty() {
        assumed.push(format!(
            "pending setup envFiles previewed from main checkout: {}",
            preview
                .pending
                .iter()
                .cloned()
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if !resolved.assumed_json_patch_targets.is_empty() {
        assumed.push(format!(
            "envJsonPatch initialized empty object (missing base value): {}",
            resolved.assumed_json_patch_targets.join(", ")
        ));
    }
    let mut dynamic_ports = Vec::new();
    for s in &resolved.services {
        if s.route
            .as_ref()
            .is_some_and(|r| r.allocated_port.is_none() && r.app_port.is_none())
        {
            dynamic_ports.push(format!("<{}-port>", s.id));
        }
        for (pname, fixed) in &s.named_ports {
            if fixed.is_none() && !s.allocated_ports.contains_key(pname) {
                dynamic_ports.push(format!("<{}-{pname}-port>", s.id));
            }
        }
    }
    if !dynamic_ports.is_empty() {
        assumed.push(format!("dynamic ports ({})", dynamic_ports.join(", ")));
    }

    let mut unverified = Vec::new();
    if preview.preparation_pending {
        unverified.push("selected preparation tasks and checks (unevaluated)".into());
    }
    if !preview.unverified.is_empty() {
        unverified.push(format!(
            "unverified setup envFiles: {}",
            preview
                .unverified
                .iter()
                .cloned()
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if !resolved.missing_required_env_files.is_empty()
        || !preview.missing.is_empty()
        || !resolved.missing_env_commands.is_empty()
    {
        unverified.push(
            "values, port overrides, and JSON patch bases from missing env inputs".to_string(),
        );
    }
    if wt_setup_result.is_some_and(|s| {
        !s.would_copy.is_empty() || !s.would_clone.is_empty() || !s.would_symlink.is_empty()
    }) {
        unverified.push(format!(
            "pending worktree setup (run `runtree wt setup {} {}`)",
            plan.key().replace(',', " "),
            worktree_arg(&resolved.worktree.path)
        ));
    }
    let prereq_count = runtree_core::composition::applicable_prerequisite_count(config, plan);
    if prereq_count > 0 {
        let select_flags = plan
            .selections
            .iter()
            .map(|(k, v)| format!("--select {k}={v}"))
            .collect::<Vec<_>>()
            .join(" ");
        unverified.push(format!(
            "prerequisites ({prereq_count} configured; run `runtree doctor --services {select_flags} {}`)",
            worktree_arg(&resolved.worktree.path)
        ));
    }
    let lifecycle_tasks: BTreeSet<&str> = resolved
        .services
        .iter()
        .flat_map(|s| s.before_start.iter().chain(&s.after_ready))
        .map(String::as_str)
        .collect();
    if !lifecycle_tasks.is_empty() {
        unverified.push(format!(
            "lifecycle tasks ({} beforeStart/afterReady task(s))",
            lifecycle_tasks.len()
        ));
    }
    let mut runtime_parts = Vec::new();
    if resolved.services.iter().any(|s| s.managed) {
        runtime_parts.push("process startup".to_string());
    }
    if resolved.services.iter().any(|s| s.ready.is_some()) {
        runtime_parts.push("readiness probes".to_string());
    }
    if !resolved.verify.is_empty() {
        runtime_parts.push(format!("{} verify check(s)", resolved.verify.len()));
    }
    if !runtime_parts.is_empty() {
        unverified.push(runtime_parts.join(", "));
    }

    let mut inputs_checked = validated.clone();
    if !plan.contexts.is_empty() {
        inputs_checked.push(format!("{} context(s)", plan.contexts.len()));
    }
    let mut inputs_configured = Vec::new();
    let override_keys: Vec<String> = resolved
        .services
        .iter()
        .flat_map(|s| {
            s.launch_overrides
                .keys()
                .map(move |k| format!("{}.{k}", s.id))
        })
        .collect();
    if !override_keys.is_empty() {
        inputs_configured.push(format!(
            "planned launch overrides ({})",
            override_keys.join(", ")
        ));
    }
    if !resolved.missing_env_files.is_empty() {
        inputs_configured.push(format!(
            "optional missing envFiles ({})",
            resolved.missing_env_files.join(", ")
        ));
    }
    let mut inputs_deferred = Vec::new();
    if !preview.pending.is_empty() {
        inputs_deferred.push(format!(
            "pending setup envFiles ({})",
            preview
                .pending
                .iter()
                .cloned()
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if preview.preparation_pending {
        inputs_deferred.push("selected prepare tasks (unevaluated)".to_string());
    }
    let mut inputs_obj = serde_json::Map::new();
    inputs_obj.insert("checked".into(), json!(inputs_checked));
    inputs_obj.insert("configured".into(), json!(inputs_configured));
    inputs_obj.insert("deferred".into(), json!(inputs_deferred));
    inputs_obj.insert("unchecked".into(), json!(unverified));

    let mut obj = serde_json::Map::new();
    obj.insert("status".into(), json!(status));
    if !preview.pending.is_empty() || (!compact && status == "deferred") {
        obj.insert("pendingEnvFiles".into(), json!(preview.pending));
    }
    if !preview.unverified.is_empty() || (!compact && status == "unverified") {
        obj.insert("unverifiedEnvFiles".into(), json!(preview.unverified));
    }
    if !preview.missing.is_empty() || (!compact && status == "missing") {
        obj.insert("missingEnvFiles".into(), json!(preview.missing));
    }
    obj.insert("validated".into(), json!(validated));
    if !assumed.is_empty() || !compact {
        obj.insert("assumed".into(), json!(assumed));
    }
    if !unverified.is_empty() || !compact {
        obj.insert("unverified".into(), json!(unverified));
    }
    obj.insert("inputs".into(), serde_json::Value::Object(inputs_obj));
    (
        status,
        validated,
        assumed,
        unverified,
        serde_json::Value::Object(obj),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforce_confirmation_policy_handles_all_modes_and_sources() {
        let protected = vec!["db=prod".to_string()];

        // deny-all rejects regardless of --yes and interactive TTY
        let err = enforce_confirmation_policy(
            ConfirmMode::DenyAll,
            Some("/etc/runtree/config.yaml"),
            true,
            true,
            "Selection \"db=prod\"",
            &protected,
            "runtree start db=prod --yes",
        )
        .unwrap_err();
        assert_eq!(err.code, "CONFIRMATION_DENIED");
        assert_eq!(err.exit_code, ExitCode::ConfirmationRequired.as_i32());
        let details = err.details.as_ref().unwrap();
        assert_eq!(details.get("confirmMode"), Some(&json!("deny-all")));
        assert_eq!(
            details.get("policySource"),
            Some(&json!("/etc/runtree/config.yaml"))
        );
        assert_eq!(details.get("protected"), Some(&json!(protected)));

        // tty-only rejects non-TTY even with --yes
        let err = enforce_confirmation_policy(
            ConfirmMode::TtyOnly,
            Some("~/.runtree/config.yaml"),
            true,
            false,
            "Selection \"db=prod\"",
            &protected,
            "runtree start db=prod --yes",
        )
        .unwrap_err();
        assert_eq!(err.code, "CONFIRMATION_REQUIRED");
        assert_eq!(err.exit_code, ExitCode::ConfirmationRequired.as_i32());
        assert_eq!(
            err.details.as_ref().and_then(|d| d.get("confirmMode")),
            Some(&json!("tty-only"))
        );
        assert_eq!(
            err.details.as_ref().and_then(|d| d.get("policySource")),
            Some(&json!("~/.runtree/config.yaml"))
        );

        // tty-only in TTY always prompts interactively (even with --yes)
        assert_eq!(
            enforce_confirmation_policy(
                ConfirmMode::TtyOnly,
                None,
                true,
                true,
                "Selection \"db=prod\"",
                &protected,
                "runtree start db=prod --yes",
            )
            .unwrap(),
            ConfirmationDecision::PromptInteractive
        );

        // allow-yes proceeds with --yes in non-TTY, prompts in TTY without --yes, rejects non-TTY without --yes
        assert_eq!(
            enforce_confirmation_policy(
                ConfirmMode::AllowYes,
                None,
                true,
                false,
                "Selection \"db=prod\"",
                &protected,
                "runtree start db=prod --yes",
            )
            .unwrap(),
            ConfirmationDecision::Proceed
        );
        assert_eq!(
            enforce_confirmation_policy(
                ConfirmMode::AllowYes,
                None,
                false,
                true,
                "Selection \"db=prod\"",
                &protected,
                "runtree start db=prod --yes",
            )
            .unwrap(),
            ConfirmationDecision::PromptInteractive
        );
        let err = enforce_confirmation_policy(
            ConfirmMode::AllowYes,
            None,
            false,
            false,
            "Selection \"db=prod\"",
            &protected,
            "runtree start db=prod --yes",
        )
        .unwrap_err();
        assert_eq!(err.code, "CONFIRMATION_REQUIRED");
        assert_eq!(err.hint.as_deref(), Some("runtree start db=prod --yes"));
    }
}
