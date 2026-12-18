use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Alignment, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph, Wrap};
use std::collections::HashMap;

use runtree_protocol::{
    AgentOrigin, DeploymentStatus, PaneInfo, RepoStatusSnapshot, ResolvedLink, ServiceHealthState,
    ServiceRuntimeStatus, ServiceScope, ServiceState, SplitLayout, TaskStatus, WorktreeStatusGroup,
};

use crate::palette::{PaletteItem, PaletteSection, build_palette_items};
use crate::pane_view::{LocalPaneBuffer, pty_content_rect, render_pty_pane};

const DEFAULT_RAIL_WIDTH: u16 = 28;
const MIN_RAIL_WORKSPACE_WIDTH: u16 = 60;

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
    SwitchEnv,
    ToggleRail,
    ToggleMouse,
    OpenPalette,
    OpenHelp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusArea {
    Worktrees,
    Pane,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActiveModal {
    None,
    CommandPalette {
        query: String,
        selected: usize,
    },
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
    pub service_tabs: Vec<(Rect, usize)>,
    pub link_rows: Vec<(Rect, usize)>,
    pub panes: Vec<(Rect, Rect, String)>, // (outer_rect, inner_pty_rect, pane_id)
}

impl HitRegions {
    pub fn clear(&mut self) {
        self.toolbar_buttons.clear();
        self.worktree_rows.clear();
        self.service_tabs.clear();
        self.link_rows.clear();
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
    pub rail_hidden: bool,
    pub mouse_enabled: bool,
    pub filter_text: &'a str,
    pub status_message: &'a str,
    pub busy_label: Option<&'a str>,
    pub modal: &'a ActiveModal,
    pub task_ids: &'a [(String, Option<String>)],
    pub pane_buffers: &'a HashMap<String, LocalPaneBuffer>,
}

fn style_hairline() -> Style {
    Style::default().fg(Color::DarkGray)
}

fn style_dim() -> Style {
    Style::default().fg(Color::Reset).add_modifier(Modifier::DIM)
}

fn style_section_header() -> Style {
    Style::default()
        .fg(Color::Reset)
        .add_modifier(Modifier::DIM | Modifier::BOLD)
}

fn style_primary() -> Style {
    Style::default()
        .fg(Color::Reset)
        .add_modifier(Modifier::BOLD)
}

fn style_body() -> Style {
    Style::default().fg(Color::Reset)
}

fn style_selected_bold() -> Style {
    Style::default()
        .fg(Color::Cyan)
        .add_modifier(Modifier::REVERSED | Modifier::BOLD)
}

fn style_selected() -> Style {
    Style::default()
        .fg(Color::Cyan)
        .add_modifier(Modifier::REVERSED)
}

fn style_footer_bg() -> Style {
    Style::default().fg(Color::Reset).bg(Color::DarkGray)
}

fn style_footer_bold() -> Style {
    Style::default()
        .fg(Color::Reset)
        .bg(Color::DarkGray)
        .add_modifier(Modifier::BOLD)
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let len = s.chars().count();
    if len <= max_chars {
        return s.to_string();
    }
    if max_chars == 1 {
        return "…".to_string();
    }
    let mut out: String = s.chars().take(max_chars - 1).collect();
    out.push('…');
    out
}

fn pad_right_chars(s: &str, width: usize) -> String {
    let trimmed = truncate_chars(s, width);
    let len = trimmed.chars().count();
    if len >= width {
        trimmed
    } else {
        format!("{trimmed}{}", " ".repeat(width - len))
    }
}

fn origin_badge(origin: AgentOrigin) -> &'static str {
    match origin {
        AgentOrigin::Main | AgentOrigin::Git => "",
        AgentOrigin::Antigravity => " ag",
        AgentOrigin::Claude => " cl",
        AgentOrigin::Codex => " cx",
        AgentOrigin::Cursor => " cu",
        AgentOrigin::Worktrunk => " wt",
        AgentOrigin::Clove => " cv",
    }
}

fn service_dot(svc: &ServiceRuntimeStatus) -> (&'static str, Color) {
    match svc.state {
        ServiceState::Running if svc.health == Some(ServiceHealthState::Degraded) => {
            ("▲", Color::Yellow)
        }
        ServiceState::Running => ("●", Color::Green),
        ServiceState::Configured => ("↗", Color::Cyan),
        ServiceState::Starting => ("◐", Color::Yellow),
        ServiceState::External => ("◆", Color::Yellow),
        ServiceState::Unhealthy => ("✖", Color::Red),
        ServiceState::Stopped => ("○", Color::DarkGray),
    }
}

fn deployment_label(dep: &DeploymentStatus) -> &str {
    dep.preset.as_deref().unwrap_or(dep.env_name.as_str())
}

fn current_worktree<'a>(view: &'a UiStateView<'a>) -> Option<&'a WorktreeStatusGroup> {
    view.filtered_wt_indices
        .get(view.selected_wt_pos)
        .and_then(|&idx| view.snapshot.worktrees.get(idx))
}

fn current_deployment<'a>(view: &'a UiStateView<'a>) -> Option<&'a DeploymentStatus> {
    current_worktree(view).and_then(|wg| wg.deployments.get(view.selected_dep_idx))
}

fn active_run_label<'a>(view: &'a UiStateView<'a>) -> &'a str {
    let cur_wg = current_worktree(view);
    cur_wg
        .and_then(|wg| wg.deployments.get(view.selected_dep_idx))
        .map(deployment_label)
        .or_else(|| cur_wg.and_then(|wg| wg.default_preset.as_deref()))
        .or(view.snapshot.default_preset.as_deref())
        .unwrap_or("custom")
}

fn link_target_hint(link: &ResolvedLink) -> String {
    if let Some(ref app) = link.app {
        return app.clone();
    }
    let stripped = link
        .url
        .strip_prefix("https://")
        .or_else(|| link.url.strip_prefix("http://"))
        .unwrap_or(&link.url);
    let authority = stripped.split('/').next().unwrap_or(stripped);
    if let Some((_, port)) = authority.rsplit_once(':')
        && !port.is_empty()
        && port.chars().all(|c| c.is_ascii_digit())
    {
        return format!(":{port}");
    }
    truncate_chars(authority, 12)
}

fn set_cell(buf: &mut Buffer, x: u16, y: u16, sym: &str, style: Style) {
    if let Some(cell) = buf.cell_mut((x, y)) {
        cell.set_symbol(sym).set_style(style);
    }
}

/// Draws the full-screen terminal-bounds `runtree` workspace and populates `hits`.
pub fn draw_workspace(frame: &mut Frame<'_>, view: &UiStateView<'_>, hits: &mut HitRegions) {
    hits.clear();
    let area = frame.area();
    if area.width < 24 || area.height < 8 {
        let msg = Paragraph::new("Terminal too small — resize to at least 40×12")
            .alignment(Alignment::Center);
        frame.render_widget(msg, area);
        return;
    }

    // 3-row framed top bar + fill body + 1-row solid ANSI DarkGray footer
    let top_rect = Rect::new(area.x, area.y, area.width, 3);
    let body_h = area.height.saturating_sub(4);
    let body_rect = Rect::new(area.x, area.y + 3, area.width, body_h);
    let footer_rect = Rect::new(area.x, area.y + area.height - 1, area.width, 1);

    let rail_visible = !view.rail_hidden && !view.zoomed && area.width >= MIN_RAIL_WORKSPACE_WIDTH;
    let rail_w = if rail_visible {
        DEFAULT_RAIL_WIDTH.min((area.width / 3).max(22))
    } else {
        0
    };

    let (rail_rect, sep_x, stage_rect) = if rail_visible {
        let sx = body_rect.x + rail_w;
        (
            Some(Rect::new(body_rect.x, body_rect.y, rail_w, body_rect.height)),
            Some(sx),
            Rect::new(
                sx + 1,
                body_rect.y,
                body_rect.width.saturating_sub(rail_w + 1),
                body_rect.height,
            ),
        )
    } else {
        (None, None, body_rect)
    };

    // Render body first (so we know exact split divider junctions to connect into the top bar and rail divider)
    let stage_junctions = render_stage(frame, stage_rect, view, hits);
    let rail_sep_ys = rail_rect
        .map(|r| render_rail(frame, r, view, hits))
        .unwrap_or_default();

    // Render vertical rail divider (`│`, `┤`, `├`, `┼`) running straight into the top edge of the footer
    if let Some(sx) = sep_x {
        let buf = frame.buffer_mut();
        let hl = style_hairline();
        for y in body_rect.y..body_rect.y + body_rect.height {
            let has_left = rail_sep_ys.contains(&y);
            let has_right = stage_junctions.horiz_ys.contains(&y);
            let ch = match (has_left, has_right) {
                (true, true) => "┼",
                (true, false) => "┤",
                (false, true) => "├",
                (false, false) => "│",
            };
            set_cell(buf, sx, y, ch, hl);
        }
    }

    // Render 3-row framed top bar (with `┬`, `┼`, `┴` junctions cleanly joined to rail & stage vertical splits)
    render_top_bar(
        frame,
        top_rect,
        rail_visible,
        rail_w,
        &stage_junctions.vert_xs,
        view,
        hits,
    );

    // Render 1-row solid ANSI DarkGray footer (Option 2)
    render_footer(frame, footer_rect, view, hits);

    // Render floating overlay modal on top with monochrome DarkGray scrim + 2x1 halo
    if *view.modal != ActiveModal::None {
        render_modal(frame, area, view);
    }
}

#[derive(Default)]
struct StageJunctions {
    horiz_ys: Vec<u16>,
    vert_xs: Vec<u16>,
}

fn render_top_bar(
    frame: &mut Frame<'_>,
    area: Rect,
    rail_visible: bool,
    rail_w: u16,
    stage_vert_xs: &[u16],
    view: &UiStateView<'_>,
    hits: &mut HitRegions,
) {
    let cur_wg = current_worktree(view);
    let cur_dep = cur_wg.and_then(|wg| wg.deployments.get(view.selected_dep_idx));
    let hl = style_hairline();
    let dim = style_dim();
    let primary = style_primary();

    let y_top = area.y;
    let y_mid = area.y + 1;
    let y_bot = area.y + 2;

    // 1. Compute brand width and first divider column `brand_sep_x`
    let brand_prefix = " runtree ";
    let brand_slash = "/ ";
    let proj_raw = cur_wg
        .and_then(|g| g.project.as_deref())
        .unwrap_or(view.snapshot.project.as_str());
    let brand_w: u16 = if rail_visible {
        rail_w
    } else {
        let natural = brand_prefix.chars().count()
            + brand_slash.chars().count()
            + proj_raw.chars().count()
            + 1;
        (natural as u16).min(26).min(area.width.saturating_sub(12))
    };
    let brand_sep_x = area.x + brand_w;

    // 2. Determine quick action controls on the right of Row 1
    let is_running = cur_dep.map(|d| d.running_count > 0).unwrap_or(false);
    let action_defs: &[(&str, &str, ToolbarAction, bool)] = if is_running {
        &[
            ("x", " Stop", ToolbarAction::Stop, false),
            ("r", " Restart", ToolbarAction::Restart, false),
            ("t", " Tasks", ToolbarAction::Task, false),
            ("z", " Zoom", ToolbarAction::Zoom, view.zoomed),
            ("v", " Cmp", ToolbarAction::Compare, view.compare_mode),
        ]
    } else {
        &[
            ("s", " Start", ToolbarAction::Start, false),
            ("r", " Restart", ToolbarAction::Restart, false),
            ("t", " Tasks", ToolbarAction::Task, false),
            ("z", " Zoom", ToolbarAction::Zoom, view.zoomed),
            ("v", " Cmp", ToolbarAction::Compare, view.compare_mode),
        ]
    };

    // Compute tabs (with optional :port on run- and worktree-scoped services if everything fits nicely)
    let services = cur_dep.map(|d| d.services.as_slice()).unwrap_or(&[]);
    let stage_avail = area.width.saturating_sub(brand_w + 1) as usize;

    let ctrl_full_w: usize = action_defs
        .iter()
        .map(|(k, l, _, _)| k.chars().count() + l.chars().count())
        .sum::<usize>()
        + action_defs.len().saturating_sub(1) * 3
        + 1; // trailing space

    let measure_tabs = |show_ports: bool| -> usize {
        services
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let num_len = if i < 9 { 2 } else { 0 }; // "1 "
                let port_len = if show_ports && s.scope != ServiceScope::Repository {
                    s.port.map(|p| format!(" :{p}").len()).unwrap_or(0)
                } else {
                    0
                };
                // " {num}{dot} {id}{port} " + "│"
                1 + num_len + 2 + s.id.chars().count() + port_len + 1 + 1
            })
            .sum()
    };
    let show_tab_ports = measure_tabs(true) + ctrl_full_w + 2 <= stage_avail
        || measure_tabs(true) <= stage_avail.saturating_sub(18);

    // Build Row 1 spans directly on the buffer so exact coordinates match hit-tests & hairline junctions
    let mut tab_sep_xs: Vec<u16> = Vec::new();
    {
        // Brand text inside `area.x .. brand_sep_x`
        let max_proj = (brand_w as usize)
            .saturating_sub(brand_prefix.chars().count() + brand_slash.chars().count() + 1);
        let proj_disp = truncate_chars(proj_raw, max_proj);
        let brand_line = Line::from(vec![
            Span::styled(brand_prefix, primary),
            Span::styled(brand_slash, dim),
            Span::styled(proj_disp, primary),
        ]);
        frame.render_widget(
            Paragraph::new(brand_line),
            Rect::new(area.x, y_mid, brand_w, 1),
        );

        let buf = frame.buffer_mut();
        if brand_sep_x < area.x + area.width {
            set_cell(buf, brand_sep_x, y_mid, "│", hl);
        }
    }

    // Render service tabs left-to-right starting at `brand_sep_x + 1`
    let mut cursor_x = brand_sep_x.saturating_add(1);
    let max_x = area.x + area.width;

    for (idx, svc) in services.iter().enumerate() {
        let is_active = idx == view.selected_svc_idx;
        let (dot, dot_color) = service_dot(svc);
        let num_str = if idx < 9 {
            format!("{} ", idx + 1)
        } else {
            String::new()
        };
        let port_str = if show_tab_ports && svc.scope != ServiceScope::Repository {
            svc.port.map(|p| format!(" :{p}")).unwrap_or_default()
        } else {
            String::new()
        };

        let tab_text_w =
            (1 + num_str.chars().count() + 2 + svc.id.chars().count() + port_str.chars().count() + 1)
                as u16;
        if cursor_x.saturating_add(tab_text_w) >= max_x {
            break;
        }

        let tab_rect = Rect::new(cursor_x, y_mid, tab_text_w, 1);
        hits.service_tabs.push((tab_rect, idx));

        let tab_line = if is_active {
            let sel_b = style_selected_bold();
            let sel = style_selected();
            Line::from(vec![
                Span::styled(" ", sel),
                Span::styled(num_str, sel_b),
                Span::styled(format!("{dot} "), sel_b),
                Span::styled(svc.id.clone(), sel_b),
                Span::styled(port_str, sel),
                Span::styled(" ", sel),
            ])
        } else {
            let name_style = if svc.state == ServiceState::Stopped {
                dim
            } else {
                style_body()
            };
            Line::from(vec![
                Span::raw(" "),
                Span::styled(num_str, dim),
                Span::styled(format!("{dot} "), Style::default().fg(dot_color)),
                Span::styled(svc.id.clone(), name_style),
                Span::styled(port_str, dim),
                Span::raw(" "),
            ])
        };

        frame.render_widget(Paragraph::new(tab_line), tab_rect);
        cursor_x = cursor_x.saturating_add(tab_text_w);

        if cursor_x < max_x {
            set_cell(frame.buffer_mut(), cursor_x, y_mid, "│", hl);
            tab_sep_xs.push(cursor_x);
            cursor_x = cursor_x.saturating_add(1);
        }
    }

    // Render right-aligned quick action buttons if space remains
    let remaining_w = max_x.saturating_sub(cursor_x) as usize;
    if remaining_w >= 10 {
        let mut chosen: Vec<(&str, &str, ToolbarAction, bool)> = Vec::new();
        let mut used_w: usize = 1; // right edge margin
        for &item in action_defs {
            let item_w = item.0.chars().count() + item.1.chars().count();
            let gap = if chosen.is_empty() { 0 } else { 3 };
            if used_w + gap + item_w + 2 <= remaining_w {
                used_w += gap + item_w;
                chosen.push(item);
            }
        }
        if !chosen.is_empty() {
            let mut ax = max_x.saturating_sub(used_w as u16);
            for (i, (key_lbl, name_lbl, action, is_on)) in chosen.iter().enumerate() {
                let w = (key_lbl.chars().count() + name_lbl.chars().count()) as u16;
                let btn_rect = Rect::new(ax, y_mid, w, 1);
                hits.toolbar_buttons.push((btn_rect, *action));

                let (k_style, l_style) = if *is_on {
                    (
                        Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD),
                        Style::default().fg(Color::Cyan),
                    )
                } else {
                    (primary, dim)
                };
                frame.render_widget(
                    Paragraph::new(Line::from(vec![
                        Span::styled(*key_lbl, k_style),
                        Span::styled(*name_lbl, l_style),
                    ])),
                    btn_rect,
                );
                ax = ax.saturating_add(w);
                if i + 1 < chosen.len() {
                    ax = ax.saturating_add(3);
                }
            }
        }
    }

    // Render Row 0 (`───┬───┬───...`) and Row 2 (`───┼───┴───┴───...`) continuous straight hairlines
    let buf = frame.buffer_mut();
    for x in area.x..max_x {
        let is_brand_sep = x == brand_sep_x;
        let is_tab_sep = tab_sep_xs.contains(&x);
        let is_stage_v = stage_vert_xs.contains(&x);

        let top_ch = if is_brand_sep || is_tab_sep {
            "┬"
        } else {
            "─"
        };
        set_cell(buf, x, y_top, top_ch, hl);

        let bot_ch = if is_brand_sep {
            if rail_visible { "┼" } else { "┴" }
        } else if is_tab_sep && is_stage_v {
            "┼"
        } else if is_tab_sep {
            "┴"
        } else if is_stage_v {
            "┬"
        } else {
            "─"
        };
        set_cell(buf, x, y_bot, bot_ch, hl);
    }
}

