use crate::*;
use runtree_protocol::{AgentOrigin, WorktreeInfo};
use std::fs;
use tempfile::TempDir;

#[test]
fn launch_preserves_arguments_for_any_executable() {
    use command::{LaunchCommand, build_launch_command};
    for bin in ["vite", "unknown-server"] {
        assert_eq!(
            build_launch_command(&format!("{bin} 'two words' \"\"")),
            LaunchCommand::Direct(vec![bin.into(), "two words".into(), String::new()])
        );
    }
    let script = "FOO=bar app && echo done";
    assert_eq!(
        build_launch_command(script),
        LaunchCommand::Shell(script.into())
    );
}

#[test]
fn sanitizes_macos_kern_procargs2_aux_bleed() {
    let cleaned = process_probe::sanitize_argv_tokens([
        "redis-server",
        "*:6379",
        "ptr_munge=",
        "main_stack=",
        "executable_file=0x1a0100000f,0x81a580c",
        "dyld_file=0x1a0100000f,0x123",
    ]);
    assert_eq!(cleaned, "redis-server *:6379");
}

#[test]
fn starter_is_minimal_and_preset_free_even_with_manifests() {
    let dir = TempDir::new().unwrap();
    fs::write(
        dir.path().join("pnpm-workspace.yaml"),
        "packages:\n  - apps/*\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("docker-compose.yml"),
        "services:\n  storage:\n    image: postgres:17\n    ports: ['12345:5432']\n# redis\n",
    )
    .unwrap();
    fs::create_dir_all(dir.path().join("apps/web")).unwrap();
    fs::write(
        dir.path().join("apps/web/package.json"),
        r#"{"name":"web","scripts":{"dev":"vite"},"dependencies":{"react":"^19"}}"#,
    )
    .unwrap();
    fs::create_dir_all(dir.path().join("apps/api")).unwrap();
    fs::write(
        dir.path().join("apps/api/pyproject.toml"),
        "[project]\nname='api'\n",
    )
    .unwrap();

    let cfg = scaffolder::starter_config("Demo App");
    assert_eq!(cfg.services.len(), 1);
    assert!(cfg.presets.is_empty() && cfg.default_preset.is_none());

    let c_yaml = scaffolder::render_starter_yaml(&cfg.project);
    assert!(c_yaml.contains("yaml-language-server"));

    fs::write(
        dir.path().join("AGENTS.md"),
        "# Team Rules\nKeep commits clean.\n",
    )
    .unwrap();
    let docs1 = skill::write_agent_docs(dir.path(), &cfg).unwrap();
    assert!(
        docs1
            .skill_path
            .ends_with(".agents/skills/runtree/SKILL.md")
    );
    assert!(docs1.updated_agents_md);
    let agents_txt = fs::read_to_string(&docs1.agents_md_path).unwrap();
    assert!(agents_txt.contains("# Team Rules"));
    assert!(agents_txt.contains("<!-- runtree:start -->"));
    let docs2 = skill::write_agent_docs(dir.path(), &cfg).unwrap();
    assert!(!docs2.updated_agents_md);

    let sync = skill::check_skill_sync(dir.path(), &cfg);
    assert!(sync.exists && sync.in_sync);
}

#[test]
fn parses_linux_proc_net_tcp_listening_inodes() {
    let sample = "\
  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 0100007F:1538 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 45678 1 00000000 100 0 0 10 0
   1: 00000000:1004 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 98765 1 00000000 100 0 0 10 0
   2: 0100007F:C350 0100007F:1538 01 00000000:00000000 00:00000000 00000000  1000        0 11111 1 00000000 100 0 0 10 0
";
    let listeners = process_probe::parse_proc_net_tcp_listening_inodes(sample);
    // 0x1538 = 5432, 0x1004 = 4100; row 2 has state 01 (ESTABLISHED) and must be ignored
    assert_eq!(listeners, vec![(5432, 45678), (4100, 98765)]);
}

#[test]
fn preflight_checks_executables_without_invoking_them() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TempDir::new().unwrap();
    let bin_dir = dir.path().join("bin");
    fs::create_dir_all(&bin_dir).unwrap();

    let fake_pnpm = bin_dir.join("pnpm");
    fs::write(&fake_pnpm, "#!/bin/sh\ntouch ran\nexit 1\n").unwrap();
    fs::set_permissions(&fake_pnpm, fs::Permissions::from_mode(0o755)).unwrap();

    let empty_env = std::collections::BTreeMap::new();
    let broken = command::check_service_binary_preflight(
        "server",
        "pnpm dev",
        dir.path(),
        &empty_env,
        Some(&bin_dir.to_string_lossy()),
    );
    assert!(broken.ok);
    assert!(!dir.path().join("ran").exists());
    assert_eq!(
        command::extract_primary_executable("dotenv -- app").as_deref(),
        Some("dotenv")
    );

    let missing = command::check_service_binary_preflight(
        "api",
        "definitely-missing-runtree-bin-xyz",
        dir.path(),
        &empty_env,
        Some(&bin_dir.to_string_lossy()),
    );
    assert!(!missing.ok);
    assert!(missing.resolved_path.is_none());

    let valid = command::check_service_binary_preflight(
        "sh_svc",
        "FOO=1 /bin/sh -c 'echo hi'",
        dir.path(),
        &empty_env,
        Some("/usr/bin:/bin"),
    );
    assert!(valid.ok, "expected valid /bin/sh preflight: {valid:?}");
}

