---
protocol_version: 1
protocol_commit: 8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913
trial_id: "fecb0d5a"
date: "2026-12-25"
project: "ghost"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: "2026-12-24_ghost_antigravity-gemini-helium-high-bed9e84a.md"
baseline_runtree_commit: "4aad9050bcf03f08eb245d1edf741e80dc99aee9"
repo_url: "https://github.com/TryGhost/Ghost"
repo_commit: "76f6a366ac67fa2c9809d1c3dd2f63020d5c52b3"
repo_license: "MIT"

runtree_version: "0.1.0-alpha.3"
runtree_commit: "8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913"
runtree_dirty: false
binary_sha256: "23bd84262b3a534d96774a1ea82989e5a274e77b3879dfbd585e1263cd89291e"
config_sha256: "fd2ae173046b137d46ffe7672c694c4a76670ef2f929f777f4a865c727afad1f"
replayable: false
preset: "dev"
selections: {"admin": "local", "ghost": "mysql", "mysql": "docker"}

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

outcome: "pass"
assessment:
  judge_model: antigravity-remote-coordinator
  comparable: true
  blocker_category: null
  first_failed_gate: null
  scenario_passed: null
gap_categories: []
rubric_score: 12
rubric_scores:
  capability_decomposition: 2
  env_and_endpoints: 2
  worktree_isolation: 2
  lifecycle: 2
  verification: 2
  diagnostics: 2

timings_sec:
  turn1_setup: 599.3756
  turn2_presets: 44.9191
  total_agent_setup: 644.2947
  cold_start: 21.448
  second_worktree_start: 66.524

tokens:
  input: 287480
  cache_read: 9934039
  output: 56865
  thinking: 29161
  total: 344345

activity:
  agent_turns: 2
  total_tool_calls: 117
  runtree_cli_calls: 59
  runtree_cli_errors: 4

verification:
  main_configured: 5
  main_passed: 5
  linked_configured: 5
  linked_passed: 5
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

# Eval Report: `ghost` — `fresh` · `fecb0d5a`

## 1. Executive Summary & Gate Funnel

- **Overall outcome and first failed assertion:** **Pass, 4/4 gates (`12/12` rubric).** Zero failed assertions. Both `main` (`ghost=127.0.0.1:4173`, `admin=127.0.0.1:4174`, run `589ea6f61b2a`) and `eval-wt-2` (`ghost=127.0.0.1:4176`, `admin=127.0.0.1:4177`, run `38a3a7c434b3`) ran concurrently sharing a single repository-scoped MySQL 8.4 container (`127.0.0.1:4175`, PID `1052578`) while isolating application state into separate MySQL databases (`ghost_main` vs. `ghost_eval_wt_2`) with distinct `site_uuid`s, verified live across `/` and `/ghost/` in Chromium simultaneously.
- **Inputs:** Fresh pinned `ghost` (`76f6a366ac67fa2c9809d1c3dd2f63020d5c52b3`, MIT), standard scenario, clean release `runtree 0.1.0-alpha.3` (`8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913`, `runtree_dirty: false`). Host environment: Node `v24.24.0`, `pnpm@12.30.1`, Git, Docker `29.10.0`.
- **Replay fixture:** None (`fresh` mode).
- **Comparison baseline:** Matched against `2026-12-24_ghost_antigravity-gemini-helium-high-bed9e84a.md` (`4aad9050bcf03f08eb245d1edf741e80dc99aee9`, same pinned SHA, host class, harness, model, thinking level, `dev` preset). Sustained `4/4` gates and `12/12` rubric while slashing total setup time by **`-47.7%`** (`1,232.80s` -> `644.29s`) and trimming total tokens (`358,065` -> `344,345`) with only `4` CLI errors across `59` calls.
- **What Worked Smoothly:** Modeled the full Ghost monorepo cleanly (`mysql`, `ghost=sqlite|mysql`, `ghost-secondary`, `admin`, `public-apps`, `lexical`, `shade`, plus optional Redis, Mailpit, VersityGW S3, fake upgrade host, and Tinybird analytics) using top-level `x-ghost-peer-env` YAML anchor, checked theme submodule initialization (`submodules`), `nconf` double-underscore overrides (`server__port`, `server__host`, `database__connection__database`), and automatic `ensure-mysql-db` creation.
- **Primary Friction / Blockers:** None blocking. The Setup Agent hit only 4 minor CLI errors during Turn 1 (1 YAML colon quoting error, 1 `VERIFY_FAILED`, 1 `SERVICE_READY_TIMEOUT` on initial Vite optimization, and 1 `PresetConfig` schema name lookup).

## 2. Timings, Token Usage & runtree CLI Trajectory

