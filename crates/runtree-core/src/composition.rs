//! Selection is pure: no process inspection, credentials, filesystem reads or port allocation.
use regex::Regex;
use runtree_protocol::{
    ServiceEnvironment, ExitCode, RuntreeError, RuntreeResult, Selections, ServiceDefinition,
    ServiceOrigin, TaskConfig,
};
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

pub struct Catalog<'a> {
    pub services: &'a BTreeMap<String, ServiceDefinition>,
    pub presets: &'a BTreeMap<String, Selections>,
    pub default_preset: Option<&'a str>,
    pub tasks: &'a BTreeMap<String, TaskConfig>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    Preset(String),
    Explicit(Selections),
}

impl Request {
    pub fn explicit<'a>(args: impl IntoIterator<Item = &'a str>) -> RuntreeResult<Self> {
        let mut selections = Selections::new();
        for arg in args {
            let Some((id, name)) = arg.split_once('=').filter(|(id, name)| {
                runtree_protocol::is_valid_identifier(id)
                    && runtree_protocol::is_valid_identifier(name)
            }) else {
                return Err(invalid("INVALID_SELECTION", format!("Expected service=environment, got `{arg}`"))
                    .with_hint("Specify each choice as service=environment, even for a service with one environment."));
            };
            if selections.insert(id.into(), name.into()).is_some() {
                return Err(invalid(
                    "SELECTION_CONFLICT",
                    format!("Service `{id}` was selected more than once"),
                )
                .with_hint("Select exactly one environment per service."));
            }
        }
        Ok(Self::Explicit(selections))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Composition {
    pub preset: Option<String>,
    pub selections: Selections,
    pub protected: Vec<String>,
    #[serde(skip)]
    pub services: BTreeMap<String, ServicePlan>,
    #[serde(skip)]
    pub startup_order: Vec<String>,
    #[serde(skip)]
    pub value_order: Vec<String>,
}

/// Static relationships only. A declared managed process may be reused at
/// launch; determining that requires runtime inspection.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServicePlan {
    pub ownership: &'static str,
    pub waits_for: BTreeSet<String>,
    pub reads_from: BTreeSet<String>,
    /// Subset of reads that must be resolved before computing this service's values.
    pub export_inputs: BTreeSet<String>,
    pub task_requires: BTreeSet<String>,
}

impl ServicePlan {
    fn required(&self) -> impl Iterator<Item = &String> {
        self.waits_for
            .iter()
            .chain(&self.reads_from)
            .chain(&self.task_requires)
    }
}

/// Identifiers exclude both delimiters. This key is reversible and never slugified.
pub fn selection_key(map: &Selections) -> String {
    map.iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join(",")
}

pub fn run_id(repo: &str, path: &str, key: &str) -> String {
    let bytes = serde_json::to_vec(&(repo, path, key)).expect("strings serialize");
    format!("{:x}", Sha256::digest(bytes))[..12].to_string()
}

impl Composition {
    pub fn key(&self) -> String {
        selection_key(&self.selections)
    }

    pub fn environment<'a>(
        &self,
        services: &'a BTreeMap<String, ServiceDefinition>,
        id: &str,
    ) -> &'a ServiceEnvironment {
        &services[id].environments[&self.selections[id]]
    }
}

fn invalid(code: &str, message: String) -> RuntreeError {
    RuntreeError::new(code, message, ExitCode::InvalidArgs)
        .with_hint("Check the configured services and environments.")
}

static REFERENCE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\{\{\s*services\.([a-zA-Z0-9._-]+?)\.(?:(exports|ports)\.[a-zA-Z0-9._-]+|[a-zA-Z0-9_-]+)\s*\}\}",
    )
    .unwrap()
});

/// Visit only template-bearing config values, never application source or the contents of .env files.
fn references(value: &Value, out: &mut BTreeSet<String>, exports: &mut BTreeSet<String>) {
    match value {
        Value::String(s) => {
            for caps in REFERENCE.captures_iter(s) {
                out.insert(caps[1].into());
                if caps.get(2).is_some_and(|v| v.as_str() == "exports") {
                    exports.insert(caps[1].into());
                }
            }
        }
        Value::Array(values) => values.iter().for_each(|v| references(v, out, exports)),
        Value::Object(obj) => obj.values().for_each(|v| references(v, out, exports)),
        _ => {}
    }
}

// Inspect only interpolated fields of a task or probe. Descriptions, working
// directories and literal script payloads do not declare providers.
fn template_fields(fields: &mut Value) {
    if let Some(fields) = fields.as_object_mut() {
        let interpolate = fields.get("interpolate") != Some(&Value::Bool(false));
        fields.retain(|name, _| match name.as_str() {
            "command" | "body" | "tcpSend" | "tcpExpect" => interpolate,
            "env" | "envJson" | "envJsonPatch" | "envFiles" | "tcp" | "http" | "headers"
            | "bodyContains" | "bodyNotContains" | "json" => true,
            _ => false,
        });
    }
}

