---
protocol_version: 1
protocol_commit: 4aad9050bcf03f08eb245d1edf741e80dc99aee9
trial_id: "bed9e84a"
date: "2026-12-24"
project: "ghost"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: null
baseline_runtree_commit: null
repo_url: "https://github.com/TryGhost/Ghost"
repo_commit: "76f6a366ac67fa2c9809d1c3dd2f63020d5c52b3"
repo_license: "MIT"

runtree_version: "0.1.0-alpha.3"
runtree_commit: "4aad9050bcf03f08eb245d1edf741e80dc99aee9"
runtree_dirty: false
binary_sha256: "b675c530b936d4ebd6e01128e507ca3e35c7b6ceaf54b427b2cde6b0659fd208"
config_sha256: "82ab0d57e27452f240c01d947c92e9f0aea81b4b51f047790f82f77f7f3c1aef"
replayable: false
preset: "dev"
selections: {"admin": "local", "ghost": "local", "infra": "docker"}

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

outcome: "pass"
assessment:
  judge_model: antigravity-remote-coordinator
  comparable: true
  blocker_category: null
  first_failed_gate: null
  scenario_passed: null
gap_categories: ["schema-ergonomics", "diagnostic-hint"]
rubric_score: 12
rubric_scores:
  capability_decomposition: 2
  env_and_endpoints: 2
  worktree_isolation: 2
  lifecycle: 2
  verification: 2
  diagnostics: 2

timings_sec:
  turn1_setup: 1193.717
  turn2_presets: 39.0835
  total_agent_setup: 1232.8005
  cold_start: 20.8679
  second_worktree_start: 56.0304

tokens:
  input: 287623
  cache_read: 10736509
  output: 70442
  thinking: 33933
  total: 358065

activity:
  agent_turns: 2
  total_tool_calls: 97
  runtree_cli_calls: 55
  runtree_cli_errors: 12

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

# Eval Report: `ghost` — `fresh` · `bed9e84a`

## 1. Executive Summary & Gate Funnel

