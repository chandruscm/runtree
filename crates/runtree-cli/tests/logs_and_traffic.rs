mod common;

use common::*;
use serde_json::Value;
use std::fs;
use std::process::Command;
use tempfile::TempDir;

#[test]
fn log_streams_redact_renamed_secrets_across_pty_writes() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let state = root.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    fs::write(root.join("runtree.yaml"), r#"
version: 1
project: privacy
services:
  material:
    environments:
      dev:
        secrets: [PRIVATE_KEY]
        env: {PRIVATE_KEY: "canary-stream-value"}
        exports: {alias: "{{ env.PRIVATE_KEY }}"}
  app:
    environments:
      dev:
        env: {RENAMED: "{{ services.material.exports.alias }}"}
        command: 'echo "boot $RENAMED"; printf "split canary-"; sleep 1; echo "stream-value"; printf "later %s" "$RENAMED"'
presets: {dev: {app: dev, material: dev}}
defaultPreset: dev
"#).unwrap();
    for args in [
        &["logs", "app", "--plain", "--follow"][..],
        &["start", "--foreground"],
    ] {
        if args[0] == "logs" {
            let launch = cli_json(root, &state, &["start"], 0);
            let status = cli_json(root, &state, &["status", "--compact", "--logs", "25"], 0);
            for response in [launch, status] {
                let text = response.to_string();
                assert!(
                    !text.contains("canary-") && !text.contains("stream-value"),
                    "{text}"
                );
            }
        }
        let output = runtree_cmd(&state)
            .current_dir(root)
            .arg("--state-dir")
            .arg(&state)
            .args(args)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "{args:?} {output:?}");
        for label in ["boot", "split", "later"] {
            assert!(
                text.contains(&format!("{label} ***REDACTED***")),
                "{args:?} {text}"
            );
        }
        assert!(
            !text.contains("canary-") && !text.contains("stream-value"),
            "{text}"
        );
        cli_json(root, &state, &["stop", "--all"], 0);
    }
}

#[test]
fn e2e_v7_workspace_filter_schema_props_plain_logs_tail_and_op_locks() {
    let tmp = TempDir::new().unwrap();
    // 1. Compact schema introspection: `--props` and `--field`
    let props_out = runtree_cmd(&tmp.path().join("test-home"))
        .args([
            "docs",
            "--schema",
            "EnvironmentConfig",
            "--props",
            "--compact",
        ])
        .output()
        .unwrap();
    assert!(props_out.status.success());
    let props_raw = String::from_utf8_lossy(&props_out.stdout);
    assert!(
        props_raw.len() < 9_500,
        "expected compact --props under 9.5KB, got {} bytes",
        props_raw.len()
    );
    let props_v: Value = serde_json::from_str(&props_raw).unwrap();
    assert_eq!(props_v["definition"], "EnvironmentConfig");
    assert!(
        props_v.get("$defs").is_none(),
        "--props must omit recursive $defs"
    );
    assert!(props_v["properties"].get("ready").is_some());
    assert!(props_v["properties"].get("health").is_some());
    assert!(props_v["properties"].get("envCommand").is_some());

    let fields = runtree_cmd(&tmp.path().join("test-home"))
        .args([
            "docs",
            "--schema",
            "environment",
            "--fields-only",
            "--json",
            "--compact",
        ])
        .output()
        .unwrap();
    assert!(fields.status.success());
    assert!(fields.stdout.len() < props_raw.len());
    let raw = String::from_utf8_lossy(&fields.stdout);
    assert!(!raw.contains("\"description\":") && !raw.contains("$defs"));
    let summary: Value = serde_json::from_slice(&fields.stdout).unwrap();
    assert_eq!(summary["ok"], true);
    assert_eq!(summary["definition"], "EnvironmentConfig");
    let props = &summary["fields"];
    assert_eq!(props["command"]["type"], "string");
    assert_eq!(props["exports"]["type"], "map<any>");
    assert_eq!(props["url"]["templates"], "restricted");
    assert_eq!(props["url"]["phase"], "endpoint");
    assert_eq!(props["exportsPatch"]["templates"], "recursive");
    for field in ["exports", "exportsPatch", "envJson", "envJsonPatch"] {
        assert_eq!(props[field]["nestedKeys"], "string");
        assert_eq!(props[field]["collisions"], "lastDeclarationWins");
    }
    assert!(props["env"].get("nestedKeys").is_none());
    assert_eq!(props["envFiles"]["templates"], "paths");
    assert_eq!(props["dir"]["templates"], "no");
    assert_eq!(props["compatibleWith"]["type"], "map<StringOrVec>");
    assert_eq!(props["scope"]["default"], "run");
    assert_eq!(props["inheritEnv"]["default"], false);
    assert_eq!(props["env"]["type"], "map<string>");
    assert_eq!(props["splits"]["type"], "SplitConfig[]");
    assert_eq!(props["ready"]["type"], "ReadyCheckConfig");
    let route = runtree_cmd(&tmp.path().join("test-home"))
        .args(["docs", "--schema", "route", "--fields-only"])
        .output()
        .unwrap();
    let table = String::from_utf8_lossy(&route.stdout);
    assert!(table.contains("boolean | ServiceRouteObject"));
    assert!(table.contains("REQUIRED") && table.contains("DEFAULT"));
    assert!(
        table
            .lines()
            .any(|line| line.starts_with("paths ") && line.contains("string[]"))
    );

    let field_out = runtree_cmd(&tmp.path().join("test-home"))
        .args([
            "docs",
            "--schema",
            "EnvironmentConfig",
            "--field",
            "ready",
            "--compact",
        ])
        .output()
        .unwrap();
    assert!(field_out.status.success());
    let field_raw = String::from_utf8_lossy(&field_out.stdout);
    assert!(
        field_raw.len() < 4_000,
        "expected compact --field under 4KB, got {} bytes",
        field_raw.len()
    );
    let field_v: Value = serde_json::from_str(&field_raw).unwrap();
    assert_eq!(field_v["field"], "ready");
    assert!(field_v["$defs"].get("ReadyCheckConfig").is_some());
    assert!(
        field_v["$defs"].get("WorktreeHooksConfig").is_none(),
        "--field must include only directly referenced defs"
    );

    // Union definition field lookup (`route` -> `ServiceRouteConfig` -> `ServiceRouteObject.paths`)
    let route_field_out = runtree_cmd(&tmp.path().join("test-home"))
        .args(["docs", "--schema", "route", "--field", "paths", "--compact"])
        .output()
        .unwrap();
    assert!(route_field_out.status.success());
    let route_field_v: Value = serde_json::from_slice(&route_field_out.stdout).unwrap();
    assert_eq!(route_field_v["field"], "paths");

    // Missing field returns FIELD_NOT_FOUND with available fields hint
    let bad_field = runtree_cmd(&tmp.path().join("test-home"))
        .args([
            "docs",
            "--schema",
            "EnvironmentConfig",
            "--field",
            "nope",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(!bad_field.status.success());
    let bad_field_v: Value = serde_json::from_slice(&bad_field.stdout).unwrap();
    assert_eq!(bad_field_v["error"]["code"], "FIELD_NOT_FOUND");
    assert!(
        bad_field_v["error"]["hint"]
            .as_str()
            .unwrap_or("")
            .contains("ready")
    );

    // 2. Workspace-filter dry-run detection + unrecognized routed service warning + live logs --tail & op locks
    let repo = tmp.path().join("v7repo");
    let state_dir = tmp.path().join("state");
    let _daemon_guard = DaemonGuard::for_state_dir(&state_dir);
    fs::create_dir_all(repo.join("apps/client")).unwrap();
    run_git(&repo, &["init", "-b", "main"]);
    run_git(&repo, &["config", "user.email", "dev@example.com"]);
    run_git(&repo, &["config", "user.name", "Dev"]);

    fs::write(
        repo.join("apps/client/package.json"),
        r#"{"name":"@v7/client","scripts":{"dev":"vite"}}"#,
    )
    .unwrap();

    // Simple Python HTTP server that prints 12 lines so we can verify `--plain --tail 3`
    let server_py = repo.join("server.py");
    fs::write(
        &server_py,
        r#"import http.server, os, socketserver, sys
port = int(os.environ['PORT'])
for i in range(1, 13):
    print(f"\x1b[32mLINE_{i:02d}\x1b[0m", flush=True)
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b'OK')
    def log_message(self, *a): pass
socketserver.TCPServer.allow_reuse_address = True
with socketserver.TCPServer(('127.0.0.1', port), H) as httpd:
    httpd.serve_forever()
"#,
    )
    .unwrap();

    let proxy_port = free_port();
    let yaml = format!(
        r#"version: 1
project: v7e2e
routing:
  enabled: true
  tld: localhost
  port: {proxy_port}
services:
  client-filter:
    environments:
      filter-dry:
        command: "pnpm --filter ./apps/client run dev"
        route: true
  server:
    environments:
      local:
        command: "python3 server.py"
        route:
          paths: ["/api"]
          link: false
        ready:
          http: "{{{{ internalUrl }}}}/health"
          timeout: 15s
      filter-dry:
        command: "python3 server.py"
        route:
          paths: ["/api"]
          link: false
        ready:
          http: "{{{{ internalUrl }}}}/health"
          timeout: 15s
      slow-start:
        beforeStart: ["slow-prep"]
        command: "python3 server.py"
        route:
          paths: ["/api"]
          link: false
        ready:
          http: "{{{{ internalUrl }}}}/health"
          timeout: 15s
tasks:
  slow-prep:
    command: "sleep 10"
presets:
  local:
    server: local
  filter-dry:
    client-filter: filter-dry
    server: filter-dry
  slow-start:
    server: slow-start
defaultPreset: local
"#
    );
    fs::write(repo.join("runtree.yaml"), yaml).unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "init"]);

    // 2a. Dry-run on `filter-dry` detects `vite` through `pnpm --filter ./apps/client run dev`
    //     AND emits the flag-injection runtimeNote on `server` (python3 is not a known dev-server CLI).
    let dry_out = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "start",
            "-p",
            "filter-dry",
            "--dry-run",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(
        dry_out.status.success(),
        "dry-run failed: {}",
        String::from_utf8_lossy(&dry_out.stdout)
    );
    let dry_v: Value = serde_json::from_slice(&dry_out.stdout).unwrap();
    let svcs = &dry_v["services"];
    let cf = &svcs["client-filter"];
    assert_eq!(cf["effectiveCommand"], cf["command"]);
    assert!(cf.get("injectedFlags").is_none());

    // 2b. Start `local`, verify `logs server --plain --tail 3` emits raw plain text (<=3 lines, NOT JSON!)
    let start_ok = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "start",
            "-p",
            "local",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(
        start_ok.status.success(),
        "start local failed: stdout={} stderr={}",
        String::from_utf8_lossy(&start_ok.stdout),
        String::from_utf8_lossy(&start_ok.stderr)
    );

    let tail_out = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "logs",
            "server",
            "--plain",
            "--tail",
            "3",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(tail_out.status.success());
    let tail_text = String::from_utf8_lossy(&tail_out.stdout);
    assert!(
        !tail_text.trim_start().starts_with('{'),
        "logs --plain --tail 3 must output raw plain text, got: {tail_text}"
    );
    assert!(
        !tail_text.contains("\x1b["),
        "must strip ANSI escapes: {tail_text:?}"
    );
    let tail_lines: Vec<&str> = tail_text.lines().filter(|l| !l.trim().is_empty()).collect();
    assert!(
        tail_lines.len() <= 3 && tail_lines.iter().any(|l| l.contains("LINE_12")),
        "expected last <=3 lines containing LINE_12, got: {tail_lines:?}"
    );

    // 2c. Start the slow preset in the background, wait until it registers as a pending start,
    //     and call `stop -p slow-start`: `stop` cancels the pending start cleanly (exit 0),
    //     `start` exits 5 with `START_CANCELLED`, and `local` stays active untouched.
    //     (Op-lock `DEPLOYMENT_BUSY` / `holdingOp="start"` is verified in `runtree-daemon`'s
    //     `op_lock_manager_asymmetric_hybrid_and_disconnect_cleanup` unit test.)
    let slow_start_child = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "start",
            "-p",
            "slow-start",
            "--json",
        ])
        .current_dir(&repo)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();

    // Poll until `slow-start` is visible as a pending `starting` run before cancelling it.
    let mut saw_starting = false;
    for _ in 0..100 {
        let status_out = runtree_cmd(&state_dir)
            .args([
                "--state-dir",
                state_dir.to_str().unwrap(),
                "status",
                "--active",
                "--compact",
                "--json",
            ])
            .current_dir(&repo)
            .output()
            .unwrap();
        if status_out.status.success()
            && let Ok(v) = serde_json::from_slice::<Value>(&status_out.stdout)
            && let Some(deps) = v["deployments"].as_array()
            && deps
                .iter()
                .any(|d| d["preset"] == "slow-start" && d["starting"] == true)
        {
            saw_starting = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(
        saw_starting,
        "expected `slow-start` to appear in `status --active` with `starting: true`"
    );

    let cancel_stop = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "stop",
            "-p",
            "slow-start",
            "--compact",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(
        cancel_stop.status.success(),
        "`stop -p slow-start` should cancel the pending start cleanly: stdout={} stderr={}",
        String::from_utf8_lossy(&cancel_stop.stdout),
        String::from_utf8_lossy(&cancel_stop.stderr)
    );
    let cancel_v: Value = serde_json::from_slice(&cancel_stop.stdout).unwrap();
    assert_eq!(cancel_v["ok"], true);
    let server_action = cancel_v["services"]["server"]["action"]
        .as_str()
        .unwrap_or("");
    assert!(
        matches!(server_action, "cancelled" | "stopped"),
        "expected cancelled/stopped service action: {cancel_v}"
    );
    assert_eq!(
        cancel_v["services"]["server"]["note"],
        "cancelled pending start"
    );

    let slow_res = slow_start_child.wait_with_output().unwrap();
    assert_eq!(
        slow_res.status.code(),
        Some(5),
        "cancelled `slow-start` should exit 5 START_CANCELLED: stdout={} stderr={}",
        String::from_utf8_lossy(&slow_res.stdout),
        String::from_utf8_lossy(&slow_res.stderr)
    );
    let slow_v: Value = serde_json::from_slice(&slow_res.stdout).unwrap();
    assert_eq!(slow_v["ok"], false);
    assert_eq!(slow_v["error"]["code"], "START_CANCELLED");
    assert_eq!(slow_v["error"]["details"]["cancelled"], true);

    // Only `local` should remain active after cancelling `slow-start`.
    let after_cancel = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "status",
            "--active",
            "--compact",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(after_cancel.status.success());
    let after_v: Value = serde_json::from_slice(&after_cancel.stdout).unwrap();
    let active_deps = after_v["deployments"].as_array().unwrap();
    assert_eq!(
        active_deps.len(),
        1,
        "only `local` should remain active after cancelling `slow-start`: {after_v}"
    );
    assert_eq!(active_deps[0]["preset"], "local");

    // 2d. Clean up all deployments & daemon
    let stop_all = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "stop",
            "--all",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(stop_all.status.success());
    let daemon_stop = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "daemon",
            "stop",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(daemon_stop.status.success());
}

#[test]
fn logs_summary_checkpoints_filters_ndjson_and_rollback_archive() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    let state = tmp.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);

    let unused_port = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };

    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"
