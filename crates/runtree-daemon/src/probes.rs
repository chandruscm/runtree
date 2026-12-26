use bytes::Bytes;
use http::header::{HeaderName, HeaderValue};
use http::{HeaderMap, Method, Request};
use http_body_util::{BodyExt, Full};
use hyper_util::rt::{TokioExecutor, TokioIo};
use nix::sys::signal::{Signal, killpg};
use nix::unistd::{Pid, getpgrp};
use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::process::{ExitStatus, Stdio};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::process::Command;
use tokio_rustls::TlsConnector;

const MAX_CAPTURED_OUTPUT_BYTES: usize = 2 * 1024 * 1024;
const MAX_HTTP_REDIRECTS: usize = 10;

use runtree_core::process_probe::SystemProcessSnapshot;
use runtree_protocol::{
    ExitCode, HttpProbeTiming, ResolvedDeployment, ResolvedHealthCheck, ResolvedReadyCheck,
    ResolvedVerifyCheck, RpcPushEvent, RuntreeError, RuntreeResult, SensitiveValues,
    strip_ansi_escapes,
};

use crate::client::DaemonClient;
use crate::diagnostics::FAILURE_LINES;

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyCheckResult {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub ok: bool,
    pub duration_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub http_status: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timing: Option<HttpProbeTiming>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure: Option<ProbeFailure>,
}

impl VerifyCheckResult {
    pub fn retry_hint(&self, run_id: &str) -> String {
        let mut retry = format!(
            "After correcting the failure, retry `runtree verify --id {run_id} --check {}`.",
            self.id
        );
        if let Some(ref rid) = self.request_id {
            retry = format!(
                "Inspect correlated logs with `runtree logs --id {run_id} --request-id {rid}`. {retry}"
            );
        }
        if self.failure.as_ref().is_some_and(|f| f.kind == "timeout")
            && self
                .timing
                .as_ref()
                .is_some_and(|t| t.reached_phase == "ttfb")
        {
            format!(
                "The endpoint timed out waiting for the first byte; if it compiles lazily on first request, increase `verify.*.timeout` (default 30s) or pre-build in a `prepare` task. {retry}"
            )
        } else {
            retry
        }
    }
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbeFailure {
    pub kind: &'static str,
    pub field: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub process_exit_code: Option<i32>,
    #[serde(skip)]
    message: String,
}

impl ProbeFailure {
    fn new(kind: &'static str, field: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            kind,
            field: field.into(),
            process_exit_code: None,
            message: message.into(),
        }
    }

    fn assertion(field: impl Into<String>, message: String) -> Self {
        Self::new("assertion", field, message)
    }
}

/// Traverses a JSON value using a dot-separated path (e.g. `"info.database.status"` or `"checks.0.ok"`).
pub fn lookup_json_path<'a>(
    root: &'a serde_json::Value,
    dot_path: &str,
) -> Option<&'a serde_json::Value> {
    let mut current = root;
    for segment in dot_path.split('.') {
        match current {
            serde_json::Value::Object(map) => {
                current = map.get(segment)?;
            }
            serde_json::Value::Array(arr) => {
                let idx: usize = segment.parse().ok()?;
                current = arr.get(idx)?;
            }
            _ => return None,
        }
    }
    Some(current)
}

fn is_json_matcher_object(val: &serde_json::Value) -> bool {
    let Some(map) = val.as_object() else {
        return false;
    };
    !map.is_empty()
        && map
            .keys()
            .all(|k| matches!(k.as_str(), "$exists" | "$nonEmpty" | "$ne" | "$contains"))
}

fn evaluate_single_json_assertion(
    actual_status: u16,
    dot_path: &str,
    actual_opt: Option<&serde_json::Value>,
    expected: &serde_json::Value,
) -> Result<(), String> {
    if is_json_matcher_object(expected) {
        let map = expected.as_object().expect("matcher object");
        for (op, arg) in map {
            match op.as_str() {
                "$exists" => {
                    let want = arg.as_bool().unwrap_or(true);
                    if want && actual_opt.is_none() {
                        return Err(format!(
                            "HTTP {actual_status}, JSON field \"{dot_path}\" missing (expected $exists: true)"
                        ));
                    }
                    if !want && actual_opt.is_some() {
                        return Err(format!(
                            "HTTP {actual_status}, JSON field \"{dot_path}\" present (expected $exists: false)"
                        ));
                    }
                }
                "$nonEmpty" => {
                    let want = arg.as_bool().unwrap_or(true);
                    let is_non_empty = match actual_opt {
                        None | Some(serde_json::Value::Null) => false,
                        Some(serde_json::Value::String(s)) => !s.trim().is_empty(),
                        Some(serde_json::Value::Array(a)) => !a.is_empty(),
                        Some(serde_json::Value::Object(m)) => !m.is_empty(),
                        Some(_) => true,
                    };
                    if want && !is_non_empty {
                        return Err(format!(
                            "HTTP {actual_status}, JSON field \"{dot_path}\" was empty or missing (expected $nonEmpty: true)"
                        ));
                    }
                    if !want && is_non_empty {
                        return Err(format!(
                            "HTTP {actual_status}, JSON field \"{dot_path}\" was non-empty (expected $nonEmpty: false)"
                        ));
                    }
                }
                "$ne" => match actual_opt {
                    None => {
                        return Err(format!(
                            "HTTP {actual_status}, JSON field \"{dot_path}\" missing (expected $ne)"
                        ));
                    }
                    Some(actual) if actual == arg => {
                        return Err(format!(
                            "HTTP {actual_status}, JSON field \"{dot_path}\" matched the excluded value ($ne)"
                        ));
                    }
                    Some(_) => {}
                },
                "$contains" => match actual_opt {
                    Some(serde_json::Value::String(s)) => {
                        let sub = arg.as_str().unwrap_or("");
                        if !s.contains(sub) {
                            return Err(format!(
                                "HTTP {actual_status}, JSON field \"{dot_path}\" did not match $contains"
                            ));
                        }
                    }
                    Some(serde_json::Value::Array(arr)) => {
                        if !arr.contains(arg) {
                            return Err(format!(
                                "HTTP {actual_status}, JSON array \"{dot_path}\" did not match $contains"
                            ));
                        }
                    }
                    Some(_) => {
                        return Err(format!(
                            "HTTP {actual_status}, JSON field \"{dot_path}\" must be a string or array for $contains"
                        ));
                    }
                    None => {
                        return Err(format!(
                            "HTTP {actual_status}, JSON field \"{dot_path}\" missing (expected $contains)"
                        ));
                    }
                },
                _ => {}
            }
        }
        return Ok(());
    }

    match actual_opt {
        Some(actual) if actual == expected => Ok(()),
        Some(actual) => {
            let expected_kind = json_value_kind(expected);
            let actual_kind = json_value_kind(actual);
            if expected_kind != actual_kind {
                Err(format!(
                    "HTTP {actual_status}, JSON field \"{dot_path}\" expected {expected_kind}, got {actual_kind}"
                ))
            } else {
                Err(format!(
                    "HTTP {actual_status}, JSON field \"{dot_path}\" did not match the expected {expected_kind} value"
                ))
            }
        }
        None => Err(format!(
            "HTTP {actual_status}, JSON field \"{dot_path}\" missing"
        )),
    }
}

fn json_value_kind(val: &serde_json::Value) -> &'static str {
    match val {
        serde_json::Value::Null => "null",
        serde_json::Value::Bool(_) => "boolean",
        serde_json::Value::Number(_) => "number",
        serde_json::Value::String(_) => "string",
        serde_json::Value::Array(_) => "array",
        serde_json::Value::Object(_) => "object",
    }
}

#[allow(clippy::too_many_arguments)]
fn evaluate_http_assertions(
    actual_status: u16,
    expected_status: u16,
    actual_headers: &HeaderMap,
    expected_headers: &BTreeMap<String, String>,
    body: &str,
    body_contains: &[String],
    body_not_contains: &[String],
    json_assertions: &BTreeMap<String, serde_json::Value>,
) -> Result<(), ProbeFailure> {
    if actual_status != expected_status {
        return Err(ProbeFailure::assertion(
            "status",
            format!("HTTP {actual_status} (expected {expected_status})"),
        ));
    }

    for (name, expected) in expected_headers {
        let values: Vec<&str> = actual_headers
            .get_all(name.as_str())
            .iter()
            .filter_map(|v| v.to_str().ok())
            .collect();
        if values.is_empty() {
            return Err(ProbeFailure::assertion(
                format!("responseHeaders.{name}"),
                format!("HTTP {actual_status}, missing expected response header \"{name}\""),
            ));
        }
        let want = expected.trim();
        if !values.iter().any(|v| v.trim() == want) {
            return Err(ProbeFailure::assertion(
                format!("responseHeaders.{name}"),
                format!(
                    "HTTP {actual_status}, response header \"{name}\" did not match the expected value"
                ),
            ));
        }
    }

    for (i, needle) in body_contains.iter().enumerate() {
        if !body.contains(needle.as_str()) {
            return Err(ProbeFailure::assertion(
                format!("bodyContains[{i}]"),
                format!("HTTP {actual_status}, body missing expected substring \"{needle}\""),
            ));
        }
    }

    for (i, forbidden) in body_not_contains.iter().enumerate() {
        if body.contains(forbidden.as_str()) {
            return Err(ProbeFailure::assertion(
                format!("bodyNotContains[{i}]"),
                format!("HTTP {actual_status}, body matched forbidden substring \"{forbidden}\""),
            ));
        }
    }

    if !json_assertions.is_empty() {
        let parsed: serde_json::Value = serde_json::from_str(body).map_err(|e| {
            ProbeFailure::assertion(
                "json",
                format!("HTTP {actual_status}, expected JSON body but parse failed ({e})"),
            )
        })?;
        for (dot_path, expected) in json_assertions {
            let actual_opt = lookup_json_path(&parsed, dot_path);
            evaluate_single_json_assertion(actual_status, dot_path, actual_opt, expected)
                .map_err(|e| ProbeFailure::assertion(format!("json.{dot_path}"), e))?;
        }
    }

    Ok(())
}

pub struct ReadyProbeContext<'a> {
    pub service_id: &'a str,
    pub runner_pane_id: Option<&'a str>,
    pub runner_pid: Option<u32>,
    pub allocated_port: Option<u16>,
    pub proxy_port: Option<u16>,
    pub proxy_https: bool,
    pub route_hostname: Option<&'a str>,
    pub loopback_rewrites: &'a [runtree_protocol::LoopbackRewrite],
    pub routing_tld: &'a str,
    pub cwd: &'a str,
    pub env: &'a BTreeMap<String, String>,
    pub sensitive: &'a SensitiveValues,
    pub ready: &'a ResolvedReadyCheck,
}

struct PreparedHttpProbe {
    url: String,
    host_header: Option<String>,
    preferred_host: Option<String>,
    routing_tld: String,
    timeout: Duration,
    is_local_proxy: bool,
    loopback_rewrites: Vec<runtree_protocol::LoopbackRewrite>,
}

/// Verifier strictly scoped to loopback peers (`127.0.0.1` / `::1`) so local dev servers
/// with self-signed certificates work while still enforcing real cryptographic TLS 1.2/1.3
/// handshake signature verification. Remote/non-loopback HTTPS probes NEVER use this verifier.
#[derive(Debug)]
struct LoopbackSelfSignedVerifier {
    algs: rustls::crypto::WebPkiSupportedAlgorithms,
}

impl rustls::client::danger::ServerCertVerifier for LoopbackSelfSignedVerifier {
    fn verify_server_cert(
        &self,
        _end_entity: &rustls::pki_types::CertificateDer<'_>,
        _intermediates: &[rustls::pki_types::CertificateDer<'_>],
        _server_name: &rustls::pki_types::ServerName<'_>,
        _ocsp_response: &[u8],
        _now: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &rustls::pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.algs)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &rustls::pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.algs)
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.algs.supported_schemes()
    }
}

type VerifiedProbeTlsKey = (
    Option<std::path::PathBuf>,
    Option<(u64, std::time::SystemTime)>,
);

struct CachedVerifiedProbeTls {
    key: VerifiedProbeTlsKey,
    config: Arc<rustls::ClientConfig>,
}

static VERIFIED_PROBE_TLS_CACHE: LazyLock<std::sync::Mutex<Option<CachedVerifiedProbeTls>>> =
    LazyLock::new(|| std::sync::Mutex::new(None));

#[allow(deprecated)]
fn build_verified_probe_tls_config(
    local_ca_path: Option<&std::path::Path>,
) -> Arc<rustls::ClientConfig> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let root_store = crate::tls::load_verified_root_store(local_ca_path);
    let mut cfg = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("default TLS protocol versions")
        .with_root_certificates(root_store)
        .with_no_client_auth();
    cfg.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    Arc::new(cfg)
}

#[allow(deprecated)]
static LOOPBACK_PROBE_TLS_CONFIG: LazyLock<Arc<rustls::ClientConfig>> = LazyLock::new(|| {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let algs = provider.signature_verification_algorithms;
    let mut cfg = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("default TLS protocol versions")
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(LoopbackSelfSignedVerifier { algs }))
        .with_no_client_auth();
    cfg.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    Arc::new(cfg)
});

pub(crate) async fn probe_tls_config_for_peer(
    peer_ip: std::net::IpAddr,
) -> Arc<rustls::ClientConfig> {
    if peer_ip.is_loopback() {
        return LOOPBACK_PROBE_TLS_CONFIG.clone();
    }
    tokio::task::spawn_blocking(|| {
        let key = crate::tls::current_local_ca_stamp();
        {
            let guard = VERIFIED_PROBE_TLS_CACHE
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Some(cached) = guard.as_ref()
                && cached.key == key
            {
                return Arc::clone(&cached.config);
            }
        }
        let cfg = build_verified_probe_tls_config(key.0.as_deref());
        let mut guard = VERIFIED_PROBE_TLS_CACHE
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *guard = Some(CachedVerifiedProbeTls {
            key,
            config: Arc::clone(&cfg),
        });
        cfg
    })
    .await
    .unwrap_or_else(|_| build_verified_probe_tls_config(None))
}

