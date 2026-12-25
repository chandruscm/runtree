mod common;

use common::*;
use serde_json::Value;
use std::fs;
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::Command;
use tempfile::TempDir;

#[test]
fn targeted_commands_use_the_selected_checkouts_config_and_overrides() {
    let tmp = TempDir::new().unwrap();
    let state = tmp.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let repo = tmp.path().join("main");
    fs::create_dir(&repo).unwrap();
    run_git(&repo, &["init", "-b", "main"]);
    run_git(&repo, &["config", "user.email", "dev@example.com"]);
    run_git(&repo, &["config", "user.name", "Dev"]);
    run_git(&repo, &["commit", "--allow-empty", "-m", "fixture"]);
    run_git(
        &repo,
        &["worktree", "add", "-b", "feat/app", "../team's app"],
    );
    let app = tmp.path().join("team's app");
    let config = r#"
version: 1
project: selected
tasks:
  seed: {command: touch prepared}
services:
  api:
    environments:
      dev:
        prepare: [seed]
        command: "echo $SOURCE && sleep 60"
        ready: { command: "test -f prepared" }
presets:
  dev:
    api: dev
defaultPreset: dev
"#;
    fs::write(
        app.join("runtree.yaml"),
        config.replace(
            "        prepare:",
            "        env: { SOURCE: linked }\n        prepare:",
        ),
    )
    .unwrap();
    let run = |args: &[&str], code| cli_json(&repo, &state, args, code);
    assert_eq!(run(&["start"], 3)["error"]["code"], "CONFIG_NOT_FOUND");
    let setup = run(&["wt", "setup", "-w", "feat/app", "api=dev"], 0);
    let next = setup["nextActions"][0].as_str().unwrap();
    let command = format!(
        "{} --dry-run --json",
        next.replacen("runtree", "\"$1\" --state-dir \"$2\"", 1)
    );
    let output = Command::new("/bin/sh")
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .env_remove("RUNTREE_HOME")
        .env("HOME", &state)
        .args(["-c", &command, "sh"])
        .arg(runtree_bin())
        .arg(&state)
        .output()
        .unwrap();
    assert!(output.status.success(), "{next}: {output:?}");
    let preview: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(preview["selections"]["api"], "dev");
    assert!(app.join("prepared").is_file());
    assert!(!repo.join("prepared").exists());
    let start = run(&["start", "-w", "feat-app", "--compact"], 0);
    assert_eq!(preview["id"], start["id"]);
    let id = start["id"].as_str().unwrap();
    let debug = run(&["prompt", "debug", "--id", id], 0);
    assert!(
        debug["prompt"]
            .as_str()
            .unwrap()
            .contains(&format!("verify --id {id} --check"))
    );
    assert_eq!(start["preset"], "dev");
    assert_eq!(start["services"]["api"]["action"], "started");
    let exec = run(
        &[
            "exec", "-w", "feat/app", "-s", "api", "--", "printenv", "SOURCE",
        ],
        0,
    );
    assert_eq!(exec["stdout"], "linked");
    fs::write(repo.join("runtree.yaml"), config.replace("services:\n", "services:\n  worker:\n    environments:\n      dev:\n        command: echo\n        env: { SOURCE: explicit }\n")
        .replace("    api: dev", "    worker: dev")).unwrap();
    assert_eq!(
        run(&["env", "api", "-w", "feat/app"], 0)["variables"]["SOURCE"],
        "linked"
    );
    let explicit = run(
        &[
            "env",
            "worker",
            "-w",
            "feat/app",
            "--config",
            "runtree.yaml",
        ],
        0,
    );
    assert_eq!(explicit["variables"]["SOURCE"], "explicit");
    fs::write(repo.join("runtree.yaml"), "invalid: [").unwrap();
    assert_eq!(
        run(&["restart", "api", "-w", "feat/app"], 0)["services"]["api"]["action"],
        "restarted"
    );
    let logs = run(&["logs", "api", "-w", "feat/app"], 0);
    assert!(logs.to_string().contains("linked"));
    run(&["stop", "-w", "feat/app"], 0);
}

#[test]
fn repository_workspace_discovers_distinct_linked_configs_from_unconfigured_main() {
    let tmp = TempDir::new().unwrap();
    let state = tmp.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let repo = tmp.path().join("main");
    fs::create_dir(&repo).unwrap();
    run_git(&repo, &["init", "-b", "main"]);
    run_git(&repo, &["config", "user.email", "dev@example.com"]);
    run_git(&repo, &["config", "user.name", "Dev"]);
    run_git(&repo, &["commit", "--allow-empty", "-m", "fixture"]);
    let run = |args: &[&str], code| cli_json(&repo, &state, args, code);
    assert_eq!(run(&[], 3)["error"]["code"], "CONFIG_NOT_FOUND");
    for (branch, svc, env) in [("alpha", "web", "local"), ("beta", "api", "dev")] {
        run_git(
            &repo,
            &["worktree", "add", "-b", branch, &format!("../{branch}")],
        );
        let path = tmp.path().join(branch);
        fs::write(
            path.join("runtree.yml"),
            format!(
                r#"
version: 1
project: {branch}
services:
  {svc}:
    environments:
      {env}:
        command: "sleep 60"
        links: {{ app: 'https://{branch}.example.test' }}
presets:
  {env}:
    {svc}: {env}
defaultPreset: {env}
"#
            ),
        )
        .unwrap();
    }
    let cold = run(&[], 0);
    let groups = cold["worktrees"].as_array().unwrap();
    assert_eq!(groups.len(), 3);
    assert_eq!(groups[0]["configError"]["code"], "CONFIG_NOT_FOUND");
    assert_eq!(groups[1]["availablePresets"][0], "local");
    assert_eq!(
        groups[2]["deployments"][0]["services"]["api"]["links"][0]["url"],
        "https://beta.example.test"
    );
    let empty = run(&["status", "--compact", "--active"], 0);
    assert_eq!(empty["deployments"], serde_json::json!([]));
    run(&["start", "-w", "beta"], 0);
    let one = run(&["status", "--compact", "--active"], 0);
    assert_eq!(one["deployments"][0]["project"], "beta");
    assert!(one["deployments"][0]["services"]["api"]["pid"].is_number());
    assert_eq!(run(&[], 0)["project"], "beta");
    run(&["start", "-w", "alpha"], 0);
    run_git(&repo, &["worktree", "add", "-b", "broken", "../broken"]);
    fs::write(tmp.path().join("broken/runtree.yaml"), "invalid: [").unwrap();
    let live = run(&["status", "--active"], 0);
    assert_eq!(live["activeDeploymentCount"], 2);
    assert_eq!(live["worktrees"][0]["project"], "alpha");
    assert_eq!(live["worktrees"][1]["project"], "beta");
    assert!(run(&["status", "--compact"], 0)["worktreeIssues"]["broken"].is_string());
    run(&["status", "-w", "broken"], 2);
    let beta = tmp.path().join("beta/runtree.yml");
    let saved = fs::read(&beta).unwrap();
    fs::remove_file(&beta).unwrap();
    let active = run(&["status", "--active"], 0);
    assert_eq!(active["activeDeploymentCount"], 2);
    run(&["stop", "--all"], 0);
    assert_eq!(run(&["daemon", "status"], 0)["daemon"]["paneCount"], 0);
    fs::write(beta, saved).unwrap();
    run(&["stop", "--all"], 0);
    assert_eq!(run(&["daemon", "status"], 0)["daemon"]["paneCount"], 0);
    run_git(&repo, &["worktree", "remove", "--force", "../alpha"]);
    assert_eq!(run(&[], 0)["project"], "beta");
    fs::remove_dir_all(tmp.path().join("beta")).unwrap();
    run(&["status"], 2);
    assert!(!repo.join("runtree.yaml").exists());
}

