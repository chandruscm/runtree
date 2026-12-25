use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use crossterm::event::{Event, EventStream, KeyEventKind};
use crossterm::terminal::{disable_raw_mode, enable_raw_mode, size};
use futures_util::StreamExt;
use std::io::{self, Write};

use runtree_daemon::client::DaemonClient;
use runtree_protocol::{ExitCode, RpcPushEvent, RuntreeError, RuntreeResult};
use runtree_tui::input::{encode_key_event, is_exit_input_mode};

use std::sync::Once;

static RAW_PANIC_HOOK: Once = Once::new();

fn install_raw_mode_panic_hook() {
    RAW_PANIC_HOOK.call_once(|| {
        let orig_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |panic_info| {
            let _ = disable_raw_mode();
            orig_hook(panic_info);
        }));
    });
}

struct RawModeGuard;

impl RawModeGuard {
    fn enter() -> io::Result<Self> {
        install_raw_mode_panic_hook();
        enable_raw_mode()?;
        Ok(Self)
    }
}

impl Drop for RawModeGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
    }
}

/// Attaches directly to a daemon PTY pane in raw terminal passthrough mode (`Ctrl+\` detaches).
pub async fn attach_pane_raw(pane_id: &str) -> RuntreeResult<()> {
    let mut rpc = DaemonClient::connect_or_spawn().await?;

    let snap = rpc.snapshot_pane(pane_id).await?;
    if snap.pane.transport == runtree_protocol::PaneTransport::Pipe {
        return Err(RuntreeError::new(
            "PANE_NOT_A_PTY",
            format!(
                "Service `{}` (pane `{pane_id}`) is running in pipe mode without a PTY.",
                snap.pane.service_id
            ),
            ExitCode::InvalidArgs,
        )
        .with_hint(format!(
            "This service is running in pipe mode (no PTY). Follow its output with `runtree logs {} -f`.",
            snap.pane.service_id
        )));
    }
    let mut sub = DaemonClient::connect_or_spawn().await?;
    let (cols, rows) = size().unwrap_or((100, 30));
    let _ = rpc.resize_pane(pane_id, cols, rows).await;
    sub.subscribe(vec![pane_id.to_string()]).await?;
    let snap = rpc.snapshot_pane(pane_id).await?;
    let mut last_seq = snap.seq;

    let _guard = RawModeGuard::enter().map_err(|e| {
        RuntreeError::new(
            "RAW_ATTACH_ERROR",
            format!("Failed enabling raw terminal mode: {e}"),
            ExitCode::GeneralError,
        )
    })?;

    let mut stdout = io::stdout();
    let replay = B64.decode(&snap.replay_b64).unwrap_or_default();
    let _ = stdout.write_all(&replay);
    let _ = stdout.flush();

    let mut events = EventStream::new();
    loop {
        tokio::select! {
            ev = events.next() => {
                let Some(Ok(ev)) = ev else { break };
                match ev {
                    Event::Key(key) if key.kind == KeyEventKind::Press => {
                        if is_exit_input_mode(&key) {
                            break;
                        }
                        if let Some(bytes) = encode_key_event(&key) {
                            let _ = rpc.send_input(pane_id, &B64.encode(&bytes)).await;
                        }
                    }
                    Event::Paste(text) => {
                        let _ = rpc.send_input(pane_id, &B64.encode(text.as_bytes())).await;
                    }
                    Event::Resize(c, r) => {
                        let _ = rpc.resize_pane(pane_id, c, r).await;
                    }
                    _ => {}
                }
            }
            push = sub.next_event() => {
                match push {
                    Ok(Some(RpcPushEvent::PaneOutput { pane_id: pid, seq, data_b64 })) if pid == pane_id => {
                        if seq <= last_seq {
                            continue;
                        }
                        last_seq = seq;
                        if let Ok(bytes) = B64.decode(&data_b64) {
                            let _ = stdout.write_all(&bytes);
                            let _ = stdout.flush();
                        }
                    }
                    Ok(Some(RpcPushEvent::PaneStatus { pane_id: pid, running: false, .. })) if pid == pane_id => {
                        break;
                    }
                    Ok(None) | Err(_) => break,
                    _ => {}
                }
            }
        }
    }

    drop(_guard);
    crate::output::outln!("\n[runtree] Detached from pane {pane_id}.");
    Ok(())
}
