use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

mod contexts;
mod primitives;
mod schema;
mod validate;

pub use contexts::{ContextRecord, Contexts};
pub use primitives::{
    DEFAULT_HTTP_PROXY_PORT, DEFAULT_HTTPS_PROXY_PORT, endpoint_context_error, has_interpolation,
    is_trustable_uri_scheme, is_valid_direct_host, is_valid_env_key, is_valid_env_secret_pattern,
    is_valid_identifier, is_valid_public_domain, is_valid_route_name, is_valid_secret_pattern,
    is_valid_tld, matches_secret_pattern, parse_age_duration_secs, parse_byte_size,
    parse_duration_ms, valid_endpoint, valid_public_url_template,
};
pub use schema::{
    ConfigMode, build_machine_json_schema, build_personal_json_schema, build_runtree_json_schema,
};

use primitives::{
    default_dot, default_env_command_timeout, default_env_command_ttl, default_health_failures,
    default_health_interval, default_health_timeout, default_http_method,
    default_logs_command_timeout, default_max_restarts, default_no_proxy, default_prereq_timeout,
    default_proxy_url, default_ready_interval, default_ready_status, default_ready_timeout,
    default_stop_timeout, default_task_timeout, default_tld, default_true, default_verify_timeout,
    default_worktree_setup_timeout, is_default_route_mode, is_default_worktree_setup_timeout,
    is_true, run_codes, skip_codes,
};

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

/// Process I/O transport for a managed service runner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum StdioMode {
    /// Use an OS PTY when available and automatically fall back to piped stdout/stderr when PTY allocation is blocked (default).
    #[default]
    Auto,
    /// Require an OS PTY; fail with `PTY_OPEN_FAILED` if unavailable.
    Pty,
    /// Always launch with piped stdout/stderr (no PTY, no `FORCE_COLOR=1`).
    Pipe,
}

/// Action taken when a managed service exceeds `limits.maxMemory`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum LimitAction {
    /// Record a lifecycle event and mark telemetry over-limit without stopping the process (default).
    #[default]
    Warn,
    /// Restart the managed service process group (respects `maxRestarts`).
    Restart,
    /// Stop the managed service process group cleanly (no auto-restart).
    Stop,
}

/// Optional per-service resource watchdog limits (evaluated against the service's full process tree).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ServiceLimitsConfig {
    /// Maximum resident memory (RSS) summed across the runner process tree (e.g. `"512Mi"`, `"2Gi"`).
    pub max_memory: String,
    /// Action taken when `maxMemory` is exceeded (`warn` default | `restart` | `stop`).
    #[serde(default)]
    pub action: LimitAction,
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
    Detailed(Box<ServiceHealthObject>),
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
    /// HTTP method for `http` verification checks (`GET`, `HEAD`, `POST`, `PUT`, `PATCH`, `DELETE`, or `OPTIONS`; default `"GET"`).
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
    /// One-shot task IDs (defined under top-level `tasks:`) executed sequentially right before signaling this service to stop (only when the service actually stops, e.g. last owner of a shared service). Skipped on `--force`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub before_stop: Vec<String>,
    /// One-shot task IDs (defined under top-level `tasks:`) executed sequentially right after this service exits (only when the service actually stops, e.g. last owner of a shared service). Skipped on `--force`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub after_stop: Vec<String>,
    /// Process I/O transport for this service (`auto` default: PTY with pipe fallback; `pty`: require PTY; `pipe`: piped stdout/stderr without PTY).
    #[serde(default)]
    pub stdio: StdioMode,
    /// Optional resource watchdog limits evaluated against this service's process tree.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limits: Option<ServiceLimitsConfig>,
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
    /// Grace period before escalating to SIGTERM and SIGKILL (default `"15s"`).
    #[serde(default = "default_stop_timeout")]
    pub stop_timeout: String,
    /// Crash auto-restart policy (`never`, `on-failure`, or `always`).
    #[serde(default)]
    pub restart: RestartPolicy,
    /// Maximum consecutive auto-restart attempts before marking the service exited (resets after 30s uptime; default 5).
    #[serde(default = "default_max_restarts")]
    pub max_restarts: u32,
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
    /// Relative glob or path patterns excluded from watching (in addition to `.git`, `.runtree`, and `.gitignore` when `useGitignore` is enabled).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ignore: Vec<String>,
    /// Honor `.gitignore` files when watching directories (default `true`).
    #[serde(default = "default_true")]
    pub use_gitignore: bool,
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
                ignore: Vec::new(),
                use_gitignore: true,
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

/// Optional personal link-opening preferences (configured in `~/.runtree/config.yaml`, `/etc/runtree/config.yaml`, or an active out-of-tree `runtree.local.yaml`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OpenPreferencesConfig {
    /// Additional URI schemes trusted for native links. Use bare scheme names without `:`. Only machine config (`~/.runtree/config.yaml` / `/etc/runtree/config.yaml`) or an active out-of-tree personal `runtree.local.yaml` can authorize custom schemes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trusted_schemes: Vec<String>,
    /// Override the native application launched for a URI scheme. Set `"none"` to print/copy the URL instead of launching an external app.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub schemes: BTreeMap<String, String>,
    /// Remap a native application name referenced by a repo's `links.<id>.app`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub apps: BTreeMap<String, String>,
}

