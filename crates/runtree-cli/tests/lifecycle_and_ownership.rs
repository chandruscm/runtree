mod common;

use common::*;
use serde_json::Value;
use std::fs;
use std::net::TcpListener;
use std::path::Path;
use std::process::Command;
use tempfile::TempDir;

#[test]
fn scopes_follow_run_checkout_and_repository_with_last_owner_cleanup() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let linked = tmp.path().join("linked");
    let state = tmp.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    fs::create_dir(&repo).unwrap();
    run_git(&repo, &["init", "-b", "main"]);
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: scopes
contexts: {channel: {first: {}, second: {}}}
services:
  app:
    environments:
      a: {command: sleep 40, bind: {channel: first}, ports: [stream]}
      b: {command: sleep 40, bind: {channel: second}, ports: [stream]}
  builder:
    environments:
      dev: {command: sleep 40, scope: worktree, ports: [rpc]}
  tunnel:
    environments:
      dev: {command: sleep 40, scope: repository}
      same: {command: sleep 40, scope: repository, env: {NAME: "{{ contexts.channel.name }}"}}
"#,
    )
    .unwrap();
    run_git(&repo, &["add", "."]);
    run_git(
        &repo,
        &[
            "-c",
            "user.name=Dev",
            "-c",
            "user.email=d@example.org",
            "commit",
            "-m",
            "fixture",
        ],
    );
    run_git(
        &repo,
        &["worktree", "add", "--detach", linked.to_str().unwrap()],
    );
    let start = |dir: &Path, app: &str| {
        cli_json(dir, &state, &["start", app, "builder=dev", "tunnel=dev"], 0)
    };
    let a = start(&repo, "app=a");
    let b = start(&repo, "app=b");
    let c = start(&linked, "app=a");
    let d = start(&linked, "app=b");
    let pid = |v: &Value, id: &str| v["services"][id]["pid"].as_u64().unwrap();
    let runs = [&a, &b, &c, &d];
    for (i, run) in runs.iter().enumerate() {
        let port = |v: &Value| v["services"]["app"]["ports"]["stream"].as_u64().unwrap();
        for other in &runs[..i] {
            assert_ne!(run["id"], other["id"]);
            assert_ne!(pid(run, "app"), pid(other, "app"));
            assert_ne!(port(run), port(other));
        }
    }
    assert_eq!(pid(&c, "builder"), pid(&d, "builder"));
    assert_eq!(pid(&a, "builder"), pid(&b, "builder"));
    assert_ne!(pid(&a, "builder"), pid(&c, "builder"));
    assert_eq!(pid(&a, "tunnel"), pid(&c, "tunnel"));
    assert_eq!(pid(&a, "tunnel"), pid(&d, "tunnel"));
    // Sharing depends on the resolved launch, even when a context is the only difference.
    let e = cli_json(&repo, &state, &["start", "app=a", "tunnel=same"], 0);
    let conflict = cli_json(&linked, &state, &["start", "app=b", "tunnel=same"], 5);
    assert_eq!(conflict["error"]["code"], "SERVICE_CONFIG_CHANGED");
    let f = cli_json(&linked, &state, &["start", "app=a", "tunnel=same"], 0);
    assert_eq!(pid(&e, "tunnel"), pid(&f, "tunnel"));
    let stop = |dir: &Path, v: &Value| {
        cli_json(
            dir,
            &state,
            &["stop", "--force", "--id", v["id"].as_str().unwrap()],
            0,
        )
    };
    assert_eq!(
        stop(&repo, &a)["services"]["builder"]["action"],
        "kept-shared"
    );
    assert_eq!(stop(&repo, &b)["services"]["builder"]["action"], "stopped");
    assert_eq!(
        stop(&linked, &d)["services"]["builder"]["action"],
        "kept-shared"
    );
    assert_eq!(stop(&linked, &c)["services"]["tunnel"]["action"], "stopped");
    assert_eq!(
        stop(&repo, &e)["services"]["tunnel"]["action"],
        "kept-shared"
    );
    assert_eq!(stop(&linked, &f)["services"]["tunnel"]["action"], "stopped");
}

#[test]
fn contexts_do_not_transfer_ownership_of_external_listeners() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let linked = tmp.path().join("linked");
    let state = tmp.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    fs::create_dir(&repo).unwrap();
    init_preparation_repo(&repo);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    run_git(
        &repo,
        &["worktree", "add", "--detach", linked.to_str().unwrap()],
    );
    let config = r#"
version: 1
project: reuse
contexts: {channel: {first: {}}}
services:
  device:
    environments:
      one:
        bind: {channel: first}
        command: exit 1
        scope: repository
        reuseExternal: {port: PORT, matchCwd: false}
        ready: {command: 'test "{{ contexts.channel.name }}" = first'}
"#
    .replace("PORT", &address.port().to_string());
    let roots = [&repo, &linked];
    let runs = roots.map(|dir| {
        fs::write(dir.join("runtree.yaml"), &config).unwrap();
        let run = cli_json(dir, &state, &["start", "device=one"], 0);
        assert_eq!(run["services"]["device"]["ownership"], "external");
        run
    });
    for (dir, run) in roots.into_iter().zip(runs) {
        let stopped = cli_json(
            dir,
            &state,
            &["stop", "--id", run["id"].as_str().unwrap(), "--force"],
            0,
        );
        assert_eq!(stopped["services"]["device"]["action"], "kept-external");
        std::net::TcpStream::connect(address).unwrap();
    }
}

#[test]
fn concurrent_combinations_keep_distinct_runners_and_exact_shared_owners() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    let state = repo.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let config = r#"
version: 1
project: combos
services:
  app:
    environments:
      local:
        command: sleep 40
        dependsOn: [cache]
        env: {SOURCE: "{{ services.api.origin }}", LABEL: "{{ services.data.exports.name }}"}
  cache:
    environments:
      local: {scope: repository, command: sleep 40}
  data:
    environments:
      test: {exports: {name: sample}}
  api:
    environments:
      stage:
        url: "https://stage.example.test/api"
        envCommand: { command: 'echo "CHECK_PATH=ok"', sensitive: false }
        links: {check: "{{ origin }}/{{ env.CHECK_PATH }}"}
        prerequisites: {session: {command: "true"}}
      prod: {url: "https://prod.example.test", confirm: true}
presets:
  ui: {app: local, api: stage, cache: local, data: test}
defaultPreset: ui
"#;
    fs::write(repo.join("runtree.yaml"), config).unwrap();
    let run = |args: &[&str], exit| cli_json(repo, &state, args, exit);
    let doctor = run(&["doctor", "--services", "--select", "api=stage"], 0);
    assert_eq!(doctor["checks"]["prerequisites"][0]["id"], "api.session");
    let other = run(&["doctor", "--services", "--select", "api=prod"], 0);
    assert!(
        other["checks"]["prerequisites"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    for args in [
        &["start", "-p", "ui", "api=prod"][..],
        &["explain", "-p", "ui", "api=prod"],
        &["start", "-p", "ui", "--select", "api=stage", "-i"],
        &["doctor", "-p", "ui", "--select", "api=stage"],
        &["start", "app=local", "--select", "app=local"],
        &["--select", "api=prod", "start", "--select", "api=stage"],
        &["-p", "ui", "start", "-p", "ui"],
        &["--id", "one", "stop", "--id", "two"],
        &["--select", "api=stage", "stop", "--all"],
    ] {
        assert_eq!(run(args, 2)["error"]["code"], "SELECTION_CONFLICT");
    }
    let combined = run(
        &[
            "--select",
            "api=prod",
            "start",
            "--select",
            "data=test",
            "--dry-run",
        ],
        0,
    );
    assert_eq!(
        combined["selections"],
        serde_json::json!({"api":"prod","data":"test"})
    );
    assert_eq!(combined["confirmRequired"], true);
    for arg in ["cache", "app=", "=local", "cache=local=other"] {
        assert_eq!(
            run(&["start", arg], 2)["error"]["code"],
            "INVALID_SELECTION"
        );
    }
    let prod = |args: &[&str], code| {
        let mut start = vec!["start", "app=local", "api=prod", "cache=local", "data=test"];
        start.extend_from_slice(args);
        run(&start, code)
    };
    assert_eq!(prod(&[], 4)["error"]["details"]["protected"][0], "api=prod");
    let first = run(&["start", "--compact"], 0);
    let plan = run(&["explain"], 0);
    assert_eq!(plan["id"], first["id"]);
    assert_eq!(plan["services"]["cache"]["ownership"], "shared");
    assert_eq!(run(&["explain", "-p", "ui"], 0), plan);
    let second = prod(&["-y", "--compact"], 0);
    let a = first["id"].as_str().unwrap();
    let b = second["id"].as_str().unwrap();
    assert_ne!(a, b);
    let services = &second["services"];
    assert_ne!(first["services"]["app"]["pid"], services["app"]["pid"]);
    assert_eq!(first["services"]["cache"]["pid"], services["cache"]["pid"]);
    assert_eq!(services["cache"]["ownership"], "shared");
    assert_eq!(services["api"]["ownership"], "remote");
    assert_eq!(services["data"]["ownership"], "configuration");
    let same = run(
        &[
            "start",
            "api=prod",
            "app=local",
            "data=test",
            "cache=local",
            "--compact",
            "--no-external-reuse",
            "-y",
        ],
        0,
    );
    assert_eq!(same["id"], b);
    assert_eq!(same["services"]["app"]["pid"], services["app"]["pid"]);
    assert_eq!(run(&["status", "--active"], 0)["activeDeploymentCount"], 2);
    assert_eq!(run(&["stop"], 5)["error"]["code"], "AMBIGUOUS_RUN");
    assert_eq!(
        run(&["env", "app", "--id", b], 0)["variables"]["SOURCE"],
        "https://prod.example.test"
    );
    assert_eq!(
        run(&["restart", "api", "--id", b, "-y"], 5)["error"]["code"],
        "SERVICE_NOT_MANAGED"
    );
    run(&["stop", "--id", a], 0);
    assert_eq!(
        run(&["status", "--id", b, "--compact"], 0)["deployments"][0]["services"]["cache"]["pid"],
        services["cache"]["pid"]
    );
    fs::write(
        repo.join("runtree.yaml"),
        config.replace("sleep 40", "sleep 30"),
    )
    .unwrap();
    assert_eq!(
        prod(&["--dry-run"], 5)["error"]["code"],
        "SERVICE_CONFIG_CHANGED"
    );
    assert_eq!(prod(&["-y"], 5)["error"]["code"], "SERVICE_CONFIG_CHANGED");
    let changed = config
        .replace(
            "cache: local, data: test",
            "cache: local, data: test, extra: local",
        )
        .replace("dependsOn: [cache]", "dependsOn: [cache, extra]")
        .replace(
            "  cache:\n",
            "  extra:\n    environments: {local: {command: sleep 40}}\n  cache:\n",
        );
    fs::write(repo.join("runtree.yaml"), changed).unwrap();
    let recorded = run(&["status", "--id", b, "--compact"], 0);
    assert_eq!(recorded["deployments"][0]["id"], b);
    assert_eq!(
        recorded["deployments"][0]["selections"],
        second["selections"]
    );
    assert_eq!(
        run(&["restart", "--id", b, "-y"], 5)["error"]["code"],
        "RUN_CONFIG_CHANGED"
    );
    let first_logs = run(&["logs", "app", "--id", b], 0);
    assert_eq!(first_logs["runId"], b);
    assert_eq!(first_logs["service"], "app");
    fs::write(repo.join("runtree.yaml"), "invalid: [").unwrap();
    let second_logs = run(&["logs", "app", "--id", b], 0);
    assert_eq!(second_logs["runId"], b);
    assert_eq!(second_logs["service"], "app");
    assert_eq!(
        run(&["status", "--id", b, "--compact"], 0)["deployments"][0]["services"]["app"]["pid"],
        services["app"]["pid"]
    );
    run(&["stop", "app", "--id", b], 0);
    assert_eq!(
        run(&["status", "--id", b, "--compact"], 0)["deployments"][0]["services"]["cache"]["pid"],
        services["cache"]["pid"]
    );
    run(&["stop", "--id", b], 0);
    assert_eq!(run(&["daemon", "status"], 0)["daemon"]["paneCount"], 0);
    fs::write(repo.join("runtree.yaml"), config).unwrap();
    let remote = run(&["start", "api=stage", "--save-preset", "personal-api"], 0);
    let url = run(&["url", "api", "--id", remote["id"].as_str().unwrap()], 0);
    assert_eq!(url["origin"], "https://stage.example.test");
    assert_eq!(url["url"], "https://stage.example.test/api");
    assert_eq!(
        run(&["url", "check"], 0)["url"],
        "https://stage.example.test/ok"
    );
    assert_eq!(run(&["start", "-p", "personal-api"], 0)["id"], remote["id"]);
    assert_eq!(
        run(&["start", "--save-preset", "personal-api"], 5)["error"]["code"],
        "PRESET_EXISTS"
    );
    assert_eq!(
        fs::read_to_string(repo.join("runtree.yaml")).unwrap(),
        config
    );
    run(&["init", "--agents-only", "--yes"], 0);
    let guide = fs::read_to_string(repo.join(".agents/skills/runtree/SKILL.md")).unwrap();
    assert!(!guide.contains("personal-api"));
    assert!(guide.contains("runtree start -p ui"));
    assert_eq!(
        run(&["status", "--active", "--compact"], 0)["deployments"][0]["id"],
        remote["id"]
    );
    run(&["stop", "--all"], 0);
    assert_eq!(run(&["status", "--active"], 0)["activeDeploymentCount"], 0);
}

#[test]
fn preset_free_checkout_supports_machine_checks_and_explicit_runs() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    run_git(repo, &["init", "-b", "main"]);
    run_git(
        repo,
        &[
            "-c",
            "user.name=Dev",
            "-c",
            "user.email=dev@example.com",
            "commit",
            "--allow-empty",
            "-m",
            "fixture",
        ],
    );
    let state = repo.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    fs::write(repo.join("settings.example"), "CHECK=ok\n").unwrap();
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: choices
services:
  app:
    environments:
      local: {command: sleep 30, envFiles: [settings], dependsOn: [store]}
      other: {command: never-installed}
  store:
    environments:
      test: {url: "https://example.test"}
"#,
    )
    .unwrap();
    let run = |args: &[&str], code| cli_json(repo, &state, args, code);
    assert_eq!(run(&["doctor"], 0)["healthy"], true);
    assert_eq!(run(&["doctor", "--compact"], 0)["healthy"], true);
    assert_eq!(
        run(&["status", "--compact"], 0)["idleWorktrees"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    for args in [&["start"][..], &["explain"], &["doctor", "--services"]] {
        assert_eq!(run(args, 2)["error"]["code"], "SELECTION_REQUIRED");
    }
    run(&["wt", "setup", "--from-example"], 0);
    assert_eq!(
        fs::read_to_string(repo.join("settings")).unwrap(),
        "CHECK=ok\n"
    );
    let checks = run(
        &["doctor", "--services", "--select", "store=test,app=local"],
        0,
    );
    assert_eq!(checks["checks"]["services"].as_array().unwrap().len(), 1);
    let plan = run(&["explain", "app=local", "store=test"], 0);
    let live = run(&["start", "store=test", "app=local", "--compact"], 0);
    assert_eq!(live["id"], plan["id"]);
    assert_eq!(
        run(&["status", "--compact"], 0)["deployments"][0]["id"],
        live["id"]
    );
    run(&["stop", "--id", live["id"].as_str().unwrap()], 0);
}

#[test]
fn named_ports_never_gain_priority_by_name() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    let state = repo.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    for expr in ["port", "services.app.port", "services.app.ports.default"] {
        fs::write(
            repo.join("runtree.yaml"),
            format!(
                r#"
version: 1
project: multiple
services:
  app:
    environments:
      local:
        command: sleep 30
        ports: [main, default, app]
        env: {{ ENDPOINT: "{{{{ {expr} }}}}" }}
"#
            ),
        )
        .unwrap();
        if expr.ends_with("port") {
            let dry = cli_json(repo, &state, &["start", "app=local", "--dry-run"], 2);
            assert_eq!(dry["error"]["code"], "SERVICE_PROPERTY_UNAVAILABLE");
        } else {
            let live = cli_json(repo, &state, &["start", "app=local", "--compact"], 0);
            let app = &live["services"]["app"];
            assert!(app["port"].is_null());
            assert_eq!(app["ports"].as_object().unwrap().len(), 3);
            let env = cli_json(
                repo,
                &state,
                &["env", "app", "--id", live["id"].as_str().unwrap()],
                0,
            );
            assert_eq!(
                env["variables"]["ENDPOINT"],
                app["ports"]["default"].to_string()
            );
        }
    }
}

