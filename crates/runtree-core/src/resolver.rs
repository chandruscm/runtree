use regex::Regex;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;

use runtree_protocol::{
    EnvFileEntry, ExitCode, HealthAction, LinkTarget, OpenPreferencesConfig, PaneInfo, PaneKind,
    ResolvedDeployment, ResolvedDetectRule, ResolvedExec, ResolvedHealthCheck, ResolvedLink,
    ResolvedReadyCheck, ResolvedRouteSpec, ResolvedService, ResolvedSplit, ResolvedTask,
    ResolvedVerifyCheck, RouteInfo, RouteMode, RouteProtocol, RuntreeConfig, RuntreeError,
    RuntreeResult, ServiceConfig, ServiceHealthConfig, ServiceRouteConfig, ServiceScope,
    VerifyCheckConfig, WorktreeInfo, parse_duration_ms,
};

use crate::cloud::detect_runtime_environment;
use crate::config::load_dotenv_file;
use crate::opener::resolve_preferred_app;
use crate::paths::{ca_cert_path, expand_tilde_path};
use crate::state::get_or_assign_worktree_slot;
use crate::worktrees::{WorktreeHydrateResult, db_slug, slugify};

static SHELL_VAR_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\$\{([A-Za-z_][A-Za-z0-9_]*)(?:(:[-?])([^}]*))?\}").expect("valid shell var regex")
});
static TEMPLATE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\{\{\s*([^}]+?)\s*\}\}").expect("valid template regex"));

static PORT_PREVIEW_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"<[a-zA-Z0-9][a-zA-Z0-9._-]*-port>").expect("valid symbolic port regex")
});

pub(crate) fn port_preview(service: &str, name: Option<&str>) -> String {
    match name {
        Some(name) => format!("<{service}-{name}-port>"),
        None => format!("<{service}-port>"),
    }
}

/// Includes the legacy `<allocated-port>` spelling in links from older daemons.
pub fn contains_unallocated_port(value: &str) -> bool {
    PORT_PREVIEW_RE.is_match(value)
}

/// Extracts currently allocated HTTP/direct route ports and named TCP ports from live daemon
/// `panes` and `routes` for a single `(repo_root, worktree_slug, env_name)` deployment,
/// respecting `ServiceScope::Shared` vs `ServiceScope::Worktree`.
pub fn extract_live_allocated_ports(
    config: &RuntreeConfig,
    repo_root: &str,
    worktree_slug: &str,
    env_name: &str,
    panes: &[PaneInfo],
    routes: &[RouteInfo],
) -> (BTreeMap<String, u16>, BTreeMap<(String, String), u16>) {
    let mut route_ports = BTreeMap::new();
    let mut named_ports = BTreeMap::new();

    for r in routes {
        if r.repo_root != repo_root || r.env_name != env_name {
            continue;
        }
        let is_shared = config
            .services
            .get(&r.service_id)
            .map(|s| s.scope == ServiceScope::Shared)
            .unwrap_or(false);
        if is_shared || r.worktree_slug == worktree_slug {
            route_ports.entry(r.service_id.clone()).or_insert(r.target_port);
        }
    }

    for p in panes {
        if !p.running
            || p.kind != PaneKind::Runner
            || p.repo_root != repo_root
            || p.env_name != env_name
        {
            continue;
        }
        let is_shared = config
            .services
            .get(&p.service_id)
            .map(|s| s.scope == ServiceScope::Shared)
            .unwrap_or(false);
        if is_shared || p.worktree_slug == worktree_slug {
            if let Some(rp) = p.route_port {
                route_ports.entry(p.service_id.clone()).or_insert(rp);
            }
            for (pname, port) in &p.allocated_ports {
                named_ports
                    .entry((p.service_id.clone(), pname.clone()))
                    .or_insert(*port);
            }
        }
    }

    (route_ports, named_ports)
}

/// Apply the final route overrides and return the bind host for framework flags.
/// A direct hostVar alone exports the hostname without forcing an interface.
pub fn apply_route_environment<'a>(
    env: &mut BTreeMap<String, String>,
    port: u16,
    mode: RouteMode,
    hostname: &str,
    bind_host: Option<&'a str>,
    port_var: Option<&str>,
    host_var: Option<&str>,
) -> Option<&'a str> {
    env.insert(port_var.unwrap_or("PORT").to_string(), port.to_string());
    let bind = match mode {
        RouteMode::Proxy => Some(bind_host.unwrap_or("127.0.0.1")),
        RouteMode::Direct => bind_host,
    };
    if let Some(host) = bind {
        env.insert(host_var.unwrap_or("HOST").to_string(), host.to_string());
    } else if let Some(key) = host_var {
        env.insert(key.to_string(), hostname.to_string());
    }
    bind
}

pub const ENV_CMD_SCOPE_ROOT: &str = "root";

pub fn env_cmd_scope_env(env_name: &str) -> String {
    format!("env:{env_name}")
}

pub fn env_cmd_scope_service(svc_id: &str) -> String {
    format!("service:{svc_id}")
}

pub fn env_cmd_scope_override(env_name: &str, svc_id: &str) -> String {
    format!("override:{env_name}:{svc_id}")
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
    err.message.push_str(&format!(" ({}@{env}, {scope})", worktree.slug));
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
    /// Pre-evaluated `envCommand:` outputs keyed by scope (`"root"`, `"env:<name>"`, `"service:<id>"`, `"override:<env>:<id>"`).
    pub env_command_values: BTreeMap<String, BTreeMap<String, String>>,
    /// Scope labels of `envCommand:` entries that failed while `allow_missing_required_env` was active (or `required: false`).
    pub missing_env_commands: Vec<String>,
}

/// Returns the default environment name (marked `default: true`, or `"local"`, or first env).
pub fn get_default_env_name(config: &RuntreeConfig) -> String {
    if let Some((name, _)) = config
        .environments
        .iter()
        .find(|(_, e)| e.default == Some(true))
    {
        return name.clone();
    }
    if config.environments.contains_key("local") {
        return "local".to_string();
    }
    config
        .environments
        .keys()
        .next()
        .cloned()
        .unwrap_or_else(|| "local".to_string())
}

pub fn default_env_color(env_name: &str) -> String {
    match env_name.to_ascii_lowercase().as_str() {
        "local" | "dev" | "development" => "2E8B57".to_string(),
        "staging" | "stage" | "qa" => "D97706".to_string(),
        "prod" | "production" => "DC2626".to_string(),
        _ => "2563EB".to_string(),
    }
}

pub fn make_deployment_id(project: &str, worktree_slug: &str, env_name: &str) -> String {
    format!(
        "rt-{}-{}-{}",
        slugify(project),
        slugify(worktree_slug),
        slugify(env_name)
    )
}

pub fn make_shared_deployment_id(project: &str, env_name: &str) -> String {
    format!("rt-{}-shared-{}", slugify(project), slugify(env_name))
}