/// Renders the left sidebar rail (`Worktrees` at top, conditional active `Tasks` above
/// `Routes & Links` anchored at bottom).
/// Returns the Y coordinates of horizontal hairline separators (for `┤` / `┼` junctions).
fn render_rail(
    frame: &mut Frame<'_>,
    area: Rect,
    view: &UiStateView<'_>,
    hits: &mut HitRegions,
) -> Vec<u16> {
    if area.width < 12 || area.height < 4 {
        return Vec::new();
    }
    let w = area.width as usize;
    let cur_dep = current_deployment(view);
    let links = cur_dep.map(|d| d.links.as_slice()).unwrap_or(&[]);
    let tasks: Vec<(&str, &TaskStatus)> = cur_dep
        .map(|d| d.tasks.iter().map(|(id, t)| (id.as_str(), t)).collect())
        .unwrap_or_default();

    // Bottom section (`Routes & Links`): 1 separator + 1 header + 1 blank + links + 1 breathing row above footer
    let show_links = area.height >= 10;
    let max_links = if show_links {
        let reserved_for_wt = 6u16;
        let avail_for_links_rows = area.height.saturating_sub(reserved_for_wt + 4) as usize;
        links.len().clamp(1, avail_for_links_rows.min(6))
    } else {
        0
    };
    let links_block_h: u16 = if show_links {
        (4 + max_links) as u16
    } else {
        0
    };
    let links_sep_y = if show_links {
        Some(area.y + area.height.saturating_sub(links_block_h))
    } else {
        None
    };

    // Conditional middle section (`Tasks`): shown above `Routes & Links` only when active
    // watch/interval tasks exist and enough vertical height remains for Worktrees.
    let bottom_anchor_y = links_sep_y.unwrap_or(area.y + area.height);
    let reserved_for_wt_above_tasks = 5u16;
    let avail_for_tasks = bottom_anchor_y.saturating_sub(area.y + reserved_for_wt_above_tasks);
    let (tasks_sep_y, max_tasks) = if !tasks.is_empty() && avail_for_tasks >= 5 {
        let max_t = tasks.len().min((avail_for_tasks - 4) as usize).min(5);
        let block_h = (4 + max_t) as u16;
        (Some(bottom_anchor_y.saturating_sub(block_h)), max_t)
    } else {
        (None, 0)
    };

    let mut sep_ys = Vec::new();

    // 1. Top Section: `Worktrees   n new`
    let wt_header_rect = Rect::new(area.x, area.y, area.width, 1);
    let left_hdr = if view.filter_text.is_empty() {
        " Worktrees".to_string()
    } else {
        format!(
            " Worktrees /{}",
            truncate_chars(view.filter_text, w.saturating_sub(18))
        )
    };
    let right_hdr = "n new ";
    let hdr_gap = w.saturating_sub(left_hdr.chars().count() + right_hdr.chars().count());
    let wt_hdr_line = Line::from(vec![
        Span::styled(left_hdr, style_section_header()),
        Span::raw(" ".repeat(hdr_gap)),
        Span::styled(right_hdr, style_dim()),
    ]);
    frame.render_widget(Paragraph::new(wt_hdr_line), wt_header_rect);

    let new_btn_w = right_hdr.chars().count() as u16;
    if area.width > new_btn_w {
        hits.toolbar_buttons.push((
            Rect::new(area.x + area.width - new_btn_w, area.y, new_btn_w, 1),
            ToolbarAction::NewWorktree,
        ));
    }

    // Worktree rows start after 1 blank breathing row
    let wt_list_start_y = area.y + 2;
    let wt_list_end_y = tasks_sep_y.or(links_sep_y).unwrap_or(area.y + area.height);
    let wt_avail_rows = wt_list_end_y.saturating_sub(wt_list_start_y) as usize;

    let total_wts = view.filtered_wt_indices.len();
    let scroll_top = if wt_avail_rows > 0 && view.selected_wt_pos >= wt_avail_rows {
        view.selected_wt_pos + 1 - wt_avail_rows
    } else {
        0
    };

    for (vis_i, row_i) in (scroll_top..total_wts).take(wt_avail_rows).enumerate() {
        let wt_idx = view.filtered_wt_indices[row_i];
        let Some(wg) = view.snapshot.worktrees.get(wt_idx) else {
            continue;
        };
        let y = wt_list_start_y + vis_i as u16;
        let row_rect = Rect::new(area.x, y, area.width, 1);
        hits.worktree_rows.push((row_rect, row_i));

        let is_selected = row_i == view.selected_wt_pos;
        let run_index = if is_selected {
            view.selected_dep_idx
        } else {
            0
        };
        let dep = wg.deployments.get(run_index);
        let (dot, dot_color, count_str, is_idle) = match dep {
            Some(d) if d.active => {
                let summary = if wg.deployments.len() > 1 {
                    format!("[{}/{}] ", run_index + 1, wg.deployments.len())
                } else {
                    format!("{}/{} ", d.running_count, d.total_count)
                };
                ("●", Color::Green, summary, false)
            }
            Some(d) if d.running_count > 0 => (
                "◆",
                Color::Yellow,
                format!("{}/{} ", d.running_count, d.total_count),
                false,
            ),
            None if wg
                .config_error
                .as_ref()
                .is_some_and(|e| e.code == "CONFIG_NOT_FOUND") =>
            {
                ("○", Color::DarkGray, "no cfg ".to_string(), true)
            }
            None if wg.config_error.is_some() => ("!", Color::Yellow, "err ".to_string(), false),
            _ => ("○", Color::DarkGray, "idle ".to_string(), true),
        };

        let badge = origin_badge(wg.worktree.origin);
        let fixed_w = 3 + badge.chars().count() + count_str.chars().count() + 1;
        let max_slug = w.saturating_sub(fixed_w);
        let slug_disp = truncate_chars(&wg.worktree.slug, max_slug);
        let used =
            3 + slug_disp.chars().count() + badge.chars().count() + count_str.chars().count();
        let pad = w.saturating_sub(used);

        let line = if is_selected {
            let sel_b = style_selected_bold();
            let sel = style_selected();
            Line::from(vec![
                Span::styled(format!(" {dot} "), sel_b),
                Span::styled(slug_disp, sel_b),
                Span::styled(badge, sel),
                Span::styled(" ".repeat(pad), sel),
                Span::styled(count_str, sel),
            ])
        } else {
            let slug_style = if is_idle { style_dim() } else { style_body() };
            Line::from(vec![
                Span::raw(" "),
                Span::styled(dot, Style::default().fg(dot_color)),
                Span::raw(" "),
                Span::styled(slug_disp, slug_style),
                Span::styled(badge, style_dim()),
                Span::raw(" ".repeat(pad)),
                Span::styled(count_str, style_dim()),
            ])
        };

        frame.render_widget(Paragraph::new(line), row_rect);
    }

    // 2. Conditional Middle Section: `Tasks   t` (only when watch/interval tasks are active)
    if let Some(sep_y) = tasks_sep_y {
        sep_ys.push(sep_y);
        let sep_line = "─".repeat(w);
        frame.render_widget(
            Paragraph::new(Span::styled(sep_line, style_hairline())),
            Rect::new(area.x, sep_y, area.width, 1),
        );

        let hdr_y = sep_y + 1;
        if hdr_y < bottom_anchor_y {
            let left = " Tasks";
            let right = "t ";
            let gap = w.saturating_sub(left.chars().count() + right.chars().count());
            let hdr_rect = Rect::new(area.x, hdr_y, area.width, 1);
            hits.toolbar_buttons.push((hdr_rect, ToolbarAction::Task));
            frame.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(left, style_section_header()),
                    Span::raw(" ".repeat(gap)),
                    Span::styled(right, style_dim()),
                ])),
                hdr_rect,
            );
        }

        let list_y = sep_y + 3;
        for (i, (id, task)) in tasks.iter().take(max_tasks).enumerate() {
            let y = list_y + i as u16;
            if y >= bottom_anchor_y {
                break;
            }
            let status_color = match task.status.as_str() {
                "failed" => Color::Red,
                "pending" => Color::Yellow,
                _ => Color::Cyan,
            };
            let status_disp = format!("{} ", task.status);
            let max_id = w.saturating_sub(3 + status_disp.chars().count() + 1);
            let id_disp = truncate_chars(id, max_id);
            let pad = w.saturating_sub(3 + id_disp.chars().count() + status_disp.chars().count());

            let line = Line::from(vec![
                Span::styled(" ↻ ", Style::default().fg(status_color)),
                Span::styled(id_disp, style_body()),
                Span::raw(" ".repeat(pad)),
                Span::styled(status_disp, Style::default().fg(status_color)),
            ]);
            frame.render_widget(Paragraph::new(line), Rect::new(area.x, y, area.width, 1));
        }
    }

    // 3. Bottom Section: `Routes & Links   o`
    if let Some(sep_y) = links_sep_y {
        sep_ys.push(sep_y);
        // Horizontal separator across rail width
        let sep_line = "─".repeat(w);
        frame.render_widget(
            Paragraph::new(Span::styled(sep_line, style_hairline())),
            Rect::new(area.x, sep_y, area.width, 1),
        );

        let hdr_y = sep_y + 1;
        if hdr_y < area.y + area.height {
            let left = " Routes & Links";
            let right = "o ";
            let gap = w.saturating_sub(left.chars().count() + right.chars().count());
            let hdr_rect = Rect::new(area.x, hdr_y, area.width, 1);
            hits.toolbar_buttons.push((hdr_rect, ToolbarAction::Open));
            frame.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(left, style_section_header()),
                    Span::raw(" ".repeat(gap)),
                    Span::styled(right, style_dim()),
                ])),
                hdr_rect,
            );
        }

        // Blank row at sep_y + 2, links start at sep_y + 3
        let list_y = sep_y + 3;
        if links.is_empty() {
            if list_y < area.y + area.height {
                frame.render_widget(
                    Paragraph::new(Span::styled(" (no links)", style_dim())),
                    Rect::new(area.x, list_y, area.width, 1),
                );
            }
        } else {
            for (i, link) in links.iter().take(max_links).enumerate() {
                let y = list_y + i as u16;
                if y >= area.y + area.height {
                    break;
                }
                let row_rect = Rect::new(area.x, y, area.width, 1);
                hits.link_rows.push((row_rect, i));

                let hint = format!("{} ", link_target_hint(link));
                let max_id = w.saturating_sub(3 + hint.chars().count() + 1);
                let id_disp = truncate_chars(&link.id, max_id);
                let pad = w.saturating_sub(3 + id_disp.chars().count() + hint.chars().count());

                let line = Line::from(vec![
                    Span::styled(" ↗ ", Style::default().fg(Color::Cyan)),
                    Span::styled(id_disp, style_body()),
                    Span::raw(" ".repeat(pad)),
                    Span::styled(hint, style_dim()),
                ]);
                frame.render_widget(Paragraph::new(line), row_rect);
            }
        }
    }

    sep_ys
}

