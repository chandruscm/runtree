---
protocol_version: 1
protocol_commit: 4256e917cce4ea0ba4825e046414f85259039c70
trial_id: "e6461e48"
date: "2026-12-26"
project: "paperless-ngx"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: "2026-12-25_paperless-ngx_antigravity-gemini-helium-high-38478378.md"
baseline_runtree_commit: "8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913"
repo_url: "https://github.com/paperless-ngx/paperless-ngx"
repo_commit: "75ae37b0a07869634a825215d8011a1c06799fd5"
repo_license: "GPL-3.0-only"

runtree_version: "0.2.0"
runtree_commit: "4256e917cce4ea0ba4825e046414f85259039c70"
runtree_dirty: false
binary_sha256: "faae910abcdcc1b62faae109afccf606d5459d0f055020334a87294be73f9225"
config_sha256: "0f9a4c199cb20f8871fc290abe2cb7859819584088ab25dd592b7fb00c9e753f"
replayable: false
preset: "ingest"
selections: {"broker": "local", "consumer": "local", "db": "sqlite", "ui": "local", "webserver": "dev-fixed", "worker": "local"}

agent_harness: antigravity
model: gemini-helium-high
thinking_level: high
os_arch: "Ubuntu 24.04.5 LTS, Linux 6.18.65 x86_64"
execution:
  location: cloud
  provider: antigravity-remote-agents
  cpu_count: 4
  memory_gb: 15.64
  disk_free_gb: 38.15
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
gap_categories: ["isolation", "lifecycle", "observability"]
rubric_score: 11
rubric_scores:
  capability_decomposition: 2
  env_and_endpoints: 2
  worktree_isolation: 1
  lifecycle: 2
  verification: 2
  diagnostics: 2

timings_sec:
  turn1_setup: 565.4129
  turn2_presets: 51.6891
  total_agent_setup: 617.102
  cold_start: 24.6646
  second_worktree_start: null

tokens:
  input: 255131
  cache_read: 8137030
  output: 54118
  thinking: 26562
  total: 309249

activity:
  agent_turns: 2
  total_tool_calls: 102
  runtree_cli_calls: 58
  runtree_cli_errors: 2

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

## 1. Trial Context & Host Baseline

- **Project:** Paperless-ngx (`https://github.com/paperless-ngx/paperless-ngx` @ `75ae37b0a07869634a825215d8011a1c06799fd5`, GPL-3.0-only, Tier 2)
- **Baseline:** Round 3 [`38478378`](2026-12-25_paperless-ngx_antigravity-gemini-helium-high-38478378.md) (`8e6f94a`)
- **Host:** Ubuntu 24.04.5 LTS (`x86_64`), 4 vCPUs, 15.64 GiB RAM, 38.15 GiB free disk, Docker `29.10.0`, Compose `v5.8.0`
- **Phase 0 Bootstrap (untimed):** Python `3.12.16`, `uv 0.13.9`, Node `24.24.0`, `pnpm 11.28.12`, Tesseract `5.3.4`; pre-pulled `redis:8`.

## 2. Setup Agent Execution & Audit

