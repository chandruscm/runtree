use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, List, ListItem, Paragraph, Wrap};
use std::collections::HashMap;

use runtree_protocol::{
    AgentOrigin, PaneInfo, RepoStatusSnapshot, ServiceScope, ServiceState, SplitLayout,
};

use crate::pane_view::{LocalPaneBuffer, render_pty_pane};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolbarAction {
    Start,
    Stop,
    Restart,
    Task,
    Open,
    AddSplit,
    Zoom,
    Compare,
    NewWorktree,
    StopAll,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusArea {
    Worktrees,
    Services,
    Pane,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActiveModal {
    None,
    Diagnostic(String, u16),
    Compose(crate::composer::Composer),
    ConfirmEnv {
        plan: runtree_core::composition::Composition,
        restart: Option<Option<String>>,
        worktree: String,
    },
    TaskPicker {
        selected: usize,
    },
    ConfirmTask {
        task_id: String,
        protected: Vec<String>,
    },
    LinkPicker {
        selected: usize,
    },
    NewWorktree {
        input: String,
    },
    Filter {
        input: String,
    },
    Help,
}

/// Interactive screen coordinates recorded on every render pass for accurate mouse click & scroll hit-testing.
#[derive(Debug, Default, Clone)]
pub struct HitRegions {
    pub toolbar_buttons: Vec<(Rect, ToolbarAction)>,
    pub worktree_rows: Vec<(Rect, usize)>,
    pub service_rows: Vec<(Rect, usize)>,
    pub service_tabs: Vec<(Rect, usize)>,
    pub panes: Vec<(Rect, Rect, String)>, // (outer_rect, inner_rect, pane_id)
}

impl HitRegions {
    pub fn clear(&mut self) {
        self.toolbar_buttons.clear();
        self.worktree_rows.clear();
        self.service_rows.clear();
        self.service_tabs.clear();
        self.panes.clear();
    }

    pub fn contains(rect: Rect, col: u16, row: u16) -> bool {
        col >= rect.x
            && col < rect.x.saturating_add(rect.width)
            && row >= rect.y
            && row < rect.y.saturating_add(rect.height)
    }
}

pub struct UiStateView<'a> {
    pub snapshot: &'a RepoStatusSnapshot,
    pub filtered_wt_indices: &'a [usize],
    pub selected_wt_pos: usize,
    pub selected_dep_idx: usize,
    pub selected_svc_idx: usize,
    pub compare_svc_idx: usize,
    pub focused_pane_id: Option<&'a str>,
    pub focus: FocusArea,
    pub input_mode: bool,
    pub zoomed: bool,
    pub compare_mode: bool,
    pub mouse_enabled: bool,
    pub filter_text: &'a str,
    pub status_message: &'a str,
    pub busy_label: Option<&'a str>,
    pub modal: &'a ActiveModal,
    pub task_ids: &'a [(String, Option<String>)],
    pub pane_buffers: &'a HashMap<String, LocalPaneBuffer>,
}

/// Draws the full-screen terminal-bounds `runtree` workspace and populates `hits`.
pub fn draw_workspace(frame: &mut Frame<'_>, view: &UiStateView<'_>, hits: &mut HitRegions) {
    hits.clear();
    let area = frame.area();
    if area.width < 20 || area.height < 8 {
        let msg = Paragraph::new("Terminal too small — resize to at least 40×12")
            .alignment(Alignment::Center);
        frame.render_widget(msg, area);
        return;
    }

    // Top-level vertical bands: Header (1) + Quick Action Toolbar (1) + Workspace (fill) + Footer (1)
    let vertical = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(5),
            Constraint::Length(1),
        ])
        .split(area);

    render_header(frame, vertical[0], view);
    render_toolbar(frame, vertical[1], hits);

    // Main workspace: Left sidebar (~28%, min 26, max 38) + Right PTY split workspace
    let sidebar_width = ((area.width as u32 * 28) / 100).clamp(24, 38) as u16;
    let body = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Length(sidebar_width), Constraint::Min(20)])
        .split(vertical[2]);

    render_sidebar(frame, body[0], view, hits);
    render_right_workspace(frame, body[1], view, hits);
    render_footer(frame, vertical[3], view);

    // Render modal overlay on top if active
    render_modal(frame, area, view);
}