fn render_stage(
    frame: &mut Frame<'_>,
    area: Rect,
    view: &UiStateView<'_>,
    hits: &mut HitRegions,
) -> StageJunctions {
    let mut junctions = StageJunctions::default();
    if area.width < 8 || area.height < 3 {
        return junctions;
    }

    let cur_wg = current_worktree(view);
    let Some(dep) = cur_wg.and_then(|wg| wg.deployments.get(view.selected_dep_idx)) else {
        let message = match cur_wg.and_then(|wg| wg.config_error.as_ref()) {
            Some(err) if err.code == "CONFIG_NOT_FOUND" => {
                "Not configured. Run `runtree init` in this checkout to set it up."
            }
            Some(err) => &err.message,
            None if cur_wg.is_some() => {
                "No run selected. Press s to choose services and environments."
            }
            None => "No worktree selected",
        };
        render_empty_stage(frame, area, message);
        return junctions;
    };
    let Some(svc) = dep.services.get(view.selected_svc_idx) else {
        render_empty_stage(frame, area, "No service configured in this run");
        return junctions;
    };

    // Compare mode (`v`): side-by-side runner panes separated by a 1-col vertical hairline `│`
    if view.compare_mode && dep.services.len() >= 2 && area.width >= 21 {
        let right_idx = if view.compare_svc_idx == view.selected_svc_idx {
            (view.selected_svc_idx + 1) % dep.services.len()
        } else {
            view.compare_svc_idx % dep.services.len()
        };
        let right_svc = &dep.services[right_idx];

        let left_w = (area.width - 1) / 2;
        let sep_x = area.x + left_w;
        let right_w = area.width.saturating_sub(left_w + 1);

        let left_rect = Rect::new(area.x, area.y, left_w, area.height);
        let right_rect = Rect::new(sep_x + 1, area.y, right_w, area.height);

        render_single_or_placeholder(frame, left_rect, svc.panes.first(), svc, dep, view, hits);
        render_single_or_placeholder(
            frame,
            right_rect,
            right_svc.panes.first(),
            right_svc,
            dep,
            view,
            hits,
        );

        let buf = frame.buffer_mut();
        let hl = style_hairline();
        for y in area.y..area.y + area.height {
            set_cell(buf, sep_x, y, "│", hl);
        }
        junctions.vert_xs.push(sep_x);
        return junctions;
    }

    if svc.panes.is_empty() {
        let info = if svc.state == ServiceState::Configured {
            let detail = svc
                .url
                .as_deref()
                .unwrap_or("Provides configuration values");
            format!(
                "{}={} · {}\n{detail}\n\nPress s to compose services or e to switch runs.",
                svc.id, svc.environment, svc.ownership
            )
        } else if svc.state == ServiceState::External {
            format!(
                "Service `{}={}` is running externally (PID {}, port {}).\n\
                 runtree reuses external processes without capturing their terminal.",
                svc.id,
                svc.environment,
                svc.pid.map(|p| p.to_string()).unwrap_or_else(|| "?".into()),
                svc.port.map(|p| p.to_string()).unwrap_or_else(|| "?".into()),
            )
        } else {
            let url_line = svc
                .url
                .as_deref()
                .map(|u| format!("\n{u}"))
                .unwrap_or_default();
            format!(
                "Service `{}={}` is stopped.{url_line}\n\n\
                 Press s to choose services and environments in `{}`.",
                svc.id, svc.environment, dep.worktree_slug
            )
        };
        render_empty_stage(frame, area, &info);
        return junctions;
    }

    // Zoomed mode (`z`): focused pane occupies the entire stage
    if view.zoomed || svc.panes.len() == 1 {
        let target_pane = view
            .focused_pane_id
            .and_then(|id| svc.panes.iter().find(|p| p.pane_id == id))
            .or_else(|| svc.panes.first())
            .expect("panes non-empty");
        render_pane_into_rect(frame, area, target_pane, Some(svc), view, hits);
        return junctions;
    }

    // Standard multi-split PTY workspace with uninterrupted 1-cell hairline dividers:
    // - `SplitLayout::Horizontal` (default): horizontal dividing line `─` stacking runner above debug shell
    // - `SplitLayout::Vertical`: vertical dividing line `│` placing panes side-by-side
    let n = svc.panes.len();
    let weights = compute_pane_weights(&svc.panes);

    match svc.layout {
        SplitLayout::Horizontal => {
            let divider_count = (n - 1) as u16;
            let usable_h = area.height.saturating_sub(divider_count);
            let heights = distribute_sizes(usable_h, &weights);
            let mut cur_y = area.y;
            for (i, (pane, &h)) in svc.panes.iter().zip(heights.iter()).enumerate() {
                let rect = Rect::new(area.x, cur_y, area.width, h);
                render_pane_into_rect(frame, rect, pane, Some(svc), view, hits);
                cur_y = cur_y.saturating_add(h);
                if i + 1 < n && cur_y < area.y + area.height {
                    let buf = frame.buffer_mut();
                    let hl = style_hairline();
                    for x in area.x..area.x + area.width {
                        set_cell(buf, x, cur_y, "─", hl);
                    }
                    junctions.horiz_ys.push(cur_y);
                    cur_y = cur_y.saturating_add(1);
                }
            }
        }
        SplitLayout::Vertical => {
            let divider_count = (n - 1) as u16;
            let usable_w = area.width.saturating_sub(divider_count);
            let widths = distribute_sizes(usable_w, &weights);
            let mut cur_x = area.x;
            for (i, (pane, &w)) in svc.panes.iter().zip(widths.iter()).enumerate() {
                let rect = Rect::new(cur_x, area.y, w, area.height);
                render_pane_into_rect(frame, rect, pane, Some(svc), view, hits);
                cur_x = cur_x.saturating_add(w);
                if i + 1 < n && cur_x < area.x + area.width {
                    let buf = frame.buffer_mut();
                    let hl = style_hairline();
                    for y in area.y..area.y + area.height {
                        set_cell(buf, cur_x, y, "│", hl);
                    }
                    junctions.vert_xs.push(cur_x);
                    cur_x = cur_x.saturating_add(1);
                }
            }
        }
    }

    junctions
}

