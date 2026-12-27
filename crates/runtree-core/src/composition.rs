//! Selection is pure: no process inspection, credentials, filesystem reads or port allocation.
mod contexts;
pub(crate) use contexts::ContextInputs;
pub use contexts::{Binding, BindingConflict, Bindings};
mod endpoint;
pub(crate) mod fields;
pub(crate) use fields::{ExportBuffers, ExportTaint, PublishedFields, ValueGraph};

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
    pub contexts: &'a runtree_protocol::Contexts,
    pub verify: &'a BTreeMap<String, runtree_protocol::VerifyCheckConfig>,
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

/// Context-specific flag syntax suggested when a single positional/select token
/// matches a configured preset name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresetHint<'a> {
    /// Suggest `<command> -p <name>[ <suffix>]` (for example `runtree start -p dev --dry-run`).
    Flag { command: &'a str, suffix: &'a str },
    /// Suggest `-p <name>` instead of `--select <name>`.
    ReplaceSelect,
    /// Suggest `--preset-left <name>` or `--preset-right <name>` for `inspect diff`.
    DiffSide { flag: &'a str },
}

impl<'a> Catalog<'a> {
    /// Parses explicit `service=environment` pairs, enriching `INVALID_SELECTION`
    /// with a working preset command when a single bare token exactly matches a
    /// configured preset name.
    pub fn explicit_request<'b>(
        &self,
        args: impl IntoIterator<Item = &'b str>,
        preset_hint: Option<PresetHint<'_>>,
    ) -> RuntreeResult<Request> {
        let items: Vec<&'b str> = args.into_iter().collect();
        if let [single] = items.as_slice()
            && !single.contains('=')
            && self.presets.contains_key(*single)
        {
            let hint = match preset_hint {
                Some(PresetHint::Flag { command, suffix }) if !suffix.is_empty() => format!(
                    "`{single}` is a configured preset. Run `{command} -p {single} {suffix}`, or specify explicit `service=environment` pairs."
                ),
                Some(PresetHint::Flag { command, .. }) => format!(
                    "`{single}` is a configured preset. Run `{command} -p {single}`, or specify explicit `service=environment` pairs."
                ),
                Some(PresetHint::ReplaceSelect) => format!(
                    "`{single}` is a configured preset. Pass `-p {single}` instead of `--select {single}`, or specify explicit `service=environment` pairs."
                ),
                Some(PresetHint::DiffSide { flag }) => format!(
                    "`{single}` is a configured preset. Pass `{flag} {single}` instead of a positional name, or specify explicit `service=environment` pairs."
                ),
                None => format!(
                    "`{single}` is a configured preset. Pass `-p {single}`, or specify explicit `service=environment` pairs."
                ),
            };
            return Err(invalid(
                "INVALID_SELECTION",
                format!("Expected service=environment, got `{single}`"),
            )
            .with_detail("matchedPreset", Value::String((*single).into()))
            .with_hint(hint));
        }
        Request::explicit(items)
    }
}

