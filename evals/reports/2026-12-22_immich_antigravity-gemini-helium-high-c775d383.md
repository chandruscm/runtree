---
protocol_version: 1
protocol_commit: 0f5206c6ad800cb31118b6bbcbc3ece7b007e00d
trial_id: "c775d383"
date: "2026-12-22"
project: "immich"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: null
baseline_runtree_commit: null
repo_url: "https://github.com/immich-app/immich"
repo_commit: "5b14411764a781db201da9f6ae9752f7809ae50e"
repo_license: "AGPL-3.0-only"

runtree_version: "0.1.0-alpha.3"
runtree_commit: "0f5206c6ad800cb31118b6bbcbc3ece7b007e00d"
runtree_dirty: false
binary_sha256: "a48962bfded870078869da78ec4081f097e5cc01ae0bd73e54876fede0d46143"
config_sha256: "66dc271e5d18f965d14eacc616511cd4fbbdf99a0951dc408e60a4da81a4458c"
replayable: false
preset: "dev"
selections: {"database": "docker", "ml": "docker", "redis": "docker", "server": "local", "web": "local"}

agent_harness: antigravity
model: gemini-helium-high
thinking_level: high
os_arch: "Ubuntu 24.04.5 LTS, Linux 6.18.65 x86_64"
execution:
  location: cloud
  provider: antigravity-remote-agents
  cpu_count: 4
  memory_gb: 15.64
  disk_free_gb: 70.0
  docker_available: true
  cache_state: mixed
  sandbox: antigravity-remote-turbo-agy-dangerously-skip-permissions

outcome: "fail"
assessment:
  judge_model: antigravity-remote-coordinator
  comparable: true
  blocker_category: null
  first_failed_gate: 2
  scenario_passed: null
gap_categories: ["worktree-or-lifecycle", "diagnostic-hint", "docs-or-prompt", "ecosystem-quirk"]
rubric_score: 6
rubric_scores:
  capability_decomposition: 2
  env_and_endpoints: 1
  worktree_isolation: 1
  lifecycle: 0
  verification: 1
  diagnostics: 1

timings_sec:
  turn1_setup: 271.0
  turn2_presets: 11.2864
  total_agent_setup: 282.2864
  cold_start: 136.4133
  second_worktree_start: null

tokens:
  input: 218059
  cache_read: 5485713
  output: 43388
  thinking: 24236
  total: 261447

activity:
  agent_turns: 2
  total_tool_calls: 127
  runtree_cli_calls: 43
  runtree_cli_errors: 4

verification:
  main_configured: 6
  main_passed: 0
  linked_configured: null
  linked_passed: null
gates:
  context_uncontaminated: true
  zero_app_source_diff: true
  schema_valid: true
  configuration_safe: true
  main_cold_start_and_verify: false
  independent_oracle_main: false
  concurrent_second_worktree: null
  clean_teardown: true
---

# Eval Report: `immich` — `fresh` · `c775d383`

## 1. Executive Summary & Gate Funnel

