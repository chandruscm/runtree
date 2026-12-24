---
protocol_version: 1
protocol_commit: 4aad9050bcf03f08eb245d1edf741e80dc99aee9
trial_id: "82cedf53"
date: "2026-12-24"
project: "langfuse"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: null
baseline_runtree_commit: null
repo_url: "https://github.com/langfuse/langfuse"
repo_commit: "8c2cdc7bff426524d636f3081d38ab3bcb3bf10a"
repo_license: "MIT"

runtree_version: "0.1.0-alpha.3"
runtree_commit: "4aad9050bcf03f08eb245d1edf741e80dc99aee9"
runtree_dirty: false
binary_sha256: "b675c530b936d4ebd6e01128e507ca3e35c7b6ceaf54b427b2cde6b0659fd208"
config_sha256: "b4768dee395f70f0e15bd1b1bb1a61daf590b780d80a2dcf7fcabe6eb004ef64"
replayable: false
preset: "dev"
selections: {"infra": "local", "web": "local", "worker": "local"}

agent_harness: antigravity
model: gemini-helium-high
thinking_level: high
os_arch: "Ubuntu 24.04.5 LTS, Linux 6.18.65 x86_64"
execution:
  location: cloud
  provider: antigravity-remote-agents
  cpu_count: 4
  memory_gb: 15.64
  disk_free_gb: 54.0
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
rubric_score: 11
rubric_scores:
  capability_decomposition: 2
  env_and_endpoints: 2
  worktree_isolation: 2
  lifecycle: 1
  verification: 2
  diagnostics: 2

timings_sec:
  turn1_setup: 1172.2269
  turn2_presets: 63.0078
  total_agent_setup: 1235.2347
  cold_start: 39.5504
  second_worktree_start: 286.4826

tokens:
  input: 228948
  cache_read: 6384408
  output: 57393
  thinking: 27188
  total: 286341

activity:
  agent_turns: 2
  total_tool_calls: 69
  runtree_cli_calls: 88
  runtree_cli_errors: 9

verification:
  main_configured: 8
  main_passed: 8
  linked_configured: 8
  linked_passed: 8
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

# Eval Report: `langfuse` — `fresh` · `82cedf53`

## 1. Executive Summary & Gate Funnel

- **Overall outcome and first failed assertion:** **Pass, 4/4 gates (`11/12` rubric).** First failed gate: **None.** Gate 1 passed (`?? runtree.yaml` only, strictly `127.0.0.1` dynamic port binds across all services, per-worktree container/volume/network naming, and socket-mounting `worker-tests` profile gated behind `confirm: true` and omitted from `dev`). Gate 2 cold-started cleanly (`39.5504s`, `8/8` `verify`, `/api/public/health?failIfDatabaseUnavailable=true` `{"status":"OK","version":"4.101.0"}`, `/auth/sign-in` `200`, worker `/api/ready` `{"status":"ok"}`, Postgres `539` Prisma migrations, ClickHouse `1`, Redis `PONG`, MinIO `langfuse` bucket). Gate 3 ran `main` (`:4428`/`:4429`) and `eval-wt-2` (`:4438`/`:4439`) concurrently (`286.4826s`, `8/8` `verify` on both) with full per-worktree Docker datastore isolation (10 independent containers across two separate networks and 8 separate named volumes) plus simultaneous Chromium `/auth/sign-in` rendering. Gate 4 cleaned `eval-wt-2` automatically via `worktree.preRemove` and tore down `main`'s Compose stack cleanly with zero leftovers.
- **Inputs:** Fresh pinned `langfuse` (`8c2cdc7bff426524d636f3081d38ab3bcb3bf10a`, `MIT` core), standard scenario, clean release `runtree 0.1.0-alpha.3` (`4aad9050bcf03f08eb245d1edf741e80dc99aee9`, `runtree_dirty: false`). Phase 0 switched global `mise` Node to `v26.15.1` (matching `.nvmrc` / `package.json`), activated `pnpm@12.23.0` via Corepack, and pre-pulled `postgres:17`, `clickhouse/clickhouse-server:26.8.36.3` (plus matrix tags), `redis:7.2.4`, `cgr.dev/chainguard/minio`, `axllent/mailpit:v1.34.1`, `floci/floci:2.6.0-compat`, and `mcr.microsoft.com/azure-storage/azurite`. 30m Turn 1 / 20m Turn 2 budgets.
- **Replay fixture:** None (`fresh` mode).
- **Comparison baseline:** None (`baseline_report: null`; earlier pilot `lf01` used dirty `077da94` and Codex CLI under draft protocol 1 and is incomparable).
- **What Worked Smoothly:** Parameterized every container name, volume name, network name, and host port in `docker-compose.dev.yml` per worktree (`scope: worktree`), kept `worker-tests` (`floci` mounting `/var/run/docker.sock`) off and behind `confirm: true`, verified `web`, `worker`, `ai-gateway` (Rust), and `storybook` live in Turn 1, and hooked `worktree.preRemove` to cleanly remove linked worktree Compose volumes/networks.
- **Primary Friction / Blockers:** `golang-migrate` (`migrate` CLI) was not preinstalled on the host, so the agent marked it `required: false` and kept `migrate-clickhouse` out of `afterReady` (causing `worker` background logs to note missing `dataset_run_items_rmt` while remaining healthy on `/api/ready`). Also `infra=local` overrode `COMPOSE_PROJECT_NAME` to `{{ project }}_{{ worktree.dbSlug }}` instead of incorporating caller `COMPOSE_PROJECT_NAME`, and `main`'s Compose stack required explicit `docker compose down -v` after `runtree stop --all`.