#[test]
fn dollar_brace_escaping_task_file_interpolate_false_and_verify_resolution() {
    use runtree_protocol::RuntreeConfig;
    use std::collections::BTreeMap;

    let dir = TempDir::new().unwrap();
    let scripts_dir = dir.path().join("scripts");
    fs::create_dir_all(&scripts_dir).unwrap();
    let script_file = scripts_dir.join("ensure-db.sh");
    fs::write(&script_file, "#!/bin/sh\necho ENSURE_DB_OK\n").unwrap();

    let yaml = r#"
version: 1
project: v4app
services:
  api:
    environments:
      local:
        verify: {"api-json": {"http": "{{ services.api.internalUrl }}/health", "json": {"status": "ok"}}}
        command: "echo api"
        route: true
        ready:
          http: "{{ internalUrl }}/health"
          headers:
            X-Check-Env: "{{ environment }}"
          bodyContains: '"status":"ok"'
          bodyNotContains:
            - "Something went wrong"
            - "degraded"
          json:
            status: "ok"
            info.database.status: "up"
            meta.project: "{{ project }}"
          command: "node -e 'const x = 1; console.log(`${x}`);'"
          interpolate: false
tasks:
  inline-escaped:
    envFrom: api
    command: "node -e 'const n = \"{{ worktree.dbSlug }}\"; console.log(`db=$${n} fallback=${MISSING_VAR:-ok}`);'"
  raw-script:
    envFrom: api
    interpolate: false
    command: "node -e 'console.log(`${process.env.RUNTREE_PROJECT} {{ untouched }}`);'"
  file-task:
    envFrom: api
    file: scripts/ensure-db.sh
verify:
  home:
    http: "{{ services.api.url }}/"
    status: 200
    bodyNotContains: "Something went wrong"
presets:
  local:
    api: local
defaultPreset: local
"#;
    let cfg: RuntreeConfig = serde_yaml_ng::from_str(yaml).unwrap();
    cfg.validate().unwrap();

    let wt = WorktreeInfo {
        path: dir.path().to_string_lossy().to_string(),
        head: "abc".into(),
        branch: Some("feat/v4-test".into()),
        slug: "feat-v4-test".into(),
        is_main: false,
        is_detached: false,
        is_locked: false,
        is_prunable: false,
        origin: AgentOrigin::Git,
    };
    let resolved = resolver::resolve_deployment(
        &cfg,
        &wt,
        "local",
        &wt.path,
        &resolver::ResolveOptions {
            allocated_ports: BTreeMap::from([("api".into(), 4321)]),
            ..Default::default()
        },
    )
    .unwrap();

    let ready = resolved.services[0].ready.as_ref().unwrap();
    assert_eq!(ready.headers.get("X-Check-Env").unwrap(), "local");
    assert_eq!(ready.body_contains, vec!["\"status\":\"ok\""]);
    assert_eq!(
        ready.body_not_contains,
        vec!["Something went wrong", "degraded"]
    );
    assert_eq!(
        ready.json.get("meta.project").unwrap(),
        &serde_json::json!("v4app")
    );
    // interpolate: false preserves `${x}` verbatim!
    assert!(ready.command.as_deref().unwrap().contains("${x}"));

    // Verify checks merge root + env cleanly
    assert_eq!(resolved.verify.len(), 2);
    let api_chk = resolved
        .verify
        .iter()
        .find(|v| v.id == "api.api-json")
        .unwrap();
    assert_eq!(
        api_chk.http.as_deref(),
        Some("http://127.0.0.1:4321/health")
    );
    assert_eq!(
        api_chk.json.get("status").unwrap(),
        &serde_json::json!("ok")
    );

    // Escaped `$${n}` -> `${n}`, while `${MISSING_VAR:-ok}` -> `ok` and `{{ worktree.dbSlug }}` -> `feat_v4_test`
    let escaped_task = resolver::resolve_task(&cfg, &resolved, "inline-escaped").unwrap();
    assert!(
        escaped_task.command.contains("const n = \"feat_v4_test\""),
        "got: {}",
        escaped_task.command
    );
    assert!(
        escaped_task.command.contains("db=${n} fallback=ok"),
        "got: {}",
        escaped_task.command
    );

    // interpolate: false on task keeps `${process.env...}` and `{{ untouched }}` verbatim
    let raw_task = resolver::resolve_task(&cfg, &resolved, "raw-script").unwrap();
    assert!(
        raw_task
            .command
            .contains("${process.env.RUNTREE_PROJECT} {{ untouched }}")
    );

    // file: task resolves to script path inside worktree
    let file_task = resolver::resolve_task(&cfg, &resolved, "file-task").unwrap();
    assert_eq!(
        file_task.file.as_deref(),
        Some(script_file.to_string_lossy().as_ref())
    );

    // Path traversal on task.file must be rejected by validate()
    let bad_yaml = r#"
version: 1
project: bad
services:
  api:
    environments:
      local:
        command: echo hi
tasks:
  escape:
    file: ../outside.sh
presets:
  local:
    api: local
defaultPreset: local
"#;
    let bad_cfg: RuntreeConfig = serde_yaml_ng::from_str(bad_yaml).unwrap();
    assert!(bad_cfg.validate().is_err());
}

#[test]
fn write_agent_docs_tracks_created_unchanged_and_updated_diffs() {
    use runtree_protocol::RuntreeConfig;
    use std::collections::BTreeMap;

    let dir = TempDir::new().unwrap();
    let yaml = r#"
version: 1
project: diffdemo
services:
  web:
    environments:
      local:
        command: echo web
presets:
  local:
    web: local
defaultPreset: local
"#;
    let mut cfg: RuntreeConfig = serde_yaml_ng::from_str(yaml).unwrap();
    let first = skill::write_agent_docs(dir.path(), &cfg).unwrap();
    let guide = fs::read_to_string(&first.skill_path).unwrap();
    for expected in [
        "start -i <service>=<environment>",
        "error.details.missing",
        "services.<id>.requirements",
        "--save-preset",
    ] {
        assert!(guide.contains(expected));
    }
    assert!(first.updated_skill);
    assert!(first.updated_agents_md);
    assert!(first.changes.iter().all(|c| c.status == "created"));

    let second = skill::write_agent_docs(dir.path(), &cfg).unwrap();
    assert!(!second.updated_skill);
    assert!(!second.updated_agents_md);
    assert!(second.changes.iter().all(|c| c.status == "unchanged"));

    // Add a staging env -> SKILL.md should be "updated" with `+ - `staging`...` in diff preview!
    cfg.presets.insert(
        "staging".into(),
        BTreeMap::from([("web".into(), "local".into())]),
    );
    let third = skill::write_agent_docs(dir.path(), &cfg).unwrap();
    assert!(third.updated_skill);
    let skill_change = third
        .changes
        .iter()
        .find(|c| c.path.ends_with("SKILL.md"))
        .unwrap();
    assert_eq!(skill_change.status, "updated");
    assert!(skill_change.added_lines >= 1);
    assert!(
        skill_change
            .preview
            .iter()
            .any(|line| line.starts_with("+ ") && line.contains("start -p staging")),
        "expected staging diff line, got: {:?}",
        skill_change.preview
    );
}