#[test]
fn external_endpoints_drive_readiness_consumers_and_live_views() {
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;
    let repo = TempDir::new().unwrap();
    let state = repo.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    install_loopback_server(repo.path());
    let mut child = Command::new("python3")
        .args(["loopback.py", "0", "private-argv-marker"])
        .current_dir(repo.path())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let stdout = child.stdout.take().unwrap();
    let _server = ChildGuard::new(child);
    let port: u16 = BufReader::new(stdout)
        .lines()
        .next()
        .unwrap()
        .unwrap()
        .parse()
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let tcp = listener.local_addr().unwrap().port();
    let yaml = format!(
        r#"
version: 1
project: external
services:
  upstream:
    environments:
      local:
        command: "exit 1"
        reuseExternal: {{ port: {port}, matchCwd: false }}
        route: {{ mode: direct }}
        ready: {{ http: "{{{{ internalUrl }}}}", timeout: 2s }}
  queue:
    environments:
      local:
        command: "exit 1"
        reuseExternal: {{ port: {tcp}, matchCwd: false }}
        ports: [rpc]
        ready: {{ tcp: "127.0.0.1:{{{{ ports.rpc }}}}", timeout: 2s }}
  worker:
    environments:
      local:
        dependsOn: [upstream, queue]
        env: {{ ENDPOINT: "{{{{ services.upstream.internalUrl }}}}", RPC: "{{{{ services.queue.ports.rpc }}}}" }}
        command: 'test "$RUNTREE_PORT_UPSTREAM" = {port} && test "$RPC" = {tcp} && sleep 30'
presets:
  local:
    upstream: local
    queue: local
    worker: local
defaultPreset: local
"#
    );
    let config = repo.path().join("runtree.yaml");
    fs::write(&config, &yaml).unwrap();
    let run = |args: &[&str]| cli_json(repo.path(), &state, args, 0);
    let start = run(&["start", "worker=local", "upstream=local", "queue=local"]);
    let upstream = &start["services"]["upstream"];
    assert_eq!(upstream["action"], "reused");
    assert_eq!(upstream["port"], port);
    assert_eq!(start["services"]["queue"]["ports"]["rpc"], tcp);
    assert_eq!(
        run(&["env", "worker"])["variables"]["ENDPOINT"],
        format!("http://127.0.0.1:{port}")
    );
    assert_eq!(
        run(&["start", "--dry-run"])["services"]["upstream"]["route"]["url"],
        upstream["url"]
    );
    let status = run(&["status"]);
    assert!(!status.to_string().contains("private-argv-marker"));
    assert_eq!(
        status["worktrees"][0]["deployments"][0]["services"]["upstream"]["url"],
        upstream["url"]
    );
    for unsupported in [
        yaml.replace("mode: direct", "mode: proxy"),
        yaml.replace("[rpc]", "[rpc, metrics]"),
    ] {
        fs::write(&config, unsupported).unwrap();
        let err = cli_json(repo.path(), &state, &["start", "--no-wait"], 5);
        assert_eq!(err["error"]["code"], "EXTERNAL_ENDPOINT_CONFLICT");
    }
    run(&["stop", "--force"]);
    assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_ok());
    fs::write(&config, &yaml).unwrap();
    let explicit = run(&[
        "start",
        "upstream=local",
        "--dry-run",
        "--no-external-reuse",
    ]);
    let personal_path = personal_file(repo.path(), &state);
    fs::write(
        &personal_path,
        "configMode: merge\nruntime: {allowExternalReuse: false}",
    )
    .unwrap();
    let rejected = cli_json(
        repo.path(),
        &state,
        &["start", "upstream=local", "--dry-run"],
        2,
    );
    assert_eq!(rejected["error"]["code"], "CONFIG_INVALID");
    assert_eq!(rejected["error"]["details"]["field"], "runtime");
    fs::remove_file(&personal_path).unwrap();

    write_machine_config(&state, "runtime:\n  allowExternalReuse: false\n");
    let machine_disabled = run(&["start", "upstream=local", "--dry-run"]);
    assert_eq!(
        machine_disabled["services"]["upstream"]["ownership"],
        "managed"
    );
    assert_eq!(explicit["services"]["upstream"]["ownership"], "managed");
}

#[test]
fn hook_and_service_diagnostics_scrub_commands_without_changing_execution() {
    let repo = TempDir::new().unwrap();
    run_git(repo.path(), &["init", "-b", "main"]);
    run_git(
        repo.path(),
        &[
            "-c",
            "user.name=Dev",
            "-c",
            "user.email=dev@example.com",
            "commit",
            "--allow-empty",
            "-m",
            "fixture",
        ],
    );
    let state = repo.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    for (end, code) in [("true", 0), ("false", 7)] {
        fs::write(
            repo.path().join("runtree.yaml"),
            format!(
                r#"
version: 1
project: redaction
tasks:
  seed:
    secrets: [SEED_TOKEN]
    env: {{ SEED_TOKEN: "private-value" }}
    command: 'echo --token "{{{{ env.SEED_TOKEN }}}}" > marker && {end}'
services:
  worker:
    environments:
      local:
        prepare: [seed]
        secrets: [API_KEY]
        env: {{ API_KEY: "private-value" }}
        command: "API_KEY={{{{ env.API_KEY }}}} sleep 30"
presets:
  local:
    worker: local
defaultPreset: local
"#
            ),
        )
        .unwrap();
        let hook = cli_json(repo.path(), &state, &["wt", "setup", "worker=local"], code);
        assert!(!hook.to_string().contains("private-value"), "{hook}");
        assert!(
            fs::read_to_string(repo.path().join("marker"))
                .unwrap()
                .contains("private-value")
        );
        let dry = cli_json(
            repo.path(),
            &state,
            &["start", "--dry-run", "--no-setup"],
            0,
        );
        assert!(!dry.to_string().contains("private-value"));
    }
}

#[test]
fn deleted_shared_only_owner_releases_its_reference() {
    let tmp = TempDir::new().unwrap();
    let state = tmp.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let repo = tmp.path().join("repo");
    fs::create_dir(&repo).unwrap();
    run_git(&repo, &["init", "-b", "main"]);
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: orphan
services:
  cache:
    environments:
      local: { command: "sleep 30", scope: repository }
presets:
  local:
    cache: local
defaultPreset: local
"#,
    )
    .unwrap();
    run_git(&repo, &["add", "."]);
    run_git(
        &repo,
        &[
            "-c",
            "user.name=Dev",
            "-c",
            "user.email=dev@example.com",
            "commit",
            "-m",
            "fixture",
        ],
    );
    run_git(&repo, &["worktree", "add", "-b", "linked", "../linked"]);
    let start = state_command(&state)
        .current_dir(&repo)
        .args(["start", "--json"])
        .env("RUNTREE_DAEMON_WATCHDOG_MS", "100")
        .env("RUNTREE_DAEMON_RECONCILE_MS", "100")
        .output()
        .unwrap();
    assert!(start.status.success(), "{start:?}");
    let run = |args: &[&str]| cli_json(&repo, &state, args, 0)["services"]["cache"].clone();
    let linked = cli_json(&repo, &state, &["start", "-w", "linked"], 0);
    let reused = &linked["services"]["cache"];
    assert_eq!(reused["action"], "reused");
    let gc = cli_json(
        &repo,
        &state,
        &["wt", "gc", "--stale", "0s", "--dry-run"],
        0,
    );
    assert_eq!(gc["staleSkipped"][0]["reason"], "active-services");
    assert_eq!(gc["staleSkipped"][0]["activePanes"], 0);
    run_git(&repo, &["switch", "-c", "renamed"]);
    let same = cli_json(&repo, &state, &["start"], 0);
    assert_eq!(
        same["id"],
        serde_json::from_slice::<Value>(&start.stdout).unwrap()["id"]
    );
    assert_eq!(same["services"]["cache"]["pid"], reused["pid"]);
    fs::remove_dir_all(tmp.path().join("linked")).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while fs::read_to_string(state.join("state.json"))
        .unwrap()
        .contains(linked["id"].as_str().unwrap())
    {
        assert!(
            std::time::Instant::now() < deadline,
            "deleted owner retained"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert_eq!(run(&["start"])["pid"], reused["pid"]);
    assert_eq!(run(&["stop"])["action"], "stopped");
}

#[test]
fn targeted_restart_rolls_back_new_claims_and_records_scope_changes() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    let state = repo.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let config = r#"
version: 1
project: restart
services:
  cache:
    environments:
      dev: {command: sleep 40, scope: repository}
  app:
    environments:
      dev:
        command: sleep 40
        dependsOn: [cache]
        ready: {command: "test -f ok", timeout: 500ms}
presets: {full: {app: dev, cache: dev}}
defaultPreset: full
"#;
    let run = |args: &[&str], code| cli_json(repo, &state, args, code);
    let panes = || run(&["daemon", "status"], 0)["daemon"]["paneCount"].clone();
    fs::write(repo.join("runtree.yaml"), config).unwrap();
    let failed = || {
        let err = run(&["restart", "-p", "full", "cache", "app"], 6);
        assert_eq!(err["error"]["code"], "SERVICE_READY_TIMEOUT");
    };
    failed();
    assert_eq!(panes(), 0);
    let first = run(&["start", "cache=dev"], 0);
    let shared_panes = panes();
    failed();
    assert_eq!(panes(), shared_panes);
    let stopped = run(&["stop", "--id", first["id"].as_str().unwrap()], 0);
    assert_eq!(stopped["services"]["cache"]["action"], "stopped");
    assert_eq!(panes(), 0);

    fs::write(repo.join("ok"), "").unwrap();
    let full = run(&["start"], 0);
    let id = full["id"].as_str().unwrap();
    run(&["stop", "--id", id, "cache"], 0);
    let changed = config.replace("scope: repository", "scope: run");
    fs::write(repo.join("runtree.yaml"), changed).unwrap();
    run(&["restart", "--id", id, "cache"], 0);
    assert!(panes().as_u64().unwrap() > shared_panes.as_u64().unwrap());
    run(&["stop", "--id", id], 0);
    assert_eq!(panes(), 0);
}

