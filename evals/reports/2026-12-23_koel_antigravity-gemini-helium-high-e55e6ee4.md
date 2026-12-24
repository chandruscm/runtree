---
protocol_version: 1
protocol_commit: 4aad9050bcf03f08eb245d1edf741e80dc99aee9
trial_id: "e55e6ee4"
date: "2026-12-23"
project: "koel"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: null
baseline_runtree_commit: null
repo_url: "https://github.com/koel/koel"
repo_commit: "daaaeb3ae088d6ef664e6a2b3578f6126983e8da"
repo_license: "MIT"

runtree_version: "0.1.0-alpha.3"
runtree_commit: "4aad9050bcf03f08eb245d1edf741e80dc99aee9"
runtree_dirty: false
binary_sha256: "b675c530b936d4ebd6e01128e507ca3e35c7b6ceaf54b427b2cde6b0659fd208"
config_sha256: "8f9e98c3afdcf4749f8ec18105fee490b11d1c710a6cdf2255c213f4ba3babf8"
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
gap_categories: ["schema-ergonomics"]
rubric_score: 12
rubric_scores:
  capability_decomposition: 2
  env_and_endpoints: 2
  worktree_isolation: 2
  lifecycle: 2
  verification: 2
  diagnostics: 2

timings_sec:
  turn1_setup: 421.1813
  turn2_presets: 44.729
  total_agent_setup: 465.9103
  cold_start: 7.284
  second_worktree_start: 39.727

tokens:
  input: 285666
  cache_read: 9856304
  output: 58189
  thinking: 28880
  total: 343855

activity:
  agent_turns: 2
  total_tool_calls: 129
  runtree_cli_calls: 48
  runtree_cli_errors: 8

verification:
  main_configured: 6
  main_passed: 6
  linked_configured: 6
  linked_passed: 6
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

# Eval Report: `koel` — `fresh` · `e55e6ee4`

## 1. Executive Summary & Gate Funnel

- **Overall outcome and first failed assertion:** **Pass, 4/4 gates (`12/12` rubric).** Zero failed assertions. Both `main` and `eval-wt-2` ran concurrently on distinct loopback ports (`app` `:5834`/`:5836`, `vite` `:5835`/`:5837`) with per-worktree `public/hot` files matching their respective live Vite origins, live Vite asset delivery (`/@vite/client` and `/resources/assets/js/app.ts`), `200` `/api/ping` responses, copied/preserved `APP_KEY`, and separate per-worktree SQLite files (`koel-main.sqlite` inode `1743412` vs `koel-eval_wt_2.sqlite` inode `1871475`).
- **Inputs:** Fresh pinned `koel` (`daaaeb3ae088d6ef664e6a2b3578f6126983e8da`, MIT), standard scenario, clean release `runtree 0.1.0-alpha.3` (`4aad9050bcf03f08eb245d1edf741e80dc99aee9`, `runtree_dirty: false`). Host bootstrapped with `scripts/eval-env-setup.sh --all`: PHP `8.3.6` (with `pdo_sqlite`, `sqlite3`, `exif`, `gd`, `fileinfo`, `mbstring`, `xml`, `zip`, `curl`), Composer `2.11.2`, Node `v24.24.0`, Corepack `pnpm@10.32.1`. 30m Turn 1 / 20m Turn 2 timeout budgets.
- **Replay fixture:** None (`fresh` mode).
- **Comparison baseline:** None (`baseline_report: null`, first archived `koel` evaluation).
- **What Worked Smoothly:** The Setup Agent caught that `pnpm dev` is deprecated in favor of `pnpm exec vp dev` and that `pnpm run build` mutates tracked `public/sw.js` (so `bootstrap-frontend` runs `pnpm exec vp build` instead, preserving zero tracked diffs). It split `composer dev` cleanly into `app`, `queue`, `scheduler`, `reverb`, `vite`, `docs`, and a configuration-only `db=sqlite` service, preserved existing `.env`/`APP_KEY` and copied `.env` via `worktree.copy`, serialized migrations with `flock`, and verified `public/hot` + HTML Vite origin agreement. Cold start took `7.284s` and `eval-wt-2` `39.727s`.
- **Primary Friction / Blockers:** None blocking. The Setup Agent hit `CONFIG_UNKNOWN_FIELD` when attempting Docker-Compose-style top-level `x-shared-env` / `x-app-env` YAML anchor blocks, then cleanly inlined anchors under `services.app.environments.local.env`.

