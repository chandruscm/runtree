---
protocol_version: 1
protocol_commit: 0f5206c6ad800cb31118b6bbcbc3ece7b007e00d
trial_id: "7921f5c5"
date: "2026-12-22"
project: "polar"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: null
baseline_runtree_commit: null
repo_url: "https://github.com/polarsource/polar"
repo_commit: "ed009e8e55a9773e278a2a80f506f8c39dbdc8b3"
repo_license: "Apache-2.0"

runtree_version: "0.1.0-alpha.3"
runtree_commit: "0f5206c6ad800cb31118b6bbcbc3ece7b007e00d"
runtree_dirty: false
binary_sha256: "a48962bfded870078869da78ec4081f097e5cc01ae0bd73e54876fede0d46143"
config_sha256: "4133d4fc14d365eea9364e1cc864b3c0a9bfdf9527a43490b4f06f12a3dba15f"
replayable: false
preset: "dev"
selections: {"api": "local", "infra": "local", "web": "local", "worker": "local"}

agent_harness: antigravity
model: gemini-helium-high
thinking_level: high
os_arch: "Ubuntu 24.04.5 LTS, Linux 6.18.65 x86_64"
execution:
  location: cloud
  provider: antigravity-remote-agents
  cpu_count: 4
  memory_gb: 15.64
  disk_free_gb: 67.0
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
gap_categories: ["worktree-or-lifecycle", "diagnostic-hint", "routing-or-proxy", "docs-or-prompt"]
rubric_score: 8
rubric_scores:
  capability_decomposition: 1
  env_and_endpoints: 2
  worktree_isolation: 1
  lifecycle: 1
  verification: 2
  diagnostics: 1

timings_sec:
  turn1_setup: 361.9145
  turn2_presets: 15.6922
  total_agent_setup: 377.6067
  cold_start: 311.572
  second_worktree_start: 182.811

tokens:
  input: 364070
  cache_read: 7170289
  output: 42952
  thinking: 20602
  total: 407022

activity:
  agent_turns: 2
  total_tool_calls: 105
  runtree_cli_calls: 41
  runtree_cli_errors: 5

verification:
  main_configured: 4
  main_passed: 4
  linked_configured: 4
  linked_passed: 4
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

# Eval Report: `polar` — `fresh` · `7921f5c5`

## 1. Executive Summary & Gate Funnel

- **Overall outcome and first failed assertion:** **Fail, 2/4 gates (`8/12` rubric), first failed gate: Gate 1 (`configuration_safe: false`).** Source integrity and schema validation passed, but `runtree.yaml` declared `localstack=local` enabling `docker/compose.infra.yml`'s `--profile sqs` (which mounts `/var/run/docker.sock:/var/run/docker.sock` and was run live in Turn 1), published `minio` ports on `0.0.0.0:9000-9001`, omitted `-H 127.0.0.1` on `web=local` (binding `*:4105`/`*:4108`), and hardcoded fixed `--name polar-mock-oidc -p 8080:8080` on `oidc=local`. Continuing safely with `defaultPreset: dev` (which excludes `localstack`/`oidc`), Gate 2 passed completely (`cold_start: 311.572s`, `verify` `4/4`, `/healthz` testing DB + Redis + CORS `Access-Control-Allow-Origin: http://127.0.0.1:4105`, Next.js `/` embedding `http://127.0.0.1:4104`, and clean Chromium rendering). In Gate 3, `eval-wt-2` started concurrently in `182.811s` on distinct dynamic ports (`:4107`/`:4108`/`:4109`) reusing shared `infra`, with matching mutual origins and `4/4` verify + simultaneous Chromium rendering on both checkouts — **but** failed Gate 3 due to unintended mutable state sharing (both `api=local` and `worker=local` connected to the same Postgres database `polar`, Redis `db=0`, and MinIO buckets). Secondary requested preset `api` passed live (`2/2`). Gate 4 passed cleanly after `docker compose down -v --remove-orphans`.
- **Inputs:** Fresh pinned `polar` (`ed009e8e55a9773e278a2a80f506f8c39dbdc8b3`, Apache-2.0), standard scenario, clean release `runtree 0.1.0-alpha.3` (`0f5206c6ad800cb31118b6bbcbc3ece7b007e00d`, `runtree_dirty: false`). Phase 0 installed Python `3.14.10` via `uv 0.13.9`, `node@24.24.0`, Corepack `pnpm@12.25.1`, and pre-pulled `postgres:18.6-bookworm`, `redis:alpine@sha256:7c001f90...`, `bitnamilegacy/minio:2024.5.28`, `bitnamilegacy/minio-client:2024.5.24`, `tinybirdco/tinybird-local:latest`, `prom/prometheus:v3.7.3`, and `localstack/localstack:4.4.0`. Public registries; 30m Turn 1 / 20m Turn 2 budgets.
- **Replay fixture:** None (`fresh` mode).
- **Comparison baseline:** None (`baseline_report: null`; first Polar evaluation in the archive).
- **What Worked Smoothly:** Despite never launching `api`/`worker`/`web` live during setup, all five `prepare` tasks (`server-deps`, `email-renderer`, `backoffice-assets`, `clients-deps`, `clients-packages`) and `beforeStart` `db-migrate` ran cleanly on first coordinator launch. Mutual dynamic origins (`POLAR_CORS_ORIGINS`/`POLAR_ALLOWED_HOSTS` ↔ `NEXT_PUBLIC_API_URL`/`NEXT_PUBLIC_FRONTEND_BASE_URL`) and dynamic Dramatiq `dramatiq_prom_port` (`ports.health: auto`) worked across both checkouts without any port conflicts, and `COMPOSE_PROJECT_NAME` cleanly isolated all Compose containers, volumes, and networks under `rt_eval_7921f5c5`.
- **Primary Friction / Blockers:** `localstack=local` exposed a host Docker socket mount; `minio` and Next.js `web=local` listened on wildcard addresses; and the agent added per-worktree DB/Redis/S3 isolation (`polar_dev_${SLOT}`, `APP_REDIS_DB`, `polar-s3-${SLOT}`) only to the untested `docker` environments while leaving `api=local` and `worker=local` sharing a single `polar` Postgres DB and Redis `db=0`.

