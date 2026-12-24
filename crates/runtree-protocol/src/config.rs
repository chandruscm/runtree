use regex::Regex;
use schemars::{JsonSchema, schema_for};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::LazyLock;

use crate::exit_code::{ExitCode, RuntreeError, RuntreeResult};
mod contexts;
pub use contexts::{ContextRecord, Contexts};

pub const DEFAULT_HTTP_PROXY_PORT: u16 = 1356;
pub const DEFAULT_HTTPS_PROXY_PORT: u16 = 1443;

static ENV_KEY_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z_][A-Za-z0-9_]*$").expect("valid env key regex"));
static IDENTIFIER_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-zA-Z0-9][a-zA-Z0-9._-]*$").expect("valid id regex"));
static ROUTE_NAME_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[a-zA-Z0-9](?:[a-zA-Z0-9._-]*[a-zA-Z0-9])?$").expect("valid route regex")
});
static TLD_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-z0-9](?:[a-z0-9.-]*[a-z0-9])?$").expect("valid tld regex"));
static HOSTNAME_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[a-zA-Z0-9](?:[a-zA-Z0-9.-]*[a-zA-Z0-9])?$").expect("valid hostname regex")
});
static DURATION_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(\d+)(ms|s|m)$").expect("valid duration regex"));

pub fn is_valid_env_key(key: &str) -> bool {
    ENV_KEY_RE.is_match(key)
}

/// Validates an entry in `secrets: [...]` (exact env/export key or trailing `*` prefix).
pub fn is_valid_secret_pattern(pattern: &str) -> bool {
    if pattern.is_empty() || (pattern.contains('*') && !pattern.ends_with('*')) {
        return false;
    }
    if let Some(prefix) = pattern.strip_suffix('*') {
        !prefix.is_empty()
            && !prefix.contains('*')
            && (is_valid_env_key(prefix) || is_valid_identifier(prefix))
    } else {
        is_valid_env_key(pattern) || is_valid_identifier(pattern)
    }
}

pub fn is_valid_env_secret_pattern(pattern: &str) -> bool {
    if pattern.is_empty() || (pattern.contains('*') && !pattern.ends_with('*')) {
        return false;
    }
    if let Some(prefix) = pattern.strip_suffix('*') {
        !prefix.is_empty() && !prefix.contains('*') && is_valid_env_key(prefix)
    } else {
        is_valid_env_key(pattern)
    }
}

/// Returns `true` if `key` matches any exact name or trailing `*` prefix in `patterns`.
pub fn matches_secret_pattern(key: &str, patterns: &[String]) -> bool {
    patterns.iter().any(|p| {
        if let Some(prefix) = p.strip_suffix('*') {
            !prefix.is_empty() && key.starts_with(prefix)
        } else {
            key == p
        }
    })
}

pub fn valid_endpoint(raw: &str) -> bool {
    url::Url::parse(raw).is_ok_and(|u| {
        matches!(u.scheme(), "http" | "https")
            && u.host().is_some()
            && u.username().is_empty()
            && u.password().is_none()
    })
}

pub fn has_interpolation(raw: &str) -> bool {
    raw.contains("{{") || raw.contains("${")
}

fn validate_public_url_template(url: &str, path: &str) -> RuntreeResult<()> {
    use crate::template::{CoalesceTerm, parse_expr, scan_templates};

    let spans = scan_templates(url);
    let mut cursor = 0usize;
    for span in &spans {
        let literal = &url[cursor..span.start];
        if has_interpolation(literal) || literal.contains("}}") {
            return Err(endpoint_context_error(path));
        }
        let expr = parse_expr(span.inner).map_err(|e| e.into_runtree_error(path))?;
        if expr.has_null_fallback() {
            return Err(RuntreeError::new(
                "TEMPLATE_INVALID",
                format!("{path}: `?? null` is not allowed in `url`"),
                ExitCode::InvalidArgs,
            )
            .with_detail("field", path.into())
            .with_hint(
                "Provide a non-null fallback such as a string literal, public export, or bound context value in `url`.",
            ));
        }
        for term in expr.terms() {
            match term {
                CoalesceTerm::Literal(_) => {}
                CoalesceTerm::ServiceRef(r) if r.export_key().is_some() => {}
                CoalesceTerm::ContextRef(c) => {
                    let valid = c
                        .strip_prefix("contexts.")
                        .and_then(|rest| rest.split_once('.'))
                        .is_some_and(|(id, tail)| {
                            is_valid_identifier(id)
                                && !id.contains('.')
                                && (tail == "name"
                                    || tail.strip_prefix("values.").is_some_and(|v| {
                                        !v.is_empty()
                                            && v.split('.').all(|seg| {
                                                !seg.is_empty()
                                                    && seg.bytes().all(|b| {
                                                        b.is_ascii_alphanumeric()
                                                            || matches!(b, b'_' | b'-')
                                                    })
                                            })
                                    }))
                        });
                    if !valid {
                        return Err(RuntreeError::new(
                            "TEMPLATE_INVALID",
                            format!("{path}: invalid context reference `{c}` in `url`"),
                            ExitCode::InvalidArgs,
                        )
                        .with_detail("field", path.into())
                        .with_hint(
                            "Use `{{ contexts.<id>.name }}` or `{{ contexts.<id>.values.<key> }}`.",
                        ));
                    }
                }
                _ => return Err(endpoint_context_error(path)),
            }
        }
        cursor = span.end;
    }
    let tail = &url[cursor..];
    if has_interpolation(tail) || tail.contains("}}") {
        return Err(endpoint_context_error(path));
    }
    Ok(())
}

