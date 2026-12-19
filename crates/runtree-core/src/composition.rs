//! Selection is pure: no process inspection, credentials, filesystem reads or port allocation.
mod endpoint;

use regex::Regex;
use runtree_protocol::{
    EnvironmentConfig, ExitCode, RuntreeError, RuntreeResult, Selections, ServiceConfig,
    ServiceOrigin, TaskConfig,
};
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

pub struct Catalog<'a> {
    pub services: &'a BTreeMap<String, ServiceConfig>,
    pub presets: &'a BTreeMap<String, Selections>,
    pub default_preset: Option<&'a str>,
    pub tasks: &'a BTreeMap<String, TaskConfig>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    Preset(String),
    Explicit(Selections),
}

impl Request {
    pub fn explicit<'a>(args: impl IntoIterator<Item = &'a str>) -> RuntreeResult<Self> {
        let mut selections = Selections::new();
        for arg in args {
            let Some((id, name)) = arg.split_once('=').filter(|(id, name)| {
                runtree_protocol::is_valid_identifier(id)
                    && runtree_protocol::is_valid_identifier(name)
            }) else {
                return Err(invalid("INVALID_SELECTION", format!("Expected service=environment, got `{arg}`"))
                    .with_hint("Specify each choice as service=environment, even for a service with one environment."));
            };
            if selections.insert(id.into(), name.into()).is_some() {
                return Err(invalid(
                    "SELECTION_CONFLICT",
                    format!("Service `{id}` was selected more than once"),
                )
                .with_hint("Select exactly one environment per service."));
            }
        }
        Ok(Self::Explicit(selections))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Composition {
    pub preset: Option<String>,
    pub selections: Selections,
    pub protected: Vec<String>,
    #[serde(skip)]
    pub services: BTreeMap<String, ServicePlan>,
    #[serde(skip)]
    pub startup_order: Vec<String>,
    #[serde(skip)]
    pub value_order: Vec<String>,
    #[serde(skip)]
    pub(crate) values: Vec<ValueStep>,
    #[serde(skip)]
    pub(crate) endpoints: BTreeMap<String, String>,
}

struct ValuePlan {
    steps: Vec<ValueStep>,
    endpoints: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ValueStep {
    Environment(String),
    Variable(String, &'static str, String),
    Export(String, String, String),
    Patch(String, String, String),
    Endpoint(String),
}

impl ValueStep {
    pub(crate) fn service(&self) -> &String {
        match self {
            Self::Environment(id) | Self::Variable(id, ..) | Self::Export(id, ..)
            | Self::Endpoint(id) | Self::Patch(id, ..) => id,
        }
    }

    pub(crate) fn export_source<'a>(&self, env: &'a EnvironmentConfig) -> Option<&'a Value> {
        match self {
            Self::Export(_, key, pointer) => env.exports[key].pointer(pointer),
            Self::Patch(_, key, pointer) => env.exports_patch[key].pointer(pointer),
            _ => None,
        }
    }

    pub(crate) fn export_path(&self) -> Option<String> {
        match self {
            Self::Export(_, key, pointer) => Some(format!("exports.{key}{pointer}")),
            Self::Patch(_, key, pointer) => Some(format!("exportsPatch.{key}{pointer}")),
            _ => None,
        }
    }
}

/// Keep both documents intact as their leaves become available. Graph edges
/// ensure readers of a subtree wait for that subtree in *both* documents.
/// A patch may replace a container, so never write base leaves into the result.
#[derive(Default)]
pub(crate) struct ExportBuffers(BTreeMap<(String, String), (Value, Value)>);

impl ExportBuffers {
    pub(crate) fn publish(
        &mut self,
        step: &ValueStep,
        env: &EnvironmentConfig,
        exports: &mut BTreeMap<String, Value>,
        value: Value,
    ) {
        let (id, key, pointer) = match step {
            ValueStep::Export(id, k, p) | ValueStep::Patch(id, k, p) => (id, k, p),
            _ => unreachable!(),
        };
        let result = exports.entry(key.clone()).or_insert_with(|| env.exports[key].clone());
        if let Some(raw) = env.exports_patch.get(key) {
            let (base, patch) = self.0.entry((id.clone(), key.clone()))
                .or_insert_with(|| (env.exports[key].clone(), raw.clone()));
            let doc = if matches!(step, ValueStep::Patch(..)) { &mut *patch } else { &mut *base };
            *doc.pointer_mut(pointer).unwrap() = value;
            result.clone_from(base);
            crate::resolver::json_merge_patch(result, patch.clone());
        } else {
            *result.pointer_mut(pointer).unwrap() = value;
        }
    }
}

/// Static relationships only. A declared managed process may be reused at
/// launch; determining that requires runtime inspection.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServicePlan {
    pub ownership: &'static str,
    pub waits_for: BTreeSet<String>,
    pub reads_from: BTreeSet<String>,
    /// Subset of reads that must be resolved before computing this service's values.
    pub export_inputs: BTreeSet<String>,
    pub task_requires: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub compatible_with: BTreeMap<String, Vec<String>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompatibilityConflict {
    pub service: String,
    pub environment: String,
    pub target_service: String,
    pub target_environment: String,
    pub allowed: Vec<String>,
}

impl CompatibilityConflict {
    pub fn describe(&self) -> String {
        let choices = self
            .allowed
            .iter()
            .map(|env| format!("{}={env}", self.target_service))
            .collect::<Vec<_>>()
            .join(" or ");
        format!(
            "{}={} only allows {choices} (got {}={})",
            self.service, self.environment, self.target_service, self.target_environment
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OptionCompatibility {
    pub environment: String,
    pub conflicts: Vec<CompatibilityConflict>,
}

/// Resolves an export reference path such as `urls` or `urls.eu`, preferring exact
/// top-level keys (preserving flat dotted names like `region.bucket`) before walking
/// nested JSON objects and numeric array indices.
pub fn lookup_export_path<'a>(exports: &'a BTreeMap<String, Value>, path: &str) -> Option<&'a Value> {
    if let Some(val) = exports.get(path) {
        return Some(val);
    }
    let mut best: Option<(&Value, &str)> = None;
    for (k, v) in exports {
        if let Some(rest) = path
            .strip_prefix(k.as_str())
            .and_then(|s| s.strip_prefix('.'))
            && best.is_none_or(|(_, prev)| rest.len() < prev.len())
        {
            best = Some((v, rest));
        }
    }
    let (mut current, mut rest) = best?;
    while !rest.is_empty() {
        match current {
            Value::Object(map) => {
                if let Some(exact) = map.get(rest) {
                    return Some(exact);
                }
                let (seg, next_rest) = match rest.split_once('.') {
                    Some((head, tail)) => (head, tail),
                    None => (rest, ""),
                };
                current = map.get(seg)?;
                rest = next_rest;
            }
            Value::Array(items) => {
                let (seg, next_rest) = match rest.split_once('.') {
                    Some((head, tail)) => (head, tail),
                    None => (rest, ""),
                };
                let idx: usize = seg.parse().ok()?;
                current = items.get(idx)?;
                rest = next_rest;
            }
            _ => return None,
        }
    }
    Some(current)
}

impl ServicePlan {
    fn required(&self) -> impl Iterator<Item = &String> {
        self.waits_for
            .iter()
            .chain(&self.reads_from)
            .chain(&self.task_requires)
    }
}

/// Identifiers exclude both delimiters. This key is reversible and never slugified.
pub fn selection_key(map: &Selections) -> String {
    map.iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join(",")
}

pub fn run_id(repo: &str, path: &str, key: &str) -> String {
    let bytes = serde_json::to_vec(&(repo, path, key)).expect("strings serialize");
    format!("{:x}", Sha256::digest(bytes))[..12].to_string()
}

impl Composition {
    pub fn preparation<'a>(&self, config: &'a runtree_protocol::RuntreeConfig) -> Vec<&'a str> {
        let mut seen = BTreeSet::new();
        self.startup_order
            .iter()
            .flat_map(|id| &config.services[id].environments[&self.selections[id]].prepare)
            .filter(|id| seen.insert(id.as_str()))
            .map(String::as_str)
            .collect()
    }

    pub fn key(&self) -> String {
        selection_key(&self.selections)
    }

    pub fn environment<'a>(
        &self,
        services: &'a BTreeMap<String, ServiceConfig>,
        id: &str,
    ) -> &'a EnvironmentConfig {
        &services[id].environments[&self.selections[id]]
    }
}

