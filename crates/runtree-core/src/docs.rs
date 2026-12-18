use std::sync::LazyLock;

const HEADER_SECTION: &str = r#"# runtree — Built-in Reference

> **Quick Schema, Section & Preflight Tips:**
> - Read a single doc section without truncation: `runtree docs --section list` or `runtree docs --section <name>` (`composition`, `routing`, `env`, `ready`, `verify`, `tasks`, `worktrees`, `templates`, `commands`, `recipes`, `exit-codes`).
> - Inspect JSON Schema definitions with minimal tokens: `runtree docs --schema list`, `runtree docs --schema <Def> --fields-only` (names, types, required flags and defaults; `--json` for structured output or `--compact` for minified JSON), `runtree docs --schema <Def> --props --compact` (with descriptions), or `runtree docs --schema <Def> --field <name> --compact` (single field; e.g. `ServiceConfig`, `ReadyCheckConfig`, `VerifyCheckConfig`, `TaskConfig`, `WorktreeHooksConfig` — aliases like `WorktreeConfig` and fuzzy suggestions are supported).
> - Start with `runtree docs --section composition`. Inspect explicit pairs with `runtree explain web=local api=staging --json`.

`runtree` is a zero-dependency, single-binary local stack orchestrator for parallel git worktrees and multi-environment development (`local`, `staging`, `production`).

Runtree provides deterministic infrastructure. Coding agents discover application commands and dependencies. Users choose workflows. For initial setup, write only `runtree.yaml` and verify explicit selections. Omit `presets` and `defaultPreset` unless the user requests them.

It runs a persistent background PTY daemon (`~/.runtree/daemon.sock`) with a **built-in HTTP/1.1 + HTTP/2 + WebSocket + local-HTTPS reverse proxy** and a **full-screen 60fps interactive split-pane TUI** — requiring **zero external runtime dependencies** (single self-contained native binary)."#;

const COMPOSITION_SECTION: &str = r#"## Services, environments and presets (`composition`)

Start with independently selectable services. The example uses arbitrary executables; replace them with actual repository commands. Specify any required flags yourself. Runtree does not inspect manifests or adapt commands.

A **service** is a capability. Each **environment** completely defines how to provide it. A **preset** names a complete set of service=environment choices.

Use a service for long-running infrastructure (including tunnels), a task for work, and `prerequisites` for machine access such as authentication. Default `scope: run` isolates combinations. Share a compatible provider within one checkout via `scope: worktree` or across linked checkouts via `scope: repository` (main checkout directory). Keep independent choices in separate providers, including `exports`-only providers.

For fresh checkouts, `worktree.copy` and `worktree.clone` seed missing paths. Reference named `tasks` in each relevant environment's `prepare: [install, sync]`. A task `check` observes current state before work and once afterward; it also respects manual changes. `watch` paths and `interval` can keep synchronization active. See `runtree docs --section tasks`. Use `runtree wt setup web=local api=staging` to prepare without launching. Ask which workflows the user wants before writing presets.

```yaml
version: 1
project: sample
services:
  web:
    environments:
      local:
        command: ./serve-web --port {{ port }}
        route: true
        env: { API_URL: "{{ services.api.origin }}" }
  api:
    environments:
      local:
        command: ./serve-api --port {{ port }}
        route: { subdomain: api }
        ready: { http: "{{ internalUrl }}/health" }
      staging:
        url: https://api.staging.example.test/v1
        exports:
          urls: { eu: "{{ origin }}", us: https://api-us.staging.example.test }
        compatibleWith: { db: staging }
  db:
    environments:
      local:
        exports: { host: "127.0.0.1" }
      staging:
        exports: { host: "127.0.0.1" }
        compatibleWith: { api: [local, staging] }
```

For repeated YAML fields, anchor an existing environment (`local: &app`) and merge it into another (`test: { <<: *app, env: { MODE: test } }`). Explicit keys win regardless of position; in `<<: [*first, *second]` the first mapping wins ties. Merges are shallow: `env` replaces the whole map unless you also merge within it. Anchors are local to one YAML document and expand before validation. Each resulting environment stands alone; JSON/JSONC have no merge syntax.

