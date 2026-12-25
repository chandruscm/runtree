---
protocol_version: 1
protocol_commit: 8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913
trial_id: "23450dd9"
date: "2026-12-25"
project: "koel"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: "2026-12-23_koel_antigravity-gemini-helium-high-e55e6ee4.md"
baseline_runtree_commit: "4aad9050bcf03f08eb245d1edf741e80dc99aee9"
repo_url: "https://github.com/koel/koel"
repo_commit: "daaaeb3ae088d6ef664e6a2b3578f6126983e8da"
repo_license: "MIT"

runtree_version: "0.1.0-alpha.3"
runtree_commit: "8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913"
runtree_dirty: false
binary_sha256: "23bd84262b3a534d96774a1ea82989e5a274e77b3879dfbd585e1263cd89291e"
config_sha256: "cbbdb3cf2991980c2bf325b7dbf8c05994eb65a7af7a1bbfe3362d113035cd76"
replayable: false
preset: "local"
selections: {"app": "local", "db": "sqlite", "vite": "dev"}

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
  turn1_setup: 475.7168
  turn2_presets: 20.3233
  total_agent_setup: 496.0401
  cold_start: 6.428
  second_worktree_start: 47.109

tokens:
  input: 228340
  cache_read: 6584097
  output: 50803
  thinking: 27452
  total: 279143

activity:
  agent_turns: 2
  total_tool_calls: 98
  runtree_cli_calls: 82
  runtree_cli_errors: 1

verification:
  main_configured: 3
  main_passed: 3
  linked_configured: 3
  linked_passed: 3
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

# Eval Report: `koel` — `fresh` · `23450dd9`

## 1. Executive Summary & Gate Funnel

- **Overall outcome and first failed assertion:** **Pass, 4/4 gates (`12/12` rubric).** Zero failed assertions. Both `main` (`app=127.0.0.1:5567`, `vite=127.0.0.1:5568`, run `016bd8474450`) and `eval-wt-2` (`app=127.0.0.1:5569`, `vite=127.0.0.1:5570`, run `50f8c945e254`) ran concurrently with per-worktree `public/hot` files matching each live Vite origin, HTML asset references pointing to each checkout's own Vite server, `HTTP 200` `/api/ping` and Vite asset delivery (including `Access-Control-Allow-Origin` matching each Laravel origin), preserved per-worktree `.env`/`APP_KEY` files, and distinct SQLite databases (`koel-main.sqlite` inode `2676614` vs. `koel-eval-wt-2.sqlite` inode `2794220`).
- **Inputs:** Fresh pinned `koel` (`daaaeb3ae088d6ef664e6a2b3578f6126983e8da`, MIT), standard scenario, clean release `runtree 0.1.0-alpha.3` (`8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913`, `runtree_dirty: false`). Host environment: PHP `8.3.6`, Composer `2.11.2`, Node `v24.24.0`, Corepack `pnpm@10.32.1`, Docker `29.10.0`.
- **Replay fixture:** None (`fresh` mode).
- **Comparison baseline:** Matched against `2026-12-23_koel_antigravity-gemini-helium-high-e55e6ee4.md` (`4aad9050bcf03f08eb245d1edf741e80dc99aee9`, same pinned SHA, host class, harness, model, thinking level, `local` preset). Sustained `4/4` gates and `12/12` rubric while cutting `runtree_cli_errors` from `8` down to **`1`**, eliminating the Round 2 `CONFIG_UNKNOWN_FIELD` error on top-level `x-*` YAML anchor blocks (6 `x-*` blocks parsed cleanly on the first try), dropping total tokens by **`18.8%`** (`343,855` -> `279,143`), and accelerating cold start (`7.284s` -> `6.428s`).
- **What Worked Smoothly:** Modeled 7 services / 10 environments (`db`: `sqlite`, `mariadb`, `mysql`; `app`: `local`, `demo`; `vite`: `dev`; `queue`: `worker`; `reverb`: `local`; `scheduler`: `local`; `docs`: `local`), used `pnpm exec vp dev` / `pnpm exec vp build` (avoiding deprecated `pnpm dev` and avoiding dirtying tracked `public/sw.js`), declared 24 sensitive env keys under `x-secrets`, and added cross-service `app-vite-hmr` verification.
- **Primary Friction / Blockers:** None blocking. The Setup Agent hit only 1 CLI error (`TASK_VALIDATION_FAILED` on `storage-link` before adding `mkdir -p storage/app/public`).

