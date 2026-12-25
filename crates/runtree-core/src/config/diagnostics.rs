use super::source::{PathSegment, Source};
use runtree_protocol::{ExitCode, RuntreeError, RuntreeResult};
use serde_json::{Value, json};
use std::sync::LazyLock;

static REPO_SCHEMA: LazyLock<Value> = LazyLock::new(runtree_protocol::build_runtree_json_schema);
static MERGED_SCHEMA: LazyLock<Value> = LazyLock::new(|| {
    let mut schema = runtree_protocol::build_runtree_json_schema();
    let personal = runtree_protocol::build_personal_json_schema();
    if let (Some(dst_props), Some(src_props)) = (
        schema["properties"].as_object_mut(),
        personal["properties"].as_object(),
    ) {
        for key in ["open", "proxy"] {
            if let Some(prop) = src_props.get(key) {
                dst_props.insert(key.to_string(), prop.clone());
            }
        }
    }
    if let (Some(dst_defs), Some(src_defs)) = (
        schema["$defs"].as_object_mut(),
        personal["$defs"].as_object(),
    ) {
        for key in ["OpenPreferencesConfig", "ProxyConfig"] {
            if let Some(def) = src_defs.get(key) {
                dst_defs.insert(key.to_string(), def.clone());
            }
        }
    }
    schema
});
const MAX_ERRORS: usize = 16;

fn parse_annotated_path(lookup: &str) -> Vec<PathSegment> {
    let mut path = Vec::new();
    let mut rest = lookup;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix('.') {
            rest = after;
            continue;
        }
        if let Some(after) = rest.strip_prefix('[')
            && let Some((idx_str, tail)) = after.split_once(']')
        {
            if let Ok(idx) = idx_str.parse::<usize>() {
                path.push(PathSegment::Index(idx));
            } else if !idx_str.is_empty() {
                path.push(PathSegment::Key(idx_str.to_string()));
            }
            rest = tail;
            continue;
        }
        let end = rest.find(['.', '[']).unwrap_or(rest.len());
        let seg = &rest[..end];
        if !seg.is_empty() {
            path.push(PathSegment::Key(seg.to_string()));
        }
        rest = &rest[end..];
    }
    path
}

pub(super) fn annotate(mut error: RuntreeError, sources: &[Source]) -> RuntreeError {
    let Some(field) = error
        .details
        .as_ref()
        .and_then(|d| d.get("field"))
        .and_then(Value::as_str)
        .map(str::to_owned)
    else {
        return error;
    };
    // Strip opaque JSON-pointer suffixes (e.g. `/~k0/~name`) so errors inside
    // structured values still resolve to their enclosing configuration key.
    let lookup = field
        .split_once('/')
        .map_or(field.as_str(), |(base, _)| base);
    let path = parse_annotated_path(lookup);
    for source in sources.iter().rev() {
        if let Some(position) = source.location(&path) {
            error = error.with_detail("file", json!(source.file));
            if let Some((line, column)) = position {
                error = error
                    .with_detail("line", line.into())
                    .with_detail("column", column.into());
                error.message = format!(
                    "{}:{line}:{column}: {}",
                    source.file.display(),
                    error.message
                );
            }
            break;
        }
    }
    error.with_detail("path", field.into())
}

pub fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut curr = vec![0; b.len() + 1];
    for (i, ac) in a.chars().enumerate() {
        curr[0] = i + 1;
        for (j, &bc) in b.iter().enumerate() {
            curr[j + 1] = (prev[j + 1] + 1)
                .min(curr[j] + 1)
                .min(prev[j] + usize::from(ac != bc));
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[b.len()]
}

pub fn suggest_fields<'a>(key: &str, fields: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    if key.len() > 64 {
        return Vec::new();
    }
    let lower = key.to_ascii_lowercase();
    let mut scores = fields
        .map(|name| (edit_distance(&lower, &name.to_ascii_lowercase()), name))
        .filter(|(distance, _)| *distance <= if lower.len() < 5 { 1 } else { 2 })
        .collect::<Vec<_>>();
    scores.sort_unstable();
    scores.into_iter().take(3).map(|(_, name)| name).collect()
}

