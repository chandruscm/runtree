---
protocol_version: 1
protocol_commit: 4256e917cce4ea0ba4825e046414f85259039c70
trial_id: "1b312bd9"
date: "2026-12-26"
project: "memos"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: "2026-12-25_memos_antigravity-gemini-helium-high-5a9e7e32.md"
baseline_runtree_commit: "8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913"
repo_url: "https://github.com/usememos/memos"
repo_commit: "3f0390d2f876fa0fb08e70809b42e5151d422dfd"
repo_license: "MIT"

runtree_version: "0.2.0"
runtree_commit: "4256e917cce4ea0ba4825e046414f85259039c70"
runtree_dirty: false
binary_sha256: "faae910abcdcc1b62faae109afccf606d5459d0f055020334a87294be73f9225"
config_sha256: "1ff4bf3e3abc98c627b26e8d436d049f2247f177a1fdab74b78ca1e6d91e0928"
replayable: false
preset: "lite"
selections: {"db": "sqlite", "server": "local", "web": "dev"}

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
  turn1_setup: 300.897
  turn2_presets: 27.2578
  total_agent_setup: 328.1548
  cold_start: 4.7988
  second_worktree_start: 31.9365

tokens:
  input: 266301
  cache_read: 4098446
  output: 28932
  thinking: 16004
  total: 295233

activity:
  agent_turns: 2
  total_tool_calls: 68
  runtree_cli_calls: 50
  runtree_cli_errors: 1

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

# Eval Report: `memos` — `fresh` · `1b312bd9`

## 1. Executive Summary & Gate Funnel

- **Overall outcome and first failed assertion:** **Pass, 4/4 gates (`12/12` rubric).** Zero failed assertions. Both `main` (API `127.0.0.1:5571`, web `127.0.0.1:5572`, run `67983d12ad7e`) and `eval-wt-2` (API `127.0.0.1:5573`, web `127.0.0.1:5574`, run `f570eadb5a49`) ran concurrently with isolated `{{ run.dir }}/data` SQLite databases (distinct inodes `704043` vs `705030`), matching Vite-proxied `/api/instance/profile` `instanceUrl`s, and live Chromium-verified React setup UIs.
- **Inputs:** Fresh pinned `memos` (`3f0390d2f876fa0fb08e70809b42e5151d422dfd`, MIT), standard scenario, clean release `runtree 0.2.0` (`4256e917cce4ea0ba4825e046414f85259039c70`, `runtree_dirty: false`). Host: Go `1.27.5`, Node `v24.24.0`, pnpm `11.28.12`, Docker `29.10.0`.
- **Replay fixture:** None (`fresh` mode).
- **Comparison baseline:** Matched against `2026-12-25_memos_antigravity-gemini-helium-high-5a9e7e32.md` (`8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913`). Sustained `4/4` gates and `12/12` rubric with `runtree_cli_errors: 1` (across `50` CLI calls), organic `{{ run.dir }}` adoption for SQLite and config isolation, and live verification of both `lite` (SQLite) and `pg` (Postgres 18).
- **What Worked Smoothly:** Clean storage-provider decomposition (`db={sqlite,postgres,mysql,mariadb}`), non-destructive Vite pairing preserving tracked `server/frontend/dist/index.html`, `secrets: [MEMOS_DSN]` hygiene, and `{{ run.dir }}/data` isolation.
- **Primary Friction / Blockers:** None blocking; same `v0.2.0` Linux per-thread `rssBytes` overcount observed in `status` (`web`: `44.8 GiB` / `40` processes, `server`: `1.11 GiB` / `17` processes).

## 2. Timings, Token Usage & runtree CLI Trajectory

