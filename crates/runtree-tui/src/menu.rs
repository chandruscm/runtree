//! One menu layout for inline prompts and workspace dialogs.
use crossterm::{
    cursor::{Hide, MoveToColumn, MoveUp, Show},
    event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers},
    execute, queue,
    style::{Attribute, Color, Print, SetAttribute, SetForegroundColor},
    terminal::{self, Clear, ClearType},
};
use ratatui::{
    Frame,
    layout::Rect,
    style::{Color as UiColor, Style, Stylize},
    text::{Line, Span},
    widgets::{Clear as ClearArea, Paragraph},
};
use std::io::{self, Write};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

pub const NAV: &str = "↑/↓ move · Enter select · Esc cancel";
pub const BACK: &str = "↑/↓ move · Enter select · Esc back";

pub fn confirmation_targets(targets: &[String]) -> Vec<String> {
    let mut lines = vec!["The following selections require confirmation:".into()];
    lines.extend_from_slice(targets);
    lines
}

pub fn cancelled(key: KeyEvent) -> bool {
    key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL)
}

pub fn navigate(cursor: &mut usize, count: usize, code: KeyCode) -> bool {
    let count = count.max(1);
    match code {
        KeyCode::Up | KeyCode::Char('k') => *cursor = (*cursor + count - 1) % count,
        KeyCode::Down | KeyCode::Char('j') => *cursor = (*cursor + 1) % count,
        _ => return false,
    }
    true
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tone {
    Normal,
    Bold,
    Dim,
    Warning,
    Answer,
}

struct Row {
    prefix: &'static str,
    text: String,
    tone: Tone,
}

impl Row {
    fn marker(&self) -> Color {
        match self.prefix {
            "◆  " => Color::Cyan,
            "   ● " | "✓  " => Color::Green,
            "✖  " | "   ⚠ " => Color::Yellow,
            _ => Color::Reset,
        }
    }

    fn line(self) -> Line<'static> {
        let marker = match self.marker() {
            Color::Cyan => UiColor::Cyan,
            Color::Green => UiColor::Green,
            Color::Yellow => UiColor::Yellow,
            _ => UiColor::Reset,
        };
        let style = match self.tone {
            Tone::Normal => Style::default(),
            Tone::Bold => Style::default().bold(),
            Tone::Dim => Style::default().dim(),
            Tone::Warning => Style::default().yellow(),
            Tone::Answer => Style::default().cyan(),
        };
        Line::from(vec![
            Span::raw(self.prefix).fg(marker),
            Span::styled(self.text, style),
        ])
    }

    fn print(&self, out: &mut impl Write) -> io::Result<()> {
        queue!(
            out,
            SetForegroundColor(self.marker()),
            Print(self.prefix),
            SetForegroundColor(Color::Reset)
        )?;
        match self.tone {
            Tone::Normal => (),
            Tone::Bold => queue!(out, SetAttribute(Attribute::Bold))?,
            Tone::Dim => queue!(out, SetAttribute(Attribute::Dim))?,
            Tone::Warning => queue!(out, SetForegroundColor(Color::Yellow))?,
            Tone::Answer => queue!(out, SetForegroundColor(Color::Cyan))?,
        }
        queue!(out, Print(&self.text), SetAttribute(Attribute::Reset))
    }

    // Break prose at spaces where possible, and long filenames at grapheme boundaries.
    fn wrap(&self, width: usize, lines: &mut Vec<Row>) {
        let indent = self.prefix.width();
        let available = width.saturating_sub(indent).max(1);
        let mut prefix = self.prefix;
        let mut rest = self.text.as_str();
        loop {
            let mut used = 0;
            let mut space = None;
            let mut end = rest.len();
            for (i, g) in rest.grapheme_indices(true) {
                if g == " " && i > 0 {
                    space = Some(i);
                }
                used += g.width();
                if used > available && i > 0 {
                    end = space.unwrap_or(i);
                    break;
                }
            }
            lines.push(Row {
                prefix,
                text: rest[..end].to_owned(),
                tone: self.tone,
            });
            if end == rest.len() {
                break;
            }
            rest = rest[end..].strip_prefix(' ').unwrap_or(&rest[end..]);
            if rest.is_empty() {
                break;
            }
            prefix = &"     "[..indent];
        }
    }
}

pub struct Menu {
    rows: Vec<Row>,
    focus: usize,
    footer: &'static str,
}

impl Menu {
    pub fn new(title: &str) -> Self {
        let mut menu = Self {
            rows: vec![],
            focus: 0,
            footer: NAV,
        };
        menu.push("◆  ", title, Tone::Bold);
        menu.space();
        menu
    }

