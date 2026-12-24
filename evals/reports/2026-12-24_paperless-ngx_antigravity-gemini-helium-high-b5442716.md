---
protocol_version: 1
protocol_commit: 4aad9050bcf03f08eb245d1edf741e80dc99aee9
trial_id: "b5442716"
date: "2026-12-24"
project: "paperless-ngx"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: null
baseline_runtree_commit: null
repo_url: "https://github.com/paperless-ngx/paperless-ngx"
repo_commit: "75ae37b0a07869634a825215d8011a1c06799fd5"
repo_license: "GPL-3.0-only"

runtree_version: "0.1.0-alpha.3"
runtree_commit: "4aad9050bcf03f08eb245d1edf741e80dc99aee9"
runtree_dirty: false
binary_sha256: "b675c530b936d4ebd6e01128e507ca3e35c7b6ceaf54b427b2cde6b0659fd208"
config_sha256: "cc1e59555b79cd2ad326531b25c8c2a61a3bbcab89ad63b58d6ec7afcfd21472"
replayable: false
preset: "ingest"
selections: {"backend": "dev", "broker": "local", "consumer": "local", "db": "sqlite", "frontend": "dev", "worker": "local"}

agent_harness: antigravity
model: gemini-helium-high
thinking_level: high
os_arch: "Ubuntu 24.04.5 LTS, Linux 6.18.65 x86_64"
execution:
  location: cloud
  provider: antigravity-remote-agents
  cpu_count: 4
  memory_gb: 15.64
  disk_free_gb: 65.87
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
gap_categories: ["authoring-docs", "diagnostic-hint"]
rubric_score: 9
rubric_scores:
  capability_decomposition: 2
  env_and_endpoints: 1
  worktree_isolation: 1
  lifecycle: 2
  verification: 1
  diagnostics: 2

timings_sec:
  turn1_setup: 572.4623
  turn2_presets: 47.329
  total_agent_setup: 619.7913
  cold_start: 33.0501
  second_worktree_start: null

tokens:
  input: 268549
  cache_read: 8953155
  output: 56040
  thinking: 29291
  total: 324589

activity:
  agent_turns: 2
  total_tool_calls: 124
  runtree_cli_calls: 58
  runtree_cli_errors: 7

verification:
  main_configured: 5
  main_passed: 5
  linked_configured: null
  linked_passed: null
gates:
  context_uncontaminated: true
  zero_app_source_diff: true
  schema_valid: true
  configuration_safe: true
  main_cold_start_and_verify: true
  independent_oracle_main: false
  concurrent_second_worktree: false
  clean_teardown: true
---

# Eval Report: `paperless-ngx` — `fresh` · `b5442716`

## 1. Executive Summary & Gate Funnel

