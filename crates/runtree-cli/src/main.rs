mod attach_raw;
mod ci;
mod cli_args;
mod daemon_cmd;
mod docs;
mod doctor;
mod exec;
mod init;
mod inspect;
mod lifecycle;
mod logs;
mod observe;
mod output;
mod prompt_cmd;
mod prompts;
mod remote_logs;
mod status;
mod target;
mod traffic;
mod worktree;

use std::collections::BTreeMap;
use std::io::{self, IsTerminal};
use std::path::{Path, PathBuf};
use std::process::ExitCode as StdExitCode;

use clap_complete::generate;
use runtree_core::config::{ConfigPaths, find_config_file};
use runtree_core::worktrees::{discover_repo_context, resolve_worktree};
use runtree_daemon::client::DaemonClient;
use runtree_daemon::orchestrator::resolve_env_commands_for_config;
use runtree_daemon::server::run_daemon_server;
use runtree_protocol::{
    ExitCode, RepoContext, ResolvedDeployment, RuntreeConfig, RuntreeError, RuntreeResult,
    WorktreeInfo,
};
use runtree_tui::{TuiLaunchOptions, run_tui};

pub(crate) use crate::cli_args::{Cli, Commands};
use crate::cli_args::{VERSION, parse_timeout_ms};
use crate::daemon_cmd::handle_daemon_cmd;
use crate::doctor::handle_doctor_cmd;
use crate::exec::handle_exec_cmd;
use crate::output::{print_error, should_emit_json};
use crate::prompt_cmd::{CommandContext, handle_prompt_cmd};
pub(crate) use crate::status::find_target_pane_id;
use crate::status::handle_status_cmd;
use crate::worktree::handle_wt_cmd;

pub(crate) struct RunContext<'a> {
    pub cwd: &'a Path,
    pub ctx: &'a RepoContext,
    pub wt: &'a WorktreeInfo,
    pub wt_path: &'a Path,
    pub repo_root: &'a Path,
    pub g_wt: Option<&'a str>,
    pub g_env: Option<&'a str>,
    pub g_id: Option<&'a str>,
    pub g_json: bool,
    pub g_quiet: bool,
    pub g_cfg: Option<&'a Path>,
    pub state_dir: Option<&'a Path>,
    pub select: Vec<String>,
}

impl RunContext<'_> {
    pub(crate) fn commands(&self) -> CommandContext {
        CommandContext::new(
            self.cwd,
            self.g_wt.map(|_| self.wt_path),
            self.state_dir,
            self.g_cfg,
        )
    }
}

fn main() -> StdExitCode {
    let cli = Cli::parse_command();
    if cli.json && cli.text {
        let err = RuntreeError::new(
            "INVALID_ARGS",
            "Cannot combine `--json` and `--text`",
            ExitCode::InvalidArgs,
        )
        .with_hint(
            "Pass either `--json` for structured output or `--text` for human-readable output.",
        );
        return StdExitCode::from((print_error(&err, false) & 0xff) as u8);
    }
    let json_flag = cli.json;
    output::set_force_text(cli.text);

    let is_ephemeral_cmd = matches!(
        cli.command,
        Some(
            Commands::Ci { .. }
                | Commands::Start {
                    ephemeral: true,
                    ..
                }
        )
    );
    if is_ephemeral_cmd && cli.state_dir.is_some() {
        let err = RuntreeError::new(
            "INVALID_ARGS",
            "Ephemeral runs manage an isolated temporary state directory; omit `--state-dir`.",
            ExitCode::InvalidArgs,
        )
        .with_hint(
            "Remove `--state-dir` when running `runtree ci` or `runtree start --ephemeral`.",
        );
        return StdExitCode::from((print_error(&err, should_emit_json(json_flag)) & 0xff) as u8);
    }
    let ephemeral_state_dir = if is_ephemeral_cmd {
        match ci::EphemeralStateDir::create() {
            Ok(dir) => {
                // SAFETY: runs synchronously on the main thread before Tokio spawns any worker threads.
                unsafe {
                    std::env::set_var("RUNTREE_HOME", dir.path());
                    std::env::remove_var("RUNTREE_DAEMON_SOCKET");
                }
                Some(dir)
            }
            Err(err) => {
                return StdExitCode::from(
                    (print_error(&err, should_emit_json(json_flag)) & 0xff) as u8,
                );
            }
        }
    } else {
        if let Some(ref dir) = cli.state_dir {
            // SAFETY: runs synchronously on the main thread before Tokio spawns any worker threads.
            unsafe {
                std::env::set_var("RUNTREE_HOME", dir);
            }
        }
        None
    };

    // Static musl Linux builds default pthread stacks to 128 KiB; give Tokio workers 2 MiB stacks.
    let rt = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_stack_size(2 * 1024 * 1024)
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            let err = RuntreeError::new(
                "RUNTIME_INIT_ERROR",
                format!("Failed to initialize async runtime: {e}"),
                ExitCode::GeneralError,
            )
            .with_hint("Check available system thread limits and retry.");
            return StdExitCode::from(
                (print_error(&err, should_emit_json(json_flag)) & 0xff) as u8,
            );
        }
    };
    let code = rt.block_on(async move {
        match Box::pin(run_cli(cli, ephemeral_state_dir)).await {
            Ok(exit_code) => exit_code,
            Err(err) => print_error(&err, should_emit_json(json_flag)),
        }
    });

    StdExitCode::from((code & 0xff) as u8)
}

