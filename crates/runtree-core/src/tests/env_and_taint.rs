use crate::*;
use runtree_protocol::{AgentOrigin, WorktreeInfo};
use std::fs;
use tempfile::TempDir;

#[test]
fn root_env_precedence_slot_modulo_env_warnings_and_doc_sections() {
    use runtree_protocol::RuntreeConfig;
    use std::collections::BTreeMap;

    let dir = TempDir::new().unwrap();
    fs::write(
            dir.path().join(".env"),
            "SHARED_FROM_DOTENV=from_dotenv\nAPP_URL=http://localhost:3000\nCORS_ORIGIN=http://localhost:3000\n",
        )
        .unwrap();

    let yaml = r#"
version: 1
project: v5demo
services:
  web:
    environments:
      local:
        envFiles: [.env]
        command: "echo web"
        beforeStart: [init]
        route: true
        env:
          APP_URL: "{{ services.web.url }}"
          ROOT_SHARED: "from_local"
          REDIS_DB: "{{ worktree.slot % 16 }}"
      staging:
        envFiles: [.env]
        confirm: true
        beforeStart: []
        command: "echo web"
        route: true
        env:
          ROOT_SHARED: "from_root"
          APP_URL: "{{ services.web.url }}"
          REDIS_DB: "{{ worktree.slot % 16 }}"
tasks:
  init:
    envFrom: web
    shell: node --input-type=module -e
    interpolate: false
    command: "console.log(process.env.DATABASE_URL)"
presets:
  local:
    web: local
  staging:
    web: staging
defaultPreset: local
"#;
    let cfg: RuntreeConfig = serde_yaml_ng::from_str(yaml).unwrap();
    cfg.validate().unwrap();

    let wt = WorktreeInfo {
        path: dir.path().to_string_lossy().to_string(),
        head: "abc".into(),
        branch: Some("feat/slot-17".into()),
        slug: "feat-slot-17".into(),
        is_main: false,
        is_detached: false,
        is_locked: false,
        is_prunable: false,
        origin: AgentOrigin::Git,
    };

    let local = resolver::resolve_deployment(
        &cfg,
        &wt,
        "local",
        &wt.path,
        &resolver::ResolveOptions {
            worktree_slot: Some(17),
            ..Default::default()
        },
    )
    .unwrap();
    let web = &local.services[0];
    // The selected environment explicitly overrides the loaded file.
    assert_eq!(web.env.get("SHARED_FROM_DOTENV").unwrap(), "from_dotenv");
    assert_eq!(web.env.get("ROOT_SHARED").unwrap(), "from_local");
    assert_eq!(
        web.env.get("APP_URL").unwrap(),
        &format!(
            "http://{}.feat-slot-17.v5demo.localhost:1356",
            local.deployment_id
        )
    );
    // Modulo 16 wraps slot 17 -> 1!
    assert_eq!(web.env.get("REDIS_DB").unwrap(), "1");
    // Explicit env keys track root/env/svc overrides (NOT untouched .env vars!)
    assert!(web.explicit_env_keys.contains("APP_URL"));
    assert!(!web.explicit_env_keys.contains("SHARED_FROM_DOTENV"));
    assert_eq!(web.env["CORS_ORIGIN"], "http://localhost:3000");
    assert!(!local.env_warnings.iter().any(|w| w.contains("CORS_ORIGIN")));
    assert!(
        !local.env_warnings.iter().any(|w| w.contains("APP_URL")),
        "overridden APP_URL must not warn: {:?}",
        local.env_warnings
    );

    // Staging declares its own variables and startup tasks.
    let staging = resolver::resolve_deployment(
        &cfg,
        &wt,
        "staging",
        &wt.path,
        &resolver::ResolveOptions {
            worktree_slot: Some(17),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(staging.services[0].before_start.is_empty());
    assert_eq!(
        staging.services[0].env.get("ROOT_SHARED").unwrap(),
        "from_root"
    );

    // Task resolve_task_with_overrides applies --set KEY=VAL and propagates shell
    let task = resolver::resolve_task_with_overrides(
        &cfg,
        &local,
        "init",
        &BTreeMap::from([("DATABASE_URL".into(), "postgres://scratch".into())]),
    )
    .unwrap();
    assert_eq!(task.shell.as_deref(), Some("node --input-type=module -e"));
    assert_eq!(task.env.get("DATABASE_URL").unwrap(), "postgres://scratch");

    // Docs sectioning
    let sections = docs::list_doc_sections();
    assert!(sections.contains(&"routing"));
    assert!(sections.contains(&"tasks"));
    assert!(sections.contains(&"model"));
    assert!(sections.contains(&"patterns"));
    let model_doc = docs::render_doc_section("model").unwrap();
    assert!(model_doc.contains("Choosing between neighboring primitives"));
    let patterns_doc = docs::render_doc_section("patterns").unwrap();
    assert!(patterns_doc.contains("exportsPatch:"));
    let routing_doc = docs::render_doc_section("routing").unwrap();
    assert!(routing_doc.contains("route.paths"));
    assert!(routing_doc.len() < docs::render_built_in_docs().len() / 3);
    assert!(docs::render_doc_section("nonexistent").is_none());
}

#[test]
fn staging_required_env_files_fail_fast_vars_non_http_internal_url_and_ready_dir_env_from() {
    use runtree_protocol::RuntreeConfig;

    let dir = TempDir::new().unwrap();
    fs::create_dir_all(dir.path().join("apps/server")).unwrap();
    fs::write(
        dir.path().join(".env"),
        "DATABASE_URL=postgresql://local:5432/app\nAPP_SECRET=from_dotenv_secret\n",
    )
    .unwrap();

    let yaml = r#"
version: 1
project: v6demo
services:
  postgres:
    environments:
      local:
        envFiles: [.env]
        command: "echo pg"
        scope: repository
        reuseExternal: { port: 5432, matchCwd: false }
        ready:
          tcp: "127.0.0.1:5432"
          dir: apps/server
          envFrom: server
          command: "echo checking {{ env.SERVER_ONLY_VAR }}"
        env:
          APP_SECRET: "${APP_SECRET:-fallback_secret}"
  redis:
    environments:
      local:
        envFiles: [.env]
        command: "echo redis"
        scope: repository
        reuseExternal: { port: 6379, matchCwd: false }
        ready:
          tcp: "127.0.0.1:6379"
          tcpSend: "PING\r\n"
          tcpExpect: "+PONG"
        env:
          APP_SECRET: "${APP_SECRET:-fallback_secret}"
  server:
    environments:
      local:
        envFiles: [.env]
        dir: apps/server
        command: "echo server"
        dependsOn: [postgres, redis]
        afterReady: [seed]
        route: true
        env:
          APP_SECRET: "${APP_SECRET:-fallback_secret}"
          SERVER_ONLY_VAR: "hello_from_server"
      staging-req-file:
        confirm: true
        envFiles: [.env, {"path": ".env.staging", "required": true}]
        afterReady: []
        dir: apps/server
        command: "echo server"

        route: true
        env:
          APP_SECRET: "${APP_SECRET:-fallback_secret}"
          SERVER_ONLY_VAR: "hello_from_server"
      staging-req-var:
        envFiles: [.env]
        confirm: true
        dir: apps/server
        command: "echo server"

        afterReady: [seed]
        route: true
        env:
          APP_SECRET: "${APP_SECRET:-fallback_secret}"
          DATABASE_URL: "${STAGING_DB_URL:?Set STAGING_DB_URL in .env.staging}"
          SERVER_ONLY_VAR: "hello_from_server"
tasks:
  seed:
    command: "echo seed"
presets:
  local:
    postgres: local
    redis: local
    server: local
  staging-req-file:
    server: staging-req-file
  staging-req-var:
    server: staging-req-var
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

    let local = resolver::resolve_deployment(
        &cfg,
        &wt,
        "local",
        &wt.path,
        &resolver::ResolveOptions::default(),
    )
    .unwrap();

    // 1. `${APP_SECRET:-fallback}` honors loaded `.env` first!
    let server = local.services.iter().find(|s| s.id == "server").unwrap();
    assert_eq!(server.env.get("APP_SECRET").unwrap(), "from_dotenv_secret");
    assert_eq!(server.after_ready, vec!["seed".to_string()]);

    // 2. Non-HTTP services (`postgres`, `redis`) have `RUNTREE_PORT_*` but NOT `RUNTREE_INTERNAL_URL_*`!
    assert_eq!(
        local
            .runtree_env
            .get("RUNTREE_PORT_POSTGRES")
            .map(String::as_str),
        Some("5432")
    );
    assert!(
        !local
            .runtree_env
            .contains_key("RUNTREE_INTERNAL_URL_POSTGRES")
    );
    assert!(!local.runtree_env.contains_key("RUNTREE_INTERNAL_URL_REDIS"));
    // Routed HTTP `server` DOES have `RUNTREE_INTERNAL_URL_SERVER`
    assert!(
        local
            .runtree_env
            .contains_key("RUNTREE_INTERNAL_URL_SERVER")
    );
    // And `RUNTREE_*` boilerplate is kept out of per-service `explicit_env_keys`!
    assert!(!server.explicit_env_keys.contains("RUNTREE_PROJECT"));
    assert!(server.explicit_env_keys.contains("SERVER_ONLY_VAR"));

    // 3. `ready.dir` + forward-referencing `ready.envFrom: server` resolved on `postgres` (which comes before `server` topologically!)
    let pg = local.services.iter().find(|s| s.id == "postgres").unwrap();
    let pg_ready = pg.ready.as_ref().unwrap();
    assert!(pg_ready.cwd.as_deref().unwrap().ends_with("apps/server"));
    assert_eq!(
        pg_ready.command.as_deref(),
        Some("echo checking hello_from_server")
    );
    assert_eq!(
        pg_ready
            .command_env
            .as_ref()
            .and_then(|m| m.get("SERVER_ONLY_VAR"))
            .map(String::as_str),
        Some("hello_from_server")
    );

    // 4. `tcpSend` / `tcpExpect` resolved cleanly on `redis`
    let redis_ready = local
        .services
        .iter()
        .find(|s| s.id == "redis")
        .unwrap()
        .ready
        .as_ref()
        .unwrap();
    assert_eq!(redis_ready.tcp_send.as_deref(), Some("PING\r\n"));
    assert_eq!(redis_ready.tcp_expect.as_deref(), Some("+PONG"));

    // 5. Missing `required: true` envFile fails fast with `REQUIRED_ENV_FILE_MISSING`
    let err_file = resolver::resolve_deployment(
        &cfg,
        &wt,
        "staging-req-file",
        &wt.path,
        &resolver::ResolveOptions::default(),
    )
    .unwrap_err();
    assert_eq!(err_file.code, "REQUIRED_ENV_FILE_MISSING");
    let details = err_file.details.unwrap();
    assert_eq!(
        details["scope"],
        "services.server.environments.staging-req-file.envFiles"
    );
    assert_eq!(details["searchedPaths"].as_array().unwrap().len(), 2);
    assert_eq!(details["service"], "server");

    // Creating `.env.staging` allows `staging-req-file` to resolve and clears `afterReady: []`
    fs::write(dir.path().join(".env.staging"), "STAGING_MARKER=1\n").unwrap();
    let stg_ok = resolver::resolve_deployment(
        &cfg,
        &wt,
        "staging-req-file",
        &wt.path,
        &resolver::ResolveOptions::default(),
    )
    .unwrap();
    assert!(stg_ok.services[0].after_ready.is_empty());

    // 6. `${STAGING_DB_URL:?message}` fails fast with `REQUIRED_ENV_MISSING` and includes custom message
    let err_var = resolver::resolve_deployment(
        &cfg,
        &wt,
        "staging-req-var",
        &wt.path,
        &resolver::ResolveOptions::default(),
    )
    .unwrap_err();
    assert_eq!(err_var.code, "REQUIRED_ENV_MISSING");
    assert!(
        err_var
            .message
            .contains("Set STAGING_DB_URL in .env.staging")
    );
    let details = err_var.details.unwrap();
    assert_eq!(
        details["scope"],
        "services.server.environments.staging-req-var"
    );
    assert_eq!(details["variable"], "STAGING_DB_URL");
}

#[test]
fn v8_env_exclude_shadowing_lint_double_dollar_lint_and_allow_missing_env() {
    use runtree_protocol::RuntreeConfig;

    let dir = TempDir::new().unwrap();
    fs::write(
        dir.path().join(".env"),
        "DATABASE_URL=postgresql://local/db\nPOSTGRES_PASSWORD=secret\nPUBLIC_FLAG=yes\n",
    )
    .unwrap();

    let yaml = r#"
version: 1
project: v8core
services:
  server:
    environments:
      local:
        envFiles: [.env]
        command: "echo server"
        env:
          REDIS_URL: "redis://127.0.0.1:6379/0"
          DATABASE_URL: "postgresql://127.0.0.1:5432/{{ project }}_{{ worktree.dbSlug }}"
        ready:
          interpolate: false
          command: "node -e 'console.log(`$${process.env.DATABASE_URL}`)'"
      staging-shadowed:
        confirm: true
        envFiles: [.env, {"path": ".env.staging", "required": true}]
        command: "echo server"
        env:
          DATABASE_URL: "postgresql://127.0.0.1:5432/{{ project }}_{{ worktree.dbSlug }}"
        ready:
          interpolate: false
          command: "node -e 'console.log(`$${process.env.DATABASE_URL}`)'"
      staging-clean:
        confirm: true
        envFiles: [.env, {"path": ".env.staging", "required": true}]
        command: "echo server"
        env:
          DATABASE_URL: "${STAGING_DB_URL:?Set STAGING_DB_URL in .env.staging}"
        ready:
          interpolate: false
          command: "node -e 'console.log(`$${process.env.DATABASE_URL}`)'"
  client:
    environments:
      local:
        envFiles: [.env]
        command: "echo client"
        envExclude:
          - DATABASE_URL
          - POSTGRES_*
          - REDIS_URL
        env:
          CLIENT_ONLY: "1"
      staging-shadowed:
        confirm: true
        envFiles: [.env, {"path": ".env.staging", "required": true}]
        command: "echo client"
        envExclude:
          - DATABASE_URL
          - POSTGRES_*
          - REDIS_URL
        env:
          DATABASE_URL: "${STAGING_DB_URL:?Set STAGING_DB_URL in .env.staging}"
          CLIENT_ONLY: "1"
      staging-clean:
        confirm: true
        envFiles: [.env, {"path": ".env.staging", "required": true}]
        command: "echo client"
        envExclude:
          - DATABASE_URL
          - POSTGRES_*
          - REDIS_URL
        env:
          DATABASE_URL: "${STAGING_DB_URL:?Set STAGING_DB_URL in .env.staging}"
          CLIENT_ONLY: "1"
tasks:
  bad-escape:
    interpolate: false
    command: "node -e 'console.log(`$${x}`)'"
  good-escape:
    interpolate: true
    command: "node -e 'console.log(`$${x}`)'"
verify:
  post-check:
    http: "http://127.0.0.1:4000/api/workspace"
    method: POST
    body:
      project: "{{ project }}"
      slug: "{{ worktree.slug }}"
    json:
      data.id: { "$exists": true, "$nonEmpty": true }
      data.error: { "$ne": "fatal" }
presets:
  local:
    server: local
    client: local
  staging-shadowed:
    server: staging-shadowed
    client: staging-shadowed
  staging-clean:
    server: staging-clean
    client: staging-clean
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

    // 1. `envExclude` removes DATABASE_URL, POSTGRES_PASSWORD, REDIS_URL from `client`, preserves PUBLIC_FLAG & CLIENT_ONLY
    let local = resolver::resolve_deployment(
        &cfg,
        &wt,
        "local",
        &wt.path,
        &resolver::ResolveOptions::default(),
    )
    .unwrap();
    let client = local.services.iter().find(|s| s.id == "client").unwrap();
    assert!(!client.env.contains_key("DATABASE_URL"));
    assert!(!client.env.contains_key("POSTGRES_PASSWORD"));
    assert!(!client.env.contains_key("REDIS_URL"));
    assert_eq!(
        client.env.get("PUBLIC_FLAG").map(String::as_str),
        Some("yes")
    );
    assert_eq!(client.env.get("CLIENT_ONLY").map(String::as_str), Some("1"));

    // 2. `$${` inside `interpolate: false` triggers `config_warnings` for `bad-escape` and `server` ready, NOT `good-escape`
    assert!(
        local
            .config_warnings
            .iter()
            .any(|w| w.contains("bad-escape")),
        "expected bad-escape warning: {:?}",
        local.config_warnings
    );
    assert!(
        local
            .config_warnings
            .iter()
            .any(|w| w.contains("Service \"server\" ready")),
        "expected ready warning: {:?}",
        local.config_warnings
    );
    assert!(
        !local
            .config_warnings
            .iter()
            .any(|w| w.contains("good-escape")),
        "good-escape with interpolate:true must not warn: {:?}",
        local.config_warnings
    );

    // 3. `verify.body` resolves JSON object templates cleanly
    let chk = local.verify.iter().find(|v| v.id == "post-check").unwrap();
    assert!(chk.body_is_json);
    let parsed_body: serde_json::Value =
        serde_json::from_str(chk.body.as_deref().unwrap()).unwrap();
    assert_eq!(parsed_body["project"], "v8core");
    assert_eq!(parsed_body["slug"], "main");

    // 4. `allow_missing_required_env: true` resolves staging without `.env.staging`, records missing files/vars,
    //    AND warns that `environments.staging-shadowed.env.DATABASE_URL` is shadowed by `services.server.env`!
    let stg_shadowed = resolver::resolve_deployment(
        &cfg,
        &wt,
        "staging-shadowed",
        &wt.path,
        &resolver::ResolveOptions {
            allow_missing_required_env: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        stg_shadowed.missing_required_env_files,
        vec![".env.staging"]
    );
    assert_eq!(
        stg_shadowed.missing_required_env_vars,
        vec!["STAGING_DB_URL"]
    );
    assert!(stg_shadowed.env_warnings.is_empty());

    // The second environment has an independent DATABASE_URL definition.
    let stg_clean = resolver::resolve_deployment(
        &cfg,
        &wt,
        "staging-clean",
        &wt.path,
        &resolver::ResolveOptions {
            allow_missing_required_env: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        !stg_clean
            .env_warnings
            .iter()
            .any(|w| w.contains("shadowed")),
        "override should clear shadowing warning: {:?}",
        stg_clean.env_warnings
    );
    let srv_clean = stg_clean
        .services
        .iter()
        .find(|s| s.id == "server")
        .unwrap();
    assert_eq!(
        srv_clean.env.get("DATABASE_URL").map(String::as_str),
        Some("<UNSET:STAGING_DB_URL>")
    );
}

#[test]
fn missing_env_template_detection_finds_example_siblings_and_hints_required() {
    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join(".env.example"), "APP_SECRET=changeme\n").unwrap();
    fs::create_dir_all(dir.path().join("apps/api")).unwrap();
    fs::write(dir.path().join("apps/api/.env.sample"), "API_KEY=demo\n").unwrap();
    fs::write(dir.path().join("apps/api/settings.example"), "VERSION=1\n").unwrap();
    fs::write(dir.path().join("apps/api/prefs.example"), "USER=local\n").unwrap();
    fs::write(dir.path().join("prefs"), "USER=custom\n").unwrap();

    let yaml = r#"
version: 1
project: tpldemo
services:
  root:
    environments:
      local:
        envFiles: [.env]
        exports: {name: sample}
  api:
    environments:
      local:
        dir: apps/api
        envFiles: [.env]
        command: "echo api"
      staging:
        dir: apps/api
        envFiles: [{"path": ".env.staging", "required": true}, .env, apps/api/settings, prefs]
        command: "echo api"
presets:
  local:
    api: local
    root: local
  staging:
    api: staging
defaultPreset: local
"#;
    let cfg: runtree_protocol::RuntreeConfig = serde_yaml_ng::from_str(yaml).unwrap();
    let pairs = worktrees::find_missing_env_template_pairs(&cfg, dir.path());
    assert_eq!(pairs["apps/api/settings"], "apps/api/settings.example");
    assert!(!pairs.contains_key("apps/api/prefs"));
    assert_eq!(pairs.get(".env").map(String::as_str), Some(".env.example"));
    assert_eq!(
        pairs.get("apps/api/.env").map(String::as_str),
        Some("apps/api/.env.sample")
    );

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
    let resolved = resolver::resolve_deployment(
        &cfg,
        &wt,
        "local",
        &wt.path,
        &resolver::ResolveOptions::default(),
    )
    .unwrap();
    assert_eq!(
        resolved
            .missing_env_templates
            .get(".env")
            .map(String::as_str),
        Some(".env.example")
    );
    assert_eq!(
        resolved
            .missing_env_templates
            .get("apps/api/.env")
            .map(String::as_str),
        Some("apps/api/.env.sample")
    );

    // Required missing file with template surfaces helpful cp / wt setup hint
    fs::write(dir.path().join(".env.staging.example"), "STAGING=1\n").unwrap();
    let err = resolver::resolve_deployment(
        &cfg,
        &wt,
        "staging",
        &wt.path,
        &resolver::ResolveOptions::default(),
    )
    .unwrap_err();
    assert_eq!(err.code, "REQUIRED_ENV_FILE_MISSING");
    assert!(
        err.hint
            .as_deref()
            .unwrap_or("")
            .contains(".env.staging.example"),
        "expected template hint in error: {err:?}"
    );
}

#[test]
fn opener_dotenv_unescaping_and_env_file_confinement_hardening() {
    // 1. Control chars and whitespace rejected in validate_link_url & stripped in format_clickable_url
    assert!(opener::validate_link_url("https://example.com/ok?a=1&b=2").is_ok());
    assert!(opener::validate_link_url("https://example.com/\x1b]8;;evil").is_err());
    assert!(opener::validate_link_url("https://example.com/with space").is_err());
    let formatted = opener::format_clickable_url("https://example.com/\x1b\x07clean");
    assert!(!formatted.contains('\x07'));

    // 2. Single-pass dotenv unescaping (`\\n` -> literal `\n`, `\n` -> newline, `\t#` comment)
    let parsed = config::parse_dotenv_str(
        "ESCAPED_BACKSLASH_N=\"foo\\\\nbar\"\nREAL_NEWLINE=\"foo\\nbar\"\nUNQUOTED=hello\t# tab comment\n",
    );
    assert_eq!(parsed.get("ESCAPED_BACKSLASH_N").unwrap(), "foo\\nbar");
    assert_eq!(parsed.get("REAL_NEWLINE").unwrap(), "foo\nbar");
    assert_eq!(parsed.get("UNQUOTED").unwrap(), "hello");

    // 3. envFiles escaping repository root or via symlink are rejected with PATH_ESCAPE
    let outer = TempDir::new().unwrap();
    let secret_outside = outer.path().join("outside.env");
    fs::write(&secret_outside, "LEAKED=1\n").unwrap();
    let repo = outer.path().join("repo");
    fs::create_dir_all(&repo).unwrap();

    let escape_yaml = r#"
version: 1
project: confine
services:
  web:
    environments:
      local:
        envFiles: ["../outside.env"]
        command: "echo web"
presets:
  local:
    web: local
defaultPreset: local
"#;
    let cfg: runtree_protocol::RuntreeConfig = serde_yaml_ng::from_str(escape_yaml).unwrap();
    let wt = WorktreeInfo {
        path: repo.to_string_lossy().to_string(),
        head: "abc".into(),
        branch: Some("main".into()),
        slug: "main".into(),
        is_main: true,
        is_detached: false,
        is_locked: false,
        is_prunable: false,
        origin: AgentOrigin::Main,
    };
    let err = resolver::resolve_deployment(
        &cfg,
        &wt,
        "local",
        &wt.path,
        &resolver::ResolveOptions::default(),
    )
    .unwrap_err();
    assert_eq!(err.code, "PATH_ESCAPE");

    // Symlink inside repo pointing outside repo is also rejected
    std::os::unix::fs::symlink(&secret_outside, repo.join(".env")).unwrap();
    let sym_yaml = r#"
version: 1
project: confine
services:
  web:
    environments:
      local:
        envFiles: [".env"]
        command: "echo web"
presets:
  local:
    web: local
defaultPreset: local
"#;
    let sym_cfg: runtree_protocol::RuntreeConfig = serde_yaml_ng::from_str(sym_yaml).unwrap();
    let sym_err = resolver::resolve_deployment(
        &sym_cfg,
        &wt,
        "local",
        &wt.path,
        &resolver::ResolveOptions::default(),
    )
    .unwrap_err();
    assert_eq!(sym_err.code, "PATH_ESCAPE");
}

#[test]
fn env_json_and_env_json_patch_merge_validation_and_warnings() {
    use runtree_protocol::{ExitCode, RuntreeConfig};
    use std::collections::BTreeMap;

    let dir = TempDir::new().unwrap();
    fs::write(
            dir.path().join(".env.base"),
            "REGIONS={\"eu\":\"https://old-eu.example.io\",\"us\":\"https://us.example.io\",\"legacy\":true,\"nested\":{\"keep\":1,\"override\":\"old\"}}\n",
        )
        .unwrap();
    let yaml = r#"
version: 1
project: json-demo
routing:
  mode: direct
  https: true
  host: local.example.io
services:
  backend:
    environments:
      local:
        envFiles: [.env.base]
        command: "node backend.js"
        route: true
  webapp:
    environments:
      local:
        envFiles: [.env.base]
        command: "npm run dev"
        dependsOn: [backend]
        route:
          path: /app
        envJson:
          FULL_MAP:
            eu: "{{ services.backend.origin }}"
            ws: "{{ services.backend.wsOrigin }}"
            retries: 3
        envJsonPatch:
          REGIONS:
            eu: "{{ services.backend.origin }}"
            legacy: null
            nested:
              override: "new"
          BRAND_NEW_JSON:
            onlyKey: "{{ origin }}"
presets:
  local:
    backend: local
    webapp: local
defaultPreset: local
"#;
    let cfg: RuntreeConfig = serde_yaml_ng::from_str(yaml).unwrap();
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
    let mut live = BTreeMap::new();
    live.insert("backend".into(), 4400);
    live.insert("webapp".into(), 4402);
    let dep = resolver::resolve_deployment(
        &cfg,
        &wt,
        "local",
        &wt.path,
        &resolver::ResolveOptions {
            allocated_ports: live.clone(),
            ..Default::default()
        },
    )
    .unwrap();
    let web = dep.services.iter().find(|s| s.id == "webapp").unwrap();
    let full: serde_json::Value = serde_json::from_str(web.env.get("FULL_MAP").unwrap()).unwrap();
    assert_eq!(full["eu"], "https://local.example.io:4400");
    assert_eq!(full["ws"], "wss://local.example.io:4400");
    assert_eq!(full["retries"], 3);

    let patched: serde_json::Value = serde_json::from_str(web.env.get("REGIONS").unwrap()).unwrap();
    assert_eq!(patched["eu"], "https://local.example.io:4400");
    assert_eq!(patched["us"], "https://us.example.io");
    assert!(
        patched.get("legacy").is_none(),
        "null patch key must delete key"
    );
    assert_eq!(patched["nested"]["keep"], 1);
    assert_eq!(patched["nested"]["override"], "new");

    let created: serde_json::Value =
        serde_json::from_str(web.env.get("BRAND_NEW_JSON").unwrap()).unwrap();
    assert_eq!(created["onlyKey"], "https://local.example.io:4402");
    assert!(
        dep.env_warnings
            .iter()
            .any(|w| w.contains("BRAND_NEW_JSON") && w.contains("envJsonPatch")),
        "expected warning when envJsonPatch base variable is absent: {:?}",
        dep.env_warnings
    );

    // Invalid JSON base must fail fast with ENV_JSON_PATCH_ERROR
    fs::write(dir.path().join(".env.base"), "REGIONS=not-valid-json\n").unwrap();
    let err = resolver::resolve_deployment(
        &cfg,
        &wt,
        "local",
        &wt.path,
        &resolver::ResolveOptions {
            allocated_ports: live,
            ..Default::default()
        },
    )
    .unwrap_err();
    assert_eq!(err.code, "ENV_JSON_PATCH_ERROR");
    assert_eq!(err.exit_code, ExitCode::InvalidArgs.as_i32());
    let details = err.details.unwrap();
    assert_eq!(details["service"], "webapp");
    assert_eq!(details["variable"], "REGIONS");
    assert_eq!(details["scope"], "services.webapp.environments.local");
}

#[test]
fn env_command_parsing_precedence_env_json_patch_and_redaction_work() {
    use runtree_protocol::{EnvCommandFormat, RuntreeConfig};
    use std::collections::BTreeMap;

    // 1. Auto/JSON/Dotenv parsing
    let json_out = r#"{"API_SECRET":"top-secret-42","PORT_NUM":8080,"ENABLED":true,"BACKEND_URLS":{"eu":"https://old.example","us":"https://us.example"}}"#;
    let parsed_json = config::parse_env_command_output(json_out, EnvCommandFormat::Auto).unwrap();
    assert_eq!(parsed_json.get("API_SECRET").unwrap(), "top-secret-42");
    assert_eq!(parsed_json.get("PORT_NUM").unwrap(), "8080");
    assert_eq!(parsed_json.get("ENABLED").unwrap(), "true");
    let parsed_urls: serde_json::Value =
        serde_json::from_str(parsed_json.get("BACKEND_URLS").unwrap()).unwrap();
    assert_eq!(parsed_urls["us"], "https://us.example");

    let dotenv_out = "export FOO=from_cmd\nBAR=\"hello world\"\n# comment\n";
    let parsed_dotenv =
        config::parse_env_command_output(dotenv_out, EnvCommandFormat::Auto).unwrap();
    assert_eq!(parsed_dotenv.get("FOO").unwrap(), "from_cmd");
    assert_eq!(parsed_dotenv.get("BAR").unwrap(), "hello world");

    assert!(config::parse_env_command_output("[1,2,3]", EnvCommandFormat::Json).is_err());

    // 2. Full precedence: envFiles < envCommand < env: / envJsonPatch:
    let tmp = tempfile::tempdir().unwrap();
    fs::write(
        tmp.path().join(".env"),
        "SHARED_KEY=from_file\nFILE_ONLY=keep\n",
    )
    .unwrap();
    let yaml = r#"
version: 1
project: envcmddemo
services:
  api:
    environments:
      local:
        envFiles: [.env]
        command: npm start
        route: true
        env:
          EXPLICIT_WIN: "from_yaml"
          SHARED_KEY: "from_yaml_override"
        envJsonPatch:
          BACKEND_URLS:
            eu: "{{ origin }}"
presets:
  local:
    api: local
defaultPreset: local
"#;
    let cfg: RuntreeConfig = serde_yaml_ng::from_str(yaml).unwrap();
    cfg.validate().unwrap();
    let wt = WorktreeInfo {
        path: tmp.path().to_string_lossy().to_string(),
        head: "abc".into(),
        branch: Some("main".into()),
        slug: "main".into(),
        is_main: true,
        is_detached: false,
        is_locked: false,
        is_prunable: false,
        origin: AgentOrigin::Main,
    };
    let mut cmd_values = BTreeMap::new();
    let mut root_vals = parsed_json.clone();
    root_vals.insert("SHARED_KEY".into(), "from_env_command".into());
    root_vals.insert("CMD_ONLY".into(), "from_secret_mgr".into());
    cmd_values.insert(resolver::env_cmd_scope_service("api"), root_vals);

    let resolved = resolver::resolve_deployment(
        &cfg,
        &wt,
        "local",
        &wt.path,
        &resolver::ResolveOptions {
            env_command_values: cmd_values,
            ..Default::default()
        },
    )
    .unwrap();
    let api_env = &resolved.services[0].env;
    assert_eq!(api_env.get("FILE_ONLY").unwrap(), "keep");
    assert_eq!(api_env.get("CMD_ONLY").unwrap(), "from_secret_mgr");
    assert_eq!(api_env.get("SHARED_KEY").unwrap(), "from_yaml_override");
    assert_eq!(api_env.get("API_SECRET").unwrap(), "top-secret-42");

    // `envJsonPatch` patched ONLY `eu` while preserving `us` fetched from `envCommand`!
    let patched_urls: serde_json::Value =
        serde_json::from_str(api_env.get("BACKEND_URLS").unwrap()).unwrap();
    assert_eq!(
        patched_urls["eu"],
        format!(
            "http://{}.envcmddemo.localhost:1356",
            resolved.deployment_id
        )
    );
    assert_eq!(patched_urls["us"], "https://us.example");

    // Secret redaction scrubs values fetched via envCommand (sensitive by default)
    let redacted =
        resolved
            .sensitive
            .redact_env(api_env, &resolved.services[0].tainted_env_keys, false);
    assert_eq!(
        redacted.get("API_SECRET").unwrap(),
        runtree_protocol::REDACTED
    );
    assert_eq!(
        redacted.get("CMD_ONLY").unwrap(),
        runtree_protocol::REDACTED
    );
    // Plain `.env` file values without `secret: true` remain visible
    assert_eq!(redacted.get("FILE_ONLY").unwrap(), "keep");
}

#[test]
fn resolves_structured_exports_dotted_paths_and_redaction() {
    let tmp = tempfile::tempdir().unwrap();
    let wt = runtree_protocol::WorktreeInfo {
        path: tmp.path().to_string_lossy().into_owned(),
        head: "abc".into(),
        branch: Some("main".into()),
        slug: "main".into(),
        is_main: true,
        is_detached: false,
        is_locked: false,
        is_prunable: false,
        origin: runtree_protocol::AgentOrigin::Main,
    };
    let cfg: runtree_protocol::RuntreeConfig = serde_yaml_ng::from_str(
            r#"
version: 1
project: structured-exports
services:
  backend:
    environments:
      local:
        command: ./serve-backend --port {{ port }}
        route: { mode: direct, host: local.example.test, appPort: 4444 }
        env:
          INTERNAL_TOKEN: "super-secret-export-token"
        secrets: [INTERNAL_TOKEN]
        envJson:
          PEER: "{{ services.webapp.exports.client }}"
        exports:
          urls:
            eu: "{{ origin }}"
            us: "https://us.example.test"
            client: "{{ services.webapp.exports.client.id }}"
          flags:
            retries: 3
            tls: true
          authBundle:
            apiToken: "{{ env.INTERNAL_TOKEN }}"
  relay:
    environments:
      local:
        exports:
          backendUrls: "{{ services.backend.exports.urls }}"
  webapp:
    environments:
      local:
        command: ./serve-web
        exports:
          client: {id: 42, endpoints: "{{ services.backend.exports.urls }}", region: "{{ env.REGION }}"}
        env:
          REGION: "eu"
          URLS_STR: "{{ services.backend.exports.urls }}"
          EU_URL: "{{ services.backend.exports.urls.eu }}"
          RELAY_US: "{{ services.relay.exports.backendUrls.us }}"
          RETRIES: "{{ services.backend.exports.flags.retries }}"
          RENAMED_BUNDLE: "{{ services.backend.exports.authBundle.apiToken }}"
        envJson:
          APP_CONFIG:
            backends: "{{ services.backend.exports.urls }}"
            flags: "{{ services.backend.exports.flags }}"
            nestedUs: "{{ services.backend.exports.urls.us }}"
        envJsonPatch:
          PATCH_BASE_MISSING:
            backends: "{{ services.backend.exports.urls }}"
"#,
        )
        .unwrap();
    cfg.validate().unwrap();
    let resolved = resolver::resolve_deployment(
        &cfg,
        &wt,
        "webapp=local,backend=local,relay=local",
        &wt.path,
        &resolver::ResolveOptions::default(),
    )
    .unwrap();
    let web = resolved.services.iter().find(|s| s.id == "webapp").unwrap();
    assert_eq!(web.env["EU_URL"], "http://local.example.test:4444");
    assert_eq!(web.env["RELAY_US"], "https://us.example.test");
    assert_eq!(web.env["RETRIES"], "3");
    let parsed_urls: serde_json::Value = serde_json::from_str(&web.env["URLS_STR"]).unwrap();
    assert_eq!(parsed_urls["eu"], "http://local.example.test:4444");
    assert_eq!(parsed_urls["us"], "https://us.example.test");
    assert_eq!(parsed_urls["client"], 42);
    let backend = resolved
        .services
        .iter()
        .find(|s| s.id == "backend")
        .unwrap();
    let peer: serde_json::Value = serde_json::from_str(&backend.env["PEER"]).unwrap();
    assert_eq!(peer["region"], "eu");

    // Native JSON embedding in envJson (no double-encoded string!)
    let app_cfg: serde_json::Value = serde_json::from_str(&web.env["APP_CONFIG"]).unwrap();
    assert!(app_cfg["backends"].is_object());
    assert_eq!(app_cfg["backends"]["eu"], "http://local.example.test:4444");
    assert_eq!(app_cfg["flags"]["retries"], 3);
    assert_eq!(app_cfg["flags"]["tls"], true);
    assert_eq!(app_cfg["nestedUs"], "https://us.example.test");

    // Native JSON embedding in envJsonPatch + assumed patch target tracking
    let patched: serde_json::Value = serde_json::from_str(&web.env["PATCH_BASE_MISSING"]).unwrap();
    assert_eq!(patched["backends"]["us"], "https://us.example.test");
    assert_eq!(
        resolved.assumed_json_patch_targets,
        vec!["webapp:PATCH_BASE_MISSING".to_string()]
    );
    assert_eq!(resolved.applied_json_patches, 0);

    // Secret redaction preserved through structured export and renamed variable
    let redacted = resolved
        .sensitive
        .redact_env(&web.env, &web.tainted_env_keys, false);
    assert_eq!(redacted["RENAMED_BUNDLE"], runtree_protocol::REDACTED);
}

#[test]
fn env_file_missing_detects_doubled_service_dir_prefix_and_tracks_loaded_files() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("backend")).unwrap();
    std::fs::write(
        tmp.path().join("backend/.env.base"),
        "EXISTING_JSON={\"us\":\"https://us.example.test\"}\n",
    )
    .unwrap();
    let wt = runtree_protocol::WorktreeInfo {
        path: tmp.path().to_string_lossy().into_owned(),
        head: "abc".into(),
        branch: Some("main".into()),
        slug: "main".into(),
        is_main: true,
        is_detached: false,
        is_locked: false,
        is_prunable: false,
        origin: runtree_protocol::AgentOrigin::Main,
    };
    let bad_cfg: runtree_protocol::RuntreeConfig = serde_yaml_ng::from_str(
        r#"
version: 1
project: envpaths
services:
  api:
    environments:
      local:
        dir: backend
        command: ./serve-api
        envFiles:
          - path: backend/.env.base
            required: true
"#,
    )
    .unwrap();
    // Wait: fallback finds repo_root/backend/.env.base when it exists! Test with a missing file:
    let missing_cfg: runtree_protocol::RuntreeConfig = serde_yaml_ng::from_str(
        r#"
version: 1
project: envpaths
services:
  api:
    environments:
      local:
        dir: backend
        command: ./serve-api
        envFiles:
          - path: backend/.env.missing
            required: true
"#,
    )
    .unwrap();
    let err = resolver::resolve_deployment(
        &missing_cfg,
        &wt,
        "api=local",
        &wt.path,
        &resolver::ResolveOptions::default(),
    )
    .unwrap_err();
    assert_eq!(err.code, "REQUIRED_ENV_FILE_MISSING");
    let hint = err.hint.unwrap_or_default();
    assert!(
        hint.contains("did you mean \".env.missing\""),
        "expected doubled-prefix hint, got: {hint}"
    );

    // And with the proper relative path + real envJsonPatch, loaded_env_files & applied_json_patches track cleanly.
    let _ = bad_cfg;
    let ok_cfg: runtree_protocol::RuntreeConfig = serde_yaml_ng::from_str(
        r#"
version: 1
project: envpaths
services:
  api:
    environments:
      local:
        dir: backend
        command: ./serve-api
        envFiles:
          - path: .env.base
            required: true
        envJsonPatch:
          EXISTING_JSON:
            eu: "https://eu.example.test"
"#,
    )
    .unwrap();
    let resolved = resolver::resolve_deployment(
        &ok_cfg,
        &wt,
        "api=local",
        &wt.path,
        &resolver::ResolveOptions::default(),
    )
    .unwrap();
    assert_eq!(resolved.loaded_env_files, vec!["backend/.env.base"]);
    assert_eq!(resolved.applied_json_patches, 1);
    assert!(resolved.assumed_json_patch_targets.is_empty());
}

#[test]
fn compact_trace_sources_track_env_files_contexts_overrides_and_redaction() {
    let dir = TempDir::new().unwrap();
    let backend_dir = dir.path().join("backend");
    fs::create_dir_all(&backend_dir).unwrap();
    fs::write(
        backend_dir.join(".env.staging"),
        "PORT=3100\nAWS_PROFILE=eu-default\nAPI_SECRET=canary-secret-42\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("runtree.yaml"),
        r#"
version: 1
project: trace-demo
routing: { mode: direct, host: 127.0.0.1 }
contexts:
  tier:
    staging: { values: { label: stage } }
services:
  db:
    environments:
      us:
        bind: { tier: staging }
        exports: { region: us }
  api:
    environments:
      local:
        dir: backend
        command: ./serve --port {{ port }}
        route: true
        bind: { tier: null }
        envFiles: [.env.staging]
        env:
          TIER: "{{ contexts.tier.name }}"
          REGION: "{{ services.db.exports.region }}"
"#,
    )
    .unwrap();

    let home = TempDir::new().unwrap();
    let loaded = paths::with_test_home(home.path(), || {
        config::load_config(dir.path(), dir.path(), None)
    })
    .unwrap();
    let wt = WorktreeInfo {
        path: dir.path().to_string_lossy().to_string(),
        head: "deadbeef".into(),
        branch: Some("main".into()),
        slug: "main".into(),
        is_main: true,
        is_detached: false,
        is_locked: false,
        is_prunable: false,
        origin: AgentOrigin::Main,
    };
    let mut trace = resolver::EnvironmentTrace::default();
    let resolved = resolver::resolve_inputs(
        &loaded.config,
        &wt,
        "api=local,db=us",
        &wt.path,
        &resolver::ResolveOptions::default(),
        None,
        Some(&mut trace),
    )
    .unwrap();
    trace.planned_route_override("api", "PORT", "port");

    assert_eq!(trace.loaded_files("api"), &["backend/.env.staging"]);
    assert_eq!(
        trace
            .compact_source("api", "AWS_PROFILE", &resolved.sensitive)
            .as_deref(),
        Some("envFile: backend/.env.staging")
    );
    assert_eq!(
        trace
            .compact_source("api", "TIER", &resolved.sensitive)
            .as_deref(),
        Some("env ← contexts.tier.name")
    );
    assert_eq!(
        trace
            .compact_source("api", "REGION", &resolved.sensitive)
            .as_deref(),
        Some("env ← services.db.exports.region")
    );
    assert_eq!(
        trace
            .compact_source("api", "PORT", &resolved.sensitive)
            .as_deref(),
        Some("planned route override (was envFile: backend/.env.staging)")
    );
    assert!(trace.is_injected("api", "RUNTREE_URL_API"));
    assert!(!trace.is_injected("api", "AWS_PROFILE"));
    let secret_src = trace
        .compact_source("api", "API_SECRET", &resolved.sensitive)
        .unwrap();
    assert!(!secret_src.contains("canary-secret-42"));
}

#[test]
fn env_files_unexpanded_shell_var_warns_without_leaking_values_or_warning_on_yaml_env() {
    let tmp = TempDir::new().unwrap();
    fs::write(
        tmp.path().join(".env"),
        concat!(
            "DATABASE_URL=postgres://${PGUSER}:secret-val-99@${PGHOST:-127.0.0.1}:5432/app\n",
            "OVERRIDDEN=${SHOULD_NOT_WARN}\n",
            "EXCLUDED=${ALSO_NOT_WARN}\n",
            "ESCAPED=$${LITERAL_ONLY}\n",
            "BCRYPT=$2b$10$abcdef1234567890\n",
            "APP_KEY=base64:dGhpc2lzYWZha2VsYXJhdmVsYXBwa2V5MTIzNDU2Nzg=\n",
            "POSTGRES_PASSWORD=postgres\n",
        ),
    )
    .unwrap();

    let cfg: runtree_protocol::RuntreeConfig = serde_yaml_ng::from_str(
        r#"
version: 1
project: env-warn
services:
  postgres:
    environments:
      local:
        command: ./serve-db
        envFiles: [.env]
        envExclude: [EXCLUDED]
        secrets: [APP_KEY, POSTGRES_PASSWORD]
        env:
          OVERRIDDEN: "${RUNTREE_UNSET_TEST_VAR:-yaml-default}"
          YAML_DEFAULT: "${RUNTREE_UNSET_TEST_VAR:-still-yaml-default}"
          PGDATA: "/var/run/postgresql/data"
          RENAMED_APP_KEY: "{{ env.APP_KEY }}"
"#,
    )
    .unwrap();
    cfg.validate().unwrap();

    let wt = WorktreeInfo {
        path: tmp.path().to_string_lossy().into_owned(),
        head: "abc".into(),
        branch: Some("main".into()),
        slug: "main".into(),
        is_main: true,
        is_detached: false,
        is_locked: false,
        is_prunable: false,
        origin: AgentOrigin::Main,
    };
    let resolved = resolver::resolve_deployment(
        &cfg,
        &wt,
        "postgres=local",
        &wt.path,
        &resolver::ResolveOptions::default(),
    )
    .unwrap();

    // Only `DATABASE_URL` from `.env` should emit the unexpanded `${VAR}` warning.
    assert_eq!(
        resolved.config_warnings.len(),
        1,
        "unexpected config_warnings: {:?}",
        resolved.config_warnings
    );
    let warn = &resolved.config_warnings[0];
    assert!(warn.contains("DATABASE_URL"), "{warn}");
    assert!(warn.contains(".env"), "{warn}");
    assert!(
        warn.contains("runtree loads `envFiles` as literal values"),
        "{warn}"
    );
    assert!(!warn.contains("OVERRIDDEN"), "{warn}");
    assert!(!warn.contains("EXCLUDED"), "{warn}");
    assert!(!warn.contains("ESCAPED"), "{warn}");
    assert!(!warn.contains("BCRYPT"), "{warn}");
    assert!(!warn.contains("YAML_DEFAULT"), "{warn}");
    assert!(
        !warn.contains("secret-val-99"),
        "warning leaked value: {warn}"
    );

    // YAML `env:` `${VAR:-default}` was expanded cleanly.
    let svc = &resolved.services[0];
    assert_eq!(svc.env["OVERRIDDEN"], "yaml-default");
    assert_eq!(svc.env["YAML_DEFAULT"], "still-yaml-default");

    // Redaction: APP_KEY and POSTGRES_PASSWORD redacted via explicit `secrets:`,
    // APP_KEY redacted when renamed via taint propagation, while `postgres` does not corrupt
    // selection names or PGDATA.
    let redacted = resolved
        .sensitive
        .redact_env(&svc.env, &svc.tainted_env_keys, false);
    assert_eq!(redacted["APP_KEY"], runtree_protocol::REDACTED);
    assert_eq!(redacted["RENAMED_APP_KEY"], runtree_protocol::REDACTED);
    assert_eq!(redacted["POSTGRES_PASSWORD"], runtree_protocol::REDACTED);
    assert_eq!(redacted["PGDATA"], "/var/run/postgresql/data");
    assert_eq!(
        resolved.sensitive.redact("postgres=local"),
        "postgres=local"
    );
    assert_eq!(
        resolved.sensitive.redact("/var/run/postgresql/data"),
        "/var/run/postgresql/data"
    );
}

#[test]
fn taint_propagation_across_env_exports_json_patches_and_clears() {
    let tmp = TempDir::new().unwrap();
    fs::write(
        tmp.path().join(".env.public"),
        "PUBLIC_API_TOKEN=unmarked-public-value\nPLAIN_PORT=8080\n",
    )
    .unwrap();
    fs::write(
        tmp.path().join(".env.secrets"),
        "SHORT_PIN=9876\nBILLING_KEY=test-billing-val-99887766\nDROP_ME=dropped-sec-1111\n",
    )
    .unwrap();

    let cfg: runtree_protocol::RuntreeConfig = serde_yaml_ng::from_str(
        r#"
version: 1
project: taint-demo
services:
  auth:
    environments:
      local:
        command: ./auth
        envFiles:
          - .env.public
          - { path: .env.secrets, secret: true }
        envExclude: [DROP_ME]
        env:
          RENAMED_PIN: "{{ env.SHORT_PIN }}"
          OVERWRITTEN_CLEAN: "plain-replacement"
          DERIVED_HEADER: "Bearer {{ env.BILLING_KEY }}"
          OPTIONAL_FALLBACK: "{{ services.absent?.exports.secret ?? 'public-fallback' }}"
        envJson:
          BUNDLE:
            token: "{{ env.BILLING_KEY }}"
            host: "127.0.0.1"
        envJsonPatch:
          BUNDLE:
            token: null
        exports:
          nested:
            secretLeaf: "{{ env.BILLING_KEY }}"
            publicLeaf: "hello"
  absent:
    environments:
      local:
        exports:
          secret: "never-selected-secret-999"
        secrets: [secret]
  web:
    environments:
      local:
        command: ./web
        env:
          CONSUMED_SECRET: "{{ services.auth.exports.nested.secretLeaf }}"
          CONSUMED_PUBLIC: "{{ services.auth.exports.nested.publicLeaf }}"
"#,
    )
    .unwrap();
    cfg.validate().unwrap();
    let wt = WorktreeInfo {
        path: tmp.path().to_string_lossy().into_owned(),
        head: "abc".into(),
        branch: Some("main".into()),
        slug: "main".into(),
        is_main: true,
        is_detached: false,
        is_locked: false,
        is_prunable: false,
        origin: AgentOrigin::Main,
    };
    let mut cmd_values = std::collections::BTreeMap::new();
    cmd_values.insert(
        resolver::env_cmd_scope_service("auth"),
        std::collections::BTreeMap::from([(
            "CMD_SECRET".to_string(),
            "cmd-secret-445566".to_string(),
        )]),
    );
    let resolved = resolver::resolve_deployment(
        &cfg,
        &wt,
        "auth=local,web=local",
        &wt.path,
        &resolver::ResolveOptions {
            env_command_values: cmd_values,
            ..Default::default()
        },
    )
    .unwrap();
    let auth = resolved.services.iter().find(|s| s.id == "auth").unwrap();
    let web = resolved.services.iter().find(|s| s.id == "web").unwrap();

    // Taint propagated through renamed short secret, derived string, envCommand, and cross-service export leaf.
    assert!(auth.tainted_env_keys.contains("SHORT_PIN"));
    assert!(auth.tainted_env_keys.contains("RENAMED_PIN"));
    assert!(auth.tainted_env_keys.contains("BILLING_KEY"));
    assert!(auth.tainted_env_keys.contains("DERIVED_HEADER"));
    assert!(auth.tainted_env_keys.contains("CMD_SECRET"));
    assert!(web.tainted_env_keys.contains("CONSUMED_SECRET"));

    // Untainted / cleared keys remain clean (zero false positives).
    assert!(!auth.tainted_env_keys.contains("PUBLIC_API_TOKEN"));
    assert!(!auth.tainted_env_keys.contains("PLAIN_PORT"));
    assert!(!auth.tainted_env_keys.contains("DROP_ME"));
    assert!(!auth.tainted_env_keys.contains("OVERWRITTEN_CLEAN"));
    assert!(!auth.tainted_env_keys.contains("OPTIONAL_FALLBACK"));
    // RFC 7396 `null` patch cleared the only tainted leaf in `BUNDLE`!
    assert!(!auth.tainted_env_keys.contains("BUNDLE"));
    assert!(!web.tainted_env_keys.contains("CONSUMED_PUBLIC"));

    let auth_redacted = resolved
        .sensitive
        .redact_env(&auth.env, &auth.tainted_env_keys, false);
    assert_eq!(auth_redacted["RENAMED_PIN"], runtree_protocol::REDACTED);
    assert_eq!(auth_redacted["CMD_SECRET"], runtree_protocol::REDACTED);
    assert_eq!(auth_redacted["PUBLIC_API_TOKEN"], "unmarked-public-value");
    assert_eq!(auth_redacted["BUNDLE"], r#"{"host":"127.0.0.1"}"#);

    let web_redacted = resolved
        .sensitive
        .redact_env(&web.env, &web.tainted_env_keys, false);
    assert_eq!(web_redacted["CONSUMED_SECRET"], runtree_protocol::REDACTED);
    assert_eq!(web_redacted["CONSUMED_PUBLIC"], "hello");
}

#[test]
fn taint_fixes_merge_patch_arrays_computed_keys_exports_tasks_overrides_and_probes() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    fs::write(
            root.join(".env.secrets"),
            "SECRET_BLOB={\"apiKey\":\"blob-secret-99\",\"keep\":1}\nOVERRIDDEN_PIN=9876\nSHORT_PIN=4321\n",
        )
        .unwrap();
    let yaml = r#"
version: 1
project: taintcheck
services:
  api:
    environments:
      local:
        command: "./api"
        route:
          portVar: OVERRIDDEN_PIN
        envFiles:
          - path: ".env.secrets"
            secret: true
        secrets: [PIN_NUM, FALLBACK_PIN]
        env:
          FALLBACK_PIN: "{{ services.absent?.exports.pin ?? '9876' }}"
          PUBLIC_ORIGIN_COPY: "{{ origin }}"
        envJson:
          PIN_NUM: 9876
          MIXED_ARR:
            - "http://public.example.test"
            - "{{ env.SHORT_PIN }}"
          KEY_OBJ:
            "key-{{ env.SHORT_PIN }}": "https://clean-value.example.test"
        envJsonPatch:
          SECRET_BLOB:
            apiUrl: "{{ origin }}"
        exports:
          shortPin: "{{ env.SHORT_PIN }}"
          "auth.cfg":
            token: "{{ env.SHORT_PIN }}"
          mixedArr:
            - "https://public-export.example.test"
            - "{{ env.SHORT_PIN }}"
          dynMap:
            "dyn-{{ env.SHORT_PIN }}": "https://clean-export-val.example.test"
        links:
          admin:
            url: "https://admin.example.test/login"
            label: "Login {{ env.SHORT_PIN }}"
            query:
              pin: "{{ env.SHORT_PIN }}"
        ready:
          http: "{{ origin }}/health"
          headers:
            Authorization: "Bearer {{ env.SHORT_PIN }}"
        verify:
          check-auth:
            http: "{{ origin }}/check"
            headers:
              X-Auth: "Token-{{ env.SHORT_PIN }}"
  absent:
    environments:
      local:
        exports:
          pin: "never-selected"
  consumer:
    environments:
      local:
        command: "./consumer"
        dependsOn: [api]
        env:
          FLAT_DOTTED_SECRET: "{{ services.api.exports.auth.cfg.token }}"
          CLEAN_EXPORT: "{{ services.api.exports.mixedArr.0 }}"
tasks:
  use-export:
    envFrom: api
    secrets: [PUBLIC_ORIGIN_COPY]
    command: "./task"
    env:
      TASK_PIN: "{{ services.api.exports.shortPin }}"
      TASK_HEADER: "Bearer {{ services.api.exports.shortPin }}"
"#;
    fs::write(root.join("runtree.yaml"), yaml).unwrap();
    let cfg: runtree_protocol::RuntreeConfig = serde_yaml_ng::from_str(yaml).unwrap();
    cfg.validate().unwrap();
    let wt = WorktreeInfo {
        path: root.to_string_lossy().into(),
        head: "abc".into(),
        branch: Some("main".into()),
        slug: "main".into(),
        is_main: true,
        is_detached: false,
        is_locked: false,
        is_prunable: false,
        origin: AgentOrigin::Main,
    };
    let mut trace = resolver::EnvironmentTrace::default();
    let resolved = resolver::resolve_inputs(
        &cfg,
        &wt,
        "api=local,consumer=local",
        &wt.path,
        &resolver::ResolveOptions::default(),
        None,
        Some(&mut trace),
    )
    .unwrap();

    let api = resolved.services.iter().find(|s| s.id == "api").unwrap();
    let consumer = resolved
        .services
        .iter()
        .find(|s| s.id == "consumer")
        .unwrap();

    // 1. `envJsonPatch` inserting public `{{ origin }}` into a `.env.secrets` blob does NOT poison `sensitive`.
    let api_origin = api.origin_url().unwrap();
    assert_eq!(resolved.sensitive.redact(&api_origin), api_origin);
    assert!(
        !resolved
            .sensitive
            .redact("blob-secret-99")
            .contains("blob-secret-99")
    );

    // 2. Arrays and computed keys do NOT poison sibling clean strings / clean values,
    //    while computed export keys themselves ARE recorded.
    assert_eq!(
        resolved.sensitive.redact("http://public.example.test"),
        "http://public.example.test"
    );
    assert_eq!(
        resolved
            .sensitive
            .redact("https://clean-value.example.test"),
        "https://clean-value.example.test"
    );
    assert_eq!(
        resolved
            .sensitive
            .redact("https://public-export.example.test"),
        "https://public-export.example.test"
    );
    assert_eq!(
        resolved
            .sensitive
            .redact("https://clean-export-val.example.test"),
        "https://clean-export-val.example.test"
    );
    assert_eq!(
        resolved.sensitive.redact("dyn-4321"),
        runtree_protocol::REDACTED
    );

    // 3. Flat dotted export key (`auth.cfg.token`) propagates taint; clean array item does not.
    assert!(consumer.tainted_env_keys.contains("FLAT_DOTTED_SECRET"));
    assert!(!consumer.tainted_env_keys.contains("CLEAN_EXPORT"));

    // 4. `launch_overrides` preserves configured taint (and redacts `runtime_notes`), clears effective taint.
    assert!(api.tainted_env_keys.contains("OVERRIDDEN_PIN"));
    assert!(
        !api.effective_tainted_env_keys(false)
            .contains("OVERRIDDEN_PIN")
    );
    assert!(
        api.effective_tainted_env_keys(true)
            .contains("OVERRIDDEN_PIN")
    );
    assert!(
        !api.runtime_notes.join("\n").contains("9876"),
        "short secret leaked in runtime_notes: {:?}",
        api.runtime_notes
    );

    // 5. Derived probe headers & detailed link short query/label secrets are recorded.
    assert_eq!(
        resolved.sensitive.redact("Bearer 4321"),
        runtree_protocol::REDACTED
    );
    assert_eq!(
        resolved.sensitive.redact("Token-4321"),
        runtree_protocol::REDACTED
    );
    assert_eq!(
        resolved.sensitive.redact("Login 4321"),
        runtree_protocol::REDACTED
    );
    let admin_link = resolved.links.iter().find(|l| l.id == "admin").unwrap();
    let redacted_links = resolved
        .sensitive
        .redact_links(std::slice::from_ref(admin_link));
    assert!(
        !redacted_links[0].url.contains("4321"),
        "{:?}",
        redacted_links[0]
    );
    assert!(
        !redacted_links[0].label.contains("4321"),
        "{:?}",
        redacted_links[0]
    );

    // 6. Short `coalesce` fallback literal is redacted in `EnvironmentTrace`.
    let fallback_src = trace
        .compact_source("api", "FALLBACK_PIN", &resolved.sensitive)
        .unwrap();
    assert!(
        !fallback_src.contains("9876"),
        "short fallback leaked: {fallback_src}"
    );

    // 7. Short tainted export propagates into `resolve_task` AND `task.secrets` taints inherited `envFrom` vars.
    let task = resolver::resolve_task(&cfg, &resolved, "use-export").unwrap();
    assert!(task.tainted_env_keys.contains("TASK_PIN"));
    assert!(task.tainted_env_keys.contains("TASK_HEADER"));
    assert!(task.tainted_env_keys.contains("PUBLIC_ORIGIN_COPY"));
    assert_eq!(
        task.sensitive.redact("Bearer 4321"),
        runtree_protocol::REDACTED
    );

    // 8. `ExportTaint::redact_value` redacts short tainted exports regardless of length.
    let mut pin_val = api.exports["shortPin"].clone();
    api.export_taint["shortPin"].redact_value(&mut pin_val, &resolved.sensitive);
    assert_eq!(pin_val, serde_json::json!(runtree_protocol::REDACTED));

    // 9. `inspect config` redacts numeric literals under `secrets:`.
    let home = TempDir::new().unwrap();
    let loaded =
        paths::with_test_home(home.path(), || config::load_config(root, root, None)).unwrap();
    let view = loaded
        .effective_config_view(Some("api"), Some("local"))
        .unwrap();
    assert_eq!(view["envJson"]["PIN_NUM"], runtree_protocol::REDACTED);
}

#[test]
fn mixed_taint_json_no_poisoning_short_command_secret_and_task_env_from_secrets() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    std::fs::write(
        root.join(".env.sec"),
        "SECRET_TOKEN=tok-very-secret-42\nSHORT_TOK=s3cr\n",
    )
    .unwrap();

    let cfg: runtree_protocol::RuntreeConfig = serde_yaml_ng::from_str(
        r#"
version: 1
project: taint-audit
routing:
  enabled: false
tasks:
  migrate:
    envFrom: auth
    command: "./run-migrate --key {{ env.SHORT_TOK }}"
    envJsonPatch:
      BUNDLE:
        extraPublic: "http://127.0.0.1:9191/public-path"
services:
  auth:
    environments:
      local:
        command: "./serve-auth --tok={{ env.SHORT_TOK }}"
        envFiles:
          - path: .env.sec
            secret: true
        secrets: ["API_SECRET", "mapSecret"]
        envJson:
          BUNDLE:
            publicUrl: "http://127.0.0.1:4010/health"
            token: "{{ env.SECRET_TOKEN }}"
        exports:
          cfg:
            publicUrl: "http://127.0.0.1:4010/health"
            token: "{{ env.SECRET_TOKEN }}"
          mapSecret:
            publicKeyName: "{{ env.SECRET_TOKEN }}"
  web:
    environments:
      local:
        command: "./serve-web"
        dependsOn: [auth]
        env:
          AUTH_CFG: "{{ services.auth.exports.cfg }}"
          AUTH_CFG_COPY: "${AUTH_CFG}"
          AUTH_URL: "{{ services.auth.exports.cfg.publicUrl }}"
"#,
    )
    .unwrap();
    cfg.validate().unwrap();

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
    let resolved = resolver::resolve_deployment(
        &cfg,
        &wt,
        "auth=local,web=local",
        &root.to_string_lossy(),
        &resolver::ResolveOptions::default(),
    )
    .unwrap();

    // 1. Public sibling URL inside mixed-taint JSON exports/envJson MUST NOT be poisoned globally!
    assert_eq!(
        resolved.sensitive.redact("http://127.0.0.1:4010/health"),
        "http://127.0.0.1:4010/health"
    );
    // 2. Actual secret leaf IS redacted.
    assert_eq!(
        resolved.sensitive.redact("tok-very-secret-42"),
        runtree_protocol::REDACTED
    );
    // 3. Computed key name inside `secrets:`-declared map is NOT falsely tainted.
    assert_eq!(resolved.sensitive.redact("publicKeyName"), "publicKeyName");
    // 4. Short secret interpolated into `command` IS redacted (via `interpolate_probe_string`).
    let auth_svc = resolved.services.iter().find(|s| s.id == "auth").unwrap();
    assert!(
        !resolved
            .sensitive
            .redact(&auth_svc.command)
            .contains("s3cr"),
        "short secret leaked in auth.command"
    );
    // 5. Task with `envFrom: auth` inherits `secret_patterns` (`API_SECRET`) for `--set` overrides
    //    and preserves clean sibling URLs across `envJsonPatch`.
    let mut overrides = std::collections::BTreeMap::new();
    overrides.insert("API_SECRET".to_string(), "override-secret-777".to_string());
    let task =
        resolver::resolve_task_with_overrides(&cfg, &resolved, "migrate", &overrides).unwrap();
    assert!(task.tainted_env_keys.contains("API_SECRET"));
    assert_eq!(
        task.sensitive.redact("override-secret-777"),
        runtree_protocol::REDACTED
    );
    assert_eq!(
        task.sensitive.redact("http://127.0.0.1:4010/health"),
        "http://127.0.0.1:4010/health"
    );
    assert_eq!(
        task.sensitive.redact("http://127.0.0.1:9191/public-path"),
        "http://127.0.0.1:9191/public-path"
    );
    assert!(
        !task.sensitive.redact(&task.command).contains("s3cr"),
        "short secret leaked in task.command"
    );

    // 6. Skill rendering matrix: (false, false) and (true, true) + disambiguated placeholders.
    let bare_guide = skill::render_operating_instructions(&cfg);
    assert!(!bare_guide.contains("runtree traffic"));
    assert!(!bare_guide.contains("onDemandLogs"));

    let both_cfg: runtree_protocol::RuntreeConfig = serde_yaml_ng::from_str(
        r#"
version: 1
project: both-guide
routing:
  enabled: true
services:
  web:
    environments:
      local:
        command: ./web
        route: true
  api:
    environments:
      remote:
        url: https://api.example.test
        logs: ./fetch-logs
"#,
    )
    .unwrap();
    let both_guide = skill::render_operating_instructions(&both_cfg);
    assert!(both_guide.contains("runtree traffic --id ID --errors --text"));
    assert!(both_guide.contains("--request-id REQ_ID --id ID --text"));
    assert!(both_guide.contains("onDemandLogs"));
    assert!(both_guide.contains("runtree logs SERVICE --id ID --since 5m --text"));
}