#[test]
fn hydration_previews_match_scoped_env_files_and_explain_install_decisions() {
    let tmp = TempDir::new().unwrap();
    let state = tmp.path().join("state");
    let repo = tmp.path().join("repo");
    fs::create_dir_all(repo.join("api")).unwrap();
    run_git(&repo, &["init", "-b", "main"]);
    run_git(&repo, &["config", "user.email", "dev@example.com"]);
    run_git(&repo, &["config", "user.name", "Dev"]);
    fs::write(repo.join("api/lock"), "v1").unwrap();
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: preview
worktree:
  copy: [api/.env]
  clone: [api/deps]
tasks:
  install: {check: test -f installed, command: touch installed}
services:
  api:
    environments:
      local:
        prepare: [install]
        dir: api
        command: sleep 10
        envFiles: [{path: .env, required: true}]
        secrets: [API_SECRET]
        env: { LABEL: "${BUILD_LABEL:?required}" }
      both:
        prepare: [install]
        dir: api
        command: sleep 10
        envFiles: [{path: .env, required: true}]
        env: { LABEL: "${BUILD_LABEL:?required}" }
  ui:
    environments:
      both:
        dir: ui
        command: sleep 10
        envFiles: [{path: .env, required: true}]
presets:
  local:
    api: local
  both:
    api: both
    ui: both
defaultPreset: local
"#,
    )
    .unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "fixture"]);
    run_git(&repo, &["worktree", "add", "-b", "linked", "../linked"]);
    let linked = tmp.path().join("linked");
    fs::write(
        repo.join("api/.env"),
        "BUILD_LABEL=from-main\nAPI_SECRET=hidden-preview\n",
    )
    .unwrap();
    fs::create_dir(repo.join("api/deps")).unwrap();
    let run = |args: &[&str], code| cli_json(&linked, &state, args, code);
    let plan = || run(&["wt", "setup", "api=local", "--dry-run"], 0);
    fs::create_dir(linked.join("api/deps")).unwrap();
    let dry = run(&["start", "--dry-run"], 0);
    assert_eq!(dry["validation"]["status"], "deferred");
    assert_eq!(dry["validation"]["pendingEnvFiles"][0], "api/.env");
    assert_eq!(dry["services"]["api"]["env"]["LABEL"], "from-main");
    assert!(!dry.to_string().contains("hidden-preview"));
    assert_eq!(dry["prepare"][0]["check"], "unevaluated");
    let both = run(&["start", "-p", "both", "--dry-run"], 2);
    assert_eq!(both["error"]["code"], "REQUIRED_ENV_FILE_MISSING");
    assert_eq!(
        both["error"]["details"]["validation"]["unverifiedEnvFiles"][0],
        "ui/.env"
    );
    let tolerant = run(
        &["start", "-p", "both", "--dry-run", "--allow-missing-env"],
        0,
    );
    assert_eq!(tolerant["validation"]["status"], "unverified");
    let skipped = run(&["start", "--dry-run", "--no-setup", "--no-tasks"], 2);
    assert_eq!(
        skipped["error"]["details"]["validation"]["status"],
        "missing"
    );
    assert!(!linked.join("api/.env").exists() && !linked.join("installed").exists());
    run(&["wt", "setup", "api=local"], 0);
    assert!(linked.join("installed").exists());
    let clean_dry = run(&["start", "--dry-run"], 0);
    assert_eq!(clean_dry["validation"]["status"], "complete");
    assert!(clean_dry["validation"].get("pendingEnvFiles").is_none());
    assert!(
        clean_dry["validation"]["validated"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "envFiles")
    );
    let fresh = plan();
    assert_eq!(fresh["prepare"][0]["check"], "unevaluated");
}

#[test]
fn end_to_end_worktree_db_isolation_named_tcp_ports_hooks_and_foreground_mode() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    run_git(&repo, &["init", "-b", "main"]);
    run_git(&repo, &["config", "user.email", "dev@example.com"]);
    run_git(&repo, &["config", "user.name", "Dev"]);

    let hook_log = tmp.path().join("hooks.log");
    let sock = tmp.path().join("daemon.sock");
    let _daemon_guard = DaemonGuard::for_socket(&sock);
    let home = tmp.path().join("runtree-home");
    fs::create_dir_all(&home).unwrap();

    // Minimal TCP mock DB server binding the dynamically allocated named port
    fs::write(
        repo.join("tcp_db.py"),
        r#"
import os, socket, sys
port = int(sys.argv[1])
s = socket.socket()
s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
s.bind(("127.0.0.1", port))
s.listen(5)
print(f"DB_READY_PORT={port}", flush=True)
while True:
    conn, _ = s.accept()
    conn.close()
"#,
    )
    .unwrap();

    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"
version: 1
project: isoapp
routing:
  enabled: false
worktree:
  preRemove:
    - "echo REMOVE:{{{{ worktree.slug }}}}:{{{{ worktree.dbSlug }}}}:{{{{ worktree.slot }}}} >> '{}'"
services:
  pgmock:
    environments:
      local:
        command: "python3 tcp_db.py {{{{ ports.db }}}}"
        ports: [db]
        ready:
          tcp: "127.0.0.1:{{{{ ports.db }}}}"
          timeout: 15s
  worker:
    environments:
      local:
        command: "sh -c 'echo WORKER_DB=$DATABASE_URL && sleep 30'"
        dependsOn: [pgmock]
        env:
          DATABASE_URL: "postgresql://pg:pg@127.0.0.1:{{{{ services.pgmock.ports.db }}}}/{{{{ project }}}}_{{{{ worktree.dbSlug }}}}"
presets:
  local:
    pgmock: local
    worker: local
