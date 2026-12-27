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
        .env("HOME", state)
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
    let crash_id = crash_err["error"]["details"]["id"]
        .as_str()
        .expect("rolled-back error should include deployment id");
    assert!(
        crash_hint.contains("error.details.recentLogs"),
        "expected rollback hint directing to error.details.recentLogs: {crash_hint}"
    );
    assert!(
        crash_hint.contains(&format!("runtree logs --id {crash_id} --text"))
            && crash_hint.contains(&format!("runtree prompt debug --id {crash_id}")),
        "expected rollback hint directing to logs/debug with run id: {crash_hint}"
    );
}

#[test]
fn deep_state_dir_uses_short_socket_fallback_and_isolates_daemons() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    fs::create_dir(&repo).unwrap();
    init_git_repo(&repo);
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: deep-sock
routing: { enabled: false }
services:
  app:
    environments:
      local: { command: "sleep 30" }
"#,
    )
    .unwrap();
    commit_all(&repo, "init");

    let deep_a = tmp
        .path()
        .join("a".repeat(45))
        .join("b".repeat(45))
        .join("state-alpha-very-deep-dir");
    let deep_b = tmp
        .path()
        .join("a".repeat(45))
        .join("b".repeat(45))
        .join("state-bravo-very-deep-dir");
    fs::create_dir_all(&deep_a).unwrap();
    fs::create_dir_all(&deep_b).unwrap();
    assert!(deep_a.to_string_lossy().len() > 115);
    assert!(deep_b.to_string_lossy().len() > 115);

    let _guard_a = DaemonGuard::for_state_dir(&deep_a);
    let _guard_b = DaemonGuard::for_state_dir(&deep_b);

    let start_a = cli_json(&repo, &deep_a, &["start", "app=local", "--compact"], 0);
    let start_b = cli_json(&repo, &deep_b, &["start", "app=local", "--compact"], 0);
    assert_eq!(start_a["ok"], true);
    assert_eq!(start_b["ok"], true);

    let st_a = cli_json(&repo, &deep_a, &["daemon", "status"], 0);
    let st_b = cli_json(&repo, &deep_b, &["daemon", "status"], 0);
    assert_eq!(st_a["daemon"]["socketFallback"], true);
    assert_eq!(st_b["daemon"]["socketFallback"], true);
    assert_ne!(
        st_a["daemon"]["socketPath"], st_b["daemon"]["socketPath"],
        "distinct deep state dirs must use distinct short fallback sockets"
    );
    assert_ne!(
        st_a["daemon"]["pid"], st_b["daemon"]["pid"],
        "distinct deep state dirs must run isolated daemons"
    );

    let doc_a = cli_json(&repo, &deep_a, &["doctor"], 0);
    assert_eq!(doc_a["runtime"]["socketFallback"], true);
}

#[test]
fn recycled_pid_snapshot_recovery_connects_cleanly() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state = tmp.path().join("state");
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&state).unwrap();
    let _guard = DaemonGuard::for_state_dir(&state);

    init_git_repo(&repo);
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: snapshot-recover
routing: { enabled: false }
services:
  app:
    environments:
      local: { command: "sleep 30" }
"#,
    )
    .unwrap();
    commit_all(&repo, "init");

    // Simulate a VM snapshot restore: stale Unix socket file (ConnectionRefused),
    // unlocked daemon.lock, and daemon.json containing our OWN live PID (recycled PID!).
    let sock_path = state.join("daemon.sock");
    let listener = std::os::unix::net::UnixListener::bind(&sock_path).unwrap();
    drop(listener);
    fs::write(state.join("daemon.lock"), "").unwrap();
    fs::write(
        state.join("daemon.json"),
        serde_json::json!({
            "pid": std::process::id(),
            "version": env!("CARGO_PKG_VERSION"),
            "protocolVersion": 1,
            "socketPath": sock_path.to_string_lossy(),
        })
        .to_string(),
    )
    .unwrap();

    let started = cli_json(&repo, &state, &["start", "app=local", "--compact"], 0);
    assert_eq!(started["ok"], true);
    let st = cli_json(&repo, &state, &["daemon", "status"], 0);
    assert_eq!(st["running"], true);
    assert_ne!(
        st["daemon"]["pid"].as_u64(),
        Some(std::process::id() as u64)
    );
}