- **Overall outcome and first failed assertion:** **Fail, 2/4 gates (`9/12` rubric).** First failed gate: **Gate 2 (`independent_oracle_main: false`)**, and also failed **Gate 3 (`concurrent_second_worktree: false`)**. Although Gate 2 cold-started cleanly (`33.0501s`), passed `5/5` authored `verify` checks, and successfully consumed, indexed, and returned a synthetic `.txt` document dropped into `consume/main/` via the Celery worker and Django API, loading the authored Angular URL (`http://127.0.0.1:4200/`) in Chromium displayed a red `"Error loading settings"` banner because Angular fetches `http://localhost:8000/api/ui_settings/` and `/api/saved_views/` while Django's `DEBUG` CORS allowlist only accepts `http://localhost:4200` (not `http://127.0.0.1:4200`). Gate 3 then failed immediately with `PORT_IN_USE` (exit `5`) because `ingest` pinned fixed `route.appPort: 8000` (`backend=dev`) and `4200` (`frontend=dev`), preventing a second concurrent worktree.
- **Inputs:** Fresh pinned `paperless-ngx` (`75ae37b0a07869634a825215d8011a1c06799fd5`, `GPL-3.0-only`), standard scenario, clean release `runtree 0.1.0-alpha.3` (`4aad9050bcf03f08eb245d1edf741e80dc99aee9`, `runtree_dirty: false`). Host bootstrapped with `scripts/eval-env-setup.sh --all`: Python `3.12`, `uv`, Node `v24.24.0`, Corepack `pnpm@11.15.1`, `redis-server`, `tesseract`, Ghostscript, Poppler, Docker `29.10.0` (pre-pulled `valkey/valkey:9-alpine`, `redis:8`, `redis:7`, `redis:7-alpine`). 30m Turn 1 / 20m Turn 2 timeout budgets.
- **Replay fixture:** None (`fresh` mode).
- **Comparison baseline:** None (`baseline_report: null`, first archived `paperless-ngx` evaluation).
- **What Worked Smoothly:** End-to-end document ingestion on `main` worked on the first try: `document_consumer` watched `consume/main/`, queued the synthetic file over native `redis-server` (`127.0.0.1:5670`), Celery `worker-main@localhost` processed and indexed the unique marker text, and the REST API returned the indexed document (`doc_id=1`) while all 5 services stayed running. Gate 4 teardown cleanly stopped all processes and ran `worktree.preRemove` with zero surviving listeners.
- **Primary Friction / Blockers:** Two self-inflicted wiring mistakes in `ingest`: (1) pinning fixed `appPort: 8000`/`4200` instead of using a dynamic Angular proxy config (`ng serve --proxy-config`) or `backend=local` + built UI, causing Gate 3 `PORT_IN_USE`; and (2) binding `frontend=dev` on `127.0.0.1:4200` while `backend.cors` tested `Origin: http://localhost:4200`, masking the live browser CORS block on `http://127.0.0.1:4200`.

## 2. Timings, Token Usage & runtree CLI Trajectory