#[test]
fn single_pass_interpolation_blocks_second_order_injection_and_caps_expansion_and_json_depth() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();

    // 1. Untrusted runtime values (git branch name, env values, exports) must NEVER be re-scanned
    //    for `${VAR}` or `{{ ... }}`, while authored defaults (`${VAR:-{{ worktree.slug }}}`) still work.
    let yaml = r#"
version: 1
project: sec-interp
services:
  provider:
    environments:
      local:
        exports:
          secretVal: "top-secret-token-value"
          untrustedBranch: "{{ worktree.branch }}"
  app:
    environments:
      local:
        command: "./app"
        dependsOn: [provider]
        env:
          SECRET_HOST_VAL: "should-not-leak-via-branch"
          FROM_BRANCH: "{{ worktree.branch }}"
          FROM_EXPORT: "{{ services.provider.exports.untrustedBranch }}"
          FROM_COALESCE_RUNTIME: "{{ services.provider?.exports.untrustedBranch ?? 'fallback' }}"
          FROM_COALESCE_LITERAL: "{{ services.absent?.origin ?? '${FALLBACK_VAL:-lit-ok}' }}"
          FROM_AUTHORED_DEFAULT: "${UNSET_VAR:-{{ worktree.slug }}}"
          ESCAPED_LITERAL: "$${SECRET_HOST_VAL}"
  absent:
    environments:
      local:
        exports:
          x: "y"
