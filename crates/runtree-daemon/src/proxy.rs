use bytes::Bytes;
use http::header::{CONNECTION, HOST, HeaderName, HeaderValue, UPGRADE};
use http::{Request, Response, StatusCode};
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use hyper_util::server::conn::auto;
use ring::rand::{SecureRandom, SystemRandom};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, broadcast, watch};
use tokio_rustls::TlsAcceptor;

use runtree_protocol::{
    DeploymentKey, EnsureProxyRequest, ExitCode, PaneInfo, ProxyStatusCounts, ProxySummary,
    ResolvedDeployment, RouteInfo, RuntreeError, RuntreeResult, SensitiveValues,
    TrafficQueryRequest, TrafficQueryResponse, TrafficRecord, TrafficSource,
};

use crate::observation::{EventClock, LiveEvent, ObservationStore, StoredEvent};
use crate::port_allocator::{PortLease, reserve_free_ports};
use crate::tls::build_tls_server_config_in;

const HOPS_HEADER: &str = "x-runtree-hops";
pub const PROBE_HEADER: &str = "x-runtree-probe";
const MAX_HOPS: u8 = 5;
const MAX_TRAFFIC_RECORDS: usize = 2_000;
const MAX_PROBE_RECORDS: usize = 256;
const MAX_TRACKED_DEPLOYMENTS: usize = 1_024;
const DEFAULT_TRAFFIC_LIMIT: u32 = 100;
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
    accept_tasks: Vec<tokio::task::JoinHandle<()>>,
    #[cfg(test)]
    conn_limit: Arc<Semaphore>,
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
    check_route_admission_with_public(routes, panes, deployment, service, hostname, None, paths)
}

