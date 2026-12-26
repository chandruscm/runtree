use std::path::PathBuf;

use runtree_core::opener::open_link_with_preferences;
use runtree_core::resolver::{contains_unallocated_port, resolve_task};
use runtree_core::worktrees::{HydrateOptions, hydrate_worktree, register_worktree_metadata};
use runtree_daemon::client::DaemonClient;
use runtree_daemon::live::resolve_service_context;
use runtree_daemon::orchestrator::{
    StartOptions, StopOptions, collect_caller_env, execute_task, restart_service_or_deployment,
    start_deployment, stop_all_deployments, stop_selection,
};
use runtree_protocol::{
    ConfirmMode, CreateSplitRequest, ExitCode, RuntreeConfig, RuntreeError, RuntreeResult,
    ServiceScope, WorktreeInfo,
};

use super::{BgOutcome, WorkspaceApp};
use crate::ui::{ActiveModal, ToolbarAction};

pub(super) fn deny_all_message(subject: &str, source: Option<&str>) -> String {
    match source {
        Some(src) => format!(
            "Blocked by machine policy (`policy.confirmMode: deny-all` in {src}): {subject} requires confirmation."
        ),
        None => format!(
            "Blocked by machine policy (`policy.confirmMode: deny-all`): {subject} requires confirmation."
        ),
    }
}

async fn verify_live_confirm_mode(subject: &str) -> RuntreeResult<()> {
    let machine = tokio::task::spawn_blocking(runtree_core::config::load_machine_config)
        .await
        .map_err(|e| {
            RuntreeError::new(
                "MACHINE_CONFIG_ERROR",
                format!("Failed reloading machine config: {e}"),
                ExitCode::GeneralError,
            )
        })??;
    if machine.confirm_mode == ConfirmMode::DenyAll {
        return Err(RuntreeError::new(
            "CONFIRMATION_DENIED",
            deny_all_message(subject, machine.confirm_mode_source.as_deref()),
            ExitCode::ConfirmationRequired,
        ));
    }
    Ok(())
}

pub(super) fn diagnostic_text(error: &RuntreeError) -> String {
    let mut text = error.to_string();
    if let Some(hint) = &error.hint {
        text.push_str("\n\n");
        text.push_str(hint);
    }
    let output = error.diagnostic_output();
    if !output.is_empty() {
        text.push_str("\n\n");
        text.push_str(&output);
    }
    text
}

pub(super) fn action_failure(error: RuntreeError) -> BgOutcome {
    if error.code == "VERIFY_FAILED"
        || error.code.starts_with("TASK_")
        || error.code.starts_with("SERVICE_")
    {
        BgOutcome::Diagnostic(diagnostic_text(&error))
    } else {
        BgOutcome::ActionError(error.message)
    }
}

pub(super) enum RunAction {
    Task(String),
    Open(String),
    Split(String, usize),
}

