mod common;

use common::*;
use serde_json::Value;
use std::fs;
use std::net::TcpListener;
use std::process::Command;
use tempfile::TempDir;

#[test]
fn live_tasks_watch_recover_share_schedule_and_stop_with_their_consumers() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    let state = repo.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    fs::create_dir_all(repo.join("input/nested")).unwrap();
    let source = repo.join("input/nested/item");
    fs::write(&source, "initial").unwrap();
    fs::write(repo.join("manifest"), "initial").unwrap();
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: triggers
contexts: {channel: {first: {values: {dest: output}}}}
services:
  app:
    environments:
      dev: {command: sleep 40, prepare: [sync, refresh, alert], bind: {channel: first}}
  extra:
    environments:
      dev: {exports: {value: choice}, bind: {channel: first}}
tasks:
  sync:
    scope: worktree
    secrets: [SYNC_TOKEN]
    env: { SYNC_TOKEN: "hidden-test-value" }
    watch: {paths: [input], debounce: 80ms}
    check: cmp -s input/nested/item {{ contexts.channel.values.dest }} || exit 1
    command: |
      test ! -f blocked || { echo "blocked TOKEN=$SYNC_TOKEN"; exit 3; }
      mkdir exclusive || { touch overlap; exit 1; }
      trap 'rmdir exclusive' EXIT
      sleep 0.1
      cp input/nested/item {{ contexts.channel.values.dest }}
      echo ran >> log
  refresh:
    scope: worktree
    interval: 200ms
    command: echo {{ contexts.channel.name }} >> ticks
  alert:
    scope: worktree
    watch: {paths: manifest, notifyOnly: true}
    check: cmp -s manifest baseline || exit 1
    command: cp manifest baseline
"#,
    )
    .unwrap();
    let run = |args: &[&str]| cli_json(repo, &state, args, 0);
    let status = || run(&["status", "--active", "--compact"])["deployments"][0]["tasks"].clone();
    let read = |file: &str| fs::read_to_string(repo.join(file)).unwrap_or_default();
    let wait = |test: &dyn Fn() -> bool| {
        let start = std::time::Instant::now();
        while !test() {
            assert!(start.elapsed().as_secs() < 6, "{}", status());
            std::thread::sleep(std::time::Duration::from_millis(60));
        }
    };
    let a = run(&["start", "app=dev"]);
    let b = run(&["start", "app=dev", "extra=dev"]);
    assert_eq!(status()["sync"]["owners"], 2);
    assert_eq!(status()["refresh"]["scheduled"], true);
    fs::write(repo.join("blocked"), "").unwrap();
    fs::write(&source, "blocked").unwrap();
    wait(&|| status()["sync"]["status"] == "failed");
    assert_eq!(status()["sync"]["failurePhase"], "execution");
    let failure = &status()["sync"]["failure"];
    assert_eq!(failure["details"]["processExitCode"], 3);
    assert_eq!(failure["details"]["output"], "blocked TOKEN=***REDACTED***");
    fs::remove_file(repo.join("blocked")).unwrap();
    fs::write(repo.join("next"), "changed").unwrap();
    fs::rename(repo.join("next"), repo.join("manifest")).unwrap();
    for i in 0..15 {
        fs::write(&source, i.to_string()).unwrap();
    }
    wait(&|| read("output") == "14" && read("ticks").lines().count() > 2);
    assert!(read("ticks").lines().all(|line| line == "first"));
    wait(&|| status()["alert"]["status"] == "pending");
    assert!(status()["sync"].get("failure").is_none());
    assert_eq!(read("baseline"), "initial");
    assert_eq!(read("log").lines().count(), 2);
    run(&["stop", "--id", a["id"].as_str().unwrap()]);
    assert_eq!(status()["sync"]["owners"], 1);
    fs::write(&source, "survived").unwrap();
    wait(&|| read("output") == "survived");
    assert!(!repo.join("overlap").exists());
    fs::remove_file(repo.join("runtree.yaml")).unwrap();
    run(&["stop", "--id", b["id"].as_str().unwrap()]);
    let ticks = read("ticks");
    fs::write(&source, "stopped").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(700));
    assert_eq!(read("output"), "survived");
    assert_eq!(read("ticks"), ticks);
}

#[test]
fn task_edits_preflight_shared_owners_and_swap_only_after_success() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    init_preparation_repo(repo);
    let state = repo.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let config = repo.join("runtree.yaml");
    let original = r#"
version: 1
project: reconcile
services:
  app:
    environments:
      dev: {command: sleep 50, prepare: [first, sync]}
  extra:
    environments:
      dev: {exports: {value: another}}
tasks:
  first: {command: touch evaluated}
  sync:
    scope: worktree
    check: test -f output && cmp -s original output
    watch: [original]
    command: |
      if test -f delay; then touch running; sleep 0.6; touch finished; fi
      cp original output
"#;
    let edited = original
        .replace("original", "updated")
        .replace(
            "cp updated",
            "test ! -f running || test -f finished || exit 8\n      cp updated",
        )
        .replace(
            "watch: [updated]",
            "watch: [updated]\n    env: {API_TOKEN: secret-marker-9032}",
        );
    let run = |args: &[&str], code| cli_json(repo, &state, args, code);
    let start = |code| run(&["start", "app=dev", "--compact"], code);
    let wait = |name: &str, value: &str| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(6);
        while fs::read_to_string(repo.join(name)).ok().as_deref() != Some(value) {
            assert!(
                std::time::Instant::now() < deadline,
                "waiting for {name}={value}"
            );
            std::thread::sleep(std::time::Duration::from_millis(40));
        }
    };
    fs::write(&config, original).unwrap();
    fs::write(repo.join("original"), "one").unwrap();
    fs::write(repo.join("updated"), "new").unwrap();
    let a = start(0);
    let b = run(&["start", "app=dev", "extra=dev"], 0);
    fs::remove_file(repo.join("evaluated")).unwrap();
    fs::write(&config, &edited).unwrap();
    let conflict = start(5);
    assert_eq!(conflict["error"]["code"], "TASK_CONFIG_CHANGED");
    assert!(!conflict.to_string().contains("secret-marker"));
    let details = &conflict["error"]["details"];
    let owners = details["owners"].as_array().unwrap();
    assert!(owners.contains(&a["id"]) && owners.contains(&b["id"]));
    for field in ["check.command", "command", "watch.paths", "env"] {
        assert!(
            details["changedFields"]
                .as_array()
                .unwrap()
                .contains(&serde_json::json!(field))
        );
    }
    assert!(!repo.join("evaluated").exists());
    run(&["stop", "--id", b["id"].as_str().unwrap()], 0);
    run(&["wt", "setup", "app=dev"], 5);
    assert!(!repo.join("evaluated").exists());
    fs::write(
        &config,
        edited.replace("test -f output && cmp -s updated output", "exit 2"),
    )
    .unwrap();
    assert_eq!(start(7)["error"]["code"], "TASK_CHECK_FAILED");
    // A second watch fails to open *after* the replacement has been staged.
    // Reused services skip the hook, so this fails at subscription commit.
    let bad_watch = edited.replace(
        "prepare: [first, sync]",
        "prepare: [first, sync], afterReady: [zzz]",
    );
    fs::write(
        &config,
        format!("{bad_watch}\n  zzz: {{dir: absent, command: 'true', watch: [input]}}\n"),
    )
    .unwrap();
    assert_eq!(start(1)["error"]["code"], "TASK_WATCH_FAILED");
    wait("output", "new");
    fs::write(repo.join("original"), "old still works").unwrap();
    wait("output", "old still works");
    fs::write(repo.join("delay"), "").unwrap();
    fs::write(repo.join("original"), "in flight").unwrap();
    wait("running", "");
    fs::write(&config, edited).unwrap();
    let same = start(0);
    assert_eq!(same["id"], a["id"]);
    assert!(a["services"]["app"]["pid"].is_number());
    assert_eq!(same["services"]["app"]["pid"], a["services"]["app"]["pid"]);
    wait("output", "new");
    fs::write(repo.join("updated"), "replaced").unwrap();
    wait("output", "replaced");
    run(&["stop", "--id", a["id"].as_str().unwrap()], 0);
}

#[test]
fn targeted_restart_preflights_shared_after_ready_tasks_before_stopping_service() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    init_preparation_repo(repo);
    let state = repo.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let config = repo.join("runtree.yaml");
    let base = r#"
version: 1
project: restart-preflight
contexts: {channel: {first: {values: {label: original}}}}
tasks:
  watch_after:
    scope: worktree
    watch: [watched]
    command: "echo {{ contexts.channel.values.label }}"
services:
  app:
    environments:
      dev:
        bind: {channel: first}
        command: "sleep 60"
        afterReady: [watch_after]
  extra:
    environments:
      dev:
        exports: {flag: "1"}
"#;
    fs::write(repo.join("watched"), "v1").unwrap();
    fs::write(&config, base).unwrap();
    let run = |args: &[&str], code| cli_json(repo, &state, args, code);

    let a = run(&["start", "app=dev", "--compact"], 0);
    let b = run(&["start", "app=dev", "extra=dev", "--compact"], 0);
    let pid_before = a["services"]["app"]["pid"].as_u64().unwrap();

    // Mutate the shared afterReady subscription so a targeted restart conflicts with run `b`.
    fs::write(&config, base.replace("label: original", "label: changed")).unwrap();
    let conflict = run(&["restart", "app", "--id", a["id"].as_str().unwrap()], 5);
    assert_eq!(conflict["error"]["code"], "TASK_CONFIG_CHANGED");

    let status = run(
        &["status", "--id", a["id"].as_str().unwrap(), "--compact"],
        0,
    );
    assert_eq!(
        status["deployments"][0]["services"]["app"]["pid"]
            .as_u64()
            .unwrap(),
        pid_before,
        "conflicting targeted restart must not stop or replace the running service"
    );

    run(&["stop", "--id", b["id"].as_str().unwrap()], 0);
    run(&["stop", "--id", a["id"].as_str().unwrap()], 0);
}

#[test]
fn selected_preparation_serializes_checks_before_env_files_without_history() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    init_preparation_repo(repo);
    let state = repo.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: preparation
tasks:
  materialize:
    scope: worktree
    check: "echo observed >> checks; test -f generated"
    command: "echo ran >> log; sleep 0.2; echo INPUT=ready > generated"
  dangerous: {command: touch unexpected, confirm: true}
services:
  app:
    environments:
      local:
        prepare: [materialize]
        envFiles: [{path: generated, required: true}]
        command: sleep 40
        ready: {command: 'test "$INPUT" = ready'}
      protected: {prepare: [dangerous], command: sleep 40}
  second:
    environments:
      dev: {prepare: [materialize], exports: {label: test}}
"#,
    )
    .unwrap();
    let run = |args: &[&str], code| cli_json(repo, &state, args, code);
    run(&["wt", "setup", "app=protected"], 4);
    let protected = run(&["wt", "setup", "app=protected", "--dry-run"], 0);
    let suggestion = protected["nextActions"][0].as_str().unwrap();
    assert!(suggestion.contains("app=protected") && !suggestion.contains("--yes"));
    let files = run(&["wt", "setup", "--dry-run"], 0);
    assert!(
        files["nextActions"][0]
            .as_str()
            .unwrap()
            .starts_with("runtree start -i ")
    );
    let dry = run(&["wt", "setup", "app=local", "second=dev", "--dry-run"], 0);
    assert!(
        dry["nextActions"][0]
            .as_str()
            .unwrap()
            .contains("app=local second=dev")
    );
    assert_eq!(dry["prepare"].as_array().unwrap().len(), 1);
    assert!(!repo.join("checks").exists() && !repo.join("unexpected").exists());
    std::thread::scope(|s| {
        s.spawn(|| run(&["wt", "setup", "app=local"], 0));
        s.spawn(|| run(&["wt", "setup", "second=dev"], 0));
    });
    assert_eq!(fs::read_to_string(repo.join("log")).unwrap(), "ran\n");
    assert_eq!(
        fs::read_to_string(repo.join("checks"))
            .unwrap()
            .lines()
            .count(),
        3
    );
    let clean_state = repo.join("empty");
    let _guard2 = DaemonGuard::for_state_dir(&clean_state);
    let fresh = cli_json(repo, &clean_state, &["wt", "setup", "app=local"], 0);
    assert_eq!(fresh["prepare"][0]["status"], "skipped");
    fs::remove_file(repo.join("generated")).unwrap();
    let start = run(&["start", "app=local", "second=dev", "--compact"], 0);
    assert_eq!(start["tasks"]["materialize"]["status"], "completed");
    assert_eq!(fs::read_to_string(repo.join("log")).unwrap(), "ran\nran\n");
    run(&["stop", "--id", start["id"].as_str().unwrap()], 0);
}