pub fn endpoint_context_error(path: &str) -> RuntreeError {
    RuntreeError::new(
        "TEMPLATE_CONTEXT_UNAVAILABLE",
        format!("{path} requires public configuration available before environment and route resolution"),
        ExitCode::InvalidArgs,
    )
    .with_detail("field", path.into())
    .with_detail("phase", "endpoint".into())
    .with_hint("Use a literal HTTP(S) URL, a public string export or a bound context string. See `runtree docs --schema EnvironmentConfig --field url`.")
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
            "Invalid duration: expected e.g. \"250ms\", \"20s\", or \"2m\"",
            ExitCode::InvalidArgs,
        ));
    };
    let amount: u64 = caps[1].parse().map_err(|_| {
        RuntreeError::new(
            "CONFIG_INVALID",
            "Duration exceeds the supported integer range",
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

fn duration_at(value: &str, field: &str) -> RuntreeResult<u64> {
    parse_duration_ms(value).map_err(|mut err| {
        err.message = format!("{field}: {}", err.message);
        err.with_detail("field", field.into())
            .with_hint("Use an integer followed by ms, s or m.")
    })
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
    "30s".to_string()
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

fn default_logs_command_timeout() -> String {
    "30s".to_string()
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
    Run,
    Worktree,
    Repository,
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
#[serde(rename_all = "camelCase", deny_unknown_fields)]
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
#[serde(rename_all = "camelCase", deny_unknown_fields)]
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
#[serde(rename_all = "camelCase", deny_unknown_fields)]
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
    /// Host for `$HOST` (loopback by default in proxy mode, unset by default in direct mode).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bind_host: Option<String>,
    /// Optional label before `<project>` in `proxy` mode (e.g. `"api"` gives `<run-id>.api.<project>.localhost` on the main checkout).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subdomain: Option<String>,
    /// Explicit base route name overriding `<subdomain>.<project>` in `proxy` mode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Optional URL path prefixes routed to this service on the same host in `proxy` mode (e.g. `["/api", "/ws"]`).
    /// The longest segment-aligned prefix wins.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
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

/// Accepts either a plain `.env` file path (`".env"`) or an object with `required` / `secret` (`{ path: ".env.secrets", required: true, secret: true }`).
/// Relative paths resolve against the service `dir` first, falling back to the worktree root (or repo root for `scope: repository`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum EnvFileEntry {
    /// Path to an optional `.env` file resolved relative to the service `dir` first, falling back to the worktree/repo root.
    Path(String),
    /// Structured `.env` file entry allowing `required: true` fail-fast enforcement and `secret: true` provenance marking.
    Detailed(EnvFileObject),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EnvFileObject {
    /// Path to the `.env` file resolved relative to the service `dir` first, falling back to the worktree/repo root (e.g. `".env.staging"`).
    pub path: String,
    /// When `true`, missing file fails resolution with `REQUIRED_ENV_FILE_MISSING` instead of silently falling back (recommended for remote envs like `staging`/`production`).
    #[serde(default)]
    pub required: bool,
    /// When `true`, marks all variables loaded from this file as secrets for provenance-based redaction across previews, diffs, logs, and errors.
    #[serde(default)]
    pub secret: bool,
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

    pub fn is_secret(&self) -> bool {
        match self {
            Self::Path(_) => false,
            Self::Detailed(obj) => obj.secret,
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
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EnvCommandObject {
    /// Command or inline script that prints environment variables to stdout in the selected format.
    pub command: String,
    /// Exact interpreter and arguments. Inline source is appended as one argument (default `/bin/sh -c`).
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
    /// When `true` (default), treats all variables produced by this command as secrets for provenance-based redaction.
    #[serde(default = "default_true")]
    pub sensitive: bool,
    /// Optional recovery instructions shown if the command fails.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

/// Dynamic environment variable command (plain command string or `{ command, shell, format, ttl, timeout, required, sensitive, hint }`).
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

    pub fn is_sensitive(&self) -> bool {
        match self {
            Self::Command(_) => true,
            Self::Object(o) => o.sensitive,
        }
    }

    pub fn hint(&self) -> Option<&str> {
        match self {
            Self::Command(_) => None,
            Self::Object(o) => o.hint.as_deref(),
        }
    }
}

/// On-demand log commands for a declared `url:` endpoint (never executed during `start`, `status`, `verify`, `logs --summary`, or `logs --all`).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ServiceLogsObject {
    /// One-shot command or inline script that prints recent logs for this endpoint.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// Long-running command or inline script used when `runtree logs <service> -f` is run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream: Option<String>,
    /// Exact interpreter and arguments. Inline source is appended as one argument (default `/bin/sh -c`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell: Option<String>,
    /// Working directory relative to the checkout root (defaults to this environment's `dir`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dir: Option<String>,
    /// Timeout for one-shot `command` pulls (default `"30s"`). Ignored for `-f` `stream`.
    #[serde(default = "default_logs_command_timeout")]
    pub timeout: String,
    /// When `false`, leaves `command` and `stream` literal without `{{ ... }}` or `${...}` expansion.
    #[serde(default = "default_true")]
    pub interpolate: bool,
    /// Optional recovery hint shown when the log command exits non-zero or times out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

/// On-demand logs configuration for a `url:` environment (plain command string or `{ command, stream, shell, dir, timeout, interpolate, hint }`).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum ServiceLogsConfig {
    Command(String),
    Object(ServiceLogsObject),
}

impl ServiceLogsConfig {
    pub fn command(&self) -> Option<&str> {
        match self {
            Self::Command(s) => Some(s.as_str()),
            Self::Object(o) => o.command.as_deref(),
        }
    }

    pub fn stream(&self) -> Option<&str> {
        match self {
            Self::Command(_) => None,
            Self::Object(o) => o.stream.as_deref(),
        }
    }

    pub fn shell(&self) -> Option<&str> {
        match self {
            Self::Command(_) => None,
            Self::Object(o) => o.shell.as_deref(),
        }
    }

    pub fn dir(&self) -> Option<&str> {
        match self {
            Self::Command(_) => None,
            Self::Object(o) => o.dir.as_deref(),
        }
    }

    pub fn timeout(&self) -> &str {
        match self {
            Self::Command(_) => "30s",
            Self::Object(o) => o.timeout.as_str(),
        }
    }

    pub fn interpolate(&self) -> bool {
        match self {
            Self::Command(_) => true,
            Self::Object(o) => o.interpolate,
        }
    }

    pub fn hint(&self) -> Option<&str> {
        match self {
            Self::Command(_) => None,
            Self::Object(o) => o.hint.as_deref(),
        }
    }

    pub fn has_pull(&self) -> bool {
        self.command().is_some_and(|s| !s.trim().is_empty())
    }

    pub fn has_stream(&self) -> bool {
        self.stream().is_some_and(|s| !s.trim().is_empty())
    }
}

/// Accepts either a single string or a list of strings in YAML/JSON.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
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
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReadyCheckConfig {
    /// TCP `host:port` readiness target (e.g. `"127.0.0.1:{{ ports.rpc }}"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tcp: Option<String>,
    /// Optional payload sent after connecting to `tcp`. Requires `tcp`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tcp_send: Option<String>,
    /// Optional substring expected in the TCP response or greeting banner. Works with or without `tcpSend`. Requires `tcp`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tcp_expect: Option<String>,
    /// HTTP/HTTPS readiness URL template (e.g. `"{{ internalUrl }}/api/health"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub http: Option<String>,
    /// Optional HTTP request headers sent on `http` readiness probes (supports `{{ ... }}` templates).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub headers: BTreeMap<String, String>,
    /// Optional HTTP response headers asserted on `http` readiness probes (case-insensitive header names, supports `{{ ... }}` templates).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub response_headers: BTreeMap<String, String>,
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
    /// Exact interpreter and arguments. Inline source is appended as one argument (default `/bin/sh -c`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell: Option<String>,
    /// Optional working directory relative to worktree/repo root for `command` probes (defaults to the service's `dir`; lets DB probes run inside e.g. `apps/server` so project packages resolve cleanly).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dir: Option<String>,
    /// Optional service ID whose resolved environment variables `command` probes inherit (merged on top of this service's env).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env_from: Option<String>,
    /// When `false`, passes `command`, `tcpSend` and `tcpExpect` verbatim (default `true`).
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
#[serde(rename_all = "camelCase", deny_unknown_fields)]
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
    /// Optional HTTP response headers asserted on `http` health probes (case-insensitive header names, supports `{{ ... }}` templates).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub response_headers: BTreeMap<String, String>,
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
    /// Exact interpreter and arguments. Inline source is appended as one argument (default `/bin/sh -c`).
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
#[serde(rename_all = "camelCase", deny_unknown_fields)]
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
    /// Optional HTTP response headers asserted on `http` verification checks (case-insensitive header names, supports `{{ ... }}` templates).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub response_headers: BTreeMap<String, String>,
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
    /// Exact interpreter and arguments. Inline source is appended as one argument (default `/bin/sh -c`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell: Option<String>,
    /// Working directory relative to worktree root for `command` checks (default `"."`).
    #[serde(default = "default_dot")]
    pub dir: String,
    /// Inherit configured variables from this service (defaults to the owning service for environment checks).
    /// Pass live endpoints via templates; launch-time route overrides are separate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env_from: Option<String>,
    /// When `false`, leaves `command` and `body` literal. URLs, headers and assertions still interpolate.
    #[serde(default = "default_true")]
    pub interpolate: bool,
    /// Maximum runtime for this check before failing (default `"30s"`).
    #[serde(default = "default_verify_timeout")]
    pub timeout: String,
}

/// Hints for detecting processes started outside `runtree` (`origin: "external"`).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DetectRuleConfig {
    /// Fixed TCP listening port used to detect an externally started process. When set, `process` strictly filters listeners on this port (never matches unrelated non-listening processes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// Case-insensitive substring or `/regex/` matched against the OS command line. With `port`, the listener itself must match, including any port-forwarding process. Readiness never enables external detection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub process: Option<String>,
    /// Require the external process CWD to be inside the service directory. Defaults to true except with both `scope: repository` and `reuseExternal.port`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub match_cwd: Option<bool>,
}

/// A service has no runtime defaults shared between environments.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ServiceConfig {
    /// Complete, independent definitions. Select an environment explicitly, even when there is only one.
    pub environments: BTreeMap<String, EnvironmentConfig>,
}

pub type Selections = BTreeMap<String, String>;

/// One complete environment: a managed command, endpoint or configuration provider.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EnvironmentConfig {
    /// Establish named context records for this selection. Bindings to the same context must agree.
    /// If one environment binds a context, every sibling must name a record or use null to leave it unbound.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub bind: BTreeMap<String, Option<String>>,
    /// Existing HTTP(S) endpoint. Supplies URL properties without launching or detecting a process.
    /// Accepts public string exports and bound context strings resolved before process environments.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Optional on-demand log commands for a declared `url` endpoint.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logs: Option<ServiceLogsConfig>,
    /// Values exposed through `{{ services.<id>.exports.<name> }}` (and dotted nested paths such as `{{ services.<id>.exports.urls.eu }}`) before startup.
    /// Supports strings, numbers, booleans, arrays, and nested objects; embedded natively in `envJson` / `envJsonPatch` and compact-JSON serialized in string `env`.
    /// Export names are literal. Nested object keys accept string templates; the last declaration of a resolved key wins.
    /// Without `command` or `url`, this defines a configuration-only environment.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub exports: BTreeMap<String, Value>,
    /// RFC 7396 merge patches keyed by an existing export name. Resolve nested keys and values recursively,
    /// merge objects, remove null members and replace arrays/scalars. Consumers read the final native value.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub exports_patch: BTreeMap<String, Value>,
    /// Smoke checks included only when this environment is selected. Defaults envFrom to the owning service.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub verify: BTreeMap<String, VerifyCheckConfig>,
    /// Machine checks included by `doctor --services` when this environment is selected.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub prerequisites: BTreeMap<String, PrerequisiteCheckConfig>,
    /// Include this selection in the run's protected-environment confirmation.
    #[serde(default)]
    pub confirm: bool,
    /// Working directory relative to the worktree root (or repo root for `scope: repository`).
    #[serde(default = "default_dot")]
    pub dir: String,
    /// Command executed in this service's runner PTY pane.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub command: String,
    /// `run` isolates each run; `worktree` shares within one checkout; `repository` reference-counts one compatible process per repository, service and environment.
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
    /// Selected services that must also be selected alongside this environment without waiting for startup or readiness. Never adds services automatically.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requires: Vec<String>,
    /// Allowed environments of other services when selected alongside this environment (`service -> env` or `[env1, env2]`).
    /// Validates selected services only; never adds unselected services.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub compatible_with: BTreeMap<String, StringOrVec>,
    /// Tasks to evaluate after checkout setup and before service environment resolution.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prepare: Vec<String>,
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
    /// RFC 7396 merge patches applied to the current JSON strings after `envJson`. A missing base starts as an empty object.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env_json_patch: BTreeMap<String, Value>,
    /// Ordered `.env` files (plain path or `{ path, required, secret }`). Resolved relative to `dir` first, falling back to the worktree root (or repo root for `scope: repository`). Paths can reference `{{ services.<id>.environment }}`.
    #[serde(default)]
    pub env_files: Vec<EnvFileEntry>,
    /// Optional dynamic environment command evaluated after `envFiles` and cached only in daemon memory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env_command: Option<EnvCommandConfig>,
    /// Environment variable or export key names (exact or trailing `*` prefix) whose resolved values must be redacted across previews, diffs, logs, and errors.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub secrets: Vec<String>,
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

fn skip_codes() -> Vec<u8> {
    vec![0]
}
fn run_codes() -> Vec<u8> {
    vec![1]
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskCheck {
    pub command: String,
    #[serde(default = "skip_codes")]
    pub skip_on: Vec<u8>,
    #[serde(default = "run_codes")]
    pub run_on: Vec<u8>,
    #[serde(default)]
    pub shell: Option<String>,
    #[serde(default)]
    pub timeout: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum TaskCheckConfig {
    Command(String),
    Detailed(TaskCheck),
}

impl TaskCheckConfig {
    pub fn expanded(&self) -> TaskCheck {
        match self {
            Self::Command(command) => TaskCheck {
                command: command.clone(),
                skip_on: skip_codes(),
                run_on: run_codes(),
                shell: None,
                timeout: None,
            },
            Self::Detailed(check) => check.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskWatchOptions {
    /// Files or recursive directories relative to the task directory.
    pub paths: StringOrVec,
    #[serde(default)]
    pub debounce: Option<String>,
    /// Signal that work is required without running the command on a change.
    #[serde(default)]
    pub notify_only: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum TaskWatch {
    Paths(StringOrVec),
    Detailed(TaskWatchOptions),
}

impl TaskWatch {
    pub fn options(&self) -> TaskWatchOptions {
        match self {
            Self::Paths(paths) => TaskWatchOptions {
                paths: paths.clone(),
                debounce: None,
                notify_only: false,
            },
            Self::Detailed(opts) => opts.clone(),
        }
    }
}

/// Lifecycle task runnable manually or attached to selected environments.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskConfig {
    /// Watch files or directories while a selecting run is active. Default debounce: 250ms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub watch: Option<TaskWatch>,
    /// Re-evaluate periodically while a selecting run is active, e.g. 5m.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interval: Option<String>,
    /// Execution and sharing boundary. Repository tasks use the main checkout.
    #[serde(default)]
    pub scope: ServiceScope,
    /// Inline check. skipOn defaults to [0], runOn to [1]. Unmapped codes fail.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check: Option<TaskCheckConfig>,
    /// Working directory relative to the checkout root (main checkout for `scope: repository`).
    #[serde(default = "default_dot")]
    pub dir: String,
    /// One-shot command or inline multiline script executed to completion (must exit 0 on success). Specify either `command` or `file`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// Exact interpreter and arguments. Inline source is appended as one argument (default `/bin/sh -c`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell: Option<String>,
    /// Script relative to `dir`. Executes directly unless `shell` specifies an interpreter for the path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// When `false`, leaves the task and check commands literal. Environment fields still interpolate.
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
    /// Optional `.env` files loaded for this task (plain path string or `{ path, required, secret }`).
    #[serde(default)]
    pub env_files: Vec<EnvFileEntry>,
    /// Environment variable key names (exact or trailing `*` prefix) whose resolved values must be redacted across previews, logs, and errors.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub secrets: Vec<String>,
    /// Env var names forwarded from the invoking client's shell (in addition to `PATH`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env_passthrough: Vec<String>,
    /// Maximum runtime allowed for this one-shot task before timing out.
    #[serde(default = "default_task_timeout")]
    pub timeout: String,
    /// `true` requires confirmation for this task and selections that attach it. `false` preserves selection-level protection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirm: Option<bool>,
}

/// Optional outbound HTTP/HTTPS proxy configuration.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProxyConfig {
    /// Inject `HTTP_PROXY` / `HTTPS_PROXY` into all services by default (can also be toggled per-run with `--proxy`).
    #[serde(default)]
    pub enabled: bool,
    /// Local intercepting proxy URL.
    #[serde(default = "default_proxy_url")]
    pub url: String,
    /// Proxy CA PEM path, exposed as RUNTREE_PROXY_CA_CERT when enabled. Supports `~/` expansion.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ca_cert: Option<String>,
    /// Value for `NO_PROXY` when proxy injection is active.
    #[serde(default = "default_no_proxy")]
    pub no_proxy: String,
}

/// Optional personal link-opening preferences (see `runtree inspect config --paths`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OpenPreferencesConfig {
    /// Additional URI schemes trusted for native links. Only honored in the active personal `runtree.local.yaml` outside the checkout. Use scheme names without `:`. Repository settings cannot authorize schemes.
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
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+.-".contains(&b))
        && !matches!(
            name.to_ascii_lowercase().as_str(),
            "file" | "javascript" | "vbscript" | "data" | "blob" | "about" | "shell"
        )
}

/// Declarative machine/environment prerequisite verified by `runtree doctor --services`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PrerequisiteCheckConfig {
    /// Short human-readable description shown in `runtree doctor --services`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Shell command or inline script that must exit 0 (runs with caller `PATH`/env; output is scrubbed and only shown on failure).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// Exact interpreter and arguments. Inline source is appended as one argument (default `/bin/sh -c`).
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
    /// Run if any selected service uses one of these environment names (empty = always).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub environments: Vec<String>,
    /// Service ID (string, not boolean) whose external reuse skips this check (e.g. "db").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skip_if_reused: Option<String>,
    /// Recovery instructions shown when this check fails.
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
#[serde(rename_all = "camelCase", deny_unknown_fields)]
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
    /// Local domain suffix in `proxy` mode (default `localhost`).
    #[serde(default = "default_tld")]
    pub tld: String,
    /// Built-in reverse-proxy listening port (defaults to `1356` for HTTP, `1443` for HTTPS; set `443` for port-free HTTPS).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// Bind IP for the built-in proxy (default `127.0.0.1`; override with `RUNTREE_BIND`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bind: Option<String>,
    /// External public origin. `RUNTREE_PUBLIC_URL` takes precedence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub public_url: Option<String>,
    /// Worktree slug eligible for external fallback routing (default: main worktree).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_worktree: Option<String>,
    /// Optional custom TLS certificate path; must be paired with `key`.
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

/// Seed missing paths on `wt new`, `wt setup` and each automatic setup during `start`.
/// Removal hooks apply to `wt rm` and `wt gc`. Attach recurring preparation via environment `prepare`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorktreeHooksConfig {
    /// Parent directory for `runtree wt new` worktrees (defaults to `../<repo>-worktrees`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_dir: Option<String>,
    /// Automatically apply missing filesystem setup on `runtree start` before loading `.env` files (default `true`; opt out per-run with `--no-setup`).
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub auto_hydrate: bool,
    /// Per-command timeout for removal hooks (default `"5m"`).
    #[serde(
        default = "default_worktree_setup_timeout",
        skip_serializing_if = "is_default_worktree_setup_timeout"
    )]
    pub setup_timeout: String,
    /// Repository-relative files or directories to copy to linked worktrees. Existing targets are skipped unless forced.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub copy: Vec<String>,
    /// Seed relocatable directories using native copy-on-write cloning when supported.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clone: Vec<String>,
    /// Repository-relative symlinks for read-only assets.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub symlink: Vec<String>,
    /// Shell commands executed inside a worktree before `runtree wt rm` deletes it, e.g. to release worktree-specific resources.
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
            pre_remove: Vec::new(),
            post_remove: Vec::new(),
        }
    }
}

/// Root configuration for `runtree` (`runtree.yaml` or `runtree.yml`).
///
/// Supported template variables across `env`, `envJson`, `envJsonPatch`, `command`, `ready`, `verify`, `links`, `tasks`, and `worktree` hooks:
/// `{{ project }}`, `{{ worktree.slug }}`, `{{ worktree.dbSlug }}`, `{{ worktree.slot }}`, `{{ worktree.slot % N }}`,
/// `{{ worktree.branch }}`, `{{ worktree.path }}`, `{{ worktree.mainPath }}`, `{{ run.id }}`, `{{ environment }}`, `{{ services.<id>.environment }}`, `{{ services.<id>.exports.<name> }}`,
/// `{{ contexts.<id>.name }}`, `{{ contexts.<id>.values.<key> }}`,
/// `{{ env.<VAR> }}`, `{{ origin }}`, `{{ wsOrigin }}`, `{{ url }}`, `{{ localUrl }}`, `{{ publicUrl }}`, `{{ hostname }}`,
/// `{{ port }}`, `{{ internalUrl }}`, `{{ ports.<name> }}`, `{{ services.<id>.origin }}`, `{{ services.<id>.wsOrigin }}`,
/// `{{ services.<id>.url }}`, `{{ services.<id>.localUrl }}`, `{{ services.<id>.publicUrl }}`, `{{ services.<id>.hostname }}`,
/// `{{ services.<id>.port }}`, `{{ services.<id>.internalUrl }}`, `{{ services.<id>.ports.<name> }}`,
/// `${VAR:-fallback}`, and `${VAR:?message}`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RuntreeConfig {
    /// Public static records by context and record name. Only explicitly selected environments bind records.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub contexts: Contexts,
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
    /// Optional HTTP/HTTPS intercepting proxy configuration (see `runtree inspect config --paths`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy: Option<ProxyConfig>,
    /// Optional personal link-opening app/scheme overrides (see `runtree inspect config --paths`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open: Option<OpenPreferencesConfig>,
    /// Worktree creation/removal automation hooks.
    #[serde(default)]
    pub worktree: WorktreeHooksConfig,
    /// Optional declarative machine/environment prerequisite checks verified by `runtree doctor --services`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub prerequisites: BTreeMap<String, PrerequisiteCheckConfig>,
    /// Map of service ID -> service configuration.
    pub services: BTreeMap<String, ServiceConfig>,
    /// Optional map of one-shot task ID -> task configuration (e.g. `migrate`, `seed`).
    #[serde(default)]
    pub tasks: BTreeMap<String, TaskConfig>,
    /// Optional post-start smoke checks run after all services become ready (and via `runtree verify`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub verify: BTreeMap<String, VerifyCheckConfig>,
    /// Complete service-to-environment selections. Include every required provider.
    #[serde(default)]
    pub presets: BTreeMap<String, Selections>,
    /// Preset used by `runtree start` with no selections or named preset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_preset: Option<String>,
}

impl RuntreeConfig {
    pub fn environments(&self) -> impl Iterator<Item = &EnvironmentConfig> {
        self.services.values().flat_map(|s| s.environments.values())
    }

    /// Performs full semantic and security validation after deserialization.
    pub fn validate(&self) -> RuntreeResult<()> {
        if self.version != 1 {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                format!("Unsupported config version {}; expected 1", self.version),
                ExitCode::InvalidArgs,
            ));
        }
        contexts::validate(self)?;
        if self.open.as_ref().is_some_and(|p| {
            p.trusted_schemes
                .iter()
                .any(|s| !is_trustable_uri_scheme(s))
        }) {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                "open.trustedSchemes contains an invalid or prohibited URI scheme",
                ExitCode::InvalidArgs,
            )
            .with_hint(
                "Use bare native scheme names such as `my-editor` in your personal preferences.",
            ));
        }
        if self.project.trim().is_empty()
            || self.project.len() > 64
            || has_interpolation(&self.project)
            || self.project.contains('/')
            || self.project.contains('\\')
            || self.project.contains("..")
            || self.project.chars().any(|c| c.is_control())
        {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                "`project` must be 1..=64 literal characters without templates, path separators, `..`, or control characters",
                ExitCode::InvalidArgs,
            )
            .with_detail("field", "project".into()));
        }
        if !is_valid_tld(&self.routing.tld) {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                "Invalid routing.tld: expected a domain suffix",
                ExitCode::InvalidArgs,
            ));
        }
        if let Some(ref host) = self.routing.host {
            if !is_valid_direct_host(host) {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    "Invalid routing.host: expected a hostname or IP without scheme, port, or path (e.g. \"localhost\")",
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
                    "Invalid routing.bind: expected an IP address like \"127.0.0.1\" or \"0.0.0.0\"",
                    ExitCode::InvalidArgs,
                ));
            }
        }
        if let Some(ref public_url) = self.routing.public_url {
            let trimmed = public_url.trim();
            if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    "Invalid routing.publicUrl: must start with \"http://\" or \"https://\"",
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
        let invalid = |msg: String| {
            RuntreeError::new("CONFIG_INVALID", msg, ExitCode::InvalidArgs).with_hint(
                "Run `runtree docs --section composition` for the service environment format.",
            )
        };
        if let Some(name) = &self.default_preset
            && !self.presets.contains_key(name)
        {
            return Err(invalid(format!(
                "defaultPreset refers to unknown preset `{name}`"
            )));
        }
        for (name, preset) in &self.presets {
            if !is_valid_identifier(name) || preset.is_empty() {
                return Err(invalid(format!("Invalid or empty preset `{name}`")));
            }
            for (id, env) in preset {
                if !self
                    .services
                    .get(id)
                    .is_some_and(|s| s.environments.contains_key(env))
                {
                    return Err(invalid(format!(
                        "presets.{name} selects unknown `{id}={env}`"
                    )));
                }
            }
        }
        duration_at(&self.worktree.setup_timeout, "worktree.setupTimeout")?;
        for (idx, rel) in self.worktree.clone.iter().enumerate() {
            let trimmed = rel.trim();
            let p = std::path::Path::new(trimmed);
            let is_git_meta =
                trimmed == ".git" || trimmed.starts_with(".git/") || trimmed.starts_with("./.git/");
            if trimmed.is_empty()
                || is_git_meta
                || p.is_absolute()
                || p.components()
                    .any(|c| matches!(c, std::path::Component::ParentDir))
            {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!(
                        "worktree.clone[{idx}] must be a relative path inside the repository (no `.git`, leading `/` or `..`)"
                    ),
                    ExitCode::InvalidArgs,
                ));
            }
        }
        for (svc_id, definition) in &self.services {
            if !is_valid_identifier(svc_id) {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!("Invalid service ID \"{svc_id}\""),
                    ExitCode::InvalidArgs,
                ));
            }
            if definition.environments.is_empty() {
                return Err(invalid(format!(
                    "services.{svc_id} needs at least one environment"
                )));
            }
            for (name, svc) in &definition.environments {
                let path = format!("services.{svc_id}.environments.{name}");
                for key in svc.exports_patch.keys() {
                    if !svc.exports.contains_key(key) {
                        let field = format!("{path}.exportsPatch.{key}");
                        return Err(RuntreeError::new(
                            "EXPORT_PATCH_TARGET_NOT_FOUND",
                            format!("{field} has no corresponding export"),
                            ExitCode::InvalidArgs,
                        )
                        .with_detail("field", field.into())
                        .with_detail(
                            "available",
                            serde_json::json!(svc.exports.keys().collect::<Vec<_>>()),
                        )
                        .with_hint(format!(
                            "Declare {path}.exports.{key} or correct the patch key."
                        )));
                    }
                }
                let managed = !svc.command.trim().is_empty();
                if !is_valid_identifier(name) {
                    return Err(invalid(format!("services.{svc_id}.environments has an invalid environment name"))
                        .with_hint("Use 1–64 letters, digits, dots, underscores or hyphens, starting with a letter or digit."));
                }
                if managed && svc.url.is_some() {
                    return Err(invalid(format!("{path}: command and url are mutually exclusive"))
                        .with_detail("field", format!("{path}.url").into())
                        .with_hint("Keep command to start a process, or keep url to use an existing endpoint."));
                }
                if !managed && svc.url.is_none() && svc.exports.is_empty() {
                    return Err(invalid(format!(
                        "{path}: specify a command, an endpoint url, or configuration exports"
                    ))
                    .with_detail("field", path.clone().into()));
                }
                if !managed
                    && (svc.route.is_some()
                        || svc.splits.is_some()
                        || svc.detect.is_some()
                        || svc.health.is_some()
                        || svc.restart != RestartPolicy::Never
                        || svc.ports.is_some()
                        || svc.scope != ServiceScope::Run
                        || !svc.before_start.is_empty()
                        || !svc.after_ready.is_empty())
                {
                    return Err(invalid(format!(
                        "{path}: process settings require a command"
                    )));
                }
                if let Some(url) = &svc.url {
                    if has_interpolation(url) {
                        validate_public_url_template(url, &format!("{path}.url"))?;
                    } else if !valid_endpoint(url) {
                        return Err(invalid(format!(
                            "{path}.url must be an HTTP(S) endpoint without embedded credentials"
                        ))
                        .with_detail("field", format!("{path}.url").into()));
                    }
                }
                if let Some(logs) = &svc.logs {
                    if svc.url.is_none() {
                        return Err(RuntreeError::new(
                            "CONFIG_INVALID",
                            format!(
                                "{path}.logs is only supported on environments that declare `url`"
                            ),
                            ExitCode::InvalidArgs,
                        )
                        .with_detail("field", format!("{path}.logs").into())
                        .with_hint(
                            "Keep `logs` only on `url:` environments (managed `command:` services stream logs automatically, and `exports`-only environments have no endpoint logs).",
                        ));
                    }
                    validate_service_logs(logs, &format!("{path}.logs"))?;
                }
                if let Some(rule) = &svc.detect
                    && (rule.port == Some(0)
                        || rule.port.is_none()
                            && rule.process.as_ref().is_none_or(|p| p.trim().is_empty()))
                {
                    return Err(invalid(format!(
                        "{path}.reuseExternal needs a valid port or process"
                    )));
                }
                if svc.exports.keys().any(|key| !is_valid_identifier(key)) {
                    return Err(invalid(format!("{path}.exports contains an invalid name")));
                }
                for (id, check) in &svc.verify {
                    validate_verify_check(
                        id,
                        check,
                        &self.services,
                        &format!("{path}.verify.{id}"),
                    )?;
                }
                for (id, check) in &svc.prerequisites {
                    validate_prerequisite_check(
                        id,
                        check,
                        &self.services,
                        &format!("{path}.prerequisites.{id}"),
                    )?;
                }
                validate_env_keys(&svc.env, &format!("{path}.env"))?;
                validate_json_env_keys(&svc.env_json, &format!("{path}.envJson"))?;
                validate_json_env_keys(&svc.env_json_patch, &format!("{path}.envJsonPatch"))?;
                validate_env_files(&svc.env_files, &format!("{path}.envFiles"))?;
                if let Some(ref ec) = svc.env_command {
                    validate_env_command(ec, &format!("{path}.envCommand"))?;
                }
                validate_secret_patterns(&svc.secrets, &format!("{path}.secrets"))?;
                for key in &svc.env_passthrough {
                    if !is_valid_env_key(key) {
                        return Err(RuntreeError::new(
                            "CONFIG_INVALID",
                            format!("Invalid env key \"{key}\" in {path}.envPassthrough"),
                            ExitCode::InvalidArgs,
                        ));
                    }
                }
                duration_at(&svc.stop_timeout, &format!("{path}.stopTimeout"))?;
                if let Some(ready) = &svc.ready {
                    validate_ready_check(ready, &self.services, &format!("{path}.ready"))?;
                }
                if let Some(health) = &svc.health {
                    validate_health_check(
                        health,
                        svc.ready.is_some(),
                        &self.services,
                        &format!("{path}.health"),
                    )?;
                }
                if let Some(route) = &svc.route {
                    validate_route_config(route, self.routing.mode, &format!("{path}.route"))?;
                }
                if let Some(ports_cfg) = &svc.ports {
                    match ports_cfg {
                        ServicePortsConfig::List(names) => {
                            for name in names {
                                if !is_valid_identifier(name) {
                                    return Err(RuntreeError::new(
                                        "CONFIG_INVALID",
                                        format!("Invalid port name \"{name}\" in {path}.ports"),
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
                                        format!("Invalid port name \"{name}\" in {path}.ports"),
                                        ExitCode::InvalidArgs,
                                    ));
                                }
                                match spec {
                                    PortSpec::Fixed(0) => {
                                        return Err(RuntreeError::new(
                                            "CONFIG_INVALID",
                                            format!(
                                                "Port \"{name}\" in {path}.ports must be >= 1 or \"auto\""
                                            ),
                                            ExitCode::InvalidArgs,
                                        )
                                        .with_detail(
                                            "field",
                                            format!("{path}.ports.{name}").into(),
                                        )
                                        .with_hint(
                                            "Use \"auto\" for dynamic port allocation or a port number 1..=65535.",
                                        ));
                                    }
                                    PortSpec::Fixed(_) => {}
                                    PortSpec::Auto(s) if s.trim().eq_ignore_ascii_case("auto") => {}
                                    PortSpec::Auto(_) => {
                                        return Err(RuntreeError::new(
                                            "CONFIG_INVALID",
                                            format!(
                                                "Invalid port spec for {path}.ports.{name}: expected \"auto\" or a port number"
                                            ),
                                            ExitCode::InvalidArgs,
                                        )
                                        .with_detail(
                                            "field",
                                            format!("{path}.ports.{name}").into(),
                                        )
                                        .with_hint(
                                            "Use \"auto\" for dynamic port allocation or a port number 1..=65535.",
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
                            format!("{path}.splits cannot be empty when specified"),
                            ExitCode::InvalidArgs,
                        ));
                    }
                    let runners = splits.iter().filter(|s| s.run == Some(true)).count();
                    if runners > 1 || (runners == 0 && splits[0].run == Some(false)) {
                        return Err(invalid(format!("{path}.splits must have exactly one runner"))
                            .with_detail("field", format!("{path}.splits").into())
                            .with_hint("Set run: true on one split, or omit run to use the first split."));
                    }
                    for split in splits {
                        if let Some(sz) = split.size {
                            if !(10..=90).contains(&sz) {
                                return Err(RuntreeError::new(
                                    "CONFIG_INVALID",
                                    format!(
                                        "{path}.splits.\"{}\" size must be between 10 and 90",
                                        split.name
                                    ),
                                    ExitCode::InvalidArgs,
                                ));
                            }
                        }
                    }
                }
                for dep in &svc.depends_on {
                    if dep == svc_id {
                        return Err(RuntreeError::new(
                            "CONFIG_INVALID",
                            format!("{path}.dependsOn cannot reference itself (\"{svc_id}\")"),
                            ExitCode::InvalidArgs,
                        )
                        .with_detail("field", format!("{path}.dependsOn").into())
                        .with_hint("Remove the self-reference from `dependsOn`."));
                    }
                    if !self.services.contains_key(dep) {
                        return Err(RuntreeError::new(
                            "CONFIG_INVALID",
                            format!("{path}.dependsOn references unknown service \"{dep}\""),
                            ExitCode::InvalidArgs,
                        )
                        .with_detail("field", format!("{path}.dependsOn").into())
                        .with_detail(
                            "available",
                            serde_json::json!(self.services.keys().collect::<Vec<_>>()),
                        )
                        .with_hint("Use a service ID declared under services."));
                    }
                }
                for req in &svc.requires {
                    if req == svc_id {
                        return Err(RuntreeError::new(
                            "CONFIG_INVALID",
                            format!("{path}.requires cannot reference itself (\"{svc_id}\")"),
                            ExitCode::InvalidArgs,
                        )
                        .with_detail("field", format!("{path}.requires").into())
                        .with_hint("Remove the self-reference from `requires`."));
                    }
                    if !self.services.contains_key(req) {
                        return Err(RuntreeError::new(
                            "CONFIG_INVALID",
                            format!("{path}.requires references unknown service \"{req}\""),
                            ExitCode::InvalidArgs,
                        )
                        .with_detail("field", format!("{path}.requires").into())
                        .with_detail(
                            "available",
                            serde_json::json!(self.services.keys().collect::<Vec<_>>()),
                        )
                        .with_hint("Use a service ID declared under services."));
                    }
                }
                for (target_svc, allowed_rule) in &svc.compatible_with {
                    if target_svc == svc_id {
                        return Err(invalid(format!(
                            "{path}.compatibleWith cannot reference itself (\"{svc_id}\")"
                        )));
                    }
                    let Some(target_def) = self.services.get(target_svc) else {
                        return Err(RuntreeError::new(
                            "CONFIG_INVALID",
                            format!(
                                "{path}.compatibleWith references unknown service \"{target_svc}\""
                            ),
                            ExitCode::InvalidArgs,
                        ));
                    };
                    let allowed_envs = allowed_rule.to_vec();
                    if allowed_envs.is_empty() {
                        return Err(invalid(format!(
                            "{path}.compatibleWith.{target_svc} must specify at least one environment"
                        )));
                    }
                    for allowed_env in &allowed_envs {
                        if !target_def.environments.contains_key(allowed_env) {
                            let available: Vec<_> =
                                target_def.environments.keys().cloned().collect();
                            return Err(RuntreeError::new(
                                "CONFIG_INVALID",
                                format!(
                                    "{path}.compatibleWith.{target_svc} references unknown environment \"{allowed_env}\""
                                ),
                                ExitCode::InvalidArgs,
                            )
                            .with_hint(format!(
                                "Available environments for {target_svc}: {}",
                                available.join(", ")
                            )));
                        }
                    }
                }
                for task_id in &svc.prepare {
                    let task = self.tasks.get(task_id).ok_or_else(|| {
                        let hint = if task_id.contains(char::is_whitespace) {
                            "Declare a named task under top-level `tasks:` and reference its ID here instead of an inline command."
                        } else {
                            "Use a task ID declared under top-level `tasks:`."
                        };
                        invalid(format!(
                            "{path}.prepare references unknown task `{task_id}`"
                        ))
                        .with_detail("field", format!("{path}.prepare").into())
                        .with_detail(
                            "available",
                            serde_json::json!(self.tasks.keys().collect::<Vec<_>>()),
                        )
                        .with_hint(hint)
                    })?;
                    if task.env_from.is_some() || !task.depends_on.is_empty() {
                        return Err(invalid(format!(
                            "tasks.{task_id}: prepare runs before services; move envFrom or dependsOn work to beforeStart"
                        ))
                        .with_detail("field", format!("tasks.{task_id}").into())
                        .with_hint(
                            "`prepare` runs before service inputs resolve; move service-dependent tasks to `beforeStart`, or remove `envFrom` and `dependsOn` from this task.",
                        ));
                    }
                }
                for task_id in &svc.before_start {
                    if !self.tasks.contains_key(task_id) {
                        let hint = if task_id.contains(char::is_whitespace) {
                            "Declare a named task under top-level `tasks:` and reference its ID here instead of an inline command."
                        } else {
                            "Use a task ID declared under top-level `tasks:`."
                        };
                        return Err(RuntreeError::new(
                            "CONFIG_INVALID",
                            format!(
                                "Service \"{svc_id}\" beforeStart references unknown task \"{task_id}\""
                            ),
                            ExitCode::InvalidArgs,
                        )
                        .with_detail("field", format!("{path}.beforeStart").into())
                        .with_detail(
                            "available",
                            serde_json::json!(self.tasks.keys().collect::<Vec<_>>()),
                        )
                        .with_hint(hint));
                    }
                }
                for task_id in &svc.after_ready {
                    if !self.tasks.contains_key(task_id) {
                        let hint = if task_id.contains(char::is_whitespace) {
                            "Declare a named task under top-level `tasks:` and reference its ID here instead of an inline command."
                        } else {
                            "Use a task ID declared under top-level `tasks:`."
                        };
                        return Err(RuntreeError::new(
                            "CONFIG_INVALID",
                            format!(
                                "Service \"{svc_id}\" afterReady references unknown task \"{task_id}\""
                            ),
                            ExitCode::InvalidArgs,
                        )
                        .with_detail("field", format!("{path}.afterReady").into())
                        .with_detail(
                            "available",
                            serde_json::json!(self.tasks.keys().collect::<Vec<_>>()),
                        )
                        .with_hint(hint));
                    }
                }
            }
        }

        for (task_id, task) in &self.tasks {
            if let Some(interval) = &task.interval
                && duration_at(interval, &format!("tasks.{task_id}.interval"))? == 0
            {
                return Err(invalid(format!(
                    "tasks.{task_id}.interval must be positive"
                )));
            }
            if let Some(watch) = &task.watch {
                let opts = watch.options();
                let paths = opts.paths.to_vec();
                if paths.is_empty()
                    || paths.iter().any(|p| {
                        let trimmed = p.trim();
                        trimmed.is_empty()
                            || std::path::Path::new(trimmed).is_absolute()
                            || std::path::Path::new(trimmed)
                                .components()
                                .any(|c| matches!(c, std::path::Component::ParentDir))
                    })
                {
                    return Err(invalid(format!(
                        "tasks.{task_id}.watch requires relative paths inside the task directory"
                    )));
                }
                if let Some(d) = opts.debounce {
                    duration_at(&d, &format!("tasks.{task_id}.watch.debounce"))?;
                }
            }
            if let Some(check) = task.check.as_ref().map(TaskCheckConfig::expanded) {
                if check.command.trim().is_empty()
                    || check.skip_on.is_empty()
                    || check.skip_on.iter().any(|code| check.run_on.contains(code))
                    || check
                        .skip_on
                        .iter()
                        .chain(&check.run_on)
                        .any(|c| matches!(c, 126 | 127))
                {
                    return Err(RuntreeError::new(
                        "CONFIG_INVALID",
                        format!(
                            "tasks.{task_id}.check needs a command, nonempty skipOn and disjoint skipOn/runOn codes (126 and 127 reserved for shell errors)"
                        ),
                        ExitCode::InvalidArgs,
                    ).with_detail("field", format!("tasks.{task_id}.check").into())
                        .with_hint("See `runtree docs --schema task.check --fields-only` for check fields and defaults."));
                }
                if let Some(timeout) = check.timeout {
                    duration_at(&timeout, &format!("tasks.{task_id}.check.timeout"))?;
                }
            }
            if !is_valid_identifier(task_id) {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!("Invalid task ID \"{task_id}\""),
                    ExitCode::InvalidArgs,
                ));
            }
            if (task.command.is_some() && task.file.is_some())
                || (task.command.is_none() && task.file.is_none())
                || task.command.as_deref().is_some_and(|c| c.trim().is_empty())
                || task.file.as_deref().is_some_and(|f| f.trim().is_empty())
            {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!("tasks.{task_id} must specify exactly one of non-empty \"command\" or \"file\""),
                    ExitCode::InvalidArgs,
                ).with_detail("field", format!("tasks.{task_id}").into())
                    .with_hint("Use command for inline work or file for an existing script."));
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
                            "tasks.{task_id}.file must be a relative path inside the repository (no leading `/` or `..`)"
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
            validate_task_secret_patterns(&task.secrets, &format!("tasks.{task_id}.secrets"))?;
            for key in &task.env_passthrough {
                if !is_valid_env_key(key) {
                    return Err(RuntreeError::new(
                        "CONFIG_INVALID",
                        format!(
                            "Invalid envPassthrough variable name \"{key}\" at tasks.{task_id}.envPassthrough"
                        ),
                        ExitCode::InvalidArgs,
                    )
                    .with_detail("field", format!("tasks.{task_id}.envPassthrough").into()));
                }
            }
            duration_at(&task.timeout, &format!("tasks.{task_id}.timeout"))?;
            if let Some(env_from) = &task.env_from {
                if !self.services.contains_key(env_from) {
                    return Err(RuntreeError::new(
                        "CONFIG_INVALID",
                        format!(
                            "Task \"{task_id}\" envFrom references unknown service \"{env_from}\""
                        ),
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
            validate_verify_check(
                check_id,
                check,
                &self.services,
                &format!("verify.{check_id}"),
            )?;
        }

        for (prereq_id, prereq) in &self.prerequisites {
            validate_prerequisite_check(
                prereq_id,
                prereq,
                &self.services,
                &format!("prerequisites.{prereq_id}"),
            )?;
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
                format!("Invalid {path}.host: expected a hostname without scheme, port, or path"),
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
        if !services
            .values()
            .any(|s| s.environments.contains_key(env_name))
        {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                format!("{path}.environments references unknown environment \"{env_name}\""),
                ExitCode::InvalidArgs,
            ));
        }
    }
    duration_at(&prereq.timeout, &format!("{path}.timeout"))?;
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

fn validate_secret_patterns(patterns: &[String], path: &str) -> RuntreeResult<()> {
    for pattern in patterns {
        if !is_valid_secret_pattern(pattern) {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                format!(
                    "Invalid secret key pattern \"{pattern}\" at {path}: expected an exact variable/export name or trailing `*` prefix (e.g. `API_KEY` or `AUTH_*`)"
                ),
                ExitCode::InvalidArgs,
            )
            .with_detail("field", path.into())
            .with_hint("Use exact variable or export names, or a non-empty trailing `*` prefix such as `AUTH_*`."));
        }
    }
    Ok(())
}

