---
protocol_version: 1
protocol_commit: 8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913
trial_id: "96ea12e3"
date: "2026-12-25"
project: "mastodon"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: "2026-12-24_mastodon_antigravity-gemini-helium-high-edbe9182.md"
baseline_runtree_commit: "4aad9050bcf03f08eb245d1edf741e80dc99aee9"
repo_url: "https://github.com/mastodon/mastodon"
repo_commit: "404178eb7d9a31ea55464c1811dff2eb26fcafe5"
repo_license: "AGPL-3.0-only"

runtree_version: "0.1.0-alpha.3"
runtree_commit: "8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913"
runtree_dirty: false
binary_sha256: "23bd84262b3a534d96774a1ea82989e5a274e77b3879dfbd585e1263cd89291e"
config_sha256: "3b7304e50d6aa3586831327d67f2dce4e75f82d970a4aea9689137d994440899"
replayable: false
preset: "full"
selections: {"db": "docker", "redis": "docker", "sidekiq": "local", "streaming": "local", "vite": "local", "web": "local"}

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

outcome: "fail"
assessment:
  judge_model: antigravity-remote-coordinator
  comparable: true
  blocker_category: null
  first_failed_gate: 3
  scenario_passed: null
gap_categories:
  - worktree-or-lifecycle
  - ecosystem-quirk
rubric_score: 10
rubric_scores:
  capability_decomposition: 2
  env_and_endpoints: 2
  worktree_isolation: 0
  lifecycle: 2
  verification: 2
  diagnostics: 2

timings_sec:
  turn1_setup: 335.8384
  turn2_presets: 17.0363
  total_agent_setup: 352.8747
  cold_start: 24.989
  second_worktree_start: null

tokens:
  input: 172616
  cache_read: 3822313
  output: 35606
  thinking: 19259
  total: 208222

activity:
  agent_turns: 2
  total_tool_calls: 91
  runtree_cli_calls: 67
  runtree_cli_errors: 3

verification:
  main_configured: 9
  main_passed: 9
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

# Eval Report: `mastodon` — `fresh` · `96ea12e3`

## 1. Executive Summary & Gate Funnel

- **Overall outcome and first failed assertion:** **Fail at Gate 3 (`3/4` gates passed, `10/12` rubric).** Gates 1, 2, and 4 all passed cleanly — primary cold start completed in `24.989s` with `9/9` verify checks passing, `/health` `OK` (`200`), `/api/v2/instance` returning matching `domain` and `configuration.urls.streaming` (`ws://127.0.0.1:4438`), `/api/v1/streaming/health` `OK` (`200`), Sidekiq registered in Redis DB `0`, and Mastodon Explore rendering cleanly in Chromium with working Vite assets. Gate 3 failed fast (`1.54s`, exit `5`, `PORT_IN_USE`) before running `prepare` because `vite=local` pinned fixed `route.appPort: 3036` instead of overriding Vite Ruby's port dynamically via `VITE_RUBY_PORT`.
- **Inputs:** Fresh pinned `mastodon` (`404178eb7d9a31ea55464c1811dff2eb26fcafe5`, AGPL-3.0-only), standard scenario, clean release `runtree 0.1.0-alpha.3` (`8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913`, `runtree_dirty: false`). Host environment: Ruby `4.0.10`, Bundler `4.1.1`, Node `v24.24.0`, Yarn `4.19.0`, Docker `29.10.0` (pre-pulled `postgres:14-alpine` and `redis:7-alpine`).
- **Replay fixture:** None (`fresh` mode).
- **Comparison baseline:** Matched against `2026-12-24_mastodon_antigravity-gemini-helium-high-edbe9182.md` (`4aad9050bcf03f08eb245d1edf741e80dc99aee9`, same pinned SHA, host class, harness, model, thinking level, `full` preset). Same Gate 3 outcome (`3/4`, `10/12` rubric) due to the recurring `vite=local` `appPort: 3036` choice, but with substantial efficiency gains: setup time dropped **`-14.9%`** (`414.60s` -> `352.87s`), total tokens dropped **`-21.3%`** (`264,560` -> `208,222`), `verify` coverage expanded to `9/9` (adding `sidekiq.redis-heartbeat` and `streaming-origin-agreement`), and Gate 3 failed fast in **`1.54s`** before `prepare` instead of wasting minutes installing gems/Yarn packages in `eval-wt-2`.
- **What Worked Smoothly:** Clean repository-scoped shared `db=docker` and `redis=docker` containers with per-worktree `DB_NAME: "mastodon_{{ worktree.dbSlug }}"` and `REDIS_DB: "{{ worktree.slot % 16 }}"`, `.env.development` loaded with `secret: true`, `worktree.preRemove` dropping per-worktree PostgreSQL databases safely, and both `full` (`defaultPreset`) and `web-only` presets configured in `17.04s` in Turn 2.
- **Primary Friction / Blockers:** `vite=local` pinned fixed `route.appPort: 3036` citing `config/vite.yml` and `vite.config.mts`, blocking concurrent worktrees (`PORT_IN_USE` at Gate 3) and causing a minor CSP warning in Chromium (`connect-src` allowed `ws://localhost:3036/` while Vite served on `127.0.0.1:3036`).

