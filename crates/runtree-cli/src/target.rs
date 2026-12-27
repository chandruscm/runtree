use crate::{Cli, Commands};
use runtree_core::{
    composition::{PresetHint, Request},
    worktrees::discover_repo_context,
};
use runtree_daemon::client::DaemonClient;
use runtree_protocol::{
    ExitCode, RepoContext, RunRecord, RuntreeError, RuntreeResult, WorktreeInfo,
};
use serde_json::json;
use std::path::Path;

/// Canonical keys from active runs are already complete. Expanding one against
/// today's dependencies could redirect a terminal to a different process.
pub async fn pane_run(
    ctx: &RepoContext,
    wt: &WorktreeInfo,
    config: Option<&Path>,
    selector: Option<&str>,
) -> RuntreeResult<RunRecord> {
    let key = match selector {
        Some(key) if key.contains('=') => key.to_owned(),
        preset => {
            let loaded = runtree_core::config::load_config(
                wt.path.as_ref(),
                ctx.repo_root.as_ref(),
                config,
            )?;
            runtree_core::composition::catalog(&loaded.config)
                .resolve(preset.unwrap_or_default())?
                .key()
        }
    };
    if let Some(mut client) = DaemonClient::try_connect().await?
        && let Some(run) = client.ping().await?.runs.into_iter().find(|r| {
            r.key.repo_root == ctx.repo_root
                && r.key.worktree_path.as_ref() == Some(&wt.path)
                && r.key.env_name == key
        })
    {
        return Ok(run);
    }
    Err(
        RuntreeError::new("RUN_NOT_FOUND", "No matching run", ExitCode::NotFound)
            .with_hint("List active IDs with `runtree status --active --compact --json`."),
    )
}

pub fn composition_request_with_hint(
    catalog: &runtree_core::composition::Catalog<'_>,
    preset: Option<&str>,
    mut services: Vec<String>,
    flags: Vec<String>,
    preset_hint: Option<PresetHint<'_>>,
) -> RuntreeResult<Request> {
    services.extend(flags);
    match preset {
        Some(name) => Ok(Request::Preset(name.to_owned())),
        None if services.is_empty() => Ok(catalog.default_request()),
        None => catalog.explicit_request(services.iter().map(String::as_str), preset_hint),
    }
}