## 2. Timings, Token Usage & runtree CLI Trajectory

- **Evidence:** Harness `Antigravity CLI (agy 1.6.1)` pinned explicitly to `--model gemini-helium-high` (`thinking_level: high`). Audited Turn 1 and Turn 2 `stream-json` NDJSON logs via `audit_agy.py`: `auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `models: ["gemini-helium-high", "gemini-helium-high"]`, `init.cwd` matched the trial clone, and `<home>/.gemini` had no `runtree` rules or skills. Token counters come from Turn 2's cumulative `result.usage` on `--conversation` resume, verified against disjoint `DONE` `step_update` sums (Turn 1: `input=264,051`, `output=50,902`, `thinking=26,150`, `cache_read=8,546,875`, `total=314,953`; Turn 2: `input=21,615`, `output=7,287`, `thinking=2,730`, `cache_read=1,309,429`, `total=28,902`; cumulative `total=343,855`). Wall-clock timings: Turn 1 `421.1813s`, Turn 2 `44.729s`, total `465.9103s`.
- **Docs & Schema Queries Run by Agent:** Consulted `docs --list`, `docs --section authoring`, `docs --section composition`, `inspect config --paths`, `init --json`, `inspect`, `explain`, `doctor --services`, and `start --dry-run` across `48` estimated CLI invocations (`129` total tool calls).
- **runtree Error Codes Hit & Recovery:**
  - `inspect config --paths` on uninitialized repo (step 2, exit `3`, count: `1`) — Expected probe before `runtree init`.
  - `CONFIG_INVALID` (step 105, exit `2`, count: `1`) — `tasks.build-assets` used `envFrom` inside `prepare`; moved DB migration to `beforeStart` and kept asset build env-independent.
  - `SERVICE_READY_TIMEOUT` (step 113, exit `6`, count: `1`) — Initial readiness probe returned HTTP `404` before `/api/ping` route path was adjusted.
  - `VERIFY_FAILED` (steps 133 and 174, exit `6`, count: `2`) — First on `app.api-ping` header check when `public/hot` was active; second on `docs.home` missing substring `"Getting Started"`, switched to `/@id/@siteData`.
  - `CONFIG_PARSE_ERROR` (step 152, exit `2`, count: `1`) — Unquoted `: ` inside a note string; quoted cleanly.
  - `CONFIG_UNKNOWN_FIELD` (step 156, exit `2`, count: `1`) — Attempted top-level `x-shared-env` / `x-app-env` YAML anchor helper blocks; inlined anchors under `services.app.environments.local.env`.
  - `TASK_FAILED` (step 170, exit `7`, count: `1`) — `migrate-db` exited `1` on an early `envFrom` mismatch; fixed cleanly with per-service `migrate-*-db` anchors.

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- **Explicit Selection Tested:** Setup Agent live-verified `app=local`, `app=demo`, `queue=local`, `queue=analysis`, `scheduler=local`, `reverb=local` (including WebSocket `101` handshake and `reverb-origin-agreement`), `vite=dev` (including `vite-hot-agreement`), and `docs=local` before adding presets.
- **Preset Tested:** `local` (`defaultPreset`: `app=local`, `db=sqlite`, `vite=dev`).
- **Main and linked checks:** Stopped Setup Agent's daemon before Gate 2 (`daemon status --json` confirmed `running: false`).
  - `main` (`id: ddb5b24788a5`): cold-started in `7.284s` (`bootstrap-php` skipped `9ms`, `bootstrap-frontend` skipped `2ms`, `migrate-app-db` `517ms`), listeners strictly on `127.0.0.1:5834` (`php8.3`, runner PID `314105` / listener `314119`) and `127.0.0.1:5835` (Vite, runner PID `314126` / listener `314175`), still running after `5s`, `verify --json` passed `6/6` (`app.api-ping`, `app.home`, `app.manifest`, `vite-hot-agreement`, `vite.hmr-client`, `vite.hot-file`).
  - Independent oracle on `main` (`independent_oracle_main: true`): confirmed `routes/api.base.php:128` defines `Route::get('ping', static fn () => null)` (HTTP `200` empty body); `GET http://127.0.0.1:5834/` returned `200` (`9,280` bytes, `<title>Koel</title>`, `window.KOEL =`), `public/hot` matched `http://127.0.0.1:5835`, HTML referenced both `http://127.0.0.1:5835/@vite/client` (`200`, `225,125` bytes `text/javascript`) and `http://127.0.0.1:5835/resources/assets/js/app.ts` (`200`, `4,307` bytes `text/javascript`), `GET http://127.0.0.1:5834/api/ping` returned `200`, and SQLite DB lived at `database/koel-main.sqlite` (inode `1743412`, `753,664` bytes).
  - `eval-wt-2` (`id: f6dd02d719ec`): `wt new eval-wt-2` (copied `.env`) + `start -w eval-wt-2` completed in `39.727s` (`bootstrap-php` `9.4s`, `bootstrap-frontend` `18.8s`, `migrate-app-db` `6.3s`), listeners strictly on `127.0.0.1:5836` (`php8.3`, PID `316036`/`316050`) and `127.0.0.1:5837` (Vite, PID `316054`/`316103`), `activeDeploymentCount: 2`, and `verify` passed `6/6` on **both** `main` and `eval-wt-2`.
  - Simultaneous oracle on `main` + `eval-wt-2`: both checkouts served `200` root HTML referencing their own live Vite origin (`:5835` vs `:5837`), matching their own `public/hot`, serving live JS assets (`200`), returning `200` on `/api/ping`, preserving/copying the same `APP_KEY` in `.env`, and storing state in separate SQLite files (`koel-main.sqlite` inode `1743412` vs `koel-eval_wt_2.sqlite` inode `1871475`).
  - Git audits confirmed `HEAD` remained `daaaeb3ae088d6ef664e6a2b3578f6126983e8da`, empty `git diff`, `?? runtree.yaml` only in `main`, and clean working tree in `eval-wt-2`.
