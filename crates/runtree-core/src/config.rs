use regex::Regex;
use serde::Deserialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use runtree_protocol::{ExitCode, RuntreeConfig, RuntreeError, RuntreeResult, is_valid_env_key};

mod discovery;
pub use discovery::{
    ConfigInspection, ConfigPaths, ConfigReport, ConfigSelection, ConfigSources,
    MachineConfigReport,
};
pub mod machine;
pub use machine::{EffectiveMachineConfig, load_machine_config, load_machine_config_from};
pub use runtree_protocol::ConfigMode;
mod diagnostics;
mod source;
pub use diagnostics::{edit_distance, suggest_fields};
use source::Source;

const CONFIG_FILENAMES: &[&str] = &[
    "runtree.yaml",
    "runtree.yml",
    "runtree.jsonc",
    "runtree.json",
];

static HARDCODED_HOST_PATH_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?:^|[\s=:"'(,;])(/Users/[^/\s"'`]+|/home/[^/\s"'`]+|/opt/homebrew(?:/[^\s"'`]*)?|~/Library(?:/[^\s"'`]*)?)"#)
        .expect("valid host path regex")
});

#[derive(Debug, Clone)]
pub struct LoadedConfig {
    pub config: RuntreeConfig,
    pub machine: EffectiveMachineConfig,
    pub machine_default_routing_tld: bool,
    personal_presets: Vec<String>,
    pub config_path: PathBuf,
    pub selection: ConfigSelection,
    pub portability_warnings: Vec<String>,
    pub user_config_warnings: Vec<String>,
}

impl LoadedConfig {
    /// Generated repository guides and drift checks must agree across machines.
    pub fn agent_config(&self) -> std::borrow::Cow<'_, RuntreeConfig> {
        let needs_edit = !self.personal_presets.is_empty()
            || self.machine_default_routing_tld
            || self.config.open.is_some()
            || self.config.proxy.is_some();
        if !needs_edit {
            return std::borrow::Cow::Borrowed(&self.config);
        }
        let mut config = self.config.clone();
        for name in &self.personal_presets {
            config.presets.remove(name);
        }
        if self.machine_default_routing_tld {
            config.routing.tld = "localhost".to_string();
        }
        config.open = None;
        config.proxy = None;
        std::borrow::Cow::Owned(config)
    }

    /// Contributing configuration layers in merge order (lowest to highest precedence).
    pub fn layer_paths(&self) -> Vec<String> {
        let mut paths: Vec<String> = self
            .machine
            .active_paths()
            .into_iter()
            .map(|p| p.display().to_string())
            .collect();
        paths.push(self.config_path.display().to_string());
        if self.selection.merged() {
            paths.push(self.selection.paths.personal.display().to_string());
        }
        paths
    }

    /// Returns the anchor-expanded, layer-merged configuration (or a scoped service/environment slice)
    /// with literal values declared under `secrets:` and `sensitive: true` `envCommand` bodies redacted.
    pub fn effective_config_view(
        &self,
        service: Option<&str>,
        env: Option<&str>,
    ) -> RuntreeResult<Value> {
        let mut raw = match (service, env) {
            (None, Some(_)) => {
                return Err(RuntreeError::new(
                    "INVALID_ARGS",
                    "`--env` requires `--service`",
                    ExitCode::InvalidArgs,
                )
                .with_hint("Pass `--service <SERVICE> --env <ENV>` to inspect one environment."));
            }
            (None, None) => serde_json::to_value(&self.config).unwrap_or(Value::Null),
            (Some(svc_id), None) => {
                let Some(svc) = self.config.services.get(svc_id) else {
                    return Err(RuntreeError::new(
                        "SERVICE_NOT_FOUND",
                        format!("Unknown service `{svc_id}`"),
                        ExitCode::NotFound,
                    )
                    .with_detail(
                        "available",
                        serde_json::json!(self.config.services.keys().collect::<Vec<_>>()),
                    ));
                };
                serde_json::to_value(svc).unwrap_or(Value::Null)
            }
            (Some(svc_id), Some(env_name)) => {
                let Some(svc) = self.config.services.get(svc_id) else {
                    return Err(RuntreeError::new(
                        "SERVICE_NOT_FOUND",
                        format!("Unknown service `{svc_id}`"),
                        ExitCode::NotFound,
                    )
                    .with_detail(
                        "available",
                        serde_json::json!(self.config.services.keys().collect::<Vec<_>>()),
                    ));
                };
                let Some(env_cfg) = svc.environments.get(env_name) else {
                    let available: Vec<&String> = svc.environments.keys().collect();
                    return Err(RuntreeError::new(
                        "ENV_NOT_FOUND",
                        format!("Unknown selection `{svc_id}={env_name}`"),
                        ExitCode::InvalidArgs,
                    )
                    .with_detail("available", serde_json::json!(available))
                    .with_hint(format!(
                        "Available environments for {svc_id}: {}",
                        available
                            .iter()
                            .map(|s| s.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    )));
                };
                serde_json::to_value(env_cfg).unwrap_or(Value::Null)
            }
        };
        scrub_effective_config_json(&mut raw);
        Ok(raw)
    }

    pub fn effective_config_yaml(
        &self,
        service: Option<&str>,
        env: Option<&str>,
    ) -> RuntreeResult<String> {
        let value = self.effective_config_view(service, env)?;
        Ok(serde_yaml_ng::to_string(&value).unwrap_or_default())
    }
}

fn is_pure_secret_reference(raw: &str) -> bool {
    let trimmed = raw.trim();
    if let Some(inner) = crate::template::exact_standalone_expr(trimmed) {
        return !inner.contains('"') && !inner.contains('\'');
    }
    if let Some(rest) = trimmed.strip_prefix("${").and_then(|s| s.strip_suffix('}')) {
        return !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    }
    false
}

fn redact_literal_secret_value(val: &mut Value) {
    match val {
        Value::String(s) => {
            if !s.trim().is_empty() && !is_pure_secret_reference(s) {
                *s = runtree_protocol::REDACTED.to_string();
            }
        }
        Value::Number(_) | Value::Bool(_) => {
            *val = Value::String(runtree_protocol::REDACTED.to_string());
        }
        Value::Array(items) => {
            for item in items {
                redact_literal_secret_value(item);
            }
        }
        Value::Object(map) => {
            for v in map.values_mut() {
                redact_literal_secret_value(v);
            }
        }
        Value::Null => {}
    }
}

fn scrub_declared_secret_scope(obj: &mut serde_json::Map<String, Value>) {
    let patterns: Vec<String> = obj
        .get("secrets")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    if patterns.is_empty() {
        return;
    }
    for section in ["env", "envJson", "envJsonPatch", "exports", "exportsPatch"] {
        if let Some(Value::Object(map)) = obj.get_mut(section) {
            for (k, v) in map.iter_mut() {
                if runtree_protocol::matches_secret_pattern(k, &patterns) {
                    redact_literal_secret_value(v);
                }
            }
        }
    }
}

fn scrub_env_command_in_scope(obj: &mut serde_json::Map<String, Value>) {
    let Some(ec) = obj.get_mut("envCommand") else {
        return;
    };
    match ec {
        Value::String(cmd) => {
            if !cmd.trim().is_empty() {
                *cmd = runtree_protocol::REDACTED.to_string();
            }
        }
        Value::Object(map) => {
            let is_sensitive = map
                .get("sensitive")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            if is_sensitive
                && let Some(Value::String(cmd)) = map.get_mut("command")
                && !cmd.trim().is_empty()
            {
                *cmd = runtree_protocol::REDACTED.to_string();
            }
        }
        _ => {}
    }
}

