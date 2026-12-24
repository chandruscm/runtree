use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

use crate::config::{
    HealthAction, RestartPolicy, RouteMode, ServiceScope, SplitLayout, StopSignal,
};

fn default_true() -> bool {
    true
}

fn is_zero_u32(v: &u32) -> bool {
    *v == 0
}

fn is_zero_usize(v: &usize) -> bool {
    *v == 0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentOrigin {
    Main,
    Antigravity,
    Claude,
    Codex,
    Cursor,
    Worktrunk,
    Clove,
    Git,
}

impl AgentOrigin {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Main => "main",
            Self::Antigravity => "antigravity",
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Cursor => "cursor",
            Self::Worktrunk => "worktrunk",
            Self::Clove => "clove",
            Self::Git => "git",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeInfo {
    pub path: String,
    pub head: String,
    pub branch: Option<String>,
    pub slug: String,
    pub is_main: bool,
    pub is_detached: bool,
    pub is_locked: bool,
    pub is_prunable: bool,
    pub origin: AgentOrigin,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoContext {
    pub repo_root: String,
    pub repo_name: String,
    /// Local discovery metadata for starter previews.
    #[serde(skip)]
    pub repo_name_source: &'static str,
    pub current_worktree_path: String,
    pub worktrees: Vec<WorktreeInfo>,
    pub current_worktree: WorktreeInfo,
    #[serde(default = "default_true")]
    pub is_git_repo: bool,
    /// True when git worktree metadata (e.g. `<main>/.git/worktrees/<slug>`) could not be read
    /// due to sandbox/permission restrictions and `runtree` recovered worktree identity from `.git`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub git_sandbox_restricted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ServiceState {
    Configured,
    Running,
    Starting,
    External,
    Unhealthy,
    Stopped,
}

impl ServiceState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Configured => "configured",
            Self::Running => "running",
            Self::Starting => "starting",
            Self::External => "external",
            Self::Unhealthy => "unhealthy",
            Self::Stopped => "stopped",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ServiceHealthState {
    Healthy,
    Degraded,
    Unhealthy,
}

impl ServiceHealthState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Healthy => "healthy",
            Self::Degraded => "degraded",
            Self::Unhealthy => "unhealthy",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ServiceOrigin {
    Runtree,
    External,
    Remote,
    Configuration,
    None,
}

impl ServiceOrigin {
    pub fn ownership(self, scope: ServiceScope) -> &'static str {
        match self {
            Self::Remote => "remote",
            Self::Configuration => "configuration",
            Self::External => "external",
            Self::Runtree if scope != ServiceScope::Run => "shared",
            Self::Runtree => "managed",
            Self::None => "none",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PaneKind {
    Runner,
    Shell,
    Custom,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaneInfo {
    pub pane_id: String,
    pub deployment_id: String,
    pub repo_root: String,
    pub worktree_slug: String,
    pub worktree_path: String,
    pub env_name: String,
    pub service_id: String,
    pub scope: ServiceScope,
    pub name: String,
    pub kind: PaneKind,
    pub cwd: String,
    pub command: String,
    pub pid: Option<u32>,
    pub running: bool,
    pub exit_code: Option<i32>,
    pub cols: u16,
    pub rows: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_pct: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route_port: Option<u16>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub allocated_ports: BTreeMap<String, u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub health: Option<ServiceHealthState>,
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub consecutive_failures: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_healthy_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_health_error: Option<String>,
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub restart_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RouteInfo {
    pub hostname: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path_prefix: Option<String>,
    pub url: String,
    pub target_port: u16,
    pub repo_root: String,
    pub worktree_slug: String,
    pub env_name: String,
    pub service_id: String,
    pub pane_id: Option<String>,
    pub pid: Option<u32>,
    pub https: bool,
    #[serde(default)]
    pub is_default_fallback: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cookie_domain: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedLink {
    pub id: String,
    pub label: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedSplit {
    pub name: String,
    pub run: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    pub cwd: String,
    pub relative_cwd: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedRouteSpec {
    #[serde(default)]
    pub mode: RouteMode,
    pub route_name: String,
    pub hostname: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    pub origin: String,
    pub ws_origin: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub public_url: Option<String>,
    #[serde(default)]
    pub is_default_fallback: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allocated_port: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub internal_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bind_host: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port_var: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_var: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_port: Option<u16>,
    pub https: bool,
    pub proxy_port: u16,
    #[serde(default = "default_true")]
    pub link: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cookie_domain: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedReadyCheck {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tcp: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tcp_send: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tcp_expect: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub http: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub headers: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub response_headers: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub body_contains: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub body_not_contains: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub json: BTreeMap<String, serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command_env: Option<BTreeMap<String, String>>,
    pub status: u16,
    pub timeout_ms: u64,
    pub interval_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedHealthCheck {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tcp: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tcp_send: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tcp_expect: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub http: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub headers: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub response_headers: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub body_contains: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub body_not_contains: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub json: BTreeMap<String, serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command_env: Option<BTreeMap<String, String>>,
    pub status: u16,
    pub interval_ms: u64,
    pub timeout_ms: u64,
    pub failures: u32,
    #[serde(default)]
    pub action: HealthAction,
    /// Optional startup grace period (typically inherited from `ready.timeout_ms`) during which
    /// initial boot probe failures do not mark the service degraded before its first healthy check.
    #[serde(default)]
    pub startup_grace_ms: u64,
}

impl ResolvedHealthCheck {
    pub fn as_ready_probe(&self) -> ResolvedReadyCheck {
        ResolvedReadyCheck {
            tcp: self.tcp.clone(),
            tcp_send: self.tcp_send.clone(),
            tcp_expect: self.tcp_expect.clone(),
            http: self.http.clone(),
            headers: self.headers.clone(),
            response_headers: self.response_headers.clone(),
            body_contains: self.body_contains.clone(),
            body_not_contains: self.body_not_contains.clone(),
            json: self.json.clone(),
            command: self.command.clone(),
            shell: self.shell.clone(),
            cwd: self.cwd.clone(),
            command_env: self.command_env.clone(),
            status: self.status,
            timeout_ms: self.timeout_ms,
            interval_ms: self.interval_ms,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedVerifyCheck {
    #[serde(skip)]
    pub related_services: std::collections::BTreeSet<String>,
    pub id: String,
    pub config_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub http: Option<String>,
    pub method: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub headers: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub response_headers: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub body_is_json: bool,
    pub status: u16,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub body_contains: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub body_not_contains: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub json: BTreeMap<String, serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell: Option<String>,
    pub cwd: String,
    pub env: BTreeMap<String, String>,
    pub timeout_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HttpProbeTiming {
    pub timeout_ms: u64,
    pub total_ms: u64,
    pub reached_phase: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dns_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tcp_connect_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tls_handshake_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ttfb_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_read_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub resolved_addresses: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connected_address: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alpn: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchOverride {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub configured: Option<String>,
    pub effective: String,
    pub source: String,
    pub provisional: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedDetectRule {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub process: Option<String>,
    pub match_cwd: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedService {
    pub environment: String,
    pub endpoint: Option<String>,
    /// Based on the declaration, even during observation before envCommand runs.
    pub managed: bool,
    #[serde(skip)]
    pub exports: BTreeMap<String, serde_json::Value>,
    pub id: String,
    pub dir: String,
    pub cwd: String,
    pub command: String,
    pub scope: ServiceScope,
    pub layout: SplitLayout,
    pub splits: Vec<ResolvedSplit>,
    pub depends_on: Vec<String>,
    pub before_start: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub after_ready: Vec<String>,
    pub route: Option<ResolvedRouteSpec>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub named_ports: BTreeMap<String, Option<u16>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub allocated_ports: BTreeMap<String, u16>,
    pub env: BTreeMap<String, String>,
    /// Keys whose resolved values originate from a declared secret source (provenance-only).
    #[serde(skip)]
    pub tainted_env_keys: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub explicit_env_keys: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env_passthrough: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env_exclude: Vec<String>,
    #[serde(default)]
    pub inherit_env: bool,
    pub ready: Option<ResolvedReadyCheck>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub health: Option<ResolvedHealthCheck>,
    pub detect: Option<ResolvedDetectRule>,
    pub links: Vec<ResolvedLink>,
    pub stop_signal: StopSignal,
    pub stop_timeout_ms: u64,
    #[serde(default)]
    pub restart: RestartPolicy,
    #[serde(default)]
    pub max_restarts: u32,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub launch_overrides: BTreeMap<String, LaunchOverride>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub runtime_notes: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing_env_files: Vec<String>,
}

impl ResolvedService {
    pub fn single_named_port(&self) -> Option<u16> {
        if self.named_ports.len() == 1 {
            self.allocated_ports.values().next().copied()
        } else {
            None
        }
    }

    pub fn origin_url(&self) -> Option<String> {
        self.route.as_ref().map(|r| r.origin.clone()).or_else(|| {
            url::Url::parse(self.endpoint.as_deref()?)
                .ok()
                .map(|u| u.origin().ascii_serialization())
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedTask {
    pub scope: ServiceScope,
    pub lock_key: String,
    #[serde(default)]
    pub check: Option<crate::TaskCheck>,
    #[serde(skip)]
    pub sensitive: crate::SensitiveValues,
    pub id: String,
    pub dir: String,
    pub cwd: String,
    pub command: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env_from: Option<String>,
    pub depends_on: Vec<String>,
    pub env: BTreeMap<String, String>,
    #[serde(skip)]
    pub tainted_env_keys: BTreeSet<String>,
    pub timeout_ms: u64,
    pub confirm: bool,
}

#[derive(Debug, Clone)]
pub struct ResolvedExec {
    pub sensitive: crate::SensitiveValues,
    pub service_id: Option<String>,
    pub cwd: String,
    pub command: Vec<String>,
    pub shell: Option<String>,
    pub env: BTreeMap<String, String>,
    pub tainted_env_keys: BTreeSet<String>,
    pub env_exclude: Vec<String>,
    pub confirm: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedDeployment {
    #[serde(skip)]
    pub sensitive: crate::SensitiveValues,
    pub project: String,
    pub repo_root: String,
    pub worktree: WorktreeInfo,
    pub env_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    pub confirm: bool,
    pub deployment_id: String,
    pub shared_deployment_id: String,
    pub services: Vec<ResolvedService>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub verify: Vec<ResolvedVerifyCheck>,
    pub links: Vec<ResolvedLink>,
    pub link_warnings: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env_warnings: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub detect_warnings: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub config_warnings: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub runtree_env: BTreeMap<String, String>,
    /// Run-level process inputs (proxy/CA and `RUNTREE_*` variables).
    /// Never serialized to prevent accidental exposure of unredacted secrets.
    #[serde(skip)]
    pub env: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing_env_files: Vec<String>,
    /// Missing `.env` files that have a sibling example/template file (e.g. `".env" -> ".env.example"`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub missing_env_templates: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing_required_env_files: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing_required_env_vars: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing_env_commands: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub loaded_env_files: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assumed_json_patch_targets: Vec<String>,
    #[serde(default, skip_serializing_if = "is_zero_usize")]
    pub applied_json_patches: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy_ca_cert: Option<String>,
    pub routing_enabled: bool,
    pub routing_https: bool,
    pub routing_port: u16,
    pub routing_bind: String,
    pub routing_tld: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routing_public_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routing_cert: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routing_key: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyCheckObservation {
    pub ok: bool,
    pub observed_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LastVerifySummary {
    /// `"passed"` | `"failed"` | `"partial"` | `"skipped"`
    pub status: String,
    pub passed: usize,
    pub failed: usize,
    pub configured: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub failed_checks: Vec<String>,
    pub observed_at: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stale: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stale_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceRuntimeStatus {
    pub environment: String,
    pub ownership: String,
    pub id: String,
    pub scope: ServiceScope,
    pub layout: SplitLayout,
    pub state: ServiceState,
    pub origin: ServiceOrigin,
    pub pid: Option<u32>,
    pub port: Option<u16>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub allocated_ports: BTreeMap<String, u16>,
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin_url: Option<String>,
    pub hostname: Option<String>,
    pub deployment_id: String,
    pub panes: Vec<PaneInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared_owners: Option<Vec<String>>,
    pub links: Vec<ResolvedLink>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub health: Option<ServiceHealthState>,
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub consecutive_failures: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_healthy_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_health_error: Option<String>,
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub restart_count: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub startup_readiness: Option<String>,
}

impl ServiceRuntimeStatus {
    pub fn runner(&self) -> Option<&PaneInfo> {
        if self.origin == ServiceOrigin::Runtree {
            self.panes.iter().find(|p| p.kind == PaneKind::Runner)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeploymentStatus {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub tasks: BTreeMap<String, crate::TaskStatus>,
    pub selections: crate::Selections,
    pub preset: Option<String>,
    pub worktree_slug: String,
    pub worktree_path: String,
    pub branch: Option<String>,
    pub origin: AgentOrigin,
    pub is_main: bool,
    pub env_name: String,
    pub active: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub starting: bool,
    pub deployment_id: String,
    pub running_count: usize,
    pub total_count: usize,
    pub services: Vec<ServiceRuntimeStatus>,
    pub links: Vec<ResolvedLink>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing_required_env_files: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing_required_env_vars: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_verify: Option<LastVerifySummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeStatusGroup {
    pub worktree: WorktreeInfo,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub config_sources: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config_error: Option<crate::RuntreeError>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_preset: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub available_presets: Vec<String>,
    pub deployments: Vec<DeploymentStatus>,
    pub has_active_deployments: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DaemonInfo {
    #[serde(default)]
    pub runs: Vec<crate::RunRecord>,
    #[serde(default)]
    pub protocol_version: u32,
    pub pid: u32,
    pub version: String,
    pub socket_path: String,
    pub started_at: String,
    pub pane_count: usize,
    pub route_count: usize,
    pub proxy_listening: bool,
    pub proxy_https: bool,
    pub proxy_port: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy_bind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy_settings: Option<crate::EnsureProxyRequest>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoStatusSnapshot {
    pub project: String,
    pub repo_root: String,
    pub config_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_preset: Option<String>,
    pub available_presets: Vec<String>,
    pub daemon_running: bool,
    pub daemon_pid: Option<u32>,
    pub proxy_listening: bool,
    pub proxy_url: Option<String>,
    pub worktrees: Vec<WorktreeStatusGroup>,
    pub active_deployment_count: usize,
    pub shared_owners: BTreeMap<String, Vec<String>>,
    pub checked_at: String,
}
