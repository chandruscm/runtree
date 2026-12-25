mod actions;
mod input;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use crossterm::cursor::Show;
use crossterm::event::{
    DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture, Event,
    EventStream, KeyCode, KeyEventKind, MouseButton, MouseEventKind,
};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use futures_util::StreamExt;
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{self, IsTerminal, Stdout};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::sync::mpsc;

use runtree_core::config::LoadedConfig;
use runtree_core::detector::{StatusSnapshotFilter, WorkspaceSnapshot, build_workspace_snapshot};
use runtree_core::worktrees::discover_repo_context;
use runtree_daemon::client::DaemonClient;
use runtree_protocol::{
    DeploymentStatus, ExitCode, RepoContext, RepoStatusSnapshot, RpcPushEvent, RuntreeError,
    RuntreeResult, WorktreeStatusGroup,
};

use crate::pane_view::LocalPaneBuffer;
use crate::ui::{ActiveModal, FocusArea, HitRegions, UiStateView, draw_workspace};

const FRAME_INTERVAL: Duration = Duration::from_millis(16);
const IDLE_REFRESH_INTERVAL: Duration = Duration::from_secs(10);
const PUSH_REFRESH_DEBOUNCE_MS: u64 = 150;
const INITIAL_RECONNECT_BACKOFF_MS: u64 = 500;
const MAX_RECONNECT_BACKOFF_MS: u64 = 5_000;

#[derive(Clone, Default)]
struct RefreshCoordinator {
    in_flight: Arc<AtomicBool>,
    pending: Arc<AtomicBool>,
}

pub struct TuiLaunchOptions {
    pub initial_worktree_path: Option<String>,
    pub initial_env_name: Option<String>,
    pub initial_service_id: Option<String>,
}

enum DaemonRpcCmd {
    SendInput {
        pane_id: String,
        bytes: Vec<u8>,
    },
    ResizePane {
        pane_id: String,
        cols: u16,
        rows: u16,
    },
    Reset,
}

enum BgOutcome {
    TaskProgress(String),
    Snapshot(Box<WorkspaceSnapshot>, Box<RepoContext>),
    Started {
        path: String,
        id: String,
        message: String,
    },
    ActionDone {
        message: String,
        refresh: bool,
    },
    ActionError(String),
    Diagnostic(String),
    PaneSnapshot {
        pane_id: String,
        replay: Vec<u8>,
    },
    Subscribed {
        sub: Box<DaemonClient>,
        subscribed_pane_ids: Vec<String>,
    },
    SubscribeFailed,
    Reconnected {
        sub: Box<DaemonClient>,
        subscribed_pane_ids: Vec<String>,
    },
    ReconnectFailed,
}

struct WorkspaceApp {
    ctx: RepoContext,
    explicit_config: Option<PathBuf>,
    snapshot: RepoStatusSnapshot,
    configs: BTreeMap<String, LoadedConfig>,
    filtered_wt_indices: Vec<usize>,
    selected_wt_pos: usize,
    selected_dep_idx: usize,
    selected_svc_idx: usize,
    compare_svc_idx: usize,
    focused_pane_id: Option<String>,
    focus: FocusArea,
    input_mode: bool,
    zoomed: bool,
    compare_mode: bool,
    mouse_enabled: bool,
    filter_text: String,
    status_message: String,
    pending_run: Option<(String, String)>,
    busy_label: Option<String>,
    modal: ActiveModal,
    pane_buffers: HashMap<String, LocalPaneBuffer>,
    hits: HitRegions,
    rpc_tx: mpsc::Sender<DaemonRpcCmd>,
    bg_tx: mpsc::UnboundedSender<BgOutcome>,
    refresh_coord: RefreshCoordinator,
    reconnect_at: Option<tokio::time::Instant>,
    reconnect_in_flight: bool,
    reconnect_backoff_ms: u64,
    subscribed_pane_ids: Option<Vec<String>>,
    dirty: bool,
    last_draw: tokio::time::Instant,
    render_deadline: Option<tokio::time::Instant>,
}

impl WorkspaceApp {
    fn selected_worktree(&self) -> Option<&WorktreeStatusGroup> {
        self.filtered_wt_indices
            .get(self.selected_wt_pos)
            .and_then(|&idx| self.snapshot.worktrees.get(idx))
    }

    fn selected_deployment(&self) -> Option<&DeploymentStatus> {
        self.selected_worktree()
            .and_then(|g| g.deployments.get(self.selected_dep_idx))
    }

    fn loaded_config(&self) -> Option<&LoadedConfig> {
        self.selected_worktree()
            .and_then(|g| self.configs.get(&g.worktree.path))
    }