fn validate_task_secret_patterns(patterns: &[String], path: &str) -> RuntreeResult<()> {
    for pattern in patterns {
        if !is_valid_env_secret_pattern(pattern) {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                format!(
                    "Invalid task secret key pattern \"{pattern}\" at {path}: expected an exact environment variable name or trailing `*` prefix (e.g. `API_KEY` or `AUTH_*`)"
                ),
                ExitCode::InvalidArgs,
            )
            .with_detail("field", path.into())
            .with_hint("Use exact uppercase/underscore environment variable names, or a non-empty trailing `*` prefix such as `AUTH_*`."));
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
    duration_at(cfg.ttl(), &format!("{path}.ttl"))?;
    let timeout_ms = duration_at(cfg.timeout(), &format!("{path}.timeout"))?;
    if timeout_ms < 200 {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            format!(
                "{path}.timeout must be at least \"200ms\" (got \"{}\")",
                cfg.timeout()
            ),
            ExitCode::InvalidArgs,
        ));
    }
    Ok(())
}

fn validate_service_logs(cfg: &ServiceLogsConfig, path: &str) -> RuntreeResult<()> {
    if let Some(cmd) = cfg.command()
        && cmd.trim().is_empty()
    {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            format!("{path}.command cannot be empty"),
            ExitCode::InvalidArgs,
        )
        .with_detail("field", format!("{path}.command").into())
        .with_hint("Set a non-empty command for one-shot log pulls, or omit `command` if only `stream` is needed."));
    }
    if let Some(stream) = cfg.stream()
        && stream.trim().is_empty()
    {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            format!("{path}.stream cannot be empty"),
            ExitCode::InvalidArgs,
        )
        .with_detail("field", format!("{path}.stream").into())
        .with_hint("Set a non-empty command for `-f` streaming, or omit `stream` if only `command` is needed."));
    }
    if !cfg.has_pull() && !cfg.has_stream() {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            format!("{path} must declare at least one of `command` or `stream`"),
            ExitCode::InvalidArgs,
        )
        .with_detail("field", path.into())
        .with_hint(
            "Provide `command` for one-shot log pulls, `stream` for `-f` follow, or both.",
        ));
    }
    if let Some(shell) = cfg.shell()
        && shell.trim().is_empty()
    {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            format!("{path}.shell cannot be empty"),
            ExitCode::InvalidArgs,
        )
        .with_detail("field", format!("{path}.shell").into())
        .with_hint("Provide an interpreter command such as `/bin/sh -c`, or omit `shell` to use the default."));
    }
    if let Some(dir) = cfg.dir() {
        let trimmed = dir.trim();
        let p = std::path::Path::new(trimmed);
        if trimmed.is_empty()
            || p.is_absolute()
            || p.components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                format!("{path}.dir must be a relative path inside the checkout (no leading `/` or `..`)"),
                ExitCode::InvalidArgs,
            )
            .with_detail("field", format!("{path}.dir").into())
            .with_hint("Use a relative subdirectory inside the checkout (for example `.` or `scripts`), or omit `dir`."));
        }
    }
    let timeout_ms = duration_at(cfg.timeout(), &format!("{path}.timeout"))?;
    if timeout_ms == 0 {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            format!(
                "{path}.timeout must be greater than \"0s\" (got \"{}\")",
                cfg.timeout()
            ),
            ExitCode::InvalidArgs,
        )
        .with_detail("field", format!("{path}.timeout").into())
        .with_hint(
            "Set a positive duration such as `30s` or omit `timeout` to use the default (`30s`).",
        ));
    }
    Ok(())
}