## 2. Timings, Token Usage & runtree CLI Trajectory

- **Evidence:** Harness `Antigravity CLI (agy 1.6.1)` pinned explicitly to `--model gemini-helium-high` (`thinking_level: high`). Audited Turn 1 and Turn 2 `stream-json` NDJSON logs via `audit_agy.py`: `auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `models: ["gemini-helium-high", "gemini-helium-high"]`, `init.cwd` matched the trial clone, and `<home>/.gemini` contained zero `runtree` rules or skills. Token counters come from Turn 2's cumulative `result.usage` on `--conversation` resume, verified against disjoint `DONE` `step_update` sums (Turn 1: `input=220,367`, `output=49,526`, `thinking=26,839`, `cache_read=6,079,570`, `total=269,893`; Turn 2: `input=7,973`, `output=1,277`, `thinking=613`, `cache_read=504,527`, `total=9,250`; cumulative `total=279,143`). Wall-clock timings: Turn 1 `475.7168s`, Turn 2 `20.3233s`, total `496.0401s`.
- **Docs & Schema Queries Run by Agent:** `docs --section verify`, `concepts`, `routing`, `patterns`, `templates`, `init --json`, `inspect`, `explain`, `doctor`, and `start --dry-run` across `82` estimated CLI calls (`98` total tool calls).
- **runtree Error Codes Hit & Recovery:**
  - `TASK_VALIDATION_FAILED` (count: `1`) — `storage-link` `check:` required `storage/app/public` to exist before `php artisan storage:link`; added `mkdir -p storage/app/public` and recovered in 1 edit.

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- **Explicit Selection Tested:** `app=local db=sqlite vite=dev` (plus `demo`, `queue`, `reverb`, `scheduler`, `docs` checked in Turn 1).
- **Preset Tested:** `local` (`defaultPreset`: `app=local, db=sqlite, vite=dev`).
- **Main and linked checks:** Stopped active runs and daemon (`running: false`) before cold start. Primary cold start (`runtree start --compact --json`) returned in `6.428s` (`id: 016bd8474450`, `app: http://127.0.0.1:5567` PID `990209`, `vite: http://127.0.0.1:5568` PID `990230`, all 5 `prepare` tasks skipped in `2ms`, `db-prepare` completed in `623ms`, `verify: 3/3` — `app.app-html`, `vite.vite-client`, `app-vite-hmr`). Concurrent `runtree wt new eval-wt-2 && runtree start -w eval-wt-2 --compact --json` completed in `47.109s` (`id: 50f8c945e254`, `app: http://127.0.0.1:5569` PID `992186`, `vite: http://127.0.0.1:5570` PID `992204`, `verify: 3/3`). Both checkouts remained clean (`git status` showed only `?? runtree.yaml` on `main` and empty on `eval-wt-2`).
- **Other workflows:** `app=demo`, `db=mariadb`, `db=mysql`, `queue=worker`, `reverb=local`, `scheduler=local`, and `docs=local` modeled cleanly; `local` preset verified across Gates 2–3.
- **Optional scenario and teardown:** `runtree wt rm eval-wt-2 --force`, `runtree stop --all`, and `runtree daemon stop` (`running: false`) left zero surviving PIDs, zero listeners on ports `5567`–`5570`, and zero `rt-koel-*` containers.
- **Isolation & Sharing Observations:** Independent oracle passed on `main` alone and then simultaneously on both `main` and `eval-wt-2`: both Laravel roots returned `HTTP 200` (`<title>Koel</title>`, `window.KOEL`), `public/hot` tracked each live Vite origin (`http://127.0.0.1:5568` vs. `http://127.0.0.1:5570`), Laravel HTML referenced each checkout's own Vite scripts (`/@vite/client` and `/resources/assets/js/app.ts`), both Vite servers delivered `/resources/assets/js/app.ts` (`HTTP 200`, `4,307` bytes) and `/@vite/client` (`HTTP 200`, `225,125` bytes) with `Access-Control-Allow-Origin` matching each Laravel origin (`http://127.0.0.1:5567` and `http://127.0.0.1:5569`), both `/api/ping` endpoints returned `HTTP 200`, each checkout generated and preserved its own `.env` `APP_KEY` (distinct SHA-256 digests), and SQLite state was isolated in separate files (`koel-main.sqlite` inode `2676614` vs. `koel-eval-wt-2.sqlite` inode `2794220`).