    fn push(&mut self, prefix: &'static str, text: &str, tone: Tone) {
        self.rows.push(Row {
            prefix,
            text: text.replace(char::is_control, " "),
            tone,
        });
    }

    pub fn footer(&mut self, text: &'static str) {
        self.footer = text;
    }
    pub fn space(&mut self) {
        self.push("", "", Tone::Normal);
    }
    pub fn hint(&mut self, text: &str) {
        self.push("     ", text, Tone::Normal);
    }
    pub fn detail(&mut self, text: &str) {
        self.push("     ", text, Tone::Dim);
    }
    pub fn note(&mut self, text: &str) {
        self.push("   ", text, Tone::Normal);
    }
    pub fn muted(&mut self, text: &str) {
        self.push("   ", text, Tone::Dim);
    }
    pub fn warning(&mut self, text: &str) {
        self.push("   ⚠ ", text, Tone::Warning);
    }

    pub fn option(&mut self, label: &str, selected: bool) {
        self.choice(label, selected, false);
    }

    pub fn choice(&mut self, label: &str, selected: bool, warning: bool) {
        if selected {
            self.focus = self.rows.len();
            self.push("   ● ", label, Tone::Bold);
        } else {
            self.push(
                "   ○ ",
                label,
                if warning { Tone::Warning } else { Tone::Normal },
            );
        }
    }

    pub fn action(&mut self, label: &str, selected: bool, enabled: bool) {
        if enabled {
            self.option(label, selected);
        } else {
            if selected {
                self.focus = self.rows.len();
            }
            self.push(if selected { "   › " } else { "     " }, label, Tone::Dim);
        }
    }

    pub fn summary(&mut self, text: &str) {
        self.rows.insert(
            0,
            Row {
                prefix: "✓  ",
                text: text.replace(char::is_control, " "),
                tone: Tone::Answer,
            },
        );
        self.rows.insert(
            1,
            Row {
                prefix: "",
                text: String::new(),
                tone: Tone::Normal,
            },
        );
        self.focus += 2;
    }

    fn layout(&self, width: usize, height: usize, scroll: i32) -> Vec<Row> {
        let mut lines = vec![];
        let mut focus = 0;
        for (i, row) in self.rows.iter().enumerate() {
            if i == self.focus {
                focus = lines.len();
            }
            row.wrap(width, &mut lines);
        }
        let mut footer = vec![];
        Row {
            prefix: "   ",
            text: self.footer.into(),
            tone: Tone::Dim,
        }
        .wrap(width, &mut footer);
        if lines.len() + footer.len() < height {
            lines.push(Row {
                prefix: "",
                text: String::new(),
                tone: Tone::Normal,
            });
        }
        let room = height.saturating_sub(footer.len()).max(1);
        if lines.len() > room {
            // Keep the question visible while moving through long lists.
            let pinned = if room >= 5 {
                let question = lines
                    .iter()
                    .position(|row| row.prefix == "◆  ")
                    .unwrap_or(0);
                let header_end = lines
                    .iter()
                    .enumerate()
                    .skip(question)
                    .find(|(_, row)| row.text.is_empty())
                    .map_or(0, |(i, _)| i);
                if header_end > room / 2 { 0 } else { header_end }
            } else {
                0
            };
            let start = focus
                .saturating_sub((room / 3).max(pinned))
                .min(lines.len() - room)
                .saturating_add_signed(scroll as isize)
                .min(lines.len() - room);
            lines.drain(pinned..pinned + start);
            lines.truncate(room);
        }
        lines.extend(footer);
        lines.truncate(height);
        lines
    }

