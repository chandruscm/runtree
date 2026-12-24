---
protocol_version: 1
protocol_commit: 4aad9050bcf03f08eb245d1edf741e80dc99aee9
trial_id: "274263aa"
date: "2026-12-24"
project: "polar"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: "2026-12-22_polar_antigravity-gemini-helium-high-7921f5c5.md"
baseline_runtree_commit: "0f5206c6ad800cb31118b6bbcbc3ece7b007e00d"
repo_url: "https://github.com/polarsource/polar"
repo_commit: "ed009e8e55a9773e278a2a80f506f8c39dbdc8b3"
repo_license: "Apache-2.0"

runtree_version: "0.1.0-alpha.3"
runtree_commit: "4aad9050bcf03f08eb245d1edf741e80dc99aee9"
runtree_dirty: false
binary_sha256: "b675c530b936d4ebd6e01128e507ca3e35c7b6ceaf54b427b2cde6b0659fd208"
config_sha256: "bc15366f11ca59a65e94f57bca0e332ed0dd60516a8639f1fcc4659de51f569c"
replayable: false
preset: "dev"
selections: {"api": "local", "minio": "local", "mover": "local", "postgres": "local", "redis": "local", "tinybird": "local", "web": "local", "worker": "local"}

agent_harness: antigravity
model: gemini-helium-high
thinking_level: high
os_arch: "Ubuntu 24.04.5 LTS, Linux 6.18.65 x86_64"
execution:
  location: cloud
  provider: antigravity-remote-agents
  cpu_count: 4
  memory_gb: 15.64
  disk_free_gb: 52.0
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
gap_categories: ["schema-ergonomics", "runtime-lifecycle"]
rubric_score: 12
rubric_scores:
  capability_decomposition: 2
  env_and_endpoints: 2
  worktree_isolation: 2
  lifecycle: 2
  verification: 2
  diagnostics: 2

timings_sec:
  turn1_setup: 885.7104
  turn2_presets: 187.4754
  total_agent_setup: 1073.1858
  cold_start: 112.2721
  second_worktree_start: 206.3147

tokens:
  input: 282678
  cache_read: 10377003
  output: 59834
  thinking: 30588
  total: 342512

activity:
  agent_turns: 2
  total_tool_calls: 109
  runtree_cli_calls: 82
  runtree_cli_errors: 8

verification:
  main_configured: 9
  main_passed: 9
  linked_configured: 9
  linked_passed: 9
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

# Eval Report: `polar` — `fresh` · `274263aa`

## 1. Executive Summary & Gate Funnel

- **Overall outcome and first failed assertion:** **Pass, 4/4 gates (`12/12` rubric).** First failed gate: **None.** Dramatic improvement over baseline `7921f5c5` (`0f5206c`, failed Gate 1 & Gate 3): all 8 `dev` services (`postgres`, `redis`, `minio`, `tinybird`, `api`, `worker`, `mover`, `web`) bound strictly to `127.0.0.1` with `COMPOSE_PROJECT_NAME`-namespaced containers/volumes (while optional `localstack`, which requires `/var/run/docker.sock`, was excluded from all presets and gated behind `confirm: true`). Gate 2 cold-started cleanly (`112.2721s`, `9/9` `verify`), Gate 3 ran `main` and `eval-wt-2` simultaneously (`206.3147s`, `9/9` `verify` on both) with verified logical isolation across Postgres (`polar_main` vs `polar_eval_wt_2`), Redis (`db=0` vs `db=1`), MinIO (`polar-s3-0`/`polar-s3-public-0` vs `polar-s3-1`/`polar-s3-public-1`), CORS allowlists, Next.js client API bundles, and simultaneous Chromium rendering. Secondary preset `api` passed live (`3/3`). Gate 4 tore down cleanly with zero leftovers.
- **Inputs:** Fresh pinned `polar` (`ed009e8e55a9773e278a2a80f506f8c39dbdc8b3`, `Apache-2.0`), standard scenario, clean release `runtree 0.1.0-alpha.3` (`4aad9050bcf03f08eb245d1edf741e80dc99aee9`, `runtree_dirty: false`). Host bootstrapped via `scripts/eval-env-setup.sh --all`: Python `3.14.10` via `uv 0.13.9`, Node `v24.24.0`, Corepack `pnpm@12.25.1`, Docker `29.10.0` (pre-pulled `postgres:18.6-bookworm`, `redis:alpine@sha256:7c001f90...`, `bitnamilegacy/minio:2024.5.28`, `bitnamilegacy/minio-client:2024.5.24`, `tinybirdco/tinybird-local:latest`, `prom/prometheus:v3.7.3`, `grafana/grafana:12.3.0`, `localstack/localstack:4.4.0`). 30m Turn 1 / 20m Turn 2 budgets.
- **Replay fixture:** None (`fresh` mode).
- **Comparison baseline:** `2026-12-22_polar_antigravity-gemini-helium-high-7921f5c5.md` on `0f5206c6ad800cb31118b6bbcbc3ece7b007e00d`. Versus `7921f5c5`: progressed from Gate 1/3 fail (`2/4` gates, `8/12` rubric) to **full 4/4 pass (`12/12` rubric)**; cold start improved `-64.0%` (`311.572s` → `112.2721s`) and total tokens dropped `-15.8%` (`407,022` → `342,512`), while setup time rose from `377.6067s` to `1073.1858s` because the agent live-verified every backend, worker, mover, Tinybird, web, orbit, and docs workflow instead of shipping untested YAML.
- **What Worked Smoothly:** Full multi-store logical isolation on shared repository-scoped containers (`polar_{ worktree.dbSlug }` in Postgres, `POLAR_REDIS_DB: "{ worktree.slot }"` with `redis-server --databases 101`, `polar-s3-{ worktree.slot }` / `polar-s3-public-{ worktree.slot }` in MinIO), mutual origin wiring (`POLAR_CORS_ORIGINS` / `POLAR_ALLOWED_HOSTS` ↔ `NEXT_PUBLIC_API_URL` / `NEXT_PUBLIC_FRONTEND_BASE_URL`), dynamic Tinybird admin token lookup, and `confirm: true` gating on `localstack`.
- **Primary Friction / Blockers:** Minor setup friction only: `TaskConfig` does not support `envPassthrough`, `/bin/sh` rejected `set -o pipefail` in multiline shell commands, `envFiles` rejected `../.env.template`, and top-level YAML anchor extension keys were rejected by `RuntreeConfig`.

