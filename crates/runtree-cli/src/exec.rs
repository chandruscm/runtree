use serde_json::json;
use std::collections::BTreeMap;
use std::path::Path;

use runtree_core::command::worktree_arg;
use runtree_core::config::load_config;
use runtree_core::resolver::{get_default_env_name, resolve_exec_target};

use runtree_core::worktrees::{discover_repo_context, resolve_worktree};
use runtree_daemon::client::DaemonClient;
use runtree_daemon::live::resolve_service_context;
use runtree_daemon::orchestrator::{execute_adhoc_captured_raw, execute_adhoc_passthrough};
use runtree_protocol::{
    ConfirmMode, ExitCode, LogQueryRequest, RuntreeError, RuntreeResult, is_valid_env_key,
    parse_duration_ms,
};

use crate::lifecycle::{ConfirmationPrompt, enforce_or_prompt_confirmation};
use crate::output::{self, outln, print_json_ok, should_emit_json};
use crate::{is_tty_interactive, selector_arg};

#[allow(clippy::too_many_arguments)]
pub(crate) async fn handle_exec_cmd(
    g_cfg: Option<&Path>,
    g_wt: Option<&str>,
    g_env: Option<&str>,
    g_json: bool,
    g_quiet: bool,
    service: Option<&str>,
    configured: bool,
    cwd_override: Option<&str>,
    shell: Option<String>,
    set_env: &[String],
    refresh_env: bool,
    timeout: Option<&str>,
    capture_logs: Option<&str>,
    settle: Option<&str>,
    max_settle: Option<&str>,
    only_stderr: bool,
    dry_run: bool,
    yes: bool,
    command: Vec<String>,
) -> RuntreeResult<i32> {
    if configured && service.is_none() {
        return Err(RuntreeError::new(
            "INVALID_ARGS",
            "`exec --configured` requires a service.",
            ExitCode::InvalidArgs,
        )
        .with_hint(
            "Use `runtree exec -s <service> --configured -- <command>` or omit `--configured`.",
        ));
    }
    let mut env_overrides: BTreeMap<String, String> = BTreeMap::new();
    for pair in set_env {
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

    let timeout_ms = match timeout {
        Some(raw) => {
            let ms = parse_duration_ms(raw)?;
            if ms == 0 {
                return Err(RuntreeError::new(
                    "INVALID_ARGS",
                    "`--timeout` must be greater than 0 (e.g. `30s`, `2m`)",
                    ExitCode::InvalidArgs,
                ));
            }
            Some(ms)
        }
        None => None,
    };

    let proc_cwd = std::env::current_dir()
        .map_err(|e| RuntreeError::new("CWD_ERROR", e.to_string(), ExitCode::GeneralError))?;
    let ctx = discover_repo_context(&proc_cwd)?;
    let wt = resolve_worktree(&ctx, g_wt)?;
    let loaded = load_config(Path::new(&wt.path), Path::new(&ctx.repo_root), g_cfg)?;
    let env = g_env
        .map(str::to_string)
        .unwrap_or_else(|| get_default_env_name(&loaded.config));

    let plan = runtree_core::composition::catalog(&loaded.config).resolve(&env)?;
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
    if let Some(svc_id) = service
        && !plan.selections.contains_key(svc_id)
    {
        let available: Vec<&str> = plan.selections.keys().map(String::as_str).collect();
        return Err(RuntreeError::new(
            "SERVICE_NOT_FOUND",
            format!("Service \"{svc_id}\" is not enabled in environment \"{env}\""),
            ExitCode::NotFound,
        )
        .with_hint(if available.is_empty() {
            "No services are enabled in this environment.".to_string()
        } else {
            format!("Enabled services in \"{env}\": {}", available.join(", "))
        }));
    }
    if !plan.protected.is_empty()
        && (!dry_run || loaded.machine.confirm_mode == ConfirmMode::DenyAll)
    {
        let subject = format!("Environment \"{env}\"");
        let hint = format!(
            "If authorized, re-run with `runtree exec {} {} --yes -- ...`.",
            worktree_arg(&wt.path),
            selector_arg(&env)
        );
        let question = format!("Run command in \"{env}\"?");
        enforce_or_prompt_confirmation(&ConfirmationPrompt {
            confirm_mode: loaded.machine.confirm_mode,
            source: loaded.machine.confirm_mode_source.as_deref(),
            yes,
            interactive_tty: is_tty_interactive(g_json),
            subject: &subject,
            protected: &plan.protected,
            hint_cmd: &hint,
            question: &question,
            summary: "Run command",
        })?;
    }

    let resolved_dep = resolve_service_context(
        &loaded.config,
        &ctx.repo_root,
        &wt,
        &env,
        refresh_env,
        configured,
    )
    .await?;

    let resolved_exec = resolve_exec_target(
        &loaded.config,
        &resolved_dep,
        service,
        cwd_override,
        shell,
        command,
        &env_overrides,
    )?;

    let settle_ms = settle.map(parse_duration_ms).transpose()?;
    let max_settle_ms = max_settle.map(parse_duration_ms).transpose()?;
    let capture_services: Option<Vec<String>> = capture_logs
        .map(|raw| -> RuntreeResult<Vec<String>> {
            let trimmed = raw.trim();
            if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("all") {
                return Ok(Vec::new());
            }
            let svcs: Vec<String> = trimmed
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect();
            if svcs.is_empty() {
                return Err(RuntreeError::new(
                    "INVALID_ARGS",
                    "`--capture-logs` value cannot contain only commas",
                    ExitCode::InvalidArgs,
                )
                .with_hint(
                    "Pass `--capture-logs all` or comma-separated service IDs from this selection.",
                ));
            }
            for s in &svcs {
                if !resolved_dep.services.iter().any(|rs| rs.id == *s) {
                    return Err(RuntreeError::new(
                        "SERVICE_NOT_FOUND",
                        format!("Service \"{s}\" in `--capture-logs` is not part of this selection"),
                        ExitCode::NotFound,
                    )
                    .with_hint(
                        "Pass `--capture-logs all` or comma-separated service IDs from this selection.",
                    ));
                }
            }
            Ok(svcs)
        })
        .transpose()?;

    if dry_run {
        if should_emit_json(g_json) {
            print_json_ok(
                json!({
                    "dryRun": true,
                    "worktree": wt.slug,
                    "env": env,
                    "service": resolved_exec.service_id,
                    "cwd": resolved_exec.cwd,
                    "command": resolved_exec.sensitive.redact_argv(&resolved_exec.command),
                    "shell": resolved_exec.shell,
                    "confirmRequired": resolved_exec.confirm,
                    "variables": resolved_exec.sensitive.redact_env(&resolved_exec.env, &resolved_exec.tainted_env_keys, false),
                }),
                &[],
            );
        } else if !g_quiet {
            let scope_label = resolved_exec
                .service_id
                .as_deref()
                .map(|s| format!("service `{s}`"))
                .unwrap_or_else(|| "worktree root".to_string());
            let shell_note = resolved_exec
                .shell
                .as_deref()
                .map(|s| format!(" via `{s}`"))
                .unwrap_or_default();
            outln!(
                "Dry run exec ({scope_label}) in {} ({env}){shell_note}: `{}`",
                resolved_exec.cwd,
                resolved_exec
                    .sensitive
                    .redact_argv(&resolved_exec.command)
                    .join(" ")
            );
        }
        return Ok(ExitCode::Ok.as_i32());
    }

    // Snapshot daemon cursor before spawning command when `--capture-logs` is requested.
    let run_key = resolved_dep.run_record().key;
    let mut start_cursor: Option<u64> = None;
    if capture_services.is_some() {
        let mut client = DaemonClient::try_connect().await?.ok_or_else(|| {
            RuntreeError::new(
                "DAEMON_NOT_RUNNING",
                "Cannot capture logs because runtree daemon is not running",
                ExitCode::NotFound,
            )
            .with_hint("Start the target run first with `runtree start` or omit `--capture-logs`.")
        })?;
        let ping_info = client.ping().await?;
        let is_active = ping_info.runs.iter().any(|r| r.key == run_key);
        if is_active {
            if let Ok(mark) = client
                .create_log_mark(
                    run_key.clone(),
                    resolved_dep.deployment_id.clone(),
                    "last-exec".into(),
                    None,
                    true,
                )
                .await
            {
                start_cursor = Some(mark.cursor);
            } else {
                start_cursor = client.current_cursor().await.ok();
            }
        } else {
            return Err(RuntreeError::new(
                "RUN_NOT_FOUND",
                "Cannot capture logs because no active run matches this selection",
                ExitCode::NotFound,
            )
            .with_hint(
                "Start the target run first with `runtree start`, or target an active run with `--id <ID>`.",
            ));
        }
    }

    let json_mode = g_json;
    if json_mode || capture_services.is_some() || only_stderr {
        let effective_timeout = timeout_ms.unwrap_or(5 * 60 * 1_000);
        let exec_result = execute_adhoc_captured_raw(&resolved_exec, effective_timeout).await;

        let mut captured_logs = None;
        let mut end_cursor = None;
        if let Ok(Some(mut client)) = DaemonClient::try_connect().await {
            if let Some(svcs) = capture_services {
                let q = LogQueryRequest {
                    key: run_key,
                    run_id: Some(resolved_dep.deployment_id.clone()),
                    services: svcs,
                    after_cursor: start_cursor,
                    include_proxy: true,
                    collapse: true,
                    wait_quiet_ms: settle_ms,
                    timeout_ms: max_settle_ms.or_else(|| settle_ms.map(|s| s.max(2_000))),
                    ..Default::default()
                };
                if let Ok(resp) = client.query_logs(q).await {
                    end_cursor = Some(resp.next_cursor);
                    captured_logs = Some(resp);
                }
            }
            if end_cursor.is_none() {
                end_cursor = client.current_cursor().await.ok();
            }
        }

        let res = match exec_result {
            Ok(res) => res,
            Err(mut err) => {
                if let Some(c) = end_cursor {
                    err = err.with_detail("cursor", json!(c));
                }
                if let Some(ref logs) = captured_logs {
                    err = err.with_detail(
                        "capturedLogs",
                        serde_json::to_value(logs).unwrap_or_else(|_| json!({})),
                    );
                }
                return Err(err);
            }
        };

        if json_mode {
            if res.exit_code != 0 {
                let display_cmd = res.command.join(" ");
                let mut err = RuntreeError::new(
                    "EXEC_FAILED",
                    format!("Command `{display_cmd}` exited with code {}", res.exit_code),
                    ExitCode::ServiceExited,
                )
                .with_detail("service", json!(res.service))
                .with_detail("cwd", json!(res.cwd))
                .with_detail("command", json!(res.command))
                .with_detail("shell", json!(res.shell))
                .with_detail("processExitCode", json!(res.exit_code))
                .with_detail("durationMs", json!(res.duration_ms))
                .with_detail("stderr", json!(res.stderr));
                if !only_stderr {
                    err = err.with_detail("stdout", json!(res.stdout));
                }
                if let Some(c) = end_cursor {
                    err = err.with_detail("cursor", json!(c));
                }
                if let Some(ref logs) = captured_logs {
                    err = err.with_detail(
                        "capturedLogs",
                        serde_json::to_value(logs).unwrap_or_else(|_| json!({})),
                    );
                }
                return Err(err);
            }
            let mut payload = json!({
                "worktree": wt.slug,
                "env": env,
                "service": res.service,
                "cwd": res.cwd,
                "command": res.command,
                "shell": res.shell,
                "exitCode": res.exit_code,
                "durationMs": res.duration_ms,
                "stderr": res.stderr,
            });
            if !only_stderr {
                payload["stdout"] = json!(res.stdout);
            }
            if let Some(c) = end_cursor {
                payload["cursor"] = json!(c);
            }
            if let Some(ref logs) = captured_logs {
                payload["capturedLogs"] = serde_json::to_value(logs).unwrap_or_else(|_| json!({}));
            }
            print_json_ok(payload, &[]);
            Ok(ExitCode::Ok.as_i32())
        } else {
            if !only_stderr && !res.stdout.is_empty() {
                let _ = output::write_stdout(&res.stdout);
                if !res.stdout.ends_with('\n') {
                    outln!();
                }
            }
            if !res.stderr.is_empty() {
                let _ = output::write_stderr(&res.stderr);
                if !res.stderr.ends_with('\n') {
                    output::err_outln!();
                }
            }
            if let Some(ref logs) = captured_logs {
                output::print_log_query_stderr(logs);
            }
            Ok(res.exit_code)
        }
    } else {
        execute_adhoc_passthrough(&resolved_exec, timeout_ms).await
    }
}
