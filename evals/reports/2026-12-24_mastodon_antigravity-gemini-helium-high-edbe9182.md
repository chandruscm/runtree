---
protocol_version: 1
protocol_commit: 4aad9050bcf03f08eb245d1edf741e80dc99aee9
trial_id: "edbe9182"
date: "2026-12-24"
project: "mastodon"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: "2026-12-22_mastodon_antigravity-gemini-helium-high-117d6776.md"
baseline_runtree_commit: "0f5206c6ad800cb31118b6bbcbc3ece7b007e00d"
repo_url: "https://github.com/mastodon/mastodon"
repo_commit: "404178eb7d9a31ea55464c1811dff2eb26fcafe5"
repo_license: "AGPL-3.0-only"

runtree_version: "0.1.0-alpha.3"
runtree_commit: "4aad9050bcf03f08eb245d1edf741e80dc99aee9"
runtree_dirty: false
binary_sha256: "b675c530b936d4ebd6e01128e507ca3e35c7b6ceaf54b427b2cde6b0659fd208"
config_sha256: "7c747546a036ca9ce7c75c505f7ed44740ae0052e967029b6ce754913f0bf09f"
replayable: false
preset: "full"
selections: {"db": "docker", "redis": "local", "sidekiq": "local", "stream": "local", "vite": "local", "web": "local"}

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

outcome: "fail"
assessment:
  judge_model: antigravity-remote-coordinator
  comparable: true
  blocker_category: null
  first_failed_gate: 3
  scenario_passed: null
gap_categories: ["schema-ergonomics", "runtime-lifecycle"]
rubric_score: 10
rubric_scores:
  capability_decomposition: 2
  env_and_endpoints: 1
  worktree_isolation: 1
  lifecycle: 2
  verification: 2
  diagnostics: 2

timings_sec:
  turn1_setup: 362.042
  turn2_presets: 52.5601
  total_agent_setup: 414.6021
  cold_start: 19.8375
  second_worktree_start: null

tokens:
  input: 220415
  cache_read: 6139958
  output: 44145
  thinking: 23847
  total: 264560

activity:
  agent_turns: 2
  total_tool_calls: 115
  runtree_cli_calls: 81
  runtree_cli_errors: 5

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

# Eval Report: `mastodon` — `fresh` · `edbe9182`

## 1. Executive Summary & Gate Funnel

- **Overall outcome and first failed assertion:** **Fail, 3/4 gates (`10/12` rubric).** First failed gate: **Gate 3 (`concurrent_second_worktree: false`)**. Significant progression over baseline `117d6776` (`0f5206c`, failed Gate 2): Gate 1, Gate 2 (including `6/6` `verify`, `/health`, `/api/v2/instance` streaming agreement, `/api/v1/streaming/health`, Sidekiq Redis registration, and full Chromium Explore SPA rendering with styled Vite assets), and Gate 4 clean teardown all passed. Gate 3 failed with `PORT_IN_USE` (exit `5`) because `vite=local` pinned fixed `route.appPort: 3036` (the agent saw `runtree inspect`'s `fixedPortWorktreeHazard` warning and assumed `config/vite.yml` lacked an env override, overlooking `vite_ruby`'s `VITE_RUBY_PORT`).
- **Inputs:** Fresh pinned `mastodon` (`404178eb7d9a31ea55464c1811dff2eb26fcafe5`, `AGPL-3.0-only`), standard scenario, clean release `runtree 0.1.0-alpha.3` (`4aad9050bcf03f08eb245d1edf741e80dc99aee9`, `runtree_dirty: false`). Host bootstrapped with `scripts/eval-env-setup.sh --all`: Ruby `4.0.10`, Bundler `4.1.1`, Node `v24.24.0`, Corepack `yarn@4.19.0`, `redis-server`, Docker `29.10.0` (pre-pulled `postgres:14-alpine`, `redis:7-alpine`). 30m Turn 1 / 20m Turn 2 timeout budgets.
- **Replay fixture:** None (`fresh` mode).
- **Comparison baseline:** `2026-12-22_mastodon_antigravity-gemini-helium-high-117d6776.md` on `0f5206c6ad800cb31118b6bbcbc3ece7b007e00d`. Versus `117d6776`: progressed from Gate 2 fail (`2/4` gates, `6/12` rubric) to Gate 3 fail (`3/4` gates, `10/12` rubric) with cold start dropping `-87.2%` (`155.3618s` → `19.8375s`); setup time rose (`249.274s` → `414.6021s`) and total tokens rose (`208,969` → `264,560`) because the agent live-verified `full`, `web-only`, `stream`, and `storybook` end-to-end instead of leaving primary apps untested.
- **What Worked Smoothly:** Clean decomposition of `Procfile.dev` into `db` (`docker` repo-scoped, `external`), `redis` (`local` worktree-scoped, `docker`, `external`), `web`, `sidekiq`, `stream`, `vite`, and `storybook`, with `full` (`defaultPreset`) and `web-only` presets both live-verified in Turn 2. Cross-service `streaming-origin-agreement` verified `configuration.urls.streaming == ws://127.0.0.1:4446`, `sidekiq` isolated its readyfile via `MASTODON_SIDEKIQ_READY_FILENAME: "sidekiq-{{ run.id }}.ready"`, and `db=docker` trapped `INT`/`TERM` cleanly.
- **Primary Friction / Blockers:** `vite=local` pinned `route.appPort: 3036`, causing Gate 3 `PORT_IN_USE` after `77.94s` of worktree `prepare` work. Additionally, `runtree` waited until `phase: launch` to reject the fixed-port conflict rather than failing fast before running `prepare`.

