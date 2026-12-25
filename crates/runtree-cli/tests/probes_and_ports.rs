mod common;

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
        .env_remove("RUNTREE_HOME")
        .env("HOME", state)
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
    common::free_port()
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

#[test]
fn loopback_pinned_ready_health_and_verify_probes_with_public_url() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state = tmp.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    fs::create_dir(&repo).unwrap();

    fs::write(
        repo.join("srv.py"),
        r#"import http.server, os, socketserver

class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        body = b"LOOPBACK_PROBE_OK"
        self.send_response(200)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def log_message(self, *args): pass

class Server(socketserver.ThreadingTCPServer):
    allow_reuse_address = True
    daemon_threads = True

with Server(("127.0.0.1", int(os.environ["PORT"])), Handler) as s:
    s.serve_forever()
"#,
    )
    .unwrap();

    let proxy_port = free_port();

    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"
version: 1
project: loopback-probes
routing:
  mode: proxy
  https: false
  port: {proxy_port}
services:
  proxied:
    environments:
      local:
        command: "python3 srv.py"
        route: true
        ready:
          http: "{{{{ origin }}}}/health"
          bodyContains: "LOOPBACK_PROBE_OK"
          timeout: 10s
        health:
          http: "{{{{ origin }}}}/health"
          interval: 1s
          timeout: 2s
        verify:
          check:
            http: "{{{{ origin }}}}/info"
            bodyContains: "LOOPBACK_PROBE_OK"
  direct_svc:
    environments:
      local:
        command: "python3 srv.py"
        route:
          mode: direct
        ready:
          http: "{{{{ origin }}}}/health"
          bodyContains: "LOOPBACK_PROBE_OK"
          timeout: 10s
        health:
          http: "{{{{ origin }}}}/health"
          interval: 1s
          timeout: 2s
        verify:
          check:
            http: "{{{{ origin }}}}/info"
            bodyContains: "LOOPBACK_PROBE_OK"
