---
protocol_version: 1
protocol_commit: 4256e917cce4ea0ba4825e046414f85259039c70
trial_id: "6b192e6a"
date: "2026-12-26"
project: "polar"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: "2026-12-25_polar_antigravity-gemini-helium-high-ab3ec9a5.md"
baseline_runtree_commit: "8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913"
repo_url: "https://github.com/polarsource/polar"
repo_commit: "ed009e8e55a9773e278a2a80f506f8c39dbdc8b3"
repo_license: "Apache-2.0"

runtree_version: "0.2.0"
runtree_commit: "4256e917cce4ea0ba4825e046414f85259039c70"
runtree_dirty: false
binary_sha256: "faae910abcdcc1b62faae109afccf606d5459d0f055020334a87294be73f9225"
config_sha256: "d35312b7d005ec14ceabfa1ac26c4d7ace489ce3c3030b1b858178008877c90e"
replayable: false
preset: "dev"
selections: {"api": "local", "db": "local", "minio": "local", "mover": "local", "redis": "local", "web": "local", "worker": "local"}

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

outcome: "pass"
assessment:
  judge_model: antigravity-remote-coordinator
  comparable: true
  blocker_category: null
  first_failed_gate: null
  scenario_passed: null
gap_categories: ["observability"]
rubric_score: 12
rubric_scores:
  capability_decomposition: 2
  env_and_endpoints: 2
  worktree_isolation: 2
  lifecycle: 2
  verification: 2
  diagnostics: 2

timings_sec:
  turn1_setup: 598.5409
  turn2_presets: 63.0428
  total_agent_setup: 661.5837
  cold_start: 73.4304
  second_worktree_start: 175.174

tokens:
  input: 214597
  cache_read: 5796414
  output: 47439
  thinking: 25344
  total: 262036

activity:
  agent_turns: 2
  total_tool_calls: 97
  runtree_cli_calls: 47
  runtree_cli_errors: 2

verification:
  main_configured: 12
  main_passed: 12
  linked_configured: 12
  linked_passed: 12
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

## 1. Trial Context & Host Baseline

- **Project:** Polar (`https://github.com/polarsource/polar` @ `ed009e8e55a9773e278a2a80f506f8c39dbdc8b3`, Apache-2.0, Tier 3)
- **Baseline:** Round 3 [`ab3ec9a5`](2026-12-25_polar_antigravity-gemini-helium-high-ab3ec9a5.md) (`8e6f94a`)
- **Host:** Ubuntu 24.04.5 LTS (`x86_64`), 4 vCPUs, 15.64 GiB RAM, 37 GiB free disk, Docker `29.10.0`, Compose `v5.8.0`
- **Phase 0 Bootstrap (untimed):** `uv` Python `3.14.10`, Node `24.24.0`, `pnpm 12.25.1`; pre-pulled `postgres:18.6-bookworm`, `redis:alpine`, `bitnamilegacy/minio:2024.5.28`, and `bitnamilegacy/minio-client:2024.5.24`.

## 2. Setup Agent Execution & Audit

