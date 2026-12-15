use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use runtree_protocol::{
    DetectRuleConfig, EnvFileEntry, EnvironmentConfig, LinkTarget, LinkTargetObject,
    PostCreateHook, ReadyCheckConfig, RestartPolicy, RoutingGlobalConfig, RuntreeConfig,
    ServiceConfig, ServiceRouteConfig, ServiceRouteObject, ServiceScope, SplitLayout, StopSignal,
    WorktreeHooksConfig,
};

use crate::worktrees::slugify;

const HOSTED_SCHEMA_URL: &str =
    "https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json";

#[derive(Debug, Clone)]
pub struct DetectedStackSummary {
    pub project: String,
    pub package_manager: String,
    pub services: Vec<String>,
    pub has_docker_compose: bool,
    pub is_monorepo: bool,
}

fn detect_package_manager(root: &Path) -> &'static str {
    if root.join("pnpm-lock.yaml").exists() || root.join("pnpm-workspace.yaml").exists() {
        "pnpm"
    } else if root.join("bun.lockb").exists() || root.join("bun.lock").exists() {
        "bun"
    } else if root.join("yarn.lock").exists() {
        "yarn"
    } else {
        "npm"
    }
}

fn read_pkg_json(dir: &Path) -> Option<Value> {
    let raw = fs::read_to_string(dir.join("package.json")).ok()?;
    serde_json::from_str(&raw).ok()
}

fn pick_dev_script(pkg: &Value, pm: &str) -> Option<String> {
    let scripts = pkg.get("scripts")?.as_object()?;
    for candidate in ["dev", "start:dev", "serve", "start"] {
        if scripts.contains_key(candidate) {
            return Some(match pm {
                "npm" => format!("npm run {candidate}"),
                other => format!("{other} run {candidate}"),
            });
        }
    }
    None
}

fn looks_like_frontend(name: &str, pkg: &Value) -> bool {
    let lower = name.to_ascii_lowercase();
    if ["web", "client", "frontend", "ui", "app", "site"]
        .iter()
        .any(|k| lower.contains(k))
    {
        return true;
    }
    let deps_str = format!(
        "{}{}",
        pkg.get("dependencies").unwrap_or(&Value::Null),
        pkg.get("devDependencies").unwrap_or(&Value::Null)
    );
    deps_str.contains("\"vite\"")
        || deps_str.contains("\"next\"")
        || deps_str.contains("\"react\"")
        || deps_str.contains("\"vue\"")
        || deps_str.contains("\"astro\"")
}

fn detect_dir_lockfile_install(dir: &Path, rel_prefix: Option<&str>) -> Option<String> {
    let base_cmd = if dir.join("uv.lock").exists() {
        "uv sync --frozen"
    } else if dir.join("pnpm-lock.yaml").exists() {
        "pnpm install --frozen-lockfile"
    } else if dir.join("bun.lock").exists() || dir.join("bun.lockb").exists() {
        "bun install --frozen-lockfile"
    } else if dir.join("yarn.lock").exists() {
        "yarn install --frozen-lockfile"
    } else if dir.join("package-lock.json").exists() {
        "npm ci"
    } else {
        return None;
    };
    Some(match rel_prefix {
        Some(rel) if !rel.is_empty() && rel != "." => format!("cd {rel} && {base_cmd}"),
        _ => base_cmd.to_string(),
    })
}

fn dir_has_js_lockfile(dir: &Path) -> bool {
    dir.join("pnpm-lock.yaml").exists()
        || dir.join("bun.lock").exists()
        || dir.join("bun.lockb").exists()
        || dir.join("yarn.lock").exists()
        || dir.join("package-lock.json").exists()
}

fn detect_compose_infra(root: &Path) -> (bool, bool, bool) {
    let compose_files = [
        "docker-compose.yml",
        "docker-compose.yaml",
        "compose.yml",
        "compose.yaml",
    ];
    for file in compose_files {
        let p = root.join(file);
        if let Ok(content) = fs::read_to_string(&p) {
            let lower = content.to_ascii_lowercase();
            let has_pg = lower.contains("postgres");
            let has_redis = lower.contains("redis");
            return (true, has_pg, has_redis);
        }
    }
    (false, false, false)
}

