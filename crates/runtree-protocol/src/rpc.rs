use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::config::{
    EnvCommandFormat, RestartPolicy, RouteMode, ServiceScope, StdioMode, StopSignal,
};
use crate::exit_code::RuntreeError;
use crate::status::{
    DaemonInfo, EventStreamRequest, LastVerifySummary, LogMark, LogQueryRequest, LogQueryResponse,
    LogSummaryResponse, ObservationEvent, PaneInfo, PaneKind, ResolvedHealthCheck,
    ResolvedServiceLimits, RouteInfo, ServiceHealthState, TrafficQueryRequest,
    TrafficQueryResponse, TrafficRecord, TrafficStreamRequest, VerifyCheckObservation,
};

pub const PROTOCOL_VERSION: u32 = 1;

fn default_true() -> bool {
    true
}

/// For a checkout, env_name is the canonical, reversible selection key. For
/// shared processes it is the exact service environment, independent of consumers.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeploymentKey {
    pub repo_root: String,
    pub env_name: String,
    pub worktree_path: Option<String>,
}

impl DeploymentKey {
    /// Environment names cannot contain `:`. Namespace checkout owners without
    /// changing the public environment or the repository owner record format.
    pub fn owner_environment(&self) -> String {
        match &self.worktree_path {
            None => self.env_name.clone(),
            Some(path) => format!(
                "{}:{}",
                self.env_name,
                path.replace('%', "%25").replace(':', "%3A")
            ),
        }
    }

    pub fn operation_lock(&self) -> String {
        if self.worktree_path.is_none() {
            // Serialize acquisition of multiple shared providers without lock ordering cycles.
            Self::shared_operation_lock(&self.repo_root)
        } else {
            self.lock_key()
        }
    }

    pub fn shared_operation_lock(repo_root: &str) -> String {
        format!("shared:{repo_root}")
    }

    pub fn new(repo: &str, env: &str, path: &str, scope: ServiceScope) -> Self {
        Self {
            repo_root: repo.into(),
            env_name: env.into(),
            worktree_path: (scope != ServiceScope::Repository).then(|| path.into()),
        }
    }

    pub fn lock_key(&self) -> String {
        serde_json::to_string(self).expect("deployment key contains only strings")
    }
}

fn is_zero_usize(v: &usize) -> bool {
    *v == 0
}

/// Minimal daemon metadata, including runs with no local PTY. Never store commands or variables here.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunRecord {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub tasks: BTreeMap<String, TaskStatus>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub stale_services: BTreeMap<String, Vec<String>>,
    pub id: String,
    pub key: DeploymentKey,
    pub worktree_slug: String,
    pub selections: crate::Selections,
    pub scopes: BTreeMap<String, ServiceScope>,
    /// Only providers still attached to this run. Selections remain immutable.
    pub origins: BTreeMap<String, crate::ServiceOrigin>,
    pub dependencies: BTreeMap<String, Vec<String>>,
    pub preset: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub startup_readiness: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub verify_observations: BTreeMap<String, VerifyCheckObservation>,
    #[serde(default, skip_serializing_if = "is_zero_usize")]
    pub verify_configured_count: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verify_observed_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verify_stale_reason: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub starting: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<u64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub on_demand_logs: BTreeMap<String, crate::OnDemandLogsCapability>,
}

impl RunRecord {
    pub fn last_verify_summary(&self) -> Option<LastVerifySummary> {
        let observed_at = self.verify_observed_at.clone()?;
        let configured = self
            .verify_configured_count
            .max(self.verify_observations.len());
        let stale = self.verify_stale_reason.is_some();
        let stale_reason = self.verify_stale_reason.clone();
        if self.verify_observations.is_empty() {
            if configured == 0 {
                return None;
            }
            return Some(LastVerifySummary {
                status: "skipped".into(),
                passed: 0,
                failed: 0,
                configured,
                failed_checks: vec![],
                observed_at,
                stale,
                stale_reason,
            });
        }
        let passed = self.verify_observations.values().filter(|v| v.ok).count();
        let failed_checks: Vec<String> = self
            .verify_observations
            .iter()
            .filter(|(_, v)| !v.ok)
            .map(|(k, _)| k.clone())
            .collect();
        let failed = failed_checks.len();
        let status = if failed > 0 {
            "failed"
        } else if configured > 0 && passed < configured {
            "partial"
        } else {
            "passed"
        };
        Some(LastVerifySummary {
            status: status.into(),
            passed,
            failed,
            configured,
            failed_checks,
            observed_at,
            stale,
            stale_reason,
        })
    }

