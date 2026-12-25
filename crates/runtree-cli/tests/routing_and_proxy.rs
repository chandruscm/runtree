mod common;

use common::*;
use serde_json::Value;
use std::fs;
use std::net::TcpListener;
use std::process::Command;
use tempfile::TempDir;

#[test]
fn endpoint_queries_encoded_links_and_env_file_errors_protect_classified_values() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let state = root.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let config = r#"
version: 1
project: privacy
services:
  material:
    environments:
      dev:
        url: "https://example.test/api"
        secrets: [PRIVATE_KEY]
        env: {PRIVATE_KEY: "hidden+key"}
        exports: {alias: "{{ env.PRIVATE_KEY }}"}
  app:
    environments:
      dev:
        command: sleep 30
        links:
          inspect:
            url: https://example.test
            query: {display: "{{ services.material.exports.alias }}"}
presets: {dev: {app: dev, material: dev}}
defaultPreset: dev
"#;
    let check_hidden = |args: &[&str], code, expect_marker: bool| {
        let payload = cli_json(root, &state, args, code);
        assert!(
            !payload.to_string().contains("hidden"),
            "{args:?} {payload}"
        );
        if expect_marker {
            assert!(
                payload.to_string().contains("***REDACTED***"),
                "{args:?} {payload}"
            );
        }
    };
    fs::write(root.join("runtree.yaml"), config).unwrap();
    check_hidden(&["start", "--dry-run"], 0, true);
    check_hidden(&["start", "--dry-run", "--compact"], 0, false);
    check_hidden(&["start"], 0, true);
    check_hidden(&["status"], 0, true);
    check_hidden(&["url", "inspect"], 0, true);
    check_hidden(&["open", "--list"], 0, true);
    let required = config.replace(
        "        links:",
        r#"        envFiles: [{path: ".env.{{ services.material.exports.alias }}", required: true}]
        links:"#,
    );
    fs::write(root.join("runtree.yaml"), required).unwrap();
    check_hidden(&["start", "--dry-run"], 2, true);
    check_hidden(&["restart", "app"], 2, true);
}

#[test]
fn shared_proxy_route_is_stable_across_consumers_and_rejects_rebinding() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    let state = repo.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    install_loopback_server(repo);
    let config = r#"
version: 1
project: shared
routing: {port: PROXY_PORT}
services:
  server:
    environments:
      dev:
        scope: repository
        command: "python3 loopback.py {{ port }}"
        route: {subdomain: api}
        ready: {http: "{{ internalUrl }}", timeout: 5s}
        env: {LABEL: stable}
  app:
    environments:
      dev:
        command: sleep 40
        env: {API: "{{ services.server.origin }}"}
presets: {full: {app: dev, server: dev}}
defaultPreset: full
"#
    .replace("PROXY_PORT", &free_port().to_string());
    let path = repo.join("runtree.yaml");
    fs::write(&path, &config).unwrap();
    let run = |args: &[&str], exit| cli_json(repo, &state, args, exit);
    let single = run(&["start", "server=dev", "--compact"], 0);
    let full = run(&["start", "--compact"], 0);
    assert!(
        single["services"]["server"]["url"]
            .as_str()
            .unwrap()
            .starts_with("http://dev.api.shared.localhost:")
    );
    assert_eq!(
        single["services"]["server"]["pid"],
        full["services"]["server"]["pid"]
    );
    assert_eq!(
        single["services"]["server"]["url"],
        full["services"]["server"]["url"]
    );
    fs::write(&path, config.replace("LABEL: stable", "LABEL: changed")).unwrap();
    let id = single["id"].as_str().unwrap();
    assert_eq!(
        run(&["restart", "server", "--id", id], 5)["error"]["code"],
        "SERVICE_CONFIG_CHANGED"
    );
    assert_eq!(
        run(&["status", "--id", id, "--compact"], 0)["deployments"][0]["services"]["server"]["pid"],
        full["services"]["server"]["pid"]
    );
    run(&["stop", "--all"], 0);
}

#[test]
fn stop_all_releases_shared_op_lock_between_runs_sharing_repo_service() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    let state = repo.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: stopallshared
services:
  shared:
    environments:
      dev:
        scope: repository
        command: sleep 40
  web:
    environments:
      dev:
        command: sleep 40
        requires: [shared]
  worker:
    environments:
      dev:
        command: sleep 40
        requires: [shared]
"#,
    )
    .unwrap();
    let run = |args: &[&str]| cli_json(repo, &state, args, 0);
    for _ in 0..2 {
        run(&["start", "shared=dev", "--compact"]);
        run(&["start", "shared=dev", "web=dev", "--compact"]);
        run(&["start", "shared=dev", "worker=dev", "--compact"]);
        run(&["start", "shared=dev", "web=dev", "worker=dev", "--compact"]);
        let stopped = run(&["stop", "--all", "--compact"]);
        assert_eq!(stopped["stopped"].as_array().unwrap().len(), 4);
        let active = run(&["status", "--active", "--compact"]);
        assert!(active["deployments"].as_array().unwrap().is_empty());
    }
}

#[test]
fn live_route_overrides_match_runner_env_exec_and_shell() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = TempDir::new().unwrap();
    let state = tmp.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let repo = tmp.path();
    run_git(repo, &["init", "-b", "main"]);
    fs::write(
        repo.join(".env"),
        "PORT=3100\nHOST=keep-me\nAPI_SECRET=hidden-value\n",
    )
    .unwrap();
    let fixed = free_port();
    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"
version: 1
project: routeenv
routing: {{ mode: direct, host: example.test }}
services:
  app:
    environments:
      local:
        envFiles: [.env]
        secrets: [API_SECRET]
        command: 'echo "$PORT:$HOST" > observed && sleep 60'
        route: true
        ready: {{ command: "test -s observed", timeout: 5s }}
  custom:
    environments:
      local:
        envFiles: [.env]
        command: 'echo "$WEB_PORT:$WEB_HOST" > custom && sleep 60'
        route: {{ portVar: WEB_PORT, hostVar: WEB_HOST, appPort: {fixed} }}
        ready: {{ command: "test -s custom", timeout: 5s }}
presets:
  local:
    app: local
    custom: local
defaultPreset: local
"#
        ),
    )
    .unwrap();
    let run = |args: &[&str]| cli_json(repo, &state, args, 0);
    assert_eq!(run(&["env", "app"])["variables"]["PORT"], "3100");
    let dry = run(&["start", "--dry-run"]);
    assert_eq!(
        dry["services"]["app"]["route"]["url"],
        "http://example.test:<app-port>"
    );
    assert_eq!(
        dry["services"]["custom"]["route"]["url"],
        format!("http://example.test:{fixed}")
    );
    assert_eq!(
        cli_json(repo, &state, &["url", "app"], 3)["error"]["code"],
        "SERVICE_NOT_RUNNING"
    );
    let started = run(&["start"]);
    let port = started["services"]["app"]["port"]
        .as_u64()
        .unwrap()
        .to_string();
    assert_eq!(
        run(&["start", "--dry-run"])["services"]["app"]["route"]["url"],
        format!("http://example.test:{port}")
    );
    assert_eq!(
        fs::read_to_string(repo.join("observed")).unwrap().trim(),
        format!("{port}:keep-me")
    );
    let app = run(&["env", "app"]);
    assert_eq!(app["variables"]["PORT"], port);
    assert_eq!(app["variables"]["HOST"], "keep-me");
    assert!(!app.to_string().contains("hidden-value"));
    let configured = run(&["env", "app", "--configured"]);
    assert_eq!(configured["variables"]["PORT"], "3100");
    assert_eq!(configured["variables"]["RUNTREE_PORT_APP"], port);
    let custom = run(&["env", "custom"]);
    assert_eq!(custom["variables"]["WEB_PORT"], fixed.to_string());
    assert_eq!(custom["variables"]["WEB_HOST"], "example.test");
    assert_eq!(custom["variables"]["PORT"], "3100");
    assert_eq!(
        fs::read_to_string(repo.join("custom")).unwrap().trim(),
        format!("{fixed}:example.test")
    );
    assert_eq!(
        run(&["exec", "-s", "app", "--", "printenv", "PORT"])["stdout"],
        port
    );
    assert_eq!(
        run(&[
            "exec",
            "-s",
            "app",
            "--configured",
            "--",
            "printenv",
            "PORT"
        ])["stdout"],
        "3100"
    );
    assert_eq!(
        run(&[
            "exec",
            "-s",
            "app",
            "--set",
            "PORT=9200",
            "--",
            "printenv",
            "PORT"
        ])["stdout"],
        "9200"
    );
    let shell = repo.join("show-port");
    fs::write(&shell, "#!/bin/sh\nprintf '%s' \"$PORT\"\n").unwrap();
    fs::set_permissions(&shell, fs::Permissions::from_mode(0o700)).unwrap();
    for (flags, expected) in [(&[][..], port.as_str()), (&["--configured"][..], "3100")] {
        let out = runtree_cmd(&state)
            .env("SHELL", &shell)
            .arg("--state-dir")
            .arg(&state)
            .args(["shell", "app"])
            .args(flags)
            .current_dir(repo)
            .output()
            .unwrap();
        assert_eq!(out.stdout, expected.as_bytes());
    }
}

