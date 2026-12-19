//! Shared terminal editor for `start -i` and the workspace Start action.
use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::{
    Frame, Terminal,
    backend::CrosstermBackend,
    layout::{Constraint, Layout, Rect},
    style::{Color, Style},
    widgets::{Block, Borders, Clear, List, ListItem, ListState, Paragraph, Wrap},
};
use runtree_core::{
    composition::{Composition, Request, catalog},
    config::save_personal_preset,
};
use runtree_protocol::{ExitCode, RuntreeConfig, RuntreeError, RuntreeResult, Selections};
use std::{
    cell::Cell,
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
    detail_offset: Cell<u16>,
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
            detail_offset: Cell::new(0),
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
        let bindings = cat.bindings(active_choices);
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
            Err(err) if err.code == "INCOMPLETE_SELECTION" => {
                if err
                    .details
                    .as_ref()
                    .is_some_and(|d| d.get("missingContexts").is_some())
                {
                    err.message.clone()
                } else {
                    let mut summary =
                        "Missing required services: choose the highlighted rows.".to_owned();
                    if let Some(conflict) = active_conflicts.first() {
                        summary.push_str(&format!("\nIncompatible: {}", conflict.describe()));
                    }
                    summary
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
        for (id, binding) in &bindings {
            self.relationships[0].push_str(&format!(
                "\nContext {id}: {} (from {})",
                binding.name,
                binding.bound_by.join(", ")
            ));
        }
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
                    for (context, record) in &env.bind {
                        if let Some(record) = record {
                            relationships.push(format!("Binds {context}: {record}"));
                        }
                    }
                    let partial;
                    let service = match &result {
                        Ok(plan) => &plan.services[id],
                        Err(_) => {
                            partial = cat.service_plan(id, name, env);
                            &partial
                        }
                    };
                    for context in service
                        .context_reads
                        .keys()
                        .filter_map(|r| r.split('.').nth(1))
                        .collect::<BTreeSet<_>>()
                    {
                        if let Some(binding) = bindings.get(context) {
                            relationships.push(format!(
                                "Reads {context}: {} (from {})",
                                binding.name,
                                binding.bound_by.join(", ")
                            ));
                        } else {
                            relationships.push(format!("Needs context: {context}"));
                        }
                    }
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
                    if service.reuse_external_declared {
                        relationships.push("External reuse declared".into());
                    }
                    let protected = if cat.protected(env) {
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
                    let provider = if service.ownership == "shared" {
                        format!("shared ({:?})", service.scope).to_lowercase()
                    } else {
                        service.ownership.into()
                    };
                    format!("{name} · {provider}{protected}{conflict_tag}")
                }
            };
            let option_compat = cat.service_option_compatibility(active_choices, id);
            if !option_compat.is_empty() {
                let compat_names: Vec<_> = option_compat
                    .iter()
                    .filter(|opt| opt.conflicts.is_empty())
                    .map(|opt| opt.label())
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
                            opt.label(),
                            peers.into_iter().collect::<Vec<_>>().join(", ")
                        )
                    })
                    .collect();
                let compat_line = if incompat_parts.is_empty() {
                    format!("Options: {}", compat_names.join(", "))
                } else if compat_names.is_empty() {
                    format!(
                        "No compatible choice · Incompatible: {}",
                        incompat_parts.join(", ")
                    )
                } else {
                    format!(
                        "Compatible: {} · Incompatible: {}",
                        compat_names.join(", "),
                        incompat_parts.join(", ")
                    )
                };
                relationships.insert(0, compat_line);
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
            KeyCode::PageUp => self
                .detail_offset
                .set(self.detail_offset.get().saturating_sub(2)),
            KeyCode::PageDown => self
                .detail_offset
                .set(self.detail_offset.get().saturating_add(2)),
            _ => self.detail_offset.set(0),
        }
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
        let paragraph = Paragraph::new(detail.as_str())
            .style(Style::default().fg(Color::Cyan))
            .wrap(Wrap { trim: true });
        let limit = paragraph
            .line_count(relationships.width)
            .saturating_sub(relationships.height as usize)
            .min(u16::MAX as usize) as u16;
        self.detail_offset.set(self.detail_offset.get().min(limit));
        frame.render_widget(
            paragraph.scroll((self.detail_offset.get(), 0)),
            relationships,
        );
        frame.render_widget(
            Paragraph::new(self.preview.as_str()).wrap(Wrap { trim: true }),
            preview,
        );
        let hint = if let Some(name) = &self.save_name {
            format!("Save personal preset: {name}▏")
        } else if self.message.is_empty() {
            let scroll = if limit > 0 && detail_height > 0 {
                " · PgUp/PgDn details"
            } else {
                ""
            };
            format!("↑↓ move · ←→ change · s save · Enter continue · Esc cancel{scroll}")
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
                | "CONTEXT_PROPERTY_UNAVAILABLE"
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
    fn contexts_are_read_only_and_conflicts_can_be_repaired() {
        let mut cfg = runtree_core::scaffolder::starter_config("sample");
        let mut small = cfg.services["app"].environments["local"].clone();
        small.bind.insert("size".into(), Some("small".into()));
        let mut large = small.clone();
        large.bind.insert("size".into(), Some("large".into()));
        large.confirm = true;
        cfg.contexts.insert(
            "size".into(),
            ["small", "large"]
                .into_iter()
                .map(|name| {
                    (
                        name.into(),
                        runtree_protocol::ContextRecord {
                            confirm: false,
                            values: Default::default(),
                        },
                    )
                })
                .collect(),
        );
        cfg.services
            .get_mut("app")
            .unwrap()
            .environments
            .get_mut("local")
            .unwrap()
            .env
            .insert("SIZE".into(), "{{ contexts.size.name }}".into());
        cfg.services.insert(
            "device".into(),
            runtree_protocol::ServiceConfig {
                environments: [("a".into(), small), ("b".into(), large.clone())].into(),
            },
        );
        cfg.services.insert(
            "template".into(),
            runtree_protocol::ServiceConfig {
                environments: [("big".into(), large)].into(),
            },
        );
        let mut editor = Composer::new(&cfg, "main", Request::explicit(["app=local"]).unwrap());
        assert_eq!(editor.rows.len(), 4);
        assert!(editor.preview.contains("Missing context bindings"));
        let press = |editor: &mut Composer, key| {
            editor.handle(KeyEvent::new(key, KeyModifiers::NONE), &cfg, Path::new("."))
        };
        for key in [
            KeyCode::Down,
            KeyCode::Down,
            KeyCode::Right,
            KeyCode::Down,
            KeyCode::Right,
        ] {
            press(&mut editor, key);
        }
        assert_eq!(editor.row_states[2], RowState::Conflict);
        assert_eq!(editor.row_states[3], RowState::Conflict);
        assert!(matches!(press(&mut editor, KeyCode::Enter), Action::Edit));
        press(&mut editor, KeyCode::Up);
        press(&mut editor, KeyCode::Right);
        assert!(
            editor.relationships[0].contains("Context size: large (from device=b, template=big)")
        );
        let Action::Start(plan) = press(&mut editor, KeyCode::Enter) else {
            panic!("expected a valid composition")
        };
        assert_eq!(plan.key(), "app=local,device=b,template=big");
        assert_eq!(plan.protected, ["device=b", "template=big"]);
    }

    #[test]
    fn editing_a_preset_keeps_other_choices_and_requires_explicit_repair() {
        let root = Path::new(".");
        let mut config = runtree_core::scaffolder::starter_config("example");
        config
            .presets
            .insert("demo".into(), [("app".into(), "local".into())].into());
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
        assert_eq!(
            editor.relationships[1],
            "Options: local, test (protected) (requires db) · Waits for: db · Reads from: db"
        );
        press(&mut editor, KeyCode::PageDown);
        assert_eq!(editor.detail_offset.get(), 2);
        assert!(editor.relationships[0].is_empty());
        assert!(matches!(press(&mut editor, KeyCode::Enter), Action::Edit));
        press(&mut editor, KeyCode::Char('s'));
        assert!(editor.save_name.is_none());
        press(&mut editor, KeyCode::Down);
        press(&mut editor, KeyCode::Right);
        assert_eq!(editor.relationships[0], "Startup order: db → app");
        assert_eq!(editor.detail_offset.get(), 0);
        assert_eq!(
            editor.relationships[1],
            "Options: local, test (protected) · Waits for: db · Reads from: db"
        );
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
        assert!(editor.relationships[3].contains("Compatible: local (requires db), staging"));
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
        assert!(editor2.relationships[1].contains("local (requires db)"));
        assert!(matches!(
            press(&mut editor2, KeyCode::Char('s')),
            Action::Edit
        ));
        assert!(editor2.save_name.is_none());
        assert!(matches!(press(&mut editor2, KeyCode::Enter), Action::Edit));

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

    #[test]
    fn context_confirm_marks_bound_rows_protected() {
        let mut cfg = runtree_core::scaffolder::starter_config("sample");
        cfg.contexts.insert(
            "tier".into(),
            [
                (
                    "staging".into(),
                    runtree_protocol::ContextRecord {
                        confirm: false,
                        values: Default::default(),
                    },
                ),
                (
                    "production".into(),
                    runtree_protocol::ContextRecord {
                        confirm: true,
                        values: Default::default(),
                    },
                ),
            ]
            .into(),
        );
        let mut prod = cfg.services["app"].environments["local"].clone();
        prod.bind.insert("tier".into(), Some("production".into()));
        let mut staging = cfg.services["app"].environments["local"].clone();
        staging.bind.insert("tier".into(), Some("staging".into()));
        cfg.services.insert(
            "api".into(),
            runtree_protocol::ServiceConfig {
                environments: [("staging".into(), staging), ("production".into(), prod)].into(),
            },
        );
        let editor = Composer::new(
            &cfg,
            "main",
            Request::explicit(["api=production"]).unwrap(),
        );
        // Row 1 is api (alphabetically before app)
        assert!(editor.rows[1].contains("protected"));
        assert!(editor.relationships[1].contains("production (protected)"));
        assert!(!editor.relationships[1].contains("staging (protected)"));
    }
}
