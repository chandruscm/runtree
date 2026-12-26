---
protocol_version: 1
protocol_commit: 4256e917cce4ea0ba4825e046414f85259039c70
trial_id: "7d5b7707"
date: "2026-12-26"
project: "koel"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: "2026-12-25_koel_antigravity-gemini-helium-high-23450dd9.md"
baseline_runtree_commit: "8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913"
repo_url: "https://github.com/koel/koel"
repo_commit: "daaaeb3ae088d6ef664e6a2b3578f6126983e8da"
repo_license: "MIT"

runtree_version: "0.2.0"
runtree_commit: "4256e917cce4ea0ba4825e046414f85259039c70"
runtree_dirty: false
binary_sha256: "faae910abcdcc1b62faae109afccf606d5459d0f055020334a87294be73f9225"
config_sha256: "9e75ac9d02a66820ea2651fa0eb46d8861379839032869e149996355f4507d07"
replayable: false
preset: "local"
selections: {"app": "local", "db": "sqlite", "vite": "local"}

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
gap_categories: ["diagnostic-hint"]
rubric_score: 12
rubric_scores:
  capability_decomposition: 2
  env_and_endpoints: 2
  worktree_isolation: 2
  lifecycle: 2
  verification: 2
  diagnostics: 2

timings_sec:
  turn1_setup: 459.5216
  turn2_presets: 17.8195
  total_agent_setup: 477.3411
  cold_start: 5.6922
  second_worktree_start: 46.703

tokens:
  input: 257592
  cache_read: 8103367
  output: 47225
  thinking: 23890
  total: 304817

activity:
  agent_turns: 2
  total_tool_calls: 123
  runtree_cli_calls: 48
  runtree_cli_errors: 6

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

# Eval Report: `koel` — `fresh` · `7d5b7707`

## 1. Executive Summary & Gate Funnel

