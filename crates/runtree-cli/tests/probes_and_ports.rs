use serde_json::Value;
use std::fs;
use std::net::{Ipv4Addr, Ipv6Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::Command;
use tempfile::TempDir;

/// RAII test guard ensuring isolated test daemons are always shut down even on panic.
/// Declare AFTER `TempDir` so Rust drops this guard BEFORE removing the temporary directory.
struct DaemonGuard {
    state_dir: PathBuf,
}

impl DaemonGuard {
    fn for_state_dir(dir: &Path) -> Self {
        Self {
            state_dir: dir.to_path_buf(),
        }
    }
}

impl Drop for DaemonGuard {
    fn drop(&mut self) {
        let _ = state_command(&self.state_dir)
            .args(["daemon", "stop", "--json"])
            .output();

        let meta_path = self.state_dir.join("daemon.json");
        if let Ok(raw) = fs::read_to_string(&meta_path)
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

fn runtree_bin() -> &'static str {
    env!("CARGO_BIN_EXE_runtree")
}

fn state_command(state: &Path) -> Command {
    let mut cmd = Command::new(runtree_bin());
    cmd.env_remove("RUNTREE_DAEMON_SOCKET")
        .arg("--state-dir")
        .arg(state);
    cmd
}

fn run_json(state: &Path, cwd: &Path, args: &[&str]) -> (i32, Value) {
    let out = state_command(state)
        .current_dir(cwd)
        .args(args)
        .output()
        .expect("run runtree");
    let code = out.status.code().unwrap_or(-1);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    let parsed: Value = serde_json::from_str(&stdout).unwrap_or_else(|e| {
        panic!("invalid JSON from `runtree {args:?}` (exit {code}): {e}\nstdout:\n{stdout}\nstderr:\n{stderr}")
    });
    (code, parsed)
}

fn run_git(dir: &Path, args: &[&str]) {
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

fn init_git_repo(repo: &Path) {
    fs::create_dir_all(repo).unwrap();
    run_git(repo, &["init", "-b", "main"]);
    run_git(repo, &["config", "user.name", "Test"]);
    run_git(repo, &["config", "user.email", "test@example.com"]);
}

fn install_tcp_server_script(repo: &Path) {
    fs::write(
        repo.join("tcp_server.py"),
        r#"import os, signal, socket, sys, time

host = sys.argv[1]
port = int(sys.argv[2])

family = socket.AF_INET6 if ":" in host else socket.AF_INET
sock = socket.socket(family, socket.SOCK_STREAM)
sock.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
if family == socket.AF_INET6 and hasattr(socket, "IPV6_V6ONLY"):
    sock.setsockopt(socket.IPPROTO_IPV6, socket.IPV6_V6ONLY, 1)
sock.bind((host, port))
sock.listen(16)

running = True
def stop(*_):
    global running
    running = False
    try:
        sock.close()
    except OSError:
        pass

signal.signal(signal.SIGTERM, stop)
signal.signal(signal.SIGINT, stop)

while running:
    try:
        conn, _ = sock.accept()
        conn.close()
    except OSError:
        break
"#,
    )
    .unwrap();
}

fn free_port() -> u16 {
    TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

#[test]
fn ipv6_loopback_listener_passes_localhost_tcp_probe_and_ipv4_mismatch_emits_hint() {
    if TcpListener::bind((Ipv6Addr::LOCALHOST, 0)).is_err() {
        return;
    }

    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state = tmp.path().join("state");
    let _daemon = DaemonGuard::for_state_dir(&state);

    init_git_repo(&repo);
    install_tcp_server_script(&repo);

    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: ipv6-probe-demo
services:
  dual:
    environments:
      local:
        command: "python3 tcp_server.py ::1 {{ ports.srv }}"
        ports: [srv]
        ready:
          tcp: "localhost:{{ ports.srv }}"
          timeout: "5s"
          interval: "100ms"
  mismatch:
    environments:
      local:
        command: "python3 tcp_server.py ::1 {{ ports.srv }}"
        ports: [srv]
        ready:
          tcp: "127.0.0.1:{{ ports.srv }}"
          timeout: "1s"
          interval: "100ms"
"#,
    )
    .unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "init"]);

    // 1. IPv6-only `[::1]` listener passes `ready.tcp: "localhost:<port>"`.
    let (code, body) = run_json(&state, &repo, &["start", "dual=local", "--json"]);
    assert_eq!(code, 0, "expected start to succeed: {body}");
    assert_eq!(body["ok"], true, "{body}");

    let (stop_code, stop_body) = run_json(&state, &repo, &["stop", "--all", "--json"]);
    assert_eq!(stop_code, 0, "{stop_body}");

    // 2. Explicit `127.0.0.1:<port>` probe against an IPv6-only `[::1]` listener
    // times out with the address-family mismatch hint naming the listening port.
    let (fail_code, fail_body) = run_json(&state, &repo, &["start", "mismatch=local", "--json"]);
    assert_eq!(fail_code, 6, "expected ReadyTimeout (6): {fail_body}");
    assert_eq!(fail_body["error"]["code"], "SERVICE_READY_TIMEOUT");
    let hint = fail_body["error"]["hint"].as_str().unwrap_or_default();
    assert!(
        hint.contains("address-family mismatch"),
        "expected address-family mismatch hint, got: {hint}"
    );
    assert!(
        hint.contains("[::1]") || hint.contains("::1"),
        "expected IPv6 loopback mention in hint, got: {hint}"
    );
}

#[test]
fn fixed_port_conflicts_fail_before_before_start_and_hint_named_ports() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let linked = tmp.path().join("linked");
    let state = tmp.path().join("state");
    let _daemon = DaemonGuard::for_state_dir(&state);

    init_git_repo(&repo);
    install_tcp_server_script(&repo);

    // Reserve an external wildcard listener for the route.appPort pre-check test.
    let ext_route_listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)).unwrap();
    let occupied_route_port = ext_route_listener.local_addr().unwrap().port();

    // Reserve an external wildcard listener for the named port pre-check test.
    let ext_named_listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)).unwrap();
    let occupied_named_port = ext_named_listener.local_addr().unwrap().port();

    // Pick a free fixed named port that `main` will hold so `linked` collides against an active daemon pane.
    let pane_named_port = free_port();

    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"
