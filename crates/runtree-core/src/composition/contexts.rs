use super::*;
use runtree_protocol::Contexts;

/// Only public identifiers leave composition. Data stays in the source config.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Binding {
    pub name: String,
    pub bound_by: Vec<String>,
}

pub type Bindings = BTreeMap<String, Binding>;

/// Resolution borrows the same literal records for offline and runtime inputs.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ContextInputs<'a> {
    pub definitions: &'a Contexts,
    pub bindings: &'a Bindings,
}

fn property<'a>(record: &'a runtree_protocol::ContextRecord, key: &str) -> Option<&'a Value> {
    lookup_export_path(&record.values, key.strip_prefix("values.")?)
}

impl ContextInputs<'_> {
    pub(crate) fn lookup(&self, reference: &str) -> Option<Value> {
        let (id, key) = reference.strip_prefix("contexts.")?.split_once('.')?;
        let name = &self.bindings.get(id)?.name;
        if key == "name" {
            return Some(Value::String(name.clone()));
        }
        property(self.definitions.get(id)?.get(name)?, key).cloned()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BindingConflict {
    pub context: String,
    pub record: String,
    pub target_record: String,
}

impl Catalog<'_> {
    pub(super) fn check_context_reads(
        &self,
        reads: &BTreeMap<String, BTreeSet<String>>,
        bindings: Option<&Bindings>,
    ) -> RuntreeResult<()> {
        for (reference, fields) in reads {
            let field = fields.first().unwrap();
            let Some((id, key)) = reference
                .strip_prefix("contexts.")
                .and_then(|r| r.split_once('.'))
                .filter(|(id, key)| !id.is_empty() && !key.is_empty())
            else {
                return Err(invalid(
                    "TEMPLATE_INVALID",
                    format!("{field}: malformed context reference `{reference}`"),
                )
                .with_detail("field", field.clone().into())
                .with_hint(
                    "Use `{{ contexts.<id>.name }}` or `{{ contexts.<id>.values.<key> }}`.",
                ));
            };
            let Some(records) = self.contexts.get(id) else {
                return Err(invalid("CONTEXT_NOT_FOUND",format!("{field} references an unknown context `{id}`"))
                    .with_detail("field", field.clone().into())
                    .with_detail("available",serde_json::json!(self.contexts.keys().collect::<Vec<_>>()))
                    .with_hint("Use {{ contexts.<id>.name }} or {{ contexts.<id>.values.<key> }} for a declared context."));
            };
            let selected = bindings.and_then(|m| m.get(id));
            if !records.iter().any(|(name, record)| {
                selected.is_none_or(|b| &b.name == name)
                    && (key == "name" || property(record, key).is_some())
            }) {
                return Err(invalid(
                    "CONTEXT_PROPERTY_UNAVAILABLE",
                    format!("{field} requires unavailable `{reference}`"),
                )
                .with_detail("field", field.clone().into())
                .with_detail("property", reference.clone().into())
                .with_detail("binding", serde_json::json!(selected))
                .with_hint(format!(
                    "Check the record names and literal values under contexts.{id}."
                )));
            }
        }
        Ok(())
    }

    pub(super) fn require_contexts<'a>(
        &self,
        plans: impl Iterator<Item = &'a ServicePlan>,
        bindings: &Bindings,
        selections: &Selections,
    ) -> RuntreeResult<()> {
        #[derive(Default)]
        struct Missing<'a> {
            fields: BTreeSet<&'a String>,
            properties: BTreeSet<&'a str>,
        }
        let mut missing = BTreeMap::<&str, Missing<'_>>::new();
        for plan in plans {
            self.check_context_reads(&plan.context_reads, Some(bindings))?;
            for (reference, fields) in &plan.context_reads {
                let (id, key) = reference["contexts.".len()..].split_once('.').unwrap();
                if !bindings.contains_key(id) {
                    let requirement = missing.entry(id).or_default();
                    requirement.fields.extend(fields);
                    requirement.properties.insert(key);
                }
            }
        }
        if missing.is_empty() {
            return Ok(());
        }
        let mut message = "Missing shared settings:".to_owned();
        let mut details = BTreeMap::new();
        let mut sites = BTreeSet::new();
        for (id, Missing { fields, properties }) in missing {
            sites.extend(fields.iter().copied());
            let mut candidates = Vec::new();
            let mut protected = Vec::new();
            let mut labels = Vec::new();
            for (svc, def) in self.services {
                for (name, env) in &def.environments {
                    let Some(record) = env
                        .bind
                        .get(id)
                        .and_then(Option::as_ref)
                        .and_then(|n| self.contexts[id].get(n))
                    else {
                        continue;
                    };
                    if properties
                        .iter()
                        .any(|key| *key != "name" && property(record, key).is_none())
                    {
                        continue;
                    }
                    let mut trial = selections.clone();
                    trial.insert(svc.clone(), name.clone());
                    if self.compatibility_conflicts(&trial).is_empty() {
                        let pair = format!("{svc}={name}");
                        if self.protected(env) {
                            protected.push(pair.clone());
                            labels.push(format!("{pair} (Requires confirmation)"));
                        } else {
                            labels.push(pair.clone());
                        }
                        candidates.push(pair);
                    }
                }
            }
            let choices = if labels.is_empty() {
                "no selected or available environment can provide this setting with your current choices".to_owned()
            } else {
                labels.join(", ")
            };
            message.push_str(&format!(
                "\n  {id}: {choices}; required by {}",
                fields.first().unwrap()
            ));
            details.insert(
                id,
                serde_json::json!({"fields":fields,"providers":candidates,"protected":protected}),
            );
        }
        Err(invalid("INCOMPLETE_SELECTION", message)
            .with_detail("field", serde_json::json!(sites.first()))
            .with_detail("fields", serde_json::json!(sites))
            .with_detail("missingContexts", serde_json::json!(details))
            .with_hint("Choose an environment that provides each missing setting, or add `bind` to an environment under `services`."))
    }

    /// Collect all sources, including redundant agreements. A disagreement has
    /// no winner, even while the interactive selection is incomplete.
    pub fn bindings(&self, selections: &Selections) -> Bindings {
        self.collect_bindings(selections).0
    }

    pub(super) fn collect_bindings(
        &self,
        selections: &Selections,
    ) -> (Bindings, Vec<CompatibilityConflict>) {
        let mut result = Bindings::new();
        let mut conflicts = Vec::new();
        let mut sources = BTreeMap::<&str, Vec<(&String, &String, &String)>>::new();
        for (id, name) in selections {
            let Ok(env) = self.environment(id, name) else {
                continue;
            };
            for (context, record) in &env.bind {
                let Some(record) = record else { continue };
                let group = sources.entry(context).or_default();
                for &(peer, option, other) in group.iter() {
                    if record != other {
                        conflicts.push(CompatibilityConflict {
                            service: peer.clone(),
                            environment: option.clone(),
                            target_service: id.clone(),
                            target_environment: name.clone(),
                            allowed: vec![],
                            binding: Some(BindingConflict {
                                context: context.clone(),
                                record: other.clone(),
                                target_record: record.clone(),
                            }),
                        });
                    }
                }
                group.push((id, name, record));
            }
        }
        for (context, group) in sources {
            let record = group[0].2;
            if group.iter().all(|(_, _, other)| *other == record) {
                result.insert(
                    context.to_owned(),
                    Binding {
                        name: record.clone(),
                        bound_by: group
                            .iter()
                            .map(|(id, name, _)| format!("{id}={name}"))
                            .collect(),
                    },
                );
            }
        }
        (result, conflicts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn independent_bindings_compose_with_peer_rules_and_protection() {
        let config: runtree_protocol::RuntreeConfig = serde_yaml_ng::from_str(
            r#"
version: 1
project: print
contexts:
  size: {small: {}, large: {}}
  ink: {black: {}, blue: {}}
services:
  device:
    environments:
      portable: {command: run, bind: {size: small}}
      studio: {command: run, bind: {size: large}, confirm: true}
      virtual: {command: run, bind: {size: null}}
  template:
    environments:
      card: {exports: {type: a}, bind: {size: small, ink: blue}}
      poster: {exports: {type: b}, bind: {size: large, ink: black}}
  finish:
    environments:
      foil: {command: apply, bind: {ink: blue}, compatibleWith: {device: portable}}
"#,
        )
        .unwrap();
        config.validate().unwrap();
        let cat = catalog(&config);
        let plan = cat
            .resolve("template=card,device=portable,finish=foil")
            .unwrap();
        assert_eq!(
            plan.contexts["size"].bound_by,
            ["device=portable", "template=card"]
        );
        assert_eq!(
            plan.contexts["ink"].bound_by,
            ["finish=foil", "template=card"]
        );
        assert!(cat.resolve("device=virtual").unwrap().contexts.is_empty());
        assert!(cat.resolve("device=virtual,template=poster").is_ok());
        let err = cat.resolve("device=studio,template=card").unwrap_err();
        assert_eq!(err.code, "INCOMPATIBLE_SELECTION");
        let details = err.details.unwrap();
        assert_eq!(details["conflicts"][0]["binding"]["context"], "size");
        assert_eq!(
            details["suggestions"],
            serde_json::json!(["device=portable", "device=virtual", "template=poster"])
        );
        let plan = cat.resolve("device=studio,template=poster").unwrap();
        assert_eq!(plan.protected, ["device=studio"]);
        let err = cat
            .resolve("device=studio,template=card,finish=foil")
            .unwrap_err();
        assert_eq!(
            err.details.unwrap()["conflicts"].as_array().unwrap().len(),
            2
        );
    }

    #[test]
    fn context_record_confirm_protects_all_binders_and_missing_context_candidates() {
        let config: runtree_protocol::RuntreeConfig = serde_yaml_ng::from_str(
            r#"
version: 1
project: deploy
contexts:
  tier:
    staging: {values: {region: eu}}
    production: {confirm: true, values: {region: eu}}
services:
  app:
    environments:
      local: {command: run, env: {TIER: "{{ contexts.tier.name }}"}}
  api:
    environments:
      staging: {url: https://staging.example.test, bind: {tier: staging}}
      production: {url: https://prod.example.test, bind: {tier: production}}
      local: {command: run, bind: {tier: null}}
  db:
    environments:
      staging: {command: tunnel, bind: {tier: staging}}
      production-us: {command: tunnel-us, bind: {tier: production}}
"#,
        )
        .unwrap();
        config.validate().unwrap();
        let cat = catalog(&config);

        let staging = cat.resolve("app=local,api=local,db=staging").unwrap();
        assert!(staging.protected.is_empty());

        let prod_local = cat.resolve("app=local,api=local,db=production-us").unwrap();
        assert_eq!(prod_local.protected, ["db=production-us"]);
        assert_eq!(
            cat.protection_sources(&config.services["db"].environments["production-us"]),
            ["context:tier=production"]
        );
        assert!(
            cat.protection_sources(&config.services["api"].environments["local"])
                .is_empty()
        );

        let err = cat.resolve("app=local").unwrap_err();
        assert_eq!(err.code, "INCOMPLETE_SELECTION");
        let missing = &err.details.unwrap()["missingContexts"]["tier"];
        assert_eq!(
            missing["protected"],
            serde_json::json!(["api=production", "db=production-us"])
        );
    }
}