fn to_env_ident(id: &str) -> String {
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

fn normalize_route_paths(paths: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for raw in paths {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let normalized = if trimmed == "/" {
            "/".to_string()
        } else {
            let trimmed_end = trimmed.trim_end_matches('/');
            if trimmed_end.is_empty() {
                "/".to_string()
            } else {
                trimmed_end.to_string()
            }
        };
        if seen.insert(normalized.clone()) {
            out.push(normalized);
        }
    }
    out
}

fn normalize_single_path(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "/" {
        return None;
    }
    let without_trailing = trimmed.trim_end_matches('/');
    if without_trailing.is_empty() {
        None
    } else {
        Some(without_trailing.to_string())
    }
}

fn http_origin_to_ws(origin: &str) -> String {
    if let Some(rest) = origin.strip_prefix("https://") {
        format!("wss://{rest}")
    } else if let Some(rest) = origin.strip_prefix("http://") {
        format!("ws://{rest}")
    } else {
        origin.to_string()
    }
}

/// Computes the deterministic routed hostname, origin, wsOrigin & full URL for a service
/// (supporting both built-in `proxy` mode and direct app-served HTTP/HTTPS `direct` mode).
#[allow(clippy::too_many_arguments)]
pub fn compute_route_spec(
    config: &RuntreeConfig,
    service_id: &str,
    worktree: &WorktreeInfo,
    env_name: &str,
    is_default_env: bool,
    service_route: &ServiceRouteConfig,
    allocated_port: Option<u16>,
    is_default_fallback: bool,
    public_origin: Option<&str>,
) -> Option<ResolvedRouteSpec> {
    let (
        explicit_mode,
        protocol,
        direct_host,
        entry_path,
        explicit_bind_host,
        subdomain,
        explicit_name,
        paths,
        inject_flags,
        port_var,
        host_var,
        app_port,
        link,
    ) = match service_route {
        ServiceRouteConfig::Enabled(false) => return None,
        ServiceRouteConfig::Enabled(true) => (
            None, None, None, None, None, None, None, vec![], true, None, None, None, true,
        ),
        ServiceRouteConfig::Detailed(obj) => (
            obj.mode,
            obj.protocol,
            obj.host.clone(),
            obj.path.as_deref().and_then(normalize_single_path),
            obj.bind_host.clone(),
            obj.subdomain.clone(),
            obj.name.clone(),
            normalize_route_paths(&obj.paths),
            obj.inject_flags,
            obj.port_var.clone(),
            obj.host_var.clone(),
            obj.app_port,
            obj.link,
        ),
    };

    let effective_mode = explicit_mode.unwrap_or(config.routing.mode);

    if effective_mode == RouteMode::Direct {
        let https = match protocol {
            Some(RouteProtocol::Https) => true,
            Some(RouteProtocol::Http) => false,
            None => config.routing.https,
        };
        let scheme = if https { "https" } else { "http" };
        let hostname = direct_host
            .or_else(|| config.routing.host.clone())
            .unwrap_or_else(|| "localhost".to_string());
        let effective_port = app_port.or(allocated_port);
        let origin = match effective_port {
            Some(p) if (!https && p == 80) || (https && p == 443) => {
                format!("{scheme}://{hostname}")
            }
            Some(p) => format!("{scheme}://{hostname}:{p}"),
            None => format!("{scheme}://{hostname}:{}", port_preview(service_id, None)),
        };
        let ws_origin = http_origin_to_ws(&origin);
        let url = match entry_path.as_deref() {
            Some(p) => format!("{origin}{p}"),
            None => origin.clone(),
        };
        let internal_url = effective_port.map(|p| format!("{scheme}://127.0.0.1:{p}"));

        return Some(ResolvedRouteSpec {
            mode: RouteMode::Direct,
            route_name: hostname.clone(),
            hostname,
            path: entry_path,
            paths: vec![],
            origin,
            ws_origin,
            url: url.clone(),
            local_url: Some(url),
            public_url: None,
            is_default_fallback: false,
            allocated_port: effective_port,
            internal_url,
            bind_host: explicit_bind_host,
            inject_flags,
            port_var,
            host_var,
            app_port,
            https,
            proxy_port: 0,
            link,
            cookie_domain: None,
        });
    }

    if !config.routing.enabled {
        return None;
    }

    let base_name = if let Some(explicit) = explicit_name {
        explicit
    } else if let Some(sub) = subdomain {
        format!("{sub}.{}", slugify(&config.project))
    } else {
        slugify(&config.project)
    };

    let mut labels: Vec<String> = Vec::new();
    if !is_default_env {
        labels.push(slugify(env_name));
    }
    if !worktree.is_main {
        labels.push(slugify(&worktree.slug));
    }
    labels.push(base_name);

    let route_name = labels.join(".");
    let hostname = format!("{route_name}.{}", config.routing.tld);
    let https = config.routing.https;
    let proxy_port = config.routing.effective_port();
    let scheme = config.routing.scheme();
    let is_standard_port = (!https && proxy_port == 80) || (https && proxy_port == 443);
    let local_origin = if is_standard_port {
        format!("{scheme}://{hostname}")
    } else {
        format!("{scheme}://{hostname}:{proxy_port}")
    };

    let resolved_public_origin = if is_default_fallback {
        public_origin.map(|s| s.trim_end_matches('/').to_string())
    } else {
        None
    };
    let origin = resolved_public_origin
        .clone()
        .unwrap_or_else(|| local_origin.clone());
    let ws_origin = http_origin_to_ws(&origin);
    let effective_url = match entry_path.as_deref() {
        Some(p) => format!("{origin}{p}"),
        None => origin.clone(),
    };
    let local_url = match entry_path.as_deref() {
        Some(p) => format!("{local_origin}{p}"),
        None => local_origin,
    };
    let resolved_public_url = resolved_public_origin.map(|po| match entry_path.as_deref() {
        Some(p) => format!("{po}{p}"),
        None => po,
    });

    let effective_port = app_port.or(allocated_port);
    let internal_url = effective_port.map(|p| format!("http://127.0.0.1:{p}"));
    let cookie_domain = if config.routing.share_cookies {
        Some(format!("{}.{}", slugify(&config.project), config.routing.tld))
    } else {
        None
    };

    Some(ResolvedRouteSpec {
        mode: RouteMode::Proxy,
        route_name,
        hostname,
        path: entry_path,
        paths,
        origin,
        ws_origin,
        url: effective_url,
        local_url: Some(local_url),
        public_url: resolved_public_url,
        is_default_fallback,
        allocated_port: effective_port,
        internal_url,
        bind_host: explicit_bind_host.or_else(|| Some("127.0.0.1".to_string())),
        inject_flags,
        port_var,
        host_var,
        app_port,
        https,
        proxy_port,
        link,
        cookie_domain,
    })
}

/// Topologically orders `enabled_services` respecting `dependsOn`, pruning any dependencies
/// that are not enabled in this environment, and detecting cycles.
fn topological_order(
    enabled_services: &[String],
    services: &BTreeMap<String, ServiceConfig>,
) -> RuntreeResult<Vec<String>> {
    let enabled_set: BTreeSet<&str> = enabled_services.iter().map(String::as_str).collect();
    let mut visited: BTreeSet<String> = BTreeSet::new();
    let mut visiting: BTreeSet<String> = BTreeSet::new();
    let mut order: Vec<String> = Vec::new();

    fn visit(
        id: &str,
        enabled_set: &BTreeSet<&str>,
        services: &BTreeMap<String, ServiceConfig>,
        visited: &mut BTreeSet<String>,
        visiting: &mut BTreeSet<String>,
        order: &mut Vec<String>,
    ) -> RuntreeResult<()> {
        if visited.contains(id) {
            return Ok(());
        }
        if visiting.contains(id) {
            return Err(RuntreeError::new(
                "CYCLIC_DEPENDENCY",
                format!("Circular service dependency detected involving \"{id}\""),
                ExitCode::InvalidArgs,
            ));
        }
        visiting.insert(id.to_string());
        if let Some(svc) = services.get(id) {
            for dep in &svc.depends_on {
                if enabled_set.contains(dep.as_str()) {
                    visit(dep, enabled_set, services, visited, visiting, order)?;
                }
            }
        }
        visiting.remove(id);
        visited.insert(id.to_string());
        order.push(id.to_string());
        Ok(())
    }

    for svc_id in enabled_services {
        visit(
            svc_id,
            &enabled_set,
            services,
            &mut visited,
            &mut visiting,
            &mut order,
        )?;
    }
    Ok(order)
}

#[derive(Debug, Clone)]
struct ServiceEndpointRef {
    origin: Option<String>,
    ws_origin: Option<String>,
    url: Option<String>,
    local_url: Option<String>,
    public_url: Option<String>,
    hostname: Option<String>,
    port: Option<String>,
    internal_url: Option<String>,
    ports: BTreeMap<String, String>,
}

impl ServiceEndpointRef {
    /// Services and tasks must agree on `port` even before the daemon allocates it.
    fn new(
        id: &str,
        route: Option<&ResolvedRouteSpec>,
        ports: BTreeMap<String, String>,
        detect_port: Option<u16>,
    ) -> Self {
        let port = if let Some(route) = route {
            Some(route.allocated_port.map(|p| p.to_string()).unwrap_or_else(|| port_preview(id, None)))
        } else {
            ports.get("main")
                .or_else(|| ports.get("default"))
                .or_else(|| ports.get(id))
                .or_else(|| if ports.len() == 1 { ports.values().next() } else { None })
                .cloned()
                .or_else(|| detect_port.map(|p| p.to_string()))
        };
        let internal_url = route.zip(port.as_ref()).map(|(r, p)| {
            let scheme = if r.mode == RouteMode::Direct && r.https { "https" } else { "http" };
            format!("{scheme}://127.0.0.1:{p}")
        });
        Self {
            origin: route.map(|r| r.origin.clone()),
            ws_origin: route.map(|r| r.ws_origin.clone()),
            url: route.map(|r| r.url.clone()),
            local_url: route.and_then(|r| r.local_url.clone()),
            public_url: route.and_then(|r| r.public_url.clone()),
            hostname: route.map(|r| r.hostname.clone()),
            port,
            internal_url,
            ports,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct TemplateCtx<'a> {
    project: &'a str,
    service_id: Option<&'a str>,
    scope: &'a str,
    worktree: &'a WorktreeInfo,
    worktree_db_slug: &'a str,
    worktree_slot: &'a str,
    env_name: &'a str,
    env_color: &'a str,
    service_origin: Option<&'a str>,
    service_ws_origin: Option<&'a str>,
    service_url: Option<&'a str>,
    service_local_url: Option<&'a str>,
    service_public_url: Option<&'a str>,
    service_hostname: Option<&'a str>,
    service_port: Option<&'a str>,
    service_internal_url: Option<&'a str>,
    service_ports: Option<&'a BTreeMap<String, String>>,
    service_endpoints: &'a BTreeMap<String, ServiceEndpointRef>,
    env_map: &'a BTreeMap<String, String>,
    missing_required_vars: Option<&'a std::cell::RefCell<BTreeSet<String>>>,
}

impl<'a> TemplateCtx<'a> {
    fn with_env<'b>(&'b self, env_map: &'b BTreeMap<String, String>) -> TemplateCtx<'b> {
        TemplateCtx { env_map, ..*self }
    }

    fn error(&self, err: RuntreeError) -> RuntreeError {
        with_resolution_context(err, self.worktree, self.env_name, self.service_id, self.scope, "resolve")
    }
}

const ESCAPED_DOLLAR_BRACE: &str = "\x00RUNTREE_ESC_DOLLAR_BRACE\x00";

pub fn matches_env_exclude(key: &str, patterns: &[String]) -> bool {
    for raw in patterns {
        let pat = raw.trim();
        if pat.is_empty() {
            continue;
        }
        if let Some(prefix) = pat.strip_suffix('*') {
            if key.starts_with(prefix) {
                return true;
            }
        } else if key == pat {
            return true;
        }
    }
    false
}

fn expand_shell_vars(
    input: &str,
    env_map: &BTreeMap<String, String>,
    missing_required_vars: Option<&std::cell::RefCell<BTreeSet<String>>>,
) -> RuntreeResult<String> {
    let mut out = String::with_capacity(input.len());
    let mut last_end = 0usize;
    for caps in SHELL_VAR_RE.captures_iter(input) {
        let m = caps.get(0).unwrap();
        out.push_str(&input[last_end..m.start()]);
        last_end = m.end();

        let var = &caps[1];
        let op = caps.get(2).map(|x| x.as_str());
        let arg = caps.get(3).map(|x| x.as_str());

        let resolved = env_map
            .get(var)
            .filter(|v| !v.is_empty())
            .cloned()
            .or_else(|| std::env::var(var).ok().filter(|v| !v.is_empty()));

        if let Some(val) = resolved {
            out.push_str(&val);
        } else if op == Some(":?") {
            if let Some(sink) = missing_required_vars {
                sink.borrow_mut().insert(var.to_string());
                out.push_str(&format!("<UNSET:{var}>"));
            } else {
                let custom = arg.map(str::trim).filter(|s| !s.is_empty());
                let msg = match custom {
                    Some(reason) => {
                        format!("Required environment variable \"{var}\" is unset or empty: {reason}")
                    }
                    None => format!("Required environment variable \"{var}\" is unset or empty"),
                };
                return Err(RuntreeError::new(
                    "REQUIRED_ENV_MISSING",
                    msg,
                    ExitCode::InvalidArgs,
                )
                .with_detail("variable", var.into())
                .with_hint(format!(
                    "Define {var} in your environment's envFile (e.g. .env.staging) or pass it in the shell environment. To preview without local secrets, pass `--dry-run --allow-missing-env`."
                )));
            }
        } else {
            out.push_str(arg.unwrap_or(""));
        }
    }
    out.push_str(&input[last_end..]);
    Ok(out)
}

fn interpolate_string(input: &str, ctx: &TemplateCtx<'_>) -> RuntreeResult<String> {
    // Support Docker-Compose-style `$${VAR}` -> literal `${VAR}` escaping across all passes.
    let mut current = input.replace("$${", ESCAPED_DOLLAR_BRACE);
    for _ in 0..3 {
        let next = TEMPLATE_RE
            .replace_all(&current, |caps: &regex::Captures| {
                let expr = caps[1].trim();
                match expr {
                    "project" => ctx.project.to_string(),
                    "worktree.slug" => ctx.worktree.slug.clone(),
                    "worktree.dbSlug" => ctx.worktree_db_slug.to_string(),
                    "worktree.slot" => ctx.worktree_slot.to_string(),
                    "worktree.branch" => ctx
                        .worktree
                        .branch
                        .clone()
                        .unwrap_or_else(|| ctx.worktree.slug.clone()),
                    "worktree.path" => ctx.worktree.path.clone(),
                    "env.name" => ctx.env_name.to_string(),
                    "env.color" => ctx.env_color.to_string(),
                    "origin" => ctx.service_origin.or(ctx.service_url).unwrap_or("").to_string(),
                    "wsOrigin" => ctx.service_ws_origin.unwrap_or("").to_string(),
                    "url" => ctx.service_url.unwrap_or("").to_string(),
                    "localUrl" => ctx.service_local_url.or(ctx.service_url).unwrap_or("").to_string(),
                    "publicUrl" => ctx.service_public_url.or(ctx.service_url).unwrap_or("").to_string(),
                    "hostname" => ctx.service_hostname.unwrap_or("").to_string(),
                    "port" => ctx.service_port.unwrap_or("").to_string(),
                    "internalUrl" => ctx.service_internal_url.unwrap_or("").to_string(),
                    other => {
                        if let Some(rest_slot) = other.strip_prefix("worktree.slot") {
                            let trimmed = rest_slot.trim();
                            if let Some(div_str) = trimmed.strip_prefix('%') {
                                if let (Ok(slot_num), Ok(divisor)) = (
                                    ctx.worktree_slot.parse::<u64>(),
                                    div_str.trim().parse::<u64>(),
                                ) {
                                    if divisor > 0 {
                                        return (slot_num % divisor).to_string();
                                    }
                                }
                            }
                        }
                        if let Some(port_name) = other.strip_prefix("ports.") {
                            if let Some(ports_map) = ctx.service_ports {
                                if let Some(val) = ports_map.get(port_name) {
                                    return val.clone();
                                }
                            }
                            return caps[0].to_string();
                        }
                        if let Some(rest) = other.strip_prefix("services.") {
                            if let Some((svc_id, port_name)) = rest.split_once(".ports.") {
                                if let Some(ep) = ctx.service_endpoints.get(svc_id) {
                                    if let Some(val) = ep.ports.get(port_name) {
                                        return val.clone();
                                    }
                                }
                                return caps[0].to_string();
                            }
                            if let Some((svc_id, field)) = rest.rsplit_once('.') {
                                if let Some(ep) = ctx.service_endpoints.get(svc_id) {
                                    return match field {
                                        "origin" => ep.origin.clone().or_else(|| ep.url.clone()).unwrap_or_default(),
                                        "wsOrigin" => ep.ws_origin.clone().unwrap_or_default(),
                                        "url" => ep.url.clone().unwrap_or_default(),
                                        "localUrl" => ep.local_url.clone().or_else(|| ep.url.clone()).unwrap_or_default(),
                                        "publicUrl" => ep.public_url.clone().or_else(|| ep.url.clone()).unwrap_or_default(),
                                        "hostname" => ep.hostname.clone().unwrap_or_default(),
                                        "port" => ep.port.clone().unwrap_or_default(),
                                        "internalUrl" => ep.internal_url.clone().unwrap_or_default(),
                                        _ => caps[0].to_string(),
                                    };
                                }
                            }
                        } else if let Some(var_name) = other.strip_prefix("env.") {
                            if let Some(v) = ctx.env_map.get(var_name) {
                                return v.clone();
                            }
                            if let Ok(v) = std::env::var(var_name) {
                                return v;
                            }
                            return String::new();
                        }
                        caps[0].to_string()
                    }
                }
            })
            .into_owned();
        let expanded = expand_shell_vars(&next, ctx.env_map, ctx.missing_required_vars)
            .map_err(|err| ctx.error(err))?;
        if expanded == current {
            break;
        }
        current = expanded;
    }
    Ok(current.replace(ESCAPED_DOLLAR_BRACE, "${"))
}

fn interpolate_json_value(
    val: &serde_json::Value,
    ctx: &TemplateCtx<'_>,
) -> RuntreeResult<serde_json::Value> {
    match val {
        serde_json::Value::String(s) => Ok(serde_json::Value::String(interpolate_string(s, ctx)?)),
        serde_json::Value::Array(arr) => {
            let mut out = Vec::with_capacity(arr.len());
            for v in arr {
                out.push(interpolate_json_value(v, ctx)?);
            }
            Ok(serde_json::Value::Array(out))
        }
        serde_json::Value::Object(map) => {
            let mut out = serde_json::Map::with_capacity(map.len());
            for (k, v) in map {
                out.insert(k.clone(), interpolate_json_value(v, ctx)?);
            }
            Ok(serde_json::Value::Object(out))
        }
        other => Ok(other.clone()),
    }
}

/// Applies RFC 7396 JSON Merge Patch recursively (`null` removes keys; objects merge; scalars/arrays replace).
fn json_merge_patch(target: &mut serde_json::Value, patch: serde_json::Value) {
    match patch {
        serde_json::Value::Object(patch_map) => {
            if !target.is_object() {
                *target = serde_json::Value::Object(serde_json::Map::new());
            }
            let target_map = target.as_object_mut().expect("object target");
            for (k, v) in patch_map {
                if v.is_null() {
                    target_map.remove(&k);
                } else if let Some(existing) = target_map.get_mut(&k) {
                    json_merge_patch(existing, v);
                } else {
                    let mut slot = serde_json::Value::Null;
                    json_merge_patch(&mut slot, v);
                    target_map.insert(k, slot);
                }
            }
        }
        other => {
            *target = other;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_env_json_and_patch(
    env_json: &BTreeMap<String, serde_json::Value>,
    env_json_patch: &BTreeMap<String, serde_json::Value>,
    env_map: &mut BTreeMap<String, String>,
    explicit_keys: &mut BTreeSet<String>,
    env_warnings: &mut Vec<String>,
    base_ctx: &TemplateCtx<'_>,
) -> RuntreeResult<()> {
    let scope_label = base_ctx.scope;
    for (k, raw_val) in env_json {
        let rendered = interpolate_json_value(raw_val, &base_ctx.with_env(env_map))?;
        let serialized = serde_json::to_string(&rendered).unwrap_or_default();
        env_map.insert(k.clone(), serialized);
        explicit_keys.insert(k.clone());
    }
    for (k, raw_patch) in env_json_patch {
        let rendered_patch = interpolate_json_value(raw_patch, &base_ctx.with_env(env_map))?;
        let mut base_val = match env_map.get(k) {
            Some(existing_str) if !existing_str.trim().is_empty() => {
                serde_json::from_str::<serde_json::Value>(existing_str).map_err(|e| {
                    base_ctx.error(RuntreeError::new(
                        "ENV_JSON_PATCH_ERROR",
                        format!(
                            "Cannot apply envJsonPatch to \"{k}\": existing value is not valid JSON ({e})"
                        ),
                        ExitCode::InvalidArgs,
                    ))
                    .with_detail("variable", serde_json::json!(k))
                    .with_hint(format!(
                        "Ensure \"{k}\" in your envFiles/env contains valid JSON, or use `envJson` to define the full JSON value directly."
                    ))
                })?
            }
            _ => {
                env_warnings.push(format!(
                    "envJsonPatch for \"{k}\" ({scope_label}) found no existing value in envFiles/env; initialized a new JSON value from the patch."
                ));
                serde_json::Value::Object(serde_json::Map::new())
            }
        };
        json_merge_patch(&mut base_val, rendered_patch);
        let serialized = serde_json::to_string(&base_val).unwrap_or_default();
        env_map.insert(k.clone(), serialized);
        explicit_keys.insert(k.clone());
    }
    Ok(())
}

/// Checks whether a missing `.env` file has a sibling template (`.example`, `.sample`, `.template`),
/// preferring templates in `base_dir` over `fallback_dir`.
pub fn find_env_file_template(
    base_dir: &Path,
    fallback_dir: &Path,
    rel_env_file: &str,
) -> Option<String> {
    let trimmed = rel_env_file.trim();
    if trimmed.is_empty() {
        return None;
    }
    for dir in [base_dir, fallback_dir] {
        for suffix in [".example", ".sample", ".template"] {
            let candidate = format!("{trimmed}{suffix}");
            if dir.join(&candidate).is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn normalize_lexical_path(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if !matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.push(comp.as_os_str());
                } else {
                    out.pop();
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn ensure_confined_env_file(
    rel: &str,
    candidate: &Path,
    allowed_roots: &[&Path],
) -> RuntreeResult<()> {
    if Path::new(rel).is_absolute() {
        return Err(RuntreeError::new(
            "PATH_ESCAPE",
            format!("envFile \"{rel}\" must be a relative path inside the repository"),
            ExitCode::InvalidArgs,
        ));
    }
    let norm_candidate = normalize_lexical_path(candidate);
    let lexically_inside = allowed_roots
        .iter()
        .any(|root| norm_candidate.starts_with(normalize_lexical_path(root)));
    if !lexically_inside {
        return Err(RuntreeError::new(
            "PATH_ESCAPE",
            format!("envFile \"{rel}\" escapes repository root"),
            ExitCode::InvalidArgs,
        ));
    }
    if fs::symlink_metadata(candidate).is_ok() {
        let canon_candidate = fs::canonicalize(candidate).map_err(|e| {
            RuntreeError::new(
                "PATH_ESCAPE",
                format!("envFile \"{rel}\" could not be resolved safely: {e}"),
                ExitCode::InvalidArgs,
            )
        })?;
        let canonically_inside = allowed_roots.iter().any(|root| {
            let canon_root = fs::canonicalize(root).unwrap_or_else(|_| normalize_lexical_path(root));
            canon_candidate.starts_with(&canon_root)
        });
        if !canonically_inside {
            return Err(RuntreeError::new(
                "PATH_ESCAPE",
                format!("envFile \"{rel}\" points outside repository root via symlink"),
                ExitCode::InvalidArgs,
            ));
        }
    }
    Ok(())
}

/// Additional evidence available to a start preview. Match the actual search
/// paths, not just `.env` basenames (several services can use the same name).
#[derive(Default)]
pub struct EnvFilePreview<'a> {
    pub setup: Option<&'a WorktreeHydrateResult>,
    pub pending: BTreeSet<String>,
    pub unverified: BTreeSet<String>,
    pub missing: BTreeSet<String>,
}

impl EnvFilePreview<'_> {
    fn pending_source(&mut self, candidate: &Path, main: &Path) -> RuntreeResult<Option<PathBuf>> {
        let Some(plan) = self.setup else { return Ok(None) };
        let path = normalize_lexical_path(candidate);
        let Ok(rel) = path.strip_prefix(&plan.worktree_path) else { return Ok(None) };
        if !plan.would_copy.iter().chain(&plan.would_symlink).any(|p| rel.starts_with(p)) {
            return Ok(None);
        }
        let source = main.join(rel);
        if !source.is_file() {
            return Ok(None);
        }
        // Validate against the same source the real setup would use, without
        // copying files or treating arbitrary hook output as available.
        let label = rel.to_string_lossy().into_owned();
        ensure_confined_env_file(&label, &source, &[main])?;
        self.pending.insert(label);
        Ok(Some(source))
    }

    fn record_missing(&mut self, candidate: &Path, worktree: &Path) {
        let path = normalize_lexical_path(candidate);
        let rel = path.strip_prefix(worktree).ok();
        let label = rel.unwrap_or(&path).to_string_lossy().into_owned();
        let uncertain = self.setup.is_some_and(|plan| {
            rel.is_some_and(|rel| {
                !plan.would_run_post_create.is_empty()
                    || plan.would_clone.iter().any(|p| rel.starts_with(p))
            })
        });
        if uncertain {
            self.unverified.insert(label);
        } else {
            self.missing.insert(label);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn resolve_env_files(
    base_dir: &Path,
    fallback_dir: &Path,
    allowed_roots: &[&Path; 2],
    files: &[EnvFileEntry],
    allow_missing_required: bool,
    missing_required_out: &mut BTreeSet<String>,
    missing_templates_out: &mut BTreeMap<String, String>,
    mut preview: Option<&mut EnvFilePreview<'_>>,
) -> RuntreeResult<(BTreeMap<String, String>, Vec<String>)> {
    let [worktree, main] = *allowed_roots;
    let mut out = BTreeMap::new();
    let mut missing = Vec::new();
    for entry in files {
        let rel = entry.path().trim();
        let p1 = base_dir.join(rel);
        let p2 = fallback_dir.join(rel);
        ensure_confined_env_file(rel, &p1, allowed_roots)?;
        ensure_confined_env_file(rel, &p2, allowed_roots)?;
        let mut target = None;
        for path in [&p1, &p2] {
            if path.is_file() {
                target = Some(path.clone());
                break;
            }
            if let Some(preview) = preview.as_deref_mut() {
                target = preview.pending_source(path, main)?;
                if target.is_some() {
                    break;
                }
            }
        }
        if let Some(target) = target {
            for (k, v) in load_dotenv_file(&target) {
                out.insert(k, v);
            }
        } else {
            let sibling_template = find_env_file_template(base_dir, fallback_dir, rel);
            if let Some(ref tpl) = sibling_template {
                missing_templates_out.insert(rel.to_string(), tpl.clone());
            }
            if entry.is_required() {
                if let Some(preview) = preview.as_deref_mut() {
                    preview.record_missing(&p1, worktree);
                }
                if allow_missing_required {
                    missing_required_out.insert(rel.to_string());
                } else {
                    let hint = match sibling_template {
                        Some(tpl) => format!(
                            "Found template \"{tpl}\" — run `cp {tpl} {rel}` (or `runtree wt setup --from-example`) and fill local values. Pass `--dry-run --allow-missing-env` to preview structure without local secrets."
                        ),
                        None => format!(
                            "Create \"{rel}\" before running against this environment (or pass `--dry-run --allow-missing-env` to preview structure without local secrets)."
                        ),
                    };
                    let mut paths = [p1, p2].map(|p| {
                        normalize_lexical_path(&std::path::absolute(&p).unwrap_or(p))
                    }).to_vec();
                    paths.dedup();
                    return Err(RuntreeError::new(
                        "REQUIRED_ENV_FILE_MISSING",
                        format!("Required envFile \"{rel}\" not found at {}", paths[0].display()),
                        ExitCode::InvalidArgs,
                    )
                    .with_detail("file", serde_json::json!(rel))
                    .with_detail("resolvedPath", serde_json::json!(paths[0]))
                    .with_detail("searchedPaths", serde_json::json!(paths))
                    .with_hint(hint));
                }
            } else {
                missing.push(rel.to_string());
            }
        }
    }
    Ok((out, missing))
}

fn merge_query_params(raw_url: &str, extra_query: &BTreeMap<String, String>) -> String {
    if extra_query.is_empty() {
        return raw_url.to_string();
    }
    if let Ok(mut parsed) = url::Url::parse(raw_url) {
        let existing: Vec<(String, String)> = parsed
            .query_pairs()
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .filter(|(k, _)| !extra_query.contains_key(k))
            .collect();
        {
            let mut pairs = parsed.query_pairs_mut();
            pairs.clear();
            for (k, v) in existing {
                pairs.append_pair(&k, &v);
            }
            for (k, v) in extra_query {
                pairs.append_pair(k, v);
            }
        }
        return parsed.into();
    }
    // Fallback for non-standard URL templates that couldn't parse
    let sep = if raw_url.contains('?') { "&" } else { "?" };
    let appended: Vec<String> = extra_query
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect();
    format!("{raw_url}{sep}{}", appended.join("&"))
}

fn resolve_link_target(
    id: &str,
    target: &LinkTarget,
    service_id: Option<&str>,
    open_prefs: Option<&OpenPreferencesConfig>,
    ctx: &TemplateCtx<'_>,
) -> RuntreeResult<ResolvedLink> {
    match target {
        LinkTarget::Url(raw_url) => {
            let final_url = interpolate_string(raw_url, ctx)?;
            let app = resolve_preferred_app(&final_url, None, open_prefs);
            Ok(ResolvedLink {
                id: id.to_string(),
                label: id.to_string(),
                url: final_url,
                app,
                service_id: service_id.map(str::to_string),
            })
        }
        LinkTarget::Detailed(obj) => {
            let base_url = interpolate_string(&obj.url, ctx)?;
            let mut interpolated_query = BTreeMap::new();
            for (k, v) in &obj.query {
                interpolated_query.insert(k.clone(), interpolate_string(v, ctx)?);
            }
            let final_url = merge_query_params(&base_url, &interpolated_query);
            let label = match obj.label.as_deref() {
                Some(l) => interpolate_string(l, ctx)?,
                None => id.to_string(),
            };
            let app = resolve_preferred_app(&final_url, obj.app.as_deref(), open_prefs);
            Ok(ResolvedLink {
                id: id.to_string(),
                label,
                url: final_url,
                app,
                service_id: service_id.map(str::to_string),
            })
        }
    }
}

/// Resolves all services, routes, environment variables, splits, readiness checks,
/// and links for a `(worktree, environment)` deployment.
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
    mut preview: Option<&mut EnvFilePreview<'_>>,
) -> RuntreeResult<ResolvedDeployment> {
    let env_cfg = config.environments.get(env_name).ok_or_else(|| {
        let available: Vec<String> = config.environments.keys().cloned().collect();
        RuntreeError::new(
            "ENV_NOT_FOUND",
            format!("Environment \"{env_name}\" not found"),
            ExitCode::NotFound,
        )
        .with_hint(format!("Available environments: {}", available.join(", ")))
    })?;

    let default_env = get_default_env_name(config);
    let is_default_env = env_name == default_env;
    let env_color = env_cfg
        .color
        .clone()
        .unwrap_or_else(|| default_env_color(env_name));

    let runtime_env = detect_runtime_environment(&config.routing);
    let is_default_wt = config
        .routing
        .default_worktree
        .as_deref()
        .map(|sel| sel == worktree.slug || slugify(sel) == worktree.slug)
        .unwrap_or(worktree.is_main);

    let ordered_ids = topological_order(&env_cfg.services, &config.services)?;
    let enabled_set: BTreeSet<&str> = ordered_ids.iter().map(String::as_str).collect();

    // Determine whether any enabled proxy-routed service owns the primary hostname (no explicit subdomain/name)
    let mut proxy_routed_service_count = 0usize;
    let mut has_primary_host_route = false;
    for svc_id in &ordered_ids {
        let base_svc = &config.services[svc_id];
        let override_cfg = env_cfg.service_overrides.get(svc_id);
        let eff_route_cfg = override_cfg
            .and_then(|o| o.route.as_ref())
            .or(base_svc.route.as_ref());
        match eff_route_cfg {
            Some(ServiceRouteConfig::Enabled(true))
                if config.routing.enabled && config.routing.mode == RouteMode::Proxy =>
            {
                proxy_routed_service_count += 1;
                has_primary_host_route = true;
            }
            Some(ServiceRouteConfig::Detailed(obj))
                if config.routing.enabled && obj.mode.unwrap_or(config.routing.mode) == RouteMode::Proxy =>
            {
                proxy_routed_service_count += 1;
                if obj.subdomain.is_none() && obj.name.is_none() {
                    has_primary_host_route = true;
                }
            }
            _ => {}
        }
    }

    let wt_db_slug = db_slug(&worktree.slug);
    let wt_slot = options
        .worktree_slot
        .unwrap_or_else(|| get_or_assign_worktree_slot(repo_root, &worktree.slug, worktree.is_main));
    let wt_slot_str = wt_slot.to_string();

    // First pass: compute routed URLs, hostnames & loopback / named TCP ports for every enabled service
    let mut service_routes: BTreeMap<String, Option<ResolvedRouteSpec>> = BTreeMap::new();
    let mut service_named_ports: BTreeMap<String, BTreeMap<String, Option<u16>>> = BTreeMap::new();
    let mut service_alloc_ports: BTreeMap<String, BTreeMap<String, u16>> = BTreeMap::new();
    let mut service_endpoints: BTreeMap<String, ServiceEndpointRef> = BTreeMap::new();
    for svc_id in &ordered_ids {
        let base_svc = &config.services[svc_id];
        let override_cfg = env_cfg.service_overrides.get(svc_id);
        let eff_route_cfg = override_cfg
            .and_then(|o| o.route.as_ref())
            .or(base_svc.route.as_ref());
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
        let is_default_fallback = is_default_wt
            && is_default_env
            && (is_primary_host || (!has_primary_host_route && proxy_routed_service_count == 1));
        let resolved_route = eff_route_cfg.and_then(|rc| {
            compute_route_spec(
                config,
                svc_id,
                worktree,
                env_name,
                is_default_env,
                rc,
                pre_alloc,
                is_default_fallback,
                runtime_env.public_url.as_deref(),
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
                svc_id, resolved_route.as_ref(), ep_ports_str,
                base_svc.detect.as_ref().and_then(|d| d.port),
            ),
        );
        service_routes.insert(svc_id.clone(), resolved_route);
        service_named_ports.insert(svc_id.clone(), declared_ports);
        service_alloc_ports.insert(svc_id.clone(), resolved_named_u16);
    }

    // Load root + environment-level .env files (environment files override root files)
    let wt_path = Path::new(&worktree.path);
    let root_path = Path::new(repo_root);
    let mut missing_required_env_files = BTreeSet::new();
    let mut missing_env_templates = BTreeMap::new();
    let missing_required_vars_cell = std::cell::RefCell::new(BTreeSet::new());
    let missing_vars_sink = if options.allow_missing_required_env {
        Some(&missing_required_vars_cell)
    } else {
        None
    };

    let allowed_roots: [&Path; 2] = [wt_path, root_path];

    let (mut env_base, mut env_missing_files) = resolve_env_files(
        wt_path,
        root_path,
        &allowed_roots,
        &config.env_files,
        options.allow_missing_required_env,
        &mut missing_required_env_files,
        &mut missing_env_templates,
        preview.as_deref_mut(),
    ).map_err(|err| with_resolution_context(err, worktree, env_name, None, "envFiles", "resolve"))?;
    if let Some(root_cmd_vars) = options.env_command_values.get(ENV_CMD_SCOPE_ROOT) {
        env_base.extend(root_cmd_vars.clone());
    }
    let (env_level_files, env_level_missing) = resolve_env_files(
        wt_path,
        root_path,
        &allowed_roots,
        &env_cfg.env_files,
        options.allow_missing_required_env,
        &mut missing_required_env_files,
        &mut missing_env_templates,
        preview.as_deref_mut(),
    ).map_err(|err| with_resolution_context(
        err, worktree, env_name, None, &format!("environments.{env_name}.envFiles"), "resolve",
    ))?;
    env_base.extend(env_level_files);
    env_missing_files.extend(env_level_missing);
    if let Some(env_cmd_vars) = options.env_command_values.get(&env_cmd_scope_env(env_name)) {
        env_base.extend(env_cmd_vars.clone());
    }

    let mut base_explicit_keys: BTreeSet<String> = BTreeSet::new();
    let mut insert_base_explicit = |map: &mut BTreeMap<String, String>, k: String, v: String| {
        base_explicit_keys.insert(k.clone());
        map.insert(k, v);
    };

    // Inject universal RUNTREE_* variables into env_base AND track them separately in `runtree_env`
    // so `--dry-run --compact` can report them once at top-level instead of repeating ~25 keys per service.
    let mut runtree_env: BTreeMap<String, String> = BTreeMap::new();
    let mut insert_runtree_var = |map: &mut BTreeMap<String, String>, k: String, v: String| {
        runtree_env.insert(k.clone(), v.clone());
        map.insert(k, v);
    };
    insert_runtree_var(&mut env_base, "RUNTREE_PROJECT".into(), config.project.clone());
    insert_runtree_var(&mut env_base, "RUNTREE_ENV".into(), env_name.to_string());
    insert_runtree_var(&mut env_base, "RUNTREE_WORKTREE_SLUG".into(), worktree.slug.clone());
    insert_runtree_var(&mut env_base, "RUNTREE_WORKTREE_DB_SLUG".into(), wt_db_slug.clone());
    insert_runtree_var(&mut env_base, "RUNTREE_WORKTREE_SLOT".into(), wt_slot_str.clone());
    insert_runtree_var(&mut env_base, "RUNTREE_WORKTREE_PATH".into(), worktree.path.clone());
    for (svc_id, ep) in &service_endpoints {
        let upper = to_env_ident(svc_id);
        if let Some(ref origin) = ep.origin {
            insert_runtree_var(&mut env_base, format!("RUNTREE_ORIGIN_{upper}"), origin.clone());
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
            insert_runtree_var(&mut env_base, format!("RUNTREE_LOCAL_URL_{upper}"), local_url.clone());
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

    // Intercepting proxy injection (e.g. Proxyman)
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
            insert_base_explicit(&mut env_base, "NODE_EXTRA_CA_CERTS".into(), ca.clone());
            insert_base_explicit(&mut env_base, "SSL_CERT_FILE".into(), ca.clone());
            insert_base_explicit(&mut env_base, "REQUESTS_CA_BUNDLE".into(), ca.clone());
            proxy_ca_cert = Some(ca);
        }
    }

    let resolved_routing_cert = config.routing.cert.as_deref().map(expand_tilde_path);
    let resolved_routing_key = config.routing.key.as_deref().map(expand_tilde_path);

    // Built-in local HTTPS CA trust env vars ONLY when built-in proxy HTTPS is active (never in direct-only mode)
    let has_proxy_https_route = config.routing.enabled
        && config.routing.https
        && service_routes
            .values()
            .any(|r| r.as_ref().map(|spec| spec.mode == RouteMode::Proxy).unwrap_or(false));
    if has_proxy_https_route && proxy_ca_cert.is_none() {
        let ca_file = resolved_routing_cert
            .clone()
            .or_else(|| ca_cert_path().ok().map(|p| p.to_string_lossy().to_string()));
        if let Some(ca) = ca_file {
            if !env_base.contains_key("NODE_EXTRA_CA_CERTS") {
                insert_base_explicit(&mut env_base, "NODE_EXTRA_CA_CERTS".into(), ca.clone());
            }
            if !env_base.contains_key("SSL_CERT_FILE") {
                insert_base_explicit(&mut env_base, "SSL_CERT_FILE".into(), ca.clone());
            }
            if !env_base.contains_key("REQUESTS_CA_BUNDLE") {
                insert_base_explicit(&mut env_base, "REQUESTS_CA_BUNDLE".into(), ca);
            }
        }
    }

    // Interpolate root `env`/`envJson`/`envJsonPatch`, then environment-level `env`/`envJson`/`envJsonPatch`
    // (env overrides root; explicit entries override `.env` files).
    let mut env_resolved = env_base.clone();
    let mut env_warnings: Vec<String> = Vec::new();
    let empty_tctx_env = BTreeMap::new();
    let root_tctx = TemplateCtx {
        project: &config.project,
        service_id: None,
        scope: "root",
        worktree,
        worktree_db_slug: &wt_db_slug,
        worktree_slot: &wt_slot_str,
        env_name,
        env_color: &env_color,
        service_origin: None,
        service_ws_origin: None,
        service_url: None,
        service_local_url: None,
        service_public_url: None,
        service_hostname: None,
        service_port: None,
        service_internal_url: None,
        service_ports: None,
        service_endpoints: &service_endpoints,
        env_map: &empty_tctx_env,
        missing_required_vars: missing_vars_sink,
    };
    for (k, v) in &config.env {
        let rendered = interpolate_string(v, &root_tctx.with_env(&env_resolved))?;
        env_resolved.insert(k.clone(), rendered);
        base_explicit_keys.insert(k.clone());
    }
    apply_env_json_and_patch(
        &config.env_json,
        &config.env_json_patch,
        &mut env_resolved,
        &mut base_explicit_keys,
        &mut env_warnings,
        &root_tctx,
    )?;
    let env_ctx = TemplateCtx {
        scope: &format!("environments.{env_name}"),
        ..root_tctx
    };
    for (k, v) in &env_cfg.env {
        let rendered = interpolate_string(v, &env_ctx.with_env(&env_resolved))?;
        env_resolved.insert(k.clone(), rendered);
        base_explicit_keys.insert(k.clone());
    }
    apply_env_json_and_patch(
        &env_cfg.env_json,
        &env_cfg.env_json_patch,
        &mut env_resolved,
        &mut base_explicit_keys,
        &mut env_warnings,
        &env_ctx,
    )?;

    // Second pass: resolve each service completely
    let mut resolved_services = Vec::new();
    let mut raw_links: Vec<(String, ResolvedLink)> = Vec::new();
    let mut detect_warnings: Vec<String> = Vec::new();
    let mut config_warnings: Vec<String> = Vec::new();
    let mut pending_ready_env_from: Vec<(usize, String, Option<String>, bool, bool)> = Vec::new();
    let mut pending_health_env_from: Vec<(usize, String, Option<String>, bool)> = Vec::new();
    const SELF_URL_WARN_KEYS: &[&str] = &[
        "APP_URL",
        "NEXTAUTH_URL",
        "BETTER_AUTH_URL",
        "CORS_ORIGIN",
        "FRONTEND_URL",
        "PUBLIC_URL",
        "SITE_URL",
        "VITE_API_URL",
        "NEXT_PUBLIC_API_URL",
    ];

    // Lint tasks for `$${` inside `interpolate: false` blocks (leaves literal `$$` in scripts!)
    for (tid, tcfg) in &config.tasks {
        if !tcfg.interpolate && tcfg.command.as_deref().unwrap_or("").contains("$${") {
            config_warnings.push(format!(
                "Task \"{tid}\" sets `interpolate: false` and contains `$${{` — use `${{...}}` directly (the `$${{` escape only applies when `interpolate: true`)."
            ));
        }
    }

    for svc_id in &ordered_ids {
        let base_svc = &config.services[svc_id];
        let ov = env_cfg.service_overrides.get(svc_id);
        let route_spec = service_routes.get(svc_id).cloned().flatten();

        let service_base_root = match base_svc.scope {
            ServiceScope::Shared => root_path,
            ServiceScope::Worktree => wt_path,
        };
        let svc_cwd_path = if base_svc.dir == "." {
            service_base_root.to_path_buf()
        } else {
            service_base_root.join(&base_svc.dir)
        };
        let svc_cwd = svc_cwd_path.to_string_lossy().to_string();

        // Merge .env files: env_resolved -> base service envFiles -> override envFiles -> envExclude -> base env -> override env
        let mut svc_env = env_resolved.clone();
        let mut svc_explicit_keys = base_explicit_keys.clone();
        let mut svc_missing_files = Vec::new();
        let mut svc_missing_templates = BTreeMap::new();
        let svc_scope = format!("services.{svc_id}");
        let override_scope = format!("environments.{env_name}.serviceOverrides.{svc_id}");
        let file_error = |err, scope: &str| with_resolution_context(
            err, worktree, env_name, Some(svc_id), &format!("{scope}.envFiles"), "resolve",
        );
        let (base_file_vars, base_missing) = resolve_env_files(
            &svc_cwd_path,
            service_base_root,
            &allowed_roots,
            &base_svc.env_files,
            options.allow_missing_required_env,
            &mut missing_required_env_files,
            &mut svc_missing_templates,
            preview.as_deref_mut(),
        ).map_err(|err| file_error(err, &svc_scope))?;
        svc_env.extend(base_file_vars);
        svc_missing_files.extend(base_missing);
        if let Some(ov_files) = ov.and_then(|o| o.env_files.as_ref()) {
            let (ov_file_vars, ov_missing) = resolve_env_files(
                &svc_cwd_path,
                service_base_root,
                &allowed_roots,
                ov_files,
                options.allow_missing_required_env,
                &mut missing_required_env_files,
                &mut svc_missing_templates,
                preview.as_deref_mut(),
            ).map_err(|err| file_error(err, &override_scope))?;
            svc_env.extend(ov_file_vars);
            svc_missing_files.extend(ov_missing);
        }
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
            svc_env.retain(|k, _| !matches_env_exclude(k, &base_svc.env_exclude));
            svc_explicit_keys.retain(|k| !matches_env_exclude(k, &base_svc.env_exclude));
        }

        // Apply service-level and environment-override `envCommand:` layers (after envFiles/envExclude, before explicit env/envJson/envJsonPatch)
        if let Some(svc_cmd_vars) = options
            .env_command_values
            .get(&env_cmd_scope_service(svc_id))
        {
            svc_env.extend(svc_cmd_vars.clone());
        }
        if let Some(ov_cmd_vars) = options
            .env_command_values
            .get(&env_cmd_scope_override(env_name, svc_id))
        {
            svc_env.extend(ov_cmd_vars.clone());
        }

        // Warn when `environments.<env>.env` sets a key that `services.<id>.env` will silently shadow
        // (unless `serviceOverrides.<id>.env` explicitly overrides it).
        for env_k in env_cfg.env.keys() {
            if base_svc.env.contains_key(env_k)
                && !ov
                    .and_then(|o| o.env.as_ref())
                    .map(|m| m.contains_key(env_k))
                    .unwrap_or(false)
            {
                env_warnings.push(format!(
                    "Environment \"{env_name}\" sets `{env_k}`, which is shadowed by `services.{svc_id}.env.{env_k}` — override it under `environments.{env_name}.serviceOverrides.{svc_id}.env` (or define per-env defaults under `environments.<env>.env` and use `envExclude` on services that shouldn't inherit it)."
                ));
            }
        }

        let mut runtime_notes = Vec::new();
        if let Some(ref r) = route_spec {
            if r.app_port.is_none() {
                let port_var = r.port_var.as_deref().unwrap_or("PORT");
                if let Some(static_port) = svc_env.get(port_var) {
                    let target = if r.mode == RouteMode::Direct {
                        "runtree (direct route)"
                    } else {
                        "runtree's built-in proxy"
                    };
                    runtime_notes.push(format!(
                        "{port_var}={static_port} from config/.env will be overridden dynamically at runtime by {target}"
                    ));
                }
            }
        }

        // Apply base service env/envJson/envJsonPatch & override env/envJson/envJsonPatch with template expansion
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
            project: &config.project,
            scope: &svc_scope,
            service_id: Some(svc_id),
            worktree,
            worktree_db_slug: &wt_db_slug,
            worktree_slot: &wt_slot_str,
            env_name,
            env_color: &env_color,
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
            missing_required_vars: missing_vars_sink,
        };

        for (k, v) in &base_svc.env {
            let rendered = interpolate_string(v, &base_svc_tctx.with_env(&svc_env))?;
            svc_env.insert(k.clone(), rendered);
            svc_explicit_keys.insert(k.clone());
        }
        apply_env_json_and_patch(
            &base_svc.env_json,
            &base_svc.env_json_patch,
            &mut svc_env,
            &mut svc_explicit_keys,
            &mut env_warnings,
            &base_svc_tctx,
        )?;
        let override_ctx = TemplateCtx { scope: &override_scope, ..base_svc_tctx };
        if let Some(ov_env) = ov.and_then(|o| o.env.as_ref()) {
            for (k, v) in ov_env {
                let rendered = interpolate_string(v, &override_ctx.with_env(&svc_env))?;
                svc_env.insert(k.clone(), rendered);
                svc_explicit_keys.insert(k.clone());
            }
        }
        if let Some(ov_cfg) = ov {
            let empty_map = BTreeMap::new();
            let ov_json = ov_cfg.env_json.as_ref().unwrap_or(&empty_map);
            let ov_patch = ov_cfg.env_json_patch.as_ref().unwrap_or(&empty_map);
            apply_env_json_and_patch(
                ov_json,
                ov_patch,
                &mut svc_env,
                &mut svc_explicit_keys,
                &mut env_warnings,
                &override_ctx,
            )?;
        }

        // Flag hardcoded `localhost:<port>` self-URL / CORS vars inherited from `.env` without override
        if route_spec.is_some() {
            for &warn_key in SELF_URL_WARN_KEYS {
                if svc_explicit_keys.contains(warn_key) {
                    continue;
                }
                if let Some(val) = svc_env.get(warn_key) {
                    let lower = val.trim().to_ascii_lowercase();
                    if lower.starts_with("http://localhost:")
                        || lower.starts_with("https://localhost:")
                        || lower.starts_with("http://127.0.0.1:")
                        || lower.starts_with("https://127.0.0.1:")
                    {
                        env_warnings.push(format!(
                            "Service \"{svc_id}\" inherits {warn_key}={val} from .env — consider overriding it with `{{{{ url }}}}` or `{{{{ services.<web>.url }}}}` in runtree.yaml so parallel worktrees do not collide."
                        ));
                    }
                }
            }
        }

        let tctx = base_svc_tctx.with_env(&svc_env);

        let command = match ov.and_then(|o| o.command.as_deref()) {
            Some(cmd) => interpolate_string(cmd, &override_ctx.with_env(&svc_env))?,
            None => interpolate_string(&base_svc.command, &tctx)?,
        };

        // Splits: default to [runner (60%), debug shell (40%)]
        let splits: Vec<ResolvedSplit> = if let Some(ref custom_splits) = base_svc.splits {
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
                    Some(c) => Some(interpolate_string(c, &tctx)?),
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

        // Prune dependsOn to enabled services
        let depends_on: Vec<String> = base_svc
            .depends_on
            .iter()
            .filter(|d| enabled_set.contains(d.as_str()))
            .cloned()
            .collect();

        let before_start = ov
            .and_then(|o| o.before_start.clone())
            .unwrap_or_else(|| base_svc.before_start.clone());
        let after_ready = ov
            .and_then(|o| o.after_ready.clone())
            .unwrap_or_else(|| base_svc.after_ready.clone());

        let ready_cfg = ov
            .and_then(|o| o.ready.as_ref())
            .or(base_svc.ready.as_ref());
        if let Some(r) = ready_cfg {
            if !r.interpolate && r.command.as_deref().unwrap_or("").contains("$${") {
                config_warnings.push(format!(
                    "Service \"{svc_id}\" ready check sets `interpolate: false` and contains `$${{` — use `${{...}}` directly (the `$${{` escape only applies when `interpolate: true`)."
                ));
            }
        }
        let ready = ready_cfg
            .map(|r| -> RuntreeResult<ResolvedReadyCheck> {
                let mut headers = BTreeMap::new();
                for (k, v) in &r.headers {
                    headers.insert(k.clone(), interpolate_string(v, &tctx)?);
                }
                let mut body_contains = Vec::new();
                if let Some(sv) = &r.body_contains {
                    for s in sv.to_vec() {
                        body_contains.push(interpolate_string(&s, &tctx)?);
                    }
                }
                let mut body_not_contains = Vec::new();
                if let Some(sv) = &r.body_not_contains {
                    for s in sv.to_vec() {
                        body_not_contains.push(interpolate_string(&s, &tctx)?);
                    }
                }
                let mut json = BTreeMap::new();
                for (k, v) in &r.json {
                    json.insert(k.clone(), interpolate_json_value(v, &tctx)?);
                }
                let tcp = match r.tcp.as_deref() {
                    Some(s) => Some(interpolate_string(s, &tctx)?),
                    None => None,
                };
                let tcp_send = match r.tcp_send.as_deref() {
                    Some(s) if r.interpolate => Some(interpolate_string(s, &tctx)?),
                    Some(s) => Some(s.to_string()),
                    None => None,
                };
                let tcp_expect = match r.tcp_expect.as_deref() {
                    Some(s) if r.interpolate => Some(interpolate_string(s, &tctx)?),
                    Some(s) => Some(s.to_string()),
                    None => None,
                };
                let http = match r.http.as_deref() {
                    Some(s) => Some(interpolate_string(s, &tctx)?),
                    None => None,
                };
                // Defer command interpolation when `envFrom` targets another service (resolved after loop).
                let command = match r.command.as_deref() {
                    Some(s) if r.env_from.is_some() => Some(s.to_string()),
                    Some(s) if r.interpolate => Some(interpolate_string(s, &tctx)?),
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

        let health_cfg = ov
            .and_then(|o| o.health.as_ref())
            .or(base_svc.health.as_ref());
        let mut health_inherits_ready = false;
        let health = match health_cfg {
            None | Some(ServiceHealthConfig::Enabled(false)) => None,
            Some(ServiceHealthConfig::Enabled(true)) => {
                health_inherits_ready = true;
                ready.as_ref().map(|r| ResolvedHealthCheck {
                    tcp: r.tcp.clone(),
                    tcp_send: r.tcp_send.clone(),
                    tcp_expect: r.tcp_expect.clone(),
                    http: r.http.clone(),
                    headers: r.headers.clone(),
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
                    })
                } else {
                    if !h.interpolate && h.command.as_deref().unwrap_or("").contains("$${") {
                        config_warnings.push(format!(
                            "Service \"{svc_id}\" health check sets `interpolate: false` and contains `$${{` — use `${{...}}` directly (the `$${{` escape only applies when `interpolate: true`)."
                        ));
                    }
                    let mut headers = BTreeMap::new();
                    for (k, v) in &h.headers {
                        headers.insert(k.clone(), interpolate_string(v, &tctx)?);
                    }
                    let mut body_contains = Vec::new();
                    if let Some(sv) = &h.body_contains {
                        for s in sv.to_vec() {
                            body_contains.push(interpolate_string(&s, &tctx)?);
                        }
                    }
                    let mut body_not_contains = Vec::new();
                    if let Some(sv) = &h.body_not_contains {
                        for s in sv.to_vec() {
                            body_not_contains.push(interpolate_string(&s, &tctx)?);
                        }
                    }
                    let mut json = BTreeMap::new();
                    for (k, v) in &h.json {
                        json.insert(k.clone(), interpolate_json_value(v, &tctx)?);
                    }
                    let tcp = match h.tcp.as_deref() {
                        Some(s) => Some(interpolate_string(s, &tctx)?),
                        None => None,
                    };
                    let tcp_send = match h.tcp_send.as_deref() {
                        Some(s) if h.interpolate => Some(interpolate_string(s, &tctx)?),
                        Some(s) => Some(s.to_string()),
                        None => None,
                    };
                    let tcp_expect = match h.tcp_expect.as_deref() {
                        Some(s) if h.interpolate => Some(interpolate_string(s, &tctx)?),
                        Some(s) => Some(s.to_string()),
                        None => None,
                    };
                    let http = match h.http.as_deref() {
                        Some(s) => Some(interpolate_string(s, &tctx)?),
                        None => None,
                    };
                    let command = match h.command.as_deref() {
                        Some(s) if h.env_from.is_some() => Some(s.to_string()),
                        Some(s) if h.interpolate => Some(interpolate_string(s, &tctx)?),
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
                    })
                }
            }
        };

        if let Some(r) = ready_cfg {
            if let Some(ref env_from) = r.env_from {
                pending_ready_env_from.push((
                    resolved_services.len(),
                    env_from.clone(),
                    r.command.clone(),
                    r.interpolate,
                    health_inherits_ready,
                ));
            }
        }

        let detect = base_svc.detect.as_ref().map(|d| ResolvedDetectRule {
            port: d.port,
            process: d.process.clone(),
            match_cwd: d.match_cwd,
        });

        // Warn when `detect.process` includes broad `docker` matching alongside a fixed port
        if let Some(ref d) = detect {
            if let Some(ref pat) = d.process {
                let effective_detect_port = d.port.or_else(|| {
                    if base_svc.scope == ServiceScope::Shared {
                        ready
                            .as_ref()
                            .and_then(|r| r.tcp.as_deref())
                            .and_then(crate::process_probe::parse_tcp_port)
                    } else {
                        None
                    }
                });
                if pat.to_ascii_lowercase().contains("docker") {
                    if let Some(p) = effective_detect_port {
                        detect_warnings.push(format!(
                            "Service \"{svc_id}\" detect.process ({pat}) contains \"docker\" — container port-forwarders listening on port {p} are accepted automatically; remove \"docker\" (or omit `process`) to avoid overly broad patterns."
                        ));
                    } else {
                        detect_warnings.push(format!(
                            "Service \"{svc_id}\" detect.process ({pat}) contains \"docker\" without a `detect.port` — this can false-match background Docker daemons like `com.docker.vmnetd`."
                        ));
                    }
                }
            }
        }

        // Merge service links (auto-register route link under service ID unless overridden).
        // `serviceOverrides.<svc>.links: {}` clears all inherited links; `{ db: null }` removes a single link.
        let mut merged_link_defs: BTreeMap<String, LinkTarget> = base_svc.links.clone();
        if let Some(ov_links) = ov.and_then(|o| o.links.as_ref()) {
            if ov_links.is_empty() {
                merged_link_defs.clear();
            } else {
                for (k, v_opt) in ov_links {
                    match v_opt {
                        Some(v) => {
                            merged_link_defs.insert(k.clone(), v.clone());
                        }
                        None => {
                            merged_link_defs.remove(k);
                        }
                    }
                }
            }
        }

        let mut svc_links = Vec::new();
        if let Some(ref r) = route_spec {
            if r.link && !merged_link_defs.contains_key(svc_id) {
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
        }
        for (link_id, target) in &merged_link_defs {
            let resolved =
                resolve_link_target(link_id, target, Some(svc_id), config.open.as_ref(), &tctx)?;
            svc_links.push(resolved.clone());
            raw_links.push((svc_id.clone(), resolved));
        }

        let stop_timeout_ms = parse_duration_ms(&base_svc.stop_timeout)?;
        let restart = ov.and_then(|o| o.restart).unwrap_or(base_svc.restart);
        let max_restarts = ov.and_then(|o| o.max_restarts).unwrap_or(base_svc.max_restarts);
        let mut merged_passthrough: Vec<String> = Vec::new();
        let mut seen_pt = BTreeSet::new();
        for key in config.env_passthrough.iter().chain(base_svc.env_passthrough.iter()) {
            if seen_pt.insert(key.clone()) {
                merged_passthrough.push(key.clone());
            }
        }

        resolved_services.push(ResolvedService {
            id: svc_id.clone(),
            dir: base_svc.dir.clone(),
            cwd: svc_cwd,
            command,
            scope: base_svc.scope,
            layout: base_svc.layout,
            splits,
            depends_on,
            before_start,
            after_ready,
            route: route_spec,
            named_ports: service_named_ports.remove(svc_id).unwrap_or_default(),
            allocated_ports: service_alloc_ports.remove(svc_id).unwrap_or_default(),
            env: svc_env,
            explicit_env_keys: svc_explicit_keys,
            env_passthrough: merged_passthrough,
            inherit_env: base_svc.inherit_env,
            ready,
            health,
            detect,
            links: svc_links,
            stop_signal: base_svc.stop_signal,
            stop_timeout_ms,
            restart,
            max_restarts,
            runtime_notes,
            missing_env_files: svc_missing_files,
        });
    }

    // Post-pass: resolve `ready.envFrom` (and inherited `health`) after all services' environments are available
    for (svc_idx, env_from_id, raw_cmd_opt, should_interpolate, mirror_to_health) in
        pending_ready_env_from
    {
        let target_env = resolved_services
            .iter()
            .find(|s| s.id == env_from_id)
            .map(|s| s.env.clone());
        let mut merged_env = resolved_services[svc_idx].env.clone();
        if let Some(te) = target_env {
            merged_env.extend(te);
        }
        let src_ep = service_endpoints.get(&env_from_id).or_else(|| {
            service_endpoints.get(&resolved_services[svc_idx].id)
        });
        let rendered_cmd = match raw_cmd_opt {
            Some(ref raw) if should_interpolate => {
                let r_tctx = TemplateCtx {
                    project: &config.project,
                    service_id: Some(&resolved_services[svc_idx].id),
                    scope: &format!("services.{}.ready", resolved_services[svc_idx].id),
                    worktree,
                    worktree_db_slug: &wt_db_slug,
                    worktree_slot: &wt_slot_str,
                    env_name,
                    env_color: &env_color,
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
                    missing_required_vars: missing_vars_sink,
                };
                Some(interpolate_string(raw, &r_tctx)?)
            }
            other => other,
        };
        if let Some(ref mut r) = resolved_services[svc_idx].ready {
            r.command = rendered_cmd.clone();
            r.command_env = Some(merged_env.clone());
        }
        if mirror_to_health {
            if let Some(ref mut h) = resolved_services[svc_idx].health {
                h.command = rendered_cmd;
                h.command_env = Some(merged_env);
            }
        }
    }

    // Post-pass: resolve explicit `health.envFrom`
    for (svc_idx, env_from_id, raw_cmd_opt, should_interpolate) in pending_health_env_from {
        let target_env = resolved_services
            .iter()
            .find(|s| s.id == env_from_id)
            .map(|s| s.env.clone());
        let mut merged_env = resolved_services[svc_idx].env.clone();
        if let Some(te) = target_env {
            merged_env.extend(te);
        }
        let src_ep = service_endpoints.get(&env_from_id).or_else(|| {
            service_endpoints.get(&resolved_services[svc_idx].id)
        });
        let rendered_cmd = match raw_cmd_opt {
            Some(ref raw) if should_interpolate => {
                let r_tctx = TemplateCtx {
                    project: &config.project,
                    service_id: Some(&resolved_services[svc_idx].id),
                    scope: &format!("services.{}.health", resolved_services[svc_idx].id),
                    worktree,
                    worktree_db_slug: &wt_db_slug,
                    worktree_slot: &wt_slot_str,
                    env_name,
                    env_color: &env_color,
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
                    missing_required_vars: missing_vars_sink,
                };
                Some(interpolate_string(raw, &r_tctx)?)
            }
            other => other,
        };
        if let Some(ref mut h) = resolved_services[svc_idx].health {
            h.command = rendered_cmd;
            h.command_env = Some(merged_env);
        }
    }

    // Add environment-level links
    let env_tctx = TemplateCtx {
        project: &config.project,
        scope: env_ctx.scope,
        service_id: None,
        worktree,
        worktree_db_slug: &wt_db_slug,
        worktree_slot: &wt_slot_str,
        env_name,
        env_color: &env_color,
        service_origin: None,
        service_ws_origin: None,
        service_url: None,
        service_local_url: None,
        service_public_url: None,
        service_hostname: None,
        service_port: None,
        service_internal_url: None,
        service_ports: None,
        service_endpoints: &service_endpoints,
        env_map: &env_resolved,
        missing_required_vars: missing_vars_sink,
    };
    for (link_id, target) in &env_cfg.links {
        let resolved =
            resolve_link_target(link_id, target, None, config.open.as_ref(), &env_tctx)?;
        raw_links.push((env_name.to_string(), resolved));
    }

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
    let mut merged_verify: BTreeMap<String, &VerifyCheckConfig> = BTreeMap::new();
    for (id, chk) in &config.verify {
        merged_verify.insert(id.clone(), chk);
    }
    for (id, chk) in &env_cfg.verify {
        merged_verify.insert(id.clone(), chk);
    }
    let mut resolved_verify = Vec::with_capacity(merged_verify.len());
    for (check_id, chk) in merged_verify {
        let mut chk_env = env_resolved.clone();
        let mut src_ep: Option<&ServiceEndpointRef> = None;
        if let Some(ref env_from) = chk.env_from {
            if let Some(svc) = resolved_services.iter().find(|s| &s.id == env_from) {
                chk_env.extend(svc.env.clone());
            }
            src_ep = service_endpoints.get(env_from);
        } else if let Some(first_svc) = resolved_services.first() {
            for (k, v) in &first_svc.env {
                if k.starts_with("RUNTREE_") {
                    chk_env.insert(k.clone(), v.clone());
                }
            }
        }
        let chk_tctx = TemplateCtx {
            project: &config.project,
            scope: &format!("verify.{check_id}"),
            service_id: chk.env_from.as_deref(),
            worktree,
            worktree_db_slug: &wt_db_slug,
            worktree_slot: &wt_slot_str,
            env_name,
            env_color: &env_color,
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
            headers.insert(k.clone(), interpolate_string(v, &chk_tctx)?);
        }
        let (body, body_is_json) = match &chk.body {
            None => (None, false),
            Some(serde_json::Value::String(s)) => {
                let rendered = if chk.interpolate {
                    interpolate_string(s, &chk_tctx)?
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
                body_contains.push(interpolate_string(&s, &chk_tctx)?);
            }
        }
        let mut body_not_contains = Vec::new();
        if let Some(sv) = &chk.body_not_contains {
            for s in sv.to_vec() {
                body_not_contains.push(interpolate_string(&s, &chk_tctx)?);
            }
        }
        let mut json = BTreeMap::new();
        for (k, v) in &chk.json {
            json.insert(k.clone(), interpolate_json_value(v, &chk_tctx)?);
        }
        let command = match chk.command.as_deref() {
            Some(s) if chk.interpolate => Some(interpolate_string(s, &chk_tctx)?),
            Some(s) => Some(s.to_string()),
            None => None,
        };
        let http = match chk.http.as_deref() {
            Some(s) => Some(interpolate_string(s, &chk_tctx)?),
            None => None,
        };
        resolved_verify.push(ResolvedVerifyCheck {
            id: check_id,
            description: chk.description.clone(),
            http,
            method: chk.method.trim().to_ascii_uppercase(),
            headers,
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

    Ok(ResolvedDeployment {
        project: config.project.clone(),
        repo_root: repo_root.to_string(),
        worktree: worktree.clone(),
        env_name: env_name.to_string(),
        is_default_env,
        env_description: env_cfg.description.clone(),
        env_color,
        confirm: env_cfg.confirm,
        deployment_id: make_deployment_id(&config.project, &worktree.slug, env_name),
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
        missing_env_files: env_missing_files,
        missing_env_templates,
        missing_required_env_files: missing_required_env_files.into_iter().collect(),
        missing_required_env_vars,
        missing_env_commands: options.missing_env_commands.clone(),
        proxy_url,
        proxy_ca_cert,
        routing_enabled: config.routing.enabled,
        routing_https: config.routing.https,
        routing_port: config.routing.effective_port(),
        routing_bind: runtime_env.effective_bind,
        routing_tld: config.routing.tld.clone(),
        routing_public_url: runtime_env.public_url,
        detected_cloud_provider: runtime_env.provider,
        routing_cert: resolved_routing_cert,
        routing_key: resolved_routing_key,
    })
}

/// Resolves a one-shot task within a resolved deployment (inheriting `envFrom` service env if specified).
pub fn resolve_task(
    config: &RuntreeConfig,
    deployment: &ResolvedDeployment,
    task_id: &str,
) -> RuntreeResult<ResolvedTask> {
    resolve_task_with_overrides(config, deployment, task_id, &BTreeMap::new())
}

/// Resolves a one-shot task with optional CLI `--set KEY=VAL` environment overrides applied last.
pub fn resolve_task_with_overrides(
    config: &RuntreeConfig,
    deployment: &ResolvedDeployment,
    task_id: &str,
    env_overrides: &BTreeMap<String, String>,
) -> RuntreeResult<ResolvedTask> {
    let task_cfg = config.tasks.get(task_id).ok_or_else(|| {
        let available: Vec<String> = config.tasks.keys().cloned().collect();
        RuntreeError::new(
            "TASK_NOT_FOUND",
            format!("Task \"{task_id}\" not found in config"),
            ExitCode::NotFound,
        )
        .with_hint(if available.is_empty() {
            "No tasks are defined under `tasks:` in runtree.yaml.".to_string()
        } else {
            format!("Available tasks: {}", available.join(", "))
        })
    })?;

    let wt_path = Path::new(&deployment.worktree.path);
    let root_path = Path::new(&deployment.repo_root);
    let task_cwd_path = if task_cfg.dir == "." {
        wt_path.to_path_buf()
    } else {
        wt_path.join(&task_cfg.dir)
    };
    let task_cwd = task_cwd_path.to_string_lossy().to_string();

    let mut env_map = BTreeMap::new();
    if let Some(ref env_from) = task_cfg.env_from {
        if let Some(svc) = deployment.services.iter().find(|s| &s.id == env_from) {
            env_map.extend(svc.env.clone());
        }
    } else if let Some(first_svc) = deployment.services.first() {
        // Still inherit RUNTREE_* variables cleanly
        for (k, v) in &first_svc.env {
            if k.starts_with("RUNTREE_") {
                env_map.insert(k.clone(), v.clone());
            }
        }
    }

    let mut task_missing_req = BTreeSet::new();
    let mut task_missing_tpl = BTreeMap::new();
    let allowed_roots: [&Path; 2] = [wt_path, root_path];
    let (task_file_vars, _) = resolve_env_files(
        &task_cwd_path,
        root_path,
        &allowed_roots,
        &task_cfg.env_files,
        false,
        &mut task_missing_req,
        &mut task_missing_tpl,
        None,
    ).map_err(|err| with_resolution_context(
        err, &deployment.worktree, &deployment.env_name, None, &format!("tasks.{task_id}.envFiles"), "resolve",
    ))?;
    env_map.extend(task_file_vars);

    let task_db_slug = db_slug(&deployment.worktree.slug);
    let task_slot_str = env_map
        .get("RUNTREE_WORKTREE_SLOT")
        .cloned()
        .unwrap_or_else(|| {
            get_or_assign_worktree_slot(
                &deployment.repo_root,
                &deployment.worktree.slug,
                deployment.worktree.is_main,
            )
            .to_string()
        });

    let mut service_endpoints = BTreeMap::new();
    for s in &deployment.services {
        let mut ep_ports: BTreeMap<String, String> = BTreeMap::new();
        for (pname, fixed) in &s.named_ports {
            if let Some(p) = s.allocated_ports.get(pname).copied().or(*fixed) {
                ep_ports.insert(pname.clone(), p.to_string());
            } else {
                ep_ports.insert(pname.clone(), port_preview(&s.id, Some(pname)));
            }
        }
        service_endpoints.insert(
            s.id.clone(),
            ServiceEndpointRef::new(
                &s.id, s.route.as_ref(), ep_ports, s.detect.as_ref().and_then(|d| d.port),
            ),
        );
    }

    let empty_task_env = BTreeMap::new();
    let base_task_tctx = TemplateCtx {
        project: &deployment.project,
        scope: &format!("tasks.{task_id}"),
        service_id: task_cfg.env_from.as_deref(),
        worktree: &deployment.worktree,
        worktree_db_slug: &task_db_slug,
        worktree_slot: &task_slot_str,
        env_name: &deployment.env_name,
        env_color: &deployment.env_color,
        service_origin: None,
        service_ws_origin: None,
        service_url: None,
        service_local_url: None,
        service_public_url: None,
        service_hostname: None,
        service_port: None,
        service_internal_url: None,
        service_ports: None,
        service_endpoints: &service_endpoints,
        env_map: &empty_task_env,
        missing_required_vars: None,
    };
    let mut task_explicit = BTreeSet::new();
    let mut task_warnings = Vec::new();
    for (k, v) in &task_cfg.env {
        let rendered = interpolate_string(v, &base_task_tctx.with_env(&env_map))?;
        env_map.insert(k.clone(), rendered);
        task_explicit.insert(k.clone());
    }
    apply_env_json_and_patch(
        &task_cfg.env_json,
        &task_cfg.env_json_patch,
        &mut env_map,
        &mut task_explicit,
        &mut task_warnings,
        &base_task_tctx,
    )?;

    for (k, v) in env_overrides {
        env_map.insert(k.clone(), v.clone());
    }

    let tctx = base_task_tctx.with_env(&env_map);
    let (command, resolved_file) = if let Some(ref rel_file) = task_cfg.file {
        let trimmed = rel_file.trim();
        let candidate_in_dir = task_cwd_path.join(trimmed);
        let candidate_in_wt = wt_path.join(trimmed);
        let chosen = if candidate_in_dir.is_file() {
            candidate_in_dir
        } else {
            candidate_in_wt
        };
        let chosen_str = chosen.to_string_lossy().to_string();
        (format!("file:{trimmed}"), Some(chosen_str))
    } else {
        let raw_cmd = task_cfg.command.as_deref().unwrap_or_default();
        let rendered = if task_cfg.interpolate {
            interpolate_string(raw_cmd, &tctx)?
        } else {
            raw_cmd.to_string()
        };
        (rendered, None)
    };
    let timeout_ms = parse_duration_ms(&task_cfg.timeout)?;

    Ok(ResolvedTask {
        id: task_id.to_string(),
        dir: task_cfg.dir.clone(),
        cwd: task_cwd,
        command,
        shell: task_cfg.shell.clone(),
        file: resolved_file,
        description: task_cfg.description.clone(),
        env_from: task_cfg.env_from.clone(),
        depends_on: task_cfg.depends_on.clone(),
        env: env_map,
        timeout_ms,
        confirm: task_cfg.confirm.unwrap_or(deployment.confirm),
    })
}

/// Resolves an ad-hoc `runtree exec` command target against a resolved deployment:
/// - With `service_id: Some(id)`: targets that service's `cwd`, full resolved `env`, and `envExclude`.
/// - With `service_id: None`: targets the worktree root (`deployment.worktree.path`) with deployment-level
///   resolved `env` (root + environment `envFiles`/`envCommand`/`env`/`envJson`/`envJsonPatch` + `RUNTREE_*`).
/// - Applies optional `--cwd` override (relative to worktree root, or absolute) and `--set KEY=VAL` overrides last.
#[allow(clippy::too_many_arguments)]
pub fn resolve_exec_target(
    config: &RuntreeConfig,
    deployment: &ResolvedDeployment,
    service_id: Option<&str>,
    cwd_override: Option<&str>,
    shell: Option<String>,
    command: Vec<String>,
    env_overrides: &BTreeMap<String, String>,
) -> RuntreeResult<ResolvedExec> {
    if command.is_empty() || command[0].trim().is_empty() {
        return Err(RuntreeError::new(
            "INVALID_ARGS",
            "No command provided to `runtree exec`",
            ExitCode::InvalidArgs,
        )
        .with_hint(
            "Pass a command after `--`, e.g. `runtree exec -s api -- pytest` or `runtree exec -- env`.",
        ));
    }

    let (resolved_svc_id, default_cwd, mut env_map, env_exclude) = match service_id {
        Some(id) => {
            let svc = deployment
                .services
                .iter()
                .find(|s| s.id == id)
                .ok_or_else(|| {
                    let available: Vec<&str> =
                        deployment.services.iter().map(|s| s.id.as_str()).collect();
                    RuntreeError::new(
                        "SERVICE_NOT_FOUND",
                        format!(
                            "Service \"{id}\" is not enabled in environment \"{}\"",
                            deployment.env_name
                        ),
                        ExitCode::NotFound,
                    )
                    .with_hint(if available.is_empty() {
                        "No services are enabled in this environment.".to_string()
                    } else {
                        format!("Enabled services in \"{}\": {}", deployment.env_name, available.join(", "))
                    })
                })?;
            let excl = config
                .services
                .get(id)
                .map(|s| s.env_exclude.clone())
                .unwrap_or_default();
            (Some(svc.id.clone()), svc.cwd.clone(), svc.env.clone(), excl)
        }
        None => (
            None,
            deployment.worktree.path.clone(),
            deployment.env.clone(),
            Vec::new(),
        ),
    };

    let cwd = match cwd_override.map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => {
            let p = Path::new(raw);
            if p.is_absolute() {
                p.to_string_lossy().to_string()
            } else {
                Path::new(&deployment.worktree.path)
                    .join(p)
                    .to_string_lossy()
                    .to_string()
            }
        }
        None => default_cwd,
    };

    for (k, v) in env_overrides {
        env_map.insert(k.clone(), v.clone());
    }

    let normalized_shell = shell
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    Ok(ResolvedExec {
        service_id: resolved_svc_id,
        cwd,
        command,
        shell: normalized_shell,
        env: env_map,
        env_exclude,
        confirm: deployment.confirm,
    })
}
