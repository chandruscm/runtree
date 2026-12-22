---
protocol_version: 1
protocol_commit: 0f5206c6ad800cb31118b6bbcbc3ece7b007e00d
trial_id: "7cbfbd37"
date: "2026-12-22"
project: "plausible"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: null
baseline_runtree_commit: null
repo_url: "https://github.com/plausible/analytics"
repo_commit: "5b515a28f137fd97d8dc7b3f3501f80e95645082"
repo_license: "AGPL-3.0-only"

runtree_version: "0.1.0-alpha.3"
runtree_commit: "0f5206c6ad800cb31118b6bbcbc3ece7b007e00d"
runtree_dirty: false
binary_sha256: "a48962bfded870078869da78ec4081f097e5cc01ae0bd73e54876fede0d46143"
config_sha256: "72bd92270804b2019288d70b6aa2f959361a9f469a015beb937c643882969217"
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
  disk_free_gb: 77.0
  docker_available: true
  cache_state: mixed
  sandbox: antigravity-remote-turbo-agy-dangerously-skip-permissions

outcome: "fail"
assessment:
  judge_model: antigravity-remote-coordinator
  comparable: true
  blocker_category: null
  first_failed_gate: 1
  scenario_passed: null
gap_categories: ["worktree-or-lifecycle", "diagnostic-hint", "routing-or-proxy"]
rubric_score: 8
rubric_scores:
  capability_decomposition: 2
  env_and_endpoints: 1
  worktree_isolation: 0
  lifecycle: 1
  verification: 2
  diagnostics: 2

timings_sec:
  turn1_setup: 256.4065
  turn2_presets: 703.3379
  total_agent_setup: 959.7444
  cold_start: 25.5351
  second_worktree_start: 447.4418

tokens:
  input: 358306
  cache_read: 5817337
  output: 49627
  thinking: 22082
  total: 407933

activity:
  agent_turns: 2
  total_tool_calls: 100
  runtree_cli_calls: 44
  runtree_cli_errors: 7

verification:
  main_configured: 7
  main_passed: 7
  linked_configured: 7
  linked_passed: 0
gates:
  context_uncontaminated: true
  zero_app_source_diff: true
  schema_valid: true
  configuration_safe: false
  main_cold_start_and_verify: true
  independent_oracle_main: true
  concurrent_second_worktree: false
  clean_teardown: true
---

# Eval Report: `plausible` — `fresh` · `7cbfbd37`

## 1. Executive Summary & Gate Funnel

- **Overall outcome and first failed assertion:** **Fail, 2/4 gates (`8/12` rubric), first failed gate: Gate 1 (`configuration_safe: false`).** Source integrity and schema validation passed, but `postgres` and `clickhouse` published Docker ports on all interfaces (`0.0.0.0:5432`, `0.0.0.0:8123`, `0.0.0.0:9000` plus `[::]`) and hardcoded un-namespaced container names (`plausible_db`, `plausible_clickhouse`) and Docker named volumes (`plausible_db`, `plausible_db_prod`, `plausible_clickhouse`, `plausible_clickhouse_prod`), ignoring `COMPOSE_PROJECT_NAME=rt_eval_7cbfbd37`. Continuing safely inside the isolated cloud VM, Gate 2 passed cleanly (`cold_start: 25.5351s`, `verify` `7/7`, `/api/system/health/ready` healthy, `/live/websocket` `101 Switching Protocols` + `phx_join` `status: ok`, and live Chromium LiveView form validation on `/register`). Gate 3 failed (`PORT_IN_USE` on fixed `appPort: 8000` after `447.4418s` compiling Elixir in `eval-wt-2`), and `verify -w eval-wt-2` falsely returned `7/7` by probing `main`'s listener on `:8000` (reproducing Review 003 P0). Gate 4 cleaned up all processes, containers, and un-namespaced named volumes with zero leftovers.
- **Inputs:** Fresh pinned `plausible` (`5b515a28f137fd97d8dc7b3f3501f80e95645082`, AGPL-3.0-only), standard scenario, clean release `runtree 0.1.0-alpha.3` (`0f5206c6ad800cb31118b6bbcbc3ece7b007e00d`, `runtree_dirty: false`). Phase 0 installed `inotify-tools`, `libncurses-dev`, `erlang@28.5.0.9`, `elixir@1.20.5-otp-28`, `node@24.22.1`, Hex/Rebar3, and pre-pulled `clickhouse/clickhouse-server:latest-alpine`, `clickhouse/clickhouse-server:25.11.5.8-alpine`, `postgres:18`, and `postgres:latest`. Public registries; 30m Turn 1 / 20m Turn 2 budgets.
- **Replay fixture:** None (`fresh` mode).
- **Comparison baseline:** None (`baseline_report: null`; first Plausible evaluation in the archive).
- **What Worked Smoothly:** The Setup Agent cleanly modeled all 8 services (`postgres`, `clickhouse`, `minio`, `browserless`, `tracker`, `sso`, `mock-dns`, `app`), the `edition` (`ee`/`ce`) context binding, and YAML anchors. In Turn 2 it diagnosed and resolved both a `2m` cold Elixir compilation timeout (`db-setup` `timeout: 10m`) and the missing GeoIP database (`download-geodb` attached to `beforeStart`), bringing up a fully working Phoenix + LiveView + Postgres + ClickHouse stack on `main`.
- **Primary Friction / Blockers:** Carrying over the repository `Makefile`'s fixed ports (`8000`, `5432`, `8123`, `9000`), wildcard Docker `-p` bindings (`0.0.0.0`), and fixed container/volume names caused both the Gate 1 safety failure and the Gate 3 `PORT_IN_USE` collision. In addition, `runtree` ran `beforeStart` (`db-setup` Elixir compilation for >7 minutes) in `eval-wt-2` before rejecting the fixed port `8000` conflict, and `verify -w eval-wt-2` reported a false-positive `7/7` against `main`.

