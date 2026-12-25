#![allow(dead_code)]

use serde_json::Value;
use std::fs;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};

/// RAII test guard ensuring isolated test daemons are ALWAYS shut down (even on panic/assertion failure).
/// Declare AFTER `TempDir` so Rust drops this guard BEFORE removing the temporary directory.
pub struct DaemonGuard {
    state_dir: Option<PathBuf>,
    socket_path: Option<PathBuf>,
}

impl DaemonGuard {
    pub fn for_socket(sock: &Path) -> Self {
        Self {
            state_dir: None,
            socket_path: Some(sock.to_path_buf()),
        }
    }

    pub fn for_state_dir(dir: &Path) -> Self {
        Self {
            state_dir: Some(dir.to_path_buf()),
            socket_path: None,
        }
    }
}

impl Drop for DaemonGuard {
    fn drop(&mut self) {
        let (mut cmd, meta_path) = if let Some(ref dir) = self.state_dir {
            (state_command(dir), Some(dir.join("daemon.json")))
        } else if let Some(ref sock) = self.socket_path {
            let mut cmd = Command::new(runtree_bin());
            cmd.env_remove("RUNTREE_HOME")
                .env("RUNTREE_DAEMON_SOCKET", sock);
            if let Some(parent) = sock.parent() {
                cmd.env("HOME", parent);
            }
            (cmd, sock.parent().map(|p| p.join("daemon.json")))
        } else {
            return;
        };
        let _ = cmd.args(["daemon", "stop", "--json"]).output();

        // Fallback: if the daemon failed to respond (e.g. sandbox EPERM), terminate PID from daemon.json
        if let Some(mp) = meta_path
            && let Ok(raw) = fs::read_to_string(&mp)
            && let Ok(v) = serde_json::from_str::<Value>(&raw)
            && let Some(pid) = v["pid"].as_u64()
            && pid > 1
        {
            let _ = Command::new("kill")
                .args(["-TERM", &pid.to_string()])
                .output();
        }
    }
}

pub struct ChildGuard(pub Option<Child>);

impl ChildGuard {
    pub fn new(child: Child) -> Self {
        Self(Some(child))
    }

    pub fn id(&self) -> u32 {
        self.0.as_ref().expect("child present").id()
    }

    pub fn take(mut self) -> Child {
        self.0.take().expect("child present")
    }
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

pub fn runtree_bin() -> &'static str {
    env!("CARGO_BIN_EXE_runtree")
}

/// Builds a `runtree` command with isolated `HOME`, clearing `RUNTREE_DAEMON_SOCKET`
/// and `RUNTREE_HOME` without passing `--state-dir` (for stateless commands, custom
/// `RUNTREE_DAEMON_SOCKET`/`RUNTREE_HOME` tests, and ephemeral `ci`/`start --ephemeral`).
pub fn runtree_cmd(home: &Path) -> Command {
    let mut cmd = Command::new(runtree_bin());
    cmd.env_remove("RUNTREE_DAEMON_SOCKET")
        .env_remove("RUNTREE_HOME")
        .env("HOME", home);
    cmd
}

pub fn state_command(state: &Path) -> Command {
    let mut cmd = runtree_cmd(state);
    cmd.arg("--state-dir").arg(state);
    cmd
}

/// Returns the isolated machine-wide user config path (`$HOME/.runtree/config.yaml`)
/// used by [`state_command`].
pub fn machine_config_path(state: &Path) -> PathBuf {
    state.join(".runtree").join("config.yaml")
}

/// Writes an isolated `$HOME/.runtree/config.yaml` under `state` with private permissions
/// (`0o700` on `$HOME/.runtree`, `0o600` on `config.yaml`) matching runtree's security checks.
#[cfg(unix)]
pub fn write_machine_config(state: &Path, yaml: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let dir = state.join(".runtree");
    fs::create_dir_all(&dir).unwrap();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
    let path = dir.join("config.yaml");
    fs::write(&path, yaml).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    path
}

/// Allocates a collision-free loopback port outside the macOS/Linux OS ephemeral ranges
/// (`32768..=65535`) so parallel integration tests never race over dropped port-0 sockets.
pub fn free_port() -> u16 {
    use std::sync::atomic::{AtomicU16, Ordering};
    static NEXT_OFFSET: AtomicU16 = AtomicU16::new(0);
    const BASE: u16 = 20_000;
    const SPAN: u16 = 11_000;

    let pid_seed = (std::process::id() as u16).wrapping_mul(137);
    for _ in 0..SPAN {
        let offset = NEXT_OFFSET.fetch_add(1, Ordering::Relaxed);
        let candidate = BASE + (pid_seed.wrapping_add(offset) % SPAN);
        if TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, candidate)).is_ok()
            && TcpListener::bind((std::net::Ipv6Addr::LOCALHOST, candidate)).is_ok()
        {
            return candidate;
        }
    }
    panic!("exhausted test loopback port range");
}

// HTTPServer (including `python3 -m http.server`) calls getfqdn between bind
// and listen. That lookup can outlast the readiness deadline on macOS runners.
pub fn install_loopback_server(root: &Path) {
    fs::write(
        root.join("loopback.py"),
        r#"import http.server, socketserver, sys

class Server(socketserver.ThreadingTCPServer):
    allow_reuse_address = True
    daemon_threads = True

def serve(port, handler=http.server.SimpleHTTPRequestHandler):
    with Server(("127.0.0.1", port), handler) as server:
        if port == 0:
            print(server.server_address[1], flush=True)
        server.serve_forever()

if __name__ == "__main__":
    serve(int(sys.argv[1]))
"#,
    )
    .unwrap();
}

pub fn run_git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .expect("git exec");
    assert!(
        out.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
}

pub fn personal_file(repo: &Path, state: &Path) -> std::path::PathBuf {
    let report = cli_json(repo, state, &["inspect", "config", "--paths"], 0);
    let path = std::path::PathBuf::from(report["personal"]["path"].as_str().unwrap());
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    path
}

pub fn cli_json(repo: &Path, state: &Path, args: &[&str], exit: i32) -> Value {
    cli_json_with_env(repo, state, args, &[], exit)
}

pub fn cli_json_with_env(
    repo: &Path,
    state: &Path,
    args: &[&str],
    envs: &[(&str, &str)],
    exit: i32,
) -> Value {
    let mut cmd = state_command(state);
    cmd.current_dir(repo).arg("--json").args(args);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let output = cmd.output().unwrap();
    assert_eq!(output.status.code(), Some(exit), "{args:?}: {output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

pub fn init_preparation_repo(repo: &Path) {
    run_git(repo, &["init", "-b", "main"]);
    run_git(
        repo,
        &[
            "-c",
            "user.name=Dev",
            "-c",
            "user.email=d@example.org",
            "commit",
            "--allow-empty",
            "-m",
            "fixture",
        ],
    );
}

#[cfg(unix)]
pub fn write_executable_script(path: &Path, content: &str) {
    use std::os::unix::fs::PermissionsExt;
    fs::write(path, content).unwrap();
    let mut perms = fs::metadata(path).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(path, perms).unwrap();
}