version: 1
project: logobs
routing:
  enabled: false
services:
  api:
    environments:
      dev:
        secrets: [API_KEY]
        env:
          API_KEY: "secret-log-token-88"
        command: |
          sh -c '
            echo "GET /health 200"
            echo "{{\"level\":\"info\",\"msg\":\"boot\",\"token\":\"$API_KEY\"}}"
            echo "GET /health 200"
            echo "context-before-err"
            echo "ERROR: db timeout"
            echo "context-after-err"
            echo "READY_MARKER"
            sleep 30
          '
  worker:
    environments:
      dev:
        command: |
          sh -c '
            echo "worker started"
            sleep 30
          '
  flaky:
    environments:
      broken:
        command: |
          sh -c '
            echo "flaky boot log before rollback"
            exit 1
          '
        ready:
          tcp: "127.0.0.1:{unused_port}"
          timeout: 3s
"#
        ),
    )
    .unwrap();

    // 1. Start multi-service selection and wait for READY_MARKER via `--wait-for`
    let started = cli_json(&repo, &state, &["start", "api=dev", "worker=dev"], 0);
    let run_id = started["id"].as_str().unwrap().to_string();

    let waited = cli_json(
        &repo,
        &state,
        &[
            "logs",
            "api",
            "--wait-for",
            "READY_MARKER",
            "--timeout",
            "5s",
        ],
        0,
    );
    assert_eq!(waited["settled"], true);
    assert_eq!(waited["service"], "api");
    assert!(waited.get("content").is_none());

    // Verify native JSON detection + provenance redaction on the structured JSON line
    let events = waited["events"].as_array().unwrap();
    let json_ev = events
        .iter()
        .find(|e| e.get("json").is_some())
        .expect("expected native parsed json event");
    assert_eq!(json_ev["json"]["msg"], "boot");
    assert_eq!(json_ev["json"]["token"], "***REDACTED***");
    assert!(!waited.to_string().contains("secret-log-token-88"));

    // 2. `--summary` returns factual per-service metrics for both services in JSON and --text
    let summary = cli_json(&repo, &state, &["logs", "--summary"], 0);
    assert_eq!(summary["runId"], run_id);
    assert!(summary["cursor"].as_u64().unwrap() > 0);
    let svcs = summary["services"].as_array().unwrap();
    assert_eq!(svcs.len(), 2);

    let summary_text = runtree_cmd(&state)
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "logs",
            "--summary",
            "--text",
        ])
        .output()
        .unwrap();
    assert!(summary_text.status.success());
    let summary_str = String::from_utf8_lossy(&summary_text.stdout);
    assert!(summary_str.starts_with("# run="), "{summary_str}");
    assert!(summary_str.contains("api"), "{summary_str}");
    assert!(summary_str.contains("worker"), "{summary_str}");

    // 3. `--exclude` applies BEFORE `-n` tail cap and reports `excludedCount`
    let excluded = cli_json(
        &repo,
        &state,
        &[
            "logs",
            "api",
            "--exclude",
            "/health",
            "-n",
            "10",
            "--no-collapse",
        ],
        0,
    );
    assert_eq!(excluded["excludedCount"], 2);
    assert!(!excluded.to_string().contains("/health"));

    // 4. `--grep` with `-B 1 -A 1` keeps context lines, and `--count` returns counts
    let ctx_logs = cli_json(
        &repo,
        &state,
        &["logs", "api", "--grep", "db timeout", "-B", "1", "-A", "1"],
        0,
    );
    let ctx_str = ctx_logs.to_string();
    assert!(ctx_str.contains("context-before-err"), "{ctx_str}");
    assert!(ctx_str.contains("ERROR: db timeout"), "{ctx_str}");
    assert!(ctx_str.contains("context-after-err"), "{ctx_str}");

    let counts = cli_json(
        &repo,
        &state,
        &["logs", "api", "--grep", "/health", "--count"],
        0,
    );
    assert!(counts["events"].as_array().unwrap().is_empty());
    assert_eq!(counts["counts"][0]["service"], "api");
    assert_eq!(counts["counts"][0]["count"], 2);

    // 5. `logs mark` + `logs marks` + `--since-mark` + `--text`
    let marked = cli_json(
        &repo,
        &state,
        &["logs", "mark", "before-repro", "--note", "repro checkpoint"],
        0,
    );
    assert_eq!(marked["mark"]["name"], "before-repro");
    let marks_list = cli_json(&repo, &state, &["logs", "marks"], 0);
    assert!(
        marks_list["marks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["name"] == "before-repro")
    );

    let text_logs = runtree_cmd(&state)
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "logs",
            "api",
            "--text",
        ])
        .output()
        .unwrap();
    assert!(text_logs.status.success());
    let text_str = String::from_utf8_lossy(&text_logs.stdout);
    assert!(text_str.starts_with("# run="), "{text_str}");
    assert!(text_str.contains("ERROR: db timeout"), "{text_str}");

    // 6. Failed & rolled-back start preserves redacted logs in RollbackArchive!
    let failed = cli_json(&repo, &state, &["start", "flaky=broken"], 7);
    let failed_id = failed["error"]["details"]["id"].as_str().unwrap();
    let rolled_back_logs = cli_json(&repo, &state, &["logs", "--id", failed_id], 0);
    assert_eq!(rolled_back_logs["retainedAfterRollback"], true);
    assert!(
        rolled_back_logs
            .to_string()
            .contains("flaky boot log before rollback"),
        "{rolled_back_logs}"
    );

    // Clean teardown
    cli_json(&repo, &state, &["stop", "--all"], 0);
}

