use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use runtree_protocol::{RuntreeConfig, ServiceScope, WorktreeInfo};

use crate::config::find_config_file;
use crate::detector::detect_external_service;
use crate::framework::check_service_binary_preflight_with_external;
use crate::paths::find_user_config_file;
use crate::process_probe::SystemProcessSnapshot;
use crate::resolver::{ResolveOptions, get_default_env_name, resolve_deployment};
use crate::scaffolder::detect_starter_config;
use crate::worktree_state::load_worktree_state;
use crate::worktrees::find_missing_env_template_pairs;

#[derive(Debug, Default)]
struct RepoSetupHints {
    env_files: BTreeSet<String>,
    lockfiles: BTreeSet<String>,
    migration_tools: BTreeSet<String>,
    dev_proxy_configs: BTreeSet<String>,
    has_procfile: bool,
    has_worktreeinclude: bool,
}

fn collect_candidate_dirs(repo_root: &Path) -> Vec<(String, PathBuf)> {
    let mut dirs = vec![(String::new(), repo_root.to_path_buf())];
    for parent in ["apps", "services", "packages"] {
        let container = repo_root.join(parent);
        if let Ok(entries) = fs::read_dir(&container) {
            let mut subdirs: Vec<_> = entries
                .filter_map(Result::ok)
                .filter(|e| e.path().is_dir())
                .collect();
            subdirs.sort_by_key(|e| e.file_name());
            for entry in subdirs {
                let name = entry.file_name().to_string_lossy().to_string();
                dirs.push((format!("{parent}/{name}/"), entry.path()));
            }
        }
    }
    for top in [
        "frontend", "backend", "web", "api", "client", "server", "worker", "app",
    ] {
        let p = repo_root.join(top);
        if p.is_dir() {
            dirs.push((format!("{top}/"), p));
        }
    }
    dirs
}

fn scan_repo_hints(repo_root: &Path) -> RepoSetupHints {
    let mut hints = RepoSetupHints::default();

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
    ];
    let lockfile_names = [
        "uv.lock",
        "pnpm-lock.yaml",
        "bun.lock",
        "bun.lockb",
        "yarn.lock",
        "package-lock.json",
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
        for env_name in env_file_names {
            if dir.join(env_name).is_file() {
                hints.env_files.insert(format!("{prefix}{env_name}"));
            }
        }
        for lf in lockfile_names {
            if dir.join(lf).is_file() {
                hints.lockfiles.insert(format!("{prefix}{lf}"));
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
            if cargo_raw.contains("sqlx") {
                hints.migration_tools.insert("sqlx".into());
            }
        }
    }

    hints
}

