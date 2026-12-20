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
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
    io::{self, IsTerminal},
    path::Path,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RowState {
    Normal,
    Missing,
    Conflict,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ContextBarState {
    Agreed,
    Protected,
    Missing,
    Conflict,
    Unbound,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ContextBarEntry {
    label: String,
    state: ContextBarState,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct OptionChip {
    environment: String,
    label: String,
    selected: bool,
    compatible: bool,
    protected: bool,
    conflict_peers: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Composer {
    pub worktree: String,
    request: Request,
    cursor: usize,
    rows: Vec<String>,
    row_states: Vec<RowState>,
    context_bar: Vec<ContextBarEntry>,
    row_options: Vec<Vec<OptionChip>>,
    row_notes: Vec<Vec<String>>,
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
    SavePreset(String, Composition),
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
            context_bar: vec![],
            row_options: vec![],
            row_notes: vec![],
            relationships: vec![],
            detail_offset: Cell::new(0),
            preview: String::new(),
            message: String::new(),
            save_name: None,
        };
        editor.update(config);
        editor
    }

    pub fn set_message(&mut self, msg: impl Into<String>) {
        self.message = msg.into();
    }

    fn plan(&self, config: &RuntreeConfig) -> RuntreeResult<Composition> {
        catalog(config).compose(&self.request)
    }

    pub fn update(&mut self, config: &RuntreeConfig) {
        self.cursor = self.cursor.min(config.services.len());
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
        let conflicting_contexts: BTreeSet<&str> = active_conflicts
            .iter()
            .filter_map(|c| c.binding.as_ref().map(|b| b.context.as_str()))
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
            |plan| format!("Launch waves: {}", plan.format_launch_waves()),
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
        let missing_contexts = result
            .as_ref()
            .err()
            .and_then(|e| e.details.as_ref()?.get("missingContexts")?.as_object());
        // Compute unbound active contexts directly from selected services so missing contexts
        // and `Can bind <ctx>` highlights remain visible even while peers are missing or conflicting.
        let mut needed_contexts: BTreeSet<String> = BTreeSet::new();
        for (svc_id, env_name) in active_choices {
            if let Some(env_cfg) = config
                .services
                .get(svc_id)
                .and_then(|s| s.environments.get(env_name))
            {
                let svc_plan = cat.service_plan(svc_id, env_name, env_cfg);
                for reference in svc_plan.active_context_reads(active_choices).keys() {
                    if let Some(ctx_id) = reference.split('.').nth(1)
                        && !bindings.contains_key(ctx_id)
                        && !conflicting_contexts.contains(ctx_id)
                    {
                        needed_contexts.insert(ctx_id.to_owned());
                    }
                }
            }
        }
        if let Some(mc) = missing_contexts {
            for ctx_id in mc.keys() {
                if !bindings.contains_key(ctx_id) && !conflicting_contexts.contains(ctx_id.as_str())
                {
                    needed_contexts.insert(ctx_id.clone());
                }
            }
        }
        let mut missing_ctx_candidates: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for ctx_id in &needed_contexts {
            for (svc_id, svc_cfg) in &config.services {
                if active_choices.contains_key(svc_id) {
                    continue;
                }
                let can_bind = svc_cfg.environments.iter().any(|(env_name, env_cfg)| {
                    if env_cfg.bind.get(ctx_id).and_then(Option::as_ref).is_none() {
                        return false;
                    }
                    let mut trial = active_choices.clone();
                    trial.insert(svc_id.clone(), env_name.clone());
                    cat.compatibility_conflicts(&trial)
                        .iter()
                        .all(|c| c.service != *svc_id && c.target_service != *svc_id)
                });
                if can_bind {
                    missing_ctx_candidates
                        .entry(svc_id.clone())
                        .or_default()
                        .insert(ctx_id.clone());
                }
            }
        }
        if let Some(mc) = missing_contexts {
            for (ctx_id, info) in mc {
                if let Some(providers) = info.get("providers").and_then(|v| v.as_array()) {
                    for pair in providers.iter().filter_map(|v| v.as_str()) {
                        if let Some((svc, _)) = pair.split_once('=') {
                            missing_ctx_candidates
                                .entry(svc.to_owned())
                                .or_default()
                                .insert(ctx_id.clone());
                        }
                    }
                }
            }
        }

        self.context_bar.clear();
        for (ctx_id, records) in &config.contexts {
            let ctx_conflicts: Vec<String> = active_conflicts
                .iter()
                .filter_map(|c| {
                    let b = c.binding.as_ref()?;
                    (b.context == *ctx_id).then(|| {
                        format!(
                            "{}={} ({}) ≠ {}={} ({})",
                            c.service,
                            c.environment,
                            b.record,
                            c.target_service,
                            c.target_environment,
                            b.target_record
                        )
                    })
                })
                .collect();
            if !ctx_conflicts.is_empty() {
                let extra = ctx_conflicts.len().saturating_sub(1);
                let label = if extra > 0 {
                    format!("{ctx_id}: conflict ({} +{extra})", ctx_conflicts[0])
                } else {
                    format!("{ctx_id}: conflict ({})", ctx_conflicts[0])
                };
                self.context_bar.push(ContextBarEntry {
                    label,
                    state: ContextBarState::Conflict,
                });
            } else if let Some(binding) = bindings.get(ctx_id) {
                let is_protected = records.get(&binding.name).is_some_and(|rec| rec.confirm);
                let suffix = if is_protected { " [protected]" } else { "" };
                self.context_bar.push(ContextBarEntry {
                    label: format!(
                        "{ctx_id}: {} ({}){suffix}",
                        binding.name,
                        binding.bound_by.join(", ")
                    ),
                    state: if is_protected {
                        ContextBarState::Protected
                    } else {
                        ContextBarState::Agreed
                    },
                });
            } else if needed_contexts.contains(ctx_id) {
                self.context_bar.push(ContextBarEntry {
                    label: format!("{ctx_id}: missing (select provider)"),
                    state: ContextBarState::Missing,
                });
            } else {
                self.context_bar.push(ContextBarEntry {
                    label: format!("{ctx_id}: —"),
                    state: ContextBarState::Unbound,
                });
            }
        }

        self.row_options = vec![vec![]];
        self.row_notes = vec![
            self.relationships[0]
                .lines()
                .filter(|l| !l.is_empty())
                .map(str::to_owned)
                .collect(),
        ];

        for (id, service) in &config.services {
            let mut relationships = vec![];
            let has_conflict = conflicting_services.contains(id.as_str());
            let mut row_state = RowState::Normal;
            let selected_env = choices.and_then(|map| map.get(id)).map(String::as_str);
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
                    None => match missing_ctx_candidates.get(id) {
                        Some(ctxs) if !ctxs.is_empty() => {
                            row_state = RowState::Missing;
                            format!(
                                "—  Can bind {}",
                                ctxs.iter().cloned().collect::<Vec<_>>().join(", ")
                            )
                        }
                        _ => "—".into(),
                    },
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
                        .active_context_reads(active_choices)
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
                        ("Requires", &service.requires),
                        ("Reads from", &service.reads_from),
                        ("Optional", &service.optional_reads),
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
            let notes_only = relationships.clone();
            let mut chips = Vec::with_capacity(option_compat.len());
            if !option_compat.is_empty() {
                for opt in &option_compat {
                    let peers: Vec<String> = opt
                        .conflicts
                        .iter()
                        .map(|c| {
                            if c.service == *id {
                                format!("{}={}", c.target_service, c.target_environment)
                            } else {
                                format!("{}={}", c.service, c.environment)
                            }
                        })
                        .collect::<BTreeSet<_>>()
                        .into_iter()
                        .collect();
                    chips.push(OptionChip {
                        environment: opt.environment.clone(),
                        label: opt.label(),
                        selected: selected_env == Some(opt.environment.as_str()),
                        compatible: opt.conflicts.is_empty(),
                        protected: opt.protected,
                        conflict_peers: peers,
                    });
                }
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
            self.row_options.push(chips);
            self.row_notes.push(notes_only);
            self.relationships.push(relationships.join(" · "));
        }
    }

    pub fn handle(&mut self, key: KeyEvent, config: &RuntreeConfig, _root: &Path) -> Action {
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            return Action::Cancel;
        }
        if let Some(name) = self.save_name.as_mut() {
            match key.code {
                KeyCode::Esc => self.save_name = None,
                KeyCode::Char(c)
                    if !key
                        .modifiers
                        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
                {
                    name.push(c);
                }
                KeyCode::Backspace => {
                    name.pop();
                }
                KeyCode::Enter => {
                    let name = self.save_name.take().unwrap();
                    match self.plan(config) {
                        Ok(plan) => return Action::SavePreset(name, plan),
                        Err(e) => self.message = e.message,
                    }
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
                    if config.presets.is_empty() {
                        return Action::Edit;
                    }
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
            KeyCode::Tab | KeyCode::BackTab => {
                let forward = key.code == KeyCode::Tab;
                if self.cursor == 0 {
                    if config.presets.is_empty() {
                        return Action::Edit;
                    }
                    let names: Vec<_> = config.presets.keys().cloned().collect();
                    let current = match &self.request {
                        Request::Preset(name) => Some(name),
                        Request::Explicit(_) => None,
                    };
                    self.request = match cycle(&names, current, forward) {
                        Some(name) => Request::Preset(name),
                        None => Request::Explicit(Selections::new()),
                    };
                    self.update(config);
                } else {
                    let (id, _) = config.services.iter().nth(self.cursor - 1).unwrap();
                    let mut choices = match &self.request {
                        Request::Preset(name) => {
                            config.presets.get(name).cloned().unwrap_or_default()
                        }
                        Request::Explicit(map) => map.clone(),
                    };
                    let cat = catalog(config);
                    let compat_names: Vec<String> = cat
                        .service_option_compatibility(&choices, id)
                        .into_iter()
                        .filter(|opt| opt.conflicts.is_empty())
                        .map(|opt| opt.environment)
                        .collect();
                    if compat_names.is_empty() {
                        self.message = format!(
                            "No compatible environment for `{id}` — use ←→ to switch and repair peers"
                        );
                    } else {
                        let mut without = choices.clone();
                        without.remove(id);
                        let is_required = match cat.compose(&Request::Explicit(without)) {
                            Err(err) if err.code == "INCOMPLETE_SELECTION" => err
                                .details
                                .as_ref()
                                .and_then(|d| d.get("missing")?.as_object())
                                .is_some_and(|m| m.contains_key(id)),
                            _ => false,
                        };
                        let current = choices.get(id);
                        let next = match current
                            .and_then(|cur| compat_names.iter().position(|n| n == cur))
                        {
                            Some(pos) if is_required => {
                                let idx = if forward {
                                    (pos + 1) % compat_names.len()
                                } else {
                                    (pos + compat_names.len() - 1) % compat_names.len()
                                };
                                Some(compat_names[idx].clone())
                            }
                            Some(_) => cycle(&compat_names, current, forward),
                            None => {
                                if forward {
                                    Some(compat_names[0].clone())
                                } else {
                                    Some(compat_names[compat_names.len() - 1].clone())
                                }
                            }
                        };
                        match next {
                            Some(name) => choices.insert(id.clone(), name),
                            None => choices.remove(id),
                        };
                        self.request = Request::Explicit(choices);
                        self.update(config);
                    }
                }
            }
            KeyCode::Enter => match self.plan(config) {
                Ok(plan) => return Action::Start(plan),
                Err(e) => self.message = e.message,
            },
            _ => {}
        }
        Action::Edit
    }

    fn build_context_bar_line(&self) -> Line<'_> {
        let mut spans = vec![Span::styled(
            "Contexts: ",
            Style::default()
                .fg(Color::DarkGray)
                .add_modifier(Modifier::BOLD),
        )];
        for (idx, entry) in self.context_bar.iter().enumerate() {
            if idx > 0 {
                spans.push(Span::styled(" · ", Style::default().fg(Color::DarkGray)));
            }
            let style = match entry.state {
                ContextBarState::Agreed => Style::default().fg(Color::Green),
                ContextBarState::Protected => Style::default().fg(Color::Yellow),
                ContextBarState::Missing => Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
                ContextBarState::Conflict => {
                    Style::default().fg(Color::Red).add_modifier(Modifier::BOLD)
                }
                ContextBarState::Unbound => Style::default().fg(Color::DarkGray),
            };
            spans.push(Span::styled(entry.label.as_str(), style));
        }
        Line::from(spans)
    }

    fn build_detail_lines(&self) -> Vec<Line<'_>> {
        let mut lines = Vec::new();
        if let Some(chips) = self.row_options.get(self.cursor)
            && !chips.is_empty()
        {
            let mut spans = vec![Span::styled(
                "Options: ",
                Style::default()
                    .fg(Color::DarkGray)
                    .add_modifier(Modifier::BOLD),
            )];
            for (idx, chip) in chips.iter().enumerate() {
                if idx > 0 {
                    spans.push(Span::styled("  ", Style::default()));
                }
                let text = if chip.compatible {
                    if chip.selected {
                        format!("[{}]", chip.label)
                    } else {
                        chip.label.clone()
                    }
                } else {
                    let body = format!("{} ({})", chip.label, chip.conflict_peers.join(", "));
                    if chip.selected {
                        format!("[{body}]")
                    } else {
                        body
                    }
                };
                let mut style = if !chip.compatible {
                    Style::default().fg(Color::Red)
                } else if chip.protected {
                    Style::default().fg(Color::Yellow)
                } else {
                    Style::default().fg(Color::Green)
                };
                if chip.selected {
                    style = style.add_modifier(Modifier::BOLD | Modifier::UNDERLINED);
                }
                spans.push(Span::styled(text, style));
            }
            lines.push(Line::from(spans));
        }
        if let Some(notes) = self.row_notes.get(self.cursor)
            && !notes.is_empty()
        {
            if self.cursor == 0 {
                for note in notes {
                    lines.push(Line::from(Span::styled(
                        note.as_str(),
                        Style::default().fg(Color::Cyan),
                    )));
                }
            } else {
                lines.push(Line::from(Span::styled(
                    notes.join(" · "),
                    Style::default().fg(Color::Cyan),
                )));
            }
        }
        lines
    }

    pub fn draw(&self, frame: &mut Frame<'_>, area: Rect) {
        frame.render_widget(Clear, area);
        let block = Block::default()
            .borders(Borders::ALL)
            .title(format!(" Start · {} ", self.worktree));
        let inner = block.inner(area);
        frame.render_widget(block, area);

        let context_para = (!self.context_bar.is_empty())
            .then(|| Paragraph::new(self.build_context_bar_line()).wrap(Wrap { trim: true }));
        let context_height = match &context_para {
            Some(p) if inner.height >= 10 => p.line_count(inner.width).clamp(1, 2) as u16,
            _ => 0,
        };

        let detail_lines = self.build_detail_lines();
        let detail_para = Paragraph::new(detail_lines.clone()).wrap(Wrap { trim: true });
        let preview_para = Paragraph::new(self.preview.as_str()).wrap(Wrap { trim: true });

        let help_base_hint = if let Some(name) = &self.save_name {
            format!("Save personal preset: {name}▏")
        } else if self.message.is_empty() {
            "↑↓ move · ←→ all · Tab compatible · s save · Enter continue · Esc cancel".into()
        } else {
            self.message.clone()
        };
        let help_height = Paragraph::new(help_base_hint.as_str())
            .wrap(Wrap { trim: true })
            .line_count(inner.width)
            .clamp(1, 2) as u16;

        let min_list_height = (self.rows.len() as u16).min(inner.height / 2).max(2);
        let avail = inner
            .height
            .saturating_sub(context_height + help_height + min_list_height);
        let preview_needed = preview_para.line_count(inner.width).max(1) as u16;
        let detail_needed = if detail_lines.is_empty() {
            0
        } else {
            detail_para.line_count(inner.width).max(1) as u16
        };
        let preview_cap = avail
            .saturating_sub(detail_needed.min(2))
            .max(avail.min(2))
            .min(6);
        let preview_height = preview_needed.min(preview_cap).max(avail.min(1));
        let detail_height = if detail_lines.is_empty() || inner.height < 9 {
            0
        } else {
            detail_needed
                .min(avail.saturating_sub(preview_height))
                .min(8)
        };

        let [ctx_area, list, relationships, preview, help] = Layout::vertical([
            Constraint::Length(context_height),
            Constraint::Min(2),
            Constraint::Length(detail_height),
            Constraint::Length(preview_height),
            Constraint::Length(help_height),
        ])
        .areas(inner);

        if let Some(para) = context_para
            && context_height > 0
        {
            frame.render_widget(para, ctx_area);
        }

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

        let limit = if detail_height > 0 {
            detail_para
                .line_count(relationships.width)
                .saturating_sub(relationships.height as usize)
                .min(u16::MAX as usize) as u16
        } else {
            0
        };
        self.detail_offset.set(self.detail_offset.get().min(limit));
        if detail_height > 0 {
            frame.render_widget(
                detail_para.scroll((self.detail_offset.get(), 0)),
                relationships,
            );
        }

        frame.render_widget(preview_para, preview);
        let hint = if let Some(name) = &self.save_name {
            format!("Save personal preset: {name}▏")
        } else if self.message.is_empty() {
            let scroll = if limit > 0 && detail_height > 0 {
                " · PgUp/PgDn details"
            } else {
                ""
            };
            format!(
                "↑↓ move · ←→ all · Tab compatible · s save · Enter continue · Esc cancel{scroll}"
            )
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
                | "SERVICE_PROPERTY_UNAVAILABLE"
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
                    Action::SavePreset(name, plan) => {
                        let msg = match save_personal_preset(root, config, &name, &plan) {
                            Ok(()) => format!("Saved: runtree start -p {name}"),
                            Err(e) => e.message,
                        };
                        editor.set_message(msg);
                    }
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
        assert_eq!(editor.relationships[0], "Launch waves: db → app");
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
        let editor = Composer::new(&cfg, "main", Request::explicit(["api=production"]).unwrap());
        // Row 1 is api (alphabetically before app)
        assert!(editor.rows[1].contains("protected"));
        assert!(editor.relationships[1].contains("production (protected)"));
        assert!(!editor.relationships[1].contains("staging (protected)"));
        assert_eq!(editor.context_bar.len(), 1);
        assert_eq!(editor.context_bar[0].state, ContextBarState::Protected);
        assert!(editor.context_bar[0].label.contains("production"));
        assert!(editor.context_bar[0].label.contains("[protected]"));
    }

    #[test]
    fn missing_contexts_highlight_candidate_providers_and_update_context_bar() {
        let mut cfg = runtree_core::scaffolder::starter_config("ctx-ui");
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
        let base = cfg.services["app"].environments["local"].clone();
        cfg.services
            .get_mut("app")
            .unwrap()
            .environments
            .get_mut("local")
            .unwrap()
            .env
            .insert("TIER".into(), "{{ contexts.tier.name }}".into());

        let mut api_staging = base.clone();
        api_staging.command.clear();
        api_staging.url = Some("https://staging.example.test".into());
        api_staging
            .bind
            .insert("tier".into(), Some("staging".into()));
        let mut api_prod = base.clone();
        api_prod.command.clear();
        api_prod.url = Some("https://prod.example.test".into());
        api_prod
            .bind
            .insert("tier".into(), Some("production".into()));
        let mut api_local = base.clone();
        api_local.bind.insert("tier".into(), None);
        cfg.services.insert(
            "api".into(),
            runtree_protocol::ServiceConfig {
                environments: [
                    ("staging".into(), api_staging),
                    ("production".into(), api_prod),
                    ("local".into(), api_local),
                ]
                .into(),
            },
        );

        let mut db_staging = base.clone();
        db_staging.command = "tunnel".into();
        db_staging
            .bind
            .insert("tier".into(), Some("staging".into()));
        let mut db_prod = base.clone();
        db_prod.command = "tunnel-prod".into();
        db_prod
            .bind
            .insert("tier".into(), Some("production".into()));
        cfg.services.insert(
            "db".into(),
            runtree_protocol::ServiceConfig {
                environments: [
                    ("staging".into(), db_staging),
                    ("production".into(), db_prod),
                ]
                .into(),
            },
        );
        cfg.validate().unwrap();
        let press = |editor: &mut Composer, key| {
            editor.handle(KeyEvent::new(key, KeyModifiers::NONE), &cfg, Path::new("."))
        };

        // Only app=local is selected -> tier context is missing; api and db can bind tier!
        let mut editor = Composer::new(&cfg, "main", Request::explicit(["app=local"]).unwrap());
        // Row order: 0=Preset, 1=api, 2=app, 3=db
        assert_eq!(editor.context_bar.len(), 1);
        assert_eq!(editor.context_bar[0].state, ContextBarState::Missing);
        assert!(editor.context_bar[0].label.contains("tier: missing"));
        assert_eq!(editor.row_states[1], RowState::Missing);
        assert!(editor.rows[1].contains("—  Can bind tier"));
        assert_eq!(editor.row_states[3], RowState::Missing);
        assert!(editor.rows[3].contains("—  Can bind tier"));

        // Render with TestBackend while cursor is on app (row 2) -> Context bar still visible
        press(&mut editor, KeyCode::Down);
        press(&mut editor, KeyCode::Down);
        let backend = ratatui::backend::TestBackend::new(100, 22);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|f| editor.draw(f, f.area())).unwrap();
        let rendered = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|c| c.symbol())
            .collect::<String>();
        assert!(rendered.contains("Contexts:"));
        assert!(rendered.contains("tier: missing"));
        assert!(rendered.contains("Can bind tier"));

        // Move to db (row 3) and press Tab -> selects first compatible option (production)
        press(&mut editor, KeyCode::Down);
        press(&mut editor, KeyCode::Tab);
        assert_eq!(editor.context_bar[0].state, ContextBarState::Protected);
        assert!(
            editor.context_bar[0]
                .label
                .contains("tier: production (db=production)")
        );
        assert_eq!(editor.row_states[1], RowState::Normal);

        // Move to api (row 1) and verify option chips show staging conflicting with db=production
        press(&mut editor, KeyCode::Up);
        press(&mut editor, KeyCode::Up);
        let staging_chip = editor.row_options[1]
            .iter()
            .find(|c| c.environment == "staging")
            .unwrap();
        assert!(!staging_chip.compatible);
        assert_eq!(
            staging_chip.conflict_peers,
            vec!["db=production".to_string()]
        );
        let prod_chip = editor.row_options[1]
            .iter()
            .find(|c| c.environment == "production")
            .unwrap();
        assert!(prod_chip.compatible);
        assert!(prod_chip.protected);

        // Tab skips staging, cycles compatible options: local -> production
        press(&mut editor, KeyCode::Tab);
        assert!(editor.rows[1].starts_with("api: local"));
        press(&mut editor, KeyCode::Tab);
        assert!(editor.rows[1].starts_with("api: production"));

        // Full cycling via Right still reaches staging (creating a visible conflict in context bar)
        press(&mut editor, KeyCode::Right);
        assert!(editor.rows[1].starts_with("api: staging"));
        assert_eq!(editor.context_bar[0].state, ContextBarState::Conflict);
        assert!(editor.context_bar[0].label.contains("tier: conflict"));

        // Pressing BackTab from conflicting api=staging jumps directly to last compatible option (`production`)
        press(&mut editor, KeyCode::BackTab);
        assert!(editor.rows[1].starts_with("api: production"));
        assert_eq!(editor.context_bar[0].state, ContextBarState::Protected);

        // Enter produces exact explicit selection parity
        let Action::Start(plan) = press(&mut editor, KeyCode::Enter) else {
            panic!("expected valid composition after BackTab repair");
        };
        assert_eq!(plan.key(), "api=production,app=local,db=production");
        assert_eq!(plan.protected, ["api=production", "db=production"]);
    }

    #[test]
    fn tab_on_required_service_skips_unselected_and_incompatible_options() {
        let mut cfg = runtree_core::scaffolder::starter_config("tab-req");
        let base = cfg
            .services
            .remove("app")
            .unwrap()
            .environments
            .remove("local")
            .unwrap();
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
                    "testing".into(),
                    runtree_protocol::ContextRecord {
                        confirm: false,
                        values: Default::default(),
                    },
                ),
            ]
            .into(),
        );
        let mut be_local = base.clone();
        be_local.depends_on.push("db".into());
        be_local.bind.insert("tier".into(), None);
        cfg.services.insert(
            "backend".into(),
            runtree_protocol::ServiceConfig {
                environments: [("local".into(), be_local)].into(),
            },
        );
        let mut fn_staging = base.clone();
        fn_staging.command.clear();
        fn_staging.url = Some("https://f-staging.example.test".into());
        fn_staging
            .bind
            .insert("tier".into(), Some("staging".into()));
        let mut fn_testing = base.clone();
        fn_testing.command.clear();
        fn_testing.url = Some("https://f-testing.example.test".into());
        fn_testing
            .bind
            .insert("tier".into(), Some("testing".into()));
        cfg.services.insert(
            "functions".into(),
            runtree_protocol::ServiceConfig {
                environments: [
                    ("staging".into(), fn_staging),
                    ("testing".into(), fn_testing),
                ]
                .into(),
            },
        );
        let mut db_staging = base.clone();
        db_staging.command = "tunnel-s".into();
        db_staging
            .bind
            .insert("tier".into(), Some("staging".into()));
        let mut db_testing = base;
        db_testing.command = "tunnel-t".into();
        db_testing
            .bind
            .insert("tier".into(), Some("testing".into()));
        cfg.services.insert(
            "db".into(),
            runtree_protocol::ServiceConfig {
                environments: [
                    ("staging".into(), db_staging),
                    ("testing".into(), db_testing),
                ]
                .into(),
            },
        );
        cfg.validate().unwrap();
        let press = |editor: &mut Composer, key| {
            editor.handle(KeyEvent::new(key, KeyModifiers::NONE), &cfg, Path::new("."))
        };
        // backend=local requires db; functions=staging binds tier=staging -> only db=staging is compatible
        let mut editor = Composer::new(
            &cfg,
            "main",
            Request::explicit(["backend=local", "functions=staging"]).unwrap(),
        );
        // Row order: 0=Preset, 1=backend, 2=db, 3=functions
        press(&mut editor, KeyCode::Down);
        press(&mut editor, KeyCode::Down);
        assert_eq!(editor.row_states[2], RowState::Missing);
        // First Tab picks db=staging
        press(&mut editor, KeyCode::Tab);
        assert!(editor.rows[2].starts_with("db: staging"));
        // Second Tab keeps db=staging because db is required and staging is the only compatible option
        press(&mut editor, KeyCode::Tab);
        assert!(editor.rows[2].starts_with("db: staging"));

        // Draw on tall terminal verifies unclipped Options strip and preview
        let backend = ratatui::backend::TestBackend::new(100, 28);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|f| editor.draw(f, f.area())).unwrap();
        let rendered = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|c| c.symbol())
            .collect::<String>();
        assert!(rendered.contains("Options:"));
        assert!(rendered.contains("[staging]"));
        assert!(rendered.contains("testing (functions=staging)"));
        assert!(
            rendered.contains("runtree start -w main backend=local db=staging functions=staging")
        );
    }

    #[test]
    fn row_zero_empty_presets_save_action_and_missing_context_bar_with_gated_fallback() {
        let mut cfg = runtree_core::scaffolder::starter_config("composer-edge");
        let base_env = cfg.services["app"].environments["local"].clone();
        cfg.services.clear();
        let mut dev_rec = runtree_protocol::ContextRecord::default();
        dev_rec
            .values
            .insert("url".into(), "https://dev.example.test".into());
        cfg.contexts
            .insert("tier".into(), [("dev".into(), dev_rec)].into());
        let mut web_local = base_env.clone();
        web_local.command = "./web".into();
        web_local.route = Some(runtree_protocol::ServiceRouteConfig::Enabled(true));
        cfg.services.insert(
            "web".into(),
            runtree_protocol::ServiceConfig {
                environments: [("local".into(), web_local)].into(),
            },
        );
        let mut db_dev = base_env.clone();
        db_dev.command = "./db".into();
        db_dev.bind.insert("tier".into(), Some("dev".into()));
        cfg.services.insert(
            "db".into(),
            runtree_protocol::ServiceConfig {
                environments: [("dev".into(), db_dev)].into(),
            },
        );
        let mut api_local = base_env;
        api_local.command = "./api".into();
        api_local.route = Some(runtree_protocol::ServiceRouteConfig::Enabled(true));
        api_local.env.insert(
            "WEB_URL".into(),
            "{{ services.web?.origin ?? contexts.tier.values.url }}".into(),
        );
        cfg.services.insert(
            "api".into(),
            runtree_protocol::ServiceConfig {
                environments: [("local".into(), api_local)].into(),
            },
        );
        cfg.validate().unwrap();
        let mut editor = Composer::new(
            &cfg,
            "main",
            Request::explicit(["api=local", "web=local"]).unwrap(),
        );
        // Row 0 cycling with zero presets must NOT wipe existing custom selections.
        editor.cursor = 0;
        let _ = editor.handle(
            KeyEvent::new(KeyCode::Right, KeyModifiers::NONE),
            &cfg,
            Path::new("."),
        );
        let _ = editor.handle(
            KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE),
            &cfg,
            Path::new("."),
        );
        assert_eq!(
            editor.request,
            Request::explicit(["api=local", "web=local"]).unwrap()
        );
        // Gated fallback context `tier` is NOT missing when `web=local` is selected.
        assert_eq!(editor.context_bar[0].state, ContextBarState::Unbound);

        // Saving a preset returns `Action::SavePreset` instead of blocking I/O and ignores Alt/Ctrl chars.
        let _ = editor.handle(
            KeyEvent::new(KeyCode::Char('s'), KeyModifiers::NONE),
            &cfg,
            Path::new("."),
        );
        let _ = editor.handle(
            KeyEvent::new(KeyCode::Char('d'), KeyModifiers::NONE),
            &cfg,
            Path::new("."),
        );
        let _ = editor.handle(
            KeyEvent::new(KeyCode::Char('x'), KeyModifiers::ALT),
            &cfg,
            Path::new("."),
        );
        let _ = editor.handle(
            KeyEvent::new(KeyCode::Char('v'), KeyModifiers::NONE),
            &cfg,
            Path::new("."),
        );
        let action = editor.handle(
            KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
            &cfg,
            Path::new("."),
        );
        match action {
            Action::SavePreset(name, plan) => {
                assert_eq!(name, "dv");
                assert_eq!(plan.key(), "api=local,web=local");
            }
            _ => panic!("expected Action::SavePreset"),
        }

        // Removing `web=local` activates the gated fallback context `tier`, marking it Missing!
        let editor_missing = Composer::new(&cfg, "main", Request::explicit(["api=local"]).unwrap());
        assert_eq!(
            editor_missing.context_bar[0].state,
            ContextBarState::Missing
        );
        assert!(editor_missing.rows[2].contains("Can bind tier"));
    }
}
