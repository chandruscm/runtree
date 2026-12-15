use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use runtree_protocol::{RouteMode, RuntreeConfig, ServiceScope, WorktreeInfo};

use crate::config::find_config_file;
use crate::detector::detect_external_service;
use crate::framework::check_service_binary_preflight_with_external;
use crate::paths::{find_project_user_config_file, find_user_config_file, project_user_config_path_hint};
use crate::process_probe::SystemProcessSnapshot;
use crate::resolver::{ResolveOptions, get_default_env_name, resolve_deployment};
use crate::scaffolder::{MANIFEST_FILENAMES, discover_candidate_dirs};
use crate::skill::{clone_guidance, render_operating_instructions};
use crate::worktree_state::load_worktree_state;
use crate::worktrees::find_missing_env_template_pairs;

#[derive(Debug, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoSetupHints {
    pub manifests: BTreeSet<String>,
    pub scripts: BTreeMap<String, BTreeSet<String>>,
    pub compose_files: BTreeSet<String>,
    pub package_managers: BTreeSet<String>,
    pub script_managers: BTreeMap<String, BTreeSet<String>>,
    pub is_monorepo: bool,
    pub candidate_dirs: BTreeSet<String>,
    env_files: BTreeSet<String>,
    lockfiles: BTreeSet<String>,
    clone_candidates: BTreeSet<String>,
    migration_tools: BTreeSet<String>,
    dev_proxy_configs: BTreeSet<String>,
    has_procfile: bool,
    has_worktreeinclude: bool,
}

impl RepoSetupHints {
    pub fn package_manager(&self) -> &str {
        match self.package_managers.len() {
            0 => "unknown",
            1 => self.package_managers.first().unwrap(),
            _ => "mixed",
        }
    }
}

fn collect_candidate_dirs(repo_root: &Path) -> Vec<(String, PathBuf)> {
    let mut dirs = vec![(String::new(), repo_root.to_path_buf())];
    for (_, rel_dir, path) in discover_candidate_dirs(repo_root) {
        dirs.push((format!("{rel_dir}/"), path));
    }
    dirs
}