pub(crate) const MANIFEST_FILENAMES: &[&str] = &[
    "package.json",
    "pyproject.toml",
    "requirements.txt",
    "Cargo.toml",
    "go.mod",
    "Gemfile",
    "mix.exs",
    "composer.json",
];

const IGNORED_TOP_LEVEL_DIRS: &[&str] = &[
    "apps",
    "services",
    "packages",
    "crates",
    "node_modules",
    "target",
    "dist",
    "build",
    "out",
    "vendor",
    "docs",
    "scripts",
    "test",
    "tests",
    "__tests__",
    "fixtures",
    "examples",
    "coverage",
    "tmp",
];

fn dir_has_project_manifest(dir: &Path) -> bool {
    MANIFEST_FILENAMES.iter().any(|m| dir.join(m).is_file())
}

/// Discovers candidate service/package directories under `repo_root` by scanning monorepo
/// containers (`apps/*`, `services/*`) and any non-hidden first-level directory containing
/// a recognized project manifest (`package.json`, `pyproject.toml`, `Cargo.toml`, `go.mod`, etc.),
/// avoiding hardcoded directory-name assumptions.
pub fn discover_candidate_dirs(repo_root: &Path) -> Vec<(String, String, PathBuf)> {
    let mut candidate_dirs: Vec<(String, String, PathBuf)> = Vec::new();
    let mut seen_rel: BTreeSet<String> = BTreeSet::new();

    for container in ["apps", "services", "packages", "crates"] {
        let dir = repo_root.join(container);
        if dir.is_symlink() {
            continue;
        }
        if let Ok(entries) = fs::read_dir(&dir) {
            let mut subdirs: Vec<_> = entries
                .filter_map(Result::ok)
                .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                .collect();
            subdirs.sort_by_key(|e| e.file_name());
            for entry in subdirs {
                let name = entry.file_name().to_string_lossy().to_string();
                if name.starts_with('.') || matches!(name.as_str(), "node_modules" | "target" | "vendor") {
                    continue;
                }
                let rel_dir = format!("{container}/{name}");
                if seen_rel.insert(rel_dir.clone()) {
                    candidate_dirs.push((name, rel_dir, entry.path()));
                }
            }
        }
    }

    if let Ok(entries) = fs::read_dir(repo_root) {
        let mut top_subdirs: Vec<_> = entries
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .collect();
        top_subdirs.sort_by_key(|e| e.file_name());
        for entry in top_subdirs {
            let name = entry.file_name().to_string_lossy().to_string();
            let lower = name.to_ascii_lowercase();
            if name.starts_with('.') || IGNORED_TOP_LEVEL_DIRS.contains(&lower.as_str()) {
                continue;
            }
            let sub_path = entry.path();
            if dir_has_project_manifest(&sub_path) && seen_rel.insert(name.clone()) {
                candidate_dirs.push((name.clone(), name, sub_path));
            }
        }
    }

    candidate_dirs
}

