use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use crossterm::cursor::Show;
use crossterm::event::{
    DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture, Event,
    EventStream, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent,
    MouseEventKind,
};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use futures_util::StreamExt;
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use std::collections::{HashMap, HashSet};
use std::io::{self, IsTerminal, Stdout};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::sync::mpsc;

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

use runtree_core::config::LoadedConfig;
use runtree_core::detector::{StatusSnapshotFilter, WorkspaceSnapshot, build_workspace_snapshot};
use runtree_core::opener::open_link_with_preferences;
use runtree_core::resolver::{contains_unallocated_port, resolve_task};
use runtree_core::worktrees::{
    HydrateOptions, create_worktree, discover_repo_context, hydrate_worktree,
    register_worktree_metadata,
};
use runtree_daemon::client::DaemonClient;
use runtree_daemon::live::resolve_service_context;
use runtree_daemon::orchestrator::{
    StartOptions, StopOptions, collect_caller_env, execute_task, restart_service_or_deployment,
    start_deployment, stop_all_deployments, stop_selection,
};
use runtree_protocol::{
    CreateSplitRequest, ExitCode, PaneInfo, RepoContext, RepoStatusSnapshot, RpcPushEvent,
    RuntreeConfig, RuntreeError, RuntreeResult, ServiceScope,
};

use crate::input::{encode_key_event, is_exit_input_mode};
use crate::pane_view::LocalPaneBuffer;
use crate::ui::{ActiveModal, FocusArea, HitRegions, ToolbarAction, UiStateView, draw_workspace};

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