fn invalid(code: &str, message: String) -> RuntreeError {
    RuntreeError::new(code, message, ExitCode::InvalidArgs)
        .with_hint("Run `runtree start -i` to inspect services and environments.")
}

pub(crate) static REFERENCE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\{\{\s*services\.([a-zA-Z0-9._-]+?)\.(?:(exports|ports)\.([a-zA-Z0-9._-]+)|[a-zA-Z0-9_-]+)\s*\}\}",
    )
    .unwrap()
});

pub(crate) static VARIABLE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:\{\{\s*env\.|\$\{)([A-Za-z_][A-Za-z0-9_]*)").unwrap());

static RUNTIME_TEMPLATE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\{\{\s*(?:(?:services|ports)\.[^}]+|environment|origin|wsOrigin|url|localUrl|publicUrl|hostname|port|internalUrl)\s*\}\}").unwrap()
});

static SELF_ENDPOINT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\{\{\s*(?:origin|wsOrigin|url|localUrl|publicUrl|hostname|port)\s*\}\}").unwrap()
});

/// Keep structured values intact, but order their leaves independently. JSON
/// pointers preserve keys containing dots, slashes, and numeric array indices.
fn leaves<'a>(value: &'a Value, pointer: String, out: &mut Vec<(String, &'a Value)>) {
    match value {
        Value::Object(map) if !map.is_empty() => {
            for (key, child) in map {
                let part = key.replace('~', "~0").replace('/', "~1");
                leaves(child, format!("{pointer}/{part}"), out);
            }
        }
        Value::Array(values) if !values.is_empty() => {
            for (idx, child) in values.iter().enumerate() {
                leaves(child, format!("{pointer}/{idx}"), out);
            }
        }
        _ => out.push((pointer, value)),
    }
}

fn overlaps(a: &str, b: &str) -> bool {
    let covers = |a: &str, b: &str| b.strip_prefix(a).is_some_and(|s| s.starts_with('.'));
    a == b || covers(a, b) || covers(b, a)
}

/// Visit only template-bearing config values, never application source or the contents of .env files.
fn references(value: &Value, out: &mut BTreeSet<String>, exports: &mut BTreeSet<String>) {
    match value {
        Value::String(s) => {
            for caps in REFERENCE.captures_iter(s) {
                out.insert(caps[1].into());
                if caps.get(2).is_some_and(|v| v.as_str() == "exports") {
                    exports.insert(caps[1].into());
                }
            }
        }
        Value::Array(values) => values.iter().for_each(|v| references(v, out, exports)),
        Value::Object(obj) => obj.values().for_each(|v| references(v, out, exports)),
        _ => {}
    }
}

// Only walk the document again on an error. Reuse the same leaf paths that
// identify value graph nodes and never include the field's contents.
fn reference_field(env: &EnvironmentConfig, prefix: &str, peer: &str) -> Option<String> {
    let fields = serde_json::to_value(env).ok()?;
    for key in ["url", "exports", "exportsPatch", "env", "envJson", "envJsonPatch", "envFiles", "command", "links"] {
        let Some(value) = fields.get(key) else { continue };
        let mut parts = Vec::new();
        leaves(value, String::new(), &mut parts);
        for (pointer, leaf) in parts {
            if let Some(raw) = leaf.as_str()
                && REFERENCE.captures_iter(raw).any(|cap| &cap[1] == peer)
            {
                let suffix = pointer.replacen('/', ".", 1);
                return Some(format!("{prefix}.{key}{suffix}"));
            }
        }
    }
    env.depends_on.iter().position(|id| id == peer).map(|i| format!("{prefix}.dependsOn[{i}]"))
}

