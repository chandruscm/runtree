use regex::Regex;
use schemars::{JsonSchema, schema_for};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::LazyLock;

use crate::exit_code::{ExitCode, RuntreeError, RuntreeResult};

pub const DEFAULT_HTTP_PROXY_PORT: u16 = 1356;
pub const DEFAULT_HTTPS_PROXY_PORT: u16 = 1443;

static ENV_KEY_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z_][A-Za-z0-9_]*$").expect("valid env key regex"));
static IDENTIFIER_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-zA-Z0-9][a-zA-Z0-9._-]*$").expect("valid id regex"));
static ROUTE_NAME_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[a-zA-Z0-9](?:[a-zA-Z0-9._-]*[a-zA-Z0-9])?$").expect("valid route regex")
});
static TLD_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[a-z0-9](?:[a-z0-9.-]*[a-z0-9])?$").expect("valid tld regex")
});
static HOSTNAME_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[a-zA-Z0-9](?:[a-zA-Z0-9.-]*[a-zA-Z0-9])?$").expect("valid hostname regex")
});
static DURATION_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(\d+)(ms|s|m)$").expect("valid duration regex"));

pub fn is_valid_env_key(key: &str) -> bool {
    ENV_KEY_RE.is_match(key)
}

/// Parses a human age/retention duration string (`"30s"`, `"15m"`, `"24h"`, `"7d"`, `"2w"`) into seconds.
pub fn parse_age_duration_secs(raw: &str) -> RuntreeResult<u64> {
    let trimmed = raw.trim();
    let (num_part, mult) = if let Some(s) = trimmed.strip_suffix('w') {
        (s, 7 * 86_400u64)
    } else if let Some(s) = trimmed.strip_suffix('d') {
        (s, 86_400u64)
    } else if let Some(s) = trimmed.strip_suffix('h') {
        (s, 3_600u64)
    } else if let Some(s) = trimmed.strip_suffix('m') {
        (s, 60u64)
    } else if let Some(s) = trimmed.strip_suffix('s') {
        (s, 1u64)
    } else {
        return Err(RuntreeError::new(
            "INVALID_DURATION",
            format!(
                "Invalid age duration \"{raw}\": expected suffix s, m, h, d, or w (e.g. 24h, 7d, 2w)"
            ),
            ExitCode::InvalidArgs,
        ));
    };
    let val: u64 = num_part.parse().map_err(|_| {
        RuntreeError::new(
            "INVALID_DURATION",
            format!("Invalid numeric age duration \"{raw}\""),
            ExitCode::InvalidArgs,
        )
    })?;
    Ok(val.saturating_mul(mult))
}

pub fn is_valid_identifier(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && IDENTIFIER_RE.is_match(id)
}

pub fn is_valid_route_name(name: &str) -> bool {
    ROUTE_NAME_RE.is_match(name)
}

pub fn is_valid_tld(tld: &str) -> bool {
    TLD_RE.is_match(tld)
}

pub fn is_valid_direct_host(host: &str) -> bool {
    let trimmed = host.trim();
    !trimmed.is_empty()
        && trimmed.len() <= 253
        && !trimmed.contains("..")
        && (trimmed.parse::<std::net::IpAddr>().is_ok() || HOSTNAME_RE.is_match(trimmed))
}

/// Parses a human duration string (`"250ms"`, `"20s"`, `"2m"`) into milliseconds.
pub fn parse_duration_ms(value: &str) -> RuntreeResult<u64> {
    let trimmed = value.trim();
    let Some(caps) = DURATION_RE.captures(trimmed) else {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            format!("Invalid duration \"{value}\": expected e.g. \"250ms\", \"20s\", or \"2m\""),
            ExitCode::InvalidArgs,
        ));
    };
    let amount: u64 = caps[1].parse().map_err(|_| {
        RuntreeError::new(
            "CONFIG_INVALID",
            format!("Invalid duration number \"{value}\""),
            ExitCode::InvalidArgs,
        )
    })?;
    let mult = match &caps[2] {
        "ms" => 1,
        "s" => 1_000,
        "m" => 60_000,
        _ => unreachable!(),
    };
    Ok(amount.saturating_mul(mult))
}

fn default_true() -> bool {
    true
}

fn default_dot() -> String {
    ".".to_string()
}

fn default_tld() -> String {
    "localhost".to_string()
}

fn default_ready_status() -> u16 {
    200
}

fn default_ready_timeout() -> String {
    "20s".to_string()
}

fn default_ready_interval() -> String {
    "250ms".to_string()
}

fn default_health_interval() -> String {
    "30s".to_string()
}

fn default_health_timeout() -> String {
    "5s".to_string()
}

fn default_health_failures() -> u32 {
    3
}

fn default_stop_timeout() -> String {
    "5s".to_string()
}

fn default_max_restarts() -> u32 {
    5
}

fn default_task_timeout() -> String {
    "2m".to_string()
}

fn default_worktree_setup_timeout() -> String {
    "5m".to_string()
}

fn is_true(v: &bool) -> bool {
    *v
}

fn is_default_worktree_setup_timeout(v: &str) -> bool {
    v == "5m"
}

fn default_verify_timeout() -> String {
    "15s".to_string()
}

fn default_prereq_timeout() -> String {
    "10s".to_string()
}

fn default_env_command_ttl() -> String {
    "15m".to_string()
}

fn default_env_command_timeout() -> String {
    "15s".to_string()
}

fn is_default_route_mode(m: &RouteMode) -> bool {
    *m == RouteMode::Proxy
}

fn default_http_method() -> String {
    "GET".to_string()
}

fn default_proxy_url() -> String {
    "http://127.0.0.1:9090".to_string()
}

fn default_no_proxy() -> String {
    "127.0.0.1,localhost".to_string()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Default)]
#[serde(rename_all = "lowercase")]
pub enum ServiceScope {
    #[default]
    Worktree,
    Shared,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Default)]
#[serde(rename_all = "lowercase")]
pub enum SplitLayout {
    #[default]
    Horizontal,
    Vertical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Default)]
pub enum StopSignal {
    #[default]
    SIGINT,
    SIGTERM,
}

/// Crash auto-restart policy for a service runner PTY.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Default)]
#[serde(rename_all = "kebab-case")]
pub enum RestartPolicy {
    /// Never restart automatically (default; immediate fail-fast reporting).
    #[default]
    Never,
    /// Restart with exponential backoff when the process exits with a non-zero code.
    OnFailure,
    /// Always restart with exponential backoff unless stopped explicitly by `runtree stop`.
    Always,
}

/// Single named TCP port entry: either `"auto"` for dynamic loopback allocation or a fixed port number.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum PortSpec {
    Fixed(u16),
    Auto(String),
}

/// Named TCP ports allocated for services with additional listeners (e.g. `rpc` and `metrics`).
/// Accepts either a list of dynamic port names (`["db", "metrics"]`) or a map (`{ db: "auto", admin: 9090 }`).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum ServicePortsConfig {
    List(Vec<String>),
    Map(BTreeMap<String, PortSpec>),
}

impl ServicePortsConfig {
    /// Returns `(port_name, optional_fixed_port)` pairs in deterministic order.
    pub fn normalized_entries(&self) -> Vec<(String, Option<u16>)> {
        match self {
            Self::List(names) => names.iter().map(|n| (n.clone(), None)).collect(),
            Self::Map(map) => map
                .iter()
                .map(|(k, spec)| match spec {
                    PortSpec::Fixed(p) => (k.clone(), Some(*p)),
                    PortSpec::Auto(_) => (k.clone(), None),
                })
                .collect(),
        }
    }
}

/// Clickable link or native app deep link opened via `runtree open <id>`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum LinkTarget {
    /// URL template opened in the default browser (supports `{{ url }}`, `{{ services.<id>.url }}`, `{{ env.<VAR> }}`, `{{ worktree.slug }}`).
    Url(String),
    /// Structured link target with optional native `app` and display `label`.
    Detailed(LinkTargetObject),
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct LinkTargetObject {
    /// URL or deep link template (e.g. `{{ origin }}/dashboard`).
    pub url: String,
    /// Optional native macOS application name passed to `open -a`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    /// Human-readable display label shown in the TUI and `runtree open --list`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Optional query parameters merged cleanly onto `url` (supports `{{ ... }}` templates and preserves existing query parameters like `?schema=public`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub query: BTreeMap<String, String>,
}

/// Custom built-in PTY split pane inside a service workspace (defaults to runner + interactive debug shell).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SplitConfig {
    /// Label for this PTY split pane.
    pub name: String,
    /// If true, runs the service command in this pane (defaults to the first split).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<bool>,
    /// Optional startup command for a secondary/debug split pane.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// Subdirectory relative to the service dir for this split pane.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dir: Option<String>,
    /// Relative split size percentage (10-90) inside the service workspace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u8>,
}

/// Routing strategy for HTTP/HTTPS services.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Default)]
#[serde(rename_all = "lowercase")]
pub enum RouteMode {
    /// Route through `runtree`'s built-in collision-free HTTP/WS/TLS reverse proxy (`*.localhost:1356`).
    #[default]
    Proxy,
    /// Direct app-served HTTP/HTTPS on an allocated (or fixed `appPort`) port using the app's own domain/TLS without `runtree`'s reverse proxy.
    Direct,
}

/// URL protocol for `route.mode: direct` services.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum RouteProtocol {
    Http,
    Https,
}

/// Enable HTTP/HTTPS service routing (`true` inherits top-level `routing.mode`, or pass a detailed object).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum ServiceRouteConfig {
    Enabled(bool),
    Detailed(ServiceRouteObject),
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ServiceRouteObject {
    /// Routing mode override (`proxy` uses built-in reverse proxy; `direct` serves directly from the app on an allocated or fixed port). Defaults to top-level `routing.mode`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<RouteMode>,
    /// Protocol for `mode: direct` services (`http` or `https`; defaults to `https` when `routing.https: true`, else `http`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protocol: Option<RouteProtocol>,
    /// Public hostname for `mode: direct` services (e.g. `"dev.example.test"`; defaults to `routing.host` or `"localhost"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    /// Optional entry URL path appended to `{{ origin }}` to form `{{ url }}` and the auto-registered link (e.g. `"/app"`). Distinct from proxy-mode `paths:`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Optional explicit bind host injected into `$HOST` / CLI `--host` flag (defaults to `"127.0.0.1"` in `proxy` mode; omitted in `direct` mode so existing framework host configs like `vite.config.*` `server.host` are preserved).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bind_host: Option<String>,
    /// Optional subdomain prefix before `<project>` in `proxy` mode (e.g. `"api"` -> `api.<project>.localhost`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subdomain: Option<String>,
    /// Explicit base route name overriding `<subdomain>.<project>` in `proxy` mode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Optional URL path prefixes routed directly to this service on the same host in `proxy` mode (e.g. `["/api", "/socket.io", "/collab"]`).
    /// Longest matching prefix wins, bypassing frontend dev proxies and CORS with zero source-file changes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    /// When true (default), allocates an isolated port, injects `$PORT` (and `$HOST` in proxy mode), and injects CLI port flags for known dev frameworks.
    #[serde(default = "default_true")]
    pub inject_flags: bool,
    /// Custom env var name for the allocated port (default `PORT`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port_var: Option<String>,
    /// Custom env var name for the bind host (default `HOST`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_var: Option<String>,
    /// Fixed port when the app cannot bind a dynamic `$PORT` (fails with `PORT_IN_USE` if another worktree/process holds it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_port: Option<u16>,
    /// Auto-register a link under this service ID in `runtree open` and `runtree url` (default `true`; set `false` for internal API/WS mounts).
    #[serde(default = "default_true")]
    pub link: bool,
}