defaultPreset: local
"#,
            hook_log.display()
        ),
    )
    .unwrap();

    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "init"]);

    // Create worktree and exercise the removal hook below.
    let wt_new = runtree_cmd(&tmp.path().join("test-home"))
        .args(["wt", "new", "feat/auth-db", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &home)
        .output()
        .unwrap();
    assert!(
        wt_new.status.success(),
        "wt new failed: stdout={} stderr={}",
        String::from_utf8_lossy(&wt_new.stdout),
        String::from_utf8_lossy(&wt_new.stderr)
    );

    // 2. Start `feat-auth-db` in `--foreground` mode, verify live TCP port in `runtree env`,
    //    verify `[pgmock]` and `[worker]` logs stream, then stop cleanly via SIGTERM!
    use std::io::BufRead as _;
    use std::process::Stdio;
    let mut raw_fg = runtree_cmd(&tmp.path().join("test-home"))
        .args(["start", "--foreground", "-w", "feat-auth-db", "-p", "local"])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &home)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let fg_stdout_pipe = raw_fg.stdout.take().unwrap();
    let fg_child = ChildGuard::new(raw_fg);
    let fg_captured = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let fg_captured_bg = std::sync::Arc::clone(&fg_captured);
    let fg_reader = std::thread::spawn(move || {
        let mut reader = std::io::BufReader::new(fg_stdout_pipe);
        let mut line = String::new();
        while reader.read_line(&mut line).unwrap_or(0) > 0 {
            fg_captured_bg.lock().unwrap().push_str(&line);
            line.clear();
        }
    });

    let mut live_db_port: Option<String> = None;
    for _ in 0..40 {
        std::thread::sleep(std::time::Duration::from_millis(200));
        let env_out = runtree_cmd(&tmp.path().join("test-home"))
            .args([
                "env",
                "worker",
                "-w",
                "feat-auth-db",
                "-p",
                "local",
                "--json",
            ])
            .current_dir(&repo)
            .env("RUNTREE_HOME", &home)
            .env("RUNTREE_DAEMON_SOCKET", &sock)
            .output()
            .unwrap();
        if env_out.status.success()
            && let Ok(v) = serde_json::from_slice::<Value>(&env_out.stdout)
            && let Some(p) = v["variables"]["RUNTREE_PORT_PGMOCK_DB"].as_str()
            && p.chars().all(|c| c.is_ascii_digit())
            && !p.is_empty()
        {
            assert_eq!(
                v["variables"]["DATABASE_URL"],
                format!("postgresql://pg:pg@127.0.0.1:{p}/isoapp_feat_auth_db")
            );
            live_db_port = Some(p.to_string());
            break;
        }
    }
    let live_port = live_db_port.expect("expected live allocated TCP port for pgmock");

    let expected_pg = format!("DB_READY_PORT={live_port}");
    let expected_worker =
        format!("WORKER_DB=postgresql://pg:pg@127.0.0.1:{live_port}/isoapp_feat_auth_db");
    for _ in 0..75 {
        let seen = fg_captured.lock().unwrap().clone();
        if seen.contains(&expected_pg) && seen.contains(&expected_worker) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    let _ = Command::new("kill")
        .args(["-TERM", &fg_child.id().to_string()])
        .status();
    let fg_out = fg_child.take().wait_with_output().unwrap();
    let _ = fg_reader.join();
    let fg_stdout = fg_captured.lock().unwrap().clone();
    assert!(
        fg_out.status.success(),
        "foreground SIGTERM should exit 0, got {:?}: stdout={} stderr={}",
        fg_out.status.code(),
        fg_stdout,
        String::from_utf8_lossy(&fg_out.stderr)
    );
    assert!(
        fg_stdout.contains(&expected_pg),
        "foreground stdout missing pgmock log: {fg_stdout}"
    );
    assert!(
        fg_stdout.contains(&expected_worker),
        "foreground stdout missing worker log: {fg_stdout}"
    );

    // 3. Remove worktree `feat-auth-db` -> verifies templated `preRemove` cleanup hook runs!
    let wt_rm = runtree_cmd(&tmp.path().join("test-home"))
        .args(["wt", "rm", "feat-auth-db", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &home)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output()
        .unwrap();
    assert!(
        wt_rm.status.success(),
        "wt rm failed: stdout={} stderr={}",
        String::from_utf8_lossy(&wt_rm.stdout),
        String::from_utf8_lossy(&wt_rm.stderr)
    );
    let log_after_rm = fs::read_to_string(&hook_log).unwrap();
    assert!(
        log_after_rm.contains("REMOVE:feat-auth-db:feat_auth_db:1"),
        "expected templated preRemove output, got: {log_after_rm}"
    );

    // 4. Clean daemon shutdown
    let daemon_stop = runtree_cmd(&tmp.path().join("test-home"))
        .args(["daemon", "stop", "--json"])
        .env("RUNTREE_HOME", &home)
        .env("RUNTREE_DAEMON_SOCKET", &sock)
        .output()
        .unwrap();
    assert!(daemon_stop.status.success());
}

#[test]
fn doctor_checks_only_effective_routes_and_never_skips_for_managed_services() {
    let repo = TempDir::new().unwrap();
    let state = repo.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let occupied = TcpListener::bind("127.0.0.1:0").unwrap();
    let proxy = occupied.local_addr().unwrap().port();
    let port = free_port();
    install_loopback_server(repo.path());
    fs::write(
        repo.path().join("runtree.yaml"),
        format!(
            r#"
version: 1
project: diagnostic
routing: {{ port: {proxy}, https: true }}
prerequisites:
  gated: {{ file: absent, skipIfReused: shared }}
services:
  shared:
    environments:
      local:
        scope: repository
        command: python3 loopback.py {port}
        reuseExternal: {{ port: {port}, matchCwd: false }}
        ready: {{ tcp: "127.0.0.1:{port}" }}
  web:
    environments:
      other: {{ command: "sleep 30", route: true }}
presets:
  local:
    shared: local
  other:
    web: other
defaultPreset: local
"#
        ),
    )
    .unwrap();
    cli_json(repo.path(), &state, &["start"], 0);
    let doc = cli_json(repo.path(), &state, &["doctor", "--services"], 1);
    assert_eq!(doc["checks"]["routingProxy"]["checked"], false);
    assert!(doc["checks"]["tls"].is_null());
    assert_eq!(doc["checks"]["prerequisites"][0]["ok"], false);
}

#[test]
fn compact_doctor_distinguishes_configuration_inputs_and_scoped_prerequisites() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    let state = repo.join("state");
    let doctor = |exit| cli_json(repo, &state, &["doctor", "--services", "--compact"], exit);
    let path = repo.join("runtree.yaml");
    fs::write(&path, "services: [").unwrap();
    assert_eq!(doctor(1)["failures"][0]["code"], "CONFIG_PARSE_ERROR");
    fs::write(
        &path,
        r#"
version: 1
project: checks
services:
  datastore:
    environments:
      test:
        exports: {region: local}
        envFiles: [{path: .env.test, required: true}]
        prerequisites:
          session:
            description: Sign in required
            command: "test -e authenticated"
            hint: "example login"
          tooling:
            file: optional-tool
            required: false
      remote:
        url: https://example.test
        prerequisites:
          unrelated: {command: "touch unexpected"}
presets: {dev: {datastore: test}, other: {datastore: remote}}
defaultPreset: dev
"#,
    )
    .unwrap();
    let missing = doctor(1);
    assert_eq!(missing["failures"][0]["code"], "REQUIRED_ENV_FILE_MISSING");
    assert!(
        missing["failures"][0]["hint"]
            .as_str()
            .unwrap()
            .contains(".env.test")
    );
    fs::write(repo.join(".env.test"), "TOKEN=never-return-this").unwrap();
    let failed = doctor(1);
    assert_eq!(failed["validPresets"], 2);
    assert_eq!(failed["ok"], false);
    assert_eq!(failed["failures"][0]["selection"], "datastore=test");
    assert_eq!(failed["failures"][0]["check"], "datastore.session");
    assert_eq!(failed["nextActions"][0], "example login");
    assert!(!failed.to_string().contains("never-return-this"));
    fs::write(repo.join("authenticated"), "").unwrap();
    let healthy = doctor(0);
    assert_eq!(healthy["ok"], true);
    assert_eq!(healthy["failures"], serde_json::json!([]));
    assert_eq!(healthy["warnings"][0]["check"], "datastore.tooling");
    assert!(healthy.get("checks").is_none());
    assert!(!repo.join("unexpected").exists());
}

#[test]
fn service_script_path_is_relative_to_the_service_directory() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let state = root.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let script = root.join("nested/scripts/run preview");
    fs::create_dir_all(script.parent().unwrap()).unwrap();
    fs::write(
        &script,
        "#!/bin/sh\nprintf '%s' \"$1\" > observed\nexec sleep 30\n",
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(
        root.join("runtree.yaml"),
        r#"
version: 1
project: sample
services:
  app:
    environments:
      local:
        dir: nested
        command: '"scripts/run preview" "two words"'
        ready: {command: "test -s observed", timeout: 3s}
"#,
    )
    .unwrap();
    cli_json(
        root,
        &state,
        &["doctor", "--services", "--select", "app=local"],
        0,
    );
    let live = cli_json(root, &state, &["start", "app=local"], 0);
    assert_eq!(
        fs::read_to_string(root.join("nested/observed")).unwrap(),
        "two words"
    );
    cli_json(
        root,
        &state,
        &["stop", "--id", live["id"].as_str().unwrap()],
        0,
    );
}

#[test]
fn doctor_explains_pending_preparation_without_running_it() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    run_git(root, &["init", "-q"]);
    let state = root.join("state");
    fs::write(
        root.join("runtree.yaml"),
        r#"
version: 1
project: sample
tasks:
  assemble: {command: "touch runner && chmod +x runner"}
services:
  app:
    environments:
      local: {command: "./runner", prepare: [assemble], dependsOn: [data]}
  data:
    environments:
      remote: {exports: {value: example}}
"#,
    )
    .unwrap();
    let args = [
        "doctor",
        "--services",
        "--select",
        "app=local",
        "--select",
        "data=remote",
        "--compact",
    ];
    let before = cli_json(root, &state, &args, 1);
    let failure = &before["failures"][0];
    assert_eq!(failure["code"], "SERVICE_PREFLIGHT");
    let hint = failure["hint"].as_str().unwrap();
    assert!(hint.contains("assemble") && hint.contains("runtree wt setup"));
    assert!(hint.contains("app=local") && hint.contains("data=remote"));
    assert!(!root.join("runner").exists());
    cli_json(
        root,
        &state,
        &["wt", "setup", "app=local", "data=remote"],
        0,
    );
    assert!(root.join("runner").exists());
    assert_eq!(cli_json(root, &state, &args, 0)["ok"], true);
}

#[test]
fn doctor_inspects_the_actual_runner_and_leaves_shell_scripts_opaque() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let state = root.join("state");
    fs::create_dir(root.join("tools")).unwrap();
    let tool = root.join("tools/runner");
    fs::write(&tool, "#!/bin/sh\ntouch ../ran\n").unwrap();
    fs::set_permissions(&tool, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(
        root.join("runtree.yaml"),
        r#"version: 1
project: inspection
services:
  app:
    environments:
      local:
        command: |
          if touch ran; then
            ./missing
          fi
          exec ./serve
  jobs:
    environments:
      local:
        command: ./unused
        splits: [{name: worker, dir: tools, command: ./runner, run: true}]
"#,
    )
    .unwrap();
    let result = cli_json(
        root,
        &state,
        &["doctor", "--services", "--select", "app=local,jobs=local"],
        0,
    );
    let checks = result["checks"]["services"].as_array().unwrap();
    let check = |id: &str| checks.iter().find(|s| s["service"] == id).unwrap();
    assert_eq!(check("app")["binary"], "/bin/sh");
    assert!(
        check("app")["hint"]
            .as_str()
            .unwrap()
            .contains("interpreter only")
    );
    assert_eq!(check("jobs")["binary"], "./runner");
    assert!(!root.join("ran").exists());
}