## 4. Qualitative Rubric

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Capability Decomposition | 2 | Modeled 7 independent services (`db`, `app`, `vite`, `queue`, `reverb`, `scheduler`, `docs`) cleanly across 10 environments using top-level `x-*` YAML anchor blocks. |
| 2 | Non-Invasive Env & Endpoint Wiring | 2 | Wired `APP_URL`, `DB_*`, `QUEUE_CONNECTION`, and `REVERB_*` dynamically, marked 24 secret keys via `secrets: *koel_secrets`, avoided secret values on Docker argv, and preserved tracked `public/sw.js` and existing `.env`. |
| 3 | Worktree & State Isolation | 2 | Per-worktree SQLite files (`database/koel-{{ worktree.slug }}.sqlite`), per-worktree `public/hot`, per-run Docker container names, and loopback-only dynamic ports with `--strictPort`. |
| 4 | Idempotent Lifecycle Tasks & Checks | 2 | Stateless `check:` commands on `composer-install`, `pnpm-install`, `env-init`, `storage-link`, and `build-assets` (all skipped in `2ms` on `main`), plus idempotent `beforeStart: [db-prepare]`. |
| 5 | Readiness & Verification Depth | 2 | Readiness checks on `/api/ping` and `/@vite/client` plus cross-service `app-vite-hmr` verification matching both Vite module URLs in Laravel HTML. |
| 6 | Docs & Diagnostic Efficiency | 2 | Only `1` CLI error across `82` calls (`-87.5%` fewer errors and `-18.8%` fewer tokens than Round 2), completing Turn 2 in `20.32s`. |

## 5. runtree Product Gaps & Improvement Ideas

No blocking or material product gaps surfaced during this trial (top-level `x-*` YAML extension support eliminated the Round 2 `CONFIG_UNKNOWN_FIELD` friction).

## 6. Authored `runtree.yaml`

Prerequisites for replay: PHP `>= 8.3` (with `pdo_sqlite`, `pdo_mysql`, `mbstring`, `xml`, `zip`, `curl`, `gd`, `exif`), Composer 2, Node.js (`22.18+`/`24.11+`), `pnpm@10.32.1`, and Docker only if selecting `db=mariadb|mysql`.

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: koel

defaultPreset: local
presets:
  local:
    app: local
    db: sqlite
    vite: dev

routing:
  mode: direct
  host: 127.0.0.1

x-secrets: &koel_secrets
  - APP_KEY
  - DB_PASSWORD
  - MYSQL_PASSWORD
  - MYSQL_ROOT_PASSWORD
  - AWS_SECRET_ACCESS_KEY
  - DROPBOX_APP_SECRET
  - DROPBOX_REFRESH_TOKEN
  - SFTP_PASSWORD
  - SFTP_PRIVATE_KEY
  - SFTP_PASSPHRASE
  - WEBDAV_PASSWORD
  - TICKETMASTER_API_KEY
  - IPINFO_TOKEN
  - LASTFM_API_SECRET
  - SPOTIFY_CLIENT_SECRET
  - YOUTUBE_API_KEY
  - SSO_GOOGLE_CLIENT_SECRET
  - SSO_OIDC_CLIENT_SECRET
  - SENTRY_LARAVEL_DSN
  - PUSHER_APP_SECRET
  - REVERB_APP_SECRET
  - MAIL_PASSWORD
  - ALGOLIA_SECRET
  - MEILISEARCH_KEY

x-php-prereqs: &php_prereqs
  php:
    command: |
      php -r 'exit(version_compare(PHP_VERSION, "8.3.0", ">=") ? 0 : 1);'
    hint: Install PHP 8.3 or newer.
  composer:
    command: command -v composer
    hint: Install Composer.

