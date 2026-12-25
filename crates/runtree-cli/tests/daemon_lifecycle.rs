use serde_json::Value;
use std::fs;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use tempfile::TempDir;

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

struct ChildGuard(Option<Child>);

impl ChildGuard {
    fn new(child: Child) -> Self {
        Self(Some(child))
    }

    fn take(&mut self) -> Option<Child> {
        self.0.take()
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

fn runtree_bin() -> &'static str {
    env!("CARGO_BIN_EXE_runtree")
}

fn state_command(state: &Path) -> Command {
    let mut cmd = Command::new(runtree_bin());
    cmd.env_remove("RUNTREE_DAEMON_SOCKET")
        .env_remove("RUNTREE_HOME")
        .arg("--state-dir")
        .arg(state);
    cmd
}

fn cli_json(cwd: &Path, state: &Path, args: &[&str], expected_exit: i32) -> Value {
    cli_json_with_env(cwd, state, args, &[], expected_exit)
}

fn cli_json_with_env(
    cwd: &Path,
    state: &Path,
    args: &[&str],
    envs: &[(&str, &str)],
    expected_exit: i32,
) -> Value {
    let mut cmd = state_command(state);
    cmd.args(args).arg("--json").current_dir(cwd);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("run runtree");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(
        out.status.code(),
        Some(expected_exit),
        "args={args:?} expected exit {expected_exit}, got {:?}\nstdout:\n{stdout}\nstderr:\n{stderr}",
        out.status.code()
    );
    serde_json::from_str(&stdout).unwrap_or_else(|e| {
        panic!("invalid JSON for {args:?}: {e}\nstdout:\n{stdout}\nstderr:\n{stderr}")
    })
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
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

fn init_git_repo(dir: &Path) {
    fs::create_dir_all(dir).unwrap();
    run_git(dir, &["init", "-b", "main"]);
    run_git(dir, &["config", "user.name", "Test"]);
    run_git(dir, &["config", "user.email", "test@example.com"]);
}

fn commit_all(dir: &Path, msg: &str) {
    run_git(dir, &["add", "."]);
    run_git(dir, &["commit", "-m", msg]);
}

#[test]
fn overlong_socket_path_and_unreachable_daemon_error_vs_absent_daemon() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    init_git_repo(&repo);
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: unreach
services:
  app:
    environments:
      local:
        command: "sleep 30"
"#,
    )
    .unwrap();
    commit_all(&repo, "init");

    // 1. Genuine absent daemon -> status and stop --all succeed cleanly with zero active runs.
    let absent_state = tmp.path().join("absent-state");
    let status_idle = cli_json(
        &repo,
        &absent_state,
        &["status", "--active", "--compact"],
        0,
    );
    assert_eq!(status_idle["ok"], true);
    assert_eq!(status_idle["daemonRunning"], false);
    assert_eq!(status_idle["activeDeploymentCount"], 0);

    let stop_idle = cli_json(&repo, &absent_state, &["stop", "--all"], 0);
    assert_eq!(stop_idle["ok"], true);
    assert_eq!(stop_idle["stopped"].as_array().unwrap().len(), 0);

    // 2a. Deep `--state-dir` (>120 bytes) automatically falls back to a short Unix socket path
    // instead of failing with sun_path overflow.
    let overlong_state = tmp.path().join("x".repeat(120)).join("state");
    let status_fallback_idle = cli_json(
        &repo,
        &overlong_state,
        &["status", "--active", "--compact"],
        0,
    );
    assert_eq!(status_fallback_idle["ok"], true);
    assert_eq!(status_fallback_idle["daemonRunning"], false);

    // 2b. Explicitly overlong `RUNTREE_DAEMON_SOCKET` -> status, stop --all, target::resolve,
    // and wt rm fail with DAEMON_UNREACHABLE (exit 1), never silently returning idle.
    let overlong_sock = overlong_state.join("daemon.sock");
    let env_overlong = [("RUNTREE_DAEMON_SOCKET", overlong_sock.to_str().unwrap())];
    let status_unreach = cli_json_with_env(
        &repo,
        &overlong_state,
        &["status", "--active", "--compact"],
        &env_overlong,
        1,
    );
    assert_eq!(status_unreach["ok"], false);
    assert_eq!(status_unreach["error"]["code"], "DAEMON_UNREACHABLE");
    assert!(
        status_unreach["error"]["hint"]
            .as_str()
            .unwrap_or("")
            .contains("RUNTREE_DAEMON_SOCKET"),
        "expected recovery hint: {status_unreach}"
    );