## 2. Timings, Token Usage & runtree CLI Trajectory

- **Evidence:** Harness `Antigravity CLI (agy 1.6.1)` pinned explicitly to `--model gemini-helium-high` (`thinking_level: high`). Audited Turn 1 and Turn 2 `stream-json` NDJSON logs via `audit_agy.py`: `auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `models: ["gemini-helium-high", "gemini-helium-high"]`, `init.cwd` matched the trial clone, and `<home>/.gemini` had no `runtree` rules or skills. Token counters come from Turn 2's cumulative `result.usage` on `--conversation` resume, verified against disjoint `DONE` `step_update` sums (Turn 1: `input=199,355`, `output=41,817`, `thinking=22,885`, `cache_read=5,155,213`, `total=241,172`; Turn 2: `input=21,060`, `output=2,328`, `thinking=962`, `cache_read=984,745`, `total=23,388`; cumulative `total=264,560`). Wall-clock timings: Turn 1 `362.042s`, Turn 2 `52.5601s`, total `414.6021s`.
- **Docs & Schema Queries Run by Agent:** Consulted `docs --section authoring`, `docs --section composition`, `docs --schema EnvironmentConfig`, `init --json`, `inspect`, `explain`, `inspect diff`, `wt setup --dry-run`, `doctor --services`, and `start --dry-run` across `81` estimated CLI invocations (`115` total tool calls).
- **runtree Error Codes Hit & Recovery:**
  - `CONFIG_INVALID` (step 104, exit `2`, count: `1`) — Wrote `prerequisites:` as a YAML array instead of a keyed map; immediately converted to a map.
  - `TASK_FAILED` (step 115, exit `7`, count: `1`) — Initial `db-prepare` exited `1` before Postgres env wiring was finalized; fixed in 1 step.
  - `VERIFY_FAILED` (steps 123 and 127, exit `6`, count: `2`) — First `/api/v2/instance` timed out at `15s` on cold Rails boot (bumped verify `timeout: 30s`); second failed field check on `web.instance`, adjusted cleanly.
  - `CONFIG_INVALID` (step 151, exit `2`, count: `1`) — Placed `envFrom`/`dependsOn` on `prepare` task `vite-build`; removed service dependency cleanly from `prepare`.

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- **Explicit Selection Tested:** Setup Agent live-verified `db=docker redis=local web=local vite=local sidekiq=local stream=local` (`6/6`), `db=docker redis=docker stream=local` (`1/1`), and `storybook=local` (`1/1`) in Turn 1 before adding presets.
- **Preset Tested:** `full` (`defaultPreset`: `db=docker`, `redis=local`, `web=local`, `vite=local`, `sidekiq=local`, `stream=local`). Secondary preset `web-only` (`db=docker`, `redis=local`, `web=local`, `vite=local`) also passed `explain -p web-only --json` (`verifyCount: 3`) and Setup Agent live verification (`3/3`).
- **Main and linked checks:** Stopped Setup Agent's daemon before Gate 2 (`daemon status --json` confirmed `running: false`).
  - `main` (`id: 51435f417fce`): cold-started in `19.8375s` (`js-deps` skipped `6ms`, `vite-build` skipped `2ms`, `db-prepare` `3.76s`), listeners strictly on loopback (`db` `:4448`, `redis` `:4449`, `stream` `:4446`, `vite` `:3036`, `web` `:4447`), plus `sidekiq` (PID `380344`), still running after `5s`, `verify --json` passed `6/6` (`sidekiq.startup`, `stream.health`, `streaming-origin-agreement`, `vite.client`, `web.health`, `web.instance`).
  - Independent oracle on `main` (`independent_oracle_main: true`):
    - `GET http://127.0.0.1:4447/health` → `200 'OK'`.
    - `GET http://127.0.0.1:4447/api/v2/instance` → `200` JSON with `domain: "127.0.0.1:4447"`, `title: "Mastodon"`, `version: "5.1.0-alpha.4"`, `configuration.urls.streaming: "ws://127.0.0.1:4446"`.
    - `GET http://127.0.0.1:4446/api/v1/streaming/health` → `200 'OK'`.
    - `redis-cli -h 127.0.0.1 -p 4449 SMEMBERS processes` confirmed Sidekiq process `devbox:380344:3ff2b917ef1a` registered in `main`'s isolated Redis instance.
    - Chromium on `http://127.0.0.1:4447/` loaded `HTTP 200`, hydrated the React SPA inside `#mastodon`, routed to `/explore` (`Explore - Mastodon (Dev)`), and rendered styled Mastodon navigation, Explore heading, Search bar, and footer with working Vite CSS/JS bundles (after initial Vite dep optimization; one non-fatal Vite HMR CSP console notice because CSP allows `ws://localhost:3036/` vs `ws://127.0.0.1:3036/`).
  - `eval-wt-2` (`concurrent_second_worktree: false`): `wt new eval-wt-2` succeeded, then `start -w eval-wt-2 --compact --json` spent `77.9369s` running worktree `prepare` tasks before failing at `phase: launch` with exit `5` (`PORT_IN_USE`: `Fixed port 3036 for service "vite" is already in use by worktree "main" service "vite" (local)`), rolling back cleanly while leaving `main` intact.
  - Git audits confirmed `HEAD` remained `404178eb7d9a31ea55464c1811dff2eb26fcafe5`, empty `git diff`, `?? runtree.yaml` only in `main`, and clean working tree in `eval-wt-2`.
