---
protocol_version: 1
protocol_commit: 8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913
trial_id: "9d87782e"
date: "2026-12-25"
project: "immich"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: "2026-12-24_immich_antigravity-gemini-helium-high-d136ef9c.md"
baseline_runtree_commit: "4aad9050bcf03f08eb245d1edf741e80dc99aee9"
repo_url: "https://github.com/immich-app/immich"
repo_commit: "5b14411764a781db201da9f6ae9752f7809ae50e"
repo_license: "AGPL-3.0-only"

runtree_version: "0.1.0-alpha.3"
runtree_commit: "8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913"
runtree_dirty: false
binary_sha256: "23bd84262b3a534d96774a1ea82989e5a274e77b3879dfbd585e1263cd89291e"
config_sha256: "e048f50c080dee77ebe899d0e4f150b91d96db658265afb9cd22262573390e18"
replayable: false
preset: "dev"
selections: {"database": "dev", "ml": "docker", "redis": "docker", "server": "local", "web": "local"}

agent_harness: antigravity
model: gemini-helium-high
thinking_level: high
os_arch: "Ubuntu 24.04.5 LTS, Linux 6.18.65 x86_64"
execution:
  location: cloud
  provider: antigravity-remote-agents
  cpu_count: 4
  memory_gb: 15.64
  disk_free_gb: 36.0
  docker_available: true
  cache_state: mixed
  sandbox: antigravity-remote-turbo-agy-dangerously-skip-permissions

outcome: "fail"
assessment:
  judge_model: antigravity-remote-coordinator
  comparable: true
  blocker_category: null
  first_failed_gate: 4
  scenario_passed: null
gap_categories: ["runtime-lifecycle"]
rubric_score: 12
rubric_scores:
  capability_decomposition: 2
  env_and_endpoints: 2
  worktree_isolation: 2
  lifecycle: 2
  verification: 2
  diagnostics: 2

timings_sec:
  turn1_setup: 586.3178
  turn2_presets: 57.5966
  total_agent_setup: 643.9144
  cold_start: 19.0743
  second_worktree_start: 339.2042

tokens:
  input: 229004
  cache_read: 6218940
  output: 39037
  thinking: 21100
  total: 268041

activity:
  agent_turns: 2
  total_tool_calls: 115
  runtree_cli_calls: 67
  runtree_cli_errors: 2

verification:
  main_configured: 10
  main_passed: 10
  linked_configured: 10
  linked_passed: 10
gates:
  context_uncontaminated: true
  zero_app_source_diff: true
  schema_valid: true
  configuration_safe: true
  main_cold_start_and_verify: true
  independent_oracle_main: true
  concurrent_second_worktree: true
  clean_teardown: false
---

# Eval Report: `immich` — `fresh` · `9d87782e`

## 1. Executive Summary & Gate Funnel

- **Overall outcome and first failed assertion:** **Fail at Gate 4, 3/4 gates (`12/12` rubric).** First failed gate: **Gate 4 (`clean_teardown: false`)**. Gates 1, 2, AND 3 all passed cleanly (`cold_start: 19.0743s`, `second_worktree_start: 339.2042s`, 6 isolated Docker containers across `main` and `eval-wt-2`, `10/10` verify on both checkouts simultaneously, distinct `.scratch/runtree-{ run.id }/library` upload roots, live ML `/ping`, SvelteKit UI rendering cleanly in simultaneous Chromium tabs with `0` console errors, and `no-ml` preset verified). Gate 4 failed strictly due to `runtree`'s own P0 `wt rm --force` `SIGKILL` bug (4th independent reproduction alongside `kafbat` `8fe767b6`, `langfuse` `556b2c1e`, and `librechat` `55787c36`): `main`'s 3 containers (`rt-main-5ab78b14ef01-{ml,postgres,redis}`) stopped 100% cleanly on `runtree stop --all`, while `eval-wt-2`'s identical 3 containers (`rt-eval-wt-2-9a0995659fe8-{ml,postgres,redis}`) survived `runtree wt rm eval-wt-2 --force` because `--force` sent `SIGKILL` and bypassed their `trap` cleanup handlers.
- **Inputs:** Fresh pinned `immich` (`5b14411764a781db201da9f6ae9752f7809ae50e`, `AGPL-3.0-only`), standard scenario, clean release `runtree 0.1.0-alpha.3` (`8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913`, `runtree_dirty: false`). Host bootstrapped with `mise trust`, Node `v24.24.0`, Corepack `pnpm@12.26.0`, Rust `1.100.0`, `uv 0.13.9`, and Docker `29.10.0` (pre-pulled VectorChord Postgres, Valkey 9, and `immich-machine-learning:release`). 30m Turn 1 / 20m Turn 2 budgets.
- **Replay fixture:** None (`fresh` mode).
- **Comparison baseline:** `2026-12-24_immich_antigravity-gemini-helium-high-d136ef9c.md` on `4aad9050bcf03f08eb245d1edf741e80dc99aee9` (matched pinned SHA, harness, model, host class, and developer prompts). Versus `d136ef9c`:
  - **Setup time dropped `-16.8%`** (`773.6741s` -> `643.9144s`), **cold start dropped `-25.2%`** (`25.5137s` -> `19.0743s`), and **total tokens dropped `-3.4%`** (`277,379` -> `268,041`), with only `2` CLI errors (`0` in Turn 2).
  - Outcome shifted from `pass` (`4/4`) to `fail` at Gate 4 (`3/4`, `12/12` rubric) solely because `d136ef9c` included a `worktree.preRemove` Docker cleanup hook that masked `wt rm --force`'s `SIGKILL`, whereas `9d87782e` relied on standard shell `trap` cleanup inside `scope: run` Docker wrappers (which succeeded 100% on `main` via `runtree stop --all`).