fn compute_pane_weights(panes: &[PaneInfo]) -> Vec<u32> {
    let n = panes.len();
    if n == 0 {
        return vec![];
    }
    let specified_sum: u32 = panes.iter().filter_map(|p| p.size_pct.map(u32::from)).sum();
    let all_specified = panes.iter().all(|p| p.size_pct.is_some());
    if all_specified && specified_sum > 0 {
        panes
            .iter()
            .map(|p| u32::from(p.size_pct.unwrap_or(50)).max(10))
            .collect()
    } else if n == 2 {
        // Default 64 / 36 split between runner (top) and debug shell (bottom)
        vec![64, 36]
    } else {
        vec![1; n]
    }
}

fn distribute_sizes(total: u16, weights: &[u32]) -> Vec<u16> {
    let n = weights.len();
    if n == 0 {
        return vec![];
    }
    let sum: u32 = weights.iter().sum::<u32>().max(1);
    let mut out: Vec<u16> = Vec::with_capacity(n);
    let mut used: u16 = 0;
    for (i, &w) in weights.iter().enumerate() {
        let size = if i + 1 == n {
            total.saturating_sub(used)
        } else {
            let raw = ((u32::from(total) * w) / sum) as u16;
            raw.max(3).min(total.saturating_sub(used))
        };
        used = used.saturating_add(size);
        out.push(size);
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn render_single_or_placeholder(
    frame: &mut Frame<'_>,
    rect: Rect,
    pane: Option<&PaneInfo>,
    svc: &ServiceRuntimeStatus,
    dep: &DeploymentStatus,
    view: &UiStateView<'_>,
    hits: &mut HitRegions,
) {
    if let Some(p) = pane {
        render_pane_into_rect(frame, rect, p, Some(svc), view, hits);
    } else if svc.state == ServiceState::Configured {
        let detail = svc
            .url
            .as_deref()
            .unwrap_or("Provides configuration values");
        let msg = format!("{}={} · {}\n{detail}", svc.id, svc.environment, svc.ownership);
        render_empty_stage(frame, rect, &msg);
    } else {
        let msg = format!(
            "Service `{}={}` stopped{}\n\nPress s to start in {}",
            svc.id,
            svc.environment,
            svc.url
                .as_deref()
                .map(|u| format!("\n{u}"))
                .unwrap_or_default(),
            dep.worktree_slug
        );
        render_empty_stage(frame, rect, &msg);
    }
}

fn render_pane_into_rect(
    frame: &mut Frame<'_>,
    outer: Rect,
    pane: &PaneInfo,
    service: Option<&ServiceRuntimeStatus>,
    view: &UiStateView<'_>,
    hits: &mut HitRegions,
) {
    let inner = pty_content_rect(outer);
    hits.panes.push((outer, inner, pane.pane_id.clone()));

    let is_focused = view.focused_pane_id == Some(pane.pane_id.as_str())
        && (view.focus == FocusArea::Pane || view.input_mode);
    let buf = view.pane_buffers.get(&pane.pane_id);
    render_pty_pane(frame, outer, pane, service, buf, is_focused, view.input_mode);
}

fn render_empty_stage(frame: &mut Frame<'_>, area: Rect, text: &str) {
    let lines_count = text.lines().count() as u16;
    let top_pad = area.height.saturating_sub(lines_count) / 2;
    let centered = Rect::new(
        area.x.saturating_add(2),
        area.y.saturating_add(top_pad),
        area.width.saturating_sub(4),
        area.height.saturating_sub(top_pad),
    );
    let p = Paragraph::new(text)
        .style(style_dim())
        .alignment(Alignment::Center)
        .wrap(Wrap { trim: true });
    frame.render_widget(p, centered);
}

fn render_footer(
    frame: &mut Frame<'_>,
    area: Rect,
    view: &UiStateView<'_>,
    hits: &mut HitRegions,
) {
    // Fill entire row with solid ANSI `Color::DarkGray` background (Option 2 footer)
    {
        let buf = frame.buffer_mut();
        let bg = style_footer_bg();
        for x in area.x..area.x + area.width {
            set_cell(buf, x, area.y, " ", bg);
        }
    }

    let cur_wg = current_worktree(view);
    let cur_dep = cur_wg.and_then(|wg| wg.deployments.get(view.selected_dep_idx));

    let env_name_full = active_run_label(view);
    let env_name = truncate_chars(env_name_full, 24);
    let wt_slug = cur_wg
        .map(|wg| wg.worktree.slug.as_str())
        .unwrap_or("none");
    let run_count = cur_wg.map(|wg| wg.deployments.len()).unwrap_or(0);
    let (running_cnt, total_cnt, is_active, env_incomplete) = cur_dep
        .map(|d| {
            (
                d.running_count,
                d.total_count,
                d.active,
                !d.missing_required_env_files.is_empty() || !d.missing_required_env_vars.is_empty(),
            )
        })
        .unwrap_or((0, 0, false, false));
    let svc_count = cur_dep.map(|d| d.services.len()).unwrap_or(0);

    // Build right-hand key hints (gracefully trimmed on narrow terminals)
    let svc_key = if svc_count > 1 {
        format!("1-{}", svc_count.min(9))
    } else {
        "1".to_string()
    };

    let mut hint_items: Vec<(String, &'static str, Option<ToolbarAction>)> = Vec::new();
    if !view.mouse_enabled {
        hint_items.push(("m".into(), " copy", Some(ToolbarAction::ToggleMouse)));
    }
    if view.compare_mode {
        hint_items.push(("]".into(), " cmp", None));
    }
    if run_count > 1 {
        hint_items.push(("e".into(), " run", Some(ToolbarAction::SwitchEnv)));
    }
    hint_items.push((svc_key, " svc", None));
    hint_items.push(("↑↓".into(), " wt", None));
    hint_items.push(("Tab".into(), " pane", None));
    hint_items.push(("b".into(), " rail", Some(ToolbarAction::ToggleRail)));
    hint_items.push(("o".into(), " open", Some(ToolbarAction::Open)));
    hint_items.push(("^p".into(), " palette", Some(ToolbarAction::OpenPalette)));
    hint_items.push(("?".into(), " help", Some(ToolbarAction::OpenHelp)));
    hint_items.push(("q".into(), " quit", None));

    // Build left-hand status spans
    let mut left_spans: Vec<Span<'static>> = Vec::new();
    let mut left_w: usize = 0;

    if view.input_mode {
        let badge = " INPUT ";
        left_spans.push(Span::styled(" ", style_footer_bg()));
        left_spans.push(Span::styled(badge, style_selected_bold()));
        left_spans.push(Span::styled(
            format!("  Ctrl+\\ nav  ·  {env_name} · {wt_slug}"),
            style_footer_bg(),
        ));
        left_w = 1 + badge.len() + 17 + env_name.chars().count() + 3 + wt_slug.chars().count();
    } else {
        let (dot, dot_style) = if view.busy_label.is_some() {
            (
                "⟳",
                Style::default()
                    .fg(Color::Yellow)
                    .bg(Color::DarkGray)
                    .add_modifier(Modifier::BOLD),
            )
        } else if is_active || running_cnt > 0 {
            (
                "●",
                Style::default()
                    .fg(Color::Green)
                    .bg(Color::DarkGray)
                    .add_modifier(Modifier::BOLD),
            )
        } else {
            (
                "○",
                Style::default()
                    .fg(Color::Reset)
                    .bg(Color::DarkGray)
                    .add_modifier(Modifier::DIM),
            )
        };

        let env_chip = format!("{env_name} ▾");
        let env_hit_w = (3 + env_chip.chars().count()) as u16;
        hits.toolbar_buttons.push((
            Rect::new(area.x, area.y, env_hit_w.min(area.width), 1),
            ToolbarAction::SwitchEnv,
        ));

        left_spans.push(Span::styled(format!(" {dot} "), dot_style));
        left_spans.push(Span::styled(env_chip.clone(), style_footer_bold()));
        left_w += 3 + env_chip.chars().count();

        let run_tag = if run_count > 1 {
            format!(" ({}/{run_count})", view.selected_dep_idx + 1)
        } else {
            String::new()
        };
        let state_summary = if total_cnt > 0 && running_cnt > 0 {
            format!("  ·  {wt_slug}{run_tag} · {running_cnt}/{total_cnt} running")
        } else if env_incomplete {
            format!("  ·  {wt_slug}{run_tag} · env incomplete")
        } else {
            format!("  ·  {wt_slug}{run_tag} · idle")
        };
        left_w += state_summary.chars().count();
        left_spans.push(Span::styled(state_summary, style_footer_bg()));

        if let Some(lbl) = view.busy_label {
            let busy_text = format!("  ·  {lbl}");
            left_w += busy_text.chars().count();
            left_spans.push(Span::styled(
                busy_text,
                Style::default()
                    .fg(Color::Yellow)
                    .bg(Color::DarkGray)
                    .add_modifier(Modifier::BOLD),
            ));
        } else if !view.status_message.is_empty() && view.status_message != "Ready" {
            let max_msg = (area.width as usize).saturating_sub(left_w + 26);
            if max_msg >= 8 {
                let msg = format!("  ·  {}", truncate_chars(view.status_message, max_msg));
                left_w += msg.chars().count();
                left_spans.push(Span::styled(msg, style_footer_bg()));
            }
        }
    }

    // Select as many right hints as fit comfortably (keeping priority hints at the right end!)
    let avail_right = (area.width as usize).saturating_sub(left_w + 3);
    let mut selected_hints: Vec<(String, &'static str, Option<ToolbarAction>)> = Vec::new();
    let mut right_w: usize = 1; // trailing space
    for item in hint_items.into_iter().rev() {
        let item_w = item.0.chars().count() + item.1.chars().count();
        let gap = if selected_hints.is_empty() { 0 } else { 2 };
        if right_w + gap + item_w <= avail_right {
            right_w += gap + item_w;
            selected_hints.push(item);
        }
    }
    selected_hints.reverse();

    // Render left spans
    let left_rect_w = (left_w as u16).min(area.width);
    frame.render_widget(
        Paragraph::new(Line::from(left_spans)),
        Rect::new(area.x, area.y, left_rect_w, 1),
    );

    // Render right hints + clickable hit regions
    if !selected_hints.is_empty() {
        let mut rx = area.x + area.width.saturating_sub(right_w as u16);
        for (i, (key_lbl, desc_lbl, action_opt)) in selected_hints.iter().enumerate() {
            let w = (key_lbl.chars().count() + desc_lbl.chars().count()) as u16;
            let rect = Rect::new(rx, area.y, w, 1);
            if let Some(action) = action_opt {
                hits.toolbar_buttons.push((rect, *action));
            }
            frame.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(key_lbl.clone(), style_footer_bold()),
                    Span::styled(*desc_lbl, style_footer_bg()),
                ])),
                rect,
            );
            rx = rx.saturating_add(w);
            if i + 1 < selected_hints.len() {
                rx = rx.saturating_add(2);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Shared Floating Overlay System (matches Final — Command Palette Overlay (^p))
// ---------------------------------------------------------------------------

/// Applies a uniform monochrome `Color::DarkGray` scrim across the entire workspace buffer.
fn apply_monochrome_scrim(buf: &mut Buffer) {
    let area = buf.area;
    for y in area.y..area.y + area.height {
        for x in area.x..area.x + area.width {
            if let Some(cell) = buf.cell_mut((x, y)) {
                cell.set_fg(Color::DarkGray).set_bg(Color::Reset);
                cell.modifier
                    .remove(Modifier::BOLD | Modifier::REVERSED | Modifier::UNDERLINED);
            }
        }
    }
}

/// Computes a centered modal rect clamped safely to the terminal bounds.
fn centered_modal_rect(desired_w: u16, desired_h: u16, area: Rect) -> Rect {
    let max_w = area.width.saturating_sub(6).max(24).min(area.width);
    let max_h = area.height.saturating_sub(4).max(7).min(area.height);
    let w = desired_w.min(max_w);
    let h = desired_h.min(max_h);
    let x = area.x + (area.width.saturating_sub(w)) / 2;
    let y = area.y + (area.height.saturating_sub(h)) / 2;
    Rect::new(x, y, w, h)
}

struct OverlayLayout {
    header_row: Rect,
    body_rect: Rect,
    footer_row: Rect,
}

/// Renders the shared floating overlay chrome:
/// 1. Full-screen monochrome `Color::DarkGray` scrim
/// 2. `2 cols × 1 row` `Clear` halo around the floating box
/// 3. Plain unbroken sharp outer border (`Color::Cyan` or `Color::Yellow` for confirmations)
/// 4. Symmetric `0.5 : 1 : 0.5` top header/search row + full inner-width `DarkGray` rule
/// 5. Symmetric `0.5 : 1 : 0.5` bottom footer row + full inner-width `DarkGray` rule
///
/// ZERO Cyan bleed into the horizontal dividers — outer `│` stays unbroken!
fn render_overlay_frame(
    frame: &mut Frame<'_>,
    area: Rect,
    desired_w: u16,
    desired_h: u16,
    border_color: Color,
) -> OverlayLayout {
    apply_monochrome_scrim(frame.buffer_mut());

    let modal_rect = centered_modal_rect(desired_w, desired_h, area);

    // 2 cols × 1 row Clear halo so dimmed background text never touches the modal border
    let halo_x = modal_rect.x.saturating_sub(2).max(area.x);
    let halo_y = modal_rect.y.saturating_sub(1).max(area.y);
    let halo_r = (modal_rect.x + modal_rect.width + 2).min(area.x + area.width);
    let halo_b = (modal_rect.y + modal_rect.height + 1).min(area.y + area.height);
    let halo_rect = Rect::new(
        halo_x,
        halo_y,
        halo_r.saturating_sub(halo_x),
        halo_b.saturating_sub(halo_y),
    );
    frame.render_widget(Clear, halo_rect);

    // Plain unbroken box (no embedded title text on top border)
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(border_color));
    let inner = block.inner(modal_rect);
    frame.render_widget(block, modal_rect);

    if inner.height < 5 || inner.width < 8 {
        return OverlayLayout {
            header_row: inner,
            body_rect: Rect::new(inner.x, inner.y, 0, 0),
            footer_row: Rect::new(inner.x, inner.y, 0, 0),
        };
    }

    let header_row = Rect::new(inner.x, inner.y, inner.width, 1);
    let top_rule_y = inner.y + 1;
    let bot_rule_y = inner.y + inner.height - 2;
    let footer_row = Rect::new(inner.x, inner.y + inner.height - 1, inner.width, 1);
    let body_rect = Rect::new(
        inner.x,
        inner.y + 2,
        inner.width,
        inner.height.saturating_sub(4),
    );

    // Full inner-width DarkGray horizontal rules (same width as active selection highlight, zero Cyan bleed!)
    let rule = "─".repeat(inner.width as usize);
    let hl = style_hairline();
    frame.render_widget(
        Paragraph::new(Span::styled(rule.clone(), hl)),
        Rect::new(inner.x, top_rule_y, inner.width, 1),
    );
    frame.render_widget(
        Paragraph::new(Span::styled(rule, hl)),
        Rect::new(inner.x, bot_rule_y, inner.width, 1),
    );

    OverlayLayout {
        header_row,
        body_rect,
        footer_row,
    }
}

fn render_overlay_header(frame: &mut Frame<'_>, row: Rect, left: Span<'static>, right: &str) {
    let w = row.width as usize;
    let left_w = left.content.chars().count();
    let right_w = right.chars().count();
    let mut spans = vec![Span::raw("  "), left];
    if w > 4 + left_w + right_w + 1 {
        let pad = w - 4 - left_w - right_w;
        spans.push(Span::raw(" ".repeat(pad)));
        spans.push(Span::styled(right.to_string(), style_dim()));
        spans.push(Span::raw("  "));
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), row);
}

fn render_overlay_footer(
    frame: &mut Frame<'_>,
    row: Rect,
    keys: &[(&str, &str)],
    right_hint: &str,
) {
    let w = row.width as usize;
    let mut spans: Vec<Span<'static>> = vec![Span::raw("  ")];
    let mut left_w: usize = 2;
    for (i, &(k, label)) in keys.iter().enumerate() {
        if i > 0 {
            spans.push(Span::raw("   "));
            left_w += 3;
        }
        spans.push(Span::styled(k.to_string(), style_primary()));
        spans.push(Span::styled(format!(" {label}"), style_dim()));
        left_w += k.chars().count() + 1 + label.chars().count();
    }
    let right_w = right_hint.chars().count();
    if !right_hint.is_empty() && w > left_w + right_w + 3 {
        let pad = w - left_w - right_w - 2;
        spans.push(Span::raw(" ".repeat(pad)));
        spans.push(Span::styled(right_hint.to_string(), style_dim()));
        spans.push(Span::raw("  "));
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), row);
}

fn render_modal(frame: &mut Frame<'_>, area: Rect, view: &UiStateView<'_>) {
    match view.modal {
        ActiveModal::None => {}
        ActiveModal::CommandPalette { query, selected } => {
            render_command_palette(frame, area, view, query, *selected);
        }
        ActiveModal::Compose(editor) => {
            let max_h = area.height.saturating_sub(4).max(14);
            let desired_h = (editor.row_count() as u16 + 12).clamp(14, max_h);
            let layout = render_overlay_frame(frame, area, 84, desired_h, Color::Cyan);
            render_overlay_header(
                frame,
                layout.header_row,
                Span::styled("Compose & Start", style_primary()),
                &editor.worktree,
            );
            editor.draw_in_body(frame, layout.body_rect, layout.footer_row);
        }
        ActiveModal::ConfirmEnv { plan, restart, .. } => {
            let layout = render_overlay_frame(frame, area, 76, 11, Color::Yellow);
            render_overlay_header(
                frame,
                layout.header_row,
                Span::styled(
                    "Confirm Protected Environments",
                    Style::default()
                        .fg(Color::Yellow)
                        .add_modifier(Modifier::BOLD),
                ),
                "confirm: true",
            );
            let verb = if restart.is_some() {
                "restart"
            } else {
                "start"
            };
            let msg = format!(
                "\nProtected: {}\n\nPress [y] to {verb} or [Esc] to cancel.",
                plan.protected.join(", "),
            );
            frame.render_widget(
                Paragraph::new(msg)
                    .style(style_body())
                    .alignment(Alignment::Center)
                    .wrap(Wrap { trim: true }),
                layout.body_rect,
            );
            render_overlay_footer(
                frame,
                layout.footer_row,
                &[("y", verb), ("Esc / n", "cancel")],
                "",
            );
        }
        ActiveModal::ConfirmTask { task_id, protected } => {
            let layout = render_overlay_frame(frame, area, 74, 11, Color::Yellow);
            render_overlay_header(
                frame,
                layout.header_row,
                Span::styled(
                    "Confirm Protected Task",
                    Style::default()
                        .fg(Color::Yellow)
                        .add_modifier(Modifier::BOLD),
                ),
                "confirm: true",
            );
            let targets = if protected.is_empty() {
                String::new()
            } else {
                format!("\nProtected: {}", protected.join(", "))
            };
            let msg = format!(
                "\nTask `{task_id}` requires confirmation.{targets}\n\n\
                 Run this task now?"
            );
            frame.render_widget(
                Paragraph::new(msg)
                    .style(style_body())
                    .alignment(Alignment::Center)
                    .wrap(Wrap { trim: true }),
                layout.body_rect,
            );
            render_overlay_footer(
                frame,
                layout.footer_row,
                &[("Enter / y", "run"), ("Esc / n", "cancel")],
                "",
            );
        }
        ActiveModal::TaskPicker { selected } => {
            render_task_picker(frame, area, view, *selected);
        }
        ActiveModal::LinkPicker { selected } => {
            render_link_picker(frame, area, view, *selected);
        }
        ActiveModal::NewWorktree { input } => {
            render_input_modal(
                frame,
                area,
                "New Git Worktree",
                "branch name",
                input,
                "e.g. feat/auth-refresh",
                &[("Enter", "create"), ("Esc", "cancel")],
            );
        }
        ActiveModal::Filter { input } => {
            render_input_modal(
                frame,
                area,
                "Filter Worktrees",
                "/",
                input,
                "type worktree slug or branch...",
                &[("Enter", "apply"), ("Esc", "clear")],
            );
        }
        ActiveModal::Help => {
            render_help_modal(frame, area);
        }
    }
}

fn render_command_palette(
    frame: &mut Frame<'_>,
    area: Rect,
    view: &UiStateView<'_>,
    query: &str,
    selected: usize,
) {
    let items = build_palette_items(
        view.snapshot,
        view.filtered_wt_indices,
        view.selected_wt_pos,
        view.selected_dep_idx,
        view.selected_svc_idx,
        view.task_ids,
        query,
    );

    let layout = render_overlay_frame(frame, area, 78, 23, Color::Cyan);

    // Top search row (same 0.5 : 1 : 0.5 framed height as the workspace top bar)
    let cur_wg = current_worktree(view);
    let ctx_hint = format!(
        "{} · {}",
        cur_wg.map(|w| w.worktree.slug.as_str()).unwrap_or("main"),
        truncate_chars(active_run_label(view), 22)
    );

    {
        let w = layout.header_row.width as usize;
        let ctx_w = ctx_hint.chars().count();
        let max_q = w.saturating_sub(8 + ctx_w);
        let mut spans: Vec<Span<'static>> = vec![
            Span::raw("  "),
            Span::styled(
                "> ",
                Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD),
            ),
        ];
        let mut used = 4;

        if query.is_empty() {
            let ph = truncate_chars(
                "Type a command, worktree, service, or link...",
                max_q.saturating_sub(2),
            );
            spans.push(Span::styled(
                " ",
                Style::default().add_modifier(Modifier::REVERSED),
            ));
            spans.push(Span::raw(" "));
            spans.push(Span::styled(ph.clone(), style_dim()));
            used += 2 + ph.chars().count();
        } else {
            let q_disp = truncate_chars(query, max_q.saturating_sub(1));
            spans.push(Span::styled(q_disp.clone(), style_primary()));
            spans.push(Span::styled(
                " ",
                Style::default().add_modifier(Modifier::REVERSED),
            ));
            used += q_disp.chars().count() + 1;
        }

        if w > used + ctx_w + 3 {
            let pad = w - used - ctx_w - 2;
            spans.push(Span::raw(" ".repeat(pad)));
            spans.push(Span::styled(ctx_hint, style_dim()));
            spans.push(Span::raw("  "));
        }
        frame.render_widget(Paragraph::new(Line::from(spans)), layout.header_row);
    }

    // Build visual display rows (blank padding + grouped section headers + command items)
    enum DisplayRow<'a> {
        Blank,
        Section(&'static str),
        Item(usize, &'a PaletteItem),
    }

    let mut display_rows: Vec<DisplayRow<'_>> = Vec::new();
    let clamped_sel = if items.is_empty() {
        0
    } else {
        selected.min(items.len() - 1)
    };

    if items.is_empty() {
        display_rows.push(DisplayRow::Blank);
    } else {
        display_rows.push(DisplayRow::Blank);
        let mut last_section: Option<PaletteSection> = None;
        for (idx, item) in items.iter().enumerate() {
            if last_section != Some(item.section) {
                if last_section.is_some() {
                    display_rows.push(DisplayRow::Blank);
                }
                display_rows.push(DisplayRow::Section(item.section.title()));
                last_section = Some(item.section);
            }
            display_rows.push(DisplayRow::Item(idx, item));
        }
    }

    let body = layout.body_rect;
    let body_h = body.height as usize;
    let inner_w = body.width as usize;

    if items.is_empty() && body_h > 0 {
        let y = body.y + (body.height / 2).min(body.height.saturating_sub(1));
        frame.render_widget(
            Paragraph::new(format!("No matches for \"{query}\""))
                .style(style_dim())
                .alignment(Alignment::Center),
            Rect::new(body.x, y, body.width, 1),
        );
    } else if body_h > 0 {
        // Keep the selected item (and its section header when at top of section) visible
        let sel_row_idx = display_rows
            .iter()
            .position(|r| matches!(r, DisplayRow::Item(i, _) if *i == clamped_sel))
            .unwrap_or(0);
        let scroll_top = if sel_row_idx + 1 >= body_h {
            (sel_row_idx + 2).saturating_sub(body_h)
        } else {
            0
        };

        let content_w = inner_w.saturating_sub(4); // 2-col left & right margins
        let label_col_w = 24usize.min(content_w / 2);

        for (vis_i, row) in display_rows.iter().skip(scroll_top).take(body_h).enumerate() {
            let y = body.y + vis_i as u16;
            let row_rect = Rect::new(body.x, y, body.width, 1);
            match row {
                DisplayRow::Blank => {}
                DisplayRow::Section(title) => {
                    frame.render_widget(
                        Paragraph::new(Line::from(vec![
                            Span::raw("  "),
                            Span::styled(*title, style_section_header()),
                        ])),
                        row_rect,
                    );
                }
                DisplayRow::Item(idx, item) => {
                    let is_sel = *idx == clamped_sel;
                    let key_w = item.shortcut.chars().count();
                    let detail_col_w = content_w.saturating_sub(label_col_w + key_w + 2);
                    let lbl_col = pad_right_chars(&item.label, label_col_w);
                    let det_col = pad_right_chars(&item.detail, detail_col_w);
                    let gap_before_key = content_w
                        .saturating_sub(lbl_col.chars().count() + det_col.chars().count() + key_w);

                    let line = if is_sel {
                        let sel_b = style_selected_bold();
                        let sel = style_selected();
                        Line::from(vec![
                            Span::styled("  ", sel),
                            Span::styled(lbl_col, sel_b),
                            Span::styled(det_col, sel),
                            Span::styled(" ".repeat(gap_before_key), sel),
                            Span::styled(item.shortcut.clone(), sel_b),
                            Span::styled("  ", sel),
                        ])
                    } else {
                        Line::from(vec![
                            Span::raw("  "),
                            Span::styled(lbl_col, style_body()),
                            Span::styled(det_col, style_dim()),
                            Span::raw(" ".repeat(gap_before_key)),
                            Span::styled(item.shortcut.clone(), style_primary()),
                            Span::raw("  "),
                        ])
                    };
                    frame.render_widget(Paragraph::new(line), row_rect);
                }
            }
        }
    }

    render_overlay_footer(
        frame,
        layout.footer_row,
        &[("↑↓", "navigate"), ("Enter", "run"), ("Esc", "close")],
        "fuzzy: cmd · wt · svc · link",
    );
}