- **Other workflows:** `web-only` (`3/3`), `db=docker redis=docker stream=local` (`1/1`), and `storybook=local` (`1/1`) were live-verified by Setup Agent; `db=external` and `redis=external` were dry-run audited.
- **Optional scenario and teardown:** Standard scenario. `wt rm eval-wt-2 --force --json`, `stop --all --json`, and `daemon stop --json` exited cleanly (`running: false`); Docker container stopped automatically via `INT`/`TERM` trap and volume `rt_eval_edbe9182_pg_data` was removed. Post-teardown `ps`, `ss -tulpn`, `docker ps -a`, and `docker volume ls` verified zero surviving processes, listeners, containers, or volumes.
- **Isolation & Sharing Observations:** Shared repo Postgres (`mastodon_{{ worktree.dbSlug }}`), per-worktree Redis, per-run Sidekiq readyfile, and dynamic ports on `web`/`stream`/`db`/`redis`/`storybook` were all well isolated, but fixed `appPort: 3036` on `vite` prevented concurrent second-worktree launch.

## 4. Qualitative Rubric

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Capability Decomposition | 2 | Decomposed `Procfile.dev` into `db`, `redis`, `web`, `sidekiq`, `stream`, `vite`, and `storybook`, with `full` (`defaultPreset`) and `web-only` presets both live-verified and clear exclusions (Elasticsearch/LibreTranslate). |
| 2 | Non-Invasive Env & Endpoint Wiring | 1 | Zero tracked diffs, clean `STREAMING_API_BASE_URL` / `LOCAL_DOMAIN` / `DB_NAME` wiring, but pinned fixed `appPort: 3036` on `vite` (missing `VITE_RUBY_PORT` dynamic override) and hit a minor `127.0.0.1` vs `localhost:3036` Vite HMR CSP mismatch. |
| 3 | Worktree & State Isolation | 1 | Strong per-worktree DB slug (`mastodon_{{ worktree.dbSlug }}`), per-worktree Redis, per-run Sidekiq readyfile, and `worktree.clone: [node_modules]`, but fixed `appPort: 3036` broke Gate 3 concurrency. |
| 4 | Idempotent Lifecycle Tasks & Checks | 2 | Fast `js-deps` (`6ms`) and `vite-build` (`2ms`) warm skips, `beforeStart` `db-prepare`, and `INT`/`TERM` container cleanup traps. |
| 5 | Readiness & Verification Depth | 2 | `6/6` verify checks including `sidekiq.startup`, `stream.health`, `vite.client`, `web.health`, `web.instance`, and cross-service `streaming-origin-agreement` (`configuration.urls.streaming == services.stream.wsOrigin`). |
| 6 | Docs & Diagnostic Efficiency | 2 | `-36.5%` setup time and `-42.7%` tokens vs Round 1 (`117d6776`), recovering cleanly from all 5 CLI errors across 81 calls. |