    pub fn draw(&self, frame: &mut Frame, area: Rect, scroll: i32) {
        frame.render_widget(ClearArea, area);
        let lines: Vec<_> = self
            .layout(area.width.into(), area.height.into(), scroll)
            .into_iter()
            .map(Row::line)
            .collect();
        frame.render_widget(Paragraph::new(lines), area);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_paths_and_keeps_navigation_visible() {
        let mut menu = Menu::new("Choose a configuration");
        let path = format!(
            "~/{}-12345678/runtree.local.yaml",
            "目录e\u{301}".repeat(12)
        );
        menu.option("Personal", true);
        menu.detail(&path);
        for width in [40, 60, 80, 120, 160] {
            let rows = menu.layout(width, 24, 0);
            assert!(
                rows.iter()
                    .all(|r| r.prefix.width() + r.text.width() <= width)
            );
            let wrapped = rows
                .iter()
                .filter(|r| r.prefix == "     ")
                .map(|r| r.text.as_str())
                .collect::<String>();
            assert_eq!(wrapped, path);
        }
        for i in 0..100 {
            menu.option(&format!("service-{i}"), i == 98);
        }
        let rows = menu.layout(40, 7, 0);
        assert_eq!(rows.len(), 7);
        assert_eq!(rows[0].text, "Choose a configuration");
        assert!(rows.iter().any(|r| r.text == "service-98"));
        assert_eq!(rows.last().unwrap().text, NAV);
    }

    #[test]
    fn confirmation_defaults_to_no_and_uses_vertical_navigation() {
        let mut state = Confirmation::default();
        let mut press = |code| state.handle(KeyEvent::new(code, KeyModifiers::NONE));
        assert_eq!(press(KeyCode::Right), None);
        assert_eq!(press(KeyCode::Enter), Some(false));
        assert_eq!(press(KeyCode::Up), None);
        assert_eq!(press(KeyCode::Enter), Some(true));
        assert_eq!(press(KeyCode::Char('n')), Some(false));
        assert_eq!(press(KeyCode::Char('Y')), Some(true));
    }
}

/// Keep the cursor at the first row between frames so resize and collapse
/// never need to guess how many terminal rows the previous menu occupied.
pub struct Inline<W: Write> {
    out: io::BufWriter<W>,
}

impl<W: Write> Inline<W> {
    pub fn enter(out: W) -> io::Result<Self> {
        terminal::enable_raw_mode()?;
        let mut inline = Self {
            out: io::BufWriter::new(out),
        };
        execute!(inline.out, Hide)?;
        Ok(inline)
    }

    pub fn read(&mut self, menu: &Menu, scroll: i32) -> io::Result<KeyEvent> {
        loop {
            let (cols, rows) = terminal::size().unwrap_or((80, 24));
            let width = if cols == 0 {
                80
            } else {
                cols.saturating_sub(1)
            };
            let height = if rows == 0 { 24 } else { rows };
            let lines = menu.layout(width.into(), height.into(), scroll);
            queue!(self.out, MoveToColumn(0), Clear(ClearType::FromCursorDown))?;
            for (i, line) in lines.iter().enumerate() {
                if i > 0 {
                    queue!(self.out, Print("\r\n"))?;
                }
                line.print(&mut self.out)?;
            }
            if lines.len() > 1 {
                queue!(self.out, MoveUp((lines.len() - 1) as u16))?;
            }
            execute!(self.out, MoveToColumn(0))?;
            loop {
                match event::read()? {
                    Event::Key(key) if key.kind == KeyEventKind::Press => return Ok(key),
                    Event::Resize(..) => break,
                    _ => {}
                }
            }
        }
    }

    pub fn finish(&mut self, title: &str, choice: Option<&str>) -> io::Result<()> {
        let (prefix, tone, answer) = match choice {
            Some(answer) => ("✓  ", Tone::Answer, answer),
            None => ("✖  ", Tone::Warning, "Cancelled"),
        };
        queue!(self.out, Clear(ClearType::FromCursorDown))?;
        Row {
            prefix,
            tone,
            text: format!("{title} › {answer}").replace(char::is_control, " "),
        }
        .print(&mut self.out)?;
        execute!(self.out, Print("\r\n"))
    }
}

impl<W: Write> Drop for Inline<W> {
    fn drop(&mut self) {
        let _ = execute!(self.out, SetAttribute(Attribute::Reset), Show);
        let _ = terminal::disable_raw_mode();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Confirmation {
    pub yes: bool,
    pub scroll: i32,
}

impl Confirmation {
    pub fn menu(&self, title: &str, context: &[String]) -> Menu {
        let mut menu = Menu::new(title);
        for line in context {
            menu.note(line);
        }
        if !context.is_empty() {
            menu.space();
        }
        menu.option("Yes", self.yes);
        menu.option("No", !self.yes);
        menu
    }

    pub fn handle(&mut self, key: KeyEvent) -> Option<bool> {
        if cancelled(key) {
            return Some(false);
        }
        match key.code {
            KeyCode::Char('y' | 'Y') => return Some(true),
            KeyCode::Char('n' | 'N') | KeyCode::Esc => return Some(false),
            KeyCode::Enter => return Some(self.yes),
            KeyCode::Up | KeyCode::Down | KeyCode::Char('j' | 'k') => {
                self.yes = !self.yes;
                self.scroll = 0;
            }
            KeyCode::PageUp => self.scroll = self.scroll.saturating_sub(3),
            KeyCode::PageDown => self.scroll = self.scroll.saturating_add(3).min(0),
            _ => {}
        }
        None
    }
}
