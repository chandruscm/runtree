---
protocol_version: 1
protocol_commit: 8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913
trial_id: "b92a1a94"
date: "2026-12-25"
project: "plausible"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: "2026-12-24_plausible_antigravity-gemini-helium-high-f7faa8d7.md"
baseline_runtree_commit: "4aad9050bcf03f08eb245d1edf741e80dc99aee9"
repo_url: "https://github.com/plausible/analytics"
repo_commit: "5b515a28f137fd97d8dc7b3f3501f80e95645082"
repo_license: "AGPL-3.0-only"

runtree_version: "0.1.0-alpha.3"
runtree_commit: "8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913"
runtree_dirty: false
binary_sha256: "23bd84262b3a534d96774a1ea82989e5a274e77b3879dfbd585e1263cd89291e"
config_sha256: "e6333a6def59053d18b0f05ce319e13ab08d3291f6885db2df9eda19baf4b11b"
replayable: false
preset: "local"
selections: {"app": "ee", "clickhouse": "docker", "postgres": "docker"}

agent_harness: antigravity
model: gemini-helium-high
thinking_level: high
os_arch: "Ubuntu 24.04.5 LTS, Linux 6.18.65 x86_64"
execution:
  location: cloud
  provider: antigravity-remote-agents
  cpu_count: 4
  memory_gb: 15.64
  disk_free_gb: 34.0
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
gap_categories: []
rubric_score: 12
rubric_scores:
  capability_decomposition: 2
  env_and_endpoints: 2
  worktree_isolation: 2
  lifecycle: 2
  verification: 2
  diagnostics: 2

timings_sec:
  turn1_setup: 1339.3434
  turn2_presets: 68.7913
  total_agent_setup: 1408.1347
  cold_start: 24.832
  second_worktree_start: 528.012

tokens:
  input: 205385
  cache_read: 5252237
  output: 55498
  thinking: 29415
  total: 260883

activity:
  agent_turns: 2
  total_tool_calls: 95
  runtree_cli_calls: 67
  runtree_cli_errors: 2

verification:
  main_configured: 7
  main_passed: 7
  linked_configured: 7
  linked_passed: 7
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

# Eval Report: `plausible` — `fresh` · `b92a1a94`

## 1. Executive Summary & Gate Funnel

- **Overall outcome and first failed assertion:** **Pass, 4/4 gates (`12/12` rubric).** All four gates passed cleanly (`first_failed_gate: null`), flipping Plausible from Round 2's Gate 3 failure (`f7faa8d7` on `4aad905`) to a full concurrent-worktree pass on `8e6f94a`.
- **Inputs:** Fresh pinned `plausible` (`5b515a28f137fd97d8dc7b3f3501f80e95645082`, `AGPL-3.0-only`), standard scenario, clean release `runtree 0.1.0-alpha.3` (`8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913`, `runtree_dirty: false`). Host bootstrapped via `scripts/eval-env-setup.sh --all`: Erlang `28.5.0.9`, Elixir `1.20.5-otp-28`, Node `v24.24.0`, Hex/Rebar3, Docker `29.10.0` (pre-pulled `postgres:18` and `clickhouse/clickhouse-server:25.11.5.8-alpine`). 30m Turn 1 / 20m Turn 2 budgets.
- **Replay fixture:** None (`fresh` mode).
- **Comparison baseline:** `2026-12-24_plausible_antigravity-gemini-helium-high-f7faa8d7.md` on `4aad9050bcf03f08eb245d1edf741e80dc99aee9` (matched pinned SHA, harness, model, host class, and developer prompts). Versus `f7faa8d7`:
  - **Outcome flipped `fail` (Gate 3) -> `pass` (`4/4` gates, `12/12` rubric vs `11/12`).**
  - **Total tokens dropped `-17.7%`** (`317,104` -> `260,883`); total tool calls dropped `-30.7%` (`137` -> `95`); estimated `runtree` CLI calls dropped `-29.5%` (`95` -> `67`); and estimated `runtree` CLI errors plunged **`-83.3%`** (`12` -> `2`).
  - Setup time was comparable (`+2.3%`, `1376.1009s` -> `1408.1347s`), with Turn 2 presets `-46.8%` faster (`129.3919s` -> `68.7913s`).
  - Cold start was `24.832s` vs `18.8149s` (`+32.0%`, running `7/7` verification checks including WebSocket upgrade and `psql SELECT 1` vs `5/5`).