    pub fn try_service_key(&self, id: &str) -> Option<DeploymentKey> {
        let scope = *self.scopes.get(id)?;
        match scope {
            ServiceScope::Repository => Some(DeploymentKey::new(
                &self.key.repo_root,
                self.selections.get(id)?,
                "",
                ServiceScope::Repository,
            )),
            ServiceScope::Run => Some(self.key.clone()),
            ServiceScope::Worktree => Some(DeploymentKey {
                env_name: self.selections.get(id)?.clone(),
                ..self.key.clone()
            }),
        }
    }

    pub fn service_key(&self, id: &str) -> DeploymentKey {
        self.try_service_key(id).unwrap_or_else(|| self.key.clone())
    }
}

impl crate::ResolvedDeployment {
    pub fn service_key(&self, svc: &crate::ResolvedService) -> DeploymentKey {
        let name = match svc.scope {
            ServiceScope::Repository | ServiceScope::Worktree => &svc.environment,
            ServiceScope::Run => &self.env_name,
        };
        DeploymentKey::new(&self.repo_root, name, &self.worktree.path, svc.scope)
    }

    pub fn run_record(&self) -> RunRecord {
        RunRecord {
            tasks: BTreeMap::new(),
            stale_services: BTreeMap::new(),
            id: self.deployment_id.clone(),
            key: DeploymentKey::new(
                &self.repo_root,
                &self.env_name,
                &self.worktree.path,
                ServiceScope::Run,
            ),
            worktree_slug: self.worktree.slug.clone(),
            selections: self
                .services
                .iter()
                .map(|s| (s.id.clone(), s.environment.clone()))
                .collect(),
            scopes: self
                .services
                .iter()
                .map(|s| (s.id.clone(), s.scope))
                .collect(),
            dependencies: self
                .services
                .iter()
                .map(|s| (s.id.clone(), s.depends_on.clone()))
                .collect(),
            origins: BTreeMap::new(),
            preset: self.preset.clone(),
            startup_readiness: BTreeMap::new(),
            verify_observations: BTreeMap::new(),
            verify_configured_count: self.verify.len(),
            verify_observed_at: None,
            verify_stale_reason: None,
            starting: false,
            cursor: None,
            on_demand_logs: self
                .services
                .iter()
                .filter_map(|s| {
                    s.logs.as_ref().map(|l| {
                        (
                            s.id.clone(),
                            crate::OnDemandLogsCapability {
                                pull: l.command.as_deref().is_some_and(|c| !c.trim().is_empty()),
                                stream: l.stream.as_deref().is_some_and(|c| !c.trim().is_empty()),
                            },
                        )
                    })
                })
                .collect(),
        }
    }
}

