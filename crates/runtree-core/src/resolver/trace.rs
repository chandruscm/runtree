//! Ephemeral provenance for `env --explain`. Keep identifiers and edges only:
//! no command bodies, file contents, intermediate values or process snapshots.
use super::to_env_ident;
use crate::composition::{Composition, ExportBuffers, PublishedFields, VARIABLE, ValueStep};
use runtree_protocol::{EnvironmentConfig, RuntreeConfig, SensitiveValues};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub struct EnvironmentTrace {
    // Each write points at its predecessor, so a later override never changes
    // the explanation of a reference that read the earlier value.
    writes: BTreeMap<(String, String), String>,
    write_phases: BTreeMap<String, &'static str>,
    injected_keys: BTreeSet<(String, String)>,
    previous: BTreeMap<String, String>,
    edges: BTreeMap<String, BTreeSet<String>>,
    injections: BTreeMap<String, String>,
    loaded_files: BTreeMap<String, Vec<String>>,
    selected_services: BTreeSet<String>,
    optional_notes: BTreeMap<(String, String), String>,
    coalesce_notes: BTreeMap<String, String>,
    pub(super) changes: BTreeMap<String, Vec<Value>>,
}

impl EnvironmentTrace {
    pub(super) fn exclude(&mut self, id: &str, patterns: &[String]) {
        self.writes
            .retain(|(owner, key), _| owner != id || !super::matches_env_exclude(key, patterns));
        self.injected_keys
            .retain(|(owner, key)| owner != id || !super::matches_env_exclude(key, patterns));
    }

    pub fn sources(&self, id: &str, key: &str, sensitive: &SensitiveValues) -> Vec<Value> {
        let head = self.writes.get(&(id.into(), key.into()));
        let mut pending = Vec::from_iter(head);
        let mut seen = BTreeSet::new();
        let mut result = vec![];
        while let Some(path) = pending.pop() {
            if seen.insert(path) {
                let mut node = serde_json::json!({"source": sensitive.scrub(path)});
                if head == Some(path)
                    && let Some(opt_note) = self.optional_notes.get(&(id.into(), key.into()))
                {
                    node["optionalNote"] = Value::String(sensitive.scrub(opt_note));
                }
                if let Some(coalesce) = self.coalesce_notes.get(path) {
                    node["coalesce"] = Value::String(sensitive.scrub(coalesce));
                }
                if let Some(changes) = self.changes.get(path).filter(|c| !c.is_empty()) {
                    let mut visible = Value::Array(changes.clone());
                    sensitive.hide_json(&mut visible);
                    node["changes"] = visible;
                }
                if let Some(prior) = self.previous.get(path) {
                    node["previous"] = Value::String(sensitive.scrub(prior));
                    pending.push(prior);
                }
                if let Some(inputs) = self.edges.get(path) {
                    node["inputs"] = Value::Array(
                        inputs
                            .iter()
                            .map(|s| Value::String(sensitive.scrub(s)))
                            .collect(),
                    );
                    pending.extend(inputs.iter().rev());
                }
                result.push(node);
            }
        }
        result
    }

    pub fn route_override(&mut self, id: &str, key: &str, property: &str) {
        let path = format!("live.{id}.route.{key}");
        self.write(id, key, &path, "live route override");
        self.connect(&path, format!("services.{id}.{property}"));
    }

    pub fn planned_route_override(&mut self, id: &str, key: &str, property: &str) {
        let path = format!("planned.{id}.route.{key}");
        self.write(id, key, &path, "planned route override");
        self.connect(&path, format!("services.{id}.{property}"));
    }

    pub(super) fn loaded_file(&mut self, id: &str, path: &str) {
        let list = self.loaded_files.entry(id.into()).or_default();
        if !list.iter().any(|existing| existing == path) {
            list.push(path.into());
        }
    }

