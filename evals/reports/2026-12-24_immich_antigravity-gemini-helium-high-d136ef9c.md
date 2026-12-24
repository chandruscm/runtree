---
protocol_version: 1
protocol_commit: 4aad9050bcf03f08eb245d1edf741e80dc99aee9
trial_id: "d136ef9c"
date: "2026-12-24"
project: "immich"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: "2026-12-22_immich_antigravity-gemini-helium-high-c775d383.md"
baseline_runtree_commit: "0f5206c6ad800cb31118b6bbcbc3ece7b007e00d"
repo_url: "https://github.com/immich-app/immich"
repo_commit: "5b14411764a781db201da9f6ae9752f7809ae50e"
repo_license: "AGPL-3.0-only"

runtree_version: "0.1.0-alpha.3"
runtree_commit: "4aad9050bcf03f08eb245d1edf741e80dc99aee9"
runtree_dirty: false
binary_sha256: "b675c530b936d4ebd6e01128e507ca3e35c7b6ceaf54b427b2cde6b0659fd208"
config_sha256: "7a967df499103541c07af560550161528aebff7d1b94c707fcaac769fbc4f107"
replayable: false
preset: "dev"
selections: {"database": "dev", "ml": "docker", "redis": "dev", "server": "api", "web": "local"}

agent_harness: antigravity
model: gemini-helium-high
thinking_level: high
os_arch: "Ubuntu 24.04.5 LTS, Linux 6.18.65 x86_64"
execution:
  location: cloud
  provider: antigravity-remote-agents
  cpu_count: 4
  memory_gb: 15.64
  disk_free_gb: 49.0
  docker_available: true
  cache_state: mixed
  sandbox: antigravity-remote-turbo-agy-dangerously-skip-permissions

outcome: "pass"
assessment:
  judge_model: antigravity-remote-coordinator
  comparable: true
  blocker_category: null
  first_failed_gate: null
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
  turn1_setup: 701.9305
  turn2_presets: 71.7436
  total_agent_setup: 773.6741
  cold_start: 25.5137
  second_worktree_start: 327.3103

tokens:
  input: 229552
  cache_read: 6629704
  output: 47827
  thinking: 23934
  total: 277379

activity:
  agent_turns: 2
  total_tool_calls: 97
  runtree_cli_calls: 59
  runtree_cli_errors: 1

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
  clean_teardown: true
---

# Eval Report: `immich` — `fresh` · `d136ef9c`

## 1. Executive Summary & Gate Funnel