- **Other workflows:** `app=demo`, `queue=local`, `queue=analysis`, `scheduler=local`, `reverb=local`, and `docs=local` were live-verified by Setup Agent in Turn 1.
- **Optional scenario and teardown:** Standard scenario. `wt rm eval-wt-2 --force --json`, `stop --all --json`, and `daemon stop --json` exited cleanly (`running: false`). `public/hot` was cleanly removed on stop; post-teardown `ps` and `ss -tulpn` confirmed zero surviving processes or listeners (`5834`–`5837` closed); trial workspace and `RUNTREE_HOME` were removed cleanly.
- **Isolation & Sharing Observations:** Distinct run IDs (`ddb5b24788a5` vs `f6dd02d719ec`), distinct loopback ports (`5834`/`5835` vs `5836`/`5837`), distinct PIDs, distinct worktree-local `public/hot` files, distinct per-worktree SQLite files/inodes (`koel-main.sqlite` vs `koel-eval_wt_2.sqlite`), and `.env` safely copied without mutating `APP_KEY`.

## 4. Qualitative Rubric

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Capability Decomposition | 2 | Decomposed `composer dev` into `db` (`sqlite`), `app` (`local`, `demo`), `queue` (`local`, `analysis`), `scheduler` (`local`), `reverb` (`local`), `vite` (`dev`), and `docs` (`local`), with clean `local` `defaultPreset` and justified exclusions. |
| 2 | Non-Invasive Env & Endpoint Wiring | 2 | Zero tracked diffs (even avoiding `public/sw.js` overwrite via `pnpm exec vp build`), dynamic loopback ports everywhere, `APP_URL`, `TRUSTED_HOSTS`, optional `reverb`/`queue` wiring, and `worktree.copy: [.env]`. |
| 3 | Worktree & State Isolation | 2 | Per-worktree SQLite DBs (`koel-{{ worktree.dbSlug }}.sqlite`, verified distinct inodes `1743412` vs `1871475`), per-worktree `public/hot` (`vite` `scope: worktree`) removed on stop, and `flock`-serialized migrations. |
| 4 | Idempotent Lifecycle Tasks & Checks | 2 | Non-destructive `bootstrap-php` (preserves existing `.env` & `APP_KEY`), `bootstrap-frontend`, `bootstrap-reverb` (mode `600` gitignored file), and `beforeStart` migrations; availability-only limits documented explicitly. |
| 5 | Readiness & Verification Depth | 2 | `6/6` `verify` checks in `local` preset covering `/api/ping`, root HTML (`window.KOEL =`, `<div id="app">`), `/manifest.json`, Vite `/@vite/client`, `public/hot`, and cross-service `vite-hot-agreement`, plus `reverb-origin-agreement` and WebSocket `101` checks. |
| 6 | Docs & Diagnostic Efficiency | 2 | Diagnosed `pnpm dev` deprecation, `public/sw.js` build mutation, and schema constraints quickly; all 8 CLI errors recovered cleanly in 1–2 steps. |