/// Repository evidence shared by `prompt setup` and `init --dry-run --json`.
/// Report script names only: their bodies and env file contents can contain secrets.
pub fn scan_repo_hints(repo_root: &Path) -> RepoSetupHints {
    let mut hints = RepoSetupHints::default();
    hints.is_monorepo = ["pnpm-workspace.yaml", "nx.json", "turbo.json"]
        .iter().any(|name| repo_root.join(name).is_file());
    if repo_root.join("pnpm-workspace.yaml").is_file() {
        hints.package_managers.insert("pnpm".into());
        hints.script_managers.entry("package.json".into()).or_default().insert("pnpm".into());
    }

    if repo_root.join("Procfile").is_file() || repo_root.join("Procfile.dev").is_file() {
        hints.has_procfile = true;
    }
    if repo_root.join(".worktreeinclude").is_file() {
        hints.has_worktreeinclude = true;
    }

    let env_file_names = [
        ".env",
        ".env.example",
        ".env.local",
        ".env.development",
        ".env.sample",
        ".env.template",
    ];
    let lockfile_names = [
        "uv.lock",
        "pnpm-lock.yaml",
        "bun.lock",
        "bun.lockb",
        "yarn.lock",
        "package-lock.json",
        "Cargo.lock",
        "poetry.lock",
        "go.sum",
        "Gemfile.lock",
        "composer.lock",
    ];
    let proxy_config_names = [
        "vite.config.ts",
        "vite.config.js",
        "vite.config.mts",
        "vite.config.mjs",
        "next.config.ts",
        "next.config.js",
        "next.config.mjs",
        "next.config.cjs",
        "nuxt.config.ts",
        "nuxt.config.js",
        "webpack.config.ts",
        "webpack.config.js",
        "astro.config.mjs",
        "astro.config.ts",
        "astro.config.js",
    ];

    for (prefix, dir) in collect_candidate_dirs(repo_root) {
        for &name in MANIFEST_FILENAMES {
            if dir.join(name).is_file() {
                hints.manifests.insert(format!("{prefix}{name}"));
                match name {
                    "Cargo.toml" => { hints.package_managers.insert("cargo".into()); }
                    "go.mod" => { hints.package_managers.insert("go".into()); }
                    "composer.json" => { hints.package_managers.insert("composer".into()); }
                    "Gemfile" => { hints.package_managers.insert("bundler".into()); }
                    "mix.exs" => { hints.package_managers.insert("mix".into()); }
                    _ => {}
                }
            }
        }
        if let Ok(entries) = fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if (name.starts_with("compose.") || name.starts_with("docker-compose."))
                    && (name.ends_with(".yml") || name.ends_with(".yaml"))
                    && entry.file_type().is_ok_and(|t| t.is_file())
                {
                    hints.compose_files.insert(format!("{prefix}{name}"));
                }
            }
        }
        if !prefix.is_empty() {
            hints.candidate_dirs.insert(prefix.trim_end_matches('/').into());
        }
        for env_name in env_file_names {
            if dir.join(env_name).is_file() {
                hints.env_files.insert(format!("{prefix}{env_name}"));
            }
        }
        for lf in lockfile_names {
            if dir.join(lf).is_file() {
                hints.lockfiles.insert(format!("{prefix}{lf}"));
                let manager = match lf {
                    "uv.lock" => "uv",
                    "pnpm-lock.yaml" => "pnpm",
                    "bun.lock" | "bun.lockb" => "bun",
                    "yarn.lock" => "yarn",
                    "package-lock.json" => "npm",
                    "Cargo.lock" => "cargo",
                    "poetry.lock" => "poetry",
                    "go.sum" => "go",
                    "Gemfile.lock" => "bundler",
                    "composer.lock" => "composer",
                    _ => continue,
                };
                hints.package_managers.insert(manager.into());
                if matches!(manager, "npm" | "yarn" | "pnpm" | "bun") {
                    hints.script_managers.entry(format!("{prefix}package.json")).or_default().insert(manager.into());
                }
            }
        }
        // Check a few known locations without walking large dependency trees or
        // suggesting an existing symlink as an isolated copy.
        for cache in ["node_modules", ".next/cache", ".turbo/cache"] {
            if dir.join(cache).symlink_metadata().is_ok_and(|m| m.is_dir()) {
                hints.clone_candidates.insert(format!("{prefix}{cache}"));
            }
        }
        for cfg_name in proxy_config_names {
            if dir.join(cfg_name).is_file() {
                hints.dev_proxy_configs.insert(format!("{prefix}{cfg_name}"));
            }
        }

        if dir.join("prisma/schema.prisma").is_file() {
            hints.migration_tools.insert("prisma".into());
        }
        if dir.join("alembic.ini").is_file() {
            hints.migration_tools.insert("alembic".into());
        }
        if dir.join("manage.py").is_file() {
            hints.migration_tools.insert("django".into());
        }
        if dir.join("db/schema.rb").is_file() || dir.join("db/migrate").is_dir() {
            hints.migration_tools.insert("rails".into());
        }
        if dir.join("drizzle.config.ts").is_file() || dir.join("drizzle.config.js").is_file() {
            hints.migration_tools.insert("drizzle".into());
        }

        if let Ok(pkg_raw) = fs::read_to_string(dir.join("package.json")) {
            if let Ok(pkg) = serde_json::from_str::<serde_json::Value>(&pkg_raw) {
                hints.is_monorepo |= pkg.get("workspaces").is_some();
                if let Some(manager) = pkg["packageManager"].as_str().and_then(|v| v.split('@').next())
                    .filter(|v| matches!(*v, "npm" | "pnpm" | "bun" | "yarn")) {
                    hints.package_managers.insert(manager.into());
                    hints.script_managers.entry(format!("{prefix}package.json")).or_default().insert(manager.into());
                }
                if let Some(scripts) = pkg["scripts"].as_object() {
                    hints.scripts.insert(format!("{prefix}package.json"), scripts.iter()
                        .filter(|(_, v)| v.as_str().is_some_and(|s| !s.trim().is_empty()))
                        .map(|(name, _)| name.clone()).collect());
                }
            }
            let lower = pkg_raw.to_ascii_lowercase();
            for (needle, label) in [
                ("\"prisma\"", "prisma"),
                ("\"@prisma/client\"", "prisma"),
                ("\"typeorm\"", "typeorm"),
                ("\"drizzle-orm\"", "drizzle"),
                ("\"drizzle-kit\"", "drizzle"),
                ("\"knex\"", "knex"),
                ("\"@mikro-orm/", "mikro-orm"),
                ("\"sequelize\"", "sequelize"),
                ("\"kysely\"", "kysely"),
            ] {
                if lower.contains(needle) {
                    hints.migration_tools.insert(label.into());
                }
            }
        }

        if let Ok(py_raw) = fs::read_to_string(dir.join("pyproject.toml")) {
            let lower = py_raw.to_ascii_lowercase();
            if lower.contains("alembic") {
                hints.migration_tools.insert("alembic".into());
            }
            if lower.contains("django") {
                hints.migration_tools.insert("django".into());
            }
        }

        if let Ok(cargo_raw) = fs::read_to_string(dir.join("Cargo.toml")) {
            hints.is_monorepo |= cargo_raw.lines().any(|line| line.split('#').next().unwrap_or("").trim() == "[workspace]");
            if cargo_raw.contains("sqlx") {
                hints.migration_tools.insert("sqlx".into());
            }
        }
    }

    hints.is_monorepo |= hints.manifests.iter()
        .filter_map(|p| p.rsplit_once('/').map(|(dir, _)| dir)).collect::<BTreeSet<_>>().len() > 1;
    hints
}

