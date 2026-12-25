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
use std::io::{self, IsTerminal, Write};
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

pub const NAV: &str = "↑/↓ move · Enter select · Esc quit";
pub const BACK: &str = "↑/↓ move · Enter select · Esc back · Ctrl+C quit";

pub struct Capabilities {
    pub plain: bool,
    pub ascii: bool,
    pub color: bool,
}

pub static TERMINAL: LazyLock<Capabilities> = LazyLock::new(|| {
    let plain = std::env::var("TERM").is_ok_and(|s| s == "dumb");
    let locale = ["LC_ALL", "LC_CTYPE", "LANG"]
        .iter()
        .filter_map(|key| std::env::var(key).ok())
        .find(|s| !s.is_empty());
    let ascii = plain
        || std::env::var_os("RUNTREE_ASCII").is_some_and(|s| s == "1")
        || locale.is_some_and(|s| {
            let s = s.to_ascii_lowercase();
            s == "c"
                || s == "posix"
                || (s.contains('.') && !s.contains("utf-8") && !s.contains("utf8"))
        });
    Capabilities {
        plain,
        ascii,
        color: !plain && std::env::var_os("NO_COLOR").is_none_or(|s| s.is_empty()),
    }
});

pub fn symbol(unicode: &'static str, ascii: &'static str) -> &'static str {
    if TERMINAL.ascii { ascii } else { unicode }
}

/// Only for generated descriptions. Paths, command previews and service
/// output must keep their original characters.
pub(crate) fn annotation(text: &str) -> std::borrow::Cow<'_, str> {
    if !TERMINAL.ascii || text.is_ascii() {
        return text.into();
    }
    text.replace('·', "|")
        .replace('›', ">")
        .replace('→', "->")
        .replace('≠', "!=")
        .replace(['–', '—'], "-")
        .replace('✓', "[ok]")
        .replace('▲', "!")
        .replace('✖', "[x]")
        .into()
}

