use regex::Regex;
use serde::Deserialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use runtree_protocol::{ExitCode, RuntreeConfig, RuntreeError, RuntreeResult, is_valid_env_key};

use crate::paths::{find_project_user_config_file, find_user_config_file};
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

const LOCAL_OVERRIDE_FILENAMES: &[&str] = &[
    "runtree.local.yaml",
    "runtree.local.yml",
    "runtree.local.jsonc",
    "runtree.local.json",
];

/// Top-level keys permitted inside the machine-wide user preferences file (`~/.runtree/config.yaml`).
/// Strictly restricted to personal developer preferences so a global config can never inject
/// services, environments, or tasks into unrelated repositories.
const ALLOWED_USER_CONFIG_KEYS: &[&str] = &["routing", "proxy", "open"];

static HARDCODED_HOST_PATH_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?:^|[\s=:"'(,;])(/Users/[^/\s"'`]+|/home/[^/\s"'`]+|/opt/homebrew(?:/[^\s"'`]*)?|~/Library(?:/[^\s"'`]*)?)"#)
        .expect("valid host path regex")
});

#[derive(Debug, Clone)]
pub struct LoadedConfig {
    pub config: RuntreeConfig,
    personal_presets: Vec<String>,
    pub config_path: PathBuf,
    pub user_config_path: Option<PathBuf>,
    pub project_override_path: Option<PathBuf>,
    pub local_override_path: Option<PathBuf>,
    pub portability_warnings: Vec<String>,
    pub user_config_warnings: Vec<String>,
}

impl LoadedConfig {
    /// Generated repository guides and drift checks must agree across machines.
    pub fn agent_config(&self) -> std::borrow::Cow<'_, RuntreeConfig> {
        let mut config = std::borrow::Cow::Borrowed(&self.config);
        for name in &self.personal_presets {
            config.to_mut().presets.remove(name);
        }
        config
    }

    /// Contributing configuration layers in merge order (lowest to highest precedence).
    pub fn layer_paths(&self) -> Vec<String> {
        let mut layers = vec![self.config_path.to_string_lossy().into_owned()];
        for path in [
            self.user_config_path.as_ref(),
            self.project_override_path.as_ref(),
            self.local_override_path.as_ref(),
        ]
        .into_iter()
        .flatten()
        {
            layers.push(path.to_string_lossy().into_owned());
        }
        layers
    }

    /// Returns the anchor-expanded, layer-merged configuration (or a scoped service/environment slice)
    /// with accidental inline credentials or secret-looking literal values redacted.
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
        scrub_effective_config_json(&mut raw, ScrubMode::Normal);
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

#[derive(Copy, Clone, PartialEq, Eq)]
enum ScrubMode {
    Normal,
    SecretMap,
    ForceSecret,
}

fn is_pure_secret_reference(raw: &str) -> bool {
    let trimmed = raw.trim();
    if let Some(inner) = crate::template::exact_standalone_expr(trimmed) {
        return !inner.contains('"') && !inner.contains('\'');
    }
    if let Some(rest) = trimmed.strip_prefix("${").and_then(|s| s.strip_suffix('}')) {
        return !rest.is_empty()
            && rest
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_');
    }
    false
}