- **Compatibility rules (`compatibleWith`):** Declare allowed peer environments right on an environment (`compatibleWith: { db: [local, staging] }` or `compatibleWith: { db: prod }`). Rules validate selected services symmetrically and **never add unselected services**. Invalid selections fail offline (`exit 2`, `INCOMPATIBLE_SELECTION`) with single-service repair suggestions, and `runtree start -i` / TUI Start highlight conflicts and show compatible vs. incompatible options live while editing.
- **Structured exports (`exports`):** Export strings, numbers, booleans, arrays, or nested objects (`exports: { urls: { eu: "{{ origin }}", us: "https://..." } }`). Read whole maps (`{{ services.api.exports.urls }}`) or nested fields (`{{ services.api.exports.urls.eu }}`). String `env:` serializes objects/arrays as compact JSON; standalone references inside `envJson:` / `envJsonPatch:` / `verify.body` embed the native JSON value without double-encoding.
- Check the selection offline: `runtree explain web=local api=staging --json`. This does not hydrate, read secrets, allocate ports, inspect processes or contact the daemon. `waitsFor` orders startup, `readsFrom` includes templates and `envFrom`, `exportInputs` orders value resolution, `taskRequires` describes hook requirements, and `compatibleWith` lists peer environment rules.
- Run `runtree doctor --services --select web=local --select api=staging --compact --json`, then `runtree start web=local api=staging --dry-run --compact --json`. Launch with `runtree start web=local api=staging --compact --json`. Check the returned URLs and verification results. Validate one representative selection for basic setup; exhaustive combination testing is separate. For fresh-worktree preparation and machine checks, see `runtree docs --section worktrees` and `runtree docs --section verify`.
- Only if requested, add a shared preset such as `presets: { ui: { web: local, api: staging } }`. Then `runtree start -p ui` is equivalent to the explicit selection. Never combine the two. Bare `runtree start` and `runtree explain` require a user-chosen `defaultPreset`.
- Select each service exactly once, even if it has just one environment. Include all required providers in each preset and explicit run. `runtree start web=local` reports that `api` is missing; choose `api=local` or `api=staging`. Nothing is added automatically.
- `runtree start -i` and Start in the TUI use the same editor: ↑↓ select a row, ←→ change it, Enter accepts, Esc cancels. Focus the preset row for startup order or a selected service for waits and reads. `runtree start -i -p ui` opens `ui`; editing a row creates a custom copy. Complete all required rows before starting or saving with `s`. The CLI equivalent is `runtree start web=local api=staging --save-preset mine`. Personal presets live under `~/.runtree/projects/<hash>/presets/`. A selection with `confirm: true` requires confirmation before launch; inspect it first with `--dry-run --json`.
- **Managed:** `command` starts a process. **Remote:** `url` supplies an existing HTTP(S) endpoint. **Configuration:** `exports` supplies named values without starting a process. Managed and remote environments may also export values. Only managed environments own PTYs. `configured` does not mean a remote service passed a probe.
- `{{ services.api.origin }}` reads the selected API's origin. Endpoint references may be mutual. `{{ services.settings.exports.region }}` reads only a declared export, resolved before startup. Export cycles are errors. Use `dependsOn: [api]` to wait for readiness. Startup cycles are checked separately.
- Environments are self-contained. Put `command`, `envFiles`, `env`, `route`, `ready`, and other runtime fields under `services.<id>.environments.<name>`. There is no common service or project environment layer. Environment-specific `verify` and `prerequisites` checks run only for selected providers; reserve project-wide checks for common requirements.
- Run `runtree start web=local api=local` alongside the staging API selection. List IDs with `runtree status --active --compact --json`. Use `runtree logs web --id <id>`, `runtree env web --id <id>`, `runtree restart web --id <id>` or `runtree stop --id <id>`. A unique matching run can be inferred.
- The repository, exact checkout path and sorted resolved choices determine `{{ run.id }}`. Reordering arguments or renaming a preset reuses compatible managed processes. A different selection gets its own ports and PTYs. Use the run ID for application resources that must be isolated within a checkout."#;

const CONCEPTS_SECTION: &str = r#"## Built-In PTY Panes & Service Scopes (`concepts`)

- **Built-in PTY Split Panes:** Every managed service runs inside a real OS PTY (`runner`) paired with an interactive debug `$SHELL` PTY (`shell`) pre-loaded with the service's directory and resolved environment variables (configurable via `layout` & `splits`).
- **Run, Worktree and Repository Scopes & External Detection:**
  - `scope: run` (default) starts an isolated instance per run.
  - `SERVICE_CONFIG_CHANGED` names conflicting `changedFields` without printing values. `callerPath` means the requesting shell's PATH differs; use the original PATH or restart the owner by ID.
  - `scope: worktree` shares a compatible process for the same service and environment within one exact checkout.
  - `scope: repository` starts one compatible process per repository, service and selected environment. Each run owns one reference. Stopping a run releases its reference; the last owner stops the service. Incompatible commands, bindings or process settings cause a conflict.
  - `reuseExternal: { port: 8080, matchCwd: false }` opts into using an existing listener. `reuseExternal.process` strictly filters listeners when a port is given. Set `ready` separately. External processes are never stopped by Runtree, even with `--force`. Disable external reuse with `--no-external-reuse` or `runtime: { allowExternalReuse: false }` in personal config. Declared `url` endpoints do not depend on detection.
  - A detected listener can supply a direct route or one dynamic named port. External proxy routes and ambiguous mappings fail with `EXTERNAL_ENDPOINT_CONFLICT`; use `route.mode: direct`, fixed ports or `--no-external-reuse`. A shared managed proxy service uses one repository-wide hostname per environment.
  - `matchCwd: true` requires evidence that the process runs inside the service directory, even for shared listeners. This defaults to true except when both `scope: repository` and `reuseExternal.port` are configured.
  - Reused services must pass declared readiness again unless `--no-wait` is set. Reuse skips `beforeStart` and `afterReady` tasks; external processes stay externally owned.
- **Crash Auto-Restart (`restart: never | on-failure | always`) & Foreground Mode (`runtree start web=local api=staging --foreground`):**
  - Services with `restart: on-failure` or `always` respawn inside the same PTY pane with exponential backoff (`500ms -> 8s`, up to `maxRestarts`, resetting after 30s uptime). Exit codes `126`/`127` and exits within 2s of initial launch skip retries. Application output does not affect the restart policy.
  - Add `-f` / `--foreground` to stream `[service]` prefixed logs to stdout and shut down cleanly on `SIGINT`/`SIGTERM`."#;

const ROUTING_SECTION: &str = r#"## Built-In Reverse Proxy & Direct HTTP/HTTPS Routing (`routing`)

- **Port previews:** `runtree start api=local --dry-run` shows `<api-port>` for an unallocated route and `<api-metrics-port>` for a named `metrics` port on `api`. The same symbols appear in templates, task commands, links and explicit arguments. Fixed and reused live ports are numeric. Use `runtree url` after starting to obtain a usable URL.
- **Two First-Class Routing Modes (`proxy` vs `direct`):**
  - **`mode: proxy` (default):** Routes through `runtree`'s built-in collision-free HTTP/1.1 + HTTP/2 + WebSocket + local-HTTPS reverse proxy (`*.localhost:1356` / `:1443`):
    - Worktree services: `http://<run-id>.[<worktree-slug>.][<subdomain>.]<project>.localhost:1356`. Presets never change hostnames.
    - Public fallback targets the primary host (no `name` or `subdomain`) in the configured default worktree or a shared route. If several qualify, use an explicit routed hostname.
    - Shared services: `http://<environment>.[<subdomain>.]<project>.localhost:1356` across all consumers.
  - **`mode: direct`:** The application serves its own HTTP or HTTPS traffic. Configure `routing: { mode: direct, https: true, host: local.example.io }` or `route: { mode: direct, protocol: https, host: local.example.io, path: /app }`, even with `routing.enabled: false`.
    - Allocates a free dynamic port per worktree (or enforces fixed `route.appPort`, failing fast with `PORT_IN_USE` if held by another worktree/process).
    - Exports `PORT` (or `route.portVar`). Direct mode leaves `HOST` alone unless you set `route.bindHost` or `route.hostVar`.
    - Exposes `{{ origin }}` (`https://local.example.io:4342`), `{{ wsOrigin }}` (`wss://local.example.io:4342`), `{{ url }}` (`origin` + optional singular `route.path`, e.g. `https://local.example.io:4342/app`), and auto-registers the live link in `runtree open` / `runtree url`.