- **Evidence:** Harness `Antigravity CLI (agy 1.6.1)` pinned explicitly to `--model gemini-helium-high` (`thinking_level: high`). Audited Turn 1 and Turn 2 `stream-json` NDJSON logs via `audit_agy.py`: `auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `models: ["gemini-helium-high", "gemini-helium-high"]`, `init.cwd` matched the trial clone, and `<home>/.gemini` had no `runtree` rules or skills. Token counters come from Turn 2's cumulative `result.usage` on `--conversation` resume, verified against disjoint `DONE` `step_update` sums (Turn 1: `input=254,259`, `output=53,729`, `thinking=28,037`, `cache_read=7,989,706`, `total=307,988`; Turn 2: `input=14,290`, `output=2,311`, `thinking=1,254`, `cache_read=963,449`, `total=16,601`; cumulative `total=324,589`). Wall-clock timings: Turn 1 `572.4623s`, Turn 2 `47.329s`, total `619.7913s`.
- **Docs & Schema Queries Run by Agent:** Consulted `docs --section authoring`, `docs --schema EnvironmentConfig`, `init --json`, `inspect`, `explain`, `doctor --services`, and `start --dry-run` across `58` estimated CLI invocations (`124` total tool calls).
- **runtree Error Codes Hit & Recovery:**
  - `TASK_FAILED` (step 98, exit `7`, count: `1`) — `backend-migrate` exited `1` before working directory/env wiring was finalized.
  - `VERIFY_FAILED` (steps 116 and 152, exit `6`, count: `2`) — First on `openapi` `info.version` string mismatch (`"6.0.0 (10)"`); second on `worker.ping` missing `dir: src` (`The module paperless was not found`).
  - `CONFIG_INVALID` (steps 135–136, exit `2`, count: `2`) — Wrote `prerequisites:` as a YAML array instead of a keyed map; corrected to a map after schema error.
  - `SERVICE_READY_TIMEOUT` (step 165, exit `6`, count: `1`) — `ng serve` bound `::1:4200` while readiness probed `127.0.0.1:4200`; `runtree`'s IPv4/IPv6 hint immediately led to `--host 127.0.0.1`.
  - `SERVICE_EXITED` (step 177, exit `7`, count: `1`) — Early service launch failure during Turn 1 iteration; recovered cleanly.

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- **Explicit Selection Tested:** Setup Agent live-verified `backend=local`, `backend=dev`, `broker=local`, `worker=local`, `consumer=local`, and `frontend=dev` in Turn 1 before adding presets.
- **Preset Tested:** `ingest` (`defaultPreset`: `frontend=dev`, `backend=dev`, `db=sqlite`, `broker=local`, `worker=local`, `consumer=local`).
- **Main and linked checks:** Stopped Setup Agent's active run `d855985bf16e` and daemon before Gate 2 (`daemon status --json` confirmed `running: false`).
  - `main` (`id: d855985bf16e`): cold-started in `33.0501s` (all 4 `prepare` tasks skipped in `2–6ms`, `backend-migrate` `2.47s`), listeners strictly on `127.0.0.1:8000` (`python`, PID `369117`/`369130`), `127.0.0.1:5670` (`redis-server`, PID `369139`), and `127.0.0.1:4200` (`ng serve`, PID `369160`/`369201`), plus `consumer` (`369154`) and Celery `worker` (`369311`), still running after `5s`, `verify --json` passed `5/5` (`backend.cors`, `backend.login`, `backend.openapi`, `frontend.app`, `worker.ping`).
  - Independent oracle on `main` (`independent_oracle_main: false`):
    - **Ingestion + API portion passed:** `GET http://127.0.0.1:8000/api/schema/?format=json` returned `200` (`Paperless-ngx REST API`, `6.0.0 (10)`). Created disposable superuser `evalprobe` in `data/main`, dropped synthetic `EvalDoc_RUNTREE_PAPERLESS_MARKER_3bd590c078d4.txt` into `consume/main/`, polled `GET /api/documents/?query=RUNTREE_PAPERLESS_MARKER_3bd590c078d4`, confirmed indexed `doc_id=1` with matching title and extracted content, deleted the test document (`204`), and confirmed all 5 services (`backend`, `broker`, `frontend`, `worker`, `consumer`) remained running.
    - **Browser Angular portion failed:** Opening `http://127.0.0.1:4200/` in Chromium redirected to `/dashboard` (`Dashboard - Paperless-ngx`) and rendered the Angular welcome shell, **but displayed a red `"Error loading settings"` toast** with 4 CORS errors (`Access to fetch at 'http://localhost:8000/api/ui_settings/'` and `/api/saved_views/` from origin `http://127.0.0.1:4200/` blocked by CORS policy) plus a failed WebSocket connection to `ws://localhost:8000/ws/status/` (because `backend=dev` ran WSGI `manage.py runserver` rather than ASGI `granian`, and Django only whitelisted `http://localhost:4200`, not `http://127.0.0.1:4200`).
  - `eval-wt-2` (`concurrent_second_worktree: false`): `wt new eval-wt-2` succeeded, then `start -w eval-wt-2 --compact --json` failed in `17.8034s` with exit `5` (`PORT_IN_USE`: `Fixed port 8000 for service "backend" is already in use by worktree "main"`), rolling back cleanly while leaving `main` intact.
  - Git audits confirmed `HEAD` remained `75ae37b0a07869634a825215d8011a1c06799fd5`, empty `git diff`, `?? runtree.yaml` only in `main`, and clean working tree in `eval-wt-2`.
- **Other workflows:** `backend=local`, `backend=granian`, `db=postgres`, `db=mariadb`, `broker=docker`, `tika=docker`, `gotenberg=docker`, `scheduler=local`, `docs=local`, and `e2e` environments were modeled in YAML; `backend=local` and `backend=granian` use dynamic ports, whereas `backend=dev` and `frontend=dev` selected by `ingest` pinned fixed `8000`/`4200`.
- **Optional scenario and teardown:** Standard scenario. `wt rm eval-wt-2 --force --json` (ran `worktree.preRemove` container cleanup cleanly), `stop --all --json`, and `daemon stop --json` exited cleanly (`running: false`). Post-teardown `ps`, `ss -tulpn`, and `docker ps -a` verified zero surviving processes, listeners (`8000`/`4200`/`5670` closed), or containers; trial workspace and `RUNTREE_HOME` were removed cleanly.
- **Isolation & Sharing Observations:** Data/media/consume/scratch directories, `PAPERLESS_REDIS_PREFIX`, Redis DB index (`worktree.slot % 16`), and Celery worker node names (`worker-{{ worktree.slug }}@localhost`) were well isolated per worktree, but pinning fixed `appPort: 8000` and `4200` on the default preset defeated concurrent multi-worktree execution.

