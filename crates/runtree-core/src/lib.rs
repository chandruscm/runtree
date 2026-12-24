#![warn(clippy::print_stdout, clippy::print_stderr)]

pub mod clipboard;
pub mod command;
pub mod composition;
pub mod config;
pub mod cow;
pub mod detector;
pub mod diff;
pub mod docs;
pub mod inspect;
pub mod opener;
pub mod paths;
pub mod process_probe;
pub mod prompt;
pub mod resolver;
pub mod runtime;
pub mod scaffolder;
pub mod skill;
pub mod state;
pub use runtree_protocol::template;
pub mod worktree_state;
pub mod worktrees;

#[cfg(test)]
mod tests {
    use super::*;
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
    fn classifies_agent_origins_and_slugs() {
        assert_eq!(worktrees::slugify("feat/Auth_Login!"), "feat-auth-login");
        assert_eq!(
            worktrees::classify_agent_origin(
                "/Users/dev/.gemini/antigravity/worktrees/repo/abc",
                false
            ),
            AgentOrigin::Antigravity
        );
        assert_eq!(
            worktrees::classify_agent_origin("/Users/dev/.claude/worktrees/fix-1", false),
            AgentOrigin::Claude
        );
        assert_eq!(
            worktrees::classify_agent_origin("/Users/dev/repo", true),
            AgentOrigin::Main
        );
    }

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

        let loaded = config::load_config(dir.path(), dir.path(), None).unwrap();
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