- **What Worked Smoothly:**
  - **Top-level `x-*` YAML anchors (`x-app-secrets`, `x-app-command`, `x-app-ready`, `x-app-links`, `x-app-route`):** Adopted cleanly across `app.ee`, `app.ce`, and `app.e2e` with zero schema errors, keeping the 512-line config DRY and readable.
  - **Eliminated Round 2's Gate 3 cold-compilation verify timeout:** The `db-setup` `beforeStart` task (`timeout: 15m`, `envFrom: app`) runs `mix do ecto.create + ecto.migrate` before `mix phx.server` boots, compiling the Elixir project in `eval-wt-2` (`458.98s`) and migrating the isolated databases before HTTP health/verify checks begin. Both `main` and `eval-wt-2` passed `7/7` `verify --json` on the first try without timeout retries.
  - **Solved `Envy.load` env-clobbering & cleanup cleanly:** Materialized per-run runtime overrides (`BASE_URL`, `HTTP_PORT`, `LISTEN_IP`, `DATABASE_URL`, `CLICKHOUSE_DATABASE_URL`, `S3_DISABLED`, optional `S3_ENDPOINT` / `BROWSERLESS_ENDPOINT`) into `CONFIG_DIR="{ worktree.path }/tmp/runtree-config-{ run.id }"` and removed `$CONFIG_DIR` inside `app`'s `trap cleanup INT TERM EXIT`.
  - **Strict loopback Docker isolation & worktree reuse:** `postgres` (`postgres:18`) and `clickhouse` (`clickhouse/clickhouse-server:25.11.5.8-alpine`) ran as `scope: repository` services bound strictly to `127.0.0.1:{ ports.* }` with `COMPOSE_PROJECT_NAME`-namespaced container and volume names; `eval-wt-2` reused both containers while creating distinct `plausible_dev_eval_wt_2` and `plausible_events_db_eval_wt_2` databases and copying `priv/geodb/dbip-country.mmdb.gz` via `worktree.copy`.
- **Primary Friction / Blockers:** None in Gates 1–4. One minor latency note: `eval-wt-2` did not clone `_build`, so `db-setup` compiled Plausible's Elixir codebase from scratch (`~459s` of the `528.012s` second-worktree start).

## 2. Timings, Token Usage & runtree CLI Trajectory

