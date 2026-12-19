use nix::sys::signal::{Signal, killpg};
use nix::unistd::{Pid, getpgrp};
use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::process::{ExitStatus, Stdio};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::process::Command;

const MAX_CAPTURED_OUTPUT_BYTES: usize = 2 * 1024 * 1024;

use runtree_core::process_probe::SystemProcessSnapshot;
use runtree_protocol::{
    ExitCode, ResolvedDeployment, ResolvedHealthCheck, ResolvedReadyCheck, ResolvedVerifyCheck,
    RpcPushEvent, RuntreeError, RuntreeResult, SensitiveValues, scrub_text,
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
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure: Option<ProbeFailure>,
}

impl VerifyCheckResult {
    pub fn retry_hint(&self, run_id: &str) -> String {
        format!(
            "After correcting the failure, retry `runtree verify --id {run_id} --check {}`.",
            self.id
        )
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
        Some(_) => Err(format!(
            "HTTP {actual_status}, JSON field \"{dot_path}\" did not match the expected value"
        )),
        None => Err(format!(
            "HTTP {actual_status}, JSON field \"{dot_path}\" missing"
        )),
    }
}

fn evaluate_http_assertions(
    actual_status: u16,
    expected_status: u16,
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
    pub public_url: Option<&'a str>,
    pub routing_tld: &'a str,
    pub cwd: &'a str,
    pub env: &'a BTreeMap<String, String>,
    pub sensitive: &'a SensitiveValues,
    pub ready: &'a ResolvedReadyCheck,
}

struct PreparedHttpProbe {
    url: String,
    host_header: Option<String>,
    client: Option<reqwest::Client>,
}

/// Builds a container-safe HTTP readiness probe client:
/// 1. When `ready.http` points to a cloud preview URL (`public_url`), routes directly through
///    the local proxy on `127.0.0.1:<proxy_port>` with the local `Host` header so probes never
///    leave the sandbox or fail external auth gates.
/// 2. When `ready.http` targets `*.localhost` or `*.<routing_tld>`, pins DNS directly to `127.0.0.1`
///    so minimal Linux containers without `systemd-resolved` never fail `getaddrinfo`.
fn build_container_safe_http_probe(
    raw_url: &str,
    public_url: Option<&str>,
    proxy_port: Option<u16>,
    proxy_https: bool,
    route_hostname: Option<&str>,
    routing_tld: &str,
    timeout: Duration,
) -> PreparedHttpProbe {
    let mut target_url = raw_url.to_string();
    let mut host_header: Option<String> = None;

    if let (Some(pub_url), Some(proxy_port)) = (public_url, proxy_port) {
        let trimmed_pub = pub_url.trim_end_matches('/');
        if let Some(rest) = raw_url.strip_prefix(trimmed_pub) {
            if rest.is_empty() || rest.starts_with('/') || rest.starts_with('?') {
                let scheme = if proxy_https { "https" } else { "http" };
                let path_part = if rest.is_empty() { "/" } else { rest };
                target_url = format!("{scheme}://127.0.0.1:{proxy_port}{path_part}");
                host_header = route_hostname.map(|h| format!("{h}:{proxy_port}"));
            }
        }
    }

    let mut builder = reqwest::Client::builder()
        .no_proxy()
        .danger_accept_invalid_certs(true)
        .timeout(timeout);

    if let Ok(parsed) = url::Url::parse(&target_url) {
        if let Some(host) = parsed.host_str() {
            let lower = host.to_ascii_lowercase();
            let tld_suffix = format!(".{}", routing_tld.to_ascii_lowercase());
            if lower == "localhost" || lower.ends_with(".localhost") || lower.ends_with(&tld_suffix)
            {
                let port = parsed.port_or_known_default().unwrap_or(80);
                builder = builder.resolve(host, SocketAddr::from(([127, 0, 0, 1], port)));
            }
        }
    }

    PreparedHttpProbe {
        url: target_url,
        host_header,
        client: builder.build().ok(),
    }
}

fn build_http_probe(ctx: &ReadyProbeContext<'_>) -> Option<PreparedHttpProbe> {
    let raw_url = ctx.ready.http.as_deref()?;
    Some(build_container_safe_http_probe(
        raw_url,
        ctx.public_url,
        ctx.proxy_port,
        ctx.proxy_https,
        ctx.route_hostname,
        ctx.routing_tld,
        Duration::from_millis(ctx.ready.interval_ms.max(1500)),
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
/// `route_hostname` (e.g. `local.condens.io`) in addition to loopback addresses.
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
            if let Ok(p) = digits.parse::<u16>() {
                if p > 0 && !ports.contains(&p) {
                    ports.push(p);
                }
            }
            search_from = start;
        }
    }
    ports
}