fn render_picker_rows(
    frame: &mut Frame<'_>,
    body: Rect,
    rows: &[(String, String, String)],
    selected: usize,
    empty_msg: &str,
) {
    let body_h = body.height as usize;
    let inner_w = body.width as usize;
    if body_h == 0 || inner_w < 8 {
        return;
    }

    if rows.is_empty() {
        let y = body.y + (body.height / 2).min(body.height.saturating_sub(1));
        frame.render_widget(
            Paragraph::new(empty_msg)
                .style(style_dim())
                .alignment(Alignment::Center),
            Rect::new(body.x, y, body.width, 1),
        );
        return;
    }

    let usable_rows = body_h.saturating_sub(1).max(1); // 1 top breathing row when space permits
    let start_y = if body_h > rows.len() + 1 {
        body.y + 1
    } else {
        body.y
    };
    let clamped = selected.min(rows.len() - 1);
    let scroll_top = if clamped >= usable_rows {
        clamped + 1 - usable_rows
    } else {
        0
    };

    let content_w = inner_w.saturating_sub(4);
    let label_col_w = 22usize.min(content_w / 2);

    for (vis_i, (orig_i, (label, detail, tag))) in rows
        .iter()
        .enumerate()
        .skip(scroll_top)
        .take(usable_rows)
        .enumerate()
    {
        let y = start_y + vis_i as u16;
        if y >= body.y + body.height {
            break;
        }
        let row_rect = Rect::new(body.x, y, body.width, 1);
        let is_sel = orig_i == clamped;

        let tag_w = tag.chars().count();
        let detail_col_w = content_w.saturating_sub(label_col_w + tag_w + 2);
        let lbl_col = pad_right_chars(label, label_col_w);
        let det_col = pad_right_chars(detail, detail_col_w);
        let gap =
            content_w.saturating_sub(lbl_col.chars().count() + det_col.chars().count() + tag_w);

        let line = if is_sel {
            let sel_b = style_selected_bold();
            let sel = style_selected();
            Line::from(vec![
                Span::styled("  ", sel),
                Span::styled(lbl_col, sel_b),
                Span::styled(det_col, sel),
                Span::styled(" ".repeat(gap), sel),
                Span::styled(tag.clone(), sel_b),
                Span::styled("  ", sel),
            ])
        } else {
            Line::from(vec![
                Span::raw("  "),
                Span::styled(lbl_col, style_body()),
                Span::styled(det_col, style_dim()),
                Span::raw(" ".repeat(gap)),
                Span::styled(tag.clone(), style_dim()),
                Span::raw("  "),
            ])
        };
        frame.render_widget(Paragraph::new(line), row_rect);
    }
}

