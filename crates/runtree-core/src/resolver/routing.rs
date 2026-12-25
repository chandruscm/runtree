use regex::Regex;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use runtree_protocol::{
    LinkTarget, OpenPreferencesConfig, PaneInfo, PaneKind, ResolvedLink, ResolvedRouteSpec,
    RouteInfo, RouteMode, RouteProtocol, RuntreeConfig, RuntreeResult, ServiceRouteConfig,
    ServiceScope, WorktreeInfo,
};

use super::template_eval::{
    TaintSignal, TemplateCtx, interpolate_string, record_tainted_rendered_string,
};
use crate::opener::resolve_preferred_app;
use crate::worktrees::slugify;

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

pub(super) fn normalize_route_paths(paths: &[String]) -> Vec<String> {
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

pub(super) fn http_origin_to_ws(origin: &str) -> String {
    if let Some(rest) = origin.strip_prefix("https://") {
        format!("wss://{rest}")
    } else if let Some(rest) = origin.strip_prefix("http://") {
        format!("ws://{rest}")
    } else {
        origin.to_string()
    }
}

/// Public exposure options resolved from environment variables and `routing` config.
#[derive(Debug, Clone, Copy, Default)]
pub struct PublicRouteOptions<'a> {
    pub public_url: Option<&'a str>,
    pub public_domain: Option<&'a str>,
    pub public_scheme: &'a str,
}

impl<'a> PublicRouteOptions<'a> {
    pub fn from_public_url(public_url: Option<&'a str>) -> Self {
        Self {
            public_url,
            public_domain: None,
            public_scheme: "https",
        }
    }
}

