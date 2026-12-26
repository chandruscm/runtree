use regex::Regex;
use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::time::Duration;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

const MACOS_AUX_PREFIXES: &[&str] = &[
    "ptr_munge=",
    "main_stack=",
    "executable_file=",
    "dyld_file=",
    "stack_guard=",
    "malloc_entropy=",
    "th_port=",
    "pfz=",
    "os_variant=",
    "security_flags=",
    "arm64e_abi=",
];

/// Sanitizes process `argv` tokens against macOS `KERN_PROCARGS2` / `setproctitle` bleed
/// (where processes like `redis-server` zero trailing argv slots and `sysinfo` reads into `apple[]` aux strings).
pub fn sanitize_argv_tokens<'a, I>(tokens: I) -> String
where
    I: IntoIterator<Item = &'a str>,
{
    let mut clean = Vec::new();
    for tok in tokens {
        let trimmed = tok.trim();
        if trimmed.is_empty() {
            continue;
        }
        if MACOS_AUX_PREFIXES.iter().any(|p| trimmed.starts_with(p)) {
            break;
        }
        clean.push(trimmed);
    }
    clean.join(" ")
}
#[derive(Debug, Clone)]
pub struct OsProcessInfo {
    pub pid: u32,
    pub ppid: Option<u32>,
    pub command: String,
    pub cwd: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListeningSocket {
    pub pid: u32,
    pub port: u16,
    pub process_name: String,
    pub bind_addr: Option<String>,
    pub is_wildcard: bool,
}

/// Returns `true` if `addr` represents an unspecified/wildcard bind address
/// such as `0.0.0.0`, `::`, `[::]`, `::ffff:0.0.0.0`, or `*`.
pub fn is_wildcard_bind_addr(addr: &str) -> bool {
    let trimmed = addr.trim().trim_matches(['[', ']']);
    if trimmed == "*" {
        return true;
    }
    match trimmed.parse::<IpAddr>() {
        Ok(IpAddr::V4(v4)) => v4.is_unspecified(),
        Ok(IpAddr::V6(v6)) => {
            v6.is_unspecified() || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_unspecified())
        }
        Err(_) => false,
    }
}

#[derive(Debug, Clone, Default)]
pub struct SystemProcessSnapshot {
    pub processes: BTreeMap<u32, OsProcessInfo>,
    pub listeners: Vec<ListeningSocket>,
    pub probe_restricted: bool,
    pub probe_warning: Option<String>,
}

impl SystemProcessSnapshot {
    pub fn capture() -> Self {
        let mut sys = System::new();
        sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing()
                .with_cmd(UpdateKind::Always)
                .with_cwd(UpdateKind::Always),
        );

        let mut processes = BTreeMap::new();
        for (pid, proc_info) in sys.processes() {
            if proc_info.thread_kind().is_some() {
                continue;
            }
            let pid_u32 = pid.as_u32();
            let ppid = proc_info.parent().map(Pid::as_u32);
            let owned_tokens: Vec<String> = proc_info
                .cmd()
                .iter()
                .map(|s| s.to_string_lossy().into_owned())
                .collect();
            let cmd = sanitize_argv_tokens(owned_tokens.iter().map(String::as_str));
            let command = if cmd.is_empty() {
                proc_info.name().to_string_lossy().to_string()
            } else {
                cmd
            };
            let cwd = proc_info.cwd().map(|p| p.to_string_lossy().to_string());
            processes.insert(
                pid_u32,
                OsProcessInfo {
                    pid: pid_u32,
                    ppid,
                    command,
                    cwd,
                },
            );
        }