fn render_header(frame: &mut Frame<'_>, area: Rect, view: &UiStateView<'_>) {
    let cur_wt = view
        .filtered_wt_indices
        .get(view.selected_wt_pos)
        .and_then(|&idx| view.snapshot.worktrees.get(idx));
    let cur_dep = cur_wt.and_then(|wg| wg.deployments.get(view.selected_dep_idx));

    let dep_label = match (cur_wt, cur_dep) {
        (Some(wg), Some(dep)) => format!(
            "{} · {} · {}",
            wg.worktree.slug, dep.deployment_id, dep.env_name
        ),
        (Some(wg), None) => wg.worktree.slug.clone(),
        _ => "no worktree".to_string(),
    };

    let mode_span = if view.input_mode {
        Span::styled(
            " MODE: INPUT (Ctrl+\\ exits) ",
            Style::default()
                .fg(Color::Black)
                .bg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )
    } else {
        Span::styled(
            " MODE: NAV ",
            Style::default()
                .fg(Color::Black)
                .bg(Color::Blue)
                .add_modifier(Modifier::BOLD),
        )
    };

    let proxy_span = match &view.snapshot.proxy_url {
        Some(url) => Span::styled(
            format!(" · proxy {url} "),
            Style::default().fg(Color::Green),
        ),
        None => Span::styled(" · proxy idle ", Style::default().fg(Color::DarkGray)),
    };

    let busy_span = match view.busy_label {
        Some(lbl) => Span::styled(
            format!(" ⟳ {lbl} "),
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        ),
        None => Span::raw(""),
    };

    let line = Line::from(vec![
        Span::styled(
            format!(
                " runtree · {} ",
                cur_wt
                    .and_then(|g| g.project.as_deref())
                    .unwrap_or(&view.snapshot.project)
            ),
            Style::default()
                .fg(Color::White)
                .bg(Color::Rgb(30, 41, 59))
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(format!(" [{dep_label}] "), Style::default().fg(Color::Cyan)),
        Span::styled(
            format!(" {} active ", view.snapshot.active_deployment_count),
            Style::default().fg(Color::Green),
        ),
        proxy_span,
        busy_span,
        Span::raw(" "),
        mode_span,
    ]);

    let bar = Paragraph::new(line).style(Style::default().bg(Color::Rgb(15, 23, 42)));
    frame.render_widget(bar, area);
}

fn render_toolbar(frame: &mut Frame<'_>, area: Rect, hits: &mut HitRegions) {
    let buttons: &[(&str, ToolbarAction, Color)] = &[
        ("[s] Start", ToolbarAction::Start, Color::Green),
        ("[x] Stop", ToolbarAction::Stop, Color::Yellow),
        ("[r] Restart", ToolbarAction::Restart, Color::Cyan),
        ("[t] Task", ToolbarAction::Task, Color::Magenta),
        ("[o] Open", ToolbarAction::Open, Color::Blue),
        ("[+] Split", ToolbarAction::AddSplit, Color::Cyan),
        ("[z] Zoom", ToolbarAction::Zoom, Color::Gray),
        ("[v] Compare", ToolbarAction::Compare, Color::Gray),
        ("[n] New Wt", ToolbarAction::NewWorktree, Color::Gray),
        ("[X] Stop All", ToolbarAction::StopAll, Color::Red),
    ];

    let mut spans = Vec::new();
    let mut cursor_x = area.x;
    for (idx, (label, action, color)) in buttons.iter().enumerate() {
        let padded = format!(" {label} ");
        let w = padded.chars().count() as u16;
        if cursor_x.saturating_add(w) > area.x.saturating_add(area.width) {
            break;
        }
        let btn_rect = Rect::new(cursor_x, area.y, w, 1);
        hits.toolbar_buttons.push((btn_rect, *action));
        spans.push(Span::styled(
            padded,
            Style::default()
                .fg(*color)
                .bg(Color::Rgb(30, 41, 59))
                .add_modifier(Modifier::BOLD),
        ));
        cursor_x = cursor_x.saturating_add(w);
        if idx + 1 < buttons.len() && cursor_x < area.x.saturating_add(area.width) {
            spans.push(Span::raw(" "));
            cursor_x = cursor_x.saturating_add(1);
        }
    }

    let p = Paragraph::new(Line::from(spans)).style(Style::default().bg(Color::Rgb(17, 24, 39)));
    frame.render_widget(p, area);
}

fn origin_badge(origin: AgentOrigin) -> &'static str {
    match origin {
        AgentOrigin::Main => "",
        AgentOrigin::Antigravity => " [ag]",
        AgentOrigin::Claude => " [cl]",
        AgentOrigin::Codex => " [cx]",
        AgentOrigin::Cursor => " [cu]",
        AgentOrigin::Worktrunk => " [wt]",
        AgentOrigin::Clove => " [cv]",
        AgentOrigin::Git => "",
    }
}