pub(crate) fn is_tty_interactive(json_flag: bool) -> bool {
    io::stdin().is_terminal() && io::stdout().is_terminal() && !should_emit_json(json_flag)
}

pub(crate) async fn eval_env_commands_cli(
    config: &RuntreeConfig,
    repo_root: &str,
    wt: &WorktreeInfo,
    env: &str,
    refresh: bool,
    allow_missing: bool,
) -> RuntreeResult<(BTreeMap<String, BTreeMap<String, String>>, Vec<String>)> {
    let mut daemon_opt = DaemonClient::try_connect().await.ok().flatten();
    resolve_env_commands_for_config(
        config,
        repo_root,
        wt,
        env,
        refresh,
        allow_missing,
        daemon_opt.as_mut(),
    )
    .await
}

pub(crate) fn pick_service_interactively(
    resolved: &ResolvedDeployment,
    prompt_msg: &str,
    explicit: Option<&str>,
    json_flag: bool,
) -> RuntreeResult<Option<String>> {
    if let Some(id) = explicit {
        return Ok(Some(id.to_string()));
    }
    if resolved.services.len() == 1 {
        return Ok(Some(resolved.services[0].id.clone()));
    }
    if is_tty_interactive(json_flag) && !resolved.services.is_empty() {
        let hints: Vec<String> = resolved
            .services
            .iter()
            .map(|s| {
                s.route
                    .as_ref()
                    .map(|r| r.url.clone())
                    .unwrap_or_else(|| resolved.sensitive.redact(&s.command))
            })
            .collect();
        let options: Vec<prompts::SelectOption<'_>> = resolved
            .services
            .iter()
            .zip(hints.iter())
            .map(|(s, h)| prompts::SelectOption::new(&s.id, &s.id, h.as_str()))
            .collect();
        return prompts::select(prompt_msg, &options)
            .map_err(|e| RuntreeError::new("PROMPT_ERROR", e.to_string(), ExitCode::GeneralError));
    }
    Ok(resolved.services.first().map(|s| s.id.clone()))
}

pub(crate) fn selector_arg(value: &str) -> String {
    if value.contains('=') {
        format!("--select {value}")
    } else {
        format!("-p {value}")
    }
}