        let (listeners, probe_restricted, probe_warning) = match list_listening_sockets(&processes)
        {
            Ok(sockets) => (sockets, false, None),
            Err(error) => (
                Vec::new(),
                error.kind() == std::io::ErrorKind::PermissionDenied,
                Some(format!(
                    "TCP listener inspection unavailable: {error}. Process ownership may be unverified."
                )),
            ),
        };
        Self {
            processes,
            listeners,
            probe_restricted,
            probe_warning,
        }
    }

    /// Lightweight PID/PPID-only scan (no command, CWD or socket lookup) collecting descendant PIDs
    /// (inclusive) rooted at `root_pids`. Used during service teardown and auto-restart so surviving
    /// grandchildren are captured before the parent exits and reparents them to PID 1.
    pub fn capture_descendants(root_pids: &[u32]) -> BTreeSet<u32> {
        if root_pids.is_empty() {
            return BTreeSet::new();
        }
        let mut sys = System::new();
        sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing(),
        );
        let mut children_map: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        for (pid, proc_info) in sys.processes() {
            if proc_info.thread_kind().is_some() {
                continue;
            }
            if let Some(ppid) = proc_info.parent() {
                children_map
                    .entry(ppid.as_u32())
                    .or_default()
                    .push(pid.as_u32());
            }
        }
        let mut visited = BTreeSet::new();
        let mut stack: Vec<u32> = root_pids.to_vec();
        while let Some(pid) = stack.pop() {
            if visited.insert(pid)
                && let Some(kids) = children_map.get(&pid)
            {
                stack.extend(kids.iter().copied());
            }
        }
        visited
    }

    /// Collects all descendant PIDs (inclusive) rooted at `root_pids`.
    pub fn collect_descendants(&self, root_pids: &[u32]) -> BTreeSet<u32> {
        let mut children_map: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        for p in self.processes.values() {
            if let Some(ppid) = p.ppid {
                children_map.entry(ppid).or_default().push(p.pid);
            }
        }

        let mut visited = BTreeSet::new();
        let mut stack: Vec<u32> = root_pids.to_vec();
        while let Some(pid) = stack.pop() {
            if visited.insert(pid)
                && let Some(kids) = children_map.get(&pid)
            {
                stack.extend(kids.iter().copied());
            }
        }
        visited
    }

    /// Only a unique listener can identify a port without an explicit selection.
    pub fn find_listening_port_for_tree(&self, root_pid: u32) -> Option<u16> {
        match self.find_all_listening_ports_for_tree(root_pid).as_slice() {
            [port] => Some(*port),
            _ => None,
        }
    }

    /// Finds all distinct listening TCP ports owned by `root_pid` or any of its descendants.
    pub fn find_all_listening_ports_for_tree(&self, root_pid: u32) -> Vec<u16> {
        let mut ports: BTreeSet<u16> = BTreeSet::new();
        for l in self.find_listening_sockets_for_tree(root_pid) {
            ports.insert(l.port);
        }
        ports.into_iter().collect()
    }

    /// Returns all listening TCP sockets owned by `root_pid` or any of its descendants.
    pub fn find_listening_sockets_for_tree(&self, root_pid: u32) -> Vec<&ListeningSocket> {
        let tree = self.collect_descendants(&[root_pid]);
        self.listeners
            .iter()
            .filter(|l| tree.contains(&l.pid))
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcNetTcpListener {
    pub port: u16,
    pub inode: u64,
    pub bind_addr: Option<String>,
    pub is_wildcard: bool,
}

fn parse_proc_net_hex_ip(hex_ip: &str) -> Option<String> {
    match hex_ip.len() {
        8 => {
            let word = u32::from_str_radix(hex_ip, 16).ok()?;
            Some(Ipv4Addr::from(word.to_ne_bytes()).to_string())
        }
        32 => {
            let mut bytes = [0u8; 16];
            for (idx, chunk) in hex_ip.as_bytes().as_chunks::<8>().0.iter().enumerate() {
                let s = std::str::from_utf8(chunk).ok()?;
                let word = u32::from_str_radix(s, 16).ok()?;
                bytes[idx * 4..(idx + 1) * 4].copy_from_slice(&word.to_ne_bytes());
            }
            Some(Ipv6Addr::from(bytes).to_string())
        }
        _ => None,
    }
}

/// Parses Linux `/proc/net/tcp` or `/proc/net/tcp6` contents and extracts port,
/// socket inode, local bind address, and wildcard status for every row in
/// `TCP_LISTEN` state (`0A`). Pure function testable on all platforms.
pub fn parse_proc_net_tcp_listeners(content: &str) -> Vec<ProcNetTcpListener> {
    let mut out = Vec::new();
    for line in content.lines().skip(1) {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 10 {
            continue;
        }
        // Column 3 (`st`) == "0A" denotes TCP_LISTEN
        if !cols[3].eq_ignore_ascii_case("0A") {
            continue;
        }
        let Some((hex_ip, hex_port)) = cols[1].rsplit_once(':') else {
            continue;
        };
        let Ok(port) = u16::from_str_radix(hex_port, 16) else {
            continue;
        };
        let Ok(inode) = cols[9].parse::<u64>() else {
            continue;
        };
        if port > 0 && inode > 0 {
            let bind_addr = parse_proc_net_hex_ip(hex_ip);
            let is_wildcard = bind_addr.as_deref().is_some_and(is_wildcard_bind_addr);
            out.push(ProcNetTcpListener {
                port,
                inode,
                bind_addr,
                is_wildcard,
            });
        }
    }
    out
}

/// Parses Linux `/proc/net/tcp` or `/proc/net/tcp6` contents and extracts `(local_port, socket_inode)`
/// pairs for every row in `TCP_LISTEN` state (`0A`). Pure function testable on all platforms.
pub fn parse_proc_net_tcp_listening_inodes(content: &str) -> Vec<(u16, u64)> {
    parse_proc_net_tcp_listeners(content)
        .into_iter()
        .map(|row| (row.port, row.inode))
        .collect()
}

/// Checks Linux `/proc/net/tcp` and `/proc/net/tcp6` for any system-wide `TCP_LISTEN` (`0A`)
/// socket bound to `port` (visible across all UIDs, including root-owned `docker-proxy`).
/// Returns `None` on non-Linux platforms or when neither table is readable.
#[cfg(target_os = "linux")]
pub fn has_system_tcp_listener_on_port(port: u16) -> Option<bool> {
    let mut read_any = false;
    for path in ["/proc/net/tcp", "/proc/net/tcp6"] {
        let Ok(content) = std::fs::read_to_string(path) else {
            continue;
        };
        read_any = true;
        if parse_proc_net_tcp_listeners(&content)
            .iter()
            .any(|row| row.port == port)
        {
            return Some(true);
        }
    }
    read_any.then_some(false)
}

#[cfg(not(target_os = "linux"))]
pub fn has_system_tcp_listener_on_port(_port: u16) -> Option<bool> {
    None
}

#[cfg(target_os = "linux")]
fn list_listening_sockets(
    _: &BTreeMap<u32, OsProcessInfo>,
) -> std::io::Result<Vec<ListeningSocket>> {
    use std::collections::HashMap;
    use std::fs;

    let mut read_any_table = false;
    let mut last_error = None;
    let mut inode_listeners: HashMap<u64, Vec<ProcNetTcpListener>> = HashMap::new();
    for path in ["/proc/net/tcp", "/proc/net/tcp6"] {
        let content = match fs::read_to_string(path) {
            Ok(content) => content,
            Err(error) => {
                last_error = Some(error);
                continue;
            }
        };
        read_any_table = true;
        for row in parse_proc_net_tcp_listeners(&content) {
            inode_listeners.entry(row.inode).or_default().push(row);
        }
    }
    if !read_any_table {
        return Err(last_error.expect("both socket tables failed"));
    }
    if inode_listeners.is_empty() {
        return Ok(Vec::new());
    }

    let mut results = Vec::new();
    fs::read_dir("/proc/self/fd")?;
    let proc_entries = fs::read_dir("/proc")?;
    for entry in proc_entries.flatten() {
        let name = entry.file_name();
        let Some(pid_str) = name.to_str() else {
            continue;
        };
        let Ok(pid) = pid_str.parse::<u32>() else {
            continue;
        };
        let fd_dir = entry.path().join("fd");
        let Ok(fds) = fs::read_dir(&fd_dir) else {
            continue;
        };
        let mut proc_name: Option<String> = None;
        for fd_entry in fds.flatten() {
            let Ok(link) = fs::read_link(fd_entry.path()) else {
                continue;
            };
            let link_str = link.to_string_lossy();
            let Some(inner) = link_str
                .strip_prefix("socket:[")
                .and_then(|s| s.strip_suffix(']'))
            else {
                continue;
            };
            let Ok(inode) = inner.parse::<u64>() else {
                continue;
            };
            if let Some(rows) = inode_listeners.get(&inode) {
                let cname = proc_name.get_or_insert_with(|| {
                    fs::read_to_string(entry.path().join("comm"))
                        .map(|s| s.trim().to_string())
                        .unwrap_or_default()
                });
                for row in rows {
                    results.push(ListeningSocket {
                        pid,
                        port: row.port,
                        process_name: cname.clone(),
                        bind_addr: row.bind_addr.clone(),
                        is_wildcard: row.is_wildcard,
                    });
                }
            }
        }
    }
    Ok(results)
}

#[cfg(target_os = "macos")]
fn list_listening_sockets(
    processes: &BTreeMap<u32, OsProcessInfo>,
) -> std::io::Result<Vec<ListeningSocket>> {
    use nix::libc;
    // SAFETY: `runtree_tcp_listener_info` is compiled from `src/macos_socket.c` by `build.rs`
    // with the exact C ABI signature below and never retains pointers past return.
    unsafe extern "C" {
        fn runtree_tcp_listener_info(
            pid: i32,
            fd: i32,
            out_family: *mut i32,
            out_addr: *mut u8,
        ) -> i32;
    }

    // Reuse a single descriptor buffer. A full buffer may indicate truncation.
    let empty = libc::proc_fdinfo {
        proc_fd: 0,
        proc_fdtype: 0,
    };
    let mut fds = vec![empty; 128];
    let mut results = Vec::new();
    for (&pid, process) in processes {
        let Ok(pid_i32) = i32::try_from(pid) else {
            continue;
        };
        if pid_i32 <= 0 {
            continue;
        }
        let count = loop {
            // SAFETY: proc_pidinfo gets a writable, aligned slice and its exact
            // byte capacity, bounded below i32::MAX. No pointer is retained.
            let bytes = unsafe {
                libc::proc_pidinfo(
                    pid_i32,
                    libc::PROC_PIDLISTFDS,
                    0,
                    fds.as_mut_ptr().cast(),
                    size_of_val(fds.as_slice()) as i32,
                )
            };
            if bytes <= 0 {
                // Other users' processes and concurrently exited PIDs are normal.
                if pid == std::process::id() {
                    return Err(std::io::Error::last_os_error());
                }
                break 0;
            }
            let n = bytes as usize / size_of::<libc::proc_fdinfo>();
            if n < fds.len() || fds.len() >= 1 << 20 {
                break n.min(fds.len());
            }
            fds.resize(fds.len() * 2, empty);
        };
        for fd in &fds[..count] {
            if fd.proc_fdtype != libc::PROX_FDTYPE_SOCKET as u32 {
                continue;
            }
            let mut family: i32 = 0;
            let mut addr_bytes = [0u8; 16];
            // SAFETY: scalar inputs plus valid writable stack pointers for family and 16-byte addr.
            let port = unsafe {
                runtree_tcp_listener_info(pid_i32, fd.proc_fd, &mut family, addr_bytes.as_mut_ptr())
            };
            if port > 0 {
                let bind_addr = match family {
                    4 => Some(
                        Ipv4Addr::from([
                            addr_bytes[0],
                            addr_bytes[1],
                            addr_bytes[2],
                            addr_bytes[3],
                        ])
                        .to_string(),
                    ),
                    6 => Some(Ipv6Addr::from(addr_bytes).to_string()),
                    _ => None,
                };
                let is_wildcard = bind_addr.as_deref().is_some_and(is_wildcard_bind_addr);
                results.push(ListeningSocket {
                    pid,
                    port: port as u16,
                    process_name: process
                        .command
                        .split_whitespace()
                        .next()
                        .unwrap_or_default()
                        .into(),
                    bind_addr,
                    is_wildcard,
                });
            }
        }
    }
    Ok(results)
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn list_listening_sockets(
    _: &BTreeMap<u32, OsProcessInfo>,
) -> std::io::Result<Vec<ListeningSocket>> {
    Err(std::io::Error::from(std::io::ErrorKind::Unsupported))
}

/// Matches a `detect.process` pattern (either `/regex/flags` or case-insensitive substring).
pub fn matches_process_pattern(command: &str, pattern: &str) -> bool {
    let trimmed = pattern.trim();
    if trimmed.starts_with('/')
        && let Some(last_slash) = trimmed[1..].rfind('/')
    {
        let body = &trimmed[1..=last_slash];
        let flags = &trimmed[last_slash + 2..];
        let case_insensitive = flags.contains('i');
        let re_str = if case_insensitive {
            format!("(?i){body}")
        } else {
            body.to_string()
        };
        if let Ok(re) = Regex::new(&re_str) {
            return re.is_match(command);
        }
    }
    command
        .to_ascii_lowercase()
        .contains(&trimmed.to_ascii_lowercase())
}

/// Fast non-blocking TCP connectivity check against `host:port` (e.g. `"127.0.0.1:5432"`).
pub fn tcp_probe_sync(target: &str, timeout_ms: u64) -> bool {
    let addr_str = if target.starts_with("localhost:") {
        target.replacen("localhost:", "127.0.0.1:", 1)
    } else {
        target.to_string()
    };
    let Ok(addr) = addr_str.parse::<SocketAddr>() else {
        return false;
    };
    TcpStream::connect_timeout(&addr, Duration::from_millis(timeout_ms)).is_ok()
}

pub fn parse_tcp_port(target: &str) -> Option<u16> {
    target.rsplit(':').next()?.trim().parse::<u16>().ok()
}

/// Aggregated resident memory, CPU%, and process count for a service runner's process tree.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProcessTreeSample {
    pub rss_bytes: u64,
    pub cpu_percent: f32,
    pub process_count: u32,
}

/// Persistent `sysinfo::System` wrapper that computes accurate two-sample CPU% and full
/// descendant-tree RSS/PID counts without allocating a fresh OS process table on every tick.
pub struct ProcessTreeSampler {
    system: System,
}

impl Default for ProcessTreeSampler {
    fn default() -> Self {
        Self::new()
    }
}

impl ProcessTreeSampler {
    pub fn new() -> Self {
        Self {
            system: System::new(),
        }
    }

    pub fn sample_roots(
        &mut self,
        root_pids: &[u32],
    ) -> std::collections::BTreeMap<u32, ProcessTreeSample> {
        let mut out = std::collections::BTreeMap::new();
        if root_pids.is_empty() {
            return out;
        }
        self.system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().with_memory().with_cpu(),
        );
        let procs = self.system.processes();
        let mut children_by_parent: std::collections::HashMap<u32, Vec<u32>> =
            std::collections::HashMap::new();
        for (pid, proc_info) in procs {
            if proc_info.thread_kind().is_some() {
                continue;
            }
            if let Some(ppid) = proc_info.parent() {
                children_by_parent
                    .entry(ppid.as_u32())
                    .or_default()
                    .push(pid.as_u32());
            }
        }
        for &root in root_pids {
            if !procs.contains_key(&Pid::from_u32(root)) {
                continue;
            }
            let mut visited = BTreeSet::new();
            let mut queue = std::collections::VecDeque::new();
            visited.insert(root);
            queue.push_back(root);
            let mut rss_bytes = 0u64;
            let mut cpu_percent = 0.0f32;
            let mut process_count = 0u32;
            while let Some(cur) = queue.pop_front() {
                if let Some(p) = procs.get(&Pid::from_u32(cur))
                    && (cur == root || p.thread_kind().is_none())
                {
                    rss_bytes = rss_bytes.saturating_add(p.memory());
                    let cpu = p.cpu_usage();
                    if cpu.is_finite() && cpu >= 0.0 {
                        cpu_percent += cpu;
                    }
                    process_count = process_count.saturating_add(1);
                }
                if let Some(kids) = children_by_parent.get(&cur) {
                    for &kid in kids {
                        if visited.insert(kid) {
                            queue.push_back(kid);
                        }
                    }
                }
            }
            out.insert(
                root,
                ProcessTreeSample {
                    rss_bytes,
                    cpu_percent: (cpu_percent * 10.0).round() / 10.0,
                    process_count,
                },
            );
        }
        out
    }
}