/// Inspects a repository (monorepo workspaces, `apps/*`, `services/*`, and top-level manifest
/// directories) to generate a starter `RuntreeConfig`.
pub fn detect_starter_config(repo_root: &Path, project_name: &str) -> (RuntreeConfig, DetectedStackSummary) {
    let project = slugify(project_name);
    let pm = detect_package_manager(repo_root);
    let (has_compose, has_pg, has_redis) = detect_compose_infra(repo_root);

    let mut services: BTreeMap<String, ServiceConfig> = BTreeMap::new();
    let mut is_monorepo = repo_root.join("pnpm-workspace.yaml").exists()
        || repo_root.join("nx.json").exists()
        || repo_root.join("turbo.json").exists();

    // Infra services from docker-compose
    let mut infra_ids: Vec<String> = Vec::new();
    if has_pg {
        infra_ids.push("postgres".into());
        services.insert(
            "postgres".into(),
            ServiceConfig {
                dir: ".".into(),
                command: "docker compose up postgres".into(),
                scope: ServiceScope::Shared,
                layout: SplitLayout::Horizontal,
                splits: None,
                depends_on: vec![],
                before_start: vec![],
                after_ready: vec![],
                route: None,
                ports: None,
                env: BTreeMap::new(),
                env_json: BTreeMap::new(),
                env_json_patch: BTreeMap::new(),
                env_files: vec![],
                env_command: None,
                env_exclude: vec![],
                env_passthrough: vec![],
                inherit_env: false,
                ready: Some(ReadyCheckConfig {
                    tcp: Some("127.0.0.1:5432".into()),
                    tcp_send: None,
                    tcp_expect: None,
                    http: None,
                    headers: BTreeMap::new(),
                    body_contains: None,
                    body_not_contains: None,
                    json: BTreeMap::new(),
                    command: None,
                    shell: None,
                    dir: None,
                    env_from: None,
                    interpolate: true,
                    status: 200,
                    timeout: "30s".into(),
                    interval: "500ms".into(),
                }),
                health: None,
                detect: Some(DetectRuleConfig {
                    port: Some(5432),
                    process: None,
                    match_cwd: Some(false),
                }),
                links: BTreeMap::from([(
                    "db".into(),
                    LinkTarget::Detailed(LinkTargetObject {
                        url: "postgresql://postgres:postgres@127.0.0.1:5432/postgres".into(),
                        app: Some("TablePlus".into()),
                        label: Some("PostgreSQL (TablePlus)".into()),
                        query: BTreeMap::from([("statusColor".into(), "{{ env.color }}".into())]),
                    }),
                )]),
                stop_signal: StopSignal::SIGINT,
                stop_timeout: "10s".into(),
                restart: RestartPolicy::Never,
                max_restarts: 5,
            },
        );
    }
    if has_redis {
        infra_ids.push("redis".into());
        services.insert(
            "redis".into(),
            ServiceConfig {
                dir: ".".into(),
                command: "docker compose up redis".into(),
                scope: ServiceScope::Shared,
                layout: SplitLayout::Horizontal,
                splits: None,
                depends_on: vec![],
                before_start: vec![],
                after_ready: vec![],
                route: None,
                ports: None,
                env: BTreeMap::new(),
                env_json: BTreeMap::new(),
                env_json_patch: BTreeMap::new(),
                env_files: vec![],
                env_command: None,
                env_exclude: vec![],
                env_passthrough: vec![],
                inherit_env: false,
                ready: Some(ReadyCheckConfig {
                    tcp: Some("127.0.0.1:6379".into()),
                    tcp_send: Some("PING\r\n".into()),
                    tcp_expect: Some("+PONG".into()),
                    http: None,
                    headers: BTreeMap::new(),
                    body_contains: None,
                    body_not_contains: None,
                    json: BTreeMap::new(),
                    command: None,
                    shell: None,
                    dir: None,
                    env_from: None,
                    interpolate: true,
                    status: 200,
                    timeout: "15s".into(),
                    interval: "250ms".into(),
                }),
                health: None,
                detect: Some(DetectRuleConfig {
                    port: Some(6379),
                    process: None,
                    match_cwd: Some(false),
                }),
                links: BTreeMap::from([(
                    "redis-ui".into(),
                    LinkTarget::Detailed(LinkTargetObject {
                        url: "redis://127.0.0.1:6379".into(),
                        app: Some("TablePlus".into()),
                        label: Some("Redis (TablePlus)".into()),
                        query: BTreeMap::from([("statusColor".into(), "{{ env.color }}".into())]),
                    }),
                )]),
                stop_signal: StopSignal::SIGINT,
                stop_timeout: "5s".into(),
                restart: RestartPolicy::Never,
                max_restarts: 5,
            },
        );
    }

    // Scan monorepo subdirs (`apps/*`, `services/*`) AND first-level directories with manifests
    let mut frontend_assigned_root = false;
    let mut detected_service_dirs: Vec<String> = Vec::new();
    let candidate_dirs = discover_candidate_dirs(repo_root);

    for (name, rel_dir, sub_path) in candidate_dirs {
        let slug_id = slugify(&name);
        if services.contains_key(&slug_id) {
            continue;
        }
        let sub_pm = if dir_has_js_lockfile(&sub_path) {
            detect_package_manager(&sub_path)
        } else {
            pm
        };

        if let Some(pkg) = read_pkg_json(&sub_path) {
            if let Some(cmd) = pick_dev_script(&pkg, sub_pm) {
                is_monorepo = true;
                detected_service_dirs.push(rel_dir.clone());
                let is_fe = looks_like_frontend(&name, &pkg);
                let route = if is_fe && !frontend_assigned_root {
                    frontend_assigned_root = true;
                    Some(ServiceRouteConfig::Enabled(true))
                } else {
                    Some(ServiceRouteConfig::Detailed(ServiceRouteObject {
                        mode: None,
                        protocol: None,
                        host: None,
                        path: None,
                        bind_host: None,
                        subdomain: Some(slug_id.clone()),
                        name: None,
                        paths: vec![],
                        inject_flags: true,
                        port_var: None,
                        host_var: None,
                        app_port: None,
                        link: true,
                    }))
                };
                let deps = if is_fe { vec![] } else { infra_ids.clone() };
                services.insert(
                    slug_id,
                    ServiceConfig {
                        dir: rel_dir,
                        command: cmd,
                        scope: ServiceScope::Worktree,
                        layout: SplitLayout::Horizontal,
                        splits: None,
                        depends_on: deps,
                        before_start: vec![],
                        after_ready: vec![],
                        route,
                        ports: None,
                        env: BTreeMap::new(),
                        env_json: BTreeMap::new(),
                        env_json_patch: BTreeMap::new(),
                        env_files: vec![],
                        env_command: None,
                        env_exclude: vec![],
                        env_passthrough: vec![],
                        inherit_env: false,
                        ready: None,
                        health: None,
                        detect: None,
                        links: BTreeMap::new(),
                        stop_signal: StopSignal::SIGINT,
                        stop_timeout: "5s".into(),
                        restart: RestartPolicy::Never,
                        max_restarts: 5,
                    },
                );
            }
        } else if sub_path.join("pyproject.toml").exists()
            || sub_path.join("requirements.txt").exists()
        {
            is_monorepo = true;
            detected_service_dirs.push(rel_dir.clone());
            let py_cmd = if sub_path.join("uv.lock").exists() {
                "uv run uvicorn main:app --reload"
            } else {
                "uvicorn main:app --reload"
            };
            services.insert(
                slug_id.clone(),
                ServiceConfig {
                    dir: rel_dir,
                    command: py_cmd.into(),
                    scope: ServiceScope::Worktree,
                    layout: SplitLayout::Horizontal,
                    splits: None,
                    depends_on: infra_ids.clone(),
                    before_start: vec![],
                    after_ready: vec![],
                    route: Some(ServiceRouteConfig::Detailed(ServiceRouteObject {
                        mode: None,
                        protocol: None,
                        host: None,
                        path: None,
                        bind_host: None,
                        subdomain: Some(slug_id),
                        name: None,
                        paths: vec![],
                        inject_flags: true,
                        port_var: None,
                        host_var: None,
                        app_port: None,
                        link: true,
                    })),
                    ports: None,
                    env: BTreeMap::new(),
                    env_json: BTreeMap::new(),
                    env_json_patch: BTreeMap::new(),
                    env_files: vec![],
                    env_command: None,
                    env_exclude: vec![],
                    env_passthrough: vec![],
                    inherit_env: false,
                    ready: None,
                    health: None,
                    detect: None,
                    links: BTreeMap::new(),
                    stop_signal: StopSignal::SIGINT,
                    stop_timeout: "5s".into(),
                    restart: RestartPolicy::Never,
                    max_restarts: 5,
                },
            );
        }
    }

    // Fallback to root package.json or placeholder app service
    if services.values().all(|s| s.scope == ServiceScope::Shared) {
        let root_cmd = read_pkg_json(repo_root)
            .and_then(|pkg| pick_dev_script(&pkg, pm))
            .unwrap_or_else(|| format!("{pm} run dev"));
        services.insert(
            "app".into(),
            ServiceConfig {
                dir: ".".into(),
                command: root_cmd,
                scope: ServiceScope::Worktree,
                layout: SplitLayout::Horizontal,
                splits: None,
                depends_on: infra_ids.clone(),
                before_start: vec![],
                after_ready: vec![],
                route: Some(ServiceRouteConfig::Enabled(true)),
                ports: None,
                env: BTreeMap::new(),
                env_json: BTreeMap::new(),
                env_json_patch: BTreeMap::new(),
                env_files: vec![],
                env_command: None,
                env_exclude: vec![],
                env_passthrough: vec![],
                inherit_env: false,
                ready: None,
                health: None,
                detect: None,
                links: BTreeMap::new(),
                stop_signal: StopSignal::SIGINT,
                stop_timeout: "5s".into(),
                restart: RestartPolicy::Never,
                max_restarts: 5,
            },
        );
    }

    let all_service_ids: Vec<String> = services.keys().cloned().collect();
    let app_service_ids: Vec<String> = services
        .iter()
        .filter(|(_, s)| s.scope == ServiceScope::Worktree)
        .map(|(k, _)| k.clone())
        .collect();

    let mut environments = BTreeMap::new();
    environments.insert(
        "local".into(),
        EnvironmentConfig {
            default: Some(true),
            description: Some("All services running locally".into()),
            color: Some("2E8B57".into()),
            services: all_service_ids.clone(),
            env_files: if repo_root.join(".env").exists() {
                vec![EnvFileEntry::Path(".env".into())]
            } else {
                vec![]
            },
            env_command: None,
            env: BTreeMap::new(),
            env_json: BTreeMap::new(),
            env_json_patch: BTreeMap::new(),
            links: BTreeMap::new(),
            service_overrides: BTreeMap::new(),
            verify: BTreeMap::new(),
            confirm: false,
        },
    );

    if !app_service_ids.is_empty() && !infra_ids.is_empty() {
        environments.insert(
            "staging".into(),
            EnvironmentConfig {
                default: None,
                description: Some("Local app services against remote staging infra".into()),
                color: Some("D97706".into()),
                services: app_service_ids,
                env_files: vec![EnvFileEntry::Path(".env.staging".into())],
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
    }

    let mut copy_hooks = Vec::new();
    for env_file in [".env", ".env.local"] {
        if repo_root.join(env_file).is_file() {
            copy_hooks.push(env_file.to_string());
        }
    }
    for rel_dir in &detected_service_dirs {
        for env_file in [".env", ".env.local"] {
            if repo_root.join(rel_dir).join(env_file).is_file() {
                copy_hooks.push(format!("{rel_dir}/{env_file}"));
            }
        }
    }

    let mut post_create_hooks: Vec<PostCreateHook> = Vec::new();
    let root_has_js_lock = dir_has_js_lockfile(repo_root);
    if let Some(root_install) = detect_dir_lockfile_install(repo_root, None) {
        post_create_hooks.push(PostCreateHook::Command(root_install));
    }
    for rel_dir in &detected_service_dirs {
        let sub_path = repo_root.join(rel_dir);
        if sub_path.join("uv.lock").exists()
            || (!root_has_js_lock && dir_has_js_lockfile(&sub_path))
        {
            if let Some(cmd) = detect_dir_lockfile_install(&sub_path, Some(rel_dir)) {
                let entry = PostCreateHook::Command(cmd);
                if !post_create_hooks.contains(&entry) {
                    post_create_hooks.push(entry);
                }
            }
        }
    }

    let config = RuntreeConfig {
        version: 1,
        project: project.clone(),
        notes: vec![],
        routing: RoutingGlobalConfig::default(),
        proxy: None,
        open: None,
        worktree: WorktreeHooksConfig {
            copy: copy_hooks,
            post_create: post_create_hooks,
            ..WorktreeHooksConfig::default()
        },
        prerequisites: BTreeMap::new(),
        env_files: vec![],
        env_command: None,
        env: BTreeMap::new(),
        env_json: BTreeMap::new(),
        env_json_patch: BTreeMap::new(),
        env_passthrough: vec![],
        services,
        tasks: BTreeMap::new(),
        verify: BTreeMap::new(),
        environments,
    };

    let summary = DetectedStackSummary {
        project,
        package_manager: pm.to_string(),
        services: all_service_ids,
        has_docker_compose: has_compose,
        is_monorepo,
    };

    (config, summary)
}

/// Supported configuration serialization formats for `runtree init`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigFormat {
    Yaml,
    Jsonc,
    Json,
}

impl ConfigFormat {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "yaml" | "yml" => Ok(Self::Yaml),
            "jsonc" => Ok(Self::Jsonc),
            "json" => Ok(Self::Json),
            other => Err(format!(
                "Unsupported format \"{other}\". Expected yaml, jsonc, or json."
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Yaml => "yaml",
            Self::Jsonc => "jsonc",
            Self::Json => "json",
        }
    }

    pub fn filename(self) -> &'static str {
        match self {
            Self::Yaml => "runtree.yaml",
            Self::Jsonc => "runtree.jsonc",
            Self::Json => "runtree.json",
        }
    }
}

