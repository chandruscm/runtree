---
protocol_version: 1
protocol_commit: 8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913
trial_id: "5a9e7e32"
date: "2026-12-25"
project: "memos"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: "2026-12-23_memos_antigravity-gemini-helium-high-07aa115a.md"
baseline_runtree_commit: "4aad9050bcf03f08eb245d1edf741e80dc99aee9"
repo_url: "https://github.com/usememos/memos"
repo_commit: "3f0390d2f876fa0fb08e70809b42e5151d422dfd"
repo_license: "MIT"

runtree_version: "0.1.0-alpha.3"
runtree_commit: "8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913"
runtree_dirty: false
binary_sha256: "23bd84262b3a534d96774a1ea82989e5a274e77b3879dfbd585e1263cd89291e"
config_sha256: "bf632f93272a279461ecd8e75a59efc0e20a850465eaac71a47e49c717ba870c"
replayable: false
preset: "lite"
selections: {"db": "sqlite", "server": "local", "web": "local"}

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
  turn1_setup: 290.8704
  turn2_presets: 32.5385
  total_agent_setup: 323.4089
  cold_start: 4.664
  second_worktree_start: 32.235

tokens:
  input: 162392
  cache_read: 3316209
  output: 31858
  thinking: 19158
  total: 194250

activity:
  agent_turns: 2
  total_tool_calls: 61
  runtree_cli_calls: 74
  runtree_cli_errors: 2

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

# Eval Report: `memos` — `fresh` · `5a9e7e32`

## 1. Executive Summary & Gate Funnel

- **Overall outcome and first failed assertion:** **Pass, 4/4 gates (`12/12` rubric).** Zero failed assertions. Both `main` (`server=127.0.0.1:4637`, `web=127.0.0.1:4638`, run `575334dae6a4`) and `eval-wt-2` (`server=127.0.0.1:4639`, `web=127.0.0.1:4640`, run `a32ccc156094`) ran concurrently with isolated SQLite database files (distinct paths and inodes `2661701` vs. `2755085`), matching `/api/instance/profile` responses directly and through each Vite dev proxy, and verified live Memos React UI rendering in Chromium.
- **Inputs:** Fresh pinned `memos` (`3f0390d2f876fa0fb08e70809b42e5151d422dfd`, MIT), standard scenario, clean release `runtree 0.1.0-alpha.3` (`8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913`, `runtree_dirty: false`). Host environment: Go `1.27.5`, Node `v24.24.0`, Corepack `pnpm@11.0.1`, Docker `29.10.0`.
- **Replay fixture:** None (`fresh` mode).
- **Comparison baseline:** Matched against `2026-12-23_memos_antigravity-gemini-helium-high-07aa115a.md` (`4aad9050bcf03f08eb245d1edf741e80dc99aee9`, same pinned SHA, host class, harness, model, thinking level, `lite` preset). Sustained `4/4` gates and `12/12` rubric while improving setup speed (`348.44s` -> `323.41s`), token consumption (`201,919` -> `194,250`), and secret hygiene (explicit `secrets:` on `MEMOS_DSN`, `MEMOS_DB_PASSWORD`, and `MEMOS_DB_ROOT_PASSWORD`, passing Docker env vars via `-e VAR` rather than inline argv values).
- **What Worked Smoothly:** Modeled `db` (`sqlite`, `postgres`, `mysql`, `mariadb`), `server` (`local`, `demo` with `compatibleWith: {db: [sqlite]}`), and `web` (`local`) cleanly, verified both `lite` (`defaultPreset`) and `pg` (`PostgreSQL 18.7`) live in Turn 2, and passed `5/5` verify checks including CORS `Access-Control-Allow-Origin` and `instanceUrl` agreement through the Vite proxy.
- **Primary Friction / Blockers:** None. Only `2` minor CLI errors occurred during Turn 1 (an invalid `stopSignal` option and passing positional selection args to `runtree doctor`).

## 2. Timings, Token Usage & runtree CLI Trajectory