#[test]
fn preset_free_guides_track_protection_and_project_choices() {
    let dir = TempDir::new().unwrap();
    let mut cfg: runtree_protocol::RuntreeConfig = serde_yaml_ng::from_str(
        r#"
version: 1
project: sample
tasks:
  seed: {command: ./seed, confirm: true}
services:
  app:
    environments:
      local:
        command: ./serve
        compatibleWith: {peer: hosted}
        prepare: [seed]
  peer:
    environments:
      hosted: {url: https://example.test}
"#,
    )
    .unwrap();
    cfg.validate().unwrap();
    let written = skill::write_agent_docs(dir.path(), &cfg).unwrap();
    let guide = fs::read_to_string(&written.skill_path).unwrap();
    for expected in [
        "app=local",
        "peer=hosted",
        "Requires confirmation",
        "runtree run seed --id ID",
        "runtree start PAIRS",
        "runtree inspect diff api=local --vs api=local db=local --text",
        "deployments[].lastVerify",
        "services.<id>.originUrl",
        "startupReadiness",
    ] {
        assert!(guide.contains(expected), "{expected}");
    }
    assert!(!guide.contains("runtree start -p "));
    assert!(skill::check_skill_sync(dir.path(), &cfg).in_sync);
    cfg.tasks.get_mut("seed").unwrap().confirm = None;
    assert!(!skill::check_skill_sync(dir.path(), &cfg).in_sync);
    assert!(!skill::render_agent_skill(&cfg).contains(", Requires confirmation"));
}

#[test]
fn setup_and_debug_prompts_give_actionable_instructions() {
    let dir = TempDir::new().unwrap();
    let setup = prompt::build_setup_prompt(dir.path(), "sample");
    let word_count = setup.split_whitespace().count();
    assert!(
        word_count <= 420,
        "setup prompt should stay concise and progressive, got {word_count} words"
    );
    for expected in [
        "Stage 1",
        "Stage 2",
        "Stage 3",
        "runtree init --personal",
        "--section authoring",
        "skip straight to Stage 3",
        "Do not stop at `--dry-run`",
        "primary application",
        "what can run together",
        "what must agree",
        "operational variant",
        "`requires`",
        "`dependsOn`",
        "127.0.0.1",
        "{{ worktree.slug }}",
        "{{ worktree.dbSlug }}",
        "{{ worktree.slot }}",
        "{{ run.id }}",
        "0.0.0.0",
        "host socket mounts",
        "placeholder HTTP 200",
        "runtree inspect --text",
        "fixedPortWorktreeHazard",
        "runtree wt setup --dry-run --text",
        "runtree inspect diff api=local --vs api=local db=local --text",
        "missing gitignored `.env` files",
        "runtree start PAIRS --dry-run --text",
        "runtree start PAIRS --compact --json",
        "Verified live",
        "Preparation-check limits",
        "Fixed choices & exclusions",
        "service=environment",
        "repository evidence",
        "verify added presets live",
        "Omit `presets` and `defaultPreset`",
        "runtree start -i",
    ] {
        assert!(setup.contains(expected), "missing {expected}");
    }

    let debug = prompt::build_debug_prompt(
        "my-app",
        "feat-auth",
        "server=local",
        "rt-example",
        Some("server"),
        r#"{"ok":true}"#,
        Some("ERROR db missing"),
    );
    for expected in [
        "runtree status --id rt-example --compact --logs 25 --json",
        "runtree verify --id rt-example --check",
        "details.lastFailure",
        "details.listeningPorts",
    ] {
        assert!(
            debug.contains(expected),
            "debug prompt missing `{expected}`"
        );
    }
}

#[test]
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn native_socket_probe_attributes_a_listener_to_this_process() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let snap = process_probe::SystemProcessSnapshot::capture();
    assert!(
        snap.listeners
            .iter()
            .any(|s| s.pid == std::process::id() && s.port == port),
        "missing native listener: {:?}",
        snap.probe_warning
    );
}

#[test]
fn external_detection_requires_explicit_rules_and_matching_unmanaged_listeners() {
    use crate::detector::detect_external_service;
    use crate::process_probe::{ListeningSocket, OsProcessInfo, SystemProcessSnapshot};
    use runtree_protocol::RuntreeConfig;
    use std::collections::{BTreeMap, BTreeSet};

    let dir = TempDir::new().unwrap();
    let yaml = r#"
version: 1
project: detectdemo
services:
  postgres:
    environments:
      local:
        command: "echo pg"
        scope: repository
        reuseExternal: { port: 55432, process: "/postgres|docker/i", matchCwd: false }
        ready: { tcp: "127.0.0.1:55432" }
  worker:
    environments:
      local:
        command: "echo worker"
        reuseExternal: { process: "celery", matchCwd: false }
presets:
  local:
    postgres: local
    worker: local
defaultPreset: local
"#;
    let cfg: RuntreeConfig = serde_yaml_ng::from_str(yaml).unwrap();
    cfg.validate().unwrap();
    let wt = WorktreeInfo {
        path: dir.path().to_string_lossy().to_string(),
        head: "abc".into(),
        branch: Some("main".into()),
        slug: "main".into(),
        is_main: true,
        is_detached: false,
        is_locked: false,
        is_prunable: false,
        origin: AgentOrigin::Main,
    };
    let dep = resolver::resolve_deployment(
        &cfg,
        &wt,
        "local",
        &wt.path,
        &resolver::ResolveOptions::default(),
    )
    .unwrap();
    let pg = dep.services.iter().find(|s| s.id == "postgres").unwrap();
    let worker = dep.services.iter().find(|s| s.id == "worker").unwrap();

    assert!(dep.detect_warnings.iter().any(|w| w.contains("worker")));

    // 2. When com.docker.vmnetd is running but NOTHING is listening on 55432,
    // `detect_external_service` MUST return None (never false-match PID 612!).
    let mut procs = BTreeMap::new();
    procs.insert(
        612,
        OsProcessInfo {
            pid: 612,
            ppid: Some(1),
            command: "/Library/PrivilegedHelperTools/com.docker.vmnetd".into(),
            cwd: None,
        },
    );
    procs.insert(
        900,
        OsProcessInfo {
            pid: 900,
            ppid: Some(1),
            command: "celery -A app worker".into(),
            cwd: None,
        },
    );
    let snap_closed = SystemProcessSnapshot {
        processes: procs.clone(),
        listeners: vec![],
        probe_restricted: false,
        probe_warning: None,
    };
    assert_eq!(
        detect_external_service(pg, &snap_closed, &BTreeSet::new()),
        None,
        "postgres with closed port 55432 must NOT match com.docker.vmnetd"
    );
    // Meanwhile a no-port worker still matches by `detect.process`!
    let worker_hit = detect_external_service(worker, &snap_closed, &BTreeSet::new());
    assert!(worker_hit.is_some());
    assert_eq!(worker_hit.unwrap().0, Some(900));

    // A forwarding process is subject to the same constraints as any listener.
    procs.insert(
        700,
        OsProcessInfo {
            pid: 700,
            ppid: Some(1),
            command: "/Applications/Docker.app/Contents/MacOS/com.docker.backend".into(),
            cwd: None,
        },
    );
    let snap_open = SystemProcessSnapshot {
        processes: procs,
        listeners: vec![ListeningSocket {
            pid: 700,
            port: 55432,
            process_name: "com.docker.backend".into(),
            bind_addr: Some("127.0.0.1".into()),
            is_wildcard: false,
        }],
        probe_restricted: false,
        probe_warning: None,
    };
    let pg_hit = detect_external_service(pg, &snap_open, &BTreeSet::new()).unwrap();
    assert_eq!(pg_hit.0, Some(700));
    assert_eq!(pg_hit.1, Some(55432));
    assert!(detect_external_service(pg, &snap_open, &BTreeSet::from([700])).is_none());
    let mut strict = pg.clone();
    strict.detect.as_mut().unwrap().process = Some("postgres".into());
    assert!(detect_external_service(&strict, &snap_open, &BTreeSet::new()).is_none());
    strict.detect.as_mut().unwrap().process = None;
    assert!(detect_external_service(&strict, &snap_open, &BTreeSet::new()).is_some());
    strict.detect.as_mut().unwrap().match_cwd = true;
    assert!(detect_external_service(&strict, &snap_open, &BTreeSet::new()).is_none());
    strict.detect = None;
    assert!(detect_external_service(&strict, &snap_open, &BTreeSet::new()).is_none());
}

