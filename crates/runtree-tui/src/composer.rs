//! Shared terminal editor for `start -i` and the workspace Start action.
use crate::menu::{self, Inline, Menu};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{Frame, layout::Rect};
use runtree_core::{
    composition::{Composition, Request, catalog},
    config::save_personal_preset,
};
use runtree_protocol::{
    ConfirmMode, ExitCode, RuntreeConfig, RuntreeError, RuntreeResult, Selections,
};
use std::{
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
struct EnvironmentChoice {
    environment: String,
    description: String,
    selected: bool,
    compatible: bool,
    conflict_peers: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ServiceRow {
    id: String,
    selection: String,
    state: RowState,
    options: Vec<EnvironmentChoice>,
    relationships: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Screen {
    Presets,
    Services,
    Environments {
        service: String,
        index: usize,
        required_by: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartCommand {
    pub prefix: String,
    pub flags: String,
    pub dry_run: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Composer {
    pub worktree: String,
    command: StartCommand,
    screen: Screen,
    presets: Vec<(String, String)>,
    preset_cursor: Option<usize>,
    valid: bool,
    request: Request,
    cursor: usize,
    rows: Vec<ServiceRow>,
    context_bar: Vec<ContextBarEntry>,
    launch_waves: String,
    scroll: i32,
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

impl Composer {
    pub fn workspace(
        config: &RuntreeConfig,
        worktree: &runtree_protocol::WorktreeInfo,
        request: Option<Request>,
        explicit: Option<&Path>,
    ) -> Self {
        let state = std::env::var_os("RUNTREE_HOME").filter(|p| !p.is_empty());
        let absolute = |path: &Path| std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
        let prefix = runtree_core::command::command_prefix(
            Some(Path::new(&worktree.path)),
            state.as_deref().map(Path::new).map(absolute).as_deref(),
            explicit.map(absolute).as_deref(),
        );
        Self::open(
            config,
            &worktree.slug,
            request,
            StartCommand {
                prefix,
                flags: String::new(),
                dry_run: false,
            },
        )
    }

    fn open(
        config: &RuntreeConfig,
        worktree: &str,
        request: Option<Request>,
        command: StartCommand,
    ) -> Self {
        let browse = request.is_none() && !config.presets.is_empty();
        let request = request.unwrap_or_else(|| catalog(config).default_request());
        let mut editor = Self {
            worktree: worktree.into(),
            command,
            screen: if browse {
                Screen::Presets
            } else {
                Screen::Services
            },
            presets: vec![],
            preset_cursor: browse.then(|| {
                config
                    .presets
                    .keys()
                    .position(|name| Some(name) == config.default_preset.as_ref())
                    .unwrap_or(0)
            }),
            valid: false,
            request,
            cursor: 0,
            rows: vec![],
            context_bar: vec![],
            launch_waves: String::new(),
            scroll: 0,
            preview: String::new(),
            message: String::new(),
            save_name: None,
        };
        editor.update(config);
        editor.focus_review();
        editor
    }

    fn focus_review(&mut self) {
        self.cursor = if self.valid { self.rows.len() } else { 0 };
    }

    #[cfg(test)]
    fn new(config: &RuntreeConfig, worktree: &str, request: Request) -> Self {
        Self::open(
            config,
            worktree,
            Some(request),
            StartCommand {
                prefix: "runtree".into(),
                flags: String::new(),
                dry_run: false,
            },
        )
    }

    pub fn set_message(&mut self, msg: impl Into<String>) {
        self.message = msg.into();
    }

    fn plan(&self, config: &RuntreeConfig) -> RuntreeResult<Composition> {
        catalog(config).compose(&self.request)
    }

    pub fn update(&mut self, config: &RuntreeConfig) {
        // A live refresh can insert or remove a service. Keep the same service
        // focused; a removed row must never turn Enter into a launch.
        if self
            .rows
            .iter()
            .map(|row| &row.id)
            .ne(config.services.keys())
        {
            self.cursor = self
                .rows
                .get(self.cursor)
                .and_then(|row| config.services.keys().position(|id| id == &row.id))
                .unwrap_or(0);
        }
        self.presets = config
            .presets
            .iter()
            .map(|(name, values)| {
                let suffix = if Some(name) == config.default_preset.as_ref() {
                    " (default)"
                } else {
                    ""
                };
                (
                    format!("{name}{suffix}"),
                    values
                        .iter()
                        .map(|(id, env)| format!("{id}={env}"))
                        .collect::<Vec<_>>()
                        .join("  "),
                )
            })
            .collect();
        if let Some(index) = &mut self.preset_cursor {
            *index = (*index).min(self.presets.len());
        }
        if let Screen::Environments { service, index, .. } = &mut self.screen {
            if let Some((pos, (_, cfg))) = config
                .services
                .iter()
                .enumerate()
                .find(|(_, (id, _))| *id == service)
            {
                self.cursor = pos;
                *index = (*index).min(cfg.environments.len());
            } else {
                self.screen = Screen::Services;
            }
        }
        let cat = catalog(config);
        let result = self.plan(config);
        self.valid = result.is_ok();
        let choices = match &self.request {
            Request::Preset(name) => config.presets.get(name),
            Request::Explicit(map) => Some(map),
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
                let selection = match &self.request {
                    Request::Preset(name) => format!("-p {name}"),
                    Request::Explicit(_) => plan.key().replace(',', " "),
                };
                format!(
                    "{} start {selection}{}",
                    self.command.prefix, self.command.flags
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
                    let mut summary = err
                        .details
                        .as_ref()
                        .and_then(|d| d.get("missing")?.as_object())
                        .and_then(|missing| {
                            let (id, info) = missing.iter().next()?;
                            let source = info.get("requiredBy")?.as_array()?.first()?.as_str()?;
                            if info.get("compatible")?.as_array()?.is_empty() {
                                return Some(format!("{source} needs {id}. Change your selection to make a compatible environment available."));
                            }
                            Some(format!(
                                "{source} needs {id}. Choose an environment for {id}."
                            ))
                        })
                        .unwrap_or_else(|| {
                            "Choose an environment for each highlighted service.".into()
                        });
                    if let Some(conflict) = active_conflicts.first() {
                        summary.push_str(&format!("\nIncompatible: {}", conflict.describe()));
                    }
                    summary
                }
            }
            Err(err) => err.message.clone(),
        };
        self.rows.clear();
        self.launch_waves = result.as_ref().map_or_else(
            |_| String::new(),
            |plan| format!("Startup order: {}", plan.format_launch_waves()),
        );
        let missing = result
            .as_ref()
            .err()
            .and_then(|e| e.details.as_ref()?.get("missing")?.as_object());
        let missing_contexts = result
            .as_ref()
            .err()
            .and_then(|e| e.details.as_ref()?.get("missingContexts")?.as_object());
        // Compute unbound active contexts directly from selected services so missing contexts
        // and available providers remain visible even while peers are missing or conflicting.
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
                let suffix = if is_protected {
                    " · Requires confirmation"
                } else {
                    ""
                };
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
                    label: format!("{ctx_id}: missing. Choose a service that provides it."),
                    state: ContextBarState::Missing,
                });
            } else {
                self.context_bar.push(ContextBarEntry {
                    label: format!("{ctx_id}: —"),
                    state: ContextBarState::Unbound,
                });
            }
        }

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
                            "Not selected · Required by {}",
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
                                "Not selected · Can provide {}",
                                ctxs.iter().cloned().collect::<Vec<_>>().join(", ")
                            )
                        }
                        _ => "Not selected".into(),
                    },
                },
                Some((name, env)) => {
                    for (context, record) in &env.bind {
                        if let Some(record) = record {
                            relationships.push(format!("Provides {context}: {record}"));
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
                            relationships.push(format!("Needs setting: {context}"));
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
                        relationships
                            .push("Can use a service already running outside runtree".into());
                    }
                    let protected = if cat.protected(env) {
                        " · Requires confirmation"
                    } else {
                        ""
                    };
                    let conflict_tag = if has_conflict {
                        row_state = RowState::Conflict;
                        " · incompatible"
                    } else {
                        ""
                    };
                    format!("{name}{protected}{conflict_tag}")
                }
            };
            let option_compat = cat.service_option_compatibility(active_choices, id);
            let mut options = Vec::with_capacity(option_compat.len());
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
                let env = &service.environments[&opt.environment];
                let mut description = if env.url.is_some() {
                    "Use an existing service at its URL".to_string()
                } else if env.command.is_empty() {
                    "Provide settings without starting a service".into()
                } else if env.scope == runtree_protocol::ServiceScope::Worktree {
                    "Share this service across runs in this worktree".into()
                } else if env.scope == runtree_protocol::ServiceScope::Repository {
                    "Share this service across worktrees in this repository".into()
                } else {
                    "runtree starts this service".into()
                };
                if !opt.additionally_requires.is_empty() {
                    description.push_str(&format!(
                        " · Requires {}",
                        opt.additionally_requires
                            .iter()
                            .cloned()
                            .collect::<Vec<_>>()
                            .join(", ")
                    ));
                }
                if opt.protected {
                    description.push_str(" · Requires confirmation");
                    for source in cat.protection_sources(env) {
                        if let Some(name) = source.strip_prefix("context:") {
                            description.push_str(&format!(" ({name})"));
                        } else if let Some(task) = source.strip_prefix("task:") {
                            description.push_str(&format!(" (task: {task})"));
                        }
                    }
                }
                options.push(EnvironmentChoice {
                    environment: opt.environment.clone(),
                    description,
                    selected: selected_env == Some(opt.environment.as_str()),
                    compatible: opt.conflicts.is_empty(),
                    conflict_peers: peers,
                });
            }
            self.rows.push(ServiceRow {
                id: id.clone(),
                selection: label,
                state: row_state,
                options,
                relationships: relationships.join(" · "),
            });
        }
    }

    pub fn handle(&mut self, key: KeyEvent, config: &RuntreeConfig, _root: &Path) -> Action {
        if menu::cancelled(key) {
            return Action::Cancel;
        }
        if let Some(name) = self.save_name.as_mut() {
            self.message.clear();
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
                    if let Err(e) = runtree_core::config::validate_preset_name(config, name) {
                        self.message = e.message;
                        return Action::Edit;
                    }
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
        match key.code {
            KeyCode::PageUp => {
                self.scroll = self.scroll.saturating_sub(3);
                return Action::Edit;
            }
            KeyCode::PageDown => {
                self.scroll = self.scroll.saturating_add(3);
                return Action::Edit;
            }
            _ => self.scroll = 0,
        }
        self.message.clear();
        if self.screen == Screen::Presets {
            let index = self.preset_cursor.as_mut().expect("preset menu is active");
            if menu::navigate(index, config.presets.len() + 1, key.code) {
                return Action::Edit;
            }
            match key.code {
                KeyCode::Esc => return Action::Cancel,
                KeyCode::Enter => {
                    let next = config.presets.keys().nth(*index);
                    let resume = match (&self.request, next) {
                        (Request::Explicit(_), None) => true,
                        (Request::Preset(old), Some(name)) => old == name,
                        _ => false,
                    };
                    self.screen = Screen::Services;
                    if !resume {
                        self.request = match next {
                            Some(name) => Request::Preset(name.clone()),
                            None => Request::Explicit(Selections::new()),
                        };
                        self.update(config);
                        self.focus_review();
                    }
                }
                _ => {}
            }
            return Action::Edit;
        }
        let count = self.rows.len();
        if let Screen::Environments { service, index, .. } = &mut self.screen {
            let options = &self.rows[self.cursor].options;
            if menu::navigate(index, options.len() + 1, key.code) {
                return Action::Edit;
            }
            match key.code {
                KeyCode::Esc => self.screen = Screen::Services,
                KeyCode::Tab | KeyCode::BackTab => {
                    let step = if key.code == KeyCode::Tab {
                        1
                    } else {
                        options.len()
                    };
                    let next = (1..=options.len())
                        .map(|n| (*index + n * step) % (options.len() + 1))
                        .find(|&i| options.get(i).is_some_and(|opt| opt.compatible));
                    if let Some(i) = next {
                        *index = i;
                    }
                }
                KeyCode::Enter => {
                    let id = service.clone();
                    let name = options.get(*index).map(|opt| opt.environment.clone());
                    self.screen = Screen::Services;
                    self.change(config, id, name);
                }
                _ => {}
            }
            return Action::Edit;
        }
        let actions = if self.command.dry_run { 1 } else { 2 };
        if menu::navigate(&mut self.cursor, count + actions, key.code) {
            return Action::Edit;
        }
        match key.code {
            KeyCode::Esc if self.preset_cursor.is_some() => {
                if matches!(self.request, Request::Explicit(_)) {
                    self.preset_cursor = Some(self.presets.len());
                }
                self.screen = Screen::Presets;
            }
            KeyCode::Esc => return Action::Cancel,
            KeyCode::Enter if self.cursor < count => {
                let service = self.rows[self.cursor].id.clone();
                let index = self.rows[self.cursor]
                    .options
                    .iter()
                    .position(|o| o.selected)
                    .unwrap_or(0);
                let required_by = self.required_by(config, &service);
                self.screen = Screen::Environments {
                    service,
                    index,
                    required_by,
                };
            }
            KeyCode::Enter if self.cursor == count => match self.plan(config) {
                Ok(plan) => return Action::Start(plan),
                Err(e) => self.message = e.message,
            },
            KeyCode::Char('s') | KeyCode::Enter if !self.command.dry_run => match self.plan(config)
            {
                Ok(_) => self.save_name = Some(String::new()),
                Err(e) => self.message = e.message,
            },
            KeyCode::Tab | KeyCode::BackTab if self.cursor < count => {
                self.cycle_compatible(config, key.code == KeyCode::Tab);
            }
            _ => {}
        }
        Action::Edit
    }

    fn choices(&self, config: &RuntreeConfig) -> Selections {
        match &self.request {
            Request::Preset(name) => config.presets.get(name).cloned().unwrap_or_default(),
            Request::Explicit(map) => map.clone(),
        }
    }

    fn change(&mut self, config: &RuntreeConfig, id: String, name: Option<String>) {
        let mut choices = self.choices(config);
        if choices.get(&id) == name.as_ref() {
            return;
        }
        match name {
            Some(name) => choices.insert(id, name),
            None => choices.remove(&id),
        };
        self.request = Request::Explicit(choices);
        self.update(config);
    }

    fn required_by(&self, config: &RuntreeConfig, id: &str) -> Option<String> {
        let mut without = self.choices(config);
        without.remove(id);
        let details = catalog(config)
            .compose(&Request::Explicit(without))
            .err()?
            .details?;
        let required = details
            .get("missing")?
            .get(id)?
            .get("requiredBy")?
            .as_array()?;
        Some(
            required
                .iter()
                .filter_map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(", "),
        )
    }

    fn cycle_compatible(&mut self, config: &RuntreeConfig, forward: bool) {
        let row = &self.rows[self.cursor];
        let id = &row.id;
        let current = row
            .options
            .iter()
            .find(|o| o.selected)
            .map(|o| o.environment.clone());
        let mut names: Vec<_> = row
            .options
            .iter()
            .filter(|o| o.compatible)
            .map(|o| Some(o.environment.clone()))
            .collect();
        if names.is_empty() {
            self.message =
                format!("No compatible environment for {id}. Press Enter to review all options.");
            return;
        }
        if names.contains(&current) && self.required_by(config, id).is_none() {
            names.push(None);
        }
        let n = names.len();
        let next = match names.iter().position(|o| *o == current) {
            Some(i) if forward => (i + 1) % n,
            Some(i) => (i + n - 1) % n,
            None if forward => 0,
            None => n - 1,
        };
        self.change(config, id.clone(), names.swap_remove(next));
    }

    fn menu(&self) -> Menu {
        if let Some(name) = &self.save_name {
            let mut menu = Menu::new("What would you like to name this personal preset?");
            menu.hint("Reuse these choices across this project's worktrees.");
            menu.input("Name", name);
            if !self.message.is_empty() {
                menu.warning(&self.message);
            }
            menu.footer("Enter save · Esc back · Ctrl+C quit");
            return menu;
        }
        match &self.screen {
            Screen::Presets => {
                let mut menu = Menu::new("What would you like to start?");
                for (i, (name, description)) in self.presets.iter().enumerate() {
                    menu.option(name, self.preset_cursor == Some(i));
                    menu.hint(description);
                    menu.space();
                }
                menu.option("Custom", self.preset_cursor == Some(self.presets.len()));
                menu.hint("Choose which services to run and how to run them.");
                menu
            }
            Screen::Environments {
                service,
                index,
                required_by,
            } => {
                let mut menu = Menu::new(&format!("Which environment for {service}?"));
                let options = &self.rows[self.cursor].options;
                for (i, option) in options.iter().enumerate() {
                    menu.option(&option.environment, i == *index);
                    menu.hint(&menu::annotation(&option.description));
                    if !option.compatible {
                        menu.warning(&format!(
                            "Incompatible with {}",
                            option.conflict_peers.join(", ")
                        ));
                    }
                    menu.space();
                }
                menu.option("Not selected", *index == options.len());
                if let Some(peers) = required_by {
                    menu.hint(&format!("Required by {peers}"));
                }
                menu.footer(menu::BACK);
                menu
            }
            Screen::Services => self.review(),
        }
    }

    fn review(&self) -> Menu {
        let mut menu = Menu::new(if matches!(self.request, Request::Preset(_)) {
            "Review your selection"
        } else {
            "Which services would you like to start?"
        });
        match &self.request {
            Request::Preset(name) => {
                menu.summary(&format!("Preset {} {name}", menu::symbol("›", ">")))
            }
            Request::Explicit(_) if self.preset_cursor.is_some() => {
                menu.summary(menu::symbol("Preset › Custom", "Preset > Custom"))
            }
            _ => {}
        }
        if self.preset_cursor.is_some() {
            menu.footer(menu::BACK);
        }
        let count = self.rows.len();
        let column = self
            .rows
            .iter()
            .map(|row| row.id.len())
            .max()
            .unwrap_or(0)
            .min(18);
        for (i, row) in self.rows.iter().enumerate() {
            let label = format!("{:<column$}   {}", row.id, menu::annotation(&row.selection));
            menu.choice(&label, i == self.cursor, row.state != RowState::Normal);
        }
        menu.space();
        let action = if self.command.dry_run {
            "Preview services"
        } else {
            "Start services"
        };
        menu.action(action, self.cursor == count, self.valid);
        if !self.command.dry_run {
            menu.action(
                "Save as personal preset",
                self.cursor == count + 1,
                self.valid,
            );
        }
        menu.space();
        if !self.message.is_empty() {
            menu.note(&menu::annotation(&self.message));
        }
        for entry in &self.context_bar {
            let label = menu::annotation(&entry.label);
            match entry.state {
                ContextBarState::Missing | ContextBarState::Conflict => menu.warning(&label),
                ContextBarState::Unbound => (),
                _ => menu.note(&label),
            }
        }
        let note = self
            .rows
            .get(self.cursor)
            .map_or(&self.launch_waves, |row| &row.relationships);
        if !note.is_empty() {
            menu.note(&menu::annotation(note));
        }
        if self.valid {
            menu.note(&self.preview);
        } else if !matches!(&self.request, Request::Explicit(map) if map.is_empty()) {
            for line in self.preview.lines() {
                menu.warning(line);
            }
        }
        menu
    }

    pub fn clamp_scroll(&mut self, area: Rect) {
        self.scroll = self
            .menu()
            .clamp_scroll(area.width.into(), area.height.into(), self.scroll);
    }

    pub fn draw(&self, frame: &mut Frame<'_>, area: Rect) {
        self.menu().draw(frame, area, self.scroll);
    }
}

