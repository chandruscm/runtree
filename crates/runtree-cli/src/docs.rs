use std::collections::BTreeMap;
use std::io::{self, Write};

use serde_json::json;

use runtree_core::docs::{list_doc_sections, render_built_in_docs, render_doc_section};
use runtree_protocol::{ExitCode, RuntreeError, RuntreeResult, build_runtree_json_schema};

use crate::cli_args::{Commands, VERSION};
use crate::output::{outln, print_json_ok};

pub(crate) fn handle_docs_cmd(cmd: Commands, g_json: bool) -> RuntreeResult<ExitCode> {
    match cmd {
        Commands::Docs {
            fields_only: true,
            section,
            field,
            def,
            ..
        } if section.is_some()
            || field.is_some()
            || def
                .as_deref()
                .is_some_and(|s| s.eq_ignore_ascii_case("list")) =>
        {
            Err(RuntreeError::new(
                "INVALID_ARGS",
                "`--fields-only` expects a schema definition, not a section, list or single field.",
                ExitCode::InvalidArgs,
            )
            .with_hint("Run `runtree docs --schema EnvironmentConfig --fields-only --json`."))
        }
        Commands::Docs {
            section: Some(sec), ..
        } => {
            let sections = list_doc_sections();
            if sec.eq_ignore_ascii_case("list") {
                if g_json {
                    print_json_ok(
                        json!({
                            "sections": sections,
                            "hint": "Run `runtree docs --section <name>` to read a single section without truncation."
                        }),
                        &[],
                    );
                } else {
                    outln!("Available documentation sections (`runtree docs --section <name>`):");
                    for s in &sections {
                        outln!("  - {s}");
                    }
                }
                return Ok(ExitCode::Ok);
            }
            let Some(body) = render_doc_section(&sec) else {
                let mut err = RuntreeError::new(
                    "SECTION_NOT_FOUND",
                    format!("Documentation section \"{sec}\" not found"),
                    ExitCode::NotFound,
                );
                let hint = if let Some((suggested, note)) = suggest_doc_section(&sec, &sections) {
                    err = err.with_detail("suggestedSection", json!(suggested));
                    if let Some(note) = note {
                        format!(
                            "{note} Run `runtree docs --section {suggested}`. Available sections: {}",
                            sections.join(", ")
                        )
                    } else {
                        format!(
                            "Did you mean `{suggested}`? Run `runtree docs --section {suggested}`. Available sections: {}",
                            sections.join(", ")
                        )
                    }
                } else {
                    format!("Available sections: {}", sections.join(", "))
                };
                return Err(err.with_hint(hint));
            };
            if g_json {
                print_json_ok(
                    json!({
                        "version": VERSION,
                        "section": sec.to_ascii_lowercase(),
                        "docs": body,
                    }),
                    &[],
                );
            } else {
                return write_document(&format!("{body}\n"));
            }
            Ok(ExitCode::Ok)
        }
        Commands::Docs {
            schema,
            compact,
            props,
            fields_only,
            field,
            def,
            ..
        } if schema || props || fields_only || field.is_some() || def.is_some() => {
            let text = render_schema_output(
                def.as_deref(),
                compact,
                props,
                field.as_deref(),
                fields_only,
                g_json,
            )?;
            write_document(&format!("{text}\n"))
        }
        Commands::Schema => {
            let text = render_schema_output(None, false, false, None, false, false)?;
            write_document(&format!("{text}\n"))
        }
        Commands::Docs { .. } => {
            if g_json {
                print_json_ok(
                    json!({ "version": VERSION, "docs": render_built_in_docs() }),
                    &[],
                );
            } else {
                return write_document(render_built_in_docs());
            }
            Ok(ExitCode::Ok)
        }
        _ => unreachable!(),
    }
}

