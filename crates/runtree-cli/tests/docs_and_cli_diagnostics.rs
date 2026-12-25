use serde_json::Value;
use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use tempfile::TempDir;

fn runtree_bin() -> &'static str {
    env!("CARGO_BIN_EXE_runtree")
}

fn run_runtree(cwd: &Path, state_dir: &Path, args: &[&str]) -> Output {
    Command::new(runtree_bin())
        .arg("--state-dir")
        .arg(state_dir)
        .args(args)
        .current_dir(cwd)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .env("RUNTREE_HOME", state_dir)
        .env("HOME", state_dir)
        .output()
        .expect("failed to run runtree binary")
}

fn run_git(cwd: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .env("GIT_AUTHOR_NAME", "Test User")
        .env("GIT_AUTHOR_EMAIL", "test@example.test")
        .env("GIT_COMMITTER_NAME", "Test User")
        .env("GIT_COMMITTER_EMAIL", "test@example.test")
        .output()
        .expect("failed to execute git");
    assert!(
        out.status.success(),
        "git {:?} failed: {}\n{}",
        args,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn url_json_derives_origin_from_absolute_links_and_falls_back_for_relative() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state = tmp.path().join("state");
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&state).unwrap();

    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: urldemo
routing:
  mode: direct
  host: 127.0.0.1
services:
  api:
    environments:
      local:
        command: ./serve-api --port {{ port }}
        route:
          appPort: 4321
        links:
          console: "http://localhost:10000/"
          docs: "https://docs.example.test:443/guide?tab=1#top"
          db: "postgresql://user:secret@127.0.0.1:5432/app"
          health: "/health"
"#,
    )
    .unwrap();

    let out = run_runtree(&repo, &state, &["url", "--select", "api=local", "--json"]);
    assert!(
        out.status.success(),
        "url --json failed: {}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["ok"], true);
    assert_eq!(v["urls"]["api"], "http://127.0.0.1:4321");
    assert_eq!(v["origins"]["api"], "http://127.0.0.1:4321");
    assert_eq!(v["origins"]["console"], "http://localhost:10000");
    assert_eq!(v["origins"]["docs"], "https://docs.example.test");
    assert_eq!(v["origins"]["db"], "postgresql://127.0.0.1:5432");
    assert_eq!(v["origins"]["health"], "http://127.0.0.1:4321");

    // Targeted `runtree url console --json` should also report the link's own origin.
    let single = run_runtree(
        &repo,
        &state,
        &["url", "console", "--select", "api=local", "--json"],
    );
    assert!(
        single.status.success(),
        "url console --json failed: {}\n{}",
        String::from_utf8_lossy(&single.stdout),
        String::from_utf8_lossy(&single.stderr)
    );
    let sv: Value = serde_json::from_slice(&single.stdout).unwrap();
    assert_eq!(sv["url"], "http://localhost:10000/");
    assert_eq!(sv["origin"], "http://localhost:10000");
}

#[test]
fn doctor_reports_matched_in_main_and_warns_for_linked_worktree_fallback() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let linked = tmp.path().join("linked");
    let state = tmp.path().join("state");
    let abs_file = tmp.path().join("global-tool.cfg");
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&state).unwrap();
    fs::write(&abs_file, "ok=1\n").unwrap();

    run_git(&repo, &["init", "-b", "main"]);
    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"
version: 1
project: prereqdemo
routing:
  mode: direct
  host: 127.0.0.1
prerequisites:
  main_only:
    file: .local-secret
  wt_local:
    file: .wt-present
  abs_check:
    file: "{}"
  missing_opt:
    file: .nowhere
    required: false
services:
  app:
    environments:
      local:
        command: /bin/sh -c "sleep 1"
        route: true