fn deny_all_message(subject: &str, source: Option<&str>) -> String {
    match source {
        Some(src) => format!(
            "Blocked by machine policy (`policy.confirmMode: deny-all` in {src}): {subject} requires confirmation."
        ),
        None => format!(
            "Blocked by machine policy (`policy.confirmMode: deny-all`): {subject} requires confirmation."
        ),
    }
}

#[allow(clippy::too_many_arguments)]
pub fn interactive(
    config: &RuntreeConfig,
    root: &Path,
    worktree: &str,
    request: Option<Request>,
    command: StartCommand,
    yes: bool,
    confirm_mode: ConfirmMode,
    confirm_mode_source: Option<&str>,
) -> RuntreeResult<Option<Composition>> {
    // Missing or incompatible choices are editable. Unknown names have no corresponding row.
    if let Some(request) = &request
        && let Err(e) = catalog(config).compose(request)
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
    if !io::stdin().is_terminal() || !io::stderr().is_terminal() || menu::TERMINAL.plain {
        return Err(RuntreeError::new(
            "TTY_REQUIRED",
            "Interactive selection needs a terminal with cursor controls.",
            ExitCode::InvalidArgs,
        )
        .with_hint("Use `runtree start -p <preset>` or `runtree start service=environment`."));
    }
    let run = || -> io::Result<_> {
        let mut terminal = Inline::enter(io::stderr())?;
        let mut editor = Composer::open(config, worktree, request, command);
        'edit: loop {
            let menu = editor.menu();
            let key = terminal.read(&menu, &mut editor.scroll)?;
            match editor.handle(key, config, root) {
                Action::Cancel => {
                    terminal.finish("Selection", None)?;
                    return Ok(None);
                }
                Action::Edit => {}
                Action::Start(plan) => {
                    if !editor.command.dry_run && !plan.protected.is_empty() {
                        if confirm_mode == ConfirmMode::DenyAll {
                            editor.set_message(deny_all_message(
                                &format!("starting `{}`", plan.key()),
                                confirm_mode_source,
                            ));
                            continue 'edit;
                        }
                        if !yes || confirm_mode == ConfirmMode::TtyOnly {
                            let context = menu::confirmation_targets(&plan.protected);
                            let mut state = menu::Confirmation::default();
                            loop {
                                let prompt = state.menu("Start these services?", &context, true);
                                let key = terminal.read(&prompt, &mut state.scroll)?;
                                match menu::exit(key, true) {
                                    Some(menu::Exit::Back) => continue 'edit,
                                    Some(menu::Exit::Quit) => {
                                        terminal.finish("Selection", None)?;
                                        return Ok(None);
                                    }
                                    None => {}
                                }
                                match state.handle(key) {
                                    Some(true) => break,
                                    Some(false) => {
                                        terminal.finish("Start services", Some("No"))?;
                                        return Ok(None);
                                    }
                                    None => {}
                                }
                            }
                        }
                    }
                    terminal.finish("Selection", Some(&plan.key().replace(',', " ")))?;
                    return Ok(Some(plan));
                }
                Action::SavePreset(name, plan) => {
                    let msg = match save_personal_preset(root, config, &name, &plan) {
                        Ok(()) => format!("✓  Saved personal preset › {name}"),
                        Err(e) => e.message,
                    };
                    editor.set_message(msg);
                }
            }
        }
    };
    run().map_err(|e| RuntreeError::new("TERMINAL_ERROR", e.to_string(), ExitCode::GeneralError))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::Terminal;

    fn render(editor: &Composer) -> String {
        let backend = ratatui::backend::TestBackend::new(100, 28);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|f| editor.draw(f, f.area())).unwrap();
        terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|c| c.symbol())
            .collect()
    }

    #[test]
    fn default_preset_is_focused_and_back_preserves_unedited_selection() {
        let mut cfg = runtree_core::scaffolder::starter_config("sample");
        for name in ["another", "dev"] {
            cfg.presets
                .insert(name.into(), [("app".into(), "local".into())].into());
        }
        cfg.default_preset = Some("dev".into());
        let mut editor = Composer::open(
            &cfg,
            "main",
            None,
            StartCommand {
                prefix: "runtree -w 'feature branch'".into(),
                flags: " --no-tasks".into(),
                dry_run: false,
            },
        );
        let press = |editor: &mut Composer, key| {
            editor.handle(KeyEvent::new(key, KeyModifiers::NONE), &cfg, Path::new("."))
        };
        assert!(render(&editor).contains(menu::symbol("● dev (default)", "> dev (default)")));
        press(&mut editor, KeyCode::Enter);
        assert_eq!(
            editor.preview,
            "runtree -w 'feature branch' start -p dev --no-tasks"
        );
        assert!(matches!(
            press(&mut editor, KeyCode::Enter),
            Action::Start(_)
        ));
        for key in [KeyCode::Up, KeyCode::Enter, KeyCode::Down, KeyCode::Esc] {
            press(&mut editor, key);
        }
        assert_eq!(editor.request, Request::Preset("dev".into()));
        press(&mut editor, KeyCode::Esc);
        assert_eq!(editor.screen, Screen::Presets);
        assert!(matches!(press(&mut editor, KeyCode::Esc), Action::Cancel));
    }

    #[test]
    fn removing_a_service_during_review_cannot_focus_start() {
        let mut cfg = runtree_core::scaffolder::starter_config("sample");
        cfg.services
            .insert("extra".into(), cfg.services["app"].clone());
        let mut editor = Composer::new(&cfg, "main", Request::explicit(["app=local"]).unwrap());
        editor.cursor = 1;
        cfg.services.remove("extra");
        editor.update(&cfg);
        assert_eq!(editor.cursor, 0);
        assert!(matches!(
            editor.handle(KeyCode::Enter.into(), &cfg, Path::new(".")),
            Action::Edit
        ));
        assert!(matches!(editor.screen, Screen::Environments { .. }));
    }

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
        assert_eq!(editor.rows.len(), 3);
        assert!(editor.preview.contains("Missing shared settings"));
        let press = |editor: &mut Composer, key| {
            editor.handle(KeyEvent::new(key, KeyModifiers::NONE), &cfg, Path::new("."))
        };
        for key in [
            KeyCode::Down,
            KeyCode::Enter,
            KeyCode::Enter,
            KeyCode::Down,
            KeyCode::Enter,
            KeyCode::Enter,
        ] {
            press(&mut editor, key);
        }
        assert_eq!(editor.rows[1].state, RowState::Conflict);
        assert_eq!(editor.rows[2].state, RowState::Conflict);
        press(&mut editor, KeyCode::Down);
        assert!(matches!(press(&mut editor, KeyCode::Enter), Action::Edit));
        press(&mut editor, KeyCode::Up);
        press(&mut editor, KeyCode::Up);
        press(&mut editor, KeyCode::Enter);
        press(&mut editor, KeyCode::Down);
        press(&mut editor, KeyCode::Enter);
        assert!(render(&editor).contains("size: large (device=b, template=big)"));
        press(&mut editor, KeyCode::Down);
        press(&mut editor, KeyCode::Down);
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
        for key in [
            KeyCode::Up,
            KeyCode::Up,
            KeyCode::Enter,
            KeyCode::Down,
            KeyCode::Enter,
        ] {
            press(&mut editor, key);
        }
        assert!(matches!(editor.request, Request::Explicit(_)));
        assert!(editor.rows[1].selection.contains("Required by app=test"));
        assert!(
            editor
                .preview
                .contains("app=test needs db. Choose an environment for db.")
        );
        assert_eq!(
            editor.rows[0].relationships,
            "Waits for: db · Reads from: db"
        );
        assert!(
            editor.rows[0].options[1]
                .description
                .contains("Requires db")
        );
        press(&mut editor, KeyCode::PageDown);
        assert_eq!(editor.scroll, 3);
        assert!(editor.launch_waves.is_empty());
        press(&mut editor, KeyCode::Down);
        press(&mut editor, KeyCode::Down);
        assert!(matches!(press(&mut editor, KeyCode::Enter), Action::Edit));
        press(&mut editor, KeyCode::Char('s'));
        assert!(editor.save_name.is_none());
        press(&mut editor, KeyCode::Up);
        press(&mut editor, KeyCode::Enter);
        press(&mut editor, KeyCode::Enter);
        assert_eq!(editor.launch_waves, "Startup order: db → app");
        assert_eq!(editor.scroll, 0);
        assert!(
            !editor.rows[0].options[1]
                .description
                .contains("Requires db")
        );
        assert_eq!(
            editor.rows[0].relationships,
            "Waits for: db · Reads from: db"
        );
        press(&mut editor, KeyCode::Down);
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
        assert_eq!(editor.rows[0].state, RowState::Conflict);
        assert_eq!(editor.rows[2].state, RowState::Conflict);
        assert!(editor.rows[0].selection.contains("incompatible"));
        assert!(editor.rows[2].selection.contains("incompatible"));
        assert!(
            editor.rows[2].options[0]
                .description
                .contains("Requires db")
        );
        assert!(editor.rows[2].options[1].compatible);
        assert_eq!(
            editor.rows[2].options[2].conflict_peers,
            ["backend=staging"]
        );
        assert!(editor.preview.contains("Incompatible:"));
        assert!(editor.preview.contains("Try:"));

        // Enter & save blocked while incompatible
        editor.cursor = config.services.len();
        assert!(matches!(press(&mut editor, KeyCode::Enter), Action::Edit));
        press(&mut editor, KeyCode::Char('s'));
        assert!(editor.save_name.is_none());

        // Switch backend=local + functions=staging (db unselected) and inspect db options
        let partial = Request::explicit(["backend=local", "functions=staging"]).unwrap();
        let mut editor2 = Composer::new(&config, "main", partial);
        assert_eq!(editor2.rows[1].state, RowState::Missing);
        assert!(editor2.rows[1].options[0].compatible);
        assert_eq!(
            editor2.rows[1].options[1].conflict_peers,
            ["functions=staging"]
        );
        assert!(
            editor2.rows[0].options[0]
                .description
                .contains("Requires db")
        );
        editor2.cursor = config.services.len();
        assert!(matches!(
            press(&mut editor2, KeyCode::Char('s')),
            Action::Edit
        ));
        assert!(editor2.save_name.is_none());
        assert!(matches!(press(&mut editor2, KeyCode::Enter), Action::Edit));

        // Move to db (row 2) and pick first option (`staging`)
        press(&mut editor2, KeyCode::Up);
        press(&mut editor2, KeyCode::Up);
        press(&mut editor2, KeyCode::Enter);
        assert!(render(&editor2).contains("Incompatible with functions=staging"));
        press(&mut editor2, KeyCode::Enter);
        assert_eq!(editor2.rows[1].state, RowState::Normal);
        press(&mut editor2, KeyCode::Down);
        press(&mut editor2, KeyCode::Down);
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
        assert!(editor.rows[0].selection.contains("Requires confirmation"));
        assert!(
            editor.rows[0].options[0]
                .description
                .contains("Requires confirmation (tier=production)")
        );
        assert!(
            !editor.rows[0].options[1]
                .description
                .contains("Requires confirmation")
        );
        assert_eq!(editor.context_bar.len(), 1);
        assert_eq!(editor.context_bar[0].state, ContextBarState::Protected);
        assert!(editor.context_bar[0].label.contains("production"));
        assert!(
            editor.context_bar[0]
                .label
                .contains("Requires confirmation")
        );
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
        assert_eq!(editor.context_bar.len(), 1);
        assert_eq!(editor.context_bar[0].state, ContextBarState::Missing);
        assert!(editor.context_bar[0].label.contains("tier: missing"));
        assert_eq!(editor.rows[0].state, RowState::Missing);
        assert!(editor.rows[0].selection.contains("Can provide tier"));
        assert_eq!(editor.rows[2].state, RowState::Missing);
        assert!(editor.rows[2].selection.contains("Can provide tier"));

        // Render with TestBackend while cursor is on app (row 2) -> Context bar still visible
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
        assert!(rendered.contains("tier: missing"));
        assert!(rendered.contains("Can provide tier"));

        // Move to db (row 3) and press Tab -> selects first compatible option (production)
        press(&mut editor, KeyCode::Down);
        press(&mut editor, KeyCode::Tab);
        assert_eq!(editor.context_bar[0].state, ContextBarState::Protected);
        assert!(
            editor.context_bar[0]
                .label
                .contains("tier: production (db=production)")
        );
        assert_eq!(editor.rows[0].state, RowState::Normal);

        // Move to api and verify staging conflicts with db=production.
        press(&mut editor, KeyCode::Up);
        press(&mut editor, KeyCode::Up);
        let staging_chip = editor.rows[0]
            .options
            .iter()
            .find(|c| c.environment == "staging")
            .unwrap();
        assert!(!staging_chip.compatible);
        assert_eq!(
            staging_chip.conflict_peers,
            vec!["db=production".to_string()]
        );
        let prod_chip = editor.rows[0]
            .options
            .iter()
            .find(|c| c.environment == "production")
            .unwrap();
        assert!(prod_chip.compatible);
        assert!(prod_chip.description.contains("Requires confirmation"));

        // Tab skips staging, cycles compatible options: local -> production
        press(&mut editor, KeyCode::Tab);
        assert_eq!(editor.rows[0].selection, "local");
        press(&mut editor, KeyCode::Tab);
        assert!(editor.rows[0].selection.starts_with("production"));

        // A manual selection can still reach staging while repairing peers.
        press(&mut editor, KeyCode::Enter);
        press(&mut editor, KeyCode::Down);
        press(&mut editor, KeyCode::Enter);
        assert!(editor.rows[0].selection.starts_with("staging"));
        assert_eq!(editor.context_bar[0].state, ContextBarState::Conflict);
        assert!(editor.context_bar[0].label.contains("tier: conflict"));

        // Pressing BackTab from conflicting api=staging jumps directly to last compatible option (`production`)
        press(&mut editor, KeyCode::BackTab);
        assert!(editor.rows[0].selection.starts_with("production"));
        assert_eq!(editor.context_bar[0].state, ContextBarState::Protected);

        // Enter produces exact explicit selection parity
        editor.cursor = cfg.services.len();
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
        press(&mut editor, KeyCode::Down);
        assert_eq!(editor.rows[1].state, RowState::Missing);
        // First Tab picks db=staging
        press(&mut editor, KeyCode::Tab);
        assert_eq!(editor.rows[1].selection, "staging");
        // Second Tab keeps db=staging because db is required and staging is the only compatible option
        press(&mut editor, KeyCode::Tab);
        assert_eq!(editor.rows[1].selection, "staging");

        assert!(
            render(&editor).contains("runtree start backend=local db=staging functions=staging")
        );
        press(&mut editor, KeyCode::Enter);
        let rendered = render(&editor);
        assert!(rendered.contains(menu::symbol("● staging", "> staging")));
        assert!(rendered.contains(menu::symbol("○ testing", "  testing")));
        assert!(rendered.contains("Incompatible with functions=staging"));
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
        // Neither arrow cycling nor Tab on Start may clear a custom selection.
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
        assert!(
            editor_missing.rows[1]
                .selection
                .contains("Can provide tier")
        );
    }
}