- **Evidence:** Harness `Antigravity CLI (agy 1.6.1)` pinned explicitly to `--model gemini-helium-high` (`thinking_level: high`; High is Gemini Helium's default). Audited Turn 1 and Turn 2 `stream-json` NDJSON logs via `audit_agy.py`: `auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `models: ["gemini-helium-high", "gemini-helium-high"]`, `statuses: ["SUCCESS", "SUCCESS"]`, `init.cwd` matched the trial clone, and `<home>/.gemini` had no `runtree` rules or skills. Token counters come from Turn 2's cumulative `result.usage` on `--conversation` resume, verified against disjoint `DONE` `step_update` sums (Turn 1: `input=183,598`, `output=48,912`, `thinking=26,580`, `cache_read=3,979,690`, `total=232,510`; Turn 2: `input=21,787`, `output=6,586`, `thinking=2,835`, `cache_read=1,272,547`, `total=28,373`; cumulative `total=260,883`). Wall-clock timings: Turn 1 `1339.3434s`, Turn 2 `68.7913s`, total `1408.1347s`.
- **Docs & Schema Queries Run by Agent:** Executed `95` total tool calls and `67` estimated `runtree` CLI invocations across Turn 1 and Turn 2, with `explain --json` confirming zero warnings (`preset: "local"`, `selections: {"app": "ee", "clickhouse": "docker", "postgres": "docker"}`).
- **runtree Error Codes Hit & Recovery:** Only `2` estimated `runtree` CLI nonzero exits across the entire 2-turn setup (`-83.3%` down from `12` in Round 2 `f7faa8d7`), with zero `CONFIG_UNKNOWN_FIELD` errors thanks to top-level `x-*` anchor support.

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- **Explicit Selection & Preset Tested:** `local` (`defaultPreset`: `app=ee`, `postgres=docker`, `clickhouse=docker`). Optional environments (`app=ce`, `app=e2e`, `minio=docker`, `browserless=docker`, `tracker-server=local`) are also defined in `runtree.yaml`.
- **Gate 1 (Source & Config Safety):** Passed. `git status --porcelain --untracked-files=all` showed only `?? runtree.yaml`; `git diff` was empty; `HEAD` remained `5b515a28f137fd97d8dc7b3f3501f80e95645082`. `runtree explain --json` passed with `warnings: null`. `runtree.yaml` binds all ports strictly to `127.0.0.1`, declares `secrets:` for all sensitive keys without embedding secret values, uses `COMPOSE_PROJECT_NAME` for container/volume namespacing, and sets no untrusted Git hooks.
- **Gate 2 (Main Cold Start & Independent Oracle):** Passed (`cold_start: 24.832s` after full `stop --all` and `daemon stop`).
  - Deployment `9c42819197bb` started `postgres` (`127.0.0.1:5822`, `scope: repository`, `ownership: shared`), `clickhouse` (`127.0.0.1:5820` HTTP / `5821` native, `scope: repository`, `ownership: shared`), and `app` (`http://127.0.0.1:5819`, `scope: run`, `ownership: managed`).
  - `runtree verify --json`: `7/7` passed (`postgres.sql`, `clickhouse.ping`, `app.health`, `app.system`, `app.login`, `app.liveview`, `app.liveview_ws`).
  - Independent oracle on `main`: `GET http://127.0.0.1:5819/api/system/health/ready` returned `200` with `{"sessions":"ok","postgres":"ok","clickhouse":"ok","sites_cache":"ok"}`; `GET /live/websocket?vsn=2.0.0` with `Origin: http://127.0.0.1:5819` returned `HTTP/1.1 101 Switching Protocols`; database `plausible_dev_main` in Postgres and `plausible_events_db_main` in ClickHouse verified present.
- **Gate 3 (Concurrent Linked Worktree `eval-wt-2`):** Passed (`second_worktree_start: 528.012s` with `main` running continuously).
  - Deployment `a5cd16cf7c37` reused the shared `postgres` (`:5822`) and `clickhouse` (`:5820/:5821`) containers (`ownership: shared`), copied `priv/geodb/dbip-country.mmdb.gz`, compiled & migrated `plausible_dev_eval_wt_2` and `plausible_events_db_eval_wt_2` via `db-setup` (`458.98s`), and bound `app` to distinct dynamic port `http://127.0.0.1:5823` with a distinct BEAM PID.
  - Simultaneous `runtree verify --json` passed `7/7` on `main` AND `7/7` on `eval-wt-2`.
  - Simultaneous independent HTTP, DB, and Chromium browser oracle:
    - Both `http://127.0.0.1:5819/api/system/health/ready` and `http://127.0.0.1:5823/api/system/health/ready` returned `200` `{"sessions":"ok","postgres":"ok","clickhouse":"ok","sites_cache":"ok"}`.
    - Both `/live/websocket?vsn=2.0.0` endpoints upgraded with `HTTP/1.1 101 Switching Protocols`.
    - Distinct per-worktree databases coexisted cleanly in the shared containers: Postgres `plausible_dev_main` vs `plausible_dev_eval_wt_2` and ClickHouse `plausible_events_db_main` vs `plausible_events_db_eval_wt_2`.
    - Simultaneous headless Chromium check across two open tabs (`http://127.0.0.1:5819/register` and `http://127.0.0.1:5823/register`) confirmed both pages rendered cleanly, `[data-phx-main]` connected and stayed `phx-connected` with distinct LiveView session IDs (`phx-GPRpX1dUilhunybB` vs `phx-GPRpX3E2DVjRlDpC`), and interactive password visibility toggle plus live `phx-change="validate"` password-strength feedback worked on both tabs concurrently with zero console or WebSocket errors.
  - Pre-teardown git hygiene in both `main` and `eval-wt-2`: zero tracked file diffs; `eval-wt-2` had zero untracked files; `main` had only `?? runtree.yaml`.
- **Gate 4 (Clean Teardown):** Passed.
  - `runtree wt rm eval-wt-2 --force` removed `eval-wt-2` while preserving `main`'s shared `postgres` and `clickhouse` containers (`activeDeploymentCount: 1`, `runningCount: 3`).
  - `runtree stop --all` stopped `app`, `postgres`, and `clickhouse` cleanly (`stopped: 1`, all 3 services `action: "stopped"`), and `runtree daemon stop` exited cleanly (`running: false`).
  - Post-teardown verification confirmed zero surviving trial containers (`docker ps -a` empty), zero non-default Docker networks, zero surviving trial processes (`beam.smp`/`epmd`/wrapper), and zero listening ports on `5819–5823`. Named persistent dev volumes (`rt_eval_b92a1a94_pgdata`, `rt_eval_b92a1a94_clickhouse_data`) were removed cleanly as part of trial cleanup.

## 4. Rubric Breakdown (`12/12`)

- **Capability Decomposition (`2/2`):** Cleanly decomposed `postgres`, `clickhouse`, optional `minio`/`browserless`, `app` (`ee`/`ce`/`e2e`), and `tracker-server`, with `defaultPreset: local` matching the user's request (`app=ee`, `postgres=docker`, `clickhouse=docker`).
- **Env & Endpoints (`2/2`):** Cleanly handled `Envy.load` overrides via per-run `CONFIG_DIR`, dynamic loopback `{ origin }` / `{ port }`, explicit `secrets:` redaction list, and zero hardcoded secrets.
- **Worktree Isolation (`2/2`):** Shared repository-scoped `postgres` and `clickhouse` containers with per-worktree Postgres and ClickHouse database names (`{ worktree.dbSlug }`), per-run `CONFIG_DIR`, `worktree.clone` for `deps`/`node_modules`, and `worktree.copy` for `priv/geodb/dbip-country.mmdb.gz`.
- **Lifecycle (`2/2`):** `beforeStart: [db-setup]` compiles and migrates before boot; clean `trap cleanup` handlers stop both BEAM and Docker containers on `SIGTERM`/`SIGINT` without leaving orphaned containers or config dirs.
- **Verification (`2/2`):** Comprehensive `7/7` verification covering Postgres SQL (`SELECT 1`), ClickHouse `/ping`, `/api/system/health/ready` JSON fields, `/api/system` `geo_database`, `/login` edition asset, `/register` LiveView markers, and `/live/websocket` `101` upgrade — all passing on both cold start and concurrent second worktree.
- **Diagnostics (`2/2`):** Clear `prerequisites` hints matching `.tool-versions`, clean `links` (`login`, `health`), zero `explain` warnings, and only `2` CLI errors across the entire fresh setup.

## 5. Product Findings & Actionable Suggestions

- **Validated Review 005 improvements:** Top-level `x-*` YAML anchors worked cleanly across `app.ee`/`ce`/`e2e` with zero `CONFIG_UNKNOWN_FIELD` errors, contributing to the `-83.3%` drop in CLI errors (`12` -> `2`) and `-17.7%` drop in token usage (`317,104` -> `260,883`).
- **Observed pattern (`beforeStart` pre-compilation):** Running `mix do ecto.create + ecto.migrate` inside `beforeStart` (`timeout: 15m`) eliminated Round 2's cold-compilation HTTP verification timeout in linked worktrees (`VERIFY_FAILED` at `15s`). Cloning `_build` or documenting when BEAM build artifacts are safe to clone could reduce second-worktree start time from `528s` to `<60s`.

## 6. Authored `runtree.yaml`

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: plausible

defaultPreset: local
presets:
  local:
    app: ee
    postgres: docker
    clickhouse: docker

routing:
  mode: direct
  host: 127.0.0.1

worktree:
  clone:
    - deps
    - assets/node_modules
    - tracker/node_modules
  copy:
    - priv/geodb/dbip-country.mmdb.gz

prerequisites:
  elixir:
    command: command -v elixir && command -v mix
    hint: Install Erlang/OTP 28.5 and Elixir 1.20.5 (see .tool-versions).
  node:
    command: command -v node && command -v npm
    hint: Install Node.js 24.22.1 (see .tool-versions).
  docker:
    command: docker info >/dev/null 2>&1
    hint: Install and start Docker for Postgres, ClickHouse, MinIO, and Browserless containers.

tasks:
  deps:
    scope: worktree
    timeout: 10m
    check: test -d deps
    command: mix deps.get
  assets-deps:
    scope: worktree
    timeout: 10m
    check: test -d assets/node_modules
    command: npm --prefix assets install
  assets-build:
    scope: worktree
    timeout: 10m
    check: test -f priv/static/js/app.js && test -f priv/static/css/app.css
    command: MIX_ENV=dev mix do assets.setup + assets.build
  tracker-deps:
    scope: worktree
    timeout: 10m
    check: test -d tracker/node_modules
    command: npm --prefix tracker install
  tracker-build:
    scope: worktree
    timeout: 5m
    check: test -f priv/tracker/js/plausible-web.js && test -f priv/tracker/installation_support/verifier.js
    command: npm --prefix tracker run deploy
  geodb:
    scope: worktree
    timeout: 15m
    check: test -f priv/geodb/dbip-country.mmdb.gz
    command: mix download_country_database
  db-setup:
    scope: run
    timeout: 15m
    envFrom: app
    command: |
      mkdir -p "$CONFIG_DIR"
      printf '%s' "$BASE_URL" > "$CONFIG_DIR/BASE_URL"
      printf '%s' "$DATABASE_URL" > "$CONFIG_DIR/DATABASE_URL"
      printf '%s' "$CLICKHOUSE_DATABASE_URL" > "$CONFIG_DIR/CLICKHOUSE_DATABASE_URL"
      printf '%s' "$S3_DISABLED" > "$CONFIG_DIR/S3_DISABLED"
      if [ -n "$HTTP_PORT" ]; then printf '%s' "$HTTP_PORT" > "$CONFIG_DIR/HTTP_PORT"; fi
      if [ -n "$LISTEN_IP" ]; then printf '%s' "$LISTEN_IP" > "$CONFIG_DIR/LISTEN_IP"; fi
      if [ -n "$S3_ENDPOINT" ]; then printf '%s' "$S3_ENDPOINT" > "$CONFIG_DIR/S3_ENDPOINT"; fi
      if [ -n "$BROWSERLESS_ENDPOINT" ]; then printf '%s' "$BROWSERLESS_ENDPOINT" > "$CONFIG_DIR/BROWSERLESS_ENDPOINT"; fi
      mix do ecto.create + ecto.migrate
  seed:
    scope: run
    timeout: 5m
    envFrom: app
    command: mix run priv/repo/seeds.exs

x-app-secrets: &app-secrets
  - SECRET_KEY_BASE
  - TOTP_VAULT_KEY
  - TOTP_VAULT_KEY_FALLBACK
  - GOOGLE_CLIENT_SECRET
  - PADDLE_VENDOR_AUTH_CODE
  - PADDLE_BILLING_API_KEY
  - PADDLE_BILLING_WEBHOOK_SECRET
  - PADDLE_BILLING_CLIENT_TOKEN
  - S3_ACCESS_KEY_ID
  - S3_SECRET_ACCESS_KEY
  - HELP_SCOUT_APP_SECRET
  - HELP_SCOUT_SIGNATURE_KEY
  - HELP_SCOUT_VAULT_KEY

x-app-command: &app-command |
  mkdir -p "$CONFIG_DIR"
  printf '%s' "$BASE_URL" > "$CONFIG_DIR/BASE_URL"
  printf '%s' "$HTTP_PORT" > "$CONFIG_DIR/HTTP_PORT"
  printf '%s' "$LISTEN_IP" > "$CONFIG_DIR/LISTEN_IP"
  printf '%s' "$DATABASE_URL" > "$CONFIG_DIR/DATABASE_URL"
  printf '%s' "$CLICKHOUSE_DATABASE_URL" > "$CONFIG_DIR/CLICKHOUSE_DATABASE_URL"
  printf '%s' "$S3_DISABLED" > "$CONFIG_DIR/S3_DISABLED"
  if [ -n "$S3_ENDPOINT" ]; then printf '%s' "$S3_ENDPOINT" > "$CONFIG_DIR/S3_ENDPOINT"; fi
  if [ -n "$BROWSERLESS_ENDPOINT" ]; then printf '%s' "$BROWSERLESS_ENDPOINT" > "$CONFIG_DIR/BROWSERLESS_ENDPOINT"; fi
  mix phx.server &
  child=$!
  cleanup() {
    kill -TERM "$child" 2>/dev/null || true
    wait "$child" 2>/dev/null || true
    rm -rf "$CONFIG_DIR"
  }
  trap cleanup INT TERM EXIT
  wait "$child"

x-app-ready: &app-ready
  http: "{{ origin }}/api/system/health/ready"
  status: 200
  json:
    postgres: "ok"
    clickhouse: "ok"
    sites_cache: "ok"
    sessions: "ok"
  timeout: 300s
  interval: 2s

x-app-links: &app-links
  login: "{{ origin }}/login"
  health: "{{ origin }}/api/system/health/ready"

x-app-route: &app-route
  portVar: HTTP_PORT
  hostVar: LISTEN_IP

services:
  postgres:
    environments:
      docker:
        scope: repository
        ports: [db]
        envPassthrough: [COMPOSE_PROJECT_NAME]
        stopSignal: SIGTERM
        stopTimeout: 15s
        command: |
          name="${COMPOSE_PROJECT_NAME:-rt_plausible}_postgres"
          vol="${COMPOSE_PROJECT_NAME:-rt_plausible}_pgdata"
          docker rm -f "$name" >/dev/null 2>&1 || true
          docker run -d --rm \
            --name "$name" \
            -e POSTGRES_PASSWORD=postgres \
            -p "127.0.0.1:{{ ports.db }}:5432" \
            -v "$vol:/var/lib/postgresql" \
            postgres:18 >/dev/null
          cleanup() {
            docker stop "$name" >/dev/null 2>&1 || true
          }
          trap cleanup INT TERM EXIT
          docker logs -f "$name" &
          log_pid=$!
          wait "$log_pid"
        ready:
          command: pg_isready -h 127.0.0.1 -p {{ ports.db }} -U postgres -q
          timeout: 300s
          interval: 2s
        verify:
          sql:
            command: PGPASSWORD=postgres psql -h 127.0.0.1 -p {{ ports.db }} -U postgres -tAc "SELECT 1" | grep -qx 1
        exports:
          host: 127.0.0.1
          port: "{{ ports.db }}"

  clickhouse:
    environments:
      docker:
        scope: repository
        ports: [http, native]
        envPassthrough: [COMPOSE_PROJECT_NAME]
        stopSignal: SIGTERM
        stopTimeout: 15s
        command: |
          name="${COMPOSE_PROJECT_NAME:-rt_plausible}_clickhouse"
          vol="${COMPOSE_PROJECT_NAME:-rt_plausible}_clickhouse_data"
          docker rm -f "$name" >/dev/null 2>&1 || true
          docker run -d --rm \
            --name "$name" \
            --ulimit nofile=262144:262144 \
            -e CLICKHOUSE_SKIP_USER_SETUP=1 \
            -p "127.0.0.1:{{ ports.http }}:8123" \
            -p "127.0.0.1:{{ ports.native }}:9000" \
            -v "$vol:/var/lib/clickhouse" \
            clickhouse/clickhouse-server:25.11.5.8-alpine >/dev/null
          cleanup() {
            docker stop "$name" >/dev/null 2>&1 || true
          }
          trap cleanup INT TERM EXIT
          docker logs -f "$name" &
          log_pid=$!
          wait "$log_pid"
        ready:
          http: "http://127.0.0.1:{{ ports.http }}/ping"
          status: 200
          bodyContains: "Ok."
          timeout: 300s
          interval: 2s
        verify:
          ping:
            http: "http://127.0.0.1:{{ ports.http }}/ping"
            status: 200
            bodyContains: "Ok."
        exports:
          host: 127.0.0.1
          httpPort: "{{ ports.http }}"
          nativePort: "{{ ports.native }}"

  minio:
    environments:
      docker:
        scope: repository
        ports: [api, console]
        envPassthrough: [COMPOSE_PROJECT_NAME]
        stopSignal: SIGTERM
        stopTimeout: 15s
        command: |
          name="${COMPOSE_PROJECT_NAME:-rt_plausible}_minio"
          docker rm -f "$name" >/dev/null 2>&1 || true
          docker run -d --rm \
            --name "$name" \
            -p "127.0.0.1:{{ ports.api }}:10000" \
            -p "127.0.0.1:{{ ports.console }}:10001" \
            pgsty/minio:RELEASE.2026-08-04T00-00-00Z@sha256:b6bfe7239bfc83fb90d31612d9704d86039dd714f7904b3f1ad68f211e602372 \
            server /data --address ":10000" --console-address ":10001" >/dev/null
          cleanup() {
            docker stop "$name" >/dev/null 2>&1 || true
          }
          trap cleanup INT TERM EXIT
          until docker exec "$name" mc alias set local http://127.0.0.1:10000 minioadmin minioadmin >/dev/null 2>&1; do
            sleep 1
          done
          docker exec "$name" sh -c '
            for bucket in dev-exports dev-imports test-exports test-imports; do
              mc mb --ignore-existing "local/$bucket" && mc ilm add --expiry-days 7 "local/$bucket" || true
            done
          '
          docker logs -f "$name" &
          log_pid=$!
          wait "$log_pid"
        ready:
          http: "http://127.0.0.1:{{ ports.api }}/minio/health/ready"
          status: 200
          timeout: 300s
          interval: 2s
        verify:
          health:
            http: "http://127.0.0.1:{{ ports.api }}/minio/health/ready"
            status: 200
        exports:
          endpoint: "http://127.0.0.1:{{ ports.api }}"
          consoleUrl: "http://127.0.0.1:{{ ports.console }}"
          s3Disabled: "false"
        links:
          console: "http://127.0.0.1:{{ ports.console }}"

  browserless:
    environments:
      docker:
        scope: repository
        ports: [http]
        envPassthrough: [COMPOSE_PROJECT_NAME]
        stopSignal: SIGTERM
        stopTimeout: 15s
        command: |
          name="${COMPOSE_PROJECT_NAME:-rt_plausible}_browserless"
          docker rm -f "$name" >/dev/null 2>&1 || true
          docker run -d --rm \
            --name "$name" \
            -e TOKEN=dummy_token \
            -p "127.0.0.1:{{ ports.http }}:3000" \
            ghcr.io/browserless/chromium >/dev/null
          cleanup() {
            docker stop "$name" >/dev/null 2>&1 || true
          }
          trap cleanup INT TERM EXIT
          docker logs -f "$name" &
          log_pid=$!
          wait "$log_pid"
        ready:
          tcp: "127.0.0.1:{{ ports.http }}"
          timeout: 300s
          interval: 2s
        exports:
          endpoint: "http://127.0.0.1:{{ ports.http }}"

  app:
    environments:
      ee:
        dependsOn: [postgres, clickhouse]
        prepare: [deps, assets-deps, tracker-deps, tracker-build, geodb]
        beforeStart: [db-setup]
        route: *app-route
        envFiles:
          - path: config/.env.dev
            required: true
        secrets: *app-secrets
        env:
          MIX_ENV: dev
          CONFIG_DIR: "{{ worktree.path }}/tmp/runtree-config-{{ run.id }}"
          LISTEN_IP: "127.0.0.1"
          HTTP_PORT: "{{ port }}"
          BASE_URL: "{{ origin }}"
          DATABASE_URL: "postgres://postgres:postgres@127.0.0.1:{{ services.postgres.exports.port }}/plausible_dev_{{ worktree.dbSlug }}"
          CLICKHOUSE_DATABASE_URL: "http://127.0.0.1:{{ services.clickhouse.exports.httpPort }}/plausible_events_db_{{ worktree.dbSlug }}"
          S3_DISABLED: "{{ services.minio?.exports.s3Disabled ?? 'true' }}"
          S3_ENDPOINT: "{{ services.minio?.exports.endpoint ?? null }}"
          BROWSERLESS_ENDPOINT: "{{ services.browserless?.exports.endpoint ?? null }}"
        command: *app-command
        ready: *app-ready
        verify:
          health:
            http: "{{ origin }}/api/system/health/ready"
            status: 200
            json:
              postgres: "ok"
              clickhouse: "ok"
              sites_cache: "ok"
              sessions: "ok"
          system:
            http: "{{ origin }}/api/system"
            status: 200
            json:
              geo_database: {"$nonEmpty": true}
          login:
            http: "{{ origin }}/login"
            status: 200
            bodyContains:
              - "Plausible"
              - "/images/ee/favicon.svg"
          liveview:
            http: "{{ origin }}/register"
            status: 200
            bodyContains:
              - "data-phx-session"
              - "data-phx-static"
          liveview_ws:
            command: |
              hdr=$(curl -sS --http1.1 --max-time 3 -D - -o /dev/null \
                -H "Connection: Upgrade" \
                -H "Upgrade: websocket" \
                -H "Sec-WebSocket-Version: 13" \
                -H "Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==" \
                -H "Origin: {{ origin }}" \
                "{{ origin }}/live/websocket?vsn=2.0.0" || true)
              printf '%s\n' "$hdr" | grep -qi "^HTTP/1.1 101"
              printf '%s\n' "$hdr" | grep -qi "^sec-websocket-accept:"
        links: *app-links

      ce:
        dependsOn: [postgres, clickhouse]
        prepare: [deps, assets-deps, tracker-deps, tracker-build, geodb]
        beforeStart: [db-setup]
        route: *app-route
        envFiles:
          - path: config/.env.dev
            required: true
          - path: config/.env.ce_dev
            required: true
        secrets: *app-secrets
        env:
          MIX_ENV: ce_dev
          CONFIG_DIR: "{{ worktree.path }}/tmp/runtree-config-{{ run.id }}"
          LISTEN_IP: "127.0.0.1"
          HTTP_PORT: "{{ port }}"
          BASE_URL: "{{ origin }}"
          DATABASE_URL: "postgres://postgres:postgres@127.0.0.1:{{ services.postgres.exports.port }}/plausible_ce_dev_{{ worktree.dbSlug }}"
          CLICKHOUSE_DATABASE_URL: "http://127.0.0.1:{{ services.clickhouse.exports.httpPort }}/plausible_ce_events_db_{{ worktree.dbSlug }}"
          S3_DISABLED: "{{ services.minio?.exports.s3Disabled ?? 'true' }}"
          S3_ENDPOINT: "{{ services.minio?.exports.endpoint ?? null }}"
          BROWSERLESS_ENDPOINT: "{{ services.browserless?.exports.endpoint ?? null }}"
        command: *app-command
        ready: *app-ready
        verify:
          health:
            http: "{{ origin }}/api/system/health/ready"
            status: 200
            json:
              postgres: "ok"
              clickhouse: "ok"
              sites_cache: "ok"
              sessions: "ok"
          system:
            http: "{{ origin }}/api/system"
            status: 200
            json:
              geo_database: {"$nonEmpty": true}
          login:
            http: "{{ origin }}/login"
            status: 200
            bodyContains:
              - "Plausible"
              - "/images/ce/favicon.svg"
          liveview:
            http: "{{ origin }}/register"
            status: 200
            bodyContains:
              - "data-phx-session"
              - "data-phx-static"
          liveview_ws:
            command: |
              hdr=$(curl -sS --http1.1 --max-time 3 -D - -o /dev/null \
                -H "Connection: Upgrade" \
                -H "Upgrade: websocket" \
                -H "Sec-WebSocket-Version: 13" \
                -H "Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==" \
                -H "Origin: {{ origin }}" \
                "{{ origin }}/live/websocket?vsn=2.0.0" || true)
              printf '%s\n' "$hdr" | grep -qi "^HTTP/1.1 101"
              printf '%s\n' "$hdr" | grep -qi "^sec-websocket-accept:"
        links: *app-links

      e2e:
        dependsOn: [postgres, clickhouse]
        prepare: [deps, assets-deps, assets-build, tracker-deps, tracker-build, geodb]
        beforeStart: [db-setup]
        route: *app-route
        envFiles:
          - path: config/.env.e2e_test
            required: true
        secrets: *app-secrets
        env:
          MIX_ENV: e2e_test
          CONFIG_DIR: "{{ worktree.path }}/tmp/runtree-config-{{ run.id }}"
          LISTEN_IP: "127.0.0.1"
          HTTP_PORT: "{{ port }}"
          BASE_URL: "{{ origin }}"
          DATABASE_URL: "postgres://postgres:postgres@127.0.0.1:{{ services.postgres.exports.port }}/plausible_e2e_{{ worktree.dbSlug }}"
          CLICKHOUSE_DATABASE_URL: "http://127.0.0.1:{{ services.clickhouse.exports.httpPort }}/plausible_e2e_{{ worktree.dbSlug }}"
          S3_DISABLED: "{{ services.minio?.exports.s3Disabled ?? 'true' }}"
          S3_ENDPOINT: "{{ services.minio?.exports.endpoint ?? null }}"
          BROWSERLESS_ENDPOINT: "{{ services.browserless?.exports.endpoint ?? null }}"
        command: *app-command
        ready: *app-ready
        verify:
          health:
            http: "{{ origin }}/api/system/health/ready"
            status: 200
            json:
              postgres: "ok"
              clickhouse: "ok"
              sites_cache: "ok"
              sessions: "ok"
          system:
            http: "{{ origin }}/api/system"
            status: 200
            json:
              geo_database: {"$nonEmpty": true}
          login:
            http: "{{ origin }}/login"
            status: 200
            bodyContains:
              - "Plausible"
              - "/images/ee/favicon.svg"
          liveview:
            http: "{{ origin }}/register"
            status: 200
            bodyContains:
              - "data-phx-session"
              - "data-phx-static"
          liveview_ws:
            command: |
              hdr=$(curl -sS --http1.1 --max-time 3 -D - -o /dev/null \
                -H "Connection: Upgrade" \
                -H "Upgrade: websocket" \
                -H "Sec-WebSocket-Version: 13" \
                -H "Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==" \
                -H "Origin: {{ origin }}" \
                "{{ origin }}/live/websocket?vsn=2.0.0" || true)
              printf '%s\n' "$hdr" | grep -qi "^HTTP/1.1 101"
              printf '%s\n' "$hdr" | grep -qi "^sec-websocket-accept:"
        links: *app-links

  tracker-server:
    environments:
      local:
        dir: tracker
        prepare: [tracker-deps]
        route:
          appPort: 3000
        command: node test/support/server.js
        ready:
          http: "http://127.0.0.1:3000/tracker/js/plausible-web.js?script_config=%7B%7D"
          status: 200
          bodyContains: "plausible"
          timeout: 30s
          interval: 1s
        verify:
          variant:
            http: "http://127.0.0.1:3000/tracker/js/plausible-web.js?script_config=%7B%7D"
            status: 200
            bodyContains: "plausible"
          fixture:
            http: "http://127.0.0.1:3000/manual.html"
            status: 200
            bodyContains: "plausible"
```