#[test]
fn task_checks_observe_external_changes_and_recheck_only_once() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    let state = repo.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: checks
services: {app: {environments: {dev: {command: sleep 40}}}}
presets: {dev: {app: dev}}
defaultPreset: dev
tasks:
  materialize:
    check:
      command: |
        test -f supplied && exit 3
        exit 8
      skipOn: [3]
      runOn: [8]
    command: touch supplied
  broken: {check: "exit 2", command: touch unexpected}
  timeout: {check: {command: "echo checking; sleep 5", timeout: 300ms}, command: touch unexpected}
  slow:
    secrets: [SLOW_TOKEN]
    env: { SLOW_TOKEN: "hidden-test-value" }
    command: "echo waiting TOKEN=$SLOW_TOKEN >&2; sleep 5"
    timeout: 300ms
  signal: {command: "echo interrupted; kill -TERM $$"}
  unsatisfied: {check: "echo still-missing >&2; exit 1", command: echo trial >> attempts}
  posterror: {check: "test ! -f changed || exit 8; exit 1", command: touch changed}
  badwork: {command: "echo wrong >&2; exit 8"}
  verbose:
    secrets: [VERBOSE_TOKEN]
    env: { VERBOSE_TOKEN: "private-value" }
    command: |
      head -c 2200000 /dev/zero | tr '\000' x
      echo last-stdout
      printf '\033[31mlast-stderr\033[0m TOKEN=%s\n' "$VERBOSE_TOKEN" >&2
      exit 22
"#,
    )
    .unwrap();
    let run = |task: &str, code| cli_json(repo, &state, &["run", task], code);
    fs::write(repo.join("supplied"), "external").unwrap();
    assert_eq!(run("materialize", 0)["status"], "skipped");
    fs::remove_file(repo.join("supplied")).unwrap();
    assert_eq!(run("materialize", 0)["status"], "completed");
    for task in ["broken", "timeout"] {
        let failed = run(task, 7);
        if task == "timeout" {
            assert!(
                failed["error"]["details"]["output"]
                    .as_str()
                    .unwrap()
                    .contains("checking")
            );
        }
        assert_eq!(failed["error"]["code"], "TASK_CHECK_FAILED");
        assert_eq!(failed["error"]["details"]["phase"], "check");
        assert_eq!(
            failed["error"]["details"]["field"],
            format!("tasks.{task}.check")
        );
    }
    let post = run("posterror", 7);
    let timeout = run("slow", 6);
    assert_eq!(timeout["error"]["code"], "TASK_TIMEOUT");
    assert!(
        timeout["error"]["details"]["output"]
            .as_str()
            .unwrap()
            .contains("waiting TOKEN=***REDACTED***")
    );
    let signal = run("signal", 7);
    assert_eq!(signal["error"]["details"]["output"], "interrupted");
    assert!(signal["error"]["details"]["processExitCode"].is_null());
    assert_eq!(post["error"]["details"]["phase"], "validation");
    assert_eq!(post["error"]["details"]["processExitCode"], 8);
    assert_eq!(run("badwork", 7)["error"]["details"]["phase"], "execution");
    let verbose = run("verbose", 7);
    let details = &verbose["error"]["details"];
    assert_eq!(details["outputTruncated"], true);
    let text = details["output"].as_str().unwrap();
    assert!(text.len() <= 8192 && text.contains("last-stdout\nlast-stderr"));
    assert!(!text.contains("private-value") && !text.contains('\x1b'));
    assert!(!repo.join("unexpected").exists());
    let failed = run("unsatisfied", 7);
    assert_eq!(failed["error"]["code"], "TASK_VALIDATION_FAILED");
    assert_eq!(failed["error"]["details"]["output"], "still-missing");
    assert_eq!(failed["error"]["details"]["processExitCode"], 1);
    assert_eq!(
        fs::read_to_string(repo.join("attempts")).unwrap(),
        "trial\n"
    );
}

#[test]
fn empty_interpolated_commands_and_duplicate_checks_fail_before_launch() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let state = root.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let config = r#"
version: 1
project: validation
services:
  app:
    environments:
      dev:
        command: "{{ env.APP_RUNNER }}"
        envCommand: 'echo "APP_RUNNER=sleep 30"'
        verify: {health: {command: "true"}}
presets: {dev: {app: dev}}
defaultPreset: dev
"#;
    for (yaml, code) in [
        (config.replace("sleep 30", ""), "EMPTY_SERVICE_COMMAND"),
        (
            format!("{config}\nverify: {{app.health: {{command: 'false'}}}}\n"),
            "DUPLICATE_VERIFY_CHECK",
        ),
    ] {
        fs::write(root.join("runtree.yaml"), yaml).unwrap();
        for args in [&["start", "--dry-run"][..], &["start"], &["restart", "app"]] {
            assert_eq!(cli_json(root, &state, args, 2)["error"]["code"], code);
        }
    }
    fs::write(root.join("runtree.yaml"), config).unwrap();
    let result = cli_json(root, &state, &["start"], 0);
    assert_eq!(result["services"]["app"]["action"], "started");
    assert_eq!(
        cli_json(root, &state, &["start"], 0)["services"]["app"]["action"],
        "reused"
    );
}

#[test]
fn verification_reports_runner_exit_without_discarding_the_failed_check() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    let state = repo.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: observing
services:
  app:
    environments:
      local:
        command: "touch up; until test -f quit; do sleep 0.02; done; echo stopped; exit 33"
        ready: {command: test -f up}
        verify:
          inspect: {command: "touch quit; sleep 0.5; exit 9"}
  other:
    environments:
      local: {command: "echo unrelated; sleep 40"}
"#,
    )
    .unwrap();
    let result = cli_json(repo, &state, &["start", "app=local", "other=local"], 6);
    let err = &result["error"];
    assert_eq!(err["code"], "VERIFY_FAILED");
    let details = &err["details"];
    let run_id = details["id"].as_str().unwrap();
    assert_eq!(details["runnerState"], "exited");
    assert_eq!(details["exitedServices"][0]["service"], "app");
    assert_eq!(details["exitedServices"][0]["exitCode"], 33);
    let hint = err["hint"].as_str().unwrap();
    assert!(
        hint.contains(&format!("runtree logs app --id {run_id} --text")),
        "{hint}"
    );
    assert!(
        hint.contains(&format!("runtree restart app --id {run_id}")),
        "{hint}"
    );
    assert!(hint.contains("runtree start "), "{hint}");
    assert!(!hint.contains("--check app.inspect"), "{hint}");
    assert_eq!(details["checks"][0]["failure"]["processExitCode"], 9);
    assert_eq!(details["runRecorded"], true);
    let rows = details["services"].as_array().unwrap();
    let app = rows.iter().find(|row| row["serviceId"] == "app").unwrap();
    assert_eq!(app["state"], "stopped");
    assert_eq!(app["processExitCode"], 33);
    assert_eq!(details["serviceLogs"]["app"]["recentLogs"][0], "stopped");
    assert!(details["serviceLogs"].get("other").is_none());
}

#[test]
fn end_to_end_rich_ready_json_verify_smoke_task_file_logs_grep_and_init_diff() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state_dir = tmp.path().join("state");
    let _daemon_guard = DaemonGuard::for_state_dir(&state_dir);
    let scripts_dir = repo.join("scripts");
    fs::create_dir_all(&scripts_dir).unwrap();

    let proxy_port = free_port();
    let ready_flag = tmp.path().join("page_healthy");
    let task_marker = tmp.path().join("file_task_ran");

    // Task backed by `file:` (non-executable .sh dispatched cleanly with zero YAML quoting!)
    fs::write(
        scripts_dir.join("setup.sh"),
        format!(
            "echo \"FILE_TASK_OK project=$RUNTREE_PROJECT\" > '{}'\n",
            task_marker.display()
        ),
    )
    .unwrap();

    // Test server returning rich JSON on `/api/health` and an initially broken `/` page
    fs::write(
        repo.join("app.py"),
        format!(
            r#"
import http.server, os, socketserver
port = int(os.environ.get("PORT", "8000"))
flag_path = {flag:?}
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path == "/api/health":
            body = b'{{"status":"ok","info":{{"database":{{"status":"up"}}}}}}'
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
        elif os.path.exists(flag_path):
            body = b"<html>APP_HEALTHY_OK</html>"
            self.send_response(200)
            self.send_header("Content-Type", "text/html")
        else:
            body = b"<html>Something went wrong: missing migration</html>"
            self.send_response(200)
            self.send_header("Content-Type", "text/html")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def log_message(self, *args): pass
print("\x1b[31mERROR migration table missing\x1b[0m", flush=True)
print("\x1b[32mINFO server listening cleanly\x1b[0m", flush=True)
socketserver.TCPServer.allow_reuse_address = True
with socketserver.TCPServer(("127.0.0.1", port), H) as httpd:
    httpd.serve_forever()
"#,
            flag = ready_flag.to_string_lossy()
        ),
    )
    .unwrap();

    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"
version: 1
project: v4e2e
routing:
  enabled: true
  https: false
  tld: localhost
  port: {proxy_port}
services:
  app:
    environments:
      local:
        command: "python3 app.py"
        beforeStart: [file-setup]
        route: true
        ready:
          http: "{{{{ internalUrl }}}}/api/health"
          json:
            status: "ok"
            info.database.status: "up"
          timeout: 15s
tasks:
  file-setup:
    envFrom: app
    shell: sh
    file: scripts/setup.sh
  raw-check:
    envFrom: app
    interpolate: false
    command: "python3 -c 'print(\"RAW_LITERAL_${{not_expanded}}\")'"
verify:
  app-home:
    http: "{{{{ services.app.url }}}}/"
    status: 200
    bodyNotContains: "Something went wrong"
presets:
  local:
    app: local
defaultPreset: local
"#
        ),
    )
    .unwrap();

    // 1. `runtree start` passes `file-setup` + `ready.json`, then FAILS `verify.app-home` (exit 6, VERIFY_FAILED)
    //    while keeping `app` running so logs/verify can be inspected immediately!
    let start_out = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "start",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert_eq!(
        start_out.status.code(),
        Some(6),
        "expected exit 6 (VERIFY_FAILED), got {:?}: {}",
        start_out.status.code(),
        String::from_utf8_lossy(&start_out.stdout)
    );
    let start_json: Value = serde_json::from_slice(&start_out.stdout).unwrap();
    assert_eq!(start_json["error"]["code"], "VERIFY_FAILED");
    let failed = &start_json["error"]["details"];
    assert_eq!(
        failed["checks"][0]["failure"]["field"],
        "verify.app-home.bodyNotContains[0]"
    );
    assert_eq!(failed["checks"][0]["failure"]["kind"], "assertion");
    assert_eq!(failed["checks"][0]["httpStatus"], 200);
    let id = failed["id"].as_str().unwrap();
    assert!(
        start_json["error"]["hint"]
            .as_str()
            .unwrap()
            .contains(&format!("--id {id} --check app-home"))
    );
    assert!(
        start_json["error"]["details"]["checks"][0]["error"]
            .as_str()
            .unwrap()
            .contains("Something went wrong")
    );
    assert!(
        fs::read_to_string(&task_marker)
            .unwrap()
            .contains("FILE_TASK_OK project=v4e2e"),
        "file-backed beforeStart task should have executed with RUNTREE_PROJECT"
    );

    // 2. `runtree logs --plain --grep migration` returns ANSI-stripped plain text matching the migration line
    let plain_logs = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "logs",
            "app",
            "--plain",
            "--grep",
            "migration",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(plain_logs.status.success());
    let plain_str = String::from_utf8_lossy(&plain_logs.stdout);
    assert!(
        !plain_str.trim_start().starts_with('{'),
        "logs --plain must emit raw plain text even when piped (not JSON!): {plain_str}"
    );
    assert!(
        plain_str.contains("ERROR migration table missing"),
        "got: {plain_str}"
    );
    assert!(
        !plain_str.contains("\x1b["),
        "plain logs must strip ANSI: {plain_str:?}"
    );
    assert!(
        !plain_str.contains("INFO server listening"),
        "grep should filter non-matching lines: {plain_str}"
    );

    // 3. `runtree logs --grep /listening|migration/i --json` returns structured hoisted `events` with no duplicate `content`
    let json_logs = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "logs",
            "app",
            "--grep",
            "/listening|migration/i",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(json_logs.status.success());
    let logs_v: Value = serde_json::from_slice(&json_logs.stdout).unwrap();
    assert!(logs_v.get("content").is_none());
    assert_eq!(logs_v["service"], "app");
    assert_eq!(logs_v["events"].as_array().unwrap().len(), 2);

    // 4. `runtree run raw-check` executes `interpolate: false` task preserving literal `${not_expanded}`
    let raw_run = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "run",
            "raw-check",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(raw_run.status.success());
    let raw_v: Value = serde_json::from_slice(&raw_run.stdout).unwrap();
    assert_eq!(raw_v["output"], "RAW_LITERAL_${not_expanded}");

    // 5. Flip the page healthy and run `runtree verify --json` -> exits 0!
    fs::write(&ready_flag, "ok").unwrap();
    let verify_ok = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "verify",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(
        verify_ok.status.success(),
        "verify should pass after fixing page: {}",
        String::from_utf8_lossy(&verify_ok.stdout)
    );
    let verify_v: Value = serde_json::from_slice(&verify_ok.stdout).unwrap();
    assert_eq!(verify_v["passed"], 1);
    assert_eq!(verify_v["failed"], 0);

    // 6. `runtree init --agents-only --force --yes --json` reports `created` then `unchanged`
    let init1 = runtree_cmd(&state_dir)
        .args(["init", "--agents-only", "--force", "--yes", "--json"])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(init1.status.success());
    let init1_v: Value = serde_json::from_slice(&init1.stdout).unwrap();
    assert_eq!(init1_v["changes"][0]["status"], "created");

    let init2 = runtree_cmd(&state_dir)
        .args(["init", "--agents-only", "--force", "--yes", "--json"])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(init2.status.success());
    let init2_v: Value = serde_json::from_slice(&init2.stdout).unwrap();
    assert_eq!(init2_v["changes"][0]["status"], "unchanged");

    // 7. Clean stop & daemon shutdown
    let stop_out = runtree_cmd(&state_dir)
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
    assert!(stop_out.status.success());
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
fn end_to_end_v5_inline_shell_tasks_run_set_dry_run_compact_would_reuse_no_reuse_and_doc_sections()
{
    use std::net::TcpListener;

    let tmp = TempDir::new().unwrap();

    // 1. `runtree docs --section list` & `--section routing` & invalid section
    let list_out = runtree_cmd(&tmp.path().join("test-home"))
        .args(["docs", "--section", "list", "--json"])
        .output()
        .unwrap();
    assert!(list_out.status.success());
    let list_v: Value = serde_json::from_slice(&list_out.stdout).unwrap();
    let sections = list_v["sections"].as_array().unwrap();
    assert!(sections.iter().any(|s| s == "routing"));
    assert!(sections.iter().any(|s| s == "tasks"));

    let sec_out = runtree_cmd(&tmp.path().join("test-home"))
        .args(["docs", "--section", "routing"])
        .output()
        .unwrap();
    assert!(sec_out.status.success());
    let sec_str = String::from_utf8_lossy(&sec_out.stdout);
    assert!(sec_str.contains("route.paths"));
    assert!(!sec_str.contains("Semantic Exit Codes"));

    let bad_sec = runtree_cmd(&tmp.path().join("test-home"))
        .args(["docs", "--section", "does-not-exist", "--json"])
        .output()
        .unwrap();
    assert_eq!(bad_sec.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&bad_sec.stdout).contains("SECTION_NOT_FOUND"));

    // 2. Repo with `.env`, top-level `env:`, inline `shell: python3 -c` multiline task,
    //    and a `scope: repository` service whose detect port is externally bound!
    let repo = tmp.path().join("repo");
    let state_dir = tmp.path().join("state");
    let _daemon_guard = DaemonGuard::for_state_dir(&state_dir);
    fs::create_dir_all(&repo).unwrap();

    // Hold an external TCP listener to simulate already-running Postgres/Redis
    let ext_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let ext_port = ext_listener.local_addr().unwrap().port();
    let marker = tmp.path().join("no_reuse_ran");

    fs::write(
        repo.join(".env"),
        "UNUSED_DOTENV_A=aaa\nUNUSED_DOTENV_B=bbb\nAPP_URL=http://localhost:3000\nCORS_ORIGIN=http://localhost:3000/?key=private-marker\n",
    )
    .unwrap();

    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"
