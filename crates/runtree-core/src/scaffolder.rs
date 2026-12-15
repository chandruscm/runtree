use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use runtree_protocol::{
    EnvFileEntry, EnvironmentConfig,
    PostCreateHook, RestartPolicy, RoutingGlobalConfig, RuntreeConfig,
    ServiceConfig, ServiceScope, SplitLayout, StopSignal,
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
    pub template: bool,
}

fn declared_command(hints: &crate::prompt::RepoSetupHints, manifest: &str) -> Option<String> {
    let scripts = hints.scripts.get(manifest)?;
    let managers = hints.script_managers.get(manifest)
        .or_else(|| hints.script_managers.get("package.json"))?;
    if managers.len() != 1 {
        return None;
    }
    let manager = managers.first()?;
    ["dev", "start:dev", "serve", "start"].into_iter()
        .find(|name| scripts.contains(*name))
        .map(|name| format!("{manager} run {name}"))
}

fn install_hooks(hints: &crate::prompt::RepoSetupHints, notes: &mut Vec<String>) -> Vec<PostCreateHook> {
    let mut hooks = Vec::new();
    let mut root_js_install = false;
    for dir in std::iter::once("").chain(hints.candidate_dirs.iter().map(String::as_str)) {
        if dir.starts_with('-') || !dir.bytes().all(|c| c.is_ascii_alphanumeric() || b"/_-.".contains(&c)) {
            continue;
        }
        let prefix = if dir.is_empty() { String::new() } else { format!("{dir}/") };
        let locked = |file: &str| hints.lockfiles.contains(&format!("{prefix}{file}"));
        let mut add = |command: &str| hooks.push(PostCreateHook::Command(if dir.is_empty() {
            command.into()
        } else {
            format!("cd {dir} && {command}")
        }));
        // Independent ecosystems may legitimately share one directory.
        if locked("uv.lock") {
            if locked("poetry.lock") {
                notes.push(format!("Conflicting Python lockfiles at {prefix}uv.lock and {prefix}poetry.lock. Choose an install command."));
            } else {
                add("uv sync --frozen");
            }
        }
        let manifest = format!("{prefix}package.json");
        let Some(managers) = hints.script_managers.get(&manifest) else { continue };
        if managers.len() != 1 {
            notes.push(format!("Conflicting package managers for {manifest}: {managers:?}. Choose a manager before adding an install hook."));
            continue;
        }
        if root_js_install { continue; }
        let command = match managers.first().map(String::as_str) {
            Some("pnpm") if locked("pnpm-lock.yaml") => "pnpm install --frozen-lockfile",
            Some("bun") if locked("bun.lock") || locked("bun.lockb") => "bun install --frozen-lockfile",
            Some("yarn") if locked("yarn.lock") => "yarn install --frozen-lockfile",
            Some("npm") if locked("package-lock.json") => "npm ci",
            _ => continue,
        };
        add(command);
        root_js_install = dir.is_empty();
    }
    hooks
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
    starter_from_hints(repo_root, project_name, &crate::prompt::scan_repo_hints(repo_root))
}

pub fn starter_from_hints(
    repo_root: &Path,
    project_name: &str,
    hints: &crate::prompt::RepoSetupHints,
) -> (RuntreeConfig, DetectedStackSummary) {
    let project = slugify(project_name);
    let mut services: BTreeMap<String, ServiceConfig> = BTreeMap::new();
    let detected_service_dirs = &hints.candidate_dirs;
    let mut commands = BTreeMap::new();
    for dir in detected_service_dirs {
        if let Some(cmd) = declared_command(hints, &format!("{dir}/package.json")) {
            let mut id = slugify(dir.rsplit('/').next().unwrap_or(dir));
            if commands.contains_key(&id) {
                id = slugify(dir);
            }
            commands.entry(id).or_insert((dir.clone(), cmd));
        }
    }
    if commands.is_empty() {
        if let Some(cmd) = declared_command(hints, "package.json") {
            commands.insert("app".into(), (".".into(), cmd));
        }
    }
    let template = commands.is_empty();
    if template {
        commands.insert("app".into(), (".".into(),
            "echo 'Replace services.app.command with your development command' >&2; exit 1".into()));
    }
    for (id, (dir, command)) in commands {
        services.insert(
            id,
            ServiceConfig {
                dir,
                command,
                scope: ServiceScope::Worktree,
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

    let mut copy_hooks = Vec::new();
    for env_file in [".env", ".env.local"] {
        if repo_root.join(env_file).is_file() {
            copy_hooks.push(env_file.to_string());
        }
    }
    for rel_dir in detected_service_dirs {
        for env_file in [".env", ".env.local"] {
            if repo_root.join(rel_dir).join(env_file).is_file() {
                copy_hooks.push(format!("{rel_dir}/{env_file}"));
            }
        }
    }

    let mut notes = Vec::new();
    if template {
        notes.push("Editable template: replace services.app.command before starting. Use `runtree prompt setup` for repository-specific guidance.".into());
    }
    let post_create_hooks = install_hooks(hints, &mut notes);

    let config = RuntreeConfig {
        version: 1,
        project: project.clone(),
        notes,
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
        package_manager: hints.package_manager().into(),
        services: if template { vec![] } else { all_service_ids },
        has_docker_compose: !hints.compose_files.is_empty(),
        is_monorepo: hints.is_monorepo,
        template,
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