- **Overall outcome and first failed assertion:** **Pass, 4/4 gates (`12/12` rubric).** Zero failed assertions. Both `main` (`app` `127.0.0.1:5064`, `vite` `127.0.0.1:5065`, run `f00048b01af9`) and `eval-wt-2` (`app` `127.0.0.1:5066`, `vite` `127.0.0.1:5067`, run `34fb36a928ff`) ran concurrently with isolated `{{ worktree.dataDir }}/koel.sqlite` databases (inodes `704860` vs `704837`), matching `public/hot` files and HTML Vite script origins, live `200` JS assets (`4,307 B`) and `/api/ping`, and automatic `afterStop` cleanup of `public/hot`.
- **Inputs:** Fresh pinned `koel` (`daaaeb3ae088d6ef664e6a2b3578f6126983e8da`, MIT), standard scenario, clean release `runtree 0.2.0` (`4256e917cce4ea0ba4825e046414f85259039c70`, `runtree_dirty: false`). Host: PHP `8.3.6`, Composer `2.11.2`, Node `v24.24.0`, pnpm `11.28.12`.
- **Replay fixture:** None (`fresh` mode).
- **Comparison baseline:** Matched against `2026-12-25_koel_antigravity-gemini-helium-high-23450dd9.md` (`8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913`). Sustained `4/4` gates and `12/12` rubric; setup time (`477.34s`) and cold start (`5.69s`) remained crisp, and the agent organically adopted TWO `v0.2.0` primitives: `{{ worktree.dataDir }}` (for per-worktree SQLite DB isolation) and `afterStop: [clean-vite-hot]` (removing Laravel's `public/hot` cleanly on stop).
- **What Worked Smoothly:** `vp dev` discovery (avoiding the deprecated `pnpm dev` notice), `sensitive: true` `envCommand` key bootstrap preserving any existing `.env` secrets, `{{ worktree.dataDir }}/koel.sqlite`, `afterStop: [clean-vite-hot]`, and `7/7` project + service verify checks.
- **Primary Friction / Blockers:** None blocking; same `v0.2.0` Linux per-thread `rssBytes` overcount observed on Vite (`15.10 GiB` / `51` processes).

## 2. Timings, Token Usage & runtree CLI Trajectory

- **Evidence:** Audited via `audit_agy.py` (`auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `models: ["gemini-helium-high", "gemini-helium-high"]`, Antigravity CLI `agy 1.6.1`). Cumulative `result.usage`: `304,817` total tokens (`257,592` input, `8,103,367` cache read, `47,225` output, `23,890` thinking).
- **Docs & Schema Queries Run by Agent:** Consulted `runtree docs` / `inspect` / `doctor --services` to decompose 8 services (`db`, `search`, `vite`, `reverb`, `app`, `queue`, `scheduler`, `docs`).
- **runtree Error Codes Hit & Recovery:** `6` estimated non-zero `runtree` CLI exits across `48` calls during iterative setup/verify drafting; all recovered cleanly before Turn 2.

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- **Explicit Selection Tested:** `app=local,db=sqlite,vite=local`
- **Preset Tested:** `local` (`defaultPreset`)
- **Main and linked checks:** Stopped Setup Agent run and daemon (confirming `afterStop: [clean-vite-hot]` deleted `public/hot`). Primary cold start (`5.6922s`, run `f00048b01af9`, `app` `127.0.0.1:5064` PID `1595432`, `vite` `127.0.0.1:5065` PID `1595457`, `verify`: `7/7` passed). Verified HTTP 200 HTML referencing `http://127.0.0.1:5065/resources/assets/js/app.ts`, live Vite JS asset (`200`, `4,307 B`), `public/hot == http://127.0.0.1:5065`, and `/api/ping` (`200`). Linked worktree `eval-wt-2` (`46.703s`, run `34fb36a928ff`, `app` `127.0.0.1:5066` PID `1597235`, `vite` `127.0.0.1:5067` PID `1597252`, `verify`: `7/7` passed) ran simultaneously with `main`. Verified distinct `public/hot` files (`5065` vs `5067`), distinct HTML-referenced Vite assets (`200`, `4,307 B` each), `/api/ping` `200` on both, and distinct SQLite DB inodes (`704860` vs `704837`) under `worktree-data/<hash>/koel.sqlite`. Both checkouts remained clean (`?? runtree.yaml` only in `main`).
- **Other workflows:** `db=mysql`, `db=mariadb`, `reverb`, `queue`, `scheduler`, `search`, and `docs` (VitePress) modeled with clean prerequisites and verification checks.
- **Optional scenario, `v0.2.0` observations, and teardown:** `wt rm eval-wt-2 --force`, `stop --all`, and `daemon stop` triggered `afterStop: [clean-vite-hot]` (confirming `public/hot` removed) and left `0` surviving processes and `0` listeners. Organic `v0.2.0` adoption: `{{ worktree.dataDir }}` and `afterStop`. **Post-Gate-4 non-gating `runtree ci` smoke probe:** `runtree ci -p local --timeout 120s --junit ...` **PASSED** (`exitCode: 0` in `15.25s`, `startupOk: true`, `verifyOk: true`, `7/7` checks passed).
- **Isolation & Sharing Observations:** Distinct run IDs, distinct `app`/`vite` loopback ports (`5064`/`5065` vs `5066`/`5067`), distinct PIDs, distinct `public/hot` files, and distinct `{{ worktree.dataDir }}/koel.sqlite` files.

## 4. Qualitative Rubric

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Capability Decomposition | 2 | Modeled 8 services (`app`, `db={sqlite,mysql,mariadb}`, `vite`, `reverb`, `queue`, `scheduler`, `search`, `docs`) with `local` preset matching Turn 2 cleanly. |
| 2 | Non-Invasive Env & Endpoint Wiring | 2 | Zero source changes; `sensitive: true` `envCommand` preserves existing `.env` keys; full `secrets:` list declared; `APP_URL` and `vp dev` wired cleanly. |
| 3 | Worktree & State Isolation | 2 | Organically adopted `{{ worktree.dataDir }}/koel.sqlite` (distinct DB inodes), per-worktree `public/hot`, and `afterStop: [clean-vite-hot]`. |
| 4 | Idempotent Lifecycle Tasks & Checks | 2 | `composer-install`, `pnpm-install`, and `build-frontend` all skipped in `2ms` on warm start; `migrate-db` ran cleanly in `beforeStart`. |
| 5 | Readiness & Verification Depth | 2 | `7/7` checks covering `/api/ping`, `/manifest.json`, `/` HTML, `/api/overview` 401 auth boundary, Vite client, `public/hot`, and cross-service `vite-wiring`. |
| 6 | Docs & Diagnostic Efficiency | 2 | `477.3s` two-turn setup with zero unresolved warnings and clean Turn 2 preset verification (`17.8s`). |

## 5. runtree Product Gaps & Improvement Ideas

- **`[diagnostic-hint]` Linux `status` telemetry (`rssBytes`) overcounts multi-threaded Vite+ processes:** `vite` reported `rssBytes: 15,870,148,608` (`15.87 GiB`, `51` processes) in `status --active --compact --json`, consistent with per-thread RSS summation seen in `excalidraw` and `memos`.

## 6. Authored `runtree.yaml`

Requires PHP >= 8.3 (with `pdo_sqlite`, plus optional `pdo_mysql`), Composer v2, Node.js >= 22.18/24.11, and pnpm 10+/11+. Secret-free configuration.

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: koel
routing:
  mode: direct
  host: 127.0.0.1

defaultPreset: local
presets:
  local:
    app: local
    db: sqlite
    vite: local

x-secrets: &koel-secrets
  - APP_KEY
  - DB_PASSWORD
  - MYSQL_ROOT_PASSWORD
  - MYSQL_PASSWORD
  - MARIADB_ROOT_PASSWORD
  - MARIADB_PASSWORD
  - AWS_SECRET_ACCESS_KEY
  - DROPBOX_APP_SECRET
  - DROPBOX_REFRESH_TOKEN
  - SFTP_PASSWORD
  - SFTP_PRIVATE_KEY
  - SFTP_PASSPHRASE
  - WEBDAV_PASSWORD
  - TICKETMASTER_API_KEY
  - IPINFO_TOKEN
  - ALGOLIA_SECRET
  - MEILISEARCH_KEY
  - LASTFM_API_SECRET
  - SPOTIFY_CLIENT_SECRET
  - YOUTUBE_API_KEY
  - SSO_GOOGLE_CLIENT_SECRET
  - SSO_OIDC_CLIENT_SECRET
  - SENTRY_LARAVEL_DSN
  - PUSHER_APP_SECRET
  - REVERB_APP_SECRET
  - MAIL_PASSWORD

x-env-bootstrap: &koel-env-command
  command: |
    emit_key() {
      env_name="$1"
      file_name="$2"
      shift 2
      if [ -f .env ] && grep -q "^${env_name}=.\+" .env; then
        return 0
      fi
      secret_dir="storage/app/.runtree-secrets"
      mkdir -p "$secret_dir"
      chmod 700 "$secret_dir"
      key_file="$secret_dir/$file_name"
      if [ ! -s "$key_file" ]; then
        umask 077
        "$@" > "$key_file"
      fi
      printf '%s=%s\n' "$env_name" "$(cat "$key_file")"
    }
    emit_key APP_KEY app-key php -r 'echo "base64:" . base64_encode(random_bytes(32));'
    emit_key REVERB_APP_SECRET reverb-secret php -r 'echo bin2hex(random_bytes(16));'
  format: dotenv
  sensitive: true

worktree:
  copy:
    - .env

tasks:
  composer-install:
    scope: worktree
    timeout: 10m
    check: test -f vendor/autoload.php
    command: composer install --no-interaction --prefer-dist

  pnpm-install:
    scope: worktree
    timeout: 10m
    check: test -d node_modules/.bin && test -x node_modules/.bin/vp
    command: pnpm install --frozen-lockfile

  build-frontend:
    scope: worktree
    timeout: 10m
    check: test -f public/build/manifest.json
    command: pnpm exec vp build

  prepare-app:
    scope: worktree
    timeout: 2m
    command: |
      set -eu
      mkdir -p "{{ worktree.dataDir }}" storage/framework/cache/data storage/framework/sessions storage/framework/views storage/logs storage/search-indexes storage/app/public
      if [ ! -e public/storage ]; then
        php artisan storage:link --relative --force --quiet
      fi

  migrate-db:
    scope: worktree
    timeout: 2m
    envFrom: app
    command: |
      set -eu
      if [ "${DB_CONNECTION:-}" = "sqlite-persistent" ] || [ "${DB_CONNECTION:-}" = "sqlite" ]; then
        mkdir -p "$(dirname "$DB_DATABASE")"
        touch "$DB_DATABASE"
      fi
      php artisan migrate --force --no-interaction

  clean-vite-hot:
    scope: worktree
    timeout: 30s
    command: rm -f public/hot

services:
  db:
    environments:
      sqlite:
        prerequisites:
          pdo_sqlite:
            command: "php -r 'exit(extension_loaded(\"pdo_sqlite\") ? 0 : 1);'"
            hint: Enable the PHP pdo_sqlite extension for local SQLite development.
        exports:
          connection: sqlite-persistent
          host: ""
          port: ""
          database: "{{ worktree.dataDir }}/koel.sqlite"
          username: ""
          password: ""

      mysql:
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            hint: Start Docker Engine to run the local MySQL container.
          pdo_mysql:
            command: "php -r 'exit(extension_loaded(\"pdo_mysql\") ? 0 : 1);'"
            hint: Enable the PHP pdo_mysql extension to connect to MySQL.
        secrets: *koel-secrets
        env:
          MYSQL_DATABASE: koel
          MYSQL_USER: koel
          MYSQL_PASSWORD: koel_local_password
          MYSQL_ROOT_PASSWORD: koel_local_root
        exports:
          connection: mysql
          host: 127.0.0.1
          port: "{{ port }}"
          database: koel
          username: koel
          password: koel_local_password
        command: |
          set -eu
          container_name="koel-mysql-{{ worktree.slug }}-{{ run.id }}"
          project_label="${COMPOSE_PROJECT_NAME:-koel}"
          cleanup() {
            docker rm -f "$container_name" >/dev/null 2>&1 || true
          }
          trap cleanup INT TERM EXIT
          docker run --rm --name "$container_name" \
            --label "com.docker.compose.project=$project_label" \
            -p "127.0.0.1:{{ port }}:3306" \
            -e MYSQL_DATABASE \
            -e MYSQL_USER \
            -e MYSQL_PASSWORD \
            -e MYSQL_ROOT_PASSWORD \
            mysql:8.4 &
          child_pid=$!
          wait "$child_pid"
        route:
          mode: direct
          host: 127.0.0.1
          link: false
        ready:
          command: |
            php -r '
              try {
                new PDO("mysql:host=127.0.0.1;port={{ port }};dbname=koel", "koel", getenv("MYSQL_PASSWORD"));
                exit(0);
              } catch (Throwable $e) {
                fwrite(STDERR, $e->getMessage() . "\n");
                exit(1);
              }
            '
          interval: 2s
          timeout: 120s
        verify:
          sql:
            command: |
              php -r '
                $pdo = new PDO("mysql:host=127.0.0.1;port={{ port }};dbname=koel", "koel", getenv("MYSQL_PASSWORD"));
                $ver = $pdo->query("SELECT VERSION()")->fetchColumn();
                fwrite(STDOUT, "mysql=" . $ver . "\n");
                exit(is_string($ver) && $ver !== "" ? 0 : 1);
              '

      mariadb:
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            hint: Start Docker Engine to run the local MariaDB container.
          pdo_mysql:
            command: "php -r 'exit(extension_loaded(\"pdo_mysql\") ? 0 : 1);'"
            hint: Enable the PHP pdo_mysql extension to connect to MariaDB.
        secrets: *koel-secrets
        env:
          MARIADB_DATABASE: koel
          MARIADB_USER: koel
          MARIADB_PASSWORD: koel_local_password
          MARIADB_ROOT_PASSWORD: koel_local_root
        exports:
          connection: mariadb
          host: 127.0.0.1
          port: "{{ port }}"
          database: koel
          username: koel
          password: koel_local_password
        command: |
          set -eu
          container_name="koel-mariadb-{{ worktree.slug }}-{{ run.id }}"
          project_label="${COMPOSE_PROJECT_NAME:-koel}"
          cleanup() {
            docker rm -f "$container_name" >/dev/null 2>&1 || true
          }
          trap cleanup INT TERM EXIT
          docker run --rm --name "$container_name" \
            --label "com.docker.compose.project=$project_label" \
            -p "127.0.0.1:{{ port }}:3306" \
            -e MARIADB_DATABASE \
            -e MARIADB_USER \
            -e MARIADB_PASSWORD \
            -e MARIADB_ROOT_PASSWORD \
            mariadb:11.4.13 &
          child_pid=$!
          wait "$child_pid"
        route:
          mode: direct
          host: 127.0.0.1
          link: false
        ready:
          command: |
            php -r '
              try {
                new PDO("mysql:host=127.0.0.1;port={{ port }};dbname=koel", "koel", getenv("MARIADB_PASSWORD"));
                exit(0);
              } catch (Throwable $e) {
                fwrite(STDERR, $e->getMessage() . "\n");
                exit(1);
              }
            '
          interval: 2s
          timeout: 120s
        verify:
          sql:
            command: |
              php -r '
                $pdo = new PDO("mysql:host=127.0.0.1;port={{ port }};dbname=koel", "koel", getenv("MARIADB_PASSWORD"));
                $ver = $pdo->query("SELECT VERSION()")->fetchColumn();
                fwrite(STDOUT, "mariadb=" . $ver . "\n");
                exit(is_string($ver) && stripos($ver, "mariadb") !== false ? 0 : 1);
              '

  search:
    environments:
      tntsearch:
        exports:
          driver: tntsearch
      database:
        exports:
          driver: database

  vite:
    environments:
      local:
        prerequisites:
          pnpm:
            command: command -v pnpm
            hint: Install Node.js (>=22.18/24.11) and pnpm 10.x.
        prepare:
          - pnpm-install
        afterStop:
          - clean-vite-hot
        requires:
          - app
        command: pnpm exec vp dev --host 127.0.0.1 --port {{ port }} --strictPort
        route: true
        ready:
          http: "{{ origin }}/@vite/client"
          timeout: 30s
        verify:
          client:
            http: "{{ origin }}/@vite/client"
            status: 200
            bodyContains: "@vite"
          hot-file:
            command: |
              set -eu
              test -f public/hot
              hot_url="$(cat public/hot)"
              test "$hot_url" = "{{ origin }}"

  reverb:
    environments:
      local:
        prerequisites:
          php:
            command: "php -r 'exit(PHP_VERSION_ID >= 80300 ? 0 : 1);'"
            hint: Install PHP 8.3 or newer with required Koel extensions.
        prepare:
          - composer-install
        envFiles:
          - path: .env
            required: false
        envCommand: *koel-env-command
        secrets: *koel-secrets
        env:
          APP_ENV: local
          REVERB_SERVER_HOST: 127.0.0.1
          REVERB_SERVER_PORT: "{{ port }}"
          REVERB_HOST: 127.0.0.1
          REVERB_PORT: "{{ port }}"
          REVERB_SCHEME: http
          REVERB_APP_ID: koel-local
          REVERB_APP_KEY: koel-local-key
        exports:
          connection: reverb
          host: 127.0.0.1
          port: "{{ port }}"
          scheme: http
          appId: koel-local
          appKey: koel-local-key
        command: php artisan reverb:start --host=127.0.0.1 --port={{ port }} --no-interaction
        route:
          mode: direct
          host: 127.0.0.1
          link: false
        ready:
          http: "{{ origin }}/up"
          timeout: 20s
        verify:
          health:
            http: "{{ origin }}/up"
            status: 200
            json:
              health: OK

  app:
    environments:
      local:
        prerequisites:
          php:
            command: "php -r 'exit(PHP_VERSION_ID >= 80300 ? 0 : 1);'"
            hint: Install PHP 8.3 or newer with required Koel extensions.
          composer:
            command: command -v composer
            hint: Install Composer v2 to install PHP dependencies.
          pnpm:
            command: command -v pnpm
            hint: Install Node.js (>=22.18/24.11) and pnpm 10.x.
        prepare:
          - composer-install
          - pnpm-install
          - build-frontend
          - prepare-app
        beforeStart:
          - migrate-db
        dependsOn:
          - db
        envFiles:
          - path: .env
            required: false
        envCommand: *koel-env-command
        secrets: *koel-secrets
        env:
          APP_ENV: local
          APP_DEBUG: "true"
          APP_URL: "{{ origin }}"
          DB_CONNECTION: "{{ services.db.exports.connection }}"
          DB_HOST: "{{ services.db.exports.host }}"
          DB_PORT: "{{ services.db.exports.port }}"
          DB_DATABASE: "{{ services.db.exports.database }}"
          DB_USERNAME: "{{ services.db.exports.username }}"
          DB_PASSWORD: "{{ services.db.exports.password }}"
          MAIL_MAILER: log
          CACHE_DRIVER: file
          SESSION_DRIVER: file
          QUEUE_CONNECTION: "{{ services.queue?.exports.connection ?? 'sync' }}"
          SCOUT_DRIVER: "{{ services.search?.exports.driver ?? 'tntsearch' }}"
          BROADCAST_CONNECTION: "{{ services.reverb?.exports.connection ?? 'null' }}"
          REVERB_APP_ID: "{{ services.reverb?.exports.appId ?? null }}"
          REVERB_APP_KEY: "{{ services.reverb?.exports.appKey ?? null }}"
          REVERB_HOST: "{{ services.reverb?.exports.host ?? null }}"
          REVERB_PORT: "{{ services.reverb?.exports.port ?? null }}"
          REVERB_SCHEME: "{{ services.reverb?.exports.scheme ?? null }}"
        command: php artisan serve --host=127.0.0.1 --port={{ port }} --no-reload
        route: true
        links:
          remote: "{{ origin }}/remote"
          manifest: "{{ origin }}/manifest.json"
        ready:
          http: "{{ origin }}/api/ping"
          timeout: 30s
        verify:
          ping:
            http: "{{ origin }}/api/ping"
            status: 200
          manifest:
            http: "{{ origin }}/manifest.json"
            status: 200
            json:
              name: Koel
              start_url: "{{ origin }}/"
          home:
            http: "{{ origin }}/"
            status: 200
            bodyContains:
              - window.KOEL
              - "<title>Koel</title>"
          auth-boundary:
            http: "{{ origin }}/api/overview"
            headers:
              Accept: application/json
            status: 401
            json:
              error: Unauthenticated.

  queue:
    environments:
      local:
        prerequisites:
          php:
            command: "php -r 'exit(PHP_VERSION_ID >= 80300 ? 0 : 1);'"
            hint: Install PHP 8.3 or newer with required Koel extensions.
        prepare:
          - composer-install
        dependsOn:
          - app
        envFiles:
          - path: .env
            required: false
        envCommand: *koel-env-command
        secrets: *koel-secrets
        exports:
          connection: database
        env:
          APP_ENV: local
          DB_CONNECTION: "{{ services.db.exports.connection }}"
          DB_HOST: "{{ services.db.exports.host }}"
          DB_PORT: "{{ services.db.exports.port }}"
          DB_DATABASE: "{{ services.db.exports.database }}"
          DB_USERNAME: "{{ services.db.exports.username }}"
          DB_PASSWORD: "{{ services.db.exports.password }}"
          QUEUE_CONNECTION: database
          CACHE_DRIVER: file
          MAIL_MAILER: log
        command: php artisan queue:work --queue=default,analysis --tries=1 --sleep=1 --no-interaction
        verify:
          monitor:
            command: php artisan queue:monitor database:default,analysis --no-interaction

  scheduler:
    environments:
      local:
        prerequisites:
          php:
            command: "php -r 'exit(PHP_VERSION_ID >= 80300 ? 0 : 1);'"
            hint: Install PHP 8.3 or newer with required Koel extensions.
        prepare:
          - composer-install
        dependsOn:
          - app
        envFiles:
          - path: .env
            required: false
        envCommand: *koel-env-command
        secrets: *koel-secrets
        env:
          APP_ENV: local
          DB_CONNECTION: "{{ services.db.exports.connection }}"
          DB_HOST: "{{ services.db.exports.host }}"
          DB_PORT: "{{ services.db.exports.port }}"
          DB_DATABASE: "{{ services.db.exports.database }}"
          DB_USERNAME: "{{ services.db.exports.username }}"
          DB_PASSWORD: "{{ services.db.exports.password }}"
          QUEUE_CONNECTION: "{{ services.queue?.exports.connection ?? 'sync' }}"
          CACHE_DRIVER: file
          MAIL_MAILER: log
        command: php artisan schedule:work --no-interaction
        verify:
          schedule-list:
            command: php artisan schedule:list --no-interaction | grep -q 'RunCommandJob'

  docs:
    environments:
      local:
        prerequisites:
          pnpm:
            command: command -v pnpm
            hint: Install Node.js (>=22.18/24.11) and pnpm 10.x.
        prepare:
          - pnpm-install
        command: pnpm exec vitepress dev docs --host 127.0.0.1 --port {{ port }} --strictPort
        route: true
        ready:
          http: "{{ origin }}/"
          timeout: 30s
        verify:
          home:
            http: "{{ origin }}/"
            status: 200
            bodyContains:
              - "/@vite/client"
              - vitepress
          page:
            http: "{{ origin }}/guide/what-is-koel.md"
            status: 200
            bodyContains:
              - "# What Is Koel?"

verify:
  vite-wiring:
    http: "{{ services.app.origin }}/"
    status: 200
    bodyContains:
      - "{{ services.vite.origin }}/resources/assets/js/app.ts"
  reverb-wiring:
    http: "{{ services.app.origin }}/"
    status: 200
    bodyContains:
      - "\"app_key\":\"koel-local-key\""
      - "\"host\":\"127.0.0.1\""
      - "\"port\":{{ services.reverb.port }}"
      - "\"tls\":false"
```