#[test]
fn doctor_services_checks_paths_without_running_tools() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let fake_bin = tmp.path().join("fake-bin");
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&fake_bin).unwrap();

    let broken_pnpm = fake_bin.join("pnpm");
    fs::write(
        &broken_pnpm,
        "#!/bin/sh\necho 'Error: Cannot find module corepack (MODULE_NOT_FOUND)' >&2\nexit 1\n",
    )
    .unwrap();
    fs::set_permissions(&broken_pnpm, fs::Permissions::from_mode(0o755)).unwrap();

    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: preflight-demo
routing:
  enabled: false
services:
  good:
    environments:
      local:
        command: "sh -c 'sleep 10'"
  broken:
    environments:
      local:
        command: "pnpm dev"
  missing:
    environments:
      local:
        command: "definitely-not-installed-bin-9999 serve"
presets:
  local:
    good: local
    broken: local
    missing: local
defaultPreset: local
"#,
    )
    .unwrap();

    let custom_path = format!(
        "{}:{}",
        fake_bin.display(),
        std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".into())
    );
    let doc_out = runtree_cmd(&tmp.path().join("test-home"))
        .args(["doctor", "--services", "--json"])
        .current_dir(&repo)
        .env("PATH", &custom_path)
        .output()
        .unwrap();
    // Only the missing executable fails; the installed executable must not run.
    assert!(!doc_out.status.success());
    let doc_json: Value = serde_json::from_slice(&doc_out.stdout).unwrap();
    assert_eq!(doc_json["healthy"], false);
    let svcs = doc_json["checks"]["services"].as_array().unwrap();
    assert_eq!(svcs.len(), 3);

    let good = svcs.iter().find(|s| s["service"] == "good").unwrap();
    assert_eq!(good["ok"], true);

    let broken = svcs.iter().find(|s| s["service"] == "broken").unwrap();
    assert_eq!(broken["ok"], true);
    assert!(broken.get("version").is_none());

    let missing = svcs.iter().find(|s| s["service"] == "missing").unwrap();
    assert_eq!(missing["ok"], false);
    assert!(
        missing["error"].as_str().unwrap().contains("not found"),
        "expected not found in missing error: {missing}"
    );
}

#[test]
fn e2e_v8_doctor_ok_parity_allow_missing_env_env_exclude_lints_and_post_verify() {
    let tmp = TempDir::new().unwrap();
    // 1. `--help` top lines surface `runtree docs`
    let help_out = runtree_cmd(&tmp.path().join("test-home"))
        .arg("--help")
        .output()
        .unwrap();
    assert!(help_out.status.success());
    let help_head: String = String::from_utf8_lossy(&help_out.stdout)
        .lines()
        .take(5)
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        help_head.contains("runtree docs"),
        "expected `runtree docs` discoverable at top of --help, got:\n{help_head}"
    );

    let repo = tmp.path().join("v8repo");
    let state_dir = tmp.path().join("state");
    let _daemon_guard = DaemonGuard::for_state_dir(&state_dir);
    fs::create_dir_all(&repo).unwrap();
    run_git(&repo, &["init", "-b", "main"]);
    run_git(&repo, &["config", "user.email", "dev@example.com"]);
    run_git(&repo, &["config", "user.name", "Dev"]);

    fs::write(
        repo.join(".env"),
        "DATABASE_URL=postgresql://local/app\nPOSTGRES_PASSWORD=localpw\nSHARED_PUBLIC=hello\n",
    )
    .unwrap();

    fs::write(
        repo.join("api.py"),
        r#"import http.server, json, os, socketserver
port = int(os.environ['PORT'])
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.send_header('content-type', 'application/json')
        self.end_headers()
        self.wfile.write(b'{"status":"ok"}')
    def do_POST(self):
        n = int(self.headers.get('content-length', '0'))
        raw = self.rfile.read(n).decode('utf-8') if n else ''
        data = json.loads(raw) if raw else {}
        out = json.dumps({"ok": True, "workspaceId": "ws-live-123", "echo": data.get("action")}).encode()
        self.send_response(200)
        self.send_header('content-type', 'application/json')
        self.end_headers()
        self.wfile.write(out)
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
project: v8e2e
routing:
  enabled: true
  tld: localhost
  port: {proxy_port}
services:
  api:
    environments:
      local:
        envFiles: [.env]
        command: "python3 api.py"
        route: true
        env:
          DATABASE_URL: "postgresql://127.0.0.1:5432/v8_{{{{ worktree.dbSlug }}}}"
        ready:
          http: "{{{{ internalUrl }}}}/health"
          json: {{ status: "ok" }}
          timeout: 15s
      staging:
        confirm: true
        envFiles: [.env, {{"path": ".env.staging", "required": true}}]
        command: "python3 api.py"
        route: true
        env:
          DATABASE_URL: "${{STAGING_DB_URL:?Set STAGING_DB_URL in .env.staging}}"
        ready:
          http: "{{{{ internalUrl }}}}/health"
          json: {{ status: "ok" }}
          timeout: 15s
  web:
    environments:
      local:
        envFiles: [.env]
        command: "python3 -c 'import time; time.sleep(60)'"
        envExclude:
          - DATABASE_URL
          - POSTGRES_*
      staging:
        confirm: true
        envFiles: [.env, {{"path": ".env.staging", "required": true}}]
        command: "python3 -c 'import time; time.sleep(60)'"
        envExclude:
          - DATABASE_URL
          - POSTGRES_*
tasks:
  bad-double-dollar:
    interpolate: false
    command: "echo '$${{SHOULD_WARN}}'"
verify:
  post-workspace:
    http: "{{{{ services.api.url }}}}/workspace"
    method: POST
    body:
      action: "check-{{{{ project }}}}"
    status: 200
    json:
      workspaceId: {{ "$exists": true, "$nonEmpty": true }}
      echo: {{ "$contains": "v8e2e", "$ne": "wrong" }}
presets:
  local:
    api: local
    web: local
  staging:
    api: staging
    web: staging
defaultPreset: local
"#
    );
    fs::write(repo.join("runtree.yaml"), yaml).unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "init"]);

    // 2. `doctor -p staging --json` exits unsuccessfully and reports `"ok": false`.
    let doc_stg = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "doctor",
            "-p",
            "staging",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(!doc_stg.status.success());
    let doc_stg_v: Value = serde_json::from_slice(&doc_stg.stdout).unwrap();
    assert_eq!(
        doc_stg_v["ok"], false,
        "unhealthy doctor must emit ok:false: {doc_stg_v}"
    );
    assert_eq!(doc_stg_v["healthy"], false);

    // 3. `doctor --services --json` (default local) reports `configWarnings` for `$${` inside `interpolate: false`
    //    AND `services[].status == "ok"`
    let doc_local = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "doctor",
            "--services",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(
        doc_local.status.success(),
        "doctor local failed: {}",
        String::from_utf8_lossy(&doc_local.stdout)
    );
    let doc_local_v: Value = serde_json::from_slice(&doc_local.stdout).unwrap();
    assert_eq!(doc_local_v["ok"], true);
    assert_eq!(doc_local_v["healthy"], true);
    assert!(
        doc_local_v["checks"]["configWarnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w.as_str().unwrap_or("").contains("bad-double-dollar")),
        "expected configWarnings in doctor: {doc_local_v}"
    );
    assert_eq!(doc_local_v["checks"]["services"][0]["status"], "ok");

    // 4. `start -p staging --allow-missing-env` requires `--dry-run`.
    let bad_flag = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "start",
            "-p",
            "staging",
            "--allow-missing-env",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert_eq!(bad_flag.status.code(), Some(2));

    // 5. `start -p staging --dry-run --allow-missing-env --compact --json` succeeds without `.env.staging`,
    //    reports missingRequiredEnvFiles/Vars, shadowing warning, `web` envExclude, and `--yes` in `nextActions`!
    let dry_stg = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "start",
            "-p",
            "staging",
            "--dry-run",
            "--allow-missing-env",
            "--compact",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(
        dry_stg.status.success(),
        "staging dry-run --allow-missing-env failed: {}",
        String::from_utf8_lossy(&dry_stg.stdout)
    );
    let dry_stg_v: Value = serde_json::from_slice(&dry_stg.stdout).unwrap();
    assert_eq!(
        dry_stg_v["missingRequiredEnvFiles"],
        serde_json::json!([".env.staging"])
    );
    assert_eq!(
        dry_stg_v["missingRequiredEnvVars"],
        serde_json::json!(["STAGING_DB_URL"])
    );
    assert!(dry_stg_v.get("envWarnings").is_none());
    assert!(
        dry_stg_v["nextActions"][0]
            .as_str()
            .unwrap_or("")
            .contains("--yes"),
        "confirm:true dry-run nextActions should include --yes: {dry_stg_v}"
    );
    let full = cli_json(
        &repo,
        &state_dir,
        &["start", "-p", "staging", "--dry-run", "--allow-missing-env"],
        0,
    );
    let web_svc = &full["services"]["web"];
    assert!(web_svc["env"].is_object());
    assert!(
        web_svc["env"].get("DATABASE_URL").is_none(),
        "envExclude must strip DATABASE_URL from web: {web_svc}"
    );

    // 6. Live `start -p local --json`: executes `verify.post-workspace` (POST + JSON body + `$exists`/`$nonEmpty`/`$contains`/`$ne`).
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
        "v8 live start failed: stdout={} stderr={}",
        String::from_utf8_lossy(&start_ok.stdout),
        String::from_utf8_lossy(&start_ok.stderr)
    );
    let start_v: Value = serde_json::from_slice(&start_ok.stdout).unwrap();
    assert_eq!(start_v["verifyResults"][0]["id"], "post-workspace");
    assert_eq!(start_v["verifyResults"][0]["ok"], true);

    // 7. Clean shutdown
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
fn external_worktree_lazy_auto_hydration_wt_setup_and_wt_local_init_doctor() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state_dir = tmp.path().join("state");
    fs::create_dir_all(repo.join("backend")).unwrap();
    let _guard = DaemonGuard::for_state_dir(&state_dir);

    run_git(&repo, &["init", "-b", "main"]);
    run_git(&repo, &["config", "user.email", "dev@example.com"]);
    run_git(&repo, &["config", "user.name", "Dev"]);

    fs::write(
        repo.join(".gitignore"),
        ".env\nbackend/.env\nhydrated.marker\n",
    )
    .unwrap();
    fs::write(repo.join("backend/keep.txt"), "ok\n").unwrap();
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: hydapp
routing:
  enabled: false
