use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use tui_term::widget::{Cursor, PseudoTerminal};

use runtree_protocol::{PaneInfo, PaneKind, ServiceHealthState, ServiceRuntimeStatus};

const TUI_SCROLLBACK_LINES: usize = 2_000;

/// Client-side VT100 terminal screen buffer hydrated from the daemon snapshot
/// and updated live at 60fps from `PaneOutput` push events.
pub struct LocalPaneBuffer {
    pub parser: vt100::Parser,
    pub cols: u16,
    pub rows: u16,
    pub scroll_offset: usize,
    pub hydrated: bool,
}

impl LocalPaneBuffer {
    pub fn new(cols: u16, rows: u16) -> Self {
        let cols = cols.max(10);
        let rows = rows.max(4);
        Self {
            parser: vt100::Parser::new(rows, cols, TUI_SCROLLBACK_LINES),
            cols,
            rows,
            scroll_offset: 0,
            hydrated: false,
        }
    }

    pub fn hydrate(&mut self, bytes: &[u8]) {
        self.parser = vt100::Parser::new(self.rows, self.cols, TUI_SCROLLBACK_LINES);
        self.parser.process(bytes);
        self.scroll_offset = 0;
        self.hydrated = true;
    }

    pub fn push_bytes(&mut self, bytes: &[u8]) {
        self.parser.process(bytes);
        if self.scroll_offset > 0 {
            self.parser.screen_mut().set_scrollback(self.scroll_offset);
            self.scroll_offset = self.parser.screen().scrollback();
        }
    }

    pub fn resize(&mut self, cols: u16, rows: u16) -> bool {
        let cols = cols.max(10);
        let rows = rows.max(4);
        if self.cols == cols && self.rows == rows {
            return false;
        }
        self.cols = cols;
        self.rows = rows;
        self.parser.screen_mut().set_size(rows, cols);
        true
    }

    pub fn scroll_up(&mut self, lines: usize) {
        let target = self.scroll_offset.saturating_add(lines);
        self.parser.screen_mut().set_scrollback(target);
        self.scroll_offset = self.parser.screen().scrollback();
    }

    pub fn scroll_down(&mut self, lines: usize) {
        let target = self.scroll_offset.saturating_sub(lines);
        self.parser.screen_mut().set_scrollback(target);
        self.scroll_offset = self.parser.screen().scrollback();
    }

    pub fn reset_scroll(&mut self) {
        if self.scroll_offset != 0 {
            self.scroll_offset = 0;
            self.parser.screen_mut().set_scrollback(0);
        }
    }
}

/// Computes the exact PTY inner viewport inside a borderless split pane area:
/// - Row 0: quiet 1-row metadata header
/// - Row 1 (when height >= 6): 1-row breathing space
/// - Remaining rows, indented 1 column from left edge: live PTY canvas
pub fn pty_content_rect(outer: Rect) -> Rect {
    if outer.width == 0 || outer.height == 0 {
        return Rect::new(outer.x, outer.y, 0, 0);
    }
    let header_rows: u16 = if outer.height >= 6 {
        2
    } else if outer.height >= 2 {
        1
    } else {
        0
    };
    let left_pad: u16 = if outer.width > 2 { 1 } else { 0 };
    Rect::new(
        outer.x.saturating_add(left_pad),
        outer.y.saturating_add(header_rows),
        outer.width.saturating_sub(left_pad),
        outer.height.saturating_sub(header_rows),
    )
}

fn rel_cwd_label(cwd: &str, worktree_path: &str) -> String {
    if let Some(rel) = cwd.strip_prefix(worktree_path) {
        let trimmed = rel.trim_start_matches('/');
        if trimmed.is_empty() {
            ".".to_string()
        } else {
            trimmed.to_string()
        }
    } else {
        std::path::Path::new(cwd)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(".")
            .to_string()
    }
}

fn short_shell_name(cmd: &str) -> &str {
    let first = cmd.split_whitespace().next().unwrap_or("shell");
    std::path::Path::new(first)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(first)
}

fn truncate_str(s: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let count = s.chars().count();
    if count <= max_chars {
        return s.to_string();
    }
    if max_chars == 1 {
        return "…".to_string();
    }
    let mut out: String = s.chars().take(max_chars - 1).collect();
    out.push('…');
    out
}