- **Port allocation:** Runtree sets route environment variables and resolves templates. Supply any required flags in `command`, e.g. `serve --port {{ port }}`. Preview and launch never append arguments.
- **Path routing (`route.paths`, proxy mode only):** Mount a service on the same hostname as another using `route: { paths: ["/api", "/ws"], link: false }`. The longest segment-aligned prefix wins; `/api` does not match `/api-docs`.
  - **Readiness probe tip:** For path-mounted backends, prefer `ready: { http: "{{ internalUrl }}/api/health" }` (hits `127.0.0.1:<port>` directly, completely unambiguous) or include a mounted prefix (`{{ url }}/api/health`), never bare `{{ url }}/`.
  - **Auto-links:** Path-mounted services auto-link to their first prefix (`http://<host>/api`), or set `route.link: false` to hide internal API mounts from `runtree open`.
- When forwarding through the proxy, send the target Host header to avoid loops. Alternatively use `{{ services.api.internalUrl }}` for a direct connection.
- **Cookie scope (`routing.shareCookies: true`, opt-in):** The proxy rewrites eligible `Set-Cookie` headers to `Domain=<project>.<tld>`, skipping `__Host-` cookies and unrelated external domains. In direct mode, ports alone do not isolate cookies on the same host. Session reuse depends on browser policy, cookie attributes and the application's session validation.
- **Networking:** Default bind is loopback. Configure `routing.bind` and `routing.publicUrl` explicitly for remote access. `RUNTREE_BIND` and `RUNTREE_PUBLIC_URL` override these values."#;

const ENV_SECTION: &str = r#"## Process environment resolution (`env`)

  1. Within each selected environment, `envFiles` are read in order, then `envCommand` supplies additional or replacement values. File paths resolve **relative to the service `dir` first**, falling back to the worktree root (or repo root for `scope: repository`), and support templates such as `.env.{{ services.db.environment }}`:
     ```yaml
     services:
       api:
         environments:
           local:
             dir: backend
             command: ./serve-api --port {{ port }}
             envFiles:
               - path: .env.base # checks backend/.env.base first, then ./.env.base
                 required: true
               - .env.{{ services.db.environment }}
     ```
  2. `env` overrides loaded values, then `envJson` and `envJsonPatch` build structured values. Use `exports` (scalar or structured YAML/JSON) to publish specific values to consumers. Switching selections changes process inputs without rewriting application `.env` files.
  3. At launch, routed services receive their allocated or fixed `appPort` via `PORT` (or `portVar`). Proxy mode also sets `HOST` (or `hostVar`); direct mode preserves the host unless `bindHost` or `hostVar` is explicit.
- **Relative path resolution summary:**
  - `dir`: relative to the worktree root (or repo root for `scope: repository`).
  - `envFiles`: relative to `dir` first, falling back to worktree/repo root (do not repeat `dir/` in `envFiles` paths).
  - `worktree.copy`, `worktree.clone`, `worktree.symlink`: repo-relative paths.
  - `tasks.<id>.file`: relative to `tasks.<id>.dir` first, then worktree root.
  - `prerequisites.<id>.file`: supports `~/` expansion or worktree/repo-relative paths.
- **Inspecting a service:** `runtree env <service>`, `shell <service>` and `exec -s <service>` resolve current configuration with live managed route overrides. `--configured` skips that final injection but still resolves live `RUNTREE_*` variables and templates. `exec --set` wins last. This does not read arbitrary process environments or changes an app makes after launch.
- **Dynamic Secret & Config Fetch (`envCommand:`, RAM-Only Cache):**
  - Use a command string or `{ command, shell, format: auto|json|dotenv, ttl: 15m, timeout: 15s, required: true, hint }` on a service environment.
  - The configured command must produce a key-value object in the configured format. Keep provider commands and authentication checks explicit.
  - Fetched variables are cached **strictly in daemon RAM** per repository, execution directory, environment, scope, command, interpreter, format, TTL and caller environment. Relative file reads stay local to each worktree. Pass `--refresh-env` to `start`, `restart`, `env`, `exec` or `run` to refresh after files change; `runtree daemon stop` clears the cache.
- **Structured JSON Environment Variables (`envJson` & `envJsonPatch`):**
  - Available in service environments and tasks.
  - **`envJson:`** recursively interpolates `{{ ... }}` / `${...}` templates inside YAML maps/arrays and serializes compact JSON (e.g. `envJson: { BACKEND_URLS: { eu: "{{ services.backend.origin }}", us: "https://us.example.com" } }`).
  - **`envJsonPatch:`** parses the existing JSON string from `envFiles` / inherited `env` and applies an RFC 7396 recursive merge patch (`null` removes keys; other keys are preserved), failing fast with `ENV_JSON_PATCH_ERROR` if the existing value is not valid JSON.