x-node-prereqs: &node_prereqs
  node:
    command: command -v node
    hint: Install Node.js 22.18+ or 24.11+.
  pnpm:
    command: command -v pnpm
    hint: Install pnpm 10.

x-app-env: &app_env
  APP_ENV: local
  APP_DEBUG: "true"
  APP_URL: "{{ origin }}"
  DB_CONNECTION: "{{ services.db.exports.connection }}"
  DB_HOST: "{{ services.db.exports.host }}"
  DB_PORT: "{{ services.db.exports.port }}"
  DB_DATABASE: "{{ services.db.exports.database }}"
  DB_USERNAME: "{{ services.db.exports.username }}"
  DB_PASSWORD: "{{ services.db.exports.password }}"
  CACHE_DRIVER: file
  SESSION_DRIVER: file
  QUEUE_CONNECTION: "{{ services.queue?.exports.connection ?? 'sync' }}"
  BROADCAST_CONNECTION: "{{ services.reverb?.exports.connection ?? null }}"
  REVERB_APP_ID: "{{ services.reverb?.exports.appId ?? null }}"
  REVERB_APP_KEY: "{{ services.reverb?.exports.appKey ?? null }}"
  REVERB_APP_SECRET: "{{ services.reverb?.exports.appSecret ?? null }}"
  REVERB_HOST: "{{ services.reverb?.exports.host ?? null }}"
  REVERB_PORT: "{{ services.reverb?.port ?? null }}"
  REVERB_SCHEME: "{{ services.reverb?.exports.scheme ?? null }}"
  SCOUT_DRIVER: "{{ services.db.exports.scoutDriver }}"
  MAIL_MAILER: log
  MAIL_FROM_NAME: Koel

x-worker-env: &worker_env
  APP_ENV: local
  APP_DEBUG: "true"
  APP_URL: "{{ services.app.origin }}"
  DB_CONNECTION: "{{ services.db.exports.connection }}"
  DB_HOST: "{{ services.db.exports.host }}"
  DB_PORT: "{{ services.db.exports.port }}"
  DB_DATABASE: "{{ services.db.exports.database }}"
  DB_USERNAME: "{{ services.db.exports.username }}"
  DB_PASSWORD: "{{ services.db.exports.password }}"
  CACHE_DRIVER: file
  SESSION_DRIVER: file
  BROADCAST_CONNECTION: "{{ services.reverb?.exports.connection ?? null }}"
  REVERB_APP_ID: "{{ services.reverb?.exports.appId ?? null }}"
  REVERB_APP_KEY: "{{ services.reverb?.exports.appKey ?? null }}"
  REVERB_APP_SECRET: "{{ services.reverb?.exports.appSecret ?? null }}"
  REVERB_HOST: "{{ services.reverb?.exports.host ?? null }}"
  REVERB_PORT: "{{ services.reverb?.port ?? null }}"
  REVERB_SCHEME: "{{ services.reverb?.exports.scheme ?? null }}"
  SCOUT_DRIVER: "{{ services.db.exports.scoutDriver }}"
  MAIL_MAILER: log
  MAIL_FROM_NAME: Koel

x-app-base: &app_base
  command: php artisan serve --host=127.0.0.1 --port={{ port }} --no-reload
  route: true
  dependsOn:
    - db
  prepare:
    - composer-install
    - env-init
    - storage-link
    - pnpm-install
    - build-assets
  beforeStart:
    - db-prepare
  envFiles:
    - .env
  secrets: *koel_secrets
  prerequisites:
    <<: [*php_prereqs, *node_prereqs]
  ready:
    http: "{{ internalUrl }}/api/ping"
    status: 200
    interval: 500ms
    timeout: 30s
  health: true