/// Resolve an active run once, before dispatch. Never infer a run for `start` or `explain`:
/// explicit selections are independent of what happens to be running.
pub async fn resolve(cli: &mut Cli) -> RuntreeResult<Option<String>> {
    let args = &cli.selectors;
    if args.preset.len() > 1 || args.id.len() > 1 {
        return Err(RuntreeError::new(
            "SELECTION_CONFLICT",
            "Specify a single preset or run ID",
            ExitCode::InvalidArgs,
        ));
    }
    let preset = args.preset.first();
    let id = args.id.first();
    if let Some(Commands::Daemon { action }) = &cli.command {
        if preset.is_some() || !args.select.is_empty() {
            return Err(RuntreeError::new(
                "INVALID_ARGS",
                "`runtree daemon` does not accept --preset or --select",
                ExitCode::InvalidArgs,
            ));
        }
        if id.is_some() && !matches!(action, crate::cli_args::DaemonCommands::DefaultRoute { .. }) {
            let mut err = RuntreeError::new(
                "INVALID_ARGS",
                "Only `runtree daemon default-route` accepts --id",
                ExitCode::InvalidArgs,
            );
            if matches!(action, crate::cli_args::DaemonCommands::Stop) {
                err = err.with_hint("To stop a single run, use `runtree stop --id <id>`.");
            }
            return Err(err);
        }
        return Ok(None);
    }
    if matches!(
        cli.command,
        Some(Commands::Status {
            all_repos: true,
            ..
        })
    ) {
        if id.is_some() || preset.is_some() || !args.select.is_empty() || cli.worktree.is_some() {
            return Err(RuntreeError::new(
                "INVALID_ARGS",
                "`runtree status --all-repos` cannot be combined with --id, --preset, --select, or --worktree",
                ExitCode::InvalidArgs,
            )
            .with_hint(
                "Run `runtree status --all-repos` to list active runs across all repositories, or omit `--all-repos` to filter a single repository.",
            ));
        }
        return Ok(None);
    }
    if let Some(preset) = preset {
        if !runtree_protocol::is_valid_identifier(preset) {
            return Err(RuntreeError::new(
                "INVALID_PRESET",
                "Expected a preset name after --preset",
                ExitCode::InvalidArgs,
            ));
        }
        let is_prepare_all = matches!(&cli.command, Some(Commands::Prepare { all: true, .. }));
        if !args.select.is_empty()
            || matches!(
                &cli.command,
                Some(
                    Commands::Start { services, .. }
                        | Commands::Explain { services, .. }
                        | Commands::Prepare { services, .. }
                ) if !services.is_empty()
            )
            || is_prepare_all
        {
            let hint = if is_prepare_all {
                "Pass either `--all` or `-p <preset>`, not both.".to_string()
            } else {
                format!(
                    "List every service=environment explicitly or edit a copy with `runtree start -i -p {preset}`."
                )
            };
            return Err(RuntreeError::new(
                "SELECTION_CONFLICT",
                "A preset cannot be combined with individual selections or --all",
                ExitCode::InvalidArgs,
            )
            .with_hint(hint));
        }
    }
    let explicit = id.is_some();
    if (explicit
        || matches!(
            cli.command,
            Some(Commands::Stop { all: true, .. } | Commands::Prepare { all: true, .. })
        ))
        && (preset.is_some() || !args.select.is_empty())
    {
        return Err(RuntreeError::new(
            "SELECTION_CONFLICT",
            "A preset or individual selections cannot be combined with --id or --all",
            ExitCode::InvalidArgs,
        ));
    }
    if matches!(
        cli.command,
        Some(
            Commands::Start { .. }
                | Commands::Prepare { .. }
                | Commands::Explain { .. }
                | Commands::Inspect { .. }
                | Commands::Stop { all: true, .. }
        )
    ) {
        if explicit {
            return Err(RuntreeError::new(
                "INVALID_ARGS",
                "Use --id with a single existing run",
                ExitCode::InvalidArgs,
            ));
        }
        if matches!(cli.command, Some(Commands::Inspect { .. }))
            && (preset.is_some() || !args.select.is_empty())
        {
            return Err(RuntreeError::new(
                "INVALID_ARGS",
                "`runtree inspect` does not accept --preset or --select",
                ExitCode::InvalidArgs,
            )
            .with_hint("Use `runtree explain <PAIRS>` to inspect one selection, `runtree inspect config --service <SVC> --env <ENV>` to expand one environment, or `runtree inspect diff api=local --vs api=local db=local --text` (or `--preset-left`/`--preset-right`) to compare two selections."));
        }
        return Ok(preset.cloned());
    }
    if !explicit
        && args.select.is_empty()
        && (preset.is_some()
            || !matches!(
                cli.command,
                Some(
                    Commands::Stop { .. }
                        | Commands::Restart { .. }
                        | Commands::Wait { .. }
                        | Commands::Logs { .. }
                        | Commands::Traffic { .. }
                        | Commands::Attach { .. }
                        | Commands::Env { .. }
                        | Commands::Open { .. }
                        | Commands::Url { .. }
                        | Commands::Shell { .. }
                        | Commands::Exec { .. }
                        | Commands::Run { .. }
                        | Commands::Verify { .. }
                )
            ))
    {
        return Ok(preset.cloned());
    }
    let cwd = std::env::current_dir()
        .map_err(|e| RuntreeError::new("CWD_ERROR", e.to_string(), ExitCode::GeneralError))?;
    let ctx = discover_repo_context(&cwd)?;
    let wt = runtree_core::worktrees::resolve_worktree(&ctx, cli.worktree.as_deref())?;
    if !args.select.is_empty() {
        let loaded = runtree_core::config::load_config(
            wt.path.as_ref(),
            ctx.repo_root.as_ref(),
            cli.config.as_deref(),
        )?;
        let catalog = runtree_core::composition::catalog(&loaded.config);
        let request = catalog.explicit_request(
            args.select.iter().map(String::as_str),
            Some(PresetHint::ReplaceSelect),
        )?;
        let plan = catalog.compose(&request)?;
        return Ok(Some(plan.key()));
    }
    let services: &[String] = match &cli.command {
        Some(
            Commands::Stop { services, .. }
            | Commands::Restart { services, .. }
            | Commands::Logs { services, .. },
        ) => services,
        Some(
            Commands::Traffic { service, .. }
            | Commands::Attach { service, .. }
            | Commands::Env { service, .. }
            | Commands::Shell { service, .. }
            | Commands::Exec { service, .. },
        ) => service.as_slice(),
        _ => &[],
    };
    let (mut runs, cancelling_run_ids) = match DaemonClient::try_connect().await? {
        Some(mut client) => {
            if explicit
                || matches!(
                    cli.command,
                    Some(Commands::Stop { .. } | Commands::Restart { .. })
                )
            {
                client.ensure_compatible().await?;
            }
            let info = client.ping().await?;
            (info.runs, info.cancelling_run_ids)
        }
        None => (vec![], vec![]),
    };
    let is_stop = matches!(cli.command, Some(Commands::Stop { .. }));
    runs.retain(|run| {
        run.key.repo_root == ctx.repo_root
            && (explicit && cli.worktree.is_none()
                || run.key.worktree_path.as_ref() == Some(&wt.path))
            && id.is_none_or(|id| id == &run.id)
            && (explicit
                || services.iter().all(|svc| {
                    if is_stop {
                        (run.starting && run.selections.contains_key(svc))
                            || run.origins.contains_key(svc)
                    } else {
                        run.selections.contains_key(svc)
                    }
                }))
    });
    match runs.as_slice() {
        [] if explicit => {
            if matches!(
                cli.command,
                Some(Commands::Logs { .. } | Commands::Traffic { .. })
            ) || matches!(
                &cli.command,
                Some(Commands::Prompt { kind, .. }) if kind.eq_ignore_ascii_case("debug")
            ) {
                // Allow `runtree logs --id <rolled-back-id>`, `runtree traffic --id <id>`,
                // and `runtree prompt debug --id <rolled-back-id>` to query daemon stores directly.
                Ok(None)
            } else if let Some(target_id) = id
                && cancelling_run_ids.iter().any(|cid| cid == target_id)
            {
                Err(RuntreeError::new(
                    "DEPLOYMENT_BUSY",
                    format!("Cancellation for run {target_id} is already in progress"),
                    ExitCode::Conflict,
                )
                .with_detail("id", json!(target_id))
                .with_detail("cancellationAccepted", json!(true))
                .with_detail("cleanupInProgress", json!(true))
                .with_hint(
                    "Wait for the pending `start` command to finish and report `START_CANCELLED`. Cleanup (including process stop timeouts and teardown hooks) may outlive the run's entry in `runtree status --active`.",
                ))
            } else {
                Err(
                    RuntreeError::new("RUN_NOT_FOUND", "No matching run", ExitCode::NotFound)
                        .with_hint(
                            "List active IDs with `runtree status --active --compact --json`.",
                        ),
                )
            }
        }
        [] => Ok(None),
        [run] => {
            if explicit {
                cli.worktree = run.key.worktree_path.clone();
            }
            if !matches!(
                cli.command,
                Some(
                    Commands::Stop { .. }
                        | Commands::Status { .. }
                        | Commands::Wait { .. }
                        | Commands::Logs { .. }
                        | Commands::Traffic { .. }
                        | Commands::Attach { .. }
                )
            ) {
                let path = run.key.worktree_path.as_deref().unwrap_or(&wt.path);
                let loaded = runtree_core::config::load_config(
                    path.as_ref(),
                    ctx.repo_root.as_ref(),
                    cli.config.as_deref(),
                )?;
                if !runtree_core::composition::catalog(&loaded.config)
                    .resolve(&run.key.env_name)
                    .is_ok_and(|plan| plan.selections == run.selections)
                {
                    return Err(RuntreeError::new(
                        "RUN_CONFIG_CHANGED",
                        "The recorded selection is no longer valid in this configuration",
                        ExitCode::Conflict,
                    )
                    .with_hint(format!(
                        "Stop the old run with `runtree stop --id {}` and start the new selection.",
                        run.id
                    )));
                }
            }
            Ok(Some(run.key.env_name.clone()))
        }
        _ => Err(RuntreeError::new(
            "AMBIGUOUS_RUN",
            "Multiple runs match this worktree",
            ExitCode::Conflict,
        )
        .with_detail("runs", json!(runs))
        .with_hint("Pass --id <id> from `runtree status --active --compact --json`.")),
    }
}
