use serde_json::json;
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

use runtree_core::clipboard::copy_to_clipboard_with_options;
use runtree_core::command::worktree_arg;
use runtree_core::config::load_config;
use runtree_core::opener::{OpenOutcome, format_clickable_url, open_link_with_preferences};
use runtree_core::resolver::{contains_unallocated_port, get_default_env_name};
use runtree_core::runtime::default_interactive_shell;

use runtree_daemon::live::resolve_service_context;
use runtree_protocol::{ConfirmMode, ExitCode, RuntreeError, RuntreeResult};
use runtree_tui::{TuiLaunchOptions, run_tui};

use crate::attach_raw::attach_pane_raw;
use crate::lifecycle::{ConfirmationPrompt, enforce_or_prompt_confirmation};
use crate::output::{outln, print_json_ok, should_emit_json};

use crate::cli_args::Commands;
use crate::doctor::derive_link_origin;
use crate::status::{find_target_pane_id, pick_observed_service};
use crate::{
    RunContext, is_tty_interactive, logs, pick_service_interactively, prompts, selector_arg,
    target, traffic,
};

pub(crate) async fn handle_observe_cmd(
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
        g_id,
        g_json,
        g_quiet,
        g_cfg,
        ..
    } = run;

    match cmd {
        Commands::Logs {
            action,
            services,
            summary,
            all,
            after,
            before,
            since_mark,
            until_mark,
            between,
            around_seq,
            around_time,
            window,
            since_restart,
            since,
            request_id,
            lines,
            max_bytes,
            no_truncate_lines,
            grep,
            exclude,
            before_context,
            after_context,
            context,
            count,
            collapse,
            no_collapse,
            include_proxy,
            include_lifecycle,
            wait_for,
            wait_quiet,
            timeout,
            follow,
            plain,
            pane,
            yes,
            compact,
        } => {
            let active_run = if g_id.is_some() && g_env.is_none() {
                None
            } else {
                match target::pane_run(ctx, wt, g_cfg, g_env).await {
                    Ok(run) => Some(run),
                    Err(err)
                        if matches!(
                            err.code.as_str(),
                            "RUN_NOT_FOUND"
                                | "DAEMON_NOT_RUNNING"
                                | "CONFIG_NOT_FOUND"
                                | "SELECTION_REQUIRED"
                        ) =>
                    {
                        None
                    }
                    Err(err) => return Err(err),
                }
            };
            // Canonicalize preset / defaultPreset selection when falling back to rolled-back archives.
            let fallback_env: Option<String> = if active_run.is_none() && g_id.is_none() {
                load_config(wt_path, repo_root, g_cfg)
                    .ok()
                    .and_then(|loaded| {
                        let raw = g_env
                            .map(str::to_string)
                            .unwrap_or_else(|| get_default_env_name(&loaded.config));
                        if raw.is_empty() {
                            None
                        } else {
                            runtree_core::composition::catalog(&loaded.config)
                                .resolve(&raw)
                                .ok()
                                .map(|p| p.key())
                        }
                    })
            } else {
                g_env.map(str::to_string)
            };
            let opts = logs::LogsCmdOptions {
                action,
                services,
                summary,
                all,
                after,
                before,
                since_mark,
                until_mark,
                between,
                around_seq,
                around_time,
                window,
                since_restart,
                since,
                request_id,
                lines,
                max_bytes,
                no_truncate_lines,
                grep,
                exclude,
                before_context: before_context.or(context).unwrap_or(0),
                after_context: after_context.or(context).unwrap_or(0),
                count,
                collapse_explicit: collapse,
                no_collapse,
                include_proxy,
                include_lifecycle,
                wait_for,
                wait_quiet,
                timeout,
                follow,
                plain,
                pane,
                yes,
                compact,
                json_flag: g_json,
                explicit_id: g_id.map(str::to_string),
            };
            logs::handle_logs_cmd(
                ctx,
                wt,
                g_cfg,
                active_run.as_ref(),
                fallback_env.as_deref(),
                opts,
            )
            .await
        }
        Commands::Traffic {
            service,
            status,
            errors,
            request_id,
            trace_id,
            after,
            since_mark,
            since,
            include_probes,
            limit,
            follow,
            compact,
        } => {
            let active_run = if g_id.is_some() && g_env.is_none() {
                None
            } else {
                match target::pane_run(ctx, wt, g_cfg, g_env).await {
                    Ok(run) => Some(run),
                    Err(err)
                        if matches!(
                            err.code.as_str(),
                            "DAEMON_NOT_RUNNING"
                                | "RUN_NOT_FOUND"
                                | "CONFIG_NOT_FOUND"
                                | "SELECTION_REQUIRED"
                        ) =>
                    {
                        None
                    }
                    Err(err) => return Err(err),
                }
            };
            let opts = traffic::TrafficCmdOptions {
                explicit_id: g_id.map(str::to_string),
                service,
                status,
                errors,
                request_id,
                trace_id,
                after,
                since_mark,
                since,
                include_probes,
                limit,
                follow,
                compact,
                json_flag: g_json,
            };
            traffic::handle_traffic_cmd(active_run.as_ref(), opts).await
        }
        Commands::Attach { service, pane, raw } => {
            let run = target::pane_run(ctx, wt, g_cfg, g_env).await?;
            let Some(svc_id) = pick_observed_service(
                &run,
                "Which service would you like to connect to?",
                service.as_deref(),
                g_json,
            )?
            else {
                return Ok(ExitCode::Ok);
            };
            let pane_id = find_target_pane_id(&run, &svc_id, pane.as_deref()).await?;
            if raw {
                attach_pane_raw(&pane_id).await?;
            } else {
                run_tui(
                    ctx.clone(),
                    g_cfg.map(Path::to_path_buf),
                    TuiLaunchOptions {
                        initial_worktree_path: Some(wt.path.clone()),
                        initial_env_name: Some(run.key.env_name),
                        initial_service_id: Some(svc_id),
                    },
                )
                .await?;
            }
            Ok(ExitCode::Ok)
        }
        Commands::Shell {
            service,
            configured,
            yes,
        } => {
            let loaded = load_config(wt_path, repo_root, g_cfg)?;
            let env = g_env
                .map(str::to_string)
                .unwrap_or_else(|| get_default_env_name(&loaded.config));
            let plan = runtree_core::composition::catalog(&loaded.config).resolve(&env)?;
            if let Some(id) = service.as_deref()
                && !plan.selections.contains_key(id)
            {
                return Err(RuntreeError::new(
                    "SERVICE_NOT_FOUND",
                    format!("Service \"{id}\" not enabled in environment \"{env}\""),
                    ExitCode::NotFound,
                ));
            }
            if !plan.protected.is_empty() {
                let subject = format!("Environment \"{env}\"");
                let hint = format!(
                    "If authorized, re-run with `{} shell {} --yes`.",
                    commands.for_worktree(wt_path),
                    selector_arg(&env)
                );
                let question = format!("Open shell in \"{env}\"?");
                enforce_or_prompt_confirmation(&ConfirmationPrompt {
                    confirm_mode: loaded.machine.confirm_mode,
                    source: loaded.machine.confirm_mode_source.as_deref(),
                    yes,
                    interactive_tty: is_tty_interactive(g_json),
                    subject: &subject,
                    protected: &plan.protected,
                    hint_cmd: &hint,
                    question: &question,
                    summary: "Open shell",
                })?;
            }
            let resolved = resolve_service_context(
                &loaded.config,
                &ctx.repo_root,
                wt,
                &env,
                false,
                configured,
            )
            .await?;
            let Some(svc_id) = pick_service_interactively(
                &resolved,
                "Which service would you like to open a shell in?",
                service.as_deref(),
                g_json,
            )?
            else {
                return Ok(ExitCode::Ok);
            };
            let svc = resolved
                .services
                .iter()
                .find(|s| s.id == svc_id)
                .ok_or_else(|| {
                    RuntreeError::new(
                        "SERVICE_NOT_FOUND",
                        format!("Service \"{svc_id}\" not enabled in environment \"{env}\""),
                        ExitCode::NotFound,
                    )
                })?;
            let shell = default_interactive_shell();
            let mut cmd = Command::new(&shell);
            cmd.current_dir(&svc.cwd);
            if !svc.env_exclude.is_empty() {
                for (host_key, _) in std::env::vars() {
                    if runtree_core::resolver::matches_env_exclude(&host_key, &svc.env_exclude) {
                        cmd.env_remove(host_key);
                    }
                }
            }
            cmd.envs(&svc.env);
            let status = cmd.status().map_err(|e| {
                RuntreeError::new(
                    "SHELL_SPAWN_FAILED",
                    format!("Failed spawning {shell}: {e}"),
                    ExitCode::GeneralError,
                )
            })?;
            Ok(if status.success() {
                ExitCode::Ok
            } else {
                ExitCode::GeneralError
            })
        }
        Commands::Open { target, list } => {
            let loaded = load_config(wt_path, repo_root, g_cfg)?;
            let env = g_env
                .map(str::to_string)
                .unwrap_or_else(|| get_default_env_name(&loaded.config));
            let plan = runtree_core::composition::catalog(&loaded.config).resolve(&env)?;
            if !plan.protected.is_empty() && loaded.machine.confirm_mode != ConfirmMode::AllowYes {
                let subject = format!("Environment \"{env}\"");
                let question = format!("Inspect links in \"{env}\"?");
                enforce_or_prompt_confirmation(&ConfirmationPrompt {
                    confirm_mode: loaded.machine.confirm_mode,
                    source: loaded.machine.confirm_mode_source.as_deref(),
                    yes: false,
                    interactive_tty: is_tty_interactive(g_json),
                    subject: &subject,
                    protected: &plan.protected,
                    hint_cmd: "Inspect this selection in an interactive terminal or update machine `policy.confirmMode`.",
                    question: &question,
                    summary: "Inspect links",
                })?;
            }
            let resolved =
                resolve_service_context(&loaded.config, &ctx.repo_root, wt, &env, false, true)
                    .await?;

            if list || (target.is_none() && !is_tty_interactive(g_json)) {
                if should_emit_json(g_json) {
                    print_json_ok(
                        json!({ "links": resolved.sensitive.redact_links(&resolved.links) }),
                        &[],
                    );
                } else if resolved.links.is_empty() {
                    outln!("No links configured for {} ({}).", wt.slug, env);
                } else {
                    for l in resolved.sensitive.redact_links(&resolved.links) {
                        let app_tag = l
                            .app
                            .as_deref()
                            .map(|a| format!(" [{a}]"))
                            .unwrap_or_default();
                        outln!("  {:<18} {}{}", l.id, l.url, app_tag);
                    }
                }
                return Ok(ExitCode::Ok);
            }

            let target_id = match target {
                Some(t) => t,
                None => {
                    if resolved.links.is_empty() {
                        outln!("No links configured for {} ({}).", wt.slug, env);
                        return Ok(ExitCode::Ok);
                    }
                    let hints: Vec<String> = resolved
                        .sensitive
                        .redact_links(&resolved.links)
                        .iter()
                        .map(|l| match &l.app {
                            Some(a) => format!("[{a}] {}", l.url),
                            None => l.url.clone(),
                        })
                        .collect();
                    let opts: Vec<prompts::SelectOption<'_>> = resolved
                        .links
                        .iter()
                        .zip(hints.iter())
                        .map(|(l, h)| prompts::SelectOption::new(&l.id, &l.id, h.as_str()))
                        .collect();
                    let Some(chosen) = prompts::select("Which link would you like to open?", &opts)
                        .map_err(|e| {
                            RuntreeError::new("PROMPT_ERROR", e.to_string(), ExitCode::GeneralError)
                        })?
                    else {
                        return Ok(ExitCode::Ok);
                    };
                    chosen
                }
            };

            let link = resolved
                .links
                .iter()
                .find(|l| l.id == target_id)
                .ok_or_else(|| {
                    let ids: Vec<String> = resolved.links.iter().map(|l| l.id.clone()).collect();
                    RuntreeError::new(
                        "LINK_NOT_FOUND",
                        format!("Link \"{target_id}\" not found"),
                        ExitCode::NotFound,
                    )
                    .with_hint(format!("Available links: {}", ids.join(", ")))
                })?;
            if contains_unallocated_port(&link.url) {
                let svc_label = link.service_id.as_deref().unwrap_or(&link.id);
                return Err(RuntreeError::new(
                    "SERVICE_NOT_RUNNING",
                    format!(
                        "Cannot open link \"{}\": dynamic port is not allocated yet (start \"{svc_label}\" first)",
                        link.id
                    ),
                    ExitCode::NotFound,
                )
                .with_detail("link", json!(link.id))
                .with_hint(format!("Run `runtree start {} {}` first.", worktree_arg(&wt.path), selector_arg(&env))));
            }
            let outcome = open_link_with_preferences(
                &link.url,
                link.app.as_deref(),
                loaded.config.open.as_ref(),
            )
            .map_err(|e| resolved.sensitive.redact_error(e))?;
            let allow_osc52 = !should_emit_json(g_json);
            let (headless, fallback_reason, print_only, copied) = match &outcome {
                OpenOutcome::Launched => (false, None, false, false),
                OpenOutcome::HeadlessFallback => (true, None, false, false),
                OpenOutcome::PrintOnly => {
                    let c = copy_to_clipboard_with_options(&link.url, allow_osc52).is_ok();
                    (false, None, true, c)
                }
                OpenOutcome::AppFallback { reason, .. } => {
                    let c = copy_to_clipboard_with_options(&link.url, allow_osc52).is_ok();
                    (false, Some(resolved.sensitive.redact(reason)), false, c)
                }
            };
            let link = &resolved.sensitive.redact_links(std::slice::from_ref(link))[0];
            if should_emit_json(g_json) {
                print_json_ok(
                    json!({
                        "opened": link,
                        "launched": outcome == OpenOutcome::Launched,
                        "headless": headless,
                        "printOnly": print_only,
                        "copiedToClipboard": copied,
                        "fallbackReason": fallback_reason,
                    }),
                    &[],
                );
            } else if !g_quiet {
                match outcome {
                    OpenOutcome::Launched => {
                        outln!("Opened {} ({})", link.id, link.url);
                    }
                    OpenOutcome::HeadlessFallback => {
                        outln!(
                            "Headless/remote session — open {} in your browser: {}",
                            link.id,
                            format_clickable_url(&link.url)
                        );
                    }
                    OpenOutcome::PrintOnly => {
                        let clip = if copied { " (copied to clipboard)" } else { "" };
                        outln!("{}{clip}: {}", link.id, format_clickable_url(&link.url));
                    }
                    OpenOutcome::AppFallback {
                        requested_app,
                        reason,
                    } => {
                        let clean_reason = resolved.sensitive.redact(&reason);
                        let clip = if copied { " (copied to clipboard)" } else { "" };
                        let app_prefix = match requested_app {
                            Some(a) => format!("App \"{a}\" unavailable ({clean_reason})"),
                            None => clean_reason,
                        };
                        outln!(
                            "{app_prefix} — {} URI{clip}: {}",
                            link.id,
                            format_clickable_url(&link.url)
                        );
                        outln!(
                            "  Tip: set a preferred client or \"none\" under `open.schemes` in your personal config (`runtree inspect config --paths`)."
                        );
                    }
                }
            }
            Ok(ExitCode::Ok)
        }
        Commands::Url { target } => {
            let loaded = load_config(wt_path, repo_root, g_cfg)?;
            let env = g_env
                .map(str::to_string)
                .unwrap_or_else(|| get_default_env_name(&loaded.config));
            let plan = runtree_core::composition::catalog(&loaded.config).resolve(&env)?;
            if !plan.protected.is_empty() && loaded.machine.confirm_mode != ConfirmMode::AllowYes {
                let subject = format!("Environment \"{env}\"");
                let question = format!("Resolve URLs in \"{env}\"?");
                enforce_or_prompt_confirmation(&ConfirmationPrompt {
                    confirm_mode: loaded.machine.confirm_mode,
                    source: loaded.machine.confirm_mode_source.as_deref(),
                    yes: false,
                    interactive_tty: is_tty_interactive(g_json),
                    subject: &subject,
                    protected: &plan.protected,
                    hint_cmd: "Inspect this selection in an interactive terminal or update machine `policy.confirmMode`.",
                    question: &question,
                    summary: "Resolve URLs",
                })?;
            }
            let resolved =
                resolve_service_context(&loaded.config, &ctx.repo_root, wt, &env, false, true)
                    .await?;

            // Collect unified lookup table: links + routed services (including `route.link: false`)
            let mut entries: BTreeMap<String, (String, Option<String>, Option<String>)> =
                BTreeMap::new();
            for s in &resolved.services {
                if let Some(ref r) = s.route {
                    entries.insert(
                        s.id.clone(),
                        (r.url.clone(), Some(r.origin.clone()), Some(s.id.clone())),
                    );
                }
            }
            for l in resolved.sensitive.redact_links(&resolved.links) {
                let svc_origin = l.service_id.as_deref().and_then(|sid| {
                    resolved
                        .services
                        .iter()
                        .find(|s| s.id == sid)
                        .and_then(runtree_protocol::ResolvedService::origin_url)
                });
                let link_origin = derive_link_origin(&l.url, svc_origin);
                entries.insert(
                    l.id.clone(),
                    (l.url.clone(), link_origin, l.service_id.clone()),
                );
            }

            if let Some(target_id) = target {
                let (url, origin, svc_id) = entries.get(&target_id).ok_or_else(|| {
                    let avail: Vec<&str> = entries.keys().map(String::as_str).collect();
                    RuntreeError::new(
                        "LINK_NOT_FOUND",
                        format!("No URL or link found for \"{target_id}\""),
                        ExitCode::NotFound,
                    )
                    .with_hint(if avail.is_empty() {
                        "No routed services or links are configured in this environment."
                            .to_string()
                    } else {
                        format!("Available targets: {}", avail.join(", "))
                    })
                })?;
                if contains_unallocated_port(url) {
                    let svc_label = svc_id.as_deref().unwrap_or(&target_id);
                    return Err(RuntreeError::new(
                        "SERVICE_NOT_RUNNING",
                        format!(
                            "Cannot resolve live URL for \"{target_id}\": dynamic port is not allocated yet (start \"{svc_label}\" first)"
                        ),
                        ExitCode::NotFound,
                    )
                    .with_detail("target", json!(target_id))
                    .with_detail("urlTemplate", json!(url))
                    .with_hint(format!("Run `runtree start {} {}` first.", worktree_arg(&wt.path), selector_arg(&env))));
                }
                if g_json {
                    print_json_ok(
                        json!({
                            "worktree": wt.slug,
                            "env": env,
                            "id": target_id,
                            "url": url,
                            "origin": origin,
                        }),
                        &[],
                    );
                } else {
                    outln!("{url}");
                }
                return Ok(ExitCode::Ok);
            }

            if should_emit_json(g_json) {
                let mut urls_map = BTreeMap::new();
                let mut origins_map = BTreeMap::new();
                let mut unresolved = Vec::new();
                for (id, (url, origin, _)) in &entries {
                    if contains_unallocated_port(url) {
                        unresolved.push(id.clone());
                    }
                    urls_map.insert(id.clone(), url.clone());
                    if let Some(orig) = origin {
                        origins_map.insert(id.clone(), orig.clone());
                    }
                }
                print_json_ok(
                    json!({
                        "worktree": wt.slug,
                        "env": env,
                        "urls": urls_map,
                        "origins": origins_map,
                        "unresolved": unresolved,
                    }),
                    &[],
                );
            } else if entries.is_empty() {
                outln!("No URLs or links configured for {} ({}).", wt.slug, env);
            } else {
                for (id, (url, _, _)) in &entries {
                    outln!("  {id:<18} {url}");
                }
            }
            Ok(ExitCode::Ok)
        }
        Commands::Env {
            service,
            explain,
            configured,
            format,
            reveal,
            yes,
            refresh_env,
        } => {
            let loaded = load_config(wt_path, repo_root, g_cfg)?;
            let env = g_env
                .map(str::to_string)
                .unwrap_or_else(|| get_default_env_name(&loaded.config));
            let plan = runtree_core::composition::catalog(&loaded.config).resolve(&env)?;
            if !matches!(format.as_str(), "dotenv" | "shell" | "json") {
                return Err(RuntreeError::new(
                    "INVALID_ARGS",
                    format!("Unsupported --format `{format}`; expected dotenv, shell, or json"),
                    ExitCode::InvalidArgs,
                )
                .with_hint("Use `--format dotenv`, `--format shell`, or `--format json`."));
            }
            if let Some(id) = service.as_deref()
                && !plan.selections.contains_key(id)
            {
                return Err(RuntreeError::new(
                    "SERVICE_NOT_FOUND",
                    format!("Service \"{id}\" not found in \"{env}\""),
                    ExitCode::NotFound,
                ));
            }
            if !plan.protected.is_empty()
                && (reveal || loaded.machine.confirm_mode != ConfirmMode::AllowYes)
            {
                let subject = format!("Environment \"{env}\"");
                let reveal_flag = if reveal { " --reveal" } else { "" };
                let hint = format!(
                    "If authorized, re-run with `{} env {}{reveal_flag} --yes`.",
                    commands.for_worktree(wt_path),
                    selector_arg(&env)
                );
                let (question, summary) = if reveal {
                    (
                        format!("Reveal environment variables for \"{env}\"?"),
                        "Reveal env",
                    )
                } else {
                    (
                        format!("Inspect environment variables for \"{env}\"?"),
                        "Inspect env",
                    )
                };
                enforce_or_prompt_confirmation(&ConfirmationPrompt {
                    confirm_mode: loaded.machine.confirm_mode,
                    source: loaded.machine.confirm_mode_source.as_deref(),
                    yes,
                    interactive_tty: is_tty_interactive(g_json),
                    subject: &subject,
                    protected: &plan.protected,
                    hint_cmd: &hint,
                    question: &question,
                    summary,
                })?;
            }
            let mut trace = explain
                .as_ref()
                .map(|_| runtree_core::resolver::EnvironmentTrace::default());
            let resolved = runtree_daemon::live::resolve_service_context_with_trace(
                &loaded.config,
                &ctx.repo_root,
                wt,
                &env,
                refresh_env,
                configured,
                trace.as_mut(),
            )
            .await?;
            let svc = match service.as_deref() {
                Some(id) => resolved
                    .services
                    .iter()
                    .find(|s| s.id == id)
                    .ok_or_else(|| {
                        RuntreeError::new(
                            "SERVICE_NOT_FOUND",
                            format!("Service \"{id}\" not found in \"{env}\""),
                            ExitCode::NotFound,
                        )
                    })?,
                None => resolved.services.first().ok_or_else(|| {
                    RuntreeError::new("SERVICE_NOT_FOUND", "No services found", ExitCode::NotFound)
                })?,
            };
            let env_map = resolved
                .sensitive
                .redact_env(&svc.env, &svc.tainted_env_keys, reveal);
            if let (Some(key), Some(trace)) = (explain, trace) {
                let value = env_map.get(&key).ok_or_else(|| {
                    RuntreeError::new("ENV_VARIABLE_NOT_FOUND", "Variable is absent from the resolved service environment", ExitCode::NotFound)
                        .with_detail("service", svc.id.clone().into())
                        .with_hint("Inspect `runtree env <service> --json` for available case-sensitive names and check envExclude.")
                })?;
                let sources = trace.sources(&svc.id, &key, &resolved.sensitive);
                let is_secret = svc.tainted_env_keys.contains(&key);
                if should_emit_json(g_json) || format == "json" {
                    let payload = json!({
                        "worktree": wt.slug, "env": env, "service": svc.id, "environment": svc.environment,
                        "variable": key, "value": value, "redacted": !reveal, "secret": is_secret, "sources": sources,
                        "basis": "currentConfiguration", "configured": configured,
                    });
                    print_json_ok(payload, &[]);
                } else {
                    outln!(
                        "{}={} · current configuration (launch values may differ)",
                        svc.id,
                        svc.environment
                    );
                    outln!("{key}={value}");
                    for node in sources {
                        if let Some(src) = node["source"].as_str() {
                            outln!("  {src}");
                        }
                        if let Some(opt_note) = node["optionalNote"].as_str() {
                            outln!("    optional: {opt_note}");
                        }
                        if let Some(coalesce) = node["coalesce"].as_str() {
                            outln!("    coalesce: {coalesce}");
                        }
                        if let Some(prior) = node["previous"].as_str() {
                            outln!("    previous: {prior}");
                        }
                        for input in node["inputs"].as_array().into_iter().flatten() {
                            if let Some(input_str) = input.as_str() {
                                outln!("    reads: {input_str}");
                            }
                        }
                        for change in node["changes"].as_array().into_iter().flatten() {
                            outln!("    change: {change}");
                        }
                    }
                }
            } else if g_json || format == "json" {
                let mut payload = json!({
                    "worktree": wt.slug,
                    "env": env,
                    "service": svc.id,
                    "redacted": !reveal,
                    "variables": env_map,
                });
                if !reveal && !svc.tainted_env_keys.is_empty() {
                    let hasher = runtree_protocol::EphemeralHasher::new();
                    let digests: BTreeMap<String, String> = svc
                        .tainted_env_keys
                        .iter()
                        .filter_map(|k| {
                            svc.env
                                .get(k)
                                .filter(|v| !v.trim().is_empty())
                                .map(|v| (k.clone(), hasher.digest_hex(v)))
                        })
                        .collect();
                    if !digests.is_empty() {
                        payload["secretDigests"] = json!(digests);
                    }
                }
                print_json_ok(payload, &[]);
            } else if format == "shell" {
                for (k, v) in &env_map {
                    let escaped = v.replace('\'', "'\\''");
                    outln!("export {k}='{escaped}'");
                }
            } else {
                for (k, v) in &env_map {
                    outln!("{k}={v}");
                }
            }
            Ok(ExitCode::Ok)
        }

        _ => unreachable!(),
    }
}
