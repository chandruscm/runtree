use std::io;
use std::path::{Path, PathBuf};

use clap::Args;
use clap::builder::{PossibleValuesParser, TypedValueParser};
use runtree_core::clipboard::copy_to_clipboard_with_options;
use runtree_core::config::{
    ConfigMode, ConfigPaths, ConfigReport, ConfigSources, LoadedConfig, MachineConfigReport,
    load_config,
};
use runtree_core::prompt::build_setup_prompt;
use runtree_core::scaffolder::{InitPlan, Template, starter_config};
use runtree_core::skill::{FileDiffSummary, GuidePaths, GuidePlan, guide_choices, plan_agent_docs};
use runtree_core::worktrees::{HydrateOptions, find_missing_env_template_pairs, hydrate_worktree};
use runtree_protocol::{
    ConfirmMode, ExitCode, RepoContext, RuntreeConfig, RuntreeError, RuntreeResult,
};
use runtree_tui::menu::symbol;
use serde_json::json;

use crate::doctor::handle_doctor_cmd;
use crate::is_tty_interactive;
use crate::output::{outln, print_json_ok, should_emit_json};
use crate::prompt_cmd::{CommandContext, build_onboard_prompt};
use crate::prompts::{self, SelectOption};

fn mode_parser() -> impl TypedValueParser<Value = ConfigMode> {
    PossibleValuesParser::new(ConfigMode::ALL.map(ConfigMode::name)).try_map(ConfigMode::try_from)
}