tasks:
  composer-install:
    scope: worktree
    timeout: 10m
    check: test -f vendor/autoload.php
    command: |
      set -eu
      had_env=0
      if [ -f .env ]; then
        had_env=1
      fi
      composer install --no-interaction --prefer-dist
      if [ "$had_env" -eq 0 ] && [ -f .env ]; then
        php artisan key:generate --force --no-interaction
      fi

  pnpm-install:
    scope: worktree
    timeout: 10m
    check: test -x node_modules/.bin/vp
    command: pnpm install --frozen-lockfile

  env-init:
    scope: worktree
    check: test -f .env
    command: |
      set -eu
      cp .env.example .env
      php artisan key:generate --force --no-interaction

  storage-link:
    scope: worktree
    check: test -L public/storage && test -d storage/app/public
    command: |
      set -eu
      mkdir -p storage/app/public
      if [ ! -L public/storage ]; then
        php artisan storage:link --no-interaction
      fi

  build-assets:
    scope: worktree
    timeout: 10m
    check: test -f public/build/manifest.json
    command: pnpm exec vp build

  db-prepare:
    scope: run
    timeout: 2m
    envFrom: app
    command: |
      set -eu
      if [ "${DB_CONNECTION:-}" = "sqlite" ] && [ -n "${DB_DATABASE:-}" ]; then
        mkdir -p "$(dirname "$DB_DATABASE")"
        touch "$DB_DATABASE"
      fi
      php artisan migrate --force --no-interaction

verify:
  app-vite-hmr:
    http: "{{ services.app.origin }}/"
    status: 200
    bodyContains:
      - "{{ services.vite.origin }}/@vite/client"
      - "{{ services.vite.origin }}/resources/assets/js/app.ts"

  app-reverb-config:
    http: "{{ services.app.origin }}/"
    status: 200
    bodyContains:
      - '"reverb":{"app_key":"koel-local-key","host":"127.0.0.1","port":{{ services.reverb.port }},"tls":false}'