/// Renders a cleanly commented `runtree.yaml` with a YAML Language Server `$schema` header.
pub fn render_starter_yaml(config: &RuntreeConfig) -> String {
    let body = serde_yaml_ng::to_string(config).unwrap_or_default();
    format!(
        "# yaml-language-server: $schema={HOSTED_SCHEMA_URL}\n\
         # runtree configuration — run `runtree start` or `runtree` (TUI) to manage worktrees & environments.\n\
         # Personal overrides live out-of-tree in `~/.runtree/config.yaml` or `~/.runtree/projects/<hash>/config.yaml` (no `.gitignore` edits required).\n\
         {body}"
    )
}

/// Serializes a starter `RuntreeConfig` into `runtree.yaml`, `runtree.jsonc`, or `runtree.json`.
pub fn serialize_starter_config(config: &RuntreeConfig, format: ConfigFormat) -> (&'static str, String) {
    match format {
        ConfigFormat::Yaml => (format.filename(), render_starter_yaml(config)),
        ConfigFormat::Jsonc => {
            let body = serde_json::to_string_pretty(config).unwrap_or_default();
            (
                format.filename(),
                format!(
                    "// runtree configuration — put personal overrides in gitignored runtree.local.jsonc\n\
                     // Schema: {HOSTED_SCHEMA_URL}\n\
                     {body}\n"
                ),
            )
        }
        ConfigFormat::Json => {
            let body = serde_json::to_string_pretty(config).unwrap_or_default();
            (format.filename(), format!("{body}\n"))
        }
    }
}

/// Idempotently appends missing local-override ignore patterns to `<repo_root>/.gitignore`.
pub fn ensure_gitignore_entries(repo_root: &Path, entries: &[&str]) -> (bool, Vec<String>) {
    let gitignore_path = repo_root.join(".gitignore");
    let existing = fs::read_to_string(&gitignore_path).unwrap_or_default();
    let existing_lines: std::collections::HashSet<&str> =
        existing.lines().map(str::trim).collect();
    let missing: Vec<String> = entries
        .iter()
        .filter(|e| !existing_lines.contains(**e))
        .map(|s| (*s).to_string())
        .collect();
    if missing.is_empty() {
        return (false, vec![]);
    }

    let mut block = String::new();
    if !existing.is_empty() && !existing.ends_with('\n') {
        block.push('\n');
    }
    block.push_str("# runtree local overrides\n");
    for item in &missing {
        block.push_str(item);
        block.push('\n');
    }

    let mut updated = existing;
    updated.push_str(&block);
    if fs::write(&gitignore_path, updated).is_ok() {
        (true, missing)
    } else {
        (false, vec![])
    }
}
