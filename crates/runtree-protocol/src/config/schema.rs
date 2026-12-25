use schemars::schema_for;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{MachineConfig, RuntreeConfig};

fn build_raw_runtree_json_schema() -> Value {
    let schema = schema_for!(RuntreeConfig);
    let mut document = serde_json::to_value(schema).expect("schema serialization should succeed");
    for (field, property) in document["properties"].as_object_mut().unwrap() {
        property["x-runtree"] = template_metadata("RuntreeConfig", field);
    }
    for (definition, schema) in document["$defs"].as_object_mut().unwrap() {
        if let Some(fields) = schema.get_mut("properties").and_then(Value::as_object_mut) {
            for (field, property) in fields {
                property["x-runtree"] = template_metadata(definition, field);
            }
        }
    }
    document["patternProperties"] = serde_json::json!({
        "^x-": {
            "description": "Optional top-level extension fields (for reusable YAML anchors), ignored after anchor expansion."
        }
    });
    document
}

/// Generates the JSON Schema document for repository `runtree.yaml`,
/// used by IDE YAML language servers and `runtree docs --schema`.
pub fn build_runtree_json_schema() -> Value {
    let mut document = build_raw_runtree_json_schema();
    if let Some(props) = document["properties"].as_object_mut() {
        props.remove("open");
        props.remove("proxy");
    }
    if let Some(defs) = document["$defs"].as_object_mut() {
        defs.remove("OpenPreferencesConfig");
        defs.remove("ProxyConfig");
    }
    // Schema output is canonical, independent of application data ordering.
    document.sort_all_objects();
    document
}

/// Generates the JSON Schema document for machine-wide `~/.runtree/config.yaml` and `/etc/runtree/config.yaml`.
pub fn build_machine_json_schema() -> Value {
    let schema = schema_for!(MachineConfig);
    let mut document = serde_json::to_value(schema).expect("schema serialization should succeed");
    document["title"] = serde_json::json!("Machine runtree configuration");
    document.sort_all_objects();
    document
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase", try_from = "String")]
pub enum ConfigMode {
    #[default]
    Fallback,
    Merge,
    Override,
}

impl ConfigMode {
    pub const ALL: [Self; 3] = [Self::Fallback, Self::Merge, Self::Override];

    pub fn name(self) -> &'static str {
        match self {
            Self::Fallback => "fallback",
            Self::Merge => "merge",
            Self::Override => "override",
        }
    }
}

// Require a scalar even for unit variants: e.g. `{merge: null}` is not a mode.
impl TryFrom<String> for ConfigMode {
    type Error = String;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::ALL
            .into_iter()
            .find(|mode| mode.name() == value)
            .ok_or_else(|| format!("Choose one of: {}.", Self::ALL.map(Self::name).join(", ")))
    }
}

/// Collect the required keys along mergeable map paths. Array items are
/// replaced wholesale, so their definitions must stay strict in every mode.
fn standalone_requirements(
    schema: &Value,
    defs: &Value,
    partial: &mut std::collections::BTreeSet<String>,
) -> Option<Value> {
    if let Some(name) = schema["$ref"]
        .as_str()
        .and_then(|s| s.strip_prefix("#/$defs/"))
    {
        if defs[name]["required"].is_array() {
            partial.insert(name.to_owned());
        }
        return standalone_requirements(&defs[name], defs, partial);
    }
    // As in config diagnostics, untagged alternatives have disjoint shapes.
    // Only the object alternative can impose required keys.
    if let Some(variants) = schema["anyOf"].as_array() {
        return variants
            .iter()
            .find_map(|v| standalone_requirements(v, defs, partial));
    }
    let mut result = serde_json::Map::new();
    if schema["required"].is_array() {
        result.insert("required".into(), schema["required"].clone());
    }
    if let Some(properties) = schema["properties"].as_object() {
        for (key, child) in properties {
            if let Some(required) = standalone_requirements(child, defs, partial) {
                result
                    .entry("properties")
                    .or_insert_with(|| serde_json::json!({}))[key] = required;
            }
        }
    }
    if schema["additionalProperties"].is_object()
        && let Some(required) =
            standalone_requirements(&schema["additionalProperties"], defs, partial)
    {
        result.insert("additionalProperties".into(), required);
    }
    (!result.is_empty()).then_some(Value::Object(result))
}

/// A merge overlay may supply a single property inside a nested definition.
/// The complete result is always checked against the repository model.
pub fn build_personal_json_schema() -> Value {
    let mut schema = build_raw_runtree_json_schema();
    let mut partial = std::collections::BTreeSet::new();
    let required = standalone_requirements(&schema, &schema["$defs"], &mut partial)
        .expect("repository configuration has required keys");
    schema.as_object_mut().unwrap().remove("required");
    for name in partial {
        schema["$defs"][name]
            .as_object_mut()
            .unwrap()
            .remove("required");
    }
    schema["title"] = serde_json::json!("Personal runtree configuration");
    schema["properties"]["configMode"] = serde_json::json!({
        "type":"string", "enum":ConfigMode::ALL, "default":ConfigMode::default(),
        "description":"Use when the repo config is absent, merge over it, or replace it."
    });
    schema["if"] = serde_json::json!({"properties":{"configMode":{"const":ConfigMode::Merge}},"required":["configMode"]});
    schema["else"] = required;
    schema.sort_all_objects();
    schema
}

