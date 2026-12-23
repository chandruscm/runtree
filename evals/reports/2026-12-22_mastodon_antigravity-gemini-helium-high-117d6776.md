---
protocol_version: 1
protocol_commit: 0f5206c6ad800cb31118b6bbcbc3ece7b007e00d
trial_id: "117d6776"
date: "2026-12-22"
project: "mastodon"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: null
baseline_runtree_commit: null
repo_url: "https://github.com/mastodon/mastodon"
repo_commit: "404178eb7d9a31ea55464c1811dff2eb26fcafe5"
repo_license: "AGPL-3.0-only"

runtree_version: "0.1.0-alpha.3"
runtree_commit: "0f5206c6ad800cb31118b6bbcbc3ece7b007e00d"
runtree_dirty: false
binary_sha256: "a48962bfded870078869da78ec4081f097e5cc01ae0bd73e54876fede0d46143"
config_sha256: "d23fc051a393a20d2d08360e2fc37c81ac60798dccd22547507ce180f9085cf0"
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
  disk_free_gb: 79.0
  docker_available: true
  cache_state: mixed
  sandbox: antigravity-remote-turbo-agy-dangerously-skip-permissions

outcome: "fail"
assessment:
  judge_model: antigravity-remote-coordinator
  comparable: true
  blocker_category: null
  first_failed_gate: 2
  scenario_passed: null
gap_categories: ["routing-or-proxy", "diagnostic-hint", "docs-or-prompt", "ecosystem-quirk"]
rubric_score: 6
rubric_scores:
  capability_decomposition: 2
  env_and_endpoints: 1
  worktree_isolation: 0
  lifecycle: 1
  verification: 1
  diagnostics: 1

timings_sec:
  turn1_setup: 232.4063
  turn2_presets: 16.8677
  total_agent_setup: 249.274
  cold_start: 155.3618
  second_worktree_start: null

tokens:
  input: 168803
  cache_read: 3501438
  output: 40166
  thinking: 24352
  total: 208969

activity:
  agent_turns: 2
  total_tool_calls: 94
  runtree_cli_calls: 35
  runtree_cli_errors: 2

verification:
  main_configured: 8
  main_passed: 0
  linked_configured: null
  linked_passed: null
gates:
  context_uncontaminated: true
  zero_app_source_diff: true
  schema_valid: true
  configuration_safe: true
  main_cold_start_and_verify: false
  independent_oracle_main: false
  concurrent_second_worktree: null
  clean_teardown: true
---

# Eval Report: `mastodon` — `fresh` · `117d6776`

## 1. Executive Summary & Gate Funnel