version: 1
project: port-precheck-demo
tasks:
  mark_route:
    command: "printf ran > route_before_start.marker"
  mark_named_ext:
    command: "printf ran > named_ext_before_start.marker"
  mark_named_pane:
    command: "printf ran > named_pane_before_start.marker"
services:
  web:
    environments:
      local:
        command: "python3 tcp_server.py 127.0.0.1 $PORT"
        beforeStart: [mark_route]
        route:
          mode: direct
          appPort: {occupied_route_port}
        ready:
          tcp: "127.0.0.1:{occupied_route_port}"
  broker_ext:
    environments:
      local:
        command: "python3 tcp_server.py 127.0.0.1 {{{{ ports.broker }}}}"
        beforeStart: [mark_named_ext]
        ports:
          broker: {occupied_named_port}
        ready:
          tcp: "127.0.0.1:{occupied_named_port}"
  broker_pane:
    environments:
      local:
        command: "python3 tcp_server.py 127.0.0.1 {{{{ ports.broker }}}}"
        beforeStart: [mark_named_pane]
        ports:
          broker: {pane_named_port}
        ready:
          tcp: "127.0.0.1:{pane_named_port}"
"#
        ),
    )
    .unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "init"]);
    run_git(
        &repo,
        &["worktree", "add", "-b", "feat", linked.to_str().unwrap()],
    );

    // 1. Fixed `route.appPort` occupied by wildcard listener fails BEFORE `beforeStart`.
    let (code, body) = run_json(&state, &repo, &["start", "web=local", "--json"]);
    assert_eq!(code, 5, "expected Conflict (5): {body}");
    assert_eq!(body["error"]["code"], "PORT_IN_USE");
    assert!(
        !repo.join("route_before_start.marker").exists(),
        "beforeStart must NOT execute when fixed route.appPort is occupied"
    );
    let route_hint = body["error"]["hint"].as_str().unwrap_or_default();
    assert!(route_hint.contains("route.appPort"), "{route_hint}");

    // 2. Fixed named port occupied by wildcard listener fails BEFORE `beforeStart`
    // and hints `ports.broker` (NOT `route.appPort`).
    let (code, body) = run_json(&state, &repo, &["start", "broker_ext=local", "--json"]);
    assert_eq!(code, 5, "expected Conflict (5): {body}");
    assert_eq!(body["error"]["code"], "PORT_IN_USE");
    assert!(
        !repo.join("named_ext_before_start.marker").exists(),
        "beforeStart must NOT execute when fixed named port is occupied"
    );
    let named_hint = body["error"]["hint"].as_str().unwrap_or_default();
    assert!(named_hint.contains("ports.broker"), "{named_hint}");
    assert!(!named_hint.contains("route.appPort"), "{named_hint}");

    // 3. Active daemon pane in `main` holding fixed named port causes `linked` worktree
    // to fail BEFORE `beforeStart` runs, with a `ports.broker` hint (NOT `route.appPort`).
    let (start_code, start_body) =
        run_json(&state, &repo, &["start", "broker_pane=local", "--json"]);
    assert_eq!(start_code, 0, "{start_body}");
    assert!(repo.join("named_pane_before_start.marker").exists());

    let (wt_code, wt_body) = run_json(&state, &linked, &["start", "broker_pane=local", "--json"]);
    assert_eq!(wt_code, 5, "expected Conflict (5): {wt_body}");
    assert_eq!(wt_body["error"]["code"], "PORT_IN_USE");
    assert!(
        !linked.join("named_pane_before_start.marker").exists(),
        "beforeStart in linked worktree must NOT execute when active pane holds the fixed port"
    );
    let pane_hint = wt_body["error"]["hint"].as_str().unwrap_or_default();
    assert!(pane_hint.contains("ports.broker"), "{pane_hint}");
    assert!(!pane_hint.contains("route.appPort"), "{pane_hint}");

    drop(ext_route_listener);
    drop(ext_named_listener);
}