fn template_metadata(definition: &str, field: &str) -> Value {
    let (mode, phase) = match (definition, field) {
        ("RuntreeConfig", "services" | "worktree" | "tasks" | "verify") => ("nested", "config"),
        ("WorktreeHooksConfig", "preRemove" | "postRemove") => ("restricted", "removal"),
        ("EnvironmentConfig", "url") => ("restricted", "endpoint"),
        ("EnvironmentConfig", "exports" | "exportsPatch") => ("recursive", "values"),
        ("EnvironmentConfig" | "SplitConfig", "command") => ("yes", "launch"),
        (
            "EnvironmentConfig",
            "dependsOn" | "requires" | "compatibleWith" | "bind" | "prepare" | "beforeStart"
            | "afterReady" | "beforeStop" | "afterStop",
        ) => ("no", "selection"),
        ("EnvironmentConfig", "links" | "splits" | "ready" | "health" | "verify" | "logs") => {
            ("nested", "launch")
        }
        ("ServiceLogsObject", "command" | "stream") => ("conditional", "launch"),
        ("EnvironmentConfig" | "TaskConfig", "envFiles") => ("paths", "environment"),
        ("EnvFileObject", "path") => ("yes", "environment"),
        ("EnvironmentConfig" | "TaskConfig", "env") => ("values", "environment"),
        ("EnvironmentConfig" | "TaskConfig", "envJson" | "envJsonPatch") => {
            ("recursive", "environment")
        }
        ("TaskConfig", "command" | "check") | ("TaskCheck", "command") => ("conditional", "task"),
        ("LinkTargetObject", "url" | "label") => ("yes", "launch"),
        ("LinkTargetObject", "query") => ("values", "launch"),
        ("ReadyCheckConfig" | "ServiceHealthObject" | "VerifyCheckConfig", key) => match key {
            "command" | "tcpSend" | "tcpExpect" | "body" => ("conditional", "launch"),
            "tcp" | "http" => ("yes", "launch"),
            "headers" | "responseHeaders" | "bodyContains" | "bodyNotContains" => {
                ("values", "launch")
            }
            "json" => ("recursive", "launch"),
            _ => ("no", "config"),
        },
        ("ServiceConfig", "environments") => ("nested", "selection"),
        _ => ("no", "config"),
    };
    let mut meta = serde_json::json!({"templates":mode, "phase":phase});
    if mode == "recursive"
        && matches!(
            field,
            "exports" | "exportsPatch" | "envJson" | "envJsonPatch"
        )
    {
        meta["nestedKeys"] = Value::from("string");
        meta["collisions"] = Value::from("lastDeclarationWins");
    }
    if mode != "no" {
        meta["context"] = Value::from(match (mode, definition, field) {
            (_, "WorktreeHooksConfig", _) => {
                "Worktree hook variables only. See `runtree docs --section templates`."
            }
            ("restricted", ..) => {
                "Only public configuration strings from {{ services.<id>.exports.<name> }}, {{ contexts.<id>.name }} or {{ contexts.<id>.values.<key> }} (including optional peer fallbacks with `?.` and `??`), including nested paths. No env, shell, route or port inputs, even transitively, and no `?? null`. See `runtree docs --section templates` (TEMPLATE_CONTEXT_UNAVAILABLE, INVALID_RESOLVED_URL)."
            }
            ("nested", ..) => "See the referenced type for individual fields.",
            (_, "TaskConfig" | "TaskCheck", _) => {
                "Task context; prepare runs before service values. interpolate controls command and check only."
            }
            (_, "EnvironmentConfig", "envFiles") => {
                "Run metadata, injected variables and selected services before loading files. Use services.<id> for endpoints."
            }
            (_, "EnvFileObject", _) => "Enclosing service or task before loading files.",
            (_, "EnvironmentConfig", "env") => {
                "Run, selected services, own endpoints and earlier environment values. Variable names are literal."
            }
            (_, "EnvironmentConfig", "envJson" | "envJsonPatch") => {
                "Run, selected services, own endpoints and earlier environment values. Variable names are literal. Nested keys use string templates."
            }
            ("conditional", "ServiceLogsObject", _) => {
                "Service launch context when interpolate is true; otherwise literal. Runtime RUNTREE_LOGS_* variables are passed in the process environment."
            }
            ("conditional", ..) => "Check context when interpolate is true; otherwise literal.",
            _ => {
                "Run, selected services and available environment and endpoint values. See `runtree docs --section templates`."
            }
        });
    }
    meta
}
