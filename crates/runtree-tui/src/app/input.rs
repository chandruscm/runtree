use std::path::PathBuf;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use runtree_core::worktrees::create_worktree_with_machine_base_dir;
use runtree_daemon::client::DaemonClient;
use runtree_protocol::{ConfirmMode, PaneInfo, RuntreeConfig};

use super::actions::{RunAction, deny_all_message, diagnostic_text};
use super::{BgOutcome, TerminalGuard, WorkspaceApp, send_pane_input};
use crate::input::{encode_key_event, is_exit_input_mode};
use crate::ui::{ActiveModal, FocusArea, HitRegions, ToolbarAction};

impl WorkspaceApp {
    pub(super) fn recompute_filter(&mut self) {
        let q = self.filter_text.trim().to_ascii_lowercase();
        self.filtered_wt_indices = self
            .snapshot
            .worktrees
            .iter()
            .enumerate()
            .filter(|(_, wg)| {
                q.is_empty()
                    || wg.worktree.slug.to_ascii_lowercase().contains(&q)
                    || wg
                        .worktree
                        .branch
                        .as_deref()
                        .unwrap_or("")
                        .to_ascii_lowercase()
                        .contains(&q)
            })
            .map(|(i, _)| i)
            .collect();
        if self.selected_wt_pos >= self.filtered_wt_indices.len() {
            self.selected_wt_pos = self.filtered_wt_indices.len().saturating_sub(1);
        }
    }

    pub(super) fn clamp_selections(&mut self) {
        if let Some(wg) = self
            .filtered_wt_indices
            .get(self.selected_wt_pos)
            .and_then(|&idx| self.snapshot.worktrees.get(idx))
        {
            if self.selected_dep_idx >= wg.deployments.len() {
                self.selected_dep_idx = wg.deployments.len().saturating_sub(1);
            }
            if let Some(dep) = wg.deployments.get(self.selected_dep_idx)
                && self.selected_svc_idx >= dep.services.len()
            {
                self.selected_svc_idx = dep.services.len().saturating_sub(1);
            }
        }
    }

    pub(super) fn sync_focused_pane(&mut self) {
        let panes: &[PaneInfo] = self
            .filtered_wt_indices
            .get(self.selected_wt_pos)
            .and_then(|&idx| self.snapshot.worktrees.get(idx))
            .and_then(|wg| wg.deployments.get(self.selected_dep_idx))
            .and_then(|d| d.services.get(self.selected_svc_idx))
            .map(|s| s.panes.as_slice())
            .unwrap_or(&[]);
        if panes.is_empty() {
            self.focused_pane_id = None;
            return;
        }
        if let Some(ref cur) = self.focused_pane_id
            && panes.iter().any(|p| &p.pane_id == cur)
        {
            return;
        }
        self.focused_pane_id = Some(panes[0].pane_id.clone());
    }

    pub(super) fn collect_visible_pane_ids(&self) -> Vec<String> {
        let Some(dep) = self.selected_deployment() else {
            return vec![];
        };
        let mut ids = Vec::new();
        if let Some(svc) = dep.services.get(self.selected_svc_idx) {
            for p in &svc.panes {
                ids.push(p.pane_id.clone());
            }
        }
        if self.compare_mode && dep.services.len() >= 2 {
            let right_idx = if self.compare_svc_idx == self.selected_svc_idx {
                (self.selected_svc_idx + 1) % dep.services.len()
            } else {
                self.compare_svc_idx % dep.services.len()
            };
            if let Some(p) = dep.services[right_idx].panes.first() {
                ids.push(p.pane_id.clone());
            }
        }
        ids
    }

    fn cycle_pane(&mut self, delta: isize) {
        let panes: &[PaneInfo] = self
            .filtered_wt_indices
            .get(self.selected_wt_pos)
            .and_then(|&idx| self.snapshot.worktrees.get(idx))
            .and_then(|wg| wg.deployments.get(self.selected_dep_idx))
            .and_then(|d| d.services.get(self.selected_svc_idx))
            .map(|s| s.panes.as_slice())
            .unwrap_or(&[]);
        if panes.is_empty() {
            return;
        }
        let cur_idx = self
            .focused_pane_id
            .as_deref()
            .and_then(|id| panes.iter().position(|p| p.pane_id == id))
            .unwrap_or(0) as isize;
        let next = (cur_idx + delta).rem_euclid(panes.len() as isize) as usize;
        self.focused_pane_id = Some(panes[next].pane_id.clone());
    }