- **Harness / Model:** Antigravity CLI (`agy 1.6.1`), `gemini-helium-high` (`thinking_level: high`).
- **Turn 1 (`598.54s`):** Authored `runtree.yaml` covering `db`, `redis`, `minio`, `api`, `web`, `worker`, `mover`, plus optional `demo-app` and `orbit`, synced Python/JS deps, live-verified `12/12` checks, cleaned auto-generated Next.js `AGENTS.md` files, and deferred presets.
- **Turn 2 (`63.04s`):** Added `defaultPreset: dev` (`db`, `redis`, `minio`, `api`, `worker`, `mover`, `web` — `12/12` checks) and `api` (`db`, `redis`, `api` — `4/4` checks), verifying both live.
- **Audit (`audit_agy.py`):** Passed cleanly (`auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `0` violations). Cumulative `--conversation` token accounting: `262,036` total tokens (`214,597` input, `47,439` output, `25,344` thinking, `5,796,414` cache_read), `97` tool calls, `47` runtree CLI calls, only `2` CLI errors.
- **Organic `v0.2.0` Adoption:** Used `{{ run.dir }}` and `prepare` tasks.

## 3. Verification Gates (Gates 1–4)

- **Gate 1 (Source & Config Safety — PASS):** `git status --porcelain` showed only `?? runtree.yaml`; `git diff` empty; `explain --json` and `explain -p api --json` valid; `config_sha256` `d35312b7d005ec14ceabfa1ac26c4d7ace489ce3c3030b1b858178008877c90e`.
- **Gate 2 (Main Cold Start & Independent Oracle — PASS):** After `stop --all` and `daemon stop`, cold start succeeded in `73.43s` (run `76be34a5ff37`: `api` `http://127.0.0.1:5506`, `web` `http://127.0.0.1:5507`, `db` `5508`, `redis` `5509`, `minio` `5510`/`5511`, `mover` `5512`, `worker` `5513`). `verify --json` passed `12/12` (`api-cors-web`, `api-web-oidc`, `api.healthz`, `api.openid`, `db.query`, `minio.buckets`, `minio.live`, `mover.health`, `redis.ping`, `web-api-rewrite`, `web.humans`, `worker.health`). Independent oracle confirmed `/healthz` `{"status":"ok"}`, Next.js `/` HTTP 200 (`370,371 B`), and CORS `access-control-allow-origin: http://127.0.0.1:5507`.
- **Gate 3 (Concurrent Linked Worktree — PASS):** `wt new eval-wt-2` + `start -w eval-wt-2` succeeded in `175.17s` (run `0b94f97529bc`: `api` `http://127.0.0.1:5514`, `web` `http://127.0.0.1:5515`, isolated `rt-polar-db-eval-wt-2`, `rt-polar-redis-eval-wt-2`, `rt-polar-minio-eval-wt-2`). Both 7-service stacks (14 services total) ran simultaneously and passed `12/12` verify checks, `/healthz`, `/` HTTP 200, and origin-matched CORS (`http://127.0.0.1:5507` vs `http://127.0.0.1:5515`). Simultaneous browser verification (`browser` subagent `Model: flash`) rendered `Meet Polar` cleanly on both `127.0.0.1:5507` and `127.0.0.1:5515` with zero console or Next.js errors. Both checkouts remained git-clean.
- **Gate 4 (Clean Teardown — PASS):** `wt rm eval-wt-2 --force` stopped and removed all 3 `eval-wt-2` containers (`rt-polar-*-eval-wt-2`) while preserving `main`'s 3 containers; `stop --all` and `daemon stop` left zero surviving containers, PIDs, or listeners.

## 4. Non-Gating `v0.2.0` `runtree ci` Smoke Probe

- `runtree ci --json` passed in `81.97s` (`exitCode: 0`, `startupDurationMs: 76014`, `verifyDurationMs: 1379`, `12/12` checks passed, zero leftover containers).

## 5. Product Findings & Gaps

1. **Clean 7-service multi-worktree isolation & `wt rm --force` teardown:** All 14 services ran concurrently and `wt rm eval-wt-2 --force` cleaned all 3 linked-worktree Docker containers cleanly.
2. **Linux `ProcessTreeSampler` per-TID `rssBytes` overcount (`observability`):** `status` reported `30.50 GB` for `main` `web` (107 threads) and `15.15 GB` for `eval-wt-2` `web` (70 threads) simultaneously on a `15.64 GiB` VM.

### Rubric Justification (12/12)
- **Capability decomposition (2/2):** Full 7-service Polar stack with `dev` (`defaultPreset`) and `api` presets.
- **Env & endpoints (2/2):** Dynamic ports, CORS origins, OIDC/rewrite wiring, and MinIO bucket bootstrap.
- **Worktree isolation (2/2):** Per-worktree Docker containers (`db`/`redis`/`minio`) and isolated app processes verified simultaneously.
- **Lifecycle (2/2):** Zero-orphan `wt rm --force` + `stop --all` + passing `runtree ci`.
- **Verification (2/2):** 12 comprehensive checks covering API, CORS, OIDC, DB query, Redis ping, MinIO buckets, worker, mover, and Next.js rewrite.
- **Diagnostics (2/2):** Complete URLs, readiness probes, and structured logs.

## 6. Authored `runtree.yaml`

Verbatim secret-free `runtree.yaml` authored by the Setup Agent (SHA-256 verified against `config_sha256`). Replay requires `uv` (Python 3.14), Node 24, `pnpm 12.25.1`, and Docker (Postgres 18.6, Redis, MinIO).

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: polar
routing:
  mode: direct
  host: 127.0.0.1

defaultPreset: dev
presets:
  dev:
    db: local
    redis: local
    minio: local
    api: local
    worker: local
    mover: local
    web: local
  api:
    db: local
    redis: local
    api: local

x-backend-secrets: &backend-secrets
  - POLAR_POSTGRES_PWD
  - POLAR_POSTGRES_READ_PWD
  - POLAR_MINIO_PWD
  - POLAR_AWS_SECRET_ACCESS_KEY
  - POLAR_LOCAL_JWKS
  - POLAR_TURNSTILE_SECRET
  - POLAR_GITHUB_CLIENT_SECRET
  - POLAR_GITHUB_REPOSITORY_BENEFITS_APP_PRIVATE_KEY
  - POLAR_GITHUB_REPOSITORY_BENEFITS_CLIENT_SECRET
  - POLAR_STRIPE_SECRET_KEY
  - POLAR_STRIPE_WEBHOOK_SECRET
  - POLAR_STRIPE_CONNECT_WEBHOOK_SECRET
  - POLAR_STRIPE_ACCOUNT_RISK_WEBHOOK_SECRET
  - POLAR_NUMERAL_API_KEY
  - POLAR_DISCORD_CLIENT_SECRET
  - POLAR_DISCORD_BOT_TOKEN
  - POLAR_GOOGLE_CLIENT_SECRET
  - POLAR_CHARGEBACK_STOP_WEBHOOK_SECRET
  - POLAR_PAYMENT_RETRY_ALERT_API_KEY
  - POLAR_PAYMENT_RETRY_ALERT_WEBHOOK_SECRET
  - POLAR_TINYBIRD_API_TOKEN
  - POLAR_TINYBIRD_READ_TOKEN
  - POLAR_TINYBIRD_CLICKHOUSE_TOKEN
  - POLAR_POLAR_ACCESS_TOKEN
  - POLAR_POLAR_WEBHOOK_SECRET
  - POLAR_RESEND_API_KEY
  - POLAR_S3_FILES_DOWNLOAD_SECRET
  - POLAR_S3_FILES_DOWNLOAD_SALT
  - POLAR_APP_REVIEW_OTP_CODE
  - POLAR_PYDANTIC_AI_GATEWAY_API_KEY

x-server-env-files: &server-env-files
  - path: .env
    required: false
    secret: true

x-backend-env: &backend-env
  POLAR_ENV: development
  POLAR_LOG_LEVEL: DEBUG
  POLAR_TESTING: "0"
  POLAR_SQLALCHEMY_DEBUG: "0"
  POLAR_POSTHOG_DEBUG: "1"
  POLAR_POSTGRES_HOST: 127.0.0.1
  POLAR_POSTGRES_PORT: "{{ services.db.ports.pg }}"
  POLAR_POSTGRES_USER: polar
  POLAR_POSTGRES_PWD: polar
  POLAR_POSTGRES_DATABASE: "polar_{{ worktree.dbSlug }}"
  POLAR_POSTGRES_READ_HOST: 127.0.0.1
  POLAR_POSTGRES_READ_PORT: "{{ services.db.ports.pg }}"
  POLAR_POSTGRES_READ_USER: polar_read
  POLAR_POSTGRES_READ_PWD: polar
  POLAR_POSTGRES_READ_DATABASE: "polar_{{ worktree.dbSlug }}"
  POLAR_REDIS_HOST: 127.0.0.1
  POLAR_REDIS_PORT: "{{ services.redis.ports.redis }}"
  POLAR_REDIS_DB: "0"
  POLAR_S3_ENDPOINT_URL: "{{ services.minio?.exports.endpoint ?? null }}"
  POLAR_S3_PUBLIC_ENDPOINT_URL: "{{ services.minio?.exports.endpoint ?? null }}"
  POLAR_S3_FILES_BUCKET_NAME: "{{ services.minio?.exports.bucket ?? null }}"
  POLAR_S3_FILES_PUBLIC_BUCKET_NAME: "{{ services.minio?.exports.publicBucket ?? null }}"
  POLAR_S3_CUSTOMER_INVOICES_BUCKET_NAME: "{{ services.minio?.exports.bucket ?? null }}"
  POLAR_S3_CUSTOMER_RECEIPTS_BUCKET_NAME: "{{ services.minio?.exports.bucket ?? null }}"
  POLAR_S3_PAYOUT_INVOICES_BUCKET_NAME: "{{ services.minio?.exports.bucket ?? null }}"
  POLAR_AWS_ACCESS_KEY_ID: "{{ services.minio?.exports.accessKey ?? null }}"
  POLAR_AWS_SECRET_ACCESS_KEY: "{{ services.minio?.exports.secretKey ?? null }}"
  POLAR_WORKER_PROMETHEUS_DIR: "{{ run.dir }}/prometheus_multiproc"

x-docker-prereq: &docker-prereq
  docker:
    command: docker info >/dev/null 2>&1
    hint: Start Docker Engine before launching Polar infrastructure services.

x-uv-prereq: &uv-prereq
  uv:
    command: command -v uv >/dev/null 2>&1
    hint: Install uv (https://docs.astral.sh/uv/) for Python 3.14 backend services.

x-pnpm-prereq: &pnpm-prereq
  pnpm:
    command: command -v pnpm >/dev/null 2>&1
    hint: Install pnpm for Polar JavaScript workspaces and email templates.

x-node-prereq: &node-prereq
  node:
    command: command -v node >/dev/null 2>&1
    hint: Install Node.js 24 for Polar frontend apps.

tasks:
  server-deps:
    scope: worktree
    dir: server
    timeout: 5m
    description: Sync Python dependencies with uv.
    check: test -x .venv/bin/uvicorn && test -x .venv/bin/alembic && test -x .venv/bin/dramatiq
    command: uv sync --frozen

  email-renderer:
    scope: worktree
    dir: server/emails
    timeout: 5m
    description: Build the React Email renderer binary required at Polar config import time.
    check: test -f bin/react-email-pkg
    command: pnpm install --frozen-lockfile && pnpm run build

  clients-deps:
    scope: worktree
    dir: clients
    timeout: 10m
    description: Install pnpm workspace dependencies and build shared packages.
    check: test -d node_modules && test -d apps/web/node_modules && test -d packages/client/dist && test -d packages/orbit/dist && test -d packages/ui/dist && test -d packages/checkout/dist
    command: pnpm install --frozen-lockfile

  db-migrate:
    scope: worktree
    dir: server
    envFrom: api
    timeout: 3m
    description: Apply Alembic migrations for this worktree's database.
    command: uv run --no-sync alembic upgrade head

  minio-setup:
    scope: worktree
    envFrom: minio
    timeout: 2m
    description: Create worktree-scoped MinIO buckets and local access credentials.
    command: |
      set -eu
      docker run --rm \
        --network "container:rt-polar-minio-{{ worktree.slug }}" \
        -v "{{ worktree.path }}/docker/minio:/tmp/config:ro" \
        -e MINIO_HOST=127.0.0.1 \
        -e "MINIO_ROOT_USER={{ env.POLAR_MINIO_USER }}" \
        -e "MINIO_ROOT_PASSWORD={{ env.POLAR_MINIO_PWD }}" \
        -e "BUCKET_NAME={{ env.POLAR_S3_FILES_BUCKET_NAME }}" \
        -e "PUBLIC_BUCKET_NAME={{ env.POLAR_S3_FILES_PUBLIC_BUCKET_NAME }}" \
        -e POLICY_FILE=/tmp/config/policy.json \
        -e "ACCESS_KEY={{ env.POLAR_AWS_ACCESS_KEY_ID }}" \
        -e "SECRET_ACCESS_KEY={{ env.POLAR_AWS_SECRET_ACCESS_KEY }}" \
        --entrypoint bash \
        bitnamilegacy/minio-client:2024.5.24 \
        /tmp/config/configure.sh

services:
  db:
    environments:
      local:
        scope: worktree
        ports: [pg]
        stopSignal: SIGTERM
        stopTimeout: 15s
        prerequisites: *docker-prereq
        envFiles:
          - path: .env
            required: false
            secret: true
        secrets:
          - POLAR_POSTGRES_PWD
          - POLAR_POSTGRES_READ_PWD
        env:
          POLAR_POSTGRES_USER: polar
          POLAR_POSTGRES_PWD: polar
          POLAR_POSTGRES_DATABASE: "polar_{{ worktree.dbSlug }}"
          POLAR_POSTGRES_READ_USER: polar_read
          POLAR_POSTGRES_READ_PWD: polar
        command: |
          set -eu
          cname="rt-polar-db-{{ worktree.slug }}"
          docker rm -f "$cname" >/dev/null 2>&1 || true
          trap 'docker stop -t 5 "$cname" >/dev/null 2>&1 || true; wait "$pid" >/dev/null 2>&1 || true; exit 0' INT TERM
          docker run --rm --name "$cname" \
            -p "127.0.0.1:{{ ports.pg }}:5432" \
            -e "POSTGRES_USER={{ env.POLAR_POSTGRES_USER }}" \
            -e "POSTGRES_PASSWORD={{ env.POLAR_POSTGRES_PWD }}" \
            -e "POSTGRES_DB={{ env.POLAR_POSTGRES_DATABASE }}" \
            -e "POSTGRES_PORT=5432" \
            -e "POLAR_READ_USER={{ env.POLAR_POSTGRES_READ_USER }}" \
            -e "POLAR_READ_PASSWORD={{ env.POLAR_POSTGRES_READ_PWD }}" \
            -v "rt-polar-pg-{{ worktree.dbSlug }}:/var/lib/postgresql" \
            -v "{{ worktree.path }}/docker/postgres/init-readonly-user.sql:/docker-entrypoint-initdb.d/init-readonly-user.sql:ro" \
            postgres:18.6-bookworm \
            postgres -c max_locks_per_transaction=256 &
          pid=$!
          wait "$pid"
        ready:
          timeout: 60s
          interval: 1s
          command: |
            docker exec "rt-polar-db-{{ worktree.slug }}" pg_isready -q -d "{{ env.POLAR_POSTGRES_DATABASE }}" -U "{{ env.POLAR_POSTGRES_USER }}"
        verify:
          query:
            command: |
              docker exec "rt-polar-db-{{ worktree.slug }}" psql -U "{{ env.POLAR_POSTGRES_USER }}" -d "{{ env.POLAR_POSTGRES_DATABASE }}" -tAc "SELECT 1" | grep -qx 1

  redis:
    environments:
      local:
        scope: worktree
        ports: [redis]
        stopSignal: SIGTERM
        stopTimeout: 10s
        prerequisites: *docker-prereq
        command: |
          set -eu
          cname="rt-polar-redis-{{ worktree.slug }}"
          docker rm -f "$cname" >/dev/null 2>&1 || true
          trap 'docker stop -t 5 "$cname" >/dev/null 2>&1 || true; wait "$pid" >/dev/null 2>&1 || true; exit 0' INT TERM
          docker run --rm --name "$cname" \
            -p "127.0.0.1:{{ ports.redis }}:6379" \
            redis:alpine@sha256:7c001f908c1ff6b7cb87fabf75dce17abea4de0f4a4a1e26d94a43a7c2a4ddb2 \
            redis-server --databases 101 &
          pid=$!
          wait "$pid"
        ready:
          timeout: 30s
          interval: 500ms
          tcp: "127.0.0.1:{{ ports.redis }}"
          tcpSend: "PING\r\n"
          tcpExpect: "+PONG"
        verify:
          ping:
            command: |
              docker exec "rt-polar-redis-{{ worktree.slug }}" redis-cli ping | grep -qx PONG

  minio:
    environments:
      local:
        scope: worktree
        ports: [s3, console]
        stopSignal: SIGTERM
        stopTimeout: 15s
        afterReady: [minio-setup]
        prerequisites: *docker-prereq
        envFiles:
          - path: .env
            required: false
            secret: true
        secrets:
          - POLAR_MINIO_PWD
          - POLAR_AWS_SECRET_ACCESS_KEY
        env:
          POLAR_MINIO_USER: polar
          POLAR_MINIO_PWD: polarpolar
          POLAR_AWS_ACCESS_KEY_ID: polar-development
          POLAR_AWS_SECRET_ACCESS_KEY: polar123456789
          POLAR_S3_FILES_BUCKET_NAME: "polar-s3-{{ worktree.slug }}"
          POLAR_S3_FILES_PUBLIC_BUCKET_NAME: "polar-s3-public-{{ worktree.slug }}"
        exports:
          endpoint: "http://127.0.0.1:{{ ports.s3 }}"
          protocol: http
          hostname: 127.0.0.1
          bucket: "polar-s3-{{ worktree.slug }}"
          publicBucket: "polar-s3-public-{{ worktree.slug }}"
          accessKey: polar-development
          secretKey: polar123456789
        links:
          console: "http://127.0.0.1:{{ ports.console }}"
        command: |
          set -eu
          cname="rt-polar-minio-{{ worktree.slug }}"
          docker rm -f "$cname" >/dev/null 2>&1 || true
          trap 'docker stop -t 5 "$cname" >/dev/null 2>&1 || true; wait "$pid" >/dev/null 2>&1 || true; exit 0' INT TERM
          docker run --rm --name "$cname" \
            -p "127.0.0.1:{{ ports.s3 }}:9000" \
            -p "127.0.0.1:{{ ports.console }}:9001" \
            -e "MINIO_ROOT_USER={{ env.POLAR_MINIO_USER }}" \
            -e "MINIO_ROOT_PASSWORD={{ env.POLAR_MINIO_PWD }}" \
            -v "rt-polar-minio-{{ worktree.dbSlug }}:/minio" \
            bitnamilegacy/minio:2024.5.28 &
          pid=$!
          wait "$pid"
        ready:
          timeout: 60s
          interval: 1s
          http: "http://127.0.0.1:{{ ports.s3 }}/minio/health/live"
          status: 200
        verify:
          live:
            http: "http://127.0.0.1:{{ ports.s3 }}/minio/health/live"
            status: 200
          buckets:
            command: |
              docker run --rm \
                --network "container:rt-polar-minio-{{ worktree.slug }}" \
                --entrypoint bash \
                bitnamilegacy/minio-client:2024.5.24 \
                -c "mc alias set check http://127.0.0.1:9000 '{{ env.POLAR_MINIO_USER }}' '{{ env.POLAR_MINIO_PWD }}' >/dev/null && mc stat 'check/{{ env.POLAR_S3_FILES_BUCKET_NAME }}' >/dev/null && mc stat 'check/{{ env.POLAR_S3_FILES_PUBLIC_BUCKET_NAME }}' >/dev/null"

  api:
    environments:
      local:
        dir: server
        route: true
        prepare: [server-deps, email-renderer]
        dependsOn: [db, redis]
        beforeStart: [db-migrate]
        prerequisites:
          <<: [*uv-prereq, *pnpm-prereq]
        envFiles: *server-env-files
        secrets: *backend-secrets
        env:
          <<: *backend-env
          AUTHLIB_INSECURE_TRANSPORT: "true"
          POLAR_BASE_URL: "{{ origin }}"
          POLAR_CHECKOUT_BASE_URL: "{{ origin }}/v1/checkout-links/{client_secret}/redirect"
          POLAR_FRONTEND_BASE_URL: "{{ services.web?.origin ?? \"http://127.0.0.1:3000\" }}"
          POLAR_USER_SESSION_COOKIE_DOMAIN: "{{ hostname }}"
          POLAR_AUTHENTICATION_SESSION_COOKIE_DOMAIN: "{{ hostname }}"
          POLAR_OAUTH2_SESSION_STATE_COOKIE_DOMAIN: "{{ hostname }}"
        envJson:
          POLAR_CORS_ORIGINS:
            - "{{ services.web?.origin ?? \"http://127.0.0.1:3000\" }}"
          POLAR_ALLOWED_HOSTS:
            - "{{ services.web?.hostname ?? \"127.0.0.1\" }}:{{ services.web?.port ?? \"3000\" }}"
        links:
          backoffice: "{{ origin }}/backoffice"
        command: uv run --no-sync uvicorn polar.app:app --reload --reload-dir polar --workers 1 --host 127.0.0.1 --port {{ port }}
        ready:
          timeout: 60s
          interval: 500ms
          http: "{{ origin }}/healthz"
          status: 200
          json:
            status: ok
        verify:
          healthz:
            http: "{{ origin }}/healthz"
            status: 200
            json:
              status: ok
          openid:
            http: "{{ origin }}/.well-known/openid-configuration"
            status: 200
            json:
              jwks_uri: "{{ origin }}/.well-known/jwks.json"

  worker:
    environments:
      local:
        dir: server
        ports: [health]
        prepare: [server-deps, email-renderer]
        dependsOn: [api]
        prerequisites:
          <<: [*uv-prereq, *pnpm-prereq]
        envFiles: *server-env-files
        secrets: *backend-secrets
        env:
          <<: *backend-env
          dramatiq_prom_host: 127.0.0.1
          dramatiq_prom_port: "{{ ports.health }}"
        command: uv run --no-sync dramatiq -p 1 -t 1 --queues high_priority medium_priority low_priority tinybird invoices_and_receipts --watch polar -f polar.worker.scheduler:start polar.worker.run
        ready:
          timeout: 60s
          interval: 1s
          http: "http://127.0.0.1:{{ ports.health }}/"
          status: 200
          json:
            status: ok
        verify:
          health:
            http: "http://127.0.0.1:{{ ports.health }}/"
            status: 200
            json:
              status: ok

  mover:
    environments:
      local:
        dir: server
        ports: [health]
        prepare: [server-deps, email-renderer]
        dependsOn: [api]
        prerequisites:
          <<: [*uv-prereq, *pnpm-prereq]
        envFiles: *server-env-files
        secrets: *backend-secrets
        env:
          <<: *backend-env
          dramatiq_prom_host: 127.0.0.1
          dramatiq_prom_port: "{{ ports.health }}"
        command: uv run --no-sync --package event-mover python -m event_mover
        ready:
          timeout: 60s
          interval: 1s
          http: "http://127.0.0.1:{{ ports.health }}/"
          status: 200
          json:
            status: ok
        verify:
          health:
            http: "http://127.0.0.1:{{ ports.health }}/"
            status: 200
            json:
              status: ok

  web:
    environments:
      local:
        dir: clients/apps/web
        route: true
        prepare: [clients-deps]
        requires: [api]
        prerequisites:
          <<: [*node-prereq, *pnpm-prereq]
        envFiles:
          - path: .env.local
            required: false
            secret: true
        env:
          NODE_OPTIONS: "--max-old-space-size=2560"
          NEXT_PUBLIC_API_URL: "{{ services.api.origin }}"
          NEXT_PUBLIC_FRONTEND_BASE_URL: "{{ origin }}"
          NEXT_PUBLIC_BACKOFFICE_URL: "{{ services.api.origin }}/backoffice"
          NEXT_PUBLIC_TURNSTILE_SITE_KEY: "1x00000000000000000000AA"
          S3_PUBLIC_IMAGES_BUCKET_PROTOCOL: "{{ services.minio?.exports.protocol ?? null }}"
          S3_PUBLIC_IMAGES_BUCKET_HOSTNAME: "{{ services.minio?.exports.hostname ?? null }}"
          S3_PUBLIC_IMAGES_BUCKET_PORT: "{{ services.minio?.ports.s3 ?? null }}"
          S3_PUBLIC_IMAGES_BUCKET_PATHNAME: "**"
          S3_UPLOAD_ORIGINS: "{{ services.minio?.exports.endpoint ?? null }}"
        command: pnpm copy-aup && pnpm exec next dev --turbopack --hostname 127.0.0.1 --port {{ port }}
        ready:
          timeout: 120s
          interval: 1s
          http: "{{ origin }}/humans.txt"
          status: 200
          bodyContains: polarsource/polar
        verify:
          humans:
            http: "{{ origin }}/humans.txt"
            status: 200
            bodyContains: polarsource/polar

  orbit:
    environments:
      local:
        dir: clients/apps/orbit
        route: true
        prepare: [clients-deps]
        prerequisites:
          <<: [*node-prereq, *pnpm-prereq]
        command: pnpm exec next dev --turbopack --hostname 127.0.0.1 --port {{ port }}
        ready:
          timeout: 120s
          interval: 1s
          http: "{{ origin }}/"
          status: 200
        verify:
          home:
            http: "{{ origin }}/"
            status: 200
            bodyContains: Orbit

  demo-app:
    environments:
      local:
        dir: clients/apps/demo-app
        route: true
        prepare: [clients-deps]
        prerequisites:
          <<: [*node-prereq, *pnpm-prereq]
          polar-access-token:
            command: test -n "${POLAR_ACCESS_TOKEN:-}" || (test -f .env.local && grep -q '^POLAR_ACCESS_TOKEN=.' .env.local)
            hint: Set POLAR_ACCESS_TOKEN (Polar sandbox token) in the environment or clients/apps/demo-app/.env.local (required by polar.ts).
        envFiles:
          - path: .env.local
            required: false
            secret: true
        envPassthrough: [POLAR_ACCESS_TOKEN]
        secrets: [POLAR_ACCESS_TOKEN]
        command: pnpm exec next dev --hostname 127.0.0.1 --port {{ port }}
        ready:
          timeout: 120s
          interval: 1s
          http: "{{ origin }}/"
          status: 200

verify:
  api-cors-web:
    http: "{{ services.api.origin }}/healthz"
    headers:
      Origin: "{{ services.web.origin }}"
    status: 200
    responseHeaders:
      access-control-allow-origin: "{{ services.web.origin }}"
      access-control-allow-credentials: "true"
  api-web-oidc:
    http: "{{ services.api.origin }}/.well-known/openid-configuration"
    status: 200
    json:
      authorization_endpoint: "{{ services.web.origin }}/oauth2/authorize"
  web-api-rewrite:
    http: "{{ services.web.origin }}/.well-known/security.txt"
    status: 200
    bodyContains: "mailto:security@polar.sh"
```