impl WorkspaceApp {
    // Snapshots are for display only: they contain redacted links and never fetch
    // dynamic inputs. Resolve live values only for the action the user requested.
    pub(super) fn launch_action(
        &mut self,
        config: RuntreeConfig,
        worktree: WorktreeInfo,
        selection: String,
        action: RunAction,
    ) {
        let repo = self.ctx.repo_root.clone();
        let tx = self.bg_tx.clone();
        self.busy_label = Some(match &action {
            RunAction::Task(id) => format!("Running task `{id}`..."),
            RunAction::Open(id) => format!("Opening `{id}`..."),
            RunAction::Split(id, _) => format!("Opening shell in `{id}`..."),
        });
        tokio::spawn(async move {
            let result: RuntreeResult<String> = async {
                let cat = runtree_core::composition::catalog(&config);
                let plan = cat.resolve(&selection)?;
                if plan.key() != selection {
                    return Err(RuntreeError::new(
                        "RUN_CONFIG_CHANGED",
                        "Dependencies changed. Review the selection before continuing.",
                        ExitCode::Conflict,
                    ));
                }
                match &action {
                    RunAction::Task(id) if !cat.task_protected(&selection, id).is_empty() => {
                        verify_live_confirm_mode(&format!("running task `{id}`")).await?;
                    }
                    RunAction::Split(id, _) if !plan.protected.is_empty() => {
                        verify_live_confirm_mode(&format!("opening shell in `{id}`")).await?;
                    }
                    RunAction::Open(id) if !plan.protected.is_empty() => {
                        verify_live_confirm_mode(&format!("opening `{id}`")).await?;
                    }
                    _ => {}
                }
                let configured = !matches!(action, RunAction::Split(..));
                let resolved = resolve_service_context(
                    &config,
                    &repo,
                    &worktree,
                    &selection,
                    false,
                    configured,
                )
                .await?;
                match action {
                    RunAction::Task(id) => {
                        let task = resolve_task(&config, &resolved, &id)?;
                        let result = execute_task(&task).await?;
                        Ok(format!(
                            "Task `{id}` {} ({}ms)",
                            result.status, result.duration_ms
                        ))
                    }
                    RunAction::Open(id) => {
                        use runtree_core::opener::OpenOutcome;
                        let link = resolved.links.iter().find(|l| l.id == id).ok_or_else(|| {
                            RuntreeError::new(
                                "LINK_NOT_FOUND",
                                format!("Unknown link `{id}`"),
                                ExitCode::NotFound,
                            )
                        })?;
                        if contains_unallocated_port(&link.url) {
                            return Err(RuntreeError::new(
                                "SERVICE_NOT_RUNNING",
                                format!(
                                    "Start service before opening {id} (dynamic port not allocated yet)"
                                ),
                                ExitCode::NotFound,
                            ));
                        }
                        let url = resolved.sensitive.redact_http_target(&link.url);
                        let raw_url = link.url.clone();
                        let link_app = link.app.clone();
                        let open_prefs = config.open.clone();
                        let sensitive = resolved.sensitive.clone();
                        let outcome = tokio::task::spawn_blocking(move || {
                            let outcome = open_link_with_preferences(
                                &raw_url,
                                link_app.as_deref(),
                                open_prefs.as_ref(),
                            )
                            .map_err(|e| sensitive.redact_error(e))?;
                            let copied = matches!(
                                outcome,
                                OpenOutcome::PrintOnly | OpenOutcome::AppFallback { .. }
                            ) && runtree_core::clipboard::copy_to_clipboard_with_options(
                                &raw_url, false,
                            )
                            .is_ok();
                            Ok::<_, RuntreeError>((outcome, copied))
                        })
                        .await
                        .map_err(|e| {
                            RuntreeError::new(
                                "OPEN_FAILED",
                                format!("Link opener task failed: {e}"),
                                ExitCode::GeneralError,
                            )
                        })??;
                        Ok(match outcome {
                            (OpenOutcome::Launched, _) => format!("Opened {id} ({url})"),
                            (OpenOutcome::HeadlessFallback, _) => {
                                format!("Headless — open {id}: {url}")
                            }
                            (OpenOutcome::PrintOnly | OpenOutcome::AppFallback { .. }, true) => {
                                format!("Copied {id} URL: {url}")
                            }
                            (OpenOutcome::PrintOnly | OpenOutcome::AppFallback { .. }, false) => {
                                format!("{id}: {url}")
                            }
                        })
                    }
                    RunAction::Split(id, number) => {
                        let svc = resolved
                            .services
                            .iter()
                            .find(|s| s.id == id && s.managed)
                            .ok_or_else(|| {
                                RuntreeError::new(
                                    "SERVICE_NOT_MANAGED",
                                    format!("No managed service `{id}`"),
                                    ExitCode::Conflict,
                                )
                            })?;
                        let (caller_path, caller_env) = collect_caller_env(svc, &[]);
                        let deployment_id = match svc.scope {
                            ServiceScope::Repository => {
                                runtree_core::resolver::make_shared_deployment_id(
                                    &resolved.project,
                                    &svc.environment,
                                )
                            }
                            ServiceScope::Run => resolved.deployment_id.clone(),
                            ServiceScope::Worktree => runtree_core::composition::run_id(
                                &resolved.repo_root,
                                &resolved.worktree.path,
                                &svc.environment,
                            ),
                        };
                        let mut client = DaemonClient::connect_or_spawn().await?;
                        let sensitive = resolved.sensitive.relevant_to(&format!(
                            "{}\n{}",
                            svc.env.values().cloned().collect::<Vec<_>>().join("\n"),
                            caller_env.values().cloned().collect::<Vec<_>>().join("\n"),
                        ));
                        let pane = client
                            .create_split(CreateSplitRequest {
                                sensitive,
                                deployment_id,
                                repo_root: repo,
                                worktree_slug: worktree.slug,
                                worktree_path: worktree.path,
                                env_name: resolved.service_key(svc).env_name,
                                service_id: id,
                                scope: svc.scope,
                                name: format!("shell-{number}"),
                                cwd: svc.cwd.clone(),
                                command: None,
                                env: svc.env.clone(),
                                caller_path,
                                caller_env,
                                cols: 80,
                                rows: 24,
                            })
                            .await?;
                        Ok(format!("Opened split `{}`", pane.name))
                    }
                }
            }
            .await;
            let _ = tx.send(match result {
                Ok(message) => BgOutcome::ActionDone {
                    message,
                    refresh: true,
                },
                Err(e) => action_failure(e),
            });
        });
    }