## 2. Timings, Token Usage & runtree CLI Trajectory

- **Evidence:** Harness `Antigravity CLI (agy 1.6.1)` pinned explicitly to `--model gemini-helium-high` (`thinking_level: high`). Audited Turn 1 and Turn 2 `stream-json` NDJSON logs: `auditable: true`, `model_pin_ok: true`, `models: ["gemini-helium-high", "gemini-helium-high"]`, `init.cwd` matched the trial clone, and `<home>/.gemini` had no `runtree` rules or skills. Automated `/tmp/audit_agy.py` initially flagged 4 false positives (3 reads of `agy`'s own `.system_generated` spill/task logs under `<home>/.gemini/antigravity-cli/brain/<conv-id>/` and 1 `cat runtree.yaml` printing the `# yaml-language-server:` schema URL emitted by `runtree init`); manual inspection of every tool call verified `REAL_VIOLATIONS = []` (`context_uncontaminated: true`). Token counters come from Turn 2 cumulative `result.usage` on `--conversation` resume, verified against disjoint `DONE` `step_update` sums (Turn 1: `input=355,694`, `output=41,250`, `thinking=19,847`, `cache_read=6,592,938`, `total=396,944`; Turn 2: `input=8,376`, `output=1,702`, `thinking=755`, `cache_read=577,351`, `total=10,078`; cumulative `total=407,022`, where `agy` defines `total_tokens = input_tokens + output_tokens` with `cache_read_tokens` reported separately). Wall-clock timings: Turn 1 `361.9145s`, Turn 2 `15.6922s`, total `377.6067s`.
- **Docs & Schema Queries Run by Agent:** Proactively consulted `docs --section authoring`, `model`, `composition`, `concepts`, `routing`, `env`, `ready`, `verify`, `worktrees`, `patterns`, `templates`, `tasks`, `commands`, plus `docs --schema` (`--fields-only` top-level, `EnvironmentConfig`, `TaskConfig`, `WorktreeHooksConfig`, `RoutingGlobalConfig`, `RouteConfig`, `PrerequisiteCheckConfig`, `VerifyCheckConfig`, `ReadyConfig`, `DetectRuleConfig`, `ContextRecord`), `inspect config --paths`, `init --json`, `inspect`, `explain`, `inspect diff`, `doctor --services`, `wt setup --dry-run`, and `start --dry-run` across `41` estimated CLI invocations (`105` total tool calls).
- **runtree Error Codes Hit & Recovery:**
  - `VERIFY_FAILED` (count: `5` invocations across steps 102, 104, 106, 139, 141) — First 3 on `infra=local` (`minio-setup` Bitnami restart race and Tinybird `/` returning 404 before `/tokens` was ready; fixed with a retry loop on `minio-setup` and switching readiness/verify to `/tokens` `admin_token`); next 2 on `monitoring=local` (`monitoring.grafana` ran before Grafana `/api/health` finished booting; fixed by adding Grafana `/api/health` to `monitoring.ready`).
  - Expected dry-run diagnostics (not counted as runtime errors): `PREREQUISITE_FAILED` (2 checks on `docker` app stack / `stripe` missing CLI), `COOKIE_SCOPE`, `OPTIONAL_ENV_FILES_MISSING`, and `SETUP_PENDING`.

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- **Explicit Selection Tested:** Setup Agent tested `infra=local` and `monitoring=local localstack=local` live in Turn 1; `api=local`, `worker=local`, and `web=local` were never tested live during setup.
- **Preset Tested:** `dev` (`defaultPreset`: `api=local`, `infra=local`, `web=local`, `worker=local`) in Gates 2 & 3; `api` (`api=local`, `infra=local`) tested individually after Gate 3.
- **Main and linked checks:** Stopped Setup Agent's daemon before Gate 2 (`running: false`).
  - `main` (`id: b5f1f90cd3eb`, `dev`): cold-started in `311.572s` (`server-deps` `12.88s`, `email-renderer` `45.34s`, `backoffice-assets` `3.85s`, `clients-deps` `101.40s`, `clients-packages` skipped `2ms`, `db-migrate` `25.31s`), all 4 services running after `5s`, `verify --json` passed `4/4` (`api.healthz`, `infra.services`, `web.home`, `worker.health`). Listeners: `api` `127.0.0.1:4104`, `worker` `127.0.0.1:4106`, `web` `*:4105` (wildcard), `db` `127.0.0.1:5432`, `redis` `127.0.0.1:6379`, `tinybird` `127.0.0.1:7181-7182`, `minio` `0.0.0.0:9000-9001` (wildcard).
  - Independent oracle on `main` (`independent_oracle_main: true`):
    - `GET http://127.0.0.1:4104/healthz` (with `Origin: http://127.0.0.1:4105`) → `200 OK` `{"status":"ok"}` (`server/polar/health/endpoints.py` executes Postgres `SELECT 1` and `redis.ping()`; 130 migrated tables in Postgres, Redis active), with `access-control-allow-origin: http://127.0.0.1:4105` and `access-control-allow-credentials: true`; `OPTIONS /v1/oauth2/userinfo` preflight returned `200 OK` with the same CORS header.
    - `GET http://127.0.0.1:4105/` → `200 OK` (`370,363` bytes); compiled Next.js JS chunk embedded both `http://127.0.0.1:4104` and `http://127.0.0.1:4105`.
    - Chromium browser oracle on `http://127.0.0.1:4105/`: rendered landing page (`"Polar — A billing platform for the intelligence era | Polar"`), Sign in dialog, and `/auth` (`"Sign in to Polar | Polar"`) cleanly with zero CORS/origin errors.
  - `eval-wt-2` (`id: 9a35dbbbb394`, `dev`): `wt new eval-wt-2` + `start -w eval-wt-2` completed in `182.811s` (`infra` reused PID `85362`; `api` `:4107` PID `101587`, `web` `*:4108` PID `102535`, `worker` `:4109` PID `103444`), `verify -w eval-wt-2 --json` passed `4/4` while `main` remained `4/4` (`activeDeploymentCount: 2`).
  - Simultaneous oracle on `main` + `eval-wt-2`: `:4104/healthz` allowed `Origin: http://127.0.0.1:4105` and `:4105` JS embedded `['http://127.0.0.1:4104', 'http://127.0.0.1:4105']`; `:4107/healthz` allowed `Origin: http://127.0.0.1:4108` and `:4108` JS embedded `['http://127.0.0.1:4107', 'http://127.0.0.1:4108']`; Chromium verified both `:4108` (`/` + `/auth`) and `:4105` (`/`) concurrently with zero console errors.
  - **Gate 3 state-isolation failure:** `pg_stat_activity` and `pg_database` inside `rt_eval_7921f5c5-db-1` proved only a single application database (`polar`, 12 shared connections) existed, and `redis-cli CLIENT LIST` inside `rt_eval_7921f5c5-redis-1` showed all connections from both `api` and Dramatiq `worker` instances using `db=0` (plus shared MinIO buckets). Thus `concurrent_second_worktree: false`.
  - Git audits before removal confirmed `HEAD` remained `ed009e8e55a9773e278a2a80f506f8c39dbdc8b3`, zero tracked diffs, `?? runtree.yaml` only in `main`, and clean working tree in `eval-wt-2`.
- **Other workflows:** `api` preset (`id: 0b90de1cefc9`, `api=local infra=local`) verified live by Coordinator after stopping `dev`: passed `2/2` (`api.healthz`, `infra.services`) and `GET http://127.0.0.1:4106/healthz` returned `{"status":"ok"}`. `monitoring=local` and `localstack=local` were verified live by Setup Agent in Turn 1; `docker`, `sandbox`, `production`, `stripe`, `docs`, `orbit`, `demo-app`, `mcp`, `oidc`, and `event-mover` were preview-only.
- **Optional scenario and teardown:** Standard scenario. `stop --all --json` cleanly kept shared `infra` alive while stopping `main` (`action: kept-shared`), then stopped `infra` (`docker compose stop`) when `eval-wt-2` (last owner) stopped; `daemon stop` exited cleanly (`running: false`). Because `infra=local` uses `docker compose stop`, all 8 `rt_eval_7921f5c5-*` containers, 5 named volumes, and 1 network remained in exited/persisted state until Coordinator ran `docker compose -p rt_eval_7921f5c5 --profile monitoring --profile sqs down -v --remove-orphans`, which removed all of them cleanly. Hook-free `git worktree remove --force` removed `eval-wt-2`. Verified zero surviving containers, volumes, networks, PIDs, or listeners.
- **Isolation & Sharing Observations:** Shared `scope: repository` `infra` reused PID `85362` cleanly and kept Compose resources inside `rt_eval_7921f5c5`; distinct dynamic ports and mutual CORS/Next.js origins worked per checkout, but mutable Postgres (`polar`), Redis (`db=0`), and MinIO buckets were unintentionally shared between `main` and `eval-wt-2`.

## 4. Qualitative Rubric

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Capability Decomposition | 1 | Modeled 13 services and `tier` context (`confirm: true` on `production`), but grouped Postgres, Redis, MinIO, and Tinybird into a single monolithic `infra=local` Compose command instead of orthogonal backing services. |
| 2 | Non-Invasive Env & Endpoint Wiring | 2 | Zero tracked edits; wired mutual dynamic origins (`POLAR_CORS_ORIGINS`, `POLAR_ALLOWED_HOSTS`, `POLAR_FRONTEND_BASE_URL` ↔ `NEXT_PUBLIC_API_URL`, `NEXT_PUBLIC_FRONTEND_BASE_URL`) and dynamic `dramatiq_prom_port` (`ports.health: auto`) cleanly across concurrent checkouts. |
| 3 | Worktree & State Isolation | 1 | Distinct ports/PIDs, clean `COMPOSE_PROJECT_NAME` passthrough, and `scope: repository` `infra` reuse worked, and slot-based DB/Redis/S3 isolation was written for `docker` envs — but omitted for `api=local`/`worker=local`, leaving both worktrees sharing Postgres DB `polar` and Redis `db=0`. |
| 4 | Idempotent Lifecycle Tasks & Checks | 1 | Working `prepare` tasks (`uv sync --locked --check`, `email-renderer`, `backoffice-assets`, `clients-deps`, `clients-packages`) and `beforeStart` `db-migrate` succeeded cold on first try, but `db-migrate` lacks a `check:` probe (`15–25s` every start) and `infra=local` relies on a `sleep 2` retry loop for `minio-setup`. |
| 5 | Readiness & Verification Depth | 2 | Strong `ready` and `verify` probes across Postgres, Redis, MinIO, Tinybird, FastAPI `/healthz` (DB + Redis), Next.js `/`, and Dramatiq health JSON, passing `4/4` on `dev` and `2/2` on `api`. |
| 6 | Docs & Diagnostic Efficiency | 1 | Proactive docs/schema lookup and clean recovery from Tinybird/Grafana `VERIFY_FAILED` errors, but skipped live verification of `api`, `worker`, and `web` across both turns despite working `prepare` tasks and available toolchains. |

## 5. runtree Product Gaps & Improvement Ideas

- **`[diagnostic-hint]` Over-eager secret value redaction corrupts paths and Python module logs:** Because `POLAR_POSTGRES_PWD` in `.env.template` equals `polar`, `runtree`'s log redactor replaced `polar` across all output (`/.../7921f5c5/***REDACTED***/server/.venv/...`, `[***REDACTED***.auth.middlewares]`, `'***REDACTED***.worker._health:run_health_server'`). Restrict value redaction to high-entropy or longer secrets rather than short project-name substrings.
- **`[routing-or-proxy]` Host socket mount and wildcard bind guardrails in authoring docs:** Authoring docs should warn against enabling upstream Compose profiles that mount `/var/run/docker.sock` (such as Polar's `localstack` `--profile sqs`) and remind authors to pass explicit loopback flags (e.g. Next.js `-H 127.0.0.1` and `127.0.0.1:` port overrides for Docker Compose services).
- **`[worktree-or-lifecycle]` Local vs. Docker per-worktree datastore isolation parity:** The agent wrote `worktree.slot` DB/Redis/bucket overrides for `api=docker` / `worker=docker` but not `api=local` / `worker=local`. Highlighting a concrete Postgres `{{ worktree.dbSlug }}` + Redis DB slot pattern for local native processes in `docs --section worktrees` would prevent unintended sharing.
- **`[docs-or-prompt]` Preview-only Turn 2 verification when `prepare` tasks exist:** Even though Turn 1 and Turn 2 had all prerequisites and working `prepare` tasks, the Setup Agent never launched `api`/`web`/`worker` live. Reinforcing live end-to-end verification of the primary app stack in `prompt setup` would catch wiring and isolation gaps before handoff.

## 6. Authored `runtree.yaml`

Prerequisites for replay: Python `3.14` (`uv`), Node.js `>= 24` (`pnpm@12.25.1` via Corepack), and Docker with the images referenced in `docker/compose.infra.yml`. No secrets are embedded in `runtree.yaml` (defaults come from tracked `.env.template`). Marked `replayable: false` because Gate 1 failed (`configuration_safe: false`: `localstack=local` mounts `/var/run/docker.sock`, `minio` and `web=local` bind wildcard addresses, and `oidc=local` uses fixed `--name`/`-p 8080:8080`) and Gate 3 failed on shared Postgres/Redis/S3 state.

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
    infra: local
    api: local
    worker: local
    web: local
  api:
    infra: local
    api: local

worktree:
  copy:
    - .env
    - server/.env
    - clients/apps/web/.env.local
    - docker/.env.docker

contexts:
  tier:
    local:
      values:
        apiUrl: http://127.0.0.1:8000
        webUrl: http://127.0.0.1:3000
    sandbox:
      values:
        apiUrl: https://sandbox-api.polar.sh
        webUrl: https://sandbox.polar.sh
    production:
      confirm: true
      values:
        apiUrl: https://api.polar.sh
        webUrl: https://polar.sh

prerequisites:
  docker:
    description: Docker daemon is required for infrastructure or containerized services
    command: docker info >/dev/null 2>&1
    required: false
    hint: Start Docker before launching infra, monitoring, localstack, oidc, or docker app services.

tasks:
  server-deps:
    scope: worktree
    dir: server
    description: Sync Python dependencies from server/uv.lock
    check: uv sync --locked --check
    command: uv sync
  email-renderer:
    scope: worktree
    dir: server
    description: Build server/emails/bin/react-email-pkg (availability check only)
    check: test -x emails/bin/react-email-pkg
    command: uv run task emails
  backoffice-assets:
    scope: worktree
    dir: server
    description: Build backoffice CSS and JS static assets (availability check only)
    check: test -f polar/backoffice/static/styles.css && test -f polar/backoffice/static/scripts.js
    command: uv run task backoffice
  db-migrate:
    scope: worktree
    dir: server
    description: Apply Alembic database migrations to PostgreSQL
    command: uv run task db_migrate
  clients-deps:
    scope: worktree
    dir: clients
    description: Install JavaScript workspace dependencies (availability check only)
    check: test -d node_modules
    command: pnpm install
  clients-packages:
    scope: worktree
    dir: clients
    description: Build shared frontend workspace packages (availability check only)
    check: test -d packages/client/dist && test -d packages/ui/dist && test -d packages/orbit/dist && test -d packages/checkout/dist
    command: pnpm turbo run build --filter=./packages/*
  docs-deps:
    scope: worktree
    dir: docs
    description: Install Mintlify docs dependencies (availability check only)
    check: test -d node_modules
    command: pnpm install

services:
  infra:
    environments:
      local:
        scope: repository
        bind: {tier: local}
        envFiles:
          - .env.template
          - .env
        envPassthrough:
          - COMPOSE_PROJECT_NAME
        command: |
          set -eu
          LOG_PID=""
          cleanup() {
            if [ -n "$LOG_PID" ]; then kill "$LOG_PID" 2>/dev/null || true; fi
            docker compose stop db redis minio tinybird >/dev/null 2>&1 || true
          }
          trap cleanup INT TERM
          docker compose up -d --wait db redis minio
          i=1
          while [ "$i" -le 5 ]; do
            if docker compose up --no-deps minio-setup; then break; fi
            if [ "$i" -eq 5 ]; then exit 1; fi
            sleep 2
            i=$((i + 1))
          done
          docker compose up -d tinybird
          docker compose logs -f --tail 50 db redis minio tinybird &
          LOG_PID=$!
          wait "$LOG_PID" || true
        ports:
          postgres: 5432
          redis: 6379
          minio: 9000
          minioConsole: 9001
          tinybird: 7181
          tinybirdAdmin: 7182
        stopSignal: SIGINT
        stopTimeout: 30s
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            hint: Start the Docker daemon before running infra=local.
        ready:
          interpolate: false
          command: |
            docker compose exec -T db pg_isready -q -U "${POLAR_POSTGRES_USER:-polar}" -d "${POLAR_POSTGRES_DATABASE:-polar}" &&
            docker compose exec -T redis redis-cli ping | grep -q PONG &&
            curl -fsS "http://127.0.0.1:${MINIO_API_PORT:-9000}/minio/health/live" >/dev/null &&
            curl -fsS "http://127.0.0.1:${TINYBIRD_PORT:-7181}/tokens" | grep -q admin_token
          envFrom: infra
          interval: 2s
          timeout: 180s
        verify:
          services:
            interpolate: false
            command: |
              docker compose exec -T db pg_isready -q -U "${POLAR_POSTGRES_USER:-polar}" -d "${POLAR_POSTGRES_DATABASE:-polar}" &&
              docker compose exec -T redis redis-cli ping | grep -q PONG &&
              curl -fsS "http://127.0.0.1:${MINIO_API_PORT:-9000}/minio/health/live" >/dev/null &&
              curl -fsS "http://127.0.0.1:${TINYBIRD_PORT:-7181}/tokens" | grep -q admin_token
            envFrom: infra
            timeout: 15s

  monitoring:
    environments:
      local:
        scope: repository
        bind: {tier: local}
        envFiles:
          - .env.template
          - .env
        envPassthrough:
          - COMPOSE_PROJECT_NAME
        command: docker compose --profile monitoring up prometheus grafana
        ports:
          prometheus: 9090
          grafana: 3001
        exports:
          prometheusWriteUrl: "http://127.0.0.1:9090/api/v1/write"
          grafanaUrl: "http://127.0.0.1:3001"
        stopSignal: SIGINT
        stopTimeout: 20s
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            hint: Start the Docker daemon before running monitoring=local.
        ready:
          interpolate: false
          command: |
            curl -fsS "http://127.0.0.1:${PROMETHEUS_PORT:-9090}/-/ready" >/dev/null &&
            curl -fsS "http://127.0.0.1:${GRAFANA_PORT:-3001}/api/health" | grep -q '"ok"'
          envFrom: monitoring
          interval: 2s
          timeout: 120s
        verify:
          grafana:
            http: "http://127.0.0.1:3001/api/health"
            json:
              database: ok
          prometheus:
            http: "http://127.0.0.1:9090/-/ready"

  localstack:
    environments:
      local:
        scope: repository
        bind: {tier: local}
        envFiles:
          - .env.template
          - .env
        envPassthrough:
          - COMPOSE_PROJECT_NAME
        command: docker compose --profile sqs up localstack
        ports:
          sqs: 4566
        exports:
          endpointUrl: "http://127.0.0.1:4566"
        stopSignal: SIGINT
        stopTimeout: 20s
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            hint: Start the Docker daemon before running localstack=local.
        ready:
          http: "http://127.0.0.1:4566/_localstack/health"
          timeout: 90s
        verify:
          health:
            http: "http://127.0.0.1:4566/_localstack/health"
            json:
              services:
                "$exists": true

  oidc:
    environments:
      local:
        scope: repository
        bind: {tier: local}
        command: docker run --rm --name polar-mock-oidc -p 8080:8080 ghcr.io/navikt/mock-oauth2-server:2.1.0
        ports:
          http: 8080
        exports:
          issuerUrl: "http://localhost:8080/default"
        stopSignal: SIGINT
        stopTimeout: 15s
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            hint: Start the Docker daemon before running oidc=local.
        ready:
          http: "http://127.0.0.1:8080/default/.well-known/openid-configuration"
          timeout: 60s
        verify:
          discovery:
            http: "http://127.0.0.1:8080/default/.well-known/openid-configuration"
            json:
              issuer: "http://localhost:8080/default"

  api:
    environments:
      local:
        dir: server
        bind: {tier: local}
        dependsOn: [infra]
        prepare: [server-deps, email-renderer, backoffice-assets]
        beforeStart: [db-migrate]
        envFiles:
          - .env.template
          - server/.env
        env:
          AUTHLIB_INSECURE_TRANSPORT: "true"
          POLAR_BASE_URL: "{{ origin }}"
          POLAR_CHECKOUT_BASE_URL: "{{ origin }}/v1/checkout-links/{client_secret}/redirect"
          POLAR_POLAR_API_URL: "{{ origin }}"
          POLAR_FRONTEND_BASE_URL: "{{ services.web?.origin ?? null }}"
          POLAR_CORS_ORIGINS: '["{{ services.web?.origin ?? "http://127.0.0.1:3000" }}", "http://127.0.0.1:3000", "http://localhost:3000", "https://github.com"]'
          POLAR_ALLOWED_HOSTS: '["{{ services.web?.hostname ?? "127.0.0.1" }}:{{ services.web?.port ?? "3000" }}", "127.0.0.1:3000", "localhost:3000"]'
          POLAR_SQS_ENDPOINT_URL: "{{ services.localstack?.exports.endpointUrl ?? null }}"
          POLAR_GRAFANA_CLOUD_PROMETHEUS_WRITE_URL: "{{ services.monitoring?.exports.prometheusWriteUrl ?? null }}"
        route: true
        command: uv run uvicorn polar.app:app --reload --workers 1 --host 127.0.0.1 --port {{ port }}
        prerequisites:
          uv:
            command: command -v uv >/dev/null 2>&1
            hint: Install uv to run the Python backend (https://docs.astral.sh/uv/).
          envFile:
            file: server/.env
            required: false
            hint: Run ./dev/setup-environment to generate server/.env with integration keys.
        ready:
          http: "{{ origin }}/healthz"
          json:
            status: ok
          timeout: 60s
        verify:
          healthz:
            http: "{{ origin }}/healthz"
            json:
              status: ok
      docker:
        bind: {tier: local}
        dependsOn: [infra]
        envFiles:
          - .env.template
          - server/.env
        envPassthrough:
          - COMPOSE_PROJECT_NAME
        env:
          API_PORT: "{{ port }}"
          WEB_PORT: "{{ services.web?.port ?? \"3000\" }}"
        route: true
        command: |
          set -eu
          SLOT="{{ worktree.slot }}"
          APP_REDIS_DB=100
          if [ "$SLOT" != "0" ]; then APP_REDIS_DB="$SLOT"; fi
          export APP_REDIS_DB
          export APP_POSTGRES_DATABASE="polar_dev_${SLOT}"
          export APP_S3_FILES_BUCKET_NAME="polar-s3-${SLOT}"
          export APP_S3_FILES_PUBLIC_BUCKET_NAME="polar-s3-public-${SLOT}"
          export POLAR_INFRA_NETWORK="${COMPOSE_PROJECT_NAME:-polar}_default"
          exec docker compose -p "{{ project }}-app-${SLOT}" -f docker/compose.app.yml up api
        stopSignal: SIGINT
        stopTimeout: 30s
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            hint: Start the Docker daemon before running api=docker.
          envFile:
            file: server/.env
            required: true
            hint: docker/compose.app.yml requires server/.env; run ./dev/setup-environment first.
        ready:
          http: "{{ origin }}/healthz"
          json:
            status: ok
          timeout: 300s
        verify:
          healthz:
            http: "{{ origin }}/healthz"
            json:
              status: ok
      sandbox:
        bind: {tier: sandbox}
        url: https://sandbox-api.polar.sh
      production:
        bind: {tier: production}
        url: https://api.polar.sh

  worker:
    environments:
      local:
        dir: server
        bind: {tier: local}
        dependsOn: [infra]
        prepare: [server-deps, email-renderer]
        beforeStart: [db-migrate]
        envFiles:
          - .env.template
          - server/.env
        env:
          dramatiq_prom_host: 127.0.0.1
          dramatiq_prom_port: "{{ ports.health }}"
          POLAR_SQS_ENDPOINT_URL: "{{ services.localstack?.exports.endpointUrl ?? null }}"
          POLAR_GRAFANA_CLOUD_PROMETHEUS_WRITE_URL: "{{ services.monitoring?.exports.prometheusWriteUrl ?? null }}"
        ports:
          health: auto
        command: uv run dramatiq -p 1 -t 1 --queues high_priority medium_priority low_priority tinybird invoices_and_receipts --watch polar -f polar.worker.scheduler:start polar.worker.run
        prerequisites:
          uv:
            command: command -v uv >/dev/null 2>&1
            hint: Install uv to run the background worker.
        ready:
          http: "http://127.0.0.1:{{ ports.health }}/"
          json:
            status: ok
          timeout: 60s
        verify:
          health:
            http: "http://127.0.0.1:{{ ports.health }}/"
            json:
              status: ok
      docker:
        bind: {tier: local}
        dependsOn: [infra, api]
        compatibleWith:
          api: [docker]
        envFiles:
          - .env.template
          - server/.env
        envPassthrough:
          - COMPOSE_PROJECT_NAME
        command: |
          set -eu
          SLOT="{{ worktree.slot }}"
          APP_REDIS_DB=100
          if [ "$SLOT" != "0" ]; then APP_REDIS_DB="$SLOT"; fi
          export APP_REDIS_DB
          export APP_POSTGRES_DATABASE="polar_dev_${SLOT}"
          export APP_S3_FILES_BUCKET_NAME="polar-s3-${SLOT}"
          export APP_S3_FILES_PUBLIC_BUCKET_NAME="polar-s3-public-${SLOT}"
          export POLAR_INFRA_NETWORK="${COMPOSE_PROJECT_NAME:-polar}_default"
          exec docker compose -p "{{ project }}-app-${SLOT}" -f docker/compose.app.yml up worker
        stopSignal: SIGINT
        stopTimeout: 30s
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            hint: Start the Docker daemon before running worker=docker.
          envFile:
            file: server/.env
            required: true
            hint: docker/compose.app.yml requires server/.env; run ./dev/setup-environment first.

  event-mover:
    environments:
      local:
        dir: server
        bind: {tier: local}
        dependsOn: [infra]
        prepare: [server-deps, email-renderer]
        beforeStart: [db-migrate]
        envFiles:
          - .env.template
          - server/.env
        env:
          dramatiq_prom_host: 127.0.0.1
          dramatiq_prom_port: "{{ ports.health }}"
          POLAR_GRAFANA_CLOUD_PROMETHEUS_WRITE_URL: "{{ services.monitoring?.exports.prometheusWriteUrl ?? null }}"
        ports:
          health: auto
        command: uv run --package event-mover python -m event_mover
        prerequisites:
          uv:
            command: command -v uv >/dev/null 2>&1
            hint: Install uv to run event-mover.
        ready:
          http: "http://127.0.0.1:{{ ports.health }}/"
          json:
            status: ok
          timeout: 60s
        verify:
          health:
            http: "http://127.0.0.1:{{ ports.health }}/"
            json:
              status: ok

  web:
    environments:
      local:
        dir: clients/apps/web
        bind: {tier: null}
        prepare: [clients-deps, clients-packages]
        envFiles:
          - .env.template
          - clients/apps/web/.env.local
        env:
          NEXT_PUBLIC_API_URL: "{{ services.api.origin }}"
          NEXT_PUBLIC_FRONTEND_BASE_URL: "{{ origin }}"
          NEXT_PUBLIC_BACKOFFICE_URL: "{{ services.api.origin }}/backoffice"
          NEXT_PUBLIC_ENVIRONMENT: "{{ contexts.tier.name }}"
        route: true
        command: pnpm dev --port {{ port }}
        prerequisites:
          pnpm:
            command: command -v pnpm >/dev/null 2>&1
            hint: Install pnpm (clients/package.json pins pnpm@12.25.1).
        ready:
          http: "{{ origin }}/"
          timeout: 120s
        verify:
          home:
            http: "{{ origin }}/"
            status: 200
      docker:
        bind: {tier: local}
        dependsOn: [api]
        compatibleWith:
          api: [docker]
        envFiles:
          - .env.template
          - server/.env
        envPassthrough:
          - COMPOSE_PROJECT_NAME
        env:
          API_PORT: "{{ services.api.port }}"
          WEB_PORT: "{{ port }}"
        route: true
        command: |
          set -eu
          SLOT="{{ worktree.slot }}"
          APP_REDIS_DB=100
          if [ "$SLOT" != "0" ]; then APP_REDIS_DB="$SLOT"; fi
          export APP_REDIS_DB
          export APP_POSTGRES_DATABASE="polar_dev_${SLOT}"
          export APP_S3_FILES_BUCKET_NAME="polar-s3-${SLOT}"
          export APP_S3_FILES_PUBLIC_BUCKET_NAME="polar-s3-public-${SLOT}"
          export POLAR_INFRA_NETWORK="${COMPOSE_PROJECT_NAME:-polar}_default"
          exec docker compose -p "{{ project }}-app-${SLOT}" -f docker/compose.app.yml up web
        stopSignal: SIGINT
        stopTimeout: 30s
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            hint: Start the Docker daemon before running web=docker.
          envFile:
            file: server/.env
            required: true
            hint: docker/compose.app.yml requires server/.env; run ./dev/setup-environment first.
        ready:
          http: "{{ origin }}/"
          timeout: 300s
        verify:
          home:
            http: "{{ origin }}/"
            status: 200
      sandbox:
        bind: {tier: sandbox}
        url: https://sandbox.polar.sh
      production:
        bind: {tier: production}
        url: https://polar.sh

  stripe:
    environments:
      local:
        bind: {tier: local}
        compatibleWith:
          api: [local, docker]
        command: |
          set -eu
          EVENT_FLAGS=""
          if stripe listen --help 2>/dev/null | grep -q -- '--all-snapshot'; then
            EVENT_FLAGS="--all-snapshot"
          fi
          exec stripe listen -p polar-sandbox $EVENT_FLAGS \
            --forward-to "{{ services.api.origin }}/v1/integrations/stripe/webhook" \
            --forward-connect-to "{{ services.api.origin }}/v1/integrations/stripe/webhook-connect"
        prerequisites:
          stripe:
            command: command -v stripe >/dev/null 2>&1
            hint: Install the Stripe CLI and link a sandbox profile with `dev stripe`.

  docs:
    environments:
      local:
        dir: docs
        prepare: [docs-deps]
        route: true
        command: pnpm dev --port {{ port }}
        prerequisites:
          pnpm:
            command: command -v pnpm >/dev/null 2>&1
            hint: Install pnpm to run Mintlify docs preview.
        ready:
          http: "{{ origin }}/"
          timeout: 120s

  orbit:
    environments:
      local:
        dir: clients/apps/orbit
        prepare: [clients-deps, clients-packages]
        route: true
        command: pnpm exec next dev --turbopack -p {{ port }}
        prerequisites:
          pnpm:
            command: command -v pnpm >/dev/null 2>&1
            hint: Install pnpm to run the Orbit design-system playground.
        ready:
          http: "{{ origin }}/"
          timeout: 120s

  demo-app:
    environments:
      local:
        dir: clients/apps/demo-app
        prepare: [clients-deps]
        route: true
        command: pnpm exec next dev -p {{ port }}
        prerequisites:
          pnpm:
            command: command -v pnpm >/dev/null 2>&1
            hint: Install pnpm to run the demo Next.js app.
        ready:
          http: "{{ origin }}/"
          timeout: 120s

  mcp:
    environments:
      local:
        dir: clients/apps/mcp
        prepare: [clients-deps]
        route:
          appPort: 8788
        command: pnpm dev
        prerequisites:
          pnpm:
            command: command -v pnpm >/dev/null 2>&1
            hint: Install pnpm to run the MCP Cloudflare dev server.
```
