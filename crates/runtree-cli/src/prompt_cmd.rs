use serde_json::json;
use std::path::{Path, PathBuf};

use runtree_core::clipboard::copy_to_clipboard_with_options;
use runtree_core::config::{ConfigPaths, load_config};
use runtree_core::detector::{RuntimeSnapshot, StatusSnapshotFilter, build_workspace_snapshot};
use runtree_core::prompt::{
    build_debug_prompt, build_onboard_prompt_with_runtime, build_operate_prompt,
};
use runtree_core::resolver::get_default_env_name;

use runtree_daemon::client::{DaemonClient, DaemonConnectProbe};
use runtree_protocol::{
    DeploymentKey, ExitCode, LogQueryRequest, RepoContext, RuntreeError, RuntreeResult,
    ServiceScope, WorktreeInfo,
};

use crate::init;
use crate::output::{self, outln, print_json_ok_compact, should_emit_json};

/// Preserve the caller's targets when a command is copied into another shell.
pub(crate) struct CommandContext {
    pub(crate) prefix: String,
    state: Option<PathBuf>,
    pub(crate) explicit: Option<PathBuf>,
}

impl CommandContext {
    pub(crate) fn new(
        cwd: &Path,
        worktree: Option<&Path>,
        state: Option<&Path>,
        config: Option<&Path>,
    ) -> Self {
        let state = state.map(|path| cwd.join(path));
        let explicit = config.map(|path| cwd.join(path));
        let prefix =
            runtree_core::command::command_prefix(worktree, state.as_deref(), explicit.as_deref());
        Self {
            prefix,
            state,
            explicit,
        }
    }

    pub(crate) fn for_worktree(&self, worktree: &Path) -> String {
        runtree_core::command::command_prefix(
            Some(worktree),
            self.state.as_deref(),
            self.explicit.as_deref(),
        )
    }

    pub(crate) fn prompt(&self, body: String) -> String {
        if self.prefix == "runtree" {
            body
        } else {
            format!(
                "Use `{}` as the command prefix for every runtree command below.\n\n{body}",
                self.prefix
            )
        }
    }
}

pub(crate) fn with_config_context(
    loaded: &runtree_core::config::LoadedConfig,
    mut prompt: String,
) -> String {
    if loaded.selection.merged() {
        prompt.push_str(&format!(
            "\nPersonal changes from `{}` take precedence over the project's settings in `{}`.",
            loaded.selection.paths.personal.display(),
            loaded.selection.paths.repository.display()
        ));
    }
    prompt
}

