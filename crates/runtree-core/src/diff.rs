//! Side-by-side comparison of resolved endpoints, public exports and process
//! inputs between two compositions (`runtree inspect diff`).
use std::collections::{BTreeMap, BTreeSet};

use runtree_protocol::{
    ExitCode, ResolvedDeployment, ResolvedService, RuntreeError, RuntreeResult, Selections,
    SensitiveValues,
};
use serde::Serialize;
use serde_json::Value;

use crate::composition::Composition;
use crate::resolver::EnvironmentTrace;

pub const DIFF_BOUNDARY_NOTE: &str = "Shows inputs supplied by runtree; processes, wrapper scripts or host tools may also read unlisted files or defaults at runtime.";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectionDiff {
    pub worktree: String,
    pub configured: bool,
    pub left: SelectionSideSummary,
    pub right: SelectionSideSummary,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub contexts: Vec<ContextDiffEntry>,
    pub services: BTreeMap<String, ServiceInputDiff>,
    pub boundary_note: &'static str,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectionSideSummary {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    pub selections: Selections,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub protected: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub contexts: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextDiffEntry {
    pub context: String,
    pub status: &'static str,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub right: Option<String>,
    pub left_protected: bool,
    pub right_protected: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FieldChange<T> {
    pub left: T,
    pub right: T,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffEnvEntry {
    pub key: String,
    pub value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffEnvChange {
    pub key: String,
    pub left_value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left_source: Option<String>,
    pub right_value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub right_source: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub redacted_difference: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnchangedEnvEntry {
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvDiff {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub added: Vec<DiffEnvEntry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed: Vec<DiffEnvEntry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changed: Vec<DiffEnvChange>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub unchanged_by_source: BTreeMap<String, Vec<UnchangedEnvEntry>>,
    #[serde(default, skip_serializing_if = "is_zero_usize")]
    pub unchanged_injected_count: usize,
}

impl EnvDiff {
    pub fn has_differences(&self) -> bool {
        !self.added.is_empty() || !self.removed.is_empty() || !self.changed.is_empty()
    }
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportsDiff {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub added: BTreeMap<String, Value>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub removed: BTreeMap<String, Value>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub changed: BTreeMap<String, FieldChange<Value>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unchanged_keys: Vec<String>,
}

impl ExportsDiff {
    pub fn has_differences(&self) -> bool {
        !self.added.is_empty() || !self.removed.is_empty() || !self.changed.is_empty()
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceInputDiff {
    pub status: &'static str,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left_environment: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub right_environment: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left_kind: Option<&'static str>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub right_kind: Option<&'static str>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<FieldChange<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<FieldChange<Option<String>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin_url: Option<FieldChange<Option<String>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ports: Option<FieldChange<BTreeMap<String, Option<u16>>>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env_files_left: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env_files_right: Vec<String>,
    #[serde(default, skip_serializing_if = "ExportsDiff::is_empty")]
    pub exports: ExportsDiff,
    #[serde(default, skip_serializing_if = "EnvDiff::is_empty")]
    pub env: EnvDiff,
}

impl ExportsDiff {
    fn is_empty(&self) -> bool {
        !self.has_differences() && self.unchanged_keys.is_empty()
    }
}

impl EnvDiff {
    fn is_empty(&self) -> bool {
        !self.has_differences()
            && self.unchanged_by_source.is_empty()
            && self.unchanged_injected_count == 0
    }
}

fn is_zero_usize(v: &usize) -> bool {
    *v == 0
}

pub struct DiffSide<'a> {
    pub plan: &'a Composition,
    pub resolved: &'a ResolvedDeployment,
    pub trace: &'a EnvironmentTrace,
}

fn service_kind(s: &ResolvedService) -> &'static str {
    if s.endpoint.is_some() {
        "remote"
    } else if !s.managed {
        "configuration"
    } else {
        "managed"
    }
}

fn service_raw_url(s: &ResolvedService) -> Option<String> {
    s.endpoint
        .as_deref()
        .or_else(|| s.route.as_ref().map(|r| r.url.as_str()))
        .map(str::to_owned)
}

fn service_url(s: &ResolvedService, sensitive: &SensitiveValues) -> Option<String> {
    service_raw_url(s).map(|u| sensitive.redact_http_target(&u))
}

fn service_raw_origin(s: &ResolvedService) -> Option<String> {
    s.origin_url().or_else(|| service_raw_url(s))
}

fn service_origin(s: &ResolvedService, sensitive: &SensitiveValues) -> Option<String> {
    service_raw_origin(s).map(|u| sensitive.redact_http_target(&u))
}

fn effective_ports(s: &ResolvedService) -> BTreeMap<String, Option<u16>> {
    let mut ports = s.named_ports.clone();
    for (name, port) in &s.allocated_ports {
        ports.insert(name.clone(), Some(*port));
    }
    ports
}

fn raw_effective_env(s: &ResolvedService, configured: bool) -> BTreeMap<String, String> {
    let mut raw = s.env.clone();
    if !configured {
        for (k, ov) in &s.launch_overrides {
            raw.insert(k.clone(), ov.effective.clone());
        }
    }
    raw
}

fn redact_env(
    raw: &BTreeMap<String, String>,
    tainted_keys: &BTreeSet<String>,
    sensitive: &SensitiveValues,
) -> BTreeMap<String, String> {
    sensitive.redact_env(raw, tainted_keys, false)
}

fn effective_env(
    s: &ResolvedService,
    configured: bool,
    sensitive: &SensitiveValues,
) -> BTreeMap<String, String> {
    let raw = raw_effective_env(s, configured);
    let tainted = s.effective_tainted_env_keys(configured);
    redact_env(&raw, &tainted, sensitive)
}

fn redacted_exports(s: &ResolvedService, sensitive: &SensitiveValues) -> BTreeMap<String, Value> {
    s.exports
        .iter()
        .map(|(k, v)| {
            let mut val = v.clone();
            if let Some(taint) = s.export_taint.get(k) {
                taint.redact_value(&mut val, sensitive);
            } else {
                sensitive.redact_json_value(&mut val);
            }
            (k.clone(), val)
        })
        .collect()
}

fn side_summary(side: &DiffSide<'_>) -> SelectionSideSummary {
    SelectionSideSummary {
        id: side.resolved.deployment_id.clone(),
        preset: side.plan.preset.clone(),
        selections: side.plan.selections.clone(),
        protected: side.plan.protected.clone(),
        contexts: side
            .plan
            .contexts
            .iter()
            .map(|(k, b)| (k.clone(), b.name.clone()))
            .collect(),
    }
}

pub fn compare_resolutions(
    left: &DiffSide<'_>,
    right: &DiffSide<'_>,
    config: &runtree_protocol::RuntreeConfig,
    service_filter: Option<&str>,
    configured: bool,
    include_unchanged_values: bool,
) -> RuntreeResult<SelectionDiff> {
    let left_map: BTreeMap<&str, &ResolvedService> = left
        .resolved
        .services
        .iter()
        .map(|s| (s.id.as_str(), s))
        .collect();
    let right_map: BTreeMap<&str, &ResolvedService> = right
        .resolved
        .services
        .iter()
        .map(|s| (s.id.as_str(), s))
        .collect();
    let all_ids: BTreeSet<&str> = left_map
        .keys()
        .copied()
        .chain(right_map.keys().copied())
        .collect();

    if let Some(svc) = service_filter
        && !all_ids.contains(svc)
    {
        return Err(RuntreeError::new(
            "SERVICE_NOT_FOUND",
            format!("Service \"{svc}\" is not selected in either side of the diff"),
            ExitCode::NotFound,
        )
        .with_detail(
            "available",
            serde_json::json!(all_ids.iter().collect::<Vec<_>>()),
        )
        .with_hint("Choose a service selected in the left or right composition."));
    }

    let combined = left.resolved.sensitive.merge(&right.resolved.sensitive);

    // Contexts diff
    let all_contexts: BTreeSet<&str> = left
        .plan
        .contexts
        .keys()
        .chain(right.plan.contexts.keys())
        .map(String::as_str)
        .collect();
    let mut contexts = Vec::new();
    for ctx_id in all_contexts {
        let l_name = left.plan.contexts.get(ctx_id).map(|b| b.name.clone());
        let r_name = right.plan.contexts.get(ctx_id).map(|b| b.name.clone());
        let l_prot = l_name.as_deref().is_some_and(|rec| {
            config
                .contexts
                .get(ctx_id)
                .and_then(|m| m.get(rec))
                .is_some_and(|r| r.confirm)
        });
        let r_prot = r_name.as_deref().is_some_and(|rec| {
            config
                .contexts
                .get(ctx_id)
                .and_then(|m| m.get(rec))
                .is_some_and(|r| r.confirm)
        });
        let status = match (&l_name, &r_name) {
            (None, Some(_)) => "added",
            (Some(_), None) => "removed",
            (Some(a), Some(b)) if a != b || l_prot != r_prot => "changed",
            _ => "unchanged",
        };
        contexts.push(ContextDiffEntry {
            context: ctx_id.into(),
            status,
            left: l_name,
            right: r_name,
            left_protected: l_prot,
            right_protected: r_prot,
        });
    }

    let mut services = BTreeMap::new();
    for svc_id in all_ids {
        if service_filter.is_some_and(|f| f != svc_id) {
            continue;
        }
        let l_svc = left_map.get(svc_id).copied();
        let r_svc = right_map.get(svc_id).copied();
        let env_files_left: Vec<String> = left
            .trace
            .loaded_files(svc_id)
            .iter()
            .map(|p| combined.redact(p))
            .collect();
        let env_files_right: Vec<String> = right
            .trace
            .loaded_files(svc_id)
            .iter()
            .map(|p| combined.redact(p))
            .collect();

        let entry = match (l_svc, r_svc) {
            (None, Some(r)) => {
                let r_env = effective_env(r, configured, &combined);
                let mut env_diff = EnvDiff::default();
                for (k, v) in r_env {
                    if right.trace.is_injected(svc_id, &k) {
                        continue;
                    }
                    let src = right.trace.compact_source(svc_id, &k, &combined);
                    env_diff.added.push(DiffEnvEntry {
                        key: k,
                        value: v,
                        source: src,
                    });
                }
                let r_exp = redacted_exports(r, &combined);
                ServiceInputDiff {
                    status: "added",
                    left_environment: None,
                    right_environment: Some(r.environment.clone()),
                    left_kind: None,
                    right_kind: Some(service_kind(r)),
                    command: None,
                    url: service_url(r, &combined).map(|u| FieldChange {
                        left: None,
                        right: Some(u),
                    }),
                    origin_url: None,
                    ports: (!effective_ports(r).is_empty()).then(|| FieldChange {
                        left: BTreeMap::new(),
                        right: effective_ports(r),
                    }),
                    env_files_left,
                    env_files_right,
                    exports: ExportsDiff {
                        added: r_exp,
                        ..Default::default()
                    },
                    env: env_diff,
                }
            }
            (Some(l), None) => {
                let l_env = effective_env(l, configured, &combined);
                let mut env_diff = EnvDiff::default();
                for (k, v) in l_env {
                    if left.trace.is_injected(svc_id, &k) {
                        continue;
                    }
                    let src = left.trace.compact_source(svc_id, &k, &combined);
                    env_diff.removed.push(DiffEnvEntry {
                        key: k,
                        value: v,
                        source: src,
                    });
                }
                let l_exp = redacted_exports(l, &combined);
                ServiceInputDiff {
                    status: "removed",
                    left_environment: Some(l.environment.clone()),
                    right_environment: None,
                    left_kind: Some(service_kind(l)),
                    right_kind: None,
                    command: None,
                    url: service_url(l, &combined).map(|u| FieldChange {
                        left: Some(u),
                        right: None,
                    }),
                    origin_url: None,
                    ports: (!effective_ports(l).is_empty()).then(|| FieldChange {
                        left: effective_ports(l),
                        right: BTreeMap::new(),
                    }),
                    env_files_left,
                    env_files_right,
                    exports: ExportsDiff {
                        removed: l_exp,
                        ..Default::default()
                    },
                    env: env_diff,
                }
            }
            (Some(l), Some(r)) => {
                let l_cmd = combined.redact(&l.command);
                let r_cmd = combined.redact(&r.command);
                let command = (l.command != r.command || l_cmd != r_cmd).then_some(FieldChange {
                    left: l_cmd,
                    right: r_cmd,
                });
                let l_raw_url = service_raw_url(l);
                let r_raw_url = service_raw_url(r);
                let l_url = service_url(l, &combined);
                let r_url = service_url(r, &combined);
                let url = (l_raw_url != r_raw_url || l_url != r_url).then(|| FieldChange {
                    left: l_url.clone(),
                    right: r_url.clone(),
                });
                let l_raw_origin = service_raw_origin(l);
                let r_raw_origin = service_raw_origin(r);
                let l_origin = service_origin(l, &combined);
                let r_origin = service_origin(r, &combined);
                let origin_url = ((l_raw_origin != r_raw_origin || l_origin != r_origin)
                    && (l_raw_origin != l_raw_url || r_raw_origin != r_raw_url))
                    .then_some(FieldChange {
                        left: l_origin,
                        right: r_origin,
                    });
                let l_ports = effective_ports(l);
                let r_ports = effective_ports(r);
                let ports = (l_ports != r_ports).then_some(FieldChange {
                    left: l_ports,
                    right: r_ports,
                });

                // Exports diff (compare raw values before redaction so differing secrets are detected)
                let l_exp = redacted_exports(l, &combined);
                let r_exp = redacted_exports(r, &combined);
                let exp_keys: BTreeSet<&String> = l_exp.keys().chain(r_exp.keys()).collect();
                let mut exports = ExportsDiff::default();
                for k in exp_keys {
                    match (l_exp.get(k), r_exp.get(k)) {
                        (None, Some(rv)) => {
                            exports.added.insert(k.clone(), rv.clone());
                        }
                        (Some(lv), None) => {
                            exports.removed.insert(k.clone(), lv.clone());
                        }
                        (Some(lv), Some(rv))
                            if l.exports.get(k) != r.exports.get(k) || lv != rv =>
                        {
                            exports.changed.insert(
                                k.clone(),
                                FieldChange {
                                    left: lv.clone(),
                                    right: rv.clone(),
                                },
                            );
                        }
                        (Some(_), Some(_)) => {
                            exports.unchanged_keys.push(k.clone());
                        }
                        (None, None) => {}
                    }
                }

                // Env diff (compare raw values in memory before redaction; never store/emit raw secrets)
                let l_raw_env = raw_effective_env(l, configured);
                let r_raw_env = raw_effective_env(r, configured);
                let l_tainted = l.effective_tainted_env_keys(configured);
                let r_tainted = r.effective_tainted_env_keys(configured);
                let l_env = redact_env(&l_raw_env, &l_tainted, &combined);
                let r_env = redact_env(&r_raw_env, &r_tainted, &combined);
                let env_keys: BTreeSet<&String> = l_env.keys().chain(r_env.keys()).collect();
                let mut env_diff = EnvDiff::default();
                for k in env_keys {
                    let l_inj = left.trace.is_injected(svc_id, k);
                    let r_inj = right.trace.is_injected(svc_id, k);
                    let l_src = left.trace.compact_source(svc_id, k, &combined);
                    let r_src = right.trace.compact_source(svc_id, k, &combined);
                    match (l_env.get(k), r_env.get(k)) {
                        (None, Some(rv)) => {
                            if r_inj {
                                continue;
                            }
                            env_diff.added.push(DiffEnvEntry {
                                key: k.clone(),
                                value: rv.clone(),
                                source: r_src,
                            });
                        }
                        (Some(lv), None) => {
                            if l_inj {
                                continue;
                            }
                            env_diff.removed.push(DiffEnvEntry {
                                key: k.clone(),
                                value: lv.clone(),
                                source: l_src,
                            });
                        }
                        (Some(lv), Some(rv)) => {
                            let raw_differs = l_raw_env.get(k) != r_raw_env.get(k);
                            if raw_differs || lv != rv {
                                if l_inj && r_inj {
                                    continue;
                                }
                                env_diff.changed.push(DiffEnvChange {
                                    key: k.clone(),
                                    left_value: lv.clone(),
                                    left_source: l_src,
                                    right_value: rv.clone(),
                                    right_source: r_src,
                                    redacted_difference: raw_differs && lv == rv,
                                });
                            } else {
                                if l_inj && r_inj {
                                    env_diff.unchanged_injected_count += 1;
                                    continue;
                                }
                                let group = match (l_src, r_src) {
                                    (Some(a), Some(b)) if a == b => a,
                                    (Some(a), Some(b)) => format!("{a} / {b}"),
                                    (Some(a), None) | (None, Some(a)) => a,
                                    (None, None) => "other".into(),
                                };
                                env_diff.unchanged_by_source.entry(group).or_default().push(
                                    UnchangedEnvEntry {
                                        key: k.clone(),
                                        value: include_unchanged_values.then(|| lv.clone()),
                                    },
                                );
                            }
                        }
                        (None, None) => {}
                    }
                }

                let changed = l.environment != r.environment
                    || command.is_some()
                    || url.is_some()
                    || origin_url.is_some()
                    || ports.is_some()
                    || env_files_left != env_files_right
                    || exports.has_differences()
                    || env_diff.has_differences();

                ServiceInputDiff {
                    status: if changed { "changed" } else { "unchanged" },
                    left_environment: Some(l.environment.clone()),
                    right_environment: Some(r.environment.clone()),
                    left_kind: Some(service_kind(l)),
                    right_kind: Some(service_kind(r)),
                    command,
                    url,
                    origin_url,
                    ports,
                    env_files_left,
                    env_files_right,
                    exports,
                    env: env_diff,
                }
            }
            (None, None) => unreachable!(),
        };
        services.insert(svc_id.into(), entry);
    }

    Ok(SelectionDiff {
        worktree: left.resolved.worktree.slug.clone(),
        configured,
        left: side_summary(left),
        right: side_summary(right),
        contexts,
        services,
        boundary_note: DIFF_BOUNDARY_NOTE,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::composition::{Request, catalog};
    use crate::resolver::{ResolveOptions, resolve_inputs};
    use runtree_protocol::{AgentOrigin, RuntreeConfig, WorktreeInfo};
    use std::fs;
    use tempfile::TempDir;

    #[test]
    fn diff_highlights_changed_inputs_unchanged_env_files_and_redacts_secrets() {
        let dir = TempDir::new().unwrap();
        let backend = dir.path().join("backend");
        fs::create_dir_all(&backend).unwrap();
        fs::write(
            backend.join(".env.staging"),
            "PROFILE=eu-default\nTLS_VERIFY=0\nAPI_SECRET=top-secret-canary\n",
        )
        .unwrap();
        let config: RuntreeConfig = serde_yaml_ng::from_str(
            r#"
version: 1
project: region-diff
routing: { mode: direct, host: 127.0.0.1 }
contexts:
  tier:
    staging: { values: { apiUrls: { eu: "https://eu.example.test", us: "https://us.example.test" } } }
services:
  db:
    environments:
      staging-eu:
        command: ./tunnel-eu
        bind: { tier: staging }
        ports: { pg: 5432 }
        exports: { region: eu }
      staging-us:
        command: ./tunnel-us
        bind: { tier: staging }
        ports: { pg: 5433 }
        exports: { region: us }
  api:
    environments:
      local:
        dir: backend
        command: ./serve --port {{ port }}
        route: true
        bind: { tier: null }
        envFiles: [{ path: .env.staging, secret: false }]
        secrets: [API_SECRET]
        env:
          DB_PORT: "{{ services.db.ports.pg }}"
          REGION: "{{ services.db.exports.region }}"
        exports:
          urls: "{{ contexts.tier.values.apiUrls }}"
        exportsPatch:
          urls:
            "{{ services.db.exports.region }}": "{{ origin }}"
"#,
        )
        .unwrap();
        config.validate().unwrap();
        let wt = WorktreeInfo {
            path: dir.path().to_string_lossy().to_string(),
            head: "deadbeef".into(),
            branch: Some("main".into()),
            slug: "main".into(),
            is_main: true,
            is_detached: false,
            is_locked: false,
            is_prunable: false,
            origin: AgentOrigin::Main,
        };
        let cat = catalog(&config);
        let left_plan = cat
            .compose(&Request::explicit(["api=local", "db=staging-eu"]).unwrap())
            .unwrap();
        let right_plan = cat
            .compose(&Request::explicit(["api=local", "db=staging-us"]).unwrap())
            .unwrap();

        let mut l_trace = EnvironmentTrace::default();
        let l_res = resolve_inputs(
            &config,
            &wt,
            &left_plan.key(),
            &wt.path,
            &ResolveOptions::default(),
            None,
            Some(&mut l_trace),
        )
        .unwrap();
        let mut r_trace = EnvironmentTrace::default();
        let r_res = resolve_inputs(
            &config,
            &wt,
            &right_plan.key(),
            &wt.path,
            &ResolveOptions::default(),
            None,
            Some(&mut r_trace),
        )
        .unwrap();

        let diff = compare_resolutions(
            &DiffSide {
                plan: &left_plan,
                resolved: &l_res,
                trace: &l_trace,
            },
            &DiffSide {
                plan: &right_plan,
                resolved: &r_res,
                trace: &r_trace,
            },
            &config,
            Some("api"),
            false,
            true,
        )
        .unwrap();

        assert_eq!(diff.services.len(), 1);
        let api = &diff.services["api"];
        assert_eq!(api.status, "changed");
        let changed_keys: Vec<&str> = api.env.changed.iter().map(|c| c.key.as_str()).collect();
        assert_eq!(changed_keys, vec!["DB_PORT", "REGION"]);
        assert!(api.exports.changed.contains_key("urls"));

        // PROFILE and TLS_VERIFY stand out right under the shared .env.staging provenance group!
        let file_unchanged = &api.env.unchanged_by_source["envFile: backend/.env.staging"];
        let unchanged_keys: Vec<&str> = file_unchanged.iter().map(|e| e.key.as_str()).collect();
        assert!(unchanged_keys.contains(&"PROFILE"), "{unchanged_keys:?}");
        assert!(unchanged_keys.contains(&"TLS_VERIFY"), "{unchanged_keys:?}");
        assert!(unchanged_keys.contains(&"API_SECRET"), "{unchanged_keys:?}");

        // Secret canary never leaks anywhere in serialized diff.
        let json = serde_json::to_string(&diff).unwrap();
        assert!(!json.contains("top-secret-canary"), "{json}");
        assert!(json.contains("***REDACTED***"), "{json}");
    }

    #[test]
    fn diff_detects_differing_secrets_before_redaction_without_leaking() {
        let dir = TempDir::new().unwrap();
        fs::write(
            dir.path().join(".env.left"),
            "SAME_SECRET=shared-canary\nDIFF_SECRET=left-canary-111\n",
        )
        .unwrap();
        fs::write(
            dir.path().join(".env.right"),
            "SAME_SECRET=shared-canary\nDIFF_SECRET=right-canary-222\n",
        )
        .unwrap();
        let config: RuntreeConfig = serde_yaml_ng::from_str(
            r#"
version: 1
project: secret-diff
routing: { mode: direct, host: 127.0.0.1 }
services:
  api:
    environments:
      left:
        command: ./serve
        envFiles: [{ path: .env.left, secret: true }]
        exports:
          token: "{{ env.DIFF_SECRET }}"
          sharedToken: "{{ env.SAME_SECRET }}"
      right:
        command: ./serve
        envFiles: [{ path: .env.right, secret: true }]
        exports:
          token: "{{ env.DIFF_SECRET }}"
          sharedToken: "{{ env.SAME_SECRET }}"
"#,
        )
        .unwrap();
        config.validate().unwrap();
        let wt = WorktreeInfo {
            path: dir.path().to_string_lossy().to_string(),
            head: "deadbeef".into(),
            branch: Some("main".into()),
            slug: "main".into(),
            is_main: true,
            is_detached: false,
            is_locked: false,
            is_prunable: false,
            origin: AgentOrigin::Main,
        };
        let cat = catalog(&config);
        let left_plan = cat
            .compose(&Request::explicit(["api=left"]).unwrap())
            .unwrap();
        let right_plan = cat
            .compose(&Request::explicit(["api=right"]).unwrap())
            .unwrap();
        let mut l_trace = EnvironmentTrace::default();
        let l_res = resolve_inputs(
            &config,
            &wt,
            &left_plan.key(),
            &wt.path,
            &ResolveOptions::default(),
            None,
            Some(&mut l_trace),
        )
        .unwrap();
        let mut r_trace = EnvironmentTrace::default();
        let r_res = resolve_inputs(
            &config,
            &wt,
            &right_plan.key(),
            &wt.path,
            &ResolveOptions::default(),
            None,
            Some(&mut r_trace),
        )
        .unwrap();

        let diff = compare_resolutions(
            &DiffSide {
                plan: &left_plan,
                resolved: &l_res,
                trace: &l_trace,
            },
            &DiffSide {
                plan: &right_plan,
                resolved: &r_res,
                trace: &r_trace,
            },
            &config,
            Some("api"),
            false,
            true,
        )
        .unwrap();

        let api = &diff.services["api"];
        assert_eq!(api.status, "changed");

        // DIFF_SECRET lands in changed with both values redacted and redacted_difference: true.
        assert_eq!(api.env.changed.len(), 1, "{:?}", api.env.changed);
        let ch = &api.env.changed[0];
        assert_eq!(ch.key, "DIFF_SECRET");
        assert_eq!(ch.left_value, "***REDACTED***");
        assert_eq!(ch.right_value, "***REDACTED***");
        assert!(ch.redacted_difference);

        // SAME_SECRET stays in unchanged_by_source with ***REDACTED***.
        let all_unchanged: Vec<&UnchangedEnvEntry> = api
            .env
            .unchanged_by_source
            .values()
            .flat_map(|v| v.iter())
            .collect();
        let same = all_unchanged
            .iter()
            .find(|e| e.key == "SAME_SECRET")
            .expect("SAME_SECRET must remain in unchanged_by_source");
        assert_eq!(same.value.as_deref(), Some("***REDACTED***"));
        assert!(
            !all_unchanged.iter().any(|e| e.key == "DIFF_SECRET"),
            "DIFF_SECRET must not appear as unchanged"
        );

        // Secret exports also distinguish differing vs. equal secrets.
        assert!(api.exports.changed.contains_key("token"));
        assert_eq!(api.exports.changed["token"].left, "***REDACTED***");
        assert_eq!(api.exports.changed["token"].right, "***REDACTED***");
        assert!(api.exports.unchanged_keys.contains(&"sharedToken".into()));

        // Zero raw secret canaries leak anywhere in serialized JSON.
        let json = serde_json::to_string(&diff).unwrap();
        for canary in ["shared-canary", "left-canary-111", "right-canary-222"] {
            assert!(!json.contains(canary), "leaked canary {canary} in {json}");
        }
        assert!(json.contains("\"redactedDifference\":true"), "{json}");
    }

    #[test]
    fn diff_scrubs_symmetrically_redacts_export_credentials_and_compares_raw_commands() {
        let dir = TempDir::new().unwrap();
        fs::write(
            dir.path().join(".env.left"),
            "API_SECRET=secret-tok-1\nMSG=hello-secret-tok-1234\n",
        )
        .unwrap();
        fs::write(
            dir.path().join(".env.right"),
            "API_SECRET=secret-tok-1234\nMSG=hello-secret-tok-1234\n",
        )
        .unwrap();
        let config: RuntreeConfig = serde_yaml_ng::from_str(
            r#"
version: 1
project: sym-diff
routing: { mode: direct, host: 127.0.0.1 }
services:
  api:
    environments:
      left:
        command: "./serve --token {{ env.API_SECRET }}"
        envFiles: [{ path: .env.left, secret: true }]
        secrets: [dsn]
        exports:
          dsn: "postgres://u:inline-pass-left@db.local/app"
      right:
        command: "./serve --token {{ env.API_SECRET }}"
        envFiles: [{ path: .env.right, secret: true }]
        secrets: [dsn]
        exports:
          dsn: "postgres://u:inline-pass-right@db.local/app"
"#,
        )
        .unwrap();
        config.validate().unwrap();
        let wt = WorktreeInfo {
            path: dir.path().to_string_lossy().to_string(),
            head: "deadbeef".into(),
            branch: Some("main".into()),
            slug: "main".into(),
            is_main: true,
            is_detached: false,
            is_locked: false,
            is_prunable: false,
            origin: AgentOrigin::Main,
        };
        let cat = catalog(&config);
        let lp = cat
            .compose(&Request::explicit(["api=left"]).unwrap())
            .unwrap();
        let rp = cat
            .compose(&Request::explicit(["api=right"]).unwrap())
            .unwrap();
        let mut lt = EnvironmentTrace::default();
        let lr = resolve_inputs(
            &config,
            &wt,
            &lp.key(),
            &wt.path,
            &ResolveOptions::default(),
            None,
            Some(&mut lt),
        )
        .unwrap();
        let mut rt = EnvironmentTrace::default();
        let rr = resolve_inputs(
            &config,
            &wt,
            &rp.key(),
            &wt.path,
            &ResolveOptions::default(),
            None,
            Some(&mut rt),
        )
        .unwrap();

        let diff = compare_resolutions(
            &DiffSide {
                plan: &lp,
                resolved: &lr,
                trace: &lt,
            },
            &DiffSide {
                plan: &rp,
                resolved: &rr,
                trace: &rt,
            },
            &config,
            Some("api"),
            false,
            true,
        )
        .unwrap();
        let api = &diff.services["api"];
        // Command raw tokens differ -> flagged as changed even though scrubbed strings match.
        let cmd = api
            .command
            .as_ref()
            .expect("differing command secret must be flagged");
        assert_eq!(cmd.left, cmd.right);
        assert!(cmd.left.contains("***REDACTED***"));
        // MSG is identical on both sides -> must NOT appear in changed due to asymmetric scrubbing.
        assert!(
            !api.env.changed.iter().any(|c| c.key == "MSG"),
            "identical MSG must stay unchanged: {:?}",
            api.env.changed
        );
        // Inline credentials in exports must be scrubbed and flagged as changed.
        assert!(api.exports.changed.contains_key("dsn"));
        let json = serde_json::to_string(&diff).unwrap();
        for canary in ["secret-tok-1234", "inline-pass-left", "inline-pass-right"] {
            assert!(!json.contains(canary), "leaked `{canary}` in {json}");
        }
    }
}
