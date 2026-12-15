use std::sync::LazyLock;

const HEADER_SECTION: &str = r#"# runtree — Built-in Reference

> **Quick Schema, Section & Preflight Tips:**
> - Read a single doc section without truncation: `runtree docs --section list` or `runtree docs --section <name>` (`routing`, `env`, `ready`, `verify`, `tasks`, `worktrees`, `templates`, `commands`, `recipes`, `exit-codes`).
> - Inspect JSON Schema definitions with minimal tokens: `runtree docs --schema list`, `runtree docs --schema <Def> --fields-only` (names, types, required flags and defaults; `--json` for structured output or `--compact` for minified JSON), `runtree docs --schema <Def> --props --compact` (with descriptions), or `runtree docs --schema <Def> --field <name> --compact` (single field; e.g. `ServiceConfig`, `ReadyCheckConfig`, `VerifyCheckConfig`, `TaskConfig`, `WorktreeHooksConfig` — aliases like `WorktreeConfig` and fuzzy suggestions are supported).
> - Preflight service binaries & preview compact config before starting: `runtree doctor --services --json` · `runtree start --dry-run --compact --json`.

`runtree` is a zero-dependency, single-binary local stack orchestrator for parallel git worktrees and multi-environment development (`local`, `staging`, `production`).

It runs a persistent background PTY daemon (`~/.runtree/daemon.sock`) with a **built-in HTTP/1.1 + HTTP/2 + WebSocket + local-HTTPS reverse proxy** and a **full-screen 60fps interactive split-pane TUI** — requiring **zero external runtime dependencies** (single self-contained native binary)."#;

const CONCEPTS_SECTION: &str = r#"## Built-In PTY Panes & Service Scopes (`concepts`)

- **Built-in PTY Split Panes:** Every service runs inside a real OS PTY (`runner`) paired with an interactive debug `$SHELL` PTY (`shell`) pre-loaded with the service's directory and resolved environment variables (configurable via `layout` & `splits`).
- **Shared vs Worktree Scope & External Detection:**
  - `scope: worktree` (default) starts an isolated instance per worktree.
  - `scope: shared` (databases, Redis) starts one ref-counted instance per environment and automatically reuses externally running instances without ever killing them (`start` explicitly notes when an external PID is reused and the configured command was not executed; pass `--no-reuse` to force starting your configured command).
  - **External `detect:` rules:** Only explicit `detect` opts into external reuse. If you relied on shared `ready.tcp` for discovery, add `detect: { port: 8080, matchCwd: false }` with the actual listener port. `detect.process` strictly filters the listener on that port, including forwarders. Declare `ready` separately to test the endpoint.
  - `matchCwd: true` requires evidence that the process runs inside the service directory, even for shared listeners. This defaults to true except when both `scope: shared` and `detect.port` are configured.
  - Reused services must pass declared readiness again unless `--no-wait` is set. Reuse skips `beforeStart` and `afterReady` tasks; external processes stay externally owned.
- **Crash Auto-Restart (`restart: never | on-failure | always`) & Foreground Mode (`runtree start --foreground`):**
  - Services with `restart: on-failure` or `always` automatically respawn inside the same PTY pane with exponential backoff (`500ms -> 8s`, up to `maxRestarts`, resetting after 30s healthy uptime). Deterministic startup crashes (exit code `126`/`127`, `MODULE_NOT_FOUND`, or crashing within 2s of initial boot) **fail fast immediately** without burning retries.
  - `runtree start -f` / `--foreground` streams ANSI-colored `[service]` prefixed logs to stdout and shuts down cleanly on `SIGINT`/`SIGTERM` (ideal for Docker `CMD`, CI, and ephemeral sandboxes)."#;

const ROUTING_SECTION: &str = r#"## Built-In Reverse Proxy & Direct HTTP/HTTPS Routing (`routing`)

- **Port previews:** `runtree start --dry-run` shows `<api-port>` for an unallocated route and `<api-metrics-port>` for the named `metrics` port on `api`. The same symbols appear in templates, task commands, links and framework flags. Fixed and reused live ports are numeric. Use `runtree url` after starting to obtain a usable URL.
- **Two First-Class Routing Modes (`proxy` vs `direct`):**
  - **`mode: proxy` (default):** Routes through `runtree`'s built-in collision-free HTTP/1.1 + HTTP/2 + WebSocket + local-HTTPS reverse proxy (`*.localhost:1356` / `:1443`):
    - Main worktree + default env: `http://[<subdomain>.]<project>.localhost:1356`
    - Non-main worktree: `http://<worktree-slug>.[<subdomain>.]<project>.localhost:1356`
    - Non-default env: `http://<env>.[<worktree-slug>.][<subdomain>.]<project>.localhost:1356`
  - **`mode: direct` (Direct App-Served HTTP/HTTPS):** For apps that already own their custom development domain (e.g. `local.example.io`), locally trusted HTTPS certificates, cookie domain rules, or Vite HMR host. Set globally (`routing: { mode: direct, https: true, host: local.example.io }`) or per service (`route: { mode: direct, protocol: https, host: local.example.io, path: /app }`) — works even when `routing.enabled: false`!
    - Allocates a free dynamic port per worktree (or enforces fixed `route.appPort`, failing fast with `PORT_IN_USE` if held by another worktree/process).
    - Preview and launch adapt recognized server invocations for dynamic and fixed ports. Explicit flags win. Set `route.injectFlags: false` to use only environment variables and your command's own arguments.
    - Injects `$PORT` (or `route.portVar`) and framework `--port` flags (`--strictPort` for Vite) **without** overriding `$HOST` / `--host 127.0.0.1` unless `route.bindHost` or `route.hostVar` is explicitly set — preserving `vite.config.*` `server.host` and TLS settings with zero source edits.
    - Exposes `{{ origin }}` (`https://local.example.io:4342`), `{{ wsOrigin }}` (`wss://local.example.io:4342`), `{{ url }}` (`origin` + optional singular `route.path`, e.g. `https://local.example.io:4342/app`), and auto-registers the live link in `runtree open` / `runtree url`.