- **Fail-Fast Staging Safety (`required: true`, `${VAR:?message}` & `--allow-missing-env`):**
  - `start` and its dry run validate the selected worktree and environment, including service dependencies. Unhydrated siblings never block a launch. A full restart checks required inputs before stopping the old stack.
  - `status` and the TUI can inspect deployments without loading dynamic secrets. `missingRequiredEnvFiles` and `missingRequiredEnvVars` describe unavailable inputs during observation. Logs, attach and stop remain available if required files or variables disappear.
  - Resolution errors include the worktree, environment, service (where applicable), config scope and phase in `error.details`. For missing required files, `resolvedPath` is the primary location and `searchedPaths` lists all candidates in order.
  - `${VAR:-fallback}` and `${VAR:?message}` consult **loaded `envFiles` (`.env`, `.env.staging`, etc.) first**, then previously resolved `env:` vars, and finally the host shell environment.
  - Mark remote env files as required (`envFiles: [{ path: ".env.staging", required: true }]`) and/or require variables via `${STAGING_DATABASE_URL:?Set STAGING_DATABASE_URL in .env.staging}` so a missing `.env.staging` fails fast instead of silently inheriting local `.env` values!
  - Preview a selection with `runtree start web=local api=staging --dry-run --allow-missing-env --compact --json`. Every `--dry-run` reports `validation` coverage (`status`: `complete`, `deferred`, `unverified`, or `missing`, plus explicit `validated`, `assumed`, and `unverified` lists) so missing inputs, empty `envJsonPatch` bases, symbolic ports, and unrun prerequisites/verify checks remain clearly visible.
- **Personal Machine Preferences (`~/.runtree/config.yaml`) & Out-of-Tree Per-Repo Overrides (`~/.runtree/projects/<hash>/config.yaml`):**
  - Config merges in 4 layers (lowest → highest): committed `runtree.yaml` → optional `~/.runtree/config.yaml` (strictly scoped to personal preferences: `routing`, `proxy`, `runtime`, and `open`) → optional out-of-tree per-repo `~/.runtree/projects/<repo-hash>/config.yaml` (full overrides with zero `.gitignore` modifications!) → optional repo-local `runtree.local.yaml`.
  - Keep committed `runtree.yaml` 100% team-portable across macOS, Linux, and WSL2 (`doctor` and `--dry-run` emit `portabilityWarnings` if committed config contains `/Users/...`, `/home/...`, `/opt/homebrew/...`, `proxy:`, `open:`, or non-default `routing.tld` in proxy mode).
  - HTTP and HTTPS work by default. For native links, authorize the URI scheme and choose your preferred client with personal `open.schemes` or `open.apps`. Use `"none"` to print the URI instead of launching.
  - To authorize a custom native scheme in the CLI and TUI, put `open: { trustedSchemes: [my-editor] }` in personal `~/.runtree/config.yaml` or `~/.runtree/projects/<hash>/config.yaml`. The project list replaces the global list. App mappings, committed config and `runtree.local.*` cannot grant permission. File and script schemes remain blocked.
  - `proxy.caCert`, `routing.cert`, and `routing.key` expand leading `~/`. Bind certificate paths explicitly in service `env`, e.g. `CUSTOM_CA: "{{ env.RUNTREE_PROXY_CA_CERT }}"` for an enabled outbound proxy, or `{{ env.RUNTREE_ROUTING_CA_CERT }}` for local HTTPS proxy routes.
- **Invoking Shell Environment & State Directory:**
  - Runner panes execute directly (not through login shell rc files) and automatically receive the **invoking client's `PATH`** (even across a long-lived background daemon) unless overridden in `.env` or `env: { PATH: "/custom/bin:${PATH}" }`.
  - Managed processes get the invoking client's PATH, basic OS user, locale and temporary-directory settings, and resolved service variables. Forward additional host env vars with environment-level `envPassthrough: [PROFILE, TOOL_HOME]`, CLI `--env-passthrough VAR`, or `inheritEnv: true` on a service. `envExclude` also filters inherited caller variables. The shell that launched the daemon supplies no implicit service secrets.
  - Override `~/.runtree` in sandboxes or CI with `--state-dir /tmp/runtree` or `RUNTREE_HOME=/tmp/runtree`."#;

const READY_SECTION: &str = r#"## Readiness Probes (`ready`)

- **Per-service `ready` (optional):** Use `tcp: "127.0.0.1:{{ ports.rpc }}"`, `http: "{{ internalUrl }}/health"` or `command: ./check-ready`. When multiple fields are set, all must pass.
  - To check a TCP banner, set `tcpExpect`. To send a request before reading the response, also set `tcpSend`.
- `ready.command` runs in `ready.dir` (defaults to the service directory) with the service environment or `ready.envFrom: <service>`. Supply the complete interpreter including arguments in `shell`.
- **Deep HTTP Assertions (optional):** Pair `http:` with `status` (default `200`), `headers`, `bodyContains`, `bodyNotContains`, and/or `json` dot-path assertions supporting exact equality or matcher objects (`{ "$exists": true }`, `{ "$nonEmpty": true }`, `{ "$ne": null }`, `{ "$contains": "sub" }`). Timeout errors (`exit 6`) report `details.lastFailure`, OS-observed `details.listeningPorts` when available, and separately `details.portsMentionedInLogs` for unverified URLs.
- **Continuous Post-Start Health Monitoring (`services.<id>.environments.<name>.health:`):**
  - Set `health: true` to reuse the service's `ready:` probe continuously (default `interval: 30s`, `timeout: 5s`, `failures: 3`, `action: warn`), or configure `{ http/tcp/command, interval, timeout, failures, action: warn|restart }`.
  - Runs inside the daemon for runtree-managed runner panes only (never touches externally reused services). Transitions `healthy` → `degraded` (amber `▲` in TUI & `status`) → `unhealthy` (red `✖`), surfacing `health`, `consecutiveFailures`, `lastHealthyAt`, `lastHealthError`, and `restartCount` in `status --compact --json`. With `action: restart`, recycles the process group cleanly (up to `maxRestarts`) even when `restart: never`."#;

const VERIFY_SECTION: &str = r#"## Post-Start Smoke Verification & Prerequisites (`verify`)