- **Overall outcome and first failed assertion:** **Pass, 4/4 gates (`12/12` rubric).** First failed gate: **None.** Dramatic turnaround from baseline `c775d383` (`0f5206c`, failed Gate 2 `TASK_TIMEOUT` on `native-node-build` with `2/4` gates and `6/12` rubric): Gate 1 passed (`?? runtree.yaml` only, strictly `127.0.0.1` binds, `15m` timeout on `server-deps` Rust napi build, per-worktree container/volume naming, and per-run `IMMICH_MEDIA_LOCATION`). Gate 2 cold-started in `25.5137s` (`10/10` `verify`). Gate 3 ran `main` (`:5856`/`:5857`/`:5858`) and `eval-wt-2` (`:5861`/`:5862`/`:5863`) concurrently (`327.3103s`, `10/10` `verify` on both), passing simultaneous `/api/server/ping`, `/api/server/version`, `/api/server/features` (`smartSearch: true`), ML `/ping` + `/`, distinct upload roots (`docker/library/main/d486d26785d3` vs `docker/library/eval-wt-2/1a1eb4593119`), and simultaneous Chromium SvelteKit UI checks with zero console errors. Secondary preset `no-ml` passed live (`8/8`, `smartSearch: false`, zero ML container). Gate 4 tore down cleanly with zero leftovers.
- **Inputs:** Fresh pinned `immich` (`5b14411764a781db201da9f6ae9752f7809ae50e`, `AGPL-3.0-only`), standard scenario, clean release `runtree 0.1.0-alpha.3` (`4aad9050bcf03f08eb245d1edf741e80dc99aee9`, `runtree_dirty: false`). Phase 0 trusted `mise.toml`, verified Node `v24.24.0`, Corepack `pnpm@12.26.0`, Rust `1.100.0`, `uv 0.13.9`, and pre-pulled `ghcr.io/immich-app/postgres:19-vectorchord1.5.0`, `19-vectorchord1.5.0-upgrade`, `ghcr.io/valkey-io/valkey:9`, `ghcr.io/immich-app/immich-machine-learning:release`, `prom/prometheus`, and `grafana/grafana`. 30m Turn 1 / 20m Turn 2 budgets.
- **Replay fixture:** None (`fresh` mode).
- **Comparison baseline:** `2026-12-22_immich_antigravity-gemini-helium-high-c775d383.md` on `0f5206c6ad800cb31118b6bbcbc3ece7b007e00d`. Versus `c775d383`: progressed from Gate 2 fail (`2/4` gates, `6/12` rubric) to **full 4/4 pass (`12/12` rubric)** with CLI errors dropping from `4` to `1` (`-75%`); total tokens were comparable (`261,447` → `277,379`, `+6.1%`) while setup time rose from `282.2864s` to `773.6741s` because the agent live-built and verified the entire NestJS + Rust napi + SDK + SvelteKit + ML stack in Turn 1 instead of leaving it untested.
- **What Worked Smoothly:** Full `scope: worktree` container/volume isolation (`immich_{{ worktree.dbSlug }}_{postgres,redis,ml}`), `15m` `server-deps` timeout covering `mise //:plugins`, `mise //server:install`, and `mise //native:node:build`, `IMMICH_MEDIA_LOCATION` isolated per checkout & run (`{{ worktree.path }}/docker/library/{{ worktree.slug }}/{{ run.id }}`), `worktree.preRemove` automatic container/volume cleanup, and clean conditional ML toggle (`server.ml-flag` asserting `smartSearch === (IMMICH_CONFIG_MACHINE_LEARNING_ENABLED === 'true')`).
- **Primary Friction / Blockers:** Near-zero friction (`1` CLI error in Turn 1, `0` in Turn 2). Minor note: `database=dev` named volumes on `main` (`immich_main_*`) were left by `stop --all` (expected for persistent dev data; cleaned during Gate 4), and switching presets on the same worktree DB hit a harmless `callerPath` `SERVICE_CONFIG_CHANGED` across a daemon restart in Turn 2.

## 2. Timings, Token Usage & runtree CLI Trajectory