## 2. Timings, Token Usage & runtree CLI Trajectory

- **Evidence:** Harness `Antigravity CLI (agy 1.6.1)` pinned explicitly to `--model gemini-helium-high` (`thinking_level: high`). Audited Turn 1 and Turn 2 `stream-json` NDJSON logs via `audit_agy.py`: `auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `models: ["gemini-helium-high", "gemini-helium-high"]`, `init.cwd` matched the trial clone, and `<home>/.gemini` had no `runtree` rules or skills. Token counters come from Turn 2's cumulative `result.usage` on `--conversation` resume, verified against disjoint `DONE` `step_update` sums (Turn 1: `input=260,159`, `output=56,634`, `thinking=28,813`, `cache_read=8,813,734`, `total=316,793`; Turn 2: `input=22,519`, `output=3,200`, `thinking=1,775`, `cache_read=1,563,269`, `total=25,719`; cumulative `total=342,512`). Wall-clock timings: Turn 1 `885.7104s`, Turn 2 `187.4754s`, total `1073.1858s`.
- **Docs & Schema Queries Run by Agent:** Consulted `docs --section authoring`, `composition`, `env`, `routing`, `tasks`, `worktrees`, `verify`, `docs --schema TaskConfig --fields-only`, `docs --schema RuntreeConfig --fields-only`, `init --json`, `inspect`, `explain`, `wt setup --dry-run`, and `start --dry-run` across `82` estimated CLI invocations (`109` total tool calls).
- **runtree Error Codes Hit & Recovery:**
  - `CONFIG_UNKNOWN_FIELD` on `TaskConfig` (step 98, exit `2`, count: `1`) — Attempted `envPassthrough` on a task; removed cleanly after reading `TaskConfig` schema hint.
  - `PATH_ESCAPE` (step 106, exit `2`, count: `1`) — Used `../.env.template` inside `envFiles`; fixed to repo-relative `.env.template`.
  - `SERVICE_EXITED` (step 112, count: `1`) — `/bin/sh` rejected `set -o pipefail`; switched to POSIX `set -eu`.
  - `CONFIG_UNKNOWN_FIELD` on `RuntreeConfig` (step 138, exit `2`, count: `1`) — Top-level YAML extension key rejected; anchored directly inside `tasks.db-bootstrap` / `tasks.minio-bootstrap`.
  - Readiness/verify tuning on `tinybird` (steps 158, 161, count: `2`) and Mintlify `docs` IPv6 loopback (`[::1]`, steps 167, 172, count: `2`) — tightened `tinybird.ready` to check `/tokens` `admin_token` and probed `docs` on `[::1]`.
  - Turn 2 (`10` CLI calls): `0` CLI errors.

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- **Explicit Selection Tested:** Setup Agent live-verified `postgres`, `redis`, `minio`, `tinybird`, `api`, `worker`, `mover`, `web`, `orbit`, `docs`, `prometheus`, and `grafana` explicitly in Turn 1 before adding presets.
- **Preset Tested:** `dev` (`defaultPreset`: `postgres=local`, `redis=local`, `minio=local`, `tinybird=local`, `api=local`, `worker=local`, `mover=local`, `web=local`). Secondary preset `api` (`postgres=local`, `redis=local`, `minio=local`, `api=local`) also passed `explain -p api --json` and live `start -p api` + `verify --json` (`3/3`: `api.healthz`, `api.openapi`, `api.backoffice`).
- **Main and linked checks:** Stopped Setup Agent's active runs and daemon before Gate 2 (`daemon status --json` confirmed `running: false`, `docker ps -a` empty).
  - `main` (`id: d2e5c329435f`): cold-started in `112.2721s`, launching shared containers `rt_eval_274263aa-postgres` (`127.0.0.1:4183`), `rt_eval_274263aa-redis` (`127.0.0.1:4184`), `rt_eval_274263aa-minio` (`127.0.0.1:4181`/`4182`), `rt_eval_274263aa-tinybird` (`127.0.0.1:4187`/`4186`), and run-scoped processes `api` (`127.0.0.1:4179`, PID `638254`), `web` (`127.0.0.1:4180`, PID `639591`), `mover` (`127.0.0.1:4185`, PID `638280`), `worker` (`127.0.0.1:4188`, PID `641448`). Still running after `5s`; `verify --json` passed `9/9`.
  - `eval-wt-2` (`id: e858d7463603`): `wt new eval-wt-2` + `start -w eval-wt-2 --compact --json` succeeded in `206.3147s`, reusing all 4 repository-scoped Docker containers cleanly and allocating distinct ports and PIDs: `api` (`127.0.0.1:4189`, PID `644760`), `web` (`127.0.0.1:4190`, PID `644967`), `mover` (`127.0.0.1:4191`, PID `644864`), `worker` (`127.0.0.1:4192`, PID `645293`). Both `verify --json` (`main`) and `verify -w eval-wt-2 --json` (`eval-wt-2`) passed `9/9` simultaneously.
  - Simultaneous independent oracle (`independent_oracle_main: true`, `concurrent_second_worktree: true`):
    - FastAPI `/healthz` returned `HTTP 200` `{"status":"ok"}` on both `main` (`:4179`) and `eval-wt-2` (`:4189`), confirming Postgres + Redis connectivity.
    - CORS agreement verified: `:4179/healthz` returned `access-control-allow-origin: http://127.0.0.1:4180` + `access-control-allow-credentials: true` for `main`'s web origin (and rejected credentialed cross-origin `:4190`), while `:4189/healthz` returned `access-control-allow-origin: http://127.0.0.1:4190` + `access-control-allow-credentials: true` for `eval-wt-2`'s web origin (and rejected credentialed cross-origin `:4180`).
    - Next.js `/` and `/auth` returned `HTTP 200` on both `:4180` and `:4190`, and client JS bundle inspection confirmed `main` (`:4180`, 39 chunks) referenced `127.0.0.1:4179` (`3` chunks) and `127.0.0.1:4189` (`0` chunks), while `eval-wt-2` (`:4190`, 39 chunks) referenced `127.0.0.1:4189` (`3` chunks) and `127.0.0.1:4179` (`0` chunks). Both `:4180/openapi.json` and `:4190/openapi.json` proxied `"Polar API"` cleanly.
    - Simultaneous Chromium oracle in separate open tabs verified both `http://127.0.0.1:4180/` + `/auth` and `http://127.0.0.1:4190/` + `/auth` returned `HTTP 200` with titles `Polar — A billing platform for the intelligence era | Polar` and `Sign in to Polar | Polar`, full Polar landing and sign-in UI, and zero console errors.
    - Multi-store logical isolation verified live: Postgres `pg_stat_activity` showed `polar_main` (`10` active connections) and `polar_eval_wt_2` (`9` active connections); Redis `INFO keyspace` and `CLIENT LIST` showed `db=0` (`14` clients, `1` key) and `db=1` (`12` clients, `1` key); MinIO listed distinct buckets `polar-s3-0/`, `polar-s3-public-0/`, `polar-s3-1/`, and `polar-s3-public-1/`.
  - Git audits confirmed `HEAD` remained `ed009e8e55a9773e278a2a80f506f8c39dbdc8b3` in both checkouts, `?? runtree.yaml` only in `main`, empty status in `eval-wt-2`, and empty `git diff`.
