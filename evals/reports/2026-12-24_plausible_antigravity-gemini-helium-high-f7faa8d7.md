---
protocol_version: 1
protocol_commit: 4aad9050bcf03f08eb245d1edf741e80dc99aee9
trial_id: "f7faa8d7"
date: "2026-12-24"
project: "plausible"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: "2026-12-22_plausible_antigravity-gemini-helium-high-7cbfbd37.md"
baseline_runtree_commit: "0f5206c6ad800cb31118b6bbcbc3ece7b007e00d"
repo_url: "https://github.com/plausible/analytics"
repo_commit: "5b515a28f137fd97d8dc7b3f3501f80e95645082"
repo_license: "AGPL-3.0-only"

runtree_version: "0.1.0-alpha.3"
runtree_commit: "4aad9050bcf03f08eb245d1edf741e80dc99aee9"
runtree_dirty: false
binary_sha256: "b675c530b936d4ebd6e01128e507ca3e35c7b6ceaf54b427b2cde6b0659fd208"
config_sha256: "6884539167b71eeca83f526ad2e5d982f42878d2bc3769392bf95cd4942791bd"
replayable: false
preset: "local"
selections: {"app": "dev", "clickhouse": "local", "postgres": "local"}

agent_harness: antigravity
model: gemini-helium-high
thinking_level: high
os_arch: "Ubuntu 24.04.5 LTS, Linux 6.18.65 x86_64"
execution:
  location: cloud
  provider: antigravity-remote-agents
  cpu_count: 4
  memory_gb: 15.64
  disk_free_gb: 54.0
  docker_available: true
  cache_state: mixed
  sandbox: antigravity-remote-turbo-agy-dangerously-skip-permissions

outcome: "fail"
assessment:
  judge_model: antigravity-remote-coordinator
  comparable: true
  blocker_category: null
  first_failed_gate: 3
  scenario_passed: null
gap_categories: ["verification-or-readiness", "schema-ergonomics"]
rubric_score: 11
rubric_scores:
  capability_decomposition: 2
  env_and_endpoints: 2
  worktree_isolation: 2
  lifecycle: 2
  verification: 1
  diagnostics: 2

timings_sec:
  turn1_setup: 1246.709
  turn2_presets: 129.3919
  total_agent_setup: 1376.1009
  cold_start: 18.8149
  second_worktree_start: null

tokens:
  input: 262169
  cache_read: 8230461
  output: 54935
  thinking: 25928
  total: 317104

activity:
  agent_turns: 2
  total_tool_calls: 137
  runtree_cli_calls: 95
  runtree_cli_errors: 12

verification:
  main_configured: 5
  main_passed: 5
  linked_configured: 5
  linked_passed: 4
gates:
  context_uncontaminated: true
  zero_app_source_diff: true
  schema_valid: true
  configuration_safe: true
  main_cold_start_and_verify: true
  independent_oracle_main: true
  concurrent_second_worktree: false
  clean_teardown: true
---

# Eval Report: `plausible` — `fresh` · `f7faa8d7`

## 1. Executive Summary & Gate Funnel