    let stop_unreach =
        cli_json_with_env(&repo, &overlong_state, &["stop", "--all"], &env_overlong, 1);
    assert_eq!(stop_unreach["ok"], false);
    assert_eq!(stop_unreach["error"]["code"], "DAEMON_UNREACHABLE");

    // `target::resolve` (e.g. `stop --id`) and `wt rm` also surface DAEMON_UNREACHABLE rather than RUN_NOT_FOUND/idle.
    let target_unreach = cli_json_with_env(
        &repo,
        &overlong_state,
        &["stop", "--id", "nonexistent"],
        &env_overlong,
        1,
    );
    assert_eq!(target_unreach["error"]["code"], "DAEMON_UNREACHABLE");

    let wt_rm_dir = tmp.path().join("wt-rm-test");
    run_git(
        &repo,
        &[
            "worktree",
            "add",
            "-b",
            "wt-rm-test",
            wt_rm_dir.to_str().unwrap(),
        ],
    );
    let wt_rm_unreach = cli_json_with_env(
        &repo,
        &overlong_state,
        &["wt", "rm", wt_rm_dir.to_str().unwrap()],
        &env_overlong,
        1,
    );
    assert_eq!(wt_rm_unreach["error"]["code"], "DAEMON_UNREACHABLE");
    assert!(
        wt_rm_dir.exists(),
        "wt rm must abort without deleting the checkout when daemon is unreachable"
    );

    // 3. Path with `..` segments collapsing to a short valid directory succeeds instead of failing.
    let nested = tmp.path().join("nested/deep");
    fs::create_dir_all(&nested).unwrap();
    let dotdot_state = nested.join("../../short-state");
    let status_dotdot = cli_json(
        &repo,
        &dotdot_state,
        &["status", "--active", "--compact"],
        0,
    );
    assert_eq!(status_dotdot["ok"], true);
    assert_eq!(status_dotdot["daemonRunning"], false);

    // 4. Stale socket with dead PID -> NotRunning (idle); live-PID ConnectionRefused -> DAEMON_UNREACHABLE!
    let sock_state = tmp.path().join("refused-state");
    fs::create_dir_all(&sock_state).unwrap();
    let sock_path = sock_state.join("daemon.sock");
    let meta_path = sock_state.join("daemon.json");
    {
        let _listener = std::os::unix::net::UnixListener::bind(&sock_path).unwrap();
    }
    fs::write(
        &meta_path,
        serde_json::json!({
            "pid": 999999,
            "version": "0.1.0",
            "socketPath": sock_path.to_string_lossy(),
            "startedAt": "2026-12-23T00:00:00Z"
        })
        .to_string(),
    )
    .unwrap();
    let stale_status = cli_json(&repo, &sock_state, &["status", "--active", "--compact"], 0);
    assert_eq!(stale_status["daemonRunning"], false);

    let sleeper = ChildGuard::new(Command::new("sleep").arg("30").spawn().unwrap());
    let live_pid = sleeper.0.as_ref().unwrap().id();
    fs::write(
        &meta_path,
        serde_json::json!({
            "pid": live_pid,
            "version": "0.1.0",
            "socketPath": sock_path.to_string_lossy(),
            "startedAt": "2026-12-23T00:00:00Z"
        })
        .to_string(),
    )
    .unwrap();
    let refused_status = cli_json(&repo, &sock_state, &["status", "--active", "--compact"], 1);
    assert_eq!(refused_status["error"]["code"], "DAEMON_UNREACHABLE");
    let refused_stop = cli_json(&repo, &sock_state, &["stop", "--all"], 1);
    assert_eq!(refused_stop["error"]["code"], "DAEMON_UNREACHABLE");
}