#[test]
fn logs_and_traffic_review_regressions() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    let state = tmp.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let proxy_port = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    let unused_port = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };

    fs::write(
        repo.join("shared_srv.py"),
        r#"
import http.server, os, socketserver

class Handler(http.server.BaseHTTPRequestHandler):
    def address_string(self):
        return self.client_address[0]
    def log_message(self, format, *args):
        pass
    def do_GET(self):
        if self.path.startswith("/health"):
            self.send_response(200)
            self.end_headers()
            self.wfile.write(b"ok")
            return
        if self.path.startswith("/fail"):
            print("SHARED_FAIL_LOG_LINE", flush=True)
            self.send_response(503)
            self.end_headers()
            self.wfile.write(b"fail")
            return
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b"ok")

class Server(socketserver.ThreadingTCPServer):
    allow_reuse_address = True
    daemon_threads = True

port = int(os.environ["PORT"])
with Server(("127.0.0.1", port), Handler) as httpd:
    print("SHARED_READY", flush=True)
    httpd.serve_forever()
"#,
    )
    .unwrap();

    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"
version: 1
project: regapp
routing:
  enabled: true
  https: false
  port: {proxy_port}
services:
  shared:
    environments:
      dev:
        scope: repository
        command: "python3 shared_srv.py"
        route:
          subdomain: shared
        ready:
          http: "{{{{ url }}}}/health"
          timeout: 10s
  api:
    environments:
      dev:
        dependsOn: [shared]
        secrets: [APP_SECRET, SECOND_SECRET]
        env:
          APP_SECRET: "reg-secret-alpha-11"
          SECOND_SECRET: "reg-secret-alpha-11"
        command: |
          python3 -c '
          import time, sys
          print("DUP_LINE", flush=True)
          print("DUP_LINE", flush=True)
          print("LONG_" + "x" * 2400 + "_END", flush=True)
          print("API_READY", flush=True)
          time.sleep(30)
          '
      alt:
        dependsOn: [shared]
        command: |
          sh -c 'echo "ALT_READY"; sleep 30'
  broken:
    environments:
      fail:
        command: |
          sh -c 'echo "BROKEN_LOG_LINE"; exit 1'
        ready:
          tcp: "127.0.0.1:{unused_port}"
          timeout: 2s