    pub(super) fn trigger_toolbar_action(&mut self, action: ToolbarAction) {
        if self.loaded_config().is_none()
            && !matches!(action, ToolbarAction::StopAll | ToolbarAction::Stop)
        {
            self.status_message = "Select a configured worktree first".into();
            return;
        }

        match action {
            ToolbarAction::Start => {
                if let (Some(loaded), Some(group)) =
                    (self.loaded_config(), self.selected_worktree())
                {
                    let composer = crate::composer::Composer::workspace(
                        &loaded.config,
                        &group.worktree,
                        None,
                        self.explicit_config.as_deref(),
                    );
                    self.modal = ActiveModal::Compose(composer);
                }
            }
            ToolbarAction::Stop => {
                if let (Some(wg), Some(dep)) =
                    (self.selected_worktree(), self.selected_deployment())
                {
                    let ctx_c = self.ctx.clone();
                    let wt_c = wg.worktree.clone();
                    let env_c = dep.env_name.clone();
                    let tx = self.bg_tx.clone();
                    self.busy_label = Some(format!("Stopping {} ({})...", wt_c.slug, env_c));
                    tokio::spawn(async move {
                        match stop_selection(&ctx_c, &wt_c, &env_c, None, &StopOptions::default())
                            .await
                        {
                            Ok(_) => {
                                let _ = tx.send(BgOutcome::ActionDone {
                                    message: format!("Stopped {} ({})", wt_c.slug, env_c),
                                    refresh: true,
                                });
                            }
                            Err(e) => {
                                let _ = tx.send(BgOutcome::ActionError(e.message));
                            }
                        }
                    });
                }
            }
            ToolbarAction::Restart => {
                enum RestartAction {
                    Changed,
                    Denied(String),
                    Confirm {
                        plan: runtree_core::composition::Composition,
                        svc_id: Option<String>,
                        worktree_path: String,
                    },
                    Run {
                        worktree: WorktreeInfo,
                        env_name: String,
                        svc_id: Option<String>,
                        config: Box<RuntreeConfig>,
                        config_path: PathBuf,
                    },
                }
                let action = self.selected_worktree().and_then(|wg| {
                    let dep = wg.deployments.get(self.selected_dep_idx)?;
                    let loaded = self.configs.get(&wg.worktree.path)?;
                    let svc_id = dep
                        .services
                        .get(self.selected_svc_idx)
                        .map(|s| s.id.clone());
                    let Ok(plan) =
                        runtree_core::composition::catalog(&loaded.config).resolve(&dep.env_name)
                    else {
                        return Some(RestartAction::Changed);
                    };
                    if plan.protected.is_empty() {
                        Some(RestartAction::Run {
                            worktree: wg.worktree.clone(),
                            env_name: dep.env_name.clone(),
                            svc_id,
                            config: Box::new(loaded.config.clone()),
                            config_path: loaded.config_path.clone(),
                        })
                    } else if loaded.machine.confirm_mode == ConfirmMode::DenyAll {
                        Some(RestartAction::Denied(deny_all_message(
                            &format!("restarting `{}`", dep.env_name),
                            loaded.machine.confirm_mode_source.as_deref(),
                        )))
                    } else {
                        Some(RestartAction::Confirm {
                            plan,
                            svc_id,
                            worktree_path: wg.worktree.path.clone(),
                        })
                    }
                });
                match action {
                    Some(RestartAction::Changed) => {
                        self.status_message =
                            "Dependencies changed. Stop this run and start the new selection."
                                .into();
                    }
                    Some(RestartAction::Denied(msg)) => {
                        self.status_message = msg;
                    }
                    Some(RestartAction::Confirm {
                        plan,
                        svc_id,
                        worktree_path,
                    }) => {
                        self.modal = ActiveModal::ConfirmEnv {
                            confirmation: Default::default(),
                            plan,
                            restart: Some(svc_id),
                            editor: None,
                            worktree: worktree_path,
                        };
                    }
                    Some(RestartAction::Run {
                        worktree,
                        env_name,
                        svc_id,
                        config,
                        config_path,
                    }) => {
                        self.launch_restart(*config, config_path, worktree, env_name, svc_id);
                    }
                    None => {}
                }
            }
            ToolbarAction::Task => {
                self.modal = ActiveModal::TaskPicker {
                    selected: 0,
                    scroll: 0,
                };
            }
            ToolbarAction::Open => {
                self.modal = ActiveModal::LinkPicker {
                    selected: 0,
                    scroll: 0,
                };
            }
            ToolbarAction::AddSplit => {
                let split_action = self.selected_worktree().and_then(|wg| {
                    let dep = wg.deployments.get(self.selected_dep_idx)?;
                    let loaded = self.configs.get(&wg.worktree.path)?;
                    let svc_st = dep.services.get(self.selected_svc_idx)?;
                    if svc_st.origin != runtree_protocol::ServiceOrigin::Runtree {
                        return Some(Err(()));
                    }
                    Some(Ok((
                        svc_st.id.clone(),
                        svc_st.panes.len() + 1,
                        wg.worktree.clone(),
                        dep.env_name.clone(),
                        loaded.config.clone(),
                    )))
                });
                match split_action {
                    Some(Err(())) => {
                        self.status_message =
                            "Choose a service started by runtree to open a shell".into();
                    }
                    Some(Ok((svc_id, split_num, worktree, env_name, config))) => {
                        self.launch_action(
                            config,
                            worktree,
                            env_name,
                            RunAction::Split(svc_id, split_num),
                        );
                    }
                    None => {}
                }
            }
            ToolbarAction::Zoom => {
                self.zoomed = !self.zoomed;
                self.status_message = if self.zoomed {
                    "Zoomed focused pane".into()
                } else {
                    "Restored split layout".into()
                };
            }
            ToolbarAction::Compare => {
                self.compare_mode = !self.compare_mode;
                self.status_message = if self.compare_mode {
                    "Compare mode ON (press ] to cycle right service)".into()
                } else {
                    "Compare mode OFF".into()
                };
            }
            ToolbarAction::NewWorktree => {
                self.modal = ActiveModal::NewWorktree {
                    input: String::new(),
                };
            }
            ToolbarAction::StopAll => {
                let ctx_c = self.ctx.clone();
                let tx = self.bg_tx.clone();
                self.busy_label = Some("Stopping all runs...".into());
                tokio::spawn(async move {
                    match stop_all_deployments(&ctx_c, None, &StopOptions::default()).await {
                        Ok(list) => {
                            let _ = tx.send(BgOutcome::ActionDone {
                                message: format!("Stopped {} active run(s)", list.len()),
                                refresh: true,
                            });
                        }
                        Err(e) => {
                            let _ = tx.send(BgOutcome::ActionError(e.message));
                        }
                    }
                });
            }
        }
    }