#[derive(Args, Debug, Default)]
pub(super) struct InitArgs {
    /// Keep your personal runtree.local.yaml outside the repo
    #[arg(long, conflicts_with_all=["agents","agents_only"])]
    personal: bool,
    /// How personal settings apply (default: merge if the project has settings, fallback otherwise)
    #[arg(long, requires = "personal", value_parser = mode_parser())]
    mode: Option<ConfigMode>,
    /// Copy the project's runtree.yaml into your personal file or this linked worktree
    #[arg(long, conflicts_with = "agents_only")]
    from_repo: bool,
    /// Overwrite the selected file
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
    /// Choose between detected guide locations (for example, .claude or .agents)
    #[arg(long, conflicts_with_all=["no_agents","personal","copy_prompt"])]
    agent_dir: Option<String>,
    /// Preview planned files without writing
    #[arg(long)]
    dry_run: bool,
    /// Copy a prompt to set up or run this project without writing files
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

fn format_idle_timeout(secs: u64) -> String {
    if secs > 0 && secs.is_multiple_of(3600) {
        format!("{}h", secs / 3600)
    } else if secs > 0 && secs.is_multiple_of(60) {
        format!("{}m", secs / 60)
    } else {
        format!("{secs}s")
    }
}

fn is_machine_config_diagnostic(
    machine: &MachineConfigReport,
    diagnostic: Option<&RuntreeError>,
) -> bool {
    let Some(err) = diagnostic else {
        return false;
    };
    if !machine.active_paths.is_empty() {
        return false;
    }
    if err.code == "INSECURE_PATH" {
        return true;
    }
    if !matches!(
        err.code.as_str(),
        "CONFIG_PARSE_ERROR" | "CONFIG_INVALID" | "CONFIG_READ_ERROR"
    ) {
        return false;
    }
    let sys_str = machine.system_path.to_string_lossy();
    let sys_parent = machine
        .system_path
        .parent()
        .map(|p| p.to_string_lossy().into_owned());
    let user_str = machine
        .user_path
        .as_ref()
        .map(|p| p.to_string_lossy().into_owned());
    let user_parent = machine
        .user_path
        .as_ref()
        .and_then(|p| p.parent())
        .map(|p| p.to_string_lossy().into_owned());

    if let Some(path_str) = err
        .details
        .as_ref()
        .and_then(|d| d.get("path"))
        .and_then(|v| v.as_str())
        && (path_str == sys_str
            || sys_parent.as_deref() == Some(path_str)
            || user_str.as_deref() == Some(path_str)
            || user_parent.as_deref() == Some(path_str))
    {
        return true;
    }
    err.message.contains(sys_str.as_ref())
        || user_str.as_deref().is_some_and(|u| err.message.contains(u))
        || err.message.contains("machine config")
}

fn print_machine_paths(machine: &MachineConfigReport, diagnostic: Option<&RuntreeError>) {
    let status_for = |path: &Path| {
        if machine.active_paths.iter().any(|p| p == path) {
            "active"
        } else if let Ok(meta) = std::fs::symlink_metadata(path) {
            if meta.file_type().is_symlink() {
                "symlink"
            } else {
                "inactive"
            }
        } else {
            "not created"
        }
    };
    outln!(
        "Machine (system): {} ({})",
        machine.system_path.display(),
        status_for(&machine.system_path)
    );
    if let Some(ref user_path) = machine.user_path {
        outln!(
            "Machine (user): {} ({})",
            user_path.display(),
            status_for(user_path)
        );
    }

    if is_machine_config_diagnostic(machine, diagnostic) {
        outln!("Machine boundaries: (unavailable — see error below)");
        return;
    }

    let confirm_mode_str = match machine.confirm_mode {
        ConfirmMode::AllowYes => "allow-yes",
        ConfirmMode::TtyOnly => "tty-only",
        ConfirmMode::DenyAll => "deny-all",
    };
    let mut boundaries = Vec::new();
    if let Some(ref src) = machine.confirm_mode_source {
        boundaries.push(format!("policy.confirmMode={confirm_mode_str} ({src})"));
    } else {
        boundaries.push(format!("policy.confirmMode={confirm_mode_str}"));
    }
    if let Some(max_runs) = machine.max_active_runs {
        boundaries.push(format!("limits.maxActiveRuns={max_runs}"));
    }
    if let Some(idle_secs) = machine.idle_timeout_secs {
        boundaries.push(format!(
            "limits.idleTimeout={}",
            format_idle_timeout(idle_secs)
        ));
    }
    if !machine.allow_external_reuse || !machine.active_paths.is_empty() {
        boundaries.push(format!(
            "runtime.allowExternalReuse={}",
            machine.allow_external_reuse
        ));
    }
    if let Some(ref base_dir) = machine.worktree_base_dir {
        boundaries.push(format!("worktree.baseDir={base_dir}"));
    }
    outln!("Machine boundaries: {}", boundaries.join(", "));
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
        print_machine_paths(&report.machine, report.diagnostic.as_ref());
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
        "No runtree configuration files exist yet.".into()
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

fn filename(path: &Path) -> &str {
    path.file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("runtree.yaml")
}

fn project_file(paths: &ConfigPaths) -> String {
    let owner = if paths.inherited {
        "the main checkout's"
    } else {
        "this project's"
    };
    format!("{owner} {}", filename(&paths.repository))
}

fn agent_prompt(ctx: &RepoContext, target: &Path) -> String {
    format!(
        "Help me run this project locally or update its runtree settings. Work in `{}`. \
         Check `runtree inspect config --paths` first. If my goal is unclear, ask what I want to do.\n\n\
         To run the project, follow `runtree prompt onboard` using the active settings. \
         Leave the configuration files intact. Ask before starting services or creating missing environment files.\n\n\
         If I explicitly request changes, edit only `{}`. Preserve its header, personal mode if present, \
         and unrelated settings. Consult `runtree docs --section authoring`. Keep secrets out of YAML and leave .env files intact. \
         Validate with `runtree inspect config`; check merged settings together and use `--config` to check an inactive file separately. \
         Report changes and distinguish checks from live runs.",
        ctx.current_worktree_path,
        target.display()
    )
}

fn setup_hint(ctx: &RepoContext, loaded: &LoadedConfig) -> String {
    let wt = &ctx.current_worktree;
    if !wt.is_main {
        let preview = hydrate_worktree(
            ctx,
            &loaded.config,
            Some(&loaded.config_path),
            wt,
            &HydrateOptions {
                dry_run: true,
                ..Default::default()
            },
        );
        let Ok(plan) = preview else {
            return "Check this worktree for setup issues.".into();
        };
        if !plan.would_copy.is_empty()
            || !plan.would_clone.is_empty()
            || !plan.would_symlink.is_empty()
        {
            return "Bring over required files from the main checkout and check whether the project is ready to run.".into();
        }
    }
    let pairs = find_missing_env_template_pairs(&loaded.config, Path::new(&wt.path));
    match pairs.len() {
        0 => "Check this project for setup issues.".into(),
        1 => format!(
            "Create {} from an example and check for setup issues.",
            pairs.keys().next().unwrap()
        ),
        _ => "Create missing environment files from examples and check for setup issues.".into(),
    }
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
    flow: &mut prompts::Flow,
    title: &str,
    summary: &str,
    choices: &[SelectOption<'_>],
) -> RuntreeResult<Option<String>> {
    flow.select(title, summary, choices, true)
        .map_err(prompt_error)
}

fn copy(prompt: &str) {
    if copy_to_clipboard_with_options(prompt, true).is_ok() {
        outln!(
            "{} Prompt copied. Paste it into your coding agent.",
            symbol("✓", "[ok]")
        );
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
        let tool = copy_to_clipboard_with_options(&prompt, false).ok();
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
    flow: &mut prompts::Flow,
    args: &InitArgs,
    paths: &ConfigPaths,
    interactive: bool,
    valid_repo: bool,
) -> RuntreeResult<Option<(ConfigMode, bool)>> {
    let has_repo = paths.repository.is_file();
    let project = project_file(paths);
    let personal = filename(&paths.personal);
    let mode = match args.mode {
        Some(mode) => mode,
        _ if args.from_repo => ConfigMode::Override,
        _ if !has_repo => ConfigMode::Fallback,
        _ if interactive && !valid_repo => {
            if flow
                .confirm(
                    &format!("Can't load {project}. Use a new personal {personal} instead?"),
                    "Use personal settings",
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
                flow,
                "How should runtree use your personal settings?",
                "Personal settings",
                &[
                    SelectOption::new(
                        "merge",
                        "Merge (recommended)",
                        format!("Keep using {project} with your personal changes applied.")
                            .as_str(),
                    ),
                    SelectOption::new(
                        "override",
                        "Override",
                        format!("Use only your personal {personal}.").as_str(),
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
            flow,
            "What would you like to start with?",
            "Starting point",
            &[
                SelectOption::new(
                    "copy",
                    &format!("Copy of {project}"),
                    "Start with the project's current runtree configuration. Future changes won't affect your copy.",
                ).detail(display_path(&paths.repository)),
                SelectOption::new("starter", "Blank starter", "Define your own services from scratch."),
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
    Agent(PathBuf),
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
    guides: Option<GuidePaths>,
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
        } else if self.guides.is_some() {
            cmd.push_str(" --agents");
        }
        if let Some(paths) = &self.guides {
            cmd.push_str(&format!(" --agent-dir {}", paths.directory));
        }
        format!("{cmd} --json")
    }
}

fn select_destination(
    flow: &mut prompts::Flow,
    ctx: &RepoContext,
    args: &InitArgs,
    paths: &ConfigPaths,
    interactive: bool,
    guide_options: &[GuidePaths],
    ask_guides: bool,
) -> RuntreeResult<InitAction> {
    let wt = Path::new(&ctx.current_worktree_path);
    let root = Path::new(&ctx.repo_root);
    let has_repo = paths.repository.is_file();
    let project = project_file(paths);
    let has_personal = paths.personal.is_file();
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
        let repo_hint = format!("Manage {project}.");
        let personal_hint = format!("Manage your personal {}.", filename(&paths.personal));
        let answer = choose(
            flow,
            if has_repo || has_personal {
                "Which file would you like to manage?"
            } else {
                "Where should runtree save your settings?"
            },
            "Configuration",
            &[
                SelectOption::new(
                    "repo",
                    "Repository (recommended)",
                    if has_repo {
                        repo_hint.as_str()
                    } else {
                        "Create runtree.yaml in your repo for version control."
                    },
                )
                .detail(destination(&paths.repository, paths.inherited)),
                SelectOption::new(
                    "personal",
                    "Personal",
                    if has_personal {
                        personal_hint.as_str()
                    } else if has_repo {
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
    let mut target = if personal {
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
        let inactive = paths.select(None).is_ok_and(|s| !s.repository_active);
        let title = if inactive {
            format!(
                "Your personal {} overrides {project}.",
                filename(&paths.personal)
            )
        } else {
            format!("This worktree uses {project}.")
        };
        let use_hint = if args.agents {
            format!("Update agent guides using {project}.")
        } else {
            "Copy a prompt to help you run this project locally.".into()
        };
        match choose(
            flow,
            &title,
            "Repository file",
            &[
                SelectOption::new(
                    "use",
                    if inactive && !args.agents {
                        "Keep using your personal settings"
                    } else {
                        "Keep using the main checkout's file"
                    },
                    use_hint.as_str(),
                )
                .detail(display_path(if inactive && !args.agents {
                    &paths.personal
                } else {
                    &paths.repository
                })),
                SelectOption::new(
                    "copy",
                    "Create a copy in this worktree",
                    "Customize this worktree's runtree.yaml without changing the main checkout.",
                )
                .detail(display_path(&target)),
            ],
        )?
        .as_deref()
        {
            Some("use") if args.agents => {
                agents_only = true;
                target = paths.repository.clone();
            }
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
                format!("{} already exists.", target.display()),
                ExitCode::Conflict,
            )
            .with_detail("existingConfig", json!(target))
            .with_hint(format!(
                "Use `runtree prompt onboard` to run the project, or --force to replace {}.",
                filename(&target)
            )));
        }
        let name = filename(&target);
        let file = if personal {
            format!("your personal {name}")
        } else if !ctx.current_worktree.is_main {
            format!("this worktree's {name}")
        } else {
            project.clone()
        };
        let inspection = ConfigPaths::inspect(wt, root, None)?;
        let agent_hint = if inspection.loaded.is_ok() {
            format!("Copy a prompt to help you run this project locally or update {file}.")
        } else {
            format!("Copy a prompt to check for setup issues or update {file}.")
        };
        let mut agent = SelectOption::new("agent", "Use a coding agent", agent_hint.as_str())
            .detail(display_path(&target));
        if let Ok(loaded) = &inspection.loaded {
            if personal && !loaded.selection.personal_active {
                agent = agent.detail(format!("This project currently uses only {project}."));
            } else if !personal && !loaded.selection.repository_active {
                agent = agent.detail(format!(
                    "This project currently uses only your personal {}.",
                    filename(&paths.personal)
                ));
            }
        }
        let mut actions = vec![agent];
        let hint;
        if let Ok(loaded) = &inspection.loaded {
            hint = setup_hint(ctx, loaded);
            actions.push(SelectOption::new(
                "bootstrap",
                "Set up this worktree",
                hint.as_str(),
            ));
        }
        if !personal && !args.no_agents && repo_config(wt, root, paths).is_ok() {
            let mut action = SelectOption::new(
                "agents",
                "Update agent guides",
                "Teach coding agents how to use runtree in this project.",
            );
            if let [paths] = guide_options {
                action = action
                    .detail(display_path(&paths.instructions))
                    .detail(display_path(&paths.skill));
            } else {
                action = action.detail("Choose where to save the guides next.".into());
            }
            actions.push(action);
        }
        let label = format!("Replace {name}");
        let replace_hint = if personal && has_repo {
            format!("Overwrite the existing {name} with new personal settings.")
        } else {
            format!("Overwrite the existing {name} with a starter template.")
        };
        actions.push(
            SelectOption::new("replace", &label, replace_hint.as_str())
                .detail(display_path(&target)),
        );
        match choose(flow, "What would you like to do?", "Action", &actions)?.as_deref() {
            Some("agent") => return Ok(InitAction::Agent(target)),
            Some("bootstrap") => return Ok(InitAction::Bootstrap),
            Some("agents") => agents_only = true,
            Some("replace") => {
                replace = flow
                    .confirm(
                        &format!("Overwrite {file}?"),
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
        let Some((mode, copy)) = personal_choice(flow, args, paths, interactive, valid)? else {
            return Ok(InitAction::Done);
        };
        from_repo = copy;
        Some(mode)
    } else {
        None
    };
    let guides = if agents_only || args.agents {
        let directory = if ask_guides && guide_options.len() > 1 && args.agent_dir.is_none() {
            let options = guide_options
                .iter()
                .map(|paths| {
                    SelectOption::new(paths.directory, paths.directory, None)
                        .detail(display_path(&paths.instructions))
                        .detail(display_path(&paths.skill))
                })
                .collect::<Vec<_>>();
            let Some(answer) = choose(
                flow,
                "Where should runtree save the agent guides?",
                "Agent guides",
                &options,
            )?
            else {
                return Ok(InitAction::Done);
            };
            answer
        } else {
            args.agent_dir
                .clone()
                .unwrap_or_else(|| guide_options[0].directory.into())
        };
        let paths = guide_options
            .iter()
            .find(|paths| paths.directory == directory)
            .ok_or_else(|| {
                invalid(&format!(
                    "Choose a detected --agent-dir: {}.",
                    guide_options
                        .iter()
                        .map(|p| p.directory)
                        .collect::<Vec<_>>()
                        .join(", ")
                ))
            })?;
        Some(paths.clone())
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
        guides,
    }))
}

struct Setup {
    config: RuntreeConfig,
    plan: Option<InitPlan>,
    guides: Option<GuidePlan>,
    template: bool,
    active: bool,
    warning: Option<String>,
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
    let guides = if let Some(paths) = &dest.guides {
        planned.extend([paths.skill.clone(), paths.instructions.clone()]);
        Some(plan_agent_docs(wt, paths, &cfg)?)
    } else {
        None
    };
    let active = if let Some(mode) = dest.mode {
        mode != ConfigMode::Fallback || !has_repo
    } else {
        paths
            .select(None)
            .is_ok_and(|s| s.mode != Some(ConfigMode::Override))
    };
    let warning = if !active && !dest.agents_only {
        Some(format!(
            "runtree won't use {} with your current settings. Run `runtree inspect config --paths` to see which files it uses.",
            filename(&dest.target)
        ))
    } else {
        None
    };
    Ok(Setup {
        config: cfg,
        plan,
        guides,
        template,
        active,
        warning,
        planned,
    })
}

fn write_files(
    ctx: &RepoContext,
    dest: &Destination,
    setup: &mut Setup,
) -> RuntreeResult<(Vec<PathBuf>, Vec<FileDiffSummary>)> {
    let mut written = vec![];
    let mut changes = vec![];
    if let Some(plan) = &setup.plan {
        plan.write(dest.replace, &ctx.worktrees)?;
        written.push(plan.path.clone());
    }
    if let Some(guides) = setup.guides.take() {
        let docs = guides.write()?;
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
    if args.agent_dir.is_some() && !(args.agents || args.agents_only) {
        return Err(invalid("Use --agent-dir with --agents or --agents-only."));
    }
    let ask_guides = is_tty_interactive(json_flag) && !args.yes && !args.dry_run;
    let interactive = ask_guides && !args.agents_only;
    let paths = ConfigPaths::discover(wt, root)?;
    let options = guide_choices(wt);
    let mut flow = prompts::Flow::default();
    let (dest, copy_prompt) = loop {
        match select_destination(
            &mut flow,
            ctx,
            args,
            &paths,
            interactive,
            &options,
            ask_guides,
        )? {
            InitAction::Done if flow.retry() => continue,
            InitAction::Done => {
                flow.finish().map_err(prompt_error)?;
                return Ok(ExitCode::Ok);
            }
            InitAction::Agent(target) => {
                flow.finish().map_err(prompt_error)?;
                copy(&commands.prompt(agent_prompt(ctx, &target)));
                return Ok(ExitCode::Ok);
            }
            InitAction::Onboard => {
                flow.finish().map_err(prompt_error)?;
                return copy_existing(ctx, commands, json_mode).await;
            }
            InitAction::Bootstrap => {
                let loaded = load_config(wt, root, None)?;
                let Some(from_example) = ask_examples(&mut flow, &loaded, wt)? else {
                    if flow.retry() {
                        continue;
                    }
                    return Ok(ExitCode::Ok);
                };
                flow.finish().map_err(prompt_error)?;
                return bootstrap(ctx, commands, loaded, from_example).await;
            }
            InitAction::Write(dest) => {
                let copy_prompt = if interactive && !dest.agents_only {
                    let mut context = vec![
                        if dest.existing {
                            "Both Yes and No replace this file:".to_owned()
                        } else {
                            "Both Yes and No create this file:".to_owned()
                        },
                        display_path(&dest.target),
                    ];
                    if let Some(paths) = &dest.guides {
                        context.extend([
                            "Both also update the agent guides:".into(),
                            display_path(&paths.instructions),
                            display_path(&paths.skill),
                        ]);
                    }
                    let Some(answer) = flow
                        .confirm(
                            "Copy a prompt to help your coding agent finish setup?",
                            "Copy setup prompt",
                            &context,
                            true,
                        )
                        .map_err(prompt_error)?
                    else {
                        if flow.retry() {
                            continue;
                        }
                        return Ok(ExitCode::Ok);
                    };
                    answer
                } else {
                    false
                };
                break (dest, copy_prompt);
            }
        }
    };
    flow.finish().map_err(prompt_error)?;
    // Read guide contents and check destinations after the last prompt.
    let mut setup = plan_setup(ctx, &paths, &dest)?;
    if !json_mode && let Some(message) = &setup.warning {
        outln!("Warning: {message}");
    }
    let (written, changes) = if args.dry_run {
        (vec![], vec![])
    } else {
        write_files(ctx, &dest, &mut setup)?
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
            "includeAgents": dest.guides.is_some(),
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
                "{}  {} {}",
                symbol("✓", "[ok]"),
                if dest.existing { "Replaced" } else { "Created" },
                display_path(&dest.target)
            );
        } else if !dest.agents_only {
            outln!(
                "{} {} {}",
                symbol("✓", "[ok]"),
                if dest.existing { "Replaced" } else { "Created" },
                dest.target.display()
            );
        }
        for change in changes {
            outln!("{} ({})", change.path, change.status);
        }
        if interactive && !dest.agents_only {
            match copy_prompt {
                true => copy(&prompt()),
                false if setup.active => outln!(
                    "Edit {}, then run `{} start -i`.",
                    filename(&dest.target),
                    commands.prefix
                ),
                false => outln!(
                    "Check which files runtree uses with `{} inspect config --paths`.",
                    commands.prefix
                ),
            }
        }
    }
    Ok(ExitCode::Ok)
}

fn ask_examples(
    flow: &mut prompts::Flow,
    loaded: &LoadedConfig,
    wt_path: &Path,
) -> RuntreeResult<Option<bool>> {
    let missing_tpls = find_missing_env_template_pairs(&loaded.config, wt_path);
    if !missing_tpls.is_empty() {
        let pairs: Vec<String> = missing_tpls
            .iter()
            .map(|(dst, tpl)| format!("{dst} {} {tpl}", symbol("←", "<-")))
            .collect();
        let question =
            if let Some((dst, tpl)) = missing_tpls.first_key_value().filter(|_| pairs.len() == 1) {
                format!("Create {dst} from {tpl}?")
            } else {
                "Create these missing environment files from examples?".into()
            };
        flow.confirm(
            &question,
            "Create environment files",
            if pairs.len() == 1 { &[] } else { &pairs },
            true,
        )
        .map_err(prompt_error)
    } else {
        Ok(Some(false))
    }
}

async fn bootstrap(
    ctx: &RepoContext,
    commands: &CommandContext,
    loaded: LoadedConfig,
    init_from_example: bool,
) -> RuntreeResult<ExitCode> {
    let prefix = &commands.prefix;
    let ctx_c = ctx.clone();
    let cfg_c = loaded.config.clone();
    let cfg_path_c = loaded.config_path.clone();
    let wt_c = ctx.current_worktree.clone();
    let res = tokio::task::spawn_blocking(move || {
        hydrate_worktree(
            &ctx_c,
            &cfg_c,
            Some(&cfg_path_c),
            &wt_c,
            &HydrateOptions {
                force: false,
                only: None,
                dry_run: false,
                progress: crate::output::stderr_progress_sink(true),
                allow_main: true,
                from_example: init_from_example,
            },
        )
    })
    .await
    .map_err(|e| {
        RuntreeError::new(
            "WORKTREE_SETUP_ERROR",
            format!("Worktree setup task failed: {e}"),
            ExitCode::GeneralError,
        )
    })??;
    for warning in &res.warnings {
        outln!("Warning: {warning}");
    }
    if !res.missing_sources.is_empty() {
        outln!(
            "Missing in the main checkout: {}",
            res.missing_sources.join(", ")
        );
    }
    if !res.initialized_from_example.is_empty() {
        outln!(
            "{} Created from examples: {}",
            symbol("✓", "[ok]"),
            res.initialized_from_example.join(", ")
        );
    }
    outln!();
    let result = handle_doctor_cmd(
        ctx,
        commands,
        &ctx.current_worktree,
        None,
        loaded.config.default_preset.is_some(),
        true,
        false,
    )
    .await?;
    if !res.initialized_from_example.is_empty() {
        outln!("Review the values in the new environment files before starting services.");
    }
    if result == ExitCode::Ok {
        outln!("Choose services with `{prefix} start -i`.");
    } else {
        let services = if loaded.config.default_preset.is_some() {
            " --services"
        } else {
            ""
        };
        outln!("Resolve the issues above, then run `{prefix} doctor{services}` again.");
    }
    Ok(ExitCode::Ok)
}