fn format_http_transport_error(method: &str, url: &str, err: &reqwest::Error) -> String {
    let msg = err.to_string();
    let lower = msg.to_ascii_lowercase();
    if lower.contains("dns error")
        || lower.contains("failed to lookup address")
        || lower.contains("name or service not known")
        || lower.contains("nodename nor servname")
    {
        if let Ok(parsed) = url::Url::parse(url) {
            if let Some(host) = parsed.host_str() {
                if host != "localhost" && host != "127.0.0.1" {
                    return format!(
                        "HTTP {method} {url} failed: DNS lookup failed for \"{host}\" — verify \"{host}\" resolves to 127.0.0.1 in /etc/hosts or local DNS ({msg})"
                    );
                }
            }
        }
    }
    format!("HTTP {method} {url} failed: {msg}")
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

    let prepared_http = build_http_probe(ctx);

    let deadline = tokio::time::Instant::now() + Duration::from_millis(ctx.ready.timeout_ms);
    let interval = Duration::from_millis(ctx.ready.interval_ms.max(100));
    let mut sub_alive = ctx.runner_pane_id.is_some();

    loop {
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
                let listening_ports = known_pid
                    .map(|pid| {
                        SystemProcessSnapshot::capture().find_all_listening_ports_for_tree(pid)
                    })
                    .unwrap_or_default();
                err = err.with_detail("allocatedPort", serde_json::json!(expected_port));
                if !listening_ports.is_empty() {
                    err = err.with_detail("listeningPorts", serde_json::json!(listening_ports));
                    if !listening_ports.contains(&expected_port) {
                        let ports_str = listening_ports
                            .iter()
                            .map(u16::to_string)
                            .collect::<Vec<_>>()
                            .join(", ");
                        hint = format!(
                            "Listening on port(s) {ports_str} (e.g. localhost:{}) instead of allocated port {expected_port} — app may ignore $PORT / --port. Configure it to read $PORT (or set `route.portVar`), or declare fixed `route.appPort: {}`.",
                            listening_ports[0], listening_ports[0]
                        );
                    }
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
    let mut stream =
        match tokio::time::timeout(Duration::from_millis(800), TcpStream::connect(addr)).await {
            Ok(Ok(s)) => s,
            Ok(Err(e)) => return Err(format!("TCP connect {addr} failed: {e}")),
            Err(_) => return Err(format!("TCP connect {addr} timed out")),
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
        let expected_display = sensitive.scrub(expected);
        let snippet: String = sensitive.scrub(text.trim()).chars().take(120).collect();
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
        build_container_safe_http_probe(
            raw_url,
            None,
            proxy_port,
            proxy_https,
            route_hostname,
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
        Ok(Err(reason)) => Err(sensitive.scrub(&reason)),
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
        let addr = if tcp_target.starts_with("localhost:") {
            tcp_target.replacen("localhost:", "127.0.0.1:", 1)
        } else {
            tcp_target.clone()
        };
        check_tcp_ready_probe_with_redaction(
            &addr,
            ready.tcp_send.as_deref(),
            ready.tcp_expect.as_deref(),
            sensitive,
        )
        .await?;
    }

    if ready.http.is_some() {
        ran_any = true;
        let (probe, client) = prepared_http
            .and_then(|p| p.client.as_ref().map(|c| (p, c)))
            .ok_or_else(|| "Failed initializing HTTP readiness client".to_string())?;
        let mut req = client.get(&probe.url);
        if let Some(ref h) = probe.host_header {
            req = req.header("host", h);
        }
        for (hk, hv) in &ready.headers {
            req = req.header(hk.as_str(), hv.as_str());
        }
        let resp = req
            .send()
            .await
            .map_err(|e| format_http_transport_error("GET", &probe.url, &e))?;
        let status = resp.status().as_u16();
        let needs_body = status != ready.status
            || !ready.body_contains.is_empty()
            || !ready.body_not_contains.is_empty()
            || !ready.json.is_empty();
        let body = if needs_body {
            resp.text().await.unwrap_or_default()
        } else {
            String::new()
        };
        evaluate_http_assertions(
            status,
            ready.status,
            &body,
            &ready.body_contains,
            &ready.body_not_contains,
            &ready.json,
        )
        .map_err(|e| sensitive.scrub(&e.message))?;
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
        )
        .await
        .map_err(|e| {
            sensitive
                .scrub(&e.message)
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

async fn finish_capture(
    task: Option<tokio::task::JoinHandle<Vec<u8>>>,
    pid: Option<u32>,
) -> Vec<u8> {
    let Some(mut handle) = task else {
        return Vec::new();
    };
    match tokio::time::timeout(Duration::from_millis(500), &mut handle).await {
        Ok(Ok(bytes)) => bytes,
        _ => {
            // A detached descendant may still hold the pipe open.
            if let Some(pid) = pid {
                kill_child_process_group(pid, Signal::SIGKILL);
            }
            handle.abort();
            Vec::new()
        }
    }
}

async fn read_stream_bounded<R: AsyncRead + Unpin>(mut reader: R, keep_tail: bool) -> Vec<u8> {
    let cap = MAX_CAPTURED_OUTPUT_BYTES;
    let mut collected = std::collections::VecDeque::new();
    let mut chunk = [0u8; 8192];
    loop {
        match reader.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if keep_tail {
                    collected.drain(..(collected.len() + n).saturating_sub(cap));
                }
                let take = (cap - collected.len()).min(n);
                collected.extend(&chunk[..take]);
                // Continue draining pipe past cap so the child never stalls on a full OS pipe.
            }
        }
    }
    collected.into()
}

pub(crate) fn kill_child_process_group(pid: u32, sig: Signal) {
    let my_pid = std::process::id();
    let my_pgid = getpgrp().as_raw().max(0) as u32;
    if pid > 1 && pid != my_pid && pid != my_pgid {
        let _ = killpg(Pid::from_raw(pid as i32), sig);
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
        .map(|s| tokio::spawn(read_stream_bounded(s, keep_tail)));
    let stderr_task = child
        .stderr
        .take()
        .map(|s| tokio::spawn(read_stream_bounded(s, keep_tail)));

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
            if let Some(h) = stdout_task {
                h.abort();
            }
            if let Some(h) = stderr_task {
                h.abort();
            }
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
                for task in [stdout_task, stderr_task].into_iter().flatten() {
                    task.abort();
                }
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
            let combined = format!(
                "{}{}",
                String::from_utf8_lossy(&out.stderr),
                String::from_utf8_lossy(&out.stdout)
            );
            let mut message = match code {
                Some(n) => format!("command exited with code {n}"),
                None => "command terminated by signal".into(),
            };
            if !combined.trim().is_empty() {
                message.push_str(": ");
                message.push_str(&scrub_text(combined.trim()));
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
            let stderr_clean: String = scrub_text(String::from_utf8_lossy(&out.stderr).trim())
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
            let combined = format!(
                "{}{}",
                String::from_utf8_lossy(&out.stderr),
                String::from_utf8_lossy(&out.stdout)
            );
            let snippet: String = scrub_text(combined.trim()).chars().take(200).collect();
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
    let default_hostname = resolved
        .services
        .iter()
        .filter_map(|s| s.route.as_ref())
        .find(|r| r.is_default_fallback)
        .map(|r| r.hostname.as_str());

    let mut results = Vec::with_capacity(resolved.verify.len());
    for chk in &resolved.verify {
        let started = std::time::Instant::now();
        let mut http_status = None;
        let mut failure =
            run_single_verify_check(chk, resolved, default_hostname, &mut http_status)
                .await
                .err();
        let error = failure.as_mut().map(|e| {
            e.field = format!("{}.{}", chk.config_path, e.field);
            // Redact before truncation, including secrets spanning the snippet boundary.
            let message = resolved.sensitive.scrub(&std::mem::take(&mut e.message));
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
                .map(|s| resolved.sensitive.scrub(s)),
            ok: failure.is_none(),
            duration_ms: started.elapsed().as_millis() as u64,
            http_status,
            error,
            failure,
        });
    }
    results
}

async fn run_single_verify_check(
    chk: &ResolvedVerifyCheck,
    resolved: &ResolvedDeployment,
    default_hostname: Option<&str>,
    http_status: &mut Option<u16>,
) -> Result<(), ProbeFailure> {
    let timeout = Duration::from_millis(chk.timeout_ms.max(1000));

    if let Some(ref raw_url) = chk.http {
        let probe = build_container_safe_http_probe(
            raw_url,
            resolved.routing_public_url.as_deref(),
            Some(resolved.routing_port),
            resolved.routing_https,
            default_hostname,
            &resolved.routing_tld,
            timeout,
        );
        let method =
            reqwest::Method::from_bytes(chk.method.as_bytes()).unwrap_or(reqwest::Method::GET);
        let Some(client) = probe.client else {
            return Err(ProbeFailure::new(
                "execution",
                "http",
                "Failed initializing HTTP client for verify check",
            ));
        };
        let mut req = client.request(method, &probe.url);
        if let Some(ref h) = probe.host_header {
            req = req.header("host", h);
        }
        for (hk, hv) in &chk.headers {
            req = req.header(hk.as_str(), hv.as_str());
        }
        if let Some(ref body_str) = chk.body {
            let has_ct = chk
                .headers
                .keys()
                .any(|k| k.eq_ignore_ascii_case("content-type"));
            if chk.body_is_json && !has_ct {
                req = req.header("content-type", "application/json");
            }
            req = req.body(body_str.clone());
        }
        let transport = |e: reqwest::Error| {
            ProbeFailure::new(
                if e.is_timeout() {
                    "timeout"
                } else {
                    "transport"
                },
                "http",
                format_http_transport_error(&chk.method, raw_url, &e),
            )
        };
        let resp = req.send().await.map_err(transport)?;
        let st = resp.status().as_u16();
        *http_status = Some(st);
        let body = resp.text().await.map_err(transport)?;
        evaluate_http_assertions(
            st,
            chk.status,
            &body,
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
        sensitive.record("API_SECRET", secret);
        let padding = "x".repeat(210);
        let ready = ResolvedReadyCheck {
            tcp: None,
            tcp_send: None,
            tcp_expect: None,
            http: None,
            headers: BTreeMap::new(),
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
    }
}
