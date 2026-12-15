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
use std::io::{self, Stdout};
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

use runtree_core::detector::build_repo_status_snapshot;
use runtree_core::opener::open_link_target;
use runtree_core::resolver::{
    ResolveOptions, contains_unallocated_port, resolve_deployment, resolve_task,
};
use runtree_core::worktrees::{
    HydrateOptions, create_worktree, discover_repo_context, hydrate_worktree,
    register_worktree_metadata,
};
use runtree_daemon::client::DaemonClient;
use runtree_daemon::orchestrator::{
    StartOptions, StopOptions, execute_task, restart_service_or_deployment, start_deployment,
    stop_all_deployments, stop_deployment,
};
use runtree_protocol::{
    CreateSplitRequest, ExitCode, PaneInfo, RepoContext, RepoStatusSnapshot, ResolvedLink,
    RpcPushEvent, RuntreeConfig, RuntreeError, RuntreeResult, ServiceScope,
};

use crate::input::{encode_key_event, is_exit_input_mode};
use crate::palette::{PaletteCommand, build_palette_items};
use crate::pane_view::LocalPaneBuffer;
use crate::ui::{ActiveModal, FocusArea, HitRegions, ToolbarAction, UiStateView, draw_workspace};

pub struct TuiLaunchOptions {
    pub initial_worktree_slug: Option<String>,
    pub initial_service_id: Option<String>,
}

enum BgOutcome {
    Snapshot(RepoStatusSnapshot, RepoContext),
    ActionDone { message: String, refresh: bool },
    ActionError(String),
    PaneSnapshot { pane_id: String, replay: Vec<u8> },
}

struct TerminalGuard {
    mouse_enabled: bool,
}

