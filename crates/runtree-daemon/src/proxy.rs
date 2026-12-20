use bytes::Bytes;
use http::header::{CONNECTION, HOST, HeaderName, HeaderValue, UPGRADE};
use http::{Request, Response, StatusCode};
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use hyper_util::server::conn::auto;
use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Semaphore, watch};
use tokio_rustls::TlsAcceptor;

use runtree_protocol::{
    DeploymentKey, EnsureProxyRequest, ExitCode, PaneInfo, ResolvedDeployment, RouteInfo,
    RuntreeError, RuntreeResult,
};

use crate::port_allocator::{PortLease, reserve_free_ports};
use crate::tls::build_tls_server_config;

const HOPS_HEADER: &str = "x-runtree-hops";
const MAX_HOPS: u8 = 5;
const PORT_RESERVATION_TTL: Duration = Duration::from_secs(60);
const TLS_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const UPSTREAM_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const HTTP_HEADER_READ_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_CONCURRENT_PROXY_CONNS: usize = 2048;

type ProxyBody = BoxBody<Bytes, hyper::Error>;

fn full_body(data: impl Into<Bytes>) -> ProxyBody {
    Full::new(data.into())
        .map_err(|never| match never {})
        .boxed()
}

#[derive(Debug)]
struct ActiveListener {
    settings: EnsureProxyRequest,
    shutdown_tx: Option<watch::Sender<bool>>,
}

pub fn listener_settings(dep: &ResolvedDeployment) -> EnsureProxyRequest {
    EnsureProxyRequest {
        https: dep.routing_https,
        port: dep.routing_port,
        bind: Some(dep.routing_bind.clone()),
        tld: Some(dep.routing_tld.clone()),
        cert_path: dep.routing_cert.clone(),
        key_path: dep.routing_key.clone(),
    }
}

fn normalized_listener(req: &EnsureProxyRequest) -> (String, String) {
    let bind = req
        .bind
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("127.0.0.1");
    let tld = req
        .tld
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("localhost");
    (bind.into(), tld.to_ascii_lowercase())
}

/// Returns true for an exact match, false for a replaceable idle listener.
pub fn check_listener(
    active: &EnsureProxyRequest,
    req: &EnsureProxyRequest,
    has_routes: bool,
) -> RuntreeResult<bool> {
    if active.port == req.port
        && active.https == req.https
        && normalized_listener(active) == normalized_listener(req)
        && (!req.https || (active.cert_path == req.cert_path && active.key_path == req.key_path))
    {
        return Ok(true);
    }
    if !has_routes {
        return Ok(false);
    }
    Err(RuntreeError::new("PROXY_CONFIG_CONFLICT",
        "The running proxy serves active routes with different listener settings", ExitCode::Conflict)
        .with_detail("activePort", serde_json::json!(active.port))
        .with_detail("requestedPort", serde_json::json!(req.port))
        .with_hint("Inspect `runtree daemon routes` and match the active routing settings, or use a separate --state-dir and proxy port."))
}

pub fn check_route_admission(
    routes: &[RouteInfo],
    panes: &[PaneInfo],
    deployment: &DeploymentKey,
    service: &str,
    hostname: &str,
    paths: &[String],
) -> RuntreeResult<()> {
    for r in routes
        .iter()
        .filter(|r| r.hostname.eq_ignore_ascii_case(hostname))
    {
        let same_owner = r.pane_id.as_ref().is_some_and(|id| {
            panes
                .iter()
                .any(|p| &p.pane_id == id && &p.deployment_key() == deployment)
        });
        let overlapping = r
            .path_prefix
            .as_ref()
            .map_or(paths.is_empty(), |path| paths.contains(path));
        if !same_owner || (r.service_id != service && overlapping) {
            return Err(RuntreeError::new(
                "ROUTE_IN_USE",
                format!("Route on {hostname} is already owned by another deployment or service"),
                ExitCode::Conflict,
            )
            .with_detail("hostname", serde_json::json!(hostname))
            .with_hint(
                "Inspect `runtree daemon routes` and choose a distinct route name or path.",
            ));
        }
    }
    Ok(())
}

struct Reservation {
    _lease: PortLease,
    // Once registered, the pane's lifetime replaces the pre-launch timeout.
    pending_since: Option<Instant>,
}

/// Manages the built-in HTTP/1.1 + HTTP/2 + WebSocket + Local-HTTPS reverse proxy
/// running inside `runtree-daemon`.
pub struct ProxyManager {
    routes: Arc<RwLock<HashMap<String, Vec<RouteInfo>>>>,
    direct_ports: Arc<RwLock<HashMap<String, Vec<u16>>>>,
    reservations: Mutex<HashMap<u16, Reservation>>,
    listener: MutexState,
}

type MutexState = Arc<tokio::sync::Mutex<Option<ActiveListener>>>;

