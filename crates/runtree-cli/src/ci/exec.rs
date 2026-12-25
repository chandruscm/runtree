//! Ephemeral CI command execution with redacted stdio streaming and PGID cleanup.

use std::os::unix::process::ExitStatusExt as _;
use std::path::Path;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::process::Command;

use runtree_daemon::subreaper::{signal_process_group_kill, signal_process_group_term};
use runtree_protocol::{ExitCode, ResolvedExec, RuntreeError, RuntreeResult, SensitiveValues};

use super::{ExecOutcome, SignalWatcher};

const MAX_EXEC_CAPTURE_BYTES: usize = 256 * 1024;

pub(super) struct ExecRunResult {
    pub(super) outcome: ExecOutcome,
    pub(super) signal: Option<i32>,
    pub(super) ran_to_completion: bool,
}

fn build_ci_exec_command(exec: &ResolvedExec) -> RuntreeResult<Command> {
    let mut cmd = if let Some(ref interp) = exec.shell {
        let script = if exec.command.len() == 1 {
            exec.command[0].clone()
        } else {
            exec.command.join(" ")
        };
        let parts: Vec<&str> = interp.split_whitespace().collect();
        let Some((bin, args)) = parts.split_first() else {
            return Err(RuntreeError::new(
                "INVALID_SHELL",
                "Shell interpreter cannot be empty",
                ExitCode::InvalidArgs,
            ));
        };
        let mut c = Command::new(bin);
        c.args(args);
        c.arg("-c").arg(script);
        c
    } else {
        let Some((bin, args)) = exec.command.split_first() else {
            return Err(RuntreeError::new(
                "INVALID_ARGS",
                "Command cannot be empty",
                ExitCode::InvalidArgs,
            ));
        };
        let program = Path::new(bin);
        let mut c = if program.is_relative() && bin.contains('/') {
            Command::new(Path::new(&exec.cwd).join(program))
        } else {
            Command::new(program)
        };
        c.args(args);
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
    cmd.process_group(0);
    cmd.kill_on_drop(true);
    Ok(cmd)
}

#[derive(Clone, Copy)]
enum ForwardStream {
    Stdout,
    Stderr,
}

fn push_capped_utf8(buf: &mut String, piece: &str, cap: usize) {
    if piece.is_empty() || buf.len() >= cap {
        return;
    }
    let remaining = cap - buf.len();
    if piece.len() <= remaining {
        buf.push_str(piece);
    } else {
        let mut end = remaining;
        while end > 0 && !piece.is_char_boundary(end) {
            end -= 1;
        }
        buf.push_str(&piece[..end]);
    }
}

async fn write_forwarded(target: ForwardStream, text: &str) {
    if text.is_empty() {
        return;
    }
    match target {
        ForwardStream::Stdout => {
            let mut out = tokio::io::stdout();
            let _ = out.write_all(text.as_bytes()).await;
            let _ = out.flush().await;
        }
        ForwardStream::Stderr => {
            let mut err = tokio::io::stderr();
            let _ = err.write_all(text.as_bytes()).await;
            let _ = err.flush().await;
        }
    }
}

pub(super) struct ExecChildGuard {
    child: tokio::process::Child,
    pgid: Option<u32>,
    reaped: bool,
}

impl ExecChildGuard {
    fn new(child: tokio::process::Child) -> Self {
        let pgid = child.id();
        Self {
            child,
            pgid,
            reaped: false,
        }
    }
}

impl Drop for ExecChildGuard {
    fn drop(&mut self) {
        if !self.reaped {
            if let Some(pgid) = self.pgid {
                signal_process_group_kill(pgid);
            }
            let _ = self.child.start_kill();
        }
    }
}

async fn drain_redacted_pipe<R: tokio::io::AsyncRead + Unpin>(
    mut reader: R,
    sensitive: SensitiveValues,
    forward: Option<ForwardStream>,
    captured: Arc<Mutex<String>>,
    cap: usize,
) {
    let mut redactor = sensitive.ansi_stream_redactor();
    let mut chunk = [0u8; 8192];
    loop {
        match reader.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                let scrubbed = redactor.push(&chunk[..n]);
                if let Some(target) = forward {
                    write_forwarded(target, &scrubbed).await;
                }
                let mut guard = captured.lock().unwrap_or_else(|e| e.into_inner());
                push_capped_utf8(&mut guard, &scrubbed, cap);
            }
        }
    }
    let tail = redactor.finish();
    if let Some(target) = forward {
        write_forwarded(target, &tail).await;
    }
    let mut guard = captured.lock().unwrap_or_else(|e| e.into_inner());
    push_capped_utf8(&mut guard, &tail, cap);
}