version: 1
project: v5e2e
routing:
  enabled: true
  https: false
  tld: localhost
  port: 1356
services:
  infra:
    environments:
      local:
        envFiles: [.env]
        command: "sh -c 'echo RAN_OWN_CMD > \"{marker}\" && sleep 20'"
        scope: repository
        reuseExternal:
          port: {ext_port}
          matchCwd: false
  web:
    environments:
      local:
        envFiles: [.env]
        command: "sh -c 'sleep 20'"
        route: true
        env:
          APP_URL: "{{{{ url }}}}"
          REDIS_DB: "{{{{ worktree.slot % 16 }}}}"
tasks:
  inline-py:
    envFrom: web
    shell: python3 -c
    interpolate: false
    command: |
      import os
      db = os.environ.get("SCRATCH_DB", "missing")
      print("INLINE_PY_OK db=" + db + " literal=${{keep}} quotes='a'\"b\"")
presets:
  local:
    infra: local
    web: local
defaultPreset: local
"#,
            marker = marker.display(),
            ext_port = ext_port,
        ),
    )
    .unwrap();

    // 3. `runtree start --dry-run --compact --json`:
    //    omits inherited env values and flags infra `wouldReuse`!
    let dry_out = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "start",
            "--dry-run",
            "--compact",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert_eq!(
        dry_out.status.code(),
        Some(0),
        "expected exit 0 dry-run: {}",
        String::from_utf8_lossy(&dry_out.stdout)
    );
    let dry_v: Value = serde_json::from_slice(&dry_out.stdout).unwrap();
    assert_eq!(dry_v["compact"], true);
    assert_eq!(dry_out.stdout.iter().filter(|&&b| b == b'\n').count(), 1);
    assert_eq!(dry_v["verify"]["count"], 0);
    assert!(dry_v.get("runtreeEnv").is_none());
    assert!(!dry_v.to_string().contains("private-marker"));
    let web_svc = &dry_v["services"]["web"];
    assert!(web_svc["url"].is_string());
    for field in ["env", "command", "route"] {
        assert!(web_svc.get(field).is_none());
    }
    let full = cli_json(&repo, &state_dir, &["start", "--dry-run"], 0);
    assert_eq!(full["id"], dry_v["id"]);
    assert_eq!(full["services"]["web"]["env"]["APP_URL"], web_svc["url"]);
    assert!(full["services"]["web"]["command"].is_string());
    assert!(full["services"]["web"]["route"].is_object());

    let infra_svc = &dry_v["services"]["infra"];
    assert_eq!(infra_svc["wouldReuse"], true);
    assert_eq!(infra_svc["ownership"], "external");

    // 4. `runtree run inline-py --set SCRATCH_DB=throwaway_db --json` runs inline python3 with ZERO extra files!
    let run_out = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "run",
            "inline-py",
            "--set",
            "SCRATCH_DB=throwaway_db",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(
        run_out.status.success(),
        "inline-py task failed: stdout={} stderr={}",
        String::from_utf8_lossy(&run_out.stdout),
        String::from_utf8_lossy(&run_out.stderr)
    );
    let run_v: Value = serde_json::from_slice(&run_out.stdout).unwrap();
    assert_eq!(
        run_v["output"],
        "INLINE_PY_OK db=throwaway_db literal=${keep} quotes='a'\"b\""
    );

    // 5. Explicitly start infra's own command instead of reusing the listener.
    let start_no_reuse = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "start",
            "infra=local",
            "--no-external-reuse",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(
        start_no_reuse.status.success(),
        "start --no-external-reuse failed: stdout={} stderr={}",
        String::from_utf8_lossy(&start_no_reuse.stdout),
        String::from_utf8_lossy(&start_no_reuse.stderr)
    );
    let start_v: Value = serde_json::from_slice(&start_no_reuse.stdout).unwrap();
    assert_eq!(start_v["services"]["infra"]["action"], "started");
    std::thread::sleep(std::time::Duration::from_millis(250));
    assert!(
        marker.is_file(),
        "--no-external-reuse should have executed infra's own command"
    );

    drop(ext_listener);
    let stop_out = runtree_cmd(&state_dir)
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
    assert!(stop_out.status.success());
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
fn e2e_v6_schema_aliases_staging_doctor_tcp_probes_and_after_ready() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("v6-repo");
    let state_dir = tmp.path().join("state");
    let _daemon_guard = DaemonGuard::for_state_dir(&state_dir);
    fs::create_dir_all(repo.join("apps/server")).unwrap();
    fs::create_dir_all(&state_dir).unwrap();

    run_git(&repo, &["init", "-b", "main"]);
    run_git(&repo, &["config", "user.email", "dev@example.com"]);
    run_git(&repo, &["config", "user.name", "Dev"]);

    // 1. Schema aliases (`WorktreeConfig` -> `WorktreeHooksConfig`) & fuzzy Did-you-mean suggestion
    let alias_out = runtree_cmd(&state_dir)
        .args(["docs", "--schema", "WorktreeConfig", "--compact"])
        .output()
        .unwrap();
    assert!(alias_out.status.success());
    let alias_v: Value = serde_json::from_slice(&alias_out.stdout).unwrap();
    assert_eq!(alias_v["definition"], "WorktreeHooksConfig");

    let fuzzy_out = runtree_cmd(&state_dir)
        .args(["docs", "--schema", "WorktreeConfg", "--json"])
        .output()
        .unwrap();
    assert_eq!(fuzzy_out.status.code(), Some(3));
    let fuzzy_txt = String::from_utf8_lossy(&fuzzy_out.stdout);
    assert!(
        fuzzy_txt.contains("Did you mean:") && fuzzy_txt.contains("WorktreeHooksConfig"),
        "expected fuzzy suggestion including WorktreeHooksConfig, got: {fuzzy_txt}"
    );

    // 2. Setup repo with mock Redis RESP server, server with `afterReady: [seed]` + `verify:`,
    //    optional missing `.env.qa`, and required missing `.env.staging`!
    let proxy_port = free_port();
    let resp_port = free_port();
    let seed_marker = repo.join("seeded.txt");

    // Local helper module inside apps/server to prove `ready.dir: apps/server` + `ready.envFrom: server` works
    fs::write(
        repo.join("apps/server/probe_helper.py"),
        "import os, sys\nassert os.environ.get('SERVER_PROBE_TOKEN') == 'tok_v6'\nprint('HELPER_OK')\n",
    )
    .unwrap();

    fs::write(
        repo.join("mock_resp.py"),
        format!(
            r#"import socket
s = socket.socket()
s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
s.bind(('127.0.0.1', {resp_port}))
s.listen(8)
while True:
    c, _ = s.accept()
    data = c.recv(64)
    if b'PING' in data:
        c.sendall(b'+PONG\r\n')
    c.close()
"#
        ),
    )
    .unwrap();

    fs::write(
        repo.join("apps/server/api.py"),
        format!(
            r#"import http.server, json, os, socketserver
port = int(os.environ.get('PORT', '8080'))
marker = {marker_repr}
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path == '/health':
            self.send_response(200); self.end_headers(); self.wfile.write(b'{{"status":"ok"}}')
        elif self.path == '/seeded':
            ok = os.path.isfile(marker)
            self.send_response(200 if ok else 503); self.end_headers()
            self.wfile.write(json.dumps({{"seeded": ok}}).encode())
    def do_POST(self):
        if self.path == '/seed':
            with open(marker, 'w') as f: f.write('seeded')
            self.send_response(200); self.end_headers(); self.wfile.write(b'{{"ok":true}}')
    def log_message(self, *a): pass
socketserver.TCPServer.allow_reuse_address = True
with socketserver.TCPServer(('127.0.0.1', port), H) as httpd:
    httpd.serve_forever()
"#,
            marker_repr = serde_json::to_string(seed_marker.to_str().unwrap()).unwrap()
        ),
    )
    .unwrap();

    let yaml = format!(
        r#"version: 1
project: v6e2e
routing:
  enabled: true
  port: {proxy_port}
services:
  cache:
    environments:
      local:
        command: "python3 mock_resp.py"
        scope: repository
        reuseExternal: {{ port: {resp_port}, matchCwd: false }}
        ready:
          tcp: "127.0.0.1:{resp_port}"
          tcpSend: "PING\r\n"
          tcpExpect: "+PONG"
          dir: apps/server
          envFrom: server
          command: "python3 probe_helper.py"
          timeout: 15s
  server:
    environments:
      local:
        dir: apps/server
        command: "python3 api.py"
        dependsOn: [cache]
        afterReady: [seed]
        route: true
        env:
          SERVER_PROBE_TOKEN: "tok_v6"
        ready:
          http: "{{{{ internalUrl }}}}/health"
          json: {{ status: "ok" }}
          timeout: 15s
      qa:
        envFiles: [".env.qa"]
        dir: apps/server
        command: "python3 api.py"

        afterReady: [seed]
        route: true
        env:
          SERVER_PROBE_TOKEN: "tok_v6"
        ready:
          http: "{{{{ internalUrl }}}}/health"
          json: {{ status: "ok" }}
          timeout: 15s
      staging:
        confirm: true
        envFiles: [{{"path": ".env.staging", "required": true}}]
        afterReady: []
        dir: apps/server
        command: "python3 api.py"

        route: true
        env:
          SERVER_PROBE_TOKEN: "tok_v6"
        ready:
          http: "{{{{ internalUrl }}}}/health"
          json: {{ status: "ok" }}
          timeout: 15s
tasks:
  seed:
    envFrom: server
    shell: python3 -c
    interpolate: false
    command: |
      import os, urllib.request
      url = os.environ['RUNTREE_INTERNAL_URL_SERVER'] + '/seed'
      req = urllib.request.Request(url, method='POST')
      with urllib.request.urlopen(req) as r:
          assert r.status == 200
          print('SEED_TASK_OK')
verify:
  check-seeded:
    http: "{{{{ services.server.url }}}}/seeded"
    status: 200
    json: {{ seeded: true }}
presets:
  local:
    cache: local
    server: local
  qa:
    server: qa
  staging:
    server: staging
defaultPreset: local
"#
    );
    fs::write(repo.join("runtree.yaml"), yaml).unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "init"]);

    // 3. `doctor --json` (default local env): stays healthy: true, flags missing `.env.qa` in `missingEnvFilesByEnv`,
    //    puts non-targeted missing required `.env.staging` in `unconfiguredEnvs` (NOT `envErrorsByEnv`)!
    let doc_local = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "doctor",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(
        doc_local.status.success(),
        "doctor local should be healthy: {}",
        String::from_utf8_lossy(&doc_local.stdout)
    );
    let doc_v: Value = serde_json::from_slice(&doc_local.stdout).unwrap();
    assert_eq!(doc_v["healthy"], true);
    assert_eq!(
        doc_v["checks"]["missingEnvFilesByEnv"]["qa"],
        serde_json::json!([".env.qa"])
    );
    assert_eq!(
        doc_v["checks"]["envErrorsByEnv"],
        serde_json::json!({}),
        "non-targeted staging guard should not pollute envErrorsByEnv: {doc_v}"
    );
    assert_eq!(
        doc_v["checks"]["unconfiguredEnvs"]["staging"]["expectedLocally"],
        serde_json::json!(true),
        "expected staging under unconfiguredEnvs: {doc_v}"
    );
    assert!(
        doc_v["checks"]["unconfiguredEnvs"]["staging"]["message"]
            .as_str()
            .unwrap_or("")
            .contains(".env.staging"),
        "expected staging required env message in unconfiguredEnvs: {doc_v}"
    );

    // 4. `doctor -p staging --json` reports staging under `envErrorsByEnv`,
    //    and `start -p staging --dry-run --json` exits with code 2.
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
    assert_eq!(doc_stg_v["healthy"], false);
    assert!(
        doc_stg_v["checks"]["envErrorsByEnv"]["staging"]
            .as_str()
            .unwrap_or("")
            .contains(".env.staging"),
        "targeted staging check must report in envErrorsByEnv: {doc_stg_v}"
    );

    let dry_stg = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "start",
            "-p",
            "staging",
            "--dry-run",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert_eq!(dry_stg.status.code(), Some(2));
    let dry_stg_v: Value = serde_json::from_slice(&dry_stg.stdout).unwrap();
    assert_eq!(dry_stg_v["error"]["code"], "REQUIRED_ENV_FILE_MISSING");

    // 5. Live `runtree start -p local --json`:
    //    - `cache` passes `tcpSend: "PING\r\n"` / `tcpExpect: "+PONG"` + `ready.dir: apps/server` + `ready.envFrom: server`!
    //    - `server` passes `ready.http` + `json`, then automatically runs `afterReady: [seed]`!
    //    - `verify.check-seeded` passes because `afterReady` ran BEFORE `verify:`!
    let start_out = runtree_cmd(&state_dir)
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
        start_out.status.success(),
        "v6 live start failed: stdout={} stderr={}",
        String::from_utf8_lossy(&start_out.stdout),
        String::from_utf8_lossy(&start_out.stderr)
    );
    let start_v: Value = serde_json::from_slice(&start_out.stdout).unwrap();
    assert_eq!(start_v["tasksRan"][0]["taskId"], "seed");
    assert_eq!(start_v["verifyResults"][0]["id"], "check-seeded");
    assert_eq!(start_v["verifyResults"][0]["ok"], true);
    assert!(
        seed_marker.is_file(),
        "afterReady seed task should have run"
    );

    let stop_out = runtree_cmd(&state_dir)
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
    assert!(stop_out.status.success());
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
fn e2e_exec_adhoc_service_and_deployment_commands() {
    let tmp = TempDir::new().unwrap();
    let state_dir = tmp.path().join("state");
    let runtree_home = tmp.path().join("runtree-home");
    let repo = tmp.path().join("exec-repo");
    fs::create_dir_all(repo.join("apps/api")).unwrap();
    let _guard = DaemonGuard::for_state_dir(&state_dir);

    run_git(&repo, &["init", "-b", "main"]);
    run_git(&repo, &["config", "user.email", "dev@example.com"]);
    run_git(&repo, &["config", "user.name", "Dev"]);

    let proxy_port = {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };

    fs::write(
        repo.join("apps/api/server.py"),
        r#"import http.server, os, socketserver
port = int(os.environ["PORT"])
class H(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def do_GET(self):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b"ok")
class Server(socketserver.ThreadingTCPServer):
    allow_reuse_address = True
    daemon_threads = True
Server(("127.0.0.1", port), H).serve_forever()
"#,
    )
    .unwrap();

    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"version: 1
project: execapp
routing:
  port: {proxy_port}
services:
  api:
    environments:
      local:
        envCommand:
          format: json
          ttl: 10m
          command: 'printf ''{{"API_SECRET":"top-secret-exec","REGIONS":{{"eu":"old","us":"https://us.example"}}}}'''
        dir: apps/api
        command: python3 server.py
        route: true
        envExclude: [BLOCKED_VAR]
        env:
          ROOT_ENV_VAR: "root_hello"
          ENV_SCOPE_VAR: "local-only"
          SERVICE_TAG: "api-svc"
          PORT: "3100"
          HOST: "configured-host"
        envJsonPatch:
          REGIONS:
            eu: "{{{{ origin }}}}"
        ready:
          http: "{{{{ internalUrl }}}}/"
          timeout: 15s
      staging:
        envCommand:
          format: json
          ttl: 10m
          command: 'printf ''{{"API_SECRET":"top-secret-exec","REGIONS":{{"eu":"old","us":"https://us.example"}}}}'''
        confirm: true
        dir: apps/api
        command: python3 server.py
        route: true
        envExclude: [BLOCKED_VAR]
        env:
          ROOT_ENV_VAR: "root_hello"
          SERVICE_TAG: "api-svc"
          PORT: "3100"
          HOST: "configured-host"
        envJsonPatch:
          REGIONS:
            eu: "{{{{ origin }}}}"
        ready:
          http: "{{{{ internalUrl }}}}/"
          timeout: 15s
presets:
  local:
    api: local
  staging:
    api: staging
defaultPreset: local
"#
        ),
    )
    .unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "initial"]);

    // Start `api` so live route port is allocated and `envCommand` is warm in daemon RAM cache
    let start = runtree_cmd(&state_dir)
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
        start.status.success(),
        "start failed: {}",
        String::from_utf8_lossy(&start.stdout)
    );
    let start_v: Value = serde_json::from_slice(&start.stdout).unwrap();
    let live_port = start_v["services"]["api"]["port"].as_u64().unwrap();
    let vars = cli_json(&repo, &state_dir, &["env", "api"], 0);
    assert_eq!(vars["variables"]["PORT"], live_port.to_string());
    assert_eq!(vars["variables"]["HOST"], "127.0.0.1");

    // 1. Passthrough mode (`-s api`, no `--json`): streams raw stdout (even when piped!), runs in `apps/api`,
    //    injects live RUNTREE_PORT_API, envCommand, envJsonPatch, --set override, and strips host+env `envExclude`.
    let pass_out = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "exec",
            "-s",
            "api",
            "--set",
            "CLI_OVERRIDE=yes123",
            "--",
            "python3",
            "-c",
            r#"import json, os; print(json.dumps({
                "cwd": os.path.basename(os.getcwd()),
                "port": os.environ.get("RUNTREE_PORT_API"),
                "secret": os.environ.get("API_SECRET"),
                "regions": json.loads(os.environ.get("REGIONS", "{}")),
                "cli": os.environ.get("CLI_OVERRIDE"),
                "blocked": os.environ.get("BLOCKED_VAR"),
                "tag": os.environ.get("SERVICE_TAG"),
            }))"#,
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .env("BLOCKED_VAR", "from-host-shell")
        .output()
        .unwrap();
    assert!(
        pass_out.status.success(),
        "exec passthrough failed: {}",
        String::from_utf8_lossy(&pass_out.stderr)
    );
    let pass_v: Value = serde_json::from_slice(&pass_out.stdout).unwrap();
    assert_eq!(pass_v["cwd"], "api");
    assert_eq!(pass_v["port"], live_port.to_string());
    assert_eq!(pass_v["secret"], "top-secret-exec");
    assert_eq!(pass_v["regions"]["us"], "https://us.example");
    assert_eq!(
        pass_v["regions"]["eu"],
        format!(
            "http://{}.execapp.localhost:{proxy_port}",
            start_v["id"].as_str().unwrap()
        )
    );
    assert_eq!(pass_v["cli"], "yes123");
    assert!(
        pass_v["blocked"].is_null(),
        "envExclude must strip both inherited & host BLOCKED_VAR"
    );
    assert_eq!(pass_v["tag"], "api-svc");

    // 2. Passthrough preserves exact non-zero child exit code (42) with zero spurious wrapper output
    let exit_42 = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "x",
            "-s",
            "api",
            "--",
            "python3",
            "-c",
            "import sys; print('raw-line'); sys.exit(42)",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert_eq!(exit_42.status.code(), Some(42));
    assert_eq!(String::from_utf8_lossy(&exit_42.stdout).trim(), "raw-line");

    // 3. `--shell 'sh -c'` expands resolved env vars & pipes; omitted `-s` runs in worktree root with deployment env
    let root_shell = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "exec",
            "--shell",
            "sh -c",
            "--",
            "printf '%s|%s|%s' \"$(basename \"$PWD\")\" \"$ENV_SCOPE_VAR\" \"$RUNTREE_PORT_API\"",
        ])
        .current_dir(repo.join("apps/api"))
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(root_shell.status.success());
    assert_eq!(
        String::from_utf8_lossy(&root_shell.stdout),
        format!("exec-repo||{live_port}")
    );

    // 4. Explicit `--json` captures & scrubs stdout/stderr separately, and returns exit 7 EXEC_FAILED on failure
    let json_ok = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "exec",
            "--json",
            "-s",
            "api",
            "--shell",
            "sh -c",
            "--",
            "echo \"DATABASE_URL=postgres://u:$API_SECRET@127.0.0.1:5432/db\"; echo 'err-note' >&2",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(json_ok.status.success());
    let json_ok_v: Value = serde_json::from_slice(&json_ok.stdout).unwrap();
    assert_eq!(json_ok_v["ok"], true);
    assert_eq!(json_ok_v["service"], "api");
    assert_eq!(json_ok_v["exitCode"], 0);
    assert!(
        json_ok_v["stdout"]
            .as_str()
            .unwrap()
            .contains("***REDACTED***")
    );
    assert_eq!(json_ok_v["stderr"], "err-note");

    let json_fail = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "exec",
            "--json",
            "-s",
            "api",
            "--shell",
            "sh -c",
            "--",
            "echo 'bad-stderr' >&2; exit 5",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert_eq!(json_fail.status.code(), Some(7));
    let json_fail_v: Value = serde_json::from_slice(&json_fail.stdout).unwrap();
    assert_eq!(json_fail_v["ok"], false);
    assert_eq!(json_fail_v["error"]["code"], "EXEC_FAILED");
    assert_eq!(json_fail_v["error"]["details"]["processExitCode"], 5);
    assert_eq!(json_fail_v["error"]["details"]["stderr"], "bad-stderr");

    // 5. Protected staging env enforces `confirm: true` (exit 4) unless `--yes` or `--dry-run` is passed
    let stg_blocked = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "exec",
            "-p",
            "staging",
            "-s",
            "api",
            "--",
            "echo",
            "nope",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert_eq!(stg_blocked.status.code(), Some(4));

    let stg_dry = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "exec",
            "-p",
            "staging",
            "-s",
            "api",
            "--dry-run",
            "--json",
            "--",
            "echo",
            "preview",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(stg_dry.status.success());
    let dry_v: Value = serde_json::from_slice(&stg_dry.stdout).unwrap();
    assert_eq!(dry_v["dryRun"], true);
    assert_eq!(dry_v["confirmRequired"], true);
    assert_ne!(dry_v["variables"]["API_SECRET"], "top-secret-exec");

    let stg_yes = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "exec",
            "-p",
            "staging",
            "-s",
            "api",
            "--yes",
            "--",
            "echo",
            "confirmed",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert!(stg_yes.status.success());
    assert_eq!(String::from_utf8_lossy(&stg_yes.stdout).trim(), "confirmed");

    // 6. `--timeout` kills slow child process group and returns EXEC_TIMEOUT (exit 6)
    let to_out = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "exec",
            "-s",
            "api",
            "--timeout",
            "200ms",
            "--",
            "sleep",
            "10",
        ])
        .current_dir(&repo)
        .env("RUNTREE_HOME", &runtree_home)
        .output()
        .unwrap();
    assert_eq!(to_out.status.code(), Some(6));
    let to_v: Value = serde_json::from_slice(&to_out.stdout).unwrap();
    assert_eq!(to_v["error"]["code"], "EXEC_TIMEOUT");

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
fn targeted_verify_runs_only_the_requested_check_and_redacts_before_truncation() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    let state = repo.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: retry
services:
  app:
    environments:
      dev:
        command: sleep 40
        env: {API_TOKEN: private-marker-never-print-this-value}
        verify:
          inspect:
            command: |
              printf '%0220d%s' 0 "$API_TOKEN" >&2
              exit 9