- **Evidence:** Harness `Antigravity CLI (agy 1.6.1)` pinned explicitly to `--model gemini-helium-high` (`thinking_level: high`). Audited Turn 1 and Turn 2 `stream-json` NDJSON logs via `audit_agy.py`: `auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `models: ["gemini-helium-high", "gemini-helium-high"]`, `init.cwd` matched the trial clone, and `<home>/.gemini` had no `runtree` rules or skills. Token counters come from Turn 2's cumulative `result.usage` on `--conversation` resume, verified against disjoint `DONE` `step_update` sums (Turn 1: `input=210,005`, `output=44,554`, `thinking=22,268`, `cache_read=5,353,008`, `total=254,559`; Turn 2: `input=19,547`, `output=3,273`, `thinking=1,666`, `cache_read=1,276,696`, `total=22,820`; cumulative `total=277,379`). Wall-clock timings: Turn 1 `701.9305s`, Turn 2 `71.7436s`, total `773.6741s`.
- **Docs & Schema Queries Run by Agent:** Consulted `docs --section authoring`, `composition`, `env`, `routing`, `tasks`, `worktrees`, `verify`, `init --json`, `inspect`, `explain`, `doctor`, and `start --dry-run` across `59` estimated CLI invocations (`97` total tool calls).
- **runtree Error Codes Hit & Recovery:**
  - Single minor non-zero exit during Turn 1 verification iteration (step 134, count: `1`); `0` schema errors, `0` task timeout errors, and `0` CLI errors in Turn 2 (`10` CLI calls).

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- **Explicit Selection Tested:** Setup Agent live-verified `database=dev redis=dev ml=docker server=api web=local` (`10/10`) and `database=dev redis=dev server=api web=local` (`8/8`) in Turn 1 before adding presets.
- **Preset Tested:** `dev` (`defaultPreset`: `database=dev`, `redis=dev`, `ml=docker`, `server=api`, `web=local`). Secondary preset `no-ml` (`database=dev`, `redis=dev`, `server=api`, `web=local`) also passed `explain -p no-ml --json` and Coordinator live `start -p no-ml` + `verify --json` (`8/8`, `9068c810b654`, confirming `smartSearch: false` and only `immich_main_postgres` + `immich_main_redis` running).
- **Main and linked checks:** Stopped Setup Agent's active runs and daemon before Gate 2 (`daemon status --json` confirmed `running: false`, `docker ps -a` empty).
  - `main` (`id: d486d26785d3`): cold-started in `25.5137s`, launching `immich_main_postgres` (`127.0.0.1:5859`), `immich_main_redis` (`127.0.0.1:5860`), `immich_main_ml` (`http://127.0.0.1:5856`), `server` (`http://127.0.0.1:5857`, PID `792427`), and `web` (`http://127.0.0.1:5858`, PID `789174`). Still running after `5s`; `verify --json` passed `10/10`.
  - `eval-wt-2` (`id: 1a1eb4593119`): `wt new eval-wt-2` + `start -w eval-wt-2 --compact --json` succeeded in `327.3103s`, building `@immich/sdk`, `native_core_node`, and workspace deps inside `eval-wt-2`, launching distinct `immich_eval_wt_2_postgres` (`127.0.0.1:5864`), `immich_eval_wt_2_redis` (`127.0.0.1:5865`), `immich_eval_wt_2_ml` (`http://127.0.0.1:5861`), `server` (`http://127.0.0.1:5862`, PID `793266`), and `web` (`http://127.0.0.1:5863`, PID `793436`). Both `verify --json` (`main`) and `verify -w eval-wt-2 --json` (`eval-wt-2`) passed `10/10` simultaneously.
  - Simultaneous independent oracle (`independent_oracle_main: true`, `concurrent_second_worktree: true`):
    - `/api/server/ping` returned `{"res":"pong"}` on both `:5857` and `:5862`.
    - `/api/server/version` returned `{"major":4,"minor":0,"patch":0,"prerelease":0,"featureLevel":5}` directly on `:5857`/`:5862` and identically via the SvelteKit web proxies `:5858`/`:5863`.
    - `/api/server/features` confirmed `smartSearch: true`, `facialRecognition: true`, `duplicateDetection: true` on both.
    - ML containers returned `pong` at `/ping` and `{"message":"Immich ML"}` at `/` on both `:5856` and `:5861`.
    - `/proc/<pid>/environ` and filesystem checks confirmed distinct upload roots: `/tmp/eval-work/d136ef9c/immich/docker/library/main/d486d26785d3` (`main`) vs `/tmp/eval-work/d136ef9c/immich-worktrees/eval-wt-2/docker/library/eval-wt-2/1a1eb4593119` (`eval-wt-2`).
    - Simultaneous Chromium oracle in separate open tabs verified both `http://127.0.0.1:5858/` and `http://127.0.0.1:5863/` returned `HTTP 200`, title `Welcome 🎉 - Immich`, heading `Welcome to Immich`, `Getting Started` link targeting each tab's own `/auth/register`, `Restore From Backup` button, and zero console errors.
  - Git audits confirmed `HEAD` remained `5b14411764a781db201da9f6ae9752f7809ae50e` in both checkouts, `?? runtree.yaml` only in `main`, empty status in `eval-wt-2`, and empty `git diff`.
- **Other workflows:** `no-ml` live-verified (`8/8`) by Coordinator; `database=e2e`, `ml=local`, `server=full`, `server=demo`, `docs=local`, `prometheus=docker`, and `grafana=docker` declared and schema-validated.
- **Optional scenario and teardown:** Standard scenario. `wt rm eval-wt-2 --force --json` executed `worktree.preRemove`, removing all `eval-wt-2` containers and volumes; `stop --all --json` stopped all `main` containers via `SIGTERM` + `--rm`; `daemon stop --json` stopped cleanly (`running: false`). Coordinator removed `immich_main_*` named volumes. Post-teardown `ps`, `ss -tulpn`, `docker ps -a`, and `docker volume ls` verified zero surviving trial processes, listeners, containers, or named volumes.
- **Isolation & Sharing Observations:** Complete per-worktree isolation across Postgres VectorChord, Valkey, ML container, upload root (`IMMICH_MEDIA_LOCATION`), and dynamic loopback ports, with zero cross-checkout state sharing.

