use super::*;
use clap::builder::{PossibleValuesParser, TypedValueParser};
use prompts::SelectOption;
use runtree_core::config::{ConfigMode, ConfigReport, ConfigSources};
use runtree_core::scaffolder::{InitPlan, Template, starter_config};

fn mode_parser() -> impl TypedValueParser<Value = ConfigMode> {
    PossibleValuesParser::new(ConfigMode::ALL.map(ConfigMode::name)).try_map(ConfigMode::try_from)
}

#[derive(Args, Debug, Default)]
pub(super) struct InitArgs {
    /// Create a personal config under ~/.runtree/projects/
    #[arg(long, conflicts_with_all=["agents","agents_only"])]
    personal: bool,
    /// Personal config mode (default: merge with an existing repo, fallback otherwise)
    #[arg(long, requires = "personal", value_parser = mode_parser())]
    mode: Option<ConfigMode>,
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

pub(super) fn print_paths(sources: &ConfigSources) {
    let repo = &sources.repository;
    let personal = &sources.personal;
    for (label, path, exists, active, inherited, mode) in [
        (
            "Repository",
            &repo.path,
            repo.exists,
            repo.active,
            repo.inherited,
            None,
        ),
        (
            "Personal",
            &personal.path,
            personal.exists,
            personal.active,
            false,
            personal.mode,
        ),
    ] {
        let status = if !exists {
            "not created"
        } else if active {
            "active"
        } else {
            "inactive"
        };
        let inherited = if inherited { ", inherited" } else { "" };
        let mode = mode.map(|m| format!(", {}", m.name())).unwrap_or_default();
        outln!("{label}: {} ({status}{mode}{inherited})", path.display());
    }
    if let Some(path) = &sources.explicit {
        outln!("Explicit: {}", path.display());
    }
}

pub(super) fn inspect_paths(
    wt: &Path,
    root: &Path,
    explicit: Option<&Path>,
    json_flag: bool,
    quiet: bool,
    compact: bool,
) -> RuntreeResult<ExitCode> {
    let report = ConfigPaths::inspect(wt, root, explicit)?.report;
    if should_emit_json(json_flag) {
        let mut payload = json!(report);
        if compact {
            payload["compact"] = json!(true);
        }
        print_json_ok(payload, &[]);
    } else if !quiet {
        print_paths(&report.sources);
        for warning in &report.user_config_warnings {
            outln!("Warning: {warning}");
        }
        if let Some(err) = report.diagnostic {
            outln!("Error: {}", err.message);
            if let Some(hint) = err.hint {
                outln!("  {hint}");
            }
        } else if report.sources.active_sources.is_empty() {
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

pub(super) fn setup_prompt(wt: &Path, name: &str, report: &ConfigReport) -> String {
    let sources = &report.sources;
    if let Some(file) = &sources.explicit {
        return runtree_core::prompt::build_authoring_prompt(
            wt,
            name,
            &format!("Edit only `{}`.", file.display()),
        );
    }
    let status = if report.diagnostic.is_some() {
        "Check `runtree inspect config --paths` for the configuration error before editing.".into()
    } else if sources.active_sources.is_empty() {
        "No config exists yet.".into()
    } else {
        format!(
            "Active sources: {}. Personal mode: {}.",
            sources.active_sources.join(" + "),
            sources.personal.mode.map_or("none", ConfigMode::name)
        )
    };
    let inherited = if sources.repository.inherited {
        " (inherited; use `runtree init --from-repo --json` for a branch-local copy)"
    } else {
        ""
    };
    format!(
        "Repository: `{}`{inherited}. Personal: `{}`. {status}\n\
         Personal configMode: fallback yields to repo YAML, merge applies personal changes over it, override uses the personal file alone. Use `runtree prompt onboard` to prepare an existing setup.\n{}",
        sources.repository.path.display(),
        sources.personal.path.display(),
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

fn display_path(path: &Path) -> String {
    short_path(
        path,
        std::env::current_dir().ok().as_deref(),
        std::env::home_dir().as_deref(),
    )
    .replace(char::is_control, "�")
}

fn short_path(path: &Path, cwd: Option<&Path>, home: Option<&Path>) -> String {
    for (base, prefix) in [(cwd, "."), (home, "~")] {
        if let Some(base) = base
            && let Ok(rest) = path.strip_prefix(base)
        {
            return format!("{prefix}/{}", rest.display());
        }
    }
    path.display().to_string()
}

#[test]
fn display_paths_use_the_callers_directory_and_home() {
    let display = |path: &str| {
        short_path(
            Path::new(path),
            Some(Path::new("/home/dev/repo")),
            Some(Path::new("/home/dev")),
        )
    };
    assert_eq!(display("/home/dev/repo/runtree.yaml"), "./runtree.yaml");
    assert_eq!(
        display("/home/dev/repo-feature/runtree.yaml"),
        "~/repo-feature/runtree.yaml"
    );
    assert_eq!(display("/other/runtree.yaml"), "/other/runtree.yaml");
}

fn choose(
    title: &str,
    summary: &str,
    choices: &[SelectOption<'_>],
) -> RuntreeResult<Option<String>> {
    prompts::select_setup(title, summary, choices).map_err(prompt_error)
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
    commands: &CommandContext,
    json_mode: bool,
) -> RuntreeResult<ExitCode> {
    let root = Path::new(&ctx.repo_root);
    let wt = Path::new(&ctx.current_worktree_path);
    let inspection = ConfigPaths::inspect(wt, root, commands.explicit.as_deref())?;
    let (kind, prompt) = match inspection.loaded {
        Ok(loaded) => (
            "onboard",
            build_onboard_prompt(root, wt, &ctx.current_worktree, &loaded).await,
        ),
        Err(_) => (
            "setup",
            setup_prompt(wt, &ctx.repo_name, &inspection.report),
        ),
    };
    let prompt = commands.prompt(prompt);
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
    let mode = match args.mode {
        Some(mode) => mode,
        _ if args.from_repo => ConfigMode::Override,
        _ if !has_repo => ConfigMode::Fallback,
        _ if interactive && !valid_repo => {
            if prompts::confirm(
                io::stdout(),
                "Repo config is invalid. Create a fresh personal override?",
                "Fresh personal override",
                &[display_path(&paths.personal)],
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
            match choose(
                "Which configuration should runtree use?",
                "Configuration mode",
                &[
                    SelectOption::new(
                        "merge",
                        "Merge (recommended)",
                        "Use the repo config with your personal changes applied.",
                    ),
                    SelectOption::new(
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
            "Starting point",
            &[
                SelectOption::new(
                    "copy",
                    "Copy of the repo config",
                    "Future repository changes won't sync.",
                ),
                SelectOption::new("starter", "Blank starter", "Define your own services."),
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

enum InitAction {
    Done,
    Onboard,
    Bootstrap,
    Write(Destination),
}

struct Destination {
    target: PathBuf,
    mode: Option<ConfigMode>,
    from_repo: bool,
    existing: bool,
    replace: bool,
    agents_only: bool,
    include_agents: bool,
}

impl Destination {
    fn next_action(&self, prefix: &str, dry_run: bool) -> String {
        if !dry_run {
            return if self.agents_only {
                format!("{prefix} status")
            } else {
                format!("{prefix} inspect config --paths")
            };
        }
        let mut cmd = format!("{prefix} init");
        if let Some(mode) = self.mode {
            cmd.push_str(&format!(" --personal --mode {}", mode.name()));
        }
        if self.from_repo {
            cmd.push_str(" --from-repo");
        }
        if self.replace {
            cmd.push_str(" --force");
        }
        if self.agents_only {
            cmd.push_str(" --agents-only");
        } else if self.include_agents {
            cmd.push_str(" --agents");
        }
        format!("{cmd} --json")
    }
}

fn select_destination(
    ctx: &RepoContext,
    commands: &CommandContext,
    args: &InitArgs,
    paths: &ConfigPaths,
    interactive: bool,
) -> RuntreeResult<InitAction> {
    let wt = Path::new(&ctx.current_worktree_path);
    let root = Path::new(&ctx.repo_root);
    let has_repo = paths.repository.is_file();
    let mut personal = args.personal;
    let mut from_repo = args.from_repo;
    let mut agents_only = args.agents_only;
    if interactive && !personal && !args.agents && !args.from_repo {
        let destination = |path: &Path, inherited: bool| {
            let status = if inherited {
                " (inherited)"
            } else if path.is_file() {
                " (exists)"
            } else {
                ""
            };
            format!("{}{status}", display_path(path))
        };
        let answer = choose(
            "Where should runtree create the config?",
            "Configuration",
            &[
                SelectOption::new(
                    "repo",
                    "Repository (recommended)",
                    if has_repo {
                        "Use the existing repo config."
                    } else {
                        "Create runtree.yaml in your repo for version control."
                    },
                )
                .detail(destination(&paths.repository, paths.inherited)),
                SelectOption::new(
                    "personal",
                    "Personal",
                    if has_repo {
                        "Keep your settings outside the repo."
                    } else {
                        "Use runtree without adding runtree.yaml to your repo."
                    },
                )
                .detail(destination(&paths.personal, false)),
            ],
        )?;
        let Some(answer) = answer else {
            return Ok(InitAction::Done);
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
            "Repository config",
            &[
                SelectOption::new(
                    "use",
                    "Use inherited config",
                    "Leave the main checkout unchanged.",
                )
                .detail(display_path(&paths.repository)),
                SelectOption::new(
                    "copy",
                    "Create a branch-local copy",
                    "Copy into this checkout.",
                )
                .detail(display_path(&target)),
            ],
        )?
        .as_deref()
        {
            Some("use") => return Ok(InitAction::Onboard),
            Some(_) => from_repo = true,
            None => return Ok(InitAction::Done),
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
        let selected = paths.select(None);
        let mut context = Vec::new();
        if let Ok(selection) = &selected {
            if personal && let Some(mode) = selection.mode {
                context.push(format!(
                    "Mode: {}. Edit configMode in this file to change it.",
                    mode.name()
                ));
            }
            if personal && !selection.personal_active || !personal && !selection.repository_active {
                context.push("This file is inactive. Onboarding uses the active config.".into());
            }
        }
        let mut onboard = SelectOption::new(
            "onboard",
            "Set up this machine",
            "Copy an onboarding prompt.",
        );
        if !context.is_empty() {
            onboard = onboard.detail(context.join(" "));
        }
        let mut actions = vec![
            onboard,
            SelectOption::new(
                "edit",
                "Update with a coding agent",
                "Copy a prompt for this file.",
            )
            .detail(display_path(&target)),
            SelectOption::new(
                "bootstrap",
                "Bootstrap now",
                "Prepare this checkout and run doctor.",
            ),
        ];
        if !personal && !args.no_agents {
            actions.push(SelectOption::new(
                "agents",
                "Sync agent guides",
                "Use repository YAML only.",
            ));
        }
        actions.push(SelectOption::new(
            "replace",
            "Replace configuration",
            "Start over.",
        ));
        match choose("Choose an action:", "Action", &actions)?.as_deref() {
            Some("onboard") => return Ok(InitAction::Onboard),
            Some("bootstrap") => return Ok(InitAction::Bootstrap),
            Some("agents") => agents_only = true,
            Some("edit") => {
                let mode = if personal { selected?.mode } else { None };
                copy(&commands.prompt(author_prompt(wt, &ctx.repo_name, &target, mode, paths)));
                return Ok(InitAction::Done);
            }
            Some("replace") => {
                replace = prompts::confirm(
                    io::stdout(),
                    "Overwrite this file?",
                    "Overwrite",
                    &[display_path(&target)],
                    false,
                )
                .map_err(prompt_error)?
                    == Some(true);
                if !replace {
                    return Ok(InitAction::Done);
                }
            }
            _ => return Ok(InitAction::Done),
        }
    }
    let mode = if personal {
        let valid = interactive && has_repo && repo_config(wt, root, paths).is_ok();
        let Some((mode, copy)) = personal_choice(args, paths, interactive, valid)? else {
            return Ok(InitAction::Done);
        };
        from_repo = copy;
        Some(mode)
    } else {
        None
    };
    Ok(InitAction::Write(Destination {
        target,
        mode,
        from_repo,
        existing,
        replace,
        agents_only,
        include_agents: agents_only || args.agents,
    }))
}

struct Setup {
    config: RuntreeConfig,
    plan: Option<InitPlan>,
    template: bool,
    active: bool,
    warning: Option<&'static str>,
    planned: Vec<PathBuf>,
}

fn plan_setup(ctx: &RepoContext, paths: &ConfigPaths, dest: &Destination) -> RuntreeResult<Setup> {
    let wt = Path::new(&ctx.current_worktree_path);
    let root = Path::new(&ctx.repo_root);
    let has_repo = paths.repository.is_file();
    let overlay = dest.mode == Some(ConfigMode::Merge) && has_repo;
    let template = !dest.agents_only && !dest.from_repo && !overlay;
    let cfg = if template {
        starter_config(&ctx.repo_name)
    } else {
        repo_config(wt, root, paths)?
    };
    let source = if overlay {
        Template::Overlay
    } else if dest.from_repo {
        Template::Copy(&paths.repository)
    } else {
        Template::Starter(&ctx.repo_name)
    };
    let plan = if dest.agents_only {
        None
    } else {
        Some(InitPlan::new(dest.target.clone(), root, dest.mode, source)?)
    };
    let mut planned = vec![];
    if plan.is_some() {
        planned.push(dest.target.clone());
    }
    if dest.include_agents {
        planned.extend([skill_file_path(wt), agents_md_path(wt)]);
    }
    let active = if let Some(mode) = dest.mode {
        mode != ConfigMode::Fallback || !has_repo
    } else {
        paths
            .select(None)
            .is_ok_and(|s| s.mode != Some(ConfigMode::Override))
    };
    let warning = if !active && !dest.agents_only {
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
    Ok(Setup {
        config: cfg,
        plan,
        template,
        active,
        warning,
        planned,
    })
}

fn write_files(
    ctx: &RepoContext,
    dest: &Destination,
    setup: &Setup,
) -> RuntreeResult<(Vec<PathBuf>, Vec<FileDiffSummary>)> {
    let mut written = vec![];
    let mut changes = vec![];
    if let Some(plan) = &setup.plan {
        plan.write(dest.replace, &ctx.worktrees)?;
        written.push(plan.path.clone());
    }
    if dest.include_agents {
        let docs = write_agent_docs(Path::new(&ctx.current_worktree_path), &setup.config)?;
        if docs.updated_skill {
            written.push(docs.skill_path);
        }
        if docs.updated_agents_md {
            written.push(docs.agents_md_path);
        }
        changes = docs.changes;
    }
    Ok((written, changes))
}

pub(super) async fn run(
    ctx: &RepoContext,
    commands: &CommandContext,
    args: &InitArgs,
    json_flag: bool,
) -> RuntreeResult<ExitCode> {
    let wt = Path::new(&ctx.current_worktree_path);
    let root = Path::new(&ctx.repo_root);
    let json_mode = should_emit_json(json_flag);
    if args.copy_prompt {
        return copy_existing(ctx, commands, json_mode).await;
    }
    if commands.explicit.is_some() {
        return Err(invalid(
            "Use `runtree init` without --config to create project files.",
        ));
    }
    let interactive =
        is_tty_interactive(json_flag) && !args.yes && !args.dry_run && !args.agents_only;
    let paths = ConfigPaths::discover(wt, root)?;
    let dest = match select_destination(ctx, commands, args, &paths, interactive)? {
        InitAction::Done => return Ok(ExitCode::Ok),
        InitAction::Onboard => return copy_existing(ctx, commands, json_mode).await,
        InitAction::Bootstrap => return bootstrap(ctx, None).await,
        InitAction::Write(dest) => dest,
    };
    let setup = plan_setup(ctx, &paths, &dest)?;
    if !json_mode && let Some(message) = setup.warning {
        outln!("Warning: {message}");
    }
    let (written, changes) = if args.dry_run {
        (vec![], vec![])
    } else {
        write_files(ctx, &dest, &setup)?
    };
    let prompt = || {
        commands.prompt(author_prompt(
            wt,
            &ctx.repo_name,
            &dest.target,
            dest.mode,
            &paths,
        ))
    };
    if json_mode {
        let cfg = &setup.config;
        let mut payload = json!({
            "repoRoot": root,
            "worktreePath": wt,
            "path": dest.target,
            "active": setup.active,
            "warning": setup.warning,
            "role": if dest.mode.is_some() { "personal" } else { "repository" },
            "configMode": dest.mode,
            "format": "yaml",
            "includeAgents": dest.include_agents,
            "project": cfg.project,
            "projectSource": if setup.template { ctx.repo_name_source } else { "configuration" },
            "existingConfig": dest.existing.then_some(&dest.target),
            "services": cfg.services.keys().collect::<Vec<_>>(),
            "presets": cfg.presets.keys().collect::<Vec<_>>(),
            "defaultPreset": cfg.default_preset,
            "editableTemplate": setup.template,
            "dryRun": args.dry_run,
            "plannedFiles": setup.planned,
            "writtenFiles": written,
            "changes": changes,
        });
        if setup.template {
            payload["note"] = json!(format!(
                "Replace the example command or use `{} prompt setup`.",
                commands.prefix
            ));
        }
        if !dest.agents_only && !args.dry_run {
            payload["prompt"] = json!(prompt());
        }
        let next = dest.next_action(&commands.prefix, args.dry_run);
        print_json_ok(payload, &[next]);
    } else if args.dry_run {
        for path in setup.planned {
            outln!("Would write {}", path.display());
        }
    } else {
        if interactive && !dest.agents_only {
            outln!(
                "✓  {} {}",
                if dest.existing { "Replaced" } else { "Created" },
                display_path(&dest.target)
            );
        } else if !dest.agents_only {
            outln!(
                "✓ {} {}",
                if dest.existing { "Replaced" } else { "Created" },
                dest.target.display()
            );
        }
        for change in changes {
            outln!("{} ({})", change.path, change.status);
        }
        if interactive && !dest.agents_only {
            match prompts::confirm(
                io::stdout(),
                "Copy setup prompt for your coding agent?",
                "Copy setup prompt",
                &[],
                true,
            )
            .map_err(prompt_error)?
            {
                Some(true) => copy(&prompt()),
                Some(false) => outln!("Edit the config, then run `{} start -i`.", commands.prefix),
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
            io::stdout(),
            "Initialize missing local env file(s) from template(s)?",
            "Initialize local env files",
            &pairs,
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
