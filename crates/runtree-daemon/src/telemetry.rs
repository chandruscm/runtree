use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::watch;

use runtree_core::process_probe::ProcessTreeSampler;
use runtree_protocol::ProcessTelemetry;

use crate::pty_manager::PtyManager;

const DEFAULT_TELEMETRY_INTERVAL_MS: u64 = 2_000;
const MAX_TELEMETRY_INTERVAL_MS: u64 = 3_600_000;

fn telemetry_interval() -> Duration {
    let ms = std::env::var("RUNTREE_DAEMON_TELEMETRY_MS")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|&n| n >= 100)
        .map(|n| n.min(MAX_TELEMETRY_INTERVAL_MS))
        .unwrap_or(DEFAULT_TELEMETRY_INTERVAL_MS);
    Duration::from_millis(ms)
}

/// Spawns the lightweight background process-tree telemetry sampler and per-service
/// `limits.maxMemory` watchdog. Never blocks Tokio worker threads (`sysinfo` runs in
/// `spawn_blocking` against a persistent `ProcessTreeSampler`), and skips sampling when
/// no panes are running.
pub fn spawn_telemetry_loop(
    pty: Arc<PtyManager>,
    mut shutdown_rx: watch::Receiver<bool>,
) -> tokio::task::JoinHandle<()> {
    let sampler = Arc::new(Mutex::new(ProcessTreeSampler::new()));
    let interval = telemetry_interval();
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(interval);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                _ = shutdown_rx.changed() => {
                    if *shutdown_rx.borrow() {
                        break;
                    }
                }
                _ = ticker.tick() => {
                    if *shutdown_rx.borrow() {
                        break;
                    }
                    if pty.pane_count() == 0 {
                        continue;
                    }
                    let targets = pty.runner_telemetry_targets();
                    if targets.is_empty() {
                        continue;
                    }
                    let pids: Vec<u32> = targets.iter().map(|(_, pid)| *pid).collect();
                    let sampler_ref = Arc::clone(&sampler);
                    let samples = match tokio::task::spawn_blocking(move || {
                        let mut guard = sampler_ref.lock().unwrap_or_else(|e| e.into_inner());
                        guard.sample_roots(&pids)
                    })
                    .await
                    {
                        Ok(s) => s,
                        Err(_) => continue,
                    };

                    let mut breaches = Vec::new();
                    for (pane_id, pid) in targets {
                        let Some(sample) = samples.get(&pid) else {
                            continue;
                        };
                        let telemetry = ProcessTelemetry {
                            rss_bytes: sample.rss_bytes,
                            cpu_percent: sample.cpu_percent,
                            process_count: sample.process_count,
                            memory_limit_exceeded: false,
                        };
                        if let Some(breach) = pty.apply_telemetry(&pane_id, pid, telemetry) {
                            breaches.push(breach);
                        }
                    }

                    for breach in breaches {
                        let pty_c = Arc::clone(&pty);
                        tokio::spawn(async move {
                            pty_c.enforce_memory_limit(breach).await;
                        });
                    }
                }
            }
        }
    })
}