#[test]
fn end_to_end_parallel_worktrees_reverse_proxy_shared_refcount_and_fail_fast() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    run_git(&repo, &["init", "-b", "main"]);
    run_git(&repo, &["config", "user.email", "dev@example.com"]);
    run_git(&repo, &["config", "user.name", "Dev"]);

    let proxy_port = free_port();
    let shared_port = free_port();
    let wrong_port = free_port();

    // Tiny Python 3 HTTP server returning worktree slug + env var so we can test built-in reverse proxy routing!
    fs::write(
        repo.join("srv.py"),
        r#"
import http.server, os, socketserver, sys
port = int(sys.argv[1] if len(sys.argv) > 1 else os.environ.get("PORT", "8000"))
slug = os.environ.get("RUNTREE_WORKTREE_SLUG", "unknown")
class H(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def do_GET(self):
        body = f"slug={slug}".encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/plain")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def log_message(self, *args): pass
socketserver.TCPServer.allow_reuse_address = True
with socketserver.TCPServer(("127.0.0.1", port), H) as httpd:
    print(f"READY_ON_{port}", flush=True)
    httpd.serve_forever()
"#,
    )
    .unwrap();

    fs::write(
        repo.join("crash.sh"),
        "#!/bin/sh\necho 'CRASH_BOOT_SECRET=supersecret999'\nexit 42\n",
    )
    .unwrap();

    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"
version: 1
project: e2eapp
routing:
  enabled: true
  https: false
  tld: localhost
  port: {proxy_port}
services:
  db:
    environments:
      local:
        command: "python3 srv.py {shared_port}"
        scope: repository
        ready:
          tcp: "127.0.0.1:{shared_port}"
          timeout: 15s
        reuseExternal:
          port: {shared_port}
          matchCwd: false
  web:
    environments:
      local:
        command: "python3 srv.py"
        dependsOn: [db]
        beforeStart: [prep]
        route: true
        ready:
          http: "{{{{ url }}}}/"
          timeout: 15s
  crasher:
    environments:
      broken:
        secrets: [CRASH_BOOT_SECRET]
        env:
          CRASH_BOOT_SECRET: "supersecret999"
        command: "sh crash.sh"
        ready:
          tcp: "127.0.0.1:65432"
          timeout: 30s
  cmdready:
    environments:
      cmdprobe:
        command: "sh -c 'sleep 0.3 && touch .cmd_ready_ok && sleep 30'"
        ready:
          command: "test -f .cmd_ready_ok"
          timeout: 10s
          interval: 150ms
  wrongport:
    environments:
      badport:
        command: "python3 srv.py {wrong_port}"
        route:
          subdomain: wp
        ready:
          http: "{{{{ url }}}}/"
          timeout: 2s
          interval: 200ms
tasks:
  prep:
    command: "echo PREP_DONE > .prep_ran"
presets:
  local:
    db: local
    web: local
  broken:
    crasher: broken
  cmdprobe:
    cmdready: cmdprobe
  badport:
    wrongport: badport
defaultPreset: local
"#
        ),
    )
    .unwrap();

    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "initial"]);

    // Create second worktree `feat-a`
    let wt_feat = tmp.path().join("feat-a");
    run_git(
        &repo,
        &["worktree", "add", "-b", "feat-a", wt_feat.to_str().unwrap()],
    );

    let sock = tmp.path().join("daemon.sock");
    let _daemon_guard = DaemonGuard::for_socket(&sock);

    // 1. Start the same selection as the local preset, in reverse order.
    let s1 = runtree_cmd(&tmp.path().join("test-home"))
        .args(["start", "web=local", "db=local", "-w", "main", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output()
        .unwrap();
    assert!(
        s1.status.success(),
        "start main failed: stdout={} stderr={}",
        String::from_utf8_lossy(&s1.stdout),
        String::from_utf8_lossy(&s1.stderr)
    );
    assert!(
        repo.join(".prep_ran").exists(),
        "beforeStart task should have executed"
    );

    // 1b. Restart only `web` using uniform positional service syntax (`runtree restart web -w main`)
    let rs_web = runtree_cmd(&tmp.path().join("test-home"))
        .args(["restart", "web", "-w", "main", "-p", "local", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output()
        .unwrap();
    assert!(
        rs_web.status.success(),
        "restart web failed: {}",
        String::from_utf8_lossy(&rs_web.stdout)
    );
    let rs_json: Value = serde_json::from_slice(&rs_web.stdout).unwrap();
    assert_eq!(rs_json["services"].as_object().unwrap().len(), 1);
    assert!(rs_json["services"]["web"].is_object());

    // 2. Start `feat-a` in `local` simultaneously (reuses shared `db`!)
    let s2 = runtree_cmd(&tmp.path().join("test-home"))
        .args(["start", "-w", "feat-a", "-p", "local", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output()
        .unwrap();
    assert!(
        s2.status.success(),
        "start feat-a failed: stdout={} stderr={}",
        String::from_utf8_lossy(&s2.stdout),
        String::from_utf8_lossy(&s2.stderr)
    );
    let s2_json: Value = serde_json::from_slice(&s2.stdout).unwrap();
    let db_action = &s2_json["services"]["db"];
    assert_eq!(db_action["action"], "reused");

    // 3. Verify `status --routes --json` and `daemon routes --json` list BOTH worktree hostnames!
    let status_routes_out = runtree_cmd(&tmp.path().join("test-home"))
        .args(["status", "--routes", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output()
        .unwrap();
    assert!(status_routes_out.status.success());
    let status_routes_txt = String::from_utf8_lossy(&status_routes_out.stdout);
    assert!(status_routes_txt.contains("e2eapp.localhost"));
    assert!(status_routes_txt.contains("feat-a.e2eapp.localhost"));

    let routes_out = runtree_cmd(&tmp.path().join("test-home"))
        .args(["daemon", "routes", "--json"])
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output()
        .unwrap();
    assert!(routes_out.status.success());
    let routes_txt = String::from_utf8_lossy(&routes_out.stdout);
    assert!(routes_txt.contains("e2eapp.localhost"));
    assert!(routes_txt.contains("feat-a.e2eapp.localhost"));

    // Send actual HTTP requests over TCP to the built-in proxy verifying Host-header routing to each worktree!
    use std::io::{Read as _, Write as _};
    use std::net::TcpStream;
    for (host, expected_body) in [
        (
            format!("{}.e2eapp.localhost", rs_json["id"].as_str().unwrap()),
            "slug=main",
        ),
        (
            format!(
                "{}.feat-a.e2eapp.localhost",
                s2_json["id"].as_str().unwrap()
            ),
            "slug=feat-a",
        ),
    ] {
        let mut s = TcpStream::connect(format!("127.0.0.1:{proxy_port}")).unwrap();
        let req =
            format!("GET / HTTP/1.1\r\nHost: {host}:{proxy_port}\r\nConnection: close\r\n\r\n");
        s.write_all(req.as_bytes()).unwrap();
        let mut resp = String::new();
        s.read_to_string(&mut resp).unwrap();
        assert!(resp.contains(expected_body), "host={host} resp={resp}");
    }

    // Verify logs command works cleanly with global `-w`
    let logs_out = runtree_cmd(&tmp.path().join("test-home"))
        .args(["logs", "web", "-w", "main", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output()
        .unwrap();
    assert!(logs_out.status.success());
    assert!(String::from_utf8_lossy(&logs_out.stdout).contains("READY_ON_"));

    // 4. Test fail-fast SERVICE_EXITED (exit code 7, < 5s instead of 30s timeout, secrets scrubbed!)
    let crash_start = std::time::Instant::now();
    let crash_out = runtree_cmd(&tmp.path().join("test-home"))
        .args(["start", "-w", "main", "-p", "broken", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output()
        .unwrap();
    assert_eq!(
        crash_out.status.code(),
        Some(7),
        "expected exit 7, got {:?}: {}",
        crash_out.status.code(),
        String::from_utf8_lossy(&crash_out.stdout)
    );
    assert!(
        crash_start.elapsed().as_secs() < 6,
        "fail-fast took too long: {:?}",
        crash_start.elapsed()
    );
    let crash_txt = String::from_utf8_lossy(&crash_out.stdout);
    assert!(crash_txt.contains("SERVICE_EXITED"));
    assert!(crash_txt.contains("***REDACTED***"));
    assert!(!crash_txt.contains("supersecret999"));

    // 4b. Test `ready: { command: "test -f .cmd_ready_ok" }` exec probe
    let cmd_ready_out = runtree_cmd(&tmp.path().join("test-home"))
        .args(["start", "-w", "main", "-p", "cmdprobe", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output()
        .unwrap();
    assert!(
        cmd_ready_out.status.success(),
        "cmdprobe failed: {}",
        String::from_utf8_lossy(&cmd_ready_out.stdout)
    );
    let _ = runtree_cmd(&tmp.path().join("test-home"))
        .args(["stop", "-w", "main", "-p", "cmdprobe", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output();

    // 4c. Test wrong-port timeout diagnostic (`exit 6` + `details.listeningPorts` + hint naming wrong_port!)
    let wp_out = runtree_cmd(&tmp.path().join("test-home"))
        .args(["start", "-w", "main", "-p", "badport", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output()
        .unwrap();
    assert_eq!(wp_out.status.code(), Some(6));
    let wp_json: Value = serde_json::from_slice(&wp_out.stdout).unwrap();
    assert_eq!(wp_json["error"]["code"], "SERVICE_READY_TIMEOUT");
    assert!(
        wp_json["error"]["hint"]
            .as_str()
            .unwrap()
            .contains(&format!("localhost:{wrong_port}")),
        "expected wrong-port hint naming {wrong_port}, got: {}",
        wp_json
    );
    assert!(
        wp_json["error"]["details"]["listeningPorts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v.as_u64() == Some(wrong_port as u64))
    );
    let _ = runtree_cmd(&tmp.path().join("test-home"))
        .args(["stop", "-w", "main", "-p", "badport", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output();

    // 5. Stop feat-a -> shared `db` must be kept-shared while main still uses it!
    let stop_feat = runtree_cmd(&tmp.path().join("test-home"))
        .args(["stop", "-w", "feat-a", "-p", "local", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output()
        .unwrap();
    assert!(stop_feat.status.success());
    let stop_feat_json: Value = serde_json::from_slice(&stop_feat.stdout).unwrap();
    let db_stop_action = &stop_feat_json["services"]["db"];
    assert_eq!(db_stop_action["action"], "kept-shared");

    // 6. Stop main -> shared `db` now cleanly stops!
    let stop_main = runtree_cmd(&tmp.path().join("test-home"))
        .args(["stop", "-w", "main", "-p", "local", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output()
        .unwrap();
    assert!(stop_main.status.success());

    // 7. Shut down isolated test daemon cleanly
    let daemon_stop = runtree_cmd(&tmp.path().join("test-home"))
        .args(["daemon", "stop", "--json"])
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output()
        .unwrap();
    assert!(daemon_stop.status.success());
}

#[test]
fn end_to_end_zero_change_path_routing_and_loopback_internal_urls() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    run_git(&repo, &["init", "-b", "main"]);
    run_git(&repo, &["config", "user.email", "dev@example.com"]);
    run_git(&repo, &["config", "user.name", "Dev"]);

    let proxy_port = free_port();

    // Minimal server echoing its own role, requested path, and resolved loopback template vars
    fs::write(
        repo.join("srv.py"),
        r#"
import http.server, os, socketserver, sys
port = int(os.environ.get("PORT", "8000"))
role = sys.argv[1]
api_internal = os.environ.get("API_INTERNAL", "")
api_port = os.environ.get("API_PORT", "")
class H(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def do_GET(self):
        body = f"role={role}|path={self.path}|api_internal={api_internal}|api_port={api_port}|self_port={port}".encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/plain")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def log_message(self, *args): pass
socketserver.TCPServer.allow_reuse_address = True
with socketserver.TCPServer(("127.0.0.1", port), H) as httpd:
    print(f"READY_{role}_{port}", flush=True)
    httpd.serve_forever()
"#,
    )
    .unwrap();

    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"
version: 1
project: zeroapp
routing:
  enabled: true
  https: false
  tld: localhost
  port: {proxy_port}
services:
  backend:
    environments:
      local:
        command: "python3 srv.py backend"
        route:
          paths: ["/api", "/socket.io"]
        ready:
          http: "{{{{ url }}}}/api/health"
          timeout: 15s
  frontend:
    environments:
      local:
        command: "python3 srv.py frontend"
        dependsOn: [backend]
        route: true
        env:
          API_INTERNAL: "{{{{ services.backend.internalUrl }}}}"
          API_PORT: "{{{{ services.backend.port }}}}"
        ready:
          http: "{{{{ url }}}}/"
          timeout: 15s
presets:
  local:
    backend: local
    frontend: local
defaultPreset: local
"#
        ),
    )
    .unwrap();

    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "init"]);

    let sock = tmp.path().join("daemon.sock");
    let _daemon_guard = DaemonGuard::for_socket(&sock);

    let start_out = runtree_cmd(&tmp.path().join("test-home"))
        .args(["start", "-w", "main", "-p", "local", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output()
        .unwrap();
    assert!(
        start_out.status.success(),
        "start failed: stdout={} stderr={}",
        String::from_utf8_lossy(&start_out.stdout),
        String::from_utf8_lossy(&start_out.stderr)
    );
    let start_json: Value = serde_json::from_slice(&start_out.stdout).unwrap();
    let backend_port = start_json["services"]["backend"]["port"].as_u64().unwrap();

    let id = start_json["id"].as_str().unwrap();
    use std::io::{Read as _, Write as _};
    use std::net::TcpStream;
    let fetch = |path: &str| -> String {
        let mut s = TcpStream::connect(format!("127.0.0.1:{proxy_port}")).unwrap();
        let req = format!(
            "GET {path} HTTP/1.1\r\nHost: {id}.zeroapp.localhost:{proxy_port}\r\nConnection: close\r\n\r\n"
        );
        s.write_all(req.as_bytes()).unwrap();
        let mut resp = String::new();
        s.read_to_string(&mut resp).unwrap();
        resp
    };

    let fe_resp = fetch("/");
    assert!(fe_resp.contains("role=frontend"), "fe_resp={fe_resp}");
    assert!(
        fe_resp.contains(&format!("api_internal=http://127.0.0.1:{backend_port}")),
        "frontend should receive backend's concrete internalUrl! fe_resp={fe_resp}"
    );
    assert!(
        fe_resp.contains(&format!("api_port={backend_port}")),
        "frontend should receive backend's concrete port! fe_resp={fe_resp}"
    );

    let be_resp = fetch("/api/health");
    assert!(be_resp.contains("role=backend"), "be_resp={be_resp}");
    assert!(be_resp.contains("path=/api/health"), "be_resp={be_resp}");

    let sio_resp = fetch("/socket.io/?EIO=4");
    assert!(sio_resp.contains("role=backend"), "sio_resp={sio_resp}");

    // Segment boundary check: `/api-docs` must fall through to frontend!
    let boundary_resp = fetch("/api-docs");
    assert!(
        boundary_resp.contains("role=frontend"),
        "boundary_resp={boundary_resp}"
    );

    // Verify `status --routes --json` exposes both path routes and catch-all route
    let status_out = runtree_cmd(&tmp.path().join("test-home"))
        .args(["status", "--routes", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output()
        .unwrap();
    assert!(status_out.status.success());
    let status_json: Value = serde_json::from_slice(&status_out.stdout).unwrap();
    let routes = status_json["routes"].as_array().unwrap();
    assert_eq!(
        routes.len(),
        3,
        "expected /, /api, /socket.io routes: {routes:?}"
    );
    assert!(
        routes
            .iter()
            .any(|r| r["pathPrefix"] == "/api" && r["serviceId"] == "backend")
    );
    assert!(
        routes
            .iter()
            .any(|r| r["pathPrefix"] == "/socket.io" && r["serviceId"] == "backend")
    );
    assert!(
        routes
            .iter()
            .any(|r| r["pathPrefix"].is_null() && r["serviceId"] == "frontend")
    );

    // Verify `runtree env frontend --json` surfaces live loopback ports & URLs
    let env_out = runtree_cmd(&tmp.path().join("test-home"))
        .args(["env", "frontend", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output()
        .unwrap();
    assert!(env_out.status.success());
    let env_json: Value = serde_json::from_slice(&env_out.stdout).unwrap();
    assert_eq!(
        env_json["variables"]["RUNTREE_INTERNAL_URL_BACKEND"],
        format!("http://127.0.0.1:{backend_port}")
    );
    assert_eq!(
        env_json["variables"]["RUNTREE_PORT_BACKEND"],
        backend_port.to_string()
    );

    // Clean stop + daemon shutdown
    let stop_out = runtree_cmd(&tmp.path().join("test-home"))
        .args(["stop", "-w", "main", "-p", "local", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output()
        .unwrap();
    assert!(stop_out.status.success());

    let daemon_stop = runtree_cmd(&tmp.path().join("test-home"))
        .args(["daemon", "stop", "--json"])
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output()
        .unwrap();
    assert!(daemon_stop.status.success());
}

#[test]
fn end_to_end_non_git_explicit_public_routing() {
    let tmp = TempDir::new().unwrap();
    let workspace = tmp.path().join("sandbox-app");
    fs::create_dir_all(&workspace).unwrap();

    let proxy_port = free_port();
    let sock = tmp.path().join("daemon.sock");
    let _daemon_guard = DaemonGuard::for_socket(&sock);

    fs::write(
        workspace.join("srv.py"),
        r#"
import http.server, os, socketserver, sys
port = int(os.environ.get("PORT", "8000"))
role = sys.argv[1]
pub_url = os.environ.get("PUBLIC_APP_URL", "")
class H(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def do_GET(self):
        host = self.headers.get("Host", "")
        xfh = self.headers.get("X-Forwarded-Host", "")
        xfp = self.headers.get("X-Forwarded-Proto", "")
        body = f"role={role}|path={self.path}|host={host}|xfh={xfh}|xfp={xfp}|pub={pub_url}".encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/plain")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def log_message(self, *args): pass
socketserver.TCPServer.allow_reuse_address = True
with socketserver.TCPServer(("127.0.0.1", port), H) as httpd:
    print(f"READY_{role}_{port}", flush=True)
    httpd.serve_forever()
"#,
    )
    .unwrap();

    fs::write(
        workspace.join("runtree.yaml"),
        format!(
            r#"
version: 1
project: cloudbox
routing:
  enabled: true
  https: false
  tld: localhost
  port: {proxy_port}
services:
  api:
    environments:
      local:
        command: "python3 srv.py api"
        route:
          paths: ["/api"]
        ready:
          http: "{{{{ url }}}}/api/health"
          timeout: 15s
  web:
    environments:
      local:
        command: "python3 srv.py web"
        dependsOn: [api]
        route: true
        env:
          PUBLIC_APP_URL: "{{{{ url }}}}"
        ready:
          http: "{{{{ url }}}}/"
          timeout: 15s
presets:
  local:
    api: local
    web: local
defaultPreset: local
"#
        ),
    )
    .unwrap();

    // 1. `runtree wt list` cleanly rejects non-git workspace with NOT_A_GIT_REPO
    let wt_out = runtree_cmd(&tmp.path().join("test-home"))
        .args(["wt", "list", "--json"])
        .current_dir(&workspace)
        .output()
        .unwrap();
    assert_eq!(wt_out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&wt_out.stdout).contains("NOT_A_GIT_REPO"));

    // Explicit overrides also work outside Git.
    let doc_out = runtree_cmd(&tmp.path().join("test-home"))
        .args(["doctor", "--json"])
        .current_dir(&workspace)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .env("RUNTREE_BIND", "0.0.0.0")
        .env(
            "RUNTREE_PUBLIC_URL",
            format!("https://preview-{proxy_port}.example.com"),
        )
        .env("SSH_TTY", "fixture")
        .output()
        .unwrap();
    assert!(
        doc_out.status.success(),
        "doctor failed: {}",
        String::from_utf8_lossy(&doc_out.stdout)
    );
    let doc_json: Value = serde_json::from_slice(&doc_out.stdout).unwrap();
    assert_eq!(doc_json["healthy"], true);
    assert_eq!(doc_json["isGitRepo"], false);
    assert!(doc_json["runtime"].get("provider").is_none());
    assert_eq!(doc_json["runtime"]["effectiveBind"], "0.0.0.0");
    assert_eq!(
        doc_json["runtime"]["publicUrl"],
        format!("https://preview-{proxy_port}.example.com")
    );

    //    `ready.http: "{{ url }}/api/health"` resolves to `https://preview-<port>.example.com/api/health`
    //    and MUST pass locally via container-safe local proxy rewrite without external DNS!
    let start_out = runtree_cmd(&tmp.path().join("test-home"))
        .args(["start", "--json"])
        .current_dir(&workspace)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .env("RUNTREE_BIND", "0.0.0.0")
        .env(
            "RUNTREE_PUBLIC_URL",
            format!("https://preview-{proxy_port}.example.com"),
        )
        .env("SSH_TTY", "fixture")
        .output()
        .unwrap();
    assert!(
        start_out.status.success(),
        "cloud start failed: stdout={} stderr={}",
        String::from_utf8_lossy(&start_out.stdout),
        String::from_utf8_lossy(&start_out.stderr)
    );

    // 4. External cloud Host header routes `/` -> web and `/api/health` -> api on the SAME port,
    //    rewriting upstream Host -> localhost:<target_port> (zero Vite allowedHosts errors)!
    use std::io::{Read as _, Write as _};
    use std::net::TcpStream;
    let ext_host = format!("preview-{proxy_port}.example.com");
    let fetch_ext = |path: &str| -> String {
        let mut s = TcpStream::connect(format!("127.0.0.1:{proxy_port}")).unwrap();
        let req = format!(
            "GET {path} HTTP/1.1\r\nHost: {ext_host}\r\nX-Forwarded-Proto: https\r\nConnection: close\r\n\r\n"
        );
        s.write_all(req.as_bytes()).unwrap();
        let mut resp = String::new();
        s.read_to_string(&mut resp).unwrap();
        resp
    };

    let web_resp = fetch_ext("/");
    assert!(web_resp.contains("role=web"), "web_resp={web_resp}");
    assert!(
        web_resp.contains("host=localhost:"),
        "upstream Host must be rewritten: {web_resp}"
    );
    assert!(
        web_resp.contains(&format!("xfh={ext_host}")),
        "web_resp={web_resp}"
    );
    assert!(web_resp.contains("xfp=https"), "web_resp={web_resp}");
    assert!(
        web_resp.contains(&format!("pub=https://{ext_host}")),
        "web env PUBLIC_APP_URL should receive cloud preview URL: {web_resp}"
    );

    let api_resp = fetch_ext("/api/health");
    assert!(api_resp.contains("role=api"), "api_resp={api_resp}");
    assert!(api_resp.contains("host=localhost:"), "api_resp={api_resp}");

    // No browser launch over SSH.
    let open_out = runtree_cmd(&tmp.path().join("test-home"))
        .args(["open", "web", "--json"])
        .current_dir(&workspace)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .env("RUNTREE_BIND", "0.0.0.0")
        .env(
            "RUNTREE_PUBLIC_URL",
            format!("https://preview-{proxy_port}.example.com"),
        )
        .env("SSH_TTY", "fixture")
        .output()
        .unwrap();
    assert!(open_out.status.success());
    let open_json: Value = serde_json::from_slice(&open_out.stdout).unwrap();
    assert_eq!(open_json["headless"], true);
    assert_eq!(open_json["opened"]["url"], format!("https://{ext_host}"));

    // 6. Clean stop & daemon shutdown
    let stop_out = runtree_cmd(&tmp.path().join("test-home"))
        .args(["stop", "--json"])
        .current_dir(&workspace)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .env("RUNTREE_BIND", "0.0.0.0")
        .env(
            "RUNTREE_PUBLIC_URL",
            format!("https://preview-{proxy_port}.example.com"),
        )
        .env("SSH_TTY", "fixture")
        .output()
        .unwrap();
    assert!(stop_out.status.success());

    let daemon_stop = runtree_cmd(&tmp.path().join("test-home"))
        .args(["daemon", "stop", "--json"])
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output()
        .unwrap();
    assert!(daemon_stop.status.success());
}

#[test]
fn end_to_end_legacy_https_monorepo_zero_source_change() {
    use std::net::TcpStream;

    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("condens-fixture");
    let wt_b = tmp.path().join("condens-wt-b");
    let state_dir = tmp.path().join("state");
    let runtree_home = tmp.path().join("home_runtree");
    let _daemon_guard = DaemonGuard::for_state_dir(&state_dir);

    // 1. Build a legacy HTTPS monorepo (no root package.json; independent webapp/, functions/, backend/, shared_stuff_orig/)
    for rel in [
        "webapp",
        "functions",
        "backend",
        "shared_stuff_orig",
        "scripts",
        "local_certificates",
    ] {
        fs::create_dir_all(repo.join(rel)).unwrap();
    }
    run_git(&repo, &["init", "-b", "main"]);
    run_git(&repo, &["config", "user.email", "dev@example.com"]);
    run_git(&repo, &["config", "user.name", "Dev"]);

    // Self-signed TLS cert/key for `localhost` (simulates existing trusted local dev certs)
    let cert = rcgen::generate_simple_self_signed(vec!["localhost".to_string()]).unwrap();
    fs::write(
        repo.join("local_certificates/localhost.pem"),
        cert.cert.pem(),
    )
    .unwrap();
    fs::write(
        repo.join("local_certificates/localhost-key.pem"),
        cert.key_pair.serialize_pem(),
    )
    .unwrap();

    // Manifests (no root package.json!)
    fs::write(
        repo.join("webapp/package.json"),
        r#"{"name":"webapp","scripts":{"dev":"python3 server.py"}}"#,
    )
    .unwrap();
    fs::write(
        repo.join("functions/package.json"),
        r#"{"name":"functions","scripts":{"start":"python3 server.py"}}"#,
    )
    .unwrap();
    fs::write(
        repo.join("backend/package.json"),
        r#"{"name":"backend","scripts":{"start":"python3 server.py"}}"#,
    )
    .unwrap();
    fs::write(
        repo.join("shared_stuff_orig/package.json"),
        r#"{"name":"shared-lib","scripts":{"test":"echo ok"}}"#,
    )
    .unwrap();
    fs::write(repo.join("shared_stuff_orig/version.txt"), "synced-v1\n").unwrap();

    // Base `.env.base` containing JSON-encoded regional URLs to test `envJsonPatch`
    fs::write(
        repo.join("functions/.env.base"),
        "CONDENS_BACKEND_SERVER_URLS={\"eu\":\"https://backend-staging.condens.io\",\"us\":\"https://backend-staging-us.condens.io\"}\n",
    )
    .unwrap();
    fs::write(
        repo.join("scripts/sync_shared.sh"),
        "#!/bin/sh\nmkdir -p backend/shared_copy\ncp shared_stuff_orig/version.txt backend/shared_copy/version.txt\n",
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(
            repo.join("scripts/sync_shared.sh"),
            fs::Permissions::from_mode(0o755),
        )
        .unwrap();
    }

    // Backend HTTPS + WebSocket server (checks external tunnel TCP connectivity on /health, supports WSS upgrade on /ws)
    let tunnel_port = free_port();
    fs::write(
        repo.join("backend/server.py"),
        r#"import base64, hashlib, json, os, socket, ssl, threading
port = int(os.environ['PORT'])
tunnel_port = int(os.environ['TUNNEL_PORT'])
cert_file = os.environ['CERT_FILE']
key_file = os.environ['KEY_FILE']
wt_slug = os.environ.get('RUNTREE_WORKTREE_SLUG', 'unknown')

ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
ctx.load_cert_chain(certfile=cert_file, keyfile=key_file)

def handle(conn):
    try:
        data = conn.recv(4096).decode('utf-8', 'ignore')
        if not data:
            return
        lines = data.split('\r\n')
        req_line = lines[0]
        path = req_line.split(' ')[1] if len(req_line.split(' ')) > 1 else '/'
        headers = {}
        for l in lines[1:]:
            if ':' in l:
                k, v = l.split(':', 1)
                headers[k.strip().lower()] = v.strip()
        if headers.get('upgrade', '').lower() == 'websocket' and 'sec-websocket-key' in headers:
            key = headers['sec-websocket-key'] + '258EAFA5-E914-47DA-95CA-C5AB0DC85B11'
            accept = base64.b64encode(hashlib.sha1(key.encode()).digest()).decode()
            resp = (
                "HTTP/1.1 101 Switching Protocols\r\n"
                "Upgrade: websocket\r\n"
                "Connection: Upgrade\r\n"
                f"Sec-WebSocket-Accept: {accept}\r\n"
                f"X-Runtree-Worktree: {wt_slug}\r\n\r\n"
            )
            conn.sendall(resp.encode())
            return
        if path == '/health':
            # Verify shared external tunnel is reachable
            with socket.create_connection(('127.0.0.1', tunnel_port), timeout=1.0):
                pass
            synced = open('shared_copy/version.txt').read().strip()
            body = f"backend server is healthy slug={wt_slug} synced={synced}".encode()
            conn.sendall(b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: " + str(len(body)).encode() + b"\r\n\r\n" + body)
        else:
            body = json.dumps({"service": "backend", "slug": wt_slug, "port": port}).encode()
            conn.sendall(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: " + str(len(body)).encode() + b"\r\n\r\n" + body)
    except Exception as e:
        msg = str(e).encode()
        try:
            conn.sendall(b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: " + str(len(msg)).encode() + b"\r\n\r\n" + msg)
        except Exception:
            pass
    finally:
        try:
            conn.close()
        except Exception:
            pass

srv = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
srv.bind(('127.0.0.1', port))
srv.listen(32)
while True:
    raw, _ = srv.accept()
    try:
        tls_conn = ctx.wrap_socket(raw, server_side=True)
        threading.Thread(target=handle, args=(tls_conn,), daemon=True).start()
    except Exception:
        try:
            raw.close()
        except Exception:
            pass
"#,
    )
    .unwrap();

    // Functions HTTPS server returning injected origins + patched JSON map
    fs::write(
        repo.join("functions/server.py"),
        r#"import http.server, json, os, socketserver, ssl
port = int(os.environ['PORT'])
cert_file = os.environ['CERT_FILE']
key_file = os.environ['KEY_FILE']

class H(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def do_GET(self):
        if self.path == '/health':
            body = b"functions server is healthy"
            self.send_response(200)
            self.send_header('Content-Type', 'text/plain')
            self.send_header('Content-Length', str(len(body)))
            self.end_headers()
            self.wfile.write(body)
        else:
            payload = {
                "appUrl": os.environ.get("CONDENS_APP_URL"),
                "backendUrls": json.loads(os.environ.get("CONDENS_BACKEND_SERVER_URLS", "{}")),
                "functionsUrls": json.loads(os.environ.get("CONDENS_FUNCTIONS_SERVER_URLS", "{}")),
                "wsOrigin": os.environ.get("BACKEND_WS_ORIGIN"),
                "hasProxyCa": "NODE_EXTRA_CA_CERTS" in os.environ,
            }
            out = json.dumps(payload).encode()
            self.send_response(200)
            self.send_header('Content-Type', 'application/json')
            self.send_header('Content-Length', str(len(out)))
            self.end_headers()
            self.wfile.write(out)
    def log_message(self, *a): pass

socketserver.TCPServer.allow_reuse_address = True
httpd = socketserver.TCPServer(('127.0.0.1', port), H)
ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
ctx.load_cert_chain(certfile=cert_file, keyfile=key_file)
httpd.socket = ctx.wrap_socket(httpd.socket, server_side=True)
httpd.serve_forever()
"#,
    )
    .unwrap();

    // Webapp HTTPS server serving `/app` and `/src/main.app.js`
    fs::write(
        repo.join("webapp/server.py"),
        r#"import http.server, os, socketserver, ssl
port = int(os.environ['PORT'])
cert_file = os.environ['CERT_FILE']
key_file = os.environ['KEY_FILE']
slug = os.environ.get('RUNTREE_WORKTREE_SLUG', 'unknown')

class H(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def do_GET(self):
        if self.path == '/app':
            body = f"<html><script src='/src/main.app.js'></script><body>wt={slug} port={port}</body></html>".encode()
            ct = 'text/html'
        elif self.path == '/src/main.app.js':
            body = f"export const backend = {os.environ.get('VUE_APP_BACKEND_SERVER_URLS', '{}')};\n".encode()
            ct = 'application/javascript'
        else:
            body = b"ok"
            ct = 'text/plain'
        self.send_response(200)
        self.send_header('Content-Type', ct)
        self.send_header('Content-Length', str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def log_message(self, *a): pass

socketserver.TCPServer.allow_reuse_address = True
httpd = socketserver.TCPServer(('127.0.0.1', port), H)
ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
ctx.load_cert_chain(certfile=cert_file, keyfile=key_file)
httpd.socket = ctx.wrap_socket(httpd.socket, server_side=True)
httpd.serve_forever()
"#,
    )
    .unwrap();

    fs::write(repo.join(".gitignore"), "backend/shared_copy/\n").unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "initial legacy https monorepo"]);

    // Create second git worktree `wt-b` BEFORE adding runtree.yaml (and copy runtree.yaml to wt-b or commit? Keep runtree.yaml untracked in main to verify strict single-file `git status --short`!)
    // Actually commit runtree.yaml on main so wt-b shares the exact same tracked repo config while verifying ZERO other files changed!
    let cert_abs = repo.join("local_certificates/localhost.pem");
    let key_abs = repo.join("local_certificates/localhost-key.pem");
    let runtree_yaml = format!(
        r#"version: 1
project: condens
notes:
  - "Direct HTTPS monorepo with shared external DB tunnel."
routing:
  mode: direct
  https: true
  host: localhost
prerequisites:
  tls-cert:
    file: "local_certificates/localhost.pem"
    hint: "Install local TLS certificate"
  local-dns:
    host: "localhost"
    expectLoopback: true
  python-runtime:
    command: "python3 --version"
  tunnel-cli:
    command: "definitely-missing-tunnel-cli-xyz --version"
    skipIfReused: tunnel
    hint: "Start your SSH tunnel or install tunnel CLI"
tasks:
  sync:
    command: "./scripts/sync_shared.sh"
services:
  tunnel:
    environments:
      staging:
        scope: repository
        command: "python3 -c 'import time; time.sleep(60)'"
        reuseExternal:
          port: {tunnel_port}
          matchCwd: false
        ready:
          tcp: "127.0.0.1:{tunnel_port}"
        env:
          KEY_FILE: "{key_file}"
          CERT_FILE: "{cert_file}"
          TUNNEL_PORT: "{tunnel_port}"
  backend:
    environments:
      staging:
        dir: backend
        command: "python3 server.py"
        dependsOn: [tunnel]
        beforeStart: [sync]
        route:
          portVar: PORT
        ready:
          http: "{{{{ origin }}}}/health"
          bodyContains: "backend server is healthy"
          timeout: 15s
        env:
          KEY_FILE: "{key_file}"
          CERT_FILE: "{cert_file}"
          TUNNEL_PORT: "{tunnel_port}"
  functions:
    environments:
      staging:
        dir: functions
        command: "python3 server.py"
        dependsOn: [backend]
        envFiles: [.env.base]
        route:
          portVar: PORT
        env:
          KEY_FILE: "{key_file}"
          CERT_FILE: "{cert_file}"
          TUNNEL_PORT: "{tunnel_port}"
          CONDENS_APP_URL: "{{{{ services.webapp.url }}}}"
          BACKEND_WS_ORIGIN: "{{{{ services.backend.wsOrigin }}}}"
        envJson:
          CONDENS_FUNCTIONS_SERVER_URLS:
            eu: "{{{{ origin }}}}"
            us: "https://functions-staging-us.condens.io"
        envJsonPatch:
          CONDENS_BACKEND_SERVER_URLS:
            eu: "{{{{ services.backend.origin }}}}"
        ready:
          http: "{{{{ origin }}}}/health"
          bodyContains: "functions server is healthy"
          timeout: 15s
  webapp:
    environments:
      staging:
        dir: webapp
        command: "python3 server.py"
        dependsOn: [functions]
        route:
          path: /app
        envJson:
          VUE_APP_BACKEND_SERVER_URLS:
            eu: "{{{{ services.backend.origin }}}}"
            us: "https://backend-staging-us.condens.io"
        ready:
          http: "{{{{ url }}}}"
          bodyContains: "/src/main.app.js"
          timeout: 15s
        env:
          KEY_FILE: "{key_file}"
          CERT_FILE: "{cert_file}"
          TUNNEL_PORT: "{tunnel_port}"
verify:
  webapp-entry:
    http: "{{{{ services.webapp.origin }}}}/src/main.app.js"
    bodyContains: "https://localhost:"
  functions-config:
    http: "{{{{ services.functions.origin }}}}/info"
    json:
      hasProxyCa: false
      backendUrls.us: "https://backend-staging-us.condens.io"
presets:
  staging:
    tunnel: staging
    backend: staging
    functions: staging
    webapp: staging
defaultPreset: staging
"#,
        cert_file = cert_abs.display(),
        key_file = key_abs.display()
    );
    fs::write(repo.join("runtree.yaml"), &runtree_yaml).unwrap();

    // 2. Verify strict single-file repo footprint BEFORE committing runtree.yaml: ONLY `?? runtree.yaml`!
    let git_st = Command::new("git")
        .args(["status", "--short"])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&git_st.stdout).trim(),
        "?? runtree.yaml",
        "only runtree.yaml may be added — zero source, manifest, .gitignore, or agent-doc modifications!"
    );

    // Commit ONLY runtree.yaml so linked worktree `wt-b` sees it cleanly without touching any app files
    run_git(&repo, &["add", "runtree.yaml"]);
    run_git(&repo, &["commit", "-m", "add runtree.yaml"]);
    run_git(
        &repo,
        &["worktree", "add", "-b", "feat-b", wt_b.to_str().unwrap()],
    );

    let personal = personal_file(&repo, &state_dir);
    fs::write(
        &personal,
        "configMode: merge\nopen:\n  schemes: { https: \"none\" }\n",
    )
    .unwrap();

    // 4. Before starting external tunnel, `doctor --services --json` must FAIL `tunnel-cli` prerequisite with custom hint!
    let doc_fail = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "doctor",
            "--services",
            "--json",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(
        !doc_fail.status.success(),
        "expected doctor to fail missing prereq before external tunnel starts"
    );
    let doc_fail_v: Value = serde_json::from_slice(&doc_fail.stdout).unwrap();
    assert_eq!(doc_fail_v["ok"], false);
    assert!(
        doc_fail_v["checks"]["config"]["sources"]["personal"]["path"]
            .as_str()
            .unwrap_or("")
            .ends_with(personal.to_str().unwrap()),
        "expected out-of-tree project override path in doctor: {doc_fail_v}"
    );
    let prereqs_fail = doc_fail_v["checks"]["prerequisites"].as_array().unwrap();
    let tunnel_cli_chk = prereqs_fail
        .iter()
        .find(|p| p["id"] == "tunnel-cli")
        .unwrap();
    assert_eq!(tunnel_cli_chk["ok"], false);
    assert_eq!(
        tunnel_cli_chk["hint"],
        "Start your SSH tunnel or install tunnel CLI"
    );

    // 5. Start external shared TCP tunnel process OUTSIDE runtree
    let tunnel_proc = Command::new("python3")
        .args([
            "-c",
            &format!(
                "import socket, time\ns = socket.socket()\ns.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)\ns.bind(('127.0.0.1', {tunnel_port}))\ns.listen(16)\nwhile True:\n    c, _ = s.accept()\n    c.close()\n"
            ),
        ])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let _tunnel_guard = ChildGuard(Some(tunnel_proc));
    for _ in 0..40 {
        if TcpStream::connect(("127.0.0.1", tunnel_port)).is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(TcpStream::connect(("127.0.0.1", tunnel_port)).is_ok());

    // Now `doctor --services --json` MUST pass because `tunnel-cli` has `skipIfReused: tunnel` and external tunnel is detected!
    let doc_ok = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "doctor",
            "--services",
            "--json",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(
        doc_ok.status.success(),
        "doctor should pass once external tunnel is running: {}",
        String::from_utf8_lossy(&doc_ok.stdout)
    );
    let doc_ok_v: Value = serde_json::from_slice(&doc_ok.stdout).unwrap();
    assert_eq!(doc_ok_v["ok"], true);
    let prereqs_ok = doc_ok_v["checks"]["prerequisites"].as_array().unwrap();
    let tunnel_cli_ok = prereqs_ok.iter().find(|p| p["id"] == "tunnel-cli").unwrap();
    assert_eq!(tunnel_cli_ok["status"], "skipped");
    assert_eq!(tunnel_cli_ok["ok"], true);

    // 6. Start BOTH worktrees (`main` and `wt-b`) simultaneously!
    let start_a = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "start",
            "--json",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(
        start_a.status.success(),
        "start main failed: stdout={} stderr={}",
        String::from_utf8_lossy(&start_a.stdout),
        String::from_utf8_lossy(&start_a.stderr)
    );
    let start_a_v: Value = serde_json::from_slice(&start_a.stdout).unwrap();

    let start_b = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "start",
            "--json",
        ])
        .current_dir(&wt_b)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(
        start_b.status.success(),
        "start wt-b failed: stdout={} stderr={}",
        String::from_utf8_lossy(&start_b.stdout),
        String::from_utf8_lossy(&start_b.stderr)
    );
    let start_b_v: Value = serde_json::from_slice(&start_b.stdout).unwrap();

    // Extract allocated ports & URLs from start results: all 6 app ports must be distinct, tunnel reused externally
    let get_svc = |v: &Value, id: &str| v["services"][id].clone();
    let tunnel_a = get_svc(&start_a_v, "tunnel");
    let tunnel_b = get_svc(&start_b_v, "tunnel");
    assert_eq!(tunnel_a["action"], "reused");
    assert_eq!(tunnel_a["origin"], "external");
    assert_eq!(tunnel_b["action"], "reused");
    assert_eq!(tunnel_b["origin"], "external");

    let backend_a_port = get_svc(&start_a_v, "backend")["port"].as_u64().unwrap();
    let functions_a_port = get_svc(&start_a_v, "functions")["port"].as_u64().unwrap();
    let webapp_a_port = get_svc(&start_a_v, "webapp")["port"].as_u64().unwrap();
    let backend_b_port = get_svc(&start_b_v, "backend")["port"].as_u64().unwrap();
    let functions_b_port = get_svc(&start_b_v, "functions")["port"].as_u64().unwrap();
    let webapp_b_port = get_svc(&start_b_v, "webapp")["port"].as_u64().unwrap();

    let all_ports: std::collections::HashSet<u64> = [
        backend_a_port,
        functions_a_port,
        webapp_a_port,
        backend_b_port,
        functions_b_port,
        webapp_b_port,
    ]
    .into_iter()
    .collect();
    assert_eq!(
        all_ports.len(),
        6,
        "all 6 worktree service ports must be distinct"
    );

    let webapp_a_url = get_svc(&start_a_v, "webapp")["url"]
        .as_str()
        .unwrap()
        .to_string();
    let webapp_b_url = get_svc(&start_b_v, "webapp")["url"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(
        webapp_a_url,
        format!("https://localhost:{webapp_a_port}/app")
    );
    assert_eq!(
        webapp_b_url,
        format!("https://localhost:{webapp_b_port}/app")
    );

    // 7. Verify `runtree url webapp` (bare stdout in pipe!), `runtree url --json`, `open --list --json`,
    //    `status -w current --compact --json`, `status --active --compact --json`, and `prompt operate --json`!
    let bare_url = runtree_cmd(&state_dir)
        .args(["--state-dir", state_dir.to_str().unwrap(), "url", "webapp"])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(bare_url.status.success());
    assert_eq!(
        String::from_utf8_lossy(&bare_url.stdout).trim(),
        webapp_a_url
    );

    let open_list = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "open",
            "--list",
            "--json",
        ])
        .current_dir(&wt_b)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(open_list.status.success());
    let open_list_txt = String::from_utf8_lossy(&open_list.stdout);
    assert!(
        open_list_txt.contains(&webapp_b_url),
        "open --list={open_list_txt}"
    );
    assert!(
        !open_list_txt.contains("<allocated-port>"),
        "must never leak placeholder: {open_list_txt}"
    );

    let status_compact = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "status",
            "-w",
            "current",
            "--compact",
            "--json",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(status_compact.status.success());
    let status_v: Value = serde_json::from_slice(&status_compact.stdout).unwrap();
    assert_eq!(
        status_v["deployments"][0]["services"]["webapp"]["port"],
        webapp_a_port
    );
    assert_eq!(
        status_v["deployments"][0]["services"]["webapp"]["url"],
        webapp_a_url
    );
    assert_eq!(
        status_v["deployments"][0]["services"]["tunnel"]["state"],
        "external"
    );
    assert!(
        status_v["deployments"][0]["services"]["webapp"]
            .get("panes")
            .is_none(),
        "compact status must omit pane blobs"
    );

    let status_active = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "status",
            "--active",
            "--compact",
            "--json",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(status_active.status.success());
    let active_v: Value = serde_json::from_slice(&status_active.stdout).unwrap();
    assert_eq!(active_v["deployments"].as_array().unwrap().len(), 2);

    // Verify `runtree verify --json` passes on both worktrees
    for dir_cur in [&repo, &wt_b] {
        let ver = runtree_cmd(&state_dir)
            .args([
                "--state-dir",
                state_dir.to_str().unwrap(),
                "verify",
                "--json",
            ])
            .current_dir(dir_cur)
            .env("RUNTREE_HOME", &runtree_home)
            .output()
            .unwrap();
        assert!(
            ver.status.success(),
            "verify failed in {}: {}",
            dir_cur.display(),
            String::from_utf8_lossy(&ver.stdout)
        );
    }

    // Verify direct `wss://` WebSocket handshake succeeds on BOTH worktrees' backends!
    for (port, expected_slug) in [(backend_a_port, "main"), (backend_b_port, "feat-b")] {
        let ws_check = Command::new("python3")
            .args([
                "-c",
                &format!(
                    "import socket, ssl\nctx = ssl._create_unverified_context()\ns = ctx.wrap_socket(socket.create_connection(('127.0.0.1', {port}), timeout=3), server_hostname='localhost')\ns.sendall(b'GET /ws HTTP/1.1\\r\\nHost: localhost:{port}\\r\\nUpgrade: websocket\\r\\nConnection: Upgrade\\r\\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\\r\\nSec-WebSocket-Version: 13\\r\\n\\r\\n')\nresp = s.recv(1024).decode()\nassert '101 Switching Protocols' in resp, resp\nassert 'X-Runtree-Worktree: {expected_slug}' in resp, resp\nprint('WSS_OK')\n"
                ),
            ])
            .output()
            .unwrap();
        assert!(
            ws_check.status.success(),
            "WSS handshake failed for {expected_slug}: {}",
            String::from_utf8_lossy(&ws_check.stderr)
        );
    }

    // Verify `prompt operate --json` works without any repository SKILL.md
    let op_out = runtree_cmd(&state_dir)
        .args(["prompt", "operate", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(op_out.status.success());
    let op_v: Value = serde_json::from_slice(&op_out.stdout).unwrap();
    assert!(
        op_v["prompt"]
            .as_str()
            .unwrap()
            .contains("Direct HTTPS monorepo with shared external DB tunnel.")
    );

    // 8. Repeated `start` is idempotent, and `restart` cleanly propagates live ports across services/URLs/verify
    let start_idem = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "start",
            "--json",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(start_idem.status.success());
    let idem_v: Value = serde_json::from_slice(&start_idem.stdout).unwrap();
    assert_eq!(get_svc(&idem_v, "webapp")["port"], webapp_a_port);

    let restart_a = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "restart",
            "--json",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(
        restart_a.status.success(),
        "restart main failed: {}",
        String::from_utf8_lossy(&restart_a.stdout)
    );
    let restart_v: Value = serde_json::from_slice(&restart_a.stdout).unwrap();
    let restarted_webapp_url = get_svc(&restart_v, "webapp")["url"]
        .as_str()
        .unwrap()
        .to_string();
    let url_after_restart = runtree_cmd(&state_dir)
        .args(["--state-dir", state_dir.to_str().unwrap(), "url", "webapp"])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(url_after_restart.status.success());
    assert_eq!(
        String::from_utf8_lossy(&url_after_restart.stdout).trim(),
        restarted_webapp_url
    );

    // 9. Stopping `wt-b` preserves `main` AND preserves external `tunnel`, and makes `open`/`url` on `wt-b` fail fast with `SERVICE_NOT_RUNNING` (exit 3)!
    let stop_b = runtree_cmd(&state_dir)
        .args(["--state-dir", state_dir.to_str().unwrap(), "stop", "--json"])
        .current_dir(&wt_b)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(stop_b.status.success());
    let stop_b_v: Value = serde_json::from_slice(&stop_b.stdout).unwrap();
    let stop_tunnel = &stop_b_v["services"]["tunnel"];
    assert_eq!(stop_tunnel["action"], "kept-external");
    assert!(
        TcpStream::connect(("127.0.0.1", tunnel_port)).is_ok(),
        "external tunnel must survive stop"
    );

    // `main` still passes verify after `wt-b` stopped!
    let ver_a_after = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "verify",
            "--json",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(ver_a_after.status.success());

    // Stopped `wt-b`: `open webapp` and `url webapp` fail fast with SERVICE_NOT_RUNNING (exit 3)
    let open_stopped = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "open",
            "webapp",
            "--json",
        ])
        .current_dir(&wt_b)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert_eq!(open_stopped.status.code(), Some(3));
    let open_stopped_v: Value = serde_json::from_slice(&open_stopped.stdout).unwrap();
    assert_eq!(open_stopped_v["error"]["code"], "SERVICE_NOT_RUNNING");

    let url_stopped = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "url",
            "webapp",
            "--json",
        ])
        .current_dir(&wt_b)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert_eq!(url_stopped.status.code(), Some(3));
    let url_stopped_v: Value = serde_json::from_slice(&url_stopped.stdout).unwrap();
    assert_eq!(url_stopped_v["error"]["code"], "SERVICE_NOT_RUNNING");

    // 10. Verify ZERO unexpected repository modifications occurred during all operations
    let git_st_end = Command::new("git")
        .args(["status", "--short"])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&git_st_end.stdout).trim(),
        "",
        "repo working tree must remain completely clean after full lifecycle!"
    );

    // Clean stop of remaining deployment
    let stop_all = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "stop",
            "--all",
            "--json",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(stop_all.status.success());
}

#[test]
fn e2e_roadmap_health_recovery_env_command_and_share_cookies() {
    use std::io::{Read, Write};
    use std::net::TcpStream;

    let tmp = TempDir::new().unwrap();
    let state_dir = tmp.path().join("state");
    let runtree_home = tmp.path().join("runtree-home");
    let repo = tmp.path().join("rm-repo");
    fs::create_dir_all(&repo).unwrap();
    let _guard = DaemonGuard::for_state_dir(&state_dir);

    run_git(&repo, &["init", "-b", "main"]);
    run_git(&repo, &["config", "user.email", "dev@example.com"]);
    run_git(&repo, &["config", "user.name", "Dev"]);

    let proxy_port = {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };

    // Counter + mutable secret file backing `envCommand:` to prove RAM cache + `--refresh-env`
    let fetch_count_file = tmp.path().join("env_fetch_count.txt");
    let secret_src_file = tmp.path().join("secret_val.txt");
    let health_marker = tmp.path().join("health_ok.flag");
    fs::write(&fetch_count_file, "0").unwrap();
    fs::write(&secret_src_file, "secret-v1-token").unwrap();

    fs::write(
        repo.join("server.py"),
        format!(
            r#"import http.server, json, os, pathlib, socketserver, sys
port = int(os.environ["PORT"])
marker = pathlib.Path({:?})
marker.write_text(str(os.getpid()))

class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args): pass
    def do_GET(self):
        if self.path == "/health":
            if marker.exists():
                self.send_response(200)
                self.end_headers()
                self.wfile.write(b"ok")
            else:
                self.send_response(503)
                self.end_headers()
                self.wfile.write(b"db pool dead")
        elif self.path == "/login":
            self.send_response(200)
            self.send_header("Set-Cookie", "sid=abc123; Path=/; HttpOnly")
            self.send_header("Set-Cookie", "sub=1; Domain=web.rmdemo.localhost; Path=/")
            self.send_header("Set-Cookie", "__Host-csrf=sec; Path=/; Secure")
            self.end_headers()
            self.wfile.write(b"logged-in")
        else:
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.end_headers()
            self.wfile.write(json.dumps({{
                "secret": os.environ.get("API_SECRET", ""),
                "regions": json.loads(os.environ.get("REGIONAL_URLS", "{{}}")),
            }}).encode())

class Server(socketserver.ThreadingTCPServer):
    allow_reuse_address = True
    daemon_threads = True

Server(("127.0.0.1", port), Handler).serve_forever()
"#,
            health_marker.to_string_lossy()
        ),
    )
    .unwrap();

    let env_cmd_script = format!(
        r#"import json, pathlib
cf = pathlib.Path({:?})
n = int(cf.read_text().strip()) + 1
cf.write_text(str(n))
sec = pathlib.Path({:?}).read_text().strip()
print(json.dumps({{
    "API_SECRET": sec,
    "FETCH_SEQ": n,
    "REGIONAL_URLS": {{"eu": "https://old-eu.example", "us": "https://us.example"}}
}}))"#,
        fetch_count_file.to_string_lossy(),
        secret_src_file.to_string_lossy()
    );

    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"version: 1
project: rmdemo
routing:
  port: {proxy_port}
  shareCookies: true
services:
  web:
    environments:
      local:
        envCommand:
          shell: python3 -c
          format: json
          ttl: 10m
          timeout: 10s
          command: |
            {}
        command: python3 server.py
        route: true
        envJsonPatch:
          REGIONAL_URLS:
            eu: "{{{{ origin }}}}"
        ready:
          http: "{{{{ internalUrl }}}}/health"
          timeout: 15s
        health:
          http: "{{{{ internalUrl }}}}/health"
          interval: 1s
          timeout: 1s
          failures: 2
          action: restart
        restart: never
        maxRestarts: 3
presets:
  local:
    web: local
defaultPreset: local
"#,
            env_cmd_script.replace('\n', "\n            ")
        ),
    )
    .unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "initial"]);

    // 1. `doctor --json` surfaces non-failing `cookieScope` advisory
    let doc = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "doctor",
            "--json",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(doc.status.success());
    let doc_v: Value = serde_json::from_slice(&doc.stdout).unwrap();
    assert_eq!(doc_v["healthy"], true);
    let cookie_note = doc_v["checks"]["cookieScope"].as_str().unwrap();
    assert!(cookie_note.contains("routing.shareCookies is enabled"));
    assert!(cookie_note.contains("rmdemo.localhost"));

    // 2. `start --json` evaluates `envCommand` ONCE and caches it strictly in daemon RAM
    let start_out = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "start",
            "--json",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(
        start_out.status.success(),
        "start failed: {}\n{}",
        String::from_utf8_lossy(&start_out.stdout),
        String::from_utf8_lossy(&start_out.stderr)
    );
    assert_eq!(fs::read_to_string(&fetch_count_file).unwrap().trim(), "1");

    // `runtree env web --reveal --json` hits daemon RAM cache (count stays 1!) and confirms envJsonPatch
    let env_cached = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "env",
            "web",
            "--reveal",
            "--json",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(env_cached.status.success());
    let env_v: Value = serde_json::from_slice(&env_cached.stdout).unwrap();
    assert_eq!(env_v["variables"]["API_SECRET"], "secret-v1-token");
    assert_eq!(
        fs::read_to_string(&fetch_count_file).unwrap().trim(),
        "1",
        "daemon RAM cache must serve envCommand without re-executing"
    );
    let reg_urls: Value =
        serde_json::from_str(env_v["variables"]["REGIONAL_URLS"].as_str().unwrap()).unwrap();
    assert_eq!(reg_urls["us"], "https://us.example");
    let started: Value = serde_json::from_slice(&start_out.stdout).unwrap();
    let id = started["id"].as_str().unwrap();
    assert_eq!(
        reg_urls["eu"],
        format!("http://{id}.rmdemo.localhost:{proxy_port}")
    );

    // Redacted `runtree env web --json` scrubs API_SECRET
    let env_redacted = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "env",
            "web",
            "--json",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    let red_v: Value = serde_json::from_slice(&env_redacted.stdout).unwrap();
    assert_ne!(red_v["variables"]["API_SECRET"], "secret-v1-token");

    // Mutate secret source and pass `--refresh-env` -> busts daemon RAM cache (count becomes 2!)
    fs::write(&secret_src_file, "secret-v2-rotated").unwrap();
    let env_refreshed = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "env",
            "web",
            "--reveal",
            "--refresh-env",
            "--json",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(env_refreshed.status.success());
    let ref_v: Value = serde_json::from_slice(&env_refreshed.stdout).unwrap();
    assert_eq!(ref_v["variables"]["API_SECRET"], "secret-v2-rotated");
    assert_eq!(fs::read_to_string(&fetch_count_file).unwrap().trim(), "2");

    // Verify ZERO secret cache files were written to state_dir on disk
    for entry in fs::read_dir(&state_dir).unwrap() {
        let name = entry.unwrap().file_name().to_string_lossy().to_string();
        assert!(
            matches!(
                name.as_str(),
                "daemon.sock" | "daemon.lock" | "daemon.json" | "runs" | "worktree-data"
            ),
            "unexpected file written to state_dir (secrets must stay RAM-only): {name}"
        );
    }

    // 3. Live proxy HTTP request verifies `routing.shareCookies: true` rewrites Set-Cookie headers
    let mut stream = TcpStream::connect(("127.0.0.1", proxy_port)).unwrap();
    stream
        .write_all(
            format!(
                "GET /login HTTP/1.1\r\nHost: {id}.rmdemo.localhost:{proxy_port}\r\nConnection: close\r\n\r\n"
            )
            .as_bytes(),
        )
        .unwrap();
    let mut raw_resp = String::new();
    stream.read_to_string(&mut raw_resp).unwrap();
    assert!(
        raw_resp.contains("sid=abc123; Path=/; HttpOnly; Domain=rmdemo.localhost"),
        "expected rewritten host-only Set-Cookie:\n{raw_resp}"
    );
    assert!(
        raw_resp.contains("sub=1; Domain=rmdemo.localhost; Path=/"),
        "expected rewritten subdomain Set-Cookie:\n{raw_resp}"
    );
    assert!(
        raw_resp.contains("__Host-csrf=sec; Path=/; Secure\r\n"),
        "expected __Host- cookie left untouched:\n{raw_resp}"
    );

    // 4. Continuous `health:` monitoring: Healthy -> remove marker -> action: restart -> recovers Healthy!
    let mut pid1: Option<u64> = None;
    for _ in 0..30 {
        let st = runtree_cmd(&state_dir)
            .args([
                "--state-dir",
                state_dir.to_str().unwrap(),
                "status",
                "-w",
                "current",
                "--compact",
                "--json",
            ])
            .current_dir(&repo)
            .env("RUNTREE_HOME", &runtree_home)
            .output()
            .unwrap();
        let v: Value = serde_json::from_slice(&st.stdout).unwrap();
        if v["deployments"][0]["services"]["web"]["health"] == "healthy" {
            pid1 = v["deployments"][0]["services"]["web"]["pid"].as_u64();
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    let pid1 = pid1.expect("expected web to reach health=healthy");

    // Break /health (503) -> after 2 failures (~2s), daemon restarts web (even under restart: never!)
    fs::remove_file(&health_marker).unwrap();
    let mut recovered = false;
    let mut last_web = Value::Null;
    for _ in 0..60 {
        let st = runtree_cmd(&state_dir)
            .args([
                "--state-dir",
                state_dir.to_str().unwrap(),
                "status",
                "-w",
                "current",
                "--compact",
                "--json",
            ])
            .current_dir(&repo)
            .env("RUNTREE_HOME", &runtree_home)
            .output()
            .unwrap();
        let v: Value = serde_json::from_slice(&st.stdout).unwrap();
        let web = &v["deployments"][0]["services"]["web"];
        last_web = web.clone();
        if web["restartCount"].as_u64().unwrap_or(0) >= 1
            && web["pid"].as_u64() != Some(pid1)
            && web["health"] == "healthy"
        {
            recovered = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    if !recovered {
        let logs = runtree_cmd(&state_dir)
            .args([
                "--state-dir",
                state_dir.to_str().unwrap(),
                "logs",
                "web",
                "--plain",
            ])
            .current_dir(&repo)
            .env("RUNTREE_HOME", &runtree_home)
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
            .unwrap_or_default();
        panic!(
            "expected continuous health monitor to auto-restart web and recover Healthy (pid1={pid1}, marker_exists={}, last_web={last_web}, logs={logs})",
            health_marker.exists()
        );
    }

    // Clean shutdown
    let stop_all = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "stop",
            "--all",
            "--json",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(stop_all.status.success());
}

#[test]
fn dry_run_and_prelaunch_env_explain_show_planned_launch_route_overrides() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state = tmp.path().join("state");
    fs::create_dir_all(&repo).unwrap();
    fs::write(repo.join(".env"), "PORT=3100\nHOST=0.0.0.0\n").unwrap();
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: route-preview
services:
  api:
    environments:
      local:
        command: ./serve-api
        route: true
        envFiles: [.env]
  worker:
    environments:
      local:
        command: ./serve-worker
        route: { mode: direct, appPort: 4100 }
        env:
          PORT: "3200"
"#,
    )
    .unwrap();

    // 1. Default start --dry-run shows effective launch values + structured launchOverrides
    let dry = cli_json(
        &repo,
        &state,
        &["start", "api=local", "worker=local", "--dry-run"],
        0,
    );
    assert!(dry.get("compact").is_none());
    assert_eq!(dry["services"]["api"]["env"]["PORT"], "<api-port>");
    assert_eq!(dry["services"]["api"]["env"]["HOST"], "127.0.0.1");
    assert_eq!(
        dry["services"]["api"]["launchOverrides"]["PORT"],
        serde_json::json!({
            "configured": "3100",
            "effective": "<api-port>",
            "source": "route.portVar",
            "provisional": true,
        })
    );
    assert_eq!(
        dry["services"]["api"]["launchOverrides"]["HOST"],
        serde_json::json!({
            "configured": "0.0.0.0",
            "effective": "127.0.0.1",
            "source": "route.bindHost",
            "provisional": false,
        })
    );
    // YAML env: PORT=3200 overridden by fixed route.appPort: 4100 also triggers runtimeNotes
    assert_eq!(dry["services"]["worker"]["env"]["PORT"], "4100");
    assert_eq!(
        dry["services"]["worker"]["launchOverrides"]["PORT"],
        serde_json::json!({
            "configured": "3200",
            "effective": "4100",
            "source": "route.portVar",
            "provisional": false,
        })
    );
    assert!(
        !dry["services"]["worker"]["runtimeNotes"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    // 2. --dry-run --configured opts out and preserves configured inputs
    let cfg_dry = cli_json(
        &repo,
        &state,
        &[
            "start",
            "api=local",
            "worker=local",
            "--dry-run",
            "--configured",
        ],
        0,
    );
    assert_eq!(cfg_dry["configured"], true);
    assert_eq!(cfg_dry["services"]["api"]["env"]["PORT"], "3100");
    assert_eq!(cfg_dry["services"]["api"]["env"]["HOST"], "0.0.0.0");
    assert_eq!(cfg_dry["services"]["worker"]["env"]["PORT"], "3200");

    // 3. Pre-launch `env --explain PORT` and `HOST` show planned route overrides & bindHost provenance
    let trace_port = cli_json(
        &repo,
        &state,
        &[
            "env",
            "api",
            "--select",
            "api=local",
            "--explain",
            "PORT",
            "--json",
        ],
        0,
    );
    assert_eq!(trace_port["value"], "<api-port>");
    assert_eq!(trace_port["sources"][0]["source"], "planned.api.route.PORT");
    assert_eq!(
        trace_port["sources"][0]["previous"],
        "services.api.environments.local.envFiles[0].PORT"
    );

    let trace_host = cli_json(
        &repo,
        &state,
        &[
            "env",
            "api",
            "--select",
            "api=local",
            "--explain",
            "HOST",
            "--json",
        ],
        0,
    );
    assert_eq!(trace_host["value"], "127.0.0.1");
    assert_eq!(trace_host["sources"][0]["source"], "planned.api.route.HOST");
    assert_eq!(
        trace_host["sources"][0]["inputs"],
        serde_json::json!(["services.api.bindHost"])
    );

    let trace_cfg = cli_json(
        &repo,
        &state,
        &[
            "env",
            "api",
            "--select",
            "api=local",
            "--explain",
            "PORT",
            "--configured",
            "--json",
        ],
        0,
    );
    assert_eq!(trace_cfg["value"], "3100");
    assert_eq!(
        trace_cfg["sources"][0]["source"],
        "services.api.environments.local.envFiles[0].PORT"
    );
}

fn raw_http_get(port: u16, host_header: &str, path: &str) -> String {
    use std::io::{Read, Write};
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(5)))
        .unwrap();
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: {host_header}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut resp = String::new();
    stream.read_to_string(&mut resp).unwrap();
    resp
}

#[test]
fn tls_override_serves_plain_http_preserves_public_https_and_merged_ca_bundle_verifies_proxy() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state_plain = tmp.path().join("state-plain");
    let state_tls = tmp.path().join("state-tls");
    let _guard_plain = DaemonGuard::for_state_dir(&state_plain);
    let _guard_tls = DaemonGuard::for_state_dir(&state_tls);
    fs::create_dir(&repo).unwrap();
    init_preparation_repo(&repo);

    let plain_port = free_port();
    let tls_port = free_port();

    fs::write(
        repo.join("echo_proto.py"),
        r#"import http.server, os, socketserver, sys

class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        proto = self.headers.get("X-Forwarded-Proto", "missing")
        body = f"proto={proto} bundle={os.environ.get('RUNTREE_ROUTING_CA_BUNDLE', '')}".encode()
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

    // Part A: RUNTREE_TLS=off + --no-tls serves plain HTTP while preserving https:// publicUrl and X-Forwarded-Proto: https.
    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"
version: 1
project: tls-override
routing:
  mode: proxy
  https: true
  port: {plain_port}
services:
  web:
    environments:
      local:
        command: "python3 echo_proto.py"
        route: true
        ready: {{ tcp: "127.0.0.1:{{{{ port }}}}" }}
"#
        ),
    )
    .unwrap();

    let explain_no_tls = cli_json(
        &repo,
        &state_plain,
        &["explain", "web=local", "--no-tls", "--compact"],
        0,
    );
    assert_eq!(explain_no_tls["routingHttps"], false);
    let explain_text = runtree_cmd(&tmp.path().join("test-home"))
        .args([
            "--state-dir",
            state_plain.to_str().unwrap(),
            "explain",
            "web=local",
            "--no-tls",
            "--text",
        ])
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .output()
        .unwrap();
    assert!(explain_text.status.success());
    let explain_stdout = String::from_utf8_lossy(&explain_text.stdout);
    assert!(
        !explain_stdout.contains("proxy https"),
        "explain --no-tls --text should not advertise `proxy https`: {explain_stdout}"
    );
    assert!(explain_stdout.contains("Routing TLS: disabled (--no-tls)"));

    let dry_no_tls = cli_json_with_env(
        &repo,
        &state_plain,
        &["start", "web=local", "--dry-run", "--no-tls"],
        &[("RUNTREE_PUBLIC_URL", "https://preview.example.test")],
        0,
    );
    assert_eq!(dry_no_tls["routing"]["https"], false);
    assert_eq!(
        dry_no_tls["services"]["web"]["url"],
        "https://preview.example.test"
    );

    // Live `start --no-tls` (without RUNTREE_TLS=off env var) serves plain HTTP on the proxy port.
    let start_flag_plain = cli_json(
        &repo,
        &state_plain,
        &["start", "web=local", "--no-tls", "--compact"],
        0,
    );
    let flag_url = start_flag_plain["services"]["web"]["url"].as_str().unwrap();
    assert!(
        flag_url.starts_with("http://"),
        "live `start --no-tls` must resolve http:// local proxy URL: {flag_url}"
    );
    let flag_host = flag_url.strip_prefix("http://").unwrap();
    let flag_resp = raw_http_get(plain_port, flag_host, "/");
    assert!(
        flag_resp.contains("proto=http"),
        "expected plain HTTP response under `start --no-tls`: {flag_resp}"
    );
    let flag_id = start_flag_plain["id"].as_str().unwrap().to_string();
    cli_json(
        &repo,
        &state_plain,
        &["stop", "--id", &flag_id, "--compact"],
        0,
    );

    // Live `RUNTREE_TLS=off` + `RUNTREE_PUBLIC_URL=https://...` serves plain HTTP while forwarding X-Forwarded-Proto: https.
    let start_plain = cli_json_with_env(
        &repo,
        &state_plain,
        &["start", "web=local", "--compact"],
        &[
            ("RUNTREE_TLS", "off"),
            ("RUNTREE_PUBLIC_URL", "https://preview.example.test"),
        ],
        0,
    );
    assert_eq!(
        start_plain["services"]["web"]["url"],
        "https://preview.example.test"
    );
    let plain_resp = raw_http_get(plain_port, "preview.example.test", "/");
    assert!(
        plain_resp.contains("proto=https"),
        "expected plain HTTP proxy to forward X-Forwarded-Proto: https: {plain_resp}"
    );

    // Part B: HTTPS proxy generates non-root merged CA bundle, exposes RUNTREE_ROUTING_CA_BUNDLE,
    // and Python's ssl context trusts the local HTTPS proxy using that merged bundle.
    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"
version: 1
project: tls-bundle
routing:
  mode: proxy
  https: true
  port: {tls_port}
services:
  web:
    environments:
      local:
        command: "python3 echo_proto.py"
        route: true
        ready: {{ tcp: "127.0.0.1:{{{{ port }}}}" }}
"#
        ),
    )
    .unwrap();

    let start_tls = cli_json(&repo, &state_tls, &["start", "web=local", "--compact"], 0);
    let tls_url = start_tls["services"]["web"]["url"].as_str().unwrap();
    assert!(
        tls_url.starts_with("https://"),
        "expected https url: {tls_url}"
    );

    let tls_st = cli_json(&repo, &state_tls, &["daemon", "tls", "status"], 0);
    assert_eq!(tls_st["caBundleExists"], true);
    let bundle_path = tls_st["caBundlePath"].as_str().unwrap();
    let bundle_pem = fs::read_to_string(bundle_path).unwrap();
    assert!(bundle_pem.contains("BEGIN CERTIFICATE"));

    let env_out = cli_json(&repo, &state_tls, &["env", "web", "--format", "json"], 0);
    assert_eq!(
        env_out["variables"]["RUNTREE_ROUTING_CA_BUNDLE"],
        bundle_path
    );

    let host_only = tls_url
        .strip_prefix("https://")
        .unwrap()
        .split(':')
        .next()
        .unwrap();
    let verify_py = Command::new("python3")
        .args([
            "-c",
            &format!(
                "import ssl, socket\nctx = ssl.create_default_context(cafile={bundle_path:?})\nctx.verify_flags |= getattr(ssl, 'VERIFY_X509_STRICT', 0)\nwith socket.create_connection(('127.0.0.1', {tls_port}), timeout=5) as raw:\n  with ctx.wrap_socket(raw, server_hostname={host_only:?}) as s:\n    s.sendall(b'GET / HTTP/1.1\\r\\nHost: {host_only}:{tls_port}\\r\\nConnection: close\\r\\n\\r\\n')\n    chunks = []\n    while True:\n      c = s.recv(4096)\n      if not c: break\n      chunks.append(c)\n    data = b''.join(chunks).decode()\n    assert 'proto=https' in data, data\n    print('TLS_BUNDLE_VERIFIED')\n"
            ),
        ])
        .output()
        .unwrap();
    assert!(
        verify_py.status.success(),
        "merged CA bundle TLS verification failed: stdout={} stderr={}",
        String::from_utf8_lossy(&verify_py.stdout),
        String::from_utf8_lossy(&verify_py.stderr)
    );
}

#[test]
fn parameterized_public_url_port_in_proxy_and_direct_modes() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state = tmp.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    fs::create_dir(&repo).unwrap();
    init_preparation_repo(&repo);

    let proxy_port = free_port();
    let direct_port = free_port();

    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"
version: 1
project: port-tpl
routing:
  mode: proxy
  https: false
  port: {proxy_port}
services:
  proxied:
    environments:
      local:
        command: "sleep 30"
        route: true
  direct_svc:
    environments:
      local:
        command: "sleep 30"
        route:
          mode: direct
          appPort: {direct_port}
"#
        ),
    )
    .unwrap();

    let dry = cli_json_with_env(
        &repo,
        &state,
        &["start", "proxied=local", "direct_svc=local", "--dry-run"],
        &[("RUNTREE_PUBLIC_URL", "https://{port}-sbx.example.test")],
        0,
    );
    assert_eq!(
        dry["services"]["proxied"]["url"],
        format!("https://{proxy_port}-sbx.example.test")
    );
    assert_eq!(
        dry["services"]["direct_svc"]["url"],
        format!("https://{direct_port}-sbx.example.test")
    );

    let live = cli_json_with_env(
        &repo,
        &state,
        &["start", "proxied=local", "direct_svc=local", "--compact"],
        &[("RUNTREE_PUBLIC_URL", "https://{port}-sbx.example.test")],
        0,
    );
    assert_eq!(
        live["services"]["proxied"]["url"],
        format!("https://{proxy_port}-sbx.example.test")
    );
    assert_eq!(
        live["services"]["direct_svc"]["url"],
        format!("https://{direct_port}-sbx.example.test")
    );
    let run_id = live["id"].as_str().unwrap().to_string();
    cli_json(&repo, &state, &["stop", "--id", &run_id, "--compact"], 0);
}

#[test]
fn daemon_default_route_switches_fallback_traffic_and_auto_clears_on_stop() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state = tmp.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    fs::create_dir(&repo).unwrap();
    init_preparation_repo(&repo);

    let proxy_port = free_port();
    fs::write(
        repo.join("tag_server.py"),
        r#"import http.server, os, socketserver

TAG = os.environ["TAG"].encode()
class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.send_header("Content-Length", str(len(TAG)))
        self.end_headers()
        self.wfile.write(TAG)
    def log_message(self, *args): pass

class Server(socketserver.ThreadingTCPServer):
    allow_reuse_address = True
    daemon_threads = True

with Server(("127.0.0.1", int(os.environ["PORT"])), Handler) as s:
    s.serve_forever()
"#,
    )
    .unwrap();
    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"
version: 1
project: defroute
routing:
  mode: proxy
  https: false
  port: {proxy_port}
  publicUrl: "https://external-preview.example.test"
services:
  web:
    environments:
      alpha:
        command: "python3 tag_server.py"
        env: {{ TAG: "FROM_RUN_A" }}
        route: true
        ready: {{ tcp: "127.0.0.1:{{{{ port }}}}" }}
      beta:
        command: "python3 tag_server.py"
        env: {{ TAG: "FROM_RUN_B" }}
        route: true
        ready: {{ tcp: "127.0.0.1:{{{{ port }}}}" }}
"#
        ),
    )
    .unwrap();

    let run_a = cli_json(&repo, &state, &["start", "web=alpha", "--compact"], 0);
    let id_a = run_a["id"].as_str().unwrap().to_string();
    let run_b = cli_json(&repo, &state, &["start", "web=beta", "--compact"], 0);
    let id_b = run_b["id"].as_str().unwrap().to_string();

    // Pin default-route to run A.
    let set_a = cli_json(
        &repo,
        &state,
        &["daemon", "default-route", "--id", &id_a],
        0,
    );
    assert_eq!(set_a["defaultRouteRunId"], id_a);
    let body_a = raw_http_get(proxy_port, "external-preview.example.test", "/");
    assert!(
        body_a.contains("FROM_RUN_A"),
        "expected FROM_RUN_A: {body_a}"
    );

    // Switch default-route to run B.
    let set_b = cli_json(
        &repo,
        &state,
        &["daemon", "default-route", "--id", &id_b],
        0,
    );
    assert_eq!(set_b["defaultRouteRunId"], id_b);
    let body_b = raw_http_get(proxy_port, "external-preview.example.test", "/");
    assert!(
        body_b.contains("FROM_RUN_B"),
        "expected FROM_RUN_B: {body_b}"
    );

    // Stopping run B auto-clears defaultRouteRunId.
    cli_json(&repo, &state, &["stop", "--id", &id_b, "--compact"], 0);
    let after_stop = cli_json(&repo, &state, &["daemon", "default-route"], 0);
    assert!(
        after_stop["defaultRouteRunId"].is_null(),
        "default-route should auto-clear when target run stops: {after_stop}"
    );

    // Explicitly set back to A and clear with `--clear`.
    cli_json(
        &repo,
        &state,
        &["daemon", "default-route", "--id", &id_a],
        0,
    );
    let cleared = cli_json(&repo, &state, &["daemon", "default-route", "--clear"], 0);
    assert!(cleared["defaultRouteRunId"].is_null());

    cli_json(&repo, &state, &["stop", "--id", &id_a, "--compact"], 0);
}

fn raw_http_get_with_headers(
    port: u16,
    host_header: &str,
    path: &str,
    extra_headers: &[(&str, &str)],
) -> String {
    use std::io::{Read, Write};
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(5)))
        .unwrap();
    let mut req = format!("GET {path} HTTP/1.1\r\nHost: {host_header}\r\n");
    for (k, v) in extra_headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str("Connection: close\r\n\r\n");
    stream.write_all(req.as_bytes()).unwrap();
    let mut resp = String::new();
    stream.read_to_string(&mut resp).unwrap();
    resp
}

#[test]
fn wildcard_preview_domain_flattened_routes_allowlisted_xfh_and_cookie_sharing() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state_wild = tmp.path().join("state-wild");
    let state_local = tmp.path().join("state-local");
    let state_multidot = tmp.path().join("state-multidot");
    let _guard_wild = DaemonGuard::for_state_dir(&state_wild);
    let _guard_local = DaemonGuard::for_state_dir(&state_local);
    let _guard_multidot = DaemonGuard::for_state_dir(&state_multidot);
    fs::create_dir(&repo).unwrap();
    init_preparation_repo(&repo);

    fs::write(
        repo.join("preview_srv.py"),
        r#"import http.server, os, socketserver

TAG = os.environ.get("SVC_TAG", "unknown")

class H(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def do_GET(self):
        xfp = self.headers.get("X-Forwarded-Proto", "")
        xfh = self.headers.get("X-Forwarded-Host", "")
        host = self.headers.get("Host", "")
        body = f"svc={TAG} xfp={xfp} xfh={xfh} host={host}\n".encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/plain")
        self.send_header("Set-Cookie", "sid=abc123; Path=/; HttpOnly")
        self.send_header("Set-Cookie", "__Host-csrf=xyz789; Path=/; Secure")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def log_message(self, *args):
        pass

class Server(socketserver.ThreadingTCPServer):
    allow_reuse_address = True
    daemon_threads = True

with Server(("127.0.0.1", int(os.environ["PORT"])), H) as srv:
    srv.serve_forever()
"#,
    )
    .unwrap();

    let wild_port = free_port();
    let write_cfg = |port: u16| {
        fs::write(
            repo.join("runtree.yaml"),
            format!(
                r#"version: 1
project: preview-demo
routing:
  mode: proxy
  https: true
  port: {port}
  shareCookies: true
services:
  web:
    environments:
      local:
        command: "python3 preview_srv.py"
        env:
          SVC_TAG: "WEB"
          LOCAL_URL_CHECK: "{{{{ localUrl }}}}"
          PUBLIC_URL_CHECK: "{{{{ publicUrl }}}}"
        route: true
        ready: {{ tcp: "127.0.0.1:{{{{ port }}}}" }}
  api:
    environments:
      local:
        command: "python3 preview_srv.py"
        env:
          SVC_TAG: "API"
          LOCAL_URL_CHECK: "{{{{ localUrl }}}}"
          PUBLIC_URL_CHECK: "{{{{ publicUrl }}}}"
        route: {{ subdomain: api }}
        ready: {{ tcp: "127.0.0.1:{{{{ port }}}}" }}
"#
            ),
        )
        .unwrap();
    };
    write_cfg(wild_port);

    // 1. Live wildcard preview domain with `RUNTREE_PUBLIC_DOMAIN=preview.example.test` and `RUNTREE_TLS=off`.
    let wild_envs = [
        ("RUNTREE_PUBLIC_DOMAIN", "preview.example.test"),
        ("RUNTREE_TLS", "off"),
    ];
    let dry_wild = cli_json_with_env(
        &repo,
        &state_wild,
        &["start", "web=local", "api=local", "--dry-run"],
        &wild_envs,
        0,
    );
    let web_pub = dry_wild["services"]["web"]["route"]["publicUrl"]
        .as_str()
        .unwrap()
        .to_string();
    let api_pub = dry_wild["services"]["api"]["route"]["publicUrl"]
        .as_str()
        .unwrap()
        .to_string();
    let web_local = dry_wild["services"]["web"]["route"]["localUrl"]
        .as_str()
        .unwrap()
        .to_string();
    let api_local = dry_wild["services"]["api"]["route"]["localUrl"]
        .as_str()
        .unwrap()
        .to_string();
    assert_ne!(web_pub, api_pub);
    for pub_url in [&web_pub, &api_pub] {
        let host = pub_url
            .strip_prefix("https://")
            .unwrap_or_else(|| panic!("expected https:// publicUrl, got {pub_url}"));
        let label = host
            .strip_suffix(".preview.example.test")
            .unwrap_or_else(|| panic!("expected .preview.example.test suffix, got {host}"));
        assert!(
            !label.is_empty() && !label.contains('.'),
            "wildcard preview label must be a single flattened DNS label: {label}"
        );
    }
    assert!(
        web_local.starts_with("http://") && web_local.contains(&format!(":{wild_port}")),
        "localUrl must remain preserved alongside publicUrl: {web_local}"
    );
    assert!(
        api_local.starts_with("http://") && api_local.contains(&format!(":{wild_port}")),
        "localUrl must remain preserved alongside publicUrl: {api_local}"
    );

    let live_wild = cli_json_with_env(
        &repo,
        &state_wild,
        &["start", "web=local", "api=local", "--compact"],
        &wild_envs,
        0,
    );
    let wild_id = live_wild["id"].as_str().unwrap().to_string();
    assert_eq!(live_wild["services"]["web"]["url"], web_pub);
    assert_eq!(live_wild["services"]["api"]["url"], api_pub);

    let web_host = web_pub.strip_prefix("https://").unwrap();
    let api_host = api_pub.strip_prefix("https://").unwrap();

    // Direct `Host: <label>.preview.example.test` routes to each service.
    let direct_web = raw_http_get(wild_port, web_host, "/");
    assert!(direct_web.starts_with("HTTP/1.1 200"), "{direct_web}");
    assert!(direct_web.contains("svc=WEB"), "{direct_web}");
    assert!(direct_web.contains("xfp=https"), "{direct_web}");

    let direct_api = raw_http_get(wild_port, api_host, "/");
    assert!(direct_api.starts_with("HTTP/1.1 200"), "{direct_api}");
    assert!(direct_api.contains("svc=API"), "{direct_api}");

    // `Host: 127.0.0.1` + allowlisted `X-Forwarded-Host: <label>.preview.example.test` routes cleanly,
    // preserves `X-Forwarded-Proto: https`, rewrites eligible `Set-Cookie` to `Domain=preview.example.test`,
    // and skips `__Host-` cookies.
    let xfh_api = raw_http_get_with_headers(
        wild_port,
        "127.0.0.1",
        "/via-gw",
        &[
            ("X-Forwarded-Host", api_host),
            ("X-Forwarded-Proto", "https"),
        ],
    );
    assert!(xfh_api.starts_with("HTTP/1.1 200"), "{xfh_api}");
    assert!(xfh_api.contains("svc=API"), "{xfh_api}");
    assert!(xfh_api.contains("xfp=https"), "{xfh_api}");
    let cookie_lines: Vec<&str> = xfh_api
        .lines()
        .filter(|l| l.to_ascii_lowercase().starts_with("set-cookie:"))
        .collect();
    assert!(
        cookie_lines.iter().any(|l| l.contains("sid=abc123")
            && l.to_ascii_lowercase()
                .contains("domain=preview.example.test")),
        "expected sid cookie rewritten to Domain=preview.example.test: {cookie_lines:?}"
    );
    let host_cookie = cookie_lines
        .iter()
        .find(|l| l.contains("__Host-csrf=xyz789"))
        .expect("missing __Host-csrf cookie");
    assert!(
        !host_cookie.to_ascii_lowercase().contains("domain="),
        "__Host- cookie must NEVER receive Domain attribute: {host_cookie}"
    );

    // Spoofed `Host: 127.0.0.1` + `X-Forwarded-Host: evil.test` is rejected with 403.
    let spoofed = raw_http_get_with_headers(
        wild_port,
        "127.0.0.1",
        "/steal",
        &[("X-Forwarded-Host", "evil.test")],
    );
    assert!(
        spoofed.starts_with("HTTP/1.1 403"),
        "expected 403 Forbidden for untrusted X-Forwarded-Host: {spoofed}"
    );

    cli_json(
        &repo,
        &state_wild,
        &["stop", "--id", &wild_id, "--compact"],
        0,
    );

    // 2. Normal local mode (without `RUNTREE_PUBLIC_DOMAIN` / `RUNTREE_PUBLIC_URL`) completely ignores `X-Forwarded-Host`.
    let local_port = free_port();
    write_cfg(local_port);
    let live_local = cli_json_with_env(
        &repo,
        &state_local,
        &["start", "web=local", "api=local", "--no-tls", "--compact"],
        &[],
        0,
    );
    let local_id = live_local["id"].as_str().unwrap().to_string();
    let local_web_host = live_local["services"]["web"]["url"]
        .as_str()
        .unwrap()
        .strip_prefix("http://")
        .unwrap()
        .to_string();
    let local_api_host = live_local["services"]["api"]["url"]
        .as_str()
        .unwrap()
        .strip_prefix("http://")
        .unwrap()
        .to_string();

    let local_xfh_evil = raw_http_get_with_headers(
        local_port,
        "127.0.0.1",
        "/",
        &[("X-Forwarded-Host", "evil.test")],
    );
    assert!(
        local_xfh_evil.starts_with("HTTP/1.1 200"),
        "normal local mode must ignore X-Forwarded-Host instead of 403: {local_xfh_evil}"
    );
    assert!(
        !local_xfh_evil.contains("evil.test"),
        "ignored X-Forwarded-Host must not be forwarded downstream: {local_xfh_evil}"
    );

    let local_host_wins = raw_http_get_with_headers(
        local_port,
        &local_web_host,
        "/",
        &[(
            "X-Forwarded-Host",
            local_api_host.split(':').next().unwrap(),
        )],
    );
    assert!(
        local_host_wins.starts_with("HTTP/1.1 200") && local_host_wins.contains("svc=WEB"),
        "normal local mode must route strictly by Host, ignoring X-Forwarded-Host: {local_host_wins}"
    );
    cli_json(
        &repo,
        &state_local,
        &["stop", "--id", &local_id, "--compact"],
        0,
    );

    // 3. Optional multi-dot opt-in via `RUNTREE_PUBLIC_URL=https://{host}.preview.example.test`
    //    mints per-service public URLs and routes cleanly.
    let multidot_port = free_port();
    write_cfg(multidot_port);
    let multidot_envs = [
        ("RUNTREE_PUBLIC_URL", "https://{host}.preview.example.test"),
        ("RUNTREE_TLS", "off"),
    ];
    let live_md = cli_json_with_env(
        &repo,
        &state_multidot,
        &["start", "web=local", "api=local", "--compact"],
        &multidot_envs,
        0,
    );
    let md_id = live_md["id"].as_str().unwrap().to_string();
    let md_web_url = live_md["services"]["web"]["url"]
        .as_str()
        .unwrap()
        .to_string();
    let md_api_url = live_md["services"]["api"]["url"]
        .as_str()
        .unwrap()
        .to_string();
    assert_ne!(md_web_url, md_api_url);
    assert!(
        md_web_url.starts_with("https://") && md_web_url.ends_with(".preview.example.test"),
        "unexpected multi-dot web url: {md_web_url}"
    );
    assert!(
        md_api_url.starts_with("https://") && md_api_url.ends_with(".preview.example.test"),
        "unexpected multi-dot api url: {md_api_url}"
    );
    let md_web_host = md_web_url.strip_prefix("https://").unwrap();
    let md_api_host = md_api_url.strip_prefix("https://").unwrap();
    assert!(
        md_api_host
            .strip_suffix(".preview.example.test")
            .unwrap()
            .contains('.'),
        "expected multi-dot hostname prefix for `{{host}}` opt-in: {md_api_host}"
    );

    let md_web_resp = raw_http_get(multidot_port, md_web_host, "/");
    assert!(
        md_web_resp.starts_with("HTTP/1.1 200") && md_web_resp.contains("svc=WEB"),
        "{md_web_resp}"
    );
    let md_api_resp = raw_http_get_with_headers(
        multidot_port,
        "127.0.0.1",
        "/",
        &[("X-Forwarded-Host", md_api_host)],
    );
    assert!(
        md_api_resp.starts_with("HTTP/1.1 200") && md_api_resp.contains("svc=API"),
        "{md_api_resp}"
    );

    cli_json(
        &repo,
        &state_multidot,
        &["stop", "--id", &md_id, "--compact"],
        0,
    );
}