fn collect_transitive_refs(
    val: &serde_json::Value,
    all_defs: &serde_json::Map<String, serde_json::Value>,
    out: &mut serde_json::Map<String, serde_json::Value>,
) {
    match val {
        serde_json::Value::Object(map) => {
            if let Some(serde_json::Value::String(ref_str)) = map.get("$ref")
                && let Some(target) = ref_str.strip_prefix("#/$defs/")
                && !out.contains_key(target)
                && let Some(def_val) = all_defs.get(target)
            {
                out.insert(target.to_string(), def_val.clone());
                collect_transitive_refs(def_val, all_defs, out);
            }
            for v in map.values() {
                collect_transitive_refs(v, all_defs, out);
            }
        }
        serde_json::Value::Array(arr) => {
            for v in arr {
                collect_transitive_refs(v, all_defs, out);
            }
        }
        _ => {}
    }
}

fn resolve_schema_alias(raw: &str) -> &str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "worktree" | "worktreeconfig" | "worktrees" => "WorktreeHooksConfig",
        "routing" | "routingconfig" => "RoutingGlobalConfig",
        "reuseexternal" | "detect" | "detectconfig" => "DetectRuleConfig",
        "route" | "routeconfig" => "ServiceRouteConfig",
        "service" | "services" => "ServiceConfig",
        "context" | "contexts" => "ContextRecord",
        "task" | "tasks" => "TaskConfig",
        "check" | "taskcheck" | "task.check" => "TaskCheck",
        "watch" | "taskwatch" | "task.watch" => "TaskWatch",
        "open" => "OpenPreferencesConfig",
        "ports" => "ServicePortsConfig",
        "env" | "envconfig" | "environment" | "environments" | "secrets" | "redaction" => {
            "EnvironmentConfig"
        }
        "ready" | "readyconfig" | "readycheck" => "ReadyCheckConfig",
        "health" | "healthconfig" | "healthcheck" | "servicehealthconfig" => "ServiceHealthConfig",
        "verify" | "verifyconfig" | "verifycheck" => "VerifyCheckConfig",
        "link" | "linkconfig" | "links" => "LinkTarget",
        "logs" | "servicelogs" | "servicelogsconfig" | "servicelogsobject" => "ServiceLogsConfig",
        "envfile" | "envfiles" | "envfileconfig" => "EnvFileEntry",
        "envcommand" | "envcommandconfig" => "EnvCommandConfig",
        "proxy" => "ProxyConfig",
        "split" | "splits" => "SplitConfig",
        "prerequisite" | "prerequisites" | "prereq" | "prereqs" => "PrerequisiteCheckConfig",
        "routemode" => "RouteMode",
        "routeprotocol" => "RouteProtocol",
        "limits" | "servicelimits" | "servicelimitsconfig" => "ServiceLimitsConfig",
        "limitaction" => "LimitAction",
        "stdio" | "stdiomode" => "StdioMode",
        "machineconfig" => "machine",
        "personalconfig" => "personal",
        "policy" | "policyconfig" => "PolicyConfig",
        "machinelimits" | "machinelimitsconfig" => "MachineLimitsConfig",
        "confirmmode" => "ConfirmMode",
        "machinerouting" | "machineroutingdefaults" => "MachineRoutingDefaults",
        "machineruntime" | "machineruntimeconfig" => "MachineRuntimeConfig",
        "machineworktree" | "machineworktreeconfig" => "MachineWorktreeConfig",
        _ => raw.trim(),
    }
}

