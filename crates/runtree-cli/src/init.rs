use super::*;
use prompts::SelectOption;
use runtree_core::config::ConfigMode;
use runtree_core::scaffolder::{InitPlan, Template, starter_config};

#[derive(Args, Debug, Default)]
pub(super) struct InitArgs {
    /// Create a personal config under ~/.runtree/projects/
    #[arg(long, conflicts_with_all=["agents","agents_only"])]
    personal: bool,
    /// Personal config mode (default: merge with an existing repo, fallback otherwise)
    #[arg(long,requires="personal", value_parser=["fallback","merge","override"])]
    mode: Option<String>,
    /// Copy the repo config into a personal override or an inheriting worktree
    #[arg(long, conflicts_with = "agents_only")]
    from_repo: bool,
    /// Overwrite the selected config
    #[arg(short, long)]
    force: bool,
    /// Accept defaults without prompting
    #[arg(short, long)]
    yes: bool,
    /// Also generate repository agent guides
    #[arg(long, conflicts_with = "no_agents")]
    agents: bool,
    /// Skip optional agent guides
    #[arg(long, conflicts_with = "agents_only")]
    no_agents: bool,
    /// Generate repository guides from repository YAML only
    #[arg(long)]
    agents_only: bool,
    /// Preview planned files without writing
    #[arg(long)]
    dry_run: bool,
    /// Copy the setup or onboarding prompt without writing files
    #[arg(long, conflicts_with_all=["dry_run","agents_only","agents","from_repo","personal"])]
    copy_prompt: bool,
}

pub(super) fn print_paths(report: &serde_json::Value) {
    for (name, label) in [("repository", "Repository"), ("personal", "Personal")] {
        let file = &report[name];
        let status = if file["exists"] == false {
            "not created"
        } else if file["active"] == true {
            "active"
        } else {
            "inactive"
        };
        let inherited = if file["inherited"] == true {
            ", inherited"
        } else {
            ""
        };
        let mode = file["mode"]
            .as_str()
            .map(|m| format!(", {m}"))
            .unwrap_or_default();
        outln!(
            "{label}: {} ({status}{mode}{inherited})",
            file["path"].as_str().unwrap_or_default()
        );
    }
    if let Some(path) = report["explicit"].as_str() {
        outln!("Explicit: {path}");
    }
    if let Some(message) = report["diagnostic"]["message"].as_str() {
        outln!("Error: {message}");
        if let Some(hint) = report["diagnostic"]["hint"].as_str() {
            outln!("  {hint}");
        }
    }
}

pub(super) fn inspect_paths(
    wt: &Path,
    root: &Path,
    explicit: Option<&Path>,
    json_flag: bool,
    quiet: bool,
) -> RuntreeResult<ExitCode> {
    let report = ConfigPaths::inspect(wt, root, explicit)?;
    if should_emit_json(json_flag) {
        print_json_ok(report, &[]);
    } else if !quiet {
        print_paths(&report);
        if report["activeSources"] == json!([]) && report.get("diagnostic").is_none() {
            outln!("Run `runtree init` to get started.");
        }
    }
    Ok(ExitCode::Ok)
}

pub(super) fn repo_config(
    wt: &Path,
    root: &Path,
    paths: &ConfigPaths,
) -> RuntreeResult<RuntreeConfig> {
    let loaded = load_config(wt, root, Some(&paths.repository))?;
    if loaded.selection.personal_active {
        return Err(invalid(
            "Repository guides require a separate repository file.",
        ));
    }
    Ok(loaded.agent_config().into_owned())
}