- **Evidence:** Harness `Antigravity CLI (agy 1.6.1)` pinned explicitly to `--model gemini-helium-high` (`thinking_level: high`). Audited Turn 1 and Turn 2 `stream-json` NDJSON logs via `audit_agy.py`: `auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `models: ["gemini-helium-high", "gemini-helium-high"]`, `init.cwd` matched the trial clone, and `<home>/.gemini` contained zero `runtree` rules or skills. Token counters come from Turn 2's cumulative `result.usage` on `--conversation` resume, verified against disjoint `DONE` `step_update` sums (Turn 1: `input=147,232`, `output=30,026`, `thinking=18,685`, `cache_read=2,660,789`, `total=177,258`; Turn 2: `input=15,160`, `output=1,832`, `thinking=473`, `cache_read=655,420`, `total=16,992`; cumulative `total=194,250`). Wall-clock timings: Turn 1 `290.8704s`, Turn 2 `32.5385s`, total `323.4089s`.
- **Docs & Schema Queries Run by Agent:** `docs --section authoring`, `list`, `routing`, `docs --schema ServiceConfig --field prerequisites`, `docs --schema RuntreeConfig --field defaultPreset`, `init --json`, `inspect`, `explain`, and `start --dry-run` across `74` estimated CLI calls (`61` total tool calls).
- **runtree Error Codes Hit & Recovery:**
  - `CONFIG_INVALID` (count: `1`) — Invalid `stopSignal` value on anchored `*db_docker_base`; fixed immediately to `SIGTERM`.
  - CLI usage error (count: `1`) — Passed `server=local` positionally to `runtree doctor`; recovered in 1 step using `--services`.

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- **Explicit Selection Tested:** `db=sqlite server=local web=local` (Turn 1)
- **Preset Tested:** `lite` (`defaultPreset`: `db=sqlite, server=local, web=local`); `pg` (`db=postgres, server=local, web=local`) also verified by `explain -p pg` and live in Turn 2.
- **Main and linked checks:** Stopped active runs and daemon (`running: false`) before cold start. Primary cold start (`runtree start --compact --json`) returned in `4.664s` (`id: 575334dae6a4`, `server: http://127.0.0.1:4637` PID `976437`, `web: http://127.0.0.1:4638` PID `976509`, `web-deps` skipped in `2ms`, `verify: 5/5`). Concurrent `runtree wt new eval-wt-2 && runtree start -w eval-wt-2 --compact --json` completed in `32.235s` (`id: a32ccc156094`, `server: http://127.0.0.1:4639` PID `978183`, `web: http://127.0.0.1:4640` PID `978581`, `web-deps` completed in `2.062s`, `verify: 5/5`). Both checkouts remained clean (`git status` showed only `?? runtree.yaml` on `main` and empty on `eval-wt-2`, since `/tmp/` is gitignored).
- **Other workflows:** `pg` preset verified live by Setup Agent in Turn 2 (`5/5` verify checks, zero leftover containers) and validated via `runtree explain -p pg --json` (`ok: true`, `verifyCount: 5`); `db=mysql`, `db=mariadb`, and `server=demo` modeled cleanly with `compatibleWith` constraints.
- **Optional scenario and teardown:** `runtree wt rm eval-wt-2 --force`, `runtree stop --all`, and `runtree daemon stop` (`running: false`) left zero surviving PIDs, zero listeners on ports `4637`–`4640`, and zero `memos-*` containers.
- **Isolation & Sharing Observations:** Distinct run-scoped SQLite files under gitignored `./tmp/memos-{{ run.id }}/memos_prod.db` (`main` inode `2661701` vs. `eval-wt-2` inode `2755085`). Direct and Vite-proxied `/api/instance/profile` agreed on each checkout (`main`: `version: "26.12.19-dev.3f0390d"`, `instanceUrl: "http://127.0.0.1:4638"`; `eval-wt-2`: `instanceUrl: "http://127.0.0.1:4640"`). Independent Chromium verification on `main` alone and then simultaneously in two tabs on `http://127.0.0.1:4638` and `http://127.0.0.1:4640` confirmed both rendered the live React/Vite Memos `/auth/signup` host-setup UI (`"Set up your instance"`, not the unbuilt placeholder HTML) with zero uncaught JS errors.