## 4. Rubric Breakdown (`12/12`)

- **Capability Decomposition (`2/2`):** Modeled `database` (`dev`/`e2e`), `redis`, `ml` (`docker`/`local`), `server` (`api`/`full`/`demo`), `web`, `docs`, `prometheus`, and `grafana`, with `dev` (`defaultPreset`) and `no-ml` both live-verified.
- **Env & Endpoints (`2/2`):** Strictly `127.0.0.1` dynamic ports, clean conditional ML flags (`IMMICH_CONFIG_MACHINE_LEARNING_ENABLED` / `URLS`), and verified SvelteKit-to-API proxy origin agreement.
- **Worktree Isolation (`2/2`):** Distinct containers, volumes, upload roots (`IMMICH_MEDIA_LOCATION`), PIDs, and dynamic ports verified simultaneously on `main` and `eval-wt-2`.
- **Lifecycle (`2/2`):** Checked `prepare` tasks with `15m` timeout for Rust napi build, `SIGTERM` + `--rm` shutdown, and `worktree.preRemove` volume/container cleanup.
- **Verification (`2/2`):** 10 thorough checks (`database.sql` checking `vchord` extension, `redis.ping`, `ml.root`/`ml.ping`, `server.ping`/`version`/`ml-flag`, `web.app`/`proxy-ping`/`origin-agreement`).
- **Diagnostics (`2/2`):** Only 1 CLI error across 59 calls, 0 Turn 2 errors, and thorough explanatory `notes` documenting upstream fixed-name Compose hazards.

## 5. Actionable Product & Protocol Findings

- **[runtime-lifecycle] `SERVICE_CONFIG_CHANGED` (`callerPath`) after daemon restart:** Both `langfuse` (`82cedf53`) and `immich` (`d136ef9c`) hit `SERVICE_CONFIG_CHANGED` (`callerPath`) in Turn 2 when an existing active run from Turn 1 was resumed under a slightly different shell `PATH` or restart context; clarifying the hint or ignoring benign `callerPath` ordering differences when resolved binaries match would reduce friction.

## 6. Generated `runtree.yaml` (Verbatim)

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
    redis: dev
    ml: docker
    server: api
    web: local
  no-ml:
    database: dev
    redis: dev
    server: api
    web: local
routing:
  mode: direct
  host: 127.0.0.1

notes:
  - "docker/docker-compose*.yml use fixed container_name values (immich_postgres, immich_redis, immich_server, immich_web, immich_machine_learning, immich_prometheus, immich_grafana), fixed compose project names (immich-dev, immich-prod, immich, immich-e2e), and 0.0.0.0 port binds. Managed Docker services here invoke docker run directly with scoped names/volumes and 127.0.0.1 loopback binds."
  - "server/Dockerfile.dev uses IMMICH_BUILD_DATA=/build containing geodata/ and plugins/immich-plugin-core. server=api runs IMMICH_WORKERS_INCLUDE=api only (skips MetadataService geodata import and core plugin sync); server=full enables api,microservices and requires IMMICH_BUILD_DATA."
  - "Vite 8 enforces a per-checkout command lock; stop an existing web=local run in the same checkout before starting another web=local selection."
  - "docker/prometheus.yml targets Docker-Compose DNS names immich-server:8081 and immich-server:8082; prometheus=docker mounts it read-only without editing tracked files, so host-native server=api/full metrics are not auto-scraped without overriding prometheus.yml."
  - "Deliberate exclusions: mobile (Flutter client in mobile/mise.toml requires Flutter SDK, simulator/device, and Xcode/Android toolchains); packages/e2e-auth-server/auth-server.ts (hardcodes 0.0.0.0:2286 and redirect URI http://127.0.0.1:2285/auth/login); server email-dev (fixed port 3050 email template preview); docker/hwaccel.*.yml (host GPU/device passthrough overlays)."

worktree:
  preRemove:
    - "docker rm -f {{ project }}_{{ worktree.dbSlug }}_postgres {{ project }}_{{ worktree.dbSlug }}_redis {{ project }}_{{ worktree.dbSlug }}_ml {{ project }}_{{ worktree.dbSlug }}_prometheus {{ project }}_{{ worktree.dbSlug }}_grafana 2>/dev/null || true"
    - "docker volume rm {{ project }}_{{ worktree.dbSlug }}_pgdata {{ project }}_{{ worktree.dbSlug }}_ml_cache {{ project }}_{{ worktree.dbSlug }}_grafana_data {{ project }}_{{ worktree.dbSlug }}_prometheus_data 2>/dev/null || true"