fn render_task_picker(frame: &mut Frame<'_>, area: Rect, view: &UiStateView<'_>, selected: usize) {
    let active_tasks = current_deployment(view).map(|d| &d.tasks);
    let rows: Vec<(String, String, String)> = view
        .task_ids
        .iter()
        .map(|(id, desc)| {
            let tag = active_tasks
                .and_then(|tasks| tasks.get(id))
                .map(|t| format!("↻ {}", t.status))
                .unwrap_or_else(|| "run".to_string());
            (
                id.clone(),
                desc.clone().unwrap_or_else(|| "one-shot task".into()),
                tag,
            )
        })
        .collect();

    let h = (rows.len() as u16 + 8).clamp(10, 20);
    let layout = render_overlay_frame(frame, area, 68, h, Color::Cyan);
    render_overlay_header(
        frame,
        layout.header_row,
        Span::styled("Run Task", style_primary()),
        "tasks in runtree.yaml",
    );
    render_picker_rows(
        frame,
        layout.body_rect,
        &rows,
        selected,
        "No tasks configured under `tasks:` in runtree.yaml",
    );
    render_overlay_footer(
        frame,
        layout.footer_row,
        &[("↑↓", "select"), ("Enter", "run"), ("Esc", "close")],
        "",
    );
}

fn render_link_picker(frame: &mut Frame<'_>, area: Rect, view: &UiStateView<'_>, selected: usize) {
    let cur_links = current_deployment(view)
        .map(|d| d.links.as_slice())
        .unwrap_or(&[]);
    let rows: Vec<(String, String, String)> = cur_links
        .iter()
        .map(|link| {
            let tag = link
                .app
                .clone()
                .unwrap_or_else(|| "browser".to_string());
            (format!("↗ {}", link.id), link.url.clone(), tag)
        })
        .collect();

    let h = (rows.len() as u16 + 8).clamp(10, 20);
    let layout = render_overlay_frame(frame, area, 74, h, Color::Cyan);
    render_overlay_header(
        frame,
        layout.header_row,
        Span::styled("Routes & Links", style_primary()),
        current_deployment(view)
            .map(|d| d.worktree_slug.as_str())
            .unwrap_or(""),
    );
    render_picker_rows(
        frame,
        layout.body_rect,
        &rows,
        selected,
        "No links configured for this deployment",
    );
    render_overlay_footer(
        frame,
        layout.footer_row,
        &[("↑↓", "select"), ("Enter", "open"), ("Esc", "close")],
        "",
    );
}