- **Automatic Port Allocation & Flag Injection:** Allocates isolated local ports, injects `PORT`/`HOST` (or custom `portVar`/`hostVar`, or fixed `appPort`), auto-injects `--port`/`--host`/`--ip`/`-b` flags for Vite, Next, Astro, Nuxt, Remix, Angular, Expo, Wrangler, FastAPI, Flask, Django, Gunicorn, Uvicorn, Rails, Storybook, Webpack, Parcel, Docusaurus, Laravel Artisan, Hugo, and Eleventy (including `package.json` scripts, monorepo workspace filters like `pnpm --filter ./apps/client run dev` / `npm -w` / `yarn --cwd` / `bun --cwd`, and `cross-env`/`dotenv`/`bundle exec`/`uv run`/`poetry run` wrappers), injects `RUNTREE_ORIGIN_<SERVICE>`, `RUNTREE_WS_ORIGIN_<SERVICE>`, `RUNTREE_URL_<SERVICE>`, `RUNTREE_PORT_<SERVICE>`, and `RUNTREE_INTERNAL_URL_<SERVICE>` into every service, proxies HTTP + WebSockets + SSE, and detects proxy loops (`508 Loop Detected`).
- **Zero-Change Path Routing (`route.paths` — `proxy` mode only):** Mount backend/WebSocket paths directly on the main worktree hostname (e.g. `route: { paths: ["/api", "/socket.io", "/collab"], link: false }`) so longest-prefix matches route directly to your backend — bypassing hardcoded frontend dev proxies (`changeOrigin: false` or hardcoded `localhost:3000`) and eliminating CORS with zero source-file edits!
  - **How resolution works:** Both services share `isDefaultFallback: true` on the same hostname (`<project>.localhost:1356`). Incoming requests match the longest segment-aligned `pathPrefix` first (`/api/v2` > `/api` > catch-all `/`), so `/api-docs` still falls through to the frontend.
  - **Readiness probe tip:** For path-mounted backends, prefer `ready: { http: "{{ internalUrl }}/api/health" }` (hits `127.0.0.1:<port>` directly, completely unambiguous) or include a mounted prefix (`{{ url }}/api/health`), never bare `{{ url }}/`.
  - **Auto-links:** Path-mounted services auto-link to their first prefix (`http://<host>/api`), or set `route.link: false` to hide internal API mounts from `runtree open`.
- **Dev Reverse-Proxy Gotcha (`changeOrigin: true`):** If you do keep a frontend dev proxy forwarding to `$RUNTREE_URL_API`, it MUST set `changeOrigin: true` (or target `{{ services.<api>.internalUrl }}`), otherwise the preserved `Host` header triggers `508 Loop Detected`.
- **Built-In Reverse Proxy Cookie Sharing (`routing.shareCookies: true`, opt-in):** In `proxy` mode, worktrees get separate subdomains (`feat-a.myapp.localhost` vs `feat-b.myapp.localhost`), so host-only session cookies normally isolate per worktree. Set `routing.shareCookies: true` (in `runtree.yaml` or personal `~/.runtree/config.yaml`) to rewrite upstream `Set-Cookie` headers to `Domain=<project>.<tld>` (automatically skipping `__Host-` prefixed cookies and unrelated external domains) so dev login sessions carry across parallel worktrees of the same project without re-authenticating. (In `mode: direct`, cookies already carry across ports on the shared host automatically per RFC 6265; `doctor` and `prompt operate` surface this advisory.)
- **Cloud Sandboxes, Containers, Dual-Stack Loopback & Remote Linux:** Locally binds dual-stack loopback (`127.0.0.1` + best-effort `[::1]`) and tries `[::1]` upstream fallback so `*.localhost` works smoothly across macOS, Linux (`systemd-resolved`), and WSL2 without IPv6 refusal or Happy Eyeballs stalls. Automatically binds `0.0.0.0` inside cloud sandboxes/containers (`routing.bind` / `RUNTREE_BIND`), auto-detects preview URLs for GitHub Codespaces, E2B, Daytona, Gitpod/Ona, and Fly.io (`routing.publicUrl` / `RUNTREE_PUBLIC_URL`), rewrites upstream `Host` to `localhost:<port>` for external cloud `Host` headers (preventing Vite/Webpack/Next `allowedHosts` rejections), scans Linux sockets natively via `/proc/net/tcp` (no `lsof` needed), supports non-git directories, and uses native OS/WSL2/OSC 52 clipboard & graceful link fallbacks."#;

const ENV_SECTION: &str = r#"## Environment Variables, Precedence & Overrides (`env`)

- **Top-Level & Layered Env Precedence (lowest → highest):**
  1. Root `envFiles:` → Root `envCommand:` → `environments.<env>.envFiles:` → `environments.<env>.envCommand:` → `services.<id>.envFiles:` → `services.<id>.envCommand:` → `serviceOverrides.<id>.envFiles:` → `serviceOverrides.<id>.envCommand:`
  2. Root `env:`/`envJson:`/`envJsonPatch:` → `environments.<env>.env:` → `services.<id>.env:` → `serviceOverrides.<id>.env:`
  3. At launch, routed services receive their allocated or fixed `appPort` via `PORT` (or `portVar`). Proxy mode also sets `HOST` (or `hostVar`); direct mode preserves the host unless `bindHost` or `hostVar` is explicit.
- **Inspecting a service:** `runtree env <service>`, `shell <service>` and `exec -s <service>` resolve current configuration with live managed route overrides. `--configured` skips that final injection but still resolves live `RUNTREE_*` variables and templates. `exec --set` wins last. This does not read arbitrary process environments or changes an app makes after launch.
- **Dynamic Secret & Config Fetch (`envCommand:`, RAM-Only Cache):**
  - Available at root, `environments.<env>`, `services.<id>`, and `serviceOverrides.<id>` as a command string or `{ command, shell, format: auto|json|dotenv, ttl: 15m, timeout: 15s, required: true, hint }`.
  - Vendor-agnostic: works with Doppler (`doppler secrets download --no-file --format json`), 1Password (`op inject` / `op run`), AWS Secrets Manager, Vault, Infisical, or any custom CLI/script.
  - Fetched variables are cached **strictly in daemon RAM** per repository, execution directory, environment, scope, command, interpreter, format, TTL and caller environment. Relative file reads stay local to each worktree. Pass `--refresh-env` to `start`, `restart`, `env`, `exec` or `run` to refresh after files change; `runtree daemon stop` clears the cache.
  - **Key rule:** Explicit `env:` maps ALWAYS override `.env` files (`envFiles:`), and `services.<id>.env:` overrides `environments.<env>.env:` (`serviceOverrides.<id>.env:` wins last). Put shared defaults (like `envFiles: [.env]` and `APP_URL: "{{ services.client.url }}"`) at top-level `env:` / `envFiles:`. If you define per-env DB/Redis URLs under `environments.local.env` and `environments.staging.env`, use **`services.<frontend>.envExclude: [DATABASE_URL, REDIS_URL, POSTGRES_*]`** so frontend-only services do not inherit backend credentials; if you instead set `DATABASE_URL` on `services.server.env`, override it per-env under `environments.staging.serviceOverrides.server.env` (`doctor` & `--dry-run` warn if `environments.<env>.env` is shadowed by `services.<id>.env`).