pub(crate) fn check_services(check: &runtree_protocol::VerifyCheckConfig) -> BTreeSet<String> {
    let mut ids = BTreeSet::new();
    ids.extend(check.env_from.clone());
    let mut fields = serde_json::to_value(check).unwrap();
    template_fields(&mut fields);
    references(&fields, &mut ids, &mut BTreeSet::new());
    ids
}

fn ordered(
    services: &BTreeMap<String, ServicePlan>,
    kind: &str,
    edges: fn(&ServicePlan) -> &BTreeSet<String>,
) -> RuntreeResult<Vec<String>> {
    fn visit<'a>(
        services: &'a BTreeMap<String, ServicePlan>,
        edges: fn(&ServicePlan) -> &BTreeSet<String>,
        id: &'a str,
        kind: &str,
        stack: &mut Vec<&'a str>,
        done: &mut BTreeSet<&'a str>,
        order: &mut Vec<String>,
    ) -> RuntreeResult<()> {
        if done.contains(id) {
            return Ok(());
        }
        if stack.contains(&id) {
            stack.push(id);
            return Err(invalid(
                "CYCLIC_DEPENDENCY",
                format!("Circular {kind} dependency: {}", stack.join(" → ")),
            ));
        }
        stack.push(id);
        for dep in edges(&services[id]) {
            visit(services, edges, dep, kind, stack, done, order)?;
        }
        stack.pop();
        done.insert(id);
        order.push(id.to_owned());
        Ok(())
    }
    let mut order = vec![];
    let mut done = BTreeSet::new();
    for id in services.keys() {
        visit(
            services,
            edges,
            id,
            kind,
            &mut vec![],
            &mut done,
            &mut order,
        )?;
    }
    Ok(order)
}