fn kind(value: &Value) -> &'static str {
    match value {
        Value::Array(_) => "array",
        Value::Object(_) => "object",
        Value::Bool(_) => "boolean",
        Value::String(_) => "string",
        Value::Null => "null",
        Value::Number(n) if n.is_f64() => "number",
        Value::Number(_) => "integer",
    }
}

// Schemars emits disjoint shapes for untagged configuration variants, plus
// oneOf string constants for enums with per-variant documentation.
fn variants<'a>(
    root_schema: &'a Value,
    schema: &'a Value,
    def: &'a str,
    out: &mut Vec<(&'a Value, &'a str)>,
) {
    if let Some(name) = schema["$ref"]
        .as_str()
        .and_then(|r| r.strip_prefix("#/$defs/"))
    {
        variants(root_schema, &root_schema["$defs"][name], name, out);
    } else if let Some(items) = schema["anyOf"].as_array() {
        for item in items {
            variants(root_schema, item, def, out);
        }
    } else {
        out.push((schema, def));
    }
}

fn types(schema: &Value) -> Vec<&str> {
    match &schema["type"] {
        Value::String(name) => vec![name],
        Value::Array(names) => names.iter().filter_map(Value::as_str).collect(),
        _ => vec!["string"], // documented enum variants
    }
}

fn display_path(parts: &[PathSegment]) -> String {
    let mut path = String::new();
    for seg in parts {
        match seg {
            PathSegment::Index(idx) => {
                path.push_str(&format!("[{idx}]"));
            }
            PathSegment::Key(key) => {
                if !path.is_empty() {
                    path.push('.');
                }
                if runtree_protocol::is_valid_identifier(key) {
                    path.push_str(key);
                } else {
                    path.push_str("<key>");
                }
            }
        }
    }
    path
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LiteralMode {
    None,
    /// Reject runtree `{{ ... }}` templates while permitting POSIX shell `${VAR}` syntax.
    NoRuntreeTemplates,
    /// Reject both `{{ ... }}` and `${...}` syntax.
    Strict,
}

impl LiteralMode {
    fn combine(self, other: Self) -> Self {
        match (self, other) {
            (Self::Strict, _) | (_, Self::Strict) => Self::Strict,
            (Self::NoRuntreeTemplates, _) | (_, Self::NoRuntreeTemplates) => {
                Self::NoRuntreeTemplates
            }
            (Self::None, Self::None) => Self::None,
        }
    }

    fn rejects(self, raw: &str) -> bool {
        match self {
            Self::None => false,
            Self::NoRuntreeTemplates => raw.contains("{{"),
            Self::Strict => runtree_protocol::has_interpolation(raw),
        }
    }
}

struct IssueRecord {
    file: Option<String>,
    line: Option<usize>,
    column: Option<usize>,
    code: String,
    definition: String,
    raw_message: String,
    location_prefix: String,
    path: String,
    affected_paths: Vec<String>,
    hint: String,
    details: Value,
}

struct Diagnostics<'a> {
    root_schema: &'a Value,
    sources: &'a [Source],
    path: Vec<PathSegment>,
    issues: Vec<IssueRecord>,
    complete: bool,
}

