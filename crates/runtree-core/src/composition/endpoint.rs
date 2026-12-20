//! The offline portion of the value graph has no environment lookup or shell expansion.
use super::{ContextInputs, invalid, lookup_export_path};
use crate::template::{CoalesceTerm, parse_expr};
use runtree_protocol::{
    RuntreeError, RuntreeResult, Selections, SensitiveValues, endpoint_context_error,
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

fn eval_public_expr(
    inner: &str,
    selections: &Selections,
    exports: &Exports,
    contexts: ContextInputs<'_>,
    path: &str,
) -> RuntreeResult<Value> {
    let expr = parse_expr(inner).map_err(|e| e.into_runtree_error(path))?;
    for term in expr.terms() {
        match term {
            CoalesceTerm::Literal(s) => return Ok(Value::String(s.clone())),
            CoalesceTerm::ContextRef(reference) => {
                if let Some(v) = contexts.lookup(reference) {
                    return Ok(v);
                }
                return Err(endpoint_context_error(path));
            }
            CoalesceTerm::ServiceRef(r) => {
                let Some(export_key) = r.export_key() else {
                    return Err(endpoint_context_error(path));
                };
                if is_secret_key(export_key) || export_key.split('.').any(is_secret_key) {
                    return Err(endpoint_context_error(path));
                }
                if r.optional && !selections.contains_key(&r.service) {
                    continue;
                }
                let Some(svc_exports) = exports.get(&r.service) else {
                    let property = format!("services.{}.exports.{export_key}", r.service);
                    return Err(invalid(
                        "SERVICE_PROPERTY_UNAVAILABLE",
                        format!("{path} requires `{property}`"),
                    )
                    .with_detail("field", path.into())
                    .with_detail("property", property.into())
                    .with_hint("Check the selected provider's exports and nested keys."));
                };
                if let Some(val) = lookup_export_path(svc_exports, export_key) {
                    return Ok(val.clone());
                }
                let property = format!("services.{}.exports.{export_key}", r.service);
                return Err(invalid(
                    "SERVICE_PROPERTY_UNAVAILABLE",
                    format!("{path} requires `{property}`"),
                )
                .with_detail("field", path.into())
                .with_detail("property", property.into())
                .with_hint("Check the selected provider's exports and nested keys."));
            }
            _ => return Err(endpoint_context_error(path)),
        }
    }
    Err(endpoint_context_error(path))
}

fn interpolate(
    raw: &str,
    selections: &Selections,
    exports: &Exports,
    contexts: ContextInputs<'_>,
    path: &str,
    key: bool,
) -> RuntreeResult<Value> {
    let mut result = String::new();
    let mut end = 0;
    for span in crate::template::scan_templates(raw) {
        let value = eval_public_expr(span.inner, selections, exports, contexts, path)?;
        if !key && span.start == 0 && span.end == raw.len() {
            return Ok(value);
        }
        result.push_str(&raw[end..span.start]);
        if key {
            result.push_str(&crate::resolver::export_value_to_string(&value));
        } else {
            result.push_str(value.as_str().ok_or_else(|| invalid_url(path))?);
        }
        end = span.end;
    }
    result.push_str(&raw[end..]);
    if has_interpolation(&result) || (!key && result.contains("}}")) {
        return Err(endpoint_context_error(path));
    }
    Ok(Value::String(result))
}

pub(super) fn render_key(
    raw: &str,
    selections: &Selections,
    exports: &Exports,
    contexts: ContextInputs<'_>,
    path: &str,
) -> RuntreeResult<Value> {
    interpolate(raw, selections, exports, contexts, path, true)
}

pub(super) fn render(
    value: &Value,
    selections: &Selections,
    exports: &Exports,
    contexts: ContextInputs<'_>,
    path: &str,
) -> RuntreeResult<Value> {
    match value {
        Value::String(s) => interpolate(s, selections, exports, contexts, path, false),
        Value::Array(items) => items
            .iter()
            .map(|v| render(v, selections, exports, contexts, path))
            .collect(),
        Value::Object(map) => map
            .iter()
            .map(|(k, v)| Ok((k.clone(), render(v, selections, exports, contexts, path)?)))
            .collect(),
        other => Ok(other.clone()),
    }
}

pub(super) fn resolve(
    raw: &str,
    selections: &Selections,
    exports: &Exports,
    contexts: ContextInputs<'_>,
    path: &str,
) -> RuntreeResult<String> {
    let Value::String(url) = interpolate(raw, selections, exports, contexts, path, false)? else {
        return Err(invalid_url(path));
    };
    let mut sensitive = SensitiveValues::default();
    sensitive.record_url(&url);
    if !valid_endpoint(&url) || sensitive.scrub(&url) != url || has_interpolation(&url) {
        return Err(invalid_url(path));
    }
    Ok(url)
}