impl PaneInfo {
    pub fn deployment_key(&self) -> DeploymentKey {
        DeploymentKey::new(
            &self.repo_root,
            &self.env_name,
            &self.worktree_path,
            self.scope,
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SplitLaunchSpec {
    pub name: String,
    pub kind: PaneKind,
    pub cwd: String,
    /// When `None`, launches the user's interactive `$SHELL`.
    pub command: Option<String>,
    pub size_pct: Option<u8>,
}

/// Private RAM-only teardown hook payload sent to the daemon at launch time (never persisted to disk).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TeardownHookSpec {
    pub task: crate::ResolvedTask,
    #[serde(default)]
    pub sensitive: crate::SensitiveValues,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RouteRegistrationSpec {
    #[serde(default)]
    pub mode: RouteMode,
    pub hostname: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub public_hostname: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    pub url: String,
    pub https: bool,
    pub proxy_port: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy_bind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy_tld: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bind_host: Option<String>,
    #[serde(default)]
    pub is_default_fallback: bool,
    pub port_var: Option<String>,
    pub host_var: Option<String>,
    pub app_port: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allocated_port: Option<u16>,
    pub cert_path: Option<String>,
    pub key_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cookie_domain: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub public_cookie_domain: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartServiceRequest {
    #[serde(default)]
    pub sensitive: crate::SensitiveValues,
    pub deployment_id: String,
    pub repo_root: String,
    pub worktree_slug: String,
    pub worktree_path: String,
    pub env_name: String,
    pub service_id: String,
    pub scope: ServiceScope,
    pub cwd: String,
    pub command: String,
    pub env: BTreeMap<String, String>,
    /// Invoking client's `PATH` forwarded across the persistent daemon boundary (applied before `env`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caller_path: Option<String>,
    /// Additional invoking client env vars (`envPassthrough`, `--env-passthrough`, or `inheritEnv`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub caller_env: BTreeMap<String, String>,
    pub splits: Vec<SplitLaunchSpec>,
    pub route: Option<RouteRegistrationSpec>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub allocated_ports: BTreeMap<String, u16>,
    pub stop_signal: StopSignal,
    pub stop_timeout_ms: u64,
    #[serde(default)]
    pub restart: RestartPolicy,
    #[serde(default)]
    pub max_restarts: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub health: Option<ResolvedHealthCheck>,
    #[serde(default)]
    pub stdio: StdioMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limits: Option<ResolvedServiceLimits>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub before_stop: Vec<TeardownHookSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub after_stop: Vec<TeardownHookSpec>,
    pub cols: u16,
    pub rows: u16,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartServiceResponse {
    pub panes: Vec<PaneInfo>,
    pub runner_pane_id: String,
    pub allocated_port: Option<u16>,
    pub route: Option<RouteInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StopServiceRequest {
    // Let older requests reach the server's protocol mismatch response.
    #[serde(default)]
    pub deployment: DeploymentKey,
    pub service_id: String,
    pub force: bool,
    #[serde(default)]
    pub skip_hooks: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_override_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateSplitRequest {
    #[serde(default)]
    pub sensitive: crate::SensitiveValues,
    pub deployment_id: String,
    pub repo_root: String,
    pub worktree_slug: String,
    pub worktree_path: String,
    pub env_name: String,
    pub service_id: String,
    pub scope: ServiceScope,
    pub name: String,
    pub cwd: String,
    pub command: Option<String>,
    pub env: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caller_path: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub caller_env: BTreeMap<String, String>,
    pub cols: u16,
    pub rows: u16,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaneSnapshot {
    pub pane: PaneInfo,
    /// Raw replay bytes (base64 encoded) sufficient to reconstruct the terminal screen + scrollback.
    pub replay_b64: String,
    pub seq: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnsureProxyRequest {
    pub https: bool,
    pub port: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tld: Option<String>,
    pub cert_path: Option<String>,
    pub key_path: Option<String>,
}

/// Private launch payload; never included in status or stored on disk.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskSubscription {
    pub task: crate::ResolvedTask,
    #[serde(default)]
    pub sensitive: crate::SensitiveValues,
    pub consumers: Vec<String>,
    pub paths: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ignore: Vec<String>,
    #[serde(default = "default_true")]
    pub use_gitignore: bool,
    pub debounce_ms: u64,
    pub notify_only: bool,
    pub interval_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WaitSettledRequest {
    pub key: DeploymentKey,
    pub timeout_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WaitSettledResponse {
    pub run_id: String,
    pub settled: bool,
    pub waited_ms: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stale: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub stale_services: BTreeMap<String, Vec<String>>,
    pub cursor: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskStatus {
    pub scope: ServiceScope,
    pub status: String,
    pub watching: bool,
    pub scheduled: bool,
    pub owners: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure_phase: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<Box<crate::RuntreeError>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CancelStartResponse {
    pub cancelled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<RunRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub acquired_shared: Vec<(DeploymentKey, String)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub launched_services: Vec<(DeploymentKey, String)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "method", content = "params", rename_all = "camelCase")]
pub enum RpcMethod {
    Ping,
    BeginStart {
        run: RunRecord,
    },
    UpdatePendingStart {
        key: DeploymentKey,
        token: u64,
        run: RunRecord,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        acquired_shared: Vec<(DeploymentKey, String)>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        launched_services: Vec<(DeploymentKey, String)>,
    },
    ForgetPendingStart {
        key: DeploymentKey,
        token: u64,
    },
    CancelStart {
        key: DeploymentKey,
    },
    CheckTask {
        run_id: String,
        reconcile: bool,
        subscription: Box<TaskSubscription>,
    },
    RecordRun {
        run: RunRecord,
        subscriptions: Option<Vec<TaskSubscription>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start_token: Option<u64>,
        #[serde(default)]
        is_restart: bool,
    },
    RecordVerify {
        key: DeploymentKey,
        checks: BTreeMap<String, VerifyCheckObservation>,
        configured_count: usize,
        replace_all: bool,
        observed_at: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        valid_ids: Option<Vec<String>>,
    },
    ForgetRun(DeploymentKey),
    CheckLaunch(Box<StartServiceRequest>),
    ListPanes,
    ListRoutes,
    SetDefaultRoute {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        deployment_id: Option<String>,
    },
    WaitSettled(WaitSettledRequest),
    AllocatePorts {
        count: usize,
    },
    EnsureProxy(EnsureProxyRequest),
    StartService(Box<StartServiceRequest>),
    StopService(StopServiceRequest),
    CreateSplit(Box<CreateSplitRequest>),
    ClosePane {
        pane_id: String,
    },
    SendInput {
        pane_id: String,
        data_b64: String,
    },
    ResizePane {
        pane_id: String,
        cols: u16,
        rows: u16,
    },
    RecentLogs {
        pane_id: String,
        lines: usize,
    },
    ReadLogs {
        pane_id: String,
        lines: usize,
        strip_ansi: bool,
    },
    /// Subscribe and take redacted scrollback in one operation. Unlike an
    /// interactive terminal subscription, only complete log lines are sent.
    FollowLogs {
        pane_ids: Vec<String>,
        lines: usize,
    },
    CurrentCursor,
    QueryLogs(Box<LogQueryRequest>),
    SummarizeLogs {
        key: DeploymentKey,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        run_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after_cursor: Option<u64>,
    },
    CreateLogMark {
        key: DeploymentKey,
        run_id: String,
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
        #[serde(default)]
        auto: bool,
    },
    ListLogMarks {
        key: DeploymentKey,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        run_id: Option<String>,
    },
    RecordLifecycleEvent {
        key: DeploymentKey,
        run_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        service: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        generation: Option<u32>,
        event: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        exit_code: Option<i32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
    },
    ArchiveRollback {
        key: DeploymentKey,
        run_id: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        service_panes: Vec<(String, String)>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    StreamEvents(Box<EventStreamRequest>),
    QueryTraffic(Box<TrafficQueryRequest>),
    StreamTraffic(Box<TrafficStreamRequest>),
    SnapshotPane {
        pane_id: String,
    },
    Subscribe {
        /// Empty means subscribe to all panes & deployment events.
        pane_ids: Vec<String>,
        /// When true, lifecycle events (`PaneAdded`, `PaneRemoved`, `PaneStatus`, `RoutesChanged`)
        /// are always delivered even when `pane_ids` restricts `PaneOutput` to specific panes.
        #[serde(default)]
        include_lifecycle: bool,
        /// When true, suppress `PaneOutput` streaming entirely and deliver only status/lifecycle events.
        #[serde(default)]
        status_only: bool,
    },
    AcquireOpLock {
        key: String,
        op: String,
        wait_ms: u64,
    },
    ReleaseOpLock {
        key: String,
    },
    EvalEnvCommand {
        cache_key: String,
        command: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        shell: Option<String>,
        cwd: String,
        #[serde(default)]
        format: EnvCommandFormat,
        ttl_ms: u64,
        timeout_ms: u64,
        #[serde(default)]
        refresh: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        caller_path: Option<String>,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        caller_env: BTreeMap<String, String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hint: Option<String>,
    },
    Shutdown,
}

impl RpcMethod {
    pub fn requires_current_protocol(&self) -> bool {
        !matches!(
            self,
            Self::Ping
                | Self::ListPanes
                | Self::ListRoutes
                | Self::RecentLogs { .. }
                | Self::ReadLogs { .. }
                | Self::SnapshotPane { .. }
                | Self::Subscribe { .. }
                | Self::Shutdown
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RpcRequest {
    pub id: u64,
    #[serde(default)]
    pub protocol_version: u32,
    #[serde(flatten)]
    pub method: RpcMethod,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogExcerpt {
    pub recent_logs: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub logs_truncated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "camelCase")]
pub enum RpcResultData {
    RecentLogs(LogExcerpt),
    Pong(DaemonInfo),
    Panes(Vec<PaneInfo>),
    Routes(Vec<RouteInfo>),
    DefaultRoute {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        deployment_id: Option<String>,
    },
    WaitSettled(WaitSettledResponse),
    AllocatedPorts(Vec<u16>),
    ProxyReady {
        listening: bool,
        https: bool,
        port: u16,
    },
    Started(StartServiceResponse),
    Pane(PaneInfo),
    Logs {
        pane_id: String,
        content: String,
    },
    Snapshot(PaneSnapshot),
    LogSnapshots(Vec<PaneSnapshot>),
    EnvCommandResult {
        vars: BTreeMap<String, String>,
        cached: bool,
        fetched_at: String,
    },
    StartToken {
        token: u64,
    },
    CancelStart(CancelStartResponse),
    Cursor {
        cursor: u64,
    },
    LogQuery(Box<LogQueryResponse>),
    LogSummary(Box<LogSummaryResponse>),
    LogMark(LogMark),
    LogMarks(Vec<LogMark>),
    EventStreamInit {
        run_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        service: Option<String>,
        base_ts: String,
        events: Vec<ObservationEvent>,
        next_cursor: u64,
    },
    TrafficQuery(Box<TrafficQueryResponse>),
    TrafficStreamInit {
        records: Vec<TrafficRecord>,
        next_cursor: u64,
    },
    Ok,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RpcResponse {
    pub id: u64,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<RpcResultData>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<RuntreeError>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event", content = "data", rename_all = "camelCase")]
pub enum RpcPushEvent {
    PaneOutput {
        pane_id: String,
        seq: u64,
        data_b64: String,
    },
    PaneStatus {
        pane_id: String,
        running: bool,
        pid: Option<u32>,
        exit_code: Option<i32>,
    },
    PaneHealth {
        pane_id: String,
        deployment_id: String,
        service_id: String,
        health: ServiceHealthState,
        consecutive_failures: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        last_healthy_at: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        last_health_error: Option<String>,
        #[serde(default)]
        restart_count: u32,
    },
    PaneAdded(Box<PaneInfo>),
    PaneRemoved {
        pane_id: String,
    },
    RoutesChanged,
    StartCancelled {
        key: DeploymentKey,
        token: u64,
    },
    Observation(Box<ObservationEvent>),
    Traffic(Box<TrafficRecord>),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ServerFrame {
    Response(Box<RpcResponse>),
    Event(RpcPushEvent),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_run(configured: usize) -> RunRecord {
        RunRecord {
            id: "rt-demo-main-local".into(),
            key: DeploymentKey::new("/repo", "app=local", "/repo", ServiceScope::Run),
            worktree_slug: "main".into(),
            selections: BTreeMap::from([("app".into(), "local".into())]),
            scopes: BTreeMap::from([("app".into(), ServiceScope::Run)]),
            dependencies: BTreeMap::new(),
            origins: BTreeMap::new(),
            preset: None,
            tasks: BTreeMap::new(),
            stale_services: BTreeMap::new(),
            startup_readiness: BTreeMap::new(),
            verify_observations: BTreeMap::new(),
            verify_configured_count: configured,
            verify_observed_at: None,
            verify_stale_reason: None,
            starting: false,
            cursor: None,
            on_demand_logs: BTreeMap::new(),
        }
    }

    #[test]
    fn last_verify_summary_tracks_skipped_partial_failed_passed_and_stale() {
        let none_run = sample_run(0);
        assert!(none_run.last_verify_summary().is_none());

        let mut run = sample_run(2);
        assert!(run.last_verify_summary().is_none());

        run.verify_observed_at = Some("2026-12-19T00:00:00Z".into());
        let skipped = run.last_verify_summary().unwrap();
        assert_eq!(skipped.status, "skipped");
        assert_eq!(skipped.configured, 2);
        assert_eq!(skipped.passed, 0);
        assert_eq!(skipped.failed, 0);
        assert!(!skipped.stale);

        run.verify_observations.insert(
            "app.a".into(),
            VerifyCheckObservation {
                ok: true,
                observed_at: "2026-12-19T00:00:00Z".into(),
            },
        );
        let partial = run.last_verify_summary().unwrap();
        assert_eq!(partial.status, "partial");
        assert_eq!(partial.passed, 1);
        assert_eq!(partial.failed, 0);
        assert_eq!(partial.configured, 2);

        run.verify_observations.insert(
            "app.b".into(),
            VerifyCheckObservation {
                ok: false,
                observed_at: "2026-12-19T00:00:01Z".into(),
            },
        );
        let failed = run.last_verify_summary().unwrap();
        assert_eq!(failed.status, "failed");
        assert_eq!(failed.passed, 1);
        assert_eq!(failed.failed, 1);
        assert_eq!(failed.failed_checks, vec!["app.b".to_string()]);

        run.verify_observations.insert(
            "app.b".into(),
            VerifyCheckObservation {
                ok: true,
                observed_at: "2026-12-19T00:00:02Z".into(),
            },
        );
        let passed = run.last_verify_summary().unwrap();
        assert_eq!(passed.status, "passed");
        assert_eq!(passed.passed, 2);
        assert_eq!(passed.failed, 0);
        assert!(passed.failed_checks.is_empty());

        run.verify_stale_reason = Some("service-restarted".into());
        let stale = run.last_verify_summary().unwrap();
        assert!(stale.stale);
        assert_eq!(stale.stale_reason.as_deref(), Some("service-restarted"));
    }
}