impl Diagnostics<'_> {
    fn last_key(&self) -> Option<&str> {
        match self.path.last() {
            Some(PathSegment::Key(key)) => Some(key.as_str()),
            _ => None,
        }
    }

    fn issue(&mut self, def: &str, message: &str, hint: &str, mut details: Value) {
        let path = if self.path.is_empty() {
            "<root>".into()
        } else {
            display_path(&self.path)
        };
        let mut location_prefix = String::new();
        let mut file = None;
        let mut line = None;
        let mut column = None;
        let source_path = if details["missing"] == true {
            &self.path[..self.path.len().saturating_sub(1)]
        } else {
            &self.path
        };
        for source in self.sources.iter().rev() {
            if source_path.is_empty()
                && self.complete
                && def == "RuntreeConfig"
                && source.file != self.sources[0].file
            {
                continue;
            }
            if let Some(mark) = source.location(source_path) {
                let file_str = source.file.display().to_string();
                location_prefix = file_str.clone();
                details["file"] = json!(file_str);
                file = Some(file_str);
                if let Some((ln, col)) = mark {
                    details["line"] = json!(ln);
                    details["column"] = json!(col);
                    line = Some(ln);
                    column = Some(col);
                    location_prefix.push_str(&format!(":{ln}:{col}"));
                }
                location_prefix.push_str(": ");
                break;
            }
        }
        let code = details
            .get("code")
            .and_then(Value::as_str)
            .unwrap_or("CONFIG_INVALID")
            .to_string();
        if details.get("code").is_none() {
            details["code"] = json!(code);
        }
        if line.is_some()
            && column.is_some()
            && let Some(existing) = self.issues.iter_mut().find(|existing| {
                existing.file == file
                    && existing.line == line
                    && existing.column == column
                    && existing.code == code
                    && existing.definition == def
                    && existing.raw_message == message
            })
        {
            if !existing.affected_paths.contains(&path) {
                existing.affected_paths.push(path);
            }
            return;
        }
        if self.issues.len() >= MAX_ERRORS {
            return;
        }
        details["path"] = json!(path);
        details["definition"] = json!(def);
        let docs = format!("See `runtree docs --schema {def} --fields-only`.");
        let full_hint = format!("{hint} {docs}");
        self.issues.push(IssueRecord {
            file,
            line,
            column,
            code,
            definition: def.to_string(),
            raw_message: message.to_string(),
            location_prefix,
            affected_paths: vec![path.clone()],
            path,
            hint: full_hint,
            details,
        });
    }

    fn unknown(&mut self, def: &str, key: &str, fields: Vec<&str>) {
        let mut suggestions = suggest_fields(key, fields.iter().copied());
        let hint = match (def, key) {
            ("RoutingGlobalConfig", "protocol") => {
                suggestions = vec!["https"];
                "Use routing.https: true for project HTTPS or route.protocol: https on an individual direct route.".into()
            }
            ("ServiceRouteObject", "https") => {
                suggestions = vec!["protocol"];
                "Set route.protocol on a direct route or routing.https for the project.".into()
            }
            ("ServiceConfig", _)
                if self.root_schema["$defs"]["EnvironmentConfig"]["properties"]
                    .get(key)
                    .is_some() =>
            {
                format!("Move `{key}` under environments.<name> on this service.")
            }
            _ if !suggestions.is_empty() => {
                format!("Did you mean `{}`?", suggestions.join("` or `"))
            }
            _ => format!("Supported fields: {}.", fields.join(", ")),
        };
        let mut parent = self.path.clone();
        let suggestions = suggestions
            .iter()
            .map(|name| {
                if let Some(last) = parent.last_mut() {
                    *last = PathSegment::Key(name.to_string());
                }
                display_path(&parent)
            })
            .collect::<Vec<_>>();
        self.issue(
            def,
            "unknown field",
            &hint,
            json!({
                "code":"CONFIG_UNKNOWN_FIELD", "suggestions":suggestions, "available":fields
            }),
        );
    }

    fn visit(&mut self, value: &Value, schema: &Value, parent: &str, literal: LiteralMode) {
        if self.issues.len() >= MAX_ERRORS || schema == true {
            return;
        }
        if value.as_str().is_some_and(|raw| literal.rejects(raw)) {
            let hint = match (parent, self.last_key()) {
                ("PrerequisiteCheckConfig", Some("command")) => {
                    "Prerequisites run statically during `runtree doctor --services` and do not expand runtree templates. Use a literal check here, or move context/selection-dependent checks into a `prepare` task (supports `{{ contexts.* }}` and `{{ worktree.* }}`) or `beforeStart`/`verify` (supports `{{ services.* }}`)."
                }
                ("PrerequisiteCheckConfig", _) => {
                    "Prerequisites run statically during `runtree doctor --services` and require literal fields. Move selection-dependent checks into a `prepare`, `beforeStart`, or `verify` step."
                }
                ("EnvCommandObject", Some("command")) | (_, Some("envCommand")) => {
                    "`envCommand` runs literally before service template expansion and does not expand `{{ ... }}` templates. Pass shell variables directly (`$VAR` / `${VAR}`) or supply derived values via `env:` or `exports:`."
                }
                _ => {
                    "Use a literal here. See `runtree docs --section templates` for supported contexts."
                }
            };
            self.issue(
                parent,
                "does not support interpolation",
                hint,
                json!({"code":"TEMPLATE_NOT_SUPPORTED","field":display_path(&self.path)}),
            );
            return;
        }
        // An unconstrained serde_json::Value (e.g. a verification request
        // body) may carry descriptions and template metadata only.
        if ["type", "$ref", "anyOf", "oneOf", "enum"]
            .iter()
            .all(|k| schema.get(k).is_none())
        {
            return;
        }
        let mut choices = Vec::new();
        variants(self.root_schema, schema, parent, &mut choices);
        let actual = kind(value);
        let Some((schema, def)) = choices
            .iter()
            .copied()
            .find(|(s, _)| types(s).contains(&actual))
        else {
            let expected = choices
                .iter()
                .flat_map(|(s, _)| types(s))
                .collect::<Vec<_>>();
            let type_hint = if self.last_key() == Some("shell") && schema.get("x-runtree").is_some()
            {
                "Supply the interpreter and arguments as one string, e.g. `shell: /bin/sh -c`."
            } else if self.last_key() == Some("skipIfReused") && actual == "boolean" {
                "`skipIfReused` expects a service ID string (e.g. `skipIfReused: db`), not a boolean — it skips this prerequisite when that named service is reused externally."
            } else if self.last_key() == Some("prerequisites") && actual == "array" {
                "Declare `prerequisites` as a keyed YAML map, e.g. `prerequisites: { tool: { command: \"command -v tool\", hint: \"Install tool.\" } }`."
            } else if self.last_key() == Some("links") && actual == "array" {
                "Declare `links` as a keyed YAML map, e.g. `links: { docs: \"{{ origin }}/docs\" }` or `links: { docs: { label: \"Docs\", url: \"{{ origin }}/docs\" } }`."
            } else {
                "Use the declared YAML type."
            };
            self.issue(
                parent,
                &format!("expected {}, got {actual}", expected.join(" or ")),
                type_hint,
                json!({"expected":expected,"actual":actual}),
            );
            return;
        };
        let allowed = schema["enum"]
            .as_array()
            .into_iter()
            .flatten()
            .chain(
                schema["oneOf"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|v| &v["const"]),
            )
            .filter_map(Value::as_str)
            .collect::<Vec<_>>();
        if !allowed.is_empty() && !allowed.contains(&value.as_str().unwrap_or_default()) {
            self.issue(
                parent,
                "invalid option",
                &format!("Choose one of: {}.", allowed.join(", ")),
                json!({"available":allowed}),
            );
        }
        if let Some(n) = value.as_f64()
            && (schema["minimum"].as_f64().is_some_and(|min| n < min)
                || schema["maximum"].as_f64().is_some_and(|max| n > max))
        {
            let range = match schema.get("maximum") {
                Some(max) => format!("Use {} through {max}.", schema["minimum"]),
                None => format!("Use a value of at least {}.", schema["minimum"]),
            };
            self.issue(
                parent,
                "integer outside the allowed range",
                &range,
                json!({"minimum":schema["minimum"],"maximum":schema["maximum"]}),
            );
        }
        if let Some(items) = value.as_array() {
            for (i, item) in items.iter().enumerate() {
                self.path.push(PathSegment::Index(i));
                self.visit(item, &schema["items"], def, literal);
                self.path.pop();
            }
        }
        let Some(map) = value.as_object() else { return };
        let before = self.issues.len();
        for (key, child) in map {
            self.path.push(PathSegment::Key(key.clone()));
            if let Some(property) = schema["properties"].get(key) {
                // Derive literal enforcement from schema `x-runtree.templates == "no"`.
                // Literal shell commands disallow runtree `{{ ... }}` templates while allowing
                // POSIX shell `${VAR}` expansion; prose fields (`description`, `hint`, `notes`)
                // remain unchecked.
                let field_mode = if (def == "PrerequisiteCheckConfig" && key == "command")
                    || (def == "EnvCommandObject" && key == "command")
                    || (key == "envCommand" && child.is_string())
                {
                    LiteralMode::NoRuntreeTemplates
                } else if matches!(
                    key.as_str(),
                    "description" | "hint" | "notes" | "prerequisites" | "envCommand"
                ) || (def == "LinkTargetObject" && key == "app")
                {
                    LiteralMode::None
                } else if property
                    .get("x-runtree")
                    .and_then(|meta| meta.get("templates"))
                    .and_then(Value::as_str)
                    == Some("no")
                {
                    LiteralMode::Strict
                } else {
                    LiteralMode::None
                };
                self.visit(child, property, def, literal.combine(field_mode));
            } else if def == "RuntreeConfig" && key.starts_with("x-") {
                // Top-level YAML extension keys (for reusable anchors) are permitted and
                // stripped after anchor expansion; expanded targets are validated in place.
            } else if schema["additionalProperties"] == false {
                let fields = schema["properties"]
                    .as_object()
                    .map(|props| props.keys().map(String::as_str).collect())
                    .unwrap_or_default();
                self.unknown(def, key, fields);
            } else if schema["additionalProperties"].is_object() {
                self.visit(child, &schema["additionalProperties"], def, literal);
            }
            self.path.pop();
        }
        // A misspelling may account for a missing required key.
        if self.complete && self.issues.len() == before {
            for key in schema["required"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                if !map.contains_key(key) {
                    self.path.push(PathSegment::Key(key.into()));
                    self.issue(
                        def,
                        "missing required field",
                        &format!("Add `{key}` to this mapping."),
                        json!({"missing":true}),
                    );
                    self.path.pop();
                }
            }
        }
    }

    fn finish(self) -> RuntreeResult<()> {
        if self.issues.is_empty() {
            return Ok(());
        }
        let rendered: Vec<Value> = self
            .issues
            .into_iter()
            .map(|mut rec| {
                let extra = rec.affected_paths.len().saturating_sub(1);
                let msg = if extra > 0 {
                    rec.details["affectedPaths"] = json!(rec.affected_paths);
                    format!(
                        "{}{} (and {extra} other anchored path{}): {}",
                        rec.location_prefix,
                        rec.path,
                        if extra == 1 { "" } else { "s" },
                        rec.raw_message
                    )
                } else {
                    format!("{}{}: {}", rec.location_prefix, rec.path, rec.raw_message)
                };
                rec.details["message"] = json!(msg);
                rec.details["hint"] = json!(rec.hint);
                rec.details
            })
            .collect();
        let first = &rendered[0];
        let message = rendered
            .iter()
            .enumerate()
            .map(|(i, issue)| {
                let text = issue["message"].as_str().unwrap();
                if i == 0 {
                    text.into()
                } else {
                    format!("{text}. {}", issue["hint"].as_str().unwrap())
                }
            })
            .collect::<Vec<String>>()
            .join("\n");
        let mut error = RuntreeError::new(
            first["code"].as_str().unwrap(),
            message,
            ExitCode::InvalidArgs,
        )
        .with_hint(first["hint"].as_str().unwrap());
        for (key, value) in first.as_object().unwrap() {
            if !matches!(key.as_str(), "message" | "hint" | "code") {
                error = error.with_detail(key, value.clone());
            }
        }
        Err(error.with_detail("issues", Value::Array(rendered)))
    }
}