fn render_input_modal(
    frame: &mut Frame<'_>,
    area: Rect,
    title: &str,
    prompt_hint: &str,
    input: &str,
    placeholder: &str,
    footer_keys: &[(&str, &str)],
) {
    let layout = render_overlay_frame(frame, area, 60, 9, Color::Cyan);
    render_overlay_header(
        frame,
        layout.header_row,
        Span::styled(title.to_string(), style_primary()),
        prompt_hint,
    );

    let y = layout.body_rect.y + layout.body_rect.height / 2;
    let row = Rect::new(layout.body_rect.x, y, layout.body_rect.width, 1);
    let mut spans: Vec<Span<'static>> = vec![
        Span::raw("  "),
        Span::styled(
            "> ",
            Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD),
        ),
    ];
    if input.is_empty() {
        spans.push(Span::styled(
            " ",
            Style::default().add_modifier(Modifier::REVERSED),
        ));
        spans.push(Span::raw(" "));
        spans.push(Span::styled(placeholder.to_string(), style_dim()));
    } else {
        spans.push(Span::styled(input.to_string(), style_primary()));
        spans.push(Span::styled(
            " ",
            Style::default().add_modifier(Modifier::REVERSED),
        ));
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), row);

    render_overlay_footer(frame, layout.footer_row, footer_keys, "");
}