impl Catalog<'_> {
    /// Also available to the editor while the selection is incomplete.
    pub fn service_plan(&self, env: &ServiceEnvironment) -> ServicePlan {
        let origin = if env.url.is_some() {
            ServiceOrigin::Remote
        } else if env.command.is_empty() {
            ServiceOrigin::Configuration
        } else {
            ServiceOrigin::Runtree
        };
        let mut reads = BTreeSet::new();
        // Only schema fields can choose an envFrom provider. An application
        // JSON payload may contain an unrelated property with the same name.
        reads.extend(env.ready.iter().filter_map(|r| r.env_from.clone()));
        if let Some(runtree_protocol::ServiceHealthConfig::Detailed(health)) = &env.health {
            reads.extend(health.env_from.clone());
        }
        reads.extend(env.verify.values().flat_map(check_services));
        let mut export_refs = BTreeSet::new();
        let mut fields = serde_json::to_value(env).unwrap();
        for (name, field) in fields.as_object_mut().unwrap() {
            match name.as_str() {
                "ready" | "health" => template_fields(field),
                "splits" => {
                    for split in field.as_array_mut().into_iter().flatten() {
                        template_fields(split);
                    }
                }
                "command" | "env" | "envFiles" | "envJson" | "envJsonPatch" | "exports"
                | "links" => {}
                _ => continue,
            }
            references(field, &mut reads, &mut export_refs);
        }
        // Checks and tasks run after resolution, so cannot form a cycle in
        // computed exports.
        let mut task_requires = BTreeSet::new();
        for task in env
            .before_start
            .iter()
            .chain(&env.after_ready)
            .filter_map(|t| self.tasks.get(t))
        {
            task_requires.extend(task.depends_on.iter().cloned());
            reads.extend(task.env_from.clone());
            let mut fields = serde_json::to_value(task).unwrap();
            template_fields(&mut fields);
            references(&fields, &mut reads, &mut BTreeSet::new());
        }
        ServicePlan {
            ownership: origin.ownership(env.scope),
            waits_for: env.depends_on.iter().cloned().collect(),
            reads_from: reads,
            export_inputs: export_refs,
            task_requires,
        }
    }

    pub fn default_request(&self) -> Request {
        match self.default_preset {
            Some(preset) => Request::Preset(preset.into()),
            None => Request::Explicit(Selections::new()),
        }
    }

    fn environment(&self, id: &str, name: &str) -> RuntreeResult<&ServiceEnvironment> {
        let service = self.services.get(id).ok_or_else(|| {
            RuntreeError::new(
                "SERVICE_NOT_FOUND",
                format!("Unknown service `{id}`"),
                ExitCode::NotFound,
            )
            .with_detail(
                "available",
                serde_json::json!(self.services.keys().collect::<Vec<_>>()),
            )
        })?;
        service.environments.get(name).ok_or_else(|| {
            let available: Vec<_> = service.environments.keys().cloned().collect();
            invalid("ENV_NOT_FOUND", format!("Unknown selection `{id}={name}`"))
                .with_detail("available", serde_json::json!(available))
                .with_hint(format!(
                    "Available environments for {id}: {}",
                    available.join(", ")
                ))
        })
    }

    /// Accept a preset name at config boundaries or an exact selection key from the daemon.
    pub fn resolve(&self, selector: &str) -> RuntreeResult<Composition> {
        let req = if selector.is_empty() {
            self.default_request()
        } else if selector.contains('=') {
            Request::explicit(selector.split(','))?
        } else {
            Request::Preset(selector.into())
        };
        self.compose(&req)
    }

    pub fn compose(&self, request: &Request) -> RuntreeResult<Composition> {
        let (preset, selections) = match request {
            Request::Explicit(map) => (None, map),
            Request::Preset(p) => (
                Some(p.clone()),
                self.presets.get(p).ok_or_else(|| {
                    RuntreeError::new(
                        "PRESET_NOT_FOUND",
                        format!("Unknown preset `{p}`"),
                        ExitCode::NotFound,
                    )
                    .with_detail(
                        "available",
                        serde_json::json!(self.presets.keys().collect::<Vec<_>>()),
                    )
                    .with_hint("Check the configured presets.")
                })?,
            ),
        };
        if selections.is_empty() {
            return Err(invalid("SELECTION_REQUIRED", "No services selected".into())
                .with_hint("List service=environment pairs or use -p <preset>."));
        }

        let mut services = BTreeMap::new();
        let mut protected = vec![];
        let mut missing = BTreeMap::<String, BTreeSet<String>>::new();
        for (id, name) in selections {
            let env = self.environment(id, name)?;
            if env.confirm {
                protected.push(format!("{id}={name}"));
            }
            let service = self.service_plan(env);
            for dep in service.required() {
                if !self.services.contains_key(dep) {
                    return Err(invalid(
                        "SERVICE_NOT_FOUND",
                        format!("{id}={name} references unknown service `{dep}`"),
                    ));
                }
                if !selections.contains_key(dep) {
                    missing
                        .entry(dep.clone())
                        .or_default()
                        .insert(format!("{id}={name}"));
                }
            }
            services.insert(id.clone(), service);
        }
        if !missing.is_empty() {
            return Err(self.incomplete(selections, &missing));
        }
        Ok(Composition {
            preset,
            selections: selections.clone(),
            protected,
            startup_order: ordered(&services, "startup", |s| &s.waits_for)?,
            value_order: ordered(&services, "export", |s| &s.export_inputs)?,
            services,
        })
    }

    fn incomplete(
        &self,
        selections: &Selections,
        missing: &BTreeMap<String, BTreeSet<String>>,
    ) -> RuntreeError {
        let mut details = BTreeMap::new();
        let mut message = String::from("Missing required services:");
        for (id, required_by) in missing {
            let available: Vec<_> = self.services[id].environments.keys().collect();
            let choices = available
                .iter()
                .map(|name| format!("{id}={name}"))
                .collect::<Vec<_>>();
            message.push_str(&format!(
                "\n  {} (required by {})",
                choices.join(" or "),
                required_by.iter().cloned().collect::<Vec<_>>().join(", ")
            ));
            details.insert(
                id,
                serde_json::json!({"requiredBy": required_by, "available": available}),
            );
        }
        invalid("INCOMPLETE_SELECTION", message)
            .with_detail("missing", serde_json::json!(details))
            .with_hint(format!(
                "Add the missing selections to `runtree start {}`.",
                selection_key(selections).replace(',', " ")
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_providers_without_expanding_and_keep_url_cycles_separate_from_waits() {
        let services = serde_yaml_ng::from_str(
            r#"
web:
  environments:
    dev: {command: web, env: {API: "{{ services.api.origin }}"}}
api:
  environments:
    dev: {command: api, dependsOn: [db], env: {UI: "{{ services.web.origin }}"}}
    stage: {url: "https://example.org", confirm: true}
db:
  environments:
    test: {command: db}
"#,
        )
        .unwrap();
        let presets = serde_yaml_ng::from_str("ui: {web: dev, api: dev, db: test}").unwrap();
        let catalog = Catalog {
            services: &services,
            presets: &presets,
            default_preset: Some("ui"),
            tasks: &BTreeMap::new(),
        };
        let default = catalog.resolve("").unwrap();
        assert_eq!(default.key(), "api=dev,db=test,web=dev");
        let partial = catalog.resolve("api=dev").unwrap_err();
        assert_eq!(partial.code, "INCOMPLETE_SELECTION");
        let missing = &partial.details.unwrap()["missing"];
        assert_eq!(missing["web"]["available"][0], "dev");
        assert_eq!(missing["db"]["requiredBy"][0], "api=dev");
        assert_eq!(default.startup_order, ["db", "api", "web"]);
        assert_eq!(
            default.services["api"].waits_for,
            BTreeSet::from(["db".into()])
        );
        assert_eq!(
            default.services["api"].reads_from,
            BTreeSet::from(["web".into()])
        );
        assert!(default.services["web"].reads_from.contains("api"));
        assert!(default.services["web"].export_inputs.is_empty());
        let stage = catalog.resolve("web=dev,api=stage").unwrap();
        assert_eq!(stage.key(), "api=stage,web=dev");
        assert_eq!(stage.protected, ["api=stage"]);
        assert_eq!(stage.services["api"].ownership, "remote");
        for args in [["api=stage", "api=dev"], ["api=dev", "api=dev"]] {
            assert_eq!(
                Request::explicit(args).unwrap_err().code,
                "SELECTION_CONFLICT"
            );
        }
    }
}