#[test]
fn wildcard_bind_emits_non_fatal_note_only_when_loopback_expected() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let remote_repo = tmp.path().join("remote-repo");
    let state = tmp.path().join("state");
    let _daemon = DaemonGuard::for_state_dir(&state);

    init_git_repo(&repo);
    install_tcp_server_script(&repo);
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: wildcard-warn-demo
services:
  wild:
    environments:
      local:
        command: "python3 tcp_server.py 0.0.0.0 $PORT"
        route:
          mode: direct
        ready:
          tcp: "127.0.0.1:{{ port }}"
          timeout: "5s"
          interval: "100ms"
  safe:
    environments:
      local:
        command: "python3 tcp_server.py 127.0.0.1 $PORT"
        route:
          mode: direct
        ready:
          tcp: "127.0.0.1:{{ port }}"
          timeout: "5s"
          interval: "100ms"
"#,
    )
    .unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "init"]);

    // 1. Wildcard bind on loopback-expected service starts non-fatally and attaches a warning note.
    let (code, body) = run_json(&state, &repo, &["start", "wild=local", "--json"]);
    assert_eq!(code, 0, "wildcard warning must be non-fatal: {body}");
    assert_eq!(body["ok"], true, "{body}");
    let wild_svc = &body["services"]["wild"];
    assert!(wild_svc.is_object(), "expected wild service object: {body}");
    let wild_port = wild_svc["port"]
        .as_u64()
        .unwrap_or_else(|| panic!("expected port in {wild_svc}"));
    let note = wild_svc["note"]
        .as_str()
        .unwrap_or_else(|| panic!("expected wildcard warning note in {wild_svc}"));
    assert!(
        note.contains(&format!("0.0.0.0:{wild_port}")),
        "expected wildcard endpoint in note: {note}"
    );
    assert!(
        note.contains("loopback-only"),
        "expected loopback expectation explanation in note: {note}"
    );

    // 2. Loopback bind on loopback-expected service emits no wildcard warning note.
    let (safe_code, safe_body) = run_json(&state, &repo, &["start", "safe=local", "--json"]);
    assert_eq!(safe_code, 0, "{safe_body}");
    let safe_svc = &safe_body["services"]["safe"];
    assert!(
        safe_svc.is_object(),
        "expected safe service object: {safe_body}"
    );
    assert!(
        safe_svc["note"].is_null(),
        "loopback listener must not emit wildcard warning: {safe_svc}"
    );

    // 3. Explicit remote `routing.bind: "0.0.0.0"` suppresses the wildcard warning note.
    init_git_repo(&remote_repo);
    install_tcp_server_script(&remote_repo);
    fs::write(
        remote_repo.join("runtree.yaml"),
        r#"
version: 1
project: remote-bind-demo
routing:
  bind: "0.0.0.0"
services:
  wild:
    environments:
      local:
        command: "python3 tcp_server.py 0.0.0.0 $PORT"
        route:
          mode: direct
        ready:
          tcp: "127.0.0.1:{{ port }}"
          timeout: "5s"
          interval: "100ms"
"#,
    )
    .unwrap();
    run_git(&remote_repo, &["add", "."]);
    run_git(&remote_repo, &["commit", "-m", "init"]);

    let (rem_code, rem_body) = run_json(&state, &remote_repo, &["start", "wild=local", "--json"]);
    assert_eq!(rem_code, 0, "{rem_body}");
    let rem_svc = &rem_body["services"]["wild"];
    assert!(
        rem_svc.is_object(),
        "expected remote wild service object: {rem_body}"
    );
    assert!(
        rem_svc["note"].is_null(),
        "explicit remote routing.bind must suppress wildcard warning: {rem_svc}"
    );
}