fn require_probe(
    path: &str,
    probe: &str,
    target: Option<&str>,
    options: &[(&str, bool)],
) -> RuntreeResult<()> {
    let (field, message) = match target {
        None => {
            let Some((option, _)) = options.iter().find(|(_, set)| *set) else {
                return Ok(());
            };
            (
                format!("{path}.{option}"),
                format!("requires an explicit {probe} probe"),
            )
        }
        Some(text) if text.trim().is_empty() => {
            (format!("{path}.{probe}"), "cannot be empty".into())
        }
        Some(_) => return Ok(()),
    };
    Err(RuntreeError::new(
        "CONFIG_INVALID",
        format!("{field} {message}"),
        ExitCode::InvalidArgs,
    )
    .with_detail("field", field.into())
    .with_hint(format!(
        "Configure {path}.{probe} or remove the unused option."
    )))
}

fn validate_ready_check(
    ready: &ReadyCheckConfig,
    services: &BTreeMap<String, ServiceConfig>,
    path: &str,
) -> RuntreeResult<()> {
    require_probe(
        path,
        "http",
        ready.http.as_deref(),
        &[
            ("headers", !ready.headers.is_empty()),
            ("responseHeaders", !ready.response_headers.is_empty()),
            ("json", !ready.json.is_empty()),
            ("bodyContains", ready.body_contains.is_some()),
            ("bodyNotContains", ready.body_not_contains.is_some()),
            ("status", ready.status != default_ready_status()),
        ],
    )?;
    validate_header_names(&ready.headers, &format!("{path}.headers"))?;
    validate_header_names(&ready.response_headers, &format!("{path}.responseHeaders"))?;
    require_probe(
        path,
        "command",
        ready.command.as_deref(),
        &[
            ("shell", ready.shell.is_some()),
            ("dir", ready.dir.is_some()),
            ("envFrom", ready.env_from.is_some()),
        ],
    )?;
    require_probe(
        path,
        "tcp",
        ready.tcp.as_deref(),
        &[
            ("tcpSend", ready.tcp_send.is_some()),
            ("tcpExpect", ready.tcp_expect.is_some()),
        ],
    )?;
    if ready.tcp.is_none() && ready.http.is_none() && ready.command.is_none() {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            format!("{path} must specify at least one of \"tcp\", \"http\", or \"command\""),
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
    if !(100..=599).contains(&ready.status) {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            format!("{path}.status must be between 100 and 599"),
            ExitCode::InvalidArgs,
        ));
    }
    duration_at(&ready.timeout, &format!("{path}.timeout"))?;
    duration_at(&ready.interval, &format!("{path}.interval"))?;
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
            require_probe(
                path,
                "http",
                obj.http.as_deref(),
                &[
                    ("headers", !obj.headers.is_empty()),
                    ("responseHeaders", !obj.response_headers.is_empty()),
                    ("json", !obj.json.is_empty()),
                    ("bodyContains", obj.body_contains.is_some()),
                    ("bodyNotContains", obj.body_not_contains.is_some()),
                    ("status", obj.status != default_ready_status()),
                ],
            )?;
            validate_header_names(&obj.headers, &format!("{path}.headers"))?;
            validate_header_names(&obj.response_headers, &format!("{path}.responseHeaders"))?;
            require_probe(
                path,
                "command",
                obj.command.as_deref(),
                &[
                    ("shell", obj.shell.is_some()),
                    ("dir", obj.dir.is_some()),
                    ("envFrom", obj.env_from.is_some()),
                ],
            )?;
            require_probe(
                path,
                "tcp",
                obj.tcp.as_deref(),
                &[
                    ("tcpSend", obj.tcp_send.is_some()),
                    ("tcpExpect", obj.tcp_expect.is_some()),
                ],
            )?;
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
            if let Some(ref env_from) = obj.env_from {
                if !services.contains_key(env_from) {
                    return Err(RuntreeError::new(
                        "CONFIG_INVALID",
                        format!("{path}.envFrom references unknown service \"{env_from}\""),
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
            let interval_ms = duration_at(&obj.interval, &format!("{path}.interval"))?;
            if interval_ms < 1_000 {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!(
                        "{path}.interval must be at least \"1s\" (got \"{}\")",
                        obj.interval
                    ),
                    ExitCode::InvalidArgs,
                ));
            }
            let timeout_ms = duration_at(&obj.timeout, &format!("{path}.timeout"))?;
            if timeout_ms < 200 {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!(
                        "{path}.timeout must be at least \"200ms\" (got \"{}\")",
                        obj.timeout
                    ),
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
    require_probe(
        path,
        "http",
        check.http.as_deref(),
        &[
            ("headers", !check.headers.is_empty()),
            ("responseHeaders", !check.response_headers.is_empty()),
            ("body", check.body.is_some()),
            ("json", !check.json.is_empty()),
            ("bodyContains", check.body_contains.is_some()),
            ("bodyNotContains", check.body_not_contains.is_some()),
            ("status", check.status != default_ready_status()),
            ("method", !check.method.eq_ignore_ascii_case("GET")),
        ],
    )?;
    validate_header_names(&check.headers, &format!("{path}.headers"))?;
    validate_header_names(&check.response_headers, &format!("{path}.responseHeaders"))?;
    require_probe(
        path,
        "command",
        check.command.as_deref(),
        &[("shell", check.shell.is_some()), ("dir", check.dir != ".")],
    )?;
    if check.http.is_none() && check.command.is_none() {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            format!("{path} must specify at least one of \"http\" or \"command\""),
            ExitCode::InvalidArgs,
        ));
    }
    let method_upper = check.method.trim().to_ascii_uppercase();
    if !matches!(
        method_upper.as_str(),
        "GET" | "HEAD" | "POST" | "PUT" | "PATCH" | "DELETE"
    ) {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            format!(
                "{path}.method is unsupported (expected GET, HEAD, POST, PUT, PATCH, or DELETE)"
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
    duration_at(&check.timeout, &format!("{path}.timeout"))?;
    Ok(())
}

fn validate_header_names(headers: &BTreeMap<String, String>, path: &str) -> RuntreeResult<()> {
    for name in headers.keys() {
        let valid = !name.is_empty()
            && name.bytes().all(|b| {
                matches!(
                    b,
                    b'!' | b'#'
                        | b'$'
                        | b'%'
                        | b'&'
                        | b'\''
                        | b'*'
                        | b'+'
                        | b'-'
                        | b'.'
                        | b'^'
                        | b'_'
                        | b'`'
                        | b'|'
                        | b'~'
                        | b'0'..=b'9'
                        | b'A'..=b'Z'
                        | b'a'..=b'z'
                )
            });
        if !valid {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                format!("{path}: invalid HTTP header name"),
                ExitCode::InvalidArgs,
            )
            .with_detail("field", path.to_string().into()));
        }
    }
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
                    format!("Invalid {path}.path: must start with \"/\" (e.g. \"/app\")"),
                    ExitCode::InvalidArgs,
                ));
            }
        }
        if let Some(ref host) = obj.host {
            if !is_valid_direct_host(host) {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!(
                        "Invalid {path}.host: expected a hostname or IP without scheme, port, or path (e.g. \"app.example.test\")"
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
                        "Invalid {path}.bindHost: expected a bind IP or hostname (e.g. \"127.0.0.1\" or \"0.0.0.0\")"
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
                    format!("{path}.subdomain / {path}.name only apply to `proxy` mode"),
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
                    format!("Invalid {path}.subdomain"),
                    ExitCode::InvalidArgs,
                ));
            }
        }
        if let Some(name) = &obj.name {
            if !is_valid_route_name(name) {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!("Invalid {path}.name"),
                    ExitCode::InvalidArgs,
                ));
            }
        }
        if let Some(pv) = &obj.port_var {
            if !is_valid_env_key(pv) {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!("Invalid {path}.portVar: expected an environment variable name"),
                    ExitCode::InvalidArgs,
                ));
            }
        }
        if let Some(hv) = &obj.host_var {
            if !is_valid_env_key(hv) {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!("Invalid {path}.hostVar: expected an environment variable name"),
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
                    format!("Invalid {path}.paths: every path prefix must start with \"/\""),
                    ExitCode::InvalidArgs,
                ));
            }
        }
    }
    Ok(())
}

