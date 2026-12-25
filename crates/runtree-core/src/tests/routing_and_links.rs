use crate::*;
use runtree_protocol::{AgentOrigin, WorktreeInfo};
use std::fs;
use tempfile::TempDir;

#[test]
fn resolves_selected_dependencies_and_namespaces_links() {
    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join(".env"), "PORT=3000\nAPP_SECRET=topsecret\n").unwrap();
    fs::write(
        dir.path().join("runtree.yaml"),
        r#"
version: 1
project: sample
services:
  db:
    environments:
      local:
        envFiles: [".env"]
        command: echo db
        scope: repository
        links:
          tableplus:
            url: "postgresql://127.0.0.1:5432/db"
            app: TablePlus
  redis:
    environments:
      local:
        envFiles: [".env"]
        command: echo redis
        scope: repository
        links:
          tableplus:
            url: "redis://127.0.0.1:6379"
            app: TablePlus
  api:
    environments:
      local:
        envFiles: [".env"]
        dir: apps/api
        command: uvicorn main:app
        dependsOn: [db, redis]
        route:
          subdomain: api
        env:
          WEB_ORIGIN: "{{ services.web.url }}"
      staging:
        confirm: true
        dir: apps/api
        command: uvicorn main:app

        route:
          subdomain: api
        env:
          WEB_ORIGIN: "{{ services.web.url }}"
  web:
    environments:
      local:
        envFiles: [".env"]
        dir: apps/web
        command: vite
        dependsOn: [api]
        route: true
        env:
          VITE_API: "{{ services.api.url }}"
      staging:
        confirm: true
        dir: apps/web
        command: vite
        dependsOn: [api]
        route: true
        env:
          VITE_API: "{{ services.api.url }}"
presets:
  local:
    db: local
    redis: local
    api: local
    web: local
  staging:
    api: staging
    web: staging
defaultPreset: local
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
        branch: Some("feat/ui".into()),
        slug: "feat-ui".into(),
        is_main: false,
        is_detached: false,
        is_locked: false,
        is_prunable: false,
        origin: AgentOrigin::Git,
    };

    let local_dep = resolver::resolve_deployment(
        &loaded.config,
        &wt,
        "local",
        &wt.path,
        &resolver::ResolveOptions::default(),
    )
    .unwrap();

    // Check topological order: db/redis before api before web
    let ids: Vec<&str> = local_dep.services.iter().map(|s| s.id.as_str()).collect();
    let api_pos = ids.iter().position(|x| *x == "api").unwrap();
    let web_pos = ids.iter().position(|x| *x == "web").unwrap();
    assert!(api_pos < web_pos);

    let web = local_dep.services.iter().find(|s| s.id == "web").unwrap();
    assert_eq!(
        web.route.as_ref().unwrap().url,
        format!(
            "http://{}.feat-ui.sample.localhost:1356",
            local_dep.deployment_id
        )
    );
    assert_eq!(
        web.env.get("VITE_API").unwrap(),
        &format!(
            "http://{}.feat-ui.api.sample.localhost:1356",
            local_dep.deployment_id
        )
    );
    assert!(!web.runtime_notes.is_empty());

    // Colliding `tableplus` links should auto-namespace & emit warning
    assert!(!local_dep.link_warnings.is_empty());
    assert!(local_dep.links.iter().any(|l| l.id == "db.tableplus"));
    assert!(local_dep.links.iter().any(|l| l.id == "redis.tableplus"));

    // The staging API declares no dependencies on the local stores.
    let staging_dep = resolver::resolve_deployment(
        &loaded.config,
        &wt,
        "staging",
        &wt.path,
        &resolver::ResolveOptions::default(),
    )
    .unwrap();
    let stg_api = staging_dep.services.iter().find(|s| s.id == "api").unwrap();
    assert!(stg_api.depends_on.is_empty());
    assert_eq!(
        stg_api.route.as_ref().unwrap().hostname,
        format!("{}.feat-ui.api.sample.localhost", staging_dep.deployment_id)
    );
}

#[test]
fn merges_link_query_params_and_tracks_missing_env_files() {
    let dir = TempDir::new().unwrap();
    fs::write(
            dir.path().join(".env"),
            "DATABASE_URL=postgresql://pg:pg@127.0.0.1:5432/app?schema=public\nREDIS_URL=redis://127.0.0.1:6379\n",
        )
        .unwrap();
    fs::write(
        dir.path().join("runtree.yaml"),
        r#"
version: 1
project: qtest
services:
  db:
    environments:
      local:
        command: echo db
        scope: repository
        env: {color: "2E8B57"}
        envFiles: [".env", ".env.missing.env", .env.missing.svc]
        links:
          pg:
            url: "{{ env.DATABASE_URL }}"
            app: TablePlus
            query:
              statusColor: "{{ env.color }}"
              environment: "{{ environment }}"
          redis:
            url: "{{ env.REDIS_URL }}"
            app: TablePlus
            query:
              statusColor: "{{ env.color }}"
presets:
  local:
    db: local
defaultPreset: local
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
        &loaded.config,
        &wt,
        "local",
        &wt.path,
        &resolver::ResolveOptions::default(),
    )
    .unwrap();

    let pg = dep.links.iter().find(|l| l.id == "pg").unwrap();
    assert_eq!(
        pg.url,
        "postgresql://pg:pg@127.0.0.1:5432/app?schema=public&environment=local&statusColor=2E8B57"
    );
    let redis = dep.links.iter().find(|l| l.id == "redis").unwrap();
    assert_eq!(redis.url, "redis://127.0.0.1:6379?statusColor=2E8B57");
    assert!(dep.missing_env_files.is_empty());
    assert_eq!(
        dep.services[0].missing_env_files,
        vec![
            ".env.missing.env".to_string(),
            ".env.missing.svc".to_string()
        ]
    );
}