    fn current_task_ids(&self) -> Vec<(String, Option<String>)> {
        self.loaded_config()
            .filter(|_| matches!(self.modal, ActiveModal::TaskPicker { .. }))
            .into_iter()
            .flat_map(|l| &l.config.tasks)
            .map(|(id, task)| (id.clone(), task.description.clone()))
            .collect()
    }

    fn refresh_snapshot(&self, debounce_ms: u64) {
        spawn_snapshot_refresh(
            &self.ctx,
            &self.explicit_config,
            &self.bg_tx,
            &self.refresh_coord,
            debounce_ms,
        );
    }

    fn mark_dirty_now(&mut self) {
        self.dirty = true;
        self.render_deadline = None;
    }

    fn schedule_reconnect(&mut self) {
        let _ = self.rpc_tx.try_send(DaemonRpcCmd::Reset);
        self.subscribed_pane_ids = None;
        if !self.reconnect_in_flight {
            self.reconnect_at = Some(
                tokio::time::Instant::now() + Duration::from_millis(self.reconnect_backoff_ms),
            );
            self.reconnect_backoff_ms =
                (self.reconnect_backoff_ms * 2).min(MAX_RECONNECT_BACKOFF_MS);
        }
        self.status_message = "Daemon disconnected — reconnecting...".into();
        self.mark_dirty_now();
    }

    fn apply_snapshot(&mut self, workspace: WorkspaceSnapshot, new_ctx: RepoContext) {
        // Keep the user's selection by identity across insertions,
        // deletions, environment changes and service reordering.
        let selected = self.selected_worktree();
        let old_path = selected.map(|g| g.worktree.path.clone());
        let old_dep = selected.and_then(|g| g.deployments.get(self.selected_dep_idx));
        let old_env = old_dep.map(|d| d.env_name.clone());
        let old_service = old_dep
            .and_then(|d| d.services.get(self.selected_svc_idx))
            .map(|s| s.id.clone());

        self.ctx = new_ctx;
        self.snapshot = workspace.status;
        self.configs = workspace.configs;

        // Evict dead/removed panes from `pane_buffers` to prevent unbounded RAM growth
        let live_ids: HashSet<&str> = self
            .snapshot
            .worktrees
            .iter()
            .flat_map(|wg| wg.deployments.iter())
            .flat_map(|d| d.services.iter())
            .flat_map(|s| s.panes.iter())
            .map(|p| p.pane_id.as_str())
            .collect();
        self.pane_buffers
            .retain(|id, _| live_ids.contains(id.as_str()));

        self.recompute_filter();
        let same = self
            .filtered_wt_indices
            .iter()
            .position(|&i| Some(&self.snapshot.worktrees[i].worktree.path) == old_path.as_ref());
        if let Some(pos) = same {
            self.selected_wt_pos = pos;
        }
        let group = same.map(|pos| &self.snapshot.worktrees[self.filtered_wt_indices[pos]]);
        let just_started = self.pending_run.as_ref().and_then(|(path, id)| {
            let g = group.filter(|g| &g.worktree.path == path)?;
            g.deployments.iter().position(|d| &d.deployment_id == id)
        });
        if just_started.is_some()
            || self
                .pending_run
                .as_ref()
                .is_some_and(|(path, _)| Some(path) != old_path.as_ref())
        {
            self.pending_run = None;
        }
        self.selected_dep_idx = just_started
            .or_else(|| {
                group.and_then(|g| {
                    g.deployments
                        .iter()
                        .position(|d| Some(&d.env_name) == old_env.as_ref())
                })
            })
            .unwrap_or(0);
        let dep = group.and_then(|g| g.deployments.get(self.selected_dep_idx));
        self.selected_svc_idx = dep
            .and_then(|d| {
                d.services
                    .iter()
                    .position(|s| Some(&s.id) == old_service.as_ref())
            })
            .unwrap_or(0);
        if same.is_none() || group.is_some_and(|g| g.config_path.is_none()) {
            if !matches!(
                self.modal,
                ActiveModal::Filter { .. } | ActiveModal::Help(_) | ActiveModal::Diagnostic(..)
            ) {
                self.modal = ActiveModal::None;
            }
        } else if let ActiveModal::Compose(ref mut editor) = self.modal {
            if let Some(loaded) = group.and_then(|g| self.configs.get(&g.worktree.path)) {
                editor.update(&loaded.config);
            } else {
                self.modal = ActiveModal::None;
            }
        } else if dep.map(|d| &d.env_name) != old_env.as_ref()
            && !matches!(
                self.modal,
                ActiveModal::Filter { .. } | ActiveModal::Help(_) | ActiveModal::Diagnostic(..)
            )
        {
            self.modal = ActiveModal::None;
        }
        self.clamp_selections();
        let old_focus = self.focused_pane_id.clone();
        self.sync_focused_pane();
        if old_focus != self.focused_pane_id {
            self.input_mode = false;
        }
        self.mark_dirty_now();
    }
}

