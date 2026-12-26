---
protocol_version: 1
protocol_commit: 4256e917cce4ea0ba4825e046414f85259039c70
trial_id: "81ce3abb"
date: "2026-12-26"
project: "mastodon"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: "2026-12-25_mastodon_antigravity-gemini-helium-high-96ea12e3.md"
baseline_runtree_commit: "8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913"
repo_url: "https://github.com/mastodon/mastodon"
repo_commit: "404178eb7d9a31ea55464c1811dff2eb26fcafe5"
repo_license: "AGPL-3.0-only"

runtree_version: "0.2.0"
runtree_commit: "4256e917cce4ea0ba4825e046414f85259039c70"
runtree_dirty: false
binary_sha256: "faae910abcdcc1b62faae109afccf606d5459d0f055020334a87294be73f9225"
config_sha256: "83499804fbc1bdd5bda74ee2727cc8f1333c034aa90418c49da49135cf273368"
replayable: false
preset: "full"
selections: {"db": "docker", "redis": "docker", "sidekiq": "local", "stream": "local", "vite": "local", "web": "local"}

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

outcome: "fail"
assessment:
  judge_model: antigravity-remote-coordinator
  comparable: true
  blocker_category: null
  first_failed_gate: 3
  scenario_passed: null
gap_categories: ["isolation", "observability"]
rubric_score: 10
rubric_scores:
  capability_decomposition: 2
  env_and_endpoints: 2
  worktree_isolation: 0
  lifecycle: 2
  verification: 2
  diagnostics: 2

timings_sec:
  turn1_setup: 374.1401
  turn2_presets: 15.4982
  total_agent_setup: 389.6383
  cold_start: 22.8934
  second_worktree_start: null

tokens:
  input: 195536
  cache_read: 4906338
  output: 40924
  thinking: 22414
  total: 236460

activity:
  agent_turns: 2
  total_tool_calls: 94
  runtree_cli_calls: 41
  runtree_cli_errors: 4

verification:
  main_configured: 6
  main_passed: 6
  linked_configured: null
  linked_passed: null
gates:
  context_uncontaminated: true
  zero_app_source_diff: true
  schema_valid: true
  configuration_safe: true
  main_cold_start_and_verify: true
  independent_oracle_main: true
  concurrent_second_worktree: false
  clean_teardown: true
---

## 1. Trial Context & Host Baseline

- **Project:** Mastodon (`https://github.com/mastodon/mastodon` @ `404178eb7d9a31ea55464c1811dff2eb26fcafe5`, AGPL-3.0-only, Tier 2)
- **Baseline:** Round 3 [`96ea12e3`](2026-12-25_mastodon_antigravity-gemini-helium-high-96ea12e3.md) (`8e6f94a`)
- **Host:** Ubuntu 24.04.5 LTS (`x86_64`), 4 vCPUs, 15.64 GiB RAM, 38.15 GiB free disk, Docker `29.10.0`, Compose `v5.8.0`
- **Phase 0 Bootstrap (untimed):** Ruby `4.0.10`, Node `24.24.0`, Yarn `4.19.0`; pre-pulled `postgres:14-alpine` and `redis:7-alpine` from `docker-compose.yml`.

## 2. Setup Agent Execution & Audit