"#,
            abs_file.display()
        ),
    )
    .unwrap();
    run_git(&repo, &["add", "runtree.yaml"]);
    run_git(&repo, &["commit", "-m", "initial"]);

    run_git(
        &repo,
        &[
            "worktree",
            "add",
            "-b",
            "feat/linked",
            linked.to_str().unwrap(),
        ],
    );

    // `.local-secret` exists ONLY in main; `.wt-present` exists in the linked worktree.
    fs::write(repo.join(".local-secret"), "SECRET=1\n").unwrap();
    fs::write(linked.join(".wt-present"), "WT=1\n").unwrap();

    let out = run_runtree(
        &repo,
        &state,
        &[
            "doctor",
            "--services",
            "-w",
            linked.to_str().unwrap(),
            "--select",
            "app=local",
            "--json",
        ],
    );
    assert!(
        out.status.success(),
        "doctor --services --json failed: {}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["healthy"], true);
    let prereqs = v["checks"]["prerequisites"].as_array().unwrap();
    let find = |id: &str| prereqs.iter().find(|p| p["id"] == id).unwrap();

    let main_only = find("main_only");
    assert_eq!(main_only["ok"], true);
    assert_eq!(main_only["matchedIn"], "main");
    assert!(
        main_only["warning"]
            .as_str()
            .unwrap()
            .contains("only exists in the main checkout"),
        "expected main-fallback warning: {main_only}"
    );
    assert!(
        main_only["hint"]
            .as_str()
            .unwrap()
            .contains("command: test -f .local-secret"),
        "expected test -f hint: {main_only}"
    );

    let wt_local = find("wt_local");
    assert_eq!(wt_local["ok"], true);
    assert_eq!(wt_local["matchedIn"], "worktree");
    assert!(wt_local.get("warning").is_none());

    let abs_check = find("abs_check");
    assert_eq!(abs_check["ok"], true);
    assert_eq!(abs_check["matchedIn"], "absolute");
    assert!(abs_check.get("warning").is_none());

    let missing_opt = find("missing_opt");
    assert_eq!(missing_opt["ok"], false);
    assert!(missing_opt.get("matchedIn").is_none());

    // Compact JSON surfaces the main-checkout fallback warning AND avoids noisy COOKIE_SCOPE
    // warning for a single routed direct-mode service.
    let compact = run_runtree(
        &repo,
        &state,
        &[
            "doctor",
            "--services",
            "--compact",
            "-w",
            linked.to_str().unwrap(),
            "--select",
            "app=local",
            "--json",
        ],
    );
    assert!(compact.status.success());
    let cv: Value = serde_json::from_slice(&compact.stdout).unwrap();
    let warnings = cv["warnings"].as_array().unwrap();
    let main_warn = warnings
        .iter()
        .find(|w| w["code"] == "PREREQUISITE_MAIN_FALLBACK")
        .expect("expected PREREQUISITE_MAIN_FALLBACK warning in compact doctor");
    assert_eq!(main_warn["check"], "main_only");
    assert!(
        main_warn["hint"]
            .as_str()
            .unwrap()
            .contains("command: test -f .local-secret")
    );
    assert!(
        !warnings.iter().any(|w| w["code"] == "COOKIE_SCOPE"),
        "single routed direct-mode service should not emit compact COOKIE_SCOPE warning: {warnings:?}"
    );

    // Full JSON still carries the calm multi-worktree informational note under `checks.cookieScope`.
    let cookie_note = v["checks"]["cookieScope"].as_str().unwrap();
    assert!(
        cookie_note.starts_with("Note: direct mode serves one routed service"),
        "unexpected single-service cookie note: {cookie_note}"
    );

    // Human text mode surfaces the main-checkout fallback warning and hint.
    let text = run_runtree(
        &repo,
        &state,
        &[
            "doctor",
            "--services",
            "-w",
            linked.to_str().unwrap(),
            "--select",
            "app=local",
            "--text",
        ],
    );
    assert!(text.status.success());
    let text_out = String::from_utf8_lossy(&text.stdout);
    assert!(text_out.contains("only exists in the main checkout"));
    assert!(text_out.contains("command: test -f .local-secret"));
}

#[test]
fn doctor_compact_emits_cookie_scope_when_multiple_direct_services_selected() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state = tmp.path().join("state");
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&state).unwrap();

    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: multidirect
routing:
  mode: direct
  host: 127.0.0.1
