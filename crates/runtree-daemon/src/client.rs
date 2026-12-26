use std::fs;
use std::os::unix::net::SocketAddr;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::net::UnixStream;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};

use runtree_core::paths::{
    daemon_lock_path, daemon_meta_path, daemon_socket_path, ensure_secure_dir, runtree_home_dir,
};
use runtree_protocol::{
    CancelStartResponse, CreateSplitRequest, DaemonInfo, DeploymentKey, EnsureProxyRequest,
    EventStreamRequest, ExitCode, LogMark, LogQueryRequest, LogQueryResponse, LogSummaryResponse,
    ObservationEvent, PaneInfo, PaneSnapshot, RouteInfo, RpcMethod, RpcPushEvent, RpcRequest,
    RpcResultData, RunRecord, RuntreeError, RuntreeResult, ServerFrame, StartServiceRequest,
    StartServiceResponse, StopServiceRequest, TrafficQueryRequest, TrafficQueryResponse,
    TrafficRecord, TrafficStreamRequest, WaitSettledRequest, WaitSettledResponse,
};

use crate::server::DaemonMetaFile;

static NEXT_REQ_ID: AtomicU64 = AtomicU64::new(1);

pub struct StreamEventsInit {
    pub run_id: String,
    pub service: Option<String>,
    pub base_ts: String,
    pub events: Vec<ObservationEvent>,
    pub next_cursor: u64,
}

pub struct DaemonClient {
    protocol_checked: bool,
    reader: Lines<BufReader<OwnedReadHalf>>,
    writer: OwnedWriteHalf,
}

pub enum DaemonConnectProbe {
    Connected(DaemonClient),
    NotRunning,
    PermissionDenied(String),
    Unreachable(String),
}

fn pid_is_alive(pid: u32) -> bool {
    let Ok(raw) = i32::try_from(pid) else {
        return false;
    };
    if raw <= 0 {
        return false;
    }
    match nix::sys::signal::kill(nix::unistd::Pid::from_raw(raw), None) {
        Ok(()) => true,
        Err(nix::errno::Errno::EPERM) => true,
        Err(_) => false,
    }
}

pub fn daemon_unreachable_error(
    sock_path: &Path,
    home: &Path,
    reason: &str,
    permission_denied: bool,
) -> RuntreeError {
    let hint = if permission_denied {
        format!(
            "Cannot access daemon socket at {} (sandboxed environment or permissions?). Run unsandboxed, set `RUNTREE_HOME=/tmp/runtree`, or pass `--state-dir /tmp/runtree`.",
            sock_path.display()
        )
    } else {
        "Verify `RUNTREE_DAEMON_SOCKET` fits the OS Unix socket path limit, unset it to allow automatic short-socket fallback, use a shorter `--state-dir` / `RUNTREE_HOME`, or reset the daemon with `runtree daemon stop`.".to_string()
    };
    let mut err = RuntreeError::new(
        "DAEMON_UNREACHABLE",
        format!(
            "Cannot reach runtree daemon at {}: {reason}",
            sock_path.display()
        ),
        ExitCode::GeneralError,
    )
    .with_detail("socketPath", serde_json::json!(sock_path.to_string_lossy()))
    .with_detail("stateDir", serde_json::json!(home.to_string_lossy()))
    .with_hint(hint);
    if permission_denied {
        err = err.with_detail("sandboxRestricted", serde_json::json!(true));
    }
    err
}

enum LockLiveness {
    /// Lockfile exists and we acquired an exclusive non-blocking lock (no live daemon holds it).
    Unlocked,
    /// Lockfile exists and another live process currently holds the exclusive lock.
    HeldByLiveDaemon,
    /// Lockfile does not exist; fall back to `daemon.json` PID liveness.
    Absent,
    /// Permission denied opening the lockfile.
    PermissionDenied(String),
    /// Unexpected error inspecting the lockfile.
    Unknown,
}

enum InternalConnectProbe {
    Connected(DaemonClient),
    NotRunning,
    PermissionDenied(String),
    RefusedWhileLocked(String),
    Unreachable(String),
}

impl InternalConnectProbe {
    fn into_public(self) -> DaemonConnectProbe {
        match self {
            Self::Connected(c) => DaemonConnectProbe::Connected(c),
            Self::NotRunning => DaemonConnectProbe::NotRunning,
            Self::PermissionDenied(msg) => DaemonConnectProbe::PermissionDenied(msg),
            Self::RefusedWhileLocked(msg) | Self::Unreachable(msg) => {
                DaemonConnectProbe::Unreachable(msg)
            }
        }
    }
}