pub(crate) async fn build_onboard_prompt(
    root: &Path,
    path: &Path,
    wt: &WorktreeInfo,
    loaded: &runtree_core::config::LoadedConfig,
) -> String {
    let cfg = &loaded.config;
    let runtime = match DaemonClient::try_connect_probe().await {
        Ok(DaemonConnectProbe::Connected(mut c)) => c
            .list_panes()
            .await
            .ok()
            .map(|panes| RuntimeSnapshot::capture(cfg, &root.to_string_lossy(), &panes, &[])),
        Ok(DaemonConnectProbe::NotRunning) => Some(RuntimeSnapshot::capture(
            cfg,
            &root.to_string_lossy(),
            &[],
            &[],
        )),
        _ => None,
    };
    with_config_context(
        loaded,
        build_onboard_prompt_with_runtime(
            root,
            path,
            wt,
            cfg,
            &loaded.config_path,
            runtime.as_ref(),
        ),
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn handle_prompt_cmd(
    ctx: &RepoContext,
    commands: &CommandContext,
    kind: &str,
    service: Option<&str>,
    wt: &WorktreeInfo,
    env_name: Option<&str>,
    explicit_id: Option<&str>,
    copy: bool,
    compact: bool,
    json_flag: bool,
) -> RuntreeResult<ExitCode> {
    let repo_root = PathBuf::from(&ctx.repo_root);
    let wt_path = PathBuf::from(&wt.path);
    let explicit_cfg = commands.explicit.as_deref();

    let mut configuration = None;
    let prompt_text = match kind.to_ascii_lowercase().as_str() {
        "setup" => {
            let report = ConfigPaths::inspect(&wt_path, &repo_root, explicit_cfg)?.report;
            let prompt = init::setup_prompt(&wt_path, &ctx.repo_name, &report);
            configuration = Some(report);
            prompt
        }
        "onboard" | "onboarding" => {
            let loaded = load_config(&wt_path, &repo_root, explicit_cfg)?;
            build_onboard_prompt(&repo_root, &wt_path, wt, &loaded).await
        }
        "operate" | "instructions" => {
            let loaded = load_config(&wt_path, &repo_root, explicit_cfg)?;
            with_config_context(
                &loaded,
                build_operate_prompt(&loaded.config, &loaded.config_path),
            )
        }
        "debug" => {
            let loaded = load_config(&wt_path, &repo_root, explicit_cfg)?;
            let raw_env = env_name
                .map(str::to_string)
                .unwrap_or_else(|| get_default_env_name(&loaded.config));
            let env = if !raw_env.is_empty() {
                runtree_core::composition::catalog(&loaded.config)
                    .resolve(&raw_env)?
                    .key()
            } else if explicit_id.is_some() {
                String::new()
            } else {
                return Err(RuntreeError::new("SELECTION_REQUIRED", "Choose a run to debug.", ExitCode::InvalidArgs)
                    .with_hint("Use `runtree status --active` then `runtree prompt debug --id <id>` or supply --select service=environment."));
            };
            let run_id = explicit_id.map(str::to_string).unwrap_or_else(|| {
                runtree_core::composition::run_id(&ctx.repo_root, &wt.path, &env)
            });

            let mut client_opt = DaemonClient::try_connect().await?;
            let (info, panes, routes) = match client_opt.as_mut() {
                Some(c) => (
                    c.ping().await.ok(),
                    c.list_panes().await.unwrap_or_default(),
                    c.list_routes().await.unwrap_or_default(),
                ),
                None => (None, vec![], vec![]),
            };
            let status_json = if !env.is_empty() {
                let snap = build_workspace_snapshot(
                    ctx,
                    explicit_cfg,
                    info.as_ref(),
                    &panes,
                    &routes,
                    &StatusSnapshotFilter {
                        worktree_path: Some(wt.path.clone()),
                        env_name: Some(env.clone()),
                        ..Default::default()
                    },
                )?;
                if compact {
                    let deployments: Vec<serde_json::Value> = snap
                        .status
                        .worktrees
                        .iter()
                        .flat_map(|w| w.deployments.iter())
                        .map(crate::status::build_compact_deployment_json)
                        .collect();
                    let compact_val = if deployments.len() == 1 {
                        deployments.into_iter().next().unwrap_or_else(|| json!({}))
                    } else {
                        json!({
                            "runId": run_id,
                            "worktree": wt.slug,
                            "deployments": deployments,
                        })
                    };
                    serde_json::to_string(&compact_val).unwrap_or_default()
                } else {
                    serde_json::to_string_pretty(&snap.status).unwrap_or_default()
                }
            } else if compact {
                serde_json::to_string(&json!({
                    "runId": run_id,
                    "worktree": wt.slug,
                }))
                .unwrap_or_default()
            } else {
                serde_json::to_string_pretty(&json!({
                    "runId": run_id,
                    "worktree": wt.slug,
                }))
                .unwrap_or_default()
            };

            let recent_logs = if let Some(c) = client_opt.as_mut() {
                let run_key = DeploymentKey::new(&ctx.repo_root, &env, &wt.path, ServiceScope::Run);
                let svcs: Vec<String> = service.map(|s| vec![s.to_string()]).unwrap_or_default();
                let mut sections = Vec::new();
                if let Ok(summary) = c
                    .summarize_logs(run_key.clone(), Some(run_id.clone()), None)
                    .await
                {
                    let mut sum_lines = vec![format!(
                        "# summary run={} cursor={}{}",
                        summary.run_id,
                        summary.cursor,
                        if summary.retained_after_rollback {
                            " rolled-back"
                        } else {
                            ""
                        }
                    )];
                    for s in &summary.services {
                        let state = format!("{:?}", s.state).to_ascii_lowercase();
                        if let Some(cap) = s.on_demand_logs {
                            let modes = match (cap.pull, cap.stream) {
                                (true, true) => "pull,stream",
                                (true, false) => "pull",
                                (false, true) => "stream",
                                (false, false) => "none",
                            };
                            sum_lines.push(format!(
                                "{} state={state} logs=on-demand ({modes})",
                                s.service
                            ));
                            continue;
                        }
                        let exit_part = s
                            .exit_code
                            .map(|code| format!(" exit={code}"))
                            .unwrap_or_default();
                        let health_part = s
                            .health
                            .map(|h| format!(" health={}", format!("{h:?}").to_ascii_lowercase()))
                            .unwrap_or_default();
                        sum_lines.push(format!(
                            "{} state={state}{exit_part} gen={} lines={} evicted={} last10s={}{health_part}",
                            s.service,
                            s.generation,
                            s.buffered_lines,
                            s.evicted_lines,
                            s.lines_last_10s
                        ));
                    }
                    if summary.proxy.counts.errors > 0 {
                        sum_lines.push(format!(
                            "proxy errors={} (4xx={} 5xx={})",
                            summary.proxy.counts.errors,
                            summary.proxy.counts.s4xx,
                            summary.proxy.counts.s5xx
                        ));
                    }
                    sections.push(sum_lines.join("\n"));
                }
                if let Ok(resp) = c
                    .query_logs(LogQueryRequest {
                        key: run_key,
                        run_id: Some(run_id.clone()),
                        services: svcs,
                        lines: Some(if compact { 25 } else { 60 }),
                        max_bytes: if compact { 8 * 1024 } else { 16 * 1024 },
                        include_proxy: true,
                        include_lifecycle: true,
                        collapse: true,
                        ..Default::default()
                    })
                    .await
                    && !resp.events.is_empty()
                {
                    let lines: Vec<String> = resp
                        .events
                        .iter()
                        .map(output::format_observation_event_text)
                        .collect();
                    sections.push(lines.join("\n"));
                }
                (!sections.is_empty()).then(|| sections.join("\n\n"))
            } else {
                None
            };

            build_debug_prompt(
                &ctx.repo_name,
                &wt.path,
                &env,
                &run_id,
                service,
                &status_json,
                recent_logs.as_deref(),
            )
        }
        other => {
            return Err(RuntreeError::new(
                "INVALID_PROMPT_KIND",
                format!(
                    "Unknown prompt kind \"{other}\"; expected \"setup\", \"onboard\", \"operate\", or \"debug\""
                ),
                ExitCode::InvalidArgs,
            ));
        }
    };

    let prompt_text = commands.prompt(prompt_text);
    let copied_via = if copy {
        copy_to_clipboard_with_options(&prompt_text, !should_emit_json(json_flag)).ok()
    } else {
        None
    };

    if should_emit_json(json_flag) {
        let mut payload = json!({
            "kind": kind,
            "copied": copied_via.is_some(),
            "clipboardTool": copied_via,
            "prompt": prompt_text,
        });
        if compact {
            payload["compact"] = json!(true);
        }
        if let Some(report) = configuration {
            payload["configuration"] = json!(report);
            if explicit_cfg.is_none() {
                let prefix = &commands.prefix;
                payload["commands"] = json!({
                    "repository": format!("{prefix} init --json"),
                    "personal": format!("{prefix} init --personal --json"),
                    "override": format!("{prefix} init --personal --mode override --json"),
                    "copy": format!("{prefix} init --personal --from-repo --json"),
                });
            }
        }
        print_json_ok_compact(payload, &[], compact);
    } else if copy {
        match copied_via {
            Some(tool) => outln!("✓ Copied `{kind}` prompt to clipboard via {tool}."),
            None => outln!("{prompt_text}"),
        }
    } else {
        outln!("{prompt_text}");
    }
    Ok(ExitCode::Ok)
}