fn render_sidebar(
    frame: &mut Frame<'_>,
    area: Rect,
    view: &UiStateView<'_>,
    hits: &mut HitRegions,
) {
    let sections = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Percentage(45), Constraint::Percentage(55)])
        .split(area);

    // 1. Worktrees list
    let wt_border_style = if !view.input_mode && view.focus == FocusArea::Worktrees {
        Style::default().fg(Color::Cyan)
    } else {
        Style::default().fg(Color::DarkGray)
    };
    let wt_title = if view.filter_text.is_empty() {
        format!(" Worktrees ({}) ", view.filtered_wt_indices.len())
    } else {
        format!(" Worktrees [/{}] ", view.filter_text)
    };
    let wt_block = Block::default()
        .borders(Borders::ALL)
        .border_style(wt_border_style)
        .title(wt_title);
    let wt_inner = wt_block.inner(sections[0]);

    let mut wt_items = Vec::new();
    for (row_i, &wt_idx) in view.filtered_wt_indices.iter().enumerate() {
        let Some(wg) = view.snapshot.worktrees.get(wt_idx) else {
            continue;
        };
        let is_selected = row_i == view.selected_wt_pos;
        let run_index = if is_selected {
            view.selected_dep_idx
        } else {
            0
        };
        let dep = wg.deployments.get(run_index);
        let (dot, dot_color, summary) = match dep {
            Some(d) if d.active => (
                "●",
                Color::Green,
                format!(
                    " {}/{} · {}",
                    run_index + 1,
                    wg.deployments.len(),
                    d.preset.as_deref().unwrap_or(&d.deployment_id)
                ),
            ),
            Some(d) if d.running_count > 0 => (
                "◆",
                Color::Yellow,
                format!(" {} {}/{}", d.deployment_id, d.running_count, d.total_count),
            ),
            None if wg
                .config_error
                .as_ref()
                .is_some_and(|e| e.code == "CONFIG_NOT_FOUND") =>
            {
                ("○", Color::DarkGray, " not configured".to_string())
            }
            None if wg.config_error.is_some() => ("!", Color::Yellow, " config error".to_string()),
            _ => ("○", Color::DarkGray, " idle".to_string()),
        };

        let prefix = if is_selected { "▸ " } else { "  " };
        let line = Line::from(vec![
            Span::raw(prefix),
            Span::styled(dot, Style::default().fg(dot_color)),
            Span::raw(" "),
            Span::styled(
                wg.worktree.slug.clone(),
                if is_selected {
                    Style::default()
                        .fg(Color::White)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(Color::Gray)
                },
            ),
            Span::styled(
                origin_badge(wg.worktree.origin),
                Style::default().fg(Color::Magenta),
            ),
            Span::styled(
                if wg.config_sources.len() > 1 {
                    " Merged"
                } else if wg.config_sources.first().is_some_and(|s| s == "personal") {
                    " Personal"
                } else {
                    ""
                },
                Style::default().fg(Color::Cyan),
            ),
            Span::styled(summary, Style::default().fg(Color::DarkGray)),
        ]);

        let style = if is_selected {
            Style::default().bg(Color::Rgb(30, 58, 95))
        } else {
            Style::default()
        };
        wt_items.push(ListItem::new(line).style(style));

        if (row_i as u16) < wt_inner.height {
            hits.worktree_rows.push((
                Rect::new(wt_inner.x, wt_inner.y + row_i as u16, wt_inner.width, 1),
                row_i,
            ));
        }
    }
    frame.render_widget(List::new(wt_items).block(wt_block), sections[0]);

    // 2. Services list for selected deployment
    let svc_border_style = if !view.input_mode && view.focus == FocusArea::Services {
        Style::default().fg(Color::Cyan)
    } else {
        Style::default().fg(Color::DarkGray)
    };
    let cur_dep = view
        .filtered_wt_indices
        .get(view.selected_wt_pos)
        .and_then(|&idx| view.snapshot.worktrees.get(idx))
        .and_then(|wg| wg.deployments.get(view.selected_dep_idx));

    let svc_title = match cur_dep {
        Some(d)
            if !d.missing_required_env_files.is_empty()
                || !d.missing_required_env_vars.is_empty() =>
        {
            " Services · env incomplete ".to_string()
        }
        Some(d) => format!(" Services · {} ", d.deployment_id),
        None => " Services ".to_string(),
    };
    let svc_block = Block::default()
        .borders(Borders::ALL)
        .border_style(svc_border_style)
        .title(svc_title);
    let svc_inner = svc_block.inner(sections[1]);

    let mut svc_items = Vec::new();
    if let Some(dep) = cur_dep {
        for (i, svc) in dep.services.iter().enumerate() {
            let is_selected = i == view.selected_svc_idx;
            let (dot, dot_color) = match svc.state {
                ServiceState::Running
                    if svc.health == Some(runtree_protocol::ServiceHealthState::Degraded) =>
                {
                    ("▲", Color::Yellow)
                }
                ServiceState::Running => ("●", Color::Green),
                ServiceState::Configured => ("↗", Color::Cyan),
                ServiceState::Starting => ("◐", Color::Yellow),
                ServiceState::External => ("◆", Color::Yellow),
                ServiceState::Unhealthy => ("✖", Color::Red),
                ServiceState::Stopped => ("○", Color::DarkGray),
            };
            let shared_tag = if svc.scope != ServiceScope::Run {
                " [S]"
            } else {
                ""
            };
            let port_tag = svc.port.map(|p| format!(" :{p}")).unwrap_or_default();
            let prefix = if is_selected { "▸ " } else { "  " };
            let line = Line::from(vec![
                Span::raw(prefix),
                Span::styled(dot, Style::default().fg(dot_color)),
                Span::raw(" "),
                Span::styled(
                    format!("{}={}", svc.id, svc.environment),
                    if is_selected {
                        Style::default()
                            .fg(Color::White)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().fg(Color::Gray)
                    },
                ),
                Span::styled(port_tag, Style::default().fg(Color::Cyan)),
                Span::styled(shared_tag, Style::default().fg(Color::Yellow)),
            ]);
            let style = if is_selected {
                Style::default().bg(Color::Rgb(30, 58, 95))
            } else {
                Style::default()
            };
            svc_items.push(ListItem::new(line).style(style));

            if (i as u16) < svc_inner.height {
                hits.service_rows.push((
                    Rect::new(svc_inner.x, svc_inner.y + i as u16, svc_inner.width, 1),
                    i,
                ));
            }
        }
        for (id, task) in &dep.tasks {
            let color = match task.status.as_str() {
                "failed" => Color::Red,
                "pending" => Color::Yellow,
                _ => Color::Cyan,
            };
            svc_items.push(
                ListItem::new(format!(
                    "  ↻ {id} · {}{}",
                    task.status,
                    task.failure_phase
                        .as_ref()
                        .map(|p| format!(" ({p})"))
                        .unwrap_or_default()
                ))
                .style(Style::default().fg(color)),
            );
        }
    }
    frame.render_widget(List::new(svc_items).block(svc_block), sections[1]);
}