- **Harness / Model:** Antigravity CLI (`agy 1.6.1`), `gemini-helium-high` (`thinking_level: high`).
- **Turn 1 (`565.41s`):** Authored `runtree.yaml` covering `broker`, `db` (`sqlite`/`postgres`/`mariadb`), `webserver` (`local`/`dev-fixed`/`e2e`), `ui` (`local`/`e2e`), `worker`, `scheduler`, `consumer`, and `flower`, synced Python/Angular dependencies, live-verified, and deferred presets.
- **Turn 2 (`51.69s`):** Added `defaultPreset: ingest` (`broker=local`, `consumer=local`, `db=sqlite`, `ui=local`, `webserver=dev-fixed`, `worker=local`), live-verified `4/4`, and gave an exact, verified explanation of the isolated consumption directory (`{{ worktree.dataDir }}/consume`).
- **Audit (`audit_agy.py`):** Passed cleanly (`auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `0` violations). Cumulative `--conversation` token accounting: `309,249` total tokens (`255,131` input, `54,118` output, `26,562` thinking, `8,137,030` cache_read), `102` tool calls, `58` runtree CLI calls, only `2` CLI errors.
- **Organic `v0.2.0` Adoption:** Adopted `{{ worktree.dataDir }}` (isolating consume/data/media/scratch per worktree), `verify` `OPTIONS` CORS preflight (`webserver.cors-ui-origin`), and `prepare` tasks.

## 3. Verification Gates (Gates 1–4)

- **Gate 1 (Source & Config Safety — PASS):** `git status --porcelain` showed only `?? runtree.yaml`; `git diff` empty; `explain --json` valid; `config_sha256` `0f9a4c199cb20f8871fc290abe2cb7859819584088ab25dd592b7fb00c9e753f`.
- **Gate 2 (Main Cold Start & Independent Oracle — PASS):** After `stop --all` and `daemon stop`, cold start succeeded in `24.66s` (run `7cb3c6446494`: `broker` `5554`, `webserver` `http://localhost:8000`, `ui` `http://localhost:4200`, `consumer` and `worker` running). `verify --json` passed `4/4` (`ui.index` 200, `webserver.api-auth-gate` 401, `webserver.cors-ui-origin` 200 via `OPTIONS`, `webserver.login-page` 200). Independent ingestion oracle dropped `oracle-main.txt` (`RUNTREE_R4_MAIN_ORACLE_e6461e48`) into `/tmp/rt-e6461e48/worktree-data/07f69b3ab7cb3fe2/consume`; within 7s `consumer` detected it, Celery `worker` parsed and generated a thumbnail (`document_id: 1`), and SQLite `documents_document` contained the exact marker. Browser verification (`browser` subagent `Model: flash`) rendered Angular (`http://localhost:4200/dashboard`, `Dashboard - Paperless-ngx`) and Django login (`http://localhost:8000/accounts/login/`, `Paperless-ngx sign in`) cleanly (noting unauthenticated 401 API fetches lacked `Access-Control-Allow-Origin`).
- **Gate 3 (Concurrent Linked Worktree — FAIL):** `wt new eval-wt-2` succeeded, but `start -w eval-wt-2` failed immediately with `PORT_IN_USE` because the `ingest` preset selected `webserver=dev-fixed` (fixed port `8000`) and `ui=local` (fixed port `4200`, matching Paperless-ngx's hardcoded Angular `environment.ts` API target). Both checkouts remained git-clean.
- **Gate 4 (Clean Teardown — PASS):** `wt rm eval-wt-2 --force` ran both `preRemove` volume cleanup commands cleanly; `stop --all` and `daemon stop` left zero surviving trial PIDs, listeners, or Docker containers.

## 4. Non-Gating `v0.2.0` `runtree ci` Smoke Probe

- Running `runtree ci --json` immediately after Gate 4 `stop --all` failed in `212ms` (`exitCode: 5`) with `Fixed port 8000 for service "webserver" is already in use by another local process`, even though `ss -tulpn` showed zero listeners on `8000` (reproducing the same `v0.2.0` TCP `TIME_WAIT` fixed-port false positive observed on Ghost port `3306`, here on a native Python HTTP server).

## 5. Product Findings & Gaps

1. **Fixed-port `PORT_IN_USE` false positive during TCP `TIME_WAIT` (`lifecycle`):** Reproduced on native `webserver` fixed port `8000` immediately after clean `stop --all` with zero listening sockets (`runtree ci` failed in `88ms`).
2. **Fixed-port UI/API coupling in `ingest` preset (`isolation`):** Upstream Angular `src-ui/src/environments/environment.ts` points to `http://localhost:8000`, leading the Setup Agent to default `ingest` to `webserver=dev-fixed` (`8000`) + `ui=local` (`4200`), which blocks concurrent worktrees unless a proxy config is generated per run.
3. **Linux `ProcessTreeSampler` per-TID `rssBytes` overcount (`observability`):** `status` reported `40.87 GB` (`38.06 GiB`) for `ui` (`72` threads) on a `15.64 GiB` VM.

### Rubric Justification (11/12)
- **Capability decomposition (2/2):** Full Paperless-ngx stack with optional DB backends and `ingest` preset.
- **Env & endpoints (2/2):** Clean `{{ worktree.dataDir }}` paths for consume/data/media/scratch and accurate `PAPERLESS_CONSUMPTION_DIR` guidance.
- **Worktree isolation (1/2):** Excellent `worktree.dataDir` filesystem/DB isolation and `preRemove` hooks, but fixed `8000`/`4200` ports in `ingest` prevented concurrent linked worktrees.
- **Lifecycle (2/2):** Clean `prepare` tasks, `preRemove` hooks, and zero-orphan teardown.
- **Verification (2/2):** 4 substantive checks including `OPTIONS` CORS preflight.
- **Diagnostics (2/2):** Clear logs, URLs, and accurate `runtree env --explain` guidance.

## 6. Authored `runtree.yaml`

Verbatim secret-free `runtree.yaml` authored by the Setup Agent (SHA-256 verified against `config_sha256`). Kept `replayable: false` because Gate 3 failed due to fixed ports (`8000` / `4200`) in the `ingest` preset.

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: paperless-ngx
defaultPreset: ingest
presets:
  ingest:
    db: sqlite
    broker: local
    webserver: dev-fixed
    ui: local
    worker: local
    consumer: local
routing:
  mode: direct
  host: 127.0.0.1

worktree:
  # Clean up per-worktree Docker database volumes when removing a linked worktree.
  preRemove:
    - docker volume rm "rt-paperless-ngx-{{ worktree.dbSlug }}-pgdata" >/dev/null 2>&1 || true
    - docker volume rm "rt-paperless-ngx-{{ worktree.dbSlug }}-mariadbdata" >/dev/null 2>&1 || true

x-backend-env: &backend-env
  PAPERLESS_DEBUG: "true"
  PAPERLESS_DATA_DIR: "{{ worktree.dataDir }}/data"
  PAPERLESS_MEDIA_ROOT: "{{ worktree.dataDir }}/media"
  PAPERLESS_CONSUMPTION_DIR: "{{ worktree.dataDir }}/consume"
  PAPERLESS_SCRATCH_DIR: "{{ worktree.dataDir }}/scratch"
  PAPERLESS_LOGGING_DIR: "{{ worktree.dataDir }}/log"
  PAPERLESS_STATICDIR: "{{ worktree.dataDir }}/static"
  PAPERLESS_DBENGINE: "{{ services.db.exports.engine }}"
  PAPERLESS_DBHOST: "{{ services.db.exports.host }}"
  PAPERLESS_DBPORT: "{{ services.db.exports.port }}"
  PAPERLESS_DBNAME: "{{ services.db.exports.name }}"
  PAPERLESS_DBUSER: "{{ services.db.exports.user }}"
  PAPERLESS_DBPASS: "{{ services.db.exports.password }}"
  PAPERLESS_REDIS: "{{ services.broker?.exports.redisUrl ?? null }}"
  PAPERLESS_REDIS_PREFIX: "rt_{{ worktree.dbSlug }}:"
  PAPERLESS_CHANNELS_BACKEND: "{{ services.broker?.exports.channelsBackend ?? 'channels.layers.InMemoryChannelLayer' }}"
  PAPERLESS_AI_ENABLED: "false"

x-backend-env-files: &backend-env-files
  - path: paperless.conf
    secret: true

x-backend-secrets: &backend-secrets
  - PAPERLESS_SECRET_KEY
  - PAPERLESS_DBPASS

x-python-prerequisites: &python-prerequisites
  uv:
    command: command -v uv
    hint: Install uv (https://docs.astral.sh/uv/) to sync Python dependencies.
  python3:
    command: command -v python3
    hint: Install Python 3.11+ (used to generate the local dev secret key).

x-docker-prerequisites: &docker-prerequisites
  docker:
    command: command -v docker && docker info >/dev/null 2>&1
    hint: Install Docker and ensure the Docker daemon is running.

tasks:
  py-deps:
    scope: worktree
    timeout: 10m
    description: Install locked Python dev dependencies into .venv
    check: test -x .venv/bin/python && .venv/bin/python -c "import django, celery, channels, rest_framework, tantivy, flower, zensical"
    command: uv sync --frozen --inexact --group dev

  py-deps-webserver:
    scope: worktree
    timeout: 10m
    description: Install optional granian/uvloop webserver extra into .venv
    check: test -x .venv/bin/granian && .venv/bin/python -c "import granian, uvloop"
    command: uv sync --frozen --inexact --extra webserver

  py-deps-postgres:
    scope: worktree
    timeout: 10m
    description: Install optional PostgreSQL (psycopg) extra into .venv
    check: test -x .venv/bin/python && .venv/bin/python -c "import psycopg, psycopg_pool"
    command: uv sync --frozen --inexact --extra postgres

  py-deps-mariadb:
    scope: worktree
    timeout: 10m
    description: Install optional MariaDB (mysqlclient) extra into .venv (requires libmariadb-dev)
    check: test -x .venv/bin/python && .venv/bin/python -c "import MySQLdb"
    command: uv sync --frozen --inexact --extra mariadb

  ui-deps:
    scope: worktree
    dir: src-ui
    timeout: 10m
    description: Install Angular front-end dependencies with pnpm
    check: test -x node_modules/.bin/ng && test -d node_modules/@angular/core
    command: pnpm install --frozen-lockfile

  ui-build:
    scope: worktree
    dir: src-ui
    timeout: 10m
    description: Build Angular production bundle served by Django (relative API URLs)
    check: test -s ../src/documents/static/frontend/en-US/index.html
    command: pnpm exec ng build --configuration production

  init-dirs:
    scope: worktree
    description: Create isolated runtime directories and per-worktree secret key in worktree.dataDir
    check: |
      test -d "{{ worktree.dataDir }}/data/index" && \
      test -d "{{ worktree.dataDir }}/media" && \
      test -d "{{ worktree.dataDir }}/consume" && \
      test -d "{{ worktree.dataDir }}/scratch" && \
      test -d "{{ worktree.dataDir }}/log" && \
      test -d "{{ worktree.dataDir }}/static" && \
      test -d "{{ worktree.dataDir }}/redis" && \
      test -s "{{ worktree.dataDir }}/secret_key"
    command: |
      set -eu
      umask 077
      mkdir -p \
        "{{ worktree.dataDir }}/data/index" \
        "{{ worktree.dataDir }}/media" \
        "{{ worktree.dataDir }}/consume" \
        "{{ worktree.dataDir }}/scratch" \
        "{{ worktree.dataDir }}/log" \
        "{{ worktree.dataDir }}/static" \
        "{{ worktree.dataDir }}/redis"
      if [ ! -s "{{ worktree.dataDir }}/secret_key" ]; then
        python3 -c 'import secrets; print(secrets.token_urlsafe(64))' > "{{ worktree.dataDir }}/secret_key"
      fi

  migrate:
    scope: worktree
    dir: src
    envFrom: webserver
    timeout: 2m
    description: Apply Django database migrations before starting the webserver
    command: |
      set -eu
      if [ -z "$${PAPERLESS_SECRET_KEY:-}" ]; then
        PAPERLESS_SECRET_KEY="$(cat "{{ worktree.dataDir }}/secret_key")"
        export PAPERLESS_SECRET_KEY
      fi
      exec ../.venv/bin/python manage.py migrate --noinput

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
          password: ""
      postgres:
        ports: [db]
        stopSignal: SIGTERM
        stopTimeout: 15s
        prepare: [py-deps, py-deps-postgres]
        secrets: [POSTGRES_PASSWORD]
        env:
          POSTGRES_DB: paperless
          POSTGRES_USER: paperless
          POSTGRES_PASSWORD: paperless
        exports:
          engine: postgresql
          host: "127.0.0.1"
          port: "{{ ports.db }}"
          name: paperless
          user: paperless
          password: "{{ env.POSTGRES_PASSWORD }}"
        command: |
          set -eu
          cname="rt-paperless-ngx-{{ run.id }}-postgres"
          vol="rt-paperless-ngx-{{ worktree.dbSlug }}-pgdata"
          cleanup() {
            docker stop -t 10 "$${cname}" >/dev/null 2>&1 || true
          }
          trap cleanup INT TERM
          docker rm -f "$${cname}" >/dev/null 2>&1 || true
          docker run --rm --name "$${cname}" \
            -p "127.0.0.1:{{ ports.db }}:5432" \
            -v "$${vol}:/var/lib/postgresql" \
            -e POSTGRES_DB \
            -e POSTGRES_USER \
            -e POSTGRES_PASSWORD \
            docker.io/library/postgres:18 &
          child=$!
          wait "$${child}"
        ready:
          command: docker exec "rt-paperless-ngx-{{ run.id }}-postgres" pg_isready -U paperless -d paperless
          timeout: 60s
        prerequisites: *docker-prerequisites
      mariadb:
        ports: [db]
        stopSignal: SIGTERM
        stopTimeout: 15s
        prepare: [py-deps, py-deps-mariadb]
        secrets: [MARIADB_PASSWORD, MARIADB_ROOT_PASSWORD]
        env:
          MARIADB_DATABASE: paperless
          MARIADB_USER: paperless
          MARIADB_PASSWORD: paperless
          MARIADB_ROOT_PASSWORD: paperless
        exports:
          engine: mariadb
          host: "127.0.0.1"
          port: "{{ ports.db }}"
          name: paperless
          user: paperless
          password: "{{ env.MARIADB_PASSWORD }}"
        command: |
          set -eu
          cname="rt-paperless-ngx-{{ run.id }}-mariadb"
          vol="rt-paperless-ngx-{{ worktree.dbSlug }}-mariadbdata"
          cleanup() {
            docker stop -t 10 "$${cname}" >/dev/null 2>&1 || true
          }
          trap cleanup INT TERM
          docker rm -f "$${cname}" >/dev/null 2>&1 || true
          docker run --rm --name "$${cname}" \
            -p "127.0.0.1:{{ ports.db }}:3306" \
            -v "$${vol}:/var/lib/mysql" \
            -e MARIADB_DATABASE \
            -e MARIADB_USER \
            -e MARIADB_PASSWORD \
            -e MARIADB_ROOT_PASSWORD \
            docker.io/library/mariadb:12 &
          child=$!
          wait "$${child}"
        ready:
          command: docker exec "rt-paperless-ngx-{{ run.id }}-mariadb" healthcheck.sh --connect --innodb_initialized
          timeout: 90s
        prerequisites:
          <<: *docker-prerequisites
          mariadb_dev:
            command: command -v mariadb_config || command -v mysql_config
            hint: Install libmariadb-dev (or default-libmysqlclient-dev) so mysqlclient can compile.

  broker:
    environments:
      local:
        ports: [redis]
        prepare: [init-dirs]
        exports:
          redisUrl: "redis://127.0.0.1:{{ ports.redis }}"
          channelsBackend: "channels_redis.pubsub.RedisPubSubChannelLayer"
        command: redis-server --bind 127.0.0.1 --port "{{ ports.redis }}" --save "" --appendonly no --dir "{{ worktree.dataDir }}/redis"
        ready:
          tcp: "127.0.0.1:{{ ports.redis }}"
          tcpSend: "PING\r\n"
          tcpExpect: "+PONG"
          timeout: 20s
        prerequisites:
          redis:
            command: command -v redis-server
            hint: Install redis-server / valkey-server or use broker=docker.
      docker:
        ports: [redis]
        stopSignal: SIGTERM
        stopTimeout: 15s
        exports:
          redisUrl: "redis://127.0.0.1:{{ ports.redis }}"
          channelsBackend: "channels_redis.pubsub.RedisPubSubChannelLayer"
        command: |
          set -eu
          cname="rt-paperless-ngx-{{ run.id }}-broker"
          cleanup() {
            docker stop -t 10 "$${cname}" >/dev/null 2>&1 || true
          }
          trap cleanup INT TERM
          docker rm -f "$${cname}" >/dev/null 2>&1 || true
          docker run --rm --name "$${cname}" \
            -p "127.0.0.1:{{ ports.redis }}:6379" \
            docker.io/library/redis:7-alpine &
          child=$!
          wait "$${child}"
        ready:
          tcp: "127.0.0.1:{{ ports.redis }}"
          tcpSend: "PING\r\n"
          tcpExpect: "+PONG"
          timeout: 30s
        prerequisites: *docker-prerequisites

  webserver:
    environments:
      local:
        dir: src
        route: true
        dependsOn: [db]
        prepare: [py-deps, init-dirs]
        beforeStart: [migrate]
        envFiles: *backend-env-files
        secrets: *backend-secrets
        env:
          <<: *backend-env
          PAPERLESS_CORS_ALLOWED_HOSTS: "{{ services.ui?.exports.origin ?? 'http://localhost:8000' }}"
          PAPERLESS_CSRF_TRUSTED_ORIGINS: "{{ services.ui?.exports.origin ?? 'http://localhost:8000' }}"
        command: |
          set -eu
          if [ -z "$${PAPERLESS_SECRET_KEY:-}" ]; then
            PAPERLESS_SECRET_KEY="$(cat "{{ worktree.dataDir }}/secret_key")"
            export PAPERLESS_SECRET_KEY
          fi
          exec ../.venv/bin/python manage.py runserver "127.0.0.1:{{ port }}" --noreload
        ready:
          http: "{{ internalUrl }}/accounts/login/"
          status: 200
          bodyContains: "Paperless-ngx"
          timeout: 60s
        verify:
          login-page:
            http: "{{ origin }}/accounts/login/"
            status: 200
            bodyContains: "Paperless-ngx"
          api-auth-gate:
            http: "{{ origin }}/api/documents/"
            status: 401
            bodyContains: "Authentication credentials were not provided"
        prerequisites: *python-prerequisites

      granian:
        dir: src
        route: true
        dependsOn: [db, broker]
        prepare: [py-deps, py-deps-webserver, init-dirs]
        beforeStart: [migrate]
        envFiles: *backend-env-files
        secrets: *backend-secrets
        env:
          <<: *backend-env
          GRANIAN_HOST: "127.0.0.1"
          GRANIAN_PORT: "{{ port }}"
          GRANIAN_WORKERS: "1"
          PAPERLESS_CORS_ALLOWED_HOSTS: "{{ services.ui?.exports.origin ?? 'http://localhost:8000' }}"
          PAPERLESS_CSRF_TRUSTED_ORIGINS: "{{ services.ui?.exports.origin ?? 'http://localhost:8000' }}"
        command: |
          set -eu
          if [ -z "$${PAPERLESS_SECRET_KEY:-}" ]; then
            PAPERLESS_SECRET_KEY="$(cat "{{ worktree.dataDir }}/secret_key")"
            export PAPERLESS_SECRET_KEY
          fi
          exec ../.venv/bin/granian --interface asginl --ws --loop uvloop "paperless.asgi:application"
        ready:
          http: "{{ internalUrl }}/accounts/login/"
          status: 200
          bodyContains: "Paperless-ngx"
          timeout: 60s
        verify:
          login-page:
            http: "{{ origin }}/accounts/login/"
            status: 200
            bodyContains: "Paperless-ngx"
          api-auth-gate:
            http: "{{ origin }}/api/documents/"
            status: 401
            bodyContains: "Authentication credentials were not provided"
        prerequisites: *python-prerequisites

      dev-fixed:
        # Fixed localhost:8000 required by src-ui/src/environments/environment.ts
        # (apiBaseUrl: 'http://localhost:8000/api/', webSocketHost: 'localhost:8000').
        dir: src
        route:
          host: localhost
          appPort: 8000
        dependsOn: [db]
        prepare: [py-deps, init-dirs]
        beforeStart: [migrate]
        envFiles: *backend-env-files
        secrets: *backend-secrets
        env:
          <<: *backend-env
          PAPERLESS_CORS_ALLOWED_HOSTS: "{{ services.ui?.exports.origin ?? 'http://localhost:4200' }}"
          PAPERLESS_CSRF_TRUSTED_ORIGINS: "{{ services.ui?.exports.origin ?? 'http://localhost:4200' }}"
        command: |
          set -eu
          if [ -z "$${PAPERLESS_SECRET_KEY:-}" ]; then
            PAPERLESS_SECRET_KEY="$(cat "{{ worktree.dataDir }}/secret_key")"
            export PAPERLESS_SECRET_KEY
          fi
          exec ../.venv/bin/python manage.py runserver "127.0.0.1:8000" --noreload
        ready:
          http: "http://127.0.0.1:8000/accounts/login/"
          status: 200
          bodyContains: "Paperless-ngx"
          timeout: 60s
        verify:
          login-page:
            http: "{{ origin }}/accounts/login/"
            status: 200
            bodyContains: "Paperless-ngx"
          api-auth-gate:
            http: "{{ origin }}/api/documents/"
            status: 401
            bodyContains: "Authentication credentials were not provided"
          cors-ui-origin:
            http: "{{ origin }}/api/documents/"
            method: OPTIONS
            headers:
              Origin: "{{ services.ui?.exports.origin ?? 'http://localhost:4200' }}"
              Access-Control-Request-Method: "GET"
            status: 200
            responseHeaders:
              access-control-allow-origin: "{{ services.ui?.exports.origin ?? 'http://localhost:4200' }}"
        prerequisites: *python-prerequisites

      e2e:
        # Disposable seeded backend hardcoded to localhost:8001 inside src-ui/e2e/backend.py
        # and src-ui/src/environments/environment.e2e.ts.
        dir: src-ui
        route:
          host: localhost
          appPort: 8001
        prepare: [py-deps]
        command: ../.venv/bin/python e2e/backend.py
        ready:
          http: "http://127.0.0.1:8001/accounts/login/"
          status: 200
          bodyContains: "Paperless-ngx"
          timeout: 120s
        verify:
          login-page:
            http: "{{ origin }}/accounts/login/"
            status: 200
            bodyContains: "Paperless-ngx"
          api-auth-gate:
            http: "{{ origin }}/api/documents/"
            status: 401
            bodyContains: "Authentication credentials were not provided"
        prerequisites: *python-prerequisites

  ui:
    environments:
      local:
        # Fixed localhost:4200 required by src/paperless/auth.py (AngularApiAuthenticationOverride
        # checks Referer.startswith("http://localhost:4200/")) and settings/__init__.py DEBUG CORS/CSRF.
        dir: src-ui
        route:
          host: localhost
          appPort: 4200
        requires: [webserver]
        compatibleWith:
          webserver: [dev-fixed]
        prepare: [ui-deps]
        exports:
          origin: "{{ origin }}"
        command: pnpm exec ng serve --host localhost --port 4200
        ready:
          http: "{{ origin }}/"
          status: 200
          bodyContains: "Paperless-ngx"
          timeout: 120s
        verify:
          index:
            http: "{{ origin }}/"
            status: 200
            bodyContains: "pngx-root"
        prerequisites:
          pnpm:
            command: command -v pnpm
            hint: Install pnpm 11+ to install and run the Angular front end.
      e2e:
        # Fixed localhost:4200 required by src-ui/playwright.config.ts and e2e backend CORS/CSRF.
        dir: src-ui
        route:
          host: localhost
          appPort: 4200
        requires: [webserver]
        compatibleWith:
          webserver: [e2e]
        prepare: [ui-deps]
        exports:
          origin: "{{ origin }}"
        command: pnpm exec ng serve --configuration=e2e --host localhost --port 4200
        ready:
          http: "{{ origin }}/"
          status: 200
          bodyContains: "Paperless-ngx"
          timeout: 120s
        verify:
          index:
            http: "{{ origin }}/"
            status: 200
            bodyContains: "pngx-root"
        prerequisites:
          pnpm:
            command: command -v pnpm
            hint: Install pnpm 11+ to install and run the Angular front end.
      built:
        # Production Angular build uses relative document.baseURI + 'api/' (environment.prod.ts),
        # so Django can serve it on any dynamic port.
        prepare: [ui-deps, ui-build]
        compatibleWith:
          webserver: [local, granian, dev-fixed]
        exports:
          mode: built
          origin: "http://localhost:8000"

  worker:
    environments:
      local:
        dir: src
        dependsOn: [db, broker, webserver]
        prepare: [py-deps, init-dirs]
        envFiles: *backend-env-files
        secrets: *backend-secrets
        env:
          <<: *backend-env
          PAPERLESS_REDIS: "{{ services.broker.exports.redisUrl }}"
          PAPERLESS_CHANNELS_BACKEND: "{{ services.broker.exports.channelsBackend }}"
        command: |
          set -eu
          if [ -z "$${PAPERLESS_SECRET_KEY:-}" ]; then
            PAPERLESS_SECRET_KEY="$(cat "{{ worktree.dataDir }}/secret_key")"
            export PAPERLESS_SECRET_KEY
          fi
          exec ../.venv/bin/celery --skip-checks --app paperless worker --loglevel INFO --without-mingle --without-gossip
        prerequisites: *python-prerequisites

  scheduler:
    environments:
      local:
        dir: src
        dependsOn: [db, broker, webserver]
        prepare: [py-deps, init-dirs]
        envFiles: *backend-env-files
        secrets: *backend-secrets
        env:
          <<: *backend-env
          PAPERLESS_REDIS: "{{ services.broker.exports.redisUrl }}"
          PAPERLESS_CHANNELS_BACKEND: "{{ services.broker.exports.channelsBackend }}"
        command: |
          set -eu
          if [ -z "$${PAPERLESS_SECRET_KEY:-}" ]; then
            PAPERLESS_SECRET_KEY="$(cat "{{ worktree.dataDir }}/secret_key")"
            export PAPERLESS_SECRET_KEY
          fi
          exec ../.venv/bin/celery --skip-checks --app paperless beat --loglevel INFO
        prerequisites: *python-prerequisites

  consumer:
    environments:
      local:
        dir: src
        dependsOn: [db, broker, webserver]
        prepare: [py-deps, init-dirs]
        envFiles: *backend-env-files
        secrets: *backend-secrets
        env:
          <<: *backend-env
          PAPERLESS_REDIS: "{{ services.broker.exports.redisUrl }}"
          PAPERLESS_CHANNELS_BACKEND: "{{ services.broker.exports.channelsBackend }}"
        command: |
          set -eu
          if [ -z "$${PAPERLESS_SECRET_KEY:-}" ]; then
            PAPERLESS_SECRET_KEY="$(cat "{{ worktree.dataDir }}/secret_key")"
            export PAPERLESS_SECRET_KEY
          fi
          exec ../.venv/bin/python manage.py document_consumer --skip-checks
        prerequisites: *python-prerequisites

  flower:
    environments:
      local:
        dir: src
        route: true
        dependsOn: [broker]
        prepare: [py-deps, init-dirs]
        envFiles: *backend-env-files
        secrets: *backend-secrets
        env:
          PAPERLESS_DEBUG: "true"
          PAPERLESS_DATA_DIR: "{{ worktree.dataDir }}/data"
          PAPERLESS_LOGGING_DIR: "{{ worktree.dataDir }}/log"
          PAPERLESS_REDIS: "{{ services.broker.exports.redisUrl }}"
          PAPERLESS_REDIS_PREFIX: "rt_{{ worktree.dbSlug }}:"
          PAPERLESS_CHANNELS_BACKEND: "{{ services.broker.exports.channelsBackend }}"
          PAPERLESS_AI_ENABLED: "false"
        command: |
          set -eu
          if [ -z "$${PAPERLESS_SECRET_KEY:-}" ]; then
            PAPERLESS_SECRET_KEY="$(cat "{{ worktree.dataDir }}/secret_key")"
            export PAPERLESS_SECRET_KEY
          fi
          exec ../.venv/bin/celery --app paperless flower --address=127.0.0.1 --port="{{ port }}"
        ready:
          http: "{{ internalUrl }}/healthcheck"
          status: 200
          timeout: 30s
        verify:
          healthcheck:
            http: "{{ origin }}/healthcheck"
            status: 200
            bodyContains: "OK"
        prerequisites: *python-prerequisites

  docs:
    environments:
      local:
        route: true
        prepare: [py-deps]
        command: .venv/bin/zensical serve --dev-addr "127.0.0.1:{{ port }}"
        ready:
          http: "{{ internalUrl }}/"
          status: 200
          bodyContains: "Paperless-ngx"
          timeout: 60s
        verify:
          home:
            http: "{{ origin }}/"
            status: 200
            bodyContains: "Paperless-ngx"
        prerequisites: *python-prerequisites
```