impl ProxyManager {
    pub fn new() -> Self {
        Self {
            routes: Arc::new(RwLock::new(HashMap::new())),
            direct_ports: Arc::new(RwLock::new(HashMap::new())),
            reservations: Mutex::default(),
            listener: Arc::new(tokio::sync::Mutex::new(None)),
        }
    }

    pub fn list_routes(&self) -> Vec<RouteInfo> {
        let guard = self.routes.read().expect("routes lock");
        let mut list: Vec<RouteInfo> = guard.values().flat_map(|v| v.iter().cloned()).collect();
        list.sort_by(|a, b| {
            a.hostname
                .cmp(&b.hostname)
                .then_with(|| a.path_prefix.cmp(&b.path_prefix))
        });
        list
    }

    fn active_ports(&self) -> HashSet<u16> {
        let mut ports: HashSet<u16> = {
            let guard = self.routes.read().expect("routes lock");
            guard
                .values()
                .flat_map(|v| v.iter().map(|r| r.target_port))
                .collect()
        };
        {
            let dp = self.direct_ports.read().expect("direct_ports lock");
            ports.extend(dp.values().flat_map(|v| v.iter().copied()));
        }
        ports
    }

    // Keep leases through registration: the PTY can exist before its child
    // listens. A port may also have several proxy paths sharing the same owner.
    pub(crate) fn reconcile_port_leases(&self) -> HashSet<u16> {
        let mut reservations = self.reservations.lock().expect("reservations lock");
        let mut ports = self.active_ports();
        reservations.retain(|port, reservation| {
            if ports.contains(port) {
                reservation.pending_since = None;
                return true;
            }
            reservation
                .pending_since
                .is_some_and(|ts| ts.elapsed() < PORT_RESERVATION_TTL)
        });
        ports.extend(reservations.keys().copied());
        ports
    }

    pub fn reserved_ports(&self) -> HashSet<u16> {
        self.reconcile_port_leases()
    }

    /// Reserves `count` distinct free loopback ports ahead of service launch so cross-service
    /// templates (`{{ services.<id>.internalUrl }}`, `{{ services.<id>.port }}`) resolve upfront.
    pub fn reserve_ports(&self, count: usize) -> RuntreeResult<Vec<u16>> {
        let in_use = self.reserved_ports();
        let leases = reserve_free_ports(&in_use, count)?;
        let mut allocated = Vec::with_capacity(count);
        let now = Instant::now();
        let mut reservations = self.reservations.lock().expect("reservations lock");
        for (port, lease) in leases {
            reservations.insert(
                port,
                Reservation {
                    _lease: lease,
                    pending_since: Some(now),
                },
            );
            allocated.push(port);
        }
        Ok(allocated)
    }

    /// Records active direct-route and named TCP ports owned by `pane_id` so concurrent worktrees
    /// never receive colliding ports even before the child process finishes calling `bind()`.
    pub fn register_direct_ports(&self, pane_id: &str, ports: Vec<u16>) {
        if ports.is_empty() {
            return;
        }
        {
            let mut dp = self.direct_ports.write().expect("direct_ports lock");
            dp.insert(pane_id.to_string(), ports);
        }
        self.reconcile_port_leases();
    }

    pub fn allocate_port(&self) -> RuntreeResult<u16> {
        let mut ports = self.reserve_ports(1)?;
        Ok(ports.pop().expect("reserve_ports(1) yields one port"))
    }

    pub fn register_route(&self, route: RouteInfo) {
        let key = route.hostname.to_ascii_lowercase();
        {
            let mut guard = self.routes.write().expect("routes lock");
            let bucket = guard.entry(key).or_default();
            bucket.retain(|existing| existing.path_prefix != route.path_prefix);
            bucket.push(route);
        }
        self.reconcile_port_leases();
    }

    pub fn remove_route_by_pane(&self, pane_id: &str) {
        {
            let mut guard = self.routes.write().expect("routes lock");
            for bucket in guard.values_mut() {
                bucket.retain(|r| r.pane_id.as_deref() != Some(pane_id));
            }
            guard.retain(|_, bucket| !bucket.is_empty());
        }
        {
            let mut dp = self.direct_ports.write().expect("direct_ports lock");
            dp.remove(pane_id);
        }
        self.reconcile_port_leases();
    }

    pub fn remove_route_by_service(
        &self,
        repo_root: &str,
        worktree_slug: &str,
        env_name: &str,
        service_id: &str,
    ) {
        let mut guard = self.routes.write().expect("routes lock");
        for bucket in guard.values_mut() {
            bucket.retain(|r| {
                !(r.repo_root == repo_root
                    && r.worktree_slug == worktree_slug
                    && r.env_name == env_name
                    && r.service_id == service_id)
            });
        }
        guard.retain(|_, bucket| !bucket.is_empty());
        drop(guard);
        self.reconcile_port_leases();
    }

    pub async fn settings(&self) -> Option<EnsureProxyRequest> {
        self.listener
            .lock()
            .await
            .as_ref()
            .map(|a| a.settings.clone())
    }