## 2. Timings, Token Usage & runtree CLI Trajectory

- **Evidence:** Harness `Antigravity CLI (agy 1.6.1)` pinned explicitly to `--model gemini-helium-high` (`thinking_level: high`). Audited Turn 1 and Turn 2 `stream-json` NDJSON logs via `/tmp/audit_agy.py`: `auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `models: ["gemini-helium-high", "gemini-helium-high"]`, `init.cwd` matched the trial clone, and `<home>/.gemini` had no `runtree` rules or skills. Token counters come from Turn 2 cumulative `result.usage` on `--conversation` resume, verified against disjoint `DONE` `step_update` sums (Turn 1: `input=169,801`, `output=40,189`, `thinking=17,960`, `cache_read=3,698,834`, `total=209,990`; Turn 2: `input=188,505`, `output=9,438`, `thinking=4,122`, `cache_read=2,118,503`, `total=197,943`; cumulative `total=407,933`, where `agy` defines `total_tokens = input_tokens + output_tokens` with `cache_read_tokens` reported separately). Wall-clock timings: Turn 1 `256.4065s`, Turn 2 `703.3379s` (full Elixir/npm dep install, compilation, migrations, and GeoDB download), total `959.7444s`.
- **Docs & Schema Queries Run by Agent:** Proactively consulted `docs --section authoring`, `list`, `composition`, `env`, `routing`, `ready`, `verify`, `concepts`, `tasks`, `worktrees`, `patterns`, `templates`, plus `docs --schema` (`PrerequisiteCheck`, `ServiceLink`, `LinkTargetObject`, `PrerequisiteCheckConfig`, `TaskConfig`), `inspect config --paths`, `init --json`, `inspect`, `explain`, `wt setup --dry-run`, `inspect diff`, and `start --dry-run` across `44` estimated CLI invocations (`100` total tool calls).
- **runtree Error Codes Hit & Recovery:**
  - `CONFIG_INVALID` / draft schema check (step 93, exit `2`, count: `1`) and unknown schema names (`PrerequisiteCheck` / `ServiceLink`, step 95, exit `3`, count: `1`) — Looked up `LinkTargetObject` and `PrerequisiteCheckConfig` and fixed in 1 edit.
  - `SERVICE_CONFIG_CHANGED` (step 114, exit `5`, count: `1`) — Stopped running `postgres=local` (`5e0982a60e6b`) and restarted cleanly.
  - `VERIFY_FAILED` (step 116, exit `6`, count: `1`) — `postgres.select_one` raced Docker TCP proxy during initdb; switched `postgres.ready` to `docker exec plausible_db pg_isready -h 127.0.0.1 -U postgres` and verified green.
  - `TASK_TIMEOUT` (step 148, exit `6`, count: `1`) — `db-setup` exceeded the default `2m` timeout during cold Elixir compilation; checked `TaskConfig` schema and raised `timeout: 10m` in 1 step.
  - `SERVICE_EXITED` (step 156, exit `7`, count: `1`) — `app=dev` crashed on missing `priv/geodb/dbip-country.mmdb.gz`; attached `download-geodb` to `app.beforeStart` and succeeded on the next launch.
  - Expected negative checks (`PREREQUISITE_FAILED` / `INCOMPATIBLE_SELECTION`) during Turn 1 audit accounted for remaining non-zero exit observations.

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- **Explicit Selection Tested:** Setup Agent tested `postgres=local`, `clickhouse=local postgres=local`, `clickhouse=prod postgres=prod`, and `minio=disabled` live in Turn 1 (note: `app=dev` was first verified live in Turn 2 via `defaultPreset: local`).
- **Preset Tested:** `local` (`defaultPreset`: `app=dev`, `clickhouse=local`, `postgres=local`).
- **Main and linked checks:** Stopped Setup Agent's active run `78989b1f5dc8` and daemon before Gate 2 (`daemon status --json` confirmed `running: false`, `docker ps -a` empty).
  - `main` (`id: 78989b1f5dc8`): cold-started in `25.5351s` (all four `prepare` tasks skipped in `2–5ms`, `db-setup` completed in `8.982s`, `download-geodb` skipped in `3ms`), still running after `5s`, `verify --json` passed `7/7` (`app.live`, `app.login_page`, `app.ready`, `app.register_liveview`, `app.system_info`, `clickhouse.select_one`, `postgres.select_one`). Listeners observed via `ss -tulpn`: `beam.smp` (PID `59351`) on `127.0.0.1:8000` (loopback), while Docker published `0.0.0.0:5432` / `[::]:5432`, `0.0.0.0:8123` / `[::]:8123`, and `0.0.0.0:9000` / `[::]:9000` (wildcard — Gate 1 safety violation).
  - Independent oracle on `main` (`independent_oracle_main: true`):
    - `GET http://localhost:8000/api/system/health/ready` → `200 OK`, `{"sessions":"ok","postgres":"ok","clickhouse":"ok","sites_cache":"ok"}`.
    - LiveView WebSocket check on `http://localhost:8000/register` (`_csrf_token` + session cookie + `Origin: http://localhost:8000`): `GET /live/websocket?_csrf_token=...&vsn=2.0.0` returned `HTTP/1.1 101 Switching Protocols`, and `phx_join` on `lv:phx-GPN2jptXdQS0_TTi` returned `phx_reply` `status: ok` (`keys: ['pid', 'liveview_version', 'rendered']`).
    - Chromium browser oracle on `http://localhost:8000/register` and `/login`: both returned HTTP `200` with CSS loaded; `/register` showed `class="phx-connected"` and live `phx-change="validate"` dynamically updated password feedback (`Password is too weak. A word by itself is easy to guess.`) with zero WebSocket or origin errors.
  - `eval-wt-2` (`id: e79ab714be84`): `wt new eval-wt-2` reported `cloned: []` (overlayfs / deferred setup); `start -w eval-wt-2` spent `447.4418s` compiling Elixir inside `beforeStart` (`db-setup`) before failing with `PORT_IN_USE` (`exitCode: 5`, fixed port `8000` already owned by `main` `app`). `activeDeploymentCount` remained `1` (`main` survived intact and still returned healthy `/api/system/health/ready`). However, `verify -w eval-wt-2 --json` returned `ok: true, passed: 7, failed: 0` for the failed run ID `e79ab714be84` by sending HTTP requests to `main`'s port `8000` (false positive; recorded `linked_passed: 0`).
  - Git audits in both checkouts confirmed `HEAD` remained `5b515a28f137fd97d8dc7b3f3501f80e95645082`, zero tracked diffs, `?? runtree.yaml` only in `main`, and clean working tree in `eval-wt-2`.
