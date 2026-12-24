use crossterm::event::KeyCode;
use runtree_tui::menu::{self, Confirmation, Exit, Inline, Menu, TERMINAL, navigate};
use std::io;

pub struct SelectOption<'a> {
    pub value: &'a str,
    label: &'a str,
    hint: Option<&'a str>,
    details: Vec<String>,
}

impl<'a> SelectOption<'a> {
    pub fn new(value: &'a str, label: &'a str, hint: impl Into<Option<&'a str>>) -> Self {
        Self {
            value,
            label,
            hint: hint.into(),
            details: vec![],
        }
    }

    pub fn detail(mut self, text: String) -> Self {
        self.details.push(text);
        self
    }
}

pub fn select(message: &str, options: &[SelectOption<'_>]) -> io::Result<Option<String>> {
    select_labeled(message, message, options)
}

pub fn select_labeled(
    summary: &str,
    message: &str,
    options: &[SelectOption<'_>],
) -> io::Result<Option<String>> {
    let mut flow = Flow::default();
    let result = flow.select(summary, message, options, false)?;
    flow.finish()?;
    Ok(result)
}

struct Answer {
    question: String,
    summary: String,
    label: String,
    value: String,
}

/// Re-evaluate the read-only questions after Back. Only reuse the prefix
/// before the previous question; changing an answer discards its descendants.
#[derive(Default)]
pub struct Flow {
    answers: Vec<Answer>,
    position: usize,
    restore: Option<Answer>,
    back: bool,
    terminal: Option<Inline<io::Stdout>>,
}

impl Flow {
    pub fn retry(&mut self) -> bool {
        if !std::mem::take(&mut self.back) {
            return false;
        }
        self.position = 0;
        true
    }

    pub fn finish(mut self) -> io::Result<()> {
        if let Some(terminal) = &mut self.terminal {
            for answer in self.answers {
                terminal.finish(
                    &answer.summary,
                    Some(answer.label.trim_end_matches(" (recommended)")),
                )?;
            }
        }
        Ok(())
    }

    fn previous(&mut self, question: &str, options: &[SelectOption<'_>]) -> Option<String> {
        let answer = self.answers.get(self.position)?;
        if answer.question != question
            || !options
                .iter()
                .any(|o| o.value == answer.value && o.label == answer.label)
        {
            self.answers.truncate(self.position);
            self.restore = None;
            return None;
        }
        self.position += 1;
        Some(answer.value.clone())
    }

    pub fn confirm(
        &mut self,
        message: &str,
        summary: &str,
        context: &[String],
        default_yes: bool,
    ) -> io::Result<Option<bool>> {
        let options = [
            SelectOption::new("yes", "Yes", None),
            SelectOption::new("no", "No", None),
        ];
        let mut state = Confirmation {
            yes: default_yes,
            ..Default::default()
        };
        let question = format!("{message}\n{}", context.join("\n"));
        if let Some(value) = self.previous(&question, &options) {
            return Ok(Some(value == "yes"));
        }
        self.restore = None; // Never restore a previous Yes on a destructive prompt.
        let nested = !self.answers.is_empty();
        let result = self.ask(&question, summary, &options, |terminal, history| {
            loop {
                let mut menu = state.menu(message, context, nested);
                history(&mut menu);
                if TERMINAL.plain {
                    return terminal.numbered(&menu, true, nested);
                }
                let key = terminal.read(&menu, &mut state.scroll)?;
                if let Some(exit) = menu::exit(key, nested) {
                    return Ok(Err(exit));
                }
                if let Some(yes) = state.handle(key) {
                    return Ok(Ok(usize::from(!yes)));
                }
            }
        })?;
        Ok(result.map(|v| v == "yes"))
    }

    fn ask(
        &mut self,
        question: &str,
        summary: &str,
        options: &[SelectOption<'_>],
        read: impl FnOnce(
            &mut Inline<io::Stdout>,
            &dyn Fn(&mut Menu),
        ) -> io::Result<Result<usize, Exit>>,
    ) -> io::Result<Option<String>> {
        if self.terminal.is_none() {
            self.terminal = Some(Inline::enter(io::stdout())?);
        }
        let terminal = self.terminal.as_mut().unwrap();
        let result = read(terminal, &|menu| {
            for answer in self.answers.iter().rev() {
                menu.summary(&format!(
                    "{} {} {}",
                    answer.summary,
                    menu::symbol("›", ">"),
                    answer.label.trim_end_matches(" (recommended)")
                ));
            }
        })?;
        match result {
            Err(Exit::Quit) => {
                terminal.finish(summary, None)?;
                self.answers.clear();
                Ok(None)
            }
            Err(Exit::Back) => {
                self.restore = self.answers.pop();
                self.back = true;
                Ok(None)
            }
            Ok(i) => {
                let chosen = &options[i];
                self.answers.push(Answer {
                    question: question.into(),
                    summary: summary.into(),
                    label: chosen.label.into(),
                    value: chosen.value.into(),
                });
                self.position += 1;
                Ok(Some(chosen.value.into()))
            }
        }
    }

    pub fn select(
        &mut self,
        message: &str,
        summary: &str,
        options: &[SelectOption<'_>],
        detailed: bool,
    ) -> io::Result<Option<String>> {
        if options.is_empty() {
            return Ok(None);
        }
        if let Some(value) = self.previous(message, options) {
            return Ok(Some(value));
        }
        let mut selected = self
            .restore
            .take()
            .filter(|a| a.question == message)
            .and_then(|a| options.iter().position(|o| o.value == a.value))
            .unwrap_or(0);
        let nested = !self.answers.is_empty();
        let mut scroll: i32 = 0;
        self.ask(message, summary, options, |terminal, history| {
            loop {
                let mut menu = Menu::new(message);
                if nested {
                    menu.footer(menu::BACK);
                }
                history(&mut menu);
                for (i, option) in options.iter().enumerate() {
                    if detailed && i > 0 {
                        menu.space();
                    }
                    menu.option(option.label, selected == i);
                    if (detailed || selected == i || TERMINAL.plain)
                        && let Some(hint) = option.hint
                    {
                        menu.hint(hint);
                    }
                    for detail in &option.details {
                        menu.detail(detail);
                    }
                }
                if TERMINAL.plain {
                    return terminal.numbered(&menu, false, nested);
                }
                let key = terminal.read(&menu, &mut scroll)?;
                if let Some(exit) = menu::exit(key, nested) {
                    return Ok(Err(exit));
                }
                if navigate(&mut selected, options.len(), key.code) {
                    scroll = 0;
                } else {
                    match key.code {
                        KeyCode::PageUp => scroll = scroll.saturating_sub(3),
                        KeyCode::PageDown => scroll = scroll.saturating_add(3),
                        KeyCode::Enter => return Ok(Ok(selected)),
                        _ => {}
                    }
                }
            }
        })
    }
}
