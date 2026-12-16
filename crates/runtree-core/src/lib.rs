pub mod clipboard;
pub mod cloud;
pub mod composition;
pub mod config;
pub mod cow;
pub mod detector;
pub mod docs;
pub mod framework;
pub mod opener;
pub mod paths;
pub mod process_probe;
pub mod prompt;
pub mod resolver;
pub mod scaffolder;
pub mod skill;
pub mod state;
pub mod worktree_state;
pub mod worktrees;

#[cfg(test)]
mod tests {
    use super::*;
    use runtree_protocol::{AgentOrigin, WorktreeInfo};
    use std::fs;
    use tempfile::TempDir;

    #[test]
    fn framework_flag_injection_works_and_avoids_duplicates() {
        assert_eq!(
            framework::build_launch_command("vite", None, Some(4123), "127.0.0.1", true),
            framework::LaunchCommand::Direct(vec![
                "vite".into(),
                "--port".into(),
                "4123".into(),
                "--strictPort".into(),
                "--host".into(),
                "127.0.0.1".into()
            ])
        );
        assert_eq!(
            framework::build_launch_command("pnpm exec next dev", None, Some(4200), "127.0.0.1", true),
            framework::LaunchCommand::Direct(vec![
                "pnpm".into(),
                "exec".into(),
                "next".into(),
                "dev".into(),
                "-p".into(),
                "4200".into(),
                "-H".into(),
                "127.0.0.1".into()
            ])
        );
        assert_eq!(
            framework::build_launch_command("vite --port 9999", None, Some(4123), "127.0.0.1", true),
            framework::LaunchCommand::Direct(vec![
                "vite".into(),
                "--port".into(),
                "9999".into(),
                "--strictPort".into(),
                "--host".into(),
                "127.0.0.1".into()
            ])
        );
        assert_eq!(
            framework::build_launch_command("FOO=bar vite && echo hi", None, Some(4123), "127.0.0.1", true),
            framework::LaunchCommand::Shell("FOO=bar vite && echo hi".into())
        );

        // Resolving package.json scripts (`pnpm dev`, `pnpm run dev`, `npm run dev`)
        let dir = TempDir::new().unwrap();
        fs::write(
            dir.path().join("package.json"),
            r#"{"scripts":{"dev":"vite","web":"next dev","fixed":"vite --port 5173"}}"#,
        )
        .unwrap();

        let p_pnpm = framework::build_launch_plan("pnpm run dev", Some(dir.path()), Some("4101"), "127.0.0.1", true);
        assert_eq!(p_pnpm.framework.as_deref(), Some("vite"));
        assert_eq!(
            p_pnpm.launch,
            framework::LaunchCommand::Direct(vec![
                "pnpm".into(),
                "run".into(),
                "dev".into(),
                "--port".into(),
                "4101".into(),
                "--strictPort".into(),
                "--host".into(),
                "127.0.0.1".into(),
            ])
        );

        let p_npm = framework::build_launch_plan("npm run web", Some(dir.path()), Some("4102"), "127.0.0.1", true);
        assert_eq!(p_npm.framework.as_deref(), Some("next"));
        assert_eq!(
            p_npm.launch,
            framework::LaunchCommand::Direct(vec![
                "npm".into(),
                "run".into(),
                "web".into(),
                "--".into(),
                "-p".into(),
                "4102".into(),
                "-H".into(),
                "127.0.0.1".into(),
            ])
        );

        // Does not duplicate --port already declared inside package.json script
        let p_fixed = framework::build_launch_plan("pnpm fixed", Some(dir.path()), Some("4103"), "127.0.0.1", true);
        assert!(!p_fixed.injected_flags.contains(&"--port".to_string()));
        assert!(p_fixed.injected_flags.contains(&"--host".to_string()));

        // Unwraps cross-env, dotenv --, and leading KEY=VAL inside package.json scripts!
        fs::write(
            dir.path().join("package.json"),
            r#"{"scripts":{"cross":"cross-env NODE_ENV=development vite","dot":"dotenv -e .env -- next dev","inline":"NODE_ENV=dev vite"}}"#,
        )
        .unwrap();
        let p_cross = framework::build_launch_plan("pnpm cross", Some(dir.path()), Some("4104"), "127.0.0.1", true);
        assert_eq!(p_cross.framework.as_deref(), Some("vite"));
        assert!(p_cross.injected_flags.contains(&"--port".to_string()));

        let p_dot = framework::build_launch_plan("npm run dot", Some(dir.path()), Some("4105"), "127.0.0.1", true);
        assert_eq!(p_dot.framework.as_deref(), Some("next"));
        assert!(p_dot.injected_flags.contains(&"-p".to_string()));

        let p_inline = framework::build_launch_plan("bun run inline", Some(dir.path()), Some("4106"), "127.0.0.1", true);
        assert_eq!(p_inline.framework.as_deref(), Some("vite"));
        assert!(p_inline.injected_flags.contains(&"--strictPort".to_string()));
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
            worktrees::classify_agent_origin("/Users/dev/.gemini/antigravity/worktrees/repo/abc", false),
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
    fn resolves_deployment_prunes_deps_and_namespaces_links() {
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join(".env"), "PORT=3000\nAPP_SECRET=topsecret\n").unwrap();
        fs::write(
            dir.path().join("runtree.yaml"),
            r#"
version: 1
project: sample
services:
  db:
    command: echo db
    scope: shared
    links:
      tableplus:
        url: "postgresql://127.0.0.1:5432/db"
        app: TablePlus
  redis:
    command: echo redis
    scope: shared
    links:
      tableplus:
        url: "redis://127.0.0.1:6379"
        app: TablePlus
  api:
    dir: apps/api
    command: uvicorn main:app
    dependsOn: [db, redis]
    route:
      subdomain: api
    env:
      WEB_ORIGIN: "{{ services.web.url }}"
  web:
    dir: apps/web
    command: vite
    dependsOn: [api]
    route: true
    env:
      VITE_API: "{{ services.api.url }}"
environments:
  local:
    default: true
    envFiles: [.env]
    services: [db, redis, api, web]
  staging:
    confirm: true
    services: [api, web]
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
            "http://feat-ui.sample.localhost:1356"
        );
        assert_eq!(
            web.env.get("VITE_API").unwrap(),
            "http://feat-ui.api.sample.localhost:1356"
        );
        assert!(!web.runtime_notes.is_empty());

        // Colliding `tableplus` links should auto-namespace & emit warning
        assert!(!local_dep.link_warnings.is_empty());
        assert!(local_dep.links.iter().any(|l| l.id == "db.tableplus"));
        assert!(local_dep.links.iter().any(|l| l.id == "redis.tableplus"));

        // Staging should automatically prune db & redis from api.dependsOn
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
            "staging.feat-ui.api.sample.localhost"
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
    command: echo db
    scope: shared
    envFiles: [.env.missing.svc]
    links:
      pg:
        url: "{{ env.DATABASE_URL }}"
        app: TablePlus
        query:
          statusColor: "{{ env.color }}"
          environment: "{{ env.name }}"
      redis:
        url: "{{ env.REDIS_URL }}"
        app: TablePlus
        query:
          statusColor: "{{ env.color }}"
environments:
  local:
    default: true
    color: "2E8B57"
    envFiles: [.env, .env.missing.env]
    services: [db]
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
        assert_eq!(dep.missing_env_files, vec![".env.missing.env".to_string()]);
        assert_eq!(
            dep.services[0].missing_env_files,
            vec![".env.missing.svc".to_string()]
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
        assert!(opener::validate_link_url("postgresql://127.0.0.1:5432/app").is_ok());
        assert!(opener::validate_link_url("file:///etc/passwd").is_err());
        assert!(opener::validate_link_url("javascript:alert(1)").is_err());
    }

    #[test]
    fn only_personal_layers_authorize_custom_link_schemes() {
        let repo = TempDir::new().unwrap();
        let home = TempDir::new().unwrap();
        fs::write(repo.path().join("runtree.yaml"), r#"
version: 1
project: links
open: { trustedSchemes: [committed] }
services: { worker: { command: sleep } }
environments: { local: { services: [worker] } }
"#).unwrap();
        fs::write(repo.path().join("runtree.local.yaml"), "open: { trustedSchemes: [local] }").unwrap();
        paths::with_test_home(home.path(), || {
            let load = || config::load_config(repo.path(), repo.path(), None);
            let check = |url: &str| {
                let loaded = load().unwrap();
                opener::open_link_with_preferences(url, Some("none"), loaded.config.open.as_ref())
            };
            assert!(check("committed://target").is_err());
            assert!(check("local://target").is_err());
            fs::write(home.path().join("config.yaml"), "open: { trustedSchemes: [my-editor] }").unwrap();
            assert_eq!(check("My-Editor://target").unwrap(), opener::OpenOutcome::PrintOnly);
            assert!(check("my-editor://bad target").is_err());
            let project = paths::project_user_config_path_hint(repo.path()).unwrap();
            fs::create_dir_all(project.parent().unwrap()).unwrap();
            fs::write(&project, "open: { trustedSchemes: [my+tool] }").unwrap();
            assert!(check("my+tool://target").is_ok());
            assert!(check("my-editor://target").is_err());
            fs::write(project, "open: { trustedSchemes: [File] }").unwrap();
            assert_eq!(load().unwrap_err().code, "CONFIG_INVALID");
        });
        fs::remove_file(repo.path().join("runtree.local.yaml")).unwrap();
        let inside = repo.path().join("state");
        fs::create_dir(&inside).unwrap();
        fs::write(inside.join("config.yaml"), "open: { trustedSchemes: [editor] }").unwrap();
        paths::with_test_home(&inside, || {
            let load = || config::load_config(repo.path(), repo.path(), None);
            assert!(load().unwrap().config.open.unwrap().trusted_schemes.is_empty());
            for ext in ["yaml", "json", "jsonc"] {
                let local = repo.path().join(format!("runtree.local.{ext}"));
                fs::write(&local, r#"{"open":[["editor"],{},{}]}"#).unwrap();
                assert_eq!(load().unwrap_err().code, "CONFIG_INVALID");
                fs::remove_file(local).unwrap();
            }
        });
    }

    #[test]
    fn setup_discovery_reports_evidence_without_inventing_a_runtime() {
        let root = TempDir::new().unwrap();
        let dir = root.path();
        assert_eq!(prompt::scan_repo_hints(dir).package_manager(), "unknown");
        fs::write(dir.join("Cargo.toml"), "[workspace]\nmembers = []").unwrap();
        let rust = prompt::scan_repo_hints(dir);
        let (cfg, summary) = scaffolder::detect_starter_config(dir, "sample");
        cfg.validate().unwrap();
        assert!(summary.template && summary.services.is_empty());
        assert!(!cfg.services["app"].command.contains("npm"));
        assert!(rust.is_monorepo);
        assert_eq!(rust.package_manager(), "cargo");
        fs::write(dir.join("compose.dev.yaml"), "services: {}").unwrap();
        fs::write(dir.join("package.json"), r#"{"packageManager":"bun@1","scripts":{"worker":"secret-body"}}"#).unwrap();
        let hints = prompt::scan_repo_hints(dir);
        assert_eq!(hints.package_manager(), "mixed");
        assert!(hints.scripts["package.json"].contains("worker"));
        let setup = prompt::build_setup_prompt(dir, "sample");
        assert!(setup.contains("compose.dev.yaml") && setup.contains("worker"));
        assert!(!setup.contains("secret-body"));
    }

    #[test]
    fn starter_install_hooks_distinguish_mixed_and_conflicting_evidence() {
        let root = TempDir::new().unwrap();
        let dir = root.path();
        fs::write(dir.join("package.json"), r#"{"packageManager":"npm@10","scripts":{"dev":"vite"}}"#).unwrap();
        fs::write(dir.join("pnpm-lock.yaml"), "").unwrap();
        let starter = || scaffolder::detect_starter_config(dir, "sample").0;
        assert!(starter().worktree.post_create.is_empty());
        assert!(prompt::build_setup_prompt(dir, "sample").contains("Conflicting package managers"));
        fs::write(dir.join("package-lock.json"), "{}").unwrap();
        fs::write(dir.join("uv.lock"), "").unwrap();
        let ambiguous = starter();
        assert_eq!(ambiguous.worktree.post_create.len(), 1);
        assert_eq!(ambiguous.worktree.post_create[0].command(), "uv sync --frozen");
        assert!(ambiguous.notes.iter().any(|s| s.contains("Conflicting package managers")));
        fs::remove_file(dir.join("pnpm-lock.yaml")).unwrap();
        let mixed = starter();
        assert_eq!(mixed.worktree.post_create.len(), 2);
        assert_eq!(mixed.worktree.post_create[1].command(), "npm ci");
        assert_eq!(mixed.services["app"].command, "npm run dev");
    }

    #[test]
    fn scaffolds_monorepo_with_docker_compose() {
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join("pnpm-workspace.yaml"), "packages:\n  - apps/*\n").unwrap();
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
        fs::write(dir.path().join("apps/api/pyproject.toml"), "[project]\nname='api'\n").unwrap();

        let (cfg, summary) = scaffolder::detect_starter_config(dir.path(), "Demo App");
        assert!(summary.is_monorepo);
        assert!(summary.has_docker_compose);
        assert!(!cfg.services.contains_key("postgres"));
        assert!(!cfg.services.contains_key("redis"));
        assert!(cfg.services.values().all(|s| s.depends_on.is_empty()));
        assert!(cfg.services.contains_key("web"));
        assert!(!cfg.services.contains_key("api"));
        assert!(cfg.services["web"].route.is_none());
        assert!(cfg.environments.contains_key("local"));
        assert!(!cfg.environments.contains_key("staging"));

        // Verify multi-format serialization, idempotent .gitignore, and AGENTS.md sync
        let (f_yaml, c_yaml) = scaffolder::serialize_starter_config(&cfg, scaffolder::ConfigFormat::Yaml);
        assert_eq!(f_yaml, "runtree.yaml");
        assert!(c_yaml.contains("yaml-language-server"));

        let (f_jsonc, c_jsonc) = scaffolder::serialize_starter_config(&cfg, scaffolder::ConfigFormat::Jsonc);
        assert_eq!(f_jsonc, "runtree.jsonc");
        assert!(c_jsonc.starts_with("// runtree configuration"));

        let (f_json, c_json) = scaffolder::serialize_starter_config(&cfg, scaffolder::ConfigFormat::Json);
        assert_eq!(f_json, "runtree.json");
        assert!(serde_json::from_str::<serde_json::Value>(&c_json).is_ok());

        let (upd1, added1) = scaffolder::ensure_gitignore_entries(dir.path(), &["runtree.local.yaml", "runtree.local.json"]);
        assert!(upd1);
        assert_eq!(added1.len(), 2);
        let (upd2, added2) = scaffolder::ensure_gitignore_entries(dir.path(), &["runtree.local.yaml", "runtree.local.json"]);
        assert!(!upd2);
        assert!(added2.is_empty());

        fs::write(dir.path().join("AGENTS.md"), "# Team Rules\nKeep commits clean.\n").unwrap();
        let docs1 = skill::write_agent_docs(dir.path(), &cfg).unwrap();
        assert!(docs1.skill_path.ends_with(".agents/skills/runtree/SKILL.md"));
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
    command: echo backend
    route:
      paths: ["/api/", "/socket.io", "/api"]
    ports: [metrics]
    ready: { http: "{{ internalUrl }}/health" }
  frontend:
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
environments:
  local:
    default: true
    services: [backend, frontend]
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
        assert_eq!(dry_be.ready.as_ref().unwrap().http.as_deref(), Some("http://127.0.0.1:<backend-port>/health"));
        assert!(dry_fe.env["ENDPOINTS"].contains("<backend-metrics-port>"));
        assert!(dry_fe.links.iter().any(|l| l.url.contains("<backend-metrics-port>")));
        let task = resolver::resolve_task(&loaded.config, &dry, "show").unwrap();
        assert_eq!(task.command, "echo <backend-port> <backend-metrics-port>");
        assert!(resolver::contains_unallocated_port("https://x:<backend-metrics-port>/"));
        assert!(resolver::contains_unallocated_port("https://x:<allocated-port>/"));
        assert!(!resolver::contains_unallocated_port("https://x:1234/a-port"));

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
    fn detects_cloud_sandboxes_and_preview_urls() {
        let from_map = |pairs: &[(&str, &str)], has_docker: bool, is_macos: bool, cfg_pub: Option<&str>, cfg_bind: Option<&str>| {
            let map: std::collections::HashMap<String, String> = pairs
                .iter()
                .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                .collect();
            cloud::detect_runtime_environment_from(
                move |k| map.get(k).cloned(),
                has_docker,
                is_macos,
                1356,
                cfg_pub,
                cfg_bind,
            )
        };

        // Plain macOS desktop
        let local = from_map(&[], false, true, None, None);
        assert_eq!(local.provider, None);
        assert!(!local.is_cloud_sandbox);
        assert_eq!(local.effective_bind, "127.0.0.1");
        assert_eq!(local.public_url, None);

        // GitHub Codespaces
        let cs = from_map(&[("CODESPACE_NAME", "turbo-barnacle")], true, false, None, None);
        assert_eq!(cs.provider.as_deref(), Some("codespaces"));
        assert!(cs.is_cloud_sandbox);
        assert_eq!(cs.effective_bind, "0.0.0.0");
        assert_eq!(
            cs.public_url.as_deref(),
            Some("https://turbo-barnacle-1356.app.github.dev")
        );

        // E2B sandbox
        let e2b = from_map(&[("E2B_SANDBOX_ID", "sbx999")], true, false, None, None);
        assert_eq!(e2b.provider.as_deref(), Some("e2b"));
        assert_eq!(e2b.effective_bind, "0.0.0.0");
        assert_eq!(e2b.public_url.as_deref(), Some("https://1356-sbx999.e2b.app"));

        // Gitpod / Ona
        let gp = from_map(
            &[("GITPOD_WORKSPACE_URL", "https://abc-xyz.ws-eu.gitpod.io")],
            true,
            false,
            None,
            None,
        );
        assert_eq!(gp.provider.as_deref(), Some("gitpod"));
        assert_eq!(
            gp.public_url.as_deref(),
            Some("https://1356-abc-xyz.ws-eu.gitpod.io")
        );

        // Explicit RUNTREE_PUBLIC_URL and RUNTREE_BIND take precedence
        let overridden = from_map(
            &[
                ("E2B_SANDBOX_ID", "sbx999"),
                ("RUNTREE_PUBLIC_URL", "https://preview.example.com/"),
                ("RUNTREE_BIND", "127.0.0.1"),
            ],
            true,
            false,
            Some("https://from-config.example.com"),
            Some("0.0.0.0"),
        );
        assert_eq!(overridden.public_url.as_deref(), Some("https://preview.example.com"));
        assert_eq!(overridden.effective_bind, "127.0.0.1");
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
    command: echo api
    route:
      paths: ["/api"]
  web:
    dir: apps/web
    command: echo web
    route: true
    env:
      PUBLIC_ORIGIN: "{{ url }}"
      LOCAL_ORIGIN: "{{ localUrl }}"
      API_LOCAL: "{{ services.api.localUrl }}"
environments:
  local:
    default: true
    services: [api, web]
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
        assert_eq!(web.env.get("PUBLIC_ORIGIN").unwrap(), "https://1356-demo.e2b.app");
        assert_eq!(
            web.env.get("LOCAL_ORIGIN").unwrap(),
            "http://cloudapp.localhost:1356"
        );
        assert_eq!(
            web.env.get("API_LOCAL").unwrap(),
            "http://cloudapp.localhost:1356"
        );
        assert!(web.route.as_ref().unwrap().is_default_fallback);
    }

    #[test]
    fn expanded_framework_and_serverless_flag_injection() {
        // Cloudflare Wrangler dev vs deploy (deploy must NOT receive flags)
        for cmd in ["vite build", "next lint", "astro check", "storybook build", "ng test",
                    "wrangler deploy dev", "rails generate server", "uvicorn --help",
                    "flask --app run routes", "wrangler -c dev deploy", "vite --mode dev build",
                    "vite optimize", "flask --app api routes run"] {
            let plan = framework::build_launch_plan(cmd, None, Some("4120"), "127.0.0.1", true);
            assert!(plan.injected_flags.is_empty(), "{cmd}: {plan:?}");
        }
        let explicit = framework::build_launch_plan("next dev -p3000 -Hlocalhost", None, Some("4120"), "127.0.0.1", true);
        assert!(explicit.injected_flags.is_empty());
        for cmd in ["flask --app api run", "python3 -m flask --app=api --debug run",
                    "wrangler --config dev.toml dev", "vite ./frontend", "vite frontend",
                    "vite --mode dev ./frontend", "next dev -profile"] {
            let plan = framework::build_launch_plan(cmd, None, Some("4120"), "127.0.0.1", true);
            assert!(plan.injected_flags.iter().any(|s| s == "4120"), "{cmd}: {plan:?}");
            assert!(plan.injected_flags.iter().any(|s| s == "127.0.0.1"), "{cmd}: {plan:?}");
        }
        let p_wrangler = framework::build_launch_plan("wrangler dev", None, Some("4120"), "127.0.0.1", true);
        assert_eq!(p_wrangler.framework.as_deref(), Some("wrangler"));
        assert_eq!(p_wrangler.injected_flags, vec!["--port", "4120", "--ip", "127.0.0.1"]);

        let p_wrangler_deploy = framework::build_launch_plan("wrangler deploy", None, Some("4120"), "127.0.0.1", true);
        assert_eq!(p_wrangler_deploy.framework, None);
        assert!(p_wrangler_deploy.injected_flags.is_empty());

        // Python FastAPI, Flask, Gunicorn, Django
        let p_fastapi = framework::build_launch_plan("uv run fastapi dev app/main.py", None, Some("4121"), "127.0.0.1", true);
        assert_eq!(p_fastapi.framework.as_deref(), Some("fastapi"));
        assert_eq!(p_fastapi.injected_flags, vec!["--port", "4121", "--host", "127.0.0.1"]);

        let p_flask = framework::build_launch_plan("python3 -m flask run", None, Some("4122"), "127.0.0.1", true);
        assert_eq!(p_flask.framework.as_deref(), Some("flask"));
        assert_eq!(p_flask.injected_flags, vec!["--port", "4122", "--host", "127.0.0.1"]);

        let p_gunicorn = framework::build_launch_plan("poetry run gunicorn app:wsgi", None, Some("4123"), "127.0.0.1", true);
        assert_eq!(p_gunicorn.framework.as_deref(), Some("gunicorn"));
        assert_eq!(p_gunicorn.injected_flags, vec!["-b", "127.0.0.1:4123"]);

        let p_django = framework::build_launch_plan("python3 manage.py runserver", None, Some("4124"), "127.0.0.1", true);
        assert_eq!(p_django.framework.as_deref(), Some("django"));
        assert_eq!(p_django.injected_flags, vec!["127.0.0.1:4124"]);

        let p_django_fixed = framework::build_launch_plan("python3 manage.py runserver 0.0.0.0:8000", None, Some("4124"), "127.0.0.1", true);
        assert_eq!(p_django_fixed.framework.as_deref(), Some("django"));
        assert!(p_django_fixed.injected_flags.is_empty());

        // Ruby Rails, Storybook, Webpack, Laravel Artisan, Hugo, Eleventy
        let p_rails = framework::build_launch_plan("bundle exec rails s", None, Some("4125"), "127.0.0.1", true);
        assert_eq!(p_rails.framework.as_deref(), Some("rails"));
        assert_eq!(p_rails.injected_flags, vec!["-p", "4125", "-b", "127.0.0.1"]);

        let p_sb = framework::build_launch_plan("npx storybook dev", None, Some("4126"), "127.0.0.1", true);
        assert_eq!(p_sb.framework.as_deref(), Some("storybook"));
        assert_eq!(p_sb.injected_flags, vec!["-p", "4126", "--host", "127.0.0.1"]);

        let p_wp = framework::build_launch_plan("npx webpack serve", None, Some("4127"), "127.0.0.1", true);
        assert_eq!(p_wp.framework.as_deref(), Some("webpack"));
        assert_eq!(p_wp.injected_flags, vec!["--port", "4127", "--host", "127.0.0.1"]);

        let p_artisan = framework::build_launch_plan("php artisan serve", None, Some("4128"), "127.0.0.1", true);
        assert_eq!(p_artisan.framework.as_deref(), Some("artisan"));
        assert_eq!(p_artisan.injected_flags, vec!["--port=4128", "--host=127.0.0.1"]);

        let p_hugo = framework::build_launch_plan("hugo server -D", None, Some("4129"), "127.0.0.1", true);
        assert_eq!(p_hugo.framework.as_deref(), Some("hugo"));
        assert_eq!(p_hugo.injected_flags, vec!["--port", "4129", "--bind", "127.0.0.1"]);

        let p_11ty = framework::build_launch_plan("npx eleventy --serve", None, Some("4130"), "127.0.0.1", true);
        assert_eq!(p_11ty.framework.as_deref(), Some("eleventy"));
        assert_eq!(p_11ty.injected_flags, vec!["--port=4130"]);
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
  postCreate:
    - "echo created {{ project }}_{{ worktree.dbSlug }}_slot{{ worktree.slot }}"
  preRemove:
    - "echo dropped {{ worktree.dbSlug }}"
services:
  postgres:
    command: "echo pg on {{ ports.db }}"
    ports:
      db: auto
      metrics: 9187
    env:
      COMPOSE_PROJECT_NAME: "{{ project }}_{{ worktree.dbSlug }}"
  api:
    command: "echo api"
    dependsOn: [postgres]
    env:
      DATABASE_URL: "postgresql://pg:pg@127.0.0.1:{{ services.postgres.ports.db }}/{{ project }}_{{ worktree.dbSlug }}"
      METRICS_PORT: "{{ services.postgres.ports.metrics }}"
      SLOT_NUM: "{{ worktree.slot }}"
environments:
  local:
    default: true
    services: [postgres, api]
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
        assert_eq!(pg.env.get("COMPOSE_PROJECT_NAME").unwrap(), "dbiso_feat_auth_v2");
        assert_eq!(pg.env.get("RUNTREE_WORKTREE_DB_SLUG").unwrap(), "feat_auth_v2");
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
        assert_eq!(hook_env.get("RUNTREE_WORKTREE_DB_SLUG").unwrap(), "feat_auth_v2");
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
envPassthrough: [AWS_PROFILE]
services:
  api:
    command: echo api
    envPassthrough: [VOLTA_HOME]
    route:
      paths: ["/api", "/socket.io"]
  hidden:
    command: echo hidden
    route:
      paths: ["/internal"]
      link: false
  web:
    command: echo web
    route: true
environments:
  local:
    default: true
    services: [api, hidden, web]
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
        assert_eq!(api_link.url, "http://linkapp.localhost:1356/api");
        // `hidden` opted out via `route.link: false`
        assert!(dep.links.iter().all(|l| l.id != "hidden"));
        // `web` auto-links to root
        let web_link = dep.links.iter().find(|l| l.id == "web").unwrap();
        assert_eq!(web_link.url, "http://linkapp.localhost:1356");
        // Merged `envPassthrough`
        let api_svc = dep.services.iter().find(|s| s.id == "api").unwrap();
        assert_eq!(
            api_svc.env_passthrough,
            vec!["AWS_PROFILE".to_string(), "VOLTA_HOME".to_string()]
        );
    }

    #[test]
    fn preflight_detects_missing_and_broken_runtime_shims() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new().unwrap();
        let bin_dir = dir.path().join("bin");
        fs::create_dir_all(&bin_dir).unwrap();

        // Create a broken `pnpm` shim that exits 1 with MODULE_NOT_FOUND on `--version`
        let fake_pnpm = bin_dir.join("pnpm");
        fs::write(
            &fake_pnpm,
            "#!/bin/sh\necho 'Error: Cannot find module corepack (MODULE_NOT_FOUND)' >&2\nexit 1\n",
        )
        .unwrap();
        fs::set_permissions(&fake_pnpm, fs::Permissions::from_mode(0o755)).unwrap();

        let empty_env = std::collections::BTreeMap::new();
        let broken = framework::check_service_binary_preflight(
            "server",
            "pnpm dev",
            dir.path(),
            &empty_env,
            Some(&bin_dir.to_string_lossy()),
        );
        assert!(!broken.ok);
        assert!(
            broken.error.as_deref().unwrap_or("").contains("MODULE_NOT_FOUND"),
            "expected MODULE_NOT_FOUND in preflight error: {broken:?}"
        );

        let missing = framework::check_service_binary_preflight(
            "api",
            "definitely-missing-runtree-bin-xyz",
            dir.path(),
            &empty_env,
            Some(&bin_dir.to_string_lossy()),
        );
        assert!(!missing.ok);
        assert!(missing.resolved_path.is_none());

        let valid = framework::check_service_binary_preflight(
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
            err.details.as_ref().and_then(|d| d.get("sandboxRestricted")),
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
    command: "echo api"
    route: true
    ready:
      http: "{{ internalUrl }}/health"
      headers:
        X-Check-Env: "{{ env.name }}"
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
environments:
  local:
    default: true
    services: [api]
    verify:
      api-json:
        http: "{{ services.api.internalUrl }}/health"
        json:
          status: "ok"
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
        assert_eq!(ready.body_not_contains, vec!["Something went wrong", "degraded"]);
        assert_eq!(ready.json.get("meta.project").unwrap(), &serde_json::json!("v4app"));
        // interpolate: false preserves `${x}` verbatim!
        assert!(ready.command.as_deref().unwrap().contains("${x}"));

        // Verify checks merge root + env cleanly
        assert_eq!(resolved.verify.len(), 2);
        let api_chk = resolved.verify.iter().find(|v| v.id == "api-json").unwrap();
        assert_eq!(api_chk.http.as_deref(), Some("http://127.0.0.1:4321/health"));
        assert_eq!(api_chk.json.get("status").unwrap(), &serde_json::json!("ok"));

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
        assert!(raw_task.command.contains("${process.env.RUNTREE_PROJECT} {{ untouched }}"));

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
    command: echo hi
tasks:
  escape:
    file: ../outside.sh
environments:
  local:
    services: [api]
"#;
        let bad_cfg: RuntreeConfig = serde_yaml_ng::from_str(bad_yaml).unwrap();
        assert!(bad_cfg.validate().is_err());
    }

    #[test]
    fn write_agent_docs_tracks_created_unchanged_and_updated_diffs() {
        use runtree_protocol::{EnvironmentConfig, RuntreeConfig};
        use std::collections::BTreeMap;

        let dir = TempDir::new().unwrap();
        let yaml = r#"
version: 1
project: diffdemo
services:
  web:
    command: echo web
environments:
  local:
    default: true
    services: [web]
"#;
        let mut cfg: RuntreeConfig = serde_yaml_ng::from_str(yaml).unwrap();
        let first = skill::write_agent_docs(dir.path(), &cfg).unwrap();
        assert!(first.updated_skill);
        assert!(first.updated_agents_md);
        assert!(first.changes.iter().all(|c| c.status == "created"));

        let second = skill::write_agent_docs(dir.path(), &cfg).unwrap();
        assert!(!second.updated_skill);
        assert!(!second.updated_agents_md);
        assert!(second.changes.iter().all(|c| c.status == "unchanged"));

        // Add a staging env -> SKILL.md should be "updated" with `+ - `staging`...` in diff preview!
        cfg.environments.insert(
            "staging".into(),
            EnvironmentConfig {
                default: None,
                description: Some("Staging env".into()),
                color: None,
                services: vec!["web".into()],
                env_files: vec![],
                env_command: None,
                env: BTreeMap::new(),
                env_json: BTreeMap::new(),
                env_json_patch: BTreeMap::new(),
                links: BTreeMap::new(),
                service_overrides: BTreeMap::new(),
                verify: BTreeMap::new(),
                confirm: true,
            },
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
                .any(|line| line.starts_with("+ ") && line.contains("`staging`")),
            "expected staging diff line, got: {:?}",
            skill_change.preview
        );
    }

    #[test]
    fn setup_and_debug_prompts_detect_repo_hints_and_include_key_checklists() {
        let dir = TempDir::new().unwrap();
        let apps_server = dir.path().join("apps/server");
        let apps_client = dir.path().join("apps/client");
        fs::create_dir_all(&apps_server).unwrap();
        fs::create_dir_all(&apps_client).unwrap();
        fs::write(dir.path().join(".env.example"), "APP_URL=http://localhost:3000\n").unwrap();
        fs::write(dir.path().join("Procfile"), "worker: pnpm worker\n").unwrap();
        fs::write(
            apps_server.join("package.json"),
            r#"{"name":"server","dependencies":{"typeorm":"^0.3.0"},"scripts":{"dev":"nest start --watch"}}"#,
        )
        .unwrap();
        fs::write(
            apps_client.join("package.json"),
            r#"{"name":"client","dependencies":{"vite":"^5.0.0"},"scripts":{"dev":"vite"}}"#,
        )
        .unwrap();
        fs::write(apps_client.join("vite.config.ts"), "export default {};").unwrap();
        fs::create_dir_all(dir.path().join("node_modules")).unwrap();
        fs::create_dir_all(apps_client.join(".next/cache")).unwrap();
        fs::create_dir_all(dir.path().join("packages/common/node_modules")).unwrap();
        fs::create_dir_all(apps_server.join(".venv")).unwrap();
        std::os::unix::fs::symlink("../../node_modules", apps_server.join("node_modules")).unwrap();

        let setup = prompt::build_setup_prompt(dir.path(), "my-app");
        // Repo-aware detected snapshot lines
        assert!(setup.contains("Detected env files: `.env.example`"), "setup={setup}");
        assert!(!setup.contains("typeorm"));
        assert!(setup.contains("deterministic infrastructure primitives"));
        assert!(
            setup.contains("Detected frontend/proxy configs: `apps/client/vite.config.ts`"),
            "setup={setup}"
        );
        assert!(setup.contains("Detected `Procfile`"), "setup={setup}");
        let candidates = setup
            .lines()
            .find(|line| line.contains("`worktree.clone` candidates"))
            .unwrap();
        assert!(candidates.contains("`node_modules`"));
        assert!(candidates.contains("apps/client/.next/cache"));
        assert!(candidates.contains("packages/common/node_modules"));
        assert!(!candidates.contains("apps/server"));

        // Strict zero-source-change contract, stack-agnostic guidance, & properly rendered template syntax
        for expected in [
            "ZERO-SOURCE-CHANGE CONTRACT (STRICT)",
            "The **only** repository file you may create or modify is **`runtree.yaml`**",
            "Never silently modify application code to make verification pass",
            "Phase 4 — Repository Integrity Check",
            "git status --short",
            "mode: direct",
            "envJson:",
            "envJsonPatch:",
            "prerequisites:",
            "idempotent",
            "Copy-on-Write",
            "skipOnClone: false",
            "worktree.postCreate",
            "runtree wt setup --dry-run --json",
            "re-running `runtree start --compact --json`",
            "Single-File Principle",
            "interpolate: false",
            "verify:",
            "### Done Criteria",
        ] {
            assert!(setup.contains(expected), "setup prompt missing `{expected}`");
        }
        assert!(
            !setup.contains("{{{{"),
            "setup prompt leaked unescaped quadrupled braces"
        );

        let debug = prompt::build_debug_prompt(
            "my-app",
            "feat-auth",
            "local",
            Some("server"),
            r#"{"ok":true}"#,
            Some("ERROR db missing"),
        );
        for expected in [
            "runtree doctor --services --json",
            "--plain --grep error",
            "runtree verify",
            "details.lastFailure",
            "details.listeningPorts",
            "--state-dir /tmp/runtree",
        ] {
            assert!(debug.contains(expected), "debug prompt missing `{expected}`");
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
envFiles: [.env]
env:
  APP_URL: "{{ services.web.url }}"
  ROOT_SHARED: "from_root"
services:
  web:
    command: "echo web"
    beforeStart: [init]
    route: true
    env:
      REDIS_DB: "{{ worktree.slot % 16 }}"
tasks:
  init:
    envFrom: web
    shell: node --input-type=module
    interpolate: false
    command: "console.log(process.env.DATABASE_URL)"
environments:
  local:
    default: true
    env:
      ROOT_SHARED: "from_local"
    services: [web]
  staging:
    confirm: true
    serviceOverrides:
      web:
        beforeStart: []
    services: [web]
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
        // Precedence: env_cfg.env > root env > .env
        assert_eq!(web.env.get("SHARED_FROM_DOTENV").unwrap(), "from_dotenv");
        assert_eq!(web.env.get("ROOT_SHARED").unwrap(), "from_local");
        assert_eq!(
            web.env.get("APP_URL").unwrap(),
            "http://feat-slot-17.v5demo.localhost:1356"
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

        // Staging clears beforeStart: [] cleanly AND still inherits root APP_URL + ROOT_SHARED!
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
        assert_eq!(staging.services[0].env.get("ROOT_SHARED").unwrap(), "from_root");

        // Task resolve_task_with_overrides applies --set KEY=VAL and propagates shell
        let task = resolver::resolve_task_with_overrides(
            &cfg,
            &local,
            "init",
            &BTreeMap::from([("DATABASE_URL".into(), "postgres://scratch".into())]),
        )
        .unwrap();
        assert_eq!(task.shell.as_deref(), Some("node --input-type=module"));
        assert_eq!(task.env.get("DATABASE_URL").unwrap(), "postgres://scratch");

        // Docs sectioning
        let sections = docs::list_doc_sections();
        assert!(sections.contains(&"routing"));
        assert!(sections.contains(&"tasks"));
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
        assert!(snap.listeners.iter().any(|s| s.pid == std::process::id() && s.port == port),
            "missing native listener: {:?}", snap.probe_warning);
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
    command: "echo pg"
    scope: shared
    detect: { port: 55432, process: "/postgres|docker/i", matchCwd: false }
    ready: { tcp: "127.0.0.1:55432" }
  worker:
    command: "echo worker"
    detect: { process: "celery", matchCwd: false }
environments:
  local:
    default: true
    services: [postgres, worker]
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
envFiles: [.env]
env:
  APP_SECRET: "${APP_SECRET:-fallback_secret}"
services:
  postgres:
    command: "echo pg"
    scope: shared
    detect: { port: 5432, matchCwd: false }
    ready:
      tcp: "127.0.0.1:5432"
      dir: apps/server
      envFrom: server
      command: "echo checking {{ env.SERVER_ONLY_VAR }}"
  redis:
    command: "echo redis"
    scope: shared
    detect: { port: 6379, matchCwd: false }
    ready:
      tcp: "127.0.0.1:6379"
      tcpSend: "PING\r\n"
      tcpExpect: "+PONG"
  server:
    dir: apps/server
    command: "echo server"
    dependsOn: [postgres, redis]
    afterReady: [seed]
    route: true
    env:
      SERVER_ONLY_VAR: "hello_from_server"
tasks:
  seed:
    command: "echo seed"
environments:
  local:
    default: true
    services: [postgres, redis, server]
  staging-req-file:
    confirm: true
    envFiles: [{ path: ".env.staging", required: true }]
    serviceOverrides:
      server: { afterReady: [] }
    services: [server]
  staging-req-var:
    confirm: true
    env:
      DATABASE_URL: "${STAGING_DB_URL:?Set STAGING_DB_URL in .env.staging}"
    services: [server]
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
        assert_eq!(local.runtree_env.get("RUNTREE_PORT_POSTGRES").map(String::as_str), Some("5432"));
        assert!(!local.runtree_env.contains_key("RUNTREE_INTERNAL_URL_POSTGRES"));
        assert!(!local.runtree_env.contains_key("RUNTREE_INTERNAL_URL_REDIS"));
        // Routed HTTP `server` DOES have `RUNTREE_INTERNAL_URL_SERVER`
        assert!(local.runtree_env.contains_key("RUNTREE_INTERNAL_URL_SERVER"));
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
        assert_eq!(details["scope"], "environments.staging-req-file.envFiles");
        assert_eq!(details["searchedPaths"].as_array().unwrap().len(), 1);
        assert!(!details.contains_key("service"));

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
        assert!(err_var.message.contains("Set STAGING_DB_URL in .env.staging"));
        let details = err_var.details.unwrap();
        assert_eq!(details["scope"], "environments.staging-req-var");
        assert_eq!(details["variable"], "STAGING_DB_URL");
    }

    #[test]
    fn sandbox_permission_error_detector_catches_corepack_and_erofs() {
        use crate::framework::looks_like_sandbox_permission_error;

        assert!(looks_like_sandbox_permission_error(
            "Error: EROFS: read-only file system, mkdir '/Users/dev/.cache/node/corepack'"
        ));
        assert!(looks_like_sandbox_permission_error(
            "Corepack is about to download pnpm: Error: fetch failed (ENOTFOUND registry.npmjs.org)"
        ));
        assert!(looks_like_sandbox_permission_error("EPERM: operation not permitted"));
        assert!(!looks_like_sandbox_permission_error(
            "Error: Cannot find module './broken-local-file.js'"
        ));
    }

    #[test]
    fn workspace_filter_commands_inject_framework_flags_across_package_managers() {
        let dir = TempDir::new().unwrap();
        let client_dir = dir.path().join("apps/client");
        fs::create_dir_all(&client_dir).unwrap();
        fs::write(
            dir.path().join("package.json"),
            r#"{"name":"root-monorepo","scripts":{"dev":"echo root-only"}}"#,
        )
        .unwrap();
        fs::write(
            client_dir.join("package.json"),
            r#"{"name":"@docmost/client","scripts":{"dev":"vite"}}"#,
        )
        .unwrap();

        let cases = [
            ("pnpm --filter ./apps/client run dev", false),
            ("pnpm -F @docmost/client dev", false),
            ("pnpm --dir apps/client run dev", false),
            ("npm -w apps/client run dev", true),
            ("npm --workspace @docmost/client run dev", true),
            ("yarn --cwd apps/client dev", false),
            ("yarn workspace @docmost/client dev", false),
            ("bun --cwd apps/client run dev", false),
        ];

        for (cmd, expects_npm_sep) in cases {
            let plan = framework::build_launch_plan(
                cmd,
                Some(dir.path()),
                Some("4123"),
                "127.0.0.1",
                true,
            );
            assert_eq!(
                plan.framework.as_deref(),
                Some("vite"),
                "expected vite detection for `{cmd}`, got: {plan:?}"
            );
            assert!(
                plan.injected_flags.iter().any(|f| f == "--port"),
                "expected --port injected for `{cmd}`, got: {:?}",
                plan.injected_flags
            );
            let display = plan.launch.display_string();
            assert!(
                display.contains("--port 4123") && display.contains("--strictPort"),
                "expected injected flags in `{display}` for `{cmd}`"
            );
            if expects_npm_sep {
                assert!(
                    display.contains(" -- --port 4123"),
                    "expected `--` separator for npm command `{display}`"
                );
            }
        }

        // Non-existent workspace filter must NOT fall back to root package.json
        let missing = framework::build_launch_plan(
            "pnpm --filter ./apps/nonexistent run dev",
            Some(dir.path()),
            Some("4123"),
            "127.0.0.1",
            true,
        );
        assert!(missing.framework.is_none());
        assert!(missing.injected_flags.is_empty());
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
    command: "echo server"
    route: true
    links:
      db: "postgresql://127.0.0.1:5432/{{ project }}_{{ worktree.dbSlug }}"
      docs: "{{ url }}/docs"
environments:
  local:
    default: true
    services: [server]
  staging-clear-all:
    services: [server]
    serviceOverrides:
      server:
        links: {}
  staging-drop-one:
    services: [server]
    serviceOverrides:
      server:
        links:
          db: null
          extra: "https://staging.example.com/status"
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
        let local_ids: Vec<&str> = local.services[0].links.iter().map(|l| l.id.as_str()).collect();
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
        let ids: Vec<&str> = dropped.services[0].links.iter().map(|l| l.id.as_str()).collect();
        assert!(!ids.contains(&"db"), "db should be removed via null: {ids:?}");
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
envFiles: [.env]
services:
  server:
    command: "echo server"
    env:
      DATABASE_URL: "postgresql://127.0.0.1:5432/{{ project }}_{{ worktree.dbSlug }}"
    ready:
      interpolate: false
      command: "node -e 'console.log(`$${process.env.DATABASE_URL}`)'"
  client:
    command: "echo client"
    envExclude:
      - DATABASE_URL
      - POSTGRES_*
      - REDIS_URL
    env:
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
environments:
  local:
    default: true
    env:
      REDIS_URL: "redis://127.0.0.1:6379/0"
    services: [server, client]
  staging-shadowed:
    confirm: true
    envFiles: [{ path: ".env.staging", required: true }]
    env:
      DATABASE_URL: "${STAGING_DB_URL:?Set STAGING_DB_URL in .env.staging}"
    services: [server, client]
  staging-clean:
    confirm: true
    envFiles: [{ path: ".env.staging", required: true }]
    env:
      DATABASE_URL: "${STAGING_DB_URL:?Set STAGING_DB_URL in .env.staging}"
    serviceOverrides:
      server:
        env:
          DATABASE_URL: "${STAGING_DB_URL:?Set STAGING_DB_URL in .env.staging}"
    services: [server, client]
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
        assert_eq!(client.env.get("PUBLIC_FLAG").map(String::as_str), Some("yes"));
        assert_eq!(client.env.get("CLIENT_ONLY").map(String::as_str), Some("1"));

        // 2. `$${` inside `interpolate: false` triggers `config_warnings` for `bad-escape` and `server` ready, NOT `good-escape`
        assert!(
            local.config_warnings.iter().any(|w| w.contains("bad-escape")),
            "expected bad-escape warning: {:?}",
            local.config_warnings
        );
        assert!(
            local.config_warnings.iter().any(|w| w.contains("Service \"server\" ready")),
            "expected ready warning: {:?}",
            local.config_warnings
        );
        assert!(
            !local.config_warnings.iter().any(|w| w.contains("good-escape")),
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
        assert_eq!(stg_shadowed.missing_required_env_files, vec![".env.staging"]);
        assert_eq!(stg_shadowed.missing_required_env_vars, vec!["STAGING_DB_URL"]);
        assert!(
            stg_shadowed
                .env_warnings
                .iter()
                .any(|w| w.contains("shadowed by `services.server.env.DATABASE_URL`")),
            "expected shadowing warning, got: {:?}",
            stg_shadowed.env_warnings
        );

        // 5. Once `serviceOverrides.server.env.DATABASE_URL` is explicit, shadowing warning disappears!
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
            !stg_clean.env_warnings.iter().any(|w| w.contains("shadowed")),
            "override should clear shadowing warning: {:?}",
            stg_clean.env_warnings
        );
        let srv_clean = stg_clean.services.iter().find(|s| s.id == "server").unwrap();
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
    command: echo web
    route: true
environments:
  local:
    default: true
    services: [web]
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

        let loaded = config::load_config(&wt_dir, std::path::Path::new(&ctx.repo_root), None)
            .unwrap();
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
            "http://feat-sandbox.heylio.localhost:1356",
            "sandboxed linked worktree must keep its own non-colliding hostname"
        );
    }

    #[test]
    fn scaffolder_detects_top_level_frontend_backend_lockfiles_and_env_copy_hooks() {
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join(".env"), "ROOT_VAR=1\n").unwrap();
        let fe = dir.path().join("frontend");
        let be = dir.path().join("backend");
        fs::create_dir_all(&fe).unwrap();
        fs::create_dir_all(&be).unwrap();
        fs::write(
            fe.join("package.json"),
            r#"{"name":"frontend","scripts":{"dev":"vite"},"dependencies":{"react":"^19"}}"#,
        )
        .unwrap();
        fs::write(fe.join("pnpm-lock.yaml"), "lockfileVersion: '9.0'\n").unwrap();
        fs::write(fe.join(".env.local"), "VITE_API=http://localhost:8000\n").unwrap();
        fs::write(be.join("pyproject.toml"), "[project]\nname = 'backend'\n").unwrap();
        fs::write(be.join("uv.lock"), "version = 1\n").unwrap();
        fs::write(be.join(".env"), "DATABASE_URL=postgresql://localhost/app\n").unwrap();

        let (cfg, _summary) = scaffolder::detect_starter_config(dir.path(), "HeyLio");
        assert!(cfg.services.contains_key("frontend"));
        assert!(!cfg.services.contains_key("backend"));
        assert_eq!(cfg.services["frontend"].command, "pnpm run dev");
        assert!(cfg.worktree.copy.contains(&".env".to_string()));
        assert!(cfg.worktree.copy.contains(&"frontend/.env.local".to_string()));
        assert!(cfg.worktree.copy.contains(&"backend/.env".to_string()));
        assert!(
            cfg.worktree.post_create.contains(
                &runtree_protocol::PostCreateHook::Command(
                    "cd frontend && pnpm install --frozen-lockfile".to_string()
                )
            ),
            "postCreate={:?}",
            cfg.worktree.post_create
        );
        assert!(
            cfg.worktree.post_create.contains(
                &runtree_protocol::PostCreateHook::Command(
                    "cd backend && uv sync --frozen".to_string()
                )
            ),
            "postCreate={:?}",
            cfg.worktree.post_create
        );
        assert!(
            cfg.worktree.symlink.is_empty(),
            "scaffolder must never auto-populate worktree.symlink"
        );

        let setup_prompt = prompt::build_setup_prompt(dir.path(), "HeyLio");
        assert!(
            setup_prompt.contains("Detected lockfiles:"),
            "expected lockfile hint in setup prompt"
        );
        assert!(setup_prompt.contains("backend/.env"));
        assert!(setup_prompt.contains("worktree.postCreate"));
    }

    #[test]
    fn worktreeinclude_fallback_copies_only_gitignored_matches_and_respects_negation() {
        let dir = TempDir::new().unwrap();
        let run_git = |args: &[&str]| {
            let st = std::process::Command::new("git")
                .args(args)
                .current_dir(dir.path())
                .status()
                .unwrap();
            assert!(st.success(), "git {args:?} failed");
        };
        run_git(&["init", "-b", "main"]);
        run_git(&["config", "user.email", "dev@example.com"]);
        run_git(&["config", "user.name", "Dev"]);

        fs::write(dir.path().join(".gitignore"), ".env\n**/.env\n*.secret\n").unwrap();
        fs::write(
            dir.path().join(".worktreeinclude"),
            "# local secrets\n.env\n**/.env\n*.secret\n!skip.secret\ntracked.txt\n",
        )
        .unwrap();
        fs::write(dir.path().join("tracked.txt"), "tracked\n").unwrap();
        run_git(&["add", ".gitignore", ".worktreeinclude", "tracked.txt"]);
        run_git(&["commit", "-m", "init"]);

        // Create gitignored files
        fs::write(dir.path().join(".env"), "A=1\n").unwrap();
        fs::create_dir_all(dir.path().join("backend")).unwrap();
        fs::write(dir.path().join("backend/.env"), "B=2\n").unwrap();
        fs::write(dir.path().join("keep.secret"), "S=1\n").unwrap();
        fs::write(dir.path().join("skip.secret"), "S=2\n").unwrap();

        let (entries, raw) = worktrees::resolve_worktreeinclude_entries(dir.path());
        assert!(raw.is_some());
        assert!(entries.contains(&".env".to_string()), "entries={entries:?}");
        assert!(
            entries.contains(&"backend/.env".to_string()),
            "entries={entries:?}"
        );
        assert!(
            entries.contains(&"keep.secret".to_string()),
            "entries={entries:?}"
        );
        assert!(
            !entries.contains(&"skip.secret".to_string()),
            "negated pattern must be excluded: {entries:?}"
        );
        assert!(
            !entries.contains(&"tracked.txt".to_string()),
            "tracked files must NEVER be returned by .worktreeinclude: {entries:?}"
        );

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
    command: "/opt/homebrew/bin/node /Users/alice/dev/server.js"
    links:
      db:
        app: TablePlus
        url: "postgresql://postgres:pw@127.0.0.1:5432/app"
      cache:
        url: "redis://127.0.0.1:6379/0"
environments:
  local:
    default: true
    services: [api]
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
    command: "node server.js"
environments:
  local:
    default: true
    services: [api]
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
            resolved.services[0].env.get("NODE_EXTRA_CA_CERTS").map(String::as_str),
            Some(ca)
        );

        // OpenPreferencesConfig precedence: schemes > apps > repo app, and "none" -> PrintOnly
        let prefs = runtree_protocol::OpenPreferencesConfig {
            trusted_schemes: vec![],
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
            opener::open_link_target("redis://127.0.0.1:6379/0", Some("none")).unwrap(),
            opener::OpenOutcome::PrintOnly
        );
    }

    #[test]
    fn missing_env_template_detection_finds_example_siblings_and_hints_required() {
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join(".env.example"), "APP_SECRET=changeme\n").unwrap();
        fs::create_dir_all(dir.path().join("apps/api")).unwrap();
        fs::write(dir.path().join("apps/api/.env.sample"), "API_KEY=demo\n").unwrap();

        let yaml = r#"
version: 1
project: tpldemo
envFiles: [.env]
services:
  api:
    dir: apps/api
    envFiles: [.env]
    command: "echo api"
environments:
  local:
    default: true
    services: [api]
  staging:
    envFiles: [{ path: ".env.staging", required: true }]
    services: [api]
"#;
        let cfg: runtree_protocol::RuntreeConfig = serde_yaml_ng::from_str(yaml).unwrap();
        let pairs = worktrees::find_missing_env_template_pairs(&cfg, dir.path());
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
            resolved.missing_env_templates.get(".env").map(String::as_str),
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
envFiles: [.env]
services:
  db:
    command: "echo db"
    scope: shared
  web:
    command: "echo web"
    dependsOn: [db]
    route: true
worktree:
  copy: [".env"]
  postCreate: ["echo install"]
environments:
  local:
    default: true
    services: [db, web]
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

        let onboard = prompt::build_onboard_prompt(dir.path(), dir.path(), &wt, &cfg, &cfg_path);
        assert!(onboard.contains("Do NOT rewrite `runtree.yaml`"));
        assert!(onboard.contains(".env.example"));
        assert!(onboard.contains("~/.runtree/config.yaml"));
        assert!(onboard.contains("runtree wt setup"));
        assert!(onboard.contains("runtree doctor --services --json"));

        let skill_md = skill::render_agent_skill(&cfg);
        assert!(skill_md.contains("First-Time Machine Onboarding (Fresh Clone)"));
        assert!(skill_md.contains("onboarding a new developer machine"));
        assert!(skill_md.contains("~/.runtree/config.yaml"));
        assert!(skill_md.contains("runtree wt setup --from-example --json"));

        let agents_snippet = skill::build_agents_md_snippet(&cfg);
        assert!(agents_snippet.contains("First-time machine setup (fresh clone)"));
        assert!(agents_snippet.contains("~/.runtree/config.yaml"));
    }

    #[test]
    fn service_preflight_honors_external_reuse_when_binary_missing() {
        let dir = TempDir::new().unwrap();
        let env = std::collections::BTreeMap::new();
        let missing = framework::check_service_binary_preflight_with_external(
            "postgres",
            "definitely-missing-docker-bin-xyz run postgres:18",
            dir.path(),
            &env,
            Some("/usr/bin:/bin"),
            None,
        );
        assert!(!missing.ok);
        assert_eq!(missing.status, "missing");

        let reused = framework::check_service_binary_preflight_with_external(
            "postgres",
            "definitely-missing-docker-bin-xyz run postgres:18",
            dir.path(),
            &env,
            Some("/usr/bin:/bin"),
            Some("external postgres on :5432"),
        );
        assert!(reused.ok);
        assert_eq!(reused.status, "reused_external");
        assert!(reused.version.as_deref().unwrap_or("").contains("5432"));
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
envFiles: ["../outside.env"]
services:
  web:
    command: "echo web"
environments:
  local:
    default: true
    services: [web]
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
envFiles: [".env"]
services:
  web:
    command: "echo web"
environments:
  local:
    default: true
    services: [web]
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
    fn post_create_noninteractive_pnpm_flag_injection_and_prompt_detection_work() {
        assert_eq!(
            worktrees::prepare_post_create_command("pnpm install --frozen-lockfile", true),
            "pnpm --config.confirmModulesPurge=false install --frozen-lockfile"
        );
        assert_eq!(
            worktrees::prepare_post_create_command(
                "pnpm --dir frontend install --frozen-lockfile",
                true
            ),
            "pnpm --config.confirmModulesPurge=false --dir frontend install --frozen-lockfile"
        );
        assert_eq!(
            worktrees::prepare_post_create_command(
                "cd frontend && corepack pnpm i --frozen-lockfile",
                true
            ),
            "cd frontend && corepack pnpm --config.confirmModulesPurge=false i --frozen-lockfile"
        );
        // Non-install subcommands, already-configured commands, and injectFlags=false stay untouched
        assert_eq!(
            worktrees::prepare_post_create_command("pnpm --dir frontend run build", true),
            "pnpm --dir frontend run build"
        );
        assert_eq!(
            worktrees::prepare_post_create_command(
                "pnpm --config.confirmModulesPurge=false install",
                true
            ),
            "pnpm --config.confirmModulesPurge=false install"
        );
        assert_eq!(
            worktrees::prepare_post_create_command("pnpm install --frozen-lockfile", false),
            "pnpm install --frozen-lockfile"
        );

        // Prompt abort detection
        assert!(matches!(
            worktrees::inspect_post_create_output_for_prompts(
                "? The modules directory at \"frontend/node_modules\" will be removed and reinstalled from scratch. Proceed? (Y/n) ‣ true\nAborted."
            ),
            worktrees::NonInteractivePromptCheck::Warning(_)
        ));
        assert!(matches!(
            worktrees::inspect_post_create_output_for_prompts(
                "ERR_PNPM_ABORTED_REMOVE_MODULES_DIR_NO_TTY Cannot remove node_modules without TTY"
            ),
            worktrees::NonInteractivePromptCheck::Aborted(_)
        ));
        assert!(matches!(
            worktrees::inspect_post_create_output_for_prompts(
                "Do you want to continue? [Y/n] continuing with default"
            ),
            worktrees::NonInteractivePromptCheck::Warning(_)
        ));
        assert_eq!(
            worktrees::inspect_post_create_output_for_prompts(
                "Lockfile is up to date, resolution step is skipped\nDone in 412ms"
            ),
            worktrees::NonInteractivePromptCheck::Clean
        );
    }

    #[test]
    fn post_create_input_inference_covers_monorepo_package_managers() {
        let pnpm_inputs =
            worktrees::infer_post_create_inputs("pnpm --dir frontend install --frozen-lockfile");
        assert!(pnpm_inputs.contains(&"pnpm-lock.yaml".to_string()));
        assert!(pnpm_inputs.contains(&".npmrc".to_string()));
        assert!(pnpm_inputs.contains(&"frontend/pnpm-lock.yaml".to_string()));
        assert!(pnpm_inputs.contains(&"frontend/.npmrc".to_string()));

        let uv_inputs = worktrees::infer_post_create_inputs("uv sync --frozen --directory backend");
        assert!(uv_inputs.contains(&"backend/uv.lock".to_string()));
        assert!(uv_inputs.contains(&"backend/pyproject.toml".to_string()));

        let bun_inputs =
            worktrees::infer_post_create_inputs("cd apps/web && bun install --frozen-lockfile");
        assert!(bun_inputs.contains(&"apps/web/bun.lock".to_string()));
        assert!(bun_inputs.contains(&"apps/web/bun.lockb".to_string()));
        assert!(bun_inputs.contains(&"apps/web/bunfig.toml".to_string()));

        let npm_inputs = worktrees::infer_post_create_inputs("npm --prefix client ci");
        assert!(npm_inputs.contains(&"client/package-lock.json".to_string()));
        assert!(npm_inputs.contains(&"client/.npmrc".to_string()));

        let cargo_inputs = worktrees::infer_post_create_inputs(
            "cargo fetch --manifest-path crates/api/Cargo.toml",
        );
        assert!(cargo_inputs.contains(&"crates/api/Cargo.lock".to_string()));

        let go_inputs = worktrees::infer_post_create_inputs("cd services/auth && go mod download");
        assert!(go_inputs.contains(&"services/auth/go.sum".to_string()));
        assert!(go_inputs.contains(&"services/auth/go.mod".to_string()));

        let bundle_inputs = worktrees::infer_post_create_inputs("bundle install");
        assert!(bundle_inputs.contains(&"Gemfile.lock".to_string()));
    }

    #[test]
    fn direct_mode_routing_origins_flag_injection_and_no_local_ca() {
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
    command: "npm start"
    route:
      portVar: PORT
  webapp:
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
environments:
  staging:
    default: true
    services: [backend, webapp]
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
        assert_eq!(web.env.get("SELF_ORIGIN").unwrap(), "https://local.condens.io:4342");
        assert_eq!(web.env.get("SELF_WS").unwrap(), "wss://local.condens.io:4342");
        assert_eq!(web.env.get("SELF_URL").unwrap(), "https://local.condens.io:4342/app");
        assert_eq!(web.env.get("BACKEND_ORIGIN").unwrap(), "https://local.condens.io:4340");
        assert_eq!(web.env.get("BACKEND_WS").unwrap(), "wss://local.condens.io:4340");
        assert_eq!(web.env.get("BACKEND_INTERNAL").unwrap(), "https://127.0.0.1:4340");
        assert_eq!(web.env.get("RUNTREE_ORIGIN_WEBAPP").unwrap(), "https://local.condens.io:4342");
        assert_eq!(web.env.get("RUNTREE_WS_ORIGIN_BACKEND").unwrap(), "wss://local.condens.io:4340");
        assert!(
            !web.env.contains_key("NODE_EXTRA_CA_CERTS"),
            "direct-only HTTPS must not inject runtree proxy local CA"
        );

        // Framework flag injection in direct mode (bind_host = None): injects --port + --strictPort, NOT --host
        let plan = framework::build_launch_plan_with_host(
            "vite",
            None,
            Some("4342"),
            None,
            true,
        );
        let rendered_cmd = match &plan.launch {
            framework::LaunchCommand::Direct(args) => args.join(" "),
            framework::LaunchCommand::Shell(s) => s.clone(),
        };
        assert!(rendered_cmd.contains("--port 4342"), "cmd={rendered_cmd}");
        assert!(rendered_cmd.contains("--strictPort"), "cmd={rendered_cmd}");
        assert!(
            !rendered_cmd.contains("--host"),
            "direct mode without bindHost must not override vite server.host: {rendered_cmd}"
        );

        // Per-service direct mode works even when `routing.enabled: false`
        let per_svc_yaml = r#"
version: 1
project: mixed
routing:
  enabled: false
services:
  api:
    command: "node app.js"
    route:
      mode: direct
      protocol: https
      host: api.local.test
environments:
  local:
    services: [api]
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
envFiles: [.env.base]
services:
  backend:
    command: "node backend.js"
    route: true
  webapp:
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
environments:
  local:
    services: [backend, webapp]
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
        assert!(patched.get("legacy").is_none(), "null patch key must delete key");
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
        assert_eq!(details["scope"], "services.webapp");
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
    command: "npm run dev -- --port {{ ports.https }}"
    ports: [https]
    links:
      app: "https://local.example.io:{{ ports.https }}/app"
environments:
  local:
    services: [webapp]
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
            env_name: "local".into(),
            service_id: "webapp".into(),
            scope: ServiceScope::Worktree,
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
            "main",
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
            current_worktree_path: repo_root.clone(),
            current_worktree: wt_a.clone(),
            worktrees: vec![wt_a, wt_b],
            is_git_repo: true,
            git_sandbox_restricted: false,
        };
        let filter = detector::StatusSnapshotFilter {
            worktree_slug: Some("main".into()),
            env_name: Some("local".into()),
            ..Default::default()
        };
        fs::write(dir.path().join("runtree.yaml"), yaml).unwrap();
        let snap = detector::build_workspace_snapshot(
            &ctx,
            None,
            None,
            &[pane],
            &[],
            &filter,
        )
        .unwrap().status;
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
    fn manifest_discovery_and_config_driven_skill_preserve_custom_sections() {
        use runtree_protocol::RuntreeConfig;

        let dir = TempDir::new().unwrap();
        // No root package.json; non-conventional dirs `webapp/`, `functions/`, `backend/`, plus non-runnable `shared_stuff_orig/`
        for (name, pkg) in [
            ("webapp", r#"{"name":"webapp","scripts":{"dev":"vite"}}"#),
            ("functions", r#"{"name":"functions","scripts":{"start":"node index.js"}}"#),
            ("backend", r#"{"name":"backend","scripts":{"start":"node server.js"}}"#),
            ("shared_stuff_orig", r#"{"name":"shared-lib","scripts":{"test":"jest"}}"#),
        ] {
            let sub = dir.path().join(name);
            fs::create_dir_all(&sub).unwrap();
            fs::write(sub.join("package.json"), pkg).unwrap();
        }

        fs::write(dir.path().join("package-lock.json"), "{}").unwrap();
        let (starter, _summary) = scaffolder::detect_starter_config(dir.path(), "condens");
        assert!(starter.services.contains_key("webapp"));
        assert!(starter.services.contains_key("functions"));
        assert!(starter.services.contains_key("backend"));
        assert!(
            !starter.services.contains_key("shared_stuff_orig"),
            "library dir without dev/start script must not be scaffolded as service"
        );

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
    dir: webapp
    command: "npm run dev"
    route:
      path: /app
environments:
  staging:
    default: true
    services: [webapp]
"#;
        let cfg: RuntreeConfig = serde_yaml_ng::from_str(direct_yaml).unwrap();
        let skill_md = skill::render_agent_skill(&cfg);
        assert!(skill_md.contains("direct HTTP/HTTPS on `local.condens.io`"));
        assert!(skill_md.contains("Authenticate with AWS SSO before starting."));
        assert!(skill_md.contains("runtree url"));
        assert!(!skill_md.contains("Docker Desktop"), "should omit Docker boilerplate");
        assert!(!skill_md.contains("*.localhost"), "should omit proxy *.localhost boilerplate");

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
        assert!(operate.contains("runtree status -w current --compact --json"));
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
  app: { command: "echo app" }
environments:
  local: { services: [app] }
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
        let onboard = prompt::build_onboard_prompt(dir.path(), dir.path(), &wt, &cfg, &cfg_path);
        assert!(onboard.contains("Bootstrap Checkout"));
        let operate = prompt::build_operate_prompt(&cfg, &cfg_path);
        assert!(operate.contains("`worktree.autoHydrate` is disabled"));
        for guide in [onboard, operate, skill::render_agent_skill(&cfg)] {
            assert!(guide.contains("web/node_modules"));
            assert!(guide.contains("cloneSkippedUnsupported"));
            assert!(guide.contains("No `postCreate` fallback"));
        }
        assert!(skill::build_agents_md_snippet(&cfg).contains("worktree.clone"));
        skill::write_agent_docs(dir.path(), &cfg).unwrap();
        cfg.worktree.clone.clear();
        assert!(!skill::check_skill_sync(dir.path(), &cfg).in_sync);
        assert!(!skill::render_agent_skill(&cfg).contains("worktree.clone"));
        cfg.worktree.clone.push("web/node_modules".into());
        cfg.worktree.post_create = serde_yaml_ng::from_str(
            r#"
- command: cd web && npm ci
  inputs: [web/package-lock.json]
  outputs: [web/node_modules]
- command: generate
  skipOnClone: false
"#,
        )
        .unwrap();
        let guidance = skill::render_agent_skill(&cfg);
        assert!(guidance.contains("postCreateSkippedByClone"));
        assert!(guidance.contains("skipOnClone: false"));
        skill::write_agent_docs(dir.path(), &cfg).unwrap();
        for inputs in [
            "inputs: [web/package-lock.json]\nskipOnClone: false",
            "inputs: [web/package.json]",
        ] {
            let mut changed = cfg.clone();
            changed.worktree.post_create[0] =
                serde_yaml_ng::from_str(&format!("command: cd web && npm ci\n{inputs}")).unwrap();
            assert!(!skill::check_skill_sync(dir.path(), &changed).in_sync);
        }
    }

    #[test]
    fn cow_clone_primitives_and_lockfile_parity_skip_work() {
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
            assert_eq!(outcome, cow::CowOutcome::Cloned, "macOS APFS must CoW-clone");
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

        // Now test full `hydrate_worktree` with `worktree.clone` + lockfile-parity skip + drift detection!
        let main_dir = tmp.path().join("repo-main");
        let wt_same = tmp.path().join("repo-wt-same");
        let wt_diff = tmp.path().join("repo-wt-diff");
        let hook_marker_same = wt_same.join("install_ran.txt");
        let hook_marker_diff = wt_diff.join("install_ran.txt");
        for d in [&main_dir, &wt_same, &wt_diff] {
            fs::create_dir_all(d.join("backend")).unwrap();
        }
        // Main has warm `backend/node_modules` and `backend/package-lock.json`
        fs::create_dir_all(main_dir.join("backend/node_modules/pkg")).unwrap();
        fs::write(main_dir.join("backend/plain"), "file").unwrap();
        std::os::unix::fs::symlink("node_modules", main_dir.join("backend/alias")).unwrap();
        fs::write(main_dir.join("backend/node_modules/pkg/index.js"), "module.exports = 1;\n").unwrap();
        fs::write(main_dir.join("backend/package-lock.json"), r#"{"lockfileVersion":3,"v":1}"#).unwrap();
        // `wt_same` has identical lockfile; `wt_diff` has modified lockfile!
        fs::write(wt_same.join("backend/package-lock.json"), r#"{"lockfileVersion":3,"v":1}"#).unwrap();
        fs::write(wt_diff.join("backend/package-lock.json"), r#"{"lockfileVersion":3,"v":2}"#).unwrap();

        let yaml = r#"
version: 1
project: cowtest
worktree:
  clone:
    - backend/node_modules
    - backend/.venv
    - backend/plain
    - backend/alias
  postCreate:
    - command: "echo RAN >> install_ran.txt"
      inputs: ["backend/package-lock.json"]
      outputs: [backend/node_modules]
    - command: "echo ALWAYS >> always_ran.txt"
      inputs: ["backend/package-lock.json"]
      outputs: [backend/node_modules]
      skipOnClone: false
    - command: "touch unrelated"
      inputs: ["backend/package-lock.json"]
    - command: "touch partial"
      inputs: ["backend/package-lock.json"]
      outputs: [backend/node_modules, backend/generated]
    - command: "touch file-hook"
      inputs: ["backend/package-lock.json"]
      outputs: [backend/plain]
    - command: "touch link-hook"
      inputs: ["backend/package-lock.json"]
      outputs: [backend/alias]
services:
  api:
    command: "echo ok"
environments:
  local:
    default: true
    services: [api]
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
            origin: if is_main { AgentOrigin::Main } else { AgentOrigin::Git },
        };
        let wt_m = make_wt(&main_dir, "main", true);
        let wt_s = make_wt(&wt_same, "feat-same", false);
        let wt_d = make_wt(&wt_diff, "feat-diff", false);
        let ctx = runtree_protocol::RepoContext {
            repo_root: main_dir.to_string_lossy().to_string(),
            repo_name: "cowtest".into(),
            current_worktree_path: wt_s.path.clone(),
            current_worktree: wt_s.clone(),
            worktrees: vec![wt_m, wt_s.clone(), wt_d.clone()],
            is_git_repo: true,
            git_sandbox_restricted: false,
        };

        let test_home = tmp.path().join("runtree_home");
        paths::with_test_home(&test_home, || {
            let preview = worktrees::hydrate_worktree(&ctx, &cfg, None, &wt_s,
                &worktrees::HydrateOptions { dry_run: true, ..Default::default() }).unwrap();
            for cmd in ["touch file-hook", "touch link-hook"] {
                assert!(preview.would_run_post_create.iter().any(|c| c == cmd));
            }
            let res_same = worktrees::hydrate_worktree(
                &ctx,
                &cfg,
                None,
                &wt_s,
                &worktrees::HydrateOptions::default(),
            )
            .unwrap();
            assert!(
                res_same.warnings.iter().any(|w| w.contains(".venv")),
                "expected .venv clone warning: {:?}",
                res_same.warnings
            );
            // `skipOnClone: false` hook ALWAYS runs
            assert!(wt_same.join("always_ran.txt").is_file());
            assert!(wt_same.join("unrelated").is_file());
            assert!(wt_same.join("partial").is_file());
            assert!(wt_same.join("file-hook").is_file());
            assert!(wt_same.join("link-hook").is_file());
            if outcome == cow::CowOutcome::Cloned {
                assert!(res_same.cloned.contains(&"backend/node_modules".to_string()));
                assert!(
                    wt_same.join("backend/node_modules/pkg/index.js").is_file(),
                    "cloned node_modules must exist in wt_same"
                );
                assert!(
                    !hook_marker_same.exists(),
                    "matching lockfile + CoW clone must skip install hook: {:?}",
                    res_same
                );
                assert_eq!(res_same.post_create_skipped_by_clone.len(), 1);

                // Mutating lockfile in `wt_same` afterward MUST trigger drift re-run!
                fs::write(
                    wt_same.join("backend/package-lock.json"),
                    r#"{"lockfileVersion":3,"v":99}"#,
                )
                .unwrap();
                let res_drift = worktrees::hydrate_worktree(
                    &ctx,
                    &cfg,
                    None,
                    &wt_s,
                    &worktrees::HydrateOptions::default(),
                )
                .unwrap();
                assert!(
                    hook_marker_same.exists(),
                    "lockfile drift after seeded clone must re-run install"
                );
                assert_eq!(res_drift.post_create_details[0].reason, "inputs-changed");
            }

            // `wt_diff` has different lockfile from main -> install hook MUST run even after CoW clone!
            let res_diff = worktrees::hydrate_worktree(
                &ctx,
                &cfg,
                None,
                &wt_d,
                &worktrees::HydrateOptions::default(),
            )
            .unwrap();
            assert!(
                hook_marker_diff.exists(),
                "different lockfile must run postCreate even after CoW clone: {:?}",
                res_diff
            );
            assert!(res_diff.post_create_skipped_by_clone.is_empty());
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
            &["worktree", "add", "-b", "feat-clean", wt_clean.to_str().unwrap()],
        );
        // Clean worktree with 0 commits ahead of main -> clean & not unpushed
        assert_eq!(
            worktrees::inspect_worktree_git_cleanliness(&wt_clean, Some(&main_dir)),
            (true, false)
        );
        assert!(worktrees::inspect_worktree_activity_age_secs(&wt_clean, None).is_some());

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
    command: npm start
    route: true
    ready:
      http: "{{ internalUrl }}/health"
      bodyContains: ok
      timeout: 15s
    health: true
  worker:
    command: node worker.js
    health:
      command: "echo ok"
      interval: 5s
      timeout: 1s
      failures: 2
      action: restart
environments:
  local:
    default: true
    services: [api, worker]
  staging:
    services: [api]
    serviceOverrides:
      api:
        health: false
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
        let api = resolved_local.services.iter().find(|s| s.id == "api").unwrap();
        let api_h = api.health.as_ref().expect("api inherits ready into health");
        assert_eq!(api_h.http.as_deref(), Some("http://127.0.0.1:4500/health"));
        assert_eq!(api_h.body_contains, vec!["ok".to_string()]);
        assert_eq!(api_h.interval_ms, 30_000);
        assert_eq!(api_h.failures, 3);
        assert_eq!(api_h.action, runtree_protocol::HealthAction::Warn);
        assert_eq!(api_h.startup_grace_ms, 15_000);

        let worker = resolved_local.services.iter().find(|s| s.id == "worker").unwrap();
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
            env_name: "local".into(),
            service_id: "api".into(),
            scope: ServiceScope::Worktree,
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
        panes_by_svc.insert(
            (pane.deployment_key(), "api".into()),
            vec![pane.clone()],
        );
        let snap_deg = detector::evaluate_deployment_status(
            &resolved_local,
            &panes_by_svc,
            &BTreeMap::new(),
            &process_probe::SystemProcessSnapshot::default(),
            &std::collections::BTreeSet::new(),
            &BTreeMap::new(),
        );
        assert!(snap_deg.active);
        assert_eq!(snap_deg.services[0].state, runtree_protocol::ServiceState::Running);
        assert_eq!(
            snap_deg.services[0].health,
            Some(runtree_protocol::ServiceHealthState::Degraded)
        );
        assert_eq!(snap_deg.services[0].consecutive_failures, 1);

        pane.health = Some(runtree_protocol::ServiceHealthState::Unhealthy);
        pane.consecutive_failures = 3;
        pane.restart_count = 1;
        panes_by_svc.insert(
            (pane.deployment_key(), "api".into()),
            vec![pane],
        );
        let snap_unhealthy = detector::evaluate_deployment_status(
            &resolved_local,
            &panes_by_svc,
            &BTreeMap::new(),
            &process_probe::SystemProcessSnapshot::default(),
            &std::collections::BTreeSet::new(),
            &BTreeMap::new(),
        );
        assert!(snap_unhealthy.active, "unhealthy running deployment stays active");
        assert_eq!(
            snap_unhealthy.services[0].state,
            runtree_protocol::ServiceState::Unhealthy
        );
        assert_eq!(snap_unhealthy.services[0].restart_count, 1);
    }

    #[test]
    fn env_command_parsing_precedence_env_json_patch_and_redaction_work() {
        use runtree_protocol::{EnvCommandFormat, RuntreeConfig, redact_env_map};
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
        fs::write(tmp.path().join(".env"), "SHARED_KEY=from_file\nFILE_ONLY=keep\n").unwrap();
        let yaml = r#"
version: 1
project: envcmddemo
envFiles: [.env]
services:
  api:
    command: npm start
    route: true
    env:
      EXPLICIT_WIN: "from_yaml"
      SHARED_KEY: "from_yaml_override"
    envJsonPatch:
      BACKEND_URLS:
        eu: "{{ origin }}"
environments:
  local:
    default: true
    services: [api]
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
        cmd_values.insert(resolver::ENV_CMD_SCOPE_ROOT.to_string(), root_vals);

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
        assert_eq!(patched_urls["eu"], "http://envcmddemo.localhost:1356");
        assert_eq!(patched_urls["us"], "https://us.example");

        // Secret redaction scrubs values fetched via envCommand
        let redacted = redact_env_map(api_env, false);
        assert_ne!(redacted.get("API_SECRET").unwrap(), "top-secret-42");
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
    command: npm run dev
    route: true
environments:
  local:
    default: true
    services: [web]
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
        assert_eq!(route.hostname, "feat-a.my-app.localhost");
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
    command: npm run dev
    route: true
environments:
  local:
    default: true
    services: [web]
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
        assert!(dresolved.services[0].route.as_ref().unwrap().cookie_domain.is_none());
        let dops = skill::render_operating_instructions(&dcfg);
        assert!(dops.contains("Browser Cookie Scope (Direct Mode)"));
        assert!(dops.contains("local.condens.io"));
    }

    #[test]
    fn resolve_exec_target_supports_service_deployment_cwd_and_overrides() {
        use runtree_protocol::RuntreeConfig;
        use std::collections::BTreeMap;

        let yaml = r#"
version: 1
project: execdemo
env:
  ROOT_SHARED: "root_val"
services:
  api:
    dir: apps/api
    command: python3 -m http.server
    route: true
    envExclude: [EXCLUDED_SECRET, HOST_DROP_*]
    env:
      SERVICE_ONLY: "api_val"
      OVERRIDE_ME: "from_svc"
    envJsonPatch:
      REGIONS:
        eu: "{{ origin }}"
  web:
    dir: apps/web
    command: npm run dev
environments:
  local:
    default: true
    env:
      ENV_VAR: "local_val"
      EXCLUDED_SECRET: "should_not_reach_api"
    services: [api, web]
  staging:
    confirm: true
    services: [api]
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
            resolver::ENV_CMD_SCOPE_ROOT.to_string(),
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
        assert_eq!(reg["eu"], "http://execdemo.localhost:1356");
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
        assert_eq!(exec_root.env.get("ROOT_SHARED").unwrap(), "root_val");
        assert_eq!(exec_root.env.get("ENV_VAR").unwrap(), "local_val");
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
}
