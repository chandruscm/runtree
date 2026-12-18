//! Shared terminal editor for `start -i` and the workspace Start action.
use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::{
    Frame, Terminal,
    backend::CrosstermBackend,
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, List, ListItem, ListState, Paragraph, Wrap},
};
use runtree_core::{
    composition::{Composition, Request, catalog},
    config::save_personal_preset,
};
use runtree_protocol::{ExitCode, RuntreeConfig, RuntreeError, RuntreeResult, Selections};
use std::{
    collections::BTreeSet,
    io::{self, IsTerminal},
    path::Path,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RowState {
    Normal,
    Missing,
    Conflict,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Composer {
    pub worktree: String,
    request: Request,
    cursor: usize,
    rows: Vec<String>,
    row_states: Vec<RowState>,
    relationships: Vec<String>,
    preview: String,
    message: String,
    save_name: Option<String>,
}

pub enum Action {
    Edit,
    Cancel,
    Start(Composition),
}

fn cycle(options: &[String], current: Option<&String>, forward: bool) -> Option<String> {
    let index = current
        .and_then(|v| options.iter().position(|o| o == v))
        .map_or(0, |i| i + 1);
    let next = if forward {
        index + 1
    } else {
        index + options.len()
    } % (options.len() + 1);
    next.checked_sub(1).map(|i| options[i].clone())
}

impl Composer {
    pub fn new(config: &RuntreeConfig, worktree: &str, request: Request) -> Self {
        let mut editor = Self {
            worktree: worktree.into(),
            request,
            cursor: 0,
            rows: vec![],
            row_states: vec![],
            relationships: vec![],
            preview: String::new(),
            message: String::new(),
            save_name: None,
        };
        editor.update(config);
        editor
    }

    fn plan(&self, config: &RuntreeConfig) -> RuntreeResult<Composition> {
        catalog(config).compose(&self.request)
    }

    fn update(&mut self, config: &RuntreeConfig) {
        let cat = catalog(config);
        let result = self.plan(config);
        let (label, choices) = match &self.request {
            Request::Preset(name) => (name.as_str(), config.presets.get(name)),
            Request::Explicit(map) => ("Custom", Some(map)),
        };
        let empty = Selections::new();
        let active_choices = choices.unwrap_or(&empty);
        let active_conflicts = cat.compatibility_conflicts(active_choices);
        let conflicting_services: BTreeSet<&str> = active_conflicts
            .iter()
            .flat_map(|c| [c.service.as_str(), c.target_service.as_str()])
            .collect();
        self.preview = match &result {
            Ok(plan) => {
                format!(
                    "runtree start -w {} {}",
                    self.worktree,
                    plan.key().replace(',', " ")
                )
            }
            Err(err) if err.code == "INCOMPATIBLE_SELECTION" => {
                let first_conflict = active_conflicts
                    .first()
                    .map(|c| c.describe())
                    .unwrap_or_else(|| err.message.clone());
                let extra = active_conflicts.len().saturating_sub(1);
                let conflict_line = if extra > 0 {
                    format!("Incompatible: {first_conflict} (+{extra} more)")
                } else {
                    format!("Incompatible: {first_conflict}")
                };
                let suggestions: Vec<&str> = err
                    .details
                    .as_ref()
                    .and_then(|d| d.get("suggestions")?.as_array())
                    .map(|arr| arr.iter().filter_map(|v| v.as_str()).collect())
                    .unwrap_or_default();
                if suggestions.is_empty() {
                    conflict_line
                } else {
                    format!("{conflict_line}\nTry: {}", suggestions.join(", "))
                }
            }
            Err(err) => err.message.clone(),
        };
        self.rows = vec![format!("Preset: {label}")];
        self.row_states = vec![RowState::Normal];
        self.relationships = vec![result.as_ref().map_or_else(
            |_| String::new(),
            |plan| format!("Startup order: {}", plan.startup_order.join(" → ")),
        )];
        let missing = result
            .as_ref()
            .err()
            .and_then(|e| e.details.as_ref()?.get("missing")?.as_object());
        for (id, service) in &config.services {
            let mut relationships = vec![];
            let has_conflict = conflicting_services.contains(id.as_str());
            let mut row_state = RowState::Normal;
            let label = match choices
                .and_then(|map| map.get(id))
                .and_then(|name| service.environments.get(name).map(|env| (name, env)))
            {
                None => match missing.and_then(|m| m.get(id)?.get("requiredBy")?.as_array()) {
                    Some(required) => {
                        row_state = RowState::Missing;
                        format!(
                            "—  Required by {}",
                            required
                                .iter()
                                .filter_map(|s| s.as_str())
                                .collect::<Vec<_>>()
                                .join(", ")
                        )
                    }
                    None => "—".into(),
                },
                Some((name, env)) => {
                    let partial;
                    let service = match &result {
                        Ok(plan) => &plan.services[id],
                        Err(_) => {
                            partial = cat.service_plan(env);
                            &partial
                        }
                    };
                    for (label, ids) in [
                        ("Waits for", &service.waits_for),
                        ("Reads from", &service.reads_from),
                        ("Tasks require", &service.task_requires),
                    ] {
                        if !ids.is_empty() {
                            let names = ids
                                .iter()
                                .map(String::as_str)
                                .collect::<Vec<_>>()
                                .join(", ");
                            relationships.push(format!("{label}: {names}"));
                        }
                    }
                    if !env.prepare.is_empty() {
                        relationships.push(format!("Prepare: {}", env.prepare.join(", ")));
                    }
                    let protected = if env.confirm
                        || env
                            .prepare
                            .iter()
                            .chain(&env.before_start)
                            .chain(&env.after_ready)
                            .any(|k| config.tasks.get(k).is_some_and(|t| t.confirm == Some(true)))
                    {
                        " · protected"
                    } else {
                        ""
                    };
                    let conflict_tag = if has_conflict {
                        row_state = RowState::Conflict;
                        " · incompatible"
                    } else {
                        ""
                    };
                    format!("{name} · {}{protected}{conflict_tag}", service.ownership)
                }
            };
            let option_compat = cat.service_option_compatibility(active_choices, id);
            if option_compat.iter().any(|opt| !opt.conflicts.is_empty()) {
                let compat_names: Vec<&str> = option_compat
                    .iter()
                    .filter(|opt| opt.conflicts.is_empty())
                    .map(|opt| opt.environment.as_str())
                    .collect();
                let incompat_parts: Vec<String> = option_compat
                    .iter()
                    .filter(|opt| !opt.conflicts.is_empty())
                    .map(|opt| {
                        let peers: BTreeSet<String> = opt
                            .conflicts
                            .iter()
                            .map(|c| {
                                if c.service == *id {
                                    format!("{}={}", c.target_service, c.target_environment)
                                } else {
                                    format!("{}={}", c.service, c.environment)
                                }
                            })
                            .collect();
                        format!(
                            "{} ({})",
                            opt.environment,
                            peers.into_iter().collect::<Vec<_>>().join(", ")
                        )
                    })
                    .collect();
                let compat_line = if compat_names.is_empty() {
                    format!("Incompatible: {}", incompat_parts.join(", "))
                } else {
                    format!(
                        "Compatible: {} · Incompatible: {}",
                        compat_names.join(", "),
                        incompat_parts.join(", ")
                    )
                };
                relationships.push(compat_line);
            }
            self.rows.push(format!("{id}: {label}"));
            self.row_states.push(row_state);
            self.relationships.push(relationships.join(" · "));
        }
    }

    pub fn handle(&mut self, key: KeyEvent, config: &RuntreeConfig, root: &Path) -> Action {
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            return Action::Cancel;
        }
        if let Some(name) = self.save_name.as_mut() {
            match key.code {
                KeyCode::Esc => self.save_name = None,
                KeyCode::Char(c) => name.push(c),
                KeyCode::Backspace => {
                    name.pop();
                }
                KeyCode::Enter => {
                    let name = self.save_name.take().unwrap();
                    self.message = match self
                        .plan(config)
                        .and_then(|p| save_personal_preset(root, config, &name, &p))
                    {
                        Ok(()) => format!("Saved: runtree start -p {name}"),
                        Err(e) => e.message,
                    };
                }
                _ => {}
            }
            return Action::Edit;
        }
        self.message.clear();
        self.cursor = self.cursor.min(config.services.len());
        match key.code {
            KeyCode::Esc => return Action::Cancel,
            KeyCode::Char('s') => match self.plan(config) {
                Ok(_) => self.save_name = Some(String::new()),
                Err(e) => self.message = e.message,
            },
            KeyCode::Up | KeyCode::Char('k') => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => {
                self.cursor = (self.cursor + 1).min(config.services.len())
            }
            KeyCode::Left | KeyCode::Right | KeyCode::Char(' ') => {
                let forward = key.code != KeyCode::Left;
                if self.cursor == 0 {
                    let names: Vec<_> = config.presets.keys().cloned().collect();
                    let current = match &self.request {
                        Request::Preset(name) => Some(name),
                        Request::Explicit(_) => None,
                    };
                    self.request = match cycle(&names, current, forward) {
                        Some(name) => Request::Preset(name),
                        None => Request::Explicit(Selections::new()),
                    };
                } else {
                    let (id, service) = config.services.iter().nth(self.cursor - 1).unwrap();
                    // The first edit detaches a complete copy of the preset.
                    let mut choices = match &self.request {
                        Request::Preset(name) => {
                            config.presets.get(name).cloned().unwrap_or_default()
                        }
                        Request::Explicit(map) => map.clone(),
                    };
                    let names: Vec<_> = service.environments.keys().cloned().collect();
                    match cycle(&names, choices.get(id), forward) {
                        Some(name) => choices.insert(id.clone(), name),
                        None => choices.remove(id),
                    };
                    self.request = Request::Explicit(choices);
                }
                self.update(config);
            }
            KeyCode::Enter => match self.plan(config) {
                Ok(plan) => return Action::Start(plan),
                Err(e) => self.message = e.message,
            },
            _ => {}
        }
        Action::Edit
    }

    pub(crate) fn row_count(&self) -> usize {
        self.rows.len()
    }

    pub(crate) fn push_save_text(&mut self, text: &str) {
        if let Some(name) = self.save_name.as_mut() {
            for ch in text.chars() {
                if ch != '\r' && ch != '\n' && !ch.is_control() {
                    name.push(ch);
                }
            }
        }
    }

    pub(crate) fn draw_in_body(&self, frame: &mut Frame<'_>, body: Rect, footer: Rect) {
        if body.width < 8 || body.height < 2 {
            return;
        }
        let dim = Style::default().fg(Color::Reset).add_modifier(Modifier::DIM);
        let primary = Style::default().fg(Color::Reset).add_modifier(Modifier::BOLD);
        let sel = Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::REVERSED | Modifier::BOLD);

        let detail = self
            .relationships
            .get(self.cursor)
            .map(String::as_str)
            .unwrap_or("");
        let rel_h = if detail.is_empty() || body.height < 8 {
            0
        } else if body.height >= 12 {
            3
        } else {
            2
        };
        let preview_h = if body.height < 6 { 1 } else { 3 };
        let [list_area, rel_area, preview_area] = Layout::vertical([
            Constraint::Min(2),
            Constraint::Length(rel_h),
            Constraint::Length(preview_h),
        ])
        .areas(body);

        let list_h = list_area.height as usize;
        let clamped = self.cursor.min(self.rows.len().saturating_sub(1));
        let start_y = if list_h > self.rows.len() + 1 {
            list_area.y + 1
        } else {
            list_area.y
        };
        let usable = list_area
            .y
            .saturating_add(list_area.height)
            .saturating_sub(start_y) as usize;
        let scroll_top = if usable > 0 && clamped >= usable {
            clamped + 1 - usable
        } else {
            0
        };

        let inner_w = list_area.width as usize;
        let content_w = inner_w.saturating_sub(4);
        for (vis_i, (orig_i, row)) in self
            .rows
            .iter()
            .enumerate()
            .skip(scroll_top)
            .take(usable)
            .enumerate()
        {
            let y = start_y + vis_i as u16;
            let row_rect = Rect::new(list_area.x, y, list_area.width, 1);
            let is_sel = orig_i == clamped;
            let trimmed: String = if row.chars().count() <= content_w {
                row.clone()
            } else if content_w <= 1 {
                "…".into()
            } else {
                let mut s: String = row.chars().take(content_w - 1).collect();
                s.push('…');
                s
            };
            let pad = content_w.saturating_sub(trimmed.chars().count());
            let row_state = self
                .row_states
                .get(orig_i)
                .copied()
                .unwrap_or(RowState::Normal);
            let line = if is_sel {
                Line::from(vec![
                    Span::styled("  ", sel),
                    Span::styled(trimmed, sel),
                    Span::styled(" ".repeat(pad), sel),
                    Span::styled("  ", sel),
                ])
            } else {
                let row_style = match row_state {
                    RowState::Conflict => Style::default().fg(Color::Red),
                    RowState::Missing => Style::default().fg(Color::Yellow),
                    RowState::Normal if orig_i == 0 => primary,
                    RowState::Normal => Style::default().fg(Color::Reset),
                };
                Line::from(vec![Span::raw("  "), Span::styled(trimmed, row_style)])
            };
            frame.render_widget(Paragraph::new(line), row_rect);
        }

        if rel_area.height > 0 && !detail.is_empty() {
            let padded = Rect::new(
                rel_area.x.saturating_add(2),
                rel_area.y,
                rel_area.width.saturating_sub(4),
                rel_area.height,
            );
            frame.render_widget(
                Paragraph::new(detail)
                    .style(Style::default().fg(Color::Cyan))
                    .wrap(Wrap { trim: true }),
                padded,
            );
        }

        if preview_area.height > 0 {
            let padded = Rect::new(
                preview_area.x.saturating_add(2),
                preview_area.y,
                preview_area.width.saturating_sub(4),
                preview_area.height,
            );
            let preview_style = if self.preview.starts_with("runtree start ") {
                dim
            } else if self.preview.starts_with("Incompatible:") {
                Style::default().fg(Color::Red)
            } else {
                Style::default().fg(Color::Yellow)
            };
            frame.render_widget(
                Paragraph::new(self.preview.as_str())
                    .style(preview_style)
                    .wrap(Wrap { trim: true }),
                padded,
            );
        }

        if footer.height > 0 && footer.width >= 8 {
            let footer_line = if let Some(name) = &self.save_name {
                Line::from(vec![
                    Span::raw("  "),
                    Span::styled("Save preset: ", Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD)),
                    Span::styled(name.clone(), primary),
                    Span::styled(" ", Style::default().add_modifier(Modifier::REVERSED)),
                    Span::styled("   Enter save · Esc cancel", dim),
                ])
            } else if !self.message.is_empty() {
                let msg_style = if self.message.starts_with("Saved:") {
                    Style::default().fg(Color::Green).add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(Color::Yellow)
                };
                Line::from(vec![Span::raw("  "), Span::styled(self.message.clone(), msg_style)])
            } else {
                Line::from(vec![
                    Span::raw("  "),
                    Span::styled("↑↓", primary),
                    Span::styled(" move   ", dim),
                    Span::styled("←→", primary),
                    Span::styled(" change   ", dim),
                    Span::styled("s", primary),
                    Span::styled(" save   ", dim),
                    Span::styled("Enter", primary),
                    Span::styled(" start   ", dim),
                    Span::styled("Esc", primary),
                    Span::styled(" cancel", dim),
                ])
            };
            frame.render_widget(Paragraph::new(footer_line), footer);
        }
    }

    pub fn draw(&self, frame: &mut Frame<'_>, area: Rect) {
        frame.render_widget(Clear, area);
        let block = Block::default()
            .borders(Borders::ALL)
            .title(format!(" Start · {} ", self.worktree));
        let inner = block.inner(area);
        frame.render_widget(block, area);
        let detail = &self.relationships[self.cursor];
        let detail_height = if detail.is_empty() || inner.height < 9 {
            0
        } else if inner.height >= 12 {
            3
        } else {
            2
        };
        let [list, relationships, preview, help] = Layout::vertical([
            Constraint::Min(2),
            Constraint::Length(detail_height),
            Constraint::Length(3),
            Constraint::Length(2),
        ])
        .areas(inner);
        let list_items: Vec<ListItem<'_>> = self
            .rows
            .iter()
            .zip(&self.row_states)
            .map(|(row, state)| {
                let style = match state {
                    RowState::Conflict => Style::default().fg(Color::Red),
                    RowState::Missing => Style::default().fg(Color::Yellow),
                    RowState::Normal => Style::default(),
                };
                ListItem::new(row.as_str()).style(style)
            })
            .collect();
        let items = List::new(list_items)
            .highlight_symbol("▸ ")
            .highlight_style(Style::default().fg(Color::Black).bg(Color::Cyan));
        frame.render_stateful_widget(
            items,
            list,
            &mut ListState::default().with_selected(Some(self.cursor)),
        );
        frame.render_widget(
            Paragraph::new(detail.as_str())
                .style(Style::default().fg(Color::Cyan))
                .wrap(Wrap { trim: true }),
            relationships,
        );
        frame.render_widget(
            Paragraph::new(self.preview.as_str()).wrap(Wrap { trim: true }),
            preview,
        );
        let hint = if let Some(name) = &self.save_name {
            format!("Save personal preset: {name}▏")
        } else if self.message.is_empty() {
            "↑↓ move · ←→ change · s save · Enter continue · Esc cancel".into()
        } else {
            self.message.clone()
        };
        frame.render_widget(
            Paragraph::new(hint)
                .wrap(Wrap { trim: true })
                .style(Style::default().fg(Color::Yellow)),
            help,
        );
    }
}

