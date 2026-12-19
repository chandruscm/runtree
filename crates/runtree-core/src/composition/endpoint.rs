//! The offline portion of the value graph has no environment lookup or shell expansion.
use super::{ContextInputs, invalid, lookup_export_path};
use runtree_protocol::{
    PUBLIC_REFERENCE, RuntreeError, RuntreeResult, SensitiveValues, endpoint_context_error,
    has_interpolation, is_secret_key, valid_endpoint,
};
use serde_json::Value;
use std::collections::BTreeMap;

type Exports = BTreeMap<String, BTreeMap<String, Value>>;

fn invalid_url(path: &str) -> RuntreeError {
    invalid(
        "INVALID_RESOLVED_URL",
        format!("{path} must resolve to a public HTTP(S) URL"),
    )
    .with_detail("field", path.into())
    .with_detail("phase", "endpoint".into())
    .with_hint("Use a string export with a hostname and no credentials or secret parameters.")
}

fn interpolate(
    raw: &str,
    exports: &Exports,
    contexts: ContextInputs<'_>,
    path: &str,
    key: bool,
) -> RuntreeResult<Value> {
    let mut result = String::new();
    let mut end = 0;
    for cap in PUBLIC_REFERENCE.captures_iter(raw) {
        let token = cap.get(0).unwrap();
        let context_value;
        let value = if let Some(reference) = cap.get(3) {
            context_value = contexts
                .lookup(reference.as_str())
                .ok_or_else(|| endpoint_context_error(path))?;
            &context_value
        } else {
            if is_secret_key(&cap[2]) || cap[2].split('.').any(is_secret_key) {
                return Err(endpoint_context_error(path));
            }
            exports
                .get(&cap[1])
                .and_then(|values| lookup_export_path(values, &cap[2]))
                .ok_or_else(|| {
                    let property = format!("services.{}.exports.{}", &cap[1], &cap[2]);
                    invalid(
                        "SERVICE_PROPERTY_UNAVAILABLE",
                        format!("{path} requires `{property}`"),
                    )
                    .with_detail("field", path.into())
                    .with_detail("property", property.into())
                    .with_hint("Check the selected provider's exports and nested keys.")
                })?
        };
        if !key && token.as_str() == raw {
            return Ok(value.clone());
        }
        result.push_str(&raw[end..token.start()]);
        if key {
            result.push_str(&crate::resolver::export_value_to_string(value));
        } else {
            result.push_str(value.as_str().ok_or_else(|| invalid_url(path))?);
        }
        end = token.end();
    }
    result.push_str(&raw[end..]);
    if has_interpolation(&result) || (!key && result.contains("}}")) {
        return Err(endpoint_context_error(path));
    }
    Ok(Value::String(result))
}

pub(super) fn render_key(
    raw: &str,
    exports: &Exports,
    contexts: ContextInputs<'_>,
    path: &str,
) -> RuntreeResult<Value> {
    interpolate(raw, exports, contexts, path, true)
}

pub(super) fn render(
    value: &Value,
    exports: &Exports,
    contexts: ContextInputs<'_>,
    path: &str,
) -> RuntreeResult<Value> {
    match value {
        Value::String(s) => interpolate(s, exports, contexts, path, false),
        Value::Array(items) => items
            .iter()
            .map(|v| render(v, exports, contexts, path))
            .collect(),
        Value::Object(map) => map
            .iter()
            .map(|(k, v)| Ok((k.clone(), render(v, exports, contexts, path)?)))
            .collect(),
        other => Ok(other.clone()),
    }
}

pub(super) fn resolve(
    raw: &str,
    exports: &Exports,
    contexts: ContextInputs<'_>,
    path: &str,
) -> RuntreeResult<String> {
    let Value::String(url) = interpolate(raw, exports, contexts, path, false)? else {
        return Err(invalid_url(path));
    };
    let mut sensitive = SensitiveValues::default();
    sensitive.record_url(&url);
    if !valid_endpoint(&url) || sensitive.scrub(&url) != url || has_interpolation(&url) {
        return Err(invalid_url(path));
    }
    Ok(url)
}