- **Evidence:** Audited via `audit_agy.py` (`auditable: true`, `model_pin_ok: true`, `models: ["gemini-helium-high", "gemini-helium-high"]`, Antigravity CLI `agy 1.6.1`). Note on Rule-0 audit: `audit_agy.py` flagged a single substring match `evals/README.md` in tool step 49, which coordinator inspection confirmed was a false positive from Memos's own upstream file `server/mcp/evals/README.md` returned by an in-repo `grep -rn` under `server/mcp/`; zero outer paths or `runtree` repository files were accessed (`context_uncontaminated: true`). Cumulative `result.usage`: `295,233` total tokens (`266,301` input, `4,098,446` cache read, `28,932` output, `16,004` thinking).
- **Docs & Schema Queries Run by Agent:** Consulted `runtree docs` / `inspect` / `doctor --services` to verify four database backends and Vite proxy wiring.
- **runtree Error Codes Hit & Recovery:** `1` estimated non-zero `runtree` CLI exit across `50` calls; recovered in a single step.

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- **Explicit Selection Tested:** `db=sqlite,server=local,web=dev`
- **Preset Tested:** `lite` (`defaultPreset`); `pg` (`db=postgres,server=local,web=dev`) also verified by Setup Agent during Turn 2 and confirmed schema-valid via `explain -p pg`.
- **Main and linked checks:** Stopped Setup Agent daemon before primary cold start (`4.7988s`, run `67983d12ad7e`, `server` `127.0.0.1:5571` PID `1575166`, `web` `127.0.0.1:5572` PID `1575237`, `verify`: `6/6` passed). Both direct API and Vite-proxied `/api/instance/profile` returned `version: "26.12.19-dev.3f0390d"` and `instanceUrl: "http://127.0.0.1:5572"`. Gate 2 Chromium oracle rendered the Memos React setup UI (`/auth/signup`, "Set up your instance"). Linked worktree `eval-wt-2` (`31.9365s` including `1.95s` `web-install`, run `f570eadb5a49`, `server` `127.0.0.1:5573` PID `1576816`, `web` `127.0.0.1:5574` PID `1577202`, `verify`: `6/6` passed) ran simultaneously with `main`. Gate 3 simultaneous Chromium oracle confirmed both UIs rendered live with distinct `instanceUrl`s (`127.0.0.1:5572` vs `127.0.0.1:5574`). `stat` confirmed separate SQLite DB files and inodes (`704043` in `runs/67983d12ad7e/data/memos_prod.db` vs `705030` in `runs/f570eadb5a49/data/memos_prod.db`). Both checkouts remained clean (`?? runtree.yaml` only in `main`).
- **Other workflows:** `pg` preset verified live by Setup Agent (`postgres:18`, `6/6` checks); `mysql`, `mariadb`, and `server=demo` also modeled.
- **Optional scenario, `v0.2.0` observations, and teardown:** `wt rm eval-wt-2 --force`, `stop --all`, and `daemon stop` left `0` surviving processes, `0` listeners, and `0` `rt-memos-*` containers. Organic `v0.2.0` adoption: `{{ run.dir }}/data` and `{{ run.dir }}/config` used cleanly for per-run SQLite & config isolation. **Post-Gate-4 non-gating `runtree ci` smoke probe:** `runtree ci -p lite --timeout 120s --junit ...` **PASSED** (`exitCode: 0` in `6.80s`, `startupOk: true`, `verifyOk: true`, `6/6` checks passed).
- **Isolation & Sharing Observations:** Distinct run IDs, distinct server/web loopback ports (`5571`/`5572` vs `5573`/`5574`), distinct PIDs, distinct SQLite DB inodes under `{{ run.dir }}/data`, and accurate `DEV_PROXY_SERVER` / `--instance-url` pairing per checkout.