fn probe_lock_liveness(lock_path: &Path) -> LockLiveness {
    let file = match fs::OpenOptions::new().read(true).open(lock_path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return LockLiveness::Absent,
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            return LockLiveness::PermissionDenied(e.to_string());
        }
        Err(_) => return LockLiveness::Unknown,
    };
    match nix::fcntl::Flock::lock(file, nix::fcntl::FlockArg::LockExclusiveNonblock) {
        Ok(guard) => {
            drop(guard);
            LockLiveness::Unlocked
        }
        Err((_, nix::errno::Errno::EWOULDBLOCK)) => LockLiveness::HeldByLiveDaemon,
        Err(_) => LockLiveness::Unknown,
    }
}

fn classify_connection_refused(
    lock_path: &Path,
    meta_path: &Path,
    connect_err: &str,
) -> InternalConnectProbe {
    match probe_lock_liveness(lock_path) {
        LockLiveness::Unlocked => {
            // Kernel releases flock on process exit and never carries it across VM
            // snapshot restore, so an unlocked lockfile guarantees no live daemon owns
            // this state directory even if `daemon.json`'s PID was recycled.
            return InternalConnectProbe::NotRunning;
        }
        LockLiveness::HeldByLiveDaemon => {
            let pid_note = fs::read_to_string(meta_path)
                .ok()
                .and_then(|raw| serde_json::from_str::<DaemonMetaFile>(&raw).ok())
                .map(|meta| format!("daemon PID {}", meta.pid))
                .unwrap_or_else(|| "live daemon holding daemon.lock".to_string());
            return InternalConnectProbe::RefusedWhileLocked(format!(
                "{pid_note} refused connection: {connect_err}"
            ));
        }
        LockLiveness::PermissionDenied(msg) => {
            return InternalConnectProbe::PermissionDenied(msg);
        }
        LockLiveness::Absent | LockLiveness::Unknown => {}
    }
    match fs::read_to_string(meta_path) {
        Ok(raw) => match serde_json::from_str::<DaemonMetaFile>(&raw) {
            Ok(meta) => {
                if pid_is_alive(meta.pid) {
                    InternalConnectProbe::Unreachable(format!(
                        "daemon PID {} refused connection: {connect_err}",
                        meta.pid
                    ))
                } else {
                    InternalConnectProbe::NotRunning
                }
            }
            Err(parse_err) => InternalConnectProbe::Unreachable(format!(
                "connection refused and daemon metadata is unreadable ({parse_err}): {connect_err}"
            )),
        },
        Err(meta_err) if meta_err.kind() == std::io::ErrorKind::NotFound => {
            InternalConnectProbe::NotRunning
        }
        Err(meta_err) if meta_err.kind() == std::io::ErrorKind::PermissionDenied => {
            InternalConnectProbe::PermissionDenied(meta_err.to_string())
        }
        Err(meta_err) => InternalConnectProbe::Unreachable(format!(
            "connection refused and cannot read daemon metadata ({meta_err}): {connect_err}"
        )),
    }
}

impl DaemonClient {
    /// Probes daemon connectivity while distinguishing genuine `NotRunning` (socket absent,
    /// unlocked `daemon.lock` after crash/snapshot restore, or stale socket whose `daemon.json`
    /// PID is dead) from `PermissionDenied` and `Unreachable` (overlong Unix socket path,
    /// live-daemon `ConnectionRefused`, or other I/O errors).
    pub async fn try_connect_probe() -> RuntreeResult<DaemonConnectProbe> {
        let sock_path = daemon_socket_path()?;
        let meta_path = daemon_meta_path()?;
        let lock_path = daemon_lock_path()?;
        Ok(Self::try_connect_probe_with_lock(&sock_path, &meta_path, &lock_path).await)
    }

    #[cfg(test)]
    pub(crate) async fn try_connect_probe_at(
        sock_path: &Path,
        meta_path: &Path,
    ) -> DaemonConnectProbe {
        let lock_path = sock_path.with_extension("lock");
        Self::try_connect_probe_with_lock(sock_path, meta_path, &lock_path).await
    }

    pub(crate) async fn try_connect_probe_with_lock(
        sock_path: &Path,
        meta_path: &Path,
        lock_path: &Path,
    ) -> DaemonConnectProbe {
        Self::try_connect_probe_inner(sock_path, meta_path, lock_path)
            .await
            .into_public()
    }