fn render_right_workspace(
    frame: &mut Frame<'_>,
    area: Rect,
    view: &UiStateView<'_>,
    hits: &mut HitRegions,
) {
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(4)])
        .split(area);

    let group = view
        .filtered_wt_indices
        .get(view.selected_wt_pos)
        .and_then(|&idx| view.snapshot.worktrees.get(idx));
    let cur_dep = group.and_then(|wg| wg.deployments.get(view.selected_dep_idx));

    // Service tabs bar
    let mut tab_spans = Vec::new();
    let mut cursor_x = rows[0].x;
    if let Some(dep) = cur_dep {
        for (idx, svc) in dep.services.iter().enumerate() {
            let dot = match svc.state {
                ServiceState::Running
                    if svc.health == Some(runtree_protocol::ServiceHealthState::Degraded) =>
                {
                    "▲"
                }
                ServiceState::Running => "●",
                ServiceState::External => "◆",
                ServiceState::Configured => "↗",
                ServiceState::Unhealthy => "✖",
                _ => "○",
            };
            let is_active = idx == view.selected_svc_idx;
            let label = format!(" {dot} {} ", svc.id);
            let w = label.chars().count() as u16;
            if cursor_x.saturating_add(w) > rows[0].x.saturating_add(rows[0].width) {
                break;
            }
            hits.service_tabs
                .push((Rect::new(cursor_x, rows[0].y, w, 1), idx));
            let style = if is_active {
                Style::default()
                    .fg(Color::Black)
                    .bg(Color::Cyan)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(Color::Gray).bg(Color::Rgb(30, 41, 59))
            };
            tab_spans.push(Span::styled(label, style));
            cursor_x = cursor_x.saturating_add(w);
            if cursor_x < rows[0].x.saturating_add(rows[0].width) {
                tab_spans.push(Span::raw(" "));
                cursor_x = cursor_x.saturating_add(1);
            }
        }
    }
    frame.render_widget(
        Paragraph::new(Line::from(tab_spans)).style(Style::default().bg(Color::Rgb(15, 23, 42))),
        rows[0],
    );

    let viewport = rows[1];
    let Some(dep) = cur_dep else {
        let message = match group.and_then(|wg| wg.config_error.as_ref()) {
            Some(err) if err.code == "CONFIG_NOT_FOUND" => {
                "Not configured. Run `runtree init` in this checkout to set it up."
            }
            Some(err) => &err.message,
            None if group.is_some() => {
                "No run selected. Press [s] to choose services and environments."
            }
            None => "No worktree selected",
        };
        render_empty_viewport(frame, viewport, message);
        return;
    };
    let Some(svc) = dep.services.get(view.selected_svc_idx) else {
        render_empty_viewport(frame, viewport, "No service configured");
        return;
    };

    // Compare mode (`[v]`): show primary service runner on left + second service runner on right
    if view.compare_mode && dep.services.len() >= 2 {
        let right_idx = if view.compare_svc_idx == view.selected_svc_idx {
            (view.selected_svc_idx + 1) % dep.services.len()
        } else {
            view.compare_svc_idx % dep.services.len()
        };
        let left_pane = svc.panes.first();
        let right_svc = &dep.services[right_idx];
        let right_pane = right_svc.panes.first();

        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
            .split(viewport);

        render_single_or_placeholder(
            frame,
            cols[0],
            left_pane,
            &svc.id,
            svc.url.as_deref(),
            view,
            hits,
        );
        render_single_or_placeholder(
            frame,
            cols[1],
            right_pane,
            &right_svc.id,
            right_svc.url.as_deref(),
            view,
            hits,
        );
        return;
    }

    if svc.panes.is_empty() {
        let info = if svc.state == ServiceState::Configured {
            let detail = svc
                .url
                .as_deref()
                .unwrap_or("Provides configuration values");
            format!(
                "{}={} · {}\n{detail}\n\nPress [s] to compose services or [e] to switch runs.",
                svc.id, svc.environment, svc.ownership
            )
        } else if svc.state == ServiceState::External {
            format!(
                "Service `{}` is running externally (PID: {}, port: {}).\n\
                 runtree does not manage its terminal.",
                svc.id,
                svc.pid.map(|p| p.to_string()).unwrap_or_else(|| "?".into()),
                svc.port
                    .map(|p| p.to_string())
                    .unwrap_or_else(|| "?".into()),
            )
        } else {
            let url_line = svc
                .url
                .as_deref()
                .map(|u| format!("\nURL: {u}"))
                .unwrap_or_default();
            format!(
                "Service `{}` is stopped.{url_line}\n\n\
                 Press [s] to choose services and environments in `{}`.",
                svc.id, dep.worktree_slug
            )
        };
        render_empty_viewport(frame, viewport, &info);
        return;
    }

    // Zoomed mode (`[z]`): render only the focused pane full-viewport
    if view.zoomed {
        let target_pane = view
            .focused_pane_id
            .and_then(|id| svc.panes.iter().find(|p| p.pane_id == id))
            .or_else(|| svc.panes.first())
            .expect("panes non-empty");
        render_pane_into_rect(frame, viewport, target_pane, view, hits);
        return;
    }

    // Standard multi-split PTY workspace honoring `service.layout` & `size_pct`
    let direction = match svc.layout {
        SplitLayout::Horizontal => Direction::Horizontal,
        SplitLayout::Vertical => Direction::Vertical,
    };
    let n = svc.panes.len();
    let constraints: Vec<Constraint> = if n == 1 {
        vec![Constraint::Percentage(100)]
    } else {
        let specified_sum: u16 = svc
            .panes
            .iter()
            .filter_map(|p| p.size_pct.map(u16::from))
            .sum();
        let unspecified_count = svc.panes.iter().filter(|p| p.size_pct.is_none()).count();
        if specified_sum > 0 && specified_sum <= 100 && unspecified_count == 0 {
            svc.panes
                .iter()
                .map(|p| Constraint::Percentage(p.size_pct.unwrap_or(50) as u16))
                .collect()
        } else {
            let each = (100 / n as u16).max(10);
            vec![Constraint::Percentage(each); n]
        }
    };

    let split_rects = Layout::default()
        .direction(direction)
        .constraints(constraints)
        .split(viewport);

    for (pane, &rect) in svc.panes.iter().zip(split_rects.iter()) {
        render_pane_into_rect(frame, rect, pane, view, hits);
    }
}