## 2. Timings, Token Usage & runtree CLI Trajectory

- **Evidence:** Harness `Antigravity CLI (agy 1.6.1)` pinned explicitly to `--model gemini-helium-high` (`thinking_level: high`). Audited Turn 1 and Turn 2 `stream-json` NDJSON logs via `audit_agy.py`: `auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `models: ["gemini-helium-high", "gemini-helium-high"]`, `init.cwd` matched the trial clone, and `<home>/.gemini` had no `runtree` rules or skills. Token counters come from Turn 2's cumulative `result.usage` on `--conversation` resume, verified against disjoint `DONE` `step_update` sums (Turn 1: `input=217,422`, `output=55,662`, `thinking=26,626`, `cache_read=5,732,708`, `total=273,084`; Turn 2: `input=11,526`, `output=1,731`, `thinking=562`, `cache_read=651,700`, `total=13,257`; cumulative `total=286,341`). Wall-clock timings: Turn 1 `1172.2269s`, Turn 2 `63.0078s`, total `1235.2347s`.
- **Docs & Schema Queries Run by Agent:** Consulted `docs --section authoring`, `composition`, `env`, `tasks`, `worktrees`, `verify`, `docs --schema EnvironmentConfig --fields-only`, `docs --schema RuntreeConfig --fields-only`, `init --json`, `inspect`, `explain`, and `start --dry-run` across `88` estimated CLI invocations (`69` total tool calls).
- **runtree Error Codes Hit & Recovery:**
  - `CONFIG_INVALID` (step 43, exit `2`, count: `1`) — Wrote `services.infra.environments.local.links` as an array instead of a keyed map; fixed immediately to map syntax.
  - `TASK_FAILED` (steps 51, 106, count: `2`) — Refined `build-shared` `check:` probe and `build-native` command.
  - `CONFIG_UNKNOWN_FIELD` on `RuntreeConfig` (step 79, exit `2`, count: `1`) — Tried unsupported top-level YAML field; checked `RuntreeConfig` schema and fixed in 1 edit.
  - Prerequisite/readiness iterations during Turn 1 live verification of `web`, `worker`, `ai-gateway`, and `storybook` (steps 62, 88, 104, 109, 123, count: `5`) — handled missing `golang-migrate` gracefully (`required: false`), resolved stale `.next/dev/lock` after restart, and tuned `ai-gateway` build timeout (`15m`).
  - Turn 2 (`8` CLI calls): `0` CLI errors.

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- **Explicit Selection Tested:** Setup Agent live-verified `infra=local web=local worker=local` (`8/8`), `ai-gateway=local`, and `storybook=local` in Turn 1 before adding the preset.
- **Preset Tested:** `dev` (`defaultPreset`: `infra=local`, `web=local`, `worker=local`).
- **Main and linked checks:** Stopped Setup Agent's active run and daemon before Gate 2 (`daemon status --json` confirmed `running: false`).
  - `main` (`id: 349d4e1e1534`): cold-started in `39.5504s`, launching 5 `langfuse-main-*` containers on `127.0.0.1` (`postgres :4436`, `clickhouse :4430/:4431`, `redis :4437`, `minio :4434/:4435`, `mailpit :4432/:4433`), `web` (`http://127.0.0.1:4428`, PID `715176`), and `worker` (`http://127.0.0.1:4429`, PID `715639`). Still running after `5s`; `verify --json` passed `8/8`.
  - `eval-wt-2` (`id: 7f175d2d3b01`): `wt new eval-wt-2` + `start -w eval-wt-2 --compact --json` succeeded in `286.4826s`, launching 5 distinct `langfuse-eval-wt-2-*` containers on `127.0.0.1` (`postgres :4446`, `clickhouse :4440/:4441`, `redis :4447`, `minio :4444/:4445`, `mailpit :4442/:4443`), `web` (`http://127.0.0.1:4438`, PID `731370`), and `worker` (`http://127.0.0.1:4439`, PID `733895`). Both `verify --json` (`main`) and `verify -w eval-wt-2 --json` (`eval-wt-2`) passed `8/8` simultaneously.
  - Simultaneous independent oracle (`independent_oracle_main: true`, `concurrent_second_worktree: true`):
    - `/api/public/health?failIfDatabaseUnavailable=true` returned `HTTP 200` `{"status":"OK","version":"4.101.0"}` on both `:4428` and `:4438`.
    - `/auth/sign-in` returned `HTTP 200` (`11,747` bytes) on both `:4428` and `:4438`.
    - Worker `/api/ready` returned `HTTP 200` `{"status":"ok"}` on both `:4429` and `:4439` (distinct Node PIDs `715639` vs `733895`).
    - Independent datastore checks confirmed physical container + network + volume isolation: `langfuse-main-postgres` and `langfuse-eval-wt-2-postgres` each reported `539` applied `_prisma_migrations`; both ClickHouse instances returned `1`; both Redis instances returned `PONG`; both MinIO instances had `/data/langfuse` ready; 10 containers ran across separate bridge networks (`langfuse_main_network` vs `langfuse_eval_wt_2_network`) and 8 distinct named volumes.
    - Simultaneous Chromium oracle in separate open tabs verified both `http://127.0.0.1:4428/auth/sign-in` and `http://127.0.0.1:4438/auth/sign-in` returned `HTTP 200`, title `Sign in | Langfuse Cloud`, heading `Sign in to your account`, `DEV data region` selector, `Email`/`Password` inputs, and `Sign in` button (only dev-mode `404` for `/icon-dev.svg`; transient `403` logo fetch on `:4438` during initial compilation cleared on subsequent check).
  - Git audits confirmed `HEAD` remained `8c2cdc7bff426524d636f3081d38ab3bcb3bf10a` in both checkouts, `?? runtree.yaml` only in `main`, empty status in `eval-wt-2`, and empty `git diff`.