#[test]
fn onboard_prompt_and_skill_include_fresh_clone_playbook_and_guardrails() {
    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join(".env.example"), "APP_SECRET=dev\n").unwrap();
    let cfg_path = dir.path().join("runtree.yaml");
    let yaml = r#"
version: 1
project: onboardapp
services:
  db:
    environments:
      local:
        envFiles: [.env]
        command: "echo db"
        scope: repository
  web:
    environments:
      local:
        envFiles: [.env]
        command: "echo web"
        dependsOn: [db]
        route: true
worktree:
  copy: [".env"]
presets:
  local:
    db: local
    web: local
defaultPreset: local
"#;
    fs::write(&cfg_path, yaml).unwrap();
    let cfg: runtree_protocol::RuntreeConfig = serde_yaml_ng::from_str(yaml).unwrap();
    let wt = WorktreeInfo {
        path: dir.path().to_string_lossy().to_string(),
        head: "abc".into(),
        branch: Some("main".into()),
        slug: "main".into(),
        is_main: true,
        is_detached: false,
        is_locked: false,
        is_prunable: false,
        origin: AgentOrigin::Main,
    };

    let home = TempDir::new().unwrap();
    let onboard = paths::with_test_home(home.path(), || {
        prompt::build_onboard_prompt(dir.path(), dir.path(), &wt, &cfg, &cfg_path)
    });
    assert!(onboard.contains("Leave all runtree configuration files intact."));
    assert!(onboard.contains(".env.example"));
    assert!(onboard.contains("runtree inspect config --paths"));
    assert!(onboard.contains("runtree wt setup"));
    assert!(onboard.contains("runtree doctor --services --json"));

    let skill_md = skill::render_agent_skill(&cfg);
    assert!(skill_md.contains("runtree prompt onboard"));
    assert!(onboard.contains("--from-example"));
    assert!(!skill_md.contains("--from-example"));

    let agents_snippet = skill::build_agents_md_snippet(&cfg);
    assert!(agents_snippet.contains("runtree prompt onboard"));
    assert!(agents_snippet.contains("runtree prompt operate"));
    assert!(!agents_snippet.contains("--from-example"));
}

#[test]
fn service_preflight_honors_external_reuse_when_binary_missing() {
    let dir = TempDir::new().unwrap();
    let env = std::collections::BTreeMap::new();
    let missing = command::check_service_binary_preflight_with_external(
        "postgres",
        "definitely-missing-docker-bin-xyz run postgres:18",
        dir.path(),
        &env,
        Some("/usr/bin:/bin"),
        None,
    );
    assert!(!missing.ok);
    assert_eq!(missing.status, "missing");

    let reused = command::check_service_binary_preflight_with_external(
        "postgres",
        "definitely-missing-docker-bin-xyz run postgres:18",
        dir.path(),
        &env,
        Some("/usr/bin:/bin"),
        Some("external postgres on :5432"),
    );
    assert!(reused.ok);
    assert_eq!(reused.status, "reused_external");
    assert!(reused.reuse.as_deref().unwrap_or("").contains("5432"));
}

#[test]
fn config_driven_skill_preserves_custom_sections() {
    use runtree_protocol::RuntreeConfig;

    let dir = TempDir::new().unwrap();
    // Config-driven skill omits Docker/proxy boilerplate on a direct-mode non-Docker config
    let direct_yaml = r#"
version: 1
project: condens
notes:
  - "Authenticate with AWS SSO before starting."
routing:
  mode: direct
  https: true
  host: local.condens.io
prerequisites:
  cert:
    file: "local_certificates/local.condens.io.pem"
    hint: "Install trusted local cert"
services:
  webapp:
    environments:
      staging:
        dir: webapp
        command: "npm run dev"
        route:
          path: /app
presets:
  staging:
    webapp: staging
defaultPreset: staging
"#;
    let cfg: RuntreeConfig = serde_yaml_ng::from_str(direct_yaml).unwrap();
    let skill_md = skill::render_agent_skill(&cfg);
    assert!(skill_md.contains("direct HTTP/HTTPS on `local.condens.io`"));
    assert!(skill_md.contains("Authenticate with AWS SSO before starting."));
    assert!(skill_md.contains("runtree url"));
    assert!(
        !skill_md.contains("Docker Desktop"),
        "should omit Docker boilerplate"
    );
    assert!(
        !skill_md.contains("*.localhost"),
        "should omit proxy *.localhost boilerplate"
    );

    // Writing SKILL.md preserves custom user content outside generated markers & detects fingerprint drift
    let first = skill::write_agent_docs(dir.path(), &cfg).unwrap();
    assert!(first.updated_skill);
    let skill_path = dir.path().join(".agents/skills/runtree/SKILL.md");
    let existing = fs::read_to_string(&skill_path).unwrap();
    let customized = format!("{existing}\n## Team Custom Section\nKeep this custom note!\n");
    fs::write(&skill_path, &customized).unwrap();

    assert!(skill::check_skill_sync(dir.path(), &cfg).in_sync);

    let mut updated_cfg = cfg.clone();
    updated_cfg.notes.push("Use Node.js 24.".into());
    assert!(
        !skill::check_skill_sync(dir.path(), &updated_cfg).in_sync,
        "fingerprint change must trigger sync warning"
    );
    let second = skill::write_agent_docs(dir.path(), &updated_cfg).unwrap();
    assert!(second.updated_skill);
    let after = fs::read_to_string(&skill_path).unwrap();
    assert!(after.contains("Use Node.js 24."));
    assert!(
        after.contains("Keep this custom note!"),
        "updating generated SKILL.md must preserve user text outside markers"
    );

    let operate = prompt::build_operate_prompt(&updated_cfg, &dir.path().join("runtree.yaml"));
    assert!(operate.contains("Authenticate with AWS SSO before starting."));
    assert!(operate.contains("runtree status --active --compact --json"));
    assert!(operate.contains("runtree url <service>"));
}

