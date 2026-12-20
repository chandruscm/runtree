use regex::Regex;
use std::collections::{BTreeMap, BTreeSet};
use std::net::{SocketAddr, TcpStream};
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

#[derive(Debug, Clone)]
pub struct ListeningSocket {
    pub pid: u32,
    pub port: u16,
    pub process_name: String,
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
            if visited.insert(pid) {
                if let Some(kids) = children_map.get(&pid) {
                    stack.extend(kids.iter().copied());
                }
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
            if visited.insert(pid) {
                if let Some(kids) = children_map.get(&pid) {
                    stack.extend(kids.iter().copied());
                }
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
        let tree = self.collect_descendants(&[root_pid]);
        let mut ports: BTreeSet<u16> = BTreeSet::new();
        for l in &self.listeners {
            if tree.contains(&l.pid) {
                ports.insert(l.port);
            }
        }
        ports.into_iter().collect()
    }
}

/// Parses Linux `/proc/net/tcp` or `/proc/net/tcp6` contents and extracts `(local_port, socket_inode)`
/// pairs for every row in `TCP_LISTEN` state (`0A`). Pure function testable on all platforms.
pub fn parse_proc_net_tcp_listening_inodes(content: &str) -> Vec<(u16, u64)> {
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
        let Some((_, hex_port)) = cols[1].rsplit_once(':') else {
            continue;
        };
        let Ok(port) = u16::from_str_radix(hex_port, 16) else {
            continue;
        };
        let Ok(inode) = cols[9].parse::<u64>() else {
            continue;
        };
        if port > 0 && inode > 0 {
            out.push((port, inode));
        }
    }
    out
}

#[cfg(target_os = "linux")]
fn list_listening_sockets(
    _: &BTreeMap<u32, OsProcessInfo>,
) -> std::io::Result<Vec<ListeningSocket>> {
    use std::collections::HashMap;
    use std::fs;

    let mut read_any_table = false;
    let mut last_error = None;
    let mut inode_ports: HashMap<u64, Vec<u16>> = HashMap::new();
    for path in ["/proc/net/tcp", "/proc/net/tcp6"] {
        let content = match fs::read_to_string(path) {
            Ok(content) => content,
            Err(error) => {
                last_error = Some(error);
                continue;
            }
        };
        read_any_table = true;
        for (port, inode) in parse_proc_net_tcp_listening_inodes(&content) {
            inode_ports.entry(inode).or_default().push(port);
        }
    }
    if !read_any_table {
        return Err(last_error.expect("both socket tables failed"));
    }
    if inode_ports.is_empty() {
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
            if let Some(ports) = inode_ports.get(&inode) {
                let cname = proc_name.get_or_insert_with(|| {
                    fs::read_to_string(entry.path().join("comm"))
                        .map(|s| s.trim().to_string())
                        .unwrap_or_default()
                });
                for &port in ports {
                    results.push(ListeningSocket {
                        pid,
                        port,
                        process_name: cname.clone(),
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
    unsafe extern "C" {
        fn runtree_tcp_listener_port(pid: i32, fd: i32) -> i32;
    }

    // Reuse a single descriptor buffer. A full buffer may indicate truncation.
    let empty = libc::proc_fdinfo {
        proc_fd: 0,
        proc_fdtype: 0,
    };
    let mut fds = vec![empty; 128];
    let mut results = Vec::new();
    for (&pid, process) in processes {
        let count = loop {
            // SAFETY: proc_pidinfo gets a writable, aligned slice and its exact
            // byte capacity, bounded below i32::MAX. No pointer is retained.
            let bytes = unsafe {
                libc::proc_pidinfo(
                    pid as i32,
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
            // SAFETY: scalar inputs; the SDK shim owns its output structure.
            let port = unsafe { runtree_tcp_listener_port(pid as i32, fd.proc_fd) };
            if port > 0 {
                results.push(ListeningSocket {
                    pid,
                    port: port as u16,
                    process_name: process
                        .command
                        .split_whitespace()
                        .next()
                        .unwrap_or_default()
                        .into(),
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
    if trimmed.starts_with('/') {
        if let Some(last_slash) = trimmed[1..].rfind('/') {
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