- **Other workflows:** `ai-gateway=local` and `storybook=local` live-verified by Setup Agent; `infra=worker-tests` and `infra=azure` gated behind `confirm: true`; `infra=redis-cluster` and `web=webpack` declared and schema-validated.
- **Optional scenario and teardown:** Standard scenario. `wt rm eval-wt-2 --force --json` executed `worktree.preRemove`, automatically removing all 5 `langfuse-eval-wt-2-*` containers, all 4 volumes, and `langfuse_eval_wt_2_network`. `stop --all --json` stopped all 5 `langfuse-main-*` containers and `daemon stop --json` stopped cleanly (`running: false`); explicit `docker compose -f docker-compose.dev.yml --profile worker-tests down -v --remove-orphans` removed `main`'s stopped containers, volumes, and network. Post-teardown `ps`, `ss -tulpn`, `docker ps -a`, and `docker volume ls` verified zero surviving trial processes, listeners, containers, networks, or named volumes.
- **Isolation & Sharing Observations:** Complete physical datastore and queue isolation per worktree (`scope: worktree` Compose stack with per-worktree container, volume, and network names plus dynamic loopback ports) ensured zero cross-checkout state sharing.

## 4. Rubric Breakdown (`11/12`)

- **Capability Decomposition (`2/2`):** Modeled `infra` (`local`, `worker-tests` `confirm: true`, `azure` `confirm: true`, `redis-cluster`), `web` (`local`, `webpack`), `worker`, `ai-gateway`, and `storybook`, with `defaultPreset: dev`.
- **Env & Endpoints (`2/2`):** Exported all 8 dynamic loopback backing-store ports from `infra` to `web` and `worker`, wired `NEXTAUTH_URL` / `LANGFUSE_MCP_BASE_URL` / S3 endpoints cleanly, and kept `.env.dev.example` intact.
- **Worktree Isolation (`2/2`):** Per-worktree Compose stacks (distinct container names, volumes, networks, dynamic loopback ports) plus distinct Next.js and Worker PIDs verified simultaneously.
- **Lifecycle (`1/2`):** Good `worktree.preRemove` cleanup and checked `prepare` tasks, but `migrate-clickhouse` was omitted from `afterReady` when `golang-migrate` was absent (leaving `UNKNOWN_TABLE` worker log warnings), `COMPOSE_PROJECT_NAME` overrode caller namespace, and `main`'s Compose resources needed manual `docker compose down -v` on `stop`.
- **Verification (`2/2`):** 8 strong verify checks across ClickHouse, MinIO, Mailpit, Postgres+Redis, web health + auth callback URL, and worker readiness/root.
- **Diagnostics (`2/2`):** Clean error recovery across 9 Turn 1 CLI errors and 0 Turn 2 CLI errors, with clear optional prerequisite hint for `golang-migrate`.

## 5. Actionable Product & Protocol Findings

- **[schema-ergonomics] `links` array-vs-map and top-level YAML extension key errors recur across trials:** `links: expected object, got array` (step 43) mirrors the recurring `prerequisites` array-vs-map mistake seen in other trials, and step 79 again hit `RuntreeConfig` unknown top-level field.
- **[runtime-lifecycle] Worktree-scoped `docker compose up` stacks on `main` leave stopped containers/networks/volumes on `stop`:** While `worktree.preRemove` cleaned `eval-wt-2` cleanly on `wt rm`, `main` has no `afterStop` hook to remove its Compose resources when a developer finishes a session.

## 6. Generated `runtree.yaml` (Verbatim)

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: langfuse

routing:
  mode: direct
  host: 127.0.0.1

presets:
  dev:
    infra: local
    web: local
    worker: local
defaultPreset: dev