#[test]
fn clone_only_guidance_and_hook_changes_are_reflected_in_generated_docs() {
    let dir = TempDir::new().unwrap();
    let cfg_path = dir.path().join("runtree.yaml");
    let mut cfg: runtree_protocol::RuntreeConfig = serde_yaml_ng::from_str(
        r#"
version: 1
project: warm
services:
  app:
    environments:
      local:
        command: "echo app"
presets:
  local:
    app: local
defaultPreset: local
worktree:
  autoHydrate: false
  clone: [web/node_modules]
"#,
    )
    .unwrap();
    let wt = WorktreeInfo {
        path: dir.path().to_string_lossy().to_string(),
        head: "abc".into(),
        branch: Some("linked".into()),
        slug: "linked".into(),
        is_main: false,
        is_detached: false,
        is_locked: false,
        is_prunable: false,
        origin: AgentOrigin::Git,
    };
    let home = TempDir::new().unwrap();
    let onboard = paths::with_test_home(home.path(), || {
        prompt::build_onboard_prompt(dir.path(), dir.path(), &wt, &cfg, &cfg_path)
    });
    assert!(onboard.contains("runtree wt setup -p local --dry-run"));
    let operate = prompt::build_operate_prompt(&cfg, &cfg_path);
    assert!(operate.contains("`worktree.autoHydrate` is disabled"));
    for guide in [onboard, operate, skill::render_agent_skill(&cfg)] {
        assert!(guide.contains("web/node_modules"));
        assert!(guide.contains("cloneSkippedUnsupported"));
        assert!(guide.contains("only a seed"));
    }
    assert!(skill::build_agents_md_snippet(&cfg).contains("worktree.clone"));
    skill::write_agent_docs(dir.path(), &cfg).unwrap();
    cfg.worktree.clone.clear();
    assert!(!skill::check_skill_sync(dir.path(), &cfg).in_sync);
    assert!(!skill::render_agent_skill(&cfg).contains("worktree.clone"));
}

#[test]
fn health_resolution_inheritance_override_and_detector_mapping_work() {
    use runtree_protocol::{PaneInfo, PaneKind, RuntreeConfig, ServiceScope};
    use std::collections::BTreeMap;

    let yaml = r#"
version: 1
project: healthdemo
services:
  api:
    environments:
      local:
        command: npm start
        route: true
        ready:
          http: "{{ internalUrl }}/health"
          bodyContains: ok
          timeout: 15s
        health: true
      staging:
        health: false
        command: npm start
        route: true
        ready:
          http: "{{ internalUrl }}/health"
          bodyContains: ok
          timeout: 15s
  worker:
    environments:
      local:
        command: node worker.js
        health:
          command: "echo ok"
          interval: 5s
          timeout: 1s
          failures: 2
          action: restart
presets:
  local:
    api: local
    worker: local
  staging:
    api: staging
defaultPreset: local
"#;
    let cfg: RuntreeConfig = serde_yaml_ng::from_str(yaml).unwrap();
    cfg.validate().unwrap();
    let wt = WorktreeInfo {
        path: "/tmp/healthdemo".into(),
        head: "abc".into(),
        branch: Some("main".into()),
        slug: "main".into(),
        is_main: true,
        is_detached: false,
        is_locked: false,
        is_prunable: false,
        origin: AgentOrigin::Main,
    };

    let mut ports = BTreeMap::new();
    ports.insert("api".into(), 4500u16);
    let resolved_local = resolver::resolve_deployment(
        &cfg,
        &wt,
        "local",
        "/tmp/healthdemo",
        &resolver::ResolveOptions {
            allocated_ports: ports,
            ..Default::default()
        },
    )
    .unwrap();
    let api = resolved_local
        .services
        .iter()
        .find(|s| s.id == "api")
        .unwrap();
    let api_h = api.health.as_ref().expect("api inherits ready into health");
    assert_eq!(api_h.http.as_deref(), Some("http://127.0.0.1:4500/health"));
    assert_eq!(api_h.body_contains, vec!["ok".to_string()]);
    assert_eq!(api_h.interval_ms, 30_000);
    assert_eq!(api_h.failures, 3);
    assert_eq!(api_h.action, runtree_protocol::HealthAction::Warn);
    assert_eq!(api_h.startup_grace_ms, 15_000);

    let worker = resolved_local
        .services
        .iter()
        .find(|s| s.id == "worker")
        .unwrap();
    let worker_h = worker.health.as_ref().unwrap();
    assert_eq!(worker_h.command.as_deref(), Some("echo ok"));
    assert_eq!(worker_h.interval_ms, 5_000);
    assert_eq!(worker_h.timeout_ms, 1_000);
    assert_eq!(worker_h.failures, 2);
    assert_eq!(worker_h.action, runtree_protocol::HealthAction::Restart);

    // Staging override `health: false` disables inherited health
    let resolved_stg = resolver::resolve_deployment(
        &cfg,
        &wt,
        "staging",
        "/tmp/healthdemo",
        &resolver::ResolveOptions::default(),
    )
    .unwrap();
    assert!(resolved_stg.services[0].health.is_none());

    // Detector maps Degraded -> Running + health=Degraded, and Unhealthy -> ServiceState::Unhealthy (still active)
    let mut pane = PaneInfo {
        pane_id: "p-api".into(),
        deployment_id: resolved_local.deployment_id.clone(),
        repo_root: "/tmp/healthdemo".into(),
        worktree_slug: "main".into(),
        worktree_path: "/tmp/healthdemo".into(),
        env_name: resolved_local.env_name.clone(),
        service_id: "api".into(),
        scope: ServiceScope::Run,
        name: "runner".into(),
        kind: PaneKind::Runner,
        transport: runtree_protocol::PaneTransport::Pty,
        cwd: "/tmp/healthdemo".into(),
        command: "npm start".into(),
        pid: Some(std::process::id()),
        running: true,
        exit_code: None,
        cols: 80,
        rows: 24,
        size_pct: Some(100),
        route_port: Some(4500),
        allocated_ports: BTreeMap::new(),
        health: Some(runtree_protocol::ServiceHealthState::Degraded),
        consecutive_failures: 1,
        last_healthy_at: Some("2026-12-14T20:00:00Z".into()),
        last_health_error: Some("HTTP 503".into()),
        restart_count: 0,
        telemetry: None,
    };
    let mut panes_by_svc = BTreeMap::new();
    panes_by_svc.insert((pane.deployment_key(), "api".into()), vec![pane.clone()]);
    let snap_deg = detector::evaluate_deployment_status(
        &resolved_local,
        &panes_by_svc,
        &BTreeMap::new(),
        &process_probe::SystemProcessSnapshot::default(),
        &std::collections::BTreeSet::new(),
        &BTreeMap::new(),
    );
    assert!(snap_deg.active);
    assert_eq!(
        snap_deg.services[0].state,
        runtree_protocol::ServiceState::Running
    );
    assert_eq!(
        snap_deg.services[0].health,
        Some(runtree_protocol::ServiceHealthState::Degraded)
    );
    assert_eq!(snap_deg.services[0].consecutive_failures, 1);

    pane.health = Some(runtree_protocol::ServiceHealthState::Unhealthy);
    pane.consecutive_failures = 3;
    pane.restart_count = 1;
    panes_by_svc.insert((pane.deployment_key(), "api".into()), vec![pane]);
    let snap_unhealthy = detector::evaluate_deployment_status(
        &resolved_local,
        &panes_by_svc,
        &BTreeMap::new(),
        &process_probe::SystemProcessSnapshot::default(),
        &std::collections::BTreeSet::new(),
        &BTreeMap::new(),
    );
    assert!(
        snap_unhealthy.active,
        "unhealthy running deployment stays active"
    );
    assert_eq!(
        snap_unhealthy.services[0].state,
        runtree_protocol::ServiceState::Unhealthy
    );
    assert_eq!(snap_unhealthy.services[0].restart_count, 1);
}