pub fn check_route_admission_with_public(
    routes: &[RouteInfo],
    panes: &[PaneInfo],
    deployment: &DeploymentKey,
    service: &str,
    hostname: &str,
    public_hostname: Option<&str>,
    paths: &[String],
) -> RuntreeResult<()> {
    for r in routes {
        let host_conflict = r.hostname.eq_ignore_ascii_case(hostname)
            || r.public_hostname
                .as_deref()
                .is_some_and(|p| p.eq_ignore_ascii_case(hostname));
        let public_conflict = public_hostname.is_some_and(|cand| {
            r.hostname.eq_ignore_ascii_case(cand)
                || r.public_hostname
                    .as_deref()
                    .is_some_and(|p| p.eq_ignore_ascii_case(cand))
        });
        if !host_conflict && !public_conflict {
            continue;
        }
        let conflicting_host = if host_conflict {
            hostname
        } else {
            public_hostname.unwrap_or(hostname)
        };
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
                format!(
                    "Route on {conflicting_host} is already owned by another deployment or service"
                ),
                ExitCode::Conflict,
            )
            .with_detail("hostname", serde_json::json!(conflicting_host))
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

/// Explicit traffic attribution scope for a run, including its `run`-scoped services
/// and any shared `worktree`/`repository`-scoped services it uses.
#[derive(Debug, Clone, Default)]
pub struct TrafficRunScope {
    pub deployment_ids: BTreeSet<String>,
    pub service_pairs: BTreeSet<(String, String)>,
    pub pane_ids: BTreeSet<String>,
}

impl TrafficRunScope {
    pub fn matches(&self, rec: &TrafficRecord) -> bool {
        if let Some(ref pid) = rec.pane_id
            && self.pane_ids.contains(pid)
        {
            return true;
        }
        if let (Some(dep_id), Some(svc)) = (&rec.deployment_id, &rec.service)
            && self.service_pairs.contains(&(dep_id.clone(), svc.clone()))
        {
            return true;
        }
        if let Some(ref dep_id) = rec.deployment_id
            && self.deployment_ids.contains(dep_id)
        {
            return true;
        }
        false
    }
}

fn insert_bounded_instant<K: Ord + Clone>(map: &mut BTreeMap<K, Instant>, key: K, now: Instant) {
    if !map.contains_key(&key)
        && map.len() >= MAX_TRACKED_DEPLOYMENTS
        && let Some(oldest_key) = map.iter().min_by_key(|(_, ts)| *ts).map(|(k, _)| k.clone())
    {
        map.remove(&oldest_key);
    }
    map.insert(key, now);
}

#[derive(Default)]
struct ActivityTracker {
    by_deployment: BTreeMap<String, Instant>,
    by_service: BTreeMap<(String, String), Instant>,
    by_pane: BTreeMap<String, (Option<String>, Instant)>,
}

impl ActivityTracker {
    fn clear(&mut self) {
        self.by_deployment.clear();
        self.by_service.clear();
        self.by_pane.clear();
    }

    fn record(&mut self, rec: &TrafficRecord, now: Instant) {
        if let Some(ref dep_id) = rec.deployment_id {
            insert_bounded_instant(&mut self.by_deployment, dep_id.clone(), now);
            if let Some(ref svc) = rec.service {
                insert_bounded_instant(&mut self.by_service, (dep_id.clone(), svc.clone()), now);
            }
        }
        if let Some(ref pane_id) = rec.pane_id {
            if !self.by_pane.contains_key(pane_id)
                && self.by_pane.len() >= MAX_TRACKED_DEPLOYMENTS
                && let Some(oldest_key) = self
                    .by_pane
                    .iter()
                    .min_by_key(|(_, (_, ts))| *ts)
                    .map(|(k, _)| k.clone())
            {
                self.by_pane.remove(&oldest_key);
            }
            self.by_pane
                .insert(pane_id.clone(), (rec.service.clone(), now));
        }
    }

    fn latest_for_scope(
        &self,
        scope: &TrafficRunScope,
        allowed_services: &BTreeSet<String>,
    ) -> Option<Instant> {
        let mut latest: Option<Instant> = None;
        let mut bump = |ts: Instant| {
            if latest.is_none_or(|prev| ts > prev) {
                latest = Some(ts);
            }
        };
        for pane_id in &scope.pane_ids {
            if let Some((svc, ts)) = self.by_pane.get(pane_id)
                && (allowed_services.is_empty()
                    || svc.as_deref().is_some_and(|s| allowed_services.contains(s)))
            {
                bump(*ts);
            }
        }
        for pair in &scope.service_pairs {
            if (allowed_services.is_empty() || allowed_services.contains(&pair.1))
                && let Some(&ts) = self.by_service.get(pair)
            {
                bump(ts);
            }
        }
        for dep_id in &scope.deployment_ids {
            if allowed_services.is_empty() {
                if let Some(&ts) = self.by_deployment.get(dep_id) {
                    bump(ts);
                }
            } else {
                for svc in allowed_services {
                    if let Some(&ts) = self.by_service.get(&(dep_id.clone(), svc.clone())) {
                        bump(ts);
                    }
                }
            }
        }
        latest
    }
}

/// Segregated RAM-only ring store for reverse-proxy traffic and probe telemetry.
/// Keeps `Ready`/`Health` probes in a separate 256-entry ring so background polling
/// never evicts real `Traffic` or `Verify` records from the 2,000-entry ring.
pub struct TrafficStore {
    traffic_ring: Mutex<VecDeque<TrafficRecord>>,
    probe_ring: Mutex<VecDeque<TrafficRecord>>,
    pane_secrets: RwLock<HashMap<String, SensitiveValues>>,
    union_secrets: RwLock<SensitiveValues>,
    latest_activity: RwLock<ActivityTracker>,
    clock: Arc<EventClock>,
    observation: Option<Arc<ObservationStore>>,
    traffic_tx: broadcast::Sender<TrafficRecord>,
}

impl TrafficStore {
    pub fn new(clock: Arc<EventClock>, observation: Option<Arc<ObservationStore>>) -> Self {
        let (traffic_tx, _) = broadcast::channel(1024);
        Self {
            traffic_ring: Mutex::new(VecDeque::with_capacity(64)),
            probe_ring: Mutex::new(VecDeque::with_capacity(32)),
            pane_secrets: RwLock::new(HashMap::new()),
            union_secrets: RwLock::new(SensitiveValues::default()),
            latest_activity: RwLock::new(ActivityTracker::default()),
            clock,
            observation,
            traffic_tx,
        }
    }

    fn rebuild_union_secrets(&self) {
        let union = self
            .pane_secrets
            .read()
            .map(|guard| {
                guard
                    .values()
                    .fold(SensitiveValues::default(), |acc, sv| acc.merge(sv))
            })
            .unwrap_or_default();
        if let Ok(mut u) = self.union_secrets.write() {
            *u = union;
        }
    }

    pub fn register_pane_secrets(&self, pane_id: &str, sensitive: SensitiveValues) {
        if let Ok(mut guard) = self.pane_secrets.write() {
            guard.insert(pane_id.to_string(), sensitive);
        }
        self.rebuild_union_secrets();
    }

    pub fn remove_pane_secrets(&self, pane_id: &str) {
        if let Ok(mut guard) = self.pane_secrets.write() {
            guard.remove(pane_id);
        }
        self.rebuild_union_secrets();
    }

    pub fn clear_all(&self) {
        if let Ok(mut r) = self.traffic_ring.lock() {
            r.clear();
        }
        if let Ok(mut p) = self.probe_ring.lock() {
            p.clear();
        }
        if let Ok(mut g) = self.pane_secrets.write() {
            g.clear();
        }
        if let Ok(mut u) = self.union_secrets.write() {
            *u = SensitiveValues::default();
        }
        if let Ok(mut a) = self.latest_activity.write() {
            a.clear();
        }
    }

    /// Returns the most recent non-probe matched proxy traffic timestamp per deployment ID.
    pub fn latest_activity_by_deployment(&self) -> BTreeMap<String, Instant> {
        self.latest_activity
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .by_deployment
            .clone()
    }

    /// Returns the most recent monotonic non-probe proxy traffic timestamp for a run scope,
    /// covering both `run`-scoped services and shared `worktree`/`repository` services.
    pub fn latest_activity_for_scope(
        &self,
        scope: &TrafficRunScope,
        allowed_services: &BTreeSet<String>,
    ) -> Option<Instant> {
        self.latest_activity
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .latest_for_scope(scope, allowed_services)
    }

    /// Snapshots the matched pane's secrets (plus the current proxy union) before an
    /// upstream request begins so stopping or crashing a pane mid-request cannot drop its
    /// redaction set before `record()` logs the failure.
    pub fn snapshot_secrets(&self, pane_id: Option<&str>) -> SensitiveValues {
        let mut merged = self
            .union_secrets
            .read()
            .map(|u| u.clone())
            .unwrap_or_default();
        if let Some(pid) = pane_id
            && let Ok(guard) = self.pane_secrets.read()
            && let Some(sv) = guard.get(pid)
        {
            merged = merged.merge(sv);
        }
        merged
    }

    pub fn scrub_target(
        &self,
        pane_id: Option<&str>,
        raw_target: &str,
        extra_secrets: Option<&SensitiveValues>,
    ) -> String {
        let mut scrubbed = raw_target.to_string();
        if let Some(sv) = extra_secrets
            && !sv.is_empty()
        {
            scrubbed = sv.redact_http_target(&scrubbed);
        }
        if let Some(pid) = pane_id
            && let Ok(guard) = self.pane_secrets.read()
            && let Some(sv) = guard.get(pid)
        {
            scrubbed = sv.redact_http_target(&scrubbed);
        } else if let Ok(union) = self.union_secrets.read()
            && !union.is_empty()
        {
            scrubbed = union.redact_http_target(&scrubbed);
        }
        scrubbed
    }

    pub fn scrub_text(
        &self,
        pane_id: Option<&str>,
        raw: &str,
        extra_secrets: Option<&SensitiveValues>,
    ) -> String {
        let mut scrubbed = raw.to_string();
        if let Some(sv) = extra_secrets
            && !sv.is_empty()
        {
            scrubbed = sv.redact(&scrubbed);
        }
        if let Some(pid) = pane_id
            && let Ok(guard) = self.pane_secrets.read()
            && let Some(sv) = guard.get(pid)
        {
            scrubbed = sv.redact(&scrubbed);
        } else if let Ok(union) = self.union_secrets.read()
            && !union.is_empty()
        {
            scrubbed = union.redact(&scrubbed);
        }
        scrubbed
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record(
        &self,
        request_id: String,
        trace_id: String,
        source: TrafficSource,
        method: String,
        host: String,
        raw_path_and_query: &str,
        status: u16,
        ttfb_ms: u64,
        route: Option<&RouteInfo>,
        upstream_error: Option<String>,
    ) -> TrafficRecord {
        self.record_with_secrets(
            request_id,
            trace_id,
            source,
            method,
            host,
            raw_path_and_query,
            status,
            ttfb_ms,
            route,
            upstream_error,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record_with_secrets(
        &self,
        request_id: String,
        trace_id: String,
        source: TrafficSource,
        method: String,
        host: String,
        raw_path_and_query: &str,
        status: u16,
        ttfb_ms: u64,
        route: Option<&RouteInfo>,
        upstream_error: Option<String>,
        extra_secrets: Option<&SensitiveValues>,
    ) -> TrafficRecord {
        let pane_id = route.and_then(|r| r.pane_id.clone());
        let mut path = self.scrub_target(pane_id.as_deref(), raw_path_and_query, extra_secrets);
        const MAX_TRAFFIC_PATH_BYTES: usize = 4096;
        if path.len() > MAX_TRAFFIC_PATH_BYTES {
            let mut end = MAX_TRAFFIC_PATH_BYTES.saturating_sub(3);
            while end > 0 && !path.is_char_boundary(end) {
                end -= 1;
            }
            path.truncate(end);
            path.push_str("...");
        }
        let upstream_error =
            upstream_error.map(|e| self.scrub_text(pane_id.as_deref(), &e, extra_secrets));
        let rec = TrafficRecord {
            seq: self.clock.next(),
            ts: runtree_core::timestamp::now_utc_rfc3339(),
            request_id,
            trace_id,
            source,
            method,
            host,
            path,
            status,
            ttfb_ms,
            service: route.map(|r| r.service_id.clone()),
            pane_id: pane_id.clone(),
            deployment_id: route.and_then(|r| r.deployment_id.clone()),
            upstream_error,
        };
        let is_probe = matches!(source, TrafficSource::Ready | TrafficSource::Health);
        if !is_probe && (rec.deployment_id.is_some() || rec.pane_id.is_some()) {
            let mut activity = self
                .latest_activity
                .write()
                .unwrap_or_else(|e| e.into_inner());
            activity.record(&rec, Instant::now());
        }
        if is_probe {
            if let Ok(mut ring) = self.probe_ring.lock() {
                while ring.len() >= MAX_PROBE_RECORDS {
                    ring.pop_front();
                }
                ring.push_back(rec.clone());
            }
        } else if let Ok(mut ring) = self.traffic_ring.lock() {
            while ring.len() >= MAX_TRAFFIC_RECORDS {
                ring.pop_front();
            }
            ring.push_back(rec.clone());
        }
        if self.traffic_tx.receiver_count() > 0 {
            let _ = self.traffic_tx.send(rec.clone());
        }
        if !is_probe
            && let Some(ref obs) = self.observation
            && obs.has_live_subscribers()
        {
            obs.publish_live(LiveEvent {
                key: None,
                pane_id,
                service_id: rec.service.clone(),
                event: StoredEvent::Proxy(rec.clone()),
            });
        }
        rec
    }

    pub fn subscribe(&self) -> broadcast::Receiver<TrafficRecord> {
        self.traffic_tx.subscribe()
    }

    fn collect_records(&self, include_probes: bool) -> Vec<TrafficRecord> {
        let mut out: Vec<TrafficRecord> = self
            .traffic_ring
            .lock()
            .map(|r| r.iter().cloned().collect())
            .unwrap_or_default();
        if include_probes {
            if let Ok(probes) = self.probe_ring.lock() {
                out.extend(probes.iter().cloned());
            }
            out.sort_by_key(|r| r.seq);
        }
        out
    }

    pub fn records_for_scope(
        &self,
        scope: &TrafficRunScope,
        allowed_services: &BTreeSet<String>,
        include_probes: bool,
    ) -> Vec<TrafficRecord> {
        self.collect_records(include_probes)
            .into_iter()
            .filter(|r| {
                scope.matches(r)
                    && (allowed_services.is_empty()
                        || r.service
                            .as_deref()
                            .is_some_and(|s| allowed_services.contains(s)))
            })
            .collect()
    }

    pub fn summarize_scope(
        &self,
        scope: &TrafficRunScope,
        allowed_services: &BTreeSet<String>,
        after_cursor: Option<u64>,
    ) -> ProxySummary {
        let mut counts = ProxyStatusCounts::default();
        let mut errors = Vec::new();
        for rec in self.collect_records(false) {
            if after_cursor.is_some_and(|c| rec.seq <= c) {
                continue;
            }
            if !scope.matches(&rec) {
                continue;
            }
            if !allowed_services.is_empty()
                && !rec
                    .service
                    .as_deref()
                    .is_some_and(|s| allowed_services.contains(s))
            {
                continue;
            }
            match rec.status {
                200..=299 => counts.s2xx += 1,
                300..=399 => counts.s3xx += 1,
                400..=499 => counts.s4xx += 1,
                500..=599 => counts.s5xx += 1,
                _ => {}
            }
            if rec.status >= 400 || rec.upstream_error.is_some() {
                counts.errors += 1;
                errors.push(rec);
            }
        }
        let start = errors.len().saturating_sub(5);
        ProxySummary {
            counts,
            recent_errors: errors[start..].to_vec(),
        }
    }

    pub fn query(
        &self,
        req: &TrafficQueryRequest,
        min_seq_from_mark: Option<u64>,
    ) -> RuntreeResult<TrafficQueryResponse> {
        self.query_with_scope(req, None, None, min_seq_from_mark)
    }

    pub fn query_with_scope(
        &self,
        req: &TrafficQueryRequest,
        scope: Option<&TrafficRunScope>,
        archived_records: Option<&[TrafficRecord]>,
        min_seq_from_mark: Option<u64>,
    ) -> RuntreeResult<TrafficQueryResponse> {
        if let Some(ref spec) = req.status_spec {
            validate_status_spec(spec)?;
        }
        let snapshot_cursor = self.clock.current();
        let cutoff_ms = req.since_ms.map(|ms| {
            let delta = i64::try_from(ms).unwrap_or(i64::MAX);
            runtree_core::timestamp::now_utc_ms().saturating_sub(delta)
        });
        let is_archived = archived_records.is_some();
        let source_records: Vec<TrafficRecord> = match archived_records {
            Some(recs) => recs.to_vec(),
            None => self.collect_records(req.include_probes),
        };
        let mut matched: Vec<TrafficRecord> = source_records
            .into_iter()
            .filter(|r| {
                if let Some(after) = req.after_cursor
                    && r.seq <= after
                {
                    return false;
                }
                if let Some(min_s) = min_seq_from_mark
                    && r.seq < min_s
                {
                    return false;
                }
                if let Some(cutoff) = cutoff_ms
                    && runtree_core::timestamp::parse_rfc3339_ms(&r.ts).unwrap_or(0) < cutoff
                {
                    return false;
                }
                matches_traffic_filter(
                    r,
                    scope,
                    // Archived records are already scoped to the rolled-back run (including its
                    // shared services, whose `RouteInfo.deployment_id` may be a shared ID).
                    if is_archived && scope.is_none() {
                        None
                    } else {
                        req.deployment_id.as_deref()
                    },
                    req.service.as_deref(),
                    req.status_spec.as_deref(),
                    req.errors_only,
                    req.request_id.as_deref(),
                    req.trace_id.as_deref(),
                    req.include_probes,
                )
            })
            .collect();

        let total_matched = matched.len();
        let limit = req.limit.unwrap_or(DEFAULT_TRAFFIC_LIMIT) as usize;
        let truncated = matched.len() > limit;
        if truncated {
            let drop_n = matched.len() - limit;
            matched.drain(..drop_n);
        }
        let next_cursor = matched
            .last()
            .map(|r| r.seq)
            .unwrap_or(snapshot_cursor)
            .max(req.after_cursor.unwrap_or(0));
        Ok(TrafficQueryResponse {
            records: matched,
            next_cursor,
            total_matched,
            truncated,
        })
    }
}

#[allow(clippy::too_many_arguments)]
pub fn matches_traffic_filter(
    rec: &TrafficRecord,
    scope: Option<&TrafficRunScope>,
    deployment_id: Option<&str>,
    service: Option<&str>,
    status_spec: Option<&str>,
    errors_only: bool,
    request_id: Option<&str>,
    trace_id: Option<&str>,
    include_probes: bool,
) -> bool {
    if !include_probes && matches!(rec.source, TrafficSource::Ready | TrafficSource::Health) {
        return false;
    }
    if let Some(run_scope) = scope {
        if !run_scope.matches(rec) {
            return false;
        }
    } else if let Some(dep_id) = deployment_id
        && rec.deployment_id.as_deref() != Some(dep_id)
    {
        return false;
    }
    if let Some(svc) = service
        && rec.service.as_deref() != Some(svc)
    {
        return false;
    }
    if errors_only && rec.status < 400 && rec.upstream_error.is_none() {
        return false;
    }
    if let Some(spec) = status_spec
        && !matches_status_spec(rec.status, spec)
    {
        return false;
    }
    if let Some(rid) = request_id {
        let extracted = crate::observation::extract_traceparent_trace_id(rid);
        if rec.request_id != rid
            && rec.trace_id != rid
            && extracted.as_deref() != Some(rec.trace_id.as_str())
        {
            return false;
        }
    }
    if let Some(tid) = trace_id {
        let extracted = crate::observation::extract_traceparent_trace_id(tid);
        if rec.trace_id != tid && extracted.as_deref() != Some(rec.trace_id.as_str()) {
            return false;
        }
    }
    true
}

pub fn validate_status_spec(spec: &str) -> RuntreeResult<()> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return Err(RuntreeError::new(
            "INVALID_ARGS",
            "Empty `--status` filter",
            ExitCode::InvalidArgs,
        )
        .with_hint(
            "Use HTTP status codes or ranges like `5xx`, `4xx,5xx`, `404`, `500-504`, or `>=400`.",
        ));
    }
    for raw_part in trimmed.split(',') {
        let part = raw_part.trim().to_ascii_lowercase();
        let valid = if part.is_empty() {
            false
        } else if let Some(rest) = part.strip_prefix(">=").or_else(|| part.strip_prefix("<=")) {
            rest.trim()
                .parse::<u16>()
                .is_ok_and(|n| (100..=599).contains(&n))
        } else if part.len() == 3 && part.ends_with("xx") {
            part.chars()
                .next()
                .and_then(|c| c.to_digit(10))
                .is_some_and(|d| (1..=5).contains(&d))
        } else if let Some((a, b)) = part.split_once('-') {
            matches!(
                (a.trim().parse::<u16>(), b.trim().parse::<u16>()),
                (Ok(lo), Ok(hi)) if (100..=599).contains(&lo) && (100..=599).contains(&hi) && lo <= hi
            )
        } else {
            part.parse::<u16>().is_ok_and(|n| (100..=599).contains(&n))
        };
        if !valid {
            return Err(RuntreeError::new(
                "INVALID_ARGS",
                format!("Invalid `--status` filter \"{spec}\""),
                ExitCode::InvalidArgs,
            )
            .with_hint(
                "Use HTTP status codes or ranges like `5xx`, `4xx,5xx`, `404`, `500-504`, or `>=400`.",
            ));
        }
    }
    Ok(())
}

pub fn matches_status_spec(status: u16, spec: &str) -> bool {
    for raw_part in spec.split(',') {
        let part = raw_part.trim().to_ascii_lowercase();
        if part.is_empty() {
            continue;
        }
        if let Some(rest) = part.strip_prefix(">=") {
            if let Ok(n) = rest.trim().parse::<u16>()
                && status >= n
            {
                return true;
            }
        } else if let Some(rest) = part.strip_prefix("<=") {
            if let Ok(n) = rest.trim().parse::<u16>()
                && status <= n
            {
                return true;
            }
        } else if part.len() == 3 && part.ends_with("xx") {
            if let Some(digit) = part.chars().next().and_then(|c| c.to_digit(10)) {
                let lo = (digit as u16) * 100;
                if status >= lo && status < lo + 100 {
                    return true;
                }
            }
        } else if let Some((a, b)) = part.split_once('-') {
            if let (Ok(lo), Ok(hi)) = (a.trim().parse::<u16>(), b.trim().parse::<u16>())
                && status >= lo
                && status <= hi
            {
                return true;
            }
        } else if let Ok(exact) = part.parse::<u16>()
            && status == exact
        {
            return true;
        }
    }
    false
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefaultRouteOverride {
    pub run_id: String,
    pub service_targets: Vec<(String, String)>,
}

impl DefaultRouteOverride {
    pub fn matches(&self, route: &RouteInfo) -> bool {
        route.deployment_id.as_deref().is_some_and(|did| {
            self.service_targets
                .iter()
                .any(|(d, s)| d == did && s == &route.service_id)
        })
    }
}

#[derive(Debug, Default)]
struct RouteTable {
    /// Canonical route storage keyed by lowercase local `route.hostname`.
    by_host: HashMap<String, Vec<RouteInfo>>,
    /// Secondary lookup index keyed by lowercase `route.public_hostname`.
    by_public_host: HashMap<String, Vec<RouteInfo>>,
}

impl RouteTable {
    fn is_empty(&self) -> bool {
        self.by_host.is_empty()
    }

    fn rebuild_public_index(&mut self) {
        self.by_public_host.clear();
        for bucket in self.by_host.values() {
            for route in bucket {
                if let Some(ref pub_host) = route.public_hostname {
                    let key = pub_host.to_ascii_lowercase();
                    let pub_bucket = self.by_public_host.entry(key).or_default();
                    pub_bucket.retain(|existing| existing.path_prefix != route.path_prefix);
                    pub_bucket.push(route.clone());
                }
            }
        }
    }
}

#[derive(Clone)]
struct ProxyContext {
    routes: Arc<RwLock<RouteTable>>,
    default_route_override: Arc<RwLock<Option<DefaultRouteOverride>>>,
    traffic: Arc<TrafficStore>,
    tld: Arc<String>,
    bind_host: Arc<String>,
    is_https: bool,
    bind_is_loopback: bool,
    conn_limit: Arc<Semaphore>,
}

/// Manages the built-in HTTP/1.1 + HTTP/2 + WebSocket + Local-HTTPS reverse proxy
/// running inside `runtree-daemon`.
pub struct ProxyManager {
    routes: Arc<RwLock<RouteTable>>,
    direct_ports: Arc<RwLock<HashMap<String, Vec<u16>>>>,
    default_route_override: Arc<RwLock<Option<DefaultRouteOverride>>>,
    reservations: Mutex<HashMap<u16, Reservation>>,
    traffic: Arc<TrafficStore>,
    listener: MutexState,
    tls_dir_override: Option<std::path::PathBuf>,
}

type MutexState = Arc<tokio::sync::Mutex<Option<ActiveListener>>>;

impl ProxyManager {
    pub fn new() -> Self {
        Self {
            routes: Arc::new(RwLock::new(RouteTable::default())),
            direct_ports: Arc::new(RwLock::new(HashMap::new())),
            default_route_override: Arc::new(RwLock::new(None)),
            reservations: Mutex::default(),
            traffic: Arc::new(TrafficStore::new(Arc::new(EventClock::new()), None)),
            listener: Arc::new(tokio::sync::Mutex::new(None)),
            tls_dir_override: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn with_tls_dir(tls_dir: std::path::PathBuf) -> Self {
        let mut mgr = Self::new();
        mgr.tls_dir_override = Some(tls_dir);
        mgr
    }

    pub fn with_observation(mut self, observation: Arc<ObservationStore>) -> Self {
        let clock = observation.clock();
        self.traffic = Arc::new(TrafficStore::new(clock, Some(observation)));
        self
    }

    pub fn traffic_store(&self) -> Arc<TrafficStore> {
        Arc::clone(&self.traffic)
    }

    pub fn register_pane_secrets(&self, pane_id: &str, sensitive: SensitiveValues) {
        self.traffic.register_pane_secrets(pane_id, sensitive);
    }

    pub fn query_traffic(
        &self,
        req: &TrafficQueryRequest,
        scope: Option<&TrafficRunScope>,
        archived_records: Option<&[TrafficRecord]>,
        min_seq_from_mark: Option<u64>,
    ) -> RuntreeResult<TrafficQueryResponse> {
        self.traffic
            .query_with_scope(req, scope, archived_records, min_seq_from_mark)
    }

    pub fn summarize_traffic(
        &self,
        scope: &TrafficRunScope,
        allowed_services: &BTreeSet<String>,
        after_cursor: Option<u64>,
    ) -> ProxySummary {
        self.traffic
            .summarize_scope(scope, allowed_services, after_cursor)
    }

    pub fn records_for_run(
        &self,
        scope: &TrafficRunScope,
        allowed_services: &BTreeSet<String>,
        include_probes: bool,
    ) -> Vec<TrafficRecord> {
        self.traffic
            .records_for_scope(scope, allowed_services, include_probes)
    }

    pub fn clear_traffic(&self) {
        self.traffic.clear_all();
    }

    pub fn subscribe_traffic(&self) -> broadcast::Receiver<TrafficRecord> {
        self.traffic.subscribe()
    }

    pub fn latest_activity_by_deployment(&self) -> BTreeMap<String, Instant> {
        self.traffic.latest_activity_by_deployment()
    }

    pub fn latest_activity_for_scope(
        &self,
        scope: &TrafficRunScope,
        allowed_services: &BTreeSet<String>,
    ) -> Option<Instant> {
        self.traffic
            .latest_activity_for_scope(scope, allowed_services)
    }

    pub fn list_routes(&self) -> Vec<RouteInfo> {
        let guard = self.routes.read().unwrap_or_else(|e| e.into_inner());
        let mut list: Vec<RouteInfo> = guard
            .by_host
            .values()
            .flat_map(|v| v.iter().cloned())
            .collect();
        list.sort_by(|a, b| {
            a.hostname
                .cmp(&b.hostname)
                .then_with(|| a.path_prefix.cmp(&b.path_prefix))
        });
        list
    }

    fn active_ports(&self) -> HashSet<u16> {
        let mut ports: HashSet<u16> = {
            let guard = self.routes.read().unwrap_or_else(|e| e.into_inner());
            guard
                .by_host
                .values()
                .flat_map(|v| v.iter().map(|r| r.target_port))
                .collect()
        };
        {
            let dp = self.direct_ports.read().unwrap_or_else(|e| e.into_inner());
            ports.extend(dp.values().flat_map(|v| v.iter().copied()));
        }
        ports
    }

    // Keep leases through registration: the PTY can exist before its child
    // listens. A port may also have several proxy paths sharing the same owner.
    pub(crate) fn reconcile_port_leases(&self) -> HashSet<u16> {
        let mut reservations = self.reservations.lock().unwrap_or_else(|e| e.into_inner());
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
        let mut reservations = self.reservations.lock().unwrap_or_else(|e| e.into_inner());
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
            let mut dp = self.direct_ports.write().unwrap_or_else(|e| e.into_inner());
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
            let mut guard = self.routes.write().unwrap_or_else(|e| e.into_inner());
            let bucket = guard.by_host.entry(key).or_default();
            bucket.retain(|existing| existing.path_prefix != route.path_prefix);
            bucket.push(route);
            guard.rebuild_public_index();
        }
        self.reconcile_port_leases();
    }

    pub fn set_default_route(&self, target: Option<DefaultRouteOverride>) -> Option<String> {
        let mut guard = self
            .default_route_override
            .write()
            .unwrap_or_else(|e| e.into_inner());
        *guard = target;
        guard.as_ref().map(|ov| ov.run_id.clone())
    }

    pub fn default_route_run_id(&self) -> Option<String> {
        self.default_route_override
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|ov| ov.run_id.clone())
    }

    pub fn clear_default_route_if_run(&self, run_id: &str) -> bool {
        let mut guard = self
            .default_route_override
            .write()
            .unwrap_or_else(|e| e.into_inner());
        if guard.as_ref().is_some_and(|ov| ov.run_id == run_id) {
            *guard = None;
            true
        } else {
            false
        }
    }

    fn prune_stale_default_route(&self) {
        let mut ov_guard = self
            .default_route_override
            .write()
            .unwrap_or_else(|e| e.into_inner());
        let Some(ov) = ov_guard.as_ref() else {
            return;
        };
        let routes_guard = self.routes.read().unwrap_or_else(|e| e.into_inner());
        let has_matching_route = routes_guard
            .by_host
            .values()
            .flat_map(|b| b.iter())
            .any(|r| ov.matches(r));
        if !has_matching_route {
            *ov_guard = None;
        }
    }

    pub fn remove_route_by_pane(&self, pane_id: &str) {
        {
            let mut guard = self.routes.write().unwrap_or_else(|e| e.into_inner());
            for bucket in guard.by_host.values_mut() {
                bucket.retain(|r| r.pane_id.as_deref() != Some(pane_id));
            }
            guard.by_host.retain(|_, bucket| !bucket.is_empty());
            guard.rebuild_public_index();
        }
        {
            let mut dp = self.direct_ports.write().unwrap_or_else(|e| e.into_inner());
            dp.remove(pane_id);
        }
        self.traffic.remove_pane_secrets(pane_id);
        self.prune_stale_default_route();
        self.reconcile_port_leases();
    }

    pub fn remove_route_by_service(
        &self,
        repo_root: &str,
        worktree_slug: &str,
        env_name: &str,
        service_id: &str,
    ) {
        let mut removed_panes = Vec::new();
        {
            let mut guard = self.routes.write().unwrap_or_else(|e| e.into_inner());
            for bucket in guard.by_host.values_mut() {
                bucket.retain(|r| {
                    let drop_route = r.repo_root == repo_root
                        && r.worktree_slug == worktree_slug
                        && r.env_name == env_name
                        && r.service_id == service_id;
                    if drop_route && let Some(ref pid) = r.pane_id {
                        removed_panes.push(pid.clone());
                    }
                    !drop_route
                });
            }
            guard.by_host.retain(|_, bucket| !bucket.is_empty());
            guard.rebuild_public_index();
        }
        for pid in removed_panes {
            self.traffic.remove_pane_secrets(&pid);
        }
        self.prune_stale_default_route();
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
            let has_routes = !self
                .routes
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .is_empty();
            if check_listener(&active.settings, req, has_routes)? {
                return Ok((true, req.https, req.port));
            }
            // Restart listener cleanly if mode/bind/port changed; await accept loops so the
            // old TcpListener drops before rebinding the same port.
            if let Some(mut old) = guard.take() {
                if let Some(tx) = old.shutdown_tx.take() {
                    let _ = tx.send(true);
                }
                for handle in old.accept_tasks {
                    let _ = handle.await;
                }
            }
        }

        let bind_addr = format!("{bind_host}:{}", req.port);
        let tcp_listener = TcpListener::bind(&bind_addr).await.map_err(|e| {
            let hint = if req.port < 1024 {
                format!(
                    "Binding privileged port {} failed ({e}). Set `routing.port: 1443` or run with port-binding privileges.",
                    req.port
                )
            } else {
                format!(
                    "Port {} is already in use ({e}). Set a different `routing.port` or stop the process using port {}.",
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
            let cert_path = req.cert_path.clone();
            let key_path = req.key_path.clone();
            let tls_dir_override = self.tls_dir_override.clone();
            let allowed_tld = tld.clone();
            let routes_for_sni = Arc::clone(&self.routes);
            let sni_allowlist: crate::tls::SniHostAllowlistFn = Arc::new(move |host: &str| {
                let guard = routes_for_sni.read().unwrap_or_else(|e| e.into_inner());
                guard.by_host.contains_key(host) || guard.by_public_host.contains_key(host)
            });
            let cfg = tokio::task::spawn_blocking(move || {
                build_tls_server_config_in(
                    cert_path.as_deref(),
                    key_path.as_deref(),
                    tls_dir_override.as_deref(),
                    &allowed_tld,
                    Some(sni_allowlist),
                )
            })
            .await
            .map_err(|e| {
                RuntreeError::new(
                    "TLS_CONFIG_ERROR",
                    format!("TLS configuration task failed: {e}"),
                    ExitCode::GeneralError,
                )
            })??;
            Some(TlsAcceptor::from(cfg))
        } else {
            None
        };

        let routes = Arc::clone(&self.routes);
        let default_route_override = Arc::clone(&self.default_route_override);
        let traffic = Arc::clone(&self.traffic);
        let tld_arc = Arc::new(tld.clone());
        let bind_host_arc = Arc::new(bind_host.clone());
        let is_https = req.https;
        let bound_port = tcp_listener
            .local_addr()
            .map(|a| a.port())
            .unwrap_or(req.port);
        let bind_is_loopback = bind_host
            .parse::<std::net::IpAddr>()
            .map(|ip| ip.is_loopback())
            .unwrap_or(bind_host == "localhost");
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let conn_limit = Arc::new(Semaphore::new(MAX_CONCURRENT_PROXY_CONNS));

        let primary_ctx = ProxyContext {
            routes: Arc::clone(&routes),
            default_route_override: Arc::clone(&default_route_override),
            traffic: Arc::clone(&traffic),
            tld: Arc::clone(&tld_arc),
            bind_host: Arc::clone(&bind_host_arc),
            is_https,
            bind_is_loopback,
            conn_limit: Arc::clone(&conn_limit),
        };
        let mut accept_tasks = vec![spawn_proxy_accept_loop(
            tcp_listener,
            primary_ctx.clone(),
            tls_acceptor.clone(),
            shutdown_rx.clone(),
        )];

        // Dual-stack loopback: when binding default IPv4 `127.0.0.1`, also bind best-effort `[::1]`
        // on the same port so clients resolving `*.localhost` to `::1` first (Linux `systemd-resolved`,
        // macOS Safari, Node `undici`, `curl`) connect immediately without ECONNREFUSED or Happy Eyeballs stalls.
        if bind_host == "127.0.0.1" {
            let v6_addr = format!("[::1]:{bound_port}");
            if let Ok(v6_listener) = TcpListener::bind(&v6_addr).await {
                let mut v6_ctx = primary_ctx;
                v6_ctx.bind_is_loopback = true;
                accept_tasks.push(spawn_proxy_accept_loop(
                    v6_listener,
                    v6_ctx,
                    tls_acceptor.clone(),
                    shutdown_rx,
                ));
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
            accept_tasks,
            #[cfg(test)]
            conn_limit,
        });

        Ok((true, is_https, bound_port))
    }

    #[cfg(test)]
    pub(crate) async fn available_conn_permits(&self) -> Option<usize> {
        self.listener
            .lock()
            .await
            .as_ref()
            .map(|a| a.conn_limit.available_permits())
    }

    pub async fn shutdown(&self) {
        self.set_default_route(None);
        let mut guard = self.listener.lock().await;
        if let Some(mut active) = guard.take() {
            if let Some(tx) = active.shutdown_tx.take() {
                let _ = tx.send(true);
            }
            for handle in active.accept_tasks {
                let _ = handle.await;
            }
        }
    }
}

fn spawn_proxy_accept_loop(
    tcp_listener: TcpListener,
    ctx: ProxyContext,
    tls_acceptor: Option<TlsAcceptor>,
    mut shutdown_rx: watch::Receiver<bool>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            tokio::select! {
                biased;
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
                    let Ok(permit) = Arc::clone(&ctx.conn_limit).try_acquire_owned() else {
                        drop(stream);
                        continue;
                    };
                    let _ = stream.set_nodelay(true);
                    let mut conn_ctx = ctx.clone();
                    let acceptor = tls_acceptor.clone();
                    let mut conn_shutdown_rx = shutdown_rx.clone();
                    tokio::spawn(async move {
                        let conn_permit = Arc::new(Mutex::new(Some(permit)));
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
                            conn_ctx.is_https = true;
                            let io = TokioIo::new(tls_stream);
                            let req_shutdown = conn_shutdown_rx.clone();
                            let svc_permit = Arc::clone(&conn_permit);
                            let svc = service_fn(move |req| {
                                handle_proxy_request(
                                    req,
                                    conn_ctx.clone(),
                                    remote_addr,
                                    Arc::clone(&svc_permit),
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
                            let svc_permit = Arc::clone(&conn_permit);
                            let svc = service_fn(move |req| {
                                handle_proxy_request(
                                    req,
                                    conn_ctx.clone(),
                                    remote_addr,
                                    Arc::clone(&svc_permit),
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
    })
}

impl Default for ProxyManager {
    fn default() -> Self {
        Self::new()
    }
}

fn normalize_host_authority(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.contains('@')
        || trimmed
            .bytes()
            .any(|b| b.is_ascii_control() || b.is_ascii_whitespace())
    {
        return None;
    }
    let host = if let Some(rest) = trimmed.strip_prefix('[') {
        let (bracketed, after) = rest.split_once(']')?;
        if let Some(port_str) = after.strip_prefix(':') {
            if port_str.is_empty() || port_str.parse::<u16>().is_err() {
                return None;
            }
        } else if !after.is_empty() {
            return None;
        }
        bracketed.parse::<std::net::Ipv6Addr>().ok()?;
        bracketed
    } else if trimmed.parse::<std::net::Ipv6Addr>().is_ok() {
        trimmed
    } else if let Some((h, port_str)) = trimmed.split_once(':') {
        if port_str.is_empty() || port_str.parse::<u16>().is_err() {
            return None;
        }
        h
    } else {
        trimmed
    };
    let clean = host.trim().to_ascii_lowercase();
    if clean.is_empty() || clean.contains('/') || clean.contains('\\') {
        None
    } else {
        Some(clean)
    }
}

fn extract_request_host(req: &Request<Incoming>) -> Option<String> {
    let mut host_headers = req.headers().get_all(HOST).iter();
    let first_header = host_headers.next();
    // Reject duplicate Host headers (RFC 9112 §3.2) to prevent request smuggling.
    if host_headers.next().is_some() {
        return None;
    }
    let header_host = match first_header {
        Some(val) => Some(normalize_host_authority(val.to_str().ok()?)?),
        None => None,
    };
    let uri_host = match req.uri().authority() {
        Some(auth) => Some(normalize_host_authority(auth.as_str())?),
        None => None,
    };
    match (header_host, uri_host) {
        (Some(h), Some(u)) if h != u => None,
        (Some(h), _) => Some(h),
        (None, Some(u)) => Some(u),
        (None, None) => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ForwardedHostHeader {
    Absent,
    Malformed(String),
    Valid { normalized: String, raw: String },
}

fn extract_forwarded_host(req: &Request<Incoming>) -> ForwardedHostHeader {
    let Some(val) = req.headers().get("x-forwarded-host") else {
        return ForwardedHostHeader::Absent;
    };
    let Ok(raw) = val.to_str() else {
        return ForwardedHostHeader::Malformed("<non-utf8>".to_string());
    };
    let first = raw.split(',').next().unwrap_or("").trim();
    let Some(normalized) = normalize_host_authority(first) else {
        return ForwardedHostHeader::Malformed(raw.trim().to_string());
    };
    let safe_raw = if !first.contains('@') && first.parse::<http::uri::Authority>().is_ok() {
        first.to_string()
    } else {
        normalized.clone()
    };
    ForwardedHostHeader::Valid {
        normalized,
        raw: safe_raw,
    }
}

fn is_local_proxy_host(host: &str, bind_host: &str) -> bool {
    if host == "localhost"
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
    {
        return true;
    }
    normalize_host_authority(bind_host).is_some_and(|bound| bound == host)
}

fn resolve_forwarded_proto(
    raw_header: Option<&str>,
    is_https: bool,
    trust_forwarded_proto: bool,
    route_url: &str,
) -> &'static str {
    // Never allow a client header to downgrade an actual TLS connection to `http`.
    if is_https {
        return "https";
    }
    if trust_forwarded_proto && let Some(first) = raw_header.and_then(|h| h.split(',').next()) {
        let token = first.trim();
        if token.eq_ignore_ascii_case("https") {
            return "https";
        }
        if token.eq_ignore_ascii_case("http") {
            return "http";
        }
    }
    if trust_forwarded_proto && route_url.starts_with("https://") {
        "https"
    } else {
        "http"
    }
}

fn cookie_domain_matches_host(domain: &str, host: &str) -> bool {
    let dom = domain.trim().trim_start_matches('.').to_ascii_lowercase();
    let h = host.trim().to_ascii_lowercase();
    if dom.is_empty() || h.is_empty() {
        return false;
    }
    h == dom || h.ends_with(&format!(".{dom}"))
}

fn collect_connection_nominated_headers(
    headers: &http::HeaderMap,
) -> std::collections::HashSet<String> {
    let mut nominated = std::collections::HashSet::new();
    for val in headers.get_all(CONNECTION) {
        if let Ok(raw) = val.to_str() {
            for token in raw.split(',') {
                let t = token.trim().to_ascii_lowercase();
                if !t.is_empty() {
                    nominated.insert(t);
                }
            }
        }
    }
    nominated
}

fn strip_response_hop_by_hop(headers: &mut http::HeaderMap) {
    let nominated = collect_connection_nominated_headers(headers);
    for name in nominated {
        if let Ok(hdr) = HeaderName::from_bytes(name.as_bytes()) {
            headers.remove(hdr);
        }
    }
    for name in [
        "connection",
        "keep-alive",
        "proxy-authenticate",
        "proxy-authorization",
        "te",
        "trailers",
        "transfer-encoding",
        "upgrade",
    ] {
        headers.remove(name);
    }
}

/// Returns `true` strictly for valid HTTP/1.1 `GET` WebSocket upgrades with an exact
/// `Connection: upgrade` token and no request body (`Content-Length` > 0 or `Transfer-Encoding`).
fn is_upgrade_request(req: &Request<Incoming>) -> bool {
    if req.version() != http::Version::HTTP_11 || req.method() != http::Method::GET {
        return false;
    }
    if req.headers().contains_key(http::header::TRANSFER_ENCODING) {
        return false;
    }
    if let Some(cl) = req.headers().get(http::header::CONTENT_LENGTH)
        && cl.to_str().ok().and_then(|s| s.trim().parse::<u64>().ok()) != Some(0)
    {
        return false;
    }
    let has_websocket_upgrade = req.headers().get_all(UPGRADE).iter().any(|v| {
        v.to_str().ok().is_some_and(|s| {
            s.split(',')
                .any(|tok| tok.trim().eq_ignore_ascii_case("websocket"))
        })
    });
    if !has_websocket_upgrade {
        return false;
    }
    req.headers().get_all(CONNECTION).iter().any(|v| {
        v.to_str().ok().is_some_and(|s| {
            s.split(',')
                .any(|tok| tok.trim().eq_ignore_ascii_case("upgrade"))
        })
    })
}

/// Rewrites an upstream `Set-Cookie` header value so browser cookies are shared across all
/// proxy-mode worktrees of the same project (`Domain=<project>.<tld>`):
/// - Preserves `__Host-` prefixed cookies untouched (RFC 6265bis forbids `Domain=` on `__Host-`).
/// - Replaces matching `Domain=` attributes (deduplicating repeated `Domain=`) when they target
///   `<shared_domain>` or a subdomain thereof.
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
    if cookie_name
        .get(..7)
        .is_some_and(|p| p.eq_ignore_ascii_case("__host-"))
    {
        return raw.to_string();
    }

    let suffix = format!(".{target}");
    let mut found_domain = false;
    let mut rebuilt: Vec<String> = Vec::with_capacity(parts.len() + 1);
    rebuilt.push((*first).to_string());

    for attr in &parts[1..] {
        let trimmed = attr.trim();
        if let Some((k, v)) = trimmed.split_once('=')
            && k.trim().eq_ignore_ascii_case("domain")
        {
            let dom_val = v.trim().trim_start_matches('.').to_ascii_lowercase();
            if dom_val == target || dom_val.ends_with(&suffix) {
                if !found_domain {
                    rebuilt.push(format!(" Domain={target}"));
                    found_domain = true;
                }
            } else {
                // Explicit external domain — leave the entire header untouched
                return raw.to_string();
            }
            continue;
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

struct MatchedRoute {
    route: Box<RouteInfo>,
    via_fallback: bool,
    matched_via_public: bool,
    forwarded_host_override: Option<String>,
}

enum RouteLookup {
    Matched(MatchedRoute),
    AmbiguousFallback,
    RejectedDnsRebinding,
    RejectedForwardedHost(String),
    NotFound,
}

fn route_external_url_host(route: &RouteInfo, tld: &str) -> Option<String> {
    let parsed = url::Url::parse(&route.url).ok()?;
    let h = parsed.host_str()?.to_ascii_lowercase();
    let tld_suffix = format!(".{tld}");
    if h == "localhost"
        || h == tld
        || h.ends_with(&tld_suffix)
        || h.parse::<std::net::IpAddr>().is_ok()
    {
        return None;
    }
    Some(h)
}

fn has_active_public_routes(table: &RouteTable, tld: &str) -> bool {
    if !table.by_public_host.is_empty() {
        return true;
    }
    table
        .by_host
        .values()
        .flat_map(|b| b.iter())
        .any(|r| route_external_url_host(r, tld).is_some())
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

fn match_default_override(
    by_host: &HashMap<String, Vec<RouteInfo>>,
    ov: &DefaultRouteOverride,
    req_path: &str,
) -> Option<Option<RouteInfo>> {
    let override_routes: Vec<&RouteInfo> = by_host
        .values()
        .flat_map(|b| b.iter())
        .filter(|r| ov.matches(r))
        .collect();
    if override_routes.is_empty() {
        return None;
    }
    // Deterministically pick one primary route per path prefix (preferring default-fallback
    // and shorter/lexicographically smaller hostnames) so linked-worktree runs mixing a
    // run-scoped `/` service with a shared `/api` service keep all path mounts reachable.
    let mut by_prefix: BTreeMap<Option<&str>, &RouteInfo> = BTreeMap::new();
    for route in override_routes {
        let prefix_key = route.path_prefix.as_deref();
        let replace = match by_prefix.get(&prefix_key) {
            None => true,
            Some(prev) => {
                (
                    !route.is_default_fallback,
                    route.hostname.len(),
                    route.hostname.as_str(),
                ) < (
                    !prev.is_default_fallback,
                    prev.hostname.len(),
                    prev.hostname.as_str(),
                )
            }
        };
        if replace {
            by_prefix.insert(prefix_key, route);
        }
    }
    Some(match_bucket(by_prefix.into_values(), req_path))
}

enum ForwardedHostInput<'a> {
    Absent,
    Malformed(&'a str),
    Valid(&'a str, &'a str),
}

struct RouteMatchInput<'a> {
    host: &'a str,
    forwarded_host: ForwardedHostInput<'a>,
    req_path: &'a str,
    tld: &'a str,
    bind_host: &'a str,
    bind_is_loopback: bool,
}

/// Resolves the target route for an incoming proxy request.
/// 1. Exact local `*.<tld>` host matches take priority.
/// 2. Exact registered `public_hostname` matches (`*.<publicDomain>` or `{host}` template) match next.
/// 3. When active public routes exist and either the proxy is bound to a non-loopback address
///    (e.g. `0.0.0.0` behind an ingress gateway) or `Host` is a local proxy address, an allowlisted
///    `X-Forwarded-Host` is matched strictly against active `public_hostname`s (or active external
///    `publicUrl` fallback hosts); malformed or unmatched `X-Forwarded-Host` values fail closed.
/// 4. Requests arriving via an external hostname, bare localhost or an IP can use an unambiguous
///    fallback route. Unrecognized external `Host` headers on loopback listeners are rejected with
///    `403 Forbidden` to prevent browser DNS-rebinding attacks.
fn match_route(
    table: &RouteTable,
    default_route_override: Option<&DefaultRouteOverride>,
    input: &RouteMatchInput<'_>,
) -> RouteLookup {
    if let Some(bucket) = table.by_host.get(input.host) {
        return match match_bucket(bucket.iter(), input.req_path) {
            Some(r) => RouteLookup::Matched(MatchedRoute {
                route: Box::new(r),
                via_fallback: false,
                matched_via_public: false,
                forwarded_host_override: None,
            }),
            None => RouteLookup::NotFound,
        };
    }

    if let Some(bucket) = table.by_public_host.get(input.host) {
        return match match_bucket(bucket.iter(), input.req_path) {
            Some(r) => RouteLookup::Matched(MatchedRoute {
                route: Box::new(r),
                via_fallback: false,
                matched_via_public: true,
                forwarded_host_override: None,
            }),
            None => RouteLookup::NotFound,
        };
    }

    if (!input.bind_is_loopback || is_local_proxy_host(input.host, input.bind_host))
        && has_active_public_routes(table, input.tld)
    {
        match input.forwarded_host {
            ForwardedHostInput::Absent => {}
            ForwardedHostInput::Malformed(raw) => {
                return if input.bind_is_loopback {
                    RouteLookup::RejectedForwardedHost(if raw.is_empty() {
                        "<empty>".to_string()
                    } else {
                        raw.to_string()
                    })
                } else {
                    RouteLookup::NotFound
                };
            }
            ForwardedHostInput::Valid(xfh, raw_xfh) => {
                if let Some(bucket) = table.by_public_host.get(xfh) {
                    return match match_bucket(bucket.iter(), input.req_path) {
                        Some(r) => RouteLookup::Matched(MatchedRoute {
                            route: Box::new(r),
                            via_fallback: false,
                            matched_via_public: true,
                            forwarded_host_override: Some(raw_xfh.to_string()),
                        }),
                        None => RouteLookup::NotFound,
                    };
                }

                let matching_external_fallback: Vec<&RouteInfo> = table
                    .by_host
                    .values()
                    .flat_map(|b| b.iter())
                    .filter(|r| {
                        r.is_default_fallback
                            && route_external_url_host(r, input.tld).as_deref() == Some(xfh)
                    })
                    .collect();
                if let Some(first) = matching_external_fallback.first() {
                    if let Some(ov) = default_route_override
                        && let Some(ov_match) =
                            match_default_override(&table.by_host, ov, input.req_path)
                    {
                        return match ov_match {
                            Some(r) => RouteLookup::Matched(MatchedRoute {
                                route: Box::new(r),
                                via_fallback: true,
                                matched_via_public: true,
                                forwarded_host_override: Some(raw_xfh.to_string()),
                            }),
                            None => RouteLookup::NotFound,
                        };
                    }
                    if matching_external_fallback.iter().any(|r| {
                        r.repo_root != first.repo_root
                            || r.env_name != first.env_name
                            || !r.hostname.eq_ignore_ascii_case(&first.hostname)
                    }) {
                        return RouteLookup::AmbiguousFallback;
                    }
                    return match match_bucket(
                        matching_external_fallback.into_iter(),
                        input.req_path,
                    ) {
                        Some(r) => RouteLookup::Matched(MatchedRoute {
                            route: Box::new(r),
                            via_fallback: true,
                            matched_via_public: true,
                            forwarded_host_override: Some(raw_xfh.to_string()),
                        }),
                        None => RouteLookup::NotFound,
                    };
                }

                return if input.bind_is_loopback {
                    RouteLookup::RejectedForwardedHost(xfh.to_string())
                } else {
                    RouteLookup::NotFound
                };
            }
        }
    }

    // Never silently fall back for unknown `*.<tld>` worktree hostnames (e.g. `stopped.localhost`)
    let tld_suffix = format!(".{}", input.tld);
    if input.host.ends_with(&tld_suffix) {
        return RouteLookup::NotFound;
    }

    if input.bind_is_loopback
        && !is_allowed_loopback_fallback_host(&table.by_host, input.host, input.tld)
    {
        return RouteLookup::RejectedDnsRebinding;
    }

    // Explicit dynamic default-route override (`runtree daemon default-route --id <run-id>`).
    if let Some(ov) = default_route_override
        && let Some(ov_match) = match_default_override(&table.by_host, ov, input.req_path)
    {
        return match ov_match {
            Some(r) => RouteLookup::Matched(MatchedRoute {
                route: Box::new(r),
                via_fallback: true,
                matched_via_public: false,
                forwarded_host_override: None,
            }),
            None => RouteLookup::NotFound,
        };
    }

    // External/cloud/tunnel/IP fallback -> prefer routes marked `is_default_fallback`
    let fallback_routes: Vec<&RouteInfo> = table
        .by_host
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
        return match match_bucket(fallback_routes.into_iter(), input.req_path) {
            Some(r) => RouteLookup::Matched(MatchedRoute {
                route: Box::new(r),
                via_fallback: true,
                matched_via_public: false,
                forwarded_host_override: None,
            }),
            None => RouteLookup::NotFound,
        };
    }

    // If only a single hostname bucket is active, serve it as fallback too
    if table.by_host.len() == 1
        && let Some(only_bucket) = table.by_host.values().next()
    {
        return match match_bucket(only_bucket.iter(), input.req_path) {
            Some(r) => RouteLookup::Matched(MatchedRoute {
                route: Box::new(r),
                via_fallback: true,
                matched_via_public: false,
                forwarded_host_override: None,
            }),
            None => RouteLookup::NotFound,
        };
    }

    RouteLookup::NotFound
}

fn random_hex(bytes_len: usize) -> String {
    let rng = SystemRandom::new();
    let mut buf = vec![0u8; bytes_len];
    if rng.fill(&mut buf).is_err() {
        // Extremely unlikely fallback using wall-clock timestamp entropy
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
            .to_le_bytes();
        for (i, b) in buf.iter_mut().enumerate() {
            *b = nanos[i % nanos.len()] ^ (i as u8).wrapping_mul(31).wrapping_add(17);
        }
    }
    if buf.iter().all(|&b| b == 0) {
        buf[0] = 1;
    }
    let mut hex = String::with_capacity(bytes_len * 2);
    for b in buf {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

fn mint_request_id() -> String {
    format!("rt_{}", random_hex(8))
}

fn mint_traceparent() -> (String, String) {
    let trace_id = random_hex(16);
    let span_id = random_hex(8);
    (format!("00-{trace_id}-{span_id}-01"), trace_id)
}

fn parse_valid_request_id(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 128 {
        return None;
    }
    if trimmed
        .bytes()
        .all(|b| (0x21..=0x7e).contains(&b) && b != b',' && b != b';')
    {
        Some(trimmed.to_string())
    } else {
        None
    }
}

fn is_lower_hex(s: &str) -> bool {
    s.bytes()
        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Validates W3C Trace Context `traceparent` (`version-trace_id-parent_id-flags`), returning
/// `(normalized_traceparent, trace_id)` when valid.
fn parse_valid_traceparent(raw: &str) -> Option<(String, String)> {
    let trimmed = raw.trim().to_ascii_lowercase();
    let mut parts = trimmed.split('-');
    let version = parts.next()?;
    let trace_id = parts.next()?;
    let parent_id = parts.next()?;
    let flags = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    if version.len() != 2
        || version == "ff"
        || !is_lower_hex(version)
        || trace_id.len() != 32
        || !is_lower_hex(trace_id)
        || trace_id.bytes().all(|b| b == b'0')
        || parent_id.len() != 16
        || !is_lower_hex(parent_id)
        || parent_id.bytes().all(|b| b == b'0')
        || flags.len() != 2
        || !is_lower_hex(flags)
    {
        return None;
    }
    let tid = trace_id.to_string();
    Some((trimmed, tid))
}

fn parse_probe_source(headers: &http::HeaderMap) -> TrafficSource {
    match headers
        .get(PROBE_HEADER)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_ascii_lowercase())
        .as_deref()
    {
        Some("ready") => TrafficSource::Ready,
        Some("health") => TrafficSource::Health,
        Some("verify") => TrafficSource::Verify,
        _ => TrafficSource::Traffic,
    }
}

/// Appends `X-Request-Id` and W3C `Server-Timing: trace;desc="<traceparent>", runtree;dur=<ms>`
/// onto a proxy response without clobbering upstream headers or breaking CORS credential safety.
pub(crate) fn decorate_proxy_response(
    headers: &mut http::HeaderMap,
    request_id: &str,
    traceparent: &str,
    ttfb_ms: u64,
) {
    let has_valid_req_id = headers
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .and_then(parse_valid_request_id)
        .is_some();
    if !has_valid_req_id && let Ok(hv) = HeaderValue::from_str(request_id) {
        headers.insert(HeaderName::from_static("x-request-id"), hv);
    }

    let timing_entry = format!("trace;desc=\"{traceparent}\", runtree;dur={ttfb_ms}");
    if let Ok(hv) = HeaderValue::from_str(&timing_entry) {
        headers.append(HeaderName::from_static("server-timing"), hv);
    }

    // CORS safety: never fabricate Access-Control-Allow-Origin, and never emit `*`
    // (especially unsafe when Access-Control-Allow-Credentials: true, where `*` in ACEH
    // is treated as a literal header name rather than a wildcard under Fetch).
    if headers.contains_key("access-control-allow-origin") {
        let allows_credentials = headers
            .get("access-control-allow-credentials")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("true"));
        let existing_vals: Vec<String> = headers
            .get_all("access-control-expose-headers")
            .iter()
            .filter_map(|v| v.to_str().ok().map(str::to_string))
            .collect();
        let has_wildcard = !allows_credentials
            && existing_vals
                .iter()
                .flat_map(|s| s.split(','))
                .any(|tok| tok.trim() == "*");
        if !has_wildcard {
            let mut exposed: Vec<String> = existing_vals
                .iter()
                .flat_map(|s| s.split(','))
                .map(|tok| tok.trim().to_string())
                .filter(|tok| !tok.is_empty())
                .collect();
            for want in ["X-Request-Id", "Server-Timing"] {
                if !exposed.iter().any(|e| e.eq_ignore_ascii_case(want)) {
                    exposed.push(want.to_string());
                }
            }
            if let Ok(hv) = HeaderValue::from_str(&exposed.join(", ")) {
                headers.insert(HeaderName::from_static("access-control-expose-headers"), hv);
            }
        }
    }
}

async fn handle_proxy_request(
    mut req: Request<Incoming>,
    ctx: ProxyContext,
    remote_addr: SocketAddr,
    conn_permit: Arc<Mutex<Option<OwnedSemaphorePermit>>>,
    mut shutdown_rx: watch::Receiver<bool>,
) -> Result<Response<ProxyBody>, std::convert::Infallible> {
    let ProxyContext {
        routes,
        default_route_override,
        traffic,
        tld,
        bind_host,
        is_https,
        bind_is_loopback,
        conn_limit,
    } = ctx;
    let req_started = Instant::now();
    let method_str = req.method().as_str().to_string();
    let raw_pq = req
        .uri()
        .path_and_query()
        .map(|pq| pq.as_str().to_string())
        .unwrap_or_else(|| "/".to_string());
    let source = parse_probe_source(req.headers());
    let request_id = req
        .headers()
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .and_then(parse_valid_request_id)
        .unwrap_or_else(mint_request_id);
    let (traceparent, trace_id, minted_traceparent) = match req
        .headers()
        .get("traceparent")
        .and_then(|v| v.to_str().ok())
        .and_then(parse_valid_traceparent)
    {
        Some((tp, tid)) => (tp, tid, false),
        None => {
            let (tp, tid) = mint_traceparent();
            (tp, tid, true)
        }
    };

    let finish_error = |status: StatusCode,
                        body: String,
                        host: String,
                        route: Option<&RouteInfo>,
                        upstream_err: Option<String>,
                        extra_secrets: Option<&SensitiveValues>| {
        let ttfb_ms = req_started.elapsed().as_millis() as u64;
        traffic.record_with_secrets(
            request_id.clone(),
            trace_id.clone(),
            source,
            method_str.clone(),
            host,
            &raw_pq,
            status.as_u16(),
            ttfb_ms,
            route,
            upstream_err,
            extra_secrets,
        );
        let mut resp = Response::builder()
            .status(status)
            .header("content-type", "text/plain; charset=utf-8")
            .body(full_body(body.clone()))
            .unwrap_or_else(|_| {
                let mut fallback = Response::new(full_body(body));
                *fallback.status_mut() = status;
                fallback
            });
        decorate_proxy_response(resp.headers_mut(), &request_id, &traceparent, ttfb_ms);
        Ok(resp)
    };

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
             Configuration options:\n\
             1. Mount backend paths on the same hostname using `route: {{ paths: [\"/api\", \"/ws\"] }}` so runtree routes them directly.\n\
             2. Or point your dev proxy target env var at `{{{{ services.<backend>.internalUrl }}}}` (direct `http://127.0.0.1:<port>`).\n\
             3. If forwarding through a runtree hostname, send the destination Host header for HTTP and WebSocket traffic.\n"
        );
        return finish_error(
            StatusCode::LOOP_DETECTED,
            body,
            host_label,
            None,
            Some("loop detected".into()),
            None,
        );
    }

    // 2. Hostname + longest-prefix path route lookup (with cloud/external host fallback)
    let Some(host) = extract_request_host(&req) else {
        return finish_error(
            StatusCode::BAD_REQUEST,
            "Missing Host header".into(),
            "<missing>".into(),
            None,
            Some("missing Host header".into()),
            None,
        );
    };

    let req_path = req.uri().path().to_string();
    let forwarded_host = extract_forwarded_host(&req);
    let lookup = {
        let ov_guard = default_route_override
            .read()
            .unwrap_or_else(|e| e.into_inner());
        let guard = routes.read().unwrap_or_else(|e| e.into_inner());
        let forwarded_input = match &forwarded_host {
            ForwardedHostHeader::Absent => ForwardedHostInput::Absent,
            ForwardedHostHeader::Malformed(raw) => ForwardedHostInput::Malformed(raw.as_str()),
            ForwardedHostHeader::Valid { normalized, raw } => {
                ForwardedHostInput::Valid(normalized.as_str(), raw.as_str())
            }
        };
        let input = RouteMatchInput {
            host: &host,
            forwarded_host: forwarded_input,
            req_path: &req_path,
            tld: &tld,
            bind_host: &bind_host,
            bind_is_loopback,
        };
        match_route(&guard, ov_guard.as_ref(), &input)
    };

    let MatchedRoute {
        route,
        via_fallback,
        matched_via_public,
        forwarded_host_override,
    } = match lookup {
        RouteLookup::Matched(matched) => matched,
        RouteLookup::AmbiguousFallback => {
            return finish_error(
                StatusCode::MISDIRECTED_REQUEST,
                "Multiple default routes are active. Use an explicit routed hostname.\n".into(),
                host,
                None,
                Some("ambiguous fallback route".into()),
                None,
            );
        }
        RouteLookup::RejectedDnsRebinding => {
            let body = format!(
                "403 Forbidden — Untrusted Host header `{host}` rejected on loopback listener (DNS-rebinding protection).\n\
                 Use `*.{tld}`, `localhost`, `127.0.0.1`, or configure `routing.publicUrl` / `routing.bind: \"0.0.0.0\"` for external tunnels.\n"
            );
            return finish_error(
                StatusCode::FORBIDDEN,
                body,
                host,
                None,
                Some("untrusted Host header".into()),
                None,
            );
        }
        RouteLookup::RejectedForwardedHost(xfh) => {
            let body = format!(
                "403 Forbidden — Untrusted X-Forwarded-Host `{xfh}` does not match any active runtree public route.\n"
            );
            return finish_error(
                StatusCode::FORBIDDEN,
                body,
                xfh,
                None,
                Some("untrusted X-Forwarded-Host header".into()),
                None,
            );
        }
        RouteLookup::NotFound => {
            let body = if bind_is_loopback && remote_addr.ip().is_loopback() {
                let active_list: Vec<String> = {
                    let guard = routes.read().unwrap_or_else(|e| e.into_inner());
                    let mut items: Vec<String> = guard
                        .by_host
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
                format!(
                    "404 Not Found — No runtree service registered for `{host}{req_path}`.\n\nActive runtree routes:\n{list_text}\n"
                )
            } else {
                "404 Not Found — No runtree service registered for this host.\n".to_string()
            };
            return finish_error(
                StatusCode::NOT_FOUND,
                body,
                host,
                None,
                Some("no registered route".into()),
                None,
            );
        }
    };
    let route = *route;
    let effective_host = forwarded_host_override
        .as_deref()
        .and_then(normalize_host_authority)
        .unwrap_or_else(|| host.clone());
    let candidate_cookie_domain = if matched_via_public {
        route.public_cookie_domain.as_deref()
    } else if via_fallback {
        None
    } else {
        route.cookie_domain.as_deref()
    };
    let effective_cookie_domain =
        candidate_cookie_domain.filter(|dom| cookie_domain_matches_host(dom, &effective_host));

    // Snapshot matched pane + proxy secrets before awaiting upstream so a pane crash/stop
    // mid-request cannot drop its redaction set before `traffic.record` runs.
    let route_secrets = traffic.snapshot_secrets(route.pane_id.as_deref());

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
                    return finish_error(
                        StatusCode::BAD_GATEWAY,
                        body,
                        effective_host,
                        Some(&route),
                        Some(format!("upstream connect refused: {e}")),
                        Some(&route_secrets),
                    );
                }
            } else {
                let body = format!(
                    "502 Bad Gateway — runtree service `{}` ({}) on {} is not accepting connections yet: {e}\n",
                    route.service_id, route.worktree_slug, upstream_addr
                );
                return finish_error(
                    StatusCode::BAD_GATEWAY,
                    body,
                    effective_host,
                    Some(&route),
                    Some(format!("upstream connect error: {e}")),
                    Some(&route_secrets),
                );
            }
        }
        Err(_) => {
            let body = format!(
                "504 Gateway Timeout — timed out connecting to runtree service `{}` ({}) on {}\n",
                route.service_id, route.worktree_slug, upstream_addr
            );
            return finish_error(
                StatusCode::GATEWAY_TIMEOUT,
                body,
                effective_host,
                Some(&route),
                Some("upstream connect timeout".into()),
                Some(&route_secrets),
            );
        }
    };

    let orig_host = req
        .headers()
        .get(HOST)
        .and_then(|h| h.to_str().ok())
        .map(str::to_string)
        .unwrap_or_else(|| host.clone());
    let forwarded_host_header = forwarded_host_override
        .clone()
        .unwrap_or_else(|| orig_host.clone());
    // Only honor incoming `X-Forwarded-Proto` for external/public tunnel traffic (never for
    // direct local loopback fallback requests without an external host).
    let trust_forwarded_proto = matched_via_public
        || (via_fallback
            && (!is_local_proxy_host(&host, &bind_host) || forwarded_host_override.is_some()));
    let forwarded_proto = resolve_forwarded_proto(
        req.headers()
            .get("x-forwarded-proto")
            .and_then(|h| h.to_str().ok()),
        is_https,
        trust_forwarded_proto,
        &route.url,
    );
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
    let connection_nominated = collect_connection_nominated_headers(req.headers());

    // Prepare upstream HTTP/1.1 connection
    let io = TokioIo::new(upstream_stream);
    let (mut sender, conn) = match hyper::client::conn::http1::handshake(io).await {
        Ok(pair) => pair,
        Err(e) => {
            return finish_error(
                StatusCode::BAD_GATEWAY,
                format!("502 Bad Gateway — upstream handshake failed: {e}\n"),
                effective_host,
                Some(&route),
                Some(format!("upstream handshake failed: {e}")),
                Some(&route_secrets),
            );
        }
    };

    tokio::spawn(async move {
        let _ = conn.with_upgrades().await;
    });

    // Rebuild path+query URI for upstream HTTP/1.1 request
    let Ok(upstream_uri) = raw_pq.parse::<http::Uri>() else {
        return finish_error(
            StatusCode::BAD_REQUEST,
            "Invalid request URI".into(),
            effective_host,
            Some(&route),
            Some("invalid request URI".into()),
            Some(&route_secrets),
        );
    };

    let mut out_builder = Request::builder()
        .method(req.method().clone())
        .uri(upstream_uri);
    for (k, v) in req.headers() {
        let lower = k.as_str().to_ascii_lowercase();
        if is_hop_by_hop(&lower) || connection_nominated.contains(&lower) {
            continue;
        }
        if upgrade && matches!(lower.as_str(), "content-length" | "transfer-encoding") {
            continue;
        }
        if matches!(
            lower.as_str(),
            "host"
                | "x-forwarded-host"
                | "x-forwarded-proto"
                | "x-forwarded-for"
                | "x-request-id"
                | "traceparent"
        ) || (minted_traceparent && lower == "tracestate")
            || lower == HOPS_HEADER
            || lower == PROBE_HEADER
        {
            continue;
        }
        out_builder = out_builder.header(k, v);
    }

    // External and wildcard public hosts terminate here; address the upstream by its local authority.
    let upstream_host = if via_fallback || matched_via_public {
        format!("localhost:{}", route.target_port)
    } else {
        orig_host.clone()
    };

    out_builder = out_builder
        .header(HOST, &upstream_host)
        .header("x-forwarded-host", &forwarded_host_header)
        .header("x-forwarded-proto", forwarded_proto)
        .header("x-forwarded-for", &forwarded_for)
        .header("x-request-id", &request_id)
        .header("traceparent", &traceparent)
        .header(
            HeaderName::from_static(HOPS_HEADER),
            HeaderValue::from_str(&(hops + 1).to_string())
                .unwrap_or_else(|_| HeaderValue::from_static("1")),
        );

    if upgrade {
        // Re-inject normalized WebSocket upgrade headers after stripping all hop-by-hop headers.
        out_builder = out_builder
            .header(CONNECTION, "Upgrade")
            .header(UPGRADE, "websocket");
        // Capture client upgrade handle BEFORE sending empty body upstream
        let client_upgrade = hyper::upgrade::on(&mut req);
        let upstream_req = match out_builder.body(full_body(Bytes::new())) {
            Ok(r) => r,
            Err(e) => {
                return finish_error(
                    StatusCode::BAD_GATEWAY,
                    format!("502 Bad Gateway — failed building upgrade request: {e}\n"),
                    effective_host,
                    Some(&route),
                    Some(format!("failed building upgrade request: {e}")),
                    Some(&route_secrets),
                );
            }
        };
        let mut upstream_res = match sender.send_request(upstream_req).await {
            Ok(r) => r,
            Err(e) => {
                return finish_error(
                    StatusCode::BAD_GATEWAY,
                    format!("502 Bad Gateway — upgrade failed: {e}\n"),
                    effective_host,
                    Some(&route),
                    Some(format!("upgrade failed: {e}")),
                    Some(&route_secrets),
                );
            }
        };

        let ttfb_ms = req_started.elapsed().as_millis() as u64;
        let effective_request_id = upstream_res
            .headers()
            .get("x-request-id")
            .and_then(|v| v.to_str().ok())
            .and_then(parse_valid_request_id)
            .unwrap_or_else(|| request_id.clone());

        if upstream_res.status() == StatusCode::SWITCHING_PROTOCOLS {
            let mut client_res = Response::builder().status(StatusCode::SWITCHING_PROTOCOLS);
            for (k, v) in upstream_res.headers() {
                if k == http::header::SET_COOKIE
                    && let (Some(domain), Ok(raw)) = (effective_cookie_domain, v.to_str())
                {
                    let rewritten = rewrite_set_cookie_domain(raw, domain);
                    if let Ok(hv) = HeaderValue::from_str(&rewritten) {
                        client_res = client_res.header(k, hv);
                        continue;
                    }
                }
                client_res = client_res.header(k, v);
            }
            let mut built = match client_res.body(full_body(Bytes::new())) {
                Ok(r) => r,
                Err(e) => {
                    return finish_error(
                        StatusCode::BAD_GATEWAY,
                        format!("502 Bad Gateway — failed building upgrade response: {e}\n"),
                        effective_host,
                        Some(&route),
                        Some(format!("failed building upgrade response: {e}")),
                        Some(&route_secrets),
                    );
                }
            };
            // Transfer the outer connection's semaphore permit into the upgraded tunnel task so
            // active WebSockets stay bounded by `MAX_CONCURRENT_PROXY_CONNS`.
            let Some(ws_permit) = conn_permit
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take()
                .or_else(|| Arc::clone(&conn_limit).try_acquire_owned().ok())
            else {
                return finish_error(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "503 Service Unavailable — proxy connection limit reached\n".to_string(),
                    effective_host,
                    Some(&route),
                    Some("proxy connection limit reached".to_string()),
                    Some(&route_secrets),
                );
            };
            traffic.record_with_secrets(
                effective_request_id.clone(),
                trace_id.clone(),
                source,
                method_str,
                effective_host,
                &raw_pq,
                StatusCode::SWITCHING_PROTOCOLS.as_u16(),
                ttfb_ms,
                Some(&route),
                None,
                Some(&route_secrets),
            );
            let upstream_upgrade = hyper::upgrade::on(&mut upstream_res);
            tokio::spawn(async move {
                let _ws_permit = ws_permit;
                if *shutdown_rx.borrow() {
                    return;
                }
                let upgraded = tokio::select! {
                    res = async { tokio::try_join!(client_upgrade, upstream_upgrade) } => res,
                    _ = shutdown_rx.changed() => return,
                };
                if let Ok((client_io, upstream_io)) = upgraded {
                    let mut c = TokioIo::new(client_io);
                    let mut u = TokioIo::new(upstream_io);
                    tokio::select! {
                        _ = tokio::io::copy_bidirectional(&mut c, &mut u) => {}
                        _ = shutdown_rx.changed() => {}
                    }
                }
            });
            decorate_proxy_response(
                built.headers_mut(),
                &effective_request_id,
                &traceparent,
                ttfb_ms,
            );
            return Ok(built);
        }

        // Upstream declined upgrade; record its response once and stream its normal HTTP response
        traffic.record_with_secrets(
            effective_request_id.clone(),
            trace_id.clone(),
            source,
            method_str,
            effective_host,
            &raw_pq,
            upstream_res.status().as_u16(),
            ttfb_ms,
            Some(&route),
            None,
            Some(&route_secrets),
        );
        let (mut parts, body) = upstream_res.into_parts();
        strip_response_hop_by_hop(&mut parts.headers);
        rewrite_response_set_cookies(&mut parts.headers, effective_cookie_domain);
        decorate_proxy_response(
            &mut parts.headers,
            &effective_request_id,
            &traceparent,
            ttfb_ms,
        );
        return Ok(Response::from_parts(parts, body.boxed()));
    }

    // Standard HTTP/1.1 + SSE streaming path (zero buffering).
    // Send `Connection: close` on single-use upstream connections so local dev servers
    // (Node/Vite/FastAPI) immediately reclaim sockets instead of holding idle keep-alive FDs.
    let upstream_req = match out_builder
        .header(CONNECTION, "close")
        .body(req.into_body().boxed())
    {
        Ok(r) => r,
        Err(e) => {
            return finish_error(
                StatusCode::BAD_GATEWAY,
                format!("502 Bad Gateway — failed building upstream request: {e}\n"),
                effective_host,
                Some(&route),
                Some(format!("failed building upstream request: {e}")),
                Some(&route_secrets),
            );
        }
    };
    match sender.send_request(upstream_req).await {
        Ok(upstream_res) => {
            let ttfb_ms = req_started.elapsed().as_millis() as u64;
            let effective_request_id = upstream_res
                .headers()
                .get("x-request-id")
                .and_then(|v| v.to_str().ok())
                .and_then(parse_valid_request_id)
                .unwrap_or_else(|| request_id.clone());
            traffic.record_with_secrets(
                effective_request_id.clone(),
                trace_id.clone(),
                source,
                method_str,
                effective_host,
                &raw_pq,
                upstream_res.status().as_u16(),
                ttfb_ms,
                Some(&route),
                None,
                Some(&route_secrets),
            );
            let (mut parts, body) = upstream_res.into_parts();
            strip_response_hop_by_hop(&mut parts.headers);
            rewrite_response_set_cookies(&mut parts.headers, effective_cookie_domain);
            decorate_proxy_response(
                &mut parts.headers,
                &effective_request_id,
                &traceparent,
                ttfb_ms,
            );
            Ok(Response::from_parts(parts, body.boxed()))
        }
        Err(e) => finish_error(
            StatusCode::BAD_GATEWAY,
            format!(
                "502 Bad Gateway — upstream `{}` failed: {e}\n",
                route.service_id
            ),
            effective_host,
            Some(&route),
            Some(format!("upstream error: {e}")),
            Some(&route_secrets),
        ),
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
            public_hostname: None,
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
            public_cookie_domain: None,
            deployment_id: None,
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

    #[test]
    fn server_timing_cors_safety_and_traceparent_validation() {
        // 1. Valid traceparent preserves trace_id; invalid traceparents are rejected.
        let valid = "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01";
        let (tp, tid) = parse_valid_traceparent(valid).unwrap();
        assert_eq!(tp, valid);
        assert_eq!(tid, "4bf92f3577b34da6a3ce929d0e0e4736");
        assert!(
            parse_valid_traceparent("ff-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01")
                .is_none()
        );
        assert!(
            parse_valid_traceparent("00-00000000000000000000000000000000-00f067aa0ba902b7-01")
                .is_none()
        );
        assert!(parse_valid_traceparent("not-a-traceparent").is_none());

        // 2. Non-CORS response: sets X-Request-Id + appends Server-Timing without fabricating ACAO.
        let mut plain = http::HeaderMap::new();
        plain.insert("server-timing", HeaderValue::from_static("db;dur=12"));
        decorate_proxy_response(&mut plain, "rt_abc123", valid, 42);
        assert_eq!(plain.get("x-request-id").unwrap(), "rt_abc123");
        let timings: Vec<&str> = plain
            .get_all("server-timing")
            .iter()
            .map(|v| v.to_str().unwrap())
            .collect();
        assert_eq!(timings[0], "db;dur=12");
        assert!(timings[1].contains(&format!("trace;desc=\"{valid}\"")));
        assert!(timings[1].contains("runtree;dur=42"));
        assert!(plain.get("access-control-allow-origin").is_none());
        assert!(plain.get("access-control-expose-headers").is_none());

        // 3. Credentialed CORS response: appends explicit header names, NEVER `*`.
        let mut cors_creds = http::HeaderMap::new();
        cors_creds.insert(
            "access-control-allow-origin",
            HeaderValue::from_static("https://app.example.test"),
        );
        cors_creds.insert(
            "access-control-allow-credentials",
            HeaderValue::from_static("true"),
        );
        cors_creds.insert(
            "access-control-expose-headers",
            HeaderValue::from_static("X-Custom"),
        );
        decorate_proxy_response(&mut cors_creds, "rt_abc123", valid, 10);
        let aceh = cors_creds
            .get("access-control-expose-headers")
            .unwrap()
            .to_str()
            .unwrap();
        assert!(!aceh.contains('*'));
        assert!(aceh.contains("X-Custom"));
        assert!(aceh.contains("X-Request-Id"));
        assert!(aceh.contains("Server-Timing"));

        // 4. Existing wildcard ACEH is left untouched.
        let mut cors_star = http::HeaderMap::new();
        cors_star.insert("access-control-allow-origin", HeaderValue::from_static("*"));
        cors_star.insert(
            "access-control-expose-headers",
            HeaderValue::from_static("*"),
        );
        decorate_proxy_response(&mut cors_star, "rt_abc123", valid, 5);
        assert_eq!(cors_star.get("access-control-expose-headers").unwrap(), "*");
    }

    #[test]
    fn traffic_store_segregates_probes_scrubs_secrets_and_filters_status_specs() {
        let store = TrafficStore::new(Arc::new(EventClock::new()), None);
        let mut sv = SensitiveValues::default();
        sv.record_secret("secret-query-token-99");
        store.register_pane_secrets("pane-1", sv);

        let route = RouteInfo {
            hostname: "api.localhost".into(),
            public_hostname: None,
            path_prefix: None,
            url: "http://api.localhost".into(),
            target_port: 4000,
            repo_root: "/repo".into(),
            worktree_slug: "main".into(),
            env_name: "dev".into(),
            service_id: "api".into(),
            pane_id: Some("pane-1".into()),
            pid: None,
            https: false,
            is_default_fallback: false,
            cookie_domain: None,
            public_cookie_domain: None,
            deployment_id: Some("run-1".into()),
        };

        store.record(
            "rt_real1".into(),
            "a".repeat(32),
            TrafficSource::Traffic,
            "POST".into(),
            "api.localhost".into(),
            "/v1/pay?k=secret-query-token-99&ok=1",
            500,
            85,
            Some(&route),
            None,
        );
        // Flood 300 health probes -> must NOT evict the real traffic record.
        for i in 0..300 {
            store.record(
                format!("rt_probe{i}"),
                "b".repeat(32),
                TrafficSource::Health,
                "GET".into(),
                "api.localhost".into(),
                "/healthz",
                200,
                2,
                Some(&route),
                None,
            );
        }

        let res = store
            .query(
                &TrafficQueryRequest {
                    status_spec: Some("5xx".into()),
                    ..Default::default()
                },
                None,
            )
            .unwrap();
        assert_eq!(res.records.len(), 1);
        assert_eq!(res.records[0].request_id, "rt_real1");
        assert_eq!(res.records[0].path, "/v1/pay?k=***REDACTED***&ok=1");

        assert!(matches_status_spec(502, "5xx"));
        assert!(matches_status_spec(404, "404,500-504"));
        assert!(matches_status_spec(503, "404,500-504"));
        assert!(!matches_status_spec(200, ">=400"));
        assert!(matches_status_spec(400, ">=400"));

        // Invalid status specs fail validation cleanly.
        assert!(validate_status_spec("5xx").is_ok());
        assert!(validate_status_spec("404,500-504,>=400").is_ok());
        assert!(validate_status_spec("").is_err());
        assert!(validate_status_spec("bogus").is_err());
        assert!(validate_status_spec("504-500").is_err());

        // Unmatched 404 (`route: None`) still scrubs known secrets via cached union.
        let unmatched = store.record(
            "rt_404".into(),
            "c".repeat(32),
            TrafficSource::Traffic,
            "GET".into(),
            "unknown.localhost".into(),
            "/missing?k=secret-query-token-99",
            404,
            1,
            None,
            None,
        );
        assert_eq!(unmatched.path, "/missing?k=***REDACTED***");

        // `TrafficRunScope` matches shared-service pairs and rejects `deployment_id: None`.
        let mut scope = TrafficRunScope::default();
        scope
            .service_pairs
            .insert(("rt-shared-dev".into(), "db".into()));
        let shared_route = RouteInfo {
            deployment_id: Some("rt-shared-dev".into()),
            service_id: "db".into(),
            ..route.clone()
        };
        let shared_rec = store.record(
            "rt_shared".into(),
            "d".repeat(32),
            TrafficSource::Traffic,
            "GET".into(),
            "db.localhost".into(),
            "/ping",
            200,
            3,
            Some(&shared_route),
            None,
        );
        assert!(scope.matches(&shared_rec));
        assert!(!scope.matches(&unmatched));

        // CORS `ACAC: true` + `ACEH: *` still appends explicit `X-Request-Id, Server-Timing`.
        let mut hdrs = http::HeaderMap::new();
        hdrs.insert(
            "access-control-allow-origin",
            "https://app.test".parse().unwrap(),
        );
        hdrs.insert("access-control-allow-credentials", "true".parse().unwrap());
        hdrs.insert("access-control-expose-headers", "*".parse().unwrap());
        decorate_proxy_response(
            &mut hdrs,
            "rt_123",
            "00-11111111111111111111111111111111-1111111111111111-01",
            5,
        );
        let aceh = hdrs["access-control-expose-headers"].to_str().unwrap();
        assert!(
            aceh.contains("X-Request-Id") && aceh.contains("Server-Timing"),
            "{aceh}"
        );

        // Snapshot secrets before pane exit still scrubs in-flight proxy error paths.
        let snap = store.snapshot_secrets(route.pane_id.as_deref());
        store.remove_pane_secrets("pane-1");
        let after_exit = store.record_with_secrets(
            "rt_after_exit".into(),
            "e".repeat(32),
            TrafficSource::Traffic,
            "GET".into(),
            "api.localhost".into(),
            "/v1/pay?k=secret-query-token-99",
            502,
            12,
            Some(&route),
            Some("upstream reset".into()),
            Some(&snap),
        );
        assert_eq!(after_exit.path, "/v1/pay?k=***REDACTED***");

        // Invalid/empty upstream `X-Request-Id` is overwritten with proxy `request_id`.
        let mut bad_hdrs = http::HeaderMap::new();
        bad_hdrs.insert("x-request-id", "   ".parse().unwrap());
        decorate_proxy_response(
            &mut bad_hdrs,
            "rt_fixed_id",
            "00-22222222222222222222222222222222-2222222222222222-01",
            3,
        );
        assert_eq!(bad_hdrs["x-request-id"].to_str().unwrap(), "rt_fixed_id");
    }

    #[tokio::test]
    async fn ensure_listening_restarts_cleanly_on_same_port_without_eaddrinuse() {
        let tmp = tempfile::TempDir::new().unwrap();
        let proxy = ProxyManager::with_tls_dir(tmp.path().join("tls"));

        let (_, _, port) = proxy
            .ensure_listening(&EnsureProxyRequest {
                https: false,
                port: 0,
                bind: None,
                tld: Some("localhost".into()),
                cert_path: None,
                key_path: None,
            })
            .await
            .expect("initial HTTP bind");

        // Rapidly switch HTTP -> HTTPS -> HTTP on the exact same port with no sleep.
        let (_, is_https, rebound_https) = proxy
            .ensure_listening(&EnsureProxyRequest {
                https: true,
                port,
                bind: None,
                tld: Some("localhost".into()),
                cert_path: None,
                key_path: None,
            })
            .await
            .expect("restart to HTTPS on same port");
        assert!(is_https);
        assert_eq!(rebound_https, port);

        let (_, is_https_2, rebound_http) = proxy
            .ensure_listening(&EnsureProxyRequest {
                https: false,
                port,
                bind: None,
                tld: Some("localtest".into()),
                cert_path: None,
                key_path: None,
            })
            .await
            .expect("restart back to HTTP on same port");
        assert!(!is_https_2);
        assert_eq!(rebound_http, port);

        proxy.shutdown().await;
    }

    #[tokio::test]
    async fn websocket_upgrade_retains_connection_permit_until_closed() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        // Minimal mock upstream that accepts an HTTP/1.1 Upgrade and echoes until EOF.
        let upstream = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let upstream_port = upstream.local_addr().unwrap().port();
        let upstream_task = tokio::spawn(async move {
            if let Ok((mut sock, _)) = upstream.accept().await {
                let mut req_buf = [0u8; 1024];
                let _ = sock.read(&mut req_buf).await;
                let _ = sock
                    .write_all(
                        b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n",
                    )
                    .await;
                let mut buf = [0u8; 64];
                while let Ok(n) = sock.read(&mut buf).await {
                    if n == 0 {
                        break;
                    }
                    if sock.write_all(&buf[..n]).await.is_err() {
                        break;
                    }
                }
            }
        });

        let proxy = ProxyManager::new();
        let (_, _, proxy_port) = proxy
            .ensure_listening(&EnsureProxyRequest {
                https: false,
                port: 0,
                bind: Some("127.0.0.1".into()),
                tld: Some("localhost".into()),
                cert_path: None,
                key_path: None,
            })
            .await
            .unwrap();
        proxy.register_route(RouteInfo {
            hostname: "ws.localhost".into(),
            public_hostname: None,
            path_prefix: None,
            url: format!("http://ws.localhost:{proxy_port}"),
            target_port: upstream_port,
            repo_root: "/repo".into(),
            worktree_slug: "main".into(),
            env_name: "local".into(),
            service_id: "ws".into(),
            pane_id: Some("pane-ws".into()),
            pid: None,
            https: false,
            is_default_fallback: true,
            cookie_domain: None,
            public_cookie_domain: None,
            deployment_id: None,
        });

        assert_eq!(
            proxy.available_conn_permits().await,
            Some(MAX_CONCURRENT_PROXY_CONNS)
        );

        let mut client = TcpStream::connect(("127.0.0.1", proxy_port)).await.unwrap();
        client
            .write_all(
                b"GET /ws HTTP/1.1\r\nHost: ws.localhost\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n",
            )
            .await
            .unwrap();
        let mut resp = [0u8; 512];
        let n = client.read(&mut resp).await.unwrap();
        let header = String::from_utf8_lossy(&resp[..n]);
        assert!(
            header.starts_with("HTTP/1.1 101"),
            "expected 101 Switching Protocols, got: {header}"
        );

        // Verify the tunnel is live and holding a permit after `serve_connection_with_upgrades` returns.
        client.write_all(b"ping").await.unwrap();
        let mut echo = [0u8; 4];
        client.read_exact(&mut echo).await.unwrap();
        assert_eq!(&echo, b"ping");
        assert_eq!(
            proxy.available_conn_permits().await,
            Some(MAX_CONCURRENT_PROXY_CONNS - 1)
        );

        // Closing the client releases the permit promptly.
        drop(client);
        let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
        loop {
            if proxy.available_conn_permits().await == Some(MAX_CONCURRENT_PROXY_CONNS) {
                break;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "WebSocket permit was not released after disconnect"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }

        proxy.shutdown().await;
        let _ = upstream_task.await;
    }

    async fn spawn_echo_upstream() -> (u16, tokio::task::JoinHandle<()>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let task = tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let raw = String::from_utf8_lossy(&buf[..n]).to_string();
                    let body = raw.as_bytes();
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\n\
                         Content-Type: text/plain\r\n\
                         Set-Cookie: sid=abc; Path=/; HttpOnly\r\n\
                         Set-Cookie: __Host-csrf=xyz; Path=/; Secure\r\n\
                         Content-Length: {}\r\n\
                         Connection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                    let _ = sock.write_all(body).await;
                });
            }
        });
        (port, task)
    }

    async fn send_raw_http(port: u16, raw_request: &str) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        stream.write_all(raw_request.as_bytes()).await.unwrap();
        let mut resp = Vec::new();
        let _ = stream.read_to_end(&mut resp).await;
        String::from_utf8_lossy(&resp).to_string()
    }

    #[tokio::test]
    async fn wildcard_public_hostname_xfh_cookies_proto_and_cleanup() {
        let (upstream_a, task_a) = spawn_echo_upstream().await;
        let (upstream_b, task_b) = spawn_echo_upstream().await;

        let proxy = ProxyManager::new();
        let (_, _, proxy_port) = proxy
            .ensure_listening(&EnsureProxyRequest {
                https: false,
                port: 0,
                bind: Some("127.0.0.1".into()),
                tld: Some("localhost".into()),
                cert_path: None,
                key_path: None,
            })
            .await
            .unwrap();

        proxy.register_route(RouteInfo {
            hostname: "local.myproj.localhost".into(),
            public_hostname: Some("local-myproj.preview.example.test".into()),
            path_prefix: None,
            url: "https://local-myproj.preview.example.test".into(),
            target_port: upstream_a,
            repo_root: "/repo".into(),
            worktree_slug: "main".into(),
            env_name: "local".into(),
            service_id: "web".into(),
            pane_id: Some("pane-web".into()),
            pid: None,
            https: false,
            is_default_fallback: true,
            cookie_domain: Some("myproj.localhost".into()),
            public_cookie_domain: Some("preview.example.test".into()),
            deployment_id: Some("run-web".into()),
        });
        proxy.register_route(RouteInfo {
            hostname: "local.api.myproj.localhost".into(),
            public_hostname: Some("local-api-myproj.preview.example.test".into()),
            path_prefix: None,
            url: "https://local-api-myproj.preview.example.test".into(),
            target_port: upstream_b,
            repo_root: "/repo".into(),
            worktree_slug: "main".into(),
            env_name: "local".into(),
            service_id: "api".into(),
            pane_id: Some("pane-api".into()),
            pid: None,
            https: false,
            is_default_fallback: false,
            cookie_domain: Some("myproj.localhost".into()),
            public_cookie_domain: Some("preview.example.test".into()),
            deployment_id: Some("run-api".into()),
        });

        // `list_routes` must NOT duplicate entries when `public_hostname` is indexed.
        assert_eq!(proxy.list_routes().len(), 2);

        // 1. Direct `Host: <label>.preview.example.test` routes to the public target, rewrites
        // cookies to `Domain=preview.example.test` (skipping `__Host-`), and sets `https` proto.
        let direct_resp = send_raw_http(
            proxy_port,
            "GET /hello HTTP/1.1\r\nHost: local-api-myproj.preview.example.test\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert!(direct_resp.starts_with("HTTP/1.1 200 OK"), "{direct_resp}");
        assert!(
            direct_resp
                .contains("set-cookie: sid=abc; Path=/; HttpOnly; Domain=preview.example.test\r\n"),
            "expected public cookie domain rewrite: {direct_resp}"
        );
        assert!(
            direct_resp.contains("set-cookie: __Host-csrf=xyz; Path=/; Secure\r\n"),
            "expected __Host- cookie preserved untouched: {direct_resp}"
        );
        assert!(
            direct_resp.contains(&format!("host: localhost:{upstream_b}")),
            "expected upstream Host to target local port: {direct_resp}"
        );
        assert!(
            direct_resp.contains("x-forwarded-host: local-api-myproj.preview.example.test"),
            "{direct_resp}"
        );
        assert!(
            direct_resp.contains("x-forwarded-proto: https"),
            "{direct_resp}"
        );

        // 2. `Host: 127.0.0.1` + allowlisted `X-Forwarded-Host` routes to that service and
        // preserves incoming `X-Forwarded-Proto: https` + rewrites public cookie domain.
        let xfh_resp = send_raw_http(
            proxy_port,
            "GET /from-gw HTTP/1.1\r\nHost: 127.0.0.1\r\nX-Forwarded-Host: local-myproj.preview.example.test, edge.internal\r\nX-Forwarded-Proto: https\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert!(xfh_resp.starts_with("HTTP/1.1 200 OK"), "{xfh_resp}");
        assert!(
            xfh_resp.contains(&format!("host: localhost:{upstream_a}")),
            "{xfh_resp}"
        );
        assert!(
            xfh_resp.contains("x-forwarded-host: local-myproj.preview.example.test"),
            "{xfh_resp}"
        );
        assert!(xfh_resp.contains("x-forwarded-proto: https"), "{xfh_resp}");
        assert!(
            xfh_resp
                .contains("set-cookie: sid=abc; Path=/; HttpOnly; Domain=preview.example.test\r\n"),
            "{xfh_resp}"
        );

        // 3. Local `Host: local.myproj.localhost` still uses local `cookie_domain`.
        let local_resp = send_raw_http(
            proxy_port,
            "GET /local HTTP/1.1\r\nHost: local.myproj.localhost\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert!(local_resp.starts_with("HTTP/1.1 200 OK"), "{local_resp}");
        assert!(
            local_resp
                .contains("set-cookie: sid=abc; Path=/; HttpOnly; Domain=myproj.localhost\r\n"),
            "{local_resp}"
        );
        assert!(
            local_resp.contains("x-forwarded-proto: http"),
            "{local_resp}"
        );

        // 4. Spoofed `Host: 127.0.0.1` + `X-Forwarded-Host: evil.test` is rejected with 403.
        let spoofed_resp = send_raw_http(
            proxy_port,
            "GET /steal HTTP/1.1\r\nHost: 127.0.0.1\r\nX-Forwarded-Host: evil.test\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert!(
            spoofed_resp.starts_with("HTTP/1.1 403 Forbidden"),
            "expected 403 for spoofed X-Forwarded-Host: {spoofed_resp}"
        );

        // 5. `latest_activity_by_deployment` records matched real traffic for both runs.
        let activity = proxy.latest_activity_by_deployment();
        assert!(activity.contains_key("run-web"));
        assert!(activity.contains_key("run-api"));

        // 6. Removing panes cleans up `public_hostname` entries with no stale keys left behind.
        proxy.remove_route_by_pane("pane-api");
        let after_remove = send_raw_http(
            proxy_port,
            "GET /gone HTTP/1.1\r\nHost: local-api-myproj.preview.example.test\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert!(
            after_remove.starts_with("HTTP/1.1 403 Forbidden"),
            "expected removed public_hostname to no longer match: {after_remove}"
        );
        proxy.remove_route_by_service("/repo", "main", "local", "web");
        assert!(proxy.list_routes().is_empty());
        assert!(proxy.routes.read().unwrap().by_public_host.is_empty());

        proxy.shutdown().await;
        task_a.abort();
        task_b.abort();
    }

    #[tokio::test]
    async fn local_mode_ignores_x_forwarded_host_and_probes_do_not_update_activity() {
        let (upstream_port, upstream_task) = spawn_echo_upstream().await;

        let proxy = ProxyManager::new();
        let (_, _, proxy_port) = proxy
            .ensure_listening(&EnsureProxyRequest {
                https: false,
                port: 0,
                bind: Some("127.0.0.1".into()),
                tld: Some("localhost".into()),
                cert_path: None,
                key_path: None,
            })
            .await
            .unwrap();

        proxy.register_route(RouteInfo {
            hostname: "local.myproj.localhost".into(),
            public_hostname: None,
            path_prefix: None,
            url: format!("http://local.myproj.localhost:{proxy_port}"),
            target_port: upstream_port,
            repo_root: "/repo".into(),
            worktree_slug: "main".into(),
            env_name: "local".into(),
            service_id: "web".into(),
            pane_id: Some("pane-local".into()),
            pid: None,
            https: false,
            is_default_fallback: true,
            cookie_domain: None,
            public_cookie_domain: None,
            deployment_id: Some("run-local".into()),
        });

        // Health probe must NOT count as real user traffic activity.
        let probe_resp = send_raw_http(
            proxy_port,
            "GET /health HTTP/1.1\r\nHost: local.myproj.localhost\r\nX-Runtree-Probe: health\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert!(probe_resp.starts_with("HTTP/1.1 200 OK"), "{probe_resp}");
        assert!(
            !proxy
                .latest_activity_by_deployment()
                .contains_key("run-local"),
            "health probes should not update latest_activity_by_deployment"
        );

        // Normal local mode (no active public routes) completely ignores `X-Forwarded-Host`.
        let local_xfh_resp = send_raw_http(
            proxy_port,
            "GET /ok HTTP/1.1\r\nHost: 127.0.0.1\r\nX-Forwarded-Host: evil.test\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert!(
            local_xfh_resp.starts_with("HTTP/1.1 200 OK"),
            "normal local mode should ignore X-Forwarded-Host and fall back to default route: {local_xfh_resp}"
        );
        assert!(
            !local_xfh_resp.contains("x-forwarded-host: evil.test"),
            "ignored X-Forwarded-Host must not be forwarded downstream: {local_xfh_resp}"
        );
        assert!(
            proxy
                .latest_activity_by_deployment()
                .contains_key("run-local")
        );

        proxy.shutdown().await;
        upstream_task.abort();
    }

    #[test]
    fn route_admission_detects_public_hostname_conflicts() {
        let existing = vec![RouteInfo {
            hostname: "local.a.localhost".into(),
            public_hostname: Some("shared-label.preview.example.test".into()),
            path_prefix: None,
            url: "https://shared-label.preview.example.test".into(),
            target_port: 4000,
            repo_root: "/repo-a".into(),
            worktree_slug: "main".into(),
            env_name: "local".into(),
            service_id: "web".into(),
            pane_id: Some("pane-a".into()),
            pid: None,
            https: false,
            is_default_fallback: true,
            cookie_domain: None,
            public_cookie_domain: None,
            deployment_id: Some("run-a".into()),
        }];
        let other_dep = DeploymentKey::new(
            "/repo-b",
            "local",
            "/repo-b",
            runtree_protocol::ServiceScope::Run,
        );
        let err = check_route_admission_with_public(
            &existing,
            &[],
            &other_dep,
            "web",
            "local.b.localhost",
            Some("shared-label.preview.example.test"),
            &[],
        )
        .unwrap_err();
        assert_eq!(err.code, "ROUTE_IN_USE");
    }

    #[test]
    fn host_authority_and_cookie_and_proto_helpers_enforce_invariants() {
        // Unclosed IPv6 bracket must be rejected cleanly.
        assert_eq!(normalize_host_authority("[::1"), None);
        assert_eq!(normalize_host_authority("[::1]garbage"), None);
        assert_eq!(normalize_host_authority("[::1]"), Some("::1".into()));
        assert_eq!(normalize_host_authority("[::1]:8443"), Some("::1".into()));

        // Loopback IPv4/IPv6 ranges (including 127.0.0.2) are recognized as local proxy hosts.
        assert!(is_local_proxy_host("127.0.0.2", "127.0.0.1"));
        assert!(is_local_proxy_host("::1", "127.0.0.1"));
        assert!(!is_local_proxy_host("172.18.0.5", "127.0.0.1"));

        // Case-insensitive `__Host-` prefix must never receive a `Domain=` attribute.
        let host_upper = "__HOST-csrf=abc; Path=/; Secure";
        assert_eq!(
            rewrite_set_cookie_domain(host_upper, "preview.example.test"),
            host_upper
        );
        let host_mixed = "__hOsT-sid=xyz; Path=/; Secure";
        assert_eq!(
            rewrite_set_cookie_domain(host_mixed, "preview.example.test"),
            host_mixed
        );

        // `resolve_forwarded_proto` ignores incoming header for direct local routes and
        // strictly accepts only `http` / `https` on trusted public/fallback paths.
        assert_eq!(
            resolve_forwarded_proto(Some("https"), false, false, "http://app.localhost"),
            "http"
        );
        assert_eq!(
            resolve_forwarded_proto(Some("http"), true, false, "https://app.localhost"),
            "https"
        );
        assert_eq!(
            resolve_forwarded_proto(
                Some("javascript"),
                false,
                true,
                "https://app.preview.example.test"
            ),
            "https"
        );
        assert_eq!(
            resolve_forwarded_proto(
                Some("javascript"),
                false,
                true,
                "http://app.preview.example.test"
            ),
            "http"
        );
        assert_eq!(
            resolve_forwarded_proto(
                Some("HTTPS, http"),
                false,
                true,
                "http://app.preview.example.test"
            ),
            "https"
        );
        assert_eq!(
            resolve_forwarded_proto(
                Some(", https"),
                false,
                true,
                "http://app.preview.example.test"
            ),
            "http"
        );
    }

    #[tokio::test]
    async fn proxy_hardening_proto_xfh_wildcard_bind_malformed_and_fallback_cookies() {
        let (upstream_a, task_a) = spawn_echo_upstream().await;
        let (upstream_b, task_b) = spawn_echo_upstream().await;

        // 1. Loopback listener with active public route: test local XFP spoofing,
        // invalid XFP, malformed XFH fail-closed, DNS-rebinding with valid XFH, and fallback cookies.
        let proxy_lo = ProxyManager::new();
        let (_, _, lo_port) = proxy_lo
            .ensure_listening(&EnsureProxyRequest {
                https: false,
                port: 0,
                bind: Some("127.0.0.1".into()),
                tld: Some("localhost".into()),
                cert_path: None,
                key_path: None,
            })
            .await
            .unwrap();

        proxy_lo.register_route(RouteInfo {
            hostname: "local.myproj.localhost".into(),
            public_hostname: Some("local-myproj.preview.example.test".into()),
            path_prefix: None,
            url: "https://local-myproj.preview.example.test".into(),
            target_port: upstream_a,
            repo_root: "/repo".into(),
            worktree_slug: "main".into(),
            env_name: "local".into(),
            service_id: "web".into(),
            pane_id: Some("pane-lo-web".into()),
            pid: None,
            https: false,
            is_default_fallback: true,
            cookie_domain: Some("myproj.localhost".into()),
            public_cookie_domain: Some("preview.example.test".into()),
            deployment_id: Some("run-lo-web".into()),
        });

        // Direct local `*.localhost` MUST ignore spoofed `X-Forwarded-Proto: https`.
        let local_spoof_xfp = send_raw_http(
            lo_port,
            "GET /local HTTP/1.1\r\nHost: local.myproj.localhost\r\nX-Forwarded-Proto: https\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert!(
            local_spoof_xfp.starts_with("HTTP/1.1 200 OK"),
            "{local_spoof_xfp}"
        );
        assert!(
            local_spoof_xfp.contains("x-forwarded-proto: http"),
            "direct local route must not honor spoofed X-Forwarded-Proto: {local_spoof_xfp}"
        );

        // Invalid `X-Forwarded-Proto: javascript` on public route is ignored (falls back to route https).
        let bad_xfp = send_raw_http(
            lo_port,
            "GET /pub HTTP/1.1\r\nHost: local-myproj.preview.example.test\r\nX-Forwarded-Proto: javascript\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert!(bad_xfp.starts_with("HTTP/1.1 200 OK"), "{bad_xfp}");
        assert!(
            bad_xfp.contains("x-forwarded-proto: https"),
            "invalid X-Forwarded-Proto must fall back cleanly: {bad_xfp}"
        );

        // Malformed `X-Forwarded-Host: , evil.test` on loopback MUST return 403 (fail closed).
        let malformed_xfh = send_raw_http(
            lo_port,
            "GET /bad HTTP/1.1\r\nHost: 127.0.0.1\r\nX-Forwarded-Host: , evil.test\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert!(
            malformed_xfh.starts_with("HTTP/1.1 403 Forbidden"),
            "malformed X-Forwarded-Host must fail closed with 403: {malformed_xfh}"
        );

        // Loopback `Host: evil.com` + valid `X-Forwarded-Host` MUST still fail DNS-rebinding with 403.
        let dns_rebind_xfh = send_raw_http(
            lo_port,
            "GET /rebind HTTP/1.1\r\nHost: evil.com\r\nX-Forwarded-Host: local-myproj.preview.example.test\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert!(
            dns_rebind_xfh.starts_with("HTTP/1.1 403 Forbidden"),
            "loopback DNS rebinding must not be bypassed via X-Forwarded-Host: {dns_rebind_xfh}"
        );

        // Fallback via `Host: 127.0.0.1` (no X-Forwarded-Host) MUST NOT stamp `Domain=myproj.localhost`.
        let fallback_resp = send_raw_http(
            lo_port,
            "GET /fb HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert!(
            fallback_resp.starts_with("HTTP/1.1 200 OK"),
            "{fallback_resp}"
        );
        assert!(
            fallback_resp.contains("set-cookie: sid=abc; Path=/; HttpOnly\r\n"),
            "fallback response must keep Set-Cookie host-only: {fallback_resp}"
        );
        assert!(
            !fallback_resp.contains("Domain=myproj.localhost"),
            "fallback response must never stamp .localhost cookie domain: {fallback_resp}"
        );

        proxy_lo.shutdown().await;

        // 2. Wildcard `0.0.0.0` listener behind an ingress gateway sending container IP in `Host`.
        let proxy_any = ProxyManager::new();
        let (_, _, any_port) = proxy_any
            .ensure_listening(&EnsureProxyRequest {
                https: false,
                port: 0,
                bind: Some("0.0.0.0".into()),
                tld: Some("localhost".into()),
                cert_path: None,
                key_path: None,
            })
            .await
            .unwrap();

        proxy_any.register_route(RouteInfo {
            hostname: "local.web.myproj.localhost".into(),
            public_hostname: Some("web.preview.example.test".into()),
            path_prefix: None,
            url: "https://web.preview.example.test".into(),
            target_port: upstream_a,
            repo_root: "/repo".into(),
            worktree_slug: "main".into(),
            env_name: "local".into(),
            service_id: "web".into(),
            pane_id: Some("pane-any-web".into()),
            pid: None,
            https: false,
            is_default_fallback: true,
            cookie_domain: Some("myproj.localhost".into()),
            public_cookie_domain: Some("preview.example.test".into()),
            deployment_id: Some("run-any-web".into()),
        });
        proxy_any.register_route(RouteInfo {
            hostname: "local.api.myproj.localhost".into(),
            public_hostname: Some("api.preview.example.test".into()),
            path_prefix: None,
            url: "https://api.preview.example.test".into(),
            target_port: upstream_b,
            repo_root: "/repo".into(),
            worktree_slug: "main".into(),
            env_name: "local".into(),
            service_id: "api".into(),
            pane_id: Some("pane-any-api".into()),
            pid: None,
            https: false,
            is_default_fallback: false,
            cookie_domain: Some("myproj.localhost".into()),
            public_cookie_domain: Some("preview.example.test".into()),
            deployment_id: Some("run-any-api".into()),
        });

        // Gateway sends `Host: 172.18.0.5` + allowlisted `X-Forwarded-Host: api.preview.example.test`.
        let gw_ok = send_raw_http(
            any_port,
            "GET /items HTTP/1.1\r\nHost: 172.18.0.5\r\nX-Forwarded-Host: api.preview.example.test\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert!(gw_ok.starts_with("HTTP/1.1 200 OK"), "{gw_ok}");
        assert!(
            gw_ok.contains(&format!("host: localhost:{upstream_b}")),
            "expected gateway XFH to route to upstream_b: {gw_ok}"
        );
        assert!(
            gw_ok
                .contains("set-cookie: sid=abc; Path=/; HttpOnly; Domain=preview.example.test\r\n"),
            "{gw_ok}"
        );

        // Gateway sends `Host: 172.18.0.5` + untrusted `X-Forwarded-Host: evil.test` -> 404 (not fallback!).
        let gw_spoof = send_raw_http(
            any_port,
            "GET /steal HTTP/1.1\r\nHost: 172.18.0.5\r\nX-Forwarded-Host: evil.test\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert!(
            gw_spoof.starts_with("HTTP/1.1 404 Not Found"),
            "untrusted X-Forwarded-Host on 0.0.0.0 must fail closed with 404: {gw_spoof}"
        );

        // Gateway sends `Host: 172.18.0.5` + malformed `X-Forwarded-Host: , evil.test` -> 404.
        let gw_malformed = send_raw_http(
            any_port,
            "GET /bad HTTP/1.1\r\nHost: 172.18.0.5\r\nX-Forwarded-Host: , evil.test\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert!(
            gw_malformed.starts_with("HTTP/1.1 404 Not Found"),
            "malformed X-Forwarded-Host on 0.0.0.0 must fail closed with 404: {gw_malformed}"
        );

        proxy_any.shutdown().await;
        task_a.abort();
        task_b.abort();
    }

    #[tokio::test]
    async fn proxy_hardening_blocks_host_smuggling_xfp_downgrade_hop_by_hop_and_404_disclosure() {
        // 1. Host authority parsing rejects userinfo (`@`), bad ports, and control/whitespace chars.
        assert_eq!(
            normalize_host_authority("api.localhost:8080"),
            Some("api.localhost".into())
        );
        assert_eq!(normalize_host_authority("api.localhost:80@evil.com"), None);
        assert_eq!(normalize_host_authority("api.localhost:notaport"), None);
        assert_eq!(normalize_host_authority("api.localhost:99999"), None);
        assert_eq!(normalize_host_authority("[::1]:8443"), Some("::1".into()));

        // 2. X-Forwarded-Proto cannot downgrade an actual HTTPS listener to `http`.
        assert_eq!(
            resolve_forwarded_proto(Some("http"), true, true, "https://app.example.test"),
            "https"
        );
        assert_eq!(
            resolve_forwarded_proto(Some("https"), false, false, "http://api.localhost"),
            "http"
        );

        // 3. Duplicate Set-Cookie Domain attributes are deduplicated cleanly.
        assert_eq!(
            rewrite_set_cookie_domain(
                "sid=1; Domain=web.proj.localhost; Domain=api.proj.localhost; HttpOnly",
                "proj.localhost"
            ),
            "sid=1; Domain=proj.localhost; HttpOnly"
        );
        assert_eq!(
            rewrite_set_cookie_domain(
                "sid=1; Domain=web.proj.localhost; Domain=evil.example.com",
                "proj.localhost"
            ),
            "sid=1; Domain=web.proj.localhost; Domain=evil.example.com"
        );

        // 4. Live proxy checks: duplicate Host -> 400; h2c/POST-upgrade does not drop body or
        //    bypass hop-by-hop stripping; Connection-nominated headers are stripped; non-loopback
        //    404 omits route table disclosure; TrafficRecord.path is truncated at 4096 bytes.
        let (upstream_port, task) = spawn_echo_upstream().await;
        let proxy = ProxyManager::new();
        let (_, _, port) = proxy
            .ensure_listening(&EnsureProxyRequest {
                https: false,
                port: 0,
                bind: Some("0.0.0.0".into()),
                tld: Some("localhost".into()),
                cert_path: None,
                key_path: None,
            })
            .await
            .unwrap();
        proxy.register_route(RouteInfo {
            hostname: "app.localhost".into(),
            public_hostname: None,
            path_prefix: None,
            url: "http://app.localhost".into(),
            target_port: upstream_port,
            repo_root: "/repo".into(),
            worktree_slug: "main".into(),
            env_name: "local".into(),
            service_id: "app".into(),
            pane_id: None,
            pid: None,
            https: false,
            is_default_fallback: true,
            cookie_domain: None,
            public_cookie_domain: None,
            deployment_id: None,
        });

        // Duplicate Host -> 400 Bad Request
        let dup_host = send_raw_http(
            port,
            "GET / HTTP/1.1\r\nHost: app.localhost\r\nHost: evil.localhost\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert!(dup_host.starts_with("HTTP/1.1 400"), "{dup_host}");

        // Connection-nominated custom header & Upgrade: h2c must be stripped and NOT treated as WS upgrade
        let hop_res = send_raw_http(
            port,
            "GET /check HTTP/1.1\r\nHost: app.localhost\r\nConnection: close, X-Secret-Hop\r\nX-Secret-Hop: leaked\r\nUpgrade: h2c\r\n\r\n",
        )
        .await;
        assert!(hop_res.starts_with("HTTP/1.1 200 OK"), "{hop_res}");
        assert!(
            !hop_res.contains("x-secret-hop:"),
            "nominated hop-by-hop header leaked: {hop_res}"
        );
        assert!(
            !hop_res.contains("upgrade: h2c"),
            "h2c upgrade header leaked: {hop_res}"
        );

        // Direct loopback fallback on 127.0.0.1 must NOT trust spoofed X-Forwarded-Proto: https
        let xfp_spoof = send_raw_http(
            port,
            "GET /check HTTP/1.1\r\nHost: 127.0.0.1\r\nX-Forwarded-Proto: https\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert!(xfp_spoof.starts_with("HTTP/1.1 200 OK"), "{xfp_spoof}");
        assert!(
            xfp_spoof.contains("x-forwarded-proto: http"),
            "direct loopback fallback must not trust spoofed X-Forwarded-Proto: {xfp_spoof}"
        );

        // Non-loopback bind (`0.0.0.0`) 404 must NOT disclose active route list
        let not_found = send_raw_http(
            port,
            "GET /missing HTTP/1.1\r\nHost: unknown.localhost\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert!(
            not_found.starts_with("HTTP/1.1 404 Not Found"),
            "{not_found}"
        );
        assert!(
            !not_found.contains("Active runtree routes:"),
            "non-loopback listener leaked active route table in 404: {not_found}"
        );

        // Overlong request path is truncated to <= 4096 bytes in TrafficStore
        let huge_path = format!("/{}", "a".repeat(6000));
        let rec = proxy.traffic.record_with_secrets(
            "req-1".into(),
            "00".repeat(16),
            TrafficSource::Verify,
            "GET".into(),
            "app.localhost".into(),
            &huge_path,
            200,
            1,
            None,
            None,
            None,
        );
        assert!(rec.path.len() <= 4096, "path length was {}", rec.path.len());
        assert!(rec.path.ends_with("..."));

        proxy.shutdown().await;
        task.abort();
    }
}