verify:
  inspect: {command: touch unrelated}
"#,
    )
    .unwrap();
    let run = cli_json(repo, &state, &["start", "app=dev", "--no-verify"], 0);
    let retry = |name: &str, code| {
        cli_json(
            repo,
            &state,
            &[
                "verify",
                "--id",
                run["id"].as_str().unwrap(),
                "--check",
                name,
            ],
            code,
        )
    };
    assert_eq!(
        retry("missing", 3)["error"]["code"],
        "VERIFY_CHECK_NOT_FOUND"
    );
    let failed = retry("app.inspect", 6);
    assert!(!failed.to_string().contains("private-marker"));
    let checks = failed["error"]["details"]["checks"].as_array().unwrap();
    assert_eq!(checks.len(), 1);
    assert_eq!(
        checks[0]["failure"]["field"],
        "services.app.environments.dev.verify.inspect.command"
    );
    assert_eq!(checks[0]["failure"]["processExitCode"], 9);
    assert!(!repo.join("unrelated").exists());
    assert_eq!(retry("inspect", 0)["passed"], 1);
    assert!(repo.join("unrelated").exists());
}

#[test]
fn status_tracks_ephemeral_last_verify_partial_retries_and_restart_staleness() {
    let tmp = TempDir::new().unwrap();
    let state = tmp.path().join("state");
    let _daemon = DaemonGuard::for_state_dir(&state);
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    let flag_b = repo.join("check_b_ok");
    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"
version: 1
project: verify-track
services:
  app:
    environments:
      local:
        command: "python3 -c 'import time; time.sleep(60)'"
        ready:
          command: "true"
        verify:
          check_a:
            command: "true"
          check_b:
            command: "test -f '{}'"
"#,
            flag_b.display()
        ),
    )
    .unwrap();

    // 1. Initial start fails check_b and retains the run
    let start_err = cli_json(&repo, &state, &["start", "app=local", "--compact"], 6);
    assert_eq!(start_err["error"]["code"], "VERIFY_FAILED");
    let run_id = start_err["error"]["details"]["id"]
        .as_str()
        .unwrap()
        .to_string();

    // 2. Passive status immediately reveals startupReadiness and failed lastVerify on retained run
    let st1 = cli_json(
        &repo,
        &state,
        &["status", "--id", &run_id, "--active", "--compact"],
        0,
    );
    let dep1 = &st1["deployments"][0];
    assert_eq!(dep1["services"]["app"]["startupReadiness"], "passed");
    assert_eq!(dep1["lastVerify"]["status"], "failed");
    assert_eq!(dep1["lastVerify"]["passed"], 1);
    assert_eq!(dep1["lastVerify"]["failed"], 1);
    assert_eq!(dep1["lastVerify"]["configured"], 2);
    assert_eq!(
        dep1["lastVerify"]["failedChecks"],
        serde_json::json!(["app.check_b"])
    );
    assert!(dep1["lastVerify"].get("stale").is_none());

    // 3. Fix check_b and run targeted verify --check app.check_b -> merges to passed (2/2)
    fs::write(&flag_b, "ok").unwrap();
    let v_ok = cli_json(
        &repo,
        &state,
        &["verify", "--id", &run_id, "--check", "app.check_b"],
        0,
    );
    assert_eq!(v_ok["passed"], 1);
    let st2 = cli_json(
        &repo,
        &state,
        &["status", "--id", &run_id, "--active", "--compact"],
        0,
    );
    assert_eq!(st2["deployments"][0]["lastVerify"]["status"], "passed");
    assert_eq!(st2["deployments"][0]["lastVerify"]["passed"], 2);
    assert_eq!(st2["deployments"][0]["lastVerify"]["failed"], 0);

    // 4. Targeted restart skips verify and marks lastVerify stale
    cli_json(
        &repo,
        &state,
        &["restart", "app", "--id", &run_id, "--compact"],
        0,
    );
    let st3 = cli_json(
        &repo,
        &state,
        &["status", "--id", &run_id, "--active", "--compact"],
        0,
    );
    assert_eq!(st3["deployments"][0]["lastVerify"]["stale"], true);
    assert_eq!(
        st3["deployments"][0]["lastVerify"]["staleReason"],
        "service-restarted"
    );

    // 4b. A partial targeted verify after restart keeps stale true until all checks are re-run
    cli_json(
        &repo,
        &state,
        &["verify", "--id", &run_id, "--check", "app.check_b"],
        0,
    );
    let st3b = cli_json(
        &repo,
        &state,
        &["status", "--id", &run_id, "--active", "--compact"],
        0,
    );
    assert_eq!(st3b["deployments"][0]["lastVerify"]["stale"], true);

    // 5. Full verify clears staleness
    cli_json(&repo, &state, &["verify", "--id", &run_id], 0);
    let st4 = cli_json(
        &repo,
        &state,
        &["status", "--id", &run_id, "--active", "--compact"],
        0,
    );
    assert_eq!(st4["deployments"][0]["lastVerify"]["status"], "passed");
    assert!(st4["deployments"][0]["lastVerify"].get("stale").is_none());

    cli_json(&repo, &state, &["stop", "--id", &run_id], 0);
}

