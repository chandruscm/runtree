use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::{Block, Borders, Paragraph};
use tui_term::widget::{Cursor, PseudoTerminal};

use runtree_protocol::{PaneInfo, PaneKind};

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

/// Renders an embedded live PTY pane using `tui-term::PseudoTerminal`.
pub fn render_pty_pane(
    frame: &mut Frame<'_>,
    area: Rect,
    pane: &PaneInfo,
    buffer: Option<&LocalPaneBuffer>,
    is_focused: bool,
    input_mode: bool,
) {
    let icon = match pane.kind {
        PaneKind::Runner => crate::menu::symbol("▶", ">"),
        PaneKind::Shell => "$",
        PaneKind::Custom => crate::menu::symbol("◆", "+"),
    };
    let status_tag = if pane.running {
        match pane.pid {
            Some(pid) => format!("PID {pid}"),
            None => "running".to_string(),
        }
    } else {
        match pane.exit_code {
            Some(code) => format!("exited {code}"),
            None => "stopped".to_string(),
        }
    };
    let scroll_offset = buffer.map(|b| b.scroll_offset).unwrap_or(0);
    let scroll_tag = if scroll_offset > 0 {
        format!(" [SCROLL -{scroll_offset}]")
    } else {
        String::new()
    };
    let mode_tag = if is_focused && input_mode {
        " [TYPING]"
    } else {
        ""
    };
    let health_tag = match pane.health {
        Some(runtree_protocol::ServiceHealthState::Degraded) => {
            format!(" [! degraded ({})]", pane.consecutive_failures)
        }
        Some(runtree_protocol::ServiceHealthState::Unhealthy) => {
            if let Some(ref err) = pane.last_health_error {
                let short: String = err.chars().take(48).collect();
                format!(" [x unhealthy: {short}]")
            } else {
                " [x unhealthy]".to_string()
            }
        }
        _ => String::new(),
    };

    let pipe_tag = if pane.transport == runtree_protocol::PaneTransport::Pipe {
        " [pipe]"
    } else {
        ""
    };
    let telemetry_tag = if pane.running
        && area.width >= 60
        && let Some(t) = pane.telemetry
    {
        let rss = runtree_core::process_probe::format_bytes_compact(t.rss_bytes);
        let sep = crate::menu::symbol("·", "|");
        let warn = if t.memory_limit_exceeded { "!" } else { "" };
        format!(" [{rss}{warn} {sep} {:.1}%]", t.cpu_percent)
    } else {
        String::new()
    };

    let title = format!(
        " {icon} {} {} {} ({status_tag}){health_tag}{scroll_tag}{mode_tag}{pipe_tag}{telemetry_tag} ",
        pane.service_id,
        crate::menu::symbol("·", "|"),
        pane.name
    );

    let border_style = if is_focused && input_mode {
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD)
    } else if is_focused {
        Style::default().fg(Color::Blue)
    } else {
        Style::default().fg(Color::DarkGray)
    };

    let block = Block::default()
        .border_set(crate::menu::borders())
        .borders(Borders::ALL)
        .border_style(border_style)
        .title(title);

    let Some(buffer) = buffer else {
        let placeholder = Paragraph::new("Loading pane...")
            .block(block)
            .style(Style::default().fg(Color::DarkGray));
        frame.render_widget(placeholder, area);
        return;
    };

    let mut cursor = Cursor::default();
    if !(is_focused && input_mode && buffer.scroll_offset == 0) {
        cursor = cursor.visibility(false);
    }

    let term_widget = PseudoTerminal::new(buffer.parser.screen())
        .block(block)
        .cursor(cursor);

    frame.render_widget(term_widget, area);
}