/// Accepts either a plain `.env` file path (`".env"`) or an object with `required: true` (`{ path: ".env.staging", required: true }`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum EnvFileEntry {
    /// Path to an optional `.env` file relative to worktree/service directory.
    Path(String),
    /// Structured `.env` file entry allowing `required: true` fail-fast enforcement.
    Detailed(EnvFileObject),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct EnvFileObject {
    /// Path to the `.env` file relative to worktree/service directory (e.g. `".env.staging"`).
    pub path: String,
    /// When `true`, missing file fails resolution with `REQUIRED_ENV_FILE_MISSING` instead of silently falling back (recommended for remote envs like `staging`/`production`).
    #[serde(default)]
    pub required: bool,
}

impl EnvFileEntry {
    pub fn path(&self) -> &str {
        match self {
            Self::Path(p) => p.as_str(),
            Self::Detailed(obj) => obj.path.as_str(),
        }
    }

    pub fn is_required(&self) -> bool {
        match self {
            Self::Path(_) => false,
            Self::Detailed(obj) => obj.required,
        }
    }
}

/// Output format produced by an `envCommand:` secret/config bootstrap command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum EnvCommandFormat {
    /// Detect JSON object when trimmed stdout starts with `{`, otherwise parse as dotenv `KEY=VALUE` lines (default).
    #[default]
    Auto,
    /// Parse stdout as a flat JSON object (`{"KEY": "VAL", ...}`; nested objects/arrays are compact-JSON serialized for `envJsonPatch:`).
    Json,
    /// Parse stdout as dotenv `KEY=VALUE` lines (`export ` prefix and quotes supported).
    Dotenv,
}

/// Detailed dynamic environment bootstrap command (`envCommand:`) cached strictly in daemon RAM (never written to disk).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct EnvCommandObject {
    /// Shell command or inline script that prints environment variables to stdout (e.g. `"doppler secrets download --no-file --format json"` or `"aws secretsmanager get-secret-value ..."`).
    pub command: String,
    /// Optional interpreter for `command` (e.g. `"node"`, `"python3"`, `"bash"`; default `/bin/sh`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell: Option<String>,
    /// Output parser format (`auto` default | `json` | `dotenv`).
    #[serde(default)]
    pub format: EnvCommandFormat,
    /// In-memory daemon cache TTL (e.g. `"15m"`, `"5m"`, `"0s"` to disable caching; default `"15m"`). Stored in daemon RAM only; cleared on `runtree daemon stop` or bypassed with `--refresh-env`.
    #[serde(default = "default_env_command_ttl")]
    pub ttl: String,
    /// Command execution timeout (default `"15s"`).
    #[serde(default = "default_env_command_timeout")]
    pub timeout: String,
    /// When `true` (default), failure aborts resolution with `ENV_COMMAND_FAILED` (bypassable under `--dry-run --allow-missing-env`).
    #[serde(default = "default_true")]
    pub required: bool,
    /// Optional actionable hint shown if the command fails (e.g. `"Run `doppler login` or `aws sso login`"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

/// Dynamic environment variable command (plain command string or `{ command, shell, format, ttl, timeout, required, hint }`).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum EnvCommandConfig {
    Command(String),
    Object(EnvCommandObject),
}

impl EnvCommandConfig {
    pub fn command(&self) -> &str {
        match self {
            Self::Command(s) => s.as_str(),
            Self::Object(o) => o.command.as_str(),
        }
    }

    pub fn shell(&self) -> Option<&str> {
        match self {
            Self::Command(_) => None,
            Self::Object(o) => o.shell.as_deref(),
        }
    }

    pub fn format(&self) -> EnvCommandFormat {
        match self {
            Self::Command(_) => EnvCommandFormat::Auto,
            Self::Object(o) => o.format,
        }
    }

    pub fn ttl(&self) -> &str {
        match self {
            Self::Command(_) => "15m",
            Self::Object(o) => o.ttl.as_str(),
        }
    }

    pub fn timeout(&self) -> &str {
        match self {
            Self::Command(_) => "15s",
            Self::Object(o) => o.timeout.as_str(),
        }
    }

    pub fn is_required(&self) -> bool {
        match self {
            Self::Command(_) => true,
            Self::Object(o) => o.required,
        }
    }

    pub fn hint(&self) -> Option<&str> {
        match self {
            Self::Command(_) => None,
            Self::Object(o) => o.hint.as_deref(),
        }
    }
}

/// Accepts either a single string or a list of strings in YAML/JSON.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum StringOrVec {
    Single(String),
    Multiple(Vec<String>),
}

impl StringOrVec {
    pub fn to_vec(&self) -> Vec<String> {
        match self {
            Self::Single(s) => vec![s.clone()],
            Self::Multiple(v) => v.clone(),
        }
    }
}

/// Readiness probe awaited before starting dependent services.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReadyCheckConfig {
    /// TCP `host:port` readiness target (e.g. `"127.0.0.1:5432"` or `"127.0.0.1:6379"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tcp: Option<String>,
    /// Optional payload sent after connecting to `tcp` (e.g. `"PING\r\n"`; supports `{{ ... }}` templates unless `interpolate: false`). Requires `tcp`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tcp_send: Option<String>,
    /// Optional substring expected in the TCP response or greeting banner (e.g. `"PONG"`). Works with or without `tcpSend`. Requires `tcp`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tcp_expect: Option<String>,
    /// HTTP/HTTPS readiness URL template (e.g. `"{{ internalUrl }}/api/health"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub http: Option<String>,
    /// Optional HTTP request headers sent on `http` readiness probes (supports `{{ ... }}` templates).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub headers: BTreeMap<String, String>,
    /// Optional substring(s) that MUST appear in the HTTP response body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_contains: Option<StringOrVec>,
    /// Optional substring(s) that MUST NOT appear in the HTTP response body (e.g. `"Something went wrong"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_not_contains: Option<StringOrVec>,
    /// Optional JSON dot-path assertions on the HTTP response body: exact equality (e.g. `{ "status": "ok", "info.database.status": "up" }`) or matcher objects (`{ "$exists": true }`, `{ "$nonEmpty": true }`, `{ "$ne": null }`, `{ "$contains": "sub" }`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub json: BTreeMap<String, Value>,
    /// Command readiness probe executed in `ready.dir` (or the service's `dir`) with the service's resolved environment or `envFrom` service env. Must exit 0 when ready.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// Optional interpreter for `command` (e.g. `"node"`, `"node --input-type=module"`, `"python3"`, `"bash"`, `"ruby"`, `"bun"`, `"php"`; default `/bin/sh`). Runs `command` directly as an inline script with zero shell quoting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell: Option<String>,
    /// Optional working directory relative to worktree/repo root for `command` probes (defaults to the service's `dir`; lets DB probes run inside e.g. `apps/server` so project packages resolve cleanly).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dir: Option<String>,
    /// Optional service ID whose resolved environment variables `command` probes inherit (merged on top of this service's env).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env_from: Option<String>,
    /// When `false`, passes `command` verbatim without expanding `{{ ... }}` or `${VAR}` (useful for inline JS/bash scripts; default `true`).
    #[serde(default = "default_true")]
    pub interpolate: bool,
    /// Expected HTTP status code for `http` readiness checks (default 200).
    #[serde(default = "default_ready_status")]
    pub status: u16,
    /// Maximum wait duration before failing with exit code 6 (`ReadyTimeout`).
    #[serde(default = "default_ready_timeout")]
    pub timeout: String,
    /// Polling interval between readiness probes.
    #[serde(default = "default_ready_interval")]
    pub interval: String,
}

/// Action taken by the daemon when continuous `health:` checks reach `failures` consecutive failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum HealthAction {
    /// Mark service `unhealthy` in `status` & TUI without restarting its process (default).
    #[default]
    Warn,
    /// Restart the managed runner process group automatically (respects `maxRestarts`; never restarts external services).
    Restart,
}

/// Detailed continuous post-start health check configuration.
/// When `tcp`, `http`, and `command` are all omitted, inherits the service's `ready:` probe automatically.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ServiceHealthObject {
    /// Optional TCP `host:port` health probe override (inherits `ready:` when all probe targets are omitted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tcp: Option<String>,
    /// Optional payload sent after connecting to `tcp` (requires `tcp`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tcp_send: Option<String>,
    /// Optional expected substring in TCP response/banner (requires `tcp`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tcp_expect: Option<String>,
    /// Optional HTTP/HTTPS health probe URL template (e.g. `"{{ origin }}/health"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub http: Option<String>,
    /// Optional HTTP request headers sent on `http` health probes.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub headers: BTreeMap<String, String>,
    /// Optional substring(s) that MUST appear in the HTTP response body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_contains: Option<StringOrVec>,
    /// Optional substring(s) that MUST NOT appear in the HTTP response body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_not_contains: Option<StringOrVec>,
    /// Optional JSON dot-path assertions on the HTTP response body.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub json: BTreeMap<String, Value>,
    /// Optional shell/interpreter command health probe (must exit 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// Optional interpreter for `command` (e.g. `"node"`, `"python3"`, `"bash"`; default `/bin/sh`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell: Option<String>,
    /// Optional working directory relative to worktree/repo root for `command` health probes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dir: Option<String>,
    /// Optional service ID whose resolved environment variables `command` probes inherit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env_from: Option<String>,
    /// When `false`, passes `command`/`tcpSend`/`tcpExpect` verbatim without template expansion (default `true`).
    #[serde(default = "default_true")]
    pub interpolate: bool,
    /// Expected HTTP status code for `http` health probes (default 200).
    #[serde(default = "default_ready_status")]
    pub status: u16,
    /// Polling interval between continuous health checks (minimum `"1s"`, default `"30s"`).
    #[serde(default = "default_health_interval")]
    pub interval: String,
    /// Per-probe timeout before counting a failure (minimum `"200ms"`, default `"5s"`).
    #[serde(default = "default_health_timeout")]
    pub timeout: String,
    /// Consecutive failures required to transition from `degraded` to `unhealthy` and trigger `action` (default 3).
    #[serde(default = "default_health_failures")]
    pub failures: u32,
    /// Action taken once `failures` consecutive health checks fail (`warn` default | `restart`).
    #[serde(default)]
    pub action: HealthAction,
}