- **Other workflows:** `api` preset live-verified by Coordinator (`3/3`, `ba2701e9e27c`); `orbit`, `docs`, `prometheus`, and `grafana` live-verified by Setup Agent in Turn 1; `localstack` explicitly gated behind `confirm: true` and excluded from presets.
- **Optional scenario and teardown:** Standard scenario. `wt rm eval-wt-2 --force --json`, `stop --all --json`, and `daemon stop --json` exited cleanly (`running: false`); all 4 repository-scoped containers stopped automatically via `SIGTERM` + `--rm`. Coordinator removed the 4 `rt_eval_274263aa-*` named volumes and `rt_eval_274263aa-monitoring` bridge network. Post-teardown `ps`, `ss -tulpn`, `docker ps -a`, and `docker volume ls` verified zero surviving trial processes, listeners, containers, networks, or named volumes.
- **Isolation & Sharing Observations:** Textbook repository-shared infrastructure (`postgres`, `redis`, `minio`, `tinybird`) paired with strict per-worktree logical isolation across Postgres DB (`worktree.dbSlug`), Redis DB (`worktree.slot`), MinIO buckets (`worktree.slot`), CORS origins, and dynamic loopback ports across all 8 services.

## 4. Rubric Breakdown (`12/12`)

- **Capability Decomposition (`2/2`):** Cleanly separated `postgres`, `redis`, `minio`, `tinybird`, `prometheus`, `grafana`, `localstack` (`confirm: true`), `api`, `worker`, `mover`, `web`, `orbit`, and `docs`, with `dev` (`defaultPreset`) and `api` presets both live-verified.
- **Env & Endpoints (`2/2`):** Dynamic loopback ports across every service, mutual CORS/API/frontend origin wiring, dynamic Tinybird token injection, and clean `.env.template` layering without editing tracked files.
- **Worktree Isolation (`2/2`):** Verified distinct PIDs/ports plus logical isolation in Postgres (`polar_main` vs `polar_eval_wt_2`), Redis (`db=0` vs `db=1`), MinIO (`polar-s3-0` vs `polar-s3-1`), and Next.js client API targets.
- **Lifecycle (`2/2`):** Checked `prepare` tasks, `beforeStart` DB/bucket bootstrap, shared repo containers reused cleanly across worktrees, `SIGTERM` + `--rm` shutdown, and `confirm: true` gating on `localstack`.
- **Verification (`2/2`):** 9 meaningful checks covering API `/healthz`, `/openapi.json`, backoffice assets, worker & mover health, Tinybird tokens, web `/auth`, `web-api-proxy`, and `api-cors-for-web`.
- **Diagnostics (`2/2`):** Fast error recovery across 8 Turn 1 CLI errors and 0 Turn 2 CLI errors, with clear JSON readiness and verify assertions.