/// Machine-wide confirmation policy for `confirm: true` selections and tasks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ConfirmMode {
    /// Allow interactive TTY approval or explicit `--yes` (default).
    #[default]
    AllowYes,
    /// Require an interactive human TTY confirmation prompt for protected selections/tasks even when `--yes` is supplied; reject non-TTY invocations.
    TtyOnly,
    /// Block all `confirm: true` selections/tasks even in a TTY (locked-down sandbox/CI policy).
    DenyAll,
}

/// Machine-wide security policy settings (`~/.runtree/config.yaml` or `/etc/runtree/config.yaml`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PolicyConfig {
    /// Confirmation policy for `confirm: true` selections and tasks (`allow-yes` default | `tty-only` | `deny-all`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirm_mode: Option<ConfirmMode>,
}

/// Machine-wide resource and concurrency limits (`~/.runtree/config.yaml` or `/etc/runtree/config.yaml`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MachineLimitsConfig {
    /// Maximum concurrent active runs across all repos on this machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 1))]
    pub max_active_runs: Option<usize>,
    /// Automatically stop active runs after this duration of inactivity (e.g. `"2h"`, `"30m"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idle_timeout: Option<String>,
}

/// Machine-wide runtime boundaries (`~/.runtree/config.yaml` or `/etc/runtree/config.yaml`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MachineRuntimeConfig {
    /// Allow services with `reuseExternal` to attach to matching externally owned processes (default `true`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_external_reuse: Option<bool>,
}

/// Machine-wide proxy listener defaults (overridable by `runtree.yaml` and `runtree.local.yaml`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MachineRoutingDefaults {
    /// Default local domain suffix in `proxy` mode when not set by repository or personal config (e.g. `"localhost"` or `"test"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tld: Option<String>,
    /// Default built-in reverse-proxy listening port when not set by repository or personal config.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// Default custom TLS certificate path for the built-in proxy (must be paired with `key`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cert: Option<String>,
    /// Default custom TLS private key path for the built-in proxy (must be paired with `cert`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// Default bind IP address for the built-in proxy when not set by repository or personal config (e.g. `"127.0.0.1"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bind: Option<String>,
}

/// Machine-wide worktree directory layout (`~/.runtree/config.yaml` or `/etc/runtree/config.yaml`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MachineWorktreeConfig {
    /// Parent directory for `runtree wt new` worktrees. Defaults to sibling `../<repo>-worktrees`.
    /// Supports `~/` expansion and optional `{repo}` placeholder (otherwise auto-namespaces `<baseDir>/<repo>-<hash8>/<slug>`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_dir: Option<String>,
}

fn deserialize_null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    T: Default + Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    let opt = Option::deserialize(deserializer)?;
    Ok(opt.unwrap_or_default())
}

/// Machine-wide `runtree` configuration (`~/.runtree/config.yaml` and optional `/etc/runtree/config.yaml`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MachineConfig {
    /// Machine-wide security policy settings (e.g. confirmation rules for protected selections/tasks).
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub policy: PolicyConfig,
    /// Machine-wide concurrency and idle-timeout limits across active runs.
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub limits: MachineLimitsConfig,
    /// Machine-wide runtime safety boundaries (e.g. external process reuse).
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub runtime: MachineRuntimeConfig,
    /// Default link-opening preferences (trusted schemes, per-scheme handlers, and app remaps).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open: Option<OpenPreferencesConfig>,
    /// Default outbound HTTP/HTTPS intercepting proxy settings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy: Option<ProxyConfig>,
    /// Default local reverse-proxy listener settings (overridable by repository or personal config).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routing: Option<MachineRoutingDefaults>,
    /// Machine-wide worktree placement defaults for `runtree wt new`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<MachineWorktreeConfig>,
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
    /// External public origin (supports optional `{port}` in `proxy` and `direct` modes, and `{host}` in `proxy` mode). `RUNTREE_PUBLIC_URL` takes precedence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub public_url: Option<String>,
    /// Wildcard public preview domain suffix (e.g. `"preview.example.test"`). Mints single-label `<flattened>.<publicDomain>` preview origins for every proxy-routed service (default scheme `https`; override with `RUNTREE_PUBLIC_SCHEME`). `RUNTREE_PUBLIC_DOMAIN` takes precedence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub public_domain: Option<String>,
    /// Worktree slug eligible for external fallback routing (default: main worktree).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_worktree: Option<String>,
    /// Optional custom TLS certificate path; must be paired with `key`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cert: Option<String>,
    /// Optional custom TLS private key path; must be paired with `cert`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// When `true` in `proxy` mode, rewrites eligible upstream `Set-Cookie` headers to `Domain=<project>.<tld>` on local routes or `Domain=<publicDomain>` on `publicDomain` preview routes (skipping `__Host-` cookies). Session reuse depends on browser policy and application state. Defaults to `false`.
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
            public_domain: None,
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
    /// Shell commands executed from the main repo root by `runtree wt gc` after a worktree directory was deleted externally (expanded with the deleted worktree's cached `{{ worktree.slug }}`, `{{ worktree.dbSlug }}`, `{{ worktree.slot }}`, `{{ worktree.dataDir }}`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub post_remove: Vec<String>,
}

impl Default for WorktreeHooksConfig {
    fn default() -> Self {
        Self {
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
/// `{{ worktree.branch }}`, `{{ worktree.path }}`, `{{ worktree.mainPath }}`, `{{ worktree.dataDir }}`, `{{ run.id }}`, `{{ run.dir }}`, `{{ environment }}`, `{{ services.<id>.environment }}`, `{{ services.<id>.exports.<name> }}`,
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
}