fn diagnostic_text(error: &RuntreeError) -> String {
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

fn action_failure(error: RuntreeError) -> BgOutcome {
    if error.code == "VERIFY_FAILED"
        || error.code.starts_with("TASK_")
        || error.code.starts_with("SERVICE_")
    {
        BgOutcome::Diagnostic(diagnostic_text(&error))
    } else {
        BgOutcome::ActionError(error.message)
    }
}

enum RunAction {
    Task(String),
    Open(String),
    Split(String, usize),
}

// Snapshots are for display only: they contain redacted links and never fetch
// dynamic inputs. Resolve live values only for the action the user requested.
fn launch_action(
    ctx: &RepoContext,
    config: &RuntreeConfig,
    worktree: &runtree_protocol::WorktreeInfo,
    selection: &str,
    action: RunAction,
    busy_label: &mut Option<String>,
    bg_tx: &mpsc::UnboundedSender<BgOutcome>,
) {
    let repo = ctx.repo_root.clone();
    let config = config.clone();
    let wt = worktree.clone();
    let key = selection.to_string();
    let tx = bg_tx.clone();
    *busy_label = Some(match &action {
        RunAction::Task(id) => format!("Running task `{id}`..."),
        RunAction::Open(id) => format!("Opening `{id}`..."),
        RunAction::Split(id, _) => format!("Opening shell in `{id}`..."),
    });
    tokio::spawn(async move {
        let result: RuntreeResult<String> = async {
            let plan = runtree_core::composition::catalog(&config).resolve(&key)?;
            if plan.key() != key {
                return Err(RuntreeError::new(
                    "RUN_CONFIG_CHANGED",
                    "Dependencies changed. Review the selection before continuing.",
                    ExitCode::Conflict,
                ));
            }
            let configured = !matches!(action, RunAction::Split(..));
            let resolved =
                resolve_service_context(&config, &repo, &wt, &key, false, configured).await?;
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
                            worktree_slug: wt.slug,
                            worktree_path: wt.path,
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
    mut ctx: RepoContext,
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
        status: mut snapshot,
        mut configs,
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
    let mut reconnect_at: Option<tokio::time::Instant> = None;
    let mut reconnect_in_flight = false;
    let mut reconnect_backoff_ms: u64 = INITIAL_RECONNECT_BACKOFF_MS;
    let mut subscribed_pane_ids: Option<Vec<String>> = None;

    let mut filtered_wt_indices: Vec<usize> = (0..snapshot.worktrees.len()).collect();
    let mut selected_wt_pos = initial_worktree(
        &snapshot,
        &ctx.current_worktree_path,
        launch_opts.initial_worktree_path.as_deref(),
    );
    let mut initial_composer_request: Option<runtree_core::composition::Request> = None;
    let mut selected_dep_idx = launch_opts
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
    let mut selected_svc_idx: usize = launch_opts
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
    let mut compare_svc_idx: usize = 1;
    let mut focused_pane_id: Option<String> = None;
    let mut focus = FocusArea::Services;
    let mut input_mode = false;
    let mut zoomed = false;
    let mut compare_mode = false;
    let mut mouse_enabled = true;
    let mut filter_text = String::new();
    let mut status_message = String::from("Ready");
    let mut pending_run: Option<(String, String)> = None;
    let mut busy_label: Option<String> = None;
    let mut modal = if let Some(group) = snapshot.worktrees.get(selected_wt_pos)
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
    let mut pane_buffers: HashMap<String, LocalPaneBuffer> = HashMap::new();
    let mut hits = HitRegions::default();

    let (bg_tx, mut bg_rx) = mpsc::unbounded_channel::<BgOutcome>();
    let refresh_coord = RefreshCoordinator::default();
    let mut event_stream = EventStream::new();
    let mut refresh_interval = tokio::time::interval(IDLE_REFRESH_INTERVAL);
    refresh_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    // Consume the immediate initial tick (we just loaded `snapshot` above).
    refresh_interval.tick().await;

    // Pre-focus initial pane if available
    sync_focused_pane(
        &snapshot,
        &filtered_wt_indices,
        selected_wt_pos,
        selected_dep_idx,
        selected_svc_idx,
        &mut focused_pane_id,
    );

    let mut dirty = true;
    let mut last_draw = tokio::time::Instant::now()
        .checked_sub(FRAME_INTERVAL)
        .unwrap_or_else(tokio::time::Instant::now);
    let mut render_deadline: Option<tokio::time::Instant> = None;

    loop {
        let selected = filtered_wt_indices
            .get(selected_wt_pos)
            .and_then(|&idx| snapshot.worktrees.get(idx));
        let loaded = selected.and_then(|g| configs.get(&g.worktree.path));
        let task_ids: Vec<_> = loaded
            .filter(|_| matches!(modal, ActiveModal::TaskPicker { .. }))
            .into_iter()
            .flat_map(|l| &l.config.tasks)
            .map(|(id, task)| (id.clone(), task.description.clone()))
            .collect();
        // 1. Sync scoped daemon subscription whenever visible panes change (prevents hidden-pane
        //    log floods over the Unix socket while preserving all lifecycle events).
        let mut visible_pane_ids = collect_visible_pane_ids(
            &snapshot,
            &filtered_wt_indices,
            selected_wt_pos,
            selected_dep_idx,
            selected_svc_idx,
            compare_svc_idx,
            compare_mode,
        );
        visible_pane_ids.sort();
        if subscribed_pane_ids.as_ref() != Some(&visible_pane_ids)
            && let Some(mut sub) = sub_client.take()
        {
            let pane_ids = visible_pane_ids.clone();
            let status_only = pane_ids.is_empty();
            let tx = bg_tx.clone();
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
            if !pane_buffers.contains_key(pane_id) {
                pane_buffers.insert(pane_id.clone(), LocalPaneBuffer::new(80, 24));
                dirty = true;
                let tx = bg_tx.clone();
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
        let should_draw = dirty && render_deadline.map(|d| now >= d).unwrap_or(true);
        if should_draw {
            let view = UiStateView {
                snapshot: &snapshot,
                filtered_wt_indices: &filtered_wt_indices,
                selected_wt_pos,
                selected_dep_idx,
                selected_svc_idx,
                compare_svc_idx,
                focused_pane_id: focused_pane_id.as_deref(),
                focus,
                input_mode,
                zoomed,
                compare_mode,
                mouse_enabled,
                filter_text: &filter_text,
                status_message: &status_message,
                busy_label: busy_label.as_deref(),
                modal: &modal,
                task_ids: &task_ids,
                pane_buffers: &pane_buffers,
            };
            terminal
                .draw(|f| draw_workspace(f, &view, &mut hits))
                .map_err(|e| {
                    RuntreeError::new("TERMINAL_ERROR", e.to_string(), ExitCode::GeneralError)
                })?;
            dirty = false;
            render_deadline = None;
            last_draw = tokio::time::Instant::now();

            // Propagate any PTY pane geometry changes to the local buffer & daemon
            for (_, inner, pane_id) in &hits.panes {
                let cols = inner.width.max(10);
                let rows = inner.height.max(4);
                let entry = pane_buffers
                    .entry(pane_id.clone())
                    .or_insert_with(|| LocalPaneBuffer::new(cols, rows));
                if entry.resize(cols, rows) {
                    let _ = rpc_tx.try_send(DaemonRpcCmd::ResizePane {
                        pane_id: pane_id.clone(),
                        cols,
                        rows,
                    });
                }
            }
        }

        let frame_wait = async {
            if let Some(dl) = render_deadline {
                tokio::time::sleep_until(dl).await;
            } else {
                std::future::pending::<()>().await;
            }
        };
        let reconnect_wait = async {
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
                reconnect_at = None;
                if !reconnect_in_flight {
                    reconnect_in_flight = true;
                    let tx = bg_tx.clone();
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
                        if !input_mode && (size.width < 40 || size.height < 12)
                            && crate::menu::exit(key, false).is_none()
                            && !(modal == ActiveModal::None && key.code == KeyCode::Char('q')) {
                            continue;
                        }
                        if handle_key_event(
                            key,
                            &mut ctx,
                            loaded,
                            &explicit_config,
                            &snapshot,
                            &mut filtered_wt_indices,
                            &mut selected_wt_pos,
                            &mut selected_dep_idx,
                            &mut selected_svc_idx,
                            &mut compare_svc_idx,
                            &mut focused_pane_id,
                            &mut focus,
                            &mut input_mode,
                            &mut zoomed,
                            &mut compare_mode,
                            &mut mouse_enabled,
                            &mut term_guard,
                            &mut filter_text,
                            &mut status_message,
                            &mut busy_label,
                            &mut modal,
                            &task_ids,
                            &mut pane_buffers,
                            &rpc_tx,
                            &bg_tx,
                        ) {
                            break;
                        }
                        dirty = true;
                        render_deadline = None;
                    }
                    Event::Paste(text) => {
                        if input_mode {
                            if let Some(ref pid) = focused_pane_id {
                                if let Some(buf) = pane_buffers.get_mut(pid) {
                                    buf.reset_scroll();
                                }
                                send_pane_input(&rpc_tx, pid, text.as_bytes());
                            }
                        } else if let ActiveModal::NewWorktree { ref mut input } = modal {
                            for ch in text.chars() {
                                if ch != '\r' && ch != '\n' && !ch.is_control() {
                                    input.push(ch);
                                }
                            }
                        } else if let ActiveModal::Filter { ref mut input, .. } = modal {
                            for ch in text.chars() {
                                if ch != '\r' && ch != '\n' && !ch.is_control() {
                                    input.push(ch);
                                }
                            }
                            filter_text = input.clone();
                            recompute_filter(
                                &snapshot,
                                &filter_text,
                                &mut filtered_wt_indices,
                                &mut selected_wt_pos,
                            );
                        }
                        dirty = true;
                        render_deadline = None;
                    }
                    Event::Mouse(me) => {
                        // Ignore mouse motion/release events completely (no hover UI; prevents redraw storms).
                        if matches!(
                            me.kind,
                            MouseEventKind::Down(MouseButton::Left)
                                | MouseEventKind::ScrollUp
                                | MouseEventKind::ScrollDown
                        ) {
                            handle_mouse_event(
                                me,
                                &ctx,
                                loaded,
                                &explicit_config,
                                &snapshot,
                                &filtered_wt_indices,
                                &mut selected_wt_pos,
                                &mut selected_dep_idx,
                                &mut selected_svc_idx,
                                &mut focused_pane_id,
                                &mut focus,
                                &mut input_mode,
                                &mut zoomed,
                                &mut compare_mode,
                                &mut status_message,
                                &mut busy_label,
                                &mut modal,
                                &hits,
                                &mut pane_buffers,
                                &bg_tx,
                            );
                            dirty = true;
                            render_deadline = None;
                        }
                    }
                    Event::Resize(_, _) => {
                        dirty = true;
                        render_deadline = None;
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
                            if let Some(buf) = pane_buffers.get_mut(&pane_id)
                                && let Ok(bytes) = B64.decode(&data_b64) {
                                    buf.push_bytes(&bytes);
                                    dirty = true;
                                    if render_deadline.is_none() {
                                        let next_frame = last_draw + FRAME_INTERVAL;
                                        if next_frame > tokio::time::Instant::now() {
                                            render_deadline = Some(next_frame);
                                        }
                                    }
                                }
                        }
                        RpcPushEvent::PaneRemoved { pane_id } => {
                            pane_buffers.remove(&pane_id);
                            spawn_snapshot_refresh(
                                &ctx,
                                &explicit_config,
                                &bg_tx,
                                &refresh_coord,
                                PUSH_REFRESH_DEBOUNCE_MS,
                            );
                            dirty = true;
                            render_deadline = None;
                        }
                        RpcPushEvent::PaneHealth {
                            service_id,
                            health,
                            consecutive_failures,
                            last_health_error,
                            ..
                        } => {
                            if health == runtree_protocol::ServiceHealthState::Degraded {
                                status_message = format!(
                                    "▲ {service_id} health degraded ({consecutive_failures} failure(s))"
                                );
                            } else if health == runtree_protocol::ServiceHealthState::Unhealthy {
                                let detail = last_health_error
                                    .as_deref()
                                    .map(|e| format!(": {e}"))
                                    .unwrap_or_default();
                                status_message = format!("✖ {service_id} unhealthy{detail}");
                            }
                            spawn_snapshot_refresh(
                                &ctx,
                                &explicit_config,
                                &bg_tx,
                                &refresh_coord,
                                PUSH_REFRESH_DEBOUNCE_MS,
                            );
                            dirty = true;
                            render_deadline = None;
                        }
                        RpcPushEvent::PaneStatus { .. }
                        | RpcPushEvent::PaneAdded(_)
                        | RpcPushEvent::RoutesChanged
                        | RpcPushEvent::StartCancelled { .. } => {
                            spawn_snapshot_refresh(
                                &ctx,
                                &explicit_config,
                                &bg_tx,
                                &refresh_coord,
                                PUSH_REFRESH_DEBOUNCE_MS,
                            );
                        }
                        RpcPushEvent::Observation(_) | RpcPushEvent::Traffic(_) => {}
                    },
                    Ok(None) | Err(_) => {
                        // Daemon disconnected or restarted: drop dead socket immediately and
                        // backoff-reconnect so we NEVER busy-spin at 100% CPU on EOF!
                        sub_client = None;
                        let _ = rpc_tx.try_send(DaemonRpcCmd::Reset);
                        subscribed_pane_ids = None;
                        if !reconnect_in_flight {
                            reconnect_at = Some(
                                tokio::time::Instant::now()
                                    + Duration::from_millis(reconnect_backoff_ms),
                            );
                            reconnect_backoff_ms =
                                (reconnect_backoff_ms * 2).min(MAX_RECONNECT_BACKOFF_MS);
                        }
                        status_message = "Daemon disconnected — reconnecting...".into();
                        dirty = true;
                        render_deadline = None;
                    }
                }
            }
            Some(outcome) = bg_rx.recv() => {
                match outcome {
                    BgOutcome::Snapshot(workspace, new_ctx) => {
                        // Keep the user's selection by identity across insertions,
                        // deletions, environment changes and service reordering.
                        let old_path = selected.map(|g| g.worktree.path.clone());
                        let old_dep = selected.and_then(|g| g.deployments.get(selected_dep_idx));
                        let old_env = old_dep.map(|d| d.env_name.clone());
                        let old_service = old_dep.and_then(|d| d.services.get(selected_svc_idx)).map(|s| s.id.clone());
                        ctx = *new_ctx;
                        snapshot = workspace.status;
                        configs = workspace.configs;
                        // Evict dead/removed panes from `pane_buffers` to prevent unbounded RAM growth
                        let live_ids: HashSet<&str> = snapshot
                            .worktrees
                            .iter()
                            .flat_map(|wg| wg.deployments.iter())
                            .flat_map(|d| d.services.iter())
                            .flat_map(|s| s.panes.iter())
                            .map(|p| p.pane_id.as_str())
                            .collect();
                        pane_buffers.retain(|id, _| live_ids.contains(id.as_str()));

                        recompute_filter(&snapshot, &filter_text, &mut filtered_wt_indices, &mut selected_wt_pos);
                        let same = filtered_wt_indices.iter().position(|&i| {
                            Some(&snapshot.worktrees[i].worktree.path) == old_path.as_ref()
                        });
                        if let Some(pos) = same {
                            selected_wt_pos = pos;
                        }
                        let group = same.map(|pos| &snapshot.worktrees[filtered_wt_indices[pos]]);
                        let just_started = pending_run.as_ref().and_then(|(path, id)| {
                            let g = group.filter(|g| &g.worktree.path == path)?;
                            g.deployments.iter().position(|d| &d.deployment_id == id)
                        });
                        if just_started.is_some() || pending_run.as_ref().is_some_and(|(path, _)| Some(path) != old_path.as_ref()) {
                            pending_run = None;
                        }
                        selected_dep_idx = just_started.or_else(|| group.and_then(|g| g.deployments.iter()
                            .position(|d| Some(&d.env_name) == old_env.as_ref()))).unwrap_or(0);
                        let dep = group.and_then(|g| g.deployments.get(selected_dep_idx));
                        selected_svc_idx = dep.and_then(|d| d.services.iter()
                            .position(|s| Some(&s.id) == old_service.as_ref())).unwrap_or(0);
                        if same.is_none() || group.is_some_and(|g| g.config_path.is_none()) {
                            if !matches!(
                                modal,
                                ActiveModal::Filter { .. }
                                    | ActiveModal::Help(_)
                                    | ActiveModal::Diagnostic(..)
                            ) {
                                modal = ActiveModal::None;
                            }
                        } else if let ActiveModal::Compose(ref mut editor) = modal {
                            if let Some(loaded) = group.and_then(|g| configs.get(&g.worktree.path)) {
                                editor.update(&loaded.config);
                            } else {
                                modal = ActiveModal::None;
                            }
                        } else if dep.map(|d| &d.env_name) != old_env.as_ref()
                            && !matches!(
                                modal,
                                ActiveModal::Filter { .. }
                                    | ActiveModal::Help(_)
                                    | ActiveModal::Diagnostic(..)
                            )
                        {
                            modal = ActiveModal::None;
                        }
                        clamp_selections(&snapshot, &filtered_wt_indices, selected_wt_pos, &mut selected_dep_idx, &mut selected_svc_idx);
                        let old_focus = focused_pane_id.clone();
                        sync_focused_pane(
                            &snapshot,
                            &filtered_wt_indices,
                            selected_wt_pos,
                            selected_dep_idx,
                            selected_svc_idx,
                            &mut focused_pane_id,
                        );
                        if old_focus != focused_pane_id {
                            input_mode = false;
                        }
                        dirty = true;
                        render_deadline = None;
                    }
                    BgOutcome::TaskProgress(label) => {
                        busy_label = Some(label);
                        dirty = true;
                        render_deadline = None;
                    }
                    BgOutcome::Started { path, id, message } => {
                        busy_label = None;
                        status_message = message;
                        pending_run = Some((path, id));
                        spawn_snapshot_refresh(&ctx, &explicit_config, &bg_tx, &refresh_coord, 0);
                        dirty = true;
                        render_deadline = None;
                    }
                    BgOutcome::ActionDone { message, refresh } => {
                        busy_label = None;
                        if let ActiveModal::Compose(ref mut editor) = modal {
                            editor.set_message(message.clone());
                        }
                        status_message = message;
                        if refresh {
                            spawn_snapshot_refresh(&ctx, &explicit_config, &bg_tx, &refresh_coord, 0);
                        }
                        dirty = true;
                        render_deadline = None;
                    }
                    BgOutcome::Diagnostic(text) => {
                        busy_label = None;
                        status_message = text.lines().next().unwrap_or_default().into();
                        modal = ActiveModal::Diagnostic(text, 0);
                        spawn_snapshot_refresh(&ctx, &explicit_config, &bg_tx, &refresh_coord, 0);
                        dirty = true;
                        render_deadline = None;
                    }
                    BgOutcome::ActionError(err) => {
                        busy_label = None;
                        if let ActiveModal::Compose(ref mut editor) = modal {
                            editor.set_message(err.clone());
                        }
                        status_message = format!("Error: {err}");
                        dirty = true;
                        render_deadline = None;
                    }
                    BgOutcome::PaneSnapshot { pane_id, replay } => {
                        if let Some(buf) = pane_buffers.get_mut(&pane_id) {
                            buf.hydrate(&replay);
                            dirty = true;
                            render_deadline = None;
                        }
                    }
                    BgOutcome::Subscribed {
                        sub,
                        subscribed_pane_ids: sub_ids,
                    } => {
                        sub_client = Some(*sub);
                        subscribed_pane_ids = Some(sub_ids);
                    }
                    BgOutcome::SubscribeFailed => {
                        sub_client = None;
                        let _ = rpc_tx.try_send(DaemonRpcCmd::Reset);
                        subscribed_pane_ids = None;
                        if !reconnect_in_flight {
                            reconnect_at = Some(
                                tokio::time::Instant::now()
                                    + Duration::from_millis(reconnect_backoff_ms),
                            );
                            reconnect_backoff_ms =
                                (reconnect_backoff_ms * 2).min(MAX_RECONNECT_BACKOFF_MS);
                        }
                        status_message = "Daemon disconnected — reconnecting...".into();
                        dirty = true;
                        render_deadline = None;
                    }
                    BgOutcome::Reconnected {
                        sub,
                        subscribed_pane_ids: sub_ids,
                    } => {
                        reconnect_in_flight = false;
                        sub_client = Some(*sub);
                        let _ = rpc_tx.try_send(DaemonRpcCmd::Reset);
                        subscribed_pane_ids = Some(sub_ids);
                        reconnect_backoff_ms = INITIAL_RECONNECT_BACKOFF_MS;
                        status_message = "Reconnected to runtree daemon".into();
                        spawn_snapshot_refresh(&ctx, &explicit_config, &bg_tx, &refresh_coord, 0);
                        dirty = true;
                        render_deadline = None;
                    }
                    BgOutcome::ReconnectFailed => {
                        reconnect_in_flight = false;
                        reconnect_at = Some(
                            tokio::time::Instant::now()
                                + Duration::from_millis(reconnect_backoff_ms),
                        );
                        reconnect_backoff_ms =
                            (reconnect_backoff_ms * 2).min(MAX_RECONNECT_BACKOFF_MS);
                    }
                }
            }
            _ = refresh_interval.tick() => {
                spawn_snapshot_refresh(&ctx, &explicit_config, &bg_tx, &refresh_coord, 0);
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

fn recompute_filter(
    snapshot: &RepoStatusSnapshot,
    filter_text: &str,
    filtered: &mut Vec<usize>,
    selected_wt_pos: &mut usize,
) {
    let q = filter_text.trim().to_ascii_lowercase();
    *filtered = snapshot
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
    if *selected_wt_pos >= filtered.len() {
        *selected_wt_pos = filtered.len().saturating_sub(1);
    }
}

fn clamp_selections(
    snapshot: &RepoStatusSnapshot,
    filtered: &[usize],
    selected_wt_pos: usize,
    selected_dep_idx: &mut usize,
    selected_svc_idx: &mut usize,
) {
    if let Some(wg) = filtered
        .get(selected_wt_pos)
        .and_then(|&idx| snapshot.worktrees.get(idx))
    {
        if *selected_dep_idx >= wg.deployments.len() {
            *selected_dep_idx = wg.deployments.len().saturating_sub(1);
        }
        if let Some(dep) = wg.deployments.get(*selected_dep_idx)
            && *selected_svc_idx >= dep.services.len()
        {
            *selected_svc_idx = dep.services.len().saturating_sub(1);
        }
    }
}

fn sync_focused_pane(
    snapshot: &RepoStatusSnapshot,
    filtered: &[usize],
    selected_wt_pos: usize,
    selected_dep_idx: usize,
    selected_svc_idx: usize,
    focused_pane_id: &mut Option<String>,
) {
    let panes: &[PaneInfo] = filtered
        .get(selected_wt_pos)
        .and_then(|&idx| snapshot.worktrees.get(idx))
        .and_then(|wg| wg.deployments.get(selected_dep_idx))
        .and_then(|d| d.services.get(selected_svc_idx))
        .map(|s| s.panes.as_slice())
        .unwrap_or(&[]);
    if panes.is_empty() {
        *focused_pane_id = None;
        return;
    }
    if let Some(ref cur) = *focused_pane_id
        && panes.iter().any(|p| &p.pane_id == cur)
    {
        return;
    }
    *focused_pane_id = Some(panes[0].pane_id.clone());
}

fn collect_visible_pane_ids(
    snapshot: &RepoStatusSnapshot,
    filtered: &[usize],
    selected_wt_pos: usize,
    selected_dep_idx: usize,
    selected_svc_idx: usize,
    compare_svc_idx: usize,
    compare_mode: bool,
) -> Vec<String> {
    let Some(dep) = filtered
        .get(selected_wt_pos)
        .and_then(|&idx| snapshot.worktrees.get(idx))
        .and_then(|wg| wg.deployments.get(selected_dep_idx))
    else {
        return vec![];
    };
    let mut ids = Vec::new();
    if let Some(svc) = dep.services.get(selected_svc_idx) {
        for p in &svc.panes {
            ids.push(p.pane_id.clone());
        }
    }
    if compare_mode && dep.services.len() >= 2 {
        let right_idx = if compare_svc_idx == selected_svc_idx {
            (selected_svc_idx + 1) % dep.services.len()
        } else {
            compare_svc_idx % dep.services.len()
        };
        if let Some(p) = dep.services[right_idx].panes.first() {
            ids.push(p.pane_id.clone());
        }
    }
    ids
}

#[allow(clippy::too_many_arguments)]
fn trigger_toolbar_action(
    action: ToolbarAction,
    ctx: &RepoContext,
    loaded: Option<&LoadedConfig>,
    explicit_config: &Option<PathBuf>,
    snapshot: &RepoStatusSnapshot,
    filtered: &[usize],
    selected_wt_pos: usize,
    selected_dep_idx: usize,
    selected_svc_idx: usize,
    zoomed: &mut bool,
    compare_mode: &mut bool,
    status_message: &mut String,
    busy_label: &mut Option<String>,
    modal: &mut ActiveModal,
    bg_tx: &mpsc::UnboundedSender<BgOutcome>,
) {
    let cur_wg = filtered
        .get(selected_wt_pos)
        .and_then(|&idx| snapshot.worktrees.get(idx));
    let cur_dep = cur_wg.and_then(|w| w.deployments.get(selected_dep_idx));
    if loaded.is_none() && !matches!(action, ToolbarAction::StopAll | ToolbarAction::Stop) {
        *status_message = "Select a configured worktree first".into();
        return;
    }

    match action {
        ToolbarAction::Start => {
            if let (Some(loaded), Some(group)) = (loaded, cur_wg) {
                *modal = ActiveModal::Compose(crate::composer::Composer::workspace(
                    &loaded.config,
                    &group.worktree,
                    None,
                    explicit_config.as_deref(),
                ));
            }
        }
        ToolbarAction::Stop => {
            if let (Some(wg), Some(dep)) = (cur_wg, cur_dep) {
                let ctx_c = ctx.clone();
                let wt_c = wg.worktree.clone();
                let env_c = dep.env_name.clone();
                let tx = bg_tx.clone();
                *busy_label = Some(format!("Stopping {} ({})...", wt_c.slug, env_c));
                tokio::spawn(async move {
                    match stop_selection(&ctx_c, &wt_c, &env_c, None, &StopOptions::default()).await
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
            if let (Some(wg), Some(dep), Some(loaded)) = (cur_wg, cur_dep, loaded) {
                let svc_id = dep.services.get(selected_svc_idx).map(|s| s.id.clone());
                let Ok(plan) =
                    runtree_core::composition::catalog(&loaded.config).resolve(&dep.env_name)
                else {
                    *status_message =
                        "Dependencies changed. Stop this run and start the new selection.".into();
                    return;
                };
                if plan.protected.is_empty() {
                    launch_restart(
                        ctx,
                        &loaded.config,
                        &loaded.config_path,
                        &wg.worktree,
                        &dep.env_name,
                        svc_id,
                        busy_label,
                        bg_tx,
                    );
                } else {
                    *modal = ActiveModal::ConfirmEnv {
                        confirmation: Default::default(),
                        plan,
                        restart: Some(svc_id),
                        editor: None,
                        worktree: wg.worktree.path.clone(),
                    };
                }
            }
        }
        ToolbarAction::Task => {
            *modal = ActiveModal::TaskPicker {
                selected: 0,
                scroll: 0,
            };
        }
        ToolbarAction::Open => {
            *modal = ActiveModal::LinkPicker {
                selected: 0,
                scroll: 0,
            };
        }
        ToolbarAction::AddSplit => {
            if let (Some(wg), Some(dep), Some(loaded)) = (cur_wg, cur_dep, loaded)
                && let Some(svc_st) = dep.services.get(selected_svc_idx)
            {
                if svc_st.origin != runtree_protocol::ServiceOrigin::Runtree {
                    *status_message = "Choose a service started by runtree to open a shell".into();
                    return;
                }
                launch_action(
                    ctx,
                    &loaded.config,
                    &wg.worktree,
                    &dep.env_name,
                    RunAction::Split(svc_st.id.clone(), svc_st.panes.len() + 1),
                    busy_label,
                    bg_tx,
                );
            }
        }
        ToolbarAction::Zoom => {
            *zoomed = !*zoomed;
            *status_message = if *zoomed {
                "Zoomed focused pane".into()
            } else {
                "Restored split layout".into()
            };
        }
        ToolbarAction::Compare => {
            *compare_mode = !*compare_mode;
            *status_message = if *compare_mode {
                "Compare mode ON (press ] to cycle right service)".into()
            } else {
                "Compare mode OFF".into()
            };
        }
        ToolbarAction::NewWorktree => {
            *modal = ActiveModal::NewWorktree {
                input: String::new(),
            };
        }
        ToolbarAction::StopAll => {
            let ctx_c = ctx.clone();
            let tx = bg_tx.clone();
            *busy_label = Some("Stopping all runs...".into());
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

#[allow(clippy::too_many_arguments)]
fn launch_restart(
    ctx: &RepoContext,
    config: &RuntreeConfig,
    config_path: &std::path::Path,
    worktree: &runtree_protocol::WorktreeInfo,
    env: &str,
    svc_id: Option<String>,
    busy_label: &mut Option<String>,
    bg_tx: &mpsc::UnboundedSender<BgOutcome>,
) {
    let ctx_c = ctx.clone();
    let cfg_c = config.clone();
    let path_c = config_path.to_path_buf();
    let wt_c = worktree.clone();
    let env_c = env.to_owned();
    let tx = bg_tx.clone();
    let label = svc_id.as_deref().unwrap_or("run").to_string();
    *busy_label = Some(format!("Restarting {label}..."));
    let svc_list: Vec<String> = svc_id.clone().into_iter().collect();
    tokio::spawn(async move {
        match restart_service_or_deployment(&ctx_c, &cfg_c, &path_c, &wt_c, &env_c, &svc_list, true)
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

#[allow(clippy::too_many_arguments)]
fn launch_start(
    ctx: &RepoContext,
    config: &RuntreeConfig,
    config_path: &Path,
    worktree: &runtree_protocol::WorktreeInfo,
    plan: runtree_core::composition::Composition,
    busy_label: &mut Option<String>,
    status_message: &mut String,
    bg_tx: &mpsc::UnboundedSender<BgOutcome>,
) {
    let ctx_c = ctx.clone();
    let cfg_c = config.clone();
    let path_c = config_path.to_path_buf();
    let wt_c = worktree.clone();
    let env_c = plan.key();
    let tx = bg_tx.clone();
    *busy_label = Some(format!("Starting {} ({})...", wt_c.slug, env_c));
    *status_message = format!("Starting {} ({})...", wt_c.slug, env_c);
    tokio::spawn(async move {
        if cfg_c.worktree.auto_hydrate {
            let h_ctx = ctx_c.clone();
            let h_cfg = cfg_c.clone();
            let h_path = path_c.clone();
            let h_wt = wt_c.clone();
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
        } else if !wt_c.is_main {
            let r_ctx = ctx_c.clone();
            let r_cfg = cfg_c.clone();
            let r_path = path_c.clone();
            let r_wt = wt_c.clone();
            let _ = tokio::task::spawn_blocking(move || {
                register_worktree_metadata(&r_ctx, &r_cfg, Some(r_path.as_path()), &r_wt);
            })
            .await;
        }

        if let Err(e) = runtree_daemon::orchestrator::preflight_start_fixed_ports(
            &ctx_c, &cfg_c, &wt_c, &plan, false,
        )
        .await
        {
            let _ = tx.send(action_failure(e));
            return;
        }
        let prepared = match runtree_daemon::orchestrator::prepare_with_progress(
            &ctx_c,
            &cfg_c,
            &wt_c,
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
        let _ = tx.send(BgOutcome::TaskProgress(format!("Starting {}", wt_c.slug)));
        match start_deployment(
            &ctx_c,
            &cfg_c,
            prepared,
            &wt_c,
            &env_c,
            &StartOptions {
                wait_ready: true,
                run_tasks: true,
                run_verify: true,
                no_reuse: false,
                proxy_override: None,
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
                    path: wt_c.path,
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

#[allow(clippy::too_many_arguments)]
fn handle_key_event(
    key: KeyEvent,
    ctx: &mut RepoContext,
    loaded: Option<&LoadedConfig>,
    explicit_config: &Option<PathBuf>,
    snapshot: &RepoStatusSnapshot,
    filtered: &mut Vec<usize>,
    selected_wt_pos: &mut usize,
    selected_dep_idx: &mut usize,
    selected_svc_idx: &mut usize,
    compare_svc_idx: &mut usize,
    focused_pane_id: &mut Option<String>,
    focus: &mut FocusArea,
    input_mode: &mut bool,
    zoomed: &mut bool,
    compare_mode: &mut bool,
    mouse_enabled: &mut bool,
    term_guard: &mut TerminalGuard,
    filter_text: &mut String,
    status_message: &mut String,
    busy_label: &mut Option<String>,
    modal: &mut ActiveModal,
    task_ids: &[(String, Option<String>)],
    pane_buffers: &mut HashMap<String, LocalPaneBuffer>,
    rpc_tx: &mpsc::Sender<DaemonRpcCmd>,
    bg_tx: &mpsc::UnboundedSender<BgOutcome>,
) -> bool {
    // 1. Modal input handling takes top priority
    if *modal != ActiveModal::None {
        let filtering = matches!(modal, ActiveModal::Filter { .. });
        handle_modal_key(
            key,
            ctx,
            loaded,
            snapshot,
            filtered,
            selected_wt_pos,
            *selected_dep_idx,
            filter_text,
            status_message,
            busy_label,
            modal,
            task_ids,
            bg_tx,
        );
        if filtering {
            *selected_dep_idx = 0;
            *selected_svc_idx = 0;
            sync_focused_pane(snapshot, filtered, *selected_wt_pos, 0, 0, focused_pane_id);
        }
        return false;
    }

    // 2. Terminal Input Mode: forward every keystroke directly to the focused PTY!
    if *input_mode {
        if is_exit_input_mode(&key) {
            *input_mode = false;
            *status_message = "Back to workspace controls".into();
            return false;
        }
        // Allow Shift+PageUp / Shift+PageDown for local scrollback even while typing
        if key.modifiers.contains(KeyModifiers::SHIFT)
            && let Some(ref pid) = *focused_pane_id
            && let Some(buf) = pane_buffers.get_mut(pid)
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
        if let Some(ref pid) = *focused_pane_id
            && let Some(bytes) = encode_key_event(&key)
        {
            if let Some(buf) = pane_buffers.get_mut(pid) {
                buf.reset_scroll();
            }
            send_pane_input(rpc_tx, pid, &bytes);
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
            *focus = match *focus {
                FocusArea::Worktrees => FocusArea::Services,
                FocusArea::Services => FocusArea::Pane,
                FocusArea::Pane => FocusArea::Worktrees,
            };
        }
        KeyCode::Up | KeyCode::Char('k') => match *focus {
            FocusArea::Worktrees => {
                *selected_wt_pos = selected_wt_pos.saturating_sub(1);
                *selected_dep_idx = 0;
                *selected_svc_idx = 0;
                sync_focused_pane(
                    snapshot,
                    filtered,
                    *selected_wt_pos,
                    *selected_dep_idx,
                    *selected_svc_idx,
                    focused_pane_id,
                );
            }
            FocusArea::Services => {
                *selected_svc_idx = selected_svc_idx.saturating_sub(1);
                sync_focused_pane(
                    snapshot,
                    filtered,
                    *selected_wt_pos,
                    *selected_dep_idx,
                    *selected_svc_idx,
                    focused_pane_id,
                );
            }
            FocusArea::Pane => {
                if let Some(ref pid) = *focused_pane_id
                    && let Some(buf) = pane_buffers.get_mut(pid)
                {
                    buf.scroll_up(3);
                }
            }
        },
        KeyCode::Down | KeyCode::Char('j') => match *focus {
            FocusArea::Worktrees => {
                if *selected_wt_pos + 1 < filtered.len() {
                    *selected_wt_pos += 1;
                    *selected_dep_idx = 0;
                    *selected_svc_idx = 0;
                    sync_focused_pane(
                        snapshot,
                        filtered,
                        *selected_wt_pos,
                        *selected_dep_idx,
                        *selected_svc_idx,
                        focused_pane_id,
                    );
                }
            }
            FocusArea::Services => {
                let svc_len = filtered
                    .get(*selected_wt_pos)
                    .and_then(|&idx| snapshot.worktrees.get(idx))
                    .and_then(|wg| wg.deployments.get(*selected_dep_idx))
                    .map(|d| d.services.len())
                    .unwrap_or(0);
                if *selected_svc_idx + 1 < svc_len {
                    *selected_svc_idx += 1;
                    sync_focused_pane(
                        snapshot,
                        filtered,
                        *selected_wt_pos,
                        *selected_dep_idx,
                        *selected_svc_idx,
                        focused_pane_id,
                    );
                }
            }
            FocusArea::Pane => {
                if let Some(ref pid) = *focused_pane_id
                    && let Some(buf) = pane_buffers.get_mut(pid)
                {
                    buf.scroll_down(3);
                }
            }
        },
        KeyCode::Left | KeyCode::Char('h') => {
            if *focus == FocusArea::Pane {
                cycle_pane(
                    snapshot,
                    filtered,
                    *selected_wt_pos,
                    *selected_dep_idx,
                    *selected_svc_idx,
                    focused_pane_id,
                    -1,
                );
            } else {
                *selected_svc_idx = selected_svc_idx.saturating_sub(1);
                sync_focused_pane(
                    snapshot,
                    filtered,
                    *selected_wt_pos,
                    *selected_dep_idx,
                    *selected_svc_idx,
                    focused_pane_id,
                );
            }
        }
        KeyCode::Right | KeyCode::Char('l') => {
            if *focus == FocusArea::Pane {
                cycle_pane(
                    snapshot,
                    filtered,
                    *selected_wt_pos,
                    *selected_dep_idx,
                    *selected_svc_idx,
                    focused_pane_id,
                    1,
                );
            } else {
                let svc_len = filtered
                    .get(*selected_wt_pos)
                    .and_then(|&idx| snapshot.worktrees.get(idx))
                    .and_then(|wg| wg.deployments.get(*selected_dep_idx))
                    .map(|d| d.services.len())
                    .unwrap_or(0);
                if *selected_svc_idx + 1 < svc_len {
                    *selected_svc_idx += 1;
                    sync_focused_pane(
                        snapshot,
                        filtered,
                        *selected_wt_pos,
                        *selected_dep_idx,
                        *selected_svc_idx,
                        focused_pane_id,
                    );
                }
            }
        }
        KeyCode::PageUp => {
            if let Some(ref pid) = *focused_pane_id
                && let Some(buf) = pane_buffers.get_mut(pid)
            {
                buf.scroll_up(15);
            }
        }
        KeyCode::PageDown => {
            if let Some(ref pid) = *focused_pane_id
                && let Some(buf) = pane_buffers.get_mut(pid)
            {
                buf.scroll_down(15);
            }
        }
        KeyCode::Enter | KeyCode::Char('i') => {
            if focused_pane_id.is_some() {
                *focus = FocusArea::Pane;
                *input_mode = true;
                *status_message =
                    "Typing in the terminal · Ctrl+\\ returns to the workspace".into();
            }
        }
        KeyCode::Char('e') => {
            if let Some(&idx) = filtered.get(*selected_wt_pos) {
                let count = snapshot.worktrees[idx].deployments.len();
                *selected_dep_idx = (*selected_dep_idx + 1) % count.max(1);
                *selected_svc_idx = 0;
                sync_focused_pane(
                    snapshot,
                    filtered,
                    *selected_wt_pos,
                    *selected_dep_idx,
                    0,
                    focused_pane_id,
                );
            }
        }
        KeyCode::Char('w') => {
            if let Some(ref pid) = *focused_pane_id {
                let pane_id = pid.clone();
                let tx = bg_tx.clone();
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
            let svc_len = filtered
                .get(*selected_wt_pos)
                .and_then(|&idx| snapshot.worktrees.get(idx))
                .and_then(|wg| wg.deployments.get(*selected_dep_idx))
                .map(|d| d.services.len())
                .unwrap_or(1)
                .max(1);
            *compare_svc_idx = (*compare_svc_idx + 1) % svc_len;
        }
        KeyCode::Char('m') => {
            *mouse_enabled = !*mouse_enabled;
            term_guard.set_mouse(*mouse_enabled);
            *status_message = if *mouse_enabled {
                "Mouse controls on · Click a pane to type or scroll".into()
            } else {
                "Mouse controls off · Select text to copy it".into()
            };
        }
        KeyCode::Char('/') => {
            *modal = ActiveModal::Filter {
                input: filter_text.clone(),
                original: filter_text.clone(),
            };
        }
        KeyCode::Char('?') => {
            *modal = ActiveModal::Help(0);
        }
        KeyCode::Char('d') if busy_label.is_none() => {
            if let Some(dep) = filtered
                .get(*selected_wt_pos)
                .and_then(|&idx| snapshot.worktrees.get(idx))
                .and_then(|wg| wg.deployments.get(*selected_dep_idx))
            {
                let mut text = dep.deployment_id.clone();
                let mut runner = None;
                if let Some(svc) = dep.services.get(*selected_svc_idx) {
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
                *busy_label = Some("Reading diagnostics".into());
                let tx = bg_tx.clone();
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
            trigger_toolbar_action(
                action,
                ctx,
                loaded,
                explicit_config,
                snapshot,
                filtered,
                *selected_wt_pos,
                *selected_dep_idx,
                *selected_svc_idx,
                zoomed,
                compare_mode,
                status_message,
                busy_label,
                modal,
                bg_tx,
            );
        }
        _ => {}
    }

    false
}

fn cycle_pane(
    snapshot: &RepoStatusSnapshot,
    filtered: &[usize],
    selected_wt_pos: usize,
    selected_dep_idx: usize,
    selected_svc_idx: usize,
    focused_pane_id: &mut Option<String>,
    delta: isize,
) {
    let panes: &[PaneInfo] = filtered
        .get(selected_wt_pos)
        .and_then(|&idx| snapshot.worktrees.get(idx))
        .and_then(|wg| wg.deployments.get(selected_dep_idx))
        .and_then(|d| d.services.get(selected_svc_idx))
        .map(|s| s.panes.as_slice())
        .unwrap_or(&[]);
    if panes.is_empty() {
        return;
    }
    let cur_idx = focused_pane_id
        .as_deref()
        .and_then(|id| panes.iter().position(|p| p.pane_id == id))
        .unwrap_or(0) as isize;
    let next = (cur_idx + delta).rem_euclid(panes.len() as isize) as usize;
    *focused_pane_id = Some(panes[next].pane_id.clone());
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

#[allow(clippy::too_many_arguments)]
fn handle_modal_key(
    key: KeyEvent,
    ctx: &RepoContext,
    loaded: Option<&LoadedConfig>,
    snapshot: &RepoStatusSnapshot,
    filtered: &mut Vec<usize>,
    selected_wt_pos: &mut usize,
    selected_dep_idx: usize,
    filter_text: &mut String,
    status_message: &mut String,
    busy_label: &mut Option<String>,
    modal: &mut ActiveModal,
    task_ids: &[(String, Option<String>)],
    bg_tx: &mpsc::UnboundedSender<BgOutcome>,
) {
    let cur_wg = filtered
        .get(*selected_wt_pos)
        .and_then(|&idx| snapshot.worktrees.get(idx));
    let cur_dep = cur_wg.and_then(|w| w.deployments.get(selected_dep_idx));

    if crate::menu::cancelled(key) && !matches!(modal, ActiveModal::Filter { .. }) {
        *modal = ActiveModal::None;
        return;
    }
    if matches!(key.code, KeyCode::PageUp | KeyCode::PageDown) {
        let delta = if key.code == KeyCode::PageUp { -3 } else { 3 };
        let (width, height) = crossterm::terminal::size().unwrap_or((80, 24));
        let area = crate::ui::modal_menu_area(80, width, height);
        match modal {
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
                let links = cur_dep.map(|d| d.links.as_slice()).unwrap_or(&[]);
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
    match modal.clone() {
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
            let text = match modal {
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
            if let ActiveModal::Diagnostic(_, offset) | ActiveModal::Help(offset) = modal {
                *offset = next.min(limit);
            }
        }
        ActiveModal::Help(_) | ActiveModal::Diagnostic(..) => {
            if matches!(key.code, KeyCode::Esc | KeyCode::Char('?') | KeyCode::Enter) {
                *modal = ActiveModal::None;
            }
        }
        ActiveModal::Compose(mut editor) => {
            let (Some(wg), Some(loaded)) = (cur_wg, loaded) else {
                *modal = ActiveModal::None;
                return;
            };
            if editor.worktree != wg.worktree.slug {
                *modal = ActiveModal::None;
                return;
            }
            match editor.handle(key, &loaded.config, ctx.repo_root.as_ref()) {
                crate::composer::Action::Edit => {
                    if matches!(key.code, KeyCode::PageUp | KeyCode::PageDown) {
                        let (width, height) = crossterm::terminal::size().unwrap_or((80, 24));
                        editor.clamp_scroll(crate::ui::modal_menu_area(85, width, height));
                    }
                    *modal = ActiveModal::Compose(editor);
                }
                crate::composer::Action::Cancel => *modal = ActiveModal::None,
                crate::composer::Action::SavePreset(name, plan) => {
                    editor.set_message(format!("Saving preset `{name}`..."));
                    *modal = ActiveModal::Compose(editor);
                    let repo_root = PathBuf::from(&ctx.repo_root);
                    let cfg_c = loaded.config.clone();
                    let tx = bg_tx.clone();
                    tokio::spawn(async move {
                        let res = tokio::task::spawn_blocking(move || {
                            runtree_core::config::save_personal_preset(
                                &repo_root, &cfg_c, &name, &plan,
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
                        *modal = ActiveModal::None;
                        launch_start(
                            ctx,
                            &loaded.config,
                            &loaded.config_path,
                            &wg.worktree,
                            plan,
                            busy_label,
                            status_message,
                            bg_tx,
                        );
                    } else {
                        *modal = ActiveModal::ConfirmEnv {
                            confirmation: Default::default(),
                            plan,
                            restart: None,
                            editor: Some(Box::new(editor)),
                            worktree: wg.worktree.path.clone(),
                        };
                    }
                }
            }
        }
        ActiveModal::ConfirmEnv {
            editor, worktree, ..
        } if key.code == KeyCode::Esc => {
            *modal = match (editor, loaded, cur_wg) {
                (Some(mut editor), Some(loaded), Some(wg)) if wg.worktree.path == worktree => {
                    editor.update(&loaded.config);
                    ActiveModal::Compose(*editor)
                }
                _ => ActiveModal::None,
            };
        }
        ActiveModal::ConfirmEnv {
            mut confirmation,
            editor,
            plan,
            restart,
            worktree,
        } => match confirmation.handle(key) {
            Some(true) => {
                *modal = ActiveModal::None;
                if let (
                    Some(wg),
                    Some(LoadedConfig {
                        config,
                        config_path,
                        ..
                    }),
                ) = (cur_wg, loaded)
                    && wg.worktree.path == worktree
                {
                    let env_name = plan.key();
                    if !runtree_core::composition::catalog(config)
                        .resolve(&env_name)
                        .is_ok_and(|latest| {
                            latest.selections == plan.selections
                                && latest.protected == plan.protected
                        })
                    {
                        *status_message =
                            "Selection changed. Review the environments again.".into();
                        return;
                    }
                    if let Some(svc) = restart {
                        launch_restart(
                            ctx,
                            config,
                            config_path,
                            &wg.worktree,
                            &env_name,
                            svc,
                            busy_label,
                            bg_tx,
                        );
                    } else {
                        launch_start(
                            ctx,
                            config,
                            config_path,
                            &wg.worktree,
                            plan,
                            busy_label,
                            status_message,
                            bg_tx,
                        );
                    }
                }
            }
            Some(false) => *modal = ActiveModal::None,
            None => {
                if matches!(key.code, KeyCode::PageUp | KeyCode::PageDown) {
                    let (width, height) = crossterm::terminal::size().unwrap_or((80, 24));
                    let area = crate::ui::modal_menu_area(80, width, height);
                    confirmation.scroll =
                        crate::ui::confirm_env_menu(&confirmation, &plan, &restart).clamp_scroll(
                            area.width.into(),
                            area.height.into(),
                            confirmation.scroll,
                        );
                }
                *modal = ActiveModal::ConfirmEnv {
                    confirmation,
                    editor,
                    plan,
                    restart,
                    worktree,
                }
            }
        },
        ActiveModal::TaskPicker { mut selected, .. } => match key.code {
            KeyCode::Esc => *modal = ActiveModal::None,
            code if crate::menu::navigate(&mut selected, task_ids.len(), code) => {
                *modal = ActiveModal::TaskPicker {
                    selected,
                    scroll: 0,
                };
            }
            KeyCode::Enter => {
                *modal = ActiveModal::None;
                if let (
                    Some((task_id, _)),
                    Some(wg),
                    Some(dep),
                    Some(LoadedConfig { config, .. }),
                ) = (task_ids.get(selected), cur_wg, cur_dep, loaded)
                {
                    let cat = runtree_core::composition::catalog(config);
                    match cat.resolve(&dep.env_name) {
                        Err(e) => *status_message = e.message,
                        Ok(_) => {
                            let protected = cat.task_protected(&dep.env_name, task_id);
                            if !protected.is_empty() {
                                *modal = ActiveModal::ConfirmTask {
                                    confirmation: Default::default(),
                                    task_id: task_id.clone(),
                                    protected,
                                };
                            } else {
                                launch_action(
                                    ctx,
                                    config,
                                    &wg.worktree,
                                    &dep.env_name,
                                    RunAction::Task(task_id.clone()),
                                    busy_label,
                                    bg_tx,
                                );
                            }
                        }
                    }
                }
            }
            _ => {}
        },
        ActiveModal::ConfirmTask { task_id, .. } if key.code == KeyCode::Esc => {
            let selected = loaded
                .and_then(|l| l.config.tasks.keys().position(|id| id == &task_id))
                .unwrap_or(0);
            *modal = ActiveModal::TaskPicker {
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
                *modal = ActiveModal::None;
                if let (Some(wg), Some(dep), Some(LoadedConfig { config, .. })) =
                    (cur_wg, cur_dep, loaded)
                {
                    if confirm_task_matches_protection(config, &dep.env_name, &task_id, &protected)
                    {
                        launch_action(
                            ctx,
                            config,
                            &wg.worktree,
                            &dep.env_name,
                            RunAction::Task(task_id),
                            busy_label,
                            bg_tx,
                        );
                    } else {
                        *status_message =
                            "Selection changed. Review the environments again.".into();
                    }
                }
            }
            Some(false) => {
                *modal = ActiveModal::None;
                *status_message = "Task cancelled".into();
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
                *modal = ActiveModal::ConfirmTask {
                    task_id,
                    protected,
                    confirmation,
                }
            }
        },
        ActiveModal::LinkPicker { mut selected, .. } => {
            let links = cur_dep.map(|d| d.links.as_slice()).unwrap_or(&[]);
            match key.code {
                KeyCode::Esc => *modal = ActiveModal::None,
                code if crate::menu::navigate(&mut selected, links.len(), code) => {
                    *modal = ActiveModal::LinkPicker {
                        selected,
                        scroll: 0,
                    };
                }
                KeyCode::Enter => {
                    *modal = ActiveModal::None;
                    if let (Some(link), Some(wg), Some(dep), Some(loaded)) =
                        (links.get(selected), cur_wg, cur_dep, loaded)
                    {
                        launch_action(
                            ctx,
                            &loaded.config,
                            &wg.worktree,
                            &dep.env_name,
                            RunAction::Open(link.id.clone()),
                            busy_label,
                            bg_tx,
                        );
                    }
                }
                _ => {}
            }
        }
        ActiveModal::NewWorktree { mut input } => match key.code {
            KeyCode::Esc => *modal = ActiveModal::None,
            KeyCode::Backspace => {
                input.pop();
                *modal = ActiveModal::NewWorktree { input };
            }
            KeyCode::Char(c)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                input.push(c);
                *modal = ActiveModal::NewWorktree { input };
            }
            KeyCode::Enter => {
                let branch = input.trim().to_string();
                *modal = ActiveModal::None;
                if !branch.is_empty() {
                    let Some(LoadedConfig {
                        config,
                        config_path,
                        ..
                    }) = loaded
                    else {
                        return;
                    };
                    let ctx_c = ctx.clone();
                    let cfg_c = config.clone();
                    let cfg_path_c = config_path.to_path_buf();
                    let tx = bg_tx.clone();
                    *busy_label = Some(format!("Creating worktree `{branch}`..."));
                    tokio::spawn(async move {
                        let res = tokio::task::spawn_blocking(move || {
                            create_worktree(
                                &ctx_c,
                                &cfg_c,
                                Some(cfg_path_c.as_path()),
                                &branch,
                                None,
                                None,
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
                *filter_text = original;
                recompute_filter(snapshot, filter_text, filtered, selected_wt_pos);
                *modal = ActiveModal::None;
            }
            KeyCode::Backspace => {
                input.pop();
                *filter_text = input.clone();
                recompute_filter(snapshot, filter_text, filtered, selected_wt_pos);
                *modal = ActiveModal::Filter { input, original };
            }
            KeyCode::Char(c)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                input.push(c);
                *filter_text = input.clone();
                recompute_filter(snapshot, filter_text, filtered, selected_wt_pos);
                *modal = ActiveModal::Filter { input, original };
            }
            KeyCode::Enter => {
                *filter_text = input;
                recompute_filter(snapshot, filter_text, filtered, selected_wt_pos);
                *modal = ActiveModal::None;
            }
            _ => {}
        },
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_mouse_event(
    me: MouseEvent,
    ctx: &RepoContext,
    loaded: Option<&LoadedConfig>,
    explicit_config: &Option<PathBuf>,
    snapshot: &RepoStatusSnapshot,
    filtered: &[usize],
    selected_wt_pos: &mut usize,
    selected_dep_idx: &mut usize,
    selected_svc_idx: &mut usize,
    focused_pane_id: &mut Option<String>,
    focus: &mut FocusArea,
    input_mode: &mut bool,
    zoomed: &mut bool,
    compare_mode: &mut bool,
    status_message: &mut String,
    busy_label: &mut Option<String>,
    modal: &mut ActiveModal,
    hits: &HitRegions,
    pane_buffers: &mut HashMap<String, LocalPaneBuffer>,
    bg_tx: &mpsc::UnboundedSender<BgOutcome>,
) {
    if *modal != ActiveModal::None {
        return;
    }
    let col = me.column;
    let row = me.row;

    match me.kind {
        MouseEventKind::ScrollUp => {
            for (outer, _, pane_id) in &hits.panes {
                if HitRegions::contains(*outer, col, row) {
                    if let Some(buf) = pane_buffers.get_mut(pane_id) {
                        buf.scroll_up(3);
                    }
                    return;
                }
            }
        }
        MouseEventKind::ScrollDown => {
            for (outer, _, pane_id) in &hits.panes {
                if HitRegions::contains(*outer, col, row) {
                    if let Some(buf) = pane_buffers.get_mut(pane_id) {
                        buf.scroll_down(3);
                    }
                    return;
                }
            }
        }
        MouseEventKind::Down(MouseButton::Left) => {
            // 1. Check toolbar pills
            for (rect, action) in &hits.toolbar_buttons {
                if HitRegions::contains(*rect, col, row) {
                    *input_mode = false;
                    trigger_toolbar_action(
                        *action,
                        ctx,
                        loaded,
                        explicit_config,
                        snapshot,
                        filtered,
                        *selected_wt_pos,
                        *selected_dep_idx,
                        *selected_svc_idx,
                        zoomed,
                        compare_mode,
                        status_message,
                        busy_label,
                        modal,
                        bg_tx,
                    );
                    return;
                }
            }
            // 2. Check worktree rows
            for (rect, idx) in &hits.worktree_rows {
                if HitRegions::contains(*rect, col, row) {
                    *input_mode = false;
                    *focus = FocusArea::Worktrees;
                    *selected_wt_pos = *idx;
                    *selected_dep_idx = 0;
                    *selected_svc_idx = 0;
                    sync_focused_pane(
                        snapshot,
                        filtered,
                        *selected_wt_pos,
                        *selected_dep_idx,
                        *selected_svc_idx,
                        focused_pane_id,
                    );
                    return;
                }
            }
            // 3. Check service rows & tabs
            for (rect, idx) in hits.service_rows.iter().chain(hits.service_tabs.iter()) {
                if HitRegions::contains(*rect, col, row) {
                    *input_mode = false;
                    *focus = FocusArea::Services;
                    *selected_svc_idx = *idx;
                    sync_focused_pane(
                        snapshot,
                        filtered,
                        *selected_wt_pos,
                        *selected_dep_idx,
                        *selected_svc_idx,
                        focused_pane_id,
                    );
                    return;
                }
            }
            // 4. Click inside any PTY pane -> focus pane AND immediately enter Terminal Input Mode!
            for (outer, _, pane_id) in &hits.panes {
                if HitRegions::contains(*outer, col, row) {
                    *focus = FocusArea::Pane;
                    *focused_pane_id = Some(pane_id.clone());
                    *input_mode = true;
                    *status_message =
                        "Typing in the terminal · Press Ctrl+\\ or click the sidebar to return"
                            .into();
                    return;
                }
            }
        }
        _ => {}
    }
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