- **Structured JSON Environment Variables (`envJson` & `envJsonPatch`):**
  - Available at root, `environments.<env>`, `services.<id>`, `serviceOverrides.<id>`, and `tasks.<id>` levels (evaluated right after `env:` at each layer).
  - **`envJson:`** recursively interpolates `{{ ... }}` / `${...}` templates inside YAML maps/arrays and serializes compact JSON (e.g. `envJson: { BACKEND_URLS: { eu: "{{ services.backend.origin }}", us: "https://us.example.com" } }`).
  - **`envJsonPatch:`** parses the existing JSON string from `envFiles` / inherited `env` and applies an RFC 7396 recursive merge patch (`null` removes keys; other keys are preserved), failing fast with `ENV_JSON_PATCH_ERROR` if the existing value is not valid JSON.
- **Fail-Fast Staging Safety (`required: true`, `${VAR:?message}` & `--allow-missing-env`):**
  - `start` and its dry run validate the selected worktree and environment, including service dependencies. Unhydrated siblings never block a launch. A full restart checks required inputs before stopping the old stack.
  - `status` and the TUI can inspect deployments without loading dynamic secrets. `missingRequiredEnvFiles` and `missingRequiredEnvVars` describe unavailable inputs during observation. Logs, attach and stop remain available if required files or variables disappear.
  - Resolution errors include the worktree, environment, service (where applicable), config scope and phase in `error.details`. For missing required files, `resolvedPath` is the primary location and `searchedPaths` lists all candidates in order.
  - `${VAR:-fallback}` and `${VAR:?message}` consult **loaded `envFiles` (`.env`, `.env.staging`, etc.) first**, then previously resolved `env:` vars, and finally the host shell environment.
  - Mark remote env files as required (`envFiles: [{ path: ".env.staging", required: true }]`) and/or require variables via `${STAGING_DATABASE_URL:?Set STAGING_DATABASE_URL in .env.staging}` so a missing `.env.staging` fails fast instead of silently inheriting local `.env` values!
  - To preview a remote environment's structure (pruned `dependsOn`, `beforeStart: []`, routes, links) without creating a temporary `.env.staging`, run `runtree start -e staging --dry-run --allow-missing-env --compact --json` (note: `--dry-run` never requires `--yes`, even when `confirm: true`).
- **Clearing & Overriding Per Environment (`serviceOverrides`):**
  - Lists (`beforeStart: []`, `afterReady: []`) **replace** the base list (`[]` clears local DB init/migrations/seeds in `staging`).
  - Maps (`env:`) **merge** onto base keys (override keys win).
  - Links (`links:`): **`links: {}` clears all inherited base links**, **`links: { db: null }` removes a single inherited link**, and `{ db: "..." }` adds/overrides a link.
  - Note: templates like `{{ worktree.dbSlug }}` / `{{ worktree.slug }}` inside a `scope: shared` service's `links:` resolve to the **invoking worktree** (so `runtree open db -w feat-a` opens `feat_a`'s DB on shared Postgres).
- **Personal Machine Preferences (`~/.runtree/config.yaml`) & Out-of-Tree Per-Repo Overrides (`~/.runtree/projects/<hash>/config.yaml`):**
  - Config merges in 4 layers (lowest → highest): committed `runtree.yaml` → optional `~/.runtree/config.yaml` (strictly scoped to personal preferences: `routing`, `proxy`, and `open`) → optional out-of-tree per-repo `~/.runtree/projects/<repo-hash>/config.yaml` (full overrides with zero `.gitignore` modifications!) → optional repo-local `runtree.local.yaml`.
  - Keep committed `runtree.yaml` 100% team-portable across macOS, Linux, and WSL2 (`doctor` and `--dry-run` emit `portabilityWarnings` if committed config contains `/Users/...`, `/home/...`, `/opt/homebrew/...`, `proxy:`, `open:`, or non-default `routing.tld` in proxy mode).
  - Use `open.schemes` / `open.apps` in `~/.runtree/config.yaml` to set your personal DB client across all repos (e.g. `open: { schemes: { postgresql: DBeaver, redis: none }, apps: { TablePlus: DBeaver } }`; `"none"` prints/copies the URI instead of launching). Missing macOS apps or Linux URI handlers fall back gracefully to printing/copying the clickable URI.
  - Paths in `proxy.caCert`, `routing.cert`, and `routing.key` automatically expand leading `~/`.
- **Invoking Shell Environment & State Directory:**
  - Runner panes execute directly (not through login shell rc files) and automatically receive the **invoking client's `PATH`** (even across a long-lived background daemon) unless overridden in `.env` or `env: { PATH: "/custom/bin:${PATH}" }`.
  - Forward additional host env vars with top-level/service `envPassthrough: [AWS_PROFILE, VOLTA_HOME]`, CLI `--env-passthrough VAR`, or `inheritEnv: true` on a service.
  - Override `~/.runtree` in sandboxes or CI with `--state-dir /tmp/runtree` or `RUNTREE_HOME=/tmp/runtree`."#;

const READY_SECTION: &str = r#"## Readiness Probes (`ready`)

- **Per-Service `ready:` (optional):** Supports `tcp` (`"127.0.0.1:5432"`), optional generic TCP protocol probes (`tcpSend` + `tcpExpect`), `http` (`"{{ internalUrl }}/health"`), and `command` (`"pg_isready -h 127.0.0.1 -p 5432"` / `"redis-cli ping"`). When multiple fields are set, all must pass.
- **Generic TCP Banner / Request-Response (`tcpSend` + `tcpExpect`):** Verify real service readiness without installing host DB CLIs or writing inline socket scripts:
  - Redis / Valkey: `tcp: "127.0.0.1:6379"`, `tcpSend: "PING\r\n"`, `tcpExpect: "+PONG"`
  - Memcached: `tcp: "127.0.0.1:11211"`, `tcpSend: "version\r\n"`, `tcpExpect: "VERSION "`
  - Banner-only (SMTP / NATS / SSH): `tcp: "127.0.0.1:1025"`, `tcpExpect: "220 "` (omit `tcpSend`)