services:
  web:
    environments:
      local:
        command: /bin/sh -c "sleep 1"
        route: true
  api:
    environments:
      local:
        command: /bin/sh -c "sleep 1"
        route: true
"#,
    )
    .unwrap();

    let compact = run_runtree(
        &repo,
        &state,
        &[
            "doctor",
            "--compact",
            "--select",
            "web=local",
            "--select",
            "api=local",
            "--json",
        ],
    );
    assert!(compact.status.success());
    let cv: Value = serde_json::from_slice(&compact.stdout).unwrap();
    let warnings = cv["warnings"].as_array().unwrap();
    assert!(
        warnings.iter().any(|w| w["code"] == "COOKIE_SCOPE"),
        "expected COOKIE_SCOPE warning when multiple direct services share host: {warnings:?}"
    );
}

#[test]
fn docs_and_schema_discovery_suggestions_and_top_level_schema_redirect() {
    let tmp = TempDir::new().unwrap();
    let state = tmp.path().join("state");
    fs::create_dir_all(&state).unwrap();

    // 1. `docs --schema ProjectConfig` and `PresetConfig` prioritize `RuntreeConfig`.
    for query in ["ProjectConfig", "PresetConfig"] {
        let out = run_runtree(tmp.path(), &state, &["docs", "--schema", query, "--json"]);
        assert_eq!(out.status.code(), Some(3), "expected NotFound for {query}");
        let v: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(v["error"]["code"], "DEF_NOT_FOUND");
        let hint = v["error"]["hint"].as_str().unwrap();
        assert!(
            hint.starts_with("Did you mean: RuntreeConfig"),
            "expected RuntreeConfig to be prioritized first for {query}, got: {hint}"
        );
    }

    // 2. `docs --section presets` -> `composition`, `docs --section prerequisites` -> `verify`.
    for (query, expected_section) in [("presets", "composition"), ("prerequisites", "verify")] {
        let out = run_runtree(tmp.path(), &state, &["docs", "--section", query, "--json"]);
        assert_eq!(out.status.code(), Some(3), "expected NotFound for {query}");
        let v: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(v["error"]["code"], "SECTION_NOT_FOUND");
        assert_eq!(v["error"]["details"]["suggestedSection"], expected_section);
        let hint = v["error"]["hint"].as_str().unwrap();
        assert!(
            hint.contains(&format!("runtree docs --section {expected_section}")),
            "expected hint to point to {expected_section}, got: {hint}"
        );
    }

    // 3. Top-level `--schema` redirects cleanly to `runtree docs --schema` in text and JSON modes.
    let top_text = Command::new(runtree_bin())
        .arg("--schema")
        .current_dir(tmp.path())
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .env_remove("RUNTREE_HOME")
        .env("HOME", &state)
        .output()
        .unwrap();
    assert_eq!(top_text.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&top_text.stderr);
    assert!(
        stderr.contains("runtree docs --schema"),
        "expected redirect hint in stderr, got: {stderr}"
    );

    let top_json = Command::new(runtree_bin())
        .args(["--schema", "--json"])
        .current_dir(tmp.path())
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .env_remove("RUNTREE_HOME")
        .env("HOME", &state)
        .output()
        .unwrap();
    assert_eq!(top_json.status.code(), Some(2));
    let jv: Value = serde_json::from_slice(&top_json.stdout).unwrap();
    assert_eq!(jv["ok"], false);
    assert_eq!(jv["error"]["code"], "INVALID_ARGS");
    assert!(
        jv["error"]["hint"]
            .as_str()
            .unwrap()
            .contains("runtree docs --schema")
    );
}