/// Formats a byte count compactly for CLI/TUI/lifecycle displays (e.g. `512Ki`, `142Mi`, `1.5Gi`).
pub fn format_bytes_compact(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GIB {
        format!("{:.1}Gi", b / GIB)
    } else if b >= MIB {
        format!("{:.0}Mi", b / MIB)
    } else if b >= KIB {
        format!("{:.0}Ki", b / KIB)
    } else {
        format!("{bytes}B")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn classifies_wildcard_bind_addresses() {
        assert!(is_wildcard_bind_addr("0.0.0.0"));
        assert!(is_wildcard_bind_addr("::"));
        assert!(is_wildcard_bind_addr("[::]"));
        assert!(is_wildcard_bind_addr("*"));
        assert!(is_wildcard_bind_addr("::ffff:0.0.0.0"));

        assert!(!is_wildcard_bind_addr("127.0.0.1"));
        assert!(!is_wildcard_bind_addr("::1"));
        assert!(!is_wildcard_bind_addr("[::1]"));
        assert!(!is_wildcard_bind_addr("::ffff:127.0.0.1"));
        assert!(!is_wildcard_bind_addr("192.168.1.10"));
        assert!(!is_wildcard_bind_addr("localhost"));
        assert!(!is_wildcard_bind_addr(""));
    }

    #[test]
    fn parses_proc_net_tcp_and_tcp6_bind_addresses_and_wildcards() {
        let ipv4_sample = "\
  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 0100007F:1538 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 45678 1 00000000 100 0 0 10 0
   1: 00000000:1004 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 98765 1 00000000 100 0 0 10 0
   2: 0100007F:C350 0100007F:1538 01 00000000:00000000 00:00000000 00000000  1000        0 11111 1 00000000 100 0 0 10 0
";
        let v4 = parse_proc_net_tcp_listeners(ipv4_sample);
        assert_eq!(v4.len(), 2);
        assert_eq!(v4[0].port, 5432);
        assert_eq!(v4[0].inode, 45678);
        assert_eq!(v4[0].bind_addr.as_deref(), Some("127.0.0.1"));
        assert!(!v4[0].is_wildcard);
        assert_eq!(v4[1].port, 4100);
        assert_eq!(v4[1].inode, 98765);
        assert_eq!(v4[1].bind_addr.as_deref(), Some("0.0.0.0"));
        assert!(v4[1].is_wildcard);

        let ipv6_sample = "\
  sl  local_address                         remote_address                        st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 00000000000000000000000001000000:0BDC 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 20001 1 00000000 100 0 0 10 0
   1: 00000000000000000000000000000000:0BDD 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 20002 1 00000000 100 0 0 10 0
   2: 0000000000000000FFFF00000100007F:0BDE 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 20003 1 00000000 100 0 0 10 0
";
        let v6 = parse_proc_net_tcp_listeners(ipv6_sample);
        assert_eq!(v6.len(), 3);
        assert_eq!(v6[0].port, 3036);
        assert_eq!(v6[0].bind_addr.as_deref(), Some("::1"));
        assert!(!v6[0].is_wildcard);
        assert_eq!(v6[1].port, 3037);
        assert_eq!(v6[1].bind_addr.as_deref(), Some("::"));
        assert!(v6[1].is_wildcard);
        assert_eq!(v6[2].port, 3038);
        assert_eq!(v6[2].bind_addr.as_deref(), Some("::ffff:127.0.0.1"));
        assert!(!v6[2].is_wildcard);
    }

    #[test]
    fn snapshot_captures_live_loopback_and_wildcard_bind_addresses() {
        let lo4 = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let lo4_port = lo4.local_addr().unwrap().port();
        let any4 = TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)).unwrap();
        let any4_port = any4.local_addr().unwrap().port();
        let lo6 = TcpListener::bind((Ipv6Addr::LOCALHOST, 0)).ok();
        let any6 = TcpListener::bind((Ipv6Addr::UNSPECIFIED, 0)).ok();

        let snap = SystemProcessSnapshot::capture();
        if snap.probe_restricted {
            return;
        }
        let mine = snap.find_listening_sockets_for_tree(std::process::id());

        let found_lo4 = mine
            .iter()
            .find(|s| s.port == lo4_port)
            .expect("expected loopback IPv4 listener");
        assert_eq!(found_lo4.bind_addr.as_deref(), Some("127.0.0.1"));
        assert!(!found_lo4.is_wildcard);

        let found_any4 = mine
            .iter()
            .find(|s| s.port == any4_port)
            .expect("expected wildcard IPv4 listener");
        assert_eq!(found_any4.bind_addr.as_deref(), Some("0.0.0.0"));
        assert!(found_any4.is_wildcard);

        if let Some(ref listener) = lo6 {
            let port = listener.local_addr().unwrap().port();
            let found = mine
                .iter()
                .find(|s| s.port == port)
                .expect("expected loopback IPv6 listener");
            assert_eq!(found.bind_addr.as_deref(), Some("::1"));
            assert!(!found.is_wildcard);
        }
        if let Some(ref listener) = any6 {
            let port = listener.local_addr().unwrap().port();
            let found = mine
                .iter()
                .find(|s| s.port == port)
                .expect("expected wildcard IPv6 listener");
            assert_eq!(found.bind_addr.as_deref(), Some("::"));
            assert!(found.is_wildcard);
        }
    }

    #[test]
    fn process_tree_sampler_reports_current_process_rss_and_count() {
        let mut sampler = ProcessTreeSampler::new();
        let pid = std::process::id();
        let samples = sampler.sample_roots(&[pid]);
        let mine = samples
            .get(&pid)
            .expect("current process should be sampled");
        assert!(mine.rss_bytes > 0, "expected positive RSS: {mine:?}");
        assert!(mine.process_count >= 1);
        assert_eq!(format_bytes_compact(512 * 1024), "512Ki");
        assert_eq!(format_bytes_compact(142 * 1024 * 1024), "142Mi");
        assert_eq!(format_bytes_compact(2 * 1024 * 1024 * 1024), "2.0Gi");
    }

    #[test]
    fn process_tree_sampler_does_not_multiply_rss_or_count_across_threads() {
        use std::sync::{Arc, Barrier};

        let barrier_ready = Arc::new(Barrier::new(9));
        let barrier_exit = Arc::new(Barrier::new(9));
        let mut handles = Vec::with_capacity(8);
        for _ in 0..8 {
            let ready = Arc::clone(&barrier_ready);
            let exit = Arc::clone(&barrier_exit);
            handles.push(std::thread::spawn(move || {
                ready.wait();
                exit.wait();
            }));
        }
        barrier_ready.wait();

        let mut sampler = ProcessTreeSampler::new();
        let pid = std::process::id();
        let sample = sampler
            .sample_roots(&[pid])
            .remove(&pid)
            .expect("current process should be sampled");

        barrier_exit.wait();
        for h in handles {
            h.join().expect("worker thread should exit cleanly");
        }

        // On Linux, OS threads in `/proc/<pid>/task/<tid>` share TGID memory and must not
        // inflate `process_count` or multiply `rss_bytes` by thread count.
        assert!(
            sample.process_count < 8,
            "threads must not be counted as separate processes: {sample:?}"
        );
        assert!(sample.rss_bytes > 0, "expected positive RSS: {sample:?}");
    }
}