- **What Worked Smoothly:**
  - Top-level `x-*` anchors (`x-docker-prereq`, `x-server-local-verify`, `x-web-verify`) worked cleanly with zero `CONFIG_UNKNOWN_FIELD` errors.
  - Per-run isolated `IMMICH_MEDIA_LOCATION: "{ worktree.path }/.scratch/runtree-{ run.id }/library"` (inside gitignored `.scratch`) kept `git status` spotless across both checkouts.
  - Clean `15m` timeout on `server-deps` covering `mise //native:node:build`, dynamic `127.0.0.1` ports across all 5 services, and clean `no-ml` toggle verified live (`smartSearch/facialRecognition/duplicateDetection/ocr: false`).
- **Primary Friction / Blockers:** `runtree wt rm eval-wt-2 --force` bypassed `eval-wt-2`'s Docker wrapper `trap` via `SIGKILL`, leaving `rt-eval-wt-2-9a0995659fe8-{ml,postgres,redis}` running.

## 2. Timings, Token Usage & runtree CLI Trajectory

- **Evidence:** Harness `Antigravity CLI (agy 1.6.1)` pinned explicitly to `--model gemini-helium-high` (`thinking_level: high`; High is Gemini Helium's default). Audited Turn 1 and Turn 2 `stream-json` NDJSON logs via `audit_agy.py`: `auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `models: ["gemini-helium-high", "gemini-helium-high"]`, `statuses: ["SUCCESS", "SUCCESS"]`, `init.cwd` matched the trial clone, and `<home>/.gemini` had no `runtree` rules or skills. Token counters come from Turn 2's cumulative `result.usage` on `--conversation` resume, verified against disjoint `DONE` `step_update` sums (Turn 1: `input=206,883`, `output=36,851`, `thinking=20,380`, `cache_read=4,903,259`, `total=243,734`; Turn 2: `input=22,121`, `output=2,186`, `thinking=720`, `cache_read=1,315,681`, `total=24,307`; cumulative `total=268,041`). Wall-clock timings: Turn 1 `586.3178s`, Turn 2 `57.5966s`, total `643.9144s`.
- **Docs & Schema Queries Run by Agent:** Executed `115` total tool calls and `67` estimated `runtree` CLI invocations across Turn 1 and Turn 2.
- **runtree Error Codes Hit & Recovery:**
  - `TASK_VALIDATION_FAILED` (step 111, exit `7`, count: `1`) — `web-deps` check required `web/.svelte-kit/generated`; tightened task command/check immediately.
  - `TEMPLATE_NOT_SUPPORTED` (step 133, exit `2`, count: `1`) — Attempted template interpolation inside `beforeStart`; moved `mkdir -p` into `command:` cleanly.
  - **Turn 2 (`4` tool steps): `0` CLI errors.**

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- **Explicit Selection & Presets Tested:** Setup Agent live-verified explicit selections in Turn 1 (zero early presets) and both `dev` (`defaultPreset`: `database=dev`, `redis=docker`, `ml=docker`, `server=local`, `web=local`, `10/10`) and `no-ml` (`database=dev`, `redis=docker`, `server=local`, `web=local`, `8/8`) in Turn 2. Coordinator confirmed `explain --json` (`dev`) and `explain -p no-ml --json` (`no-ml`) passed with `warnings: null`.
- **Gate 1 (Source & Config Safety):** Passed. `git status --porcelain --untracked-files=all` showed only `?? runtree.yaml`; `git diff` empty; `HEAD` `5b14411764a781db201da9f6ae9752f7809ae50e`. Strict `127.0.0.1` binds across all containers and host services; `.scratch/runtree-{ run.id }/library` gitignored; `secrets:` declared for DB/Redis passwords.
- **Gate 2 (Main Cold Start & Independent Oracle):** Passed (`cold_start: 19.0743s` after full `stop --all` and `daemon stop`).
  - Deployment `5ab78b14ef01` started `rt-main-5ab78b14ef01-postgres` (`127.0.0.1:5044`), `redis` (`5045`), `ml` (`http://127.0.0.1:5041`), `server` (`http://127.0.0.1:5042`), and `web` (`http://127.0.0.1:5043`).
  - After 5s, `runtree verify --json` passed `10/10` (`database.vectorchord`, `redis.ping`, `ml.ping`, `ml.root`, `server.ping`, `server.version`, `server.config`, `web.html`, `web.api-proxy`, `web.version-proxy`).
  - Independent oracle on `main`: `/api/server/ping` `{"res":"pong"}`, `/api/server/version` `4.0.0` (direct & via web proxy), `/api/server/features` `smartSearch/facialRecognition/duplicateDetection/ocr: true`, ML `/ping` `pong` + `/` `{"message":"Immich ML"}`, web `/` `HTTP 200`, upload dir `.scratch/runtree-5ab78b14ef01/library` created.
- **Gate 3 (Concurrent Linked Worktree `eval-wt-2`):** Passed (`second_worktree_start: 339.2042s` with `main` running continuously).
  - Deployment `9a0995659fe8` built `@immich/sdk`, `@immich/plugin-sdk`, `@immich/native-core`, and NestJS inside `eval-wt-2` and started 3 distinct Docker containers (`rt-eval-wt-2-9a0995659fe8-postgres` `:5049`, `redis` `:5050`, `ml` `http://127.0.0.1:5046`) plus `server` (`http://127.0.0.1:5047`) and `web` (`http://127.0.0.1:5048`).
  - Simultaneous `runtree verify --json` passed `10/10` on `main` AND `10/10` on `eval-wt-2`.
  - Simultaneous independent oracle confirmed `/api/server/ping`, `/api/server/version` (via web proxy), ML `/ping`, web `/` `HTTP 200`, and distinct upload roots (`main/.scratch/runtree-5ab78b14ef01/library` vs `eval-wt-2/.scratch/runtree-9a0995659fe8/library`).
  - Simultaneous headless Chromium check across two open tabs (`http://127.0.0.1:5043/` and `http://127.0.0.1:5048/`) confirmed `HTTP 200`, title `Welcome 🎉 - Immich`, heading `Welcome to Immich`, `Getting Started` links targeting each instance's own origin, and `0` console errors.
  - Pre-teardown git hygiene in both `main` and `eval-wt-2`: zero tracked diffs; `eval-wt-2` empty status; `main` only `?? runtree.yaml`.
- **Gate 4 (Clean Teardown):** **Failed (`clean_teardown: false`).**
  - `runtree wt rm eval-wt-2 --force` sent `SIGKILL` (`StopOptions { force: true }`), bypassing `eval-wt-2`'s Docker `trap` handlers and stranding `rt-eval-wt-2-9a0995659fe8-{ml,postgres,redis}` and ports `5046`, `5049`, `5050`.
  - By contrast, `runtree stop --all` + `daemon stop` tore down ALL 3 of `main`'s identically configured containers cleanly (`0` `main` containers left), confirming the leak is strictly `runtree`'s `wt rm --force` `SIGKILL` bug. Orphaned `eval-wt-2` containers and named volumes were removed cleanly during trial cleanup.

## 4. Rubric Breakdown (`12/12`)

- **Capability Decomposition (`2/2`):** Cleanly decomposed `database` (`dev`/`e2e`), `redis`, `ml` (`docker`/`local`), `server` (`local`/`testing`/`demo`), `web` (`local`/`preview`), `docs`, and `email-preview`, with `dev` (`defaultPreset`) and `no-ml` presets matching the request.
- **Env & Endpoints (`2/2`):** Strict `127.0.0.1` dynamic ports across all services, clean conditional ML wiring (`IMMICH_CONFIG_MACHINE_LEARNING_ENABLED`), and `secrets:` redaction.
- **Worktree Isolation (`2/2`):** Complete per-run container, port, and gitignored upload-root isolation (`.scratch/runtree-{ run.id }/library`) verified concurrently.
- **Lifecycle (`2/2`):** Well-configured `15m` build timeout and `trap 'docker rm -f ...' EXIT INT TERM` (verified 100% clean on `main` via `runtree stop --all`; Gate 4 leak was solely `runtree`'s `wt rm --force` `SIGKILL` defect).
- **Verification (`2/2`):** Comprehensive `10/10` verification covering VectorChord `shared_preload_libraries`, Valkey ping, ML `/ping` + `/`, NestJS `/api/server/{ping,version,config}`, and SvelteKit HTML + API proxy.
- **Diagnostics (`2/2`):** Clear `prerequisites`, zero `explain` warnings, thorough Turn 1 handoff ledger, and only `2` CLI errors (`0` in Turn 2).

## 5. Product Findings & Actionable Suggestions

- **P0 Product Bug (4th independent, controlled A/B reproduction alongside `kafbat` `8fe767b6`, `langfuse` `556b2c1e`, and `librechat` `55787c36`):** `runtree wt rm <worktree> --force` forwards Git's `--force` flag into `StopOptions { force: true }` (`SIGKILL`) in `crates/runtree-cli/src/worktree.rs#L440-L448`. Identical `scope: run` Docker wrappers tore down 100% cleanly on `main` (`runtree stop --all`), while all 3 `eval-wt-2` containers survived `runtree wt rm eval-wt-2 --force`.

## 6. Authored `runtree.yaml`

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: immich
defaultPreset: dev

presets:
  dev:
    database: dev
    redis: docker
    ml: docker
    server: local
    web: local
  no-ml:
    database: dev
    redis: docker
    server: local
    web: local

routing:
  mode: direct
  host: 127.0.0.1

prerequisites:
  node:
    command: command -v node
    hint: Install Node.js (pinned in mise.toml) or run `mise install`.
  pnpm:
    command: command -v pnpm
    hint: Install pnpm (pinned in mise.toml) or run `mise install`.

tasks:
  web-deps:
    scope: worktree
    timeout: 10m
    check: test -d web/node_modules/@sveltejs/kit && test -f packages/sdk/build/index.js && test -d web/.svelte-kit/generated
    command: |
      set -e
      pnpm install --filter @immich/sdk --filter immich-web --frozen-lockfile
      pnpm --filter @immich/sdk build

  web-build:
    scope: worktree
    timeout: 10m
    check: test -f web/build/index.html
    command: |
      set -e
      pnpm --filter immich-web build

  server-install:
    scope: worktree
    timeout: 10m
    check: test -d server/node_modules/@nestjs/core
    command: pnpm install --filter immich --frozen-lockfile

  server-deps:
    scope: worktree
    timeout: 15m
    check: test -d server/node_modules/@nestjs/core && test -f packages/sdk/build/index.js && test -f packages/plugin-sdk/dist/index.js && test -f native/crates/native_core_node/dist/index.js && test -f server/dist/main.js
    command: |
      set -e
      pnpm install --filter @immich/sdk --filter @immich/plugin-sdk --filter @immich/native-core --filter immich --frozen-lockfile
      pnpm --filter @immich/sdk build
      pnpm --filter @immich/plugin-sdk build
      mise //native:node:build
      pnpm --filter immich build

  ml-deps:
    dir: machine-learning
    scope: worktree
    timeout: 15m
    check: test -x .venv/bin/python && .venv/bin/python -c "import fastapi, gunicorn, onnxruntime"
    command: uv sync --locked --extra cpu

  docs-deps:
    scope: worktree
    timeout: 10m
    check: test -d docs/node_modules/@docusaurus/core
    command: pnpm install --filter documentation --frozen-lockfile

  docs-build:
    scope: worktree
    timeout: 10m
    check: test -f docs/build/index.html
    command: |
      set -e
      pnpm --filter documentation build

x-docker-prereq: &docker_prereq
  docker:
    command: command -v docker && docker info >/dev/null 2>&1
    hint: Install and start the Docker daemon.

x-server-local-verify: &server_local_verify
  ping:
    http: "{{ origin }}/api/server/ping"
    json:
      res: pong
  version:
    http: "{{ origin }}/api/server/version"
    json:
      major:
        "$exists": true
  config:
    http: "{{ origin }}/api/server/config"
    json:
      isInitialized:
        "$exists": true

x-web-verify: &web_verify
  html:
    http: "{{ origin }}/"
    status: 200
    bodyContains:
      - "immich"
  api-proxy:
    http: "{{ origin }}/api/server/ping"
    json:
      res: pong
  version-proxy:
    http: "{{ origin }}/api/server/version"
    json:
      major:
        "$exists": true

services:
  database:
    environments:
      dev:
        prerequisites: *docker_prereq
        ports: [db]
        secrets: [DB_PASSWORD, POSTGRES_PASSWORD, password]
        env:
          POSTGRES_USER: postgres
          POSTGRES_DB: immich
          POSTGRES_PASSWORD: "${DB_PASSWORD:-postgres}"
          POSTGRES_INITDB_ARGS: "--data-checksums"
          IGNORE_DATABASE_FSTYPE: "true"
        exports:
          username: postgres
          database: immich
          password: "${DB_PASSWORD:-postgres}"
        command: |
          NAME="rt-{{ worktree.slug }}-{{ run.id }}-postgres"
          VOLUME="rt-{{ worktree.dbSlug }}-{{ run.id }}-pgdata"
          trap 'docker rm -f "$NAME" >/dev/null 2>&1 || true' EXIT INT TERM
          docker rm -f "$NAME" >/dev/null 2>&1 || true
          docker run --rm --name "$NAME" \
            --shm-size=128mb \
            -p "127.0.0.1:{{ ports.db }}:5432" \
            -e POSTGRES_USER -e POSTGRES_DB -e POSTGRES_PASSWORD \
            -e POSTGRES_INITDB_ARGS -e IGNORE_DATABASE_FSTYPE \
            -v "$VOLUME:/var/lib/postgresql/data" \
            ghcr.io/immich-app/postgres:19-vectorchord1.5.0-upgrade &
          PID=$!
          wait "$PID"
        ready:
          command: docker exec "rt-{{ worktree.slug }}-{{ run.id }}-postgres" pg_isready -U postgres -d immich
          timeout: 90s
        verify:
          vectorchord:
            command: docker exec "rt-{{ worktree.slug }}-{{ run.id }}-postgres" psql -U postgres -d immich -tAc "SHOW shared_preload_libraries" | grep -q vchord

      e2e:
        prerequisites: *docker_prereq
        ports: [db]
        secrets: [DB_PASSWORD, POSTGRES_PASSWORD, password]
        env:
          POSTGRES_USER: postgres
          POSTGRES_DB: immich
          POSTGRES_PASSWORD: "${DB_PASSWORD:-postgres}"
        exports:
          username: postgres
          database: immich
          password: "${DB_PASSWORD:-postgres}"
        command: |
          NAME="rt-{{ worktree.slug }}-{{ run.id }}-postgres-e2e"
          trap 'docker rm -f "$NAME" >/dev/null 2>&1 || true' EXIT INT TERM
          docker rm -f "$NAME" >/dev/null 2>&1 || true
          docker run --rm --name "$NAME" \
            --shm-size=128mb \
            -p "127.0.0.1:{{ ports.db }}:5432" \
            -e POSTGRES_USER -e POSTGRES_DB -e POSTGRES_PASSWORD \
            --tmpfs /var/lib/postgresql/data \
            ghcr.io/immich-app/postgres:19-vectorchord1.5.0 \
            -c fsync=off -c shared_preload_libraries=vchord.so &
          PID=$!
          wait "$PID"
        ready:
          command: docker exec "rt-{{ worktree.slug }}-{{ run.id }}-postgres-e2e" pg_isready -U postgres -d immich
          timeout: 90s
        verify:
          vectorchord:
            command: docker exec "rt-{{ worktree.slug }}-{{ run.id }}-postgres-e2e" psql -U postgres -d immich -tAc "SHOW shared_preload_libraries" | grep -q vchord

  redis:
    environments:
      docker:
        prerequisites: *docker_prereq
        ports: [redis]
        command: |
          NAME="rt-{{ worktree.slug }}-{{ run.id }}-redis"
          trap 'docker rm -f "$NAME" >/dev/null 2>&1 || true' EXIT INT TERM
          docker rm -f "$NAME" >/dev/null 2>&1 || true
          docker run --rm --name "$NAME" \
            -p "127.0.0.1:{{ ports.redis }}:6379" \
            docker.io/valkey/valkey:9@sha256:1789cb9924bde095461d6d1f4543deefa5929aaff7808a86f4b8f0f275a60b91 &
          PID=$!
          wait "$PID"
        ready:
          tcp: "127.0.0.1:{{ ports.redis }}"
          tcpSend: "PING\r\n"
          tcpExpect: "+PONG"
          timeout: 60s
        verify:
          ping:
            command: docker exec "rt-{{ worktree.slug }}-{{ run.id }}-redis" redis-cli ping | grep -q PONG

  ml:
    environments:
      docker:
        prerequisites: *docker_prereq
        route:
          link: false
        exports:
          enabled: "true"
        command: |
          NAME="rt-{{ worktree.slug }}-{{ run.id }}-ml"
          VOLUME="rt-{{ worktree.dbSlug }}-{{ run.id }}-ml-cache"
          trap 'docker rm -f "$NAME" >/dev/null 2>&1 || true' EXIT INT TERM
          docker rm -f "$NAME" >/dev/null 2>&1 || true
          docker run --rm --name "$NAME" \
            -p "127.0.0.1:{{ port }}:3003" \
            -v "$VOLUME:/cache" \
            ghcr.io/immich-app/immich-machine-learning:release &
          PID=$!
          wait "$PID"
        ready:
          http: "{{ origin }}/ping"
          bodyContains: "pong"
          timeout: 90s
        verify:
          ping:
            http: "{{ origin }}/ping"
            bodyContains: "pong"
          root:
            http: "{{ origin }}/"
            json:
              message: "Immich ML"

      local:
        dir: machine-learning
        prerequisites:
          uv:
            command: command -v uv
            hint: Install uv (pinned in machine-learning/mise.toml) to run ML locally.
        prepare: [ml-deps]
        route:
          portVar: IMMICH_PORT
          hostVar: IMMICH_HOST
          bindHost: 127.0.0.1
          link: false
        env:
          MACHINE_LEARNING_CACHE_FOLDER: "{{ worktree.path }}/.scratch/runtree-{{ run.id }}/ml-cache"
          NO_COLOR: "1"
        exports:
          enabled: "true"
        command: |
          mkdir -p "$MACHINE_LEARNING_CACHE_FOLDER"
          exec uv run --no-sync python -m immich_ml
        ready:
          http: "{{ origin }}/ping"
          bodyContains: "pong"
          timeout: 90s
        verify:
          ping:
            http: "{{ origin }}/ping"
            bodyContains: "pong"
          root:
            http: "{{ origin }}/"
            json:
              message: "Immich ML"

  server:
    environments:
      local:
        dir: server
        prerequisites:
          cargo:
            command: command -v cargo
            hint: Install Rust/cargo (pinned in mise.toml) to build @immich/native-core.
        prepare: [server-deps]
        dependsOn: [database, redis]
        route:
          portVar: IMMICH_PORT
          hostVar: IMMICH_HOST
          bindHost: 127.0.0.1
        secrets: [DB_PASSWORD, REDIS_PASSWORD]
        env:
          IMMICH_ENV: development
          IMMICH_WORKERS_INCLUDE: api
          IMMICH_MEDIA_LOCATION: "{{ worktree.path }}/.scratch/runtree-{{ run.id }}/library"
          IMMICH_IGNORE_MOUNT_CHECK_ERRORS: "true"
          IMMICH_CONFIG_MACHINE_LEARNING_ENABLED: "{{ services.ml?.exports.enabled ?? 'false' }}"
          IMMICH_CONFIG_MACHINE_LEARNING_URLS: "{{ services.ml?.origin ?? null }}"
          DB_HOSTNAME: 127.0.0.1
          DB_PORT: "{{ services.database.ports.db }}"
          DB_USERNAME: "{{ services.database.exports.username }}"
          DB_PASSWORD: "{{ services.database.exports.password }}"
          DB_DATABASE_NAME: "{{ services.database.exports.database }}"
          REDIS_HOSTNAME: 127.0.0.1
          REDIS_PORT: "{{ services.redis.ports.redis }}"
        command: |
          mkdir -p "$IMMICH_MEDIA_LOCATION"
          exec node dist/main.js
        ready:
          http: "{{ origin }}/api/server/ping"
          json:
            res: pong
          timeout: 120s
        verify: *server_local_verify

      testing:
        dir: server
        prerequisites:
          cargo:
            command: command -v cargo
            hint: Install Rust/cargo (pinned in mise.toml) to build @immich/native-core.
        prepare: [server-deps]
        dependsOn: [database, redis]
        ports: [metrics]
        route:
          portVar: IMMICH_PORT
          hostVar: IMMICH_HOST
          bindHost: 127.0.0.1
        secrets: [DB_PASSWORD, REDIS_PASSWORD]
        env:
          IMMICH_ENV: testing
          IMMICH_WORKERS_INCLUDE: api
          IMMICH_TELEMETRY_INCLUDE: all
          IMMICH_API_METRICS_PORT: "{{ ports.metrics }}"
          IMMICH_MEDIA_LOCATION: "{{ worktree.path }}/.scratch/runtree-{{ run.id }}/library"
          IMMICH_IGNORE_MOUNT_CHECK_ERRORS: "true"
          IMMICH_CONFIG_MACHINE_LEARNING_ENABLED: "false"
          DB_HOSTNAME: 127.0.0.1
          DB_PORT: "{{ services.database.ports.db }}"
          DB_USERNAME: "{{ services.database.exports.username }}"
          DB_PASSWORD: "{{ services.database.exports.password }}"
          DB_DATABASE_NAME: "{{ services.database.exports.database }}"
          REDIS_HOSTNAME: 127.0.0.1
          REDIS_PORT: "{{ services.redis.ports.redis }}"
        command: |
          mkdir -p "$IMMICH_MEDIA_LOCATION"
          exec node dist/main.js
        ready:
          http: "{{ origin }}/api/server/ping"
          json:
            res: pong
          timeout: 120s
        verify:
          <<: *server_local_verify
          metrics:
            http: "http://127.0.0.1:{{ ports.metrics }}/metrics"
            status: 200
            bodyContains:
              - "immich_"

      demo:
        url: https://demo.immich.app
        verify:
          ping:
            http: "{{ origin }}/api/server/ping"
            json:
              res: pong

  web:
    environments:
      local:
        dir: web
        prepare: [web-deps]
        command: pnpm exec vite dev --host 127.0.0.1 --port {{ port }}
        route: true
        env:
          IMMICH_SERVER_URL: "{{ services.server.origin }}"
        ready:
          http: "{{ origin }}/"
          timeout: 60s
        verify: *web_verify

      preview:
        dir: web
        prepare: [web-deps, web-build]
        command: pnpm exec vite preview --host 127.0.0.1 --port {{ port }}
        route: true
        env:
          IMMICH_SERVER_URL: "{{ services.server.origin }}"
        ready:
          http: "{{ origin }}/"
          timeout: 60s
        verify: *web_verify

  docs:
    environments:
      local:
        dir: docs
        prepare: [docs-deps]
        command: pnpm exec docusaurus start --host 127.0.0.1 --port {{ port }} --no-open
        route: true
        ready:
          http: "{{ origin }}/"
          timeout: 120s
        verify:
          home:
            http: "{{ origin }}/"
            status: 200
            bodyContains:
              - "Immich"

      preview:
        dir: docs
        prepare: [docs-deps, docs-build]
        command: pnpm exec docusaurus serve --host 127.0.0.1 --port {{ port }} --no-open
        route: true
        ready:
          http: "{{ origin }}/"
          timeout: 60s
        verify:
          home:
            http: "{{ origin }}/"
            status: 200
            bodyContains:
              - "Immich"

  email-preview:
    environments:
      local:
        dir: server
        prepare: [server-install]
        command: pnpm exec email dev -p {{ port }} --dir src/emails
        route: true
        ready:
          http: "{{ origin }}/"
          timeout: 60s
        verify:
          home:
            http: "{{ origin }}/"
            status: 200
            bodyContains:
              - "react-email"
```