    /// Ensures the built-in reverse proxy is listening on the requested bind IP/port/TLS mode.
    pub async fn ensure_listening(
        &self,
        req: &EnsureProxyRequest,
    ) -> RuntreeResult<(bool, bool, u16)> {
        let (bind_host, tld) = normalized_listener(req);

        let mut guard = self.listener.lock().await;
        if let Some(ref active) = *guard {
            let has_routes = !self.routes.read().expect("routes lock").is_empty();
            if check_listener(&active.settings, req, has_routes)? {
                return Ok((true, req.https, req.port));
            }
            // Restart listener cleanly if mode/bind/port changed
            if let Some(tx) = guard.take().and_then(|mut a| a.shutdown_tx.take()) {
                let _ = tx.send(true);
            }
        }

        let bind_addr = format!("{bind_host}:{}", req.port);
        let tcp_listener = TcpListener::bind(&bind_addr).await.map_err(|e| {
            let hint = if req.port < 1024 {
                format!(
                    "Binding privileged port {} failed ({e}). Set `routing.port: 1443` in runtree.yaml or run with port-binding privileges.",
                    req.port
                )
            } else {
                format!(
                    "Port {} is already in use ({e}). Set a different `routing.port` in runtree.yaml or stop the process using port {}.",
                    req.port, req.port
                )
            };
            RuntreeError::new(
                "PROXY_BIND_FAILED",
                format!("Failed to bind runtree built-in proxy on {bind_addr}: {e}"),
                ExitCode::Conflict,
            )
            .with_hint(hint)
        })?;

        let tls_acceptor = if req.https {
            let cfg = build_tls_server_config(req.cert_path.as_deref(), req.key_path.as_deref())?;
            Some(TlsAcceptor::from(cfg))
        } else {
            None
        };

        let routes = Arc::clone(&self.routes);
        let tld_arc = Arc::new(tld.clone());
        let is_https = req.https;
        let bound_port = req.port;
        let bind_is_loopback = bind_host
            .parse::<std::net::IpAddr>()
            .map(|ip| ip.is_loopback())
            .unwrap_or(bind_host == "localhost");
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let conn_limit = Arc::new(Semaphore::new(MAX_CONCURRENT_PROXY_CONNS));

        spawn_proxy_accept_loop(
            tcp_listener,
            Arc::clone(&routes),
            Arc::clone(&tld_arc),
            tls_acceptor.clone(),
            is_https,
            bind_is_loopback,
            Arc::clone(&conn_limit),
            shutdown_rx.clone(),
        );

        // Dual-stack loopback: when binding default IPv4 `127.0.0.1`, also bind best-effort `[::1]`
        // on the same port so clients resolving `*.localhost` to `::1` first (Linux `systemd-resolved`,
        // macOS Safari, Node `undici`, `curl`) connect immediately without ECONNREFUSED or Happy Eyeballs stalls.
        if bind_host == "127.0.0.1" {
            let v6_addr = format!("[::1]:{}", req.port);
            if let Ok(v6_listener) = TcpListener::bind(&v6_addr).await {
                spawn_proxy_accept_loop(
                    v6_listener,
                    Arc::clone(&routes),
                    Arc::clone(&tld_arc),
                    tls_acceptor.clone(),
                    is_https,
                    true,
                    Arc::clone(&conn_limit),
                    shutdown_rx,
                );
            }
        }

        *guard = Some(ActiveListener {
            settings: EnsureProxyRequest {
                bind: Some(bind_host),
                port: bound_port,
                tld: Some(tld),
                ..req.clone()
            },
            shutdown_tx: Some(shutdown_tx),
        });

        Ok((true, is_https, bound_port))
    }