struct TerminalGuard {
    mouse_enabled: bool,
}

static TERMINAL_PANIC_HOOK: std::sync::Once = std::sync::Once::new();
static TERMINAL_ACTIVE: AtomicBool = AtomicBool::new(false);

impl TerminalGuard {
    fn enter() -> io::Result<(Self, Terminal<CrosstermBackend<Stdout>>)> {
        TERMINAL_PANIC_HOOK.call_once(|| {
            let prev_hook = std::panic::take_hook();
            std::panic::set_hook(Box::new(move |info| {
                if TERMINAL_ACTIVE.swap(false, Ordering::SeqCst) {
                    let _ = disable_raw_mode();
                    let mut stdout = io::stdout();
                    let _ = execute!(
                        stdout,
                        Show,
                        DisableBracketedPaste,
                        DisableMouseCapture,
                        LeaveAlternateScreen
                    );
                }
                prev_hook(info);
            }));
        });
        enable_raw_mode()?;
        TERMINAL_ACTIVE.store(true, Ordering::SeqCst);
        let guard = Self {
            mouse_enabled: true,
        };
        let mut stdout = io::stdout();
        execute!(
            stdout,
            EnterAlternateScreen,
            EnableMouseCapture,
            EnableBracketedPaste
        )?;
        let backend = CrosstermBackend::new(stdout);
        let terminal = Terminal::new(backend)?;
        Ok((guard, terminal))
    }

    fn set_mouse(&mut self, enabled: bool) {
        if self.mouse_enabled == enabled {
            return;
        }
        let mut stdout = io::stdout();
        if enabled {
            let _ = execute!(stdout, EnableMouseCapture);
        } else {
            let _ = execute!(stdout, DisableMouseCapture);
        }
        self.mouse_enabled = enabled;
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        TERMINAL_ACTIVE.store(false, Ordering::SeqCst);
        let _ = disable_raw_mode();
        let mut stdout = io::stdout();
        let _ = execute!(
            stdout,
            Show,
            DisableBracketedPaste,
            DisableMouseCapture,
            LeaveAlternateScreen
        );
    }
}

pub(crate) fn initial_worktree(
    snapshot: &RepoStatusSnapshot,
    current: &str,
    requested: Option<&str>,
) -> usize {
    let groups = &snapshot.worktrees;
    requested
        .and_then(|path| groups.iter().position(|g| g.worktree.path == path))
        .or_else(|| {
            groups
                .iter()
                .position(|g| g.worktree.path == current && g.config_path.is_some())
        })
        .or_else(|| groups.iter().position(|g| g.has_active_deployments))
        .or_else(|| groups.iter().position(|g| g.config_path.is_some()))
        .unwrap_or(0)
}