- **Overall outcome and first failed assertion:** **Pass, 4/4 gates (`12/12` rubric).** Zero failed assertions. Both `main` (`:4384` Ghost core, `:4385` Admin front-door) and `eval-wt-2` (`:4386` Ghost core, `:4387` Admin front-door) ran concurrently sharing repository-scoped `infra=docker` (MySQL 8.4 + Redis 7.4 + Mailpit), passed `9/9` `verify` checks each, rendered both the public Ghost theme (`/`) and Admin setup shell (`/ghost/`) simultaneously in Chromium with zero uncaught JS errors, initialized theme submodules in `eval-wt-2` automatically (`423ms`), and maintained completely separate MySQL databases (`ghost_dev_main` vs `ghost_dev_eval_wt_2`) with distinct `site_uuid`s verified directly in MySQL `information_schema.PROCESSLIST` and `settings`.
- **Inputs:** Fresh pinned `ghost` (`76f6a366ac67fa2c9809d1c3dd2f63020d5c52b3`, MIT), standard scenario, clean release `runtree 0.1.0-alpha.3` (`4aad9050bcf03f08eb245d1edf741e80dc99aee9`, `runtree_dirty: false`). Host bootstrapped with `scripts/eval-env-setup.sh --all`: Node `v26.15.1`, Corepack `pnpm@12.30.1`, `redis-cli`, Docker `29.10.0` (pre-pulled `compose.dev.yaml` pinned `mysql:8.4.13`, `redis:7.4`, `mailpit`, `tinybird-local`). 30m Turn 1 / 20m Turn 2 timeout budgets.
- **Replay fixture:** None (`fresh` mode).
- **Comparison baseline:** None (`baseline_report: null`). Prior pilot `gh01` (`2026-12-20_ghost_codex-cli-gpt-6-1-terra-gh01.md`) used macOS, dirty build `077da94`, and `codex-cli` / `gpt-6.1-terra`.
- **What Worked Smoothly:** The Setup Agent cleanly navigated Ghost's Nx/pnpm monorepo, Git theme submodules (`tools/scripts/init-submodules.sh`), `nconf` double-underscore overrides (`server__port`, `server__host`, `database__connection__database`, `url`), and Vite front-door (`GHOST_DEV_PORT`, `GHOST_DEV_BACKEND_PORT`). `eval-wt-2` reused `infra=docker` cleanly (`action: "reused"`), initialized submodules and built assets in `56.03s`, and `worktree.preRemove` safely dropped only non-`main` `ghost_dev_<dbSlug>`.
- **Primary Friction / Blockers:** None blocking. Authoring took `1,232.8s` (`358,065` tokens) primarily due to initial Nx/pnpm monorepo build times and 12 CLI errors during iteration (including `x-*` anchor rejection, `interpolate: false` on services, and Vite front-door's HTTP readiness blocking before `ghost2` / 1500ms TTFB timeout).

## 2. Timings, Token Usage & runtree CLI Trajectory

- **Evidence:** Harness `Antigravity CLI (agy 1.6.1)` pinned explicitly to `--model gemini-helium-high` (`thinking_level: high`). Audited Turn 1 and Turn 2 `stream-json` NDJSON logs via `audit_agy.py`: `auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `models: ["gemini-helium-high", "gemini-helium-high"]`, `init.cwd` matched the trial clone, and `<home>/.gemini` had no `runtree` rules or skills. Token counters come from Turn 2's cumulative `result.usage` on `--conversation` resume, verified against disjoint `DONE` `step_update` sums (Turn 1: `input=272,078`, `output=68,722`, `thinking=33,248`, `cache_read=9,526,514`, `total=340,800`; Turn 2: `input=15,545`, `output=1,720`, `thinking=685`, `cache_read=1,209,995`, `total=17,265`; cumulative `total=358,065`). Wall-clock timings: Turn 1 `1193.717s`, Turn 2 `39.0835s`, total `1232.8005s`.
- **Docs & Schema Queries Run by Agent:** Consulted `docs --section authoring`, `docs --schema ReadyCheckConfig`, `docs --schema RuntreeConfig`, `init --json`, `inspect`, `explain`, `doctor --services`, and `start --dry-run` across `55` estimated CLI invocations (`97` total tool calls).
- **runtree Error Codes Hit & Recovery:**
  - `CONFIG_INVALID` (step 68, exit `2`, count: `1`) — Wrote `links` and `ready.tcp` as YAML arrays instead of object/string; fixed immediately from schema hint.
  - `TASK_FAILED` (steps 80, 92, 106, exit `7`, count: `3`) — `ensure-db` initially ran before MySQL finished accepting `127.0.0.1` queries; resolved by adding `SELECT 1` to `infra`'s `ready.command` and `interpolate: false` on `ensure-db`.
  - `SERVICE_READY_TIMEOUT` (steps 96, 112, 148, 158, exit `6`, count: `4`) — First two on `ghost` before DB/boot wiring settled; second two on `admin` (`HTTP GET .../ghost/ timed out during ttfb after 1500ms` because Vite front-door blocks/compiles slowly on first request), resolved cleanly by using `ready.tcp` + full HTTP `verify` checks.
  - `CONFIG_UNKNOWN_FIELD` (steps 130 and 138, exit `2`, count: `2`) — Top-level `x-ghost-env`/`x-ghost-launch` anchor keys (inlined under `ghost.environments.local`) and `interpolate: false` on a service environment (switched to `$$` shell escaping).
  - Additional exit `6` / `2` intermediate validation errors (steps 116 and 134, count: `2`) during multi-Ghost/Compose iteration; all resolved cleanly.

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- **Explicit Selection Tested:** Setup Agent live-verified `infra=docker ghost=local admin=local` (`9/9`) and multi-Ghost `infra=docker ghost=local ghost2=local admin=local` (including `X-Ghost-Target: 2` → `x-ghost-served-by: 2`) in Turn 1 before adding presets.
- **Preset Tested:** `dev` (`defaultPreset`: `infra=docker`, `ghost=local`, `admin=local`).
- **Main and linked checks:** Stopped Setup Agent's daemon before Gate 2 (`daemon status --json` confirmed `running: false`).
  - `main` (`id: d97f2f2e3a36`): cold-started in `20.8679s` (all 5 `prepare` tasks skipped in `2–5ms`, `ensure-db` `274ms`), listeners strictly on loopback (`ghost` `127.0.0.1:4384`, `admin` `127.0.0.1:4385`/`[::1]:4385`, shared `infra` MySQL `:3306`, Redis `:6379`, Mailpit `:8025`), still running after `5s`, `verify --json` passed `9/9`.
  - Independent oracle on `main` (`independent_oracle_main: true`): `GET http://127.0.0.1:4385/` returned `200` (`22,720` bytes, rendered Ghost theme), `GET http://127.0.0.1:4385/ghost/` returned `200` (`1,799` bytes), `GET /ghost/api/admin/site/` returned `url: "http://127.0.0.1:4385/"`, `version: "6.85"`, `site_uuid: "f4842ae7-0a9c-49c8-8c2a-8f3e85de6c35"`. MySQL contained `ghost_dev_main` (`120` tables) with 6 active connections in `information_schema.PROCESSLIST`.
  - `eval-wt-2` (`id: 93f64451923a`): `git submodule status` before start confirmed both `casper` and `source` uninitialized (`-`); `wt new eval-wt-2` + `start -w eval-wt-2` completed in `56.0304s` (`infra` `action: "reused"`, `bootstrap` `3.4s`, `init-submodules` `423ms`, `build-ghost-assets` `5.9s`, `build-admin-deps` `2.6s`, `build-public-apps` `2.3s`, `ensure-db` `222ms`), listening on `127.0.0.1:4386` (`ghost`) and `127.0.0.1:4387` (`admin`), `activeDeploymentCount: 2`, and `verify` passed `9/9` on **both** `main` and `eval-wt-2`.
  - Simultaneous oracle on `main` + `eval-wt-2`:
    - `main` (`http://127.0.0.1:4385`) returned `site_uuid: f4842ae7-0a9c-49c8-8c2a-8f3e85de6c35`, while `eval-wt-2` (`http://127.0.0.1:4387`) returned `site_uuid: 07993c55-202f-484b-b482-a29b5f66c08c`.
    - MySQL `SHOW DATABASES LIKE 'ghost_dev_%'` showed both `ghost_dev_main` and `ghost_dev_eval_wt_2`; `information_schema.PROCESSLIST` confirmed active connections to **both** databases simultaneously; `SELECT value FROM ghost_dev_<slug>.settings WHERE key='site_uuid'` matched each checkout's live HTTP API `site_uuid` identically.
    - Chromium simultaneously loaded all four URLs (`:4385/`, `:4385/ghost/`, `:4387/`, `:4387/ghost/`) in clean tabs (`HTTP 200`, rendered `"Ghost"` theme with `"Thoughts, stories and ideas"` / `"Coming soon"` on both `/` roots, and `"Ghost Admin - Ghost"` `"Welcome to Ghost."` setup shell on both `/ghost/` routes) with zero uncaught JS exceptions (only expected unauthenticated `403`s on `/ghost/api/admin/{users/me,settings,config}/` prior to setup).
  - Git audits confirmed `HEAD` remained `76f6a366ac67fa2c9809d1c3dd2f63020d5c52b3`, empty `git diff`, `?? runtree.yaml` only in `main`, and clean working tree in `eval-wt-2`.
- **Other workflows:** Multi-Ghost (`ghost2=local` with `X-Ghost-Target: 2`) was live-verified in Turn 1; optional `publicApps`, `lexical`, `analytics`, `storage`, `mail`, and `upgrades` overlays were modeled and preview-verified.
- **Optional scenario and teardown:** Standard scenario. `wt rm eval-wt-2 --force --json` executed `worktree.preRemove` (safely dropping `ghost_dev_eval_wt_2` while preserving `ghost_dev_main`), `stop --all --json` and `daemon stop --json` stopped all processes and containers (`running: false`), and `docker compose -f compose.dev.yaml down -v` tore down the Compose stack. Post-teardown `ps`, `ss -tulpn`, and `docker ps -a` verified zero surviving processes, listeners, or containers; two named volumes from upstream `compose.dev.yaml` (`ghost-dev_mysql-data`, `ghost-dev_redis-data`) were removed during post-Tier-2 Docker volume prune.
- **Isolation & Sharing Observations:** Shared repository-scoped MySQL/Redis/Mailpit (`infra=docker`, cleanly reused across worktrees) paired with distinct dynamic ports (`4384`/`4385` vs `4386`/`4387`), distinct Ghost/Admin PIDs, distinct MySQL schemas (`ghost_dev_main` vs `ghost_dev_eval_wt_2`, verified via `PROCESSLIST` and `site_uuid`), worktree-scoped SMTP auth users, and safe non-`main` `preRemove` DB teardown.

## 4. Qualitative Rubric

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Capability Decomposition | 2 | Modeled `infra`, `ghost`, `ghost2`, `admin`, `publicApps`, `lexical`, `analytics`, `storage`, `mail`, and `upgrades` with `dev` (`defaultPreset`) and documented exclusions (`dev:docker` privileged ports, `dev:stripe` Funnel). |
| 2 | Non-Invasive Env & Endpoint Wiring | 2 | Zero tracked diffs; clean `nconf` overrides (`server__port`, `server__host`, `database__connection__database`, `url`), Vite front-door wiring (`GHOST_DEV_PORT`, `GHOST_DEV_BACKEND_PORT`), and `mailpit`/`site` links. |
| 3 | Worktree & State Isolation | 2 | Repo-shared `infra=docker` reused across worktrees, isolated MySQL databases (`ghost_dev_{{ worktree.dbSlug }}`, verified distinct active connections and `site_uuid`s), automatic `init-submodules`, and guarded `preRemove` DB drop. |
| 4 | Idempotent Lifecycle Tasks & Checks | 2 | Five availability-checked `prepare` tasks (`2–5ms` warm skip, `56s` full linked-worktree bootstrap) plus idempotent `beforeStart` `ensure-db` (`222–274ms`) and `INT`/`TERM` Compose cleanup traps. |
| 5 | Readiness & Verification Depth | 2 | `9/9` verify suite covering Mailpit API, Redis PING, MySQL `SELECT 1`, direct & proxied `/ghost/api/admin/site/` (`site.url == {{ origin }}/`), `/ghost/`, `/`, and Portal/Announcement Bar UMD assets. |
| 6 | Docs & Diagnostic Efficiency | 2 | Resolved all 12 CLI errors across a complex Nx/pnpm/Docker/submodule monorepo without editing any app source files, achieving a full 4/4 concurrent pass. |

## 5. runtree Product Gaps & Improvement Ideas

- **`[schema-ergonomics]` Top-level `x-*` YAML anchor extension keys & `interpolate: false` on services:** Second trial (after `koel` `e55e6ee4`) where the Setup Agent tried top-level `x-*` YAML anchor blocks (`x-ghost-env`, `x-ghost-launch`, step 130) and hit `CONFIG_UNKNOWN_FIELD`; also attempted `interpolate: false` on a service environment (step 138), where it is currently only supported on `tasks`. Supporting `x-*` extension keys and `interpolate: false` on services (or documenting the distinction clearly) would cut authoring friction on shell-heavy configs.
- **`[diagnostic-hint]` Fixed `1500ms` per-probe TTFB timeout on `ready.http`:** Steps 148 and 158 timed out on `admin`'s `ready.http` because Vite's first request exceeded `1500ms` TTFB (`HTTP GET .../ghost/ timed out during ttfb after 1500ms`), forcing a switch to `ready.tcp`. Allowing a configurable per-probe `requestTimeout` on `ready.http` (or raising/documenting the `1500ms` per-probe cap) would help slow cold-compiling dev servers.

## 6. Authored `runtree.yaml`

Prerequisites for replay: Node.js `26.15.1` + `pnpm@12.30.1`, `redis-cli`, Git access for theme submodules (`casper`, `source`), and Docker with Compose v2 (`mysql:8.4.13`, `redis:7.4`, `mailpit`). No secrets or `.env` files are required for `dev`.

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: ghost
defaultPreset: dev
presets:
  # Ghost Core, Admin, and backing infrastructure (MySQL, Redis, Mailpit) from compose.dev.yaml.
  dev:
    infra: docker
    ghost: local
    admin: local
routing:
  mode: direct
  host: 127.0.0.1

worktree:
  # Drop only this linked worktree's isolated database if MySQL is running.
  preRemove:
    - |
      db="ghost_dev_{{ worktree.dbSlug }}"
      case "$db" in
        ghost_dev_main|"") exit 0 ;;
      esac
      docker compose -f compose.dev.yaml exec -T -e MYSQL_PWD="${MYSQL_ROOT_PASSWORD:-root}" mysql \
        mysql -h 127.0.0.1 -uroot -e "DROP DATABASE IF EXISTS \`${db}\`;" >/dev/null 2>&1 || true