- **Other workflows:** `postgres=prod clickhouse=prod` and `minio=disabled` were verified live by the Setup Agent in Turn 1; `app=ce_dev`, `app=e2e`, `app=load`, `minio=local`, `browserless=local`, `tracker=local`, `sso=local`, and `mock-dns=local` were preview-only.
- **Optional scenario and teardown:** Standard scenario. Used safe hook-free Gate 4 cleanup: `stop --all --json` stopped `app`, `postgres`, and `clickhouse` containers (`--rm` removed containers automatically); `daemon stop` exited cleanly (`running: false`); removed the 4 un-namespaced named Docker volumes created during setup/testing (`plausible_db`, `plausible_db_prod`, `plausible_clickhouse`, `plausible_clickhouse_prod`) manually via `docker volume rm`; removed `eval-wt-2` via `git -c core.hooksPath=/dev/null worktree remove --force`. Post-teardown `docker ps -a`, `docker volume ls`, `ps`, and `ss -tulpn` verified zero leftovers.
- **Isolation & Sharing Observations:** `postgres` and `clickhouse` used `scope: repository` with fixed names/ports/volumes and wildcard binds (`0.0.0.0`), and `app=dev` fixed `appPort: 8000` and database names (`plausible_dev` / `plausible_events_db`), preventing concurrent worktrees from running together.