impl TerminalGuard {
    fn enter() -> io::Result<(Self, Terminal<CrosstermBackend<Stdout>>)> {
        enable_raw_mode()?;
        let mut stdout = io::stdout();
        execute!(
            stdout,
            EnterAlternateScreen,
            EnableMouseCapture,
            EnableBracketedPaste
        )?;
        let backend = CrosstermBackend::new(stdout);
        let terminal = Terminal::new(backend)?;
        Ok((Self { mouse_enabled: true }, terminal))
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

/// Launches the full-screen 60fps Ratatui split-pane workspace attached to `runtree-daemon`.
pub async fn run_tui(
    mut ctx: RepoContext,
    config: RuntreeConfig,
    config_path: PathBuf,
    launch_opts: TuiLaunchOptions,
) -> RuntreeResult<()> {
    // Ensure terminal restores cleanly even on panic
    let prev_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = disable_raw_mode();
        let mut stdout = io::stdout();
        let _ = execute!(
            stdout,
            Show,
            DisableBracketedPaste,
            DisableMouseCapture,
            LeaveAlternateScreen
        );
        prev_hook(info);
    }));

    // Connect/auto-spawn daemon and subscribe to live PTY push events
    let mut initial_sub = DaemonClient::connect_or_spawn().await?;
    let initial_info = initial_sub.ping().await?;
    let initial_panes = initial_sub.list_panes().await?;
    let initial_routes = initial_sub.list_routes().await?;
    let mut snapshot = build_repo_status_snapshot(
        &ctx,
        &config,
        &config_path,
        Some(&initial_info),
        &initial_panes,
        &initial_routes,
    )?;

    let mut sub_client: Option<DaemonClient> = Some(initial_sub);
    let mut rpc_client: Option<DaemonClient> = DaemonClient::connect_or_spawn().await.ok();
    let mut reconnect_at: Option<tokio::time::Instant> = None;
    let mut reconnect_backoff_ms: u64 = INITIAL_RECONNECT_BACKOFF_MS;
    let mut subscribed_pane_ids: Option<Vec<String>> = None;

    let (mut term_guard, mut terminal) = TerminalGuard::enter().map_err(|e| {
        RuntreeError::new(
            "TUI_INIT_ERROR",
            format!("Failed initializing interactive terminal: {e}"),
            ExitCode::GeneralError,
        )
    })?;

    let mut filtered_wt_indices: Vec<usize> = (0..snapshot.worktrees.len()).collect();
    let mut selected_wt_pos: usize = launch_opts
        .initial_worktree_slug
        .as_deref()
        .and_then(|slug| {
            snapshot
                .worktrees
                .iter()
                .position(|w| w.worktree.slug == slug)
        })
        .unwrap_or(0);
    let mut selected_dep_idx: usize = 0;
    let mut selected_svc_idx: usize = launch_opts
        .initial_service_id
        .as_deref()
        .and_then(|svc_id| {
            snapshot
                .worktrees
                .get(selected_wt_pos)
                .and_then(|w| w.deployments.first())
                .and_then(|d| d.services.iter().position(|s| s.id == svc_id))
        })
        .unwrap_or(0);
    let mut compare_svc_idx: usize = 1;
    let mut focused_pane_id: Option<String> = None;
    let mut focus = FocusArea::Worktrees;
    let mut input_mode = false;
    let mut zoomed = false;
    let mut compare_mode = false;
    let mut rail_hidden = false;
    let mut mouse_enabled = true;
    let mut filter_text = String::new();
    let mut status_message = String::new();
    let mut busy_label: Option<String> = None;
    let mut modal = ActiveModal::None;
    let mut pane_buffers: HashMap<String, LocalPaneBuffer> = HashMap::new();
    let mut hits = HitRegions::default();

    let task_ids: Vec<(String, Option<String>)> = config
        .tasks
        .iter()
        .map(|(id, t)| (id.clone(), t.description.clone()))
        .collect();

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
        if subscribed_pane_ids.as_ref() != Some(&visible_pane_ids) {
            if let Some(ref mut sub) = sub_client {
                let status_only = visible_pane_ids.is_empty();
                if sub
                    .subscribe_with_options(visible_pane_ids.clone(), true, status_only)
                    .await
                    .is_ok()
                {
                    subscribed_pane_ids = Some(visible_pane_ids.clone());
                } else {
                    sub_client = None;
                    rpc_client = None;
                    subscribed_pane_ids = None;
                    reconnect_at = Some(
                        tokio::time::Instant::now() + Duration::from_millis(reconnect_backoff_ms),
                    );
                    reconnect_backoff_ms = (reconnect_backoff_ms * 2).min(MAX_RECONNECT_BACKOFF_MS);
                    status_message = "Daemon disconnected — reconnecting...".into();
                    dirty = true;
                }
            }
        }

        // 2. Hydrate any visible panes that haven't loaded their daemon snapshot yet
        for pane_id in &visible_pane_ids {
            if !pane_buffers.contains_key(pane_id) {
                pane_buffers.insert(pane_id.clone(), LocalPaneBuffer::new(80, 24));
                dirty = true;
                let tx = bg_tx.clone();
                let pid_clone = pane_id.clone();
                tokio::spawn(async move {
                    if let Ok(Some(mut c)) = DaemonClient::try_connect().await {
                        if let Ok(snap) = c.snapshot_pane(&pid_clone).await {
                            let replay = B64.decode(&snap.replay_b64).unwrap_or_default();
                            let _ = tx.send(BgOutcome::PaneSnapshot {
                                pane_id: pid_clone,
                                replay,
                            });
                        }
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
                rail_hidden,
                mouse_enabled,
                filter_text: &filter_text,
                status_message: &status_message,
                busy_label: busy_label.as_deref(),
                modal: &modal,
                task_ids: &task_ids,
                pane_buffers: &pane_buffers,
            };
            let _ = terminal.draw(|f| draw_workspace(f, &view, &mut hits));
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
                    if let Some(ref mut rpc) = rpc_client {
                        if rpc.resize_pane(pane_id, cols, rows).await.is_err() {
                            rpc_client = None;
                        }
                    }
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
            _ = frame_wait => {}
            _ = reconnect_wait => {
                reconnect_at = None;
                match DaemonClient::try_connect().await {
                    Ok(Some(mut new_sub)) => {
                        let status_only = visible_pane_ids.is_empty();
                        if new_sub
                            .subscribe_with_options(visible_pane_ids.clone(), true, status_only)
                            .await
                            .is_ok()
                        {
                            sub_client = Some(new_sub);
                            rpc_client = DaemonClient::try_connect().await.ok().flatten();
                            subscribed_pane_ids = Some(visible_pane_ids.clone());
                            reconnect_backoff_ms = INITIAL_RECONNECT_BACKOFF_MS;
                            status_message = "Reconnected to runtree daemon".into();
                            spawn_snapshot_refresh(&ctx, &config, &config_path, &bg_tx, &refresh_coord, 0);
                            dirty = true;
                            render_deadline = None;
                        } else {
                            reconnect_at = Some(
                                tokio::time::Instant::now()
                                    + Duration::from_millis(reconnect_backoff_ms),
                            );
                            reconnect_backoff_ms =
                                (reconnect_backoff_ms * 2).min(MAX_RECONNECT_BACKOFF_MS);
                        }
                    }
                    _ => {
                        reconnect_at = Some(
                            tokio::time::Instant::now()
                                + Duration::from_millis(reconnect_backoff_ms),
                        );
                        reconnect_backoff_ms =
                            (reconnect_backoff_ms * 2).min(MAX_RECONNECT_BACKOFF_MS);
                    }
                }
            }
            maybe_ev = event_stream.next() => {
                let Some(Ok(ev)) = maybe_ev else {
                    break;
                };
                match ev {
                    Event::Key(key) if key.kind == KeyEventKind::Press => {
                        if handle_key_event(
                            key,
                            &mut ctx,
                            &config,
                            &config_path,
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
                            &mut rail_hidden,
                            &mut mouse_enabled,
                            &mut term_guard,
                            &mut filter_text,
                            &mut status_message,
                            &mut busy_label,
                            &mut modal,
                            &task_ids,
                            &mut pane_buffers,
                            &mut rpc_client,
                            &bg_tx,
                        ).await {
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
                                send_pane_input(&mut rpc_client, pid, text.as_bytes()).await;
                            }
                        } else {
                            match modal {
                                ActiveModal::NewWorktree { ref mut input }
                                | ActiveModal::Filter { ref mut input } => {
                                    for ch in text.chars() {
                                        if ch != '\r' && ch != '\n' && !ch.is_control() {
                                            input.push(ch);
                                        }
                                    }
                                }
                                ActiveModal::CommandPalette {
                                    ref mut query,
                                    ref mut selected,
                                } => {
                                    for ch in text.chars() {
                                        if ch != '\r' && ch != '\n' && !ch.is_control() {
                                            query.push(ch);
                                        }
                                    }
                                    *selected = 0;
                                }
                                _ => {}
                            }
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
                                &config,
                                &config_path,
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
                                &mut rail_hidden,
                                &mut mouse_enabled,
                                &mut term_guard,
                                &mut status_message,
                                &mut busy_label,
                                &mut modal,
                                &hits,
                                &mut pane_buffers,
                                &bg_tx,
                            ).await;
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
                            if let Some(buf) = pane_buffers.get_mut(&pane_id) {
                                if let Ok(bytes) = B64.decode(&data_b64) {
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
                        }
                        RpcPushEvent::PaneRemoved { pane_id } => {
                            pane_buffers.remove(&pane_id);
                            spawn_snapshot_refresh(
                                &ctx,
                                &config,
                                &config_path,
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
                                &config,
                                &config_path,
                                &bg_tx,
                                &refresh_coord,
                                PUSH_REFRESH_DEBOUNCE_MS,
                            );
                            dirty = true;
                            render_deadline = None;
                        }
                        RpcPushEvent::PaneStatus { .. }
                        | RpcPushEvent::PaneAdded(_)
                        | RpcPushEvent::RoutesChanged => {
                            spawn_snapshot_refresh(
                                &ctx,
                                &config,
                                &config_path,
                                &bg_tx,
                                &refresh_coord,
                                PUSH_REFRESH_DEBOUNCE_MS,
                            );
                        }
                    },
                    Ok(None) | Err(_) => {
                        sub_client = None;
                        rpc_client = None;
                        subscribed_pane_ids = None;
                        reconnect_at = Some(
                            tokio::time::Instant::now()
                                + Duration::from_millis(reconnect_backoff_ms),
                        );
                        reconnect_backoff_ms =
                            (reconnect_backoff_ms * 2).min(MAX_RECONNECT_BACKOFF_MS);
                        status_message = "Daemon disconnected — reconnecting...".into();
                        dirty = true;
                        render_deadline = None;
                    }
                }
            }
            Some(outcome) = bg_rx.recv() => {
                match outcome {
                    BgOutcome::Snapshot(new_snap, new_ctx) => {
                        ctx = new_ctx;
                        snapshot = new_snap;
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
                        clamp_selections(&snapshot, &filtered_wt_indices, selected_wt_pos, &mut selected_dep_idx, &mut selected_svc_idx);
                        sync_focused_pane(
                            &snapshot,
                            &filtered_wt_indices,
                            selected_wt_pos,
                            selected_dep_idx,
                            selected_svc_idx,
                            &mut focused_pane_id,
                        );
                        dirty = true;
                        render_deadline = None;
                    }
                    BgOutcome::ActionDone { message, refresh } => {
                        busy_label = None;
                        status_message = message;
                        if refresh {
                            spawn_snapshot_refresh(&ctx, &config, &config_path, &bg_tx, &refresh_coord, 0);
                        }
                        dirty = true;
                        render_deadline = None;
                    }
                    BgOutcome::ActionError(err) => {
                        busy_label = None;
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
                }
            }
            _ = refresh_interval.tick() => {
                spawn_snapshot_refresh(&ctx, &config, &config_path, &bg_tx, &refresh_coord, 0);
            }
        }
    }

    drop(term_guard);
    Ok(())
}

async fn send_pane_input(rpc_client: &mut Option<DaemonClient>, pane_id: &str, bytes: &[u8]) {
    let encoded = B64.encode(bytes);
    if rpc_client.is_none() {
        *rpc_client = DaemonClient::try_connect().await.ok().flatten();
    }
    if let Some(rpc) = rpc_client.as_mut() {
        if rpc.send_input(pane_id, &encoded).await.is_err() {
            *rpc_client = None;
        }
    }
}

fn spawn_snapshot_refresh(
    ctx: &RepoContext,
    config: &RuntreeConfig,
    config_path: &Path,
    bg_tx: &mpsc::UnboundedSender<BgOutcome>,
    coord: &RefreshCoordinator,
    debounce_ms: u64,
) {
    if coord.in_flight.swap(true, Ordering::AcqRel) {
        coord.pending.store(true, Ordering::Release);
        return;
    }

    let cwd = PathBuf::from(&ctx.current_worktree_path);
    let cfg = config.clone();
    let cfg_path = config_path.to_path_buf();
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
            let cfg_b = cfg.clone();
            let cfg_path_b = cfg_path.clone();
            let fallback_b = fallback_ctx.clone();
            let snap_res = tokio::task::spawn_blocking(move || {
                let fresh_ctx = discover_repo_context(&cwd_b).unwrap_or(fallback_b);
                build_repo_status_snapshot(
                    &fresh_ctx,
                    &cfg_b,
                    &cfg_path_b,
                    info.as_ref(),
                    &panes,
                    &routes,
                )
                .map(|snap| (snap, fresh_ctx))
            })
            .await;

            if let Ok(Ok((snap, fresh_ctx))) = snap_res {
                let _ = tx.send(BgOutcome::Snapshot(snap, fresh_ctx));
            }

            if !coord_c.pending.swap(false, Ordering::AcqRel) {
                coord_c.in_flight.store(false, Ordering::Release);
                if coord_c.pending.swap(false, Ordering::AcqRel)
                    && !coord_c.in_flight.swap(true, Ordering::AcqRel)
                {
                    continue;
                }
                break;
            }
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
        if let Some(dep) = wg.deployments.get(*selected_dep_idx) {
            if *selected_svc_idx >= dep.services.len() {
                *selected_svc_idx = dep.services.len().saturating_sub(1);
            }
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
    if let Some(ref cur) = *focused_pane_id {
        if panes.iter().any(|p| &p.pane_id == cur) {
            return;
        }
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

fn open_link_with_feedback(link: &ResolvedLink, status_message: &mut String) {
    if contains_unallocated_port(&link.url) {
        *status_message = format!(
            "Start service before opening {} (dynamic port not allocated yet)",
            link.id
        );
        return;
    }
    match open_link_target(&link.url, link.app.as_deref()) {
        Ok(runtree_core::opener::OpenOutcome::Launched) => {
            *status_message = format!("Opened {} ({})", link.id, link.url);
        }
        Ok(runtree_core::opener::OpenOutcome::HeadlessFallback) => {
            *status_message = format!("Headless — open {}: {}", link.id, link.url);
        }
        Ok(runtree_core::opener::OpenOutcome::PrintOnly) => {
            let copied = runtree_core::clipboard::copy_to_clipboard(&link.url).is_ok();
            *status_message = if copied {
                format!("Copied {} URL to clipboard: {}", link.id, link.url)
            } else {
                format!("{}: {}", link.id, link.url)
            };
        }
        Ok(runtree_core::opener::OpenOutcome::AppFallback { requested_app, .. }) => {
            let copied = runtree_core::clipboard::copy_to_clipboard(&link.url).is_ok();
            let app_note = requested_app
                .map(|a| format!("{a} unavailable — "))
                .unwrap_or_default();
            *status_message = if copied {
                format!("{app_note}copied {} URL: {}", link.id, link.url)
            } else {
                format!("{app_note}{}: {}", link.id, link.url)
            };
        }
        Err(e) => {
            *status_message = format!("Open failed: {}", e.message);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_named_task(
    task_id: &str,
    ctx: &RepoContext,
    config: &RuntreeConfig,
    snapshot: &RepoStatusSnapshot,
    filtered: &[usize],
    selected_wt_pos: usize,
    selected_dep_idx: usize,
    busy_label: &mut Option<String>,
    modal: &mut ActiveModal,
    bg_tx: &mpsc::UnboundedSender<BgOutcome>,
) {
    let cur_wg = filtered
        .get(selected_wt_pos)
        .and_then(|&idx| snapshot.worktrees.get(idx));
    let cur_dep = cur_wg.and_then(|w| w.deployments.get(selected_dep_idx));
    let (Some(wg), Some(dep)) = (cur_wg, cur_dep) else {
        return;
    };

    if let Ok(resolved) = resolve_deployment(
        config,
        &wg.worktree,
        &dep.env_name,
        &ctx.repo_root,
        &ResolveOptions::default(),
    ) {
        if let Ok(task) = resolve_task(config, &resolved, task_id) {
            if task.confirm {
                *modal = ActiveModal::ConfirmTask {
                    task_id: task_id.to_string(),
                };
            } else {
                let tx = bg_tx.clone();
                let tid = task_id.to_string();
                *busy_label = Some(format!("Running task `{tid}`..."));
                tokio::spawn(async move {
                    match execute_task(&task).await {
                        Ok(r) => {
                            let _ = tx.send(BgOutcome::ActionDone {
                                message: format!("Task `{}` completed ({}ms)", r.task_id, r.duration_ms),
                                refresh: false,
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
}

#[allow(clippy::too_many_arguments)]
async fn trigger_toolbar_action(
    action: ToolbarAction,
    ctx: &RepoContext,
    config: &RuntreeConfig,
    config_path: &Path,
    snapshot: &RepoStatusSnapshot,
    filtered: &[usize],
    selected_wt_pos: usize,
    selected_dep_idx: usize,
    selected_svc_idx: usize,
    focus: &mut FocusArea,
    zoomed: &mut bool,
    compare_mode: &mut bool,
    rail_hidden: &mut bool,
    mouse_enabled: &mut bool,
    term_guard: &mut TerminalGuard,
    status_message: &mut String,
    busy_label: &mut Option<String>,
    modal: &mut ActiveModal,
    bg_tx: &mpsc::UnboundedSender<BgOutcome>,
) {
    let cur_wg = filtered
        .get(selected_wt_pos)
        .and_then(|&idx| snapshot.worktrees.get(idx));
    let cur_dep = cur_wg.and_then(|w| w.deployments.get(selected_dep_idx));

    match action {
        ToolbarAction::Start => {
            if snapshot.available_envs.len() == 1 {
                let env_name = snapshot.available_envs[0].clone();
                if config
                    .environments
                    .get(&env_name)
                    .map(|e| e.confirm)
                    .unwrap_or(false)
                {
                    *modal = ActiveModal::ConfirmEnv { env_name };
                } else if let Some(wg) = cur_wg {
                    launch_start(
                        ctx,
                        config,
                        config_path,
                        &wg.worktree,
                        &env_name,
                        busy_label,
                        status_message,
                        bg_tx,
                    );
                }
            } else {
                let active_idx = cur_dep
                    .and_then(|d| {
                        snapshot
                            .available_envs
                            .iter()
                            .position(|e| e == &d.env_name)
                    })
                    .unwrap_or(0);
                *modal = ActiveModal::EnvPicker {
                    selected: active_idx,
                };
            }
        }
        ToolbarAction::SwitchEnv => {
            let active_idx = cur_dep
                .and_then(|d| {
                    snapshot
                        .available_envs
                        .iter()
                        .position(|e| e == &d.env_name)
                })
                .unwrap_or(0);
            *modal = ActiveModal::EnvPicker {
                selected: active_idx,
            };
        }
        ToolbarAction::Stop => {
            if let (Some(wg), Some(dep)) = (cur_wg, cur_dep) {
                let ctx_c = ctx.clone();
                let cfg_c = config.clone();
                let path_c = config_path.to_path_buf();
                let wt_c = wg.worktree.clone();
                let env_c = dep.env_name.clone();
                let tx = bg_tx.clone();
                *busy_label = Some(format!("Stopping {} ({})...", wt_c.slug, env_c));
                tokio::spawn(async move {
                    match stop_deployment(
                        &ctx_c,
                        &cfg_c,
                        &path_c,
                        &wt_c,
                        &env_c,
                        &StopOptions::default(),
                    )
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
            if let (Some(wg), Some(dep)) = (cur_wg, cur_dep) {
                let svc_id = dep.services.get(selected_svc_idx).map(|s| s.id.clone());
                let ctx_c = ctx.clone();
                let cfg_c = config.clone();
                let path_c = config_path.to_path_buf();
                let wt_c = wg.worktree.clone();
                let env_c = dep.env_name.clone();
                let tx = bg_tx.clone();
                let label = svc_id.as_deref().unwrap_or("deployment").to_string();
                *busy_label = Some(format!("Restarting {label}..."));
                let svc_list: Vec<String> = svc_id.clone().into_iter().collect();
                tokio::spawn(async move {
                    match restart_service_or_deployment(
                        &ctx_c,
                        &cfg_c,
                        &path_c,
                        &wt_c,
                        &env_c,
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
                            let _ = tx.send(BgOutcome::ActionError(e.message));
                        }
                    }
                });
            }
        }
        ToolbarAction::Task => {
            *modal = ActiveModal::TaskPicker { selected: 0 };
        }
        ToolbarAction::Open => {
            *modal = ActiveModal::LinkPicker { selected: 0 };
        }
        ToolbarAction::AddSplit => {
            if let (Some(wg), Some(dep)) = (cur_wg, cur_dep) {
                if let Some(svc_st) = dep.services.get(selected_svc_idx) {
                    if let Ok(resolved) = resolve_deployment(
                        config,
                        &wg.worktree,
                        &dep.env_name,
                        &ctx.repo_root,
                        &ResolveOptions::default(),
                    ) {
                        if let Some(svc_res) = resolved.services.iter().find(|s| s.id == svc_st.id)
                        {
                            let eff_dep_id = match svc_res.scope {
                                ServiceScope::Shared => resolved.shared_deployment_id.clone(),
                                ServiceScope::Worktree => resolved.deployment_id.clone(),
                            };
                            let split_num = svc_st.panes.len() + 1;
                            let req = CreateSplitRequest {
                                deployment_id: eff_dep_id,
                                repo_root: ctx.repo_root.clone(),
                                worktree_slug: wg.worktree.slug.clone(),
                                worktree_path: wg.worktree.path.clone(),
                                env_name: dep.env_name.clone(),
                                service_id: svc_res.id.clone(),
                                scope: svc_res.scope,
                                name: format!("shell-{split_num}"),
                                cwd: svc_res.cwd.clone(),
                                command: None,
                                env: svc_res.env.clone(),
                                caller_path: std::env::var("PATH").ok(),
                                caller_env: std::collections::BTreeMap::new(),
                                cols: 80,
                                rows: 24,
                            };
                            let tx = bg_tx.clone();
                            *busy_label = Some(format!("Opening shell split in {}...", svc_res.id));
                            tokio::spawn(async move {
                                match DaemonClient::connect_or_spawn().await {
                                    Ok(mut c) => match c.create_split(req).await {
                                        Ok(pane) => {
                                            let _ = tx.send(BgOutcome::ActionDone {
                                                message: format!("Opened split `{}`", pane.name),
                                                refresh: true,
                                            });
                                        }
                                        Err(e) => {
                                            let _ = tx.send(BgOutcome::ActionError(e.message));
                                        }
                                    },
                                    Err(e) => {
                                        let _ = tx.send(BgOutcome::ActionError(e.message));
                                    }
                                }
                            });
                        }
                    }
                }
            }
        }
        ToolbarAction::Zoom => {
            *zoomed = !*zoomed;
            if *zoomed {
                *focus = FocusArea::Pane;
            }
            *status_message = if *zoomed {
                "Zoomed focused pane".into()
            } else {
                "Restored split layout".into()
            };
        }
        ToolbarAction::Compare => {
            *compare_mode = !*compare_mode;
            *status_message = if *compare_mode {
                "Compare ON (] cycles right service)".into()
            } else {
                "Compare OFF".into()
            };
        }
        ToolbarAction::ToggleRail => {
            *rail_hidden = !*rail_hidden;
            if *rail_hidden {
                *focus = FocusArea::Pane;
            }
            *status_message = if *rail_hidden {
                "Sidebar rail hidden".into()
            } else {
                "Sidebar rail shown".into()
            };
        }
        ToolbarAction::ToggleMouse => {
            *mouse_enabled = !*mouse_enabled;
            term_guard.set_mouse(*mouse_enabled);
            *status_message = if *mouse_enabled {
                "Mouse capture ON".into()
            } else {
                "Mouse capture OFF (native copy)".into()
            };
        }
        ToolbarAction::NewWorktree => {
            *modal = ActiveModal::NewWorktree {
                input: String::new(),
            };
        }
        ToolbarAction::StopAll => {
            let ctx_c = ctx.clone();
            let cfg_c = config.clone();
            let path_c = config_path.to_path_buf();
            let tx = bg_tx.clone();
            *busy_label = Some("Stopping all deployments...".into());
            tokio::spawn(async move {
                match stop_all_deployments(&ctx_c, &cfg_c, &path_c, &StopOptions::default()).await {
                    Ok(list) => {
                        let _ = tx.send(BgOutcome::ActionDone {
                            message: format!("Stopped {} active deployment(s)", list.len()),
                            refresh: true,
                        });
                    }
                    Err(e) => {
                        let _ = tx.send(BgOutcome::ActionError(e.message));
                    }
                }
            });
        }
        ToolbarAction::OpenPalette => {
            *modal = ActiveModal::CommandPalette {
                query: String::new(),
                selected: 0,
            };
        }
        ToolbarAction::OpenHelp => {
            *modal = ActiveModal::Help;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn launch_start(
    ctx: &RepoContext,
    config: &RuntreeConfig,
    config_path: &Path,
    worktree: &runtree_protocol::WorktreeInfo,
    env_name: &str,
    busy_label: &mut Option<String>,
    status_message: &mut String,
    bg_tx: &mpsc::UnboundedSender<BgOutcome>,
) {
    let ctx_c = ctx.clone();
    let cfg_c = config.clone();
    let path_c = config_path.to_path_buf();
    let wt_c = worktree.clone();
    let env_c = env_name.to_string();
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
            register_worktree_metadata(&ctx_c, &cfg_c, Some(path_c.as_path()), &wt_c);
        }

        match start_deployment(
            &ctx_c,
            &cfg_c,
            &path_c,
            &wt_c,
            &env_c,
            &StartOptions {
                wait_ready: true,
                run_tasks: true,
                run_verify: true,
                no_reuse: false,
                proxy_override: None,
                services: vec![],
                env_passthrough: vec![],
                show_progress: false,
                refresh_env: false,
            },
        )
        .await
        {
            Ok(res) => {
                let _ = tx.send(BgOutcome::ActionDone {
                    message: format!(
                        "Started {} ({}) — {} services ready",
                        res.worktree_slug,
                        res.env_name,
                        res.services.len()
                    ),
                    refresh: true,
                });
            }
            Err(e) => {
                let _ = tx.send(BgOutcome::ActionError(e.message));
            }
        }
    });
}

#[allow(clippy::too_many_arguments)]
async fn handle_key_event(
    key: KeyEvent,
    ctx: &mut RepoContext,
    config: &RuntreeConfig,
    config_path: &Path,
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
    rail_hidden: &mut bool,
    mouse_enabled: &mut bool,
    term_guard: &mut TerminalGuard,
    filter_text: &mut String,
    status_message: &mut String,
    busy_label: &mut Option<String>,
    modal: &mut ActiveModal,
    task_ids: &[(String, Option<String>)],
    pane_buffers: &mut HashMap<String, LocalPaneBuffer>,
    rpc_client: &mut Option<DaemonClient>,
    bg_tx: &mpsc::UnboundedSender<BgOutcome>,
) -> bool {
    // 1. Modal input handling takes top priority
    if *modal != ActiveModal::None {
        handle_modal_key(
            key,
            ctx,
            config,
            config_path,
            snapshot,
            filtered,
            selected_wt_pos,
            selected_dep_idx,
            selected_svc_idx,
            focused_pane_id,
            focus,
            zoomed,
            compare_mode,
            rail_hidden,
            mouse_enabled,
            term_guard,
            filter_text,
            status_message,
            busy_label,
            modal,
            task_ids,
            bg_tx,
        )
        .await;
        return false;
    }

    // 2. Terminal Input Mode: forward every keystroke directly to the focused PTY!
    if *input_mode {
        if is_exit_input_mode(&key) {
            *input_mode = false;
            *status_message = String::new();
            return false;
        }
        // Allow Shift+PageUp / Shift+PageDown for local scrollback even while typing
        if key.modifiers.contains(KeyModifiers::SHIFT) {
            if let Some(ref pid) = *focused_pane_id {
                if let Some(buf) = pane_buffers.get_mut(pid) {
                    if key.code == KeyCode::PageUp {
                        buf.scroll_up(10);
                        return false;
                    }
                    if key.code == KeyCode::PageDown {
                        buf.scroll_down(10);
                        return false;
                    }
                }
            }
        }
        if let Some(ref pid) = *focused_pane_id {
            if let Some(bytes) = encode_key_event(&key) {
                if let Some(buf) = pane_buffers.get_mut(pid) {
                    buf.reset_scroll();
                }
                send_pane_input(rpc_client, pid, &bytes).await;
            }
        }
        return false;
    }

    // 3. Global Ctrl+C or `q` quits TUI cleanly (leaving daemon + services running)
    if (key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c'))
        || key.code == KeyCode::Char('q')
    {
        return true;
    }

    // 4. Command Palette (`Ctrl+P`)
    if key.modifiers.contains(KeyModifiers::CONTROL)
        && matches!(key.code, KeyCode::Char('p') | KeyCode::Char('P'))
    {
        *modal = ActiveModal::CommandPalette {
            query: String::new(),
            selected: 0,
        };
        return false;
    }

    // 5. Workspace Navigation Mode
    match key.code {
        // Direct service tab selection (`1`–`9`) from anywhere in NAV mode
        KeyCode::Char(c @ '1'..='9') => {
            let idx = (c as usize) - ('1' as usize);
            let svc_len = filtered
                .get(*selected_wt_pos)
                .and_then(|&w_idx| snapshot.worktrees.get(w_idx))
                .and_then(|wg| wg.deployments.get(*selected_dep_idx))
                .map(|d| d.services.len())
                .unwrap_or(0);
            if idx < svc_len {
                *selected_svc_idx = idx;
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
        // `Tab` cycles cleanly: Worktrees → Pane[0] → Pane[1] → ... → Worktrees
        // (or cycles Panes directly when sidebar rail is hidden / zoomed)
        KeyCode::Tab => {
            advance_focus(
                snapshot,
                filtered,
                *selected_wt_pos,
                *selected_dep_idx,
                *selected_svc_idx,
                focused_pane_id,
                focus,
                *rail_hidden || *zoomed,
                1,
            );
        }
        KeyCode::BackTab => {
            advance_focus(
                snapshot,
                filtered,
                *selected_wt_pos,
                *selected_dep_idx,
                *selected_svc_idx,
                focused_pane_id,
                focus,
                *rail_hidden || *zoomed,
                -1,
            );
        }
        KeyCode::Esc => {
            if *focus == FocusArea::Pane && !*rail_hidden && !*zoomed {
                *focus = FocusArea::Worktrees;
            } else if !filter_text.is_empty() {
                filter_text.clear();
                recompute_filter(snapshot, filter_text, filtered, selected_wt_pos);
            }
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
            FocusArea::Pane => {
                if let Some(ref pid) = *focused_pane_id {
                    if let Some(buf) = pane_buffers.get_mut(pid) {
                        buf.scroll_up(3);
                    }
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
            FocusArea::Pane => {
                if let Some(ref pid) = *focused_pane_id {
                    if let Some(buf) = pane_buffers.get_mut(pid) {
                        buf.scroll_down(3);
                    }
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
            if let Some(ref pid) = *focused_pane_id {
                if let Some(buf) = pane_buffers.get_mut(pid) {
                    buf.scroll_up(15);
                }
            }
        }
        KeyCode::PageDown => {
            if let Some(ref pid) = *focused_pane_id {
                if let Some(buf) = pane_buffers.get_mut(pid) {
                    buf.scroll_down(15);
                }
            }
        }
        KeyCode::Enter | KeyCode::Char('i') => {
            if focused_pane_id.is_some() {
                *focus = FocusArea::Pane;
                *input_mode = true;
                *status_message = String::new();
            }
        }
        KeyCode::Char('s') => {
            trigger_toolbar_action(
                ToolbarAction::Start,
                ctx,
                config,
                config_path,
                snapshot,
                filtered,
                *selected_wt_pos,
                *selected_dep_idx,
                *selected_svc_idx,
                focus,
                zoomed,
                compare_mode,
                rail_hidden,
                mouse_enabled,
                term_guard,
                status_message,
                busy_label,
                modal,
                bg_tx,
            )
            .await;
        }
        KeyCode::Char('e') => {
            trigger_toolbar_action(
                ToolbarAction::SwitchEnv,
                ctx,
                config,
                config_path,
                snapshot,
                filtered,
                *selected_wt_pos,
                *selected_dep_idx,
                *selected_svc_idx,
                focus,
                zoomed,
                compare_mode,
                rail_hidden,
                mouse_enabled,
                term_guard,
                status_message,
                busy_label,
                modal,
                bg_tx,
            )
            .await;
        }
        KeyCode::Char('x') => {
            trigger_toolbar_action(
                ToolbarAction::Stop,
                ctx,
                config,
                config_path,
                snapshot,
                filtered,
                *selected_wt_pos,
                *selected_dep_idx,
                *selected_svc_idx,
                focus,
                zoomed,
                compare_mode,
                rail_hidden,
                mouse_enabled,
                term_guard,
                status_message,
                busy_label,
                modal,
                bg_tx,
            )
            .await;
        }
        KeyCode::Char('r') => {
            trigger_toolbar_action(
                ToolbarAction::Restart,
                ctx,
                config,
                config_path,
                snapshot,
                filtered,
                *selected_wt_pos,
                *selected_dep_idx,
                *selected_svc_idx,
                focus,
                zoomed,
                compare_mode,
                rail_hidden,
                mouse_enabled,
                term_guard,
                status_message,
                busy_label,
                modal,
                bg_tx,
            )
            .await;
        }
        KeyCode::Char('t') => {
            trigger_toolbar_action(
                ToolbarAction::Task,
                ctx,
                config,
                config_path,
                snapshot,
                filtered,
                *selected_wt_pos,
                *selected_dep_idx,
                *selected_svc_idx,
                focus,
                zoomed,
                compare_mode,
                rail_hidden,
                mouse_enabled,
                term_guard,
                status_message,
                busy_label,
                modal,
                bg_tx,
            )
            .await;
        }
        KeyCode::Char('o') => {
            trigger_toolbar_action(
                ToolbarAction::Open,
                ctx,
                config,
                config_path,
                snapshot,
                filtered,
                *selected_wt_pos,
                *selected_dep_idx,
                *selected_svc_idx,
                focus,
                zoomed,
                compare_mode,
                rail_hidden,
                mouse_enabled,
                term_guard,
                status_message,
                busy_label,
                modal,
                bg_tx,
            )
            .await;
        }
        KeyCode::Char('+') => {
            trigger_toolbar_action(
                ToolbarAction::AddSplit,
                ctx,
                config,
                config_path,
                snapshot,
                filtered,
                *selected_wt_pos,
                *selected_dep_idx,
                *selected_svc_idx,
                focus,
                zoomed,
                compare_mode,
                rail_hidden,
                mouse_enabled,
                term_guard,
                status_message,
                busy_label,
                modal,
                bg_tx,
            )
            .await;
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
        KeyCode::Char('z') => {
            trigger_toolbar_action(
                ToolbarAction::Zoom,
                ctx,
                config,
                config_path,
                snapshot,
                filtered,
                *selected_wt_pos,
                *selected_dep_idx,
                *selected_svc_idx,
                focus,
                zoomed,
                compare_mode,
                rail_hidden,
                mouse_enabled,
                term_guard,
                status_message,
                busy_label,
                modal,
                bg_tx,
            )
            .await;
        }
        KeyCode::Char('v') => {
            trigger_toolbar_action(
                ToolbarAction::Compare,
                ctx,
                config,
                config_path,
                snapshot,
                filtered,
                *selected_wt_pos,
                *selected_dep_idx,
                *selected_svc_idx,
                focus,
                zoomed,
                compare_mode,
                rail_hidden,
                mouse_enabled,
                term_guard,
                status_message,
                busy_label,
                modal,
                bg_tx,
            )
            .await;
        }
        KeyCode::Char('b') => {
            trigger_toolbar_action(
                ToolbarAction::ToggleRail,
                ctx,
                config,
                config_path,
                snapshot,
                filtered,
                *selected_wt_pos,
                *selected_dep_idx,
                *selected_svc_idx,
                focus,
                zoomed,
                compare_mode,
                rail_hidden,
                mouse_enabled,
                term_guard,
                status_message,
                busy_label,
                modal,
                bg_tx,
            )
            .await;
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
        KeyCode::Char('n') => {
            trigger_toolbar_action(
                ToolbarAction::NewWorktree,
                ctx,
                config,
                config_path,
                snapshot,
                filtered,
                *selected_wt_pos,
                *selected_dep_idx,
                *selected_svc_idx,
                focus,
                zoomed,
                compare_mode,
                rail_hidden,
                mouse_enabled,
                term_guard,
                status_message,
                busy_label,
                modal,
                bg_tx,
            )
            .await;
        }
        KeyCode::Char('X') => {
            trigger_toolbar_action(
                ToolbarAction::StopAll,
                ctx,
                config,
                config_path,
                snapshot,
                filtered,
                *selected_wt_pos,
                *selected_dep_idx,
                *selected_svc_idx,
                focus,
                zoomed,
                compare_mode,
                rail_hidden,
                mouse_enabled,
                term_guard,
                status_message,
                busy_label,
                modal,
                bg_tx,
            )
            .await;
        }
        KeyCode::Char('m') => {
            trigger_toolbar_action(
                ToolbarAction::ToggleMouse,
                ctx,
                config,
                config_path,
                snapshot,
                filtered,
                *selected_wt_pos,
                *selected_dep_idx,
                *selected_svc_idx,
                focus,
                zoomed,
                compare_mode,
                rail_hidden,
                mouse_enabled,
                term_guard,
                status_message,
                busy_label,
                modal,
                bg_tx,
            )
            .await;
        }
        KeyCode::Char('/') => {
            *modal = ActiveModal::Filter {
                input: filter_text.clone(),
            };
        }
        KeyCode::Char('?') => {
            *modal = ActiveModal::Help;
        }
        _ => {}
    }

    false
}

#[allow(clippy::too_many_arguments)]
fn advance_focus(
    snapshot: &RepoStatusSnapshot,
    filtered: &[usize],
    selected_wt_pos: usize,
    selected_dep_idx: usize,
    selected_svc_idx: usize,
    focused_pane_id: &mut Option<String>,
    focus: &mut FocusArea,
    rail_unavailable: bool,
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
        *focus = if rail_unavailable {
            FocusArea::Pane
        } else {
            FocusArea::Worktrees
        };
        return;
    }

    if rail_unavailable {
        *focus = FocusArea::Pane;
        cycle_pane(
            snapshot,
            filtered,
            selected_wt_pos,
            selected_dep_idx,
            selected_svc_idx,
            focused_pane_id,
            delta,
        );
        return;
    }

    // Cycle order: Worktrees -> Pane[0] -> Pane[1] -> ... -> Worktrees
    let cur_pane_idx = focused_pane_id
        .as_deref()
        .and_then(|id| panes.iter().position(|p| p.pane_id == id))
        .unwrap_or(0);

    match (*focus, delta >= 0) {
        (FocusArea::Worktrees, true) => {
            *focus = FocusArea::Pane;
            *focused_pane_id = Some(panes[0].pane_id.clone());
        }
        (FocusArea::Worktrees, false) => {
            *focus = FocusArea::Pane;
            *focused_pane_id = Some(panes[panes.len() - 1].pane_id.clone());
        }
        (FocusArea::Pane, true) => {
            if cur_pane_idx + 1 < panes.len() {
                *focused_pane_id = Some(panes[cur_pane_idx + 1].pane_id.clone());
            } else {
                *focus = FocusArea::Worktrees;
            }
        }
        (FocusArea::Pane, false) => {
            if cur_pane_idx > 0 {
                *focused_pane_id = Some(panes[cur_pane_idx - 1].pane_id.clone());
            } else {
                *focus = FocusArea::Worktrees;
            }
        }
    }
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

#[allow(clippy::too_many_arguments)]
async fn handle_modal_key(
    key: KeyEvent,
    ctx: &RepoContext,
    config: &RuntreeConfig,
    config_path: &Path,
    snapshot: &RepoStatusSnapshot,
    filtered: &mut Vec<usize>,
    selected_wt_pos: &mut usize,
    selected_dep_idx: &mut usize,
    selected_svc_idx: &mut usize,
    focused_pane_id: &mut Option<String>,
    focus: &mut FocusArea,
    zoomed: &mut bool,
    compare_mode: &mut bool,
    rail_hidden: &mut bool,
    mouse_enabled: &mut bool,
    term_guard: &mut TerminalGuard,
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
    let cur_dep = cur_wg.and_then(|w| w.deployments.get(*selected_dep_idx));

    match modal.clone() {
        ActiveModal::None => {}
        ActiveModal::CommandPalette { mut query, selected } => {
            let items = build_palette_items(
                snapshot,
                filtered,
                *selected_wt_pos,
                *selected_dep_idx,
                *selected_svc_idx,
                task_ids,
                &query,
            );
            let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
            match key.code {
                KeyCode::Esc => *modal = ActiveModal::None,
                KeyCode::Up => {
                    *modal = ActiveModal::CommandPalette {
                        query,
                        selected: selected.saturating_sub(1),
                    };
                }
                KeyCode::Down => {
                    let next = if items.is_empty() {
                        0
                    } else {
                        (selected + 1).min(items.len() - 1)
                    };
                    *modal = ActiveModal::CommandPalette {
                        query,
                        selected: next,
                    };
                }
                KeyCode::Char('p') if ctrl => {
                    *modal = ActiveModal::CommandPalette {
                        query,
                        selected: selected.saturating_sub(1),
                    };
                }
                KeyCode::Char('n') if ctrl => {
                    let next = if items.is_empty() {
                        0
                    } else {
                        (selected + 1).min(items.len() - 1)
                    };
                    *modal = ActiveModal::CommandPalette {
                        query,
                        selected: next,
                    };
                }
                KeyCode::Char('u') if ctrl => {
                    query.clear();
                    *modal = ActiveModal::CommandPalette { query, selected: 0 };
                }
                KeyCode::Backspace => {
                    query.pop();
                    *modal = ActiveModal::CommandPalette { query, selected: 0 };
                }
                KeyCode::Char(c) if !ctrl => {
                    query.push(c);
                    *modal = ActiveModal::CommandPalette { query, selected: 0 };
                }
                KeyCode::Enter => {
                    *modal = ActiveModal::None;
                    if let Some(item) = items.get(selected) {
                        match item.command.clone() {
                            PaletteCommand::Action(action) => {
                                trigger_toolbar_action(
                                    action,
                                    ctx,
                                    config,
                                    config_path,
                                    snapshot,
                                    filtered,
                                    *selected_wt_pos,
                                    *selected_dep_idx,
                                    *selected_svc_idx,
                                    focus,
                                    zoomed,
                                    compare_mode,
                                    rail_hidden,
                                    mouse_enabled,
                                    term_guard,
                                    status_message,
                                    busy_label,
                                    modal,
                                    bg_tx,
                                )
                                .await;
                            }
                            PaletteCommand::SelectWorktree(wt_idx) => {
                                if !filtered.contains(&wt_idx) {
                                    filter_text.clear();
                                    recompute_filter(
                                        snapshot,
                                        filter_text,
                                        filtered,
                                        selected_wt_pos,
                                    );
                                }
                                if let Some(pos) = filtered.iter().position(|&i| i == wt_idx) {
                                    *selected_wt_pos = pos;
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
                                    if let Some(wg) = snapshot.worktrees.get(wt_idx) {
                                        *status_message =
                                            format!("Switched to worktree {}", wg.worktree.slug);
                                    }
                                }
                            }
                            PaletteCommand::SelectService(svc_idx) => {
                                *selected_svc_idx = svc_idx;
                                sync_focused_pane(
                                    snapshot,
                                    filtered,
                                    *selected_wt_pos,
                                    *selected_dep_idx,
                                    *selected_svc_idx,
                                    focused_pane_id,
                                );
                            }
                            PaletteCommand::OpenLink(link_idx) => {
                                if let Some(link) =
                                    cur_dep.and_then(|d| d.links.get(link_idx))
                                {
                                    open_link_with_feedback(link, status_message);
                                }
                            }
                            PaletteCommand::RunTask(task_id) => {
                                run_named_task(
                                    &task_id,
                                    ctx,
                                    config,
                                    snapshot,
                                    filtered,
                                    *selected_wt_pos,
                                    *selected_dep_idx,
                                    busy_label,
                                    modal,
                                    bg_tx,
                                );
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        ActiveModal::Help => {
            if matches!(
                key.code,
                KeyCode::Esc | KeyCode::Char('?') | KeyCode::Char('q') | KeyCode::Enter
            ) {
                *modal = ActiveModal::None;
            }
        }
        ActiveModal::EnvPicker { selected } => match key.code {
            KeyCode::Esc => *modal = ActiveModal::None,
            KeyCode::Up | KeyCode::Char('k') => {
                *modal = ActiveModal::EnvPicker {
                    selected: selected.saturating_sub(1),
                };
            }
            KeyCode::Down | KeyCode::Char('j') => {
                let next = (selected + 1).min(snapshot.available_envs.len().saturating_sub(1));
                *modal = ActiveModal::EnvPicker { selected: next };
            }
            KeyCode::Enter => {
                if let Some(env_name) = snapshot.available_envs.get(selected).cloned() {
                    if let Some(wg) = cur_wg {
                        // If this environment is already active on the selected worktree, switch cleanly
                        if let Some(existing_idx) = wg
                            .deployments
                            .iter()
                            .position(|d| d.env_name == env_name && d.active)
                        {
                            *selected_dep_idx = existing_idx;
                            *selected_svc_idx = 0;
                            sync_focused_pane(
                                snapshot,
                                filtered,
                                *selected_wt_pos,
                                *selected_dep_idx,
                                *selected_svc_idx,
                                focused_pane_id,
                            );
                            *modal = ActiveModal::None;
                            *status_message =
                                format!("Switched to {} ({env_name})", wg.worktree.slug);
                        } else if config
                            .environments
                            .get(&env_name)
                            .map(|e| e.confirm)
                            .unwrap_or(false)
                        {
                            *modal = ActiveModal::ConfirmEnv { env_name };
                        } else {
                            *modal = ActiveModal::None;
                            launch_start(
                                ctx,
                                config,
                                config_path,
                                &wg.worktree,
                                &env_name,
                                busy_label,
                                status_message,
                                bg_tx,
                            );
                        }
                    } else {
                        *modal = ActiveModal::None;
                    }
                }
            }
            _ => {}
        },
        ActiveModal::ConfirmEnv { env_name } => match key.code {
            KeyCode::Char('y') | KeyCode::Enter => {
                *modal = ActiveModal::None;
                if let Some(wg) = cur_wg {
                    launch_start(
                        ctx,
                        config,
                        config_path,
                        &wg.worktree,
                        &env_name,
                        busy_label,
                        status_message,
                        bg_tx,
                    );
                }
            }
            KeyCode::Char('n') | KeyCode::Esc => {
                *modal = ActiveModal::None;
                *status_message = "Cancelled remote start".into();
            }
            _ => {}
        },
        ActiveModal::TaskPicker { selected } => match key.code {
            KeyCode::Esc => *modal = ActiveModal::None,
            KeyCode::Up | KeyCode::Char('k') => {
                *modal = ActiveModal::TaskPicker {
                    selected: selected.saturating_sub(1),
                };
            }
            KeyCode::Down | KeyCode::Char('j') => {
                let next = (selected + 1).min(task_ids.len().saturating_sub(1));
                *modal = ActiveModal::TaskPicker { selected: next };
            }
            KeyCode::Enter => {
                *modal = ActiveModal::None;
                if let Some((task_id, _)) = task_ids.get(selected) {
                    run_named_task(
                        task_id,
                        ctx,
                        config,
                        snapshot,
                        filtered,
                        *selected_wt_pos,
                        *selected_dep_idx,
                        busy_label,
                        modal,
                        bg_tx,
                    );
                }
            }
            _ => {}
        },
        ActiveModal::ConfirmTask { task_id } => match key.code {
            KeyCode::Char('y') | KeyCode::Enter => {
                *modal = ActiveModal::None;
                if let (Some(wg), Some(dep)) = (cur_wg, cur_dep) {
                    if let Ok(resolved) = resolve_deployment(
                        config,
                        &wg.worktree,
                        &dep.env_name,
                        &ctx.repo_root,
                        &ResolveOptions::default(),
                    ) {
                        if let Ok(task) = resolve_task(config, &resolved, &task_id) {
                            let tx = bg_tx.clone();
                            let tid = task_id.clone();
                            *busy_label = Some(format!("Running task `{tid}`..."));
                            tokio::spawn(async move {
                                match execute_task(&task).await {
                                    Ok(r) => {
                                        let _ = tx.send(BgOutcome::ActionDone {
                                            message: format!(
                                                "Task `{}` completed ({}ms)",
                                                r.task_id, r.duration_ms
                                            ),
                                            refresh: false,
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
            }
            KeyCode::Char('n') | KeyCode::Esc => {
                *modal = ActiveModal::None;
                *status_message = "Cancelled protected task".into();
            }
            _ => {}
        },
        ActiveModal::LinkPicker { selected } => {
            let links = cur_dep.map(|d| d.links.as_slice()).unwrap_or(&[]);
            match key.code {
                KeyCode::Esc => *modal = ActiveModal::None,
                KeyCode::Up | KeyCode::Char('k') => {
                    *modal = ActiveModal::LinkPicker {
                        selected: selected.saturating_sub(1),
                    };
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    let next = (selected + 1).min(links.len().saturating_sub(1));
                    *modal = ActiveModal::LinkPicker { selected: next };
                }
                KeyCode::Enter => {
                    *modal = ActiveModal::None;
                    if let Some(link) = links.get(selected) {
                        open_link_with_feedback(link, status_message);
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
            KeyCode::Char(c) => {
                input.push(c);
                *modal = ActiveModal::NewWorktree { input };
            }
            KeyCode::Enter => {
                let branch = input.trim().to_string();
                *modal = ActiveModal::None;
                if !branch.is_empty() {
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
        ActiveModal::Filter { mut input } => match key.code {
            KeyCode::Esc => {
                filter_text.clear();
                recompute_filter(snapshot, filter_text, filtered, selected_wt_pos);
                *modal = ActiveModal::None;
            }
            KeyCode::Backspace => {
                input.pop();
                *filter_text = input.clone();
                recompute_filter(snapshot, filter_text, filtered, selected_wt_pos);
                *modal = ActiveModal::Filter { input };
            }
            KeyCode::Char(c) => {
                input.push(c);
                *filter_text = input.clone();
                recompute_filter(snapshot, filter_text, filtered, selected_wt_pos);
                *modal = ActiveModal::Filter { input };
            }
            KeyCode::Enter => {
                *modal = ActiveModal::None;
            }
            _ => {}
        },
    }
}

#[allow(clippy::too_many_arguments)]
async fn handle_mouse_event(
    me: MouseEvent,
    ctx: &RepoContext,
    config: &RuntreeConfig,
    config_path: &Path,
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
    rail_hidden: &mut bool,
    mouse_enabled: &mut bool,
    term_guard: &mut TerminalGuard,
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
            // 1. Top bar controls, footer env/palette/help chips, and sidebar header actions
            for (rect, action) in &hits.toolbar_buttons {
                if HitRegions::contains(*rect, col, row) {
                    *input_mode = false;
                    trigger_toolbar_action(
                        *action,
                        ctx,
                        config,
                        config_path,
                        snapshot,
                        filtered,
                        *selected_wt_pos,
                        *selected_dep_idx,
                        *selected_svc_idx,
                        focus,
                        zoomed,
                        compare_mode,
                        rail_hidden,
                        mouse_enabled,
                        term_guard,
                        status_message,
                        busy_label,
                        modal,
                        bg_tx,
                    )
                    .await;
                    return;
                }
            }
            // 2. Sidebar worktree rows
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
            // 3. Sidebar Routes & Links rows -> open directly on click!
            for (rect, link_idx) in &hits.link_rows {
                if HitRegions::contains(*rect, col, row) {
                    *input_mode = false;
                    let cur_dep = filtered
                        .get(*selected_wt_pos)
                        .and_then(|&idx| snapshot.worktrees.get(idx))
                        .and_then(|wg| wg.deployments.get(*selected_dep_idx));
                    if let Some(link) = cur_dep.and_then(|d| d.links.get(*link_idx)) {
                        open_link_with_feedback(link, status_message);
                    }
                    return;
                }
            }
            // 4. Top-bar service tabs
            for (rect, idx) in &hits.service_tabs {
                if HitRegions::contains(*rect, col, row) {
                    *input_mode = false;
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
            // 5. Click inside any PTY pane -> focus pane AND enter Terminal Input Mode!
            for (outer, _, pane_id) in &hits.panes {
                if HitRegions::contains(*outer, col, row) {
                    *focus = FocusArea::Pane;
                    *focused_pane_id = Some(pane_id.clone());
                    *input_mode = true;
                    *status_message = String::new();
                    return;
                }
            }
        }
        _ => {}
    }
}