#[test]
fn verify_rejects_wrong_owner_fixed_port_and_unallocated_placeholders_while_preserving_external_url()
 {
    let tmp = TempDir::new().unwrap();
    let state = tmp.path().join("state");
    let _daemon = DaemonGuard::for_state_dir(&state);

    let repo = tmp.path().join("repo");
    init_git_repo(&repo);

    let fixed_port = free_port();
    let ext_port = free_port();
    let main_hits_file = tmp.path().join("main-hits.txt");

    fs::write(
        repo.join("srv.py"),
        r#"import http.server, socketserver, sys
from pathlib import Path

port = int(sys.argv[1])
label = sys.argv[2]
hit_file = sys.argv[3] if len(sys.argv) > 3 else ""

class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if hit_file:
            with open(hit_file, "a") as f:
                f.write(self.path + "\n")
        body = f"ok-{label}".encode()
        self.send_response(200)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def log_message(self, *args):
        pass

class Server(socketserver.ThreadingTCPServer):
    allow_reuse_address = True
    daemon_threads = True

with Server(("127.0.0.1", port), Handler) as s:
    s.serve_forever()
"#,
    )
    .unwrap();

    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"
version: 1
project: vown
services:
  api:
    environments:
      local:
        command: "python3 srv.py {fixed_port} {{{{ worktree.slug }}}} {hits}"
        route:
          mode: direct
          appPort: {fixed_port}
        ready:
          http: "http://127.0.0.1:{fixed_port}/ready"
          timeout: "10s"
        verify:
          health:
            http: "http://127.0.0.1:{{{{ port }}}}/health"
            bodyContains: "ok-main"
  dynapi:
    environments:
      local:
        command: "python3 srv.py {{{{ port }}}} dyn"
        route:
          mode: direct
        verify:
          health:
            http: "http://127.0.0.1:{{{{ port }}}}/health"
  failing:
    environments:
      local:
        command: "python3 srv.py {{{{ port }}}} retained"
        route:
          mode: direct
        ready:
          http: "http://127.0.0.1:{{{{ port }}}}/ready"
          timeout: "10s"
        verify:
          bad:
            http: "http://127.0.0.1:{{{{ port }}}}/health"
            bodyContains: "never-matches"
  ext:
    environments:
      remote:
        url: "http://127.0.0.1:{ext_port}"
        verify:
          up:
            http: "{{{{ url }}}}/ext"
            bodyContains: "ok-external"
"#,
            hits = main_hits_file.display()
        ),
    )
    .unwrap();
    commit_all(&repo, "init");

    let feat = tmp.path().join("feat");
    run_git(
        &repo,
        &["worktree", "add", "-b", "feat", feat.to_str().unwrap()],
    );

    // Start an external HTTP server for the declared `url:` service.
    let _ext_srv = ChildGuard::new(
        Command::new("python3")
            .args([
                repo.join("srv.py").to_str().unwrap(),
                &ext_port.to_string(),
                "external",
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let ext_deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < ext_deadline {
        if std::net::TcpStream::connect(("127.0.0.1", ext_port)).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }

    // 1. Start `api=local` in `main` (owns fixed_port).
    let main_start = cli_json(&repo, &state, &["start", "api=local", "--compact"], 0);
    let main_id = main_start["id"].as_str().unwrap().to_string();
    let _ = fs::remove_file(&main_hits_file);

    // 2. Starting `api=local` in `feat` fails (port conflict with `main`), so `feat` owns nothing.
    let feat_start_out = state_command(&state)
        .args(["start", "-w", feat.to_str().unwrap(), "api=local", "--json"])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(!feat_start_out.status.success());

    // 3. `verify -w feat --select api=local` MUST fail with SERVICE_NOT_RUNNING (exit 3)
    // and MUST NOT send any request to `main`'s fixed-port server!
    let wrong_owner = cli_json(
        &repo,
        &state,
        &[
            "verify",
            "-w",
            feat.to_str().unwrap(),
            "--select",
            "api=local",
        ],
        3,
    );
    assert_eq!(wrong_owner["error"]["code"], "SERVICE_NOT_RUNNING");
    let hint = wrong_owner["error"]["hint"].as_str().unwrap_or("");
    assert!(
        !hint.contains("--id "),
        "hint must never suggest retrying an unrecorded run ID: {hint}"
    );
    let hits_after = fs::read_to_string(&main_hits_file).unwrap_or_default();
    assert!(
        !hits_after.contains("/health"),
        "verify on feat must NOT hit main's server: {hits_after}"
    );

    // 4. `verify -w feat --select dynapi=local` rejects unresolved `<dynapi-port>` upfront with SERVICE_NOT_RUNNING.
    let unalloc = cli_json(
        &repo,
        &state,
        &[
            "verify",
            "-w",
            feat.to_str().unwrap(),
            "--select",
            "dynapi=local",
        ],
        3,
    );
    assert_eq!(unalloc["error"]["code"], "SERVICE_NOT_RUNNING");
    assert!(
        !unalloc["error"]["hint"]
            .as_str()
            .unwrap_or("")
            .contains("--id ")
    );

    // 5. Declared external `url:` check still succeeds even with no active run in `feat`.
    let ext_ok = cli_json(
        &repo,
        &state,
        &[
            "verify",
            "-w",
            feat.to_str().unwrap(),
            "--select",
            "ext=remote",
        ],
        0,
    );
    assert_eq!(ext_ok["passed"], 1);
    assert_eq!(ext_ok["failed"], 0);

    // 6. Retained run (where start recorded the run then verify failed) can still be re-verified by --id!
    let retained_start = cli_json(&repo, &state, &["start", "failing=local", "--compact"], 6);
    assert_eq!(retained_start["error"]["code"], "VERIFY_FAILED");
    assert_eq!(retained_start["error"]["details"]["runRecorded"], true);
    let retained_id = retained_start["error"]["details"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let retained_retry = cli_json(&repo, &state, &["verify", "--id", &retained_id], 6);
    assert_eq!(retained_retry["error"]["code"], "VERIFY_FAILED");

    cli_json(&repo, &state, &["stop", "--id", &retained_id], 0);
    cli_json(&repo, &state, &["stop", "--id", &main_id], 0);
}

#[test]
fn pending_start_surfaces_in_status_logs_verify_and_cancels_safely_preserving_shared_sibling() {
    let tmp = TempDir::new().unwrap();
    let state = tmp.path().join("state");
    let _daemon = DaemonGuard::for_state_dir(&state);

    let repo = tmp.path().join("repo");
    init_git_repo(&repo);

    fs::write(
        repo.join("shared_db.py"),
        r#"import socket, sys, time
port = int(sys.argv[1])
s = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
s.bind(("127.0.0.1", port))
s.listen(5)
print(f"SHARED_DB_READY:{port}", flush=True)
while True:
    time.sleep(1)
"#,
    )
    .unwrap();

    fs::write(
        repo.join("app_svc.py"),
        r#"import sys, time
slug = sys.argv[1]
print(f"APP_STARTUP_LOG_{slug}", flush=True)
while True:
    time.sleep(1)
"#,
    )
    .unwrap();

    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: penddemo
services:
  db:
    environments:
      local:
        scope: repository
        command: "python3 shared_db.py {{ ports.tcp }}"
        ports: [tcp]
        ready:
          tcp: "127.0.0.1:{{ ports.tcp }}"
          timeout: "10s"
  app:
    environments:
      local:
        command: "python3 app_svc.py {{ worktree.slug }}"
        dependsOn: [db]
        ready:
          command: "test -f ready.flag"
          timeout: "30s"
          interval: "100ms"
        verify:
          check:
            command: "echo ok"
"#,
    )
    .unwrap();
    commit_all(&repo, "init");

    let feat = tmp.path().join("feat");
    run_git(
        &repo,
        &["worktree", "add", "-b", "feat", feat.to_str().unwrap()],
    );

    // 1. Start `main` first (owns shared `db` + `main`'s `app`).
    fs::write(repo.join("ready.flag"), "ok").unwrap();
    let main_start = cli_json(
        &repo,
        &state,
        &["start", "db=local", "app=local", "--compact"],
        0,
    );
    let main_id = main_start["id"].as_str().unwrap().to_string();
    let db_pid_before = main_start["services"]["db"]["pid"].as_u64().unwrap();

    // 2. Start `feat` WITHOUT `ready.flag`, so `feat` stays in pending `starting` state while `app` waits on readiness.
    let mut feat_child = ChildGuard::new(
        state_command(&state)
            .args([
                "start",
                "-w",
                feat.to_str().unwrap(),
                "db=local",
                "app=local",
                "--json",
            ])
            .current_dir(&repo)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );

    // 3. Poll `status --active --compact --json` until `feat` appears as starting.
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut feat_id: Option<String> = None;
    while Instant::now() < deadline {
        let status = cli_json(&repo, &state, &["status", "--active", "--compact"], 0);
        if let Some(deps) = status["deployments"].as_array()
            && let Some(dep) = deps.iter().find(|d| d["worktree"] == "feat")
            && dep["starting"] == true
            && dep["state"] == "starting"
            && dep["active"] == true
        {
            feat_id = dep["id"].as_str().map(str::to_string);
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let feat_id = feat_id.expect("feat should appear in status --active as starting");

    // 4. `logs --id <feat_id> app --plain` reads live startup output while starting!
    let log_deadline = Instant::now() + Duration::from_secs(10);
    let mut saw_startup_log = false;
    while Instant::now() < log_deadline {
        let out = state_command(&state)
            .args(["logs", "--id", &feat_id, "app", "--plain"])
            .current_dir(&repo)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        if out.status.success() && text.contains("APP_STARTUP_LOG_feat") {
            saw_startup_log = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(
        saw_startup_log,
        "logs --id should read live startup output during pending start"
    );

    // 5. `verify --id <feat_id>` returns RUN_STARTING (exit 5 / Conflict) with a clear hint.
    let verify_starting = cli_json(&repo, &state, &["verify", "--id", &feat_id], 5);
    assert_eq!(verify_starting["error"]["code"], "RUN_STARTING");
    assert!(
        verify_starting["error"]["hint"]
            .as_str()
            .unwrap_or("")
            .contains("stop --id"),
        "expected hint to mention cancel/stop: {verify_starting}"
    );

    // 6. `stop --id <feat_id>` cancels the pending start cleanly while preserving `main`'s shared `db`!
    let stop_feat = cli_json(&repo, &state, &["stop", "--id", &feat_id, "--compact"], 0);
    assert_eq!(stop_feat["ok"], true);
    assert_eq!(stop_feat["services"]["db"]["action"], "kept-shared");
    assert_eq!(stop_feat["services"]["app"]["action"], "stopped");

    // 7. The background `start` process must terminate cleanly with START_CANCELLED (never committing a stale RecordRun).
    let child = feat_child.take().unwrap();
    let start_out = child.wait_with_output().unwrap();
    assert!(
        !start_out.status.success(),
        "cancelled start must not succeed: {}",
        String::from_utf8_lossy(&start_out.stdout)
    );
    let start_err: Value = serde_json::from_slice(&start_out.stdout).unwrap();
    assert_eq!(start_err["error"]["code"], "START_CANCELLED");

    // 8. Even after a brief settle window, `feat` is absent and `main` + shared `db` (exact same PID) remain healthy!
    std::thread::sleep(Duration::from_millis(300));
    let final_status = cli_json(&repo, &state, &["status", "--active", "--compact"], 0);
    let active_deps = final_status["deployments"].as_array().unwrap();
    assert_eq!(
        active_deps.len(),
        1,
        "only main should remain active after cancelling feat: {final_status}"
    );
    assert_eq!(active_deps[0]["id"], main_id);
    assert_eq!(active_deps[0]["services"]["db"]["pid"], db_pid_before);
    assert_eq!(active_deps[0]["services"]["db"]["state"], "running");

    // Clean up main.
    cli_json(&repo, &state, &["stop", "--id", &main_id], 0);
}

#[test]
fn task_timeout_hint_and_rolled_back_launch_error_guidance() {
    let tmp = TempDir::new().unwrap();
    let state = tmp.path().join("state");
    let _daemon = DaemonGuard::for_state_dir(&state);

    let repo = tmp.path().join("repo");
    init_git_repo(&repo);
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: hintsdemo
tasks:
  slow_build:
    command: "sleep 10"
    timeout: "200ms"
services:
  slow:
    environments:
      local:
        command: "sleep 30"
        beforeStart: [slow_build]
  crasher:
    environments:
      local:
        command: "sh -c 'echo CRASH_MARKER_LINE; sleep 0.15; exit 1'"
        ready:
          tcp: "127.0.0.1:65432"
          timeout: "5s"
"#,
    )
    .unwrap();
    commit_all(&repo, "init");

    // 1. TASK_TIMEOUT hint mentions default `2m` and `timeout: 10m`.
    let timeout_err = cli_json(&repo, &state, &["start", "slow=local"], 6);
    assert_eq!(timeout_err["error"]["code"], "TASK_TIMEOUT");
    let timeout_hint = timeout_err["error"]["hint"].as_str().unwrap_or("");
    assert!(
        timeout_hint.contains("2m") && timeout_hint.contains("timeout: 10m"),
        "expected TASK_TIMEOUT hint with 2m default and timeout: 10m: {timeout_hint}"
    );

    // 2. Rolled-back startup failure (`runnerAvailable == false`) directs callers to `error.details.recentLogs`.
    let crash_err = cli_json(&repo, &state, &["start", "crasher=local"], 7);
    assert_eq!(crash_err["error"]["code"], "SERVICE_EXITED");
    assert_eq!(crash_err["error"]["details"]["runnerAvailable"], false);
    let logs = crash_err["error"]["details"]["recentLogs"]
        .as_str()
        .expect("recentLogs should be captured");
    assert!(
        logs.contains("CRASH_MARKER_LINE"),
        "expected CRASH_MARKER_LINE in recentLogs: {logs}"
    );
    let crash_hint = crash_err["error"]["hint"].as_str().unwrap_or("");
    assert!(
        crash_hint.contains("error.details.recentLogs"),
        "expected rollback hint directing to error.details.recentLogs: {crash_hint}"
    );
}