## 2. Timings, Token Usage & runtree CLI Trajectory

- **Evidence:** Harness `Antigravity CLI (agy 1.6.1)` pinned explicitly to `--model gemini-helium-high` (`thinking_level: high`). Audited Turn 1 and Turn 2 `stream-json` NDJSON logs via `audit_agy.py`: `auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `models: ["gemini-helium-high", "gemini-helium-high"]`, `init.cwd` matched the trial clone, and `<home>/.gemini` contained zero `runtree` rules or skills. Token counters come from Turn 2's cumulative `result.usage` on `--conversation` resume, verified against disjoint `DONE` `step_update` sums (Turn 1: `input=160,278`, `output=33,684`, `thinking=18,446`, `cache_read=3,310,577`, `total=193,962`; Turn 2: `input=12,338`, `output=1,922`, `thinking=813`, `cache_read=511,736`, `total=14,260`; cumulative `total=208,222`). Wall-clock timings: Turn 1 `335.8384s`, Turn 2 `17.0363s`, total `352.8747s`.
- **Docs & Schema Queries Run by Agent:** `docs --section worktrees`, `tasks`, `templates`, `docs --schema RouteConfig --fields-only`, `docs --schema RuntreeConfig --field verify`, `inspect config --paths`, `init --json`, `inspect`, `explain`, `doctor`, and `start --dry-run` across `67` estimated CLI calls (`91` total tool calls).
- **runtree Error Codes Hit & Recovery:**
  - `CONFIG_UNKNOWN_FIELD` (count: `1`) — Misplaced field under service instead of environment; fixed via schema hint.
  - `VERIFY_FAILED` (count: `2`) — Refined `web` / `sidekiq` verification assertions during Turn 1; resolved cleanly.

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- **Explicit Selection Tested:** `db=docker redis=docker sidekiq=local streaming=local vite=local web=local` (plus `storybook=local` live-verified in Turn 1).
- **Preset Tested:** `full` (`defaultPreset`), plus `web-only` validated via `explain -p web-only --json` (`ok: true`, `verifyCount: 4`).
- **Main and linked checks:** Stopped active runs and daemon (`running: false`) before cold start.
  - `main` (`id: 8c6d5a6ec2d3`): cold-started in `24.989s` (`db=127.0.0.1:4440`, `redis=127.0.0.1:4441`, `streaming=http://127.0.0.1:4438`, `web=http://127.0.0.1:4439`, `vite=http://127.0.0.1:3036`, `sidekiq` running, `verify: 9/9`). Independent oracle passed: `/health` -> `OK` (`200`), `/api/v1/streaming/health` -> `OK` (`200`), `/api/v2/instance` -> `domain: "127.0.0.1:4439"`, `version: "5.1.0-alpha.4"`, `configuration.urls.streaming: "ws://127.0.0.1:4438"`, Sidekiq registered in Redis DB `0` (`devbox:1035277:23cb838232e7`), Vite delivered `/packs-dev/@vite/client` (`200`, `224,524` bytes), and Chromium rendered `Explore - Mastodon (Dev)` cleanly with working CSS/JS assets (aside from one CSP `connect-src` warning for `ws://127.0.0.1:3036/` vs `ws://localhost:3036/`).
  - `eval-wt-2`: `runtree wt new eval-wt-2` succeeded, then `runtree start -w eval-wt-2 --compact --json` failed fast in **`1.54s`** with `PORT_IN_USE` (`Fixed port 3036 for service "vite" is already in use by worktree "main" service "vite"`), before executing any `prepare` task.