// Inspect only interpolated fields of a task or probe. Descriptions, working
// directories and literal script payloads do not declare providers.
fn template_fields(fields: &mut Value) {
    if let Some(fields) = fields.as_object_mut() {
        let interpolate = fields.get("interpolate") != Some(&Value::Bool(false));
        fields.retain(|name, _| match name.as_str() {
            "command" | "body" | "tcpSend" | "tcpExpect" => interpolate,
            "env" | "envJson" | "envJsonPatch" | "envFiles" | "tcp" | "http" | "headers"
            | "bodyContains" | "bodyNotContains" | "json" => true,
            _ => false,
        });
    }
}

pub(crate) fn check_services(check: &runtree_protocol::VerifyCheckConfig) -> BTreeSet<String> {
    let mut ids = BTreeSet::new();
    ids.extend(check.env_from.clone());
    let mut fields = serde_json::to_value(check).unwrap();
    template_fields(&mut fields);
    references(&fields, &mut ids, &mut BTreeSet::new());
    ids
}

fn ordered<T>(
    services: &BTreeMap<String, T>,
    selections: &Selections,
    kind: &str,
    edges: fn(&T) -> &BTreeSet<String>,
) -> RuntreeResult<Vec<String>> {
    fn visit<'a, T>(
        services: &'a BTreeMap<String, T>,
        edges: fn(&T) -> &BTreeSet<String>,
        id: &'a str,
        stack: &mut Vec<&'a str>,
        done: &mut BTreeSet<&'a str>,
        order: &mut Vec<String>,
    ) -> Result<(), Vec<&'a str>> {
        if done.contains(id) {
            return Ok(());
        }
        if let Some(first) = stack.iter().position(|k| *k == id) {
            stack.push(id);
            return Err(stack[first..].to_vec());
        }
        stack.push(id);
        for dep in edges(&services[id]) {
            visit(services, edges, dep, stack, done, order)?;
        }
        stack.pop();
        done.insert(id);
        order.push(id.to_owned());
        Ok(())
    }
    let mut order = vec![];
    let mut done = BTreeSet::new();
    for id in services.keys() {
        if let Err(cycle) = visit(services, edges, id, &mut vec![], &mut done, &mut order) {
            let first = cycle[0];
            let field = match selections.get(first).filter(|_| kind == "startup") {
                Some(name) => format!("services.{first}.environments.{name}.dependsOn"),
                None => first.to_owned(),
            };
            return Err(invalid(
                "CYCLIC_DEPENDENCY",
                format!("Circular {kind} dependency: {}", cycle.join(" → ")),
            ).with_detail("cycle", serde_json::json!(cycle))
            .with_detail("field", field.into())
            .with_hint(if kind == "export" {
                "Break the value cycle; use an independently allocated endpoint or public configuration input."
            } else { "Remove a dependsOn edge from the startup cycle." }));
        }
    }
    Ok(order)
}

pub fn catalog(config: &runtree_protocol::RuntreeConfig) -> Catalog<'_> {
    Catalog {
        services: &config.services,
        presets: &config.presets,
        default_preset: config.default_preset.as_deref(),
        tasks: &config.tasks,
    }
}