    pub async fn shutdown(&self) {
        let mut guard = self.listener.lock().await;
        if let Some(mut active) = guard.take() {
            if let Some(tx) = active.shutdown_tx.take() {
                let _ = tx.send(true);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_proxy_accept_loop(
    tcp_listener: TcpListener,
    routes: Arc<RwLock<HashMap<String, Vec<RouteInfo>>>>,
    tld_arc: Arc<String>,
    tls_acceptor: Option<TlsAcceptor>,
    is_https: bool,
    bind_is_loopback: bool,
    conn_limit: Arc<Semaphore>,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = shutdown_rx.changed() => {
                    if *shutdown_rx.borrow() {
                        break;
                    }
                }
                accepted = tcp_listener.accept() => {
                    let (stream, remote_addr) = match accepted {
                        Ok(pair) => pair,
                        Err(_) => {
                            // Back off on transient accept errors (e.g. EMFILE) to prevent 100% CPU spin
                            tokio::time::sleep(Duration::from_millis(50)).await;
                            continue;
                        }
                    };
                    let Ok(permit) = Arc::clone(&conn_limit).try_acquire_owned() else {
                        drop(stream);
                        continue;
                    };
                    let _ = stream.set_nodelay(true);
                    let routes_ref = Arc::clone(&routes);
                    let tld_ref = Arc::clone(&tld_arc);
                    let acceptor = tls_acceptor.clone();
                    let mut conn_shutdown_rx = shutdown_rx.clone();
                    tokio::spawn(async move {
                        let _permit = permit;
                        let mut builder = auto::Builder::new(TokioExecutor::new());
                        builder
                            .http1()
                            .timer(TokioTimer::new())
                            .header_read_timeout(HTTP_HEADER_READ_TIMEOUT);

                        if let Some(tls) = acceptor {
                            let Ok(Ok(tls_stream)) = tokio::time::timeout(
                                TLS_HANDSHAKE_TIMEOUT,
                                tls.accept(stream),
                            )
                            .await
                            else {
                                return;
                            };
                            let io = TokioIo::new(tls_stream);
                            let req_shutdown = conn_shutdown_rx.clone();
                            let svc = service_fn(move |req| {
                                handle_proxy_request(
                                    req,
                                    Arc::clone(&routes_ref),
                                    Arc::clone(&tld_ref),
                                    remote_addr,
                                    true,
                                    bind_is_loopback,
                                    req_shutdown.clone(),
                                )
                            });
                            let conn = builder.serve_connection_with_upgrades(io, svc);
                            tokio::pin!(conn);
                            tokio::select! {
                                _ = conn.as_mut() => {}
                                _ = conn_shutdown_rx.changed() => {
                                    conn.as_mut().graceful_shutdown();
                                    let _ = tokio::time::timeout(Duration::from_secs(2), conn).await;
                                }
                            }
                        } else {
                            let io = TokioIo::new(stream);
                            let req_shutdown = conn_shutdown_rx.clone();
                            let svc = service_fn(move |req| {
                                handle_proxy_request(
                                    req,
                                    Arc::clone(&routes_ref),
                                    Arc::clone(&tld_ref),
                                    remote_addr,
                                    is_https,
                                    bind_is_loopback,
                                    req_shutdown.clone(),
                                )
                            });
                            let conn = builder.serve_connection_with_upgrades(io, svc);
                            tokio::pin!(conn);
                            tokio::select! {
                                _ = conn.as_mut() => {}
                                _ = conn_shutdown_rx.changed() => {
                                    conn.as_mut().graceful_shutdown();
                                    let _ = tokio::time::timeout(Duration::from_secs(2), conn).await;
                                }
                            }
                        }
                    });
                }
            }
        }
    });
}

impl Default for ProxyManager {
    fn default() -> Self {
        Self::new()
    }
}

fn extract_request_host(req: &Request<Incoming>) -> Option<String> {
    let raw = req
        .headers()
        .get(HOST)
        .and_then(|h| h.to_str().ok())
        .or_else(|| req.uri().authority().map(|a| a.as_str()))?;
    // Strip optional `:port` (handling IPv6 bracketed hosts too)
    let stripped = if let Some(rest) = raw.strip_prefix('[') {
        rest.split(']').next().unwrap_or(raw)
    } else {
        raw.split(':').next().unwrap_or(raw)
    };
    let clean = stripped.trim().to_ascii_lowercase();
    if clean.is_empty() { None } else { Some(clean) }
}

fn is_upgrade_request(req: &Request<Incoming>) -> bool {
    if req.headers().contains_key(UPGRADE) {
        return true;
    }
    req.headers()
        .get(CONNECTION)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_ascii_lowercase().contains("upgrade"))
        .unwrap_or(false)
}

/// Rewrites an upstream `Set-Cookie` header value so browser cookies are shared across all
/// proxy-mode worktrees of the same project (`Domain=<project>.<tld>`):
/// - Preserves `__Host-` prefixed cookies untouched (RFC 6265bis forbids `Domain=` on `__Host-`).
/// - Replaces an existing `Domain=` attribute when it targets `<shared_domain>` or a subdomain thereof.
/// - Leaves cookies targeting unrelated external domains untouched.
/// - Appends `; Domain=<shared_domain>` to host-only cookies.
pub(crate) fn rewrite_set_cookie_domain(raw: &str, shared_domain: &str) -> String {
    let target = shared_domain
        .trim()
        .trim_start_matches('.')
        .to_ascii_lowercase();
    if target.is_empty() {
        return raw.to_string();
    }
    let parts: Vec<&str> = raw.split(';').collect();
    let Some(first) = parts.first() else {
        return raw.to_string();
    };
    let cookie_name = first
        .split_once('=')
        .map(|(n, _)| n.trim())
        .unwrap_or_else(|| first.trim());
    if cookie_name.starts_with("__Host-") {
        return raw.to_string();
    }

    let suffix = format!(".{target}");
    let mut found_domain = false;
    let mut rebuilt: Vec<String> = Vec::with_capacity(parts.len() + 1);
    rebuilt.push((*first).to_string());

    for attr in &parts[1..] {
        let trimmed = attr.trim();
        if let Some((k, v)) = trimmed.split_once('=') {
            if k.trim().eq_ignore_ascii_case("domain") {
                found_domain = true;
                let dom_val = v.trim().trim_start_matches('.').to_ascii_lowercase();
                if dom_val == target || dom_val.ends_with(&suffix) {
                    rebuilt.push(format!(" Domain={target}"));
                } else {
                    // Explicit external domain — leave the entire header untouched
                    return raw.to_string();
                }
                continue;
            }
        }
        rebuilt.push((*attr).to_string());
    }

    if !found_domain {
        rebuilt.push(format!(" Domain={target}"));
    }
    rebuilt.join(";")
}

