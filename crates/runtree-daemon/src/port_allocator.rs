use std::collections::HashSet;
use std::fs::{File, OpenOptions};
use std::io;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU16, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use nix::fcntl::{Flock, FlockArg};
use runtree_core::process_probe::SystemProcessSnapshot;
use runtree_protocol::{DeploymentKey, ExitCode, PaneInfo, RuntreeError, RuntreeResult};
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FixedPortSource<'a> {
    RouteAppPort,
    NamedPort(&'a str),
}

// TcpListener enables SO_REUSEADDR on Unix, which can accept a port
// already used by a wildcard listener on macOS. Probe without reuse
// and without briefly answering the service's own readiness check.
fn bind_port(port: u16) -> io::Result<TcpSocket> {
    let socket = TcpSocket::new_v4()?;
    socket.bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port)))?;
    Ok(socket)
}

fn is_ipv6_unavailable(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        io::ErrorKind::AddrNotAvailable | io::ErrorKind::Unsupported
    ) || matches!(
        err.raw_os_error(),
        Some(code)
            if code == nix::libc::EAFNOSUPPORT
                || code == nix::libc::EPROTONOSUPPORT
                || code == nix::libc::EADDRNOTAVAIL
    )
}

fn probe_ipv6_loopback_port_available(port: u16) -> io::Result<()> {
    match TcpSocket::new_v6() {
        Ok(socket) => match socket.bind(SocketAddr::from((Ipv6Addr::LOCALHOST, port))) {
            Ok(()) => Ok(()),
            Err(err) if is_ipv6_unavailable(&err) => Ok(()),
            Err(err) => Err(err),
        },
        Err(err) if is_ipv6_unavailable(&err) => Ok(()),
        Err(err) => Err(err),
    }
}

/// Probes loopback port availability without `SO_REUSEADDR` on IPv4 (`127.0.0.1`)
/// and, where IPv6 is available, IPv6 (`[::1]`), so wildcard listeners on macOS
/// and IPv6-only listeners are detected reliably.
pub(crate) fn probe_loopback_port_available(port: u16) -> io::Result<()> {
    let v4 = bind_port(port)?;
    drop(v4);
    probe_ipv6_loopback_port_available(port)
}

fn bind_reuseaddr_v4(ip: Ipv4Addr, port: u16) -> io::Result<()> {
    let socket = TcpSocket::new_v4()?;
    socket.set_reuseaddr(true)?;
    socket.bind(SocketAddr::from((ip, port)))?;
    Ok(())
}

fn bind_reuseaddr_v6(ip: Ipv6Addr, port: u16) -> io::Result<()> {
    match TcpSocket::new_v6() {
        Ok(socket) => {
            socket.set_reuseaddr(true)?;
            match socket.bind(SocketAddr::from((ip, port))) {
                Ok(()) => Ok(()),
                Err(err) if is_ipv6_unavailable(&err) => Ok(()),
                Err(err) => Err(err),
            }
        }
        Err(err) if is_ipv6_unavailable(&err) => Ok(()),
        Err(err) => Err(err),
    }
}

/// Disambiguates a Stage-1 `AddrInUse` on a fixed port: returns `true` when an
/// active `LISTEN` socket holds `port` (loopback or wildcard, IPv4 or IPv6),
/// and `false` when only `TIME_WAIT` or other non-listening sockets linger.
fn has_active_fixed_port_listener(port: u16) -> bool {
    if let Err(err) = bind_reuseaddr_v4(Ipv4Addr::LOCALHOST, port)
        && err.kind() == io::ErrorKind::AddrInUse
    {
        return true;
    }
    if let Err(err) = bind_reuseaddr_v6(Ipv6Addr::LOCALHOST, port)
        && err.kind() == io::ErrorKind::AddrInUse
    {
        return true;
    }
    let mut wildcard_permission_denied = false;
    match bind_reuseaddr_v4(Ipv4Addr::UNSPECIFIED, port) {
        Ok(()) => {}
        Err(err) if err.kind() == io::ErrorKind::AddrInUse => return true,
        Err(err) if err.kind() == io::ErrorKind::PermissionDenied => {
            wildcard_permission_denied = true;
        }
        Err(_) => {}
    }
    match bind_reuseaddr_v6(Ipv6Addr::UNSPECIFIED, port) {
        Ok(()) => {}
        Err(err) if err.kind() == io::ErrorKind::AddrInUse => return true,
        Err(err) if err.kind() == io::ErrorKind::PermissionDenied => {
            wildcard_permission_denied = true;
        }
        Err(_) => {}
    }
    if wildcard_permission_denied {
        if let Some(has_listener) =
            runtree_core::process_probe::has_system_tcp_listener_on_port(port)
        {
            return has_listener;
        }
        let snap = SystemProcessSnapshot::capture();
        if snap.probe_restricted {
            return true;
        }
        return snap.listeners.iter().any(|l| l.port == port);
    }
    false
}