#[test]
fn verify_failure_orders_failed_checks_first_and_dry_run_aligns_origin_url_and_inputs() {
    let tmp = TempDir::new().unwrap();
    let state = tmp.path().join("state");
    let _daemon = DaemonGuard::for_state_dir(&state);
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    let proxy_port = free_port();

    install_loopback_server(&repo);
    fs::write(
        repo.join("srv.py"),
        r#"import http.server, os
from loopback import serve
port = int(os.environ["PORT"])
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path in ("/a", "/b"):
            self.send_response(200)
            self.end_headers()
            self.wfile.write(b"ok")
        else:
            self.send_response(503)
            self.end_headers()
            self.wfile.write(b"fail")
    def log_message(self, *args): pass
serve(port, H)
"#,
    )
    .unwrap();
    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"
version: 1
project: phase-order
routing:
  mode: direct
  port: {proxy_port}
  https: false
services:
  app:
    environments:
      local:
        command: "python3 srv.py"
        route:
          path: /app
        prerequisites:
          py:
            command: "python3 --version"
        ready:
          http: "{{{{ origin }}}}/a"
          status: 200
        verify:
          a_pass:
            http: "{{{{ origin }}}}/a"
            status: 200
          b_pass:
            http: "{{{{ origin }}}}/b"
            status: 200
          z_fail:
            http: "{{{{ origin }}}}/fail"
            status: 200
"#
        ),
    )
    .unwrap();

    // 1. explain --compact & --text expose prerequisite and verify counts
    let exp_compact = cli_json(&repo, &state, &["explain", "app=local", "--compact"], 0);
    assert_eq!(exp_compact["prerequisitesCount"], 1);
    assert_eq!(exp_compact["verifyCount"], 3);
    assert!(exp_compact.get("preset").is_none());

    let exp_text = runtree_cmd(&state)
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "explain",
            "app=local",
            "--text",
        ])
        .output()
        .unwrap();
    let exp_stdout = String::from_utf8_lossy(&exp_text.stdout);
    assert!(
        exp_stdout.contains("Checks (prerequisites): 1 configured"),
        "{exp_stdout}"
    );
    assert!(
        exp_stdout.contains("Checks (verify): 3 configured"),
        "{exp_stdout}"
    );

    // 2. Full start --dry-run aligns top-level originUrl with compact dry-run & exposes validation.inputs
    let dry_full = cli_json(&repo, &state, &["start", "app=local", "--dry-run"], 0);
    let dry_compact = cli_json(
        &repo,
        &state,
        &["start", "app=local", "--dry-run", "--compact"],
        0,
    );
    assert!(dry_compact.get("preset").is_none());
    assert_eq!(
        dry_full["services"]["app"]["originUrl"],
        dry_compact["services"]["app"]["originUrl"]
    );
    assert_eq!(
        dry_full["services"]["app"]["url"],
        "http://localhost:<app-port>/app"
    );
    assert_eq!(
        dry_full["services"]["app"]["originUrl"],
        "http://localhost:<app-port>"
    );
    assert!(dry_full["validation"]["inputs"]["checked"].is_array());
    assert!(dry_full["validation"]["inputs"]["configured"].is_array());
    assert!(dry_full["validation"]["inputs"]["unchecked"].is_array());

    // 3. VERIFY_FAILED puts z_fail (failing) at index 0 with full timing, and strips timing on a_pass/b_pass
    let fail = cli_json(&repo, &state, &["start", "app=local", "--compact"], 6);
    assert_eq!(fail["error"]["code"], "VERIFY_FAILED");
    let run_id = fail["error"]["details"]["id"].as_str().unwrap().to_string();
    let checks = fail["error"]["details"]["checks"].as_array().unwrap();
    assert_eq!(checks.len(), 3);
    assert_eq!(checks[0]["id"], "app.z_fail");
    assert_eq!(checks[0]["ok"], false);
    assert!(checks[0]["timing"]["totalMs"].is_u64());
    assert_eq!(checks[1]["ok"], true);
    assert!(checks[1].get("timing").is_none());
    assert_eq!(checks[2]["ok"], true);
    assert!(checks[2].get("timing").is_none());

    // Standalone verify failure also orders failing check first
    let v_fail = cli_json(&repo, &state, &["verify", "--id", &run_id], 6);
    let v_checks = v_fail["error"]["details"]["checks"].as_array().unwrap();
    assert_eq!(v_checks[0]["id"], "app.z_fail");
    assert!(v_checks[0]["timing"]["totalMs"].is_u64());
    assert!(v_checks[1].get("timing").is_none());

    cli_json(&repo, &state, &["stop", "--id", &run_id, "--compact"], 0);
}

#[test]
fn watch_ignore_and_gitignore_suppress_ignored_files() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state = tmp.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    fs::create_dir_all(repo.join("src/ignored_dir")).unwrap();
    fs::create_dir_all(repo.join("src/custom_skip")).unwrap();
    init_preparation_repo(&repo);

    fs::write(repo.join(".gitignore"), "ignored_dir/\n*.tmp\n").unwrap();
    fs::write(repo.join("src/tracked.txt"), "v1\n").unwrap();
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: watch-ignore
routing: { enabled: false }
tasks:
  bump:
    scope: worktree
    watch:
      paths: [src]
      ignore: ["src/custom_skip/**"]
      useGitignore: true
      debounce: 80ms
    command: echo hit >> hits.log
services:
  app:
    environments:
      local:
        command: "sleep 40"
        prepare: [bump]