impl Catalog<'_> {
    // Managed routes and literal endpoints are independent roots. Only derived
    // endpoints introduce graph edges; commands and probes remain consumers.
    fn value_steps(&self, selections: &Selections) -> RuntreeResult<ValuePlan> {
        let mut nodes = BTreeMap::new();
        let mut graph = BTreeMap::new();
        let mut references = Vec::new();
        let mut endpoints = BTreeMap::new();
        let mut derived = BTreeMap::new();
        for (id, name) in selections {
            if let Some(raw) = &self.environment(id, name)?.url
                && runtree_protocol::has_interpolation(raw)
            {
                derived.insert(id.clone(), format!("services.{id}.environments.{name}.url"));
            }
        }
        let mut published = BTreeMap::<(&str, &str), Vec<(String, String)>>::new();
        for (id, name) in selections {
            let env = self.environment(id, name)?;
            let prefix = format!("services.{id}.environments.{name}");
            let base = format!("{prefix}.envFiles");
            let mut last = BTreeMap::<&str, String>::new();
            let mut add = |path: String,
                           step: ValueStep,
                           text: String,
                           prior: Option<String>,
                           vars: &BTreeMap<&str, String>| {
                let mut deps = BTreeSet::from_iter(prior);
                for cap in VARIABLE.captures_iter(&text) {
                    if cap[0].starts_with('$') && text[..cap.get(0).unwrap().start()].ends_with('$')
                    {
                        continue;
                    }
                    if path != base {
                        deps.insert(vars.get(&cap[1]).unwrap_or(&base).clone());
                    }
                }
                for cap in REFERENCE.captures_iter(&text) {
                    if cap.get(2).is_some_and(|m| m.as_str() == "exports") {
                        references.push((path.clone(), cap[1].to_owned(), cap[3].to_owned()));
                    } else if let Some(dep) = derived.get(&cap[1])
                        && !cap[0].trim_end_matches('}').trim_end().ends_with(".environment")
                    {
                        deps.insert(dep.clone());
                    }
                }
                if let Some(dep) = derived.get(id) && SELF_ENDPOINT.is_match(&text) {
                    deps.insert(dep.clone());
                }
                graph.insert(path.clone(), deps);
                nodes.insert(path, step);
            };
            if let Some(path) = derived.get(id) {
                add(path.clone(), ValueStep::Endpoint(id.clone()), env.url.clone().unwrap(), None, &last);
            }
            add(
                base.clone(),
                ValueStep::Environment(id.clone()),
                serde_json::json!(env.env_files).to_string(),
                None,
                &last,
            );
            // Same-key writes stay ordered; other keys only depend on values
            // visible at the point of interpolation in the original sequence.
            for (phase, key, text) in env
                .env
                .iter()
                .map(|(k, v)| ("env", k, v.clone()))
                .chain(
                    env.env_json
                        .iter()
                        .map(|(k, v)| ("envJson", k, v.to_string())),
                )
                .chain(
                    env.env_json_patch
                        .iter()
                        .map(|(k, v)| ("envJsonPatch", k, v.to_string())),
                )
            {
                let path = format!("{prefix}.{phase}.{key}");
                add(
                    path.clone(),
                    ValueStep::Variable(id.clone(), phase, key.clone()),
                    text,
                    Some(last.get(key.as_str()).unwrap_or(&base).clone()),
                    &last,
                );
                last.insert(key, path);
            }
            for (key, value, patch) in env.exports.iter().map(|(k, v)| (k, v, false))
                .chain(env.exports_patch.iter().map(|(k, v)| (k, v, true)))
            {
                let mut parts = vec![];
                leaves(value, String::new(), &mut parts);
                for (pointer, leaf) in parts {
                    let phase = if patch { "exportsPatch" } else { "exports" };
                    let path = format!("{prefix}.{phase}.{key}{pointer}");
                    let suffix = pointer
                        .replace('/', ".")
                        .replace("~1", "/")
                        .replace("~0", "~");
                    published
                        .entry((id, key))
                        .or_default()
                        .push((suffix, path.clone()));
                    add(
                        path,
                        if patch {
                            ValueStep::Patch(id.clone(), key.clone(), pointer)
                        } else {
                            ValueStep::Export(id.clone(), key.clone(), pointer)
                        },
                        leaf.to_string(),
                        None,
                        &last,
                    );
                }
            }
        }
        for (path, peer, field) in references {
            let Some(name) = selections.get(&peer) else {
                continue;
            };
            let provider = self.environment(&peer, name)?;
            let Some(key) = provider
                .exports
                .keys()
                .filter(|k| {
                    field == **k
                        || field
                            .strip_prefix(k.as_str())
                            .is_some_and(|s| s.starts_with('.'))
                })
                .max_by_key(|k| k.len())
            else {
                continue;
            };
            let tail = &field[key.len()..];
            for (suffix, dep) in &published[&(peer.as_str(), key.as_str())] {
                if overlaps(tail, suffix) {
                    graph.get_mut(&path).unwrap().insert(dep.clone());
                }
            }
        }
        let order = ordered(&graph, selections, "export", |edges| edges)?;
        // Only the transitive inputs of a declared URL must be available offline.
        // A sibling export can still depend on a port, a secret or an env file.
        let mut early: BTreeSet<_> = derived.into_values().collect();
        for path in order.iter().rev() {
            if early.contains(path) {
                early.extend(graph[path].iter().cloned());
            }
        }
        let mut public = BTreeMap::new();
        let mut buffers = ExportBuffers::default();
        let mut steps = Vec::new();
        for path in order {
            let step = nodes.remove(&path).unwrap();
            if early.contains(&path) {
                let id = step.service();
                let env = self.environment(id, &selections[id])?;
                if matches!(step, ValueStep::Endpoint(_)) {
                    let url = endpoint::resolve(env.url.as_ref().unwrap(), &public, &path)?;
                    endpoints.insert(id.clone(), url);
                    continue;
                }
                if let Some(source) = step.export_source(env) {
                    let value = endpoint::render(source, &public, &path)?;
                    buffers.publish(&step, env, public.entry(id.clone()).or_default(), value);
                }
            }
            steps.push(step);
        }
        Ok(ValuePlan { steps, endpoints })
    }

    /// Also available to the editor while the selection is incomplete.
    pub fn service_plan(&self, env: &EnvironmentConfig) -> ServicePlan {
        let origin = if env.url.is_some() {
            ServiceOrigin::Remote
        } else if env.command.is_empty() {
            ServiceOrigin::Configuration
        } else {
            ServiceOrigin::Runtree
        };
        let mut reads = BTreeSet::new();
        // Only schema fields can choose an envFrom provider. An application
        // JSON payload may contain an unrelated property with the same name.
        reads.extend(env.ready.iter().filter_map(|r| r.env_from.clone()));
        if let Some(runtree_protocol::ServiceHealthConfig::Detailed(health)) = &env.health {
            reads.extend(health.env_from.clone());
        }
        reads.extend(env.verify.values().flat_map(check_services));
        let mut export_refs = BTreeSet::new();
        let mut fields = serde_json::to_value(env).unwrap();
        for (name, field) in fields.as_object_mut().unwrap() {
            match name.as_str() {
                "ready" | "health" => template_fields(field),
                "splits" => {
                    for split in field.as_array_mut().into_iter().flatten() {
                        template_fields(split);
                    }
                }
                "command" | "env" | "envFiles" | "envJson" | "envJsonPatch" | "exports" | "url"
                | "exportsPatch" | "links" => {}
                _ => continue,
            }
            references(field, &mut reads, &mut export_refs);
        }
        // Checks and tasks run after resolution, so cannot form a cycle in
        // computed exports.
        let mut task_requires = BTreeSet::new();
        for task in env
            .before_start
            .iter()
            .chain(&env.after_ready)
            .filter_map(|t| self.tasks.get(t))
        {
            task_requires.extend(task.depends_on.iter().cloned());
            reads.extend(task.env_from.clone());
            if task.interpolate
                && let Some(check) = &task.check
            {
                references(
                    &Value::String(check.expanded().command),
                    &mut reads,
                    &mut BTreeSet::new(),
                );
            }
            let mut fields = serde_json::to_value(task).unwrap();
            template_fields(&mut fields);
            references(&fields, &mut reads, &mut BTreeSet::new());
        }
        let compatible_with = env
            .compatible_with
            .iter()
            .map(|(target, rule)| {
                let allowed: BTreeSet<String> = rule.to_vec().into_iter().collect();
                (target.clone(), allowed.into_iter().collect())
            })
            .collect();
        ServicePlan {
            ownership: origin.ownership(env.scope),
            waits_for: env.depends_on.iter().cloned().collect(),
            reads_from: reads,
            export_inputs: export_refs,
            task_requires,
            compatible_with,
        }
    }

    pub fn default_request(&self) -> Request {
        match self.default_preset {
            Some(preset) => Request::Preset(preset.into()),
            None => Request::Explicit(Selections::new()),
        }
    }

    fn environment(&self, id: &str, name: &str) -> RuntreeResult<&EnvironmentConfig> {
        let service = self.services.get(id).ok_or_else(|| {
            RuntreeError::new(
                "SERVICE_NOT_FOUND",
                format!("Unknown service `{id}`"),
                ExitCode::NotFound,
            )
            .with_detail(
                "available",
                serde_json::json!(self.services.keys().collect::<Vec<_>>()),
            )
        })?;
        service.environments.get(name).ok_or_else(|| {
            let available: Vec<_> = service.environments.keys().cloned().collect();
            invalid("ENV_NOT_FOUND", format!("Unknown selection `{id}={name}`"))
                .with_detail("available", serde_json::json!(available))
                .with_hint(format!(
                    "Available environments for {id}: {}",
                    available.join(", ")
                ))
        })
    }

    /// Accept a preset name at config boundaries or an exact selection key from the daemon.
    pub fn resolve(&self, selector: &str) -> RuntreeResult<Composition> {
        let req = if selector.is_empty() {
            self.default_request()
        } else if selector.contains('=') {
            Request::explicit(selector.split(','))?
        } else {
            Request::Preset(selector.into())
        };
        self.compose(&req)
    }

    pub fn compose(&self, request: &Request) -> RuntreeResult<Composition> {
        let (preset, selections) = match request {
            Request::Explicit(map) => (None, map),
            Request::Preset(p) => (
                Some(p.clone()),
                self.presets.get(p).ok_or_else(|| {
                    RuntreeError::new(
                        "PRESET_NOT_FOUND",
                        format!("Unknown preset `{p}`"),
                        ExitCode::NotFound,
                    )
                    .with_detail(
                        "available",
                        serde_json::json!(self.presets.keys().collect::<Vec<_>>()),
                    )
                    .with_hint("Run `runtree start -i` to choose a preset.")
                })?,
            ),
        };
        if selections.is_empty() {
            return Err(invalid("SELECTION_REQUIRED", "No services selected".into())
                .with_hint("List service=environment pairs, use -p <preset>, or choose services with `runtree start -i`."));
        }

        let mut services = BTreeMap::new();
        let mut protected = vec![];
        let mut missing = BTreeMap::<String, BTreeSet<String>>::new();
        let mut missing_fields = BTreeSet::new();
        for (id, name) in selections {
            let env = self.environment(id, name)?;
            if env.confirm
                || env
                    .prepare
                    .iter()
                    .chain(&env.before_start)
                    .chain(&env.after_ready)
                    .any(|id| self.tasks.get(id).is_some_and(|t| t.confirm == Some(true)))
            {
                protected.push(format!("{id}={name}"));
            }
            for task_id in &env.prepare {
                let task = &self.tasks[task_id];
                let mut fields = serde_json::to_value(task).unwrap();
                template_fields(&mut fields);
                if task.interpolate
                    && let Some(check) = &task.check
                {
                    fields["check"] = Value::String(check.expanded().command);
                }
                if RUNTIME_TEMPLATE.is_match(&fields.to_string()) {
                    return Err(invalid(
                        "INVALID_PREPARATION",
                        format!("tasks.{task_id} requires service values before resolution"),
                    )
                    .with_hint("Use beforeStart to consume service endpoints or exports."));
                }
            }
            let service = self.service_plan(env);
            for dep in service.required() {
                if selections.contains_key(dep) && self.services.contains_key(dep) {
                    continue;
                }
                let prefix = format!("services.{id}.environments.{name}");
                let field = reference_field(env, &prefix, dep).unwrap_or(prefix);
                if !self.services.contains_key(dep) {
                    return Err(invalid(
                        "SERVICE_NOT_FOUND",
                        format!("{field} references unknown service `{dep}`"),
                    ).with_detail("field", field.into())
                        .with_detail("service", dep.clone().into())
                        .with_hint("Correct the service ID or declare the provider under services."));
                }
                missing_fields.insert(field);
                missing.entry(dep.clone()).or_default().insert(format!("{id}={name}"));
            }
            services.insert(id.clone(), service);
        }
        if !missing.is_empty() {
            return Err(self.incomplete(selections, &missing)
                .with_detail("field", serde_json::json!(missing_fields.first()))
                .with_detail("fields", serde_json::json!(missing_fields)));
        }
        let startup_order = ordered(&services, selections, "startup", |s| &s.waits_for)?;
        let ValuePlan { steps: values, endpoints } = self.value_steps(selections)?;
        let value_order = values
            .iter()
            .filter_map(|step| match step {
                ValueStep::Environment(id) => Some(id.clone()),
                _ => None,
            })
            .collect();
        let conflicts = self.compatibility_conflicts(selections);
        if !conflicts.is_empty() {
            return Err(self.incompatible(selections, &conflicts));
        }
        Ok(Composition {
            preset,
            selections: selections.clone(),
            protected,
            startup_order,
            value_order,
            values,
            endpoints,
            services,
        })
    }

    /// Evaluates declared `compatibleWith` rules across all currently selected services.
    /// Ignores unknown or unselected services so partial selections can be inspected live.
    pub fn compatibility_conflicts(&self, selections: &Selections) -> Vec<CompatibilityConflict> {
        let mut conflicts = Vec::new();
        for (svc_id, env_name) in selections {
            let Some(env) = self
                .services
                .get(svc_id)
                .and_then(|s| s.environments.get(env_name))
            else {
                continue;
            };
            for (target_svc, allowed_rule) in &env.compatible_with {
                let Some(target_env) = selections.get(target_svc) else {
                    continue;
                };
                let allowed: BTreeSet<String> = allowed_rule.to_vec().into_iter().collect();
                if !allowed.contains(target_env) {
                    conflicts.push(CompatibilityConflict {
                        service: svc_id.clone(),
                        environment: env_name.clone(),
                        target_service: target_svc.clone(),
                        target_environment: target_env.clone(),
                        allowed: allowed.into_iter().collect(),
                    });
                }
            }
        }
        conflicts
    }

    /// Checks each available environment of `service_id` against the other currently selected
    /// services for interactive compatibility hints in the Composer.
    pub fn service_option_compatibility(
        &self,
        choices: &Selections,
        service_id: &str,
    ) -> Vec<OptionCompatibility> {
        let Some(service) = self.services.get(service_id) else {
            return vec![];
        };
        service
            .environments
            .keys()
            .map(|env_name| {
                let mut trial = choices.clone();
                trial.insert(service_id.to_owned(), env_name.clone());
                let conflicts = self
                    .compatibility_conflicts(&trial)
                    .into_iter()
                    .filter(|c| c.service == service_id || c.target_service == service_id)
                    .collect();
                OptionCompatibility {
                    environment: env_name.clone(),
                    conflicts,
                }
            })
            .collect()
    }

    fn is_valid_selection(&self, selections: &Selections) -> bool {
        if selections.is_empty() {
            return false;
        }
        let mut services = BTreeMap::new();
        for (id, name) in selections {
            let Ok(env) = self.environment(id, name) else {
                return false;
            };
            let plan = self.service_plan(env);
            if plan.required().any(|dep| !selections.contains_key(dep)) {
                return false;
            }
            services.insert(id.clone(), plan);
        }
        ordered(&services, selections, "startup", |s| &s.waits_for).is_ok()
            && self.value_steps(selections).is_ok()
            && self.compatibility_conflicts(selections).is_empty()
    }

    fn single_service_repairs(&self, selections: &Selections) -> Vec<String> {
        let mut suggestions = BTreeSet::new();
        for (svc_id, current_env) in selections {
            let Some(service) = self.services.get(svc_id) else {
                continue;
            };
            for alt_env in service.environments.keys() {
                if alt_env == current_env {
                    continue;
                }
                let mut trial = selections.clone();
                trial.insert(svc_id.clone(), alt_env.clone());
                if self.is_valid_selection(&trial) {
                    suggestions.insert(format!("{svc_id}={alt_env}"));
                }
            }
        }
        suggestions.into_iter().take(6).collect()
    }

    fn incompatible(
        &self,
        selections: &Selections,
        conflicts: &[CompatibilityConflict],
    ) -> RuntreeError {
        let mut message = String::from("Incompatible selection:");
        for conflict in conflicts {
            message.push_str(&format!("\n  {}", conflict.describe()));
        }
        let suggestions = self.single_service_repairs(selections);
        let interactive_cmd = format!(
            "runtree start -i {}",
            selection_key(selections).replace(',', " ")
        );
        let hint = if suggestions.is_empty() {
            format!("Adjust the conflicting selections or run `{interactive_cmd}`.")
        } else {
            format!(
                "Compatible single-service changes: {} — or run `{interactive_cmd}`.",
                suggestions.join(", ")
            )
        };
        invalid("INCOMPATIBLE_SELECTION", message)
            .with_detail("conflicts", serde_json::json!(conflicts))
            .with_detail("suggestions", serde_json::json!(suggestions))
            .with_hint(hint)
    }

    fn incomplete(
        &self,
        selections: &Selections,
        missing: &BTreeMap<String, BTreeSet<String>>,
    ) -> RuntreeError {
        let mut details = BTreeMap::new();
        let mut message = String::from("Missing required services:");
        for (id, required_by) in missing {
            let available: Vec<_> = self.services[id].environments.keys().collect();
            let choices = available
                .iter()
                .map(|name| format!("{id}={name}"))
                .collect::<Vec<_>>();
            message.push_str(&format!(
                "\n  {} (required by {})",
                choices.join(" or "),
                required_by.iter().cloned().collect::<Vec<_>>().join(", ")
            ));
            details.insert(
                id,
                serde_json::json!({"requiredBy": required_by, "available": available}),
            );
        }
        invalid("INCOMPLETE_SELECTION", message)
            .with_detail("missing", serde_json::json!(details))
            .with_hint(format!(
                "Add the missing selections or run `runtree start -i {}`.",
                selection_key(selections).replace(',', " ")
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literal_payloads_do_not_require_providers() {
        let config: runtree_protocol::RuntreeConfig = serde_yaml_ng::from_str(
            r#"
version: 1
project: literal
services:
  app:
    environments:
      dev:
        command: sleep 10
        beforeStart: [setup]
        ready:
          tcp: "localhost:9000"
          interpolate: false
          tcpSend: "{{ services.example.url }}"
        health:
          command: "echo {{ services.example.url }}"
          interpolate: false
        verify:
          check:
            description: "Test {{ services.example.url }}"
            command: "echo {{ services.example.url }}"
            interpolate: false
tasks:
  setup:
    description: "Configure {{ services.example.url }}"
    command: "echo {{ services.example.url }}"
    interpolate: false
"#,
        )
        .unwrap();
        config.validate().unwrap();
        assert_eq!(
            catalog(&config).resolve("app=dev").unwrap().key(),
            "app=dev"
        );
    }

    #[test]
    fn resolves_only_selected_providers_and_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path();
        std::fs::write(path.join(".env.test"), "SOURCE=testing").unwrap();
        let config = serde_yaml_ng::from_str::<runtree_protocol::RuntreeConfig>(
            r#"
version: 1
project: sample
services:
  app:
    environments:
      dev:
        command: echo
        exports: {label: "{{ env.BUCKET }}"}
        envFiles: [{path: ".env.{{ services.api.environment }}", required: true}]
        env:
          BACKEND: "{{ services.api.origin }}"
          WS: "{{ services.api.wsOrigin }}"
          BUCKET: "{{ services.storage.exports.region.bucket }}"
        envJson:
          STRUCTURED: {envFrom: application-defined}
  api:
    environments:
      staging: {command: unused, envFiles: [{path: absent, required: true}]}
      test: {url: "https://example.test:9443/entry"}
  storage:
    environments:
      local:
        exports: {region.bucket: "dev-{{ run.id }}"}
        verify:
          echo: {command: "echo {{ services.app.exports.label }}"}
presets:
  ui: {app: dev, api: test, storage: local}
tasks:
  inspect:
    envFrom: api
    envFiles: [{path: ".env.{{ environment }}", required: true}]
    command: "echo {{ origin }} {{ env.SOURCE }}"
verify:
  app: {command: "echo {{ services.app.environment }}"}
  settings: {envFrom: storage, command: "echo {{ environment }}"}
"#,
        )
        .unwrap();
        config.validate().unwrap();
        let plan = catalog(&config).resolve("ui").unwrap();
        let ctx = crate::worktrees::discover_repo_context(path).unwrap();
        let dep = crate::resolver::resolve_deployment(
            &config,
            &ctx.worktrees[0],
            &plan.key(),
            &ctx.repo_root,
            &Default::default(),
        )
        .unwrap();
        let app = dep.services.iter().find(|s| s.id == "app").unwrap();
        assert_eq!(app.env["SOURCE"], "testing");
        assert_eq!(app.env["BACKEND"], "https://example.test:9443");
        assert_eq!(app.env["WS"], "wss://example.test:9443");
        assert_eq!(app.env["BUCKET"], format!("dev-{}", dep.deployment_id));
        assert_eq!(
            dep.verify[2].command.as_deref(),
            Some(format!("echo dev-{}", dep.deployment_id).as_str())
        );
        let task = crate::resolver::resolve_task(&config, &dep, "inspect").unwrap();
        assert_eq!(task.command, "echo https://example.test:9443 testing");
        let settings = crate::resolver::resolve_deployment(
            &config,
            &ctx.worktrees[0],
            "storage=local,api=test,app=dev",
            &ctx.repo_root,
            &Default::default(),
        )
        .unwrap();
        assert_eq!(settings.deployment_id, dep.deployment_id);
        let api = crate::resolver::resolve_deployment(
            &config,
            &ctx.worktrees[0],
            "api=test",
            &ctx.repo_root,
            &Default::default(),
        )
        .unwrap();
        assert!(api.verify.is_empty());
        assert_eq!(
            dep.services.iter().filter(|s| !s.splits.is_empty()).count(),
            1
        );
    }

    #[test]
    fn task_checks_and_active_triggers_reject_ambiguous_or_invalid_settings() {
        for invalid in [
            "check: {command: probe, runOn: [0]}",
            "check: {command: probe, skipOn: [1]}",
            "check: {command: probe, runOn: [-1]}",
            "check: {command: probe, skipOn: [256]}",
            "check: {command: probe, skipOn: [127]}",
            "check: {command: probe, timeout: later}",
            "watch: []",
            "watch: [../outside]",
            "interval: 0s",
            "envFrom: app",
            "check: test {{ port }}",
        ] {
            let yaml = format!(
                "version: 1\nproject: demo\nservices:\n  app:\n    environments:\n      dev: {{command: serve, prepare: [seed]}}\ntasks:\n  seed:\n    command: populate\n    {invalid}"
            );
            if let Ok(config) = serde_yaml_ng::from_str::<runtree_protocol::RuntreeConfig>(&yaml) {
                assert!(
                    config.validate().is_err() || catalog(&config).resolve("app=dev").is_err(),
                    "accepted {invalid}"
                );
            }
        }
    }

    #[test]
    fn export_order_is_independent_of_startup_and_each_rejects_cycles() {
        let config: runtree_protocol::RuntreeConfig = serde_yaml_ng::from_str(
            r#"
version: 1
project: ordering
services:
  app:
    environments:
      dev:
        command: app
        dependsOn: [cache]
        exports: {region: local}
      cyclic:
        command: app
        exports: {region: "{{ services.cache.exports.region }}"}
  cache:
    environments:
      dev:
        command: cache
        exports: {region: "{{ services.app.exports.region }}"}
      cyclic:
        command: cache
        dependsOn: [app]
"#,
        )
        .unwrap();
        config.validate().unwrap();
        let catalog = catalog(&config);
        let plan = catalog.resolve("app=dev,cache=dev").unwrap();
        assert_eq!(plan.startup_order, ["cache", "app"]);
        assert_eq!(plan.value_order, ["app", "cache"]);
        assert!(plan.services["app"].reads_from.is_empty());
        assert!(plan.services["cache"].export_inputs.contains("app"));
        assert!(plan.services["cache"].waits_for.is_empty());
        for (selection, kind) in [
            ("app=cyclic,cache=dev", "export"),
            ("app=dev,cache=cyclic", "startup"),
        ] {
            let err = catalog.resolve(selection).unwrap_err();
            assert_eq!(err.code, "CYCLIC_DEPENDENCY");
            assert!(err.message.contains(kind));
        }
    }

    #[test]
    fn validate_providers_without_expanding_and_keep_url_cycles_separate_from_waits() {
        let services = serde_yaml_ng::from_str(
            r#"
web:
  environments:
    dev: {command: web, env: {API: "{{ services.api.origin }}"}}
api:
  environments:
    dev: {command: api, dependsOn: [db], env: {UI: "{{ services.web.origin }}"}}
    stage: {url: "https://example.org", confirm: true}
db:
  environments:
    test: {command: db}
"#,
        )
        .unwrap();
        let presets = serde_yaml_ng::from_str("ui: {web: dev, api: dev, db: test}").unwrap();
        let catalog = Catalog {
            services: &services,
            presets: &presets,
            default_preset: Some("ui"),
            tasks: &BTreeMap::new(),
        };
        let default = catalog.resolve("").unwrap();
        assert_eq!(default.key(), "api=dev,db=test,web=dev");
        let partial = catalog.resolve("api=dev").unwrap_err();
        assert_eq!(partial.code, "INCOMPLETE_SELECTION");
        let missing = &partial.details.unwrap()["missing"];
        assert_eq!(missing["web"]["available"][0], "dev");
        assert_eq!(missing["db"]["requiredBy"][0], "api=dev");
        assert_eq!(default.startup_order, ["db", "api", "web"]);
        assert_eq!(
            default.services["api"].waits_for,
            BTreeSet::from(["db".into()])
        );
        assert_eq!(
            default.services["api"].reads_from,
            BTreeSet::from(["web".into()])
        );
        assert!(default.services["web"].reads_from.contains("api"));
        assert!(default.services["web"].export_inputs.is_empty());
        let stage = catalog.resolve("web=dev,api=stage").unwrap();
        assert_eq!(stage.key(), "api=stage,web=dev");
        assert_eq!(stage.protected, ["api=stage"]);
        assert_eq!(stage.services["api"].ownership, "remote");
        for args in [["api=stage", "api=dev"], ["api=dev", "api=dev"]] {
            assert_eq!(
                Request::explicit(args).unwrap_err().code,
                "SELECTION_CONFLICT"
            );
        }
    }

    #[test]
    fn compatible_with_validates_selected_services_and_suggests_repairs() {
        let config: runtree_protocol::RuntreeConfig = serde_yaml_ng::from_str(
            r#"
version: 1
project: compat
services:
  webapp:
    environments:
      local:
        command: ./web
        env:
          BACKEND: "{{ services.backend.origin }}"
          FUNCTIONS: "{{ services.functions.origin }}"
  backend:
    environments:
      staging:
        url: https://backend-staging.example.test
        compatibleWith: { functions: [staging, local] }
      testing:
        url: https://backend-testing.example.test
        compatibleWith: { functions: [testing, local] }
      local:
        command: ./backend
        dependsOn: [db]
  functions:
    environments:
      staging: { url: https://fn-staging.example.test }
      testing: { url: https://fn-testing.example.test }
      local:
        command: ./functions
        dependsOn: [db]
  db:
    environments:
      staging:
        exports: { host: "127.0.0.1" }
        compatibleWith:
          backend: [staging, local]
          functions: [staging, local]
      testing:
        exports: { host: "127.0.0.1" }
        compatibleWith:
          backend: [testing, local]
          functions: [testing, local]
  payments:
    environments:
      test:
        url: https://pay-test.example.test
        compatibleWith: { db: [staging, testing] }
      live:
        url: https://pay-live.example.test
        compatibleWith: { db: staging }
"#,
        )
        .unwrap();
        config.validate().unwrap();
        let cat = catalog(&config);

        // Remote-only stack does not pull in db and succeeds when aligned.
        let ok_remote = cat
            .resolve("webapp=local,backend=staging,functions=staging")
            .unwrap();
        assert_eq!(ok_remote.services["backend"].compatible_with["functions"], vec!["local", "staging"]);

        // Remote mismatch fails with single-service repair suggestions.
        let remote_err = cat
            .resolve("webapp=local,backend=staging,functions=testing")
            .unwrap_err();
        assert_eq!(remote_err.code, "INCOMPATIBLE_SELECTION");
        let details = remote_err.details.unwrap();
        assert_eq!(details["conflicts"][0]["service"], "backend");
        assert_eq!(details["conflicts"][0]["targetService"], "functions");
        let suggestions: Vec<String> = serde_json::from_value(details["suggestions"].clone()).unwrap();
        assert!(suggestions.contains(&"backend=testing".to_string()));
        assert!(suggestions.contains(&"functions=staging".to_string()));

        // Local backend + db=testing + functions=staging fails via db=testing rule.
        let mixed_err = cat
            .resolve("webapp=local,backend=local,functions=staging,db=testing")
            .unwrap_err();
        assert_eq!(mixed_err.code, "INCOMPATIBLE_SELECTION");
        assert!(mixed_err.message.contains("db=testing"));
        assert!(mixed_err.message.contains("functions=staging"));
        let mixed_sugs: Vec<String> =
            serde_json::from_value(mixed_err.details.unwrap()["suggestions"].clone()).unwrap();
        assert!(mixed_sugs.contains(&"db=staging".to_string()));
        assert!(mixed_sugs.contains(&"functions=testing".to_string()));
        assert!(mixed_sugs.contains(&"functions=local".to_string()));

        // Full local against testing DB succeeds.
        cat.resolve("webapp=local,backend=local,functions=local,db=testing")
            .unwrap();

        // Asymmetric guardrail: payments=live without db is allowed (never pulls db in),
        // but payments=live + db=testing is rejected.
        cat.resolve("payments=live").unwrap();
        assert_eq!(
            cat.resolve("payments=live,db=testing").unwrap_err().code,
            "INCOMPATIBLE_SELECTION"
        );
        cat.resolve("payments=test,db=testing").unwrap();

        // Interactive option compatibility hints for partial selection (backend=local, functions=staging, db unselected).
        let partial: Selections = [
            ("webapp".into(), "local".into()),
            ("backend".into(), "local".into()),
            ("functions".into(), "staging".into()),
        ]
        .into();
        let db_opts = cat.service_option_compatibility(&partial, "db");
        let staging_opt = db_opts.iter().find(|o| o.environment == "staging").unwrap();
        let testing_opt = db_opts.iter().find(|o| o.environment == "testing").unwrap();
        assert!(staging_opt.conflicts.is_empty());
        assert_eq!(testing_opt.conflicts.len(), 1);
        assert_eq!(testing_opt.conflicts[0].target_service, "functions");
    }

    #[test]
    fn lookup_export_path_preserves_flat_dotted_keys_and_walks_nested_values() {
        let mut exports = BTreeMap::new();
        exports.insert("region.bucket".into(), serde_json::json!("flat-bucket"));
        exports.insert(
            "urls".into(),
            serde_json::json!({
                "eu": "https://eu.example.test",
                "regions": ["eu", "us"]
            }),
        );
        assert_eq!(
            lookup_export_path(&exports, "region.bucket"),
            Some(&serde_json::json!("flat-bucket"))
        );
        assert_eq!(
            lookup_export_path(&exports, "urls.eu"),
            Some(&serde_json::json!("https://eu.example.test"))
        );
        assert_eq!(
            lookup_export_path(&exports, "urls.regions.1"),
            Some(&serde_json::json!("us"))
        );
        assert_eq!(lookup_export_path(&exports, "urls.missing"), None);
    }
}