#[test]
fn resolve_exec_target_supports_service_deployment_cwd_and_overrides() {
    use runtree_protocol::RuntreeConfig;
    use std::collections::BTreeMap;

    let yaml = r#"
version: 1
project: execdemo
services:
  api:
    environments:
      local:
        dir: apps/api
        command: python3 -m http.server
        route: true
        envExclude: [EXCLUDED_SECRET, HOST_DROP_*]
        env:
          ENV_VAR: "local_val"
          ROOT_SHARED: "root_val"
          SERVICE_ONLY: "api_val"
          OVERRIDE_ME: "from_svc"
        envJsonPatch:
          REGIONS:
            eu: "{{ origin }}"
      staging:
        confirm: true
        dir: apps/api
        command: python3 -m http.server
        route: true
        envExclude: [EXCLUDED_SECRET, HOST_DROP_*]
        env:
          ENV_VAR: "local_val"
          ROOT_SHARED: "root_val"
          SERVICE_ONLY: "api_val"
          OVERRIDE_ME: "from_svc"
        envJsonPatch:
          REGIONS:
            eu: "{{ origin }}"
  web:
    environments:
      local:
        dir: apps/web
        command: npm run dev
        env:
          ROOT_SHARED: "root_val"
          EXCLUDED_SECRET: "should_not_reach_api"
          ENV_VAR: "local_val"
presets:
  local:
    api: local
    web: local
  staging:
    api: staging
defaultPreset: local
"#;
    let cfg: RuntreeConfig = serde_yaml_ng::from_str(yaml).unwrap();
    cfg.validate().unwrap();
    let wt = WorktreeInfo {
        path: "/tmp/execdemo".into(),
        head: "abc".into(),
        branch: Some("main".into()),
        slug: "main".into(),
        is_main: true,
        is_detached: false,
        is_locked: false,
        is_prunable: false,
        origin: AgentOrigin::Main,
    };

    let mut live_ports = BTreeMap::new();
    live_ports.insert("api".into(), 4321u16);
    let mut cmd_vals = BTreeMap::new();
    cmd_vals.insert(
        resolver::env_cmd_scope_service("api"),
        BTreeMap::from([(
            "REGIONS".to_string(),
            r#"{"eu":"https://old","us":"https://us"}"#.to_string(),
        )]),
    );
    let resolved = resolver::resolve_deployment(
        &cfg,
        &wt,
        "local",
        "/tmp/execdemo",
        &resolver::ResolveOptions {
            allocated_ports: live_ports,
            env_command_values: cmd_vals,
            ..Default::default()
        },
    )
    .unwrap();

    // 1. Service-targeted exec inherits service CWD, live ports, envJsonPatch, envExclude, and --set overrides
    let mut overrides = BTreeMap::new();
    overrides.insert("OVERRIDE_ME".into(), "from_cli_set".into());
    let exec_api = resolver::resolve_exec_target(
        &cfg,
        &resolved,
        Some("api"),
        None,
        None,
        vec!["pytest".into(), "-q".into()],
        &overrides,
    )
    .unwrap();
    assert_eq!(exec_api.service_id.as_deref(), Some("api"));
    assert_eq!(exec_api.cwd, "/tmp/execdemo/apps/api");
    assert_eq!(exec_api.env.get("SERVICE_ONLY").unwrap(), "api_val");
    assert_eq!(exec_api.env.get("OVERRIDE_ME").unwrap(), "from_cli_set");
    assert_eq!(exec_api.env.get("RUNTREE_PORT_API").unwrap(), "4321");
    assert!(!exec_api.env.contains_key("EXCLUDED_SECRET"));
    assert_eq!(exec_api.env_exclude, vec!["EXCLUDED_SECRET", "HOST_DROP_*"]);
    let reg: serde_json::Value =
        serde_json::from_str(exec_api.env.get("REGIONS").unwrap()).unwrap();
    assert_eq!(reg["us"], "https://us");
    assert_eq!(
        reg["eu"],
        format!("http://{}.execdemo.localhost:1356", resolved.deployment_id)
    );
    assert!(!exec_api.confirm);

    // 2. Deployment-level exec (no -s) runs at worktree root with deployment env & RUNTREE_*
    let exec_root = resolver::resolve_exec_target(
        &cfg,
        &resolved,
        None,
        None,
        Some("sh".into()),
        vec!["echo $ENV_VAR".into()],
        &BTreeMap::new(),
    )
    .unwrap();
    assert!(exec_root.service_id.is_none());
    assert_eq!(exec_root.cwd, "/tmp/execdemo");
    assert_eq!(exec_root.shell.as_deref(), Some("sh"));
    assert!(!exec_root.env.contains_key("ROOT_SHARED"));
    assert!(!exec_root.env.contains_key("ENV_VAR"));
    assert_eq!(exec_root.env.get("RUNTREE_PORT_API").unwrap(), "4321");
    assert!(!exec_root.env.contains_key("SERVICE_ONLY"));

    // 3. Relative and absolute --cwd overrides
    let exec_rel_cwd = resolver::resolve_exec_target(
        &cfg,
        &resolved,
        Some("api"),
        Some("scripts"),
        None,
        vec!["ls".into()],
        &BTreeMap::new(),
    )
    .unwrap();
    assert_eq!(exec_rel_cwd.cwd, "/tmp/execdemo/scripts");

    let exec_abs_cwd = resolver::resolve_exec_target(
        &cfg,
        &resolved,
        None,
        Some("/var/tmp"),
        None,
        vec!["pwd".into()],
        &BTreeMap::new(),
    )
    .unwrap();
    assert_eq!(exec_abs_cwd.cwd, "/var/tmp");

    // 4. Protected staging env propagates confirm = true
    let resolved_stg = resolver::resolve_deployment(
        &cfg,
        &wt,
        "staging",
        "/tmp/execdemo",
        &resolver::ResolveOptions::default(),
    )
    .unwrap();
    let exec_stg = resolver::resolve_exec_target(
        &cfg,
        &resolved_stg,
        Some("api"),
        None,
        None,
        vec!["echo".into(), "hi".into()],
        &BTreeMap::new(),
    )
    .unwrap();
    assert!(exec_stg.confirm);

    // 5. Validation errors: unknown service & empty command
    let err_svc = resolver::resolve_exec_target(
        &cfg,
        &resolved,
        Some("missing"),
        None,
        None,
        vec!["echo".into()],
        &BTreeMap::new(),
    )
    .unwrap_err();
    assert_eq!(err_svc.code, "SERVICE_NOT_FOUND");
    assert!(err_svc.hint.unwrap_or_default().contains("api"));

    let err_cmd =
        resolver::resolve_exec_target(&cfg, &resolved, None, None, None, vec![], &BTreeMap::new())
            .unwrap_err();
    assert_eq!(err_cmd.code, "INVALID_ARGS");
}