impl ServiceHealthObject {
    pub fn has_explicit_probe(&self) -> bool {
        self.tcp.is_some() || self.http.is_some() || self.command.is_some()
    }
}

/// Optional continuous post-start health check (`true` reuses `ready:` with defaults; `false` disables; or detailed object).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum ServiceHealthConfig {
    Enabled(bool),
    Detailed(ServiceHealthObject),
}

/// Optional post-start smoke check run after all services become ready (`runtree start` and `runtree verify`).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct VerifyCheckConfig {
    /// Short human-readable description shown in verify output.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// HTTP/HTTPS URL template checked after all services are ready (e.g. `"{{ services.client.url }}/"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub http: Option<String>,
    /// HTTP method for `http` verification checks (default `"GET"`).
    #[serde(default = "default_http_method")]
    pub method: String,
    /// Optional HTTP request headers (supports `{{ ... }}` templates).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub headers: BTreeMap<String, String>,
    /// Optional HTTP request body for POST/PUT/PATCH checks (string with `{{ ... }}` templates, or structured JSON value serialized with `Content-Type: application/json`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<Value>,
    /// Expected HTTP status code (default 200).
    #[serde(default = "default_ready_status")]
    pub status: u16,
    /// Optional substring(s) that MUST appear in the HTTP response body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_contains: Option<StringOrVec>,
    /// Optional substring(s) that MUST NOT appear in the HTTP response body (e.g. `"Something went wrong"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_not_contains: Option<StringOrVec>,
    /// Optional JSON dot-path assertions on the HTTP response body: exact equality or matcher objects (`{ "$exists": true }`, `{ "$nonEmpty": true }`, `{ "$ne": null }`, `{ "$contains": "sub" }`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub json: BTreeMap<String, Value>,
    /// Optional command check (executed in `dir` with resolved env; must exit 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// Optional interpreter for `command` (e.g. `"node"`, `"node --input-type=module"`, `"python3"`, `"bash"`, `"ruby"`, `"bun"`, `"php"`; default `/bin/sh`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell: Option<String>,
    /// Working directory relative to worktree root for `command` checks (default `"."`).
    #[serde(default = "default_dot")]
    pub dir: String,
    /// Optional service ID whose resolved environment variables this check inherits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env_from: Option<String>,
    /// When `false`, passes `command` verbatim without `{{ ... }}` or `${VAR}` expansion (default `true`).
    #[serde(default = "default_true")]
    pub interpolate: bool,
    /// Maximum runtime for this check before failing (default `"15s"`).
    #[serde(default = "default_verify_timeout")]
    pub timeout: String,
}

/// Hints for detecting processes started outside `runtree` (`origin: "external"`).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct DetectRuleConfig {
    /// Fixed TCP listening port used to detect an externally started process. When set, `process` strictly filters listeners on this port (never matches unrelated non-listening processes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// Case-insensitive substring or `/regex/` matched against the OS command line. With `port`, the listener itself must match, including any port-forwarding process. Readiness never enables external detection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub process: Option<String>,
    /// Require the external process CWD to be inside the service directory. Defaults to true except for shared services with a fixed detection port.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub match_cwd: Option<bool>,
}

/// A service has no runtime defaults shared between environments.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ServiceDefinition {
    /// Complete, independent definitions. Select an environment explicitly, even when there is only one.
    pub environments: BTreeMap<String, ServiceEnvironment>,
}

pub type Selections = BTreeMap<String, String>;

/// One complete environment: a managed command, endpoint or configuration provider.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ServiceEnvironment {
    /// Existing HTTP(S) endpoint. Supplies URL properties without launching or detecting a process.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Values exposed through `{{ services.<id>.exports.<name> }}` before startup. Without command or url this is a configuration-only environment.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub exports: BTreeMap<String, String>,
    /// Smoke checks included only when this environment is selected. Defaults envFrom to the owning service.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub verify: BTreeMap<String, VerifyCheckConfig>,
    /// Machine checks included by `doctor --services` when this environment is selected.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub prerequisites: BTreeMap<String, PrerequisiteCheckConfig>,
    /// Include this selection in the run's protected-environment confirmation.
    #[serde(default)]
    pub confirm: bool,
    /// Working directory relative to the worktree root (or repo root for `scope: shared`).
    #[serde(default = "default_dot")]
    pub dir: String,
    /// Command executed in this service's runner PTY pane.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub command: String,
    /// `worktree` isolates each resolved run; `shared` reference-counts one compatible process per repository, service and environment.
    #[serde(default)]
    pub scope: ServiceScope,
    /// Split direction between the runner PTY pane and secondary debug shell pane(s).
    #[serde(default)]
    pub layout: SplitLayout,
    /// Custom PTY splits for this service workspace (defaults to runner + interactive debug shell).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub splits: Option<Vec<SplitConfig>>,
    /// Selected services that must start (and pass `ready`) first. This never adds services to a run.
    #[serde(default)]
    pub depends_on: Vec<String>,
    /// One-shot task IDs (defined under top-level `tasks:`) executed sequentially after `dependsOn` are ready and right before launching this service.
    #[serde(default)]
    pub before_start: Vec<String>,
    /// One-shot task IDs (defined under top-level `tasks:`) executed sequentially right after this service starts and passes its `ready` probe (e.g. `seed`, warmup, or webhook setup), before dependent services start and before `verify:` runs.
    #[serde(default)]
    pub after_ready: Vec<String>,
    /// Enable built-in collision-free HTTP/WS/TLS routing for this service.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<ServiceRouteConfig>,
    /// Optional named TCP ports to allocate for non-HTTP / stateful services (e.g. `ports: [db]` or `ports: { db: auto, metrics: 9090 }`).
    /// Exposed via `{{ ports.<name> }}`, `{{ services.<id>.ports.<name> }}`, and `RUNTREE_PORT_<SVC>_<NAME>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ports: Option<ServicePortsConfig>,
    /// Service-specific environment variables (supports `{{ ... }}` templates, `${VAR:-fallback}`, and `${VAR:?message}`).
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// Structured JSON environment variables (recursively interpolates `{{ ... }}` / `${...}` strings and serializes as compact JSON).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env_json: BTreeMap<String, Value>,
    /// RFC 7396 JSON merge patches applied onto existing JSON-encoded environment variables from `envFiles` / inherited `env`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env_json_patch: BTreeMap<String, Value>,
    /// Ordered `.env` files (plain path or `{ path, required: true }`). Paths can reference `{{ services.<id>.environment }}`.
    #[serde(default)]
    pub env_files: Vec<EnvFileEntry>,
    /// Optional dynamic environment command (Doppler, 1Password, AWS Secrets Manager, Vault) evaluated after `envFiles` and cached strictly in daemon RAM.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env_command: Option<EnvCommandConfig>,
    /// Names or trailing-wildcard prefixes excluded from loaded and inherited variables. Explicit `env` values still apply.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env_exclude: Vec<String>,
    /// Env var names forwarded from the invoking client's shell (in addition to `PATH`, which is always forwarded unless overridden).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env_passthrough: Vec<String>,
    /// When `true`, forwards the full invoking client shell environment into this service before applying `.env` / `env:` overrides.
    #[serde(default)]
    pub inherit_env: bool,
    /// Optional readiness probe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready: Option<ReadyCheckConfig>,
    /// Optional continuous post-start health monitoring (`true` reuses `ready:` with defaults, or detailed `{ http/tcp/command, interval, timeout, failures, action }`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub health: Option<ServiceHealthConfig>,
    /// Opt in to using a matching, externally owned process instead of running command.
    #[serde(
        default,
        rename = "reuseExternal",
        skip_serializing_if = "Option::is_none"
    )]
    pub detect: Option<DetectRuleConfig>,
    /// Named links opened with `runtree open <id>`. Routed services auto-register a link under their service ID.
    #[serde(default)]
    pub links: BTreeMap<String, LinkTarget>,
    /// Graceful signal sent when stopping this service.
    #[serde(default)]
    pub stop_signal: StopSignal,
    /// Grace period before escalating to SIGTERM and SIGKILL.
    #[serde(default = "default_stop_timeout")]
    pub stop_timeout: String,
    /// Crash auto-restart policy (`never`, `on-failure`, or `always`).
    #[serde(default)]
    pub restart: RestartPolicy,
    /// Maximum consecutive auto-restart attempts before marking the service exited (resets after 30s uptime; default 5).
    #[serde(default = "default_max_restarts")]
    pub max_restarts: u32,
}