/// Generates the JSON Schema document for `runtree.yaml`,
/// used by IDE YAML language servers and `runtree schema`.
pub fn build_runtree_json_schema() -> Value {
    let schema = schema_for!(RuntreeConfig);
    let mut document = serde_json::to_value(schema).expect("schema serialization should succeed");
    for (field, property) in document["properties"].as_object_mut().unwrap() {
        property["x-runtree"] = template_metadata("RuntreeConfig", field);
    }
    for (definition, schema) in document["$defs"].as_object_mut().unwrap() {
        if let Some(fields) = schema.get_mut("properties").and_then(Value::as_object_mut) {
            for (field, property) in fields {
                property["x-runtree"] = template_metadata(definition, field);
            }
        }
    }
    document["patternProperties"] = serde_json::json!({
        "^x-": {
            "description": "Optional top-level extension fields (for reusable YAML anchors), ignored after anchor expansion."
        }
    });
    // Schema output is canonical, independent of application data ordering.
    document.sort_all_objects();
    document
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase", try_from = "String")]
pub enum ConfigMode {
    #[default]
    Fallback,
    Merge,
    Override,
}

impl ConfigMode {
    pub const ALL: [Self; 3] = [Self::Fallback, Self::Merge, Self::Override];

    pub fn name(self) -> &'static str {
        match self {
            Self::Fallback => "fallback",
            Self::Merge => "merge",
            Self::Override => "override",
        }
    }
}

