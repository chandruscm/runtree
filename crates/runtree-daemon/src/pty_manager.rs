use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use nix::sys::signal::{Signal, kill, killpg};
use nix::unistd::{Pid, getpgid, getpgrp};
use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};
use tokio::sync::broadcast;

use runtree_core::command::{LaunchCommand, build_launch_command, resolve_executable_path};
use runtree_core::process_probe::SystemProcessSnapshot;
use runtree_core::resolver::apply_route_environment;
use runtree_core::runtime::default_interactive_shell;
use runtree_protocol::{
    AnsiStreamRedactor, CreateSplitRequest, ExitCode, HealthAction, PaneInfo, PaneKind,
    PaneSnapshot, RestartPolicy, RouteInfo, RouteMode, RpcPushEvent, RunRecord, RuntreeError,
    RuntreeResult, ServiceHealthState, ServiceOrigin, ServiceState, StartServiceRequest,
    StartServiceResponse, StopServiceRequest, StopSignal,
};

use crate::observation::{
    LineFramingProcessor, LiveEvent, ObservationStore, PaneEventRing, PaneObservationSnapshot,
    StoredEvent,
};
use crate::proxy::ProxyManager;

const MAX_REPLAY_BYTES: usize = 512 * 1024;
const MAX_SHELL_REPLAY_BYTES: usize = 128 * 1024;
const READ_BUF_BYTES: usize = 16 * 1024;

type PtyWriter = Arc<Mutex<Box<dyn Write + Send>>>;

struct ManagedPane {
    sensitive: runtree_protocol::SensitiveValues,
    // Private to the daemon; never serialize a digest of credentials into status or state.
    launch: Option<LaunchFingerprint>,
    info: PaneInfo,
    master: Option<Box<dyn MasterPty + Send>>,
    writer: Option<PtyWriter>,
    replay_ring: VecDeque<u8>,
    max_replay_bytes: usize,
    seq: u64,
    observation: Arc<ObservationStore>,
    framing: LineFramingProcessor,
    event_ring: PaneEventRing,
    stop_signal: StopSignal,
    stop_timeout_ms: u64,
    stop_requested: Arc<AtomicBool>,
    health_restart_requested: Arc<AtomicBool>,
    restarting: bool,
    health_task: Option<tokio::task::JoinHandle<()>>,
    before_stop: Vec<runtree_protocol::TeardownHookSpec>,
    after_stop: Vec<runtree_protocol::TeardownHookSpec>,
    limits: Option<runtree_protocol::ResolvedServiceLimits>,
    max_restarts: u32,
    memory_limit_notified: bool,
}

pub(crate) struct MemoryLimitBreach {
    pub action: runtree_protocol::LimitAction,
    pub pid: u32,
    pub stop_signal: StopSignal,
    pub stop_timeout_ms: u64,
}

/// Checks whether the current OS/sandbox allows allocating a pseudo-terminal (`openpty`).
/// Must be called from a blocking context (e.g., `tokio::task::spawn_blocking`).
pub fn probe_pty_available() -> bool {
    open_pty_pair(24, 80).is_ok()
}

type LaunchFingerprint = BTreeMap<&'static str, u64>;

/// Normalizes a `PATH` string for launch-compatibility fingerprinting: removes empty
/// entries, strips redundant trailing slashes, and deduplicates repeated entries while
/// preserving first-seen search order (matching POSIX `PATH` lookup semantics).
pub(crate) fn normalize_path_for_fingerprint(path: &str) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for raw in path.split(':') {
        if raw.is_empty() {
            continue;
        }
        let norm = if raw == "/" {
            "/"
        } else {
            raw.trim_end_matches('/')
        };
        if norm.is_empty() {
            continue;
        }
        if seen.insert(norm.to_string()) {
            out.push(norm.to_string());
        }
    }
    out
}

/// Filters normalized `PATH` entries down to directories that exist on disk
/// (resolving relative entries against `cwd`) since non-existent directories
/// cannot influence POSIX executable lookup.
fn existing_path_entries(path: &str, cwd: &Path) -> Vec<String> {
    normalize_path_for_fingerprint(path)
        .into_iter()
        .filter(|entry| {
            let p = Path::new(entry);
            if p.is_absolute() {
                p.is_dir()
            } else {
                cwd.join(p).is_dir()
            }
        })
        .collect()
}

#[derive(serde::Serialize)]
enum CallerPathFingerprint {
    Overridden,
    DirectBinary(Option<String>),
    PathDirs(Option<Vec<String>>),
}

fn launch_fingerprint(req: &StartServiceRequest) -> LaunchFingerprint {
    use std::hash::{Hash, Hasher};
    fn digest(data: impl serde::Serialize) -> u64 {
        let mut hasher = std::hash::DefaultHasher::new();
        serde_json::to_vec(&data)
            .expect("serializable launch field")
            .hash(&mut hasher);
        hasher.finish()
    }
    let effective_caller_path = if req.env.contains_key("PATH") {
        CallerPathFingerprint::Overridden
    } else {
        match build_launch_command(&req.command) {
            LaunchCommand::Direct(argv) if argv.first().is_some_and(|bin| !bin.contains('/')) => {
                let resolved = resolve_executable_path(
                    &argv[0],
                    Path::new(&req.cwd),
                    req.caller_path.as_deref(),
                )
                .map(|p| p.to_string_lossy().into_owned());
                CallerPathFingerprint::DirectBinary(resolved)
            }
            _ => CallerPathFingerprint::PathDirs(
                req.caller_path
                    .as_deref()
                    .map(|p| existing_path_entries(p, Path::new(&req.cwd))),
            ),
        }
    };
    let fingerprint_caller_env: BTreeMap<&str, &str> = req
        .caller_env
        .iter()
        .filter(|(k, _)| k.as_str() != "NO_COLOR")
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    fn digest_hooks(hooks: &[runtree_protocol::TeardownHookSpec]) -> u64 {
        let items: Vec<_> = hooks
            .iter()
            .map(|h| {
                (
                    &h.task.id,
                    &h.task.command,
                    &h.task.file,
                    &h.task.cwd,
                    &h.task.shell,
                    h.task.timeout_ms,
                    &h.task.env,
                )
            })
            .collect();
        digest(items)
    }
    // Keep only hashes on the live pane. Expose categories, never values.
    BTreeMap::from([
        ("cwd", digest(&req.cwd)),
        ("command", digest(&req.command)),
        ("splits", digest(&req.splits)),
        ("route", digest(&req.route)),
        ("ports", digest(&req.allocated_ports)),
        ("env", digest(&req.env)),
        ("callerEnv", digest(&fingerprint_caller_env)),
        ("callerPath", digest(&effective_caller_path)),
        ("stop", digest((req.stop_signal, req.stop_timeout_ms))),
        ("restart", digest((req.restart, req.max_restarts))),
        ("health", digest(&req.health)),
        ("limits", digest(&req.limits)),
        ("stdio", digest(req.stdio)),
        ("beforeStop", digest_hooks(&req.before_stop)),
        ("afterStop", digest_hooks(&req.after_stop)),
    ])
}

enum ManagedChild {
    Pty(Box<dyn portable_pty::Child + Send + Sync>),
    Pipe(std::process::Child),
}

impl ManagedChild {
    fn wait_exit_code(&mut self) -> Option<i32> {
        match self {
            Self::Pty(child) => child.wait().ok().map(|st| st.exit_code() as i32),
            Self::Pipe(child) => {
                use std::os::unix::process::ExitStatusExt as _;
                child.wait().ok().map(|st| {
                    st.code()
                        .or_else(|| st.signal().map(|s| 128 + s))
                        .unwrap_or(1)
                })
            }
        }
    }
}

struct SpawnedProcess {
    master: Option<Box<dyn MasterPty + Send>>,
    writer: Box<dyn Write + Send>,
    reader: Box<dyn Read + Send>,
    child: ManagedChild,
    pid: Option<u32>,
    transport: runtree_protocol::PaneTransport,
}

const OPENPTY_ENXIO_BACKOFF_MS: [u64; 5] = [5, 10, 20, 40, 80];