- **Other workflows:** `web-only` validated by `explain -p web-only --json` (`ok: true`, `verifyCount: 4`); `storybook=local` live-verified in Turn 1.
- **Optional scenario and teardown:** `runtree wt rm eval-wt-2 --force` ran `preRemove`, `runtree stop --all`, and `runtree daemon stop` (`running: false`) left zero surviving PIDs, listeners, or containers; the shared `rt_eval_96ea12e3-pg-data` Docker volume was cleaned up after teardown.
- **Isolation & Sharing Observations:** Shared repository-scoped PostgreSQL and Redis plus per-worktree DB names and Redis DB indexes are textbook, but fixed `vite` `appPort: 3036` prevents two Mastodon worktrees from running simultaneously.

## 4. Qualitative Rubric

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Capability Decomposition | 2 | Split `Procfile.dev` cleanly into `db`, `redis`, `web`, `sidekiq`, `streaming`, `vite`, and `storybook`, documenting exclusions for Elasticsearch, LibreTranslate, and production compose. |
| 2 | Non-Invasive Env & Endpoint Wiring | 2 | Wired `DB_*`, `REDIS_*`, `LOCAL_DOMAIN`, `WEB_DOMAIN`, `STREAMING_API_BASE_URL`, and `secret: true` on `.env.development` cleanly with zero tracked edits. |
| 3 | Worktree & State Isolation | 0 | Pinning `vite=local` to fixed `route.appPort: 3036` caused immediate `PORT_IN_USE` failure on Gate 3, blocking concurrent worktrees (despite `db` and `redis` isolation being spotless). |
| 4 | Idempotent Lifecycle Tasks & Checks | 2 | Stateless `check:` commands on `bundle-install`, `yarn-install`, and `vite-build-dev`, plus `beforeStart: [db-prepare]` and `worktree.preRemove` DB drop. |
| 5 | Readiness & Verification Depth | 2 | `9/9` verify checks spanning `/health`, `/api/v2/instance` JSON, `streaming-origin-agreement`, Sidekiq ready-file + Redis `SCARD processes` heartbeat, streaming `/metrics`, and Vite client. |
| 6 | Docs & Diagnostic Efficiency | 2 | Only `3` CLI errors across `67` calls, `-14.9%` faster setup and `-21.3%` fewer tokens than Round 2. |

## 5. runtree Product Gaps & Improvement Ideas