pub(super) fn check(
    raw: &Value,
    sources: &[Source],
    complete: bool,
    allow_personal_prefs: bool,
) -> RuntreeResult<()> {
    let root_schema: &Value = if allow_personal_prefs {
        &MERGED_SCHEMA
    } else {
        &REPO_SCHEMA
    };
    let mut diagnostics = Diagnostics {
        root_schema,
        sources,
        complete,
        path: vec![],
        issues: vec![],
    };
    diagnostics.visit(raw, root_schema, "RuntreeConfig", LiteralMode::None);
    diagnostics.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_fixed_object_rejects_an_extra_key() {
        let machine_schema = runtree_protocol::build_machine_json_schema();
        for (root_name, root_schema) in [
            ("RuntreeConfig", &*REPO_SCHEMA),
            ("RuntreeConfig", &*MERGED_SCHEMA),
            ("MachineConfig", &machine_schema),
        ] {
            for (def, schema) in root_schema["$defs"]
                .as_object()
                .unwrap()
                .iter()
                .map(|(n, s)| (n.as_str(), s))
                .chain([(root_name, root_schema)])
            {
                if !schema["properties"].is_object() {
                    continue;
                }
                let mut diagnostics = Diagnostics {
                    root_schema,
                    sources: &[],
                    complete: false,
                    path: vec![],
                    issues: vec![],
                };
                diagnostics.visit(
                    &json!({"undeclared":"private-value"}),
                    schema,
                    def,
                    LiteralMode::None,
                );
                let error = diagnostics.finish().unwrap_err();
                assert_eq!(error.code, "CONFIG_UNKNOWN_FIELD", "{root_name}::{def}");
                assert_eq!(error.details.as_ref().unwrap()["definition"], def);
                assert!(!format!("{error:?}").contains("private-value"));
            }
        }
    }

    #[test]
    fn application_objects_are_opaque_and_named_maps_keep_their_types() {
        let payload = json!({"command":{"typo":1}, "modes":[false, "extra"]});
        let raw = json!({"services":{"app":{"environments":{"dev":{
            "env":{"CUSTOM":"text"}, "ports":{"channel":"auto"},
            "envJson":{"DATA":payload}, "envJsonPatch":{"DATA":payload},
            "exports":{"data":payload}, "exportsPatch":{"data":payload},
            "verify":{"probe":{"body":payload,"json":{"x":payload},"headers":{"X-Flag":"true"}}}
        }}}}});
        check(&raw, &[], false, false).unwrap();
    }

    #[test]
    fn literal_prerequisites_reject_runtree_templates_but_allow_shell_vars() {
        let valid = json!({
            "version": 1,
            "project": "demo",
            "prerequisites": {
                "auth": {
                    "command": "test -n \"${CLOUD_PROFILE:-default}\"",
                    "hint": "Set ${CLOUD_PROFILE} or use {{ contexts.tier.name }} in prepare",
                    "description": "Checks ${CLOUD_PROFILE}"
                }
            },
            "services": {
                "app": {
                    "environments": {
                        "local": {
                            "command": "./run",
                            "envCommand": "echo TOKEN=${HOST_TOKEN}"
                        }
                    }
                }
            }
        });
        check(&valid, &[], true, false).unwrap();

        let invalid = json!({
            "version": 1,
            "project": "demo",
            "prerequisites": {
                "cmd_tpl": { "command": "test -f {{ worktree.path }}/cfg" },
                "file_tpl": { "file": "{{ contexts.tier.name }}.cfg" }
            },
            "worktree": {
                "copy": ["{{ worktree.slug }}/.env"]
            },
            "services": {
                "app": {
                    "environments": {
                        "local": {
                            "command": "./run",
                            "envCommand": "./fetch {{ contexts.tier.name }}"
                        }
                    }
                }
            }
        });
        let err = check(&invalid, &[], true, false).unwrap_err();
        assert_eq!(err.code, "TEMPLATE_NOT_SUPPORTED");
        let issues = err.details.as_ref().unwrap()["issues"].as_array().unwrap();
        assert_eq!(issues.len(), 4, "{issues:?}");
        assert!(issues[0]["hint"].as_str().unwrap().contains("prepare"));
    }

    #[test]
    fn schema_driven_literal_mode_and_numeric_map_keys_behave_accurately() {
        // Numeric map key `"2025"` renders as `.2025`, never `[2025]`.
        let numeric_key = json!({
            "version": 1,
            "project": "demo",
            "services": {
                "2025": {
                    "environments": {
                        "local": { "command": "./run", "unknownField": true }
                    }
                }
            }
        });
        let err = check(&numeric_key, &[], true, false).unwrap_err();
        assert_eq!(
            err.details.as_ref().unwrap()["path"],
            "services.2025.environments.local.unknownField"
        );

        // `shell` on tasks/envCommand and `project` reject templates; `envCommand.shell`
        // does not emit the contradictory `$VAR` command hint.
        let bad = json!({
            "version": 1,
            "project": "${PROJ}",
            "services": {
                "api": {
                    "environments": {
                        "local": {
                            "command": "./run",
                            "envCommand": {
                                "command": "echo ${OK}",
                                "shell": "${SHELL} -c"
                            }
                        }
                    }
                }
            },
            "tasks": {
                "prep": {
                    "command": "echo hi",
                    "shell": "{{ worktree.path }}/sh"
                }
            }
        });
        let err = check(&bad, &[], true, false).unwrap_err();
        assert_eq!(err.code, "TEMPLATE_NOT_SUPPORTED");
        let issues = err.details.as_ref().unwrap()["issues"].as_array().unwrap();
        assert_eq!(issues.len(), 3, "{issues:?}");
        let shell_issue = issues
            .iter()
            .find(|i| i["path"] == "services.api.environments.local.envCommand.shell")
            .expect("envCommand.shell issue");
        assert!(
            !shell_issue["hint"].as_str().unwrap().contains("$VAR"),
            "envCommand.shell must not suggest $VAR: {shell_issue:?}"
        );
    }

    #[test]
    fn root_x_extension_keys_pass_while_nested_x_keys_and_array_maps_emit_hints() {
        let valid_root_x = json!({
            "version": 1,
            "project": "demo",
            "x-common-env": { "FOO": "bar" },
            "services": {
                "app": { "environments": { "local": { "command": "./run" } } }
            }
        });
        check(&valid_root_x, &[], true, false).unwrap();

        let nested_x = json!({
            "version": 1,
            "project": "demo",
            "services": {
                "app": {
                    "environments": {
                        "local": { "command": "./run", "x-nested": true }
                    }
                }
            }
        });
        let nested_err = check(&nested_x, &[], true, false).unwrap_err();
        assert_eq!(nested_err.code, "CONFIG_UNKNOWN_FIELD");

        let array_maps = json!({
            "version": 1,
            "project": "demo",
            "prerequisites": [{ "command": "command -v tool" }],
            "services": {
                "app": {
                    "environments": {
                        "local": {
                            "command": "./run",
                            "links": [{ "url": "{{ origin }}/docs" }]
                        }
                    }
                }
            }
        });
        let map_err = check(&array_maps, &[], true, false).unwrap_err();
        let issues = map_err.details.as_ref().unwrap()["issues"]
            .as_array()
            .unwrap();
        assert_eq!(issues.len(), 2, "{issues:?}");
        let prereq_hint = issues
            .iter()
            .find(|i| i["path"] == "prerequisites")
            .unwrap()["hint"]
            .as_str()
            .unwrap();
        assert!(
            prereq_hint.contains("keyed YAML map") && prereq_hint.contains("prerequisites:"),
            "{prereq_hint}"
        );
        let links_hint = issues
            .iter()
            .find(|i| i["path"] == "services.app.environments.local.links")
            .unwrap()["hint"]
            .as_str()
            .unwrap();
        assert!(
            links_hint.contains("keyed YAML map") && links_hint.contains("links:"),
            "{links_hint}"
        );
    }
}