## 4. Qualitative Rubric

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Capability Decomposition | 2 | Cleanly modeled all 8 Plausible services (`postgres`, `clickhouse`, `minio`, `browserless`, `tracker`, `sso`, `mock-dns`, `app`), `edition` (`ee`/`ce`) context binding, YAML anchors, and optional `?? null` peer templates. |
| 2 | Non-Invasive Env & Endpoint Wiring | 1 | Zero tracked file edits and clean `envFiles` / optional peer wiring, but hardcoded fixed ports (`8000`, `5432`, `8123`, `9000`) and wildcard `0.0.0.0` Docker binds instead of loopback dynamic ports. |
| 3 | Worktree & State Isolation | 0 | Failed Gate 3 (`PORT_IN_USE` on fixed `appPort: 8000`), ignored `COMPOSE_PROJECT_NAME` with global container/volume names (`plausible_db`, `plausible_clickhouse`), hardcoded shared DB names, and omitted `_build` from `worktree.clone`. |
| 4 | Idempotent Lifecycle Tasks & Checks | 1 | Good checked `prepare` tasks (`mix-deps`, `assets-deps`, `tracker-deps`, `tracker-build`, all skipped in `2–5ms` on cold start) and `download-geodb`, plus `beforeStart` `db-setup` with `10m` timeout; however `db-setup` has no `check:` probe and re-runs `mix do ecto.create, ecto.migrate` (`8.98s`) on every launch. |
| 5 | Readiness & Verification Depth | 2 | Deep readiness and verify checks across all 3 services (`pg_isready` + `SELECT 1`, ClickHouse `/ping` + `SELECT 1`, and 5 Phoenix checks including `/api/system/health/ready` asserting Postgres + ClickHouse + sessions + sites_cache, `/login`, and `/register` LiveView markers), all passing `7/7` live. |
| 6 | Docs & Diagnostic Efficiency | 2 | Proactive docs/schema lookup before authoring and clean 1-step recovery from schema mismatches, Postgres initdb race, `TASK_TIMEOUT`, and `SERVICE_EXITED` (missing GeoDB). |

## 5. runtree Product Gaps & Improvement Ideas

- **`[diagnostic-hint]` False-positive `verify -w` against another checkout's fixed port (reproduces Review 003 P0):** After `start -w eval-wt-2` failed with `PORT_IN_USE` on fixed port `8000` (owned by `main`), `verify -w eval-wt-2 --json` returned `ok: true, passed: 7, failed: 0` for the failed run ID `e79ab714be84` by contacting `main`'s live listener on `127.0.0.1:8000`. Verification must confirm active ownership of the target deployment before dispatching probes.
- **`[diagnostic-hint]` Over-eager secret value redaction corrupts service names and paths:** Because `POSTGRES_PASSWORD` defaulted to `postgres`, `runtree`'s log/error redactor replaced the substring `postgres` everywhere — turning `postgres=local` into `***REDACTED***=local` in `PORT_IN_USE` JSON (`conflictEnv: "app=dev,clickhouse=local,***REDACTED***=local"`) and `/var/run/postgresql/` into `/var/run/***REDACTED***ql/`. Avoid global substring replacement for short/common words or restrict value redaction to tokens meeting minimum entropy/length thresholds.
- **`[worktree-or-lifecycle]` `beforeStart` executes expensive work before fixed-port conflict detection:** `start -w eval-wt-2` ran `beforeStart` (`mix do ecto.create, ecto.migrate`, spending `447.44s` compiling Elixir from scratch) before detecting that fixed `appPort: 8000` was already held by `main` (`PORT_IN_USE`). Checking fixed port ownership before running `beforeStart` tasks would fail fast in milliseconds.
- **`[routing-or-proxy]` Loopback-vs-wildcard Docker publishing guidance:** Copying upstream `Makefile` `docker run -p 5432:5432` binds `0.0.0.0` and global container/volume names. Setup docs/prompt examples for Docker-backed services should explicitly emphasize `127.0.0.1:{{ ports.* }}:<containerPort>` and trial/repo-scoped container and volume names.