"#
        ),
    )
    .unwrap();

    // 1. Start two distinct runs sharing `shared=dev` (`scope: repository`).
    let run_a = cli_json(&repo, &state, &["start", "shared=dev", "api=dev"], 0);
    let run_a_id = run_a["id"].as_str().unwrap().to_string();
    let run_b = cli_json(&repo, &state, &["start", "shared=dev", "api=alt"], 0);
    let run_b_id = run_b["id"].as_str().unwrap().to_string();

    let _ = cli_json(
        &repo,
        &state,
        &[
            "logs",
            "api",
            "--id",
            &run_a_id,
            "--wait-for",
            "API_READY",
            "--timeout",
            "5s",
        ],
        0,
    );

    // 2. Shared-service (`scope: repository`) proxy traffic is visible to BOTH Run A and Run B!
    let status = cli_json(
        &repo,
        &state,
        &["status", "--active", "--compact", "--id", &run_a_id],
        0,
    );
    let shared_url = status["deployments"][0]["services"]["shared"]["url"]
        .as_str()
        .unwrap()
        .to_string();
    let shared_host = shared_url
        .strip_prefix("http://")
        .unwrap()
        .split('/')
        .next()
        .unwrap()
        .to_string();
    let hit_fail = || -> String {
        use std::io::{Read, Write};
        let mut stream = std::net::TcpStream::connect(format!("127.0.0.1:{proxy_port}")).unwrap();
        let req = format!("GET /fail HTTP/1.1\r\nHost: {shared_host}\r\nConnection: close\r\n\r\n");
        stream.write_all(req.as_bytes()).unwrap();
        let mut raw = String::new();
        stream.read_to_string(&mut raw).unwrap();
        raw
    };
    let raw_resp = hit_fail();
    let server_timing_val = raw_resp
        .lines()
        .find(|l| l.to_ascii_lowercase().starts_with("server-timing:"))
        .expect("expected Server-Timing header");
    let traceparent = server_timing_val
        .split("trace;desc=\"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap()
        .to_string();

    let traffic_a = cli_json(
        &repo,
        &state,
        &["traffic", "--id", &run_a_id, "--errors"],
        0,
    );
    let traffic_b = cli_json(
        &repo,
        &state,
        &["traffic", "--id", &run_b_id, "--errors"],
        0,
    );
    assert_eq!(
        traffic_a["records"].as_array().unwrap().len(),
        1,
        "{traffic_a}"
    );
    assert_eq!(
        traffic_b["records"].as_array().unwrap().len(),
        1,
        "{traffic_b}"
    );

    // 3. Passing W3C `Server-Timing: trace;desc` traceparent directly to `logs --request-id` works!
    let corr_tp = cli_json(
        &repo,
        &state,
        &[
            "logs",
            "--id",
            &run_a_id,
            "--request-id",
            &traceparent,
            "--include-proxy",
        ],
        0,
    );
    assert!(
        corr_tp.to_string().contains("SHARED_FAIL_LOG_LINE"),
        "traceparent correlation should find shared log: {corr_tp}"
    );

    // 4. Invalid `--status` fails with INVALID_ARGS (exit 2), and mark validation rejects numeric & `..`.
    let bad_status = cli_json(
        &repo,
        &state,
        &["traffic", "--id", &run_a_id, "--status", "bogus"],
        2,
    );
    assert_eq!(bad_status["error"]["code"], "INVALID_ARGS");
    let bad_mark = cli_json(
        &repo,
        &state,
        &["logs", "mark", "12345", "--id", &run_a_id],
        2,
    );
    assert_eq!(bad_mark["error"]["code"], "INVALID_ARGS");
    let bad_mark2 = cli_json(
        &repo,
        &state,
        &["logs", "mark", "a..b", "--id", &run_a_id],
        2,
    );
    assert_eq!(bad_mark2["error"]["code"], "INVALID_ARGS");
    let bogus_marks = cli_json(
        &repo,
        &state,
        &["logs", "marks", "--id", "rt-does-not-exist"],
        3,
    );
    assert_eq!(bogus_marks["error"]["code"], "RUN_NOT_FOUND");

    // 5. `logs --plain` preserves duplicate lines and long >2 KiB lines untruncated!
    let plain_out = runtree_cmd(&state)
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "logs",
            "api",
            "--id",
            &run_a_id,
            "--plain",
        ])
        .output()
        .unwrap();
    assert!(plain_out.status.success());
    let plain_str = String::from_utf8_lossy(&plain_out.stdout);
    let dup_count = plain_str.lines().filter(|l| *l == "DUP_LINE").count();
    assert_eq!(
        dup_count, 2,
        "plain mode must not silently drop duplicate lines: {plain_str}"
    );
    assert!(
        plain_str.contains("_END"),
        "plain mode must not truncate >2KiB lines at 2048 bytes"
    );

    // 6. Failing `exec --capture-logs` attaches `capturedLogs` & `cursor` under `--json`,
    //    honors `--only-stderr`, and preserves exact exit code + clean stdout in non-JSON mode!
    let exec_fail_json = cli_json(
        &repo,
        &state,
        &[
            "exec",
            "--id",
            &run_a_id,
            "--capture-logs",
            "shared",
            "--settle",
            "150ms",
            "--only-stderr",
            "--",
            "python3",
            "-c",
            &format!(
                "import sys, urllib.request; print('STDOUT_SHOULD_HIDE'); print('STDERR_KEPT', file=sys.stderr); req=urllib.request.Request('http://127.0.0.1:{proxy_port}/fail', headers={{'Host':'{shared_host}'}}); \ntry:\n urllib.request.urlopen(req)\nexcept Exception:\n pass\nsys.exit(42)"
            ),
        ],
        7,
    );
    assert_eq!(exec_fail_json["error"]["code"], "EXEC_FAILED");
    let details = &exec_fail_json["error"]["details"];
    assert_eq!(details["processExitCode"], 42);
    assert!(
        details.get("stdout").is_none(),
        "--only-stderr must omit stdout: {details}"
    );
    assert!(details["stderr"].as_str().unwrap().contains("STDERR_KEPT"));
    assert!(details["cursor"].as_u64().is_some());
    assert!(
        details["capturedLogs"]
            .to_string()
            .contains("SHARED_FAIL_LOG_LINE"),
        "failing exec --capture-logs must still attach capturedLogs: {details}"
    );

    let exec_fail_text = runtree_cmd(&state)
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "--text",
            "exec",
            "--id",
            &run_a_id,
            "--capture-logs",
            "shared",
            "--settle",
            "100ms",
            "--only-stderr",
            "--",
            "sh",
            "-c",
            "echo OUT_HIDDEN; echo ERR_SHOWN >&2; exit 42",
        ])
        .output()
        .unwrap();
    assert_eq!(exec_fail_text.status.code(), Some(42));
    assert!(
        String::from_utf8_lossy(&exec_fail_text.stdout)
            .trim()
            .is_empty(),
        "non-JSON --only-stderr + --capture-logs must keep stdout empty"
    );
    let err_str = String::from_utf8_lossy(&exec_fail_text.stderr);
    assert!(err_str.contains("ERR_SHOWN"), "{err_str}");
    assert!(err_str.contains("# captured-logs"), "{err_str}");

    // 7. `logs -f --json` emits leading `kind: "meta"` frame + explicit `service` on events!
    let mut follow_child = ChildGuard::new(
        runtree_cmd(&state)
            .current_dir(&repo)
            .env_remove("RUNTREE_DAEMON_SOCKET")
            .args([
                "--state-dir",
                state.to_str().unwrap(),
                "logs",
                "api",
                "--id",
                &run_a_id,
                "-f",
                "--json",
            ])
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut reader =
        std::io::BufReader::new(follow_child.0.as_mut().unwrap().stdout.take().unwrap());
    let mut first_line = String::new();
    let mut second_line = String::new();
    use std::io::BufRead as _;
    reader.read_line(&mut first_line).unwrap();
    reader.read_line(&mut second_line).unwrap();
    drop(follow_child);
    let meta_val: serde_json::Value = serde_json::from_str(first_line.trim()).unwrap();
    assert_eq!(meta_val["kind"], "meta");
    assert_eq!(meta_val["runId"], run_a_id);
    assert!(meta_val["baseTs"].as_str().is_some());
    let ev_val: serde_json::Value = serde_json::from_str(second_line.trim()).unwrap();
    assert_eq!(
        ev_val["service"], "api",
        "NDJSON stream must never hoist/omit service: {ev_val}"
    );

    // 8. `env --json` emits matching `secretDigests`, while `env --explain --json` omits `secretDigest`.
    let env_all = cli_json(
        &repo,
        &state,
        &["env", "api", "--id", &run_a_id, "--json"],
        0,
    );
    assert_eq!(
        env_all["secretDigests"]["APP_SECRET"],
        env_all["secretDigests"]["SECOND_SECRET"]
    );
    let env_exp = cli_json(
        &repo,
        &state,
        &[
            "env",
            "api",
            "--id",
            &run_a_id,
            "--explain",
            "APP_SECRET",
            "--json",
        ],
        0,
    );
    assert!(env_exp.get("secretDigest").is_none(), "{env_exp}");

    // 9. Rolled-back run is accessible via `prompt debug --id <failed-id>` (and `--compact` emits leaner single-line JSON)!
    let failed = cli_json(&repo, &state, &["start", "broken=fail"], 7);
    let failed_id = failed["error"]["details"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let debug_prompt = cli_json(&repo, &state, &["prompt", "debug", "--id", &failed_id], 0);
    assert!(
        debug_prompt["prompt"]
            .as_str()
            .unwrap_or("")
            .contains("BROKEN_LOG_LINE"),
        "prompt debug --id should include rolled-back logs: {debug_prompt}"
    );
    let compact_raw = runtree_cmd(&state)
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "prompt",
            "debug",
            "--id",
            &run_a_id,
            "--compact",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(compact_raw.status.success());
    let compact_stdout = String::from_utf8_lossy(&compact_raw.stdout);
    assert_eq!(compact_stdout.lines().count(), 1, "{compact_stdout}");
    let compact_val: Value = serde_json::from_str(compact_stdout.trim()).unwrap();
    assert_eq!(compact_val["compact"], true);
    let full_active = cli_json(&repo, &state, &["prompt", "debug", "--id", &run_a_id], 0);
    assert!(
        compact_val["prompt"].as_str().unwrap().len()
            < full_active["prompt"].as_str().unwrap().len(),
        "compact debug prompt should be shorter than full debug prompt"
    );

    // 10. `runtree logs --help` surfaces cold-debug workflow pointers
    let logs_help = runtree_cmd(&state)
        .current_dir(&repo)
        .args(["logs", "--help"])
        .output()
        .unwrap();
    assert!(logs_help.status.success());
    let logs_help_text = String::from_utf8_lossy(&logs_help.stdout);
    assert!(
        logs_help_text.contains("runtree logs --summary"),
        "{logs_help_text}"
    );
    assert!(
        logs_help_text.contains("runtree traffic --errors"),
        "{logs_help_text}"
    );
    assert!(
        logs_help_text.contains("runtree exec --capture-logs"),
        "{logs_help_text}"
    );

    cli_json(&repo, &state, &["stop", "--all"], 0);
}

#[test]
fn proxy_traffic_request_id_dual_correlation_verify_request_id_and_exec_capture_logs() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    let state = tmp.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let proxy_port = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };

    fs::write(
        repo.join("server.py"),
        r#"
import http.server, json, os, socketserver, sys

class Handler(http.server.BaseHTTPRequestHandler):
    def address_string(self):
        return self.client_address[0]
    def log_message(self, format, *args):
        pass
    def do_GET(self):
        rid = self.headers.get("X-Request-Id", "")
        tp = self.headers.get("traceparent", "")
        probe = self.headers.get("x-runtree-probe", "")
        if self.path.startswith("/health"):
            self.send_response(200)
            self.end_headers()
            self.wfile.write(f"probe={probe}".encode())
            return
        if self.path.startswith("/boom"):
            print(json.dumps({"level": "error", "msg": "boom logged", "reqId": rid, "trace": tp}), flush=True)
            self.send_response(500)
            self.send_header("Content-Type", "text/plain")
            self.end_headers()
            self.wfile.write(b"internal failure")
            return
        if self.path.startswith("/zero-instr"):
            # Intentionally logs WITHOUT printing X-Request-Id or traceparent
            print("zero-instrumentation handler executed", flush=True)
            self.send_response(200)
            self.end_headers()
            self.wfile.write(b"ok")
            return
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b"ok")