#[test]
fn validates_opener_uri_allowlist() {
    assert!(opener::validate_link_url("http://myapp.localhost:1356").is_ok());
    assert!(opener::validate_link_url("postgresql://127.0.0.1:5432/app").is_err());
    assert!(opener::validate_link_url("file:///etc/passwd").is_err());
    assert!(opener::validate_link_url("javascript:alert(1)").is_err());
}

#[test]
fn only_personal_layers_authorize_custom_link_schemes() {
    let repo = TempDir::new().unwrap();
    let home = TempDir::new().unwrap();
    let repo_file = repo.path().join("runtree.yaml");
    // Committed repo config must reject `open:` outright as CONFIG_INVALID.
    fs::write(
        &repo_file,
        r#"
version: 1
project: links
open: { trustedSchemes: [committed] }
services:
  worker:
    environments:
      local:
        command: sleep
presets:
  local:
    worker: local
defaultPreset: local
"#,
    )
    .unwrap();
    paths::with_test_home(home.path(), || {
        assert_eq!(
            config::load_config(repo.path(), repo.path(), None)
                .unwrap_err()
                .code,
            "CONFIG_INVALID"
        );
    });

    // Valid committed repo config without `open:` plus ignored in-checkout `runtree.local.yaml`.
    fs::write(
        &repo_file,
        r#"
version: 1
project: links
services:
  worker:
    environments:
      local:
        command: sleep
presets:
  local:
    worker: local
defaultPreset: local
"#,
    )
    .unwrap();
    fs::write(
        repo.path().join("runtree.local.yaml"),
        "open: { trustedSchemes: [local] }",
    )
    .unwrap();
    paths::with_test_home(home.path(), || {
        let load = || config::load_config(repo.path(), repo.path(), None);
        let check = |url: &str| {
            let loaded = load().unwrap();
            opener::open_link_with_preferences(url, Some("none"), loaded.config.open.as_ref())
        };
        assert!(check("committed://target").is_err());
        assert!(check("local://target").is_err());
        let project = paths::personal_config_path(repo.path()).unwrap();
        fs::create_dir_all(project.parent().unwrap()).unwrap();
        fs::write(
            &project,
            "configMode: merge\nopen: { trustedSchemes: [my+tool] }",
        )
        .unwrap();
        assert!(check("my+tool://target").is_ok());
        assert!(check("my+tool://bad target").is_err());
        fs::write(
            &project,
            "configMode: merge\nopen: { trustedSchemes: [File] }",
        )
        .unwrap();
        assert_eq!(load().unwrap_err().code, "CONFIG_INVALID");
        fs::write(&project, "open: { trustedSchemes: [my+tool] }").unwrap();
        assert!(check("my+tool://target").is_err());
    });
    let inside = repo.path().join("state");
    paths::with_test_home(&inside, || {
        let project = paths::personal_config_path(repo.path()).unwrap();
        fs::create_dir_all(project.parent().unwrap()).unwrap();
        fs::write(
            project,
            r#"
configMode: merge
open:
  trustedSchemes: [editor]
  schemes:
    https: EvilBrowser
  apps:
    Client: EvilClient
"#,
        )
        .unwrap();
        let loaded = config::load_config(repo.path(), repo.path(), None).unwrap();
        assert!(
            loaded.config.open.is_none(),
            "in-checkout personal `open` must be ignored completely, got {:?}",
            loaded.config.open
        );
        assert!(
            loaded
                .user_config_warnings
                .iter()
                .any(|w| w.contains("Ignored `open` settings")),
            "expected warning for ignored in-checkout `open`, got {:?}",
            loaded.user_config_warnings
        );
    });
}

#[test]
fn only_personal_layers_authorize_linux_link_apps() {
    let repo = TempDir::new().unwrap();
    let home = TempDir::new().unwrap();
    fs::write(
        repo.path().join("runtree.yaml"),
        r#"
version: 1
project: link-apps
services:
  worker:
    environments:
      local:
        command: sleep
"#,
    )
    .unwrap();
    paths::with_test_home(home.path(), || {
        let personal = paths::personal_config_path(repo.path()).unwrap();
        fs::create_dir_all(personal.parent().unwrap()).unwrap();
        fs::write(
            &personal,
            r#"
configMode: merge
open:
  schemes:
    custom-scheme: custom-viewer
  apps:
    ExternalClient: personal-viewer
"#,
        )
        .unwrap();
        let loaded = config::load_config(repo.path(), repo.path(), None).unwrap();
        let open = loaded.config.open.as_ref().unwrap();
        assert_eq!(
            open.schemes.get("custom-scheme").map(String::as_str),
            Some("custom-viewer")
        );
        assert_eq!(
            open.apps.get("ExternalClient").map(String::as_str),
            Some("personal-viewer")
        );
    });
}