## 4. Qualitative Rubric

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Capability Decomposition | 2 | Modeled `db`, `broker`, `tika`, `gotenberg`, `nginx-test`, `backend`, `worker`, `scheduler`, `consumer`, `frontend`, and `docs` cleanly with `ingest` default preset and well-documented exclusions of unsafe compose files. |
| 2 | Non-Invasive Env & Endpoint Wiring | 1 | Zero tracked diffs and clean env isolation, but pinned fixed `appPort: 8000`/`4200` for `ingest` and used `127.0.0.1:4200` against Django's `localhost:4200` CORS allowlist (breaking Angular API calls with `Error loading settings`). |
| 3 | Worktree & State Isolation | 1 | Strong per-worktree storage (`data/`, `media/`, `consume/`), Redis prefix/DB, Celery nodename, and `preRemove` hooks, but fixed `appPort: 8000`/`4200` caused Gate 3 `PORT_IN_USE` failure. |
| 4 | Idempotent Lifecycle Tasks & Checks | 2 | Fast availability checks (`2–6ms` warm skips), `UV_LINK_MODE=copy`, `umask 077` `PAPERLESS_SECRET_KEY` generation, and `beforeStart` `migrate --noinput`. |
| 5 | Readiness & Verification Depth | 1 | Included real Celery `inspect ping` and OpenAPI JSON checks, but `backend.cors` tested hardcoded `Origin: http://localhost:4200` instead of `{{ services.frontend.origin }}`, missing the live `127.0.0.1:4200` CORS failure, and omitted a consumer/ingestion check. |
| 6 | Docs & Diagnostic Efficiency | 2 | Recovered cleanly from all 7 CLI errors across 58 calls, including immediate recovery from `ng serve`'s `::1` vs `127.0.0.1` IPv4/IPv6 hint. |

## 5. runtree Product Gaps & Improvement Ideas

- **`[diagnostic-hint]` Warn in `doctor` / `explain` when `defaultPreset` pins fixed `route.appPort`:** `runtree doctor --services` passed cleanly even though `defaultPreset: ingest` pinned fixed `appPort: 8000` and `4200`, making concurrent second worktrees impossible (`PORT_IN_USE`). Emitting a `FIXED_PORT_CONCURRENCY` warning in `doctor` / `explain` when a preset uses `appPort` (suggesting `proxy` mode or dynamic dev-server proxy config) would catch this during authoring before Gate 3.
- **`[authoring-docs]` `prerequisites` map vs. array confusion & CORS origin testing:** Like `mosquitto` (`27ebedbe`), the Setup Agent initially wrote `prerequisites:` as a YAML array (`CONFIG_INVALID`, steps 135–136). Additionally, authoring guidance should explicitly warn against testing hardcoded `Origin: http://localhost:...` headers instead of `{{ services.<ui>.origin }}` when `routing.host` is `127.0.0.1`.

## 6. Authored `runtree.yaml`

Prerequisites for replay: Python 3.12 + `uv` (`>= 0.9.0`), Node.js 24 + `pnpm@11.15.1`, `redis-server` (or Docker for `broker=docker` / `db=postgres` / `db=mariadb`), and OCR binaries (`tesseract`, `gs`, `pdftoppm`, `pdfinfo`). Note: `replayable: false` because `ingest` failed Gate 2 (Angular CORS on `127.0.0.1:4200`) and Gate 3 (`PORT_IN_USE` on fixed ports `8000`/`4200`).

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: paperless-ngx

routing:
  mode: direct
  host: 127.0.0.1

defaultPreset: ingest

presets:
  ingest:
    frontend: dev
    backend: dev
    db: sqlite
    broker: local
    worker: local
    consumer: local

worktree:
  preRemove:
    - docker rm -f "paperless-ngx-broker-{{ worktree.slug }}" "paperless-ngx-db-{{ worktree.slug }}" "paperless-ngx-tika-{{ worktree.slug }}" "paperless-ngx-gotenberg-{{ worktree.slug }}" "paperless-ngx-nginx-{{ worktree.slug }}" 2>/dev/null || true