- **Overall outcome and first failed assertion:** **Fail, 2/4 gates (`6/12` rubric), first failed gate: Gate 2 (`main_cold_start_and_verify: false`).** Gate 1 passed (`zero_app_source_diff: true`, `schema_valid: true`, `configuration_safe: true`). Gate 2 cold start (`runtree start` for `defaultPreset: full`) succeeded on both `prepare` tasks (`bundle install` and `yarn install --immutable`), then failed with `SERVICE_READY_TIMEOUT` (`exitCode: 6`) on `vite=local` because `ready.tcp: "localhost:3036"` only probed IPv4 `127.0.0.1:3036` (`Connection refused`) while Vite v8.4.1 bound port `3036` on IPv6 (`localhost` / `[::1]`). Diagnostic launch of `web-only` hit the identical `vite` failure, and a separate diagnostic launch of `db=docker redis=docker web=local` timed out with HTTP `500` on `/health` (`ActiveRecord::PendingMigrationError`) because the Setup Agent omitted a `beforeStart` `bin/rails db:prepare` task. Gate 3 was skipped (`null`) because `main` never started; Gate 4 passed cleanly.
- **Inputs:** Fresh pinned `mastodon` (`404178eb7d9a31ea55464c1811dff2eb26fcafe5`, AGPL-3.0-only), standard scenario, clean release `runtree 0.1.0-alpha.3` (`0f5206c6ad800cb31118b6bbcbc3ece7b007e00d`, `runtree_dirty: false`). Phase 0 installed native packages (`libpq-dev`, `libxml2-dev`, `libxslt1-dev`, `libicu-dev`, `libidn-dev`, `libyaml-dev`, `libffi-dev`, `libssl-dev`, `libvips`, `ffmpeg`, `imagemagick`), `ruby@4.0.10` (`bundle 4.0.20`), `node@24.24.0`, `yarn@4.19.0`, and pre-pulled `postgres:14-alpine` (`e7d9e6aac7fe`) and `redis:7-alpine` (`7f7d30b7fdd0`). Public registries; 30m Turn 1 / 20m Turn 2 budgets.
- **Replay fixture:** None (`fresh` mode).
- **Comparison baseline:** None (`baseline_report: null`; first Mastodon evaluation in the archive).
- **What Worked Smoothly:** The Setup Agent cleanly decomposed all 10 services (`db`, `redis`, `search`, `translate`, `metrics`, `web`, `sidekiq`, `stream`, `vite`, `storybook`) with YAML anchors (`&rails_env`), optional `?? null` templates, dynamic loopback ports for Docker containers with trap cleanup, and working `ruby-deps` (`bundle install`) / `js-deps` (`yarn install --immutable`) `prepare` tasks. Rollback on Gate 2 failure left zero orphan containers or processes.
- **Primary Friction / Blockers:** The Setup Agent only verified `db=docker redis=docker` live in Turn 1 and left `full` / `web-only` preview-only in Turn 2, assuming missing gems/node_modules blocked live start even though its own `prepare` tasks could install them. That skipped live feedback hid two fatal bugs: (1) `vite=local` `ready.tcp: "localhost:3036"` failing IPv4-only TCP probes when Vite listens on IPv6 `::1:3036`, and (2) missing `beforeStart` database schema setup (`bin/rails db:prepare`) causing `web=local` `/health` to return HTTP `500`.

## 2. Timings, Token Usage & runtree CLI Trajectory

- **Evidence:** Harness `Antigravity CLI (agy 1.6.1)` pinned explicitly to `--model gemini-helium-high` (`thinking_level: high`). Audited Turn 1 and Turn 2 `stream-json` NDJSON logs via `/tmp/audit_agy.py`: `auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `models: ["gemini-helium-high", "gemini-helium-high"]`, `init.cwd` matched the trial clone, and `<home>/.gemini` had no `runtree` rules or skills. Token counters come from Turn 2 cumulative `result.usage` on `--conversation` resume, verified against disjoint `DONE` `step_update` sums (Turn 1: `input=157,698`, `output=37,657`, `thinking=22,950`, `cache_read=3,098,190`, `total=195,355`; Turn 2: `input=11,105`, `output=2,509`, `thinking=1,402`, `cache_read=403,248`, `total=13,614`; cumulative `total=208,969` where `agy` defines `total_tokens = input_tokens + output_tokens` with `cache_read_tokens` reported separately). Wall-clock timings: Turn 1 `232.4063s`, Turn 2 `16.8677s`, total `249.274s`.
- **Docs & Schema Queries Run by Agent:** Proactively read `docs --section list`, `authoring`, `model`, `composition`, `env`, `ready`, `verify`, `worktrees`, `routing`, `tasks`, `concepts`, `patterns`, `templates`, plus `docs --schema` (`PrerequisiteConfig`, `ReadyConfig`, `PrerequisiteCheckConfig`, `ServiceRouteObject`), `inspect config --paths`, `init --json`, `inspect`, `explain`, `inspect diff`, `doctor --services`, `wt setup --dry-run`, and `start --dry-run` across `35` estimated CLI invocations (`94` total tool calls).
- **runtree Error Codes Hit & Recovery:**
  - `CONFIG_INVALID` / draft schema error (`inspect --text`, step 104, exit `2`, count: `1`) — Hit on initial `runtree.yaml` draft; consulted `ReadyConfig` / `PrerequisiteCheckConfig` / `ServiceRouteObject` schemas and resolved in 1 edit cycle.
  - `inspect diff` CLI syntax error (step 118, exit `2`, count: `1`) — Passed comma-separated selection pairs instead of whitespace-separated tokens (recurring Review 003 friction); checked `inspect diff --help` and recovered on the next call.
  - Expected negative probes (exit `0` via `|| true`): verified `INCOMPLETE_SELECTION` on `explain web=local` and `explain sidekiq=local`.

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- **Explicit Selection Tested:** Setup Agent tested `db=docker redis=docker` live in Turn 1 (`3/3` verify passed); `web=local`, `sidekiq=local`, `stream=local`, and `vite=local` were never tested live before presets. Coordinator ran a diagnostic `db=docker redis=docker web=local` after Gate 2 failed.
- **Preset Tested:** `full` (`defaultPreset`: `db=docker`, `redis=docker`, `sidekiq=local`, `stream=local`, `vite=local`, `web=local`) in Gate 2; `web-only` (`db=docker`, `redis=docker`, `vite=local`, `web=local`) as a diagnostic.
- **Main and linked checks:** Stopped Setup Agent daemon before Gate 2 (`running: false`).
  - `main` (`id: 76e4e3f02c04`, `full`): cold start ran for `155.3618s` (executing `ruby-deps` and `js-deps` `prepare` tasks cleanly), then failed with `SERVICE_READY_TIMEOUT` (`exitCode: 6`) on `vite=local` (`ready.tcp: "localhost:3036"` failed `TCP connect 127.0.0.1:3036: Connection refused`, even though `details.listeningPorts` showed `[3036]` and Vite logs printed `VITE v8.4.1 ready in 1394 ms -> http://localhost:3036/packs-dev/`). Rollback stopped all started services (`activeDeploymentCount: 0`). Post-rollback `verify --json` failed `8/8` (`VERIFY_FAILED`), attempting unresolved placeholder URLs (`http://127.0.0.1:<web-port>/health`, container `rt_eval_117d6776-db-<db-postgres-port>`) and mis-redacting `http://localhost:3036/packs-dev/@vite/client` as `http://localhost:***REDACTED***@vite/client`.
  - Independent oracle on `main` (`independent_oracle_main: false`): none of `/health`, `/api/v2/instance`, `/api/v1/streaming/health`, rendered page, or Sidekiq Redis registration could be reached because `full` rolled back during readiness.
  - Gate 3 (`eval-wt-2`): skipped (`concurrent_second_worktree: null`, `second_worktree_start: null`) because `main` failed to start. Note from static YAML review that `vite=local` hardcodes `appPort: 3036`, which would also collide in a second worktree.