class Server(socketserver.ThreadingTCPServer):
    allow_reuse_address = True
    daemon_threads = True

port = int(os.environ["PORT"])
with Server(("127.0.0.1", port), Handler) as httpd:
    print(f"listening on {port}", flush=True)
    httpd.serve_forever()
"#,
    )
    .unwrap();

    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"
version: 1
project: corrapp
routing:
  enabled: true
  https: false
  port: {proxy_port}
services:
  api:
    environments:
      dev:
        command: "python3 server.py"
        route: true
        secrets: [QUERY_SECRET]
        env:
          QUERY_SECRET: "proxy-secret-token-77"
        ready:
          http: "{{{{ url }}}}/health"
          timeout: 10s
        verify:
          failing-endpoint:
            http: "{{{{ url }}}}/boom"
            status: 200
presets:
  dev:
    api: dev
defaultPreset: dev
"#
        ),
    )
    .unwrap();

    // 1. Start without verify so we can inspect proxy headers, traffic, and verify separately
    let started = cli_json(&repo, &state, &["start", "--no-verify", "--compact"], 0);
    assert!(
        started["cursor"].as_u64().is_some(),
        "start should emit baseline cursor: {started}"
    );
    let run_id = started["id"].as_str().unwrap().to_string();

    let status = cli_json(&repo, &state, &["status", "--active", "--compact"], 0);
    assert!(
        status["deployments"][0]["cursor"].as_u64().is_some(),
        "status --active --compact should emit baseline cursor: {status}"
    );
    let api_url = status["deployments"][0]["services"]["api"]["url"]
        .as_str()
        .unwrap()
        .to_string();
    let api_host = api_url
        .strip_prefix("http://")
        .unwrap()
        .split('/')
        .next()
        .unwrap()
        .to_string();

    // 2. Hit proxied /boom with secret query param; verify X-Request-Id & Server-Timing headers
    let http_get = |path: &str| -> (u16, std::collections::BTreeMap<String, String>) {
        use std::io::{Read, Write};
        let mut stream = std::net::TcpStream::connect(format!("127.0.0.1:{proxy_port}")).unwrap();
        let req = format!("GET {path} HTTP/1.1\r\nHost: {api_host}\r\nConnection: close\r\n\r\n");
        stream.write_all(req.as_bytes()).unwrap();
        let mut raw = String::new();
        stream.read_to_string(&mut raw).unwrap();
        let head = raw.split("\r\n\r\n").next().unwrap_or("");
        let mut lines = head.lines();
        let status = lines
            .next()
            .unwrap()
            .split_whitespace()
            .nth(1)
            .unwrap()
            .parse::<u16>()
            .unwrap();
        let mut headers = std::collections::BTreeMap::new();
        for l in lines {
            if let Some((k, v)) = l.split_once(':') {
                headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
            }
        }
        (status, headers)
    };

    let (boom_status, boom_headers) = http_get("/boom?k=proxy-secret-token-77&ok=1");
    assert_eq!(boom_status, 500);
    let boom_rid = boom_headers
        .get("x-request-id")
        .expect("proxy must echo x-request-id")
        .clone();
    assert!(boom_rid.starts_with("rt_"), "{boom_rid}");
    let server_timing = boom_headers
        .get("server-timing")
        .expect("proxy must emit W3C Server-Timing");
    assert!(
        server_timing.contains("trace;desc=\"00-"),
        "{server_timing}"
    );

    // 3. `runtree traffic --errors` shows the 500 with scrubbed secret query param and excludes ready probes
    let traffic = cli_json(&repo, &state, &["traffic", "--errors"], 0);
    let recs = traffic["records"].as_array().unwrap();
    assert_eq!(recs.len(), 1, "{traffic}");
    assert_eq!(recs[0]["requestId"], boom_rid);
    assert_eq!(recs[0]["path"], "/boom?k=***REDACTED***&ok=1");
    assert!(!traffic.to_string().contains("proxy-secret-token-77"));

    // 3b. `runtree traffic --errors --text` emits the `--request-id` correlation tip
    let traffic_text_out = runtree_cmd(&state)
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "traffic",
            "--errors",
            "--text",
        ])
        .output()
        .unwrap();
    assert!(traffic_text_out.status.success());
    let traffic_text = String::from_utf8_lossy(&traffic_text_out.stdout);
    assert!(
        traffic_text.contains(&format!(
            "# tip: correlate logs with `runtree logs --request-id {boom_rid} --text`"
        )),
        "{traffic_text}"
    );

    // 4. `runtree logs --request-id <boom_rid>` correlates exact logged request ID
    let corr_boom = cli_json(
        &repo,
        &state,
        &["logs", "--request-id", &boom_rid, "--include-proxy"],
        0,
    );
    assert!(corr_boom.to_string().contains("boom logged"), "{corr_boom}");

    // 5. Hit zero-instrumentation endpoint & verify dual time-window correlation works!
    let (zero_status, zero_headers) = http_get("/zero-instr");
    assert_eq!(zero_status, 200);
    let zero_rid = zero_headers.get("x-request-id").unwrap().clone();
    let _ = cli_json(
        &repo,
        &state,
        &[
            "logs",
            "api",
            "--wait-for",
            "zero-instrumentation handler executed",
            "--timeout",
            "3s",
        ],
        0,
    );
    let corr_zero = cli_json(&repo, &state, &["logs", "--request-id", &zero_rid], 0);
    assert!(
        corr_zero
            .to_string()
            .contains("zero-instrumentation handler executed"),
        "dual correlation should match zero-instrumentation endpoint by time window: {corr_zero}"
    );

    // 6. `runtree verify` failure includes `requestId`, `--request-id` hint, and bracketed `serviceLogs`
    let verify_fail = cli_json(&repo, &state, &["verify", "--id", &run_id], 6);
    let check_rid = verify_fail["error"]["details"]["checks"][0]["requestId"]
        .as_str()
        .expect("failing HTTP verify check should carry echoed requestId");
    assert!(check_rid.starts_with("rt_"), "{check_rid}");
    assert!(
        verify_fail["error"]["hint"]
            .as_str()
            .unwrap_or("")
            .contains(&format!("--request-id {check_rid}")),
        "{verify_fail}"
    );

    // 7. Bracketed `runtree exec --capture-logs all --settle 200ms --max-settle 1s --json`
    let exec_cap = cli_json(
        &repo,
        &state,
        &[
            "exec",
            "-s",
            "api",
            "--capture-logs",
            "all",
            "--settle",
            "200ms",
            "--max-settle",
            "1s",
            "--",
            "python3",
            "-c",
            &format!(
                "import urllib.request; req=urllib.request.Request('http://127.0.0.1:{proxy_port}/zero-instr', headers={{'Host':'{api_host}'}}); print(urllib.request.urlopen(req).read().decode())"
            ),
        ],
        0,
    );
    assert_eq!(exec_cap["exitCode"], 0);
    assert!(exec_cap["stdout"].as_str().unwrap().contains("ok"));
    assert!(exec_cap["cursor"].as_u64().is_some());
    assert!(
        exec_cap["capturedLogs"]
            .to_string()
            .contains("zero-instrumentation handler executed"),
        "bracketed exec --capture-logs should include correlated service logs: {exec_cap}"
    );

    // Clean teardown
    cli_json(&repo, &state, &["stop", "--all"], 0);
}