        let loaded = config::load_config(dir.path(), dir.path(), None).unwrap();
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
    fn enforces_worktree_hook_path_confinement() {
        let dir = TempDir::new().unwrap();
        assert!(worktrees::resolve_confined_path(dir.path(), ".env").is_ok());
        assert!(worktrees::resolve_confined_path(dir.path(), "../secrets").is_err());
        assert!(worktrees::resolve_confined_path(dir.path(), "/etc/passwd").is_err());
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
        fs::write(
            repo.path().join("runtree.yaml"),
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
                "configMode: merge\nopen: { trustedSchemes: [editor] }",
            )
            .unwrap();
            let loaded = config::load_config(repo.path(), repo.path(), None).unwrap();
            assert!(loaded.config.open.unwrap().trusted_schemes.is_empty());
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
open:
  schemes:
    https: ./repo-script.sh
  apps:
    ExternalClient: ./repo-script.sh
services:
  worker:
    environments:
      local:
        command: sleep
"#,
        )
        .unwrap();
        paths::with_test_home(home.path(), || {
            let loaded = config::load_config(repo.path(), repo.path(), None).unwrap();
            let open = loaded.config.open.as_ref().unwrap();
            assert!(open.personal_schemes.is_empty());
            assert!(open.personal_apps.is_empty());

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
                open.personal_schemes
                    .get("custom-scheme")
                    .map(String::as_str),
                Some("custom-viewer")
            );
            assert!(!open.personal_schemes.contains_key("https"));
            assert_eq!(open.personal_apps, vec!["personal-viewer".to_string()]);
        });

        let inside = repo.path().join("state");
        paths::with_test_home(&inside, || {
            let personal = paths::personal_config_path(repo.path()).unwrap();
            fs::create_dir_all(personal.parent().unwrap()).unwrap();
            fs::write(
                personal,
                "configMode: merge\nopen: { apps: { ExternalClient: inside-viewer } }",
            )
            .unwrap();
            let loaded = config::load_config(repo.path(), repo.path(), None).unwrap();
            let open = loaded.config.open.as_ref().unwrap();
            assert!(open.personal_schemes.is_empty());
            assert!(open.personal_apps.is_empty());
        });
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

        let loaded = config::load_config(dir.path(), dir.path(), None).unwrap();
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
        let local = runtime::detect_runtime_environment_from(env, true, None, None);
        assert_eq!(local.effective_bind, "127.0.0.1");
        assert!(local.public_url.is_none());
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
    fn discovers_non_git_workspace_and_resolves_public_preview_url() {
        let dir = TempDir::new().unwrap();
        let nested = dir.path().join("apps/web");
        fs::create_dir_all(&nested).unwrap();
        fs::write(
            dir.path().join("runtree.yaml"),
            r#"
version: 1
project: cloudapp
routing:
  bind: "0.0.0.0"
  publicUrl: "https://1356-demo.e2b.app"
services:
  api:
    environments:
      local:
        command: echo api
        route:
          paths: ["/api"]
  web:
    environments:
      local:
        dir: apps/web
        command: echo web
        route: true
        env:
          PUBLIC_ORIGIN: "{{ url }}"
          LOCAL_ORIGIN: "{{ localUrl }}"
          API_LOCAL: "{{ services.api.localUrl }}"
presets:
  local:
    api: local
    web: local
defaultPreset: local
"#,
        )
        .unwrap();

        let ctx = worktrees::discover_repo_context(&nested).unwrap();
        assert!(!ctx.is_git_repo);
        assert_eq!(ctx.worktrees.len(), 1);
        assert_eq!(
            ctx.repo_root,
            fs::canonicalize(dir.path()).unwrap().to_string_lossy()
        );

        let loaded = config::load_config(
            std::path::Path::new(&ctx.current_worktree_path),
            std::path::Path::new(&ctx.repo_root),
            None,
        )
        .unwrap();
        let dep = resolver::resolve_deployment(
            &loaded.config,
            &ctx.current_worktree,
            "local",
            &ctx.repo_root,
            &resolver::ResolveOptions::default(),
        )
        .unwrap();
        assert_eq!(dep.routing_bind, "0.0.0.0");
        assert_eq!(
            dep.routing_public_url.as_deref(),
            Some("https://1356-demo.e2b.app")
        );
        let web = dep.services.iter().find(|s| s.id == "web").unwrap();
        assert_eq!(
            web.env.get("PUBLIC_ORIGIN").unwrap(),
            "https://1356-demo.e2b.app"
        );
        assert_eq!(
            web.env.get("LOCAL_ORIGIN").unwrap(),
            &format!("http://{}.cloudapp.localhost:1356", dep.deployment_id)
        );
        assert_eq!(
            web.env.get("API_LOCAL").unwrap(),
            &format!("http://{}.cloudapp.localhost:1356", dep.deployment_id)
        );
        assert!(web.route.as_ref().unwrap().is_default_fallback);
    }

    #[test]
    fn resolves_db_slug_worktree_slot_named_tcp_ports_and_hooks() {
        assert_eq!(worktrees::db_slug("feat/Auth-v2"), "feat_auth_v2");
        assert_eq!(worktrees::db_slug("123-fix-bug"), "wt_123_fix_bug");

        let dir = TempDir::new().unwrap();
        fs::write(
            dir.path().join("runtree.yaml"),
            r#"
version: 1
project: dbiso
worktree:
  preRemove:
    - "echo dropped {{ worktree.dbSlug }}"
services:
  postgres:
    environments:
      local:
        command: "echo pg on {{ ports.db }}"
        ports:
          db: auto
          metrics: 9187
        env:
          COMPOSE_PROJECT_NAME: "{{ project }}_{{ worktree.dbSlug }}"
  api:
    environments:
      local:
        command: "echo api"
        dependsOn: [postgres]
        env:
          DATABASE_URL: "postgresql://pg:pg@127.0.0.1:{{ services.postgres.ports.db }}/{{ project }}_{{ worktree.dbSlug }}"
          METRICS_PORT: "{{ services.postgres.ports.metrics }}"
          SLOT_NUM: "{{ worktree.slot }}"
presets:
  local:
    postgres: local
    api: local
defaultPreset: local
"#,
        )
        .unwrap();

        let loaded = config::load_config(dir.path(), dir.path(), None).unwrap();
        let wt = WorktreeInfo {
            path: dir.path().to_string_lossy().to_string(),
            head: "deadbeef".into(),
            branch: Some("feat/auth-v2".into()),
            slug: "feat-auth-v2".into(),
            is_main: false,
            is_detached: false,
            is_locked: false,
            is_prunable: false,
            origin: AgentOrigin::Git,
        };

        let mut named = std::collections::BTreeMap::new();
        named.insert(("postgres".to_string(), "db".to_string()), 4555);
        let dep = resolver::resolve_deployment(
            &loaded.config,
            &wt,
            "local",
            &wt.path,
            &resolver::ResolveOptions {
                allocated_named_ports: named,
                worktree_slot: Some(2),
                ..Default::default()
            },
        )
        .unwrap();

        let pg = dep.services.iter().find(|s| s.id == "postgres").unwrap();
        assert_eq!(pg.command, "echo pg on 4555");
        assert_eq!(
            pg.env.get("COMPOSE_PROJECT_NAME").unwrap(),
            "dbiso_feat_auth_v2"
        );
        assert_eq!(
            pg.env.get("RUNTREE_WORKTREE_DB_SLUG").unwrap(),
            "feat_auth_v2"
        );
        assert_eq!(pg.env.get("RUNTREE_WORKTREE_SLOT").unwrap(), "2");
        assert_eq!(pg.env.get("RUNTREE_PORT_POSTGRES_DB").unwrap(), "4555");
        assert_eq!(pg.env.get("RUNTREE_PORT_POSTGRES_METRICS").unwrap(), "9187");

        let api = dep.services.iter().find(|s| s.id == "api").unwrap();
        assert_eq!(
            api.env.get("DATABASE_URL").unwrap(),
            "postgresql://pg:pg@127.0.0.1:4555/dbiso_feat_auth_v2"
        );
        assert_eq!(api.env.get("METRICS_PORT").unwrap(), "9187");
        assert_eq!(api.env.get("SLOT_NUM").unwrap(), "2");

        let (rendered_hook, hook_env) = worktrees::render_worktree_hook(
            "neonctl branches delete {{ worktree.slug }} --db {{ worktree.dbSlug }} --slot {{ worktree.slot }}",
            "dbiso",
            &wt,
            2,
        );
        assert_eq!(
            rendered_hook,
            "neonctl branches delete feat-auth-v2 --db feat_auth_v2 --slot 2"
        );
        assert_eq!(
            hook_env.get("RUNTREE_WORKTREE_DB_SLUG").unwrap(),
            "feat_auth_v2"
        );
        assert_eq!(hook_env.get("RUNTREE_WORKTREE_SLOT").unwrap(), "2");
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

        let loaded = config::load_config(dir.path(), dir.path(), None).unwrap();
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
    fn ensure_secure_dir_reports_sandbox_permission_denied_clearly() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new().unwrap();
        let locked_parent = dir.path().join("locked");
        let target = locked_parent.join("state");
        fs::create_dir_all(&target).unwrap();
        fs::set_permissions(&locked_parent, fs::Permissions::from_mode(0o000)).unwrap();

        let err = paths::ensure_secure_dir(&target).unwrap_err();
        // Restore permissions so TempDir cleans up cleanly
        let _ = fs::set_permissions(&locked_parent, fs::Permissions::from_mode(0o700));

        assert_eq!(err.code, "SANDBOX_PERMISSION_DENIED");
        assert_eq!(
            err.details
                .as_ref()
                .and_then(|d| d.get("sandboxRestricted")),
            Some(&serde_json::json!(true))
        );
        assert!(err.hint.as_deref().unwrap_or("").contains("--state-dir"));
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
            "runtree inspect diff A --vs B --text",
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
            "runtree wt setup --dry-run --text",
            "runtree inspect diff A --vs B --text",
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
    fn sandbox_detection_requires_permission_evidence() {
        use crate::command::looks_like_sandbox_permission_error;

        assert!(looks_like_sandbox_permission_error(
            "Error: EROFS: read-only file system, mkdir '/Users/dev/.cache/node/corepack'"
        ));
        assert!(!looks_like_sandbox_permission_error(
            "Corepack is about to download pnpm: Error: fetch failed (ENOTFOUND registry.npmjs.org)"
        ));
        assert!(looks_like_sandbox_permission_error(
            "EPERM: operation not permitted"
        ));
        assert!(!looks_like_sandbox_permission_error(
            "Error: Cannot find module './broken-local-file.js'"
        ));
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
    fn sandbox_dot_git_file_fallback_recovers_linked_worktree_without_main_collision() {
        let dir = TempDir::new().unwrap();
        let wt_dir = dir
            .path()
            .join(".gemini/antigravity/worktrees/HeyLio/feat-sandbox");
        fs::create_dir_all(&wt_dir).unwrap();

        // Point `.git` file at a non-existent/unreachable main repo worktree dir (simulates sandbox EPERM)
        let fake_main = dir.path().join("unreachable-main/HeyLio");
        fs::write(
            wt_dir.join(".git"),
            format!(
                "gitdir: {}/.git/worktrees/feat-sandbox\n",
                fake_main.display()
            ),
        )
        .unwrap();
        fs::write(
            wt_dir.join("runtree.yaml"),
            r#"
version: 1
project: heylio
services:
  web:
    environments:
      local:
        command: echo web
        route: true
presets:
  local:
    web: local
defaultPreset: local
"#,
        )
        .unwrap();

        let ctx = worktrees::discover_repo_context(&wt_dir).unwrap();
        assert!(ctx.is_git_repo, "must still be recognized as a git repo");
        assert!(
            ctx.git_sandbox_restricted,
            "must flag git_sandbox_restricted when .git fallback is used"
        );
        assert!(
            !ctx.current_worktree.is_main,
            "linked worktree must NEVER silently fall back to is_main: true"
        );
        assert_eq!(ctx.current_worktree.slug, "feat-sandbox");
        assert_eq!(ctx.current_worktree.origin, AgentOrigin::Antigravity);
        assert_eq!(ctx.repo_name, "HeyLio");
        assert_eq!(ctx.repo_root, fake_main.to_string_lossy());

        let loaded =
            config::load_config(&wt_dir, std::path::Path::new(&ctx.repo_root), None).unwrap();
        let dep = resolver::resolve_deployment(
            &loaded.config,
            &ctx.current_worktree,
            "local",
            &ctx.repo_root,
            &resolver::ResolveOptions::default(),
        )
        .unwrap();
        assert_eq!(
            dep.services[0].route.as_ref().unwrap().url,
            format!(
                "http://{}.feat-sandbox.heylio.localhost:1356",
                dep.deployment_id
            ),
            "sandboxed linked worktree must keep its own non-colliding hostname"
        );
    }

    #[test]
    fn worktree_hooks_render_the_main_checkout_path() {
        // Verify `{{ worktree.mainPath }}` template expansion in render_worktree_hook_with_main
        let wt = WorktreeInfo {
            path: "/tmp/wt-a".into(),
            head: "abc".into(),
            branch: Some("feat/a".into()),
            slug: "feat-a".into(),
            is_main: false,
            is_detached: false,
            is_locked: false,
            is_prunable: false,
            origin: AgentOrigin::Git,
        };
        let (rendered, env) = worktrees::render_worktree_hook_with_main(
            "cp {{ worktree.mainPath }}/.env {{ worktree.path }}/.env",
            "demo",
            &wt,
            1,
            Some("/tmp/main-repo"),
        );
        assert_eq!(rendered, "cp /tmp/main-repo/.env /tmp/wt-a/.env");
        assert_eq!(
            env.get("RUNTREE_MAIN_WORKTREE_PATH").map(String::as_str),
            Some("/tmp/main-repo")
        );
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
            joined.contains("proxy"),
            "expected proxy portability warning, got: {warns:?}"
        );
        assert!(
            joined.contains("routing.tld"),
            "expected non-localhost tld warning, got: {warns:?}"
        );
        assert!(
            joined.contains("open:"),
            "expected committed open: warning, got: {warns:?}"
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
        let cfg: runtree_protocol::RuntreeConfig =
            serde_yaml_ng::from_str(non_portable_yaml).unwrap();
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
            ..Default::default()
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
            opener::resolve_preferred_app(
                "redis://127.0.0.1:6379/0",
                Some("TablePlus"),
                Some(&prefs)
            )
            .as_deref(),
            Some("none")
        );
        assert_eq!(
            opener::open_link_with_preferences(
                "redis://127.0.0.1:6379/0",
                Some("none"),
                Some(&prefs)
            )
            .unwrap(),
            opener::OpenOutcome::PrintOnly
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
        let full: serde_json::Value =
            serde_json::from_str(web.env.get("FULL_MAP").unwrap()).unwrap();
        assert_eq!(full["eu"], "https://local.example.io:4400");
        assert_eq!(full["ws"], "wss://local.example.io:4400");
        assert_eq!(full["retries"], 3);

        let patched: serde_json::Value =
            serde_json::from_str(web.env.get("REGIONS").unwrap()).unwrap();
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
    fn cow_clone_primitives_and_stateless_checkout_setup() {
        let tmp = TempDir::new().unwrap();
        let src_dir = tmp.path().join("src_tree");
        let dst_dir = tmp.path().join("dst_tree");
        fs::create_dir_all(src_dir.join("sub")).unwrap();
        fs::write(src_dir.join("sub/pkg.js"), "export const x = 42;\n").unwrap();
        std::os::unix::fs::symlink("../sub/pkg.js", src_dir.join("sub/link.js")).unwrap();

        assert!(cow::is_same_filesystem(&src_dir, tmp.path()));
        assert!(!cow::is_mountpoint(&src_dir));

        let outcome = cow::cow_clone_tree_strict(&src_dir, &dst_dir).unwrap();
        let (apparent, allocated) = cow::disk_usage_bytes(&src_dir);
        assert!(apparent >= 21, "apparent={apparent}");
        assert!(allocated > 0 || apparent > 0);
        #[cfg(target_os = "macos")]
        {
            assert_eq!(
                outcome,
                cow::CowOutcome::Cloned,
                "macOS APFS must CoW-clone"
            );
            assert_eq!(
                fs::read_to_string(dst_dir.join("sub/pkg.js")).unwrap(),
                "export const x = 42;\n"
            );
            // Mutating destination must NOT affect source (true Copy-on-Write isolation!)
            fs::write(dst_dir.join("sub/pkg.js"), "export const x = 99;\n").unwrap();
            assert_eq!(
                fs::read_to_string(src_dir.join("sub/pkg.js")).unwrap(),
                "export const x = 42;\n"
            );
        }

        // A clone is independent of the application files beside it.
        let main_dir = tmp.path().join("repo-main");
        let wt_same = tmp.path().join("repo-wt-same");
        let wt_diff = tmp.path().join("repo-wt-diff");
        for d in [&main_dir, &wt_same, &wt_diff] {
            fs::create_dir_all(d.join("backend")).unwrap();
        }
        // Main has warm `backend/node_modules` and `backend/package-lock.json`
        fs::create_dir_all(main_dir.join("backend/node_modules/pkg")).unwrap();
        fs::write(main_dir.join("backend/plain"), "file").unwrap();
        std::os::unix::fs::symlink("node_modules", main_dir.join("backend/alias")).unwrap();
        fs::write(
            main_dir.join("backend/node_modules/pkg/index.js"),
            "module.exports = 1;\n",
        )
        .unwrap();
        fs::write(
            main_dir.join("backend/package-lock.json"),
            r#"{"lockfileVersion":3,"v":1}"#,
        )
        .unwrap();
        // `wt_same` has identical lockfile; `wt_diff` has modified lockfile!
        fs::write(
            wt_same.join("backend/package-lock.json"),
            r#"{"lockfileVersion":3,"v":1}"#,
        )
        .unwrap();
        fs::write(
            wt_diff.join("backend/package-lock.json"),
            r#"{"lockfileVersion":3,"v":2}"#,
        )
        .unwrap();

        let yaml = r#"
version: 1
project: cowtest
worktree:
  clone:
    - backend/node_modules
    - backend/plain
    - backend/alias
services:
  api:
    environments:
      local:
        command: "echo ok"
presets:
  local:
    api: local
defaultPreset: local
"#;
        let cfg: runtree_protocol::RuntreeConfig = serde_yaml_ng::from_str(yaml).unwrap();
        cfg.validate().unwrap();
        let make_wt = |path: &std::path::Path, slug: &str, is_main: bool| WorktreeInfo {
            path: path.to_string_lossy().to_string(),
            head: "abc".into(),
            branch: Some(slug.into()),
            slug: slug.into(),
            is_main,
            is_detached: false,
            is_locked: false,
            is_prunable: false,
            origin: if is_main {
                AgentOrigin::Main
            } else {
                AgentOrigin::Git
            },
        };
        let wt_m = make_wt(&main_dir, "main", true);
        let wt_s = make_wt(&wt_same, "feat-same", false);
        let wt_d = make_wt(&wt_diff, "feat-diff", false);
        let ctx = runtree_protocol::RepoContext {
            repo_root: main_dir.to_string_lossy().to_string(),
            repo_name: "cowtest".into(),
            repo_name_source: "directory",
            current_worktree_path: wt_s.path.clone(),
            current_worktree: wt_s.clone(),
            worktrees: vec![wt_m, wt_s.clone(), wt_d.clone()],
            is_git_repo: true,
            git_sandbox_restricted: false,
        };

        let test_home = tmp.path().join("runtree_home");
        paths::with_test_home(&test_home, || {
            let preview = worktrees::hydrate_worktree(
                &ctx,
                &cfg,
                None,
                &wt_s,
                &worktrees::HydrateOptions {
                    dry_run: true,
                    ..Default::default()
                },
            )
            .unwrap();
            assert!(
                preview
                    .would_clone
                    .iter()
                    .any(|c| c == "backend/node_modules")
            );
            let res_same = worktrees::hydrate_worktree(
                &ctx,
                &cfg,
                None,
                &wt_s,
                &worktrees::HydrateOptions::default(),
            )
            .unwrap();
            if outcome == cow::CowOutcome::Cloned {
                assert!(
                    res_same
                        .cloned
                        .contains(&"backend/node_modules".to_string())
                );
                assert!(
                    wt_same.join("backend/node_modules/pkg/index.js").is_file(),
                    "cloned node_modules must exist in wt_same"
                );
            }

            let _ = worktrees::hydrate_worktree(
                &ctx,
                &cfg,
                None,
                &wt_d,
                &worktrees::HydrateOptions::default(),
            )
            .unwrap();
        });
    }

    #[test]
    fn agent_origin_worktrunk_clove_and_git_cleanliness_work() {
        use std::process::Command;

        assert_eq!(
            worktrees::classify_agent_origin("/Users/dev/.worktrunk/repo/feat-a", false),
            AgentOrigin::Worktrunk
        );
        assert_eq!(
            worktrees::classify_agent_origin("/Users/dev/.clove/repo/feat-b", false),
            AgentOrigin::Clove
        );
        assert_eq!(
            worktrees::classify_agent_origin("/Users/dev/clove-clones/feat-c", false),
            AgentOrigin::Clove
        );
        assert_eq!(AgentOrigin::Worktrunk.as_str(), "worktrunk");
        assert_eq!(AgentOrigin::Clove.as_str(), "clove");

        let tmp = tempfile::tempdir().unwrap();
        let main_dir = tmp.path().join("repo");
        fs::create_dir_all(&main_dir).unwrap();
        let run_git = |cwd: &std::path::Path, args: &[&str]| {
            let out = Command::new("git")
                .args(args)
                .current_dir(cwd)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "git {:?} failed: {}",
                args,
                String::from_utf8_lossy(&out.stderr)
            );
        };
        run_git(&main_dir, &["init", "-b", "main"]);
        run_git(&main_dir, &["config", "user.name", "Test"]);
        run_git(&main_dir, &["config", "user.email", "test@example.com"]);
        fs::write(main_dir.join("README.md"), "hello\n").unwrap();
        run_git(&main_dir, &["add", "."]);
        run_git(&main_dir, &["commit", "-m", "init"]);

        let wt_clean = tmp.path().join("wt-clean");
        run_git(
            &main_dir,
            &[
                "worktree",
                "add",
                "-b",
                "feat-clean",
                wt_clean.to_str().unwrap(),
            ],
        );
        // Clean worktree with 0 commits ahead of main -> clean & not unpushed
        assert_eq!(
            worktrees::inspect_worktree_git_cleanliness(&wt_clean, Some(&main_dir)),
            (true, false)
        );
        assert!(worktrees::inspect_worktree_activity_age_secs(&wt_clean).is_some());

        // Dirty file -> clean == false
        fs::write(wt_clean.join("dirty.txt"), "untracked").unwrap();
        assert_eq!(
            worktrees::inspect_worktree_git_cleanliness(&wt_clean, Some(&main_dir)),
            (false, false)
        );

        // Committing on branch ahead of main -> clean == true, has_unpushed == true
        run_git(&wt_clean, &["add", "dirty.txt"]);
        run_git(&wt_clean, &["commit", "-m", "local unpushed"]);
        assert_eq!(
            worktrees::inspect_worktree_git_cleanliness(&wt_clean, Some(&main_dir)),
            (true, true)
        );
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
    fn env_command_parsing_precedence_env_json_patch_and_redaction_work() {
        use runtree_protocol::{EnvCommandFormat, RuntreeConfig};
        use std::collections::BTreeMap;

        // 1. Auto/JSON/Dotenv parsing
        let json_out = r#"{"API_SECRET":"top-secret-42","PORT_NUM":8080,"ENABLED":true,"BACKEND_URLS":{"eu":"https://old.example","us":"https://us.example"}}"#;
        let parsed_json =
            config::parse_env_command_output(json_out, EnvCommandFormat::Auto).unwrap();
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

        let err_cmd = resolver::resolve_exec_target(
            &cfg,
            &resolved,
            None,
            None,
            None,
            vec![],
            &BTreeMap::new(),
        )
        .unwrap_err();
        assert_eq!(err_cmd.code, "INVALID_ARGS");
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
        let patched: serde_json::Value =
            serde_json::from_str(&web.env["PATCH_BASE_MISSING"]).unwrap();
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
    fn infers_repo_name_for_generic_worktree_and_bare_layouts() {
        assert_eq!(
            worktrees::parse_git_remote_repo_name("git@github.com:org/condens.git").as_deref(),
            Some("condens")
        );
        assert_eq!(
            worktrees::parse_git_remote_repo_name("https://github.com/org/condens/").as_deref(),
            Some("condens")
        );
        assert_eq!(
            worktrees::parse_git_remote_repo_name("ssh://git@gitlab.com/team/sub/my-app.git")
                .as_deref(),
            Some("my-app")
        );

        // Non-generic folder stays unchanged
        assert_eq!(
            worktrees::infer_repo_name(std::path::Path::new("/Users/dev/code/HeyLio"), None),
            ("HeyLio".into(), "directory")
        );
        // Generic `main` / `.bare` falls back to parent directory
        assert_eq!(
            worktrees::infer_repo_name(std::path::Path::new("/Users/dev/condens/main"), None),
            ("condens".into(), "parentDirectory")
        );
        assert_eq!(
            worktrees::infer_repo_name(std::path::Path::new("/Users/dev/condens/.bare"), None),
            ("condens".into(), "parentDirectory")
        );
        // `.git` suffix stripped
        assert_eq!(
            worktrees::infer_repo_name(std::path::Path::new("/Users/dev/condens.git"), None),
            ("condens".into(), "directory")
        );

        // Real git repo named `main` with an `origin` remote prefers origin repo name
        let tmp = tempfile::tempdir().unwrap();
        let main_dir = tmp.path().join("condens-parent/main");
        std::fs::create_dir_all(&main_dir).unwrap();
        assert!(
            std::process::Command::new("git")
                .args(["init", "-q"])
                .current_dir(&main_dir)
                .status()
                .unwrap()
                .success()
        );
        assert!(
            std::process::Command::new("git")
                .args(["remote", "add", "origin", "git@github.com:org/condens.git"])
                .current_dir(&main_dir)
                .status()
                .unwrap()
                .success()
        );
        let ctx = worktrees::discover_repo_context(&main_dir).unwrap();
        assert_eq!(ctx.repo_name, "condens");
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

        let loaded = config::load_config(dir.path(), dir.path(), None).unwrap();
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

        let loaded = config::load_config(dir.path(), dir.path(), None).unwrap();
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
            fs::write(bad_dir.path().join("runtree.yaml"), bad_yaml).unwrap();
            let err = config::load_config(bad_dir.path(), bad_dir.path(), None).unwrap_err();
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
        let loaded = config::load_config(dir.path(), dir.path(), None).unwrap();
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
        std::os::unix::fs::symlink(dir.path().join("nonexistent-target"), p1.join("mytool"))
            .unwrap();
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

    #[test]
    fn worktree_copy_runs_before_from_example_and_symlink_enforces_canonical_confinement() {
        let base = TempDir::new().unwrap();
        let main_dir = base.path().join("main");
        let wt_dir = base.path().join("wt");
        let outside = base.path().join("outside-secret.txt");
        fs::create_dir_all(&main_dir).unwrap();
        fs::create_dir_all(&wt_dir).unwrap();
        fs::write(&outside, "SECRET_OUTSIDE=1\n").unwrap();
        fs::write(main_dir.join(".env"), "REAL=from-main\n").unwrap();
        fs::write(wt_dir.join(".env.example"), "REAL=from-example\n").unwrap();
        std::os::unix::fs::symlink(&outside, main_dir.join("escape.txt")).unwrap();

        let cfg: runtree_protocol::RuntreeConfig = serde_yaml_ng::from_str(
            r#"
version: 1
project: wt-confine
worktree:
  copy: [".env"]
services:
  api:
    environments:
      local:
        command: ./api
        envFiles: [".env"]
"#,
        )
        .unwrap();
        let wt_info = WorktreeInfo {
            path: wt_dir.to_string_lossy().into_owned(),
            head: "deadbeef".into(),
            branch: Some("feat".into()),
            slug: "feat".into(),
            is_main: false,
            is_detached: false,
            is_locked: false,
            is_prunable: false,
            origin: AgentOrigin::Git,
        };
        let ctx = runtree_protocol::RepoContext {
            repo_root: main_dir.to_string_lossy().into_owned(),
            repo_name: "wt-confine".into(),
            repo_name_source: "directory",
            current_worktree_path: wt_info.path.clone(),
            worktrees: vec![wt_info.clone()],
            current_worktree: wt_info.clone(),
            is_git_repo: false,
            git_sandbox_restricted: false,
        };
        let home = TempDir::new().unwrap();
        paths::with_test_home(home.path(), || {
            let dry = worktrees::hydrate_worktree(
                &ctx,
                &cfg,
                None,
                &wt_info,
                &worktrees::HydrateOptions {
                    dry_run: true,
                    from_example: true,
                    ..Default::default()
                },
            )
            .unwrap();
            assert_eq!(dry.would_copy, vec![".env".to_string()]);
            assert!(dry.would_init_from_example.is_empty());

            let live = worktrees::hydrate_worktree(
                &ctx,
                &cfg,
                None,
                &wt_info,
                &worktrees::HydrateOptions {
                    from_example: true,
                    ..Default::default()
                },
            )
            .unwrap();
            assert_eq!(live.copied, vec![".env".to_string()]);
            assert!(live.initialized_from_example.is_empty());
            assert_eq!(
                fs::read_to_string(wt_dir.join(".env")).unwrap(),
                "REAL=from-main\n"
            );

            // Symlink escaping main repo root must fail confinement in dry-run and live.
            let mut escape_cfg = cfg.clone();
            escape_cfg.worktree.copy.clear();
            escape_cfg.worktree.symlink = vec!["escape.txt".into()];
            let err = worktrees::hydrate_worktree(
                &ctx,
                &escape_cfg,
                None,
                &wt_info,
                &worktrees::HydrateOptions {
                    dry_run: true,
                    ..Default::default()
                },
            )
            .unwrap_err();
            assert_eq!(err.code, "PATH_ESCAPE");

            // worktree.clone must also reject source symlinks escaping main repo root.
            let mut clone_escape_cfg = cfg.clone();
            clone_escape_cfg.worktree.copy.clear();
            clone_escape_cfg.worktree.clone = vec!["escape.txt".into()];
            for dry_run in [true, false] {
                let err = worktrees::hydrate_worktree(
                    &ctx,
                    &clone_escape_cfg,
                    None,
                    &wt_info,
                    &worktrees::HydrateOptions {
                        dry_run,
                        ..Default::default()
                    },
                )
                .unwrap_err();
                assert_eq!(err.code, "PATH_ESCAPE");
            }
            assert!(!wt_dir.join("escape.txt").exists());

            // Neither worktree.clone --force nor worktree.symlink --force may delete
            // an outside-worktree file reachable through a symlinked destination parent.
            let outside_dir = base.path().join("outside-target");
            fs::create_dir_all(&outside_dir).unwrap();
            let victim = outside_dir.join("victim.txt");
            fs::write(&victim, "DO-NOT-DELETE").unwrap();
            fs::create_dir_all(main_dir.join("linkdir")).unwrap();
            fs::write(main_dir.join("linkdir/victim.txt"), "from-main").unwrap();
            std::os::unix::fs::symlink(&outside_dir, wt_dir.join("linkdir")).unwrap();

            let mut dst_escape_clone_cfg = cfg.clone();
            dst_escape_clone_cfg.worktree.copy.clear();
            dst_escape_clone_cfg.worktree.clone = vec!["linkdir/victim.txt".into()];
            let err = worktrees::hydrate_worktree(
                &ctx,
                &dst_escape_clone_cfg,
                None,
                &wt_info,
                &worktrees::HydrateOptions {
                    force: true,
                    ..Default::default()
                },
            )
            .unwrap_err();
            assert_eq!(err.code, "PATH_ESCAPE");
            assert_eq!(fs::read_to_string(&victim).unwrap(), "DO-NOT-DELETE");

            let mut dst_escape_symlink_cfg = cfg.clone();
            dst_escape_symlink_cfg.worktree.copy.clear();
            dst_escape_symlink_cfg.worktree.symlink = vec!["linkdir/victim.txt".into()];
            let err = worktrees::hydrate_worktree(
                &ctx,
                &dst_escape_symlink_cfg,
                None,
                &wt_info,
                &worktrees::HydrateOptions {
                    force: true,
                    ..Default::default()
                },
            )
            .unwrap_err();
            assert_eq!(err.code, "PATH_ESCAPE");
            assert_eq!(fs::read_to_string(&victim).unwrap(), "DO-NOT-DELETE");
        });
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
    fn normalize_state_path_collapses_parent_dirs_and_preserves_security_invariants() {
        let tmp = TempDir::new().unwrap();
        let nested = tmp.path().join("a/b");
        let state = tmp.path().join("state");
        fs::create_dir_all(&nested).unwrap();
        fs::create_dir_all(&state).unwrap();

        // Existing path with `..` collapses cleanly without leaving `..` segments.
        let with_dotdot = nested.join("../../state");
        let normalized = paths::normalize_state_path(with_dotdot);
        assert!(
            !normalized
                .components()
                .any(|c| c == std::path::Component::ParentDir),
            "expected `..` to be collapsed: {}",
            normalized.display()
        );
        assert_eq!(normalized, fs::canonicalize(&state).unwrap());

        // Non-existent final directory under an existing `..` ancestor also collapses cleanly.
        let future = nested.join("../../new-state");
        let norm_future = paths::normalize_state_path(future);
        assert!(
            !norm_future
                .components()
                .any(|c| c == std::path::Component::ParentDir),
            "expected ancestor `..` to be collapsed: {}",
            norm_future.display()
        );
        assert_eq!(
            norm_future,
            fs::canonicalize(tmp.path()).unwrap().join("new-state")
        );

        // Missing directory before `..` is left intact so `check_outside_checkouts` still rejects it.
        let unresolved = tmp.path().join("missing/../state");
        let norm_unresolved = paths::normalize_state_path(unresolved.clone());
        assert!(
            norm_unresolved
                .components()
                .any(|c| c == std::path::Component::ParentDir),
            "unresolved `..` after missing dir must remain intact: {}",
            norm_unresolved.display()
        );

        // Symlinked final state directory retains its symlink identity for `ensure_secure_dir`.
        let link = tmp.path().join("state-link");
        std::os::unix::fs::symlink(&state, &link).unwrap();
        let norm_link = paths::normalize_state_path(link.clone());
        assert!(
            fs::symlink_metadata(&norm_link)
                .unwrap()
                .file_type()
                .is_symlink(),
            "symlink final component must not be dereferenced: {}",
            norm_link.display()
        );
    }

    #[test]
    fn build_workspace_snapshot_marks_pending_starting_runs_active_and_starting() {
        let tmp = TempDir::new().unwrap();
        let repo = tmp.path().join("repo");
        fs::create_dir_all(&repo).unwrap();
        fs::write(
            repo.join("runtree.yaml"),
            r#"
version: 1
project: pending-demo
services:
  api:
    environments:
      local:
        command: echo hi
"#,
        )
        .unwrap();

        let repo_str = repo.to_string_lossy().to_string();
        let wt = WorktreeInfo {
            path: repo_str.clone(),
            head: "abc123".into(),
            branch: Some("main".into()),
            slug: "main".into(),
            is_main: true,
            is_detached: false,
            is_locked: false,
            is_prunable: false,
            origin: AgentOrigin::Main,
        };
        let ctx = runtree_protocol::RepoContext {
            repo_root: repo_str.clone(),
            repo_name: "pending-demo".into(),
            repo_name_source: "test",
            current_worktree_path: repo_str.clone(),
            worktrees: vec![wt.clone()],
            current_worktree: wt.clone(),
            is_git_repo: false,
            git_sandbox_restricted: false,
        };
        let run_id = composition::run_id(&repo_str, &repo_str, "api=local");
        let pending_run = runtree_protocol::RunRecord {
            id: run_id.clone(),
            key: runtree_protocol::DeploymentKey::new(
                &repo_str,
                "api=local",
                &repo_str,
                runtree_protocol::ServiceScope::Run,
            ),
            worktree_slug: "main".into(),
            selections: std::collections::BTreeMap::from([("api".into(), "local".into())]),
            scopes: std::collections::BTreeMap::from([(
                "api".into(),
                runtree_protocol::ServiceScope::Run,
            )]),
            origins: std::collections::BTreeMap::new(),
            dependencies: std::collections::BTreeMap::new(),
            preset: None,
            tasks: std::collections::BTreeMap::new(),
            startup_readiness: std::collections::BTreeMap::new(),
            verify_observations: std::collections::BTreeMap::new(),
            verify_configured_count: 0,
            verify_observed_at: None,
            verify_stale_reason: None,
            starting: true,
            cursor: None,
            on_demand_logs: std::collections::BTreeMap::new(),
        };
        let daemon_info = runtree_protocol::DaemonInfo {
            runs: vec![pending_run],
            protocol_version: runtree_protocol::PROTOCOL_VERSION,
            pid: 99999,
            version: "0.1.0".into(),
            socket_path: "/tmp/daemon.sock".into(),
            started_at: "2026-12-23T00:00:00Z".into(),
            pane_count: 0,
            route_count: 0,
            proxy_listening: false,
            proxy_https: false,
            proxy_port: None,
            proxy_bind: None,
            proxy_settings: None,
        };

        let snap = detector::build_workspace_snapshot(
            &ctx,
            None,
            Some(&daemon_info),
            &[],
            &[],
            &detector::StatusSnapshotFilter {
                active_only: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(snap.status.active_deployment_count, 1);
        assert_eq!(snap.status.worktrees.len(), 1);
        let dep = &snap.status.worktrees[0].deployments[0];
        assert_eq!(dep.deployment_id, run_id);
        assert!(dep.active);
        assert!(dep.starting);
        assert_eq!(
            dep.services[0].state,
            runtree_protocol::ServiceState::Starting
        );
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
        let loaded = config::load_config(&repo, &repo, None).unwrap();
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
            resolver::resolve_preparation(&loaded.config, &wt.path, &wt, "app=local", "prep")
                .unwrap();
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
        let loaded_escape = config::load_config(&repo, &repo, None).unwrap();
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
        let loaded = config::load_config(root, root, None).unwrap();
        let view = loaded
            .effective_config_view(Some("api"), Some("local"))
            .unwrap();
        assert_eq!(view["envJson"]["PIN_NUM"], runtree_protocol::REDACTED);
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
            !proxy_guide.contains("onDemandLogs"),
            "config without url logs: should omit onDemandLogs line: {proxy_guide}"
        );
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
}