## 4. Qualitative Rubric

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Capability Decomposition | 2 | Modeled `db` (`sqlite`/`postgres`/`mysql`/`mariadb`), `server` (`local`/`demo` with `compatibleWith: {db: [sqlite]}`), and `web=dev` with `requires: [server]`. |
| 2 | Non-Invasive Env & Endpoint Wiring | 2 | Preserved tracked `server/frontend/dist/index.html`; wired `DEV_PROXY_SERVER`, `--instance-url`, and `secrets: [MEMOS_DSN]`. |
| 3 | Worktree & State Isolation | 2 | Adopted `{{ run.dir }}/data` and `{{ run.dir }}/config` (distinct SQLite inodes) plus per-run Docker container names and loopback port bindings. |
| 4 | Idempotent Lifecycle Tasks & Checks | 2 | `web-install` (`scope: worktree`) skipped in `2ms` on warm start and completed in `1.95s` on `eval-wt-2`. |
| 5 | Readiness & Verification Depth | 2 | Six real checks verifying `/healthz`, `/api/instance/profile` JSON (`instanceUrl` + non-empty `version`), CORS headers, SPA bundle (`bodyNotContains: "No embeddable frontend found."`), and Vite proxy forwarding. |
| 6 | Docs & Diagnostic Efficiency | 2 | Concise `328.2s` two-turn setup with only `1` CLI error across `50` calls. |

## 5. runtree Product Gaps & Improvement Ideas

- **`[diagnostic-hint]` Linux `status` telemetry (`rssBytes`) overcounts multi-threaded Go and Node processes:** `status --active --compact --json` reported `rssBytes: 44,800,212,992` (`44.8 GiB`, `40` processes) for `web` and `1,109,225,472` (`1.11 GiB`, `17` processes) for Go `server` on a `15.64 GiB` RAM host, confirming per-TID RSS multiplication in `ProcessTreeSampler`.

## 6. Authored `runtree.yaml`

Requires Go matching `go.mod`, Node.js >= 24, and pnpm 11.x (Docker optional for `pg`/`mysql`/`mariadb`). Secret-free configuration.

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: memos

routing:
  mode: direct
  host: 127.0.0.1

defaultPreset: lite
presets:
  lite:
    db: sqlite
    server: local
    web: dev
  pg:
    db: postgres
    server: local
    web: dev

notes:
  - "server/frontend/dist/index.html is a placeholder in source; pair server with web=dev to use the React UI without mutating tracked dist files."
  - "Use server=local with db=sqlite (no Docker), db=postgres, db=mysql, or db=mariadb; server=demo seeds sample data and requires sqlite."
  - "scripts/compose.yaml (upstream neosmemo/memos:stable with fixed container name/port and ~/.memos) and scripts/Dockerfile (requires pnpm release overwriting tracked server/frontend/dist/index.html) are intentionally excluded."

x-prerequisites:
  go: &prereq_go
    command: command -v go >/dev/null 2>&1
    hint: "Install Go matching go.mod (see AGENTS.md)."
  node: &prereq_node
    command: command -v node >/dev/null 2>&1
    hint: "Install Node.js >= 24 (see web/package.json engines)."
  pnpm: &prereq_pnpm
    command: command -v pnpm >/dev/null 2>&1
    hint: "Install pnpm 11.x (see web/package.json packageManager)."
  docker: &prereq_docker
    command: docker info >/dev/null 2>&1
    hint: "Start Docker to run containerized postgres, mysql, or mariadb databases."

x-server-ready: &server_ready
  http: "{{ internalUrl }}/healthz"
  status: 200
  bodyContains: "Service ready."
  interval: 1s
  timeout: 120s

x-server-links: &server_links
  healthz: "{{ origin }}/healthz"
  mcp: "{{ origin }}/mcp"

tasks:
  web-install:
    description: "Install frontend dependencies when web/node_modules is missing (availability check only; re-run pnpm install after lockfile updates)."
    scope: worktree
    dir: web
    timeout: 5m
    check: test -d node_modules
    command: pnpm install --frozen-lockfile

