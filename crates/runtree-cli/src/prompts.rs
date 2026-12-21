use crossterm::cursor::{Hide, MoveToColumn, MoveUp, Show};
use crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers, read};
use crossterm::execute;
use crossterm::style::{Attribute, Color, Print, ResetColor, SetAttribute, SetForegroundColor};
use crossterm::terminal::{Clear, ClearType, disable_raw_mode, enable_raw_mode};
use std::io::{self, Write};

pub struct SelectOption<'a> {
    pub value: &'a str,
    pub label: &'a str,
    pub hint: Option<&'a str>,
}

struct InlinePromptGuard;

impl InlinePromptGuard {
    fn enter() -> io::Result<Self> {
        enable_raw_mode()?;
        let mut out = io::stdout();
        execute!(out, Hide)?;
        Ok(Self)
    }
}

impl Drop for InlinePromptGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let mut out = io::stdout();
        let _ = execute!(out, ResetColor, Show);
    }
}

/// Renders an inline `@clack/prompts`-style interactive single-select menu using `crossterm`.
/// Returns `Ok(Some(value))` on selection or `Ok(None)` when cancelled with `Esc` / `Ctrl+C`.
pub fn select(message: &str, options: &[SelectOption<'_>]) -> io::Result<Option<String>> {
    select_layout(message, options, false)
}

/// Keep setup alternatives visible together, with long hints on their own lines.
pub fn select_setup(message: &str, options: &[SelectOption<'_>]) -> io::Result<Option<String>> {
    select_layout(message, options, true)
}

// Setup labels and hints use single-column characters. Count physical rows
// so redrawing the menu also clears wrapped hints on narrow terminals.
fn prompt_rows() -> impl Fn(usize, &str) -> u16 {
    let columns = crossterm::terminal::size()
        .map(|(cols, _)| cols as usize)
        .ok()
        .filter(|&cols| cols > 0)
        .unwrap_or(80);
    move |prefix, text| (prefix + text.chars().count()).div_ceil(columns) as u16
}

fn select_layout(
    message: &str,
    options: &[SelectOption<'_>],
    detailed: bool,
) -> io::Result<Option<String>> {
    if options.is_empty() {
        return Ok(None);
    }
    let _guard = InlinePromptGuard::enter()?;
    let mut out = io::stdout();
    let mut selected: usize = 0;
    let footer = "  ↑/↓ move · Enter select · Esc cancel";
    let rows = prompt_rows();
    let total_lines = if detailed {
        rows(3, message)
            + rows(0, footer)
            + options
                .iter()
                .map(|opt| rows(4, opt.label) + rows(4, opt.hint.unwrap_or_default()))
                .sum::<u16>()
    } else {
        options.len() as u16 + 2
    };
    let mut first_render = true;

    loop {
        if !first_render {
            execute!(out, MoveUp(total_lines), MoveToColumn(0))?;
        }
        first_render = false;

        // Header
        execute!(
            out,
            Clear(ClearType::CurrentLine),
            SetForegroundColor(Color::Cyan),
            Print("◆  "),
            SetForegroundColor(Color::Reset),
            SetAttribute(Attribute::Bold),
            Print(message),
            SetAttribute(Attribute::Reset),
            Print("\r\n"),
        )?;

        // Option rows
        for (i, opt) in options.iter().enumerate() {
            execute!(out, Clear(ClearType::CurrentLine))?;
            if i == selected {
                execute!(
                    out,
                    SetForegroundColor(Color::Green),
                    Print("  ● "),
                    SetForegroundColor(Color::Reset),
                    SetAttribute(Attribute::Bold),
                    Print(opt.label),
                    SetAttribute(Attribute::Reset),
                )?;
                if !detailed && let Some(hint) = opt.hint {
                    execute!(
                        out,
                        SetForegroundColor(Color::DarkGrey),
                        Print(format!("  ({hint})")),
                        ResetColor,
                    )?;
                }
            } else {
                execute!(
                    out,
                    SetForegroundColor(Color::DarkGrey),
                    Print("  ○ "),
                    Print(opt.label),
                    ResetColor,
                )?;
            }
            execute!(out, Print("\r\n"))?;
            if detailed {
                execute!(
                    out,
                    Clear(ClearType::CurrentLine),
                    SetForegroundColor(Color::DarkGrey),
                    Print("    "),
                    Print(opt.hint.unwrap_or_default()),
                    ResetColor,
                    Print("\r\n")
                )?;
            }
        }

        // Subtle footer hint
        execute!(
            out,
            Clear(ClearType::CurrentLine),
            SetForegroundColor(Color::DarkGrey),
            Print(footer),
            ResetColor,
            Print("\r\n"),
        )?;
        out.flush()?;

        if let Event::Key(key) = read()? {
            if key.kind != KeyEventKind::Press {
                continue;
            }
            if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
                clear_and_collapse(&mut out, total_lines, message, None)?;
                return Ok(None);
            }
            match key.code {
                KeyCode::Up | KeyCode::Char('k') => {
                    selected = if selected == 0 {
                        options.len() - 1
                    } else {
                        selected - 1
                    };
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    selected = (selected + 1) % options.len();
                }
                KeyCode::Enter => {
                    let chosen = &options[selected];
                    clear_and_collapse(&mut out, total_lines, message, Some(chosen.label))?;
                    return Ok(Some(chosen.value.to_string()));
                }
                KeyCode::Esc => {
                    clear_and_collapse(&mut out, total_lines, message, None)?;
                    return Ok(None);
                }
                _ => {}
            }
        }
    }
}

/// Renders an inline `@clack/prompts`-style interactive Yes/No confirmation prompt.
/// Returns `Ok(Some(bool))` on confirmation or `Ok(None)` when cancelled with `Esc` / `Ctrl+C`.
pub fn confirm(message: &str, default_yes: bool) -> io::Result<Option<bool>> {
    let _guard = InlinePromptGuard::enter()?;
    let mut out = io::stdout();
    let mut yes = default_yes;
    let hint = "   (←/→ or y/n · Enter confirm)";
    let rows = prompt_rows();
    let total_lines = rows(3, message) + rows("  ● Yes  /  ○ No".chars().count(), hint);
    let mut first_render = true;

    loop {
        if !first_render {
            execute!(out, MoveUp(total_lines), MoveToColumn(0))?;
        }
        first_render = false;

        execute!(
            out,
            Clear(ClearType::CurrentLine),
            SetForegroundColor(Color::Cyan),
            Print("◆  "),
            SetForegroundColor(Color::Reset),
            SetAttribute(Attribute::Bold),
            Print(message),
            SetAttribute(Attribute::Reset),
            Print("\r\n"),
            Clear(ClearType::CurrentLine),
            Print("  "),
        )?;

        if yes {
            execute!(
                out,
                SetForegroundColor(Color::Green),
                Print("● Yes"),
                ResetColor,
                SetForegroundColor(Color::DarkGrey),
                Print("  /  ○ No"),
                ResetColor,
            )?;
        } else {
            execute!(
                out,
                SetForegroundColor(Color::DarkGrey),
                Print("○ Yes  /  "),
                SetForegroundColor(Color::Green),
                Print("● No"),
                ResetColor,
            )?;
        }
        execute!(
            out,
            SetForegroundColor(Color::DarkGrey),
            Print(hint),
            ResetColor,
            Print("\r\n"),
        )?;
        out.flush()?;

        if let Event::Key(key) = read()? {
            if key.kind != KeyEventKind::Press {
                continue;
            }
            if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
                clear_and_collapse(&mut out, total_lines, message, None)?;
                return Ok(None);
            }
            match key.code {
                KeyCode::Left
                | KeyCode::Right
                | KeyCode::Tab
                | KeyCode::Char('h')
                | KeyCode::Char('l') => {
                    yes = !yes;
                }
                KeyCode::Char('y') | KeyCode::Char('Y') => {
                    clear_and_collapse(&mut out, total_lines, message, Some("Yes"))?;
                    return Ok(Some(true));
                }
                KeyCode::Char('n') | KeyCode::Char('N') => {
                    clear_and_collapse(&mut out, total_lines, message, Some("No"))?;
                    return Ok(Some(false));
                }
                KeyCode::Enter => {
                    let lbl = if yes { "Yes" } else { "No" };
                    clear_and_collapse(&mut out, total_lines, message, Some(lbl))?;
                    return Ok(Some(yes));
                }
                KeyCode::Esc => {
                    clear_and_collapse(&mut out, total_lines, message, None)?;
                    return Ok(None);
                }
                _ => {}
            }
        }
    }
}

fn clear_and_collapse(
    out: &mut io::Stdout,
    lines: u16,
    message: &str,
    chosen: Option<&str>,
) -> io::Result<()> {
    execute!(out, MoveUp(lines), MoveToColumn(0))?;
    for _ in 0..lines {
        execute!(out, Clear(ClearType::CurrentLine), Print("\r\n"))?;
    }
    execute!(out, MoveUp(lines), MoveToColumn(0))?;
    match chosen {
        Some(lbl) => {
            execute!(
                out,
                SetForegroundColor(Color::Green),
                Print("✓  "),
                ResetColor,
                Print(message),
                SetForegroundColor(Color::DarkGrey),
                Print(" › "),
                SetForegroundColor(Color::Cyan),
                Print(lbl),
                ResetColor,
                Print("\r\n"),
            )?;
        }
        None => {
            execute!(
                out,
                SetForegroundColor(Color::Yellow),
                Print("✖  "),
                ResetColor,
                Print(message),
                SetForegroundColor(Color::DarkGrey),
                Print(" › Cancelled"),
                ResetColor,
                Print("\r\n"),
            )?;
        }
    }
    out.flush()
}