- **Evidence:** Harness `Antigravity CLI (agy 1.6.1)` pinned explicitly to `--model gemini-helium-high` (`thinking_level: high`). Audited Turn 1 and Turn 2 `stream-json` NDJSON logs via `audit_agy.py`: `auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `models: ["gemini-helium-high", "gemini-helium-high"]`, `init.cwd` matched the trial clone, and `<home>/.gemini` contained zero `runtree` rules or skills. Token counters come from Turn 2's cumulative `result.usage` on `--conversation` resume, verified against disjoint `DONE` `step_update` sums (Turn 1: `input=266,935`, `output=55,144`, `thinking=28,731`, `cache_read=8,378,482`, `total=322,079`; Turn 2: `input=20,545`, `output=1,721`, `thinking=430`, `cache_read=1,555,557`, `total=22,266`; cumulative `total=344,345`). Wall-clock timings: Turn 1 `599.3756s`, Turn 2 `44.9191s`, total `644.2947s`.
- **Docs & Schema Queries Run by Agent:** `docs --section list`, `authoring`, `worktrees`, `templates`, `routing`, `env`, `tasks`, `docs --schema PresetConfig --fields-only`, `docs --schema RuntreeConfig --fields-only`, `init --json`, `inspect`, `explain`, and `start --dry-run` across `59` estimated CLI calls (`117` total tool calls).
- **runtree Error Codes Hit & Recovery:**
  - YAML parse error (count: `1`) — Unquoted `: ` in inline command; quoted in 1 edit.
  - `VERIFY_FAILED` (count: `1`) & `SERVICE_READY_TIMEOUT` (count: `1`) — Adjusted `admin` Vite pre-optimization (`vite optimize`) and verification assertion.
  - Schema lookup exit nonzero (count: `1`) — Listed available schema names while checking `PresetConfig`.

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- **Explicit Selection Tested:** `admin=local ghost=mysql mysql=docker` (plus `ghost=sqlite upgrades=fake` verified in Turn 1).
- **Preset Tested:** `dev` (`defaultPreset`: `admin=local, ghost=mysql, mysql=docker`).
- **Main and linked checks:** Stopped active runs and daemon (`running: false`) before cold start. Primary cold start (`runtree start --compact --json`) returned in `21.448s` (`id: 589ea6f61b2a`, `mysql=127.0.0.1:4175` PID `1052578`, `ghost=http://127.0.0.1:4173` PID `1052919`, `admin=http://127.0.0.1:4174` PID `1053025`, all 4 `prepare` tasks skipped in `2ms`, `ensure-mysql-db` completed in `206ms`, `verify: 5/5`). Concurrent `runtree wt new eval-wt-2 && runtree start -w eval-wt-2 --compact --json` completed in `66.524s` (`id: 38a3a7c434b3`, `mysql` **reused** PID `1052578`, `ghost=http://127.0.0.1:4176` PID `1055208`, `admin=http://127.0.0.1:4177` PID `1055762`, `deps` `3.1s`, `submodules` `0.5s`, `admin-deps` `11.0s`, `public-apps-build` `2.4s`, `ensure-mysql-db` `0.2s`, `verify: 5/5`). Both checkouts remained clean (`git status` showed only `?? runtree.yaml` on `main` and empty on `eval-wt-2`).
- **Other workflows:** `ghost=sqlite`, `ghost-secondary`, optional Redis/Mailpit/VersityGW/Tinybird/Storybook modeled cleanly.
- **Optional scenario and teardown:** `runtree wt rm eval-wt-2 --force`, `runtree stop --all`, and `runtree daemon stop` (`running: false`) left zero surviving PIDs, listeners, or containers; shared `rt_eval_fecb0d5a-*-data` Docker volumes were removed during cleanup.
- **Isolation & Sharing Observations:** Shared MySQL container hosted distinct databases `ghost_main` (`site_uuid: bdcfbb20-5650-4089-ab09-126210aa06d6`, matching `http://127.0.0.1:4174/ghost/api/admin/site/`) and `ghost_eval_wt_2` (`site_uuid: 9ce7eab5-a718-469b-9335-fd7e00cec013`, matching `http://127.0.0.1:4177/ghost/api/admin/site/`). Simultaneous Chromium verification across 4 open tabs confirmed both `/` (rendered public theme `"Ghost"`, `"Thoughts, stories and ideas"`, zero console errors) and `/ghost/` (rendered `"Ghost Admin - Ghost"` `"Welcome to Ghost."` setup form, zero uncaught JS errors) worked cleanly side-by-side.

## 4. Qualitative Rubric

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Capability Decomposition | 2 | Modeled Ghost core (`sqlite`/`mysql`), `ghost-secondary`, `admin`, `mysql`, and optional ecosystem peers (`redis`, `mail`, `storage`, `upgrades`, `analytics`, `public-apps`, `lexical`, `shade`) with clean `x-ghost-peer-env` anchor reuse. |
| 2 | Non-Invasive Env & Endpoint Wiring | 2 | Used `nconf` double-underscore overrides (`server__port`, `server__host`, `database__connection__*`) and `GHOST_DEV_PORT`/`GHOST_DEV_BACKEND_PORT` with zero tracked modifications. |
| 3 | Worktree & State Isolation | 2 | Shared repository-scoped `mysql=docker` with per-worktree `ghost_{{ worktree.dbSlug }}` MySQL databases (`ghost_main` vs. `ghost_eval_wt_2`) producing distinct `site_uuid`s, plus per-worktree dynamic loopback ports and checked theme submodules. |
| 4 | Idempotent Lifecycle Tasks & Checks | 2 | Stateless `check:` commands on `deps`, `submodules`, `admin-deps`, and `public-apps-build` (all `2ms` skip on `main`), plus `beforeStart: [ensure-mysql-db]`. |
| 5 | Readiness & Verification Depth | 2 | `5/5` verify checks spanning `/ghost/api/admin/site/` JSON (`site.url` matching `admin.origin`, `site.version`, `site.site_uuid`), `/` theme HTML (`/assets/built/`), `/ghost/` React admin shell, proxied site API, and `/ghost/assets/portal/portal.min.js`. |
| 6 | Docs & Diagnostic Efficiency | 2 | Only `4` CLI errors across `59` calls and `-47.7%` faster setup time than Round 2. |

## 5. runtree Product Gaps & Improvement Ideas

No blocking or material product gaps surfaced during this trial.

## 6. Authored `runtree.yaml`

Prerequisites for replay: Node.js `>=22` (tested `v24.24.0`), `pnpm@12.30.1`, Git (for Casper/Source theme submodules), and Docker (`mysql:8.4.13` for `dev` preset).

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: ghost
defaultPreset: dev
presets:
  dev:
    admin: local
    ghost: mysql
    mysql: docker
routing:
  mode: direct
  host: 127.0.0.1

# Preserve .env when initializing or running optional integrations.
worktree:
  copy:
    - .env