worktree:
  copy:
    - .env
  preRemove:
    - >-
      COMPOSE_PROJECT_NAME={{ project }}_{{ worktree.dbSlug }}
      DOCKER_NETWORK_NAME={{ project }}_{{ worktree.dbSlug }}_network
      POSTGRES_CONTAINER_NAME={{ project }}-{{ worktree.slug }}-postgres
      CLICKHOUSE_CONTAINER_NAME={{ project }}-{{ worktree.slug }}-clickhouse
      REDIS_CONTAINER_NAME={{ project }}-{{ worktree.slug }}-redis
      MINIO_CONTAINER_NAME={{ project }}-{{ worktree.slug }}-minio
      MAILPIT_CONTAINER_NAME={{ project }}-{{ worktree.slug }}-mailpit
      FLOCI_CONTAINER_NAME={{ project }}-{{ worktree.slug }}-floci
      POSTGRES_VOLUME_NAME={{ project }}_{{ worktree.dbSlug }}_postgres_data
      CLICKHOUSE_DATA_VOLUME_NAME={{ project }}_{{ worktree.dbSlug }}_clickhouse_data
      CLICKHOUSE_LOGS_VOLUME_NAME={{ project }}_{{ worktree.dbSlug }}_clickhouse_logs
      MINIO_VOLUME_NAME={{ project }}_{{ worktree.dbSlug }}_minio_data
      docker compose -f docker-compose.dev.yml --profile worker-tests down -v --remove-orphans

tasks:
  install-deps:
    scope: worktree
    timeout: 10m
    check: test -d node_modules && test -d web/node_modules && test -d worker/node_modules && test -d packages/shared/node_modules
    command: pnpm install --frozen-lockfile

  build-shared:
    scope: worktree
    timeout: 5m
    check: node -e 'const fs=require("fs"),p=require("path").dirname(require.resolve("@prisma/client",{paths:["./packages/shared"]}));process.exit(fs.existsSync(p+"/../../.prisma/client/index.js")?0:1)' && test -f packages/shared/dist/src/index.js && test -d packages/icons/dist
    command: |
      set -eu
      pnpm --filter=@langfuse/shared exec prisma generate --no-hints
      pnpm --filter=@langfuse/shared run build
      pnpm --filter=@langfuse/icons run build

  build-native:
    scope: worktree
    timeout: 15m
    check: node -e 'const fs=require("fs");process.exit(fs.readdirSync("packages/native").some(f=>f.endsWith(".node"))?0:1)'
    command: pnpm --filter=@langfuse/native run build

  build-ai-gateway:
    scope: worktree
    timeout: 15m
    check: test -x ai-gateway/target/debug/ai-gateway
    command: pnpm --filter=ai-gateway run build:dev

  migrate-postgres:
    scope: worktree
    timeout: 5m
    envFrom: infra
    command: pnpm --filter=@langfuse/shared exec prisma migrate deploy

  migrate-clickhouse:
    scope: worktree
    timeout: 5m
    envFrom: infra
    command: pnpm --filter=@langfuse/shared run ch:up

