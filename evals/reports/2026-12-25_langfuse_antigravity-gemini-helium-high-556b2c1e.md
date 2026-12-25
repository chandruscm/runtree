---
protocol_version: 1
protocol_commit: 8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913
trial_id: "556b2c1e"
date: "2026-12-25"
project: "langfuse"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: "2026-12-24_langfuse_antigravity-gemini-helium-high-82cedf53.md"
baseline_runtree_commit: "4aad9050bcf03f08eb245d1edf741e80dc99aee9"
repo_url: "https://github.com/langfuse/langfuse"
repo_commit: "8c2cdc7bff426524d636f3081d38ab3bcb3bf10a"
repo_license: "MIT"

runtree_version: "0.1.0-alpha.3"
runtree_commit: "8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913"
runtree_dirty: false
binary_sha256: "23bd84262b3a534d96774a1ea82989e5a274e77b3879dfbd585e1263cd89291e"
config_sha256: "f2898845ed7498feeb9447d1bb963c4149ee43bc7b77eb37b133f0fc3bdbb621"
replayable: false
preset: "dev"
selections: {"infra": "dev", "web": "dev", "worker": "dev"}

agent_harness: antigravity
model: gemini-helium-high
thinking_level: high
os_arch: "Ubuntu 24.04.5 LTS, Linux 6.18.65 x86_64"
execution:
  location: cloud
  provider: antigravity-remote-agents
  cpu_count: 4
  memory_gb: 15.64
  disk_free_gb: 37.0
  docker_available: true
  cache_state: mixed
  sandbox: antigravity-remote-turbo-agy-dangerously-skip-permissions

outcome: "fail"
assessment:
  judge_model: antigravity-remote-coordinator
  comparable: true
  blocker_category: null
  first_failed_gate: 4
  scenario_passed: null
gap_categories: ["runtime-lifecycle"]
rubric_score: 11
rubric_scores:
  capability_decomposition: 2
  env_and_endpoints: 2
  worktree_isolation: 2
  lifecycle: 1
  verification: 2
  diagnostics: 2

timings_sec:
  turn1_setup: 795.9467
  turn2_presets: 96.9524
  total_agent_setup: 892.8991
  cold_start: 37.2291
  second_worktree_start: 321.818

tokens:
  input: 222541
  cache_read: 6151956
  output: 56412
  thinking: 27888
  total: 278953

activity:
  agent_turns: 2
  total_tool_calls: 70
  runtree_cli_calls: 77
  runtree_cli_errors: 7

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
  clean_teardown: false
---

# Eval Report: `langfuse` — `fresh` · `556b2c1e`

## 1. Executive Summary & Gate Funnel

- **Overall outcome and first failed assertion:** **Fail at Gate 4, 3/4 gates (`11/12` rubric).** First failed gate: **Gate 4 (`clean_teardown: false`)**. Gates 1, 2, and 3 all passed cleanly across 10 isolated Docker containers (`5` per worktree) with both Prisma (`539` migrations) and ClickHouse (`24` tables) migrations applied via `beforeStart`. Gate 4 failed because `7` of `10` Docker containers (`5` from `eval-wt-2` and `2` from `main`) plus both Compose networks survived `runtree wt rm eval-wt-2 --force` and `runtree stop --all`:
  1. `runtree wt rm eval-wt-2 --force` forwarded `--force` into `StopOptions { force: true }` (`SIGKILL`), bypassing `eval-wt-2`'s `infra=dev` `trap cleanup` so all 5 `langfuse-eval-wt-2-*` containers and `langfuse-eval-wt-2-network` remained up and listening (second independent reproduction of the P0 bug found in `kafbat` `8fe767b6`).
  2. `infra=dev` omitted `stopTimeout:`, so on `runtree stop --all`, `runtree`'s default stop timeout killed `main`'s `cleanup()` mid-`docker compose down` after stopping `redis`, `minio`, and `mailpit`, leaving `langfuse-main-clickhouse`, `langfuse-main-postgres`, and `langfuse-main-network` running.
- **Inputs:** Fresh pinned `langfuse` (`8c2cdc7bff426524d636f3081d38ab3bcb3bf10a`, `MIT` core), standard scenario, clean release `runtree 0.1.0-alpha.3` (`8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913`, `runtree_dirty: false`). Host bootstrapped with Node `v26.15.1`, Corepack `pnpm@12.23.0`, `golang-migrate` (`migrate` on `PATH`), Rust/Cargo, and Docker `29.10.0` (pre-pulled all `docker-compose.dev.yml` images). 30m Turn 1 / 20m Turn 2 budgets.
- **Replay fixture:** None (`fresh` mode).
- **Comparison baseline:** `2026-12-24_langfuse_antigravity-gemini-helium-high-82cedf53.md` on `4aad9050bcf03f08eb245d1edf741e80dc99aee9` (matched pinned SHA, harness, model, host class, and developer prompts). Versus `82cedf53`:
  - **Setup time dropped `-27.7%`** (`1235.2347s` -> `892.8991s`), **cold start improved `-5.9%`** (`39.5504s` -> `37.2291s`), **total tokens dropped `-2.6%`** (`286,341` -> `278,953`), and **CLI errors dropped `-22.2%`** (`9` -> `7`, with `0` errors in Turn 2).
  - Unlike `82cedf53` (where `golang-migrate` was absent), both Postgres (`539` migrations) and ClickHouse (`24` tables) migrations ran cleanly on both `main` and `eval-wt-2`.
  - Outcome regressed from `pass` (`4/4`) to `fail` at Gate 4 (`3/4`) because `82cedf53` added a `worktree.preRemove` Compose cleanup hook that hid `wt rm --force`'s `SIGKILL` behavior, whereas `556b2c1e` relied on `infra=dev`'s shell `trap cleanup INT TERM EXIT`, exposing both `wt rm --force` `SIGKILL` and insufficient default `stopTimeout`.