- Checks on a selected environment inherit its service by default. A project check runs when all its referenced services (including `envFrom`) are selected. It never adds services to a run. Skipped project checks are listed in configuration warnings.
- **Optional `verify:` Map (project-wide and per service environment):** Define named end-to-end smoke checks (`http` with `method`/`headers`/`body`/`status`/`bodyContains`/`bodyNotContains`/`json` and/or `command` with optional `shell:` + `envFrom:`) that run automatically after all services in a deployment become ready during `runtree start` (skip with `--no-verify`) and on demand via `runtree verify --json`.
  - **`body:`** accepts a raw string (supports `{{ ... }}` templates unless `interpolate: false`) or a structured YAML/JSON object (automatically serialized with `Content-Type: application/json`) for `POST`/`PUT`/`PATCH` checks.
  - **`json:`** supports exact equality OR matcher objects (`{ "$exists": true }`, `{ "$nonEmpty": true }`, `{ "$ne": null }`, `{ "$contains": "sub" }`) for dynamic fields like random workspace IDs.
- **Failure Behavior:** If any check fails, `runtree start` exits `6` (`VERIFY_FAILED`) with structured per-check diagnostics while **leaving services running** so you can immediately run `runtree logs <service> --plain --grep error`, fix the issue, and re-run `runtree verify`.
- **Check what the application consumes.** A successful HTTP status proves reachability, not which providers the application uses. Choose probes from observed behavior:
  - **Browser client:** Check an entry module as well as `GET /` to catch transform errors. Compare an actual request or non-secret setting with `{{ services.api.origin }}`.
  - **API:** Use a read-only request with the expected status and a distinctive response field. An HTML fallback page can also return 200.
  - **WebSocket:** Use an existing client in a `command` check to connect to the application's actual path on `{{ services.api.wsOrigin }}`, await the expected handshake or event, then close. Set a timeout.
  - **Database:** A listening tunnel or a health handler that never queries the database cannot prove connectivity. Use `envFrom: api` and the application's own configuration loader and driver. Assert the intended target before running a read-only probe such as `SELECT 1`; avoid printing credentials or connection strings.
- **Declarative Machine Prerequisites (`prerequisites:`):** Check a selection with `runtree doctor --services --select web=local,api=staging --compact --json`:
  - `file:` (checks worktree/repo-relative or `~/` file/dir exists), `host:` (+ optional `expectLoopback: true` for `/etc/hosts` custom dev domains), and/or `command:` (+ optional `shell:` & `timeout:`).
  - Put a credential check on the specific service environment that needs it. Compact output reports failed checks with their selection, configured `hint` and `nextActions`. A required failure exits 1; optional failures appear as warnings. A successful preflight does not certify live connectivity.
  - Optional `environments:` filter, `skipIfReused: <serviceId>` (skips the check for external reuse), `required: true|false`, and `hint:` with recovery instructions. Command output is scrubbed and only surfaced on failure."#;

const TASKS_SECTION: &str = r#"## One-Shot Tasks, Active Triggers & Inline `shell:` Scripts (`tasks`)

- **Tasks (`tasks:` + `beforeStart` + `afterReady` + `runtree run <task>`):**
  - `prepare: [install]` on a selected environment evaluates named tasks once per operation after file setup, before service env files and commands, even on reuse. `runtree wt setup app=local` prepares without launch. Preview with `--dry-run`; checks remain unevaluated. No service references, `envFrom` or `dependsOn` during preparation.
  - Choose `scope: run` (default), `worktree` for checkout-local work, or `repository` for shared work in the main checkout. Concurrent evaluations of one scoped task serialize and recheck under the lock.
  - Optional `check: make -q` or `check: { command: ./inspect, skipOn: [0], runOn: [1], timeout: 10s }` observes current state. Inline checks default to `/bin/sh -c` and the task timeout. Arrays replace defaults. Unmapped codes, signals, timeouts and shell errors (126/127) fail. After a successful command the check must return a skip code; no retry loop. Map ambiguous tool failures explicitly in an inline script.
  - Use `beforeStart` to run a task after dependencies are ready, immediately before launch. `afterReady` runs after this service becomes ready, before dependents start. Reused processes skip both.
  - A full restart runs the lifecycle again. Restarting a named managed service keeps its ports and skips launch hooks and verification.
  - Run any task manually with `runtree run <task> [--set 'KEY=VAL']`, or inspect its resolved command & redacted env without running via `runtree run <task> --dry-run --json`.
- Inline commands default to `/bin/sh -c`. Set `shell` to the exact interpreter and arguments; the script is appended as one argument. Use `interpolate: false` to pass literal source. Task files run directly as executables or as an argument to the specified interpreter (`shell: sh` for a shell script).
- **Active triggers:** Attach the task to `prepare`, `beforeStart` or `afterReady` on each consumer. `watch: [sources, settings.yaml]` uses native filesystem notifications; directories are recursive, relative to the task directory. `watch: {paths: [sources], debounce: 250ms, notifyOnly: true}` checks on change and reports `pending` instead of running the command. This does not suppress initial preparation. Keep generated output outside watched paths.
  - `interval: 5m` evaluates periodically while consumers are active. A task may have both triggers. Work never overlaps within the same scope; bursts coalesce and missed ticks are not replayed. A failed evaluation waits for the next trigger. The last owner stops the worker. `wt setup`, manual runs and previews do not subscribe.
  - `runtree status --active --compact --json` reports `tasks` by ID, including current status, `watching`, `scheduled`, owner count and failure code. No history is consulted across runs. Keep shared task inputs independent of the run and caller PATH consistent.
```yaml
tasks:
  synchronize:
    scope: worktree
    check: cmp -s source.txt generated.txt || exit 1
    command: cp source.txt generated.txt
    watch: [source.txt]
services:
  reader:
    environments:
      local: {prepare: [synchronize], command: ./reader}
```
- **Escaping Rules (IMPORTANT — do NOT combine `$${` with `interpolate: false`!):**
  - When `interpolate: true` (default): escape literal `${VAR}` (e.g. application or shell syntax) as **`$${VAR}`** so `runtree` does not treat it as `${VAR:-fallback}`.
  - When **`interpolate: false`** (on `tasks.<id>`, `ready:`, or `verify.<id>`): `{{ ... }}` and `${...}` expansion is completely disabled — write `${VAR}` directly and **never** write `$${VAR}` (which would leave a literal `$$` in your script; `doctor` & `--dry-run` warn on this).
  - External script files (`tasks.<id>.file`) remain supported when truly needed.