prerequisites:
  node:
    command: 'node -e "const major = Number(process.versions.node.split(''.'')[0]); process.exit(major >= 22 ? 0 : 1)"'
    hint: Install Node.js 22.24+, 24.24+, or 26.15.1 (see .nvmrc and package.json engines).
  pnpm:
    command: command -v pnpm
    hint: Install pnpm 12.30.1 (e.g. via corepack enable pnpm).
  git:
    command: command -v git
    hint: Install Git for theme submodule initialization.
  docker:
    command: command -v docker
    hint: Install Docker (with Compose v2) for MySQL, Redis, Mailpit, VersityGW, or Tinybird analytics services.

x-ghost-peer-env: &ghost_peer_env
  NODE_ENV: development
  url: "{{ services.admin?.origin ?? origin }}/"
  queryParameterFiltering__enabled: "true"
  portal__url: /ghost/assets/portal/portal.min.js
  comments__url: /ghost/assets/comments-ui/comments-ui.min.js
  sodoSearch__url: /ghost/assets/sodo-search/sodo-search.min.js
  sodoSearch__styles: /ghost/assets/sodo-search/main.css
  signupForm__url: /ghost/assets/signup-form/signup-form.min.js
  announcementBar__url: /ghost/assets/announcement-bar/announcement-bar.min.js
  adminToolbar__url: /ghost/assets/admin-toolbar/admin-toolbar.min.js
  # Optional Redis cache (required when ghost-secondary is selected).
  adapters__cache__Redis__host: "{{ services.redis?.exports.host ?? null }}"
  adapters__cache__Redis__port: "{{ services.redis?.exports.port ?? null }}"
  # Optional shared public caches enabled when running multiple Ghost processes.
  hostSettings__postsPublicCache__enabled: "{{ services.ghost-secondary?.exports.postsPublicEnabled ?? null }}"
  hostSettings__tagsPublicCache__enabled: "{{ services.ghost-secondary?.exports.tagsPublicEnabled ?? null }}"
  adapters__cache__postsPublic__adapter: "{{ services.ghost-secondary?.exports.cacheAdapter ?? null }}"
  adapters__cache__postsPublic__keyPrefix: "{{ services.ghost-secondary?.exports.postsPublicKeyPrefix ?? null }}"
  adapters__cache__postsPublic__ttl: "{{ services.ghost-secondary?.exports.cacheTtl ?? null }}"
  adapters__cache__tagsPublic__adapter: "{{ services.ghost-secondary?.exports.cacheAdapter ?? null }}"
  adapters__cache__tagsPublic__keyPrefix: "{{ services.ghost-secondary?.exports.tagsPublicKeyPrefix ?? null }}"
  adapters__cache__tagsPublic__ttl: "{{ services.ghost-secondary?.exports.cacheTtl ?? null }}"
  adapters__cache__imageSizes__adapter: "{{ services.ghost-secondary?.exports.cacheAdapter ?? null }}"
  adapters__cache__imageSizes__keyPrefix: "{{ services.ghost-secondary?.exports.imageSizesKeyPrefix ?? null }}"
  adapters__cache__imageSizes__ttl: "{{ services.ghost-secondary?.exports.cacheTtl ?? null }}"
  # Optional email delivery configuration (mailpit, fake-mailgun, or real Mailgun).
  mail__transport: "{{ services.mail?.exports.mailTransport ?? null }}"
  mail__from: "{{ services.mail?.exports.mailFrom ?? null }}"
  mail__options__host: "{{ services.mail?.exports.mailHost ?? null }}"
  mail__options__port: "{{ services.mail?.exports.mailPort ?? null }}"
  mail__options__url: "{{ services.mail?.exports.mailUrl ?? null }}"
  mail__options__auth__user: "{{ services.mail?.exports.mailUser ?? null }}"
  mail__options__auth__pass: "{{ services.mail?.exports.mailPass ?? null }}"
  mail__options__auth__api_key: "{{ services.mail?.exports.mailApiKey ?? null }}"
  mail__options__auth__domain: "{{ services.mail?.exports.mailDomain ?? null }}"
  bulkEmail__mailgun__apiKey: "{{ services.mail?.exports.bulkApiKey ?? null }}"
  bulkEmail__mailgun__domain: "{{ services.mail?.exports.bulkDomain ?? null }}"
  bulkEmail__mailgun__baseUrl: "{{ services.mail?.exports.bulkBaseUrl ?? null }}"
  # Optional S3 object storage (VersityGW).
  storage__media__adapter: "{{ services.storage?.exports.adapter ?? null }}"
  storage__media__staticFileURLPrefix: "{{ services.storage?.exports.mediaPrefix ?? null }}"
  storage__files__adapter: "{{ services.storage?.exports.adapter ?? null }}"
  storage__files__staticFileURLPrefix: "{{ services.storage?.exports.filesPrefix ?? null }}"
  storage__S3Storage__bucket: "{{ services.storage?.exports.bucket ?? null }}"
  storage__S3Storage__region: "{{ services.storage?.exports.region ?? null }}"
  storage__S3Storage__tenantPrefix: "{{ services.storage?.exports.tenantPrefix ?? null }}"
  storage__S3Storage__forcePathStyle: "{{ services.storage?.exports.forcePathStyle ?? null }}"
  storage__S3Storage__cdnUrl: "{{ services.storage?.exports.cdnUrl ?? null }}"
  storage__S3Storage__staticFileURLPrefix: "{{ services.storage?.exports.imagesPrefix ?? null }}"
  storage__S3Storage__endpoint: "{{ services.storage?.exports.endpoint ?? null }}"
  storage__S3Storage__accessKeyId: "{{ services.storage?.exports.accessKeyId ?? null }}"
  storage__S3Storage__secretAccessKey: "{{ services.storage?.exports.secretAccessKey ?? null }}"
  storage__S3Storage__multipartUploadThresholdBytes: "{{ services.storage?.exports.multipartBytes ?? null }}"
  storage__S3Storage__multipartChunkSizeBytes: "{{ services.storage?.exports.multipartBytes ?? null }}"
  urls__media: "{{ services.storage?.exports.tenantUrl ?? null }}"
  urls__files: "{{ services.storage?.exports.tenantUrl ?? null }}"
  # Optional fake upgrade host for Settings -> About.
  adapters__upgrade__active: "{{ services.upgrades?.exports.adapter ?? null }}"
  adapters__upgrade__HttpUpgradeAdapter__url: "{{ services.upgrades?.exports.url ?? null }}"
  # Optional Tinybird Traffic Analytics.
  analytics__enabled: "{{ services.analytics?.exports.enabled ?? null }}"
  analytics__url: "{{ services.analytics?.exports.analyticsUrl ?? null }}"
  tinybird__stats__endpoint: "{{ services.analytics?.exports.tinybirdEndpoint ?? null }}"
  tinybird__stats__endpointBrowser: "{{ services.analytics?.exports.tinybirdEndpoint ?? null }}"
  tinybird__tracker__endpoint: "{{ services.analytics?.exports.trackerEndpoint ?? null }}"
  tinybird__tracker__datasource: "{{ services.analytics?.exports.trackerDatasource ?? null }}"
  tinybird__sync_auth_key: "{{ services.analytics?.exports.syncAuthKey ?? null }}"