// Require a scalar even for unit variants: e.g. `{merge: null}` is not a mode.
impl TryFrom<String> for ConfigMode {
    type Error = String;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::ALL
            .into_iter()
            .find(|mode| mode.name() == value)
            .ok_or_else(|| format!("Choose one of: {}.", Self::ALL.map(Self::name).join(", ")))
    }
}

/// Collect the required keys along mergeable map paths. Array items are
/// replaced wholesale, so their definitions must stay strict in every mode.
fn standalone_requirements(
    schema: &Value,
    defs: &Value,
    partial: &mut std::collections::BTreeSet<String>,
) -> Option<Value> {
    if let Some(name) = schema["$ref"]
        .as_str()
        .and_then(|s| s.strip_prefix("#/$defs/"))
    {
        if defs[name]["required"].is_array() {
            partial.insert(name.to_owned());
        }
        return standalone_requirements(&defs[name], defs, partial);
    }
    // As in config diagnostics, untagged alternatives have disjoint shapes.
    // Only the object alternative can impose required keys.
    if let Some(variants) = schema["anyOf"].as_array() {
        return variants
            .iter()
            .find_map(|v| standalone_requirements(v, defs, partial));
    }
    let mut result = serde_json::Map::new();
    if schema["required"].is_array() {
        result.insert("required".into(), schema["required"].clone());
    }
    if let Some(properties) = schema["properties"].as_object() {
        for (key, child) in properties {
            if let Some(required) = standalone_requirements(child, defs, partial) {
                result
                    .entry("properties")
                    .or_insert_with(|| serde_json::json!({}))[key] = required;
            }
        }
    }
    if schema["additionalProperties"].is_object()
        && let Some(required) =
            standalone_requirements(&schema["additionalProperties"], defs, partial)
    {
        result.insert("additionalProperties".into(), required);
    }
    (!result.is_empty()).then_some(Value::Object(result))
}