struct StagedHttpResponse {
    status: u16,
    headers: HeaderMap,
    body: String,
    timing: HttpProbeTiming,
    request_id: Option<String>,
}

#[derive(Debug)]
struct StagedHttpError {
    is_timeout: bool,
    message: String,
    timing: Box<HttpProbeTiming>,
    http_status: Option<u16>,
    request_id: Option<String>,
}

fn is_loopback_pinned_host(host: &str, routing_tld: &str) -> bool {
    let lower = host.to_ascii_lowercase();
    let tld_suffix = format!(".{}", routing_tld.to_ascii_lowercase());
    lower == "localhost" || lower.ends_with(".localhost") || lower.ends_with(&tld_suffix)
}

fn remaining_budget(deadline: tokio::time::Instant) -> Option<Duration> {
    let now = tokio::time::Instant::now();
    (deadline > now).then(|| deadline.saturating_duration_since(now))
}

#[allow(clippy::too_many_arguments)]
fn finalize_timing_error(
    method: &str,
    url: &str,
    phase: &str,
    is_timeout: bool,
    detail: String,
    mut timing: HttpProbeTiming,
    started: Instant,
    http_status: Option<u16>,
) -> StagedHttpError {
    timing.total_ms = started.elapsed().as_millis() as u64;
    timing.reached_phase = phase.to_string();
    let addr_note = timing
        .connected_address
        .as_deref()
        .map(|a| format!(" (connected {a})"))
        .unwrap_or_default();
    let message = if is_timeout {
        format!(
            "HTTP {method} {url} timed out during {phase} after {}ms{addr_note}",
            timing.total_ms
        )
    } else if phase == "dns" {
        if let Ok(parsed) = url::Url::parse(url)
            && let Some(host) = parsed.host_str()
            && host != "localhost"
            && host != "127.0.0.1"
        {
            format!(
                "HTTP {method} {url} failed during dns: DNS lookup failed for \"{host}\" — verify \"{host}\" resolves to 127.0.0.1 in /etc/hosts or local DNS ({detail})"
            )
        } else {
            format!("HTTP {method} {url} failed during dns: {detail}")
        }
    } else {
        format!("HTTP {method} {url} failed during {phase}{addr_note}: {detail}")
    };
    StagedHttpError {
        is_timeout,
        message,
        timing: Box::new(timing),
        http_status,
        request_id: None,
    }
}

#[allow(clippy::too_many_arguments)]
async fn execute_staged_http_probe(
    probe: &PreparedHttpProbe,
    display_url: &str,
    initial_method: &str,
    extra_headers: &BTreeMap<String, String>,
    initial_body: Option<&str>,
    body_is_json: bool,
    read_body: bool,
    sensitive: &SensitiveValues,
) -> Result<StagedHttpResponse, StagedHttpError> {
    let started = Instant::now();
    const MAX_PROBE_TIMEOUT: Duration = Duration::from_secs(365 * 24 * 60 * 60);
    let deadline = tokio::time::Instant::now()
        .checked_add(probe.timeout.min(MAX_PROBE_TIMEOUT))
        .unwrap_or_else(tokio::time::Instant::now);
    let mut current_url = probe.url.clone();
    let mut current_host_header = probe.host_header.clone();
    let mut current_method = initial_method.to_ascii_uppercase();
    let mut current_body = initial_body.map(str::to_owned);
    let mut active_headers = extra_headers.clone();
    let mut hops = 0usize;
    let mut captured_request_id: Option<String> = None;

    for (k, v) in extra_headers {
        let init_timing = HttpProbeTiming {
            timeout_ms: probe.timeout.as_millis() as u64,
            total_ms: 0,
            reached_phase: "dns".into(),
            dns_ms: None,
            tcp_connect_ms: None,
            tls_handshake_ms: None,
            ttfb_ms: None,
            body_read_ms: None,
            resolved_addresses: vec![],
            connected_address: None,
            alpn: None,
        };
        HeaderName::from_bytes(k.as_bytes()).map_err(|_| {
            finalize_timing_error(
                &current_method,
                display_url,
                "dns",
                false,
                format!("invalid HTTP header name `{k}`"),
                init_timing.clone(),
                started,
                None,
            )
        })?;
        HeaderValue::from_str(v).map_err(|_| {
            finalize_timing_error(
                &current_method,
                display_url,
                "dns",
                false,
                format!("invalid HTTP header value for `{k}`"),
                init_timing,
                started,
                None,
            )
        })?;
    }

    loop {
        let hop_display_owned;
        let hop_display_url = if hops == 0 {
            display_url
        } else {
            hop_display_owned = sensitive.redact_http_target(&current_url);
            hop_display_owned.as_str()
        };
        let mut timing = HttpProbeTiming {
            timeout_ms: probe.timeout.as_millis() as u64,
            total_ms: 0,
            reached_phase: "dns".into(),
            dns_ms: None,
            tcp_connect_ms: None,
            tls_handshake_ms: None,
            ttfb_ms: None,
            body_read_ms: None,
            resolved_addresses: vec![],
            connected_address: None,
            alpn: None,
        };

        let parsed = url::Url::parse(&current_url).map_err(|e| {
            finalize_timing_error(
                &current_method,
                hop_display_url,
                "dns",
                false,
                format!("invalid URL: {e}"),
                timing.clone(),
                started,
                None,
            )
        })?;
        let scheme = parsed.scheme();
        if scheme != "http" && scheme != "https" {
            return Err(finalize_timing_error(
                &current_method,
                hop_display_url,
                "dns",
                false,
                format!("unsupported scheme \"{scheme}\""),
                timing,
                started,
                None,
            ));
        }
        let is_https = scheme == "https";
        let Some(host) = parsed.host_str() else {
            return Err(finalize_timing_error(
                &current_method,
                hop_display_url,
                "dns",
                false,
                "missing host in URL".into(),
                timing,
                started,
                None,
            ));
        };
        let port = parsed
            .port_or_known_default()
            .unwrap_or(if is_https { 443 } else { 80 });

        // Stage 1: DNS resolution (with dual-stack loopback pinning for localhost / *.<routing_tld>)
        let dns_start = Instant::now();
        let addrs: Vec<SocketAddr> = if is_loopback_pinned_host(host, &probe.routing_tld) {
            vec![
                SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
                SocketAddr::from((Ipv6Addr::LOCALHOST, port)),
            ]
        } else if let Ok(ip) = host.trim_matches(['[', ']']).parse::<IpAddr>() {
            vec![SocketAddr::new(ip, port)]
        } else {
            let Some(rem) = remaining_budget(deadline) else {
                return Err(finalize_timing_error(
                    &current_method,
                    hop_display_url,
                    "dns",
                    true,
                    "timeout".into(),
                    timing,
                    started,
                    None,
                ));
            };
            match tokio::time::timeout(rem, tokio::net::lookup_host((host, port))).await {
                Ok(Ok(iter)) => {
                    let list: Vec<SocketAddr> = iter.collect();
                    if list.is_empty() {
                        return Err(finalize_timing_error(
                            &current_method,
                            hop_display_url,
                            "dns",
                            false,
                            format!("no addresses resolved for {host}"),
                            timing,
                            started,
                            None,
                        ));
                    }
                    list
                }
                Ok(Err(e)) => {
                    return Err(finalize_timing_error(
                        &current_method,
                        hop_display_url,
                        "dns",
                        false,
                        e.to_string(),
                        timing,
                        started,
                        None,
                    ));
                }
                Err(_) => {
                    return Err(finalize_timing_error(
                        &current_method,
                        hop_display_url,
                        "dns",
                        true,
                        "DNS lookup timed out".into(),
                        timing,
                        started,
                        None,
                    ));
                }
            }
        };
        timing.dns_ms = Some(dns_start.elapsed().as_millis() as u64);
        timing.resolved_addresses = addrs.iter().take(8).map(ToString::to_string).collect();

        // Stage 2: TCP connect (trying each resolved address on immediate refusal)
        timing.reached_phase = "tcpConnect".into();
        let tcp_start = Instant::now();
        let mut last_tcp_err: Option<String> = None;
        let mut connected: Option<(TcpStream, SocketAddr)> = None;
        for (idx, addr) in addrs.iter().enumerate() {
            let Some(rem) = remaining_budget(deadline) else {
                return Err(finalize_timing_error(
                    &current_method,
                    hop_display_url,
                    "tcpConnect",
                    true,
                    "TCP connect timed out".into(),
                    timing,
                    started,
                    None,
                ));
            };
            // When multiple addresses exist (e.g. ::1 + 127.0.0.1), bound earlier attempts so
            // a blackholed address doesn't consume the entire budget before fallback.
            let left = (addrs.len() - idx) as u32;
            let attempt_budget = if left > 1 { rem / left } else { rem };
            match tokio::time::timeout(attempt_budget, TcpStream::connect(*addr)).await {
                Ok(Ok(stream)) => {
                    let _ = stream.set_nodelay(true);
                    connected = Some((stream, *addr));
                    break;
                }
                Ok(Err(e)) => {
                    last_tcp_err = Some(format!("{addr}: {e}"));
                }
                Err(_) => {
                    last_tcp_err = Some(format!("{addr}: timed out"));
                    if left == 1 {
                        return Err(finalize_timing_error(
                            &current_method,
                            hop_display_url,
                            "tcpConnect",
                            true,
                            "TCP connect timed out".into(),
                            timing,
                            started,
                            None,
                        ));
                    }
                }
            }
        }
        let Some((tcp_stream, peer_addr)) = connected else {
            return Err(finalize_timing_error(
                &current_method,
                hop_display_url,
                "tcpConnect",
                false,
                last_tcp_err.unwrap_or_else(|| "connection failed".into()),
                timing,
                started,
                None,
            ));
        };
        timing.tcp_connect_ms = Some(tcp_start.elapsed().as_millis() as u64);
        timing.connected_address = Some(peer_addr.to_string());

        // Validate headers explicitly so malformed header names/values never disappear silently.
        let mut validated_headers: Vec<(HeaderName, HeaderValue)> =
            Vec::with_capacity(active_headers.len());
        let mut custom_host_val: Option<String> = None;
        for (hk, hv) in &active_headers {
            let name = HeaderName::from_bytes(hk.as_bytes()).map_err(|e| {
                finalize_timing_error(
                    &current_method,
                    hop_display_url,
                    "ttfb",
                    false,
                    format!("invalid request header name \"{hk}\": {e}"),
                    timing.clone(),
                    started,
                    None,
                )
            })?;
            let val = HeaderValue::from_str(hv).map_err(|e| {
                finalize_timing_error(
                    &current_method,
                    hop_display_url,
                    "ttfb",
                    false,
                    format!("invalid request header value for \"{hk}\": {e}"),
                    timing.clone(),
                    started,
                    None,
                )
            })?;
            if name == http::header::HOST {
                custom_host_val = Some(hv.clone());
            }
            validated_headers.push((name, val));
        }

        // Build HTTP request helper (keeps HTTP/2 :authority aligned with any custom Host header)
        let method = Method::from_bytes(current_method.as_bytes()).unwrap_or(Method::GET);
        let path_and_query = match parsed.query() {
            Some(q) => format!("{}?{q}", parsed.path()),
            None => parsed.path().to_string(),
        };
        let default_host_val = match parsed.port() {
            Some(p) => format!("{host}:{p}"),
            None => host.to_string(),
        };
        let host_value = current_host_header.as_deref().unwrap_or(&default_host_val);
        let has_ct = active_headers
            .keys()
            .any(|k| k.eq_ignore_ascii_case("content-type"));
        let body_bytes = current_body
            .as_ref()
            .map(|b| Bytes::from(b.clone()))
            .unwrap_or_default();
        let build_req = |is_h2: bool| -> Result<Request<Full<Bytes>>, String> {
            let mut b = Request::builder().method(method.clone());
            if is_h2 {
                let authority = custom_host_val.as_deref().unwrap_or(host_value);
                b = b.uri(format!("https://{authority}{path_and_query}"));
            } else {
                b = b.uri(&path_and_query);
                if custom_host_val.is_none() {
                    b = b.header("host", host_value);
                }
            }
            b = b.header("user-agent", "runtree");
            for (name, val) in &validated_headers {
                if is_h2 && *name == http::header::HOST {
                    continue;
                }
                b = b.header(name.clone(), val.clone());
            }
            if current_body.is_some() && body_is_json && !has_ct {
                b = b.header("content-type", "application/json");
            }
            b.body(Full::new(body_bytes.clone()))
                .map_err(|e| e.to_string())
        };

        // Stage 3 (TLS if HTTPS) + Stage 4 (TTFB) + Stage 5 (Body read)
        let (status, resp_headers, resp_body) = if is_https {
            timing.reached_phase = "tlsHandshake".into();
            let tls_start = Instant::now();
            let Some(rem) = remaining_budget(deadline) else {
                return Err(finalize_timing_error(
                    &current_method,
                    hop_display_url,
                    "tlsHandshake",
                    true,
                    "TLS handshake timed out".into(),
                    timing,
                    started,
                    None,
                ));
            };
            let sni_host = current_host_header
                .as_deref()
                .and_then(|h| h.split(':').next())
                .unwrap_or(host);
            let server_name = rustls::pki_types::ServerName::try_from(sni_host.to_owned())
                .or_else(|_| rustls::pki_types::ServerName::try_from(peer_addr.ip().to_string()))
                .map_err(|e| {
                    finalize_timing_error(
                        &current_method,
                        hop_display_url,
                        "tlsHandshake",
                        false,
                        format!("invalid TLS server name: {e}"),
                        timing.clone(),
                        started,
                        None,
                    )
                })?;
            let connector = TlsConnector::from(probe_tls_config_for_peer(peer_addr.ip()).await);
            let tls_stream =
                match tokio::time::timeout(rem, connector.connect(server_name, tcp_stream)).await {
                    Ok(Ok(s)) => s,
                    Ok(Err(e)) => {
                        return Err(finalize_timing_error(
                            &current_method,
                            hop_display_url,
                            "tlsHandshake",
                            false,
                            e.to_string(),
                            timing,
                            started,
                            None,
                        ));
                    }
                    Err(_) => {
                        return Err(finalize_timing_error(
                            &current_method,
                            hop_display_url,
                            "tlsHandshake",
                            true,
                            "TLS handshake timed out".into(),
                            timing,
                            started,
                            None,
                        ));
                    }
                };
            timing.tls_handshake_ms = Some(tls_start.elapsed().as_millis() as u64);
            let alpn_is_h2 = tls_stream.get_ref().1.alpn_protocol() == Some(b"h2".as_slice());
            timing.alpn = Some(if alpn_is_h2 { "h2" } else { "http/1.1" }.into());

            let req = build_req(alpn_is_h2).map_err(|e| {
                finalize_timing_error(
                    &current_method,
                    hop_display_url,
                    "ttfb",
                    false,
                    format!("invalid HTTP request: {e}"),
                    timing.clone(),
                    started,
                    None,
                )
            })?;
            if alpn_is_h2 {
                send_hyper_h2(
                    tls_stream,
                    req,
                    deadline,
                    read_body && method != Method::HEAD,
                    &mut timing,
                    &current_method,
                    hop_display_url,
                    started,
                )
                .await
                .map_err(|mut err| {
                    if err.request_id.is_none() {
                        err.request_id = captured_request_id.clone();
                    }
                    err
                })?
            } else {
                send_hyper_h1(
                    tls_stream,
                    req,
                    deadline,
                    read_body && method != Method::HEAD,
                    &mut timing,
                    &current_method,
                    hop_display_url,
                    started,
                )
                .await
                .map_err(|mut err| {
                    if err.request_id.is_none() {
                        err.request_id = captured_request_id.clone();
                    }
                    err
                })?
            }
        } else {
            let req = build_req(false).map_err(|e| {
                let mut err = finalize_timing_error(
                    &current_method,
                    hop_display_url,
                    "ttfb",
                    false,
                    format!("invalid HTTP request: {e}"),
                    timing.clone(),
                    started,
                    None,
                );
                err.request_id = captured_request_id.clone();
                err
            })?;
            send_hyper_h1(
                tcp_stream,
                req,
                deadline,
                read_body && method != Method::HEAD,
                &mut timing,
                &current_method,
                hop_display_url,
                started,
            )
            .await
            .map_err(|mut err| {
                if err.request_id.is_none() {
                    err.request_id = captured_request_id.clone();
                }
                err
            })?
        };

        // Follow redirects with origin-aware header hygiene and an explicit hop limit.
        if matches!(status, 301 | 302 | 303 | 307 | 308)
            && let Some(loc) = resp_headers
                .get(http::header::LOCATION)
                .and_then(|v| v.to_str().ok())
            && let Ok(next_url) = parsed.join(loc)
        {
            if let Some(rid) = resp_headers
                .get("x-request-id")
                .and_then(|v| v.to_str().ok())
                .map(str::to_string)
            {
                captured_request_id = Some(rid);
            }
            if hops >= MAX_HTTP_REDIRECTS {
                let mut err = finalize_timing_error(
                    &current_method,
                    hop_display_url,
                    "ttfb",
                    false,
                    format!("too many redirects (exceeded {MAX_HTTP_REDIRECTS})"),
                    timing,
                    started,
                    Some(status),
                );
                err.request_id = captured_request_id;
                return Err(err);
            }
            let raw_next = next_url.to_string();
            let (rewritten_next, next_parsed, same_origin, next_host_header) =
                if let Some((rw_url, rw_host, _)) = apply_loopback_rewrite(
                    &raw_next,
                    &probe.loopback_rewrites,
                    probe.preferred_host.as_deref(),
                ) {
                    let np = url::Url::parse(&rw_url).unwrap_or(next_url);
                    let same = parsed.scheme() == np.scheme()
                        && parsed.host_str() == np.host_str()
                        && parsed.port_or_known_default() == np.port_or_known_default()
                        && current_host_header == rw_host;
                    (rw_url, np, same, rw_host)
                } else {
                    let same = parsed.scheme() == next_url.scheme()
                        && parsed.host_str() == next_url.host_str()
                        && parsed.port_or_known_default() == next_url.port_or_known_default();
                    let next_host = if same {
                        current_host_header.clone()
                    } else {
                        None
                    };
                    (raw_next, next_url, same, next_host)
                };
            let _ = next_parsed;
            if !same_origin {
                current_host_header = next_host_header;
                active_headers.retain(|k, _| {
                    !k.eq_ignore_ascii_case("authorization")
                        && !k.eq_ignore_ascii_case("proxy-authorization")
                        && !k.eq_ignore_ascii_case("cookie")
                        && !k.eq_ignore_ascii_case("host")
                        && !k.eq_ignore_ascii_case(crate::proxy::PROBE_HEADER)
                });
            }
            hops += 1;
            current_url = rewritten_next;
            let rewrite_to_get = (status == 303
                && !matches!(current_method.as_str(), "GET" | "HEAD"))
                || (matches!(status, 301 | 302) && current_method == "POST");
            if rewrite_to_get {
                current_method = "GET".into();
                current_body = None;
                active_headers.retain(|k, _| {
                    !k.eq_ignore_ascii_case("content-length")
                        && !k.eq_ignore_ascii_case("content-type")
                });
            }
            continue;
        }

        if let Some(rid) = resp_headers
            .get("x-request-id")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string)
        {
            captured_request_id = Some(rid);
        }
        timing.total_ms = started.elapsed().as_millis() as u64;
        timing.reached_phase = "complete".into();
        return Ok(StagedHttpResponse {
            status,
            headers: resp_headers,
            body: resp_body,
            timing,
            request_id: captured_request_id,
        });
    }
}