/// Flattens multi-label proxy route names (e.g. `["local", "feat-auth", "api.myproj"]`) into a
/// single RFC-1035 DNS label (`<= 63` chars) compatible with single-level wildcard TLS certificates
/// (`*.<publicDomain>`).
pub fn flatten_wildcard_label(labels: &[String]) -> String {
    let joined = labels.join("-");
    let mut clean = String::with_capacity(joined.len());
    let mut prev_dash = false;
    for ch in joined.chars() {
        if ch.is_ascii_alphanumeric() {
            clean.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !clean.is_empty() {
            clean.push('-');
            prev_dash = true;
        }
    }
    while clean.ends_with('-') {
        clean.pop();
    }
    if clean.is_empty() {
        return "app".to_string();
    }
    if clean.len() <= 63 {
        return clean;
    }
    let full_hash = crate::worktree_state::fnv1a64_hex(&labels.join("\0"));
    let hash8 = &full_hash[..8];
    let prefix = clean[..54].trim_end_matches('-');
    if prefix.is_empty() {
        format!("app-{hash8}")
    } else {
        format!("{prefix}-{hash8}")
    }
}

/// Expands `{port}` and `{host}` in a `RUNTREE_PUBLIC_URL` / `routing.publicUrl` template and trims
/// any trailing slash.
pub fn expand_public_url_with_host(template: &str, port_str: &str, host: &str) -> String {
    template
        .replace("{port}", port_str)
        .replace("{host}", host)
        .trim_end_matches('/')
        .to_string()
}

/// Expands `{port}` in a `RUNTREE_PUBLIC_URL` / `routing.publicUrl` template and trims any trailing slash.
pub fn expand_public_url(template: &str, port_str: &str) -> String {
    template
        .replace("{port}", port_str)
        .trim_end_matches('/')
        .to_string()
}

fn format_host_port(host: &str, port: u16) -> String {
    if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

/// Builds container-safe loopback probe rewrites for all routed services carrying a public URL
/// (both built-in `proxy` mode and `direct` mode with `{port}` public URLs), sorted longest-prefix first.
pub fn loopback_rewrites_for_routes<'a>(
    routes: impl IntoIterator<Item = &'a ResolvedRouteSpec>,
) -> Vec<runtree_protocol::LoopbackRewrite> {
    let mut rewrites: Vec<runtree_protocol::LoopbackRewrite> = Vec::new();
    for route in routes {
        if route.public_url.is_none() {
            continue;
        }
        let public_origin = route.origin.trim_end_matches('/').to_string();
        if public_origin.is_empty() {
            continue;
        }
        match route.mode {
            RouteMode::Proxy => {
                if route.proxy_port == 0 {
                    continue;
                }
                let local_scheme = if route.https { "https" } else { "http" }.to_string();
                let host_header = route
                    .public_hostname
                    .clone()
                    .unwrap_or_else(|| format_host_port(&route.hostname, route.proxy_port));
                rewrites.push(runtree_protocol::LoopbackRewrite {
                    public_origin,
                    local_scheme,
                    local_port: route.proxy_port,
                    host_header: Some(host_header),
                    is_local_proxy: true,
                });
            }
            RouteMode::Direct => {
                let Some(port) = route.allocated_port else {
                    continue;
                };
                let local_scheme = if route.https { "https" } else { "http" }.to_string();
                rewrites.push(runtree_protocol::LoopbackRewrite {
                    public_origin,
                    local_scheme,
                    local_port: port,
                    host_header: Some(format_host_port(&route.hostname, port)),
                    is_local_proxy: false,
                });
            }
        }
    }
    rewrites.sort_by(|a, b| {
        b.public_origin
            .len()
            .cmp(&a.public_origin.len())
            .then_with(|| a.public_origin.cmp(&b.public_origin))
            .then_with(|| a.host_header.cmp(&b.host_header))
            .then_with(|| a.local_scheme.cmp(&b.local_scheme))
            .then_with(|| a.local_port.cmp(&b.local_port))
    });
    rewrites.dedup_by(|a, b| {
        a.public_origin == b.public_origin
            && a.host_header == b.host_header
            && a.local_scheme == b.local_scheme
            && a.local_port == b.local_port
    });
    rewrites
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
    compute_route_spec_with_tls(
        config,
        service_id,
        worktree,
        env_name,
        shared,
        service_route,
        allocated_port,
        is_default_fallback,
        PublicRouteOptions::from_public_url(public_origin),
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn compute_route_spec_with_tls(
    config: &RuntreeConfig,
    service_id: &str,
    worktree: &WorktreeInfo,
    env_name: &str,
    shared: bool,
    service_route: &ServiceRouteConfig,
    allocated_port: Option<u16>,
    is_default_fallback: bool,
    public_opts: PublicRouteOptions<'_>,
    https_override: Option<bool>,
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
    let effective_https = https_override.unwrap_or(config.routing.https);

    if effective_mode == RouteMode::Direct {
        let https = match protocol {
            Some(RouteProtocol::Https) => true,
            Some(RouteProtocol::Http) => false,
            None => effective_https,
        };
        let scheme = if https { "https" } else { "http" };
        let hostname = direct_host
            .or_else(|| config.routing.host.clone())
            .unwrap_or_else(|| "localhost".to_string());
        let effective_port = app_port.or(allocated_port);
        let local_origin = match effective_port {
            Some(p) if (!https && p == 80) || (https && p == 443) => {
                format!("{scheme}://{hostname}")
            }
            Some(p) => format!("{scheme}://{hostname}:{p}"),
            None => format!("{scheme}://{hostname}:{}", port_preview(service_id, None)),
        };
        let local_url = match entry_path.as_deref() {
            Some(p) => format!("{local_origin}{p}"),
            None => local_origin.clone(),
        };
        let resolved_public_origin = public_opts
            .public_url
            .filter(|raw| raw.contains("{port}"))
            .map(|raw| {
                let port_str = effective_port
                    .map(|p| p.to_string())
                    .unwrap_or_else(|| port_preview(service_id, None));
                expand_public_url_with_host(raw, &port_str, &hostname)
            });
        let origin = resolved_public_origin
            .clone()
            .unwrap_or_else(|| local_origin.clone());
        let ws_origin = http_origin_to_ws(&origin);
        let url = match entry_path.as_deref() {
            Some(p) => format!("{origin}{p}"),
            None => origin.clone(),
        };
        let resolved_public_url = resolved_public_origin.map(|po| match entry_path.as_deref() {
            Some(p) => format!("{po}{p}"),
            None => po,
        });
        let internal_url = effective_port.map(|p| format!("{scheme}://127.0.0.1:{p}"));

        return Some(ResolvedRouteSpec {
            mode: RouteMode::Direct,
            route_name: hostname.clone(),
            hostname,
            public_hostname: None,
            path: entry_path,
            paths: vec![],
            origin,
            ws_origin,
            url,
            local_url: Some(local_url),
            public_url: resolved_public_url,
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
    let https = effective_https;
    let proxy_port = config.routing.port.unwrap_or(if https {
        runtree_protocol::DEFAULT_HTTPS_PROXY_PORT
    } else {
        runtree_protocol::DEFAULT_HTTP_PROXY_PORT
    });
    let scheme = if https { "https" } else { "http" };
    let is_standard_port = (!https && proxy_port == 80) || (https && proxy_port == 443);
    let local_origin = if is_standard_port {
        format!("{scheme}://{hostname}")
    } else {
        format!("{scheme}://{hostname}:{proxy_port}")
    };

    let public_scheme = match public_opts.public_scheme {
        "http" | "https" => public_opts.public_scheme,
        _ => "https",
    };
    let (resolved_public_origin, public_hostname) = if let Some(domain) = public_opts.public_domain
    {
        let pub_host = format!("{}.{domain}", flatten_wildcard_label(&labels));
        let origin = format!("{public_scheme}://{pub_host}");
        (Some(origin), Some(pub_host))
    } else if let Some(raw) = public_opts.public_url.filter(|u| u.contains("{host}")) {
        let expanded = expand_public_url_with_host(raw, &proxy_port.to_string(), &route_name);
        let pub_host = url::Url::parse(&expanded)
            .ok()
            .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()));
        (Some(expanded), pub_host)
    } else if is_default_fallback {
        (
            public_opts
                .public_url
                .map(|raw| expand_public_url(raw, &proxy_port.to_string())),
            None,
        )
    } else {
        (None, None)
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
        public_hostname,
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

pub(super) fn merge_query_params(raw_url: &str, extra_query: &BTreeMap<String, String>) -> String {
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

pub(super) fn resolve_link_target(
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

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_config() -> RuntreeConfig {
        serde_yaml_ng::from_str(
            r#"
version: 1
project: myproj
routing:
  enabled: true
  https: false
  port: 1356
  tld: localhost
services: {}
"#,
        )
        .expect("valid sample config")
    }

    fn sample_worktree(slug: &str, is_main: bool) -> WorktreeInfo {
        WorktreeInfo {
            path: format!("/repo/{slug}"),
            head: "deadbeef".into(),
            branch: Some(slug.into()),
            slug: slug.into(),
            is_main,
            is_detached: false,
            is_locked: false,
            is_prunable: false,
            origin: if is_main {
                runtree_protocol::AgentOrigin::Main
            } else {
                runtree_protocol::AgentOrigin::Git
            },
        }
    }

    #[test]
    fn flatten_wildcard_label_handles_dots_punctuation_empty_and_over_63_chars() {
        assert_eq!(
            flatten_wildcard_label(&["local".into(), "myproj".into()]),
            "local-myproj"
        );
        assert_eq!(
            flatten_wildcard_label(&["local".into(), "feat-auth".into(), "api.myproj".into()]),
            "local-feat-auth-api-myproj"
        );
        assert_eq!(
            flatten_wildcard_label(&["  A__B ".into(), "..C..D--".into()]),
            "a-b-c-d"
        );
        assert_eq!(flatten_wildcard_label(&[]), "app");
        assert_eq!(flatten_wildcard_label(&["---".into(), "...".into()]), "app");

        // > 63 chars gets deterministically truncated with an 8-hex-char FNV-1a suffix <= 63 chars
        let long_a = vec![
            "feature-very-long-environment-name".into(),
            "worktree-branch-slug-with-extra-segments".into(),
            "api.myproj".into(),
        ];
        let flat_a = flatten_wildcard_label(&long_a);
        let flat_a2 = flatten_wildcard_label(&long_a);
        assert_eq!(flat_a, flat_a2);
        assert!(flat_a.len() <= 63, "label too long: {flat_a}");
        assert!(
            flat_a
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_alphanumeric)
        );
        assert!(
            flat_a
                .as_bytes()
                .last()
                .is_some_and(u8::is_ascii_alphanumeric)
        );
        let suffix = flat_a.rsplit('-').next().unwrap();
        assert_eq!(suffix.len(), 8);
        assert!(suffix.bytes().all(|b| b.is_ascii_hexdigit()));

        // Distinct long inputs sharing the first 54 chars get distinct hashes.
        let mut long_b = long_a.clone();
        long_b[2] = "web.myproj".into();
        let flat_b = flatten_wildcard_label(&long_b);
        assert!(flat_b.len() <= 63);
        assert_ne!(flat_a, flat_b);

        // Structured label boundary differences hash distinctly even when flattened text matches.
        let boundary_a = vec![
            "alpha-beta".into(),
            "gamma-delta-epsilon-zeta-eta-theta-iota-kappa-lambda".into(),
            "svc.myproj".into(),
        ];
        let boundary_b = vec![
            "alpha".into(),
            "beta-gamma-delta-epsilon-zeta-eta-theta-iota-kappa-lambda".into(),
            "svc.myproj".into(),
        ];
        assert_ne!(
            flatten_wildcard_label(&boundary_a),
            flatten_wildcard_label(&boundary_b)
        );
    }

    #[test]
    fn compute_route_spec_with_public_domain_applies_to_all_proxy_services_and_rewrites() {
        let cfg = sample_config();
        let wt = sample_worktree("feat-auth", false);
        let opts = PublicRouteOptions {
            public_url: None,
            public_domain: Some("preview.acme.dev"),
            public_scheme: "https",
        };

        let web = compute_route_spec_with_tls(
            &cfg,
            "web",
            &wt,
            "local",
            false,
            &ServiceRouteConfig::Enabled(true),
            Some(4001),
            false, // non-fallback still receives public_domain
            opts,
            Some(false),
        )
        .unwrap();
        assert_eq!(web.hostname, "local.feat-auth.myproj.localhost");
        assert_eq!(
            web.public_hostname.as_deref(),
            Some("local-feat-auth-myproj.preview.acme.dev")
        );
        assert_eq!(
            web.origin,
            "https://local-feat-auth-myproj.preview.acme.dev"
        );
        assert_eq!(
            web.ws_origin,
            "wss://local-feat-auth-myproj.preview.acme.dev"
        );
        assert_eq!(web.url, "https://local-feat-auth-myproj.preview.acme.dev");
        assert_eq!(
            web.public_url.as_deref(),
            Some("https://local-feat-auth-myproj.preview.acme.dev")
        );
        assert_eq!(
            web.local_url.as_deref(),
            Some("http://local.feat-auth.myproj.localhost:1356")
        );

        let api_cfg: ServiceRouteConfig =
            serde_yaml_ng::from_str("subdomain: api\npath: /v1\n").unwrap();
        let api = compute_route_spec_with_tls(
            &cfg,
            "api",
            &wt,
            "local",
            false,
            &api_cfg,
            Some(4002),
            false,
            PublicRouteOptions {
                public_url: None,
                public_domain: Some("preview.acme.dev"),
                public_scheme: "http",
            },
            Some(false),
        )
        .unwrap();
        assert_eq!(
            api.public_hostname.as_deref(),
            Some("local-feat-auth-api-myproj.preview.acme.dev")
        );
        assert_eq!(
            api.origin,
            "http://local-feat-auth-api-myproj.preview.acme.dev"
        );
        assert_eq!(
            api.ws_origin,
            "ws://local-feat-auth-api-myproj.preview.acme.dev"
        );
        assert_eq!(
            api.url,
            "http://local-feat-auth-api-myproj.preview.acme.dev/v1"
        );
        assert_eq!(
            api.local_url.as_deref(),
            Some("http://local.feat-auth.api.myproj.localhost:1356/v1")
        );

        let rewrites = loopback_rewrites_for_routes([&web, &api]);
        assert_eq!(rewrites.len(), 2);
        assert!(rewrites.iter().any(|rw| {
            rw.public_origin == web.origin
                && rw.local_scheme == "http"
                && rw.local_port == 1356
                && rw.host_header.as_deref() == Some("local-feat-auth-myproj.preview.acme.dev")
                && rw.is_local_proxy
        }));
        assert!(rewrites.iter().any(|rw| {
            rw.public_origin == api.origin
                && rw.local_port == 1356
                && rw.host_header.as_deref() == Some("local-feat-auth-api-myproj.preview.acme.dev")
        }));
    }

    #[test]
    fn compute_route_spec_with_host_template_and_static_public_url() {
        let cfg = sample_config();
        let wt = sample_worktree("main", true);

        // `{host}` template expands for every proxy-routed service (even non-fallback).
        let api_cfg: ServiceRouteConfig = serde_yaml_ng::from_str("subdomain: api\n").unwrap();
        let api = compute_route_spec_with_tls(
            &cfg,
            "api",
            &wt,
            "local",
            false,
            &api_cfg,
            Some(4010),
            false,
            PublicRouteOptions {
                public_url: Some("https://{host}.sandbox.example.test:{port}"),
                public_domain: None,
                public_scheme: "https",
            },
            Some(false),
        )
        .unwrap();
        assert_eq!(api.route_name, "local.api.myproj");
        assert_eq!(
            api.public_hostname.as_deref(),
            Some("local.api.myproj.sandbox.example.test")
        );
        assert_eq!(
            api.origin,
            "https://local.api.myproj.sandbox.example.test:1356"
        );
        assert_eq!(
            api.local_url.as_deref(),
            Some("http://local.api.myproj.localhost:1356")
        );

        // Static / `{port}`-only publicUrl still applies only to `is_default_fallback` and
        // leaves `public_hostname` as `None`.
        let non_fallback = compute_route_spec_with_tls(
            &cfg,
            "api",
            &wt,
            "local",
            false,
            &api_cfg,
            Some(4010),
            false,
            PublicRouteOptions::from_public_url(Some("https://{port}-sbx.example.test")),
            Some(false),
        )
        .unwrap();
        assert_eq!(non_fallback.public_hostname, None);
        assert_eq!(non_fallback.public_url, None);

        let fallback = compute_route_spec_with_tls(
            &cfg,
            "web",
            &wt,
            "local",
            false,
            &ServiceRouteConfig::Enabled(true),
            Some(4011),
            true,
            PublicRouteOptions::from_public_url(Some("https://{port}-sbx.example.test")),
            Some(false),
        )
        .unwrap();
        assert_eq!(fallback.public_hostname, None);
        assert_eq!(
            fallback.public_url.as_deref(),
            Some("https://1356-sbx.example.test")
        );
    }
}
