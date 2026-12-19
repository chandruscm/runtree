use super::*;
use crate::{SensitiveValues, is_secret_key};

/// Public configuration established by explicit environment bindings.
/// An empty record (`{}`) establishes agreement alone.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ContextRecord {
    /// Literal public data. Read with `{{ contexts.<id>.values.<key> }}`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub values: BTreeMap<String, Value>,
}

pub type Contexts = BTreeMap<String, BTreeMap<String, ContextRecord>>;

fn invalid(field: String, reason: &str) -> RuntreeError {
    RuntreeError::new("CONFIG_INVALID", format!("{field}: {reason}"), ExitCode::InvalidArgs)
        .with_detail("field", field.into())
        .with_hint("Declare literal public records under contexts and bind them by name. See `runtree docs --section composition`.")
}

fn public_key(name: &str) -> bool {
    !has_interpolation(name) && !is_secret_key(name) && !name.split('.').any(is_secret_key)
}

fn public_literal(value: &Value) -> bool {
    match value {
        Value::String(s) => {
            if has_interpolation(s) {
                return false;
            }
            let mut sensitive = SensitiveValues::default();
            sensitive.record_url(s);
            sensitive.scrub(s) == *s
        }
        Value::Object(map) => map.iter().all(|(k, v)| public_key(k) && public_literal(v)),
        Value::Array(items) => items.iter().all(public_literal),
        _ => true,
    }
}

pub(super) fn validate(config: &RuntreeConfig) -> RuntreeResult<()> {
    for (id, records) in &config.contexts {
        if !is_valid_identifier(id) || id.contains('.') || records.is_empty() {
            return Err(invalid(
                format!("contexts.{id}"),
                "use an identifier without dots and at least one record",
            ));
        }
        for (name, record) in records {
            let path = format!("contexts.{id}.{name}");
            if !is_valid_identifier(name) {
                return Err(invalid(path, "invalid record name"));
            }
            for (key, value) in &record.values {
                if !is_valid_identifier(key) || !public_key(key) || !public_literal(value) {
                    return Err(invalid(
                        format!("{path}.values"),
                        "use valid value names and static public data without templates or credentials",
                    ));
                }
            }
        }
    }
    for (service, def) in &config.services {
        for (env, provider) in &def.environments {
            for (id, name) in &provider.bind {
                let field = format!("services.{service}.environments.{env}.bind.{id}");
                let Some(records) = config.contexts.get(id) else {
                    return Err(invalid(field, "unknown context").with_detail(
                        "available",
                        serde_json::json!(config.contexts.keys().collect::<Vec<_>>()),
                    ));
                };
                if !records.contains_key(name) {
                    return Err(invalid(field, "unknown context record").with_detail(
                        "available",
                        serde_json::json!(records.keys().collect::<Vec<_>>()),
                    ));
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn records_are_static_and_bindings_are_literal() {
        let mut cfg: RuntreeConfig = serde_json::from_value(serde_json::json!({
            "version":1,"project":"sample",
            "contexts":{"palette":{"dark":{}}},
            "services":{"view":{"environments":{"one":{"command":"view","bind":{"palette":"dark"}}}}}
        })).unwrap();
        cfg.validate().unwrap();
        for value in [
            serde_json::json!({"key":["{{ env.INPUT }}"]}),
            serde_json::json!({"${INPUT}":"value"}),
            serde_json::json!({"hidden":{"apiToken":"canary"}}),
            serde_json::json!("https://example.test/?token=canary"),
        ] {
            cfg.contexts
                .get_mut("palette")
                .unwrap()
                .get_mut("dark")
                .unwrap()
                .values
                .insert("field".into(), value);
            let err = cfg.validate().unwrap_err();
            assert!(!err.message.contains("canary"));
            assert_eq!(
                err.details.unwrap()["field"],
                "contexts.palette.dark.values"
            );
        }
        cfg.contexts.clear();
        let err = cfg.validate().unwrap_err();
        assert_eq!(
            err.details.unwrap()["field"],
            "services.view.environments.one.bind.palette"
        );
    }
}