fn render_single_or_placeholder(
    frame: &mut Frame<'_>,
    rect: Rect,
    pane: Option<&PaneInfo>,
    svc_id: &str,
    url: Option<&str>,
    view: &UiStateView<'_>,
    hits: &mut HitRegions,
) {
    if let Some(p) = pane {
        render_pane_into_rect(frame, rect, p, view, hits);
    } else {
        let msg = format!(
            "Service `{svc_id}` stopped{}\nPress [s] to start",
            url.map(|u| format!("\n{u}")).unwrap_or_default()
        );
        render_empty_viewport(frame, rect, &msg);
    }
}

fn render_pane_into_rect(
    frame: &mut Frame<'_>,
    outer: Rect,
    pane: &PaneInfo,
    view: &UiStateView<'_>,
    hits: &mut HitRegions,
) {
    let inner = Rect::new(
        outer.x.saturating_add(1),
        outer.y.saturating_add(1),
        outer.width.saturating_sub(2),
        outer.height.saturating_sub(2),
    );
    hits.panes.push((outer, inner, pane.pane_id.clone()));

    let is_focused = view.focused_pane_id == Some(pane.pane_id.as_str());
    let buf = view.pane_buffers.get(&pane.pane_id);
    render_pty_pane(frame, outer, pane, buf, is_focused, view.input_mode);
}