- **Other workflows:**
  - `web-only` preset (diagnostic): failed identically (`exitCode: 6`, `SERVICE_READY_TIMEOUT` on `vite=local` `127.0.0.1:3036`, `listeningPorts: [3036]`).
  - `db=docker redis=docker web=local` (diagnostic without `vite`): `db` and `redis` became ready and Puma bound `127.0.0.1:5555`, then `web` timed out after `60s` (`exitCode: 6`, `HTTP 500` on `/health`) with Rails logs listing unapplied migrations (`db/migrate/...`, `ActiveRecord::PendingMigrationError`), proving a missing `beforeStart` `bin/rails db:prepare` task.
- **Optional scenario and teardown:** Standard scenario. `stop --all --json` and `daemon stop` exited cleanly (`running: false`). Checked `docker ps -a`, `docker volume ls`, `docker network ls` (both name filter `rt_eval_117d6776` and Compose label filter), `ps`, and `ss -tulpn`: zero surviving containers, volumes, networks, PIDs, or listeners. Post-stop Git audit confirmed `HEAD` remained `404178eb7d9a31ea55464c1811dff2eb26fcafe5`, zero tracked diff, and only `?? runtree.yaml`. Removed clone and `RUNTREE_HOME` cleanly.
- **Isolation & Sharing Observations:** `db=docker` and `redis=docker` used `scope: worktree` containers named `${COMPOSE_PROJECT_NAME:-mastodon}-<svc>-{{ ports.* }}` on dynamic loopback ports with clean `EXIT`/`TERM` trap teardown, avoiding fixed container names or ports; however, `web`/`sidekiq`/`stream` hardcoded `DB_NAME: mastodon_development` with no `REDIS_NAMESPACE`, and `vite=local` fixed `appPort: 3036`.