- **Resolved Env, `ready.dir`, `ready.envFrom` & Inline `shell:`:** `ready.command` executes in `ready.dir` (defaulting to the service's `dir`) with the service's resolved environment (or `ready.envFrom: <service>`). Setting `dir: apps/server` + `envFrom: server` on a DB service's `ready:` lets inline `shell: node --input-type=module` / `python3` probes import project DB drivers cleanly without path hacks.
- **Deep HTTP Assertions (optional):** Pair `http:` with `status` (default `200`), `headers`, `bodyContains`, `bodyNotContains`, and/or `json` dot-path assertions — supporting both exact equality (`{ status: "ok", "info.database.status": "up" }`) and matcher objects (`{ "$exists": true }`, `{ "$nonEmpty": true }`, `{ "$ne": null }`, `{ "$contains": "sub" }`) — so readiness verifies real dependency health instead of just HTTP 200. Timeout errors (`exit 6`) report `details.lastFailure` and `details.listeningPorts`.
- **Continuous Post-Start Health Monitoring (`services.<id>.health:`):**
  - Set `health: true` to reuse the service's `ready:` probe continuously (default `interval: 30s`, `timeout: 5s`, `failures: 3`, `action: warn`), or configure `{ http/tcp/command, interval, timeout, failures, action: warn|restart }` (disable in an env override via `health: false`).
  - Runs inside the daemon for runtree-managed runner panes only (never touches externally reused services). Transitions `healthy` → `degraded` (amber `▲` in TUI & `status`) → `unhealthy` (red `✖`), surfacing `health`, `consecutiveFailures`, `lastHealthyAt`, `lastHealthError`, and `restartCount` in `status --compact --json`. With `action: restart`, recycles the process group cleanly (up to `maxRestarts`) even when `restart: never`."#;

const VERIFY_SECTION: &str = r#"## Post-Start Smoke Verification & Prerequisites (`verify`)

- **Optional `verify:` Map (top-level + per-environment override):** Define named end-to-end smoke checks (`http` with `method`/`headers`/`body`/`status`/`bodyContains`/`bodyNotContains`/`json` and/or `command` with optional `shell:` + `envFrom:`) that run automatically after all services in a deployment become ready during `runtree start` (skip with `--no-verify`) and on demand via `runtree verify --json`.
  - **`body:`** accepts a raw string (supports `{{ ... }}` templates unless `interpolate: false`) or a structured YAML/JSON object (automatically serialized with `Content-Type: application/json`) for `POST`/`PUT`/`PATCH` checks.
  - **`json:`** supports exact equality OR matcher objects (`{ "$exists": true }`, `{ "$nonEmpty": true }`, `{ "$ne": null }`, `{ "$contains": "sub" }`) for dynamic fields like random workspace IDs.
- **Failure Behavior:** If any check fails, `runtree start` exits `6` (`VERIFY_FAILED`) with structured per-check diagnostics while **leaving services running** so you can immediately run `runtree logs <service> --plain --grep error`, fix the issue, and re-run `runtree verify`.
- **Vite / SPA Tip:** Because Vite's `GET /` serves static `index.html` with HTTP 200 before transforming modules, add a second check for the entry module (e.g. `http: "{{ services.client.origin }}/src/main.tsx"`, `status: 200`) to catch broken imports or missing `node_modules` packages immediately.
- **Declarative Machine Prerequisites (`prerequisites:`):** Define named prerequisite checks verified by `runtree doctor --services --json`:
  - `file:` (checks worktree/repo-relative or `~/` file/dir exists), `host:` (+ optional `expectLoopback: true` for `/etc/hosts` custom dev domains), and/or `command:` (+ optional `shell:` & `timeout:`).
  - Optional `environments:` filter, `skipIfReused: <serviceId>` (skips check when an external service is already running), `required: true|false`, and actionable `hint:` (e.g. `aws sso login --profile production`). Command output is scrubbed and only surfaced on failure."#;

const TASKS_SECTION: &str = r#"## One-Shot Tasks, Inline `shell:` Scripts & Escaping (`tasks`)

- **Tasks (`tasks:` + `beforeStart` + `afterReady` + `runtree run <task>`):**
  - Attach DB init & migrations to `services.<id>.beforeStart` (runs after `dependsOn` are ready and right before launching the service — NEVER attach to a `scope: shared` DB service, which skips hooks when reused!).
  - Attach post-boot tasks that need the service itself running (like `seed` calling `/api/auth/setup` or webhook warmup) to **`services.<id>.afterReady`** (runs right after the service passes `ready:`, before dependent services start and before `verify:` runs; clear in staging via `serviceOverrides.<svc>.afterReady: []`).
  - **Interaction with `runtree restart`:** Running `runtree restart` (full deployment) stops and starts the stack, **re-running** `beforeStart`, `afterReady`, and `verify:` — making `runtree run drop-db && runtree restart` a clean one-line fresh-DB verification! Running `runtree restart <service>` (specific service(s)) performs a fast hot-restart of only those PTYs and **skips** `beforeStart`/`afterReady`/`verify:`.
  - Run any task manually with `runtree run <task> [--set 'KEY=VAL']`, or inspect its resolved command & redacted env without running via `runtree run <task> --dry-run --json`.
- **Single-File Principle (`shell:` + `command: |`):** Prefer keeping scripts right inside `runtree.yaml` instead of creating extra repo helper files! Set `shell:` (`node`, `node --input-type=module`, `python3`, `bash`, `ruby`, `bun`, `php`) with a YAML multiline block (`command: |`) and `interpolate: false` — `runtree` passes the script directly as argv (`node --input-type=module -e <script>`, `python3 -c <script>`, etc.) with **zero shell quoting** and full access to resolved env vars (`process.env.*` / `os.environ`). Call `runtree run <task>` from `worktree.preRemove` to reuse inline tasks without duplicating code!
- **Escaping Rules (IMPORTANT — do NOT combine `$${` with `interpolate: false`!):**
  - When `interpolate: true` (default): escape literal `${VAR}` (e.g. JS template literals or bash parameter expansions) as **`$${VAR}`** so `runtree` does not treat it as `${VAR:-fallback}`.
  - When **`interpolate: false`** (on `tasks.<id>`, `ready:`, or `verify.<id>`): `{{ ... }}` and `${...}` expansion is completely disabled — write `${VAR}` directly and **never** write `$${VAR}` (which would leave a literal `$$` in your script; `doctor` & `--dry-run` warn on this).
  - External script files (`tasks.<id>.file`) remain supported when truly needed.
- **Scratch Testing (`--set 'KEY=VAL'`) & Ad-Hoc Commands (`runtree exec`):**
  - Pass repeatable `--set 'KEY=VAL'` (always single-quote in `zsh` when URLs contain `?`!) to `runtree run <task>` (e.g. `runtree run ensure-db --set 'DATABASE_URL=postgresql://.../scratch_db?schema=public' --json`) to test idempotent DB tasks against a throwaway target.
  - Run any one-off command inside a service's or worktree's exact resolved directory, live ports, `envCommand`, and env without defining a task via **`runtree exec [-s <service>] [--cwd <dir>] [--shell <interp>] [--set KEY=VAL] [--timeout <dur>] -- <cmd...>`** (alias `x`). Streams stdio directly and preserves exact child exit codes by default; pass explicit `--json` for structured, secret-redacted `stdout`/`stderr` capture."#;

const WORKTREES_SECTION: &str = r#"## Per-Worktree Hydration, Isolation & External Cleanup (`worktrees`)

- **Repository workspace:** Run `runtree` from any checkout, even an unconfigured main checkout. The TUI prefers the current configured checkout, then an active deployment, then another configured checkout. Use `-w` to focus a specific worktree, `e` to cycle its deployments. Configs, environments, tasks and links refresh per checkout. `runtree status --active --compact --json` lists running deployments; full `status --json` reports `configPath`, `project`, `availableEnvs` or `configError` per worktree. `stop --all` uses each checkout's own config.
- **Target selection:** `-w <branch|slug|path>` selects the checkout before loading configuration. For example, `runtree start -w feature` and `runtree exec -w feature -s api -- pwd` work from an unconfigured main checkout. `--config` takes priority, followed by the target's config and then the main checkout's. The same target-first lookup applies to `runtree.local.*`. Untargeted launches never borrow a sibling's config.
- **Day-0 Fresh-Clone Bootstrap (`main`) & Universal Worktree Hydration (`runtree wt setup` + Lazy Auto-Hydration on `runtree start`):**
  - **Preview validation:** `runtree start --dry-run --json` previews pending `copy`/`symlink` env files from their confined main-checkout sources (`validation.status: deferred`). It never runs setup hooks. Required files with no known source remain errors; pending hooks or optional CoW clones make their outputs `unverified`, not guaranteed. Inspect `error.details.validation` or preview with `--allow-missing-env`, then run `runtree wt setup --json` and retry.
  - **Explain setup:** `runtree wt setup --dry-run --json` shows each `postCreatePlan` command, run/skip decision, reason, watched inputs and changes. `untracked-existing-directory` means the target already has a configured clone directory but lacks a matching successful setup stamp; the install still runs. `seeded-by-clone` depends on a successful CoW clone.
  - **Fresh clone (`main`):** Teammates cloning an already-configured repo can run `runtree init` (detects existing `runtree.yaml` and offers the AI onboarding prompt or one-step CLI bootstrap), `runtree prompt onboard --copy`, or `runtree wt setup --from-example` (initializes missing `.env` files from sibling `.env.example`/`.env.sample`/`.env.template` without overwriting existing files, and runs `worktree.postCreate`).
  - **Linked worktrees:** Coding agents (Antigravity, Claude Code, Cursor, Codex, Conductor) and `git worktree add` create clean checkouts without gitignored `.env` files or installed dependencies. On the first `runtree start` in any unhydrated linked worktree, `runtree` automatically hydrates it **before loading `.env` files** (opt out via `worktree.autoHydrate: false` or `--no-setup`). Run `runtree wt setup [--force] [--from-example] [--only copy|clone|symlink|postCreate] [--dry-run]` to hydrate standalone.
  - Completion is stamped out-of-tree under `~/.runtree/worktrees/<hash>.json` (zero repo clutter, serialized by an OS `flock`), storing both the `worktree:` config hash and per-hook FNV-1a hashes of watched lockfile/config `inputs`. Subsequent runs hit the stamp in `<2ms` and selectively re-run **only** the `postCreate` hook(s) whose inputs changed after `git pull` / `git merge` — on **`main` as well as linked worktrees** (`copy`/`clone`/`symlink` never run on `main`).
- **Copy vs. CoW `clone` vs. `postCreate` vs. Symlink:**
  - `worktree.copy`: list small gitignored config/secret files (`[".env", "backend/.env"]`). Uses OS Copy-on-Write when available (falling back to regular copy). Existing files in the worktree are skipped unless `--force` is passed. If `worktree.copy` is omitted and `.worktreeinclude` exists at the repo root, gitignored files matching `.worktreeinclude` are copied automatically.
  - `worktree.clone`: seed large, relocatable dependency or cache directories from the main checkout via native Copy-on-Write (CoW; macOS APFS or Linux reflink-capable filesystems). Missing sources and unsupported or cross-volume clones are skipped, never byte-copied. Keep an install fallback in `postCreate`. Recreate Python `.venv` locally (`uv sync --frozen`) because shebangs embed absolute paths.
    - Example: pair `clone: [backend/node_modules]` with `postCreate: [{ command: "cd backend && npm ci", inputs: [backend/package-lock.json, backend/package.json] }]`. A successful clone can skip the initial install when a watched input is beside the cloned directory and all watched hashes match the main checkout. Put unrelated work like code generation in its own hook with `skipOnClone: false` to run it even after a clone. Normal input tracking still applies on subsequent starts.
    - `runtree wt setup --dry-run --json` previews candidates. Inspect `cloned`, `cloneSkippedUnsupported`, `missingSources` and `postCreateSkippedByClone` on the actual `runtree wt setup --json` run.
  - `worktree.postCreate`: accepts plain command strings or structured objects `{ command: "...", inputs: [...], injectFlags: true, skipOnClone: true }`. Run fast, cache-backed package installs (`pnpm install --frozen-lockfile`, `uv sync --frozen`, `bun install --frozen-lockfile`) and codegen — modern package managers reuse global hardlink/CoW stores while keeping each worktree isolated.
    - **Auto-inferred lockfile & config drift:** When `inputs` is omitted, `runtree` automatically watches recognized ecosystem files (`pnpm-lock.yaml`, `.npmrc`, `pnpm-workspace.yaml`, `package-lock.json`, `yarn.lock`, `.yarnrc.yml`, `bun.lock`, `bun.lockb`, `uv.lock`, `pyproject.toml`, `poetry.lock`, `requirements.txt`, `Cargo.lock`, `Gemfile.lock`, `go.sum`, `composer.lock`, including monorepo `--dir`/`--directory`/`--prefix`/`cd` subpaths). Pass explicit `inputs: ["prisma/schema.prisma"]` for custom codegen hooks.
    - **Non-interactive safety (without global `CI=true`):** Injects `COREPACK_ENABLE_AUTO_PIN=0`, `COREPACK_ENABLE_DOWNLOAD_PROMPT=0`, `npm_config_yes=true`, and `PIP_NO_INPUT=1` when unset, automatically adds `--config.confirmModulesPurge=false` to `pnpm ... install` / `pnpm ... i` hooks (preventing silent exit-0 non-TTY purge aborts when `.npmrc` hoist settings change; opt out with `injectFlags: false`), and fails fast with `POST_CREATE_INTERACTIVE_ABORT` (`exit 7`) if any hook aborts on an interactive `(Y/n)` prompt. Per-command timeout defaults to `worktree.setupTimeout: "5m"`.
  - `worktree.symlink`: advanced escape hatch for large read-only assets/models only — **never symlink `node_modules` or `.venv`**.
- **Worktree Disk Visibility, Stale Cleanup & Layer-1/2 Interop (`wt list --disk`, `wt gc --stale`):**
  - Inspect apparent vs. actual CoW-allocated disk usage and last hydration time per worktree with `runtree wt list --disk [--json]` (default `wt list` stays instant with zero directory walks).
  - When a coding agent UI deletes a worktree directory outside `runtree wt rm`, the background daemon reconciler automatically stops its orphaned PTY panes, removes its proxy routes, and releases shared-service ref-counts.
  - Run `runtree wt gc [--dry-run] [--prune-git] [--stale 7d] [--force]` to clean up stale slots/stamps, run `postRemove` hooks for externally deleted worktrees, and (with `--stale <AGE>`, e.g. `24h`, `7d`, `2w`) safely prune inactive, git-clean, fully-pushed linked worktrees (running `preRemove` hooks; protecting active, dirty, unpushed, current, and mounted-volume worktrees unless `--force`).
  - **Interop with Worktree Creators (`claude -w`, Antigravity, Cursor, Codex, `worktrunk`, `clove`):** `runtree` acts as the Layer-3 runtime orchestrator on top of any worktree creator, classifies `worktrunk` (`[wt]`) and `clove` (`[cv]`) worktrees automatically, and guards mounted volumes (e.g. `clove` APFS disk images) in `wt rm` / `wt gc` with `MOUNTED_WORKTREE_VOLUME` (`exit 5`) so you never accidentally corrupt an externally mounted volume.
- **SQL DBs & Shared Redis Isolation:**
  - SQL DBs: isolate per worktree via `{{ project }}_{{ worktree.dbSlug }}` (underscore-only SQL/Docker-safe slug like `feat_auth`) on shared Postgres, or spin up isolated containers via named TCP ports (`ports: [db]` → `{{ services.postgres.ports.db }}`, `RUNTREE_PORT_POSTGRES_DB`).
  - Shared Redis (`{{ worktree.slot % 16 }}`): isolate Redis DB index safely across any number of worktrees using `redis://127.0.0.1:6379/{{ worktree.slot % 16 }}` (wraps cleanly within `0..15`) or `REDIS_PREFIX={{ worktree.dbSlug }}:`. Note: **Redis pub/sub channels (e.g. Socket.IO Redis adapter) are global across DB indexes**, so configure a key/channel prefix (`{{ worktree.dbSlug }}:`) when strict pub/sub isolation is needed."#;

const TEMPLATES_SECTION: &str = r#"## Template Variables (`templates`)

| Variable | Example | Available In |
|---|---|---|
| `{{ project }}` | `myapp` | `env`, `command`, `ready`, `verify`, `links`, `tasks`, `worktree` hooks |
| `{{ worktree.slug }}` | `feat-auth` | `env`, `command`, `ready`, `verify`, `links`, `tasks`, `worktree` hooks |
| `{{ worktree.dbSlug }}` | `feat_auth` (SQL/Docker-safe) | `env`, `command`, `ready`, `verify`, `links`, `tasks`, `worktree` hooks |
| `{{ worktree.slot }}` | `0` (main), `1`, `2`... | `env`, `command`, `ready`, `verify`, `links`, `tasks`, `worktree` hooks |
| `{{ worktree.slot % 16 }}` | `0..15` (modulo any `N >= 1`) | `env`, `command`, `ready`, `verify`, `links`, `tasks`, `worktree` hooks |
| `{{ worktree.branch }}` | `feat/auth` | `env`, `command`, `ready`, `verify`, `links`, `tasks`, `worktree` hooks |
| `{{ worktree.path }}` | `/repo-worktrees/feat-auth` | `env`, `command`, `ready`, `verify`, `links`, `tasks`, `worktree` hooks |
| `{{ worktree.mainPath }}` | `/repo` (main checkout root) | `worktree` hooks (`postCreate`, `preRemove`, `postRemove`) |
| `{{ env.name }}` | `local` / `staging` | `env`, `command`, `ready`, `verify`, `links`, `tasks` |
| `{{ env.color }}` | `2E8B57` / `D97706` | `env`, `command`, `ready`, `verify`, `links`, `tasks` |
| `{{ env.<VAR> }}` | `postgresql://...` | `env`, `command`, `ready`, `verify`, `links`, `tasks` |
| `{{ origin }}` | `https://local.example.io:4342` (scheme + host + port, no path) | routed service `env`, `envJson`, `command`, `ready`, `links` |
| `{{ wsOrigin }}` | `wss://local.example.io:4342` | routed service `env`, `envJson`, `command`, `ready`, `links` |
| `{{ url }}` | `https://local.example.io:4342/app` (`origin` + optional `route.path`) | routed service `env`, `envJson`, `command`, `ready`, `links` |
| `{{ localUrl }}` | `http://api.myapp.localhost:1356` (always local URL) | routed service `env`, `command`, `ready`, `links` |
| `{{ publicUrl }}` | `https://1356-id.e2b.app` (cloud preview URL, or local URL) | routed service `env`, `command`, `ready`, `links` |
| `{{ hostname }}` | `api.myapp.localhost` or `local.example.io` | routed service `env`, `command`, `ready`, `links` |
| `{{ port }}` | `4100` (allocated or `appPort`/`detect.port`) | service `env`, `command`, `ready`, `links` |
| `{{ internalUrl }}` | `http://127.0.0.1:4100` (or `https://127.0.0.1:4100` in direct HTTPS mode) | service `env`, `command`, `ready`, `links` |
| `{{ ports.<name> }}` | `4105` (allocated named TCP port) | service `env`, `command`, `ready`, `links` |
| `{{ services.<id>.origin }}` | `https://local.example.io:4342` | `env`, `envJson`, `command`, `ready`, `verify`, `links`, `tasks` |
| `{{ services.<id>.wsOrigin }}` | `wss://local.example.io:4342` | `env`, `envJson`, `command`, `ready`, `verify`, `links`, `tasks` |
| `{{ services.<id>.url }}` | `https://local.example.io:4342/app` (or proxy/cloud URL) | `env`, `envJson`, `command`, `ready`, `verify`, `links`, `tasks` |
| `{{ services.<id>.localUrl }}` | `http://api.myapp.localhost:1356` | `env`, `command`, `ready`, `verify`, `links`, `tasks` |
| `{{ services.<id>.publicUrl }}` | `https://1356-id.e2b.app` | `env`, `command`, `ready`, `verify`, `links`, `tasks` |
| `{{ services.<id>.hostname }}` | `api.myapp.localhost` | `env`, `command`, `ready`, `verify`, `links`, `tasks` |
| `{{ services.<id>.port }}` | `4100` | `env`, `command`, `ready`, `verify`, `links`, `tasks` |
| `{{ services.<id>.ports.<name> }}` | `4105` (cross-service TCP port) | `env`, `command`, `ready`, `verify`, `links`, `tasks` |
| `{{ services.<id>.internalUrl }}` | `http://127.0.0.1:4100` (HTTP-routed services only; direct loopback avoids proxy loops) | `env`, `command`, `ready`, `verify`, `links`, `tasks` |
| `${VAR:-fallback}` | checks loaded `envFiles` first, then `env:`, then OS env (escape literal `${VAR}` as `$${VAR}`) | `env`, `command`, `ready`, `verify`, `links`, `tasks` |
| `${VAR:?message}` | fail-fast required var (errors with `REQUIRED_ENV_MISSING` if unset/empty across `envFiles` & OS env) | `env`, `command`, `ready`, `verify`, `links`, `tasks` |"#;

const COMMANDS_SECTION: &str = r#"## Essential Commands (`commands`)

Global flags accepted by every command: `-w, --worktree <wt>`, `-e, --env <env>`, `--state-dir <dir>`, `--json`, `-q, --quiet`, `--config <path>`.

`start --compact --json` and `restart --compact --json` summarize successful runs: `services` by ID (action, origin, live ports, URLs and PID), `tasks` by ID (exit code and duration), `setup` when applicable, and `verify.status` (`passed`, `skipped`, or `not-configured`). Omit `--compact` for successful task logs. Failures always retain the full error details.

| Command | Purpose |
|---|---|
| `runtree` | Launch full-screen 60fps interactive split-pane TUI (or `init` if unconfigured) |
| `runtree prompt setup --copy` | Copy repo-aware setup instructions for a coding agent. Run `runtree prompt onboard` for an existing configuration. |
| `runtree init --dry-run --json` | Inspect `discovery` for manifests, script names, package managers, Compose files, env paths and clone candidates. Starter commands require a declared script and unambiguous manager. `editableTemplate: true` means replace `services.app.command` before starting. Confirm dependencies, routes and probes yourself. |
| `runtree init [--format yaml\|jsonc\|json] [--agents] [--gitignore]` | Context-aware wizard: creates ONLY `runtree.yaml` by default (opt-in `--agents` for `SKILL.md`/`AGENTS.md`, `--gitignore` for `runtree.local.*`) |
| `runtree start [services...] [--compact]` *(alias: `up`)* | Start stack or specific service(s) + deps (auto-hydrates unhydrated linked worktrees before loading `.env`; `-f/--foreground`, `--env-passthrough VAR`, `--refresh-env`, `--dry-run [--allow-missing-env]`, `--no-setup`, `--no-reuse`, `--yes`, `--no-wait`, `--no-tasks`, `--no-verify`, `--proxy`; `--dry-run` never requires `--yes`) |
| `runtree verify` | Run configured post-start `verify:` smoke checks against the active deployment |
| `runtree stop [services...]` *(alias: `down`)* | Stop stack, specific service(s), or `--all` (also cleans up crashed/exited panes) |
| `runtree restart [services...] [--compact]` *(alias: `rs`)* | Restart entire deployment (re-runs `beforeStart`/`afterReady`/`verify:`; `--refresh-env`) or hot-restart specific service(s) |
| `runtree status [--routes] [--compact] [--active]` *(aliases: `ps`, `ls`)* | Live 4-signal status, live ports, health state (`degraded`/`unhealthy`), URLs & routes (`--compact` omits pane metadata for agents; `--active` shows active stacks only) |
| `runtree url [target]` | Print a live resolved service/link URL (plain text for scripts like `curl "$(runtree url api)/health"`, or `--json` for structured output; lists all live URLs when target omitted) |
| `runtree logs [service] [-n\|--tail 80] [-f]` | Read or follow logs (`--plain` raw ANSI-stripped text even when piped, `--grep <pattern>`, `--pane <name>`) |
| `runtree run [task] [--set 'KEY=VAL'] [--dry-run] [--refresh-env]` | Execute a one-shot task under `tasks:` (or inspect resolved command & redacted env via `--dry-run --json`; quote URLs containing `?` in zsh) |
| `runtree exec [-s svc [--configured]] [--cwd dir] [--shell interp] [--set 'K=V'] -- <cmd...>` *(alias: `x`)* | Run any ad-hoc command inside a service's or worktree's resolved CWD, live ports & env (passthrough stdio + exact child exit code by default; `--json` for captured redacted output) |
| `runtree attach [service] [--raw]` | Focus service in TUI or raw direct PTY attach (`Ctrl+\` detaches) |
| `runtree shell [service] [--configured]` *(alias: `sh`)* | Open interactive `$SHELL` in service CWD with resolved env pre-loaded |
| `runtree open [link]` | Open browser URL or native app link with live resolved ports (fails with `SERVICE_NOT_RUNNING` if dynamic port not allocated yet; `--list`) |
| `runtree env [service] [--configured] [--reveal] [--refresh-env]` | Print resolved env vars with live route overrides by default (secrets redacted; `--refresh-env` bypasses daemon `envCommand` RAM cache) |
| `runtree wt list [--disk] \| setup \| new \| rm \| gc [--stale AGE]` *(alias: `worktree`)* | List worktrees (with optional CoW disk usage `--disk`), hydrate (`setup [--from-example] [--only clone]`), create (`new`), remove (`rm` + `preRemove`), or garbage-collect orphaned & stale clean worktrees (`gc --stale 7d`) |
| `runtree daemon status \| stop \| routes \| tls` | Inspect/stop background daemon, inspect all proxy routes, or manage local HTTPS CA (`daemon tls trust`) |
| `runtree doctor [-e <env>] [--services] [--json]` | Verify git, daemon, proxy port, wildcard DNS, portability warnings, `.env.example` templates, `SKILL.md` sync, and (`--services`) service binaries, Docker daemon & declarative `prerequisites:` checks |
| `runtree prompt [setup\|onboard\|operate\|debug] [-c]` | Output or copy ready-to-paste AI agent instructions (`setup` strict zero-source-change config authoring, `onboard` new machine, `operate` zero-file operating guide, `debug` live stack) |
| `runtree docs [--section NAME\|list] [--schema [DEF\|list]] [--props] [--field NAME] [--compact]` | Offline reference (full or single section) & JSON Schema (full, single `$defs`, shallow `--props`, single `--field`, or minified) |
| `runtree completion <bash\|zsh\|fish>` | Generate shell completion scripts |"#;

const RECIPES_SECTION: &str = r#"## Common Recipes (`recipes`)

### 1. Single-File Full-Stack Setup (`route.paths` + Top-Level `env:` + Inline `shell:` DB Tasks)

> **Frameworks that don't auto-migrate in dev & `docker run` vs `docker compose`:** Many backends (NestJS/TypeORM, Prisma, Rails, Django, Alembic) disable automatic migrations when `NODE_ENV=development`. Attach idempotent `beforeStart: [ensure-db, migrate]` and optional `afterReady: [seed]` to your **backend** (NOT `postgres`, because shared/external DBs skip hooks when reused!), clear them in `staging` via `serviceOverrides.<svc>.beforeStart: []` / `afterReady: []`, and add a `verify:` smoke check. If the repo's `docker-compose.yml` is production-only (no dev DB service), run foreground `docker run --rm --name {{ project }}-postgres -p 5432:5432 -v {{ project }}_pgdata:/var/lib/postgresql/data ...` — named volumes persist data and `runtree stop` cleans up `--rm` containers automatically on `SIGINT`/`SIGTERM`.

```yaml
version: 1
project: myapp
envFiles: [.env]
env:
  APP_URL: "{{ services.client.url }}"
services:
  postgres:
    command: docker run --rm --name {{ project }}-postgres -p 5432:5432 -e POSTGRES_PASSWORD=postgres -v {{ project }}_pgdata:/var/lib/postgresql/data postgres:17
    scope: shared
    ready:
      tcp: "127.0.0.1:5432"
      dir: apps/server
      envFrom: server
      command: "pg_isready -h 127.0.0.1 -p 5432"
      timeout: 30s
    detect: { port: 5432, matchCwd: false }
  redis:
    command: docker run --rm --name {{ project }}-redis -p 6379:6379 -v {{ project }}_redis:/data redis:8
    scope: shared
    ready: { tcp: "127.0.0.1:6379", tcpSend: "PING\r\n", tcpExpect: "+PONG", timeout: 20s }
    detect: { port: 6379, matchCwd: false }
  server:
    dir: apps/server
    command: pnpm dev
    dependsOn: [postgres, redis]
    beforeStart: [ensure-db, migrate]
    afterReady: [seed]
    route: { paths: ["/api", "/socket.io", "/collab"], link: false }
    ready:
      http: "{{ internalUrl }}/api/health"
      json: { status: "ok", "info.database.status": "up" }
      timeout: 30s
  client:
    dir: apps/client
    command: pnpm dev
    dependsOn: [server]
    route: true
    ready: { http: "{{ url }}/", timeout: 30s }
tasks:
  ensure-db:
    dir: apps/server
    envFrom: server
    shell: node --input-type=module
    interpolate: false
    command: |
      import { createRequire } from 'node:module';
      const postgres = createRequire(import.meta.url)('postgres');
      const u = new URL(process.env.DATABASE_URL);
      const db = u.pathname.slice(1); u.pathname = '/postgres'; u.search = '';
      const sql = postgres(u.toString(), { max: 1 });
      const rows = await sql`SELECT 1 FROM pg_database WHERE datname = ${db}`;
      if (!rows.length) await sql.unsafe(`CREATE DATABASE "${db}"`);
      await sql.end();
  drop-db:
    dir: apps/server
    envFrom: server
    shell: node --input-type=module
    interpolate: false
    command: |
      import { createRequire } from 'node:module';
      const postgres = createRequire(import.meta.url)('postgres');
      const u = new URL(process.env.DATABASE_URL);
      const db = u.pathname.slice(1); u.pathname = '/postgres'; u.search = '';
      const sql = postgres(u.toString(), { max: 1 });
      await sql.unsafe(`DROP DATABASE IF EXISTS "${db}" WITH (FORCE)`);
      await sql.end();
  migrate:
    dir: apps/server
    envFrom: server
    command: pnpm prisma migrate deploy
  seed:
    dir: apps/server
    envFrom: server
    command: pnpm db:seed
worktree:
  copy: [".env"]
  postCreate: ["pnpm install --frozen-lockfile"]
  preRemove: ["runtree run drop-db"]
  postRemove: ["runtree run drop-db --set 'DATABASE_URL=postgresql://postgres:postgres@127.0.0.1:5432/{{ project }}_{{ worktree.dbSlug }}'"]
verify:
  app-home:
    http: "{{ services.client.url }}/"
    status: 200
    bodyNotContains: "Something went wrong"
environments:
  local:
    default: true
    env:
      DATABASE_URL: "postgresql://postgres:postgres@127.0.0.1:5432/{{ project }}_{{ worktree.dbSlug }}"
      REDIS_URL: "redis://127.0.0.1:6379/{{ worktree.slot % 16 }}"
    services: [postgres, redis, server, client]
  staging:
    confirm: true
    envFiles: [{ path: ".env.staging", required: true }]
    env:
      DATABASE_URL: "${STAGING_DATABASE_URL:?Set STAGING_DATABASE_URL in .env.staging}"
    serviceOverrides:
      server: { beforeStart: [], afterReady: [] }
    services: [server, client]
```"#;

const EXIT_CODES_SECTION: &str = r#"## Semantic Exit Codes (`exit-codes`)

- `0` Ok (including successful `--dry-run`) · `1` General error · `2` Invalid args/config/missing required env · `3` Not found
- `4` Confirmation required (pass `--yes` for `confirm: true` envs/tasks)
- `5` Conflict · `6` Readiness timeout / `verify` failure · `7` Service exited early (with scrubbed `recentLogs`) / task failed"#;

const DOC_SECTIONS: &[(&str, &str)] = &[
    ("concepts", CONCEPTS_SECTION),
    ("routing", ROUTING_SECTION),
    ("env", ENV_SECTION),
    ("ready", READY_SECTION),
    ("verify", VERIFY_SECTION),
    ("tasks", TASKS_SECTION),
    ("worktrees", WORKTREES_SECTION),
    ("templates", TEMPLATES_SECTION),
    ("commands", COMMANDS_SECTION),
    ("recipes", RECIPES_SECTION),
    ("exit-codes", EXIT_CODES_SECTION),
];

static FULL_DOCS: LazyLock<String> = LazyLock::new(|| {
    let mut parts = Vec::with_capacity(DOC_SECTIONS.len() + 1);
    parts.push(HEADER_SECTION);
    for (_, body) in DOC_SECTIONS {
        parts.push(*body);
    }
    let mut out = parts.join("\n\n");
    out.push('\n');
    out
});

/// Returns the ordered list of section names supported by `runtree docs --section <NAME>`.
pub fn list_doc_sections() -> Vec<&'static str> {
    DOC_SECTIONS.iter().map(|(name, _)| *name).collect()
}

/// Renders a single documentation section by case-insensitive name (for token-efficient agent lookup).
pub fn render_doc_section(section: &str) -> Option<&'static str> {
    let key = section.trim().to_ascii_lowercase();
    DOC_SECTIONS
        .iter()
        .find(|(name, _)| *name == key)
        .map(|(_, body)| *body)
}

/// Compact, self-contained technical reference printed by `runtree docs` so any
/// human or AI coding agent can learn `runtree` completely offline in one call.
pub fn render_built_in_docs() -> &'static str {
    FULL_DOCS.as_str()
}
