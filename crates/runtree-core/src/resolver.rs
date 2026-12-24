mod trace;
use regex::Regex;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;
pub use trace::EnvironmentTrace;

use runtree_protocol::{
    EnvFileEntry, ExitCode, HealthAction, LinkTarget, OpenPreferencesConfig, PaneInfo, PaneKind,
    ResolvedDeployment, ResolvedDetectRule, ResolvedExec, ResolvedHealthCheck, ResolvedLink,
    ResolvedReadyCheck, ResolvedRouteSpec, ResolvedService, ResolvedServiceLogs, ResolvedSplit,
    ResolvedTask, ResolvedVerifyCheck, RouteInfo, RouteMode, RouteProtocol, RuntreeConfig,
    RuntreeError, RuntreeResult, ServiceHealthConfig, ServiceRouteConfig, ServiceScope,
    VerifyCheckConfig, WorktreeInfo, parse_duration_ms,
};

use crate::config::load_dotenv_file;
use crate::opener::resolve_preferred_app;
use crate::paths::{ca_cert_path, expand_tilde_path};
use crate::runtime::detect_runtime_environment;
use crate::state::get_or_assign_worktree_slot;
use crate::worktrees::{WorktreeHydrateResult, db_slug, slugify};

static SHELL_VAR_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\$\{([A-Za-z_][A-Za-z0-9_]*)(?:(:[-?])([^}]*))?\}").expect("valid shell var regex")
});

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
/// `panes` and `routes` for a single `(repo_root, worktree_path, env_name)` deployment,
/// respecting `ServiceScope::Repository` vs `ServiceScope::Run`.
pub fn extract_live_allocated_ports(
    config: &RuntreeConfig,
    repo_root: &str,
    worktree_path: &str,
    env_name: &str,
    panes: &[PaneInfo],
    routes: &[RouteInfo],
) -> (BTreeMap<String, u16>, BTreeMap<(String, String), u16>) {
    let mut route_ports = BTreeMap::new();
    let mut named_ports = BTreeMap::new();

    let Ok(selection) = crate::composition::catalog(config).resolve(env_name) else {
        return (route_ports, named_ports);
    };
    let key = selection.key();
    let matches = |id: &str, owner: &str, path: &str| {
        let env = selection.selections.get(id)?;
        let scope = config.services[id].environments[env].scope;
        (match scope {
            ServiceScope::Repository => owner == env,
            ServiceScope::Worktree => owner == env && path == worktree_path,
            ServiceScope::Run => owner == key && path == worktree_path,
        })
        .then_some(scope)
    };
    for r in routes {
        if let Some(pane) = panes
            .iter()
            .find(|p| Some(&p.pane_id) == r.pane_id.as_ref())
            && pane.running
            && r.repo_root == repo_root
            && matches(&r.service_id, &r.env_name, &pane.worktree_path).is_some()
        {
            route_ports
                .entry(r.service_id.clone())
                .or_insert(r.target_port);
        }
    }
    for p in panes {
        if p.running
            && p.kind == PaneKind::Runner
            && p.repo_root == repo_root
            && matches(&p.service_id, &p.env_name, &p.worktree_path) == Some(p.scope)
        {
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

/// Compute launch-time route variable overrides as `key -> (value, source_label, trace_property)`.
/// Shared by daemon spawn (`apply_route_environment`), dry-run previews, and `env --explain`.
pub fn planned_route_overrides(
    port_value: &str,
    mode: RouteMode,
    hostname: &str,
    bind_host: Option<&str>,
    port_var: Option<&str>,
    host_var: Option<&str>,
) -> BTreeMap<String, (String, &'static str, &'static str)> {
    let mut overrides = BTreeMap::new();
    overrides.insert(
        port_var.unwrap_or("PORT").to_string(),
        (port_value.to_string(), "route.portVar", "port"),
    );
    let bind = match mode {
        RouteMode::Proxy => Some(bind_host.unwrap_or("127.0.0.1")),
        RouteMode::Direct => bind_host,
    };
    if let Some(host) = bind {
        overrides.insert(
            host_var.unwrap_or("HOST").to_string(),
            (host.to_string(), "route.bindHost", "bindHost"),
        );
    } else if let Some(key) = host_var {
        overrides.insert(
            key.to_string(),
            (hostname.to_string(), "route.hostVar", "hostname"),
        );
    }
    overrides
}

/// Apply the final route environment overrides.
/// A direct hostVar alone exports the hostname without forcing an interface.
pub fn apply_route_environment(
    env: &mut BTreeMap<String, String>,
    port: u16,
    mode: RouteMode,
    hostname: &str,
    bind_host: Option<&str>,
    port_var: Option<&str>,
    host_var: Option<&str>,
) {
    let port_text = port.to_string();
    for (key, (value, _, _)) in
        planned_route_overrides(&port_text, mode, hostname, bind_host, port_var, host_var)
    {
        env.insert(key, value);
    }
}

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
    shared: bool,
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
        port_var,
        host_var,
        app_port,
        link,
    ) = match service_route {
        ServiceRouteConfig::Enabled(false) => return None,
        ServiceRouteConfig::Enabled(true) => (
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            vec![],
            None,
            None,
            None,
            true,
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

    let mut labels = vec![slugify(env_name)];
    if !worktree.is_main && !shared {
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
        Some(format!(
            "{}.{}",
            slugify(&config.project),
            config.routing.tld
        ))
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
        port_var,
        host_var,
        app_port,
        https,
        proxy_port,
        link,
        cookie_domain,
    })
}

/// Properties available to templates from a selected service environment.
#[derive(Debug, Clone)]
struct ServiceEndpointRef {
    environment: String,
    exports: BTreeMap<String, serde_json::Value>,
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

// Declaration order controls interpolation. Keep the existing deterministic
// encoding once the application value has been constructed.
fn compact_json(mut value: serde_json::Value) -> String {
    value.sort_all_objects();
    value.to_string()
}

pub(crate) fn export_value_to_string(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Null => String::new(),
        serde_json::Value::Bool(b) => b.to_string(),
        serde_json::Value::Number(n) => n.to_string(),
        serde_json::Value::Array(_) | serde_json::Value::Object(_) => compact_json(value.clone()),
    }
}

impl ServiceEndpointRef {
    fn with_environment(mut self, name: &str, endpoint: Option<&str>) -> RuntreeResult<Self> {
        self.environment = name.into();
        if let Some(raw) = endpoint {
            let url = url::Url::parse(raw).map_err(|_| {
                RuntreeError::new(
                    "CONFIG_INVALID",
                    "Invalid remote URL",
                    ExitCode::InvalidArgs,
                )
            })?;
            let origin = url.origin().ascii_serialization();
            self.ws_origin = Some(http_origin_to_ws(&origin));
            self.origin = Some(origin);
            self.url = Some(raw.into());
            self.public_url = Some(raw.into());
            self.hostname = url.host_str().map(String::from);
            self.port = url.port_or_known_default().map(|p| p.to_string());
        }
        Ok(self)
    }

    fn export_value(&self, path: &str) -> Option<&serde_json::Value> {
        crate::composition::lookup_export_path(&self.exports, path)
    }

    fn property(&self, field: &str) -> Option<Cow<'_, str>> {
        match field {
            "environment" => Some(Cow::Borrowed(self.environment.as_str())),
            "origin" => self.origin.as_deref().map(Cow::Borrowed),
            "wsOrigin" => self.ws_origin.as_deref().map(Cow::Borrowed),
            "url" => self.url.as_deref().map(Cow::Borrowed),
            "localUrl" => self.local_url.as_deref().map(Cow::Borrowed),
            "publicUrl" => self.public_url.as_deref().map(Cow::Borrowed),
            "hostname" => self.hostname.as_deref().map(Cow::Borrowed),
            "port" => self.port.as_deref().map(Cow::Borrowed),
            "internalUrl" => self.internal_url.as_deref().map(Cow::Borrowed),
            _ if field.starts_with("ports.") => self
                .ports
                .get(&field[6..])
                .map(|s| Cow::Borrowed(s.as_str())),
            _ if field.starts_with("exports.") => self.export_value(&field[8..]).map(|v| match v {
                serde_json::Value::String(s) => Cow::Borrowed(s.as_str()),
                other => Cow::Owned(export_value_to_string(other)),
            }),
            _ => None,
        }
    }

    /// Services and tasks must agree on `port` even before the daemon allocates it.
    fn new(
        id: &str,
        route: Option<&ResolvedRouteSpec>,
        ports: BTreeMap<String, String>,
        detect_port: Option<u16>,
    ) -> Self {
        let port = if let Some(route) = route {
            Some(
                route
                    .allocated_port
                    .map(|p| p.to_string())
                    .unwrap_or_else(|| port_preview(id, None)),
            )
        } else {
            match ports.len() {
                0 => detect_port.map(|p| p.to_string()),
                1 => ports.values().next().cloned(),
                _ => None,
            }
        };
        let internal_url = route.zip(port.as_ref()).map(|(r, p)| {
            let scheme = if r.mode == RouteMode::Direct && r.https {
                "https"
            } else {
                "http"
            };
            format!("{scheme}://127.0.0.1:{p}")
        });
        Self {
            environment: String::new(),
            exports: BTreeMap::new(),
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

type ServiceExportTaints = BTreeMap<String, BTreeMap<String, crate::composition::ExportTaint>>;

struct ResolvedEnvFiles {
    vars: BTreeMap<String, String>,
    missing: Vec<String>,
    secret_keys: BTreeSet<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct TaintSignal {
    tainted: bool,
    mixed_json: bool,
}

#[derive(Debug, Clone, Copy)]
struct TemplateCtx<'a> {
    contexts: crate::composition::ContextInputs<'a>,
    sensitive: &'a std::cell::RefCell<runtree_protocol::SensitiveValues>,
    run_id: &'a str,
    project: &'a str,
    service_id: Option<&'a str>,
    scope: &'a str,
    worktree: &'a WorktreeInfo,
    worktree_db_slug: &'a str,
    worktree_slot: &'a str,
    env_name: &'a str,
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
    env_tainted: &'a BTreeSet<String>,
    env_json_taints: Option<&'a BTreeMap<String, crate::composition::ExportTaint>>,
    secret_patterns: &'a [String],
    service_export_taint: &'a ServiceExportTaints,
    taint_flag: Option<&'a std::cell::Cell<TaintSignal>>,
    missing_required_vars: Option<&'a std::cell::RefCell<BTreeSet<String>>>,
}

impl<'a> TemplateCtx<'a> {
    fn missing_context(&self, property: &str) -> RuntreeError {
        self.error(RuntreeError::new("CONTEXT_PROPERTY_UNAVAILABLE",
            format!("Selected configuration does not provide `{property}`"), ExitCode::InvalidArgs)
            .with_detail("property",property.into())
            .with_hint("Select a provider binding a record with this property. See `runtree docs --section composition`."))
    }

    fn with_env<'b>(
        &'b self,
        env_map: &'b BTreeMap<String, String>,
        env_tainted: &'b BTreeSet<String>,
    ) -> TemplateCtx<'b> {
        TemplateCtx {
            env_map,
            env_tainted,
            ..*self
        }
    }

    fn with_env_and_json<'b>(
        &'b self,
        env_map: &'b BTreeMap<String, String>,
        env_tainted: &'b BTreeSet<String>,
        env_json_taints: &'b BTreeMap<String, crate::composition::ExportTaint>,
    ) -> TemplateCtx<'b> {
        TemplateCtx {
            env_map,
            env_tainted,
            env_json_taints: Some(env_json_taints),
            ..*self
        }
    }

    fn with_taint<'b>(&'b self, flag: &'b std::cell::Cell<TaintSignal>) -> TemplateCtx<'b> {
        TemplateCtx {
            taint_flag: Some(flag),
            ..*self
        }
    }

    fn mark_tainted(&self) {
        if let Some(flag) = self.taint_flag {
            let mut cur = flag.get();
            cur.tainted = true;
            flag.set(cur);
        }
    }

    fn mark_mixed_json_tainted(&self) {
        if let Some(flag) = self.taint_flag {
            let mut cur = flag.get();
            cur.tainted = true;
            cur.mixed_json = true;
            flag.set(cur);
        }
    }

    fn error(&self, err: RuntreeError) -> RuntreeError {
        with_resolution_context(
            self.sensitive.borrow().redact_error(err),
            self.worktree,
            self.env_name,
            self.service_id,
            self.scope,
            "resolve",
        )
        .with_detail("field", self.scope.into())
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

fn is_mixed_structured_taint(taint: &crate::composition::ExportTaint) -> bool {
    matches!(
        taint,
        crate::composition::ExportTaint::Object { .. } | crate::composition::ExportTaint::Array(_)
    )
}

#[allow(clippy::too_many_arguments)]
fn expand_shell_vars(
    input: &str,
    sensitive: &std::cell::RefCell<runtree_protocol::SensitiveValues>,
    env_map: &BTreeMap<String, String>,
    env_tainted: &BTreeSet<String>,
    env_json_taints: Option<&BTreeMap<String, crate::composition::ExportTaint>>,
    secret_patterns: &[String],
    taint_flag: Option<&std::cell::Cell<TaintSignal>>,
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

        let (resolved, is_tainted, is_mixed_json) =
            if let Some(val) = env_map.get(var).filter(|v| !v.is_empty()) {
                let key_pat = runtree_protocol::matches_secret_pattern(var, secret_patterns);
                let mixed = !key_pat
                    && env_json_taints
                        .and_then(|jt| jt.get(var))
                        .is_some_and(is_mixed_structured_taint);
                let tainted = env_tainted.contains(var) || key_pat;
                (Some(val.clone()), tainted, mixed)
            } else if let Ok(val) = std::env::var(var)
                && !val.is_empty()
            {
                let tainted = runtree_protocol::matches_secret_pattern(var, secret_patterns);
                (Some(val), tainted, false)
            } else {
                (None, false, false)
            };

        if let Some(val) = resolved {
            if is_tainted {
                if let Some(flag) = taint_flag {
                    let mut cur = flag.get();
                    cur.tainted = true;
                    if is_mixed_json {
                        cur.mixed_json = true;
                    }
                    flag.set(cur);
                }
                if !is_mixed_json {
                    sensitive.borrow_mut().record_secret(&val);
                }
            }
            out.push_str(&val);
        } else if op == Some(":?") {
            if let Some(sink) = missing_required_vars {
                sink.borrow_mut().insert(var.to_string());
                out.push_str(&format!("<UNSET:{var}>"));
            } else {
                let custom = arg.map(str::trim).filter(|s| !s.is_empty());
                let msg = match custom {
                    Some(reason) => {
                        format!(
                            "Required environment variable \"{var}\" is unset or empty: {reason}"
                        )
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
            let value = arg.unwrap_or("");
            if runtree_protocol::matches_secret_pattern(var, secret_patterns) && !value.is_empty() {
                if let Some(flag) = taint_flag {
                    let mut cur = flag.get();
                    cur.tainted = true;
                    flag.set(cur);
                }
                sensitive.borrow_mut().record_secret(value);
            }
            out.push_str(value);
        }
    }
    out.push_str(&input[last_end..]);
    Ok(out)
}

#[derive(Debug, Clone)]
pub(super) struct CoalesceResolution {
    pub label: String,
    pub chosen_term: crate::template::CoalesceTerm,
}

enum TermEval {
    Present(serde_json::Value),
    Absent,
    Null,
}

enum ExprEval {
    Value {
        value: serde_json::Value,
        coalesce: Option<CoalesceResolution>,
    },
    Null {
        skipped_peers: Vec<String>,
    },
}

enum EnvEval {
    Value {
        value: String,
        tainted: bool,
        mixed_json: bool,
        json_taint: Option<crate::composition::ExportTaint>,
        coalesce: Option<CoalesceResolution>,
    },
    KeepExisting {
        skipped_peers: Vec<String>,
    },
}

fn service_property_unavailable(ctx: &TemplateCtx<'_>, property: &str) -> RuntreeError {
    ctx.error(
        RuntreeError::new(
            "SERVICE_PROPERTY_UNAVAILABLE",
            format!("Selected configuration does not provide `{property}`"),
            ExitCode::InvalidArgs,
        )
        .with_detail("property", property.into())
        .with_hint(
            "Check the selected environment's url, route, ports and exports. For multiple TCP ports use {{ ports.<name> }} or {{ services.<id>.ports.<name> }}.",
        ),
    )
}

fn eval_other_term(
    other: &str,
    raw_token: &str,
    ctx: &TemplateCtx<'_>,
) -> RuntreeResult<serde_json::Value> {
    let val = match other {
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
        "run.id" => ctx.run_id.to_owned(),
        "environment" => ctx
            .service_id
            .and_then(|id| ctx.service_endpoints.get(id))
            .map(|ep| ep.environment.clone())
            .unwrap_or_default(),
        "origin" => ctx
            .service_origin
            .or(ctx.service_url)
            .unwrap_or("")
            .to_string(),
        "wsOrigin" => ctx.service_ws_origin.unwrap_or("").to_string(),
        "url" => ctx.service_url.unwrap_or("").to_string(),
        "localUrl" => ctx
            .service_local_url
            .or(ctx.service_url)
            .unwrap_or("")
            .to_string(),
        "publicUrl" => ctx
            .service_public_url
            .or(ctx.service_url)
            .unwrap_or("")
            .to_string(),
        "hostname" => ctx.service_hostname.unwrap_or("").to_string(),
        "port" if ctx.service_port.is_none() && ctx.service_ports.is_some_and(|p| p.len() > 1) => {
            return Err(service_property_unavailable(ctx, other));
        }
        "port" => ctx.service_port.unwrap_or("").to_string(),
        "internalUrl" => ctx.service_internal_url.unwrap_or("").to_string(),
        _ => {
            if let Some(rest_slot) = other.strip_prefix("worktree.slot") {
                let trimmed = rest_slot.trim();
                if let Some(div_str) = trimmed.strip_prefix('%')
                    && let (Ok(slot_num), Ok(divisor)) = (
                        ctx.worktree_slot.parse::<u64>(),
                        div_str.trim().parse::<u64>(),
                    )
                    && divisor > 0
                {
                    return Ok(serde_json::Value::String((slot_num % divisor).to_string()));
                }
            }
            if let Some(port_name) = other.strip_prefix("ports.") {
                if let Some(ports_map) = ctx.service_ports
                    && let Some(val) = ports_map.get(port_name)
                {
                    return Ok(serde_json::Value::String(val.clone()));
                }
                return Ok(serde_json::Value::String(raw_token.to_string()));
            }
            raw_token.to_string()
        }
    };
    Ok(serde_json::Value::String(val))
}

fn eval_term(
    term: &crate::template::CoalesceTerm,
    ctx: &TemplateCtx<'_>,
    is_last: bool,
    raw_token: &str,
) -> RuntreeResult<TermEval> {
    use crate::template::CoalesceTerm;
    match term {
        CoalesceTerm::Literal(s) => Ok(TermEval::Present(serde_json::Value::String(s.clone()))),
        CoalesceTerm::Null => Ok(TermEval::Null),
        CoalesceTerm::ServiceRef(r) => {
            let Some(ep) = ctx.service_endpoints.get(&r.service) else {
                if r.optional {
                    return Ok(TermEval::Absent);
                }
                return Err(service_property_unavailable(ctx, &r.canonical_path()));
            };
            if let Some(export_path) = r.export_key() {
                if let Some(val) = ep.export_value(export_path) {
                    let taint =
                        lookup_export_taint(ctx.service_export_taint, &r.service, export_path);
                    if is_mixed_structured_taint(&taint) {
                        ctx.mark_mixed_json_tainted();
                    } else if taint.is_tainted() {
                        ctx.mark_tainted();
                    }
                    return Ok(TermEval::Present(val.clone()));
                }
                return Err(service_property_unavailable(ctx, &r.canonical_path()));
            }
            if let Some(val) = ep.property(&r.property) {
                return Ok(TermEval::Present(serde_json::Value::String(
                    val.into_owned(),
                )));
            }
            Err(service_property_unavailable(ctx, &r.canonical_path()))
        }
        CoalesceTerm::ContextRef(reference) => ctx
            .contexts
            .lookup(reference)
            .map(TermEval::Present)
            .ok_or_else(|| ctx.missing_context(reference)),
        CoalesceTerm::EnvVar(var_name) => {
            let (found, from_tainted, from_mixed_json) = if let Some(v) = ctx.env_map.get(var_name)
            {
                let key_pat =
                    runtree_protocol::matches_secret_pattern(var_name, ctx.secret_patterns);
                let mixed = !key_pat
                    && ctx
                        .env_json_taints
                        .and_then(|jt| jt.get(var_name))
                        .is_some_and(is_mixed_structured_taint);
                let t = ctx.env_tainted.contains(var_name) || key_pat;
                (Some(v.clone()), t, mixed)
            } else if let Ok(v) = std::env::var(var_name) {
                let t = runtree_protocol::matches_secret_pattern(var_name, ctx.secret_patterns);
                (Some(v), t, false)
            } else {
                (None, false, false)
            };
            if let Some(v) = found {
                if !v.is_empty() || is_last {
                    if from_tainted {
                        if from_mixed_json {
                            ctx.mark_mixed_json_tainted();
                        } else {
                            ctx.mark_tainted();
                            ctx.sensitive.borrow_mut().record_secret(&v);
                        }
                    }
                    return Ok(TermEval::Present(serde_json::Value::String(v)));
                }
                return Ok(TermEval::Absent);
            }
            if is_last {
                Ok(TermEval::Present(serde_json::Value::String(String::new())))
            } else {
                Ok(TermEval::Absent)
            }
        }
        CoalesceTerm::Other(other) => {
            Ok(TermEval::Present(eval_other_term(other, raw_token, ctx)?))
        }
    }
}

fn eval_template_expr(
    inner: &str,
    raw_token: &str,
    ctx: &TemplateCtx<'_>,
    field: &str,
) -> RuntreeResult<ExprEval> {
    use crate::template::{CoalesceTerm, TemplateExpr, parse_expr};
    let expr = parse_expr(inner).map_err(|err| ctx.error(err.into_runtree_error(field)))?;
    match expr {
        TemplateExpr::Single(term) => match eval_term(&term, ctx, true, raw_token)? {
            TermEval::Present(value) => Ok(ExprEval::Value {
                value,
                coalesce: None,
            }),
            TermEval::Null => Ok(ExprEval::Null {
                skipped_peers: Vec::new(),
            }),
            TermEval::Absent => unreachable!("single optional ref rejected by parse_expr"),
        },
        TemplateExpr::Coalesce(terms) => {
            let mut skipped_peers: Vec<String> = Vec::new();
            for (idx, term) in terms.iter().enumerate() {
                let is_last = idx + 1 == terms.len();
                match eval_term(term, ctx, is_last, raw_token)? {
                    TermEval::Absent => {
                        if let CoalesceTerm::ServiceRef(r) = term
                            && !skipped_peers.iter().any(|p| p == &r.service)
                        {
                            skipped_peers.push(r.service.clone());
                        }
                    }
                    TermEval::Null => {
                        return Ok(ExprEval::Null { skipped_peers });
                    }
                    TermEval::Present(value) => {
                        let label = if skipped_peers.is_empty() {
                            term.display_label()
                        } else {
                            format!(
                                "fallback: {} ({} not selected)",
                                term.display_label(),
                                skipped_peers.join(", ")
                            )
                        };
                        return Ok(ExprEval::Value {
                            value,
                            coalesce: Some(CoalesceResolution {
                                label,
                                chosen_term: term.clone(),
                            }),
                        });
                    }
                }
            }
            Ok(ExprEval::Null { skipped_peers })
        }
    }
}

fn lookup_export_taint(
    service_export_taint: &ServiceExportTaints,
    service_id: &str,
    export_path: &str,
) -> crate::composition::ExportTaint {
    let Some(taints) = service_export_taint.get(service_id) else {
        return crate::composition::ExportTaint::Clean;
    };
    if let Some(exact) = taints.get(export_path) {
        return exact.clone();
    }
    let mut best: Option<(&str, &crate::composition::ExportTaint)> = None;
    for (k, taint) in taints {
        if export_path.len() > k.len()
            && export_path.starts_with(k.as_str())
            && export_path.as_bytes()[k.len()] == b'.'
            && best.is_none_or(|(bk, _)| k.len() > bk.len())
        {
            best = Some((k.as_str(), taint));
        }
    }
    if let Some((k, taint)) = best {
        return taint.lookup_path(&export_path[k.len() + 1..]);
    }
    crate::composition::ExportTaint::Clean
}

fn term_mixed_json_taint(
    term: &crate::template::CoalesceTerm,
    ctx: &TemplateCtx<'_>,
) -> Option<crate::composition::ExportTaint> {
    match term {
        crate::template::CoalesceTerm::ServiceRef(r) => r.export_key().and_then(|export_path| {
            let t = lookup_export_taint(ctx.service_export_taint, &r.service, export_path);
            is_mixed_structured_taint(&t).then_some(t)
        }),
        crate::template::CoalesceTerm::EnvVar(var_name) => ctx
            .env_json_taints
            .and_then(|jt| jt.get(var_name))
            .filter(|t| is_mixed_structured_taint(t))
            .cloned(),
        _ => None,
    }
}

fn interpolate_env_value(
    input: &str,
    ctx: &TemplateCtx<'_>,
    field: &str,
) -> RuntreeResult<EnvEval> {
    let taint = std::cell::Cell::new(TaintSignal::default());
    let tracked = ctx.with_taint(&taint);
    if let Some(inner) = crate::template::exact_standalone_expr(input)
        && let Ok(expr) = crate::template::parse_expr(inner)
    {
        if matches!(
            expr,
            crate::template::TemplateExpr::Coalesce(_)
                | crate::template::TemplateExpr::Single(crate::template::CoalesceTerm::Null)
        ) {
            return match eval_template_expr(inner, input, &tracked, field)? {
                ExprEval::Null { skipped_peers } => Ok(EnvEval::KeepExisting { skipped_peers }),
                ExprEval::Value { value, coalesce } => {
                    let json_taint = coalesce
                        .as_ref()
                        .and_then(|c| term_mixed_json_taint(&c.chosen_term, &tracked));
                    let rendered =
                        export_value_to_string(&value).replace("$${", ESCAPED_DOLLAR_BRACE);
                    let expanded = expand_shell_vars(
                        &rendered,
                        tracked.sensitive,
                        tracked.env_map,
                        tracked.env_tainted,
                        tracked.env_json_taints,
                        tracked.secret_patterns,
                        tracked.taint_flag,
                        tracked.missing_required_vars,
                    )
                    .map_err(|err| tracked.error(err))?
                    .replace(ESCAPED_DOLLAR_BRACE, "${");
                    let sig = taint.get();
                    Ok(EnvEval::Value {
                        value: expanded,
                        tainted: sig.tainted,
                        mixed_json: sig.mixed_json,
                        json_taint,
                        coalesce,
                    })
                }
            };
        }
        if let crate::template::TemplateExpr::Single(term) = expr {
            let json_taint = term_mixed_json_taint(&term, &tracked);
            let value = interpolate_string(input, &tracked)?;
            let sig = taint.get();
            return Ok(EnvEval::Value {
                value,
                tainted: sig.tainted,
                mixed_json: sig.mixed_json,
                json_taint,
                coalesce: None,
            });
        }
    }
    let standalone_shell_jt = SHELL_VAR_RE
        .captures(input.trim())
        .filter(|caps| caps.get(0).is_some_and(|m| m.as_str() == input.trim()))
        .and_then(|caps| {
            let var = &caps[1];
            ctx.env_json_taints
                .and_then(|jt| jt.get(var))
                .filter(|t| is_mixed_structured_taint(t))
                .cloned()
        });
    let value = interpolate_string(input, &tracked)?;
    let sig = taint.get();
    Ok(EnvEval::Value {
        value,
        tainted: sig.tainted,
        mixed_json: sig.mixed_json,
        json_taint: standalone_shell_jt,
        coalesce: None,
    })
}

fn interpolate_string(input: &str, ctx: &TemplateCtx<'_>) -> RuntreeResult<String> {
    // Support Docker-Compose-style `$${VAR}` -> literal `${VAR}` escaping across all passes.
    let mut current = input.replace("$${", ESCAPED_DOLLAR_BRACE);
    for _ in 0..3 {
        let spans = crate::template::scan_templates(&current);
        let mut next = String::with_capacity(current.len());
        let mut cursor = 0usize;
        for span in spans {
            next.push_str(&current[cursor..span.start]);
            let inner = span.inner.trim();
            match eval_template_expr(inner, span.raw(&current), ctx, ctx.scope)? {
                ExprEval::Value { value, .. } => next.push_str(&export_value_to_string(&value)),
                ExprEval::Null { .. } => {
                    return Err(ctx.error(
                        RuntreeError::new(
                            "TEMPLATE_INVALID",
                            "`?? null` cannot be embedded inside a string value",
                            ExitCode::InvalidArgs,
                        )
                        .with_hint(
                            "Provide a string fallback (for example `?? \"\"` or `?? \"https://fallback.example.test\"`) when embedding inside text or commands.",
                        ),
                    ));
                }
            }
            cursor = span.end;
        }
        next.push_str(&current[cursor..]);
        let expanded = expand_shell_vars(
            &next,
            ctx.sensitive,
            ctx.env_map,
            ctx.env_tainted,
            ctx.env_json_taints,
            ctx.secret_patterns,
            ctx.taint_flag,
            ctx.missing_required_vars,
        )
        .map_err(|err| ctx.error(err))?;
        if expanded == current {
            break;
        }
        current = expanded;
    }
    Ok(current.replace(ESCAPED_DOLLAR_BRACE, "${"))
}

fn lookup_standalone_value(
    input: &str,
    ctx: &TemplateCtx<'_>,
) -> RuntreeResult<Option<(serde_json::Value, crate::composition::ExportTaint)>> {
    let Some(inner) = crate::template::exact_standalone_expr(input) else {
        return Ok(None);
    };
    let expr = crate::template::parse_expr(inner)
        .map_err(|err| ctx.error(err.into_runtree_error(ctx.scope)))?;
    match expr {
        crate::template::TemplateExpr::Coalesce(_)
        | crate::template::TemplateExpr::Single(crate::template::CoalesceTerm::Null) => {
            let flag = std::cell::Cell::new(TaintSignal::default());
            let tracked = ctx.with_taint(&flag);
            match eval_template_expr(inner, input, &tracked, ctx.scope)? {
                ExprEval::Value { value, coalesce } => {
                    let t = if let Some(ref c) = coalesce
                        && let crate::template::CoalesceTerm::ServiceRef(r) = &c.chosen_term
                        && let Some(export_path) = r.export_key()
                    {
                        lookup_export_taint(ctx.service_export_taint, &r.service, export_path)
                    } else if flag.get().tainted {
                        crate::composition::ExportTaint::Tainted
                    } else {
                        crate::composition::ExportTaint::Clean
                    };
                    if is_mixed_structured_taint(&t) {
                        ctx.mark_mixed_json_tainted();
                    } else if t.is_tainted() {
                        ctx.mark_tainted();
                    }
                    Ok(Some((value, t)))
                }
                ExprEval::Null { .. } => Ok(Some((
                    serde_json::Value::Null,
                    crate::composition::ExportTaint::Clean,
                ))),
            }
        }
        crate::template::TemplateExpr::Single(crate::template::CoalesceTerm::ContextRef(r)) => ctx
            .contexts
            .lookup(&r)
            .map(|v| Some((v, crate::composition::ExportTaint::Clean)))
            .ok_or_else(|| ctx.missing_context(&r)),
        crate::template::TemplateExpr::Single(crate::template::CoalesceTerm::ServiceRef(r)) => {
            if let Some(export_path) = r.export_key()
                && let Some(ep) = ctx.service_endpoints.get(&r.service)
            {
                if let Some(val) = ep.export_value(export_path) {
                    let t = lookup_export_taint(ctx.service_export_taint, &r.service, export_path);
                    if is_mixed_structured_taint(&t) {
                        ctx.mark_mixed_json_tainted();
                    } else if t.is_tainted() {
                        ctx.mark_tainted();
                    }
                    return Ok(Some((val.clone(), t)));
                }
                return Err(service_property_unavailable(ctx, &r.canonical_path()));
            }
            Ok(None)
        }
        _ => Ok(None),
    }
}

fn record_tainted_rendered_string(
    rendered: &str,
    sig: TaintSignal,
    sensitive: &std::cell::RefCell<runtree_protocol::SensitiveValues>,
) {
    if sig.tainted && !(sig.mixed_json && rendered.trim().starts_with(['{', '['])) {
        sensitive.borrow_mut().record_secret(rendered);
    }
}

fn interpolate_probe_string(raw: &str, ctx: &TemplateCtx<'_>) -> RuntreeResult<String> {
    let flag = std::cell::Cell::new(TaintSignal::default());
    let rendered = interpolate_string(raw, &ctx.with_taint(&flag))?;
    record_tainted_rendered_string(&rendered, flag.get(), ctx.sensitive);
    Ok(rendered)
}

fn interpolate_json_value(
    val: &serde_json::Value,
    ctx: &TemplateCtx<'_>,
) -> RuntreeResult<serde_json::Value> {
    let (rendered, taint) = render_json(val, ctx, false, None)?;
    if taint.is_tainted() {
        taint.record_tainted_values(&rendered, &mut ctx.sensitive.borrow_mut());
    }
    Ok(rendered)
}

fn render_json(
    val: &serde_json::Value,
    ctx: &TemplateCtx<'_>,
    render_keys: bool,
    mut trace: Option<(&mut Vec<serde_json::Value>, String)>,
) -> RuntreeResult<(serde_json::Value, crate::composition::ExportTaint)> {
    match val {
        serde_json::Value::String(s) => {
            if let Some(structured) = lookup_standalone_value(s, ctx)? {
                return Ok(structured);
            }
            let flag = std::cell::Cell::new(TaintSignal::default());
            let rendered = interpolate_string(s, &ctx.with_taint(&flag))?;
            let sig = flag.get();
            let t = if sig.tainted {
                if sig.mixed_json {
                    ctx.mark_mixed_json_tainted();
                } else {
                    ctx.mark_tainted();
                }
                record_tainted_rendered_string(&rendered, sig, ctx.sensitive);
                crate::composition::ExportTaint::Tainted
            } else {
                crate::composition::ExportTaint::Clean
            };
            Ok((serde_json::Value::String(rendered), t))
        }
        serde_json::Value::Array(arr) => {
            let mut out = Vec::with_capacity(arr.len());
            let mut elem_taints = Vec::with_capacity(arr.len());
            let mut any_tainted = false;
            for (i, v) in arr.iter().enumerate() {
                let child = trace
                    .as_mut()
                    .map(|(changes, path)| (&mut **changes, format!("{path}[{i}]")));
                let (rv, rt) = render_json(v, ctx, render_keys, child)?;
                if rt.is_tainted() {
                    any_tainted = true;
                }
                elem_taints.push(rt);
                out.push(rv);
            }
            let t = if any_tainted {
                crate::composition::ExportTaint::Array(elem_taints)
            } else {
                crate::composition::ExportTaint::Clean
            };
            Ok((serde_json::Value::Array(out), t))
        }
        serde_json::Value::Object(map) => {
            let mut out = serde_json::Map::with_capacity(map.len());
            let mut tainted_keys = BTreeSet::new();
            let mut taint_map = BTreeMap::new();
            let mut seen = BTreeMap::new();
            for (i, (k, v)) in map.iter().enumerate() {
                let (key, key_tainted) = if render_keys {
                    let kflag = std::cell::Cell::new(TaintSignal::default());
                    let rk = interpolate_string(k, &ctx.with_taint(&kflag))?;
                    let ksig = kflag.get();
                    if ksig.tainted {
                        ctx.mark_tainted();
                        record_tainted_rendered_string(&rk, ksig, ctx.sensitive);
                    }
                    (rk, ksig.tainted)
                } else {
                    (k.clone(), false)
                };
                let child = trace.as_mut().map(|(changes, path)| {
                    if let Some(prior) = seen.insert(key.clone(), i) {
                        changes.push(crate::composition::fields::overwrite(path, prior, i));
                    }
                    (&mut **changes, format!("{path}[{i}]"))
                });
                let (rv, rt) = render_json(v, ctx, render_keys, child)?;
                if key_tainted {
                    tainted_keys.insert(key.clone());
                }
                if rt.is_tainted() {
                    taint_map.insert(key.clone(), rt);
                } else {
                    taint_map.remove(&key);
                }
                out.insert(key, rv);
            }
            let t = if tainted_keys.is_empty() && taint_map.is_empty() {
                crate::composition::ExportTaint::Clean
            } else {
                crate::composition::ExportTaint::Object {
                    tainted_keys,
                    values: taint_map,
                }
            };
            Ok((serde_json::Value::Object(out), t))
        }
        other => Ok((other.clone(), crate::composition::ExportTaint::Clean)),
    }
}

/// Applies RFC 7396 JSON Merge Patch recursively (`null` removes keys; objects merge; scalars/arrays replace).
pub(crate) fn json_merge_patch(target: &mut serde_json::Value, patch: serde_json::Value) {
    match patch {
        serde_json::Value::Object(patch_map) => {
            if !target.is_object() {
                *target = serde_json::Value::Object(serde_json::Map::new());
            }
            let target_map = target.as_object_mut().expect("object target");
            for (k, v) in patch_map {
                if v.is_null() {
                    target_map.shift_remove(&k);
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
    env_tainted: &mut BTreeSet<String>,
    env_json_taints: &mut BTreeMap<String, crate::composition::ExportTaint>,
    explicit_keys: &mut BTreeSet<String>,
    env_warnings: &mut Vec<String>,
    applied_patches: &mut usize,
    assumed_patch_targets: &mut Vec<String>,
    owner_label: &str,
    base_ctx: &TemplateCtx<'_>,
    mut trace: Option<&mut EnvironmentTrace>,
) -> RuntreeResult<()> {
    let scope_label = base_ctx.scope;
    for (k, raw_val) in env_json {
        let changes = trace.as_deref_mut().map(|t| {
            (
                t.changes
                    .entry(format!("{scope_label}.envJson.{k}"))
                    .or_default(),
                "envJson".into(),
            )
        });
        let (rendered, mut val_taint) = render_json(
            raw_val,
            &base_ctx.with_env_and_json(env_map, env_tainted, env_json_taints),
            true,
            changes,
        )?;
        if runtree_protocol::matches_secret_pattern(k, base_ctx.secret_patterns) {
            val_taint = crate::composition::ExportTaint::Tainted;
        }
        if val_taint.is_tainted() {
            let mut sv = base_ctx.sensitive.borrow_mut();
            val_taint.record_tainted_values(&rendered, &mut sv);
        }
        let serialized = compact_json(rendered);
        if matches!(val_taint, crate::composition::ExportTaint::Tainted) {
            base_ctx.sensitive.borrow_mut().record_secret(&serialized);
        }
        if val_taint.is_tainted() {
            env_tainted.insert(k.clone());
            env_json_taints.insert(k.clone(), val_taint);
        } else {
            env_tainted.remove(k);
            env_json_taints.remove(k);
        }
        env_map.insert(k.clone(), serialized);
        explicit_keys.insert(k.clone());
    }
    for (k, raw_patch) in env_json_patch {
        let mut changes = trace.as_deref_mut().map(|t| {
            t.changes
                .entry(format!("{scope_label}.envJsonPatch.{k}"))
                .or_default()
        });
        let (rendered_patch, patch_taint) = render_json(
            raw_patch,
            &base_ctx.with_env_and_json(env_map, env_tainted, env_json_taints),
            true,
            changes.as_deref_mut().map(|c| (c, "envJsonPatch".into())),
        )?;
        let mut base_val = match env_map.get(k) {
            Some(existing_str) if !existing_str.trim().is_empty() => {
                *applied_patches += 1;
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
                assumed_patch_targets.push(format!("{owner_label}:{k}"));
                serde_json::Value::Object(serde_json::Map::new())
            }
        };
        let mut base_taint = env_json_taints.get(k).cloned().unwrap_or_else(|| {
            if env_tainted.contains(k) {
                crate::composition::ExportTaint::Tainted
            } else {
                crate::composition::ExportTaint::Clean
            }
        });
        if let Some(changes) = changes {
            crate::composition::fields::patch_changes(
                Some(&base_val),
                &rendered_patch,
                &[],
                changes,
            );
        }
        base_taint.merge_patch(&base_val, &rendered_patch, patch_taint);
        json_merge_patch(&mut base_val, rendered_patch);
        if runtree_protocol::matches_secret_pattern(k, base_ctx.secret_patterns) {
            base_taint = crate::composition::ExportTaint::Tainted;
        }
        if base_taint.is_tainted() {
            let mut sv = base_ctx.sensitive.borrow_mut();
            base_taint.record_tainted_values(&base_val, &mut sv);
        }
        let serialized = compact_json(base_val);
        if matches!(base_taint, crate::composition::ExportTaint::Tainted) {
            base_ctx.sensitive.borrow_mut().record_secret(&serialized);
        }
        if base_taint.is_tainted() {
            env_tainted.insert(k.clone());
            env_json_taints.insert(k.clone(), base_taint);
        } else {
            env_tainted.remove(k);
            env_json_taints.remove(k);
        }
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
        let mut err = RuntreeError::new(
            "PATH_ESCAPE",
            format!("envFile \"{rel}\" escapes repository root"),
            ExitCode::InvalidArgs,
        );
        if rel.contains("..") {
            err = err.with_hint(
                "`envFiles` paths are resolved relative to `dir` first and then the checkout root; reference repository-root files directly without `..` (e.g. `.env.example`).",
            );
        }
        return Err(err);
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
            let canon_root =
                fs::canonicalize(root).unwrap_or_else(|_| normalize_lexical_path(root));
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
    pub preparation_pending: bool,
    pub setup: Option<&'a WorktreeHydrateResult>,
    pub pending: BTreeSet<String>,
    pub unverified: BTreeSet<String>,
    pub missing: BTreeSet<String>,
}

impl EnvFilePreview<'_> {
    fn pending_source(
        &mut self,
        candidate: &Path,
        main: &Path,
        sensitive: &runtree_protocol::SensitiveValues,
    ) -> RuntreeResult<Option<PathBuf>> {
        let Some(plan) = self.setup else {
            return Ok(None);
        };
        let path = normalize_lexical_path(candidate);
        let wt_root = normalize_lexical_path(Path::new(&plan.worktree_path));
        let Ok(rel) = path.strip_prefix(&wt_root) else {
            return Ok(None);
        };
        if !plan
            .would_copy
            .iter()
            .chain(&plan.would_symlink)
            .map(|p| normalize_lexical_path(Path::new(p)))
            .any(|p| rel.starts_with(&p))
        {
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
        self.pending.insert(sensitive.redact(&label));
        Ok(Some(source))
    }

    fn record_missing(
        &mut self,
        candidate: &Path,
        worktree: &Path,
        sensitive: &runtree_protocol::SensitiveValues,
    ) {
        let path = normalize_lexical_path(candidate);
        let wt_root = normalize_lexical_path(worktree);
        let rel = path.strip_prefix(&wt_root).ok();
        let label = sensitive.redact(&rel.unwrap_or(&path).to_string_lossy());
        let uncertain = self.preparation_pending
            || self.setup.is_some_and(|plan| {
                rel.is_some_and(|rel| {
                    plan.would_clone
                        .iter()
                        .map(|p| normalize_lexical_path(Path::new(p)))
                        .any(|p| rel.starts_with(&p))
                })
            });
        if uncertain {
            self.unverified.insert(label);
        } else {
            self.missing.insert(label);
        }
    }
}

fn contains_unexpanded_shell_var(value: &str) -> bool {
    let bytes = value.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    while i + 3 < len {
        if bytes[i] == b'$' && bytes[i + 1] == b'{' {
            let mut preceding_dollars = 0usize;
            let mut back = i;
            while back > 0 && bytes[back - 1] == b'$' {
                preceding_dollars += 1;
                back -= 1;
            }
            if preceding_dollars.is_multiple_of(2) {
                let mut j = i + 2;
                if j < len && (bytes[j].is_ascii_alphabetic() || bytes[j] == b'_') {
                    j += 1;
                    while j < len && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') {
                        j += 1;
                    }
                    if j < len && bytes[j] == b'}' {
                        return true;
                    }
                    if j < len
                        && matches!(bytes[j], b':' | b'-' | b'?' | b'+')
                        && value[j..].contains('}')
                    {
                        return true;
                    }
                }
            }
        }
        i += 1;
    }
    false
}

#[allow(clippy::too_many_arguments)]
fn resolve_env_files(
    base_dir: &Path,
    fallback_dir: &Path,
    service_dir: &str,
    allowed_roots: &[&Path; 2],
    files: &[EnvFileEntry],
    allow_missing_required: bool,
    missing_required_out: &mut BTreeSet<String>,
    missing_templates_out: &mut BTreeMap<String, String>,
    loaded_files_out: &mut BTreeSet<String>,
    mut unexpanded_vars_out: Option<&mut BTreeMap<String, String>>,
    mut preview: Option<&mut EnvFilePreview<'_>>,
    sensitive: &runtree_protocol::SensitiveValues,
    mut trace: Option<(&mut EnvironmentTrace, &str, &str)>,
) -> RuntreeResult<ResolvedEnvFiles> {
    let [worktree, main] = *allowed_roots;
    let mut out = BTreeMap::new();
    let mut missing = Vec::new();
    let mut secret_keys = BTreeSet::new();
    for (index, entry) in files.iter().enumerate() {
        let rel = entry.path().trim();
        let p1 = base_dir.join(rel);
        let p2 = fallback_dir.join(rel);
        ensure_confined_env_file(rel, &p1, allowed_roots)?;
        ensure_confined_env_file(rel, &p2, allowed_roots)?;
        let mut target = None;
        let mut from_pending = false;
        for path in [&p1, &p2] {
            if path.is_file() {
                target = Some(path.clone());
                break;
            }
            if let Some(preview) = preview.as_deref_mut() {
                target = preview.pending_source(path, main, sensitive)?;
                if target.is_some() {
                    from_pending = true;
                    break;
                }
            }
        }
        if let Some(target) = target {
            let norm = normalize_lexical_path(&target);
            let label = norm
                .strip_prefix(normalize_lexical_path(worktree))
                .or_else(|_| norm.strip_prefix(normalize_lexical_path(main)))
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|_| rel.to_string());
            let clean_label = sensitive.redact(&label);
            if !from_pending {
                loaded_files_out.insert(clean_label.clone());
            }
            let trace_label = if from_pending {
                format!("{clean_label} (pending setup)")
            } else {
                clean_label.clone()
            };
            if let Some((trace, id, _)) = trace.as_mut() {
                trace.loaded_file(id, &trace_label);
            }
            for (k, v) in load_dotenv_file(&target) {
                if let Some((trace, id, scope)) = trace.as_mut() {
                    trace.file(id, scope, index, &k, &trace_label);
                }
                if let Some(unexpanded) = unexpanded_vars_out.as_deref_mut() {
                    if contains_unexpanded_shell_var(&v) {
                        unexpanded.insert(k.clone(), clean_label.clone());
                    } else {
                        unexpanded.remove(&k);
                    }
                }
                if entry.is_secret() {
                    secret_keys.insert(k.clone());
                } else {
                    secret_keys.remove(&k);
                }
                out.insert(k, v);
            }
        } else {
            let sibling_template = find_env_file_template(base_dir, fallback_dir, rel);
            if let Some(ref tpl) = sibling_template {
                missing_templates_out.insert(sensitive.redact(rel), sensitive.redact(tpl));
            }
            if entry.is_required() {
                if let Some(preview) = preview.as_deref_mut() {
                    preview.record_missing(&p1, worktree, sensitive);
                }
                if allow_missing_required {
                    missing_required_out.insert(sensitive.redact(rel));
                } else {
                    let mut paths = [p1, p2]
                        .map(|p| normalize_lexical_path(&std::path::absolute(&p).unwrap_or(p)))
                        .to_vec();
                    paths.dedup();
                    let norm_dir = service_dir
                        .trim()
                        .trim_start_matches("./")
                        .trim_end_matches('/');
                    let path_note = if !norm_dir.is_empty() && norm_dir != "." {
                        let rel_clean = rel.trim_start_matches("./");
                        if let Some(stripped) = rel_clean
                            .strip_prefix(&format!("{norm_dir}/"))
                            .filter(|s| !s.is_empty())
                        {
                            format!(
                                "`envFiles` paths resolve relative to service dir \"{norm_dir}\" first (then worktree/repo root); did you mean \"{stripped}\"? "
                            )
                        } else if paths.len() > 1 {
                            format!(
                                "`envFiles` resolves relative to service dir \"{norm_dir}\" first, then worktree/repo root. "
                            )
                        } else {
                            String::new()
                        }
                    } else {
                        String::new()
                    };
                    let base_hint = match sibling_template {
                        Some(tpl) => format!(
                            "Found template \"{tpl}\" — run `cp {tpl} {rel}` (or `runtree wt setup --from-example`) and fill local values. Pass `--dry-run --allow-missing-env` to preview structure without local secrets."
                        ),
                        None => format!(
                            "Create \"{rel}\" before running against this environment (or pass `--dry-run --allow-missing-env` to preview structure without local secrets)."
                        ),
                    };
                    let hint = format!("{path_note}{base_hint}");
                    return Err(RuntreeError::new(
                        "REQUIRED_ENV_FILE_MISSING",
                        format!(
                            "Required envFile \"{rel}\" not found at {}",
                            paths[0].display()
                        ),
                        ExitCode::InvalidArgs,
                    )
                    .with_detail("file", serde_json::json!(rel))
                    .with_detail("resolvedPath", serde_json::json!(paths[0]))
                    .with_detail("searchedPaths", serde_json::json!(paths))
                    .with_hint(hint));
                }
            } else {
                missing.push(sensitive.redact(rel));
            }
        }
    }
    Ok(ResolvedEnvFiles {
        vars: out,
        missing,
        secret_keys,
    })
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
            let flag = std::cell::Cell::new(TaintSignal::default());
            let final_url = interpolate_string(raw_url, &ctx.with_taint(&flag))?;
            record_tainted_rendered_string(&final_url, flag.get(), ctx.sensitive);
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
            let flag = std::cell::Cell::new(TaintSignal::default());
            let tracked = ctx.with_taint(&flag);
            let base_url = interpolate_string(&obj.url, &tracked)?;
            let mut interpolated_query = BTreeMap::new();
            for (k, v) in &obj.query {
                let qflag = std::cell::Cell::new(TaintSignal::default());
                let qv = interpolate_string(v, &ctx.with_taint(&qflag))?;
                let qsig = qflag.get();
                if qsig.tainted {
                    record_tainted_rendered_string(&qv, qsig, ctx.sensitive);
                    if !runtree_protocol::is_globally_redactable(&qv) {
                        let mut cur = flag.get();
                        cur.tainted = true;
                        flag.set(cur);
                    }
                }
                interpolated_query.insert(k.clone(), qv);
            }
            let final_url = merge_query_params(&base_url, &interpolated_query);
            record_tainted_rendered_string(&final_url, flag.get(), ctx.sensitive);
            let label = match obj.label.as_deref() {
                Some(l) => {
                    let lflag = std::cell::Cell::new(TaintSignal::default());
                    let rendered = interpolate_string(l, &ctx.with_taint(&lflag))?;
                    record_tainted_rendered_string(&rendered, lflag.get(), ctx.sensitive);
                    rendered
                }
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
                    .unwrap()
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
            compute_route_spec(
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
    insert_runtree_var(
        &mut env_base,
        "RUNTREE_PROJECT".into(),
        config.project.clone(),
    );
    insert_runtree_var(&mut env_base, "RUNTREE_RUN_ID".into(), run_id.clone());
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

    // Expose the local route certificate independently of the outbound proxy.
    let has_proxy_https_route = config.routing.enabled
        && config.routing.https
        && service_routes.values().any(|r| {
            r.as_ref()
                .map(|spec| spec.mode == RouteMode::Proxy)
                .unwrap_or(false)
        });
    if has_proxy_https_route {
        let ca_file = resolved_routing_cert
            .clone()
            .or_else(|| ca_cert_path().ok().map(|p| p.to_string_lossy().to_string()));
        if let Some(ca) = ca_file {
            insert_runtree_var(&mut env_base, "RUNTREE_ROUTING_CA_CERT".into(), ca);
        }
    }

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
            scope: &svc_scope,
            service_id: Some(svc_id),
            worktree,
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
            );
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
                // A repository provider must not inherit the first consumer's worktree
                // or unrelated endpoint variables. Bind dependencies explicitly via env.
                svc_env.retain(|key, _| !runtree_env.contains_key(key) || key == "RUNTREE_PROJECT");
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
                    service_id: Some(env_from_id.as_str()),
                    scope: &format!("services.{}.ready", resolved_services[svc_idx].id),
                    worktree,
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
        if mirror_to_health {
            if let Some(ref mut h) = resolved_services[svc_idx].health {
                h.command = rendered_cmd;
                h.command_env = Some(merged_env);
            }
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
                    service_id: Some(env_from_id.as_str()),
                    scope: &format!("services.{}.health", resolved_services[svc_idx].id),
                    worktree,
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
            scope: &config_path,
            service_id: chk.env_from.as_deref(),
            worktree,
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
        routing_https: config.routing.https,
        routing_port: config.routing.effective_port(),
        routing_bind: runtime_env.effective_bind,
        routing_tld: config.routing.tld.clone(),
        routing_public_url: runtime_env.public_url,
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
    resolve_task_context(
        config,
        &deployment.repo_root,
        &deployment.worktree,
        &deployment.env_name,
        Some(deployment),
        task_id,
        env_overrides,
    )
}

pub fn resolve_preparation(
    config: &RuntreeConfig,
    repo_root: &str,
    worktree: &WorktreeInfo,
    selection: &str,
    task_id: &str,
) -> RuntreeResult<ResolvedTask> {
    resolve_task_context(
        config,
        repo_root,
        worktree,
        selection,
        None,
        task_id,
        &BTreeMap::new(),
    )
}

pub fn task_lock_key(
    scope: ServiceScope,
    task_id: &str,
    repo_root: &str,
    worktree: &WorktreeInfo,
    run_id: &str,
) -> String {
    let owner = match scope {
        ServiceScope::Run => run_id,
        ServiceScope::Worktree => &worktree.path,
        ServiceScope::Repository => repo_root,
    };
    format!("task:{scope:?}:{task_id}:{owner}")
}

fn resolve_task_context(
    config: &RuntreeConfig,
    repo_root: &str,
    worktree: &WorktreeInfo,
    selection: &str,
    deployment: Option<&ResolvedDeployment>,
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
            "No tasks are defined under `tasks:` in the active configuration.".to_string()
        } else {
            format!("Available tasks: {}", available.join(", "))
        })
    })?;

    let run_id = crate::composition::run_id(repo_root, &worktree.path, selection);
    let root_path = Path::new(repo_root);
    let wt_path = if task_cfg.scope == ServiceScope::Repository {
        root_path
    } else {
        Path::new(&worktree.path)
    };
    let services = deployment.map_or(&[][..], |d| d.services.as_slice());
    let task_cwd_path = if task_cfg.dir == "." {
        wt_path.to_path_buf()
    } else {
        wt_path.join(&task_cfg.dir)
    };
    let task_cwd = task_cwd_path.to_string_lossy().to_string();

    let mut env_map = if let Some(ref env_from) = task_cfg.env_from {
        services.iter().find(|s| &s.id == env_from).ok_or_else(||
            RuntreeError::new("SERVICE_NOT_SELECTED",
                format!("Task `{task_id}` requires `{env_from}` through envFrom"), ExitCode::InvalidArgs)
                .with_hint(format!("Choose a run containing `{env_from}` or pass --select {env_from}=<environment>.")))?.env.clone()
    } else {
        deployment
            .filter(|_| task_cfg.scope == ServiceScope::Run)
            .map(|d| d.env.clone())
            .unwrap_or_default()
    };

    let task_db_slug = db_slug(&worktree.slug);
    let task_slot_str = env_map
        .get("RUNTREE_WORKTREE_SLOT")
        .cloned()
        .unwrap_or_else(|| {
            get_or_assign_worktree_slot(repo_root, &worktree.slug, worktree.is_main).to_string()
        });

    if task_cfg.env_from.is_none() {
        env_map.insert("RUNTREE_PROJECT".into(), config.project.clone());
        env_map.insert("RUNTREE_MAIN_PATH".into(), repo_root.into());
        if task_cfg.scope != ServiceScope::Repository {
            env_map.insert("RUNTREE_WORKTREE_PATH".into(), worktree.path.clone());
            env_map.insert("RUNTREE_WORKTREE_SLUG".into(), worktree.slug.clone());
            env_map.insert("RUNTREE_WORKTREE_SLOT".into(), task_slot_str.clone());
            env_map.insert("RUNTREE_WORKTREE_DB_SLUG".into(), task_db_slug.clone());
        }
        if task_cfg.scope == ServiceScope::Run {
            env_map.insert("RUNTREE_RUN_ID".into(), run_id.clone());
        }
    }
    let mut service_endpoints = BTreeMap::new();
    for s in services {
        let mut ep_ports: BTreeMap<String, String> = BTreeMap::new();
        for (pname, fixed) in &s.named_ports {
            if let Some(p) = s.allocated_ports.get(pname).copied().or(*fixed) {
                ep_ports.insert(pname.clone(), p.to_string());
            } else {
                ep_ports.insert(pname.clone(), port_preview(&s.id, Some(pname)));
            }
        }
        let mut endpoint = ServiceEndpointRef::new(
            &s.id,
            s.route.as_ref(),
            ep_ports,
            s.detect.as_ref().and_then(|d| d.port),
        )
        .with_environment(&s.environment, s.endpoint.as_deref())?;
        endpoint.exports = s.exports.clone();
        service_endpoints.insert(s.id.clone(), endpoint);
    }

    let empty_task_env = BTreeMap::new();
    let empty_task_tainted = BTreeSet::new();
    let task_export_taint: ServiceExportTaints = services
        .iter()
        .filter(|s| !s.export_taint.is_empty())
        .map(|s| (s.id.clone(), s.export_taint.clone()))
        .collect();
    let env_from_svc = task_cfg
        .env_from
        .as_deref()
        .and_then(|id| services.iter().find(|s| s.id == id));
    let mut task_tainted: BTreeSet<String> = env_from_svc
        .map(|s| s.tainted_env_keys.clone())
        .unwrap_or_default();
    let mut task_json_taints: BTreeMap<String, crate::composition::ExportTaint> = env_from_svc
        .map(|s| s.json_taints.clone())
        .unwrap_or_default();
    let mut effective_task_secrets = task_cfg.secrets.clone();
    if let Some(src_svc) = env_from_svc {
        effective_task_secrets.extend(src_svc.secret_patterns.iter().cloned());
    }
    let sensitive =
        std::cell::RefCell::new(deployment.map(|d| d.sensitive.clone()).unwrap_or_default());
    if !effective_task_secrets.is_empty() {
        for (key, val) in &env_map {
            if runtree_protocol::matches_secret_pattern(key, &effective_task_secrets) {
                task_tainted.insert(key.clone());
                sensitive.borrow_mut().record_secret(val);
            }
        }
    }
    for key in &task_cfg.env_passthrough {
        if !env_map.contains_key(key)
            && let Ok(val) = std::env::var(key)
        {
            if runtree_protocol::matches_secret_pattern(key, &effective_task_secrets) {
                task_tainted.insert(key.clone());
                sensitive.borrow_mut().record_secret(&val);
            }
            env_map.insert(key.clone(), val);
        }
    }
    let source = task_cfg
        .env_from
        .as_ref()
        .and_then(|id| service_endpoints.get(id));
    // Both preparation and runtime tasks receive the canonical selection key.
    // No runtime inputs or new task ownership dimensions are needed.
    let bindings = if config.contexts.is_empty() || selection.is_empty() {
        Default::default()
    } else {
        let pairs = crate::composition::Request::parse_pairs(selection.split(','))?;
        crate::composition::catalog(config).bindings(&pairs)
    };
    let base_task_tctx = TemplateCtx {
        contexts: crate::composition::ContextInputs {
            definitions: &config.contexts,
            bindings: &bindings,
        },
        sensitive: &sensitive,
        run_id: &run_id,
        project: &config.project,
        scope: &format!("tasks.{task_id}"),
        service_id: task_cfg.env_from.as_deref(),
        worktree,
        worktree_db_slug: &task_db_slug,
        worktree_slot: &task_slot_str,
        env_name: selection,
        service_origin: source.and_then(|e| e.origin.as_deref()),
        service_ws_origin: source.and_then(|e| e.ws_origin.as_deref()),
        service_url: source.and_then(|e| e.url.as_deref()),
        service_local_url: source.and_then(|e| e.local_url.as_deref()),
        service_public_url: source.and_then(|e| e.public_url.as_deref()),
        service_hostname: source.and_then(|e| e.hostname.as_deref()),
        service_port: source.and_then(|e| e.port.as_deref()),
        service_internal_url: source.and_then(|e| e.internal_url.as_deref()),
        service_ports: source.map(|e| &e.ports),
        service_endpoints: &service_endpoints,
        env_map: &empty_task_env,
        env_tainted: &empty_task_tainted,
        env_json_taints: None,
        secret_patterns: &effective_task_secrets,
        service_export_taint: &task_export_taint,
        taint_flag: None,
        missing_required_vars: None,
    };
    let mut files = task_cfg.env_files.clone();
    for file in &mut files {
        let path = match file {
            EnvFileEntry::Path(p) => p,
            EnvFileEntry::Detailed(f) => &mut f.path,
        };
        *path = interpolate_string(
            path,
            &base_task_tctx.with_env_and_json(&env_map, &task_tainted, &task_json_taints),
        )?;
    }
    let ResolvedEnvFiles {
        vars: task_file_vars,
        secret_keys: task_file_secrets,
        ..
    } = resolve_env_files(
        &task_cwd_path,
        wt_path,
        &task_cfg.dir,
        &[wt_path, root_path],
        &files,
        false,
        &mut BTreeSet::new(),
        &mut BTreeMap::new(),
        &mut BTreeSet::new(),
        None,
        None,
        &sensitive.borrow(),
        None,
    )
    .map_err(|err| {
        with_resolution_context(
            sensitive.borrow().redact_error(err),
            worktree,
            selection,
            None,
            &format!("tasks.{task_id}.envFiles"),
            "resolve",
        )
    })?;
    for (k, v) in task_file_vars {
        if task_file_secrets.contains(&k)
            || runtree_protocol::matches_secret_pattern(&k, &effective_task_secrets)
        {
            task_tainted.insert(k.clone());
            sensitive.borrow_mut().record_secret(&v);
        } else {
            task_tainted.remove(&k);
        }
        task_json_taints.remove(&k);
        env_map.insert(k, v);
    }
    let mut task_explicit = BTreeSet::new();
    let mut task_warnings = Vec::new();
    let mut task_applied_patches = 0usize;
    let mut task_assumed_patches = Vec::new();
    for (k, v) in &task_cfg.env {
        let field = format!("tasks.{task_id}.env.{k}");
        if let EnvEval::Value {
            value,
            tainted: expr_tainted,
            mixed_json,
            json_taint,
            ..
        } = interpolate_env_value(
            v,
            &base_task_tctx.with_env_and_json(&env_map, &task_tainted, &task_json_taints),
            &field,
        )? {
            let key_is_secret =
                runtree_protocol::matches_secret_pattern(k, &effective_task_secrets);
            if key_is_secret {
                task_tainted.insert(k.clone());
                task_json_taints.remove(k);
                sensitive.borrow_mut().record_secret(&value);
            } else if let Some(jt) = json_taint {
                task_tainted.insert(k.clone());
                if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&value) {
                    jt.record_tainted_values(&parsed, &mut sensitive.borrow_mut());
                }
                task_json_taints.insert(k.clone(), jt);
            } else if expr_tainted {
                task_tainted.insert(k.clone());
                task_json_taints.remove(k);
                if !(mixed_json && value.trim().starts_with(['{', '['])) {
                    sensitive.borrow_mut().record_secret(&value);
                }
            } else {
                task_tainted.remove(k);
                task_json_taints.remove(k);
            }
            env_map.insert(k.clone(), value);
            task_explicit.insert(k.clone());
        }
    }
    apply_env_json_and_patch(
        &task_cfg.env_json,
        &task_cfg.env_json_patch,
        &mut env_map,
        &mut task_tainted,
        &mut task_json_taints,
        &mut task_explicit,
        &mut task_warnings,
        &mut task_applied_patches,
        &mut task_assumed_patches,
        task_id,
        &base_task_tctx,
        None,
    )?;

    for (k, v) in env_overrides {
        if runtree_protocol::matches_secret_pattern(k, &effective_task_secrets) {
            task_tainted.insert(k.clone());
            sensitive.borrow_mut().record_secret(v);
        } else {
            task_tainted.remove(k);
        }
        task_json_taints.remove(k);
        env_map.insert(k.clone(), v.clone());
    }

    let tctx = base_task_tctx.with_env_and_json(&env_map, &task_tainted, &task_json_taints);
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
            interpolate_probe_string(raw_cmd, &tctx)?
        } else {
            raw_cmd.to_string()
        };
        (rendered, None)
    };
    let timeout_ms = parse_duration_ms(&task_cfg.timeout)?;

    let mut check = task_cfg.check.as_ref().map(|c| c.expanded());
    if let Some(c) = &mut check
        && task_cfg.interpolate
    {
        c.command = interpolate_probe_string(&c.command, &tctx)?;
    }
    Ok(ResolvedTask {
        scope: task_cfg.scope,
        lock_key: task_lock_key(task_cfg.scope, task_id, repo_root, worktree, &run_id),
        check,
        sensitive: sensitive.into_inner(),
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
        tainted_env_keys: task_tainted,
        timeout_ms,
        confirm: task_cfg.confirm.unwrap_or_default() || deployment.is_some_and(|d| d.confirm),
    })
}

/// Resolves an ad-hoc `runtree exec` command target against a resolved deployment:
/// - With `service_id: Some(id)`: targets that service's `cwd`, full resolved `env`, and `envExclude`.
/// - With `service_id: None`: targets the worktree root with the run's built-in variables
///   and proxy settings. Service environment variables require a selected service.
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
            "Pass a command after `--`, e.g. `runtree exec -s api -- ./test` or `runtree exec -- env`.",
        ));
    }

    let (resolved_svc_id, default_cwd, mut env_map, mut tainted_env_keys, env_exclude, secret_pats) =
        match service_id {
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
                            format!(
                                "Enabled services in \"{}\": {}",
                                deployment.env_name,
                                available.join(", ")
                            )
                        })
                    })?;
                let excl = svc.env_exclude.clone();
                let pats = svc.secret_patterns.clone();
                let _ = config;
                (
                    Some(svc.id.clone()),
                    svc.cwd.clone(),
                    svc.env.clone(),
                    svc.effective_tainted_env_keys(false),
                    excl,
                    pats,
                )
            }
            None => (
                None,
                deployment.worktree.path.clone(),
                deployment.env.clone(),
                BTreeSet::new(),
                Vec::new(),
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

    let mut sensitive = deployment.sensitive.clone();
    for (k, v) in env_overrides {
        if runtree_protocol::matches_secret_pattern(k, &secret_pats) {
            tainted_env_keys.insert(k.clone());
            sensitive.record_secret(v);
        } else {
            tainted_env_keys.remove(k);
        }
        env_map.insert(k.clone(), v.clone());
    }

    let normalized_shell = shell
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    Ok(ResolvedExec {
        sensitive,
        service_id: resolved_svc_id,
        cwd,
        command,
        shell: normalized_shell,
        env: env_map,
        tainted_env_keys,
        env_exclude,
        confirm: deployment.confirm,
    })
}