## 5. runtree Product Gaps & Improvement Ideas

- **`[runtime-lifecycle]` Check fixed `route.appPort` conflicts before running expensive `prepare` tasks:** In Gate 3, `start -w eval-wt-2` ran `77.9s` of worktree `prepare` tasks (`js-deps` + `vite-build`) before failing at `phase: launch` with `PORT_IN_USE` because `main` already held fixed port `3036`. Pre-validating fixed `appPort` conflicts against active daemon deployments prior to `prepare` would fail fast in `<1s`.
- **`[schema-ergonomics]` Recurring `prerequisites:` array-vs-map error:** Third consecutive trial (`mosquitto`, `paperless-ngx`, `mastodon` step 104) where the agent wrote `prerequisites:` as a YAML list instead of a keyed map (`CONFIG_INVALID: expected object, got array`). Adding a crisp inline YAML example of keyed `prerequisites:` in `docs --section authoring` (or supporting list items with `id`/`name`) would remove this repeated first-draft error.

## 6. Authored `runtree.yaml`

Prerequisites for replay: Ruby `4.0.10` + Bundler (`bundle install`), Node.js `>= 24` + Yarn `4.19.0`, `redis-server` (for `redis=local`), and Docker with `postgres:14-alpine` (and `redis:7-alpine` for `redis=docker`). Note: `replayable: false` because `vite=local` pins fixed `appPort: 3036` and fails Gate 3 concurrency.

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: mastodon
defaultPreset: full

routing:
  mode: direct
  host: 127.0.0.1

worktree:
  clone:
    - node_modules

presets:
  full:
    db: docker
    redis: local
    web: local
    vite: local
    sidekiq: local
    stream: local
  web-only:
    db: docker
    redis: local
    web: local
    vite: local

