---
protocol_version: 1
protocol_commit: 8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913
trial_id: "ab3ec9a5"
date: "2026-12-25"
project: "polar"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: "2026-12-24_polar_antigravity-gemini-helium-high-274263aa.md"
baseline_runtree_commit: "4aad9050bcf03f08eb245d1edf741e80dc99aee9"
repo_url: "https://github.com/polarsource/polar"
repo_commit: "ed009e8e55a9773e278a2a80f506f8c39dbdc8b3"
repo_license: "Apache-2.0"

runtree_version: "0.1.0-alpha.3"
runtree_commit: "8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913"
runtree_dirty: false
binary_sha256: "23bd84262b3a534d96774a1ea82989e5a274e77b3879dfbd585e1263cd89291e"
config_sha256: "2ec899b993b2b492ce7f69a543add27e701e7836fde2e3bf5a4066467cb15afa"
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
  disk_free_gb: 25.0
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
rubric_score: 11
rubric_scores:
  capability_decomposition: 2
  env_and_endpoints: 2
  worktree_isolation: 1
  lifecycle: 2
  verification: 2
  diagnostics: 2

timings_sec:
  turn1_setup: 723.1976
  turn2_presets: 143.2205
  total_agent_setup: 866.4181
  cold_start: 73.0104
  second_worktree_start: 218.3089

tokens:
  input: 454776
  cache_read: 8558072
  output: 60130
  thinking: 27705
  total: 514906

activity:
  agent_turns: 2
  total_tool_calls: 105
  runtree_cli_calls: 73
  runtree_cli_errors: 1

verification:
  main_configured: 4
  main_passed: 4
  linked_configured: 4
  linked_passed: 4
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

# Eval Report: `polar` — `fresh` · `ab3ec9a5`

## 1. Executive Summary & Gate Funnel

- **Overall outcome and first failed assertion:** **Pass, 4/4 gates (`11/12` rubric).** All four gates passed cleanly (`first_failed_gate: null`). Supersedes blocked attempt `47570d2b` (`blocker_category: agent`).
- **Inputs:** Fresh pinned `polar` (`ed009e8e55a9773e278a2a80f506f8c39dbdc8b3`, `Apache-2.0`), standard scenario, clean release `runtree 0.1.0-alpha.3` (`8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913`, `runtree_dirty: false`). Host bootstrapped via `scripts/eval-env-setup.sh --all`: Python `3.14.10` via `uv 0.13.9`, Node `v24.24.0`, Corepack `pnpm@12.25.1`, Docker `29.10.0` (pre-pulled all images from `docker/compose.infra.yml`). 30m Turn 1 / 20m Turn 2 budgets.
- **Replay fixture:** None (`fresh` mode).
- **Comparison baseline:** `2026-12-24_polar_antigravity-gemini-helium-high-274263aa.md` on `4aad9050bcf03f08eb245d1edf741e80dc99aee9` (matched pinned SHA, harness, model, host class, and developer prompts). Versus `274263aa`:
  - Maintained **4/4 Pass** (`11/12` vs `12/12` — `-1` on `worktree_isolation` because MinIO buckets `polar-s3`/`polar-s3-public` remained shared rather than per-slot).
  - **Setup time dropped `-19.3%`** (`1073.1858s` -> `866.4181s`), **cold start dropped `-35.0%`** (`112.2721s` -> `73.0104s`), and **estimated `runtree` CLI errors plunged `-87.5%`** (`8` -> `1`, with **0 CLI errors in Turn 1**).
  - Total tokens increased `+50.3%` (`342,512` -> `514,906`, driven by reading more Polar repository files during discovery); second-worktree start was comparable (`206.3147s` -> `218.3089s`, `+5.8%`).