pub(crate) fn borders() -> ratatui::symbols::border::Set<'static> {
    use ratatui::symbols::border;
    if !TERMINAL.ascii {
        return border::PLAIN;
    }
    border::Set {
        top_left: "+",
        top_right: "+",
        bottom_left: "+",
        bottom_right: "+",
        vertical_left: "|",
        vertical_right: "|",
        horizontal_top: "-",
        horizontal_bottom: "-",
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Exit {
    Back,
    Quit,
}

pub fn exit(key: KeyEvent, nested: bool) -> Option<Exit> {
    if cancelled(key) {
        Some(Exit::Quit)
    } else if key.code == KeyCode::Esc {
        Some(if nested { Exit::Back } else { Exit::Quit })
    } else {
        None
    }
}

pub fn confirmation_targets(targets: &[String]) -> Vec<String> {
    let mut lines = vec!["Requires confirmation:".into()];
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
            "◆  " | "?  " => Color::Cyan,
            "   ● " | "   › " | "✓  " | "   > " | "[ok] " => Color::Green,
            "✖  " | "   ⚠ " | "[x] " | " [!] " => Color::Yellow,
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
            Tone::Warning => Style::default().yellow(),
            Tone::Answer => Style::default().cyan(),
        };
        Line::from(vec![
            Span::raw(self.prefix).fg(marker),
            Span::styled(self.text, style),
        ])
    }

    fn print(&self, out: &mut impl Write) -> io::Result<()> {
        if !TERMINAL.color {
            return queue!(out, Print(self.prefix), Print(&self.text));
        }
        queue!(
            out,
            SetForegroundColor(self.marker()),
            Print(self.prefix),
            SetForegroundColor(Color::Reset)
        )?;
        match self.tone {
            Tone::Normal => (),
            Tone::Bold => queue!(out, SetAttribute(Attribute::Bold))?,
            Tone::Warning => queue!(out, SetForegroundColor(Color::Yellow))?,
            Tone::Answer => queue!(out, SetForegroundColor(Color::Cyan))?,
        }
        queue!(out, Print(&self.text), SetAttribute(Attribute::Reset))
    }

    // Break prose at spaces where possible, and long filenames at grapheme boundaries.
    fn wrap(&self, width: usize, lines: &mut Vec<Row>) {
        let mut prefix = self.display_prefix();
        let indent = prefix.width();
        let available = width.saturating_sub(indent).max(1);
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
            prefix = &"        "[..indent];
        }
    }

    fn display_prefix(&self) -> &'static str {
        if !TERMINAL.ascii {
            return self.prefix;
        }
        match self.prefix {
            "◆  " => "?  ",
            "   ● " | "   › " => "   > ",
            "   ○ " => "     ",
            "✓  " => "[ok] ",
            "   ⚠ " => " [!] ",
            "✖  " => "[x] ",
            other => other,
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
        self.push("     ", text, Tone::Normal);
    }
    pub fn note(&mut self, text: &str) {
        self.push("   ", text, Tone::Normal);
    }
    pub fn input(&mut self, label: &str, value: &str) {
        self.focus = self.rows.len();
        self.note(&format!("{label}: {value}{}", symbol("▏", "_")));
    }
    pub fn warning(&mut self, text: &str) {
        self.push("   ⚠ ", text, Tone::Warning);
    }

    pub fn option(&mut self, label: &str, selected: bool) {
        if selected {
            self.focus = self.rows.len();
        }
        self.push(
            if selected { "   ● " } else { "   ○ " },
            label,
            if selected { Tone::Bold } else { Tone::Normal },
        );
    }

    pub fn choice(&mut self, label: &str, selected: bool, warning: bool) {
        if selected {
            self.focus = self.rows.len();
            self.push("   › ", label, Tone::Bold);
        } else {
            self.push(
                "     ",
                label,
                if warning { Tone::Warning } else { Tone::Normal },
            );
        }
    }

    pub fn action(&mut self, label: &str, selected: bool, enabled: bool) {
        if enabled {
            self.choice(label, selected, false);
        } else {
            self.choice(&format!("{label} (unavailable)"), selected, false);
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

    fn layout_scroll(&self, width: usize, height: usize, scroll: i32) -> (Vec<Row>, i32) {
        if width < 24 || height < 7 {
            return (
                vec![Row {
                    prefix: "",
                    text: "Resize to 40x12".chars().take(width).collect(),
                    tone: Tone::Bold,
                }],
                0,
            );
        }
        let mut lines = vec![];
        let mut focus = 0;
        let mut question = 0;
        for (i, row) in self.rows.iter().enumerate() {
            if row.prefix == "◆  " {
                question = lines.len();
            }
            if i == self.focus {
                focus = lines.len();
            }
            row.wrap(width, &mut lines);
            if i == self.focus && row.prefix == "   " {
                focus = lines.len() - 1;
            }
        }
        // Wrap between shortcuts so a key and its action stay together.
        let mut footer: Vec<Row> = vec![];
        for key in self.footer.split(" · ") {
            let key = if TERMINAL.ascii {
                key.replace("↑/↓", "Up/Down")
            } else {
                key.into()
            };
            if let Some(last) = footer.last_mut()
                && last.text.width() + key.width() + 6 <= width
            {
                last.text.push_str(symbol(" · ", " | "));
                last.text.push_str(&key);
            } else {
                footer.push(Row {
                    prefix: "   ",
                    text: key,
                    tone: Tone::Normal,
                });
            }
        }
        let mut room = height.saturating_sub(footer.len()).max(1);
        if lines.len() > room && question > 0 {
            // On short screens give the current question priority over history.
            lines.drain(..question);
            focus = focus.saturating_sub(question);
        }
        if lines.len() + footer.len() < height {
            lines.push(Row {
                prefix: "",
                text: String::new(),
                tone: Tone::Normal,
            });
        }
        let mut clamped = 0;
        if lines.len() > room {
            let indicator = room >= 6;
            room -= usize::from(indicator);
            // Keep the question visible while moving through long lists.
            let pinned = if room >= 5 {
                let header_end = lines
                    .iter()
                    .enumerate()
                    .find(|(_, row)| row.text.is_empty())
                    .map_or(0, |(i, _)| i);
                if header_end > room / 2 { 0 } else { header_end }
            } else {
                0
            };
            let base = focus
                .saturating_sub((room / 3).max(pinned))
                .min(lines.len() - room);
            let start = base
                .saturating_add_signed(scroll as isize)
                .min(lines.len() - room);
            clamped = start as i32 - base as i32;
            if indicator {
                footer.insert(
                    0,
                    Row {
                        prefix: "   ",
                        text: format!(
                            "PgUp/PgDn  {}-{}/{}",
                            start + pinned + 1,
                            start + room,
                            lines.len()
                        ),
                        tone: Tone::Normal,
                    },
                );
            }
            lines.drain(pinned..pinned + start);
            lines.truncate(room);
        }
        lines.extend(footer);
        lines.truncate(height);
        (lines, clamped)
    }

    fn layout(&self, width: usize, height: usize, scroll: i32) -> Vec<Row> {
        self.layout_scroll(width, height, scroll).0
    }

    pub fn clamp_scroll(&self, width: usize, height: usize, scroll: i32) -> i32 {
        self.layout_scroll(width, height, scroll).1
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

/// Keep the cursor at the first row between frames so resize and collapse
/// never need to guess how many terminal rows the previous menu occupied.
pub struct Inline<W: Write> {
    out: io::BufWriter<W>,
    showing_menu: bool,
}

static INLINE_PANIC_HOOK: std::sync::Once = std::sync::Once::new();
static INLINE_ACTIVE: AtomicBool = AtomicBool::new(false);

impl<W: Write> Inline<W> {
    pub fn enter(out: W) -> io::Result<Self> {
        INLINE_PANIC_HOOK.call_once(|| {
            let prev_hook = std::panic::take_hook();
            std::panic::set_hook(Box::new(move |info| {
                if INLINE_ACTIVE.swap(false, Ordering::SeqCst) {
                    if !TERMINAL.plain {
                        if io::stderr().is_terminal() {
                            let mut stderr = io::stderr();
                            if TERMINAL.color {
                                let _ = queue!(stderr, SetAttribute(Attribute::Reset));
                            }
                            let _ = execute!(stderr, Show);
                        } else if io::stdout().is_terminal() {
                            let mut stdout = io::stdout();
                            if TERMINAL.color {
                                let _ = queue!(stdout, SetAttribute(Attribute::Reset));
                            }
                            let _ = execute!(stdout, Show);
                        }
                    }
                    let _ = terminal::disable_raw_mode();
                }
                prev_hook(info);
            }));
        });
        terminal::enable_raw_mode()?;
        INLINE_ACTIVE.store(true, Ordering::SeqCst);
        // Prime crossterm's lazy SIGWINCH handler before querying terminal size
        // and flushing the first frame so immediate resizes are never missed.
        if !TERMINAL.plain {
            let _ = event::poll(Duration::ZERO);
        }
        let mut inline = Self {
            out: io::BufWriter::new(out),
            showing_menu: false,
        };
        if !TERMINAL.plain {
            execute!(inline.out, Hide)?;
        }
        Ok(inline)
    }

    /// A line-oriented display for TTYs without cursor movement. Read keys
    /// directly so Esc and Ctrl+C still work without waiting for a newline.
    pub fn numbered(
        &mut self,
        menu: &Menu,
        confirm: bool,
        nested: bool,
    ) -> io::Result<Result<usize, Exit>> {
        let mut count = 0;
        let mut default = 1;
        for row in &menu.rows {
            if matches!(row.prefix, "   ● " | "   ○ ") {
                count += 1;
                if row.prefix == "   ● " {
                    default = count;
                }
                write!(self.out, "  {count}. {}\r\n", row.text)?;
            } else {
                write!(self.out, "{}{}\r\n", row.display_prefix(), row.text)?;
            }
        }
        let back = if nested { "back" } else { "quit" };
        let mut input = String::new();
        loop {
            write!(
                self.out,
                "Choose 1-{count} [{default}] | Enter | Esc {back} | Ctrl+C quit: "
            )?;
            self.out.flush()?;
            loop {
                let Event::Key(key) = event::read()? else {
                    continue;
                };
                if key.kind != KeyEventKind::Press {
                    continue;
                }
                if let Some(exit) = exit(key, nested) {
                    write!(self.out, "\r\n")?;
                    return Ok(Err(exit));
                }
                match key.code {
                    KeyCode::Char(c) if c.is_ascii_digit() => {
                        input.push(c);
                        write!(self.out, "{c}")?;
                    }
                    KeyCode::Backspace if input.pop().is_some() => write!(self.out, "\x08 \x08")?,
                    KeyCode::Enter => {
                        write!(self.out, "\r\n")?;
                        let number = if input.is_empty() {
                            default
                        } else {
                            input.parse().unwrap_or(0)
                        };
                        if (1..=count).contains(&number) {
                            return Ok(Ok(number - 1));
                        }
                        input.clear();
                        break;
                    }
                    KeyCode::Char(c @ ('y' | 'Y' | 'n' | 'N')) if confirm => {
                        write!(self.out, "{c}\r\n")?;
                        return Ok(Ok(usize::from(!c.eq_ignore_ascii_case(&'y'))));
                    }
                    _ => {}
                }
                self.out.flush()?;
            }
        }
    }

    pub fn read(&mut self, menu: &Menu, scroll: &mut i32) -> io::Result<KeyEvent> {
        loop {
            let size = terminal::size().unwrap_or((80, 24));
            let (cols, rows) = size;
            let width = if cols == 0 {
                80
            } else {
                cols.saturating_sub(1)
            };
            let height = if rows == 0 { 24 } else { rows };
            let (lines, clamped) = menu.layout_scroll(width.into(), height.into(), *scroll);
            *scroll = clamped;
            self.showing_menu = true;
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
                if terminal::size().ok().is_some_and(|current| current != size) {
                    break;
                }
                match event::read()? {
                    Event::Key(key)
                        if key.kind == KeyEventKind::Press
                            && ((width >= 24 && height >= 7) || exit(key, true).is_some()) =>
                    {
                        return Ok(key);
                    }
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
        self.clear()?;
        let mut row = Row {
            prefix,
            tone,
            text: format!("{title} {} {answer}", symbol("›", ">")).replace(char::is_control, " "),
        };
        row.prefix = row.display_prefix();
        row.print(&mut self.out)?;
        execute!(self.out, Print("\r\n"))
    }

    fn clear(&mut self) -> io::Result<()> {
        if self.showing_menu {
            execute!(self.out, Clear(ClearType::FromCursorDown))?;
            self.showing_menu = false;
        }
        Ok(())
    }
}

impl<W: Write> Drop for Inline<W> {
    fn drop(&mut self) {
        INLINE_ACTIVE.store(false, Ordering::SeqCst);
        let _ = self.clear();
        if !TERMINAL.plain {
            if TERMINAL.color {
                let _ = queue!(self.out, SetAttribute(Attribute::Reset));
            }
            let _ = execute!(self.out, Show);
        }
        let _ = terminal::disable_raw_mode();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Confirmation {
    pub yes: bool,
    pub scroll: i32,
}

impl Confirmation {
    pub fn menu(&self, title: &str, context: &[String], nested: bool) -> Menu {
        let mut menu = Menu::new(title);
        menu.footer(if nested {
            "↑/↓ move · Enter confirm · Esc back · Ctrl+C quit"
        } else {
            "↑/↓ move · Enter confirm · Esc quit"
        });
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
        match key.code {
            KeyCode::Char('y' | 'Y') => return Some(true),
            KeyCode::Char('n' | 'N') => return Some(false),
            KeyCode::Enter => return Some(self.yes),
            KeyCode::Up | KeyCode::Down | KeyCode::Char('j' | 'k') => {
                self.yes = !self.yes;
                self.scroll = 0;
            }
            KeyCode::PageUp => self.scroll = self.scroll.saturating_sub(3),
            KeyCode::PageDown => self.scroll = self.scroll.saturating_add(3),
            _ => {}
        }
        None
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
        assert!(rows.last().unwrap().text.ends_with("Esc quit"));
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

    #[test]
    fn compact_confirmation_keeps_the_question_and_shortcuts_together() {
        let context = (0..60).map(|i| format!("service-{i}")).collect::<Vec<_>>();
        let mut menu = Confirmation::default().menu("Start these services?", &context, true);
        menu.summary("Preset: custom");
        for (width, height) in [(39, 12), (59, 20), (79, 24), (119, 40)] {
            let rows = menu.layout(width, height, 0);
            assert_eq!(rows.len(), height);
            assert_eq!(rows[0].text, "Start these services?");
            assert!(rows.iter().any(|r| r.text == "No"));
            for key in ["PgUp/PgDn", "Esc back", "Ctrl+C quit"] {
                assert!(rows.iter().any(|r| r.text.contains(key)));
            }
            let top = menu.layout(width, height, -100);
            assert!(top.iter().any(|r| r.text == "service-0"));
        }
    }

    #[test]
    fn ascii_markers_retain_color_and_scroll_clamps_without_drift() {
        for (unicode, ascii) in [
            ("◆  ", "?  "),
            ("   ● ", "   > "),
            ("   › ", "   > "),
            ("✓  ", "[ok] "),
            ("✖  ", "[x] "),
            ("   ⚠ ", " [!] "),
        ] {
            let u = Row {
                prefix: unicode,
                text: String::new(),
                tone: Tone::Normal,
            };
            let a = Row {
                prefix: ascii,
                text: String::new(),
                tone: Tone::Normal,
            };
            assert_eq!(a.marker(), u.marker(), "{unicode:?} vs {ascii:?}");
            assert_ne!(a.marker(), Color::Reset, "{ascii:?}");
        }

        let mut menu = Menu::new("Long list");
        for i in 0..40 {
            menu.option(&format!("item-{i}"), i == 0);
        }
        // Pressing PageUp repeatedly at the top clamps back to 0 so the next PageDown moves immediately.
        assert_eq!(menu.clamp_scroll(60, 12, -3), 0);
        assert_eq!(menu.clamp_scroll(60, 12, -100), 0);
        let max_scroll = menu.clamp_scroll(60, 12, 1000);
        assert!(max_scroll > 0);
        assert_eq!(menu.clamp_scroll(60, 12, max_scroll + 30), max_scroll);
        assert!(menu.clamp_scroll(60, 12, max_scroll - 3) < max_scroll);
    }

    #[test]
    fn navigation_distinguishes_back_quit_and_text() {
        let esc = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
        assert_eq!(exit(esc, true), Some(Exit::Back));
        assert_eq!(exit(esc, false), Some(Exit::Quit));
        for nested in [true, false] {
            assert_eq!(
                exit(
                    KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL),
                    nested
                ),
                Some(Exit::Quit)
            );
            assert_eq!(
                exit(
                    KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE),
                    nested
                ),
                None
            );
        }
    }
}