/// A merge overlay may supply a single property inside a nested definition.
/// The complete result is always checked against the repository model.
pub fn build_personal_json_schema() -> Value {
    let mut schema = build_runtree_json_schema();
    let mut partial = std::collections::BTreeSet::new();
    let required = standalone_requirements(&schema, &schema["$defs"], &mut partial)
        .expect("repository configuration has required keys");
    schema.as_object_mut().unwrap().remove("required");
    for name in partial {
        schema["$defs"][name]
            .as_object_mut()
            .unwrap()
            .remove("required");
    }
    schema["title"] = serde_json::json!("Personal runtree configuration");
    schema["properties"]["configMode"] = serde_json::json!({
        "type":"string", "enum":ConfigMode::ALL, "default":ConfigMode::default(),
        "description":"Use when the repo config is absent, merge over it, or replace it."
    });
    schema["properties"]["runtime"] = serde_json::json!({
        "type":"object", "additionalProperties":false,
        "properties":{"allowExternalReuse":{"type":"boolean"}},"required":["allowExternalReuse"]
    });
    schema["if"] = serde_json::json!({"properties":{"configMode":{"const":ConfigMode::Merge}},"required":["configMode"]});
    schema["else"] = required;
    schema.sort_all_objects();
    schema
}

fn template_metadata(definition: &str, field: &str) -> Value {
    let (mode, phase) = match (definition, field) {
        ("RuntreeConfig", "services" | "worktree" | "tasks" | "verify") => ("nested", "config"),
        ("WorktreeHooksConfig", "preRemove" | "postRemove") => ("restricted", "removal"),
        ("EnvironmentConfig", "url") => ("restricted", "endpoint"),
        ("EnvironmentConfig", "exports" | "exportsPatch") => ("recursive", "values"),
        ("EnvironmentConfig" | "SplitConfig", "command") => ("yes", "launch"),
        (
            "EnvironmentConfig",
            "dependsOn" | "requires" | "compatibleWith" | "bind" | "prepare" | "beforeStart"
            | "afterReady",
        ) => ("no", "selection"),
        ("EnvironmentConfig", "links" | "splits" | "ready" | "health" | "verify" | "logs") => {
            ("nested", "launch")
        }
        ("ServiceLogsObject", "command" | "stream") => ("conditional", "launch"),
        ("EnvironmentConfig" | "TaskConfig", "envFiles") => ("paths", "environment"),
        ("EnvFileObject", "path") => ("yes", "environment"),
        ("EnvironmentConfig" | "TaskConfig", "env") => ("values", "environment"),
        ("EnvironmentConfig" | "TaskConfig", "envJson" | "envJsonPatch") => {
            ("recursive", "environment")
        }
        ("TaskConfig", "command" | "check") | ("TaskCheck", "command") => ("conditional", "task"),
        ("LinkTargetObject", "url" | "label") => ("yes", "launch"),
        ("LinkTargetObject", "query") => ("values", "launch"),
        ("ReadyCheckConfig" | "ServiceHealthObject" | "VerifyCheckConfig", key) => match key {
            "command" | "tcpSend" | "tcpExpect" | "body" => ("conditional", "launch"),
            "tcp" | "http" => ("yes", "launch"),
            "headers" | "responseHeaders" | "bodyContains" | "bodyNotContains" => {
                ("values", "launch")
            }
            "json" => ("recursive", "launch"),
            _ => ("no", "config"),
        },
        ("ServiceConfig", "environments") => ("nested", "selection"),
        _ => ("no", "config"),
    };
    let mut meta = serde_json::json!({"templates":mode, "phase":phase});
    if mode == "recursive"
        && matches!(
            field,
            "exports" | "exportsPatch" | "envJson" | "envJsonPatch"
        )
    {
        meta["nestedKeys"] = Value::from("string");
        meta["collisions"] = Value::from("lastDeclarationWins");
    }
    if mode != "no" {
        meta["context"] = Value::from(match (mode, definition, field) {
            (_, "WorktreeHooksConfig", _) => {
                "Worktree hook variables only. See `runtree docs --section templates`."
            }
            ("restricted", ..) => {
                "Only public configuration strings from {{ services.<id>.exports.<name> }}, {{ contexts.<id>.name }} or {{ contexts.<id>.values.<key> }} (including optional peer fallbacks with `?.` and `??`), including nested paths. No env, shell, route or port inputs, even transitively, and no `?? null`. See `runtree docs --section templates` (TEMPLATE_CONTEXT_UNAVAILABLE, INVALID_RESOLVED_URL)."
            }
            ("nested", ..) => "See the referenced type for individual fields.",
            (_, "TaskConfig" | "TaskCheck", _) => {
                "Task context; prepare runs before service values. interpolate controls command and check only."
            }
            (_, "EnvironmentConfig", "envFiles") => {
                "Run metadata, injected variables and selected services before loading files. Use services.<id> for endpoints."
            }
            (_, "EnvFileObject", _) => "Enclosing service or task before loading files.",
            (_, "EnvironmentConfig", "env") => {
                "Run, selected services, own endpoints and earlier environment values. Variable names are literal."
            }
            (_, "EnvironmentConfig", "envJson" | "envJsonPatch") => {
                "Run, selected services, own endpoints and earlier environment values. Variable names are literal. Nested keys use string templates."
            }
            ("conditional", "ServiceLogsObject", _) => {
                "Service launch context when interpolate is true; otherwise literal. Runtime RUNTREE_LOGS_* variables are passed in the process environment."
            }
            ("conditional", ..) => "Check context when interpolate is true; otherwise literal.",
            _ => {
                "Run, selected services and available environment and endpoint values. See `runtree docs --section templates`."
            }
        });
    }
    meta
}
