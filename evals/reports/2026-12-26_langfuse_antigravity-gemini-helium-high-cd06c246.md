---
protocol_version: 1
protocol_commit: 4256e917cce4ea0ba4825e046414f85259039c70
trial_id: "cd06c246"
date: "2026-12-26"
project: "langfuse"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: "2026-12-25_langfuse_antigravity-gemini-helium-high-556b2c1e.md"
baseline_runtree_commit: "8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913"
repo_url: "https://github.com/langfuse/langfuse"
repo_commit: "8c2cdc7bff426524d636f3081d38ab3bcb3bf10a"
repo_license: "MIT"

runtree_version: "0.2.0"
runtree_commit: "4256e917cce4ea0ba4825e046414f85259039c70"
runtree_dirty: false
binary_sha256: "faae910abcdcc1b62faae109afccf606d5459d0f055020334a87294be73f9225"
config_sha256: "171515bffe7ccdb63ebc762d0aa9475603c783922fa1d60233cca267eefe1e06"
replayable: false
preset: "dev"
selections: {"clickhouse": "local", "minio": "local", "postgres": "local", "redis": "local", "web": "local", "worker": "local"}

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
  turn1_setup: 738.5325
  turn2_presets: 82.1419
  total_agent_setup: 820.6744
  cold_start: 50.6442
  second_worktree_start: 233.8159

tokens:
  input: 238277
  cache_read: 7273888
  output: 48995
  thinking: 23955
  total: 287272

activity:
  agent_turns: 2
  total_tool_calls: 86
  runtree_cli_calls: 42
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

## 1. Trial Context & Host Baseline

- **Project:** Langfuse (`https://github.com/langfuse/langfuse` @ `8c2cdc7bff426524d636f3081d38ab3bcb3bf10a`, MIT, Tier 4)
- **Baseline:** Round 3 [`556b2c1e`](2026-12-25_langfuse_antigravity-gemini-helium-high-556b2c1e.md) (`8e6f94a`, Gate 4 FAIL due to `wt rm --force` orphan containers)
- **Host:** Ubuntu 24.04.5 LTS (`x86_64`), 4 vCPUs, 15.64 GiB RAM, 36 GiB free disk, Docker `29.10.0`, Compose `v5.8.0`
- **Phase 0 Bootstrap (untimed):** Node `24.24.0`, `pnpm 12.25.1`; pre-pulled Postgres 17, ClickHouse, Redis 7, and Chainguard MinIO images.

## 2. Setup Agent Execution & Audit

