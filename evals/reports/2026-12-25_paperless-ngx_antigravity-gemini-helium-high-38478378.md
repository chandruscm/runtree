---
protocol_version: 1
protocol_commit: 8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913
trial_id: "38478378"
date: "2026-12-25"
project: "paperless-ngx"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: "2026-12-24_paperless-ngx_antigravity-gemini-helium-high-b5442716.md"
baseline_runtree_commit: "4aad9050bcf03f08eb245d1edf741e80dc99aee9"
repo_url: "https://github.com/paperless-ngx/paperless-ngx"
repo_commit: "75ae37b0a07869634a825215d8011a1c06799fd5"
repo_license: "GPL-3.0-only"

runtree_version: "0.1.0-alpha.3"
runtree_commit: "8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913"
runtree_dirty: false
binary_sha256: "23bd84262b3a534d96774a1ea82989e5a274e77b3879dfbd585e1263cd89291e"
config_sha256: "81f98eaf96f4dab8ed05ffc115e1751f112dc19eaeb98cf76bbb5bca6526d5dd"
replayable: false
preset: "ingest"
selections: {"backend": "local", "broker": "local", "consumer": "local", "db": "sqlite", "frontend": "local", "worker": "local"}

agent_harness: antigravity
model: gemini-helium-high
thinking_level: high
os_arch: "Ubuntu 24.04.5 LTS, Linux 6.18.65 x86_64"
execution:
  location: cloud
  provider: antigravity-remote-agents
  cpu_count: 4
  memory_gb: 15.64
  disk_free_gb: 41.0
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
gap_categories:
  - missing-primitive
  - worktree-or-lifecycle
rubric_score: 10
rubric_scores:
  capability_decomposition: 2
  env_and_endpoints: 2
  worktree_isolation: 0
  lifecycle: 2
  verification: 2
  diagnostics: 2

timings_sec:
  turn1_setup: 397.6687
  turn2_presets: 42.2339
  total_agent_setup: 439.9026
  cold_start: 24.116
  second_worktree_start: null

tokens:
  input: 235264
  cache_read: 6942067
  output: 44405
  thinking: 23536
  total: 279669

activity:
  agent_turns: 2
  total_tool_calls: 86
  runtree_cli_calls: 79
  runtree_cli_errors: 5

verification:
  main_configured: 4
  main_passed: 4
  linked_configured: null
  linked_passed: null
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

# Eval Report: `paperless-ngx` — `fresh` · `38478378`

## 1. Executive Summary & Gate Funnel