## 4. Qualitative Rubric

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Capability Decomposition | 2 | Modeled `db` (`sqlite`, `postgres`, `mysql`, `mariadb`), `server` (`local`, `demo`), and `web` (`local`) with `compatibleWith` constraints and explicit exclusions for published-image compose and tracked-file-dirtying `pnpm release`. |
| 2 | Non-Invasive Env & Endpoint Wiring | 2 | Wired `DEV_PROXY_SERVER`, `MEMOS_INSTANCE_URL`, `MEMOS_DRIVER`, and `MEMOS_DSN` dynamically via exports and optional chaining, marked sensitive vars in `secrets:`, and avoided secret values on `docker run` argv. |
| 3 | Worktree & State Isolation | 2 | Run-scoped SQLite data dirs (`./tmp/memos-{{ run.id }}` inside gitignored `/tmp/`), distinct container names (`memos-<db>-{{ run.id }}`), and loopback-only dynamic ports with `--strictPort`. |
| 4 | Idempotent Lifecycle Tasks & Checks | 2 | Stateless `web-deps` check (`2ms` skip on `main`, `2.06s` install on `eval-wt-2`) and container `trap` cleanup on `SIGTERM`. |
| 5 | Readiness & Verification Depth | 2 | `5/5` verify checks asserting `/healthz` body, `/api/instance/profile` JSON (`version` non-empty, `instanceUrl` matching `web.origin`), CORS headers, and Vite-proxied `/src/main.tsx` + `/api/instance/profile`. |
| 6 | Docs & Diagnostic Efficiency | 2 | Only `2` minor CLI errors across `74` CLI calls, completing both turns in `323.41s` and `194,250` tokens. |

## 5. runtree Product Gaps & Improvement Ideas

No blocking or material product gaps surfaced during this trial.

## 6. Authored `runtree.yaml`

Prerequisites for replay: Go `1.27.4+` (tested `1.27.5`), Node.js `24+` (`v24.24.0`), `pnpm@11.0.1`, and Docker only if selecting `db=postgres|mysql|mariadb` (e.g. preset `pg`).

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: memos

defaultPreset: lite
presets:
  lite:
    db: sqlite
    server: local
    web: local
  pg:
    db: postgres
    server: local
    web: local

routing:
  mode: direct
  host: 127.0.0.1

tasks:
  web-deps:
    scope: worktree
    dir: web
    timeout: 5m
    check: test -d node_modules/.pnpm && test -x node_modules/.bin/vite
    command: pnpm install --frozen-lockfile

x-server-base: &server_base
  command: go run -buildvcs=true ./cmd/memos --addr 127.0.0.1 --port {{ port }} --data ./tmp/memos-{{ run.id }}
  route:
    portVar: MEMOS_PORT
    hostVar: MEMOS_ADDR
  dependsOn:
    - db
  secrets:
    - MEMOS_DSN
  env:
    MEMOS_DRIVER: "{{ services.db.exports.driver }}"
    MEMOS_DSN: "{{ services.db.exports.dsn }}"
    MEMOS_INSTANCE_URL: "{{ services.web?.origin ?? origin }}"
  prerequisites:
    go:
      command: command -v go
      hint: Install Go 1.27.4+ (see go.mod and AGENTS.md).
  links:
    healthz: "{{ origin }}/healthz"
    profile: "{{ origin }}/api/instance/profile"
  ready:
    http: "{{ origin }}/healthz"
    status: 200
    bodyContains: Service ready.
    interval: 1s
    timeout: 90s