## 5. runtree Product Gaps & Improvement Ideas

- **`[schema-ergonomics]` Rejecting top-level `x-*` YAML anchor extension keys:** Like Docker Compose, agents frequently try to define reusable YAML anchor blocks under top-level `x-*` keys (e.g., `x-shared-env`, `x-app-env`), hitting `CONFIG_UNKNOWN_FIELD` (step 156). Allowing top-level `x-*` extension keys to be ignored by schema validation (or documenting inline anchor placement in `docs --section authoring`) would eliminate this friction on multi-service Laravel/Rails configs.

## 6. Authored `runtree.yaml`

Prerequisites for replay: PHP `>= 8.3` with `pdo_sqlite`, `sqlite3`, `exif`, `gd`, `fileinfo`, `json`, `SimpleXML`, `mbstring`, `xml`, `zip`, and `curl`; Composer 2; Node.js (`>= 22.18` / `24.11+`) and `pnpm@10.32.1`; `flock` and `openssl`. Optional: `ffmpeg`. No Docker or external secrets required.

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
    vite: dev
    db: sqlite

routing:
  mode: direct
  host: 127.0.0.1

notes:
  - "Uses SQLite (sqlite-persistent) per worktree for zero-setup local runs; MariaDB/MySQL/PostgreSQL/SQL Server are excluded here because no local DB server binaries, Docker Compose file, or cached DB images are present (and host PHP lacks pdo_pgsql)."
  - "composer dev bundles php artisan serve, queue:work, and vp dev into interactive tabs; runtree exposes them as independent services (app, queue, vite) with dynamic loopback ports."
  - "Search defaults to built-in TNTSearch (storage/search-indexes/); Algolia and Meilisearch require external services/credentials. Pusher, SSO, S3/Dropbox/WebDAV, and AI providers are similarly excluded."
  - "Reverb defaults to 0.0.0.0:8080 in config/reverb.php; runtree overrides both CLI flags and env vars to 127.0.0.1 and a dynamic port, generating local dev credentials in gitignored storage/app/runtree-reverb.env when absent."
  - "bootstrap-frontend runs `pnpm exec vp build` rather than `pnpm run build` so tracked public/sw.js is not overwritten."

prerequisites:
  php:
    command: |
      php -r 'exit(version_compare(PHP_VERSION, "8.3.0", ">=") ? 0 : 1);'
    hint: Install PHP 8.3 or newer (composer.json requires >=8.3).
  php-extensions:
    command: |
      php -r '
        $required = ["pdo_sqlite", "sqlite3", "exif", "gd", "fileinfo", "json", "SimpleXML", "mbstring", "xml", "zip", "curl"];
        $missing = array_filter($required, static fn (string $ext): bool => !extension_loaded($ext));
        if ($missing) { fwrite(STDERR, "Missing PHP extensions: " . implode(", ", $missing) . "\n"); exit(1); }
      '
    hint: Install the missing PHP extensions listed on stderr.
  composer:
    command: command -v composer >/dev/null
    hint: Install Composer 2 to run bootstrap-php.
  pnpm:
    command: command -v node >/dev/null && command -v pnpm >/dev/null
    hint: Install Node.js (>=22.18 / 24.11+) and pnpm 10 to install frontend dependencies and build assets.
  ffmpeg:
    required: false
    command: command -v ffmpeg >/dev/null
    hint: Optional. Only needed for audio transcoding, song previews, and loudness analysis.