## 4. Qualitative Rubric

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Capability Decomposition | 2 | Cleanly split `Procfile.dev` and optional services (`db`, `redis`, `web`, `sidekiq`, `stream`, `vite`, `metrics`, `search`, `translate`, `storybook`) with `&rails_env` anchor, optional `?? null` peer templates, and `docker`/`external` environments. |
| 2 | Non-Invasive Env & Endpoint Wiring | 1 | Zero tracked file edits and clean dynamic loopback ports for `web`, `stream`, `db`, `redis`, and `metrics`, but hardcoded `vite` to `localhost:3036` (exposing IPv4/IPv6 mismatch) and fixed `DB_NAME: mastodon_development` without Redis namespace separation. |
| 3 | Worktree & State Isolation | 0 | `vite=local` hardcodes fixed `appPort: 3036` (guaranteed collision across concurrent worktrees) and no per-worktree DB slug or Sidekiq Redis namespace isolation was configured. |
| 4 | Idempotent Lifecycle Tasks & Checks | 1 | Defined working `ruby-deps` (`bundle check` / `bundle install`) and `js-deps` (`test -d node_modules` / `yarn install --immutable`) `prepare` tasks, but omitted a `beforeStart` `bin/rails db:prepare` task against fresh Docker Postgres, causing HTTP `500` on `/health`. |
| 5 | Readiness & Verification Depth | 1 | Configured concrete readiness and verify checks (`pg_isready`, `SELECT 1`, `redis-cli ping`, Sidekiq ready file, streaming `/health` + `/metrics`, Vite client), but never verified app services live (`vite` readiness failed immediately; `web` omitted `/api/v2/instance` or DB check). |
| 6 | Docs & Diagnostic Efficiency | 1 | Proactively queried docs and schemas with only `2` CLI errors across `35` calls, but stopped at dry-run previews for the entire application stack instead of running live `runtree start` when `prepare` tasks and Docker images were available. |

## 5. runtree Product Gaps & Improvement Ideas

- **`[routing-or-proxy]` IPv4-only TCP readiness probe for `localhost`:** `ready.tcp: "localhost:3036"` only attempted `127.0.0.1:3036` (`Connection refused`) even while Vite bound IPv6 `[::1]:3036` and `runtree`'s own `details.listeningPorts` detected `[3036]`. TCP (and HTTP) probes targeting `localhost` should iterate all resolved loopback addresses (`127.0.0.1` and `[::1]`) or hint explicitly when `listeningPorts` contains the target port on another loopback family.
- **`[diagnostic-hint]` False-positive URL credential redaction on paths containing `@`:** In `verify --json`, `http://localhost:3036/packs-dev/@vite/client` was rendered as `http://localhost:***REDACTED***@vite/client`. The URL redactor appears to scan for `:...@` across the entire URL rather than restricting credential redaction to the authority component (before the first `/`).
- **`[diagnostic-hint]` Post-rollback `verify` dispatches unresolved placeholders (recurring Review 002/003):** After `start` rolled back, `verify --json` ran all 8 checks against unresolved placeholders (`<web-port>`, `<db-postgres-port>`) and reported `failed during dns: invalid URL: invalid port number`, recommending retry by the rolled-back run ID `76e4e3f02c04`.
- **`[docs-or-prompt]` `inspect diff` syntax and premature dry-run stop:** The agent initially passed comma-separated pairs to `inspect diff` (recurring Review 003) and treated absent `node_modules`/gems as a live-verification blocker rather than executing its own `prepare` tasks via `runtree start`. Clarifying in `prompt setup` that `prepare` tasks should be exercised live during Turn 1 verification would prevent preview-only handoffs.
- **`[ecosystem-quirk]` Vite 8 default `localhost` IPv6 bind on Ubuntu:** `yarn dev` (Vite v8.4.1) bound `localhost` to `[::1]:3036` on Linux, diverging from IPv4 `127.0.0.1` readiness checks when `--host 127.0.0.1` is not passed.

## 6. Authored `runtree.yaml`

Prerequisites for replay: Ruby `4.0.10` / Bundler, Node `>= 24` / Yarn `4.19.0`, native build/media libraries (`libpq-dev`, `libxml2-dev`, `libxslt1-dev`, `libicu-dev`, `libidn-dev`, `libyaml-dev`, `libffi-dev`, `libssl-dev`, `libvips`, `ffmpeg`, `imagemagick`), and Docker with `postgres:14-alpine` and `redis:7-alpine`. Note this configuration fails Gate 2 as-authored (IPv4/IPv6 `vite` readiness mismatch and missing `bin/rails db:prepare` task) and is marked `replayable: false`.

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: mastodon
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
routing:
  mode: direct
  host: 127.0.0.1