x-db-docker-base: &db_docker_base
  scope: run
  ports:
    - db
  stopSignal: SIGTERM
  stopTimeout: 15s
  secrets:
    - MEMOS_DB_PASSWORD
    - MEMOS_DB_ROOT_PASSWORD
  env:
    MEMOS_DB_PASSWORD: "${MEMOS_DB_PASSWORD:-memos-dev}"
    MEMOS_DB_ROOT_PASSWORD: "${MEMOS_DB_ROOT_PASSWORD:-memos-root-dev}"
  prerequisites:
    docker:
      command: docker info >/dev/null 2>&1
      hint: Start Docker to run MySQL, MariaDB, or PostgreSQL containers.

services:
  db:
    environments:
      sqlite:
        exports:
          driver: sqlite
          dsn: ""
      mysql:
        <<: *db_docker_base
        command: |
          cname="memos-mysql-{{ run.id }}"
          trap 'docker rm -f "$cname" >/dev/null 2>&1 || true' INT TERM EXIT
          MYSQL_DATABASE=memos \
          MYSQL_USER=memos \
          MYSQL_PASSWORD="$MEMOS_DB_PASSWORD" \
          MYSQL_ROOT_PASSWORD="$MEMOS_DB_ROOT_PASSWORD" \
          docker run --rm --name "$cname" \
            -e MYSQL_DATABASE -e MYSQL_USER -e MYSQL_PASSWORD -e MYSQL_ROOT_PASSWORD \
            -p 127.0.0.1:{{ ports.db }}:3306 \
            mysql:8.4 &
          child=$!
          wait "$child"
        exports:
          driver: mysql
          dsn: "memos:{{ env.MEMOS_DB_PASSWORD }}@tcp(127.0.0.1:{{ ports.db }})/memos?parseTime=true&multiStatements=true"
        ready:
          command: |
            docker exec "memos-mysql-{{ run.id }}" sh -c 'MYSQL_PWD="$${MYSQL_PASSWORD}" mysql -h 127.0.0.1 -u memos memos -e "SELECT 1" >/dev/null 2>&1'
          interval: 2s
          timeout: 120s
      mariadb:
        <<: *db_docker_base
        command: |
          cname="memos-mariadb-{{ run.id }}"
          trap 'docker rm -f "$cname" >/dev/null 2>&1 || true' INT TERM EXIT
          MARIADB_DATABASE=memos \
          MARIADB_USER=memos \
          MARIADB_PASSWORD="$MEMOS_DB_PASSWORD" \
          MARIADB_ROOT_PASSWORD="$MEMOS_DB_ROOT_PASSWORD" \
          docker run --rm --name "$cname" \
            -e MARIADB_DATABASE -e MARIADB_USER -e MARIADB_PASSWORD -e MARIADB_ROOT_PASSWORD \
            -p 127.0.0.1:{{ ports.db }}:3306 \
            mariadb:11.4.13 \
            --sql-mode=ONLY_FULL_GROUP_BY,STRICT_TRANS_TABLES,ERROR_FOR_DIVISION_BY_ZERO,NO_AUTO_CREATE_USER,NO_ENGINE_SUBSTITUTION &
          child=$!
          wait "$child"
        exports:
          driver: mysql
          dsn: "memos:{{ env.MEMOS_DB_PASSWORD }}@tcp(127.0.0.1:{{ ports.db }})/memos?parseTime=true&multiStatements=true"
        ready:
          command: |
            docker exec "memos-mariadb-{{ run.id }}" sh -c 'MYSQL_PWD="$${MARIADB_PASSWORD}" mariadb -h 127.0.0.1 -u memos memos -e "SELECT 1" >/dev/null 2>&1'
          interval: 2s
          timeout: 120s
      postgres:
        <<: *db_docker_base
        secrets:
          - MEMOS_DB_PASSWORD
        env:
          MEMOS_DB_PASSWORD: "${MEMOS_DB_PASSWORD:-memos-dev}"
        command: |
          cname="memos-postgres-{{ run.id }}"
          trap 'docker rm -f "$cname" >/dev/null 2>&1 || true' INT TERM EXIT
          POSTGRES_DB=memos \
          POSTGRES_USER=memos \
          POSTGRES_PASSWORD="$MEMOS_DB_PASSWORD" \
          docker run --rm --name "$cname" \
            -e POSTGRES_DB -e POSTGRES_USER -e POSTGRES_PASSWORD \
            -p 127.0.0.1:{{ ports.db }}:5432 \
            postgres:18 &
          child=$!
          wait "$child"
        exports:
          driver: postgres
          dsn: "postgresql://memos:{{ env.MEMOS_DB_PASSWORD }}@127.0.0.1:{{ ports.db }}/memos?sslmode=disable"
        ready:
          command: |
            docker exec "memos-postgres-{{ run.id }}" pg_isready -h 127.0.0.1 -U memos -d memos >/dev/null 2>&1
          interval: 2s
          timeout: 120s

  server:
    environments:
      local:
        <<: *server_base
        env:
          MEMOS_DEMO: "false"
          MEMOS_DRIVER: "{{ services.db.exports.driver }}"
          MEMOS_DSN: "{{ services.db.exports.dsn }}"
          MEMOS_INSTANCE_URL: "{{ services.web?.origin ?? origin }}"
        verify:
          healthz:
            http: "{{ origin }}/healthz"
            status: 200
            bodyContains: Service ready.
          profile:
            http: "{{ origin }}/api/instance/profile"
            status: 200
            headers:
              Origin: "{{ services.web?.origin ?? origin }}"
            responseHeaders:
              access-control-allow-origin: "{{ services.web?.origin ?? origin }}"
              access-control-allow-credentials: "true"
            json:
              demo: false
              instanceUrl: "{{ services.web?.origin ?? origin }}"
              version:
                "$nonEmpty": true
      demo:
        <<: *server_base
        compatibleWith:
          db:
            - sqlite
        env:
          MEMOS_DEMO: "true"
          MEMOS_DRIVER: "{{ services.db.exports.driver }}"
          MEMOS_DSN: "{{ services.db.exports.dsn }}"
          MEMOS_INSTANCE_URL: "{{ services.web?.origin ?? origin }}"
        verify:
          healthz:
            http: "{{ origin }}/healthz"
            status: 200
            bodyContains: Service ready.
          profile:
            http: "{{ origin }}/api/instance/profile"
            status: 200
            headers:
              Origin: "{{ services.web?.origin ?? origin }}"
            responseHeaders:
              access-control-allow-origin: "{{ services.web?.origin ?? origin }}"
              access-control-allow-credentials: "true"
            json:
              demo: true
              instanceUrl: "{{ services.web?.origin ?? origin }}"
              version:
                "$nonEmpty": true

  web:
    environments:
      local:
        dir: web
        command: pnpm dev --host 127.0.0.1 --port {{ port }} --strictPort
        route:
          portVar: PORT
          hostVar: HOST
        prepare:
          - web-deps
        dependsOn:
          - server
        env:
          DEV_PROXY_SERVER: "{{ services.server.origin }}"
        prerequisites:
          node:
            command: command -v node
            hint: Install Node.js 24+ (see web/package.json).
          pnpm:
            command: command -v pnpm
            hint: Install pnpm 11.0.1 (see web/package.json).
        ready:
          http: "{{ origin }}/"
          status: 200
          bodyContains: "<title>Memos</title>"
          interval: 1s
          timeout: 60s
        verify:
          index:
            http: "{{ origin }}/"
            status: 200
            bodyContains:
              - "<div id=\"root\""
              - "/src/main.tsx"
          proxy-healthz:
            http: "{{ origin }}/healthz"
            status: 200
            bodyContains: Service ready.
          proxy-profile:
            http: "{{ origin }}/api/instance/profile"
            status: 200
            headers:
              Origin: "{{ origin }}"
            responseHeaders:
              access-control-allow-origin: "{{ origin }}"
              access-control-allow-credentials: "true"
            json:
              instanceUrl: "{{ origin }}"
              version:
                "$nonEmpty": true
```