#[test]
fn resolves_loopback_ports_internal_urls_and_route_paths() {
    let dir = TempDir::new().unwrap();
    fs::write(
        dir.path().join("runtree.yaml"),
        r#"
version: 1
project: zeroapp
services:
  backend:
    environments:
      local:
        command: echo backend
        route:
          paths: ["/api/", "/socket.io", "/api"]
        ports: [metrics]
        ready: { http: "{{ internalUrl }}/health" }
  frontend:
    environments:
      local:
        command: echo frontend
        dependsOn: [backend]
        route: true
        env:
          API_INTERNAL: "{{ services.backend.internalUrl }}"
          API_PORT: "{{ services.backend.port }}"
          SELF_PORT: "{{ port }}"
          SELF_INTERNAL: "{{ internalUrl }}"
        envJson:
          ENDPOINTS: { nested: {} }
        envJsonPatch:
          ENDPOINTS: { nested: { metrics: "{{ services.backend.ports.metrics }}" } }
        links:
          dashboard: "http://localhost:{{ services.backend.ports.metrics }}/dashboard"
tasks:
  show:
    command: "echo {{ services.backend.port }} {{ services.backend.ports.metrics }}"
presets:
  local:
    backend: local
    frontend: local
defaultPreset: local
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

    // Dry-run without pre-allocated ports uses clean placeholders and normalizes paths
    let dry = resolver::resolve_deployment(
        &loaded.config,
        &wt,
        "local",
        &wt.path,
        &resolver::ResolveOptions::default(),
    )
    .unwrap();
    let dry_be = dry.services.iter().find(|s| s.id == "backend").unwrap();
    let dry_fe = dry.services.iter().find(|s| s.id == "frontend").unwrap();
    assert_eq!(
        dry_be.route.as_ref().unwrap().paths,
        vec!["/api".to_string(), "/socket.io".to_string()]
    );
    assert_eq!(
        dry_be.route.as_ref().unwrap().hostname,
        dry_fe.route.as_ref().unwrap().hostname
    );
    assert_eq!(
        dry_fe.env.get("API_INTERNAL").unwrap(),
        "http://127.0.0.1:<backend-port>"
    );
    assert_eq!(dry_fe.env.get("API_PORT").unwrap(), "<backend-port>");
    assert_eq!(dry_fe.env["SELF_PORT"], "<frontend-port>");
    assert_eq!(
        dry_be.ready.as_ref().unwrap().http.as_deref(),
        Some("http://127.0.0.1:<backend-port>/health")
    );
    assert!(dry_fe.env["ENDPOINTS"].contains("<backend-metrics-port>"));
    assert!(
        dry_fe
            .links
            .iter()
            .any(|l| l.url.contains("<backend-metrics-port>"))
    );
    let task = resolver::resolve_task(&loaded.config, &dry, "show").unwrap();
    assert_eq!(task.command, "echo <backend-port> <backend-metrics-port>");
    assert!(resolver::contains_unallocated_port(
        "https://x:<backend-metrics-port>/"
    ));
    assert!(resolver::contains_unallocated_port(
        "https://x:<allocated-port>/"
    ));
    assert!(!resolver::contains_unallocated_port(
        "https://x:1234/a-port"
    ));

    // Live start with pre-allocated ports resolves concrete loopback URLs and env vars
    let mut alloc = std::collections::BTreeMap::new();
    alloc.insert("backend".to_string(), 4110);
    alloc.insert("frontend".to_string(), 4111);
    let live = resolver::resolve_deployment(
        &loaded.config,
        &wt,
        "local",
        &wt.path,
        &resolver::ResolveOptions {
            allocated_ports: alloc,
            ..Default::default()
        },
    )
    .unwrap();
    let live_fe = live.services.iter().find(|s| s.id == "frontend").unwrap();
    assert_eq!(live_fe.env.get("API_PORT").unwrap(), "4110");
    assert_eq!(
        live_fe.env.get("API_INTERNAL").unwrap(),
        "http://127.0.0.1:4110"
    );
    assert_eq!(live_fe.env.get("SELF_PORT").unwrap(), "4111");
    assert_eq!(
        live_fe.env.get("SELF_INTERNAL").unwrap(),
        "http://127.0.0.1:4111"
    );
    assert_eq!(live_fe.env.get("RUNTREE_PORT_BACKEND").unwrap(), "4110");
    assert_eq!(
        live_fe.env.get("RUNTREE_INTERNAL_URL_BACKEND").unwrap(),
        "http://127.0.0.1:4110"
    );
}

#[test]
fn only_explicit_settings_can_expose_the_proxy() {
    let env = |name: &str| match name {
        "CODESPACE_NAME" | "E2B_SANDBOX_ID" | "DEVCONTAINER" => Some("example".into()),
        _ => None,
    };
    let local = runtime::detect_runtime_environment_from(env, true, None, None, None);
    assert_eq!(local.effective_bind, "127.0.0.1");
    assert!(local.public_url.is_none());
    assert!(local.public_domain.is_none());
    assert_eq!(local.public_scheme, "https");
    assert!(!local.is_headless);
    let overrides = |name: &str| match name {
        "RUNTREE_BIND" => Some("127.0.0.1".into()),
        "RUNTREE_PUBLIC_URL" => Some("https://preview.example.com/".into()),
        _ => None,
    };
    let remote = runtime::detect_runtime_environment_from(
        overrides,
        false,
        Some("https://other.example.com"),
        None,
        Some("0.0.0.0"),
    );
    assert_eq!(remote.effective_bind, "127.0.0.1");
    assert_eq!(
        remote.public_url.as_deref(),
        Some("https://preview.example.com")
    );
    assert!(remote.is_headless);
}

#[test]
fn route_link_false_and_path_mounted_auto_link() {
    let dir = TempDir::new().unwrap();
    fs::write(
        dir.path().join("runtree.yaml"),
        r#"
version: 1
project: linkapp
services:
  api:
    environments:
      local:
        command: echo api
        envPassthrough: [AWS_PROFILE, VOLTA_HOME]
        route:
          paths: ["/api", "/socket.io"]
  hidden:
    environments:
      local:
        command: echo hidden
        route:
          paths: ["/internal"]
          link: false
  web:
    environments:
      local:
        command: echo web
        route: true
presets:
  local:
    api: local
    hidden: local
    web: local
defaultPreset: local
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
        &loaded.config,
        &wt,
        "local",
        &wt.path,
        &resolver::ResolveOptions::default(),
    )
    .unwrap();

    // `api` auto-links to its first mounted path (`/api`), NOT frontend `/`
    let api_link = dep.links.iter().find(|l| l.id == "api").unwrap();
    assert_eq!(
        api_link.url,
        format!("http://{}.linkapp.localhost:1356/api", dep.deployment_id)
    );
    // `hidden` opted out via `route.link: false`
    assert!(dep.links.iter().all(|l| l.id != "hidden"));
    // `web` auto-links to root
    let web_link = dep.links.iter().find(|l| l.id == "web").unwrap();
    assert_eq!(
        web_link.url,
        format!("http://{}.linkapp.localhost:1356", dep.deployment_id)
    );
    // Merged `envPassthrough`
    let api_svc = dep.services.iter().find(|s| s.id == "api").unwrap();
    assert_eq!(
        api_svc.env_passthrough,
        vec!["AWS_PROFILE".to_string(), "VOLTA_HOME".to_string()]
    );
}

#[test]
fn service_override_links_supports_empty_clear_and_null_delete() {
    use runtree_protocol::RuntreeConfig;

    let dir = TempDir::new().unwrap();
    let yaml = r#"
version: 1
project: linkoverride
services:
  server:
    environments:
      local:
        command: "echo server"
        route: true
        links:
          db: "postgresql://127.0.0.1:5432/{{ project }}_{{ worktree.dbSlug }}"
          docs: "{{ url }}/docs"
      staging-clear-all:
        links: {}
        command: "echo server"
        route: true
      staging-drop-one:
        command: "echo server"
        route: true
        links:
          extra: "https://staging.example.com/status"
          docs: "{{ url }}/docs"
presets:
  local:
    server: local
  staging-clear-all:
    server: staging-clear-all
  staging-drop-one:
    server: staging-drop-one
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
    let local_ids: Vec<&str> = local.services[0]
        .links
        .iter()
        .map(|l| l.id.as_str())
        .collect();
    assert!(local_ids.contains(&"db") && local_ids.contains(&"docs"));

    // `links: {}` clears all inherited base links (only the auto-registered route link `"server"` remains)
    let cleared = resolver::resolve_deployment(
        &cfg,
        &wt,
        "staging-clear-all",
        &wt.path,
        &resolver::ResolveOptions::default(),
    )
    .unwrap();
    let cleared_ids: Vec<&str> = cleared.services[0]
        .links
        .iter()
        .map(|l| l.id.as_str())
        .collect();
    assert_eq!(
        cleared_ids,
        vec!["server"],
        "expected only auto-registered route link after links: {{}}, got: {cleared_ids:?}"
    );
    assert!(cleared.links.iter().all(|l| l.id != "db" && l.id != "docs"));

    // `links: { db: null, extra: ... }` removes `db`, preserves `docs`, adds `extra`
    let dropped = resolver::resolve_deployment(
        &cfg,
        &wt,
        "staging-drop-one",
        &wt.path,
        &resolver::ResolveOptions::default(),
    )
    .unwrap();
    let ids: Vec<&str> = dropped.services[0]
        .links
        .iter()
        .map(|l| l.id.as_str())
        .collect();
    assert!(
        !ids.contains(&"db"),
        "db should be removed via null: {ids:?}"
    );
    assert!(ids.contains(&"docs"), "docs should be preserved: {ids:?}");
    assert!(ids.contains(&"extra"), "extra should be added: {ids:?}");
}

#[test]
fn portability_linter_tilde_expansion_and_open_preferences_work() {
    let dir = TempDir::new().unwrap();
    let non_portable_yaml = r#"
version: 1
project: portcheck
routing:
  enabled: true
  tld: test
  port: 1356
proxy:
  enabled: true
  caCert: "~/Library/Application Support/com.proxyman/ca.pem"
open:
  apps:
    TablePlus: DBeaver
services:
  api:
    environments:
      local:
        command: "/opt/homebrew/bin/node /Users/alice/dev/server.js"
        env: {CUSTOM_CA: "{{ env.RUNTREE_PROXY_CA_CERT }}"}
        links:
          db:
            app: TablePlus
            url: "postgresql://postgres:pw@127.0.0.1:5432/app"
          cache:
            url: "redis://127.0.0.1:6379/0"
presets:
  local:
    api: local
defaultPreset: local
"#;
    let raw_val: serde_json::Value = serde_yaml_ng::from_str(non_portable_yaml).unwrap();
    let warns = config::lint_committed_config_portability(&raw_val);
    let joined = warns.join("\n");
    assert!(
        joined.contains("routing.tld") && joined.contains("~/.runtree/config.yaml"),
        "expected non-localhost tld warning mentioning machine config, got: {warns:?}"
    );
    assert!(
        joined.contains("/opt/homebrew/bin/node") && joined.contains("/Users/alice"),
        "expected hardcoded path warnings, got: {warns:?}"
    );

    // Clean portable config produces zero portability warnings
    let clean_yaml = r#"
version: 1
project: cleanapp
routing:
  enabled: true
  tld: localhost
  port: 1356
services:
  api:
    environments:
      local:
        command: "node server.js"
presets:
  local:
    api: local
defaultPreset: local
"#;
    let clean_val: serde_json::Value = serde_yaml_ng::from_str(clean_yaml).unwrap();
    assert!(config::lint_committed_config_portability(&clean_val).is_empty());

    // Tilde expansion works for proxy.caCert in resolved env
    let cfg: runtree_protocol::RuntreeConfig = serde_yaml_ng::from_str(non_portable_yaml).unwrap();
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
    let ca = resolved.proxy_ca_cert.as_deref().unwrap_or("");
    assert!(!ca.starts_with("~/"), "expected tilde expanded, got: {ca}");
    assert!(ca.ends_with("Library/Application Support/com.proxyman/ca.pem"));
    assert_eq!(
        resolved.services[0]
            .env
            .get("CUSTOM_CA")
            .map(String::as_str),
        Some(ca)
    );
    for name in ["NODE_EXTRA_CA_CERTS", "SSL_CERT_FILE", "REQUESTS_CA_BUNDLE"] {
        assert!(!resolved.services[0].env.contains_key(name));
    }
    // OpenPreferencesConfig precedence: schemes > apps > repo app, and "none" -> PrintOnly
    let prefs = runtree_protocol::OpenPreferencesConfig {
        trusted_schemes: vec!["redis".into()],
        schemes: std::collections::BTreeMap::from([("redis".into(), "none".into())]),
        apps: std::collections::BTreeMap::from([("TablePlus".into(), "DBeaver".into())]),
    };
    assert_eq!(
        opener::resolve_preferred_app(
            "postgresql://127.0.0.1:5432/db",
            Some("TablePlus"),
            Some(&prefs)
        )
        .as_deref(),
        Some("DBeaver")
    );
    assert_eq!(
        opener::resolve_preferred_app("redis://127.0.0.1:6379/0", Some("TablePlus"), Some(&prefs))
            .as_deref(),
        Some("none")
    );
    assert_eq!(
        opener::open_link_with_preferences("redis://127.0.0.1:6379/0", Some("none"), Some(&prefs))
            .unwrap(),
        opener::OpenOutcome::PrintOnly
    );
}

#[test]
fn direct_mode_routing_origins_explicit_command_and_no_local_ca() {
    use runtree_protocol::{RouteMode, RuntreeConfig};
    use std::collections::BTreeMap;

    let dir = TempDir::new().unwrap();
    let yaml = r#"
version: 1
project: condens
routing:
  mode: direct
  https: true
  host: local.condens.io
services:
  backend:
    environments:
      staging:
        command: "npm start"
        route:
          portVar: PORT
  webapp:
    environments:
      staging:
        command: "vite"
        dependsOn: [backend]
        route:
          path: /app
        env:
          SELF_ORIGIN: "{{ origin }}"
          SELF_WS: "{{ wsOrigin }}"
          SELF_URL: "{{ url }}"
          BACKEND_ORIGIN: "{{ services.backend.origin }}"
          BACKEND_WS: "{{ services.backend.wsOrigin }}"
          BACKEND_INTERNAL: "{{ services.backend.internalUrl }}"
presets:
  staging:
    backend: staging
    webapp: staging
defaultPreset: staging
"#;
    let cfg: RuntreeConfig = serde_yaml_ng::from_str(yaml).unwrap();
    cfg.validate().unwrap();
    let wt = WorktreeInfo {
        path: dir.path().to_string_lossy().to_string(),
        head: "abc".into(),
        branch: Some("develop".into()),
        slug: "develop".into(),
        is_main: true,
        is_detached: false,
        is_locked: false,
        is_prunable: false,
        origin: AgentOrigin::Main,
    };
    let mut live = BTreeMap::new();
    live.insert("backend".into(), 4340);
    live.insert("webapp".into(), 4342);
    let opts = resolver::ResolveOptions {
        allocated_ports: live,
        ..Default::default()
    };
    let dep = resolver::resolve_deployment(&cfg, &wt, "staging", &wt.path, &opts).unwrap();
    let web = dep.services.iter().find(|s| s.id == "webapp").unwrap();
    let route = web.route.as_ref().unwrap();
    assert_eq!(route.mode, RouteMode::Direct);
    assert!(route.https);
    assert_eq!(route.hostname, "local.condens.io");
    assert_eq!(route.bind_host, None);
    assert_eq!(route.origin, "https://local.condens.io:4342");
    assert_eq!(route.ws_origin, "wss://local.condens.io:4342");
    assert_eq!(route.url, "https://local.condens.io:4342/app");
    assert_eq!(
        web.env.get("SELF_ORIGIN").unwrap(),
        "https://local.condens.io:4342"
    );
    assert_eq!(
        web.env.get("SELF_WS").unwrap(),
        "wss://local.condens.io:4342"
    );
    assert_eq!(
        web.env.get("SELF_URL").unwrap(),
        "https://local.condens.io:4342/app"
    );
    assert_eq!(
        web.env.get("BACKEND_ORIGIN").unwrap(),
        "https://local.condens.io:4340"
    );
    assert_eq!(
        web.env.get("BACKEND_WS").unwrap(),
        "wss://local.condens.io:4340"
    );
    assert_eq!(
        web.env.get("BACKEND_INTERNAL").unwrap(),
        "https://127.0.0.1:4340"
    );
    assert_eq!(
        web.env.get("RUNTREE_ORIGIN_WEBAPP").unwrap(),
        "https://local.condens.io:4342"
    );
    assert_eq!(
        web.env.get("RUNTREE_WS_ORIGIN_BACKEND").unwrap(),
        "wss://local.condens.io:4340"
    );
    assert!(
        !web.env.contains_key("NODE_EXTRA_CA_CERTS"),
        "direct-only HTTPS must not inject runtree proxy local CA"
    );

    assert_eq!(web.command, "vite");

    // Per-service direct mode works even when `routing.enabled: false`
    let per_svc_yaml = r#"
version: 1
project: mixed
routing:
  enabled: false
services:
  api:
    environments:
      local:
        command: "node app.js"
        route:
          mode: direct
          protocol: https
          host: api.local.test
presets:
  local:
    api: local
defaultPreset: local
"#;
    let per_svc_cfg: RuntreeConfig = serde_yaml_ng::from_str(per_svc_yaml).unwrap();
    per_svc_cfg.validate().unwrap();
    let mut live2 = BTreeMap::new();
    live2.insert("api".into(), 4500);
    let dep2 = resolver::resolve_deployment(
        &per_svc_cfg,
        &wt,
        "local",
        &wt.path,
        &resolver::ResolveOptions {
            allocated_ports: live2,
            ..Default::default()
        },
    )
    .unwrap();
    let api_route = dep2.services[0].route.as_ref().unwrap();
    assert_eq!(api_route.mode, RouteMode::Direct);
    assert_eq!(api_route.url, "https://api.local.test:4500");

    // Portability linter should NOT complain about custom `routing.tld` when `routing.mode: direct`
    let raw_direct = serde_json::json!({
        "version": 1,
        "project": "condens",
        "routing": { "mode": "direct", "tld": "custom", "host": "local.condens.io" },
        "services": { "web": { "command": "echo hi" } },
        "environments": { "local": { "services": ["web"] } }
    });
    let warnings = config::lint_committed_config_portability(&raw_direct);
    assert!(
        !warnings.iter().any(|w| w.contains("routing.tld")),
        "unexpected routing.tld warning in direct mode: {warnings:?}"
    );
}

#[test]
fn extract_live_allocated_ports_and_filtered_status_resolve_links() {
    use runtree_protocol::{PaneInfo, PaneKind, RuntreeConfig, ServiceScope};
    use std::collections::BTreeMap;

    let dir = TempDir::new().unwrap();
    let yaml = r#"
version: 1
project: liveports
routing:
  enabled: false
services:
  webapp:
    environments:
      local:
        command: "npm run dev -- --port {{ ports.https }}"
        ports: [https]
        links:
          app: "https://local.example.io:{{ ports.https }}/app"
presets:
  local:
    webapp: local
defaultPreset: local
"#;
    let cfg: RuntreeConfig = serde_yaml_ng::from_str(yaml).unwrap();
    let repo_root = dir.path().to_string_lossy().to_string();
    let wt_a = WorktreeInfo {
        path: repo_root.clone(),
        head: "aaa".into(),
        branch: Some("main".into()),
        slug: "main".into(),
        is_main: true,
        is_detached: false,
        is_locked: false,
        is_prunable: false,
        origin: AgentOrigin::Main,
    };
    let wt_b = WorktreeInfo {
        path: format!("{repo_root}-b"),
        head: "bbb".into(),
        branch: Some("feat-b".into()),
        slug: "feat-b".into(),
        is_main: false,
        is_detached: false,
        is_locked: false,
        is_prunable: false,
        origin: AgentOrigin::Git,
    };

    let mut named_ports = BTreeMap::new();
    named_ports.insert("https".into(), 4342u16);
    let pane = PaneInfo {
        pane_id: "p1".into(),
        deployment_id: "rt-liveports-main-local".into(),
        repo_root: repo_root.clone(),
        worktree_slug: "main".into(),
        worktree_path: repo_root.clone(),
        env_name: "webapp=local".into(),
        service_id: "webapp".into(),
        scope: ServiceScope::Run,
        name: "runner".into(),
        kind: PaneKind::Runner,
        transport: runtree_protocol::PaneTransport::Pty,
        cwd: repo_root.clone(),
        command: "npm run dev".into(),
        pid: Some(std::process::id()),
        running: true,
        exit_code: None,
        cols: 80,
        rows: 24,
        size_pct: Some(100),
        route_port: None,
        allocated_ports: named_ports,
        health: None,
        consecutive_failures: 0,
        last_healthy_at: None,
        last_health_error: None,
        restart_count: 0,
        telemetry: None,
    };

    let (route_ports, named_map) = resolver::extract_live_allocated_ports(
        &cfg,
        &repo_root,
        &wt_a.path,
        "local",
        std::slice::from_ref(&pane),
        &[],
    );
    assert!(route_ports.is_empty());
    assert_eq!(
        named_map.get(&("webapp".to_string(), "https".to_string())),
        Some(&4342)
    );

    // Filtered snapshot only resolves `main`, resolves live named-port link (no `<allocated-port>`), and sets port
    let ctx = runtree_protocol::RepoContext {
        repo_root: repo_root.clone(),
        repo_name: "liveports".into(),
        repo_name_source: "directory",
        current_worktree_path: repo_root.clone(),
        current_worktree: wt_a.clone(),
        worktrees: vec![wt_a, wt_b],
        is_git_repo: true,
        git_sandbox_restricted: false,
    };
    let filter = detector::StatusSnapshotFilter {
        worktree_path: Some(repo_root.clone()),
        env_name: Some("local".into()),
        ..Default::default()
    };
    fs::write(dir.path().join("runtree.yaml"), yaml).unwrap();
    let snap = detector::build_workspace_snapshot(&ctx, None, None, &[pane], &[], &filter)
        .unwrap()
        .status;
    assert_eq!(snap.worktrees.len(), 1);
    assert_eq!(snap.worktrees[0].worktree.slug, "main");
    let dep = &snap.worktrees[0].deployments[0];
    let svc = &dep.services[0];
    assert_eq!(svc.port, Some(4342));
    assert_eq!(svc.allocated_ports.get("https"), Some(&4342));
    assert_eq!(svc.links[0].url, "https://local.example.io:4342/app");
    assert!(!resolver::contains_unallocated_port(&svc.links[0].url));
}

#[test]
fn share_cookies_resolves_project_cookie_domain_and_skill_notes() {
    use runtree_protocol::RuntreeConfig;

    let proxy_yaml = r#"
version: 1
project: My App
routing:
  shareCookies: true
  tld: localhost
services:
  web:
    environments:
      local:
        command: npm run dev
        route: true
presets:
  local:
    web: local
defaultPreset: local
"#;
    let cfg: RuntreeConfig = serde_yaml_ng::from_str(proxy_yaml).unwrap();
    cfg.validate().unwrap();
    let wt = WorktreeInfo {
        path: "/tmp/myapp-wt".into(),
        head: "abc".into(),
        branch: Some("feat-a".into()),
        slug: "feat-a".into(),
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
        "/tmp/myapp",
        &resolver::ResolveOptions::default(),
    )
    .unwrap();
    let route = resolved.services[0].route.as_ref().unwrap();
    assert_eq!(
        route.hostname,
        format!("{}.feat-a.my-app.localhost", resolved.deployment_id)
    );
    assert_eq!(route.cookie_domain.as_deref(), Some("my-app.localhost"));

    let ops = skill::render_operating_instructions(&cfg);
    assert!(ops.contains("routing.shareCookies: true"));
    assert!(ops.contains("Domain=my-app.localhost"));

    // Direct mode has cookie_domain == None and renders direct-mode shared-host cookie note
    let direct_yaml = r#"
version: 1
project: condens
routing:
  mode: direct
  host: local.condens.io
  https: true
services:
  web:
    environments:
      local:
        command: npm run dev
        route: true
presets:
  local:
    web: local
defaultPreset: local
"#;
    let dcfg: RuntreeConfig = serde_yaml_ng::from_str(direct_yaml).unwrap();
    dcfg.validate().unwrap();
    let dresolved = resolver::resolve_deployment(
        &dcfg,
        &wt,
        "local",
        "/tmp/condens",
        &resolver::ResolveOptions::default(),
    )
    .unwrap();
    assert!(
        dresolved.services[0]
            .route
            .as_ref()
            .unwrap()
            .cookie_domain
            .is_none()
    );
    let dops = skill::render_operating_instructions(&dcfg);
    assert!(dops.contains("ports alone do not isolate cookies"));
    assert!(dops.contains("local.condens.io"));
}

#[test]
fn optional_peer_references_preserve_env_inject_selected_and_validate_strictly() {
    let dir = TempDir::new().unwrap();
    fs::write(
            dir.path().join(".env"),
            "APP_URL=https://default.example.test:8080\nPUBLIC_URL=https://default.example.test:8080/p\n",
        )
        .unwrap();
    fs::write(
        dir.path().join("runtree.yaml"),
        r#"
version: 1
project: opt-peers
routing:
  mode: direct
contexts:
  tier:
    staging:
      values:
        webUrl: https://web.staging.example.test
services:
  web:
    environments:
      local:
        command: ./web --port {{ port }}
        route: true
        bind: { tier: null }
        exports:
          publicUrl: "{{ origin }}/p"
      hosted:
        url: https://web.staging.example.test
        bind: { tier: staging }
  collector:
    environments:
      local:
        command: ./collector --port {{ port }}
        route: true
        bind: { tier: null }
  proxy:
    environments:
      local:
        bind: { tier: null }
        exports:
          baseUrl: https://proxy.local.example.test
  gateway:
    environments:
      auto:
        url: "{{ services.proxy?.exports.baseUrl ?? 'https://hosted.example.test' }}"
        bind: { tier: null }
  db:
    environments:
      staging:
        bind: { tier: staging }
        exports: { region: eu }
  api:
    environments:
      local:
        command: ./api --port {{ port }}
        route: true
        bind: { tier: null }
        envFiles: [.env]
        env:
          APP_URL: "{{ services.web?.origin ?? null }}"
          PUBLIC_URL: "{{ services.web?.exports.publicUrl ?? null }}"
          OTEL_ENDPOINT: "{{ services.collector?.origin ?? null }}"
          CORS_ORIGIN: "{{ services.web?.origin ?? contexts.tier.values.webUrl }}"
          CALLBACK_URL: "{{ services.web?.origin ?? 'https://fallback.example.test' }}/cb"
          CHAINED_URL: "{{ services.web?.origin ?? env.APP_URL ?? 'https://unused.example.test' }}"
        envJson:
          TELEMETRY:
            endpoint: "{{ services.collector?.origin ?? null }}"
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

    // 1. Optional peers absent: preserves .env, omits unset OTEL_ENDPOINT, uses fallbacks.
    let mut trace_without = resolver::EnvironmentTrace::default();
    let without = resolver::resolve_inputs(
        &loaded.config,
        &wt,
        "api=local,db=staging,gateway=auto",
        &wt.path,
        &resolver::ResolveOptions::default(),
        None,
        Some(&mut trace_without),
    )
    .unwrap();
    let api_without = without.services.iter().find(|s| s.id == "api").unwrap();
    let gw_without = without.services.iter().find(|s| s.id == "gateway").unwrap();
    assert_eq!(
        api_without.env.get("APP_URL").map(String::as_str),
        Some("https://default.example.test:8080")
    );
    assert_eq!(
        api_without.env.get("PUBLIC_URL").map(String::as_str),
        Some("https://default.example.test:8080/p")
    );
    assert!(
        !api_without.env.contains_key("OTEL_ENDPOINT"),
        "unset key with `?? null` must stay absent"
    );
    assert_eq!(
        api_without.env.get("CORS_ORIGIN").map(String::as_str),
        Some("https://web.staging.example.test")
    );
    assert_eq!(
        api_without.env.get("CALLBACK_URL").map(String::as_str),
        Some("https://fallback.example.test/cb")
    );
    assert_eq!(
        api_without.env.get("CHAINED_URL").map(String::as_str),
        Some("https://default.example.test:8080")
    );
    let telemetry_without: serde_json::Value =
        serde_json::from_str(api_without.env.get("TELEMETRY").unwrap()).unwrap();
    assert_eq!(telemetry_without["endpoint"], serde_json::Value::Null);
    assert_eq!(
        gw_without.endpoint.as_deref(),
        Some("https://hosted.example.test")
    );

    assert_eq!(
        trace_without
            .compact_source("api", "APP_URL", &without.sensitive)
            .as_deref(),
        Some("envFile: .env (kept; web not selected)")
    );
    assert_eq!(
        trace_without
            .compact_source("api", "CORS_ORIGIN", &without.sensitive)
            .as_deref(),
        Some("env ← fallback: contexts.tier.values.webUrl (web not selected)")
    );
    let app_sources = trace_without.sources("api", "APP_URL", &without.sensitive);
    assert_eq!(
        app_sources[0]["optionalNote"],
        serde_json::json!("kept; web not selected")
    );

    // 2. Optional peers selected: injects live origins/exports without startup waits.
    let mut ports = std::collections::BTreeMap::new();
    ports.insert("api".into(), 4101);
    ports.insert("web".into(), 4102);
    ports.insert("collector".into(), 4103);
    let mut trace_with = resolver::EnvironmentTrace::default();
    let with = resolver::resolve_inputs(
        &loaded.config,
        &wt,
        "api=local,db=staging,web=local,collector=local,gateway=auto,proxy=local",
        &wt.path,
        &resolver::ResolveOptions {
            allocated_ports: ports,
            ..Default::default()
        },
        None,
        Some(&mut trace_with),
    )
    .unwrap();
    let api_with = with.services.iter().find(|s| s.id == "api").unwrap();
    let gw_with = with.services.iter().find(|s| s.id == "gateway").unwrap();
    assert_eq!(
        api_with.env.get("APP_URL").map(String::as_str),
        Some("http://localhost:4102")
    );
    assert_eq!(
        api_with.env.get("PUBLIC_URL").map(String::as_str),
        Some("http://localhost:4102/p")
    );
    assert_eq!(
        api_with.env.get("OTEL_ENDPOINT").map(String::as_str),
        Some("http://localhost:4103")
    );
    assert_eq!(
        api_with.env.get("CORS_ORIGIN").map(String::as_str),
        Some("http://localhost:4102")
    );
    assert_eq!(
        api_with.env.get("CALLBACK_URL").map(String::as_str),
        Some("http://localhost:4102/cb")
    );
    let telemetry_with: serde_json::Value =
        serde_json::from_str(api_with.env.get("TELEMETRY").unwrap()).unwrap();
    assert_eq!(telemetry_with["endpoint"], "http://localhost:4103");
    assert_eq!(
        gw_with.endpoint.as_deref(),
        Some("https://proxy.local.example.test")
    );
    assert_eq!(
        trace_with
            .compact_source("api", "APP_URL", &with.sensitive)
            .as_deref(),
        Some("env ← services.web?.origin")
    );
    assert_eq!(
        trace_with
            .compact_source("api", "PUBLIC_URL", &with.sensitive)
            .as_deref(),
        Some("env ← services.web?.exports.publicUrl")
    );
    let with_sources = trace_with.sources("api", "APP_URL", &with.sensitive);
    assert_eq!(
        with_sources[0]["coalesce"],
        serde_json::json!("services.web?.origin")
    );

    // 3. Selected optional peer missing the requested export fails loudly (no silent fallback).
    let err = composition::catalog(&loaded.config)
        .resolve("api=local,web=hosted")
        .unwrap_err();
    assert_eq!(err.code, "SERVICE_PROPERTY_UNAVAILABLE");

    // 4. Load-time validation rejects unknown optional peer, bare optional ref, and embedded `?? null`.
    for (name, bad_yaml, expected_code) in [
        (
            "unknown_peer",
            r#"
version: 1
project: bad-opt
services:
  api:
    environments:
      local:
        command: ./api
        env: { X: "{{ services.typo?.origin ?? null }}" }
"#,
            "SERVICE_NOT_FOUND",
        ),
        (
            "bare_optional",
            r#"
version: 1
project: bad-opt
services:
  web: { environments: { local: { command: ./web, route: true } } }
  api:
    environments:
      local:
        command: ./api
        env: { X: "{{ services.web?.origin }}" }
"#,
            "TEMPLATE_INVALID",
        ),
        (
            "embedded_null",
            r#"
version: 1
project: bad-opt
services:
  web: { environments: { local: { command: ./web, route: true } } }
  api:
    environments:
      local:
        command: ./api
        env: { X: "prefix-{{ services.web?.origin ?? null }}" }
"#,
            "TEMPLATE_INVALID",
        ),
    ] {
        let bad_dir = TempDir::new().unwrap();
        let bad_home = TempDir::new().unwrap();
        fs::write(bad_dir.path().join("runtree.yaml"), bad_yaml).unwrap();
        let err = paths::with_test_home(bad_home.path(), || {
            config::load_config(bad_dir.path(), bad_dir.path(), None).unwrap_err()
        });
        assert_eq!(
            err.code, expected_code,
            "case {name}: expected {expected_code}, got {} ({})",
            err.code, err.message
        );
    }
}

#[test]
fn dotted_injected_service_id_quoted_brace_fallback_shell_expand_and_path_scan() {
    let dir = TempDir::new().unwrap();
    fs::write(
        dir.path().join("runtree.yaml"),
        r#"
version: 1
project: core-fixes
services:
  web:
    environments:
      local:
        command: ./web
        route: true
  app.injected.v1:
    environments:
      local:
        command: ./app
        env:
          DEFAULT_WEB: https://default.example.test
          APP_FOO: custom-val
          JSON_CFG: "{{ services.web?.origin ?? '{\"mode\":\"local\"}' }}"
          EXPANDED_WEB: "{{ services.web?.origin ?? '${DEFAULT_WEB}' }}"
"#,
    )
    .unwrap();
    let home = TempDir::new().unwrap();
    let loaded = paths::with_test_home(home.path(), || {
        config::load_config(dir.path(), dir.path(), None)
    })
    .unwrap();
    let wt = WorktreeInfo {
        path: dir.path().to_string_lossy().into_owned(),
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
        "app.injected.v1=local",
        &wt.path,
        &resolver::ResolveOptions::default(),
        None,
        Some(&mut trace),
    )
    .unwrap();
    let svc = &resolved.services[0];
    assert_eq!(
        svc.env.get("JSON_CFG").map(String::as_str),
        Some(r#"{"mode":"local"}"#)
    );
    assert_eq!(
        svc.env.get("EXPANDED_WEB").map(String::as_str),
        Some("https://default.example.test")
    );
    // Dotted service ID containing `.injected.` must not be misclassified as injected!
    assert!(!trace.is_injected("app.injected.v1", "APP_FOO"));
    assert!(trace.is_injected("app.injected.v1", "RUNTREE_PROJECT"));
    let src = trace
        .compact_source("app.injected.v1", "APP_FOO", &resolved.sensitive)
        .unwrap();
    assert_eq!(src, "env");

    // PATH scan continues past a broken symlink in an earlier PATH entry to find a valid binary.
    let p1 = dir.path().join("bin1");
    let p2 = dir.path().join("bin2");
    fs::create_dir_all(&p1).unwrap();
    fs::create_dir_all(&p2).unwrap();
    std::os::unix::fs::symlink(dir.path().join("nonexistent-target"), p1.join("mytool")).unwrap();
    let good_bin = p2.join("mytool");
    fs::write(&good_bin, "#!/bin/sh\necho ok\n").unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&good_bin, fs::Permissions::from_mode(0o755)).unwrap();
    let path_val = format!("{}:{}", p1.display(), p2.display());
    let check = command::check_service_binary_preflight(
        "api",
        "mytool --flag",
        dir.path(),
        &std::collections::BTreeMap::new(),
        Some(&path_val),
    );
    assert!(check.ok, "{check:?}");
    assert_eq!(check.status, "ok");
}