worktree:
  copy:
    - .env

tasks:
  bootstrap-php:
    description: Install PHP dependencies, create .env from .env.example if missing, and generate APP_KEY if empty (availability check only; re-run composer install after lockfile changes)
    scope: worktree
    timeout: 10m
    check: test -f vendor/autoload.php && test -f .env && grep -q '^APP_KEY=.\+' .env
    command: |
      set -eu
      if [ ! -f vendor/autoload.php ]; then
        composer install --no-interaction --prefer-dist
      fi
      if [ ! -f .env ]; then
        cp .env.example .env
      fi
      if ! grep -q '^APP_KEY=.\+' .env; then
        php artisan key:generate --no-interaction
      fi

  bootstrap-frontend:
    description: Install Node.js dependencies and build Vite assets into public/build without overwriting tracked public/sw.js (availability check only; re-run after lockfile or frontend changes)
    scope: worktree
    timeout: 10m
    check: test -d node_modules/.pnpm && test -f public/build/manifest.json
    command: |
      set -eu
      if [ ! -d node_modules/.pnpm ]; then
        pnpm install --frozen-lockfile --ignore-scripts
      fi
      if [ ! -f public/build/manifest.json ]; then
        pnpm exec vp build
      fi

  bootstrap-reverb:
    description: Generate ephemeral local Reverb credentials in gitignored storage/app/runtree-reverb.env when .env leaves REVERB_APP_KEY empty (never touches .env)
    scope: worktree
    check: (test -f .env && grep -q '^REVERB_APP_KEY=.\+' .env && grep -q '^REVERB_APP_SECRET=.\+' .env) || (test -f storage/app/runtree-reverb.env && grep -q '^REVERB_APP_KEY=.\+' storage/app/runtree-reverb.env && grep -q '^REVERB_APP_SECRET=.\+' storage/app/runtree-reverb.env)
    command: |
      set -eu
      if [ -f .env ] && grep -q '^REVERB_APP_KEY=.\+' .env && grep -q '^REVERB_APP_SECRET=.\+' .env; then
        exit 0
      fi
      mkdir -p storage/app
      if [ ! -f storage/app/runtree-reverb.env ]; then
        cat > storage/app/runtree-reverb.env <<EOF
      REVERB_APP_ID=koel-local
      REVERB_APP_KEY=$(openssl rand -hex 16)
      REVERB_APP_SECRET=$(openssl rand -hex 24)
      EOF
        chmod 600 storage/app/runtree-reverb.env
      fi

  migrate-app-db: &migrate_db
    description: Ensure SQLite database file exists and run Laravel migrations under a worktree lock
    scope: worktree
    interpolate: false
    envFrom: app
    command: |
      set -eu
      mkdir -p storage/app
      flock storage/app/runtree-migrate.lock sh -eu -c '
        if [ "${DB_CONNECTION:-}" = "sqlite-persistent" ] || [ "${DB_CONNECTION:-}" = "sqlite" ] || [ "${DB_CONNECTION:-}" = "sqlite-e2e" ]; then
          if [ -n "${DB_DATABASE:-}" ] && [ "${DB_DATABASE}" != ":memory:" ]; then
            mkdir -p "$(dirname "$DB_DATABASE")"
            touch "$DB_DATABASE"
          fi
        fi
        php artisan migrate --force --no-interaction
      '

  migrate-queue-db:
    <<: *migrate_db
    envFrom: queue

  migrate-scheduler-db:
    <<: *migrate_db
    envFrom: scheduler