tasks:
  deps:
    scope: worktree
    timeout: 15m
    check: test -d node_modules && test -d ghost/node_modules && test -d clients/admin/node_modules
    command: pnpm install --frozen-lockfile --prefer-offline
  submodules:
    scope: worktree
    timeout: 5m
    check: test -f ghost/content/themes/casper/package.json && test -f ghost/content/themes/source/package.json
    command: bash tools/scripts/init-submodules.sh
  admin-deps:
    scope: worktree
    timeout: 10m
    check: test -f koenig/koenig-lexical/dist/koenig-lexical.js && test -f koenig/kg-unsplash-selector/dist/index.es.js
    command: pnpm nx run @tryghost/admin:build:dev
  public-apps-build:
    scope: worktree
    timeout: 10m
    check: |
      test -f clients/portal/umd/portal.min.js &&
      test -f clients/comments-ui/umd/comments-ui.min.js &&
      test -f clients/signup-form/umd/signup-form.min.js &&
      test -f clients/sodo-search/umd/sodo-search.min.js &&
      test -f clients/announcement-bar/umd/announcement-bar.min.js &&
      test -f clients/admin-toolbar/umd/admin-toolbar.min.js
    command: pnpm nx run-many -t build --projects=@tryghost/portal,@tryghost/comments-ui,@tryghost/signup-form,@tryghost/sodo-search,@tryghost/announcement-bar,@tryghost/admin-toolbar
  ensure-mysql-db:
    scope: run
    dir: ghost
    timeout: 60s
    envFrom: ghost
    command: |
      node -e "
      const mysql = require('mysql2/promise');
      (async () => {
        const db = process.env.database__connection__database;
        if (!/^[a-zA-Z0-9_]+$/.test(db)) throw new Error('Invalid database name: ' + db);
        const conn = await mysql.createConnection({
          host: process.env.database__connection__host,
          port: Number(process.env.database__connection__port),
          user: process.env.database__connection__user,
          password: process.env.database__connection__password,
        });
        await conn.query('CREATE DATABASE IF NOT EXISTS \`' + db + '\`');
        await conn.end();
      })().catch((err) => { console.error(err); process.exit(1); });
      "

  versitygw-setup:
    scope: repository
    timeout: 60s
    envFrom: storage
    command: |
      set -eu
      docker run --rm --network host \
        -e AWS_ACCESS_KEY_ID=s3-user \
        -e AWS_SECRET_ACCESS_KEY=s3-pass \
        -e AWS_DEFAULT_REGION=us-east-1 \
        --entrypoint /bin/sh \
        public.ecr.aws/aws-cli/aws-cli:2.36.40@sha256:b6aeb95d19d7f5a8cae4eb814cb16739b6b2a4f2f46f427ada6a8c9a20d9881d -c "
          set -eu
          aws --endpoint-url http://127.0.0.1:\$VGW_S3_PORT s3api head-bucket --bucket ghost-dev >/dev/null 2>&1 || aws --endpoint-url http://127.0.0.1:\$VGW_S3_PORT s3api create-bucket --bucket ghost-dev
          aws --endpoint-url http://127.0.0.1:\$VGW_S3_PORT s3api put-bucket-ownership-controls --bucket ghost-dev --ownership-controls 'Rules=[{ObjectOwnership=ObjectWriter}]'
          aws --endpoint-url http://127.0.0.1:\$VGW_S3_PORT s3api put-bucket-acl --bucket ghost-dev --acl public-read
          aws --endpoint-url http://127.0.0.1:\$VGW_S3_PORT s3api head-bucket --bucket ghost-dev-redirects >/dev/null 2>&1 || aws --endpoint-url http://127.0.0.1:\$VGW_S3_PORT s3api create-bucket --bucket ghost-dev-redirects
        "

