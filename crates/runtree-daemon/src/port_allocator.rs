use std::collections::HashSet;
use std::net::TcpListener;
use std::sync::atomic::{AtomicU16, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use runtree_protocol::{ExitCode, RuntreeError, RuntreeResult};

const PORT_RANGE_START: u16 = 4100;
const PORT_RANGE_END: u16 = 5999;
const PORT_RANGE_LEN: u16 = PORT_RANGE_END - PORT_RANGE_START + 1;

static PORT_CURSOR: AtomicU16 = AtomicU16::new(u16::MAX);

fn next_scan_start() -> u16 {
    if PORT_CURSOR.load(Ordering::Relaxed) == u16::MAX {
        // Seed per-daemon cursor from PID + subsecond nanos to prevent cross-process TOCTOU races
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.subsec_nanos())
            .unwrap_or(0);
        let mixed = std::process::id().wrapping_mul(2_654_435_761) ^ nanos;
        let seed = (mixed % (PORT_RANGE_LEN as u32)) as u16;
        let _ = PORT_CURSOR.compare_exchange(
            u16::MAX,
            seed,
            Ordering::Relaxed,
            Ordering::Relaxed,
        );
    }
    let offset = PORT_CURSOR.fetch_add(1, Ordering::Relaxed) % PORT_RANGE_LEN;
    PORT_RANGE_START + offset
}

/// Allocates an unused local TCP port on `127.0.0.1`, scanning `4100..=5999`
/// from a process-dispersed atomic cursor (falling back to an OS-assigned ephemeral port).
pub fn allocate_free_port(reserved: &HashSet<u16>) -> RuntreeResult<u16> {
    let start = next_scan_start();
    for step in 0..PORT_RANGE_LEN {
        let port = PORT_RANGE_START + ((start - PORT_RANGE_START + step) % PORT_RANGE_LEN);
        if reserved.contains(&port) {
            continue;
        }
        if TcpListener::bind(("127.0.0.1", port)).is_ok() {
            return Ok(port);
        }
    }
    let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(|e| {
        RuntreeError::new(
            "PORT_ALLOC_FAILED",
            format!("Failed to allocate an ephemeral port on 127.0.0.1: {e}"),
            ExitCode::GeneralError,
        )
    })?;
    let port = listener
        .local_addr()
        .map_err(|e| {
            RuntreeError::new(
                "PORT_ALLOC_FAILED",
                format!("Failed to inspect allocated port: {e}"),
                ExitCode::GeneralError,
            )
        })?
        .port();
    Ok(port)
}