/// Redacts literal values explicitly declared in an environment or task's `secrets:` list
/// and `sensitive: true` (default) `envCommand` command text by pure provenance (zero
/// key-name or regex guessing).
fn scrub_effective_config_json(val: &mut Value) {
    let Value::Object(root) = val else {
        return;
    };
    // Direct EnvironmentConfig view (`inspect config <svc> <env>`)
    if root.contains_key("secrets") {
        scrub_declared_secret_scope(root);
    }
    scrub_env_command_in_scope(root);
    // ServiceConfig view (`inspect config <svc>`)
    if let Some(Value::Object(envs)) = root.get_mut("environments") {
        for env_val in envs.values_mut() {
            if let Value::Object(env_obj) = env_val {
                scrub_declared_secret_scope(env_obj);
                scrub_env_command_in_scope(env_obj);
            }
        }
    }
    // Full RuntreeConfig view (`inspect config`)
    if let Some(Value::Object(services)) = root.get_mut("services") {
        for svc_val in services.values_mut() {
            if let Some(Value::Object(envs)) = svc_val.get_mut("environments") {
                for env_val in envs.values_mut() {
                    if let Value::Object(env_obj) = env_val {
                        scrub_declared_secret_scope(env_obj);
                        scrub_env_command_in_scope(env_obj);
                    }
                }
            }
        }
    }
    if let Some(Value::Object(tasks)) = root.get_mut("tasks") {
        for task_val in tasks.values_mut() {
            if let Value::Object(task_obj) = task_val {
                scrub_declared_secret_scope(task_obj);
            }
        }
    }
}