struct AbortOnDrop(tokio::task::JoinHandle<()>);
impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[allow(clippy::too_many_arguments)]
async fn read_hyper_response(
    resp: http::Response<hyper::body::Incoming>,
    deadline: tokio::time::Instant,
    read_body: bool,
    timing: &mut HttpProbeTiming,
    method: &str,
    display_url: &str,
    started: Instant,
) -> Result<(u16, HeaderMap, String), StagedHttpError> {
    let status = resp.status().as_u16();
    let headers = resp.headers().clone();
    let resp_request_id = headers
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let is_redirect = matches!(status, 301 | 302 | 303 | 307 | 308)
        && headers.contains_key(http::header::LOCATION);
    let body = if read_body && !is_redirect {
        timing.reached_phase = "bodyRead".into();
        let body_start = Instant::now();
        let mut incoming = resp.into_body();
        let mut buf = Vec::new();
        loop {
            let Some(rem) = remaining_budget(deadline) else {
                let mut err = finalize_timing_error(
                    method,
                    display_url,
                    "bodyRead",
                    true,
                    "reading response body timed out".into(),
                    timing.clone(),
                    started,
                    Some(status),
                );
                err.request_id = resp_request_id;
                return Err(err);
            };
            match tokio::time::timeout(rem, incoming.frame()).await {
                Ok(Some(Ok(frame))) => {
                    if let Some(data) = frame.data_ref() {
                        if buf.len().saturating_add(data.len()) > MAX_CAPTURED_OUTPUT_BYTES {
                            let mut err = finalize_timing_error(
                                method,
                                display_url,
                                "bodyRead",
                                false,
                                format!(
                                    "response body exceeded {MAX_CAPTURED_OUTPUT_BYTES}-byte probe limit"
                                ),
                                timing.clone(),
                                started,
                                Some(status),
                            );
                            err.request_id = resp_request_id;
                            return Err(err);
                        }
                        buf.extend_from_slice(data);
                    }
                }
                Ok(Some(Err(e))) => {
                    let mut err = finalize_timing_error(
                        method,
                        display_url,
                        "bodyRead",
                        false,
                        e.to_string(),
                        timing.clone(),
                        started,
                        Some(status),
                    );
                    err.request_id = resp_request_id;
                    return Err(err);
                }
                Ok(None) => break,
                Err(_) => {
                    let mut err = finalize_timing_error(
                        method,
                        display_url,
                        "bodyRead",
                        true,
                        "reading response body timed out".into(),
                        timing.clone(),
                        started,
                        Some(status),
                    );
                    err.request_id = resp_request_id;
                    return Err(err);
                }
            }
        }
        timing.body_read_ms = Some(body_start.elapsed().as_millis() as u64);
        String::from_utf8_lossy(&buf).into_owned()
    } else {
        String::new()
    };
    Ok((status, headers, body))
}

#[allow(clippy::too_many_arguments)]
async fn send_hyper_h1<S>(
    stream: S,
    req: Request<Full<Bytes>>,
    deadline: tokio::time::Instant,
    read_body: bool,
    timing: &mut HttpProbeTiming,
    method: &str,
    display_url: &str,
    started: Instant,
) -> Result<(u16, HeaderMap, String), StagedHttpError>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    timing.reached_phase = "ttfb".into();
    let ttfb_start = Instant::now();
    let Some(rem) = remaining_budget(deadline) else {
        return Err(finalize_timing_error(
            method,
            display_url,
            "ttfb",
            true,
            "HTTP request timed out".into(),
            timing.clone(),
            started,
            None,
        ));
    };
    let (mut sender, conn) = match tokio::time::timeout(
        rem,
        hyper::client::conn::http1::handshake(TokioIo::new(stream)),
    )
    .await
    {
        Ok(Ok(pair)) => pair,
        Ok(Err(e)) => {
            return Err(finalize_timing_error(
                method,
                display_url,
                "ttfb",
                false,
                e.to_string(),
                timing.clone(),
                started,
                None,
            ));
        }
        Err(_) => {
            return Err(finalize_timing_error(
                method,
                display_url,
                "ttfb",
                true,
                "HTTP handshake timed out".into(),
                timing.clone(),
                started,
                None,
            ));
        }
    };
    let _driver = AbortOnDrop(tokio::spawn(async move {
        let _ = conn.await;
    }));
    let Some(rem) = remaining_budget(deadline) else {
        return Err(finalize_timing_error(
            method,
            display_url,
            "ttfb",
            true,
            "HTTP request timed out".into(),
            timing.clone(),
            started,
            None,
        ));
    };
    let resp = match tokio::time::timeout(rem, sender.send_request(req)).await {
        Ok(Ok(r)) => r,
        Ok(Err(e)) => {
            return Err(finalize_timing_error(
                method,
                display_url,
                "ttfb",
                false,
                e.to_string(),
                timing.clone(),
                started,
                None,
            ));
        }
        Err(_) => {
            return Err(finalize_timing_error(
                method,
                display_url,
                "ttfb",
                true,
                "waiting for response headers timed out".into(),
                timing.clone(),
                started,
                None,
            ));
        }
    };
    timing.ttfb_ms = Some(ttfb_start.elapsed().as_millis() as u64);
    read_hyper_response(
        resp,
        deadline,
        read_body,
        timing,
        method,
        display_url,
        started,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn send_hyper_h2<S>(
    stream: S,
    req: Request<Full<Bytes>>,
    deadline: tokio::time::Instant,
    read_body: bool,
    timing: &mut HttpProbeTiming,
    method: &str,
    display_url: &str,
    started: Instant,
) -> Result<(u16, HeaderMap, String), StagedHttpError>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    timing.reached_phase = "ttfb".into();
    let ttfb_start = Instant::now();
    let Some(rem) = remaining_budget(deadline) else {
        return Err(finalize_timing_error(
            method,
            display_url,
            "ttfb",
            true,
            "HTTP/2 request timed out".into(),
            timing.clone(),
            started,
            None,
        ));
    };
    let (mut sender, conn) = match tokio::time::timeout(
        rem,
        hyper::client::conn::http2::handshake(TokioExecutor::new(), TokioIo::new(stream)),
    )
    .await
    {
        Ok(Ok(pair)) => pair,
        Ok(Err(e)) => {
            return Err(finalize_timing_error(
                method,
                display_url,
                "ttfb",
                false,
                e.to_string(),
                timing.clone(),
                started,
                None,
            ));
        }
        Err(_) => {
            return Err(finalize_timing_error(
                method,
                display_url,
                "ttfb",
                true,
                "HTTP/2 handshake timed out".into(),
                timing.clone(),
                started,
                None,
            ));
        }
    };
    let _driver = AbortOnDrop(tokio::spawn(async move {
        let _ = conn.await;
    }));
    let Some(rem) = remaining_budget(deadline) else {
        return Err(finalize_timing_error(
            method,
            display_url,
            "ttfb",
            true,
            "HTTP/2 request timed out".into(),
            timing.clone(),
            started,
            None,
        ));
    };
    let resp = match tokio::time::timeout(rem, sender.send_request(req)).await {
        Ok(Ok(r)) => r,
        Ok(Err(e)) => {
            return Err(finalize_timing_error(
                method,
                display_url,
                "ttfb",
                false,
                e.to_string(),
                timing.clone(),
                started,
                None,
            ));
        }
        Err(_) => {
            return Err(finalize_timing_error(
                method,
                display_url,
                "ttfb",
                true,
                "waiting for HTTP/2 response headers timed out".into(),
                timing.clone(),
                started,
                None,
            ));
        }
    };
    timing.ttfb_ms = Some(ttfb_start.elapsed().as_millis() as u64);
    read_hyper_response(
        resp,
        deadline,
        read_body,
        timing,
        method,
        display_url,
        started,
    )
    .await
}