fn render_help_modal(frame: &mut Frame<'_>, area: Rect) {
    let layout = render_overlay_frame(frame, area, 76, 23, Color::Cyan);
    render_overlay_header(
        frame,
        layout.header_row,
        Span::styled("Keyboard & Mouse Reference", style_primary()),
        "runtree",
    );

    let help_rows: &[(&str, &str)] = &[
        ("1-9 / ←→", "Switch service tab (or cycle split panes when pane focused)"),
        ("↑↓ / j k", "Switch worktree (or scroll PTY when pane focused)"),
        ("Tab", "Cycle focus: Worktrees → Runner → Debug Shell"),
        ("Enter / i", "Enter Terminal Input Mode on focused PTY (or click pane)"),
        ("Ctrl+\\", "Exit Terminal Input Mode back to Navigation Mode"),
        ("Ctrl+P", "Open Command Palette (fuzzy search cmds, wt, svc, links)"),
        ("s / x / r", "Compose & start / Stop run / Restart service"),
        ("e / t / o", "Switch run or compose / Run task / Open route or link"),
        ("+ / w", "Add debug shell split / Close extra split pane"),
        ("b / z / v", "Toggle sidebar rail / Zoom pane / Compare 2 services (])"),
        ("n / / / X", "New git worktree / Filter worktrees / Stop ALL runs"),
        ("m", "Toggle mouse capture (OFF for native terminal text copy)"),
        ("q / Ctrl+C", "Detach & quit TUI (services keep running in daemon)"),
    ];

    let body = layout.body_rect;
    let start_y = if body.height as usize > help_rows.len() + 1 {
        body.y + 1
    } else {
        body.y
    };
    let avail_w = body.width.saturating_sub(4) as usize;
    let key_w = 14usize;

    for (i, &(k, desc)) in help_rows.iter().enumerate() {
        let y = start_y + i as u16;
        if y >= body.y + body.height {
            break;
        }
        let line = Line::from(vec![
            Span::raw("  "),
            Span::styled(pad_right_chars(k, key_w), style_primary()),
            Span::styled(
                truncate_chars(desc, avail_w.saturating_sub(key_w)),
                style_dim(),
            ),
        ]);
        frame.render_widget(
            Paragraph::new(line),
            Rect::new(body.x, y, body.width, 1),
        );
    }

    render_overlay_footer(
        frame,
        layout.footer_row,
        &[("Esc / ?", "close"), ("Ctrl+P", "command palette")],
        "scroll wheel: 2,000-line VT100 buffer",
    );
}