tasks:
  bootstrap:
    scope: worktree
    timeout: 15m
    # Availability check only: confirms node_modules exists, not lockfile consistency.
    check: test -d node_modules && test -f node_modules/.modules.yaml
    command: pnpm install --frozen-lockfile

  init-submodules:
    scope: worktree
    timeout: 5m
    # Availability check only: confirms default theme submodules are populated.
    check: test -f ghost/content/themes/casper/package.json && test -f ghost/content/themes/source/package.json
    command: bash tools/scripts/init-submodules.sh

  build-ghost-assets:
    scope: worktree
    timeout: 5m
    # Availability check only: confirms generated card manifest and CSS exist.
    check: test -f ghost/core/frontend/public/cards.manifest.json && test -f ghost/core/frontend/public/ghost.min.css
    command: pnpm --filter ghost build:assets

  build-admin-deps:
    scope: worktree
    timeout: 10m
    # Availability check only: confirms Admin's workspace editor/selector builds exist.
    check: test -f koenig/koenig-lexical/dist/koenig-lexical.js && test -f koenig/kg-unsplash-selector/dist/index.es.js
    command: pnpm nx run @tryghost/admin:build:dev

  build-public-apps:
    scope: worktree
    timeout: 10m
    # Availability check only: confirms all six public app UMD bundles exist.
    check: |
      test -f clients/portal/umd/portal.min.js &&
      test -f clients/comments-ui/umd/comments-ui.min.js &&
      test -f clients/signup-form/umd/signup-form.min.js &&
      test -f clients/sodo-search/umd/sodo-search.min.js &&
      test -f clients/announcement-bar/umd/announcement-bar.min.js &&
      test -f clients/admin-toolbar/umd/admin-toolbar.min.js
    command: pnpm nx run-many -t build -p @tryghost/portal,@tryghost/comments-ui,@tryghost/signup-form,@tryghost/sodo-search,@tryghost/announcement-bar,@tryghost/admin-toolbar

  ensure-db:
    scope: worktree
    timeout: 30s
    envFrom: ghost
    interpolate: false
    command: |
      docker compose -f compose.dev.yaml exec -T -e MYSQL_PWD="${MYSQL_ROOT_PASSWORD:-root}" mysql \
        mysql -h 127.0.0.1 -uroot -e "CREATE DATABASE IF NOT EXISTS \`${database__connection__database}\`;"