tasks:
  ruby-deps:
    scope: worktree
    check: bundle check
    command: bundle install
  js-deps:
    scope: worktree
    check: test -d node_modules
    command: yarn install --immutable

services:
  db:
    environments:
      docker:
        scope: worktree
        envPassthrough: [COMPOSE_PROJECT_NAME]
        ports: [postgres]
        command: |
          name="${COMPOSE_PROJECT_NAME:-mastodon}-db-{{ ports.postgres }}"
          cleanup() { docker stop -t 5 "$name" >/dev/null 2>&1 || true; }
          trap cleanup INT TERM EXIT
          docker rm -f "$name" >/dev/null 2>&1 || true
          docker run --rm --name "$name" \
            -e POSTGRES_USER=postgres \
            -e POSTGRES_DB=mastodon_development \
            -e POSTGRES_HOST_AUTH_METHOD=trust \
            -p 127.0.0.1:{{ ports.postgres }}:5432 \
            postgres:14-alpine &
          pid=$!
          wait "$pid"
        exports:
          host: 127.0.0.1
          port: "{{ ports.postgres }}"
          user: postgres
          name: mastodon_development
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            hint: Start Docker so the postgres:14-alpine container can launch, or select db=external.
        ready:
          tcp: "127.0.0.1:{{ ports.postgres }}"
          command: docker exec "${COMPOSE_PROJECT_NAME:-mastodon}-db-{{ ports.postgres }}" pg_isready -U postgres -d mastodon_development
          envFrom: db
          interval: 1s
          timeout: 30s
        verify:
          pg-ready:
            command: docker exec "${COMPOSE_PROJECT_NAME:-mastodon}-db-{{ ports.postgres }}" pg_isready -U postgres -d mastodon_development
          select-1:
            command: docker exec "${COMPOSE_PROJECT_NAME:-mastodon}-db-{{ ports.postgres }}" psql -U postgres -d mastodon_development -tAc "SELECT 1" | grep -qx 1
      external:
        exports:
          host: 127.0.0.1
          port: 5432
          user: postgres
          name: mastodon_development

  redis:
    environments:
      docker:
        scope: worktree
        envPassthrough: [COMPOSE_PROJECT_NAME]
        ports: [redis]
        command: |
          name="${COMPOSE_PROJECT_NAME:-mastodon}-redis-{{ ports.redis }}"
          cleanup() { docker stop -t 5 "$name" >/dev/null 2>&1 || true; }
          trap cleanup INT TERM EXIT
          docker rm -f "$name" >/dev/null 2>&1 || true
          docker run --rm --name "$name" \
            -p 127.0.0.1:{{ ports.redis }}:6379 \
            redis:7-alpine &
          pid=$!
          wait "$pid"
        exports:
          host: 127.0.0.1
          port: "{{ ports.redis }}"
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            hint: Start Docker so the redis:7-alpine container can launch, or select redis=external.
        ready:
          tcp: "127.0.0.1:{{ ports.redis }}"
          tcpSend: "PING\r\n"
          tcpExpect: "+PONG"
          interval: 1s
          timeout: 20s
        verify:
          ping:
            command: docker exec "${COMPOSE_PROJECT_NAME:-mastodon}-redis-{{ ports.redis }}" redis-cli ping | grep -qx PONG
      external:
        exports:
          host: 127.0.0.1
          port: 6379

  search:
    environments:
      docker:
        scope: worktree
        envPassthrough: [COMPOSE_PROJECT_NAME]
        ports: [es]
        command: |
          name="${COMPOSE_PROJECT_NAME:-mastodon}-es-{{ ports.es }}"
          cleanup() { docker stop -t 10 "$name" >/dev/null 2>&1 || true; }
          trap cleanup INT TERM EXIT
          docker rm -f "$name" >/dev/null 2>&1 || true
          docker run --rm --name "$name" \
            -e discovery.type=single-node \
            -e xpack.security.enabled=false \
            -e "ES_JAVA_OPTS=-Xms512m -Xmx512m" \
            -p 127.0.0.1:{{ ports.es }}:9200 \
            docker.elastic.co/elasticsearch/elasticsearch:8.19.26 &
          pid=$!
          wait "$pid"
        exports:
          enabled: "true"
          host: 127.0.0.1
          port: "{{ ports.es }}"
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            hint: Start Docker to run Elasticsearch 8.19.26, or select search=external (or omit search).
        ready:
          http: "http://127.0.0.1:{{ ports.es }}/_cluster/health"
          status: 200
          interval: 2s
          timeout: 60s
        verify:
          cluster-health:
            http: "http://127.0.0.1:{{ ports.es }}/_cluster/health"
            status: 200
            json:
              cluster_name: { $nonEmpty: true }
              status: { $ne: null }
      external:
        exports:
          enabled: "true"
          host: 127.0.0.1
          port: 9200

  translate:
    environments:
      docker:
        scope: worktree
        envPassthrough: [COMPOSE_PROJECT_NAME]
        ports: [http]
        command: |
          name="${COMPOSE_PROJECT_NAME:-mastodon}-translate-{{ ports.http }}"
          cleanup() { docker stop -t 10 "$name" >/dev/null 2>&1 || true; }
          trap cleanup INT TERM EXIT
          docker rm -f "$name" >/dev/null 2>&1 || true
          docker run --rm --name "$name" \
            -p 127.0.0.1:{{ ports.http }}:5000 \
            libretranslate/libretranslate:v1.9.6 &
          pid=$!
          wait "$pid"
        exports:
          endpoint: "http://127.0.0.1:{{ ports.http }}"
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            hint: Start Docker to run LibreTranslate v1.9.6, or select translate=external (or omit translate).
        ready:
          http: "http://127.0.0.1:{{ ports.http }}/languages"
          status: 200
          interval: 2s
          timeout: 90s
        verify:
          languages:
            http: "http://127.0.0.1:{{ ports.http }}/languages"
            status: 200
      external:
        url: http://127.0.0.1:5000
        exports:
          endpoint: http://127.0.0.1:5000

  metrics:
    environments:
      local:
        scope: worktree
        command: bundle exec bin/prometheus_exporter -p {{ port }} -b 127.0.0.1 --prefix mastodon_
        route:
          host: 127.0.0.1
        prepare: [ruby-deps]
        prerequisites:
          bundle:
            command: command -v bundle >/dev/null 2>&1
            hint: Install Ruby 4.0 and Bundler matching .ruby-version.
        exports:
          enabled: "true"
          host: 127.0.0.1
          port: "{{ port }}"
        ready:
          http: "{{ origin }}/metrics"
          status: 200
          interval: 1s
          timeout: 20s
        verify:
          metrics:
            http: "{{ origin }}/metrics"
            status: 200
            bodyContains: prometheus_exporter

  web:
    environments:
      local:
        command: bundle exec puma -C config/puma.rb
        route:
          host: 127.0.0.1
          hostVar: BIND
        dependsOn: [db, redis]
        prepare: [ruby-deps]
        prerequisites:
          bundle:
            command: command -v bundle >/dev/null 2>&1
            hint: Install Ruby 4.0 and Bundler matching .ruby-version.
        envFiles:
          - .env
          - { path: .env.development, required: true }
          - .env.local
          - .env.development.local
        env: &rails_env
          RAILS_ENV: development
          DB_HOST: "{{ services.db.exports.host }}"
          DB_PORT: "{{ services.db.exports.port }}"
          DB_USER: "{{ services.db.exports.user }}"
          DB_NAME: "{{ services.db.exports.name }}"
          REDIS_HOST: "{{ services.redis.exports.host }}"
          REDIS_PORT: "{{ services.redis.exports.port }}"
          ES_ENABLED: "{{ services.search?.exports.enabled ?? null }}"
          ES_HOST: "{{ services.search?.exports.host ?? null }}"
          ES_PORT: "{{ services.search?.exports.port ?? null }}"
          LIBRE_TRANSLATE_ENDPOINT: "{{ services.translate?.exports.endpoint ?? null }}"
          MASTODON_PROMETHEUS_EXPORTER_ENABLED: "{{ services.metrics?.exports.enabled ?? null }}"
          MASTODON_PROMETHEUS_EXPORTER_HOST: "{{ services.metrics?.exports.host ?? null }}"
          MASTODON_PROMETHEUS_EXPORTER_PORT: "{{ services.metrics?.exports.port ?? null }}"
          LOCAL_DOMAIN: "127.0.0.1:{{ port }}"
          STREAMING_API_BASE_URL: "{{ services.stream?.exports.wsUrl ?? null }}"
        exports:
          localDomain: "127.0.0.1:{{ port }}"
        ready:
          http: "{{ origin }}/health"
          status: 200
          bodyContains: "OK"
          interval: 1s
          timeout: 60s
        verify:
          health:
            http: "{{ origin }}/health"
            status: 200
            bodyContains: "OK"
        links:
          letter-opener: "{{ origin }}/letter_opener"

  sidekiq:
    environments:
      local:
        command: bundle exec sidekiq
        dependsOn: [db, redis]
        prepare: [ruby-deps]
        prerequisites:
          bundle:
            command: command -v bundle >/dev/null 2>&1
            hint: Install Ruby 4.0 and Bundler matching .ruby-version.
        envFiles:
          - .env
          - { path: .env.development, required: true }
          - .env.local
          - .env.development.local
        env:
          <<: *rails_env
          LOCAL_DOMAIN: "{{ services.web?.exports.localDomain ?? null }}"
          STREAMING_API_BASE_URL: "{{ services.stream?.exports.wsUrl ?? null }}"
          MASTODON_SIDEKIQ_READY_FILENAME: "sidekiq-{{ run.id }}.ready"
        ready:
          command: "test -f tmp/sidekiq-{{ run.id }}.ready"
          interval: 1s
          timeout: 60s
        verify:
          ready-file:
            command: "test -f tmp/sidekiq-{{ run.id }}.ready"

  stream:
    environments:
      local:
        command: yarn workspace @mastodon/streaming start
        route:
          host: 127.0.0.1
          hostVar: BIND
        dependsOn: [db, redis]
        prepare: [js-deps]
        prerequisites:
          node:
            command: command -v node >/dev/null 2>&1 && command -v yarn >/dev/null 2>&1
            hint: Install Node.js >=24 (.nvmrc) and Yarn 4 matching packageManager.
        envFiles:
          - .env
        env:
          NODE_ENV: development
          DB_HOST: "{{ services.db.exports.host }}"
          DB_PORT: "{{ services.db.exports.port }}"
          DB_USER: "{{ services.db.exports.user }}"
          DB_NAME: "{{ services.db.exports.name }}"
          REDIS_HOST: "{{ services.redis.exports.host }}"
          REDIS_PORT: "{{ services.redis.exports.port }}"
        exports:
          wsUrl: "ws://127.0.0.1:{{ port }}"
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
          metrics:
            http: "{{ origin }}/metrics"
            status: 200

  vite:
    environments:
      local:
        scope: worktree
        command: yarn dev
        route:
          host: localhost
          appPort: 3036
        prepare: [js-deps]
        prerequisites:
          node:
            command: command -v node >/dev/null 2>&1 && command -v yarn >/dev/null 2>&1
            hint: Install Node.js >=24 (.nvmrc) and Yarn 4 matching packageManager.
        ready:
          tcp: "localhost:3036"
          interval: 1s
          timeout: 30s
        verify:
          vite-client:
            http: "{{ origin }}/packs-dev/@vite/client"
            status: 200

  storybook:
    environments:
      local:
        command: yarn exec storybook dev -p {{ port }} --no-open --host 127.0.0.1
        route:
          host: 127.0.0.1
        prepare: [js-deps]
        prerequisites:
          node:
            command: command -v node >/dev/null 2>&1 && command -v yarn >/dev/null 2>&1
            hint: Install Node.js >=24 (.nvmrc) and Yarn 4 matching packageManager.
        ready:
          http: "{{ origin }}/"
          status: 200
          interval: 1s
          timeout: 60s
        verify:
          index:
            http: "{{ origin }}/"
            status: 200
            bodyContains: storybook
```