fn rewrite_response_set_cookies(headers: &mut http::HeaderMap, shared_domain: Option<&str>) {
    let Some(domain) = shared_domain else {
        return;
    };
    let existing: Vec<HeaderValue> = headers
        .get_all(http::header::SET_COOKIE)
        .iter()
        .cloned()
        .collect();
    if existing.is_empty() {
        return;
    }
    headers.remove(http::header::SET_COOKIE);
    for val in existing {
        if let Ok(raw) = val.to_str() {
            let rewritten = rewrite_set_cookie_domain(raw, domain);
            if let Ok(hv) = HeaderValue::from_str(&rewritten) {
                headers.append(http::header::SET_COOKIE, hv);
                continue;
            }
        }
        headers.append(http::header::SET_COOKIE, val);
    }
}

fn is_hop_by_hop(name: &str) -> bool {
    matches!(
        name,
        "connection"
            | "keep-alive"
            | "proxy-authenticate"
            | "proxy-authorization"
            | "te"
            | "trailers"
            | "transfer-encoding"
            | "upgrade"
    )
}

fn path_matches_prefix(req_path: &str, prefix: &str) -> bool {
    if prefix == "/" {
        return true;
    }
    req_path == prefix
        || req_path
            .strip_prefix(prefix)
            .map(|rest| rest.starts_with('/'))
            .unwrap_or(false)
}