- **`[worktree-or-lifecycle]` Recurring fixed `appPort` pattern across asset servers:** Just as in Round 2 (`edbe9182`) and Round 3 `paperless-ngx` (`38478378`), the Setup Agent saw `config/vite.yml` (`port: 3036`) and pinned `route.appPort: 3036` instead of checking `VITE_RUBY_PORT` override support. Pre-`prepare` fail-fast `PORT_IN_USE` (`1.54s`) works great, but `prompt setup` / `docs --section authoring` should explicitly remind agents that any fixed `appPort` breaks concurrent worktrees and to check framework env-var overrides (`VITE_RUBY_PORT`, proxy configs) before ever falling back to `appPort`.
- **`[ecosystem-quirk]` Mastodon dev CSP allows `localhost:3036` while `routing.host` used `127.0.0.1`:** Using `host: localhost` (or setting `VITE_RUBY_HOST`) avoids the Chromium `connect-src` CSP warning on Vite HMR WebSocket.

## 6. Authored `runtree.yaml`

Prerequisites for replay: Ruby `4.0.10`, Bundler, Node `24+`, Yarn `4.19.0`, Docker (`postgres:14-alpine`, `redis:7-alpine`), and native media/XML/PG dev libraries. Note: `vite=local` pins fixed port `3036` and cannot run concurrently in two worktrees (`replayable: false`).

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: mastodon
routing:
  mode: direct
  host: 127.0.0.1

x-db-redis-env: &db-redis-env
  DB_HOST: "{{ services.db.exports.host }}"
  DB_PORT: "{{ services.db.exports.port }}"
  DB_USER: "{{ services.db.exports.user }}"
  DB_PASS: "{{ services.db.exports.password }}"
  DB_NAME: "mastodon_{{ worktree.dbSlug }}"
  REDIS_HOST: "{{ services.redis.exports.host }}"
  REDIS_PORT: "{{ services.redis.exports.port }}"
  REDIS_DB: "{{ worktree.slot % 16 }}"

x-rails-env-files: &rails-env-files
  - path: .env.development
    secret: true

worktree:
  preRemove:
    - |
      name="${COMPOSE_PROJECT_NAME:-{{ project }}}-pg"
      db="mastodon_{{ worktree.dbSlug }}"
      if command -v docker >/dev/null 2>&1 && docker ps --format '{{ "{{" }}.Names{{ "}}" }}' 2>/dev/null | grep -qx "$name"; then
        docker exec "$name" psql -U postgres -v ON_ERROR_STOP=0 -c "DROP DATABASE IF EXISTS \"$db\" WITH (FORCE);" >/dev/null 2>&1 || true
      fi

prerequisites:
  ruby:
    command: command -v ruby
    hint: Install Ruby matching .ruby-version (4.0.10).
  bundle:
    command: command -v bundle
    hint: Install Bundler for Gemfile dependencies.
  node:
    command: command -v node
    hint: Install Node.js >=24 (matching package.json engines).
  yarn:
    command: command -v yarn
    hint: Install Yarn 4 (packageManager yarn@4.19.0).

tasks:
  bundle-install:
    description: Install Ruby gems when bundle check fails (availability/Bundler check).
    scope: worktree
    timeout: 10m
    check: bundle check
    command: bundle install

  yarn-install:
    description: Install Node.js workspace dependencies when node_modules/.yarn-state.yml is missing (availability check).
    scope: worktree
    timeout: 10m
    check: test -f node_modules/.yarn-state.yml
    command: yarn install --immutable

  vite-build-dev:
    description: Build development Vite assets when public/packs-dev/.vite/manifest.json is missing (availability check).
    scope: worktree
    timeout: 10m
    check: test -f public/packs-dev/.vite/manifest.json
    command: yarn build:development

  db-prepare:
    description: Create or migrate the worktree-scoped PostgreSQL database.
    scope: worktree
    timeout: 5m
    envFiles: *rails-env-files
    env:
      <<: *db-redis-env
      RAILS_ENV: development
    command: bin/rails db:prepare