- **Scratch Testing (`--set 'KEY=VAL'`) & Ad-Hoc Commands (`runtree exec`):**
  - Pass repeatable `--set 'KEY=VAL'` to `runtree run <task>` to test with temporary overrides.
  - Run any one-off command inside a service's or worktree's exact resolved directory, live ports, `envCommand`, and env without defining a task via **`runtree exec [-s <service>] [--cwd <dir>] [--shell <interp>] [--set KEY=VAL] [--timeout <dur>] -- <cmd...>`** (alias `x`). Streams stdio directly and preserves exact child exit codes by default; pass explicit `--json` for structured, secret-redacted `stdout`/`stderr` capture."#;

const WORKTREES_SECTION: &str = r#"## Per-Worktree Hydration, Isolation & External Cleanup (`worktrees`)

- **Repository workspace:** Run `runtree` from any checkout, even an unconfigured main checkout. The TUI prefers the current configured checkout, then an active run, then another configured checkout. Use `-w` to focus a specific worktree, `e` to cycle its runs. `runtree status --active --compact --json` lists active runs; full `status --json` reports `configPath`, `project`, `defaultPreset`, `availablePresets` or `configError` per worktree. `stop --all` uses recorded ownership, even if a checkout's configuration changes.
- **Target selection:** `-w <branch|slug|path>` selects the checkout before loading configuration. For example, `runtree start -w feature` and `runtree exec -w feature -s api -- pwd` work from an unconfigured main checkout. `--config` takes priority, followed by the target's config and then the main checkout's. The same target-first lookup applies to `runtree.local.*`. Untargeted launches never borrow a sibling's config.
- **Day-0 Fresh-Clone Bootstrap (`main`) & Universal Worktree Hydration (`runtree wt setup` + Lazy Auto-Hydration on `runtree start`):**
  - **Preview validation:** `runtree start web=local api=staging --dry-run --json` previews pending `copy`/`symlink` env files from their confined main-checkout sources (`validation.status: deferred`). It never runs setup hooks. Required files with no known source remain errors; pending hooks or optional CoW clones make their outputs `unverified`, not guaranteed. Inspect `error.details.validation` or preview with `--allow-missing-env`, then run `runtree wt setup --json` and retry.
  - `runtree wt setup app=local api=stage --dry-run --json` previews file operations and selected `prepare` tasks. Omit `--dry-run` to evaluate them. Without a selection only file operations apply.
  - **Fresh clone (`main`):** `runtree wt setup --from-example` initializes missing files from templates only when explicitly requested.
  - Each start applies missing filesystem steps unless `worktree.autoHydrate: false` or `--no-setup`. Existing destinations are preserved unless forced. `--no-tasks` skips lifecycle tasks.
- **Copy vs. CoW clone vs. symlink:**
  - `worktree.copy`: explicitly list small gitignored files to copy from the main checkout. Existing files are skipped unless forced.
  - `worktree.clone` seeds relocatable directories via native Copy-on-Write. Missing or unsupported sources do not prevent preparation. Validate actual artifacts in task checks even after cloning. No prior runs, timestamps or hashes determine freshness.
  - `worktree.symlink`: reserve for read-only assets.
- **Worktree Disk Visibility, Stale Cleanup & Layer-1/2 Interop (`wt list --disk`, `wt gc --stale`):**
  - Inspect apparent vs. actual CoW-allocated disk usage and last hydration time per worktree with `runtree wt list --disk [--json]` (default `wt list` stays instant with zero directory walks).
  - When a coding agent UI deletes a worktree directory outside `runtree wt rm`, the background daemon reconciler automatically stops its orphaned PTY panes, removes its proxy routes, and releases shared-service ref-counts.
  - Run `runtree wt gc [--dry-run] [--prune-git] [--stale 7d] [--force]` to clean up stale slots/stamps, run `postRemove` hooks for externally deleted worktrees, and (with `--stale <AGE>`, e.g. `24h`, `7d`, `2w`) safely prune inactive, git-clean, fully-pushed linked worktrees (running `preRemove` hooks; protecting active, dirty, unpushed, current, and mounted-volume worktrees unless `--force`).
  - Mounted worktree volumes are protected during removal and garbage collection.
- For isolated application resources, use `{{ run.id }}` for each selection or `{{ worktree.dbSlug }}` for each worktree. A numeric `{{ worktree.slot % 16 }}` wraps and can collide."#;

const TEMPLATES_SECTION: &str = r#"## Template Variables (`templates`)