#[test]
fn targeted_restart_preserves_shared_endpoints_and_adds_the_invoking_owner() {
    let tmp = TempDir::new().unwrap();
    let state = tmp.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let repo = tmp.path().join("repo");
    fs::create_dir(&repo).unwrap();
    run_git(&repo, &["init", "-b", "main"]);
    run_git(&repo, &["config", "user.email", "dev@example.com"]);
    run_git(&repo, &["config", "user.name", "Dev"]);
    install_loopback_server(&repo);
    let yaml = r#"
version: 1
project: restart
services:
  server:
    environments:
      local:
        scope: repository
        command: "python3 loopback.py {{ port }}"
        route: { mode: direct }
        ports: [extra]
        ready: { http: "{{ internalUrl }}", timeout: 5s }
presets:
  local:
    server: local
defaultPreset: local
"#;
    fs::write(repo.join("runtree.yaml"), yaml).unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "fixture"]);
    run_git(&repo, &["worktree", "add", "-b", "linked", "../linked"]);
    let run = |args: &[&str]| cli_json(&repo, &state, args, 0)["services"]["server"].clone();
    assert_eq!(
        run(&["start", "--dry-run", "--compact"])["ports"],
        serde_json::json!({"extra": null})
    );
    let before = run(&["start"]);
    assert_eq!(run(&["start", "--dry-run"])["ports"], before["ports"]);
    assert_eq!(
        run(&["start", "--dry-run", "--compact", "-w", "linked"])["ports"],
        before["ports"]
    );
    let after = run(&["restart", "server", "-w", "linked"]);
    assert_ne!(before["pid"], after["pid"]);
    assert!(before["port"].is_number() && before["ports"]["extra"].is_number());
    assert_eq!(before["port"], after["port"]);
    assert_eq!(before["ports"], after["ports"]);
    assert_eq!(run(&["stop"])["action"], "kept-shared");
    assert_eq!(run(&["start", "-w", "linked"])["pid"], after["pid"]);
    fs::write(
        repo.join("runtree.yaml"),
        yaml.replace("ports: [extra]", "ports: [changed]"),
    )
    .unwrap();
    let error = cli_json(&repo, &state, &["restart", "server"], 5);
    assert_eq!(error["error"]["code"], "SERVICE_ENDPOINT_CHANGED");
    assert_eq!(run(&["stop", "-w", "linked"])["action"], "stopped");
}

#[test]
fn forced_stop_checks_protocol_before_touching_shared_state() {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixListener;
    let repo = TempDir::new().unwrap();
    let state = repo.path().join("state");
    fs::create_dir(&state).unwrap();
    fs::write(
        repo.path().join("runtree.yaml"),
        r#"
version: 1
project: compatibility
services:
  cache:
    environments:
      local: { command: "sleep 30", scope: repository }
presets:
  local:
    cache: local
defaultPreset: local
"#,
    )
    .unwrap();
    let ledger = state.join("state.json");
    let original = r#"{"sharedOwners":{}}"#;
    fs::write(&ledger, original).unwrap();
    let listener = UnixListener::bind(state.join("daemon.sock")).unwrap();
    let server = std::thread::spawn(move || {
        for _ in 0..2 {
            let (mut socket, _) = listener.accept().unwrap();
            let mut line = String::new();
            BufReader::new(&socket).read_line(&mut line).unwrap();
            let req: Value = serde_json::from_str(&line).unwrap();
            assert_eq!(req["method"], "ping");
            let pong = serde_json::json!({"kind":"response","ok":true,"id":req["id"],
                "result":{"type":"pong","data":{"protocolVersion":3,"pid":1,"version":"old",
                  "socketPath":"","startedAt":"","paneCount":0,"routeCount":0,
                  "proxyListening":false,"proxyHttps":false}}});
            writeln!(socket, "{pong}").unwrap();
        }
    });
    for extra in [vec![], vec!["--all"]] {
        let mut args = vec!["stop", "--force"];
        args.extend(extra);
        let out = cli_json(repo.path(), &state, &args, 5);
        assert_eq!(out["error"]["code"], "DAEMON_PROTOCOL_MISMATCH");
        assert_eq!(fs::read_to_string(&ledger).unwrap(), original);
    }
    server.join().unwrap();
}

#[test]
fn legacy_forced_stops_cannot_obtain_an_ownership_snapshot() {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;

    let repo = TempDir::new().unwrap();
    let state = repo.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    fs::write(
        repo.path().join("runtree.yaml"),
        r#"
version: 1
project: compatibility
services:
  cache:
    environments:
      local: { command: "sleep 30", scope: repository }
presets:
  local:
    cache: local
defaultPreset: local
"#,
    )
    .unwrap();
    let start = || cli_json(repo.path(), &state, &["start"], 0)["services"]["cache"]["pid"].clone();
    let pid = start();
    let mut socket = UnixStream::connect(state.join("daemon.sock")).unwrap();
    socket
        .set_read_timeout(Some(std::time::Duration::from_secs(3)))
        .unwrap();
    let mut reader = BufReader::new(socket.try_clone().unwrap());
    // Both unversioned and v2 clients require listPanes to succeed before
    // releasing shared references, even when they skip the operation lock.
    for request in [
        serde_json::json!({"id": 1, "method": "listPanes"}),
        serde_json::json!({"id": 2, "method": "listPanes", "protocolVersion": 2}),
    ] {
        writeln!(socket, "{request}").unwrap();
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let response: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(response["error"]["code"], "DAEMON_PROTOCOL_MISMATCH");
        assert!(response.get("result").is_none());
    }
    assert_eq!(start(), pid);
}

#[test]
fn identical_display_ids_do_not_share_processes_or_stops() {
    let repo = TempDir::new().unwrap();
    let state = repo.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    fs::write(
        repo.path().join("runtree.yaml"),
        r#"
version: 1
project: collision
services:
  worker:
    environments:
      api.local:
        command: "sleep 30"
      api-local:
        command: "sleep 30"
presets:
  api.local:
    worker: api.local
  api-local:
    worker: api-local
defaultPreset: api.local
"#,
    )
    .unwrap();
    let run = |args: &[&str]| cli_json(repo.path(), &state, args, 0);
    let a = run(&["start", "-p", "api.local"]);
    let b = run(&["start", "-p", "api-local"]);
    assert_ne!(a["id"], b["id"]);
    assert_ne!(
        a["services"]["worker"]["pid"],
        b["services"]["worker"]["pid"]
    );
    run(&["stop", "-p", "api.local"]);
    assert_eq!(
        run(&["start", "-p", "api-local"])["services"]["worker"]["pid"],
        b["services"]["worker"]["pid"]
    );
}

#[test]
fn persistent_daemon_does_not_supply_an_earlier_callers_environment() {
    let repo = TempDir::new().unwrap();
    let state = repo.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    fs::write(
        repo.path().join("runtree.yaml"),
        r#"
version: 1
project: isolation
services:
  bootstrap:
    environments:
      local:
        envCommand: 'echo "OBSERVED=${CALLER_MARKER:-absent}"'
        command: "sleep 30"
  worker:
    environments:
      local:
        envCommand: 'echo "OBSERVED=${CALLER_MARKER:-absent}"'
        command: 'test -z "$CALLER_MARKER" && test "$OBSERVED" = absent && touch ok && sleep 30'
        ready: { command: "test -f ok", timeout: 3s }
presets:
  local:
    bootstrap: local
    worker: local
defaultPreset: local
"#,
    )
    .unwrap();
    for (value, args) in [
        (Some("first"), vec!["start", "bootstrap=local"]),
        (Some("next"), vec!["env", "worker", "--reveal"]),
        (None, vec!["env", "worker", "--reveal", "--refresh-env"]),
        (None, vec!["start", "worker=local"]),
    ] {
        let mut cmd = runtree_cmd(&state);
        cmd.current_dir(repo.path())
            .arg("--state-dir")
            .arg(&state)
            .arg("--json")
            .args(&args)
            .env_remove("CALLER_MARKER");
        if let Some(v) = value {
            cmd.env("CALLER_MARKER", v);
        }
        let out = cmd.output().unwrap();
        let result: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert!(out.status.success(), "{result}");
        if args[0] == "env" {
            assert_eq!(result["variables"]["OBSERVED"], value.unwrap_or("absent"));
        }
    }
}

#[test]
fn independent_checkouts_cannot_replace_panes_routes_or_a_live_proxy() {
    let tmp = TempDir::new().unwrap();
    let state = tmp.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let a = tmp.path().join("one/repo");
    let b = tmp.path().join("two/repo");
    let port = free_port();
    let configure = |repo: &Path, port: u16| {
        fs::create_dir_all(repo).unwrap();
        fs::write(
            repo.join("runtree.yaml"),
            format!(
                r#"
version: 1
project: duplicate
routing: {{ port: {port}, https: false }}
services:
  worker:
    environments:
      local:
        command: "sleep 30"
  http:
    environments:
      local: {{ command: "sleep 30", route: true }}
presets:
  local:
    worker: local
    http: local
defaultPreset: local
"#
            ),
        )
        .unwrap();
    };
    configure(&a, port);
    configure(&b, port);
    let first = cli_json(&a, &state, &["start"], 0);
    let second = cli_json(&b, &state, &["start", "worker=local"], 0);
    assert!(first["id"].is_string());
    assert_ne!(first["id"], second["id"]);
    assert_ne!(
        first["services"]["worker"]["pid"],
        second["services"]["worker"]["pid"]
    );
    cli_json(&b, &state, &["restart", "worker"], 0);
    let healthy = cli_json(&b, &state, &["doctor"], 0);
    assert_eq!(healthy["healthy"], true);
    let concurrent = cli_json(&b, &state, &["start"], 0);
    assert_ne!(first["id"], concurrent["id"]);
    for run in [&first, &concurrent] {
        let url = run["services"]["http"]["url"].as_str().unwrap();
        assert!(url.contains(&format!(
            "{}.duplicate.localhost",
            run["id"].as_str().unwrap()
        )));
    }
    cli_json(
        &b,
        &state,
        &["stop", "--id", concurrent["id"].as_str().unwrap()],
        0,
    );
    let doctor =
        || cli_json(&b, &state, &["doctor"], 1)["checks"]["routingProxy"]["errorCode"].clone();
    let path = b.join("runtree.yaml");
    fs::write(
        &path,
        fs::read_to_string(&path)
            .unwrap()
            .replace("https: false", "https: true"),
    )
    .unwrap();
    assert_eq!(doctor(), "PROXY_CONFIG_CONFLICT");
    configure(&b, free_port());
    assert_eq!(doctor(), "PROXY_CONFIG_CONFLICT");
    let incompatible = cli_json(&b, &state, &["start", "http=local"], 5);
    assert_eq!(incompatible["error"]["code"], "PROXY_CONFIG_CONFLICT");
    cli_json(&b, &state, &["stop", "--all"], 0);
    let again = cli_json(&a, &state, &["start"], 0);
    assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_ok());
    for (id, old) in first["services"].as_object().unwrap() {
        let live = &again["services"][id];
        assert_eq!(live["action"], "reused");
        assert_eq!(live["pid"], old["pid"]);
    }
}

#[test]
fn reuse_checks_readiness_without_adopting_external_processes() {
    let repo = TempDir::new().unwrap();
    let state = repo.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    fs::write(
        repo.path().join("runtree.yaml"),
        format!(
            r#"
version: 1
project: reuse
services:
  external:
    environments:
      local:
        scope: repository
        command: "exit 1"
        reuseExternal: {{ port: {port}, matchCwd: false }}
        ready: {{ command: "test -f allowed", timeout: 250ms }}
  managed:
    environments:
      local:
        command: "echo upstream=http://localhost:9123 && sleep 30"
        route: {{ mode: direct }}
        ready: {{ command: "test -f allowed", timeout: 250ms }}
presets:
  local:
    external: local
    managed: local
defaultPreset: local
"#
        ),
    )
    .unwrap();
    let run = |args: &[&str], code| cli_json(repo.path(), &state, args, code);
    let timeout = run(&["start", "external=local"], 6);
    assert_eq!(timeout["error"]["code"], "SERVICE_READY_TIMEOUT");
    assert!(timeout["error"]["details"].get("recentLogs").is_none());
    let external = run(&["start", "external=local", "--no-wait"], 0);
    assert_eq!(external["services"]["external"]["action"], "reused");
    assert!(external["services"]["external"].get("recentLogs").is_none());
    let first = run(&["start", "managed=local", "--no-wait"], 0);
    let failed = run(&["start", "managed=local"], 6);
    assert_eq!(failed["error"]["code"], "SERVICE_READY_TIMEOUT");
    assert_eq!(failed["error"]["details"]["portsMentionedInLogs"][0], 9123);
    assert_eq!(failed["error"]["details"]["runnerAvailable"], true);
    assert_eq!(failed["error"]["details"]["phase"], "readiness");
    assert!(failed["error"]["details"]["listeningPorts"].is_null());
    fs::write(repo.path().join("allowed"), "").unwrap();
    let again = run(&["start", "managed=local"], 0);
    assert_eq!(
        again["services"]["managed"]["pid"],
        first["services"]["managed"]["pid"]
    );
    assert_eq!(
        run(&["stop", "external"], 0)["services"]["external"]["action"],
        "kept-external"
    );
}

