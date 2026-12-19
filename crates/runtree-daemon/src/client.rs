use std::fs;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::net::UnixStream;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};

use runtree_core::paths::{
    daemon_meta_path, daemon_socket_path, ensure_secure_dir, runtree_home_dir,
};
use runtree_protocol::{
    CreateSplitRequest, DaemonInfo, EnsureProxyRequest, ExitCode, PaneInfo, PaneSnapshot,
    RouteInfo, RpcMethod, RpcPushEvent, RpcRequest, RpcResultData, RuntreeError, RuntreeResult,
    ServerFrame, StartServiceRequest, StartServiceResponse, StopServiceRequest,
};

use crate::server::DaemonMetaFile;

static NEXT_REQ_ID: AtomicU64 = AtomicU64::new(1);

pub struct DaemonClient {
    protocol_checked: bool,
    reader: Lines<BufReader<OwnedReadHalf>>,
    writer: OwnedWriteHalf,
}

pub enum DaemonConnectProbe {
    Connected(DaemonClient),
    NotRunning,
    PermissionDenied(String),
}

impl DaemonClient {
    /// Probes daemon connectivity while distinguishing `PermissionDenied` (sandboxed shells)
    /// from an absent/idle daemon socket.
    pub async fn try_connect_probe() -> RuntreeResult<DaemonConnectProbe> {
        let sock_path = daemon_socket_path()?;
        match fs::metadata(&sock_path) {
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                return Ok(DaemonConnectProbe::PermissionDenied(e.to_string()));
            }
            Err(_) => return Ok(DaemonConnectProbe::NotRunning),
        }
        match UnixStream::connect(&sock_path).await {
            Ok(stream) => {
                let (r, w) = stream.into_split();
                Ok(DaemonConnectProbe::Connected(Self {
                    protocol_checked: false,
                    reader: BufReader::new(r).lines(),
                    writer: w,
                }))
            }
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                Ok(DaemonConnectProbe::PermissionDenied(e.to_string()))
            }
            Err(_) => Ok(DaemonConnectProbe::NotRunning),
        }
    }

    /// Connects to an already running daemon socket without auto-spawning.
    pub async fn try_connect() -> RuntreeResult<Option<Self>> {
        match Self::try_connect_probe().await? {
            DaemonConnectProbe::Connected(c) => Ok(Some(c)),
            DaemonConnectProbe::NotRunning | DaemonConnectProbe::PermissionDenied(_) => Ok(None),
        }
    }

    /// Connects to the daemon, lazily spawning `runtree __daemon` detached if not yet running.
    pub async fn connect_or_spawn() -> RuntreeResult<Self> {
        let home = runtree_home_dir()?;
        match Self::try_connect_probe().await? {
            DaemonConnectProbe::Connected(client) => return Ok(client),
            DaemonConnectProbe::PermissionDenied(msg) => {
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
            DaemonConnectProbe::NotRunning => {}
        }

        // Clean stale socket / dead PID metadata
        ensure_secure_dir(&home)?;
        let sock_path = daemon_socket_path()?;
        let meta_path = daemon_meta_path()?;
        if let Ok(raw) = fs::read_to_string(&meta_path) {
            if let Ok(meta) = serde_json::from_str::<DaemonMetaFile>(&raw) {
                let pid_alive =
                    nix::sys::signal::kill(nix::unistd::Pid::from_raw(meta.pid as i32), None)
                        .is_ok();
                if !pid_alive {
                    let _ = fs::remove_file(&sock_path);
                    let _ = fs::remove_file(&meta_path);
                }
            }
        } else if sock_path.exists() {
            let _ = fs::remove_file(&sock_path);
        }

        let spawned_pid = spawn_detached_daemon(&sock_path)?;

        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while tokio::time::Instant::now() < deadline {
            match Self::try_connect_probe().await? {
                DaemonConnectProbe::Connected(mut client) => {
                    if client.ping().await.is_ok() {
                        return Ok(client);
                    }
                }
                DaemonConnectProbe::PermissionDenied(msg) => {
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
                DaemonConnectProbe::NotRunning => {}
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
    if pid > 1 && pid != std::process::id() {
        let _ = nix::sys::signal::kill(
            nix::unistd::Pid::from_raw(pid as i32),
            nix::sys::signal::Signal::SIGTERM,
        );
    }
}

fn spawn_detached_daemon(sock_path: &PathBuf) -> RuntreeResult<u32> {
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
        "RUNTREE_HOME",
        "RUNTREE_DAEMON_IDLE_TIMEOUT_SECS",
        "RUNTREE_DAEMON_WATCHDOG_MS",
        "RUNTREE_DAEMON_RECONCILE_MS",
    ] {
        if let Some(value) = std::env::var_os(key) {
            cmd.env(key, value);
        }
    }
    cmd.arg("__daemon")
        .env("RUNTREE_DAEMON_SOCKET", sock_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    // Detach into its own session so closing the terminal/CLI never kills the background daemon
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