/// Generates a rich, ready-to-paste prompt instructing an AI coding agent to configure
/// and verify `runtree.yaml` for the current repository.
pub fn build_setup_prompt(repo_root: &Path, repo_name: &str) -> String {
    let existing_cfg = find_config_file(repo_root);
    let hints = scan_repo_hints(repo_root);

    let cfg_status = match existing_cfg {
        Some(p) => format!(
            "Existing config found at `{}` (update/refine it — if you are onboarding a new developer machine rather than editing committed `runtree.yaml`, use `runtree prompt onboard` instead).",
            p.display()
        ),
        None => "No `runtree.yaml` exists yet (create one at the repository root).".to_string(),
    };

    let mut extra_snapshot = format!(
        "\n- Manifests: {:?}\n- Declared script names by manifest: {:?}\n- Compose files: {:?}",
        hints.manifests, hints.scripts, hints.compose_files
    );
    if !hints.env_files.is_empty() {
        let joined: Vec<&str> = hints.env_files.iter().map(String::as_str).collect();
        extra_snapshot.push_str(&format!("\n- Detected env files: `{}`", joined.join(", ")));
    }
    if !hints.lockfiles.is_empty() {
        let joined: Vec<&str> = hints.lockfiles.iter().map(String::as_str).collect();
        extra_snapshot.push_str(&format!(
            "\n- Detected lockfiles: `{}` (use as `worktree.postCreate` inputs for dependency installs)",
            joined.join(", ")
        ));
    }
    if !hints.clone_candidates.is_empty() {
        let paths = hints.clone_candidates.iter().map(String::as_str).collect::<Vec<_>>();
        extra_snapshot.push_str(&format!(
            "\n- Existing `worktree.clone` candidates: `{}`. Verify they are gitignored, relocatable and useful in a fresh worktree.",
            paths.join("`, `")
        ));
    }
    if hints.has_worktreeinclude {
        extra_snapshot.push_str(
            "\n- Detected `.worktreeinclude` (used as read-only copy fallback if `worktree.copy` is omitted)",
        );
    }
    if !hints.migration_tools.is_empty() {
        let joined: Vec<&str> = hints.migration_tools.iter().map(String::as_str).collect();
        extra_snapshot.push_str(&format!(
            "\n- Detected ORM / migration tools: `{}` (check dev-mode auto-migration & seed scripts!)",
            joined.join(", ")
        ));
    }
    if !hints.dev_proxy_configs.is_empty() {
        let joined: Vec<&str> = hints.dev_proxy_configs.iter().map(String::as_str).collect();
        extra_snapshot.push_str(&format!(
            "\n- Detected frontend/proxy configs: `{}` (prefer `route.paths` over editing app configs!)",
            joined.join(", ")
        ));
    }
    if hints.has_procfile {
        extra_snapshot.push_str("\n- Detected `Procfile` (check for background worker/queue processes)");
    }

    format!(
        r#"You are setting up **`runtree`** in this repository (`{repo_name}`).

### ZERO-SOURCE-CHANGE CONTRACT (STRICT)
The **only** repository file you may create or modify is **`runtree.yaml`** (at the repository root).

**Do NOT modify:**
- Application source code
- Framework or bundler configuration (`vite.config.*`, `next.config.*`, `webpack.config.*`, etc.)
- Package manifests or lockfiles (`package.json`, `pyproject.toml`, etc.)
- Existing development scripts
- Existing `.env*` files
- `AGENTS.md`, `.agents/skills/...`, or `.gitignore` (unless the user explicitly asked for agent docs)

Normal gitignored build artifacts, dependency installs, and explicitly configured `worktree:` hydration are permitted.

**If an application behavior cannot be configured via `runtree.yaml`** (for example, a hardcoded dev origin/port literal inside source code with no env var override):
1. Leave the application source file byte-for-byte untouched.
2. Complete all supported configuration in `runtree.yaml`.
3. Report the exact `file:line`, hardcoded value, feature impact, and suggested optional human-approved fix (or fixed `route.appPort` trade-off) in your final summary.
Never silently modify application code to make verification pass.

### What `runtree` Is
`runtree` is a zero-dependency single-binary CLI that orchestrates multi-service development stacks across parallel git worktrees and environments using built-in OS PTY split panes, dynamic port allocation, and either a built-in HTTP/WS/TLS reverse proxy (`mode: proxy`) or direct app-served HTTP/HTTPS ports (`mode: direct`).

### Current Repo Snapshot
- {cfg_status}
- Package manager: `{pm}` · Monorepo: `{mono}` · Docker Compose: `{compose}`
- Confirm runnable services from repository evidence:{extra_snapshot}

### Phase 1 — Learn Schema & Inspect This Repository
1. Query `runtree`'s offline docs on demand instead of guessing schema keys:
   - `runtree docs --section list` and `runtree docs --section <name>` (`routing`, `env`, `ready`, `verify`, `tasks`, `worktrees`, `templates`, `commands`, `recipes`).
   - `runtree docs --schema list`, `runtree docs --schema <Def> --fields-only --compact` for names/types/defaults, `runtree docs --schema <Def> --props --compact` for descriptions, or `runtree docs --schema <Def> --field <name> --compact`.
   - Do NOT invent an unpublished `$schema` URL in `runtree.yaml`.
2. Inspect the repository's actual stack, scripts, manifests, environment loading, domains/TLS, and external dependencies without forcing assumptions:
   - Identify every runnable service, background worker, shared/external dependency (local DBs, SSH tunnels, remote staging services, Docker containers), and existing setup/sync scripts.
   - Check how services bind ports and hosts (`PORT`, custom env vars, CLI flags, custom local domains, existing HTTPS certificates).
   - Search config, env files and application code for hardcoded development origins, CORS allowlists, OAuth/SSO callbacks and redirects, invitation/share links, WebSocket endpoints, JSON-encoded service URL maps and fallback port literals. Trace actual runtime use before flagging a hit; distinguish examples, tests and intentional external URLs.
   - Check machine prerequisites (required tool versions, auth sessions, cert files, `/etc/hosts` entries) and what a fresh git worktree needs (`worktree.copy` / `worktree.clone` / `worktree.postCreate`).

### Phase 2 — Author `runtree.yaml` (Single-File Principle)
Choose only the `runtree.yaml` primitives that fit **this** repository:
- **Routing (`proxy` vs `direct`):**
  - **Built-in reverse proxy (`routing.mode: proxy`, default):** Best for `*.localhost` stacks; supports `route.paths` (same-origin `/api`, `/ws` prefix mounts bypassing dev proxies & CORS) and `{{{{ services.<id>.internalUrl }}}}` to avoid `508` loops.
  - **Direct HTTP/HTTPS (`routing: {{ mode: direct, https: true, host: local.example.io }}` or per-service `route: {{ mode: direct, protocol: https, host: ..., path: /app }}`):** Best when the app already owns its domain, trusted TLS certs, cookies, or HMR host. Allocates dynamic ports, injects `$PORT` + framework `--port` flags without clobbering `vite.config.*` `server.host`, and exposes `{{{{ origin }}}}`, `{{{{ wsOrigin }}}}`, and `{{{{ url }}}}` (`origin + path`).
  - Use `route.portVar` for non-standard port env vars, `route.appPort` only when an app strictly requires a fixed port (conflicts fail fast with `PORT_IN_USE`), and `ports:` for non-HTTP TCP services.
- **Environment & JSON Overrides:**
  - Precedence (lowest → highest): `.env` files (`envFiles:`, use `{{ path: "...", required: true }}` to fail fast) → root `env:` → `environments.<env>.env:` → `services.<id>.env:` → `serviceOverrides.<id>.env:`. Use `envExclude:` to keep backend secrets out of frontend services.
  - For JSON-encoded env vars (e.g. regional URL maps), use `envJson:` (define full JSON) or `envJsonPatch:` (RFC 7396 merge patch preserving existing keys from `envFiles`).
  - Never hardcode real secrets or personal host paths (`/Users/...`, `/home/...`, `proxy:`, `open:`) in committed `runtree.yaml`.
- **Shared/External Infra, Prerequisites, Tasks, Readiness & Verify:**
  - Use `scope: shared` + `detect: {{ port: ..., matchCwd: false }}` for shared/external services (reused automatically and never killed on `runtree stop`; omit `docker` from `detect.process`).
  - Declare repo-specific machine requirements under `prerequisites:` (`file`, `host`, `command`, `skipIfReused`, `hint`) so `runtree doctor --services` gives actionable onboarding errors.
  - Keep any needed helper scripts inline inside `tasks:` / `ready:` / `verify:` using `shell:` (e.g. `node --input-type=module`, `python3`, `bash`) + `command: |` + `interpolate: false` (never create extra helper script files in the repo; do NOT double-escape `$${{` inside `interpolate: false`).
  - Make `beforeStart` / `afterReady` tasks idempotent and attach them to app services (never to `scope: shared` services, which skip hooks when reused).
   - Add `verify:` smoke checks where valuable.
- **Fast, isolated worktree setup:**
   - Use `worktree.copy` for small gitignored config, certificate and env files. Prefer `worktree.clone` for reusable dependency trees or caches (e.g. `clone: [node_modules, apps/web/.next/cache]`). Copy-on-Write (CoW) seeds linked worktrees from the main checkout without sharing writes. Never byte-copy or symlink dependency trees. Rebuild Python `.venv` locally (absolute shebangs), e.g. with `uv sync --frozen`.
   - Pair each dependency clone with a `worktree.postCreate` install for fresh checkouts, missing sources, unsupported filesystems and cross-volume worktrees. Use inferred inputs or explicit repo-relative paths, e.g. `{{ command: "cd apps/web && npm ci", inputs: [apps/web/package-lock.json, apps/web/package.json] }}` for `apps/web/node_modules`.
   - Declare `outputs` on a structured `postCreate` hook only when cloning every listed directory and matching watched inputs fully satisfy it. Without outputs the hook runs initially. Split out code generation and other steps the clone cannot satisfy; set `skipOnClone: false` on those hooks.

### Phase 3 — Validate & Verify Live
1. Run `runtree doctor --services --json` and `runtree start --dry-run --compact --json` (pass `--allow-missing-env` to preview remote envs without local secrets). Trace dependencies using symbolic ports like `<api-port>` and `<api-metrics-port>`; use real URLs only after startup.
2. Run `runtree start --compact --json` and confirm `exit 0` (every service ready and configured `verify:` checks passing). Omit `--compact` for full successful task output.
3. Inspect `runtree status -w current --compact --json` and `runtree url --json` (and `runtree verify --json` if configured). On failure, inspect `runtree logs <service> --plain --grep error`.
4. Verify idempotency by re-running `runtree start --compact --json` and checking for reused services. `restart` intentionally recycles them.
5. If a linked worktree is available, preview hydration there with `runtree wt setup --dry-run --json`. Check `postCreatePlan` reasons. A dry run lists candidates; only a real setup can confirm CoW support. For `deferred` or `unverified` env files, run `runtree wt setup --json` and repeat strict validation before claiming success.

### Phase 4 — Repository Integrity Check
Run `git status --short` and verify that **only `runtree.yaml`** was added or modified relative to your starting working tree (zero source edits, zero `.gitignore` edits, zero extra files unless explicitly requested by the user).

### Done Criteria
- [ ] `git status --short` confirms ONLY `runtree.yaml` was added/modified (strict zero-source-change).
- [ ] `runtree doctor --services --json` is healthy (`ok: true`, no config/portability/prerequisite failures).
- [ ] `runtree start --compact --json` exits `0` with live ports/URLs resolved (`runtree status -w current --compact --json` & `runtree url --json`).
- [ ] Re-running `runtree start --compact --json` is idempotent, and `worktree:` hydration is configured for parallel worktrees where needed.
- [ ] Any hardcoded source-code limitations that cannot be expressed in `runtree.yaml` are clearly reported (file:line + impact) without modifying source files.
"#,
        pm = hints.package_manager(),
        mono = hints.is_monorepo,
        compose = !hints.compose_files.is_empty(),
    )
}