/// Launches the full-screen 60fps Ratatui split-pane workspace attached to `runtree-daemon`.
pub async fn run_tui(
    ctx: RepoContext,
    explicit_config: Option<PathBuf>,
    launch_opts: TuiLaunchOptions,
) -> RuntreeResult<()> {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() || crate::menu::TERMINAL.plain {
        return Err(RuntreeError::new(
            "TTY_REQUIRED",
            "The workspace needs a terminal with cursor controls.",
            ExitCode::InvalidArgs,
        )
        .with_hint(
            "Use `runtree status` to see runs or `runtree logs <service>` to read output.",
        ));
    }

    // Connect/auto-spawn daemon and subscribe to live PTY push events
    let mut initial_sub = DaemonClient::connect_or_spawn().await?;
    let initial_info = initial_sub.ping().await?;
    let initial_panes = initial_sub.list_panes().await?;
    let initial_routes = initial_sub.list_routes().await?;
    let ctx_init = ctx.clone();
    let cfg_init = explicit_config.clone();
    let WorkspaceSnapshot {
        status: snapshot,
        configs,
    } = tokio::task::spawn_blocking(move || {
        build_workspace_snapshot(
            &ctx_init,
            cfg_init.as_deref(),
            Some(&initial_info),
            &initial_panes,
            &initial_routes,
            &Default::default(),
        )
    })
    .await
    .map_err(|e| {
        RuntreeError::new(
            "SNAPSHOT_FAILED",
            format!("Workspace snapshot task failed: {e}"),
            ExitCode::GeneralError,
        )
    })??;

    let mut sub_client: Option<DaemonClient> = Some(initial_sub);
    let initial_rpc: Option<DaemonClient> = DaemonClient::connect_or_spawn().await.ok();
    let (rpc_tx, rpc_rx) = mpsc::channel::<DaemonRpcCmd>(256);
    spawn_rpc_writer(initial_rpc, rpc_rx);

    let filtered_wt_indices: Vec<usize> = (0..snapshot.worktrees.len()).collect();
    let selected_wt_pos = initial_worktree(
        &snapshot,
        &ctx.current_worktree_path,
        launch_opts.initial_worktree_path.as_deref(),
    );
    let mut initial_composer_request: Option<runtree_core::composition::Request> = None;
    let selected_dep_idx = launch_opts
        .initial_env_name
        .as_deref()
        .and_then(|env| {
            let group = snapshot.worktrees.get(selected_wt_pos)?;
            if env.contains('=') {
                return group.deployments.iter().position(|d| d.env_name == env);
            }
            let key = configs
                .get(&group.worktree.path)
                .and_then(|l| {
                    runtree_core::composition::catalog(&l.config)
                        .resolve(env)
                        .ok()
                })
                .map(|p| p.key());
            group
                .deployments
                .iter()
                .position(|d| d.env_name == env || Some(&d.env_name) == key.as_ref())
        })
        .map(Ok)
        .unwrap_or_else(|| {
            if let Some(env) = launch_opts
                .initial_env_name
                .as_deref()
                .filter(|env| env.contains('='))
            {
                if launch_opts.initial_service_id.is_none()
                    && let Some(group) = snapshot.worktrees.get(selected_wt_pos)
                    && group.deployments.is_empty()
                    && configs.contains_key(&group.worktree.path)
                    && let Ok(req) = runtree_core::composition::Request::explicit(env.split(','))
                {
                    initial_composer_request = Some(req);
                    return Ok(0);
                }
                Err(RuntreeError::new(
                    "RUN_NOT_FOUND",
                    "The selected run is no longer available",
                    ExitCode::NotFound,
                ))
            } else {
                Ok(0)
            }
        })?;

    let (mut term_guard, mut terminal) = TerminalGuard::enter().map_err(|e| {
        RuntreeError::new(
            "TUI_INIT_ERROR",
            format!("Failed initializing interactive terminal: {e}"),
            ExitCode::GeneralError,
        )
    })?;
    let selected_svc_idx: usize = launch_opts
        .initial_service_id
        .as_deref()
        .and_then(|svc_id| {
            snapshot
                .worktrees
                .get(selected_wt_pos)
                .and_then(|w| w.deployments.get(selected_dep_idx))
                .and_then(|d| d.services.iter().position(|s| s.id == svc_id))
        })
        .unwrap_or(0);
    let modal = if let Some(group) = snapshot.worktrees.get(selected_wt_pos)
        && group.deployments.is_empty()
        && let Some(loaded) = configs.get(&group.worktree.path)
        && (initial_composer_request.is_some() || loaded.config.default_preset.is_none())
    {
        ActiveModal::Compose(crate::composer::Composer::workspace(
            &loaded.config,
            &group.worktree,
            initial_composer_request,
            explicit_config.as_deref(),
        ))
    } else {
        ActiveModal::None
    };

    let (bg_tx, mut bg_rx) = mpsc::unbounded_channel::<BgOutcome>();
    let mut app = WorkspaceApp {
        ctx,
        explicit_config,
        snapshot,
        configs,
        filtered_wt_indices,
        selected_wt_pos,
        selected_dep_idx,
        selected_svc_idx,
        compare_svc_idx: 1,
        focused_pane_id: None,
        focus: FocusArea::Services,
        input_mode: false,
        zoomed: false,
        compare_mode: false,
        mouse_enabled: true,
        filter_text: String::new(),
        status_message: String::from("Ready"),
        pending_run: None,
        busy_label: None,
        modal,
        pane_buffers: HashMap::new(),
        hits: HitRegions::default(),
        rpc_tx,
        bg_tx,
        refresh_coord: RefreshCoordinator::default(),
        reconnect_at: None,
        reconnect_in_flight: false,
        reconnect_backoff_ms: INITIAL_RECONNECT_BACKOFF_MS,
        subscribed_pane_ids: None,
        dirty: true,
        last_draw: tokio::time::Instant::now()
            .checked_sub(FRAME_INTERVAL)
            .unwrap_or_else(tokio::time::Instant::now),
        render_deadline: None,
    };

    let mut event_stream = EventStream::new();
    let mut refresh_interval = tokio::time::interval(IDLE_REFRESH_INTERVAL);
    refresh_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    // Consume the immediate initial tick (we just loaded `snapshot` above).
    refresh_interval.tick().await;

    // Pre-focus initial pane if available
    app.sync_focused_pane();

    loop {
        let task_ids = app.current_task_ids();

        // 1. Sync scoped daemon subscription whenever visible panes change (prevents hidden-pane
        //    log floods over the Unix socket while preserving all lifecycle events).
        let mut visible_pane_ids = app.collect_visible_pane_ids();
        visible_pane_ids.sort();
        if app.subscribed_pane_ids.as_ref() != Some(&visible_pane_ids)
            && let Some(mut sub) = sub_client.take()
        {
            let pane_ids = visible_pane_ids.clone();
            let status_only = pane_ids.is_empty();
            let tx = app.bg_tx.clone();
            tokio::spawn(async move {
                if sub
                    .subscribe_with_options(pane_ids.clone(), true, status_only)
                    .await
                    .is_ok()
                {
                    let _ = tx.send(BgOutcome::Subscribed {
                        sub: Box::new(sub),
                        subscribed_pane_ids: pane_ids,
                    });
                } else {
                    let _ = tx.send(BgOutcome::SubscribeFailed);
                }
            });
        }

        // 2. Hydrate any visible panes that haven't loaded their daemon snapshot yet
        for pane_id in &visible_pane_ids {
            if !app.pane_buffers.contains_key(pane_id) {
                app.pane_buffers
                    .insert(pane_id.clone(), LocalPaneBuffer::new(80, 24));
                app.dirty = true;
                let tx = app.bg_tx.clone();
                let pid_clone = pane_id.clone();
                tokio::spawn(async move {
                    if let Ok(Some(mut c)) = DaemonClient::try_connect().await
                        && let Ok(snap) = c.snapshot_pane(&pid_clone).await
                    {
                        let replay = B64.decode(&snap.replay_b64).unwrap_or_default();
                        let _ = tx.send(BgOutcome::PaneSnapshot {
                            pane_id: pid_clone,
                            replay,
                        });
                    }
                });
            }
        }

        // 3. Draw only when dirty and frame budget allows (coalesces rapid PTY output at 60fps;
        //    zero redraws & zero timer wakeups while idle).
        let now = tokio::time::Instant::now();
        let should_draw = app.dirty && app.render_deadline.map(|d| now >= d).unwrap_or(true);
        if should_draw {
            let view = UiStateView {
                snapshot: &app.snapshot,
                filtered_wt_indices: &app.filtered_wt_indices,
                selected_wt_pos: app.selected_wt_pos,
                selected_dep_idx: app.selected_dep_idx,
                selected_svc_idx: app.selected_svc_idx,
                compare_svc_idx: app.compare_svc_idx,
                focused_pane_id: app.focused_pane_id.as_deref(),
                focus: app.focus,
                input_mode: app.input_mode,
                zoomed: app.zoomed,
                compare_mode: app.compare_mode,
                mouse_enabled: app.mouse_enabled,
                filter_text: &app.filter_text,
                status_message: &app.status_message,
                busy_label: app.busy_label.as_deref(),
                modal: &app.modal,
                task_ids: &task_ids,
                pane_buffers: &app.pane_buffers,
            };
            terminal
                .draw(|f| draw_workspace(f, &view, &mut app.hits))
                .map_err(|e| {
                    RuntreeError::new("TERMINAL_ERROR", e.to_string(), ExitCode::GeneralError)
                })?;
            app.dirty = false;
            app.render_deadline = None;
            app.last_draw = tokio::time::Instant::now();

            // Propagate any PTY pane geometry changes to the local buffer & daemon
            for (_, inner, pane_id) in &app.hits.panes {
                let cols = inner.width.max(10);
                let rows = inner.height.max(4);
                let entry = app
                    .pane_buffers
                    .entry(pane_id.clone())
                    .or_insert_with(|| LocalPaneBuffer::new(cols, rows));
                if entry.resize(cols, rows) {
                    let _ = app.rpc_tx.try_send(DaemonRpcCmd::ResizePane {
                        pane_id: pane_id.clone(),
                        cols,
                        rows,
                    });
                }
            }
        }

        let render_deadline = app.render_deadline;
        let reconnect_at = app.reconnect_at;
        let frame_wait = async move {
            if let Some(dl) = render_deadline {
                tokio::time::sleep_until(dl).await;
            } else {
                std::future::pending::<()>().await;
            }
        };
        let reconnect_wait = async move {
            if let Some(at) = reconnect_at {
                tokio::time::sleep_until(at).await;
            } else {
                std::future::pending::<()>().await;
            }
        };

        tokio::select! {
            _ = frame_wait => {
                // Frame pacing deadline reached; top of loop will draw if `dirty`.
            }
            _ = reconnect_wait => {
                app.reconnect_at = None;
                if !app.reconnect_in_flight {
                    app.reconnect_in_flight = true;
                    let tx = app.bg_tx.clone();
                    let pane_ids = visible_pane_ids.clone();
                    tokio::spawn(async move {
                        let status_only = pane_ids.is_empty();
                        if let Ok(Some(mut new_sub)) = DaemonClient::try_connect().await
                            && new_sub
                                .subscribe_with_options(pane_ids.clone(), true, status_only)
                                .await
                                .is_ok()
                        {
                            let _ = tx.send(BgOutcome::Reconnected {
                                sub: Box::new(new_sub),
                                subscribed_pane_ids: pane_ids,
                            });
                        } else {
                            let _ = tx.send(BgOutcome::ReconnectFailed);
                        }
                    });
                }
            }
            maybe_ev = event_stream.next() => {
                let Some(Ok(ev)) = maybe_ev else {
                    break;
                };
                match ev {
                    Event::Key(key) if key.kind == KeyEventKind::Press => {
                        let size = terminal.size().unwrap_or_default();
                        if !app.input_mode
                            && (size.width < 40 || size.height < 12)
                            && crate::menu::exit(key, false).is_none()
                            && !(app.modal == ActiveModal::None && key.code == KeyCode::Char('q'))
                        {
                            continue;
                        }
                        if app.handle_key_event(key, &mut term_guard, &task_ids) {
                            break;
                        }
                        app.mark_dirty_now();
                    }
                    Event::Paste(text) => {
                        if app.input_mode {
                            if let Some(ref pid) = app.focused_pane_id {
                                if let Some(buf) = app.pane_buffers.get_mut(pid) {
                                    buf.reset_scroll();
                                }
                                send_pane_input(&app.rpc_tx, pid, text.as_bytes());
                            }
                        } else if let ActiveModal::NewWorktree { ref mut input } = app.modal {
                            for ch in text.chars() {
                                if ch != '\r' && ch != '\n' && !ch.is_control() {
                                    input.push(ch);
                                }
                            }
                        } else if let ActiveModal::Filter { ref mut input, .. } = app.modal {
                            for ch in text.chars() {
                                if ch != '\r' && ch != '\n' && !ch.is_control() {
                                    input.push(ch);
                                }
                            }
                            app.filter_text = input.clone();
                            app.recompute_filter();
                        }
                        app.mark_dirty_now();
                    }
                    Event::Mouse(me) => {
                        // Ignore mouse motion/release events completely (no hover UI; prevents redraw storms).
                        if matches!(
                            me.kind,
                            MouseEventKind::Down(MouseButton::Left)
                                | MouseEventKind::ScrollUp
                                | MouseEventKind::ScrollDown
                        ) {
                            app.handle_mouse_event(me);
                            app.mark_dirty_now();
                        }
                    }
                    Event::Resize(_, _) => {
                        app.mark_dirty_now();
                    }
                    _ => {}
                }
            }
            push_res = async {
                if let Some(ref mut sub) = sub_client {
                    sub.next_event().await
                } else {
                    std::future::pending().await
                }
            } => {
                match push_res {
                    Ok(Some(push)) => match push {
                        RpcPushEvent::PaneOutput { pane_id, data_b64, .. } => {
                            if let Some(buf) = app.pane_buffers.get_mut(&pane_id)
                                && let Ok(bytes) = B64.decode(&data_b64)
                            {
                                buf.push_bytes(&bytes);
                                app.dirty = true;
                                if app.render_deadline.is_none() {
                                    let next_frame = app.last_draw + FRAME_INTERVAL;
                                    if next_frame > tokio::time::Instant::now() {
                                        app.render_deadline = Some(next_frame);
                                    }
                                }
                            }
                        }
                        RpcPushEvent::PaneRemoved { pane_id } => {
                            app.pane_buffers.remove(&pane_id);
                            app.refresh_snapshot(PUSH_REFRESH_DEBOUNCE_MS);
                            app.mark_dirty_now();
                        }
                        RpcPushEvent::PaneHealth {
                            service_id,
                            health,
                            consecutive_failures,
                            last_health_error,
                            ..
                        } => {
                            if health == runtree_protocol::ServiceHealthState::Degraded {
                                app.status_message = format!(
                                    "▲ {service_id} health degraded ({consecutive_failures} failure(s))"
                                );
                            } else if health == runtree_protocol::ServiceHealthState::Unhealthy {
                                let detail = last_health_error
                                    .as_deref()
                                    .map(|e| format!(": {e}"))
                                    .unwrap_or_default();
                                app.status_message = format!("✖ {service_id} unhealthy{detail}");
                            }
                            app.refresh_snapshot(PUSH_REFRESH_DEBOUNCE_MS);
                            app.mark_dirty_now();
                        }
                        RpcPushEvent::PaneStatus { .. }
                        | RpcPushEvent::PaneAdded(_)
                        | RpcPushEvent::RoutesChanged
                        | RpcPushEvent::StartCancelled { .. } => {
                            app.refresh_snapshot(PUSH_REFRESH_DEBOUNCE_MS);
                        }
                        RpcPushEvent::Observation(_) | RpcPushEvent::Traffic(_) => {}
                    },
                    Ok(None) | Err(_) => {
                        // Daemon disconnected or restarted: drop dead socket immediately and
                        // backoff-reconnect so we NEVER busy-spin at 100% CPU on EOF!
                        sub_client = None;
                        app.schedule_reconnect();
                    }
                }
            }
            Some(outcome) = bg_rx.recv() => {
                match outcome {
                    BgOutcome::Snapshot(workspace, new_ctx) => {
                        app.apply_snapshot(*workspace, *new_ctx);
                    }
                    BgOutcome::TaskProgress(label) => {
                        app.busy_label = Some(label);
                        app.mark_dirty_now();
                    }
                    BgOutcome::Started { path, id, message } => {
                        app.busy_label = None;
                        app.status_message = message;
                        app.pending_run = Some((path, id));
                        app.refresh_snapshot(0);
                        app.mark_dirty_now();
                    }
                    BgOutcome::ActionDone { message, refresh } => {
                        app.busy_label = None;
                        if let ActiveModal::Compose(ref mut editor) = app.modal {
                            editor.set_message(message.clone());
                        }
                        app.status_message = message;
                        if refresh {
                            app.refresh_snapshot(0);
                        }
                        app.mark_dirty_now();
                    }
                    BgOutcome::Diagnostic(text) => {
                        app.busy_label = None;
                        app.status_message = text.lines().next().unwrap_or_default().into();
                        app.modal = ActiveModal::Diagnostic(text, 0);
                        app.refresh_snapshot(0);
                        app.mark_dirty_now();
                    }
                    BgOutcome::ActionError(err) => {
                        app.busy_label = None;
                        if let ActiveModal::Compose(ref mut editor) = app.modal {
                            editor.set_message(err.clone());
                        }
                        app.status_message = format!("Error: {err}");
                        app.mark_dirty_now();
                    }
                    BgOutcome::PaneSnapshot { pane_id, replay } => {
                        if let Some(buf) = app.pane_buffers.get_mut(&pane_id) {
                            buf.hydrate(&replay);
                            app.mark_dirty_now();
                        }
                    }
                    BgOutcome::Subscribed {
                        sub,
                        subscribed_pane_ids: sub_ids,
                    } => {
                        sub_client = Some(*sub);
                        app.subscribed_pane_ids = Some(sub_ids);
                    }
                    BgOutcome::SubscribeFailed => {
                        sub_client = None;
                        app.schedule_reconnect();
                    }
                    BgOutcome::Reconnected {
                        sub,
                        subscribed_pane_ids: sub_ids,
                    } => {
                        app.reconnect_in_flight = false;
                        sub_client = Some(*sub);
                        let _ = app.rpc_tx.try_send(DaemonRpcCmd::Reset);
                        app.subscribed_pane_ids = Some(sub_ids);
                        app.reconnect_backoff_ms = INITIAL_RECONNECT_BACKOFF_MS;
                        app.status_message = "Reconnected to runtree daemon".into();
                        app.refresh_snapshot(0);
                        app.mark_dirty_now();
                    }
                    BgOutcome::ReconnectFailed => {
                        app.reconnect_in_flight = false;
                        app.reconnect_at = Some(
                            tokio::time::Instant::now()
                                + Duration::from_millis(app.reconnect_backoff_ms),
                        );
                        app.reconnect_backoff_ms =
                            (app.reconnect_backoff_ms * 2).min(MAX_RECONNECT_BACKOFF_MS);
                    }
                }
            }
            _ = refresh_interval.tick() => {
                app.refresh_snapshot(0);
            }
        }
    }

    drop(term_guard);
    Ok(())
}