fn render_empty_viewport(frame: &mut Frame<'_>, area: Rect, text: &str) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::DarkGray))
        .title(" Workspace ");
    let p = Paragraph::new(text)
        .block(block)
        .style(Style::default().fg(Color::Gray))
        .alignment(Alignment::Center)
        .wrap(Wrap { trim: true });
    frame.render_widget(p, area);
}

fn render_footer(frame: &mut Frame<'_>, area: Rect, view: &UiStateView<'_>) {
    let mouse_tag = if view.mouse_enabled { "ON" } else { "OFF" };
    let compare_hint = if view.compare_mode {
        " · [ ] ] Cycle right"
    } else {
        ""
    };
    let line = Line::from(vec![
        Span::styled(
            format!(" {} ", view.status_message),
            Style::default().fg(Color::White),
        ),
        Span::styled(
            format!(
                " │ [e] Switch run · [Tab] Focus · Click/Enter pane to type (Ctrl+\\ exits) · [w] Close split{compare_hint} · [m] Mouse: {mouse_tag} · [?] Help · [q] Quit"
            ),
            Style::default().fg(Color::DarkGray),
        ),
    ]);
    let p = Paragraph::new(line).style(Style::default().bg(Color::Rgb(15, 23, 42)));
    frame.render_widget(p, area);
}