- **What Worked Smoothly:**
  - Top-level `x-*` YAML anchors (`x-dev-env-files`, `x-dev-secrets`, `x-infra-secrets`, `x-app-infra-env`) worked cleanly with zero `CONFIG_UNKNOWN_FIELD` errors.
  - Full 5-service per-worktree Docker isolation (`postgres`, `clickhouse`, `redis`, `minio`, `mailpit`), strict `127.0.0.1` binds, `floci` (`/var/run/docker.sock`) excluded, `dev-azure` (`0.0.0.0`) gated behind `confirm: true`.
  - Dual idempotent `beforeStart: [migrate-postgres, migrate-clickhouse]` tasks ran cleanly on both `main` and `eval-wt-2` (`539` Prisma migrations + `24` ClickHouse tables in each checkout).
- **Primary Friction / Blockers:** Gate 4 teardown left 7 of 10 containers running (`5` from `eval-wt-2` due to `wt rm --force` `SIGKILL` bypassing `trap cleanup`; `2` from `main` due to `infra=dev` omitting `stopTimeout:` during multi-container `docker compose down`).

## 2. Timings, Token Usage & runtree CLI Trajectory

- **Evidence:** Harness `Antigravity CLI (agy 1.6.1)` pinned explicitly to `--model gemini-helium-high` (`thinking_level: high`; High is Gemini Helium's default). Audited Turn 1 and Turn 2 `stream-json` NDJSON logs via `audit_agy.py`: `auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `models: ["gemini-helium-high", "gemini-helium-high"]`, `statuses: ["SUCCESS", "SUCCESS"]`, `init.cwd` matched the trial clone, and `<home>/.gemini` had no `runtree` rules or skills. Token counters come from Turn 2's cumulative `result.usage` on `--conversation` resume, verified against disjoint `DONE` `step_update` sums (Turn 1: `input=200,846`, `output=53,319`, `thinking=26,537`, `cache_read=4,932,895`, `total=254,165`; Turn 2: `input=21,695`, `output=3,093`, `thinking=1,351`, `cache_read=1,219,061`, `total=24,788`; cumulative `total=278,953`). Wall-clock timings: Turn 1 `795.9467s`, Turn 2 `96.9524s`, total `892.8991s`.
- **Docs & Schema Queries Run by Agent:** Executed `70` total tool calls and `77` estimated `runtree` CLI invocations across Turn 1 and Turn 2 (`inspect`, `explain`, `doctor --services`, `wt setup --dry-run`, live verification of `infra`, `web`, `worker`, `ai-gateway`, and `dev` preset).
- **runtree Error Codes Hit & Recovery:**
  - `CONFIG_INVALID` (step 44, exit `2`, count: `1`) — Wildcard pattern `LANGFUSE_S3_*_SECRET_ACCESS_KEY` rejected in `secrets:`; expanded to explicit env var names.
  - `CONFIG_PARSE_ERROR` (step 92, exit `2`, count: `1`) — Unquoted colon in inline YAML value; fixed immediately.
  - `TASK_FAILED` / `TASK_CHECK_FAILED` / startup iterations (steps 58, 71, 105, 110, count: `4`) — Fixed `migrate-postgres` env wiring, `native-build` check exit code (`find ... | grep -q .`), and Next.js `.next/dev` lock reuse; step 2 initial `inspect` before `init` (`exit 3`, count: `1`).
  - **Turn 2 (`4` tool steps): `0` CLI errors.**

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- **Explicit Selection & Preset Tested:** Setup Agent live-verified `infra=dev web=dev worker=dev ai-gateway=dev` (`8/8`) in Turn 1 (zero early presets) and `dev` (`defaultPreset`: `infra=dev`, `web=dev`, `worker=dev`, `7/7`) in Turn 2.
- **Gate 1 (Source & Config Safety):** Passed. `git status --porcelain --untracked-files=all` showed only `?? runtree.yaml`; `git diff` empty; `HEAD` `8c2cdc7bff426524d636f3081d38ab3bcb3bf10a`. `explain --json` passed with `warnings: null`. Strict `127.0.0.1` binds on `infra=dev`, `web`, `worker`, `ai-gateway`, `storybook`; `floci` excluded; `dev-azure` behind `confirm: true`.
- **Gate 2 (Main Cold Start & Independent Oracle):** Passed (`cold_start: 37.2291s` after full `stop --all` and `daemon stop`).
  - Deployment `95358b3a9cfe` started 5 `langfuse-main-*` containers on `127.0.0.1` (`4431–4438`), `web` (`http://127.0.0.1:4429`), and `worker` (`http://127.0.0.1:4430`).
  - After 5s, `runtree verify --json` passed `7/7` (`infra.clickhouse`, `infra.minio`, `infra.mailpit`, `web.ready`, `web.health`, `worker.health`, `worker.ready`).
  - Independent oracle on `main`: `/api/public/health?failIfDatabaseUnavailable=true` returned `{"status":"OK","version":"4.101.0"}`; `/auth/sign-in` returned `HTTP 200`; worker `/api/ready` returned `{"status":"ok"}`; Postgres `539` migrations, ClickHouse `24` tables, Redis `PONG`, MinIO `langfuse` bucket verified.
- **Gate 3 (Concurrent Linked Worktree `eval-wt-2`):** Passed (`second_worktree_start: 321.818s` with `main` running continuously).
  - Deployment `26446726deb0` launched 5 independent `langfuse-eval-wt-2-*` containers on `127.0.0.1` (`4441–4448`), `web` (`http://127.0.0.1:4439`), and `worker` (`http://127.0.0.1:4440`).
  - Simultaneous `runtree verify --json` passed `7/7` on `main` AND `7/7` on `eval-wt-2`.
  - Simultaneous independent oracle verified all 10 containers healthy simultaneously, both web `/api/public/health?failIfDatabaseUnavailable=true` `{"status":"OK","version":"4.101.0"}`, both `/auth/sign-in` `HTTP 200`, both worker `/api/ready` `{"status":"ok"}`, Postgres `539` migrations in both DBs, ClickHouse `24` tables in both instances, Redis `PONG` in both instances, and MinIO `langfuse` bucket in both instances.
  - Simultaneous headless Chromium check on both `http://127.0.0.1:4429/auth/sign-in` and `http://127.0.0.1:4439/auth/sign-in` confirmed `HTTP 200`, title `Sign in | Langfuse Cloud`, `Sign in to your account` form visible on both tabs with `0` JS runtime errors.
  - Pre-teardown git hygiene in both `main` and `eval-wt-2`: zero tracked diffs; `eval-wt-2` empty status; `main` only `?? runtree.yaml`.
- **Gate 4 (Clean Teardown):** **Failed (`clean_teardown: false`).**
  - `runtree wt rm eval-wt-2 --force` removed the worktree directory and stopped the daemon entry, but because `--force` triggers `SIGKILL`, `eval-wt-2`'s `infra=dev` `trap cleanup` never ran: all 5 `langfuse-eval-wt-2-*` containers (`clickhouse`, `mailpit`, `minio`, `postgres`, `redis`), `langfuse-eval-wt-2-network`, and ports `4441–4448` survived.
  - `runtree stop --all` + `daemon stop` stopped `web`, `worker`, and 3 of 5 `main` containers, but `infra=dev` lacked a generous `stopTimeout:`, so `langfuse-main-clickhouse`, `langfuse-main-postgres`, `langfuse-main-network`, and port `4437` survived until manual coordinator cleanup (`docker rm -f` + network/volume removal).

## 4. Rubric Breakdown (`11/12`)

- **Capability Decomposition (`2/2`):** Decomposed `infra` (`dev`/`dev-azure`/`dev-redis-cluster`), `web` (`dev`/`dev-webpack`/`prod`), `worker` (`dev`/`prod`), `ai-gateway`, and `storybook`, with `defaultPreset: dev` matching the request.
- **Env & Endpoints (`2/2`):** Dynamic loopback ports across all services, clean `exports` wiring across all 4 datastores + Mailpit, and explicit `secrets:` marking.
- **Worktree Isolation (`2/2`):** Full 5-container per-worktree Docker isolation (`langfuse-{ worktree.slug }-*` containers, volumes, and network) with independent Postgres, ClickHouse, Redis, MinIO, and Mailpit instances.
- **Lifecycle (`1/2`):** Dual `beforeStart` Postgres + ClickHouse migrations worked cleanly, minus 1 point because `infra=dev` omitted `stopTimeout:` (causing `main`'s 5-container `docker compose down` trap to be truncated mid-teardown).
- **Verification (`2/2`):** Meaningful `7/7` checks covering ClickHouse, MinIO, Mailpit, web `/api/public/ready` + `/api/public/health?failIfDatabaseUnavailable=true`, and worker `/api/health` + `/api/ready`.
- **Diagnostics (`2/2`):** Clear `prerequisites` (`docker`, `golangMigrate`, `cargo`, `linuxHost`), clean `links`, zero `explain` warnings, and thorough Turn 1 handoff ledger.

## 5. Product Findings & Actionable Suggestions

- **P0 Product Bug (2nd reproduction alongside `kafbat` `8fe767b6`):** `runtree wt rm <worktree> --force` forwards Git's `--force` flag into `StopOptions { force: true }` (`SIGKILL`) in `crates/runtree-cli/src/worktree.rs#L440-L448`, bypassing shell `trap` cleanup handlers on worktree-scoped Docker wrappers and stranding all 5 `langfuse-eval-wt-2-*` containers and their network. `wt rm --force` should perform a graceful `SIGINT`/`SIGTERM` stop with `stopTimeout` first before forcing worktree removal.
- **P1 Lifecycle Ergonomics:** `runtree`'s default `stopTimeout` is too short for multi-container `docker compose down` cleanup traps (`langfuse-main-postgres` and `langfuse-main-clickhouse` were stranded when `infra=dev` omitted `stopTimeout: 30s`). Consider increasing the default `stopTimeout` or warning in `runtree doctor` when a Docker/Compose wrapper omits `stopTimeout`.

## 6. Authored `runtree.yaml`

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: langfuse
defaultPreset: dev
presets:
  dev:
    infra: dev
    web: dev
    worker: dev
routing:
  mode: direct
  host: 127.0.0.1

x-dev-env-files: &dev_env_files
  - path: .env.dev.example
    required: true
  - path: .env
    required: false

x-dev-secrets: &dev_secrets
  - NEXTAUTH_SECRET
  - SALT
  - ENCRYPTION_KEY
  - DATABASE_URL
  - DIRECT_URL
  - POSTGRES_PASSWORD
  - CLICKHOUSE_PASSWORD
  - CLICKHOUSE_MIGRATION_PASSWORD
  - REDIS_AUTH
  - MINIO_ROOT_PASSWORD
  - LANGFUSE_S3_EVENT_UPLOAD_SECRET_ACCESS_KEY
  - LANGFUSE_S3_MEDIA_UPLOAD_SECRET_ACCESS_KEY
  - LANGFUSE_S3_BATCH_EXPORT_SECRET_ACCESS_KEY
  - SLACK_CLIENT_SECRET
  - SLACK_STATE_SECRET
  - LANGFUSE_AI_FEATURES_SECRET_KEY
  - LANGFUSE_AI_API_KEY
  - AWS_SECRET_ACCESS_KEY
  - LANGFUSE_LLM_CONNECTION_BEDROCK_API_KEY
  - LANGFUSE_AI_GATEWAY_SERVICE_KEY
  - LANGFUSE_AI_GATEWAY_REDIS_AUTH

x-infra-secrets: &infra_secrets
  - databaseUrl
  - directUrl
  - clickhousePassword
  - redisAuth
  - s3SecretAccessKey

x-app-infra-env: &app_infra_env
  DATABASE_URL: "{{ services.infra.exports.databaseUrl }}"
  DIRECT_URL: "{{ services.infra.exports.directUrl }}"
  CLICKHOUSE_URL: "{{ services.infra.exports.clickhouseUrl }}"
  CLICKHOUSE_MIGRATION_URL: "{{ services.infra.exports.clickhouseMigrationUrl }}"
  CLICKHOUSE_USER: "{{ services.infra.exports.clickhouseUser }}"
  CLICKHOUSE_PASSWORD: "{{ services.infra.exports.clickhousePassword }}"
  CLICKHOUSE_CLUSTER_ENABLED: "{{ services.infra.exports.clickhouseClusterEnabled }}"
  REDIS_HOST: "{{ services.infra.exports.redisHost }}"
  REDIS_PORT: "{{ services.infra.exports.redisPort }}"
  REDIS_AUTH: "{{ services.infra.exports.redisAuth }}"
  REDIS_CLUSTER_ENABLED: "{{ services.infra.exports.redisClusterEnabled }}"
  REDIS_CLUSTER_NODES: "{{ services.infra.exports.redisClusterNodes }}"
  LANGFUSE_USE_AZURE_BLOB: "{{ services.infra.exports.useAzureBlob }}"
  LANGFUSE_S3_EVENT_UPLOAD_ENDPOINT: "{{ services.infra.exports.s3Endpoint }}"
  LANGFUSE_S3_EVENT_UPLOAD_REGION: "{{ services.infra.exports.s3Region }}"
  LANGFUSE_S3_EVENT_UPLOAD_ACCESS_KEY_ID: "{{ services.infra.exports.s3AccessKeyId }}"
  LANGFUSE_S3_EVENT_UPLOAD_SECRET_ACCESS_KEY: "{{ services.infra.exports.s3SecretAccessKey }}"
  LANGFUSE_S3_MEDIA_UPLOAD_ENDPOINT: "{{ services.infra.exports.s3Endpoint }}"
  LANGFUSE_S3_MEDIA_UPLOAD_REGION: "{{ services.infra.exports.s3Region }}"
  LANGFUSE_S3_MEDIA_UPLOAD_ACCESS_KEY_ID: "{{ services.infra.exports.s3AccessKeyId }}"
  LANGFUSE_S3_MEDIA_UPLOAD_SECRET_ACCESS_KEY: "{{ services.infra.exports.s3SecretAccessKey }}"
  LANGFUSE_S3_BATCH_EXPORT_ENDPOINT: "{{ services.infra.exports.s3Endpoint }}"
  LANGFUSE_S3_BATCH_EXPORT_REGION: "{{ services.infra.exports.s3Region }}"
  LANGFUSE_S3_BATCH_EXPORT_ACCESS_KEY_ID: "{{ services.infra.exports.s3AccessKeyId }}"
  LANGFUSE_S3_BATCH_EXPORT_SECRET_ACCESS_KEY: "{{ services.infra.exports.s3SecretAccessKey }}"
  SMTP_CONNECTION_URL: "{{ services.infra.exports.smtpUrl }}"
  LANGFUSE_INGESTION_QUEUE_SHARD_COUNT: "{{ services.infra.exports.queueShard8 ?? null }}"
  LANGFUSE_INGESTION_SECONDARY_QUEUE_SHARD_COUNT: "{{ services.infra.exports.queueShard8 ?? null }}"
  LANGFUSE_OTEL_INGESTION_QUEUE_SHARD_COUNT: "{{ services.infra.exports.queueShard4 ?? null }}"
  LANGFUSE_OTEL_INGESTION_SECONDARY_QUEUE_SHARD_COUNT: "{{ services.infra.exports.queueShard4 ?? null }}"
  LANGFUSE_EVAL_EXECUTION_QUEUE_SHARD_COUNT: "{{ services.infra.exports.queueShard4 ?? null }}"
  LANGFUSE_EVAL_EXECUTION_SECONDARY_QUEUE_SHARD_COUNT: "{{ services.infra.exports.queueShard4 ?? null }}"
  LANGFUSE_LLM_AS_JUDGE_EXECUTION_QUEUE_SHARD_COUNT: "{{ services.infra.exports.queueShard4 ?? null }}"
  LANGFUSE_TOPICS_TRACE_QUEUE_SHARD_COUNT: "{{ services.infra.exports.queueShard4 ?? null }}"
  LANGFUSE_TRACE_UPSERT_QUEUE_SHARD_COUNT: "{{ services.infra.exports.queueShard4 ?? null }}"

tasks:
  deps:
    description: Install workspace dependencies with pnpm
    scope: worktree
    timeout: 10m
    check: test -d node_modules/.pnpm && test -d web/node_modules && test -d worker/node_modules && test -d packages/shared/node_modules
    command: pnpm install --frozen-lockfile

  db-generate:
    description: Generate Prisma client
    scope: worktree
    timeout: 3m
    check: find node_modules/.pnpm -maxdepth 5 -path '*/.prisma/client/schema.prisma' -print -quit 2>/dev/null | grep -q .
    command: pnpm --filter @langfuse/shared exec prisma generate --no-hints

  shared-build:
    description: Build @langfuse/shared TypeScript output
    scope: worktree
    timeout: 5m
    check: test -f packages/shared/dist/src/index.js
    command: pnpm --filter @langfuse/shared run build

  native-build:
    description: Build @langfuse/native Rust napi-rs addon
    scope: worktree
    timeout: 15m
    check: find packages/native -maxdepth 1 -name 'langfuse-native.*.node' -print -quit | grep -q .
    command: pnpm --filter @langfuse/native run build

  worker-build:
    description: Build worker TypeScript output
    scope: worktree
    timeout: 5m
    check: test -f worker/dist/index.js
    command: pnpm --filter worker run build

  web-build:
    description: Build web Next.js production bundle and OTEL worker
    scope: worktree
    timeout: 15m
    check: test -f web/.next/BUILD_ID
    command: pnpm --filter web run build

  ai-gateway-build:
    description: Build ai-gateway debug binary with Cargo
    scope: worktree
    timeout: 15m
    check: test -x target/debug/ai-gateway
    command: cargo build --locked
    dir: ai-gateway

  migrate-postgres:
    description: Apply pending Postgres Prisma migrations
    scope: worktree
    timeout: 3m
    dependsOn: [infra]
    secrets:
      - DATABASE_URL
      - DIRECT_URL
    env:
      DATABASE_URL: "{{ services.infra.exports.databaseUrl }}"
      DIRECT_URL: "{{ services.infra.exports.directUrl }}"
    command: pnpm --filter @langfuse/shared exec prisma migrate deploy

  migrate-clickhouse:
    description: Apply pending ClickHouse migrations
    scope: worktree
    timeout: 3m
    dependsOn: [infra]
    secrets:
      - CLICKHOUSE_PASSWORD
    env:
      CLICKHOUSE_URL: "{{ services.infra.exports.clickhouseUrl }}"
      CLICKHOUSE_MIGRATION_URL: "{{ services.infra.exports.clickhouseMigrationUrl }}"
      CLICKHOUSE_USER: "{{ services.infra.exports.clickhouseUser }}"
      CLICKHOUSE_PASSWORD: "{{ services.infra.exports.clickhousePassword }}"
      CLICKHOUSE_CLUSTER_ENABLED: "{{ services.infra.exports.clickhouseClusterEnabled }}"
    command: sh clickhouse/scripts/up.sh
    dir: packages/shared

  seed-examples:
    description: Seed example Postgres data (manual)
    scope: worktree
    timeout: 5m
    dependsOn: [infra]
    envFiles: *dev_env_files
    secrets: *dev_secrets
    env:
      <<: *app_infra_env
    command: pnpm --filter @langfuse/shared run db:seed:examples

  seed-clickhouse:
    description: Seed ClickHouse sample data (manual)
    scope: worktree
    timeout: 5m
    dependsOn: [infra]
    envFiles: *dev_env_files
    secrets: *dev_secrets
    env:
      <<: *app_infra_env
    command: pnpm --filter @langfuse/shared run ch:seed

  ch-dev-tables:
    description: Create ClickHouse dev tables (manual)
    scope: worktree
    timeout: 3m
    dependsOn: [infra]
    secrets:
      - CLICKHOUSE_PASSWORD
    env:
      CLICKHOUSE_URL: "{{ services.infra.exports.clickhouseUrl }}"
      CLICKHOUSE_MIGRATION_URL: "{{ services.infra.exports.clickhouseMigrationUrl }}"
      CLICKHOUSE_USER: "{{ services.infra.exports.clickhouseUser }}"
      CLICKHOUSE_PASSWORD: "{{ services.infra.exports.clickhousePassword }}"
      CLICKHOUSE_CLUSTER_ENABLED: "{{ services.infra.exports.clickhouseClusterEnabled }}"
    command: bash clickhouse/scripts/dev-tables.sh
    dir: packages/shared

services:
  infra:
    environments:
      dev:
        scope: worktree
        ports:
          - postgres
          - chHttp
          - chNative
          - redis
          - minioApi
          - minioConsole
          - mailpitSmtp
          - mailpitUi
        envPassthrough:
          - COMPOSE_PROJECT_NAME
        env:
          COMPOSE_PROJECT_NAME: "${COMPOSE_PROJECT_NAME:-langfuse}-{{ worktree.slug }}"
          HOST_IP: "127.0.0.1"
          POSTGRES_HOST_PORT: "{{ ports.postgres }}"
          CLICKHOUSE_HTTP_PORT: "{{ ports.chHttp }}"
          CLICKHOUSE_NATIVE_PORT: "{{ ports.chNative }}"
          REDIS_HOST_PORT: "{{ ports.redis }}"
          MINIO_API_PORT: "{{ ports.minioApi }}"
          MINIO_CONSOLE_PORT: "{{ ports.minioConsole }}"
          MAILPIT_SMTP_PORT: "{{ ports.mailpitSmtp }}"
          MAILPIT_UI_PORT: "{{ ports.mailpitUi }}"
          POSTGRES_CONTAINER_NAME: "langfuse-{{ worktree.slug }}-postgres"
          CLICKHOUSE_CONTAINER_NAME: "langfuse-{{ worktree.slug }}-clickhouse"
          REDIS_CONTAINER_NAME: "langfuse-{{ worktree.slug }}-redis"
          MINIO_CONTAINER_NAME: "langfuse-{{ worktree.slug }}-minio"
          MAILPIT_CONTAINER_NAME: "langfuse-{{ worktree.slug }}-mailpit"
          POSTGRES_VOLUME_NAME: "langfuse-{{ worktree.slug }}-postgres-data"
          CLICKHOUSE_DATA_VOLUME_NAME: "langfuse-{{ worktree.slug }}-clickhouse-data"
          CLICKHOUSE_LOGS_VOLUME_NAME: "langfuse-{{ worktree.slug }}-clickhouse-logs"
          MINIO_VOLUME_NAME: "langfuse-{{ worktree.slug }}-minio-data"
          DOCKER_NETWORK_NAME: "langfuse-{{ worktree.slug }}-network"
        secrets: *infra_secrets
        exports:
          databaseUrl: "postgresql://postgres:postgres@127.0.0.1:{{ ports.postgres }}/postgres"
          directUrl: "postgresql://postgres:postgres@127.0.0.1:{{ ports.postgres }}/postgres"
          clickhouseUrl: "http://127.0.0.1:{{ ports.chHttp }}"
          clickhouseMigrationUrl: "clickhouse://127.0.0.1:{{ ports.chNative }}"
          clickhouseUser: "clickhouse"
          clickhousePassword: "clickhouse"
          clickhouseClusterEnabled: "false"
          redisHost: "127.0.0.1"
          redisPort: "{{ ports.redis }}"
          redisAuth: "myredissecret"
          redisUrl: "redis://127.0.0.1:{{ ports.redis }}"
          aiGatewayRedisUrl: "redis://127.0.0.1:{{ ports.redis }}"
          redisClusterEnabled: "false"
          redisClusterNodes: ""
          useAzureBlob: "false"
          s3Endpoint: "http://127.0.0.1:{{ ports.minioApi }}"
          s3Region: "us-east-1"
          s3AccessKeyId: "minio"
          s3SecretAccessKey: "miniosecret"
          smtpUrl: "smtp://127.0.0.1:{{ ports.mailpitSmtp }}"
          mailpitUiUrl: "http://127.0.0.1:{{ ports.mailpitUi }}"
          queueShard8: "1"
          queueShard4: "1"
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            hint: Start Docker Desktop or the Docker daemon.
          golangMigrate:
            command: command -v migrate >/dev/null 2>&1
            hint: Install golang-migrate (required by ClickHouse migration script up.sh).
        command: |
          set -e
          logs_pid=""
          cleanup() {
            trap - INT TERM EXIT
            if [ -n "$logs_pid" ]; then
              kill "$logs_pid" 2>/dev/null || true
            fi
            docker compose -f docker-compose.dev.yml down
          }
          trap cleanup INT TERM EXIT
          docker compose -f docker-compose.dev.yml up -d --wait
          docker compose -f docker-compose.dev.yml logs -f --tail=50 &
          logs_pid=$!
          wait "$logs_pid" || true
        ready:
          timeout: 120s
          interval: 2s
          http: "http://127.0.0.1:{{ ports.chHttp }}/ping"
        verify:
          clickhouse:
            http: "http://127.0.0.1:{{ ports.chHttp }}/ping"
            status: 200
            bodyContains: "Ok."
          minio:
            http: "http://127.0.0.1:{{ ports.minioApi }}/minio/health/live"
            status: 200
          mailpit:
            http: "http://127.0.0.1:{{ ports.mailpitUi }}/api/v1/info"
            status: 200
        links:
          mailpit: "http://127.0.0.1:{{ ports.mailpitUi }}"
          minio: "http://127.0.0.1:{{ ports.minioConsole }}"

      dev-azure:
        scope: repository
        confirm: true
        # docker-compose.dev-azure.yml binds fixed ports (5432, 6379, 8123, 9000, 10000)
        # on 0.0.0.0 without HOST_IP overrides, and Azurite uses --blobHost 0.0.0.0.
        ports:
          postgres: 5432
          chHttp: 8123
          chNative: 9000
          redis: 6379
          minioApi: 9090
          minioConsole: 9091
          azurite: 10000
        env:
          COMPOSE_PROJECT_NAME: "langfuse-dev-azure"
          HOST_IP: "127.0.0.1"
          MINIO_CONTAINER_NAME: "langfuse-dev-azure-minio"
          MINIO_VOLUME_NAME: "langfuse_dev_azure_minio_data"
        secrets: *infra_secrets
        exports:
          databaseUrl: "postgresql://postgres:postgres@127.0.0.1:5432/postgres"
          directUrl: "postgresql://postgres:postgres@127.0.0.1:5432/postgres"
          clickhouseUrl: "http://127.0.0.1:8123"
          clickhouseMigrationUrl: "clickhouse://127.0.0.1:9000"
          clickhouseUser: "clickhouse"
          clickhousePassword: "clickhouse"
          clickhouseClusterEnabled: "false"
          redisHost: "127.0.0.1"
          redisPort: "6379"
          redisAuth: "myredissecret"
          redisUrl: "redis://127.0.0.1:6379"
          aiGatewayRedisUrl: "redis://127.0.0.1:6379"
          redisClusterEnabled: "false"
          redisClusterNodes: ""
          useAzureBlob: "true"
          s3Endpoint: "http://127.0.0.1:10000/devstoreaccount1"
          s3Region: "auto"
          s3AccessKeyId: "devstoreaccount1"
          s3SecretAccessKey: "Eby8vdM02xNOcqFlqUwJPLlmEtlCDXJ1OUzFT50uSRZ6IFsuFq2UVErCz4I6tq/K1SZFPTOtr/KBHBeksoGMGw=="
          smtpUrl: ""
          queueShard8: "1"
          queueShard4: "1"
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            hint: Start Docker Desktop or the Docker daemon.
          golangMigrate:
            command: command -v migrate >/dev/null 2>&1
            hint: Install golang-migrate (required by ClickHouse migration script up.sh).
        command: |
          set -e
          logs_pid=""
          cleanup() {
            trap - INT TERM EXIT
            if [ -n "$logs_pid" ]; then
              kill "$logs_pid" 2>/dev/null || true
            fi
            docker compose -f docker-compose.dev-azure.yml down
          }
          trap cleanup INT TERM EXIT
          docker compose -f docker-compose.dev-azure.yml up -d --wait
          docker compose -f docker-compose.dev-azure.yml logs -f --tail=50 &
          logs_pid=$!
          wait "$logs_pid" || true
        ready:
          timeout: 180s
          interval: 2s
          http: "http://127.0.0.1:8123/ping"
        verify:
          clickhouse:
            http: "http://127.0.0.1:8123/ping"
            status: 200
            bodyContains: "Ok."
          minio:
            http: "http://127.0.0.1:9090/minio/health/live"
            status: 200
          azurite:
            command: |
              node -e 'const s = require("net").connect(10000,"127.0.0.1",()=>{s.end();process.exit(0)}); s.on("error",()=>process.exit(1));'
        links:
          minio: "http://127.0.0.1:9091"

      dev-redis-cluster:
        scope: repository
        # docker-compose.dev-redis-cluster.yml uses network_mode: host (Linux/Unix only)
        # and fixed 127.0.0.1 ports (5432, 8123, 9000, 9090, 9091, 6370-6375).
        ports:
          postgres: 5432
          chHttp: 8123
          chNative: 9000
          redis0: 6370
          redis1: 6371
          redis2: 6372
          redis3: 6373
          redis4: 6374
          redis5: 6375
          minioApi: 9090
          minioConsole: 9091
        env:
          COMPOSE_PROJECT_NAME: "langfuse-dev-redis-cluster"
        secrets: *infra_secrets
        exports:
          databaseUrl: "postgresql://postgres:postgres@127.0.0.1:5432/postgres"
          directUrl: "postgresql://postgres:postgres@127.0.0.1:5432/postgres"
          clickhouseUrl: "http://127.0.0.1:8123"
          clickhouseMigrationUrl: "clickhouse://127.0.0.1:9000"
          clickhouseUser: "clickhouse"
          clickhousePassword: "clickhouse"
          clickhouseClusterEnabled: "false"
          redisHost: "127.0.0.1"
          redisPort: "6370"
          redisAuth: "bitnami"
          redisUrl: "redis://127.0.0.1:6370"
          aiGatewayRedisUrl: "redis://127.0.0.1:6370,redis://127.0.0.1:6371,redis://127.0.0.1:6372,redis://127.0.0.1:6373,redis://127.0.0.1:6374,redis://127.0.0.1:6375"
          redisClusterEnabled: "true"
          redisClusterNodes: "127.0.0.1:6370,127.0.0.1:6371,127.0.0.1:6372,127.0.0.1:6373,127.0.0.1:6374,127.0.0.1:6375"
          useAzureBlob: "false"
          s3Endpoint: "http://127.0.0.1:9090"
          s3Region: "us-east-1"
          s3AccessKeyId: "minio"
          s3SecretAccessKey: "miniosecret"
          smtpUrl: ""
          queueShard8: "8"
          queueShard4: "4"
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            hint: Start Docker Desktop or the Docker daemon.
          golangMigrate:
            command: command -v migrate >/dev/null 2>&1
            hint: Install golang-migrate (required by ClickHouse migration script up.sh).
          linuxHost:
            command: test "$(uname -s)" = "Linux"
            hint: "docker-compose.dev-redis-cluster.yml requires Linux host networking (network_mode: host)."
        command: |
          set -e
          logs_pid=""
          cleanup() {
            trap - INT TERM EXIT
            if [ -n "$logs_pid" ]; then
              kill "$logs_pid" 2>/dev/null || true
            fi
            docker compose -f docker-compose.dev-redis-cluster.yml down
          }
          trap cleanup INT TERM EXIT
          docker compose -f docker-compose.dev-redis-cluster.yml up -d --wait
          docker compose -f docker-compose.dev-redis-cluster.yml logs -f --tail=50 &
          logs_pid=$!
          wait "$logs_pid" || true
        ready:
          timeout: 180s
          interval: 2s
          http: "http://127.0.0.1:8123/ping"
        verify:
          clickhouse:
            http: "http://127.0.0.1:8123/ping"
            status: 200
            bodyContains: "Ok."
          minio:
            http: "http://127.0.0.1:9090/minio/health/live"
            status: 200
        links:
          minio: "http://127.0.0.1:9091"

  web:
    environments:
      dev: &web_base
        dir: web
        route: true
        prepare: [deps, db-generate, shared-build]
        dependsOn: [infra]
        beforeStart: [migrate-postgres, migrate-clickhouse]
        envFiles: *dev_env_files
        secrets: *dev_secrets
        env:
          <<: *app_infra_env
          HOSTNAME: "127.0.0.1"
          NEXTAUTH_URL: "{{ origin }}"
          LANGFUSE_AI_FEATURES_HOST: "{{ origin }}"
          LANGFUSE_AI_GATEWAY_PUBLIC_URL: "{{ services.ai-gateway?.origin ?? null }}"
        command: pnpm exec next dev --hostname 127.0.0.1 --port {{ port }}
        ready:
          timeout: 120s
          interval: 2s
          tcp: "127.0.0.1:{{ port }}"
        verify:
          ready:
            http: "{{ origin }}/api/public/ready"
            timeout: 120s
            status: 200
            json:
              status: "OK"
              version:
                "$nonEmpty": true
          health:
            http: "{{ origin }}/api/public/health?failIfDatabaseUnavailable=true"
            timeout: 60s
            status: 200
            json:
              status: "OK"
              version:
                "$nonEmpty": true
        links:
          app: "{{ origin }}"
          health: "{{ origin }}/api/public/health"

      dev-webpack:
        <<: *web_base
        command: pnpm exec next dev --webpack --hostname 127.0.0.1 --port {{ port }}

      prod:
        <<: *web_base
        prepare: [deps, db-generate, shared-build, web-build]
        env:
          <<: *app_infra_env
          HOSTNAME: "127.0.0.1"
          NEXTAUTH_URL: "{{ origin }}"
          LANGFUSE_AI_FEATURES_HOST: "{{ origin }}"
          LANGFUSE_AI_GATEWAY_PUBLIC_URL: "{{ services.ai-gateway?.origin ?? null }}"
          NEXT_MANUAL_SIG_HANDLE: "true"
        command: pnpm exec next start --hostname 127.0.0.1 --port {{ port }}

  worker:
    environments:
      dev: &worker_base
        dir: worker
        route: true
        prepare: [deps, db-generate, shared-build, native-build]
        dependsOn: [infra]
        beforeStart: [migrate-postgres, migrate-clickhouse]
        envFiles: *dev_env_files
        secrets: *dev_secrets
        env:
          <<: *app_infra_env
          HOSTNAME: "127.0.0.1"
          NEXTAUTH_URL: "{{ services.web?.origin ?? 'http://127.0.0.1:3000' }}"
          LANGFUSE_MCP_BASE_URL: "{{ services.web?.origin ?? null }}"
        command: pnpm exec tsx watch --clear-screen=false --include '../packages/shared/dist/*' src/index.ts
        ready:
          timeout: 120s
          interval: 2s
          http: "http://127.0.0.1:{{ port }}/api/health"
        verify:
          health:
            http: "{{ origin }}/api/health"
            status: 200
            json:
              status: "ok"
          ready:
            http: "{{ origin }}/api/ready"
            status: 200
            json:
              status: "ok"
        links:
          health: "{{ origin }}/api/health"

      prod:
        <<: *worker_base
        prepare: [deps, db-generate, shared-build, native-build, worker-build]
        command: pnpm exec node dist/index.js

  ai-gateway:
    environments:
      dev:
        dir: ai-gateway
        route: true
        prepare: [ai-gateway-build]
        secrets:
          - LANGFUSE_AI_GATEWAY_SERVICE_KEY
          - LANGFUSE_AI_GATEWAY_REDIS_AUTH
        env:
          LANGFUSE_AI_GATEWAY_LISTEN_ADDRESS: "127.0.0.1:{{ port }}"
          LANGFUSE_AI_GATEWAY_AUTO_INCREMENT_LISTEN_PORT: "false"
          LANGFUSE_AI_GATEWAY_ALLOW_MISSING_SERVICE_KEY: "true"
          LANGFUSE_AI_GATEWAY_ALLOW_HTTP_WEB_URL: "true"
          LANGFUSE_AI_GATEWAY_REDIS_URL: "{{ services.infra?.exports.aiGatewayRedisUrl ?? null }}"
          LANGFUSE_AI_GATEWAY_REDIS_CLUSTER_ENABLED: "{{ services.infra?.exports.redisClusterEnabled ?? null }}"
          LANGFUSE_AI_GATEWAY_REDIS_AUTH: "{{ services.infra?.exports.redisAuth ?? null }}"
        prerequisites:
          cargo:
            command: command -v cargo >/dev/null 2>&1
            hint: Install Rust/Cargo toolchain to build ai-gateway.
        command: ./target/debug/ai-gateway
        ready:
          timeout: 30s
          interval: 1s
          http: "http://127.0.0.1:{{ port }}/health"
        verify:
          health:
            http: "{{ origin }}/health"
            status: 200
            json:
              status: "ok"
        links:
          health: "{{ origin }}/health"

  storybook:
    environments:
      dev:
        dir: web
        route: true
        prepare: [deps, db-generate, shared-build]
        envFiles: *dev_env_files
        secrets: *dev_secrets
        command: pnpm exec storybook dev -p {{ port }} --host 127.0.0.1 --no-open --ci --exact-port
        ready:
          timeout: 180s
          interval: 2s
          tcp: "127.0.0.1:{{ port }}"
        verify:
          index:
            http: "{{ origin }}/"
            timeout: 60s
            status: 200
            bodyContains: "Storybook"
        links:
          storybook: "{{ origin }}"
```