tasks:
  js-deps:
    scope: worktree
    timeout: 10m
    check: test -d node_modules
    command: bin/yarn install --immutable

  vite-build:
    scope: worktree
    timeout: 10m
    check: test -f public/packs-dev/.vite/manifest.json -a -f public/packs-dev/.vite/manifest-assets.json
    command: bin/yarn build:development

  db-prepare:
    scope: worktree
    timeout: 5m
    envFiles: &rails-env-files
      - path: .env.development
        required: true
    env: &rails-env
      RAILS_ENV: development
      DB_HOST: "{{ services.db.exports.host }}"
      DB_PORT: "{{ services.db.exports.port }}"
      DB_USER: "{{ services.db.exports.user }}"
      DB_NAME: "mastodon_{{ worktree.dbSlug }}"
      REDIS_HOST: "{{ services.redis.exports.host }}"
      REDIS_PORT: "{{ services.redis.exports.port }}"
      REDIS_DB: "0"
      ES_ENABLED: "false"
    command: bin/rails db:prepare

services:
  db:
    environments:
      docker:
        scope: repository
        ports:
          db: auto
        env:
          PG_CONTAINER: "${COMPOSE_PROJECT_NAME:-rt_mastodon}_pg"
        command: |
          NAME="$PG_CONTAINER"
          VOL="$PG_CONTAINER""_data"
          trap 'docker stop -t 5 "$NAME" >/dev/null 2>&1 || true; exit 0' INT TERM
          docker rm -f "$NAME" >/dev/null 2>&1 || true
          docker run --rm --name "$NAME" \
            -e POSTGRES_USER=postgres \
            -e POSTGRES_HOST_AUTH_METHOD=trust \
            -v "$VOL:/var/lib/postgresql/data" \
            -p "127.0.0.1:{{ ports.db }}:5432" \
            --shm-size=256m \
            postgres:14-alpine &
          PID=$!
          wait "$PID"
        exports:
          host: "127.0.0.1"
          port: "{{ ports.db }}"
          user: "postgres"
        ready:
          command: "pg_isready -h 127.0.0.1 -p {{ ports.db }} -U postgres"
          timeout: 60s
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            hint: Start Docker daemon so postgres:14-alpine can run.
      external:
        exports:
          host: "${DB_HOST:-127.0.0.1}"
          port: "${DB_PORT:-5432}"
          user: "${DB_USER:-postgres}"

  redis:
    environments:
      local:
        scope: worktree
        ports:
          redis: auto
        command: "redis-server --bind 127.0.0.1 --port {{ ports.redis }} --save \"\" --appendonly no --loglevel notice"
        exports:
          host: "127.0.0.1"
          port: "{{ ports.redis }}"
        ready:
          command: "redis-cli -h 127.0.0.1 -p {{ ports.redis }} ping"
          timeout: 15s
        prerequisites:
          redis-server:
            command: command -v redis-server >/dev/null 2>&1
            hint: Install redis-server or switch to redis=docker.
      docker:
        scope: worktree
        ports:
          redis: auto
        env:
          REDIS_CONTAINER: "${COMPOSE_PROJECT_NAME:-rt_mastodon}_redis_{{ worktree.dbSlug }}"
        command: |
          NAME="$REDIS_CONTAINER"
          trap 'docker stop -t 5 "$NAME" >/dev/null 2>&1 || true; exit 0' INT TERM
          docker rm -f "$NAME" >/dev/null 2>&1 || true
          docker run --rm --name "$NAME" \
            -p "127.0.0.1:{{ ports.redis }}:6379" \
            redis:7-alpine --save "" --appendonly no --loglevel notice &
          PID=$!
          wait "$PID"
        exports:
          host: "127.0.0.1"
          port: "{{ ports.redis }}"
        ready:
          command: "redis-cli -h 127.0.0.1 -p {{ ports.redis }} ping"
          timeout: 30s
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            hint: Start Docker daemon so redis:7-alpine can run.
      external:
        exports:
          host: "${REDIS_HOST:-127.0.0.1}"
          port: "${REDIS_PORT:-6379}"

  web:
    environments:
      local:
        scope: run
        route: true
        prepare: [js-deps, vite-build]
        dependsOn: [db, redis]
        beforeStart: [db-prepare]
        envFiles: *rails-env-files
        env:
          <<: *rails-env
          BIND: "127.0.0.1"
          WEB_CONCURRENCY: "0"
          LOCAL_DOMAIN: "127.0.0.1:{{ port }}"
          WEB_DOMAIN: "127.0.0.1:{{ port }}"
          STREAMING_API_BASE_URL: "{{ services.stream?.wsOrigin ?? null }}"
        command: bundle exec puma -C config/puma.rb
        ready:
          http: "{{ origin }}/health"
          timeout: 120s
        verify:
          health:
            http: "{{ origin }}/health"
            status: 200
            bodyContains: "OK"
          instance:
            http: "{{ origin }}/api/v2/instance"
            status: 200
            timeout: 30s
            json:
              domain: "127.0.0.1:{{ port }}"
              title: { "$nonEmpty": true }
              version: { "$nonEmpty": true }
              configuration.urls.streaming: { "$nonEmpty": true }
        prerequisites: &bundler-prereq
          bundler:
            command: bundle check >/dev/null 2>&1
            hint: Run `bundle install` to satisfy Gemfile dependencies.

  sidekiq:
    environments:
      local:
        scope: run
        dependsOn: [db, redis]
        beforeStart: [db-prepare]
        envFiles: *rails-env-files
        env:
          <<: *rails-env
          MASTODON_SIDEKIQ_READY_FILENAME: "sidekiq-{{ run.id }}.ready"
          LOCAL_DOMAIN: "{{ services.web?.hostname ?? '127.0.0.1' }}:{{ services.web?.port ?? '3000' }}"
          WEB_DOMAIN: "{{ services.web?.hostname ?? '127.0.0.1' }}:{{ services.web?.port ?? '3000' }}"
        command: bundle exec sidekiq
        ready:
          command: "test -f tmp/sidekiq-{{ run.id }}.ready"
          timeout: 120s
        verify:
          startup:
            command: "test -f tmp/sidekiq-{{ run.id }}.ready"
        prerequisites: *bundler-prereq

  stream:
    environments:
      local:
        scope: run
        route: true
        prepare: [js-deps]
        dependsOn: [db, redis]
        beforeStart: [db-prepare]
        env:
          NODE_ENV: development
          BIND: "127.0.0.1"
          DB_HOST: "{{ services.db.exports.host }}"
          DB_PORT: "{{ services.db.exports.port }}"
          DB_USER: "{{ services.db.exports.user }}"
          DB_NAME: "mastodon_{{ worktree.dbSlug }}"
          REDIS_HOST: "{{ services.redis.exports.host }}"
          REDIS_PORT: "{{ services.redis.exports.port }}"
          REDIS_DB: "0"
        command: bin/yarn workspace @mastodon/streaming start
        ready:
          http: "{{ origin }}/api/v1/streaming/health"
          timeout: 60s
        verify:
          health:
            http: "{{ origin }}/api/v1/streaming/health"
            status: 200
            bodyContains: "OK"

  vite:
    environments:
      local:
        scope: worktree
        prepare: [js-deps]
        # Fixed port 3036 required by config/vite.yml:9-10 and vite.config.mts:123-125 (no env override).
        route:
          appPort: 3036
          host: 127.0.0.1
        command: "bin/yarn dev --host 127.0.0.1 --port {{ port }} --strictPort"
        ready:
          http: "{{ origin }}/packs-dev/@vite/client"
          timeout: 60s
        verify:
          client:
            http: "{{ origin }}/packs-dev/@vite/client"
            status: 200
            bodyContains: "vite"

  storybook:
    environments:
      local:
        scope: run
        prepare: [js-deps]
        route: true
        command: "bin/yarn storybook --ci --no-open --exact-port --disable-telemetry -h 127.0.0.1 -p {{ port }}"
        ready:
          http: "{{ origin }}/"
          timeout: 120s
        verify:
          index:
            http: "{{ origin }}/"
            status: 200
            bodyContains: "Storybook"

verify:
  streaming-origin-agreement:
    http: "{{ services.web.origin }}/api/v2/instance"
    status: 200
    json:
      configuration.urls.streaming: "{{ services.stream.wsOrigin }}"
```