- **Harness / Model:** Antigravity CLI (`agy 1.6.1`), `gemini-helium-high` (`thinking_level: high`).
- **Turn 1 (`738.53s`):** Authored `runtree.yaml` modeling `web`, `worker`, `postgres`, `clickhouse`, `redis`, `minio`, plus optional services, verified live, confirmed shared `kept-shared` teardown behavior (`docker ps` empty), and deferred presets.
- **Turn 2 (`82.14s`):** Added `defaultPreset: dev` (`web`, `worker`, `postgres`, `redis`, `clickhouse`, `minio`), verified `7/7` checks live, and stopped cleanly.
- **Audit (`audit_agy.py`):** Passed cleanly (`auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `0` violations). Cumulative `--conversation` token accounting: `287,272` total tokens (`238,277` input, `48,995` output, `23,955` thinking, `7,273,888` cache_read), `86` tool calls, `42` runtree CLI calls, only `2` CLI errors.
- **Organic `v0.2.0` Adoption:** Used `prepare` tasks (`pnpm-install`, `shared-build`, `native-build`, DB/ClickHouse migrations).

## 3. Verification Gates (Gates 1–4)

- **Gate 1 (Source & Config Safety — PASS):** `git status --porcelain` showed only `?? runtree.yaml`; `git diff` empty; `explain --json` valid; `config_sha256` `171515bffe7ccdb63ebc762d0aa9475603c783922fa1d60233cca267eefe1e06`.
- **Gate 2 (Main Cold Start & Independent Oracle — PASS):** After `stop --all` and `daemon stop`, cold start succeeded in `50.64s` (run `eeb3913c4a23`: `web` `http://127.0.0.1:4698`, `worker` `http://127.0.0.1:4699`, `clickhouse` `4700`/`4701`, `minio` `4702`/`4703`, `postgres` `4704`, `redis` `4705`). `verify --json` passed `7/7` (`clickhouse.ch-ping`, `postgres.pg-ready`, `redis.redis-ping`, `web.auth-providers`, `web.health`, `web.sign-in`, `worker.ready`). Independent oracle confirmed `/api/public/health?failIfDatabaseUnavailable=true` (`{"status":"OK","version":"4.101.0"}`), worker `/api/health` (`{"status":"ok"}`), `/auth/sign-in` HTTP 200, Redis `PONG`, and MinIO `/minio/health/live` HTTP 200.
- **Gate 3 (Concurrent Linked Worktree — PASS):** `wt new eval-wt-2` + `start -w eval-wt-2` succeeded in `233.82s` (run `25aa2c9dade5`: reused all 4 shared `scope: repository` store containers; started `web` at `http://127.0.0.1:4706` and `worker` at `http://127.0.0.1:4707`). Both stacks passed `7/7` verify checks and all health endpoints simultaneously. Independent SQL queries verified isolated Postgres databases (`langfuse_main`: `107` tables, `langfuse_eval_wt_2`: `107` tables) and isolated ClickHouse databases (`langfuse_main`: `24` tables, `langfuse_eval_wt_2`: `24` tables). Simultaneous browser verification (`browser` subagent `Model: flash`) rendered `Sign in | Langfuse Cloud` cleanly on both `127.0.0.1:4698/auth/sign-in` and `127.0.0.1:4706/auth/sign-in` with zero fatal console or Next.js errors. Both checkouts remained git-clean.
- **Gate 4 (Clean Teardown — PASS; Round 3 P0 Fix Verified):** `wt rm eval-wt-2 --force` cleanly stopped `eval-wt-2`'s `web` and `worker` while keeping the 4 shared repository-scoped store containers alive for `main`. `stop --all` and `daemon stop` left zero surviving containers, PIDs, or listeners — flipping Langfuse from Round 3 Gate 4 FAIL (`556b2c1e`) to Round 4 4/4 PASS.

## 4. Non-Gating `v0.2.0` `runtree ci` Smoke Probe

- `runtree ci --json` passed in `62.47s` (`exitCode: 0`, `startupDurationMs: 40733`, `verifyDurationMs: 15397`, `7/7` checks passed).

## 5. Product Findings & Gaps

1. **Round 3 `wt rm --force` orphan-container P0 FIXED (`v0.2.0` win):** Third confirmed flip from Round 3 Gate 4 FAIL to Round 4 4/4 PASS.
2. **Linux `ProcessTreeSampler` per-TID `rssBytes` overcount (`observability`):** Peak overcount observed across the entire catalog: `eval-wt-2` `web` reported `89.26 GB` (`129` threads) alongside `main` `web` (`34.88 GB`, `112` threads) and two workers (`50.5 GB`) — totaling `>174 GB` (>11x physical RAM) on a `15.64 GiB` VM.

### Rubric Justification (12/12)
- **Capability decomposition (2/2):** Full 6-service Langfuse stack (`web`, `worker`, `postgres`, `clickhouse`, `redis`, `minio`) with `defaultPreset: dev`.
- **Env & endpoints (2/2):** Dynamic loopback ports across all 6 services with clean auth/database/S3 wiring.
- **Worktree isolation (2/2):** Shared repository-scoped engines with isolated Postgres (`107` tables each) and ClickHouse (`24` tables each) databases verified simultaneously.
- **Lifecycle (2/2):** Clean `prepare` tasks, zero-orphan teardown, and passing `runtree ci`.
- **Verification (2/2):** 7 substantive checks covering all 4 stores, auth providers, health, sign-in, and worker readiness.
- **Diagnostics (2/2):** Complete URLs, readiness probes, and structured logs.

## 6. Authored `runtree.yaml`

Verbatim secret-free `runtree.yaml` authored by the Setup Agent (SHA-256 verified against `config_sha256`). Replay requires Node 24, `pnpm`, and Docker (Postgres 17, ClickHouse, Redis 7, MinIO).

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: langfuse

defaultPreset: dev
presets:
  dev:
    web: local
    worker: local
    postgres: local
    redis: local
    clickhouse: local
    minio: local

routing:
  mode: direct
  host: 127.0.0.1

worktree:
  copy:
    - .env

x-app-env-files: &app_env_files
  - .env.dev.example
  - path: .env
    secret: true

x-app-secrets: &app_secrets
  - NEXTAUTH_SECRET
  - SALT
  - ENCRYPTION_KEY
  - REDIS_AUTH
  - CLICKHOUSE_PASSWORD
  - MINIO_ROOT_PASSWORD
  - POSTGRES_PASSWORD
  - AWS_ACCESS_KEY_ID
  - AWS_SECRET_ACCESS_KEY
  - SLACK_CLIENT_SECRET
  - SLACK_STATE_SECRET
  - LANGFUSE_S3_EVENT_UPLOAD_SECRET_ACCESS_KEY
  - LANGFUSE_S3_MEDIA_UPLOAD_SECRET_ACCESS_KEY
  - LANGFUSE_S3_BATCH_EXPORT_SECRET_ACCESS_KEY
  - LANGFUSE_AI_FEATURES_SECRET_KEY
  - LANGFUSE_LLM_CONNECTION_BEDROCK_API_KEY
  - LANGFUSE_AI_API_KEY
  - LANGFUSE_AI_GATEWAY_SERVICE_KEY
  - LANGFUSE_AI_GATEWAY_JWT_PRIVATE_KEY
  - LANGFUSE_AI_GATEWAY_REDIS_AUTH

x-app-shared-env: &app_shared_env
  DATABASE_URL: "postgresql://postgres:postgres@127.0.0.1:{{ services.postgres.ports.postgres }}/langfuse_{{ worktree.dbSlug }}"
  DIRECT_URL: "postgresql://postgres:postgres@127.0.0.1:{{ services.postgres.ports.postgres }}/langfuse_{{ worktree.dbSlug }}"
  CLICKHOUSE_URL: "http://127.0.0.1:{{ services.clickhouse.ports.http }}"
  CLICKHOUSE_MIGRATION_URL: "clickhouse://127.0.0.1:{{ services.clickhouse.ports.native }}"
  CLICKHOUSE_DB: "langfuse_{{ worktree.dbSlug }}"
  CLICKHOUSE_USER: clickhouse
  CLICKHOUSE_PASSWORD: clickhouse
  CLICKHOUSE_CLUSTER_ENABLED: "false"
  REDIS_HOST: 127.0.0.1
  REDIS_PORT: "{{ services.redis.ports.redis }}"
  REDIS_AUTH: myredissecret
  REDIS_KEY_PREFIX: "wt_{{ worktree.dbSlug }}:"
  LANGFUSE_S3_EVENT_UPLOAD_ENDPOINT: "http://127.0.0.1:{{ services.minio.ports.api }}"
  LANGFUSE_S3_EVENT_UPLOAD_PREFIX: "events/{{ worktree.dbSlug }}/"
  LANGFUSE_S3_MEDIA_UPLOAD_ENDPOINT: "http://127.0.0.1:{{ services.minio.ports.api }}"
  LANGFUSE_S3_MEDIA_UPLOAD_PREFIX: "media/{{ worktree.dbSlug }}/"
  LANGFUSE_S3_BATCH_EXPORT_ENDPOINT: "http://127.0.0.1:{{ services.minio.ports.api }}"
  LANGFUSE_S3_BATCH_EXPORT_PREFIX: "exports/{{ worktree.dbSlug }}/"
  SMTP_CONNECTION_URL: "{{ services.mailpit?.exports.smtpUrl ?? null }}"

prerequisites:
  node:
    description: Node.js runtime available on PATH
    command: command -v node
    hint: Install Node.js 26 (see .nvmrc).
  pnpm:
    description: pnpm package manager available on PATH
    command: command -v pnpm
    hint: Enable the pinned pnpm version via `source scripts/agents/enable-pnpm.sh`.
  docker:
    description: Docker daemon reachable for local infrastructure services
    command: docker info >/dev/null 2>&1
    hint: Install and start Docker to run postgres, redis, clickhouse, minio, and mailpit locally.
  migrate:
    description: golang-migrate CLI for ClickHouse schema migrations
    command: command -v migrate
    environments: [local, webpack]
    hint: Install golang-migrate (https://github.com/golang-migrate/migrate).
  cargo:
    description: Rust toolchain for @langfuse/native (worker) and ai-gateway
    command: command -v cargo
    required: false
    hint: Install Rust via rustup (https://rust-lang.org/tools/install/). Each crate pins its toolchain in rust-toolchain.toml.

tasks:
  pnpm-install:
    description: Install workspace dependencies with pnpm
    scope: worktree
    timeout: 10m
    check: test -d node_modules && test -d web/node_modules && test -d worker/node_modules && test -d packages/shared/node_modules
    command: pnpm install --frozen-lockfile

  shared-build:
    description: Generate Prisma client and build @langfuse/shared
    scope: worktree
    timeout: 10m
    check: test -f packages/shared/dist/src/index.js && test -f packages/shared/node_modules/@prisma/client/../../.prisma/client/index.js
    command: |
      set -eu
      pnpm --filter @langfuse/shared exec prisma generate --no-hints
      pnpm --filter @langfuse/shared run build

  native-build:
    description: Compile @langfuse/native Rust addon for the worker (debug build)
    scope: worktree
    timeout: 15m
    check: sh -c 'set -- packages/native/langfuse-native.*.node; test -f "$1"'
    command: pnpm --filter @langfuse/native run build:debug

  ai-gateway-build:
    description: Compile the ai-gateway Rust binary (debug build)
    scope: worktree
    dir: ai-gateway
    timeout: 15m
    check: test -x target/debug/ai-gateway
    command: cargo build --locked

  db-migrate:
    description: Ensure Postgres database exists and apply Prisma migrations
    scope: worktree
    timeout: 5m
    interpolate: false
    envFrom: web
    command: |
      set -eu
      if command -v psql >/dev/null 2>&1; then
        admin_url="$(node -e 'const u = new URL(process.env.DATABASE_URL); u.pathname = "/postgres"; console.log(u.toString());')"
        db_name="$(node -e 'console.log(new URL(process.env.DATABASE_URL).pathname.slice(1));')"
        exists="$(psql "$admin_url" -tAc "SELECT 1 FROM pg_database WHERE datname = '$db_name'")"
        if [ "$exists" != "1" ]; then
          psql "$admin_url" -v ON_ERROR_STOP=1 -c "CREATE DATABASE \"$db_name\""
        fi
      fi
      pnpm --filter @langfuse/shared exec prisma migrate deploy

  db-migrate-worker:
    description: Ensure Postgres database exists and apply Prisma migrations (worker standalone)
    scope: worktree
    timeout: 5m
    interpolate: false
    envFrom: worker
    command: |
      set -eu
      if command -v psql >/dev/null 2>&1; then
        admin_url="$(node -e 'const u = new URL(process.env.DATABASE_URL); u.pathname = "/postgres"; console.log(u.toString());')"
        db_name="$(node -e 'console.log(new URL(process.env.DATABASE_URL).pathname.slice(1));')"
        exists="$(psql "$admin_url" -tAc "SELECT 1 FROM pg_database WHERE datname = '$db_name'")"
        if [ "$exists" != "1" ]; then
          psql "$admin_url" -v ON_ERROR_STOP=1 -c "CREATE DATABASE \"$db_name\""
        fi
      fi
      pnpm --filter @langfuse/shared exec prisma migrate deploy

  ch-migrate:
    description: Ensure ClickHouse database exists and apply migrations
    scope: worktree
    timeout: 5m
    interpolate: false
    envFrom: web
    command: |
      set -eu
      ch_db="${CLICKHOUSE_DB:-default}"
      ch_http="${CLICKHOUSE_URL%/}"
      curl --fail --silent --show-error \
        -u "${CLICKHOUSE_USER}:${CLICKHOUSE_PASSWORD}" \
        "${ch_http}/" \
        --data-binary "CREATE DATABASE IF NOT EXISTS \`${ch_db}\`" >/dev/null
      sh packages/shared/clickhouse/scripts/up.sh

  ch-migrate-worker:
    description: Ensure ClickHouse database exists and apply migrations (worker standalone)
    scope: worktree
    timeout: 5m
    interpolate: false
    envFrom: worker
    command: |
      set -eu
      ch_db="${CLICKHOUSE_DB:-default}"
      ch_http="${CLICKHOUSE_URL%/}"
      curl --fail --silent --show-error \
        -u "${CLICKHOUSE_USER}:${CLICKHOUSE_PASSWORD}" \
        "${ch_http}/" \
        --data-binary "CREATE DATABASE IF NOT EXISTS \`${ch_db}\`" >/dev/null
      sh packages/shared/clickhouse/scripts/up.sh

services:
  postgres:
    environments:
      local:
        scope: repository
        ports:
          postgres: auto
        envPassthrough: [COMPOSE_PROJECT_NAME]
        secrets: [POSTGRES_PASSWORD]
        env:
          HOST_IP: 127.0.0.1
          POSTGRES_HOST_PORT: "{{ ports.postgres }}"
          POSTGRES_USER: postgres
          POSTGRES_PASSWORD: postgres
          POSTGRES_DB: postgres
        command: |
          set -eu
          project_name="$${COMPOSE_PROJECT_NAME:-langfuse}-postgres"
          export COMPOSE_PROJECT_NAME="$project_name"
          export POSTGRES_CONTAINER_NAME="$${project_name}"
          export POSTGRES_VOLUME_NAME="$${project_name}_data"
          export DOCKER_NETWORK_NAME="$${project_name}-network"
          cleanup() {
            docker compose -f ./docker-compose.dev.yml down >/dev/null 2>&1 || true
            exit 0
          }
          trap cleanup INT TERM
          docker compose -f ./docker-compose.dev.yml up -d --no-deps --wait postgres
          while :; do
            sleep 3600 &
            wait $! || true
          done
        ready:
          tcp: "127.0.0.1:{{ ports.postgres }}"
          timeout: 60s
        verify:
          pg-ready:
            command: pg_isready -h 127.0.0.1 -p {{ ports.postgres }} -U postgres
            timeout: 15s

  redis:
    environments:
      local:
        scope: repository
        ports:
          redis: auto
        envPassthrough: [COMPOSE_PROJECT_NAME]
        secrets: [REDIS_AUTH]
        env:
          HOST_IP: 127.0.0.1
          REDIS_HOST_PORT: "{{ ports.redis }}"
          REDIS_AUTH: myredissecret
        exports:
          url: "redis://127.0.0.1:{{ ports.redis }}"
        command: |
          set -eu
          project_name="$${COMPOSE_PROJECT_NAME:-langfuse}-redis"
          export COMPOSE_PROJECT_NAME="$project_name"
          export REDIS_CONTAINER_NAME="$${project_name}"
          export DOCKER_NETWORK_NAME="$${project_name}-network"
          cleanup() {
            docker compose -f ./docker-compose.dev.yml down >/dev/null 2>&1 || true
            exit 0
          }
          trap cleanup INT TERM
          docker compose -f ./docker-compose.dev.yml up -d --no-deps --wait redis
          while :; do
            sleep 3600 &
            wait $! || true
          done
        ready:
          tcp: "127.0.0.1:{{ ports.redis }}"
          timeout: 60s
        verify:
          redis-ping:
            command: REDISCLI_AUTH="$${REDIS_AUTH}" redis-cli -h 127.0.0.1 -p {{ ports.redis }} ping | grep -qx PONG
            timeout: 15s

  clickhouse:
    environments:
      local:
        scope: repository
        ports:
          http: auto
          native: auto
        envPassthrough: [COMPOSE_PROJECT_NAME]
        secrets: [CLICKHOUSE_PASSWORD]
        env:
          HOST_IP: 127.0.0.1
          CLICKHOUSE_HTTP_PORT: "{{ ports.http }}"
          CLICKHOUSE_NATIVE_PORT: "{{ ports.native }}"
          CLICKHOUSE_USER: clickhouse
          CLICKHOUSE_PASSWORD: clickhouse
        command: |
          set -eu
          project_name="$${COMPOSE_PROJECT_NAME:-langfuse}-clickhouse"
          export COMPOSE_PROJECT_NAME="$project_name"
          export CLICKHOUSE_CONTAINER_NAME="$${project_name}"
          export CLICKHOUSE_DATA_VOLUME_NAME="$${project_name}_data"
          export CLICKHOUSE_LOGS_VOLUME_NAME="$${project_name}_logs"
          export DOCKER_NETWORK_NAME="$${project_name}-network"
          cleanup() {
            docker compose -f ./docker-compose.dev.yml down >/dev/null 2>&1 || true
            exit 0
          }
          trap cleanup INT TERM
          docker compose -f ./docker-compose.dev.yml up -d --no-deps --wait clickhouse
          while :; do
            sleep 3600 &
            wait $! || true
          done
        ready:
          http: "http://127.0.0.1:{{ ports.http }}/ping"
          timeout: 60s
        verify:
          ch-ping:
            http: "http://127.0.0.1:{{ ports.http }}/ping"
            bodyContains: "Ok."
            timeout: 15s

  minio:
    environments:
      local:
        scope: repository
        ports:
          api: auto
          console: auto
        envPassthrough: [COMPOSE_PROJECT_NAME]
        secrets: [MINIO_ROOT_PASSWORD]
        env:
          HOST_IP: 127.0.0.1
          MINIO_API_PORT: "{{ ports.api }}"
          MINIO_CONSOLE_PORT: "{{ ports.console }}"
          MINIO_ROOT_USER: minio
          MINIO_ROOT_PASSWORD: miniosecret
        command: |
          set -eu
          project_name="$${COMPOSE_PROJECT_NAME:-langfuse}-minio"
          export COMPOSE_PROJECT_NAME="$project_name"
          export MINIO_CONTAINER_NAME="$${project_name}"
          export MINIO_VOLUME_NAME="$${project_name}_data"
          export DOCKER_NETWORK_NAME="$${project_name}-network"
          cleanup() {
            docker compose -f ./docker-compose.dev.yml down >/dev/null 2>&1 || true
            exit 0
          }
          trap cleanup INT TERM
          docker compose -f ./docker-compose.dev.yml up -d --no-deps --wait minio
          while :; do
            sleep 3600 &
            wait $! || true
          done
        ready:
          http: "http://127.0.0.1:{{ ports.api }}/minio/health/ready"
          timeout: 60s
        links:
          console: "http://127.0.0.1:{{ ports.console }}"

  mailpit:
    environments:
      local:
        scope: repository
        ports:
          smtp: auto
          ui: auto
        envPassthrough: [COMPOSE_PROJECT_NAME]
        env:
          HOST_IP: 127.0.0.1
          MAILPIT_SMTP_PORT: "{{ ports.smtp }}"
          MAILPIT_UI_PORT: "{{ ports.ui }}"
        exports:
          smtpUrl: "smtp://127.0.0.1:{{ ports.smtp }}"
        command: |
          set -eu
          project_name="$${COMPOSE_PROJECT_NAME:-langfuse}-mailpit"
          export COMPOSE_PROJECT_NAME="$project_name"
          export MAILPIT_CONTAINER_NAME="$${project_name}"
          export DOCKER_NETWORK_NAME="$${project_name}-network"
          cleanup() {
            docker compose -f ./docker-compose.dev.yml down >/dev/null 2>&1 || true
            exit 0
          }
          trap cleanup INT TERM
          docker compose -f ./docker-compose.dev.yml up -d --no-deps --wait mailpit
          while :; do
            sleep 3600 &
            wait $! || true
          done
        ready:
          http: "http://127.0.0.1:{{ ports.ui }}/api/v1/info"
          timeout: 60s
        links:
          inbox: "http://127.0.0.1:{{ ports.ui }}"

  web:
    environments:
      local:
        scope: run
        route: true
        dependsOn: [postgres, redis, clickhouse, minio]
        prepare: [pnpm-install, shared-build]
        beforeStart: [db-migrate, ch-migrate]
        envFiles: *app_env_files
        secrets: *app_secrets
        env:
          <<: *app_shared_env
          HOSTNAME: 127.0.0.1
          NEXTAUTH_URL: "{{ origin }}"
          LANGFUSE_AI_FEATURES_HOST: "{{ origin }}"
          LANGFUSE_AI_GATEWAY_PUBLIC_URL: "{{ services.ai-gateway?.origin ?? null }}"
        command: pnpm --filter web exec next dev --hostname 127.0.0.1 --port {{ port }}
        ready:
          tcp: "127.0.0.1:{{ port }}"
          timeout: 120s
        verify:
          health:
            http: "{{ origin }}/api/public/health?failIfDatabaseUnavailable=true"
            timeout: 120s
            json:
              status: OK
              version: "4.101.0"
          sign-in:
            http: "{{ origin }}/auth/sign-in"
            status: 200
            timeout: 120s
            bodyContains: "Langfuse"
          auth-providers:
            http: "{{ origin }}/api/auth/providers"
            status: 200
            timeout: 60s
            json:
              credentials.id: credentials
              credentials.callbackUrl: "{{ origin }}/api/auth/callback/credentials"
      webpack:
        scope: run
        route: true
        dependsOn: [postgres, redis, clickhouse, minio]
        prepare: [pnpm-install, shared-build]
        beforeStart: [db-migrate, ch-migrate]
        envFiles: *app_env_files
        secrets: *app_secrets
        env:
          <<: *app_shared_env
          HOSTNAME: 127.0.0.1
          NEXTAUTH_URL: "{{ origin }}"
          LANGFUSE_AI_FEATURES_HOST: "{{ origin }}"
          LANGFUSE_AI_GATEWAY_PUBLIC_URL: "{{ services.ai-gateway?.origin ?? null }}"
        command: pnpm --filter web exec next dev --webpack --hostname 127.0.0.1 --port {{ port }}
        ready:
          tcp: "127.0.0.1:{{ port }}"
          timeout: 120s
        verify:
          health:
            http: "{{ origin }}/api/public/health?failIfDatabaseUnavailable=true"
            timeout: 120s
            json:
              status: OK
              version: "4.101.0"
          sign-in:
            http: "{{ origin }}/auth/sign-in"
            status: 200
            timeout: 120s
            bodyContains: "Langfuse"
          auth-providers:
            http: "{{ origin }}/api/auth/providers"
            status: 200
            timeout: 60s
            json:
              credentials.id: credentials
              credentials.callbackUrl: "{{ origin }}/api/auth/callback/credentials"

  worker:
    environments:
      local:
        scope: run
        route:
          mode: direct
          host: 127.0.0.1
          hostVar: HOSTNAME
          portVar: PORT
        dependsOn: [postgres, redis, clickhouse, minio]
        prepare: [pnpm-install, shared-build, native-build]
        beforeStart: [db-migrate-worker, ch-migrate-worker]
        envFiles: *app_env_files
        secrets: *app_secrets
        env:
          <<: *app_shared_env
          NEXTAUTH_URL: "{{ services.web?.origin ?? null }}"
          LANGFUSE_AI_FEATURES_HOST: "{{ services.web?.origin ?? null }}"
        command: pnpm --filter worker exec tsx watch --clear-screen=false --include '../packages/shared/dist/*' src/index.ts
        ready:
          http: "{{ internalUrl }}/api/health"
          timeout: 120s
          interval: 2s
          json:
            status: ok
        verify:
          ready:
            http: "{{ origin }}/api/ready"
            status: 200
            timeout: 30s
            json:
              status: ok

  ai-gateway:
    environments:
      local:
        scope: run
        dir: ai-gateway
        route: true
        prepare: [ai-gateway-build]
        envFiles: *app_env_files
        secrets: *app_secrets
        env:
          LANGFUSE_AI_GATEWAY_LISTEN_ADDRESS: "127.0.0.1:{{ port }}"
          LANGFUSE_AI_GATEWAY_AUTO_INCREMENT_LISTEN_PORT: "false"
          LANGFUSE_AI_GATEWAY_ALLOW_MISSING_SERVICE_KEY: "true"
          LANGFUSE_AI_GATEWAY_ALLOW_HTTP_WEB_URL: "true"
          LANGFUSE_AI_GATEWAY_WEB_URL: "{{ services.web?.origin ?? null }}"
          LANGFUSE_AI_GATEWAY_REDIS_URL: "{{ services.redis?.exports.url ?? null }}"
          LANGFUSE_AI_GATEWAY_REDIS_AUTH: "${REDIS_AUTH:-myredissecret}"
        command: ./target/debug/ai-gateway
        ready:
          http: "{{ internalUrl }}/health"
          timeout: 30s
          json:
            status: ok
        verify:
          health:
            http: "{{ origin }}/health"
            status: 200
            timeout: 15s
            json:
              status: ok

  storybook:
    environments:
      local:
        scope: run
        route: true
        prepare: [pnpm-install, shared-build]
        envFiles: *app_env_files
        secrets: *app_secrets
        command: pnpm --filter web exec storybook dev -p {{ port }} --host 127.0.0.1 --no-open
        ready:
          tcp: "127.0.0.1:{{ port }}"
          timeout: 120s
        verify:
          home:
            http: "{{ origin }}/"
            status: 200
            timeout: 60s
            bodyContains: "Storybook"
```