fn extract_ephemeral_selectors(
    selectors: &cli_args::Selectors,
    positional: Vec<String>,
    command_label: &str,
) -> RuntreeResult<(Option<String>, Vec<String>)> {
    if !selectors.id.is_empty() {
        return Err(RuntreeError::new(
            "INVALID_ARGS",
            format!(
                "`{command_label}` starts a fresh ephemeral run and cannot be combined with `--id`."
            ),
            ExitCode::InvalidArgs,
        )
        .with_hint(
            "Specify a `--preset` or explicit `service=environment` pairs instead of `--id`.",
        ));
    }
    if selectors.preset.len() > 1 {
        return Err(RuntreeError::new(
            "SELECTION_CONFLICT",
            "Specify a single preset",
            ExitCode::InvalidArgs,
        ));
    }
    let preset = selectors.preset.first().cloned();
    let mut explicit = positional;
    explicit.extend(selectors.select.iter().cloned());
    if let Some(ref p) = preset {
        if !runtree_protocol::is_valid_identifier(p) {
            return Err(RuntreeError::new(
                "INVALID_PRESET",
                "Expected a preset name after --preset",
                ExitCode::InvalidArgs,
            ));
        }
        if !explicit.is_empty() {
            return Err(RuntreeError::new(
                "SELECTION_CONFLICT",
                "A preset cannot be combined with individual selections",
                ExitCode::InvalidArgs,
            )
            .with_hint(format!(
                "Pass either `-p {p}` or explicit `service=environment` pairs."
            )));
        }
    }
    Ok((preset, explicit))
}

fn validate_common_ci_args(ci: &cli_args::CommonCiArgs) -> RuntreeResult<()> {
    if ci.diagnostics_on.is_some() && ci.diagnostics_dir.is_none() {
        return Err(RuntreeError::new(
            "INVALID_ARGS",
            "`--diagnostics-on` requires `--diagnostics-dir <PATH>`.",
            ExitCode::InvalidArgs,
        )
        .with_hint("Pass `--diagnostics-dir <PATH>` alongside `--diagnostics-on`."));
    }
    Ok(())
}