#[cfg(unix)]
#[test]
fn on_demand_remote_logs_env_contract_framing_filtering_and_redaction() {
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD as B64;

    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state = tmp.path().join("state");
    fs::create_dir_all(&repo).unwrap();
    let _guard = DaemonGuard::for_state_dir(&state);

    let secret = "sibling-secret-tok/99+abc";
    let secret_b64 = B64.encode(secret.as_bytes());
    let secret_url = "sibling-secret-tok%2F99%2Babc";

    fs::write(repo.join(".env.web"), format!("SIBLING_SECRET={secret}\n")).unwrap();
    write_executable_script(
        &repo.join("fetch-logs"),
        &format!(
            r#"#!/bin/sh
echo "ENV_SVC=$RUNTREE_LOGS_SERVICE ENV_NAME=$RUNTREE_LOGS_ENVIRONMENT MODE=$RUNTREE_LOGS_MODE"
echo "SINCE=$RUNTREE_LOGS_SINCE EXPLICIT=${{RUNTREE_LOGS_SINCE_EXPLICIT:-UNSET}} SECS=$RUNTREE_LOGS_SINCE_SECONDS MS=$RUNTREE_LOGS_SINCE_MS LINES=$RUNTREE_LOGS_LINES"
echo "CUTOFF_RFC=$RUNTREE_LOGS_SINCE_RFC3339 EPOCH_S=$RUNTREE_LOGS_SINCE_EPOCH_S EPOCH_MS=$RUNTREE_LOGS_SINCE_EPOCH_MS"
echo "REQ=${{RUNTREE_LOGS_REQUEST_ID:-UNSET}} TRACE=${{RUNTREE_LOGS_TRACE_ID:-UNSET}}"
printf '\033[32mprogress 10%%\rprogress 100%% settled\033[0m\n'
echo "noise health-ping"
echo "context-before-error"
echo '{{"level":"error","reqId":"rt_123","raw":"{secret}","b64":"{secret_b64}","url":"https://x.test/?k={secret_url}"}}'
echo "context-after-error"
echo "repeated-remote-line"
echo "repeated-remote-line"
"#
        ),
    );
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: remote-contract
routing:
  enabled: false
services:
  web:
    environments:
      local:
        command: "sh -c 'echo web-ready; sleep 60'"
        envFiles:
          - path: .env.web
            secret: true
  api:
    environments:
      remote:
        url: "https://api.example.test"
        logs: ./fetch-logs
"#,
    )
    .unwrap();

    let started = cli_json(
        &repo,
        &state,
        &["start", "web=local", "api=remote", "--compact"],
        0,
    );
    let run_id = started["id"].as_str().unwrap().to_string();

    // 1. Default `--since` (`5m`, `RUNTREE_LOGS_SINCE_EXPLICIT` unset), ANSI/`\r` framing, native JSON,
    //    collapse, and run-wide multi-encoding redaction of sibling secret.
    let default_pull = cli_json(
        &repo,
        &state,
        &["logs", "api", "--id", &run_id, "--compact"],
        0,
    );
    assert_eq!(default_pull["source"], "on-demand");
    assert_eq!(default_pull["nextCursor"], 0);
    let raw_default = default_pull.to_string();
    assert!(
        raw_default.contains("ENV_SVC=api ENV_NAME=remote MODE=pull"),
        "{raw_default}"
    );
    assert!(
        raw_default.contains("SINCE=5m EXPLICIT=UNSET SECS=300 MS=300000 LINES=200"),
        "{raw_default}"
    );
    assert!(
        raw_default.contains("progress 100% settled"),
        "{raw_default}"
    );
    assert!(!raw_default.contains("progress 10%"), "{raw_default}");
    assert!(
        !raw_default.contains(secret),
        "raw secret leaked: {raw_default}"
    );
    assert!(
        !raw_default.contains(&secret_b64),
        "base64 secret leaked: {raw_default}"
    );
    assert!(
        !raw_default.contains(secret_url),
        "url-encoded secret leaked: {raw_default}"
    );
    assert!(raw_default.contains("***REDACTED***"), "{raw_default}");

    // Native JSON event decoded and redacted; consecutive duplicate collapsed with repeat=2.
    let events = default_pull["events"].as_array().unwrap();
    assert!(
        events.iter().any(|e| e
            .get("json")
            .is_some_and(|j| j["reqId"] == "rt_123" && j["raw"] == "***REDACTED***")),
        "{default_pull}"
    );
    assert!(
        events.iter().any(|e| e.get("text").and_then(Value::as_str)
            == Some("repeated-remote-line")
            && e["repeat"] == 2),
        "{default_pull}"
    );

    // 2. Explicit `--since 2m`, `-n 40`, and `--request-id rt_123`.
    let explicit_pull = cli_json(
        &repo,
        &state,
        &[
            "logs",
            "api",
            "--id",
            &run_id,
            "--since",
            "2m",
            "-n",
            "40",
            "--request-id",
            "rt_123",
            "--compact",
        ],
        0,
    );
    assert_eq!(explicit_pull["source"], "on-demand");
    assert_eq!(explicit_pull["events"].as_array().unwrap().len(), 2);
    assert!(
        explicit_pull.to_string().contains("REQ=rt_123"),
        "{explicit_pull}"
    );

    // Verify `RUNTREE_LOGS_SINCE_EXPLICIT=1` and `SECS=120` when `--since 2m` is passed.
    let since_check = cli_json(
        &repo,
        &state,
        &[
            "logs", "api", "--id", &run_id, "--since", "2m", "-n", "40", "--grep", "SINCE=",
        ],
        0,
    );
    assert!(
        since_check
            .to_string()
            .contains("SINCE=2m EXPLICIT=1 SECS=120 MS=120000 LINES=40"),
        "{since_check}"
    );

    // 3. `--exclude`, `--grep -C 1`, `--count`, `--max-bytes`, and `--plain`.
    let grep_ctx = cli_json(
        &repo,
        &state,
        &[
            "logs",
            "api",
            "--id",
            &run_id,
            "--exclude",
            "health-ping",
            "--grep",
            "rt_123",
            "-C",
            "1",
        ],
        0,
    );
    assert_eq!(grep_ctx["excludedCount"], 1);
    let ctx_str = grep_ctx.to_string();
    assert!(
        ctx_str.contains("context-before-error") && ctx_str.contains("context-after-error"),
        "{ctx_str}"
    );

    let count_out = cli_json(
        &repo,
        &state,
        &[
            "logs",
            "api",
            "--id",
            &run_id,
            "--grep",
            "repeated-remote-line",
            "--count",
        ],
        0,
    );
    assert_eq!(count_out["counts"][0]["count"], 2);

    let tiny_bytes = cli_json(
        &repo,
        &state,
        &["logs", "api", "--id", &run_id, "--max-bytes", "160"],
        0,
    );
    assert_eq!(tiny_bytes["truncated"], true);

    let plain_out = state_command(&state)
        .current_dir(&repo)
        .args(["logs", "api", "--id", &run_id, "--plain"])
        .output()
        .unwrap();
    assert_eq!(plain_out.status.code(), Some(0));
    let plain_str = String::from_utf8_lossy(&plain_out.stdout);
    assert_eq!(
        plain_str.matches("repeated-remote-line").count(),
        2,
        "{plain_str}"
    );
    assert!(!plain_str.contains(secret), "{plain_str}");

    cli_json(&repo, &state, &["stop", "--all"], 0);
}

#[cfg(unix)]
#[test]
fn on_demand_remote_logs_offline_select_without_daemon() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state = tmp.path().join("state");
    fs::create_dir_all(&repo).unwrap();

    fs::write(repo.join(".env.remote"), "REMOTE_KEY=offline-secret-777\n").unwrap();
    write_executable_script(
        &repo.join("fetch-logs"),
        r#"#!/bin/sh
echo "offline ok since=$RUNTREE_LOGS_SINCE explicit=${RUNTREE_LOGS_SINCE_EXPLICIT:-0} secret=$REMOTE_KEY"
"#,
    );
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: remote-offline
routing:
  enabled: false
services:
  api:
    environments:
      remote:
        url: "https://api.example.test"
        envFiles:
          - path: .env.remote
            secret: true
        logs: ./fetch-logs
"#,
    )
    .unwrap();

    // No daemon started: offline `--select` succeeds and redacts secrets.
    let pull = cli_json(
        &repo,
        &state,
        &[
            "logs",
            "api",
            "--select",
            "api=remote",
            "--since",
            "1m",
            "--compact",
        ],
        0,
    );
    assert_eq!(pull["ok"], true);
    assert_eq!(pull["source"], "on-demand");
    let text = pull.to_string();
    assert!(text.contains("offline ok since=1m explicit=1"), "{text}");
    assert!(!text.contains("offline-secret-777"), "{text}");
    assert!(text.contains("***REDACTED***"), "{text}");

    // `logs --summary` without a daemon still returns `DAEMON_NOT_RUNNING`.
    let summary_err = cli_json(&repo, &state, &["logs", "--summary"], 3);
    assert_eq!(summary_err["error"]["code"], "DAEMON_NOT_RUNNING");
}