services:
  db:
    environments:
      docker:
        scope: repository
        ports: [pg]
        envPassthrough: [COMPOSE_PROJECT_NAME]
        prerequisites:
          docker:
            command: command -v docker && docker info >/dev/null 2>&1
            hint: Install and start Docker to run postgres:14-alpine.
        command: |
          name="${COMPOSE_PROJECT_NAME:-{{ project }}}-pg"
          vol="${COMPOSE_PROJECT_NAME:-{{ project }}}-pg-data"
          docker rm -f "$name" >/dev/null 2>&1 || true
          cleanup() { docker rm -f "$name" >/dev/null 2>&1 || true; exit 0; }
          trap cleanup INT TERM
          docker run --rm --name "$name" \
            -e POSTGRES_USER=postgres \
            -e POSTGRES_PASSWORD=postgres \
            -e POSTGRES_HOST_AUTH_METHOD=trust \
            -e POSTGRES_DB=postgres \
            -p "127.0.0.1:{{ ports.pg }}:5432" \
            -v "$vol:/var/lib/postgresql/data" \
            postgres:14-alpine &
          child=$!
          wait "$child"
        stopSignal: SIGTERM
        stopTimeout: 15s
        ready:
          command: |
            name="${COMPOSE_PROJECT_NAME:-{{ project }}}-pg"
            docker exec "$name" pg_isready -h 127.0.0.1 -p 5432 -U postgres
          interval: 1s
          timeout: 60s
        exports:
          host: 127.0.0.1
          port: "{{ ports.pg }}"
          user: postgres
          password: ""
      native:
        exports:
          host: 127.0.0.1
          port: "5432"
          user: postgres
          password: ""

  redis:
    environments:
      docker:
        scope: repository
        ports: [redis]
        envPassthrough: [COMPOSE_PROJECT_NAME]
        prerequisites:
          docker:
            command: command -v docker && docker info >/dev/null 2>&1
            hint: Install and start Docker to run redis:7-alpine.
        command: |
          name="${COMPOSE_PROJECT_NAME:-{{ project }}}-redis"
          docker rm -f "$name" >/dev/null 2>&1 || true
          cleanup() { docker rm -f "$name" >/dev/null 2>&1 || true; exit 0; }
          trap cleanup INT TERM
          docker run --rm --name "$name" \
            -p "127.0.0.1:{{ ports.redis }}:6379" \
            redis:7-alpine &
          child=$!
          wait "$child"
        stopSignal: SIGTERM
        stopTimeout: 10s
        ready:
          tcp: "127.0.0.1:{{ ports.redis }}"
          tcpSend: "PING\r\n"
          tcpExpect: "+PONG"
          interval: 500ms
          timeout: 30s
        exports:
          host: 127.0.0.1
          port: "{{ ports.redis }}"
      native:
        exports:
          host: 127.0.0.1
          port: "6379"

  web:
    environments:
      local:
        route:
          mode: direct
          protocol: http
          host: 127.0.0.1
        dependsOn: [db, redis]
        prepare: [bundle-install, yarn-install, vite-build-dev]
        beforeStart: [db-prepare]
        envFiles: *rails-env-files
        env:
          <<: *db-redis-env
          RAILS_ENV: development
          BIND: 127.0.0.1
          LOCAL_DOMAIN: "127.0.0.1:{{ port }}"
          WEB_DOMAIN: "127.0.0.1:{{ port }}"
          LOCAL_HTTPS: "false"
          WEB_CONCURRENCY: "0"
          ES_ENABLED: "false"
          STREAMING_API_BASE_URL: "{{ services.streaming?.wsOrigin ?? null }}"
        command: bundle exec puma -C config/puma.rb
        stopSignal: SIGTERM
        stopTimeout: 15s
        ready:
          http: "{{ origin }}/health"
          status: 200
          bodyContains: "OK"
          interval: 1s
          timeout: 90s
        verify:
          health:
            http: "{{ origin }}/health"
            status: 200
            bodyContains: "OK"
          instance:
            http: "{{ origin }}/api/v2/instance"
            status: 200
            json:
              domain: "127.0.0.1:{{ port }}"
              version:
                $nonEmpty: true
              source_url:
                $contains: "mastodon"
          home:
            http: "{{ origin }}/"
            status: 200
            bodyContains: "Mastodon"

  sidekiq:
    environments:
      local:
        dependsOn: [db, redis]
        prepare: [bundle-install]
        beforeStart: [db-prepare]
        envFiles: *rails-env-files
        env:
          <<: *db-redis-env
          RAILS_ENV: development
          MASTODON_SIDEKIQ_READY_FILENAME: "sidekiq-{{ run.id }}.ready"
        command: bundle exec sidekiq
        stopSignal: SIGTERM
        stopTimeout: 15s
        ready:
          command: "test -f tmp/sidekiq-{{ run.id }}.ready"
          interval: 1s
          timeout: 90s
        verify:
          ready-file:
            command: "test -f tmp/sidekiq-{{ run.id }}.ready"
          redis-heartbeat:
            command: |
              if command -v redis-cli >/dev/null 2>&1; then
                count="$(redis-cli -h "{{ services.redis.exports.host }}" -p "{{ services.redis.exports.port }}" -n "{{ worktree.slot % 16 }}" SCARD processes)"
                test -n "$count" && test "$count" -ge 1
              else
                test -f "tmp/sidekiq-{{ run.id }}.ready"
              fi

  streaming:
    environments:
      local:
        route:
          mode: direct
          protocol: http
          host: 127.0.0.1
        dependsOn: [db, redis]
        prepare: [yarn-install]
        env:
          <<: *db-redis-env
          NODE_ENV: development
          BIND: 127.0.0.1
        command: yarn workspace @mastodon/streaming start
        stopSignal: SIGTERM
        stopTimeout: 10s
        ready:
          http: "{{ origin }}/api/v1/streaming/health"
          status: 200
          bodyContains: "OK"
          interval: 500ms
          timeout: 45s
        verify:
          health:
            http: "{{ origin }}/api/v1/streaming/health"
            status: 200
            bodyContains: "OK"
          metrics:
            http: "{{ origin }}/metrics"
            status: 200
            bodyContains: "process_"

  vite:
    environments:
      local:
        # Fixed port 3036 required to match config/vite.yml (development.port: 3036)
        # and vite.config.mts (server.port / server.ws.clientPort: 3036) for Vite::Proxy.
        route:
          mode: direct
          protocol: http
          host: 127.0.0.1
          appPort: 3036
        prepare: [yarn-install]
        command: yarn dev --host 127.0.0.1 --port {{ port }} --strictPort
        stopSignal: SIGTERM
        stopTimeout: 10s
        ready:
          tcp: "127.0.0.1:{{ port }}"
          interval: 500ms
          timeout: 60s
        verify:
          client:
            http: "{{ origin }}/packs-dev/@vite/client"
            status: 200
            bodyContains: "vite"
            timeout: 45s

  storybook:
    environments:
      local:
        route:
          mode: direct
          protocol: http
          host: 127.0.0.1
        prepare: [yarn-install]
        command: yarn storybook --port {{ port }} --host 127.0.0.1 --no-open
        stopSignal: SIGTERM
        stopTimeout: 10s
        ready:
          tcp: "127.0.0.1:{{ port }}"
          interval: 1s
          timeout: 120s
        verify:
          ui:
            http: "{{ origin }}/"
            status: 200
            bodyContains: "Storybook"
            timeout: 60s

verify:
  streaming-origin-agreement:
    description: Verify web /api/v2/instance advertises the selected streaming service wsOrigin.
    http: "{{ services.web.origin }}/api/v2/instance"
    status: 200
    json:
      configuration.urls.streaming: "{{ services.streaming.wsOrigin }}"

presets:
  full:
    db: docker
    redis: docker
    web: local
    vite: local
    sidekiq: local
    streaming: local
  web-only:
    db: docker
    redis: docker
    web: local
    vite: local

defaultPreset: full
```