tasks:
  sdk-build:
    scope: worktree
    timeout: 10m
    description: Install and build @immich/sdk for web and plugins
    check: test -f packages/sdk/build/index.js
    command: |
      mise //:sdk:install
      mise //:sdk:build

  web-deps:
    scope: worktree
    timeout: 10m
    description: Install immich-web workspace dependencies
    check: test -d web/node_modules/@sveltejs/kit
    command: mise //web:install

  server-deps:
    scope: worktree
    timeout: 15m
    description: Install server dependencies, plugins, and native Node addon
    check: test -d server/node_modules/@nestjs/core && test -f native/crates/native_core_node/dist/index.js
    command: |
      mise //:plugins
      mise //server:install
      mise //native:node:build

  ml-deps:
    scope: worktree
    dir: machine-learning
    timeout: 15m
    description: Sync machine-learning Python environment with uv
    check: test -x .venv/bin/python
    command: mise //machine-learning:install

  docs-deps:
    scope: worktree
    timeout: 10m
    description: Install documentation site workspace dependencies
    check: test -d docs/node_modules/@docusaurus/core
    command: mise //docs:install

services:
  database:
    environments:
      dev:
        scope: worktree
        envFiles:
          - path: docker/.env
            required: false
        env:
          DB_USERNAME: "${DB_USERNAME:-postgres}"
          DB_PASSWORD: "${DB_PASSWORD:-postgres}"
          DB_DATABASE_NAME: "${DB_DATABASE_NAME:-immich}"
        ports: [db]
        stopSignal: SIGTERM
        stopTimeout: 15s
        command: |
          docker rm -f "{{ project }}_{{ worktree.dbSlug }}_postgres" >/dev/null 2>&1 || true
          exec docker run --rm \
            --name "{{ project }}_{{ worktree.dbSlug }}_postgres" \
            --shm-size=128m \
            -p "127.0.0.1:{{ ports.db }}:5432" \
            -v "{{ project }}_{{ worktree.dbSlug }}_pgdata:/var/lib/postgresql/data" \
            -e "POSTGRES_USER={{ env.DB_USERNAME }}" \
            -e "POSTGRES_PASSWORD={{ env.DB_PASSWORD }}" \
            -e "POSTGRES_DB={{ env.DB_DATABASE_NAME }}" \
            -e "POSTGRES_INITDB_ARGS=--data-checksums" \
            -e "IGNORE_DATABASE_FSTYPE=true" \
            ghcr.io/immich-app/postgres:19-vectorchord1.5.0-upgrade
        exports:
          host: 127.0.0.1
          port: "{{ ports.db }}"
          username: "{{ env.DB_USERNAME }}"
          database: "{{ env.DB_DATABASE_NAME }}"
        ready:
          timeout: 60s
          interval: 1s
          command: |
            docker exec "{{ project }}_{{ worktree.dbSlug }}_postgres" \
              pg_isready -U "{{ env.DB_USERNAME }}" -d "{{ env.DB_DATABASE_NAME }}"
        verify:
          sql:
            command: |
              docker exec "{{ project }}_{{ worktree.dbSlug }}_postgres" \
                psql -U "{{ env.DB_USERNAME }}" -d "{{ env.DB_DATABASE_NAME }}" -tAc \
                "SELECT current_database() || ':' || (SELECT name FROM pg_available_extensions WHERE name = 'vchord');" \
                | grep -qx "{{ env.DB_DATABASE_NAME }}:vchord"
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            hint: Ensure Docker daemon is running and accessible to this user.

      e2e:
        scope: run
        env:
          DB_USERNAME: postgres
          DB_PASSWORD: postgres
          DB_DATABASE_NAME: immich
        ports: [db]
        stopSignal: SIGTERM
        stopTimeout: 10s
        command: |
          docker rm -f "{{ project }}_{{ run.id }}_postgres" >/dev/null 2>&1 || true
          exec docker run --rm \
            --name "{{ project }}_{{ run.id }}_postgres" \
            --shm-size=128m \
            -p "127.0.0.1:{{ ports.db }}:5432" \
            -e "POSTGRES_USER=postgres" \
            -e "POSTGRES_PASSWORD=postgres" \
            -e "POSTGRES_DB=immich" \
            ghcr.io/immich-app/postgres:19-vectorchord1.5.0@sha256:863f1c5e9c787db7f8f3e3317eec2207d64d56e4798ef66b5cc7462f11e5cef4 \
            -c fsync=off -c shared_preload_libraries=vchord.so
        exports:
          host: 127.0.0.1
          port: "{{ ports.db }}"
          username: postgres
          database: immich
        ready:
          timeout: 60s
          interval: 1s
          command: |
            docker exec "{{ project }}_{{ run.id }}_postgres" \
              pg_isready -U postgres -d immich
        verify:
          sql:
            command: |
              docker exec "{{ project }}_{{ run.id }}_postgres" \
                psql -U postgres -d immich -tAc \
                "SELECT current_database() || ':' || (SELECT name FROM pg_available_extensions WHERE name = 'vchord');" \
                | grep -qx "immich:vchord"
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            hint: Ensure Docker daemon is running and accessible to this user.

  redis:
    environments:
      dev:
        scope: worktree
        ports: [redis]
        stopSignal: SIGTERM
        stopTimeout: 10s
        command: |
          docker rm -f "{{ project }}_{{ worktree.dbSlug }}_redis" >/dev/null 2>&1 || true
          exec docker run --rm \
            --name "{{ project }}_{{ worktree.dbSlug }}_redis" \
            -p "127.0.0.1:{{ ports.redis }}:6379" \
            ghcr.io/valkey-io/valkey@sha256:1789cb9924bde095461d6d1f4543deefa5929aaff7808a86f4b8f0f275a60b91
        exports:
          host: 127.0.0.1
          port: "{{ ports.redis }}"
        ready:
          timeout: 30s
          interval: 500ms
          tcp: "127.0.0.1:{{ ports.redis }}"
          tcpSend: "*1\r\n$4\r\nPING\r\n"
          tcpExpect: "+PONG"
        verify:
          ping:
            command: |
              docker exec "{{ project }}_{{ worktree.dbSlug }}_redis" redis-cli ping | grep -qx PONG
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            hint: Ensure Docker daemon is running and accessible to this user.

  ml:
    environments:
      docker:
        scope: worktree
        route:
          mode: direct
          host: 127.0.0.1
        stopSignal: SIGTERM
        stopTimeout: 15s
        command: |
          docker rm -f "{{ project }}_{{ worktree.dbSlug }}_ml" >/dev/null 2>&1 || true
          exec docker run --rm \
            --name "{{ project }}_{{ worktree.dbSlug }}_ml" \
            -p "127.0.0.1:{{ port }}:3003" \
            -v "{{ project }}_{{ worktree.dbSlug }}_ml_cache:/cache" \
            -e "IMMICH_HOST=0.0.0.0" \
            -e "IMMICH_PORT=3003" \
            -e "MACHINE_LEARNING_CACHE_FOLDER=/cache" \
            ghcr.io/immich-app/immich-machine-learning:release
        exports:
          enabled: "true"
          url: "{{ origin }}"
        ready:
          timeout: 60s
          interval: 1s
          http: "{{ internalUrl }}/ping"
          status: 200
          bodyContains: pong
        verify:
          root:
            http: "{{ origin }}/"
            status: 200
            json:
              message: "Immich ML"
          ping:
            http: "{{ origin }}/ping"
            status: 200
            bodyContains: pong
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            hint: Ensure Docker daemon is running and accessible to this user.

      local:
        scope: worktree
        dir: machine-learning
        prepare: [ml-deps]
        route:
          mode: direct
          host: 127.0.0.1
        env:
          IMMICH_HOST: 127.0.0.1
          IMMICH_PORT: "{{ port }}"
          MACHINE_LEARNING_CACHE_FOLDER: "{{ worktree.path }}/docker/library/{{ worktree.slug }}/ml-cache"
        command: uv run python -m immich_ml
        exports:
          enabled: "true"
          url: "{{ origin }}"
        ready:
          timeout: 60s
          interval: 1s
          http: "{{ internalUrl }}/ping"
          status: 200
          bodyContains: pong
        verify:
          root:
            http: "{{ origin }}/"
            status: 200
            json:
              message: "Immich ML"
          ping:
            http: "{{ origin }}/ping"
            status: 200
            bodyContains: pong

  server:
    environments:
      api: &server_base
        dir: server
        prepare: [server-deps]
        dependsOn: [database, redis]
        route:
          mode: direct
          host: 127.0.0.1
        envFiles:
          - path: docker/.env
            required: false
        env:
          IMMICH_ENV: development
          IMMICH_HOST: 127.0.0.1
          IMMICH_PORT: "{{ port }}"
          IMMICH_WORKERS_INCLUDE: api
          IMMICH_IGNORE_MOUNT_CHECK_ERRORS: "true"
          IMMICH_MEDIA_LOCATION: "{{ worktree.path }}/docker/library/{{ worktree.slug }}/{{ run.id }}"
          DB_HOSTNAME: "{{ services.database.exports.host }}"
          DB_PORT: "{{ services.database.exports.port }}"
          DB_USERNAME: "{{ services.database.exports.username }}"
          DB_PASSWORD: "${DB_PASSWORD:-postgres}"
          DB_DATABASE_NAME: "{{ services.database.exports.database }}"
          REDIS_HOSTNAME: "{{ services.redis.exports.host }}"
          REDIS_PORT: "{{ services.redis.exports.port }}"
          IMMICH_CONFIG_MACHINE_LEARNING_ENABLED: "{{ services.ml?.exports.enabled ?? 'false' }}"
          IMMICH_CONFIG_MACHINE_LEARNING_URLS: "{{ services.ml?.exports.url ?? null }}"
        command: |
          mkdir -p "{{ env.IMMICH_MEDIA_LOCATION }}"
          exec pnpm exec nest start --watch
        ready:
          timeout: 120s
          interval: 1s
          http: "{{ internalUrl }}/api/server/ping"
          status: 200
          json:
            res: pong
        verify:
          ping:
            http: "{{ origin }}/api/server/ping"
            status: 200
            json:
              res: pong
          version:
            http: "{{ origin }}/api/server/version"
            status: 200
            json:
              major:
                $exists: true
              minor:
                $exists: true
              patch:
                $exists: true
          ml-flag:
            command: |
              node -e "
              const expected = process.env.IMMICH_CONFIG_MACHINE_LEARNING_ENABLED === 'true';
              fetch('{{ origin }}/api/server/features')
                .then(r => { if (!r.ok) throw new Error('HTTP ' + r.status); return r.json(); })
                .then(d => {
                  if (d.smartSearch !== expected) {
                    console.error('smartSearch mismatch: expected', expected, 'got', d.smartSearch);
                    process.exit(1);
                  }
                });
              "

      full:
        <<: *server_base
        env:
          IMMICH_ENV: development
          IMMICH_HOST: 127.0.0.1
          IMMICH_PORT: "{{ port }}"
          IMMICH_WORKERS_INCLUDE: "api,microservices"
          IMMICH_IGNORE_MOUNT_CHECK_ERRORS: "true"
          IMMICH_MEDIA_LOCATION: "{{ worktree.path }}/docker/library/{{ worktree.slug }}/{{ run.id }}"
          IMMICH_BUILD_DATA: "${IMMICH_BUILD_DATA:-/build}"
          DB_HOSTNAME: "{{ services.database.exports.host }}"
          DB_PORT: "{{ services.database.exports.port }}"
          DB_USERNAME: "{{ services.database.exports.username }}"
          DB_PASSWORD: "${DB_PASSWORD:-postgres}"
          DB_DATABASE_NAME: "{{ services.database.exports.database }}"
          REDIS_HOSTNAME: "{{ services.redis.exports.host }}"
          REDIS_PORT: "{{ services.redis.exports.port }}"
          IMMICH_CONFIG_MACHINE_LEARNING_ENABLED: "{{ services.ml?.exports.enabled ?? 'false' }}"
          IMMICH_CONFIG_MACHINE_LEARNING_URLS: "{{ services.ml?.exports.url ?? null }}"
        prerequisites:
          geodata:
            command: test -f "${IMMICH_BUILD_DATA:-/build}/geodata/geodata-date.txt"
            hint: Set IMMICH_BUILD_DATA to a directory containing geodata/ and plugins/immich-plugin-core (or use server=api).

      demo:
        url: https://demo.immich.app

  web:
    environments:
      local:
        dir: web
        prepare: [sdk-build, web-deps]
        dependsOn: [server]
        route:
          mode: direct
          host: 127.0.0.1
        env:
          IMMICH_SERVER_URL: "{{ services.server.origin }}/"
        command: pnpm exec vite dev --host 127.0.0.1 --port {{ port }}
        ready:
          timeout: 90s
          interval: 1s
          http: "{{ internalUrl }}/"
          status: 200
        verify:
          app:
            http: "{{ origin }}/"
            status: 200
            bodyContains: "To use Immich"
          proxy-ping:
            http: "{{ origin }}/api/server/ping"
            status: 200
            json:
              res: pong
          origin-agreement:
            command: |
              node -e "
              Promise.all([
                fetch('{{ origin }}/api/server/version').then(r => { if (!r.ok) throw new Error('proxy HTTP ' + r.status); return r.json(); }),
                fetch('{{ services.server.origin }}/api/server/version').then(r => { if (!r.ok) throw new Error('direct HTTP ' + r.status); return r.json(); }),
              ]).then(([proxied, direct]) => {
                if (JSON.stringify(proxied) !== JSON.stringify(direct)) {
                  console.error('Version mismatch via proxy:', proxied, 'vs direct:', direct);
                  process.exit(1);
                }
              });
              "

  docs:
    environments:
      local:
        dir: docs
        prepare: [docs-deps]
        route:
          mode: direct
          host: 127.0.0.1
        command: pnpm exec docusaurus start --host 127.0.0.1 --port {{ port }}
        ready:
          timeout: 90s
          interval: 1s
          http: "{{ internalUrl }}/"
          status: 200
        verify:
          home:
            http: "{{ origin }}/"
            status: 200
            bodyContains: "Immich"

  prometheus:
    environments:
      docker:
        scope: worktree
        route:
          mode: direct
          host: 127.0.0.1
        stopSignal: SIGTERM
        stopTimeout: 10s
        command: |
          docker rm -f "{{ project }}_{{ worktree.dbSlug }}_prometheus" >/dev/null 2>&1 || true
          exec docker run --rm \
            --name "{{ project }}_{{ worktree.dbSlug }}_prometheus" \
            -p "127.0.0.1:{{ port }}:9090" \
            -v "{{ worktree.path }}/docker/prometheus.yml:/etc/prometheus/prometheus.yml:ro" \
            -v "{{ project }}_{{ worktree.dbSlug }}_prometheus_data:/prometheus" \
            prom/prometheus@sha256:a6f2ddb4d32d78318cb4b13444db5bc15121785be19b74599ae1067a9a20761c
        ready:
          timeout: 30s
          interval: 1s
          http: "{{ internalUrl }}/-/ready"
          status: 200
        verify:
          ready:
            http: "{{ origin }}/-/ready"
            status: 200
            bodyContains: "Prometheus Server is Ready"
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            hint: Ensure Docker daemon is running and accessible to this user.

  grafana:
    environments:
      docker:
        scope: worktree
        route:
          mode: direct
          host: 127.0.0.1
        stopSignal: SIGTERM
        stopTimeout: 10s
        command: |
          docker rm -f "{{ project }}_{{ worktree.dbSlug }}_grafana" >/dev/null 2>&1 || true
          exec docker run --rm \
            --name "{{ project }}_{{ worktree.dbSlug }}_grafana" \
            -p "127.0.0.1:{{ port }}:3000" \
            -v "{{ project }}_{{ worktree.dbSlug }}_grafana_data:/var/lib/grafana" \
            grafana/grafana@sha256:65d9af843625316b85b9cb89aad4c70f12db7238630a1cc7e66a20fc94205855 \
            ./run.sh -disable-reporting
        ready:
          timeout: 60s
          interval: 1s
          http: "{{ internalUrl }}/api/health"
          status: 200
          json:
            database: ok
        verify:
          health:
            http: "{{ origin }}/api/health"
            status: 200
            json:
              database: ok
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            hint: Ensure Docker daemon is running and accessible to this user.
```