#[test]
fn deployment_lifecycle_is_independent_of_unhydrated_siblings() {
    let tmp = TempDir::new().unwrap();
    let state = tmp.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let repo = tmp.path().join("repo");
    fs::create_dir_all(repo.join("api")).unwrap();
    run_git(&repo, &["init", "-b", "main"]);
    run_git(&repo, &["config", "user.email", "dev@example.com"]);
    run_git(&repo, &["config", "user.name", "Dev"]);
    fs::write(repo.join("api/.gitignore"), ".env.base\n").unwrap();
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: isolation
routing: { enabled: false }
services:
  helper:
    environments:
      local:
        scope: repository
        command: "sleep 60"
      other:
        scope: repository
        command: "sleep 60"
  api:
    environments:
      local:
        dir: api
        envCommand: "cat ../local.vars"
        dependsOn: [helper]
        envFiles: [{path: .env.base, required: true}]
        env: { LABEL: "${ISOLATION_REQUIRED:?supply a label}" }
        command: "echo isolated-runner && sleep 60"
      other:
        dir: api
        envCommand: "cat ../local.vars"
        dependsOn: [helper]
        envFiles: [{path: .env.base, required: true}]
        env: { LABEL: "${ISOLATION_REQUIRED:?supply a label}" }
        command: "echo isolated-runner && sleep 60"
presets:
  local:
    helper: local
    api: local
  other:
    helper: other
    api: other
defaultPreset: local
"#,
    )
    .unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "fixture"]);
    run_git(&repo, &["worktree", "add", "-b", "cold", "../cold"]);
    let file = repo.join("api/.env.base");
    fs::write(repo.join("local.vars"), "SOURCE_LABEL=main\n").unwrap();
    fs::write(tmp.path().join("cold/local.vars"), "SOURCE_LABEL=cold\n").unwrap();
    fs::write(&file, "ISOLATION_REQUIRED=one\n").unwrap();
    let run = |args: &[&str], exit| cli_json(&repo, &state, args, exit);
    let preview = run(&["start", "-p", "other", "--dry-run"], 0);
    assert_eq!(
        preview["startupOrder"],
        serde_json::json!(["helper", "api"])
    );
    assert_eq!(
        run(&["start", "unknown=local", "--dry-run"], 3)["error"]["code"],
        "SERVICE_NOT_FOUND"
    );
    let started = run(&["start", "-p", "other"], 0);
    let pid = started["services"]["api"]["pid"].as_u64().unwrap();
    let reuse = run(&["start", "-p", "other", "--dry-run"], 0);
    assert_eq!(reuse["services"]["api"]["wouldReuse"]["pid"], pid);
    let again = run(&["start", "-p", "other"], 0);
    assert!(
        again["services"]
            .as_object()
            .unwrap()
            .values()
            .all(|s| s["action"] == "reused")
    );
    let cold = run(&["status", "-w", "cold", "--compact"], 0);
    assert_eq!(
        cold["deployments"][0]["missingRequiredEnvFiles"][0],
        ".env.base"
    );
    assert_eq!(
        cold["deployments"][0]["missingRequiredEnvVars"][0],
        "ISOLATION_REQUIRED"
    );
    assert_eq!(run(&["status", "--active"], 0)["activeDeploymentCount"], 1);
    let sibling_file = tmp.path().join("cold/api/.env.base");
    assert!(!sibling_file.exists());
    fs::write(&sibling_file, "ISOLATION_REQUIRED=two\n").unwrap();
    let sibling_env = run(&["env", "api", "-w", "cold", "-p", "other", "--reveal"], 0);
    assert_eq!(sibling_env["variables"]["SOURCE_LABEL"], "cold");
    let shared = run(&["start", "helper=other", "-w", "cold"], 0);
    assert_eq!(shared["services"]["helper"]["action"], "reused");
    fs::remove_file(sibling_file).unwrap();
    assert_eq!(run(&["status", "--active"], 0)["activeDeploymentCount"], 2);
    fs::remove_file(&file).unwrap();
    for args in [
        &["start", "-p", "other", "--dry-run"][..],
        &["start", "-p", "other"],
        &["restart", "-p", "other"],
    ] {
        let error = &run(args, 2)["error"];
        assert_eq!(error["code"], "REQUIRED_ENV_FILE_MISSING");
        let details = &error["details"];
        assert_eq!(details["service"], "api");
        assert_eq!(details["env"], "api=other,helper=other");
        assert_eq!(details["worktree"], started["worktree"]);
        assert_eq!(details["phase"], "resolve");
        assert_eq!(details["scope"], "services.api.environments.other.envFiles");
        let root = repo.canonicalize().unwrap();
        assert_eq!(
            details["resolvedPath"],
            root.join("api/.env.base").to_str().unwrap()
        );
        assert_eq!(
            details["searchedPaths"][1],
            root.join(".env.base").to_str().unwrap()
        );
    }
    let live = run(&["status", "-w", "current", "-p", "other", "--compact"], 0);
    assert_eq!(
        live["deployments"][0]["services"]["api"]["pid"], pid,
        "failed restart must preserve the runner"
    );
    let logs = run(&["logs", "api", "-p", "other"], 0);
    assert!(logs.to_string().contains("isolated-runner"));
    assert_eq!(
        run(&["stop", "api", "-p", "other"], 0)["services"]["api"]["action"],
        "stopped"
    );
    run(&["stop", "--all"], 0);
    assert_eq!(run(&["daemon", "status"], 0)["daemon"]["paneCount"], 0);
}

#[test]
fn status_keeps_exited_runners_and_targets_only_the_requested_run() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    let state = repo.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    fs::write(repo.join("runtree.yaml"), r#"
version: 1
project: late
services:
  app:
    environments:
      one:
        command: "echo first; touch up; until test -f quit; do sleep 0.02; done; echo final; exit 31"
        ready: {command: test -f up}
      two:
        command: "echo unrelated; sleep 40"
        ready: {command: "false", timeout: 1s}
  config:
    environments:
      local: {exports: {value: example}}
"#).unwrap();
    let run = |args: &[&str]| cli_json(repo, &state, args, 0);
    let a = run(&["start", "app=one", "config=local"]);
    assert_eq!(a["services"]["app"]["readiness"], "passed");
    assert!(a["services"]["config"].get("recentLogs").is_none());
    let b = run(&["start", "app=two", "--no-wait", "--compact"]);
    assert_eq!(b["services"]["app"]["readiness"], "skipped");
    let id = a["id"].as_str().unwrap();
    fs::write(repo.join("quit"), "").unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let status = run(&["status", "--id", id, "--compact"]);
        let svc = &status["deployments"][0]["services"]["app"];
        assert!(svc.get("recentLogs").is_none());
        if svc["state"] == "stopped" {
            assert_eq!(svc["processExitCode"], 31);
            break;
        }
        assert!(std::time::Instant::now() < deadline, "{status}");
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
    let status = run(&["status", "--id", id, "--logs", "1", "--compact"]);
    assert!(!status.to_string().contains("unrelated"));
    let svc = &status["deployments"][0]["services"]["app"];
    assert_eq!(svc["recentLogs"], serde_json::json!(["final"]));
    assert_eq!(svc["logsTruncated"], true);
    let full = run(&["status", "--id", id, "--logs", "25"]);
    let app = &full["worktrees"][0]["deployments"][0]["services"]["app"];
    assert_eq!(app["recentLogs"], serde_json::json!(["first", "final"]));
}

#[test]
fn observed_runner_exit_without_readiness_rolls_back_before_recording() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    let state = repo.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: observed
services:
  worker:
    environments:
      local:
        command: "echo worker-stopped; touch exited; exit 42"
        afterReady: [finish]
tasks:
  finish:
    command: "until test -f exited; do sleep 0.01; done; sleep 0.5"
    timeout: 5s
"#,
    )
    .unwrap();
    let failure = cli_json(repo, &state, &["start", "worker=local", "--compact"], 7);
    assert_eq!(failure["error"]["code"], "SERVICE_EXITED");
    let details = &failure["error"]["details"];
    assert_eq!(details["phase"], "startup");
    assert_eq!(details["environment"], "local");
    assert_eq!(details["processExitCode"], 42);
    assert_eq!(details["runnerAvailable"], false);
    assert!(details["recentLogs"].to_string().contains("worker-stopped"));
    let run_id = details["id"].as_str().unwrap();
    let hint = failure["error"]["hint"].as_str().unwrap();
    assert!(
        hint.contains(&format!("runtree logs --id {run_id} --text")),
        "expected rollback hint directing to retained logs by id: {hint}"
    );
    let archived = cli_json(repo, &state, &["logs", "--id", run_id, "--compact"], 0);
    assert_eq!(archived["retainedAfterRollback"], true);
    assert!(archived.to_string().contains("worker-stopped"));
    let status = cli_json(repo, &state, &["status", "--compact"], 0);
    assert_eq!(status["deployments"], serde_json::json!([]));
}

#[test]
fn compact_lifecycle_summarizes_success_and_retains_failure_diagnostics() {
    let tmp = TempDir::new().unwrap();
    let state = tmp.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let repo = tmp.path().join("repo");
    fs::create_dir(&repo).unwrap();
    run_git(&repo, &["init", "-b", "main"]);
    run_git(&repo, &["config", "user.email", "dev@example.com"]);
    run_git(&repo, &["config", "user.name", "Dev"]);
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: compact
routing: { mode: direct }
services:
  app:
    environments:
      local:
        prepare: [seed]
        verify: {"check": {"command": "test ! -f broken"}}
        secrets: [APP_TOKEN]
        env: { APP_TOKEN: "hidden-test-value" }
        command: |
          for i in 1 2 3 4 5 6 7 8 9 10 11; do echo line-$i; done
          printf '\033[31mERROR\033[0m TOKEN=%s\n' "$APP_TOKEN" >&2
          sleep 60
        route: true
        beforeStart: [sync]
      other:
        prepare: [seed]
        command: "sleep 60"
        route: true
        beforeStart: [sync]
tasks:
  seed: {command: touch prepared, check: test -f prepared}
  sync:
    command: |
      if test -f fail; then echo broken-task >&2; exit 23; fi
      test -f prepared || exit 1
      printf 'verbose-task-output%12000d' 1
presets:
  local:
    app: local
  other:
    app: other
defaultPreset: local
"#,
    )
    .unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "fixture"]);
    run_git(&repo, &["worktree", "add", "-b", "linked", "../linked"]);
    let linked = tmp.path().join("linked");
    let run = |args: &[&str], exit| cli_json(&linked, &state, args, exit);
    let start = run(&["start", "--compact"], 0);
    assert_eq!(start["ok"], true);
    assert_eq!(start["worktree"], "linked");
    assert_eq!(start["preset"], "local");
    assert_eq!(start["tasks"]["seed"]["status"], "completed");
    assert_eq!(start["services"]["app"]["action"], "started");
    assert_eq!(start["services"]["app"]["state"], "running");
    assert_eq!(start["services"]["app"]["readiness"], "not-configured");
    let app = &start["services"]["app"];
    assert_eq!(app["logsTruncated"], true);
    assert_eq!(app["recentLogs"].as_array().unwrap().len(), 10);
    assert_eq!(app["recentLogs"][0], "line-3");
    assert_eq!(app["recentLogs"][9], "ERROR TOKEN=***REDACTED***");
    assert_eq!(start["verify"]["status"], "passed");
    assert_eq!(start["verify"]["passed"], 1);
    assert_eq!(start["tasks"]["sync"]["exitCode"], 0);
    assert!(start["tasks"]["sync"]["durationMs"].is_number());
    assert!(!start.to_string().contains("verbose-task-output"));
    let again = run(&["start", "--compact", "--no-verify"], 0);
    assert_eq!(again["services"]["app"]["action"], "reused");
    assert!(again["services"]["app"].get("recentLogs").is_none());
    assert_eq!(again["verify"]["status"], "skipped");
    assert_eq!(again["tasks"]["seed"]["status"], "skipped");
    let status = run(&["status", "-w", "current", "--compact"], 0);
    for key in ["ownership", "port", "url", "pid"] {
        let value = &start["services"]["app"][key];
        assert!(!value.is_null(), "{key}: {start}");
        assert_eq!(value, &status["deployments"][0]["services"]["app"][key]);
        assert_eq!(value, &again["services"]["app"][key]);
    }
    let hot = run(&["restart", "app", "--compact"], 0);
    assert_eq!(hot["services"]["app"]["action"], "restarted");
    assert!(hot["services"]["app"]["recentLogs"].is_array());
    assert_eq!(hot["verify"]["status"], "skipped");
    let full = run(&["restart"], 0);
    assert_eq!(full["services"]["app"]["recentLogs"], app["recentLogs"]);
    let sync = full["tasksRan"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["taskId"] == "sync")
        .unwrap();
    assert!(sync["output"].as_str().unwrap().len() > 10_000);
    assert_eq!(full["verifyResults"][0]["id"], "app.check");
    assert_eq!(full["verify"]["status"], "passed");
    let compact = run(&["restart", "--compact"], 0);
    assert_eq!(compact["verify"]["status"], "passed");
    assert_eq!(compact["tasks"]["sync"]["exitCode"], 0);
    assert!(!compact.to_string().contains("verbose-task-output"));
    fs::write(linked.join("broken"), "").unwrap();
    let verify = run(&["start", "--compact"], 6);
    assert_eq!(verify["error"]["details"]["checks"][0]["id"], "app.check");
    let retry = run(&["verify", "--check", "app.check"], 6);
    for result in [&verify, &retry] {
        assert_eq!(
            result["error"]["details"]["serviceLogs"]["app"]["recentLogs"][0],
            "line-1"
        );
    }
    fs::write(linked.join("fail"), "").unwrap();
    let failed = run(&["restart", "--compact"], 7);
    assert_eq!(failed["error"]["code"], "TASK_FAILED");
    assert_eq!(failed["error"]["details"]["processExitCode"], 23);
    assert_eq!(failed["error"]["details"]["output"], "broken-task");
    assert_eq!(failed["error"]["details"]["trigger"], "beforeStart");
    let other = run(&["start", "-p", "other", "--compact", "--no-tasks"], 0);
    assert_eq!(other["verify"]["status"], "not-configured");
}