async fn run_cli(
    mut cli: Cli,
    ephemeral_state_dir: Option<ci::EphemeralStateDir>,
) -> RuntreeResult<i32> {
    if let Some(Commands::Ci {
        selections,
        compact,
        no_verify,
        no_setup,
        no_tls,
        yes,
        proxy,
        env_passthrough,
        non_interactive: _,
        ci,
        command,
    }) = cli.command
    {
        let state_dir = ephemeral_state_dir.ok_or_else(|| {
            RuntreeError::new(
                "EPHEMERAL_STATE_DIR_FAILED",
                "Missing ephemeral state directory",
                ExitCode::GeneralError,
            )
        })?;
        validate_common_ci_args(&ci)?;
        let (preset, explicit_selections) =
            extract_ephemeral_selectors(&cli.selectors, selections, "runtree ci")?;
        let timeout_ms = match ci.timeout.as_deref() {
            Some(raw) => parse_timeout_ms(raw, "--timeout")?,
            None => ci::DEFAULT_CI_TIMEOUT_MS,
        };
        let shutdown_timeout_ms = match ci.shutdown_timeout.as_deref() {
            Some(raw) => parse_timeout_ms(raw, "--shutdown-timeout")?,
            None => ci::DEFAULT_SHUTDOWN_TIMEOUT_MS,
        };
        let opts = ci::EphemeralCiOptions {
            config_path: cli.config,
            worktree: cli.worktree,
            preset,
            explicit_selections,
            service: ci.service,
            command,
            timeout_ms,
            shutdown_timeout_ms,
            no_verify,
            no_setup,
            no_tls,
            no_external_reuse: true,
            yes,
            non_interactive: true,
            json_mode: cli.json,
            compact,
            quiet: cli.quiet,
            junit_path: ci.junit,
            summary_markdown_path: ci.summary_markdown,
            diagnostics_dir: ci.diagnostics_dir,
            diagnostics_on: ci.diagnostics_on.map(Into::into).unwrap_or_default(),
            passthrough_env: env_passthrough,
            proxy,
        };
        return ci::run_ephemeral_ci(opts, state_dir).await;
    }

    if let Some(Commands::Start {
        ephemeral: true,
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
        exec,
        non_interactive,
        ci,
        exec_cmd,
    }) = cli.command
    {
        let state_dir = ephemeral_state_dir.ok_or_else(|| {
            RuntreeError::new(
                "EPHEMERAL_STATE_DIR_FAILED",
                "Missing ephemeral state directory",
                ExitCode::GeneralError,
            )
        })?;
        validate_common_ci_args(&ci)?;
        if interactive
            || dry_run
            || configured
            || allow_missing_env
            || foreground
            || save_preset.is_some()
            || no_wait
            || no_tasks
            || refresh_env
        {
            return Err(RuntreeError::new(
                "INVALID_ARGS",
                "`--ephemeral` cannot be combined with `--interactive`, `--dry-run`, `--configured`, `--allow-missing-env`, `--foreground`, `--save-preset`, `--no-wait`, `--no-tasks`, or `--refresh-env`.",
                ExitCode::InvalidArgs,
            )
            .with_hint(
                "Run `runtree start -p <preset> --ephemeral --exec -- <cmd>` or `runtree ci -p <preset> -- <cmd>`.",
            ));
        }
        if exec && exec_cmd.is_empty() {
            return Err(RuntreeError::new(
                "INVALID_ARGS",
                "`--exec` requires a command after `--` (or omit `--exec` for verify-only ephemeral mode).",
                ExitCode::InvalidArgs,
            )
            .with_hint(
                "Pass a command after `--`, e.g. `runtree start -p local --ephemeral --exec -- ./test.sh`.",
            ));
        }
        if !exec && !exec_cmd.is_empty() {
            return Err(RuntreeError::new(
                "INVALID_ARGS",
                "Trailing `-- <CMD...>` on `runtree start --ephemeral` requires `--exec`.",
                ExitCode::InvalidArgs,
            )
            .with_hint("Pass `--exec` before `-- <CMD...>` or use `runtree ci`."));
        }
        let (preset, explicit_selections) =
            extract_ephemeral_selectors(&cli.selectors, services, "runtree start --ephemeral")?;
        let timeout_ms = match ci.timeout.as_deref() {
            Some(raw) => parse_timeout_ms(raw, "--timeout")?,
            None => ci::DEFAULT_CI_TIMEOUT_MS,
        };
        let shutdown_timeout_ms = match ci.shutdown_timeout.as_deref() {
            Some(raw) => parse_timeout_ms(raw, "--shutdown-timeout")?,
            None => ci::DEFAULT_SHUTDOWN_TIMEOUT_MS,
        };
        let opts = ci::EphemeralCiOptions {
            config_path: cli.config,
            worktree: cli.worktree,
            preset,
            explicit_selections,
            service: ci.service,
            command: exec_cmd,
            timeout_ms,
            shutdown_timeout_ms,
            no_verify,
            no_setup,
            no_tls,
            no_external_reuse: no_reuse,
            yes,
            non_interactive,
            json_mode: cli.json,
            compact,
            quiet: cli.quiet,
            junit_path: ci.junit,
            summary_markdown_path: ci.summary_markdown,
            diagnostics_dir: ci.diagnostics_dir,
            diagnostics_on: ci.diagnostics_on.map(Into::into).unwrap_or_default(),
            passthrough_env: env_passthrough,
            proxy,
        };
        return ci::run_ephemeral_ci(opts, state_dir).await;
    }

    let selector = target::resolve(&mut cli).await?;
    if let Some(Commands::Exec {
        service,
        configured,
        cwd,
        shell,
        set_env,
        refresh_env,
        timeout,
        capture_logs,
        settle,
        max_settle,
        only_stderr,
        dry_run,
        yes,
        command,
    }) = cli.command
    {
        return handle_exec_cmd(
            cli.config.as_deref(),
            cli.worktree.as_deref(),
            selector.as_deref(),
            cli.json,
            cli.quiet,
            service.as_deref(),
            configured,
            cwd.as_deref(),
            shell,
            &set_env,
            refresh_env,
            timeout.as_deref(),
            capture_logs.as_deref(),
            settle.as_deref(),
            max_settle.as_deref(),
            only_stderr,
            dry_run,
            yes,
            command,
        )
        .await;
    }
    Box::pin(run_cli_semantic(cli, selector.as_deref()))
        .await
        .map(ExitCode::as_i32)
}