fn error_matches_os_code(err: &(dyn std::error::Error + 'static), codes: &[i32]) -> bool {
    let mut current: Option<&(dyn std::error::Error + 'static)> = Some(err);
    while let Some(cause) = current {
        if let Some(code) = cause
            .downcast_ref::<std::io::Error>()
            .and_then(std::io::Error::raw_os_error)
            && codes.contains(&code)
        {
            return true;
        }
        current = cause.source();
    }
    // portable-pty formats `io::Error::last_os_error()` with `{:?}` into an error string
    // (`failed to openpty: Os { code: 6, ... }`) rather than preserving the io::Error source.
    let msg = err.to_string();
    codes
        .iter()
        .any(|code| msg.contains(&format!("Os {{ code: {code},")))
}

fn is_openpty_enxio(err: &(dyn std::error::Error + 'static)) -> bool {
    error_matches_os_code(err, &[nix::errno::Errno::ENXIO as i32])
}

fn is_pty_unavailable_err(err: &(dyn std::error::Error + 'static)) -> bool {
    use nix::errno::Errno;
    error_matches_os_code(
        err,
        &[
            Errno::EPERM as i32,
            Errno::EACCES as i32,
            Errno::ENOENT as i32,
            Errno::ENOSYS as i32,
            Errno::ENOSPC as i32,
            Errno::EROFS as i32,
            Errno::ENODEV as i32,
            Errno::ENXIO as i32,
        ],
    )
}

fn has_non_empty_no_color(
    caller_env: &BTreeMap<String, String>,
    env: &BTreeMap<String, String>,
) -> bool {
    env.get("NO_COLOR")
        .or_else(|| caller_env.get("NO_COLOR"))
        .is_some_and(|v| !v.is_empty())
}

/// Detects host sleep or VM pause/resume by comparing wall-clock elapsed time against
/// monotonic elapsed time (which pauses across suspend/hibernation and matches wall time
/// during normal long-running health probes).
fn is_health_clock_jump(
    wall_elapsed: Duration,
    mono_elapsed: Duration,
    interval: Duration,
) -> bool {
    wall_elapsed.saturating_sub(mono_elapsed)
        > interval.saturating_mul(3).max(Duration::from_secs(60))
}

fn retry_openpty<T, E>(
    mut open: impl FnMut() -> Result<T, E>,
    is_retryable: impl Fn(&E) -> bool,
    mut sleep: impl FnMut(Duration),
) -> Result<T, E> {
    for delay_ms in OPENPTY_ENXIO_BACKOFF_MS {
        match open() {
            Ok(pair) => return Ok(pair),
            Err(err) if is_retryable(&err) => sleep(Duration::from_millis(delay_ms)),
            Err(err) => return Err(err),
        }
    }
    open()
}

struct OpenPtyFailure {
    message: String,
    unavailable: bool,
}

fn open_pty_pair(rows: u16, cols: u16) -> Result<portable_pty::PtyPair, OpenPtyFailure> {
    let pty_system = native_pty_system();
    // macOS XNU's tty_ptmx.c can transiently return ENXIO during concurrent
    // open/close across 16-slot vector boundaries; retry ENXIO with short backoff.
    retry_openpty(
        || {
            pty_system.openpty(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
        },
        |e| is_openpty_enxio(e.as_ref()),
        std::thread::sleep,
    )
    .map_err(|e| OpenPtyFailure {
        unavailable: is_pty_unavailable_err(e.as_ref()),
        message: e.to_string(),
    })
}

#[allow(clippy::too_many_arguments)]
fn spawn_child_on_pty_pair(
    pair: portable_pty::PtyPair,
    launch: &LaunchCommand,
    cwd: &str,
    caller_path: Option<&str>,
    caller_env: &BTreeMap<String, String>,
    env: &BTreeMap<String, String>,
    display_cmd: &str,
) -> RuntreeResult<SpawnedProcess> {
    let mut cmd = match launch {
        LaunchCommand::Direct(argv) => {
            // portable-pty can search PATH for `scripts/example`. Match exec
            // and doctor: a slash makes this a path relative to the pane cwd.
            let program = std::path::Path::new(&argv[0]);
            let mut cb = if program.is_relative() && argv[0].contains('/') {
                CommandBuilder::new(std::path::Path::new(cwd).join(program))
            } else {
                CommandBuilder::new(program)
            };
            if argv.len() > 1 {
                cb.args(&argv[1..]);
            }
            cb
        }
        LaunchCommand::Shell(script) => {
            let mut cb = CommandBuilder::new(runtree_core::command::SERVICE_SHELL);
            cb.args(["-c", script]);
            cb
        }
    };

    cmd.env_clear();
    cmd.env("PATH", "/usr/bin:/bin");
    cmd.cwd(cwd);
    cmd.env("TERM", "xterm-256color");
    cmd.env("COLORTERM", "truecolor");
    if !has_non_empty_no_color(caller_env, env) {
        cmd.env("FORCE_COLOR", "1");
    }
    // Apply invoking client's passthrough env & PATH first so explicit config/.env overrides always win.
    for (k, v) in caller_env {
        cmd.env(k, v);
    }
    if let Some(p) = caller_path {
        cmd.env("PATH", p);
    }
    for (k, v) in env {
        cmd.env(k, v);
    }

    let child = pair.slave.spawn_command(cmd).map_err(|e| {
        RuntreeError::new(
            "PTY_SPAWN_FAILED",
            format!("Failed spawning `{display_cmd}` in {cwd}: {e}"),
            ExitCode::GeneralError,
        )
        .with_hint(
            "Check that the executable exists on PATH (or run `runtree doctor --services`) and verify the working directory and command syntax.",
        )
    })?;
    drop(pair.slave);

    let child_pid = child.process_id();
    let reader = pair.master.try_clone_reader().map_err(|e| {
        RuntreeError::new(
            "PTY_READER_FAILED",
            format!("Failed cloning PTY reader: {e}"),
            ExitCode::GeneralError,
        )
    })?;
    let writer = pair.master.take_writer().map_err(|e| {
        RuntreeError::new(
            "PTY_WRITER_FAILED",
            format!("Failed taking PTY writer: {e}"),
            ExitCode::GeneralError,
        )
    })?;

    Ok(SpawnedProcess {
        master: Some(pair.master),
        writer,
        reader,
        child: ManagedChild::Pty(child),
        pid: child_pid,
        transport: runtree_protocol::PaneTransport::Pty,
    })
}

#[allow(clippy::too_many_arguments)]
fn spawn_child_pipe(
    launch: &LaunchCommand,
    cwd: &str,
    caller_path: Option<&str>,
    caller_env: &BTreeMap<String, String>,
    env: &BTreeMap<String, String>,
    display_cmd: &str,
) -> RuntreeResult<SpawnedProcess> {
    use std::os::unix::process::CommandExt as _;
    use std::process::{Command, Stdio};

    let (pipe_reader, pipe_writer) = std::io::pipe().map_err(|e| {
        RuntreeError::new(
            "PIPE_OPEN_FAILED",
            format!("Failed creating stdio pipe for `{display_cmd}`: {e}"),
            ExitCode::GeneralError,
        )
    })?;
    let stderr_writer = pipe_writer.try_clone().map_err(|e| {
        RuntreeError::new(
            "PIPE_OPEN_FAILED",
            format!("Failed cloning stdio pipe for `{display_cmd}`: {e}"),
            ExitCode::GeneralError,
        )
    })?;

    let mut cmd = match launch {
        LaunchCommand::Direct(argv) => {
            let program = std::path::Path::new(&argv[0]);
            let mut cb = if program.is_relative() && argv[0].contains('/') {
                Command::new(std::path::Path::new(cwd).join(program))
            } else {
                Command::new(program)
            };
            if argv.len() > 1 {
                cb.args(&argv[1..]);
            }
            cb
        }
        LaunchCommand::Shell(script) => {
            let mut cb = Command::new(runtree_core::command::SERVICE_SHELL);
            cb.args(["-c", script]);
            cb
        }
    };

    cmd.env_clear();
    cmd.env("PATH", "/usr/bin:/bin");
    cmd.current_dir(cwd);
    for (k, v) in caller_env {
        cmd.env(k, v);
    }
    if let Some(p) = caller_path {
        cmd.env("PATH", p);
    }
    for (k, v) in env {
        cmd.env(k, v);
    }
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::from(pipe_writer))
        .stderr(Stdio::from(stderr_writer))
        .process_group(0);

    let mut child = cmd.spawn().map_err(|e| {
        RuntreeError::new(
            "PTY_SPAWN_FAILED",
            format!("Failed spawning `{display_cmd}` in {cwd}: {e}"),
            ExitCode::GeneralError,
        )
        .with_hint(
            "Check that the executable exists on PATH (or run `runtree doctor --services`) and verify the working directory and command syntax.",
        )
    })?;
    let child_pid = Some(child.id());
    let stdin_writer: Box<dyn Write + Send> = match child.stdin.take() {
        Some(stdin) => Box::new(stdin),
        None => Box::new(std::io::sink()),
    };

    Ok(SpawnedProcess {
        master: None,
        writer: stdin_writer,
        reader: Box::new(pipe_reader),
        child: ManagedChild::Pipe(child),
        pid: child_pid,
        transport: runtree_protocol::PaneTransport::Pipe,
    })
}

#[allow(clippy::too_many_arguments)]
fn spawn_child_with_stdio(
    stdio: runtree_protocol::StdioMode,
    launch: &LaunchCommand,
    cwd: &str,
    caller_path: Option<&str>,
    caller_env: &BTreeMap<String, String>,
    env: &BTreeMap<String, String>,
    cols: u16,
    rows: u16,
    service_id: &str,
    name: &str,
    display_cmd: &str,
) -> RuntreeResult<SpawnedProcess> {
    match stdio {
        runtree_protocol::StdioMode::Pipe => {
            spawn_child_pipe(launch, cwd, caller_path, caller_env, env, display_cmd)
        }
        runtree_protocol::StdioMode::Pty => {
            let pair = open_pty_pair(rows, cols).map_err(|e| {
                RuntreeError::new(
                    "PTY_OPEN_FAILED",
                    format!("Failed opening OS PTY for {service_id}/{name}: {}", e.message),
                    ExitCode::GeneralError,
                )
                .with_hint(
                    "Set `stdio: pipe` on this environment or export `RUNTREE_STDIO=pipe` when running without `/dev/pts`.",
                )
            })?;
            spawn_child_on_pty_pair(pair, launch, cwd, caller_path, caller_env, env, display_cmd)
        }
        runtree_protocol::StdioMode::Auto => match open_pty_pair(rows, cols) {
            Ok(pair) => {
                spawn_child_on_pty_pair(pair, launch, cwd, caller_path, caller_env, env, display_cmd)
            }
            Err(err) if err.unavailable => {
                spawn_child_pipe(launch, cwd, caller_path, caller_env, env, display_cmd)
            }
            Err(err) => Err(RuntreeError::new(
                "PTY_OPEN_FAILED",
                format!(
                    "Failed opening OS PTY for {service_id}/{name}: {}",
                    err.message
                ),
                ExitCode::GeneralError,
            )
            .with_hint(
                "Set `stdio: pipe` on this environment or export `RUNTREE_STDIO=pipe` when running without `/dev/pts`.",
            )),
        },
    }
}

fn normalize_pipe_crlf(chunk: &[u8], prev_was_cr: &mut bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(chunk.len() + 16);
    for &b in chunk {
        if b == b'\n' && !*prev_was_cr {
            out.push(b'\r');
        }
        out.push(b);
        *prev_was_cr = b == b'\r';
    }
    out
}

fn spawn_reader_thread(
    mut reader: Box<dyn Read + Send>,
    reader_pane: Arc<Mutex<ManagedPane>>,
    reader_tx: broadcast::Sender<RpcPushEvent>,
    reader_pane_id: String,
    normalize_crlf: bool,
) -> mpsc::Receiver<()> {
    let (done, drained) = mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = [0u8; READ_BUF_BYTES];
        let mut prev_was_cr = false;
        loop {
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    let normalized;
                    let chunk: &[u8] = if normalize_crlf {
                        normalized = normalize_pipe_crlf(&buf[..n], &mut prev_was_cr);
                        &normalized
                    } else {
                        &buf[..n]
                    };
                    let seq = if let Ok(mut g) = reader_pane.lock() {
                        g.push_output(chunk)
                    } else {
                        break;
                    };
                    // Skip base64 encoding & broadcast allocation when no clients are subscribed
                    if reader_tx.receiver_count() > 0 {
                        let _ = reader_tx.send(RpcPushEvent::PaneOutput {
                            pane_id: reader_pane_id.clone(),
                            seq,
                            data_b64: B64.encode(chunk),
                        });
                    }
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
        let _ = done.send(());
    });
    drained
}

impl ManagedPane {
    fn push_output(&mut self, bytes: &[u8]) -> u64 {
        let cap = self.max_replay_bytes;
        if bytes.len() >= cap {
            self.replay_ring.clear();
            self.replay_ring.extend(&bytes[bytes.len() - cap..]);
        } else {
            let total = self.replay_ring.len() + bytes.len();
            if total > cap {
                self.replay_ring.drain(..(total - cap));
            }
            self.replay_ring.extend(bytes);
        }
        self.seq = self.seq.saturating_add(1);
        let clock = self.observation.clock();
        let entries = self.framing.push(bytes, &clock);
        let has_subs = self.observation.has_live_subscribers();
        for entry in entries {
            if has_subs {
                self.observation.publish_live(LiveEvent {
                    key: Some(self.info.deployment_key()),
                    pane_id: Some(self.info.pane_id.clone()),
                    service_id: Some(self.info.service_id.clone()),
                    event: StoredEvent::Log(entry.clone()),
                });
            }
            self.event_ring.push(entry);
        }
        self.seq
    }

    fn finish_framing(&mut self) {
        let clock = self.observation.clock();
        let entries = self.framing.finish(&clock);
        let has_subs = self.observation.has_live_subscribers();
        for entry in entries {
            if has_subs {
                self.observation.publish_live(LiveEvent {
                    key: Some(self.info.deployment_key()),
                    pane_id: Some(self.info.pane_id.clone()),
                    service_id: Some(self.info.service_id.clone()),
                    event: StoredEvent::Log(entry.clone()),
                });
            }
            self.event_ring.push(entry);
        }
    }

    fn bump_generation(&mut self) -> u32 {
        let new_gen = self.event_ring.bump_generation();
        self.framing.set_generation(new_gen);
        new_gen
    }

    fn observation_snapshot(&self) -> PaneObservationSnapshot {
        let state = if self.info.running {
            ServiceState::Running
        } else {
            ServiceState::Stopped
        };
        let summary = self.event_ring.summary(
            self.info.service_id.clone(),
            state,
            self.info.exit_code,
            self.info.health,
        );
        PaneObservationSnapshot {
            service_id: self.info.service_id.clone(),
            pane_name: self.info.name.clone(),
            state,
            exit_code: self.info.exit_code,
            health: self.info.health,
            generation: self.event_ring.generation(),
            min_seq: self.event_ring.min_seq(),
            last_evicted_seq: self.event_ring.last_evicted_seq(),
            evicted_lines: self.event_ring.evicted_lines(),
            entries: self.event_ring.entries().iter().cloned().collect(),
            summary,
        }
    }

    fn replay_bytes(&self) -> Vec<u8> {
        let (a, b) = self.replay_ring.as_slices();
        let mut buf = Vec::with_capacity(a.len() + b.len());
        buf.extend_from_slice(a);
        buf.extend_from_slice(b);
        buf
    }

    fn snapshot(&self) -> PaneSnapshot {
        let buf = self.replay_bytes();
        PaneSnapshot {
            pane: self.info.clone(),
            replay_b64: B64.encode(&buf),
            seq: self.seq,
        }
    }

    /// Reads the trailing `lines` from this pane.
    /// When `strip_ansi` is true, reads settled, already-redacted logical lines from
    /// `PaneEventRing` (no 80/100-column `vt100` line wrapping!).
    /// When `strip_ansi` is false, streams `replay_ring` through `AnsiStreamRedactor`
    /// to preserve SGR color escapes while redacting split secrets and OSC 8 hyperlinks.
    fn read_logs(&self, max_lines: usize, strip_ansi: bool) -> String {
        if strip_ansi {
            let mut collected = self.event_ring.tail_plain_lines(max_lines);
            if let Some(pending) = self.framing.peek_pending_line() {
                collected.push(pending);
                if collected.len() > max_lines {
                    let drop = collected.len() - max_lines;
                    collected.drain(..drop);
                }
            }
            collected.join("\n")
        } else {
            let raw = self.replay_bytes();
            let mut start_byte = if self.replay_ring.len() >= self.max_replay_bytes {
                // Skip past the first truncated line after ring wrap so a secret split
                // across the wrap boundary cannot leak its trailing half.
                match raw.iter().position(|&b| b == b'\n') {
                    Some(nl) => nl + 1,
                    None => raw.len(),
                }
            } else {
                0
            };
            if start_byte < raw.len() {
                start_byte += raw[start_byte..]
                    .iter()
                    .position(|&b| (b & 0xC0) != 0x80)
                    .unwrap_or(raw.len() - start_byte);
            }
            let mut redactor = self.sensitive.ansi_stream_redactor();
            let mut rendered = redactor.push(&raw[start_byte..]);
            if !self.info.running {
                rendered.push_str(&redactor.finish());
            } else if let Some(last_nl) = rendered.rfind('\n') {
                // Withhold any unfinished trailing line while the process is still running.
                rendered.truncate(last_nl + 1);
            } else {
                rendered.clear();
            }
            let lines: Vec<&str> = rendered.lines().collect();
            let start = lines.len().saturating_sub(max_lines);
            lines[start..].join("\n")
        }
    }
}

/// Stateful ANSI-preserving streaming redactor for `FollowLogs` (`vte` + `StreamingRedactor`
/// with SGR color replay and OSC 8 hyperlink scrubbing).
pub(crate) struct LogStream {
    redactor: AnsiStreamRedactor,
    sensitive: runtree_protocol::SensitiveValues,
    line_buf: String,
    discarding: bool,
    seq: u64,
}

impl LogStream {
    fn new(sensitive: runtree_protocol::SensitiveValues, discarding: bool, seq: u64) -> Self {
        let redactor = sensitive.ansi_stream_redactor();
        Self {
            redactor,
            sensitive,
            line_buf: String::new(),
            discarding,
            seq,
        }
    }

    fn lines(&mut self, bytes: &[u8], finish: bool) -> String {
        let mut output = String::new();
        let mut slice = bytes;
        if self.discarding {
            if let Some(nl) = slice.iter().position(|&b| b == b'\n') {
                output.push_str("[runtree] incomplete log line omitted\n");
                self.discarding = false;
                slice = &slice[nl + 1..];
            } else {
                if finish {
                    output.push_str("[runtree] incomplete log line omitted\n");
                    self.discarding = false;
                }
                return output;
            }
        }
        if !slice.is_empty() {
            self.line_buf.push_str(&self.redactor.push(slice));
        }
        if finish {
            self.line_buf.push_str(&self.redactor.finish());
            self.redactor = self.sensitive.ansi_stream_redactor();
        }
        if let Some(last_nl) = self.line_buf.rfind('\n') {
            output.push_str(&self.line_buf[..=last_nl]);
            self.line_buf.drain(..=last_nl);
        }
        if self.line_buf.len() > MAX_REPLAY_BYTES {
            self.line_buf.clear();
            self.redactor = self.sensitive.ansi_stream_redactor();
            self.discarding = !finish;
            output.push_str("[runtree] incomplete log line omitted\n");
        }
        if finish && !self.line_buf.is_empty() {
            let rem = std::mem::take(&mut self.line_buf);
            output.push_str(rem.trim_end_matches('\r'));
            output.push('\n');
        }
        output
    }

    pub(crate) fn output(&mut self, event: &RpcPushEvent) -> Option<RpcPushEvent> {
        let (pane_id, content) = match event {
            RpcPushEvent::PaneOutput {
                pane_id,
                seq,
                data_b64,
            } if *seq > self.seq => {
                if *seq != self.seq + 1 {
                    // A lagged subscriber may have lost the start of this line.
                    self.redactor = self.sensitive.ansi_stream_redactor();
                    self.line_buf.clear();
                    self.discarding = true;
                }
                self.seq = *seq;
                (pane_id, self.lines(&B64.decode(data_b64).ok()?, false))
            }
            RpcPushEvent::PaneStatus {
                pane_id,
                running: false,
                ..
            }
            | RpcPushEvent::PaneRemoved { pane_id } => (pane_id, self.lines(&[], true)),
            _ => return None,
        };
        (!content.is_empty()).then(|| RpcPushEvent::PaneOutput {
            pane_id: pane_id.clone(),
            seq: self.seq,
            data_b64: B64.encode(content),
        })
    }
}

#[derive(Debug, Clone)]
pub struct RunnerLifecycleEvent {
    pub deployment: runtree_protocol::DeploymentKey,
    pub service_id: String,
    pub reason: &'static str,
}

pub struct PtyManager {
    proxy_start: tokio::sync::Mutex<()>,
    panes: Arc<Mutex<HashMap<String, Arc<Mutex<ManagedPane>>>>>,
    events_tx: broadcast::Sender<RpcPushEvent>,
    lifecycle_tx: Option<tokio::sync::mpsc::Sender<RunnerLifecycleEvent>>,
    proxy: Arc<ProxyManager>,
    observation: Arc<ObservationStore>,
    next_id: AtomicU64,
}

impl PtyManager {
    pub fn new(proxy: Arc<ProxyManager>, events_tx: broadcast::Sender<RpcPushEvent>) -> Self {
        Self {
            proxy_start: tokio::sync::Mutex::new(()),
            panes: Arc::new(Mutex::new(HashMap::new())),
            events_tx,
            lifecycle_tx: None,
            proxy,
            observation: Arc::new(ObservationStore::new()),
            next_id: AtomicU64::new(1),
        }
    }

    pub fn with_observation(mut self, observation: Arc<ObservationStore>) -> Self {
        self.observation = observation;
        self
    }

    pub fn observation(&self) -> Arc<ObservationStore> {
        Arc::clone(&self.observation)
    }

    pub fn with_lifecycle_tx(
        mut self,
        tx: tokio::sync::mpsc::Sender<RunnerLifecycleEvent>,
    ) -> Self {
        self.lifecycle_tx = Some(tx);
        self
    }

    fn alloc_pane_id(&self, deployment_id: &str, service_id: &str, name: &str) -> String {
        let n = self.next_id.fetch_add(1, Ordering::Relaxed);
        format!("{deployment_id}::{service_id}::{name}#{n}")
    }

    pub fn list_panes(&self) -> Vec<PaneInfo> {
        let map = self.panes.lock().expect("panes map lock");
        let mut out = Vec::with_capacity(map.len());
        for pane in map.values() {
            if let Ok(guard) = pane.lock() {
                out.push(guard.info.clone());
            }
        }
        out.sort_by(|a, b| a.pane_id.cmp(&b.pane_id));
        out
    }

    pub fn pane_count(&self) -> usize {
        self.panes.lock().expect("panes map lock").len()
    }

    pub(crate) fn runner_telemetry_targets(&self) -> Vec<(String, u32)> {
        let map = self.panes.lock().expect("panes map lock");
        let mut out = Vec::new();
        for pane in map.values() {
            if let Ok(g) = pane.lock()
                && g.info.running
                && g.info.kind == PaneKind::Runner
                && let Some(pid) = g.info.pid
            {
                out.push((g.info.pane_id.clone(), pid));
            }
        }
        out
    }

    pub(crate) fn apply_telemetry(
        &self,
        pane_id: &str,
        sampled_pid: u32,
        mut telemetry: runtree_protocol::ProcessTelemetry,
    ) -> Option<MemoryLimitBreach> {
        let pane_arc = {
            let map = self.panes.lock().unwrap_or_else(|e| e.into_inner());
            map.get(pane_id).cloned()
        }?;
        let mut g = pane_arc.lock().ok()?;
        if !g.info.running || g.info.pid != Some(sampled_pid) {
            return None;
        }
        let Some(lim) = g.limits.clone() else {
            g.info.telemetry = Some(telemetry);
            return None;
        };
        let exceeded = telemetry.rss_bytes > lim.max_memory_bytes;
        telemetry.memory_limit_exceeded = exceeded;
        g.info.telemetry = Some(telemetry);

        if !exceeded {
            g.memory_limit_notified = false;
            return None;
        }
        if g.memory_limit_notified || g.stop_requested.load(Ordering::SeqCst) {
            return None;
        }
        g.memory_limit_notified = true;

        let rss_human = runtree_core::process_probe::format_bytes_compact(telemetry.rss_bytes);
        let lim_human = runtree_core::process_probe::format_bytes_compact(lim.max_memory_bytes);
        let action_label = match lim.action {
            runtree_protocol::LimitAction::Warn => "warn",
            runtree_protocol::LimitAction::Restart => "restart",
            runtree_protocol::LimitAction::Stop => "stop",
        };
        let dep_key = g.info.deployment_key();
        let svc_id = g.info.service_id.clone();
        let gen_id = g.event_ring.generation();
        g.observation.record_lifecycle(
            &dep_key,
            Some(svc_id),
            Some(gen_id),
            "memory-limit-exceeded".into(),
            None,
            Some(format!(
                "rss={rss_human} limit={lim_human} action={action_label}"
            )),
        );

        let can_restart = lim.action == runtree_protocol::LimitAction::Restart
            && g.info.running
            && !g.restarting
            && g.info.restart_count < g.max_restarts
            && !g.health_restart_requested.load(Ordering::SeqCst);
        let notice = match lim.action {
            runtree_protocol::LimitAction::Warn => format!(
                "\r\n\x1b[33m[runtree] memory limit exceeded ({rss_human} > {lim_human}); action=warn.\x1b[0m\r\n"
            ),
            runtree_protocol::LimitAction::Restart if can_restart => format!(
                "\r\n\x1b[33m[runtree] memory limit exceeded ({rss_human} > {lim_human}); restarting service...\x1b[0m\r\n"
            ),
            runtree_protocol::LimitAction::Restart => format!(
                "\r\n\x1b[33m[runtree] memory limit exceeded ({rss_human} > {lim_human}); maxRestarts reached, not restarting.\x1b[0m\r\n"
            ),
            runtree_protocol::LimitAction::Stop => format!(
                "\r\n\x1b[31m[runtree] memory limit exceeded ({rss_human} > {lim_human}); stopping service.\x1b[0m\r\n"
            ),
        };
        let seq = g.push_output(notice.as_bytes());
        let _ = self.events_tx.send(RpcPushEvent::PaneOutput {
            pane_id: pane_id.to_string(),
            seq,
            data_b64: B64.encode(notice.as_bytes()),
        });

        match lim.action {
            runtree_protocol::LimitAction::Warn => None,
            runtree_protocol::LimitAction::Restart => {
                if can_restart {
                    g.health_restart_requested.store(true, Ordering::SeqCst);
                    Some(MemoryLimitBreach {
                        action: runtree_protocol::LimitAction::Restart,
                        pid: sampled_pid,
                        stop_signal: g.stop_signal,
                        stop_timeout_ms: g.stop_timeout_ms,
                    })
                } else {
                    None
                }
            }
            runtree_protocol::LimitAction::Stop => {
                g.stop_requested.store(true, Ordering::SeqCst);
                if let Some(h) = g.health_task.take() {
                    h.abort();
                }
                Some(MemoryLimitBreach {
                    action: runtree_protocol::LimitAction::Stop,
                    pid: sampled_pid,
                    stop_signal: g.stop_signal,
                    stop_timeout_ms: g.stop_timeout_ms,
                })
            }
        }
    }

    pub(crate) async fn enforce_memory_limit(&self, breach: MemoryLimitBreach) {
        match breach.action {
            runtree_protocol::LimitAction::Warn => {}
            runtree_protocol::LimitAction::Restart => {
                let pid = breach.pid;
                let _ = tokio::task::spawn_blocking(move || {
                    stop_process_group_graceful_sync(pid, StopSignal::SIGTERM, 500);
                })
                .await;
            }
            runtree_protocol::LimitAction::Stop => {
                let pid = breach.pid;
                let sig = breach.stop_signal;
                let timeout = breach.stop_timeout_ms;
                let _ = tokio::task::spawn_blocking(move || {
                    stop_process_group_graceful_sync(pid, sig, timeout);
                })
                .await;
            }
        }
    }

    /// Checks whether a fixed port (`route.appPort` or `ports.<name>`) is already held by another
    /// active runtree pane or external OS listener, returning an actionable `PORT_IN_USE` (`exit 5`)
    /// conflict error.
    async fn check_fixed_port_available(
        &self,
        service_id: &str,
        fixed_port: u16,
        source: crate::port_allocator::FixedPortSource<'_>,
    ) -> RuntreeResult<()> {
        let panes = self.list_panes();
        let service_id = service_id.to_string();
        let named_port = match source {
            crate::port_allocator::FixedPortSource::NamedPort(name) => Some(name.to_string()),
            crate::port_allocator::FixedPortSource::RouteAppPort => None,
        };
        tokio::task::spawn_blocking(move || {
            let owned_source = match named_port.as_deref() {
                Some(name) => crate::port_allocator::FixedPortSource::NamedPort(name),
                None => crate::port_allocator::FixedPortSource::RouteAppPort,
            };
            crate::port_allocator::check_fixed_port_available_against_panes(
                &panes,
                None,
                &service_id,
                fixed_port,
                owned_source,
            )
        })
        .await
        .map_err(|e| {
            RuntreeError::new(
                "PORT_CHECK_ERROR",
                format!("Port availability check task failed: {e}"),
                ExitCode::GeneralError,
            )
        })?
    }

    /// Serialize standalone preflight requests with launch through registration.
    pub async fn ensure_proxy(
        &self,
        req: &runtree_protocol::EnsureProxyRequest,
    ) -> RuntreeResult<(bool, bool, u16)> {
        let _admission = self.proxy_start.lock().await;
        self.proxy.ensure_listening(req).await
    }

    pub fn check_launch(&self, req: &StartServiceRequest) -> RuntreeResult<()> {
        let key = runtree_protocol::DeploymentKey::new(
            &req.repo_root,
            &req.env_name,
            &req.worktree_path,
            req.scope,
        );
        let expected = launch_fingerprint(req);
        for pane in self.panes.lock().unwrap().values() {
            let pane = pane.lock().unwrap();
            if pane.info.kind == PaneKind::Runner
                && pane.info.running
                && pane.info.deployment_key() == key
                && pane.info.service_id == req.service_id
                && pane.launch.as_ref() != Some(&expected)
            {
                let changed: Vec<_> = expected
                    .iter()
                    .filter(|(k, v)| pane.launch.as_ref().and_then(|p| p.get(**k)) != Some(*v))
                    .map(|(k, _)| *k)
                    .collect();
                let hint = if changed.contains(&"callerPath") {
                    "The caller PATH affects executable resolution. Retry from the original shell with the same PATH or restart the owning run by ID."
                } else {
                    "Inspect `runtree status --active --compact --json` and restart the owning run by ID or select a different environment."
                };
                return Err(RuntreeError::new(
                    "SERVICE_CONFIG_CHANGED",
                    format!(
                        "Running service `{}` has different launch settings: {}",
                        req.service_id,
                        changed.join(", ")
                    ),
                    ExitCode::Conflict,
                )
                .with_detail("service", req.service_id.clone().into())
                .with_detail("changedFields", serde_json::json!(changed))
                .with_hint(hint));
            }
        }
        Ok(())
    }

    /// Starts a service along with all its configured PTY splits (runner + debug shell(s))
    /// and registers its built-in reverse-proxy route (for `mode: proxy`) or direct port tracking (for `mode: direct`).
    pub async fn start_service(
        &self,
        req: StartServiceRequest,
    ) -> RuntreeResult<StartServiceResponse> {
        let deployment = runtree_protocol::DeploymentKey::new(
            &req.repo_root,
            &req.env_name,
            &req.worktree_path,
            req.scope,
        );
        // Hold the admission lock through registration, including all path mounts.
        // A second checkout must never silently take over an existing hostname.
        let _admission =
            if let Some(spec) = req.route.as_ref().filter(|r| r.mode == RouteMode::Proxy) {
                let guard = self.proxy_start.lock().await;
                crate::proxy::check_route_admission_with_public(
                    &self.proxy.list_routes(),
                    &self.list_panes(),
                    &deployment,
                    &req.service_id,
                    &spec.hostname,
                    spec.public_hostname.as_deref(),
                    &spec.paths,
                )?;
                Some(guard)
            } else {
                None
            };
        // Ensure proxy is ready before tearing down existing panes for this service.
        if let Some(ref route_spec) = req.route
            && route_spec.mode == RouteMode::Proxy
        {
            self.proxy
                .ensure_listening(&runtree_protocol::EnsureProxyRequest {
                    https: route_spec.https,
                    port: route_spec.proxy_port,
                    bind: route_spec.proxy_bind.clone(),
                    tld: route_spec.proxy_tld.clone(),
                    cert_path: route_spec.cert_path.clone(),
                    key_path: route_spec.key_path.clone(),
                })
                .await?;
        }

        let existing_ids: Vec<String> = {
            let map = self.panes.lock().expect("panes map lock");
            map.values()
                .filter_map(|p| {
                    let g = p.lock().ok()?;
                    if g.info.deployment_key() == deployment && g.info.service_id == req.service_id
                    {
                        Some(g.info.pane_id.clone())
                    } else {
                        None
                    }
                })
                .collect()
        };
        for pid in existing_ids {
            let _ = self.stop_and_remove_pane(&pid, false).await;
        }

        // Allocate dynamic port & check fixed port availability
        let mut svc_env = req.env.clone();
        let mut allocated_port: Option<u16> = None;
        let mut registered_route: Option<RouteInfo> = None;
        for (port_name, port) in &req.allocated_ports {
            self.check_fixed_port_available(
                &req.service_id,
                *port,
                crate::port_allocator::FixedPortSource::NamedPort(port_name),
            )
            .await?;
        }

        if let Some(ref route_spec) = req.route {
            if let Some(fixed_port) = route_spec.app_port {
                self.check_fixed_port_available(
                    &req.service_id,
                    fixed_port,
                    crate::port_allocator::FixedPortSource::RouteAppPort,
                )
                .await?;
            }

            let target_port = match route_spec.app_port.or(route_spec.allocated_port) {
                Some(fixed) => fixed,
                None => self.proxy.allocate_port()?,
            };
            allocated_port = Some(target_port);

            apply_route_environment(
                &mut svc_env,
                target_port,
                route_spec.mode,
                &route_spec.hostname,
                route_spec.bind_host.as_deref(),
                route_spec.port_var.as_deref(),
                route_spec.host_var.as_deref(),
            );
        }

        let mut splits = if req.splits.is_empty() {
            vec![
                runtree_protocol::SplitLaunchSpec {
                    name: "runner".into(),
                    kind: PaneKind::Runner,
                    cwd: req.cwd.clone(),
                    command: Some(req.command.clone()),
                    size_pct: Some(60),
                },
                runtree_protocol::SplitLaunchSpec {
                    name: "shell".into(),
                    kind: PaneKind::Shell,
                    cwd: req.cwd.clone(),
                    command: None,
                    size_pct: Some(40),
                },
            ]
        } else {
            req.splits.clone()
        };
        // Ensure Runner splits launch before Shell splits so auto-fallback `Pipe` transport
        // is determined before deciding whether to skip PTY-dependent interactive shells.
        splits.sort_by_key(|s| s.kind != PaneKind::Runner);

        let mut spawned_panes: Vec<PaneInfo> = Vec::new();
        let mut runner_pane_id = String::new();
        let mut runner_pid: Option<u32> = None;
        let mut runner_transport = runtree_protocol::PaneTransport::Pty;

        let cols = req.cols.max(40);
        let rows = req.rows.max(12);

        for split in &splits {
            let is_runner = split.kind == PaneKind::Runner;
            // In pipe mode (explicit or auto-fallback when PTYs are unavailable), skip
            // companion interactive shell splits that require a PTY.
            if !is_runner
                && split.kind == PaneKind::Shell
                && split.command.is_none()
                && (runner_transport == runtree_protocol::PaneTransport::Pipe
                    || req.stdio == runtree_protocol::StdioMode::Pipe)
            {
                continue;
            }
            let launch = if is_runner {
                let raw_cmd = split.command.as_deref().unwrap_or(&req.command);
                build_launch_command(raw_cmd)
            } else if let Some(ref custom_cmd) = split.command {
                build_launch_command(custom_cmd)
            } else {
                LaunchCommand::Direct(vec![default_interactive_shell()])
            };

            let display_cmd = match &launch {
                LaunchCommand::Direct(argv) => req.sensitive.redact_argv(argv).join(" "),
                LaunchCommand::Shell(s) => req.sensitive.redact(s),
            };

            let pane_info = match self
                .spawn_pty_pane(
                    &req.deployment_id,
                    &req.repo_root,
                    &req.worktree_slug,
                    &req.worktree_path,
                    &req.env_name,
                    &req.service_id,
                    req.scope,
                    &split.name,
                    split.kind,
                    req.stdio,
                    &split.cwd,
                    &display_cmd,
                    &launch,
                    req.caller_path.as_deref(),
                    &req.caller_env,
                    &svc_env,
                    req.sensitive.clone(),
                    req.stop_signal,
                    req.stop_timeout_ms,
                    if is_runner {
                        req.restart
                    } else {
                        RestartPolicy::Never
                    },
                    if is_runner { req.max_restarts } else { 0 },
                    if is_runner { allocated_port } else { None },
                    if is_runner {
                        req.allocated_ports.clone()
                    } else {
                        BTreeMap::new()
                    },
                    cols,
                    rows,
                    split.size_pct,
                )
                .await
            {
                Ok(p) => p,
                Err(err) => {
                    for spawned in spawned_panes {
                        let _ = self.stop_and_remove_pane(&spawned.pane_id, true).await;
                    }
                    return Err(err);
                }
            };

            if let Some(pane) = self
                .panes
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(&pane_info.pane_id)
            {
                let mut pane = pane.lock().unwrap_or_else(|e| e.into_inner());
                pane.launch = Some(launch_fingerprint(&req));
                if is_runner {
                    pane.before_stop = req.before_stop.clone();
                    pane.after_stop = req.after_stop.clone();
                    pane.limits = req.limits.clone();
                }
            }
            if is_runner || runner_pane_id.is_empty() {
                runner_pane_id = pane_info.pane_id.clone();
                runner_pid = pane_info.pid;
                runner_transport = pane_info.transport;
            }
            spawned_panes.push(pane_info);
        }

        // Track direct-route & named TCP ports so concurrent worktrees never collide before bind()
        let mut tracked_ports: Vec<u16> = req.allocated_ports.values().copied().collect();
        if let (Some(route_spec), Some(target_port)) = (&req.route, allocated_port) {
            if route_spec.mode == RouteMode::Direct {
                tracked_ports.push(target_port);
            } else if route_spec.paths.is_empty() {
                let route = RouteInfo {
                    hostname: route_spec.hostname.clone(),
                    public_hostname: route_spec.public_hostname.clone(),
                    path_prefix: None,
                    url: route_spec.url.clone(),
                    target_port,
                    repo_root: req.repo_root.clone(),
                    worktree_slug: req.worktree_slug.clone(),
                    env_name: req.env_name.clone(),
                    service_id: req.service_id.clone(),
                    pane_id: Some(runner_pane_id.clone()),
                    pid: runner_pid,
                    https: route_spec.https,
                    is_default_fallback: route_spec.is_default_fallback,
                    cookie_domain: route_spec.cookie_domain.clone(),
                    public_cookie_domain: route_spec.public_cookie_domain.clone(),
                    deployment_id: Some(req.deployment_id.clone()),
                };
                self.proxy
                    .register_pane_secrets(&runner_pane_id, req.sensitive.clone());
                self.proxy.register_route(route.clone());
                registered_route = Some(route);
            } else {
                for prefix in &route_spec.paths {
                    let full_url = if prefix == "/" {
                        route_spec.url.clone()
                    } else {
                        format!("{}{}", route_spec.url, prefix)
                    };
                    let route = RouteInfo {
                        hostname: route_spec.hostname.clone(),
                        public_hostname: route_spec.public_hostname.clone(),
                        path_prefix: Some(prefix.clone()),
                        url: full_url,
                        target_port,
                        repo_root: req.repo_root.clone(),
                        worktree_slug: req.worktree_slug.clone(),
                        env_name: req.env_name.clone(),
                        service_id: req.service_id.clone(),
                        pane_id: Some(runner_pane_id.clone()),
                        pid: runner_pid,
                        https: route_spec.https,
                        is_default_fallback: route_spec.is_default_fallback,
                        cookie_domain: route_spec.cookie_domain.clone(),
                        public_cookie_domain: route_spec.public_cookie_domain.clone(),
                        deployment_id: Some(req.deployment_id.clone()),
                    };
                    self.proxy
                        .register_pane_secrets(&runner_pane_id, req.sensitive.clone());
                    self.proxy.register_route(route.clone());
                    if registered_route.is_none() {
                        registered_route = Some(route);
                    }
                }
            }
            if route_spec.mode == RouteMode::Proxy {
                let _ = self.events_tx.send(RpcPushEvent::RoutesChanged);
            }
        }
        if !tracked_ports.is_empty() && !runner_pane_id.is_empty() {
            self.proxy
                .register_direct_ports(&runner_pane_id, tracked_ports);
        }

        // Launch continuous post-start health monitor task for runner pane if configured
        if let (Some(mut health_chk), false) = (req.health.clone(), runner_pane_id.is_empty()) {
            let pane_arc_opt = {
                let map = self.panes.lock().expect("panes map lock");
                map.get(&runner_pane_id).cloned()
            };
            if let Some(pane_arc) = pane_arc_opt {
                let events_tx = self.events_tx.clone();
                let mon_pane_id = runner_pane_id.clone();
                let health_cwd = req.cwd.clone();
                let mut health_env = req.caller_env.clone();
                if let Some(ref p) = req.caller_path {
                    health_env.entry("PATH".into()).or_insert_with(|| p.clone());
                }
                if let Some(source) = health_chk.command_env.as_mut() {
                    for key in ["PATH", "HOME", "USER", "SHELL", "LANG", "TMPDIR"] {
                        if let Some(value) = health_env.get(key) {
                            source.entry(key.into()).or_insert_with(|| value.clone());
                        }
                    }
                }
                health_env.extend(svc_env.clone());
                let route_hostname = req.route.as_ref().map(|r| r.hostname.clone());
                let proxy_port = req
                    .route
                    .as_ref()
                    .filter(|r| r.mode == RouteMode::Proxy)
                    .map(|r| r.proxy_port);
                let proxy_https = req.route.as_ref().map(|r| r.https).unwrap_or(false);
                let routing_tld = req
                    .route
                    .as_ref()
                    .and_then(|r| r.proxy_tld.clone())
                    .unwrap_or_else(|| "localhost".into());
                let max_restarts = req.max_restarts;
                let health_sensitive = req.sensitive.clone();
                let mon_pane_arc = Arc::clone(&pane_arc);

                let handle = tokio::spawn(async move {
                    let interval = Duration::from_millis(health_chk.interval_ms.max(100));
                    let startup_grace = Duration::from_millis(health_chk.startup_grace_ms);
                    let mut seen_healthy = false;
                    let mut phase_started = Instant::now();
                    let mut last_seen_restart_count: u32 = 0;
                    let mut last_tick_wall = std::time::SystemTime::now();
                    let mut last_tick_mono = Instant::now();

                    loop {
                        tokio::time::sleep(interval).await;

                        let now_wall = std::time::SystemTime::now();
                        let now_mono = Instant::now();
                        let wall_elapsed =
                            now_wall.duration_since(last_tick_wall).unwrap_or_default();
                        let mono_elapsed = now_mono.saturating_duration_since(last_tick_mono);
                        last_tick_wall = now_wall;
                        last_tick_mono = now_mono;
                        if is_health_clock_jump(wall_elapsed, mono_elapsed, interval) {
                            // Host sleep or VM pause/resume detected: reset consecutive failures
                            // and grant one thaw interval before probing again (unless stopped).
                            let should_stop = if let Ok(mut g) = mon_pane_arc.lock() {
                                g.info.consecutive_failures = 0;
                                g.stop_requested.load(Ordering::SeqCst) || !g.info.running
                            } else {
                                true
                            };
                            if should_stop {
                                break;
                            }
                            tokio::time::sleep(interval).await;
                            last_tick_wall = std::time::SystemTime::now();
                            last_tick_mono = Instant::now();
                            continue;
                        }

                        let (
                            still_running,
                            current_restarts,
                            dep_id,
                            svc_id,
                            stop_req,
                            restart_pending,
                        ) = {
                            let Ok(g) = mon_pane_arc.lock() else { break };
                            (
                                g.info.running,
                                g.info.restart_count,
                                g.info.deployment_id.clone(),
                                g.info.service_id.clone(),
                                g.stop_requested.load(Ordering::SeqCst),
                                g.health_restart_requested.load(Ordering::SeqCst),
                            )
                        };
                        if stop_req || !still_running {
                            break;
                        }
                        if restart_pending {
                            // A health-triggered restart is already in flight; avoid double-triggering.
                            continue;
                        }
                        if current_restarts != last_seen_restart_count {
                            last_seen_restart_count = current_restarts;
                            // Grant full startup_grace to the newly restarted process before counting failures.
                            seen_healthy = false;
                            phase_started = Instant::now();
                        }

                        let probe_start_wall = std::time::SystemTime::now();
                        let probe_start_mono = Instant::now();
                        let probe_res = crate::probes::run_health_probe_once(
                            &health_chk,
                            &health_cwd,
                            &health_env,
                            &health_sensitive,
                            route_hostname.as_deref(),
                            proxy_port,
                            proxy_https,
                            &routing_tld,
                        )
                        .await;
                        let probe_end_wall = std::time::SystemTime::now();
                        let probe_end_mono = Instant::now();
                        last_tick_wall = probe_end_wall;
                        last_tick_mono = probe_end_mono;

                        let stop_now = mon_pane_arc
                            .lock()
                            .map(|g| g.stop_requested.load(Ordering::SeqCst) || !g.info.running)
                            .unwrap_or(true);
                        if stop_now {
                            break;
                        }

                        match probe_res {
                            Ok(()) => {
                                seen_healthy = true;
                                let now_rfc3339 = runtree_core::timestamp::now_utc_rfc3339();
                                let emit = {
                                    let Ok(mut g) = mon_pane_arc.lock() else {
                                        break;
                                    };
                                    if g.info.restart_count != last_seen_restart_count {
                                        last_seen_restart_count = g.info.restart_count;
                                        phase_started = Instant::now();
                                    }
                                    let prev_health = g.info.health;
                                    let prev_fails = g.info.consecutive_failures;
                                    g.info.health = Some(ServiceHealthState::Healthy);
                                    g.info.consecutive_failures = 0;
                                    g.info.last_healthy_at = Some(now_rfc3339.clone());
                                    g.info.last_health_error = None;
                                    let rc = g.info.restart_count;
                                    (
                                        prev_health != Some(ServiceHealthState::Healthy)
                                            || prev_fails > 0,
                                        rc,
                                    )
                                };
                                if emit.0 {
                                    let _ = events_tx.send(RpcPushEvent::PaneHealth {
                                        pane_id: mon_pane_id.clone(),
                                        deployment_id: dep_id,
                                        service_id: svc_id,
                                        health: ServiceHealthState::Healthy,
                                        consecutive_failures: 0,
                                        last_healthy_at: Some(now_rfc3339),
                                        last_health_error: None,
                                        restart_count: emit.1,
                                    });
                                }
                            }
                            Err(err_msg) => {
                                let probe_wall_elapsed = probe_end_wall
                                    .duration_since(probe_start_wall)
                                    .unwrap_or_default();
                                let probe_mono_elapsed =
                                    probe_end_mono.saturating_duration_since(probe_start_mono);
                                if is_health_clock_jump(
                                    probe_wall_elapsed,
                                    probe_mono_elapsed,
                                    interval,
                                ) {
                                    if let Ok(mut g) = mon_pane_arc.lock() {
                                        g.info.consecutive_failures = 0;
                                    }
                                    continue;
                                }
                                if !seen_healthy && phase_started.elapsed() < startup_grace {
                                    continue;
                                }
                                let threshold = health_chk.failures.max(1);
                                let failure_action = {
                                    let Ok(mut g) = mon_pane_arc.lock() else {
                                        break;
                                    };
                                    if g.stop_requested.load(Ordering::SeqCst) || !g.info.running {
                                        break;
                                    }
                                    if g.info.restart_count != current_restarts {
                                        // Process restarted while this probe was in flight — discard stale failure
                                        // and grant startup_grace to the new process.
                                        last_seen_restart_count = g.info.restart_count;
                                        seen_healthy = false;
                                        phase_started = Instant::now();
                                        None
                                    } else {
                                        g.info.consecutive_failures =
                                            g.info.consecutive_failures.saturating_add(1);
                                        let fails = g.info.consecutive_failures;
                                        let reached = fails >= threshold;
                                        let state = if reached {
                                            ServiceHealthState::Unhealthy
                                        } else {
                                            ServiceHealthState::Degraded
                                        };
                                        let short_err = g.sensitive.redact(&err_msg);
                                        g.info.health = Some(state);
                                        g.info.last_health_error = Some(short_err.clone());
                                        let can_restart = reached
                                            && health_chk.action == HealthAction::Restart
                                            && g.info.running
                                            && !g.restarting
                                            && g.info.restart_count < max_restarts
                                            && !g.health_restart_requested.load(Ordering::SeqCst);
                                        if can_restart {
                                            g.health_restart_requested
                                                .store(true, Ordering::SeqCst);
                                            let notice = format!(
                                                "\r\n\x1b[33m[runtree] health check failed ({fails}/{threshold}) — {short_err}; restarting service...\x1b[0m\r\n"
                                            );
                                            let seq = g.push_output(notice.as_bytes());
                                            let _ = events_tx.send(RpcPushEvent::PaneOutput {
                                                pane_id: mon_pane_id.clone(),
                                                seq,
                                                data_b64: B64.encode(notice.as_bytes()),
                                            });
                                        }
                                        Some((
                                            state,
                                            fails,
                                            g.info.last_healthy_at.clone(),
                                            g.info.restart_count,
                                            g.info.pid,
                                            can_restart,
                                            short_err,
                                        ))
                                    }
                                };
                                let Some((
                                    new_state,
                                    fails,
                                    last_ok,
                                    rc,
                                    target_pid,
                                    trigger_restart,
                                    short_err,
                                )) = failure_action
                                else {
                                    continue;
                                };
                                let _ = events_tx.send(RpcPushEvent::PaneHealth {
                                    pane_id: mon_pane_id.clone(),
                                    deployment_id: dep_id,
                                    service_id: svc_id,
                                    health: new_state,
                                    consecutive_failures: fails,
                                    last_healthy_at: last_ok,
                                    last_health_error: Some(short_err),
                                    restart_count: rc,
                                });
                                if trigger_restart {
                                    if let Some(pid) = target_pid {
                                        let _ = tokio::task::spawn_blocking(move || {
                                            stop_process_group_graceful_sync(
                                                pid,
                                                StopSignal::SIGTERM,
                                                500,
                                            );
                                        })
                                        .await;
                                    }
                                    // Wait for the waiter thread to reap the old process and spawn its replacement
                                    // (`restart_count` advancing), so we never probe mid-respawn or double-trigger.
                                    let wait_deadline = tokio_deadline_ms(5_000);
                                    loop {
                                        let (done_or_stopped, new_rc) = match mon_pane_arc.lock() {
                                            Ok(g) => (
                                                g.stop_requested.load(Ordering::SeqCst)
                                                    || !g.info.running
                                                    || g.info.restart_count != rc,
                                                g.info.restart_count,
                                            ),
                                            Err(_) => (true, rc),
                                        };
                                        if done_or_stopped {
                                            if new_rc != rc {
                                                last_seen_restart_count = new_rc;
                                                seen_healthy = false;
                                                phase_started = Instant::now();
                                            }
                                            break;
                                        }
                                        if tokio::time::Instant::now() >= wait_deadline {
                                            break;
                                        }
                                        tokio::time::sleep(Duration::from_millis(50)).await;
                                    }
                                }
                            }
                        }
                    }
                });

                if let Ok(mut g) = pane_arc.lock() {
                    g.health_task = Some(handle);
                }
            }
        }

        Ok(StartServiceResponse {
            panes: spawned_panes,
            runner_pane_id,
            allocated_port,
            route: registered_route,
        })
    }

    /// Spawns an additional dynamic split pane (typically an interactive `$SHELL`) inside an active service.
    pub async fn create_split(&self, req: CreateSplitRequest) -> RuntreeResult<PaneInfo> {
        let key = runtree_protocol::DeploymentKey::new(
            &req.repo_root,
            &req.env_name,
            &req.worktree_path,
            req.scope,
        );
        if !self.list_panes().iter().any(|pane| {
            pane.running
                && pane.kind == PaneKind::Runner
                && pane.service_id == req.service_id
                && pane.deployment_key() == key
        }) {
            return Err(RuntreeError::new(
                "SERVICE_NOT_RUNNING",
                format!("No managed runner for `{}`", req.service_id),
                ExitCode::NotFound,
            ));
        }
        let (launch, kind) = if let Some(ref cmd) = req.command {
            (build_launch_command(cmd), PaneKind::Custom)
        } else {
            (
                LaunchCommand::Direct(vec![default_interactive_shell()]),
                PaneKind::Shell,
            )
        };
        let display_cmd = match &launch {
            LaunchCommand::Direct(argv) => req.sensitive.redact_argv(argv).join(" "),
            LaunchCommand::Shell(s) => req.sensitive.redact(s),
        };
        let stdio = if kind == PaneKind::Shell {
            runtree_protocol::StdioMode::Pty
        } else {
            runtree_protocol::StdioMode::Auto
        };
        self.spawn_pty_pane(
            &req.deployment_id,
            &req.repo_root,
            &req.worktree_slug,
            &req.worktree_path,
            &req.env_name,
            &req.service_id,
            req.scope,
            &req.name,
            kind,
            stdio,
            &req.cwd,
            &display_cmd,
            &launch,
            req.caller_path.as_deref(),
            &req.caller_env,
            &req.env,
            req.sensitive,
            StopSignal::SIGTERM,
            3_000,
            RestartPolicy::Never,
            0,
            None,
            BTreeMap::new(),
            req.cols.max(40),
            req.rows.max(12),
            None,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn spawn_pty_pane(
        &self,
        deployment_id: &str,
        repo_root: &str,
        worktree_slug: &str,
        worktree_path: &str,
        env_name: &str,
        service_id: &str,
        scope: runtree_protocol::ServiceScope,
        name: &str,
        kind: PaneKind,
        stdio: runtree_protocol::StdioMode,
        cwd: &str,
        display_cmd: &str,
        launch: &LaunchCommand,
        caller_path: Option<&str>,
        caller_env: &BTreeMap<String, String>,
        env: &BTreeMap<String, String>,
        sensitive: runtree_protocol::SensitiveValues,
        stop_signal: StopSignal,
        stop_timeout_ms: u64,
        restart_policy: RestartPolicy,
        max_restarts: u32,
        route_port: Option<u16>,
        allocated_ports: BTreeMap<String, u16>,
        cols: u16,
        rows: u16,
        size_pct: Option<u8>,
    ) -> RuntreeResult<PaneInfo> {
        let launch_owned = launch.clone();
        let cwd_owned = cwd.to_string();
        let caller_path_owned = caller_path.map(str::to_owned);
        let caller_env_owned = caller_env.clone();
        let env_owned = env.clone();
        let service_id_owned = service_id.to_string();
        let name_owned = name.to_string();
        let display_cmd_owned = display_cmd.to_string();
        let spawned = tokio::task::spawn_blocking(move || {
            spawn_child_with_stdio(
                stdio,
                &launch_owned,
                &cwd_owned,
                caller_path_owned.as_deref(),
                &caller_env_owned,
                &env_owned,
                cols,
                rows,
                &service_id_owned,
                &name_owned,
                &display_cmd_owned,
            )
        })
        .await
        .map_err(|e| {
            RuntreeError::new(
                "PTY_SPAWN_ERROR",
                format!("PTY spawn task failed for service \"{service_id}\" ({name}): {e}"),
                ExitCode::GeneralError,
            )
        })??;

        let pane_id = self.alloc_pane_id(deployment_id, service_id, name);
        let info = PaneInfo {
            pane_id: pane_id.clone(),
            deployment_id: deployment_id.to_string(),
            repo_root: repo_root.to_string(),
            worktree_slug: worktree_slug.to_string(),
            worktree_path: worktree_path.to_string(),
            env_name: env_name.to_string(),
            service_id: service_id.to_string(),
            scope,
            name: name.to_string(),
            kind,
            transport: spawned.transport,
            cwd: cwd.to_string(),
            command: display_cmd.to_string(),
            pid: spawned.pid,
            running: true,
            exit_code: None,
            cols,
            rows,
            size_pct,
            route_port,
            allocated_ports,
            health: None,
            consecutive_failures: 0,
            last_healthy_at: None,
            last_health_error: None,
            restart_count: 0,
            telemetry: None,
        };

        let stop_requested = Arc::new(AtomicBool::new(false));
        let health_restart_requested = Arc::new(AtomicBool::new(false));
        let max_replay_bytes = if kind == PaneKind::Shell {
            MAX_SHELL_REPLAY_BYTES
        } else {
            MAX_REPLAY_BYTES
        };
        let framing = LineFramingProcessor::new(
            sensitive.clone(),
            service_id.to_string(),
            name.to_string(),
            pane_id.clone(),
            1,
        );
        let managed = Arc::new(Mutex::new(ManagedPane {
            sensitive,
            launch: None,
            info: info.clone(),
            master: spawned.master,
            writer: Some(Arc::new(Mutex::new(spawned.writer))),
            replay_ring: VecDeque::with_capacity(16 * 1024),
            max_replay_bytes,
            seq: 0,
            observation: Arc::clone(&self.observation),
            framing,
            event_ring: PaneEventRing::new(1),
            stop_signal,
            stop_timeout_ms,
            stop_requested: Arc::clone(&stop_requested),
            health_restart_requested: Arc::clone(&health_restart_requested),
            health_task: None,
            before_stop: Vec::new(),
            after_stop: Vec::new(),
            limits: None,
            max_restarts,
            memory_limit_notified: false,
            restarting: false,
        }));

        {
            let mut map = self.panes.lock().unwrap_or_else(|e| e.into_inner());
            map.insert(pane_id.clone(), Arc::clone(&managed));
        }

        let _ = self
            .events_tx
            .send(RpcPushEvent::PaneAdded(Box::new(info.clone())));

        let mut reader_drained = spawn_reader_thread(
            spawned.reader,
            Arc::clone(&managed),
            self.events_tx.clone(),
            pane_id.clone(),
            spawned.transport == runtree_protocol::PaneTransport::Pipe,
        );

        // Background child waiter thread -> exponential-backoff auto-restart OR instant fail-fast exit + route teardown
        let waiter_pane = Arc::clone(&managed);
        let waiter_tx = self.events_tx.clone();
        let waiter_lifecycle_tx = self.lifecycle_tx.clone();
        let waiter_deployment = info.deployment_key();
        let waiter_proxy = Arc::clone(&self.proxy);
        let waiter_pane_id = pane_id.clone();
        let restart_launch = launch.clone();
        let restart_cwd = cwd.to_string();
        let restart_caller_path = caller_path.map(str::to_string);
        let restart_caller_env = caller_env.clone();
        let restart_env = env.clone();
        let restart_svc = service_id.to_string();
        let restart_name = name.to_string();
        let restart_display = display_cmd.to_string();
        let restart_stdio = stdio;
        std::thread::spawn(move || {
            const STABLE_BOOT_WINDOW: Duration = Duration::from_secs(2);
            let mut current_child = spawned.child;
            let mut attempts: u32 = 0;
            let mut has_stabilized = false;
            loop {
                let started_at = Instant::now();
                let exit_code = current_child.wait_exit_code();
                let uptime = started_at.elapsed();
                // Exit flushes partial lines in log subscribers. Let the reader
                // publish the last bytes first, including any split secrets.
                // Descendants can hold the slave PTY open after the child exits.
                let _ = reader_drained.recv_timeout(Duration::from_millis(250));
                let reaped_pgid_opt = if let Ok(mut g) = waiter_pane.lock() {
                    g.finish_framing();
                    g.restarting = true;
                    g.info.pid
                } else {
                    None
                };
                if uptime >= STABLE_BOOT_WINDOW {
                    has_stabilized = true;
                }
                let code_label =
                    || exit_code.map_or_else(|| "unknown".into(), |code| code.to_string());

                let intentional = stop_requested.load(Ordering::SeqCst);
                let health_triggered = health_restart_requested.swap(false, Ordering::SeqCst);
                let mut should_restart = !intentional
                    && kind == PaneKind::Runner
                    && (health_triggered
                        || match restart_policy {
                            RestartPolicy::Never => false,
                            RestartPolicy::OnFailure => exit_code.unwrap_or(1) != 0,
                            RestartPolicy::Always => true,
                        });

                // Only process status and uptime determine boot failure, never application output.
                let launch_error = matches!(exit_code, Some(126 | 127));
                if should_restart && !health_triggered && (launch_error || !has_stabilized) {
                    let reason = if launch_error {
                        "process returned a command execution error"
                    } else {
                        "process exited within 2s of initial launch"
                    };
                    let notice = format!(
                        "\r\n\x1b[31m[runtree] {reason} (code {}); skipping auto-restart to fail fast.\x1b[0m\r\n",
                        code_label()
                    );
                    if let Ok(mut g) = waiter_pane.lock() {
                        let seq = g.push_output(notice.as_bytes());
                        let _ = waiter_tx.send(RpcPushEvent::PaneOutput {
                            pane_id: waiter_pane_id.clone(),
                            seq,
                            data_b64: B64.encode(notice.as_bytes()),
                        });
                    }
                    should_restart = false;
                }

                if should_restart {
                    if uptime >= Duration::from_secs(30) {
                        attempts = 0;
                    }
                    if attempts < max_restarts {
                        attempts += 1;
                        let backoff_ms = if health_triggered {
                            150
                        } else {
                            (500u64 << (attempts - 1).min(4)).min(8_000)
                        };
                        if !health_triggered {
                            let notice = format!(
                                "\r\n\x1b[33m[runtree] process exited (code {}); restarting in {}ms (attempt {}/{})...\x1b[0m\r\n",
                                code_label(),
                                backoff_ms,
                                attempts,
                                max_restarts
                            );
                            if let Ok(mut g) = waiter_pane.lock() {
                                let seq = g.push_output(notice.as_bytes());
                                let _ = waiter_tx.send(RpcPushEvent::PaneOutput {
                                    pane_id: waiter_pane_id.clone(),
                                    seq,
                                    data_b64: B64.encode(notice.as_bytes()),
                                });
                            }
                        }

                        // Close the old PTY master/writer and clean up surviving members of the
                        // reaped process group immediately — before the backoff sleep — so a later
                        // stop or PID reuse during backoff can never signal an unrelated process.
                        let old_pgid_opt = waiter_pane
                            .lock()
                            .ok()
                            .and_then(|mut g| {
                                g.master = None;
                                g.writer = None;
                                g.info.pid.take()
                            })
                            .or(reaped_pgid_opt);
                        if let Some(old_pgid) = old_pgid_opt {
                            cleanup_reaped_pgid_sync(old_pgid);
                        }

                        // Interruptible backoff sleep so `runtree stop` exits immediately
                        let mut waited = 0u64;
                        while waited < backoff_ms && !stop_requested.load(Ordering::SeqCst) {
                            let slice = (backoff_ms - waited).min(50);
                            std::thread::sleep(Duration::from_millis(slice));
                            waited += slice;
                        }

                        if !stop_requested.load(Ordering::SeqCst) {
                            let (cur_cols, cur_rows) = waiter_pane
                                .lock()
                                .map(|g| (g.info.cols, g.info.rows))
                                .unwrap_or((cols, rows));
                            match spawn_child_with_stdio(
                                restart_stdio,
                                &restart_launch,
                                &restart_cwd,
                                restart_caller_path.as_deref(),
                                &restart_caller_env,
                                &restart_env,
                                cur_cols,
                                cur_rows,
                                &restart_svc,
                                &restart_name,
                                &restart_display,
                            ) {
                                Ok(new_spawned) => {
                                    let new_pid = new_spawned.pid;
                                    let new_transport = new_spawned.transport;
                                    if let Ok(mut g) = waiter_pane.lock() {
                                        g.master = new_spawned.master;
                                        g.writer = Some(Arc::new(Mutex::new(new_spawned.writer)));
                                        g.info.pid = new_pid;
                                        g.info.transport = new_transport;
                                        g.info.running = true;
                                        g.info.exit_code = None;
                                        g.info.restart_count =
                                            g.info.restart_count.saturating_add(1);
                                        g.info.consecutive_failures = 0;
                                        g.info.last_health_error = None;
                                        g.info.telemetry = None;
                                        g.memory_limit_notified = false;
                                        g.restarting = false;
                                        g.health_restart_requested.store(false, Ordering::SeqCst);
                                        let new_gen = g.bump_generation();
                                        g.observation.record_lifecycle(
                                            &waiter_deployment,
                                            Some(restart_svc.clone()),
                                            Some(new_gen),
                                            "restarted".into(),
                                            exit_code,
                                            None,
                                        );
                                    }
                                    reader_drained = spawn_reader_thread(
                                        new_spawned.reader,
                                        Arc::clone(&waiter_pane),
                                        waiter_tx.clone(),
                                        waiter_pane_id.clone(),
                                        new_transport == runtree_protocol::PaneTransport::Pipe,
                                    );
                                    let _ = waiter_tx.send(RpcPushEvent::PaneStatus {
                                        pane_id: waiter_pane_id.clone(),
                                        running: true,
                                        pid: new_pid,
                                        exit_code: None,
                                    });
                                    if kind == PaneKind::Runner
                                        && let Some(ref ltx) = waiter_lifecycle_tx
                                    {
                                        let _ = ltx.try_send(RunnerLifecycleEvent {
                                            deployment: waiter_deployment.clone(),
                                            service_id: restart_svc.clone(),
                                            reason: "service-restarted",
                                        });
                                    }
                                    current_child = new_spawned.child;
                                    continue;
                                }
                                Err(err) => {
                                    let notice = format!(
                                        "\r\n\x1b[31m[runtree] failed to restart service: {}\x1b[0m\r\n",
                                        err.message
                                    );
                                    if let Ok(mut g) = waiter_pane.lock() {
                                        let seq = g.push_output(notice.as_bytes());
                                        let _ = waiter_tx.send(RpcPushEvent::PaneOutput {
                                            pane_id: waiter_pane_id.clone(),
                                            seq,
                                            data_b64: B64.encode(notice.as_bytes()),
                                        });
                                    }
                                }
                            }
                        }
                    }
                }

                let pid_opt = if let Ok(mut g) = waiter_pane.lock() {
                    g.restarting = false;
                    g.info.running = false;
                    g.info.exit_code = exit_code;
                    if let Some(h) = g.health_task.take() {
                        h.abort();
                    }
                    if kind == PaneKind::Runner {
                        let generation = g.event_ring.generation();
                        g.observation.record_lifecycle(
                            &waiter_deployment,
                            Some(restart_svc.clone()),
                            Some(generation),
                            "exited".into(),
                            exit_code,
                            None,
                        );
                    }
                    g.info.pid.or(reaped_pgid_opt)
                } else {
                    reaped_pgid_opt
                };
                if kind == PaneKind::Runner {
                    waiter_proxy.remove_route_by_pane(&waiter_pane_id);
                    let _ = waiter_tx.send(RpcPushEvent::RoutesChanged);
                    if let Some(ref ltx) = waiter_lifecycle_tx {
                        let _ = ltx.try_send(RunnerLifecycleEvent {
                            deployment: waiter_deployment.clone(),
                            service_id: restart_svc.clone(),
                            reason: "service-exited",
                        });
                    }
                }
                let _ = waiter_tx.send(RpcPushEvent::PaneStatus {
                    pane_id: waiter_pane_id,
                    running: false,
                    pid: pid_opt,
                    exit_code,
                });
                break;
            }
        });

        Ok(info)
    }

    pub async fn stop_service(&self, req: &StopServiceRequest) -> RuntreeResult<()> {
        let mut is_shared_key = req.deployment.worktree_path.is_none();
        let mut before_stop = Vec::new();
        let mut after_stop = Vec::new();
        let target_ids: Vec<String> = {
            let map = self.panes.lock().unwrap_or_else(|e| e.into_inner());
            map.values()
                .filter_map(|p| {
                    let mut g = p.lock().ok()?;
                    if g.info.deployment_key() == req.deployment
                        && g.info.service_id == req.service_id
                    {
                        if g.info.scope != runtree_protocol::ServiceScope::Run {
                            is_shared_key = true;
                        }
                        // Suppress auto-restart, health monitors, and memory watchdogs BEFORE
                        // awaiting `beforeStop` hooks so an exit during `beforeStop` cannot
                        // spawn a replacement process mid-teardown.
                        g.stop_requested.store(true, Ordering::SeqCst);
                        if let Some(h) = g.health_task.take() {
                            h.abort();
                        }
                        if g.info.kind == PaneKind::Runner {
                            before_stop = std::mem::take(&mut g.before_stop);
                            after_stop = std::mem::take(&mut g.after_stop);
                        }
                        Some(g.info.pane_id.clone())
                    } else {
                        None
                    }
                })
                .collect()
        };

        const MAX_STOP_OVERRIDE_MS: u64 = 365 * 24 * 60 * 60 * 1_000;
        let service_deadline = req.timeout_override_ms.map(|ms| {
            tokio::time::Instant::now()
                .checked_add(Duration::from_millis(ms.min(MAX_STOP_OVERRIDE_MS)))
                .unwrap_or_else(tokio::time::Instant::now)
        });
        let run_hooks = !req.force && !req.skip_hooks;
        if run_hooks && !before_stop.is_empty() {
            let before_deadline = service_deadline.map(|dl| {
                let total_ms = req.timeout_override_ms.unwrap_or(0);
                let pane_reserve_ms = (total_ms / 2).clamp(250, 1_500).min(total_ms);
                let remaining = dl.saturating_duration_since(tokio::time::Instant::now());
                let before_budget =
                    remaining.saturating_sub(Duration::from_millis(pane_reserve_ms));
                tokio::time::Instant::now()
                    .checked_add(before_budget)
                    .unwrap_or_else(tokio::time::Instant::now)
            });
            execute_teardown_hooks(
                &self.observation,
                &req.deployment,
                &req.service_id,
                "before-stop",
                before_stop,
                before_deadline,
            )
            .await;
        }

        // Compute pane stop budget, reserving a small slice for `after_stop` only when plenty of budget remains.
        let pane_timeout_override_ms = service_deadline.map(|dl| {
            let remaining_ms = dl
                .saturating_duration_since(tokio::time::Instant::now())
                .as_millis() as u64;
            if run_hooks && !after_stop.is_empty() && remaining_ms > 600 {
                let after_reserve = (remaining_ms / 4).min(500);
                remaining_ms.saturating_sub(after_reserve).max(200)
            } else {
                remaining_ms.max(100)
            }
        });

        // Stop all panes for this service (`runner` + companion `shell` splits) concurrently
        let mut join_set = tokio::task::JoinSet::new();
        for pane_id in target_ids {
            let panes = Arc::clone(&self.panes);
            let proxy = Arc::clone(&self.proxy);
            let events_tx = self.events_tx.clone();
            let lifecycle_tx = self.lifecycle_tx.clone();
            let force = req.force;
            join_set.spawn(async move {
                stop_and_remove_pane_inner(
                    &panes,
                    &proxy,
                    &events_tx,
                    lifecycle_tx.as_ref(),
                    &pane_id,
                    force,
                    pane_timeout_override_ms,
                )
                .await
            });
        }
        while let Some(res) = join_set.join_next().await {
            if let Ok(Err(e)) = res {
                return Err(e);
            }
        }

        if run_hooks && !after_stop.is_empty() {
            execute_teardown_hooks(
                &self.observation,
                &req.deployment,
                &req.service_id,
                "after-stop",
                after_stop,
                service_deadline,
            )
            .await;
        }

        // Clean up shared-service (`worktree`/`repository`) observation timelines once no panes remain for that key.
        if is_shared_key {
            let has_remaining = self
                .panes
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .values()
                .any(|p| {
                    p.lock()
                        .ok()
                        .is_some_and(|g| g.info.deployment_key() == req.deployment)
                });
            if !has_remaining {
                self.observation.forget_timeline(&req.deployment);
            }
        }
        Ok(())
    }

    pub async fn stop_and_remove_pane(&self, pane_id: &str, force: bool) -> RuntreeResult<()> {
        stop_and_remove_pane_inner(
            &self.panes,
            &self.proxy,
            &self.events_tx,
            self.lifecycle_tx.as_ref(),
            pane_id,
            force,
            None,
        )
        .await
    }

    pub async fn stop_all_panes(&self) {
        let all_ids: Vec<String> = {
            let map = self.panes.lock().unwrap_or_else(|e| e.into_inner());
            map.keys().cloned().collect()
        };
        let mut join_set = tokio::task::JoinSet::new();
        for id in all_ids {
            let panes = Arc::clone(&self.panes);
            let proxy = Arc::clone(&self.proxy);
            let events_tx = self.events_tx.clone();
            let lifecycle_tx = self.lifecycle_tx.clone();
            join_set.spawn(async move {
                let _ = stop_and_remove_pane_inner(
                    &panes,
                    &proxy,
                    &events_tx,
                    lifecycle_tx.as_ref(),
                    &id,
                    false,
                    None,
                )
                .await;
            });
        }
        while join_set.join_next().await.is_some() {}
    }

    fn resolve_pane_writer(
        &self,
        pane_id: &str,
        data_b64: &str,
    ) -> RuntreeResult<(Vec<u8>, PtyWriter)> {
        let bytes = B64.decode(data_b64).map_err(|e| {
            RuntreeError::new(
                "INVALID_BASE64",
                format!("Invalid base64 input: {e}"),
                ExitCode::InvalidArgs,
            )
        })?;
        let pane_arc = {
            let map = self.panes.lock().expect("panes map lock");
            map.get(pane_id).cloned()
        }
        .ok_or_else(|| {
            RuntreeError::new(
                "PANE_NOT_FOUND",
                format!("Pane \"{pane_id}\" not found"),
                ExitCode::NotFound,
            )
        })?;

        let writer = {
            let guard = pane_arc.lock().expect("pane lock");
            guard.writer.clone()
        }
        .ok_or_else(|| {
            RuntreeError::new(
                "PTY_CLOSED",
                format!("Pane \"{pane_id}\" PTY is already closed"),
                ExitCode::GeneralError,
            )
        })?;
        Ok((bytes, writer))
    }

    fn write_to_pty(pane_id: &str, writer: &PtyWriter, bytes: &[u8]) -> RuntreeResult<()> {
        let mut guard = writer.lock().unwrap_or_else(|e| e.into_inner());
        guard.write_all(bytes).map_err(|e| {
            RuntreeError::new(
                "PTY_WRITE_ERROR",
                format!("Failed writing to pane \"{pane_id}\": {e}"),
                ExitCode::GeneralError,
            )
        })?;
        let _ = guard.flush();
        Ok(())
    }

    pub fn send_input(&self, pane_id: &str, data_b64: &str) -> RuntreeResult<()> {
        let (bytes, writer) = self.resolve_pane_writer(pane_id, data_b64)?;
        Self::write_to_pty(pane_id, &writer, &bytes)
    }

    /// Async wrapper for daemon RPC handlers: drops the `ManagedPane` lock before writing and
    /// performs the potentially blocking PTY write on Tokio's blocking pool so a full child stdin
    /// buffer can never deadlock pane management (`stop`, `list_panes`) or pin a Tokio worker.
    pub async fn send_input_async(&self, pane_id: &str, data_b64: &str) -> RuntreeResult<()> {
        let (bytes, writer) = self.resolve_pane_writer(pane_id, data_b64)?;
        let pane_id_owned = pane_id.to_string();
        tokio::task::spawn_blocking(move || Self::write_to_pty(&pane_id_owned, &writer, &bytes))
            .await
            .map_err(|e| {
                RuntreeError::new(
                    "PTY_WRITE_ERROR",
                    format!("PTY write task failed for pane \"{pane_id}\": {e}"),
                    ExitCode::GeneralError,
                )
            })?
    }

    pub fn resize_pane(&self, pane_id: &str, cols: u16, rows: u16) -> RuntreeResult<()> {
        let cols = cols.max(10);
        let rows = rows.max(4);
        let pane_arc = {
            let map = self.panes.lock().expect("panes map lock");
            map.get(pane_id).cloned()
        }
        .ok_or_else(|| {
            RuntreeError::new(
                "PANE_NOT_FOUND",
                format!("Pane \"{pane_id}\" not found"),
                ExitCode::NotFound,
            )
        })?;

        let mut guard = pane_arc.lock().expect("pane lock");
        if guard.info.cols == cols && guard.info.rows == rows {
            return Ok(());
        }
        if let Some(ref master) = guard.master {
            let _ = master.resize(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            });
        }
        guard.info.cols = cols;
        guard.info.rows = rows;
        Ok(())
    }

    pub fn recent_logs(
        &self,
        pane_id: &str,
        lines: usize,
    ) -> RuntreeResult<runtree_protocol::LogExcerpt> {
        let pane = self
            .panes
            .lock()
            .expect("panes map lock")
            .get(pane_id)
            .cloned();
        let missing =
            || RuntreeError::new("PANE_NOT_FOUND", "Runner unavailable", ExitCode::NotFound);
        let pane = pane.ok_or_else(missing)?;
        let guard = pane.lock().expect("pane lock");
        if guard.info.kind != PaneKind::Runner {
            return Err(missing());
        }
        let bytes = guard.replay_bytes();
        let wrapped = bytes.len() == guard.max_replay_bytes;
        let sensitive = guard.sensitive.clone();
        let running = guard.info.running;
        drop(guard);
        Ok(crate::diagnostics::runner_excerpt(
            &bytes, wrapped, running, &sensitive, lines,
        ))
    }

    pub fn read_logs(
        &self,
        pane_id: &str,
        lines: usize,
        strip_ansi: bool,
    ) -> RuntreeResult<String> {
        let pane_arc = {
            let map = self.panes.lock().expect("panes map lock");
            map.get(pane_id).cloned()
        }
        .ok_or_else(|| {
            RuntreeError::new(
                "PANE_NOT_FOUND",
                format!("Pane \"{pane_id}\" not found"),
                ExitCode::NotFound,
            )
        })?;

        let guard = pane_arc.lock().expect("pane lock");
        Ok(guard.read_logs(lines, strip_ansi))
    }

    pub fn snapshot_observations_for_run(
        &self,
        run: &RunRecord,
        pane_name: Option<&str>,
    ) -> Vec<PaneObservationSnapshot> {
        let mut wanted_keys: BTreeMap<(runtree_protocol::DeploymentKey, String), ()> =
            BTreeMap::new();
        for svc_id in run.selections.keys() {
            if run
                .origins
                .get(svc_id)
                .is_some_and(|o| *o != ServiceOrigin::Runtree)
            {
                continue;
            }
            if let Some(svc_key) = run.try_service_key(svc_id) {
                wanted_keys.insert((svc_key, svc_id.clone()), ());
            }
        }
        let map = self.panes.lock().expect("panes map lock");
        let mut out = Vec::new();
        for pane in map.values() {
            if let Ok(g) = pane.lock() {
                let pane_matches = match pane_name {
                    Some(name) => g.info.name == name,
                    None => g.info.kind == PaneKind::Runner,
                };
                if pane_matches
                    && wanted_keys
                        .contains_key(&(g.info.deployment_key(), g.info.service_id.clone()))
                {
                    out.push(g.observation_snapshot());
                }
            }
        }
        out
    }

    pub fn pane_ids_for_run(
        &self,
        run: &RunRecord,
        services: &[String],
        pane_name: Option<&str>,
    ) -> BTreeSet<String> {
        let svc_filter: BTreeSet<&str> = services.iter().map(String::as_str).collect();
        let mut wanted_keys: BTreeMap<(runtree_protocol::DeploymentKey, String), ()> =
            BTreeMap::new();
        for svc_id in run.selections.keys() {
            if !svc_filter.is_empty() && !svc_filter.contains(svc_id.as_str()) {
                continue;
            }
            if run
                .origins
                .get(svc_id)
                .is_some_and(|o| *o != ServiceOrigin::Runtree)
            {
                continue;
            }
            if let Some(svc_key) = run.try_service_key(svc_id) {
                wanted_keys.insert((svc_key, svc_id.clone()), ());
            }
        }
        let map = self.panes.lock().expect("panes map lock");
        let mut out = BTreeSet::new();
        for pane in map.values() {
            if let Ok(g) = pane.lock() {
                let pane_matches = match pane_name {
                    Some(name) => g.info.name == name,
                    None => g.info.kind == PaneKind::Runner,
                };
                if pane_matches
                    && wanted_keys
                        .contains_key(&(g.info.deployment_key(), g.info.service_id.clone()))
                {
                    out.insert(g.info.pane_id.clone());
                }
            }
        }
        out
    }

    pub fn snapshot_observations_for_service_panes(
        &self,
        service_panes: &[(String, String)],
    ) -> Vec<PaneObservationSnapshot> {
        let wanted: BTreeSet<&str> = service_panes.iter().map(|(_, pid)| pid.as_str()).collect();
        let map = self.panes.lock().expect("panes map lock");
        let mut out = Vec::new();
        for pane in map.values() {
            if let Ok(g) = pane.lock()
                && wanted.contains(g.info.pane_id.as_str())
            {
                out.push(g.observation_snapshot());
            }
        }
        out
    }

    pub(crate) fn follow_logs(
        &self,
        pane_id: &str,
        lines: usize,
    ) -> RuntreeResult<(PaneSnapshot, LogStream)> {
        let pane = self
            .panes
            .lock()
            .expect("panes map lock")
            .get(pane_id)
            .cloned()
            .ok_or_else(|| {
                RuntreeError::new(
                    "PANE_NOT_FOUND",
                    format!("Pane \"{pane_id}\" not found"),
                    ExitCode::NotFound,
                )
            })?;
        let guard = pane.lock().expect("pane lock");
        let mut stream = LogStream::new(
            guard.sensitive.clone(),
            guard.replay_ring.len() == guard.max_replay_bytes,
            guard.seq,
        );
        let pane = guard.info.clone();
        let bytes = guard.replay_bytes();
        drop(guard);
        let rendered = stream.lines(&bytes, !pane.running);
        let start = rendered
            .match_indices('\n')
            .rev()
            .nth(lines)
            .map_or(0, |(i, _)| i + 1);
        let snapshot = PaneSnapshot {
            pane,
            replay_b64: B64.encode(&rendered[start..]),
            seq: stream.seq,
        };
        Ok((snapshot, stream))
    }

    pub fn snapshot_pane(&self, pane_id: &str) -> RuntreeResult<PaneSnapshot> {
        let pane_arc = {
            let map = self.panes.lock().expect("panes map lock");
            map.get(pane_id).cloned()
        }
        .ok_or_else(|| {
            RuntreeError::new(
                "PANE_NOT_FOUND",
                format!("Pane \"{pane_id}\" not found"),
                ExitCode::NotFound,
            )
        })?;

        let guard = pane_arc.lock().expect("pane lock");
        Ok(guard.snapshot())
    }
}

async fn execute_teardown_hooks(
    observation: &Arc<ObservationStore>,
    deployment: &runtree_protocol::DeploymentKey,
    service_id: &str,
    phase: &str,
    hooks: Vec<runtree_protocol::TeardownHookSpec>,
    deadline: Option<tokio::time::Instant>,
) {
    for mut spec in hooks {
        // Rehydrate provenance-only sensitive values stripped by `#[serde(skip)]` over RPC.
        spec.task.sensitive = spec.sensitive.clone();
        let task_id = spec.task.id.clone();
        let hook_budget = if let Some(dl) = deadline {
            let remaining = dl.saturating_duration_since(tokio::time::Instant::now());
            if remaining < Duration::from_millis(50) {
                observation.record_lifecycle(
                    deployment,
                    Some(service_id.to_string()),
                    None,
                    format!("{phase}-skipped"),
                    None,
                    Some(format!("task={task_id}: shutdown timeout budget exhausted")),
                );
                break;
            }
            let remaining_ms = (remaining.as_millis() as u64).max(1);
            spec.task.timeout_ms = spec.task.timeout_ms.min(remaining_ms);
            Some(remaining)
        } else {
            None
        };
        observation.record_lifecycle(
            deployment,
            Some(service_id.to_string()),
            None,
            format!("{phase}-started"),
            None,
            Some(format!("task={task_id}")),
        );
        let res = match hook_budget {
            Some(budget) => match tokio::time::timeout(
                budget.saturating_add(Duration::from_millis(100)),
                crate::orchestrator::execute_task(&spec.task),
            )
            .await
            {
                Ok(inner) => inner,
                Err(_) => Err(RuntreeError::new(
                    "TEARDOWN_HOOK_TIMEOUT",
                    format!(
                        "Teardown hook `{task_id}` exceeded bounded shutdown budget ({}ms)",
                        budget.as_millis()
                    ),
                    ExitCode::ReadyTimeout,
                )),
            },
            None => crate::orchestrator::execute_task(&spec.task).await,
        };
        if let Err(err) = res {
            let redacted = spec.sensitive.redact_error(err);
            let detail = format!("task={task_id}: {}", redacted.message);
            observation.record_lifecycle(
                deployment,
                Some(service_id.to_string()),
                None,
                format!("{phase}-failed"),
                None,
                Some(spec.sensitive.redact(&detail)),
            );
        }
    }
}

fn to_valid_pid(pid: u32) -> Option<Pid> {
    let raw = i32::try_from(pid).ok()?;
    (raw > 1).then(|| Pid::from_raw(raw))
}

fn tokio_deadline_ms(ms: u64) -> tokio::time::Instant {
    const MAX_MS: u64 = 365 * 24 * 60 * 60 * 1_000;
    tokio::time::Instant::now()
        .checked_add(Duration::from_millis(ms.min(MAX_MS)))
        .unwrap_or_else(tokio::time::Instant::now)
}

fn pid_is_alive(pid: u32) -> bool {
    let Some(p) = to_valid_pid(pid) else {
        return false;
    };
    match kill(p, None) {
        Ok(()) => true,
        Err(nix::errno::Errno::EPERM) => true,
        Err(_) => false,
    }
}

fn pgid_has_members(pgid: u32) -> bool {
    let Some(pg) = to_valid_pid(pgid) else {
        return false;
    };
    match killpg(pg, None) {
        Ok(()) => true,
        Err(nix::errno::Errno::EPERM) => true,
        Err(_) => false,
    }
}

fn signal_process_tree(root_pid: u32, tracked_pids: &BTreeSet<u32>, sig: Signal) {
    let my_pid = std::process::id();
    let my_pgid = getpgrp().as_raw().max(0) as u32;

    if root_pid != my_pid
        && root_pid != my_pgid
        && let Some(pg) = to_valid_pid(root_pid)
    {
        let _ = killpg(pg, sig);
    }

    let mut distinct_pgids: BTreeSet<u32> = BTreeSet::new();
    for &p in tracked_pids {
        if p == my_pid {
            continue;
        }
        let Some(pid_raw) = to_valid_pid(p) else {
            continue;
        };
        if let Ok(pg) = getpgid(Some(pid_raw)) {
            let pg_u32 = pg.as_raw().max(0) as u32;
            if pg_u32 > 1 && pg_u32 != my_pgid && pg_u32 != root_pid {
                distinct_pgids.insert(pg_u32);
            }
        }
        let _ = kill(pid_raw, sig);
    }
    for pg in distinct_pgids {
        if let Some(pg_raw) = to_valid_pid(pg) {
            let _ = killpg(pg_raw, sig);
        }
    }
}

fn stop_process_group_graceful_sync(old_pid: u32, stop_signal: StopSignal, stop_timeout_ms: u64) {
    let my_pid = std::process::id();
    let my_pgid = getpgrp().as_raw().max(0) as u32;
    if old_pid <= 1 || old_pid == my_pid || old_pid == my_pgid || to_valid_pid(old_pid).is_none() {
        return;
    }
    let root_alive = pid_is_alive(old_pid);
    if !pgid_has_members(old_pid) && !root_alive {
        return;
    }
    let mut tracked = if root_alive {
        let mut set = SystemProcessSnapshot::capture_descendants(&[old_pid]);
        set.insert(old_pid);
        set
    } else {
        BTreeSet::new()
    };
    tracked.remove(&my_pid);
    tracked.remove(&0);
    tracked.remove(&1);

    let still_alive =
        |set: &BTreeSet<u32>| pgid_has_members(old_pid) || set.iter().any(|&p| pid_is_alive(p));

    let first_sig = match stop_signal {
        StopSignal::SIGINT => Signal::SIGINT,
        StopSignal::SIGTERM => Signal::SIGTERM,
    };
    signal_process_tree(old_pid, &tracked, first_sig);
    let deadline = Instant::now()
        .checked_add(Duration::from_millis(stop_timeout_ms.clamp(250, 15_000)))
        .unwrap_or_else(Instant::now);
    while Instant::now() < deadline && still_alive(&tracked) {
        std::thread::sleep(Duration::from_millis(25));
    }
    if still_alive(&tracked) {
        signal_process_tree(old_pid, &tracked, Signal::SIGKILL);
    }
}

/// Cleans up surviving orphan members in a process group whose leader `old_pgid` has ALREADY been
/// reaped by `wait_exit_code()`. Uses `killpg(old_pgid, ...)` ONLY — never probes or signals
/// `old_pgid` as an individual PID, preventing collateral kills if the OS recycles that PID.
fn cleanup_reaped_pgid_sync(old_pgid: u32) {
    let my_pid = std::process::id();
    let my_pgid = getpgrp().as_raw().max(0) as u32;
    if old_pgid == my_pid || old_pgid == my_pgid {
        return;
    }
    let Some(pg) = to_valid_pid(old_pgid) else {
        return;
    };
    if !pgid_has_members(old_pgid) {
        return;
    }
    let _ = killpg(pg, Signal::SIGTERM);
    let deadline = Instant::now()
        .checked_add(Duration::from_millis(250))
        .unwrap_or_else(Instant::now);
    while Instant::now() < deadline && pgid_has_members(old_pgid) {
        std::thread::sleep(Duration::from_millis(25));
    }
    if pgid_has_members(old_pgid) {
        let _ = killpg(pg, Signal::SIGKILL);
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn is_root_unreaped(pane_arc: &Arc<Mutex<ManagedPane>>) -> bool {
    pane_arc
        .lock()
        .map(|g| g.info.running && !g.restarting)
        .unwrap_or(false)
}

fn tree_still_alive(
    pane_arc: &Arc<Mutex<ManagedPane>>,
    root_pid: u32,
    tracked_pids: &BTreeSet<u32>,
) -> bool {
    if is_root_unreaped(pane_arc) {
        return true;
    }
    if pgid_has_members(root_pid) {
        return true;
    }
    tracked_pids
        .iter()
        .any(|&p| p != root_pid && pid_is_alive(p))
}

type PaneMap = Arc<Mutex<HashMap<String, Arc<Mutex<ManagedPane>>>>>;

async fn stop_and_remove_pane_inner(
    panes: &PaneMap,
    proxy: &Arc<ProxyManager>,
    events_tx: &broadcast::Sender<RpcPushEvent>,
    lifecycle_tx: Option<&tokio::sync::mpsc::Sender<RunnerLifecycleEvent>>,
    pane_id: &str,
    force: bool,
    timeout_override_ms: Option<u64>,
) -> RuntreeResult<()> {
    let pane_arc = {
        let map = panes.lock().unwrap_or_else(|e| e.into_inner());
        map.get(pane_id).cloned()
    };
    let Some(pane_arc) = pane_arc else {
        return Ok(());
    };

    let (pid_opt, stop_signal, stop_timeout_ms, was_running, kind, deployment, service_id) = {
        let mut g = pane_arc.lock().unwrap_or_else(|e| e.into_inner());
        // Prevent crash auto-restart loop & health monitor from firing while stopping intentionally
        g.stop_requested.store(true, Ordering::SeqCst);
        if let Some(h) = g.health_task.take() {
            h.abort();
        }
        (
            g.info.pid,
            g.stop_signal,
            g.stop_timeout_ms,
            g.info.running && !g.restarting,
            g.info.kind,
            g.info.deployment_key(),
            g.info.service_id.clone(),
        )
    };

    if kind == PaneKind::Runner {
        proxy.remove_route_by_pane(pane_id);
        let _ = events_tx.send(RpcPushEvent::RoutesChanged);
        if let Some(ltx) = lifecycle_tx {
            let _ = ltx.try_send(RunnerLifecycleEvent {
                deployment,
                service_id,
                reason: "service-exited",
            });
        }
    }

    if let Some(pid) = pid_opt
        && to_valid_pid(pid).is_some()
        && (was_running || pgid_has_members(pid))
    {
        let my_pid = std::process::id();
        // Only snapshot descendants & track `pid` as an individual process if our direct child
        // was still un-reaped (`was_running`); otherwise `pid` may already be recycled by the OS
        // and we must only signal orphan members of the process group via `killpg`.
        let mut tracked: BTreeSet<u32> = if was_running {
            let mut set = tokio::task::spawn_blocking(move || {
                SystemProcessSnapshot::capture_descendants(&[pid])
            })
            .await
            .unwrap_or_default();
            set.insert(pid);
            set
        } else {
            BTreeSet::new()
        };
        tracked.remove(&my_pid);
        tracked.remove(&0);
        tracked.remove(&1);

        if force {
            signal_process_tree(pid, &tracked, Signal::SIGKILL);
            let wait_ms = timeout_override_ms.map(|m| m.min(200)).unwrap_or(200);
            let deadline = tokio_deadline_ms(wait_ms);
            while tokio::time::Instant::now() < deadline
                && tree_still_alive(&pane_arc, pid, &tracked)
            {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        } else if kind == PaneKind::Shell {
            // Interactive shells (`zsh`/`bash`) ignore SIGTERM and SIGINT by POSIX design.
            // Sending SIGHUP terminates an idle debug shell in <5ms instead of burning a 3.4s timeout.
            signal_process_tree(pid, &tracked, Signal::SIGHUP);
            let hup_wait_ms = timeout_override_ms
                .map(|m| ((m.saturating_mul(2)) / 3).clamp(50, 500))
                .unwrap_or(500);
            let deadline = tokio_deadline_ms(hup_wait_ms);
            while tokio::time::Instant::now() < deadline
                && tree_still_alive(&pane_arc, pid, &tracked)
            {
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            if tree_still_alive(&pane_arc, pid, &tracked) {
                if is_root_unreaped(&pane_arc) {
                    if let Ok(extra) = tokio::task::spawn_blocking(move || {
                        SystemProcessSnapshot::capture_descendants(&[pid])
                    })
                    .await
                    {
                        for p in extra {
                            if p > 1 && p != my_pid {
                                tracked.insert(p);
                            }
                        }
                    }
                } else {
                    tracked.remove(&pid);
                }
                signal_process_tree(pid, &tracked, Signal::SIGKILL);
                let kill_wait_ms = timeout_override_ms
                    .map(|m| m.saturating_sub(hup_wait_ms).clamp(50, 150))
                    .unwrap_or(150);
                let kill_deadline = tokio_deadline_ms(kill_wait_ms);
                while tokio::time::Instant::now() < kill_deadline
                    && tree_still_alive(&pane_arc, pid, &tracked)
                {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            }
        } else {
            let first_sig = match stop_signal {
                StopSignal::SIGINT => Signal::SIGINT,
                StopSignal::SIGTERM => Signal::SIGTERM,
            };
            let (grace_wait_ms, term_wait_ms, kill_wait_ms) = match timeout_override_ms {
                Some(budget_ms) => {
                    let kill_ms = (budget_ms / 5).clamp(50, 200);
                    if first_sig != Signal::SIGTERM {
                        let term_ms = (budget_ms / 4).clamp(50, 400);
                        let grace_ms = budget_ms
                            .saturating_sub(term_ms.saturating_add(kill_ms))
                            .min(stop_timeout_ms.min(15_000));
                        (grace_ms, term_ms, kill_ms)
                    } else {
                        let grace_ms = budget_ms
                            .saturating_sub(kill_ms)
                            .min(stop_timeout_ms.min(15_000));
                        (grace_ms, 0, kill_ms)
                    }
                }
                None => (stop_timeout_ms.min(15_000), 400, 200),
            };
            signal_process_tree(pid, &tracked, first_sig);

            if grace_wait_ms > 0 {
                let deadline = tokio_deadline_ms(grace_wait_ms);
                while tokio::time::Instant::now() < deadline
                    && tree_still_alive(&pane_arc, pid, &tracked)
                {
                    tokio::time::sleep(Duration::from_millis(40)).await;
                }
            }

            if term_wait_ms > 0 && tree_still_alive(&pane_arc, pid, &tracked) {
                if is_root_unreaped(&pane_arc) {
                    if let Ok(extra) = tokio::task::spawn_blocking(move || {
                        SystemProcessSnapshot::capture_descendants(&[pid])
                    })
                    .await
                    {
                        for p in extra {
                            if p > 1 && p != my_pid {
                                tracked.insert(p);
                            }
                        }
                    }
                } else {
                    tracked.remove(&pid);
                }
                signal_process_tree(pid, &tracked, Signal::SIGTERM);
                let term_deadline = tokio_deadline_ms(term_wait_ms);
                while tokio::time::Instant::now() < term_deadline
                    && tree_still_alive(&pane_arc, pid, &tracked)
                {
                    tokio::time::sleep(Duration::from_millis(40)).await;
                }
            }
            if tree_still_alive(&pane_arc, pid, &tracked) {
                if is_root_unreaped(&pane_arc) {
                    if let Ok(extra) = tokio::task::spawn_blocking(move || {
                        SystemProcessSnapshot::capture_descendants(&[pid])
                    })
                    .await
                    {
                        for p in extra {
                            if p > 1 && p != my_pid {
                                tracked.insert(p);
                            }
                        }
                    }
                } else {
                    tracked.remove(&pid);
                }
                signal_process_tree(pid, &tracked, Signal::SIGKILL);
                let kill_deadline = tokio_deadline_ms(kill_wait_ms);
                while tokio::time::Instant::now() < kill_deadline
                    && tree_still_alive(&pane_arc, pid, &tracked)
                {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            }
        }
    }

    // Explicitly close PTY master/writer FDs so reader threads exit cleanly with zero leaked FDs/RAM
    {
        let mut g = pane_arc.lock().unwrap_or_else(|e| e.into_inner());
        g.master = None;
        g.writer = None;
    }

    {
        let mut map = panes.lock().unwrap_or_else(|e| e.into_inner());
        map.remove(pane_id);
    }
    let _ = events_tx.send(RpcPushEvent::PaneRemoved {
        pane_id: pane_id.to_string(),
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use runtree_protocol::{RestartPolicy, SensitiveValues, ServiceScope, StopSignal};

    #[tokio::test]
    async fn lifecycle_channel_emits_runner_exit_with_zero_broadcast_receivers() {
        let (events_tx, _) = broadcast::channel(16);
        assert_eq!(events_tx.receiver_count(), 0);
        let (lifecycle_tx, mut lifecycle_rx) = tokio::sync::mpsc::channel(16);
        let proxy = Arc::new(ProxyManager::new());
        let pty = PtyManager::new(proxy, events_tx.clone()).with_lifecycle_tx(lifecycle_tx);

        let temp = std::env::temp_dir().to_string_lossy().into_owned();
        let resp = pty
            .start_service(StartServiceRequest {
                deployment_id: "dep-1".into(),
                repo_root: temp.clone(),
                worktree_slug: "main".into(),
                worktree_path: temp.clone(),
                env_name: "svc=local".into(),
                service_id: "svc".into(),
                scope: ServiceScope::Run,
                cwd: temp,
                command: "/bin/sh -c 'exit 0'".into(),
                caller_path: std::env::var("PATH").ok(),
                caller_env: BTreeMap::new(),
                env: BTreeMap::new(),
                sensitive: SensitiveValues::default(),
                stop_signal: StopSignal::SIGTERM,
                stop_timeout_ms: 1000,
                restart: RestartPolicy::Never,
                max_restarts: 0,
                route: None,
                allocated_ports: BTreeMap::new(),
                splits: vec![],
                health: None,
                stdio: runtree_protocol::StdioMode::Auto,
                limits: None,
                before_stop: vec![],
                after_stop: vec![],
                cols: 80,
                rows: 24,
            })
            .await
            .expect("start_service");

        assert_eq!(events_tx.receiver_count(), 0);
        let ev = tokio::time::timeout(Duration::from_secs(5), lifecycle_rx.recv())
            .await
            .expect("lifecycle event timed out")
            .expect("lifecycle channel closed");
        assert_eq!(ev.service_id, "svc");
        assert_eq!(ev.reason, "service-exited");
        assert_eq!(events_tx.receiver_count(), 0);
        for pane in resp.panes {
            let _ = pty.stop_and_remove_pane(&pane.pane_id, true).await;
        }
    }

    #[test]
    fn openpty_retries_only_enxio_errors_and_handles_portable_pty_format() {
        let enxio_io = std::io::Error::from_raw_os_error(nix::errno::Errno::ENXIO as i32);
        assert!(is_openpty_enxio(&enxio_io));

        let portable_enxio = std::io::Error::other(format!("failed to openpty: {enxio_io:?}"));
        assert!(is_openpty_enxio(&portable_enxio));

        let eacces_io = std::io::Error::from_raw_os_error(nix::errno::Errno::EACCES as i32);
        assert!(!is_openpty_enxio(&eacces_io));
        let portable_eacces = std::io::Error::other(format!("failed to openpty: {eacces_io:?}"));
        assert!(!is_openpty_enxio(&portable_eacces));

        // Transient ENXIO recovers with expected backoff delays.
        let mut calls = 0;
        let mut sleeps = Vec::new();
        let ok = retry_openpty(
            || {
                calls += 1;
                if calls < 3 {
                    let raw = std::io::Error::from_raw_os_error(nix::errno::Errno::ENXIO as i32);
                    Err(std::io::Error::other(format!("failed to openpty: {raw:?}")))
                } else {
                    Ok("pty-pair")
                }
            },
            |e| is_openpty_enxio(e),
            |d| sleeps.push(d),
        )
        .expect("transient ENXIO should succeed on retry");
        assert_eq!(ok, "pty-pair");
        assert_eq!(calls, 3);
        assert_eq!(
            sleeps,
            vec![Duration::from_millis(5), Duration::from_millis(10)]
        );

        // Non-ENXIO errors fail immediately with zero sleeps.
        let mut non_enxio_calls = 0;
        let mut non_enxio_sleeps = Vec::new();
        let err = retry_openpty(
            || -> Result<(), std::io::Error> {
                non_enxio_calls += 1;
                Err(std::io::Error::from_raw_os_error(
                    nix::errno::Errno::EACCES as i32,
                ))
            },
            |e| is_openpty_enxio(e),
            |d| non_enxio_sleeps.push(d),
        )
        .unwrap_err();
        assert_eq!(err.raw_os_error(), Some(nix::errno::Errno::EACCES as i32));
        assert_eq!(non_enxio_calls, 1);
        assert!(non_enxio_sleeps.is_empty());

        // Exhausted ENXIO stops after the bounded backoff table and returns the final error.
        let mut exhausted_calls = 0;
        let mut exhausted_sleeps = Vec::new();
        let exhausted = retry_openpty(
            || -> Result<(), std::io::Error> {
                exhausted_calls += 1;
                Err(std::io::Error::from_raw_os_error(
                    nix::errno::Errno::ENXIO as i32,
                ))
            },
            |e| is_openpty_enxio(e),
            |d| exhausted_sleeps.push(d),
        )
        .unwrap_err();
        assert_eq!(
            exhausted.raw_os_error(),
            Some(nix::errno::Errno::ENXIO as i32)
        );
        assert_eq!(exhausted_calls, OPENPTY_ENXIO_BACKOFF_MS.len() + 1);
        assert_eq!(exhausted_sleeps.len(), OPENPTY_ENXIO_BACKOFF_MS.len());
    }

    #[tokio::test]
    async fn start_service_reports_named_port_conflict_hint_against_pane_and_wildcard_listener() {
        use std::net::{Ipv4Addr, TcpListener};

        let (events_tx, _) = broadcast::channel(16);
        let proxy = Arc::new(ProxyManager::new());
        let pty = PtyManager::new(proxy, events_tx);
        let temp = std::env::temp_dir().to_string_lossy().into_owned();

        // 1. External wildcard listener conflict on named port `broker` references `ports.broker`.
        let ext = TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)).unwrap();
        let ext_port = ext.local_addr().unwrap().port();
        let err = pty
            .start_service(StartServiceRequest {
                deployment_id: "dep-ext".into(),
                repo_root: temp.clone(),
                worktree_slug: "main".into(),
                worktree_path: temp.clone(),
                env_name: "svc=local".into(),
                service_id: "svc".into(),
                scope: ServiceScope::Run,
                cwd: temp.clone(),
                command: "/bin/sh -c 'sleep 30'".into(),
                caller_path: std::env::var("PATH").ok(),
                caller_env: BTreeMap::new(),
                env: BTreeMap::new(),
                sensitive: SensitiveValues::default(),
                stop_signal: StopSignal::SIGTERM,
                stop_timeout_ms: 1000,
                restart: RestartPolicy::Never,
                max_restarts: 0,
                route: None,
                allocated_ports: BTreeMap::from([("broker".into(), ext_port)]),
                splits: vec![],
                health: None,
                stdio: runtree_protocol::StdioMode::Auto,
                limits: None,
                before_stop: vec![],
                after_stop: vec![],
                cols: 80,
                rows: 24,
            })
            .await
            .unwrap_err();
        assert_eq!(err.code, "PORT_IN_USE");
        let hint = err.hint.as_deref().unwrap_or_default();
        assert!(hint.contains("ports.broker"), "{hint}");
        assert!(!hint.contains("route.appPort"), "{hint}");
        drop(ext);

        // 2. Active daemon pane holding named port `grpc` triggers `ports.grpc` hint for second worktree.
        let free = crate::tests::ephemeral_port();
        let first = pty
            .start_service(StartServiceRequest {
                deployment_id: "dep-1".into(),
                repo_root: temp.clone(),
                worktree_slug: "main".into(),
                worktree_path: format!("{temp}/wt-1"),
                env_name: "svc=local".into(),
                service_id: "svc".into(),
                scope: ServiceScope::Run,
                cwd: temp.clone(),
                command: "/bin/sh -c 'sleep 30'".into(),
                caller_path: std::env::var("PATH").ok(),
                caller_env: BTreeMap::new(),
                env: BTreeMap::new(),
                sensitive: SensitiveValues::default(),
                stop_signal: StopSignal::SIGTERM,
                stop_timeout_ms: 1000,
                restart: RestartPolicy::Never,
                max_restarts: 0,
                route: None,
                allocated_ports: BTreeMap::from([("grpc".into(), free)]),
                splits: vec![],
                health: None,
                stdio: runtree_protocol::StdioMode::Auto,
                limits: None,
                before_stop: vec![],
                after_stop: vec![],
                cols: 80,
                rows: 24,
            })
            .await
            .expect("first service should start");

        let second_err = pty
            .start_service(StartServiceRequest {
                deployment_id: "dep-2".into(),
                repo_root: temp.clone(),
                worktree_slug: "feat".into(),
                worktree_path: format!("{temp}/wt-2"),
                env_name: "svc=local".into(),
                service_id: "svc".into(),
                scope: ServiceScope::Run,
                cwd: temp.clone(),
                command: "/bin/sh -c 'sleep 30'".into(),
                caller_path: std::env::var("PATH").ok(),
                caller_env: BTreeMap::new(),
                env: BTreeMap::new(),
                sensitive: SensitiveValues::default(),
                stop_signal: StopSignal::SIGTERM,
                stop_timeout_ms: 1000,
                restart: RestartPolicy::Never,
                max_restarts: 0,
                route: None,
                allocated_ports: BTreeMap::from([("grpc".into(), free)]),
                splits: vec![],
                health: None,
                stdio: runtree_protocol::StdioMode::Auto,
                limits: None,
                before_stop: vec![],
                after_stop: vec![],
                cols: 80,
                rows: 24,
            })
            .await
            .unwrap_err();
        assert_eq!(second_err.code, "PORT_IN_USE");
        let second_hint = second_err.hint.as_deref().unwrap_or_default();
        assert!(second_hint.contains("ports.grpc"), "{second_hint}");
        assert!(!second_hint.contains("route.appPort"), "{second_hint}");

        for pane in first.panes {
            let _ = pty.stop_and_remove_pane(&pane.pane_id, true).await;
        }
    }

    #[test]
    fn caller_path_fingerprint_normalizes_duplicates_and_respects_order_and_explicit_env_path() {
        use std::os::unix::fs::PermissionsExt;

        assert_eq!(
            normalize_path_for_fingerprint("/a:/b:/a/:/c::/b"),
            vec!["/a", "/b", "/c"]
        );
        assert_eq!(
            normalize_path_for_fingerprint("/:/usr/bin/"),
            vec!["/", "/usr/bin"]
        );

        let tmp = tempfile::TempDir::new().unwrap();
        let shims = tmp.path().join("shims");
        let custom = tmp.path().join("custom");
        let bin_dir = tmp.path().join("bin");
        let shadow_dir = tmp.path().join("shadow");
        let empty_dir = tmp.path().join("empty");
        for dir in [&shims, &custom, &bin_dir, &shadow_dir, &empty_dir] {
            std::fs::create_dir_all(dir).unwrap();
        }
        let missing = tmp.path().join("does-not-exist");

        for dir in [&bin_dir, &shadow_dir] {
            let tool = dir.join("my-tool");
            std::fs::write(&tool, "#!/bin/sh\nexit 0\n").unwrap();
            std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
        }

        let make = |command: &str, caller_path: Option<&str>, env_path: Option<&str>| {
            let mut env = BTreeMap::new();
            if let Some(ep) = env_path {
                env.insert("PATH".into(), ep.into());
            }
            launch_fingerprint(&StartServiceRequest {
                deployment_id: "d".into(),
                repo_root: tmp.path().to_string_lossy().into_owned(),
                worktree_slug: "main".into(),
                worktree_path: tmp.path().to_string_lossy().into_owned(),
                env_name: "svc=local".into(),
                service_id: "svc".into(),
                scope: ServiceScope::Repository,
                cwd: tmp.path().to_string_lossy().into_owned(),
                command: command.into(),
                caller_path: caller_path.map(str::to_owned),
                caller_env: BTreeMap::new(),
                env,
                sensitive: SensitiveValues::default(),
                stop_signal: StopSignal::SIGTERM,
                stop_timeout_ms: 1000,
                restart: RestartPolicy::Never,
                max_restarts: 0,
                route: None,
                allocated_ports: BTreeMap::new(),
                splits: vec![],
                health: None,
                stdio: runtree_protocol::StdioMode::Auto,
                limits: None,
                before_stop: vec![],
                after_stop: vec![],
                cols: 80,
                rows: 24,
            })
        };

        let p_base = format!("{}:{}", shims.display(), bin_dir.display());
        let p_dup_and_missing = format!(
            "{}/:{}:{}:{}:",
            shims.display(),
            missing.display(),
            bin_dir.display(),
            shims.display()
        );
        let p_reordered = format!("{}:{}", bin_dir.display(), shims.display());
        let p_custom = format!("{}:{p_base}", custom.display());

        // Re-prepended duplicate prefix, trailing slash, and non-existent dirs normalize identically.
        assert_eq!(
            make("./svc", Some(&p_base), None)["callerPath"],
            make("./svc", Some(&p_dup_and_missing), None)["callerPath"]
        );
        // Reordered or added existing directory changes the fingerprint for scripts/shell commands.
        assert_ne!(
            make("./svc", Some(&p_base), None)["callerPath"],
            make("./svc", Some(&p_reordered), None)["callerPath"]
        );
        assert_ne!(
            make("./svc", Some(&p_base), None)["callerPath"],
            make("./svc", Some(&p_custom), None)["callerPath"]
        );
        // Direct bare-name binary resolves through PATH: unrelated existing dir does not conflict,
        // while a shadowing binary or removing the binary's directory does conflict.
        let p_direct_base = format!("{}", bin_dir.display());
        let p_direct_unrelated = format!("{}:{}", empty_dir.display(), bin_dir.display());
        let p_direct_shadow = format!("{}:{}", shadow_dir.display(), bin_dir.display());
        let p_direct_missing = format!("{}", empty_dir.display());
        assert_eq!(
            make("my-tool --flag", Some(&p_direct_base), None)["callerPath"],
            make("my-tool --flag", Some(&p_direct_unrelated), None)["callerPath"]
        );
        assert_ne!(
            make("my-tool --flag", Some(&p_direct_base), None)["callerPath"],
            make("my-tool --flag", Some(&p_direct_shadow), None)["callerPath"]
        );
        assert_ne!(
            make("my-tool --flag", Some(&p_direct_base), None)["callerPath"],
            make("my-tool --flag", Some(&p_direct_missing), None)["callerPath"]
        );
        // Explicit `env.PATH` makes caller_path irrelevant.
        assert_eq!(
            make("./svc", Some(&p_base), Some("/fixed"))["callerPath"],
            make("./svc", Some(&p_custom), Some("/fixed"))["callerPath"]
        );
    }

    #[tokio::test]
    async fn send_input_does_not_deadlock_pane_management_when_stdin_buffer_fills() {
        let tmp = tempfile::TempDir::new().unwrap();
        let proxy = Arc::new(ProxyManager::new());
        let (tx, _rx) = broadcast::channel(64);
        let mgr = Arc::new(PtyManager::new(proxy, tx));
        let started = mgr
            .start_service(StartServiceRequest {
                deployment_id: "dep-pty-deadlock".into(),
                repo_root: tmp.path().to_string_lossy().into_owned(),
                worktree_slug: "main".into(),
                worktree_path: tmp.path().to_string_lossy().into_owned(),
                env_name: "svc=local".into(),
                service_id: "svc".into(),
                scope: ServiceScope::Run,
                cwd: tmp.path().to_string_lossy().into_owned(),
                command: "sleep 30".into(),
                caller_path: None,
                caller_env: BTreeMap::new(),
                env: BTreeMap::new(),
                sensitive: SensitiveValues::default(),
                stop_signal: StopSignal::SIGTERM,
                stop_timeout_ms: 1000,
                restart: RestartPolicy::Never,
                max_restarts: 0,
                route: None,
                allocated_ports: BTreeMap::new(),
                splits: vec![],
                health: None,
                stdio: runtree_protocol::StdioMode::Auto,
                limits: None,
                before_stop: vec![],
                after_stop: vec![],
                cols: 80,
                rows: 24,
            })
            .await
            .expect("service starts");

        // Flood a non-reading child's PTY stdin (> 64 KiB exceeds the macOS/Linux line discipline
        // buffer and blocks `write_all`). Pane management and teardown must still proceed promptly.
        let mgr_writer = Arc::clone(&mgr);
        let pane_id = started.runner_pane_id.clone();
        let flood_payload = B64.encode(vec![b'x'; 128 * 1024]);
        let write_task =
            tokio::spawn(
                async move { mgr_writer.send_input_async(&pane_id, &flood_payload).await },
            );

        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!mgr.list_panes().is_empty());

        tokio::time::timeout(
            Duration::from_secs(5),
            mgr.stop_and_remove_pane(&started.runner_pane_id, true),
        )
        .await
        .expect("stop_and_remove_pane must not deadlock on blocked PTY writer")
        .expect("stop succeeds");

        // Once the child exits and closes the slave PTY, the blocked write task unblocks cleanly.
        let _ = tokio::time::timeout(Duration::from_secs(5), write_task)
            .await
            .expect("blocked send_input_async task must unblock after pane teardown");
    }

    #[test]
    fn pty_unavailable_clock_jump_no_color_and_pipe_crlf_helpers_work() {
        let eperm = std::io::Error::from_raw_os_error(nix::errno::Errno::EPERM as i32);
        assert!(is_pty_unavailable_err(&eperm));
        let enospc = std::io::Error::from_raw_os_error(nix::errno::Errno::ENOSPC as i32);
        assert!(is_pty_unavailable_err(&enospc));
        let erofs = std::io::Error::from_raw_os_error(nix::errno::Errno::EROFS as i32);
        assert!(is_pty_unavailable_err(&erofs));
        let formatted = std::io::Error::other(format!(
            "failed to openpty: Os {{ code: {}, kind: NotFound }}",
            nix::errno::Errno::ENOENT as i32
        ));
        assert!(is_pty_unavailable_err(&formatted));
        let einval = std::io::Error::from_raw_os_error(nix::errno::Errno::EINVAL as i32);
        assert!(!is_pty_unavailable_err(&einval));
        let emfile = std::io::Error::from_raw_os_error(nix::errno::Errno::EMFILE as i32);
        assert!(!is_pty_unavailable_err(&emfile));

        // Health monitor wall-vs-monotonic clock jump grace:
        // Slow probes advance wall and monotonic clocks together (not a sleep jump).
        assert!(!is_health_clock_jump(
            Duration::from_secs(65),
            Duration::from_secs(65),
            Duration::from_secs(5),
        ));
        // Host sleep / VM pause advances wall clock while monotonic clock stays frozen.
        assert!(!is_health_clock_jump(
            Duration::from_secs(64),
            Duration::from_secs(5),
            Duration::from_secs(5),
        ));
        assert!(is_health_clock_jump(
            Duration::from_secs(66),
            Duration::from_secs(5),
            Duration::from_secs(5),
        ));
        assert!(!is_health_clock_jump(
            Duration::from_secs(120),
            Duration::from_secs(30),
            Duration::from_secs(30),
        ));
        assert!(is_health_clock_jump(
            Duration::from_secs(121),
            Duration::from_secs(30),
            Duration::from_secs(30),
        ));

        // NO_COLOR hygiene
        let empty = BTreeMap::new();
        let caller_nc = BTreeMap::from([("NO_COLOR".to_string(), "1".to_string())]);
        let env_empty_nc = BTreeMap::from([("NO_COLOR".to_string(), String::new())]);
        assert!(!has_non_empty_no_color(&empty, &empty));
        assert!(has_non_empty_no_color(&caller_nc, &empty));
        assert!(!has_non_empty_no_color(&caller_nc, &env_empty_nc));

        // Pipe CRLF normalization across chunk boundaries
        let mut prev_cr = false;
        assert_eq!(
            normalize_pipe_crlf(b"a\nb\r\nc\r", &mut prev_cr),
            b"a\r\nb\r\nc\r"
        );
        assert!(prev_cr);
        assert_eq!(normalize_pipe_crlf(b"\nd\n", &mut prev_cr), b"\nd\r\n");
    }

    #[tokio::test]
    async fn stop_service_honors_timeout_override_and_kills_stubborn_process_promptly() {
        let tmp = tempfile::TempDir::new().unwrap();
        let proxy = Arc::new(ProxyManager::new());
        let (tx, _rx) = broadcast::channel(64);
        let mgr = PtyManager::new(proxy, tx);

        // Trap SIGTERM and sleep 30s; configured stop_timeout_ms is 10_000ms,
        // but bounded timeout_override_ms = 500ms must escalate to SIGKILL well under 2s.
        let repo = tmp.path().to_string_lossy().into_owned();
        let started = mgr
            .start_service(StartServiceRequest {
                deployment_id: "dep-bounded-stop".into(),
                repo_root: repo.clone(),
                worktree_slug: "main".into(),
                worktree_path: repo.clone(),
                env_name: "stubborn=local".into(),
                service_id: "stubborn".into(),
                scope: ServiceScope::Run,
                cwd: repo.clone(),
                command: "/bin/sh -c 'trap \"\" TERM; sleep 30'".into(),
                caller_path: std::env::var("PATH").ok(),
                caller_env: BTreeMap::new(),
                env: BTreeMap::new(),
                sensitive: SensitiveValues::default(),
                stop_signal: StopSignal::SIGTERM,
                stop_timeout_ms: 10_000,
                restart: RestartPolicy::Never,
                max_restarts: 0,
                route: None,
                allocated_ports: BTreeMap::new(),
                splits: vec![],
                health: None,
                stdio: runtree_protocol::StdioMode::Pipe,
                limits: None,
                before_stop: vec![],
                after_stop: vec![],
                cols: 80,
                rows: 24,
            })
            .await
            .expect("stubborn service starts");
        let pid = started.panes[0].pid.expect("pid");
        tokio::time::sleep(Duration::from_millis(100)).await;

        let t0 = Instant::now();
        mgr.stop_service(&StopServiceRequest {
            deployment: runtree_protocol::DeploymentKey::new(
                &repo,
                "stubborn=local",
                &repo,
                ServiceScope::Run,
            ),
            service_id: "stubborn".into(),
            force: false,
            skip_hooks: false,
            timeout_override_ms: Some(500),
        })
        .await
        .expect("bounded stop succeeds");

        let elapsed = t0.elapsed();
        assert!(
            elapsed < Duration::from_millis(2_500),
            "expected bounded stop well below 10s stop_timeout_ms, took {elapsed:?}"
        );
        assert_eq!(mgr.pane_count(), 0);
        // Confirm child process was actually killed.
        assert!(
            !pid_is_alive(pid),
            "stubborn process {pid} survived SIGKILL"
        );
    }

    #[test]
    fn to_valid_pid_rejects_special_and_overflow_pids() {
        assert!(to_valid_pid(0).is_none());
        assert!(to_valid_pid(1).is_none());
        assert!(to_valid_pid(u32::MAX).is_none());
        assert!(to_valid_pid((i32::MAX as u32) + 1).is_none());
        assert_eq!(to_valid_pid(42).map(Pid::as_raw), Some(42));
        assert_eq!(
            to_valid_pid(i32::MAX as u32).map(Pid::as_raw),
            Some(i32::MAX)
        );
    }
}