    pub(super) fn launch_restart(
        &mut self,
        config: RuntreeConfig,
        config_path: PathBuf,
        worktree: WorktreeInfo,
        env_name: String,
        svc_id: Option<String>,
    ) {
        let ctx_c = self.ctx.clone();
        let tx = self.bg_tx.clone();
        let label = svc_id.as_deref().unwrap_or("run").to_string();
        self.busy_label = Some(format!("Restarting {label}..."));
        let svc_list: Vec<String> = svc_id.into_iter().collect();
        tokio::spawn(async move {
            if runtree_core::composition::catalog(&config)
                .resolve(&env_name)
                .is_ok_and(|plan| !plan.protected.is_empty())
                && let Err(e) = verify_live_confirm_mode(&format!("restarting `{env_name}`")).await
            {
                let _ = tx.send(action_failure(e));
                return;
            }
            match restart_service_or_deployment(
                &ctx_c,
                &config,
                &config_path,
                &worktree,
                &env_name,
                &svc_list,
                true,
            )
            .await
            {
                Ok(_) => {
                    let _ = tx.send(BgOutcome::ActionDone {
                        message: format!("Restarted {label}"),
                        refresh: true,
                    });
                }
                Err(e) => {
                    let _ = tx.send(action_failure(e));
                }
            }
        });
    }