fn describe_host_platform() -> String {
    let os = std::env::consts::OS;
    let arch = std::env::consts::ARCH;
    let is_wsl = std::env::var("WSL_DISTRO_NAME").is_ok() || std::env::var("WSL_INTEROP").is_ok();
    if is_wsl {
        format!("{os}/{arch} (WSL2)")
    } else {
        format!("{os}/{arch}")
    }
}

/// Generates a teammate/new-machine onboarding prompt for a repository that ALREADY has
/// `runtree.yaml` committed. Instructs the coding agent to verify prerequisites, initialize
/// missing `.env` files from `.env.example`, bootstrap `main` via `runtree wt setup`, and start
/// & verify the stack WITHOUT modifying committed `runtree.yaml` or app source files.
pub fn build_onboard_prompt(
    repo_root: &Path,
    wt_path: &Path,
    worktree: &WorktreeInfo,
    config: &RuntreeConfig,
    config_path: &Path,
) -> String {
    let default_env = get_default_env_name(config);
    let platform = describe_host_platform();

    let mut shared_svcs = Vec::new();
    let mut app_svcs = Vec::new();
    if let Some(env_cfg) = config.environments.get(&default_env) {
        for id in &env_cfg.services {
            if let Some(svc) = config.services.get(id) {
                match svc.scope {
                    ServiceScope::Shared => shared_svcs.push(id.as_str()),
                    ServiceScope::Worktree => app_svcs.push(id.as_str()),
                }
            }
        }
    }

    let missing_templates = find_missing_env_template_pairs(config, wt_path);
    let env_template_line = if missing_templates.is_empty() {
        "All configured `.env` files are already present (or no `.env.example` templates missing)."
            .to_string()
    } else {
        let pairs: Vec<String> = missing_templates
            .iter()
            .map(|(dst, tpl)| format!("`{dst}` ← `{tpl}`"))
            .collect();
        format!("Missing gitignored env files with templates: {}", pairs.join(", "))
    };

    let wt_stamp_exists = load_worktree_state(&wt_path.to_string_lossy())
        .map(|r| r.state == "ready")
        .unwrap_or(false);
    let post_create_line = if config.worktree.post_create.is_empty() {
        "None configured.".to_string()
    } else {
        let joined = config
            .worktree
            .post_create
            .iter()
            .map(|h| h.command())
            .collect::<Vec<_>>()
            .join(" && ");
        format!("`{joined}` (bootstrapped={wt_stamp_exists})")
    };

    // Fast read-only preflight snapshot for the default environment
    let mut preflight_lines = Vec::new();
    if let Ok(resolved) = resolve_deployment(
        config,
        worktree,
        &default_env,
        &repo_root.to_string_lossy(),
        &ResolveOptions {
            allow_missing_required_env: true,
            ..Default::default()
        },
    ) {
        let snap = SystemProcessSnapshot::capture();
        let empty_managed = std::collections::BTreeSet::new();
        let caller_path = std::env::var("PATH").ok();
        let mut seen_bins: HashSet<String> = HashSet::new();
        for svc in &resolved.services {
            let ext_desc = if svc.scope == ServiceScope::Shared {
                detect_external_service(svc, &snap, &empty_managed).map(|(_, port, cmd)| {
                    match (port, cmd) {
                        (Some(p), Some(c)) => format!("external {c} on :{p}"),
                        (Some(p), None) => format!("external listener on :{p}"),
                        _ => "external process".to_string(),
                    }
                })
            } else {
                None
            };
            let check = check_service_binary_preflight_with_external(
                &svc.id,
                &svc.command,
                Path::new(&svc.cwd),
                &svc.env,
                caller_path.as_deref(),
                ext_desc.as_deref(),
            );
            let _ = seen_bins.insert(check.binary.clone());
            if check.ok {
                let ver = check
                    .version
                    .as_deref()
                    .map(|v| format!(" ({v})"))
                    .unwrap_or_default();
                preflight_lines.push(format!("  - `{}`: OK — `{}`{ver}", check.service, check.binary));
            } else {
                preflight_lines.push(format!(
                    "  - `{}`: {} — {}",
                    check.service,
                    check.status.to_uppercase(),
                    check.error.as_deref().unwrap_or("binary check failed")
                ));
            }
        }
    }

    let preflight_block = if preflight_lines.is_empty() {
        "  - (run `runtree doctor --services --json` to inspect runtimes)".to_string()
    } else {
        preflight_lines.join("\n")
    };

    let personal_cfg_status = match (
        find_user_config_file(),
        find_project_user_config_file(repo_root),
    ) {
        (Some(u), Some(p)) => format!("Global `{}`, per-repo `{}`", u.display(), p.display()),
        (Some(u), None) => format!("Global `{}`", u.display()),
        (None, Some(p)) => format!("Per-repo `{}`", p.display()),
        (None, None) => {
            let proj_hint = project_user_config_path_hint(repo_root)
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "~/.runtree/projects/<hash>/config.yaml".into());
            format!(
                "None yet (optional — `~/.runtree/config.yaml` for global prefs or `{proj_hint}` for per-repo overrides)"
            )
        }
    };

    let shared_summary = if shared_svcs.is_empty() {
        "none".to_string()
    } else {
        shared_svcs.join(", ")
    };
    let app_summary = if app_svcs.is_empty() {
        "none".to_string()
    } else {
        app_svcs.join(", ")
    };

    let uses_docker = config.services.values().any(|s| {
        let lower = s.command.to_ascii_lowercase();
        lower.contains("docker") || lower.contains("podman")
    });
    let uses_proxy = config.routing.enabled && config.routing.mode == RouteMode::Proxy;
    let has_env_files = !config.env_files.is_empty()
        || config.environments.values().any(|e| !e.env_files.is_empty())
        || config.services.values().any(|s| !s.env_files.is_empty());

    let notes_block = if config.notes.is_empty() {
        String::new()
    } else {
        let items: Vec<String> = config.notes.iter().map(|n| format!("- {n}")).collect();
        format!("\n### Project Notes\n{}\n", items.join("\n"))
    };

    let mut prereq_bullets = vec![
        "   - Missing or broken runtime binaries: tell the user what is missing and ask before installing system-wide tools."
            .to_string(),
    ];
    if !config.prerequisites.is_empty() {
        prereq_bullets.push(
            "   - Failing `prerequisites` checks: follow each check's `hint` (e.g. auth login, cert setup, or `/etc/hosts` entry)."
                .to_string(),
        );
    }
    if uses_docker {
        prereq_bullets.push(
            "   - `daemon_stopped` on Docker/Podman services: ask the user to start their container runtime (or note that native processes on the same port are reused automatically)."
                .to_string(),
        );
    }
    if uses_proxy {
        prereq_bullets.push(format!(
            "   - Port conflicts on the built-in proxy port (`{}`) or wildcard `*.localhost` DNS warnings: explain clearly and offer a personal override in `~/.runtree/config.yaml`.",
            config.routing.effective_port()
        ));
    }

    let env_phase = if has_env_files || !missing_templates.is_empty() {
        "\n### Phase 2 — Initialize Missing Gitignored Env Files\n\
         1. If any configured `envFiles` are missing and sibling `.env.example` / `.env.sample` templates exist, copy them (or run `runtree wt setup --from-example --json`, which never overwrites existing files).\n\
         2. Populate local development values as needed and ask the user for any real credentials/secrets (never commit `.env` files).\n"
    } else {
        ""
    };

    let clone_note = clone_guidance(config)
        .map(|note| format!("\n- {note}"))
        .unwrap_or_default();
    let bootstrap_phase = if !config.worktree.post_create.is_empty()
        || (!worktree.is_main && !config.worktree.clone.is_empty())
    {
        "\n### Phase 3 — Bootstrap Checkout (`runtree wt setup --json`)\n\
         1. Run `runtree wt setup --json` and check the hydration status, warnings and missing sources.\n\
         2. If any step fails (e.g. toolchain version mismatch), resolve the local environment issue and re-run `runtree wt setup --json`.\n"
    } else {
        ""
    };

    format!(
        r#"You are onboarding this developer's machine to run **`{project}`** locally using its existing **`runtree`** configuration.

> **GOLDEN RULE — DO NOT EDIT COMMITTED CONFIG OR APP SOURCE:**
> `{cfg_display}` is already configured and shared by the whole team. **Do NOT rewrite `runtree.yaml`**, bundler configs (`vite.config.*`, `next.config.*`), or app source files unless the user explicitly reports a genuine repo bug. Put any personal machine preferences strictly in **`~/.runtree/config.yaml`** (machine-wide) or **`~/.runtree/projects/<hash>/config.yaml`** (per-repo, no `.gitignore` changes needed).

### Current Machine & Repo Snapshot
- Platform: `{platform}` · Worktree: `{wt_slug}` (`isMain={is_main}`)
- Committed config: `{cfg_display}` · Default env: `{default_env}`
- Services (`{default_env}`): app `[{app_summary}]` · shared infra `[{shared_summary}]`
- Bootstrap (`worktree.postCreate`): {post_create_line}{clone_note}
- Local env files: {env_template_line}
- Personal user config: {personal_cfg_status}
- Live service preflight:
{preflight_block}
{notes_block}
### Phase 1 — Verify Prerequisites (`runtree doctor --services --json`)
1. Run `runtree doctor --services --json` (run unsandboxed if `sandboxRestricted: true`).
2. Resolve any failing prerequisite before booting services:
{prereq_bullets}
{env_phase}{bootstrap_phase}
### Final Phase — Start, Verify & Hand Off
1. Run `runtree start -e {default_env} --compact --json` and confirm `exit 0`.
2. On failure, inspect `runtree logs <service> --plain --grep error` and fix the local machine issue (without altering committed `runtree.yaml` or app source).
3. Run `runtree status -w current --compact --json` and `runtree url --json`, then hand off to the user:
   - The live service URLs and quick commands: `runtree` (TUI), `runtree open`, `runtree url <service>`, `runtree stop`, and `runtree wt new <branch>`.

### Done Criteria
- [ ] `runtree doctor --services --json` is healthy (`ok: true`) on this machine.
- [ ] `runtree start -e {default_env} --compact --json` exits `0`.
- [ ] `git status` is clean — committed `runtree.yaml` and repo files were not modified.
"#,
        project = config.project,
        cfg_display = config_path.display(),
        wt_slug = worktree.slug,
        is_main = worktree.is_main,
        prereq_bullets = prereq_bullets.join("\n"),
    )
}