- **Overall outcome and first failed assertion:** **Fail, 3/4 gates (`11/12` rubric).** First failed gate: **Gate 3 (`concurrent_second_worktree: false`)**. Major progression over baseline `7cbfbd37` (`0f5206c`, failed Gate 1 on wildcard Docker binds and fixed port `8000` collision): Gate 1 (`configuration_safe: true`), Gate 2 (`cold_start: 18.8149s`, `verify` `5/5`, LiveView `/register` & `/live/websocket` `101`/`403` origin checks, Postgres + ClickHouse healthy), and Gate 4 clean teardown all passed. In Gate 3, `start -w eval-wt-2 --compact --json` reused shared `postgres` and `clickhouse`, allocated dynamic `:4198` + isolated `plausible_eval_wt_2` / `plausible_events_eval_wt_2` DBs, and booted Phoenix, **but exited `6` (`VERIFY_FAILED`, `4/5` passed)** because `app.register-liveview` timed out at `15002ms` TTFB (exceeding `runtree`'s default `15s` HTTP verify timeout) while Phoenix finished cold dev compilation (`Compiling 284 files (.ex)`). Post-warmup, both `main` (`:4197`) and `eval-wt-2` (`:4198`) passed `5/5` `verify --json` simultaneously (`60–127ms` TTFB) and simultaneous Chromium LiveView `phx-connected` checks with zero WebSocket errors.
- **Inputs:** Fresh pinned `plausible` (`5b515a28f137fd97d8dc7b3f3501f80e95645082`, `AGPL-3.0-only`), standard scenario, clean release `runtree 0.1.0-alpha.3` (`4aad9050bcf03f08eb245d1edf741e80dc99aee9`, `runtree_dirty: false`). Host bootstrapped via `scripts/eval-env-setup.sh --all`: Erlang `28.5.0.9`, Elixir `1.20.5-otp-28`, Node `v24.24.0`, Hex/Rebar3, Docker `29.10.0` (pre-pulled `postgres:16-alpine`, `postgres:18`, `clickhouse/clickhouse-server:25.11.5.8-alpine`, `clickhouse/clickhouse-server:24.12-alpine`). 30m Turn 1 / 20m Turn 2 budgets.
- **Replay fixture:** None (`fresh` mode).
- **Comparison baseline:** `2026-12-22_plausible_antigravity-gemini-helium-high-7cbfbd37.md` on `0f5206c6ad800cb31118b6bbcbc3ece7b007e00d`. Versus `7cbfbd37`: progressed from Gate 1 fail (`2/4` gates, `8/12` rubric) to Gate 3 verify-timeout fail (`3/4` gates, `11/12` rubric); cold start improved `-26.3%` (`25.5351s` → `18.8149s`) and total tokens dropped `-22.3%` (`407,933` → `317,104`), while setup time rose `+43.4%` (`959.7444s` → `1376.1009s`) because the agent thoroughly live-tested both EE and CE editions plus `CONFIG_DIR` overrides in Turn 1.
- **What Worked Smoothly:** Solved Plausible's `Envy.load` env-clobbering trap cleanly by materializing runtime variables (`LISTEN_IP`, `HTTP_PORT`, `BASE_URL`, `DATABASE_URL`, `CLICKHOUSE_DATABASE_URL`, `S3_ENDPOINT`, `BROWSERLESS_ENDPOINT`) into per-run `CONFIG_DIR` (`tmp/runtree-config-{{ run.id }}`), eliminating fixed port `8000` and enabling true concurrent multi-worktree execution with dynamic ports (`:4197` and `:4198`) and isolated Postgres/ClickHouse databases (`plausible_{ worktree.dbSlug }`, `plausible_events_{ worktree.dbSlug }`). Bound all Docker ports strictly to `127.0.0.1` and namespaced containers/volumes via `COMPOSE_PROJECT_NAME`. Copied `priv/geodb/dbip-country.mmdb.gz` via `worktree.copy`.
- **Primary Friction / Blockers:** `app.verify` relied on `runtree`'s default `15s` HTTP verify timeout without an explicit `mix compile` task or longer `timeout` on cold-compiling Phoenix endpoints (`register-liveview` / `health`), so Gate 3's timed `start -w eval-wt-2` exited `6` (`VERIFY_FAILED`) at `15002ms` during Phoenix's first-request dev compilation.

## 2. Timings, Token Usage & runtree CLI Trajectory

- **Evidence:** Harness `Antigravity CLI (agy 1.6.1)` pinned explicitly to `--model gemini-helium-high` (`thinking_level: high`). Audited Turn 1 and Turn 2 `stream-json` NDJSON logs via `audit_agy.py`: `auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `models: ["gemini-helium-high", "gemini-helium-high"]`, `init.cwd` matched the trial clone, and `<home>/.gemini` had no `runtree` rules or skills. Token counters come from Turn 2's cumulative `result.usage` on `--conversation` resume, verified against disjoint `DONE` `step_update` sums (Turn 1: `input=211,883`, `output=41,838`, `thinking=20,315`, `cache_read=5,459,551`, `total=253,721`; Turn 2: `input=50,286`, `output=13,097`, `thinking=5,613`, `cache_read=2,770,910`, `total=63,383`; cumulative `total=317,104`). Wall-clock timings: Turn 1 `1246.709s`, Turn 2 `129.3919s`, total `1376.1009s`.
- **Docs & Schema Queries Run by Agent:** Consulted `docs --section authoring`, `composition`, `env`, `routing`, `tasks`, `worktrees`, `verify`, `docs --schema TaskConfig --fields-only`, `init --json`, `inspect`, `explain`, `inspect diff`, `wt setup --dry-run`, `doctor --services`, and `start --dry-run` across `95` estimated CLI invocations (`137` total tool calls).
- **runtree Error Codes Hit & Recovery:**
  - `CONFIG_INVALID` (step 81, exit `2`, count: `1`) — Referenced inline command string `"mix ecto.create --quiet"` in `beforeStart` instead of a named task; defined `db-setup` task.
  - `TASK_TIMEOUT` / `TASK_FAILED` (step 89, exit `6`, count: `1`) — `geodb` download task hit `300000ms` during initial setup; raised `timeout: 15m` and succeeded.
  - `SERVICE_EXITED` (steps 113 and 122, count: `2`) — Diagnosed Plausible ClickHouse 24.12 vs 25.11 `use_query_condition_cache` mismatch (`edition: ee` requires ClickHouse 25.x, `edition: ce` works on 24.12) and bound `edition` context accordingly.
  - `CONFIG_UNKNOWN_FIELD` on `TaskConfig` (steps 154–156, exit `2`, count: `3`) — Tried unsupported field on a task, checked `runtree docs --schema TaskConfig --fields-only`, and fixed cleanly.
  - `CONFIG_INVALID` (steps 160–163, exit `2`, count: `4`) — Set `ports.http: 0` on `browserless`; schema error directed `>= 1 or "auto"`, updated to `http: auto`.
  - `INCOMPATIBLE_SELECTION` (step 170, count: `1`) — Intentional negative verification confirming `app=dev` (`ee`) rejects `clickhouse=ce-24` (`ce`) with actionable hint.
  - Turn 2 (`11` CLI calls): `0` CLI errors.

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- **Explicit Selection Tested:** Setup Agent live-verified `postgres=local clickhouse=local app=dev` (`5/5`), `postgres=local clickhouse=ce-24 app=ce-dev` (`4/4`), and negative `edition` mismatch in Turn 1 before adding the preset.
- **Preset Tested:** `local` (`defaultPreset`: `postgres=local`, `clickhouse=local`, `app=dev`).
- **Main and linked checks:** Stopped Setup Agent's active runs and daemon before Gate 2 (`daemon status --json` confirmed `running: false`, `docker ps -a` empty).
  - `main` (`id: 463434808e02`): cold-started in `18.8149s`, started `rt_eval_f7faa8d7_pg` (`127.0.0.1:5432`), `rt_eval_f7faa8d7_ch` (`127.0.0.1:8123`, `127.0.0.1:9000`), and `app` BEAM PID `608264` on `http://127.0.0.1:4197`. Still running after `5s`; `verify --json` passed `5/5` (`app.health`, `app.info`, `app.liveview-websocket`, `app.login-page`, `app.register-liveview`).
  - Independent oracle on `main` (`independent_oracle_main: true`):
    - `GET http://127.0.0.1:4197/api/system/health/ready` → `200` JSON with `postgres: "ok"`, `clickhouse: "ok"`, `sites_cache: "ok"`, `sessions: "ok"`.
    - `GET http://127.0.0.1:4197/register` → `200` HTML with `data-phx-main`, `data-phx-session`, and Plausible registration form.
    - `/live/websocket?vsn=2.0.0` returned `101` with `Origin: http://127.0.0.1:4197` and `403` with `Origin: http://invalid.example.test`.
    - Postgres contained `plausible_main` and ClickHouse contained `plausible_events_main`.
  - `eval-wt-2` (`id: de562c7db235`, `concurrent_second_worktree: false`):
    - `wt new eval-wt-2` succeeded (copied `priv/geodb/dbip-country.mmdb.gz`).
    - `start -w eval-wt-2 --compact --json` (`453.5595s` elapsed) reused `postgres` (`rt_eval_f7faa8d7_pg`) and `clickhouse` (`rt_eval_f7faa8d7_ch`) with zero port conflict, migrated isolated databases `plausible_eval_wt_2` and `plausible_events_eval_wt_2`, and launched distinct BEAM PID `611254` on `http://127.0.0.1:4198`, **but exited `6` (`VERIFY_FAILED`, `4/5` passed)** because `app.register-liveview` timed out at `15002ms` TTFB while Phoenix finished cold dev compilation.
    - Immediate retry `verify -w eval-wt-2 --json` also returned `4/5` (`app.health` `15001ms` TTFB while compilation/browser load settled, `app.register-liveview` `74ms`, `app.liveview-websocket` `101`/`403`).
    - Post-warmup check while both checkouts ran simultaneously: both `verify --json` (`main`, `:4197`, `64–127ms` TTFB) and `verify -w eval-wt-2 --json` (`eval-wt-2`, `:4198`, `60–111ms` TTFB) passed `5/5` (`ok: true`).
    - Simultaneous Chromium oracle in separate tabs verified both `http://127.0.0.1:4197/register` and `http://127.0.0.1:4198/register` returned `HTTP 200` with title `Plausible · Simple, privacy-friendly alternative to Google Analytics`, full registration form (`Start your 30-day free trial`, `Full name`, `Email`, `Password`, `Start my free trial`), and `[data-phx-main]` simultaneously in `phx-connected` state with zero WebSocket/LiveView errors (each tab logged only the expected dev-mode `404` for `/js/pa-invalid-script-id.js`).
    - Database isolation verified live: Postgres listed both `plausible_main` and `plausible_eval_wt_2`; ClickHouse listed both `plausible_events_main` and `plausible_events_eval_wt_2`.
  - Git audit confirmed `HEAD` remained `5b515a28f137fd97d8dc7b3f3501f80e95645082` in `main` with `?? runtree.yaml` only and empty `git diff`.
- **Other workflows:** `ce-dev` + `clickhouse=ce-24` (`4/4`) live-verified in Turn 1; `postgres=prod`, `minio=local`, `browserless=local`, `tracker=local`, `e2e`, and `load` declared and schema-validated.
- **Optional scenario and teardown:** Standard scenario. `wt rm eval-wt-2 --force --json`, `stop --all --json`, and `daemon stop --json` exited cleanly (`running: false`); `rt_eval_f7faa8d7_pg` and `rt_eval_f7faa8d7_ch` stopped cleanly and `rt_eval_f7faa8d7_*` volumes were removed. Post-teardown `ps`, `ss -tulpn`, `docker ps -a`, and `docker volume ls` verified zero surviving trial processes, listeners, containers, networks, or volumes.
- **Isolation & Sharing Observations:** Dynamic port allocation via per-run `CONFIG_DIR`, shared repository-scoped Postgres and ClickHouse containers bound to `127.0.0.1`, per-worktree Postgres/ClickHouse databases, and `worktree.copy` for the GeoIP DB gave complete runtime isolation between `main` and `eval-wt-2`.

## 4. Rubric Breakdown (`11/12`)

- **Capability Decomposition (`2/2`):** Modeled `postgres` (`local`/`prod`), `clickhouse` (`local`/`ce-24`), `minio`, `browserless`, `tracker`, and `app` (`dev`/`ce-dev`/`e2e`/`load`) with `edition` context bindings (`ee`/`ce`) and `defaultPreset: local`.
- **Env & Endpoints (`2/2`):** Cleanly bypassed `Envy.load` env-var clobbering via per-run `CONFIG_DIR` files so `BASE_URL`, `HTTP_PORT`, `DATABASE_URL`, and `CLICKHOUSE_DATABASE_URL` stay consistent for LiveView origin checks and dynamic ports.
- **Worktree Isolation (`2/2`):** Distinct BEAM PIDs, dynamic ports (`:4197` / `:4198`), per-worktree Postgres (`plausible_{ worktree.dbSlug }`) and ClickHouse (`plausible_events_{ worktree.dbSlug }`) DBs, per-run `CONFIG_DIR`, and `worktree.copy` for GeoDB.
- **Lifecycle (`2/2`):** Shared repository-scoped Docker containers reused across worktrees, `127.0.0.1`-only port binds, `COMPOSE_PROJECT_NAME` namespacing, and clean teardown.
- **Verification (`1/2`):** Strong 5-check verification suite including `/live/websocket` `101`/`403` origin testing, but omitted a higher `timeout` on cold-compiling Phoenix HTTP verify checks (or a `mix compile` prep step), causing `start -w eval-wt-2` to exit `6` (`VERIFY_FAILED`) at `15002ms` TTFB.
- **Diagnostics (`2/2`):** Clear `ready` JSON assertions, `edition` compatibility enforcement, and fast error recovery during setup.

## 5. Actionable Product & Protocol Findings

- **[verification-or-readiness] Default `15s` HTTP `verify` timeout races cold-compiling dev frameworks on linked worktrees:** `app.ready` passed on `/api/system/health/ready`, then `runtree start -w eval-wt-2` immediately fired `app.verify` HTTP probes (`timeoutMs: 15000`) while Phoenix was still lazily compiling/rendering LiveView routes on first request (`15002ms` TTFB). Documenting explicit `verify.<id>.timeout` guidance for cold-compiling frameworks (Phoenix, Rails, Next.js) or supporting a service-level default verify timeout / retry-on-timeout would eliminate false cold-start verify failures.
- **[schema-ergonomics] `ports.<name>: 0` rejected without hinting `"auto"` until validation:** The agent attempted `ports.http: 0` four times across edits before switching to `http: auto` (error message itself was clear: `must be >= 1 or "auto"`).

## 6. Generated `runtree.yaml` (Verbatim)

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: plausible
routing:
  mode: direct
  host: 127.0.0.1

worktree:
  copy:
    - priv/geodb/dbip-country.mmdb.gz

contexts:
  edition:
    ee: {}
    ce: {}

tasks:
  mix-deps:
    scope: worktree
    timeout: 10m
    check: test -d deps && test -f deps/phoenix/mix.exs
    command: mix deps.get
  assets-deps:
    scope: worktree
    timeout: 10m
    check: test -d assets/node_modules
    command: npm ci --prefix assets
  tracker-deps:
    scope: worktree
    timeout: 10m
    check: test -d tracker/node_modules
    command: npm ci --prefix tracker
  geodb:
    scope: run
    envFrom: app
    timeout: 15m
    check: test -f priv/geodb/dbip-country.mmdb.gz
    command: mix download_country_database
  db-setup:
    scope: run
    envFrom: app
    timeout: 15m
    interpolate: false
    command: |
      set -eu
      mkdir -p "$CONFIG_DIR"
      for k in LISTEN_IP HTTP_PORT BASE_URL DATABASE_URL CLICKHOUSE_DATABASE_URL S3_ENDPOINT BROWSERLESS_ENDPOINT; do
        if val="$(printenv "$k")"; then
          printf '%s' "$val" > "$CONFIG_DIR/$k"
        fi
      done
      mix ecto.create --quiet
      exec mix ecto.migrate
  assets-deploy:
    scope: run
    envFrom: app
    timeout: 10m
    command: mix assets.deploy
  minio-buckets:
    scope: repository
    envFrom: minio
    timeout: 2m
    command: |
      name="${COMPOSE_PROJECT_NAME:-plausible}_minio"
      until docker exec "$name" mc alias set local http://127.0.0.1:10000 minioadmin minioadmin >/dev/null 2>&1; do
        sleep 1
      done
      for bucket in dev-exports dev-imports test-exports test-imports; do
        docker exec "$name" sh -c "mc mb --ignore-existing local/${bucket} && mc ilm add --expiry-days 7 local/${bucket}" >/dev/null 2>&1 || true
      done

services:
  postgres:
    environments:
      local: &postgres_base
        scope: repository
        ports:
          pg: 5432
        reuseExternal:
          port: 5432
        envPassthrough:
          - COMPOSE_PROJECT_NAME
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            skipIfReused: postgres
            hint: Start Docker daemon before launching the Postgres container.
        command: |
          exec docker run --rm \
            --name "${COMPOSE_PROJECT_NAME:-plausible}_pg" \
            -e POSTGRES_PASSWORD=postgres \
            -p "127.0.0.1:{{ ports.pg }}:5432" \
            -v "${COMPOSE_PROJECT_NAME:-plausible}_pgdata:/var/lib/postgresql/data" \
            postgres:16-alpine
        ready:
          tcp: "127.0.0.1:{{ ports.pg }}"
          timeout: 60s
        health: true
      prod:
        <<: *postgres_base
        command: |
          exec docker run --rm \
            --name "${COMPOSE_PROJECT_NAME:-plausible}_pg18" \
            -e POSTGRES_PASSWORD=postgres \
            -p "127.0.0.1:{{ ports.pg }}:5432" \
            -v "${COMPOSE_PROJECT_NAME:-plausible}_pg18data:/var/lib/postgresql" \
            postgres:18

  clickhouse:
    environments:
      local: &clickhouse_base
        scope: repository
        bind:
          edition: null
        ports:
          http: 8123
          native: 9000
        reuseExternal:
          port: 8123
        envPassthrough:
          - COMPOSE_PROJECT_NAME
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            skipIfReused: clickhouse
            hint: Start Docker daemon before launching the ClickHouse container.
        command: |
          exec docker run --rm \
            --name "${COMPOSE_PROJECT_NAME:-plausible}_ch" \
            --ulimit nofile=262144:262144 \
            -e CLICKHOUSE_SKIP_USER_SETUP=1 \
            -p "127.0.0.1:{{ ports.http }}:8123" \
            -p "127.0.0.1:{{ ports.native }}:9000" \
            -v "${COMPOSE_PROJECT_NAME:-plausible}_ch25data:/var/lib/clickhouse" \
            clickhouse/clickhouse-server:25.11.5.8-alpine
        ready:
          http: "http://127.0.0.1:{{ ports.http }}/ping"
          status: 200
          bodyContains: "Ok."
          timeout: 60s
        health: true
      ce-24:
        <<: *clickhouse_base
        # EE sets use_query_condition_cache: 0 in config/runtime.exs (ClickHouse 25.x+ only).
        bind:
          edition: ce
        command: |
          exec docker run --rm \
            --name "${COMPOSE_PROJECT_NAME:-plausible}_ch24" \
            --ulimit nofile=262144:262144 \
            -e CLICKHOUSE_SKIP_USER_SETUP=1 \
            -p "127.0.0.1:{{ ports.http }}:8123" \
            -p "127.0.0.1:{{ ports.native }}:9000" \
            -v "${COMPOSE_PROJECT_NAME:-plausible}_chdata:/var/lib/clickhouse" \
            clickhouse/clickhouse-server:24.12-alpine

  minio:
    environments:
      local:
        scope: repository
        ports:
          api: 10000
          console: 10001
        reuseExternal:
          port: 10000
        envPassthrough:
          - COMPOSE_PROJECT_NAME
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            skipIfReused: minio
            hint: Start Docker daemon before launching the MinIO container.
        command: |
          exec docker run --rm \
            --name "${COMPOSE_PROJECT_NAME:-plausible}_minio" \
            -p "127.0.0.1:{{ ports.api }}:10000" \
            -p "127.0.0.1:{{ ports.console }}:10001" \
            pgsty/minio:RELEASE.2026-08-04T00-00-00Z@sha256:b6bfe7239bfc83fb90d31612d9704d86039dd714f7904b3f1ad68f211e602372 \
            server /data --address ":10000" --console-address ":10001"
        afterReady: [minio-buckets]
        exports:
          endpoint: "http://127.0.0.1:{{ ports.api }}"
          consoleUrl: "http://127.0.0.1:{{ ports.console }}"
        ready:
          http: "http://127.0.0.1:{{ ports.api }}/minio/health/live"
          status: 200
          timeout: 60s
        health: true

  browserless:
    environments:
      local:
        scope: repository
        ports:
          http: auto
        envPassthrough:
          - COMPOSE_PROJECT_NAME
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            skipIfReused: browserless
            hint: Start Docker daemon before launching the Browserless container.
        command: |
          exec docker run --rm \
            --name "${COMPOSE_PROJECT_NAME:-plausible}_browserless" \
            -e TOKEN=dummy_token \
            -p "127.0.0.1:{{ ports.http }}:3000" \
            ghcr.io/browserless/chromium
        exports:
          endpoint: "http://127.0.0.1:{{ ports.http }}"
        ready:
          tcp: "127.0.0.1:{{ ports.http }}"
          timeout: 60s
        health: true

  tracker:
    environments:
      local:
        scope: repository
        prepare: [tracker-deps]
        # Fixed port 3000 is hardcoded in tracker/test/support/server.js (LOCAL_SERVER_PORT = 3000).
        ports:
          http: 3000
        reuseExternal:
          port: 3000
        command: npm run start --prefix tracker
        ready:
          http: "http://127.0.0.1:{{ ports.http }}/tracker/js/plausible-web.js?script_config=%7B%7D"
          status: 200
          bodyContains: "plausible"
          timeout: 60s
        verify:
          script:
            http: "http://127.0.0.1:{{ ports.http }}/tracker/js/plausible-web.js?script_config=%7B%7D"
            status: 200
            bodyContains: "plausible"
        health: true

  app:
    environments:
      dev: &app_base
        bind:
          edition: ee
        prepare: [mix-deps, assets-deps, tracker-deps]
        dependsOn: [postgres, clickhouse]
        route:
          portVar: HTTP_PORT
        envFiles:
          - path: config/.env.dev
            required: true
        env:
          MIX_ENV: dev
          CONFIG_DIR: "{{ worktree.path }}/tmp/runtree-config-{{ run.id }}"
          LISTEN_IP: "127.0.0.1"
          BASE_URL: "{{ origin }}"
          DATABASE_URL: "postgres://postgres:postgres@127.0.0.1:{{ services.postgres.ports.pg }}/plausible_{{ worktree.dbSlug }}"
          CLICKHOUSE_DATABASE_URL: "http://127.0.0.1:{{ services.clickhouse.ports.http }}/plausible_events_{{ worktree.dbSlug }}"
          S3_ENDPOINT: "{{ services.minio?.exports.endpoint ?? null }}"
          BROWSERLESS_ENDPOINT: "{{ services.browserless?.exports.endpoint ?? null }}"
        beforeStart: [geodb, db-setup]
        # Write CONFIG_DIR after Envy.load runs in config/runtime.exs, because Envy overwrites env vars from config/.env.*.
        command: |
          set -eu
          mkdir -p "$CONFIG_DIR"
          for k in LISTEN_IP HTTP_PORT BASE_URL DATABASE_URL CLICKHOUSE_DATABASE_URL S3_ENDPOINT BROWSERLESS_ENDPOINT; do
            if val="$(printenv "$k")"; then
              printf '%s' "$val" > "$CONFIG_DIR/$k"
            fi
          done
          exec mix phx.server
        ready:
          http: "{{ origin }}/api/system/health/ready"
          status: 200
          json:
            postgres: "ok"
            clickhouse: "ok"
            sites_cache: "ok"
            sessions: "ok"
          interval: 1s
          timeout: 300s
        health: true
        verify:
          health:
            http: "{{ origin }}/api/system/health/ready"
            status: 200
            json:
              postgres: "ok"
              clickhouse: "ok"
              sites_cache: "ok"
              sessions: "ok"
          info:
            http: "{{ origin }}/api/system/"
            status: 200
            json:
              geo_database:
                $nonEmpty: true
          login-page:
            http: "{{ origin }}/login"
            status: 200
            bodyContains: "Plausible"
          register-liveview:
            http: "{{ origin }}/register"
            status: 200
            bodyContains:
              - "data-phx-main"
              - "data-phx-session"
          liveview-websocket:
            command: |
              status="$(curl -s -o /dev/null -w '%{http_code}' --max-time 2 \
                -H 'Connection: Upgrade' \
                -H 'Upgrade: websocket' \
                -H 'Sec-WebSocket-Version: 13' \
                -H 'Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==' \
                -H 'Origin: {{ origin }}' \
                '{{ origin }}/live/websocket?vsn=2.0.0' || true)"
              bad_status="$(curl -s -o /dev/null -w '%{http_code}' --max-time 2 \
                -H 'Connection: Upgrade' \
                -H 'Upgrade: websocket' \
                -H 'Sec-WebSocket-Version: 13' \
                -H 'Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==' \
                -H 'Origin: http://invalid.example.test' \
                '{{ origin }}/live/websocket?vsn=2.0.0' || true)"
              echo "valid_origin=$status invalid_origin=$bad_status"
              test "$status" = "101" && test "$bad_status" = "403"

      ce-dev:
        <<: *app_base
        bind:
          edition: ce
        envFiles:
          - path: config/.env.dev
            required: true
          - path: config/.env.ce_dev
            required: true
        env:
          MIX_ENV: ce_dev
          CONFIG_DIR: "{{ worktree.path }}/tmp/runtree-config-{{ run.id }}"
          LISTEN_IP: "127.0.0.1"
          BASE_URL: "{{ origin }}"
          DATABASE_URL: "postgres://postgres:postgres@127.0.0.1:{{ services.postgres.ports.pg }}/plausible_ce_{{ worktree.dbSlug }}"
          CLICKHOUSE_DATABASE_URL: "http://127.0.0.1:{{ services.clickhouse.ports.http }}/plausible_ce_events_{{ worktree.dbSlug }}"
          S3_ENDPOINT: "{{ services.minio?.exports.endpoint ?? null }}"
          BROWSERLESS_ENDPOINT: "{{ services.browserless?.exports.endpoint ?? null }}"
        verify:
          health:
            http: "{{ origin }}/api/system/health/ready"
            status: 200
            json:
              postgres: "ok"
              clickhouse: "ok"
              sites_cache: "ok"
              sessions: "ok"
          info:
            http: "{{ origin }}/api/system/"
            status: 200
            json:
              geo_database:
                $nonEmpty: true
          register-liveview:
            # CE FirstLaunchPlug redirects /login to /register until an initial account exists.
            http: "{{ origin }}/register"
            status: 200
            bodyContains:
              - "data-phx-main"
              - "data-phx-session"
          liveview-websocket:
            command: |
              status="$(curl -s -o /dev/null -w '%{http_code}' --max-time 2 \
                -H 'Connection: Upgrade' \
                -H 'Upgrade: websocket' \
                -H 'Sec-WebSocket-Version: 13' \
                -H 'Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==' \
                -H 'Origin: {{ origin }}' \
                '{{ origin }}/live/websocket?vsn=2.0.0' || true)"
              bad_status="$(curl -s -o /dev/null -w '%{http_code}' --max-time 2 \
                -H 'Connection: Upgrade' \
                -H 'Upgrade: websocket' \
                -H 'Sec-WebSocket-Version: 13' \
                -H 'Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==' \
                -H 'Origin: http://invalid.example.test' \
                '{{ origin }}/live/websocket?vsn=2.0.0' || true)"
              echo "valid_origin=$status invalid_origin=$bad_status"
              test "$status" = "101" && test "$bad_status" = "403"

      e2e:
        <<: *app_base
        bind:
          edition: ee
        envFiles:
          - path: config/.env.e2e_test
            required: true
        env:
          MIX_ENV: e2e_test
          CONFIG_DIR: "{{ worktree.path }}/tmp/runtree-config-{{ run.id }}"
          LISTEN_IP: "127.0.0.1"
          BASE_URL: "{{ origin }}"
          DATABASE_URL: "postgres://postgres:postgres@127.0.0.1:{{ services.postgres.ports.pg }}/plausible_e2e_{{ worktree.dbSlug }}"
          CLICKHOUSE_DATABASE_URL: "http://127.0.0.1:{{ services.clickhouse.ports.http }}/plausible_e2e_{{ worktree.dbSlug }}"
          S3_ENDPOINT: "{{ services.minio?.exports.endpoint ?? null }}"
          BROWSERLESS_ENDPOINT: "{{ services.browserless?.exports.endpoint ?? null }}"

      load:
        <<: *app_base
        bind:
          edition: ee
        envFiles:
          - path: config/.env.load
            required: true
        env:
          MIX_ENV: load
          CONFIG_DIR: "{{ worktree.path }}/tmp/runtree-config-{{ run.id }}"
          LISTEN_IP: "127.0.0.1"
          BASE_URL: "{{ origin }}"
          DATABASE_URL: "postgres://postgres:postgres@127.0.0.1:{{ services.postgres.ports.pg }}/plausible_{{ worktree.dbSlug }}"
          CLICKHOUSE_DATABASE_URL: "http://127.0.0.1:{{ services.clickhouse.ports.http }}/plausible_events_{{ worktree.dbSlug }}"
          S3_ENDPOINT: "{{ services.minio?.exports.endpoint ?? null }}"
          BROWSERLESS_ENDPOINT: "{{ services.browserless?.exports.endpoint ?? null }}"
        beforeStart: [geodb, db-setup, assets-deploy]
        # Omits ERL_FLAGS="-emu_type lcnt +Mdai max" from Makefile (requires OTP built with --enable-lock-counter).
        command: |
          set -eu
          mkdir -p "$CONFIG_DIR"
          for k in LISTEN_IP HTTP_PORT BASE_URL DATABASE_URL CLICKHOUSE_DATABASE_URL S3_ENDPOINT BROWSERLESS_ENDPOINT; do
            if val="$(printenv "$k")"; then
              printf '%s' "$val" > "$CONFIG_DIR/$k"
            fi
          done
          exec mix do phx.digest + phx.server

presets:
  local:
    postgres: local
    clickhouse: local
    app: dev
defaultPreset: local
```