    pub(super) fn launch_start(
        &mut self,
        config: RuntreeConfig,
        config_path: PathBuf,
        worktree: WorktreeInfo,
        plan: runtree_core::composition::Composition,
    ) {
        let ctx_c = self.ctx.clone();
        let env_c = plan.key();
        let tx = self.bg_tx.clone();
        let label = format!("Starting {} ({})...", worktree.slug, env_c);
        self.busy_label = Some(label.clone());
        self.status_message = label;
        tokio::spawn(async move {
            if !plan.protected.is_empty()
                && let Err(e) = verify_live_confirm_mode(&format!("starting `{env_c}`")).await
            {
                let _ = tx.send(action_failure(e));
                return;
            }
            if config.worktree.auto_hydrate {
                let h_ctx = ctx_c.clone();
                let h_cfg = config.clone();
                let h_path = config_path.clone();
                let h_wt = worktree.clone();
                let hyd_res = tokio::task::spawn_blocking(move || {
                    hydrate_worktree(
                        &h_ctx,
                        &h_cfg,
                        Some(h_path.as_path()),
                        &h_wt,
                        &HydrateOptions::default(),
                    )
                })
                .await;
                match hyd_res {
                    Ok(Ok(_)) => {}
                    Ok(Err(e)) => {
                        let _ = tx.send(BgOutcome::ActionError(e.message));
                        return;
                    }
                    Err(e) => {
                        let _ = tx.send(BgOutcome::ActionError(e.to_string()));
                        return;
                    }
                }
            } else if !worktree.is_main {
                let r_ctx = ctx_c.clone();
                let r_cfg = config.clone();
                let r_path = config_path.clone();
                let r_wt = worktree.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    register_worktree_metadata(&r_ctx, &r_cfg, Some(r_path.as_path()), &r_wt);
                })
                .await;
            }

            if let Err(e) = runtree_daemon::orchestrator::preflight_start_fixed_ports(
                &ctx_c, &config, &worktree, &plan, false,
            )
            .await
            {
                let _ = tx.send(action_failure(e));
                return;
            }
            let prepared = match runtree_daemon::orchestrator::prepare_with_progress(
                &ctx_c,
                &config,
                &worktree,
                &plan,
                true,
                |id, status| {
                    let _ = tx.send(BgOutcome::TaskProgress(format!("{id} · {status}")));
                },
            )
            .await
            {
                Ok(tasks) => tasks,
                Err(e) => {
                    let _ = tx.send(action_failure(e));
                    return;
                }
            };
            let _ = tx.send(BgOutcome::TaskProgress(format!(
                "Starting {}",
                worktree.slug
            )));
            match start_deployment(
                &ctx_c,
                &config,
                prepared,
                &worktree,
                &env_c,
                &StartOptions {
                    wait_ready: true,
                    run_tasks: true,
                    run_verify: true,
                    no_reuse: false,
                    proxy_override: None,
                    tls_override: None,
                    preset: plan.preset,
                    env_passthrough: vec![],
                    progress: Default::default(),
                    refresh_env: false,
                },
            )
            .await
            {
                Ok(res) => {
                    let _ = tx.send(BgOutcome::Started {
                        path: worktree.path,
                        message: format!(
                            "Started {} · {} — {} selected · {} readiness checks passed{}",
                            res.worktree_slug,
                            res.deployment_id,
                            res.services.len(),
                            res.services
                                .iter()
                                .filter(|s| s.observation.readiness == Some("passed"))
                                .count(),
                            res.tasks_ran
                                .iter()
                                .map(|t| format!(" · {} {}", t.task_id, t.status))
                                .collect::<String>()
                        ),
                        id: res.deployment_id,
                    });
                }
                Err(e) => {
                    let _ = tx.send(action_failure(e));
                }
            }
        });
    }
}