"#;
    let cfg: runtree_protocol::RuntreeConfig = serde_yaml_ng::from_str(yaml).unwrap();
    cfg.validate().unwrap();
    let hostile_branch = "feat/${SECRET_HOST_VAL}-{{ services.provider.exports.secretVal }}";
    let wt = WorktreeInfo {
        path: root.to_string_lossy().into(),
        head: "abc".into(),
        branch: Some(hostile_branch.into()),
        slug: "feat-safe".into(),
        is_main: true,
        is_detached: false,
        is_locked: false,
        is_prunable: false,
        origin: AgentOrigin::Main,
    };
    let resolved = resolver::resolve_inputs(
        &cfg,
        &wt,
        "provider=local,app=local",
        &wt.path,
        &resolver::ResolveOptions::default(),
        None,
        None,
    )
    .unwrap();
    let app = resolved.services.iter().find(|s| s.id == "app").unwrap();
    assert_eq!(app.env["FROM_BRANCH"], hostile_branch);
    assert_eq!(app.env["FROM_EXPORT"], hostile_branch);
    assert_eq!(app.env["FROM_COALESCE_RUNTIME"], hostile_branch);
    assert_eq!(app.env["FROM_COALESCE_LITERAL"], "lit-ok");
    assert_eq!(app.env["FROM_AUTHORED_DEFAULT"], "feat-safe");
    assert_eq!(app.env["ESCAPED_LITERAL"], "${SECRET_HOST_VAL}");

    // 2. Exponential ("billion laughs") string expansion must hit TEMPLATE_EXPANSION_LIMIT cleanly.
    let mut bomb_yaml = String::from(
        "version: 1\nproject: bomb\nservices:\n  s0:\n    environments:\n      local:\n        exports:\n          v: \"",
    );
    bomb_yaml.push_str(&"A".repeat(1024));
    bomb_yaml.push_str("\"\n");
    for i in 1..=12 {
        let prev = i - 1;
        bomb_yaml.push_str(&format!(
            "  s{i}:\n    environments:\n      local:\n        exports:\n          v: \"{{{{ services.s{prev}.exports.v }}}}{{{{ services.s{prev}.exports.v }}}}\"\n"
        ));
    }
    let bomb_cfg: runtree_protocol::RuntreeConfig = serde_yaml_ng::from_str(&bomb_yaml).unwrap();
    let sel = (0..=12)
        .map(|i| format!("s{i}=local"))
        .collect::<Vec<_>>()
        .join(",");
    let err = resolver::resolve_inputs(
        &bomb_cfg,
        &wt,
        &sel,
        &wt.path,
        &resolver::ResolveOptions::default(),
        None,
        None,
    )
    .unwrap_err();
    assert_eq!(err.code, "TEMPLATE_EXPANSION_LIMIT", "err: {err:?}");

    // 3. Chained deep JSON exports exceeding MAX_COMPOSED_JSON_DEPTH (64) must fail cleanly instead
    //    of causing stack overflow on render or drop.
    let mut deep_yaml = String::from(
        "version: 1\nproject: deepjson\nservices:\n  d0:\n    environments:\n      local:\n        exports:\n          v:\n            a:\n              b:\n                c: \"leaf\"\n",
    );
    for i in 1..=25 {
        let prev = i - 1;
        deep_yaml.push_str(&format!(
            "  d{i}:\n    environments:\n      local:\n        exports:\n          v:\n            n1:\n              n2:\n                n3: \"{{{{ services.d{prev}.exports.v }}}}\"\n"
        ));
    }
    let deep_cfg: runtree_protocol::RuntreeConfig = serde_yaml_ng::from_str(&deep_yaml).unwrap();
    let deep_sel = (0..=25)
        .map(|i| format!("d{i}=local"))
        .collect::<Vec<_>>()
        .join(",");
    let err = resolver::resolve_inputs(
        &deep_cfg,
        &wt,
        &deep_sel,
        &wt.path,
        &resolver::ResolveOptions::default(),
        None,
        None,
    )
    .unwrap_err();
    assert_eq!(err.code, "CONFIG_INVALID", "err: {err:?}");
    assert!(
        err.message.contains("maximum nesting depth"),
        "err: {err:?}"
    );
}