fn centered_rect(percent_x: u16, height: u16, r: Rect) -> Rect {
    let popup_w = ((r.width as u32 * percent_x as u32) / 100)
        .max(36)
        .min(r.width.saturating_sub(2) as u32) as u16;
    let popup_h = height.min(r.height.saturating_sub(4)).max(5);
    let x = r.x + (r.width.saturating_sub(popup_w)) / 2;
    let y = r.y + (r.height.saturating_sub(popup_h)) / 2;
    Rect::new(x, y, popup_w, popup_h)
}

fn diagnostic(text: &str, area: Rect) -> (Rect, Paragraph<'_>, u16) {
    let popup = centered_rect(85, area.height.saturating_sub(4), area);
    let message = Paragraph::new(text).wrap(Wrap { trim: false }).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::Cyan))
            .title(" Diagnostics · ↑/↓ scroll · Esc to close "),
    );
    let limit = message
        .line_count(popup.width)
        .saturating_sub(popup.height as usize);
    (popup, message, limit.min(u16::MAX as usize) as u16)
}

pub(crate) fn diagnostic_limit(text: &str, width: u16, height: u16) -> u16 {
    diagnostic(text, Rect::new(0, 0, width, height)).2
}

fn render_modal(frame: &mut Frame<'_>, area: Rect, view: &UiStateView<'_>) {
    match view.modal {
        ActiveModal::None => {}
        ActiveModal::Diagnostic(text, offset) => {
            let (popup, message, limit) = diagnostic(text, area);
            frame.render_widget(Clear, popup);
            frame.render_widget(message.scroll((limit.min(*offset), 0)), popup);
        }
        ActiveModal::Compose(editor) => editor.draw(
            frame,
            centered_rect(85, area.height.saturating_sub(4), area),
        ),
        ActiveModal::ConfirmEnv { plan, restart, .. } => {
            let popup = centered_rect(80, 10, area);
            frame.render_widget(Clear, popup);
            let text = format!(
                "\nProtected: {}\n\nPress [y] to {} or [Esc] to cancel.",
                plan.protected.join(", "),
                if restart.is_some() {
                    "restart"
                } else {
                    "start"
                }
            );
            let p = Paragraph::new(text)
                .alignment(Alignment::Center)
                .wrap(Wrap { trim: true })
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .border_style(Style::default().fg(Color::Yellow))
                        .title(" Confirm Protected Environments "),
                );
            frame.render_widget(p, popup);
        }
        ActiveModal::ConfirmTask { task_id, protected } => {
            let popup = centered_rect(75, 10, area);
            frame.render_widget(Clear, popup);
            let targets = if protected.is_empty() {
                String::new()
            } else {
                format!("\nProtected: {}", protected.join(", "))
            };
            let text = format!(
                "\nTask `{task_id}` requires confirmation.{targets}\n\n\
                 Press [y] or [Enter] to run, or [n] / [Esc] to cancel."
            );
            let p = Paragraph::new(text)
                .alignment(Alignment::Center)
                .wrap(Wrap { trim: true })
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .border_style(Style::default().fg(Color::Yellow))
                        .title(" Confirm Protected Task "),
                );
            frame.render_widget(p, popup);
        }
        ActiveModal::TaskPicker { selected } => {
            let popup = centered_rect(55, (view.task_ids.len() as u16 + 5).max(8), area);
            frame.render_widget(Clear, popup);
            let items: Vec<ListItem> = if view.task_ids.is_empty() {
                vec![ListItem::new("No tasks configured under `tasks:`")]
            } else {
                view.task_ids
                    .iter()
                    .enumerate()
                    .map(|(i, (id, desc))| {
                        let prefix = if i == *selected { "▸ " } else { "  " };
                        let label = match desc {
                            Some(d) => format!("{prefix}{id} — {d}"),
                            None => format!("{prefix}{id}"),
                        };
                        let style = if i == *selected {
                            Style::default()
                                .fg(Color::Black)
                                .bg(Color::Magenta)
                                .add_modifier(Modifier::BOLD)
                        } else {
                            Style::default().fg(Color::White)
                        };
                        ListItem::new(label).style(style)
                    })
                    .collect()
            };
            let list = List::new(items).block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(Color::Magenta))
                    .title(" Run One-Shot Task (Enter to run · Esc to cancel) "),
            );
            frame.render_widget(list, popup);
        }
        ActiveModal::LinkPicker { selected } => {
            let cur_links = view
                .filtered_wt_indices
                .get(view.selected_wt_pos)
                .and_then(|&idx| view.snapshot.worktrees.get(idx))
                .and_then(|wg| wg.deployments.get(view.selected_dep_idx))
                .map(|d| d.links.as_slice())
                .unwrap_or(&[]);
            let popup = centered_rect(65, (cur_links.len() as u16 + 5).max(8), area);
            frame.render_widget(Clear, popup);
            let items: Vec<ListItem> = if cur_links.is_empty() {
                vec![ListItem::new("No links configured for this run")]
            } else {
                cur_links
                    .iter()
                    .enumerate()
                    .map(|(i, link)| {
                        let prefix = if i == *selected { "▸ " } else { "  " };
                        let app_tag = link
                            .app
                            .as_deref()
                            .map(|a| format!(" [{a}]"))
                            .unwrap_or_default();
                        let style = if i == *selected {
                            Style::default()
                                .fg(Color::Black)
                                .bg(Color::Blue)
                                .add_modifier(Modifier::BOLD)
                        } else {
                            Style::default().fg(Color::White)
                        };
                        ListItem::new(format!("{prefix}{}{} → {}", link.id, app_tag, link.url))
                            .style(style)
                    })
                    .collect()
            };
            let list = List::new(items).block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(Color::Blue))
                    .title(" Open Link (Enter to open · Esc to cancel) "),
            );
            frame.render_widget(list, popup);
        }
        ActiveModal::NewWorktree { input } => {
            let popup = centered_rect(55, 7, area);
            frame.render_widget(Clear, popup);
            let p = Paragraph::new(format!(
                "\nBranch name: {input}█\n\nEnter to create · Esc to cancel"
            ))
            .alignment(Alignment::Center)
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(Color::Green))
                    .title(" Create New Git Worktree "),
            );
            frame.render_widget(p, popup);
        }
        ActiveModal::Filter { input } => {
            let popup = centered_rect(50, 7, area);
            frame.render_widget(Clear, popup);
            let p = Paragraph::new(format!(
                "\nFilter worktrees: {input}█\n\nEnter to apply · Esc to clear"
            ))
            .alignment(Alignment::Center)
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(Color::Cyan))
                    .title(" Filter Worktrees "),
            );
            frame.render_widget(p, popup);
        }
        ActiveModal::Help => {
            let popup = centered_rect(70, 20, area);
            frame.render_widget(Clear, popup);
            let help_text = "\
Navigation Mode (NAV):
  ↑/↓ or j/k    Move selection in Worktrees / Services
  ←/→           Switch service tab (or between split panes)
  Tab           Cycle focus: Worktrees → Services → Active Pane
  e             Cycle runs in the selected worktree
  d             Inspect selected service logs, exit status and failed tasks
  Enter / i     Enter Terminal Input Mode on focused PTY pane (or click pane)
  s / x / r     Start / Stop / Restart run or service
  t             Run one-shot task (`tasks:`)
  o             Open browser URL or native app link
  + / w         Add interactive $SHELL split pane / Close extra split pane
  z             Zoom focused PTY pane full-width (toggle)
  v / ]         Compare 2 services side-by-side / Cycle right compare service
  n / / / X     New git worktree / Filter worktrees / Stop ALL runs
  m             Toggle mouse capture (turn OFF for native terminal text copy)
  q             Detach & quit TUI (services keep running in background daemon!)

Terminal Input Mode (INPUT):
  All keystrokes go directly to the program in the focused PTY.
  Ctrl+\\        Return to Navigation Mode (or click sidebar/toolbar/tabs)
  Mouse wheel   Scroll 2,000-line VT100 scrollback locally";
            let p = Paragraph::new(help_text).wrap(Wrap { trim: false }).block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(Color::Cyan))
                    .title(" runtree Keyboard & Mouse Reference (Esc or ? to close) "),
            );
            frame.render_widget(p, popup);
        }
    }
}