/// Service definition managed inside its own built-in PTY workspace.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ServiceConfig {
    /// Working directory relative to the worktree root (or repo root for `scope: shared`).
    #[serde(default = "default_dot")]
    pub dir: String,
    /// Command executed in this service's runner PTY pane.
    pub command: String,
    /// `worktree` starts an isolated instance per worktree; `shared` starts one ref-counted instance per repository and environment. External reuse requires `detect`.
    #[serde(default)]
    pub scope: ServiceScope,
    /// Split direction between the runner PTY pane and secondary debug shell pane(s).
    #[serde(default)]
    pub layout: SplitLayout,
    /// Custom PTY splits for this service workspace (defaults to runner + interactive debug shell).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub splits: Option<Vec<SplitConfig>>,
    /// Service IDs that must start (and pass `ready`) first. Disabled dependencies in an environment are pruned automatically.
    #[serde(default)]
    pub depends_on: Vec<String>,
    /// One-shot task IDs (defined under top-level `tasks:`) executed sequentially after `dependsOn` are ready and right before launching this service.
    #[serde(default)]
    pub before_start: Vec<String>,
    /// One-shot task IDs (defined under top-level `tasks:`) executed sequentially right after this service starts and passes its `ready` probe (e.g. `seed`, warmup, or webhook setup), before dependent services start and before `verify:` runs.
    #[serde(default)]
    pub after_ready: Vec<String>,
    /// Enable built-in collision-free HTTP/WS/TLS routing for this service.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<ServiceRouteConfig>,
    /// Optional named TCP ports to allocate for non-HTTP / stateful services (e.g. `ports: [db]` or `ports: { db: auto, metrics: 9090 }`).
    /// Exposed via `{{ ports.<name> }}`, `{{ services.<id>.ports.<name> }}`, and `RUNTREE_PORT_<SVC>_<NAME>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ports: Option<ServicePortsConfig>,
    /// Service-specific environment variables (supports `{{ ... }}` templates, `${VAR:-fallback}`, and `${VAR:?message}`).
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// Structured JSON environment variables (recursively interpolates `{{ ... }}` / `${...}` strings and serializes as compact JSON).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env_json: BTreeMap<String, Value>,
    /// RFC 7396 JSON merge patches applied onto existing JSON-encoded environment variables from `envFiles` / inherited `env`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env_json_patch: BTreeMap<String, Value>,
    /// Optional `.env` files loaded for this service (plain path string or `{ path, required: true }`).
    #[serde(default)]
    pub env_files: Vec<EnvFileEntry>,
    /// Optional dynamic environment command (Doppler, 1Password, AWS Secrets Manager, Vault) evaluated after `envFiles` and cached strictly in daemon RAM.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env_command: Option<EnvCommandConfig>,
    /// Optional env var names or trailing-wildcard prefixes (e.g. `API_TOKEN`, `PRIVATE_*`) excluded from inherited root/environment/`.env` variables for this service (explicit `services.<id>.env` and `serviceOverrides.<id>.env` still apply).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env_exclude: Vec<String>,
    /// Env var names forwarded from the invoking client's shell (in addition to `PATH`, which is always forwarded unless overridden).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env_passthrough: Vec<String>,
    /// When `true`, forwards the full invoking client shell environment into this service before applying `.env` / `env:` overrides.
    #[serde(default)]
    pub inherit_env: bool,
    /// Optional readiness probe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready: Option<ReadyCheckConfig>,
    /// Optional continuous post-start health monitoring (`true` reuses `ready:` with defaults, or detailed `{ http/tcp/command, interval, timeout, failures, action }`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub health: Option<ServiceHealthConfig>,
    /// Optional external process detection hints.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detect: Option<DetectRuleConfig>,
    /// Named links opened with `runtree open <id>`. Routed services auto-register a link under their service ID.
    #[serde(default)]
    pub links: BTreeMap<String, LinkTarget>,
    /// Graceful signal sent when stopping this service.
    #[serde(default)]
    pub stop_signal: StopSignal,
    /// Grace period before escalating to SIGTERM and SIGKILL.
    #[serde(default = "default_stop_timeout")]
    pub stop_timeout: String,
    /// Crash auto-restart policy (`never`, `on-failure`, or `always`).
    #[serde(default)]
    pub restart: RestartPolicy,
    /// Maximum consecutive auto-restart attempts before marking the service exited (resets after 30s uptime; default 5).
    #[serde(default = "default_max_restarts")]
    pub max_restarts: u32,
}

/// Per-environment overrides applied on top of a base service definition.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, Default)]
#[serde(rename_all = "camelCase")]
pub struct ServiceOverrideConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env_json: Option<BTreeMap<String, Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env_json_patch: Option<BTreeMap<String, Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env_files: Option<Vec<EnvFileEntry>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env_command: Option<EnvCommandConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<ServiceRouteConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready: Option<ReadyCheckConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub health: Option<ServiceHealthConfig>,
    /// Override or clear service links for this environment: `{}` clears all inherited base links; `{ db: null }` removes a single inherited link; `{ db: "https://..." }` overrides or adds a link.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub links: Option<BTreeMap<String, Option<LinkTarget>>>,
    /// Override `beforeStart` tasks for this environment (set `[]` to clear base tasks, e.g. skip local migrations in staging).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before_start: Option<Vec<String>>,
    /// Override `afterReady` tasks for this environment (set `[]` to clear base post-ready tasks, e.g. skip local seeding in staging).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after_ready: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restart: Option<RestartPolicy>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_restarts: Option<u32>,
}

/// One-shot lifecycle task runnable via `runtree run <task>` or `services.<id>.beforeStart`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct TaskConfig {
    /// Working directory relative to the worktree root.
    #[serde(default = "default_dot")]
    pub dir: String,
    /// One-shot command or inline multiline script executed to completion (must exit 0 on success). Specify either `command` or `file`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// Optional interpreter for `command` (e.g. `"node"`, `"node --input-type=module"`, `"python3"`, `"bash"`, `"ruby"`, `"bun"`, `"php"`; default `/bin/sh`). Passes `command` directly as argv with zero shell quoting so scripts stay inside `runtree.yaml`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell: Option<String>,
    /// Optional path to a script file relative to `dir` / worktree root (prefer inline `shell:` + `command: |` to keep setup in a single `runtree.yaml` file). Specify either `file` or `command`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// When `false`, passes `command` verbatim without expanding `{{ ... }}` or `${VAR}` (useful for inline JS/bash scripts; default `true`).
    #[serde(default = "default_true")]
    pub interpolate: bool,
    /// Short description shown in `runtree run` help and dry-run previews.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Optional service ID whose resolved environment variables this task inherits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env_from: Option<String>,
    /// Optional service IDs expected to be running before executing this task via `runtree run`.
    #[serde(default)]
    pub depends_on: Vec<String>,
    /// Task-specific environment variables.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// Structured JSON environment variables for this task.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env_json: BTreeMap<String, Value>,
    /// RFC 7396 JSON merge patches applied onto inherited JSON-encoded environment variables for this task.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env_json_patch: BTreeMap<String, Value>,
    /// Optional `.env` files loaded for this task (plain path string or `{ path, required: true }`).
    #[serde(default)]
    pub env_files: Vec<EnvFileEntry>,
    /// Maximum runtime allowed for this one-shot task before timing out.
    #[serde(default = "default_task_timeout")]
    pub timeout: String,
    /// Override whether this task requires confirmation (defaults to the target environment `confirm` setting).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirm: Option<bool>,
}

/// Deployment topology (e.g. `local`, `staging`, `production`).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct EnvironmentConfig {
    /// Marks this environment as default when `--env` is omitted (also omits env prefix from routed URLs).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<bool>,
    /// Short description shown in interactive pickers and agent skill docs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// 6-hex-digit color exposed via `{{ env.color }}`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Ordered subset of service IDs enabled in this environment.
    pub services: Vec<String>,
    /// Environment-wide `.env` files loaded in order (later files override earlier ones; use `{ path: ".env.staging", required: true }` to fail fast if absent).
    #[serde(default)]
    pub env_files: Vec<EnvFileEntry>,
    /// Optional dynamic environment command evaluated for this environment after `envFiles` (cached strictly in daemon RAM).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env_command: Option<EnvCommandConfig>,
    /// Environment-wide variables (supports `{{ worktree.slug }}`, `{{ services.<id>.url }}`, `${VAR:-fallback}`).
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// Environment-wide structured JSON variables (interpolated and serialized as compact JSON).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env_json: BTreeMap<String, Value>,
    /// Environment-wide RFC 7396 JSON merge patches applied onto existing JSON-encoded variables.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env_json_patch: BTreeMap<String, Value>,
    /// Environment-level links opened via `runtree open <id>`.
    #[serde(default)]
    pub links: BTreeMap<String, LinkTarget>,
    /// Per-service command/env/route/ready/link overrides for this environment.
    #[serde(default)]
    pub service_overrides: BTreeMap<String, ServiceOverrideConfig>,
    /// Optional environment-specific post-start `verify:` smoke checks (merged on top of root `verify:`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub verify: BTreeMap<String, VerifyCheckConfig>,
    /// When true (recommended for staging/production), requires confirmation or `--yes` (exit code 4 otherwise).
    #[serde(default)]
    pub confirm: bool,
}

/// Optional HTTP/HTTPS intercepting proxy configuration (e.g. Proxyman, Charles, mitmproxy).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProxyConfig {
    /// Inject `HTTP_PROXY` / `HTTPS_PROXY` into all services by default (can also be toggled per-run with `--proxy`).
    #[serde(default)]
    pub enabled: bool,
    /// Local intercepting proxy URL (e.g. Proxyman default `http://127.0.0.1:9090`).
    #[serde(default = "default_proxy_url")]
    pub url: String,
    /// Path to proxy root CA PEM certificate (supports `~/` expansion; mirrored to `NODE_EXTRA_CA_CERTS`, `SSL_CERT_FILE`, `REQUESTS_CA_BUNDLE`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ca_cert: Option<String>,
    /// Value for `NO_PROXY` when proxy injection is active.
    #[serde(default = "default_no_proxy")]
    pub no_proxy: String,
}

/// Optional personal link-opening preferences (recommended in `~/.runtree/config.yaml` or gitignored `runtree.local.yaml`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct OpenPreferencesConfig {
    /// Additional URI schemes trusted for native links. Only honored in personal `~/.runtree/config.yaml` or `~/.runtree/projects/<hash>/config.yaml`. Use scheme names without `:`. Repository and `runtree.local.*` settings cannot authorize schemes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trusted_schemes: Vec<String>,
    /// Override the native application launched for a URI scheme. Set `"none"` to print/copy the URL instead of launching an external app.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub schemes: BTreeMap<String, String>,
    /// Remap a native application name referenced by a repo's `links.<id>.app`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub apps: BTreeMap<String, String>,
}

pub fn is_trustable_uri_scheme(name: &str) -> bool {
    name.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"+.-".contains(&b))
        && !matches!(name.to_ascii_lowercase().as_str(),
            "file" | "javascript" | "vbscript" | "data" | "blob" | "about" | "shell")
}

/// Declarative machine/environment prerequisite verified by `runtree doctor --services`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PrerequisiteCheckConfig {
    /// Short human-readable description shown in `runtree doctor --services`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Shell command or inline script that must exit 0 (runs with caller `PATH`/env; output is scrubbed and only shown on failure).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// Optional interpreter for `command` (e.g. `"node"`, `"python3"`, `"bash"`; default `/bin/sh`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell: Option<String>,
    /// File or directory path that must exist (supports `~/` expansion and worktree/repo-relative paths).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// Hostname that must resolve via OS DNS (e.g. `"dev.example.test"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    /// When `true` alongside `host`, also requires DNS to resolve to a loopback IP (`127.0.0.1` or `::1`).
    #[serde(default)]
    pub expect_loopback: bool,
    /// Optional list of environment names where this check applies (empty = all environments).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub environments: Vec<String>,
    /// Optional service ID — skip this check when that service is already running externally (e.g. skip VPN/AWS check when an external tunnel is reused).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skip_if_reused: Option<String>,
    /// Actionable remediation hint shown when this check fails (e.g. `"aws sso login --profile production"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    /// Maximum runtime for `command` checks (default `"10s"`).
    #[serde(default = "default_prereq_timeout")]
    pub timeout: String,
    /// When `true` (default), failure marks `runtree doctor --services` unhealthy (`ok: false`). Set `false` for advisory warnings.
    #[serde(default = "default_true")]
    pub required: bool,
}