| Variable | Example | Available In |
|---|---|---|
| `{{ project }}` | `myapp` | `env`, `command`, `ready`, `verify`, `links`, `tasks`, `worktree` hooks |
| `{{ worktree.slug }}` | `feat-auth` | `env`, `command`, `ready`, `verify`, `links`, `tasks`, `worktree` hooks |
| `{{ worktree.dbSlug }}` | `feat_auth` (underscore-separated) | `env`, `command`, `ready`, `verify`, `links`, `tasks`, `worktree` hooks |
| `{{ worktree.slot }}` | `0` (main), `1`, `2`... | `env`, `command`, `ready`, `verify`, `links`, `tasks`, `worktree` hooks |
| `{{ worktree.slot % 16 }}` | `0..15` (modulo any `N >= 1`) | `env`, `command`, `ready`, `verify`, `links`, `tasks`, `worktree` hooks |
| `{{ worktree.branch }}` | `feat/auth` | `env`, `command`, `ready`, `verify`, `links`, `tasks`, `worktree` hooks |
| `{{ worktree.path }}` | `/repo-worktrees/feat-auth` | `env`, `command`, `ready`, `verify`, `links`, `tasks`, `worktree` hooks |
| `{{ worktree.mainPath }}` | `/repo` (main checkout root) | `worktree` hooks (`preRemove`, `postRemove`) |
| `{{ environment }}` | `local` | selected service environment |
| `{{ services.<id>.environment }}` | `staging` | including `envFiles` paths |
| `{{ services.<id>.exports.<name> }}` | scalar or structured export (nested paths like `exports.urls.eu`; native JSON inside `envJson`/`envJsonPatch`, compact JSON in string `env`) | including `env`, JSON, tasks, checks |
| `{{ run.id }}` | `f78f408f9b37` | templates in a resolved run |
| `{{ env.<VAR> }}` | `example` | `env`, `command`, `ready`, `verify`, `links`, `tasks` |
| `{{ origin }}` | `https://local.example.io:4342` (scheme + host + port, no path) | routed service `env`, `envJson`, `command`, `ready`, `links` |
| `{{ wsOrigin }}` | `wss://local.example.io:4342` | routed service `env`, `envJson`, `command`, `ready`, `links` |
| `{{ url }}` | `https://local.example.io:4342/app` (`origin` + optional `route.path`) | routed service `env`, `envJson`, `command`, `ready`, `links` |
| `{{ localUrl }}` | `http://f78f408f9b37.api.myapp.localhost:1356` (always local URL) | routed service `env`, `command`, `ready`, `links` |
| `{{ publicUrl }}` | `https://preview.example.com` (cloud preview URL, or local URL) | routed service `env`, `command`, `ready`, `links` |
| `{{ hostname }}` | `f78f408f9b37.api.myapp.localhost` or `local.example.io` | routed service `env`, `command`, `ready`, `links` |
| `{{ port }}` | `4100` (allocated or `appPort`/`reuseExternal.port`) | service `env`, `command`, `ready`, `links` |
| `{{ internalUrl }}` | `http://127.0.0.1:4100` (or `https://127.0.0.1:4100` in direct HTTPS mode) | service `env`, `command`, `ready`, `links` |
| `{{ ports.<name> }}` | `4105` (allocated named TCP port) | service `env`, `command`, `ready`, `links` |
| `{{ services.<id>.origin }}` | `https://local.example.io:4342` | `env`, `envJson`, `command`, `ready`, `verify`, `links`, `tasks` |
| `{{ services.<id>.wsOrigin }}` | `wss://local.example.io:4342` | `env`, `envJson`, `command`, `ready`, `verify`, `links`, `tasks` |
| `{{ services.<id>.url }}` | `https://local.example.io:4342/app` (or proxy/cloud URL) | `env`, `envJson`, `command`, `ready`, `verify`, `links`, `tasks` |
| `{{ services.<id>.localUrl }}` | `http://f78f408f9b37.api.myapp.localhost:1356` | `env`, `command`, `ready`, `verify`, `links`, `tasks` |
| `{{ services.<id>.publicUrl }}` | `https://preview.example.com` | `env`, `command`, `ready`, `verify`, `links`, `tasks` |
| `{{ services.<id>.hostname }}` | `f78f408f9b37.api.myapp.localhost` | `env`, `command`, `ready`, `verify`, `links`, `tasks` |
| `{{ services.<id>.port }}` | Route port or sole TCP port. With multiple TCP ports, specify the name below. | `env`, `command`, `ready`, `verify`, `links`, `tasks` |
| `{{ services.<id>.ports.<name> }}` | `4105` (cross-service TCP port) | `env`, `command`, `ready`, `verify`, `links`, `tasks` |
| `{{ services.<id>.internalUrl }}` | `http://127.0.0.1:4100` (HTTP-routed services only; direct loopback avoids proxy loops) | `env`, `command`, `ready`, `verify`, `links`, `tasks` |
| `${VAR:-fallback}` | checks loaded `envFiles` first, then `env:`, then OS env (escape literal `${VAR}` as `$${VAR}`) | `env`, `command`, `ready`, `verify`, `links`, `tasks` |
| `${VAR:?message}` | fail-fast required var (errors with `REQUIRED_ENV_MISSING` if unset/empty across `envFiles` & OS env) | `env`, `command`, `ready`, `verify`, `links`, `tasks` |"#;

const COMMANDS_SECTION: &str = r#"## Essential Commands (`commands`)

Global flags accepted by every command: `-w, --worktree <wt>`, `-p, --preset <name>`, `--select <service=environment>`, `--id <id>`, `--state-dir <dir>`, `--json`, `-q, --quiet`, `--config <path>`.

Run records use `id`, `worktree` and a `services` object keyed by service ID. Read `services.api.port` or `services.api.ports.metrics`. A preview shows `null` for an unallocated named port and the actual number when reusing one. `status --compact --json` always returns `deployments: [...]`, even for zero or one result. Full status groups deployments under `worktrees[]`.

`runtree start web=local api=staging --dry-run --compact --json` shows selected environments, ownership, endpoints, reuse, `verify.count`, `validation` coverage (`status`, `validated`, `assumed`, `unverified`), confirmation and any warnings or missing inputs. Omit `--compact` for redacted environment values, commands, `startupOrder`, checks, routes and the setup plan.

Add `--compact --json` to `start` or `restart` to summarize successful runs: `services` by ID (action, ownership, live ports, URLs and PID), `tasks` by ID (exit code and duration), `setup` when applicable, and `verify.status` (`passed`, `skipped`, or `not-configured`). Omit `--compact` for successful task logs. Failures always retain the full error details.