pub fn find_config_file(search_dir: &Path) -> Option<PathBuf> {
    for name in CONFIG_FILENAMES {
        let p = search_dir.join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

pub(crate) fn parse_yaml(content: &str) -> Result<Value, serde_yaml_ng::Error> {
    use serde_yaml_ng::Value as Yaml;

    // Expand children first so
    // an anchor that itself uses a merge is complete before another map uses it.
    fn expand(node: &mut Yaml) -> Result<(), serde_yaml_ng::Error> {
        match node {
            Yaml::Mapping(map) => {
                for value in map.values_mut() {
                    expand(value)?;
                }
                if let Some(merge) = map.shift_remove("<<") {
                    // Materialize defaults before explicit entries. Within a
                    // merge list earlier mappings have higher precedence.
                    // apply_merge alone swap-removes << and appends defaults.
                    let mut merged = serde_yaml_ng::Mapping::new();
                    let mut include = |key, value| {
                        merged.shift_remove(&key);
                        merged.insert(key, value);
                    };
                    let sources = match merge {
                        Yaml::Sequence(items) => items,
                        other => vec![other],
                    };
                    for source in sources.into_iter().rev() {
                        let Yaml::Mapping(defaults) = source else {
                            return Err(serde::de::Error::custom(
                                "YAML merge expects a mapping or a sequence of mappings",
                            ));
                        };
                        for (key, value) in defaults {
                            include(key, value);
                        }
                    }
                    for (key, value) in std::mem::take(map) {
                        include(key, value);
                    }
                    *map = merged;
                }
            }
            Yaml::Sequence(items) => {
                for item in items {
                    expand(item)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    let mut document = serde_yaml_ng::from_str(content)?;
    expand(&mut document)?;
    serde_yaml_ng::from_value(document)
}

// Recognize former repository filenames so discovery can explain how to migrate.
pub fn require_yaml(path: &Path) -> RuntreeResult<()> {
    if path
        .extension()
        .and_then(|s| s.to_str())
        .is_some_and(|s| s.eq_ignore_ascii_case("yaml") || s.eq_ignore_ascii_case("yml"))
    {
        return Ok(());
    }
    Err(RuntreeError::new(
        "UNSUPPORTED_CONFIG_FORMAT",
        format!("Expected YAML configuration at {}", path.display()),
        ExitCode::InvalidArgs,
    )
    .with_detail("path", path.to_string_lossy().into_owned().into())
    .with_hint(format!(
        "Convert the file to YAML and save it as {}.",
        path.with_extension("yaml").display()
    )))
}

fn parse_config_value(path: &Path) -> RuntreeResult<(Value, Source)> {
    require_yaml(path)?;
    let content = fs::read_to_string(path).map_err(|e| {
        RuntreeError::new(
            "CONFIG_READ_ERROR",
            format!("Failed to read {}: {e}", path.display()),
            ExitCode::GeneralError,
        )
    })?;

    let raw = parse_yaml(&content).map_err(|e| yaml_error(path, e))?;
    Ok((
        raw,
        Source {
            file: path.to_owned(),
            text: content,
        },
    ))
}

fn parse_config_file(path: &Path, mut file: fs::File) -> RuntreeResult<(Value, Source)> {
    use std::io::Read;

    require_yaml(path)?;
    let mut content = String::new();
    file.read_to_string(&mut content).map_err(|e| {
        RuntreeError::new(
            "CONFIG_READ_ERROR",
            format!("Failed to read {}: {e}", path.display()),
            ExitCode::GeneralError,
        )
    })?;

    let raw = parse_yaml(&content).map_err(|e| yaml_error(path, e))?;
    Ok((
        raw,
        Source {
            file: path.to_owned(),
            text: content,
        },
    ))
}

fn yaml_error(path: &Path, error: serde_yaml_ng::Error) -> RuntreeError {
    // Parser messages can quote duplicate keys and include paths through user
    // data. At this point we don't yet have a set of sensitive values.
    let text = error.to_string();
    let (reason, hint) = if text.contains("duplicate entry") || text.contains("duplicate key") {
        (
            "Duplicate mapping key",
            "Declare each key once within a mapping. Check the entire mapping at the reported location.",
        )
    } else if text.contains("mapping values are not allowed") {
        (
            "Mapping values are not allowed here",
            "Check indentation and quoting. For commands containing `: `, quote the entire YAML value or use `command: |` followed by an indented script.",
        )
    } else if text.contains("unknown anchor") || text.contains("alias") || text.contains("anchor") {
        (
            "Invalid YAML anchor or alias",
            "Define &name before using *name in the same YAML document.",
        )
    } else if text.contains("YAML merge expects") {
        (
            "Invalid YAML merge",
            "Supply a mapping or sequence of mappings to `<<`, for example `<<: *defaults`.",
        )
    } else if text.contains("end of stream") || text.contains("end of document") {
        (
            "Unexpected end of YAML input",
            "Check for unfinished quotes, brackets or braces before the end of the document.",
        )
    } else if text.contains("expected key")
        || text.contains("indentation")
        || text.contains("block collection")
    {
        (
            "Invalid YAML block",
            "Align sibling entries with spaces and indent nested mappings and list items.",
        )
    } else {
        (
            "Invalid YAML",
            "Check indentation, quoting and matching brackets. Use a single YAML document with string keys.",
        )
    };
    let location = error.location();
    let suffix = location
        .as_ref()
        .map(|pos| format!(":{}:{}", pos.line(), pos.column()))
        .unwrap_or_default();
    let mut result = RuntreeError::new(
        "CONFIG_PARSE_ERROR",
        format!("{}{}: {reason}", path.display(), suffix),
        ExitCode::InvalidArgs,
    )
    .with_detail("path", path.to_string_lossy().into_owned().into())
    .with_hint(hint);
    if let Some(pos) = location {
        result = result
            .with_detail("line", pos.line().into())
            .with_detail("column", pos.column().into());
    }
    result
}

fn deep_merge(base: &mut Value, overlay: Value) {
    match (base, overlay) {
        (Value::Object(base_map), Value::Object(overlay_map)) => {
            for (k, v) in overlay_map {
                if k == "__proto__" || k == "constructor" || k == "prototype" {
                    continue;
                }
                if let Some(mut existing) = base_map.shift_remove(&k) {
                    deep_merge(&mut existing, v);
                    base_map.insert(k, existing);
                } else {
                    base_map.insert(k, v);
                }
            }
        }
        (base_slot, overlay_val) => {
            *base_slot = overlay_val;
        }
    }
}

fn scan_value_for_host_paths(
    val: &Value,
    dotted_path: &str,
    seen: &mut BTreeSet<String>,
    warnings: &mut Vec<String>,
) {
    match val {
        Value::String(s) => {
            for caps in HARDCODED_HOST_PATH_RE.captures_iter(s) {
                let matched = caps[1].trim();
                let key = format!("{dotted_path}:{matched}");
                if seen.insert(key) {
                    warnings.push(format!(
                        "Committed config `{dotted_path}` contains machine-specific path \"{matched}\" — use repo-relative paths, `{{{{ worktree.path }}}}`, or move personal machine paths to your personal config (`runtree inspect config --paths`)."
                    ));
                }
            }
        }
        Value::Array(arr) => {
            for (idx, item) in arr.iter().enumerate() {
                let next = format!("{dotted_path}[{idx}]");
                scan_value_for_host_paths(item, &next, seen, warnings);
            }
        }
        Value::Object(map) => {
            for (index, (k, v)) in map.iter().enumerate() {
                if matches!(k.as_str(), "description" | "label") {
                    continue;
                }
                let next = if runtree_protocol::has_interpolation(k) {
                    format!("{dotted_path}/~k{index}")
                } else if dotted_path.is_empty() {
                    k.clone()
                } else {
                    format!("{dotted_path}.{k}")
                };
                scan_value_for_host_paths(v, &next, seen, warnings);
            }
        }
        _ => {}
    }
}

/// Warn about machine-specific settings in the repository file before merging.
pub fn lint_committed_config_portability(committed: &Value) -> Vec<String> {
    let mut warnings = Vec::new();
    let mut seen_paths = BTreeSet::new();

    if let Some(obj) = committed.as_object() {
        // 1. Non-default `routing.tld` (e.g. `test` for macOS Proxyman; skip in `routing.mode: direct`)
        let routing_obj = obj.get("routing").and_then(Value::as_object);
        let is_direct_mode = routing_obj
            .and_then(|r| r.get("mode"))
            .and_then(Value::as_str)
            .map(|m| m.eq_ignore_ascii_case("direct"))
            .unwrap_or(false);
        if !is_direct_mode
            && let Some(tld) = routing_obj
                .and_then(|r| r.get("tld"))
                .and_then(Value::as_str)
        {
            let trimmed = tld.trim().to_ascii_lowercase();
            if !trimmed.is_empty() && trimmed != "localhost" {
                warnings.push(format!(
                    "Committed runtree.yaml sets `routing.tld: \"{trimmed}\"` — keep `tld: localhost` in committed config so teammates on macOS/Linux/WSL2 need zero DNS setup, and set custom TLDs in `~/.runtree/config.yaml` or your personal config (`runtree inspect config --paths`)."
                ));
            }
        }
    }

    // 2. Hardcoded user/OS paths anywhere in committed config
    scan_value_for_host_paths(committed, "", &mut seen_paths, &mut warnings);
    warnings
}

// Serde structs also accept positional sequences. Require maps at both
// boundaries, and keep grants separate from the ordinary config merge.
#[derive(Default)]
struct Layers {
    sources: Vec<Source>,
    grants: Vec<String>,
    warnings: Vec<String>,
    clear_open: bool,
    clear_proxy: bool,
    personal_proxy_raw: Option<Value>,
}

impl Layers {
    fn process(
        &mut self,
        (mut raw, source): (Value, Source),
        personal_roots: Option<[&Path; 2]>,
    ) -> RuntreeResult<Value> {
        let current = std::slice::from_ref(&source);
        let path = &source.file;
        let is_personal = personal_roots.is_some();

        if !is_personal && raw.get("configMode").is_some() {
            let err = RuntreeError::new(
                "CONFIG_INVALID",
                "`configMode` is only allowed in a personal config",
                ExitCode::InvalidArgs,
            )
            .with_detail("field", "configMode".into())
            .with_hint("Remove `configMode` from the repository file. Run `runtree inspect config --paths` for the personal path.");
            return Err(diagnostics::annotate(err, current));
        }
        for key in ["policy", "limits", "runtime"] {
            if raw.get(key).is_some() {
                let target_label = if is_personal {
                    "personal `runtree.local.yaml`"
                } else {
                    "repository `runtree.yaml`"
                };
                let err = RuntreeError::new(
                    "CONFIG_INVALID",
                    format!("`{key}` is a machine-only setting and is not allowed in {target_label}"),
                    ExitCode::InvalidArgs,
                )
                .with_detail("field", key.into())
                .with_hint(format!(
                    "Move `{key}` to your machine config (`~/.runtree/config.yaml` or `/etc/runtree/config.yaml`)."
                ));
                return Err(diagnostics::annotate(err, current));
            }
        }
        if raw
            .get("worktree")
            .and_then(Value::as_object)
            .is_some_and(|wt| wt.contains_key("baseDir"))
        {
            let target_label = if is_personal {
                "personal `runtree.local.yaml`"
            } else {
                "repository `runtree.yaml`"
            };
            let err = RuntreeError::new(
                "CONFIG_INVALID",
                format!(
                    "`worktree.baseDir` is a machine-only setting and is not allowed in {target_label}"
                ),
                ExitCode::InvalidArgs,
            )
            .with_detail("field", "worktree.baseDir".into())
            .with_hint("Move `worktree.baseDir` to `~/.runtree/config.yaml` (or pass `--base-dir` to `runtree wt new`).");
            return Err(diagnostics::annotate(err, current));
        }
        if !is_personal {
            for key in ["open", "proxy"] {
                if raw.get(key).is_some() {
                    let err = RuntreeError::new(
                        "CONFIG_INVALID",
                        format!(
                            "`{key}` is a user preference and is not allowed in repository `runtree.yaml`"
                        ),
                        ExitCode::InvalidArgs,
                    )
                    .with_detail("field", key.into())
                    .with_hint(format!(
                        "Move `{key}` to `~/.runtree/config.yaml` (machine-wide) or your personal `runtree.local.yaml` (`runtree inspect config --paths`)."
                    ));
                    return Err(diagnostics::annotate(err, current));
                }
            }
        }

        diagnostics::check(&raw, current, false, is_personal)?;
        // Strip top-level `x-*` YAML extension keys after anchor expansion and validation so
        // repo and personal layers can each define local anchors without colliding or leaking.
        if let Some(obj) = raw.as_object_mut() {
            obj.retain(|k, _| !k.starts_with("x-"));
        }
        let personal_out_of_tree = personal_roots
            .is_some_and(|roots| crate::paths::check_outside_checkouts(path, roots).is_ok());
        if is_personal {
            if let Some(proxy_val) = raw.get("proxy") {
                if proxy_val.is_null() {
                    self.clear_proxy = true;
                    self.personal_proxy_raw = None;
                } else if proxy_val.is_object() {
                    self.personal_proxy_raw = Some(proxy_val.clone());
                }
            }
            if !personal_out_of_tree {
                if let Some(obj) = raw.as_object_mut()
                    && obj.remove("open").is_some()
                {
                    self.warnings.push(format!(
                        "Ignored `open` settings in {}. Only out-of-tree personal or machine config can authorize URI schemes or link launchers.",
                        path.display()
                    ));
                }
            } else if let Some(open_val) = raw.get_mut("open") {
                if open_val.is_null() {
                    self.clear_open = true;
                } else if let Some(open) = open_val.as_object_mut()
                    && let Some(value) = open.remove("trustedSchemes")
                {
                    self.grants = serde_json::from_value(value).map_err(|_| {
                        RuntreeError::new(
                            "CONFIG_INVALID",
                            "Expected a list in open.trustedSchemes",
                            ExitCode::InvalidArgs,
                        )
                    })?;
                }
            }
        }
        self.sources.push(source);
        Ok(raw)
    }
}

fn apply_machine_routing_defaults(
    raw: &mut Value,
    defaults: &runtree_protocol::MachineRoutingDefaults,
) -> bool {
    let has_any = defaults.tld.is_some()
        || defaults.port.is_some()
        || defaults.bind.is_some()
        || (defaults.cert.is_some() && defaults.key.is_some());
    if !has_any {
        return false;
    }
    let Some(root) = raw.as_object_mut() else {
        return false;
    };
    if let Some(existing) = root.get("routing") {
        let Some(routing_obj) = existing.as_object() else {
            return false;
        };
        if routing_obj.get("enabled").and_then(Value::as_bool) == Some(false)
            || routing_obj
                .get("mode")
                .and_then(Value::as_str)
                .is_some_and(|m| m.eq_ignore_ascii_case("direct"))
        {
            return false;
        }
    } else {
        root.insert("routing".into(), serde_json::json!({}));
    }
    let Some(routing) = root.get_mut("routing").and_then(Value::as_object_mut) else {
        return false;
    };
    let mut applied_tld = false;
    if !routing.contains_key("tld")
        && let Some(ref tld) = defaults.tld
    {
        routing.insert("tld".into(), Value::String(tld.clone()));
        applied_tld = true;
    }
    if !routing.contains_key("port")
        && let Some(port) = defaults.port
    {
        routing.insert("port".into(), Value::from(port));
    }
    if !routing.contains_key("bind")
        && let Some(ref bind) = defaults.bind
    {
        routing.insert("bind".into(), Value::String(bind.clone()));
    }
    if !routing.contains_key("cert")
        && !routing.contains_key("key")
        && let (Some(cert), Some(key)) = (&defaults.cert, &defaults.key)
    {
        routing.insert("cert".into(), Value::String(cert.clone()));
        routing.insert("key".into(), Value::String(key.clone()));
    }
    applied_tld
}

/// Select sources before validating application settings. In particular an
/// override must work even when the repository file cannot be parsed.
pub fn load_config(
    worktree_dir: &Path,
    repo_root: &Path,
    explicit_path: Option<&Path>,
) -> RuntreeResult<LoadedConfig> {
    let paths = ConfigPaths::discover(worktree_dir, repo_root)?;
    let (selection, personal) = paths.resolve(explicit_path)?;
    load_selected(worktree_dir, repo_root, selection, personal)
}

fn load_selected(
    worktree_dir: &Path,
    repo_root: &Path,
    selection: ConfigSelection,
    personal: Option<(Value, Source)>,
) -> RuntreeResult<LoadedConfig> {
    let machine = machine::load_machine_config()?;
    let config_path = selection.primary_path()?.to_path_buf();
    let mut layers = Layers::default();
    let mut raw = serde_json::json!({});
    let mut portability_warnings = vec![];
    if !selection.personal_active || selection.merged() {
        let base = parse_config_value(&config_path)?;
        portability_warnings = lint_committed_config_portability(&base.0);
        raw = layers.process(base, None)?;
    }
    if let Some(document) = personal {
        let overlay = layers.process(document, Some([repo_root, worktree_dir]))?;
        if selection.merged() {
            deep_merge(&mut raw, overlay);
        } else {
            raw = overlay;
        }
    }

    let Layers {
        sources,
        grants,
        warnings: mut user_config_warnings,
        clear_open,
        clear_proxy,
        personal_proxy_raw,
    } = layers;
    user_config_warnings.extend(machine.warnings.clone());
    let machine_default_routing_tld = apply_machine_routing_defaults(&mut raw, &machine.routing);

    let mut config = RuntreeConfig::deserialize(&raw).map_err(|_| {
        if let Err(error) = diagnostics::check(&raw, &sources, true, true) {
            return error;
        }
        RuntreeError::new(
            "CONFIG_INVALID",
            format!("Invalid configuration in {}", config_path.display()),
            ExitCode::InvalidArgs,
        )
        .with_hint("Run `runtree docs --schema` or `runtree docs` to inspect the valid configuration format.")
    })?;

    if clear_open {
        config.open = None;
    } else {
        if !grants.is_empty() {
            config
                .open
                .get_or_insert_with(Default::default)
                .trusted_schemes = grants;
        }
        config.open = machine::merge_open_preferences(machine.open.clone(), config.open.take());
    }
    if clear_proxy {
        config.proxy = None;
    } else if let Some(merged_val) =
        machine::merge_proxy_raw(machine.proxy_raw.clone(), personal_proxy_raw)
    {
        config.proxy = Some(serde_json::from_value(merged_val).map_err(|e| {
            RuntreeError::new(
                "CONFIG_INVALID",
                format!("Invalid merged proxy configuration: {e}"),
                ExitCode::InvalidArgs,
            )
            .with_detail("field", "proxy".into())
        })?);
    } else if config.proxy.is_none() {
        config.proxy = machine.proxy.clone();
    }
    config
        .validate()
        .map_err(|e| diagnostics::annotate(e, &sources))?;
    crate::composition::validate_references(&config)
        .map_err(|e| diagnostics::annotate(e, &sources))?;
    // Validate every named selection structurally, before reading any service
    // inputs. A preset may target a machine with different files or credentials.
    let catalog = crate::composition::catalog(&config);
    for name in config.presets.keys() {
        catalog.resolve(name).map_err(|mut err| {
            let hint = match err.code.as_str() {
                "INCOMPLETE_SELECTION" => {
                    err.code = "INCOMPLETE_PRESET".into();
                    if err
                        .details
                        .as_ref()
                        .is_some_and(|d| d.get("missingContexts").is_some())
                    {
                        format!(
                            "Select environments binding the missing contexts in `presets.{name}`."
                        )
                    } else {
                        format!("Add each missing service and its environment to `presets.{name}`.")
                    }
                }
                "INCOMPATIBLE_SELECTION" => {
                    err.code = "INCOMPATIBLE_PRESET".into();
                    err.hint.clone().unwrap_or_else(|| {
                        format!("Fix incompatible selections in `presets.{name}`.")
                    })
                }
                "CYCLIC_DEPENDENCY" => "Remove a dependency from the reported cycle.".into(),
                _ => err.hint.clone().unwrap_or_else(|| {
                    "Check the service names and references in this preset.".into()
                }),
            };
            err.message = format!("Invalid preset `{name}`: {}", err.message);
            let annotated = err
                .with_detail("field", format!("presets.{name}").into())
                .with_detail("preset", name.clone().into())
                .with_hint(hint);
            diagnostics::annotate(annotated, &sources)
        })?;
    }
    // A personal preset is a selection snapshot, never a configuration overlay.
    // A branch may not contain the same services as the checkout where it was saved.
    let mut personal_presets = Vec::new();
    if selection.explicit.is_none()
        && let Some(personal_dir) = selection.paths.personal.parent()
        && let Ok(entries) = fs::read_dir(personal_dir.join("presets"))
    {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_none_or(|e| e != "json") {
                continue;
            }
            let Some(name) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if !runtree_protocol::is_valid_identifier(name) || config.presets.contains_key(name) {
                continue;
            }
            let selections = fs::read(&path)
                .ok()
                .and_then(|v| serde_json::from_slice::<runtree_protocol::Selections>(&v).ok());
            if let Some(plan) = selections.and_then(|map| {
                crate::composition::catalog(&config)
                    .compose(&crate::composition::Request::Explicit(map))
                    .ok()
            }) {
                config.presets.insert(name.into(), plan.selections);
                personal_presets.push(name.to_string());
            } else {
                user_config_warnings.push(format!(
                    "Personal preset `{name}` is unavailable in this checkout."
                ));
            }
        }
    }
    if !machine.allow_external_reuse {
        for service in config.services.values_mut() {
            for env in service.environments.values_mut() {
                env.detect = None;
            }
        }
    }

    Ok(LoadedConfig {
        config,
        machine,
        machine_default_routing_tld,
        personal_presets,
        config_path,
        selection,
        portability_warnings,
        user_config_warnings,
    })
}

pub fn validate_preset_name(config: &RuntreeConfig, name: &str) -> RuntreeResult<()> {
    if !runtree_protocol::is_valid_identifier(name) {
        return Err(RuntreeError::new(
            "INVALID_PRESET",
            "Use 1–64 letters, digits, dots, hyphens or underscores. Start with a letter or digit.",
            ExitCode::InvalidArgs,
        ));
    }
    if config.presets.contains_key(name) {
        return Err(preset_conflict(name));
    }
    Ok(())
}

fn preset_conflict(name: &str) -> RuntreeError {
    RuntreeError::new(
        "PRESET_EXISTS",
        format!("Preset `{name}` already exists. Choose another name."),
        ExitCode::Conflict,
    )
}

pub fn save_personal_preset(
    repo_root: &Path,
    config: &RuntreeConfig,
    name: &str,
    plan: &crate::composition::Composition,
) -> RuntreeResult<()> {
    use std::io::Write;
    validate_preset_name(config, name)?;
    let dir = crate::paths::project_config_dir_for_repo(repo_root)?.join("presets");
    crate::paths::ensure_secure_dir(&dir)?;
    let path = dir.join(format!("{name}.json"));
    let data = serde_json::to_vec_pretty(&plan.selections).expect("selection names serialize");
    let io_error = |e: std::io::Error| {
        RuntreeError::new("PRESET_WRITE_FAILED", e.to_string(), ExitCode::GeneralError)
    };
    let mut file = fs::File::create_new(&path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::AlreadyExists {
            preset_conflict(name)
        } else {
            io_error(e)
        }
    })?;
    file.write_all(&data).map_err(|e| {
        let _ = fs::remove_file(path);
        io_error(e)
    })
}

/// Parses a `.env` file into key/value pairs. Supports `export KEY=VAL`,
/// single- and double-quoted multiline values, inline comments for unquoted
/// values, and double-quoted `\n`/`\r`/`\t`/`\"`/`\\`/`\$` escapes.
pub fn parse_dotenv_str(content: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let content = content.strip_prefix('\u{feff}').unwrap_or(content);
    let bytes = content.as_bytes();
    let len = bytes.len();
    let mut pos = 0usize;

    while pos < len {
        // Skip leading whitespace and blank lines.
        while pos < len && matches!(bytes[pos], b' ' | b'\t' | b'\r' | b'\n') {
            pos += 1;
        }
        if pos >= len {
            break;
        }

        // Skip comment lines.
        if bytes[pos] == b'#' {
            while pos < len && bytes[pos] != b'\n' {
                pos += 1;
            }
            continue;
        }

        // Optional `export ` / `export\t` prefix.
        if content[pos..].starts_with("export")
            && bytes.get(pos + 6).is_some_and(|&b| b == b' ' || b == b'\t')
        {
            pos += 6;
            while pos < len && matches!(bytes[pos], b' ' | b'\t') {
                pos += 1;
            }
        }

        // Scan key up to `=` or end of line.
        let key_start = pos;
        while pos < len && !matches!(bytes[pos], b'=' | b'\n' | b'\r') {
            pos += 1;
        }
        if pos >= len || bytes[pos] != b'=' {
            while pos < len && bytes[pos] != b'\n' {
                pos += 1;
            }
            continue;
        }
        let key = content[key_start..pos].trim();
        pos += 1; // consume `=`

        let raw_val_start = pos;
        let mut val_start = pos;
        while val_start < len && matches!(bytes[val_start], b' ' | b'\t') {
            val_start += 1;
        }

        let parsed = if val_start < len && bytes[val_start] == b'"' {
            // Double-quoted value (may span multiple lines; supports escapes).
            pos = val_start + 1;
            let mut out = String::new();
            let mut closed = false;
            while pos < len {
                let ch = content[pos..].chars().next().unwrap();
                pos += ch.len_utf8();
                match ch {
                    '"' => {
                        closed = true;
                        break;
                    }
                    '\\' => {
                        if pos < len {
                            let next = content[pos..].chars().next().unwrap();
                            pos += next.len_utf8();
                            match next {
                                'n' => out.push('\n'),
                                'r' => out.push('\r'),
                                't' => out.push('\t'),
                                '"' => out.push('"'),
                                '\\' => out.push('\\'),
                                '$' => out.push('$'),
                                other => {
                                    out.push('\\');
                                    out.push(other);
                                }
                            }
                        } else {
                            out.push('\\');
                        }
                    }
                    '\r' => {
                        if pos < len && bytes[pos] == b'\n' {
                            pos += 1;
                        }
                        out.push('\n');
                    }
                    other => out.push(other),
                }
            }
            if closed {
                while pos < len && bytes[pos] != b'\n' {
                    pos += 1;
                }
                if pos < len && bytes[pos] == b'\n' {
                    pos += 1;
                }
            }
            out
        } else if val_start < len && bytes[val_start] == b'\'' {
            // Single-quoted value (may span multiple lines; literal).
            pos = val_start + 1;
            let mut out = String::new();
            let mut closed = false;
            while pos < len {
                let ch = content[pos..].chars().next().unwrap();
                pos += ch.len_utf8();
                match ch {
                    '\'' => {
                        closed = true;
                        break;
                    }
                    '\r' => {
                        if pos < len && bytes[pos] == b'\n' {
                            pos += 1;
                        }
                        out.push('\n');
                    }
                    other => out.push(other),
                }
            }
            if closed {
                while pos < len && bytes[pos] != b'\n' {
                    pos += 1;
                }
                if pos < len && bytes[pos] == b'\n' {
                    pos += 1;
                }
            }
            out
        } else {
            // Unquoted single-line value.
            pos = raw_val_start;
            let line_start = pos;
            while pos < len && bytes[pos] != b'\n' {
                pos += 1;
            }
            let line_end = if pos > line_start && bytes[pos - 1] == b'\r' {
                pos - 1
            } else {
                pos
            };
            if pos < len && bytes[pos] == b'\n' {
                pos += 1;
            }
            let raw_val = &content[line_start..line_end];
            // Strip inline comments preceded by space or tab.
            let comment_idx = [" #", "\t#"]
                .into_iter()
                .filter_map(|pat| raw_val.find(pat))
                .min();
            let without_comment = match comment_idx {
                Some(idx) => &raw_val[..idx],
                None => raw_val,
            };
            without_comment.trim().to_string()
        };

        if is_valid_env_key(key) {
            map.insert(key.to_string(), parsed);
        }
    }
    map
}

pub fn load_dotenv_file(path: &Path) -> BTreeMap<String, String> {
    match fs::read_to_string(path) {
        Ok(content) => parse_dotenv_str(&content),
        Err(_) => BTreeMap::new(),
    }
}

/// Parses stdout emitted by an `envCommand:` dynamic secret/config command according to `format`:
/// - `Json`: parses a top-level JSON object (stringifying numbers/booleans and compact-JSON encoding
///   nested objects/arrays so `envJsonPatch:` works seamlessly on top).
/// - `Dotenv`: parses `KEY=VALUE` lines via `parse_dotenv_str`.
/// - `Auto`: uses `Json` when trimmed stdout starts with `{`, otherwise `Dotenv`.
pub fn parse_env_command_output(
    stdout: &str,
    format: runtree_protocol::EnvCommandFormat,
) -> RuntreeResult<BTreeMap<String, String>> {
    use runtree_protocol::EnvCommandFormat;

    let trimmed = stdout.trim();
    if trimmed.is_empty() {
        return Ok(BTreeMap::new());
    }

    let use_json = match format {
        EnvCommandFormat::Json => true,
        EnvCommandFormat::Dotenv => false,
        EnvCommandFormat::Auto => trimmed.starts_with('{'),
    };

    if !use_json {
        return Ok(parse_dotenv_str(stdout));
    }

    let val: Value = serde_json::from_str(trimmed).map_err(|e| {
        RuntreeError::new(
            "ENV_COMMAND_PARSE_ERROR",
            format!("envCommand output is not valid JSON: {e}"),
            ExitCode::InvalidArgs,
        )
        .with_hint("Ensure the command prints a flat JSON object (`{\"KEY\": \"VAL\"}`), or set `format: dotenv` if it outputs `KEY=VALUE` lines.")
    })?;
    let Some(obj) = val.as_object() else {
        return Err(RuntreeError::new(
            "ENV_COMMAND_PARSE_ERROR",
            "envCommand JSON output must be a top-level JSON object ({\"KEY\": \"VALUE\"})",
            ExitCode::InvalidArgs,
        )
        .with_hint("Wrap or transform the output into a key-value JSON object."));
    };

    let mut out = BTreeMap::new();
    for (k, v) in obj {
        if !is_valid_env_key(k) {
            continue;
        }
        let s = match v {
            Value::Null => String::new(),
            Value::Bool(b) => b.to_string(),
            Value::Number(n) => n.to_string(),
            Value::String(s) => s.clone(),
            Value::Array(_) | Value::Object(_) => serde_json::to_string(v).unwrap_or_default(),
        };
        out.insert(k.clone(), s);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locations_cover_non_string_items_links_and_structured_references() {
        let dir = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();
        let file = dir.path().join("runtree.yaml");
        crate::paths::with_test_home(home.path(), || {
            let load = || load_config(dir.path(), dir.path(), None);
            // Non-string sequence element keeps its YAML line/column.
            fs::write(
                &file,
                "version: 1\nproject: example\nservices:\n  app:\n    environments:\n      dev:\n        command: run\n        dependsOn:\n          - 123\n",
            )
            .unwrap();
            let err = load().unwrap_err();
            let details = err.details.unwrap();
            assert_eq!(
                details["path"],
                "services.app.environments.dev.dependsOn[0]"
            );
            assert_eq!(details["line"], 9);
            assert!(details["column"].is_number());

            // Structured reference errors resolve to their enclosing key, while keeping the opaque path.
            fs::write(
                &file,
                "version: 1\nproject: example\nservices:\n  app:\n    environments:\n      dev:\n        command: run\n        envJson:\n          DATA:\n            k: \"{{ services.missing.origin }}\"\n",
            )
            .unwrap();
            let err = load().unwrap_err();
            assert_eq!(err.code, "SERVICE_NOT_FOUND");
            let details = err.details.unwrap();
            assert_eq!(
                details["path"],
                "services.app.environments.dev.envJson.DATA/~k0"
            );
            assert_eq!(details["line"], 9);

            // LinkTargetObject uses real schema paths and ignores non-interpolated `app`.
            fs::write(
                &file,
                "version: 1\nproject: example\nservices:\n  app:\n    environments:\n      dev:\n        command: run\n        links:\n          dash:\n            url: \"{{ services.missing.origin }}/ui\"\n            app: \"{{ services.ignored.origin }}\"\n",
            )
            .unwrap();
            let err = load().unwrap_err();
            assert_eq!(err.code, "SERVICE_NOT_FOUND");
            let details = err.details.unwrap();
            assert_eq!(
                details["path"],
                "services.app.environments.dev.links.dash.url"
            );
            assert_eq!(details["line"], 10);

            fs::write(
                &file,
                "version: 1\nproject: example\nservices:\n  app:\n    environments:\n      dev:\n        command: run\n        links:\n          dash:\n            url: https://example.test\n            app: \"{{ services.ignored.origin }}\"\n",
            )
            .unwrap();
            load().expect("link.app is literal and must not require a provider");
        });
    }

    #[test]
    fn locations_follow_aliases_and_personal_restrictions() {
        let dir = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();
        let file = dir.path().join("runtree.yaml");
        fs::write(&file, "version: 1\nproject: example\nservices:\n  a:\n    environments:\n      x:\n        exports: {data: &opts {timout: 2s}}\n        command: run\n        ready:\n          <<: *opts\n          command: probe\n").unwrap();
        crate::paths::with_test_home(home.path(), || {
            let load = || load_config(dir.path(), dir.path(), None);
            let error = load().unwrap_err();
            let details = error.details.unwrap();
            assert_eq!(details["path"], "services.a.environments.x.ready.timout");
            assert_eq!(details["line"], 7);
            fs::write(
                &file,
                fs::read_to_string(&file)
                    .unwrap()
                    .replace("timout", "timeout"),
            )
            .unwrap();
            let prefs = crate::paths::personal_config_path(dir.path()).unwrap();
            fs::create_dir_all(prefs.parent().unwrap()).unwrap();
            for (yaml, expected_code, path) in [
                (
                    "runtime: {allowExternalReuse: false}",
                    "CONFIG_INVALID",
                    "runtime",
                ),
                (
                    "routing: {htps: true}",
                    "CONFIG_UNKNOWN_FIELD",
                    "routing.htps",
                ),
                ("routng: {}", "CONFIG_UNKNOWN_FIELD", "routng"),
            ] {
                fs::write(&prefs, format!("configMode: merge\n{yaml}")).unwrap();
                let err = load().unwrap_err();
                assert_eq!(err.code, expected_code);
                let details = err.details.unwrap();
                assert_eq!(details["path"], path);
                assert_eq!(details["file"], serde_json::json!(prefs));
            }
        });
    }

    #[test]
    fn portability_warnings_omit_computed_key_expressions() {
        let value = serde_json::json!({"exports": {"urls": {"${PRIVATE_KEY:-canary}": "/Users/developer/work"}}});
        let warnings = lint_committed_config_portability(&value).join("\n");
        assert!(warnings.contains("exports.urls/~k0"));
        assert!(!warnings.contains("canary"));
    }

    #[test]
    fn structured_members_follow_merge_then_declaration_then_overlay_order() {
        let mut doc = parse_yaml(
            r#"
first: &a {z: 0, x: 1}
second: &b {y: 2, x: 3}
map:
  <<: [*a, *b]
  q: 4
  c: 5
  b: 6
"#,
        )
        .unwrap();
        let keys = |v: &Value| {
            v["map"]
                .as_object()
                .unwrap()
                .keys()
                .cloned()
                .collect::<Vec<_>>()
        };
        assert_eq!(doc["map"]["x"], 1);
        assert_eq!(keys(&doc), ["y", "z", "x", "q", "c", "b"]);
        deep_merge(&mut doc, parse_yaml("map: {x: 4, a: 2}").unwrap());
        assert_eq!(keys(&doc), ["y", "z", "q", "c", "b", "x", "a"]);
    }

    #[test]
    fn yaml_merges_are_shallow_and_complete_before_preset_validation() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("runtree.yaml");
        let yaml = r#"
version: 1
project: merge
services:
  app:
    environments:
      base: &base
        command: run
        dependsOn: [db]
        env: {BASE: old}
      second: &second
        command: other
        confirm: true
      test: &test
        env: {TARGET: testing}
        <<: [*base, *second]
      final:
        <<: *test
        command: final
  db:
    environments:
      test: {exports: {region: local}}
presets: {full: {app: final, db: test}}
"#;
        fs::write(&path, yaml).unwrap();
        let home = tempfile::tempdir().unwrap();
        crate::paths::with_test_home(home.path(), || {
            let load = || load_config(dir.path(), dir.path(), None);
            let loaded = load().unwrap();
            let envs = &loaded.config.services["app"].environments;
            assert_eq!(envs["test"].command, "run");
            assert_eq!(envs["final"].command, "final");
            assert!(envs["final"].confirm);
            assert_eq!(envs["final"].env["TARGET"], "testing");
            assert!(!envs["final"].env.contains_key("BASE"));
            assert_eq!(envs["base"].env["BASE"], "old");
            fs::write(&path, yaml.replace(", db: test", "")).unwrap();
            assert_eq!(load().unwrap_err().code, "INCOMPLETE_PRESET");
            fs::write(&path, yaml.replace("*test", "invalid")).unwrap();
            assert_eq!(load().unwrap_err().code, "CONFIG_PARSE_ERROR");
        });
    }

    #[test]
    fn incompatible_committed_preset_fails_with_incompatible_preset() {
        let dir = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();
        let path = dir.path().join("runtree.yaml");
        fs::write(
            &path,
            r#"
version: 1
project: preset-compat
services:
  backend:
    environments:
      staging:
        url: https://b-staging.example.test
        compatibleWith: { db: staging }
  db:
    environments:
      staging: { exports: { host: "127.0.0.1" } }
      testing: { exports: { host: "127.0.0.1" } }
presets:
  bad: { backend: staging, db: testing }
"#,
        )
        .unwrap();
        let err = crate::paths::with_test_home(home.path(), || {
            load_config(dir.path(), dir.path(), None).unwrap_err()
        });
        assert_eq!(err.code, "INCOMPATIBLE_PRESET");
        assert_eq!(err.details.as_ref().unwrap()["preset"], "bad");
        assert!(err.hint.unwrap_or_default().contains("db=staging"));
    }

    #[test]
    fn effective_config_view_redacts_nested_env_json_exports_and_fallback_literals() {
        let dir = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("runtree.yaml"),
            r#"
version: 1
project: scrub-view
services:
  auth:
    environments:
      local:
        command: ./auth
        exports:
          apiToken: literal-export-secret
          publicHost: auth.example.test
        secrets: [apiToken]
  api:
    environments:
      local:
        command: ./api
        secrets: [PURE_SECRET, FALLBACK_SECRET, COALESCE_TOKEN, AUTH_SECRET]
        env:
          PURE_SECRET: "{{ services.auth.exports.apiToken }}"
          FALLBACK_SECRET: "${API_SECRET:-hardcoded-fallback-1}"
          COALESCE_TOKEN: "{{ services.auth?.exports.apiToken ?? 'hardcoded-fallback-2' }}"
        envJson:
          APP_CFG:
            nested:
              publicSetting: visible-non-secret
          AUTH_SECRET:
            value: forced-child-secret-5
"#,
        )
        .unwrap();
        let loaded = crate::paths::with_test_home(home.path(), || {
            load_config(dir.path(), dir.path(), None).unwrap()
        });
        let view = loaded.effective_config_view(None, None).unwrap();
        let dumped = serde_json::to_string(&view).unwrap();
        for canary in [
            "literal-export-secret",
            "hardcoded-fallback-1",
            "hardcoded-fallback-2",
            "forced-child-secret-5",
        ] {
            assert!(!dumped.contains(canary), "leaked `{canary}` in {dumped}");
        }
        // Pure template reference & non-secret values stay readable.
        assert_eq!(
            view["services"]["api"]["environments"]["local"]["env"]["PURE_SECRET"],
            "{{ services.auth.exports.apiToken }}"
        );
        assert_eq!(
            view["services"]["auth"]["environments"]["local"]["exports"]["publicHost"],
            "auth.example.test"
        );
        assert_eq!(
            view["services"]["api"]["environments"]["local"]["envJson"]["APP_CFG"]["nested"]["publicSetting"],
            "visible-non-secret"
        );
    }

    #[test]
    fn ignores_checkout_local_files_and_annotates_presets_and_dotted_ids() {
        let dir = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();
        let main_file = dir.path().join("runtree.yaml");
        let local_file = dir.path().join("runtree.local.yaml");
        fs::write(
            &main_file,
            "version: 1\nproject: demo\nservices:\n  api.v2:\n    environments:\n      local:\n        command: ./api\n",
        )
        .unwrap();
        fs::write(&local_file, "# empty comment-only local override\n").unwrap();
        crate::paths::with_test_home(home.path(), || {
            let loaded = load_config(dir.path(), dir.path(), None).unwrap();
            assert!(loaded.config.open.is_none());

            fs::write(&local_file, "invalid: [").unwrap();
            load_config(dir.path(), dir.path(), None).unwrap();

            // Dotted service ID validation error resolves to line/column in source.rs.
            fs::write(
                &main_file,
                "version: 1\nproject: demo\nservices:\n  api.v2:\n    environments:\n      local:\n        command: ./api\n        dependsOn: [api.v2]\n",
            )
            .unwrap();
            let err = load_config(dir.path(), dir.path(), None).unwrap_err();
            assert_eq!(err.code, "CONFIG_INVALID");
            let details = err.details.unwrap();
            assert_eq!(details["line"], 8, "{details:?}");

            // Preset validation error includes source file/line annotation.
            fs::write(
                &main_file,
                "version: 1\nproject: demo\nservices:\n  api:\n    environments:\n      local:\n        command: ./api\n        requires: [web]\n  web:\n    environments:\n      local:\n        command: ./web\npresets:\n  broken:\n    api: local\n",
            )
            .unwrap();
            let err = load_config(dir.path(), dir.path(), None).unwrap_err();
            assert_eq!(err.code, "INCOMPLETE_PRESET");
            let details = err.details.unwrap();
            assert_eq!(details["path"], "presets.broken");
            assert_eq!(details["line"], 14, "{details:?}");
        });
    }

    #[test]
    fn parse_dotenv_supports_multiline_pem_quotes_exports_escapes_and_comments() {
        let pub_begin = ["-----BEGIN ", "PUBLIC KEY-----"].concat();
        let pub_end = ["-----END ", "PUBLIC KEY-----"].concat();
        let pub_body = ["MIIB", "IjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEA"].concat();
        let priv_begin = ["-----BEGIN ", "PRIVATE KEY-----"].concat();
        let priv_end = ["-----END ", "PRIVATE KEY-----"].concat();
        let dotenv = format!(
            "\u{feff}# Leading comment\n\
JWT_PUBLIC_KEY=\"{pub_begin}\n\
{pub_body}\n\
line2ofkey\n\
{pub_end}\" # trailing comment\n\
AFTER_DOUBLE=ok\n\
SINGLE_PEM='{priv_begin}\r\n\
literal\\nbackslash\r\n\
{priv_end}' # single comment\n\
export EXPORTED_MULTI=\"first\r\n\
second\\tindented \\\"quoted\\\" \\$kept\"\n\
export\tTAB_EXPORT=yes\n\
ESCAPED_BS=\"foo\\\\nbar\"\n\
EMPTY_DQ=\"\"\n\
EMPTY_SQ=''\n\
EMPTY_UQ=\n\
EMPTY_COMMENT= # inline comment only\n\
COLOR=#ff0000\n\
INLINE_HASH=bar#not-comment # real comment\n"
        );

        let parsed = parse_dotenv_str(&dotenv);
        assert_eq!(
            parsed["JWT_PUBLIC_KEY"],
            format!("{pub_begin}\n{pub_body}\nline2ofkey\n{pub_end}")
        );
        assert_eq!(parsed["AFTER_DOUBLE"], "ok");
        assert_eq!(
            parsed["SINGLE_PEM"],
            format!("{priv_begin}\nliteral\\nbackslash\n{priv_end}")
        );
        assert_eq!(
            parsed["EXPORTED_MULTI"],
            "first\nsecond\tindented \"quoted\" $kept"
        );
        assert_eq!(parsed["TAB_EXPORT"], "yes");
        assert_eq!(parsed["ESCAPED_BS"], "foo\\nbar");
        assert_eq!(parsed["EMPTY_DQ"], "");
        assert_eq!(parsed["EMPTY_SQ"], "");
        assert_eq!(parsed["EMPTY_UQ"], "");
        assert_eq!(parsed["EMPTY_COMMENT"], "");
        assert_eq!(parsed["COLOR"], "#ff0000");
        assert_eq!(parsed["INLINE_HASH"], "bar#not-comment");
    }

    #[test]
    fn effective_config_view_redacts_app_key_and_preserves_app_key_path() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("runtree.yaml"),
            r#"
version: 1
project: app-key-view
services:
  web:
    environments:
      local:
        command: ./web
        secrets: [APP_KEY, CREDS_*]
        env:
          APP_KEY: "base64:dGhpc2lzYWZha2VsYXJhdmVsYXBwa2V5MTIzNDU2Nzg="
          APP_KEY_PATH: "/etc/app/key.txt"
          CREDS_KEY: "creds-secret-value-123"
          CREDS_IV: "creds-iv-value-456"
"#,
        )
        .unwrap();
        let home = tempfile::tempdir().unwrap();
        let loaded = crate::paths::with_test_home(home.path(), || {
            load_config(dir.path(), dir.path(), None).unwrap()
        });
        let view = loaded.effective_config_view(None, None).unwrap();
        let env = &view["services"]["web"]["environments"]["local"]["env"];
        assert_eq!(env["APP_KEY"], runtree_protocol::REDACTED);
        assert_eq!(env["CREDS_KEY"], runtree_protocol::REDACTED);
        assert_eq!(env["CREDS_IV"], runtree_protocol::REDACTED);
        assert_eq!(env["APP_KEY_PATH"], "/etc/app/key.txt");
    }

    #[test]
    fn effective_config_view_redacts_sensitive_env_command_and_preserves_nonsensitive() {
        let dir = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("runtree.yaml"),
            r#"
version: 1
project: env-cmd-view
services:
  api:
    environments:
      str_default:
        command: ./api
        envCommand: "printf 'PROD_KEY=%s\n' 'inline-secret-alpha'"
      obj_sensitive:
        command: ./api
        envCommand:
          command: "printf 'PROD_KEY=%s\n' 'inline-secret-beta'"
          format: dotenv
          ttl: 5m
          hint: "Sign in first"
      obj_public:
        command: ./api
        envCommand:
          command: "printf 'PUBLIC_MODE=standard\n'"
          sensitive: false
          format: dotenv
"#,
        )
        .unwrap();
        let loaded = crate::paths::with_test_home(home.path(), || {
            load_config(dir.path(), dir.path(), None).unwrap()
        });

        // Full config view
        let full = loaded.effective_config_view(None, None).unwrap();
        let full_str = serde_json::to_string(&full).unwrap();
        assert!(!full_str.contains("inline-secret-alpha"), "{full_str}");
        assert!(!full_str.contains("inline-secret-beta"), "{full_str}");
        assert!(full_str.contains("PUBLIC_MODE=standard"), "{full_str}");

        let envs = &full["services"]["api"]["environments"];
        assert_eq!(
            envs["str_default"]["envCommand"],
            runtree_protocol::REDACTED
        );
        assert_eq!(
            envs["obj_sensitive"]["envCommand"]["command"],
            runtree_protocol::REDACTED
        );
        assert_eq!(envs["obj_sensitive"]["envCommand"]["format"], "dotenv");
        assert_eq!(envs["obj_sensitive"]["envCommand"]["ttl"], "5m");
        assert_eq!(envs["obj_sensitive"]["envCommand"]["sensitive"], true);
        assert_eq!(envs["obj_sensitive"]["envCommand"]["hint"], "Sign in first");
        assert_eq!(
            envs["obj_public"]["envCommand"]["command"],
            "printf 'PUBLIC_MODE=standard\n'"
        );
        assert_eq!(envs["obj_public"]["envCommand"]["sensitive"], false);

        // Service-scoped and direct environment-scoped views (note: no `secrets:` key!)
        let svc_view = loaded.effective_config_view(Some("api"), None).unwrap();
        assert_eq!(
            svc_view["environments"]["str_default"]["envCommand"],
            runtree_protocol::REDACTED
        );
        let env_view = loaded
            .effective_config_view(Some("api"), Some("str_default"))
            .unwrap();
        assert_eq!(env_view["envCommand"], runtree_protocol::REDACTED);
        let yaml = loaded
            .effective_config_yaml(Some("api"), Some("obj_sensitive"))
            .unwrap();
        assert!(!yaml.contains("inline-secret-beta"), "{yaml}");
        assert!(yaml.contains(runtree_protocol::REDACTED), "{yaml}");
    }

    #[test]
    fn top_level_x_extension_anchors_expand_and_strip_in_repo_and_personal_merge() {
        let dir = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("runtree.yaml"),
            r#"
version: 1
project: anchor-demo
x-shared-env: &shared_env
  APP_MODE: local
  LOG_LEVEL: debug
x-shared-ready: &shared_ready
  http: "{{ origin }}/health"
services:
  api:
    environments:
      local:
        command: ./api
        route: true
        env:
          <<: *shared_env
          ROLE: api
        ready: *shared_ready
"#,
        )
        .unwrap();
        let loaded = crate::paths::with_test_home(home.path(), || {
            load_config(dir.path(), dir.path(), None).unwrap()
        });
        let env = &loaded.config.services["api"].environments["local"].env;
        assert_eq!(env.get("APP_MODE").map(String::as_str), Some("local"));
        assert_eq!(env.get("LOG_LEVEL").map(String::as_str), Some("debug"));
        assert_eq!(env.get("ROLE").map(String::as_str), Some("api"));
        let view = loaded.effective_config_view(None, None).unwrap();
        assert!(view.get("x-shared-env").is_none());
        assert!(view.get("x-shared-ready").is_none());

        // Personal merge overlay can also define its own top-level `x-*` anchors.
        crate::paths::with_test_home(home.path(), || {
            let paths = ConfigPaths::discover(dir.path(), dir.path()).unwrap();
            fs::create_dir_all(paths.personal.parent().unwrap()).unwrap();
            fs::write(
                &paths.personal,
                r#"
configMode: merge
x-personal-env: &personal_env
  LOG_LEVEL: trace
services:
  api:
    environments:
      local:
        env:
          <<: *personal_env
"#,
            )
            .unwrap();
            let merged = load_config(dir.path(), dir.path(), None).unwrap();
            assert_eq!(
                merged.config.services["api"].environments["local"]
                    .env
                    .get("LOG_LEVEL")
                    .map(String::as_str),
                Some("trace")
            );
        });
    }

    #[test]
    fn agent_config_strips_machine_routing_tld_open_and_proxy_and_respects_disabled_routing() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();
        let machine_dir = tempfile::tempdir().unwrap();
        let sys = machine_dir.path().join("etc/runtree/config.yaml");
        let usr_dir = machine_dir.path().join("home/.runtree");
        let usr = usr_dir.join("config.yaml");
        fs::create_dir_all(&usr_dir).unwrap();
        fs::set_permissions(&usr_dir, fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(
            &usr,
            r#"
routing:
  tld: dev.internal
  port: 1499
open:
  trustedSchemes: [custom-editor]
  schemes:
    https: CustomBrowser
proxy:
  enabled: true
  url: http://127.0.0.1:9090
"#,
        )
        .unwrap();
        fs::set_permissions(&usr, fs::Permissions::from_mode(0o600)).unwrap();

        let repo_file = dir.path().join("runtree.yaml");
        fs::write(
            &repo_file,
            "version: 1\nproject: agent-iso\nservices:\n  api:\n    environments:\n      local:\n        command: ./api\n        route: true\n",
        )
        .unwrap();

        crate::paths::with_test_home(home.path(), || {
            machine::with_test_machine_config(&sys, Some(&usr), false, || {
                let loaded = load_config(dir.path(), dir.path(), None).unwrap();
                assert_eq!(loaded.config.routing.tld, "dev.internal");
                assert!(loaded.machine_default_routing_tld);
                assert!(loaded.config.open.is_some());
                assert!(loaded.config.proxy.is_some());
                assert_eq!(loaded.layer_paths().len(), 2);
                assert_eq!(loaded.layer_paths()[0], usr.display().to_string());

                let agent = loaded.agent_config();
                assert_eq!(agent.routing.tld, "localhost");
                assert!(agent.open.is_none());
                assert!(agent.proxy.is_none());

                // When repo sets `routing.enabled: false`, machine routing defaults do not apply.
                fs::write(
                    &repo_file,
                    "version: 1\nproject: agent-iso\nrouting:\n  enabled: false\nservices:\n  api:\n    environments:\n      local:\n        command: ./api\n",
                )
                .unwrap();
                let disabled = load_config(dir.path(), dir.path(), None).unwrap();
                assert!(!disabled.config.routing.enabled);
                assert_eq!(disabled.config.routing.tld, "localhost");
                assert_eq!(disabled.config.routing.port, None);
                assert!(!disabled.machine_default_routing_tld);
            });
        });
    }
}