fn host_header_matches_hostname(host_header: Option<&str>, preferred_host: &str) -> bool {
    let Some(hdr) = host_header else {
        return false;
    };
    let bare = if let Some(rest) = hdr.strip_prefix('[') {
        rest.split(']').next().unwrap_or(hdr)
    } else {
        hdr.split(':').next().unwrap_or(hdr)
    };
    bare.eq_ignore_ascii_case(preferred_host)
}

fn apply_loopback_rewrite(
    raw_url: &str,
    rewrites: &[runtree_protocol::LoopbackRewrite],
    preferred_host: Option<&str>,
) -> Option<(String, Option<String>, bool)> {
    let parsed_raw = url::Url::parse(raw_url).ok()?;
    let raw_scheme = parsed_raw.scheme();
    let raw_host = parsed_raw.host_str()?;
    let raw_port = parsed_raw.port_or_known_default();
    let raw_path = parsed_raw.path();

    let mut best: Option<(&runtree_protocol::LoopbackRewrite, usize, bool, String)> = None;
    for rw in rewrites {
        let origin_str = rw.public_origin.trim_end_matches('/');
        if origin_str.is_empty() {
            continue;
        }
        let Ok(parsed_origin) = url::Url::parse(origin_str) else {
            continue;
        };
        if !parsed_origin.scheme().eq_ignore_ascii_case(raw_scheme)
            || parsed_origin.port_or_known_default() != raw_port
            || parsed_origin
                .host_str()
                .is_none_or(|h| !h.eq_ignore_ascii_case(raw_host))
        {
            continue;
        }
        let origin_path = parsed_origin.path().trim_end_matches('/');
        let rest_path = if origin_path.is_empty() {
            raw_path
        } else if let Some(rest) = raw_path.strip_prefix(origin_path)
            && (rest.is_empty() || rest.starts_with('/'))
        {
            if rest.is_empty() { "/" } else { rest }
        } else {
            continue;
        };

        let mut path_and_query = rest_path.to_string();
        if let Some(q) = parsed_raw.query() {
            path_and_query.push('?');
            path_and_query.push_str(q);
        }
        let prefix_len = origin_path.len();
        let host_pref = preferred_host
            .is_some_and(|ph| host_header_matches_hostname(rw.host_header.as_deref(), ph));
        let replace = match &best {
            None => true,
            Some((_, prev_len, prev_pref, _)) => (prefix_len, host_pref) > (*prev_len, *prev_pref),
        };
        if replace {
            best = Some((rw, prefix_len, host_pref, path_and_query));
        }
    }
    let (rw, _, _, path_and_query) = best?;
    let path_part = if path_and_query.is_empty() {
        "/"
    } else {
        path_and_query.as_str()
    };
    let target_url = format!(
        "{}://localhost:{}{path_part}",
        rw.local_scheme, rw.local_port
    );
    Some((target_url, rw.host_header.clone(), rw.is_local_proxy))
}

/// Builds a container-safe HTTP readiness/health/verify probe specification:
/// 1. When the URL targets any service's public preview origin (`loopback_rewrites`, covering
///    both proxy and `{port}` direct modes), routes directly to `localhost:<local_port>` (which
///    pins DNS to `[127.0.0.1, ::1]` for IPv4+IPv6 loopback fallback) with the local `Host`
///    header so probes never leave the sandbox or hit external auth gates.
/// 2. When the URL targets `*.localhost` or `*.<routing_tld>`, pins DNS directly to loopback
///    so minimal Linux containers without `systemd-resolved` never fail `getaddrinfo`.
fn build_container_safe_http_probe(
    raw_url: &str,
    loopback_rewrites: &[runtree_protocol::LoopbackRewrite],
    proxy_port: Option<u16>,
    proxy_https: bool,
    routing_tld: &str,
    timeout: Duration,
) -> PreparedHttpProbe {
    build_container_safe_http_probe_with_host(
        raw_url,
        loopback_rewrites,
        None,
        proxy_port,
        proxy_https,
        routing_tld,
        timeout,
    )
}

fn build_container_safe_http_probe_with_host(
    raw_url: &str,
    loopback_rewrites: &[runtree_protocol::LoopbackRewrite],
    preferred_host: Option<&str>,
    proxy_port: Option<u16>,
    proxy_https: bool,
    routing_tld: &str,
    timeout: Duration,
) -> PreparedHttpProbe {
    let (target_url, host_header, rewritten_is_proxy) =
        if let Some((rw_url, rw_host, rw_is_proxy)) =
            apply_loopback_rewrite(raw_url, loopback_rewrites, preferred_host)
        {
            (rw_url, rw_host, rw_is_proxy)
        } else {
            (raw_url.to_string(), None, false)
        };

    let expected_scheme = if proxy_https { "https" } else { "http" };
    let is_local_proxy = rewritten_is_proxy
        || proxy_port.is_some_and(|pp| {
            url::Url::parse(&target_url).ok().is_some_and(|u| {
                let scheme_ok = u.scheme() == expected_scheme;
                let port_ok = u.port_or_known_default() == Some(pp);
                let host_ok = u.host_str().is_some_and(|h| {
                    let hl = h.to_ascii_lowercase();
                    hl == "localhost"
                        || hl == "127.0.0.1"
                        || hl == "[::1]"
                        || hl == "::1"
                        || hl.ends_with(".localhost")
                        || (!routing_tld.is_empty()
                            && (hl == routing_tld.to_ascii_lowercase()
                                || hl.ends_with(&format!(".{}", routing_tld.to_ascii_lowercase()))))
                });
                scheme_ok && port_ok && host_ok
            })
        });

    PreparedHttpProbe {
        url: target_url,
        host_header,
        preferred_host: preferred_host.map(str::to_string),
        routing_tld: routing_tld.to_string(),
        timeout,
        is_local_proxy,
        loopback_rewrites: loopback_rewrites.to_vec(),
    }
}

fn build_http_probe(ctx: &ReadyProbeContext<'_>) -> Option<PreparedHttpProbe> {
    let raw_url = ctx.ready.http.as_deref()?;
    let per_probe_ms = ctx
        .ready
        .interval_ms
        .max(5_000)
        .min(ctx.ready.timeout_ms.max(200));
    Some(build_container_safe_http_probe_with_host(
        raw_url,
        ctx.loopback_rewrites,
        ctx.route_hostname,
        ctx.proxy_port,
        ctx.proxy_https,
        ctx.routing_tld,
        Duration::from_millis(per_probe_ms),
    ))
}

/// Scans recent service logs for bound HTTP/HTTPS ports (`http(s)://localhost:<port>`,
/// `127.0.0.1`, `0.0.0.0`, `[::1]`, or custom dev hostnames like `https://local.example.io:8080`)
/// as a fallback wrong-port signal when OS process-tree socket probing misses a re-parented child
/// or runs under sandbox restrictions.
pub fn extract_localhost_ports_from_logs(logs: &str) -> Vec<u16> {
    extract_bound_ports_from_logs(logs, None)
}

/// Variant of `extract_localhost_ports_from_logs` that also recognizes a service's custom
/// `route_hostname` (e.g. `local.example.test`) in addition to loopback addresses.
pub fn extract_bound_ports_from_logs(logs: &str, route_hostname: Option<&str>) -> Vec<u16> {
    let mut prefixes: Vec<String> = vec![
        "http://localhost:".into(),
        "https://localhost:".into(),
        "http://127.0.0.1:".into(),
        "https://127.0.0.1:".into(),
        "http://0.0.0.0:".into(),
        "https://0.0.0.0:".into(),
        "http://[::1]:".into(),
        "https://[::1]:".into(),
    ];
    if let Some(host) = route_hostname {
        let h = host.trim().to_ascii_lowercase();
        if !h.is_empty() && h != "localhost" && h != "127.0.0.1" {
            prefixes.push(format!("http://{h}:"));
            prefixes.push(format!("https://{h}:"));
        }
    }
    let lower = logs.to_ascii_lowercase();
    let mut ports = Vec::new();
    for prefix in &prefixes {
        let mut search_from = 0usize;
        while let Some(rel) = lower[search_from..].find(prefix.as_str()) {
            let start = search_from + rel + prefix.len();
            let digits: String = lower[start..]
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            if let Ok(p) = digits.parse::<u16>()
                && p > 0
                && !ports.contains(&p)
            {
                ports.push(p);
            }
            search_from = start;
        }
    }
    ports
}

/// Waits for a service's `ready` probe(s) (TCP, HTTP, and/or shell `command`) to succeed
/// while simultaneously watching the daemon's live event stream so an early process crash
/// fails fast in <100ms with `SERVICE_EXITED` (exit code 7) and scrubbed `recentLogs` inline.
/// On timeout (`exit 6`), inspects the runner's process tree for listening ports that differ
/// from `allocated_port` to provide an immediate "wrong port" hint.
pub async fn wait_for_service_ready(ctx: &ReadyProbeContext<'_>) -> RuntreeResult<()> {
    let mut sub = DaemonClient::connect_or_spawn().await?;
    // Subscribe in status-only mode so high-volume boot logs (`PaneOutput`) never flood the socket
    // or prematurely wake the readiness probe loop.
    if let Some(id) = ctx.runner_pane_id {
        sub.subscribe_status_only(vec![id.to_string()]).await?;
    }

    // Check immediately in case the process already crashed before subscribe completed
    let mut query = DaemonClient::connect_or_spawn().await?;
    let mut known_pid = ctx.runner_pid;
    if let Some(id) = ctx.runner_pane_id {
        let panes = query.list_panes().await?;
        if let Some(p) = panes.iter().find(|p| p.pane_id == id) {
            if known_pid.is_none() {
                known_pid = p.pid;
            }
            if !p.running {
                return Err(
                    build_early_exit_error(ctx.service_id, id, p.exit_code, &mut query).await,
                );
            }
        }
    }

    let mut prepared_http = build_http_probe(ctx);
    let max_http_attempt = Duration::from_millis(ctx.ready.interval_ms.max(5_000));

    const MAX_READY_TIMEOUT_MS: u64 = 365 * 24 * 60 * 60 * 1000;
    let deadline = tokio::time::Instant::now()
        .checked_add(Duration::from_millis(
            ctx.ready.timeout_ms.min(MAX_READY_TIMEOUT_MS),
        ))
        .unwrap_or_else(tokio::time::Instant::now);
    let interval = Duration::from_millis(ctx.ready.interval_ms.max(100));
    let mut sub_alive = ctx.runner_pane_id.is_some();

    loop {
        if let Some(ref mut probe) = prepared_http {
            let rem = remaining_budget(deadline).unwrap_or(Duration::from_millis(100));
            probe.timeout = max_http_attempt.min(rem.max(Duration::from_millis(100)));
        }
        let last_failure = match check_probe_once(
            ctx.ready,
            ctx.cwd,
            ctx.env,
            ctx.sensitive,
            prepared_http.as_ref(),
            Duration::from_secs(5),
            false,
        )
        .await
        {
            Ok(()) => return Ok(()),
            Err(reason) => reason,
        };

        let now = tokio::time::Instant::now();
        if now >= deadline {
            let mut hint = format!(
                "Last readiness probe failed: {last_failure}. Review the probe settings and available startup output."
            );
            let mut err = RuntreeError::new(
                "SERVICE_READY_TIMEOUT",
                format!(
                    "Service \"{}\" did not become ready within {}ms",
                    ctx.service_id, ctx.ready.timeout_ms
                ),
                ExitCode::ReadyTimeout,
            )
            .with_detail("service", serde_json::json!(ctx.service_id))
            .with_detail("phase", "readiness".into())
            .with_detail("lastFailure", serde_json::json!(last_failure));

            if let Some(id) = ctx.runner_pane_id
                && let Some(logs) = query.recent_logs(id, FAILURE_LINES).await
            {
                let recent = logs.recent_logs.join("\n");
                let mentioned = extract_bound_ports_from_logs(&recent, ctx.route_hostname);
                if !mentioned.is_empty() {
                    err = err.with_detail("portsMentionedInLogs", serde_json::json!(mentioned));
                }
                err = err
                    .with_detail("recentLogs", recent.into())
                    .with_detail("logsTruncated", logs.logs_truncated.into());
            }
            if let Some(expected_port) = ctx.allocated_port {
                let (listening_ports, matching_bind_addrs) = if let Some(pid) = known_pid {
                    tokio::task::spawn_blocking(move || {
                        let snap = SystemProcessSnapshot::capture();
                        let sockets = snap.find_listening_sockets_for_tree(pid);
                        let ports: std::collections::BTreeSet<u16> =
                            sockets.iter().map(|s| s.port).collect();
                        let binds: std::collections::BTreeSet<String> = sockets
                            .iter()
                            .filter(|s| s.port == expected_port)
                            .filter_map(|s| s.bind_addr.clone())
                            .collect();
                        (
                            ports.into_iter().collect::<Vec<_>>(),
                            binds.into_iter().collect::<Vec<_>>(),
                        )
                    })
                    .await
                    .unwrap_or_default()
                } else {
                    Default::default()
                };
                err = err.with_detail("allocatedPort", serde_json::json!(expected_port));
                if !listening_ports.is_empty() {
                    err = err.with_detail("listeningPorts", serde_json::json!(listening_ports));
                    hint = ready_timeout_hint(
                        &last_failure,
                        Some(expected_port),
                        &listening_ports,
                        &matching_bind_addrs,
                    );
                }
            }

            return Err(err.with_hint(hint));
        }

        // Pin `sleep_until(next_probe_at)` across the inner select loop so unrelated push events
        // NEVER cancel the sleep and daemon EOF NEVER causes a 100% CPU busy-spin!
        let next_probe_at = now + interval.min(deadline.saturating_duration_since(now));
        let sleep = tokio::time::sleep_until(next_probe_at);
        tokio::pin!(sleep);
        loop {
            tokio::select! {
                _ = &mut sleep => {
                    break;
                }
                ev = sub.next_event(), if sub_alive => {
                    match ev {
                        Ok(Some(RpcPushEvent::PaneStatus { pane_id, running: false, exit_code, .. }))
                            if Some(pane_id.as_str()) == ctx.runner_pane_id =>
                        {
                            return Err(build_early_exit_error(
                                ctx.service_id,
                                &pane_id,
                                exit_code,
                                &mut query,
                            )
                            .await);
                        }
                        Ok(Some(_)) => {
                            // Unrelated event — keep sleeping until `next_probe_at`.
                        }
                        Ok(None) | Err(_) => {
                            // Subscription stream ended — disable branch so we never busy-spin.
                            sub_alive = false;
                        }
                    }
                }
            }
        }
    }
}