- **Harness / Model:** Antigravity CLI (`agy 1.6.1`), `gemini-helium-high` (`thinking_level: high`).
- **Turn 1 (`374.14s`):** Authored `runtree.yaml` with `db` (`docker`/`local`), `redis` (`docker`/`local`), `web`, `vite`, `sidekiq`, `stream`, and `storybook`, installed Ruby/JS deps, prepared Postgres, and live-verified all 6 services without pre-creating presets.
- **Turn 2 (`15.50s`):** Added `defaultPreset: full` (`db`, `redis`, `web`, `vite`, `sidekiq`, `stream`) and `web-only` (omitting `sidekiq` and `stream`) and verified `full` (`6/6`).
- **Audit (`audit_agy.py`):** Passed cleanly (`auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `0` violations). Cumulative `--conversation` token accounting: `236,460` total tokens (`195,536` input, `40,924` output, `22,414` thinking, `4,906,338` cache_read), `94` tool calls, `41` runtree CLI calls, `4` CLI errors.
- **Organic `v0.2.0` Adoption:** Used `prepare` tasks (`js_deps`, etc.); did not adopt `{{ worktree.dataDir }}` or `{{ run.dir }}`.

## 3. Verification Gates (Gates 1–4)

- **Gate 1 (Source & Config Safety — PASS):** `git status --porcelain` showed only `?? runtree.yaml`; `git diff` empty; `explain --json` and `explain -p web-only --json` valid; `config_sha256` `83499804fbc1bdd5bda74ee2727cc8f1333c034aa90418c49da49135cf273368`.
- **Gate 2 (Main Cold Start & Independent Oracle — PASS):** After `stop --all` and `daemon stop`, cold start succeeded in `22.89s` (run `2dae7a483a7a`: `db` `5704`, `redis` `5705`, `stream` `http://127.0.0.1:5702`, `web` `http://127.0.0.1:5703`, `vite` `http://localhost:3036`, `sidekiq` running). `verify --json` passed `6/6` (`sidekiq.ready_marker`, `stream.health`, `vite.client`, `web.health`, `web.instance`, `web_stream_origin`). Independent oracle confirmed `/health` HTTP 200 (`OK`), `/api/v2/instance` HTTP 200 (`domain: "127.0.0.1:5703"`, `streaming: "ws://127.0.0.1:5702"`), `/api/v1/streaming/health` HTTP 200 (`OK`), Sidekiq `processes` key active in `rt-rt_eval_81ce3abb-redis-main`, and browser verification (`browser` subagent `Model: flash`) rendered Mastodon's Explore UI (`Explore - Mastodon (Dev)`) with Vite JS/CSS assets cleanly on reload (one minor HMR WebSocket CSP mismatch `ws://127.0.0.1:3036` vs `ws://localhost:3036`).
- **Gate 3 (Concurrent Linked Worktree — FAIL):** `wt new eval-wt-2` succeeded, but `start -w eval-wt-2` failed immediately (`1.66s`, `exitCode: 5`) with `PORT_IN_USE`: `Fixed port 3036 for service "vite" is already in use by worktree "main" service "vite" (local)`. The Setup Agent misread Mastodon's Vite configuration as lacking an env var override and pinned `vite` to `scope: worktree` with `route.appPort: 3036` (`--port 3036 --strictPort`), preventing two concurrent worktrees (`VITE_RUBY_PORT` allows dynamic port allocation, as demonstrated in Round 3 `96ea12e3`). `main` remained unaffected and both checkouts stayed git-clean.
- **Gate 4 (Clean Teardown — PASS):** `wt rm eval-wt-2 --force`, `stop --all`, and `daemon stop` exited cleanly with zero surviving trial PIDs, listeners, or Docker containers (both `rt-rt_eval_81ce3abb-pg-main` and `rt-rt_eval_81ce3abb-redis-main` stopped and removed via `--rm` + trap).

## 4. Non-Gating `v0.2.0` `runtree ci` Smoke Probe

- `runtree ci --json` passed in `27.52s` (`exitCode: 0`, `startupDurationMs: 23162`, `verifyDurationMs: 2918`, `6/6` checks passed) and left zero running containers after exit.

## 5. Product Findings & Gaps

1. **Setup Agent fixed-port regression on `vite` (`isolation`):** Pinning `vite` to `route.appPort: 3036` with `scope: worktree` caused an immediate `PORT_IN_USE` collision on Gate 3. Notably, `runtree`'s structured error message and hint (`omit route.appPort to allocate distinct ports`) were crisp and accurate.
2. **Linux `ProcessTreeSampler` per-TID `rssBytes` overcount (`observability`):** `status` reported `10.21 GB` for `web` (30 procs) and `9.73 GB` for `vite` (23 procs) simultaneously on a `15.64 GiB` VM.

### Rubric Justification (10/12)
- **Capability decomposition (2/2):** Full 6-service stack + Storybook + `full` and `web-only` presets.
- **Env & endpoints (2/2):** Correct `STREAMING_API_BASE_URL`, per-worktree DB/Redis containers, and cross-service `web_stream_origin` verification.
- **Worktree isolation (0/2):** Fixed `appPort: 3036` on `scope: worktree` `vite` blocked concurrent linked worktrees.
- **Lifecycle (2/2):** Trap-based `docker stop` with `--rm` left zero orphan containers and passed `runtree ci` cleanly.
- **Verification (2/2):** 6 substantive checks including cross-service JSON field verification.
- **Diagnostics (2/2):** Full URL map, readiness probes, and structured logs.

## 6. Authored `runtree.yaml`

Verbatim secret-free `runtree.yaml` authored by the Setup Agent (SHA-256 verified against `config_sha256`). Kept `replayable: false` because Gate 3 failed due to fixed `appPort: 3036` on `vite`.

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: mastodon

routing:
  mode: direct
  host: 127.0.0.1

tasks:
  bundle_deps:
    description: Install Ruby dependencies from Gemfile.lock if missing or out of sync
    scope: worktree
    timeout: 10m
    check: bundle check >/dev/null 2>&1
    command: bundle install

  js_deps:
    description: Install JavaScript dependencies with Yarn if node_modules/.yarn-state.yml is missing
    scope: worktree
    timeout: 10m
    check: test -f node_modules/.yarn-state.yml
    command: bin/yarn install --immutable

  assets_dev:
    description: Build development Vite assets if public/packs-dev/.vite/manifest.json is missing
    scope: worktree
    timeout: 5m
    check: test -f public/packs-dev/.vite/manifest.json
    command: bin/yarn build:development

  db_prepare:
    description: Prepare PostgreSQL database (create, load schema, seed, or migrate)
    scope: worktree
    timeout: 5m
    envFiles:
      - path: .env.development
        required: true
        secret: true
    env:
      RAILS_ENV: development
      LOCAL_DOMAIN: localhost
      DB_HOST: "{{ services.db.exports.host }}"
      DB_PORT: "{{ services.db.exports.port }}"
      DB_USER: "{{ services.db.exports.user }}"
      DB_PASS: "{{ services.db.exports.password }}"
      DB_NAME: "{{ services.db.exports.database }}"
      REDIS_HOST: "{{ services.redis.exports.host }}"
      REDIS_PORT: "{{ services.redis.exports.port }}"
      REDIS_DB: "{{ services.redis.exports.db }}"
    check:
      timeout: 1m
      command: |
        set -e
        PGPASSWORD="$DB_PASS" psql -h "$DB_HOST" -p "$DB_PORT" -U "$DB_USER" -d "$DB_NAME" -tAc "SELECT 1 FROM schema_migrations LIMIT 1" >/dev/null 2>&1 || exit 1
        bin/rails db:abort_if_pending_migrations >/dev/null 2>&1 || exit 1
    command: bin/rails db:prepare

services:
  db:
    environments:
      docker:
        scope: worktree
        ports: [pg]
        envPassthrough: [COMPOSE_PROJECT_NAME]
        env:
          PG_CONTAINER: "rt-${COMPOSE_PROJECT_NAME:-mastodon}-pg-{{ worktree.slug }}"
          PG_VOLUME: "rt-${COMPOSE_PROJECT_NAME:-mastodon}-pg-{{ worktree.slug }}"
        stopTimeout: 15s
        command: |
          set -e
          docker volume create "$PG_VOLUME" >/dev/null
          cleanup() {
            docker stop -t 5 "$PG_CONTAINER" >/dev/null 2>&1 || true
          }
          trap cleanup INT TERM
          docker run --rm \
            --name "$PG_CONTAINER" \
            --shm-size 256m \
            -e POSTGRES_HOST_AUTH_METHOD=trust \
            -e POSTGRES_USER=postgres \
            -e POSTGRES_PASSWORD=postgres \
            -e POSTGRES_DB=postgres \
            -v "$PG_VOLUME:/var/lib/postgresql/data" \
            -p "127.0.0.1:{{ ports.pg }}:5432" \
            postgres:14-alpine &
          pid=$!
          rc=0
          wait "$pid" || rc=$?
          cleanup
          wait "$pid" 2>/dev/null || true
          exit "$rc"
        exports:
          host: 127.0.0.1
          port: "{{ ports.pg }}"
          user: postgres
          password: postgres
          database: "mastodon_{{ worktree.dbSlug }}_development"
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            hint: Install and start Docker to run the postgres:14-alpine container.
          psql:
            command: command -v psql >/dev/null 2>&1
            hint: Install postgresql-client (psql) for readiness checks and database inspection.
        ready:
          command: pg_isready -h 127.0.0.1 -p {{ ports.pg }} -U postgres
          interval: 1s
          timeout: 60s
      local:
        exports:
          host: 127.0.0.1
          port: "5432"
          user: "${DB_USER:-postgres}"
          password: "${DB_PASS:-}"
          database: "mastodon_{{ worktree.dbSlug }}_development"
        prerequisites:
          psql:
            command: command -v psql >/dev/null 2>&1
            hint: Install PostgreSQL 14+ (see docs/DEVELOPMENT.md) and postgresql-client.
          pg_running:
            command: pg_isready -h 127.0.0.1 -p 5432 >/dev/null 2>&1
            hint: Start your local PostgreSQL server on 127.0.0.1:5432, or use db=docker.
        verify:
          ready:
            command: pg_isready -h 127.0.0.1 -p 5432

  redis:
    environments:
      docker:
        scope: worktree
        ports: [redis]
        envPassthrough: [COMPOSE_PROJECT_NAME]
        env:
          REDIS_CONTAINER: "rt-${COMPOSE_PROJECT_NAME:-mastodon}-redis-{{ worktree.slug }}"
          REDIS_VOLUME: "rt-${COMPOSE_PROJECT_NAME:-mastodon}-redis-{{ worktree.slug }}"
        stopTimeout: 15s
        command: |
          set -e
          docker volume create "$REDIS_VOLUME" >/dev/null
          cleanup() {
            docker stop -t 5 "$REDIS_CONTAINER" >/dev/null 2>&1 || true
          }
          trap cleanup INT TERM
          docker run --rm \
            --name "$REDIS_CONTAINER" \
            -v "$REDIS_VOLUME:/data" \
            -p "127.0.0.1:{{ ports.redis }}:6379" \
            redis:7-alpine &
          pid=$!
          rc=0
          wait "$pid" || rc=$?
          cleanup
          wait "$pid" 2>/dev/null || true
          exit "$rc"
        exports:
          host: 127.0.0.1
          port: "{{ ports.redis }}"
          db: "0"
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            hint: Install and start Docker to run the redis:7-alpine container.
        ready:
          tcp: "127.0.0.1:{{ ports.redis }}"
          tcpSend: "PING\r\n"
          tcpExpect: "+PONG"
          interval: 1s
          timeout: 30s
      local:
        exports:
          host: 127.0.0.1
          port: "6379"
          db: "0"
        prerequisites:
          redis_cli:
            command: command -v redis-cli >/dev/null 2>&1
            hint: Install Redis 7+ (see docs/DEVELOPMENT.md) or use redis=docker.
          redis_running:
            command: redis-cli -h 127.0.0.1 -p 6379 ping | grep -q PONG
            hint: Start your local Redis server on 127.0.0.1:6379, or use redis=docker.
        verify:
          ping:
            command: redis-cli -h 127.0.0.1 -p 6379 ping | grep -q PONG

  web:
    environments:
      local:
        prepare: [bundle_deps, js_deps, assets_dev]
        dependsOn: [db, redis]
        beforeStart: [db_prepare]
        envFiles:
          - path: .env.development
            required: true
            secret: true
        env:
          RAILS_ENV: development
          BIND: 127.0.0.1
          LOCAL_DOMAIN: "127.0.0.1:{{ port }}"
          REMOTE_DEV: "1"
          DB_HOST: "{{ services.db.exports.host }}"
          DB_PORT: "{{ services.db.exports.port }}"
          DB_USER: "{{ services.db.exports.user }}"
          DB_PASS: "{{ services.db.exports.password }}"
          DB_NAME: "{{ services.db.exports.database }}"
          REDIS_HOST: "{{ services.redis.exports.host }}"
          REDIS_PORT: "{{ services.redis.exports.port }}"
          REDIS_DB: "{{ services.redis.exports.db }}"
          STREAMING_API_BASE_URL: "{{ services.stream?.wsOrigin ?? null }}"
        command: bundle exec puma -C config/puma.rb
        route: true
        links:
          web_health: "{{ origin }}/health"
          instance: "{{ origin }}/api/v2/instance"
          letter_opener: "{{ origin }}/letter_opener"
        prerequisites:
          bundle:
            command: command -v bundle >/dev/null 2>&1
            hint: Install Ruby 4.0.10 (see .ruby-version) and Bundler.
        ready:
          http: "{{ origin }}/health"
          status: 200
          bodyContains: "OK"
          interval: 2s
          timeout: 2m
        verify:
          health:
            http: "{{ origin }}/health"
            status: 200
            bodyContains: "OK"
          instance:
            http: "{{ origin }}/api/v2/instance"
            status: 200
            timeout: 2m
            json:
              domain: "127.0.0.1:{{ port }}"
              source_url: "https://github.com/mastodon/mastodon"

  sidekiq:
    environments:
      local:
        prepare: [bundle_deps]
        dependsOn: [db, redis]
        beforeStart: [db_prepare]
        envFiles:
          - path: .env.development
            required: true
            secret: true
        env:
          RAILS_ENV: development
          LOCAL_DOMAIN: "127.0.0.1:{{ services.web?.port ?? '3000' }}"
          DB_HOST: "{{ services.db.exports.host }}"
          DB_PORT: "{{ services.db.exports.port }}"
          DB_USER: "{{ services.db.exports.user }}"
          DB_PASS: "{{ services.db.exports.password }}"
          DB_NAME: "{{ services.db.exports.database }}"
          REDIS_HOST: "{{ services.redis.exports.host }}"
          REDIS_PORT: "{{ services.redis.exports.port }}"
          REDIS_DB: "{{ services.redis.exports.db }}"
          MASTODON_SIDEKIQ_READY_FILENAME: "sidekiq-{{ run.id }}.ready"
        command: |
          rm -f "tmp/sidekiq-{{ run.id }}.ready"
          exec bundle exec sidekiq
        prerequisites:
          bundle:
            command: command -v bundle >/dev/null 2>&1
            hint: Install Ruby 4.0.10 (see .ruby-version) and Bundler.
        ready:
          command: test -f "tmp/sidekiq-{{ run.id }}.ready"
          interval: 1s
          timeout: 90s
        verify:
          ready_marker:
            command: test -f "tmp/sidekiq-{{ run.id }}.ready"

  stream:
    environments:
      local:
        prepare: [js_deps]
        dependsOn: [db, redis]
        beforeStart: [db_prepare]
        env:
          NODE_ENV: development
          BIND: 127.0.0.1
          DB_HOST: "{{ services.db.exports.host }}"
          DB_PORT: "{{ services.db.exports.port }}"
          DB_USER: "{{ services.db.exports.user }}"
          DB_PASS: "{{ services.db.exports.password }}"
          DB_NAME: "{{ services.db.exports.database }}"
          REDIS_HOST: "{{ services.redis.exports.host }}"
          REDIS_PORT: "{{ services.redis.exports.port }}"
          REDIS_DB: "{{ services.redis.exports.db }}"
        command: node ./streaming/index.js
        route: true
        links:
          stream_health: "{{ origin }}/api/v1/streaming/health"
          metrics: "{{ origin }}/metrics"
        prerequisites:
          node:
            command: command -v node >/dev/null 2>&1
            hint: Install Node.js >=24 (see .nvmrc / package.json engines).
        ready:
          http: "{{ origin }}/api/v1/streaming/health"
          status: 200
          bodyContains: "OK"
          interval: 1s
          timeout: 30s
        verify:
          health:
            http: "{{ origin }}/api/v1/streaming/health"
            status: 200
            bodyContains: "OK"

  vite:
    environments:
      local:
        scope: worktree
        prepare: [js_deps]
        # Fixed port 3036 is required by config/vite.yml, vite.config.mts (server.port / ws.clientPort),
        # lib/vite/dev_server.rb, and config/initializers/content_security_policy.rb (no env var override).
        command: ./node_modules/.bin/vite dev --host localhost --port 3036 --strictPort
        route:
          host: localhost
          appPort: 3036
        prerequisites:
          node:
            command: command -v node >/dev/null 2>&1
            hint: Install Node.js >=24 (see .nvmrc / package.json engines).
        ready:
          http: "{{ origin }}/packs-dev/@vite/client"
          status: 200
          interval: 1s
          timeout: 60s
        verify:
          client:
            http: "{{ origin }}/packs-dev/@vite/client"
            status: 200
            bodyContains: "vite"

  storybook:
    environments:
      local:
        prepare: [js_deps]
        command: ./node_modules/.bin/storybook dev --host 127.0.0.1 --port {{ port }} --ci --no-open --disable-telemetry
        route: true
        prerequisites:
          node:
            command: command -v node >/dev/null 2>&1
            hint: Install Node.js >=24 (see .nvmrc / package.json engines).
        ready:
          http: "{{ origin }}/"
          status: 200
          interval: 2s
          timeout: 2m
        verify:
          home:
            http: "{{ origin }}/"
            status: 200
            bodyContains: "Storybook"

verify:
  web_stream_origin:
    http: "{{ services.web.origin }}/api/v2/instance"
    status: 200
    json:
      configuration.urls.streaming: "{{ services.stream.wsOrigin }}"

defaultPreset: full

presets:
  full:
    db: docker
    redis: docker
    web: local
    vite: local
    sidekiq: local
    stream: local
  web-only:
    db: docker
    redis: docker
    web: local
    vite: local
```