#[test]
fn state_dir_caller_path_passthrough_failfast_and_dead_pane_cleanup() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state_dir = tmp.path().join("custom-state");
    let _daemon_guard = DaemonGuard::for_state_dir(&state_dir);
    let custom_bin = tmp.path().join("custom-bin");
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&custom_bin).unwrap();

    // Custom binary ONLY added to the second client invocation's PATH (never in daemon's initial PATH!)
    let runner_bin = custom_bin.join("runtree-e2e-custom-bin");
    fs::write(
        &runner_bin,
        "#!/bin/sh\necho CUSTOM_BIN_OK PASSTHROUGH=$MY_CUSTOM_FLAG\nsleep 30\n",
    )
    .unwrap();
    fs::set_permissions(&runner_bin, fs::Permissions::from_mode(0o755)).unwrap();

    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: v3-e2e
routing:
  enabled: false
services:
  keeper:
    environments:
      local:
        command: "sh -c 'echo KEEPER_UP && sleep 30'"
  runner:
    environments:
      local:
        command: "runtree-e2e-custom-bin"
  crasher:
    environments:
      local:
        command: "sh -c 'echo Error: command not found >&2; exit 127'"
        restart: on-failure
        maxRestarts: 5
        ready:
          tcp: "127.0.0.1:1"
          timeout: 15s
presets:
  local:
    keeper: local
    runner: local
    crasher: local