pub(crate) async fn build_early_exit_error(
    service_id: &str,
    runner_pane_id: &str,
    exit_code: Option<i32>,
    client: &mut DaemonClient,
) -> RuntreeError {
    // The daemon drains the PTY reader before publishing an exit.
    let recent = client.recent_logs(runner_pane_id, FAILURE_LINES).await;
    let code_label = exit_code
        .map(|c| c.to_string())
        .unwrap_or_else(|| "unknown".into());
    let hint = if matches!(exit_code, Some(126 | 127)) {
        "Check executable permissions and PATH. Run `runtree doctor --services --select service=environment --json` with the same selections."
    } else {
        "Review the startup output and service command, correct the cause and retry."
    };
    RuntreeError::new(
        "SERVICE_EXITED",
        format!("Service \"{service_id}\" exited during startup with status {code_label}"),
        ExitCode::ServiceExited,
    )
    .with_hint(hint)
    .with_detail("service", serde_json::json!(service_id))
    .with_detail("phase", "startup".into())
    .with_detail("processExitCode", serde_json::json!(exit_code))
    .with_detail(
        "recentLogs",
        serde_json::json!(recent.as_ref().map(|l| l.recent_logs.join("\n"))),
    )
    .with_detail(
        "logsTruncated",
        recent.is_some_and(|l| l.logs_truncated).into(),
    )
}

fn ready_timeout_hint(
    last_failure: &str,
    expected_port: Option<u16>,
    listening_ports: &[u16],
    matching_bind_addrs: &[String],
) -> String {
    if let Some(expected_port) = expected_port
        && !listening_ports.is_empty()
    {
        if !listening_ports.contains(&expected_port) {
            let ports_str = listening_ports
                .iter()
                .map(u16::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            return format!(
                "Listening on port(s) {ports_str} (e.g. localhost:{}) instead of allocated port {expected_port} — app may ignore $PORT / --port. Configure it to read $PORT (or set `route.portVar`), or declare fixed `route.appPort: {}`.",
                listening_ports[0], listening_ports[0]
            );
        }
        let bind_note = if matching_bind_addrs.is_empty() {
            String::new()
        } else {
            format!(" ({})", matching_bind_addrs.join(", "))
        };
        return format!(
            "Process is listening on port {expected_port}{bind_note}, but the readiness probe failed: {last_failure}. Check for an IPv4/IPv6 loopback address-family mismatch (for example `127.0.0.1` vs `[::1]`) or a probe path, status, or protocol mismatch."
        );
    }
    format!(
        "Last readiness probe failed: {last_failure}. Review the probe settings and available startup output."
    )
}

async fn resolve_tcp_probe_addrs(
    addr: &str,
    deadline: tokio::time::Instant,
) -> Result<Vec<SocketAddr>, String> {
    if let Ok(sock_addr) = addr.parse::<SocketAddr>() {
        return Ok(vec![sock_addr]);
    }
    if let Some((raw_host, raw_port)) = addr.rsplit_once(':')
        && let Ok(port) = raw_port.parse::<u16>()
    {
        let host = raw_host.trim().trim_matches(['[', ']']);
        let lower = host.to_ascii_lowercase();
        if lower == "localhost" || lower.ends_with(".localhost") {
            return Ok(vec![
                SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
                SocketAddr::from((Ipv6Addr::LOCALHOST, port)),
            ]);
        }
    }
    let Some(rem) = remaining_budget(deadline) else {
        return Err(format!("TCP connect {addr} timed out"));
    };
    match tokio::time::timeout(rem, tokio::net::lookup_host(addr)).await {
        Ok(Ok(iter)) => {
            let mut addrs = Vec::new();
            for sock in iter {
                if !addrs.contains(&sock) {
                    addrs.push(sock);
                }
            }
            if addrs.is_empty() {
                Err(format!("TCP connect {addr} failed: no addresses resolved"))
            } else {
                Ok(addrs)
            }
        }
        Ok(Err(e)) => Err(format!("TCP connect {addr} failed: {e}")),
        Err(_) => Err(format!("TCP connect {addr} timed out")),
    }
}

/// Connects to `addr` over TCP and optionally sends a payload (`tcpSend`) and/or
/// asserts a substring in the server's response/greeting banner (`tcpExpect`).
pub async fn check_tcp_ready_probe(
    addr: &str,
    send: Option<&str>,
    expect: Option<&str>,
) -> Result<(), String> {
    check_tcp_ready_probe_with_redaction(addr, send, expect, &SensitiveValues::default()).await
}

async fn check_tcp_ready_probe_with_redaction(
    addr: &str,
    send: Option<&str>,
    expect: Option<&str>,
    sensitive: &SensitiveValues,
) -> Result<(), String> {
    let connect_deadline = tokio::time::Instant::now() + Duration::from_millis(800);
    let addrs = resolve_tcp_probe_addrs(addr, connect_deadline).await?;
    let mut connected: Option<TcpStream> = None;
    let mut last_err: Option<String> = None;
    let mut all_timed_out = true;

    for (idx, sock_addr) in addrs.iter().enumerate() {
        let Some(rem) = remaining_budget(connect_deadline) else {
            last_err = Some(format!("{sock_addr}: timed out"));
            break;
        };
        let left = (addrs.len() - idx) as u32;
        let attempt_budget = if left > 1 { rem / left } else { rem };
        match tokio::time::timeout(attempt_budget, TcpStream::connect(*sock_addr)).await {
            Ok(Ok(s)) => {
                connected = Some(s);
                break;
            }
            Ok(Err(e)) => {
                all_timed_out = false;
                last_err = Some(if addrs.len() == 1 {
                    e.to_string()
                } else {
                    format!("{sock_addr}: {e}")
                });
            }
            Err(_) => {
                last_err = Some(format!("{sock_addr}: timed out"));
            }
        }
    }

    let mut stream = match connected {
        Some(s) => s,
        None if all_timed_out => return Err(format!("TCP connect {addr} timed out")),
        None => {
            return Err(format!(
                "TCP connect {addr} failed: {}",
                last_err.unwrap_or_else(|| "connection failed".into())
            ));
        }
    };

    if let Some(payload) = send {
        match tokio::time::timeout(Duration::from_millis(1000), async {
            stream.write_all(payload.as_bytes()).await?;
            stream.flush().await
        })
        .await
        {
            Ok(Ok(())) => {}
            Ok(Err(e)) => return Err(format!("TCP write to {addr} failed: {e}")),
            Err(_) => return Err(format!("TCP write to {addr} timed out")),
        }
    }

    if let Some(expected) = expect {
        let mut collected = Vec::with_capacity(512);
        let mut buf = [0u8; 1024];
        let deadline = tokio::time::Instant::now() + Duration::from_millis(1500);
        loop {
            let now = tokio::time::Instant::now();
            if now >= deadline {
                break;
            }
            let remaining = deadline.saturating_duration_since(now);
            match tokio::time::timeout(remaining, stream.read(&mut buf)).await {
                Ok(Ok(0)) => break,
                Ok(Ok(n)) => {
                    collected.extend_from_slice(&buf[..n]);
                    let text = String::from_utf8_lossy(&collected);
                    if text.contains(expected) {
                        return Ok(());
                    }
                    if collected.len() >= 4096 {
                        break;
                    }
                }
                Ok(Err(e)) => return Err(format!("TCP read from {addr} failed: {e}")),
                Err(_) => break,
            }
        }
        let text = String::from_utf8_lossy(&collected);
        if text.contains(expected) {
            return Ok(());
        }
        let expected_display = sensitive.redact(expected);
        let snippet: String = sensitive.redact(text.trim()).chars().take(120).collect();
        return Err(if snippet.is_empty() {
            format!("TCP {addr} returned no response matching \"{expected_display}\"")
        } else {
            format!(
                "TCP {addr} response did not contain \"{expected_display}\" (got: \"{snippet}\")"
            )
        });
    }

    Ok(())
}

/// Executes a single continuous post-start health check (`tcp`, `http`, and/or `command`),
/// honoring `health.timeout_ms` across all probe types and returning a scrubbed error reason on failure.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn run_health_probe_once(
    health: &ResolvedHealthCheck,
    cwd: &str,
    env: &BTreeMap<String, String>,
    sensitive: &SensitiveValues,
    route_hostname: Option<&str>,
    proxy_port: Option<u16>,
    proxy_https: bool,
    routing_tld: &str,
) -> Result<(), String> {
    let timeout = Duration::from_millis(health.timeout_ms.max(200));
    let ready_view = health.as_ready_probe();
    let prepared_http = health.http.as_deref().map(|raw_url| {
        build_container_safe_http_probe_with_host(
            raw_url,
            &health.loopback_rewrites,
            route_hostname,
            proxy_port,
            proxy_https,
            routing_tld,
            timeout,
        )
    });
    match tokio::time::timeout(
        timeout + Duration::from_millis(500),
        check_probe_once(
            &ready_view,
            cwd,
            env,
            sensitive,
            prepared_http.as_ref(),
            timeout,
            true,
        ),
    )
    .await
    {
        Ok(Ok(())) => Ok(()),
        Ok(Err(reason)) => Err(sensitive.redact(&reason)),
        Err(_) => Err(format!(
            "Health probe timed out after {}ms",
            health.timeout_ms
        )),
    }
}

async fn check_probe_once(
    ready: &ResolvedReadyCheck,
    cwd: &str,
    env: &BTreeMap<String, String>,
    sensitive: &SensitiveValues,
    prepared_http: Option<&PreparedHttpProbe>,
    command_timeout: Duration,
    in_daemon: bool,
) -> Result<(), String> {
    let mut ran_any = false;

    if let Some(ref tcp_target) = ready.tcp {
        ran_any = true;
        check_tcp_ready_probe_with_redaction(
            tcp_target,
            ready.tcp_send.as_deref(),
            ready.tcp_expect.as_deref(),
            sensitive,
        )
        .await?;
    }

    if ready.http.is_some() {
        ran_any = true;
        let probe =
            prepared_http.ok_or_else(|| "Failed initializing HTTP readiness probe".to_string())?;
        let needs_body = !ready.body_contains.is_empty()
            || !ready.body_not_contains.is_empty()
            || !ready.json.is_empty();
        let mut probe_headers = ready.headers.clone();
        if probe.is_local_proxy {
            probe_headers.insert(
                crate::proxy::PROBE_HEADER.to_string(),
                if in_daemon { "health" } else { "ready" }.to_string(),
            );
        }
        let resp = execute_staged_http_probe(
            probe,
            ready.http.as_deref().unwrap_or(&probe.url),
            "GET",
            &probe_headers,
            None,
            false,
            needs_body,
            sensitive,
        )
        .await
        .map_err(|e| sensitive.redact(&e.message))?;
        evaluate_http_assertions(
            resp.status,
            ready.status,
            &resp.headers,
            &ready.response_headers,
            &resp.body,
            &ready.body_contains,
            &ready.body_not_contains,
            &ready.json,
        )
        .map_err(|e| sensitive.redact(&e.message))?;
    }

    if let Some(ref cmd_str) = ready.command {
        ran_any = true;
        let effective_cwd = ready.cwd.as_deref().unwrap_or(cwd);
        let effective_env = ready.command_env.as_ref().unwrap_or(env);
        run_probe_command(
            cmd_str,
            ready.shell.as_deref(),
            effective_cwd,
            effective_env,
            command_timeout,
            in_daemon,
            sensitive,
        )
        .await
        .map_err(|e| {
            sensitive
                .redact(&e.message)
                .chars()
                .take(256)
                .collect::<String>()
        })?;
    }

    if ran_any {
        Ok(())
    } else {
        Err("No readiness probe configured".to_string())
    }
}

/// Append exactly one argument (inline source or file path) to the specified argv.
pub fn build_interpreter_command(shell: Option<&str>, script: &str) -> RuntreeResult<Command> {
    let tokens = runtree_core::command::tokenize_simple_command(shell.unwrap_or("/bin/sh -c"))
        .filter(|argv| argv.first().is_some_and(|bin| !bin.is_empty()))
        .ok_or_else(|| {
            RuntreeError::new(
                "INVALID_INTERPRETER",
                "Expected an executable and arguments with balanced quotes.",
                ExitCode::InvalidArgs,
            )
            .with_hint(
                "For inline shell scripts use `shell: sh -c`. For script files use `shell: sh`.",
            )
        })?;
    let mut cmd = Command::new(&tokens[0]);
    cmd.args(&tokens[1..]).arg(script);
    Ok(cmd)
}