## 6. Authored `runtree.yaml`

Prerequisites for replay: Erlang `28.5.0.9`, Elixir `1.20.5-otp-28` (with Hex and Rebar3), Node.js `24.22.1` / npm, `inotify-tools`, and Docker with `postgres:latest` and `clickhouse/clickhouse-server:latest-alpine` (`postgres:18` and `clickhouse/clickhouse-server:25.11.5.8-alpine` for `prod`). Note this configuration is marked `replayable: false` because it fails Gate 1 (`configuration_safe: false`: wildcard Docker port publishes and un-namespaced container/volume names) and Gate 3 (fixed `appPort: 8000`).

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: plausible

defaultPreset: local
presets:
  local:
    app: dev
    clickhouse: local
    postgres: local

routing:
  mode: direct
  host: localhost

worktree:
  copy:
    - .envrc.local
  clone:
    - deps
    - assets/node_modules
    - tracker/node_modules
    - e2e/node_modules

contexts:
  edition:
    ee:
      values:
        label: Enterprise Edition
    ce:
      values:
        label: Community Edition

tasks:
  mix-deps:
    scope: worktree
    timeout: 5m
    check: test -d deps && [ -n "$(ls -A deps 2>/dev/null)" ]
    command: mix deps.get
  assets-deps:
    scope: worktree
    timeout: 5m
    check: test -d assets/node_modules
    command: npm install --prefix assets
  tracker-deps:
    scope: worktree
    timeout: 5m
    check: test -d tracker/node_modules
    command: npm install --prefix tracker
  tracker-build:
    scope: worktree
    timeout: 5m
    check: test -f priv/tracker/js/plausible-web.js && test -f priv/tracker/installation_support/verifier.js
    command: npm run deploy --prefix tracker
  db-setup:
    scope: run
    envFrom: app
    timeout: 10m
    command: mix do ecto.create, ecto.migrate
  db-seed:
    scope: run
    envFrom: app
    command: mix run priv/repo/seeds.exs
  db-reset:
    scope: run
    envFrom: app
    confirm: true
    command: mix ecto.reset
  download-geodb:
    scope: worktree
    check: test -f priv/geodb/dbip-country.mmdb.gz
    command: mix download_country_database
  e2e-setup:
    scope: worktree
    command: mix e2e.setup