fn spawn_rpc_writer(mut rpc_client: Option<DaemonClient>, mut rx: mpsc::Receiver<DaemonRpcCmd>) {
    tokio::spawn(async move {
        while let Some(first) = rx.recv().await {
            let mut batch = vec![first];
            while let Ok(cmd) = rx.try_recv() {
                batch.push(cmd);
            }

            // Coalesce resize bursts to the latest geometry per pane while preserving input order.
            let mut pending_resizes: HashMap<String, (u16, u16)> = HashMap::new();
            let mut inputs: Vec<(String, Vec<u8>)> = Vec::new();
            for cmd in batch {
                match cmd {
                    DaemonRpcCmd::Reset => {
                        rpc_client = None;
                        pending_resizes.clear();
                        inputs.clear();
                    }
                    DaemonRpcCmd::ResizePane {
                        pane_id,
                        cols,
                        rows,
                    } => {
                        pending_resizes.insert(pane_id, (cols, rows));
                    }
                    DaemonRpcCmd::SendInput { pane_id, bytes } => {
                        inputs.push((pane_id, bytes));
                    }
                }
            }

            for (pane_id, (cols, rows)) in pending_resizes {
                if rpc_client.is_none() {
                    rpc_client = DaemonClient::try_connect().await.ok().flatten();
                }
                if let Some(rpc) = rpc_client.as_mut()
                    && rpc.resize_pane(&pane_id, cols, rows).await.is_err()
                {
                    rpc_client = None;
                }
            }
            for (pane_id, bytes) in inputs {
                let encoded = B64.encode(&bytes);
                if rpc_client.is_none() {
                    rpc_client = DaemonClient::try_connect().await.ok().flatten();
                }
                if let Some(rpc) = rpc_client.as_mut()
                    && rpc.send_input(&pane_id, &encoded).await.is_err()
                {
                    rpc_client = None;
                }
            }
        }
    });
}