/// Global settings for `runtree`'s routing layer (built-in reverse proxy or direct HTTP/HTTPS).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RoutingGlobalConfig {
    /// Enable built-in collision-free reverse-proxy routing across worktrees and environments (explicit per-service `route.mode: direct` still works when `false`).
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Default routing mode inherited by services with `route: true` (`proxy` uses built-in reverse proxy; `direct` serves directly from app ports without a reverse proxy).
    #[serde(default, skip_serializing_if = "is_default_route_mode")]
    pub mode: RouteMode,
    /// Default hostname for `mode: direct` services (e.g. `"dev.example.test"`; defaults to `"localhost"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    /// Enable local HTTPS (built-in local CA in `proxy` mode, or default `https://` protocol in `direct` mode).
    #[serde(default)]
    pub https: bool,
    /// Local domain suffix in `proxy` mode (default `localhost`; set `test` in `~/.runtree/config.yaml` for macOS Proxyman routing).
    #[serde(default = "default_tld")]
    pub tld: String,
    /// Built-in reverse-proxy listening port (defaults to `1356` for HTTP, `1443` for HTTPS; set `443` for port-free HTTPS).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// Bind IP address for the built-in proxy (`"127.0.0.1"` locally; auto-switches to `"0.0.0.0"` in cloud sandboxes/containers; override via `RUNTREE_BIND`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bind: Option<String>,
    /// Optional external public origin (e.g. `"https://1356-abc.e2b.app"`). Auto-detected in Codespaces/E2B/Gitpod/Daytona/Fly or via `RUNTREE_PUBLIC_URL`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub public_url: Option<String>,
    /// Optional worktree slug served when requests arrive via an external cloud/tunnel/IP `Host` header (defaults to the main/active worktree).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_worktree: Option<String>,
    /// Optional custom TLS certificate path (e.g. mkcert); must be paired with `key`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cert: Option<String>,
    /// Optional custom TLS private key path; must be paired with `cert`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// When `true` in `proxy` mode, rewrites eligible upstream `Set-Cookie` headers to `Domain=<project>.<tld>` (skipping `__Host-` cookies). Session reuse depends on browser policy and application state. Defaults to `false`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub share_cookies: bool,
}

impl Default for RoutingGlobalConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            mode: RouteMode::Proxy,
            host: None,
            https: false,
            tld: default_tld(),
            port: None,
            bind: None,
            public_url: None,
            default_worktree: None,
            cert: None,
            key: None,
            share_cookies: false,
        }
    }
}

impl RoutingGlobalConfig {
    pub fn effective_port(&self) -> u16 {
        self.port.unwrap_or(if self.https {
            DEFAULT_HTTPS_PROXY_PORT
        } else {
            DEFAULT_HTTP_PROXY_PORT
        })
    }

    pub fn scheme(&self) -> &'static str {
        if self.https { "https" } else { "http" }
    }
}

/// Worktree hydration and removal automation hooks executed by `runtree start` (lazy auto-hydration),
/// Structured `worktree.postCreate` hook with optional input files for automatic lockfile-drift re-runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PostCreateHookObject {
    /// Repo-relative output directories. Only a successful clone of every declared output can satisfy the initial hook; omitted or empty outputs disable clone-based skipping.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outputs: Vec<String>,
    /// Shell command executed inside the worktree root.
    pub command: String,
    /// Optional repo-relative file paths (e.g. `["frontend/pnpm-lock.yaml", "frontend/.npmrc"]`) hashed to detect lockfile/config drift across `git pull` or branch switches. When omitted, `runtree` infers lockfiles and config files automatically across `pnpm`, `npm`, `yarn`, `bun`, `uv`/`poetry`/`pip`, `cargo`, `bundle`, `go`, and `composer`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inputs: Option<Vec<String>>,
    /// Automatically inject non-interactive CLI flags for recognized package managers (e.g. `--config.confirmModulesPurge=false` on `pnpm install`). Defaults to `true`.
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub inject_flags: bool,
    /// Allow skipping the initial hook when all declared `outputs` were cloned and watched `inputs` match main. Set `false` to force the initial hook even after cloning.
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub skip_on_clone: bool,
}

/// Accepts a plain command string or `{ command, inputs, outputs, injectFlags, skipOnClone }`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum PostCreateHook {
    /// Plain shell command executed in the worktree (lockfile inputs are inferred automatically for known package managers).
    Command(String),
    /// Structured `postCreate` hook with optional explicit `inputs` and `injectFlags` toggle.
    Object(PostCreateHookObject),
}

impl PostCreateHook {
    pub fn outputs(&self) -> &[String] {
        match self {
            Self::Command(_) => &[],
            Self::Object(o) => &o.outputs,
        }
    }

    pub fn command(&self) -> &str {
        match self {
            Self::Command(s) => s.as_str(),
            Self::Object(o) => o.command.as_str(),
        }
    }

    pub fn inputs(&self) -> Option<&[String]> {
        match self {
            Self::Command(_) => None,
            Self::Object(o) => o.inputs.as_deref(),
        }
    }

    pub fn inject_flags(&self) -> bool {
        match self {
            Self::Command(_) => true,
            Self::Object(o) => o.inject_flags,
        }
    }

    pub fn skip_on_clone(&self) -> bool {
        match self {
            Self::Command(_) => true,
            Self::Object(o) => o.skip_on_clone,
        }
    }
}

/// Worktree lifecycle hooks executed automatically on first `runtree start` (lazy hydration),
/// `runtree wt setup`, `runtree wt new`, `runtree wt rm`, and `runtree wt gc`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeHooksConfig {
    /// Parent directory for `runtree wt new` worktrees (defaults to `../<repo>-worktrees`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_dir: Option<String>,
    /// Automatically hydrate unhydrated worktrees and re-run `postCreate` hooks whose lockfile/config inputs changed on `runtree start` before loading `.env` files (default `true`; opt out per-run with `--no-setup`).
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub auto_hydrate: bool,
    /// Per-command timeout for `postCreate` hooks (default `"5m"`).
    #[serde(
        default = "default_worktree_setup_timeout",
        skip_serializing_if = "is_default_worktree_setup_timeout"
    )]
    pub setup_timeout: String,
    /// Repo-relative gitignored files or dirs copied (using OS Copy-on-Write when available, falling back to regular copy) from the main worktree into linked worktrees (e.g. `[".env", "backend/.env"]`). Skips files that already exist unless `--force` is passed. If empty and `.worktreeinclude` exists at the repo root, gitignored files matching `.worktreeinclude` are copied automatically.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub copy: Vec<String>,
    /// Repo-relative heavy dependency or build-cache directories (e.g. `["node_modules", "backend/node_modules", ".next/cache"]`) seeded strictly via OS Copy-on-Write (`clonefile(2)` on macOS APFS, `ioctl(FICLONE)` on Linux Btrfs/XFS) with zero initial disk duplication. Skipped cleanly (never byte-copied) on non-CoW filesystems like `ext4` or cross-volume mounts, falling back to `postCreate`. Avoid Python `.venv` (hardcoded shebangs — prefer `uv sync --frozen`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clone: Vec<String>,
    /// Advanced escape hatch: repo-relative paths symlinked into linked worktrees (for large read-only assets/models only — never symlink `node_modules` or `.venv`; use `clone` or `postCreate` instead).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub symlink: Vec<String>,
    /// Shell commands or `{ command, inputs, outputs, injectFlags, skipOnClone }` objects executed after hydration and re-run when watched inputs change. Only hooks with explicit outputs can skip the initial run after cloning.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub post_create: Vec<PostCreateHook>,
    /// Shell commands executed inside a worktree right before `runtree wt rm` deletes it (e.g. dropping per-worktree DBs or `docker compose down -v`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pre_remove: Vec<String>,
    /// Shell commands executed from the main repo root by `runtree wt gc` after a worktree directory was deleted externally (expanded with the deleted worktree's cached `{{ worktree.slug }}`, `{{ worktree.dbSlug }}`, `{{ worktree.slot }}`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub post_remove: Vec<String>,
}

impl Default for WorktreeHooksConfig {
    fn default() -> Self {
        Self {
            base_dir: None,
            auto_hydrate: true,
            setup_timeout: default_worktree_setup_timeout(),
            copy: Vec::new(),
            clone: Vec::new(),
            symlink: Vec::new(),
            post_create: Vec::new(),
            pre_remove: Vec::new(),
            post_remove: Vec::new(),
        }
    }
}

/// Root configuration for `runtree` (`runtree.yaml`, `runtree.jsonc`, or `runtree.json`).
///
/// Supported template variables across `env`, `envJson`, `envJsonPatch`, `command`, `ready`, `verify`, `links`, `tasks`, and `worktree` hooks:
/// `{{ project }}`, `{{ worktree.slug }}`, `{{ worktree.dbSlug }}`, `{{ worktree.slot }}`, `{{ worktree.slot % N }}`,
/// `{{ worktree.branch }}`, `{{ worktree.path }}`, `{{ worktree.mainPath }}`, `{{ env.name }}`, `{{ env.color }}`,
/// `{{ env.<VAR> }}`, `{{ origin }}`, `{{ wsOrigin }}`, `{{ url }}`, `{{ localUrl }}`, `{{ publicUrl }}`, `{{ hostname }}`,
/// `{{ port }}`, `{{ internalUrl }}`, `{{ ports.<name> }}`, `{{ services.<id>.origin }}`, `{{ services.<id>.wsOrigin }}`,
/// `{{ services.<id>.url }}`, `{{ services.<id>.localUrl }}`, `{{ services.<id>.publicUrl }}`, `{{ services.<id>.hostname }}`,
/// `{{ services.<id>.port }}`, `{{ services.<id>.internalUrl }}`, `{{ services.<id>.ports.<name> }}`,
/// `${VAR:-fallback}`, and `${VAR:?message}`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RuntreeConfig {
    /// Schema version (must be `1`).
    pub version: u32,
    /// Short project slug used in routed hostnames and deployment identifiers.
    pub project: String,
    /// Optional project-specific onboarding/operating notes surfaced by `runtree prompt operate`, `runtree prompt onboard`, and optional `SKILL.md`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    /// Global routing settings (built-in reverse proxy or direct HTTP/HTTPS).
    #[serde(default)]
    pub routing: RoutingGlobalConfig,
    /// Optional HTTP/HTTPS intercepting proxy configuration (recommended in `~/.runtree/config.yaml` or `~/.runtree/projects/<hash>/config.yaml`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy: Option<ProxyConfig>,
    /// Optional personal link-opening app/scheme overrides (recommended in `~/.runtree/config.yaml` or `~/.runtree/projects/<hash>/config.yaml`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open: Option<OpenPreferencesConfig>,
    /// Worktree creation/removal automation hooks.
    #[serde(default)]
    pub worktree: WorktreeHooksConfig,
    /// Optional declarative machine/environment prerequisite checks verified by `runtree doctor --services`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub prerequisites: BTreeMap<String, PrerequisiteCheckConfig>,
    /// Global `.env` files loaded for every environment (lowest precedence; plain path string or `{ path, required: true }`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env_files: Vec<EnvFileEntry>,
    /// Optional global dynamic environment command (e.g. Doppler, 1Password, AWS Secrets Manager) evaluated after `envFiles` and cached strictly in daemon RAM.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env_command: Option<EnvCommandConfig>,
    /// Global environment variables shared across all environments (overridden by `environments.<env>.env` and `services.<id>.env`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
    /// Global structured JSON environment variables (interpolated and serialized as compact JSON).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env_json: BTreeMap<String, Value>,
    /// Global RFC 7396 JSON merge patches applied onto existing JSON-encoded variables from global `envFiles`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env_json_patch: BTreeMap<String, Value>,
    /// Env var names forwarded from the invoking client's shell to all services (in addition to `PATH`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env_passthrough: Vec<String>,
    /// Map of service ID -> service configuration.
    pub services: BTreeMap<String, ServiceConfig>,
    /// Optional map of one-shot task ID -> task configuration (e.g. `migrate`, `seed`).
    #[serde(default)]
    pub tasks: BTreeMap<String, TaskConfig>,
    /// Optional post-start smoke checks run after all services become ready (and via `runtree verify`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub verify: BTreeMap<String, VerifyCheckConfig>,
    /// Map of environment name (e.g. `local`, `staging`, `production`) -> environment topology.
    pub environments: BTreeMap<String, EnvironmentConfig>,
}