    async fn try_connect_probe_inner(
        sock_path: &Path,
        meta_path: &Path,
        lock_path: &Path,
    ) -> InternalConnectProbe {
        if let Err(e) = SocketAddr::from_pathname(sock_path) {
            return InternalConnectProbe::Unreachable(format!(
                "Unix socket path exceeds OS limit ({} bytes): {e}",
                sock_path.as_os_str().len()
            ));
        }
        match fs::metadata(sock_path) {
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return InternalConnectProbe::NotRunning;
            }
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                return InternalConnectProbe::PermissionDenied(e.to_string());
            }
            Err(e) => {
                return InternalConnectProbe::Unreachable(format!("cannot stat socket: {e}"));
            }
        }
        match UnixStream::connect(sock_path).await {
            Ok(stream) => {
                let (r, w) = stream.into_split();
                InternalConnectProbe::Connected(Self {
                    protocol_checked: false,
                    reader: BufReader::new(r).lines(),
                    writer: w,
                })
            }
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                InternalConnectProbe::PermissionDenied(e.to_string())
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => InternalConnectProbe::NotRunning,
            Err(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => {
                let lock_path_owned = lock_path.to_path_buf();
                let meta_path_owned = meta_path.to_path_buf();
                let err_str = e.to_string();
                tokio::task::spawn_blocking(move || {
                    classify_connection_refused(&lock_path_owned, &meta_path_owned, &err_str)
                })
                .await
                .unwrap_or_else(|_| InternalConnectProbe::Unreachable(e.to_string()))
            }
            Err(e) => InternalConnectProbe::Unreachable(e.to_string()),
        }
    }

    /// Connects to an already running daemon socket without auto-spawning.
    /// Returns `Ok(None)` only when the daemon is genuinely not running; unreachable
    /// or permission-denied sockets return `DAEMON_UNREACHABLE`.
    pub async fn try_connect() -> RuntreeResult<Option<Self>> {
        let home = runtree_home_dir()?;
        let sock_path = daemon_socket_path()?;
        match Self::try_connect_probe().await? {
            DaemonConnectProbe::Connected(c) => Ok(Some(c)),
            DaemonConnectProbe::NotRunning => Ok(None),
            DaemonConnectProbe::PermissionDenied(msg) => {
                Err(daemon_unreachable_error(&sock_path, &home, &msg, true))
            }
            DaemonConnectProbe::Unreachable(msg) => {
                Err(daemon_unreachable_error(&sock_path, &home, &msg, false))
            }
        }
    }

    /// Connects to the daemon, lazily spawning `runtree __daemon` detached if not yet running.
    pub async fn connect_or_spawn() -> RuntreeResult<Self> {
        let home = runtree_home_dir()?;
        let sock_path = daemon_socket_path()?;
        let meta_path = daemon_meta_path()?;
        let lock_path = daemon_lock_path()?;
        match Self::try_connect_probe_inner(&sock_path, &meta_path, &lock_path).await {
            InternalConnectProbe::Connected(client) => return Ok(client),
            InternalConnectProbe::PermissionDenied(msg) => {
                return Err(RuntreeError::new(
                    "SANDBOX_PERMISSION_DENIED",
                    format!(
                        "Cannot access runtree daemon socket under {}: {msg}",
                        home.display()
                    ),
                    ExitCode::GeneralError,
                )
                .with_detail("sandboxRestricted", serde_json::json!(true))
                .with_detail("stateDir", serde_json::json!(home.to_string_lossy()))
                .with_hint(format!(
                    "Cannot access/write {} (sandboxed environment?). Run unsandboxed, set RUNTREE_HOME=/tmp/runtree, or pass --state-dir /tmp/runtree.",
                    home.display()
                )));
            }
            InternalConnectProbe::RefusedWhileLocked(msg)
            | InternalConnectProbe::Unreachable(msg) => {
                return Err(daemon_unreachable_error(&sock_path, &home, &msg, false));
            }
            InternalConnectProbe::NotRunning => {}
        }

        // Ensure state dir exists and let the spawned daemon clean up any stale socket
        // while holding exclusive `daemon.lock` (avoids unlinking a racing daemon's live socket).
        ensure_secure_dir(&home)?;

        let spawned_pid = spawn_detached_daemon(&home)?;

        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while tokio::time::Instant::now() < deadline {
            match Self::try_connect_probe_inner(&sock_path, &meta_path, &lock_path).await {
                InternalConnectProbe::Connected(mut client) => {
                    if client.ping().await.is_ok() {
                        return Ok(client);
                    }
                }
                InternalConnectProbe::PermissionDenied(msg) => {
                    terminate_spawned_daemon(spawned_pid);
                    return Err(RuntreeError::new(
                        "SANDBOX_PERMISSION_DENIED",
                        format!(
                            "Permission denied connecting to {}: {msg}",
                            sock_path.display()
                        ),
                        ExitCode::GeneralError,
                    )
                    .with_detail("sandboxRestricted", serde_json::json!(true))
                    .with_detail("stateDir", serde_json::json!(home.to_string_lossy()))
                    .with_hint(format!(
                        "Cannot access {} (sandboxed environment?). Run unsandboxed, set RUNTREE_HOME=/tmp/runtree, or pass --state-dir /tmp/runtree.",
                        home.display()
                    )));
                }
                InternalConnectProbe::Unreachable(msg) => {
                    terminate_spawned_daemon(spawned_pid);
                    return Err(daemon_unreachable_error(&sock_path, &home, &msg, false));
                }
                // Newly spawned daemon holds `daemon.lock` while unlinking a stale socket and
                // binding the listener; wait for it to finish initializing instead of killing it.
                InternalConnectProbe::RefusedWhileLocked(_) | InternalConnectProbe::NotRunning => {}
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }

        terminate_spawned_daemon(spawned_pid);
        Err(RuntreeError::new(
            "DAEMON_START_TIMEOUT",
            format!(
                "Timed out waiting for runtree daemon on {}",
                sock_path.display()
            ),
            ExitCode::GeneralError,
        )
        .with_hint(format!(
            "If running inside a restricted sandbox, Unix socket or PTY creation may be blocked. Run unsandboxed or verify `--state-dir {}` is writable.",
            home.display()
        )))
    }

    pub async fn ensure_compatible(&mut self) -> RuntreeResult<()> {
        if !self.protocol_checked {
            let pong = self.send(RpcMethod::Ping).await?;
            if !matches!(pong, RpcResultData::Pong(info) if info.protocol_version == runtree_protocol::PROTOCOL_VERSION)
            {
                return Err(RuntreeError::new("DAEMON_PROTOCOL_MISMATCH",
                    "Running daemon uses an incompatible lifecycle protocol", ExitCode::Conflict)
                    .with_hint("Run `runtree daemon stop` before switching versions, or use a separate --state-dir."));
            }
            self.protocol_checked = true;
        }
        Ok(())
    }

    pub async fn call(&mut self, method: RpcMethod) -> RuntreeResult<RpcResultData> {
        if method.requires_current_protocol() {
            self.ensure_compatible().await?;
        }
        self.send(method).await
    }

    async fn send(&mut self, method: RpcMethod) -> RuntreeResult<RpcResultData> {
        let id = NEXT_REQ_ID.fetch_add(1, Ordering::Relaxed);
        let req = RpcRequest {
            id,
            method,
            protocol_version: runtree_protocol::PROTOCOL_VERSION,
        };
        let mut line = serde_json::to_string(&req).map_err(|e| {
            RuntreeError::new("RPC_ENCODE_ERROR", e.to_string(), ExitCode::GeneralError)
        })?;
        line.push('\n');
        self.writer.write_all(line.as_bytes()).await.map_err(|e| {
            RuntreeError::new(
                "DAEMON_IO_ERROR",
                format!("Failed sending RPC request to daemon: {e}"),
                ExitCode::GeneralError,
            )
        })?;
        self.writer.flush().await.map_err(|e| {
            RuntreeError::new(
                "DAEMON_IO_ERROR",
                format!("Failed flushing RPC request to daemon: {e}"),
                ExitCode::GeneralError,
            )
        })?;

        loop {
            let Some(resp_line) = self.reader.next_line().await.map_err(|e| {
                RuntreeError::new(
                    "DAEMON_IO_ERROR",
                    format!("Daemon closed connection unexpectedly: {e}"),
                    ExitCode::GeneralError,
                )
            })?
            else {
                return Err(RuntreeError::new(
                    "DAEMON_EOF",
                    "Daemon closed connection before replying",
                    ExitCode::GeneralError,
                ));
            };
            let frame: ServerFrame = serde_json::from_str(&resp_line).map_err(|e| {
                RuntreeError::new(
                    "RPC_DECODE_ERROR",
                    format!("Invalid daemon response frame: {e}"),
                    ExitCode::GeneralError,
                )
            })?;
            match frame {
                ServerFrame::Response(resp) if resp.id == id => {
                    if resp.ok {
                        return Ok(resp.result.unwrap_or(RpcResultData::Ok));
                    }
                    return Err(resp.error.unwrap_or_else(|| {
                        RuntreeError::new(
                            "DAEMON_ERROR",
                            "Unknown daemon error",
                            ExitCode::GeneralError,
                        )
                    }));
                }
                ServerFrame::Event(_) | ServerFrame::Response(_) => continue,
            }
        }
    }

    /// Reads the next live push event after calling `subscribe(...)`.
    pub async fn next_event(&mut self) -> RuntreeResult<Option<RpcPushEvent>> {
        loop {
            let line = self.reader.next_line().await.map_err(|e| {
                RuntreeError::new(
                    "DAEMON_IO_ERROR",
                    format!("Event stream read error: {e}"),
                    ExitCode::GeneralError,
                )
            })?;
            let Some(line) = line else {
                return Ok(None);
            };
            if line.trim().is_empty() {
                continue;
            }
            if let Ok(ServerFrame::Event(ev)) = serde_json::from_str::<ServerFrame>(&line) {
                return Ok(Some(ev));
            }
        }
    }

    pub async fn ping(&mut self) -> RuntreeResult<DaemonInfo> {
        match self.call(RpcMethod::Ping).await? {
            RpcResultData::Pong(info) => Ok(info),
            _ => Err(RuntreeError::new(
                "RPC_UNEXPECTED",
                "Unexpected ping reply",
                ExitCode::GeneralError,
            )),
        }
    }

    pub async fn begin_start(&mut self, run: RunRecord) -> RuntreeResult<u64> {
        match self.call(RpcMethod::BeginStart { run }).await? {
            RpcResultData::StartToken { token } => Ok(token),
            _ => Err(RuntreeError::new(
                "RPC_UNEXPECTED",
                "Unexpected beginStart reply",
                ExitCode::GeneralError,
            )),
        }
    }

    pub async fn update_pending_start(
        &mut self,
        key: DeploymentKey,
        token: u64,
        run: RunRecord,
        acquired_shared: Vec<(DeploymentKey, String)>,
        launched_services: Vec<(DeploymentKey, String)>,
    ) -> RuntreeResult<()> {
        let _ = self
            .call(RpcMethod::UpdatePendingStart {
                key,
                token,
                run,
                acquired_shared,
                launched_services,
            })
            .await?;
        Ok(())
    }

    pub async fn forget_pending_start(
        &mut self,
        key: DeploymentKey,
        token: u64,
    ) -> RuntreeResult<()> {
        let _ = self
            .call(RpcMethod::ForgetPendingStart { key, token })
            .await?;
        Ok(())
    }

    pub async fn cancel_start(&mut self, key: DeploymentKey) -> RuntreeResult<CancelStartResponse> {
        match self.call(RpcMethod::CancelStart { key }).await? {
            RpcResultData::CancelStart(resp) => Ok(resp),
            _ => Err(RuntreeError::new(
                "RPC_UNEXPECTED",
                "Unexpected cancelStart reply",
                ExitCode::GeneralError,
            )),
        }
    }

    pub async fn list_panes(&mut self) -> RuntreeResult<Vec<PaneInfo>> {
        match self.call(RpcMethod::ListPanes).await? {
            RpcResultData::Panes(panes) => Ok(panes),
            _ => Err(RuntreeError::new(
                "RPC_UNEXPECTED",
                "Unexpected listPanes reply",
                ExitCode::GeneralError,
            )),
        }
    }

    pub async fn list_routes(&mut self) -> RuntreeResult<Vec<RouteInfo>> {
        match self.call(RpcMethod::ListRoutes).await? {
            RpcResultData::Routes(routes) => Ok(routes),
            _ => Err(RuntreeError::new(
                "RPC_UNEXPECTED",
                "Unexpected listRoutes reply",
                ExitCode::GeneralError,
            )),
        }
    }

    pub async fn allocate_ports(&mut self, count: usize) -> RuntreeResult<Vec<u16>> {
        match self.call(RpcMethod::AllocatePorts { count }).await? {
            RpcResultData::AllocatedPorts(ports) => Ok(ports),
            _ => Err(RuntreeError::new(
                "RPC_UNEXPECTED",
                "Unexpected allocatePorts reply",
                ExitCode::GeneralError,
            )),
        }
    }

    pub async fn ensure_proxy(
        &mut self,
        req: EnsureProxyRequest,
    ) -> RuntreeResult<(bool, bool, u16)> {
        match self.call(RpcMethod::EnsureProxy(req)).await? {
            RpcResultData::ProxyReady {
                listening,
                https,
                port,
            } => Ok((listening, https, port)),
            _ => Err(RuntreeError::new(
                "RPC_UNEXPECTED",
                "Unexpected ensureProxy reply",
                ExitCode::GeneralError,
            )),
        }
    }

    pub async fn start_service(
        &mut self,
        req: StartServiceRequest,
    ) -> RuntreeResult<StartServiceResponse> {
        match self.call(RpcMethod::StartService(Box::new(req))).await? {
            RpcResultData::Started(res) => Ok(res),
            _ => Err(RuntreeError::new(
                "RPC_UNEXPECTED",
                "Unexpected startService reply",
                ExitCode::GeneralError,
            )),
        }
    }

    pub async fn stop_service(&mut self, req: StopServiceRequest) -> RuntreeResult<()> {
        let _ = self.call(RpcMethod::StopService(req)).await?;
        Ok(())
    }

    pub async fn create_split(&mut self, req: CreateSplitRequest) -> RuntreeResult<PaneInfo> {
        match self.call(RpcMethod::CreateSplit(Box::new(req))).await? {
            RpcResultData::Pane(pane) => Ok(pane),
            _ => Err(RuntreeError::new(
                "RPC_UNEXPECTED",
                "Unexpected createSplit reply",
                ExitCode::GeneralError,
            )),
        }
    }

    pub async fn close_pane(&mut self, pane_id: &str) -> RuntreeResult<()> {
        let _ = self
            .call(RpcMethod::ClosePane {
                pane_id: pane_id.to_string(),
            })
            .await?;
        Ok(())
    }

    pub async fn send_input(&mut self, pane_id: &str, data_b64: &str) -> RuntreeResult<()> {
        let _ = self
            .call(RpcMethod::SendInput {
                pane_id: pane_id.to_string(),
                data_b64: data_b64.to_string(),
            })
            .await?;
        Ok(())
    }

    pub async fn resize_pane(&mut self, pane_id: &str, cols: u16, rows: u16) -> RuntreeResult<()> {
        let _ = self
            .call(RpcMethod::ResizePane {
                pane_id: pane_id.to_string(),
                cols,
                rows,
            })
            .await?;
        Ok(())
    }

    pub async fn recent_logs(
        &mut self,
        pane_id: &str,
        lines: usize,
    ) -> Option<runtree_protocol::LogExcerpt> {
        match self
            .call(RpcMethod::RecentLogs {
                pane_id: pane_id.into(),
                lines,
            })
            .await
        {
            Ok(RpcResultData::RecentLogs(excerpt)) => Some(excerpt),
            _ => None,
        }
    }

    pub async fn read_logs(
        &mut self,
        pane_id: &str,
        lines: usize,
        strip_ansi: bool,
    ) -> RuntreeResult<String> {
        match self
            .call(RpcMethod::ReadLogs {
                pane_id: pane_id.to_string(),
                lines,
                strip_ansi,
            })
            .await?
        {
            RpcResultData::Logs { content, .. } => Ok(content),
            _ => Err(RuntreeError::new(
                "RPC_UNEXPECTED",
                "Unexpected readLogs reply",
                ExitCode::GeneralError,
            )),
        }
    }

    pub async fn follow_logs(
        &mut self,
        pane_ids: Vec<String>,
        lines: usize,
    ) -> RuntreeResult<Vec<PaneSnapshot>> {
        match self.call(RpcMethod::FollowLogs { pane_ids, lines }).await? {
            RpcResultData::LogSnapshots(snapshots) => Ok(snapshots),
            _ => Err(RuntreeError::new(
                "RPC_UNEXPECTED",
                "Unexpected followLogs reply",
                ExitCode::GeneralError,
            )),
        }
    }

    pub async fn current_cursor(&mut self) -> RuntreeResult<u64> {
        match self.call(RpcMethod::CurrentCursor).await? {
            RpcResultData::Cursor { cursor } => Ok(cursor),
            _ => Err(RuntreeError::new(
                "RPC_UNEXPECTED",
                "Unexpected currentCursor reply",
                ExitCode::GeneralError,
            )),
        }
    }

    pub async fn query_logs(&mut self, req: LogQueryRequest) -> RuntreeResult<LogQueryResponse> {
        match self.call(RpcMethod::QueryLogs(Box::new(req))).await? {
            RpcResultData::LogQuery(resp) => Ok(*resp),
            _ => Err(RuntreeError::new(
                "RPC_UNEXPECTED",
                "Unexpected queryLogs reply",
                ExitCode::GeneralError,
            )),
        }
    }

    pub async fn summarize_logs(
        &mut self,
        key: DeploymentKey,
        run_id: Option<String>,
        after_cursor: Option<u64>,
    ) -> RuntreeResult<LogSummaryResponse> {
        match self
            .call(RpcMethod::SummarizeLogs {
                key,
                run_id,
                after_cursor,
            })
            .await?
        {
            RpcResultData::LogSummary(summary) => Ok(*summary),
            _ => Err(RuntreeError::new(
                "RPC_UNEXPECTED",
                "Unexpected summarizeLogs reply",
                ExitCode::GeneralError,
            )),
        }
    }

    pub async fn create_log_mark(
        &mut self,
        key: DeploymentKey,
        run_id: String,
        name: String,
        note: Option<String>,
        auto: bool,
    ) -> RuntreeResult<LogMark> {
        match self
            .call(RpcMethod::CreateLogMark {
                key,
                run_id,
                name,
                note,
                auto,
            })
            .await?
        {
            RpcResultData::LogMark(mark) => Ok(mark),
            _ => Err(RuntreeError::new(
                "RPC_UNEXPECTED",
                "Unexpected createLogMark reply",
                ExitCode::GeneralError,
            )),
        }
    }

    pub async fn list_log_marks(
        &mut self,
        key: DeploymentKey,
        run_id: Option<String>,
    ) -> RuntreeResult<Vec<LogMark>> {
        match self.call(RpcMethod::ListLogMarks { key, run_id }).await? {
            RpcResultData::LogMarks(marks) => Ok(marks),
            _ => Err(RuntreeError::new(
                "RPC_UNEXPECTED",
                "Unexpected listLogMarks reply",
                ExitCode::GeneralError,
            )),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn record_lifecycle_event(
        &mut self,
        key: DeploymentKey,
        run_id: String,
        service: Option<String>,
        generation: Option<u32>,
        event: String,
        exit_code: Option<i32>,
        detail: Option<String>,
    ) -> RuntreeResult<u64> {
        match self
            .call(RpcMethod::RecordLifecycleEvent {
                key,
                run_id,
                service,
                generation,
                event,
                exit_code,
                detail,
            })
            .await?
        {
            RpcResultData::Cursor { cursor } => Ok(cursor),
            _ => Err(RuntreeError::new(
                "RPC_UNEXPECTED",
                "Unexpected recordLifecycleEvent reply",
                ExitCode::GeneralError,
            )),
        }
    }

    pub async fn archive_rollback(
        &mut self,
        key: DeploymentKey,
        run_id: String,
        service_panes: Vec<(String, String)>,
        reason: Option<String>,
    ) -> RuntreeResult<()> {
        let _ = self
            .call(RpcMethod::ArchiveRollback {
                key,
                run_id,
                service_panes,
                reason,
            })
            .await?;
        Ok(())
    }

    pub async fn stream_events(
        &mut self,
        req: EventStreamRequest,
    ) -> RuntreeResult<StreamEventsInit> {
        match self.call(RpcMethod::StreamEvents(Box::new(req))).await? {
            RpcResultData::EventStreamInit {
                run_id,
                service,
                base_ts,
                events,
                next_cursor,
            } => Ok(StreamEventsInit {
                run_id,
                service,
                base_ts,
                events,
                next_cursor,
            }),
            _ => Err(RuntreeError::new(
                "RPC_UNEXPECTED",
                "Unexpected streamEvents reply",
                ExitCode::GeneralError,
            )),
        }
    }

    pub async fn query_traffic(
        &mut self,
        req: TrafficQueryRequest,
    ) -> RuntreeResult<TrafficQueryResponse> {
        match self.call(RpcMethod::QueryTraffic(Box::new(req))).await? {
            RpcResultData::TrafficQuery(resp) => Ok(*resp),
            _ => Err(RuntreeError::new(
                "RPC_UNEXPECTED",
                "Unexpected queryTraffic reply",
                ExitCode::GeneralError,
            )),
        }
    }

    pub async fn stream_traffic(
        &mut self,
        req: TrafficStreamRequest,
    ) -> RuntreeResult<(Vec<TrafficRecord>, u64)> {
        match self.call(RpcMethod::StreamTraffic(Box::new(req))).await? {
            RpcResultData::TrafficStreamInit {
                records,
                next_cursor,
            } => Ok((records, next_cursor)),
            _ => Err(RuntreeError::new(
                "RPC_UNEXPECTED",
                "Unexpected streamTraffic reply",
                ExitCode::GeneralError,
            )),
        }
    }

    pub async fn snapshot_pane(&mut self, pane_id: &str) -> RuntreeResult<PaneSnapshot> {
        match self
            .call(RpcMethod::SnapshotPane {
                pane_id: pane_id.to_string(),
            })
            .await?
        {
            RpcResultData::Snapshot(snap) => Ok(snap),
            _ => Err(RuntreeError::new(
                "RPC_UNEXPECTED",
                "Unexpected snapshotPane reply",
                ExitCode::GeneralError,
            )),
        }
    }

    pub async fn subscribe(&mut self, pane_ids: Vec<String>) -> RuntreeResult<()> {
        self.subscribe_with_options(pane_ids, false, false).await
    }

    pub async fn subscribe_with_options(
        &mut self,
        pane_ids: Vec<String>,
        include_lifecycle: bool,
        status_only: bool,
    ) -> RuntreeResult<()> {
        let _ = self
            .call(RpcMethod::Subscribe {
                pane_ids,
                include_lifecycle,
                status_only,
            })
            .await?;
        Ok(())
    }

    pub async fn subscribe_status_only(&mut self, pane_ids: Vec<String>) -> RuntreeResult<()> {
        self.subscribe_with_options(pane_ids, false, true).await
    }

    pub async fn acquire_op_lock(
        &mut self,
        key: &str,
        op: &str,
        wait_ms: u64,
    ) -> RuntreeResult<()> {
        let _ = self
            .call(RpcMethod::AcquireOpLock {
                key: key.to_string(),
                op: op.to_string(),
                wait_ms,
            })
            .await?;
        Ok(())
    }

    pub async fn release_op_lock(&mut self, key: &str) -> RuntreeResult<()> {
        let _ = self
            .call(RpcMethod::ReleaseOpLock {
                key: key.to_string(),
            })
            .await?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn eval_env_command(
        &mut self,
        cache_key: String,
        command: String,
        shell: Option<String>,
        cwd: String,
        format: runtree_protocol::EnvCommandFormat,
        ttl_ms: u64,
        timeout_ms: u64,
        refresh: bool,
        caller_path: Option<String>,
        caller_env: std::collections::BTreeMap<String, String>,
        hint: Option<String>,
    ) -> RuntreeResult<(std::collections::BTreeMap<String, String>, bool, String)> {
        match self
            .call(RpcMethod::EvalEnvCommand {
                cache_key,
                command,
                shell,
                cwd,
                format,
                ttl_ms,
                timeout_ms,
                refresh,
                caller_path,
                caller_env,
                hint,
            })
            .await?
        {
            RpcResultData::EnvCommandResult {
                vars,
                cached,
                fetched_at,
            } => Ok((vars, cached, fetched_at)),
            _ => Err(RuntreeError::new(
                "RPC_UNEXPECTED",
                "Unexpected evalEnvCommand reply",
                ExitCode::GeneralError,
            )),
        }
    }

    pub async fn set_default_route(
        &mut self,
        deployment_id: Option<String>,
    ) -> RuntreeResult<Option<String>> {
        match self
            .call(RpcMethod::SetDefaultRoute { deployment_id })
            .await?
        {
            RpcResultData::DefaultRoute { deployment_id } => Ok(deployment_id),
            _ => Err(RuntreeError::new(
                "RPC_UNEXPECTED",
                "Unexpected setDefaultRoute reply",
                ExitCode::GeneralError,
            )),
        }
    }

    pub async fn wait_settled(
        &mut self,
        req: WaitSettledRequest,
    ) -> RuntreeResult<WaitSettledResponse> {
        match self.call(RpcMethod::WaitSettled(req)).await? {
            RpcResultData::WaitSettled(resp) => Ok(resp),
            _ => Err(RuntreeError::new(
                "RPC_UNEXPECTED",
                "Unexpected waitSettled reply",
                ExitCode::GeneralError,
            )),
        }
    }

    pub async fn shutdown(&mut self) -> RuntreeResult<()> {
        let _ = self.call(RpcMethod::Shutdown).await?;
        // Wait briefly for the daemon to finish tearing down panes/proxy and close our socket cleanly.
        let _ = tokio::time::timeout(Duration::from_secs(5), async {
            while let Ok(Some(_)) = self.reader.next_line().await {}
        })
        .await;
        Ok(())
    }
}

fn terminate_spawned_daemon(pid: u32) {
    if let Ok(raw) = i32::try_from(pid)
        && raw > 1
        && pid != std::process::id()
    {
        let _ = nix::sys::signal::kill(
            nix::unistd::Pid::from_raw(raw),
            nix::sys::signal::Signal::SIGTERM,
        );
    }
}

fn spawn_detached_daemon(home: &Path) -> RuntreeResult<u32> {
    let exe = std::env::current_exe().map_err(|e| {
        RuntreeError::new(
            "EXE_NOT_FOUND",
            format!("Failed locating current runtree binary: {e}"),
            ExitCode::GeneralError,
        )
    })?;

    let mut cmd = Command::new(exe);
    cmd.env_clear();
    for key in [
        "HOME",
        "PATH",
        "SHELL",
        "TMPDIR",
        "LANG",
        "SSL_CERT_FILE",
        "XDG_RUNTIME_DIR",
        "WSL_DISTRO_NAME",
        "WSL_INTEROP",
        "RUNTREE_HOME",
        "RUNTREE_DAEMON_IDLE_TIMEOUT_SECS",
        "RUNTREE_DAEMON_WATCHDOG_MS",
        "RUNTREE_DAEMON_RECONCILE_MS",
        "RUNTREE_DAEMON_TELEMETRY_MS",
    ] {
        if let Some(value) = std::env::var_os(key) {
            cmd.env(key, value);
        }
    }
    // Preserve explicit RUNTREE_DAEMON_SOCKET only when the caller explicitly set it;
    // otherwise pass RUNTREE_HOME so the daemon derives the same state directory,
    // lockfile, metadata, and (when needed) short fallback socket path.
    if let Ok(explicit_sock) = std::env::var("RUNTREE_DAEMON_SOCKET")
        && !explicit_sock.trim().is_empty()
    {
        cmd.env("RUNTREE_DAEMON_SOCKET", explicit_sock);
    } else {
        cmd.env("RUNTREE_HOME", home);
    }
    cmd.arg("__daemon")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    // Detach into its own session so closing the terminal/CLI never kills the background daemon.
    // SAFETY: `pre_exec` runs between `fork` and `exec` and invokes only the async-signal-safe
    // `setsid(2)` syscall with no heap allocations or lock acquisitions.
    unsafe {
        cmd.pre_exec(|| {
            let _ = nix::unistd::setsid();
            Ok(())
        });
    }

    let mut child = cmd.spawn().map_err(|e| {
        RuntreeError::new(
            "DAEMON_SPAWN_FAILED",
            format!("Failed spawning background runtree daemon: {e}"),
            ExitCode::GeneralError,
        )
    })?;
    let pid = child.id();
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(pid)
}