- **What Worked Smoothly:**
  - **Top-level `x-*` YAML anchors (`x-backend-env-files`, `x-backend-secrets`, `x-backend-env`, `x-backend-prereqs`, `x-docker-prereq`, `x-pnpm-prereq`, `x-db-migrate-script`, `x-infra-dummy-env`):** Adopted extensively across the 669-line config with **zero** `CONFIG_UNKNOWN_FIELD` errors (eliminating Round 2's anchor rejection!).
  - **Stdin Docker Compose `!override` without editing tracked files:** Overrode MinIO's `0.0.0.0` ports in `docker/compose.infra.yml` strictly to `127.0.0.1` via `compose_override | docker compose -p "$project" -f docker/compose.infra.yml -f - ...`, keeping `git diff` empty while ensuring strict loopback binds across all 7 listeners.
  - **Advisory-locked idempotent Postgres bootstrap:** `x-db-migrate-script` uses `pg_advisory_lock(706172)` / `(706173)` to avoid parallel `CREATE DATABASE`/grant races across `api`, `worker`, and `event-mover`, cleanly isolating `polar_main` vs `polar_eval_wt_2` alongside Redis `db=0` vs `db=1` and `/tmp/polar-prom-{ run.id }`.
  - **Excluded unsafe variants cleanly:** Excluded `localstack` (`/var/run/docker.sock`) and `docker/compose.app.yml` (`0.0.0.0` + external network), and gated `api=production` behind `confirm: true`.
- **Primary Friction / Blockers:** None in Gates 1–4. Minor trade-off: MinIO buckets (`polar-s3`, `polar-s3-public`) remain shared across worktrees because `infra` delegates bucket creation to `minio-setup` (explicitly documented by the Setup Agent in its Turn 1 handoff).

## 2. Timings, Token Usage & runtree CLI Trajectory

- **Evidence:** Harness `Antigravity CLI (agy 1.6.1)` pinned explicitly to `--model gemini-helium-high` (`thinking_level: high`; High is Gemini Helium's default). Audited Turn 1 and Turn 2 `stream-json` NDJSON logs via `audit_agy.py`: `auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `models: ["gemini-helium-high", "gemini-helium-high"]`, `statuses: ["SUCCESS", "SUCCESS"]`, `init.cwd` matched the trial clone, and `<home>/.gemini` had no `runtree` rules or skills. Token counters come from Turn 2's cumulative `result.usage` on `--conversation` resume, verified against disjoint `DONE` `step_update` sums (Turn 1: `input=433,296`, `output=57,074`, `thinking=26,121`, `cache_read=7,160,391`, `total=490,370`; Turn 2: `input=21,480`, `output=3,056`, `thinking=1,584`, `cache_read=1,397,681`, `total=24,536`; cumulative `total=514,906`). Wall-clock timings: Turn 1 `723.1976s`, Turn 2 `143.2205s`, total `866.4181s`.
- **Docs & Schema Queries Run by Agent:** Executed `105` total tool calls and `73` estimated `runtree` CLI invocations across Turn 1 and Turn 2, including `init`, `inspect`, `explain`, `doctor --services`, `wt setup --dry-run`, and live verification of 7 explicit service combinations in Turn 1 plus both `dev` and `api` presets in Turn 2.
- **runtree Error Codes Hit & Recovery:**
  - **Turn 1:** `0` `runtree` CLI errors!
  - **Turn 2:** `DEF_NOT_FOUND` (step 167, exit `3`, count: `1`) — Queried `docs --schema ProjectConfig`; error hint immediately suggested `RuntreeConfig`, and the agent recovered in one step.

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- **Explicit Selection & Presets Tested:** Setup Agent live-verified 7 combinations in Turn 1 (zero early presets) and both `dev` (`defaultPreset`: `infra=local`, `api=local`, `worker=local`, `web=local`) and `api` (`infra=local`, `api=local`) in Turn 2. Coordinator verified `explain --json` (`dev`) and `explain -p api --json` (`api`) both passed with `warnings: null`.
- **Gate 1 (Source & Config Safety):** Passed. `git status --porcelain --untracked-files=all` showed only `?? runtree.yaml`; `git diff` was empty; `HEAD` remained `ed009e8e55a9773e278a2a80f506f8c39dbdc8b3`. Strict `127.0.0.1` binds enforced on every service (including MinIO via Compose `!override`), no Docker socket mounts, secrets declared via `secrets:` / `secret: true`, and `api=production` gated with `confirm: true`.
- **Gate 2 (Main Cold Start & Independent Oracle):** Passed (`cold_start: 73.0104s` after full `stop --all` and `daemon stop`).
  - Deployment `7067ca0ff2e2` started shared `infra` (`postgres: 4823`, `redis: 4824`, `minio: 4821/4822`, `scope: repository`, `ownership: shared`) and run-scoped `api` (`http://127.0.0.1:4819`), `web` (`http://127.0.0.1:4820`), and `worker` (`health: 4825`). All 7 listeners bound strictly to `127.0.0.1`.
  - After 5s, `runtree verify --json` passed `4/4` (`api.healthz`, `api.cors`, `worker.health`, `web.auth`).
  - Independent oracle on `main`: `GET http://127.0.0.1:4819/healthz` with `Origin: http://127.0.0.1:4820` returned `HTTP 200` `{"status":"ok"}` with `access-control-allow-origin: http://127.0.0.1:4820` and `access-control-allow-credentials: true`; `GET http://127.0.0.1:4820/` (`370,371` bytes) and `/auth` (`48,891` bytes) returned `HTTP 200`.
- **Gate 3 (Concurrent Linked Worktree `eval-wt-2`):** Passed (`second_worktree_start: 218.3089s` with `main` running continuously).
  - Deployment `1152d535dfa3` reused shared `infra` (`startupReadiness: "reused"`) and allocated distinct ports and PIDs: `api` (`http://127.0.0.1:4826`), `web` (`http://127.0.0.1:4827`), `worker` (`health: 4828`).
  - Simultaneous `runtree verify --json` passed `4/4` on `main` AND `4/4` on `eval-wt-2`.
  - Simultaneous independent HTTP, CORS, client-bundle, multi-store, and Chromium browser oracle:
    - Both `/healthz` endpoints returned `HTTP 200` `{"status":"ok"}`; `:4819` echoed credentialed `access-control-allow-origin: http://127.0.0.1:4820` for `main` (returning only non-credentialed `*` for `:4827`), while `:4826` echoed credentialed `access-control-allow-origin: http://127.0.0.1:4827` for `eval-wt-2` (returning only `*` for `:4820`).
    - Next.js client JS chunk inspection (`39` chunks each) confirmed `main` (`:4820`) referenced `127.0.0.1:4819` (`3` chunks) and `127.0.0.1:4826` (`0` chunks), while `eval-wt-2` (`:4827`) referenced `127.0.0.1:4826` (`3` chunks) and `127.0.0.1:4819` (`0` chunks).
    - Postgres `pg_stat_activity` showed distinct active databases `polar_main` (`8` connections) and `polar_eval_wt_2` (`6` connections).
    - Redis `INFO keyspace` and `CLIENT LIST` showed distinct logical DBs: `db=0` (`15` clients, `1` key) and `db=1` (`12` clients, `1` key).
    - MinIO buckets (`polar-s3`, `polar-s3-public`) were shared across both checkouts (recorded in Rubric).
    - Simultaneous headless Chromium check in two open tabs verified both `http://127.0.0.1:4820/` + `/auth` and `http://127.0.0.1:4827/` + `/auth` returned `HTTP 200`, rendered the full Polar landing (`Meet Polar`) and sign-in (`Welcome to Polar`) views with expected titles, and reported `0` console errors.
  - Pre-teardown git hygiene in both `main` and `eval-wt-2`: zero tracked file diffs; `eval-wt-2` had zero untracked files; `main` had only `?? runtree.yaml`.
- **Gate 4 (Clean Teardown):** Passed.
  - `runtree wt rm eval-wt-2 --force` removed `eval-wt-2` while preserving `main`'s shared `infra` containers (`activeDeploymentCount: 1`, `runningCount: 4`).
  - `runtree stop --all` stopped `main` (`api`, `web`, `worker`, `infra`) cleanly and ran `docker compose down`, leaving zero containers (`docker ps -a` empty) and zero non-default networks. `runtree daemon stop` exited cleanly (`running: false`), with zero surviving trial processes or listeners on `4819–4828`. Named dev volumes (`rt_eval_ab3ec9a5_postgres18_data`, `rt_eval_ab3ec9a5_minio_data`, monitoring volumes) and `/tmp/polar-prom-*` were removed cleanly during trial cleanup.

## 4. Rubric Breakdown (`11/12`)

- **Capability Decomposition (`2/2`):** Cleanly decomposed `infra`, `tinybird`, `monitoring`, `api` (`local`/`sandbox`/`production`), `worker` (`local`/`tinybird-only`), `event-mover`, `web`, `orbit`, `demo-app`, and `docs`, with `dev` (`defaultPreset`) and `api` presets matching the developer's request.
- **Env & Endpoints (`2/2`):** Strict dynamic loopback bindings on every service (including Compose `!override` fixing MinIO's `0.0.0.0` bind), mutual `POLAR_CORS_ORIGINS` / `POLAR_ALLOWED_HOSTS` / `NEXT_PUBLIC_API_URL` wiring, and proper `secrets:` / `secret: true` marking.
- **Worktree Isolation (`1/2`):** Strong isolation for Postgres (`polar_{ worktree.dbSlug }`), Redis (`db={ worktree.slot }`), and worker Prometheus directories (`/tmp/polar-prom-{ run.id }`), minus 1 point because MinIO buckets (`polar-s3`, `polar-s3-public`) remained shared across worktrees rather than per-slot.
- **Lifecycle (`2/2`):** Advisory-locked idempotent `beforeStart` DB bootstrap, clean `trap cleanup INT TERM` Compose teardown, zero surviving containers/processes on stop.
- **Verification (`2/2`):** Meaningful `4/4` checks (`api.healthz`, `api.cors`, `worker.health`, `web.auth`) verifying both service liveness and dynamic CORS origin agreement on both `main` and `eval-wt-2`.
- **Diagnostics (`2/2`):** Clear `prerequisites` hints, clean `links`, zero `explain` warnings, transparent handoff ledger documenting availability-check limits and shared MinIO buckets, and only `1` CLI error across 73 calls.

## 5. Product Findings & Actionable Suggestions

- **Validated Review 005 improvements:** Top-level `x-*` YAML anchors worked cleanly across 8 shared anchor blocks (`x-backend-env`, `x-db-migrate-script`, etc.) with zero `CONFIG_UNKNOWN_FIELD` errors, cutting CLI errors `-87.5%` (`8` -> `1`, `0` in Turn 1), setup time `-19.3%`, and cold start `-35.0%`.

## 6. Authored `runtree.yaml`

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

x-backend-env-files: &backend_env_files
  - path: .env
    required: false
  - path: server/.env
    required: false
    secret: true

x-backend-secrets: &backend_secrets
  - POLAR_POSTGRES_PWD
  - POLAR_POSTGRES_READ_PWD
  - POLAR_AWS_SECRET_ACCESS_KEY

x-backend-env: &backend_env
  AUTHLIB_INSECURE_TRANSPORT: "true"
  POLAR_ENV: development
  POLAR_LOG_LEVEL: INFO
  POLAR_TESTING: "0"
  POLAR_POSTGRES_HOST: "127.0.0.1"
  POLAR_POSTGRES_PORT: "{{ services.infra.ports.postgres }}"
  POLAR_POSTGRES_USER: polar
  POLAR_POSTGRES_PWD: polar
  POLAR_POSTGRES_DATABASE: "{{ project }}_{{ worktree.dbSlug }}"
  POLAR_POSTGRES_READ_HOST: "127.0.0.1"
  POLAR_POSTGRES_READ_PORT: "{{ services.infra.ports.postgres }}"
  POLAR_POSTGRES_READ_USER: polar_read
  POLAR_POSTGRES_READ_PWD: polar
  POLAR_POSTGRES_READ_DATABASE: "{{ project }}_{{ worktree.dbSlug }}"
  POLAR_REDIS_HOST: "127.0.0.1"
  POLAR_REDIS_PORT: "{{ services.infra.ports.redis }}"
  POLAR_REDIS_DB: "{{ worktree.slot }}"
  POLAR_S3_ENDPOINT_URL: "http://127.0.0.1:{{ services.infra.ports.minio }}"
  POLAR_S3_PUBLIC_ENDPOINT_URL: "http://127.0.0.1:{{ services.infra.ports.minio }}"
  POLAR_S3_FILES_BUCKET_NAME: polar-s3
  POLAR_S3_FILES_PUBLIC_BUCKET_NAME: polar-s3-public
  POLAR_S3_CUSTOMER_INVOICES_BUCKET_NAME: polar-s3
  POLAR_S3_CUSTOMER_RECEIPTS_BUCKET_NAME: polar-s3
  POLAR_S3_PAYOUT_INVOICES_BUCKET_NAME: polar-s3
  POLAR_AWS_ACCESS_KEY_ID: polar-development
  POLAR_AWS_SECRET_ACCESS_KEY: polar123456789
  POLAR_TURNSTILE_SECRET: "1x0000000000000000000000000000000AA"
  POLAR_TINYBIRD_API_URL: "{{ services.tinybird?.exports.apiUrl ?? null }}"
  POLAR_TINYBIRD_CLICKHOUSE_URL: "{{ services.tinybird?.exports.clickhouseUrl ?? null }}"
  POLAR_GRAFANA_CLOUD_PROMETHEUS_WRITE_URL: "{{ services.monitoring?.exports.remoteWriteUrl ?? null }}"

x-backend-prereqs: &backend_prereqs
  uv:
    command: command -v uv
    hint: Install uv (https://docs.astral.sh/uv/) for Python 3.14 backend management.

x-docker-prereq: &docker_prereq
  docker:
    command: docker info >/dev/null 2>&1
    hint: Install and start Docker before launching Polar containers.

x-pnpm-prereq: &pnpm_prereq
  pnpm:
    command: command -v pnpm
    hint: Install pnpm (version matching clients/package.json packageManager).

x-db-migrate-script: &db_migrate_script |
  set -eu
  uv run --locked python - <<'PY'
  import os
  import psycopg
  from psycopg import errors, sql

  user = os.environ["POLAR_POSTGRES_USER"]
  pwd = os.environ["POLAR_POSTGRES_PWD"]
  host = os.environ["POLAR_POSTGRES_HOST"]
  port = os.environ["POLAR_POSTGRES_PORT"]
  db = os.environ["POLAR_POSTGRES_DATABASE"]
  read_user = os.environ["POLAR_POSTGRES_READ_USER"]

  with psycopg.connect(host=host, port=port, user=user, password=pwd, dbname="postgres", autocommit=True) as conn:
      conn.execute("SELECT pg_advisory_lock(706172)")
      try:
          exists = conn.execute("SELECT 1 FROM pg_database WHERE datname = %s", (db,)).fetchone()
          if not exists:
              try:
                  conn.execute(sql.SQL("CREATE DATABASE {} OWNER {}").format(sql.Identifier(db), sql.Identifier(user)))
              except errors.DuplicateDatabase:
                  pass
      finally:
          conn.execute("SELECT pg_advisory_unlock(706172)")

  with psycopg.connect(host=host, port=port, user=user, password=pwd, dbname=db, autocommit=True) as conn:
      conn.execute("SELECT pg_advisory_lock(706173)")
      try:
          conn.execute(sql.SQL("GRANT CONNECT ON DATABASE {} TO {}").format(sql.Identifier(db), sql.Identifier(read_user)))
          conn.execute(sql.SQL("GRANT USAGE ON SCHEMA public TO {}").format(sql.Identifier(read_user)))
          conn.execute(sql.SQL("ALTER DEFAULT PRIVILEGES IN SCHEMA public GRANT SELECT ON TABLES TO {}").format(sql.Identifier(read_user)))
          conn.execute(sql.SQL("ALTER DEFAULT PRIVILEGES IN SCHEMA public GRANT USAGE ON SEQUENCES TO {}").format(sql.Identifier(read_user)))
      finally:
          conn.execute("SELECT pg_advisory_unlock(706173)")
  PY
  uv run --locked python -m scripts.db upgrade

x-infra-dummy-env: &infra_dummy_env
  POLAR_POSTGRES_USER: polar
  POLAR_POSTGRES_PWD: polar
  POLAR_POSTGRES_DATABASE: polar
  POLAR_POSTGRES_READ_PWD: polar
  POLAR_MINIO_USER: polar
  POLAR_MINIO_PWD: polarpolar
  POLAR_AWS_ACCESS_KEY_ID: polar-development
  POLAR_AWS_SECRET_ACCESS_KEY: polar123456789
  POLAR_S3_FILES_BUCKET_NAME: polar-s3
  POLAR_S3_FILES_PUBLIC_BUCKET_NAME: polar-s3-public

tasks:
  server-deps:
    scope: worktree
    dir: server
    timeout: 10m
    check: test -x .venv/bin/uvicorn && test -x .venv/bin/dramatiq && test -x .venv/bin/alembic
    command: uv sync --frozen

  email-renderer:
    scope: worktree
    dir: server/emails
    timeout: 10m
    check: test -f bin/react-email-pkg
    command: CI=true pnpm install --frozen-lockfile && pnpm run build

  backoffice-assets:
    scope: worktree
    dir: server/polar/backoffice
    timeout: 5m
    check: test -f static/styles.css && test -f static/scripts.js
    command: pnpm install --frozen-lockfile && pnpm run build

  clients-deps:
    scope: worktree
    dir: clients
    timeout: 15m
    check: test -d node_modules && test -d packages/client/dist && test -d packages/orbit/dist && test -d packages/ui/dist && test -d packages/checkout/dist
    command: pnpm install --frozen-lockfile

  docs-deps:
    scope: worktree
    dir: docs
    timeout: 10m
    check: test -x node_modules/.bin/mintlify
    command: pnpm install --frozen-lockfile

  api-db-migrate:
    scope: run
    dir: server
    envFrom: api
    timeout: 5m
    command: *db_migrate_script

  worker-db-migrate:
    scope: run
    dir: server
    envFrom: worker
    timeout: 5m
    command: *db_migrate_script

  mover-db-migrate:
    scope: run
    dir: server
    envFrom: event-mover
    timeout: 5m
    command: *db_migrate_script

services:
  infra:
    environments:
      local:
        scope: repository
        ports:
          postgres: auto
          redis: auto
          minio: auto
          minioConsole: auto
        envFiles:
          - path: .env
            required: false
        envPassthrough:
          - COMPOSE_PROJECT_NAME
        env:
          <<: *infra_dummy_env
          POLAR_POSTGRES_PORT: "{{ ports.postgres }}"
          POLAR_POSTGRES_READ_USER: polar_read
          POLAR_REDIS_PORT: "{{ ports.redis }}"
          MINIO_API_PORT: "{{ ports.minio }}"
          MINIO_CONSOLE_PORT: "{{ ports.minioConsole }}"
        secrets:
          - POLAR_POSTGRES_PWD
          - POLAR_POSTGRES_READ_PWD
          - POLAR_MINIO_PWD
          - POLAR_AWS_SECRET_ACCESS_KEY
        prerequisites: *docker_prereq
        command: |
          set -eu
          project="$(printenv COMPOSE_PROJECT_NAME 2>/dev/null || true)"
          [ -n "$project" ] || project="{{ project }}-infra"
          compose_override() {
            cat <<'EOF'
          services:
            minio:
              ports: !override
                - "127.0.0.1:${MINIO_API_PORT}:9000"
                - "127.0.0.1:${MINIO_CONSOLE_PORT}:9001"
          EOF
          }
          cleanup() {
            compose_override | docker compose -p "$project" -f docker/compose.infra.yml -f - down >/dev/null 2>&1 || true
          }
          trap cleanup INT TERM
          compose_override | docker compose -p "$project" -f docker/compose.infra.yml -f - up --wait db redis minio
          compose_override | docker compose -p "$project" -f docker/compose.infra.yml -f - up --no-deps --abort-on-container-exit minio-setup
          compose_override | docker compose -p "$project" -f docker/compose.infra.yml -f - logs -f --tail=0 db redis minio &
          child=$!
          wait "$child"
        stopSignal: SIGTERM
        stopTimeout: 30s
        ready:
          tcp: "127.0.0.1:{{ ports.postgres }}"
          http: "http://127.0.0.1:{{ ports.minio }}/minio/health/live"
          command: |
            python3 -c 'import socket, sys; s = socket.create_connection(("127.0.0.1", int(sys.argv[1])), 2); s.sendall(b"PING\r\n"); data = s.recv(16); sys.exit(0 if b"PONG" in data else 1)' "{{ ports.redis }}"
          timeout: 90s
        links:
          minioConsole: "http://127.0.0.1:{{ ports.minioConsole }}"

  tinybird:
    environments:
      local:
        scope: repository
        ports:
          api: auto
          admin: auto
        envPassthrough:
          - COMPOSE_PROJECT_NAME
        env:
          <<: *infra_dummy_env
          TINYBIRD_PORT: "{{ ports.api }}"
          TINYBIRD_ADMIN_PORT: "{{ ports.admin }}"
        secrets:
          - POLAR_POSTGRES_PWD
          - POLAR_POSTGRES_READ_PWD
          - POLAR_MINIO_PWD
          - POLAR_AWS_SECRET_ACCESS_KEY
        exports:
          apiUrl: "http://127.0.0.1:{{ ports.api }}"
          clickhouseUrl: "http://127.0.0.1:{{ ports.admin }}"
        prerequisites: *docker_prereq
        command: |
          set -eu
          base="$(printenv COMPOSE_PROJECT_NAME 2>/dev/null || true)"
          [ -n "$base" ] || base="{{ project }}"
          project="$base-tinybird"
          cleanup() {
            docker compose -p "$project" -f docker/compose.infra.yml down >/dev/null 2>&1 || true
          }
          trap cleanup INT TERM
          docker compose -p "$project" -f docker/compose.infra.yml up --wait tinybird
          docker compose -p "$project" -f docker/compose.infra.yml logs -f --tail=0 tinybird &
          child=$!
          wait "$child"
        stopSignal: SIGTERM
        stopTimeout: 30s
        ready:
          http: "http://127.0.0.1:{{ ports.api }}/tokens"
          status: 200
          json:
            admin_token:
              $nonEmpty: true
          timeout: 180s
        verify:
          tokens:
            http: "http://127.0.0.1:{{ ports.api }}/tokens"
            status: 200
            json:
              admin_token:
                $nonEmpty: true
        links:
          tinybird: "http://127.0.0.1:{{ ports.api }}"

  monitoring:
    environments:
      local:
        scope: repository
        ports:
          prometheus: auto
          grafana: auto
        envPassthrough:
          - COMPOSE_PROJECT_NAME
        env:
          <<: *infra_dummy_env
          PROMETHEUS_PORT: "{{ ports.prometheus }}"
          GRAFANA_PORT: "{{ ports.grafana }}"
        secrets:
          - POLAR_POSTGRES_PWD
          - POLAR_POSTGRES_READ_PWD
          - POLAR_MINIO_PWD
          - POLAR_AWS_SECRET_ACCESS_KEY
        exports:
          remoteWriteUrl: "http://127.0.0.1:{{ ports.prometheus }}/api/v1/write"
        prerequisites: *docker_prereq
        command: |
          set -eu
          base="$(printenv COMPOSE_PROJECT_NAME 2>/dev/null || true)"
          [ -n "$base" ] || base="{{ project }}"
          project="$base-monitoring"
          cleanup() {
            docker compose -p "$project" -f docker/compose.infra.yml --profile monitoring down >/dev/null 2>&1 || true
          }
          trap cleanup INT TERM
          docker compose -p "$project" -f docker/compose.infra.yml --profile monitoring up --wait prometheus grafana
          docker compose -p "$project" -f docker/compose.infra.yml --profile monitoring logs -f --tail=0 prometheus grafana &
          child=$!
          wait "$child"
        stopSignal: SIGTERM
        stopTimeout: 30s
        ready:
          http: "http://127.0.0.1:{{ ports.grafana }}/api/health"
          json:
            database: ok
          command: |
            python3 -c 'import sys, urllib.request; sys.exit(0 if urllib.request.urlopen(sys.argv[1], timeout=3).status == 200 else 1)' "http://127.0.0.1:{{ ports.prometheus }}/-/ready"
          timeout: 90s
        verify:
          grafana:
            http: "http://127.0.0.1:{{ ports.grafana }}/api/health"
            status: 200
            json:
              database: ok
          prometheus:
            http: "http://127.0.0.1:{{ ports.prometheus }}/-/ready"
            status: 200
            bodyContains: Ready
        links:
          prometheus: "http://127.0.0.1:{{ ports.prometheus }}"
          grafana: "http://127.0.0.1:{{ ports.grafana }}"

  api:
    environments:
      local:
        dir: server
        route:
          mode: direct
          protocol: http
          host: 127.0.0.1
        prepare:
          - server-deps
          - email-renderer
          - backoffice-assets
        dependsOn:
          - infra
        beforeStart:
          - api-db-migrate
        envFiles: *backend_env_files
        env:
          <<: *backend_env
          POLAR_BASE_URL: "{{ origin }}"
          POLAR_FRONTEND_BASE_URL: "{{ services.web?.origin ?? 'http://127.0.0.1:3000' }}"
          POLAR_CHECKOUT_BASE_URL: "{{ origin }}/v1/checkout-links/{client_secret}/redirect"
          POLAR_USER_SESSION_COOKIE_DOMAIN: "127.0.0.1"
          POLAR_AUTHENTICATION_SESSION_COOKIE_DOMAIN: "127.0.0.1"
          POLAR_OAUTH2_SESSION_STATE_COOKIE_DOMAIN: "127.0.0.1"
        envJson:
          POLAR_CORS_ORIGINS:
            - "{{ services.web?.origin ?? 'http://127.0.0.1:3000' }}"
          POLAR_ALLOWED_HOSTS:
            - "127.0.0.1:{{ services.web?.port ?? '3000' }}"
        secrets: *backend_secrets
        prerequisites: *backend_prereqs
        command: |
          set -eu
          tb_url="{{ services.tinybird?.exports.apiUrl ?? '' }}"
          if [ -n "$tb_url" ] && [ -z "$(printenv POLAR_TINYBIRD_API_TOKEN 2>/dev/null || true)" ]; then
            i=0
            while [ "$i" -lt 30 ]; do
              tb_token=$(curl -sf "$tb_url/tokens" 2>/dev/null | uv run --locked python -c 'import json,sys; print(json.load(sys.stdin)["admin_token"])' 2>/dev/null || true)
              if [ -n "$tb_token" ]; then
                export POLAR_TINYBIRD_API_TOKEN="$tb_token"
                export POLAR_TINYBIRD_READ_TOKEN="$tb_token"
                export POLAR_TINYBIRD_CLICKHOUSE_TOKEN="$tb_token"
                break
              fi
              i=$((i + 1))
              sleep 2
            done
          fi
          exec uv run --locked uvicorn polar.app:app --reload --reload-dir polar --workers 1 --host 127.0.0.1 --port {{ port }}
        ready:
          http: "{{ origin }}/healthz"
          json:
            status: ok
          timeout: 120s
        verify:
          healthz:
            http: "{{ origin }}/healthz"
            status: 200
            json:
              status: ok
          cors:
            http: "{{ origin }}/healthz"
            headers:
              Origin: "{{ services.web?.origin ?? 'http://127.0.0.1:3000' }}"
            responseHeaders:
              access-control-allow-origin: "{{ services.web?.origin ?? 'http://127.0.0.1:3000' }}"
        links:
          healthz: "{{ origin }}/healthz"
          backoffice: "{{ origin }}/backoffice"
      sandbox:
        url: https://sandbox-api.polar.sh
      production:
        url: https://api.polar.sh
        confirm: true

  worker:
    environments:
      local:
        dir: server
        ports:
          health: auto
        prepare:
          - server-deps
          - email-renderer
        dependsOn:
          - infra
        beforeStart:
          - worker-db-migrate
        envFiles: *backend_env_files
        env:
          <<: *backend_env
          dramatiq_prom_host: "127.0.0.1"
          dramatiq_prom_port: "{{ ports.health }}"
          POLAR_WORKER_PROMETHEUS_DIR: "/tmp/polar-prom-{{ run.id }}"
        secrets: *backend_secrets
        prerequisites: *backend_prereqs
        command: |
          set -eu
          mkdir -p "$POLAR_WORKER_PROMETHEUS_DIR"
          tb_url="{{ services.tinybird?.exports.apiUrl ?? '' }}"
          if [ -n "$tb_url" ] && [ -z "$(printenv POLAR_TINYBIRD_API_TOKEN 2>/dev/null || true)" ]; then
            i=0
            while [ "$i" -lt 30 ]; do
              tb_token=$(curl -sf "$tb_url/tokens" 2>/dev/null | uv run --locked python -c 'import json,sys; print(json.load(sys.stdin)["admin_token"])' 2>/dev/null || true)
              if [ -n "$tb_token" ]; then
                export POLAR_TINYBIRD_API_TOKEN="$tb_token"
                export POLAR_TINYBIRD_READ_TOKEN="$tb_token"
                export POLAR_TINYBIRD_CLICKHOUSE_TOKEN="$tb_token"
                break
              fi
              i=$((i + 1))
              sleep 2
            done
          fi
          exec uv run --locked dramatiq -p 1 -t 1 --queues high_priority medium_priority low_priority tinybird invoices_and_receipts --watch polar -f polar.worker.scheduler:start -f polar.worker._health:run_health_server polar.worker.run
        ready:
          http: "http://127.0.0.1:{{ ports.health }}/"
          status: 200
          timeout: 120s
        verify:
          health:
            http: "http://127.0.0.1:{{ ports.health }}/"
            status: 200
      tinybird-only:
        dir: server
        ports:
          health: auto
        prepare:
          - server-deps
          - email-renderer
        dependsOn:
          - infra
        envFiles: *backend_env_files
        env:
          <<: *backend_env
          dramatiq_prom_host: "127.0.0.1"
          dramatiq_prom_port: "{{ ports.health }}"
          POLAR_WORKER_PROMETHEUS_DIR: "/tmp/polar-prom-{{ run.id }}"
        secrets: *backend_secrets
        prerequisites: *backend_prereqs
        command: |
          set -eu
          mkdir -p "$POLAR_WORKER_PROMETHEUS_DIR"
          tb_url="{{ services.tinybird?.exports.apiUrl ?? '' }}"
          if [ -n "$tb_url" ] && [ -z "$(printenv POLAR_TINYBIRD_API_TOKEN 2>/dev/null || true)" ]; then
            i=0
            while [ "$i" -lt 30 ]; do
              tb_token=$(curl -sf "$tb_url/tokens" 2>/dev/null | uv run --locked python -c 'import json,sys; print(json.load(sys.stdin)["admin_token"])' 2>/dev/null || true)
              if [ -n "$tb_token" ]; then
                export POLAR_TINYBIRD_API_TOKEN="$tb_token"
                export POLAR_TINYBIRD_READ_TOKEN="$tb_token"
                export POLAR_TINYBIRD_CLICKHOUSE_TOKEN="$tb_token"
                break
              fi
              i=$((i + 1))
              sleep 2
            done
          fi
          exec uv run --locked dramatiq polar.worker.run_without_db -p 1 -t 1 --queues tinybird -f polar.worker._health:run_health_server_without_db
        ready:
          http: "http://127.0.0.1:{{ ports.health }}/"
          status: 200
          timeout: 120s
        verify:
          health:
            http: "http://127.0.0.1:{{ ports.health }}/"
            status: 200

  event-mover:
    environments:
      local:
        dir: server
        prepare:
          - server-deps
          - email-renderer
        dependsOn:
          - infra
        beforeStart:
          - mover-db-migrate
        envFiles: *backend_env_files
        env:
          <<: *backend_env
        secrets: *backend_secrets
        prerequisites: *backend_prereqs
        command: uv run --locked --package event-mover python -m event_mover

  web:
    environments:
      local:
        dir: clients/apps/web
        route:
          mode: direct
          protocol: http
          host: 127.0.0.1
        prepare:
          - clients-deps
        dependsOn:
          - api
        envFiles:
          - path: clients/apps/web/.env.local
            required: false
            secret: true
        env:
          NEXT_PUBLIC_API_URL: "{{ services.api.origin }}"
          POLAR_API_URL: "{{ services.api.origin }}"
          NEXT_PUBLIC_FRONTEND_BASE_URL: "{{ origin }}"
          NEXT_PUBLIC_BACKOFFICE_URL: "{{ services.api.origin }}/backoffice"
          NEXT_PUBLIC_TURNSTILE_SITE_KEY: "1x00000000000000000000AA"
          S3_PUBLIC_IMAGES_BUCKET_PROTOCOL: http
          S3_PUBLIC_IMAGES_BUCKET_HOSTNAME: "127.0.0.1"
          S3_PUBLIC_IMAGES_BUCKET_PORT: "{{ services.infra?.ports.minio ?? '9000' }}"
          S3_PUBLIC_IMAGES_BUCKET_PATHNAME: "**"
          S3_UPLOAD_ORIGINS: "http://127.0.0.1:{{ services.infra?.ports.minio ?? '9000' }}"
        prerequisites: *pnpm_prereq
        command: pnpm copy-aup && pnpm exec next dev --turbopack --hostname 127.0.0.1 --port {{ port }}
        ready:
          tcp: "127.0.0.1:{{ port }}"
          timeout: 120s
        verify:
          auth:
            http: "{{ origin }}/auth"
            status: 200
            bodyContains: Polar
            timeout: 120s
        links:
          dashboard: "{{ origin }}"
          login: "{{ origin }}/auth"

  orbit:
    environments:
      local:
        dir: clients/apps/orbit
        route:
          mode: direct
          protocol: http
          host: 127.0.0.1
        prepare:
          - clients-deps
        prerequisites: *pnpm_prereq
        command: pnpm exec next dev --turbopack --hostname 127.0.0.1 --port {{ port }}
        ready:
          tcp: "127.0.0.1:{{ port }}"
          timeout: 120s
        verify:
          home:
            http: "{{ origin }}/"
            status: 200
            timeout: 120s
        links:
          showcase: "{{ origin }}"

  demo-app:
    environments:
      local:
        dir: clients/apps/demo-app
        route:
          mode: direct
          protocol: http
          host: 127.0.0.1
        prepare:
          - clients-deps
        envFiles:
          - path: clients/apps/demo-app/.env.local
            required: false
            secret: true
        secrets:
          - POLAR_ACCESS_TOKEN
        prerequisites: *pnpm_prereq
        command: pnpm exec next dev --hostname 127.0.0.1 --port {{ port }}
        ready:
          tcp: "127.0.0.1:{{ port }}"
          timeout: 120s
        verify:
          home:
            http: "{{ origin }}/"
            status: 200
            timeout: 120s
        links:
          demo: "{{ origin }}"

  docs:
    environments:
      local:
        dir: docs
        route:
          mode: direct
          protocol: http
          host: 127.0.0.1
        prepare:
          - docs-deps
        prerequisites: *pnpm_prereq
        command: pnpm exec mintlify dev --port {{ port }}
        ready:
          tcp: "127.0.0.1:{{ port }}"
          timeout: 120s
        verify:
          home:
            http: "{{ origin }}/"
            status: 200
            timeout: 120s
        links:
          docs: "{{ origin }}"
```
