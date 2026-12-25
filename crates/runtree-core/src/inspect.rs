//! Pure, offline whole-configuration structural inspection (`runtree inspect --design`).
//! Computes strictly objective graph, coverage, protection, and sharing facts without
//! running commands, probing processes, or introducing application-specific heuristics.
use crate::composition::{Catalog, Composition, Request, ServicePlan, catalog, selection_key};
use runtree_protocol::{
    EnvironmentConfig, RuntreeConfig, Selections, ServiceRouteConfig, ServiceScope,
};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

const EXHAUSTIVE_PRODUCT_LIMIT: usize = 16_384;
const MAX_SEARCH_STEPS: usize = 50_000;
const PER_SEED_STEP_LIMIT: usize = 2_000;
const MAX_REPRESENTATIVES: usize = 24;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DesignInspection {
    pub project: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub contexts: BTreeMap<String, ContextDesign>,
    pub services: BTreeMap<String, ServiceDesign>,
    pub sharing: SharingDesign,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deferred_issues: Vec<DeferredIssue>,
    pub coverage: CoverageSummary,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub observations: Vec<DesignObservation>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextDesign {
    pub records: BTreeMap<String, ContextRecordDesign>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unbound_siblings: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub readers: Vec<String>,
    /// Environments that read this context without binding any record of it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub consumers_only: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unbound_records: Vec<String>,
    pub unused: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextRecordDesign {
    pub confirm: bool,
    pub bound_by: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub protected_binders: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unprotected_binders: Vec<String>,
    pub mixed_protection: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub values_keys: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceDesign {
    pub environments: BTreeMap<String, EnvironmentDesign>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvironmentDesign {
    pub kind: &'static str,
    pub ownership: &'static str,
    pub scope: ServiceScope,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reuse_external_declared: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub binds: BTreeMap<String, Option<String>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waits_for: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requires: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reads_from: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub optional_reads: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reads_contexts: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub task_requires: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub direct_requirements: BTreeMap<String, Vec<String>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub always_requires: Vec<String>,
    pub standalone_capable: bool,
    pub reachable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unreachable_reason: Option<String>,
    pub protected: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub protection_sources: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub transitively_protected: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SharingDesign {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub worktree_scoped: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub repository_scoped: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub external_reuse_declared: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shared_identity_hazards: Vec<SharedIdentityHazard>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fixed_port_collisions: Vec<PortCollision>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedIdentityHazard {
    pub pair: String,
    pub scope: ServiceScope,
    pub fields: Vec<String>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PortCollision {
    pub port: u16,
    pub pairs: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeferredIssue {
    pub code: String,
    pub subject: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CoverageSummary {
    pub service_count: usize,
    pub environment_count: usize,
    pub preset_count: usize,
    pub exhaustive: bool,
    pub bounded: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search_space: Option<u64>,
    pub search_steps: usize,
    pub valid_compositions: usize,
    pub protected_compositions: usize,
    pub process_running_compositions: usize,
    pub process_free_compositions: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unreachable_environments: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub representative_compositions: Vec<RepresentativeComposition>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unattached_tasks: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RepresentativeComposition {
    pub selections: Selections,
    pub command: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub protected: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub contexts: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DesignObservation {
    pub kind: &'static str,
    pub subject: String,
    pub message: String,
}

fn env_kind(env: &EnvironmentConfig) -> &'static str {
    if env.url.is_some() {
        "remote"
    } else if env.command.trim().is_empty() {
        "configuration"
    } else {
        "managed"
    }
}

fn fixed_declared_ports_for_env(env: &EnvironmentConfig) -> Vec<(String, u16)> {
    let mut ports = Vec::new();
    if let Some(ServiceRouteConfig::Detailed(route)) = &env.route
        && let Some(p) = route.app_port
    {
        ports.push(("route.appPort".to_string(), p));
    }
    if let Some(named) = &env.ports {
        for (name, spec) in named.normalized_entries() {
            if let Some(p) = spec {
                ports.push((format!("ports.{name}"), p));
            }
        }
    }
    ports
}

fn fixed_ports_for_env(env: &EnvironmentConfig) -> BTreeSet<u16> {
    let mut ports: BTreeSet<u16> = fixed_declared_ports_for_env(env)
        .into_iter()
        .map(|(_, p)| p)
        .collect();
    if let Some(detect) = &env.detect
        && let Some(p) = detect.port
    {
        ports.insert(p);
    }
    ports
}

struct SharedLaunchVariance {
    fields: Vec<String>,
    context_or_peer: bool,
    worktree: bool,
    run_id: bool,
}

fn shared_launch_variance(
    svc_id: &str,
    scope: ServiceScope,
    plan: &ServicePlan,
    prefix: &str,
) -> SharedLaunchVariance {
    let launch_prefixes = [
        format!("{prefix}.command"),
        format!("{prefix}.envFiles"),
        format!("{prefix}.env."),
        format!("{prefix}.envJson."),
        format!("{prefix}.envJsonPatch."),
        format!("{prefix}.splits["),
    ];
    let matches_launch = |path: &str| {
        launch_prefixes
            .iter()
            .any(|p| path == p.trim_end_matches('.') || path.starts_with(p))
    };
    let mut fields = BTreeSet::new();
    let mut context_or_peer = false;
    let mut worktree = false;
    let mut run_id = false;

    for paths in plan.all_context_reads().values() {
        for path in paths {
            if matches_launch(path) {
                fields.insert(path.clone());
                context_or_peer = true;
            }
        }
    }
    for (peer, req) in &plan.requirements {
        if peer == svc_id {
            continue;
        }
        for path in &req.reads_from {
            if matches_launch(path) {
                fields.insert(path.clone());
                context_or_peer = true;
            }
        }
    }
    for (peer, paths) in plan.optional_read_sites() {
        if peer == svc_id {
            continue;
        }
        for path in paths {
            if matches_launch(path) {
                fields.insert(path.clone());
                context_or_peer = true;
            }
        }
    }
    if scope == ServiceScope::Repository {
        for path in plan.worktree_read_sites() {
            if matches_launch(path) {
                fields.insert(path.clone());
                worktree = true;
            }
        }
    }
    if scope != ServiceScope::Run {
        for path in plan.run_id_read_sites() {
            if matches_launch(path) {
                fields.insert(path.clone());
                run_id = true;
            }
        }
    }
    SharedLaunchVariance {
        fields: fields.into_iter().collect(),
        context_or_peer,
        worktree,
        run_id,
    }
}

fn environment_sharing_observations(
    svc_id: &str,
    env_name: &str,
    env_cfg: &EnvironmentConfig,
    plan: &ServicePlan,
) -> (Vec<DesignObservation>, Option<SharedIdentityHazard>) {
    if env_kind(env_cfg) != "managed" {
        return (Vec::new(), None);
    }
    let pair = format!("{svc_id}={env_name}");
    let mut observations = Vec::new();
    let mut hazard = None;

    if matches!(env_cfg.scope, ServiceScope::Run | ServiceScope::Worktree) {
        let declared_fixed = fixed_declared_ports_for_env(env_cfg);
        if !declared_fixed.is_empty() {
            let scope_str = format!("{:?}", env_cfg.scope).to_lowercase();
            let has_route_port = declared_fixed
                .iter()
                .any(|(source, _)| source == "route.appPort");
            let has_named_port = declared_fixed
                .iter()
                .any(|(source, _)| source.starts_with("ports."));
            let port_desc = declared_fixed
                .iter()
                .map(|(source, port)| format!("{source}={port}"))
                .collect::<Vec<_>>()
                .join(", ");
            let guidance = match (has_route_port, has_named_port) {
                (true, true) => {
                    "Omit `route.appPort` and use dynamic `auto` entries in `ports`, or set `scope: repository` if the service is shared."
                }
                (true, false) => {
                    "Omit `route.appPort` to allocate a dynamic port per run, or set `scope: repository` if the service is shared."
                }
                (false, true) => {
                    "Use dynamic `auto` entries in `ports` (e.g. `ports: [name]`), or set `scope: repository` if the service is shared."
                }
                (false, false) => unreachable!(),
            };
            observations.push(DesignObservation {
                kind: "fixedPortWorktreeHazard",
                subject: pair.clone(),
                message: format!(
                    "`{pair}` is {scope_str}-scoped and declares fixed port(s) ({port_desc}); concurrent linked worktrees will fail with PORT_IN_USE. {guidance}"
                ),
            });
        }
    }

    if env_cfg.scope != ServiceScope::Run {
        let prefix = format!("services.{svc_id}.environments.{env_name}");
        let variance = shared_launch_variance(svc_id, env_cfg.scope, plan, &prefix);
        if !variance.fields.is_empty() {
            let scope_str = format!("{:?}", env_cfg.scope).to_lowercase();
            let mut causes = Vec::new();
            if variance.worktree {
                causes.push("worktree.* templates");
            }
            if variance.run_id {
                causes.push("run.* templates");
            }
            if variance.context_or_peer {
                causes.push("context or peer selection");
            }
            let guidance = if variance.worktree && !variance.run_id {
                " Switch to `scope: worktree` or remove worktree-varying templates from repository-shared launch inputs."
            } else if variance.run_id {
                " Switch to `scope: run` or remove `run.id` / `run.dir` from shared launch inputs."
            } else {
                ""
            };
            let msg = format!(
                "`{pair}` is {scope_str}-scoped, but its launch inputs vary by {} ({}); concurrent runs with different values will conflict with SERVICE_CONFIG_CHANGED.{guidance}",
                causes.join(" and "),
                variance.fields.join(", ")
            );
            observations.push(DesignObservation {
                kind: "sharedIdentityHazard",
                subject: pair.clone(),
                message: msg.clone(),
            });
            hazard = Some(SharedIdentityHazard {
                pair,
                scope: env_cfg.scope,
                fields: variance.fields,
                message: msg,
            });
        }
    }

    (observations, hazard)
}

/// Computes `fixedPortWorktreeHazard` and `sharedIdentityHazard` advisories for a specific
/// resolved selection without running a full exhaustive composition search.
pub fn selection_sharing_hazards(
    config: &RuntreeConfig,
    selections: &Selections,
) -> Vec<DesignObservation> {
    let cat = catalog(config);
    let mut observations = Vec::new();
    for (svc_id, env_name) in selections {
        let Some(env_cfg) = config
            .services
            .get(svc_id)
            .and_then(|s| s.environments.get(env_name))
        else {
            continue;
        };
        let plan = cat.service_plan(svc_id, env_name, env_cfg);
        let (env_obs, _) = environment_sharing_observations(svc_id, env_name, env_cfg, &plan);
        observations.extend(env_obs);
    }
    observations
}

struct SearchOutcome {
    exhaustive: bool,
    steps: usize,
    valid_compositions: Vec<Composition>,
}

fn total_search_space(config: &RuntreeConfig) -> Option<u64> {
    let mut total: u64 = 1;
    for svc in config.services.values() {
        total = total.checked_mul((svc.environments.len() as u64).checked_add(1)?)?;
    }
    Some(total.saturating_sub(1))
}

fn cartesian_product_within_limit(config: &RuntreeConfig) -> Option<usize> {
    let mut total: usize = 1;
    for svc in config.services.values() {
        total = total.checked_mul(svc.environments.len() + 1)?;
        if total > EXHAUSTIVE_PRODUCT_LIMIT {
            return None;
        }
    }
    Some(total)
}

fn search_exhaustive(cat: &Catalog<'_>, config: &RuntreeConfig) -> SearchOutcome {
    let service_ids: Vec<&String> = config.services.keys().collect();
    let mut current = Selections::new();
    let mut valid = Vec::new();
    let mut steps = 0usize;
    let mut hit_limit = false;

    #[allow(clippy::too_many_arguments)]
    fn dfs(
        idx: usize,
        service_ids: &[&String],
        config: &RuntreeConfig,
        cat: &Catalog<'_>,
        current: &mut Selections,
        valid: &mut Vec<Composition>,
        steps: &mut usize,
        hit_limit: &mut bool,
    ) {
        if *hit_limit {
            return;
        }
        if idx == service_ids.len() {
            if current.is_empty() {
                return;
            }
            *steps += 1;
            if *steps > MAX_SEARCH_STEPS {
                *hit_limit = true;
                return;
            }
            if let Ok(plan) = cat.compose(&Request::Explicit(current.clone())) {
                valid.push(plan);
            }
            return;
        }
        let svc_id = service_ids[idx];
        // Branch 1: leave service unselected
        dfs(
            idx + 1,
            service_ids,
            config,
            cat,
            current,
            valid,
            steps,
            hit_limit,
        );
        // Branch 2: select each compatible environment
        for env_name in config.services[svc_id].environments.keys() {
            current.insert(svc_id.clone(), env_name.clone());
            *steps += 1;
            if *steps > MAX_SEARCH_STEPS {
                *hit_limit = true;
                current.remove(svc_id);
                return;
            }
            if cat.compatibility_conflicts(current).is_empty() {
                dfs(
                    idx + 1,
                    service_ids,
                    config,
                    cat,
                    current,
                    valid,
                    steps,
                    hit_limit,
                );
            }
            current.remove(svc_id);
            if *hit_limit {
                return;
            }
        }
    }

    dfs(
        0,
        &service_ids,
        config,
        cat,
        &mut current,
        &mut valid,
        &mut steps,
        &mut hit_limit,
    );
    SearchOutcome {
        exhaustive: !hit_limit,
        steps,
        valid_compositions: valid,
    }
}

/// Requirement-driven bounded backtracking for large config spaces.
/// Expands from each `(svc=env)` seed by closing missing services and missing contexts.
fn search_seeded(
    cat: &Catalog<'_>,
    config: &RuntreeConfig,
    plans: &BTreeMap<(String, String), ServicePlan>,
) -> SearchOutcome {
    let mut seen_keys = BTreeSet::new();
    let mut valid = Vec::new();
    let mut total_steps = 0usize;

    #[allow(clippy::too_many_arguments)]
    fn expand(
        cat: &Catalog<'_>,
        config: &RuntreeConfig,
        plans: &BTreeMap<(String, String), ServicePlan>,
        current: &mut Selections,
        seen_keys: &mut BTreeSet<String>,
        valid: &mut Vec<Composition>,
        seed_steps: &mut usize,
        total_steps: &mut usize,
        found_for_seed: &mut bool,
    ) {
        if *found_for_seed || *seed_steps >= PER_SEED_STEP_LIMIT || *total_steps >= MAX_SEARCH_STEPS
        {
            return;
        }
        *seed_steps += 1;
        *total_steps += 1;

        // 1. Close direct missing service requirements (including active fallback reads)
        let mut missing_svc: Option<String> = None;
        for (svc, env) in current.iter() {
            if let Some(plan) = plans.get(&(svc.clone(), env.clone())) {
                for dep in plan.active_requirements(current).keys() {
                    if !current.contains_key(dep) {
                        missing_svc = Some(dep.clone());
                        break;
                    }
                }
            }
            if missing_svc.is_some() {
                break;
            }
        }
        if let Some(dep) = missing_svc {
            if let Some(svc_cfg) = config.services.get(&dep) {
                for env_name in svc_cfg.environments.keys() {
                    current.insert(dep.clone(), env_name.clone());
                    if cat.compatibility_conflicts(current).is_empty() {
                        expand(
                            cat,
                            config,
                            plans,
                            current,
                            seen_keys,
                            valid,
                            seed_steps,
                            total_steps,
                            found_for_seed,
                        );
                    }
                    current.remove(&dep);
                    if *found_for_seed {
                        return;
                    }
                }
            }
            return;
        }

        // 2. Close missing context bindings (services + applicable top-level verify checks)
        let bindings = cat.bindings(current);
        let mut missing_ctx: Option<String> = None;
        for (svc, env) in current.iter() {
            if let Some(plan) = plans.get(&(svc.clone(), env.clone())) {
                for reference in plan.active_context_reads(current).keys() {
                    if let Some(ctx_id) = reference.split('.').nth(1)
                        && !bindings.contains_key(ctx_id)
                    {
                        missing_ctx = Some(ctx_id.to_owned());
                        break;
                    }
                }
            }
            if missing_ctx.is_some() {
                break;
            }
        }
        if missing_ctx.is_none() && !config.contexts.is_empty() {
            for (chk_id, chk) in &config.verify {
                let vplan = crate::composition::check_plan_for_selection(
                    chk,
                    &format!("verify.{chk_id}"),
                    current,
                );
                if vplan
                    .requirements
                    .keys()
                    .all(|dep| current.contains_key(dep))
                {
                    for reference in vplan.context_reads.keys() {
                        if let Some(ctx_id) = reference.split('.').nth(1)
                            && !bindings.contains_key(ctx_id)
                        {
                            missing_ctx = Some(ctx_id.to_owned());
                            break;
                        }
                    }
                }
                if missing_ctx.is_some() {
                    break;
                }
            }
        }
        if let Some(ctx_id) = missing_ctx {
            for (svc_id, svc_cfg) in &config.services {
                if current.contains_key(svc_id) {
                    continue;
                }
                for (env_name, env_cfg) in &svc_cfg.environments {
                    if env_cfg.bind.get(&ctx_id).and_then(Option::as_ref).is_none() {
                        continue;
                    }
                    current.insert(svc_id.clone(), env_name.clone());
                    if cat.compatibility_conflicts(current).is_empty() {
                        expand(
                            cat,
                            config,
                            plans,
                            current,
                            seen_keys,
                            valid,
                            seed_steps,
                            total_steps,
                            found_for_seed,
                        );
                    }
                    current.remove(svc_id);
                    if *found_for_seed {
                        return;
                    }
                }
            }
            return;
        }

        // 3. Validate complete selection
        if let Ok(plan) = cat.compose(&Request::Explicit(current.clone())) {
            let key = plan.key();
            if seen_keys.insert(key) {
                valid.push(plan);
            }
            *found_for_seed = true;
        }
    }

    for (svc_id, svc_cfg) in &config.services {
        for env_name in svc_cfg.environments.keys() {
            if total_steps >= MAX_SEARCH_STEPS {
                break;
            }
            let mut current = Selections::new();
            current.insert(svc_id.clone(), env_name.clone());
            let mut seed_steps = 0;
            let mut found = false;
            expand(
                cat,
                config,
                plans,
                &mut current,
                &mut seen_keys,
                &mut valid,
                &mut seed_steps,
                &mut total_steps,
                &mut found,
            );
        }
    }

    SearchOutcome {
        exhaustive: false,
        steps: total_steps,
        valid_compositions: valid,
    }
}

/// Greedily pick a compact set of valid compositions covering every reachable `(svc=env)`.
fn select_representatives(valid: &[Composition]) -> Vec<RepresentativeComposition> {
    let mut uncovered: BTreeSet<(String, String)> = valid
        .iter()
        .flat_map(|c| c.selections.iter().map(|(s, e)| (s.clone(), e.clone())))
        .collect();
    let mut chosen = Vec::new();
    let mut used_indices = BTreeSet::new();

    while !uncovered.is_empty() && chosen.len() < MAX_REPRESENTATIVES {
        // Pick the composition covering the most uncovered pairs; tie-break by fewest services,
        // unprotected first, then lexicographical key.
        let best = valid
            .iter()
            .enumerate()
            .filter(|(i, _)| !used_indices.contains(i))
            .map(|(i, c)| {
                let gain = c
                    .selections
                    .iter()
                    .filter(|(s, e)| uncovered.contains(&((*s).clone(), (*e).clone())))
                    .count();
                (i, c, gain)
            })
            .filter(|(_, _, gain)| *gain > 0)
            .max_by(|(_, a, ga), (_, b, gb)| {
                ga.cmp(gb)
                    .then_with(|| b.selections.len().cmp(&a.selections.len()))
                    .then_with(|| b.protected.is_empty().cmp(&a.protected.is_empty()))
                    .then_with(|| b.key().cmp(&a.key()))
            });
        let Some((idx, comp, _)) = best else {
            break;
        };
        used_indices.insert(idx);
        for (s, e) in &comp.selections {
            uncovered.remove(&(s.clone(), e.clone()));
        }
        chosen.push(RepresentativeComposition {
            selections: comp.selections.clone(),
            command: format!(
                "runtree start {}",
                selection_key(&comp.selections).replace(',', " ")
            ),
            protected: comp.protected.clone(),
            contexts: comp
                .contexts
                .iter()
                .map(|(k, b)| (k.clone(), b.name.clone()))
                .collect(),
        });
    }
    chosen
}

pub fn inspect_design(config: &RuntreeConfig) -> DesignInspection {
    let cat = catalog(config);
    let mut plans: BTreeMap<(String, String), ServicePlan> = BTreeMap::new();
    let mut attached_tasks: BTreeSet<String> = BTreeSet::new();

    for (svc_id, svc_cfg) in &config.services {
        for (env_name, env_cfg) in &svc_cfg.environments {
            plans.insert(
                (svc_id.clone(), env_name.clone()),
                cat.service_plan(svc_id, env_name, env_cfg),
            );
            for task_id in env_cfg
                .prepare
                .iter()
                .chain(&env_cfg.before_start)
                .chain(&env_cfg.after_ready)
                .chain(&env_cfg.before_stop)
                .chain(&env_cfg.after_stop)
            {
                attached_tasks.insert(task_id.clone());
            }
        }
    }

    // 1. Run bounded search for reachability, coverage, and invariants
    let mut search = if cartesian_product_within_limit(config).is_some() {
        search_exhaustive(&cat, config)
    } else {
        search_seeded(&cat, config, &plans)
    };

    // Index valid compositions by `(svc, env)`
    let mut compositions_for: BTreeMap<(String, String), Vec<usize>> = BTreeMap::new();
    for (idx, comp) in search.valid_compositions.iter().enumerate() {
        for (svc, env) in &comp.selections {
            compositions_for
                .entry((svc.clone(), env.clone()))
                .or_default()
                .push(idx);
        }
    }

    // 2. Context design & protection symmetry
    let mut contexts_design = BTreeMap::new();
    let mut observations = Vec::new();
    for (ctx_id, records) in &config.contexts {
        let mut record_designs = BTreeMap::new();
        let mut unbound_siblings = BTreeSet::new();
        let mut readers = BTreeSet::new();
        let mut consumers_only = BTreeSet::new();
        let mut unbound_records = Vec::new();

        for (svc_id, svc_cfg) in &config.services {
            for (env_name, env_cfg) in &svc_cfg.environments {
                let pair = format!("{svc_id}={env_name}");
                let binds_record = env_cfg
                    .bind
                    .get(ctx_id)
                    .and_then(Option::as_deref)
                    .is_some();
                if let Some(None) = env_cfg.bind.get(ctx_id) {
                    unbound_siblings.insert(pair.clone());
                }
                if let Some(plan) = plans.get(&(svc_id.clone(), env_name.clone()))
                    && plan
                        .all_context_reads()
                        .keys()
                        .any(|r| r.split('.').nth(1) == Some(ctx_id.as_str()))
                {
                    if !binds_record {
                        consumers_only.insert(pair.clone());
                    }
                    readers.insert(pair);
                }
            }
        }

        for (rec_name, rec) in records {
            let mut bound_by = Vec::new();
            let mut protected_binders = Vec::new();
            let mut unprotected_binders = Vec::new();
            for (svc_id, svc_cfg) in &config.services {
                for (env_name, env_cfg) in &svc_cfg.environments {
                    if env_cfg.bind.get(ctx_id).and_then(Option::as_deref)
                        == Some(rec_name.as_str())
                    {
                        let pair = format!("{svc_id}={env_name}");
                        if cat.protected(env_cfg) {
                            protected_binders.push(pair.clone());
                        } else {
                            unprotected_binders.push(pair.clone());
                        }
                        bound_by.push(pair);
                    }
                }
            }
            let mixed_protection = !protected_binders.is_empty() && !unprotected_binders.is_empty();
            if bound_by.is_empty() {
                unbound_records.push(rec_name.clone());
                observations.push(DesignObservation {
                    kind: "unboundContextRecord",
                    subject: format!("contexts.{ctx_id}.{rec_name}"),
                    message: format!(
                        "Context record `{ctx_id}={rec_name}` is declared but not bound by any environment."
                    ),
                });
            } else if mixed_protection {
                observations.push(DesignObservation {
                    kind: "mixedProtection",
                    subject: format!("contexts.{ctx_id}.{rec_name}"),
                    message: format!(
                        "For `{ctx_id}={rec_name}`, [{}] require confirmation. [{}] have no direct confirmation requirement.",
                        protected_binders.join(", "),
                        unprotected_binders.join(", "),
                    ),
                });
            }
            record_designs.insert(
                rec_name.clone(),
                ContextRecordDesign {
                    confirm: rec.confirm,
                    bound_by,
                    protected_binders,
                    unprotected_binders,
                    mixed_protection,
                    values_keys: rec.values.keys().cloned().collect(),
                },
            );
        }

        let all_unbound = record_designs.values().all(|r| r.bound_by.is_empty());
        let unused = all_unbound && readers.is_empty();
        if unused {
            observations.push(DesignObservation {
                kind: "unusedContext",
                subject: format!("contexts.{ctx_id}"),
                message: format!("Context `{ctx_id}` is neither bound nor read by any service."),
            });
        }

        contexts_design.insert(
            ctx_id.clone(),
            ContextDesign {
                records: record_designs,
                unbound_siblings: unbound_siblings.into_iter().collect(),
                readers: readers.into_iter().collect(),
                consumers_only: consumers_only.into_iter().collect(),
                unbound_records,
                unused,
            },
        );
    }

    // 3. Deferred issues sweep (errors that load_config defers until selection time)
    let mut deferred_issues = Vec::new();
    for (svc_id, svc_cfg) in &config.services {
        for (env_name, env_cfg) in &svc_cfg.environments {
            let pair = format!("{svc_id}={env_name}");
            // 3a. prepare tasks referencing runtime templates
            for task_id in &env_cfg.prepare {
                if let Some(task) = config.tasks.get(task_id)
                    && crate::composition::task_uses_runtime_template(task)
                {
                    deferred_issues.push(DeferredIssue {
                        code: "INVALID_PREPARATION".into(),
                        subject: pair.clone(),
                        message: format!(
                            "Prepare task `{task_id}` attached to `{pair}` references runtime service/endpoint values unavailable before resolution."
                        ),
                    });
                }
            }
            // 3b. Verify check ID collisions with top-level verify
            for check_name in env_cfg.verify.keys() {
                let full_id = format!("{svc_id}.{check_name}");
                if config.verify.contains_key(&full_id) {
                    deferred_issues.push(DeferredIssue {
                        code: "DUPLICATE_VERIFY_CHECK".into(),
                        subject: pair.clone(),
                        message: format!(
                            "Environment check `{full_id}` collides with top-level `verify.{full_id}`."
                        ),
                    });
                }
            }
            // 3c. Implicit export incompatibilities with otherwise compatible peers
            if let Some(plan) = plans.get(&(svc_id.clone(), env_name.clone())) {
                for ((dep, prop), field) in plan
                    .export_reads()
                    .iter()
                    .chain(plan.optional_export_reads().iter())
                {
                    if dep == svc_id {
                        continue;
                    }
                    if let Some(dep_cfg) = config.services.get(dep) {
                        let mut missing_on = Vec::new();
                        for (dep_env_name, dep_env_cfg) in &dep_cfg.environments {
                            let mut trial = Selections::new();
                            trial.insert(svc_id.clone(), env_name.clone());
                            trial.insert(dep.clone(), dep_env_name.clone());
                            if cat.compatibility_conflicts(&trial).is_empty()
                                && !crate::composition::may_export(dep_env_cfg, prop)
                            {
                                missing_on.push(format!("{dep}={dep_env_name}"));
                            }
                        }
                        if !missing_on.is_empty() {
                            deferred_issues.push(DeferredIssue {
                                code: "IMPLICIT_EXPORT_INCOMPATIBILITY".into(),
                                subject: pair.clone(),
                                message: format!(
                                    "{field} reads `services.{dep}.exports.{prop}`, which is absent from compatible peer(s): {}.",
                                    missing_on.join(", ")
                                ),
                            });
                        }
                    }
                }
            }
        }
    }

    // 4. Sharing, fixed-port collisions, and per-service design
    let mut sharing = SharingDesign::default();
    let mut port_users: BTreeMap<u16, Vec<(String, String)>> = BTreeMap::new();
    let mut services_design = BTreeMap::new();
    let mut unreachable_environments = Vec::new();
    let mut env_count = 0usize;

    for (svc_id, svc_cfg) in &config.services {
        let mut env_designs = BTreeMap::new();
        for (env_name, env_cfg) in &svc_cfg.environments {
            env_count += 1;
            let pair = format!("{svc_id}={env_name}");
            let plan = &plans[&(svc_id.clone(), env_name.clone())];
            let kind = env_kind(env_cfg);

            if kind == "managed" {
                match env_cfg.scope {
                    ServiceScope::Worktree => sharing.worktree_scoped.push(pair.clone()),
                    ServiceScope::Repository => sharing.repository_scoped.push(pair.clone()),
                    ServiceScope::Run => {}
                }
                let (env_obs, hazard) =
                    environment_sharing_observations(svc_id, env_name, env_cfg, plan);
                observations.extend(env_obs);
                if let Some(h) = hazard {
                    sharing.shared_identity_hazards.push(h);
                }
            }
            if env_cfg.detect.is_some() {
                sharing.external_reuse_declared.push(pair.clone());
            }
            for port in fixed_ports_for_env(env_cfg) {
                port_users
                    .entry(port)
                    .or_default()
                    .push((svc_id.clone(), env_name.clone()));
            }

            let standalone_req =
                Request::Explicit(Selections::from([(svc_id.clone(), env_name.clone())]));
            let standalone_res = cat.compose(&standalone_req);
            let standalone_capable = standalone_res.is_ok();
            if let Ok(ref comp) = standalone_res
                && !compositions_for.contains_key(&(svc_id.clone(), env_name.clone()))
            {
                let new_idx = search.valid_compositions.len();
                for (s, e) in &comp.selections {
                    compositions_for
                        .entry((s.clone(), e.clone()))
                        .or_default()
                        .push(new_idx);
                }
                search.valid_compositions.push(comp.clone());
            }

            let matching = compositions_for
                .get(&(svc_id.clone(), env_name.clone()))
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let reachable = !matching.is_empty();
            let unreachable_reason = if reachable {
                None
            } else {
                unreachable_environments.push(pair.clone());
                let reason = match standalone_res {
                    Err(e) => e.message.lines().next().unwrap_or(&e.code).to_string(),
                    Ok(_) => "No valid composition found within search budget".into(),
                };
                observations.push(DesignObservation {
                    kind: "unreachableEnvironment",
                    subject: pair.clone(),
                    message: format!("`{pair}` is not part of any valid composition ({reason})."),
                });
                Some(reason)
            };

            // Compute always_requires: intersection of peer services across all valid
            // compositions when exhaustive; otherwise direct peer requirements (excluding self).
            let always_requires: Vec<String> = if search.exhaustive && !matching.is_empty() {
                let mut iter = matching.iter().map(|&idx| {
                    search.valid_compositions[idx]
                        .selections
                        .keys()
                        .filter(|k| *k != svc_id)
                        .cloned()
                        .collect::<BTreeSet<_>>()
                });
                let first = iter.next().unwrap_or_default();
                iter.fold(first, |acc, set| acc.intersection(&set).cloned().collect())
                    .into_iter()
                    .collect()
            } else {
                plan.requirements
                    .keys()
                    .filter(|k| *k != svc_id)
                    .cloned()
                    .collect()
            };

            let direct_requirements: BTreeMap<String, Vec<String>> = plan
                .requirements
                .iter()
                .filter(|(peer, _)| *peer != svc_id)
                .map(|(peer, rf)| {
                    let paths: Vec<String> = rf
                        .waits_for
                        .iter()
                        .chain(&rf.requires)
                        .chain(&rf.reads_from)
                        .chain(&rf.task_requires)
                        .cloned()
                        .collect();
                    (peer.clone(), paths)
                })
                .collect();

            // Surface non-obvious couplings: distinguish verify-only coupling (which silently
            // changes valid selections if a check is edited/removed) from other implicit links.
            if reachable && !always_requires.is_empty() {
                let verify_prefix = format!("services.{svc_id}.environments.{env_name}.verify.");
                let mut regular_reasons = Vec::new();
                for dep in &always_requires {
                    if plan.waits_for.contains(dep) || plan.requires.contains(dep) {
                        continue;
                    }
                    if let Some(paths) = direct_requirements.get(dep)
                        && !paths.is_empty()
                        && paths.iter().all(|p| p.starts_with(&verify_prefix))
                    {
                        observations.push(DesignObservation {
                            kind: "verifyOnlyCoupling",
                            subject: pair.clone(),
                            message: format!(
                                "Selecting `{pair}` requires `{dep}` exclusively via verify check ({}); editing or removing that check will change valid selections. Declare `requires: [{dep}]` if the selection rule should hold independently of verification.",
                                paths[0]
                            ),
                        });
                    } else if let Some(paths) = direct_requirements.get(dep)
                        && let Some(first) = paths.first()
                    {
                        regular_reasons.push(format!("{dep} (via {first})"));
                    } else {
                        regular_reasons.push(format!("{dep} (indirect)"));
                    }
                }
                if !regular_reasons.is_empty() {
                    observations.push(DesignObservation {
                        kind: "mandatoryCoupling",
                        subject: pair.clone(),
                        message: format!(
                            "Selecting `{pair}` always requires: {}.",
                            regular_reasons.join(", ")
                        ),
                    });
                }
            }

            let protected = cat.protected(env_cfg);
            let protection_sources = cat.protection_sources(env_cfg);
            let transitively_protected = !protected
                && search.exhaustive
                && !matching.is_empty()
                && matching
                    .iter()
                    .all(|&idx| !search.valid_compositions[idx].protected.is_empty());

            let reads_contexts: Vec<String> = plan
                .all_context_reads()
                .keys()
                .filter_map(|r| r.split('.').nth(1).map(str::to_owned))
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();

            env_designs.insert(
                env_name.clone(),
                EnvironmentDesign {
                    kind,
                    ownership: plan.ownership,
                    scope: env_cfg.scope,
                    reuse_external_declared: env_cfg.detect.is_some(),
                    binds: env_cfg.bind.clone(),
                    waits_for: plan.waits_for.iter().cloned().collect(),
                    requires: plan.requires.iter().cloned().collect(),
                    reads_from: plan
                        .reads_from
                        .iter()
                        .filter(|peer| *peer != svc_id)
                        .cloned()
                        .collect(),
                    optional_reads: plan
                        .optional_reads
                        .iter()
                        .filter(|peer| *peer != svc_id)
                        .cloned()
                        .collect(),
                    reads_contexts,
                    task_requires: plan.task_requires.iter().cloned().collect(),
                    direct_requirements,
                    always_requires,
                    standalone_capable,
                    reachable,
                    unreachable_reason,
                    protected,
                    protection_sources,
                    transitively_protected,
                },
            );
        }
        services_design.insert(
            svc_id.clone(),
            ServiceDesign {
                environments: env_designs,
            },
        );
    }

    // 5. Fixed-port collisions among co-selectable environments from distinct services
    for (port, users) in port_users {
        let mut colliding = BTreeSet::new();
        for i in 0..users.len() {
            for j in (i + 1)..users.len() {
                let (s1, e1) = &users[i];
                let (s2, e2) = &users[j];
                if s1 == s2 {
                    continue;
                }
                let mut trial = Selections::new();
                trial.insert(s1.clone(), e1.clone());
                trial.insert(s2.clone(), e2.clone());
                if cat.compatibility_conflicts(&trial).is_empty() {
                    colliding.insert(format!("{s1}={e1}"));
                    colliding.insert(format!("{s2}={e2}"));
                }
            }
        }
        if !colliding.is_empty() {
            let pairs: Vec<String> = colliding.into_iter().collect();
            observations.push(DesignObservation {
                kind: "fixedPortCollision",
                subject: format!("port:{port}"),
                message: format!(
                    "Co-selectable providers share fixed port {port}: {}.",
                    pairs.join(", ")
                ),
            });
            sharing
                .fixed_port_collisions
                .push(PortCollision { port, pairs });
        }
    }

    for issue in &deferred_issues {
        observations.push(DesignObservation {
            kind: "deferredIssue",
            subject: issue.subject.clone(),
            message: format!("[{}] {}", issue.code, issue.message),
        });
    }

    let protected_compositions = search
        .valid_compositions
        .iter()
        .filter(|c| !c.protected.is_empty())
        .count();
    let process_running_compositions = search
        .valid_compositions
        .iter()
        .filter(|c| {
            c.services
                .values()
                .any(|s| !matches!(s.ownership, "remote" | "configuration"))
        })
        .count();
    let process_free_compositions = search
        .valid_compositions
        .len()
        .saturating_sub(process_running_compositions);
    let representative_compositions = select_representatives(&search.valid_compositions);
    let unattached_tasks: Vec<String> = config
        .tasks
        .keys()
        .filter(|id| !attached_tasks.contains(*id))
        .cloned()
        .collect();

    DesignInspection {
        project: config.project.clone(),
        contexts: contexts_design,
        services: services_design,
        sharing,
        deferred_issues,
        coverage: CoverageSummary {
            service_count: config.services.len(),
            environment_count: env_count,
            preset_count: config.presets.len(),
            exhaustive: search.exhaustive,
            bounded: !search.exhaustive,
            search_space: total_search_space(config),
            search_steps: search.steps,
            valid_compositions: search.valid_compositions.len(),
            protected_compositions,
            process_running_compositions,
            process_free_compositions,
            unreachable_environments,
            representative_compositions,
            unattached_tasks,
        },
        observations,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_mixed_protection_shared_identity_hazard_coupling_and_port_collision() {
        let config: RuntreeConfig = serde_yaml_ng::from_str(
            r#"
version: 1
project: inspect-test
contexts:
  tier:
    staging: { values: { host: "staging.example.test" } }
    production: { values: { host: "prod.example.test" } }
    unused_record: { values: { host: "unused.example.test" } }
services:
  web:
    environments:
      local:
        command: ./web
        route: { mode: direct, appPort: 4000 }
        env:
          TIER: "{{ contexts.tier.name }}"
  api:
    environments:
      staging:
        url: "https://staging.example.test"
        bind: { tier: staging }
      production:
        url: "https://prod.example.test"
        bind: { tier: production }
        confirm: true
      local:
        command: ./api
        route: { mode: direct, appPort: 4000 }
        bind: { tier: null }
        env:
          WEB_ORIGIN: "{{ services.web.origin }}"
  db:
    environments:
      staging:
        scope: repository
        command: ./tunnel --env {{ contexts.tier.name }}
        bind: { tier: staging }
      production:
        scope: repository
        command: ./tunnel-prod
        bind: { tier: production }
"#,
        )
        .unwrap();
        config.validate().unwrap();
        let report = inspect_design(&config);

        assert!(report.coverage.exhaustive);
        assert!(report.coverage.valid_compositions > 0);
        // Unbound context record detected
        assert_eq!(report.contexts["tier"].unbound_records, ["unused_record"]);
        // Mixed protection on tier=production (api=production protected, db=production unprotected)
        let prod = &report.contexts["tier"].records["production"];
        assert!(prod.mixed_protection);
        assert_eq!(prod.protected_binders, ["api=production"]);
        assert_eq!(prod.unprotected_binders, ["db=production"]);
        // Shared identity hazard on db=staging (scope: repository + command interpolates contexts.tier.name)
        assert_eq!(report.sharing.shared_identity_hazards.len(), 1);
        assert_eq!(report.sharing.shared_identity_hazards[0].pair, "db=staging");
        // Fixed port 4000 collision between web=local and api=local
        assert_eq!(report.sharing.fixed_port_collisions.len(), 1);
        assert_eq!(report.sharing.fixed_port_collisions[0].port, 4000);
        // api=local always requires web (via env.WEB_ORIGIN)
        assert!(
            report.services["api"].environments["local"]
                .always_requires
                .contains(&"web".to_string())
        );
    }

    #[test]
    fn detects_unreachable_environment_and_implicit_export_incompatibility() {
        let config: RuntreeConfig = serde_yaml_ng::from_str(
            r#"
version: 1
project: dead-env
services:
  provider:
    environments:
      rich: { exports: { region: eu, extra: ok } }
      minimal: { exports: { region: eu } }
  consumer:
    environments:
      needs_extra:
        command: ./run
        compatibleWith: { provider: minimal }
        env:
          EXTRA: "{{ services.provider.exports.extra }}"
"#,
        )
        .unwrap();
        config.validate().unwrap();
        let report = inspect_design(&config);

        assert!(report.coverage.exhaustive);
        assert_eq!(
            report.coverage.unreachable_environments,
            ["consumer=needs_extra"]
        );
        assert!(!report.services["consumer"].environments["needs_extra"].reachable);
        assert!(
            report
                .deferred_issues
                .iter()
                .any(|i| i.code == "IMPLICIT_EXPORT_INCOMPATIBILITY")
        );
    }

    #[test]
    fn handles_large_config_within_step_budget() {
        let mut services = serde_json::Map::new();
        for s in 0..8 {
            let mut envs = serde_json::Map::new();
            for e in 0..5 {
                envs.insert(format!("e{e}"), serde_json::json!({ "command": "./run" }));
            }
            services.insert(format!("s{s}"), serde_json::json!({ "environments": envs }));
        }
        let config: RuntreeConfig = serde_json::from_value(serde_json::json!({
            "version": 1,
            "project": "large",
            "services": services,
        }))
        .unwrap();
        config.validate().unwrap();
        let report = inspect_design(&config);
        assert!(!report.coverage.exhaustive);
        assert!(report.coverage.bounded);
        assert!(report.coverage.search_space.unwrap() > EXHAUSTIVE_PRODUCT_LIMIT as u64);
        assert!(report.coverage.search_steps <= MAX_SEARCH_STEPS);
        assert!(report.coverage.unreachable_environments.is_empty());
        assert!(!report.coverage.representative_compositions.is_empty());
    }

    #[test]
    fn excludes_self_references_in_bounded_and_exhaustive_inspect_and_tracks_consumers_only() {
        // Build a large config (> 16,384 space) with self-referencing exports on `backend=local`
        let mut services = serde_json::Map::new();
        services.insert(
            "backend".into(),
            serde_json::json!({
                "environments": {
                    "staging": {
                        "url": "https://b-staging.example.test",
                        "exports": { "urls": "{{ contexts.tier.values.urls }}" },
                        "bind": { "tier": "staging" }
                    },
                    "hosted": {
                        "url": "https://{{ contexts.tier.values.host }}",
                        "exports": { "urls": "{{ contexts.tier.values.urls }}" },
                        "bind": { "tier": null }
                    },
                    "local": {
                        "command": "./backend",
                        "route": true,
                        "bind": { "tier": null },
                        "exports": { "urls": "{{ contexts.tier.values.urls }}" },
                        "exportsPatch": { "urls": { "eu": "{{ origin }}" } },
                        "env": {
                            "SELF_URLS": "{{ services.backend.exports.urls }}",
                            "PEER_URL": "{{ services.peer.origin }}"
                        }
                    }
                }
            }),
        );
        services.insert(
            "peer".into(),
            serde_json::json!({
                "environments": {
                    "staging": {
                        "url": "https://p-staging.example.test",
                        "bind": { "tier": "staging" }
                    }
                }
            }),
        );
        for s in 0..7 {
            let mut envs = serde_json::Map::new();
            for e in 0..4 {
                envs.insert(format!("e{e}"), serde_json::json!({ "command": "./aux" }));
            }
            services.insert(
                format!("aux{s}"),
                serde_json::json!({ "environments": envs }),
            );
        }
        let config: RuntreeConfig = serde_json::from_value(serde_json::json!({
            "version": 1,
            "project": "self-ref-bounded",
            "contexts": {
                "tier": {
                    "staging": {
                        "values": {
                            "host": "b-staging.example.test",
                            "urls": { "eu": "https://b-staging.example.test" }
                        }
                    }
                }
            },
            "services": services,
        }))
        .unwrap();
        config.validate().unwrap();
        let report = inspect_design(&config);
        assert!(!report.coverage.exhaustive);
        assert!(report.coverage.bounded);
        let local = &report.services["backend"].environments["local"];
        assert!(
            !local.always_requires.contains(&"backend".to_string()),
            "self-reference must not appear in always_requires: {:?}",
            local.always_requires
        );
        assert!(
            !local.direct_requirements.contains_key("backend"),
            "self-reference must not appear in direct_requirements"
        );
        assert!(
            !local.reads_from.contains(&"backend".to_string()),
            "self-reference must not appear in reads_from"
        );
        assert!(local.always_requires.contains(&"peer".to_string()));
        assert!(
            !report
                .observations
                .iter()
                .any(|o| o.subject == "backend=local" && o.message.contains("requires: backend")),
            "self-reference leaked into observations: {:?}",
            report.observations
        );
        let tier = &report.contexts["tier"];
        assert!(tier.consumers_only.contains(&"backend=hosted".to_string()));
        assert!(tier.consumers_only.contains(&"backend=local".to_string()));
        assert!(!tier.consumers_only.contains(&"backend=staging".to_string()));
    }

    #[test]
    fn flags_verify_only_coupling_emits_bounded_false_and_splits_process_free_counts() {
        // 1. Verify-only coupling (Hemp pattern) vs explicit selection-only `requires`.
        let verify_only: RuntreeConfig = serde_yaml_ng::from_str(
            r#"
version: 1
project: print-shop
contexts:
  stock:
    small: { values: { width: 148 } }
    large: { values: { width: 420 } }
services:
  editor:
    environments:
      local:
        command: ./editor
        route: true
        env: { WIDTH: "{{ contexts.stock.values.width }}" }
  cutter:
    environments:
      knife:
        command: ./cutter
        bind: { stock: small }
        verify:
          sheet: { command: "./check {{ services.editor.origin }}" }
"#,
        )
        .unwrap();
        verify_only.validate().unwrap();
        let report = inspect_design(&verify_only);
        let serialized = serde_json::to_value(&report).unwrap();
        assert_eq!(
            serialized["coverage"]["exhaustive"],
            serde_json::json!(true)
        );
        assert_eq!(
            serialized["coverage"]["bounded"],
            serde_json::json!(false),
            "bounded: false must be emitted explicitly"
        );
        assert!(
            report
                .observations
                .iter()
                .any(|o| o.kind == "verifyOnlyCoupling"
                    && o.subject == "cutter=knife"
                    && o.message
                        .contains("services.cutter.environments.knife.verify.sheet.command")),
            "expected verifyOnlyCoupling observation, got: {:?}",
            report.observations
        );

        let with_requires: RuntreeConfig = serde_yaml_ng::from_str(
            r#"
version: 1
project: print-shop
contexts:
  stock:
    small: { values: { width: 148 } }
services:
  editor:
    environments:
      local:
        command: ./editor
        route: true
        env: { WIDTH: "{{ contexts.stock.values.width }}" }
  cutter:
    environments:
      knife:
        command: ./cutter
        bind: { stock: small }
        requires: [editor]
        verify:
          sheet: { command: "./check {{ services.editor.origin }}" }
"#,
        )
        .unwrap();
        with_requires.validate().unwrap();
        let clean = inspect_design(&with_requires);
        assert!(
            !clean
                .observations
                .iter()
                .any(|o| o.subject == "cutter=knife"
                    && matches!(o.kind, "verifyOnlyCoupling" | "mandatoryCoupling")),
            "explicit requires should satisfy coupling cleanly for cutter=knife: {:?}",
            clean.observations
        );
        assert_eq!(
            clean.services["cutter"].environments["knife"].requires,
            vec!["editor".to_string()]
        );

        // 2. Process-running vs. process-free valid compositions (Quartz pattern).
        let storefront: RuntreeConfig = serde_yaml_ng::from_str(
            r#"
version: 1
project: storefront
services:
  catalog:
    environments:
      local:
        command: ./catalog
        route: true
        env:
          CHECKOUT_URL: "{{ services.checkout.origin }}"
          CURRENCY: "{{ services.currency.exports.code }}"
      hosted: { url: "https://catalog.example.test" }
  checkout:
    environments:
      local:
        command: ./checkout
        route: true
        env:
          CATALOG_URL: "{{ services.catalog.origin }}"
          CURRENCY: "{{ services.currency.exports.code }}"
      hosted: { url: "https://checkout.example.test" }
  currency:
    environments:
      eur: { exports: { code: EUR } }
      usd: { exports: { code: USD } }
"#,
        )
        .unwrap();
        storefront.validate().unwrap();
        let sf = inspect_design(&storefront);
        assert_eq!(sf.coverage.valid_compositions, 17);
        assert_eq!(sf.coverage.process_running_compositions, 6);
        assert_eq!(sf.coverage.process_free_compositions, 11);
    }

    #[test]
    fn optional_reads_avoid_mandatory_coupling_and_flag_shared_identity_hazard() {
        let cfg: RuntreeConfig = serde_yaml_ng::from_str(
            r#"
version: 1
project: opt-inspect
services:
  web:
    environments:
      local:
        command: ./web
        route: true
  api:
    environments:
      local:
        command: ./api
        route: true
        env:
          APP_URL: "{{ services.web?.origin ?? null }}"
  shared_worker:
    environments:
      local:
        scope: repository
        command: ./worker
        env:
          APP_URL: "{{ services.web?.origin ?? 'https://fallback.example.test' }}"
"#,
        )
        .unwrap();
        cfg.validate().unwrap();
        let report = inspect_design(&cfg);
        let api = &report.services["api"].environments["local"];
        assert_eq!(api.optional_reads, vec!["web".to_string()]);
        assert!(api.reads_from.is_empty());
        assert!(api.always_requires.is_empty());
        assert!(api.standalone_capable);
        assert!(
            !report.observations.iter().any(|o| o.subject == "api=local"
                && matches!(o.kind, "mandatoryCoupling" | "verifyOnlyCoupling")),
            "optional reads must not trigger mandatory coupling: {:?}",
            report.observations
        );
        assert!(
            report.sharing.shared_identity_hazards.iter().any(|h| {
                h.pair == "shared_worker=local"
                    && h.fields
                        .iter()
                        .any(|f| f == "services.shared_worker.environments.local.env.APP_URL")
            }),
            "repository-scoped service with optional peer env must flag sharedIdentityHazard: {:?}",
            report.sharing.shared_identity_hazards
        );
    }

    #[test]
    fn inspect_preparation_respects_interpolate_false_and_splits_flag_shared_hazards() {
        let cfg: RuntreeConfig = serde_yaml_ng::from_str(
            r#"
version: 1
project: inspect-edge
contexts:
  tier:
    dev: { values: { flag: "on" } }
tasks:
  safe_desc:
    description: "Do not use {{ services.api.origin }} here"
    command: "echo ok"
  safe_literal:
    interpolate: false
    command: "echo '{{ services.api.origin }}'"
  bad_coalesce:
    command: "echo {{ services.api?.origin ?? 'http://fallback' }}"
services:
  api:
    environments:
      local:
        command: ./api
        route: true
        prepare: [safe_desc, safe_literal, bad_coalesce]
        exports:
          base: "hello"
          copy: "{{ services.api.exports.base }}"
      other:
        command: ./api-other
  worker:
    environments:
      shared:
        scope: repository
        command: ./worker
        bind: { tier: dev }
        splits:
          - name: runner
            run: true
            command: "./worker --flag {{ contexts.tier.values.flag }}"
"#,
        )
        .unwrap();
        cfg.validate().unwrap();
        let report = inspect_design(&cfg);
        let prep_issues: Vec<_> = report
            .deferred_issues
            .iter()
            .filter(|i| i.code == "INVALID_PREPARATION")
            .collect();
        assert_eq!(prep_issues.len(), 1, "{prep_issues:?}");
        assert!(prep_issues[0].message.contains("bad_coalesce"));
        assert!(
            !report
                .deferred_issues
                .iter()
                .any(|i| i.code == "IMPLICIT_EXPORT_INCOMPATIBILITY"),
            "self-export read must not flag IMPLICIT_EXPORT_INCOMPATIBILITY: {:?}",
            report.deferred_issues
        );
        assert!(
            report.sharing.shared_identity_hazards.iter().any(|h| {
                h.pair == "worker=shared"
                    && h.fields
                        .iter()
                        .any(|f| f == "services.worker.environments.shared.splits[0].command")
            }),
            "splits command reading context must flag sharedIdentityHazard: {:?}",
            report.sharing.shared_identity_hazards
        );
    }

    #[test]
    fn flags_fixed_port_worktree_hazard_only_for_run_or_worktree_managed_services() {
        let cfg: RuntreeConfig = serde_yaml_ng::from_str(
            r#"
version: 1
project: worktree-ports
services:
  web:
    environments:
      local:
        command: ./web
        route: { mode: direct, appPort: 3000 }
  db:
    environments:
      worktree_fixed:
        scope: worktree
        command: ./db
        ports: { pg: 5432, metrics: auto }
      shared_fixed:
        scope: repository
        command: ./db
        ports: { pg: 5432 }
      dynamic:
        command: ./db
        ports: [pg]
  both:
    environments:
      local:
        command: ./both
        route: { appPort: 4000 }
        ports: { admin: 4001 }
  ext:
    environments:
      detect_only:
        command: ./ext
        reuseExternal: { port: 6379 }
      remote:
        url: https://ext.example.test
"#,
        )
        .unwrap();
        cfg.validate().unwrap();
        let report = inspect_design(&cfg);

        let hazards: Vec<&DesignObservation> = report
            .observations
            .iter()
            .filter(|o| o.kind == "fixedPortWorktreeHazard")
            .collect();
        let subjects: BTreeSet<&str> = hazards.iter().map(|o| o.subject.as_str()).collect();
        assert_eq!(
            subjects,
            BTreeSet::from(["both=local", "db=worktree_fixed", "web=local"]),
            "unexpected fixedPortWorktreeHazard subjects: {hazards:?}"
        );

        let web_obs = hazards.iter().find(|o| o.subject == "web=local").unwrap();
        assert!(web_obs.message.contains("route.appPort=3000"));
        assert!(web_obs.message.contains("PORT_IN_USE"));

        let db_obs = hazards
            .iter()
            .find(|o| o.subject == "db=worktree_fixed")
            .unwrap();
        assert!(db_obs.message.contains("worktree-scoped"));
        assert!(db_obs.message.contains("ports.pg=5432"));
        assert!(!db_obs.message.contains("metrics"));
        assert!(db_obs.message.contains("PORT_IN_USE"));

        let both_obs = hazards.iter().find(|o| o.subject == "both=local").unwrap();
        assert!(both_obs.message.contains("route.appPort=4000"));
        assert!(both_obs.message.contains("ports.admin=4001"));
    }

    #[test]
    fn flags_worktree_and_run_id_templates_on_shared_scope_launch_inputs() {
        let cfg: RuntreeConfig = serde_yaml_ng::from_str(
            r#"
version: 1
project: shared-scope-vars
services:
  db_bad_cmd:
    environments:
      docker:
        scope: repository
        command: "./run-db --name {{ project }}-{{ worktree.dbSlug }}"
        ports: [pg]
  db_bad_env:
    environments:
      docker:
        scope: repository
        command: "./run-db"
        env:
          SLOT_MOD: "{{ worktree.slot % 16 }}"
          RUN_TAG: "{{ run.id }}"
  db_ok_exports_and_main_path:
    environments:
      docker:
        scope: repository
        command: "./run-db --root {{ worktree.mainPath }}"
        ports: [pg]
        exports:
          database: "app_{{ worktree.dbSlug }}"
          slot: "{{ worktree.slot }}"
  worker_bad_run_id:
    environments:
      local:
        scope: worktree
        command: "./worker --worktree {{ worktree.slug }} --run {{ run.id }}"
  worker_ok_worktree:
    environments:
      local:
        scope: worktree
        command: "./worker --worktree {{ worktree.slug }} --db {{ worktree.dbSlug }}"
"#,
        )
        .unwrap();
        cfg.validate().unwrap();
        let report = inspect_design(&cfg);

        let by_pair: BTreeMap<&str, &SharedIdentityHazard> = report
            .sharing
            .shared_identity_hazards
            .iter()
            .map(|h| (h.pair.as_str(), h))
            .collect();

        assert_eq!(
            by_pair.keys().copied().collect::<BTreeSet<_>>(),
            BTreeSet::from([
                "db_bad_cmd=docker",
                "db_bad_env=docker",
                "worker_bad_run_id=local",
            ]),
            "unexpected sharedIdentityHazard set: {:?}",
            report.sharing.shared_identity_hazards
        );

        let cmd_h = by_pair["db_bad_cmd=docker"];
        assert!(
            cmd_h
                .fields
                .contains(&"services.db_bad_cmd.environments.docker.command".into())
        );
        assert!(cmd_h.message.contains("worktree.* templates"));
        assert!(cmd_h.message.contains("scope: worktree"));

        let env_h = by_pair["db_bad_env=docker"];
        assert!(
            env_h
                .fields
                .contains(&"services.db_bad_env.environments.docker.env.SLOT_MOD".into())
        );
        assert!(
            env_h
                .fields
                .contains(&"services.db_bad_env.environments.docker.env.RUN_TAG".into())
        );
        assert!(env_h.message.contains("worktree.* templates"));
        assert!(env_h.message.contains("run.id"));

        let wt_h = by_pair["worker_bad_run_id=local"];
        assert!(
            wt_h.fields
                .contains(&"services.worker_bad_run_id.environments.local.command".into())
        );
        assert!(wt_h.message.contains("run.id"));
        assert!(wt_h.message.contains("scope: run"));

        // selection_sharing_hazards matches targeted selection without exhaustive search
        let sel = Selections::from([
            ("db_bad_cmd".into(), "docker".into()),
            ("db_ok_exports_and_main_path".into(), "docker".into()),
        ]);
        let targeted = selection_sharing_hazards(&cfg, &sel);
        assert_eq!(targeted.len(), 1, "{targeted:?}");
        assert_eq!(targeted[0].kind, "sharedIdentityHazard");
        assert_eq!(targeted[0].subject, "db_bad_cmd=docker");
    }
}