#[test]
fn pipe_stdio_mode_captures_output_redacts_omits_force_color_and_rejects_raw_attach() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state = tmp.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    fs::create_dir(&repo).unwrap();
    init_git_repo(&repo);

    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: pipe-stdio
routing: { enabled: false }
services:
  piped:
    environments:
      local:
        stdio: pipe
        secrets: [PIPE_SECRET]
        env:
          PIPE_SECRET: "hidden-pipe-secret-99"
        command: |
          sh -c '
            sleep 60 &
            child=$!
            echo "STDOUT_OK FORCE_COLOR=${FORCE_COLOR:-unset} SECRET=$PIPE_SECRET"
            echo "STDERR_OK SECRET=$PIPE_SECRET" >&2
            echo "$child" > child.pid.tmp && mv child.pid.tmp child.pid
            wait
          '
  env_override:
    environments:
      local:
        command: |
          sh -c '
            echo "ENV_PIPE FORCE_COLOR=${FORCE_COLOR:-unset}"
            sleep 60
          '
  pty_no_color:
    environments:
      local:
        env:
          NO_COLOR: "1"
        command: |
          sh -c '
            echo "PTY_NOCOLOR FORCE_COLOR=${FORCE_COLOR:-unset}"
            sleep 60
          '
"#,
    )
    .unwrap();
    commit_all(&repo, "init");

    let start = cli_json(&repo, &state, &["start", "piped=local", "--compact"], 0);
    let run_id = start["id"].as_str().unwrap().to_string();

    // Wait for atomic child.pid write.
    for _ in 0..60 {
        if repo.join("child.pid").is_file() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let child_pid: i32 = fs::read_to_string(repo.join("child.pid"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();

    // Status compact JSON shows transport: "pipe", and full status confirms no companion shell split.
    let status_compact = cli_json(&repo, &state, &["status", "--id", &run_id, "--compact"], 0);
    assert_eq!(
        status_compact["deployments"][0]["services"]["piped"]["transport"],
        "pipe"
    );
    let status_full = cli_json(&repo, &state, &["status", "--id", &run_id], 0);
    let panes = status_full["worktrees"][0]["deployments"][0]["services"]["piped"]["panes"]
        .as_array()
        .unwrap();
    assert_eq!(
        panes.len(),
        1,
        "pipe mode should not spawn a companion shell split: {panes:?}"
    );

    // Poll briefly until both stdout and stderr pipe reader threads flush into the ring buffer.
    let mut joined = String::new();
    for _ in 0..40 {
        let logs = cli_json(&repo, &state, &["logs", "piped", "--id", &run_id], 0);
        joined = logs.to_string();
        if joined.contains("STDOUT_OK FORCE_COLOR=unset SECRET=***REDACTED***")
            && joined.contains("STDERR_OK SECRET=***REDACTED***")
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(
        joined.contains("STDOUT_OK FORCE_COLOR=unset SECRET=***REDACTED***"),
        "expected stdout without FORCE_COLOR and redacted secret: {joined}"
    );
    assert!(
        joined.contains("STDERR_OK SECRET=***REDACTED***"),
        "expected stderr with redacted secret: {joined}"
    );
    assert!(
        !joined.contains("hidden-pipe-secret-99"),
        "secret must never leak in pipe logs: {joined}"
    );

    // `attach --raw` rejects pipe pane with PANE_NOT_A_PTY (exit 2).
    let attach_err = cli_json(
        &repo,
        &state,
        &["attach", "piped", "--id", &run_id, "--raw"],
        2,
    );
    assert_eq!(attach_err["error"]["code"], "PANE_NOT_A_PTY");

    // Stopping reaps the entire process group (child subprocess exits).
    cli_json(&repo, &state, &["stop", "--id", &run_id, "--compact"], 0);
    let mut reaped = false;
    for _ in 0..40 {
        let alive = Command::new("kill")
            .args(["-0", &child_pid.to_string()])
            .status()
            .is_ok_and(|s| s.success());
        if !alive {
            reaped = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(
        reaped,
        "pipe-mode child process group (pid {child_pid}) should be reaped on stop"
    );

    // Also test RUNTREE_STDIO=pipe env override on a default (auto) service.
    let env_start = cli_json_with_env(
        &repo,
        &state,
        &["start", "env_override=local", "--compact"],
        &[("RUNTREE_STDIO", "pipe")],
        0,
    );
    let env_id = env_start["id"].as_str().unwrap().to_string();
    let env_st = cli_json(&repo, &state, &["status", "--id", &env_id, "--compact"], 0);
    assert_eq!(
        env_st["deployments"][0]["services"]["env_override"]["transport"],
        "pipe"
    );
    cli_json(&repo, &state, &["stop", "--id", &env_id, "--compact"], 0);

    // NO_COLOR=1 in PTY mode must suppress automatic FORCE_COLOR=1 injection.
    let nocolor_start = cli_json(
        &repo,
        &state,
        &["start", "pty_no_color=local", "--compact"],
        0,
    );
    let nocolor_id = nocolor_start["id"].as_str().unwrap().to_string();
    let mut nocolor_joined = String::new();
    for _ in 0..40 {
        let logs = cli_json(
            &repo,
            &state,
            &["logs", "pty_no_color", "--id", &nocolor_id],
            0,
        );
        nocolor_joined = logs.to_string();
        if nocolor_joined.contains("PTY_NOCOLOR FORCE_COLOR=unset") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(
        nocolor_joined.contains("PTY_NOCOLOR FORCE_COLOR=unset"),
        "expected NO_COLOR=1 in PTY mode to suppress FORCE_COLOR=1: {nocolor_joined}"
    );
    cli_json(
        &repo,
        &state,
        &["stop", "--id", &nocolor_id, "--compact"],
        0,
    );
}

#[test]
fn cross_repo_active_runs_via_daemon_runs_and_status_all_repos() {
    let tmp = TempDir::new().unwrap();
    let repo_a = tmp.path().join("repo-alpha");
    let repo_b = tmp.path().join("repo-beta");
    let outside = tmp.path().join("not-a-repo");
    let state = tmp.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);

    fs::create_dir(&repo_a).unwrap();
    fs::create_dir(&repo_b).unwrap();
    fs::create_dir(&outside).unwrap();
    init_git_repo(&repo_a);
    init_git_repo(&repo_b);

    fs::write(
        repo_a.join("runtree.yaml"),
        "version: 1\nproject: alpha\nrouting: { enabled: false }\nservices:\n  a: { environments: { local: { command: 'sleep 40' } } }\n",
    )
    .unwrap();
    commit_all(&repo_a, "init alpha");

    fs::write(
        repo_b.join("runtree.yaml"),
        "version: 1\nproject: beta\nrouting: { enabled: false }\nservices:\n  b: { environments: { local: { command: 'sleep 40' } } }\n",
    )
    .unwrap();
    commit_all(&repo_b, "init beta");

    let start_a = cli_json(&repo_a, &state, &["start", "a=local", "--compact"], 0);
    let id_a = start_a["id"].as_str().unwrap().to_string();
    let start_b = cli_json(&repo_b, &state, &["start", "b=local", "--compact"], 0);
    let id_b = start_b["id"].as_str().unwrap().to_string();

    // Guardrail: `daemon stop --id <id>` and `status --all-repos --id <id>` must reject `--id`
    // rather than silently stopping the entire daemon or ignoring filters.
    let stop_id_err = cli_json(&outside, &state, &["daemon", "stop", "--id", &id_a], 2);
    assert_eq!(stop_id_err["error"]["code"], "INVALID_ARGS");
    assert!(
        stop_id_err["error"]["hint"]
            .as_str()
            .unwrap_or_default()
            .contains("runtree stop --id")
    );
    let status_all_id_err = cli_json(
        &outside,
        &state,
        &["status", "--all-repos", "--id", &id_a],
        2,
    );
    assert_eq!(status_all_id_err["error"]["code"], "INVALID_ARGS");

    // Both `runtree daemon runs --all-repos --json` and `runtree status --all-repos --json`
    // must work from outside any Git repository and list both repos' active runs!
    let daemon_runs = cli_json(&outside, &state, &["daemon", "runs", "--all-repos"], 0);
    assert_eq!(daemon_runs["daemonRunning"], true);
    assert_eq!(daemon_runs["runCount"], 2);
    let ids: Vec<&str> = daemon_runs["runs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_str().unwrap())
        .collect();
    assert!(ids.contains(&id_a.as_str()));
    assert!(ids.contains(&id_b.as_str()));

    let status_all = cli_json(&outside, &state, &["status", "--all-repos", "--compact"], 0);
    assert_eq!(status_all["allRepos"], true);
    assert_eq!(status_all["runCount"], 2);
    let roots: Vec<&str> = status_all["runs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["repoRoot"].as_str().unwrap())
        .collect();
    assert!(roots.iter().any(|r| r.ends_with("repo-alpha")));
    assert!(roots.iter().any(|r| r.ends_with("repo-beta")));

    cli_json(&repo_a, &state, &["stop", "--id", &id_a, "--compact"], 0);
    cli_json(&repo_b, &state, &["stop", "--id", &id_b, "--compact"], 0);
}

#[test]
fn ephemeral_ci_sigint_bounded_teardown_kills_stubborn_process_group_and_parallel_ci_runs_isolate()
{
    let tmp = TempDir::new().unwrap();
    let repo_sig = tmp.path().join("repo-sigint");
    let repo_par = tmp.path().join("repo-parallel");
    let home = tmp.path().join("home");
    let xdg_sig = tempfile::Builder::new()
        .prefix("rtsg")
        .tempdir_in("/tmp")
        .unwrap();
    let xdg_par = tempfile::Builder::new()
        .prefix("rtpr")
        .tempdir_in("/tmp")
        .unwrap();
    fs::create_dir_all(&repo_sig).unwrap();
    fs::create_dir_all(&repo_par).unwrap();
    fs::create_dir_all(&home).unwrap();
    init_git_repo(&repo_sig);
    init_git_repo(&repo_par);

    let assert_no_ephemeral_dirs = |xdg: &Path| {
        let remaining: Vec<_> = fs::read_dir(xdg)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with("rt-eph-"))
            .collect();
        assert!(
            remaining.is_empty(),
            "expected zero lingering rt-eph-* dirs in {}, found: {remaining:?}",
            xdg.display()
        );
    };
    let pid_alive = |pid: i32| -> bool {
        Command::new("kill")
            .args(["-0", &pid.to_string()])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    };

    // Part 1: SIGINT mid-run on `runtree ci` completes bounded teardown within `--shutdown-timeout`,
    //         kills a stubborn service AND grandchild both trapping SIGTERM, and leaves zero orphans.
    fs::write(
        repo_sig.join("stubborn.py"),
        r#"import os, signal, subprocess, sys, time

signal.signal(signal.SIGTERM, signal.SIG_IGN)
if len(sys.argv) > 1 and sys.argv[1] == "child":
    with open(".child.pid", "w") as f:
        f.write(str(os.getpid()))
    while True:
        time.sleep(1)

with open(".parent.pid", "w") as f:
    f.write(str(os.getpid()))
subprocess.Popen([sys.executable, "stubborn.py", "child"])
while True:
    time.sleep(1)
"#,
    )
    .unwrap();

    fs::write(
        repo_sig.join("runtree.yaml"),
        r#"version: 1
project: ci-sigint
routing: { enabled: false }
services:
  stubborn:
    environments:
      local:
        command: "python3 stubborn.py"
        ready:
          command: "test -s .parent.pid && test -s .child.pid"
          timeout: 10s
presets:
  local:
    stubborn: local
"#,
    )
    .unwrap();
    commit_all(&repo_sig, "init sigint fixture");

    let ci_child = Command::new(runtree_bin())
        .current_dir(&repo_sig)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .env_remove("RUNTREE_HOME")
        .env("HOME", &home)
        .env("XDG_RUNTIME_DIR", xdg_sig.path())
        .args([
            "ci",
            "-p",
            "local",
            "--shutdown-timeout",
            "2s",
            "--json",
            "--",
            "sh",
            "-c",
            "echo $$ > .exec.pid && echo STARTED > .exec.ready && sleep 60",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut ci_guard = ChildGuard::new(ci_child);
    let ci_pid = ci_guard.0.as_ref().unwrap().id();

    // Wait until service, stubborn grandchild, and exec command are all live.
    let wait_deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < wait_deadline {
        if repo_sig.join(".exec.ready").is_file()
            && repo_sig.join(".parent.pid").is_file()
            && repo_sig.join(".child.pid").is_file()
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        repo_sig.join(".exec.ready").is_file(),
        "ci exec command never started"
    );
    let parent_pid: i32 = fs::read_to_string(repo_sig.join(".parent.pid"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let child_pid: i32 = fs::read_to_string(repo_sig.join(".child.pid"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let exec_pid: i32 = fs::read_to_string(repo_sig.join(".exec.pid"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(pid_alive(parent_pid));
    assert!(pid_alive(child_pid));

    // Send SIGINT to `runtree ci` and measure bounded teardown time.
    let sigint_sent = Instant::now();
    let kill_status = Command::new("kill")
        .args(["-INT", &ci_pid.to_string()])
        .status()
        .unwrap();
    assert!(kill_status.success());

    let output = ci_guard.take().unwrap().wait_with_output().unwrap();
    let teardown_elapsed = sigint_sent.elapsed();
    assert!(
        teardown_elapsed < Duration::from_secs(8),
        "bounded teardown took too long ({teardown_elapsed:?}) for --shutdown-timeout 2s"
    );
    assert_eq!(
        output.status.code(),
        Some(130),
        "expected SIGINT exit code 130: stdout={} stderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    // Give kernel a brief moment to reap SIGKILLed processes, then confirm zero survivors.
    let reap_deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < reap_deadline
        && (pid_alive(parent_pid) || pid_alive(child_pid) || pid_alive(exec_pid))
    {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        !pid_alive(parent_pid),
        "stubborn parent pid {parent_pid} survived SIGINT teardown"
    );
    assert!(
        !pid_alive(child_pid),
        "stubborn grandchild pid {child_pid} survived SIGINT teardown"
    );
    assert!(
        !pid_alive(exec_pid),
        "exec pid {exec_pid} survived SIGINT teardown"
    );
    assert_no_ephemeral_dirs(xdg_sig.path());

    // Part 2: Two parallel `runtree ci` invocations on the exact same checkout succeed concurrently
    //         with zero port, socket, or state collisions!
    fs::write(
        repo_par.join("srv.py"),
        r#"import http.server, os, socketserver

PORT = os.environ["PORT"]

class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        body = f"PORT={PORT}".encode()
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

with S(("127.0.0.1", int(PORT)), H) as srv:
    srv.serve_forever()
"#,
    )
    .unwrap();

    fs::write(
        repo_par.join("runtree.yaml"),
        r#"version: 1
project: ci-parallel
routing:
  mode: direct
  host: 127.0.0.1
services:
  api:
    environments:
      local:
        command: "python3 srv.py"
        route: true
        ready:
          http: "{{ internalUrl }}/health"
          timeout: 10s
presets:
  local:
    api: local
"#,
    )
    .unwrap();
    commit_all(&repo_par, "init parallel ci fixture");

    let junit_a = tmp.path().join("par-a.xml");
    let junit_b = tmp.path().join("par-b.xml");
    let ready_a = tmp.path().join("ready1");
    let ready_b = tmp.path().join("ready2");
    let spawn_ci = |junit: &Path, mine: &Path, peer: &Path| {
        Command::new(runtree_bin())
            .current_dir(&repo_par)
            .env_remove("RUNTREE_DAEMON_SOCKET")
            .env_remove("RUNTREE_HOME")
            .env("HOME", &home)
            .env("XDG_RUNTIME_DIR", xdg_par.path())
            .args([
                "ci",
                "-p",
                "local",
                "--junit",
                junit.to_str().unwrap(),
                "--json",
                "--",
                "python3",
                "-c",
                "import os, pathlib, sys, time, urllib.request; mine, peer = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2]); mine.write_text('ready'); deadline = time.monotonic() + 10.0; \nwhile not peer.exists():\n    assert time.monotonic() < deadline, f'timed out waiting for {peer}'\n    time.sleep(0.02)\nurl=os.environ['RUNTREE_URL_API']; body=urllib.request.urlopen(url, timeout=5).read().decode(); assert body.startswith('PORT='), body; print(body)",
                mine.to_str().unwrap(),
                peer.to_str().unwrap(),
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };

    let mut c1 = ChildGuard::new(spawn_ci(&junit_a, &ready_a, &ready_b));
    let mut c2 = ChildGuard::new(spawn_ci(&junit_b, &ready_b, &ready_a));
    let o1 = c1.take().unwrap().wait_with_output().unwrap();
    let o2 = c2.take().unwrap().wait_with_output().unwrap();

    assert_eq!(
        o1.status.code(),
        Some(0),
        "parallel ci #1 failed: stdout={} stderr={}",
        String::from_utf8_lossy(&o1.stdout),
        String::from_utf8_lossy(&o1.stderr)
    );
    assert_eq!(
        o2.status.code(),
        Some(0),
        "parallel ci #2 failed: stdout={} stderr={}",
        String::from_utf8_lossy(&o2.stdout),
        String::from_utf8_lossy(&o2.stderr)
    );
    let r1: Value = serde_json::from_slice(&o1.stdout).unwrap();
    let r2: Value = serde_json::from_slice(&o2.stdout).unwrap();
    assert_eq!(r1["ok"], true);
    assert_eq!(r2["ok"], true);
    assert_ne!(
        r1["services"][0]["port"], r2["services"][0]["port"],
        "parallel CI runs must allocate distinct non-colliding ports: {r1} vs {r2}"
    );
    assert!(
        fs::read_to_string(&junit_a)
            .unwrap()
            .contains("failures=\"0\"")
    );
    assert!(
        fs::read_to_string(&junit_b)
            .unwrap()
            .contains("failures=\"0\"")
    );
    assert_no_ephemeral_dirs(xdg_par.path());
}

#[test]
fn pending_start_cancellation_reports_cleanup_in_progress_across_slow_trap_and_after_stop() {
    let tmp = TempDir::new().unwrap();
    let state = tmp.path().join("state");
    let _daemon = DaemonGuard::for_state_dir(&state);

    let repo = tmp.path().join("repo");
    init_git_repo(&repo);

    // 1. Slow SIGTERM trap (>10s) vs fast SIGTERM trap (<1s) with `stop --id ID --force`.
    // 2. Slow `afterStop` hook (>10s) vs fast `afterStop` hook (<1s) with `stop --id ID`
    //    followed by a repeat `stop --id ID --force` while active status is empty.
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: cancel-slow
tasks:
  fast_hook:
    timeout: 15s
    command: |
      echo start > fast_hook_1.flag
      sleep 0.2
      echo done > fast_hook_2.flag
  slow_hook:
    timeout: 30s
    command: |
      echo start > slow_hook_1.flag
      sleep 12
      echo done > slow_hook_2.flag
services:
  trap_fast:
    environments:
      local:
        stdio: pipe
        stopTimeout: 10s
        command: |
          trap 'sleep 0.2; exit 0' TERM INT
          echo started > trap_fast.flag
          while true; do sleep 0.2; done
        ready:
          command: "test -f never_ready.flag"
          timeout: 45s
          interval: 200ms
  trap_slow:
    environments:
      local:
        stdio: pipe
        stopTimeout: 18s
        command: |
          trap 'sleep 12; exit 0' TERM INT
          echo started > trap_slow.flag
          while true; do sleep 0.2; done
        ready:
          command: "test -f never_ready.flag"
          timeout: 45s
          interval: 200ms
  base_fast:
    environments:
      local:
        stdio: pipe
        command: "sleep 45"
        afterStop: [fast_hook]
  waiter_fast:
    environments:
      local:
        stdio: pipe
        dependsOn: [base_fast]
        command: "echo up > waiter_fast_up.flag; sleep 45"
        ready:
          command: "test -f never_ready.flag"
          timeout: 45s
          interval: 200ms
  base_slow:
    environments:
      local:
        stdio: pipe
        command: "sleep 45"
        afterStop: [slow_hook]
  waiter_slow:
    environments:
      local:
        stdio: pipe
        dependsOn: [base_slow]
        command: "echo up > waiter_slow_up.flag; sleep 45"
        ready:
          command: "test -f never_ready.flag"
          timeout: 45s
          interval: 200ms
"#,
    )
    .unwrap();
    commit_all(&repo, "init");

    let wait_for_starting_id = |expected_svc: &str| -> String {
        let deadline = Instant::now() + Duration::from_secs(15);
        while Instant::now() < deadline {
            let status = cli_json(&repo, &state, &["status", "--active", "--compact"], 0);
            if let Some(deps) = status["deployments"].as_array()
                && let Some(dep) = deps
                    .iter()
                    .find(|d| d["starting"] == true && d["services"].get(expected_svc).is_some())
            {
                return dep["id"].as_str().unwrap().to_string();
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("timed out waiting for starting run containing {expected_svc}");
    };
    let wait_for_file = |name: &str| {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !repo.join(name).exists() {
            assert!(Instant::now() < deadline, "timed out waiting for {name}");
            std::thread::sleep(Duration::from_millis(50));
        }
    };

    // Case A (below wait limit): fast SIGTERM trap succeeds cleanly on `stop --id --force`.
    let mut fast_trap_start = ChildGuard::new(
        state_command(&state)
            .args(["start", "trap_fast=local", "--json"])
            .current_dir(&repo)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let fast_trap_id = wait_for_starting_id("trap_fast");
    wait_for_file("trap_fast.flag");
    let stop_fast_trap = cli_json(
        &repo,
        &state,
        &["stop", "--id", &fast_trap_id, "--force"],
        0,
    );
    assert_eq!(stop_fast_trap["ok"], true);
    let fast_trap_out = fast_trap_start.take().unwrap().wait_with_output().unwrap();
    let fast_trap_err: Value = serde_json::from_slice(&fast_trap_out.stdout).unwrap();
    assert_eq!(fast_trap_err["error"]["code"], "START_CANCELLED");

    // Case B (below wait limit): fast `afterStop` hook completes cleanly before `stop` returns.
    let mut fast_hook_start = ChildGuard::new(
        state_command(&state)
            .args(["start", "base_fast=local", "waiter_fast=local", "--json"])
            .current_dir(&repo)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let fast_hook_id = wait_for_starting_id("waiter_fast");
    wait_for_file("waiter_fast_up.flag");
    let stop_fast_hook = cli_json(&repo, &state, &["stop", "--id", &fast_hook_id], 0);
    assert_eq!(stop_fast_hook["ok"], true);
    let fast_hook_out = fast_hook_start.take().unwrap().wait_with_output().unwrap();
    let fast_hook_err: Value = serde_json::from_slice(&fast_hook_out.stdout).unwrap();
    assert_eq!(fast_hook_err["error"]["code"], "START_CANCELLED");
    assert!(repo.join("fast_hook_1.flag").exists());
    assert!(repo.join("fast_hook_2.flag").exists());

    // Case C (above 10s wait limit): slow SIGTERM trap with `stop --id --force` reports
    // `DEPLOYMENT_BUSY` + `cancellationAccepted: true` without suggesting `--force`.
    let mut slow_trap_start = ChildGuard::new(
        state_command(&state)
            .args(["start", "trap_slow=local", "--json"])
            .current_dir(&repo)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let slow_trap_id = wait_for_starting_id("trap_slow");
    wait_for_file("trap_slow.flag");
    let stop_slow_trap = cli_json(
        &repo,
        &state,
        &["stop", "--id", &slow_trap_id, "--force"],
        5,
    );
    assert_eq!(stop_slow_trap["error"]["code"], "DEPLOYMENT_BUSY");
    assert_eq!(
        stop_slow_trap["error"]["details"]["cancellationAccepted"],
        true
    );
    assert_eq!(
        stop_slow_trap["error"]["details"]["cleanupInProgress"],
        true
    );
    assert_eq!(stop_slow_trap["error"]["details"]["id"], slow_trap_id);
    let trap_hint = stop_slow_trap["error"]["hint"].as_str().unwrap_or("");
    assert!(trap_hint.contains("START_CANCELLED"), "{trap_hint}");
    assert!(
        !trap_hint.contains("--force"),
        "slow cancellation hint must not suggest --force: {trap_hint}"
    );
    let slow_trap_out = slow_trap_start.take().unwrap().wait_with_output().unwrap();
    let slow_trap_err: Value = serde_json::from_slice(&slow_trap_out.stdout).unwrap();
    assert_eq!(slow_trap_err["error"]["code"], "START_CANCELLED");

    // Case D (above 10s wait limit): slow `afterStop` hook outlives active status;
    // repeat `stop --id ID --force` returns `DEPLOYMENT_BUSY` (not `RUN_NOT_FOUND`),
    // then hook finishes and pending start exits `START_CANCELLED`.
    let mut slow_hook_start = ChildGuard::new(
        state_command(&state)
            .args(["start", "base_slow=local", "waiter_slow=local", "--json"])
            .current_dir(&repo)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let slow_hook_id = wait_for_starting_id("waiter_slow");
    wait_for_file("waiter_slow_up.flag");
    let stop_slow_hook = cli_json(&repo, &state, &["stop", "--id", &slow_hook_id], 5);
    assert_eq!(stop_slow_hook["error"]["code"], "DEPLOYMENT_BUSY");
    assert_eq!(
        stop_slow_hook["error"]["details"]["cancellationAccepted"],
        true
    );
    assert_eq!(
        stop_slow_hook["error"]["details"]["cleanupInProgress"],
        true
    );
    let hook_hint = stop_slow_hook["error"]["hint"].as_str().unwrap_or("");
    assert!(hook_hint.contains("START_CANCELLED"), "{hook_hint}");
    assert!(hook_hint.contains("status --active"), "{hook_hint}");
    assert!(!hook_hint.contains("--force"), "{hook_hint}");

    // Active status is empty while `slow_hook` is still running (marker 1 present, marker 2 pending).
    let active_mid = cli_json(&repo, &state, &["status", "--active", "--compact"], 0);
    assert_eq!(active_mid["deployments"].as_array().unwrap().len(), 0);
    assert!(repo.join("slow_hook_1.flag").exists());
    assert!(!repo.join("slow_hook_2.flag").exists());

    // A repeat `stop --id ID --force` during cleanup reports `DEPLOYMENT_BUSY` (cancellationAccepted),
    // NOT `RUN_NOT_FOUND`.
    let repeat_stop = cli_json(
        &repo,
        &state,
        &["stop", "--id", &slow_hook_id, "--force"],
        5,
    );
    assert_eq!(repeat_stop["error"]["code"], "DEPLOYMENT_BUSY");
    assert_eq!(
        repeat_stop["error"]["details"]["cancellationAccepted"],
        true
    );
    assert_eq!(repeat_stop["error"]["details"]["cleanupInProgress"], true);

    // Pending start finishes cleanly once `slow_hook` completes.
    let slow_hook_out = slow_hook_start.take().unwrap().wait_with_output().unwrap();
    let slow_hook_err: Value = serde_json::from_slice(&slow_hook_out.stdout).unwrap();
    assert_eq!(slow_hook_err["error"]["code"], "START_CANCELLED");
    assert!(repo.join("slow_hook_2.flag").exists());

    let final_active = cli_json(&repo, &state, &["status", "--active", "--compact"], 0);
    assert_eq!(final_active["deployments"].as_array().unwrap().len(), 0);
}