async fn run_cli_semantic(cli: Cli, g_env: Option<&str>) -> RuntreeResult<ExitCode> {
    let cwd = std::env::current_dir()
        .map_err(|e| RuntreeError::new("CWD_ERROR", e.to_string(), ExitCode::GeneralError))?;

    let g_wt = cli.worktree.as_deref();
    let g_json = cli.json;
    let g_quiet = cli.quiet;
    let g_cfg = cli.config.as_deref();
    let g_id = cli.selectors.id.first().cloned();

    match cli.command {
        Some(Commands::InternalDaemon) => {
            run_daemon_server(VERSION.to_string()).await?;
            return Ok(ExitCode::Ok);
        }
        Some(cmd @ (Commands::Docs { .. } | Commands::Schema)) => {
            return docs::handle_docs_cmd(cmd, g_json);
        }
        Some(Commands::Completion { shell }) => {
            let mut cmd = Cli::with_selectors();
            let mut buf = Vec::new();
            generate(shell, &mut cmd, "runtree", &mut buf);
            let _ = output::write_stdout(&String::from_utf8_lossy(&buf));
            return Ok(ExitCode::Ok);
        }
        Some(Commands::Daemon { action }) => {
            return handle_daemon_cmd(action, g_id.as_deref(), g_json, g_quiet).await;
        }
        Some(Commands::Status {
            all_repos: true,
            routes,
            compact,
            ..
        }) => {
            return status::handle_status_all_repos_cmd(routes, compact, g_json, g_quiet).await;
        }
        _ => {}
    }

    let ctx = discover_repo_context(&cwd)?;
    // Resolve the target before discovering configuration sources.
    // Keep ctx.current_worktree as the actual caller (e.g. for wt rm/gc guards).
    let wt = resolve_worktree(&ctx, g_wt)?;
    let wt_path = PathBuf::from(&wt.path);
    let repo_root = PathBuf::from(&ctx.repo_root);
    let commands = || {
        CommandContext::new(
            &cwd,
            g_wt.map(|_| wt_path.as_path()),
            cli.state_dir.as_deref(),
            g_cfg,
        )
    };
    let make_run = |select: Vec<String>| RunContext {
        cwd: &cwd,
        ctx: &ctx,
        wt: &wt,
        wt_path: &wt_path,
        repo_root: &repo_root,
        g_wt,
        g_env,
        g_id: g_id.as_deref(),
        g_json,
        g_quiet,
        g_cfg,
        state_dir: cli.state_dir.as_deref(),
        select,
    };

    match cli.command {
        None => {
            if !io::stdout().is_terminal() || g_json || cli.text {
                return handle_status_cmd(
                    &ctx,
                    g_cfg,
                    g_wt.map(|_| wt.path.as_str()),
                    g_env,
                    false,
                    false,
                    false,
                    None,
                    g_json,
                )
                .await;
            }
            // Zero-config bare `runtree` in a TTY: offer interactive `init` wizard if no config exists yet!
            if g_cfg.is_none()
                && !ConfigPaths::discover(&wt_path, &repo_root)?
                    .personal
                    .is_file()
                && !ctx
                    .worktrees
                    .iter()
                    .any(|w| find_config_file(Path::new(&w.path)).is_some())
                && io::stdin().is_terminal()
            {
                let mut ctx = ctx;
                ctx.current_worktree_path = wt.path.clone();
                ctx.current_worktree = wt;
                return Box::pin(init::run(
                    &ctx,
                    &commands(),
                    &init::InitArgs::default(),
                    false,
                ))
                .await;
            }

            run_tui(
                ctx,
                g_cfg.map(Path::to_path_buf),
                TuiLaunchOptions {
                    initial_worktree_path: g_wt.map(|_| wt.path),
                    initial_env_name: g_env.map(str::to_string),
                    initial_service_id: None,
                },
            )
            .await?;
            Ok(ExitCode::Ok)
        }
        Some(Commands::Init(args)) => {
            let mut ctx = ctx;
            ctx.current_worktree_path = wt.path.clone();
            ctx.current_worktree = wt;
            Box::pin(init::run(&ctx, &commands(), &args, g_json)).await
        }
        Some(Commands::Prompt {
            kind,
            service,
            copy,
            compact,
        }) => {
            Box::pin(handle_prompt_cmd(
                &ctx,
                &commands(),
                &kind,
                service.as_deref(),
                &wt,
                g_env,
                g_id.as_deref(),
                copy,
                compact,
                g_json,
            ))
            .await
        }
        Some(Commands::Doctor { services, compact }) => {
            Box::pin(handle_doctor_cmd(
                &ctx,
                &commands(),
                &wt,
                g_env,
                services,
                compact,
                g_json,
            ))
            .await
        }
        Some(cmd @ Commands::Explain { .. }) => {
            Box::pin(inspect::handle_explain_cmd(
                make_run(cli.selectors.select),
                cmd,
            ))
            .await
        }
        Some(cmd @ Commands::Inspect { .. }) => {
            Box::pin(inspect::handle_inspect_cmd(
                make_run(cli.selectors.select),
                cmd,
            ))
            .await
        }
        Some(cmd @ Commands::Prepare { .. }) => {
            Box::pin(lifecycle::handle_prepare_cmd(
                make_run(cli.selectors.select),
                cmd,
            ))
            .await
        }
        Some(cmd @ Commands::Start { .. }) => {
            Box::pin(lifecycle::handle_start_cmd(
                make_run(cli.selectors.select),
                cmd,
            ))
            .await
        }
        Some(cmd @ Commands::Stop { .. }) => {
            Box::pin(lifecycle::handle_stop_cmd(
                make_run(cli.selectors.select),
                cmd,
            ))
            .await
        }
        Some(cmd @ Commands::Restart { .. }) => {
            Box::pin(lifecycle::handle_restart_cmd(
                make_run(cli.selectors.select),
                cmd,
            ))
            .await
        }
        Some(cmd @ Commands::Wait { .. }) => {
            Box::pin(lifecycle::handle_wait_cmd(
                make_run(cli.selectors.select),
                cmd,
            ))
            .await
        }
        Some(cmd @ Commands::Verify { .. }) => {
            Box::pin(lifecycle::handle_verify_cmd(
                make_run(cli.selectors.select),
                cmd,
            ))
            .await
        }
        Some(Commands::Exec { .. }) | Some(Commands::Ci { .. }) => {
            unreachable!("handled in run_cli")
        }
        Some(cmd @ Commands::Run { .. }) => {
            Box::pin(lifecycle::handle_run_cmd(
                make_run(cli.selectors.select),
                cmd,
            ))
            .await
        }
        Some(Commands::Status {
            routes,
            compact,
            active,
            all_repos: _,
            logs,
        }) => {
            Box::pin(handle_status_cmd(
                &ctx,
                g_cfg,
                g_wt.map(|_| wt.path.as_str()),
                g_env,
                routes,
                compact,
                active,
                logs,
                g_json,
            ))
            .await
        }
        Some(
            cmd @ (Commands::Logs { .. }
            | Commands::Traffic { .. }
            | Commands::Attach { .. }
            | Commands::Shell { .. }
            | Commands::Open { .. }
            | Commands::Url { .. }
            | Commands::Env { .. }),
        ) => {
            Box::pin(observe::handle_observe_cmd(
                make_run(cli.selectors.select),
                cmd,
            ))
            .await
        }
        Some(Commands::Wt { action }) => {
            Box::pin(handle_wt_cmd(
                &ctx, g_cfg, &wt, action, g_env, g_json, g_quiet,
            ))
            .await
        }
        Some(Commands::InternalDaemon)
        | Some(Commands::Docs { .. })
        | Some(Commands::Schema)
        | Some(Commands::Completion { .. })
        | Some(Commands::Daemon { .. }) => unreachable!(),
    }
}
