use crossterm::event::KeyCode;
use runtree_tui::menu::{Confirmation, Inline, Menu, cancelled, navigate};
use std::io::{self, Write};

pub struct SelectOption<'a> {
    pub value: &'a str,
    label: &'a str,
    hint: Option<&'a str>,
    detail: Option<String>,
}

impl<'a> SelectOption<'a> {
    pub fn new(value: &'a str, label: &'a str, hint: impl Into<Option<&'a str>>) -> Self {
        Self {
            value,
            label,
            hint: hint.into(),
            detail: None,
        }
    }

    pub fn detail(mut self, text: String) -> Self {
        self.detail = Some(text);
        self
    }
}

pub fn select(message: &str, options: &[SelectOption<'_>]) -> io::Result<Option<String>> {
    select_layout(message, message, options, false)
}

pub fn select_setup(
    message: &str,
    summary: &str,
    options: &[SelectOption<'_>],
) -> io::Result<Option<String>> {
    select_layout(message, summary, options, true)
}

fn select_layout(
    message: &str,
    summary: &str,
    options: &[SelectOption<'_>],
    detailed: bool,
) -> io::Result<Option<String>> {
    if options.is_empty() {
        return Ok(None);
    }
    let mut terminal = Inline::enter(io::stdout())?;
    let mut selected = 0;
    let mut scroll: i32 = 0;
    loop {
        let mut menu = Menu::new(message);
        for (i, option) in options.iter().enumerate() {
            if detailed && i > 0 {
                menu.space();
            }
            menu.option(option.label, selected == i);
            if (detailed || selected == i)
                && let Some(hint) = option.hint
            {
                menu.hint(hint);
            }
            if let Some(detail) = &option.detail {
                menu.detail(detail);
            }
        }
        let key = terminal.read(&menu, scroll)?;
        if cancelled(key) || key.code == KeyCode::Esc {
            terminal.finish(summary, None)?;
            return Ok(None);
        }
        if navigate(&mut selected, options.len(), key.code) {
            scroll = 0;
        } else {
            match key.code {
                KeyCode::PageUp => scroll = scroll.saturating_sub(3),
                KeyCode::PageDown => scroll = scroll.saturating_add(3),
                KeyCode::Enter => {
                    let chosen = &options[selected];
                    terminal.finish(
                        summary,
                        Some(chosen.label.trim_end_matches(" (recommended)")),
                    )?;
                    return Ok(Some(chosen.value.into()));
                }
                _ => {}
            }
        }
    }
}

pub fn confirm(
    out: impl Write,
    message: &str,
    summary: &str,
    context: &[String],
    default_yes: bool,
) -> io::Result<Option<bool>> {
    let mut terminal = Inline::enter(out)?;
    let mut state = Confirmation {
        yes: default_yes,
        ..Default::default()
    };
    loop {
        let key = terminal.read(&state.menu(message, context), state.scroll)?;
        if cancelled(key) || key.code == KeyCode::Esc {
            terminal.finish(summary, None)?;
            return Ok(None);
        }
        if let Some(yes) = state.handle(key) {
            terminal.finish(summary, Some(if yes { "Yes" } else { "No" }))?;
            return Ok(Some(yes));
        }
    }
}