pub(crate) struct BoundedCommandOutput {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

pub(crate) enum CommandTimeoutError {
    Spawn(std::io::Error),
    Wait(std::io::Error),
    TimedOut { stdout: Vec<u8>, stderr: Vec<u8> },
}

struct StreamCapture {
    handle: tokio::task::JoinHandle<()>,
    buf: Arc<std::sync::Mutex<std::collections::VecDeque<u8>>>,
}

impl Drop for StreamCapture {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

fn spawn_stream_capture<R: AsyncRead + Unpin + Send + 'static>(
    reader: R,
    keep_tail: bool,
) -> StreamCapture {
    let buf = Arc::new(std::sync::Mutex::new(std::collections::VecDeque::new()));
    let handle = tokio::spawn(read_stream_bounded(reader, keep_tail, Arc::clone(&buf)));
    StreamCapture { handle, buf }
}

async fn finish_capture(capture: Option<StreamCapture>, pid: Option<u32>) -> Vec<u8> {
    let Some(mut cap) = capture else {
        return Vec::new();
    };
    if tokio::time::timeout(Duration::from_millis(500), &mut cap.handle)
        .await
        .is_err()
    {
        // A detached descendant may still hold the pipe open; keep bytes already read.
        if let Some(pid) = pid {
            kill_child_process_group(pid, Signal::SIGKILL);
        }
        cap.handle.abort();
    }
    let guard = cap.buf.lock().unwrap_or_else(|e| e.into_inner());
    guard.iter().copied().collect()
}

async fn read_stream_bounded<R: AsyncRead + Unpin>(
    mut reader: R,
    keep_tail: bool,
    buf: Arc<std::sync::Mutex<std::collections::VecDeque<u8>>>,
) {
    let cap = MAX_CAPTURED_OUTPUT_BYTES;
    let mut chunk = [0u8; 8192];
    loop {
        match reader.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                let mut collected = buf.lock().unwrap_or_else(|e| e.into_inner());
                if keep_tail {
                    let drop_count = (collected.len() + n).saturating_sub(cap);
                    collected.drain(..drop_count);
                }
                let take = (cap - collected.len()).min(n);
                collected.extend(&chunk[..take]);
                // Continue draining pipe past cap so the child never stalls on a full OS pipe.
            }
        }
    }
}

pub(crate) fn kill_child_process_group(pid: u32, sig: Signal) {
    let Ok(raw_pid) = i32::try_from(pid) else {
        return;
    };
    let my_pid = std::process::id();
    let my_pgid = getpgrp().as_raw().max(0) as u32;
    if raw_pid > 1 && pid != my_pid && pid != my_pgid {
        let _ = killpg(Pid::from_raw(raw_pid), sig);
    }
}

/// Signals an entire Unix process group spawned with `.process_group(0)` (`SIGTERM` or `SIGKILL`).
pub fn kill_process_group(pid: u32, force: bool) {
    kill_child_process_group(
        pid,
        if force {
            Signal::SIGKILL
        } else {
            Signal::SIGTERM
        },
    );
}

/// Gracefully terminates a child process group (`SIGTERM`, brief grace window, then `SIGKILL` + reap).
pub async fn terminate_child_process_group(child: &mut tokio::process::Child, pid: Option<u32>) {
    if let Some(pgid) = pid {
        kill_child_process_group(pgid, Signal::SIGTERM);
    }
    let exited_gracefully = matches!(
        tokio::time::timeout(Duration::from_millis(200), child.wait()).await,
        Ok(Ok(_))
    );
    if !exited_gracefully {
        if let Some(pgid) = pid {
            kill_child_process_group(pgid, Signal::SIGKILL);
        }
        let _ = child.kill().await;
        let _ = child.wait().await;
    } else if let Some(pgid) = pid {
        // Ensure detached descendants in the same process group are also reaped.
        kill_child_process_group(pgid, Signal::SIGKILL);
    }
}

/// Builds a `tokio::process::Command` for an ad-hoc `runtree exec` invocation:
/// - Uses direct argv execution when `exec.shell` is `None`, or `build_interpreter_command` when set.
/// - Sets `cwd`, strips host-shell vars matching `exec.env_exclude`, and applies `exec.env` on top.
pub(crate) fn build_exec_command(exec: &runtree_protocol::ResolvedExec) -> RuntreeResult<Command> {
    let mut cmd = if let Some(ref interp) = exec.shell {
        let script = if exec.command.len() == 1 {
            exec.command[0].clone()
        } else {
            exec.command.join(" ")
        };
        build_interpreter_command(Some(interp.as_str()), &script)?
    } else {
        let mut c = Command::new(&exec.command[0]);
        if exec.command.len() > 1 {
            c.args(&exec.command[1..]);
        }
        c
    };
    cmd.current_dir(&exec.cwd);
    if !exec.env_exclude.is_empty() {
        for (host_key, _) in std::env::vars() {
            if runtree_core::resolver::matches_env_exclude(&host_key, &exec.env_exclude) {
                cmd.env_remove(&host_key);
            }
        }
    }
    cmd.envs(&exec.env);
    Ok(cmd)
}

/// Spawns `cmd` in its own Unix process group with `kill_on_drop(true)` and bounded output capture.
/// On timeout, escalates `SIGTERM -> SIGKILL` across the entire process group and reaps the child
/// so timed-out probes and tasks never leak orphaned `node`/subshell processes or zombies.
pub(crate) async fn run_command_with_timeout(
    cmd: Command,
    timeout: Duration,
) -> Result<BoundedCommandOutput, CommandTimeoutError> {
    capture_command(cmd, timeout, false).await
}

/// Task diagnostics need the last bytes even if an earlier build step
/// filled the capture buffer. Preserve normal stdout semantics for envCommand and exec.
pub(crate) async fn capture_command(
    mut cmd: Command,
    timeout: Duration,
    keep_tail: bool,
) -> Result<BoundedCommandOutput, CommandTimeoutError> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(unix)]
    cmd.process_group(0);

    let mut child = cmd.spawn().map_err(CommandTimeoutError::Spawn)?;
    let child_pid = child.id();
    // Aborting a last-owner worker drops this future. kill_on_drop alone
    // only terminates the shell, leaving its subprocesses behind.
    struct GroupGuard(Option<u32>);
    impl Drop for GroupGuard {
        fn drop(&mut self) {
            if let Some(pid) = self.0 {
                kill_child_process_group(pid, Signal::SIGKILL);
            }
        }
    }
    let mut group = GroupGuard(child_pid);

    let stdout_task = child
        .stdout
        .take()
        .map(|s| spawn_stream_capture(s, keep_tail));
    let stderr_task = child
        .stderr
        .take()
        .map(|s| spawn_stream_capture(s, keep_tail));

    match tokio::time::timeout(timeout, child.wait()).await {
        Ok(Ok(status)) => {
            group.0 = None;
            let (stdout, stderr) = tokio::join!(
                finish_capture(stdout_task, child_pid),
                finish_capture(stderr_task, child_pid)
            );
            Ok(BoundedCommandOutput {
                status,
                stdout,
                stderr,
            })
        }
        Ok(Err(e)) => {
            drop(stdout_task);
            drop(stderr_task);
            Err(CommandTimeoutError::Wait(e))
        }
        Err(_) => {
            if let Some(pid) = child_pid {
                kill_child_process_group(pid, Signal::SIGTERM);
            }
            let exited_gracefully = matches!(
                tokio::time::timeout(Duration::from_millis(200), child.wait()).await,
                Ok(Ok(_))
            );
            if !exited_gracefully {
                if let Some(pid) = child_pid {
                    kill_child_process_group(pid, Signal::SIGKILL);
                }
                let _ = child.kill().await;
                let _ = child.wait().await;
            }
            // Terminate remaining descendants before draining task diagnostics.
            drop(group);
            let (stdout, stderr) = if keep_tail {
                tokio::join!(
                    finish_capture(stdout_task, None),
                    finish_capture(stderr_task, None)
                )
            } else {
                drop(stdout_task);
                drop(stderr_task);
                (Vec::new(), Vec::new())
            };
            Err(CommandTimeoutError::TimedOut { stdout, stderr })
        }
    }
}

async fn run_probe_command(
    cmd_str: &str,
    shell: Option<&str>,
    cwd: &str,
    env: &BTreeMap<String, String>,
    timeout: Duration,
    in_daemon: bool,
    sensitive: &SensitiveValues,
) -> Result<(), ProbeFailure> {
    let execution = |msg: String| ProbeFailure::new("execution", "command", msg);
    let mut cmd = build_interpreter_command(shell, cmd_str).map_err(|e| execution(e.message))?;
    if in_daemon {
        cmd.env_clear();
    }
    cmd.current_dir(cwd).envs(env);
    match run_command_with_timeout(cmd, timeout).await {
        Ok(out) if out.status.success() => Ok(()),
        Ok(out) => {
            let code = out.status.code();
            let err_part = String::from_utf8_lossy(&out.stderr);
            let out_part = String::from_utf8_lossy(&out.stdout);
            let combined = match (err_part.trim().is_empty(), out_part.trim().is_empty()) {
                (false, false) => format!("{}\n{}", err_part.trim(), out_part.trim()),
                (false, true) => err_part.trim().to_string(),
                (true, false) => out_part.trim().to_string(),
                (true, true) => String::new(),
            };
            let mut message = match code {
                Some(n) => format!("command exited with code {n}"),
                None => "command terminated by signal".into(),
            };
            if !combined.is_empty() {
                message.push_str(": ");
                message.push_str(&sensitive.redact(&strip_ansi_escapes(&combined)));
            }
            let mut failure = ProbeFailure::new("command", "command", message);
            failure.process_exit_code = code;
            Err(failure)
        }
        Err(CommandTimeoutError::Spawn(e)) => {
            Err(execution(format!("Failed spawning probe command: {e}")))
        }
        Err(CommandTimeoutError::Wait(e)) => {
            Err(execution(format!("probe command wait error: {e}")))
        }
        Err(CommandTimeoutError::TimedOut { .. }) => Err(ProbeFailure::new(
            "timeout",
            "command",
            format!("command timed out after {}ms", timeout.as_millis()),
        )),
    }
}

/// Evaluates an `envCommand:` dynamic environment bootstrap command directly in-process
/// (never writing secrets to disk and never echoing stdout on error).
#[allow(clippy::too_many_arguments)]
pub async fn eval_env_command_direct(
    command: &str,
    shell: Option<&str>,
    cwd: &str,
    format: runtree_protocol::EnvCommandFormat,
    timeout_ms: u64,
    caller_path: Option<&str>,
    caller_env: &BTreeMap<String, String>,
    hint: Option<&str>,
) -> RuntreeResult<BTreeMap<String, String>> {
    let mut cmd = build_interpreter_command(shell, command)?;
    cmd.env_clear().current_dir(cwd);
    for (k, v) in caller_env {
        cmd.env(k, v);
    }
    if let Some(p) = caller_path {
        cmd.env("PATH", p);
    }
    let timeout = Duration::from_millis(timeout_ms.max(200));
    match run_command_with_timeout(cmd, timeout).await {
        Ok(out) if out.status.success() => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            runtree_core::config::parse_env_command_output(&stdout, format)
        }
        Ok(out) => {
            let code = out.status.code().unwrap_or(1);
            let stderr_clean: String =
                strip_ansi_escapes(String::from_utf8_lossy(&out.stderr).trim())
                    .chars()
                    .take(240)
                    .collect();
            let mut err = RuntreeError::new(
                "ENV_COMMAND_FAILED",
                if stderr_clean.is_empty() {
                    format!("envCommand exited with status {code}")
                } else {
                    format!("envCommand exited with status {code}: {stderr_clean}")
                },
                ExitCode::InvalidArgs,
            )
            .with_detail("processExitCode", serde_json::json!(code));
            if let Some(h) = hint {
                err = err.with_hint(h.to_string());
            } else {
                err = err.with_hint(
                    "Verify your secret/config CLI is installed and authenticated (or pass `--dry-run --allow-missing-env` to preview structure without fetching secrets).",
                );
            }
            Err(err)
        }
        Err(CommandTimeoutError::TimedOut { .. }) => {
            let mut err = RuntreeError::new(
                "ENV_COMMAND_TIMEOUT",
                format!("envCommand timed out after {timeout_ms}ms"),
                ExitCode::GeneralError,
            );
            if let Some(h) = hint {
                err = err.with_hint(h.to_string());
            }
            Err(err)
        }
        Err(CommandTimeoutError::Spawn(e)) => Err(RuntreeError::new(
            "ENV_COMMAND_FAILED",
            format!("Failed spawning envCommand: {e}"),
            ExitCode::InvalidArgs,
        )),
        Err(CommandTimeoutError::Wait(e)) => Err(RuntreeError::new(
            "ENV_COMMAND_FAILED",
            format!("Failed waiting for envCommand: {e}"),
            ExitCode::GeneralError,
        )),
    }
}

/// Executes a declarative prerequisite command check with caller environment,
/// process-group timeout reaping, and secret-scrubbed failure diagnostics.
pub async fn run_prerequisite_command(
    cmd_str: &str,
    shell: Option<&str>,
    cwd: &str,
    timeout: Duration,
) -> Result<(), String> {
    let mut cmd = build_interpreter_command(shell, cmd_str).map_err(|e| e.message)?;
    cmd.current_dir(cwd);
    match run_command_with_timeout(cmd, timeout).await {
        Ok(out) if out.status.success() => Ok(()),
        Ok(out) => {
            let code = out.status.code().unwrap_or(1);
            let err_part = String::from_utf8_lossy(&out.stderr);
            let out_part = String::from_utf8_lossy(&out.stdout);
            let combined = match (err_part.trim().is_empty(), out_part.trim().is_empty()) {
                (false, false) => format!("{}\n{}", err_part.trim(), out_part.trim()),
                (false, true) => err_part.trim().to_string(),
                (true, false) => out_part.trim().to_string(),
                (true, true) => String::new(),
            };
            let snippet: String = strip_ansi_escapes(&combined).chars().take(200).collect();
            if snippet.is_empty() {
                Err(format!("command exited with code {code}"))
            } else {
                Err(format!("command exited with code {code}: {snippet}"))
            }
        }
        Err(CommandTimeoutError::Spawn(e)) => {
            Err(format!("Failed spawning prerequisite command: {e}"))
        }
        Err(CommandTimeoutError::Wait(e)) => Err(format!("prerequisite command wait error: {e}")),
        Err(CommandTimeoutError::TimedOut { .. }) => {
            Err(format!("command timed out after {}ms", timeout.as_millis()))
        }
    }
}