    pub fn loaded_files(&self, id: &str) -> &[String] {
        self.loaded_files
            .get(id)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn is_injected(&self, id: &str, key: &str) -> bool {
        self.injected_keys.contains(&(id.into(), key.into()))
    }

    fn describe_write_path(&self, path: &str) -> String {
        let Some(phase) = self.write_phases.get(path).copied() else {
            return path.into();
        };
        match phase {
            "planned route override" | "live route override" | "runtree" | "envCommand" => {
                return phase.into();
            }
            "envFile" => {
                if let Some(file_edge) = self
                    .edges
                    .get(path)
                    .and_then(|s| s.iter().find_map(|e| e.strip_prefix("file: ")))
                {
                    return format!("envFile: {file_edge}");
                }
                return "envFile".into();
            }
            _ => {}
        }
        if let Some(note) = self.coalesce_notes.get(path) {
            return format!("{phase} ← {note}");
        }
        if let Some(inputs) = self.edges.get(path) {
            let refs: Vec<&str> = inputs
                .iter()
                .map(String::as_str)
                .filter(|s| {
                    !s.starts_with("file: ")
                        && !s.contains("/~k")
                        && !s.contains("/~name")
                })
                .collect();
            if !refs.is_empty() {
                let shown = if refs.len() > 2 {
                    format!("{}, {} (+{})", refs[0], refs[1], refs.len() - 2)
                } else {
                    refs.join(", ")
                };
                return format!("{phase} ← {shown}");
            }
        }
        phase.into()
    }

    /// Returns a concise, redacted provenance label for `(id, key)` suitable for
    /// human-readable dry-run previews and selection diffs.
    pub fn compact_source(
        &self,
        id: &str,
        key: &str,
        sensitive: &SensitiveValues,
    ) -> Option<String> {
        let path = self.writes.get(&(id.into(), key.into()))?;
        let mut label = self.describe_write_path(path);
        if matches!(
            self.write_phases.get(path).copied(),
            Some("planned route override" | "live route override")
        ) && let Some(prior) = self.previous.get(path)
        {
            label.push_str(&format!(" (was {})", self.describe_write_path(prior)));
        }
        if let Some(opt_note) = self.optional_notes.get(&(id.into(), key.into())) {
            label.push_str(&format!(" ({opt_note})"));
        }
        Some(sensitive.scrub(&label))
    }

    pub(super) fn optional_kept(&mut self, id: &str, key: &str, skipped_peers: &[String]) {
        if self.writes.contains_key(&(id.into(), key.into())) && !skipped_peers.is_empty() {
            self.optional_notes.insert(
                (id.into(), key.into()),
                format!("kept; {} not selected", skipped_peers.join(", ")),
            );
        }
    }

    pub(super) fn env_coalesce(
        &mut self,
        path: &str,
        id: &str,
        key: &str,
        res: &super::CoalesceResolution,
    ) {
        self.coalesce_notes.insert(path.into(), res.label.clone());
        self.connect_term(id, path, &res.chosen_term, true);
        self.write(id, key, path, "env");
    }

    fn connect(&mut self, node: &str, input: String) {
        self.edges.entry(node.into()).or_default().insert(input);
    }

    fn write(&mut self, id: &str, key: &str, path: &str, phase: &'static str) {
        self.optional_notes.remove(&(id.into(), key.into()));
        self.write_phases.insert(path.into(), phase);
        if phase == "runtree" {
            self.injected_keys.insert((id.into(), key.into()));
        } else {
            self.injected_keys.remove(&(id.into(), key.into()));
        }
        if let Some(prior) = self.writes.insert((id.into(), key.into()), path.into()) {
            self.previous.insert(path.into(), prior);
        }
    }

    pub(super) fn begin(&mut self, selection: &Composition, config: &RuntreeConfig) {
        *self = Self::default();
        self.selected_services = selection.selections.keys().cloned().collect();
        for (id, binding) in &selection.contexts {
            let source = format!("contexts.{id}[{}]", binding.name);
            for pair in &binding.bound_by {
                if let Some((service, env)) = pair.split_once('=') {
                    self.connect(
                        &source,
                        format!("services.{service}.environments.{env}.bind.{id}"),
                    );
                }
            }
            for reference in selection
                .services
                .values()
                .flat_map(|s| s.context_reads.keys())
            {
                if reference.split('.').nth(1) == Some(id.as_str()) {
                    self.connect(reference, source.clone());
                }
            }
        }
        for (id, name) in &selection.selections {
            let env = selection.environment(&config.services, id);
            let scope = format!("services.{id}.environments.{name}");
            for (i, file) in env.env_files.iter().enumerate() {
                let path = match file {
                    runtree_protocol::EnvFileEntry::Path(p) => p,
                    runtree_protocol::EnvFileEntry::Detailed(f) => &f.path,
                };
                self.references(id, &format!("{scope}.envFiles[{i}]"), path);
            }
            let upper = to_env_ident(id);
            let route_enabled = matches!(
                env.route,
                Some(
                    runtree_protocol::ServiceRouteConfig::Enabled(true)
                        | runtree_protocol::ServiceRouteConfig::Detailed(_)
                )
            );
            for (var, prop) in [
                ("URL", "url"),
                ("ORIGIN", "origin"),
                ("WS_ORIGIN", "wsOrigin"),
                ("LOCAL_URL", "localUrl"),
                ("HOST", "hostname"),
                ("PORT", "port"),
                ("INTERNAL_URL", "internalUrl"),
                ("PUBLIC_URL", "publicUrl"),
            ] {
                let reference = format!("services.{id}.{prop}");
                self.injections
                    .insert(format!("RUNTREE_{var}_{upper}"), reference.clone());
                let field = if env.url.is_some() {
                    "url"
                } else if route_enabled {
                    "route"
                } else if env.ports.is_some() {
                    "ports"
                } else {
                    "reuseExternal"
                };
                self.connect(&reference, format!("{scope}.{field}"));
            }
            if route_enabled {
                self.connect(
                    &format!("services.{id}.bindHost"),
                    format!("{scope}.route"),
                );
            }
            if let Some(ports) = &env.ports {
                for (port, _) in ports.normalized_entries() {
                    let reference = format!("services.{id}.ports.{port}");
                    self.injections.insert(
                        format!("RUNTREE_PORT_{upper}_{}", to_env_ident(&port)),
                        reference.clone(),
                    );
                    self.connect(&reference, format!("{scope}.ports.{port}"));
                }
            }
            if let Some(raw) = &env.url {
                self.references(id, &format!("{scope}.url"), raw);
            }
        }
    }

    pub(super) fn base(
        &mut self,
        id: &str,
        scope: &str,
        keys: impl Iterator<Item = impl AsRef<str>>,
    ) {
        for key in keys {
            let key = key.as_ref();
            let path = format!("{scope}.injected.{key}");
            self.write(id, key, &path, "runtree");
            if let Some(input) = self.injections.get(key) {
                self.connect(&path, input.clone());
            }
        }
    }

    pub(super) fn file(&mut self, id: &str, scope: &str, index: usize, key: &str, path: &str) {
        let field = format!("{scope}.envFiles[{index}].{key}");
        let input = format!("{scope}.envFiles[{index}]");
        if self.edges.contains_key(&input) {
            self.connect(&field, input);
        }
        self.write(id, key, &field, "envFile");
        self.connect(&field, format!("file: {path}"));
    }

    pub(super) fn command(&mut self, id: &str, scope: &str, key: &str) {
        self.write(id, key, &format!("{scope}.envCommand.{key}"), "envCommand");
    }

    fn connect_term(
        &mut self,
        id: &str,
        path: &str,
        term: &crate::template::CoalesceTerm,
        include_env_var: bool,
    ) {
        use crate::template::CoalesceTerm;
        match term {
            CoalesceTerm::ServiceRef(r) => {
                self.connect(path, r.canonical_path());
            }
            CoalesceTerm::ContextRef(c) => {
                self.connect(path, c.clone());
            }
            CoalesceTerm::EnvVar(v) if include_env_var => {
                let input = self
                    .writes
                    .get(&(id.into(), v.clone()))
                    .cloned()
                    .unwrap_or_else(|| format!("caller or fallback: {v}"));
                self.connect(path, input);
            }
            CoalesceTerm::Other(expr) => {
                let input = if matches!(
                    expr.as_str(),
                    "url"
                        | "origin"
                        | "wsOrigin"
                        | "localUrl"
                        | "publicUrl"
                        | "internalUrl"
                        | "hostname"
                        | "port"
                        | "environment"
                ) || expr.starts_with("ports.")
                {
                    format!("services.{id}.{expr}")
                } else if expr.starts_with("worktree.")
                    || matches!(expr.as_str(), "project" | "run.id")
                {
                    expr.clone()
                } else {
                    return;
                };
                self.connect(path, input);
            }
            _ => {}
        }
    }

    fn references(&mut self, id: &str, path: &str, text: &str) {
        for cap in VARIABLE.captures_iter(text) {
            if cap[0].starts_with('$') && text[..cap.get(0).unwrap().start()].ends_with('$') {
                continue;
            }
            let input = self
                .writes
                .get(&(id.into(), cap[1].into()))
                .cloned()
                .unwrap_or_else(|| format!("caller or fallback: {}", &cap[1]));
            self.connect(path, input);
        }
        for span in crate::template::scan_templates(text) {
            let Ok(expr) = crate::template::parse_expr(span.inner) else {
                continue;
            };
            match expr {
                crate::template::TemplateExpr::Single(term) => {
                    self.connect_term(id, path, &term, false);
                }
                crate::template::TemplateExpr::Coalesce(terms) => {
                    for term in &terms {
                        match term {
                            crate::template::CoalesceTerm::ServiceRef(r)
                                if r.optional && !self.selected_services.contains(&r.service) =>
                            {
                                continue;
                            }
                            crate::template::CoalesceTerm::EnvVar(_) => {
                                self.connect_term(id, path, term, true);
                                // An env var fallback may be empty at runtime, so continue only if another fallback exists?
                                // Stop here to avoid adding unreachable fallback edges when present.
                                break;
                            }
                            _ => {
                                self.connect_term(id, path, term, true);
                                break;
                            }
                        }
                    }
                }
            }
        }
    }

    fn structured(&mut self, id: &str, path: &str, value: &Value) {
        match value {
            Value::String(s) => self.references(id, path, s),
            Value::Object(m) => {
                for (i, (key, v)) in m.iter().enumerate() {
                    if runtree_protocol::has_interpolation(key) {
                        let field = format!("{path}/~k{i}");
                        let name = format!("{field}/~name");
                        self.connect(path, name.clone());
                        self.connect(path, field.clone());
                        self.references(id, &name, key);
                        self.structured(id, &field, v);
                    } else {
                        self.structured(id, path, v);
                    }
                }
            }
            Value::Array(a) => {
                for v in a {
                    self.structured(id, path, v);
                }
            }
            _ => {}
        }
    }

    pub(super) fn step(&mut self, path: &str, step: &ValueStep, env: &EnvironmentConfig) {
        let id = step.service();
        match step {
            ValueStep::Variable(_, phase, key) => {
                let phase_label = match *phase {
                    "env" => {
                        self.references(id, path, &env.env[key]);
                        "env"
                    }
                    "envJson" => {
                        self.structured(id, path, &env.env_json[key]);
                        "envJson"
                    }
                    _ => {
                        self.structured(id, path, &env.env_json_patch[key]);
                        "envJsonPatch"
                    }
                };
                self.write(id, key, path, phase_label);
            }
            ValueStep::Export { source, .. } => {
                self.structured(id, path, source);
            }
            _ => {}
        }
    }

    pub(super) fn finish(&mut self, published: &PublishedFields, buffers: &ExportBuffers) {
        let refs: BTreeSet<_> = self
            .edges
            .values()
            .flatten()
            .filter(|s| s.starts_with("services.") && s.contains(".exports."))
            .cloned()
            .collect();
        for reference in refs {
            let changes = published.changes(&reference, buffers);
            if !changes.is_empty() {
                self.changes.insert(reference.clone(), changes);
            }
            published.inputs(
                &reference,
                buffers,
                self.edges.entry(reference.clone()).or_default(),
            );
        }
    }
}