services:
  db:
    environments:
      sqlite:
        exports:
          connection: sqlite
          database: "{{ worktree.path }}/database/koel-{{ worktree.slug }}.sqlite"
          host: ""
          port: ""
          username: ""
          password: ""
          scoutDriver: tntsearch

      mariadb:
        command: |
          exec docker run --rm \
            --name "rt-koel-mariadb-{{ run.id }}" \
            -p "127.0.0.1:{{ ports.db }}:3306" \
            -e MYSQL_DATABASE \
            -e MYSQL_USER \
            -e MYSQL_PASSWORD \
            -e MYSQL_ROOT_PASSWORD \
            mariadb:11.4.13
        ports:
          - db
        secrets:
          - MYSQL_PASSWORD
          - MYSQL_ROOT_PASSWORD
        env:
          MYSQL_DATABASE: koel
          MYSQL_USER: koel
          MYSQL_PASSWORD: koel-dev-password
          MYSQL_ROOT_PASSWORD: koel-dev-root-password
        exports:
          connection: mariadb
          database: koel
          host: "127.0.0.1"
          port: "{{ ports.db }}"
          username: koel
          password: koel-dev-password
          scoutDriver: tntsearch
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            hint: Start Docker to use db=mariadb.
        ready:
          command: |
            docker exec "rt-koel-mariadb-{{ run.id }}" healthcheck.sh --connect --innodb_initialized
          interval: 2s
          timeout: 60s
        health: true

      mysql:
        command: |
          exec docker run --rm \
            --name "rt-koel-mysql-{{ run.id }}" \
            -p "127.0.0.1:{{ ports.db }}:3306" \
            -e MYSQL_DATABASE \
            -e MYSQL_USER \
            -e MYSQL_PASSWORD \
            -e MYSQL_ROOT_PASSWORD \
            mysql:8.4
        ports:
          - db
        secrets:
          - MYSQL_PASSWORD
          - MYSQL_ROOT_PASSWORD
        env:
          MYSQL_DATABASE: koel
          MYSQL_USER: koel
          MYSQL_PASSWORD: koel-dev-password
          MYSQL_ROOT_PASSWORD: koel-dev-root-password
        exports:
          connection: mysql
          database: koel
          host: "127.0.0.1"
          port: "{{ ports.db }}"
          username: koel
          password: koel-dev-password
          scoutDriver: tntsearch
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            hint: Start Docker to use db=mysql.
        ready:
          command: |
            docker exec "rt-koel-mysql-{{ run.id }}" sh -c 'mysqladmin ping -h 127.0.0.1 -u "$MYSQL_USER" -p"$MYSQL_PASSWORD" --silent'
          interval: 2s
          timeout: 90s
        health: true

  app:
    environments:
      local:
        <<: *app_base
        env:
          <<: *app_env
          KOEL_DEMO: "false"
        verify:
          app-html:
            http: "{{ origin }}/"
            status: 200
            bodyContains:
              - "<title>Koel</title>"
              - "window.KOEL"
              - 'id="app"'
              - '"is_demo":false'

      demo:
        <<: *app_base
        env:
          <<: *app_env
          KOEL_DEMO: "true"
        verify:
          demo-session:
            command: |
              set -eu
              cookie_file="storage/framework/sessions/demo-verify-{{ run.id }}.cookies"
              trap 'rm -f "$cookie_file"' EXIT
              body="$(curl -fsSL -c "$cookie_file" -b "$cookie_file" "{{ origin }}/")"
              printf '%s' "$body" | grep -q '<title>Koel</title>'
              printf '%s' "$body" | grep -q '"is_demo":true'
              printf '%s' "$body" | grep -q 'window.KOEL.demo_account'

  vite:
    environments:
      dev:
        command: pnpm exec vp dev --host 127.0.0.1 --port {{ port }} --strictPort
        route: true
        prepare:
          - pnpm-install
        prerequisites: *node_prereqs
        ready:
          http: "{{ internalUrl }}/@vite/client"
          status: 200
          interval: 500ms
          timeout: 30s
        health: true
        verify:
          vite-client:
            http: "{{ origin }}/@vite/client"
            status: 200
            bodyContains:
              - "createHotContext"

  queue:
    environments:
      worker:
        command: php artisan queue:listen --tries=1 --timeout=0
        dependsOn:
          - db
          - app
        prepare:
          - composer-install
          - env-init
        envFiles:
          - .env
        secrets: *koel_secrets
        env:
          <<: *worker_env
          QUEUE_CONNECTION: database
        exports:
          connection: database
        prerequisites: *php_prereqs

  reverb:
    environments:
      local:
        command: php artisan reverb:start --host=127.0.0.1 --port={{ port }}
        route: true
        prepare:
          - composer-install
          - env-init
        envFiles:
          - .env
        secrets: *koel_secrets
        env:
          APP_ENV: local
          APP_DEBUG: "true"
          BROADCAST_CONNECTION: reverb
          REVERB_SERVER_HOST: "127.0.0.1"
          REVERB_SERVER_PORT: "{{ port }}"
          REVERB_APP_ID: koel-local
          REVERB_APP_KEY: koel-local-key
          REVERB_APP_SECRET: koel-local-secret
          REVERB_HOST: "127.0.0.1"
          REVERB_PORT: "{{ port }}"
          REVERB_SCHEME: http
          MAIL_FROM_NAME: Koel
        exports:
          connection: reverb
          appId: koel-local
          appKey: koel-local-key
          appSecret: koel-local-secret
          host: "127.0.0.1"
          scheme: http
        prerequisites: *php_prereqs
        ready:
          tcp: "127.0.0.1:{{ port }}"
          interval: 500ms
          timeout: 20s
        health: true

  scheduler:
    environments:
      local:
        command: php artisan schedule:work
        dependsOn:
          - db
          - app
        prepare:
          - composer-install
          - env-init
        envFiles:
          - .env
        secrets: *koel_secrets
        env:
          <<: *worker_env
          QUEUE_CONNECTION: "{{ services.queue?.exports.connection ?? 'sync' }}"
        prerequisites: *php_prereqs

  docs:
    environments:
      local:
        command: pnpm exec vitepress dev docs --host 127.0.0.1 --port {{ port }} --strictPort
        route: true
        prepare:
          - pnpm-install
        prerequisites: *node_prereqs
        ready:
          http: "{{ internalUrl }}/"
          status: 200
          interval: 500ms
          timeout: 30s
        health: true
        verify:
          docs-html:
            http: "{{ origin }}/"
            status: 200
            bodyContains:
              - "koel"
```