fn split_camel_tokens(s: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    for ch in s.chars() {
        if !ch.is_ascii_alphanumeric() {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
            continue;
        }
        if ch.is_ascii_uppercase() && !current.is_empty() {
            tokens.push(std::mem::take(&mut current));
        }
        current.push(ch.to_ascii_lowercase());
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

fn suggest_schema_defs<'a>(query: &str, names: &[&'a str]) -> Vec<&'a str> {
    let q = query.trim().to_ascii_lowercase();
    let q_stem = q.strip_suffix("config").unwrap_or(&q);
    let q_tokens: Vec<String> = split_camel_tokens(query.trim())
        .into_iter()
        .filter(|t| t.len() >= 4 && !matches!(t.as_str(), "config" | "confg" | "object"))
        .collect();
    let prioritize_root = matches!(
        q_stem,
        "project" | "preset" | "presets" | "root" | "runtree" | "config" | "defaultpreset"
    ) || matches!(
        q.as_str(),
        "projectconfig" | "presetconfig" | "presetsconfig" | "rootconfig"
    );
    let mut scored: Vec<(usize, &'a str)> = Vec::new();
    for &name in names {
        let lower = name.to_ascii_lowercase();
        if lower.contains(&q) || (!q_stem.is_empty() && lower.contains(q_stem)) {
            scored.push((0, name));
            continue;
        }
        if !q_tokens.is_empty() && q_tokens.iter().any(|t| lower.contains(t.as_str())) {
            scored.push((1, name));
            continue;
        }
        let dist = runtree_core::config::edit_distance(&q, &lower);
        if dist <= 5 {
            scored.push((dist + 1, name));
        }
    }
    scored.sort_by_key(|(d, n)| (*d, *n));
    let mut out: Vec<&'a str> = Vec::with_capacity(3);
    if prioritize_root {
        out.push("RuntreeConfig");
    }
    for (_, name) in scored {
        if out.len() >= 3 {
            break;
        }
        if !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

fn suggest_doc_section<'a>(
    query: &str,
    sections: &[&'a str],
) -> Option<(&'a str, Option<&'static str>)> {
    let q = query.trim().to_ascii_lowercase();
    let mapped = match q.as_str() {
        "preset" | "presets" | "selection" | "selections" | "context" | "contexts"
        | "dependencies" | "dependson" | "requires" => Some((
            "composition",
            Some("Presets, selections and contexts are documented in `composition`."),
        )),
        "prerequisite" | "prerequisites" | "prereq" | "prereqs" | "doctor" | "checks"
        | "verification" => Some((
            "verify",
            Some("Machine prerequisites and application checks are documented in `verify`."),
        )),
        "port" | "ports" | "proxy" | "route" | "routes" | "tls" | "https" => Some((
            "routing",
            Some("HTTP routes, named TCP ports and TLS are documented in `routing`."),
        )),
        "dotenv" | "envfiles" | "secrets" | "redaction" | "exports" => Some((
            "env",
            Some("Environment files, exports and provenance redaction are documented in `env`."),
        )),
        "logs" | "log" | "traffic" | "marks" | "mark" | "cursors" | "cursor" | "checkpoints" => {
            Some((
                "agents",
                Some(
                    "Log summaries, cursors, marks, request correlation and proxy traffic are documented in `agents`.",
                ),
            ))
        }
        "readiness" | "health" | "probes" => Some((
            "ready",
            Some("Readiness and health probes are documented in `ready`."),
        )),
        "hooks" | "watch" | "prepare" | "task" => Some((
            "tasks",
            Some("Lifecycle tasks, watch triggers and timeouts are documented in `tasks`."),
        )),
        "worktree" | "personal" | "cleanup" => Some((
            "worktrees",
            Some("Worktree setup, personal configs and cleanup are documented in `worktrees`."),
        )),
        "exit" | "exitcode" | "exitcodes" | "codes" => Some((
            "exit-codes",
            Some("Semantic exit codes are documented in `exit-codes`."),
        )),
        _ => None,
    };
    if let Some((target, note)) = mapped
        && let Some(&exact) = sections.iter().find(|&&s| s == target)
    {
        return Some((exact, note));
    }
    let mut best: Option<(usize, &'a str)> = None;
    for &sec in sections {
        let dist = runtree_core::config::edit_distance(&q, sec);
        if dist <= 3 && best.is_none_or(|(d, _)| dist < d) {
            best = Some((dist, sec));
        }
    }
    best.map(|(_, s)| (s, None))
}

fn summarize_schema_prop(val: &serde_json::Value) -> serde_json::Value {
    let Some(map) = val.as_object() else {
        return val.clone();
    };
    let mut out = serde_json::Map::new();
    for key in ["type", "$ref", "enum", "const", "default", "description"] {
        if let Some(v) = map.get(key) {
            out.insert(key.to_string(), v.clone());
        }
    }
    if let Some(items) = map.get("items") {
        out.insert("items".into(), summarize_schema_prop(items));
    }
    if let Some(ap) = map.get("additionalProperties") {
        if ap.is_object() {
            out.insert("additionalProperties".into(), summarize_schema_prop(ap));
        } else {
            out.insert("additionalProperties".into(), ap.clone());
        }
    }
    for union_key in ["anyOf", "oneOf"] {
        if let Some(serde_json::Value::Array(arr)) = map.get(union_key) {
            let summarized: Vec<serde_json::Value> =
                arr.iter().map(summarize_schema_prop).collect();
            out.insert(union_key.to_string(), serde_json::Value::Array(summarized));
        }
    }
    if out.is_empty() {
        val.clone()
    } else {
        serde_json::Value::Object(out)
    }
}

fn build_shallow_props_summary(
    def_name: &str,
    schema_val: &serde_json::Value,
    defs_map: &serde_json::Map<String, serde_json::Value>,
) -> serde_json::Value {
    let mut obj = serde_json::Map::new();
    obj.insert("definition".into(), json!(def_name));
    if let Some(desc) = schema_val.get("description") {
        obj.insert("description".into(), desc.clone());
    }
    if let Some(req) = schema_val.get("required") {
        obj.insert("required".into(), req.clone());
    }
    if let Some(props) = schema_val.get("properties").and_then(|v| v.as_object()) {
        let mut summary_props = serde_json::Map::new();
        for (k, v) in props {
            summary_props.insert(k.clone(), summarize_schema_prop(v));
        }
        obj.insert(
            "properties".into(),
            serde_json::Value::Object(summary_props),
        );
        obj.insert(
            "hint".into(),
            json!(format!(
                "Run `runtree docs --schema {def_name} --field <name> --compact` to inspect a single field and its referenced types."
            )),
        );
    } else {
        // Union / enum schema (e.g. ServiceRouteConfig, LinkTarget): include shallow variants
        let mut shallow = schema_val.clone();
        if let Some(map) = shallow.as_object_mut() {
            map.remove("$defs");
        }
        obj.insert("schema".into(), summarize_schema_prop(&shallow));
        // Also list any referenced object variant definitions for convenience
        let mut variant_defs = Vec::new();
        for union_key in ["anyOf", "oneOf"] {
            if let Some(arr) = schema_val.get(union_key).and_then(|v| v.as_array()) {
                for item in arr {
                    if let Some(r) = item.get("$ref").and_then(|v| v.as_str())
                        && let Some(name) = r.strip_prefix("#/$defs/")
                        && defs_map.contains_key(name)
                    {
                        variant_defs.push(name.to_string());
                    }
                }
            }
        }
        if !variant_defs.is_empty() {
            obj.insert("variantDefs".into(), json!(variant_defs));
        }
    }
    serde_json::Value::Object(obj)
}

fn find_property_on_schema<'a>(
    schema_val: &'a serde_json::Value,
    defs_map: &'a serde_json::Map<String, serde_json::Value>,
    field_name: &str,
) -> (Option<(String, &'a serde_json::Value, bool)>, Vec<String>) {
    let mut available = Vec::new();
    let collect_from_obj = |obj: &'a serde_json::Value,
                            avail: &mut Vec<String>|
     -> Option<(String, &'a serde_json::Value, bool)> {
        let props = obj.get("properties").and_then(|v| v.as_object())?;
        let req_list: Vec<&str> = obj
            .get("required")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str()).collect())
            .unwrap_or_default();
        for (k, v) in props {
            if !avail.iter().any(|x| x == k) {
                avail.push(k.clone());
            }
            if k.eq_ignore_ascii_case(field_name) {
                let is_req = req_list.iter().any(|r| r == k);
                return Some((k.clone(), v, is_req));
            }
        }
        None
    };

    if let Some(found) = collect_from_obj(schema_val, &mut available) {
        available.sort_unstable();
        return (Some(found), available);
    }

    // Check union variants (e.g. ServiceRouteConfig -> ServiceRouteObject)
    for union_key in ["anyOf", "oneOf"] {
        if let Some(arr) = schema_val.get(union_key).and_then(|v| v.as_array()) {
            for branch in arr {
                let resolved = branch
                    .get("$ref")
                    .and_then(|v| v.as_str())
                    .and_then(|r| r.strip_prefix("#/$defs/"))
                    .and_then(|n| defs_map.get(n))
                    .unwrap_or(branch);
                if let Some(found) = collect_from_obj(resolved, &mut available) {
                    available.sort_unstable();
                    return (Some(found), available);
                }
            }
        }
    }

    available.sort_unstable();
    (None, available)
}

fn schema_type_label(schema: &serde_json::Value) -> String {
    if let Some(name) = schema["$ref"].as_str() {
        return name.trim_start_matches("#/$defs/").to_string();
    }
    if let Some(value) = schema.get("const") {
        return value.to_string();
    }
    if let Some(values) = schema["enum"].as_array() {
        return values
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(" | ");
    }
    for key in ["anyOf", "oneOf"] {
        if let Some(variants) = schema[key].as_array() {
            return variants
                .iter()
                .filter(|v| v["type"] != "null")
                .map(schema_type_label)
                .collect::<Vec<_>>()
                .join(" | ");
        }
    }
    let ty = &schema["type"];
    let kind = ty.as_str().or_else(|| {
        ty.as_array()?
            .iter()
            .filter_map(|v| v.as_str())
            .find(|t| *t != "null")
    });
    match kind {
        Some("array") => format!("{}[]", schema_type_label(&schema["items"])),
        Some("object") if schema["additionalProperties"].is_object() => {
            format!(
                "map<{}>",
                schema_type_label(&schema["additionalProperties"])
            )
        }
        Some("object") if schema["additionalProperties"] == serde_json::Value::Bool(true) => {
            "map<any>".into()
        }
        Some(t) => t.to_string(),
        None => "any".into(),
    }
}

fn render_schema_fields(
    name: &str,
    schema: &serde_json::Value,
    defs: &serde_json::Map<String, serde_json::Value>,
    as_json: bool,
    compact: bool,
) -> String {
    // Definitions like `route` also accept a boolean; show their object
    // variant's own fields without expanding referenced types recursively.
    let object = schema["anyOf"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v["$ref"].as_str()?.strip_prefix("#/$defs/"))
        .filter_map(|name| defs.get(name))
        .find(|v| v["properties"].is_object())
        .unwrap_or(schema);
    let required = object["required"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let mut fields = BTreeMap::new();
    if let Some(properties) = object["properties"].as_object() {
        for (field, prop) in properties {
            let mut entry = json!({
                "type": schema_type_label(prop),
                "required": required.iter().any(|r| r == field),
            });
            if let Some(default) = prop.get("default") {
                entry["default"] = default.clone();
            }
            if let Some(meta) = prop.get("x-runtree") {
                entry["templates"] = meta["templates"].clone();
                entry["phase"] = meta["phase"].clone();
                if let Some(keys) = meta.get("nestedKeys") {
                    entry["nestedKeys"] = keys.clone();
                    entry["collisions"] = meta["collisions"].clone();
                }
            }
            fields.insert(field, entry);
        }
    }
    let ty = schema_type_label(schema);
    if as_json || compact {
        let result = json!({"ok": true, "definition": name, "type": ty, "fields": fields});
        return if compact {
            result.to_string()
        } else {
            serde_json::to_string_pretty(&result).unwrap_or_default()
        };
    }
    let mut text = if ty == "object" {
        String::new()
    } else {
        format!("{name}: {ty}\n")
    };
    if !fields.is_empty() {
        let width = fields.keys().map(|k| k.len()).max().unwrap_or(0).max(5);
        let type_width = fields
            .values()
            .filter_map(|v| v["type"].as_str())
            .map(str::len)
            .max()
            .unwrap_or(0)
            .max(4);
        text.push_str(&format!(
            "{:<width$}  {:<type_width$}  TEMPLATES    PHASE        REQUIRED  DEFAULT\n",
            "FIELD", "TYPE"
        ));
        for (field, info) in fields {
            let kind = info["type"].as_str().unwrap_or("any");
            let req = if info["required"] == true {
                "yes"
            } else {
                "no"
            };
            let default = info
                .get("default")
                .map(ToString::to_string)
                .unwrap_or_default();
            let templates = if info.get("nestedKeys").is_some() {
                "keys+values"
            } else {
                info["templates"].as_str().unwrap_or("-")
            };
            let phase = info["phase"].as_str().unwrap_or("-");
            text.push_str(&format!("{field:<width$}  {kind:<type_width$}  {templates:<11}  {phase:<11}  {req:<8}  {default}\n"));
        }
    }
    text.trim_end().to_string()
}

fn render_schema_output(
    def: Option<&str>,
    compact: bool,
    props_only: bool,
    field: Option<&str>,
    fields_only: bool,
    as_json: bool,
) -> RuntreeResult<String> {
    let aliased_def = def.map(resolve_schema_alias);
    let personal = aliased_def.is_some_and(|s| s.eq_ignore_ascii_case("personal"));
    let machine = aliased_def.is_some_and(|s| s.eq_ignore_ascii_case("machine"));
    let repo_schema = build_runtree_json_schema();
    let personal_schema = runtree_protocol::build_personal_json_schema();
    let machine_schema = runtree_protocol::build_machine_json_schema();

    let empty_map = serde_json::Map::new();
    let repo_defs = repo_schema
        .get("$defs")
        .and_then(|v| v.as_object())
        .unwrap_or(&empty_map);
    let personal_defs = personal_schema
        .get("$defs")
        .and_then(|v| v.as_object())
        .unwrap_or(&empty_map);
    let machine_defs = machine_schema
        .get("$defs")
        .and_then(|v| v.as_object())
        .unwrap_or(&empty_map);

    let mut all_names_set = std::collections::BTreeSet::new();
    for defs in [repo_defs, personal_defs, machine_defs] {
        for k in defs.keys() {
            all_names_set.insert(k.as_str());
        }
    }
    let names: Vec<&str> = all_names_set.into_iter().collect();

    let primary_val = if personal {
        &personal_schema
    } else if machine {
        &machine_schema
    } else {
        &repo_schema
    };
    let primary_defs = if personal {
        personal_defs
    } else if machine {
        machine_defs
    } else {
        repo_defs
    };

    let effective_def = match def {
        _ if (personal || machine) && !fields_only && !props_only && field.is_none() => None,
        Some(d) => Some(d),
        None if fields_only || props_only || field.is_some() => Some("RuntreeConfig"),
        None => None,
    };

    let output_val = match effective_def {
        None => primary_val.clone(),
        Some(raw_name) => {
            let lookup_name = resolve_schema_alias(raw_name);

            if lookup_name.eq_ignore_ascii_case("list") {
                json!({
                    "root": "RuntreeConfig",
                    "personal": "runtree docs --schema personal",
                    "machine": "runtree docs --schema machine",
                    "definitions": names,
                    "hint": "Run `runtree docs --schema <Name> --fields-only` for types and defaults, `--props --compact` for descriptions, or `--field <prop> --compact` for a single property."
                })
            } else {
                let (resolved_name, target_schema, active_defs): (
                    String,
                    serde_json::Value,
                    &serde_json::Map<String, serde_json::Value>,
                ) = if lookup_name.eq_ignore_ascii_case("root")
                    || lookup_name.eq_ignore_ascii_case("RuntreeConfig")
                    || personal
                    || machine
                {
                    let mut root_obj = primary_val.as_object().cloned().unwrap_or_default();
                    root_obj.remove("$defs");
                    (
                        if personal {
                            "personal"
                        } else if machine {
                            "machine"
                        } else {
                            "RuntreeConfig"
                        }
                        .to_string(),
                        serde_json::Value::Object(root_obj),
                        primary_defs,
                    )
                } else if let Some((matched_key, matched_val, matched_defs)) =
                    [repo_defs, personal_defs, machine_defs]
                        .into_iter()
                        .find_map(|defs| {
                            defs.iter()
                                .find(|(k, _)| k.eq_ignore_ascii_case(lookup_name))
                                .map(|(k, v)| (k.clone(), v.clone(), defs))
                        })
                {
                    (matched_key, matched_val, matched_defs)
                } else {
                    let suggestions = suggest_schema_defs(raw_name, &names);
                    let hint = if suggestions.is_empty() {
                        format!(
                            "Available definitions (or `RuntreeConfig`, `personal`, `machine`, `list`): {}",
                            names.join(", ")
                        )
                    } else {
                        format!(
                            "Did you mean: {}? Available definitions (or `RuntreeConfig`, `personal`, `machine`, `list`): {}",
                            suggestions.join(", "),
                            names.join(", ")
                        )
                    };
                    return Err(RuntreeError::new(
                        "DEF_NOT_FOUND",
                        format!("Schema definition \"{raw_name}\" not found"),
                        ExitCode::NotFound,
                    )
                    .with_hint(hint));
                };

                if fields_only {
                    return Ok(render_schema_fields(
                        &resolved_name,
                        &target_schema,
                        active_defs,
                        as_json,
                        compact,
                    ));
                }
                if let Some(field_name) = field {
                    let (found, available) =
                        find_property_on_schema(&target_schema, active_defs, field_name);
                    let Some((matched_field, prop_val, is_req)) = found else {
                        let suggestions = runtree_core::config::suggest_fields(
                            field_name,
                            available.iter().map(|name| name.as_str()),
                        );
                        let hint = if !suggestions.is_empty() {
                            format!(
                                "Did you mean `{}`? Run `runtree docs --schema {resolved_name} --fields-only`.",
                                suggestions.join("` or `")
                            )
                        } else if available.is_empty() {
                            format!("Definition \"{resolved_name}\" has no object properties.")
                        } else {
                            format!(
                                "Available fields on {resolved_name}: {}",
                                available.join(", ")
                            )
                        };
                        return Err(RuntreeError::new(
                            "FIELD_NOT_FOUND",
                            format!(
                                "Field \"{field_name}\" not found on schema definition \"{resolved_name}\""
                            ),
                            ExitCode::NotFound,
                        )
                        .with_hint(hint));
                    };
                    let mut obj = serde_json::Map::new();
                    obj.insert("definition".into(), json!(resolved_name));
                    obj.insert("field".into(), json!(matched_field));
                    obj.insert("required".into(), json!(is_req));
                    if props_only {
                        obj.insert("schema".into(), summarize_schema_prop(prop_val));
                    } else {
                        obj.insert("schema".into(), prop_val.clone());
                        let mut referenced = serde_json::Map::new();
                        collect_transitive_refs(prop_val, active_defs, &mut referenced);
                        // Compact inspection describes interpolation on the requested
                        // field only. Keep the referenced types and descriptions.
                        if compact {
                            for def in referenced.values_mut() {
                                for (_, child) in def
                                    .get_mut("properties")
                                    .and_then(serde_json::Value::as_object_mut)
                                    .into_iter()
                                    .flatten()
                                {
                                    if let Some(map) = child.as_object_mut() {
                                        map.remove("x-runtree");
                                    }
                                }
                            }
                        }
                        if !referenced.is_empty() {
                            obj.insert("$defs".into(), serde_json::Value::Object(referenced));
                        }
                    }
                    serde_json::Value::Object(obj)
                } else if props_only {
                    build_shallow_props_summary(&resolved_name, &target_schema, active_defs)
                } else if resolved_name == "RuntreeConfig" {
                    json!({
                        "definition": "RuntreeConfig",
                        "schema": target_schema,
                        "availableDefs": names,
                    })
                } else {
                    let mut referenced = serde_json::Map::new();
                    collect_transitive_refs(&target_schema, active_defs, &mut referenced);
                    referenced.remove(&resolved_name);
                    let mut obj = serde_json::Map::new();
                    obj.insert("definition".into(), json!(resolved_name));
                    obj.insert("schema".into(), target_schema);
                    if !referenced.is_empty() {
                        obj.insert("$defs".into(), serde_json::Value::Object(referenced));
                    }
                    serde_json::Value::Object(obj)
                }
            }
        }
    };

    let serialized = if compact {
        serde_json::to_string(&output_val)
    } else {
        serde_json::to_string_pretty(&output_val)
    }
    .unwrap_or_default();
    Ok(serialized)
}

// Schema and reference output is commonly piped to `head`. A reader that
// already has enough data may close the pipe before the final write.
fn write_document(text: &str) -> RuntreeResult<ExitCode> {
    let mut out = io::stdout().lock();
    match out.write_all(text.as_bytes()).and_then(|_| out.flush()) {
        Ok(()) => Ok(ExitCode::Ok),
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Ok(ExitCode::Ok),
        Err(e) => Err(RuntreeError::new(
            "OUTPUT_WRITE_FAILED",
            format!("Could not write documentation: {e}"),
            ExitCode::GeneralError,
        )
        .with_hint("Check the output destination and available space.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_machine_schema_and_lists_it() {
        let full = render_schema_output(Some("machine"), false, false, None, false, false).unwrap();
        let val: serde_json::Value = serde_json::from_str(&full).unwrap();
        assert_eq!(val["title"], "Machine runtree configuration");
        assert!(val["properties"]["policy"].is_object());
        assert!(val["properties"]["limits"].is_object());

        let fields = render_schema_output(Some("machine"), true, false, None, true, true).unwrap();
        let fields_val: serde_json::Value = serde_json::from_str(&fields).unwrap();
        assert_eq!(fields_val["definition"], "machine");
        assert!(fields_val["fields"]["policy"].is_object());

        let list = render_schema_output(Some("list"), true, false, None, false, true).unwrap();
        let list_val: serde_json::Value = serde_json::from_str(&list).unwrap();
        assert_eq!(list_val["machine"], "runtree docs --schema machine");
    }

    #[test]
    fn resolves_personal_and_machine_definitions_and_aliases() {
        for (query, expected_def) in [
            ("OpenPreferencesConfig", "OpenPreferencesConfig"),
            ("open", "OpenPreferencesConfig"),
            ("ProxyConfig", "ProxyConfig"),
            ("proxy", "ProxyConfig"),
            ("PolicyConfig", "PolicyConfig"),
            ("MachineLimitsConfig", "MachineLimitsConfig"),
            ("ConfirmMode", "ConfirmMode"),
            ("MachineRoutingDefaults", "MachineRoutingDefaults"),
            ("MachineWorktreeConfig", "MachineWorktreeConfig"),
        ] {
            let out = render_schema_output(Some(query), true, false, None, false, true)
                .unwrap_or_else(|e| panic!("failed resolving {query}: {e}"));
            let val: serde_json::Value = serde_json::from_str(&out).unwrap();
            assert_eq!(val["definition"], expected_def, "query={query}");
            assert!(val["schema"].is_object(), "query={query}");
        }

        // `PolicyConfig` must transitively pull `ConfirmMode` from machine `$defs`.
        let policy =
            render_schema_output(Some("PolicyConfig"), true, false, None, false, true).unwrap();
        let policy_val: serde_json::Value = serde_json::from_str(&policy).unwrap();
        assert!(policy_val["$defs"]["ConfirmMode"].is_object());

        // `MachineConfig` aliases cleanly to the `machine` schema root.
        let alias =
            render_schema_output(Some("MachineConfig"), false, false, None, false, false).unwrap();
        let alias_val: serde_json::Value = serde_json::from_str(&alias).unwrap();
        assert_eq!(alias_val["title"], "Machine runtree configuration");
    }
}