#[test]
fn prompt_setup_and_docs_sections_expose_new_guidance_via_cli() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state = tmp.path().join("state");
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&state).unwrap();

    let prompt_out = run_runtree(&repo, &state, &["prompt", "setup", "--json"]);
    assert!(
        prompt_out.status.success(),
        "prompt setup --json failed: {}\n{}",
        String::from_utf8_lossy(&prompt_out.stdout),
        String::from_utf8_lossy(&prompt_out.stderr)
    );
    let pv: Value = serde_json::from_slice(&prompt_out.stdout).unwrap();
    let prompt_text = pv["prompt"].as_str().unwrap();
    for needle in [
        "Do not stop at `--dry-run`",
        "127.0.0.1",
        "{{ worktree.slug }}",
        "{{ worktree.dbSlug }}",
        "{{ worktree.slot }}",
        "{{ run.id }}",
        "0.0.0.0",
        "host socket mounts",
        "scope: repository",
        "{{ services.<ui>.origin }}",
        "verify added presets live",
    ] {
        assert!(
            prompt_text.contains(needle),
            "CLI setup prompt missing `{needle}`"
        );
    }

    for (section, needles) in [
        (
            "authoring",
            &[
                "top-level `x-*` extension keys",
                "keyed YAML maps",
                "POSIX `/bin/sh`",
            ][..],
        ),
        (
            "tasks",
            &[
                "TaskConfig.timeout",
                "timeout: 10m",
                "scope: worktree",
                "envPassthrough: [VAR]",
            ][..],
        ),
        ("ready", &["max(interval, 5s)"][..]),
        (
            "verify",
            &[
                "do not block `runtree start`",
                "command: test -f <path>",
                "timeout: 30s",
                "{{ services.<ui>.origin }}",
            ][..],
        ),
        (
            "worktrees",
            &[
                "scope: repository",
                "{{ worktree.dbSlug }}",
                "worktree.preRemove",
                "Teardown on `stop` vs. `wt rm`",
                "trap cleanup INT TERM",
            ][..],
        ),
        ("concepts", &["sharedIdentityHazard"][..]),
        ("env", &["literal `${VAR}` value"][..]),
        (
            "routing",
            &["ports: [broker]", "services.queue.ports.broker"][..],
        ),
        (
            "commands",
            &[
                "fixedPortWorktreeHazard",
                "RUN_STARTING",
                "SERVICE_NOT_RUNNING",
                "DAEMON_UNREACHABLE",
            ][..],
        ),
    ] {
        let out = run_runtree(&repo, &state, &["docs", "--section", section]);
        assert!(out.status.success(), "docs --section {section} failed");
        let text = String::from_utf8_lossy(&out.stdout);
        for needle in needles {
            assert!(
                text.contains(needle),
                "docs --section {section} missing `{needle}`"
            );
        }
    }
}

#[test]
fn doctor_and_inspect_surface_shared_scope_worktree_and_fixed_port_hazards() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state = tmp.path().join("state");
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&state).unwrap();
    run_git(&repo, &["init", "-q"]);
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: hazard-audit
defaultPreset: dev
presets:
  dev:
    store: docker
    web: local
services:
  store:
    environments:
      docker:
        scope: repository
        command: "sh -c 'echo store-{{ worktree.dbSlug }}'"
        ports: [db]
  web:
    environments:
      local:
        command: "sh -c 'echo web'"
        route:
          mode: direct
          host: 127.0.0.1
          appPort: 4321