worktree:
  copy:
    - .env
    - backend/.env
tasks:
  seed:
    command: "echo PIN=$COREPACK_ENABLE_AUTO_PIN MAIN=$RUNTREE_MAIN_PATH SLUG={{ worktree.slug }} > hydrated.marker"
services:
  app:
    environments:
      local:
        prepare: [seed]
        envFiles: [.env, backend/.env]
        command: "sh -c 'echo HYD_BOOT MAIN_VAL=$MAIN_FLAG BACKEND=$BACKEND_FLAG && sleep 30'"
presets:
  local:
    app: local
defaultPreset: local
"#,
    )
    .unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "init"]);

    // Gitignored env files exist ONLY in `main`
    fs::write(repo.join(".env"), "MAIN_FLAG=hydrated_ok_42\n").unwrap();
    fs::write(repo.join("backend/.env"), "BACKEND_FLAG=ready_7\n").unwrap();

    // 1. Create an external linked worktree via plain `git worktree add` (NOT `runtree wt new`)
    let ext_wt = tmp.path().join("feat-external");
    run_git(
        &repo,
        &[
            "worktree",
            "add",
            "-b",
            "feat/external",
            ext_wt.to_str().unwrap(),
        ],
    );
    assert!(!ext_wt.join(".env").exists());
    assert!(!ext_wt.join("backend/.env").exists());

    // 2. `start --dry-run --json` previews hydration without mutating disk
    let dry_out = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "start",
            "--dry-run",
            "--json",
        ])
        .current_dir(&ext_wt)
        .output()
        .unwrap();
    assert!(dry_out.status.success());
    let dry_json: Value = serde_json::from_slice(&dry_out.stdout).unwrap();
    assert_eq!(dry_json["worktreeSetup"]["status"], "dry-run");
    assert_eq!(dry_json["worktreeSetup"]["hydrated"], false);
    assert_eq!(
        dry_json["worktreeSetup"]["wouldCopy"],
        serde_json::json!([".env", "backend/.env"])
    );
    assert!(!ext_wt.join(".env").exists(), "dry-run must not copy files");

    // 3. First `runtree start` auto-hydrates BEFORE resolving `.env` files!
    let start_out = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "start",
            "--json",
        ])
        .current_dir(&ext_wt)
        .output()
        .unwrap();
    assert!(
        start_out.status.success(),
        "lazy start failed: stdout={} stderr={}",
        String::from_utf8_lossy(&start_out.stdout),
        String::from_utf8_lossy(&start_out.stderr)
    );
    let start_json: Value = serde_json::from_slice(&start_out.stdout).unwrap();
    assert_eq!(start_json["worktreeSetup"]["status"], "hydrated");
    assert_eq!(
        start_json["worktreeSetup"]["copied"],
        serde_json::json!([".env", "backend/.env"])
    );

    // An ordinary shell hook gets no package manager defaults.
    let marker = fs::read_to_string(ext_wt.join("hydrated.marker")).unwrap();
    assert!(
        marker.contains(&format!(
            "PIN={} ",
            std::env::var("COREPACK_ENABLE_AUTO_PIN").unwrap_or_default()
        )) && marker.contains("SLUG=feat-external"),
        "unexpected task marker: {marker}"
    );
    // Verify out-of-tree stamp leaves zero untracked stamp files in `git status`
    let git_status = Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(&ext_wt)
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&git_status.stdout)
            .trim()
            .is_empty(),
        "worktree hydration must not leave untracked repo files: {}",
        String::from_utf8_lossy(&git_status.stdout)
    );

    // Verify service received env vars from the freshly copied `.env` & `backend/.env`!
    std::thread::sleep(std::time::Duration::from_millis(250));
    let logs_out = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "logs",
            "app",
            "--plain",
        ])
        .current_dir(&ext_wt)
        .output()
        .unwrap();
    assert!(logs_out.status.success());
    let logs_txt = String::from_utf8_lossy(&logs_out.stdout);
    assert!(
        logs_txt.contains("HYD_BOOT MAIN_VAL=hydrated_ok_42 BACKEND=ready_7"),
        "service should see lazily copied .env values: {logs_txt}"
    );

    // Existing destinations are preserved.
    let setup_hit = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "wt",
            "setup",
            "--json",
        ])
        .current_dir(&ext_wt)
        .output()
        .unwrap();
    assert!(setup_hit.status.success());
    let setup_hit_json: Value = serde_json::from_slice(&setup_hit.stdout).unwrap();
    assert_eq!(setup_hit_json["status"], "already-hydrated");

    // 5. Local edit to `.env` is preserved unless `--force` is passed
    fs::write(ext_wt.join(".env"), "MAIN_FLAG=local_override\n").unwrap();
    let skip_copy = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "wt",
            "setup",
            "--only",
            "copy",
            "--json",
        ])
        .current_dir(&ext_wt)
        .output()
        .unwrap();
    assert!(skip_copy.status.success());
    let skip_json: Value = serde_json::from_slice(&skip_copy.stdout).unwrap();
    assert!(
        skip_json["skippedExisting"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == ".env"),
        "existing .env should be skipped without --force: {skip_json}"
    );
    assert_eq!(
        fs::read_to_string(ext_wt.join(".env")).unwrap(),
        "MAIN_FLAG=local_override\n"
    );

    let force_copy = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "wt",
            "setup",
            "--only",
            "copy",
            "--force",
            "--json",
        ])
        .current_dir(&ext_wt)
        .output()
        .unwrap();
    assert!(force_copy.status.success());
    assert_eq!(
        fs::read_to_string(ext_wt.join(".env")).unwrap(),
        "MAIN_FLAG=hydrated_ok_42\n"
    );

    // 6. Worktree-local `init --agents-only` and `doctor` write & check inside `ext_wt` (NOT `main`!)
    let init_wt = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "init",
            "--agents-only",
            "--force",
            "--yes",
            "--json",
        ])
        .current_dir(&ext_wt)
        .output()
        .unwrap();
    assert!(init_wt.status.success());
    assert!(
        ext_wt.join(".agents/skills/runtree/SKILL.md").is_file(),
        "init --agents-only must write SKILL.md inside the active linked worktree"
    );
    assert!(
        !repo.join(".agents/skills/runtree/SKILL.md").exists(),
        "init --agents-only inside a linked worktree must NOT dirty main!"
    );

    let doc_wt = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "doctor",
            "--json",
        ])
        .current_dir(&ext_wt)
        .output()
        .unwrap();
    assert!(doc_wt.status.success());
    let doc_json: Value = serde_json::from_slice(&doc_wt.stdout).unwrap();
    assert_eq!(doc_json["checks"]["agentSkill"]["exists"], true);
    assert_eq!(doc_json["checks"]["agentSkill"]["inSync"], true);
    assert!(
        doc_json["checks"]["agentSkill"]["path"]
            .as_str()
            .unwrap()
            .contains("feat-external"),
        "doctor agentSkill.path must resolve to current worktree: {doc_json}"
    );

    // 7. Stop cleanly
    let stop_out = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "stop",
            "--all",
            "--json",
        ])
        .current_dir(&ext_wt)
        .output()
        .unwrap();
    assert!(stop_out.status.success());
}