#[test]
fn task_env_passthrough_and_schema_validation_hints_work() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    fs::create_dir_all(repo.join("sub")).unwrap();
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: task-passthrough-demo
tasks:
  prep:
    scope: worktree
    envPassthrough: [RUNTREE_TEST_TASK_PASS, RUNTREE_TEST_TASK_TOKEN]
    secrets: [RUNTREE_TEST_TASK_TOKEN]
    env:
      EXPLICIT_OVERRIDE: from-config
    command: echo ok
services:
  app:
    environments:
      local:
        command: ./app
        prepare: [prep]
"#,
    )
    .unwrap();
    let home = TempDir::new().unwrap();
    let loaded =
        paths::with_test_home(home.path(), || config::load_config(&repo, &repo, None)).unwrap();
    let wt = WorktreeInfo {
        path: repo.to_string_lossy().into_owned(),
        head: "abc".into(),
        branch: Some("main".into()),
        slug: "main".into(),
        is_main: true,
        is_detached: false,
        is_locked: false,
        is_prunable: false,
        origin: AgentOrigin::Main,
    };
    // SAFETY: unique test env var names scoped to this unit test.
    unsafe {
        std::env::set_var("RUNTREE_TEST_TASK_PASS", "passed-ns-42");
        std::env::set_var("RUNTREE_TEST_TASK_TOKEN", "super-secret-task-token-999");
    }
    let resolved =
        resolver::resolve_preparation(&loaded.config, &wt.path, &wt, "app=local", "prep").unwrap();
    // SAFETY: cleans up the unique env vars set earlier in this unit test.
    unsafe {
        std::env::remove_var("RUNTREE_TEST_TASK_PASS");
        std::env::remove_var("RUNTREE_TEST_TASK_TOKEN");
    }
    assert_eq!(
        resolved
            .env
            .get("RUNTREE_TEST_TASK_PASS")
            .map(String::as_str),
        Some("passed-ns-42")
    );
    assert_eq!(
        resolved
            .env
            .get("RUNTREE_TEST_TASK_TOKEN")
            .map(String::as_str),
        Some("super-secret-task-token-999")
    );
    assert!(
        !resolved
            .sensitive
            .redact("leak=super-secret-task-token-999")
            .contains("super-secret-task-token-999")
    );
    assert!(
        resolved
            .tainted_env_keys
            .contains("RUNTREE_TEST_TASK_TOKEN")
    );
    assert!(!resolved.tainted_env_keys.contains("RUNTREE_TEST_TASK_PASS"));

    // Invalid envPassthrough key fails validation.
    let bad_key: runtree_protocol::RuntreeConfig = serde_yaml_ng::from_str(
        r#"
version: 1
project: bad-key
tasks:
  prep:
    envPassthrough: ["BAD-KEY"]
    command: echo hi
services:
  app:
    environments:
      local: { command: ./app }
"#,
    )
    .unwrap();
    let err = bad_key.validate().unwrap_err();
    assert_eq!(err.code, "CONFIG_INVALID");
    assert!(err.message.contains("envPassthrough"), "{err:?}");

    // Port 0 emits `"auto"` hint.
    let port_zero: runtree_protocol::RuntreeConfig = serde_yaml_ng::from_str(
        r#"
version: 1
project: port-zero
services:
  app:
    environments:
      local:
        command: ./app
        ports: { http: 0 }
"#,
    )
    .unwrap();
    let err = port_zero.validate().unwrap_err();
    assert_eq!(err.code, "CONFIG_INVALID");
    assert!(err.hint.as_deref().unwrap_or_default().contains("\"auto\""));

    // Inline shell command string in `beforeStart` emits named-task hint.
    let inline_hook: runtree_protocol::RuntreeConfig = serde_yaml_ng::from_str(
        r#"
version: 1
project: inline-hook
services:
  app:
    environments:
      local:
        command: ./app
        beforeStart: ["./migrate --all"]
"#,
    )
    .unwrap();
    let err = inline_hook.validate().unwrap_err();
    assert_eq!(err.code, "CONFIG_INVALID");
    assert!(
        err.hint
            .as_deref()
            .unwrap_or_default()
            .contains("named task")
    );

    // `envFiles` with `..` emits checkout-root fallback hint on PATH_ESCAPE.
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: env-escape
services:
  app:
    environments:
      local:
        dir: sub
        envFiles: ["../../outside.env"]
        command: ./app
"#,
    )
    .unwrap();
    let loaded_escape =
        paths::with_test_home(home.path(), || config::load_config(&repo, &repo, None)).unwrap();
    let err = resolver::resolve_deployment(
        &loaded_escape.config,
        &wt,
        "app=local",
        &wt.path,
        &resolver::ResolveOptions::default(),
    )
    .unwrap_err();
    assert_eq!(err.code, "PATH_ESCAPE");
    assert!(
        err.hint
            .as_deref()
            .unwrap_or_default()
            .contains("resolved relative to `dir` first"),
        "{err:?}"
    );
}