| Command | Purpose |
|---|---|
| `runtree explain [-p preset \| service=environment...]` | Inspect selected providers, dependencies, compatibility rules, ordering and confirmation requirements offline |
| `runtree` | Launch full-screen 60fps interactive split-pane TUI (or `init` if unconfigured) |
| `runtree prompt setup --copy` | Copy setup instructions for a coding agent. Use `runtree prompt onboard` for an existing configuration. |
| `runtree init --dry-run --json` | Preview planned files. The starter is an editable example; replace its command before use. |
| `runtree init [--format yaml\|jsonc\|json] [--agents] [--gitignore]` | Create an editable starter without repository discovery. Opt in to `--agents` for `SKILL.md`/`AGENTS.md` or `--gitignore` for `runtree.local.*`. |
| `runtree start [-i] [-p preset \| service=environment...] [--compact]` *(alias: `up`)* | Start a complete preset or explicit selection (auto-hydrates unhydrated linked worktrees before loading `.env`; `-f/--foreground`, `--env-passthrough VAR`, `--refresh-env`, `--dry-run [--allow-missing-env]`, `--no-setup`, `--no-external-reuse`, `--yes`, `--no-wait`, `--no-tasks`, `--no-verify`, `--proxy`; `--dry-run` never requires `--yes`) |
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
| `runtree doctor [-p <preset> | --select svc=env] [--services] [--compact] [--json]` | Check config, proxy, DNS, portability, env templates and guide sync. Use `--services` with explicit selections or a preset to check executables and configured prerequisites. `--compact` reports the selected target's `failures`, `warnings` and available `nextActions`; omit it to inspect all preset inputs and successful checks. |
| `runtree prompt [setup\|onboard\|operate\|debug] [-c]` | Output or copy ready-to-paste AI agent instructions (`setup` strict zero-source-change config authoring, `onboard` new machine, `operate` zero-file operating guide, `debug` live stack) |
| `runtree docs [--section NAME\|list] [--schema [DEF\|list]] [--props] [--field NAME] [--compact]` | Offline reference (full or single section) & JSON Schema (full, single `$defs`, shallow `--props`, single `--field`, or minified) |
| `runtree completion <bash\|zsh\|fish>` | Generate shell completion scripts |"#;

const RECIPES_SECTION: &str = r#"## Optional technology recipes (`recipes`)

Use only recipes that match the actual application. These are configuration examples, never built-in execution rules.

- A Vite development script invoked via npm may need `command: npm run dev -- --port {{ port }} --strictPort` with `route: true`. Check the script's argument forwarding. When proxying HTTP or WebSockets, `changeOrigin: true` may be needed. Check an actual module request and the injected public settings, not just the HTML.
- An ASGI service can use `command: uvicorn app:main --port {{ port }}`. Use `shell: python3 -c` for inline Python or `shell: node --input-type=module -e` for inline JavaScript modules. Supply the entire interpreter argv.
- For npm, `worktree.clone: [node_modules]` can seed a relocatable tree. A `prepare` task can check direct dependency compatibility via `npm ls --depth=0 --include=dev` (not exact lockfile parity). Distinguish dependency problems from other failures before reinstalling; avoid destructive installs on file events.
- Use a prerequisite with `command: docker info` and `hint: Start your container runtime.` if the environment requires Docker. For Redis, try `tcpSend: "PING\r\n"` with `tcpExpect: "+PONG"`; for a database tunnel, run a read-only query via the actual client.
- With a local HTTPS proxy, set `NODE_EXTRA_CA_CERTS: "{{ env.RUNTREE_ROUTING_CA_CERT }}"` in the relevant environment if required. With a hosted workspace, pass the externally provided origin via `RUNTREE_PUBLIC_URL` and explicitly choose `RUNTREE_BIND`.
- A secret provider can populate `envCommand`, e.g. `doppler secrets download --no-file --format json`. Never embed credentials in a command.

### Choosing a configuration provider

For a service that reads a single variable, map a selected provider's export into the process environment. Keep the actual credentials in the team's existing secret source.

```yaml
version: 1
project: example
services:
  settings:
    environments:
      local:
        exports: { region: "local" }
      testing:
        envFiles: [{ path: .env.testing, required: true }]
        exports: { region: "${REGION:?Set REGION in .env.testing}" }
  worker:
    environments:
      local:
        command: npm run worker
        env:
          REGION: "{{ services.settings.exports.region }}"
          INSTANCE: "{{ run.id }}"
```

Compare `runtree start worker=local settings=local --dry-run --json` and `runtree start worker=local settings=testing --dry-run --json`. Neither command modifies the file. The worker receives `REGION` but no other settings from `.env.testing`. For a managed dependency, use a named port or route and put any required readiness ordering in `dependsOn`."#;

const EXIT_CODES_SECTION: &str = r#"## Semantic Exit Codes (`exit-codes`)

- `0` Ok (including successful `--dry-run`) · `1` General error · `2` Invalid args/config/missing required env · `3` Not found
- `4` Confirmation required (pass `--yes` for `confirm: true` envs/tasks)
- `5` Conflict · `6` Readiness timeout / `verify` failure · `7` Service exited early (with scrubbed `recentLogs`) / task failed"#;

const DOC_SECTIONS: &[(&str, &str)] = &[
    ("composition", COMPOSITION_SECTION),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_examples_resolve_explicitly_without_presets() {
        for (section, selection) in [
            (COMPOSITION_SECTION, "web=local,api=staging"),
            (COMPOSITION_SECTION, "web=local,api=local"),
            (COMPOSITION_SECTION, "web=local,api=staging,db=staging"),
            (RECIPES_SECTION, "worker=local,settings=testing"),
        ] {
            let yaml = section.split_once("```yaml\n").unwrap().1.split_once("```").unwrap().0;
            let cfg: runtree_protocol::RuntreeConfig = serde_yaml_ng::from_str(yaml).unwrap();
            cfg.validate().unwrap();
            assert!(cfg.presets.is_empty() && cfg.default_preset.is_none());
            crate::composition::catalog(&cfg).resolve(selection).unwrap();
        }
        let comp_yaml = COMPOSITION_SECTION
            .split_once("```yaml\n")
            .unwrap()
            .1
            .split_once("```")
            .unwrap()
            .0;
        let cfg: runtree_protocol::RuntreeConfig = serde_yaml_ng::from_str(comp_yaml).unwrap();
        let err = crate::composition::catalog(&cfg)
            .resolve("web=local,api=staging,db=local")
            .unwrap_err();
        assert_eq!(err.code, "INCOMPATIBLE_SELECTION");
    }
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
