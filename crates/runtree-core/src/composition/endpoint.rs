//! The offline portion of the value graph has no environment lookup or shell expansion.
use super::{ContextInputs, invalid, lookup_export_path};
use crate::template::{CoalesceTerm, parse_expr};
use runtree_protocol::{
    RuntreeError, RuntreeResult, Selections, endpoint_context_error, has_interpolation,
    matches_secret_pattern, valid_endpoint,
};
use serde_json::Value;
use std::collections::BTreeMap;

type Exports = BTreeMap<String, BTreeMap<String, Value>>;
type SecretExports = BTreeMap<String, Vec<String>>;

fn invalid_url(path: &str) -> RuntreeError {
    invalid(
        "INVALID_RESOLVED_URL",
        format!("{path} must resolve to a public HTTP(S) URL"),
    )
    .with_detail("field", path.into())
    .with_detail("phase", "endpoint".into())
    .with_hint("Use a string export with a hostname and no embedded URL credentials.")
}

fn eval_public_expr(
    inner: &str,
    selections: &Selections,
    exports: &Exports,
    secret_exports: &SecretExports,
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
                if let Some(pats) = secret_exports.get(&r.service) {
                    let top_key = exports
                        .get(&r.service)
                        .and_then(|svc_exports| {
                            if svc_exports.contains_key(export_key) {
                                Some(export_key)
                            } else {
                                svc_exports
                                    .keys()
                                    .filter(|k| {
                                        export_key.len() > k.len()
                                            && export_key.starts_with(k.as_str())
                                            && export_key.as_bytes()[k.len()] == b'.'
                                    })
                                    .max_by_key(|k| k.len())
                                    .map(String::as_str)
                            }
                        })
                        .unwrap_or_else(|| export_key.split('.').next().unwrap_or(export_key));
                    if matches_secret_pattern(top_key, pats) {
                        return Err(endpoint_context_error(path));
                    }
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

fn push_endpoint_bounded(out: &mut String, piece: &str, path: &str) -> RuntreeResult<()> {
    if out.len().saturating_add(piece.len()) > crate::resolver::MAX_INTERPOLATED_STRING_BYTES {
        return Err(crate::resolver::template_expansion_limit_error(format!(
            "Template expansion for `{path}` exceeded maximum size of {} bytes",
            crate::resolver::MAX_INTERPOLATED_STRING_BYTES
        ))
        .with_detail("field", path.into()));
    }
    out.push_str(piece);
    Ok(())
}

fn interpolate(
    raw: &str,
    selections: &Selections,
    exports: &Exports,
    secret_exports: &SecretExports,
    contexts: ContextInputs<'_>,
    path: &str,
    key: bool,
) -> RuntreeResult<Value> {
    let mut result = String::new();
    let mut end = 0;
    for span in crate::template::scan_templates(raw) {
        let value = eval_public_expr(
            span.inner,
            selections,
            exports,
            secret_exports,
            contexts,
            path,
        )?;
        if !key && span.start == 0 && span.end == raw.len() {
            return Ok(value);
        }
        push_endpoint_bounded(&mut result, &raw[end..span.start], path)?;
        if key {
            let piece = crate::resolver::export_value_to_string(&value);
            push_endpoint_bounded(&mut result, &piece, path)?;
        } else {
            let piece = value.as_str().ok_or_else(|| invalid_url(path))?;
            push_endpoint_bounded(&mut result, piece, path)?;
        }
        end = span.end;
    }
    push_endpoint_bounded(&mut result, &raw[end..], path)?;
    if has_interpolation(&result) || (!key && result.contains("}}")) {
        return Err(endpoint_context_error(path));
    }
    Ok(Value::String(result))
}

pub(super) fn render_key(
    raw: &str,
    selections: &Selections,
    exports: &Exports,
    secret_exports: &SecretExports,
    contexts: ContextInputs<'_>,
    path: &str,
) -> RuntreeResult<Value> {
    interpolate(
        raw,
        selections,
        exports,
        secret_exports,
        contexts,
        path,
        true,
    )
}

pub(super) fn render(
    value: &Value,
    selections: &Selections,
    exports: &Exports,
    secret_exports: &SecretExports,
    contexts: ContextInputs<'_>,
    path: &str,
) -> RuntreeResult<Value> {
    render_bounded(
        value,
        selections,
        exports,
        secret_exports,
        contexts,
        path,
        0,
    )
}

fn render_bounded(
    value: &Value,
    selections: &Selections,
    exports: &Exports,
    secret_exports: &SecretExports,
    contexts: ContextInputs<'_>,
    path: &str,
    depth: usize,
) -> RuntreeResult<Value> {
    if depth > crate::resolver::MAX_COMPOSED_JSON_DEPTH {
        return Err(crate::resolver::json_depth_limit_error().with_detail("field", path.into()));
    }
    match value {
        Value::String(s) => {
            let rendered = interpolate(
                s,
                selections,
                exports,
                secret_exports,
                contexts,
                path,
                false,
            )?;
            if depth + crate::resolver::json_value_depth(&rendered)
                > crate::resolver::MAX_COMPOSED_JSON_DEPTH
            {
                crate::resolver::drop_json_value(rendered);
                return Err(
                    crate::resolver::json_depth_limit_error().with_detail("field", path.into())
                );
            }
            Ok(rendered)
        }
        Value::Array(items) => items
            .iter()
            .map(|v| {
                render_bounded(
                    v,
                    selections,
                    exports,
                    secret_exports,
                    contexts,
                    path,
                    depth + 1,
                )
            })
            .collect(),
        Value::Object(map) => map
            .iter()
            .map(|(k, v)| {
                Ok((
                    k.clone(),
                    render_bounded(
                        v,
                        selections,
                        exports,
                        secret_exports,
                        contexts,
                        path,
                        depth + 1,
                    )?,
                ))
            })
            .collect(),
        other => Ok(other.clone()),
    }
}

pub(super) fn resolve(
    raw: &str,
    selections: &Selections,
    exports: &Exports,
    secret_exports: &SecretExports,
    contexts: ContextInputs<'_>,
    path: &str,
) -> RuntreeResult<String> {
    let Value::String(url) = interpolate(
        raw,
        selections,
        exports,
        secret_exports,
        contexts,
        path,
        false,
    )?
    else {
        return Err(invalid_url(path));
    };
    if !valid_endpoint(&url) || has_interpolation(&url) {
        return Err(invalid_url(path));
    }
    Ok(url)
}