fn scrub_effective_config_json(val: &mut Value, mode: ScrubMode) {
    match val {
        Value::String(s) => {
            if mode == ScrubMode::ForceSecret {
                if !s.trim().is_empty() && !is_pure_secret_reference(s) {
                    *s = runtree_protocol::REDACTED.to_string();
                    return;
                }
            }
            let mut sensitive = runtree_protocol::SensitiveValues::default();
            sensitive.record_url(s);
            *s = sensitive.scrub(s);
        }
        Value::Array(items) => {
            for item in items {
                scrub_effective_config_json(item, mode);
            }
        }
        Value::Object(map) => {
            for (k, mut v) in std::mem::take(map) {
                let child_mode = match mode {
                    ScrubMode::ForceSecret => ScrubMode::ForceSecret,
                    ScrubMode::SecretMap => {
                        if runtree_protocol::is_secret_key(&k) {
                            ScrubMode::ForceSecret
                        } else {
                            ScrubMode::SecretMap
                        }
                    }
                    ScrubMode::Normal => {
                        if matches!(
                            k.as_str(),
                            "env"
                                | "envJson"
                                | "envJsonPatch"
                                | "exports"
                                | "exportsPatch"
                                | "headers"
                                | "responseHeaders"
                                | "query"
                                | "body"
                                | "json"
                        ) {
                            ScrubMode::SecretMap
                        } else {
                            ScrubMode::Normal
                        }
                    }
                };
                scrub_effective_config_json(&mut v, child_mode);
                let clean_key = runtree_protocol::scrub_text(&k);
                map.insert(clean_key, v);
            }
        }
        _ => {}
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

fn find_local_override(search_dir: &Path) -> Option<PathBuf> {
    for name in LOCAL_OVERRIDE_FILENAMES {
        let p = search_dir.join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

fn parse_yaml(content: &str) -> Result<Value, serde_yaml_ng::Error> {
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

// Discovery also recognizes former filenames so a checkout or personal
// restriction cannot silently fall through to a different configuration.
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

fn parse_config_value(
    path: &Path,
    sources: &mut Vec<Source>,
    global: bool,
) -> RuntreeResult<Value> {
    require_yaml(path)?;
    let content = fs::read_to_string(path).map_err(|e| {
        RuntreeError::new(
            "CONFIG_READ_ERROR",
            format!("Failed to read {}: {e}", path.display()),
            ExitCode::GeneralError,
        )
    })?;

    let raw = parse_yaml(&content).map_err(|e| yaml_error(path, e))?;
    sources.push(Source {
        file: path.to_owned(),
        text: content,
        global,
    });
    Ok(raw)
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

fn filter_user_config_value(raw: Value, path: &Path) -> (Value, Vec<String>) {
    let mut warnings = Vec::new();
    let Value::Object(map) = raw else {
        return (Value::Object(serde_json::Map::new()), warnings);
    };
    let mut filtered = serde_json::Map::new();
    let mut ignored_keys = Vec::new();
    for (k, v) in map {
        if ALLOWED_USER_CONFIG_KEYS.contains(&k.as_str()) {
            filtered.insert(k, v);
        } else {
            ignored_keys.push(k);
        }
    }
    if !ignored_keys.is_empty() {
        ignored_keys.sort();
        warnings.push(format!(
            "Global user config {} ignored unsupported key(s) [{}] — only personal preference sections ({}) are merged globally.",
            path.display(),
            ignored_keys.join(", "),
            ALLOWED_USER_CONFIG_KEYS.join(", ")
        ));
    }
    (Value::Object(filtered), warnings)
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
                        "Committed config `{dotted_path}` contains machine-specific path \"{matched}\" — use repo-relative paths, `{{{{ worktree.path }}}}`, or move personal machine paths to `~/.runtree/config.yaml` or `~/.runtree/projects/<hash>/config.yaml`."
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

/// Lints the raw committed `runtree.yaml` (before applying `~/.runtree/config.yaml` or
/// gitignored `runtree.local.yaml`) for machine-specific settings that won't port cleanly
/// to teammates cloning the repository on macOS, Linux, or WSL2.
pub fn lint_committed_config_portability(committed: &Value) -> Vec<String> {
    let mut warnings = Vec::new();
    let mut seen_paths = BTreeSet::new();

    if let Some(obj) = committed.as_object() {
        // 1. Personal intercepting proxy settings committed to repo
        if let Some(proxy_obj) = obj.get("proxy").and_then(Value::as_object) {
            let enabled = proxy_obj
                .get("enabled")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let has_ca = proxy_obj
                .get("caCert")
                .and_then(Value::as_str)
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false);
            if enabled || has_ca {
                warnings.push(
                    "Committed runtree.yaml sets personal `proxy` settings — move `proxy:` to `~/.runtree/config.yaml` (machine-wide) or `~/.runtree/projects/<hash>/config.yaml` (per-repo, no `.gitignore` needed) so teammates without an intercepting proxy aren't affected."
                        .to_string(),
                );
            }
        }

        // 2. Non-default `routing.tld` (e.g. `test` for macOS Proxyman; skip in `routing.mode: direct`)
        let routing_obj = obj.get("routing").and_then(Value::as_object);
        let is_direct_mode = routing_obj
            .and_then(|r| r.get("mode"))
            .and_then(Value::as_str)
            .map(|m| m.eq_ignore_ascii_case("direct"))
            .unwrap_or(false);
        if !is_direct_mode {
            if let Some(tld) = routing_obj
                .and_then(|r| r.get("tld"))
                .and_then(Value::as_str)
            {
                let trimmed = tld.trim().to_ascii_lowercase();
                if !trimmed.is_empty() && trimmed != "localhost" {
                    warnings.push(format!(
                        "Committed runtree.yaml sets `routing.tld: \"{trimmed}\"` — keep `tld: localhost` in committed config so teammates on macOS/Linux/WSL2 need zero DNS setup, and set custom TLDs in `~/.runtree/config.yaml` or `~/.runtree/projects/<hash>/config.yaml`."
                    ));
                }
            }
        }

        // 3. Personal `open:` overrides committed to repo
        if obj.get("open").and_then(Value::as_object).is_some() {
            warnings.push(
                "Committed runtree.yaml contains personal `open:` client overrides — prefer placing `open:` in `~/.runtree/config.yaml` or `~/.runtree/projects/<hash>/config.yaml` so every developer keeps their own preferred apps."
                    .to_string(),
            );
        }
    }

    // 4. Hardcoded user/OS paths anywhere in committed config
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
    deny_external: bool,
}

impl Layers {
    fn read(
        &mut self,
        path: &Path,
        personal_roots: Option<[&Path; 2]>,
        global: bool,
        allow_empty: bool,
    ) -> RuntreeResult<Value> {
        let mut raw = parse_config_value(path, &mut self.sources, global)?;
        let source = self.sources.last().unwrap();
        if raw.is_null() && allow_empty {
            return Ok(serde_json::json!({}));
        }
        if personal_roots.is_some()
            && let Some(runtime) = raw.as_object_mut().and_then(|obj| obj.remove("runtime"))
        {
            diagnostics::check_runtime(&runtime, source)?;
            // A personal prohibition is a ceiling, independent of layer order.
            self.deny_external |= runtime["allowExternalReuse"] == false;
        }
        let current = std::slice::from_ref(source);
        diagnostics::check(&raw, current, false)?;
        if let Some(value) = raw
            .get_mut("open")
            .and_then(Value::as_object_mut)
            .and_then(|open| open.remove("trustedSchemes"))
        {
            let personal = personal_roots.is_some_and(|roots| {
                let (Ok(file), Some(parent)) = (path.canonicalize(), path.parent()) else {
                    return false;
                };
                let Ok(parent) = parent.canonicalize() else {
                    return false;
                };
                roots.iter().all(|r| {
                    r.canonicalize()
                        .is_ok_and(|root| !file.starts_with(&root) && !parent.starts_with(&root))
                })
            });
            if personal {
                self.grants = serde_json::from_value(value).map_err(|_| {
                    RuntreeError::new(
                        "CONFIG_INVALID",
                        "Expected a list in open.trustedSchemes",
                        ExitCode::InvalidArgs,
                    )
                })?;
            } else {
                self.warnings.push(format!(
                    "Ignored open.trustedSchemes in {}. Only out-of-tree personal preferences can authorize URI schemes.",
                    path.display()
                ));
            }
        }
        if global {
            let (filtered, warnings) = filter_user_config_value(raw, path);
            self.warnings.extend(warnings);
            return Ok(filtered);
        }
        Ok(raw)
    }
}

/// Loads YAML from `worktree_dir` (falling back to `repo_root`),
/// lints committed config portability, merges optional global `~/.runtree/config.*` (restricted
/// to `routing`/`proxy`/`open`) and optional repo-local `runtree.local.*`, and validates the result.
pub fn load_config(
    worktree_dir: &Path,
    repo_root: &Path,
    explicit_path: Option<&Path>,
) -> RuntreeResult<LoadedConfig> {
    let config_path = if let Some(explicit) = explicit_path {
        if !explicit.is_file() {
            return Err(RuntreeError::new(
                "CONFIG_NOT_FOUND",
                format!("Config file not found: {}", explicit.display()),
                ExitCode::NotFound,
            ));
        }
        explicit.to_path_buf()
    } else if let Some(p) = find_config_file(worktree_dir) {
        p
    } else if let Some(p) = find_config_file(repo_root) {
        p
    } else {
        let searched = if worktree_dir == repo_root {
            worktree_dir.display().to_string()
        } else {
            format!("{} or {}", worktree_dir.display(), repo_root.display())
        };
        return Err(RuntreeError::new(
            "CONFIG_NOT_FOUND",
            format!("No runtree.yaml or runtree.yml found in {searched}"),
            ExitCode::NotFound,
        )
        .with_hint("Run `runtree init` to scaffold a configuration file, or `runtree prompt setup --copy` to have an AI coding agent generate one."));
    };

    let mut layers = Layers::default();
    let roots = Some([repo_root, worktree_dir]);
    let mut raw = layers.read(&config_path, None, false, false)?;
    let portability_warnings = lint_committed_config_portability(&raw);

    // Layer 2: optional machine-wide user config (`~/.runtree/config.yaml`, respecting RUNTREE_HOME)
    let user_config_path = find_user_config_file();
    if let Some(ref user_path) = user_config_path {
        deep_merge(&mut raw, layers.read(user_path, roots, true, true)?);
    }

    // Layer 3: optional out-of-tree per-repository personal override (`~/.runtree/projects/<hash>/config.*`)
    // Keeps personal repo-specific overrides completely outside git with zero `.gitignore` modifications.
    let project_override_path = find_project_user_config_file(repo_root);
    if let Some(ref proj_ov_path) = project_override_path {
        deep_merge(&mut raw, layers.read(proj_ov_path, roots, false, true)?);
    }

    // Layer 4: optional repo-local gitignored override (`runtree.local.*` wins if present)
    let local_override_path =
        find_local_override(worktree_dir).or_else(|| find_local_override(repo_root));

    if let Some(ref ov_path) = local_override_path {
        deep_merge(&mut raw, layers.read(ov_path, None, false, true)?);
    }

    let Layers {
        sources,
        grants,
        warnings: mut user_config_warnings,
        deny_external,
    } = layers;
    let mut config = RuntreeConfig::deserialize(&raw).map_err(|_| {
        if let Err(error) = diagnostics::check(&raw, &sources, true) {
            return error;
        }
        RuntreeError::new(
            "CONFIG_INVALID",
            format!("Invalid configuration in {}", config_path.display()),
            ExitCode::InvalidArgs,
        )
        .with_hint("Run `runtree docs --schema` or `runtree docs` to inspect the valid configuration format.")
    })?;

    if !grants.is_empty() {
        config
            .open
            .get_or_insert_with(Default::default)
            .trusted_schemes = grants;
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
    let presets_dir = crate::paths::project_config_dir_for_repo(repo_root)?.join("presets");
    let mut personal_presets = Vec::new();
    if let Ok(entries) = fs::read_dir(presets_dir) {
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
    if deny_external {
        for service in config.services.values_mut() {
            for env in service.environments.values_mut() {
                env.detect = None;
            }
        }
    }

    Ok(LoadedConfig {
        config,
        personal_presets,
        config_path,
        user_config_path,
        project_override_path,
        local_override_path,
        portability_warnings,
        user_config_warnings,
    })
}

pub fn save_personal_preset(
    repo_root: &Path,
    config: &RuntreeConfig,
    name: &str,
    plan: &crate::composition::Composition,
) -> RuntreeResult<()> {
    use std::io::Write;
    if !runtree_protocol::is_valid_identifier(name) {
        return Err(RuntreeError::new(
            "INVALID_PRESET",
            "Enter a valid preset name",
            ExitCode::InvalidArgs,
        ));
    }
    let conflict = || {
        RuntreeError::new(
            "PRESET_EXISTS",
            format!("Preset `{name}` already exists"),
            ExitCode::Conflict,
        )
    };
    if config.presets.contains_key(name) {
        return Err(conflict());
    }
    let dir = crate::paths::project_config_dir_for_repo(repo_root)?.join("presets");
    crate::paths::ensure_secure_dir(&dir)?;
    let path = dir.join(format!("{name}.json"));
    let data = serde_json::to_vec_pretty(&plan.selections).expect("selection names serialize");
    let io_error = |e: std::io::Error| {
        RuntreeError::new("PRESET_WRITE_FAILED", e.to_string(), ExitCode::GeneralError)
    };
    let mut file = fs::File::create_new(&path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::AlreadyExists {
            conflict()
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
/// single/double quoted values, inline comments for unquoted values, and `\n`/`\r`/`\t`.
pub fn parse_dotenv_str(content: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line
            .strip_prefix("export ")
            .map(str::trim_start)
            .unwrap_or(line);
        let Some((raw_key, raw_val)) = line.split_once('=') else {
            continue;
        };
        let key = raw_key.trim();
        if !is_valid_env_key(key) {
            continue;
        }
        let val = raw_val.trim();
        let parsed = if val.starts_with('"') && val.ends_with('"') && val.len() >= 2 {
            unescape_double_quoted_dotenv(&val[1..val.len() - 1])
        } else if val.starts_with('\'') && val.ends_with('\'') && val.len() >= 2 {
            val[1..val.len() - 1].to_string()
        } else {
            // Strip inline comments preceded by space or tab
            let comment_idx = [" #", "\t#"]
                .into_iter()
                .filter_map(|pat| val.find(pat))
                .min();
            let without_comment = match comment_idx {
                Some(idx) => &val[..idx],
                None => val,
            };
            without_comment.trim().to_string()
        };
        map.insert(key.to_string(), parsed);
    }
    map
}

fn unescape_double_quoted_dotenv(inner: &str) -> String {
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some('$') => out.push('$'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    out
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
            let prefs = home.path().join("config.yaml");
            for (yaml, path) in [
                (
                    "runtime: {allowExternalReus: false}",
                    "runtime.allowExternalReus",
                ),
                ("routing: {htps: true}", "routing.htps"),
                ("routng: {}", "routng"),
            ] {
                fs::write(&prefs, yaml).unwrap();
                let err = load().unwrap_err();
                assert_eq!(err.code, "CONFIG_UNKNOWN_FIELD");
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
    }

    #[test]
    fn incompatible_committed_preset_fails_with_incompatible_preset() {
        let dir = tempfile::tempdir().unwrap();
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
        let err = load_config(dir.path(), dir.path(), None).unwrap_err();
        assert_eq!(err.code, "INCOMPATIBLE_PRESET");
        assert_eq!(err.details.as_ref().unwrap()["preset"], "bad");
        assert!(err.hint.unwrap_or_default().contains("db=staging"));
    }

    #[test]
    fn effective_config_view_redacts_nested_env_json_exports_and_fallback_literals() {
        let dir = tempfile::tempdir().unwrap();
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
  api:
    environments:
      local:
        command: ./api
        env:
          PURE_SECRET: "{{ services.auth.exports.apiToken }}"
          FALLBACK_SECRET: "${API_SECRET:-hardcoded-fallback-1}"
          COALESCE_TOKEN: "{{ services.auth?.exports.apiToken ?? 'hardcoded-fallback-2' }}"
        envJson:
          APP_CFG:
            nested:
              apiPassword: nested-json-secret-3
            items:
              - dbPassword: array-json-secret-4
          AUTH_SECRET:
            value: forced-child-secret-5
        links:
          admin:
            url: https://admin.example.test
            query:
              api_key: literal-query-secret-6
"#,
        )
        .unwrap();
        let loaded = load_config(dir.path(), dir.path(), None).unwrap();
        let view = loaded.effective_config_view(None, None).unwrap();
        let dumped = serde_json::to_string(&view).unwrap();
        for canary in [
            "literal-export-secret",
            "hardcoded-fallback-1",
            "hardcoded-fallback-2",
            "nested-json-secret-3",
            "array-json-secret-4",
            "forced-child-secret-5",
            "literal-query-secret-6",
        ] {
            assert!(!dumped.contains(canary), "leaked `{canary}` in {dumped}");
        }
        // Pure template reference & non-secret export stay readable.
        assert_eq!(
            view["services"]["api"]["environments"]["local"]["env"]["PURE_SECRET"],
            "{{ services.auth.exports.apiToken }}"
        );
        assert_eq!(
            view["services"]["auth"]["environments"]["local"]["exports"]["publicHost"],
            "auth.example.test"
        );
    }

    #[test]
    fn empty_local_override_loads_without_personal_privileges_and_annotates_presets_and_dotted_ids() {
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

            // `runtree.local.yaml` must not gain personal `runtime` privileges.
            fs::write(&local_file, "runtime:\n  allowExternalReuse: false\n").unwrap();
            let err = load_config(dir.path(), dir.path(), None).unwrap_err();
            assert_eq!(err.code, "CONFIG_UNKNOWN_FIELD");
            fs::write(&local_file, "# empty comment-only local override\n").unwrap();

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
}