/// Generates a rich, ready-to-paste prompt instructing an AI coding agent to configure
/// and verify `runtree.yaml` for the current repository.
pub fn build_setup_prompt(repo_root: &Path, repo_name: &str) -> String {
    let existing_cfg = find_config_file(repo_root);
    let (_, summary) = detect_starter_config(repo_root, repo_name);
    let hints = scan_repo_hints(repo_root);

    let cfg_status = match existing_cfg {
        Some(p) => format!(
            "Existing config found at `{}` (update/refine it — if you are onboarding a new developer machine rather than editing committed `runtree.yaml`, use `runtree prompt onboard` instead).",
            p.display()
        ),
        None => "No `runtree.yaml` exists yet (create one at the repository root).".to_string(),
    };

    let mut extra_snapshot = String::new();
    if !hints.env_files.is_empty() {
        let joined: Vec<&str> = hints.env_files.iter().map(String::as_str).collect();
        extra_snapshot.push_str(&format!("\n- Detected env files: `{}`", joined.join(", ")));
    }
    if !hints.lockfiles.is_empty() {
        let joined: Vec<&str> = hints.lockfiles.iter().map(String::as_str).collect();
        extra_snapshot.push_str(&format!(
            "\n- Detected lockfiles: `{}` (wire fast cache-backed installs into `worktree.postCreate`!)",
            joined.join(", ")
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

### What `runtree` Is
`runtree` is a zero-dependency single-binary CLI that runs multi-service dev stacks across parallel git worktrees and environments (`local`, `staging`, `production`) using built-in OS PTY split panes (runner + pre-sourced debug shell) and a built-in HTTP/WS/local-HTTPS reverse proxy (`*.localhost:1356`).

### Current Repo Snapshot
- {cfg_status}
- Package manager: `{pm}` · Monorepo: `{mono}` · Docker Compose: `{compose}`
- Candidate services: `{services}`{extra_snapshot}

### Phase 1 — Learn Schema & Inspect This Repo
1. Run `runtree docs --section list` (read focused sections like `runtree docs --section routing` or `runtree docs --section tasks` to avoid truncation). For exact JSON Schema fields with minimal tokens, run `runtree docs --schema list`, `runtree docs --schema <Def> --props --compact` (shallow properties without recursive `$defs`), or `runtree docs --schema <Def> --field <name> --compact` (single property, e.g. `runtree docs --schema ServiceConfig --field ready --compact`). Do NOT guess an unpublished `$schema` URL in `runtree.yaml` (omit `$schema` or generate one locally with `runtree docs --schema`).
2. Inspect `package.json` (root & workspaces), `docker-compose.yml`, `.env.example`, `Procfile`, and frontend proxy configs (`vite.config.*`, `next.config.*`, etc.) to identify:
   - All app services, **background workers / queues** (`bullmq`, `celery`, `sidekiq`), and separate WebSocket/collab servers.
   - **Dev-mode migrations & seeds:** check whether the backend disables automatic migrations when `NODE_ENV=development` (common in NestJS/TypeORM, Prisma, Django, Rails, Alembic) and whether an empty per-worktree DB needs a seed task.
   - **Health endpoints:** inspect what JSON or text `/health` (or `/api/health`) actually returns (e.g. `{{"status":"ok","info":{{"database":{{"status":"up"}}}}}}`).
   - **Hardcoded `localhost:<port>` env vars:** search `.env.example` & config code for self-URL, auth, OAuth callback, and CORS vars (`APP_URL`, `NEXTAUTH_URL`, `BETTER_AUTH_URL`, `CORS_ORIGIN`, `FRONTEND_URL`, `CSRF_TRUSTED_ORIGINS`, `NEXT_PUBLIC_*`, `VITE_*`).
   - **New-worktree prerequisites:** check for gitignored `.env` files, monorepo build/codegen steps (`prisma generate`, `packages/*/dist`), or install steps needed after `git worktree add`.

### Phase 2 — Author `runtree.yaml` at Repo Root
- **Routing & Zero-Source-Change Principle (IMPORTANT):** Do **NOT** edit `vite.config.*`, `next.config.*`, `webpack.config.*`, or app source code unless strictly unavoidable!
  - Configure `routing: {{ enabled: true, tld: localhost, port: 1356 }}`.
  - **Same-origin path routing:** If the frontend proxies `/api`, `/socket.io`, `/collab`, or `/ws` to the backend (especially with `changeOrigin: false` or a hardcoded `localhost:3000`), set `route: {{ paths: ["/api", "/socket.io", "/collab"], link: false }}` on the backend (with `ready: {{ http: "{{{{ internalUrl }}}}/api/health" }}`) and `route: true` on the frontend — eliminates proxy loops, CORS issues, and works over a single port in cloud sandboxes with automatic Vite `allowedHosts` bypass.
  - **Direct loopback env templates:** Point server-side proxy targets at `{{{{ services.<api>.internalUrl }}}}` (`http://127.0.0.1:<port>`) instead of `{{{{ services.<api>.url }}}}` to avoid proxy loops.
  - **Port injection:** `route.injectFlags` (default `true`) auto-injects port/host flags across 20+ frameworks & wrappers (`pnpm/npm/bun`, monorepo workspace filters like `pnpm --filter ./apps/client run dev` / `npm -w` / `yarn --cwd` / `bun --cwd`, `cross-env`, `dotenv`, `uv run`, `bundle exec`). Always check `effectiveCommand` & `runtimeNotes` in `--dry-run` to confirm flags were injected; if an app reads a non-standard port env var (`API_PORT`, `BACKEND_PORT`), set `route.portVar`; if it strictly ignores `$PORT` and CLI flags, set `route.appPort`.
  - **Background workers:** Omit `route:` and wire `dependsOn:` + shared env (`envFiles` / `env`).
- **Self-URLs, CORS, Shared Env & Secrets:**
  - Put shared `.env` files and variables used across environments at top-level `envFiles:` / `env:` (precedence: `.env` files load first, then root `env:` → `environments.<env>.env:` → `services.<id>.env:` → `serviceOverrides.<id>.env:`; explicit `env:` always wins over `.env`). To prevent frontend services from inheriting backend DB/Redis credentials set at env/root level, add `envExclude: [DATABASE_URL, REDIS_URL, POSTGRES_*]` on the frontend service.
  - Override self-URL / auth / CORS env vars (`APP_URL`, `NEXTAUTH_URL`, `CORS_ORIGIN`, `FRONTEND_URL`, `NEXT_PUBLIC_*`, `VITE_*`) to `{{{{ url }}}}` or `{{{{ services.<web>.url }}}}` so parallel worktrees never cross-redirect or collide on cookies/CORS.
  - **Never hardcode real secrets** in committed `runtree.yaml` — load from `envFiles: [.env]` or use `${{VAR:-dev-fallback}}` (note: `${{VAR:-fallback}}` consults loaded `envFiles` first, then `env:`, then host OS env). For remote environments like `staging`, guard against accidentally falling back to local `.env` by using `envFiles: [{{ path: ".env.staging", required: true }}]` and/or `${{VAR:?Set VAR in .env.staging}}`!
- **Shared Infra, Per-Worktree Isolation & Worktree Hooks:**
  - Mark databases/Redis/queues with `scope: shared` and `detect: {{ port: 5432, matchCwd: false }}` (do **NOT** put `docker` in `detect.process` — container port-forwarders like `com.docker.backend` / OrbStack / Colima on `detect.port` are accepted automatically, and `detect.process` strictly filters listeners on that port). If the repo's `docker-compose.yml` is production-only, use foreground `docker run --rm --name {{{{ project }}}}-postgres -p 5432:5432 -v {{{{ project }}}}_pgdata:...` with named volumes so data persists and `runtree stop` cleans up `--rm` containers automatically.
  - **Readiness probes for DBs & caches:** For Redis/Memcached/NATS/SMTP, use built-in generic **`ready: {{ tcp: "127.0.0.1:6379", tcpSend: "PING\r\n", tcpExpect: "+PONG" }}`** (zero inline script needed!). For Postgres/MongoDB without host CLIs (`pg_isready`), set **`ready.dir`** (e.g. `dir: apps/server`) + **`ready.envFrom: server`** + `shell: node --input-type=module` so inline probes import project drivers cleanly with no `createRequire` path hacks.
  - **Isolate per-worktree state across every datastore:**
    - SQL DBs: per-worktree DB/schema via `{{{{ project }}}}_{{{{ worktree.dbSlug }}}}` (or isolated per-worktree containers via `ports: [db]`).
    - Shared Redis: isolate per worktree via `redis://127.0.0.1:6379/{{{{ worktree.slot % 16 }}}}` (modulo 16 keeps DB index within `0..15`!) or `REDIS_PREFIX={{{{ worktree.dbSlug }}}}:` so queues/sessions never collide across branches. Note: Redis pub/sub channels (e.g. Socket.IO Redis adapter) are global across DB indexes, so use a key/channel prefix when full pub/sub isolation is supported.
    - Local file uploads / SQLite: isolate paths with `{{{{ worktree.path }}}}` or `{{{{ worktree.dbSlug }}}}`.
  - **Attach `beforeStart: [ensure-db, migrate]` (and post-boot `afterReady: [seed]` if seeding needs a running server) to the backend app service — NEVER to the `scope: shared` DB service** (reused/external DBs skip hooks!). Make every task **idempotent** so repeated `runtree start` runs always succeed, and clear them in remote environments via `serviceOverrides.<svc>.beforeStart: []` / `afterReady: []`.
  - Configure `worktree:` hooks (executed automatically on first `runtree start` in any externally created worktree, via `runtree wt setup`, and on `runtree wt new`):
    - `copy: [".env", "backend/.env"]` for small gitignored config/secret files (skips existing files unless `--force`).
    - `postCreate:` for cache-backed dependency installs (`pnpm install --frozen-lockfile`, `uv sync --frozen`, `bun install --frozen-lockfile`) and codegen — **never copy or symlink `node_modules` or `.venv`** (modern package managers deduplicate via global hardlink stores while preserving per-worktree isolation). `runtree` automatically infers lockfile/config inputs (`pnpm-lock.yaml`, `.npmrc`, `uv.lock`, `package-lock.json`, `Cargo.lock`, etc.) and re-runs affected hooks on `runtree start` after `git pull` / `git merge` (even on `main`), plus injects non-interactive defaults (`--config.confirmModulesPurge=false` on `pnpm install`, `COREPACK_ENABLE_DOWNLOAD_PROMPT=0`, `npm_config_yes=true`, `PIP_NO_INPUT=1`). For custom codegen hooks (e.g. Prisma/OpenAPI), use `{{ command: "...", inputs: ["prisma/schema.prisma"] }}`.
    - `preRemove: ["runtree run drop-db"]` (runs inside the worktree on `runtree wt rm`) and optional `postRemove:` (runs from `main` on `runtree wt gc` after external deletion, expanded with the deleted worktree's `{{{{ worktree.dbSlug }}}}`).
- **Single-File Principle (`shell:` + Inline `command: |`) & Escaping:**
  - **Keep all runtree config & helper logic inside `runtree.yaml` — do NOT create separate helper script files (`scripts/runtree/*.mjs`, etc.) unless strictly unavoidable!**
  - For non-trivial DB init/ping/drop/check scripts (especially when host CLIs like `psql`/`pg_isready` aren't installed), use **`shell: node --input-type=module`** (or `node`, `python3`, `bash`) with a YAML multiline **`command: |`** block and **`interpolate: false`** directly inside `tasks:`, `ready:`, or `verify:` — `runtree` passes the script directly as argv with **zero shell quoting** and full access to resolved env vars (`process.env.DATABASE_URL`, `RUNTREE_*`, etc.).
  - **Escaping rule:** ONLY escape literal `${{VAR}}` as `$${{VAR}}` when `interpolate: true` (default). Inside an **`interpolate: false`** block, write `${{VAR}}` directly — **do NOT write `$${{VAR}}`** (which leaves literal `$$`!).
- **Deep Readiness & Post-Start `verify:` Smoke Checks (Optional but High-Value):**
  - Where a health endpoint returns JSON, assert real dependency health via `ready.json` (e.g. `json: {{ status: "ok", "info.database.status": "up" }}` or matcher objects like `{{ "$exists": true }}`, `{{ "$nonEmpty": true }}`, `{{ "$ne": null }}`, `{{ "$contains": "..." }}`) or `ready.bodyContains`.
  - Add a lightweight `verify:` block checking the main web URL (`status: 200`, `bodyNotContains: "Something went wrong"`) and a key API endpoint (supports `method`, `headers`, `body`, and `json` matchers) so `runtree start` catches empty schemas or broken routes automatically (instead of passing on an unmigrated `/api/health`). For Vite SPA frontends where `GET /` only serves static `index.html`, also verify the entry module (e.g. `/src/main.tsx` or `/src/main.jsx` returning `status: 200`) to catch broken imports or missing `node_modules` packages immediately.
- **Links, Team Portability & Environments:**
  - Add useful `links:` (API docs, DB links using **`query: {{ statusColor: "{{{{ env.color }}}}" }}`** — never append `?statusColor=...` directly, which breaks URLs that already have `?schema=public`). Native `app:` hints (e.g. `TablePlus`) fall back gracefully on Linux/macOS without that app and can be overridden per developer in `~/.runtree/config.yaml`.
  - **Team Portability (IMPORTANT):** Committed `runtree.yaml` is shared by teammates across macOS, Linux, and WSL2. **Never** commit personal machine paths (`/Users/...`, `/home/...`, `/opt/homebrew/...`, `~/Library/...`), `proxy:` (Proxyman), personal `open:` overrides, or non-default `routing.tld` into `runtree.yaml` — those belong in `~/.runtree/config.yaml` (machine-wide) or gitignored `runtree.local.yaml`.
  - Keep `worktree.postCreate:` clean and idempotent — it also powers Day-0 teammate onboarding on fresh clones via `runtree wt setup`.
  - Define realistic `environments:` (`local` with `default: true`; `staging` with `confirm: true` omitting local DB/Redis — `dependsOn` prunes automatically).

### Phase 3 — Sync Agent Docs, Validate & Verify Live
1. Run `runtree init --agents-only --force --yes` **after** finalizing `runtree.yaml` so `.agents/skills/runtree/SKILL.md` and `AGENTS.md` stay in sync.
2. Run `runtree doctor --services --json` and `runtree start -e local --dry-run --compact --json` (and `-e staging --dry-run --allow-missing-env --compact --json` to verify `beforeStart: []` / `afterReady: []` without creating a temporary `.env.staging`). If running inside a sandbox that blocks `~/.runtree`, run unsandboxed or pass `--state-dir /tmp/runtree`.
3. Run `runtree start -e local --json` and confirm `exit 0` (every service ready AND all `verify:` checks passed). Check `services[].note` in output — if a shared DB/Redis was reused from an external PID, its `command` was not executed, so verify that command is valid for clean machines (or test with `--no-reuse`). To verify the full fresh-DB path (`ensure-db` + `migrate` + `seed` + `verify:`), run `runtree run drop-db && runtree restart -e local --json` (full `restart` re-runs all hooks!), or test against a scratch DB with single-quoted `--set` (avoids zsh `?` globbing): `runtree run ensure-db --set 'DATABASE_URL=...'` (and clean up with `runtree run drop-db --set 'DATABASE_URL=...'`).
4. Inspect `runtree status --routes --json`. On any failure, inspect `runtree logs <service> --plain --grep error`, fix, and re-run `runtree verify --json` or `runtree start -e local --json`.

### Done Criteria
- [ ] `runtree doctor --services --json` is healthy (no config errors, env/link warnings, or missing/broken binaries).
- [ ] `runtree start -e local --json` exits `0` on a fresh per-worktree DB (migrations + seeds + `verify:` smoke checks all pass — not just HTTP 200 on `/api/health`).
- [ ] Restarting (`runtree restart` or re-running `runtree start`) succeeds cleanly (all `beforeStart` tasks are idempotent).
- [ ] `worktree:` hooks are configured for parallel worktrees (`copy` for gitignored `.env*`, `postCreate` for fast cache-backed installs without symlinking `node_modules`/`.venv`, and `preRemove`/`postRemove` for per-worktree DB cleanup if applicable).
- [ ] Everything lives cleanly inside `runtree.yaml` — no extra helper script files or app source/bundler edits unless strictly unavoidable and documented.
- [ ] `runtree.yaml`, `.agents/skills/runtree/SKILL.md`, and `AGENTS.md` are synced, free of hardcoded secrets or personal host paths, and ready to commit.
"#,
        pm = summary.package_manager,
        mono = summary.is_monorepo,
        compose = summary.has_docker_compose,
        services = summary.services.join(", ")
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

    let personal_cfg_status = match find_user_config_file() {
        Some(p) => format!("Found `{}`", p.display()),
        None => "None yet (optional — create `~/.runtree/config.yaml` for personal DB client / Proxyman prefs)".to_string(),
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

    format!(
        r#"You are onboarding this developer's machine to run **`{project}`** locally using its existing **`runtree`** configuration.

> **GOLDEN RULE — DO NOT EDIT COMMITTED CONFIG OR APP SOURCE:**
> `{cfg_display}` is already configured and shared by the whole team. **Do NOT rewrite `runtree.yaml`**, bundler configs (`vite.config.*`, `next.config.*`), or app source files unless the user explicitly reports a genuine repo bug. Put any personal machine preferences (Proxyman, preferred DB client like TablePlus/DBeaver/Postico, custom TLD/port) strictly in **`~/.runtree/config.yaml`** (machine-wide) or gitignored **`runtree.local.yaml`** (per-repo).

### Current Machine & Repo Snapshot
- Platform: `{platform}` · Worktree: `{wt_slug}` (`isMain={is_main}`)
- Committed config: `{cfg_display}` · Default env: `{default_env}`
- Services (`{default_env}`): app `[{app_summary}]` · shared infra `[{shared_summary}]`
- Bootstrap (`worktree.postCreate`): {post_create_line}
- Local `.env` status: {env_template_line}
- Global user config: {personal_cfg_status}
- Live service preflight:
{preflight_block}

### Phase 1 — Verify Prerequisites (`runtree doctor --services --json`)
1. Run `runtree doctor --services --json` (run unsandboxed if `sandboxRestricted: true`).
2. Check every prerequisite before booting services:
   - Missing or broken runtime binaries (`node`, `pnpm`, `uv`, `bun`, `python3`, etc.): tell the user what's missing and ask before installing system-wide tools (e.g. via Homebrew / Volta / `uv`).
   - `daemon_stopped` on Docker/Podman services: ask the user to start Docker Desktop / OrbStack / Colima (or note that native Postgres/Redis on the same port will be reused automatically!).
   - Port conflicts on the built-in proxy port (`{proxy_port}`) or Linux `*.localhost` DNS warnings: explain clearly and offer a personal override in `~/.runtree/config.yaml` if needed.

### Phase 2 — Initialize Missing Gitignored `.env` Files
1. If any `envFiles` are missing and sibling `.env.example` / `.env.sample` templates exist, copy them (or run `runtree wt setup --from-example --json`, which never overwrites existing `.env` files).
2. Inspect the copied `.env` file(s) for placeholder secrets (e.g. `APP_SECRET`, `JWT_SECRET`, `SESSION_SECRET`) and generate safe random local dev values where appropriate.
3. Only ask the user for values that require real external accounts/API keys (never commit `.env` files).

### Phase 3 — Bootstrap Checkout (`runtree wt setup --json`)
1. Run `runtree wt setup --json` (or `runtree wt setup --from-example --json` if Phase 2 hasn't copied `.env` yet) so `worktree.postCreate` installs dependencies and builds workspace packages cleanly on this checkout.
2. If any install/build step fails (e.g. Node version mismatch or Corepack shim issue), help resolve the local toolchain issue and re-run `runtree wt setup --json`.

### Phase 4 — Start, Verify & Hand Off
1. Run `runtree start -e {default_env} --json` and confirm `exit 0` (all services ready, migrations/seeds applied, and `verify:` smoke checks passing).
2. On failure, inspect `runtree logs <service> --plain --grep error` and fix the local environment issue (without altering committed `runtree.yaml`).
3. Run `runtree status --routes --json` and hand off to the user:
   - The clickable local URL(s) (e.g. `http://{project}.{tld}:{proxy_port}`) and configured links (`runtree open`).
   - Quick daily commands: `runtree` (interactive split-pane TUI), `runtree stop`, `runtree open`, and `runtree wt new <branch>` (for parallel worktrees).
   - Optional personal setup offer: ask if they want to configure `~/.runtree/config.yaml` for a preferred DB client (e.g. `open: {{ schemes: {{ postgresql: DBeaver }} }}`) or intercepting proxy (Proxyman).

### Done Criteria
- [ ] `runtree doctor --services --json` is healthy on this machine.
- [ ] Missing local `.env` files are initialized (and remain gitignored).
- [ ] `runtree start -e {default_env} --json` exits `0` and all `verify:` checks pass.
- [ ] `git status` is clean — committed `runtree.yaml` and repo files were not modified.
"#,
        project = config.project,
        cfg_display = config_path.display(),
        wt_slug = worktree.slug,
        is_main = worktree.is_main,
        proxy_port = config.routing.effective_port(),
        tld = config.routing.tld,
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
2. Search service logs cleanly with `runtree logs <service> -w {worktree_slug} -n 200 --plain --grep error` (or `--json`) and inspect resolved env vars with `runtree env <service> -w {worktree_slug} -e {env_name} --json`.
3. Run `runtree verify -w {worktree_slug} -e {env_name} --json` to see which post-start health/smoke checks are failing.
4. Check the most common root causes:
   - **Early crash (`exitCode: 7` / `SERVICE_EXITED`):** check missing `.env` or deps in a fresh worktree (`runtree wt setup --json`), broken shims (`doctor --services`), missing env vars, or unapplied dev-mode DB migrations (`runtree run <task>`).
   - **Readiness timeout or verify failure (`exitCode: 6`):** check `details.lastFailure` (failing JSON/body/command assertion) and `details.listeningPorts` (app ignoring `$PORT`/`--port`).
   - **`508 Loop Detected`:** frontend dev proxy forwarding to `$RUNTREE_URL_<SVC>` without `changeOrigin: true` (prefer `route.paths` or `{{{{ services.<api>.internalUrl }}}}`).
   - **Cross-worktree glitches:** hardcoded `localhost:<port>` in `APP_URL`/`CORS_ORIGIN`/`NEXTAUTH_URL` or shared Redis missing `/{{{{ worktree.slot % 16 }}}}` / key prefix.
5. After fixing the root cause, restart with `runtree restart <service> -w {worktree_slug} --json`, re-run `runtree verify -w {worktree_slug} --json`, and confirm `runtree status --json` reports all services `running`.
"#
    )
}