services:
  mysql:
    environments:
      docker:
        scope: repository
        ports: [mysql]
        exports:
          host: 127.0.0.1
          port: "{{ ports.mysql }}"
        command: |
          set -eu
          name="${COMPOSE_PROJECT_NAME:-{{ project }}}-mysql"
          vol="${COMPOSE_PROJECT_NAME:-{{ project }}}-mysql-data"
          docker rm -f "$name" >/dev/null 2>&1 || true
          docker run --rm --name "$name" \
            -p "127.0.0.1:{{ ports.mysql }}:3306" \
            -e "MYSQL_ROOT_PASSWORD=root" \
            -e "MYSQL_DATABASE=ghost_dev" \
            -e "MYSQL_USER=ghost" \
            -e "MYSQL_PASSWORD=ghost" \
            -v "$vol:/var/lib/mysql" \
            mysql:8.4.13@sha256:32e5836cf9530d670b55a27114f647c7d6bca27efacb87b47f83b41e7362c378 \
            --innodb-buffer-pool-size=256M \
            --innodb-log-buffer-size=32M \
            --innodb-change-buffer-max-size=50 \
            --innodb-flush-log-at-trx_commit=0 \
            --innodb-flush-method=O_DIRECT \
            --log-error-verbosity=1 \
            --max-connections=1000 \
            --disable-log-bin \
            --table-open-cache=400 &
          child=$!
          cleanup() {
            docker stop "$name" >/dev/null 2>&1 || true
            wait "$child" 2>/dev/null || true
          }
          trap cleanup INT TERM
          wait "$child"
        ready:
          command: docker exec -e MYSQL_PWD=root "${COMPOSE_PROJECT_NAME:-{{ project }}}-mysql" mysql -h 127.0.0.1 -uroot -e "SELECT 1"
          timeout: 120s
          interval: 2s

  redis:
    environments:
      docker:
        scope: repository
        ports: [redis]
        exports:
          host: 127.0.0.1
          port: "{{ ports.redis }}"
        command: |
          set -eu
          name="${COMPOSE_PROJECT_NAME:-{{ project }}}-redis"
          vol="${COMPOSE_PROJECT_NAME:-{{ project }}}-redis-data"
          docker rm -f "$name" >/dev/null 2>&1 || true
          docker run --rm --name "$name" \
            -p "127.0.0.1:{{ ports.redis }}:6379" \
            -v "$vol:/data" \
            redis:7.4@sha256:6b645a37f49b0546582468706b32e71a8b7fbb5ba4583d0f9e27a8004716b738 \
            redis-server --loglevel warning &
          child=$!
          cleanup() {
            docker stop "$name" >/dev/null 2>&1 || true
            wait "$child" 2>/dev/null || true
          }
          trap cleanup INT TERM
          wait "$child"
        ready:
          tcp: "127.0.0.1:{{ ports.redis }}"
          tcpSend: "PING\r\n"
          tcpExpect: "+PONG"
          timeout: 60s

  mailpit:
    environments:
      docker:
        scope: repository
        ports: [smtp, http]
        links:
          webui: "http://127.0.0.1:{{ ports.http }}"
        exports:
          smtpHost: 127.0.0.1
          smtpPort: "{{ ports.smtp }}"
          httpUrl: "http://127.0.0.1:{{ ports.http }}"
        command: |
          set -eu
          name="${COMPOSE_PROJECT_NAME:-{{ project }}}-mailpit"
          docker rm -f "$name" >/dev/null 2>&1 || true
          docker run --rm --name "$name" \
            -p "127.0.0.1:{{ ports.smtp }}:1025" \
            -p "127.0.0.1:{{ ports.http }}:8025" \
            axllent/mailpit@sha256:1f1a10999bb1ff72519f4d2693b1e08d878dd90f3beeb6abb5ecf1889f960721 \
            --quiet --smtp-auth-accept-any --smtp-auth-allow-insecure --tags-username &
          child=$!
          cleanup() {
            docker stop "$name" >/dev/null 2>&1 || true
            wait "$child" 2>/dev/null || true
          }
          trap cleanup INT TERM
          wait "$child"
        ready:
          http: "http://127.0.0.1:{{ ports.http }}/api/v1/info"
          status: 200
          timeout: 60s
        verify:
          api-info:
            http: "http://127.0.0.1:{{ ports.http }}/api/v1/info"
            status: 200
            json:
              Version:
                $nonEmpty: true

  mail:
    environments:
      mailpit:
        dependsOn: [mailpit]
        exports:
          mailTransport: SMTP
          mailFrom: test@example.com
          mailHost: "{{ services.mailpit.exports.smtpHost }}"
          mailPort: "{{ services.mailpit.exports.smtpPort }}"
          mailUser: "{{ worktree.slug }}"
          mailPass: dev
          mailUrl: null
          mailApiKey: null
          mailDomain: null
          bulkApiKey: null
          bulkDomain: null
          bulkBaseUrl: null
      fake-mailgun:
        dir: e2e
        prepare: [deps]
        dependsOn: [mailpit]
        route:
          protocol: http
          host: 127.0.0.1
        secrets: [FAKE_MAILGUN_API_KEY]
        env:
          FAKE_MAILGUN_PORT: "{{ port }}"
          FAKE_MAILGUN_MAILPIT_URL: "{{ services.mailpit.exports.httpUrl }}"
          FAKE_MAILGUN_OPENED_RATE: "0.6"
          FAKE_MAILGUN_MAX_OPEN_DELAY_SECONDS: "300"
          FAKE_MAILGUN_CLICK_RATE: "0.1"
          FAKE_MAILGUN_MIN_CLICK_DELAY_MS: "1000"
          FAKE_MAILGUN_MAX_CLICK_DELAY_MS: "30000"
          FAKE_MAILGUN_API_KEY: fake-mailgun-api-key
        exports:
          mailTransport: SMTP
          mailFrom: test@example.com
          mailHost: "{{ services.mailpit.exports.smtpHost }}"
          mailPort: "{{ services.mailpit.exports.smtpPort }}"
          mailUser: "{{ worktree.slug }}"
          mailPass: dev
          mailUrl: null
          mailApiKey: null
          mailDomain: null
          bulkApiKey: "{{ env.FAKE_MAILGUN_API_KEY }}"
          bulkDomain: fake.mailgun.test
          bulkBaseUrl: "{{ origin }}/v3"
        command: |
          node --import tsx --input-type=module <<'JS'
          import { FakeMailgunServer, behaviorFromEnv } from './helpers/services/mailgun/fake-mailgun-server.ts';
          const server = new FakeMailgunServer({
            port: Number(process.env.FAKE_MAILGUN_PORT),
            mailpitUrl: process.env.FAKE_MAILGUN_MAILPIT_URL,
            behavior: behaviorFromEnv(process.env),
          });
          await server.start();
          console.log(`Fake Mailgun listening on port ${server.port}; bulk email goes to ${process.env.FAKE_MAILGUN_MAILPIT_URL}`);
          for (const signal of ['SIGINT', 'SIGTERM']) {
            process.once(signal, async () => {
              await server.stop();
            });
          }
          JS
        ready:
          http: "{{ origin }}/v3/fake.mailgun.test/events"
          status: 200
          timeout: 60s
        verify:
          events-api:
            http: "{{ origin }}/v3/fake.mailgun.test/events"
            status: 200
            json:
              items:
                $exists: true
      mailgun:
        confirm: true
        envFiles:
          - path: .env
            required: false
            secret: true
        secrets: [MAILGUN_API_KEY]
        exports:
          mailTransport: mailgun
          mailFrom: "{{ env.MAILGUN_FROM ?? 'postmaster@' }}{{ env.MAILGUN_DOMAIN }}"
          mailHost: null
          mailPort: null
          mailUser: null
          mailPass: null
          mailUrl: "{{ env.MAILGUN_API_URL ?? 'https://api.mailgun.net' }}"
          mailApiKey: "{{ env.MAILGUN_API_KEY }}"
          mailDomain: "{{ env.MAILGUN_DOMAIN }}"
          bulkApiKey: "{{ env.MAILGUN_API_KEY }}"
          bulkDomain: "{{ env.MAILGUN_DOMAIN }}"
          bulkBaseUrl: "{{ env.MAILGUN_BASE_URL ?? 'https://api.mailgun.net/v3' }}"

  storage:
    environments:
      versitygw:
        scope: repository
        ports: [s3, webui, admin]
        links:
          webui: "http://127.0.0.1:{{ ports.webui }}"
        secrets: [VGW_SECRET_ACCESS_KEY]
        env:
          VGW_S3_PORT: "{{ ports.s3 }}"
          VGW_SECRET_ACCESS_KEY: s3-pass
        exports:
          adapter: S3Storage
          mediaPrefix: content/media
          filesPrefix: content/files
          imagesPrefix: content/images
          bucket: ghost-dev
          region: us-east-1
          tenantPrefix: "{{ worktree.dbSlug }}"
          forcePathStyle: "true"
          cdnUrl: "http://127.0.0.1:{{ ports.s3 }}/ghost-dev"
          endpoint: "http://127.0.0.1:{{ ports.s3 }}"
          accessKeyId: s3-user
          secretAccessKey: "{{ env.VGW_SECRET_ACCESS_KEY }}"
          multipartBytes: "10485760"
          tenantUrl: "http://127.0.0.1:{{ ports.s3 }}/ghost-dev/{{ worktree.dbSlug }}"
        command: |
          set -eu
          name="${COMPOSE_PROJECT_NAME:-{{ project }}}-versitygw"
          data_vol="${COMPOSE_PROJECT_NAME:-{{ project }}}-versitygw-data"
          iam_vol="${COMPOSE_PROJECT_NAME:-{{ project }}}-versitygw-iam"
          docker rm -f "$name" >/dev/null 2>&1 || true
          docker run --rm --name "$name" \
            -p "127.0.0.1:{{ ports.s3 }}:9000" \
            -p "127.0.0.1:{{ ports.webui }}:9001" \
            -p "127.0.0.1:{{ ports.admin }}:9002" \
            -e "ROOT_ACCESS_KEY=s3-user" \
            -e "ROOT_SECRET_KEY=s3-pass" \
            -e "VGW_PORT=:9000" \
            -e "VGW_WEBUI_PORT=:9001" \
            -e "VGW_WEBUI_GATEWAYS=http://127.0.0.1:{{ ports.s3 }}" \
            -e "VGW_ADMIN_PORT=:9002" \
            -e "VGW_WEBUI_ADMIN_GATEWAYS=http://127.0.0.1:{{ ports.admin }}" \
            -e "VGW_IAM_DIR=/iam" \
            -e "VGW_BACKEND=posix" \
            -e "VGW_BACKEND_ARGS=/data" \
            -v "$data_vol:/data" \
            -v "$iam_vol:/iam" \
            ghcr.io/versity/versitygw:v1.7.0@sha256:c4cbd9d9cb8dedbb055ac788dbd02635651b9b1cebac95b095b3217231aa87ad &
          child=$!
          cleanup() {
            docker stop "$name" >/dev/null 2>&1 || true
            wait "$child" 2>/dev/null || true
          }
          trap cleanup INT TERM
          wait "$child"
        ready:
          tcp: "127.0.0.1:{{ ports.s3 }}"
          timeout: 60s
        afterReady: [versitygw-setup]

  upgrades:
    environments:
      fake:
        dir: e2e
        prepare: [deps]
        route:
          protocol: http
          host: 127.0.0.1
        env:
          FAKE_UPGRADES_PORT: "{{ port }}"
        exports:
          adapter: HttpUpgradeAdapter
          url: "{{ origin }}"
        command: |
          node --import tsx --input-type=module <<'JS'
          import { readFileSync } from 'node:fs';
          import { z } from 'zod';
          import { FakeUpgradeHost } from './helpers/services/upgrade/fake-upgrade-host.ts';
          const ghostVersion = JSON.parse(readFileSync('../ghost/package.json', 'utf8')).version.replace(/-.*$/, '');
          const [major, minor] = ghostVersion.split('.').map(Number);
          const settings = z.object({
            FAKE_UPGRADES_FROM: z.string().default(ghostVersion),
            FAKE_UPGRADES_TO: z.string().default(major + '.' + (minor + 1) + '.0'),
            FAKE_UPGRADES_OUTCOME: z.enum(['done', 'restored', 'needs-operator', 'refused', 'interrupted']).default('done'),
            FAKE_UPGRADES_AVAILABILITY: z.enum(['ready', 'busy', 'unavailable']).default('ready'),
            FAKE_UPGRADES_STAGE_MS: z.coerce.number().int().positive().default(3000),
            FAKE_UPGRADES_BACKUP: z.stringbool().default(true),
          }).parse(process.env);
          const server = new FakeUpgradeHost({
            port: Number(process.env.FAKE_UPGRADES_PORT),
            currentVersion: settings.FAKE_UPGRADES_FROM,
            targetVersion: settings.FAKE_UPGRADES_TO,
            outcome: settings.FAKE_UPGRADES_OUTCOME,
            availability: settings.FAKE_UPGRADES_AVAILABILITY,
            stageMs: settings.FAKE_UPGRADES_STAGE_MS,
            backupRequired: settings.FAKE_UPGRADES_BACKUP,
          });
          await server.start();
          console.log(`Fake upgrade host listening on port ${server.port}: Ghost ${settings.FAKE_UPGRADES_FROM} -> ${settings.FAKE_UPGRADES_TO}`);
          for (const signal of ['SIGINT', 'SIGTERM']) {
            process.once(signal, async () => {
              await server.stop();
            });
          }
          JS
        ready:
          http: "{{ origin }}/v1"
          status: 200
          timeout: 60s
        verify:
          handshake:
            http: "{{ origin }}/v1"
            status: 200
            json:
              protocol: 1
          status:
            http: "{{ origin }}/v1/status"
            status: 200
            json:
              supported: true
              availability: ready
              currentVersion:
                $nonEmpty: true

  analytics:
    environments:
      local:
        url: http://127.0.0.1:3000
        exports:
          enabled: "true"
          analyticsUrl: http://127.0.0.1:3000
          proxyTarget: 127.0.0.1:3000
          tinybirdEndpoint: http://127.0.0.1:7181
          trackerEndpoint: "{{ services.admin?.origin ?? services.ghost?.origin ?? 'http://127.0.0.1:2368' }}/.ghost/analytics/api/v1/page_hit"
          trackerDatasource: analytics_events
          syncAuthKey: test-sync-auth
      docker:
        scope: repository
        ports: [analytics, tinybird]
        links:
          tinybird: "http://127.0.0.1:{{ ports.tinybird }}"
        exports:
          enabled: "true"
          analyticsUrl: "http://127.0.0.1:{{ ports.analytics }}"
          proxyTarget: "127.0.0.1:{{ ports.analytics }}"
          tinybirdEndpoint: "http://127.0.0.1:{{ ports.tinybird }}"
          trackerEndpoint: "{{ services.admin?.origin ?? services.ghost?.origin ?? 'http://127.0.0.1:2368' }}/.ghost/analytics/api/v1/page_hit"
          trackerDatasource: analytics_events
          syncAuthKey: test-sync-auth
        command: |
          set -eu
          project="${COMPOSE_PROJECT_NAME:-{{ project }}}-analytics"
          override="$(mktemp)"
          trap 'rm -f "$override"' EXIT
          cat >"$override" <<EOF
          services:
            tinybird-local:
              container_name: !reset null
              ports: !override
                - "127.0.0.1:{{ ports.tinybird }}:7181"
            tb-cli:
              container_name: !reset null
            tb-watch:
              container_name: !reset null
            analytics:
              container_name: !reset null
              ports: !override
                - "127.0.0.1:{{ ports.analytics }}:3000"
          networks:
            default:
              name: !override "${project:-ghost-analytics}_default"
          EOF
          docker compose -p "$project" -f compose.dev.yaml -f compose.dev.analytics.yaml -f "$override" up --build --wait tinybird-local tb-cli analytics tb-watch &
          child=$!
          cleanup() {
            docker compose -p "$project" -f compose.dev.yaml -f compose.dev.analytics.yaml -f "$override" down >/dev/null 2>&1 || true
            rm -f "$override"
            wait "$child" 2>/dev/null || true
          }
          trap cleanup INT TERM
          wait "$child"
        ready:
          http: "http://127.0.0.1:{{ ports.analytics }}"
          timeout: 180s
          interval: 2s

  activitypub:
    environments:
      external:
        url: http://127.0.0.1:8080
        exports:
          proxyTarget: 127.0.0.1:8080

  ghost:
    environments:
      sqlite:
        dir: ghost
        prepare: [deps, submodules]
        route:
          protocol: http
          host: 127.0.0.1
          portVar: server__port
          hostVar: server__host
        command: pnpm exec nodemon index.js
        env:
          <<: *ghost_peer_env
          database__client: better-sqlite3
          database__connection__filename: "content/data/ghost-dev-{{ run.id }}.db"
        ready:
          http: "{{ origin }}/ghost/api/admin/site/"
          status: 200
          timeout: 120s
        verify:
          site-api:
            http: "{{ origin }}/ghost/api/admin/site/"
            status: 200
            json:
              site.url: "{{ services.admin?.origin ?? origin }}/"
              site.version:
                $nonEmpty: true
              site.site_uuid:
                $nonEmpty: true
          home-page:
            http: "{{ origin }}/"
            status: 200
            bodyContains:
              - "<title>Ghost</title>"
              - "/assets/built/"
      mysql:
        dir: ghost
        prepare: [deps, submodules]
        dependsOn: [mysql]
        beforeStart: [ensure-mysql-db]
        route:
          protocol: http
          host: 127.0.0.1
          portVar: server__port
          hostVar: server__host
        command: pnpm exec nodemon index.js
        env:
          <<: *ghost_peer_env
          database__client: mysql2
          database__connection__host: "{{ services.mysql.exports.host }}"
          database__connection__port: "{{ services.mysql.exports.port }}"
          database__connection__user: root
          database__connection__password: root
          database__connection__database: "ghost_{{ worktree.dbSlug }}"
        ready:
          http: "{{ origin }}/ghost/api/admin/site/"
          status: 200
          timeout: 120s
        verify:
          site-api:
            http: "{{ origin }}/ghost/api/admin/site/"
            status: 200
            json:
              site.url: "{{ services.admin?.origin ?? origin }}/"
              site.version:
                $nonEmpty: true
              site.site_uuid:
                $nonEmpty: true
          home-page:
            http: "{{ origin }}/"
            status: 200
            bodyContains:
              - "<title>Ghost</title>"
              - "/assets/built/"

  ghost-secondary:
    environments:
      local:
        dir: ghost
        prepare: [deps, submodules]
        dependsOn: [ghost, redis]
        compatibleWith:
          ghost: mysql
        route:
          protocol: http
          host: 127.0.0.1
          portVar: server__port
          hostVar: server__host
        exports:
          postsPublicEnabled: "true"
          tagsPublicEnabled: "true"
          cacheAdapter: Redis
          cacheTtl: "300"
          postsPublicKeyPrefix: "{{ worktree.dbSlug }}:posts-public:"
          tagsPublicKeyPrefix: "{{ worktree.dbSlug }}:tags-public:"
          imageSizesKeyPrefix: "{{ worktree.dbSlug }}:image-sizes:"
        command: pnpm exec nodemon index.js
        env:
          <<: *ghost_peer_env
          database__client: mysql2
          database__connection__host: "{{ services.mysql.exports.host }}"
          database__connection__port: "{{ services.mysql.exports.port }}"
          database__connection__user: root
          database__connection__password: root
          database__connection__database: "ghost_{{ worktree.dbSlug }}"
        ready:
          http: "{{ origin }}/ghost/api/admin/site/"
          status: 200
          timeout: 120s
        verify:
          site-api:
            http: "{{ origin }}/ghost/api/admin/site/"
            status: 200
            json:
              site.url: "{{ services.admin?.origin ?? services.ghost.origin }}/"
              site.version:
                $nonEmpty: true

  admin:
    environments:
      local:
        dir: clients/admin
        prepare: [deps, admin-deps, public-apps-build]
        dependsOn: [ghost]
        route:
          protocol: http
          host: 127.0.0.1
          portVar: GHOST_DEV_PORT
          hostVar: GHOST_DEV_LISTEN
        env:
          GHOST_DEV_HOSTNAME: 127.0.0.1
          GHOST_DEV_BACKEND_PORT: "{{ services.ghost.port }}"
          GHOST_DEV_BACKEND_PORT_2: "{{ services.ghost-secondary?.port ?? null }}"
          GHOST_DEV_KOENIG_WATCH: "{{ services.lexical?.exports.watch ?? null }}"
          ANALYTICS_PROXY_TARGET: "{{ services.analytics?.exports.proxyTarget ?? null }}"
          ACTIVITYPUB_PROXY_TARGET: "{{ services.activitypub?.exports.proxyTarget ?? null }}"
          GHOST_URL: "{{ origin }}/"
        command: pnpm exec vite optimize --logLevel error && pnpm exec vite
        ready:
          tcp: "127.0.0.1:{{ port }}"
          timeout: 60s
        verify:
          admin-shell:
            http: "{{ origin }}/ghost/"
            status: 200
            bodyContains:
              - react-admin
              - /__admin-dev__/
          proxied-site-api:
            http: "{{ origin }}/ghost/api/admin/site/"
            status: 200
            json:
              site.url: "{{ origin }}/"
              site.version:
                $nonEmpty: true
          public-app-portal:
            http: "{{ origin }}/ghost/assets/portal/portal.min.js"
            method: HEAD
            status: 200
            responseHeaders:
              content-type: text/javascript

  public-apps:
    environments:
      watch:
        prepare: [deps]
        command: pnpm nx run-many -t dev --projects=@tryghost/portal,@tryghost/comments-ui,@tryghost/signup-form,@tryghost/sodo-search,@tryghost/announcement-bar,@tryghost/admin-toolbar

  lexical:
    environments:
      watch:
        prepare: [deps]
        exports:
          watch: "1"
        command: pnpm --filter @tryghost/koenig-lexical dev:integrated

  shade:
    environments:
      storybook:
        dir: clients/shade
        prepare: [deps]
        route:
          protocol: http
          host: 127.0.0.1
        command: pnpm exec storybook dev -p {{ port }} -h 127.0.0.1 --no-open
        ready:
          http: "{{ origin }}/"
          status: 200
          timeout: 120s

verify:
  multi-ghost-target-1:
    http: "{{ services.admin.origin }}/ghost/api/admin/site/"
    headers:
      X-Ghost-Target: "1"
    status: 200
    responseHeaders:
      x-ghost-served-by: "1"
    json:
      site.url: "{{ services.admin.origin }}/"
    envFrom: ghost-secondary
  multi-ghost-target-2:
    http: "{{ services.admin.origin }}/ghost/api/admin/site/"
    headers:
      X-Ghost-Target: "2"
    status: 200
    responseHeaders:
      x-ghost-served-by: "2"
    json:
      site.url: "{{ services.admin.origin }}/"
    envFrom: ghost-secondary
```