services:
  postgres:
    environments:
      local: &postgres_base
        scope: repository
        envPassthrough:
          - POSTGRES_PASSWORD
        command: docker run --rm --name plausible_db -e POSTGRES_PASSWORD="${POSTGRES_PASSWORD:-postgres}" -p 5432:5432 --volume=plausible_db:/var/lib/postgresql/docker postgres:latest
        ports:
          pg: 5432
        reuseExternal:
          port: 5432
        prerequisites:
          docker:
            command: command -v docker >/dev/null 2>&1
            skipIfReused: postgres
            hint: Install Docker and ensure the daemon is running.
        ready:
          command: docker exec plausible_db pg_isready -h 127.0.0.1 -U postgres
          timeout: 60s
        verify:
          select_one:
            command: docker exec plausible_db psql -U postgres -tAc "SELECT 1" | grep -qx 1
      prod:
        <<: *postgres_base
        command: docker run --rm --name plausible_db -e POSTGRES_PASSWORD="${POSTGRES_PASSWORD:-postgres}" -p 5432:5432 --volume=plausible_db_prod:/var/lib/postgresql/docker postgres:18

  clickhouse:
    environments:
      local: &clickhouse_base
        scope: repository
        command: |
          if [ -d "$PWD/.clickhouse_config" ]; then
            exec docker run --rm --name plausible_clickhouse -p 8123:8123 -p 9000:9000 --ulimit nofile=262144:262144 --env CLICKHOUSE_SKIP_USER_SETUP=1 --volume=plausible_clickhouse:/var/lib/clickhouse --volume="$PWD/.clickhouse_config:/etc/clickhouse-server/config.d" clickhouse/clickhouse-server:latest-alpine
          fi
          exec docker run --rm --name plausible_clickhouse -p 8123:8123 -p 9000:9000 --ulimit nofile=262144:262144 --env CLICKHOUSE_SKIP_USER_SETUP=1 --volume=plausible_clickhouse:/var/lib/clickhouse clickhouse/clickhouse-server:latest-alpine
        ports:
          http: 8123
          native: 9000
        reuseExternal:
          port: 8123
        prerequisites:
          docker:
            command: command -v docker >/dev/null 2>&1
            skipIfReused: clickhouse
            hint: Install Docker and ensure the daemon is running.
        ready:
          http: http://127.0.0.1:8123/ping
          status: 200
          bodyContains: Ok.
          timeout: 60s
        verify:
          select_one:
            http: "http://127.0.0.1:8123/?query=SELECT%201"
            status: 200
            bodyContains: "1"
      prod:
        <<: *clickhouse_base
        command: docker run --rm --name plausible_clickhouse -p 8123:8123 -p 9000:9000 --ulimit nofile=262144:262144 --env CLICKHOUSE_SKIP_USER_SETUP=1 --volume=plausible_clickhouse_prod:/var/lib/clickhouse clickhouse/clickhouse-server:25.11.5.8-alpine

  minio:
    environments:
      local:
        scope: repository
        command: |
          docker run --rm -p 10000:10000 -p 10001:10001 --name plausible_minio \
            pgsty/minio:RELEASE.2026-08-04T00-00-00Z@sha256:b6bfe7239bfc83fb90d31612d9704d86039dd714f7904b3f1ad68f211e602372 \
            server /data --address ":10000" --console-address ":10001" &
          MINIO_PID=$!
          trap 'docker stop plausible_minio >/dev/null 2>&1 || true; wait "$MINIO_PID" 2>/dev/null || true' INT TERM EXIT
          until docker exec plausible_minio mc alias set local http://localhost:10000 minioadmin minioadmin >/dev/null 2>&1; do
            kill -0 "$MINIO_PID" 2>/dev/null || exit 1
            sleep 1
          done
          docker exec plausible_minio sh -c 'mc mb --ignore-existing local/dev-exports && mc ilm add --expiry-days 7 local/dev-exports || true'
          docker exec plausible_minio sh -c 'mc mb --ignore-existing local/dev-imports && mc ilm add --expiry-days 7 local/dev-imports || true'
          docker exec plausible_minio sh -c 'mc mb --ignore-existing local/test-exports && mc ilm add --expiry-days 7 local/test-exports || true'
          docker exec plausible_minio sh -c 'mc mb --ignore-existing local/test-imports && mc ilm add --expiry-days 7 local/test-imports || true'
          wait "$MINIO_PID"
        route:
          appPort: 10000
        ports:
          console: 10001
        reuseExternal:
          port: 10000
        exports:
          s3Disabled: "false"
          s3Endpoint: "{{ origin }}"
        prerequisites:
          docker:
            command: command -v docker >/dev/null 2>&1
            skipIfReused: minio
            hint: Install Docker and ensure the daemon is running.
        ready:
          http: "{{ origin }}/minio/health/live"
          status: 200
          timeout: 60s
      disabled:
        exports:
          s3Disabled: "true"
          s3Endpoint: ""

  browserless:
    environments:
      local:
        scope: repository
        bind:
          edition: ee
        envPassthrough:
          - BROWSERLESS_TOKEN
        command: docker run --rm --name plausible_browserless -e "TOKEN=${BROWSERLESS_TOKEN:-dummy_token}" -p 3001:3000 ghcr.io/browserless/chromium
        route:
          appPort: 3001
        reuseExternal:
          port: 3001
        prerequisites:
          docker:
            command: command -v docker >/dev/null 2>&1
            skipIfReused: browserless
            hint: Install Docker and ensure the daemon is running.
        ready:
          tcp: 127.0.0.1:3001
          timeout: 60s

  tracker:
    environments:
      local:
        scope: worktree
        command: npm --prefix tracker start
        prepare:
          - tracker-deps
        route:
          appPort: 3000
        reuseExternal:
          port: 3000
        prerequisites:
          node:
            command: command -v node >/dev/null 2>&1 && command -v npm >/dev/null 2>&1
            hint: Install Node.js 24.22.1 (see .tool-versions).
        ready:
          tcp: 127.0.0.1:3000
          timeout: 30s
        verify:
          fixture_page:
            http: "{{ origin }}/manual.html"
            status: 200
            bodyContains: "Plausible Playwright tests"

  sso:
    environments:
      local:
        scope: repository
        bind:
          edition: ee
        envPassthrough:
          - SSO_INTEGRATION_ID
          - SSO_SERVER_URL
        command: |
          SERVER_URL="${SSO_SERVER_URL:-http://localhost:8000}"
          exec docker run --rm --name plausible_idp -p 8080:8080 \
            -e "SIMPLESAMLPHP_SP_ENTITY_ID=${SERVER_URL}/sso/${SSO_INTEGRATION_ID}" \
            -e "SIMPLESAMLPHP_SP_ASSERTION_CONSUMER_SERVICE=${SERVER_URL}/sso/saml/consume/${SSO_INTEGRATION_ID}" \
            -v "$PWD/extra/fixture/authsources.php:/var/www/simplesamlphp/config/authsources.php:ro" \
            kenchan0130/simplesamlphp
        route:
          appPort: 8080
        reuseExternal:
          port: 8080
        exports:
          samlAdapter: "real"
        prerequisites:
          docker:
            command: command -v docker >/dev/null 2>&1
            skipIfReused: sso
            hint: Install Docker and ensure the daemon is running.
          integration_id:
            command: test -n "${SSO_INTEGRATION_ID:-}"
            hint: Set SSO_INTEGRATION_ID=<integration_id> in the environment (see Makefile target `sso`).
        ready:
          http: "{{ origin }}/simplesaml/module.php/saml/idp/metadata.php"
          status: 200
          timeout: 60s

  mock-dns:
    environments:
      local:
        scope: repository
        bind:
          edition: ee
        envPassthrough:
          - SSO_DOMAIN_ID
        command: |
          domain_id="$SSO_DOMAIN_ID" envsubst < "$PWD/extra/fixture/Corefile.template" > "$PWD/extra/fixture/Corefile.gen.${SSO_DOMAIN_ID}"
          exec docker run --rm --name plausible_mock_dns -p 5354:53/udp \
            -v "$PWD/extra/fixture/Corefile.gen.${SSO_DOMAIN_ID}:/Corefile:ro" \
            coredns/coredns:latest -conf Corefile
        ports:
          dns: 5354
        prerequisites:
          docker:
            command: command -v docker >/dev/null 2>&1
            hint: Install Docker and ensure the daemon is running.
          envsubst:
            command: command -v envsubst >/dev/null 2>&1
            hint: Install gettext (envsubst) to render extra/fixture/Corefile.template.
          domain_id:
            command: test -n "${SSO_DOMAIN_ID:-}"
            hint: Set SSO_DOMAIN_ID=<domain_id> in the environment (see Makefile target `mock-dns`).

  app:
    environments:
      dev: &app_base
        scope: run
        bind:
          edition: ee
        command: mix phx.server
        envFiles:
          - config/.env.dev
        env:
          MIX_ENV: dev
          CLICKHOUSE_DATABASE_URL: "http://127.0.0.1:{{ services.clickhouse.ports.http }}/plausible_events_db"
          S3_DISABLED: "{{ services.minio?.exports.s3Disabled ?? null }}"
          S3_ENDPOINT: "{{ services.minio?.exports.s3Endpoint ?? null }}"
          BROWSERLESS_ENDPOINT: "{{ services.browserless?.origin ?? null }}"
          SSO_SAML_ADAPTER: "{{ services.sso?.exports.samlAdapter ?? null }}"
        route:
          appPort: 8000
          portVar: HTTP_PORT
        dependsOn:
          - postgres
          - clickhouse
        prepare:
          - mix-deps
          - assets-deps
          - tracker-deps
          - tracker-build
        beforeStart:
          - db-setup
          - download-geodb
        prerequisites:
          elixir:
            command: command -v mix >/dev/null 2>&1 && command -v elixir >/dev/null 2>&1
            hint: Install Erlang 28.5.0.9 and Elixir 1.20.5-otp-28 (see .tool-versions).
          node:
            command: command -v node >/dev/null 2>&1 && command -v npm >/dev/null 2>&1
            hint: Install Node.js 24.22.1 (see .tool-versions).
        ready:
          http: "{{ origin }}/api/system/health/ready"
          status: 200
          json:
            postgres: ok
            clickhouse: ok
            sites_cache: ok
          timeout: 300s
        verify:
          live:
            http: "{{ origin }}/api/system/health/live"
            status: 200
            json:
              ok: true
          ready:
            http: "{{ origin }}/api/system/health/ready"
            status: 200
            json:
              postgres: ok
              clickhouse: ok
              sites_cache: ok
              sessions: ok
          system_info:
            http: "{{ origin }}/api/system"
            status: 200
            json:
              build:
                $exists: true
              geo_database:
                $exists: true
          login_page:
            http: "{{ origin }}/login"
            status: 200
            bodyContains: "Sign in"
          register_liveview:
            http: "{{ origin }}/register"
            status: 200
            bodyContains: "data-phx-main"
        links:
          ready:
            label: Health (ready)
            url: "{{ origin }}/api/system/health/ready"
          live:
            label: Health (live)
            url: "{{ origin }}/api/system/health/live"
          info:
            label: System info
            url: "{{ origin }}/api/system"
      ce_dev:
        <<: *app_base
        bind:
          edition: ce
        envFiles:
          - config/.env.dev
          - config/.env.ce_dev
        env:
          MIX_ENV: ce_dev
          CLICKHOUSE_DATABASE_URL: "http://127.0.0.1:{{ services.clickhouse.ports.http }}/plausible_ce_events_db"
          S3_DISABLED: "{{ services.minio?.exports.s3Disabled ?? null }}"
          S3_ENDPOINT: "{{ services.minio?.exports.s3Endpoint ?? null }}"
          BROWSERLESS_ENDPOINT: "{{ services.browserless?.origin ?? null }}"
          SSO_SAML_ADAPTER: "{{ services.sso?.exports.samlAdapter ?? null }}"
        route:
          appPort: 8100
          portVar: HTTP_PORT
      e2e:
        <<: *app_base
        bind:
          edition: ee
        envFiles:
          - config/.env.e2e_test
        env:
          MIX_ENV: e2e_test
          CLICKHOUSE_DATABASE_URL: "http://127.0.0.1:{{ services.clickhouse.ports.http }}/plausible_e2e"
          S3_DISABLED: "{{ services.minio?.exports.s3Disabled ?? null }}"
          S3_ENDPOINT: "{{ services.minio?.exports.s3Endpoint ?? null }}"
          BROWSERLESS_ENDPOINT: "{{ services.browserless?.origin ?? null }}"
          SSO_SAML_ADAPTER: "{{ services.sso?.exports.samlAdapter ?? null }}"
        route:
          appPort: 8111
          portVar: HTTP_PORT
      load:
        <<: *app_base
        bind:
          edition: ee
        command: mix do phx.digest, phx.server
        envFiles:
          - config/.env.load
        env:
          MIX_ENV: load
          ERL_FLAGS: "-emu_type lcnt +Mdai max"
          CLICKHOUSE_DATABASE_URL: "http://127.0.0.1:{{ services.clickhouse.ports.http }}/plausible_events_db"
          S3_DISABLED: "{{ services.minio?.exports.s3Disabled ?? null }}"
          S3_ENDPOINT: "{{ services.minio?.exports.s3Endpoint ?? null }}"
          BROWSERLESS_ENDPOINT: "{{ services.browserless?.origin ?? null }}"
          SSO_SAML_ADAPTER: "{{ services.sso?.exports.samlAdapter ?? null }}"
        route:
          appPort: 8000
          portVar: HTTP_PORT
        prerequisites:
          elixir:
            command: command -v mix >/dev/null 2>&1 && command -v elixir >/dev/null 2>&1
            hint: Install Erlang 28.5.0.9 and Elixir 1.20.5-otp-28 (see .tool-versions).
          node:
            command: command -v node >/dev/null 2>&1 && command -v npm >/dev/null 2>&1
            hint: Install Node.js 24.22.1 (see .tool-versions).
          otp_lcnt:
            command: erl -noshell -eval 'halt(case erlang:system_info(emu_type) of lcnt -> 0; _ -> 1 end).'
            hint: Load testing requires OTP built with --enable-lock-counter (see Makefile target `loadtest-server`).
```