- **Overall outcome and first failed assertion:** **Fail, 2/4 gates (`6/12` rubric), first failed gate: Gate 2 (`main_cold_start_and_verify: false`).** Gate 1 passed (`zero_app_source_diff: true`, `schema_valid: true`, `configuration_safe: true`; all `dev`/`no-ml` containers bind strictly `127.0.0.1:` with zero host mounts or secrets, though `database=docker` and `ml=docker` use un-namespaced container/volume names `rt-immich-pg-app`/`rt-immich-pg-data`/`rt-immich-ml-cache`). Gate 2 cold start (`defaultPreset: dev`) failed with `TASK_TIMEOUT` (`exitCode: 6`, `136.4133s`) because `prepare` task `native-node-build` (compiling Immich's Rust `@immich/native-core` napi addon) omitted a `timeout:` field and hit `runtree`'s default `120000ms` (`2m`) cap mid-compilation. Diagnostic launch of the second requested preset `no-ml` hit the identical `TASK_TIMEOUT` even with warm Cargo artifacts from the first attempt. Gate 3 was skipped (`null`) because `main` never started; Gate 4 passed cleanly with zero leftovers.
- **Inputs:** Fresh pinned `immich` (`5b14411764a781db201da9f6ae9752f7809ae50e`, AGPL-3.0-only), standard scenario, clean release `runtree 0.1.0-alpha.3` (`0f5206c6ad800cb31118b6bbcbc3ece7b007e00d`, `runtree_dirty: false`). Phase 0 prepared `node@24.24.0`, Corepack `pnpm@12.26.0`, `python3 3.12.16`, `uv 0.13.9`, Rust `1.100.0`, and pre-pulled `ghcr.io/immich-app/postgres:19-vectorchord1.5.0`, `ghcr.io/immich-app/postgres:19-vectorchord1.5.0@sha256:863f1c5e...`, `ghcr.io/immich-app/postgres:19-vectorchord1.5.0-upgrade`, `ghcr.io/valkey-io/valkey:9@sha256:1789cb99...`, and `ghcr.io/immich-app/immich-machine-learning:release`. Before Gate 2, Coordinator ran `mise trust` on the clone's `mise.toml` so Phase 0's `mise` shims resolved `pnpm`. Public registries; 30m Turn 1 / 20m Turn 2 budgets.
- **Replay fixture:** None (`fresh` mode).
- **Comparison baseline:** None (`baseline_report: null`; first Immich evaluation in the archive).
- **What Worked Smoothly:** The Setup Agent cleanly modeled 9 services (`database`, `redis`, `ml`, `server`, `microservices`, `web`, `auth`, `docs`, `email`), the `stack: app | e2e` context, `compatibleWith: {server: [api]}` for split workers, optional `ml` wiring (`IMMICH_CONFIG_MACHINE_LEARNING_ENABLED` / `IMMICH_CONFIG_MACHINE_LEARNING_URLS`), per-run container naming on `redis`/`ml` (`rt-immich-redis-{{ run.id }}`, `rt-immich-ml-{{ run.id }}`), and live-verified `database=docker`, `database=e2e`, `redis=docker`, and `ml=docker` in Turn 1.
- **Primary Friction / Blockers:** Because the Setup Agent skipped live verification of `server=local` and `web=local` in both Turn 1 and Turn 2, it missed: (1) `native-node-build` requiring `timeout: 10m`+ for cold Rust napi compilation (exceeding the default `2m` task timeout), and (2) literal unexpanded shell defaults (`'${DB_USERNAME:-postgres}'`, `'${DB_DATABASE_NAME:-immich}'`) in static `server` YAML `env:` blocks plus missing `DB_PASSWORD` and per-worktree upload root isolation (`UPLOAD_LOCATION` / `IMMICH_MEDIA_LOCATION`).

## 2. Timings, Token Usage & runtree CLI Trajectory

- **Evidence:** Harness `Antigravity CLI (agy 1.6.1)` pinned explicitly to `--model gemini-helium-high` (`thinking_level: high`). Audited Turn 1 and Turn 2 `stream-json` NDJSON logs via `/tmp/audit_agy.py`: `auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `models: ["gemini-helium-high", "gemini-helium-high"]`, `init.cwd` matched the trial clone, and `<home>/.gemini` had no `runtree` rules or skills. Token counters come from Turn 2 cumulative `result.usage` on `--conversation` resume, verified against disjoint `DONE` `step_update` sums (Turn 1: `input=209,648`, `output=42,140`, `thinking=23,697`, `cache_read=4,984,578`, `total=251,788`; Turn 2: `input=8,411`, `output=1,248`, `thinking=539`, `cache_read=501,135`, `total=9,659`; cumulative `total=261,447`, where `agy` defines `total_tokens = input_tokens + output_tokens` with `cache_read_tokens` reported separately). Wall-clock timings: Turn 1 `271.0s`, Turn 2 `11.2864s`, total `282.2864s`.
- **Docs & Schema Queries Run by Agent:** Proactively consulted `docs --section authoring`, `list`, `model`, `composition`, `concepts`, `env`, `ready`, `verify`, `worktrees`, `patterns`, `routing`, `tasks`, `templates`, plus `inspect config --paths`, `init --json`, `inspect`, `wt setup --dry-run`, `inspect diff`, `explain`, `doctor --services`, and `start --dry-run` across `43` estimated CLI invocations (`127` total tool calls).
- **runtree Error Codes Hit & Recovery:**
  - `CONFIG_INVALID` / draft validation errors on `inspect --text` (step 138, exit `2`) and `wt setup --dry-run --text` (step 139, exit `2`) — Fixed in 1 edit cycle.
  - `inspect diff` CLI quoting error (step 146, exit `2`) — Passed quoted multi-pair strings instead of separate tokens; fixed on next call (step 150).
  - `VERIFY_FAILED` (step 155, exit `6`) — `database=e2e` TCP readiness passed via Docker proxy before `initdb` finished; switched readiness to `docker exec ... pg_isready -h 127.0.0.1` and re-verified green in 1 step.

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- **Explicit Selection Tested:** Setup Agent tested `ml=docker`, `database=docker redis=docker ml=docker` (`3/3`), and `database=e2e redis=docker` (`2/2`) live in Turn 1; `server=local` and `web=local` were never tested live.
- **Preset Tested:** `dev` (`defaultPreset`: `database=docker`, `ml=docker`, `redis=docker`, `server=local`, `web=local`) in Gate 2; `no-ml` (`database=docker`, `redis=docker`, `server=local`, `web=local`) as a diagnostic.
- **Main and linked checks:** Stopped Setup Agent's daemon before Gate 2 (`running: false`).
  - `main` (`id: 04a238f3c32d`, `dev`): cold start ran for `136.4133s` before failing with `TASK_TIMEOUT` (`exitCode: 6`, `Task "native-node-build" timed out after 120000ms` while compiling `@immich/native-core` Rust dependencies including `pic-scale`). No containers or services launched (`activeDeploymentCount: 0`, `daemonRunning: false`). Post-failure `verify --json` failed `6/6` (`VERIFY_FAILED`), again dispatching unresolved placeholder URLs (`http://127.0.0.1:<server-port>/api/server/ping`, `<ml-port>`, `<web-port>`) and reporting `failed during dns: invalid URL: invalid port number`.
  - Independent oracle on `main` (`independent_oracle_main: false`): `/api/server/ping`, `/api/server/version`, web UI, and ML `/ping` could not be probed because `dev` failed during `prepare`.
  - Gate 3 (`eval-wt-2`): skipped (`concurrent_second_worktree: null`, `second_worktree_start: null`) because `main` never started.
- **Other workflows:**
  - `no-ml` preset (`id: a2730831c84f`, diagnostic): also failed with `TASK_TIMEOUT` (`exitCode: 6`) on `native-node-build` after `120000ms` (even with warm Cargo artifacts, reaching `Compiling native_core_node v0.1.0` before timeout).
  - `database=docker redis=docker ml=docker` and `database=e2e redis=docker` were verified live by Setup Agent in Turn 1; `server=api`/`e2e`/`prod`/`demo`, `microservices=local`, `web=preview`, `ml=local`, `auth=local`, `docs`, and `email` were preview-only.
- **Optional scenario and teardown:** Standard scenario. `stop --all --json` and `daemon status --json` confirmed `running: false` and `activeDeploymentCount: 0`. Verified via `docker ps -a`, `docker volume ls`, `ps`, and `ss -tulpn`: zero surviving containers, volumes, PIDs, or listeners. Post-stop Git audit confirmed `HEAD` remained `5b14411764a781db201da9f6ae9752f7809ae50e`, zero tracked diffs, and `?? runtree.yaml` only. Removed clone and `RUNTREE_HOME` cleanly.
- **Isolation & Sharing Observations:** `redis=docker` and `ml=docker` used per-run container names (`rt-immich-redis-{{ run.id }}`, `rt-immich-ml-{{ run.id }}`) and dynamic loopback ports; however `database=docker` fixed port `5432` and un-namespaced container/volume names (`rt-immich-pg-app`, `rt-immich-pg-data`, ignoring `COMPOSE_PROJECT_NAME`), `ml=docker` used un-namespaced `rt-immich-ml-cache`, and `server=local` omitted per-run/worktree upload path (`IMMICH_MEDIA_LOCATION` / `UPLOAD_LOCATION`) and DB isolation.

## 4. Qualitative Rubric

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Capability Decomposition | 2 | Cleanly decomposed 9 services (`database`, `redis`, `ml`, `server`, `microservices`, `web`, `auth`, `docs`, `email`), `stack: app | e2e` context, `compatibleWith: {server: [api]}` for split workers, optional `ml` wiring, and requested `dev`/`no-ml` presets. |
| 2 | Non-Invasive Env & Endpoint Wiring | 1 | Zero tracked edits and clean dynamic ports for `server`, `web`, `redis`, `ml`, and metrics ports, but wrote unexpanded shell defaults (`'${DB_USERNAME:-postgres}'`, `'${DB_DATABASE_NAME:-immich}'`) into static YAML `env:` blocks and omitted `DB_PASSWORD` and upload path overrides. |
| 3 | Worktree & State Isolation | 1 | Per-run container names and dynamic ports on `redis`/`ml` plus `worktree.copy` for `.env` files, but fixed `database=docker` to port `5432` with un-namespaced container/volume names (`rt-immich-pg-app`/`rt-immich-pg-data`), shared `DB_DATABASE_NAME`, and no per-worktree/run upload root isolation. |
| 4 | Idempotent Lifecycle Tasks & Checks | 0 | Omitted `timeout:` on `native-node-build` (Rust napi cold build), causing immediate `TASK_TIMEOUT` at `120s` on both `dev` and `no-ml`; omitted a `watch` SDK generation task; all 11 `prepare` tasks use availability-only checks. |
| 5 | Readiness & Verification Depth | 1 | Good probes for Postgres (`pg_isready`/`SELECT 1`), Valkey (`PING`/`valkey-cli`), ML (`/ping`), and server (`/api/server/ping`, `/api/server/version`), but `web` only asserts the noscript banner and app services were never verified live. |
| 6 | Docs & Diagnostic Efficiency | 1 | Proactive docs consultation and clean 1-step recovery from draft/quoting/Postgres-initdb errors (`4` errors in `43` calls), but skipped live verification of `server`/`web` across both turns, missing `TASK_TIMEOUT` and `${...}` env syntax errors. |

## 5. runtree Product Gaps & Improvement Ideas

- **`[worktree-or-lifecycle]` Default `2m` task timeout surprises native/Rust/Elixir cold builds:** Cold `prepare` builds (here Immich's `@immich/native-core` Rust crate; earlier Plausible's Elixir compile) routinely exceed `120s`. `runtree docs --section tasks` and `TASK_TIMEOUT` error hints should explicitly mention the default `2m` timeout and show `timeout: 10m` for compilation tasks.
- **`[diagnostic-hint]` Unexpanded `${VAR:-default}` syntax in YAML `env:` values:** The Setup Agent wrote `DB_USERNAME: '${DB_USERNAME:-postgres}'` in `services.server.environments.local.env`, expecting shell-style fallback expansion inside YAML `env:` maps. Emitting a static `inspect`/`doctor` warning when `env:` values contain `${...:-...}` shell syntax would catch this class of silent misconfiguration before launch.
- **`[diagnostic-hint]` Post-failure `verify` dispatches unresolved placeholder URLs (recurring Review 002/003):** After `dev` failed during `prepare` with zero running services, `verify --json` still dispatched probes to `http://127.0.0.1:<server-port>/api/server/ping` and `<ml-port>` / `<web-port>`, reporting DNS/invalid-port errors.
- **`[docs-or-prompt]` Preview-only handoff hides fatal runtime errors:** Across Mastodon, Polar, and Immich, the Setup Agent skipped live verification of app services whenever `node_modules`/gems/Rust addons were not pre-installed, despite authoring `prepare` tasks to install them. Prompting the agent to test its own `prepare` + primary app launch live in Turn 1 would catch build timeouts and env bugs immediately.
- **`[ecosystem-quirk]` Untrusted repo `mise.toml` blocks `mise`-shimmed `node`/`pnpm`:** On hosts using `mise` for Node/pnpm shims, repositories shipping their own `mise.toml` (like Immich) reject shimmed commands until `mise trust` is run.

## 6. Authored `runtree.yaml`

Prerequisites for replay: Node.js `>= 24`, `pnpm@12.26.0`, Rust toolchain (for `@immich/native-core`), Python `3.12` + `uv` (for optional `ml=local`), and Docker with `ghcr.io/immich-app/postgres:19-vectorchord1.5.0-upgrade`, `docker.io/valkey/valkey:9@sha256:1789cb99...`, and `ghcr.io/immich-app/immich-machine-learning:release`. Marked `replayable: false` because both `dev` and `no-ml` fail Gate 2 with `TASK_TIMEOUT` (`120s`) in `native-node-build`.

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: immich
defaultPreset: dev
presets:
  dev:
    database: docker
    redis: docker
    ml: docker
    server: local
    web: local
  no-ml:
    database: docker
    redis: docker
    server: local
    web: local
routing:
  mode: direct
  host: 127.0.0.1
worktree:
  copy:
    - docker/.env
    - server/.env
    - web/.env
    - machine-learning/.env
    - e2e/.env
contexts:
  stack:
    app: {}
    e2e: {}
tasks:
  sdk-build:
    scope: worktree
    check: test -f packages/sdk/build/index.js
    command: pnpm --filter @immich/sdk install --frozen-lockfile && pnpm --filter @immich/sdk build
  plugin-sdk-build:
    scope: worktree
    check: test -f packages/plugin-sdk/dist/index.js
    command: pnpm --filter @immich/sdk --filter @immich/plugin-sdk install --frozen-lockfile && pnpm --filter @immich/sdk --filter @immich/plugin-sdk build
  native-node-build:
    scope: worktree
    check: test -f native/crates/native_core_node/dist/index.js
    command: pnpm --filter @immich/native-core install --frozen-lockfile && pnpm --filter @immich/native-core build
  server-deps:
    scope: worktree
    check: test -d server/node_modules
    command: pnpm install --filter immich --frozen-lockfile
  server-build:
    scope: worktree
    check: test -f server/dist/main.js
    command: pnpm --filter immich build
  web-deps:
    scope: worktree
    check: test -d web/node_modules
    command: pnpm install --filter immich-web --frozen-lockfile
  web-build:
    scope: worktree
    check: test -f web/build/index.html
    command: pnpm --filter immich-web build
  ml-deps:
    scope: worktree
    dir: machine-learning
    check: test -d .venv
    command: uv sync --locked --extra cpu
  docs-deps:
    scope: worktree
    check: test -d docs/node_modules
    command: pnpm install --filter documentation --frozen-lockfile
  docs-build:
    scope: worktree
    check: test -f docs/build/index.html
    command: pnpm --filter documentation build
  auth-deps:
    scope: worktree
    check: test -d packages/e2e-auth-server/node_modules
    command: pnpm install --filter @immich/e2e-auth-server --frozen-lockfile
services:
  database:
    environments:
      docker:
        scope: repository
        bind: {stack: app}
        envFiles: [docker/.env]
        command: docker run --rm --name rt-immich-pg-app -p 127.0.0.1:{{ ports.pg }}:5432 -e POSTGRES_USER=${DB_USERNAME:-postgres} -e POSTGRES_PASSWORD=${DB_PASSWORD:-postgres} -e POSTGRES_DB=${DB_DATABASE_NAME:-immich} -e POSTGRES_INITDB_ARGS=--data-checksums -e IGNORE_DATABASE_FSTYPE=true -v rt-immich-pg-data:/var/lib/postgresql/data --shm-size=128m ghcr.io/immich-app/postgres:19-vectorchord1.5.0-upgrade
        ports: {pg: 5432}
        reuseExternal: {port: 5432}
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            hint: Start the Docker daemon before running database=docker.
        ready:
          command: docker exec rt-immich-pg-app pg_isready -h 127.0.0.1 -U "${DB_USERNAME:-postgres}" -d "${DB_DATABASE_NAME:-immich}"
          timeout: 60s
        verify:
          ready:
            command: docker exec -e PGPASSWORD="${DB_PASSWORD:-postgres}" rt-immich-pg-app psql -h 127.0.0.1 -U "${DB_USERNAME:-postgres}" -d "${DB_DATABASE_NAME:-immich}" -tAc "SELECT 1" | grep -qx 1
      e2e:
        scope: repository
        bind: {stack: e2e}
        command: docker run --rm --name rt-immich-pg-e2e -p 127.0.0.1:{{ ports.pg }}:5432 -e POSTGRES_USER=postgres -e POSTGRES_PASSWORD=postgres -e POSTGRES_DB=immich --shm-size=128m ghcr.io/immich-app/postgres:19-vectorchord1.5.0@sha256:863f1c5e9c787db7f8f3e3317eec2207d64d56e4798ef66b5cc7462f11e5cef4 -c fsync=off -c shared_preload_libraries=vchord.so
        ports: {pg: 5435}
        reuseExternal: {port: 5435}
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            hint: Start the Docker daemon before running database=e2e.
        ready:
          command: docker exec rt-immich-pg-e2e pg_isready -h 127.0.0.1 -U postgres -d immich
          timeout: 60s
        verify:
          ready:
            command: docker exec -e PGPASSWORD=postgres rt-immich-pg-e2e psql -h 127.0.0.1 -U postgres -d immich -tAc "SELECT 1" | grep -qx 1
  redis:
    environments:
      docker:
        command: docker run --rm --name rt-immich-redis-{{ run.id }} -p 127.0.0.1:{{ ports.redis }}:6379 docker.io/valkey/valkey:9@sha256:1789cb9924bde095461d6d1f4543deefa5929aaff7808a86f4b8f0f275a60b91
        ports: [redis]
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            hint: Start the Docker daemon before running redis=docker.
        ready:
          tcp: 127.0.0.1:{{ ports.redis }}
          tcpSend: "PING\r\n"
          tcpExpect: "+PONG"
          timeout: 30s
        verify:
          ping:
            command: docker exec rt-immich-redis-{{ run.id }} valkey-cli ping | grep -q PONG
  ml:
    environments:
      docker:
        command: docker run --rm --name rt-immich-ml-{{ run.id }} -p 127.0.0.1:{{ port }}:3003 -e IMMICH_HOST=0.0.0.0 -e IMMICH_PORT=3003 -v rt-immich-ml-cache:/cache ghcr.io/immich-app/immich-machine-learning:release
        route: true
        exports:
          enabled: 'true'
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            hint: Start the Docker daemon before running ml=docker.
        ready:
          http: '{{ origin }}/ping'
          status: 200
          bodyContains: pong
          timeout: 60s
        verify:
          ping:
            http: '{{ origin }}/ping'
            status: 200
            bodyContains: pong
      local:
        dir: machine-learning
        command: uv run python -m immich_ml
        route: {portVar: IMMICH_PORT, hostVar: IMMICH_HOST}
        prepare: [ml-deps]
        envFiles: [machine-learning/.env]
        env:
          DEVICE: cpu
        exports:
          enabled: 'true'
        prerequisites:
          uv:
            command: command -v uv >/dev/null 2>&1
            hint: Install uv (https://docs.astral.sh/uv/) before running ml=local.
        ready:
          http: '{{ origin }}/ping'
          status: 200
          bodyContains: pong
          timeout: 60s
        verify:
          ping:
            http: '{{ origin }}/ping'
            status: 200
            bodyContains: pong
  server:
    environments:
      local: &server_base
        dir: server
        command: pnpm exec nest start --watch
        route: {portVar: IMMICH_PORT, hostVar: IMMICH_HOST}
        ports: [apiMetrics, msMetrics]
        bind: {stack: app}
        prepare: [server-deps, plugin-sdk-build, native-node-build]
        dependsOn: [database, redis]
        envFiles: [docker/.env]
        env:
          IMMICH_ENV: development
          DB_HOSTNAME: 127.0.0.1
          DB_PORT: '{{ services.database.ports.pg }}'
          DB_USERNAME: '${DB_USERNAME:-postgres}'
          DB_DATABASE_NAME: '${DB_DATABASE_NAME:-immich}'
          REDIS_HOSTNAME: 127.0.0.1
          REDIS_PORT: '{{ services.redis.ports.redis }}'
          IMMICH_API_METRICS_PORT: '{{ ports.apiMetrics }}'
          IMMICH_MICROSERVICES_METRICS_PORT: '{{ ports.msMetrics }}'
          IMMICH_IGNORE_MOUNT_CHECK_ERRORS: 'true'
          IMMICH_CONFIG_MACHINE_LEARNING_ENABLED: "{{ services.ml?.exports.enabled ?? 'false' }}"
          IMMICH_CONFIG_MACHINE_LEARNING_URLS: '{{ services.ml?.origin ?? null }}'
        ready:
          http: '{{ origin }}/api/server/ping'
          status: 200
          json: {res: pong}
          timeout: 120s
        verify:
          ping:
            http: '{{ origin }}/api/server/ping'
            status: 200
            json: {res: pong}
          version:
            http: '{{ origin }}/api/server/version'
            status: 200
            json:
              major: {$exists: true}
      api:
        <<: *server_base
        command: node dist/main.js
        ports: [apiMetrics]
        prepare: [server-deps, plugin-sdk-build, native-node-build, server-build]
        env:
          IMMICH_ENV: development
          IMMICH_WORKERS_INCLUDE: api
          DB_HOSTNAME: 127.0.0.1
          DB_PORT: '{{ services.database.ports.pg }}'
          DB_USERNAME: '${DB_USERNAME:-postgres}'
          DB_DATABASE_NAME: '${DB_DATABASE_NAME:-immich}'
          REDIS_HOSTNAME: 127.0.0.1
          REDIS_PORT: '{{ services.redis.ports.redis }}'
          IMMICH_API_METRICS_PORT: '{{ ports.apiMetrics }}'
          IMMICH_IGNORE_MOUNT_CHECK_ERRORS: 'true'
          IMMICH_CONFIG_MACHINE_LEARNING_ENABLED: "{{ services.ml?.exports.enabled ?? 'false' }}"
          IMMICH_CONFIG_MACHINE_LEARNING_URLS: '{{ services.ml?.origin ?? null }}'
      e2e:
        <<: *server_base
        command: node dist/main.js
        bind: {stack: e2e}
        route: {appPort: 2285, portVar: IMMICH_PORT, hostVar: IMMICH_HOST}
        prepare: [server-deps, plugin-sdk-build, native-node-build, server-build]
        envFiles: [e2e/.env]
        env:
          IMMICH_ENV: testing
          IMMICH_WORKERS_INCLUDE: api,microservices
          DB_HOSTNAME: 127.0.0.1
          DB_PORT: '{{ services.database.ports.pg }}'
          DB_USERNAME: postgres
          DB_DATABASE_NAME: immich
          REDIS_HOSTNAME: 127.0.0.1
          REDIS_PORT: '{{ services.redis.ports.redis }}'
          IMMICH_API_METRICS_PORT: '{{ ports.apiMetrics }}'
          IMMICH_MICROSERVICES_METRICS_PORT: '{{ ports.msMetrics }}'
          IMMICH_TELEMETRY_INCLUDE: all
          IMMICH_CONFIG_MACHINE_LEARNING_ENABLED: 'false'
          IMMICH_IGNORE_MOUNT_CHECK_ERRORS: 'true'
      prod:
        <<: *server_base
        command: node dist/main.js
        prepare: [server-deps, plugin-sdk-build, native-node-build, server-build]
        env:
          IMMICH_ENV: production
          DB_HOSTNAME: 127.0.0.1
          DB_PORT: '{{ services.database.ports.pg }}'
          DB_USERNAME: '${DB_USERNAME:-postgres}'
          DB_DATABASE_NAME: '${DB_DATABASE_NAME:-immich}'
          REDIS_HOSTNAME: 127.0.0.1
          REDIS_PORT: '{{ services.redis.ports.redis }}'
          IMMICH_API_METRICS_PORT: '{{ ports.apiMetrics }}'
          IMMICH_MICROSERVICES_METRICS_PORT: '{{ ports.msMetrics }}'
          IMMICH_IGNORE_MOUNT_CHECK_ERRORS: 'true'
          IMMICH_CONFIG_MACHINE_LEARNING_ENABLED: "{{ services.ml?.exports.enabled ?? 'false' }}"
          IMMICH_CONFIG_MACHINE_LEARNING_URLS: '{{ services.ml?.origin ?? null }}'
      demo:
        url: https://demo.immich.app
        bind: {stack: null}
  microservices:
    environments:
      local:
        dir: server
        command: node dist/main.js
        ports: [metrics]
        bind: {stack: app}
        requires: [server]
        compatibleWith: {server: [api]}
        dependsOn: [database, redis]
        prepare: [server-deps, plugin-sdk-build, native-node-build, server-build]
        envFiles: [docker/.env]
        env:
          IMMICH_ENV: development
          IMMICH_WORKERS_INCLUDE: microservices
          DB_HOSTNAME: 127.0.0.1
          DB_PORT: '{{ services.database.ports.pg }}'
          DB_USERNAME: '${DB_USERNAME:-postgres}'
          DB_DATABASE_NAME: '${DB_DATABASE_NAME:-immich}'
          REDIS_HOSTNAME: 127.0.0.1
          REDIS_PORT: '{{ services.redis.ports.redis }}'
          IMMICH_TELEMETRY_INCLUDE: all
          IMMICH_MICROSERVICES_METRICS_PORT: '{{ ports.metrics }}'
          IMMICH_IGNORE_MOUNT_CHECK_ERRORS: 'true'
          IMMICH_CONFIG_MACHINE_LEARNING_ENABLED: "{{ services.ml?.exports.enabled ?? 'false' }}"
          IMMICH_CONFIG_MACHINE_LEARNING_URLS: '{{ services.ml?.origin ?? null }}'
        ready:
          http: http://127.0.0.1:{{ ports.metrics }}/metrics
          status: 200
          timeout: 120s
  web:
    environments:
      local: &web_base
        dir: web
        command: pnpm exec vite dev --host 127.0.0.1 --port {{ port }}
        route: true
        prepare: [web-deps, sdk-build]
        envFiles: [web/.env]
        env:
          IMMICH_SERVER_URL: '{{ services.server.origin }}'
        ready:
          http: '{{ origin }}/'
          status: 200
          timeout: 90s
        verify:
          home:
            http: '{{ origin }}/'
            status: 200
            bodyContains: To use Immich, you must enable JavaScript
      preview:
        <<: *web_base
        command: pnpm exec vite preview --host 127.0.0.1 --port {{ port }}
        prepare: [web-deps, sdk-build, web-build]
  auth:
    environments:
      local:
        dir: packages/e2e-auth-server
        command: pnpm run start
        route: {appPort: 2286}
        prepare: [auth-deps]
        ready:
          http: '{{ origin }}/.well-known/openid-configuration'
          status: 200
          json:
            issuer: http://0.0.0.0:2286
          timeout: 60s
        verify:
          discovery:
            http: '{{ origin }}/.well-known/openid-configuration'
            status: 200
            json:
              issuer: http://0.0.0.0:2286
              authorization_endpoint: {$nonEmpty: true}
  docs:
    environments:
      local: &docs_base
        dir: docs
        command: pnpm exec docusaurus start --host 127.0.0.1 --port {{ port }} --no-open
        route: true
        prepare: [docs-deps]
        ready:
          http: '{{ origin }}/'
          status: 200
          timeout: 90s
        verify:
          home:
            http: '{{ origin }}/'
            status: 200
            bodyContains: Immich
      preview:
        <<: *docs_base
        command: pnpm exec docusaurus serve --host 127.0.0.1 --port {{ port }} --no-open
        prepare: [docs-deps, docs-build]
  email:
    environments:
      local:
        dir: server
        command: pnpm exec email dev -p {{ port }} --dir src/emails
        route: true
        prepare: [server-deps]
        ready:
          http: '{{ origin }}/'
          status: 200
          timeout: 60s
```
