use super::*;

/// Only public identifiers leave composition. Data stays in the source config.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Binding {
    pub name: String,
    pub bound_by: Vec<String>,
}

pub type Bindings = BTreeMap<String, Binding>;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BindingConflict {
    pub context: String,
    pub record: String,
    pub target_record: String,
}

impl Catalog<'_> {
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
      virtual: {command: run}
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
}
