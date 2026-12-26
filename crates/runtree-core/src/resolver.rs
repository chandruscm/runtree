mod env_files;
mod routing;
mod tasks;
mod template_eval;
mod trace;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

pub use env_files::{EnvFilePreview, find_env_file_template};
pub(crate) use routing::port_preview;
pub use routing::{
    PublicRouteOptions, apply_route_environment, compute_route_spec, compute_route_spec_with_tls,
    contains_unallocated_port, expand_public_url, expand_public_url_with_host,
    extract_live_allocated_ports, flatten_wildcard_label, loopback_rewrites_for_routes,
    planned_route_overrides,
};
pub use tasks::{
    resolve_exec_target, resolve_preparation, resolve_task, resolve_task_with_overrides,
    task_lock_key,
};
pub use template_eval::matches_env_exclude;
pub(crate) use template_eval::{
    MAX_COMPOSED_JSON_DEPTH, MAX_INTERPOLATED_STRING_BYTES, drop_json_value,
    export_value_to_string, json_depth_limit_error, json_merge_patch, json_value_depth,
    template_expansion_limit_error,
};
pub use trace::EnvironmentTrace;

use env_files::{ResolvedEnvFiles, contains_unexpanded_shell_var, resolve_env_files};
use routing::resolve_link_target;
use template_eval::{
    CoalesceResolution, EnvEval, ServiceEndpointRef, ServiceExportTaints, TaintSignal, TemplateCtx,
    apply_env_json_and_patch, interpolate_env_value, interpolate_json_value,
    interpolate_probe_string, interpolate_string, record_tainted_rendered_string, render_json,
};

use runtree_protocol::{
    DEFAULT_HTTP_PROXY_PORT, DEFAULT_HTTPS_PROXY_PORT, EnvFileEntry, ExitCode, HealthAction,
    ResolvedDeployment, ResolvedDetectRule, ResolvedHealthCheck, ResolvedLink, ResolvedReadyCheck,
    ResolvedRouteSpec, ResolvedService, ResolvedServiceLogs, ResolvedSplit, ResolvedVerifyCheck,
    RouteMode, RuntreeConfig, RuntreeError, RuntreeResult, ServiceHealthConfig, ServiceRouteConfig,
    ServiceScope, VerifyCheckConfig, WorktreeInfo, parse_duration_ms,
};

use crate::opener::resolve_preferred_app;

use crate::paths::{ca_bundle_path, ca_cert_path, expand_tilde_path};
use crate::runtime::detect_runtime_environment;
use crate::state::get_or_assign_worktree_slot;
use crate::worktrees::{db_slug, slugify};

pub fn env_cmd_scope_service(svc_id: &str) -> String {
    format!("service:{svc_id}")
}

/// Enrich a resolution error at its source, without carrying the input value,
/// command or environment into user-facing diagnostics.
pub fn with_resolution_context(
    mut err: RuntreeError,
    worktree: &WorktreeInfo,
    env: &str,
    service: Option<&str>,
    scope: &str,
    phase: &str,
) -> RuntreeError {
    err.message
        .push_str(&format!(" ({}@{env}, {scope})", worktree.slug));
    if let Some(id) = service {
        err = err.with_detail("service", id.into());
    }
    err.with_detail("worktree", worktree.slug.as_str().into())
        .with_detail("env", env.into())
        .with_detail("scope", scope.into())
        .with_detail("phase", phase.into())
}

#[derive(Debug, Clone, Default)]
pub struct ResolveOptions {
    pub proxy_override: Option<bool>,
    /// Optional runtime TLS override (`--no-tls` -> `Some(false)`), taking precedence over
    /// `RUNTREE_TLS` and `routing.https`.
    pub tls_override: Option<bool>,
    /// Pre-allocated HTTP route loopback ports keyed by service ID so `{{ services.<id>.port }}`
    /// and `{{ services.<id>.internalUrl }}` resolve to live ports before launch.
    pub allocated_ports: BTreeMap<String, u16>,
    /// Pre-allocated named TCP ports keyed by `(service_id, port_name)` for stateful / non-HTTP services.
    pub allocated_named_ports: BTreeMap<(String, String), u16>,
    /// Optional explicit numeric worktree slot override (defaults to persisted slot per repo).
    pub worktree_slot: Option<u32>,
    /// During observation, teardown or `start --dry-run --allow-missing-env`, tolerate missing `required: true`
    /// envFiles and unset `${VAR:?}` variables, recording them on `ResolvedDeployment` instead of failing.
    pub allow_missing_required_env: bool,
    /// Pre-evaluated `envCommand:` outputs keyed by service (`"service:<id>"`).
    pub env_command_values: BTreeMap<String, BTreeMap<String, String>>,
    /// Scope labels of `envCommand:` entries that failed while `allow_missing_required_env` was active (or `required: false`).
    pub missing_env_commands: Vec<String>,
    /// Additional host environment variable names forwarded via CLI `--env-passthrough`.
    pub env_passthrough: Vec<String>,
}

/// Empty means a selection is required; never pick an arbitrary preset.
pub fn get_default_env_name(config: &RuntreeConfig) -> String {
    config.default_preset.clone().unwrap_or_default()
}

pub fn make_shared_deployment_id(project: &str, env_name: &str) -> String {
    format!("rt-{}-shared-{}", slugify(project), slugify(env_name))
}

pub(super) fn to_env_ident(id: &str) -> String {
    let mut out = String::new();
    for ch in id.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_uppercase());
        } else {
            out.push('_');
        }
    }
    out
}

/// Resolves all services, routes, environment variables, splits, readiness checks,
/// and links for a worktree and its resolved service selections.
pub fn resolve_deployment(
    config: &RuntreeConfig,
    worktree: &WorktreeInfo,
    env_name: &str,
    repo_root: &str,
    options: &ResolveOptions,
) -> RuntreeResult<ResolvedDeployment> {
    resolve_deployment_with_preview(config, worktree, env_name, repo_root, options, None)
}

pub fn resolve_deployment_with_preview(
    config: &RuntreeConfig,
    worktree: &WorktreeInfo,
    env_name: &str,
    repo_root: &str,
    options: &ResolveOptions,
    preview: Option<&mut EnvFilePreview<'_>>,
) -> RuntreeResult<ResolvedDeployment> {
    resolve_inputs(
        config, worktree, env_name, repo_root, options, preview, None,
    )
}