pub(super) async fn run_ci_exec_command(
    exec: &ResolvedExec,
    sensitive: &SensitiveValues,
    capture_stdio: bool,
    global_deadline: tokio::time::Instant,
    shutdown_timeout_ms: u64,
    signals: &mut SignalWatcher,
) -> ExecRunResult {
    let started = Instant::now();
    let redacted_cmd = sensitive.redact_argv(&exec.command);
    let mut cmd = match build_ci_exec_command(exec) {
        Ok(c) => c,
        Err(err) => {
            return ExecRunResult {
                outcome: ExecOutcome {
                    ran: true,
                    ok: false,
                    service: exec.service_id.clone(),
                    command: redacted_cmd,
                    exit_code: None,
                    duration_ms: 0,
                    stdout: None,
                    stderr: None,
                    error: Some(sensitive.redact(&err.message)),
                    timed_out: false,
                    signal: None,
                },
                signal: None,
                ran_to_completion: false,
            };
        }
    };

    // Always isolate stdin and pipe redacted stdout/stderr under `process_group(0)` so
    // background commands never hang on `SIGTTIN`/`SIGTTOU` and raw secrets never leak.
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            return ExecRunResult {
                outcome: ExecOutcome {
                    ran: true,
                    ok: false,
                    service: exec.service_id.clone(),
                    command: redacted_cmd,
                    exit_code: None,
                    duration_ms: started.elapsed().as_millis() as u64,
                    stdout: None,
                    stderr: None,
                    error: Some(sensitive.redact(&format!("Failed spawning command: {e}"))),
                    timed_out: false,
                    signal: None,
                },
                signal: None,
                ran_to_completion: false,
            };
        }
    };

    let mut guard = ExecChildGuard::new(child);
    let forward_stdout = (!capture_stdio).then_some(ForwardStream::Stdout);
    let forward_stderr = (!capture_stdio).then_some(ForwardStream::Stderr);
    let stdout_buf = Arc::new(Mutex::new(String::new()));
    let stderr_buf = Arc::new(Mutex::new(String::new()));

    let mut stdout_task = guard.child.stdout.take().map(|s| {
        tokio::spawn(drain_redacted_pipe(
            s,
            sensitive.clone(),
            forward_stdout,
            Arc::clone(&stdout_buf),
            MAX_EXEC_CAPTURE_BYTES,
        ))
    });
    let mut stderr_task = guard.child.stderr.take().map(|s| {
        tokio::spawn(drain_redacted_pipe(
            s,
            sensitive.clone(),
            forward_stderr,
            Arc::clone(&stderr_buf),
            MAX_EXEC_CAPTURE_BYTES,
        ))
    });

    let mut timed_out = false;
    let mut interrupted_sig: Option<i32> = None;
    let mut exit_code: Option<i32> = None;
    let mut wait_err: Option<String> = None;
    let mut ran_to_completion = false;

    tokio::select! {
        sig = signals.recv_signal() => {
            interrupted_sig = Some(sig);
            terminate_exec_child(&mut guard, shutdown_timeout_ms).await;
        }
        _ = tokio::time::sleep_until(global_deadline) => {
            timed_out = true;
            terminate_exec_child(&mut guard, shutdown_timeout_ms).await;
        }
        res = guard.child.wait() => {
            ran_to_completion = true;
            guard.reaped = true;
            // Clean up any surviving background grandchildren still in this process group
            // immediately upon leader exit so they cannot linger or hold pipes open.
            if let Some(pgid) = guard.pgid {
                signal_process_group_kill(pgid);
            }
            match res {
                Ok(status) => {
                    exit_code = Some(
                        status
                            .code()
                            .or_else(|| status.signal().map(|s| 128 + s))
                            .unwrap_or(1),
                    );
                }
                Err(e) => {
                    wait_err = Some(format!("Failed waiting on command: {e}"));
                }
            }
        }
    }

    // Drain stdout and stderr concurrently under a single bounded deadline, aborting any
    // stuck reader tasks before returning so they cannot race with Step 8 `--json` output.
    let drain_deadline = tokio::time::Instant::now() + Duration::from_millis(250);
    async fn finish_pipe_task(
        task: Option<tokio::task::JoinHandle<()>>,
        deadline: tokio::time::Instant,
    ) {
        if let Some(mut handle) = task
            && tokio::time::timeout_at(deadline, &mut handle)
                .await
                .is_err()
        {
            handle.abort();
            let _ = handle.await;
        }
    }
    tokio::join!(
        finish_pipe_task(stdout_task.take(), drain_deadline),
        finish_pipe_task(stderr_task.take(), drain_deadline),
    );

    let stdout_str = Some(
        stdout_buf
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .trim_end_matches('\n')
            .to_string(),
    );
    let stderr_str = Some(
        stderr_buf
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .trim_end_matches('\n')
            .to_string(),
    );

    let error = if let Some(sig) = interrupted_sig {
        Some(format!("command interrupted by signal {sig}"))
    } else if timed_out {
        Some("command timed out under global CI timeout".to_string())
    } else if let Some(err) = wait_err {
        Some(sensitive.redact(&err))
    } else if exit_code.is_some_and(|c| c != 0) {
        Some(format!(
            "command exited with code {}",
            exit_code.unwrap_or(1)
        ))
    } else {
        None
    };

    let ok = ran_to_completion && exit_code == Some(0) && !timed_out && interrupted_sig.is_none();
    ExecRunResult {
        outcome: ExecOutcome {
            ran: true,
            ok,
            service: exec.service_id.clone(),
            command: redacted_cmd,
            exit_code,
            duration_ms: started.elapsed().as_millis() as u64,
            stdout: stdout_str,
            stderr: stderr_str,
            error,
            timed_out,
            signal: interrupted_sig,
        },
        signal: interrupted_sig,
        ran_to_completion,
    }
}

async fn terminate_exec_child(guard: &mut ExecChildGuard, shutdown_timeout_ms: u64) {
    if let Some(p) = guard.pgid {
        signal_process_group_term(p);
    }
    let grace_ms = (shutdown_timeout_ms / 4).clamp(100, 1_500);
    let exited = matches!(
        tokio::time::timeout(Duration::from_millis(grace_ms), guard.child.wait()).await,
        Ok(Ok(_))
    );
    if exited {
        guard.reaped = true;
        // Ensure any stubborn grandchildren in the process group that ignored SIGTERM are terminated.
        if let Some(p) = guard.pgid {
            signal_process_group_kill(p);
        }
    } else {
        // Child is still unreaped, so the OS cannot recycle `pgid` before `SIGKILL`.
        if let Some(p) = guard.pgid {
            signal_process_group_kill(p);
        }
        let _ = guard.child.kill().await;
        if matches!(
            tokio::time::timeout(Duration::from_millis(250), guard.child.wait()).await,
            Ok(Ok(_))
        ) {
            guard.reaped = true;
        }
    }
}