#[test]
fn standalone_shell_var_with_template_default_preserves_mixed_json_taint() {
    let tmp = tempfile::tempdir().unwrap();
    let wt = runtree_protocol::WorktreeInfo {
        path: tmp.path().to_string_lossy().into_owned(),
        head: "abc".into(),
        branch: Some("main".into()),
        slug: "main".into(),
        is_main: true,
        is_detached: false,
        is_locked: false,
        is_prunable: false,
        origin: runtree_protocol::AgentOrigin::Main,
    };
    let cfg: runtree_protocol::RuntreeConfig = serde_yaml_ng::from_str(
        r#"
version: 1
project: mixed-shell-default
services:
  api:
    environments:
      local:
        url: "https://api.example.test"
        secrets: [RAW_SECRET]
        env:
          RAW_SECRET: "canary-secret-999"
        exports:
          mixed:
            publicUrl: "https://public-sibling.example.test"
            secret: "{{ env.RAW_SECRET }}"
  consumer:
    environments:
      local:
        command: "./consume"
        env:
          MIXED_CFG: "{{ services.api.exports.mixed }}"
          Z_COPY_CFG: "${MIXED_CFG:-{{ services.api.url }}}"
"#,
    )
    .unwrap();
    cfg.validate().unwrap();
    let resolved = resolver::resolve_inputs(
        &cfg,
        &wt,
        "api=local,consumer=local",
        &wt.path,
        &resolver::ResolveOptions::default(),
        None,
        None,
    )
    .unwrap();
    let consumer = resolved
        .services
        .iter()
        .find(|s| s.id == "consumer")
        .unwrap();
    assert!(
        consumer.env["Z_COPY_CFG"].contains("https://public-sibling.example.test"),
        "expected Z_COPY_CFG to inherit MIXED_CFG: {}",
        consumer.env["Z_COPY_CFG"]
    );
    assert!(
        consumer.tainted_env_keys.contains("Z_COPY_CFG"),
        "Z_COPY_CFG must remain tainted"
    );
    // Mixed-JSON taint must NOT poison the entire JSON value or its public sibling globally.
    assert_eq!(
        resolved
            .sensitive
            .redact("https://public-sibling.example.test"),
        "https://public-sibling.example.test"
    );
    // Secret leaf MUST still be redacted.
    assert_eq!(
        resolved.sensitive.redact("canary-secret-999"),
        runtree_protocol::REDACTED
    );
}
