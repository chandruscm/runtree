use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::io::IsTerminal;

use runtree_core::worktrees::WorktreeHydrateResult;
use runtree_daemon::orchestrator::StartDeploymentResult;
use runtree_protocol::{ExitCode, RuntreeConfig, RuntreeError};

pub fn should_emit_json(json_flag: bool) -> bool {
    json_flag || !std::io::stdout().is_terminal()
}

pub fn print_json_status(ok: bool, mut payload: Value, next_actions: &[String]) {
    if let Value::Object(ref mut map) = payload {
        map.insert("ok".to_string(), Value::Bool(ok));
        if !next_actions.is_empty() {
            map.insert("nextActions".to_string(), json!(next_actions));
        }
        println!("{}", serde_json::to_string_pretty(&payload).unwrap_or_default());
    } else {
        let mut obj = Map::new();
        obj.insert("ok".into(), Value::Bool(ok));
        obj.insert("data".into(), payload);
        if !next_actions.is_empty() {
            obj.insert("nextActions".into(), json!(next_actions));
        }
        println!(
            "{}",
            serde_json::to_string_pretty(&Value::Object(obj)).unwrap_or_default()
        );
    }
}

pub fn print_json_ok(payload: Value, next_actions: &[String]) {
    print_json_status(true, payload, next_actions);
}

pub fn compact_service_fields(
    port: Option<u16>,
    ports: &BTreeMap<String, u16>,
    url: Option<&str>,
    origin_url: Option<&str>,
    pid: Option<u32>,
) -> Map<String, Value> {
    let mut fields = Map::new();
    if let Some(port) = port {
        fields.insert("port".into(), json!(port));
    }
    if !ports.is_empty() {
        fields.insert("ports".into(), json!(ports));
    }
    if let Some(url) = url {
        fields.insert("url".into(), json!(url));
    }
    if origin_url.is_some() && origin_url != url {
        fields.insert("originUrl".into(), json!(origin_url));
    }
    if let Some(pid) = pid {
        fields.insert("pid".into(), json!(pid));
    }
    fields
}

/// Project successful starts and restarts without serializing large task output
/// in compact mode. Errors always use the full diagnostic envelope below.
pub fn lifecycle_json(
    result: &StartDeploymentResult,
    setup: Option<&WorktreeHydrateResult>,
    config: &RuntreeConfig,
    compact: bool,
) -> Value {
    if !compact {
        let mut payload = json!(result);
        if let Some(setup) = setup {
            payload["worktreeSetup"] = json!(setup);
        }
        return payload;
    }

    let mut services = Map::new();
    for svc in &result.services {
        let mut entry = compact_service_fields(
            svc.allocated_port,
            &svc.allocated_ports,
            svc.url.as_deref(),
            svc.origin_url.as_deref(),
            svc.pid,
        );
        entry.insert("action".into(), json!(svc.action));
        entry.insert("origin".into(), json!(svc.origin));
        services.insert(svc.service_id.clone(), Value::Object(entry));
    }
    let mut tasks = Map::new();
    for task in &result.tasks_ran {
        tasks.insert(
            task.task_id.clone(),
            json!({ "exitCode": task.exit_code, "durationMs": task.duration_ms }),
        );
    }
    let verify = if !result.verify_results.is_empty() {
        json!({ "status": "passed", "passed": result.verify_results.len(), "failed": 0 })
    } else if !config.verify.is_empty()
        || config
            .environments
            .get(&result.env_name)
            .is_some_and(|env| !env.verify.is_empty())
    {
        json!({ "status": "skipped" })
    } else {
        json!({ "status": "not-configured" })
    };
    let mut payload = json!({
        "compact": true,
        "worktree": result.worktree_slug,
        "env": result.env_name,
        "services": services,
        "tasks": tasks,
        "verify": verify,
    });
    if let Some(setup) = setup {
        payload["setup"] = json!({ "status": setup.status, "durationMs": setup.duration_ms });
        if !setup.warnings.is_empty() {
            payload["setup"]["warnings"] = json!(setup.warnings);
        }
        if !setup.missing_sources.is_empty() {
            payload["setup"]["missingSources"] = json!(setup.missing_sources);
        }
    }
    payload
}

pub fn print_error(err: &RuntreeError, json_mode: bool) -> i32 {
    if json_mode {
        let mut obj = Map::new();
        obj.insert("ok".into(), Value::Bool(false));
        obj.insert(
            "error".into(),
            json!({
                "code": err.code,
                "message": err.message,
                "exitCode": err.exit_code,
                "hint": err.hint,
                "details": err.details,
            }),
        );
        println!(
            "{}",
            serde_json::to_string_pretty(&Value::Object(obj)).unwrap_or_default()
        );
    } else {
        eprintln!("Error [{}]: {}", err.code, err.message);
        if let Some(ref hint) = err.hint {
            eprintln!("Hint: {hint}");
        }
        if let Some(ref details) = err.details {
            if let Some(Value::String(logs)) = details.get("recentLogs") {
                if !logs.trim().is_empty() {
                    eprintln!("\n--- Recent Logs ---\n{logs}\n-------------------");
                }
            }
            if let Some(Value::String(out)) = details.get("output") {
                if !out.trim().is_empty() {
                    eprintln!("\n--- Task Output ---\n{out}\n-------------------");
                }
            }
        }
    }
    if err.exit_code == 0 {
        ExitCode::GeneralError.as_i32()
    } else {
        err.exit_code
    }
}