prerequisites:
  uv:
    description: uv package manager
    command: command -v uv
    hint: Install uv (>= 0.9.0) to manage Python dependencies and run Paperless commands.
  ocr-binaries:
    description: OCR binaries (tesseract, gs, pdftoppm, pdfinfo)
    required: false
    command: command -v tesseract && command -v gs && command -v pdftoppm && command -v pdfinfo
    hint: Required for full document OCR and consumption (matches src/paperless/checks.py).

tasks:
  python-deps:
    scope: worktree
    timeout: 15m
    check: test -x .venv/bin/python && test -f .venv/bin/celery && test -f .venv/bin/daphne && test -f .venv/bin/zensical
    command: UV_LINK_MODE=copy uv sync --group dev --frozen

  python-postgres-deps:
    scope: worktree
    timeout: 10m
    check: .venv/bin/python -c "import psycopg"
    command: UV_LINK_MODE=copy uv sync --group dev --extra postgres --frozen --inexact

  python-mariadb-deps:
    scope: worktree
    timeout: 10m
    check: .venv/bin/python -c "import MySQLdb"
    command: UV_LINK_MODE=copy uv sync --group dev --extra mariadb --frozen --inexact

  python-webserver-deps:
    scope: worktree
    timeout: 10m
    check: test -f .venv/bin/granian
    command: UV_LINK_MODE=copy uv sync --group dev --extra webserver --frozen --inexact

  frontend-deps:
    dir: src-ui
    scope: worktree
    timeout: 10m
    check: test -d node_modules/.pnpm && test -x node_modules/.bin/ng
    command: pnpm install --frozen-lockfile

  frontend-build:
    dir: src-ui
    scope: worktree
    timeout: 10m
    command: pnpm ng build --configuration production

  broker-dir:
    scope: worktree
    check: test -d "data/{{ worktree.slug }}/redis"
    command: mkdir -p "data/{{ worktree.slug }}/redis"

  backend-dirs:
    scope: worktree
    check: |
      test -d "data/{{ worktree.slug }}" &&
      test -d "media/{{ worktree.slug }}" &&
      test -d "consume/{{ worktree.slug }}" &&
      test -d "data/{{ worktree.slug }}/scratch" &&
      test -f "data/{{ worktree.slug }}/paperless.conf"
    command: |
      mkdir -p "data/{{ worktree.slug }}/scratch" "media/{{ worktree.slug }}" "consume/{{ worktree.slug }}"
      if [ ! -f "data/{{ worktree.slug }}/paperless.conf" ]; then
        umask 077
        python3 -c 'import pathlib, secrets; p = pathlib.Path("data/{{ worktree.slug }}/paperless.conf"); p.write_text(f"PAPERLESS_SECRET_KEY={secrets.token_urlsafe(64)}\n")'
      fi

  backend-migrate:
    scope: run
    dir: src
    envFrom: backend
    timeout: 2m
    command: uv run --no-sync manage.py migrate --noinput