impl RuntreeConfig {
    /// Performs full semantic and security validation after deserialization.
    pub fn validate(&self) -> RuntreeResult<()> {
        if self.open.as_ref().is_some_and(|p| p.trusted_schemes.iter().any(|s| !is_trustable_uri_scheme(s))) {
            return Err(RuntreeError::new("CONFIG_INVALID",
                "open.trustedSchemes contains an invalid or prohibited URI scheme", ExitCode::InvalidArgs)
                .with_hint("Use bare native scheme names such as `my-editor` in your personal preferences."));
        }
        if self.version != 1 {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                format!("Unsupported config version {}; expected 1", self.version),
                ExitCode::InvalidArgs,
            ));
        }
        if self.project.trim().is_empty()
            || self.project.len() > 64
            || self.project.contains('/')
            || self.project.contains('\\')
            || self.project.contains("..")
            || self.project.chars().any(|c| c.is_control())
        {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                "`project` must be 1..=64 characters without path separators, `..`, or control characters",
                ExitCode::InvalidArgs,
            ));
        }
        if !is_valid_tld(&self.routing.tld) {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                format!("Invalid routing.tld \"{}\"", self.routing.tld),
                ExitCode::InvalidArgs,
            ));
        }
        if let Some(ref host) = self.routing.host {
            if !is_valid_direct_host(host) {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!(
                        "Invalid routing.host \"{host}\": expected a hostname or IP without scheme, port, or path (e.g. \"local.example.io\" or \"localhost\")"
                    ),
                    ExitCode::InvalidArgs,
                ));
            }
        }
        if self.routing.port == Some(0) {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                "Invalid routing.port 0: port must be between 1 and 65535",
                ExitCode::InvalidArgs,
            ));
        }
        if let Some(ref bind) = self.routing.bind {
            if bind.trim().parse::<std::net::IpAddr>().is_err() {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!(
                        "Invalid routing.bind \"{bind}\": expected an IP address like \"127.0.0.1\" or \"0.0.0.0\""
                    ),
                    ExitCode::InvalidArgs,
                ));
            }
        }
        if let Some(ref public_url) = self.routing.public_url {
            let trimmed = public_url.trim();
            if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!(
                        "Invalid routing.publicUrl \"{public_url}\": must start with \"http://\" or \"https://\""
                    ),
                    ExitCode::InvalidArgs,
                ));
            }
        }
        if self.routing.cert.is_some() != self.routing.key.is_some() {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                "routing.cert and routing.key must be provided together",
                ExitCode::InvalidArgs,
            ));
        }
        if self.services.is_empty() {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                "Configuration must define at least one service",
                ExitCode::InvalidArgs,
            ));
        }
        if self.environments.is_empty() {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                "Configuration must define at least one environment",
                ExitCode::InvalidArgs,
            ));
        }
        validate_env_keys(&self.env, "env")?;
        validate_json_env_keys(&self.env_json, "envJson")?;
        validate_json_env_keys(&self.env_json_patch, "envJsonPatch")?;
        validate_env_files(&self.env_files, "envFiles")?;
        if let Some(ref ec) = self.env_command {
            validate_env_command(ec, "envCommand")?;
        }
        parse_duration_ms(&self.worktree.setup_timeout)?;
        for (idx, rel) in self.worktree.clone.iter().enumerate() {
            let trimmed = rel.trim();
            let p = std::path::Path::new(trimmed);
            let is_git_meta = trimmed == ".git"
                || trimmed.starts_with(".git/")
                || trimmed.starts_with("./.git/");
            if trimmed.is_empty()
                || is_git_meta
                || p.is_absolute()
                || p.components()
                    .any(|c| matches!(c, std::path::Component::ParentDir))
            {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!(
                        "worktree.clone[{idx}] path \"{rel}\" must be a relative path inside the repository (not `.git`, no leading `/` or `..`)"
                    ),
                    ExitCode::InvalidArgs,
                ));
            }
        }
        for (idx, hook) in self.worktree.post_create.iter().enumerate() {
            for output in hook.outputs() {
                let path = std::path::Path::new(output.trim());
                if path.is_absolute() || path.file_name().is_none()
                    || path.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
                    return Err(RuntreeError::new("CONFIG_INVALID",
                        format!("worktree.postCreate[{idx}].outputs must be relative directories inside the repository"),
                        ExitCode::InvalidArgs));
                }
            }
            if hook.command().trim().is_empty() {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!("worktree.postCreate[{idx}] command cannot be empty"),
                    ExitCode::InvalidArgs,
                ));
            }
            if let Some(inputs) = hook.inputs() {
                for inp in inputs {
                    let trimmed = inp.trim();
                    let p = std::path::Path::new(trimmed);
                    if trimmed.is_empty()
                        || p.is_absolute()
                        || p.components()
                            .any(|c| matches!(c, std::path::Component::ParentDir))
                    {
                        return Err(RuntreeError::new(
                            "CONFIG_INVALID",
                            format!(
                                "worktree.postCreate[{idx}] input \"{inp}\" must be a non-empty relative path inside the repository (no leading `/` or `..`)"
                            ),
                            ExitCode::InvalidArgs,
                        ));
                    }
                }
            }
        }
        for key in &self.env_passthrough {
            if !is_valid_env_key(key) {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!("Invalid env key \"{key}\" in envPassthrough"),
                    ExitCode::InvalidArgs,
                ));
            }
        }

        for (svc_id, svc) in &self.services {
            if !is_valid_identifier(svc_id) {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!("Invalid service ID \"{svc_id}\""),
                    ExitCode::InvalidArgs,
                ));
            }
            if svc.command.trim().is_empty() {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!("Service \"{svc_id}\" command cannot be empty"),
                    ExitCode::InvalidArgs,
                ));
            }
            validate_env_keys(&svc.env, &format!("services.{svc_id}.env"))?;
            validate_json_env_keys(&svc.env_json, &format!("services.{svc_id}.envJson"))?;
            validate_json_env_keys(
                &svc.env_json_patch,
                &format!("services.{svc_id}.envJsonPatch"),
            )?;
            validate_env_files(&svc.env_files, &format!("services.{svc_id}.envFiles"))?;
            if let Some(ref ec) = svc.env_command {
                validate_env_command(ec, &format!("services.{svc_id}.envCommand"))?;
            }
            for key in &svc.env_passthrough {
                if !is_valid_env_key(key) {
                    return Err(RuntreeError::new(
                        "CONFIG_INVALID",
                        format!("Invalid env key \"{key}\" in services.{svc_id}.envPassthrough"),
                        ExitCode::InvalidArgs,
                    ));
                }
            }
            parse_duration_ms(&svc.stop_timeout)?;
            if let Some(ready) = &svc.ready {
                validate_ready_check(ready, &self.services, &format!("services.{svc_id}.ready"))?;
            }
            if let Some(health) = &svc.health {
                validate_health_check(
                    health,
                    svc.ready.is_some(),
                    &self.services,
                    &format!("services.{svc_id}.health"),
                )?;
            }
            if let Some(route) = &svc.route {
                validate_route_config(
                    route,
                    self.routing.mode,
                    &format!("services.{svc_id}.route"),
                )?;
            }
            if let Some(ports_cfg) = &svc.ports {
                match ports_cfg {
                    ServicePortsConfig::List(names) => {
                        for name in names {
                            if !is_valid_identifier(name) {
                                return Err(RuntreeError::new(
                                    "CONFIG_INVALID",
                                    format!("Invalid port name \"{name}\" in services.{svc_id}.ports"),
                                    ExitCode::InvalidArgs,
                                ));
                            }
                        }
                    }
                    ServicePortsConfig::Map(map) => {
                        for (name, spec) in map {
                            if !is_valid_identifier(name) {
                                return Err(RuntreeError::new(
                                    "CONFIG_INVALID",
                                    format!("Invalid port name \"{name}\" in services.{svc_id}.ports"),
                                    ExitCode::InvalidArgs,
                                ));
                            }
                            match spec {
                                PortSpec::Fixed(0) => {
                                    return Err(RuntreeError::new(
                                        "CONFIG_INVALID",
                                        format!("Port \"{name}\" in services.{svc_id}.ports must be >= 1 or \"auto\""),
                                        ExitCode::InvalidArgs,
                                    ));
                                }
                                PortSpec::Fixed(_) => {}
                                PortSpec::Auto(s) if s.trim().eq_ignore_ascii_case("auto") => {}
                                PortSpec::Auto(other) => {
                                    return Err(RuntreeError::new(
                                        "CONFIG_INVALID",
                                        format!(
                                            "Invalid port spec \"{other}\" for services.{svc_id}.ports.{name}: expected \"auto\" or a port number"
                                        ),
                                        ExitCode::InvalidArgs,
                                    ));
                                }
                            }
                        }
                    }
                }
            }
            if let Some(splits) = &svc.splits {
                if splits.is_empty() {
                    return Err(RuntreeError::new(
                        "CONFIG_INVALID",
                        format!("services.{svc_id}.splits cannot be empty when specified"),
                        ExitCode::InvalidArgs,
                    ));
                }
                for split in splits {
                    if let Some(sz) = split.size {
                        if !(10..=90).contains(&sz) {
                            return Err(RuntreeError::new(
                                "CONFIG_INVALID",
                                format!(
                                    "services.{svc_id}.splits.\"{}\" size must be between 10 and 90",
                                    split.name
                                ),
                                ExitCode::InvalidArgs,
                            ));
                        }
                    }
                }
            }
            for dep in &svc.depends_on {
                if !self.services.contains_key(dep) {
                    return Err(RuntreeError::new(
                        "CONFIG_INVALID",
                        format!("Service \"{svc_id}\" dependsOn unknown service \"{dep}\""),
                        ExitCode::InvalidArgs,
                    ));
                }
            }
            for task_id in &svc.before_start {
                if !self.tasks.contains_key(task_id) {
                    return Err(RuntreeError::new(
                        "CONFIG_INVALID",
                        format!("Service \"{svc_id}\" beforeStart references unknown task \"{task_id}\""),
                        ExitCode::InvalidArgs,
                    ));
                }
            }
            for task_id in &svc.after_ready {
                if !self.tasks.contains_key(task_id) {
                    return Err(RuntreeError::new(
                        "CONFIG_INVALID",
                        format!("Service \"{svc_id}\" afterReady references unknown task \"{task_id}\""),
                        ExitCode::InvalidArgs,
                    ));
                }
            }
        }

        for (task_id, task) in &self.tasks {
            if !is_valid_identifier(task_id) {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!("Invalid task ID \"{task_id}\""),
                    ExitCode::InvalidArgs,
                ));
            }
            let has_cmd = task
                .command
                .as_deref()
                .map(|c| !c.trim().is_empty())
                .unwrap_or(false);
            let has_file = task
                .file
                .as_deref()
                .map(|f| !f.trim().is_empty())
                .unwrap_or(false);
            if has_cmd == has_file {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!(
                        "Task \"{task_id}\" must specify exactly one of non-empty \"command\" or \"file\""
                    ),
                    ExitCode::InvalidArgs,
                ));
            }
            if let Some(ref f) = task.file {
                let p = std::path::Path::new(f.trim());
                if p.is_absolute()
                    || p.components()
                        .any(|c| matches!(c, std::path::Component::ParentDir))
                {
                    return Err(RuntreeError::new(
                        "CONFIG_INVALID",
                        format!(
                            "Task \"{task_id}\" file \"{f}\" must be a relative path inside the repository (no leading `/` or `..`)"
                        ),
                        ExitCode::InvalidArgs,
                    ));
                }
            }
            validate_env_keys(&task.env, &format!("tasks.{task_id}.env"))?;
            validate_json_env_keys(&task.env_json, &format!("tasks.{task_id}.envJson"))?;
            validate_json_env_keys(
                &task.env_json_patch,
                &format!("tasks.{task_id}.envJsonPatch"),
            )?;
            validate_env_files(&task.env_files, &format!("tasks.{task_id}.envFiles"))?;
            parse_duration_ms(&task.timeout)?;
            if let Some(env_from) = &task.env_from {
                if !self.services.contains_key(env_from) {
                    return Err(RuntreeError::new(
                        "CONFIG_INVALID",
                        format!("Task \"{task_id}\" envFrom references unknown service \"{env_from}\""),
                        ExitCode::InvalidArgs,
                    ));
                }
            }
            for dep in &task.depends_on {
                if !self.services.contains_key(dep) {
                    return Err(RuntreeError::new(
                        "CONFIG_INVALID",
                        format!("Task \"{task_id}\" dependsOn unknown service \"{dep}\""),
                        ExitCode::InvalidArgs,
                    ));
                }
            }
        }

        for (check_id, check) in &self.verify {
            validate_verify_check(check_id, check, &self.services, &format!("verify.{check_id}"))?;
        }

        for (prereq_id, prereq) in &self.prerequisites {
            validate_prerequisite_check(
                prereq_id,
                prereq,
                &self.services,
                &self.environments,
                &format!("prerequisites.{prereq_id}"),
            )?;
        }

        for (env_name, env_cfg) in &self.environments {
            if !is_valid_identifier(env_name) {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!("Invalid environment name \"{env_name}\""),
                    ExitCode::InvalidArgs,
                ));
            }
            if env_cfg.services.is_empty() {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!("Environment \"{env_name}\" must list at least one service"),
                    ExitCode::InvalidArgs,
                ));
            }
            validate_env_keys(&env_cfg.env, &format!("environments.{env_name}.env"))?;
            validate_json_env_keys(&env_cfg.env_json, &format!("environments.{env_name}.envJson"))?;
            validate_json_env_keys(
                &env_cfg.env_json_patch,
                &format!("environments.{env_name}.envJsonPatch"),
            )?;
            validate_env_files(&env_cfg.env_files, &format!("environments.{env_name}.envFiles"))?;
            if let Some(ref ec) = env_cfg.env_command {
                validate_env_command(ec, &format!("environments.{env_name}.envCommand"))?;
            }
            for svc_id in &env_cfg.services {
                if !self.services.contains_key(svc_id) {
                    return Err(RuntreeError::new(
                        "CONFIG_INVALID",
                        format!("Environment \"{env_name}\" references unknown service \"{svc_id}\""),
                        ExitCode::InvalidArgs,
                    ));
                }
            }
            for (svc_id, ov) in &env_cfg.service_overrides {
                if !self.services.contains_key(svc_id) {
                    return Err(RuntreeError::new(
                        "CONFIG_INVALID",
                        format!(
                            "Environment \"{env_name}\" serviceOverrides references unknown service \"{svc_id}\""
                        ),
                        ExitCode::InvalidArgs,
                    ));
                }
                if let Some(env_map) = &ov.env {
                    validate_env_keys(
                        env_map,
                        &format!("environments.{env_name}.serviceOverrides.{svc_id}.env"),
                    )?;
                }
                if let Some(env_json_map) = &ov.env_json {
                    validate_json_env_keys(
                        env_json_map,
                        &format!("environments.{env_name}.serviceOverrides.{svc_id}.envJson"),
                    )?;
                }
                if let Some(env_json_patch_map) = &ov.env_json_patch {
                    validate_json_env_keys(
                        env_json_patch_map,
                        &format!("environments.{env_name}.serviceOverrides.{svc_id}.envJsonPatch"),
                    )?;
                }
                if let Some(ov_files) = &ov.env_files {
                    validate_env_files(
                        ov_files,
                        &format!("environments.{env_name}.serviceOverrides.{svc_id}.envFiles"),
                    )?;
                }
                if let Some(ref ec) = ov.env_command {
                    validate_env_command(
                        ec,
                        &format!("environments.{env_name}.serviceOverrides.{svc_id}.envCommand"),
                    )?;
                }
                if let Some(ready) = &ov.ready {
                    validate_ready_check(
                        ready,
                        &self.services,
                        &format!("environments.{env_name}.serviceOverrides.{svc_id}.ready"),
                    )?;
                }
                if let Some(health) = &ov.health {
                    let has_ready = ov.ready.is_some()
                        || self
                            .services
                            .get(svc_id)
                            .map(|s| s.ready.is_some())
                            .unwrap_or(false);
                    validate_health_check(
                        health,
                        has_ready,
                        &self.services,
                        &format!("environments.{env_name}.serviceOverrides.{svc_id}.health"),
                    )?;
                }
                if let Some(route) = &ov.route {
                    validate_route_config(
                        route,
                        self.routing.mode,
                        &format!("environments.{env_name}.serviceOverrides.{svc_id}.route"),
                    )?;
                }
                if let Some(before) = &ov.before_start {
                    for task_id in before {
                        if !self.tasks.contains_key(task_id) {
                            return Err(RuntreeError::new(
                                "CONFIG_INVALID",
                                format!(
                                    "Environment \"{env_name}\" override for \"{svc_id}\" beforeStart references unknown task \"{task_id}\""
                                ),
                                ExitCode::InvalidArgs,
                            ));
                        }
                    }
                }
                if let Some(after) = &ov.after_ready {
                    for task_id in after {
                        if !self.tasks.contains_key(task_id) {
                            return Err(RuntreeError::new(
                                "CONFIG_INVALID",
                                format!(
                                    "Environment \"{env_name}\" override for \"{svc_id}\" afterReady references unknown task \"{task_id}\""
                                ),
                                ExitCode::InvalidArgs,
                            ));
                        }
                    }
                }
            }
            for (check_id, check) in &env_cfg.verify {
                validate_verify_check(
                    check_id,
                    check,
                    &self.services,
                    &format!("environments.{env_name}.verify.{check_id}"),
                )?;
            }
        }

        Ok(())
    }
}