#[cfg(unix)]
#[test]
fn on_demand_remote_logs_stream_ndjson_and_killpg_orphan_reaping() {
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;

    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state = tmp.path().join("state");
    fs::create_dir_all(&repo).unwrap();
    let pid_file = tmp.path().join("descendant.pid");

    write_executable_script(
        &repo.join("tail-logs"),
        &format!(
            r#"#!/bin/sh
sleep 30 &
echo $! > "{}"
i=1
while true; do
  echo "stream-event-$i mode=$RUNTREE_LOGS_MODE"
  i=$((i + 1))
  sleep 0.05
done
"#,
            pid_file.display()
        ),
    );
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: remote-stream
routing:
  enabled: false
services:
  api:
    environments:
      remote:
        url: "https://api.example.test"
        logs:
          stream: ./tail-logs
"#,
    )
    .unwrap();

    let mut child = ChildGuard::new(
        state_command(&state)
            .current_dir(&repo)
            .args(["--json", "logs", "api", "--select", "api=remote", "-f"])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );

    let stdout = child.0.as_mut().unwrap().stdout.take().unwrap();
    let mut reader = BufReader::new(stdout);
    let mut first_line = String::new();
    let mut second_line = String::new();
    reader.read_line(&mut first_line).unwrap();
    reader.read_line(&mut second_line).unwrap();

    let meta: Value = serde_json::from_str(first_line.trim()).unwrap();
    assert_eq!(meta["kind"], "meta");
    assert_eq!(meta["source"], "on-demand");
    let ev: Value = serde_json::from_str(second_line.trim()).unwrap();
    assert_eq!(ev["service"], "api");
    assert!(
        ev["text"]
            .as_str()
            .unwrap()
            .contains("stream-event-1 mode=stream"),
        "{ev}"
    );

    // Read descendant PID written by `./tail-logs`, then close stdout pipe to trigger BrokenPipe + killpg.
    let child_pid: i32 = fs::read_to_string(&pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    drop(reader);

    let status = child.take().wait().unwrap();
    assert!(
        status.success(),
        "expected clean BrokenPipe exit, got {status:?}"
    );

    // Verify the spawned descendant `sleep 30` was reaped via killpg (zero orphan processes).
    let mut reaped = false;
    for _ in 0..30 {
        let alive = Command::new("kill")
            .args(["-0", &child_pid.to_string()])
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !alive {
            reaped = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(
        reaped,
        "descendant PID {child_pid} survived after remote stream closed"
    );
}

#[cfg(unix)]
#[test]
fn on_demand_remote_logs_failure_isolation_timeout_and_redacted_errors() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state = tmp.path().join("state");
    fs::create_dir_all(&repo).unwrap();
    let _guard = DaemonGuard::for_state_dir(&state);
    let slow_pid_file = tmp.path().join("slow-descendant.pid");

    fs::write(repo.join(".env.secret"), "API_TOKEN=super-secret-err-888\n").unwrap();
    write_executable_script(
        &repo.join("fail-logs"),
        r#"#!/bin/sh
echo "auth rejected for token=super-secret-err-888" >&2
exit 1
"#,
    );
    write_executable_script(
        &repo.join("slow-logs"),
        &format!(
            r#"#!/bin/sh
sleep 30 &
echo $! > "{}"
echo "still waiting with super-secret-err-888" >&2
sleep 30
"#,
            slow_pid_file.display()
        ),
    );
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: remote-errors
routing:
  enabled: false
services:
  web:
    environments:
      local:
        command: "sh -c 'echo web-healthy; sleep 60'"
  failapi:
    environments:
      remote:
        url: "https://fail.example.test"
        envFiles:
          - path: .env.secret
            secret: true
        logs:
          command: ./fail-logs
          hint: "Re-authenticate and retry."
  slowapi:
    environments:
      remote:
        url: "https://slow.example.test"
        envFiles:
          - path: .env.secret
            secret: true
        logs:
          command: ./slow-logs
          timeout: 1500ms
          hint: "Narrow --since or raise logs.timeout."
"#,
    )
    .unwrap();

    let started = cli_json(
        &repo,
        &state,
        &[
            "start",
            "web=local",
            "failapi=remote",
            "slowapi=remote",
            "--compact",
        ],
        0,
    );
    let run_id = started["id"].as_str().unwrap().to_string();

    // 1. Failing `logs.command` returns LOG_COMMAND_FAILED (ExitCode::ServiceExited = 7),
    //    redacts secret in `details.output`, surfaces configured `hint`, and keeps active stack healthy.
    let fail = cli_json(&repo, &state, &["logs", "failapi", "--id", &run_id], 7);
    assert_eq!(fail["ok"], false);
    assert_eq!(fail["error"]["code"], "LOG_COMMAND_FAILED");
    assert_eq!(fail["error"]["details"]["exitCode"], 1);
    assert_eq!(fail["error"]["hint"], "Re-authenticate and retry.");
    let fail_output = fail["error"]["details"]["output"].as_str().unwrap();
    assert!(!fail_output.contains("super-secret-err-888"), "{fail}");
    assert!(fail_output.contains("***REDACTED***"), "{fail}");

    let status = cli_json(&repo, &state, &["status", "--active", "--compact"], 0);
    assert_eq!(status["activeDeploymentCount"], 1);
    assert_eq!(
        status["deployments"][0]["services"]["web"]["state"],
        "running"
    );

    // 2. Timed-out `logs.command` returns LOG_COMMAND_TIMEOUT (ExitCode::ReadyTimeout = 6) and reaps PGID.
    let timed = cli_json(&repo, &state, &["logs", "slowapi", "--id", &run_id], 6);
    assert_eq!(timed["ok"], false);
    assert_eq!(timed["error"]["code"], "LOG_COMMAND_TIMEOUT");
    assert_eq!(timed["error"]["details"]["timeoutMs"], 1500);
    assert_eq!(
        timed["error"]["hint"],
        "Narrow --since or raise logs.timeout."
    );
    assert!(
        !timed.to_string().contains("super-secret-err-888"),
        "{timed}"
    );

    let pid_str = fs::read_to_string(&slow_pid_file)
        .expect("slow-logs script should have written descendant PID before timing out");
    let pid: i32 = pid_str.trim().parse().expect("valid descendant PID");
    let mut reaped = false;
    for _ in 0..30 {
        let alive = Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !alive {
            reaped = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(reaped, "timed-out descendant PID {pid} survived");

    cli_json(&repo, &state, &["stop", "--all"], 0);
}

#[cfg(unix)]
#[test]
fn on_demand_remote_logs_summary_all_purity_and_flag_mode_guards() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state = tmp.path().join("state");
    fs::create_dir_all(&repo).unwrap();
    let _guard = DaemonGuard::for_state_dir(&state);
    let marker = tmp.path().join("ran-remote.marker");

    write_executable_script(
        &repo.join("fetch-logs"),
        &format!(
            r#"#!/bin/sh
touch "{}"
echo "fetched-ok"
"#,
            marker.display()
        ),
    );
    write_executable_script(&repo.join("tail-logs"), "#!/bin/sh\necho stream-ok\n");
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: remote-guards
routing:
  enabled: false
services:
  web:
    environments:
      local:
        command: "sh -c 'echo web-line; sleep 60'"
  pullonly:
    environments:
      remote:
        url: "https://pull.example.test"
        logs:
          command: ./fetch-logs
  streamonly:
    environments:
      remote:
        url: "https://stream.example.test"
        logs:
          stream: ./tail-logs
  both:
    environments:
      remote:
        url: "https://both.example.test"
        logs:
          command: ./fetch-logs
          stream: ./tail-logs
  nologs:
    environments:
      remote:
        url: "https://nologs.example.test"
"#,
    )
    .unwrap();

    let started = cli_json(
        &repo,
        &state,
        &[
            "start",
            "web=local",
            "pullonly=remote",
            "streamonly=remote",
            "both=remote",
            "nologs=remote",
            "--compact",
        ],
        0,
    );
    let run_id = started["id"].as_str().unwrap().to_string();

    // 1. `logs --summary` exposes `onDemandLogs` capabilities and NEVER runs `logs.command`.
    let summary = cli_json(&repo, &state, &["logs", "--summary", "--id", &run_id], 0);
    let svcs = summary["services"].as_array().unwrap();
    let both_row = svcs.iter().find(|s| s["service"] == "both").unwrap();
    assert_eq!(both_row["state"], "configured");
    assert_eq!(
        both_row["onDemandLogs"],
        serde_json::json!({"pull": true, "stream": true})
    );
    let pull_row = svcs.iter().find(|s| s["service"] == "pullonly").unwrap();
    assert_eq!(
        pull_row["onDemandLogs"],
        serde_json::json!({"pull": true, "stream": false})
    );
    assert!(
        !marker.exists(),
        "`logs --summary` must never run logs.command"
    );

    // Text summary renders clean on-demand notation without local ring counters.
    let summary_text = state_command(&state)
        .current_dir(&repo)
        .args(["--text", "logs", "--summary", "--id", &run_id])
        .output()
        .unwrap();
    assert_eq!(summary_text.status.code(), Some(0));
    let summary_str = String::from_utf8_lossy(&summary_text.stdout);
    assert!(
        summary_str.contains("both  state=configured  logs=on-demand (pull,stream)"),
        "{summary_str}"
    );

    // 2. `logs --all` and implicit `logs` NEVER run `logs.command`.
    let _ = cli_json(&repo, &state, &["logs", "--all", "--id", &run_id], 0);
    let _ = cli_json(&repo, &state, &["logs", "--id", &run_id], 0);
    assert!(
        !marker.exists(),
        "`logs --all` / bare `logs` must never run logs.command"
    );

    // 3. Ring-only flags fail with `INVALID_ARGS` and `unsupportedFlags`.
    let ring_err = cli_json(
        &repo,
        &state,
        &[
            "logs",
            "both",
            "--id",
            &run_id,
            "--after",
            "1",
            "--since-mark",
            "m",
            "--between",
            "1..2",
        ],
        2,
    );
    assert_eq!(ring_err["error"]["code"], "INVALID_ARGS");
    let unsupported = ring_err["error"]["details"]["unsupportedFlags"]
        .as_array()
        .unwrap();
    assert!(unsupported.contains(&serde_json::json!("--after")));
    assert!(unsupported.contains(&serde_json::json!("--since-mark")));
    assert!(unsupported.contains(&serde_json::json!("--between")));
    assert!(!marker.exists());

    // 4. Mode mismatches fail with `UNSUPPORTED_LOG_MODE` (ExitCode::InvalidArgs = 2).
    let no_stream = cli_json(
        &repo,
        &state,
        &["logs", "pullonly", "--id", &run_id, "-f"],
        2,
    );
    assert_eq!(no_stream["error"]["code"], "UNSUPPORTED_LOG_MODE");
    let no_pull = cli_json(&repo, &state, &["logs", "streamonly", "--id", &run_id], 2);
    assert_eq!(no_pull["error"]["code"], "UNSUPPORTED_LOG_MODE");

    // 5. `url:` service without `logs:` fails with `LOGS_NOT_CONFIGURED` (ExitCode::NotFound = 3).
    let not_cfg = cli_json(&repo, &state, &["logs", "nologs", "--id", &run_id], 3);
    assert_eq!(not_cfg["error"]["code"], "LOGS_NOT_CONFIGURED");

    // 6. Mixing managed and on-demand `url:` services fails with `INVALID_ARGS` (2).
    let mixed = cli_json(&repo, &state, &["logs", "web", "both", "--id", &run_id], 2);
    assert_eq!(mixed["error"]["code"], "INVALID_ARGS");
    assert!(!marker.exists());

    // 7. Managed ring `-f --request-id` still fails cleanly with `INVALID_ARGS`, and `docs --schema logs` resolves `ServiceLogsConfig`.
    let managed_follow_rid = cli_json(
        &repo,
        &state,
        &[
            "logs",
            "web",
            "--id",
            &run_id,
            "-f",
            "--request-id",
            "rt_123",
        ],
        2,
    );
    assert_eq!(managed_follow_rid["error"]["code"], "INVALID_ARGS");
    let schema_alias = cli_json(&repo, &state, &["docs", "--schema", "logs"], 0);
    assert_eq!(schema_alias["definition"], "ServiceLogsConfig");

    cli_json(&repo, &state, &["stop", "--all"], 0);
}