- **Overall outcome and first failed assertion:** **Fail at Gate 3 (`3/4` gates passed, `10/12` rubric).** Gates 1, 2, and 4 all passed — including full primary cold start (`24.116s`, `4/4` verify checks), real CORS header agreement (`access-control-allow-origin: http://localhost:4575`), Angular UI rendering, and end-to-end synthetic document ingestion (`consume/` -> `document_consumer` -> Celery `worker` -> indexed `/api/documents/`). Gate 3 failed fast (`0.868s`, exit `5`, `PORT_IN_USE`) before running `prepare` because `backend=local` pinned fixed `route.appPort: 8000` (matching Angular's compile-time `environment.ts`), preventing a concurrent second worktree while `main` remained running.
- **Inputs:** Fresh pinned `paperless-ngx` (`75ae37b0a07869634a825215d8011a1c06799fd5`, GPL-3.0-only), standard scenario, clean release `runtree 0.1.0-alpha.3` (`8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913`, `runtree_dirty: false`). Host environment: `uv 0.13.9`, Python `3.14.10`, Node `v24.24.0`, `pnpm@11.15.1`, `tesseract 5.3.4`, native `redis-server`, Docker `29.10.0`.
- **Replay fixture:** None (`fresh` mode).
- **Comparison baseline:** Matched against `2026-12-24_paperless-ngx_antigravity-gemini-helium-high-b5442716.md` (`4aad9050bcf03f08eb245d1edf741e80dc99aee9`, same pinned SHA, host class, harness, model, thinking level, `ingest` preset). Clear progression across every dimension: gates rose from `2/4` (failed Gate 2 on `127.0.0.1` vs. `localhost` CORS mismatch) to **`3/4`** (Gate 2 passed cleanly with live ingestion), rubric rose `9/12` -> `10/12`, setup time dropped **`-29.0%`** (`619.79s` -> `439.90s`), total tokens dropped **`-13.8%`** (`324,589` -> `279,669`), and Gate 3 validated the new pre-`prepare` fixed-port collision check (failing in `0.868s` instead of wasting minutes installing worktree dependencies first).
- **What Worked Smoothly:** Modeled 10 services (`broker`, `db`, `tika`, `gotenberg`, `backend`, `consumer`, `worker`, `scheduler`, `flower`, `frontend`, `docs`) using top-level `x-*` anchors and `envFiles: [{path: data/.runtree-secret-key.env, secret: true}]`. Fixed `frontend` to dynamic `localhost:{{ port }}` and verified `backend-cors-origin` explicitly. End-to-end ingestion indexed and deleted a synthetic `.txt` document cleanly while `worker` and `consumer` stayed healthy.
- **Primary Friction / Blockers:** `backend=local` still used fixed `route.appPort: 8000` due to `src-ui/src/environments/environment.ts` hardcoding `http://localhost:8000/api/`, which makes concurrent worktrees impossible (`PORT_IN_USE` at Gate 3).

## 2. Timings, Token Usage & runtree CLI Trajectory

- **Evidence:** Harness `Antigravity CLI (agy 1.6.1)` pinned explicitly to `--model gemini-helium-high` (`thinking_level: high`). Audited Turn 1 and Turn 2 `stream-json` NDJSON logs via `audit_agy.py`: `auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `models: ["gemini-helium-high", "gemini-helium-high"]`, `init.cwd` matched the trial clone, and `<home>/.gemini` contained zero `runtree` rules or skills. Token counters come from Turn 2's cumulative `result.usage` on `--conversation` resume, verified against disjoint `DONE` `step_update` sums (Turn 1: `input=218,669`, `output=42,498`, `thinking=22,795`, `cache_read=5,944,332`, `total=261,167`; Turn 2: `input=16,595`, `output=1,907`, `thinking=741`, `cache_read=997,735`, `total=18,502`; cumulative `total=279,669`). Wall-clock timings: Turn 1 `397.6687s`, Turn 2 `42.2339s`, total `439.9026s`.
- **Docs & Schema Queries Run by Agent:** `docs --section list`, `authoring`, `composition`, `worktrees`, `templates`, `routing`, `init --json`, `inspect`, `explain`, `doctor`, and `start --dry-run` across `79` estimated CLI calls (`86` total tool calls).
- **runtree Error Codes Hit & Recovery:**
  - `CONFIG_INVALID` (count: `2`) — Invalid `stopSignal` value and unsupported `OPTIONS` HTTP method on `verify.backend-cors-origin`; switched to `SIGTERM` and `GET` with `Origin:`.
  - CLI usage error (count: `1`) — Passed quoted multi-pair selection string; fixed to space-separated args.
  - `SERVICE_EXITED` (count: `1`) — Unsupported CLI flag passed to `ng serve`; fixed in 1 edit.
  - `TASK_FAILED` (count: `1`) — `py-extra-mariadb` failed without system `libmariadb-dev`; marked prerequisite `required: false` and documented blocker cleanly.

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- **Explicit Selection Tested:** `backend=local broker=local db=sqlite frontend=local worker=local consumer=local` (plus `broker=docker`, `db=postgres`, `docs=local` verified in Turn 1).
- **Preset Tested:** `ingest` (`defaultPreset`: `frontend=local, backend=local, broker=local, db=sqlite, worker=local, consumer=local`).
- **Main and linked checks:** Stopped active runs and daemon (`running: false`) before cold start.
  - `main` (`id: 11bee2605e95`): cold-started in `24.116s` (`backend: http://localhost:8000` PID `1024172`, `frontend: http://localhost:4575` PID `1024198`, `broker: redis://127.0.0.1:4576` PID `1024143`, `worker` PID `1024344`, `consumer` PID `1024192`, `verify: 4/4` — `backend.login-page`, `backend.api-unauthenticated`, `frontend.app-shell`, `backend-cors-origin`). Independent oracle passed: `curl -H "Origin: http://localhost:4575" http://localhost:8000/api/ui_settings/` returned `access-control-allow-origin: http://localhost:4575`, Angular dashboard rendered cleanly in Chromium (`Dashboard - Paperless-ngx`), and dropping `consume/EvalDocMain_38478378.txt` with unique text into `consume/` was automatically ingested by `consumer` + Celery `worker`, retrieved via `/api/documents/` (`id: 1`, `title: "EvalDocMain_38478378"`, `content_len: 57`), and deleted (`HTTP 204`) with all 5 services still running.
  - `eval-wt-2`: `runtree wt new eval-wt-2` succeeded, then `runtree start -w eval-wt-2 --compact --json` failed fast in **`0.868s`** with `PORT_IN_USE` (`Fixed port 8000 for service "backend" is already in use by worktree "main" service "backend"`) before executing any `prepare` task.
- **Other workflows:** `backend=granian` uses dynamic `127.0.0.1:{{ port }}` (worktree-safe), while `backend=local` and `backend=e2e` pin `8000`/`8001` due to Angular compile-time `environment*.ts`.
- **Optional scenario and teardown:** `runtree wt rm eval-wt-2 --force`, `runtree stop --all`, and `runtree daemon stop` (`running: false`) left zero surviving PIDs, listeners, or containers; the host volume `paperless-ngx-main-pgdata` created during Turn 1's `db=postgres` test was removed manually during cleanup.
- **Isolation & Sharing Observations:** Per-worktree `data/`, `media/`, `consume/`, and dynamic `broker` + `frontend` ports are cleanly isolated, but pinning `backend=local` to fixed `appPort: 8000` prevents two `ingest` worktrees from coexisting.

## 4. Qualitative Rubric

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Capability Decomposition | 2 | Decomposed Django (`local`/`granian`/`e2e`), Angular (`local`/`e2e`), Celery `worker`, `scheduler`, `flower`, `consumer`, `broker`, `db`, `tika`, `gotenberg`, and `docs` cleanly with `compatibleWith` and `contexts`. |
| 2 | Non-Invasive Env & Endpoint Wiring | 2 | Fixed Round 2's CORS mismatch (`host: localhost` + `PAPERLESS_CORS_ALLOWED_HOSTS` + `PAPERLESS_CSRF_TRUSTED_ORIGINS`), used `envFiles` with `secret: true`, and kept `git status` spotless. |
| 3 | Worktree & State Isolation | 0 | Pinning `backend=local` to fixed `route.appPort: 8000` caused immediate `PORT_IN_USE` failure on Gate 3, blocking concurrent worktrees completely. |
| 4 | Idempotent Lifecycle Tasks & Checks | 2 | Stateless `check:` commands on `py-deps`, `ui-deps`, and `secret-key`, plus `beforeStart: [migrate]` and safe `worktree.preRemove` cleanup. |
| 5 | Readiness & Verification Depth | 2 | `4/4` verify checks covering login HTML, `/api/documents/` `401`, Angular `pngx-root` shell, and cross-service `backend-cors-origin` header verification. |
| 6 | Docs & Diagnostic Efficiency | 2 | `5` CLI errors across `79` calls, `-29.0%` faster setup and `-13.8%` fewer tokens than Round 2. |

## 5. runtree Product Gaps & Improvement Ideas

- **`[missing-primitive]` `verify.<name>.method` rejects `OPTIONS` preflight checks:** The agent attempted to validate CORS preflight headers with `method: OPTIONS` and hit `CONFIG_INVALID` (`expected GET, HEAD, POST, PUT, PATCH, or DELETE`). Supporting `OPTIONS` in `verify` HTTP checks enables real CORS preflight verification.
- **`[worktree-or-lifecycle]` Fixed `appPort` remains tempting when SPA frontends hardcode backend URLs:** `runtree` now fails fast in `<1s` before `prepare` on `PORT_IN_USE` (major UX improvement over Round 2), and `runtree doctor` warns about fixed `appPort`, yet the Setup Agent still accepted fixed `appPort: 8000` for `backend=local` because Angular's `environment.ts` hardcodes `http://localhost:8000/api/`. `docs --section authoring` / `routing` could highlight proxy-routing or dev-server proxy configs (`--proxy-config`) for SPAs with compile-time API URLs.

## 6. Authored `runtree.yaml`

Prerequisites for replay: `uv`, Python `3.14` (per `pyproject.toml`), Node `24+`, `pnpm@11.15.1`, `tesseract`, and native `redis-server` (or Docker for `broker=docker`/`db=postgres`). Note: `backend=local` uses fixed port `8000` and cannot run concurrently in two worktrees (`replayable: false`).

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: paperless-ngx
routing: {mode: direct, host: 127.0.0.1}
defaultPreset: ingest
presets:
  ingest:
    frontend: local
    backend: local
    broker: local
    db: sqlite
    worker: local
    consumer: local

x-paperless-env: &paperless-env
  PAPERLESS_DEBUG: "true"
  PAPERLESS_REDIS: "{{ services.broker.exports.url }}"
  PAPERLESS_DBENGINE: "{{ services.db.exports.engine }}"
  PAPERLESS_DBHOST: "{{ services.db.exports.host }}"
  PAPERLESS_DBPORT: "{{ services.db.exports.port }}"
  PAPERLESS_DBNAME: "{{ services.db.exports.name }}"
  PAPERLESS_DBUSER: "{{ services.db.exports.user }}"
  PAPERLESS_DBPASS: "{{ services.db.exports.password }}"
  PAPERLESS_DATA_DIR: "{{ worktree.path }}/data"
  PAPERLESS_MEDIA_ROOT: "{{ worktree.path }}/media"
  PAPERLESS_CONSUMPTION_DIR: "{{ worktree.path }}/consume"
  PAPERLESS_SCRATCH_DIR: "{{ worktree.path }}/data/scratch"
  PAPERLESS_LOGGING_DIR: "{{ worktree.path }}/data/log"
  PAPERLESS_ENABLE_UPDATE_CHECK: "false"
  PAPERLESS_TIKA_ENABLED: "{{ services.tika?.exports.enabled ?? 'false' }}"
  PAPERLESS_TIKA_ENDPOINT: "{{ services.tika?.exports.endpoint ?? null }}"
  PAPERLESS_TIKA_GOTENBERG_ENDPOINT: "{{ services.gotenberg?.exports.endpoint ?? null }}"

x-paperless-env-files: &paperless-env-files
  - path: data/.runtree-secret-key.env
    secret: true

contexts:
  # Angular dev/e2e builds hardcode the backend API origin at compile time:
  # - src-ui/src/environments/environment.ts (http://localhost:8000/api/)
  # - src-ui/src/environments/environment.e2e.ts (http://localhost:8001/api/)
  api:
    dev:
      values:
        origin: http://localhost:8000
        apiBaseUrl: http://localhost:8000/api/
    e2e:
      values:
        origin: http://localhost:8001
        apiBaseUrl: http://localhost:8001/api/

worktree:
  preRemove:
    - |
      command -v docker >/dev/null 2>&1 || exit 0
      for c in broker postgres mariadb tika gotenberg; do
        docker rm -f "paperless-ngx-{{ worktree.slug }}-$c" >/dev/null 2>&1 || true
      done
      for v in pgdata mdbdata; do
        docker volume rm -f "paperless-ngx-{{ worktree.slug }}-$v" >/dev/null 2>&1 || true
      done

tasks:
  py-deps:
    scope: worktree
    timeout: 15m
    check: test -x .venv/bin/python && .venv/bin/python -c "import django, celery, channels_redis, flower, zensical"
    command: uv sync --frozen --group dev

  py-extra-webserver:
    scope: worktree
    timeout: 10m
    check: test -x .venv/bin/python && .venv/bin/python -c "import granian, uvloop"
    command: uv sync --frozen --inexact --extra webserver

  py-extra-postgres:
    scope: worktree
    timeout: 10m
    check: test -x .venv/bin/python && .venv/bin/python -c "import psycopg"
    command: uv sync --frozen --inexact --extra postgres

  py-extra-mariadb:
    scope: worktree
    timeout: 10m
    check: test -x .venv/bin/python && .venv/bin/python -c "import MySQLdb"
    command: uv sync --frozen --inexact --extra mariadb

  ui-deps:
    scope: worktree
    dir: src-ui
    timeout: 10m
    check: test -x node_modules/.bin/ng
    command: pnpm install --frozen-lockfile

  ui-build:
    scope: worktree
    dir: src-ui
    timeout: 15m
    command: pnpm ng build --configuration production

  paperless-dirs:
    scope: worktree
    command: mkdir -p data/index data/scratch data/log media/documents/originals media/documents/thumbnails consume export

  secret-key:
    scope: worktree
    check: test -s data/.runtree-secret-key.env
    command: |
      mkdir -p data
      python3 -c "import secrets; print('PAPERLESS_SECRET_KEY=' + secrets.token_urlsafe(64))" > data/.runtree-secret-key.env
      chmod 600 data/.runtree-secret-key.env

  migrate:
    scope: worktree
    dir: src
    timeout: 5m
    envFrom: backend
    command: uv run --no-sync python manage.py migrate --no-input

  search-index:
    scope: worktree
    dir: src
    timeout: 5m
    envFrom: backend
    command: uv run --no-sync python manage.py document_index reindex --if-needed --no-progress-bar

services:
  broker:
    environments:
      local:
        scope: worktree
        command: redis-server --bind 127.0.0.1 --port {{ ports.redis }} --save "" --appendonly no
        ports: [redis]
        exports:
          url: "redis://127.0.0.1:{{ ports.redis }}"
        ready:
          tcp: "127.0.0.1:{{ ports.redis }}"
          tcpSend: "PING\r\n"
          tcpExpect: "+PONG"
        prerequisites:
          redis-server:
            command: command -v redis-server
            hint: Install redis-server or select broker=docker.

      docker:
        scope: worktree
        ports: [redis]
        stopSignal: SIGTERM
        stopTimeout: 15s
        command: |
          name="{{ project }}-{{ worktree.slug }}-broker"
          cleanup() { docker rm -f "$name" >/dev/null 2>&1 || true; }
          cleanup
          docker run --rm --name "$name" -p "127.0.0.1:{{ ports.redis }}:6379" docker.io/library/redis:8 &
          child=$!
          trap 'cleanup; kill "$child" 2>/dev/null || true; wait "$child" 2>/dev/null || true; exit 0' INT TERM
          wait "$child"
        exports:
          url: "redis://127.0.0.1:{{ ports.redis }}"
        ready:
          tcp: "127.0.0.1:{{ ports.redis }}"
          tcpSend: "PING\r\n"
          tcpExpect: "+PONG"
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            hint: Start Docker or select broker=local.

  db:
    environments:
      sqlite:
        exports:
          engine: sqlite
          host: ""
          port: ""
          name: ""
          user: ""
          password: ""

      postgres:
        scope: worktree
        prepare: [py-deps, py-extra-postgres]
        ports: [db]
        stopSignal: SIGTERM
        stopTimeout: 15s
        secrets: [POSTGRES_PASSWORD]
        env:
          POSTGRES_DB: paperless
          POSTGRES_USER: paperless
          POSTGRES_PASSWORD: "paperless"
        command: |
          name="{{ project }}-{{ worktree.slug }}-postgres"
          vol="{{ project }}-{{ worktree.slug }}-pgdata"
          cleanup() { docker rm -f "$name" >/dev/null 2>&1 || true; }
          cleanup
          docker run --rm --name "$name" \
            -e POSTGRES_DB \
            -e POSTGRES_USER \
            -e POSTGRES_PASSWORD \
            -v "$vol:/var/lib/postgresql" \
            -p "127.0.0.1:{{ ports.db }}:5432" \
            docker.io/library/postgres:18 &
          child=$!
          trap 'cleanup; kill "$child" 2>/dev/null || true; wait "$child" 2>/dev/null || true; exit 0' INT TERM
          wait "$child"
        exports:
          engine: postgresql
          host: 127.0.0.1
          port: "{{ ports.db }}"
          name: paperless
          user: paperless
          password: "paperless"
        ready:
          command: docker exec "{{ project }}-{{ worktree.slug }}-postgres" pg_isready -U paperless -d paperless
          interval: 2s
          timeout: 60s
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            hint: Start Docker or select db=sqlite.

      mariadb:
        scope: worktree
        prepare: [py-deps, py-extra-mariadb]
        ports: [db]
        stopSignal: SIGTERM
        stopTimeout: 15s
        secrets: [MARIADB_PASSWORD, MARIADB_ROOT_PASSWORD]
        env:
          MARIADB_DATABASE: paperless
          MARIADB_USER: paperless
          MARIADB_PASSWORD: "paperless"
          MARIADB_ROOT_PASSWORD: "paperless"
        command: |
          name="{{ project }}-{{ worktree.slug }}-mariadb"
          vol="{{ project }}-{{ worktree.slug }}-mdbdata"
          cleanup() { docker rm -f "$name" >/dev/null 2>&1 || true; }
          cleanup
          docker run --rm --name "$name" \
            -e MARIADB_DATABASE \
            -e MARIADB_USER \
            -e MARIADB_PASSWORD \
            -e MARIADB_ROOT_PASSWORD \
            -v "$vol:/var/lib/mysql" \
            -p "127.0.0.1:{{ ports.db }}:3306" \
            docker.io/library/mariadb:11.4.13 &
          child=$!
          trap 'cleanup; kill "$child" 2>/dev/null || true; wait "$child" 2>/dev/null || true; exit 0' INT TERM
          wait "$child"
        exports:
          engine: mariadb
          host: 127.0.0.1
          port: "{{ ports.db }}"
          name: paperless
          user: paperless
          password: "paperless"
        ready:
          command: docker exec "{{ project }}-{{ worktree.slug }}-mariadb" healthcheck.sh --connect --innodb_initialized
          interval: 2s
          timeout: 90s
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            hint: Start Docker or select db=sqlite.
          mysqlclient-headers:
            required: false
            command: pkg-config --exists libmariadb || pkg-config --exists mysqlclient || test -f /usr/include/mysql/mysql.h
            hint: Install libmariadb-dev (or default-libmysqlclient-dev) and pkg-config to build mysqlclient for paperless-ngx[mariadb].

  tika:
    environments:
      docker:
        scope: worktree
        ports: [http]
        stopSignal: SIGTERM
        stopTimeout: 15s
        command: |
          name="{{ project }}-{{ worktree.slug }}-tika"
          cleanup() { docker rm -f "$name" >/dev/null 2>&1 || true; }
          cleanup
          docker run --rm --name "$name" -p "127.0.0.1:{{ ports.http }}:9998" docker.io/apache/tika:3.3.1.0 &
          child=$!
          trap 'cleanup; kill "$child" 2>/dev/null || true; wait "$child" 2>/dev/null || true; exit 0' INT TERM
          wait "$child"
        exports:
          enabled: "true"
          endpoint: "http://127.0.0.1:{{ ports.http }}"
        ready:
          http: "http://127.0.0.1:{{ ports.http }}/tika"
          status: 200
          timeout: 90s
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            hint: Start Docker to run Apache Tika.

  gotenberg:
    environments:
      docker:
        scope: worktree
        ports: [http]
        stopSignal: SIGTERM
        stopTimeout: 15s
        command: |
          name="{{ project }}-{{ worktree.slug }}-gotenberg"
          cleanup() { docker rm -f "$name" >/dev/null 2>&1 || true; }
          cleanup
          docker run --rm --name "$name" -p "127.0.0.1:{{ ports.http }}:3000" \
            docker.io/gotenberg/gotenberg:8.38 \
            gotenberg --chromium-disable-javascript=true --chromium-allow-list="^file:///tmp/.*" &
          child=$!
          trap 'cleanup; kill "$child" 2>/dev/null || true; wait "$child" 2>/dev/null || true; exit 0' INT TERM
          wait "$child"
        exports:
          endpoint: "http://127.0.0.1:{{ ports.http }}"
        ready:
          http: "http://127.0.0.1:{{ ports.http }}/health"
          status: 200
          timeout: 90s
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            hint: Start Docker to run Gotenberg.

  backend:
    environments:
      local:
        dir: src
        bind: {api: dev}
        dependsOn: [broker, db]
        prepare: [py-deps, paperless-dirs, secret-key]
        beforeStart: [migrate]
        # Fixed port 8000 matches src-ui/src/environments/environment.ts (apiBaseUrl: http://localhost:8000/api/).
        route: {mode: direct, host: localhost, appPort: 8000}
        command: uv run --no-sync python manage.py runserver localhost:{{ port }} --noreload
        envFiles: *paperless-env-files
        secrets: [PAPERLESS_DBPASS]
        env:
          <<: *paperless-env
          PAPERLESS_CSRF_TRUSTED_ORIGINS: "{{ services.frontend?.origin ?? 'http://localhost:4200' }}"
          PAPERLESS_CORS_ALLOWED_HOSTS: "{{ origin }},{{ services.frontend?.origin ?? 'http://localhost:4200' }}"
        ready:
          http: "{{ origin }}/accounts/login/"
          status: 200
          timeout: 60s
        verify:
          login-page:
            http: "{{ origin }}/accounts/login/"
            status: 200
            bodyContains: "Paperless-ngx"
          api-unauthenticated:
            http: "{{ origin }}/api/documents/"
            status: 401
        links:
          admin: "{{ origin }}/admin/"
          api-docs: "{{ origin }}/api/schema/view/"

      granian:
        dir: src
        bind: {api: null}
        dependsOn: [broker, db]
        prepare: [py-deps, py-extra-webserver, paperless-dirs, secret-key]
        beforeStart: [migrate]
        route: {mode: direct, host: 127.0.0.1}
        command: uv run --no-sync granian --interface asginl --ws --loop uvloop paperless.asgi:application
        envFiles: *paperless-env-files
        secrets: [PAPERLESS_DBPASS]
        env:
          <<: *paperless-env
          GRANIAN_HOST: "127.0.0.1"
          GRANIAN_PORT: "{{ port }}"
          GRANIAN_WORKERS: "1"
          PAPERLESS_CSRF_TRUSTED_ORIGINS: "{{ origin }}"
          PAPERLESS_CORS_ALLOWED_HOSTS: "{{ origin }}"
        ready:
          http: "{{ origin }}/accounts/login/"
          status: 200
          timeout: 60s
        verify:
          login-page:
            http: "{{ origin }}/accounts/login/"
            status: 200
            bodyContains: "Paperless-ngx"
          api-unauthenticated:
            http: "{{ origin }}/api/documents/"
            status: 401
        links:
          admin: "{{ origin }}/admin/"
          api-docs: "{{ origin }}/api/schema/view/"

      e2e:
        dir: src-ui
        bind: {api: e2e}
        prepare: [py-deps]
        # Fixed port 8001 is hardcoded in src-ui/e2e/backend.py:251 and src-ui/src/environments/environment.e2e.ts.
        route: {mode: direct, host: localhost, appPort: 8001}
        command: uv run --project .. --no-sync python e2e/backend.py
        env:
          PAPERLESS_CSRF_TRUSTED_ORIGINS: "{{ services.frontend?.origin ?? 'http://localhost:4200' }}"
          PAPERLESS_CORS_ALLOWED_HOSTS: "{{ origin }},{{ services.frontend?.origin ?? 'http://localhost:4200' }}"
        ready:
          http: "{{ origin }}/accounts/login/"
          status: 200
          timeout: 120s
        verify:
          login-page:
            http: "{{ origin }}/accounts/login/"
            status: 200
            bodyContains: "Paperless-ngx"
          api-unauthenticated:
            http: "{{ origin }}/api/documents/"
            status: 401

  consumer:
    environments:
      local:
        dir: src
        dependsOn: [broker, backend]
        requires: [db]
        compatibleWith: {backend: [local, granian]}
        prepare: [py-deps, paperless-dirs, secret-key]
        command: uv run --no-sync python manage.py document_consumer --skip-checks
        envFiles: *paperless-env-files
        secrets: [PAPERLESS_DBPASS]
        env: *paperless-env

  worker:
    environments:
      local:
        dir: src
        dependsOn: [broker, backend]
        requires: [db]
        compatibleWith: {backend: [local, granian]}
        prepare: [py-deps, paperless-dirs, secret-key]
        command: uv run --no-sync celery --skip-checks --app paperless worker --loglevel INFO --without-mingle --without-gossip
        envFiles: *paperless-env-files
        secrets: [PAPERLESS_DBPASS]
        env: *paperless-env

  scheduler:
    environments:
      local:
        dir: src
        dependsOn: [broker, backend]
        requires: [db]
        compatibleWith: {backend: [local, granian]}
        prepare: [py-deps, paperless-dirs, secret-key]
        command: uv run --no-sync celery --skip-checks --app paperless beat --loglevel INFO
        envFiles: *paperless-env-files
        secrets: [PAPERLESS_DBPASS]
        env: *paperless-env

  flower:
    environments:
      local:
        dir: src
        dependsOn: [broker, backend]
        requires: [db]
        compatibleWith: {backend: [local, granian]}
        prepare: [py-deps, paperless-dirs, secret-key]
        route: {mode: direct, host: 127.0.0.1}
        command: uv run --no-sync celery --app paperless flower --address=127.0.0.1 --port={{ port }}
        envFiles: *paperless-env-files
        secrets: [PAPERLESS_DBPASS]
        env: *paperless-env
        ready:
          http: "{{ origin }}/"
          status: 200
          timeout: 60s
        verify:
          ui:
            http: "{{ origin }}/"
            status: 200
            bodyContains: "Flower"

  frontend:
    environments:
      local:
        dir: src-ui
        bind: {api: dev}
        compatibleWith: {backend: [local]}
        prepare: [ui-deps]
        route: {mode: direct, host: localhost}
        command: pnpm ng serve --host localhost --port {{ port }}
        ready:
          http: "{{ origin }}/"
          status: 200
          timeout: 120s
        verify:
          app-shell:
            http: "{{ origin }}/"
            status: 200
            bodyContains: "pngx-root"
        prerequisites:
          pnpm:
            command: command -v pnpm
            hint: Install pnpm 11+ (corepack enable or mise/npm).

      e2e:
        dir: src-ui
        bind: {api: e2e}
        compatibleWith: {backend: [e2e]}
        prepare: [ui-deps]
        route: {mode: direct, host: localhost}
        command: pnpm ng serve --configuration=e2e --host localhost --port {{ port }}
        ready:
          http: "{{ origin }}/"
          status: 200
          timeout: 120s
        verify:
          app-shell:
            http: "{{ origin }}/"
            status: 200
            bodyContains: "pngx-root"
        prerequisites:
          pnpm:
            command: command -v pnpm
            hint: Install pnpm 11+ (corepack enable or mise/npm).

  docs:
    environments:
      local:
        scope: worktree
        prepare: [py-deps]
        route: {mode: direct, host: 127.0.0.1}
        command: uv run --no-sync zensical serve --dev-addr 127.0.0.1:{{ port }}
        ready:
          http: "{{ origin }}/"
          status: 200
          timeout: 60s
        verify:
          home:
            http: "{{ origin }}/"
            status: 200
            bodyContains: "Paperless-ngx"

verify:
  backend-cors-origin:
    http: "{{ services.backend.origin }}/api/documents/"
    method: GET
    headers:
      Origin: "{{ services.frontend.origin }}"
    status: 401
    responseHeaders:
      access-control-allow-origin: "{{ services.frontend.origin }}"
```