"#
        ),
    )
    .unwrap();

    // Non-existent `.invalid` public preview URL with `{port}` — all 3 probes (ready, health, verify)
    // must stay pinned to loopback 127.0.0.1 and pass in both proxy and direct modes!
    let out = state_command(&state)
        .current_dir(&repo)
        .env("RUNTREE_PUBLIC_URL", "https://{port}-nonexistent.invalid")
        .args([
            "start",
            "proxied=local",
            "direct_svc=local",
            "--compact",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "loopback-pinned start failed: stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let started: Value = serde_json::from_slice(&out.stdout).unwrap();
    let run_id = started["id"].as_str().unwrap().to_string();
    assert_eq!(started["verify"]["status"], "passed");
    assert_eq!(started["verify"]["passed"], 2);

    // Wait for continuous health monitor to record `healthy` on BOTH proxied and direct services.
    let mut both_healthy = false;
    for _ in 0..40 {
        let (_, st) = run_json(
            &state,
            &repo,
            &["status", "--id", &run_id, "--compact", "--json"],
        );
        let p_h = st["deployments"][0]["services"]["proxied"]["health"].as_str();
        let d_h = st["deployments"][0]["services"]["direct_svc"]["health"].as_str();
        if p_h == Some("healthy") && d_h == Some("healthy") {
            both_healthy = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(
        both_healthy,
        "continuous health probes must stay loopback-pinned and reach healthy for proxy & direct"
    );

    // Standalone `runtree verify` must also stay loopback-pinned and pass.
    let v_out = state_command(&state)
        .current_dir(&repo)
        .env("RUNTREE_PUBLIC_URL", "https://{port}-nonexistent.invalid")
        .args(["verify", "--id", &run_id, "--compact", "--json"])
        .output()
        .unwrap();
    assert_eq!(v_out.status.code(), Some(0));

    let _ = run_json(
        &state,
        &repo,
        &["stop", "--id", &run_id, "--compact", "--json"],
    );
}

#[test]
fn live_process_telemetry_and_memory_limit_actions() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state = tmp.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    fs::create_dir(&repo).unwrap();

    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: telemetry-limits
routing: { enabled: false }
services:
  warn_svc:
    environments:
      local:
        command: "python3 -c 'buf = bytearray(8 * 1024 * 1024); import time; time.sleep(30)'"
        limits:
          maxMemory: "1Mi"
          action: warn
  stop_svc:
    environments:
      local:
        command: "python3 -c 'buf = bytearray(8 * 1024 * 1024); import time; time.sleep(30)'"
        limits:
          maxMemory: "1Mi"
          action: stop
  restart_svc:
    environments:
      local:
        command: "python3 -c 'buf = bytearray(8 * 1024 * 1024); import time; time.sleep(30)'"
        maxRestarts: 2
        limits:
          maxMemory: "1Mi"
          action: restart
"#,
    )
    .unwrap();

    // Launch with fast 150ms telemetry interval so tests finish quickly and deterministically.
    let start_warn = state_command(&state)
        .current_dir(&repo)
        .env("RUNTREE_DAEMON_TELEMETRY_MS", "150")
        .args(["start", "warn_svc=local", "--compact", "--json"])
        .output()
        .unwrap();
    assert_eq!(start_warn.status.code(), Some(0));
    let warn_v: Value = serde_json::from_slice(&start_warn.stdout).unwrap();
    let warn_id = warn_v["id"].as_str().unwrap().to_string();

    // Poll until telemetry reports rssBytes > 0, processCount >= 1, and memoryLimitExceeded: true while still running.
    let mut warn_observed = false;
    for _ in 0..40 {
        let (_, st) = run_json(
            &state,
            &repo,
            &["status", "--id", &warn_id, "--compact", "--json"],
        );
        let svc = &st["deployments"][0]["services"]["warn_svc"];
        if svc["rssBytes"].as_u64().unwrap_or(0) > 0
            && svc["processCount"].as_u64().unwrap_or(0) >= 1
            && svc["memoryLimitExceeded"] == true
            && svc["state"] == "running"
        {
            warn_observed = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(
        warn_observed,
        "expected live rssBytes, processCount >= 1, and memoryLimitExceeded=true on warn_svc"
    );

    let (_, warn_logs) = run_json(
        &state,
        &repo,
        &["logs", "--id", &warn_id, "--include-lifecycle", "--json"],
    );
    assert!(
        warn_logs.to_string().contains("memory-limit-exceeded"),
        "expected memory-limit-exceeded lifecycle event: {warn_logs}"
    );
    let _ = run_json(
        &state,
        &repo,
        &["stop", "--id", &warn_id, "--compact", "--json"],
    );

    // Now test `action: stop` stops the over-limit process cleanly without auto-restarting.
    let start_stop = state_command(&state)
        .current_dir(&repo)
        .env("RUNTREE_DAEMON_TELEMETRY_MS", "150")
        .args(["start", "stop_svc=local", "--compact", "--json"])
        .output()
        .unwrap();
    assert_eq!(start_stop.status.code(), Some(0));
    let stop_v: Value = serde_json::from_slice(&start_stop.stdout).unwrap();
    let stop_id = stop_v["id"].as_str().unwrap().to_string();

    let mut stopped_by_limit = false;
    for _ in 0..40 {
        let (_, st) = run_json(
            &state,
            &repo,
            &["status", "--id", &stop_id, "--compact", "--json"],
        );
        let svc = &st["deployments"][0]["services"]["stop_svc"];
        if svc["state"] == "stopped" {
            stopped_by_limit = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(
        stopped_by_limit,
        "expected limits.action: stop to stop over-limit service"
    );
    let _ = run_json(
        &state,
        &repo,
        &["stop", "--id", &stop_id, "--compact", "--json"],
    );

    // Finally test `action: restart` restarts the over-limit service and increments restartCount.
    let start_restart = state_command(&state)
        .current_dir(&repo)
        .env("RUNTREE_DAEMON_TELEMETRY_MS", "150")
        .args(["start", "restart_svc=local", "--compact", "--json"])
        .output()
        .unwrap();
    assert_eq!(start_restart.status.code(), Some(0));
    let restart_v: Value = serde_json::from_slice(&start_restart.stdout).unwrap();
    let restart_id = restart_v["id"].as_str().unwrap().to_string();
    let initial_pid = restart_v["services"]["restart_svc"]["pid"].as_u64();

    let mut restarted_by_limit = false;
    for _ in 0..50 {
        let (_, st) = run_json(
            &state,
            &repo,
            &["status", "--id", &restart_id, "--compact", "--json"],
        );
        let svc = &st["deployments"][0]["services"]["restart_svc"];
        if svc["restartCount"].as_u64().unwrap_or(0) >= 1 && svc["pid"].as_u64() != initial_pid {
            restarted_by_limit = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(
        restarted_by_limit,
        "expected limits.action: restart to respawn over-limit service and increment restartCount"
    );
    let _ = run_json(
        &state,
        &repo,
        &["stop", "--id", &restart_id, "--compact", "--json"],
    );
}

#[test]
fn wildcard_preview_domain_keeps_ready_health_and_verify_probes_loopback_pinned() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state = tmp.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    init_git_repo(&repo);

    fs::write(
        repo.join("srv.py"),
        r#"import http.server, os, socketserver

class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        body = b"WILDCARD_LOOPBACK_OK"
        self.send_response(200)
        self.send_header("Content-Type", "text/plain")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def log_message(self, *args):
        pass

class S(socketserver.ThreadingTCPServer):
    allow_reuse_address = True
    daemon_threads = True

with S(("127.0.0.1", int(os.environ["PORT"])), H) as srv:
    srv.serve_forever()
"#,
    )
    .unwrap();

    let proxy_port = free_port();

    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"
version: 1
project: wild-loopback
routing:
  mode: proxy
  https: true
  port: {proxy_port}
services:
  web:
    environments:
      local:
        command: "python3 srv.py"
        route: true
        ready:
          http: "{{{{ origin }}}}/health"
          bodyContains: "WILDCARD_LOOPBACK_OK"
          timeout: 10s
        health:
          http: "{{{{ origin }}}}/health"
          interval: 1s
          timeout: 2s
        verify:
          check:
            http: "{{{{ origin }}}}/info"
            bodyContains: "WILDCARD_LOOPBACK_OK"
"#
        ),
    )
    .unwrap();

    // Non-routable fake TLD `preview.example.test` with `RUNTREE_TLS=off`:
    // `ready`, `health`, and `verify` probes must ALL stay pinned to `127.0.0.1` and pass!
    let out = state_command(&state)
        .current_dir(&repo)
        .env("RUNTREE_PUBLIC_DOMAIN", "preview.example.test")
        .env("RUNTREE_TLS", "off")
        .args(["start", "web=local", "--compact", "--json"])
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "wildcard preview domain start failed: stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let started: Value = serde_json::from_slice(&out.stdout).unwrap();
    let run_id = started["id"].as_str().unwrap().to_string();
    let web_url = started["services"]["web"]["url"].as_str().unwrap();
    assert!(
        web_url.starts_with("https://") && web_url.ends_with(".preview.example.test"),
        "expected flattened wildcard preview publicUrl: {web_url}"
    );
    assert_eq!(started["verify"]["status"], "passed");

    let mut reached_healthy = false;
    for _ in 0..40 {
        let (_, st) = run_json(
            &state,
            &repo,
            &["status", "--id", &run_id, "--compact", "--json"],
        );
        if st["deployments"][0]["services"]["web"]["health"].as_str() == Some("healthy") {
            reached_healthy = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(
        reached_healthy,
        "continuous health probe must stay loopback-pinned under RUNTREE_PUBLIC_DOMAIN"
    );

    let v_out = state_command(&state)
        .current_dir(&repo)
        .env("RUNTREE_PUBLIC_DOMAIN", "preview.example.test")
        .env("RUNTREE_TLS", "off")
        .args(["verify", "--id", &run_id, "--compact", "--json"])
        .output()
        .unwrap();
    assert_eq!(
        v_out.status.code(),
        Some(0),
        "standalone verify failed: stdout={} stderr={}",
        String::from_utf8_lossy(&v_out.stdout),
        String::from_utf8_lossy(&v_out.stderr)
    );

    let _ = run_json(
        &state,
        &repo,
        &["stop", "--id", &run_id, "--compact", "--json"],
    );
}

#[test]
fn verify_http_options_preflight_succeeds() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state = tmp.path().join("state");
    fs::create_dir(&repo).unwrap();
    run_git(&repo, &["init", "-b", "main"]);
    run_git(&repo, &["config", "user.email", "dev@example.com"]);
    run_git(&repo, &["config", "user.name", "Dev"]);
    let _guard = DaemonGuard::for_state_dir(&state);

    fs::write(
        repo.join("cors_server.py"),
        r#"import http.server, socketserver, sys
port = int(sys.argv[1])
class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b"ok")
    def do_OPTIONS(self):
        self.send_response(204)
        self.send_header("Access-Control-Allow-Origin", self.headers.get("Origin", ""))
        self.send_header("Access-Control-Allow-Methods", "GET, POST, OPTIONS")
        self.end_headers()
    def log_message(self, *args):
        pass
socketserver.TCPServer.allow_reuse_address = True
with socketserver.TCPServer(("127.0.0.1", port), Handler) as srv:
    srv.serve_forever()
"#,
    )
    .unwrap();

    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: cors-options-verify
routing:
  mode: direct
  host: 127.0.0.1
services:
  api:
    environments:
      local:
        command: "python3 cors_server.py {{ port }}"
        route: true
        ready:
          http: "{{ origin }}/"
          timeout: "5s"
          interval: "100ms"
        verify:
          cors_preflight:
            http: "{{ origin }}/v1/items"
            method: OPTIONS
            headers:
              Origin: "http://app.example.test"
              Access-Control-Request-Method: "POST"
            status: 204
            responseHeaders:
              access-control-allow-origin: "http://app.example.test"
              access-control-allow-methods: "GET, POST, OPTIONS"
"#,
    )
    .unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "init"]);

    let (code, started) = run_json(
        &state,
        &repo,
        &["start", "api=local", "--compact", "--json"],
    );
    assert_eq!(code, 0, "expected OPTIONS verify start to pass: {started}");
    assert_eq!(started["verify"]["status"], "passed");

    let run_id = started["id"].as_str().unwrap();
    let _ = run_json(
        &state,
        &repo,
        &["stop", "--id", run_id, "--compact", "--json"],
    );
}