"#,
    )
    .unwrap();

    let started = cli_json(&repo, &state, &["start", "app=local", "--compact"], 0);
    let run_id = started["id"].as_str().unwrap().to_string();
    let initial_hits = fs::read_to_string(repo.join("hits.log"))
        .unwrap()
        .lines()
        .count();
    assert_eq!(initial_hits, 1);

    // Give watcher a moment to settle, then touch ignored paths only.
    std::thread::sleep(std::time::Duration::from_millis(150));
    fs::write(repo.join("src/ignored_dir/a.txt"), "ignored\n").unwrap();
    fs::write(repo.join("src/scratch.tmp"), "ignored\n").unwrap();
    fs::write(repo.join("src/custom_skip/b.txt"), "ignored\n").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(400));

    let after_ignored = fs::read_to_string(repo.join("hits.log"))
        .unwrap()
        .lines()
        .count();
    assert_eq!(
        after_ignored, initial_hits,
        "ignored files must NOT trigger watched task"
    );

    // Touch tracked file -> must trigger watched task!
    fs::write(repo.join("src/tracked.txt"), "v2\n").unwrap();
    let mut triggered = false;
    for _ in 0..40 {
        let count = fs::read_to_string(repo.join("hits.log"))
            .unwrap_or_default()
            .lines()
            .count();
        if count > initial_hits {
            triggered = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(triggered, "tracked file change must trigger watched task");

    cli_json(&repo, &state, &["stop", "--id", &run_id, "--compact"], 0);
}

#[test]
fn notify_only_sets_stale_clears_on_restart_and_wait_settle_barrier() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state = tmp.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    fs::create_dir_all(repo.join("watched")).unwrap();
    fs::create_dir_all(repo.join("rebuild_src")).unwrap();
    init_preparation_repo(&repo);

    fs::write(repo.join("watched/cfg.txt"), "v1\n").unwrap();
    fs::write(repo.join("rebuild_src/code.txt"), "v1\n").unwrap();

    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: stale-wait
routing: { enabled: false }
tasks:
  rebuild_notice:
    scope: worktree
    watch:
      paths: [watched]
      debounce: 60ms
      notifyOnly: true
    check: cmp -s watched/cfg.txt .cfg_baseline || exit 1
    command: cp watched/cfg.txt .cfg_baseline
  slow_rebuild:
    scope: worktree
    watch:
      paths: [rebuild_src]
      debounce: 60ms
    check: cmp -s rebuild_src/code.txt .code_baseline || exit 1
    command: |
      echo started > .rebuild_started.tmp && mv .rebuild_started.tmp .rebuild_started
      if test -f .slow_mode; then sleep 0.7; fi
      if test -f .very_slow; then sleep 3; fi
      cp rebuild_src/code.txt .code_baseline
      echo rebuilt > .rebuilt_marker.tmp && mv .rebuilt_marker.tmp .rebuilt_marker
services:
  api:
    environments:
      local:
        command: "sleep 40"
        prepare: [rebuild_notice]
  worker:
    environments:
      local:
        command: "sleep 40"
        prepare: [slow_rebuild]
"#,
    )
    .unwrap();

    // 1. Start api with notifyOnly watch task, mutate watched/cfg.txt -> stale: true + staleTasks.
    let api_start = cli_json(&repo, &state, &["start", "api=local", "--compact"], 0);
    let api_id = api_start["id"].as_str().unwrap().to_string();

    std::thread::sleep(std::time::Duration::from_millis(120));
    fs::write(repo.join("watched/cfg.txt"), "v2\n").unwrap();

    let mut became_stale = false;
    for _ in 0..40 {
        let st = cli_json(&repo, &state, &["status", "--id", &api_id, "--compact"], 0);
        let svc = &st["deployments"][0]["services"]["api"];
        if svc["stale"] == true && svc["staleTasks"] == serde_json::json!(["rebuild_notice"]) {
            became_stale = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(
        became_stale,
        "notifyOnly change must surface stale=true and staleTasks"
    );

    // Restarting api clears stale flag.
    cli_json(
        &repo,
        &state,
        &["restart", "api", "--id", &api_id, "--compact"],
        0,
    );
    let after_rs = cli_json(&repo, &state, &["status", "--id", &api_id, "--compact"], 0);
    assert!(
        after_rs["deployments"][0]["services"]["api"]
            .get("stale")
            .is_none(),
        "restarting stale service must clear stale flag: {after_rs}"
    );
    cli_json(&repo, &state, &["stop", "--id", &api_id, "--compact"], 0);

    // 2. `runtree wait` blocks until in-flight watch rebuild finishes and returns settled: true + cursor.
    let w_start = cli_json(&repo, &state, &["start", "worker=local", "--compact"], 0);
    let w_id = w_start["id"].as_str().unwrap().to_string();
    let _ = fs::remove_file(repo.join(".rebuilt_marker"));
    let _ = fs::remove_file(repo.join(".rebuild_started"));
    fs::write(repo.join(".slow_mode"), "1").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(120));

    fs::write(repo.join("rebuild_src/code.txt"), "v2\n").unwrap();
    // Poll until the watched rebuild is actually running before calling `runtree wait`.
    let mut rebuild_started = false;
    for _ in 0..60 {
        if repo.join(".rebuild_started").is_file() {
            rebuild_started = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    assert!(
        rebuild_started,
        "watched slow_rebuild should start after rebuild_src/code.txt changes"
    );
    let waited = cli_json(
        &repo,
        &state,
        &["wait", "--id", &w_id, "--timeout", "10s", "--compact"],
        0,
    );
    assert_eq!(waited["settled"], true);
    assert_eq!(waited["runId"], w_id);
    assert!(waited["cursor"].is_u64());
    assert!(
        repo.join(".rebuilt_marker").is_file(),
        "runtree wait must not return before in-flight watch rebuild writes .rebuilt_marker"
    );

    // 3. `runtree wait --timeout 150ms` fails with WAIT_TIMEOUT (exit 6) during a 3s rebuild.
    let _ = fs::remove_file(repo.join(".slow_mode"));
    let _ = fs::remove_file(repo.join(".rebuild_started"));
    fs::write(repo.join(".very_slow"), "1").unwrap();
    fs::write(repo.join("rebuild_src/code.txt"), "v3\n").unwrap();
    let mut very_slow_started = false;
    for _ in 0..60 {
        if repo.join(".rebuild_started").is_file() {
            very_slow_started = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    assert!(
        very_slow_started,
        "very_slow rebuild should start before wait timeout check"
    );
    let timeout_err = cli_json(
        &repo,
        &state,
        &["wait", "--id", &w_id, "--timeout", "150ms"],
        6,
    );
    assert_eq!(timeout_err["error"]["code"], "WAIT_TIMEOUT");

    cli_json(&repo, &state, &["stop", "--id", &w_id, "--compact"], 0);
}

#[test]
fn watch_triggers_inside_checkout_named_build() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("build");
    let state = tmp.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    fs::create_dir_all(repo.join("src")).unwrap();
    init_preparation_repo(&repo);

    fs::write(repo.join("src/code.txt"), "v1\n").unwrap();
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: build-dir-watch
routing: { enabled: false }
tasks:
  bump:
    scope: worktree
    watch:
      paths: [src]
      debounce: 60ms
    command: echo hit >> hits.log
services:
  app:
    environments:
      local:
        command: "sleep 40"
        prepare: [bump]
"#,
    )
    .unwrap();

    // Before daemon starts (and with no defaultPreset), `runtree wait` must return DAEMON_NOT_RUNNING (not SELECTION_REQUIRED).
    let wait_down = cli_json(&repo, &state, &["wait"], 3);
    assert_eq!(wait_down["error"]["code"], "DAEMON_NOT_RUNNING");

    let started = cli_json(&repo, &state, &["start", "app=local", "--compact"], 0);
    let run_id = started["id"].as_str().unwrap().to_string();
    let initial_hits = fs::read_to_string(repo.join("hits.log"))
        .unwrap()
        .lines()
        .count();
    assert_eq!(initial_hits, 1);

    std::thread::sleep(std::time::Duration::from_millis(120));
    fs::write(repo.join("src/code.txt"), "v2\n").unwrap();
    let mut triggered = false;
    for _ in 0..50 {
        let count = fs::read_to_string(repo.join("hits.log"))
            .unwrap_or_default()
            .lines()
            .count();
        if count > initial_hits {
            triggered = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(80));
    }
    assert!(
        triggered,
        "watch must still trigger when checkout directory itself is named `build`"
    );

    cli_json(&repo, &state, &["stop", "--id", &run_id, "--compact"], 0);
}

fn short_ephemeral_xdg() -> TempDir {
    tempfile::Builder::new()
        .prefix("rtci")
        .tempdir_in("/tmp")
        .expect("short /tmp XDG_RUNTIME_DIR")
}

fn assert_no_ephemeral_dirs(xdg: &std::path::Path) {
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
}

fn pid_is_alive(pid: i32) -> bool {
    Command::new("kill")
        .args(["-0", &pid.to_string()])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn assert_pid_exits(pid: i32, context: &str) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while pid_is_alive(pid) {
        assert!(
            std::time::Instant::now() < deadline,
            "service pid {pid} lingered after {context}"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

#[test]
fn ephemeral_ci_passing_exec_and_start_ephemeral_exec_with_reports_and_clean_teardown() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let home = tmp.path().join("home");
    let xdg = short_ephemeral_xdg();
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&home).unwrap();
    init_preparation_repo(&repo);

    fs::write(
        repo.join("srv.py"),
        r#"import http.server, os, socketserver

with open(".api.pid", "w") as f:
    f.write(str(os.getpid()))

class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        body = b"CI_API_OK"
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

    fs::write(
        repo.join("runtree.yaml"),
        r#"version: 1
project: ci-pass-demo
routing:
  mode: direct
  host: 127.0.0.1
services:
  api:
    environments:
      local:
        command: "python3 srv.py"
        env:
          SVC_ONLY_VAR: "from-api-env"
        route: true
        ready:
          http: "{{ internalUrl }}/health"
          bodyContains: "CI_API_OK"
          timeout: 10s
        verify:
          ping:
            http: "{{ internalUrl }}/ping"
            bodyContains: "CI_API_OK"
presets:
  local:
    api: local
"#,
    )
    .unwrap();

    // 1. `runtree ci -p local -- <cmd>` passes worktree `RUNTREE_URL_API`, writes JUnit + Markdown,
    //    and leaves zero lingering service processes or ephemeral state dirs.
    let junit1 = tmp.path().join("ci1.xml");
    let md1 = tmp.path().join("ci1.md");
    let out1 = Command::new(runtree_bin())
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .env_remove("RUNTREE_HOME")
        .env("HOME", &home)
        .env("XDG_RUNTIME_DIR", xdg.path())
        .args([
            "ci",
            "-p",
            "local",
            "--junit",
            junit1.to_str().unwrap(),
            "--summary-markdown",
            md1.to_str().unwrap(),
            "--json",
            "--",
            "python3",
            "-c",
            "import os, urllib.request; url=os.environ['RUNTREE_URL_API']; body=urllib.request.urlopen(url+'/ok', timeout=5).read().decode(); assert body == 'CI_API_OK', body; print('EXEC_WORKTREE_OK')",
        ])
        .output()
        .unwrap();
    assert_eq!(
        out1.status.code(),
        Some(0),
        "runtree ci failed: stdout={} stderr={}",
        String::from_utf8_lossy(&out1.stdout),
        String::from_utf8_lossy(&out1.stderr)
    );
    let report1: Value = serde_json::from_slice(&out1.stdout).unwrap();
    assert_eq!(report1["ok"], true);
    assert_eq!(report1["exitCode"], 0);
    assert_eq!(report1["startupOk"], true);
    assert_eq!(report1["verifyOk"], true);
    assert_eq!(report1["exec"]["ok"], true);
    assert!(
        report1["exec"]["stdout"]
            .as_str()
            .unwrap_or_default()
            .contains("EXEC_WORKTREE_OK")
    );

    let xml1 = fs::read_to_string(&junit1).unwrap();
    assert!(xml1.starts_with("<?xml version=\"1.0\""), "{xml1}");
    assert!(xml1.contains("failures=\"0\""), "{xml1}");
    assert!(xml1.contains("classname=\"runtree.startup\""), "{xml1}");
    assert!(xml1.contains("classname=\"runtree.verify\""), "{xml1}");
    assert!(xml1.contains("classname=\"runtree.exec\""), "{xml1}");

    let md1_text = fs::read_to_string(&md1).unwrap();
    assert!(md1_text.contains("## runtree CI Summary"), "{md1_text}");
    assert!(md1_text.contains("PASS (exit `0`)"), "{md1_text}");

    let api_pid1: i32 = fs::read_to_string(repo.join(".api.pid"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert_pid_exits(api_pid1, "runtree ci");
    assert_no_ephemeral_dirs(xdg.path());

    // 2. `runtree start -p local --ephemeral --exec -s api -- <cmd>` passes service-specific env,
    //    writes JUnit + Markdown, and tears down cleanly.
    let junit2 = tmp.path().join("ci2.xml");
    let md2 = tmp.path().join("ci2.md");
    let out2 = Command::new(runtree_bin())
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .env_remove("RUNTREE_HOME")
        .env("HOME", &home)
        .env("XDG_RUNTIME_DIR", xdg.path())
        .args([
            "start",
            "-p",
            "local",
            "--ephemeral",
            "--exec",
            "-s",
            "api",
            "--junit",
            junit2.to_str().unwrap(),
            "--summary-markdown",
            md2.to_str().unwrap(),
            "--json",
            "--",
            "sh",
            "-c",
            "test \"$SVC_ONLY_VAR\" = \"from-api-env\" && echo SVC_ENV_OK",
        ])
        .output()
        .unwrap();
    assert_eq!(
        out2.status.code(),
        Some(0),
        "start --ephemeral --exec failed: stdout={} stderr={}",
        String::from_utf8_lossy(&out2.stdout),
        String::from_utf8_lossy(&out2.stderr)
    );
    let report2: Value = serde_json::from_slice(&out2.stdout).unwrap();
    assert_eq!(report2["ok"], true);
    assert_eq!(report2["exec"]["service"], "api");
    assert!(
        fs::read_to_string(&junit2)
            .unwrap()
            .contains("failures=\"0\"")
    );
    assert!(
        fs::read_to_string(&md2)
            .unwrap()
            .contains("PASS (exit `0`)")
    );
    let api_pid2: i32 = fs::read_to_string(repo.join(".api.pid"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert_pid_exits(api_pid2, "start --ephemeral --exec");
    assert_no_ephemeral_dirs(xdg.path());
}

#[test]
fn ephemeral_ci_verify_only_diagnostics_policy_and_verify_failure() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let home = tmp.path().join("home");
    let xdg = short_ephemeral_xdg();
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&home).unwrap();
    init_preparation_repo(&repo);

    fs::write(
        repo.join("srv.py"),
        r#"import http.server, os, socketserver

print("VERIFY_SERVICE_BOOTED", flush=True)

class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path == "/verify" and os.path.exists(".fail_verify"):
            body = b"VERIFY_BROKEN"
            self.send_response(500)
        else:
            body = b"VERIFY_HEALTHY"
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

    fs::write(
        repo.join("runtree.yaml"),
        r#"version: 1
project: ci-verify-only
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
          bodyContains: "VERIFY_HEALTHY"
          timeout: 10s
        verify:
          smoke:
            http: "{{ internalUrl }}/verify"
            bodyContains: "VERIFY_HEALTHY"
"#,
    )
    .unwrap();

    // 1. Passing verify-only under default `--diagnostics-on failure`: exits 0, writes JUnit,
    //    does NOT populate `--diagnostics-dir`.
    let junit_pass = tmp.path().join("verify-pass.xml");
    let diag_default = tmp.path().join("diag-default");
    let pass_out = Command::new(runtree_bin())
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .env_remove("RUNTREE_HOME")
        .env("HOME", &home)
        .env("XDG_RUNTIME_DIR", xdg.path())
        .args([
            "ci",
            "api=local",
            "--junit",
            junit_pass.to_str().unwrap(),
            "--diagnostics-dir",
            diag_default.to_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(
        pass_out.status.code(),
        Some(0),
        "verify-only pass failed: stdout={} stderr={}",
        String::from_utf8_lossy(&pass_out.stdout),
        String::from_utf8_lossy(&pass_out.stderr)
    );
    assert!(
        fs::read_to_string(&junit_pass)
            .unwrap()
            .contains("failures=\"0\"")
    );
    assert!(
        !diag_default.join("summary.json").exists(),
        "default --diagnostics-on failure must not write diagnostics on passing run"
    );
    assert_no_ephemeral_dirs(xdg.path());

    // 2. Passing verify-only under `--diagnostics-on always`: exits 0 and DOES write diagnostics.
    let diag_always = tmp.path().join("diag-always");
    let always_out = Command::new(runtree_bin())
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .env_remove("RUNTREE_HOME")
        .env("HOME", &home)
        .env("XDG_RUNTIME_DIR", xdg.path())
        .args([
            "ci",
            "api=local",
            "--diagnostics-dir",
            diag_always.to_str().unwrap(),
            "--diagnostics-on",
            "always",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(always_out.status.code(), Some(0));
    assert!(diag_always.join("summary.json").is_file());
    assert!(diag_always.join("logs").join("api.log").is_file());
    assert!(diag_always.join("traffic.json").is_file());
    assert_no_ephemeral_dirs(xdg.path());

    // 3. Failing verify check exits with `ExitCode::ReadyTimeout` (6) and populates diagnostics.
    fs::write(repo.join(".fail_verify"), "1").unwrap();
    let junit_fail = tmp.path().join("verify-fail.xml");
    let diag_fail = tmp.path().join("diag-fail");
    let fail_out = Command::new(runtree_bin())
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .env_remove("RUNTREE_HOME")
        .env("HOME", &home)
        .env("XDG_RUNTIME_DIR", xdg.path())
        .args([
            "ci",
            "api=local",
            "--junit",
            junit_fail.to_str().unwrap(),
            "--diagnostics-dir",
            diag_fail.to_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(
        fail_out.status.code(),
        Some(runtree_protocol::ExitCode::ReadyTimeout.as_i32()),
        "expected verify failure exit code 6: stdout={} stderr={}",
        String::from_utf8_lossy(&fail_out.stdout),
        String::from_utf8_lossy(&fail_out.stderr)
    );
    let fail_report: Value = serde_json::from_slice(&fail_out.stdout).unwrap();
    assert_eq!(fail_report["ok"], false);
    assert_eq!(fail_report["verifyOk"], false);
    assert!(
        fs::read_to_string(&junit_fail)
            .unwrap()
            .contains("failures=\"1\"")
    );
    assert!(diag_fail.join("summary.json").is_file());
    assert!(diag_fail.join("logs").join("api.log").is_file());
    assert!(diag_fail.join("traffic.json").is_file());
    let api_log = fs::read_to_string(diag_fail.join("logs").join("api.log")).unwrap();
    assert!(
        api_log.contains("VERIFY_SERVICE_BOOTED"),
        "expected service log capture in diagnostics: {api_log}"
    );
    assert_no_ephemeral_dirs(xdg.path());
}

#[test]
fn ephemeral_ci_failing_command_redacts_secret_canary_across_all_artifacts() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let home = tmp.path().join("home");
    let xdg = short_ephemeral_xdg();
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&home).unwrap();
    init_preparation_repo(&repo);

    let canary = "CANARY_TOP_SECRET_9f8e7d6c5b4a";
    let proxy_port = free_port();

    fs::write(
        repo.join("srv.py"),
        r#"import http.server, os, socketserver

sec = os.environ.get("CANARY_SECRET", "")
print(f"BOOT_LOG token={sec}", flush=True)

class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path.startswith("/boom"):
            body = f"ERROR token={sec}".encode()
            self.send_response(500)
        else:
            body = b"OK"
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

    fs::write(
        repo.join("fail_cmd.py"),
        r#"import os, socket, sys, urllib.parse

sec = os.environ["CANARY_SECRET"]
url = urllib.parse.urlparse(os.environ["RUNTREE_URL_API"])
port = url.port or 80
host = url.hostname
# Send a failing 500 request through the reverse proxy containing the secret in the path.
with socket.create_connection(("127.0.0.1", port), timeout=5) as s:
    req = f"GET /boom/{sec} HTTP/1.1\r\nHost: {host}:{port}\r\nConnection: close\r\n\r\n"
    s.sendall(req.encode())
    s.recv(4096)

print(f"STDOUT_LEAK {sec}", flush=True)
print(f"STDERR_LEAK {sec}", file=sys.stderr, flush=True)
sys.exit(42)
"#,
    )
    .unwrap();

    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"version: 1
project: ci-secret-redact
routing:
  mode: proxy
  https: false
  port: {proxy_port}
services:
  api:
    environments:
      local:
        command: "python3 srv.py"
        envPassthrough: [CANARY_SECRET]
        secrets: [CANARY_SECRET]
        route: true
        ready:
          http: "{{{{ internalUrl }}}}/health"
          bodyContains: "OK"
          timeout: 10s
presets:
  local:
    api: local
"#
        ),
    )
    .unwrap();

    let junit = tmp.path().join("fail.xml");
    let md = tmp.path().join("fail.md");
    let diag = tmp.path().join("diag");
    let out = Command::new(runtree_bin())
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .env_remove("RUNTREE_HOME")
        .env("HOME", &home)
        .env("XDG_RUNTIME_DIR", xdg.path())
        .env("CANARY_SECRET", canary)
        .args([
            "ci",
            "-p",
            "local",
            "-s",
            "api",
            "--junit",
            junit.to_str().unwrap(),
            "--summary-markdown",
            md.to_str().unwrap(),
            "--diagnostics-dir",
            diag.to_str().unwrap(),
            "--json",
            "--",
            "python3",
            "fail_cmd.py",
        ])
        .output()
        .unwrap();

    // Exact command exit code preserved (42).
    assert_eq!(
        out.status.code(),
        Some(42),
        "expected exact command exit code 42: stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );

    let cli_stdout = String::from_utf8_lossy(&out.stdout);
    let cli_stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !cli_stdout.contains(canary),
        "secret canary leaked in CLI stdout: {cli_stdout}"
    );
    assert!(
        !cli_stderr.contains(canary),
        "secret canary leaked in CLI stderr: {cli_stderr}"
    );

    let artifact_files = [
        ("junit.xml", junit),
        ("summary.md", md),
        ("summary.json", diag.join("summary.json")),
        ("logs/api.log", diag.join("logs").join("api.log")),
        ("traffic.json", diag.join("traffic.json")),
    ];
    for (label, path) in &artifact_files {
        assert!(
            path.is_file(),
            "missing artifact {label} at {}",
            path.display()
        );
        let content = fs::read_to_string(path).unwrap();
        assert!(!content.is_empty(), "artifact {label} should not be empty");
        assert!(
            !content.contains(canary),
            "secret canary leaked in {label}: {content}"
        );
    }

    // Confirm redaction actively replaced the canary in captured logs, traffic, JUnit, and summary.
    let redacted = runtree_protocol::REDACTED;
    let api_log = fs::read_to_string(diag.join("logs").join("api.log")).unwrap();
    assert!(api_log.contains(redacted), "{api_log}");
    let traffic = fs::read_to_string(diag.join("traffic.json")).unwrap();
    assert!(traffic.contains(redacted), "{traffic}");
    let summary_json = fs::read_to_string(diag.join("summary.json")).unwrap();
    assert!(summary_json.contains(redacted), "{summary_json}");
    let junit_text = fs::read_to_string(&artifact_files[0].1).unwrap();
    assert!(junit_text.contains(redacted), "{junit_text}");
    assert_no_ephemeral_dirs(xdg.path());

    // Also verify `--text` mode streams redacted stdout/stderr without leaking the canary.
    let text_junit = tmp.path().join("fail-text.xml");
    let text_out = Command::new(runtree_bin())
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .env_remove("RUNTREE_HOME")
        .env("HOME", &home)
        .env("XDG_RUNTIME_DIR", xdg.path())
        .env("CANARY_SECRET", canary)
        .args([
            "ci",
            "--text",
            "-p",
            "local",
            "-s",
            "api",
            "--junit",
            text_junit.to_str().unwrap(),
            "--",
            "python3",
            "fail_cmd.py",
        ])
        .output()
        .unwrap();
    assert_eq!(text_out.status.code(), Some(42));
    let text_stdout = String::from_utf8_lossy(&text_out.stdout);
    let text_stderr = String::from_utf8_lossy(&text_out.stderr);
    assert!(
        !text_stdout.contains(canary),
        "secret canary leaked in --text stdout: {text_stdout}"
    );
    assert!(
        !text_stderr.contains(canary),
        "secret canary leaked in --text stderr: {text_stderr}"
    );
    assert!(
        text_stdout.contains(redacted),
        "expected redacted canary marker in --text stdout: {text_stdout}"
    );
    let text_xml = fs::read_to_string(&text_junit).unwrap();
    assert!(!text_xml.contains(canary), "canary leaked in --text junit");
    assert!(
        text_xml.contains(redacted),
        "expected redacted marker in --text junit"
    );
    assert_no_ephemeral_dirs(xdg.path());
}

#[test]
fn ephemeral_ci_env_passthrough_redacts_and_no_tls_overrides_https() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let home = tmp.path().join("home");
    let xdg = short_ephemeral_xdg();
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&home).unwrap();
    init_preparation_repo(&repo);

    let canary = "CANARY_PT_SECRET_a1b2c3d4e5f6";
    let proxy_port = free_port();

    fs::write(
        repo.join("srv.py"),
        r#"import http.server, os, socketserver

sec = os.environ.get("CANARY_PASSTHROUGH", "")
print(f"BOOT_PASSTHROUGH token={sec}", flush=True)

class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path == "/check":
            body = b"HAS_PT" if sec else b"MISSING_PT"
            self.send_response(200 if sec else 500)
        else:
            body = b"OK"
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

    fs::write(
        repo.join("check_cmd.py"),
        r#"import os, socket, sys, urllib.parse

sec = os.environ["CANARY_PASSTHROUGH"]
url_raw = os.environ["RUNTREE_URL_API"]
assert url_raw.startswith("http://"), f"expected --no-tls http:// URL, got {url_raw}"
url = urllib.parse.urlparse(url_raw)
port = url.port or 80
host = url.hostname
with socket.create_connection(("127.0.0.1", port), timeout=5) as s:
    req = f"GET /check HTTP/1.1\r\nHost: {host}:{port}\r\nConnection: close\r\n\r\n"
    s.sendall(req.encode())
    chunks = []
    while True:
        chunk = s.recv(4096)
        if not chunk:
            break
        chunks.append(chunk)
    resp = b"".join(chunks).decode("utf-8", errors="replace")
assert "HAS_PT" in resp, f"expected CANARY_PASSTHROUGH in service env, got: {resp}"
print(f"EXEC_OUT_PT {sec}", flush=True)
print(f"EXEC_ERR_PT {sec}", file=sys.stderr, flush=True)
if len(sys.argv) > 1 and sys.argv[1] == "fail":
    sys.exit(7)
"#,
    )
    .unwrap();

    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"version: 1
project: ci-pt-notls
routing:
  mode: proxy
  https: true
  port: {proxy_port}
services:
  api:
    environments:
      local:
        command: "python3 srv.py"
        secrets: [CANARY_PASSTHROUGH]
        route: true
        ready:
          http: "{{{{ internalUrl }}}}/health"
          bodyContains: "OK"
          timeout: 10s
presets:
  local:
    api: local
"#
        ),
    )
    .unwrap();

    let redacted = runtree_protocol::REDACTED;

    // 1. Passing `runtree ci --no-tls --env-passthrough CANARY_PASSTHROUGH` succeeds on an
    //    `https: true` repo and redacts the passthrough secret across JSON + diagnostics + reports.
    let junit_ok = tmp.path().join("pt-ok.xml");
    let md_ok = tmp.path().join("pt-ok.md");
    let diag_ok = tmp.path().join("pt-ok-diag");
    let out_ok = runtree_cmd(&home)
        .current_dir(&repo)
        .env("XDG_RUNTIME_DIR", xdg.path())
        .env("CANARY_PASSTHROUGH", canary)
        .args([
            "ci",
            "-p",
            "local",
            "--no-tls",
            "--env-passthrough",
            "CANARY_PASSTHROUGH",
            "--junit",
            junit_ok.to_str().unwrap(),
            "--summary-markdown",
            md_ok.to_str().unwrap(),
            "--diagnostics-dir",
            diag_ok.to_str().unwrap(),
            "--diagnostics-on",
            "always",
            "--json",
            "--",
            "python3",
            "check_cmd.py",
        ])
        .output()
        .unwrap();
    assert_eq!(
        out_ok.status.code(),
        Some(0),
        "ci --no-tls --env-passthrough failed: stdout={} stderr={}",
        String::from_utf8_lossy(&out_ok.stdout),
        String::from_utf8_lossy(&out_ok.stderr)
    );
    let ok_stdout = String::from_utf8_lossy(&out_ok.stdout);
    let ok_stderr = String::from_utf8_lossy(&out_ok.stderr);
    assert!(
        !ok_stdout.contains(canary),
        "canary leaked in JSON: {ok_stdout}"
    );
    assert!(
        !ok_stderr.contains(canary),
        "canary leaked in stderr: {ok_stderr}"
    );
    assert!(
        ok_stdout.contains(redacted),
        "expected redacted output: {ok_stdout}"
    );
    let ok_log = fs::read_to_string(diag_ok.join("logs").join("api.log")).unwrap();
    assert!(
        !ok_log.contains(canary),
        "canary leaked in api.log: {ok_log}"
    );
    assert!(
        ok_log.contains(redacted),
        "expected redacted api.log: {ok_log}"
    );
    assert_no_ephemeral_dirs(xdg.path());

    // 2. Failing `runtree ci --no-tls --env-passthrough CANARY_PASSTHROUGH` redacts across
    //    `--junit`, `--summary-markdown`, `--diagnostics-dir`, and `--json`.
    let junit_fail = tmp.path().join("pt-fail.xml");
    let md_fail = tmp.path().join("pt-fail.md");
    let diag_fail = tmp.path().join("pt-fail-diag");
    let out_fail = runtree_cmd(&home)
        .current_dir(&repo)
        .env("XDG_RUNTIME_DIR", xdg.path())
        .env("CANARY_PASSTHROUGH", canary)
        .args([
            "ci",
            "-p",
            "local",
            "--no-tls",
            "--env-passthrough",
            "CANARY_PASSTHROUGH",
            "--junit",
            junit_fail.to_str().unwrap(),
            "--summary-markdown",
            md_fail.to_str().unwrap(),
            "--diagnostics-dir",
            diag_fail.to_str().unwrap(),
            "--json",
            "--",
            "python3",
            "check_cmd.py",
            "fail",
        ])
        .output()
        .unwrap();
    assert_eq!(out_fail.status.code(), Some(7));
    let fail_stdout = String::from_utf8_lossy(&out_fail.stdout);
    let fail_stderr = String::from_utf8_lossy(&out_fail.stderr);
    assert!(
        !fail_stdout.contains(canary),
        "canary leaked in fail JSON: {fail_stdout}"
    );
    assert!(
        !fail_stderr.contains(canary),
        "canary leaked in fail stderr: {fail_stderr}"
    );
    assert!(
        fail_stdout.contains(redacted),
        "expected redacted fail JSON: {fail_stdout}"
    );

    for (label, path) in [
        ("junit.xml", junit_fail.clone()),
        ("summary.md", md_fail.clone()),
        ("summary.json", diag_fail.join("summary.json")),
        ("logs/api.log", diag_fail.join("logs").join("api.log")),
    ] {
        let content = fs::read_to_string(&path).unwrap();
        assert!(
            !content.contains(canary),
            "canary leaked in {label}: {content}"
        );
    }
    let junit_fail_xml = fs::read_to_string(&junit_fail).unwrap();
    assert!(
        junit_fail_xml.contains(redacted),
        "expected redacted marker in JUnit XML: {junit_fail_xml}"
    );
    assert_no_ephemeral_dirs(xdg.path());
}

#[test]
fn start_ephemeral_exec_text_mode_redacts_stdio_and_captures_junit() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let home = tmp.path().join("home");
    let xdg = short_ephemeral_xdg();
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&home).unwrap();
    init_preparation_repo(&repo);

    let canary = "CANARY_START_EXEC_TEXT_776655443322";
    let redacted = runtree_protocol::REDACTED;

    fs::write(
        repo.join("srv.py"),
        r#"import http.server, os, socketserver

class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        body = b"OK"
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

    fs::write(
        repo.join("runtree.yaml"),
        r#"version: 1
project: start-eph-text
routing:
  mode: direct
  host: 127.0.0.1
services:
  api:
    environments:
      local:
        command: "python3 srv.py"
        envPassthrough: [CANARY_SECRET]
        secrets: [CANARY_SECRET]
        route: true
        ready:
          http: "{{ internalUrl }}/health"
          bodyContains: "OK"
          timeout: 10s
presets:
  local:
    api: local
"#,
    )
    .unwrap();

    let junit = tmp.path().join("start-exec-text.xml");
    let out = runtree_cmd(&home)
        .current_dir(&repo)
        .env("XDG_RUNTIME_DIR", xdg.path())
        .env("CANARY_SECRET", canary)
        .args([
            "start",
            "-p",
            "local",
            "--ephemeral",
            "--exec",
            "--text",
            "--junit",
            junit.to_str().unwrap(),
            "--",
            "python3",
            "-c",
            "import os, sys; s = os.environ['CANARY_SECRET']; print(f'TEXT_STDOUT_LINE {s}', flush=True); print(f'TEXT_STDERR_LINE {s}', file=sys.stderr, flush=True); sys.exit(9)",
        ])
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(9),
        "expected child exit code 9: stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !stdout.contains(canary),
        "canary leaked in stdout: {stdout}"
    );
    assert!(
        !stderr.contains(canary),
        "canary leaked in stderr: {stderr}"
    );
    assert!(
        stdout.contains("TEXT_STDOUT_LINE") && stdout.contains(redacted),
        "expected redacted stdout line: {stdout}"
    );
    assert!(
        stderr.contains("TEXT_STDERR_LINE") && stderr.contains(redacted),
        "expected redacted stderr line: {stderr}"
    );

    let xml = fs::read_to_string(&junit).unwrap();
    assert!(xml.contains("classname=\"runtree.exec\""), "{xml}");
    assert!(xml.contains("failures=\"1\""), "{xml}");
    assert!(!xml.contains(canary), "canary leaked in JUnit XML: {xml}");
    assert!(
        xml.contains("TEXT_STDOUT_LINE")
            && xml.contains("TEXT_STDERR_LINE")
            && xml.contains(redacted),
        "expected captured redacted exec output in JUnit XML: {xml}"
    );
    assert_no_ephemeral_dirs(xdg.path());
}

#[test]
fn verify_distinguishes_exited_runner_from_failed_live_check() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state = tmp.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    fs::create_dir_all(&repo).unwrap();
    init_preparation_repo(&repo);

    // Server supporting three modes against the exact same HTTP `/check` verify probe:
    // - `live`: stays alive and returns HTTP 500 on `/check`
    // - `exit-on-first`: passes `/ready`, returns HTTP 500 on first `/check`, then exits 1
    // - `exit-on-second`: passes `/ready` and first `/check` (200), then returns HTTP 500 and exits 1 on second `/check`
    fs::write(
        repo.join("srv.py"),
        r#"import http.server, os, sys, threading

mode = sys.argv[1]
port = int(os.environ["PORT"])
check_hits = 0

class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        global check_hits
        if self.path == "/ready":
            self.send_response(200)
            self.end_headers()
            self.wfile.write(b"ready")
            return
        if self.path == "/check":
            check_hits += 1
            if mode == "live":
                print("LIVE_CHECK_500", flush=True)
                self.send_response(500)
                self.end_headers()
                self.wfile.write(b"still alive")
                return
            if mode == "exit-on-first":
                print("CRASH_ON_VERIFY_START", flush=True)
                self.send_response(500)
                self.end_headers()
                self.wfile.write(b"crashing now")
                self.wfile.flush()
                os._exit(1)
            if mode == "exit-on-second":
                if check_hits == 1:
                    self.send_response(200)
                    self.end_headers()
                    self.wfile.write(b"ok")
                    return
                print("CRASH_ON_STANDALONE_VERIFY", flush=True)
                self.send_response(500)
                self.end_headers()
                self.wfile.write(b"crashing on retry")
                self.wfile.flush()
                os._exit(1)
        self.send_response(404)
        self.end_headers()

    def log_message(self, *args):
        pass

http.server.ThreadingHTTPServer(("127.0.0.1", port), Handler).serve_forever()
"#,
    )
    .unwrap();

    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: verify-exited-vs-live
routing: { mode: direct, host: 127.0.0.1 }
services:
  app:
    environments:
      live:
        command: "python3 srv.py live"
        stdio: pipe
        route: true
        ready: { http: "{{ origin }}/ready", timeout: 10s }
        verify:
          check: { http: "{{ origin }}/check", status: 200, timeout: 5s }
      crash_start:
        command: "python3 srv.py exit-on-first"
        stdio: pipe
        route: true
        ready: { http: "{{ origin }}/ready", timeout: 10s }
        verify:
          check: { http: "{{ origin }}/check", status: 200, timeout: 5s }
      crash_standalone:
        command: "python3 srv.py exit-on-second"
        stdio: pipe
        route: true
        ready: { http: "{{ origin }}/ready", timeout: 10s }
        verify:
          check: { http: "{{ origin }}/check", status: 200, timeout: 5s }
"#,
    )
    .unwrap();

    // 1. Live runner failing `/check`: preserves the targeted `runtree verify --id ... --check ...` retry hint.
    let live_start = cli_json(&repo, &state, &["start", "app=live", "--compact"], 6);
    assert_eq!(live_start["error"]["code"], "VERIFY_FAILED");
    assert!(
        live_start["error"]["details"]["runnerState"].is_null(),
        "live failure must not claim runner exited: {live_start}"
    );
    let live_id = live_start["error"]["details"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let live_hint = live_start["error"]["hint"].as_str().unwrap_or("");
    assert!(
        live_hint.contains(&format!("runtree verify --id {live_id} --check app.check")),
        "expected live targeted retry hint: {live_hint}"
    );
    let live_retry = cli_json(
        &repo,
        &state,
        &["verify", "--id", &live_id, "--check", "app.check"],
        6,
    );
    assert_eq!(live_retry["error"]["code"], "VERIFY_FAILED");
    assert!(
        live_retry["error"]["hint"]
            .as_str()
            .unwrap_or("")
            .contains(&format!("runtree verify --id {live_id} --check app.check"))
    );
    cli_json(&repo, &state, &["stop", "--id", &live_id, "--compact"], 0);

    // 2. Exited runner failing `/check` during `start`: surfaces `runnerState: "exited"` with logs + restart/start
    //    hint (not `verify --check`), and a follow-up `verify --id` returns `SERVICE_NOT_RUNNING` with `runnerState: "exited"`.
    let crash_start = cli_json(&repo, &state, &["start", "app=crash_start", "--compact"], 6);
    assert_eq!(crash_start["error"]["code"], "VERIFY_FAILED");
    let crash_id = crash_start["error"]["details"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    // Wait briefly so the daemon reaps the exited child before checking follow-up `verify`.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let st = cli_json(
            &repo,
            &state,
            &["status", "--id", &crash_id, "--compact"],
            0,
        );
        if st["deployments"][0]["services"]["app"]["state"] == "stopped" {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "expected app runner to transition to stopped: {st}"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    if crash_start["error"]["details"]["runnerState"] == "exited" {
        let hint = crash_start["error"]["hint"].as_str().unwrap_or("");
        assert!(
            hint.contains(&format!("runtree logs app --id {crash_id} --text")),
            "{hint}"
        );
        assert!(
            hint.contains(&format!("runtree restart app --id {crash_id}")),
            "{hint}"
        );
        assert!(!hint.contains("runtree verify --id"), "{hint}");
    }
    let follow_up = cli_json(
        &repo,
        &state,
        &["verify", "--id", &crash_id, "--check", "app.check"],
        3,
    );
    assert_eq!(follow_up["error"]["code"], "SERVICE_NOT_RUNNING");
    assert_eq!(follow_up["error"]["details"]["runnerState"], "exited");
    assert_eq!(
        follow_up["error"]["details"]["exitedServices"][0]["service"],
        "app"
    );
    assert_eq!(
        follow_up["error"]["details"]["exitedServices"][0]["exitCode"],
        1
    );
    let follow_hint = follow_up["error"]["hint"].as_str().unwrap_or("");
    assert!(
        follow_hint.contains(&format!("runtree logs app --id {crash_id} --text")),
        "{follow_hint}"
    );
    assert!(
        follow_hint.contains(&format!("runtree restart app --id {crash_id}")),
        "{follow_hint}"
    );
    assert!(follow_hint.contains("runtree start "), "{follow_hint}");
    assert!(!follow_hint.contains("runtree verify "), "{follow_hint}");
    cli_json(&repo, &state, &["stop", "--id", &crash_id, "--compact"], 0);

    // 3. Runner that stays live during `start`, then exits during standalone `runtree verify --id`:
    let ok_start = cli_json(
        &repo,
        &state,
        &["start", "app=crash_standalone", "--compact"],
        0,
    );
    let standalone_id = ok_start["id"].as_str().unwrap().to_string();
    let crashed_verify = cli_json(
        &repo,
        &state,
        &["verify", "--id", &standalone_id, "--check", "app.check"],
        6,
    );
    assert_eq!(crashed_verify["error"]["code"], "VERIFY_FAILED");
    // Re-check: if the process exited before the post-verify pane query, verify reports exited directly;
    // otherwise a subsequent verify reports SERVICE_NOT_RUNNING with runnerState="exited".
    let retry_after_crash = cli_json(
        &repo,
        &state,
        &["verify", "--id", &standalone_id, "--check", "app.check"],
        3,
    );
    assert_eq!(retry_after_crash["error"]["code"], "SERVICE_NOT_RUNNING");
    assert_eq!(
        retry_after_crash["error"]["details"]["runnerState"],
        "exited"
    );
    cli_json(
        &repo,
        &state,
        &["stop", "--id", &standalone_id, "--compact"],
        0,
    );
}