fn send_pane_input(rpc_tx: &mpsc::Sender<DaemonRpcCmd>, pane_id: &str, bytes: &[u8]) {
    let _ = rpc_tx.try_send(DaemonRpcCmd::SendInput {
        pane_id: pane_id.to_string(),
        bytes: bytes.to_vec(),
    });
}

fn spawn_snapshot_refresh(
    ctx: &RepoContext,
    explicit_config: &Option<PathBuf>,
    bg_tx: &mpsc::UnboundedSender<BgOutcome>,
    coord: &RefreshCoordinator,
    debounce_ms: u64,
) {
    // Single-flight deduplication: coalesce bursts of push events (e.g. starting 4 services)
    // into at most 1 active refresh + 1 trailing pass instead of spawning dozens of concurrent
    // `git` + `sysinfo` + native socket inspection tasks!
    if coord.in_flight.swap(true, Ordering::AcqRel) {
        coord.pending.store(true, Ordering::Release);
        return;
    }

    let cwd = PathBuf::from(&ctx.current_worktree_path);
    let cfg_path = explicit_config.clone();
    let tx = bg_tx.clone();
    let fallback_ctx = ctx.clone();
    let coord_c = coord.clone();

    tokio::spawn(async move {
        let mut initial_debounce = debounce_ms;
        loop {
            if initial_debounce > 0 {
                tokio::time::sleep(Duration::from_millis(initial_debounce)).await;
                initial_debounce = 0;
            }
            coord_c.pending.store(false, Ordering::Release);

            // Use `try_connect()` so periodic TUI polling never respawns an intentionally stopped daemon
            let (info, panes, routes) = match DaemonClient::try_connect().await {
                Ok(Some(mut client)) => {
                    let info = client.ping().await.ok();
                    let panes = client.list_panes().await.unwrap_or_default();
                    let routes = client.list_routes().await.unwrap_or_default();
                    (info, panes, routes)
                }
                _ => (None, Vec::new(), Vec::new()),
            };

            let cwd_b = cwd.clone();
            let cfg_path_b = cfg_path.clone();
            let fallback_b = fallback_ctx.clone();
            let snap_res = tokio::task::spawn_blocking(move || {
                let fresh_ctx = discover_repo_context(&cwd_b).unwrap_or(fallback_b);
                build_workspace_snapshot(
                    &fresh_ctx,
                    cfg_path_b.as_deref(),
                    info.as_ref(),
                    &panes,
                    &routes,
                    &StatusSnapshotFilter {
                        allow_empty_workspace: true,
                        ..Default::default()
                    },
                )
                .map(|snap| (snap, fresh_ctx))
            })
            .await;

            if let Ok(Ok((snap, fresh_ctx))) = snap_res {
                let _ = tx.send(BgOutcome::Snapshot(Box::new(snap), Box::new(fresh_ctx)));
            }

            if !coord_c.pending.swap(false, Ordering::AcqRel) {
                coord_c.in_flight.store(false, Ordering::Release);
                // Re-check in case another request raced right before clearing `in_flight`
                if coord_c.pending.swap(false, Ordering::AcqRel)
                    && !coord_c.in_flight.swap(true, Ordering::AcqRel)
                {
                    continue;
                }
                break;
            }
            // Brief coalesce before trailing pass
            initial_debounce = PUSH_REFRESH_DEBOUNCE_MS;
        }
    });
}