pub fn resolve_inputs(
    config: &RuntreeConfig,
    worktree: &WorktreeInfo,
    env_name: &str,
    repo_root: &str,
    options: &ResolveOptions,
    mut preview: Option<&mut EnvFilePreview<'_>>,
    mut trace: Option<&mut EnvironmentTrace>,
) -> RuntreeResult<ResolvedDeployment> {
    let catalog = crate::composition::catalog(config);
    let selection = catalog.resolve(env_name)?;
    if let Some(t) = trace.as_deref_mut() {
        t.begin(&selection, config);
    }
    let key = selection.key();
    let env_name = key.as_str();
    let run_id = crate::composition::run_id(repo_root, &worktree.path, env_name);
    let runtime_env = detect_runtime_environment(&config.routing);
    let effective_https = options
        .tls_override
        .or(runtime_env.tls_override)
        .unwrap_or(config.routing.https);
    let effective_proxy_port = config.routing.port.unwrap_or(if effective_https {
        DEFAULT_HTTPS_PROXY_PORT
    } else {
        DEFAULT_HTTP_PROXY_PORT
    });
    let is_default_wt = config
        .routing
        .default_worktree
        .as_deref()
        .map(|sel| sel == worktree.slug || slugify(sel) == worktree.slug)
        .unwrap_or(worktree.is_main);

    let ordered_ids = &selection.startup_order;

    let wt_db_slug = db_slug(&worktree.slug);
    let wt_slot = options.worktree_slot.unwrap_or_else(|| {
        if preview.is_some() && !worktree.is_main {
            let slots = crate::state::list_worktree_slots_for_repo(repo_root);
            slots.get(&worktree.slug).copied().unwrap_or_else(|| {
                (1..)
                    .find(|n| !slots.values().any(|slot| slot == n))
                    .unwrap_or(u32::MAX)
            })
        } else {
            get_or_assign_worktree_slot(repo_root, &worktree.slug, worktree.is_main)
        }
    });
    let wt_slot_str = wt_slot.to_string();

    // First pass: compute routed URLs, hostnames & loopback / named TCP ports for every enabled service
    let mut service_routes: BTreeMap<String, Option<ResolvedRouteSpec>> = BTreeMap::new();
    let mut service_named_ports: BTreeMap<String, BTreeMap<String, Option<u16>>> = BTreeMap::new();
    let mut service_alloc_ports: BTreeMap<String, BTreeMap<String, u16>> = BTreeMap::new();
    let mut service_endpoints: BTreeMap<String, ServiceEndpointRef> = BTreeMap::new();
    for svc_id in ordered_ids {
        let base_svc = selection.environment(&config.services, svc_id);
        let eff_route_cfg = base_svc.route.as_ref();
        let pre_alloc = options.allocated_ports.get(svc_id).copied();
        let is_primary_host = match eff_route_cfg {
            Some(ServiceRouteConfig::Enabled(true)) => config.routing.mode == RouteMode::Proxy,
            Some(ServiceRouteConfig::Detailed(obj)) => {
                obj.mode.unwrap_or(config.routing.mode) == RouteMode::Proxy
                    && obj.subdomain.is_none()
                    && obj.name.is_none()
            }
            _ => false,
        };
        let shared = base_svc.scope == ServiceScope::Repository;
        // A shared route must not depend on which worktree or consumer acquired it.
        // The proxy rejects ambiguous fallback hosts across concurrent compositions.
        let is_default_fallback = is_primary_host && (shared || is_default_wt);
        let resolved_route = eff_route_cfg.and_then(|rc| {
            compute_route_spec_with_tls(
                config,
                svc_id,
                worktree,
                if base_svc.scope != ServiceScope::Run {
                    &selection.selections[svc_id]
                } else {
                    &run_id
                },
                shared,
                rc,
                pre_alloc,
                is_default_fallback,
                PublicRouteOptions {
                    public_url: runtime_env.public_url.as_deref(),
                    public_domain: runtime_env.public_domain.as_deref(),
                    public_scheme: &runtime_env.public_scheme,
                },
                Some(effective_https),
            )
        });

        // Resolve arbitrary named TCP ports (e.g. `ports: [db]` or `ports: { db: auto, metrics: 9090 }`)
        let mut declared_ports: BTreeMap<String, Option<u16>> = BTreeMap::new();
        let mut resolved_named_u16: BTreeMap<String, u16> = BTreeMap::new();
        let mut ep_ports_str: BTreeMap<String, String> = BTreeMap::new();
        if let Some(ref pcfg) = base_svc.ports {
            for (pname, fixed_opt) in pcfg.normalized_entries() {
                declared_ports.insert(pname.clone(), fixed_opt);
                let live_p = fixed_opt.or_else(|| {
                    options
                        .allocated_named_ports
                        .get(&(svc_id.clone(), pname.clone()))
                        .copied()
                });
                if let Some(p) = live_p {
                    resolved_named_u16.insert(pname.clone(), p);
                    ep_ports_str.insert(pname, p.to_string());
                } else {
                    let preview = port_preview(svc_id, Some(&pname));
                    ep_ports_str.insert(pname, preview);
                }
            }
        }

        service_endpoints.insert(
            svc_id.clone(),
            ServiceEndpointRef::new(
                svc_id,
                resolved_route.as_ref(),
                ep_ports_str,
                base_svc.detect.as_ref().and_then(|d| d.port),
            )
            .with_environment(
                &selection.selections[svc_id],
                selection
                    .endpoints
                    .get(svc_id)
                    .or(base_svc.url.as_ref())
                    .map(String::as_str),
            )?,
        );
        service_routes.insert(svc_id.clone(), resolved_route);
        service_named_ports.insert(svc_id.clone(), declared_ports);
        service_alloc_ports.insert(svc_id.clone(), resolved_named_u16);
    }

    // Resolve project inputs before the selected service environments.
    let wt_path = Path::new(&worktree.path);
    let root_path = Path::new(repo_root);
    let mut missing_required_env_files = BTreeSet::new();
    let mut missing_env_templates = BTreeMap::new();
    let mut loaded_env_files = BTreeSet::new();
    let mut assumed_json_patch_targets = Vec::new();
    let mut applied_json_patches = 0usize;
    let missing_required_vars_cell = std::cell::RefCell::new(BTreeSet::new());
    let missing_vars_sink = if options.allow_missing_required_env {
        Some(&missing_required_vars_cell)
    } else {
        None
    };

    let allowed_roots: [&Path; 2] = [wt_path, root_path];

    let mut env_base = BTreeMap::new();
    let mut base_explicit_keys: BTreeSet<String> = BTreeSet::new();
    let mut insert_base_explicit = |map: &mut BTreeMap<String, String>, k: String, v: String| {
        base_explicit_keys.insert(k.clone());
        map.insert(k, v);
    };

    // Track injected RUNTREE_* keys separately so shared services can exclude
    // run-specific endpoints and worktree metadata from their environment.
    let mut runtree_env: BTreeMap<String, String> = BTreeMap::new();
    let mut insert_runtree_var = |map: &mut BTreeMap<String, String>, k: String, v: String| {
        runtree_env.insert(k.clone(), v.clone());
        map.insert(k, v);
    };
    let run_dir_str = crate::paths::run_scratch_dir(&run_id)
        .ok()
        .map(|p| p.to_string_lossy().to_string());
    let worktree_data_dir_str = crate::paths::worktree_data_dir(&worktree.path)
        .ok()
        .map(|p| p.to_string_lossy().to_string());
    let run_dir_ref = run_dir_str.as_deref();
    let worktree_data_dir_ref = worktree_data_dir_str.as_deref();
    insert_runtree_var(
        &mut env_base,
        "RUNTREE_PROJECT".into(),
        config.project.clone(),
    );
    insert_runtree_var(&mut env_base, "RUNTREE_RUN_ID".into(), run_id.clone());
    if let Some(ref rd) = run_dir_str {
        insert_runtree_var(&mut env_base, "RUNTREE_RUN_DIR".into(), rd.clone());
    }
    insert_runtree_var(
        &mut env_base,
        "RUNTREE_WORKTREE_SLUG".into(),
        worktree.slug.clone(),
    );
    insert_runtree_var(
        &mut env_base,
        "RUNTREE_WORKTREE_DB_SLUG".into(),
        wt_db_slug.clone(),
    );
    insert_runtree_var(
        &mut env_base,
        "RUNTREE_WORKTREE_SLOT".into(),
        wt_slot_str.clone(),
    );
    insert_runtree_var(
        &mut env_base,
        "RUNTREE_WORKTREE_PATH".into(),
        worktree.path.clone(),
    );
    if let Some(ref dd) = worktree_data_dir_str {
        insert_runtree_var(
            &mut env_base,
            "RUNTREE_WORKTREE_DATA_DIR".into(),
            dd.clone(),
        );
    }
    for (svc_id, ep) in &service_endpoints {
        let upper = to_env_ident(svc_id);
        if let Some(ref origin) = ep.origin {
            insert_runtree_var(
                &mut env_base,
                format!("RUNTREE_ORIGIN_{upper}"),
                origin.clone(),
            );
        }
        if let Some(ref ws_origin) = ep.ws_origin {
            insert_runtree_var(
                &mut env_base,
                format!("RUNTREE_WS_ORIGIN_{upper}"),
                ws_origin.clone(),
            );
        }
        if let Some(ref url) = ep.url {
            insert_runtree_var(&mut env_base, format!("RUNTREE_URL_{upper}"), url.clone());
        }
        if let Some(ref local_url) = ep.local_url {
            insert_runtree_var(
                &mut env_base,
                format!("RUNTREE_LOCAL_URL_{upper}"),
                local_url.clone(),
            );
        }
        if let Some(ref host) = ep.hostname {
            insert_runtree_var(&mut env_base, format!("RUNTREE_HOST_{upper}"), host.clone());
        }
        if let Some(ref port) = ep.port {
            insert_runtree_var(&mut env_base, format!("RUNTREE_PORT_{upper}"), port.clone());
        }
        if let Some(ref internal) = ep.internal_url {
            insert_runtree_var(
                &mut env_base,
                format!("RUNTREE_INTERNAL_URL_{upper}"),
                internal.clone(),
            );
        }
        for (pname, pval) in &ep.ports {
            let p_upper = to_env_ident(pname);
            insert_runtree_var(
                &mut env_base,
                format!("RUNTREE_PORT_{upper}_{p_upper}"),
                pval.clone(),
            );
        }
    }

    // Forward proxy settings.
    let proxy_enabled = options
        .proxy_override
        .unwrap_or_else(|| config.proxy.as_ref().map(|p| p.enabled).unwrap_or(false));
    let mut proxy_url: Option<String> = None;
    let mut proxy_ca_cert: Option<String> = None;
    if proxy_enabled {
        let p_url = config
            .proxy
            .as_ref()
            .map(|p| p.url.clone())
            .unwrap_or_else(|| "http://127.0.0.1:9090".to_string());
        let no_proxy = config
            .proxy
            .as_ref()
            .map(|p| p.no_proxy.clone())
            .unwrap_or_else(|| "127.0.0.1,localhost".to_string());
        insert_base_explicit(&mut env_base, "HTTP_PROXY".into(), p_url.clone());
        insert_base_explicit(&mut env_base, "HTTPS_PROXY".into(), p_url.clone());
        insert_base_explicit(&mut env_base, "http_proxy".into(), p_url.clone());
        insert_base_explicit(&mut env_base, "https_proxy".into(), p_url.clone());
        insert_base_explicit(&mut env_base, "NO_PROXY".into(), no_proxy.clone());
        insert_base_explicit(&mut env_base, "no_proxy".into(), no_proxy);
        proxy_url = Some(p_url);

        if let Some(ca) = config
            .proxy
            .as_ref()
            .and_then(|p| p.ca_cert.as_deref())
            .map(expand_tilde_path)
            .filter(|s| !s.is_empty())
        {
            insert_runtree_var(&mut env_base, "RUNTREE_PROXY_CA_CERT".into(), ca.clone());
            proxy_ca_cert = Some(ca);
        }
    }

    let resolved_routing_cert = config.routing.cert.as_deref().map(expand_tilde_path);
    let resolved_routing_key = config.routing.key.as_deref().map(expand_tilde_path);

    // Expose the local route certificate and merged CA bundle independently of the outbound proxy.
    let has_proxy_https_route = config.routing.enabled
        && effective_https
        && service_routes.values().any(|r| {
            r.as_ref()
                .map(|spec| spec.mode == RouteMode::Proxy)
                .unwrap_or(false)
        });
    let mut routing_ca_bundle: Option<String> = None;
    if has_proxy_https_route {
        let ca_file = resolved_routing_cert
            .clone()
            .or_else(|| ca_cert_path().ok().map(|p| p.to_string_lossy().to_string()));
        if let Some(ca) = ca_file {
            insert_runtree_var(&mut env_base, "RUNTREE_ROUTING_CA_CERT".into(), ca);
        }
        if let Ok(bundle_p) = ca_bundle_path() {
            let bundle = bundle_p.to_string_lossy().to_string();
            insert_runtree_var(
                &mut env_base,
                "RUNTREE_ROUTING_CA_BUNDLE".into(),
                bundle.clone(),
            );
            routing_ca_bundle = Some(bundle);
        }
    }
    let deployment_loopback_rewrites =
        loopback_rewrites_for_routes(service_routes.values().flatten());

    let env_resolved = env_base;
    let mut env_warnings: Vec<String> = Vec::new();
    let empty_tctx_env = BTreeMap::new();
    let empty_tctx_tainted = BTreeSet::new();
    let sensitive = std::cell::RefCell::new(runtree_protocol::SensitiveValues::default());
    let mut service_export_taint: ServiceExportTaints = BTreeMap::new();
    let contexts = crate::composition::ContextInputs {
        definitions: &config.contexts,
        bindings: &selection.contexts,
    };
    // Second pass: resolve each service completely
    let mut resolved_services = Vec::new();
    let mut raw_links: Vec<(String, ResolvedLink)> = Vec::new();
    let mut detect_warnings: Vec<String> = Vec::new();
    let mut config_warnings: Vec<String> = Vec::new();
    let mut pending_ready_env_from: Vec<(usize, String, Option<String>, bool, bool)> = Vec::new();
    let mut pending_health_env_from: Vec<(usize, String, Option<String>, bool)> = Vec::new();

    // Lint tasks for `$${` inside `interpolate: false` blocks (leaves literal `$$` in scripts!)
    for (tid, tcfg) in &config.tasks {
        if !tcfg.interpolate && tcfg.command.as_deref().unwrap_or("").contains("$${") {
            config_warnings.push(format!(
                "Task \"{tid}\" sets `interpolate: false` and contains `$${{` — use `${{...}}` directly (the `$${{` escape only applies when `interpolate: true`)."
            ));
        }
    }

    use crate::composition::ValueStep;
    struct PendingServiceEnv {
        env: BTreeMap<String, String>,
        tainted: BTreeSet<String>,
        json_taints: BTreeMap<String, crate::composition::ExportTaint>,
        explicit: BTreeSet<String>,
        missing_files: Vec<String>,
        runtime_notes: Vec<String>,
        unexpanded_env_files: BTreeMap<String, String>,
    }
    let mut buffers = crate::composition::ExportBuffers::default();
    let mut environments: BTreeMap<String, PendingServiceEnv> = BTreeMap::new();
    let graph = &selection.values;
    let mut pending = graph.order(&selection.selections, &buffers)?.0.into_iter();
    let mut completed = BTreeSet::new();
    let mut services = selection.value_order.iter();
    loop {
        let path = pending.find(|path| completed.insert(path.clone()));
        let step = path.as_ref().map(|p| &graph.nodes[p]);
        let svc_id = match step {
            Some(ValueStep::Endpoint(_)) => continue, // already validated offline
            Some(step) => step.service(),
            None => match services.next() {
                Some(id) => id,
                None => break,
            },
        };
        let svc_scope = format!(
            "services.{svc_id}.environments.{}",
            selection.selections[svc_id]
        );
        let base_svc = selection.environment(&config.services, svc_id);
        let selected_env = &selection.selections[svc_id];
        let route_spec = service_routes.get(svc_id).cloned().flatten();

        let service_base_root = match base_svc.scope {
            ServiceScope::Repository => root_path,
            ServiceScope::Run | ServiceScope::Worktree => wt_path,
        };
        let svc_cwd_path = if base_svc.dir == "." {
            service_base_root.to_path_buf()
        } else {
            service_base_root.join(&base_svc.dir)
        };
        let svc_cwd = svc_cwd_path.to_string_lossy().to_string();

        // Apply environment variables with endpoint interpolation.
        let svc_ep = service_endpoints.get(svc_id);
        let svc_origin_str = svc_ep.and_then(|e| e.origin.as_deref());
        let svc_ws_origin_str = svc_ep.and_then(|e| e.ws_origin.as_deref());
        let svc_url_str = svc_ep.and_then(|e| e.url.as_deref());
        let svc_local_url_str = svc_ep.and_then(|e| e.local_url.as_deref());
        let svc_public_url_str = svc_ep.and_then(|e| e.public_url.as_deref());
        let svc_host_str = svc_ep.and_then(|e| e.hostname.as_deref());
        let svc_port_str = svc_ep.and_then(|e| e.port.as_deref());
        let svc_internal_str = svc_ep.and_then(|e| e.internal_url.as_deref());
        let svc_ports_map = svc_ep.map(|e| &e.ports);

        let base_svc_tctx = TemplateCtx {
            contexts,
            sensitive: &sensitive,
            project: &config.project,
            run_id: &run_id,
            run_dir: run_dir_ref,
            scope: &svc_scope,
            service_id: Some(svc_id),
            worktree,
            worktree_data_dir: worktree_data_dir_ref,
            worktree_db_slug: &wt_db_slug,
            worktree_slot: &wt_slot_str,
            env_name,
            service_origin: svc_origin_str,
            service_ws_origin: svc_ws_origin_str,
            service_url: svc_url_str,
            service_local_url: svc_local_url_str,
            service_public_url: svc_public_url_str,
            service_hostname: svc_host_str,
            service_port: svc_port_str,
            service_internal_url: svc_internal_str,
            service_ports: svc_ports_map,
            service_endpoints: &service_endpoints,
            env_map: &empty_tctx_env,
            env_tainted: &empty_tctx_tainted,
            env_json_taints: None,
            secret_patterns: &base_svc.secrets,
            service_export_taint: &service_export_taint,
            taint_flag: None,
            missing_required_vars: missing_vars_sink,
        };

        if let (Some(t), Some(step)) = (trace.as_deref_mut(), step)
            && !matches!(step, ValueStep::Variable(_, "env", _))
        {
            t.step(path.as_deref().unwrap(), step, base_svc);
        }
        if let Some(
            step @ ValueStep::Export {
                source, name, key, ..
            },
        ) = step
        {
            let (env, env_tainted, env_jt) = environments
                .get(svc_id)
                .map(|pending| (&pending.env, &pending.tainted, Some(&pending.json_taints)))
                .unwrap_or((&empty_tctx_env, &empty_tctx_tainted, None));
            let field = path.as_deref().unwrap();
            let ctx = match env_jt {
                Some(jt) => base_svc_tctx.with_env_and_json(env, env_tainted, jt),
                None => base_svc_tctx.with_env(env, env_tainted),
            };
            let (value, mut val_taint) = if *name {
                let flag = std::cell::Cell::new(TaintSignal::default());
                let s = interpolate_string(source.as_str().unwrap(), &ctx.with_taint(&flag))
                    .map_err(|e| e.with_detail("field", field.into()))?;
                let sig = flag.get();
                let t = if sig.tainted {
                    record_tainted_rendered_string(&s, sig, &sensitive);
                    crate::composition::ExportTaint::Tainted
                } else {
                    crate::composition::ExportTaint::Clean
                };
                (serde_json::Value::String(s), t)
            } else {
                render_json(source, &ctx, false, None)
                    .map_err(|e| e.with_detail("field", field.into()))?
            };
            if !*name && runtree_protocol::matches_secret_pattern(key, &base_svc.secrets) {
                val_taint = crate::composition::ExportTaint::Tainted;
            }
            let exports = &mut service_endpoints.get_mut(svc_id).unwrap().exports;
            let svc_taints = service_export_taint.entry(svc_id.clone()).or_default();
            buffers.publish_with_taint(
                &graph.published,
                step,
                field,
                exports,
                value,
                val_taint,
                Some(svc_taints),
            )?;
            if let Some(final_taint) = svc_taints.get(key)
                && let Some(final_val) = exports.get(key)
            {
                final_taint.record_tainted_values(final_val, &mut sensitive.borrow_mut());
            }
            if *name {
                // A new name can change which leaf a property reads. Never
                // repeat a completed step (in particular, an envCommand).
                pending = graph.order(&selection.selections, &buffers)?.0.into_iter();
            }
            continue;
        }
        if let Some(step_val @ ValueStep::Variable(_, phase, key)) = step {
            let pending_env = environments.get_mut(svc_id).unwrap();
            let env = &mut pending_env.env;
            let tainted = &mut pending_env.tainted;
            let json_taints = &mut pending_env.json_taints;
            let explicit = &mut pending_env.explicit;
            let scope = format!("{svc_scope}.{phase}.{key}");
            let step_path = path.as_deref().unwrap();
            if *phase == "env" {
                match interpolate_env_value(
                    &base_svc.env[key],
                    &base_svc_tctx.with_env_and_json(env, tainted, json_taints),
                    &scope,
                )
                .map_err(|err| err.with_detail("field", scope.into()))?
                {
                    EnvEval::KeepExisting { skipped_peers } => {
                        if let Some(t) = trace.as_deref_mut() {
                            t.optional_kept(svc_id, key, &skipped_peers);
                        }
                    }
                    EnvEval::Value {
                        value,
                        tainted: expr_tainted,
                        mixed_json,
                        json_taint,
                        coalesce,
                    } => {
                        let key_is_secret =
                            runtree_protocol::matches_secret_pattern(key, &base_svc.secrets);
                        let is_secret = expr_tainted || key_is_secret;
                        if let Some(t) = trace.as_deref_mut() {
                            if let Some(mut res) = coalesce {
                                if is_secret
                                    && let crate::template::CoalesceTerm::Literal(ref lit) =
                                        res.chosen_term
                                    && !lit.trim().is_empty()
                                {
                                    let raw_display = res.chosen_term.display_label();
                                    res.label = res.label.replace(
                                        &raw_display,
                                        &format!("\"{}\"", runtree_protocol::REDACTED),
                                    );
                                }
                                t.env_coalesce(step_path, svc_id, key, &res);
                            } else {
                                t.step(step_path, step_val, base_svc);
                            }
                        }
                        if key_is_secret {
                            tainted.insert(key.clone());
                            json_taints.remove(key);
                            sensitive.borrow_mut().record_secret(&value);
                        } else if let Some(jt) = json_taint {
                            tainted.insert(key.clone());
                            if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&value) {
                                jt.record_tainted_values(&parsed, &mut sensitive.borrow_mut());
                            }
                            json_taints.insert(key.clone(), jt);
                        } else if expr_tainted {
                            tainted.insert(key.clone());
                            json_taints.remove(key);
                            if !(mixed_json && value.trim().starts_with(['{', '['])) {
                                sensitive.borrow_mut().record_secret(&value);
                            }
                        } else {
                            tainted.remove(key);
                            json_taints.remove(key);
                        }
                        env.insert(key.clone(), value);
                        explicit.insert(key.clone());
                    }
                }
            } else {
                let empty = BTreeMap::new();
                let json = *phase == "envJson";
                let source = if json {
                    &base_svc.env_json
                } else {
                    &base_svc.env_json_patch
                };
                let field = BTreeMap::from([(key.clone(), source[key].clone())]);
                apply_env_json_and_patch(
                    if json { &field } else { &empty },
                    if json { &empty } else { &field },
                    env,
                    tainted,
                    json_taints,
                    explicit,
                    &mut env_warnings,
                    &mut applied_json_patches,
                    &mut assumed_json_patch_targets,
                    svc_id,
                    &base_svc_tctx,
                    trace.as_deref_mut(),
                )
                .map_err(|err| err.with_detail("field", scope.into()))?;
            }
            continue;
        }
        if step.is_some() {
            // Resolve only the selected environment; no service inheritance.
            let mut svc_env = env_resolved.clone();
            let mut svc_tainted = BTreeSet::new();
            let mut svc_explicit_keys = base_explicit_keys.clone();
            if base_svc.scope != ServiceScope::Run {
                // A shared provider must not inherit the first consumer's run-scoped
                // or unrelated endpoint variables. Bind dependencies explicitly via env.
                let scope = base_svc.scope;
                let svc_uses_proxy_https = config.routing.enabled
                    && effective_https
                    && service_routes
                        .get(svc_id)
                        .and_then(|r| r.as_ref())
                        .is_some_and(|spec| spec.mode == RouteMode::Proxy);
                svc_env.retain(|key, _| {
                    !runtree_env.contains_key(key)
                        || key == "RUNTREE_PROJECT"
                        || (svc_uses_proxy_https
                            && matches!(
                                key.as_str(),
                                "RUNTREE_ROUTING_CA_CERT" | "RUNTREE_ROUTING_CA_BUNDLE"
                            ))
                        || (scope == ServiceScope::Worktree && key == "RUNTREE_WORKTREE_DATA_DIR")
                });
            }
            let mut svc_missing_files = Vec::new();
            let mut svc_missing_templates = BTreeMap::new();
            svc_env.insert("RUNTREE_ENV".into(), selected_env.clone());
            if let Some(t) = trace.as_deref_mut() {
                t.base(svc_id, &svc_scope, svc_env.keys());
            }
            let file_error = |err, scope: &str| {
                with_resolution_context(
                    err,
                    worktree,
                    env_name,
                    Some(svc_id),
                    &format!("{scope}.envFiles"),
                    "resolve",
                )
            };
            let mut files = base_svc.env_files.clone();
            for (index, file) in files.iter_mut().enumerate() {
                let path = match file {
                    EnvFileEntry::Path(p) => p,
                    EnvFileEntry::Detailed(f) => &mut f.path,
                };
                *path = interpolate_string(path, &base_svc_tctx.with_env(&svc_env, &svc_tainted))
                    .map_err(|err| {
                    err.with_detail("field", format!("{svc_scope}.envFiles[{index}]").into())
                })?;
            }
            let mut svc_unexpanded_env_files = BTreeMap::new();
            let ResolvedEnvFiles {
                vars: base_file_vars,
                missing: base_missing,
                secret_keys: file_secret_keys,
            } = resolve_env_files(
                &svc_cwd_path,
                service_base_root,
                &base_svc.dir,
                &allowed_roots,
                &files,
                options.allow_missing_required_env,
                &mut missing_required_env_files,
                &mut svc_missing_templates,
                &mut loaded_env_files,
                Some(&mut svc_unexpanded_env_files),
                preview.as_deref_mut(),
                &sensitive.borrow(),
                trace
                    .as_deref_mut()
                    .map(|t| (t, svc_id.as_str(), svc_scope.as_str())),
            )
            .map_err(|err| file_error(sensitive.borrow().redact_error(err), &svc_scope))?;
            for (k, v) in base_file_vars {
                let is_secret = file_secret_keys.contains(&k)
                    || runtree_protocol::matches_secret_pattern(&k, &base_svc.secrets);
                if is_secret {
                    svc_tainted.insert(k.clone());
                    sensitive.borrow_mut().record_secret(&v);
                } else {
                    svc_tainted.remove(&k);
                }
                svc_env.insert(k, v);
            }
            svc_missing_files.extend(base_missing);
            for (rel_f, tpl) in svc_missing_templates {
                let prefix = if base_svc.dir == "." {
                    String::new()
                } else {
                    format!("{}/", base_svc.dir.trim_end_matches('/'))
                };
                let display_rel = if svc_cwd_path.join(&tpl).is_file() {
                    (format!("{prefix}{rel_f}"), format!("{prefix}{tpl}"))
                } else {
                    (rel_f, tpl)
                };
                missing_env_templates.insert(display_rel.0, display_rel.1);
            }

            // Apply per-service `envExclude` before applying service-owned `envCommand` & explicit `env:` maps
            if !base_svc.env_exclude.is_empty() {
                if let Some(t) = trace.as_deref_mut() {
                    t.exclude(svc_id, &base_svc.env_exclude);
                }
                svc_env.retain(|k, _| !matches_env_exclude(k, &base_svc.env_exclude));
                svc_tainted.retain(|k| !matches_env_exclude(k, &base_svc.env_exclude));
                svc_explicit_keys.retain(|k| !matches_env_exclude(k, &base_svc.env_exclude));
                svc_unexpanded_env_files
                    .retain(|k, _| !matches_env_exclude(k, &base_svc.env_exclude));
            }

            // Apply envCommand after envFiles/envExclude, before explicit values.
            let env_cmd_sensitive = base_svc
                .env_command
                .as_ref()
                .is_none_or(runtree_protocol::EnvCommandConfig::is_sensitive);
            if let Some(svc_cmd_vars) = options
                .env_command_values
                .get(&env_cmd_scope_service(svc_id))
            {
                if let Some(t) = trace.as_deref_mut() {
                    for key in svc_cmd_vars.keys() {
                        t.command(svc_id, &svc_scope, key);
                    }
                }
                for (key, val) in svc_cmd_vars {
                    svc_unexpanded_env_files.remove(key);
                    if env_cmd_sensitive
                        || runtree_protocol::matches_secret_pattern(key, &base_svc.secrets)
                    {
                        svc_tainted.insert(key.clone());
                        sensitive.borrow_mut().record_secret(val);
                    } else {
                        svc_tainted.remove(key);
                    }
                    svc_env.insert(key.clone(), val.clone());
                }
            }

            // Record any pre-seeded `svc_env` or host `envPassthrough` / `inheritEnv` values explicitly declared in `secrets:`.
            if !base_svc.secrets.is_empty() {
                for (key, val) in &svc_env {
                    if runtree_protocol::matches_secret_pattern(key, &base_svc.secrets) {
                        svc_tainted.insert(key.clone());
                        sensitive.borrow_mut().record_secret(val);
                    }
                }
                for key in base_svc
                    .env_passthrough
                    .iter()
                    .chain(options.env_passthrough.iter())
                {
                    if runtree_protocol::matches_secret_pattern(key, &base_svc.secrets)
                        && let Ok(val) = std::env::var(key)
                    {
                        sensitive.borrow_mut().record_secret(&val);
                    }
                }
                if base_svc.inherit_env {
                    for (key, val) in std::env::vars() {
                        if !matches_env_exclude(&key, &base_svc.env_exclude)
                            && runtree_protocol::matches_secret_pattern(&key, &base_svc.secrets)
                        {
                            sensitive.borrow_mut().record_secret(&val);
                        }
                    }
                }
            }

            environments.insert(
                svc_id.clone(),
                PendingServiceEnv {
                    env: svc_env,
                    tainted: svc_tainted,
                    json_taints: BTreeMap::new(),
                    explicit: svc_explicit_keys,
                    missing_files: svc_missing_files,
                    runtime_notes: Vec::new(),
                    unexpanded_env_files: svc_unexpanded_env_files,
                },
            );
            continue;
        }
        let PendingServiceEnv {
            env: svc_env,
            tainted: svc_tainted,
            json_taints: svc_json_taints,
            explicit: svc_explicit_keys,
            missing_files: svc_missing_files,
            mut runtime_notes,
            unexpanded_env_files: svc_unexpanded_env_files,
        } = environments.remove(svc_id).unwrap();
        if !svc_unexpanded_env_files.is_empty() {
            let mut by_file: BTreeMap<String, Vec<String>> = BTreeMap::new();
            for (key, file_label) in svc_unexpanded_env_files {
                if !svc_explicit_keys.contains(&key)
                    && svc_env
                        .get(&key)
                        .is_some_and(|val| contains_unexpanded_shell_var(val))
                {
                    by_file.entry(file_label).or_default().push(key);
                }
            }
            for (file_label, keys) in by_file {
                config_warnings.push(format!(
                    "Service \"{svc_id}\" loaded {file_label} with unexpanded `${{VAR}}` syntax in {} — runtree loads `envFiles` as literal values; override these keys in `env:` if variable expansion is needed.",
                    keys.join(", ")
                ));
            }
        }
        let exports = service_endpoints[svc_id].exports.clone();
        let managed = !base_svc.command.trim().is_empty();
        let mut launch_overrides = BTreeMap::new();
        if managed && let Some(ref r) = route_spec {
            let (port_value, provisional_port) = match r.allocated_port.or(r.app_port) {
                Some(p) => (p.to_string(), false),
                None => (port_preview(svc_id, None), true),
            };
            let target = if r.mode == RouteMode::Direct {
                "runtree (direct route)"
            } else {
                "runtree's built-in proxy"
            };
            for (key, (effective, source, _)) in planned_route_overrides(
                &port_value,
                r.mode,
                &r.hostname,
                r.bind_host.as_deref(),
                r.port_var.as_deref(),
                r.host_var.as_deref(),
            ) {
                let configured = svc_env.get(&key).cloned();
                let provisional = provisional_port && source == "route.portVar";
                if let Some(ref static_val) = configured
                    && static_val != &effective
                {
                    let display_val = if svc_tainted.contains(&key) && !static_val.trim().is_empty()
                    {
                        runtree_protocol::REDACTED
                    } else {
                        static_val.as_str()
                    };
                    if provisional {
                        runtime_notes.push(format!(
                            "{key}={display_val} from config/.env will be overridden dynamically at runtime by {target}"
                        ));
                    } else {
                        runtime_notes.push(format!(
                            "{key}={display_val} from config/.env will be overridden at launch to {effective} by {target}"
                        ));
                    }
                }
                launch_overrides.insert(
                    key,
                    runtree_protocol::LaunchOverride {
                        configured,
                        effective,
                        source: source.into(),
                        provisional,
                    },
                );
            }
        }
        let tctx = base_svc_tctx.with_env_and_json(&svc_env, &svc_tainted, &svc_json_taints);
        let command = interpolate_probe_string(&base_svc.command, &tctx)
            .map_err(|err| err.with_detail("field", format!("{svc_scope}.command").into()))?;
        if managed && command.trim().is_empty() && !options.allow_missing_required_env {
            return Err(RuntreeError::new(
                "EMPTY_SERVICE_COMMAND",
                format!("{svc_scope}.command resolved to an empty string"),
                ExitCode::InvalidArgs,
            )
            .with_detail("service", svc_id.clone().into())
            .with_hint(
                "Check the command's inputs or use a required variable such as `${COMMAND:?}`.",
            ));
        }

        // Splits: default to [runner (60%), debug shell (40%)]
        let splits: Vec<ResolvedSplit> = if !managed {
            vec![]
        } else if let Some(ref custom_splits) = base_svc.splits {
            let has_explicit_run = custom_splits.iter().any(|s| s.run == Some(true));
            let mut built = Vec::with_capacity(custom_splits.len());
            for (idx, s) in custom_splits.iter().enumerate() {
                let run = s.run.unwrap_or(!has_explicit_run && idx == 0);
                let rel = s.dir.clone().unwrap_or_else(|| ".".to_string());
                let split_cwd = if rel == "." {
                    svc_cwd.clone()
                } else {
                    svc_cwd_path.join(&rel).to_string_lossy().to_string()
                };
                let split_cmd = match s.command.as_deref() {
                    Some(c) => Some(interpolate_probe_string(c, &tctx)?),
                    None => None,
                };
                built.push(ResolvedSplit {
                    name: s.name.clone(),
                    run,
                    command: split_cmd,
                    cwd: split_cwd,
                    relative_cwd: rel,
                    size: s.size,
                });
            }
            built
        } else {
            vec![
                ResolvedSplit {
                    name: "runner".to_string(),
                    run: true,
                    command: None,
                    cwd: svc_cwd.clone(),
                    relative_cwd: ".".to_string(),
                    size: Some(60),
                },
                ResolvedSplit {
                    name: "shell".to_string(),
                    run: false,
                    command: None,
                    cwd: svc_cwd.clone(),
                    relative_cwd: ".".to_string(),
                    size: Some(40),
                },
            ]
        };

        let depends_on = base_svc.depends_on.clone();
        let before_start = base_svc.before_start.clone();
        let after_ready = base_svc.after_ready.clone();
        let ready_cfg = base_svc.ready.as_ref();
        if let Some(r) = ready_cfg
            && !r.interpolate
            && r.command.as_deref().unwrap_or("").contains("$${")
        {
            config_warnings.push(format!(
                    "Service \"{svc_id}\" ready check sets `interpolate: false` and contains `$${{` — use `${{...}}` directly (the `$${{` escape only applies when `interpolate: true`)."
                ));
        }
        let ready = ready_cfg
            .map(|r| -> RuntreeResult<ResolvedReadyCheck> {
                let mut headers = BTreeMap::new();
                for (k, v) in &r.headers {
                    headers.insert(k.clone(), interpolate_probe_string(v, &tctx)?);
                }
                let mut response_headers = BTreeMap::new();
                for (k, v) in &r.response_headers {
                    response_headers.insert(k.clone(), interpolate_probe_string(v, &tctx)?);
                }
                let mut body_contains = Vec::new();
                if let Some(sv) = &r.body_contains {
                    for s in sv.to_vec() {
                        body_contains.push(interpolate_probe_string(&s, &tctx)?);
                    }
                }
                let mut body_not_contains = Vec::new();
                if let Some(sv) = &r.body_not_contains {
                    for s in sv.to_vec() {
                        body_not_contains.push(interpolate_probe_string(&s, &tctx)?);
                    }
                }
                let mut json = BTreeMap::new();
                for (k, v) in &r.json {
                    json.insert(k.clone(), interpolate_json_value(v, &tctx)?);
                }
                let tcp = match r.tcp.as_deref() {
                    Some(s) => Some(interpolate_probe_string(s, &tctx)?),
                    None => None,
                };
                let tcp_send = match r.tcp_send.as_deref() {
                    Some(s) if r.interpolate => Some(interpolate_probe_string(s, &tctx)?),
                    Some(s) => Some(s.to_string()),
                    None => None,
                };
                let tcp_expect = match r.tcp_expect.as_deref() {
                    Some(s) if r.interpolate => Some(interpolate_probe_string(s, &tctx)?),
                    Some(s) => Some(s.to_string()),
                    None => None,
                };
                let http = match r.http.as_deref() {
                    Some(s) => Some(interpolate_probe_string(s, &tctx)?),
                    None => None,
                };
                // Defer command interpolation when `envFrom` targets another service (resolved after loop).
                let command = match r.command.as_deref() {
                    Some(s) if r.env_from.is_some() => Some(s.to_string()),
                    Some(s) if r.interpolate => Some(interpolate_probe_string(s, &tctx)?),
                    Some(s) => Some(s.to_string()),
                    None => None,
                };
                let ready_cwd = r.dir.as_deref().map(|d| {
                    if d == "." {
                        service_base_root.to_string_lossy().to_string()
                    } else {
                        service_base_root.join(d).to_string_lossy().to_string()
                    }
                });
                Ok(ResolvedReadyCheck {
                    tcp,
                    tcp_send,
                    tcp_expect,
                    http,
                    headers,
                    response_headers,
                    body_contains,
                    body_not_contains,
                    json,
                    command,
                    shell: r.shell.clone(),
                    cwd: ready_cwd,
                    command_env: None,
                    status: r.status,
                    timeout_ms: parse_duration_ms(&r.timeout)?,
                    interval_ms: parse_duration_ms(&r.interval)?,
                })
            })
            .transpose()?;

        let health_cfg = base_svc.health.as_ref();
        let mut health_inherits_ready = false;
        let mut health = match health_cfg {
            None | Some(ServiceHealthConfig::Enabled(false)) => None,
            Some(ServiceHealthConfig::Enabled(true)) => {
                health_inherits_ready = true;
                ready.as_ref().map(|r| ResolvedHealthCheck {
                    tcp: r.tcp.clone(),
                    tcp_send: r.tcp_send.clone(),
                    tcp_expect: r.tcp_expect.clone(),
                    http: r.http.clone(),
                    headers: r.headers.clone(),
                    response_headers: r.response_headers.clone(),
                    body_contains: r.body_contains.clone(),
                    body_not_contains: r.body_not_contains.clone(),
                    json: r.json.clone(),
                    command: r.command.clone(),
                    shell: r.shell.clone(),
                    cwd: r.cwd.clone(),
                    command_env: r.command_env.clone(),
                    status: r.status,
                    interval_ms: 30_000,
                    timeout_ms: 5_000,
                    failures: 3,
                    action: HealthAction::Warn,
                    startup_grace_ms: r.timeout_ms,
                    loopback_rewrites: Vec::new(),
                })
            }
            Some(ServiceHealthConfig::Detailed(h)) => {
                let interval_ms = parse_duration_ms(&h.interval)?;
                let timeout_ms = parse_duration_ms(&h.timeout)?;
                let startup_grace_ms = ready.as_ref().map(|r| r.timeout_ms).unwrap_or(0);
                if !h.has_explicit_probe() {
                    health_inherits_ready = true;
                    ready.as_ref().map(|r| ResolvedHealthCheck {
                        tcp: r.tcp.clone(),
                        tcp_send: r.tcp_send.clone(),
                        tcp_expect: r.tcp_expect.clone(),
                        http: r.http.clone(),
                        headers: r.headers.clone(),
                        response_headers: r.response_headers.clone(),
                        body_contains: r.body_contains.clone(),
                        body_not_contains: r.body_not_contains.clone(),
                        json: r.json.clone(),
                        command: r.command.clone(),
                        shell: r.shell.clone(),
                        cwd: r.cwd.clone(),
                        command_env: r.command_env.clone(),
                        status: r.status,
                        interval_ms,
                        timeout_ms,
                        failures: h.failures,
                        action: h.action,
                        startup_grace_ms,
                        loopback_rewrites: Vec::new(),
                    })
                } else {
                    if !h.interpolate && h.command.as_deref().unwrap_or("").contains("$${") {
                        config_warnings.push(format!(
                            "Service \"{svc_id}\" health check sets `interpolate: false` and contains `$${{` — use `${{...}}` directly (the `$${{` escape only applies when `interpolate: true`)."
                        ));
                    }
                    let mut headers = BTreeMap::new();
                    for (k, v) in &h.headers {
                        headers.insert(k.clone(), interpolate_probe_string(v, &tctx)?);
                    }
                    let mut response_headers = BTreeMap::new();
                    for (k, v) in &h.response_headers {
                        response_headers.insert(k.clone(), interpolate_probe_string(v, &tctx)?);
                    }
                    let mut body_contains = Vec::new();
                    if let Some(sv) = &h.body_contains {
                        for s in sv.to_vec() {
                            body_contains.push(interpolate_probe_string(&s, &tctx)?);
                        }
                    }
                    let mut body_not_contains = Vec::new();
                    if let Some(sv) = &h.body_not_contains {
                        for s in sv.to_vec() {
                            body_not_contains.push(interpolate_probe_string(&s, &tctx)?);
                        }
                    }
                    let mut json = BTreeMap::new();
                    for (k, v) in &h.json {
                        json.insert(k.clone(), interpolate_json_value(v, &tctx)?);
                    }
                    let tcp = match h.tcp.as_deref() {
                        Some(s) => Some(interpolate_probe_string(s, &tctx)?),
                        None => None,
                    };
                    let tcp_send = match h.tcp_send.as_deref() {
                        Some(s) if h.interpolate => Some(interpolate_probe_string(s, &tctx)?),
                        Some(s) => Some(s.to_string()),
                        None => None,
                    };
                    let tcp_expect = match h.tcp_expect.as_deref() {
                        Some(s) if h.interpolate => Some(interpolate_probe_string(s, &tctx)?),
                        Some(s) => Some(s.to_string()),
                        None => None,
                    };
                    let http = match h.http.as_deref() {
                        Some(s) => Some(interpolate_probe_string(s, &tctx)?),
                        None => None,
                    };
                    let command = match h.command.as_deref() {
                        Some(s) if h.env_from.is_some() => Some(s.to_string()),
                        Some(s) if h.interpolate => Some(interpolate_probe_string(s, &tctx)?),
                        Some(s) => Some(s.to_string()),
                        None => None,
                    };
                    let health_cwd = h.dir.as_deref().map(|d| {
                        if d == "." {
                            service_base_root.to_string_lossy().to_string()
                        } else {
                            service_base_root.join(d).to_string_lossy().to_string()
                        }
                    });
                    if let Some(ref env_from) = h.env_from {
                        pending_health_env_from.push((
                            resolved_services.len(),
                            env_from.clone(),
                            h.command.clone(),
                            h.interpolate,
                        ));
                    }
                    Some(ResolvedHealthCheck {
                        tcp,
                        tcp_send,
                        tcp_expect,
                        http,
                        headers,
                        response_headers,
                        body_contains,
                        body_not_contains,
                        json,
                        command,
                        shell: h.shell.clone(),
                        cwd: health_cwd,
                        command_env: None,
                        status: h.status,
                        interval_ms,
                        timeout_ms,
                        failures: h.failures,
                        action: h.action,
                        startup_grace_ms,
                        loopback_rewrites: Vec::new(),
                    })
                }
            }
        };
        if let Some(ref mut h) = health
            && let Some(ref raw_url) = h.http
        {
            // Scope rewrites to the origins relevant to this health URL so shared-service
            // launch fingerprints remain independent of unrelated run-scoped services.
            let parsed_origin = url::Url::parse(raw_url)
                .ok()
                .map(|u| u.origin().ascii_serialization());
            h.loopback_rewrites = deployment_loopback_rewrites
                .iter()
                .filter(|rw| {
                    if let Some(ref origin) = parsed_origin {
                        origin.eq_ignore_ascii_case(&rw.public_origin)
                    } else {
                        raw_url
                            .get(..rw.public_origin.len())
                            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(&rw.public_origin))
                            && raw_url.get(rw.public_origin.len()..).is_some_and(|rest| {
                                rest.is_empty() || rest.starts_with('/') || rest.starts_with('?')
                            })
                    }
                })
                .cloned()
                .collect();
        }

        if let Some(r) = ready_cfg
            && let Some(ref env_from) = r.env_from
        {
            pending_ready_env_from.push((
                resolved_services.len(),
                env_from.clone(),
                r.command.clone(),
                r.interpolate,
                health_inherits_ready,
            ));
        }

        let detect = base_svc.detect.as_ref().map(|d| ResolvedDetectRule {
            port: d.port,
            process: d.process.clone(),
            match_cwd: d
                .match_cwd
                .unwrap_or(base_svc.scope != ServiceScope::Repository || d.port.is_none()),
        });

        if detect
            .as_ref()
            .is_some_and(|d| d.process.is_some() && d.port.is_none() && !d.match_cwd)
        {
            detect_warnings.push(format!(
                "Service \"{svc_id}\" matches processes across all directories without a port constraint."
            ));
        }

        let merged_link_defs = &base_svc.links;
        let mut svc_links = Vec::new();
        let endpoint = base_svc
            .url
            .as_ref()
            .and(svc_ep)
            .and_then(|e| e.url.as_ref());
        if let Some(url) = endpoint
            && !merged_link_defs.contains_key(svc_id)
        {
            let link = ResolvedLink {
                id: svc_id.clone(),
                label: format!("{svc_id} ({selected_env})"),
                url: url.clone(),
                app: resolve_preferred_app(url, None, config.open.as_ref()),
                service_id: Some(svc_id.clone()),
            };
            svc_links.push(link.clone());
            raw_links.push((svc_id.clone(), link));
        }
        if let Some(ref r) = route_spec
            && r.link
            && !merged_link_defs.contains_key(svc_id)
        {
            let first_mount = if r.path.is_none() {
                r.paths.first().map(String::as_str).filter(|p| *p != "/")
            } else {
                None
            };
            let link_url = match first_mount {
                Some(p) => format!("{}{}", r.url, p),
                None => r.url.clone(),
            };
            let display_path = r.path.as_deref().or(first_mount);
            let link_label = match display_path {
                Some(p) => format!("{svc_id} ({}{p})", r.hostname),
                None => format!("{svc_id} ({})", r.hostname),
            };
            let auto_app = resolve_preferred_app(&link_url, None, config.open.as_ref());
            let auto_link = ResolvedLink {
                id: svc_id.clone(),
                label: link_label,
                url: link_url,
                app: auto_app,
                service_id: Some(svc_id.clone()),
            };
            svc_links.push(auto_link.clone());
            raw_links.push((svc_id.clone(), auto_link));
        }
        for (link_id, target) in merged_link_defs {
            let resolved =
                resolve_link_target(link_id, target, Some(svc_id), config.open.as_ref(), &tctx)?;
            svc_links.push(resolved.clone());
            raw_links.push((svc_id.clone(), resolved));
        }

        let logs = base_svc
            .logs
            .as_ref()
            .map(|l| -> RuntreeResult<ResolvedServiceLogs> {
                if !l.interpolate()
                    && (l.command().unwrap_or("").contains("$${")
                        || l.stream().unwrap_or("").contains("$${"))
                {
                    config_warnings.push(format!(
                        "Service \"{svc_id}\" logs sets `interpolate: false` and contains `$${{` — use `${{...}}` directly (the `$${{` escape only applies when `interpolate: true`)."
                    ));
                }
                let command = match l.command() {
                    Some(s) if l.interpolate() => Some(
                        interpolate_probe_string(s, &tctx).map_err(|err| {
                            err.with_detail("field", format!("{svc_scope}.logs.command").into())
                        })?,
                    ),
                    Some(s) => Some(s.to_string()),
                    None => None,
                };
                let stream = match l.stream() {
                    Some(s) if l.interpolate() => Some(
                        interpolate_probe_string(s, &tctx).map_err(|err| {
                            err.with_detail("field", format!("{svc_scope}.logs.stream").into())
                        })?,
                    ),
                    Some(s) => Some(s.to_string()),
                    None => None,
                };
                let logs_cwd = match l.dir() {
                    Some(d) if d.trim() == "." => service_base_root.to_string_lossy().to_string(),
                    Some(d) => service_base_root.join(d.trim()).to_string_lossy().to_string(),
                    None => svc_cwd.clone(),
                };
                Ok(ResolvedServiceLogs {
                    command,
                    stream,
                    shell: l.shell().map(str::to_string),
                    cwd: logs_cwd,
                    timeout_ms: parse_duration_ms(l.timeout())?,
                    hint: l.hint().map(str::to_string),
                })
            })
            .transpose()?;

        let stop_timeout_ms = parse_duration_ms(&base_svc.stop_timeout)?;
        let restart = base_svc.restart;
        let max_restarts = base_svc.max_restarts;
        resolved_services.push(ResolvedService {
            id: svc_id.clone(),
            environment: selected_env.clone(),
            endpoint: endpoint.cloned(),
            managed,
            logs,
            exports,
            export_taint: service_export_taint
                .get(svc_id)
                .cloned()
                .unwrap_or_default(),
            dir: base_svc.dir.clone(),
            cwd: svc_cwd,
            command,
            scope: base_svc.scope,
            layout: base_svc.layout,
            splits,
            depends_on,
            before_start,
            after_ready,
            before_stop: base_svc.before_stop.clone(),
            after_stop: base_svc.after_stop.clone(),
            stdio: runtime_env.stdio_override.unwrap_or(base_svc.stdio),
            limits: base_svc
                .limits
                .as_ref()
                .map(|l| {
                    runtree_protocol::parse_byte_size(&l.max_memory).map(|max_memory_bytes| {
                        runtree_protocol::ResolvedServiceLimits {
                            max_memory_bytes,
                            action: l.action,
                        }
                    })
                })
                .transpose()?,
            route: route_spec,
            named_ports: service_named_ports.remove(svc_id).unwrap_or_default(),
            allocated_ports: service_alloc_ports.remove(svc_id).unwrap_or_default(),
            env: svc_env,
            tainted_env_keys: svc_tainted,
            json_taints: svc_json_taints,
            secret_patterns: base_svc.secrets.clone(),
            explicit_env_keys: svc_explicit_keys,
            env_passthrough: base_svc.env_passthrough.clone(),
            env_exclude: base_svc.env_exclude.clone(),
            inherit_env: base_svc.inherit_env,
            ready,
            health,
            detect,
            links: svc_links,
            stop_signal: base_svc.stop_signal,
            stop_timeout_ms,
            restart,
            max_restarts,
            launch_overrides,
            runtime_notes,
            missing_env_files: svc_missing_files,
        });
    }

    // Post-pass: resolve `ready.envFrom` (and inherited `health`) after all services' environments are available
    for (svc_idx, env_from_id, raw_cmd_opt, should_interpolate, mirror_to_health) in
        pending_ready_env_from
    {
        let mut merged_env = resolved_services[svc_idx].env.clone();
        let mut merged_tainted = resolved_services[svc_idx].tainted_env_keys.clone();
        let mut merged_json_taints = resolved_services[svc_idx].json_taints.clone();
        let mut merged_secrets = resolved_services[svc_idx].secret_patterns.clone();
        if let Some(target_svc) = resolved_services.iter().find(|s| s.id == env_from_id) {
            for (k, v) in &target_svc.env {
                merged_env.insert(k.clone(), v.clone());
                if target_svc.tainted_env_keys.contains(k) {
                    merged_tainted.insert(k.clone());
                } else {
                    merged_tainted.remove(k);
                }
                if let Some(jt) = target_svc.json_taints.get(k) {
                    merged_json_taints.insert(k.clone(), jt.clone());
                } else {
                    merged_json_taints.remove(k);
                }
            }
            merged_secrets.extend(target_svc.secret_patterns.iter().cloned());
        }
        let src_ep = service_endpoints
            .get(&env_from_id)
            .or_else(|| service_endpoints.get(&resolved_services[svc_idx].id));
        let rendered_cmd = match raw_cmd_opt {
            Some(ref raw) if should_interpolate => {
                let r_tctx = TemplateCtx {
                    contexts,
                    sensitive: &sensitive,
                    project: &config.project,
                    run_id: &run_id,
                    run_dir: run_dir_ref,
                    service_id: Some(env_from_id.as_str()),
                    scope: &format!("services.{}.ready", resolved_services[svc_idx].id),
                    worktree,
                    worktree_data_dir: worktree_data_dir_ref,
                    worktree_db_slug: &wt_db_slug,
                    worktree_slot: &wt_slot_str,
                    env_name,
                    service_origin: src_ep.and_then(|e| e.origin.as_deref()),
                    service_ws_origin: src_ep.and_then(|e| e.ws_origin.as_deref()),
                    service_url: src_ep.and_then(|e| e.url.as_deref()),
                    service_local_url: src_ep.and_then(|e| e.local_url.as_deref()),
                    service_public_url: src_ep.and_then(|e| e.public_url.as_deref()),
                    service_hostname: src_ep.and_then(|e| e.hostname.as_deref()),
                    service_port: src_ep.and_then(|e| e.port.as_deref()),
                    service_internal_url: src_ep.and_then(|e| e.internal_url.as_deref()),
                    service_ports: src_ep.map(|e| &e.ports),
                    service_endpoints: &service_endpoints,
                    env_map: &merged_env,
                    env_tainted: &merged_tainted,
                    env_json_taints: Some(&merged_json_taints),
                    secret_patterns: &merged_secrets,
                    service_export_taint: &service_export_taint,
                    taint_flag: None,
                    missing_required_vars: missing_vars_sink,
                };
                Some(interpolate_probe_string(raw, &r_tctx)?)
            }
            other => other,
        };
        if let Some(ref mut r) = resolved_services[svc_idx].ready {
            r.command = rendered_cmd.clone();
            r.command_env = Some(merged_env.clone());
        }
        if mirror_to_health && let Some(ref mut h) = resolved_services[svc_idx].health {
            h.command = rendered_cmd;
            h.command_env = Some(merged_env);
        }
    }

    // Post-pass: resolve explicit `health.envFrom`
    for (svc_idx, env_from_id, raw_cmd_opt, should_interpolate) in pending_health_env_from {
        let mut merged_env = resolved_services[svc_idx].env.clone();
        let mut merged_tainted = resolved_services[svc_idx].tainted_env_keys.clone();
        let mut merged_json_taints = resolved_services[svc_idx].json_taints.clone();
        let mut merged_secrets = resolved_services[svc_idx].secret_patterns.clone();
        if let Some(target_svc) = resolved_services.iter().find(|s| s.id == env_from_id) {
            for (k, v) in &target_svc.env {
                merged_env.insert(k.clone(), v.clone());
                if target_svc.tainted_env_keys.contains(k) {
                    merged_tainted.insert(k.clone());
                } else {
                    merged_tainted.remove(k);
                }
                if let Some(jt) = target_svc.json_taints.get(k) {
                    merged_json_taints.insert(k.clone(), jt.clone());
                } else {
                    merged_json_taints.remove(k);
                }
            }
            merged_secrets.extend(target_svc.secret_patterns.iter().cloned());
        }
        let src_ep = service_endpoints
            .get(&env_from_id)
            .or_else(|| service_endpoints.get(&resolved_services[svc_idx].id));
        let rendered_cmd = match raw_cmd_opt {
            Some(ref raw) if should_interpolate => {
                let r_tctx = TemplateCtx {
                    contexts,
                    sensitive: &sensitive,
                    project: &config.project,
                    run_id: &run_id,
                    run_dir: run_dir_ref,
                    service_id: Some(env_from_id.as_str()),
                    scope: &format!("services.{}.health", resolved_services[svc_idx].id),
                    worktree,
                    worktree_data_dir: worktree_data_dir_ref,
                    worktree_db_slug: &wt_db_slug,
                    worktree_slot: &wt_slot_str,
                    env_name,
                    service_origin: src_ep.and_then(|e| e.origin.as_deref()),
                    service_ws_origin: src_ep.and_then(|e| e.ws_origin.as_deref()),
                    service_url: src_ep.and_then(|e| e.url.as_deref()),
                    service_local_url: src_ep.and_then(|e| e.local_url.as_deref()),
                    service_public_url: src_ep.and_then(|e| e.public_url.as_deref()),
                    service_hostname: src_ep.and_then(|e| e.hostname.as_deref()),
                    service_port: src_ep.and_then(|e| e.port.as_deref()),
                    service_internal_url: src_ep.and_then(|e| e.internal_url.as_deref()),
                    service_ports: src_ep.map(|e| &e.ports),
                    service_endpoints: &service_endpoints,
                    env_map: &merged_env,
                    env_tainted: &merged_tainted,
                    env_json_taints: Some(&merged_json_taints),
                    secret_patterns: &merged_secrets,
                    service_export_taint: &service_export_taint,
                    taint_flag: None,
                    missing_required_vars: missing_vars_sink,
                };
                Some(interpolate_probe_string(raw, &r_tctx)?)
            }
            other => other,
        };
        if let Some(ref mut h) = resolved_services[svc_idx].health {
            h.command = rendered_cmd;
            h.command_env = Some(merged_env);
        }
    }

    resolved_services.sort_by_key(|s| ordered_ids.iter().position(|id| id == &s.id));

    // Detect & auto-namespace colliding link IDs
    let mut id_counts: BTreeMap<String, usize> = BTreeMap::new();
    for (_, link) in &raw_links {
        *id_counts.entry(link.id.clone()).or_insert(0) += 1;
    }

    let mut deduped_links = Vec::new();
    let mut link_warnings = Vec::new();
    let mut warned_ids = BTreeSet::new();
    for (owner_prefix, mut link) in raw_links {
        if id_counts.get(&link.id).copied().unwrap_or(0) > 1 {
            let orig_id = link.id.clone();
            let namespaced = format!("{owner_prefix}.{orig_id}");
            if warned_ids.insert(orig_id.clone()) {
                link_warnings.push(format!(
                    "Duplicate link id \"{orig_id}\" detected across services/environments; auto-namespaced (e.g. \"{namespaced}\")."
                ));
            }
            link.id = namespaced;
        }
        deduped_links.push(link);
    }

    // Merge root `verify:` and environment-specific `verify:` smoke checks
    let mut merged_verify: BTreeMap<String, (String, VerifyCheckConfig)> = BTreeMap::new();
    let mut check_owners = BTreeMap::new();
    for (id, chk) in &config.verify {
        // A project check must never pull in additional services. Keep typos
        // visible: only a known, unselected provider can make a check inapplicable.
        let referenced = crate::composition::check_services(chk);
        if let Some(unknown) = referenced
            .iter()
            .find(|s| !config.services.contains_key(*s))
        {
            return Err(RuntreeError::new(
                "SERVICE_NOT_FOUND",
                format!("verify.{id} references unknown service `{unknown}`"),
                ExitCode::InvalidArgs,
            )
            .with_hint("Check the service IDs in the project's verify checks."));
        }
        if let Some(absent) = referenced
            .iter()
            .find(|s| !selection.selections.contains_key(*s))
        {
            config_warnings.push(format!("Skipped verify.{id}: `{absent}` is not selected."));
            continue;
        }
        merged_verify.insert(id.clone(), (format!("verify.{id}"), chk.clone()));
    }
    for svc in &resolved_services {
        for (id, chk) in &selection.environment(&config.services, &svc.id).verify {
            let mut check = chk.clone();
            check.env_from.get_or_insert_with(|| svc.id.clone());
            let key = format!("{}.{id}", svc.id);
            check_owners.insert(key.clone(), svc.id.clone());
            let path = format!(
                "services.{}.environments.{}.verify.{id}",
                svc.id, svc.environment
            );
            if merged_verify.insert(key.clone(), (path, check)).is_some() {
                return Err(RuntreeError::new(
                    "DUPLICATE_VERIFY_CHECK",
                    format!("More than one selected verification check resolves to `{key}`"),
                    ExitCode::InvalidArgs,
                )
                .with_detail("check", key.into())
                .with_hint("Rename a check so the project and service check IDs are distinct."));
            }
        }
    }
    let mut resolved_verify = Vec::with_capacity(merged_verify.len());
    for (check_id, (config_path, chk)) in merged_verify {
        let mut related_services =
            crate::composition::check_related_services(&chk, &selection.selections);
        related_services.extend(check_owners.remove(&check_id));
        let mut chk_env = env_resolved.clone();
        let mut chk_tainted = BTreeSet::new();
        let mut chk_secrets = Vec::new();
        let mut chk_json_taints = BTreeMap::new();
        let mut src_ep: Option<&ServiceEndpointRef> = None;
        if let Some(ref env_from) = chk.env_from {
            if let Some(svc) = resolved_services.iter().find(|s| &s.id == env_from) {
                chk_env.extend(svc.env.clone());
                chk_tainted.extend(svc.tainted_env_keys.iter().cloned());
                chk_json_taints.extend(svc.json_taints.clone());
                chk_secrets.extend(svc.secret_patterns.iter().cloned());
            }
            src_ep = service_endpoints.get(env_from);
        }
        let chk_tctx = TemplateCtx {
            contexts,
            sensitive: &sensitive,
            project: &config.project,
            run_id: &run_id,
            run_dir: run_dir_ref,
            scope: &config_path,
            service_id: chk.env_from.as_deref(),
            worktree,
            worktree_data_dir: worktree_data_dir_ref,
            worktree_db_slug: &wt_db_slug,
            worktree_slot: &wt_slot_str,
            env_name,
            service_origin: src_ep.and_then(|e| e.origin.as_deref()),
            service_ws_origin: src_ep.and_then(|e| e.ws_origin.as_deref()),
            service_url: src_ep.and_then(|e| e.url.as_deref()),
            service_local_url: src_ep.and_then(|e| e.local_url.as_deref()),
            service_public_url: src_ep.and_then(|e| e.public_url.as_deref()),
            service_hostname: src_ep.and_then(|e| e.hostname.as_deref()),
            service_port: src_ep.and_then(|e| e.port.as_deref()),
            service_internal_url: src_ep.and_then(|e| e.internal_url.as_deref()),
            service_ports: src_ep.map(|e| &e.ports),
            service_endpoints: &service_endpoints,
            env_map: &chk_env,
            env_tainted: &chk_tainted,
            env_json_taints: Some(&chk_json_taints),
            secret_patterns: &chk_secrets,
            service_export_taint: &service_export_taint,
            taint_flag: None,
            missing_required_vars: missing_vars_sink,
        };
        if !chk.interpolate && chk.command.as_deref().unwrap_or("").contains("$${") {
            config_warnings.push(format!(
                "Verify check \"{check_id}\" sets `interpolate: false` and contains `$${{` — use `${{...}}` directly (the `$${{` escape only applies when `interpolate: true`)."
            ));
        }
        let chk_cwd = if chk.dir == "." {
            wt_path.to_path_buf()
        } else {
            wt_path.join(&chk.dir)
        };
        let mut headers = BTreeMap::new();
        for (k, v) in &chk.headers {
            headers.insert(k.clone(), interpolate_probe_string(v, &chk_tctx)?);
        }
        let mut response_headers = BTreeMap::new();
        for (k, v) in &chk.response_headers {
            response_headers.insert(k.clone(), interpolate_probe_string(v, &chk_tctx)?);
        }
        let (body, body_is_json) = match &chk.body {
            None => (None, false),
            Some(serde_json::Value::String(s)) => {
                let rendered = if chk.interpolate {
                    interpolate_probe_string(s, &chk_tctx)?
                } else {
                    s.clone()
                };
                (Some(rendered), false)
            }
            Some(val) => {
                let rendered_val = if chk.interpolate {
                    interpolate_json_value(val, &chk_tctx)?
                } else {
                    val.clone()
                };
                let serialized = serde_json::to_string(&rendered_val).unwrap_or_default();
                (Some(serialized), true)
            }
        };
        let mut body_contains = Vec::new();
        if let Some(sv) = &chk.body_contains {
            for s in sv.to_vec() {
                body_contains.push(interpolate_probe_string(&s, &chk_tctx)?);
            }
        }
        let mut body_not_contains = Vec::new();
        if let Some(sv) = &chk.body_not_contains {
            for s in sv.to_vec() {
                body_not_contains.push(interpolate_probe_string(&s, &chk_tctx)?);
            }
        }
        let mut json = BTreeMap::new();
        for (k, v) in &chk.json {
            json.insert(k.clone(), interpolate_json_value(v, &chk_tctx)?);
        }
        let command = match chk.command.as_deref() {
            Some(s) if chk.interpolate => Some(interpolate_probe_string(s, &chk_tctx)?),
            Some(s) => Some(s.to_string()),
            None => None,
        };
        let http = match chk.http.as_deref() {
            Some(s) => Some(interpolate_probe_string(s, &chk_tctx)?),
            None => None,
        };
        resolved_verify.push(ResolvedVerifyCheck {
            related_services,
            id: check_id,
            config_path,
            description: chk.description.clone(),
            http,
            method: chk.method.trim().to_ascii_uppercase(),
            headers,
            response_headers,
            body,
            body_is_json,
            status: chk.status,
            body_contains,
            body_not_contains,
            json,
            command,
            shell: chk.shell.clone(),
            cwd: chk_cwd.to_string_lossy().to_string(),
            env: chk_env,
            timeout_ms: parse_duration_ms(&chk.timeout)?,
        });
    }

    let missing_required_env_vars: Vec<String> = missing_required_vars_cell
        .into_inner()
        .into_iter()
        .collect();

    if let Some(t) = trace {
        t.finish(&graph.published, &buffers);
    }
    Ok(ResolvedDeployment {
        sensitive: sensitive.into_inner(),
        project: config.project.clone(),
        repo_root: repo_root.to_string(),
        worktree: worktree.clone(),
        env_name: env_name.to_string(),
        preset: selection.preset,
        confirm: !selection.protected.is_empty(),
        deployment_id: run_id,
        shared_deployment_id: make_shared_deployment_id(&config.project, env_name),
        services: resolved_services,
        verify: resolved_verify,
        links: deduped_links,
        link_warnings,
        env_warnings,
        detect_warnings,
        config_warnings,
        runtree_env,
        env: env_resolved,
        missing_env_files: Vec::new(),
        missing_env_templates,
        missing_required_env_files: missing_required_env_files.into_iter().collect(),
        missing_required_env_vars,
        missing_env_commands: options.missing_env_commands.clone(),
        loaded_env_files: loaded_env_files.into_iter().collect(),
        assumed_json_patch_targets,
        applied_json_patches,
        proxy_url,
        proxy_ca_cert,
        routing_enabled: config.routing.enabled,
        routing_https: effective_https,
        routing_port: effective_proxy_port,
        routing_bind: runtime_env.effective_bind,
        routing_tld: config.routing.tld.clone(),
        routing_public_url: runtime_env.public_url,
        routing_public_domain: runtime_env.public_domain,
        routing_cert: resolved_routing_cert,
        routing_key: resolved_routing_key,
        routing_ca_bundle,
        run_dir: run_dir_str,
        worktree_data_dir: worktree_data_dir_str,
    })
}