impl Request {
    pub fn explicit<'a>(args: impl IntoIterator<Item = &'a str>) -> RuntreeResult<Self> {
        Self::parse_pairs(args).map(Self::Explicit)
    }

    pub(crate) fn parse_pairs<'a>(
        args: impl IntoIterator<Item = &'a str>,
    ) -> RuntreeResult<Selections> {
        let mut selections = Selections::new();
        for arg in args {
            let Some((id, name)) = arg.split_once('=').filter(|(id, name)| {
                runtree_protocol::is_valid_identifier(id)
                    && runtree_protocol::is_valid_identifier(name)
            }) else {
                let hint = if arg.contains(',') || arg.chars().any(char::is_whitespace) {
                    "Pass each `service=environment` pair as a separate space-separated argument (for example `api=local db=local`), not comma-separated or quoted together."
                } else {
                    "Specify each choice as service=environment, even for a service with one environment."
                };
                return Err(invalid(
                    "INVALID_SELECTION",
                    format!("Expected service=environment, got `{arg}`"),
                )
                .with_hint(hint));
            };
            if selections.insert(id.into(), name.into()).is_some() {
                return Err(invalid(
                    "SELECTION_CONFLICT",
                    format!("Service `{id}` was selected more than once"),
                )
                .with_hint("Select exactly one environment per service."));
            }
        }
        Ok(selections)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Composition {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub contexts: Bindings,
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
    pub(crate) values: Box<ValueGraph>,
    #[serde(skip)]
    pub(crate) endpoints: BTreeMap<String, String>,
}

struct ValuePlan {
    steps: ValueGraph,
    value_order: Vec<String>,
    endpoints: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ValueStep {
    Environment(String),
    Variable(String, &'static str, String),
    Export {
        id: String,
        key: String,
        source: Value,
        name: bool,
    },
    Endpoint(String),
}

impl ValueStep {
    pub(crate) fn service(&self) -> &String {
        match self {
            Self::Environment(id)
            | Self::Variable(id, ..)
            | Self::Export { id, .. }
            | Self::Endpoint(id) => id,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum TemplatePlanError {
    Syntax {
        field: String,
        err: crate::template::TemplateSyntaxError,
    },
    DisallowedNull {
        field: String,
    },
}

impl TemplatePlanError {
    fn to_runtree_error(&self) -> RuntreeError {
        match self {
            Self::Syntax { field, err } => err.clone().into_runtree_error(field),
            Self::DisallowedNull { field } => RuntreeError::new(
                "TEMPLATE_INVALID",
                format!(
                    "{field}: `?? null` is only valid as a standalone value in `env`, `envJson`, `exports` or patches"
                ),
                ExitCode::InvalidArgs,
            )
            .with_detail("field", field.clone().into())
            .with_hint(
                "Provide a string fallback (for example `?? \"\"` or `?? \"https://fallback.example.test\"`) when embedding inside text or commands.",
            ),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GatedContextRead {
    /// Preceding optional peers in a `??` chain; active iff none of these peers are selected.
    pub guarded_by: BTreeSet<String>,
    pub reference: String,
    pub field: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GatedServiceRead {
    /// Preceding optional peers in a `??` chain; active iff none of these peers are selected.
    pub guarded_by: BTreeSet<String>,
    pub service: String,
    pub field: String,
    pub export_key: Option<String>,
    pub before_launch: bool,
}

/// Static relationships only. A declared managed process may be reused at
/// launch; determining that requires runtime inspection.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServicePlan {
    pub ownership: &'static str,
    pub scope: runtree_protocol::ServiceScope,
    pub reuse_external_declared: bool,
    pub waits_for: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub requires: BTreeSet<String>,
    pub reads_from: BTreeSet<String>,
    /// Peer services referenced optionally (`{{ services.<id>?.<prop> ?? ... }}`).
    /// Never requires selection, never auto-adds, and never serializes startup.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub optional_reads: BTreeSet<String>,
    /// Declaration sites for optional peer references (for load-time validation and sharing audits).
    #[serde(skip)]
    optional_read_sites: BTreeMap<String, BTreeSet<String>>,
    /// Optional export declaration sites for validating export names against candidate/selected envs.
    #[serde(skip)]
    optional_export_reads: BTreeMap<(String, String), String>,
    /// Optional export providers read before launch (promoted into `export_inputs` if selected).
    #[serde(skip)]
    optional_export_inputs: BTreeSet<String>,
    /// Fallback context reads guarded by preceding optional peers in a `??` chain.
    #[serde(skip)]
    gated_context_reads: Vec<GatedContextRead>,
    /// Fallback required service reads guarded by preceding optional peers in a `??` chain.
    #[serde(skip)]
    gated_service_reads: Vec<GatedServiceRead>,
    /// Syntax or placement errors inside `{{ ... }}` templates surfaced on load.
    #[serde(skip)]
    template_errors: Vec<TemplatePlanError>,
    /// Subset of reads that must be resolved before computing this service's values.
    pub export_inputs: BTreeSet<String>,
    /// Declaration sites for checking public names before any service inputs run.
    #[serde(skip)]
    export_reads: BTreeMap<(String, String), String>,
    /// Declaration sites reading worktree-varying templates (`worktree.slug`, `dbSlug`, `slot`, `branch`, `path`, `dataDir`).
    #[serde(skip)]
    worktree_read_sites: BTreeSet<String>,
    /// Declaration sites reading `worktree.dataDir` specifically (disallowed in repository scope).
    #[serde(skip)]
    worktree_data_dir_read_sites: BTreeSet<String>,
    /// Declaration sites reading `run.id` / `run.dir`.
    #[serde(skip)]
    run_id_read_sites: BTreeSet<String>,
    /// Declaration sites reading `run.dir` specifically (disallowed in worktree/repository scope).
    #[serde(skip)]
    run_dir_read_sites: BTreeSet<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub context_reads: BTreeMap<String, BTreeSet<String>>,
    pub task_requires: BTreeSet<String>,
    /// Peer -> declaration sites, without resolved values or command text.
    pub requirements: BTreeMap<String, RequirementFields>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub compatible_with: BTreeMap<String, Vec<String>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RequirementFields {
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub reads_from: BTreeSet<String>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub waits_for: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub requires: BTreeSet<String>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub task_requires: BTreeSet<String>,
}

impl RequirementFields {
    fn paths(&self) -> impl Iterator<Item = &String> {
        self.reads_from
            .iter()
            .chain(&self.waits_for)
            .chain(&self.requires)
            .chain(&self.task_requires)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompatibilityConflict {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub binding: Option<BindingConflict>,
    pub service: String,
    pub environment: String,
    pub target_service: String,
    pub target_environment: String,
    pub allowed: Vec<String>,
}

impl CompatibilityConflict {
    pub fn describe(&self) -> String {
        if let Some(b) = &self.binding {
            return format!(
                "{}={} binds {} to {}, but {}={} binds it to {}",
                self.service,
                self.environment,
                b.context,
                b.record,
                self.target_service,
                self.target_environment,
                b.target_record
            );
        }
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
    pub additionally_requires: BTreeSet<String>,
    pub protected: bool,
}

impl OptionCompatibility {
    pub fn label(&self) -> String {
        let mut label = self.environment.clone();
        if self.protected {
            label.push_str(" (Requires confirmation)");
        }
        if !self.additionally_requires.is_empty() {
            label.push_str(&format!(
                " (requires {})",
                self.additionally_requires
                    .iter()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        label
    }
}

/// Resolves an export reference path such as `urls` or `urls.eu`, preferring exact
/// top-level keys (preserving flat dotted names like `region.bucket`) before walking
/// nested JSON objects and numeric array indices.
pub fn lookup_export_path<'a>(
    exports: &'a BTreeMap<String, Value>,
    path: &str,
) -> Option<&'a Value> {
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
    pub fn export_reads(&self) -> &BTreeMap<(String, String), String> {
        &self.export_reads
    }

    pub fn optional_read_sites(&self) -> &BTreeMap<String, BTreeSet<String>> {
        &self.optional_read_sites
    }

    pub fn optional_export_reads(&self) -> &BTreeMap<(String, String), String> {
        &self.optional_export_reads
    }

    pub fn worktree_read_sites(&self) -> &BTreeSet<String> {
        &self.worktree_read_sites
    }

    pub fn run_id_read_sites(&self) -> &BTreeSet<String> {
        &self.run_id_read_sites
    }

    /// Returns all unconditional and fallback-gated context reads declared by this plan.
    pub fn all_context_reads(&self) -> BTreeMap<String, BTreeSet<String>> {
        let mut reads = self.context_reads.clone();
        for gated in &self.gated_context_reads {
            reads
                .entry(gated.reference.clone())
                .or_default()
                .insert(gated.field.clone());
        }
        reads
    }

    /// Returns context reads that are active for `selections` (unconditional reads plus
    /// fallback reads whose preceding optional peers are all absent).
    pub fn active_context_reads(
        &self,
        selections: &Selections,
    ) -> BTreeMap<String, BTreeSet<String>> {
        let mut reads = self.context_reads.clone();
        for gated in &self.gated_context_reads {
            if gated.guarded_by.iter().all(|p| !selections.contains_key(p)) {
                reads
                    .entry(gated.reference.clone())
                    .or_default()
                    .insert(gated.field.clone());
            }
        }
        reads
    }

    /// Returns peer requirements that are active for `selections` (unconditional requirements
    /// plus fallback service reads whose preceding optional peers are all absent).
    pub fn active_requirements(
        &self,
        selections: &Selections,
    ) -> BTreeMap<String, RequirementFields> {
        let mut reqs = self.requirements.clone();
        for gated in &self.gated_service_reads {
            if gated.guarded_by.iter().all(|p| !selections.contains_key(p)) {
                reqs.entry(gated.service.clone())
                    .or_default()
                    .reads_from
                    .insert(gated.field.clone());
            }
        }
        reqs
    }

    fn materialize_gated(&mut self, selections: &Selections) {
        let active_contexts: Vec<(String, String)> = self
            .gated_context_reads
            .iter()
            .filter(|g| g.guarded_by.iter().all(|p| !selections.contains_key(p)))
            .map(|g| (g.reference.clone(), g.field.clone()))
            .collect();
        for (reference, field) in active_contexts {
            self.context_reads
                .entry(reference)
                .or_default()
                .insert(field);
        }
        let active_services: Vec<GatedServiceRead> = self
            .gated_service_reads
            .iter()
            .filter(|g| g.guarded_by.iter().all(|p| !selections.contains_key(p)))
            .cloned()
            .collect();
        for gated in active_services {
            self.read(&gated.service, &gated.field);
            if let Some(export_key) = gated.export_key {
                self.export_reads
                    .entry((gated.service.clone(), export_key))
                    .or_insert_with(|| gated.field.clone());
                if gated.before_launch {
                    self.export_inputs.insert(gated.service);
                }
            }
        }
    }

    fn required(&self) -> impl Iterator<Item = &String> {
        self.requirements.keys()
    }

    fn read(&mut self, peer: &str, path: &str) {
        self.reads_from.insert(peer.into());
        self.requirements
            .entry(peer.into())
            .or_default()
            .reads_from
            .insert(path.into());
    }

    fn references(&mut self, text: &str, path: &str, before_launch: bool, allow_null: bool) {
        use crate::template::{CoalesceTerm, exact_standalone_expr, parse_expr, scan_templates};
        let is_standalone = exact_standalone_expr(text).is_some();
        for span in scan_templates(text) {
            let inner = span.inner.trim();
            let expr = match parse_expr(inner) {
                Ok(e) => e,
                Err(err) => {
                    self.template_errors.push(TemplatePlanError::Syntax {
                        field: path.into(),
                        err,
                    });
                    continue;
                }
            };
            if expr.has_null_fallback() && (!is_standalone || !allow_null) {
                self.template_errors
                    .push(TemplatePlanError::DisallowedNull { field: path.into() });
            }
            let mut preceding_optional = BTreeSet::<String>::new();
            for term in expr.terms() {
                match term {
                    CoalesceTerm::ContextRef(reference) => {
                        if preceding_optional.is_empty() {
                            self.context_reads
                                .entry(reference.clone())
                                .or_default()
                                .insert(path.into());
                        } else {
                            self.gated_context_reads.push(GatedContextRead {
                                guarded_by: preceding_optional.clone(),
                                reference: reference.clone(),
                                field: path.into(),
                            });
                        }
                    }
                    CoalesceTerm::ServiceRef(svc_ref) => {
                        if svc_ref.optional {
                            self.optional_reads.insert(svc_ref.service.clone());
                            self.optional_read_sites
                                .entry(svc_ref.service.clone())
                                .or_default()
                                .insert(path.into());
                            if let Some(export_key) = svc_ref.export_key() {
                                self.optional_export_reads
                                    .entry((svc_ref.service.clone(), export_key.into()))
                                    .or_insert_with(|| path.into());
                                if before_launch {
                                    self.optional_export_inputs.insert(svc_ref.service.clone());
                                }
                            }
                            preceding_optional.insert(svc_ref.service.clone());
                        } else if preceding_optional.is_empty() {
                            self.read(&svc_ref.service, path);
                            if let Some(export_key) = svc_ref.export_key() {
                                self.export_reads
                                    .entry((svc_ref.service.clone(), export_key.into()))
                                    .or_insert_with(|| path.into());
                                if before_launch {
                                    self.export_inputs.insert(svc_ref.service.clone());
                                }
                            }
                        } else {
                            self.gated_service_reads.push(GatedServiceRead {
                                guarded_by: preceding_optional.clone(),
                                service: svc_ref.service.clone(),
                                field: path.into(),
                                export_key: svc_ref.export_key().map(str::to_owned),
                                before_launch,
                            });
                        }
                    }
                    CoalesceTerm::Other(other) => {
                        if crate::template::is_worktree_varying_builtin(other) {
                            self.worktree_read_sites.insert(path.into());
                            if other == "worktree.dataDir" {
                                self.worktree_data_dir_read_sites.insert(path.into());
                            }
                        } else if crate::template::is_run_varying_builtin(other) {
                            self.run_id_read_sites.insert(path.into());
                            if other == "run.dir" {
                                self.run_dir_read_sites.insert(path.into());
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    // Visit only fields with template support. Application payload keys may
    // themselves be sensitive, so identify nested members by position.
    fn scan(
        &mut self,
        value: &Value,
        path: &str,
        before_launch: bool,
        keys: bool,
        allow_null: bool,
    ) {
        match value {
            Value::String(text) => self.references(text, path, before_launch, allow_null),
            Value::Array(values) => {
                for (i, child) in values.iter().enumerate() {
                    self.scan(
                        child,
                        &format!("{path}[{i}]"),
                        before_launch,
                        keys,
                        allow_null,
                    );
                }
            }
            Value::Object(map) => {
                for (i, (key, child)) in map.iter().enumerate() {
                    let member = format!("{path}/~k{i}");
                    if keys {
                        self.references(key, &format!("{member}/~name"), before_launch, false);
                    }
                    self.scan(child, &member, before_launch, keys, allow_null);
                }
            }
            _ => {}
        }
    }

    fn field(&mut self, name: &str, value: &Value, prefix: &str, before_launch: bool) {
        let path = format!("{prefix}.{name}");
        let keys = matches!(
            name,
            "exports" | "exportsPatch" | "envJson" | "envJsonPatch"
        );
        let allow_null = keys || name == "env";
        if name == "links"
            && let Some(map) = value.as_object()
        {
            for (key, child) in map {
                let target = format!("{path}.{key}");
                if let Some(obj) = child.as_object() {
                    for field in ["url", "label"] {
                        if let Some(text) = obj.get(field).and_then(Value::as_str) {
                            self.references(
                                text,
                                &format!("{target}.{field}"),
                                before_launch,
                                false,
                            );
                        }
                    }
                    if let Some(query) = obj.get("query").and_then(Value::as_object) {
                        for (param, val) in query {
                            if let Some(text) = val.as_str() {
                                self.references(
                                    text,
                                    &format!("{target}.query.{param}"),
                                    before_launch,
                                    false,
                                );
                            }
                        }
                    }
                } else {
                    self.scan(child, &target, before_launch, false, false);
                }
            }
        } else if name == "envFiles"
            && let Some(items) = value.as_array()
        {
            for (i, item) in items.iter().enumerate() {
                let target = format!("{path}[{i}]");
                if let Some(text) = item.get("path").and_then(Value::as_str) {
                    self.references(text, &format!("{target}.path"), before_launch, false);
                } else {
                    self.scan(item, &target, before_launch, false, false);
                }
            }
        } else if (keys || name == "env" || name == "headers" || name == "responseHeaders")
            && let Some(map) = value.as_object()
        {
            for (key, child) in map {
                self.scan(
                    child,
                    &format!("{path}.{key}"),
                    before_launch,
                    keys,
                    allow_null,
                );
            }
        } else {
            self.scan(value, &path, before_launch, false, false);
        }
    }

    fn probe(&mut self, value: &mut Value, prefix: &str, before_launch: bool) {
        if let Some(peer) = value.get("envFrom").and_then(Value::as_str) {
            self.read(peer, &format!("{prefix}.envFrom"));
        }
        template_fields(value);
        if let Some(fields) = value.as_object() {
            for (name, field) in fields {
                self.field(name, field, prefix, before_launch);
            }
        }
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

    pub fn resolved_endpoint(&self, id: &str) -> Option<&str> {
        self.endpoints.get(id).map(String::as_str)
    }

    /// Groups managed (process-launching) services into parallel topological launch waves
    /// based on `waits_for` (`dependsOn`). Non-process providers (`remote`, `configuration`)
    /// are excluded from launch waves.
    pub fn launch_waves(&self) -> Vec<Vec<String>> {
        let managed: BTreeSet<&str> = self
            .services
            .iter()
            .filter(|(_, s)| !matches!(s.ownership, "remote" | "configuration"))
            .map(|(id, _)| id.as_str())
            .collect();
        if managed.is_empty() {
            return Vec::new();
        }
        let mut remaining = managed.clone();
        let mut placed: BTreeSet<&str> = BTreeSet::new();
        let mut waves = Vec::new();
        while !remaining.is_empty() {
            let mut wave: Vec<String> = remaining
                .iter()
                .copied()
                .filter(|id| {
                    self.services[*id]
                        .waits_for
                        .iter()
                        .filter(|dep| managed.contains(dep.as_str()))
                        .all(|dep| placed.contains(dep.as_str()))
                })
                .map(str::to_owned)
                .collect();
            if wave.is_empty() {
                wave = remaining.iter().map(|s| (*s).to_owned()).collect();
            }
            for id in &wave {
                remaining.remove(id.as_str());
                if let Some((key, _)) = self.services.get_key_value(id) {
                    placed.insert(key.as_str());
                }
            }
            waves.push(wave);
        }
        waves
    }

    pub fn non_process_services(&self) -> Vec<(&str, &str)> {
        self.services
            .iter()
            .filter(|(_, s)| matches!(s.ownership, "remote" | "configuration"))
            .map(|(id, s)| (id.as_str(), s.ownership))
            .collect()
    }

    pub fn format_launch_waves(&self) -> String {
        let waves = self.launch_waves();
        if waves.is_empty() {
            return "No processes to start".into();
        }
        if waves.len() == 1 {
            let joined = waves[0].join(", ");
            if waves[0].len() > 1 {
                format!("{joined} (parallel)")
            } else {
                joined
            }
        } else {
            waves
                .iter()
                .map(|w| {
                    if w.len() > 1 {
                        format!("[{}]", w.join(", "))
                    } else {
                        w[0].clone()
                    }
                })
                .collect::<Vec<_>>()
                .join(" → ")
        }
    }
}

fn invalid(code: &str, message: String) -> RuntreeError {
    RuntreeError::new(code, message, ExitCode::InvalidArgs)
        .with_hint("Run `runtree start -i` to inspect services and environments.")
}

pub(crate) static VARIABLE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:\{\{\s*env\.|\$\{)([A-Za-z_][A-Za-z0-9_]*)").unwrap());

pub(crate) fn expr_uses_runtime_value(expr: &crate::template::TemplateExpr) -> bool {
    use crate::template::CoalesceTerm;
    expr.terms().iter().any(|term| match term {
        CoalesceTerm::ServiceRef(_) => true,
        CoalesceTerm::Other(other) => {
            other.starts_with("ports.")
                || matches!(
                    other.as_str(),
                    "environment"
                        | "origin"
                        | "wsOrigin"
                        | "url"
                        | "localUrl"
                        | "publicUrl"
                        | "hostname"
                        | "port"
                        | "internalUrl"
                )
        }
        _ => false,
    })
}

pub(crate) fn task_uses_runtime_template(task: &TaskConfig) -> bool {
    let mut fields = serde_json::to_value(task).unwrap();
    template_fields(&mut fields);
    if task.interpolate
        && let Some(check) = &task.check
    {
        fields["check"] = Value::String(check.expanded().command);
    }
    let mut texts = Vec::new();
    collect_json_strings(&fields, &mut texts);
    texts.iter().any(|text| {
        crate::template::scan_templates(text)
            .into_iter()
            .any(|span| {
                crate::template::parse_expr(span.inner)
                    .is_ok_and(|expr| expr_uses_runtime_value(&expr))
            })
    })
}

// Inspect only interpolated fields of a task or probe. Descriptions, working
// directories and literal script payloads do not declare providers.
fn template_fields(fields: &mut Value) {
    if let Some(fields) = fields.as_object_mut() {
        let interpolate = fields.get("interpolate") != Some(&Value::Bool(false));
        fields.retain(|name, _| match name.as_str() {
            "command" | "body" | "tcpSend" | "tcpExpect" => interpolate,
            "env" | "envJson" | "envJsonPatch" | "envFiles" | "tcp" | "http" | "headers"
            | "responseHeaders" | "bodyContains" | "bodyNotContains" | "json" => true,
            _ => false,
        });
    }
}

fn collect_json_strings(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::String(s) => out.push(s.clone()),
        Value::Array(items) => {
            for item in items {
                collect_json_strings(item, out);
            }
        }
        Value::Object(map) => {
            for (k, v) in map {
                out.push(k.clone());
                collect_json_strings(v, out);
            }
        }
        _ => {}
    }
}

pub(crate) fn check_services(check: &runtree_protocol::VerifyCheckConfig) -> BTreeSet<String> {
    let mut plan = ServicePlan::default();
    plan.probe(&mut serde_json::to_value(check).unwrap(), "verify", false);
    plan.reads_from
}

pub(crate) fn check_plan_for_selection(
    check: &runtree_protocol::VerifyCheckConfig,
    prefix: &str,
    selections: &Selections,
) -> ServicePlan {
    let mut plan = ServicePlan::default();
    plan.probe(&mut serde_json::to_value(check).unwrap(), prefix, false);
    plan.materialize_gated(selections);
    plan
}

pub(crate) fn check_related_services(
    check: &runtree_protocol::VerifyCheckConfig,
    selections: &Selections,
) -> BTreeSet<String> {
    let plan = check_plan_for_selection(check, "verify", selections);
    let mut related = plan.reads_from;
    for opt in plan.optional_reads {
        if selections.contains_key(&opt) {
            related.insert(opt);
        }
    }
    related
}

pub fn applicable_prerequisite_count(
    config: &runtree_protocol::RuntreeConfig,
    plan: &Composition,
) -> usize {
    let selected_env_names: BTreeSet<&str> = plan.selections.values().map(String::as_str).collect();
    let root_count = config
        .prerequisites
        .values()
        .filter(|p| {
            p.environments.is_empty()
                || p.environments
                    .iter()
                    .any(|e| selected_env_names.contains(e.as_str()))
        })
        .count();
    let env_count: usize = plan
        .selections
        .keys()
        .map(|id| plan.environment(&config.services, id).prerequisites.len())
        .sum();
    root_count + env_count
}

pub fn applicable_verify_count(
    config: &runtree_protocol::RuntreeConfig,
    plan: &Composition,
) -> usize {
    let env_checks: usize = plan
        .selections
        .keys()
        .map(|id| plan.environment(&config.services, id).verify.len())
        .sum();
    let root_checks = config
        .verify
        .values()
        .filter(|chk| {
            check_plan_for_selection(chk, "verify", &plan.selections)
                .reads_from
                .iter()
                .all(|svc| plan.selections.contains_key(svc))
        })
        .count();
    env_checks + root_checks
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
        contexts: &config.contexts,
        verify: &config.verify,
        services: &config.services,
        presets: &config.presets,
        default_preset: config.default_preset.as_deref(),
        tasks: &config.tasks,
    }
}

// Exact dotted names take precedence. Patches, computed member names and
// interpolated values can change the shape; leave those to value resolution.
pub(crate) fn may_export(env: &EnvironmentConfig, property: &str) -> bool {
    lookup_export_path(&env.exports, property).is_some()
        || env.exports.iter().any(|(key, value)| {
            property
                .strip_prefix(key)
                .is_some_and(|suffix| suffix.starts_with('.'))
                && (env.exports_patch.contains_key(key)
                    || runtree_protocol::has_interpolation(&value.to_string()))
        })
}

fn site_excluded_for_service_scope(
    site: &str,
    subject: &str,
    prepare_only_tasks: &BTreeSet<&str>,
) -> bool {
    if site
        .strip_prefix(subject)
        .is_some_and(|rest| rest.starts_with(".verify."))
    {
        return true;
    }
    if let Some(rest) = site.strip_prefix("tasks.") {
        let task_id = rest.split('.').next().unwrap_or("");
        if prepare_only_tasks.contains(task_id) {
            return true;
        }
    }
    false
}

fn check_scratch_scope_variance(
    subject: &str,
    scope: runtree_protocol::ServiceScope,
    plan: &ServicePlan,
    prepare_only_tasks: &BTreeSet<&str>,
) -> RuntreeResult<()> {
    if scope != runtree_protocol::ServiceScope::Run
        && let Some(field) = plan
            .run_dir_read_sites
            .iter()
            .find(|site| !site_excluded_for_service_scope(site, subject, prepare_only_tasks))
    {
        return Err(RuntreeError::new(
            "SHARED_SCOPE_VARIANCE",
            format!(
                "{subject} uses `{field}` referencing `{{{{ run.dir }}}}`, which is only valid in `scope: run`"
            ),
            ExitCode::InvalidArgs,
        )
        .with_detail("field", field.clone().into())
        .with_detail("template", "run.dir".into())
        .with_hint(
            "Use `{{ worktree.dataDir }}` for `scope: worktree`, switch to `scope: run`, or remove `{{ run.dir }}`.",
        ));
    }
    if scope == runtree_protocol::ServiceScope::Repository
        && let Some(field) = plan
            .worktree_data_dir_read_sites
            .iter()
            .find(|site| !site_excluded_for_service_scope(site, subject, prepare_only_tasks))
    {
        return Err(RuntreeError::new(
            "SHARED_SCOPE_VARIANCE",
            format!(
                "{subject} uses `{field}` referencing `{{{{ worktree.dataDir }}}}`, which is not allowed in `scope: repository`"
            ),
            ExitCode::InvalidArgs,
        )
        .with_detail("field", field.clone().into())
        .with_detail("template", "worktree.dataDir".into())
        .with_hint(
            "Switch to `scope: worktree` (or `scope: run`), or remove `{{ worktree.dataDir }}` from repository-scoped definitions.",
        ));
    }
    Ok(())
}

pub(crate) fn validate_references(config: &runtree_protocol::RuntreeConfig) -> RuntreeResult<()> {
    let catalog = catalog(config);
    let empty_prepare = BTreeSet::new();
    for (id, service) in &config.services {
        for (name, env) in &service.environments {
            let plan = catalog.service_plan(id, name, env);
            catalog.check_references(&plan, None)?;
            let lifecycle_hooks: BTreeSet<&str> = env
                .before_start
                .iter()
                .chain(&env.after_ready)
                .chain(&env.before_stop)
                .chain(&env.after_stop)
                .map(String::as_str)
                .collect();
            let prepare_only: BTreeSet<&str> = env
                .prepare
                .iter()
                .map(String::as_str)
                .filter(|t| !lifecycle_hooks.contains(t))
                .collect();
            check_scratch_scope_variance(
                &format!("services.{id}.environments.{name}"),
                env.scope,
                &plan,
                &prepare_only,
            )?;
        }
    }
    for (id, verify) in &config.verify {
        let mut plan = ServicePlan::default();
        plan.probe(
            &mut serde_json::to_value(verify).unwrap(),
            &format!("verify.{id}"),
            false,
        );
        catalog.check_references(&plan, None)?;
    }
    for (id, task) in &config.tasks {
        let mut plan = ServicePlan::default();
        plan.task(id, task);
        catalog.check_references(&plan, None)?;
        check_scratch_scope_variance(&format!("tasks.{id}"), task.scope, &plan, &empty_prepare)?;
    }
    Ok(())
}

impl ServicePlan {
    fn task(&mut self, id: &str, task: &runtree_protocol::TaskConfig) {
        let prefix = format!("tasks.{id}");
        if task.interpolate
            && let Some(check) = &task.check
        {
            let path = match check {
                runtree_protocol::TaskCheckConfig::Command(_) => "check",
                _ => "check.command",
            };
            self.references(
                &check.expanded().command,
                &format!("{prefix}.{path}"),
                false,
                false,
            );
        }
        self.probe(&mut serde_json::to_value(task).unwrap(), &prefix, false);
    }
}

impl Catalog<'_> {
    fn check_references(
        &self,
        plan: &ServicePlan,
        selections: Option<&Selections>,
    ) -> RuntreeResult<()> {
        if let Some(err) = plan.template_errors.first() {
            return Err(err.to_runtree_error());
        }
        if selections.is_none() {
            self.check_context_reads(&plan.all_context_reads(), None)?;
        }
        for (dep, reasons) in &plan.requirements {
            if !self.services.contains_key(dep) {
                let field = reasons.paths().next().unwrap();
                return Err(invalid(
                    "SERVICE_NOT_FOUND",
                    format!("{field} references unknown service `{dep}`"),
                )
                .with_detail("field", field.clone().into())
                .with_detail("service", dep.clone().into())
                .with_detail(
                    "available",
                    serde_json::json!(self.services.keys().collect::<Vec<_>>()),
                )
                .with_hint("Correct the service ID or declare the provider under services."));
            }
        }
        if selections.is_none() {
            for gated in &plan.gated_service_reads {
                if !self.services.contains_key(&gated.service) {
                    return Err(invalid(
                        "SERVICE_NOT_FOUND",
                        format!(
                            "{} references unknown service `{}`",
                            gated.field, gated.service
                        ),
                    )
                    .with_detail("field", gated.field.clone().into())
                    .with_detail("service", gated.service.clone().into())
                    .with_detail(
                        "available",
                        serde_json::json!(self.services.keys().collect::<Vec<_>>()),
                    )
                    .with_hint("Correct the service ID or declare the provider under services."));
                }
                if let Some(ref key) = gated.export_key {
                    let environments = &self.services[&gated.service].environments;
                    if !environments.values().any(|env| may_export(env, key)) {
                        let available: BTreeSet<_> = environments
                            .values()
                            .flat_map(|env| env.exports.keys())
                            .collect();
                        let property = format!("services.{}.exports.{key}", gated.service);
                        return Err(invalid("SERVICE_PROPERTY_UNAVAILABLE", format!("{} references unavailable `{property}`", gated.field))
                            .with_detail("field", gated.field.clone().into())
                            .with_detail("property", property.into())
                            .with_detail("available", serde_json::json!(available))
                            .with_hint(format!("Check the declared exports under services.{}.environments. Only exported values are visible to other services.", gated.service)));
                    }
                }
            }
        }
        for (dep, sites) in &plan.optional_read_sites {
            if !self.services.contains_key(dep) {
                let field = sites.iter().next().unwrap();
                return Err(invalid(
                    "SERVICE_NOT_FOUND",
                    format!("{field} references unknown service `{dep}`"),
                )
                .with_detail("field", field.clone().into())
                .with_detail("service", dep.clone().into())
                .with_detail(
                    "available",
                    serde_json::json!(self.services.keys().collect::<Vec<_>>()),
                )
                .with_hint("Correct the service ID or declare the provider under services."));
            }
        }
        for ((dep, key), field) in &plan.export_reads {
            let environments = &self.services[dep].environments;
            let selected = selections.and_then(|pairs| pairs.get(dep));
            let candidates = environments
                .iter()
                .filter(|(name, _)| selected.is_none_or(|s| s == *name));
            if !candidates.clone().any(|(_, env)| may_export(env, key)) {
                let available: BTreeSet<_> =
                    candidates.flat_map(|(_, env)| env.exports.keys()).collect();
                let property = format!("services.{dep}.exports.{key}");
                return Err(invalid("SERVICE_PROPERTY_UNAVAILABLE", format!("{field} references unavailable `{property}`"))
                    .with_detail("field", field.clone().into())
                    .with_detail("property", property.into())
                    .with_detail("available", serde_json::json!(available))
                    .with_hint(format!("Check the declared exports under services.{dep}.environments. Only exported values are visible to other services.")));
            }
        }
        for ((dep, key), field) in &plan.optional_export_reads {
            let environments = &self.services[dep].environments;
            let selected = selections.and_then(|pairs| pairs.get(dep));
            if selections.is_some() && selected.is_none() {
                // Optional peer is not selected in this composition; fallback applies.
                continue;
            }
            let candidates = environments
                .iter()
                .filter(|(name, _)| selected.is_none_or(|s| s == *name));
            if !candidates.clone().any(|(_, env)| may_export(env, key)) {
                let available: BTreeSet<_> =
                    candidates.flat_map(|(_, env)| env.exports.keys()).collect();
                let property = format!("services.{dep}.exports.{key}");
                return Err(invalid("SERVICE_PROPERTY_UNAVAILABLE", format!("{field} references unavailable `{property}`"))
                    .with_detail("field", field.clone().into())
                    .with_detail("property", property.into())
                    .with_detail("available", serde_json::json!(available))
                    .with_hint(format!("Check the declared exports under services.{dep}.environments. Only exported values are visible to other services.")));
            }
        }
        Ok(())
    }

    // Managed routes and literal endpoints are independent roots. Only derived
    // endpoints introduce graph edges; commands and probes remain consumers.
    fn value_steps(
        &self,
        selections: &Selections,
        contexts: ContextInputs<'_>,
    ) -> RuntreeResult<ValuePlan> {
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
        let mut published = PublishedFields::default();
        for (id, name) in selections {
            let env = self.environment(id, name)?;
            let prefix = format!("services.{id}.environments.{name}");
            let base = format!("{prefix}.envFiles");
            let mut last = BTreeMap::<&str, String>::new();
            let mut add = |path: String,
                           step: ValueStep,
                           texts: Vec<String>,
                           prior: Option<String>,
                           vars: &BTreeMap<&str, String>| {
                let mut deps = BTreeSet::from_iter(prior);
                for text in &texts {
                    for cap in VARIABLE.captures_iter(text) {
                        if cap[0].starts_with('$')
                            && text[..cap.get(0).unwrap().start()].ends_with('$')
                        {
                            continue;
                        }
                        if path != base {
                            deps.insert(vars.get(&cap[1]).unwrap_or(&base).clone());
                        }
                    }
                    for span in crate::template::scan_templates(text) {
                        if let Ok(expr) = crate::template::parse_expr(span.inner) {
                            for term in expr.terms() {
                                match term {
                                    crate::template::CoalesceTerm::ServiceRef(r) => {
                                        if r.optional && !selections.contains_key(&r.service) {
                                            continue;
                                        }
                                        if let Some(export_key) = r.export_key() {
                                            references.push((
                                                path.clone(),
                                                format!(
                                                    "services.{}.exports.{export_key}",
                                                    r.service
                                                ),
                                            ));
                                        } else if let Some(dep) = derived.get(&r.service)
                                            && r.property != "environment"
                                        {
                                            deps.insert(dep.clone());
                                        }
                                        if r.optional {
                                            // Selected optional peer short-circuits remaining fallbacks.
                                            break;
                                        }
                                    }
                                    crate::template::CoalesceTerm::EnvVar(var) if path != base => {
                                        deps.insert(
                                            vars.get(var.as_str()).unwrap_or(&base).clone(),
                                        );
                                    }
                                    crate::template::CoalesceTerm::Other(other)
                                        if matches!(
                                            other.as_str(),
                                            "origin"
                                                | "wsOrigin"
                                                | "url"
                                                | "localUrl"
                                                | "publicUrl"
                                                | "hostname"
                                                | "port"
                                        ) =>
                                    {
                                        if let Some(dep) = derived.get(id) {
                                            deps.insert(dep.clone());
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                }
                graph.insert(path.clone(), deps);
                nodes.insert(path, step);
            };
            if let Some(path) = derived.get(id) {
                add(
                    path.clone(),
                    ValueStep::Endpoint(id.clone()),
                    vec![env.url.clone().unwrap()],
                    None,
                    &last,
                );
            }
            add(
                base.clone(),
                ValueStep::Environment(id.clone()),
                env.env_files.iter().map(|e| e.path().to_string()).collect(),
                None,
                &last,
            );
            // Same-key writes stay ordered; other keys only depend on values
            // visible at the point of interpolation in the original sequence.
            for (phase, key, texts) in env
                .env
                .iter()
                .map(|(k, v)| ("env", k, vec![v.clone()]))
                .chain(env.env_json.iter().map(|(k, v)| {
                    let mut out = Vec::new();
                    collect_json_strings(v, &mut out);
                    ("envJson", k, out)
                }))
                .chain(env.env_json_patch.iter().map(|(k, v)| {
                    let mut out = Vec::new();
                    collect_json_strings(v, &mut out);
                    ("envJsonPatch", k, out)
                }))
            {
                let path = format!("{prefix}.{phase}.{key}");
                add(
                    path.clone(),
                    ValueStep::Variable(id.clone(), phase, key.clone()),
                    texts,
                    Some(last.get(key.as_str()).unwrap_or(&base).clone()),
                    &last,
                );
                last.insert(key, path);
            }
            for (key, value, patch) in env
                .exports
                .iter()
                .map(|(k, v)| (k, v, false))
                .chain(env.exports_patch.iter().map(|(k, v)| (k, v, true)))
            {
                let phase = if patch { "exportsPatch" } else { "exports" };
                published.add(
                    id,
                    key,
                    value,
                    format!("{prefix}.{phase}.{key}"),
                    |path, source, name| {
                        let mut texts = Vec::new();
                        collect_json_strings(&source, &mut texts);
                        let step = ValueStep::Export {
                            id: id.clone(),
                            key: key.clone(),
                            source,
                            name,
                        };
                        add(path, step, texts, None, &last);
                    },
                );
            }
        }
        let steps = ValueGraph {
            nodes,
            edges: graph,
            references,
            published,
        };
        let mut public = BTreeMap::new();
        let mut buffers = ExportBuffers::default();
        let mut done = BTreeSet::new();
        // Resolve public names opportunistically so explain can catch cycles
        // through a computed member. Only URL inputs *must* resolve offline.
        let names: BTreeSet<_> = steps
            .nodes
            .iter()
            .filter_map(|(path, step)| {
                matches!(step, ValueStep::Export { name: true, .. }).then_some(path.clone())
            })
            .collect();
        let secret_exports: BTreeMap<String, Vec<String>> = selections
            .iter()
            .filter_map(|(id, env_name)| {
                self.environment(id, env_name)
                    .ok()
                    .filter(|e| !e.secrets.is_empty())
                    .map(|e| (id.clone(), e.secrets.clone()))
            })
            .collect();
        'plan: loop {
            let (order, edges) = steps.order(selections, &buffers)?;
            let mut early: BTreeSet<_> = derived.values().cloned().collect();
            let mut candidates = names.clone();
            for path in order.iter().rev() {
                if early.contains(path) {
                    early.extend(edges[path].iter().cloned());
                }
                if candidates.contains(path) {
                    candidates.extend(edges[path].iter().cloned());
                }
            }
            for path in &order {
                let required = early.contains(path);
                if done.contains(path)
                    || (!required && (!candidates.contains(path) || !edges[path].is_subset(&done)))
                {
                    continue;
                }
                let step = &steps.nodes[path];
                let id = step.service();
                if matches!(step, ValueStep::Endpoint(_)) {
                    let env = self.environment(id, &selections[id])?;
                    let url = endpoint::resolve(
                        env.url.as_ref().unwrap(),
                        selections,
                        &public,
                        &secret_exports,
                        contexts,
                        path,
                    )?;
                    endpoints.insert(id.clone(), url);
                    done.insert(path.clone());
                    continue;
                }
                if let ValueStep::Export { source, name, .. } = step {
                    let value = if *name {
                        endpoint::render_key(
                            source.as_str().unwrap(),
                            selections,
                            &public,
                            &secret_exports,
                            contexts,
                            path,
                        )
                    } else {
                        endpoint::render(
                            source,
                            selections,
                            &public,
                            &secret_exports,
                            contexts,
                            path,
                        )
                    };
                    if !required && value.is_err() {
                        continue;
                    }
                    let value = value?;
                    done.insert(path.clone());
                    buffers.publish(
                        &steps.published,
                        step,
                        path,
                        public.entry(id.clone()).or_default(),
                        value,
                    )?;
                    if *name {
                        continue 'plan;
                    }
                }
            }
            let value_order = order
                .iter()
                .filter_map(|path| match &steps.nodes[path] {
                    ValueStep::Environment(id) => Some(id.clone()),
                    _ => None,
                })
                .collect();
            return Ok(ValuePlan {
                steps,
                value_order,
                endpoints,
            });
        }
    }

    /// Also available to the editor while the selection is incomplete.
    pub fn service_plan(&self, id: &str, name: &str, env: &EnvironmentConfig) -> ServicePlan {
        let origin = if env.url.is_some() {
            ServiceOrigin::Remote
        } else if env.command.trim().is_empty() {
            ServiceOrigin::Configuration
        } else {
            ServiceOrigin::Runtree
        };
        let prefix = format!("services.{id}.environments.{name}");
        let mut plan = ServicePlan {
            ownership: origin.ownership(env.scope),
            scope: env.scope,
            reuse_external_declared: env.detect.is_some(),
            ..Default::default()
        };
        for (i, peer) in env.depends_on.iter().enumerate() {
            plan.waits_for.insert(peer.clone());
            plan.requirements
                .entry(peer.clone())
                .or_default()
                .waits_for
                .insert(format!("{prefix}.dependsOn[{i}]"));
        }
        for (i, peer) in env.requires.iter().enumerate() {
            plan.requires.insert(peer.clone());
            plan.requirements
                .entry(peer.clone())
                .or_default()
                .requires
                .insert(format!("{prefix}.requires[{i}]"));
        }
        let mut fields = serde_json::to_value(env).unwrap();
        for (name, field) in fields.as_object_mut().unwrap() {
            match name.as_str() {
                "ready" | "health" => plan.probe(field, &format!("{prefix}.{name}"), true),
                "verify" => {
                    for (check, body) in field.as_object_mut().unwrap() {
                        plan.probe(body, &format!("{prefix}.verify.{check}"), false);
                    }
                }
                "splits" => {
                    for (i, split) in field.as_array_mut().into_iter().flatten().enumerate() {
                        plan.probe(split, &format!("{prefix}.splits[{i}]"), true);
                    }
                }
                "logs" => match field {
                    Value::String(_) => plan.field("logs", field, &prefix, false),
                    Value::Object(map) => {
                        let interpolate = map
                            .get("interpolate")
                            .and_then(Value::as_bool)
                            .unwrap_or(true);
                        if interpolate {
                            let logs_prefix = format!("{prefix}.logs");
                            for key in ["command", "stream"] {
                                if let Some(val) = map.get(key) {
                                    plan.field(key, val, &logs_prefix, false);
                                }
                            }
                        }
                    }
                    _ => {}
                },
                "command" | "env" | "envFiles" | "envJson" | "envJsonPatch" | "exports" | "url"
                | "exportsPatch" | "links" => plan.field(name, field, &prefix, true),
                _ => continue,
            }
        }
        // Preparation can read static context records, but no service values.
        for id in &env.prepare {
            if let Some(task) = self.tasks.get(id) {
                plan.task(id, task);
            }
        }
        // Checks and hooks run after resolution, so cannot form a cycle in
        // computed exports.
        for task_id in env
            .before_start
            .iter()
            .chain(&env.after_ready)
            .chain(&env.before_stop)
            .chain(&env.after_stop)
        {
            let Some(task) = self.tasks.get(task_id) else {
                continue;
            };
            let prefix = format!("tasks.{task_id}");
            for (i, peer) in task.depends_on.iter().enumerate() {
                plan.task_requires.insert(peer.clone());
                plan.requirements
                    .entry(peer.clone())
                    .or_default()
                    .task_requires
                    .insert(format!("{prefix}.dependsOn[{i}]"));
            }
            plan.task(task_id, task);
        }
        plan.compatible_with = env
            .compatible_with
            .iter()
            .map(|(target, rule)| {
                let allowed: BTreeSet<String> = rule.to_vec().into_iter().collect();
                (target.clone(), allowed.into_iter().collect())
            })
            .collect();
        plan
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

    /// Collect all protected targets that require confirmation to run `task_id` in `selector`.
    pub fn task_protected(&self, selector: &str, task_id: &str) -> Vec<String> {
        let mut protected = self
            .resolve(selector)
            .map(|p| p.protected)
            .unwrap_or_default();
        if self
            .tasks
            .get(task_id)
            .is_some_and(|t| t.confirm == Some(true))
        {
            let task_label = format!("task:{task_id}");
            if !protected.contains(&task_label) {
                protected.push(task_label);
            }
        }
        protected
    }

    pub fn protected(&self, env: &EnvironmentConfig) -> bool {
        env.confirm
            || env
                .prepare
                .iter()
                .chain(&env.before_start)
                .chain(&env.after_ready)
                .chain(&env.before_stop)
                .chain(&env.after_stop)
                .any(|id| self.tasks.get(id).is_some_and(|t| t.confirm == Some(true)))
            || env.bind.iter().any(|(id, record)| {
                record.as_ref().is_some_and(|name| {
                    self.contexts
                        .get(id)
                        .and_then(|records| records.get(name))
                        .is_some_and(|entry| entry.confirm)
                })
            })
    }

    pub fn protection_sources(&self, env: &EnvironmentConfig) -> Vec<String> {
        let mut sources = Vec::new();
        if env.confirm {
            sources.push("environment".into());
        }
        for id in env
            .prepare
            .iter()
            .chain(&env.before_start)
            .chain(&env.after_ready)
            .chain(&env.before_stop)
            .chain(&env.after_stop)
        {
            if self.tasks.get(id).is_some_and(|t| t.confirm == Some(true)) {
                let label = format!("task:{id}");
                if !sources.contains(&label) {
                    sources.push(label);
                }
            }
        }
        for (id, record) in &env.bind {
            if let Some(name) = record
                && self
                    .contexts
                    .get(id)
                    .and_then(|records| records.get(name))
                    .is_some_and(|entry| entry.confirm)
            {
                sources.push(format!("context:{id}={name}"));
            }
        }
        sources
    }

    pub fn compose(&self, request: &Request) -> RuntreeResult<Composition> {
        self.compose_inner(request, true)
    }

    fn compose_inner(&self, request: &Request, diagnose: bool) -> RuntreeResult<Composition> {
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
            if self.protected(env) {
                protected.push(format!("{id}={name}"));
            }
            for task_id in &env.prepare {
                let task = &self.tasks[task_id];
                if task_uses_runtime_template(task) {
                    return Err(invalid(
                        "INVALID_PREPARATION",
                        format!("tasks.{task_id} requires service values before resolution"),
                    )
                    .with_hint(
                        "`prepare` runs before service inputs resolve; move service-dependent tasks to `beforeStart`, or remove service templates, `envFrom`, and `dependsOn` from this task.",
                    ));
                }
            }
            let mut service = self.service_plan(id, name, env);
            self.check_references(&service, None)?;
            service.materialize_gated(selections);
            for dep in service.required() {
                if selections.contains_key(dep) && self.services.contains_key(dep) {
                    continue;
                }
                let reasons = &service.requirements[dep];
                missing_fields.extend(reasons.paths().cloned());
                missing
                    .entry(dep.clone())
                    .or_default()
                    .insert(format!("{id}={name}"));
            }
            services.insert(id.clone(), service);
        }
        if !missing.is_empty() {
            if !diagnose {
                return Err(invalid("INCOMPLETE_SELECTION", "Missing services".into()));
            }
            return Err(self
                .incomplete(selections, &missing, &services)
                .with_detail("field", serde_json::json!(missing_fields.first()))
                .with_detail("fields", serde_json::json!(missing_fields)));
        }
        let (contexts, mut conflicts) = self.collect_bindings(selections);
        conflicts.extend(self.peer_conflicts(selections));
        if !conflicts.is_empty() {
            return Err(self.incompatible(selections, &conflicts, diagnose));
        }
        let mut checks = vec![];
        if !self.contexts.is_empty() {
            for (id, check) in self.verify {
                let plan = check_plan_for_selection(check, &format!("verify.{id}"), selections);
                if plan.required().all(|dep| selections.contains_key(dep)) {
                    checks.push(plan);
                }
            }
        }
        self.require_contexts(
            services.values().chain(checks.iter()),
            &contexts,
            selections,
        )?;
        let startup_order = ordered(&services, selections, "startup", |s| &s.waits_for)?;
        let ValuePlan {
            steps: values,
            value_order,
            endpoints,
        } = self.value_steps(
            selections,
            ContextInputs {
                definitions: self.contexts,
                bindings: &contexts,
            },
        )?;
        for service in services.values_mut() {
            self.check_references(service, Some(selections))?;
            for dep in &service.optional_export_inputs {
                if selections.contains_key(dep) {
                    service.export_inputs.insert(dep.clone());
                }
            }
        }
        Ok(Composition {
            contexts,
            preset,
            selections: selections.clone(),
            protected,
            startup_order,
            value_order,
            values: Box::new(values),
            endpoints,
            services,
        })
    }

    /// Evaluates peer restrictions and context agreement across selected services.
    /// Ignores unknown or unselected services so partial selections can be inspected live.
    pub fn compatibility_conflicts(&self, selections: &Selections) -> Vec<CompatibilityConflict> {
        let mut conflicts = self.peer_conflicts(selections);
        conflicts.extend(self.collect_bindings(selections).1);
        conflicts
    }

    fn peer_conflicts(&self, selections: &Selections) -> Vec<CompatibilityConflict> {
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
                        binding: None,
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

    /// Evaluate only declared peer constraints and direct requirements. A
    /// candidate can pass these checks and still fail complete composition.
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
            .iter()
            .map(|(env_name, env)| {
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
                    additionally_requires: self
                        .service_plan(service_id, env_name, env)
                        .active_requirements(&trial)
                        .into_keys()
                        .filter(|id| !trial.contains_key(id))
                        .collect(),
                    protected: self.protected(env),
                }
            })
            .collect()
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
                if self.compose_inner(&Request::Explicit(trial), false).is_ok() {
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
        diagnose: bool,
    ) -> RuntreeError {
        if !diagnose {
            return invalid("INCOMPATIBLE_SELECTION", "Conflicting selections".into());
        }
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
        services: &BTreeMap<String, ServicePlan>,
    ) -> RuntreeError {
        let mut details = BTreeMap::new();
        let mut message = String::from("Missing required services:");
        let conflicts = self.compatibility_conflicts(selections);
        let mut blocked = !conflicts.is_empty();
        for (id, required_by) in missing {
            let available: Vec<_> = self.services[id].environments.keys().collect();
            let options = self.service_option_compatibility(selections, id);
            let mut compatible = vec![];
            let mut incompatible = vec![];
            let mut additional = BTreeMap::new();
            let mut protected = vec![];
            let mut choices = vec![];
            let mut rejected = vec![];
            for option in &options {
                let name = &option.environment;
                if option.protected {
                    protected.push(name);
                }
                if !option.additionally_requires.is_empty() {
                    additional.insert(name, &option.additionally_requires);
                }
                if option.conflicts.is_empty() {
                    compatible.push(name);
                    choices.push(format!("{id}={}", option.label()));
                } else {
                    incompatible.push(
                        serde_json::json!({"environment": name, "conflicts": option.conflicts}),
                    );
                    let why = option
                        .conflicts
                        .iter()
                        .map(CompatibilityConflict::describe)
                        .collect::<Vec<_>>()
                        .join("; ");
                    rejected.push(format!("    Incompatible: {id}={name} — {why}"));
                }
            }
            message.push_str(&format!(
                "\n  {id} (required by {})",
                required_by.iter().cloned().collect::<Vec<_>>().join(", ")
            ));
            if choices.is_empty() {
                blocked = true;
                message.push_str("\n    No compatible environment with current selections.");
            } else {
                message.push_str(&format!(
                    "\n    Works with your selection: {}",
                    choices.join(" or ")
                ));
            }
            for line in rejected {
                message.push('\n');
                message.push_str(&line);
            }
            let reasons: BTreeMap<_, _> = services
                .iter()
                .filter_map(|(consumer, plan)| {
                    plan.requirements.get(id).map(|sites| (consumer, sites))
                })
                .collect();
            details.insert(
                id,
                serde_json::json!({"requiredBy": required_by, "available": available,
                    "reasons": reasons, "compatible": compatible, "incompatible": incompatible,
                    "additionalRequirements": additional, "protected": protected}),
            );
        }
        for conflict in &conflicts {
            message.push_str(&format!("\n  Current conflict: {}", conflict.describe()));
        }
        let action = if blocked {
            "Revise conflicting choices"
        } else {
            "Add the missing selections"
        };
        invalid("INCOMPLETE_SELECTION", message)
            .with_detail("missing", serde_json::json!(details))
            .with_detail("conflicts", serde_json::json!(conflicts))
            .with_hint(format!(
                "{action} or run `runtree start -i {}`.",
                selection_key(selections).replace(',', " ")
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requirements_track_distinct_sites_and_hide_payloads() {
        let config = serde_yaml_ng::from_str(
            r#"
version: 1
project: sample
services:
  app:
    environments:
      dev:
        command: ./go
        dependsOn: [api]
        beforeStart: [setup]
        ready: {command: ok, envFrom: api}
        verify:
          inspect: {command: "inspect {{ services.api.environment }}"}
        env: {HOST: "{{ services.api.origin }}"}
        envJson:
          DATA:
            "canary-{{ services.api.environment }}": "{{ services.api.origin }}"
  api:
    environments:
      dev: {url: https://example.test}
tasks:
  setup:
    dependsOn: [api]
    check: "ok {{ services.api.origin }}"
    command: run
"#,
        )
        .unwrap();
        let plan = catalog(&config).resolve("app=dev,api=dev").unwrap();
        let sites = &plan.services["app"].requirements["api"];
        assert_eq!(sites.paths().count(), 8);
        for field in [
            "env.HOST",
            "envJson.DATA/~k0/~name",
            "envJson.DATA/~k0",
            "ready.envFrom",
            "verify.inspect.command",
        ] {
            assert!(
                sites
                    .reads_from
                    .contains(&format!("services.app.environments.dev.{field}"))
            );
        }
        assert!(sites.reads_from.contains("tasks.setup.check"));
        assert!(sites.task_requires.contains("tasks.setup.dependsOn[0]"));
        assert!(
            sites
                .waits_for
                .contains("services.app.environments.dev.dependsOn[0]")
        );
        assert!(!serde_json::to_string(sites).unwrap().contains("canary"));
    }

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
            contexts: &BTreeMap::new(),
            verify: &BTreeMap::new(),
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
        assert_eq!(
            ok_remote.services["backend"].compatible_with["functions"],
            vec!["local", "staging"]
        );

        // Remote mismatch fails with single-service repair suggestions.
        let remote_err = cat
            .resolve("webapp=local,backend=staging,functions=testing")
            .unwrap_err();
        assert_eq!(remote_err.code, "INCOMPATIBLE_SELECTION");
        let details = remote_err.details.unwrap();
        assert_eq!(details["conflicts"][0]["service"], "backend");
        assert_eq!(details["conflicts"][0]["targetService"], "functions");
        let suggestions: Vec<String> =
            serde_json::from_value(details["suggestions"].clone()).unwrap();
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

    #[test]
    fn selection_only_requires_enforces_selection_without_serializing_launch_waves() {
        let config: runtree_protocol::RuntreeConfig = serde_yaml_ng::from_str(
            r#"
version: 1
project: studio
services:
  editor:
    environments:
      local: { command: ./editor, requires: [cutter] }
  cutter:
    environments:
      knife: { command: ./cutter, requires: [editor] }
  db:
    environments:
      local: { command: ./db }
  worker:
    environments:
      local: { command: ./worker, dependsOn: [db] }
  currency:
    environments:
      eur: { exports: { code: EUR } }
  gateway:
    environments:
      hosted: { url: https://gw.example.test }
"#,
        )
        .unwrap();
        config.validate().unwrap();
        let cat = catalog(&config);

        // Selecting cutter alone fails with INCOMPLETE_SELECTION citing requires[0].
        let err = cat.resolve("cutter=knife").unwrap_err();
        assert_eq!(err.code, "INCOMPLETE_SELECTION");
        let details = err.details.unwrap();
        assert!(details["missing"]["editor"].is_object(), "{details:?}");
        let reasons = details["missing"]["editor"]["reasons"].to_string();
        assert!(
            reasons.contains("services.cutter.environments.knife.requires[0]"),
            "{reasons}"
        );

        // Mutual requires succeeds (no startup cycle) and launches in parallel wave,
        // excluding configuration and remote providers from launch waves.
        let plan = cat
            .resolve("cutter=knife,editor=local,currency=eur,gateway=hosted")
            .unwrap();
        assert!(plan.services["cutter"].waits_for.is_empty());
        assert!(plan.services["cutter"].requires.contains("editor"));
        assert!(plan.services["editor"].requires.contains("cutter"));
        assert_eq!(
            plan.launch_waves(),
            vec![vec!["cutter".to_string(), "editor".to_string()]]
        );
        assert_eq!(plan.format_launch_waves(), "cutter, editor (parallel)");
        assert_eq!(
            plan.non_process_services(),
            vec![("currency", "configuration"), ("gateway", "remote")]
        );

        // Mixed parallel + sequential waves: db, cutter, editor start first, then worker.
        let mixed = cat
            .resolve("cutter=knife,editor=local,db=local,worker=local,currency=eur")
            .unwrap();
        assert_eq!(
            mixed.launch_waves(),
            vec![
                vec!["cutter".to_string(), "db".to_string(), "editor".to_string()],
                vec!["worker".to_string()],
            ]
        );
        assert_eq!(mixed.format_launch_waves(), "[cutter, db, editor] → worker");

        // Process-free selection has zero launch waves.
        let no_proc = cat.resolve("currency=eur,gateway=hosted").unwrap();
        assert!(no_proc.launch_waves().is_empty());
        assert_eq!(no_proc.format_launch_waves(), "No processes to start");
    }

    #[test]
    fn gated_fallback_contexts_and_services_endpoint_no_silent_fallback_and_dotted_ids() {
        let config: runtree_protocol::RuntreeConfig = serde_yaml_ng::from_str(
            r#"
version: 1
project: gated-opt
contexts:
  tier:
    staging:
      values:
        webUrl: https://web-staging.example.test
services:
  web:
    environments:
      local:
        command: ./web
        route: true
      exported:
        exports:
          url: https://web-exported.example.test
  db:
    environments:
      staging:
        exports: { host: db.staging }
        bind: { tier: staging }
  api:
    environments:
      local:
        command: ./api
        route: true
        env:
          CORS_ORIGIN: "{{ services.web?.origin ?? contexts.tier.values.webUrl }}"
  gateway:
    environments:
      remote:
        url: "{{ services.web?.exports.url ?? 'https://fallback.example.test' }}"
"#,
        )
        .unwrap();
        config.validate().unwrap();
        validate_references(&config).unwrap();
        let cat = catalog(&config);

        // Decision 2 Option A: when `web` is selected, fallback `contexts.tier` is bypassed!
        let local_pair = cat.resolve("api=local,web=local").unwrap();
        assert!(local_pair.contexts.is_empty());
        assert!(local_pair.services["api"].context_reads.is_empty());

        // When `web` is NOT selected, fallback `contexts.tier` is required.
        let missing_ctx = cat.resolve("api=local").unwrap_err();
        assert_eq!(missing_ctx.code, "INCOMPLETE_SELECTION");
        assert!(
            missing_ctx.message.contains("tier"),
            "{}",
            missing_ctx.message
        );

        // Binding `tier` via `db=staging` satisfies the fallback cleanly.
        let with_db = cat.resolve("api=local,db=staging").unwrap();
        assert!(with_db.contexts.contains_key("tier"));
        assert!(
            with_db.services["api"]
                .context_reads
                .contains_key("contexts.tier.values.webUrl")
        );

        // Endpoint resolution must NOT silently fall back when optional peer `web` IS selected
        // but lacks `exports.url` (`web=local` has no exports).
        let err = cat.resolve("gateway=remote,web=local").unwrap_err();
        assert_eq!(err.code, "SERVICE_PROPERTY_UNAVAILABLE");

        // When `web` is absent, `gateway=remote` uses the literal fallback URL cleanly.
        let gw_only = cat.resolve("gateway=remote").unwrap();
        assert_eq!(
            gw_only.endpoints.get("gateway").map(String::as_str),
            Some("https://fallback.example.test")
        );

        // Dotted service ID containing `.env.` cannot bypass `?? null` restriction in `command`.
        let dotted_bad: runtree_protocol::RuntreeConfig = serde_yaml_ng::from_str(
            r#"
version: 1
project: dotted-null
services:
  web: { environments: { local: { command: ./web } } }
  my.env.svc:
    environments:
      local:
        command: "{{ services.web?.origin ?? null }}"
"#,
        )
        .unwrap();
        dotted_bad.validate().unwrap();
        assert_eq!(
            validate_references(&dotted_bad).unwrap_err().code,
            "TEMPLATE_INVALID"
        );

        // `peer_conflicts` runs before `require_contexts` so incompatible selections report
        // `INCOMPATIBLE_SELECTION` rather than `INCOMPLETE_SELECTION`.
        let conflict_cfg: runtree_protocol::RuntreeConfig = serde_yaml_ng::from_str(
            r#"
version: 1
project: conflict-order
contexts:
  tier:
    dev: { values: { url: https://dev.example.test } }
services:
  a:
    environments:
      dev:
        command: ./a
        compatibleWith: { b: [dev] }
        env: { U: "{{ contexts.tier.values.url }}" }
  b:
    environments:
      dev: { command: ./b, bind: { tier: dev } }
      prod: { command: ./b, bind: { tier: null } }
"#,
        )
        .unwrap();
        conflict_cfg.validate().unwrap();
        let err = catalog(&conflict_cfg).resolve("a=dev,b=prod").unwrap_err();
        assert_eq!(err.code, "INCOMPATIBLE_SELECTION");
    }

    #[test]
    fn parse_pairs_gives_targeted_hint_for_comma_or_whitespace_joined_selections() {
        let comma_err = Request::explicit(["api=local,db=local"]).unwrap_err();
        assert_eq!(comma_err.code, "INVALID_SELECTION");
        let comma_hint = comma_err.hint.unwrap_or_default();
        assert!(
            comma_hint.contains("separate space-separated argument")
                && comma_hint.contains("not comma-separated or quoted together"),
            "unexpected comma hint: {comma_hint}"
        );

        let space_err = Request::explicit(["api=local db=local"]).unwrap_err();
        assert_eq!(space_err.code, "INVALID_SELECTION");
        let space_hint = space_err.hint.unwrap_or_default();
        assert!(
            space_hint.contains("separate space-separated argument")
                && space_hint.contains("not comma-separated or quoted together"),
            "unexpected space hint: {space_hint}"
        );

        let bare_err = Request::explicit(["api"]).unwrap_err();
        assert_eq!(bare_err.code, "INVALID_SELECTION");
        let bare_hint = bare_err.hint.unwrap_or_default();
        assert!(
            bare_hint.contains("Specify each choice as service=environment"),
            "unexpected bare hint: {bare_hint}"
        );
    }

    #[test]
    fn explicit_request_suggests_working_preset_command_on_exact_match_only() {
        let cfg: runtree_protocol::RuntreeConfig = serde_yaml_ng::from_str(
            r#"
version: 1
project: preset-hint
presets:
  dev: { api: local, db: local }
  server: { server: local }
services:
  api:
    environments:
      local: { command: ./api }
  db:
    environments:
      local: { command: ./db }
  server:
    environments:
      local: { command: ./server }
"#,
        )
        .unwrap();
        let cat = catalog(&cfg);

        // Exact preset match on `start --dry-run` suggests `runtree start -p dev --dry-run`.
        let err = cat
            .explicit_request(
                ["dev"],
                Some(PresetHint::Flag {
                    command: "runtree start",
                    suffix: "--dry-run",
                }),
            )
            .unwrap_err();
        assert_eq!(err.code, "INVALID_SELECTION");
        assert_eq!(
            err.details.as_ref().and_then(|d| d.get("matchedPreset")),
            Some(&Value::String("dev".into()))
        );
        let hint = err.hint.unwrap_or_default();
        assert!(
            hint.contains("runtree start -p dev --dry-run"),
            "expected dry-run preset hint: {hint}"
        );

        // Preset sharing a service name (`server`) still suggests `-p server` plus explicit pairs.
        let shared_name_err = cat
            .explicit_request(
                ["server"],
                Some(PresetHint::Flag {
                    command: "runtree start",
                    suffix: "",
                }),
            )
            .unwrap_err();
        assert_eq!(shared_name_err.code, "INVALID_SELECTION");
        let shared_hint = shared_name_err.hint.unwrap_or_default();
        assert!(
            shared_hint.contains("runtree start -p server")
                && shared_hint.contains("service=environment"),
            "expected preset + explicit pair hint: {shared_hint}"
        );

        // `--select dev` suggests `-p dev`.
        let select_err = cat
            .explicit_request(["dev"], Some(PresetHint::ReplaceSelect))
            .unwrap_err();
        assert!(
            select_err
                .hint
                .as_deref()
                .unwrap_or("")
                .contains("Pass `-p dev` instead of `--select dev`")
        );

        // `inspect diff` side suggests `--preset-left` / `--preset-right`.
        let diff_err = cat
            .explicit_request(
                ["dev"],
                Some(PresetHint::DiffSide {
                    flag: "--preset-left",
                }),
            )
            .unwrap_err();
        assert!(
            diff_err
                .hint
                .as_deref()
                .unwrap_or("")
                .contains("--preset-left dev")
        );

        // Unknown bare token keeps generic explicit-pair advice with no matchedPreset detail.
        let unknown_err = cat
            .explicit_request(
                ["unknown"],
                Some(PresetHint::Flag {
                    command: "runtree start",
                    suffix: "",
                }),
            )
            .unwrap_err();
        assert_eq!(unknown_err.code, "INVALID_SELECTION");
        assert!(
            unknown_err
                .details
                .as_ref()
                .and_then(|d| d.get("matchedPreset"))
                .is_none()
        );
        assert!(
            unknown_err
                .hint
                .as_deref()
                .unwrap_or("")
                .contains("Specify each choice as service=environment")
        );

        // Multi-argument input containing a preset name is NOT treated as a single positional preset.
        let multi_err = cat
            .explicit_request(
                ["dev", "api=local"],
                Some(PresetHint::Flag {
                    command: "runtree start",
                    suffix: "",
                }),
            )
            .unwrap_err();
        assert_eq!(multi_err.code, "INVALID_SELECTION");
        assert!(
            multi_err
                .details
                .as_ref()
                .and_then(|d| d.get("matchedPreset"))
                .is_none()
        );
    }

    #[test]
    fn scratch_scope_variance_allows_prepare_and_verify_while_guarding_shared_lifecycle() {
        let valid_cfg: runtree_protocol::RuntreeConfig = serde_yaml_ng::from_str(
            r#"
version: 1
project: scratch-scope
tasks:
  prep_wt:
    scope: worktree
    command: "echo {{ worktree.dataDir }}"
services:
  db:
    environments:
      shared:
        scope: repository
        command: ./db
        prepare: [prep_wt]
        verify:
          smoke:
            command: "test -d {{ run.dir }}"
"#,
        )
        .unwrap();
        valid_cfg.validate().unwrap();
        validate_references(&valid_cfg).expect("prepare and verify sites must be allowed");

        let bad_hook_cfg: runtree_protocol::RuntreeConfig = serde_yaml_ng::from_str(
            r#"
version: 1
project: scratch-scope
tasks:
  stop_wt:
    scope: worktree
    command: "echo {{ worktree.dataDir }}"
services:
  db:
    environments:
      shared:
        scope: repository
        command: ./db
        beforeStop: [stop_wt]
"#,
        )
        .unwrap();
        bad_hook_cfg.validate().unwrap();
        assert_eq!(
            validate_references(&bad_hook_cfg).unwrap_err().code,
            "SHARED_SCOPE_VARIANCE"
        );
    }
}