## 5. Actionable Product & Protocol Findings

- **[schema-ergonomics] `TaskConfig` rejects `envPassthrough` and `RuntreeConfig` rejects top-level YAML extension anchors:** `minio-bootstrap` needed `COMPOSE_PROJECT_NAME` passed through cleanly (worked around because `api`/`worker` passed it through to `beforeStart`), and top-level anchor blocks required anchoring inside an existing task instead of `x-*`. Supporting `envPassthrough` on `TaskConfig` and ignoring top-level `x-*` keys would eliminate recurring authoring errors.
- **[runtime-lifecycle] Auxiliary Docker networks created by optional monitoring services lack an `afterStop` cleanup hook:** `prometheus`/`grafana` created `rt_eval_274263aa-monitoring` on start, which survived `stop --all` until manual cleanup.

## 6. Generated `runtree.yaml` (Verbatim)

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: polar
defaultPreset: dev

presets:
  dev:
    postgres: local
    redis: local
    minio: local
    tinybird: local
    api: local
    worker: local
    mover: local
    web: local
  api:
    postgres: local
    redis: local
    minio: local
    api: local

routing:
  mode: direct
  host: 127.0.0.1

tasks:
  server-deps:
    scope: worktree
    dir: server
    timeout: 10m
    description: Sync Python dependencies with uv
    check: test -x .venv/bin/uvicorn && test -x .venv/bin/dramatiq && test -x .venv/bin/alembic
    command: uv sync --frozen

  server-emails:
    scope: worktree
    dir: server/emails
    timeout: 10m
    description: Build the React Email standalone renderer binary required by polar.config
    check: test -f bin/react-email-pkg
    command: pnpm install --frozen-lockfile && pnpm run build

  server-backoffice:
    scope: worktree
    dir: server/polar/backoffice
    timeout: 5m
    description: Build backoffice CSS and JS static assets
    check: test -f static/styles.css && test -f static/scripts.js
    command: pnpm install --frozen-lockfile && pnpm run build:css && pnpm run build:js

  clients-deps:
    scope: worktree
    dir: clients
    timeout: 10m
    description: Install JavaScript workspace dependencies with pnpm
    check: test -d node_modules && test -x apps/web/node_modules/.bin/next && test -x apps/orbit/node_modules/.bin/next
    command: pnpm install --frozen-lockfile

  clients-packages:
    scope: worktree
    dir: clients
    timeout: 10m
    description: Build shared frontend workspace packages required by web and orbit
    check: test -d packages/client/dist && test -d packages/ui/dist && test -d packages/orbit/dist && test -d packages/checkout/dist
    command: pnpm exec turbo run build --filter='./packages/*'

  web-copy-aup:
    scope: worktree
    dir: clients/apps/web
    timeout: 1m
    description: Copy acceptable use policy MDX required by the web onboarding route
    check: test -f 'src/app/(main)/onboarding/validate-description/acceptable-use-policy.mdx'
    command: pnpm run copy-aup

  docs-deps:
    scope: worktree
    dir: docs
    timeout: 10m
    description: Install Mintlify docs dependencies
    check: test -x node_modules/.bin/mintlify
    command: pnpm install --frozen-lockfile

  db-bootstrap:
    scope: worktree
    timeout: 5m
    envFiles: &backend-env-files
      - {path: .env.template, required: true}
      - {path: .env, required: false}
      - {path: server/.env, required: false}
    env: &backend-db-redis-env
      AUTHLIB_INSECURE_TRANSPORT: "true"
      POLAR_ENV: development
      POLAR_LOG_LEVEL: DEBUG
      POLAR_TESTING: "0"
      POLAR_POSTGRES_HOST: 127.0.0.1
      POLAR_POSTGRES_PORT: "{{ services.postgres.ports.db }}"
      POLAR_POSTGRES_DATABASE: "polar_{{ worktree.dbSlug }}"
      POLAR_POSTGRES_READ_HOST: 127.0.0.1
      POLAR_POSTGRES_READ_PORT: "{{ services.postgres.ports.db }}"
      POLAR_POSTGRES_READ_DATABASE: "polar_{{ worktree.dbSlug }}"
      POLAR_REDIS_HOST: 127.0.0.1
      POLAR_REDIS_PORT: "{{ services.redis.ports.redis }}"
      POLAR_REDIS_DB: "{{ worktree.slot }}"
      POLAR_TINYBIRD_API_URL: "{{ services.tinybird?.exports.apiUrl ?? null }}"
      POLAR_TINYBIRD_CLICKHOUSE_URL: "{{ services.tinybird?.exports.adminUrl ?? null }}"
      POLAR_GRAFANA_CLOUD_PROMETHEUS_WRITE_URL: "{{ services.prometheus?.exports.remoteWriteUrl ?? null }}"
    description: Create the worktree database if missing, grant read-only role privileges, and run Alembic migrations
    command: |
      set -eu
      uv run --directory server python -c '
      from sqlalchemy_utils import create_database, database_exists
      from scripts.db import _grant_read_user_permissions, get_sync_postgres_dsn, assert_dev_or_testing

      assert_dev_or_testing()
      dsn = get_sync_postgres_dsn().replace("%%", "%")
      if not database_exists(dsn):
          create_database(dsn)
      _grant_read_user_permissions()
      '
      uv run --directory server task db_migrate

  minio-bootstrap:
    scope: worktree
    timeout: 2m
    envFiles: *backend-env-files
    env: &backend-s3-env
      POLAR_S3_ENDPOINT_URL: "http://127.0.0.1:{{ services.minio.ports.api }}"
      POLAR_S3_PUBLIC_ENDPOINT_URL: "http://127.0.0.1:{{ services.minio.ports.api }}"
      POLAR_S3_FILES_BUCKET_NAME: "polar-s3-{{ worktree.slot }}"
      POLAR_S3_FILES_PUBLIC_BUCKET_NAME: "polar-s3-public-{{ worktree.slot }}"
      POLAR_S3_CUSTOMER_INVOICES_BUCKET_NAME: "polar-s3-{{ worktree.slot }}"
      POLAR_S3_CUSTOMER_RECEIPTS_BUCKET_NAME: "polar-s3-{{ worktree.slot }}"
      POLAR_S3_PAYOUT_INVOICES_BUCKET_NAME: "polar-s3-{{ worktree.slot }}"
    description: Ensure MinIO dev user, policy, and per-worktree buckets exist
    command: |
      set -eu
      PROJECT="${COMPOSE_PROJECT_NAME:-polar}"
      docker run --rm \
        --network "container:$PROJECT-minio" \
        -v "$PWD/docker/minio:/tmp/config:ro" \
        -e MINIO_HOST=127.0.0.1 \
        -e MINIO_ROOT_USER="$POLAR_MINIO_USER" \
        -e MINIO_ROOT_PASSWORD="$POLAR_MINIO_PWD" \
        -e BUCKET_NAME="$POLAR_S3_FILES_BUCKET_NAME" \
        -e PUBLIC_BUCKET_NAME="$POLAR_S3_FILES_PUBLIC_BUCKET_NAME" \
        -e POLICY_FILE=/tmp/config/policy.json \
        -e ACCESS_KEY="$POLAR_AWS_ACCESS_KEY_ID" \
        -e SECRET_ACCESS_KEY="$POLAR_AWS_SECRET_ACCESS_KEY" \
        bitnamilegacy/minio-client:2024.5.24 \
        bash /tmp/config/configure.sh