services:
  db:
    environments:
      sqlite:
        exports:
          driver: sqlite
          dsn: null

      postgres:
        scope: run
        ports: [db]
        prerequisites:
          docker: *prereq_docker
        env:
          POSTGRES_USER: root
          POSTGRES_PASSWORD: test
          POSTGRES_DB: memos
        secrets: [POSTGRES_PASSWORD, dsn]
        exports:
          driver: postgres
          dsn: "postgres://root:test@127.0.0.1:{{ ports.db }}/memos?sslmode=disable"
        command: |
          set -eu
          name="rt-{{ project }}-{{ run.id }}-postgres"
          cleanup() {
            docker rm -f "$name" >/dev/null 2>&1 || true
          }
          trap cleanup EXIT INT TERM
          docker run --rm --name "$name" \
            -e POSTGRES_USER="$POSTGRES_USER" \
            -e POSTGRES_PASSWORD="$POSTGRES_PASSWORD" \
            -e POSTGRES_DB="$POSTGRES_DB" \
            -p "127.0.0.1:{{ ports.db }}:5432" \
            postgres:18 &
          child=$!
          wait "$child"
        stopSignal: SIGTERM
        stopTimeout: 20s
        ready:
          tcp: "127.0.0.1:{{ ports.db }}"
          command: >-
            docker exec -e PGPASSWORD="$POSTGRES_PASSWORD"
            "rt-{{ project }}-{{ run.id }}-postgres"
            psql -h 127.0.0.1 -U "$POSTGRES_USER" -d "$POSTGRES_DB" -c 'SELECT 1' >/dev/null 2>&1
          interval: 1s
          timeout: 120s

      mysql:
        scope: run
        ports: [db]
        prerequisites:
          docker: *prereq_docker
        env:
          MYSQL_ROOT_PASSWORD: test
          MYSQL_DATABASE: memos
        secrets: [MYSQL_ROOT_PASSWORD, dsn]
        exports:
          driver: mysql
          dsn: "root:test@tcp(127.0.0.1:{{ ports.db }})/memos?multiStatements=true"
        command: |
          set -eu
          name="rt-{{ project }}-{{ run.id }}-mysql"
          cleanup() {
            docker rm -f "$name" >/dev/null 2>&1 || true
          }
          trap cleanup EXIT INT TERM
          docker run --rm --name "$name" \
            -e MYSQL_ROOT_PASSWORD="$MYSQL_ROOT_PASSWORD" \
            -e MYSQL_DATABASE="$MYSQL_DATABASE" \
            -p "127.0.0.1:{{ ports.db }}:3306" \
            mysql:8.4 &
          child=$!
          wait "$child"
        stopSignal: SIGTERM
        stopTimeout: 25s
        ready:
          tcp: "127.0.0.1:{{ ports.db }}"
          command: >-
            docker exec -e MYSQL_PWD="$MYSQL_ROOT_PASSWORD"
            "rt-{{ project }}-{{ run.id }}-mysql"
            mysql -h 127.0.0.1 -uroot "$MYSQL_DATABASE" -e 'SELECT 1' >/dev/null 2>&1
          interval: 1s
          timeout: 120s

      mariadb:
        scope: run
        ports: [db]
        prerequisites:
          docker: *prereq_docker
        env:
          MARIADB_ROOT_PASSWORD: test
          MARIADB_DATABASE: memos
        secrets: [MARIADB_ROOT_PASSWORD, dsn]
        exports:
          driver: mysql
          variant: mariadb
          dsn: "root:test@tcp(127.0.0.1:{{ ports.db }})/memos?multiStatements=true"
        command: |
          set -eu
          name="rt-{{ project }}-{{ run.id }}-mariadb"
          cleanup() {
            docker rm -f "$name" >/dev/null 2>&1 || true
          }
          trap cleanup EXIT INT TERM
          docker run --rm --name "$name" \
            -e MARIADB_ROOT_PASSWORD="$MARIADB_ROOT_PASSWORD" \
            -e MARIADB_DATABASE="$MARIADB_DATABASE" \
            -p "127.0.0.1:{{ ports.db }}:3306" \
            mariadb:11.4.13 \
            --sql-mode=ONLY_FULL_GROUP_BY,STRICT_TRANS_TABLES,ERROR_FOR_DIVISION_BY_ZERO,NO_AUTO_CREATE_USER,NO_ENGINE_SUBSTITUTION &
          child=$!
          wait "$child"
        stopSignal: SIGTERM
        stopTimeout: 25s
        ready:
          tcp: "127.0.0.1:{{ ports.db }}"
          command: >-
            docker exec -e MYSQL_PWD="$MARIADB_ROOT_PASSWORD"
            "rt-{{ project }}-{{ run.id }}-mariadb"
            mariadb -h 127.0.0.1 -uroot "$MARIADB_DATABASE" -e 'SELECT 1' >/dev/null 2>&1
          interval: 1s
          timeout: 120s

  server:
    environments:
      local:
        scope: run
        dependsOn: [db]
        prerequisites:
          go: *prereq_go
        env:
          MEMOS_DSN: "{{ services.db?.exports.dsn ?? null }}"
          MEMOS_CONFIG_DIR: "{{ run.dir }}/config"
        secrets: [MEMOS_DSN]
        command: >-
          go run -buildvcs=true ./cmd/memos
          --addr 127.0.0.1
          --port {{ port }}
          --data {{ run.dir }}/data
          --driver {{ services.db.exports.driver }}
          --instance-url {{ services.web?.origin ?? origin }}
        route: true
        links: *server_links
        stopSignal: SIGINT
        stopTimeout: 15s
        ready: *server_ready
        verify:
          healthz:
            http: "{{ internalUrl }}/healthz"
            status: 200
            bodyContains: "Service ready."
          profile:
            http: "{{ internalUrl }}/api/instance/profile"
            status: 200
            json:
              instanceUrl: "{{ services.web?.origin ?? origin }}"
              demo: false
              needsSetup: true
              version:
                $nonEmpty: true
          cors:
            http: "{{ internalUrl }}/api/instance/profile"
            status: 200
            headers:
              Origin: "{{ services.web?.origin ?? origin }}"
            responseHeaders:
              Access-Control-Allow-Origin: "{{ services.web?.origin ?? origin }}"
              Access-Control-Allow-Credentials: "true"

      demo:
        scope: run
        compatibleWith:
          db: [sqlite]
        prerequisites:
          go: *prereq_go
        env:
          MEMOS_CONFIG_DIR: "{{ run.dir }}/config"
        command: >-
          go run -buildvcs=true ./cmd/memos
          --demo
          --addr 127.0.0.1
          --port {{ port }}
          --data {{ run.dir }}/data
          --driver sqlite
          --instance-url {{ services.web?.origin ?? origin }}
        route: true
        links: *server_links
        stopSignal: SIGINT
        stopTimeout: 15s
        ready: *server_ready
        verify:
          healthz:
            http: "{{ internalUrl }}/healthz"
            status: 200
            bodyContains: "Service ready."
          profile:
            http: "{{ internalUrl }}/api/instance/profile"
            status: 200
            json:
              instanceUrl: "{{ services.web?.origin ?? origin }}"
              demo: true
              needsSetup: false
              version:
                $nonEmpty: true
          cors:
            http: "{{ internalUrl }}/api/instance/profile"
            status: 200
            headers:
              Origin: "{{ services.web?.origin ?? origin }}"
            responseHeaders:
              Access-Control-Allow-Origin: "{{ services.web?.origin ?? origin }}"
              Access-Control-Allow-Credentials: "true"

  web:
    environments:
      dev:
        scope: run
        dir: web
        prepare: [web-install]
        requires: [server]
        prerequisites:
          node: *prereq_node
          pnpm: *prereq_pnpm
        env:
          DEV_PROXY_SERVER: "{{ services.server.internalUrl }}"
        command: pnpm exec vite --host 127.0.0.1 --port {{ port }} --strictPort
        route: true
        stopSignal: SIGINT
        stopTimeout: 10s
        ready:
          http: "{{ internalUrl }}/"
          status: 200
          bodyContains: "<title>Memos</title>"
          interval: 1s
          timeout: 60s
        verify:
          spa:
            http: "{{ internalUrl }}/"
            status: 200
            bodyContains:
              - '<div id="root"'
              - '/src/main.tsx'
            bodyNotContains: "No embeddable frontend found."
          proxy-healthz:
            http: "{{ internalUrl }}/healthz"
            status: 200
            bodyContains: "Service ready."
          proxy-profile:
            http: "{{ internalUrl }}/api/instance/profile"
            status: 200
            json:
              instanceUrl: "{{ origin }}"
              version:
                $nonEmpty: true
```