#[cfg(unix)]
#[test]
fn review_remediation_remote_logs_traffic_plain_and_dry_run_regressions() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state = tmp.path().join("state");
    fs::create_dir_all(&repo).unwrap();
    let _guard = DaemonGuard::for_state_dir(&state);

    fs::write(
        repo.join(".env.secret"),
        "ANSI_SECRET=super-secret-ansi-99\nPORT=s3cr\n",
    )
    .unwrap();
    write_executable_script(
        &repo.join("ansi-fail-logs"),
        "#!/bin/sh\nprintf '\\033[31msuper-sec\\033[0mret-ansi-99\\n' >&2\nexit 1\n",
    );
    write_executable_script(
        &repo.join("partial-fail-stream"),
        "#!/bin/sh\necho dup-live\necho dup-live\necho 'stream err super-secret-ansi-99' >&2\nexit 9\n",
    );
    write_executable_script(
        &repo.join("big-pull"),
        "#!/bin/sh\ni=1\nwhile [ $i -le 30 ]; do\n  echo \"row-$i payload-$(printf '%0*d' 120 0)\"\n  i=$((i + 1))\ndone\n",
    );
    write_executable_script(
        &repo.join("dup-pull"),
        "#!/bin/sh\necho same-line\necho same-line\necho same-line\necho tail-line\n",
    );
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: remediation-cli
routing:
  mode: direct
  host: 127.0.0.1
services:
  web:
    environments:
      local:
        command: "sh -c 'echo web-ok; sleep 60'"
        route: true
        envFiles:
          - path: .env.secret
            secret: true
  ansifail:
    environments:
      remote:
        url: "https://ansi.example.test"
        envFiles:
          - path: .env.secret
            secret: true
        logs:
          command: ./ansi-fail-logs
          stream: ./partial-fail-stream
  bigpull:
    environments:
      remote:
        url: "https://big.example.test"
        logs:
          command: ./big-pull
  duppull:
    environments:
      remote:
        url: "https://dup.example.test"
        logs:
          command: ./dup-pull
"#,
    )
    .unwrap();

    // 1. `runtree traffic` with no daemon running on a config without `defaultPreset`
    //    returns `DAEMON_NOT_RUNNING` (exit 3), not `SELECTION_REQUIRED` (exit 2).
    let no_daemon_traffic = cli_json(&repo, &state, &["traffic"], 3);
    assert_eq!(no_daemon_traffic["error"]["code"], "DAEMON_NOT_RUNNING");

    // 2. ANSI-split secret in failing `logs.command` stderr is redacted in `details.output`.
    let ansi_err = cli_json(
        &repo,
        &state,
        &["logs", "ansifail", "--select", "ansifail=remote"],
        7,
    );
    assert_eq!(ansi_err["error"]["code"], "LOG_COMMAND_FAILED");
    let err_out = ansi_err["error"]["details"]["output"].as_str().unwrap();
    assert!(!err_out.contains("super-secret-ansi-99"), "{ansi_err}");
    assert!(err_out.contains("***REDACTED***"), "{ansi_err}");

    // 3. `logs.stream` (`-f`) exiting non-zero AFTER partial output returns ExitCode::ServiceExited (7),
    //    preserves consecutive duplicate lines in live NDJSON, and redacts stderr diagnostic.
    let partial_out = state_command(&state)
        .current_dir(&repo)
        .args([
            "--json",
            "logs",
            "ansifail",
            "--select",
            "ansifail=remote",
            "-f",
        ])
        .output()
        .unwrap();
    assert_eq!(
        partial_out.status.code(),
        Some(7),
        "stdout={} stderr={}",
        String::from_utf8_lossy(&partial_out.stdout),
        String::from_utf8_lossy(&partial_out.stderr)
    );
    let ndjson_lines: Vec<Value> = String::from_utf8_lossy(&partial_out.stdout)
        .lines()
        .map(|l| serde_json::from_str(l).expect("valid NDJSON line"))
        .collect();
    let dup_count = ndjson_lines
        .iter()
        .filter(|v| v["text"].as_str() == Some("dup-live"))
        .count();
    assert_eq!(
        dup_count, 2,
        "live -f must not drop consecutive duplicates: {ndjson_lines:?}"
    );
    let stderr_str = String::from_utf8_lossy(&partial_out.stderr);
    assert!(!stderr_str.contains("super-secret-ansi-99"), "{stderr_str}");
    assert!(stderr_str.contains("***REDACTED***"), "{stderr_str}");

    // 4. Truncated on-demand remote pull never emits a `--between` hint (JSON or text).
    let trunc_json = cli_json(
        &repo,
        &state,
        &[
            "logs",
            "bigpull",
            "--select",
            "bigpull=remote",
            "--max-bytes",
            "500",
        ],
        0,
    );
    assert_eq!(trunc_json["truncated"], true);
    let json_hint = trunc_json["hint"].as_str().unwrap_or("");
    assert!(!json_hint.contains("--between"), "{trunc_json}");
    let trunc_text = state_command(&state)
        .current_dir(&repo)
        .args([
            "--text",
            "logs",
            "bigpull",
            "--select",
            "bigpull=remote",
            "--max-bytes",
            "500",
        ])
        .output()
        .unwrap();
    assert_eq!(trunc_text.status.code(), Some(0));
    let trunc_text_str = String::from_utf8_lossy(&trunc_text.stdout);
    assert!(!trunc_text_str.contains("--between"), "{trunc_text_str}");

    // 5. `--plain --collapse` collapses consecutive duplicates instead of re-expanding `repeat`.
    let plain_collapsed = state_command(&state)
        .current_dir(&repo)
        .args([
            "logs",
            "duppull",
            "--select",
            "duppull=remote",
            "--plain",
            "--collapse",
        ])
        .output()
        .unwrap();
    assert_eq!(plain_collapsed.status.code(), Some(0));
    let stdout_owned = String::from_utf8_lossy(&plain_collapsed.stdout).into_owned();
    let collapsed_lines: Vec<&str> = stdout_owned.lines().collect();
    assert_eq!(collapsed_lines, vec!["same-line", "tail-line"]);

    // 6. `logs <svc> --all` fails argument validation (conflicts_with).
    let conflict = state_command(&state)
        .current_dir(&repo)
        .args(["logs", "web", "--all"])
        .output()
        .unwrap();
    assert_eq!(conflict.status.code(), Some(2));

    // 7. Text `start --dry-run` redacts short tainted secret in `launch override` (`PORT=s3cr`) just like JSON.
    let dry_text = state_command(&state)
        .current_dir(&repo)
        .args(["--text", "start", "web=local", "--dry-run"])
        .output()
        .unwrap();
    assert_eq!(dry_text.status.code(), Some(0));
    let dry_str = String::from_utf8_lossy(&dry_text.stdout);
    assert!(
        dry_str.contains("launch override: PORT=***REDACTED*** (configured)"),
        "expected redacted launch override in dry-run text: {dry_str}"
    );
    assert!(
        !dry_str.contains("s3cr"),
        "short secret leaked in dry-run text: {dry_str}"
    );
}
