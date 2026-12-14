use serde_json::{Map, Value, json};
use std::io::IsTerminal;

use runtree_protocol::{ExitCode, RuntreeError};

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
