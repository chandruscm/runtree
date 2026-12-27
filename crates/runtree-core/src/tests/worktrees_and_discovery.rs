use crate::*;
use runtree_protocol::{AgentOrigin, WorktreeInfo};
use std::fs;
use tempfile::TempDir;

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
fn enforces_worktree_hook_path_confinement() {
    let dir = TempDir::new().unwrap();
    assert!(worktrees::resolve_confined_path(dir.path(), ".env").is_ok());
    assert!(worktrees::resolve_confined_path(dir.path(), "../secrets").is_err());
    assert!(worktrees::resolve_confined_path(dir.path(), "/etc/passwd").is_err());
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

    let home = TempDir::new().unwrap();
    let loaded = paths::with_test_home(home.path(), || {
        config::load_config(
            std::path::Path::new(&ctx.current_worktree_path),
            std::path::Path::new(&ctx.repo_root),
            None,
        )
    })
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

    let home = TempDir::new().unwrap();
    let loaded = paths::with_test_home(home.path(), || {
        config::load_config(dir.path(), dir.path(), None)
    })
    .unwrap();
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

    let home = TempDir::new().unwrap();
    let loaded = paths::with_test_home(home.path(), || {
        config::load_config(&wt_dir, std::path::Path::new(&ctx.repo_root), None)
    })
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
        stale_services: std::collections::BTreeMap::new(),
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
        cancelling_run_ids: vec![],
        protocol_version: runtree_protocol::PROTOCOL_VERSION,
        pid: 99999,
        version: "0.1.0".into(),
        socket_path: "/tmp/daemon.sock".into(),
        socket_fallback: false,
        default_route_run_id: None,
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
fn ensure_secure_dir_enforces_0700_and_rejects_symlinks() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = TempDir::new().unwrap();
    let fresh = tmp.path().join("nested").join("state");
    paths::ensure_secure_dir(&fresh).unwrap();
    let mode = fs::symlink_metadata(&fresh).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o700);

    // Tightens overly permissive existing directory back to 0o700.
    fs::set_permissions(&fresh, fs::Permissions::from_mode(0o755)).unwrap();
    paths::ensure_secure_dir(&fresh).unwrap();
    let mode_after = fs::symlink_metadata(&fresh).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode_after, 0o700);

    // Rejects symlinked target.
    let link = tmp.path().join("state-link");
    std::os::unix::fs::symlink(&fresh, &link).unwrap();
    let err = paths::ensure_secure_dir(&link).unwrap_err();
    assert_eq!(err.code, "INSECURE_PATH");
}