fn validate_env_keys(env: &BTreeMap<String, String>, path: &str) -> RuntreeResult<()> {
    for key in env.keys() {
        if !is_valid_env_key(key) {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                format!(
                    "Invalid environment variable name \"{key}\" at {path}: must match ^[A-Za-z_][A-Za-z0-9_]*$"
                ),
                ExitCode::InvalidArgs,
            ));
        }
    }
    Ok(())
}

fn validate_json_env_keys(env: &BTreeMap<String, Value>, path: &str) -> RuntreeResult<()> {
    for key in env.keys() {
        if !is_valid_env_key(key) {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                format!(
                    "Invalid environment variable name \"{key}\" at {path}: must match ^[A-Za-z_][A-Za-z0-9_]*$"
                ),
                ExitCode::InvalidArgs,
            ));
        }
    }
    Ok(())
}

fn validate_prerequisite_check(
    prereq_id: &str,
    prereq: &PrerequisiteCheckConfig,
    services: &BTreeMap<String, ServiceConfig>,
    environments: &BTreeMap<String, EnvironmentConfig>,
    path: &str,
) -> RuntreeResult<()> {
    if !is_valid_identifier(prereq_id) {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            format!("Invalid prerequisite ID \"{prereq_id}\""),
            ExitCode::InvalidArgs,
        ));
    }
    let has_cmd = prereq
        .command
        .as_deref()
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    let has_file = prereq
        .file
        .as_deref()
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    let has_host = prereq
        .host
        .as_deref()
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    if !has_cmd && !has_file && !has_host {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            format!("{path} must specify at least one of \"command\", \"file\", or \"host\""),
            ExitCode::InvalidArgs,
        ));
    }
    if prereq.expect_loopback && !has_host {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            format!("{path}.expectLoopback requires \"host\" to be configured"),
            ExitCode::InvalidArgs,
        ));
    }
    if let Some(ref host) = prereq.host {
        if !is_valid_direct_host(host) {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                format!(
                    "Invalid host \"{host}\" at {path}.host: expected a hostname without scheme, port, or path"
                ),
                ExitCode::InvalidArgs,
            ));
        }
    }
    if let Some(ref svc_id) = prereq.skip_if_reused {
        if !services.contains_key(svc_id) {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                format!("{path}.skipIfReused references unknown service \"{svc_id}\""),
                ExitCode::InvalidArgs,
            ));
        }
    }
    for env_name in &prereq.environments {
        if !environments.contains_key(env_name) {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                format!("{path}.environments references unknown environment \"{env_name}\""),
                ExitCode::InvalidArgs,
            ));
        }
    }
    parse_duration_ms(&prereq.timeout)?;
    Ok(())
}

fn validate_env_files(files: &[EnvFileEntry], path: &str) -> RuntreeResult<()> {
    for entry in files {
        if entry.path().trim().is_empty() {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                format!("Empty envFile path at {path}"),
                ExitCode::InvalidArgs,
            ));
        }
    }
    Ok(())
}