services:
  infra:
    environments:
      docker:
        scope: repository
        envPassthrough: [COMPOSE_PROJECT_NAME]
        command: |
          set -eu
          child=""
          cleanup() {
            [ -n "$child" ] && kill "$child" 2>/dev/null || true
            docker compose -f compose.dev.yaml stop --timeout 10 mysql redis mailpit >/dev/null 2>&1 || true
          }
          trap cleanup EXIT INT TERM
          docker compose -f compose.dev.yaml up -d --wait mysql redis mailpit
          docker compose -f compose.dev.yaml logs -f --tail=20 mysql redis mailpit &
          child=$!
          wait "$child"
        exports:
          mysqlHost: 127.0.0.1
          mysqlPort: 3306
          redisHost: 127.0.0.1
          redisPort: 6379
          smtpHost: 127.0.0.1
          smtpPort: 1025
          mailpitUrl: http://127.0.0.1:8025
        links:
          mailpit:
            label: Mailpit
            url: http://127.0.0.1:8025
        ready:
          timeout: 180s
          http: http://127.0.0.1:8025/api/v1/info
          command: |
            redis-cli -h 127.0.0.1 -p 6379 ping | grep -qx PONG &&
            docker compose -f compose.dev.yaml exec -T -e MYSQL_PWD="${MYSQL_ROOT_PASSWORD:-root}" mysql \
              mysql -h 127.0.0.1 -uroot -e "SELECT 1" >/dev/null 2>&1
        verify:
          mailpit-api:
            http: http://127.0.0.1:8025/api/v1/info
            status: 200
            json:
              Version:
                $nonEmpty: true
          redis-ping:
            command: redis-cli -h 127.0.0.1 -p 6379 ping | grep -qx PONG
          mysql-ping:
            command: |
              docker compose -f compose.dev.yaml exec -T -e MYSQL_PWD="${MYSQL_ROOT_PASSWORD:-root}" mysql \
                mysql -h 127.0.0.1 -uroot -N -e "SELECT 1" | grep -qx 1

  ghost:
    environments:
      local:
        scope: run
        dir: ghost
        envPassthrough:
          - COMPOSE_PROJECT_NAME
          - MAILGUN_API_KEY
          - MAILGUN_DOMAIN
          - MAILGUN_FROM
          - MAILGUN_API_URL
          - MAILGUN_BASE_URL
          - S3_ACCESS_KEY
          - S3_SECRET_KEY
          - TINYBIRD_SYNC_AUTH
        prepare: [bootstrap, init-submodules, build-ghost-assets]
        dependsOn: [infra]
        route:
          mode: direct
          host: 127.0.0.1
          portVar: server__port
          hostVar: server__host
          link: false
        beforeStart: [ensure-db]
        command: &ghost-launch-command |
          set -eu
          if [ "$${mail__transport:-SMTP}" = "mailgun" ]; then
            if [ -z "$${MAILGUN_API_KEY:-}" ] || [ -z "$${MAILGUN_DOMAIN:-}" ]; then
              echo "Set MAILGUN_API_KEY and MAILGUN_DOMAIN for mail=mailgun" >&2
              exit 1
            fi
            unset mail__options__host mail__options__port mail__options__auth__user mail__options__auth__pass
            export mail__from="$${MAILGUN_FROM:-postmaster@$${MAILGUN_DOMAIN}}"
            export mail__options__url="$${MAILGUN_API_URL:-https://api.mailgun.net}"
            export mail__options__auth__api_key="$MAILGUN_API_KEY"
            export mail__options__auth__domain="$MAILGUN_DOMAIN"
            export bulkEmail__mailgun__apiKey="$MAILGUN_API_KEY"
            export bulkEmail__mailgun__domain="$MAILGUN_DOMAIN"
            export bulkEmail__mailgun__baseUrl="$${MAILGUN_BASE_URL:-https://api.mailgun.net/v3}"
          fi
          if [ "$${storage__media__adapter:-}" = "S3Storage" ]; then
            export storage__S3Storage__accessKeyId="$${S3_ACCESS_KEY:-s3-user}"
            export storage__S3Storage__secretAccessKey="$${S3_SECRET_KEY:-s3-pass}"
          fi
          if [ "$${analytics__enabled:-}" = "true" ]; then
            if [ -n "$${tinybird__tracker__endpoint:-}" ]; then
              export tinybird__tracker__endpoint="$${url%/}$${tinybird__tracker__endpoint}"
            fi
            project_name="$${COMPOSE_PROJECT_NAME:-ghost-dev}"
            vol=$(docker volume ls -q | grep -E "^$${project_name}_shared-config$" | head -n 1 || true)
            if [ -n "$vol" ]; then
              eval "$(docker run --rm -v "$${vol}:/c:ro" --entrypoint sh redis:7.4 -c '
                if [ -f /c/.env.tinybird ]; then
                  sed -n "s/^TINYBIRD_WORKSPACE_ID=/export tinybird__workspaceId=/p; s/^TINYBIRD_ADMIN_TOKEN=/export tinybird__adminToken=/p" /c/.env.tinybird
                fi
              ' 2>/dev/null || true)"
            fi
          fi
          exec pnpm exec nodemon index.js
        env: &ghost-shared-env
          NODE_ENV: development
          url: "{{ services.admin.origin }}/"
          database__client: mysql2
          database__connection__host: "{{ services.infra.exports.mysqlHost }}"
          database__connection__port: "{{ services.infra.exports.mysqlPort }}"
          database__connection__user: root
          database__connection__password: "${MYSQL_ROOT_PASSWORD:-root}"
          database__connection__database: "ghost_dev_{{ worktree.dbSlug }}"
          mail__transport: "{{ services.mail?.exports.transport ?? 'SMTP' }}"
          mail__options__host: "{{ services.infra.exports.smtpHost }}"
          mail__options__port: "{{ services.infra.exports.smtpPort }}"
          mail__options__auth__user: "{{ worktree.slug }}"
          mail__options__auth__pass: dev
          bulkEmail__mailgun__apiKey: "{{ services.mail?.exports.bulkApiKey ?? null }}"
          bulkEmail__mailgun__domain: "{{ services.mail?.exports.bulkDomain ?? null }}"
          bulkEmail__mailgun__baseUrl: "{{ services.mail?.exports.bulkBaseUrl ?? null }}"
          adapters__cache__Redis__host: "{{ services.infra.exports.redisHost }}"
          adapters__cache__Redis__port: "{{ services.infra.exports.redisPort }}"
          hostSettings__postsPublicCache__enabled: "{{ services.ghost2?.exports.cacheEnabled ?? null }}"
          adapters__cache__postsPublic__adapter: "{{ services.ghost2?.exports.cacheAdapter ?? null }}"
          adapters__cache__postsPublic__keyPrefix: "{{ services.ghost2?.exports.postsPrefix ?? null }}"
          adapters__cache__postsPublic__ttl: "{{ services.ghost2?.exports.cacheTtl ?? null }}"
          hostSettings__tagsPublicCache__enabled: "{{ services.ghost2?.exports.cacheEnabled ?? null }}"
          adapters__cache__tagsPublic__adapter: "{{ services.ghost2?.exports.cacheAdapter ?? null }}"
          adapters__cache__tagsPublic__keyPrefix: "{{ services.ghost2?.exports.tagsPrefix ?? null }}"
          adapters__cache__tagsPublic__ttl: "{{ services.ghost2?.exports.cacheTtl ?? null }}"
          adapters__cache__imageSizes__adapter: "{{ services.ghost2?.exports.cacheAdapter ?? null }}"
          adapters__cache__imageSizes__keyPrefix: "{{ services.ghost2?.exports.imageSizesPrefix ?? null }}"
          adapters__cache__imageSizes__ttl: "{{ services.ghost2?.exports.cacheTtl ?? null }}"
          analytics__enabled: "{{ services.analytics?.exports.enabled ?? null }}"
          analytics__url: "{{ services.analytics?.exports.analyticsUrl ?? null }}"
          TB_HOST: "{{ services.analytics?.exports.tinybirdUrl ?? null }}"
          TB_LOCAL_HOST: "{{ services.analytics?.exports.tinybirdHost ?? null }}"
          tinybird__stats__endpoint: "{{ services.analytics?.exports.tinybirdUrl ?? null }}"
          tinybird__stats__endpointBrowser: "{{ services.analytics?.exports.tinybirdUrl ?? null }}"
          tinybird__tracker__endpoint: "{{ services.analytics?.exports.trackerPath ?? null }}"
          tinybird__tracker__datasource: "{{ services.analytics?.exports.trackerDatasource ?? null }}"
          tinybird__sync_auth_key: "{{ services.analytics?.exports.syncAuthKey ?? null }}"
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
          storage__S3Storage__multipartUploadThresholdBytes: "{{ services.storage?.exports.multipartBytes ?? null }}"
          storage__S3Storage__multipartChunkSizeBytes: "{{ services.storage?.exports.multipartBytes ?? null }}"
          urls__media: "{{ services.storage?.exports.mediaUrl ?? null }}"
          urls__files: "{{ services.storage?.exports.filesUrl ?? null }}"
          adapters__upgrade__active: "{{ services.upgrades?.exports.adapter ?? null }}"
          adapters__upgrade__HttpUpgradeAdapter__url: "{{ services.upgrades?.exports.url ?? null }}"
          queryParameterFiltering__enabled: "${QUERY_PARAMETER_FILTERING_ENABLED:-true}"
          portal__url: /ghost/assets/portal/portal.min.js
          comments__url: /ghost/assets/comments-ui/comments-ui.min.js
          sodoSearch__url: /ghost/assets/sodo-search/sodo-search.min.js
          sodoSearch__styles: /ghost/assets/sodo-search/main.css
          signupForm__url: /ghost/assets/signup-form/signup-form.min.js
          announcementBar__url: /ghost/assets/announcement-bar/announcement-bar.min.js
          adminToolbar__url: /ghost/assets/admin-toolbar/admin-toolbar.min.js
        ready:
          timeout: 180s
          http: "{{ internalUrl }}/ghost/api/admin/site/"
        verify:
          site-api:
            http: "{{ internalUrl }}/ghost/api/admin/site/"
            status: 200
            json:
              site.url: "{{ services.admin.origin }}/"
              site.version:
                $nonEmpty: true
              site.title:
                $nonEmpty: true

  ghost2:
    environments:
      local:
        scope: run
        dir: ghost
        envPassthrough:
          - COMPOSE_PROJECT_NAME
          - MAILGUN_API_KEY
          - MAILGUN_DOMAIN
          - MAILGUN_FROM
          - MAILGUN_API_URL
          - MAILGUN_BASE_URL
          - S3_ACCESS_KEY
          - S3_SECRET_KEY
          - TINYBIRD_SYNC_AUTH
        prepare: [bootstrap, init-submodules, build-ghost-assets]
        dependsOn: [infra, ghost]
        route:
          mode: direct
          host: 127.0.0.1
          portVar: server__port
          hostVar: server__host
          link: false
        exports:
          cacheEnabled: "true"
          cacheAdapter: Redis
          cacheTtl: "300"
          postsPrefix: "{{ worktree.dbSlug }}:posts-public:"
          tagsPrefix: "{{ worktree.dbSlug }}:tags-public:"
          imageSizesPrefix: "{{ worktree.dbSlug }}:image-sizes:"
        command: *ghost-launch-command
        env:
          <<: *ghost-shared-env
        ready:
          timeout: 180s
          http: "{{ internalUrl }}/ghost/api/admin/site/"
        verify:
          site-api:
            http: "{{ internalUrl }}/ghost/api/admin/site/"
            status: 200
            json:
              site.url: "{{ services.admin.origin }}/"
              site.version:
                $nonEmpty: true
          front-door-routing:
            http: "{{ services.admin.origin }}/ghost/api/admin/site/"
            headers:
              X-Ghost-Target: "2"
            status: 200
            responseHeaders:
              x-ghost-served-by: "2"
            json:
              site.url: "{{ services.admin.origin }}/"

  admin:
    environments:
      local:
        scope: run
        dir: clients/admin
        envPassthrough:
          - ACTIVITYPUB_PROXY_TARGET
          - ANALYTICS_PROXY_TARGET
        prepare: [bootstrap, build-admin-deps, build-public-apps]
        dependsOn: [ghost]
        route:
          mode: direct
          host: 127.0.0.1
          portVar: GHOST_DEV_PORT
          hostVar: GHOST_DEV_LISTEN
          path: /ghost/
        links:
          site:
            label: Ghost Site
            url: "{{ origin }}/"
        command: pnpm exec vite optimize --logLevel error && pnpm exec vite
        env:
          GHOST_DEV_HOSTNAME: "{{ hostname }}"
          GHOST_DEV_BACKEND_PORT: "{{ services.ghost.port }}"
          GHOST_DEV_BACKEND_PORT_2: "{{ services.ghost2?.port ?? null }}"
          GHOST_DEV_KOENIG_WATCH: "{{ services.lexical?.exports.koenigWatch ?? null }}"
          ANALYTICS_PROXY_TARGET: "{{ services.analytics?.exports.proxyTarget ?? null }}"
          GHOST_URL: "{{ origin }}/"
        ready:
          timeout: 120s
          # Vite blocks HTTP until every configured Ghost (including optional ghost2)
          # answers, so readiness checks the listener and verify checks full HTTP responses.
          tcp: "127.0.0.1:{{ port }}"
        verify:
          admin-html:
            http: "{{ origin }}/ghost/"
            status: 200
            bodyContains: ["/__admin-dev__/"]
          site-home:
            http: "{{ origin }}/"
            status: 200
            bodyContains: ["Ghost"]
          proxied-site-api:
            http: "{{ origin }}/ghost/api/admin/site/"
            status: 200
            json:
              site.url: "{{ origin }}/"
              site.version:
                $nonEmpty: true
          portal-asset:
            http: "{{ origin }}/ghost/assets/portal/portal.min.js"
            method: HEAD
            status: 200
          public-asset:
            http: "{{ origin }}/ghost/assets/announcement-bar/announcement-bar.min.js"
            status: 200

  publicApps:
    environments:
      watch:
        scope: run
        prepare: [bootstrap]
        requires: [admin]
        command: pnpm nx run-many -t dev -p @tryghost/portal,@tryghost/comments-ui,@tryghost/signup-form,@tryghost/sodo-search,@tryghost/announcement-bar,@tryghost/admin-toolbar

  lexical:
    environments:
      watch:
        scope: run
        prepare: [bootstrap]
        requires: [admin]
        exports:
          koenigWatch: "1"
        command: pnpm nx run @tryghost/koenig-lexical:dev:integrated

  analytics:
    environments:
      docker:
        scope: repository
        envPassthrough: [COMPOSE_PROJECT_NAME, TINYBIRD_SYNC_AUTH]
        command: |
          set -eu
          child=""
          cleanup() {
            [ -n "$child" ] && kill "$child" 2>/dev/null || true
            docker compose -f compose.dev.yaml -f compose.dev.analytics.yaml stop --timeout 10 analytics tb-watch tinybird-local >/dev/null 2>&1 || true
          }
          trap cleanup EXIT INT TERM
          docker compose -f compose.dev.yaml -f compose.dev.analytics.yaml up -d --build --wait --no-deps tinybird-local
          docker compose -f compose.dev.yaml -f compose.dev.analytics.yaml up --build --no-deps tb-cli
          docker compose -f compose.dev.yaml -f compose.dev.analytics.yaml up -d --build --wait --no-deps analytics
          docker compose -f compose.dev.yaml -f compose.dev.analytics.yaml up -d --build --no-deps tb-watch
          docker compose -f compose.dev.yaml -f compose.dev.analytics.yaml logs -f --tail=20 analytics tinybird-local tb-watch &
          child=$!
          wait "$child"
        exports:
          enabled: "true"
          analyticsUrl: http://127.0.0.1:7182
          proxyTarget: 127.0.0.1:7182
          tinybirdUrl: http://127.0.0.1:7181
          tinybirdHost: 127.0.0.1
          trackerPath: /.ghost/analytics/api/v1/page_hit
          trackerDatasource: analytics_events
          syncAuthKey: test-sync-auth
        links:
          tinybird:
            label: Tinybird Local
            url: http://127.0.0.1:7181
          analyticsProxy:
            label: Analytics Proxy
            url: http://127.0.0.1:7182
        ready:
          timeout: 300s
          http: http://127.0.0.1:7181/v0/health
          command: node -e "fetch('http://127.0.0.1:7182').then(r=>process.exit(r.status<500?0:1)).catch(()=>process.exit(1))"
        verify:
          tinybird-health:
            http: http://127.0.0.1:7181/v0/health
            status: 200
          analytics-proxy:
            command: node -e "fetch('http://127.0.0.1:7182').then(r=>process.exit(r.status<500?0:1)).catch(()=>process.exit(1))"

      local-proxy:
        scope: repository
        envPassthrough: [COMPOSE_PROJECT_NAME, ANALYTICS_PROXY_TARGET, TINYBIRD_SYNC_AUTH]
        command: |
          set -eu
          child=""
          cleanup() {
            [ -n "$child" ] && kill "$child" 2>/dev/null || true
            docker compose -f compose.dev.yaml -f compose.dev.analytics.yaml stop --timeout 10 tb-watch tinybird-local >/dev/null 2>&1 || true
          }
          trap cleanup EXIT INT TERM
          docker compose -f compose.dev.yaml -f compose.dev.analytics.yaml up -d --build --wait --no-deps tinybird-local
          docker compose -f compose.dev.yaml -f compose.dev.analytics.yaml up --build --no-deps tb-cli
          docker compose -f compose.dev.yaml -f compose.dev.analytics.yaml up -d --build --no-deps tb-watch
          docker compose -f compose.dev.yaml -f compose.dev.analytics.yaml logs -f --tail=20 tinybird-local tb-watch &
          child=$!
          wait "$child"
        exports:
          enabled: "true"
          analyticsUrl: http://127.0.0.1:3000
          proxyTarget: 127.0.0.1:3000
          tinybirdUrl: http://127.0.0.1:7181
          tinybirdHost: 127.0.0.1
          trackerPath: /.ghost/analytics/api/v1/page_hit
          trackerDatasource: analytics_events
          syncAuthKey: test-sync-auth
        links:
          tinybird:
            label: Tinybird Local
            url: http://127.0.0.1:7181
        ready:
          timeout: 300s
          http: http://127.0.0.1:7181/v0/health
        verify:
          tinybird-health:
            http: http://127.0.0.1:7181/v0/health
            status: 200

  storage:
    environments:
      s3:
        scope: repository
        envPassthrough: [COMPOSE_PROJECT_NAME]
        command: |
          set -eu
          child=""
          cleanup() {
            [ -n "$child" ] && kill "$child" 2>/dev/null || true
            docker compose -f compose.dev.yaml -f compose.dev.storage.yaml stop --timeout 10 versitygw >/dev/null 2>&1 || true
          }
          trap cleanup EXIT INT TERM
          docker compose -f compose.dev.yaml -f compose.dev.storage.yaml up -d --wait --no-deps versitygw
          docker compose -f compose.dev.yaml -f compose.dev.storage.yaml up --no-deps versitygw-setup
          docker compose -f compose.dev.yaml -f compose.dev.storage.yaml logs -f --tail=20 versitygw &
          child=$!
          wait "$child"
        exports:
          adapter: S3Storage
          mediaPrefix: content/media
          filesPrefix: content/files
          imagesPrefix: content/images
          bucket: ghost-dev
          region: us-east-1
          tenantPrefix: ab/ab1234567890abcdef1234567890abcd
          forcePathStyle: "true"
          cdnUrl: http://127.0.0.1:9000/ghost-dev
          endpoint: http://127.0.0.1:9000
          multipartBytes: "10485760"
          mediaUrl: http://127.0.0.1:9000/ghost-dev/ab/ab1234567890abcdef1234567890abcd
          filesUrl: http://127.0.0.1:9000/ghost-dev/ab/ab1234567890abcdef1234567890abcd
        links:
          webui:
            label: VersityGW WebUI
            url: http://127.0.0.1:9001
        ready:
          timeout: 180s
          http: http://127.0.0.1:9001
        verify:
          webui:
            http: http://127.0.0.1:9001
            status: 200
          bucket-api:
            command: node -e "fetch('http://127.0.0.1:9000/ghost-dev?list-type=2').then(r=>process.exit(r.status<500?0:1)).catch(()=>process.exit(1))"

  mail:
    environments:
      fake-mailgun:
        scope: repository
        dependsOn: [infra]
        envPassthrough: [COMPOSE_PROJECT_NAME]
        command: |
          set -eu
          child=""
          cleanup() {
            [ -n "$child" ] && kill "$child" 2>/dev/null || true
            docker compose -f compose.dev.yaml -f compose.dev.fake-mailgun.yaml stop --timeout 10 fake-mailgun >/dev/null 2>&1 || true
          }
          trap cleanup EXIT INT TERM
          docker compose -f compose.dev.yaml -f compose.dev.fake-mailgun.yaml up -d --build --wait --no-deps fake-mailgun
          docker compose -f compose.dev.yaml -f compose.dev.fake-mailgun.yaml logs -f --tail=20 fake-mailgun &
          child=$!
          wait "$child"
        exports:
          transport: SMTP
          bulkApiKey: fake-mailgun-api-key
          bulkDomain: fake.mailgun.test
          bulkBaseUrl: http://127.0.0.1:4010/v3
        ready:
          timeout: 180s
          http: http://127.0.0.1:4010/v3/fake.mailgun.test/events
        verify:
          events-api:
            http: http://127.0.0.1:4010/v3/fake.mailgun.test/events
            status: 200

      mailgun:
        exports:
          transport: mailgun
          bulkApiKey: null
          bulkDomain: null
          bulkBaseUrl: null
        prerequisites:
          mailgun-credentials:
            command: test -n "${MAILGUN_API_KEY:-}" && test -n "${MAILGUN_DOMAIN:-}"
            hint: Export MAILGUN_API_KEY and MAILGUN_DOMAIN (see .env.example) before using mail=mailgun.

  upgrades:
    environments:
      fake:
        scope: repository
        envPassthrough:
          - COMPOSE_PROJECT_NAME
          - FAKE_UPGRADES_FROM
          - FAKE_UPGRADES_TO
          - FAKE_UPGRADES_OUTCOME
          - FAKE_UPGRADES_AVAILABILITY
          - FAKE_UPGRADES_STAGE_MS
          - FAKE_UPGRADES_BACKUP
        command: |
          set -eu
          child=""
          cleanup() {
            [ -n "$child" ] && kill "$child" 2>/dev/null || true
            docker compose -f compose.dev.yaml -f compose.dev.fake-upgrades.yaml stop --timeout 10 fake-upgrades >/dev/null 2>&1 || true
          }
          trap cleanup EXIT INT TERM
          docker compose -f compose.dev.yaml -f compose.dev.fake-upgrades.yaml up -d --build --wait --no-deps fake-upgrades
          docker compose -f compose.dev.yaml -f compose.dev.fake-upgrades.yaml logs -f --tail=20 fake-upgrades &
          child=$!
          wait "$child"
        exports:
          adapter: HttpUpgradeAdapter
          url: http://127.0.0.1:4011
        ready:
          timeout: 180s
          http: http://127.0.0.1:4011/v1
        verify:
          upgrades-api:
            http: http://127.0.0.1:4011/v1
            status: 200
```