services:
  infra:
    environments:
      local:
        scope: worktree
        envFiles:
          - path: .env.dev.example
          - path: .env
        ports:
          - postgres
          - clickhouseHttp
          - clickhouseNative
          - redis
          - minioApi
          - minioConsole
          - mailpitSmtp
          - mailpitUi
        env: &dev-infra-env
          HOST_IP: "127.0.0.1"
          COMPOSE_PROJECT_NAME: "{{ project }}_{{ worktree.dbSlug }}"
          DOCKER_NETWORK_NAME: "{{ project }}_{{ worktree.dbSlug }}_network"
          POSTGRES_CONTAINER_NAME: "{{ project }}-{{ worktree.slug }}-postgres"
          CLICKHOUSE_CONTAINER_NAME: "{{ project }}-{{ worktree.slug }}-clickhouse"
          REDIS_CONTAINER_NAME: "{{ project }}-{{ worktree.slug }}-redis"
          MINIO_CONTAINER_NAME: "{{ project }}-{{ worktree.slug }}-minio"
          MAILPIT_CONTAINER_NAME: "{{ project }}-{{ worktree.slug }}-mailpit"
          FLOCI_CONTAINER_NAME: "{{ project }}-{{ worktree.slug }}-floci"
          POSTGRES_VOLUME_NAME: "{{ project }}_{{ worktree.dbSlug }}_postgres_data"
          CLICKHOUSE_DATA_VOLUME_NAME: "{{ project }}_{{ worktree.dbSlug }}_clickhouse_data"
          CLICKHOUSE_LOGS_VOLUME_NAME: "{{ project }}_{{ worktree.dbSlug }}_clickhouse_logs"
          MINIO_VOLUME_NAME: "{{ project }}_{{ worktree.dbSlug }}_minio_data"
          POSTGRES_HOST_PORT: "{{ ports.postgres }}"
          CLICKHOUSE_HTTP_PORT: "{{ ports.clickhouseHttp }}"
          CLICKHOUSE_NATIVE_PORT: "{{ ports.clickhouseNative }}"
          REDIS_HOST_PORT: "{{ ports.redis }}"
          MINIO_API_PORT: "{{ ports.minioApi }}"
          MINIO_CONSOLE_PORT: "{{ ports.minioConsole }}"
          MAILPIT_SMTP_PORT: "{{ ports.mailpitSmtp }}"
          MAILPIT_UI_PORT: "{{ ports.mailpitUi }}"
          DIRECT_URL: "postgresql://${POSTGRES_USER:-postgres}:${POSTGRES_PASSWORD:-postgres}@127.0.0.1:{{ ports.postgres }}/${POSTGRES_DB:-postgres}"
          DATABASE_URL: "postgresql://${POSTGRES_USER:-postgres}:${POSTGRES_PASSWORD:-postgres}@127.0.0.1:{{ ports.postgres }}/${POSTGRES_DB:-postgres}"
          CLICKHOUSE_URL: "http://127.0.0.1:{{ ports.clickhouseHttp }}"
          CLICKHOUSE_MIGRATION_URL: "clickhouse://127.0.0.1:{{ ports.clickhouseNative }}"
          REDIS_HOST: "127.0.0.1"
          REDIS_PORT: "{{ ports.redis }}"
        command: docker compose -f docker-compose.dev.yml up --remove-orphans
        prerequisites:
          golang-migrate:
            command: command -v migrate >/dev/null 2>&1
            description: golang-migrate CLI for ClickHouse schema migrations
            required: false
            hint: "Install golang-migrate (scripts/ci/install-golang-migrate.sh) to run ClickHouse migrations via `migrate-clickhouse`."
        ready:
          timeout: 120s
          interval: 2s
          http: "http://127.0.0.1:{{ ports.clickhouseHttp }}/ping"
          bodyContains: "Ok."
          command: |
            set -eu
            docker compose -f docker-compose.dev.yml exec -T postgres pg_isready -U "${POSTGRES_USER:-postgres}" -d "${POSTGRES_DB:-postgres}" >/dev/null
            docker compose -f docker-compose.dev.yml exec -T redis redis-cli -a "${REDIS_AUTH}" --no-auth-warning ping | grep -qx PONG
            docker compose -f docker-compose.dev.yml exec -T minio mc ready local >/dev/null
        afterReady:
          - migrate-postgres
        exports: &dev-infra-exports
          postgresHost: "127.0.0.1"
          postgresPort: "{{ ports.postgres }}"
          clickhouseHttpUrl: "http://127.0.0.1:{{ ports.clickhouseHttp }}"
          clickhouseMigrationUrl: "clickhouse://127.0.0.1:{{ ports.clickhouseNative }}"
          clickhouseClusterEnabled: "false"
          redisHost: "127.0.0.1"
          redisPort: "{{ ports.redis }}"
          minioUrl: "http://127.0.0.1:{{ ports.minioApi }}"
          s3Endpoint: "http://127.0.0.1:{{ ports.minioApi }}"
          smtpUrl: "smtp://127.0.0.1:{{ ports.mailpitSmtp }}"
          mailpitUiUrl: "http://127.0.0.1:{{ ports.mailpitUi }}"
          envFile: ".env.dev.example"
        links:
          minio:
            label: MinIO console
            url: "http://127.0.0.1:{{ ports.minioConsole }}"
          mailpit:
            label: Mailpit
            url: "http://127.0.0.1:{{ ports.mailpitUi }}"
        verify:
          clickhouse:
            http: "http://127.0.0.1:{{ ports.clickhouseHttp }}/ping"
            bodyContains: "Ok."
          minio:
            http: "http://127.0.0.1:{{ ports.minioApi }}/minio/health/live"
            status: 200
          mailpit:
            http: "http://127.0.0.1:{{ ports.mailpitUi }}/api/v1/info"
            status: 200
          postgres-and-redis:
            command: |
              set -eu
              docker compose -f docker-compose.dev.yml exec -T postgres pg_isready -U "${POSTGRES_USER:-postgres}" -d "${POSTGRES_DB:-postgres}"
              docker compose -f docker-compose.dev.yml exec -T redis redis-cli -a "${REDIS_AUTH}" --no-auth-warning ping | grep -qx PONG

      worker-tests:
        scope: worktree
        confirm: true
        envFiles:
          - path: .env.dev.example
          - path: .env
        ports:
          - postgres
          - clickhouseHttp
          - clickhouseNative
          - redis
          - minioApi
          - minioConsole
          - mailpitSmtp
          - mailpitUi
          - floci
        env:
          <<: *dev-infra-env
          FLOCI_PORT: "{{ ports.floci }}"
        command: docker compose -f docker-compose.dev.yml --profile worker-tests up --remove-orphans
        ready:
          timeout: 120s
          interval: 2s
          http: "http://127.0.0.1:{{ ports.clickhouseHttp }}/ping"
          bodyContains: "Ok."
          command: |
            set -eu
            docker compose -f docker-compose.dev.yml exec -T postgres pg_isready -U "${POSTGRES_USER:-postgres}" -d "${POSTGRES_DB:-postgres}" >/dev/null
            docker compose -f docker-compose.dev.yml exec -T redis redis-cli -a "${REDIS_AUTH}" --no-auth-warning ping | grep -qx PONG
            docker compose -f docker-compose.dev.yml exec -T minio mc ready local >/dev/null
        afterReady:
          - migrate-postgres
        exports:
          <<: *dev-infra-exports
          flociUrl: "http://127.0.0.1:{{ ports.floci }}"
        links:
          minio:
            label: MinIO console
            url: "http://127.0.0.1:{{ ports.minioConsole }}"
          mailpit:
            label: Mailpit
            url: "http://127.0.0.1:{{ ports.mailpitUi }}"
        verify:
          clickhouse:
            http: "http://127.0.0.1:{{ ports.clickhouseHttp }}/ping"
            bodyContains: "Ok."
          minio:
            http: "http://127.0.0.1:{{ ports.minioApi }}/minio/health/live"
            status: 200
          floci:
            command: node -e 'const s=require("net").connect({host:"127.0.0.1",port:{{ ports.floci }}});s.setTimeout(3000,()=>{s.destroy();process.exit(1)});s.on("connect",()=>{s.end();process.exit(0)});s.on("error",()=>process.exit(1))'
          postgres-and-redis:
            command: |
              set -eu
              docker compose -f docker-compose.dev.yml exec -T postgres pg_isready -U "${POSTGRES_USER:-postgres}" -d "${POSTGRES_DB:-postgres}"
              docker compose -f docker-compose.dev.yml exec -T redis redis-cli -a "${REDIS_AUTH}" --no-auth-warning ping | grep -qx PONG

      azure:
        scope: repository
        confirm: true
        envFiles:
          - path: .env.dev-azure.example
          - path: .env
        ports:
          - minioApi
          - minioConsole
        env:
          HOST_IP: "127.0.0.1"
          COMPOSE_PROJECT_NAME: "{{ project }}_azure"
          MINIO_CONTAINER_NAME: "{{ project }}-azure-minio"
          MINIO_VOLUME_NAME: "{{ project }}_azure_minio_data"
          MINIO_API_PORT: "{{ ports.minioApi }}"
          MINIO_CONSOLE_PORT: "{{ ports.minioConsole }}"
          DIRECT_URL: "postgresql://${POSTGRES_USER:-postgres}:${POSTGRES_PASSWORD:-postgres}@127.0.0.1:5432/${POSTGRES_DB:-postgres}"
          DATABASE_URL: "postgresql://${POSTGRES_USER:-postgres}:${POSTGRES_PASSWORD:-postgres}@127.0.0.1:5432/${POSTGRES_DB:-postgres}"
          CLICKHOUSE_URL: "http://127.0.0.1:8123"
          CLICKHOUSE_MIGRATION_URL: "clickhouse://127.0.0.1:9000"
          REDIS_HOST: "127.0.0.1"
          REDIS_PORT: "6379"
        command: docker compose -f docker-compose.dev-azure.yml up --remove-orphans
        ready:
          timeout: 120s
          interval: 2s
          http: "http://127.0.0.1:8123/ping"
          bodyContains: "Ok."
          command: |
            set -eu
            docker compose -f docker-compose.dev-azure.yml exec -T postgres pg_isready -U "${POSTGRES_USER:-postgres}" -d "${POSTGRES_DB:-postgres}" >/dev/null
            docker compose -f docker-compose.dev-azure.yml exec -T redis redis-cli -a "${REDIS_AUTH}" --no-auth-warning ping | grep -qx PONG
            docker compose -f docker-compose.dev-azure.yml exec -T minio mc ready local >/dev/null
        afterReady:
          - migrate-postgres
        exports:
          postgresHost: "127.0.0.1"
          postgresPort: "5432"
          clickhouseHttpUrl: "http://127.0.0.1:8123"
          clickhouseMigrationUrl: "clickhouse://127.0.0.1:9000"
          clickhouseClusterEnabled: "false"
          redisHost: "127.0.0.1"
          redisPort: "6379"
          minioUrl: "http://127.0.0.1:{{ ports.minioApi }}"
          s3Endpoint: "http://127.0.0.1:10000/devstoreaccount1"
          smtpUrl: null
          envFile: ".env.dev-azure.example"
        links:
          minio:
            label: MinIO console
            url: "http://127.0.0.1:{{ ports.minioConsole }}"
        verify:
          clickhouse:
            http: "http://127.0.0.1:8123/ping"
            bodyContains: "Ok."
          minio:
            http: "http://127.0.0.1:{{ ports.minioApi }}/minio/health/live"
            status: 200
          azurite:
            command: node -e 'const s=require("net").connect({host:"127.0.0.1",port:10000});s.setTimeout(3000,()=>{s.destroy();process.exit(1)});s.on("connect",()=>{s.end();process.exit(0)});s.on("error",()=>process.exit(1))'
          postgres-and-redis:
            command: |
              set -eu
              docker compose -f docker-compose.dev-azure.yml exec -T postgres pg_isready -U "${POSTGRES_USER:-postgres}" -d "${POSTGRES_DB:-postgres}"
              docker compose -f docker-compose.dev-azure.yml exec -T redis redis-cli -a "${REDIS_AUTH}" --no-auth-warning ping | grep -qx PONG

      redis-cluster:
        scope: repository
        envFiles:
          - path: .env.dev-redis-cluster.example
          - path: .env
        env:
          COMPOSE_PROJECT_NAME: "{{ project }}_redis_cluster"
          DIRECT_URL: "postgresql://${POSTGRES_USER:-postgres}:${POSTGRES_PASSWORD:-postgres}@127.0.0.1:5432/${POSTGRES_DB:-postgres}"
          DATABASE_URL: "postgresql://${POSTGRES_USER:-postgres}:${POSTGRES_PASSWORD:-postgres}@127.0.0.1:5432/${POSTGRES_DB:-postgres}"
          CLICKHOUSE_URL: "http://127.0.0.1:8123"
          CLICKHOUSE_MIGRATION_URL: "clickhouse://127.0.0.1:9000"
          REDIS_HOST: "127.0.0.1"
          REDIS_PORT: "6370"
        command: docker compose -f docker-compose.dev-redis-cluster.yml up --remove-orphans
        ready:
          timeout: 180s
          interval: 3s
          http: "http://127.0.0.1:8123/ping"
          bodyContains: "Ok."
          command: |
            set -eu
            docker compose -f docker-compose.dev-redis-cluster.yml exec -T postgres pg_isready -U "${POSTGRES_USER:-postgres}" -d "${POSTGRES_DB:-postgres}" >/dev/null
            docker compose -f docker-compose.dev-redis-cluster.yml exec -T minio mc ready local >/dev/null
            docker compose -f docker-compose.dev-redis-cluster.yml exec -T redis-node-5 redis-cli -a "${REDIS_AUTH}" --no-auth-warning -p 6375 cluster info | grep -q 'cluster_state:ok'
        afterReady:
          - migrate-postgres
        exports:
          postgresHost: "127.0.0.1"
          postgresPort: "5432"
          clickhouseHttpUrl: "http://127.0.0.1:8123"
          clickhouseMigrationUrl: "clickhouse://127.0.0.1:9000"
          clickhouseClusterEnabled: "false"
          redisHost: "127.0.0.1"
          redisPort: "6370"
          minioUrl: "http://127.0.0.1:9090"
          s3Endpoint: "http://127.0.0.1:9090"
          smtpUrl: null
          envFile: ".env.dev-redis-cluster.example"
        links:
          minio:
            label: MinIO console
            url: "http://127.0.0.1:9091"
        verify:
          clickhouse:
            http: "http://127.0.0.1:8123/ping"
            bodyContains: "Ok."
          minio:
            http: "http://127.0.0.1:9090/minio/health/live"
            status: 200
          postgres-and-redis-cluster:
            command: |
              set -eu
              docker compose -f docker-compose.dev-redis-cluster.yml exec -T postgres pg_isready -U "${POSTGRES_USER:-postgres}" -d "${POSTGRES_DB:-postgres}"
              docker compose -f docker-compose.dev-redis-cluster.yml exec -T redis-node-5 redis-cli -a "${REDIS_AUTH}" --no-auth-warning -p 6375 cluster info | grep -q 'cluster_state:ok'

  web:
    environments:
      local:
        scope: worktree
        dir: web
        prepare:
          - install-deps
          - build-shared
        dependsOn:
          - infra
        envFiles:
          - path: "{{ services.infra.exports.envFile }}"
          - path: .env
        env: &web-env
          DATABASE_URL: "postgresql://${POSTGRES_USER:-postgres}:${POSTGRES_PASSWORD:-postgres}@127.0.0.1:{{ services.infra.exports.postgresPort }}/${POSTGRES_DB:-postgres}"
          DIRECT_URL: "postgresql://${POSTGRES_USER:-postgres}:${POSTGRES_PASSWORD:-postgres}@127.0.0.1:{{ services.infra.exports.postgresPort }}/${POSTGRES_DB:-postgres}"
          CLICKHOUSE_URL: "{{ services.infra.exports.clickhouseHttpUrl }}"
          CLICKHOUSE_MIGRATION_URL: "{{ services.infra.exports.clickhouseMigrationUrl }}"
          CLICKHOUSE_CLUSTER_ENABLED: "{{ services.infra.exports.clickhouseClusterEnabled }}"
          REDIS_HOST: "{{ services.infra.exports.redisHost }}"
          REDIS_PORT: "{{ services.infra.exports.redisPort }}"
          LANGFUSE_S3_BATCH_EXPORT_ENDPOINT: "{{ services.infra.exports.s3Endpoint }}"
          LANGFUSE_S3_MEDIA_UPLOAD_ENDPOINT: "{{ services.infra.exports.s3Endpoint }}"
          LANGFUSE_S3_EVENT_UPLOAD_ENDPOINT: "{{ services.infra.exports.s3Endpoint }}"
          SMTP_CONNECTION_URL: "{{ services.infra.exports.smtpUrl ?? null }}"
          LANGFUSE_AI_FEATURES_HOST: "{{ origin }}"
          LANGFUSE_AI_GATEWAY_PUBLIC_URL: "{{ services.ai-gateway?.origin ?? null }}"
          NEXTAUTH_URL: "{{ origin }}"
        route: true
        command: pnpm exec next dev -H 127.0.0.1 -p {{ port }}
        ready:
          timeout: 120s
          interval: 2s
          http: "{{ origin }}/api/public/health?failIfDatabaseUnavailable=true"
          json:
            status: "OK"
        verify: &web-verify
          health:
            http: "{{ origin }}/api/public/health?failIfDatabaseUnavailable=true"
            status: 200
            json:
              status: "OK"
              version: {"$nonEmpty": true}
          auth-providers:
            http: "{{ origin }}/api/auth/providers"
            status: 200
            json:
              "credentials.id": "credentials"
              "credentials.callbackUrl": "{{ origin }}/api/auth/callback/credentials"

      webpack:
        scope: worktree
        dir: web
        prepare:
          - install-deps
          - build-shared
        dependsOn:
          - infra
        envFiles:
          - path: "{{ services.infra.exports.envFile }}"
          - path: .env
        env: *web-env
        route: true
        command: pnpm exec next dev --webpack -H 127.0.0.1 -p {{ port }}
        ready:
          timeout: 120s
          interval: 2s
          http: "{{ origin }}/api/public/health?failIfDatabaseUnavailable=true"
          json:
            status: "OK"
        verify: *web-verify

  worker:
    environments:
      local:
        scope: run
        dir: worker
        prepare:
          - install-deps
          - build-shared
          - build-native
        dependsOn:
          - infra
        envFiles:
          - path: "{{ services.infra.exports.envFile }}"
          - path: .env
        env:
          DATABASE_URL: "postgresql://${POSTGRES_USER:-postgres}:${POSTGRES_PASSWORD:-postgres}@127.0.0.1:{{ services.infra.exports.postgresPort }}/${POSTGRES_DB:-postgres}"
          DIRECT_URL: "postgresql://${POSTGRES_USER:-postgres}:${POSTGRES_PASSWORD:-postgres}@127.0.0.1:{{ services.infra.exports.postgresPort }}/${POSTGRES_DB:-postgres}"
          CLICKHOUSE_URL: "{{ services.infra.exports.clickhouseHttpUrl }}"
          CLICKHOUSE_MIGRATION_URL: "{{ services.infra.exports.clickhouseMigrationUrl }}"
          CLICKHOUSE_CLUSTER_ENABLED: "{{ services.infra.exports.clickhouseClusterEnabled }}"
          REDIS_HOST: "{{ services.infra.exports.redisHost }}"
          REDIS_PORT: "{{ services.infra.exports.redisPort }}"
          LANGFUSE_S3_BATCH_EXPORT_ENDPOINT: "{{ services.infra.exports.s3Endpoint }}"
          LANGFUSE_S3_MEDIA_UPLOAD_ENDPOINT: "{{ services.infra.exports.s3Endpoint }}"
          LANGFUSE_S3_EVENT_UPLOAD_ENDPOINT: "{{ services.infra.exports.s3Endpoint }}"
          SMTP_CONNECTION_URL: "{{ services.infra.exports.smtpUrl ?? null }}"
          LANGFUSE_MCP_BASE_URL: "{{ services.web?.origin ?? null }}"
          HOSTNAME: "127.0.0.1"
        route:
          hostVar: HOSTNAME
          bindHost: 127.0.0.1
        command: pnpm exec tsx watch --clear-screen=false --include '../packages/shared/dist/*' src/index.ts
        ready:
          timeout: 120s
          interval: 2s
          http: "{{ origin }}/api/ready"
          json:
            status: "ok"
        verify:
          ready:
            http: "{{ origin }}/api/ready"
            status: 200
            json:
              status: "ok"
          root:
            http: "{{ origin }}/"
            status: 200
            json:
              message: "Langfuse Worker API 🚀"

  ai-gateway:
    environments:
      local:
        scope: run
        dir: ai-gateway
        prepare:
          - install-deps
          - build-ai-gateway
        envFiles:
          - path: .env.dev.example
          - path: .env
        env:
          LANGFUSE_AI_GATEWAY_LISTEN_ADDRESS: "127.0.0.1:{{ port }}"
          LANGFUSE_AI_GATEWAY_AUTO_INCREMENT_LISTEN_PORT: "false"
          LANGFUSE_AI_GATEWAY_WEB_URL: "{{ services.web?.origin ?? null }}"
          LANGFUSE_AI_GATEWAY_ALLOW_HTTP_WEB_URL: "true"
          LANGFUSE_AI_GATEWAY_ALLOW_MISSING_SERVICE_KEY: "true"
        route: true
        command: ./target/debug/ai-gateway
        ready:
          timeout: 120s
          interval: 2s
          http: "{{ origin }}/health"
          json:
            status: "ok"
        verify:
          health:
            http: "{{ origin }}/health"
            status: 200
            json:
              status: "ok"

  storybook:
    environments:
      local:
        scope: run
        dir: web
        prepare:
          - install-deps
          - build-shared
        envFiles:
          - path: .env.dev.example
          - path: .env
        route: true
        command: pnpm exec storybook dev -p {{ port }} --host 127.0.0.1 --no-open
        ready:
          timeout: 120s
          interval: 2s
          http: "{{ origin }}/index.json"
        verify:
          index:
            http: "{{ origin }}/index.json"
            status: 200
            json:
              entries: {"$exists": true}
```