/// Runs all configured post-start `verify:` smoke checks for a resolved deployment.
pub async fn run_verify_checks(resolved: &ResolvedDeployment) -> Vec<VerifyCheckResult> {
    let loopback_rewrites = runtree_core::resolver::loopback_rewrites_for_routes(
        resolved.services.iter().filter_map(|s| s.route.as_ref()),
    );

    let mut results = Vec::with_capacity(resolved.verify.len());
    for chk in &resolved.verify {
        let started = std::time::Instant::now();
        let mut http_status = None;
        let mut request_id = None;
        let mut timing = None;
        let mut failure = run_single_verify_check(
            chk,
            resolved,
            &loopback_rewrites,
            &mut http_status,
            &mut request_id,
            &mut timing,
        )
        .await
        .err();
        let error = failure.as_mut().map(|e| {
            e.field = format!("{}.{}", chk.config_path, e.field);
            // Redact before truncation, including secrets spanning the snippet boundary.
            let message = resolved.sensitive.redact(&std::mem::take(&mut e.message));
            format!(
                "{}: {}",
                e.field,
                message.chars().take(256).collect::<String>()
            )
        });
        results.push(VerifyCheckResult {
            id: chk.id.clone(),
            description: chk
                .description
                .as_ref()
                .map(|s| resolved.sensitive.redact(s)),
            ok: failure.is_none(),
            duration_ms: started.elapsed().as_millis() as u64,
            http_status,
            request_id,
            timing,
            error,
            failure,
        });
    }
    results
}