/// Renders a borderless live PTY split pane with a quiet 1-row metadata header
/// and 100% pure ANSI-16 styling (zero `Color::Rgb`).
#[allow(clippy::too_many_arguments)]
pub fn render_pty_pane(
    frame: &mut Frame<'_>,
    area: Rect,
    pane: &PaneInfo,
    service: Option<&ServiceRuntimeStatus>,
    buffer: Option<&LocalPaneBuffer>,
    is_focused: bool,
    input_mode: bool,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }

    let dim = Style::default().fg(Color::Reset).add_modifier(Modifier::DIM);
    let primary = Style::default().fg(Color::Reset).add_modifier(Modifier::BOLD);
    let scroll_offset = buffer.map(|b| b.scroll_offset).unwrap_or(0);

    // 1. Quiet 1-row metadata header
    if area.height >= 2 {
        let header_rect = Rect::new(area.x, area.y, area.width, 1);

        let mut left_spans: Vec<Span<'static>> = Vec::new();
        let mut left_w: usize = 0;

        let push_left = |spans: &mut Vec<Span<'static>>, w: &mut usize, text: String, style: Style| {
            *w += text.chars().count();
            spans.push(Span::styled(text, style));
        };

        match pane.kind {
            PaneKind::Runner => {
                let (dot, dot_color) = if !pane.running {
                    ("○", Color::DarkGray)
                } else {
                    match pane.health {
                        Some(ServiceHealthState::Degraded) => ("▲", Color::Yellow),
                        Some(ServiceHealthState::Unhealthy) => ("✖", Color::Red),
                        _ => ("●", Color::Green),
                    }
                };
                push_left(
                    &mut left_spans,
                    &mut left_w,
                    format!(" {dot} "),
                    Style::default().fg(dot_color).add_modifier(Modifier::BOLD),
                );
                let title_style = if is_focused {
                    primary
                } else {
                    Style::default().fg(Color::Reset)
                };
                push_left(&mut left_spans, &mut left_w, pane.name.clone(), title_style);
                if !pane.command.is_empty() {
                    let cmd_preview = truncate_str(&pane.command, 42);
                    push_left(&mut left_spans, &mut left_w, format!("  {cmd_preview}"), dim);
                }
            }
            PaneKind::Shell | PaneKind::Custom => {
                let icon = if pane.kind == PaneKind::Shell { "$" } else { "◆" };
                push_left(
                    &mut left_spans,
                    &mut left_w,
                    format!(" {icon} "),
                    Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD),
                );
                let title_style = if is_focused {
                    primary
                } else {
                    Style::default().fg(Color::Reset)
                };
                push_left(&mut left_spans, &mut left_w, pane.name.clone(), title_style);
                let shell = short_shell_name(&pane.command);
                let rel = rel_cwd_label(&pane.cwd, &pane.worktree_path);
                push_left(
                    &mut left_spans,
                    &mut left_w,
                    format!("  {shell} · {rel}"),
                    dim,
                );
            }
        }

        // Health / scroll / input indicators inline on the left
        match pane.health {
            Some(ServiceHealthState::Degraded) => {
                push_left(
                    &mut left_spans,
                    &mut left_w,
                    format!("  ▲ degraded ({})", pane.consecutive_failures),
                    Style::default().fg(Color::Yellow),
                );
            }
            Some(ServiceHealthState::Unhealthy) => {
                push_left(
                    &mut left_spans,
                    &mut left_w,
                    "  ✖ unhealthy".to_string(),
                    Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
                );
            }
            _ => {}
        }

        if scroll_offset > 0 {
            push_left(
                &mut left_spans,
                &mut left_w,
                format!("  [-{scroll_offset}]"),
                Style::default().fg(Color::Yellow),
            );
        }

        if is_focused && input_mode {
            push_left(
                &mut left_spans,
                &mut left_w,
                "  ".to_string(),
                Style::default(),
            );
            push_left(
                &mut left_spans,
                &mut left_w,
                " INPUT ".to_string(),
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::REVERSED | Modifier::BOLD),
            );
        }

        // Right-aligned quiet metadata
        let right_text = match pane.kind {
            PaneKind::Runner => {
                let mut parts: Vec<String> = Vec::new();
                if let Some(url) = service.and_then(|s| s.url.as_deref()) {
                    parts.push(url.to_string());
                }
                let port_opt = pane.route_port.or_else(|| service.and_then(|s| s.port));
                let proc_part = if pane.running {
                    match (port_opt, pane.pid) {
                        (Some(p), Some(pid)) => format!("→ :{p} · pid {pid}"),
                        (Some(p), None) => format!("→ :{p}"),
                        (None, Some(pid)) => format!("pid {pid}"),
                        (None, None) => "live".to_string(),
                    }
                } else {
                    match pane.exit_code {
                        Some(code) => format!("exited {code}"),
                        None => "stopped".to_string(),
                    }
                };
                parts.push(proc_part);
                format!("{} ", parts.join("  "))
            }
            PaneKind::Shell | PaneKind::Custom => {
                if is_focused && input_mode {
                    "Ctrl+\\ nav · + split ".to_string()
                } else {
                    "Tab focus · Enter type · + split ".to_string()
                }
            }
        };

        let avail_w = area.width as usize;
        let right_w = right_text.chars().count();
        if avail_w > left_w + right_w + 2 {
            let pad = avail_w - left_w - right_w;
            left_spans.push(Span::raw(" ".repeat(pad)));
            let right_style = if is_focused && input_mode && pane.kind != PaneKind::Runner {
                Style::default().fg(Color::Cyan)
            } else {
                dim
            };
            left_spans.push(Span::styled(right_text, right_style));
        } else if avail_w > left_w + 8 {
            let max_r = avail_w - left_w - 2;
            let trunc = truncate_str(&right_text, max_r);
            let pad = avail_w.saturating_sub(left_w + trunc.chars().count());
            left_spans.push(Span::raw(" ".repeat(pad)));
            left_spans.push(Span::styled(trunc, dim));
        }

        frame.render_widget(Paragraph::new(Line::from(left_spans)), header_rect);
    }

    // 2. Live PTY viewport (1-col left margin, borderless)
    let pty_rect = pty_content_rect(area);
    if pty_rect.width == 0 || pty_rect.height == 0 {
        return;
    }

    let Some(buffer) = buffer else {
        let placeholder = Paragraph::new("Loading pane...").style(dim);
        frame.render_widget(placeholder, pty_rect);
        return;
    };

    let mut cursor = Cursor::default();
    if !(is_focused && input_mode && buffer.scroll_offset == 0) {
        cursor = cursor.visibility(false);
    }

    let term_widget = PseudoTerminal::new(buffer.parser.screen()).cursor(cursor);
    frame.render_widget(term_widget, pty_rect);
}