"#,
    )
    .unwrap();

    // 1. `runtree inspect --json` reports both sharedIdentityHazard and fixedPortWorktreeHazard.
    let inspect_out = run_runtree(&repo, &state, &["inspect", "--json"]);
    assert!(
        inspect_out.status.success(),
        "inspect failed: {}",
        String::from_utf8_lossy(&inspect_out.stderr)
    );
    let inspect_v: Value = serde_json::from_slice(&inspect_out.stdout).unwrap();
    let observations = inspect_v["observations"].as_array().unwrap();
    assert!(
        observations.iter().any(|o| {
            o["kind"] == "sharedIdentityHazard"
                && o["subject"] == "store=docker"
                && o["message"]
                    .as_str()
                    .unwrap_or_default()
                    .contains("worktree.* templates")
        }),
        "expected sharedIdentityHazard in inspect: {inspect_v}"
    );
    assert!(
        observations.iter().any(|o| {
            o["kind"] == "fixedPortWorktreeHazard"
                && o["subject"] == "web=local"
                && o["message"]
                    .as_str()
                    .unwrap_or_default()
                    .contains("route.appPort=4321")
        }),
        "expected fixedPortWorktreeHazard in inspect: {inspect_v}"
    );

    // 2. `runtree doctor --services --json` surfaces both advisories in `checks.configWarnings`
    //    while remaining healthy (non-blocking warnings).
    let doctor_out = run_runtree(&repo, &state, &["doctor", "--services", "--json"]);
    assert!(
        doctor_out.status.success(),
        "doctor failed: stdout={} stderr={}",
        String::from_utf8_lossy(&doctor_out.stdout),
        String::from_utf8_lossy(&doctor_out.stderr)
    );
    let doctor_v: Value = serde_json::from_slice(&doctor_out.stdout).unwrap();
    assert_eq!(doctor_v["healthy"], true);
    let warns = doctor_v["checks"]["configWarnings"].as_array().unwrap();
    assert!(
        warns.iter().any(|w| w
            .as_str()
            .unwrap_or_default()
            .contains("SERVICE_CONFIG_CHANGED")),
        "expected sharedIdentityHazard warning in doctor configWarnings: {doctor_v}"
    );
    assert!(
        warns
            .iter()
            .any(|w| w.as_str().unwrap_or_default().contains("PORT_IN_USE")),
        "expected fixedPortWorktreeHazard warning in doctor configWarnings: {doctor_v}"
    );

    // 3. `runtree doctor --services --compact --json` also emits both warnings as CONFIG issues.
    let compact_out = run_runtree(
        &repo,
        &state,
        &["doctor", "--services", "--compact", "--json"],
    );
    assert!(compact_out.status.success());
    let compact_v: Value = serde_json::from_slice(&compact_out.stdout).unwrap();
    let warnings = compact_v["warnings"].as_array().unwrap();
    assert!(
        warnings.iter().any(|w| w["code"] == "CONFIG"
            && w["message"]
                .as_str()
                .unwrap_or_default()
                .contains("SERVICE_CONFIG_CHANGED")),
        "expected compact CONFIG warning for sharedIdentityHazard: {compact_v}"
    );
    assert!(
        warnings.iter().any(|w| w["code"] == "CONFIG"
            && w["message"]
                .as_str()
                .unwrap_or_default()
                .contains("PORT_IN_USE")),
        "expected compact CONFIG warning for fixedPortWorktreeHazard: {compact_v}"
    );
}

#[test]
fn docs_schema_fields_only_resolves_machine_and_personal_defs() {
    let tmp = TempDir::new().unwrap();
    let state = tmp.path().join("state");
    fs::create_dir_all(&state).unwrap();

    // `OpenPreferencesConfig` lives in personal/machine schemas (not project schema).
    let open_out = run_runtree(
        tmp.path(),
        &state,
        &["docs", "--schema", "OpenPreferencesConfig", "--fields-only"],
    );
    assert_eq!(
        open_out.status.code(),
        Some(0),
        "OpenPreferencesConfig --fields-only failed: stdout={} stderr={}",
        String::from_utf8_lossy(&open_out.stdout),
        String::from_utf8_lossy(&open_out.stderr)
    );
    let open_stdout = String::from_utf8_lossy(&open_out.stdout);
    assert!(open_stdout.contains("trustedSchemes"), "{open_stdout}");
    assert!(open_stdout.contains("schemes"), "{open_stdout}");
    assert!(open_stdout.contains("apps"), "{open_stdout}");

    // `PolicyConfig` lives in machine schema and references `ConfirmMode`.
    let policy_out = run_runtree(
        tmp.path(),
        &state,
        &["docs", "--schema", "PolicyConfig", "--fields-only"],
    );
    assert_eq!(
        policy_out.status.code(),
        Some(0),
        "PolicyConfig --fields-only failed: stdout={} stderr={}",
        String::from_utf8_lossy(&policy_out.stdout),
        String::from_utf8_lossy(&policy_out.stderr)
    );
    let policy_stdout = String::from_utf8_lossy(&policy_out.stdout);
    assert!(policy_stdout.contains("confirmMode"), "{policy_stdout}");
}
