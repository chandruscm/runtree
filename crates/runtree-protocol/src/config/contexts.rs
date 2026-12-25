use super::*;
use crate::exit_code::{ExitCode, RuntreeError, RuntreeResult};

fn is_false(value: &bool) -> bool {
    !*value
}

/// Public configuration established by explicit environment bindings.
/// An empty record (`{}`) establishes agreement alone.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ContextRecord {
    /// Require confirmation whenever any selected environment binds this context record.
    #[serde(default, skip_serializing_if = "is_false")]
    pub confirm: bool,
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
    !has_interpolation(name)
}

fn public_literal(value: &Value) -> bool {
    match value {
        Value::String(s) => {
            if has_interpolation(s) {
                return false;
            }
            // Reject static RFC 3986 URL credentials in public context records.
            if s.contains("://")
                && let Ok(parsed) = url::Url::parse(s)
                && (!parsed.username().is_empty() || parsed.password().is_some())
            {
                return false;
            }
            true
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
        let mut bound = std::collections::BTreeSet::new();
        for (env, provider) in &def.environments {
            for (id, name) in &provider.bind {
                let field = format!("services.{service}.environments.{env}.bind.{id}");
                let Some(records) = config.contexts.get(id) else {
                    return Err(invalid(field, "unknown context").with_detail(
                        "available",
                        serde_json::json!(config.contexts.keys().collect::<Vec<_>>()),
                    ));
                };
                let Some(name) = name else { continue };
                bound.insert(id);
                if !records.contains_key(name) {
                    return Err(invalid(field, "unknown context record").with_detail(
                        "available",
                        serde_json::json!(records.keys().collect::<Vec<_>>()),
                    ));
                }
            }
        }
        for (env, provider) in &def.environments {
            for id in &bound {
                if !provider.bind.contains_key(*id) {
                    return Err(invalid(
                        format!("services.{service}.environments.{env}"),
                        &format!("another environment of `{service}` binds `{id}`; specify this environment's binding"),
                    )
                    .with_detail("context", (*id).clone().into())
                    .with_detail("available", serde_json::json!(config.contexts[*id].keys().collect::<Vec<_>>()))
                    .with_hint(format!("Set `bind.{id}` to a record name, or use `bind: {{{id}: null}}` to leave it unbound. See `runtree docs --section composition`.")));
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
    fn sibling_independence_is_explicit_per_context() {
        let mut cfg: RuntreeConfig = serde_json::from_value(serde_json::json!({
            "version":1,"project":"sample",
            "contexts":{"palette":{"dark":{}},"size":{"large":{}}},
            "services":{"view":{"environments":{
                "one":{"command":"view","bind":{"palette":"dark","size":null}},
                "two":{"command":"view","bind":{"size":"large"}}
            }}}
        }))
        .unwrap();
        let err = cfg.validate().unwrap_err();
        let details = err.details.unwrap();
        assert_eq!(details["field"], "services.view.environments.two");
        assert_eq!(details["context"], "palette");
        cfg.services
            .get_mut("view")
            .unwrap()
            .environments
            .get_mut("two")
            .unwrap()
            .bind
            .insert("palette".into(), None);
        cfg.validate().unwrap();
        let serialized = serde_json::to_value(&cfg).unwrap();
        assert_eq!(
            serialized["services"]["view"]["environments"]["two"]["bind"],
            serde_json::json!({"size":"large","palette":null})
        );
    }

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
            serde_json::json!("https://user:canary@example.test/api"),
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

    #[test]
    fn context_record_confirm_defaults_false_and_round_trips() {
        let cfg: RuntreeConfig = serde_json::from_value(serde_json::json!({
            "version": 1,
            "project": "sample",
            "contexts": {
                "tier": {
                    "dev": {},
                    "prod": { "confirm": true, "values": { "mode": "live" } }
                }
            },
            "services": {
                "api": {
                    "environments": {
                        "dev": { "command": "run", "bind": { "tier": "dev" } },
                        "prod": { "command": "run", "bind": { "tier": "prod" } }
                    }
                }
            }
        }))
        .unwrap();
        cfg.validate().unwrap();
        assert!(!cfg.contexts["tier"]["dev"].confirm);
        assert!(cfg.contexts["tier"]["prod"].confirm);
        let serialized = serde_json::to_value(&cfg).unwrap();
        assert!(
            serialized["contexts"]["tier"]["dev"]
                .get("confirm")
                .is_none()
        );
        assert_eq!(serialized["contexts"]["tier"]["prod"]["confirm"], true);
    }
}