#[test]
fn fixed_port_conflict_fails_before_prepare_tasks_execute() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let linked = tmp.path().join("linked");
    let state = tmp.path().join("state");
    fs::create_dir_all(&state).unwrap();
    let _daemon = DaemonGuard::for_state_dir(&state);

    init_git_repo(&repo);
    install_tcp_server_script(&repo);

    let ext_listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let ext_port = ext_listener.local_addr().unwrap().port();
    let pane_port = {
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        l.local_addr().unwrap().port()
    };

    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"
version: 1
project: preflight-prepare-demo
routing:
  mode: direct
  host: 127.0.0.1
tasks:
  prep_route:
    scope: worktree
    command: "touch prep_route.marker"
  prep_named:
    scope: worktree
    command: "touch prep_named.marker"
  prep_reuse:
    scope: worktree
    command: "touch prep_reuse.marker"
services:
  web:
    environments:
      local:
        command: "python3 tcp_server.py 127.0.0.1 $PORT"
        prepare: [prep_route]
        route:
          mode: direct
          appPort: {pane_port}
        ready:
          tcp: "127.0.0.1:{pane_port}"
          timeout: "5s"
          interval: "100ms"
  broker:
    environments:
      local:
        command: "python3 tcp_server.py 127.0.0.1 {{{{ ports.broker }}}}"
        prepare: [prep_named]
        ports:
          broker: {ext_port}
        ready:
          tcp: "127.0.0.1:{ext_port}"
  reusable:
    environments:
      local:
        command: "python3 tcp_server.py 127.0.0.1 {{{{ ports.broker }}}}"
        prepare: [prep_reuse]
        ports:
          broker: {ext_port}
        reuseExternal:
          port: {ext_port}
          matchCwd: false
        ready:
          tcp: "127.0.0.1:{ext_port}"
"#
        ),
    )
    .unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "init"]);
    run_git(
        &repo,
        &[
            "worktree",
            "add",
            "-b",
            "feat-preflight",
            linked.to_str().unwrap(),
        ],
    );

    // 1. External listener holding fixed named port rejects BEFORE `prepare` executes.
    let (ext_code, ext_body) = run_json(&state, &repo, &["start", "broker=local", "--json"]);
    assert_eq!(ext_code, 5, "expected PORT_IN_USE (5): {ext_body}");
    assert_eq!(ext_body["error"]["code"], "PORT_IN_USE");
    assert!(
        !repo.join("prep_named.marker").exists(),
        "prepare task must NOT execute when fixed named port is already occupied"
    );

    // 2. Service with `reuseExternal` on the same external listener is NOT blocked by preflight.
    let (reuse_code, reuse_body) = run_json(&state, &repo, &["start", "reusable=local", "--json"]);
    assert_eq!(
        reuse_code, 0,
        "expected external reuse to pass: {reuse_body}"
    );
    assert!(
        repo.join("prep_reuse.marker").exists(),
        "prepare task should execute for eligible external reuse"
    );

    // 3. Active daemon pane in `main` holding fixed `route.appPort` causes `linked` worktree
    //    to fail BEFORE `prepare` executes in `linked`.
    let (main_code, main_body) = run_json(&state, &repo, &["start", "web=local", "--json"]);
    assert_eq!(main_code, 0, "{main_body}");
    assert!(repo.join("prep_route.marker").exists());

    let (wt_code, wt_body) = run_json(&state, &linked, &["start", "web=local", "--json"]);
    assert_eq!(wt_code, 5, "expected PORT_IN_USE (5): {wt_body}");
    assert_eq!(wt_body["error"]["code"], "PORT_IN_USE");
    assert!(
        !linked.join("prep_route.marker").exists(),
        "prepare task in linked worktree must NOT execute when active pane holds fixed appPort"
    );

    drop(ext_listener);
}