#[test]
fn external_worktree_deletion_cleaned_by_wt_gc_with_safe_post_remove() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state_dir = tmp.path().join("state");
    let post_remove_log = tmp.path().join("post_remove.log");
    fs::create_dir_all(&repo).unwrap();
    let _guard = DaemonGuard::for_state_dir(&state_dir);

    run_git(&repo, &["init", "-b", "main"]);
    run_git(&repo, &["config", "user.email", "dev@example.com"]);
    run_git(&repo, &["config", "user.name", "Dev"]);

    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"
version: 1
project: gctest
routing:
  enabled: false
worktree:
  postRemove:
    - "echo POST_REMOVE:{{{{ worktree.slug }}}}:{{{{ worktree.dbSlug }}}}:{{{{ worktree.slot }}}} >> '{}'"
services:
  worker:
    environments:
      local:
        command: "sh -c 'echo WORKER_RUNNING && sleep 30'"
presets:
  local:
    worker: local
defaultPreset: local
"#,
            post_remove_log.display()
        ),
    )
    .unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "init"]);

    let vanish_wt = tmp.path().join("feat-vanish");
    run_git(
        &repo,
        &[
            "worktree",
            "add",
            "-b",
            "feat/vanish",
            vanish_wt.to_str().unwrap(),
        ],
    );

    // Start service in `feat-vanish`
    let start_out = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "start",
            "--json",
        ])
        .current_dir(&vanish_wt)
        .output()
        .unwrap();
    assert!(start_out.status.success());

    // Simulate external harness deleting the worktree directory directly
    fs::remove_dir_all(&vanish_wt).unwrap();

    // 1. `wt gc --dry-run --json` detects the vanished worktree and its orphan panes
    let gc_dry = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "wt",
            "gc",
            "--dry-run",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(gc_dry.status.success());
    let gc_dry_json: Value = serde_json::from_slice(&gc_dry.stdout).unwrap();
    assert_eq!(gc_dry_json["dryRun"], true);
    assert_eq!(gc_dry_json["cleanedCount"], 1);
    assert_eq!(gc_dry_json["orphans"][0]["slug"], "feat-vanish");
    assert!(gc_dry_json["orphans"][0]["orphanPanes"].as_u64().unwrap() >= 1);

    // 2. Live `wt gc --prune-git --json` stops orphan panes, runs `postRemove`, frees slot, prunes git
    let gc_run = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "wt",
            "gc",
            "--prune-git",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(
        gc_run.status.success(),
        "wt gc failed: stdout={} stderr={}",
        String::from_utf8_lossy(&gc_run.stdout),
        String::from_utf8_lossy(&gc_run.stderr)
    );
    let gc_json: Value = serde_json::from_slice(&gc_run.stdout).unwrap();
    assert_eq!(gc_json["cleanedCount"], 1);
    assert_eq!(gc_json["gitPruned"], true);
    assert!(gc_json["orphans"][0]["stoppedPanes"].as_u64().unwrap() >= 1);

    let log_txt = fs::read_to_string(&post_remove_log).unwrap();
    assert!(
        log_txt.contains("POST_REMOVE:feat-vanish:feat_vanish:1"),
        "expected postRemove hook with deleted worktree's slug/dbSlug/slot, got: {log_txt}"
    );

    // 3. Verify daemon has 0 panes left
    let d_status = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "daemon",
            "status",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(d_status.status.success());
    let d_json: Value = serde_json::from_slice(&d_status.stdout).unwrap();
    assert_eq!(d_json["daemon"]["paneCount"], 0);
}