pub fn interactive(
    config: &RuntreeConfig,
    root: &Path,
    worktree: &str,
    request: Request,
) -> RuntreeResult<Option<Composition>> {
    // Missing or incompatible choices are editable. Unknown names have no corresponding row.
    if let Err(e) = catalog(config).compose(&request)
        && !matches!(
            e.code.as_str(),
            "SELECTION_REQUIRED"
                | "INCOMPLETE_SELECTION"
                | "INCOMPATIBLE_SELECTION"
                | "CYCLIC_DEPENDENCY"
        )
    {
        return Err(e);
    }
    if !io::stdin().is_terminal() || !io::stderr().is_terminal() {
        return Err(RuntreeError::new(
            "TTY_REQUIRED",
            "Interactive selection requires a terminal",
            ExitCode::InvalidArgs,
        )
        .with_hint("Use `runtree start -p <preset>` or `runtree start service=environment`."));
    }
    use crossterm::terminal::{
        EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
    };
    struct Guard;
    impl Drop for Guard {
        fn drop(&mut self) {
            let _ = disable_raw_mode();
            let _ =
                crossterm::execute!(io::stderr(), crossterm::cursor::Show, LeaveAlternateScreen);
        }
    }
    let run = || -> io::Result<_> {
        enable_raw_mode()?;
        let _guard = Guard;
        crossterm::execute!(io::stderr(), EnterAlternateScreen)?;
        let mut terminal = Terminal::new(CrosstermBackend::new(io::stderr()))?;
        let mut editor = Composer::new(config, worktree, request);
        loop {
            terminal.draw(|f| editor.draw(f, f.area()))?;
            if let Event::Key(key) = crossterm::event::read()?
                && key.kind == KeyEventKind::Press
            {
                match editor.handle(key, config, root) {
                    Action::Cancel => return Ok(None),
                    Action::Edit => {}
                    Action::Start(plan) => return Ok(Some(plan)),
                }
            }
        }
    };
    run().map_err(|e| RuntreeError::new("TERMINAL_ERROR", e.to_string(), ExitCode::GeneralError))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editing_a_preset_keeps_other_choices_and_requires_explicit_repair() {
        let root = Path::new(".");
        let mut config = runtree_core::scaffolder::starter_config("example");
        config.presets.insert("demo".into(), [("app".into(), "local".into())].into());
        config.default_preset = Some("demo".into());
        let mut app = config.services["app"].clone();
        config.services.insert("db".into(), app.clone());
        let mut env = app.environments.remove("local").unwrap();
        env.depends_on.push("db".into());
        env.env
            .insert("TARGET".into(), "{{ services.db.environment }}".into());
        env.confirm = true;
        config
            .services
            .get_mut("app")
            .unwrap()
            .environments
            .insert("test".into(), env);
        let initial = catalog(&config).default_request();
        let mut editor = Composer::new(&config, "main", initial.clone());
        let press = |editor: &mut Composer, key| {
            editor.handle(KeyEvent::new(key, KeyModifiers::NONE), &config, root)
        };
        press(&mut editor, KeyCode::Down);
        press(&mut editor, KeyCode::Right);
        assert!(editor.rows[0].contains("Custom"));
        assert!(editor.rows[2].contains("Required by app=test"));
        assert_eq!(editor.relationships[1], "Waits for: db · Reads from: db");
        assert!(editor.relationships[0].is_empty());
        assert!(matches!(press(&mut editor, KeyCode::Enter), Action::Edit));
        press(&mut editor, KeyCode::Char('s'));
        assert!(editor.save_name.is_none());
        press(&mut editor, KeyCode::Down);
        press(&mut editor, KeyCode::Right);
        assert_eq!(editor.relationships[0], "Startup order: db → app");
        assert_eq!(editor.relationships[1], "Waits for: db · Reads from: db");
        let Action::Start(plan) = press(&mut editor, KeyCode::Enter) else {
            panic!("complete selection did not launch");
        };
        assert_eq!(plan.preset, None);
        assert_eq!(plan.key(), "app=test,db=local");
        assert_eq!(plan.protected, ["app=test"]);
        assert_eq!(
            catalog(&config).compose(&initial).unwrap().key(),
            "app=local"
        );
        assert!(matches!(press(&mut editor, KeyCode::Esc), Action::Cancel));
    }

    #[test]
    fn highlights_incompatible_selections_and_live_option_compatibility() {
        let root = Path::new(".");
        let mut config = runtree_core::scaffolder::starter_config("compat-ui");
        let base_env = config
            .services
            .remove("app")
            .unwrap()
            .environments
            .remove("local")
            .unwrap();
        let make_remote = |url: &str, compat: Vec<(&str, Vec<&str>)>| {
            let mut env = base_env.clone();
            env.command.clear();
            env.url = Some(url.into());
            for (target, allowed) in compat {
                env.compatible_with.insert(
                    target.into(),
                    runtree_protocol::StringOrVec::Multiple(
                        allowed.into_iter().map(String::from).collect(),
                    ),
                );
            }
            env
        };
        let make_local = |cmd: &str, dep: &str| {
            let mut env = base_env.clone();
            env.command = cmd.into();
            env.depends_on.push(dep.into());
            env
        };
        let make_db = |compat: Vec<(&str, Vec<&str>)>| {
            let mut env = base_env.clone();
            env.command.clear();
            env.exports.insert("host".into(), "127.0.0.1".into());
            for (target, allowed) in compat {
                env.compatible_with.insert(
                    target.into(),
                    runtree_protocol::StringOrVec::Multiple(
                        allowed.into_iter().map(String::from).collect(),
                    ),
                );
            }
            env
        };
        config.services.insert(
            "backend".into(),
            runtree_protocol::ServiceConfig {
                environments: [
                    ("local".into(), make_local("./backend", "db")),
                    (
                        "staging".into(),
                        make_remote(
                            "https://b-staging.example.test",
                            vec![("functions", vec!["local", "staging"])],
                        ),
                    ),
                    (
                        "testing".into(),
                        make_remote(
                            "https://b-testing.example.test",
                            vec![("functions", vec!["local", "testing"])],
                        ),
                    ),
                ]
                .into(),
            },
        );
        config.services.insert(
            "db".into(),
            runtree_protocol::ServiceConfig {
                environments: [
                    (
                        "staging".into(),
                        make_db(vec![
                            ("backend", vec!["local", "staging"]),
                            ("functions", vec!["local", "staging"]),
                        ]),
                    ),
                    (
                        "testing".into(),
                        make_db(vec![
                            ("backend", vec!["local", "testing"]),
                            ("functions", vec!["local", "testing"]),
                        ]),
                    ),
                ]
                .into(),
            },
        );
        config.services.insert(
            "functions".into(),
            runtree_protocol::ServiceConfig {
                environments: [
                    ("local".into(), make_local("./functions", "db")),
                    (
                        "staging".into(),
                        make_remote("https://f-staging.example.test", vec![]),
                    ),
                    (
                        "testing".into(),
                        make_remote("https://f-testing.example.test", vec![]),
                    ),
                ]
                .into(),
            },
        );
        config.validate().unwrap();
        let press = |editor: &mut Composer, key| {
            editor.handle(KeyEvent::new(key, KeyModifiers::NONE), &config, root)
        };

        // Start from an incompatible selection: backend=staging, functions=testing
        let initial = Request::explicit(["backend=staging", "functions=testing"]).unwrap();
        let mut editor = Composer::new(&config, "main", initial);
        // Service rows in BTreeMap order: 1=backend, 2=db, 3=functions
        assert_eq!(editor.row_states[1], RowState::Conflict);
        assert_eq!(editor.row_states[3], RowState::Conflict);
        assert!(editor.rows[1].contains("incompatible"));
        assert!(editor.rows[3].contains("incompatible"));
        assert!(editor.relationships[3].contains("Compatible: local, staging"));
        assert!(editor.relationships[3].contains("Incompatible: testing (backend=staging)"));
        assert!(editor.preview.contains("Incompatible:"));
        assert!(editor.preview.contains("Try:"));

        // Enter & save blocked while incompatible
        assert!(matches!(press(&mut editor, KeyCode::Enter), Action::Edit));
        press(&mut editor, KeyCode::Char('s'));
        assert!(editor.save_name.is_none());

        // Switch backend=local + functions=staging (db unselected) and inspect db options
        let partial = Request::explicit(["backend=local", "functions=staging"]).unwrap();
        let mut editor2 = Composer::new(&config, "main", partial);
        assert_eq!(editor2.row_states[2], RowState::Missing);
        assert!(editor2.relationships[2].contains("Compatible: staging"));
        assert!(editor2.relationships[2].contains("Incompatible: testing (functions=staging)"));

        // Move to db (row 2) and pick first option (`staging`)
        press(&mut editor2, KeyCode::Down);
        press(&mut editor2, KeyCode::Down);
        press(&mut editor2, KeyCode::Right);
        assert_eq!(editor2.row_states[2], RowState::Normal);
        let Action::Start(plan) = press(&mut editor2, KeyCode::Enter) else {
            panic!("compatible selection did not start");
        };
        assert_eq!(plan.key(), "backend=local,db=staging,functions=staging");
    }
}