defaultPreset: local
"#,
    )
    .unwrap();

    // 1. Spawn persistent daemon via `--state-dir` WITHOUT custom_bin on PATH
    let start_keeper = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "start",
            "keeper=local",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(
        start_keeper.status.success(),
        "keeper start failed: stdout={} stderr={}",
        String::from_utf8_lossy(&start_keeper.stdout),
        String::from_utf8_lossy(&start_keeper.stderr)
    );
    assert!(
        state_dir.join("daemon.sock").exists(),
        "daemon socket should live inside --state-dir"
    );

    // 2. Start `runner` against the ALREADY-RUNNING daemon with custom PATH + `--env-passthrough`
    let augmented_path = format!(
        "{}:{}",
        custom_bin.display(),
        std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".into())
    );
    let start_runner = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "start",
            "runner=local",
            "--env-passthrough",
            "MY_CUSTOM_FLAG",
            "--json",
        ])
        .current_dir(&repo)
        .env("PATH", &augmented_path)
        .env("MY_CUSTOM_FLAG", "hello_from_cli")
        .output()
        .unwrap();
    assert!(
        start_runner.status.success(),
        "runner start failed: stdout={} stderr={}",
        String::from_utf8_lossy(&start_runner.stdout),
        String::from_utf8_lossy(&start_runner.stderr)
    );
    // The PTY reader can publish the first line after `start` returns.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let logs = cli_json(&repo, &state_dir, &["logs", "runner"], 0);
        if logs
            .to_string()
            .contains("CUSTOM_BIN_OK PASSTHROUGH=hello_from_cli")
        {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "expected caller PATH + env passthrough across persistent daemon, got: {logs}"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }

    let conflict = cli_json(&repo, &state_dir, &["start", "runner=local"], 5);
    assert_eq!(conflict["error"]["code"], "SERVICE_CONFIG_CHANGED");
    assert!(
        conflict["error"]["details"]["changedFields"]
            .as_array()
            .unwrap()
            .iter()
            .any(|k| k == "callerPath")
    );
    assert!(!conflict.to_string().contains("hello_from_cli"));

    // 3. Start `crasher` (restart: on-failure, maxRestarts: 5) -> must fail fast (< 4s) with exit 7 + doctor hint!
    let t0 = std::time::Instant::now();
    let start_crasher = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "start",
            "crasher=local",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    let elapsed = t0.elapsed();
    assert_eq!(
        start_crasher.status.code(),
        Some(7),
        "expected exit 7 (SERVICE_EXITED), got {:?}: {}",
        start_crasher.status.code(),
        String::from_utf8_lossy(&start_crasher.stdout)
    );
    assert!(
        elapsed < std::time::Duration::from_secs(4),
        "crasher should fail fast instead of burning 5 retries (took {elapsed:?})"
    );
    let crash_json: Value = serde_json::from_slice(&start_crasher.stdout).unwrap();
    assert_eq!(crash_json["error"]["code"], "SERVICE_EXITED");
    assert!(
        crash_json["error"]["hint"]
            .as_str()
            .unwrap()
            .contains("runtree doctor --services"),
        "expected doctor --services hint, got: {crash_json}"
    );

    // The failed start rolls back its own panes. Stop both independent live runs.
    cli_json(&repo, &state_dir, &["stop", "keeper"], 0);
    let stop_live = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "stop",
            "runner",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(stop_live.status.success());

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
    let stop_all_json: Value = serde_json::from_slice(&stop_all.stdout).unwrap();
    let stopped_list = stop_all_json["stopped"].as_array().unwrap();
    assert!(stopped_list.is_empty(), "{stop_all_json}");
    assert_eq!(
        cli_json(&repo, &state_dir, &["daemon", "status"], 0)["daemon"]["paneCount"],
        0
    );

    // 5. Clean daemon shutdown inside `--state-dir`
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
fn e2e_v9_daemon_flock_socket_watchdog_idle_exit_and_ready_probe_pacing() {
    use std::process::Stdio;

    let tmp = TempDir::new().unwrap();

    // 1. Single-instance `flock` + socket-inode liveness watchdog:
    //    Spawning a second daemon against the same `--state-dir` must exit cleanly without
    //    unlinking the winner's socket; unlinking `daemon.sock` must make the winner self-exit!
    let wd_state = tmp.path().join("wd-state");
    fs::create_dir_all(&wd_state).unwrap();
    let _wd_guard = DaemonGuard::for_state_dir(&wd_state);

    let d1 = ChildGuard::new(
        runtree_cmd(&tmp.path().join("test-home"))
            .args(["--state-dir", wd_state.to_str().unwrap(), "__daemon"])
            .env("RUNTREE_DAEMON_WATCHDOG_MS", "150")
            .env("RUNTREE_DAEMON_IDLE_TIMEOUT_SECS", "0")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );

    // Wait for winner daemon to bind socket
    let mut running = false;
    for _ in 0..30 {
        let st = runtree_cmd(&tmp.path().join("test-home"))
            .args([
                "--state-dir",
                wd_state.to_str().unwrap(),
                "daemon",
                "status",
                "--json",
            ])
            .output()
            .unwrap();
        if let Ok(v) = serde_json::from_slice::<Value>(&st.stdout)
            && v["running"] == true
        {
            running = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(running, "expected primary daemon to start");

    // Second concurrent daemon on the same state dir must hit `flock` and exit 0 immediately!
    let dup_out = runtree_cmd(&tmp.path().join("test-home"))
        .args(["--state-dir", wd_state.to_str().unwrap(), "__daemon"])
        .output()
        .unwrap();
    assert!(
        dup_out.status.success(),
        "duplicate daemon should exit 0 under flock"
    );

    // Winner must STILL be alive and serving status!
    let st_after_dup = runtree_cmd(&tmp.path().join("test-home"))
        .args([
            "--state-dir",
            wd_state.to_str().unwrap(),
            "daemon",
            "status",
            "--json",
        ])
        .output()
        .unwrap();
    let st_v: Value = serde_json::from_slice(&st_after_dup.stdout).unwrap();
    assert_eq!(st_v["running"], true);
    assert_eq!(st_v["daemon"]["pid"], d1.id() as u64);

    // Unlink `daemon.sock` -> socket-inode watchdog must gracefully self-exit `d1` within ~1.5s!
    fs::remove_file(wd_state.join("daemon.sock")).unwrap();
    let mut d1_child = d1.take();
    let mut d1_exited = false;
    for _ in 0..30 {
        if let Ok(Some(_)) = d1_child.try_wait() {
            d1_exited = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    if !d1_exited {
        let _ = d1_child.kill();
        let _ = d1_child.wait();
    }
    assert!(
        d1_exited,
        "daemon must self-exit promptly when its socket file is unlinked!"
    );

    // 2. Idle auto-shutdown: daemon with `RUNTREE_DAEMON_IDLE_TIMEOUT_SECS=1` exits on its own!
    let idle_state = tmp.path().join("idle-state");
    fs::create_dir_all(&idle_state).unwrap();
    let _idle_guard = DaemonGuard::for_state_dir(&idle_state);

    let d_idle = ChildGuard::new(
        runtree_cmd(&tmp.path().join("test-home"))
            .args(["--state-dir", idle_state.to_str().unwrap(), "__daemon"])
            .env("RUNTREE_DAEMON_WATCHDOG_MS", "150")
            .env("RUNTREE_DAEMON_IDLE_TIMEOUT_SECS", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let mut d_idle_child = d_idle.take();
    let mut idle_exited = false;
    for _ in 0..40 {
        if let Ok(Some(_)) = d_idle_child.try_wait() {
            idle_exited = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    if !idle_exited {
        let _ = d_idle_child.kill();
        let _ = d_idle_child.wait();
    }
    assert!(
        idle_exited,
        "idle daemon should auto-exit cleanly after RUNTREE_DAEMON_IDLE_TIMEOUT_SECS=1"
    );

    // 3. `wait_for_service_ready` log-burst non-storm test:
    //    Emit 40 lines of boot output over 1.2s while `ready.command` has `interval: 400ms`.
    //    Previously, every single `PaneOutput` chunk cancelled sleep and fired `ready.command` (~40x)!
    //    Now `status_only` + pinned `sleep_until` keeps probe invocations strictly paced (<= 8).
    let repo = tmp.path().join("probe-pacing-repo");
    let state_dir = tmp.path().join("probe-state");
    fs::create_dir_all(&repo).unwrap();
    let _probe_guard = DaemonGuard::for_state_dir(&state_dir);

    run_git(&repo, &["init", "-b", "main"]);
    run_git(&repo, &["config", "user.email", "dev@example.com"]);
    run_git(&repo, &["config", "user.name", "Dev"]);

    let probe_count_file = tmp.path().join("probe_runs.log");
    let ready_marker = tmp.path().join("ready.ok");
    fs::write(
        repo.join("chatty.py"),
        format!(
            r#"
import pathlib, time
for i in range(40):
    print(f"BOOT_LOG_LINE_{{i}}", flush=True)
    time.sleep(0.03)
pathlib.Path({:?}).write_text("ok")
time.sleep(30)
"#,
            ready_marker.to_string_lossy()
        ),
    )
    .unwrap();
    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"
version: 1
project: pacertest
routing:
  enabled: false
services:
  chatty:
    environments:
      local:
        command: "python3 chatty.py"
        ready:
          command: "echo tick >> '{}' && test -f '{}'"
          interval: 400ms
          timeout: 15s
presets:
  local:
    chatty: local
defaultPreset: local
"#,
            probe_count_file.display(),
            ready_marker.display()
        ),
    )
    .unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "init"]);

    let start_t0 = std::time::Instant::now();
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
    let start_elapsed = start_t0.elapsed();
    assert!(
        start_out.status.success(),
        "chatty start failed: stdout={} stderr={}",
        String::from_utf8_lossy(&start_out.stdout),
        String::from_utf8_lossy(&start_out.stderr)
    );

    let probe_ticks = fs::read_to_string(&probe_count_file)
        .unwrap_or_default()
        .lines()
        .count();
    let max_expected_ticks = (start_elapsed.as_millis() / 400) as usize + 5;
    assert!(
        probe_ticks <= max_expected_ticks && probe_ticks < 25,
        "ready.command fired {probe_ticks} times during {}ms log burst (expected <= {max_expected_ticks} and < 25 with 400ms interval — PaneOutput storm regression!)",
        start_elapsed.as_millis()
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
}

#[test]
fn restart_enforces_confirmation_on_protected_environment() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state_dir = tmp.path().join("state");
    fs::create_dir_all(&repo).unwrap();

    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: confirm-restart
routing:
  enabled: false
services:
  web:
    environments:
      staging:
        confirm: true
        command: "echo ok"
presets:
  staging:
    web: staging
defaultPreset: staging
"#,
    )
    .unwrap();

    let out = runtree_cmd(&state_dir)
        .args([
            "--state-dir",
            state_dir.to_str().unwrap(),
            "restart",
            "--json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(4),
        "expected exit code 4 (CONFIRMATION_REQUIRED), got {:?}: {}",
        out.status.code(),
        String::from_utf8_lossy(&out.stdout)
    );
    let body: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(body["error"]["code"], "CONFIRMATION_REQUIRED");
}

#[test]
fn compact_json_contracts_hold_across_lifecycle_and_inspection_commands() {
    let tmp = TempDir::new().unwrap();
    let state = tmp.path().join("state");
    let _daemon = DaemonGuard::for_state_dir(&state);
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    run_git(&repo, &["init", "-b", "main"]);
    let proxy_port = free_port();

    // Minimal Python HTTP server serving 200 on /ok and 500 on /bad
    install_loopback_server(&repo);
    fs::write(
        repo.join("srv.py"),
        r#"import http.server, os
from loopback import serve
port = int(os.environ["PORT"])
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path == "/ok":
            self.send_response(200)
            self.send_header("X-Demo", "yes")
            self.end_headers()
            self.wfile.write(b"ok")
        else:
            self.send_response(500)
            self.end_headers()
            self.wfile.write(b"bad")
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
project: compact-demo
routing:
  mode: direct
  port: {proxy_port}
  https: false
services:
  app:
    environments:
      local:
        command: "python3 srv.py"
        route: true
        ready:
          http: "{{{{ origin }}}}/ok"
          status: 200
        verify:
          http_ok:
            http: "{{{{ origin }}}}/ok"
            status: 200
            responseHeaders:
              x-demo: "yes"
          http_bad:
            http: "{{{{ origin }}}}/bad"
            status: 200
"#
        ),
    )
    .unwrap();

    let run_compact_raw = |args: &[&str], expected_code: i32| -> (String, Value) {
        let out = runtree_cmd(&state)
            .current_dir(&repo)
            .env_remove("RUNTREE_DAEMON_SOCKET")
            .args(["--state-dir", state.to_str().unwrap()])
            .args(args)
            .output()
            .unwrap();
        assert_eq!(
            out.status.code(),
            Some(expected_code),
            "unexpected exit for {args:?}: stdout={} stderr={}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let stdout = String::from_utf8(out.stdout).unwrap();
        let val: Value = serde_json::from_str(&stdout).unwrap();
        (stdout, val)
    };

    for args in [
        vec!["explain", "app=local", "--compact", "--json"],
        vec!["inspect", "design", "--compact", "--json"],
        vec![
            "inspect",
            "config",
            "--service",
            "app",
            "--env",
            "local",
            "--compact",
            "--json",
        ],
        vec!["wt", "setup", "--dry-run", "--compact", "--json"],
        vec!["start", "app=local", "--dry-run", "--compact", "--json"],
        vec!["doctor", "--compact", "--json"],
    ] {
        let (stdout, val) = run_compact_raw(&args, 0);
        assert_eq!(val["ok"], true, "failed ok for {args:?}");
        assert_eq!(val["compact"], true, "missing compact:true for {args:?}");
        assert_eq!(
            stdout.trim().lines().count(),
            1,
            "expected minified single-line JSON for {args:?}: {stdout}"
        );
    }

    // Start without verify so we can exercise both passing and failing verify --compact
    let (start_raw, started) = run_compact_raw(
        &["start", "app=local", "--no-verify", "--compact", "--json"],
        0,
    );
    assert_eq!(started["compact"], true);
    assert_eq!(start_raw.trim().lines().count(), 1);
    let run_id = started["id"].as_str().unwrap().to_string();

    let (status_raw, status) = run_compact_raw(
        &["status", "--id", &run_id, "--active", "--compact", "--json"],
        0,
    );
    assert_eq!(status["compact"], true);
    assert_eq!(status_raw.trim().lines().count(), 1);

    // Passing verify --compact omits verbose timing on passing check
    let (v_ok_raw, v_ok) = run_compact_raw(
        &[
            "verify",
            "--id",
            &run_id,
            "--check",
            "app.http_ok",
            "--compact",
            "--json",
        ],
        0,
    );
    assert_eq!(v_ok["compact"], true);
    assert_eq!(v_ok_raw.trim().lines().count(), 1);
    assert_eq!(v_ok["passed"], 1);
    assert!(v_ok["checks"][0].get("timing").is_none());

    // Failing verify --compact keeps timing on failing check and strips timing on passing check
    let (_, v_fail) = run_compact_raw(&["verify", "--id", &run_id, "--compact", "--json"], 6);
    assert_eq!(v_fail["ok"], false);
    assert_eq!(v_fail["error"]["code"], "VERIFY_FAILED");
    let checks = v_fail["error"]["details"]["checks"].as_array().unwrap();
    let ok_check = checks.iter().find(|c| c["id"] == "app.http_ok").unwrap();
    let bad_check = checks.iter().find(|c| c["id"] == "app.http_bad").unwrap();
    assert!(ok_check.get("timing").is_none());
    assert!(bad_check["timing"]["totalMs"].is_u64());

    let (rs_raw, rs) = run_compact_raw(
        &["restart", "app", "--id", &run_id, "--compact", "--json"],
        0,
    );
    assert_eq!(rs["compact"], true);
    assert_eq!(rs_raw.trim().lines().count(), 1);

    // Stop --compact omits raw nulls and exposes selections/environment/ownership
    let (stop_raw, stopped) = run_compact_raw(&["stop", "--id", &run_id, "--compact", "--json"], 0);
    assert_eq!(stopped["compact"], true);
    assert_eq!(stop_raw.trim().lines().count(), 1);
    assert_eq!(stopped["selections"]["app"], "local");
    let svc = &stopped["services"]["app"];
    assert_eq!(svc["action"], "stopped");
    assert_eq!(svc["environment"], "local");
    assert_eq!(svc["ownership"], "managed");
    assert!(svc.get("url").is_none());
    assert!(svc.get("port").is_none());
    assert!(svc.get("pid").is_none());
    assert!(svc.get("runnerPaneId").is_none());

    // Start again and test stop --all --compact
    run_compact_raw(
        &["start", "app=local", "--no-verify", "--compact", "--json"],
        0,
    );
    let (stop_all_raw, stopped_all) = run_compact_raw(&["stop", "--all", "--compact", "--json"], 0);
    assert_eq!(stopped_all["compact"], true);
    assert_eq!(stop_all_raw.trim().lines().count(), 1);
    let first_stopped = &stopped_all["stopped"][0];
    assert_eq!(first_stopped["selections"]["app"], "local");
    assert_eq!(first_stopped["services"]["app"]["environment"], "local");
    assert!(first_stopped["services"]["app"].get("pid").is_none());
}

#[test]
fn before_stop_after_stop_ref_counted_survives_config_delete_and_redacts() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state = tmp.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    fs::create_dir(&repo).unwrap();
    init_preparation_repo(&repo);

    let events_file = repo.join("hook_events.log");
    let shared_events = repo.join("shared_hooks.log");
    let force_events = repo.join("force_hooks.log");
    let ext_events = repo.join("ext_hooks.log");
    let ext_port = free_port();

    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"
version: 1
project: teardown-hooks
routing: {{ enabled: false }}
tasks:
  run_before:
    command: |
      pid=$(cat run.pid)
      if kill -0 "$pid" 2>/dev/null; then
        echo "before:alive" >> "{events}"
      else
        echo "before:dead" >> "{events}"
      fi
  run_after:
    command: |
      pid=$(cat run.pid)
      if kill -0 "$pid" 2>/dev/null; then
        echo "after:alive" >> "{events}"
      else
        echo "after:dead" >> "{events}"
      fi
  shared_before:
    scope: repository
    command: echo "shared-before" >> "{shared}"
  shared_after:
    scope: repository
    command: echo "shared-after" >> "{shared}"
  force_before:
    command: echo "force-before" >> "{force}"
  force_after:
    command: echo "force-after" >> "{force}"
  ext_before:
    command: echo "ext-before" >> "{ext}"
  ext_after:
    command: echo "ext-after" >> "{ext}"
  failing_secret_hook:
    secrets: [TEARDOWN_SECRET]
    env: {{ TEARDOWN_SECRET: "ultra-secret-teardown-val" }}
    command: |
      echo "hook boom secret=$TEARDOWN_SECRET" >&2
      exit 19
services:
  solo:
    environments:
      local:
        command: "sh -c 'echo $$ > run.pid.tmp && mv run.pid.tmp run.pid; sleep 60'"
        beforeStop: [run_before]
        afterStop: [run_after]
  shared:
    environments:
      local:
        scope: repository
        command: "sleep 60"
        beforeStop: [shared_before]
        afterStop: [shared_after]
  consumer:
    environments:
      a: {{ command: "sleep 60", requires: [shared] }}
      b: {{ command: "sleep 60", requires: [shared] }}
  forced:
    environments:
      local:
        command: "sleep 60"
        beforeStop: [force_before]
        afterStop: [force_after]
  reusable:
    environments:
      local:
        command: "sleep 60"
        ports: {{ tcp: {ext_port} }}
        reuseExternal: {{ port: {ext_port}, matchCwd: false }}
        beforeStop: [ext_before]
        afterStop: [ext_after]
  secretfail:
    environments:
      local:
        command: "sleep 60"
        beforeStop: [failing_secret_hook]
"#,
            events = events_file.display(),
            shared = shared_events.display(),
            force = force_events.display(),
            ext = ext_events.display(),
        ),
    )
    .unwrap();

    // 1. Dry-run and explain expose beforeStop/afterStop.
    let dry = cli_json(&repo, &state, &["start", "solo=local", "--dry-run"], 0);
    assert_eq!(
        dry["services"]["solo"]["beforeStop"],
        serde_json::json!(["run_before"])
    );
    assert_eq!(
        dry["services"]["solo"]["afterStop"],
        serde_json::json!(["run_after"])
    );
    let explained = cli_json(&repo, &state, &["explain", "solo=local", "--compact"], 0);
    assert_eq!(
        explained["services"]["solo"]["beforeStop"],
        serde_json::json!(["run_before"])
    );
    assert_eq!(
        explained["services"]["solo"]["afterStop"],
        serde_json::json!(["run_after"])
    );

    // 2. Start solo, wait until run.pid exists, then delete runtree.yaml and stop:
    //    hooks must still execute from daemon RAM, beforeStop while PID alive and afterStop after exit.
    let solo_start = cli_json(&repo, &state, &["start", "solo=local", "--compact"], 0);
    let solo_id = solo_start["id"].as_str().unwrap().to_string();
    for _ in 0..40 {
        if repo.join("run.pid").is_file() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(repo.join("run.pid").is_file());
    let saved_yaml = fs::read_to_string(repo.join("runtree.yaml")).unwrap();
    fs::remove_file(repo.join("runtree.yaml")).unwrap();

    cli_json(&repo, &state, &["stop", "--id", &solo_id, "--compact"], 0);
    let recorded = fs::read_to_string(&events_file).unwrap();
    let lines: Vec<&str> = recorded.lines().collect();
    assert_eq!(
        lines,
        vec!["before:alive", "after:dead"],
        "beforeStop must run while process is alive and afterStop after exit, even if runtree.yaml disappeared"
    );

    // Restore runtree.yaml for subsequent cases.
    fs::write(repo.join("runtree.yaml"), saved_yaml).unwrap();

    // 3. Ref-count-aware shared service: hooks skip while second owner remains, then run on last owner.
    let run_a = cli_json(
        &repo,
        &state,
        &["start", "consumer=a", "shared=local", "--compact"],
        0,
    );
    let id_a = run_a["id"].as_str().unwrap().to_string();
    let run_b = cli_json(
        &repo,
        &state,
        &["start", "consumer=b", "shared=local", "--compact"],
        0,
    );
    let id_b = run_b["id"].as_str().unwrap().to_string();

    let stop_a = cli_json(&repo, &state, &["stop", "--id", &id_a, "--compact"], 0);
    assert_eq!(stop_a["services"]["shared"]["action"], "kept-shared");
    assert!(
        !shared_events.exists(),
        "teardown hooks must NOT run while another owner still holds shared service"
    );

    let stop_b = cli_json(&repo, &state, &["stop", "--id", &id_b, "--compact"], 0);
    assert_eq!(stop_b["services"]["shared"]["action"], "stopped");
    assert_eq!(
        fs::read_to_string(&shared_events)
            .unwrap()
            .lines()
            .collect::<Vec<_>>(),
        vec!["shared-before", "shared-after"]
    );

    // 4. `stop --force` skips beforeStop/afterStop hooks.
    let f_start = cli_json(&repo, &state, &["start", "forced=local", "--compact"], 0);
    let f_id = f_start["id"].as_str().unwrap().to_string();
    cli_json(
        &repo,
        &state,
        &["stop", "--id", &f_id, "--force", "--compact"],
        0,
    );
    assert!(
        !force_events.exists(),
        "stop --force must skip beforeStop and afterStop hooks"
    );

    // 5. External reused service (`kept-external`) skips beforeStop/afterStop hooks and stays alive.
    let ext_child = Command::new("python3")
        .args([
            "-c",
            &format!(
                "import socket, time\ns = socket.socket()\ns.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)\ns.bind(('127.0.0.1', {ext_port}))\ns.listen(5)\ntime.sleep(30)\n"
            ),
        ])
        .spawn()
        .unwrap();
    let _ext_guard = ChildGuard::new(ext_child);
    let mut ext_listening = false;
    for _ in 0..40 {
        if std::net::TcpStream::connect(("127.0.0.1", ext_port)).is_ok() {
            ext_listening = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(ext_listening, "external TCP fixture should bind {ext_port}");
    let ext_start = cli_json(&repo, &state, &["start", "reusable=local", "--compact"], 0);
    assert_eq!(ext_start["services"]["reusable"]["action"], "reused");
    assert_eq!(ext_start["services"]["reusable"]["ownership"], "external");
    let ext_id = ext_start["id"].as_str().unwrap().to_string();
    let ext_stop = cli_json(&repo, &state, &["stop", "--id", &ext_id, "--compact"], 0);
    assert_eq!(ext_stop["services"]["reusable"]["action"], "kept-external");
    assert!(
        !ext_events.exists(),
        "teardown hooks must NOT run for kept-external processes"
    );

    // 6. Failing beforeStop hook does NOT abort stop and redacts secret values in lifecycle logs.
    let sf_start = cli_json(
        &repo,
        &state,
        &["start", "secretfail=local", "forced=local", "--compact"],
        0,
    );
    let sf_id = sf_start["id"].as_str().unwrap().to_string();
    let sf_stop = cli_json(
        &repo,
        &state,
        &["stop", "secretfail", "--id", &sf_id, "--compact"],
        0,
    );
    assert_eq!(sf_stop["services"]["secretfail"]["action"], "stopped");
    let sf_logs = cli_json(
        &repo,
        &state,
        &["logs", "--id", &sf_id, "--include-lifecycle"],
        0,
    );
    let serialized = sf_logs.to_string();
    assert!(
        serialized.contains("before-stop-failed"),
        "expected before-stop-failed lifecycle event: {serialized}"
    );
    assert!(
        !serialized.contains("ultra-secret-teardown-val"),
        "secret leaked in lifecycle logs: {serialized}"
    );
    cli_json(
        &repo,
        &state,
        &["stop", "--id", &sf_id, "--force", "--compact"],
        0,
    );
}

#[test]
fn scratch_dirs_exist_enforce_scope_variance_and_auto_prune() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let linked = tmp.path().join("linked");
    let linked_gc = tmp.path().join("linked-gc");
    let state = tmp.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    fs::create_dir(&repo).unwrap();
    init_preparation_repo(&repo);

    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: scratch-test
routing: { enabled: false }
services:
  app:
    environments:
      local:
        command: |
          sh -c '
            test -d "$RUNTREE_RUN_DIR" && test -d "$RUNTREE_WORKTREE_DATA_DIR"
            echo ok > "$RUNTREE_RUN_DIR/run.txt"
            echo ok > "$RUNTREE_WORKTREE_DATA_DIR/wt.txt"
            printf "%s\n%s\n" "$RUNTREE_RUN_DIR" "$RUNTREE_WORKTREE_DATA_DIR" > dirs.txt.tmp && mv dirs.txt.tmp dirs.txt
            sleep 60
          '
        env:
          TPL_RUN_DIR: "{{ run.dir }}"
          TPL_WT_DATA_DIR: "{{ worktree.dataDir }}"
"#,
    )
    .unwrap();
    run_git(&repo, &["add", "."]);
    run_git(
        &repo,
        &[
            "-c",
            "user.name=Dev",
            "-c",
            "user.email=d@example.org",
            "commit",
            "-m",
            "add config",
        ],
    );
    run_git(
        &repo,
        &[
            "worktree",
            "add",
            "-b",
            "feat-scratch",
            linked.to_str().unwrap(),
        ],
    );
    run_git(
        &repo,
        &[
            "worktree",
            "add",
            "-b",
            "feat-scratch-gc",
            linked_gc.to_str().unwrap(),
        ],
    );

    // 1. Scope variance validation rejects run.dir in worktree scope and worktree.dataDir in repository scope.
    let bad_wt = tmp.path().join("bad-wt.yaml");
    fs::write(
        &bad_wt,
        r#"
version: 1
project: bad-wt
routing: { enabled: false }
services:
  bad_wt:
    environments:
      local:
        scope: worktree
        command: "sleep 10"
        env: { LEAK: "{{ run.dir }}" }
"#,
    )
    .unwrap();
    let bad_repo = tmp.path().join("bad-repo.yaml");
    fs::write(
        &bad_repo,
        r#"
version: 1
project: bad-repo
routing: { enabled: false }
services:
  bad_repo:
    environments:
      local:
        scope: repository
        command: "sleep 10"
        env: { LEAK: "{{ worktree.dataDir }}" }
"#,
    )
    .unwrap();
    let err_wt = cli_json(
        &repo,
        &state,
        &[
            "--config",
            bad_wt.to_str().unwrap(),
            "explain",
            "bad_wt=local",
        ],
        2,
    );
    assert_eq!(err_wt["error"]["code"], "SHARED_SCOPE_VARIANCE");
    let err_repo = cli_json(
        &repo,
        &state,
        &[
            "--config",
            bad_repo.to_str().unwrap(),
            "explain",
            "bad_repo=local",
        ],
        2,
    );
    assert_eq!(err_repo["error"]["code"], "SHARED_SCOPE_VARIANCE");

    // 2. Start in linked worktree, verify both scratch dirs exist with files, stop prunes run.dir, wt rm prunes worktree.dataDir.
    let started = cli_json(&linked, &state, &["start", "app=local", "--compact"], 0);
    let run_id = started["id"].as_str().unwrap().to_string();
    for _ in 0..40 {
        if linked.join("dirs.txt").is_file() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let dirs_raw = fs::read_to_string(linked.join("dirs.txt")).unwrap();
    let mut lines = dirs_raw.lines();
    let run_dir = std::path::PathBuf::from(lines.next().unwrap());
    let wt_data_dir = std::path::PathBuf::from(lines.next().unwrap());
    assert!(run_dir.join("run.txt").is_file());
    assert!(wt_data_dir.join("wt.txt").is_file());

    cli_json(&linked, &state, &["stop", "--id", &run_id, "--compact"], 0);
    assert!(
        !run_dir.exists(),
        "run.dir should be pruned on stop: {}",
        run_dir.display()
    );
    assert!(
        wt_data_dir.exists(),
        "worktree.dataDir should survive stop until worktree removal"
    );

    cli_json(&repo, &state, &["wt", "rm", "feat-scratch", "--force"], 0);
    assert!(
        !wt_data_dir.exists(),
        "worktree.dataDir should be pruned on wt rm: {}",
        wt_data_dir.display()
    );

    // 3. Externally deleted linked worktree cleaned via `wt gc --prune-git` also prunes worktree.dataDir.
    let gc_start = cli_json(&linked_gc, &state, &["start", "app=local", "--compact"], 0);
    assert_eq!(gc_start["ok"], true);
    for _ in 0..40 {
        if linked_gc.join("dirs.txt").is_file() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let gc_dirs_raw = fs::read_to_string(linked_gc.join("dirs.txt")).unwrap();
    let gc_wt_data_dir = std::path::PathBuf::from(gc_dirs_raw.lines().nth(1).unwrap());
    assert!(gc_wt_data_dir.join("wt.txt").is_file());
    fs::remove_dir_all(&linked_gc).unwrap();

    cli_json(&repo, &state, &["wt", "gc", "--prune-git"], 0);
    assert!(
        !gc_wt_data_dir.exists(),
        "worktree.dataDir should be pruned on wt gc: {}",
        gc_wt_data_dir.display()
    );
}

#[test]
fn prepare_command_hydrates_and_runs_tasks_without_spawning_daemon() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let linked = tmp.path().join("linked");
    let state = tmp.path().join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    fs::create_dir(&repo).unwrap();
    init_preparation_repo(&repo);

    fs::write(repo.join(".env.shared"), "SHARED=1\n").unwrap();
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: prep-phase
routing: { enabled: false }
contexts:
  tier:
    dev: { values: { label: "dev" } }
    prod: { values: { label: "prod" }, confirm: true }
worktree:
  copy: [.env.shared]
tasks:
  build_a:
    scope: worktree
    check: test -f .built_a
    command: echo built-a > .built_a
  build_b:
    scope: worktree
    check: test -f .built_b
    command: echo built-b > .built_b
  build_prod:
    scope: worktree
    check: test -f .built_prod
    command: echo built-prod > .built_prod
services:
  alpha:
    environments:
      local:
        bind: { tier: dev }
        prepare: [build_a]
        command: "sleep 30"
      prod:
        bind: { tier: prod }
        prepare: [build_prod]
        command: "sleep 30"
  beta:
    environments:
      local:
        bind: { tier: dev }
        prepare: [build_b]
        command: "sleep 30"
"#,
    )
    .unwrap();
    run_git(&repo, &["add", "runtree.yaml"]);
    run_git(
        &repo,
        &[
            "-c",
            "user.name=Dev",
            "-c",
            "user.email=d@example.org",
            "commit",
            "-m",
            "config",
        ],
    );
    run_git(
        &repo,
        &[
            "worktree",
            "add",
            "-b",
            "feat-prep",
            linked.to_str().unwrap(),
        ],
    );

    // 1. Dry-run prepare previews without touching disk or spawning daemon, and uses `setup` key.
    let dry = cli_json(&linked, &state, &["prepare", "--all", "--dry-run"], 0);
    assert_eq!(dry["dryRun"], true);
    assert_eq!(dry["all"], true);
    assert!(dry.get("setup").is_some());
    assert!(dry.get("hydration").is_none());
    assert!(!linked.join(".env.shared").exists());
    assert!(!linked.join(".built_a").exists());

    // 2. `prepare --all` refuses without `--yes` when any environment with `prepare:` is protected (even via context confirm).
    let confirm_err = cli_json(&linked, &state, &["prepare", "--all"], 4);
    assert_eq!(confirm_err["error"]["code"], "CONFIRMATION_REQUIRED");
    assert_eq!(
        confirm_err["error"]["details"]["protected"],
        serde_json::json!(["alpha=prod"])
    );

    // 3. Live `runtree prepare --all --yes` works with `contexts:`, sets up files, and runs all prepare tasks without spawning daemon.
    let prep = cli_json(
        &linked,
        &state,
        &["prepare", "--all", "--yes", "--compact"],
        0,
    );
    assert_eq!(prep["ok"], true);
    assert_eq!(prep["dryRun"], false);
    assert!(prep.get("setup").is_some());
    assert!(prep.get("hydration").is_none());
    assert!(
        prep["nextActions"]
            .as_array()
            .is_some_and(|a| !a.is_empty()),
        "expected nextActions in prepare JSON: {prep}"
    );
    assert!(linked.join(".env.shared").is_file());
    assert!(linked.join(".built_a").is_file());
    assert!(linked.join(".built_b").is_file());
    assert!(linked.join(".built_prod").is_file());

    let daemon_st = cli_json(&linked, &state, &["daemon", "status"], 0);
    assert_eq!(
        daemon_st["running"], false,
        "runtree prepare must never spawn the daemon"
    );

    // 4. Subsequent `runtree start` observes satisfied check gates (`skipped`).
    let started = cli_json(&linked, &state, &["start", "alpha=local", "--compact"], 0);
    assert_eq!(started["tasks"]["build_a"]["status"], "skipped");
    let run_id = started["id"].as_str().unwrap().to_string();
    cli_json(&linked, &state, &["stop", "--id", &run_id, "--compact"], 0);
}

#[test]
fn machine_policy_confirm_mode_and_external_reuse_cannot_be_bypassed() {
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;

    let tmp = TempDir::new().unwrap();
    let repo_a = tmp.path().join("repo-a");
    let repo_b = tmp.path().join("repo-b");
    let home_state = tmp.path().join("home-state");
    let alt_state = tmp.path().join("alt-state");
    fs::create_dir_all(&repo_a).unwrap();
    fs::create_dir_all(&repo_b).unwrap();
    install_loopback_server(&repo_a);

    // Live external HTTP server fixture to test `runtime.allowExternalReuse: false` across repos.
    let mut ext_child = Command::new("python3")
        .args(["loopback.py", "0"])
        .current_dir(&repo_a)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let ext_stdout = ext_child.stdout.take().unwrap();
    let _ext_guard = ChildGuard::new(ext_child);
    let ext_port: u16 = BufReader::new(ext_stdout)
        .lines()
        .next()
        .unwrap()
        .unwrap()
        .parse()
        .unwrap();

    let yaml_for = |project: &str| {
        format!(
            r#"version: 1
project: {project}
routing: {{ enabled: false }}
tasks:
  deploy:
    confirm: true
    command: "echo deployed"
services:
  app:
    environments:
      local:
        command: "sleep 30"
        reuseExternal: {{ port: {ext_port}, matchCwd: false }}
        route: {{ mode: direct }}
      prod:
        confirm: true
        command: "sleep 30"
"#
        )
    };
    let cfg_a = repo_a.join("runtree.yaml");
    let cfg_b = repo_b.join("runtree.yaml");
    fs::write(&cfg_a, yaml_for("alpha")).unwrap();
    fs::write(&cfg_b, yaml_for("beta")).unwrap();

    // 1. `policy.confirmMode: tty-only` rejects `--yes` in non-TTY even with explicit `--config` and `--state-dir`.
    let machine_cfg = write_machine_config(
        &home_state,
        "policy:\n  confirmMode: tty-only\nruntime:\n  allowExternalReuse: false\n",
    );
    let machine_cfg_str = machine_cfg.to_string_lossy().to_string();

    let run_with_alt_state = |cwd: &Path, args: &[&str], expected_exit: i32| -> Value {
        let out = Command::new(runtree_bin())
            .current_dir(cwd)
            .env_remove("RUNTREE_DAEMON_SOCKET")
            .env_remove("RUNTREE_HOME")
            .env("HOME", &home_state)
            .arg("--state-dir")
            .arg(&alt_state)
            .arg("--json")
            .args(args)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(expected_exit), "{args:?}: {out:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    };

    let tty_start = run_with_alt_state(
        &repo_a,
        &[
            "start",
            "app=prod",
            "--yes",
            "--config",
            cfg_a.to_str().unwrap(),
        ],
        4,
    );
    assert_eq!(tty_start["error"]["code"], "CONFIRMATION_REQUIRED");
    assert_eq!(tty_start["error"]["details"]["confirmMode"], "tty-only");
    assert_eq!(
        tty_start["error"]["details"]["policySource"],
        machine_cfg_str
    );

    let tty_run = run_with_alt_state(
        &repo_a,
        &[
            "run",
            "deploy",
            "--select",
            "app=local",
            "--yes",
            "--config",
            cfg_a.to_str().unwrap(),
        ],
        4,
    );
    assert_eq!(tty_run["error"]["code"], "CONFIRMATION_REQUIRED");
    assert_eq!(tty_run["error"]["details"]["confirmMode"], "tty-only");
    assert_eq!(tty_run["error"]["details"]["policySource"], machine_cfg_str);

    // 2. `policy.confirmMode: deny-all` blocks protected start and run even with `--yes` with `CONFIRMATION_DENIED`.
    write_machine_config(
        &home_state,
        "policy:\n  confirmMode: deny-all\nruntime:\n  allowExternalReuse: false\n",
    );
    for args in [
        vec![
            "start",
            "app=prod",
            "--yes",
            "--config",
            cfg_a.to_str().unwrap(),
        ],
        vec![
            "run",
            "deploy",
            "--select",
            "app=local",
            "--yes",
            "--config",
            cfg_a.to_str().unwrap(),
        ],
    ] {
        let denied = run_with_alt_state(&repo_a, &args, 4);
        assert_eq!(denied["error"]["code"], "CONFIRMATION_DENIED", "{denied}");
        assert_eq!(denied["error"]["details"]["confirmMode"], "deny-all");
        assert_eq!(denied["error"]["details"]["policySource"], machine_cfg_str);
    }

    // 3. `runtime.allowExternalReuse: false` disables external reuse across BOTH repos and cannot be
    //    bypassed via explicit `--config` or alternate `--state-dir`.
    for (repo, cfg) in [(&repo_a, &cfg_a), (&repo_b, &cfg_b)] {
        let dry = run_with_alt_state(
            repo,
            &[
                "start",
                "app=local",
                "--dry-run",
                "--config",
                cfg.to_str().unwrap(),
            ],
            0,
        );
        assert_eq!(
            dry["services"]["app"]["ownership"],
            "managed",
            "allowExternalReuse: false must block external reuse in {}: {dry}",
            repo.display()
        );
    }
}

#[test]
fn machine_limits_max_active_runs_and_idle_timeout_preserve_external_processes() {
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state_limit = tmp.path().join("state-limit");
    let state_idle = tmp.path().join("state-idle");
    let _guard_limit = DaemonGuard::for_state_dir(&state_limit);
    let _guard_idle = DaemonGuard::for_state_dir(&state_idle);
    fs::create_dir(&repo).unwrap();
    install_loopback_server(&repo);

    // Live external HTTP server fixture that must survive idle-timeout auto-stop.
    let mut ext_child = Command::new("python3")
        .args(["loopback.py", "0"])
        .current_dir(&repo)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let ext_stdout = ext_child.stdout.take().unwrap();
    let _ext_guard = ChildGuard::new(ext_child);
    let ext_port: u16 = BufReader::new(ext_stdout)
        .lines()
        .next()
        .unwrap()
        .unwrap()
        .parse()
        .unwrap();

    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"version: 1
project: limits-demo
routing: {{ enabled: false }}
tasks:
  record_stop:
    command: "echo idle-stopped > .idle_stopped_marker"
services:
  alpha:
    environments:
      local:
        command: "sleep 60"
  beta:
    environments:
      local:
        command: "sleep 60"
  upstream:
    environments:
      local:
        command: "exit 1"
        reuseExternal: {{ port: {ext_port}, matchCwd: false }}
        route: {{ mode: direct }}
        ready: {{ http: "{{{{ internalUrl }}}}", timeout: 3s }}
  worker:
    environments:
      local:
        dependsOn: [upstream]
        command: "echo $$ > .worker.pid && sleep 60"
        ready: {{ command: "test -s .worker.pid", timeout: 5s }}
        afterStop: [record_stop]
"#
        ),
    )
    .unwrap();

    // Part 1: `limits.maxActiveRuns: 1` rejects a 2nd concurrent run with `ACTIVE_RUN_LIMIT_REACHED` (exit 5).
    write_machine_config(&state_limit, "limits:\n  maxActiveRuns: 1\n");
    let run1 = cli_json(
        &repo,
        &state_limit,
        &["start", "alpha=local", "--compact"],
        0,
    );
    let run1_id = run1["id"].as_str().unwrap().to_string();

    let limit_err = cli_json(
        &repo,
        &state_limit,
        &["start", "beta=local", "--compact"],
        5,
    );
    assert_eq!(limit_err["error"]["code"], "ACTIVE_RUN_LIMIT_REACHED");
    assert_eq!(limit_err["error"]["exitCode"], 5);
    assert_eq!(limit_err["error"]["details"]["maxActiveRuns"], 1);
    assert_eq!(limit_err["error"]["details"]["activeCount"], 1);
    let active_runs = limit_err["error"]["details"]["activeRuns"]
        .as_array()
        .unwrap();
    assert_eq!(active_runs.len(), 1);
    assert_eq!(active_runs[0]["id"], run1_id);
    assert!(
        limit_err["error"]["hint"]
            .as_str()
            .unwrap()
            .contains(&format!("runtree stop --id {run1_id}")),
        "expected concrete stop hint: {limit_err}"
    );

    // Stopping run 1 frees the slot so run 2 succeeds.
    cli_json(
        &repo,
        &state_limit,
        &["stop", "--id", &run1_id, "--compact"],
        0,
    );
    let run2 = cli_json(
        &repo,
        &state_limit,
        &["start", "beta=local", "--compact"],
        0,
    );
    let run2_id = run2["id"].as_str().unwrap().to_string();
    cli_json(
        &repo,
        &state_limit,
        &["stop", "--id", &run2_id, "--compact"],
        0,
    );

    // Part 2: `limits.idleTimeout: 2s` auto-stops an idle run cleanly without touching external processes.
    write_machine_config(&state_idle, "limits:\n  idleTimeout: 2s\n");
    let idle_run = cli_json(
        &repo,
        &state_idle,
        &["start", "upstream=local", "worker=local", "--compact"],
        0,
    );
    assert_eq!(idle_run["services"]["upstream"]["action"], "reused");
    let worker_pid: i32 = fs::read_to_string(repo.join(".worker.pid"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(worker_pid > 1);

    let deadline = Instant::now() + Duration::from_secs(12);
    let mut stopped = false;
    while Instant::now() < deadline {
        if repo.join(".idle_stopped_marker").is_file() {
            let st = cli_json(&repo, &state_idle, &["status", "--active", "--compact"], 0);
            if st["deployments"].as_array().is_some_and(Vec::is_empty) {
                stopped = true;
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    assert!(
        stopped,
        "expected limits.idleTimeout: 2s to auto-stop the idle run and fire afterStop hook"
    );
    // Managed worker process is terminated.
    let worker_alive = Command::new("kill")
        .args(["-0", &worker_pid.to_string()])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    assert!(
        !worker_alive,
        "managed worker pid {worker_pid} should be terminated by idle timeout"
    );
    // External process MUST still be alive and accepting connections!
    assert!(
        std::net::TcpStream::connect(("127.0.0.1", ext_port)).is_ok(),
        "external process on port {ext_port} must survive idle-timeout stop"
    );
}

#[test]
fn confirm_mode_blocks_env_command_across_commands_and_shell_strips_env_exclude() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let home = tmp.path().join("home");
    let state = tmp.path().join("state");
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&home).unwrap();
    let marker = repo.join(".envcmd-ran");

    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"version: 1
project: confirm-audit
routing: {{ enabled: false }}
tasks:
  inspect:
    command: "echo task-ran"
services:
  app:
    environments:
      local:
        command: "sleep 30"
        envExclude: [BLOCKED_HOST_VAR]
        env:
          ALLOWED_VAR: ok
      prod:
        confirm: true
        url: "http://127.0.0.1:9"
        envCommand: "touch '{}' && echo PROD_SECRET=top-secret-42"
        secrets: [PROD_SECRET]
        logs:
          command: "echo remote-log-line"
        verify:
          ping:
            command: "echo verify-ran"
"#,
            marker.display()
        ),
    )
    .unwrap();

    // 1. `policy.confirmMode: deny-all` blocks exec, run, shell, env, env --reveal, verify, and
    //    remote logs BEFORE executing `envCommand`.
    write_machine_config(&home, "policy:\n  confirmMode: deny-all\n");

    let run_cmd = |args: &[&str], expected_exit: i32| -> Value {
        let out = Command::new(runtree_bin())
            .current_dir(&repo)
            .env_remove("RUNTREE_DAEMON_SOCKET")
            .env_remove("RUNTREE_HOME")
            .env("HOME", &home)
            .arg("--state-dir")
            .arg(&state)
            .arg("--json")
            .args(args)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(expected_exit), "{args:?}: {out:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    };

    for args in [
        vec!["start", "app=prod", "--dry-run"],
        vec![
            "exec",
            "--dry-run",
            "--select",
            "app=prod",
            "--",
            "echo",
            "hi",
        ],
        vec!["run", "inspect", "--dry-run", "--select", "app=prod"],
        vec!["exec", "--select", "app=prod", "--yes", "--", "echo", "hi"],
        vec!["run", "inspect", "--select", "app=prod", "--yes"],
        vec!["shell", "app", "--select", "app=prod", "--yes"],
        vec!["env", "app", "--select", "app=prod", "--reveal", "--yes"],
        vec!["env", "app", "--select", "app=prod", "--yes"],
        vec!["verify", "--select", "app=prod", "--yes"],
        vec!["logs", "app", "--select", "app=prod", "--yes"],
        vec!["open", "--list", "--select", "app=prod"],
        vec!["url", "--select", "app=prod"],
    ] {
        let denied = run_cmd(&args, 4);
        assert_eq!(
            denied["error"]["code"], "CONFIRMATION_DENIED",
            "{args:?}: {denied}"
        );
        assert!(
            !marker.exists(),
            "envCommand executed despite deny-all for {args:?}"
        );
    }

    // 1b. Invalid arguments or unknown targets fail fast before confirmation gating (and without
    //     executing `envCommand`), preserving exit codes 2/3 even under `deny-all`.
    for (args, expected_exit, expected_code) in [
        (
            vec!["run", "ghost", "--select", "app=prod"],
            3,
            "TASK_NOT_FOUND",
        ),
        (
            vec!["shell", "ghost", "--select", "app=prod"],
            3,
            "SERVICE_NOT_FOUND",
        ),
        (
            vec!["env", "ghost", "--select", "app=prod", "--reveal"],
            3,
            "SERVICE_NOT_FOUND",
        ),
        (
            vec![
                "env", "app", "--select", "app=prod", "--format", "bad", "--reveal",
            ],
            2,
            "INVALID_ARGS",
        ),
        (
            vec![
                "exec", "-s", "ghost", "--select", "app=prod", "--", "echo", "hi",
            ],
            3,
            "SERVICE_NOT_FOUND",
        ),
        (
            vec!["exec", "--select", "app=prod", "--"],
            2,
            "INVALID_ARGS",
        ),
    ] {
        let err = run_cmd(&args, expected_exit);
        assert_eq!(err["error"]["code"], expected_code, "{args:?}: {err}");
        assert!(
            !marker.exists(),
            "envCommand executed on invalid target {args:?}"
        );
    }

    // 2. Under default `allow-yes`, `env --reveal`, `verify`, `logs`, and `shell` still require
    //    `--yes` in non-TTY BEFORE running `envCommand`, while `--dry-run` remains exempt without
    //    `--yes`, and live actions succeed once `--yes` is supplied.
    write_machine_config(&home, "policy:\n  confirmMode: allow-yes\n");
    for args in [
        vec!["env", "app", "--select", "app=prod", "--reveal"],
        vec!["verify", "--select", "app=prod"],
        vec!["logs", "app", "--select", "app=prod"],
        vec!["shell", "app", "--select", "app=prod"],
    ] {
        let req = run_cmd(&args, 4);
        assert_eq!(
            req["error"]["code"], "CONFIRMATION_REQUIRED",
            "{args:?}: {req}"
        );
        assert!(
            !marker.exists(),
            "envCommand executed before confirmation for {args:?}"
        );
    }

    let dry_ok = run_cmd(&["start", "app=prod", "--dry-run"], 0);
    assert_eq!(dry_ok["ok"], true);
    let _ = fs::remove_file(&marker);

    let revealed = run_cmd(
        &["env", "app", "--select", "app=prod", "--reveal", "--yes"],
        0,
    );
    assert_eq!(revealed["variables"]["PROD_SECRET"], "top-secret-42");
    assert!(marker.exists(), "envCommand should run once confirmed");

    // 3. `runtree shell` strips `envExclude` variables inherited from the caller's environment.
    let probe_shell = tmp.path().join("probe-shell.sh");
    fs::write(
        &probe_shell,
        "#!/bin/sh\nprintf 'BLOCKED=%s ALLOWED=%s\\n' \"${BLOCKED_HOST_VAR:-<unset>}\" \"${ALLOWED_VAR:-<unset>}\"\n",
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&probe_shell, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let out = Command::new(runtree_bin())
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .env_remove("RUNTREE_HOME")
        .env("HOME", &home)
        .env("SHELL", &probe_shell)
        .env("BLOCKED_HOST_VAR", "must-be-stripped")
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "shell",
            "app",
            "--select",
            "app=local",
            "--configured",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("BLOCKED=<unset> ALLOWED=ok"),
        "expected BLOCKED_HOST_VAR to be stripped from shell child env, got: {stdout}"
    );
}