    pub(super) fn handle_key_event(
        &mut self,
        key: KeyEvent,
        term_guard: &mut TerminalGuard,
        task_ids: &[(String, Option<String>)],
    ) -> bool {
        // 1. Modal input handling takes top priority
        if self.modal != ActiveModal::None {
            let filtering = matches!(self.modal, ActiveModal::Filter { .. });
            self.handle_modal_key(key, task_ids);
            if filtering {
                self.selected_dep_idx = 0;
                self.selected_svc_idx = 0;
                self.sync_focused_pane();
            }
            return false;
        }

        // 2. Terminal Input Mode: forward every keystroke directly to the focused PTY!
        if self.input_mode {
            if is_exit_input_mode(&key) {
                self.input_mode = false;
                self.status_message = "Back to workspace controls".into();
                return false;
            }
            // Allow Shift+PageUp / Shift+PageDown for local scrollback even while typing
            if key.modifiers.contains(KeyModifiers::SHIFT)
                && let Some(ref pid) = self.focused_pane_id
                && let Some(buf) = self.pane_buffers.get_mut(pid)
            {
                if key.code == KeyCode::PageUp {
                    buf.scroll_up(10);
                    return false;
                }
                if key.code == KeyCode::PageDown {
                    buf.scroll_down(10);
                    return false;
                }
            }
            if let Some(ref pid) = self.focused_pane_id
                && let Some(bytes) = encode_key_event(&key)
            {
                if let Some(buf) = self.pane_buffers.get_mut(pid) {
                    buf.reset_scroll();
                }
                send_pane_input(&self.rpc_tx, pid, &bytes);
            }
            return false;
        }

        // 3. Global Ctrl+C or `q` quits TUI cleanly (leaving daemon + services running)
        if (key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c'))
            || key.code == KeyCode::Char('q')
        {
            return true;
        }

        // 4. Workspace Navigation Mode
        match key.code {
            KeyCode::Tab => {
                self.focus = match self.focus {
                    FocusArea::Worktrees => FocusArea::Services,
                    FocusArea::Services => FocusArea::Pane,
                    FocusArea::Pane => FocusArea::Worktrees,
                };
            }
            KeyCode::Up | KeyCode::Char('k') => match self.focus {
                FocusArea::Worktrees => {
                    self.selected_wt_pos = self.selected_wt_pos.saturating_sub(1);
                    self.selected_dep_idx = 0;
                    self.selected_svc_idx = 0;
                    self.sync_focused_pane();
                }
                FocusArea::Services => {
                    self.selected_svc_idx = self.selected_svc_idx.saturating_sub(1);
                    self.sync_focused_pane();
                }
                FocusArea::Pane => {
                    if let Some(ref pid) = self.focused_pane_id
                        && let Some(buf) = self.pane_buffers.get_mut(pid)
                    {
                        buf.scroll_up(3);
                    }
                }
            },
            KeyCode::Down | KeyCode::Char('j') => match self.focus {
                FocusArea::Worktrees => {
                    if self.selected_wt_pos + 1 < self.filtered_wt_indices.len() {
                        self.selected_wt_pos += 1;
                        self.selected_dep_idx = 0;
                        self.selected_svc_idx = 0;
                        self.sync_focused_pane();
                    }
                }
                FocusArea::Services => {
                    let svc_len = self
                        .selected_deployment()
                        .map(|d| d.services.len())
                        .unwrap_or(0);
                    if self.selected_svc_idx + 1 < svc_len {
                        self.selected_svc_idx += 1;
                        self.sync_focused_pane();
                    }
                }
                FocusArea::Pane => {
                    if let Some(ref pid) = self.focused_pane_id
                        && let Some(buf) = self.pane_buffers.get_mut(pid)
                    {
                        buf.scroll_down(3);
                    }
                }
            },
            KeyCode::Left | KeyCode::Char('h') => {
                if self.focus == FocusArea::Pane {
                    self.cycle_pane(-1);
                } else {
                    self.selected_svc_idx = self.selected_svc_idx.saturating_sub(1);
                    self.sync_focused_pane();
                }
            }
            KeyCode::Right | KeyCode::Char('l') => {
                if self.focus == FocusArea::Pane {
                    self.cycle_pane(1);
                } else {
                    let svc_len = self
                        .selected_deployment()
                        .map(|d| d.services.len())
                        .unwrap_or(0);
                    if self.selected_svc_idx + 1 < svc_len {
                        self.selected_svc_idx += 1;
                        self.sync_focused_pane();
                    }
                }
            }
            KeyCode::PageUp => {
                if let Some(ref pid) = self.focused_pane_id
                    && let Some(buf) = self.pane_buffers.get_mut(pid)
                {
                    buf.scroll_up(15);
                }
            }
            KeyCode::PageDown => {
                if let Some(ref pid) = self.focused_pane_id
                    && let Some(buf) = self.pane_buffers.get_mut(pid)
                {
                    buf.scroll_down(15);
                }
            }
            KeyCode::Enter | KeyCode::Char('i') => {
                if self.focused_pane_id.is_some() {
                    self.focus = FocusArea::Pane;
                    self.input_mode = true;
                    self.status_message =
                        "Typing in the terminal · Ctrl+\\ returns to the workspace".into();
                }
            }
            KeyCode::Char('e') => {
                if let Some(&idx) = self.filtered_wt_indices.get(self.selected_wt_pos) {
                    let count = self.snapshot.worktrees[idx].deployments.len();
                    self.selected_dep_idx = (self.selected_dep_idx + 1) % count.max(1);
                    self.selected_svc_idx = 0;
                    self.sync_focused_pane();
                }
            }
            KeyCode::Char('w') => {
                if let Some(ref pid) = self.focused_pane_id {
                    let pane_id = pid.clone();
                    let tx = self.bg_tx.clone();
                    tokio::spawn(async move {
                        if let Ok(mut c) = DaemonClient::connect_or_spawn().await {
                            match c.close_pane(&pane_id).await {
                                Ok(()) => {
                                    let _ = tx.send(BgOutcome::ActionDone {
                                        message: "Closed split pane".into(),
                                        refresh: true,
                                    });
                                }
                                Err(e) => {
                                    let _ = tx.send(BgOutcome::ActionError(e.message));
                                }
                            }
                        }
                    });
                }
            }
            KeyCode::Char(']') => {
                let svc_len = self
                    .selected_deployment()
                    .map(|d| d.services.len())
                    .unwrap_or(1)
                    .max(1);
                self.compare_svc_idx = (self.compare_svc_idx + 1) % svc_len;
            }
            KeyCode::Char('m') => {
                self.mouse_enabled = !self.mouse_enabled;
                term_guard.set_mouse(self.mouse_enabled);
                self.status_message = if self.mouse_enabled {
                    "Mouse controls on · Click a pane to type or scroll".into()
                } else {
                    "Mouse controls off · Select text to copy it".into()
                };
            }
            KeyCode::Char('/') => {
                self.modal = ActiveModal::Filter {
                    input: self.filter_text.clone(),
                    original: self.filter_text.clone(),
                };
            }
            KeyCode::Char('?') => {
                self.modal = ActiveModal::Help(0);
            }
            KeyCode::Char('d') if self.busy_label.is_none() => {
                if let Some(dep) = self.selected_deployment() {
                    let mut text = dep.deployment_id.clone();
                    let mut runner = None;
                    if let Some(svc) = dep.services.get(self.selected_svc_idx) {
                        text.push_str(&format!(
                            "\n{}={} · {}",
                            svc.id,
                            svc.environment,
                            svc.state.as_str()
                        ));
                        if let Some(pane) = svc.runner() {
                            runner = Some(pane.pane_id.clone());
                            if !pane.running
                                && let Some(code) = pane.exit_code
                            {
                                text.push_str(&format!(" · exit {code}"));
                            }
                        }
                        if let Some(health) = svc.health {
                            text.push_str(&format!("\nHealth: {health:?}"));
                        }
                        if let Some(reason) = &svc.last_health_error {
                            text.push_str(&format!("\n{reason}"));
                        }
                    }
                    for task in dep.tasks.values() {
                        if let Some(error) = &task.failure {
                            text.push_str("\n\n");
                            text.push_str(&diagnostic_text(error));
                        }
                    }
                    self.busy_label = Some("Reading diagnostics".into());
                    let tx = self.bg_tx.clone();
                    tokio::spawn(async move {
                        if let Some(id) = runner
                            && let Ok(Some(mut client)) = DaemonClient::try_connect().await
                            && let Some(logs) = client.recent_logs(&id, 25).await
                        {
                            text.push_str("\n\n--- Recent Logs ---\n");
                            text.push_str(&logs.recent_logs.join("\n"));
                        }
                        let _ = tx.send(BgOutcome::Diagnostic(text));
                    });
                }
            }
            KeyCode::Char(c) => {
                let action = match c {
                    's' => ToolbarAction::Start,
                    'x' => ToolbarAction::Stop,
                    'r' => ToolbarAction::Restart,
                    't' => ToolbarAction::Task,
                    'o' => ToolbarAction::Open,
                    '+' => ToolbarAction::AddSplit,
                    'z' => ToolbarAction::Zoom,
                    'v' => ToolbarAction::Compare,
                    'n' => ToolbarAction::NewWorktree,
                    'X' => ToolbarAction::StopAll,
                    _ => return false,
                };
                self.trigger_toolbar_action(action);
            }
            _ => {}
        }

        false
    }

    fn handle_modal_key(&mut self, key: KeyEvent, task_ids: &[(String, Option<String>)]) {
        if crate::menu::cancelled(key) && !matches!(self.modal, ActiveModal::Filter { .. }) {
            self.modal = ActiveModal::None;
            return;
        }
        if matches!(key.code, KeyCode::PageUp | KeyCode::PageDown) {
            let delta = if key.code == KeyCode::PageUp { -3 } else { 3 };
            let (width, height) = crossterm::terminal::size().unwrap_or((80, 24));
            let area = crate::ui::modal_menu_area(80, width, height);
            match &mut self.modal {
                ActiveModal::TaskPicker { selected, scroll } => {
                    let menu = crate::ui::task_picker_menu(task_ids, *selected);
                    *scroll = menu.clamp_scroll(
                        area.width.into(),
                        area.height.into(),
                        scroll.saturating_add(delta),
                    );
                    return;
                }
                ActiveModal::LinkPicker { selected, scroll } => {
                    let links = self
                        .filtered_wt_indices
                        .get(self.selected_wt_pos)
                        .and_then(|&idx| self.snapshot.worktrees.get(idx))
                        .and_then(|w| w.deployments.get(self.selected_dep_idx))
                        .map(|d| d.links.as_slice())
                        .unwrap_or(&[]);
                    let menu = crate::ui::link_picker_menu(links, *selected);
                    *scroll = menu.clamp_scroll(
                        area.width.into(),
                        area.height.into(),
                        scroll.saturating_add(delta),
                    );
                    return;
                }
                _ => {}
            }
        }
        match self.modal.clone() {
            ActiveModal::None => {}
            ActiveModal::Diagnostic(_, offset) | ActiveModal::Help(offset)
                if matches!(
                    key.code,
                    KeyCode::Up
                        | KeyCode::Down
                        | KeyCode::Char('j' | 'k')
                        | KeyCode::PageUp
                        | KeyCode::PageDown
                ) =>
            {
                let (width, height) = crossterm::terminal::size().unwrap_or((80, 24));
                let text = match &self.modal {
                    ActiveModal::Diagnostic(text, _) => text.as_str(),
                    _ => crate::ui::HELP,
                };
                let limit = crate::ui::diagnostic_limit(text, width, height);
                let page = height.saturating_sub(7).max(1);
                let next = match key.code {
                    KeyCode::Up | KeyCode::Char('k') => offset.saturating_sub(1),
                    KeyCode::PageUp => offset.saturating_sub(page),
                    KeyCode::PageDown => offset.saturating_add(page),
                    _ => offset.saturating_add(1),
                };
                if let ActiveModal::Diagnostic(_, offset) | ActiveModal::Help(offset) =
                    &mut self.modal
                {
                    *offset = next.min(limit);
                }
            }
            ActiveModal::Help(_) | ActiveModal::Diagnostic(..) => {
                if matches!(key.code, KeyCode::Esc | KeyCode::Char('?') | KeyCode::Enter) {
                    self.modal = ActiveModal::None;
                }
            }
            ActiveModal::Compose(mut editor) => {
                let action = match self.selected_worktree().and_then(|wg| {
                    let loaded = self.configs.get(&wg.worktree.path)?;
                    Some((wg, loaded))
                }) {
                    Some((wg, loaded)) if editor.worktree == wg.worktree.slug => {
                        editor.handle(key, &loaded.config, self.ctx.repo_root.as_ref())
                    }
                    _ => {
                        self.modal = ActiveModal::None;
                        return;
                    }
                };
                match action {
                    crate::composer::Action::Edit => {
                        if matches!(key.code, KeyCode::PageUp | KeyCode::PageDown) {
                            let (width, height) = crossterm::terminal::size().unwrap_or((80, 24));
                            editor.clamp_scroll(crate::ui::modal_menu_area(85, width, height));
                        }
                        self.modal = ActiveModal::Compose(editor);
                    }
                    crate::composer::Action::Cancel => self.modal = ActiveModal::None,
                    crate::composer::Action::SavePreset(name, plan) => {
                        let Some(config) = self.loaded_config().map(|l| l.config.clone()) else {
                            self.modal = ActiveModal::None;
                            return;
                        };
                        editor.set_message(format!("Saving preset `{name}`..."));
                        self.modal = ActiveModal::Compose(editor);
                        let repo_root = PathBuf::from(&self.ctx.repo_root);
                        let tx = self.bg_tx.clone();
                        tokio::spawn(async move {
                            let res = tokio::task::spawn_blocking(move || {
                                runtree_core::config::save_personal_preset(
                                    &repo_root, &config, &name, &plan,
                                )
                                .map(|()| name)
                            })
                            .await;
                            match res {
                                Ok(Ok(saved_name)) => {
                                    let _ = tx.send(BgOutcome::ActionDone {
                                        message: format!("✓  Saved personal preset › {saved_name}"),
                                        refresh: true,
                                    });
                                }
                                Ok(Err(e)) => {
                                    let _ = tx.send(BgOutcome::ActionError(e.message));
                                }
                                Err(e) => {
                                    let _ = tx.send(BgOutcome::ActionError(e.to_string()));
                                }
                            }
                        });
                    }
                    crate::composer::Action::Start(plan) => {
                        if plan.protected.is_empty() {
                            self.modal = ActiveModal::None;
                            if let Some((worktree, config, config_path)) =
                                self.selected_worktree().and_then(|wg| {
                                    let loaded = self.configs.get(&wg.worktree.path)?;
                                    Some((
                                        wg.worktree.clone(),
                                        loaded.config.clone(),
                                        loaded.config_path.clone(),
                                    ))
                                })
                            {
                                self.launch_start(config, config_path, worktree, plan);
                            }
                        } else if let Some((worktree_path, deny_msg)) =
                            self.selected_worktree().and_then(|wg| {
                                let loaded = self.configs.get(&wg.worktree.path)?;
                                let deny_msg = (loaded.machine.confirm_mode
                                    == ConfirmMode::DenyAll)
                                    .then(|| {
                                        deny_all_message(
                                            &format!("starting `{}`", plan.key()),
                                            loaded.machine.confirm_mode_source.as_deref(),
                                        )
                                    });
                                Some((wg.worktree.path.clone(), deny_msg))
                            })
                        {
                            if let Some(msg) = deny_msg {
                                editor.set_message(msg.clone());
                                self.status_message = msg;
                                self.modal = ActiveModal::Compose(editor);
                            } else {
                                self.modal = ActiveModal::ConfirmEnv {
                                    confirmation: Default::default(),
                                    plan,
                                    restart: None,
                                    editor: Some(Box::new(editor)),
                                    worktree: worktree_path,
                                };
                            }
                        } else {
                            self.modal = ActiveModal::None;
                        }
                    }
                }
            }
            ActiveModal::ConfirmEnv {
                editor, worktree, ..
            } if key.code == KeyCode::Esc => {
                let next_modal = match (editor, self.loaded_config(), self.selected_worktree()) {
                    (Some(mut editor), Some(loaded), Some(wg)) if wg.worktree.path == worktree => {
                        editor.update(&loaded.config);
                        ActiveModal::Compose(*editor)
                    }
                    _ => ActiveModal::None,
                };
                self.modal = next_modal;
            }
            ActiveModal::ConfirmEnv {
                mut confirmation,
                editor,
                plan,
                restart,
                worktree,
            } => match confirmation.handle(key) {
                Some(true) => {
                    self.modal = ActiveModal::None;
                    let env_name = plan.key();
                    enum ConfirmEnvDecision {
                        Proceed(runtree_protocol::WorktreeInfo, Box<RuntreeConfig>, PathBuf),
                        Changed,
                        Denied(String),
                    }
                    let decision = self.selected_worktree().and_then(|wg| {
                        if wg.worktree.path != worktree {
                            return None;
                        }
                        let loaded = self.configs.get(&wg.worktree.path)?;
                        if !plan.protected.is_empty()
                            && loaded.machine.confirm_mode == ConfirmMode::DenyAll
                        {
                            let verb = if restart.is_some() {
                                "restarting"
                            } else {
                                "starting"
                            };
                            return Some(ConfirmEnvDecision::Denied(deny_all_message(
                                &format!("{verb} `{env_name}`"),
                                loaded.machine.confirm_mode_source.as_deref(),
                            )));
                        }
                        let valid = runtree_core::composition::catalog(&loaded.config)
                            .resolve(&env_name)
                            .is_ok_and(|latest| {
                                latest.selections == plan.selections
                                    && latest.protected == plan.protected
                            });
                        if valid {
                            Some(ConfirmEnvDecision::Proceed(
                                wg.worktree.clone(),
                                Box::new(loaded.config.clone()),
                                loaded.config_path.clone(),
                            ))
                        } else {
                            Some(ConfirmEnvDecision::Changed)
                        }
                    });
                    match decision {
                        Some(ConfirmEnvDecision::Proceed(wt, config, config_path)) => {
                            if let Some(svc) = restart {
                                self.launch_restart(*config, config_path, wt, env_name, svc);
                            } else {
                                self.launch_start(*config, config_path, wt, plan);
                            }
                        }
                        Some(ConfirmEnvDecision::Denied(msg)) => {
                            self.status_message = msg;
                        }
                        Some(ConfirmEnvDecision::Changed) => {
                            self.status_message =
                                "Selection changed. Review the environments again.".into();
                        }
                        None => {}
                    }
                }
                Some(false) => self.modal = ActiveModal::None,
                None => {
                    if matches!(key.code, KeyCode::PageUp | KeyCode::PageDown) {
                        let (width, height) = crossterm::terminal::size().unwrap_or((80, 24));
                        let area = crate::ui::modal_menu_area(80, width, height);
                        confirmation.scroll =
                            crate::ui::confirm_env_menu(&confirmation, &plan, &restart)
                                .clamp_scroll(
                                    area.width.into(),
                                    area.height.into(),
                                    confirmation.scroll,
                                );
                    }
                    self.modal = ActiveModal::ConfirmEnv {
                        confirmation,
                        editor,
                        plan,
                        restart,
                        worktree,
                    }
                }
            },
            ActiveModal::TaskPicker { mut selected, .. } => match key.code {
                KeyCode::Esc => self.modal = ActiveModal::None,
                code if crate::menu::navigate(&mut selected, task_ids.len(), code) => {
                    self.modal = ActiveModal::TaskPicker {
                        selected,
                        scroll: 0,
                    };
                }
                KeyCode::Enter => {
                    self.modal = ActiveModal::None;
                    enum TaskPickOutcome {
                        ResolveErr(String),
                        Denied(String),
                        Confirm {
                            task_id: String,
                            protected: Vec<String>,
                        },
                        Run {
                            task_id: String,
                            worktree: runtree_protocol::WorktreeInfo,
                            env_name: String,
                            config: Box<RuntreeConfig>,
                        },
                    }
                    let outcome = task_ids.get(selected).and_then(|(task_id, _)| {
                        let wg = self.selected_worktree()?;
                        let dep = wg.deployments.get(self.selected_dep_idx)?;
                        let loaded = self.configs.get(&wg.worktree.path)?;
                        let cat = runtree_core::composition::catalog(&loaded.config);
                        match cat.resolve(&dep.env_name) {
                            Err(e) => Some(TaskPickOutcome::ResolveErr(e.message)),
                            Ok(_) => {
                                let protected = cat.task_protected(&dep.env_name, task_id);
                                if !protected.is_empty() {
                                    if loaded.machine.confirm_mode == ConfirmMode::DenyAll {
                                        Some(TaskPickOutcome::Denied(deny_all_message(
                                            &format!("running task `{task_id}`"),
                                            loaded.machine.confirm_mode_source.as_deref(),
                                        )))
                                    } else {
                                        Some(TaskPickOutcome::Confirm {
                                            task_id: task_id.clone(),
                                            protected,
                                        })
                                    }
                                } else {
                                    Some(TaskPickOutcome::Run {
                                        task_id: task_id.clone(),
                                        worktree: wg.worktree.clone(),
                                        env_name: dep.env_name.clone(),
                                        config: Box::new(loaded.config.clone()),
                                    })
                                }
                            }
                        }
                    });
                    match outcome {
                        Some(TaskPickOutcome::ResolveErr(msg))
                        | Some(TaskPickOutcome::Denied(msg)) => self.status_message = msg,
                        Some(TaskPickOutcome::Confirm { task_id, protected }) => {
                            self.modal = ActiveModal::ConfirmTask {
                                confirmation: Default::default(),
                                task_id,
                                protected,
                            };
                        }
                        Some(TaskPickOutcome::Run {
                            task_id,
                            worktree,
                            env_name,
                            config,
                        }) => {
                            self.launch_action(
                                *config,
                                worktree,
                                env_name,
                                RunAction::Task(task_id),
                            );
                        }
                        None => {}
                    }
                }
                _ => {}
            },
            ActiveModal::ConfirmTask { task_id, .. } if key.code == KeyCode::Esc => {
                let selected = self
                    .loaded_config()
                    .and_then(|l| l.config.tasks.keys().position(|id| id == &task_id))
                    .unwrap_or(0);
                self.modal = ActiveModal::TaskPicker {
                    selected,
                    scroll: 0,
                };
            }
            ActiveModal::ConfirmTask {
                task_id,
                protected,
                mut confirmation,
            } => match confirmation.handle(key) {
                Some(true) => {
                    self.modal = ActiveModal::None;
                    enum ConfirmTaskDecision {
                        Proceed(runtree_protocol::WorktreeInfo, String, Box<RuntreeConfig>),
                        Changed,
                        Denied(String),
                    }
                    let decision = self.selected_worktree().and_then(|wg| {
                        let dep = wg.deployments.get(self.selected_dep_idx)?;
                        let loaded = self.configs.get(&wg.worktree.path)?;
                        if !protected.is_empty()
                            && loaded.machine.confirm_mode == ConfirmMode::DenyAll
                        {
                            return Some(ConfirmTaskDecision::Denied(deny_all_message(
                                &format!("running task `{task_id}`"),
                                loaded.machine.confirm_mode_source.as_deref(),
                            )));
                        }
                        if confirm_task_matches_protection(
                            &loaded.config,
                            &dep.env_name,
                            &task_id,
                            &protected,
                        ) {
                            Some(ConfirmTaskDecision::Proceed(
                                wg.worktree.clone(),
                                dep.env_name.clone(),
                                Box::new(loaded.config.clone()),
                            ))
                        } else {
                            Some(ConfirmTaskDecision::Changed)
                        }
                    });
                    match decision {
                        Some(ConfirmTaskDecision::Proceed(worktree, env_name, config)) => {
                            self.launch_action(
                                *config,
                                worktree,
                                env_name,
                                RunAction::Task(task_id),
                            );
                        }
                        Some(ConfirmTaskDecision::Denied(msg)) => {
                            self.status_message = msg;
                        }
                        Some(ConfirmTaskDecision::Changed) => {
                            self.status_message =
                                "Selection changed. Review the environments again.".into();
                        }
                        None => {}
                    }
                }
                Some(false) => {
                    self.modal = ActiveModal::None;
                    self.status_message = "Task cancelled".into();
                }
                None => {
                    if matches!(key.code, KeyCode::PageUp | KeyCode::PageDown) {
                        let (width, height) = crossterm::terminal::size().unwrap_or((80, 24));
                        let area = crate::ui::modal_menu_area(80, width, height);
                        confirmation.scroll =
                            crate::ui::confirm_task_menu(&confirmation, &task_id, &protected)
                                .clamp_scroll(
                                    area.width.into(),
                                    area.height.into(),
                                    confirmation.scroll,
                                );
                    }
                    self.modal = ActiveModal::ConfirmTask {
                        task_id,
                        protected,
                        confirmation,
                    }
                }
            },
            ActiveModal::LinkPicker { mut selected, .. } => {
                let links_len = self
                    .selected_deployment()
                    .map(|d| d.links.len())
                    .unwrap_or(0);
                match key.code {
                    KeyCode::Esc => self.modal = ActiveModal::None,
                    code if crate::menu::navigate(&mut selected, links_len, code) => {
                        self.modal = ActiveModal::LinkPicker {
                            selected,
                            scroll: 0,
                        };
                    }
                    KeyCode::Enter => {
                        self.modal = ActiveModal::None;
                        let open_info = self.selected_worktree().and_then(|wg| {
                            let dep = wg.deployments.get(self.selected_dep_idx)?;
                            let link = dep.links.get(selected)?;
                            let loaded = self.configs.get(&wg.worktree.path)?;
                            Some((
                                link.id.clone(),
                                wg.worktree.clone(),
                                dep.env_name.clone(),
                                loaded.config.clone(),
                            ))
                        });
                        if let Some((link_id, worktree, env_name, config)) = open_info {
                            self.launch_action(
                                config,
                                worktree,
                                env_name,
                                RunAction::Open(link_id),
                            );
                        }
                    }
                    _ => {}
                }
            }
            ActiveModal::NewWorktree { mut input } => match key.code {
                KeyCode::Esc => self.modal = ActiveModal::None,
                KeyCode::Backspace => {
                    input.pop();
                    self.modal = ActiveModal::NewWorktree { input };
                }
                KeyCode::Char(c)
                    if !key
                        .modifiers
                        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
                {
                    input.push(c);
                    self.modal = ActiveModal::NewWorktree { input };
                }
                KeyCode::Enter => {
                    let branch = input.trim().to_string();
                    self.modal = ActiveModal::None;
                    if !branch.is_empty() {
                        let Some((cfg_c, cfg_path_c, machine_base_dir)) =
                            self.loaded_config().map(|l| {
                                (
                                    l.config.clone(),
                                    l.config_path.clone(),
                                    l.machine.worktree_base_dir.clone(),
                                )
                            })
                        else {
                            return;
                        };
                        let ctx_c = self.ctx.clone();
                        let tx = self.bg_tx.clone();
                        self.busy_label = Some(format!("Creating worktree `{branch}`..."));
                        tokio::spawn(async move {
                            let res = tokio::task::spawn_blocking(move || {
                                create_worktree_with_machine_base_dir(
                                    &ctx_c,
                                    &cfg_c,
                                    Some(cfg_path_c.as_path()),
                                    &branch,
                                    None,
                                    None,
                                    machine_base_dir.as_deref(),
                                )
                            })
                            .await;
                            match res {
                                Ok(Ok(created)) => {
                                    let _ = tx.send(BgOutcome::ActionDone {
                                        message: format!(
                                            "Created worktree `{}`",
                                            created.worktree.slug
                                        ),
                                        refresh: true,
                                    });
                                }
                                Ok(Err(e)) => {
                                    let _ = tx.send(BgOutcome::ActionError(e.message));
                                }
                                Err(e) => {
                                    let _ = tx.send(BgOutcome::ActionError(e.to_string()));
                                }
                            }
                        });
                    }
                }
                _ => {}
            },
            ActiveModal::Filter {
                mut input,
                original,
            } => match key.code {
                _ if crate::menu::exit(key, false).is_some() => {
                    self.filter_text = original;
                    self.recompute_filter();
                    self.modal = ActiveModal::None;
                }
                KeyCode::Backspace => {
                    input.pop();
                    self.filter_text = input.clone();
                    self.recompute_filter();
                    self.modal = ActiveModal::Filter { input, original };
                }
                KeyCode::Char(c)
                    if !key
                        .modifiers
                        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
                {
                    input.push(c);
                    self.filter_text = input.clone();
                    self.recompute_filter();
                    self.modal = ActiveModal::Filter { input, original };
                }
                KeyCode::Enter => {
                    self.filter_text = input;
                    self.recompute_filter();
                    self.modal = ActiveModal::None;
                }
                _ => {}
            },
        }
    }

    pub(super) fn handle_mouse_event(&mut self, me: MouseEvent) {
        if self.modal != ActiveModal::None {
            return;
        }
        let col = me.column;
        let row = me.row;

        match me.kind {
            MouseEventKind::ScrollUp => {
                let hit_pane = self
                    .hits
                    .panes
                    .iter()
                    .find(|(outer, _, _)| HitRegions::contains(*outer, col, row))
                    .map(|(_, _, pane_id)| pane_id.clone());
                if let Some(pane_id) = hit_pane
                    && let Some(buf) = self.pane_buffers.get_mut(&pane_id)
                {
                    buf.scroll_up(3);
                }
            }
            MouseEventKind::ScrollDown => {
                let hit_pane = self
                    .hits
                    .panes
                    .iter()
                    .find(|(outer, _, _)| HitRegions::contains(*outer, col, row))
                    .map(|(_, _, pane_id)| pane_id.clone());
                if let Some(pane_id) = hit_pane
                    && let Some(buf) = self.pane_buffers.get_mut(&pane_id)
                {
                    buf.scroll_down(3);
                }
            }
            MouseEventKind::Down(MouseButton::Left) => {
                // 1. Check toolbar pills
                let hit_toolbar = self
                    .hits
                    .toolbar_buttons
                    .iter()
                    .find(|(rect, _)| HitRegions::contains(*rect, col, row))
                    .map(|(_, action)| *action);
                if let Some(action) = hit_toolbar {
                    self.input_mode = false;
                    self.trigger_toolbar_action(action);
                    return;
                }
                // 2. Check worktree rows
                let hit_wt = self
                    .hits
                    .worktree_rows
                    .iter()
                    .find(|(rect, _)| HitRegions::contains(*rect, col, row))
                    .map(|(_, idx)| *idx);
                if let Some(idx) = hit_wt {
                    self.input_mode = false;
                    self.focus = FocusArea::Worktrees;
                    self.selected_wt_pos = idx;
                    self.selected_dep_idx = 0;
                    self.selected_svc_idx = 0;
                    self.sync_focused_pane();
                    return;
                }
                // 3. Check service rows & tabs
                let hit_svc = self
                    .hits
                    .service_rows
                    .iter()
                    .chain(self.hits.service_tabs.iter())
                    .find(|(rect, _)| HitRegions::contains(*rect, col, row))
                    .map(|(_, idx)| *idx);
                if let Some(idx) = hit_svc {
                    self.input_mode = false;
                    self.focus = FocusArea::Services;
                    self.selected_svc_idx = idx;
                    self.sync_focused_pane();
                    return;
                }
                // 4. Click inside any PTY pane -> focus pane AND immediately enter Terminal Input Mode!
                let hit_pane = self
                    .hits
                    .panes
                    .iter()
                    .find(|(outer, _, _)| HitRegions::contains(*outer, col, row))
                    .map(|(_, _, pane_id)| pane_id.clone());
                if let Some(pane_id) = hit_pane {
                    self.focus = FocusArea::Pane;
                    self.focused_pane_id = Some(pane_id);
                    self.input_mode = true;
                    self.status_message =
                        "Typing in the terminal · Press Ctrl+\\ or click the sidebar to return"
                            .into();
                }
            }
            _ => {}
        }
    }
}

fn confirm_task_matches_protection(
    config: &RuntreeConfig,
    selector: &str,
    task_id: &str,
    expected_protected: &[String],
) -> bool {
    let cat = runtree_core::composition::catalog(config);
    cat.resolve(selector).is_ok() && cat.task_protected(selector, task_id) == expected_protected
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confirm_task_accepts_confirm_true_tasks_and_rejects_stale_protection() {
        let mut cfg = runtree_core::scaffolder::starter_config("confirm-task-test");
        let mut prod_env = cfg.services["app"].environments["local"].clone();
        prod_env.confirm = true;
        cfg.services
            .get_mut("app")
            .unwrap()
            .environments
            .insert("prod".into(), prod_env);
        cfg.tasks.insert(
            "seed".into(),
            runtree_protocol::TaskConfig {
                watch: None,
                interval: None,
                scope: runtree_protocol::ServiceScope::Worktree,
                check: None,
                dir: ".".into(),
                command: Some("true".into()),
                shell: None,
                file: None,
                interpolate: true,
                description: None,
                env_from: None,
                depends_on: Vec::new(),
                env: Default::default(),
                env_json: Default::default(),
                env_json_patch: Default::default(),
                env_files: Vec::new(),
                secrets: Vec::new(),
                env_passthrough: Vec::new(),
                timeout: "2m".into(),
                confirm: Some(true),
            },
        );

        let local_protected =
            runtree_core::composition::catalog(&cfg).task_protected("app=local", "seed");
        assert_eq!(local_protected, vec!["task:seed".to_string()]);
        assert!(confirm_task_matches_protection(
            &cfg,
            "app=local",
            "seed",
            &local_protected
        ));
        assert!(!confirm_task_matches_protection(
            &cfg,
            "app=local",
            "seed",
            &[]
        ));

        let prod_protected =
            runtree_core::composition::catalog(&cfg).task_protected("app=prod", "seed");
        assert_eq!(
            prod_protected,
            vec!["app=prod".to_string(), "task:seed".to_string()]
        );
        assert!(confirm_task_matches_protection(
            &cfg,
            "app=prod",
            "seed",
            &prod_protected
        ));
        assert!(!confirm_task_matches_protection(
            &cfg,
            "app=prod",
            "seed",
            &local_protected
        ));
    }
}