services:
  db:
    environments:
      sqlite:
        exports:
          connection: sqlite-persistent
          database: "{{ worktree.path }}/database/koel-{{ worktree.dbSlug }}.sqlite"

  app:
    environments:
      local: &app_base
        command: php artisan serve --host=127.0.0.1 --port={{ port }} --no-reload
        route: true
        prepare:
          - bootstrap-php
          - bootstrap-frontend
        beforeStart:
          - migrate-app-db
        envFiles: &app_env_files
          - path: .env
            required: false
          - path: storage/app/runtree-reverb.env
            required: false
        env: &app_env
          <<: &laravel_env
            APP_ENV: local
            APP_DEBUG: "true"
            CACHE_DRIVER: file
            SESSION_DRIVER: file
            SCOUT_DRIVER: tntsearch
            MAIL_MAILER: log
            MAIL_FROM_NAME: Koel
            TRUSTED_HOSTS: "127.0.0.1,localhost"
          DB_CONNECTION: "{{ services.db.exports.connection }}"
          DB_DATABASE: "{{ services.db.exports.database }}"
          APP_URL: "{{ origin }}"
          QUEUE_CONNECTION: '{{ services.queue?.exports.connection ?? "sync" }}'
          AUDIO_ANALYSIS_QUEUE: '{{ services.queue?.exports.analysisQueue ?? null }}'
          BROADCAST_CONNECTION: '{{ services.reverb?.exports.driver ?? "null" }}'
          REVERB_HOST: '{{ services.reverb?.exports.host ?? null }}'
          REVERB_PORT: '{{ services.reverb?.exports.port ?? null }}'
          REVERB_SCHEME: '{{ services.reverb?.exports.scheme ?? null }}'
          KOEL_DEMO: "false"
        ready:
          http: "{{ origin }}/api/ping"
          timeout: 30s
          interval: 500ms
        verify:
          home:
            http: "{{ origin }}/"
            status: 200
            bodyContains:
              - "window.KOEL ="
              - "<div id=\"app\"></div>"
              - "<title>Koel</title>"
          api-ping:
            command: |
              set -eu
              if [ -f public/hot ]; then
                code="$(curl -fsS -o /dev/null -w '%{http_code}' "{{ origin }}/api/ping")"
                test "$code" = "200"
              else
                expected="$(cat public/build/build-id)"
                actual="$(curl -fsS -D - -o /dev/null "{{ origin }}/api/ping" | awk 'tolower($1)=="x-koel-build:"{gsub(/\r/,"",$2); print $2}')"
                test -n "$expected"
                test "$actual" = "$expected"
              fi
          manifest:
            http: "{{ origin }}/manifest.json"
            status: 200
            json:
              name: "Koel"

      demo:
        <<: *app_base
        env:
          <<: *app_env
          KOEL_DEMO: "true"
        verify:
          demo-session:
            command: |
              set -eu
              cookie_file="storage/app/.runtree-demo-cookies.$$"
              trap 'rm -f "$cookie_file"' EXIT
              body="$(curl -fsSL -c "$cookie_file" -b "$cookie_file" "{{ origin }}/")"
              printf '%s' "$body" | grep -q '"is_demo":true'
              printf '%s' "$body" | grep -q 'window\.KOEL\.demo_account ='
          api-ping:
            command: |
              set -eu
              if [ -f public/hot ]; then
                code="$(curl -fsS -o /dev/null -w '%{http_code}' "{{ origin }}/api/ping")"
                test "$code" = "200"
              else
                expected="$(cat public/build/build-id)"
                actual="$(curl -fsS -D - -o /dev/null "{{ origin }}/api/ping" | awk 'tolower($1)=="x-koel-build:"{gsub(/\r/,"",$2); print $2}')"
                test -n "$expected"
                test "$actual" = "$expected"
              fi
          manifest:
            http: "{{ origin }}/manifest.json"
            status: 200
            json:
              name: "Koel"

  queue:
    environments:
      local: &queue_base
        command: php artisan queue:work --queue=default --tries=3 --sleep=1
        prepare:
          - bootstrap-php
        beforeStart:
          - migrate-queue-db
        envFiles:
          - path: .env
            required: false
        env:
          <<: *laravel_env
          DB_CONNECTION: "{{ services.db.exports.connection }}"
          DB_DATABASE: "{{ services.db.exports.database }}"
          QUEUE_CONNECTION: database
        exports:
          connection: database
          analysisQueue: ""
        verify:
          queue-monitor:
            command: php artisan queue:monitor default --no-interaction

      analysis:
        <<: *queue_base
        command: php artisan queue:work --queue=default,analysis --tries=3 --sleep=1
        env:
          <<: *laravel_env
          DB_CONNECTION: "{{ services.db.exports.connection }}"
          DB_DATABASE: "{{ services.db.exports.database }}"
          QUEUE_CONNECTION: database
          AUDIO_ANALYSIS_QUEUE: analysis
        exports:
          connection: database
          analysisQueue: analysis
        verify:
          queue-monitor:
            command: php artisan queue:monitor default,analysis --no-interaction

  scheduler:
    environments:
      local:
        command: php artisan schedule:work
        prepare:
          - bootstrap-php
        beforeStart:
          - migrate-scheduler-db
        envFiles:
          - path: .env
            required: false
        env:
          <<: *laravel_env
          DB_CONNECTION: "{{ services.db.exports.connection }}"
          DB_DATABASE: "{{ services.db.exports.database }}"
        verify:
          schedule-list:
            command: |
              set -eu
              output="$(php artisan schedule:list --no-interaction)"
              count="$(printf '%s\n' "$output" | grep -c 'RunCommandJob')"
              test "$count" -ge 1

  reverb:
    environments:
      local:
        command: php artisan reverb:start --host=127.0.0.1 --port={{ port }} --hostname=127.0.0.1
        route: true
        prepare:
          - bootstrap-php
          - bootstrap-reverb
        envFiles: *app_env_files
        env:
          <<: *laravel_env
          BROADCAST_CONNECTION: reverb
          REVERB_SERVER_HOST: 127.0.0.1
          REVERB_SERVER_PORT: "{{ port }}"
          REVERB_HOST: 127.0.0.1
          REVERB_PORT: "{{ port }}"
          REVERB_SCHEME: http
        exports:
          driver: reverb
          host: 127.0.0.1
          port: "{{ port }}"
          scheme: http
        ready:
          tcp: "127.0.0.1:{{ port }}"
          timeout: 30s
          interval: 500ms
        verify:
          websocket-handshake:
            command: |
              set -eu
              test -n "${REVERB_APP_KEY:-}"
              headers="$(curl -sS -D - -o /dev/null --max-time 2 \
                -H 'Connection: Upgrade' \
                -H 'Upgrade: websocket' \
                -H 'Sec-WebSocket-Version: 13' \
                -H 'Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==' \
                "http://127.0.0.1:{{ port }}/app/${REVERB_APP_KEY}?protocol=7&client=js&version=8.4.0&flash=false" || true)"
              printf '%s\n' "$headers" | grep -qi '^HTTP/.* 101 '

  vite:
    environments:
      dev:
        scope: worktree
        command: pnpm exec vp dev --host 127.0.0.1 --port {{ port }} --strictPort
        route: true
        prepare:
          - bootstrap-frontend
        ready:
          http: "{{ origin }}/@vite/client"
          timeout: 30s
          interval: 500ms
        verify:
          hmr-client:
            http: "{{ origin }}/@vite/client"
            status: 200
            bodyContains:
              - "createHotContext"
          hot-file:
            command: |
              set -eu
              test -f public/hot
              hot_url="$(tr -d '\r\n' < public/hot)"
              test "$hot_url" = "{{ origin }}"

  docs:
    environments:
      local:
        command: pnpm exec vitepress dev docs --host 127.0.0.1 --port {{ port }} --strictPort
        route: true
        prepare:
          - bootstrap-frontend
        ready:
          http: "{{ origin }}/"
          timeout: 30s
          interval: 500ms
        verify:
          site-data:
            http: "{{ origin }}/@id/@siteData"
            status: 200
            bodyContains:
              - "koel"
              - "The official documentation for Koel"

verify:
  reverb-origin-agreement:
    command: |
      set -eu
      test -n "${REVERB_APP_KEY:-}"
      body="$(curl -fsS "{{ services.app.origin }}/")"
      printf '%s' "$body" | grep -q "\"reverb\":{\"app_key\":\"${REVERB_APP_KEY}\",\"host\":\"127.0.0.1\",\"port\":{{ services.reverb.exports.port }},\"tls\":false}"
    envFrom: app

  vite-hot-agreement:
    command: |
      set -eu
      hot_url="$(tr -d '\r\n' < public/hot)"
      test "$hot_url" = "{{ services.vite.origin }}"
      body="$(curl -fsS "{{ services.app.origin }}/")"
      printf '%s' "$body" | grep -q "{{ services.vite.origin }}/@vite/client"
```