fn match_bucket<'a>(
    bucket: impl Iterator<Item = &'a RouteInfo>,
    req_path: &str,
) -> Option<RouteInfo> {
    let normalized_path = if req_path.is_empty() { "/" } else { req_path };
    let mut best_prefix: Option<(usize, &'a RouteInfo)> = None;
    let mut catch_all: Option<&'a RouteInfo> = None;

    for r in bucket {
        match r.path_prefix.as_deref() {
            Some(prefix) => {
                if path_matches_prefix(normalized_path, prefix) {
                    let len = prefix.len();
                    if best_prefix
                        .map(|(best_len, _)| len > best_len)
                        .unwrap_or(true)
                    {
                        best_prefix = Some((len, r));
                    }
                }
            }
            None => {
                catch_all = Some(r);
            }
        }
    }

    best_prefix
        .map(|(_, r)| r.clone())
        .or_else(|| catch_all.cloned())
}

enum RouteLookup {
    Matched(RouteInfo, bool),
    AmbiguousFallback,
    RejectedDnsRebinding,
    NotFound,
}

fn is_allowed_loopback_fallback_host(
    routes: &HashMap<String, Vec<RouteInfo>>,
    host: &str,
    tld: &str,
) -> bool {
    if host == "localhost" || host == tld || host.parse::<std::net::IpAddr>().is_ok() {
        return true;
    }
    routes.values().flat_map(|b| b.iter()).any(|r| {
        url::Url::parse(&r.url)
            .ok()
            .and_then(|u| u.host_str().map(|h| h.eq_ignore_ascii_case(host)))
            .unwrap_or(false)
    })
}

/// Resolves `(route, via_external_fallback)`.
/// Exact `*.localhost` / `*.<tld>` host matches take priority.
/// Requests arriving via an external hostname, bare localhost or an IP can
/// use an unambiguous fallback route.
/// When bound to loopback (`127.0.0.1` / `::1`), unrecognized external `Host` headers are rejected
/// with `403 Forbidden` to prevent browser DNS-rebinding attacks against local dev servers.
fn match_route(
    routes: &HashMap<String, Vec<RouteInfo>>,
    host: &str,
    req_path: &str,
    tld: &str,
    bind_is_loopback: bool,
) -> RouteLookup {
    if let Some(bucket) = routes.get(host) {
        return match match_bucket(bucket.iter(), req_path) {
            Some(r) => RouteLookup::Matched(r, false),
            None => RouteLookup::NotFound,
        };
    }

    // Never silently fall back for unknown `*.<tld>` worktree hostnames (e.g. `stopped.localhost`)
    let tld_suffix = format!(".{tld}");
    if host.ends_with(&tld_suffix) {
        return RouteLookup::NotFound;
    }

    if bind_is_loopback && !is_allowed_loopback_fallback_host(routes, host, tld) {
        return RouteLookup::RejectedDnsRebinding;
    }

    // External/cloud/tunnel/IP fallback -> prefer routes marked `is_default_fallback`
    let fallback_routes: Vec<&RouteInfo> = routes
        .values()
        .flat_map(|b| b.iter())
        .filter(|r| r.is_default_fallback)
        .collect();
    if let Some(first) = fallback_routes.first() {
        // Admission binds each hostname to one DeploymentKey. Shared paths
        // can have different launching worktrees within that same deployment.
        if fallback_routes.iter().any(|r| {
            r.repo_root != first.repo_root
                || r.env_name != first.env_name
                || !r.hostname.eq_ignore_ascii_case(&first.hostname)
        }) {
            return RouteLookup::AmbiguousFallback;
        }
        return match match_bucket(fallback_routes.into_iter(), req_path) {
            Some(r) => RouteLookup::Matched(r, true),
            None => RouteLookup::NotFound,
        };
    }

    // If only a single hostname bucket is active, serve it as fallback too
    if routes.len() == 1 {
        if let Some(only_bucket) = routes.values().next() {
            return match match_bucket(only_bucket.iter(), req_path) {
                Some(r) => RouteLookup::Matched(r, true),
                None => RouteLookup::NotFound,
            };
        }
    }

    RouteLookup::NotFound
}

async fn handle_proxy_request(
    mut req: Request<Incoming>,
    routes: Arc<RwLock<HashMap<String, Vec<RouteInfo>>>>,
    tld: Arc<String>,
    remote_addr: SocketAddr,
    is_https: bool,
    bind_is_loopback: bool,
    mut shutdown_rx: watch::Receiver<bool>,
) -> Result<Response<ProxyBody>, std::convert::Infallible> {
    // Reject forwarding loops.
    let hops = req
        .headers()
        .get(HOPS_HEADER)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<u8>().ok())
        .unwrap_or(0);
    if hops >= MAX_HOPS {
        let host_label = extract_request_host(&req).unwrap_or_else(|| "<unknown>".into());
        let body = format!(
            "508 Loop Detected by runtree reverse proxy for host `{host_label}` (hops={hops}).\n\n\
             Zero-change fixes in runtree.yaml (no app code changes needed):\n\
             1. Mount backend paths on the same hostname using `route: {{ paths: [\"/api\", \"/ws\"] }}` so runtree routes them directly.\n\
             2. Or point your dev proxy target env var at `{{{{ services.<backend>.internalUrl }}}}` (direct `http://127.0.0.1:<port>`).\n\
             3. If forwarding through a runtree hostname, send the destination Host header for HTTP and WebSocket traffic.\n"
        );
        return Ok(Response::builder()
            .status(StatusCode::LOOP_DETECTED)
            .header("content-type", "text/plain; charset=utf-8")
            .body(full_body(body))
            .unwrap());
    }

    // 2. Hostname + longest-prefix path route lookup (with cloud/external host fallback)
    let Some(host) = extract_request_host(&req) else {
        return Ok(Response::builder()
            .status(StatusCode::BAD_REQUEST)
            .body(full_body("Missing Host header"))
            .unwrap());
    };

    let req_path = req.uri().path().to_string();
    let lookup = {
        let guard = routes.read().expect("routes lock");
        match_route(&guard, &host, &req_path, &tld, bind_is_loopback)
    };

    let (route, via_fallback) = match lookup {
        RouteLookup::Matched(r, fb) => (r, fb),
        RouteLookup::AmbiguousFallback => {
            return Ok(Response::builder()
                .status(StatusCode::MISDIRECTED_REQUEST)
                .header("content-type", "text/plain; charset=utf-8")
                .body(full_body(
                    "Multiple default routes are active. Use an explicit routed hostname.\n",
                ))
                .unwrap());
        }
        RouteLookup::RejectedDnsRebinding => {
            let body = format!(
                "403 Forbidden — Untrusted Host header `{host}` rejected on loopback listener (DNS-rebinding protection).\n\
                 Use `*.{tld}`, `localhost`, `127.0.0.1`, or configure `routing.publicUrl` / `routing.bind: \"0.0.0.0\"` for external tunnels.\n"
            );
            return Ok(Response::builder()
                .status(StatusCode::FORBIDDEN)
                .header("content-type", "text/plain; charset=utf-8")
                .body(full_body(body))
                .unwrap());
        }
        RouteLookup::NotFound => {
            let active_list: Vec<String> = {
                let guard = routes.read().expect("routes lock");
                let mut items: Vec<String> = guard
                    .values()
                    .flat_map(|bucket| bucket.iter())
                    .map(|r| {
                        format!(
                            "  - {} -> 127.0.0.1:{} ({}/{})",
                            r.url, r.target_port, r.worktree_slug, r.service_id
                        )
                    })
                    .collect();
                items.sort();
                items
            };
            let list_text = if active_list.is_empty() {
                "  (no active routes)".to_string()
            } else {
                active_list.join("\n")
            };
            let body = format!(
                "404 Not Found — No runtree service registered for `{host}{req_path}`.\n\nActive runtree routes:\n{list_text}\n"
            );
            return Ok(Response::builder()
                .status(StatusCode::NOT_FOUND)
                .header("content-type", "text/plain; charset=utf-8")
                .body(full_body(body))
                .unwrap());
        }
    };

    let upstream_addr = format!("127.0.0.1:{}", route.target_port);
    let upstream_stream = match tokio::time::timeout(
        UPSTREAM_CONNECT_TIMEOUT,
        TcpStream::connect(&upstream_addr),
    )
    .await
    {
        Ok(Ok(s)) => {
            let _ = s.set_nodelay(true);
            s
        }
        Ok(Err(e)) => {
            // Fallback to IPv6 loopback (`[::1]`) once if the upstream dev server ignored
            // `HOST=127.0.0.1` and bound only `::1:<port>`.
            if e.kind() == std::io::ErrorKind::ConnectionRefused {
                let v6_upstream = format!("[::1]:{}", route.target_port);
                if let Ok(Ok(s)) =
                    tokio::time::timeout(Duration::from_secs(2), TcpStream::connect(&v6_upstream))
                        .await
                {
                    let _ = s.set_nodelay(true);
                    s
                } else {
                    let body = format!(
                        "502 Bad Gateway — runtree service `{}` ({}) on {} is not accepting connections yet: {e}\n",
                        route.service_id, route.worktree_slug, upstream_addr
                    );
                    return Ok(Response::builder()
                        .status(StatusCode::BAD_GATEWAY)
                        .header("content-type", "text/plain; charset=utf-8")
                        .body(full_body(body))
                        .unwrap());
                }
            } else {
                let body = format!(
                    "502 Bad Gateway — runtree service `{}` ({}) on {} is not accepting connections yet: {e}\n",
                    route.service_id, route.worktree_slug, upstream_addr
                );
                return Ok(Response::builder()
                    .status(StatusCode::BAD_GATEWAY)
                    .header("content-type", "text/plain; charset=utf-8")
                    .body(full_body(body))
                    .unwrap());
            }
        }
        Err(_) => {
            let body = format!(
                "504 Gateway Timeout — timed out connecting to runtree service `{}` ({}) on {}\n",
                route.service_id, route.worktree_slug, upstream_addr
            );
            return Ok(Response::builder()
                .status(StatusCode::GATEWAY_TIMEOUT)
                .header("content-type", "text/plain; charset=utf-8")
                .body(full_body(body))
                .unwrap());
        }
    };

    let orig_host = req
        .headers()
        .get(HOST)
        .and_then(|h| h.to_str().ok())
        .map(str::to_string)
        .unwrap_or_else(|| host.clone());
    // Honor the protocol supplied by an outer reverse proxy.
    let forwarded_proto = req
        .headers()
        .get("x-forwarded-proto")
        .and_then(|h| h.to_str().ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            if is_https {
                "https".to_string()
            } else {
                "http".to_string()
            }
        });
    let forwarded_for = match req
        .headers()
        .get("x-forwarded-for")
        .and_then(|h| h.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(existing) => format!("{existing}, {}", remote_addr.ip()),
        None => remote_addr.ip().to_string(),
    };
    let upgrade = is_upgrade_request(&req);

    // Prepare upstream HTTP/1.1 connection
    let io = TokioIo::new(upstream_stream);
    let (mut sender, conn) = match hyper::client::conn::http1::handshake(io).await {
        Ok(pair) => pair,
        Err(e) => {
            return Ok(Response::builder()
                .status(StatusCode::BAD_GATEWAY)
                .body(full_body(format!(
                    "502 Bad Gateway — upstream handshake failed: {e}\n"
                )))
                .unwrap());
        }
    };

    tokio::spawn(async move {
        let _ = conn.with_upgrades().await;
    });

    // Rebuild path+query URI for upstream HTTP/1.1 request
    let path_and_query = req
        .uri()
        .path_and_query()
        .map(|pq| pq.as_str())
        .unwrap_or("/");
    let Ok(upstream_uri) = path_and_query.parse::<http::Uri>() else {
        return Ok(Response::builder()
            .status(StatusCode::BAD_REQUEST)
            .body(full_body("Invalid request URI"))
            .unwrap());
    };

    let mut out_builder = Request::builder()
        .method(req.method().clone())
        .uri(upstream_uri);
    for (k, v) in req.headers() {
        let lower = k.as_str().to_ascii_lowercase();
        if !upgrade && is_hop_by_hop(&lower) {
            continue;
        }
        if matches!(
            lower.as_str(),
            "host" | "x-forwarded-host" | "x-forwarded-proto" | "x-forwarded-for"
        ) || lower == HOPS_HEADER
        {
            continue;
        }
        out_builder = out_builder.header(k, v);
    }

    // External hosts terminate here; address the upstream by its local authority.
    let upstream_host = if via_fallback {
        format!("localhost:{}", route.target_port)
    } else {
        orig_host.clone()
    };

    out_builder = out_builder
        .header(HOST, &upstream_host)
        .header("x-forwarded-host", &orig_host)
        .header("x-forwarded-proto", &forwarded_proto)
        .header("x-forwarded-for", &forwarded_for)
        .header(
            HeaderName::from_static(HOPS_HEADER),
            HeaderValue::from_str(&(hops + 1).to_string()).unwrap(),
        );

    if upgrade {
        // Capture client upgrade handle BEFORE sending empty body upstream
        let client_upgrade = hyper::upgrade::on(&mut req);
        let upstream_req = out_builder.body(full_body(Bytes::new())).unwrap();
        let mut upstream_res = match sender.send_request(upstream_req).await {
            Ok(r) => r,
            Err(e) => {
                return Ok(Response::builder()
                    .status(StatusCode::BAD_GATEWAY)
                    .body(full_body(format!(
                        "502 Bad Gateway — upgrade failed: {e}\n"
                    )))
                    .unwrap());
            }
        };

        if upstream_res.status() == StatusCode::SWITCHING_PROTOCOLS {
            let mut client_res = Response::builder().status(StatusCode::SWITCHING_PROTOCOLS);
            for (k, v) in upstream_res.headers() {
                if k == http::header::SET_COOKIE {
                    if let (Some(domain), Ok(raw)) = (route.cookie_domain.as_deref(), v.to_str()) {
                        let rewritten = rewrite_set_cookie_domain(raw, domain);
                        if let Ok(hv) = HeaderValue::from_str(&rewritten) {
                            client_res = client_res.header(k, hv);
                            continue;
                        }
                    }
                }
                client_res = client_res.header(k, v);
            }
            let upstream_upgrade = hyper::upgrade::on(&mut upstream_res);
            tokio::spawn(async move {
                if let Ok((client_io, upstream_io)) =
                    tokio::try_join!(client_upgrade, upstream_upgrade)
                {
                    let mut c = TokioIo::new(client_io);
                    let mut u = TokioIo::new(upstream_io);
                    tokio::select! {
                        _ = tokio::io::copy_bidirectional(&mut c, &mut u) => {}
                        _ = shutdown_rx.changed() => {}
                    }
                }
            });
            return Ok(client_res.body(full_body(Bytes::new())).unwrap());
        }

        // Upstream declined upgrade; stream its normal HTTP response
        let (mut parts, body) = upstream_res.into_parts();
        rewrite_response_set_cookies(&mut parts.headers, route.cookie_domain.as_deref());
        return Ok(Response::from_parts(parts, body.boxed()));
    }

    // Standard HTTP/1.1 + SSE streaming path (zero buffering).
    // Send `Connection: close` on single-use upstream connections so local dev servers
    // (Node/Vite/FastAPI) immediately reclaim sockets instead of holding idle keep-alive FDs.
    let upstream_req = out_builder
        .header(CONNECTION, "close")
        .body(req.into_body().boxed())
        .unwrap();
    match sender.send_request(upstream_req).await {
        Ok(upstream_res) => {
            let (mut parts, body) = upstream_res.into_parts();
            parts.headers.remove("transfer-encoding");
            parts.headers.remove("connection");
            parts.headers.remove("keep-alive");
            rewrite_response_set_cookies(&mut parts.headers, route.cookie_domain.as_deref());
            Ok(Response::from_parts(parts, body.boxed()))
        }
        Err(e) => Ok(Response::builder()
            .status(StatusCode::BAD_GATEWAY)
            .header("content-type", "text/plain; charset=utf-8")
            .body(full_body(format!(
                "502 Bad Gateway — upstream `{}` failed: {e}\n",
                route.service_id
            )))
            .unwrap()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_unclaimed_leases_expire_and_removing_a_pane_releases_its_ports() {
        let proxy = ProxyManager::new();
        let ports = proxy.reserve_ports(3).unwrap();
        proxy.register_direct_ports("direct", vec![ports[0]]);
        proxy.register_route(RouteInfo {
            hostname: "app.localhost".into(),
            path_prefix: None,
            url: "http://app.localhost".into(),
            target_port: ports[1],
            repo_root: "/repo".into(),
            worktree_slug: "main".into(),
            env_name: "local".into(),
            service_id: "app".into(),
            pane_id: Some("routed".into()),
            pid: None,
            https: false,
            is_default_fallback: false,
            cookie_domain: None,
        });
        {
            let mut reservations = proxy.reservations.lock().unwrap();
            assert!(reservations[&ports[0]].pending_since.is_none());
            assert!(reservations[&ports[1]].pending_since.is_none());
            let abandoned = reservations.get_mut(&ports[2]).unwrap();
            *abandoned.pending_since.as_mut().unwrap() -= PORT_RESERVATION_TTL;
        }
        assert_eq!(proxy.reserved_ports(), HashSet::from([ports[0], ports[1]]));
        proxy.remove_route_by_pane("direct");
        assert_eq!(proxy.reserved_ports(), HashSet::from([ports[1]]));
        proxy.remove_route_by_pane("routed");
        assert!(proxy.reservations.lock().unwrap().is_empty());
    }
}