services:
  postgres:
    environments:
      local:
        scope: repository
        ports: [db]
        envFiles:
          - {path: .env.template, required: true}
          - {path: .env, required: false}
        envPassthrough: [COMPOSE_PROJECT_NAME]
        stopSignal: SIGTERM
        stopTimeout: 15s
        command: |
          set -eu
          PROJECT="${COMPOSE_PROJECT_NAME:-polar}"
          NAME="$PROJECT-postgres"
          docker rm -f "$NAME" >/dev/null 2>&1 || true
          exec docker run --rm --init --name "$NAME" \
            -p "127.0.0.1:{{ ports.db }}:5432" \
            -v "$PROJECT-postgres18-data:/var/lib/postgresql" \
            -v "$PWD/docker/postgres/init-readonly-user.sql:/docker-entrypoint-initdb.d/init-readonly-user.sql:ro" \
            -e POSTGRES_USER="$POLAR_POSTGRES_USER" \
            -e POSTGRES_PASSWORD="$POLAR_POSTGRES_PWD" \
            -e POSTGRES_DB="$POLAR_POSTGRES_DATABASE" \
            -e POLAR_READ_USER="${POLAR_POSTGRES_READ_USER:-polar_read}" \
            -e POLAR_READ_PASSWORD="$POLAR_POSTGRES_READ_PWD" \
            postgres:18.6-bookworm \
            postgres -c max_locks_per_transaction=256
        ready:
          tcp: "127.0.0.1:{{ ports.db }}"
          command: |
            PROJECT="${COMPOSE_PROJECT_NAME:-polar}"
            docker exec "$PROJECT-postgres" pg_isready -q -d "$POLAR_POSTGRES_DATABASE" -U "$POLAR_POSTGRES_USER"
          timeout: 60s

  redis:
    environments:
      local:
        scope: repository
        ports: [redis]
        envPassthrough: [COMPOSE_PROJECT_NAME]
        stopSignal: SIGTERM
        stopTimeout: 10s
        command: |
          set -eu
          PROJECT="${COMPOSE_PROJECT_NAME:-polar}"
          NAME="$PROJECT-redis"
          docker rm -f "$NAME" >/dev/null 2>&1 || true
          exec docker run --rm --init --name "$NAME" \
            -p "127.0.0.1:{{ ports.redis }}:6379" \
            redis:alpine@sha256:7c001f908c1ff6b7cb87fabf75dce17abea4de0f4a4a1e26d94a43a7c2a4ddb2 \
            redis-server --databases 101
        ready:
          tcp: "127.0.0.1:{{ ports.redis }}"
          command: |
            PROJECT="${COMPOSE_PROJECT_NAME:-polar}"
            docker exec "$PROJECT-redis" redis-cli ping | grep -qx PONG
          timeout: 30s

  minio:
    environments:
      local:
        scope: repository
        ports: [api, console]
        envFiles:
          - {path: .env.template, required: true}
          - {path: .env, required: false}
        envPassthrough: [COMPOSE_PROJECT_NAME]
        stopSignal: SIGTERM
        stopTimeout: 10s
        command: |
          set -eu
          PROJECT="${COMPOSE_PROJECT_NAME:-polar}"
          NAME="$PROJECT-minio"
          docker rm -f "$NAME" >/dev/null 2>&1 || true
          exec docker run --rm --init --name "$NAME" \
            -p "127.0.0.1:{{ ports.api }}:9000" \
            -p "127.0.0.1:{{ ports.console }}:9001" \
            -v "$PROJECT-minio-data:/minio" \
            -e MINIO_ROOT_USER="$POLAR_MINIO_USER" \
            -e MINIO_ROOT_PASSWORD="$POLAR_MINIO_PWD" \
            bitnamilegacy/minio:2024.5.28
        ready:
          http: "http://127.0.0.1:{{ ports.api }}/minio/health/live"
          status: 200
          timeout: 45s

  tinybird:
    environments:
      local:
        scope: repository
        ports: [api, admin]
        envPassthrough: [COMPOSE_PROJECT_NAME]
        stopSignal: SIGTERM
        stopTimeout: 15s
        exports:
          apiUrl: "http://127.0.0.1:{{ ports.api }}"
          adminUrl: "http://127.0.0.1:{{ ports.admin }}"
        command: |
          set -eu
          PROJECT="${COMPOSE_PROJECT_NAME:-polar}"
          NAME="$PROJECT-tinybird"
          docker rm -f "$NAME" >/dev/null 2>&1 || true
          exec docker run --rm --init --name "$NAME" \
            -p "127.0.0.1:{{ ports.api }}:7181" \
            -p "127.0.0.1:{{ ports.admin }}:7182" \
            -e TB_LOCAL_CSV_WORKERS=1 \
            -e TB_LOCAL_MCP=false \
            -e TB_LOCAL_KAFKA=false \
            -v "$PWD/server/tinybird:/tinybird:ro" \
            -v "$PWD/docker/scripts/tinybird-setup.sh:/scripts/tinybird-setup.sh:ro" \
            tinybirdco/tinybird-local:latest \
            bash /scripts/tinybird-setup.sh
        ready:
          http: "http://127.0.0.1:{{ ports.api }}/tokens"
          status: 200
          json:
            admin_token: {"$nonEmpty": true}
          timeout: 180s
        verify:
          tokens:
            http: "http://127.0.0.1:{{ ports.api }}/tokens"
            status: 200
            json:
              admin_token: {"$nonEmpty": true}

  prometheus:
    environments:
      local:
        scope: repository
        ports: [http]
        envPassthrough: [COMPOSE_PROJECT_NAME]
        stopSignal: SIGTERM
        stopTimeout: 10s
        exports:
          remoteWriteUrl: "http://127.0.0.1:{{ ports.http }}/api/v1/write"
        command: |
          set -eu
          PROJECT="${COMPOSE_PROJECT_NAME:-polar}"
          NAME="$PROJECT-prometheus"
          NET="$PROJECT-monitoring"
          docker network inspect "$NET" >/dev/null 2>&1 || docker network create "$NET" >/dev/null
          docker rm -f "$NAME" >/dev/null 2>&1 || true
          exec docker run --rm --init --name "$NAME" \
            --network "$NET" \
            --network-alias prometheus \
            -p "127.0.0.1:{{ ports.http }}:9090" \
            -v "$PWD/docker/monitoring/prometheus.yml:/etc/prometheus/prometheus.yml:ro" \
            -v "$PROJECT-prometheus-data:/prometheus" \
            prom/prometheus:v3.7.3 \
            --config.file=/etc/prometheus/prometheus.yml \
            --storage.tsdb.path=/prometheus \
            --storage.tsdb.retention.time=1d \
            --web.enable-lifecycle \
            --web.enable-remote-write-receiver
        ready:
          http: "http://127.0.0.1:{{ ports.http }}/-/ready"
          status: 200
          timeout: 45s

  grafana:
    environments:
      local:
        scope: repository
        ports: [http]
        dependsOn: [prometheus]
        envPassthrough: [COMPOSE_PROJECT_NAME]
        stopSignal: SIGTERM
        stopTimeout: 10s
        command: |
          set -eu
          PROJECT="${COMPOSE_PROJECT_NAME:-polar}"
          NAME="$PROJECT-grafana"
          NET="$PROJECT-monitoring"
          docker network inspect "$NET" >/dev/null 2>&1 || docker network create "$NET" >/dev/null
          docker rm -f "$NAME" >/dev/null 2>&1 || true
          exec docker run --rm --init --name "$NAME" \
            --network "$NET" \
            -p "127.0.0.1:{{ ports.http }}:3000" \
            -v "$PWD/docker/monitoring/grafana/provisioning:/etc/grafana/provisioning:ro" \
            -v "$PWD/docker/monitoring/grafana/dashboards:/var/lib/grafana/dashboards:ro" \
            -v "$PROJECT-grafana-data:/var/lib/grafana" \
            -e GF_SECURITY_ADMIN_USER="${GF_SECURITY_ADMIN_USER:-polar}" \
            -e GF_SECURITY_ADMIN_PASSWORD="${GF_SECURITY_ADMIN_PASSWORD:-polar}" \
            -e GF_USERS_ALLOW_SIGN_UP=false \
            grafana/grafana:12.3.0
        ready:
          http: "http://127.0.0.1:{{ ports.http }}/api/health"
          status: 200
          json:
            database: ok
          timeout: 60s
        verify:
          health:
            http: "http://127.0.0.1:{{ ports.http }}/api/health"
            status: 200
            json:
              database: ok

  localstack:
    environments:
      local:
        scope: repository
        confirm: true
        ports: [edge]
        envFiles:
          - {path: .env.template, required: true}
          - {path: .env, required: false}
        envPassthrough: [COMPOSE_PROJECT_NAME]
        stopSignal: SIGTERM
        stopTimeout: 15s
        exports:
          enabled: "true"
          endpointUrl: "http://127.0.0.1:{{ ports.edge }}"
        command: |
          set -eu
          PROJECT="${COMPOSE_PROJECT_NAME:-polar}"
          NAME="$PROJECT-localstack"
          NET="$PROJECT-default"
          docker network inspect "$NET" >/dev/null 2>&1 || docker network create "$NET" >/dev/null
          docker rm -f "$NAME" >/dev/null 2>&1 || true
          exec docker run --rm --init --name "$NAME" \
            --network "$NET" \
            -p "127.0.0.1:{{ ports.edge }}:4566" \
            -e SERVICES=sqs,lambda \
            -e DEBUG="${LOCALSTACK_DEBUG:-0}" \
            -e AWS_DEFAULT_REGION="${POLAR_AWS_REGION:-us-east-2}" \
            -e LAMBDA_DOCKER_NETWORK="$NET" \
            -e LAMBDA_KEEPALIVE_MS="${LAMBDA_KEEPALIVE_MS:-300000}" \
            -v /var/run/docker.sock:/var/run/docker.sock \
            -v "$PROJECT-localstack-data:/var/lib/localstack" \
            localstack/localstack:4.4.0
        ready:
          http: "http://127.0.0.1:{{ ports.edge }}/_localstack/health"
          status: 200
          timeout: 90s
        verify:
          health:
            http: "http://127.0.0.1:{{ ports.edge }}/_localstack/health"
            status: 200
            json:
              services.sqs: {"$nonEmpty": true}

  api:
    environments:
      local:
        route: true
        prepare: [server-deps, server-emails, server-backoffice]
        dependsOn: [postgres, redis, minio]
        beforeStart: [db-bootstrap, minio-bootstrap]
        envFiles: *backend-env-files
        envPassthrough: [COMPOSE_PROJECT_NAME]
        env:
          <<: [*backend-db-redis-env, *backend-s3-env]
          POLAR_BASE_URL: "{{ origin }}"
          POLAR_POLAR_API_URL: "{{ origin }}"
          POLAR_CHECKOUT_BASE_URL: "{{ origin }}/v1/checkout-links/{client_secret}/redirect"
          POLAR_FRONTEND_BASE_URL: '{{ services.web?.origin ?? "http://127.0.0.1:3000" }}'
          POLAR_CORS_ORIGINS: '["{{ services.web?.origin ?? "http://127.0.0.1:3000" }}", "http://localhost:3000", "https://github.com"]'
          POLAR_ALLOWED_HOSTS: '["127.0.0.1:{{ services.web?.port ?? "3000" }}", "localhost:3000"]'
          POLAR_USER_SESSION_COOKIE_DOMAIN: 127.0.0.1
          POLAR_AUTHENTICATION_SESSION_COOKIE_DOMAIN: 127.0.0.1
          POLAR_OAUTH2_SESSION_STATE_COOKIE_DOMAIN: 127.0.0.1
          POLAR_TURNSTILE_SECRET: "1x0000000000000000000000000000000AA"
          POLAR_WORKER_SQS_ENABLED: "{{ services.localstack?.exports.enabled ?? null }}"
          POLAR_SQS_ENDPOINT_URL: "{{ services.localstack?.exports.endpointUrl ?? null }}"
        command: |
          set -eu
          TB_URL="{{ services.tinybird?.exports.apiUrl ?? '' }}"
          if [ -n "$TB_URL" ]; then
            TB_TOKEN=$(curl -sf "$TB_URL/tokens" | python3 -c "import sys,json; print(json.load(sys.stdin)['admin_token'])" 2>/dev/null || true)
            if [ -n "$TB_TOKEN" ]; then
              export POLAR_TINYBIRD_API_TOKEN="$TB_TOKEN" POLAR_TINYBIRD_CLICKHOUSE_TOKEN="$TB_TOKEN" POLAR_TINYBIRD_READ_TOKEN="$TB_TOKEN"
            fi
          fi
          exec uv run --directory server uvicorn polar.app:app --reload --reload-dir polar --workers 1 --host 127.0.0.1 --port {{ port }}
        ready:
          http: "{{ internalUrl }}/healthz"
          status: 200
          json:
            status: ok
          timeout: 90s
        verify:
          healthz:
            http: "{{ origin }}/healthz"
            status: 200
            json:
              status: ok
          openapi:
            http: "{{ origin }}/openapi.json"
            status: 200
            json:
              info.title: Polar API
          backoffice:
            http: "{{ origin }}/backoffice/static/styles.css"
            status: 200

  worker:
    environments:
      local:
        ports: [health]
        prepare: [server-deps, server-emails]
        dependsOn: [postgres, redis, minio]
        beforeStart: [db-bootstrap, minio-bootstrap]
        envFiles: *backend-env-files
        envPassthrough: [COMPOSE_PROJECT_NAME]
        env:
          <<: [*backend-db-redis-env, *backend-s3-env]
          dramatiq_prom_host: 127.0.0.1
          dramatiq_prom_port: "{{ ports.health }}"
          POLAR_WORKER_SQS_ENABLED: "{{ services.localstack?.exports.enabled ?? null }}"
          POLAR_SQS_ENDPOINT_URL: "{{ services.localstack?.exports.endpointUrl ?? null }}"
        command: |
          set -eu
          TB_URL="{{ services.tinybird?.exports.apiUrl ?? '' }}"
          if [ -n "$TB_URL" ]; then
            TB_TOKEN=$(curl -sf "$TB_URL/tokens" | python3 -c "import sys,json; print(json.load(sys.stdin)['admin_token'])" 2>/dev/null || true)
            if [ -n "$TB_TOKEN" ]; then
              export POLAR_TINYBIRD_API_TOKEN="$TB_TOKEN" POLAR_TINYBIRD_CLICKHOUSE_TOKEN="$TB_TOKEN" POLAR_TINYBIRD_READ_TOKEN="$TB_TOKEN"
            fi
          fi
          exec uv run --directory server dramatiq -p 1 -t 1 --queues high_priority medium_priority low_priority tinybird invoices_and_receipts --watch polar -f polar.worker.scheduler:start polar.worker.run
        ready:
          http: "http://127.0.0.1:{{ ports.health }}/"
          status: 200
          json:
            status: ok
          timeout: 120s
        verify:
          health:
            http: "http://127.0.0.1:{{ ports.health }}/"
            status: 200
            json:
              status: ok

  mover:
    environments:
      local:
        ports: [health]
        prepare: [server-deps, server-emails]
        dependsOn: [postgres, redis]
        beforeStart: [db-bootstrap]
        envFiles: *backend-env-files
        env:
          <<: *backend-db-redis-env
          dramatiq_prom_host: 127.0.0.1
          dramatiq_prom_port: "{{ ports.health }}"
        command: |
          set -eu
          exec uv run --directory server --package event-mover python -m event_mover
        ready:
          http: "http://127.0.0.1:{{ ports.health }}/"
          status: 200
          json:
            status: ok
          timeout: 90s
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
        prepare: [clients-deps, clients-packages, web-copy-aup]
        envFiles:
          - {path: .env.local, required: false}
        env:
          NEXT_PUBLIC_API_URL: '{{ services.api?.origin ?? "http://127.0.0.1:8000" }}'
          NEXT_PUBLIC_FRONTEND_BASE_URL: "{{ origin }}"
          NEXT_PUBLIC_BACKOFFICE_URL: '{{ services.api?.origin ?? "http://127.0.0.1:8000" }}/backoffice'
          NEXT_PUBLIC_TURNSTILE_SITE_KEY: "1x00000000000000000000AA"
          S3_PUBLIC_IMAGES_BUCKET_PROTOCOL: http
          S3_PUBLIC_IMAGES_BUCKET_HOSTNAME: 127.0.0.1
          S3_PUBLIC_IMAGES_BUCKET_PORT: '{{ services.minio?.ports.api ?? "9000" }}'
          S3_PUBLIC_IMAGES_BUCKET_PATHNAME: "**"
          S3_UPLOAD_ORIGINS: 'http://127.0.0.1:{{ services.minio?.ports.api ?? "9000" }}'
        command: pnpm exec next dev --turbopack --hostname 127.0.0.1 --port {{ port }}
        ready:
          http: "{{ internalUrl }}/auth"
          status: 200
          timeout: 180s
        verify:
          auth:
            http: "{{ origin }}/auth"
            status: 200
            bodyContains: Polar

  orbit:
    environments:
      local:
        dir: clients/apps/orbit
        route: true
        prepare: [clients-deps, clients-packages]
        command: pnpm exec next dev --turbopack --hostname 127.0.0.1 --port {{ port }}
        ready:
          http: "{{ internalUrl }}/"
          status: 200
          timeout: 120s
        verify:
          home:
            http: "{{ origin }}/"
            status: 200
            bodyContains: Orbit

  docs:
    environments:
      local:
        dir: docs
        route:
          host: localhost
        prepare: [docs-deps]
        command: pnpm exec mintlify dev --no-open --port {{ port }}
        ready:
          http: "http://[::1]:{{ port }}/"
          status: 200
          timeout: 60s
        verify:
          home:
            http: "http://[::1]:{{ port }}/"
            status: 200
            bodyContains: Polar

verify:
  web-api-proxy:
    http: "{{ services.web.origin }}/openapi.json"
    status: 200
    json:
      info.title: Polar API
  api-cors-for-web:
    http: "{{ services.api.origin }}/healthz"
    headers:
      Origin: "{{ services.web.origin }}"
    status: 200
    responseHeaders:
      access-control-allow-origin: "{{ services.web.origin }}"
      access-control-allow-credentials: "true"
```