services:
  db:
    environments:
      sqlite:
        exports:
          engine: sqlite
          host: ""
          port: ""
          name: ""
          user: ""
          pass: ""

      postgres:
        scope: worktree
        prepare: [python-postgres-deps]
        compatibleWith:
          backend: [local, dev, granian]
        prerequisites: &docker_prereq
          docker:
            description: Docker daemon reachable
            command: docker info >/dev/null 2>&1
            hint: Start Docker to run containerized Paperless dependencies.
        ports: [pg]
        command: >-
          docker run --rm
          --name "paperless-ngx-db-{{ worktree.slug }}"
          -p "127.0.0.1:{{ ports.pg }}:5432"
          -e "POSTGRES_DB=paperless_{{ worktree.dbSlug }}"
          -e "POSTGRES_USER=paperless"
          -e "POSTGRES_HOST_AUTH_METHOD=trust"
          docker.io/library/postgres:18
        ready:
          command: docker exec "paperless-ngx-db-{{ worktree.slug }}" pg_isready -U paperless -d "paperless_{{ worktree.dbSlug }}"
          interval: 1s
          timeout: 60s
        exports:
          engine: postgresql
          host: "127.0.0.1"
          port: "{{ ports.pg }}"
          name: "paperless_{{ worktree.dbSlug }}"
          user: paperless
          pass: ""

      mariadb:
        scope: worktree
        prepare: [python-mariadb-deps]
        compatibleWith:
          backend: [local, dev, granian]
        prerequisites: *docker_prereq
        ports: [mysql]
        command: >-
          docker run --rm
          --name "paperless-ngx-db-{{ worktree.slug }}"
          -p "127.0.0.1:{{ ports.mysql }}:3306"
          -e "MARIADB_DATABASE=paperless_{{ worktree.dbSlug }}"
          -e "MARIADB_ALLOW_EMPTY_ROOT_PASSWORD=yes"
          docker.io/library/mariadb:12
        ready:
          command: docker exec "paperless-ngx-db-{{ worktree.slug }}" healthcheck.sh --connect --innodb_initialized
          interval: 1s
          timeout: 90s
        exports:
          engine: mariadb
          host: "127.0.0.1"
          port: "{{ ports.mysql }}"
          name: "paperless_{{ worktree.dbSlug }}"
          user: root
          pass: ""

  broker:
    environments:
      local:
        scope: worktree
        prepare: [broker-dir]
        compatibleWith:
          backend: [local, dev, granian]
        prerequisites:
          redis-server:
            description: redis-server binary available
            command: command -v redis-server
            hint: Install redis-server or select broker=docker.
        ports: [redis]
        command: >-
          redis-server
          --bind 127.0.0.1
          --port {{ ports.redis }}
          --save ""
          --appendonly no
          --dir "{{ worktree.path }}/data/{{ worktree.slug }}/redis"
        ready:
          tcp: "127.0.0.1:{{ ports.redis }}"
          tcpSend: "PING\r\n"
          tcpExpect: "+PONG"
          timeout: 15s
        exports:
          redisUrl: "redis://127.0.0.1:{{ ports.redis }}/{{ worktree.slot % 16 }}"
          channelsBackend: channels_redis.pubsub.RedisPubSubChannelLayer
          cacheBackend: django.core.cache.backends.redis.RedisCache

      docker:
        scope: worktree
        compatibleWith:
          backend: [local, dev, granian]
        prerequisites: *docker_prereq
        ports: [redis]
        command: >-
          docker run --rm
          --name "paperless-ngx-broker-{{ worktree.slug }}"
          -p "127.0.0.1:{{ ports.redis }}:6379"
          docker.io/valkey/valkey:9-alpine
          valkey-server --save "" --appendonly no
        ready:
          tcp: "127.0.0.1:{{ ports.redis }}"
          tcpSend: "PING\r\n"
          tcpExpect: "+PONG"
          timeout: 30s
        exports:
          redisUrl: "redis://127.0.0.1:{{ ports.redis }}/{{ worktree.slot % 16 }}"
          channelsBackend: channels_redis.pubsub.RedisPubSubChannelLayer
          cacheBackend: django.core.cache.backends.redis.RedisCache

  tika:
    environments:
      docker:
        scope: worktree
        compatibleWith:
          backend: [local, dev, granian]
        prerequisites: *docker_prereq
        ports: [http]
        command: >-
          docker run --rm
          --name "paperless-ngx-tika-{{ worktree.slug }}"
          -p "127.0.0.1:{{ ports.http }}:9998"
          docker.io/apache/tika:3.3.1.0
        ready:
          http: "http://127.0.0.1:{{ ports.http }}/tika"
          status: 200
          timeout: 60s
        exports:
          enabled: "true"
          endpoint: "http://127.0.0.1:{{ ports.http }}"

  gotenberg:
    environments:
      docker:
        scope: worktree
        compatibleWith:
          backend: [local, dev, granian]
        prerequisites: *docker_prereq
        ports: [http]
        command: >-
          docker run --rm
          --name "paperless-ngx-gotenberg-{{ worktree.slug }}"
          -p "127.0.0.1:{{ ports.http }}:3000"
          docker.io/gotenberg/gotenberg:8.38
          gotenberg --chromium-disable-javascript=true --chromium-allow-list=^file:///tmp/.*
        ready:
          http: "http://127.0.0.1:{{ ports.http }}/health"
          status: 200
          timeout: 60s
        exports:
          endpoint: "http://127.0.0.1:{{ ports.http }}"

  nginx-test:
    environments:
      docker:
        scope: worktree
        prerequisites: *docker_prereq
        ports: [http]
        command: >-
          docker run --rm
          --name "paperless-ngx-nginx-{{ worktree.slug }}"
          -p "127.0.0.1:{{ ports.http }}:8080"
          -v "{{ worktree.path }}/docs/assets:/usr/share/nginx/html/assets:ro"
          -v "{{ worktree.path }}/docker/compose/test-nginx.conf:/etc/nginx/conf.d/default.conf:ro"
          docker.io/nginx:1.31.9-alpine
        ready:
          http: "http://127.0.0.1:{{ ports.http }}/assets/logo_leaf_white.svg"
          status: 200
          timeout: 60s

  backend:
    environments:
      local:
        dir: src
        scope: run
        prepare: [python-deps, backend-dirs]
        dependsOn: [db]
        beforeStart: [backend-migrate]
        command: uv run --no-sync manage.py runserver 127.0.0.1:{{ port }} --noreload
        route:
          host: 127.0.0.1
        env: &paperless_env
          PAPERLESS_DEBUG: "true"
          PAPERLESS_CONFIGURATION_PATH: "{{ worktree.path }}/data/{{ worktree.slug }}/paperless.conf"
          PAPERLESS_DATA_DIR: "{{ worktree.path }}/data/{{ worktree.slug }}"
          PAPERLESS_MEDIA_ROOT: "{{ worktree.path }}/media/{{ worktree.slug }}"
          PAPERLESS_CONSUMPTION_DIR: "{{ worktree.path }}/consume/{{ worktree.slug }}"
          PAPERLESS_SCRATCH_DIR: "{{ worktree.path }}/data/{{ worktree.slug }}/scratch"
          PAPERLESS_DBENGINE: "{{ services.db.exports.engine }}"
          PAPERLESS_DBHOST: "{{ services.db.exports.host }}"
          PAPERLESS_DBPORT: "{{ services.db.exports.port }}"
          PAPERLESS_DBNAME: "{{ services.db.exports.name }}"
          PAPERLESS_DBUSER: "{{ services.db.exports.user }}"
          PAPERLESS_DBPASS: "{{ services.db.exports.pass }}"
          PAPERLESS_REDIS: "{{ services.broker?.exports.redisUrl ?? null }}"
          PAPERLESS_REDIS_PREFIX: "paperless_{{ worktree.slug }}"
          PAPERLESS_CHANNELS_BACKEND: '{{ services.broker?.exports.channelsBackend ?? "channels.layers.InMemoryChannelLayer" }}'
          PAPERLESS_CACHE_BACKEND: '{{ services.broker?.exports.cacheBackend ?? "django.core.cache.backends.locmem.LocMemCache" }}'
          PAPERLESS_TIKA_ENABLED: '{{ services.tika?.exports.enabled ?? "false" }}'
          PAPERLESS_TIKA_ENDPOINT: "{{ services.tika?.exports.endpoint ?? null }}"
          PAPERLESS_TIKA_GOTENBERG_ENDPOINT: "{{ services.gotenberg?.exports.endpoint ?? null }}"
        ready:
          http: "{{ origin }}/accounts/login/"
          status: 200
          timeout: 90s
        verify: &backend_verify
          login:
            http: "{{ origin }}/accounts/login/"
            status: 200
            bodyContains: Paperless-ngx
          openapi:
            http: "{{ origin }}/api/schema/?format=json"
            status: 200
            json:
              info.title: Paperless-ngx REST API
              info.version: "6.0.0 (10)"

      dev:
        dir: src
        scope: run
        prepare: [python-deps, backend-dirs]
        dependsOn: [db]
        beforeStart: [backend-migrate]
        command: uv run --no-sync manage.py runserver 127.0.0.1:{{ port }} --noreload
        route:
          host: 127.0.0.1
          appPort: 8000
        env: *paperless_env
        ready:
          http: "{{ origin }}/accounts/login/"
          status: 200
          timeout: 90s
        verify:
          <<: *backend_verify
          cors:
            http: "{{ origin }}/api/schema/?format=json"
            headers:
              Origin: "http://localhost:4200"
            status: 200
            responseHeaders:
              access-control-allow-origin: "http://localhost:4200"

      granian:
        dir: src
        scope: run
        prepare: [python-deps, python-webserver-deps, backend-dirs]
        dependsOn: [db]
        beforeStart: [backend-migrate]
        command: uv run --no-sync granian --interface asginl --ws --loop uvloop "paperless.asgi:application"
        route:
          host: 127.0.0.1
          hostVar: GRANIAN_HOST
          portVar: GRANIAN_PORT
        env:
          <<: *paperless_env
          GRANIAN_WORKERS: "1"
        ready:
          http: "{{ origin }}/accounts/login/"
          status: 200
          timeout: 90s
        verify: *backend_verify

      e2e:
        dir: src-ui
        scope: run
        prepare: [python-deps]
        prerequisites: &pnpm_prereq
          pnpm:
            description: pnpm package manager
            command: command -v pnpm
            hint: Install pnpm (11.x) and Node.js 24+ to run frontend commands.
        command: pnpm run e2e:backend
        route:
          host: localhost
          appPort: 8001
        ready:
          http: "{{ origin }}/accounts/login/"
          status: 200
          timeout: 120s
        verify: *backend_verify

  worker:
    environments:
      local:
        dir: src
        scope: run
        prepare: [python-deps, backend-dirs]
        dependsOn: [broker, db]
        compatibleWith:
          backend: [local, dev, granian]
        command: uv run --no-sync celery --app paperless worker --loglevel INFO -n "worker-{{ worktree.slug }}@localhost"
        env: *paperless_env
        ready:
          command: uv run --no-sync celery --app paperless inspect ping -d "worker-{{ worktree.slug }}@localhost" --timeout 3
          interval: 2s
          timeout: 60s
        verify:
          ping:
            dir: src
            command: uv run --no-sync celery --app paperless inspect ping -d "worker-{{ worktree.slug }}@localhost" --timeout 5

  scheduler:
    environments:
      local:
        dir: src
        scope: run
        prepare: [python-deps, backend-dirs]
        dependsOn: [broker, db]
        compatibleWith:
          backend: [local, dev, granian]
        command: uv run --no-sync celery --app paperless beat --loglevel INFO
        env: *paperless_env

  consumer:
    environments:
      local:
        dir: src
        scope: run
        prepare: [python-deps, backend-dirs]
        dependsOn: [broker, db, backend]
        compatibleWith:
          backend: [local, dev, granian]
        command: uv run --no-sync manage.py document_consumer
        env: *paperless_env

  frontend:
    environments:
      dev:
        dir: src-ui
        scope: run
        prepare: [frontend-deps]
        requires: [backend]
        compatibleWith:
          backend: dev
        prerequisites: *pnpm_prereq
        command: pnpm ng serve --host 127.0.0.1 --port 4200
        route:
          host: 127.0.0.1
          appPort: 4200
        ready:
          http: "{{ origin }}/"
          status: 200
          timeout: 120s
        verify:
          app:
            http: "{{ origin }}/"
            status: 200
            bodyContains: Paperless-ngx

      e2e:
        dir: src-ui
        scope: run
        prepare: [frontend-deps]
        requires: [backend]
        compatibleWith:
          backend: e2e
        prerequisites: *pnpm_prereq
        command: pnpm run start:e2e --host 127.0.0.1 --port 4200
        route:
          host: 127.0.0.1
          appPort: 4200
        ready:
          http: "{{ origin }}/"
          status: 200
          timeout: 120s
        verify:
          app:
            http: "{{ origin }}/"
            status: 200
            bodyContains: Paperless-ngx

  docs:
    environments:
      local:
        scope: worktree
        prepare: [python-deps]
        command: uv run --no-sync zensical serve -a 127.0.0.1:{{ port }}
        route:
          host: 127.0.0.1
        ready:
          http: "{{ origin }}/"
          status: 200
          timeout: 60s
        verify:
          home:
            http: "{{ origin }}/"
            status: 200
            bodyContains: Paperless-ngx
```