pub(super) fn setup_prompt(wt: &Path, name: &str, report: &serde_json::Value) -> String {
    if let Some(file) = report["explicit"].as_str() {
        return runtree_core::prompt::build_authoring_prompt(
            wt,
            name,
            &format!("Edit only `{file}`. Use `--config {file}` for all configuration commands."),
        );
    }
    let status = if report.get("diagnostic").is_some() {
        "Check `runtree inspect config --paths` for the configuration error before editing.".into()
    } else if report["activeSources"] == json!([]) {
        "No config exists yet.".into()
    } else {
        format!(
            "Active sources: {}. Personal mode: {}.",
            report["activeSources"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(" + "),
            report["personal"]["mode"].as_str().unwrap_or("none")
        )
    };
    let inherited = if report["repository"]["inherited"] == true {
        " (inherited; use `runtree init --from-repo --json` for a branch-local copy)"
    } else {
        ""
    };
    format!(
        "Repository: `{}`{inherited}. Personal: `{}`. {status}\n\
         Personal configMode: fallback yields to repo YAML, merge applies personal changes over it, override uses the personal file alone. Use `runtree prompt onboard` to prepare an existing setup.\n{}",
        report["repository"]["path"].as_str().unwrap_or_default(),
        report["personal"]["path"].as_str().unwrap_or_default(),
        build_setup_prompt(wt, name)
    )
}

fn author_prompt(
    wt: &Path,
    name: &str,
    path: &Path,
    mode: Option<ConfigMode>,
    paths: &ConfigPaths,
) -> String {
    let role = match mode {
        None => "repository",
        Some(ConfigMode::Merge) => {
            "personal merge: change only the requested settings; validate the combined result"
        }
        Some(ConfigMode::Override) => "personal override: complete independent configuration",
        Some(ConfigMode::Fallback) => {
            "personal fallback: complete configuration used only without repo YAML"
        }
    };
    let destination = format!(
        "Edit only `{}` ({role}). Preserve its header and mode. Repository path: `{}`. If the file is inactive, verify it explicitly with `--config`.",
        path.display(),
        paths.repository.display()
    );
    runtree_core::prompt::build_authoring_prompt(wt, name, &destination)
}

fn invalid(message: &str) -> RuntreeError {
    RuntreeError::new("INVALID_ARGS", message, ExitCode::InvalidArgs)
}

fn prompt_error(e: io::Error) -> RuntreeError {
    RuntreeError::new("PROMPT_ERROR", e.to_string(), ExitCode::GeneralError)
}

fn choose(title: &str, choices: &[(&str, &str, &str)]) -> RuntreeResult<Option<String>> {
    let options: Vec<_> = choices
        .iter()
        .map(|&(value, label, hint)| SelectOption {
            value,
            label,
            hint: Some(hint),
        })
        .collect();
    prompts::select_setup(title, &options).map_err(prompt_error)
}

fn copy(prompt: &str) {
    if copy_to_clipboard(prompt).is_ok() {
        outln!("✓ Prompt copied. Paste it into your coding agent.");
    } else {
        outln!("{prompt}");
    }
}

async fn copy_existing(
    ctx: &RepoContext,
    explicit: Option<&Path>,
    json_mode: bool,
) -> RuntreeResult<ExitCode> {
    let root = Path::new(&ctx.repo_root);
    let wt = Path::new(&ctx.current_worktree_path);
    let (kind, prompt) = match load_config(wt, root, explicit) {
        Ok(loaded) => (
            "onboard",
            build_onboard_prompt(root, wt, &ctx.current_worktree, &loaded).await,
        ),
        Err(_) => (
            "setup",
            setup_prompt(
                wt,
                &ctx.repo_name,
                &ConfigPaths::inspect(wt, root, explicit)?,
            ),
        ),
    };
    if json_mode {
        let tool = copy_to_clipboard(&prompt).ok();
        print_json_ok(
            json!({"promptKind":kind,"prompt":prompt,"copied":tool.is_some(),"clipboardTool":tool}),
            &[],
        );
    } else {
        copy(&prompt);
    }
    Ok(ExitCode::Ok)
}

/// Return None when the user cancels. An existing repository is consulted
/// only for a merge or a requested copy, never for a fresh override.
fn personal_choice(
    args: &InitArgs,
    paths: &ConfigPaths,
    interactive: bool,
    valid_repo: bool,
) -> RuntreeResult<Option<(ConfigMode, bool)>> {
    let has_repo = paths.repository.is_file();
    let mode = match args.mode.as_deref() {
        Some("merge") => ConfigMode::Merge,
        Some("override") => ConfigMode::Override,
        Some("fallback") => ConfigMode::Fallback,
        _ if args.from_repo => ConfigMode::Override,
        _ if !has_repo => ConfigMode::Fallback,
        _ if interactive && !valid_repo => {
            if prompts::confirm(
                "Repo config is invalid. Create a fresh personal override?",
                false,
            )
            .map_err(prompt_error)?
                != Some(true)
            {
                return Ok(None);
            }
            ConfigMode::Override
        }
        _ if interactive => {
            outln!(
                "This repo already has {}.",
                paths.repository.file_name().unwrap().to_string_lossy()
            );
            match choose(
                "Which configuration should runtree use?",
                &[
                    (
                        "merge",
                        "Merge (recommended)",
                        "Use the repo config with your personal changes applied.",
                    ),
                    (
                        "override",
                        "Override",
                        "Use only your personal config and ignore the repo config.",
                    ),
                ],
            )?
            .as_deref()
            {
                Some("merge") => ConfigMode::Merge,
                Some(_) => ConfigMode::Override,
                None => return Ok(None),
            }
        }
        _ => ConfigMode::Merge,
    };
    if args.from_repo && mode != ConfigMode::Override {
        return Err(invalid("--from-repo requires a personal override."));
    }
    let from_repo = if interactive && valid_repo && mode == ConfigMode::Override && !args.from_repo
    {
        match choose(
            "Start your personal config from:",
            &[
                (
                    "copy",
                    "Copy of the repo config",
                    "Future repository changes won't sync.",
                ),
                ("starter", "Blank starter", "Define your own services."),
            ],
        )? {
            Some(choice) => choice == "copy",
            None => return Ok(None),
        }
    } else {
        args.from_repo
    };
    Ok(Some((mode, from_repo)))
}

pub(super) async fn run(
    ctx: &RepoContext,
    explicit: Option<&Path>,
    args: &InitArgs,
    json_flag: bool,
) -> RuntreeResult<ExitCode> {
    let wt = Path::new(&ctx.current_worktree_path);
    let root = Path::new(&ctx.repo_root);
    let json_mode = should_emit_json(json_flag);
    if args.copy_prompt {
        return copy_existing(ctx, explicit, json_mode).await;
    }
    if explicit.is_some() {
        return Err(invalid(
            "Use `runtree init` without --config to create project files.",
        ));
    }
    let interactive =
        is_tty_interactive(json_flag) && !args.yes && !args.dry_run && !args.agents_only;
    let paths = ConfigPaths::discover(wt, root)?;
    let has_repo = paths.repository.is_file();
    let mut personal = args.personal;
    let mut from_repo = args.from_repo;
    let mut agents_only = args.agents_only;
    if interactive && !personal && !args.agents && !args.from_repo {
        outln!(
            "Repository: {}{}",
            paths.repository.display(),
            if paths.inherited {
                " (inherited)"
            } else if has_repo {
                " (exists)"
            } else {
                ""
            }
        );
        outln!(
            "Personal:   {}{}",
            paths.personal.display(),
            if paths.personal.exists() {
                " (exists)"
            } else {
                ""
            }
        );
        let answer = choose(
            "Where should runtree create the config?",
            &[
                (
                    "repo",
                    "Repository (recommended)",
                    if has_repo {
                        "Use the existing repo config."
                    } else {
                        "Create runtree.yaml in your repo for version control."
                    },
                ),
                (
                    "personal",
                    "Personal",
                    if has_repo {
                        "Keep your settings outside the repo."
                    } else {
                        "Try runtree without adding runtree.yaml to your repo."
                    },
                ),
            ],
        )?;
        let Some(answer) = answer else {
            return Ok(ExitCode::Ok);
        };
        personal = answer == "personal";
    }
    let target = if personal {
        paths.personal.clone()
    } else if paths.inherited && !agents_only {
        wt.join("runtree.yaml")
    } else {
        paths.repository.clone()
    };
    runtree_core::config::require_yaml(&target)?;
    if personal {
        runtree_core::paths::check_personal_destination(&target, &ctx.worktrees)?;
    }
    if !personal && paths.inherited && interactive && !from_repo {
        match choose(
            "This checkout inherits the main config.",
            &[
                (
                    "use",
                    "Use inherited config",
                    "Leave the main checkout unchanged.",
                ),
                (
                    "copy",
                    "Create a branch-local copy",
                    "Copy into this checkout.",
                ),
            ],
        )?
        .as_deref()
        {
            Some("use") => return copy_existing(ctx, None, false).await,
            Some(_) => from_repo = true,
            None => return Ok(ExitCode::Ok),
        }
    }
    if !personal && from_repo && !paths.inherited {
        return Err(invalid(
            "--from-repo requires --personal or an inherited repo file.",
        ));
    }
    let existing = target.exists();
    let mut replace = args.force;
    if existing && !replace && !agents_only {
        if !interactive {
            return Err(RuntreeError::new(
                "CONFIG_ALREADY_EXISTS",
                format!("Config already exists at {}.", target.display()),
                ExitCode::Conflict,
            )
            .with_detail("existingConfig", json!(target))
            .with_hint("Use `runtree prompt onboard`, or --force to replace this file."));
        }
        outln!("Found {}", target.display());
        let selected = paths.select(None);
        if let Ok(selection) = &selected {
            if personal && let Some(mode) = selection.mode {
                outln!(
                    "Mode: {}. Edit configMode in this file to change it.",
                    mode.name()
                );
            }
            if personal && !selection.personal_active || !personal && !selection.repository_active {
                outln!("This file is inactive. Onboarding uses the active config.");
            }
        }
        let mut actions = vec![
            (
                "onboard",
                "Set up this machine",
                "Copy an onboarding prompt.",
            ),
            (
                "edit",
                "Update with a coding agent",
                "Copy a prompt for this file.",
            ),
            (
                "bootstrap",
                "Bootstrap now",
                "Prepare this checkout and run doctor.",
            ),
        ];
        if !personal && !args.no_agents {
            actions.push(("agents", "Sync agent guides", "Use repository YAML only."));
        }
        actions.push(("replace", "Replace configuration", "Start over."));
        match choose("Choose an action:", &actions)?.as_deref() {
            Some("onboard") => return copy_existing(ctx, None, false).await,
            Some("bootstrap") => return bootstrap(ctx, None).await,
            Some("agents") => agents_only = true,
            Some("edit") => {
                let mode = if personal { selected?.mode } else { None };
                copy(&author_prompt(wt, &ctx.repo_name, &target, mode, &paths));
                return Ok(ExitCode::Ok);
            }
            Some("replace") => {
                replace = prompts::confirm("Overwrite this file?", false).map_err(prompt_error)?
                    == Some(true);
                if !replace {
                    return Ok(ExitCode::Ok);
                }
            }
            _ => return Ok(ExitCode::Ok),
        }
    }
    let mode = if personal {
        let valid = interactive && has_repo && repo_config(wt, root, &paths).is_ok();
        let Some((mode, copy)) = personal_choice(args, &paths, interactive, valid)? else {
            return Ok(ExitCode::Ok);
        };
        from_repo = copy;
        Some(mode)
    } else {
        None
    };
    let overlay = mode == Some(ConfigMode::Merge) && has_repo;
    let template = !agents_only && !from_repo && !overlay;
    let cfg = if template {
        starter_config(&ctx.repo_name)
    } else {
        repo_config(wt, root, &paths)?
    };
    let source = if overlay {
        Template::Overlay
    } else if from_repo {
        Template::Copy(&paths.repository)
    } else {
        Template::Starter(&ctx.repo_name)
    };
    let plan = if agents_only {
        None
    } else {
        Some(InitPlan::new(target.clone(), root, mode, source)?)
    };
    let include_agents = agents_only || args.agents;
    let mut planned = vec![];
    if plan.is_some() {
        planned.push(target.clone());
    }
    if include_agents {
        planned.extend([skill_file_path(wt), agents_md_path(wt)]);
    }
    let active = if personal {
        mode != Some(ConfigMode::Fallback) || !has_repo
    } else {
        paths
            .select(None)
            .is_ok_and(|s| s.mode != Some(ConfigMode::Override))
    };
    let warning = if !active && !agents_only {
        Some(
            "This file will be inactive. Check `runtree inspect config --paths` and edit the personal configMode.",
        )
    } else if plan.as_ref().is_some_and(|p| p.removed_grant) {
        Some(
            "Skipped open.trustedSchemes. Authorize trusted schemes yourself in the personal file.",
        )
    } else {
        None
    };
    if !json_mode && let Some(message) = warning {
        outln!("Warning: {message}");
    }
    let mut written = vec![];
    let mut changes: Vec<FileDiffSummary> = vec![];
    if !args.dry_run {
        if let Some(plan) = &plan {
            plan.write(replace)?;
            written.push(target.clone());
        }
        if include_agents {
            let docs = write_agent_docs(wt, &cfg)?;
            if docs.updated_skill {
                written.push(docs.skill_path);
            }
            if docs.updated_agents_md {
                written.push(docs.agents_md_path);
            }
            changes = docs.changes;
        }
    }
    let prompt = author_prompt(wt, &ctx.repo_name, &target, mode, &paths);
    if json_mode {
        let mut payload = json!({
            "repoRoot": root,
            "worktreePath": wt,
            "path": target,
            "active": active,
            "warning": warning,
            "role": if personal { "personal" } else { "repository" },
            "configMode": mode,
            "format": "yaml",
            "includeAgents": include_agents,
            "project": cfg.project,
            "projectSource": if template { ctx.repo_name_source } else { "configuration" },
            "existingConfig": existing.then_some(&target),
            "services": cfg.services.keys().collect::<Vec<_>>(),
            "presets": cfg.presets.keys().collect::<Vec<_>>(),
            "defaultPreset": cfg.default_preset,
            "editableTemplate": template,
            "dryRun": args.dry_run,
            "plannedFiles": planned,
            "writtenFiles": written,
            "changes": changes,
        });
        if template {
            payload["note"] = json!("Replace the example command or use `runtree prompt setup`.");
        }
        if !agents_only && !args.dry_run {
            payload["prompt"] = json!(prompt);
        }
        let next = if args.dry_run {
            let mut cmd = String::from("runtree init");
            if personal {
                cmd.push_str(" --personal");
            }
            if let Some(mode) = mode {
                cmd.push_str(&format!(" --mode {}", mode.name()));
            }
            if from_repo {
                cmd.push_str(" --from-repo");
            }
            if replace {
                cmd.push_str(" --force");
            }
            if agents_only {
                cmd.push_str(" --agents-only");
            } else if include_agents {
                cmd.push_str(" --agents");
            }
            format!("{cmd} --json")
        } else if agents_only {
            "runtree status".into()
        } else {
            "runtree inspect config --paths".into()
        };
        print_json_ok(payload, &[next]);
    } else if args.dry_run {
        for path in planned {
            outln!("Would write {}", path.display());
        }
    } else {
        if !agents_only {
            outln!(
                "✓ {} {}",
                if existing { "Replaced" } else { "Created" },
                target.display()
            );
        }
        for change in changes {
            outln!("{} ({})", change.path, change.status);
        }
        if interactive && !agents_only {
            match prompts::confirm("Copy setup prompt for your coding agent?", true)
                .map_err(prompt_error)?
            {
                Some(true) => copy(&prompt),
                Some(false) => outln!("Edit the config, then run `runtree start -i`."),
                None => {}
            }
        }
    }
    Ok(ExitCode::Ok)
}

async fn bootstrap(ctx: &RepoContext, explicit_cfg: Option<&Path>) -> RuntreeResult<ExitCode> {
    let wt_path = PathBuf::from(&ctx.current_worktree_path);
    let loaded = load_config(&wt_path, Path::new(&ctx.repo_root), explicit_cfg)?;
    let missing_tpls = find_missing_env_template_pairs(&loaded.config, &wt_path);
    let init_from_example = if !missing_tpls.is_empty() {
        let pairs: Vec<String> = missing_tpls
            .iter()
            .map(|(dst, tpl)| format!("{dst} ← {tpl}"))
            .collect();
        match prompts::confirm(
            &format!(
                "Initialize missing local env file(s) from template(s)? ({})",
                pairs.join(", ")
            ),
            true,
        )
        .map_err(|e| RuntreeError::new("PROMPT_ERROR", e.to_string(), ExitCode::GeneralError))?
        {
            Some(ans) => ans,
            None => return Ok(ExitCode::Ok),
        }
    } else {
        false
    };

    let res = hydrate_worktree(
        ctx,
        &loaded.config,
        Some(&loaded.config_path),
        &ctx.current_worktree,
        &HydrateOptions {
            force: false,
            only: None,
            dry_run: false,
            show_progress: true,
            allow_main: true,
            from_example: init_from_example,
        },
    )?;
    if !res.initialized_from_example.is_empty() {
        outln!(
            "✓ Initialized from templates: {}",
            res.initialized_from_example.join(", ")
        );
    }
    outln!();
    let _ = handle_doctor_cmd(
        ctx,
        explicit_cfg,
        &ctx.current_worktree,
        None,
        loaded.config.default_preset.is_some(),
        true,
        false,
    )
    .await;
    outln!("\nNext: review initialized values, then choose services with `runtree start -i`.");
    Ok(ExitCode::Ok)
}