async fn run_single_verify_check(
    chk: &ResolvedVerifyCheck,
    resolved: &ResolvedDeployment,
    loopback_rewrites: &[runtree_protocol::LoopbackRewrite],
    http_status: &mut Option<u16>,
    request_id_out: &mut Option<String>,
    timing_out: &mut Option<HttpProbeTiming>,
) -> Result<(), ProbeFailure> {
    let timeout = Duration::from_millis(chk.timeout_ms.max(1000));

    if let Some(ref raw_url) = chk.http {
        let probe = build_container_safe_http_probe(
            raw_url,
            loopback_rewrites,
            resolved.routing_enabled.then_some(resolved.routing_port),
            resolved.routing_https,
            &resolved.routing_tld,
            timeout,
        );
        let mut verify_headers = chk.headers.clone();
        if probe.is_local_proxy {
            verify_headers.insert(crate::proxy::PROBE_HEADER.to_string(), "verify".to_string());
        }
        let resp = match execute_staged_http_probe(
            &probe,
            raw_url,
            &chk.method,
            &verify_headers,
            chk.body.as_deref(),
            chk.body_is_json,
            true,
            &resolved.sensitive,
        )
        .await
        {
            Ok(r) => r,
            Err(err) => {
                *http_status = err.http_status;
                *request_id_out = err.request_id;
                *timing_out = Some(*err.timing);
                return Err(ProbeFailure::new(
                    if err.is_timeout {
                        "timeout"
                    } else {
                        "transport"
                    },
                    "http",
                    err.message,
                ));
            }
        };
        *http_status = Some(resp.status);
        *request_id_out = resp.request_id;
        *timing_out = Some(resp.timing);
        evaluate_http_assertions(
            resp.status,
            chk.status,
            &resp.headers,
            &chk.response_headers,
            &resp.body,
            &chk.body_contains,
            &chk.body_not_contains,
            &chk.json,
        )?;
    }

    if let Some(ref cmd_str) = chk.command {
        run_probe_command(
            cmd_str,
            chk.shell.as_deref(),
            &chk.cwd,
            &chk.env,
            timeout,
            false,
            &resolved.sensitive,
        )
        .await?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn ready_command_probe_redacts_before_truncation() {
        let dir = tempfile::tempdir().unwrap();
        let secret = "renamed-boundary-secret-value-987654321";
        let mut sensitive = SensitiveValues::default();
        sensitive.record_secret(secret);
        let padding = "x".repeat(210);
        let ready = ResolvedReadyCheck {
            tcp: None,
            tcp_send: None,
            tcp_expect: None,
            http: None,
            headers: BTreeMap::new(),
            response_headers: BTreeMap::new(),
            body_contains: vec![],
            body_not_contains: vec![],
            json: BTreeMap::new(),
            command: Some(format!("printf '%s%s' '{padding}' '{secret}' >&2; exit 1")),
            shell: None,
            cwd: None,
            command_env: None,
            status: 200,
            timeout_ms: 5_000,
            interval_ms: 100,
        };
        let err = check_probe_once(
            &ready,
            dir.path().to_str().unwrap(),
            &BTreeMap::new(),
            &sensitive,
            None,
            Duration::from_secs(5),
            false,
        )
        .await
        .unwrap_err();
        assert!(
            !err.contains("renamed-boundary"),
            "leaked secret prefix: {err}"
        );
        assert!(
            err.contains("***REDACTED***"),
            "expected redaction marker: {err}"
        );
    }

    #[test]
    fn json_assertions_omit_expected_values_on_missing_and_array_failures() {
        let secret = "canary-expected-value";
        let cases = [
            evaluate_single_json_assertion(200, "token", None, &serde_json::json!(secret)),
            evaluate_single_json_assertion(
                200,
                "token",
                None,
                &serde_json::json!({ "$ne": secret }),
            ),
            evaluate_single_json_assertion(
                200,
                "token",
                None,
                &serde_json::json!({ "$contains": secret }),
            ),
            evaluate_single_json_assertion(
                200,
                "tokens",
                Some(&serde_json::json!(["other"])),
                &serde_json::json!({ "$contains": secret }),
            ),
        ];
        for err in cases {
            let msg = err.unwrap_err();
            assert!(!msg.contains(secret), "leaked expected value: {msg}");
        }
        // Type mismatch surfaces JSON types without echoing secret values
        let type_err = evaluate_single_json_assertion(
            200,
            "count",
            Some(&serde_json::json!("42")),
            &serde_json::json!(42),
        )
        .unwrap_err();
        assert!(
            type_err.contains("expected number, got string"),
            "{type_err}"
        );
    }

    #[tokio::test]
    async fn staged_http_probe_measures_ttfb_body_read_tls_timeouts_and_response_headers() {
        use tokio::net::TcpListener;

        // 1. Silent TCP listener -> TLS handshake timeout on https://
        let tls_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let tls_port = tls_listener.local_addr().unwrap().port();
        let tls_task = tokio::spawn(async move {
            let (_sock, _) = tls_listener.accept().await.unwrap();
            tokio::time::sleep(Duration::from_secs(5)).await;
        });
        let tls_probe = build_container_safe_http_probe(
            &format!("https://127.0.0.1:{tls_port}/ping"),
            &[],
            None,
            false,
            "localhost",
            Duration::from_millis(250),
        );
        let tls_err = execute_staged_http_probe(
            &tls_probe,
            &tls_probe.url,
            "GET",
            &BTreeMap::new(),
            None,
            false,
            true,
            &SensitiveValues::default(),
        )
        .await
        .err()
        .expect("expected TLS timeout");
        assert!(tls_err.is_timeout);
        assert_eq!(tls_err.timing.reached_phase, "tlsHandshake");
        assert!(tls_err.timing.tcp_connect_ms.is_some());
        assert!(tls_err.timing.connected_address.is_some());
        assert!(tls_err.timing.tls_handshake_ms.is_none());
        tls_task.abort();

        // 2. Silent TCP listener -> TTFB timeout on http://
        let ttfb_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let ttfb_port = ttfb_listener.local_addr().unwrap().port();
        let ttfb_task = tokio::spawn(async move {
            let (_sock, _) = ttfb_listener.accept().await.unwrap();
            tokio::time::sleep(Duration::from_secs(5)).await;
        });
        let ttfb_probe = build_container_safe_http_probe(
            &format!("http://127.0.0.1:{ttfb_port}/ping"),
            &[],
            None,
            false,
            "localhost",
            Duration::from_millis(250),
        );
        let ttfb_err = execute_staged_http_probe(
            &ttfb_probe,
            &ttfb_probe.url,
            "GET",
            &BTreeMap::new(),
            None,
            false,
            true,
            &SensitiveValues::default(),
        )
        .await
        .err()
        .expect("expected TTFB timeout");
        assert!(ttfb_err.is_timeout);
        assert_eq!(ttfb_err.timing.reached_phase, "ttfb");
        assert!(ttfb_err.timing.ttfb_ms.is_none());
        ttfb_task.abort();

        // 3. Headers sent, incomplete body -> bodyRead timeout with captured HTTP 200 status
        let body_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let body_port = body_listener.local_addr().unwrap().port();
        let body_task = tokio::spawn(async move {
            let (mut sock, _) = body_listener.accept().await.unwrap();
            let mut buf = [0u8; 512];
            let _ = sock.read(&mut buf).await;
            let _ = sock
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 50\r\n\r\npartial")
                .await;
            tokio::time::sleep(Duration::from_secs(5)).await;
        });
        let body_probe = build_container_safe_http_probe(
            &format!("http://127.0.0.1:{body_port}/slow-body"),
            &[],
            None,
            false,
            "localhost",
            Duration::from_millis(300),
        );
        let body_err = execute_staged_http_probe(
            &body_probe,
            &body_probe.url,
            "GET",
            &BTreeMap::new(),
            None,
            false,
            true,
            &SensitiveValues::default(),
        )
        .await
        .err()
        .expect("expected bodyRead timeout");
        assert!(body_err.is_timeout);
        assert_eq!(body_err.http_status, Some(200));
        assert_eq!(body_err.timing.reached_phase, "bodyRead");
        assert!(body_err.timing.ttfb_ms.is_some());
        body_task.abort();

        // 4. Healthy HTTP server with redirect + responseHeaders assertion
        let ok_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let ok_port = ok_listener.local_addr().unwrap().port();
        let ok_task = tokio::spawn(async move {
            for _ in 0..2 {
                let (mut sock, _) = ok_listener.accept().await.unwrap();
                let mut buf = [0u8; 1024];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                if req.starts_with("GET /start ") {
                    let _ = sock
                        .write_all(
                            b"HTTP/1.1 302 Found\r\nLocation: /final\r\nContent-Length: 0\r\n\r\n",
                        )
                        .await;
                } else {
                    let _ = sock
                        .write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nX-App-Tier: staging\r\nContent-Length: 15\r\n\r\n{\"status\":\"ok\"}")
                        .await;
                }
            }
        });
        let ok_probe = build_container_safe_http_probe(
            &format!("http://127.0.0.1:{ok_port}/start"),
            &[],
            None,
            false,
            "localhost",
            Duration::from_secs(2),
        );
        let resp = execute_staged_http_probe(
            &ok_probe,
            &ok_probe.url,
            "GET",
            &BTreeMap::new(),
            None,
            false,
            true,
            &SensitiveValues::default(),
        )
        .await
        .unwrap_or_else(|e| panic!("unexpected probe error: {}", e.message));
        assert_eq!(resp.status, 200);
        assert_eq!(resp.timing.reached_phase, "complete");
        assert!(resp.timing.dns_ms.is_some());
        assert!(resp.timing.tcp_connect_ms.is_some());
        assert!(resp.timing.ttfb_ms.is_some());
        assert!(resp.timing.body_read_ms.is_some());

        let expected_headers = BTreeMap::from([
            ("x-app-tier".into(), "staging".into()),
            ("Content-Type".into(), "application/json".into()),
        ]);
        evaluate_http_assertions(
            resp.status,
            200,
            &resp.headers,
            &expected_headers,
            &resp.body,
            &[],
            &[],
            &BTreeMap::from([("status".into(), serde_json::json!("ok"))]),
        )
        .unwrap();

        let bad_headers = BTreeMap::from([("x-app-tier".into(), "production".into())]);
        let hdr_err = evaluate_http_assertions(
            resp.status,
            200,
            &resp.headers,
            &bad_headers,
            &resp.body,
            &[],
            &[],
            &BTreeMap::new(),
        )
        .unwrap_err();
        assert_eq!(hdr_err.field, "responseHeaders.x-app-tier");
        ok_task.abort();
    }

    #[tokio::test]
    async fn http_probe_caps_body_and_hardens_redirects_and_headers() {
        use tokio::net::TcpListener;

        // 1. Oversized body (> 2 MiB) fails cleanly instead of buffering unboundedly.
        let big_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let big_port = big_listener.local_addr().unwrap().port();
        let big_task = tokio::spawn(async move {
            let (mut sock, _) = big_listener.accept().await.unwrap();
            let mut buf = [0u8; 512];
            let _ = sock.read(&mut buf).await;
            let body_len = MAX_CAPTURED_OUTPUT_BYTES + 1024;
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {body_len}\r\nConnection: close\r\n\r\n"
            );
            let _ = sock.write_all(header.as_bytes()).await;
            let chunk = vec![b'a'; 64 * 1024];
            let mut sent = 0;
            while sent < body_len {
                let n = (body_len - sent).min(chunk.len());
                if sock.write_all(&chunk[..n]).await.is_err() {
                    break;
                }
                sent += n;
            }
        });
        let big_probe = build_container_safe_http_probe(
            &format!("http://127.0.0.1:{big_port}/huge"),
            &[],
            None,
            false,
            "localhost",
            Duration::from_secs(3),
        );
        let big_err = execute_staged_http_probe(
            &big_probe,
            &big_probe.url,
            "GET",
            &BTreeMap::new(),
            None,
            false,
            true,
            &SensitiveValues::default(),
        )
        .await
        .err()
        .expect("expected body limit failure");
        assert_eq!(big_err.timing.reached_phase, "bodyRead");
        assert!(
            big_err.message.contains("probe limit"),
            "{}",
            big_err.message
        );
        big_task.abort();

        // 2. Cross-origin redirect strips Authorization, Cookie, and Host.
        let target_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let target_port = target_listener.local_addr().unwrap().port();
        let (tx_target_req, rx_target_req) = tokio::sync::oneshot::channel::<String>();
        let target_task = tokio::spawn(async move {
            let (mut sock, _) = target_listener.accept().await.unwrap();
            let mut buf = [0u8; 2048];
            let n = sock.read(&mut buf).await.unwrap_or(0);
            let _ = tx_target_req.send(String::from_utf8_lossy(&buf[..n]).into_owned());
            let _ = sock
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok")
                .await;
        });
        let origin_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin_port = origin_listener.local_addr().unwrap().port();
        let origin_task = tokio::spawn(async move {
            let (mut sock, _) = origin_listener.accept().await.unwrap();
            let mut buf = [0u8; 2048];
            let _ = sock.read(&mut buf).await;
            let resp = format!(
                "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:{target_port}/dest\r\nContent-Length: 0\r\n\r\n"
            );
            let _ = sock.write_all(resp.as_bytes()).await;
        });
        let mut xorigin_probe = build_container_safe_http_probe(
            &format!("http://127.0.0.1:{origin_port}/start"),
            &[],
            None,
            false,
            "localhost",
            Duration::from_secs(2),
        );
        xorigin_probe.host_header = Some("app.localhost".into());
        let headers = BTreeMap::from([
            ("Authorization".into(), "Bearer super-secret".into()),
            ("Cookie".into(), "session=topsecret".into()),
            ("X-Public".into(), "keep-me".into()),
        ]);
        let xorigin_resp = execute_staged_http_probe(
            &xorigin_probe,
            &xorigin_probe.url,
            "GET",
            &headers,
            None,
            false,
            true,
            &SensitiveValues::default(),
        )
        .await
        .unwrap_or_else(|e| panic!("cross-origin redirect failed: {}", e.message));
        assert_eq!(xorigin_resp.status, 200);
        let target_req = rx_target_req.await.unwrap().to_ascii_lowercase();
        assert!(!target_req.contains("authorization:"), "{target_req}");
        assert!(!target_req.contains("cookie:"), "{target_req}");
        assert!(!target_req.contains("app.localhost"), "{target_req}");
        assert!(target_req.contains("x-public: keep-me"), "{target_req}");
        origin_task.abort();
        target_task.abort();

        // 3. Same-origin relative redirect on proxy probe preserves Host header.
        let proxy_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let proxy_port = proxy_listener.local_addr().unwrap().port();
        let (tx_second_req, rx_second_req) = tokio::sync::oneshot::channel::<String>();
        let proxy_task = tokio::spawn(async move {
            let mut tx = Some(tx_second_req);
            for _ in 0..2 {
                let (mut sock, _) = proxy_listener.accept().await.unwrap();
                let mut buf = [0u8; 2048];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).into_owned();
                if req.starts_with("GET /first ") {
                    let _ = sock
                        .write_all(
                            b"HTTP/1.1 302 Found\r\nLocation: /second\r\nContent-Length: 0\r\n\r\n",
                        )
                        .await;
                } else {
                    if let Some(sender) = tx.take() {
                        let _ = sender.send(req);
                    }
                    let _ = sock
                        .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok")
                        .await;
                }
            }
        });
        let mut same_origin_probe = build_container_safe_http_probe(
            &format!("http://127.0.0.1:{proxy_port}/first"),
            &[],
            None,
            false,
            "localhost",
            Duration::from_secs(2),
        );
        same_origin_probe.host_header = Some("web.localhost".into());
        let same_resp = execute_staged_http_probe(
            &same_origin_probe,
            &same_origin_probe.url,
            "GET",
            &BTreeMap::new(),
            None,
            false,
            true,
            &SensitiveValues::default(),
        )
        .await
        .unwrap_or_else(|e| panic!("same-origin redirect failed: {}", e.message));
        assert_eq!(same_resp.status, 200);
        let second_req = rx_second_req.await.unwrap().to_ascii_lowercase();
        assert!(second_req.contains("host: web.localhost"), "{second_req}");
        proxy_task.abort();

        // 4. Exceeding MAX_HTTP_REDIRECTS returns an explicit error (not 302 Ok).
        let loop_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let loop_port = loop_listener.local_addr().unwrap().port();
        let loop_task = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = loop_listener.accept().await else {
                    break;
                };
                let mut buf = [0u8; 512];
                let _ = sock.read(&mut buf).await;
                let _ = sock
                    .write_all(
                        b"HTTP/1.1 302 Found\r\nLocation: /loop\r\nContent-Length: 0\r\n\r\n",
                    )
                    .await;
            }
        });
        let loop_probe = build_container_safe_http_probe(
            &format!("http://127.0.0.1:{loop_port}/loop"),
            &[],
            None,
            false,
            "localhost",
            Duration::from_secs(2),
        );
        let loop_err = execute_staged_http_probe(
            &loop_probe,
            &loop_probe.url,
            "GET",
            &BTreeMap::new(),
            None,
            false,
            true,
            &SensitiveValues::default(),
        )
        .await
        .err()
        .expect("expected redirect limit failure");
        assert!(
            loop_err.message.contains("too many redirects"),
            "{}",
            loop_err.message
        );
        assert_eq!(loop_err.http_status, Some(302));
        loop_task.abort();

        // 5. Invalid request header name fails explicitly instead of being silently dropped.
        let bad_hdr_err = execute_staged_http_probe(
            &loop_probe,
            &loop_probe.url,
            "GET",
            &BTreeMap::from([("Bad Header".into(), "value".into())]),
            None,
            false,
            false,
            &SensitiveValues::default(),
        )
        .await
        .err()
        .expect("expected invalid header error");
        assert!(
            bad_hdr_err.message.contains("invalid HTTP header name"),
            "{}",
            bad_hdr_err.message
        );
    }

    #[tokio::test]
    async fn probe_command_strips_ansi_before_redacting_secret() {
        let cwd = std::env::temp_dir().to_string_lossy().into_owned();
        let mut sensitive = SensitiveValues::default();
        sensitive.record_secret("topsecret_token_987654");
        let err = run_probe_command(
            "printf 'Authorization: Bearer \\033[31mtopsecret_token_987654\\033[0m\\n' >&2; exit 1",
            None,
            &cwd,
            &BTreeMap::new(),
            Duration::from_secs(2),
            false,
            &sensitive,
        )
        .await
        .expect_err("command should fail");
        assert!(
            !err.message.contains("topsecret_token_987654"),
            "leaked secret: {:?}",
            err
        );
        assert!(
            err.message.contains("***REDACTED***"),
            "expected redaction: {:?}",
            err
        );
    }

    #[tokio::test]
    async fn tcp_ready_probe_connects_to_ipv4_and_ipv6_loopback_for_localhost() {
        use tokio::net::TcpListener;

        // IPv4-only loopback listener passes `localhost:<port>`.
        let v4_listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let v4_port = v4_listener.local_addr().unwrap().port();
        let v4_task = tokio::spawn(async move {
            let _ = v4_listener.accept().await;
        });
        check_tcp_ready_probe(&format!("localhost:{v4_port}"), None, None)
            .await
            .expect("localhost TCP probe should connect to IPv4 loopback");
        v4_task.abort();

        // IPv6-only loopback listener (`[::1]`) passes `localhost:<port>` via both
        // `check_tcp_ready_probe` and `check_probe_once`, including `tcpSend`/`tcpExpect`.
        let Ok(v6_listener) = TcpListener::bind((Ipv6Addr::LOCALHOST, 0)).await else {
            return;
        };
        let v6_port = v6_listener.local_addr().unwrap().port();
        let v6_task = tokio::spawn(async move {
            for _ in 0..2 {
                let Ok((mut sock, _)) = v6_listener.accept().await else {
                    break;
                };
                let mut buf = [0u8; 64];
                if let Ok(n) = sock.read(&mut buf).await
                    && n > 0
                {
                    let _ = sock.write_all(b"PONG\r\n").await;
                }
            }
        });

        let target = format!("localhost:{v6_port}");
        check_tcp_ready_probe(&target, Some("PING\r\n"), Some("PONG"))
            .await
            .expect("localhost TCP probe should fall back to IPv6 [::1]");

        let ready = ResolvedReadyCheck {
            tcp: Some(target),
            tcp_send: Some("PING\r\n".into()),
            tcp_expect: Some("PONG".into()),
            http: None,
            headers: BTreeMap::new(),
            response_headers: BTreeMap::new(),
            body_contains: vec![],
            body_not_contains: vec![],
            json: BTreeMap::new(),
            command: None,
            shell: None,
            cwd: None,
            command_env: None,
            status: 200,
            timeout_ms: 5_000,
            interval_ms: 100,
        };
        let cwd = std::env::temp_dir().to_string_lossy().into_owned();
        check_probe_once(
            &ready,
            &cwd,
            &BTreeMap::new(),
            &SensitiveValues::default(),
            None,
            Duration::from_secs(2),
            false,
        )
        .await
        .expect("check_probe_once must not rewrite localhost: to 127.0.0.1:");
        v6_task.abort();
    }

    #[test]
    fn ready_timeout_hint_reports_address_family_mismatch_when_expected_port_is_listening() {
        let same_port = ready_timeout_hint(
            "TCP connect 127.0.0.1:3036 failed: Connection refused",
            Some(3036),
            &[3036],
            &["::1".into()],
        );
        assert!(same_port.contains("listening on port 3036"), "{same_port}");
        assert!(same_port.contains("::1"), "{same_port}");
        assert!(same_port.contains("127.0.0.1"), "{same_port}");
        assert!(same_port.contains("address-family mismatch"), "{same_port}");

        let wrong_port = ready_timeout_hint("TCP connect failed", Some(4100), &[3000], &[]);
        assert!(
            wrong_port.contains("instead of allocated port 4100"),
            "{wrong_port}"
        );

        let no_listener = ready_timeout_hint("TCP connect failed", Some(4100), &[], &[]);
        assert!(
            no_listener.contains("Last readiness probe failed"),
            "{no_listener}"
        );
    }

    #[tokio::test]
    async fn http_probes_fall_back_to_ipv6_localhost_and_tolerate_slow_first_ttfb() {
        let Ok(v6_listener) =
            tokio::net::TcpListener::bind((std::net::Ipv6Addr::LOCALHOST, 0)).await
        else {
            return;
        };
        let v6_port = v6_listener.local_addr().unwrap().port();
        let v6_task = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = v6_listener.accept().await else {
                    break;
                };
                let mut buf = [0u8; 512];
                let _ = sock.read(&mut buf).await;
                let resp = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok";
                let _ = sock.write_all(resp).await;
            }
        });

        let url = format!("http://localhost:{v6_port}/health");
        let probe = build_container_safe_http_probe(
            &url,
            &[],
            None,
            false,
            "localhost",
            Duration::from_secs(3),
        );
        let resp = execute_staged_http_probe(
            &probe,
            &url,
            "GET",
            &BTreeMap::new(),
            None,
            false,
            true,
            &SensitiveValues::default(),
        )
        .await
        .expect("localhost HTTP probe should fall back to IPv6 [::1]");
        assert_eq!(resp.status, 200);
        assert_eq!(resp.body, "ok");
        v6_task.abort();

        // Slow first-request TTFB (1.8s) succeeds under default 250ms ready interval (was aborted at 1.5s).
        let slow_listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let slow_port = slow_listener.local_addr().unwrap().port();
        let slow_task = tokio::spawn(async move {
            if let Ok((mut sock, _)) = slow_listener.accept().await {
                let mut buf = [0u8; 512];
                let _ = sock.read(&mut buf).await;
                tokio::time::sleep(Duration::from_millis(1_800)).await;
                let resp = b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\nwarm";
                let _ = sock.write_all(resp).await;
            }
        });
        let slow_url = format!("http://127.0.0.1:{slow_port}/ready");
        let ready = ResolvedReadyCheck {
            tcp: None,
            tcp_send: None,
            tcp_expect: None,
            http: Some(slow_url.clone()),
            headers: BTreeMap::new(),
            response_headers: BTreeMap::new(),
            body_contains: vec!["warm".into()],
            body_not_contains: vec![],
            json: BTreeMap::new(),
            command: None,
            shell: None,
            cwd: None,
            command_env: None,
            status: 200,
            timeout_ms: 10_000,
            interval_ms: 250,
        };
        let cwd = std::env::temp_dir().to_string_lossy().into_owned();
        let env = BTreeMap::new();
        let sensitive = SensitiveValues::default();
        let ctx = ReadyProbeContext {
            service_id: "app",
            runner_pane_id: None,
            runner_pid: None,
            allocated_port: Some(slow_port),
            proxy_port: None,
            proxy_https: false,
            route_hostname: None,
            loopback_rewrites: &[],
            routing_tld: "localhost",
            cwd: &cwd,
            env: &env,
            sensitive: &sensitive,
            ready: &ready,
        };
        let prepared = build_http_probe(&ctx);
        check_probe_once(
            &ready,
            &cwd,
            &env,
            &sensitive,
            prepared.as_ref(),
            Duration::from_secs(5),
            false,
        )
        .await
        .expect("1.8s TTFB should succeed within 5s per-probe ready cap");
        slow_task.abort();

        // Verify TTFB timeout retry hint includes timeout/prepare guidance.
        let ttfb_fail = VerifyCheckResult {
            id: "app.page".into(),
            description: None,
            ok: false,
            duration_ms: 30_001,
            http_status: None,
            request_id: None,
            timing: Some(HttpProbeTiming {
                timeout_ms: 30_000,
                total_ms: 30_001,
                reached_phase: "ttfb".into(),
                dns_ms: Some(0),
                tcp_connect_ms: Some(1),
                tls_handshake_ms: None,
                ttfb_ms: None,
                body_read_ms: None,
                resolved_addresses: vec![],
                connected_address: Some("127.0.0.1:4000".into()),
                alpn: None,
            }),
            error: Some("timed out".into()),
            failure: Some(ProbeFailure::new("timeout", "http", "timed out")),
        };
        let hint = ttfb_fail.retry_hint("run123");
        assert!(hint.contains("verify.*.timeout"), "{hint}");
        assert!(
            hint.contains("runtree verify --id run123 --check app.page"),
            "{hint}"
        );
    }
}