/// Checks whether a fixed port (`route.appPort` or `ports.<name>`) is already held
/// by another active runtree pane or external OS listener, returning an actionable
/// `PORT_IN_USE` (`exit 5`) conflict error with a source-accurate hint.
pub(crate) fn check_fixed_port_available_against_panes(
    panes: &[PaneInfo],
    ignore_owner: Option<(&DeploymentKey, &str)>,
    service_id: &str,
    fixed_port: u16,
    source: FixedPortSource<'_>,
) -> RuntreeResult<()> {
    check_fixed_port_available_with_options(
        panes,
        ignore_owner,
        service_id,
        fixed_port,
        source,
        true,
    )
}

/// Variant of `check_fixed_port_available_against_panes` that lets preflight skip
/// external OS listener rejection when `reuseExternal` may legitimately adopt that port
/// while still rejecting another active `runtree` pane owning the fixed port.
pub(crate) fn check_fixed_port_available_with_options(
    panes: &[PaneInfo],
    ignore_owner: Option<(&DeploymentKey, &str)>,
    service_id: &str,
    fixed_port: u16,
    source: FixedPortSource<'_>,
    check_os_listener: bool,
) -> RuntreeResult<()> {
    let conflicting_pane = panes.iter().find(|pane| {
        if !pane.running {
            return false;
        }
        if let Some((own_key, own_service)) = ignore_owner
            && pane.deployment_key() == *own_key
            && pane.service_id == own_service
        {
            return false;
        }
        pane.route_port == Some(fixed_port)
            || pane.allocated_ports.values().any(|&pt| pt == fixed_port)
    });

    if let Some(other) = conflicting_pane {
        let (message, hint) = match source {
            FixedPortSource::RouteAppPort => (
                format!(
                    "Fixed port {fixed_port} for service \"{service_id}\" is already in use by worktree \"{}\" service \"{}\" ({})",
                    other.worktree_slug, other.service_id, other.env_name
                ),
                "Find the owning runs with `runtree status --active --json` and stop them with `runtree stop --id <id>`, or omit `route.appPort` to allocate distinct ports.".to_string(),
            ),
            FixedPortSource::NamedPort(name) => (
                format!(
                    "Fixed port {fixed_port} (`ports.{name}`) for service \"{service_id}\" is already in use by worktree \"{}\" service \"{}\" ({})",
                    other.worktree_slug, other.service_id, other.env_name
                ),
                format!(
                    "Find the owning runs with `runtree status --active --json` and stop them with `runtree stop --id <id>`, or remove the fixed port from `ports.{name}` (use dynamic `ports: [{name}]`) to allocate distinct ports."
                ),
            ),
        };
        let mut err = RuntreeError::new("PORT_IN_USE", message, ExitCode::Conflict)
            .with_detail("port", serde_json::json!(fixed_port))
            .with_detail("service", serde_json::json!(service_id))
            .with_detail("conflictWorktree", serde_json::json!(other.worktree_slug))
            .with_detail("conflictService", serde_json::json!(other.service_id))
            .with_detail("conflictEnv", serde_json::json!(other.env_name))
            .with_hint(hint);
        if let FixedPortSource::NamedPort(name) = source {
            err = err.with_detail("portName", serde_json::json!(name));
        }
        return Err(err);
    }

    if !check_os_listener {
        return Ok(());
    }

    if let Err(err) = probe_loopback_port_available(fixed_port)
        && err.kind() == io::ErrorKind::AddrInUse
        && has_active_fixed_port_listener(fixed_port)
    {
        let snap = SystemProcessSnapshot::capture();
        let ext = snap.listeners.iter().find(|l| l.port == fixed_port);
        let (owner_desc, ext_pid) = match ext {
            Some(l) => (format!("PID {}", l.pid), Some(l.pid)),
            None => ("another local process".to_string(), None),
        };
        let (message, hint) = match source {
            FixedPortSource::RouteAppPort => (
                format!(
                    "Fixed port {fixed_port} for service \"{service_id}\" is already in use by {owner_desc}"
                ),
                "Stop the conflicting process or omit `route.appPort` so runtree auto-allocates a free port.".to_string(),
            ),
            FixedPortSource::NamedPort(name) => (
                format!(
                    "Fixed port {fixed_port} (`ports.{name}`) for service \"{service_id}\" is already in use by {owner_desc}"
                ),
                format!(
                    "Stop the conflicting process or remove the fixed port from `ports.{name}` (use dynamic `ports: [{name}]`) so runtree auto-allocates a free port."
                ),
            ),
        };
        let mut rerr = RuntreeError::new("PORT_IN_USE", message, ExitCode::Conflict)
            .with_detail("port", serde_json::json!(fixed_port))
            .with_detail("service", serde_json::json!(service_id))
            .with_hint(hint);
        if let FixedPortSource::NamedPort(name) = source {
            rerr = rerr.with_detail("portName", serde_json::json!(name));
        }
        if let Some(pid) = ext_pid {
            rerr = rerr.with_detail("conflictPid", serde_json::json!(pid));
        }
        return Err(rerr);
    }

    Ok(())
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
        match probe_loopback_port_available(port) {
            Ok(()) => leases.push((port, lease)),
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
        drop(socket);
        let ipv6_ok = match probe_ipv6_loopback_port_available(port) {
            Ok(()) => true,
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::AddrInUse | io::ErrorKind::PermissionDenied
                ) =>
            {
                false
            }
            Err(e) => return Err(e),
        };
        if ipv6_ok
            && !reserved.contains(&port)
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
    fn skips_ports_taken_by_wildcard_and_ipv6_listeners() {
        let v4_wild = TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)).unwrap();
        let v4_port = v4_wild.local_addr().unwrap().port();
        assert_eq!(
            probe_loopback_port_available(v4_port).unwrap_err().kind(),
            io::ErrorKind::AddrInUse
        );

        if let Ok(v6_lo) = TcpListener::bind((Ipv6Addr::LOCALHOST, 0)) {
            let v6_port = v6_lo.local_addr().unwrap().port();
            assert_eq!(
                probe_loopback_port_available(v6_port).unwrap_err().kind(),
                io::ErrorKind::AddrInUse
            );
        }

        if let Ok(v6_wild) = TcpListener::bind((Ipv6Addr::UNSPECIFIED, 0)) {
            let v6_wild_port = v6_wild.local_addr().unwrap().port();
            assert_eq!(
                probe_loopback_port_available(v6_wild_port)
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::AddrInUse
            );
        }
    }

    #[test]
    fn fixed_port_conflict_hint_distinguishes_named_ports_from_route_app_port() {
        let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();

        let named_err = check_fixed_port_available_against_panes(
            &[],
            None,
            "worker",
            port,
            FixedPortSource::NamedPort("metrics"),
        )
        .unwrap_err();
        assert_eq!(named_err.code, "PORT_IN_USE");
        let named_hint = named_err.hint.as_deref().unwrap_or_default();
        assert!(named_hint.contains("ports.metrics"), "{named_hint}");
        assert!(!named_hint.contains("route.appPort"), "{named_hint}");

        let route_err = check_fixed_port_available_against_panes(
            &[],
            None,
            "web",
            port,
            FixedPortSource::RouteAppPort,
        )
        .unwrap_err();
        assert_eq!(route_err.code, "PORT_IN_USE");
        let route_hint = route_err.hint.as_deref().unwrap_or_default();
        assert!(route_hint.contains("route.appPort"), "{route_hint}");
    }

    #[test]
    fn fixed_port_check_allows_time_wait_sockets_while_rejecting_active_listeners() {
        use std::io::Read as _;

        // Active listeners on loopback and wildcard (IPv4 and IPv6) must still be rejected.
        let v4_lo = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let v4_lo_port = v4_lo.local_addr().unwrap().port();
        assert_eq!(
            check_fixed_port_available_against_panes(
                &[],
                None,
                "api",
                v4_lo_port,
                FixedPortSource::RouteAppPort,
            )
            .unwrap_err()
            .code,
            "PORT_IN_USE"
        );
        drop(v4_lo);

        if let Ok(v6_lo) = TcpListener::bind((Ipv6Addr::LOCALHOST, 0)) {
            let v6_lo_port = v6_lo.local_addr().unwrap().port();
            assert_eq!(
                check_fixed_port_available_against_panes(
                    &[],
                    None,
                    "api",
                    v6_lo_port,
                    FixedPortSource::RouteAppPort,
                )
                .unwrap_err()
                .code,
                "PORT_IN_USE"
            );
            drop(v6_lo);
        }

        if let Ok(v6_wild) = TcpListener::bind((Ipv6Addr::UNSPECIFIED, 0)) {
            let v6_wild_port = v6_wild.local_addr().unwrap().port();
            assert_eq!(
                check_fixed_port_available_against_panes(
                    &[],
                    None,
                    "api",
                    v6_wild_port,
                    FixedPortSource::RouteAppPort,
                )
                .unwrap_err()
                .code,
                "PORT_IN_USE"
            );
            drop(v6_wild);
        }

        // Create a real TIME_WAIT socket on 127.0.0.1:port by having the server perform the
        // active close before dropping the listener.
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let mut client = std::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        let (server_conn, _) = listener.accept().unwrap();
        drop(server_conn);
        drop(listener);
        let mut buf = [0u8; 1];
        let _ = client.read(&mut buf);
        drop(client);

        // Even when the strict non-SO_REUSEADDR probe observes TIME_WAIT (`AddrInUse`),
        // fixed-port preflight must recognize there is no active LISTEN socket and succeed.
        assert!(
            check_fixed_port_available_against_panes(
                &[],
                None,
                "mysql",
                port,
                FixedPortSource::NamedPort("mysql"),
            )
            .is_ok(),
            "fixed-port preflight must not reject TIME_WAIT sockets as PORT_IN_USE"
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