fn validate_env_command(cfg: &EnvCommandConfig, path: &str) -> RuntreeResult<()> {
    if cfg.command().trim().is_empty() {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            format!("{path}.command cannot be empty"),
            ExitCode::InvalidArgs,
        ));
    }
    parse_duration_ms(cfg.ttl())?;
    let timeout_ms = parse_duration_ms(cfg.timeout())?;
    if timeout_ms < 200 {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            format!("{path}.timeout must be at least \"200ms\" (got \"{}\")", cfg.timeout()),
            ExitCode::InvalidArgs,
        ));
    }
    Ok(())
}

fn validate_ready_check(
    ready: &ReadyCheckConfig,
    services: &BTreeMap<String, ServiceConfig>,
    path: &str,
) -> RuntreeResult<()> {
    if ready.tcp.is_none() && ready.http.is_none() && ready.command.is_none() {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            format!("{path} must specify at least one of \"tcp\", \"http\", or \"command\""),
            ExitCode::InvalidArgs,
        ));
    }
    if (ready.tcp_send.is_some() || ready.tcp_expect.is_some()) && ready.tcp.is_none() {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            format!("{path}.tcpSend / tcpExpect require \"tcp\" to be configured"),
            ExitCode::InvalidArgs,
        ));
    }
    if let Some(ref env_from) = ready.env_from {
        if !services.contains_key(env_from) {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                format!("{path}.envFrom references unknown service \"{env_from}\""),
                ExitCode::InvalidArgs,
            ));
        }
    }
    if let Some(ref cmd) = ready.command {
        if cmd.trim().is_empty() {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                format!("{path}.command cannot be empty"),
                ExitCode::InvalidArgs,
            ));
        }
    }
    if !(100..=599).contains(&ready.status) {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            format!("{path}.status must be between 100 and 599"),
            ExitCode::InvalidArgs,
        ));
    }
    parse_duration_ms(&ready.timeout)?;
    parse_duration_ms(&ready.interval)?;
    Ok(())
}

fn validate_health_check(
    health: &ServiceHealthConfig,
    has_ready: bool,
    services: &BTreeMap<String, ServiceConfig>,
    path: &str,
) -> RuntreeResult<()> {
    match health {
        ServiceHealthConfig::Enabled(false) => Ok(()),
        ServiceHealthConfig::Enabled(true) => {
            if !has_ready {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!(
                        "{path}: true requires a `ready:` probe on this service (or specify explicit http/tcp/command fields on `health:`)"
                    ),
                    ExitCode::InvalidArgs,
                )
                .with_hint(
                    "Add a `ready:` check on this service, or configure `health: { http: \"...\" }` directly.",
                ));
            }
            Ok(())
        }
        ServiceHealthConfig::Detailed(obj) => {
            if !obj.has_explicit_probe() && !has_ready {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!(
                        "{path} must specify at least one of \"tcp\", \"http\", or \"command\" (or the service must define a `ready:` probe to inherit)"
                    ),
                    ExitCode::InvalidArgs,
                )
                .with_hint(
                    "Set `http`, `tcp`, or `command` on `health:`, or add a `ready:` probe on this service.",
                ));
            }
            if (obj.tcp_send.is_some() || obj.tcp_expect.is_some()) && obj.tcp.is_none() {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!("{path}.tcpSend / tcpExpect require \"tcp\" to be configured"),
                    ExitCode::InvalidArgs,
                ));
            }
            if let Some(ref env_from) = obj.env_from {
                if !services.contains_key(env_from) {
                    return Err(RuntreeError::new(
                        "CONFIG_INVALID",
                        format!("{path}.envFrom references unknown service \"{env_from}\""),
                        ExitCode::InvalidArgs,
                    ));
                }
            }
            if let Some(ref cmd) = obj.command {
                if cmd.trim().is_empty() {
                    return Err(RuntreeError::new(
                        "CONFIG_INVALID",
                        format!("{path}.command cannot be empty"),
                        ExitCode::InvalidArgs,
                    ));
                }
            }
            if !(100..=599).contains(&obj.status) {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!("{path}.status must be between 100 and 599"),
                    ExitCode::InvalidArgs,
                ));
            }
            let interval_ms = parse_duration_ms(&obj.interval)?;
            if interval_ms < 1_000 {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!("{path}.interval must be at least \"1s\" (got \"{}\")", obj.interval),
                    ExitCode::InvalidArgs,
                ));
            }
            let timeout_ms = parse_duration_ms(&obj.timeout)?;
            if timeout_ms < 200 {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!("{path}.timeout must be at least \"200ms\" (got \"{}\")", obj.timeout),
                    ExitCode::InvalidArgs,
                ));
            }
            if obj.failures == 0 {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!("{path}.failures must be >= 1"),
                    ExitCode::InvalidArgs,
                ));
            }
            Ok(())
        }
    }
}

fn validate_verify_check(
    check_id: &str,
    check: &VerifyCheckConfig,
    services: &BTreeMap<String, ServiceConfig>,
    path: &str,
) -> RuntreeResult<()> {
    if !is_valid_identifier(check_id) {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            format!("Invalid verify check ID \"{check_id}\""),
            ExitCode::InvalidArgs,
        ));
    }
    if check.http.is_none() && check.command.is_none() {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            format!("{path} must specify at least one of \"http\" or \"command\""),
            ExitCode::InvalidArgs,
        ));
    }
    if let Some(ref cmd) = check.command {
        if cmd.trim().is_empty() {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                format!("{path}.command cannot be empty"),
                ExitCode::InvalidArgs,
            ));
        }
    }
    let method_upper = check.method.trim().to_ascii_uppercase();
    if !matches!(
        method_upper.as_str(),
        "GET" | "HEAD" | "POST" | "PUT" | "PATCH" | "DELETE"
    ) {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            format!(
                "{path}.method \"{}\" is unsupported (expected GET, HEAD, POST, PUT, PATCH, or DELETE)",
                check.method
            ),
            ExitCode::InvalidArgs,
        ));
    }
    if !(100..=599).contains(&check.status) {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            format!("{path}.status must be between 100 and 599"),
            ExitCode::InvalidArgs,
        ));
    }
    if let Some(ref env_from) = check.env_from {
        if !services.contains_key(env_from) {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                format!("{path}.envFrom references unknown service \"{env_from}\""),
                ExitCode::InvalidArgs,
            ));
        }
    }
    parse_duration_ms(&check.timeout)?;
    Ok(())
}

fn validate_route_config(
    route: &ServiceRouteConfig,
    global_mode: RouteMode,
    path: &str,
) -> RuntreeResult<()> {
    if let ServiceRouteConfig::Detailed(obj) = route {
        let effective_mode = obj.mode.unwrap_or(global_mode);

        if let Some(ref entry_path) = obj.path {
            let trimmed = entry_path.trim();
            if trimmed.is_empty() || !trimmed.starts_with('/') {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!(
                        "Invalid route path \"{entry_path}\" at {path}.path: must start with \"/\" (e.g. \"/app\")"
                    ),
                    ExitCode::InvalidArgs,
                ));
            }
        }
        if let Some(ref host) = obj.host {
            if !is_valid_direct_host(host) {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!(
                        "Invalid host \"{host}\" at {path}.host: expected a hostname or IP without scheme, port, or path (e.g. \"local.example.io\")"
                    ),
                    ExitCode::InvalidArgs,
                ));
            }
            if effective_mode == RouteMode::Proxy {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!(
                        "{path}.host is only supported with `mode: direct` (current effective mode is `proxy`)"
                    ),
                    ExitCode::InvalidArgs,
                )
                .with_hint(
                    "Set `route.mode: direct` (or top-level `routing.mode: direct`) for custom direct hosts, or use `route.subdomain` / `route.name` in proxy mode.",
                ));
            }
        }
        if let Some(ref bh) = obj.bind_host {
            if !is_valid_direct_host(bh) {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!(
                        "Invalid bindHost \"{bh}\" at {path}.bindHost: expected a bind IP or hostname (e.g. \"127.0.0.1\" or \"0.0.0.0\")"
                    ),
                    ExitCode::InvalidArgs,
                ));
            }
        }
        if effective_mode == RouteMode::Proxy && obj.protocol.is_some() {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                format!(
                    "{path}.protocol only applies to `mode: direct`; in proxy mode configure top-level `routing.https: true` instead"
                ),
                ExitCode::InvalidArgs,
            ));
        }
        if effective_mode == RouteMode::Direct {
            if !obj.paths.is_empty() {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!(
                        "{path}.paths (reverse-proxy path mounts) is only supported in `proxy` mode"
                    ),
                    ExitCode::InvalidArgs,
                )
                .with_hint(
                    "For a direct service entry path (e.g. \"/app\"), use singular `route.path: \"/app\"`, or switch to `mode: proxy`.",
                ));
            }
            if obj.subdomain.is_some() || obj.name.is_some() {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!(
                        "{path}.subdomain / {path}.name only apply to `proxy` mode"
                    ),
                    ExitCode::InvalidArgs,
                )
                .with_hint(
                    "In `direct` mode, set `route.host` (or top-level `routing.host`) instead.",
                ));
            }
        }
        if let Some(sub) = &obj.subdomain {
            if !is_valid_route_name(sub) {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!("Invalid subdomain \"{sub}\" at {path}"),
                    ExitCode::InvalidArgs,
                ));
            }
        }
        if let Some(name) = &obj.name {
            if !is_valid_route_name(name) {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!("Invalid route name \"{name}\" at {path}"),
                    ExitCode::InvalidArgs,
                ));
            }
        }
        if let Some(pv) = &obj.port_var {
            if !is_valid_env_key(pv) {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!("Invalid portVar \"{pv}\" at {path}"),
                    ExitCode::InvalidArgs,
                ));
            }
        }
        if let Some(hv) = &obj.host_var {
            if !is_valid_env_key(hv) {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!("Invalid hostVar \"{hv}\" at {path}"),
                    ExitCode::InvalidArgs,
                ));
            }
        }
        if let Some(port) = obj.app_port {
            if port == 0 {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!("Invalid appPort 0 at {path}"),
                    ExitCode::InvalidArgs,
                ));
            }
        }
        for p in &obj.paths {
            let trimmed = p.trim();
            if trimmed.is_empty() || !trimmed.starts_with('/') {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!("Invalid route path \"{p}\" at {path}.paths: every path prefix must start with \"/\""),
                    ExitCode::InvalidArgs,
                ));
            }
        }
    }
    Ok(())
}

/// Generates the JSON Schema document for `runtree.yaml` / `runtree.json`,
/// used by IDE YAML language servers and `runtree schema`.
pub fn build_runtree_json_schema() -> Value {
    let schema = schema_for!(RuntreeConfig);
    serde_json::to_value(schema).expect("schema serialization should succeed")
}