#[test]
fn resolves_on_demand_service_logs_and_honors_interpolate_flag() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    let marker = root.join("must-not-run.marker");

    let yaml = format!(
        r#"
version: 1
project: remote-logs-core
contexts:
  tier:
    staging:
      values:
        region: eu-west
services:
  peer:
    environments:
      cfg:
        exports:
          targetId: svc-alpha
  api:
    environments:
      templated:
        url: "https://api.example.test"
        bind: {{ tier: staging }}
        logs:
          command: "touch {marker} && ./fetch-logs --region {{{{ contexts.tier.values.region }}}} --target {{{{ services.peer.exports.targetId }}}}"
          stream: "./tail-logs --target {{{{ services.peer.exports.targetId }}}}"
          dir: scripts
          timeout: 45s
          hint: "Check remote access."
      literal:
        url: "https://api.example.test"
        bind: {{ tier: null }}
        logs:
          command: './fetch-logs ${{RUNTREE_LOGS_REQUEST_ID:+--req=$RUNTREE_LOGS_REQUEST_ID}}'
          interpolate: false
"#,
        marker = marker.display()
    );
    let cfg: runtree_protocol::RuntreeConfig = serde_yaml_ng::from_str(&yaml).unwrap();
    cfg.validate().unwrap();

    // 1. `composition::compose`: `interpolate: true` registers peer/context requirements.
    let catalog = composition::catalog(&cfg);
    let explain_tpl = catalog
        .compose(&composition::Request::explicit(["api=templated", "peer=cfg"]).unwrap())
        .unwrap();
    assert!(explain_tpl.services["api"].reads_from.contains("peer"));
    assert!(explain_tpl.contexts.contains_key("tier"));

    // `interpolate: false` leaves literal shell `${...}` syntax untouched with zero requirements.
    let explain_lit = catalog
        .compose(&composition::Request::explicit(["api=literal"]).unwrap())
        .unwrap();
    assert!(explain_lit.services["api"].reads_from.is_empty());

    // 2. `resolve_deployment` expands templates and builds `RunRecord.on_demand_logs` WITHOUT executing `logs.command`.
    let wt = runtree_protocol::WorktreeInfo {
        path: root.to_string_lossy().to_string(),
        head: "0000000".into(),
        branch: Some("main".into()),
        slug: "main".into(),
        is_main: true,
        is_detached: false,
        is_locked: false,
        is_prunable: false,
        origin: runtree_protocol::AgentOrigin::Main,
    };
    let resolved_tpl = resolver::resolve_deployment(
        &cfg,
        &wt,
        "api=templated,peer=cfg",
        &root.to_string_lossy(),
        &resolver::ResolveOptions::default(),
    )
    .unwrap();
    assert!(
        !marker.exists(),
        "resolve_deployment must never execute logs.command"
    );
    let api_tpl = resolved_tpl
        .services
        .iter()
        .find(|s| s.id == "api")
        .unwrap();
    let logs_tpl = api_tpl.logs.as_ref().expect("resolved logs");
    assert!(
        logs_tpl
            .command
            .as_deref()
            .unwrap()
            .contains("--region eu-west --target svc-alpha"),
        "{:?}",
        logs_tpl.command
    );
    assert_eq!(
        logs_tpl.stream.as_deref(),
        Some("./tail-logs --target svc-alpha")
    );
    assert_eq!(logs_tpl.cwd, root.join("scripts").to_string_lossy());
    assert_eq!(logs_tpl.timeout_ms, 45_000);
    assert_eq!(logs_tpl.hint.as_deref(), Some("Check remote access."));

    let record = resolved_tpl.run_record();
    assert_eq!(
        record.on_demand_logs.get("api"),
        Some(&runtree_protocol::OnDemandLogsCapability {
            pull: true,
            stream: true,
        })
    );

    let resolved_lit = resolver::resolve_deployment(
        &cfg,
        &wt,
        "api=literal",
        &root.to_string_lossy(),
        &resolver::ResolveOptions::default(),
    )
    .unwrap();
    let api_lit = resolved_lit
        .services
        .iter()
        .find(|s| s.id == "api")
        .unwrap();
    assert_eq!(
        api_lit.logs.as_ref().unwrap().command.as_deref(),
        Some("./fetch-logs ${RUNTREE_LOGS_REQUEST_ID:+--req=$RUNTREE_LOGS_REQUEST_ID}")
    );

    // 3. Operating guide annotates remote environments with on-demand logs and scopes conditional debug advice.
    let guide = skill::render_operating_instructions(&cfg);
    assert!(guide.contains("## Observe and debug"), "{guide}");
    assert!(guide.contains("on-demand logs"), "{guide}");
    assert!(guide.contains("onDemandLogs"), "{guide}");
    assert!(
        guide.contains("Rolled-back starts retain redacted crash logs"),
        "{guide}"
    );
    assert!(
        !guide.contains("runtree traffic"),
        "non-proxy config should omit proxy traffic line: {guide}"
    );
    let snippet = skill::build_agents_md_snippet(&cfg);
    assert!(
        snippet.contains("runtree logs --summary --id ID --text"),
        "{snippet}"
    );
    assert!(
        snippet.contains("runtree prompt debug --id ID"),
        "{snippet}"
    );

    let proxy_cfg: runtree_protocol::RuntreeConfig = serde_yaml_ng::from_str(
        r#"
version: 1
project: proxy-only
routing:
  enabled: true
services:
  web:
    environments:
      local:
        command: ./serve-web
        route: true
"#,
    )
    .unwrap();
    let proxy_guide = skill::render_operating_instructions(&proxy_cfg);
    assert!(
        proxy_guide.contains("## Observe and debug"),
        "{proxy_guide}"
    );
    assert!(
        proxy_guide.contains("runtree traffic --id ID --errors --text"),
        "{proxy_guide}"
    );
    assert!(
        proxy_guide.contains("runtree status --routes"),
        "{proxy_guide}"
    );
    assert!(
        proxy_guide.contains("runtree daemon default-route"),
        "{proxy_guide}"
    );
    assert!(
        proxy_guide.contains("runtree inspect config --paths"),
        "{proxy_guide}"
    );
    assert!(proxy_guide.contains("--include-lifecycle"), "{proxy_guide}");
    assert!(proxy_guide.contains("--since-restart"), "{proxy_guide}");
    assert!(
        !proxy_guide.contains("onDemandLogs"),
        "config without url logs: should omit onDemandLogs line: {proxy_guide}"
    );

    let v02_cfg: runtree_protocol::RuntreeConfig = serde_yaml_ng::from_str(
        r#"
version: 1
project: v02-observability
tasks:
  build-schema:
    command: ./build-schema
    watch:
      paths: [schema.json]
      notifyOnly: true
services:
  api:
    environments:
      local:
        command: ./serve-api
        prepare: [build-schema]
        limits:
          maxMemory: 64Mi
          action: restart
"#,
    )
    .unwrap();
    let v02_guide = skill::render_operating_instructions(&v02_cfg);
    assert!(v02_guide.contains("limits.maxMemory"), "{v02_guide}");
    assert!(v02_guide.contains("memory-limit-exceeded"), "{v02_guide}");
    assert!(v02_guide.contains("staleTasks"), "{v02_guide}");
    assert!(
        v02_guide.contains("runtree restart SERVICE --id ID --compact --json"),
        "{v02_guide}"
    );
    assert!(
        v02_guide.contains("runtree verify --id ID --compact --json"),
        "{v02_guide}"
    );
    assert!(
        v02_guide.contains("runtree prompt debug --id ID --compact"),
        "{v02_guide}"
    );
}
