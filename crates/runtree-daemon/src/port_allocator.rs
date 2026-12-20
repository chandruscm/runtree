use std::collections::HashSet;
use std::fs::{File, OpenOptions};
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU16, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use nix::fcntl::{Flock, FlockArg};
use runtree_protocol::{ExitCode, RuntreeError, RuntreeResult};
use tokio::net::TcpSocket;

const PORT_RANGE_START: u16 = 4100;
const PORT_RANGE_END: u16 = 5999;
const PORT_RANGE_LEN: u16 = PORT_RANGE_END - PORT_RANGE_START + 1;

static PORT_CURSOR: AtomicU16 = AtomicU16::new(u16::MAX);

fn next_scan_start() -> u16 {
    if PORT_CURSOR.load(Ordering::Relaxed) == u16::MAX {
        // Spread the first probe across the range to reduce contention.
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.subsec_nanos())
            .unwrap_or(0);
        let mixed = std::process::id().wrapping_mul(2_654_435_761) ^ nanos;
        let seed = (mixed % (PORT_RANGE_LEN as u32)) as u16;
        let _ = PORT_CURSOR.compare_exchange(u16::MAX, seed, Ordering::Relaxed, Ordering::Relaxed);
    }
    let offset = PORT_CURSOR.fetch_add(1, Ordering::Relaxed) % PORT_RANGE_LEN;
    PORT_RANGE_START + offset
}

// A TCP probe must release the socket for the child to bind. Keep a separate
// advisory lock across that gap, shared even by daemons with different state dirs.
pub(crate) struct PortLease {
    lock: Flock<File>,
    path: PathBuf,
}

impl Drop for PortLease {
    fn drop(&mut self) {
        // Unlink while the lock is held. A crash may leave an empty file, but
        // never a live lock; the next daemon can acquire it normally.
        if self.lock.metadata().is_ok_and(|meta| meta.nlink() != 0) {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

fn try_lease(dir: &Path, port: u16) -> io::Result<Option<PortLease>> {
    let path = dir.join(port.to_string());
    let file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(nix::libc::O_NOFOLLOW)
        .open(&path)?;
    let lock = match Flock::lock(file, FlockArg::LockExclusiveNonblock) {
        Ok(lock) => lock,
        Err((_, nix::errno::Errno::EWOULDBLOCK)) => return Ok(None),
        Err((_, e)) => return Err(e.into()),
    };
    // The previous owner may have unlinked this inode between open and flock.
    if lock.metadata()?.nlink() == 0 {
        return Ok(None);
    }
    Ok(Some(PortLease { lock, path }))
}

fn allocation_error(err: io::Error) -> RuntreeError {
    RuntreeError::new(
        "PORT_ALLOC_FAILED",
        format!("Failed to reserve a loopback port: {err}"),
        ExitCode::GeneralError,
    )
    .with_hint("Check the temporary directory permissions and available file descriptors.")
}

/// Find an available port without keeping a reservation after returning.
pub fn allocate_free_port(reserved: &HashSet<u16>) -> RuntreeResult<u16> {
    Ok(reserve_free_ports(reserved, 1)?[0].0)
}

pub(crate) fn reserve_free_ports(
    reserved: &HashSet<u16>,
    count: usize,
) -> RuntreeResult<Vec<(u16, PortLease)>> {
    let dir = std::env::temp_dir().join(format!("runtree-ports-{}", nix::unistd::geteuid()));
    runtree_core::paths::ensure_secure_dir(&dir)?;
    allocate(&dir, reserved, count, next_scan_start()).map_err(allocation_error)
}

// TcpListener enables SO_REUSEADDR on Unix, which can accept a port
// already used by a wildcard listener on macOS. Probe without reuse
// and without briefly answering the service's own readiness check.
fn bind_port(port: u16) -> io::Result<TcpSocket> {
    let socket = TcpSocket::new_v4()?;
    socket.bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port)))?;
    Ok(socket)
}

fn allocate(
    dir: &Path,
    reserved: &HashSet<u16>,
    count: usize,
    start: u16,
) -> io::Result<Vec<(u16, PortLease)>> {
    let mut leases = Vec::with_capacity(count);
    for step in 0..PORT_RANGE_LEN {
        if leases.len() == count {
            return Ok(leases);
        }
        let port = PORT_RANGE_START + ((start - PORT_RANGE_START + step) % PORT_RANGE_LEN);
        if reserved.contains(&port) {
            continue;
        }
        let Some(lease) = try_lease(dir, port)? else {
            continue;
        };
        match bind_port(port) {
            Ok(_) => leases.push((port, lease)),
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::AddrInUse | io::ErrorKind::PermissionDenied
                ) =>
            {
                continue;
            }
            Err(e) => return Err(e),
        }
    }
    // The OS knows about listeners but not pending reservations. Bound retries
    // in case the ephemeral range itself is exhausted.
    let mut retries = 64;
    while leases.len() < count {
        let socket = bind_port(0)?;
        let port = socket.local_addr()?.port();
        if !reserved.contains(&port)
            && let Some(lease) = try_lease(dir, port)?
        {
            leases.push((port, lease));
        } else if retries == 0 {
            return Err(io::Error::new(io::ErrorKind::AddrInUse, "no free ports"));
        } else {
            retries -= 1;
        }
    }
    Ok(leases)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn independent_allocators_skip_each_others_unbound_ports() {
        let dir = tempfile::tempdir().unwrap();
        let reserve = || allocate(dir.path(), &HashSet::new(), 2, PORT_RANGE_START).unwrap();
        let first = reserve();
        let second = reserve();
        for (port, _) in &first {
            assert!(second.iter().all(|(other, _)| other != port));
            // The reservation itself must not answer probes or prevent the child binding.
            TcpListener::bind(("127.0.0.1", *port)).unwrap();
        }
        drop(first);
        drop(second);
        assert_eq!(dir.path().read_dir().unwrap().count(), 0);
    }

    #[test]
    fn skips_ports_taken_by_wildcard_listeners() {
        let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        assert_eq!(
            bind_port(port).unwrap_err().kind(),
            io::ErrorKind::AddrInUse
        );
    }

    #[test]
    fn ephemeral_fallback_also_holds_leases_and_reuses_stale_files() {
        let dir = tempfile::tempdir().unwrap();
        let reserved = (PORT_RANGE_START..=PORT_RANGE_END).collect();
        let leases = allocate(dir.path(), &reserved, 2, PORT_RANGE_START).unwrap();
        assert_ne!(leases[0].0, leases[1].0);
        let port = leases[0].0;
        assert!(try_lease(dir.path(), port).unwrap().is_none());
        drop(leases);
        File::create(dir.path().join(port.to_string())).unwrap();
        assert!(try_lease(dir.path(), port).unwrap().is_some());
    }
}