#[test]
fn e2e_cow_clone_disk_and_stale_gc() {
    let tmp = TempDir::new().unwrap();
    let runtree_home = tmp.path().join("runtree-home");
    let repo = tmp.path().join("cow-repo");
    fs::create_dir_all(repo.join("backend/node_modules/pkg")).unwrap();

    run_git(&repo, &["init", "-b", "main"]);
    run_git(&repo, &["config", "user.email", "dev@example.com"]);
    run_git(&repo, &["config", "user.name", "Dev"]);

    fs::write(
        repo.join(".gitignore"),
        "backend/node_modules/\nbackend/.install_ran\npre_remove_log.txt\n",
    )
    .unwrap();
    fs::write(
        repo.join("backend/package-lock.json"),
        r#"{"lockfileVersion":3,"packages":{"pkg":{"version":"1.0.0"}}}"#,
    )
    .unwrap();
    fs::write(
        repo.join("backend/node_modules/pkg/index.js"),
        "module.exports = 42;\n".repeat(256),
    )
    .unwrap();
    fs::write(
        repo.join("runtree.yaml"),
        r#"version: 1
project: cowdemo
services:
  web:
    environments:
      local:
        command: sleep 5
presets:
  local:
    web: local
defaultPreset: local
worktree:
  clone:
    - backend/node_modules
  preRemove:
    - "echo {{ worktree.slug }} >> {{ worktree.mainPath }}/pre_remove_log.txt"
"#,
    )
    .unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "initial"]);

    // Seed a clean linked checkout when CoW is available.
    let wt_base = tmp.path().join("wts");
    let new_clean = runtree_cmd(&tmp.path().join("test-home"))
        .args([
            "wt",
            "new",
            "feat-clean",
            "--base-dir",
            wt_base.to_str().unwrap(),
            "--json",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(
        new_clean.status.success(),
        "wt new feat-clean failed: {}\n{}",
        String::from_utf8_lossy(&new_clean.stdout),
        String::from_utf8_lossy(&new_clean.stderr)
    );
    let clean_v: Value = serde_json::from_slice(&new_clean.stdout).unwrap();
    let wt_clean_path = PathBuf::from(clean_v["worktree"]["path"].as_str().unwrap());
    let cloned_list = clean_v["cloned"].as_array().unwrap();
    if !cloned_list.is_empty() {
        assert_eq!(cloned_list[0], "backend/node_modules");
        assert!(
            wt_clean_path
                .join("backend/node_modules/pkg/index.js")
                .is_file()
        );
    }

    // 2. Create dirty linked worktree (must be protected by `wt gc --stale`)
    let new_dirty = runtree_cmd(&tmp.path().join("test-home"))
        .args([
            "wt",
            "new",
            "feat-dirty",
            "--base-dir",
            wt_base.to_str().unwrap(),
            "--json",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(new_dirty.status.success());
    let dirty_v: Value = serde_json::from_slice(&new_dirty.stdout).unwrap();
    let wt_dirty_path = PathBuf::from(dirty_v["worktree"]["path"].as_str().unwrap());
    fs::write(wt_dirty_path.join("uncommitted.txt"), "wip").unwrap();

    // 3. `wt list --disk --json` reports per-worktree apparent & allocated bytes + hydration timestamp
    let list_disk = runtree_cmd(&tmp.path().join("test-home"))
        .args(["wt", "list", "--disk", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(list_disk.status.success());
    let list_v: Value = serde_json::from_slice(&list_disk.stdout).unwrap();
    assert!(
        list_v["diskBySlug"]["feat-clean"]["apparentBytes"]
            .as_u64()
            .unwrap()
            > 0
    );
    assert!(
        list_v["diskBySlug"]["feat-clean"]
            .get("lastHydratedAt")
            .is_none()
    );
    assert!(list_v["totalApparentBytes"].as_u64().unwrap() > 0);

    // 4. `wt gc --stale 0s --dry-run --json` selects feat-clean and protects feat-dirty
    let gc_dry = runtree_cmd(&tmp.path().join("test-home"))
        .args(["wt", "gc", "--stale", "0s", "--dry-run", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(gc_dry.status.success());
    let dry_v: Value = serde_json::from_slice(&gc_dry.stdout).unwrap();
    assert!(
        dry_v["staleCandidates"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["slug"] == "feat-clean"),
        "expected feat-clean candidate: {dry_v}"
    );
    assert!(
        dry_v["staleSkipped"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["slug"] == "feat-dirty" && s["reason"] == "dirty-working-tree"),
        "expected feat-dirty protected: {dry_v}"
    );
    assert!(wt_clean_path.is_dir(), "dry-run must not remove feat-clean");

    // 5. Real `wt gc --stale 0s --json` removes feat-clean (running preRemove) and preserves feat-dirty
    let gc_live = runtree_cmd(&tmp.path().join("test-home"))
        .args(["wt", "gc", "--stale", "0s", "--json"])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(
        gc_live.status.success(),
        "wt gc --stale failed: {}",
        String::from_utf8_lossy(&gc_live.stdout)
    );
    let live_v: Value = serde_json::from_slice(&gc_live.stdout).unwrap();
    assert!(
        live_v["staleRemoved"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["slug"] == "feat-clean"),
        "expected feat-clean removed: {live_v}"
    );
    assert!(live_v["reclaimedApparentBytes"].as_u64().unwrap() > 0);
    assert!(
        !wt_clean_path.exists(),
        "feat-clean directory must be removed"
    );
    assert!(
        wt_dirty_path.is_dir(),
        "dirty worktree must survive stale GC"
    );
    let pre_log = fs::read_to_string(repo.join("pre_remove_log.txt")).unwrap();
    assert!(
        pre_log.contains("feat-clean"),
        "preRemove hook must run on stale removal"
    );
}

#[test]
fn worktree_setup_dry_run_reports_advisory_git_visibility_for_symlinks_and_copies() {
    let tmp = TempDir::new().unwrap();
    let main_repo = tmp.path().join("repo");
    let linked_wt = tmp.path().join("repo-feat");
    let state = tmp.path().join("state");
    fs::create_dir_all(main_repo.join("certs")).unwrap();
    run_git(&main_repo, &["init", "-q"]);
    run_git(&main_repo, &["config", "user.email", "test@example.test"]);
    run_git(&main_repo, &["config", "user.name", "Test"]);
    fs::write(main_repo.join(".gitignore"), "certs/*.pem\n").unwrap();
    fs::write(main_repo.join("tracked.txt"), "tracked\n").unwrap();
    fs::write(
        main_repo.join("runtree.yaml"),
        r#"
version: 1
project: git-vis
worktree:
  symlink: [certs]
services:
  app:
    environments:
      local: { command: ./run }
"#,
    )
    .unwrap();
    run_git(
        &main_repo,
        &["add", ".gitignore", "tracked.txt", "runtree.yaml"],
    );
    run_git(&main_repo, &["commit", "-q", "-m", "init"]);
    // Create ignored cert file only in main checkout
    fs::write(main_repo.join("certs/dev.pem"), "CERT").unwrap();
    run_git(
        &main_repo,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "feat",
            linked_wt.to_str().unwrap(),
        ],
    );

    // 1. Symlinking `certs` directory warns untracked because `.gitignore` only ignores `certs/*.pem`
    let sym_dir = cli_json(&linked_wt, &state, &["wt", "setup", "--dry-run"], 0);
    let vis = sym_dir["gitVisibility"].as_array().unwrap();
    assert_eq!(vis.len(), 1);
    assert_eq!(vis[0]["path"], "certs");
    assert_eq!(vis[0]["operation"], "symlink");
    assert_eq!(vis[0]["status"], "untracked");
    assert!(
        vis[0]["message"]
            .as_str()
            .unwrap()
            .contains("individual ignored files")
    );

    // 2. Compact output returns single-line minified JSON including gitVisibility
    let compact_raw = runtree_cmd(&state)
        .current_dir(&linked_wt)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "wt",
            "setup",
            "--dry-run",
            "--compact",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(compact_raw.status.success());
    let compact_text = String::from_utf8_lossy(&compact_raw.stdout);
    assert_eq!(compact_text.lines().count(), 1);
    let compact_json: Value = serde_json::from_str(compact_text.trim()).unwrap();
    assert_eq!(compact_json["compact"], true);
    assert_eq!(compact_json["gitVisibility"].as_array().unwrap().len(), 1);

    // 3. Switching to per-file symlink (`certs/dev.pem`) is clean (zero gitVisibility warnings)
    fs::write(
        linked_wt.join("runtree.yaml"),
        r#"
version: 1
project: git-vis
worktree:
  symlink: [certs/dev.pem]
services:
  app:
    environments:
      local: { command: ./run }
"#,
    )
    .unwrap();
    let sym_file = cli_json(&linked_wt, &state, &["wt", "setup", "--dry-run"], 0);
    assert!(sym_file.get("gitVisibility").is_none());

    // 4. Copying `certs` directory containing only ignored `dev.pem` is also clean (no false positive)
    fs::write(
        linked_wt.join("runtree.yaml"),
        r#"
version: 1
project: git-vis
worktree:
  copy: [certs]
services:
  app:
    environments:
      local: { command: ./run }
"#,
    )
    .unwrap();
    let copy_dir = cli_json(&linked_wt, &state, &["wt", "setup", "--dry-run"], 0);
    assert!(copy_dir.get("gitVisibility").is_none());

    // 5. Force-copying over a tracked file warns `tracked`
    fs::write(
        linked_wt.join("runtree.yaml"),
        r#"
version: 1
project: git-vis
worktree:
  copy: [tracked.txt]
services:
  app:
    environments:
      local: { command: ./run }
"#,
    )
    .unwrap();
    let copy_tracked = cli_json(
        &linked_wt,
        &state,
        &["wt", "setup", "--dry-run", "--force"],
        0,
    );
    let vis_tracked = copy_tracked["gitVisibility"].as_array().unwrap();
    assert_eq!(vis_tracked.len(), 1);
    assert_eq!(vis_tracked[0]["status"], "tracked");
}

#[test]
fn doctor_compact_validates_all_presets_identically_to_full_doctor() {
    let tmp = TempDir::new().unwrap();
    let state = tmp.path().join("state");
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: doctor-parity
defaultPreset: good
presets:
  good:
    app: local
  broken:
    app: bad
services:
  app:
    environments:
      local:
        command: "true"
      bad:
        command: "true"
        env:
          BAD_JSON: "not-valid-json"
        envJsonPatch:
          BAD_JSON:
            key: "val"
"#,
    )
    .unwrap();

    let full = cli_json(&repo, &state, &["doctor", "--json"], 0);
    let compact = cli_json(&repo, &state, &["doctor", "--compact", "--json"], 0);

    assert_eq!(full["healthy"], compact["healthy"]);
    assert!(
        full["checks"]["envErrorsByEnv"].get("broken").is_some(),
        "full doctor should report broken preset: {full}"
    );
    let warnings = compact["warnings"].as_array().unwrap();
    assert!(
        warnings
            .iter()
            .any(|w| w["selection"].as_str() == Some("broken")),
        "compact doctor should also validate and report broken preset: {compact}"
    );
}

#[test]
fn literal_prerequisite_templates_and_anchored_skip_if_reused_errors_are_clear_and_grouped() {
    let tmp = TempDir::new().unwrap();
    let state = tmp.path().join("state");
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();

    // 1. Anchored `skipIfReused: true` merged into 8 environments collapses into 1 grouped error
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: anchor-err
services:
  db:
    environments:
      e1: &db_base
        command: ./tunnel 1
        prerequisites:
          auth:
            command: "test -n \"${CLOUD_PROFILE:-ok}\""
            skipIfReused: true
      e2: { <<: *db_base, command: ./tunnel 2 }
      e3: { <<: *db_base, command: ./tunnel 3 }
      e4: { <<: *db_base, command: ./tunnel 4 }
      e5: { <<: *db_base, command: ./tunnel 5 }
      e6: { <<: *db_base, command: ./tunnel 6 }
      e7: { <<: *db_base, command: ./tunnel 7 }
      e8: { <<: *db_base, command: ./tunnel 8 }
"#,
    )
    .unwrap();
    let err = cli_json(&repo, &state, &["explain", "db=e1"], 2);
    assert_eq!(err["error"]["code"], "CONFIG_INVALID");
    let issues = err["error"]["details"]["issues"].as_array().unwrap();
    assert_eq!(
        issues.len(),
        1,
        "expected 8 anchored copies grouped into 1 issue: {err}"
    );
    let affected = issues[0]["affectedPaths"].as_array().unwrap();
    assert_eq!(affected.len(), 8, "{issues:?}");
    assert!(
        err["error"]["message"]
            .as_str()
            .unwrap()
            .contains("7 other anchored paths"),
        "{err}"
    );
    assert!(
        err["error"]["hint"]
            .as_str()
            .unwrap()
            .contains("service ID string"),
        "{err}"
    );

    // 2. Templated prerequisite command & file fail at config load with TEMPLATE_NOT_SUPPORTED
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: prereq-tpl
contexts:
  tier:
    alpha: {}
services:
  app:
    environments:
      local:
        command: ./run
        bind: { tier: alpha }
        prerequisites:
          cfg:
            command: "test -f settings.{{ contexts.tier.name }}"
"#,
    )
    .unwrap();
    let tpl_err = cli_json(&repo, &state, &["explain", "app=local"], 2);
    assert_eq!(tpl_err["error"]["code"], "TEMPLATE_NOT_SUPPORTED");
    assert!(
        tpl_err["error"]["hint"]
            .as_str()
            .unwrap()
            .contains("prepare"),
        "{tpl_err}"
    );
    assert!(
        !tpl_err.to_string().contains("settings."),
        "must not echo raw command input: {tpl_err}"
    );
}

#[test]
fn machine_worktree_base_dir_auto_namespaces_expands_repo_and_honors_cli_override() {
    let tmp = TempDir::new().unwrap();
    let repo_one = tmp.path().join("repo-one");
    let repo_two = tmp.path().join("repo-two");
    let state = tmp.path().join("state");
    fs::create_dir_all(&repo_one).unwrap();
    fs::create_dir_all(&repo_two).unwrap();

    for (repo, name) in [(&repo_one, "repo-one"), (&repo_two, "repo-two")] {
        run_git(repo, &["init", "-q", "-b", "main"]);
        run_git(repo, &["config", "user.email", "test@example.test"]);
        run_git(repo, &["config", "user.name", "Test"]);
        fs::write(
            repo.join("runtree.yaml"),
            format!(
                "version: 1\nproject: {name}\nservices:\n  app:\n    environments:\n      local: {{ command: 'sleep 10' }}\n"
            ),
        )
        .unwrap();
        run_git(repo, &["add", "runtree.yaml"]);
        run_git(repo, &["commit", "-q", "-m", "init"]);
    }

    // 1. Default sibling layout `../<repo>-worktrees/<slug>` is unchanged when machine `worktree.baseDir` is unset.
    let sibling = cli_json(&repo_one, &state, &["wt", "new", "default-feat"], 0);
    let sibling_path = PathBuf::from(sibling["worktree"]["path"].as_str().unwrap());
    let expected_sibling = tmp
        .path()
        .canonicalize()
        .unwrap()
        .join("repo-one-worktrees")
        .join("default-feat");
    assert_eq!(
        sibling_path.canonicalize().unwrap(),
        expected_sibling,
        "sibling default layout changed: {sibling}"
    );

    // 2. Machine `worktree.baseDir: <dir>` auto-namespaces as `<dir>/<repo>-<hash8>/<slug>` across two
    //    distinct repos sharing the exact same branch name without collision.
    let shared_base = tmp.path().join("central-wt");
    write_machine_config(
        &state,
        &format!("worktree:\n  baseDir: \"{}\"\n", shared_base.display()),
    );
    let wt1 = cli_json(&repo_one, &state, &["wt", "new", "shared-feat"], 0);
    let wt2 = cli_json(&repo_two, &state, &["wt", "new", "shared-feat"], 0);
    let p1 = PathBuf::from(wt1["worktree"]["path"].as_str().unwrap())
        .canonicalize()
        .unwrap();
    let p2 = PathBuf::from(wt2["worktree"]["path"].as_str().unwrap())
        .canonicalize()
        .unwrap();
    assert_ne!(p1, p2);
    let canon_base = shared_base.canonicalize().unwrap();
    for (p, repo, slug_prefix) in [(&p1, &repo_one, "repo-one-"), (&p2, &repo_two, "repo-two-")] {
        let rel = p.strip_prefix(&canon_base).unwrap();
        let comps: Vec<_> = rel.components().collect();
        assert_eq!(
            comps.len(),
            2,
            "expected <repo>-<hash8>/<slug>, got {rel:?}"
        );
        let ns = comps[0].as_os_str().to_str().unwrap();
        let hash8 = &runtree_core::worktree_state::fnv1a64_hex(
            &repo.canonicalize().unwrap().to_string_lossy(),
        )[..8];
        assert_eq!(ns, format!("{slug_prefix}{hash8}"));
        assert_eq!(comps[1].as_os_str().to_str().unwrap(), "shared-feat");
    }

    // 3. Machine `worktree.baseDir` containing `{repo}` expands `{repo}` directly without hash suffix.
    let template_base = tmp.path().join("templated-wt");
    write_machine_config(
        &state,
        &format!(
            "worktree:\n  baseDir: \"{}/{{repo}}\"\n",
            template_base.display()
        ),
    );
    let wt_tpl = cli_json(&repo_one, &state, &["wt", "new", "tpl-feat"], 0);
    let p_tpl = PathBuf::from(wt_tpl["worktree"]["path"].as_str().unwrap())
        .canonicalize()
        .unwrap();
    assert_eq!(
        p_tpl,
        template_base
            .canonicalize()
            .unwrap()
            .join("repo-one")
            .join("tpl-feat")
    );

    // 4. CLI `--base-dir` overrides machine `worktree.baseDir` for one-offs.
    let cli_override = tmp.path().join("oneoff-wt");
    let wt_cli = cli_json(
        &repo_one,
        &state,
        &[
            "wt",
            "new",
            "override-feat",
            "--base-dir",
            cli_override.to_str().unwrap(),
        ],
        0,
    );
    let p_cli = PathBuf::from(wt_cli["worktree"]["path"].as_str().unwrap())
        .canonicalize()
        .unwrap();
    assert_eq!(
        p_cli,
        cli_override.canonicalize().unwrap().join("override-feat")
    );
}

#[test]
fn wt_rm_force_stops_services_gracefully_and_runs_teardown_hooks() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state = tmp.path().join("state");
    let wt_dir = tmp.path().join("wt-force-stop");
    let events_log = tmp.path().join("teardown-events.log");
    let ready_flag = tmp.path().join("trapper.ready");
    fs::create_dir(&repo).unwrap();
    run_git(&repo, &["init", "-b", "main"]);
    run_git(&repo, &["config", "user.email", "dev@example.com"]);
    run_git(&repo, &["config", "user.name", "Dev"]);

    let _guard = DaemonGuard::for_state_dir(&state);

    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"
version: 1
project: wt-force-graceful
routing: {{ enabled: false }}
tasks:
  before_down:
    command: "echo BEFORE_STOP >> '{}'"
  after_down:
    command: "echo AFTER_STOP >> '{}'"
services:
  trapper:
    environments:
      local:
        beforeStop: [before_down]
        afterStop: [after_down]
        command: "sh -c 'trap \"echo TRAPPED_TERM >> \\\"{}\\\"; exit 0\" TERM INT HUP; touch \"{}\"; while :; do sleep 0.1 & wait $!; done'"
        ready:
          command: "test -f '{}'"
          timeout: "5s"
          interval: "50ms"
"#,
            events_log.display(),
            events_log.display(),
            events_log.display(),
            ready_flag.display(),
            ready_flag.display(),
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
            "feat-force-rm",
            wt_dir.to_str().unwrap(),
        ],
    );

    // Dirty the linked worktree with an untracked file so `wt rm` requires `--force`.
    fs::write(wt_dir.join("dirty.tmp"), "untracked artifact\n").unwrap();

    let started = cli_json(&wt_dir, &state, &["start", "trapper=local"], 0);
    assert_eq!(started["ok"], true);

    let removed = cli_json(&repo, &state, &["wt", "rm", "feat-force-rm", "--force"], 0);
    assert_eq!(removed["ok"], true);
    assert!(
        !wt_dir.exists(),
        "dirty worktree directory should be removed by `wt rm --force`"
    );

    let log = fs::read_to_string(&events_log).unwrap_or_default();
    assert!(
        log.contains("BEFORE_STOP"),
        "expected beforeStop hook to run under `wt rm --force`, got: {log}"
    );
    assert!(
        log.contains("TRAPPED_TERM"),
        "expected graceful SIGTERM trap to run under `wt rm --force`, got: {log}"
    );
    assert!(
        log.contains("AFTER_STOP"),
        "expected afterStop hook to run under `wt rm --force`, got: {log}"
    );
}