/// Generates dynamic, strictly config-driven operating instructions (`runtree prompt operate`)
/// so coding agents can learn how to operate a single-file `runtree.yaml` repo with zero
/// extra `SKILL.md` or `AGENTS.md` files committed.
pub fn build_operate_prompt(config: &RuntreeConfig, config_path: &Path) -> String {
    let body = render_operating_instructions(config);
    format!(
        "{body}\n\n---\n_Generated dynamically from `{}` by `runtree prompt operate`._\n",
        config_path.display()
    )
}

/// Generates a structured diagnostic prompt for an AI coding agent to debug a failing stack or service.
pub fn build_debug_prompt(
    repo_name: &str,
    worktree_slug: &str,
    env_name: &str,
    service_filter: Option<&str>,
    status_json: &str,
    recent_logs: Option<&str>,
) -> String {
    let target = service_filter.unwrap_or("the active stack");
    let logs_section = match recent_logs {
        Some(logs) if !logs.trim().is_empty() => format!("\n### Recent Redacted Logs ({target})\n```\n{logs}\n```\n"),
        _ => String::new(),
    };

    format!(
        r#"Debug `{target}` in **`{repo_name}`** (worktree `{worktree_slug}`, env `{env_name}`) managed by `runtree`.

### Live `runtree status --json` Snapshot
```json
{status_json}
```
{logs_section}
### Investigation Checklist
1. Run `runtree doctor --services --json` and `runtree status --routes --json` to check daemon/proxy health, config warnings, sandbox restrictions (`--state-dir /tmp/runtree` if blocked), and service binary resolution.
2. Search service logs cleanly with `runtree logs <service> -w {worktree_slug} -n 200 --plain --grep error` (or `--json`) and inspect resolved env vars with `runtree env <service> -w {worktree_slug} -e {env_name} --json`. Compare with `--configured` to identify live route port/host overrides.
3. Run `runtree verify -w {worktree_slug} -e {env_name} --json` to see which post-start health/smoke checks are failing.
4. Check the most common root causes:
   - **Early crash (`exitCode: 7` / `SERVICE_EXITED`):** check missing `.env` or deps in a fresh worktree (`runtree wt setup --json`), broken shims (`doctor --services`), missing env vars, or unapplied dev-mode DB migrations (`runtree run <task>`).
   - **Readiness timeout or verify failure (`exitCode: 6`):** check `details.lastFailure` and OS-observed `details.listeningPorts`. Treat `details.portsMentionedInLogs` as clues only; a logged URL can point to another process.
   - **`508 Loop Detected`:** frontend dev proxy forwarding to `$RUNTREE_URL_<SVC>` without `changeOrigin: true` (prefer `route.paths` or `{{{{ services.<api>.internalUrl }}}}`).
   - **Cross-worktree glitches:** hardcoded `localhost:<port>` in `APP_URL`/`CORS_ORIGIN`/`NEXTAUTH_URL` or shared Redis missing `/{{{{ worktree.slot % 16 }}}}` / key prefix.
5. After fixing the root cause, restart with `runtree restart <service> -w {worktree_slug} -e {env_name} --compact --json`, re-run `runtree verify -w {worktree_slug} -e {env_name} --json`, and confirm `runtree status -w {worktree_slug} -e {env_name} --compact --json` reports the expected services running.
"#
    )
}
