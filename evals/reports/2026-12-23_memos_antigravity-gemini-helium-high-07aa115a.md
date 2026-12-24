---
protocol_version: 1
protocol_commit: 4aad9050bcf03f08eb245d1edf741e80dc99aee9
trial_id: "07aa115a"
date: "2026-12-23"
project: "memos"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: null
baseline_runtree_commit: null
repo_url: "https://github.com/usememos/memos"
repo_commit: "3f0390d2f876fa0fb08e70809b42e5151d422dfd"
repo_license: "MIT"

runtree_version: "0.1.0-alpha.3"
runtree_commit: "4aad9050bcf03f08eb245d1edf741e80dc99aee9"
runtree_dirty: false
binary_sha256: "b675c530b936d4ebd6e01128e507ca3e35c7b6ceaf54b427b2cde6b0659fd208"
config_sha256: "fc6a592fcb4aa1be7a92c7dfe577e034426291df6013da3343f03963844a5ca6"
replayable: false
preset: "lite"
selections: {"backend": "local", "db": "sqlite", "web": "dev"}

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
  turn1_setup: 331.1847
  turn2_presets: 17.2562
  total_agent_setup: 348.4409
  cold_start: 3.2646
  second_worktree_start: 31.3912

tokens:
  input: 170411
  cache_read: 3580386
  output: 31508
  thinking: 19056
  total: 201919

activity:
  agent_turns: 2
  total_tool_calls: 60
  runtree_cli_calls: 46
  runtree_cli_errors: 3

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

# Eval Report: `memos` — `fresh` · `07aa115a`

## 1. Executive Summary & Gate Funnel

- **Overall outcome and first failed assertion:** **Pass, 4/4 gates (`12/12` rubric).** Zero failed assertions. Both `main` and `eval-wt-2` ran concurrently on distinct loopback ports (`backend` `:4584`/`:4586`, `web` `:4585`/`:4587`) with separate per-run SQLite database files (inodes `1713175` vs `1718754`), matching Vite-proxied `/api/instance/profile` `instanceUrl` values, and full React SPA rendering in Chromium (not the unbuilt 244-byte placeholder).
- **Inputs:** Fresh pinned `memos` (`3f0390d2f876fa0fb08e70809b42e5151d422dfd`, MIT), standard scenario, clean release `runtree 0.1.0-alpha.3` (`4aad9050bcf03f08eb245d1edf741e80dc99aee9`, `runtree_dirty: false`). Host bootstrapped with `scripts/eval-env-setup.sh --all`: Go `1.27.5`, Node `v24.24.0`, Corepack `pnpm@11.0.1` (from `web/package.json`), Docker `29.10.0`. Public registries (note Docker Hub returned `429 Too Many Requests` for uncached optional `postgres:18` during agent testing). 30m Turn 1 / 20m Turn 2 timeout budgets.
- **Replay fixture:** None (`fresh` mode).
- **Comparison baseline:** None (`baseline_report: null`). Prior pilot `mm01` (`2026-12-20_memos_codex-cli-gpt-6-1-terra-mm01.md`) used a dirty build (`077da94`), macOS, and a different harness/model (`codex-cli` / `gpt-6.1-terra`).
- **What Worked Smoothly:** The Setup Agent cleanly decomposed `db` (`sqlite`, `postgres`, `mysql`, `mariadb`), `backend` (`local`, `demo` with `compatibleWith: { db: [sqlite] }`), and `web` (`dev`), switched from cold `go run` to a `backend-build` task (`go build -o tmp/runtree/bin/memos ./cmd/memos`), wired `DEV_PROXY_SERVER` and `--instance-url {{ services.web?.origin ?? origin }}`, asserted `bodyNotContains: "No embeddable frontend found."` plus proxied `/api/instance/profile`, and isolated SQLite under `tmp/runtree/{{ run.id }}/data`. Cold start completed in `3.2646s` and `eval-wt-2` in `31.3912s`.
- **Primary Friction / Blockers:** None blocking for the default SQLite workflow (`lite`). Optional `pg` preset previewed cleanly (`explain -p pg --json` ok) but could not pull uncached `postgres:18` from Docker Hub due to anonymous `429 Too Many Requests` rate limiting.

## 2. Timings, Token Usage & runtree CLI Trajectory

- **Evidence:** Harness `Antigravity CLI (agy 1.6.1)` pinned explicitly to `--model gemini-helium-high` (`thinking_level: high`). Audited Turn 1 and Turn 2 `stream-json` NDJSON logs via `audit_agy.py`: `auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `models: ["gemini-helium-high", "gemini-helium-high"]`, `init.cwd` matched the trial clone, and `<home>/.gemini` had no `runtree` rules or skills. Token counters come from Turn 2's cumulative `result.usage` on `--conversation` resume, verified against disjoint `DONE` `step_update` sums (Turn 1: `input=158,040`, `output=29,604`, `thinking=18,381`, `cache_read=2,997,917`, `total=187,644`; Turn 2: `input=12,371`, `output=1,904`, `thinking=675`, `cache_read=582,469`, `total=14,275`; cumulative `total=201,919`, where `agy` defines `total_tokens = input_tokens + output_tokens` with `cache_read_tokens` reported separately). Wall-clock timings: Turn 1 `331.1847s`, Turn 2 `17.2562s`, total `348.4409s`.
- **Docs & Schema Queries Run by Agent:** Consulted `docs --section authoring`, `inspect config --paths`, `init --json`, `inspect`, `explain`, `inspect diff`, `wt setup --dry-run`, `doctor --services`, and `start --dry-run` across `46` estimated CLI invocations (`60` total tool calls).
- **runtree Error Codes Hit & Recovery:**
  - `SERVICE_READY_TIMEOUT` (step 59, exit `6`, count: `1`) — Initial `go run ./cmd/memos` timed out after `120s` downloading/compiling Go modules on a cold cache; switched to a `10m` `backend-build` `prepare` task compiling `./tmp/runtree/bin/memos` and succeeded in 1 step.
  - `PTY_SPAWN_FAILED` (step 91, exit `1`, count: `1`) — Writing `command: exec docker run ...` without shell metacharacters caused `runtree` to attempt direct `execve` of a binary literally named `exec`; removed leading `exec ` immediately.
  - `SERVICE_EXITED` (step 95, exit `7`, count: `1`) — Optional `db=postgres` exited `125` due to Docker Hub `429 Too Many Requests` pulling `postgres:18`; agent accurately reported `pg` as preview-verified / live-blocked by external rate limit.

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- **Explicit Selection Tested:** Setup Agent live-verified `backend=local db=sqlite` (`2/2`), `backend=demo db=sqlite` (`2/2`), and `backend=local db=sqlite web=dev` (`5/5`) in Turn 1 before adding presets.
- **Preset Tested:** `lite` (`defaultPreset`: `backend=local`, `db=sqlite`, `web=dev`). Secondary preset `pg` (`backend=local`, `db=postgres`, `web=dev`) passed `explain -p pg --json` and `--dry-run`.
- **Main and linked checks:** Stopped Setup Agent's active run `1337623e7a1d` and daemon before Gate 2 (`daemon status --json` confirmed `running: false`).
  - `main` (`id: 1337623e7a1d`): cold-started in `3.2646s` (`backend-build` `568ms`, `web-install` skipped `2ms`), listeners strictly on `127.0.0.1:4584` (`memos`, PID `303149`) and `127.0.0.1:4585` (Vite, runner PID `303172` / listener `303202`), still running after `5s`, `verify --json` passed `5/5` (`backend.healthz`, `backend.instance-profile`, `web.proxy-healthz`, `web.proxy-instance-profile`, `web.spa-html`).
  - Independent oracle on `main` (`independent_oracle_main: true`): direct `GET http://127.0.0.1:4584/api/instance/profile` and Vite-proxied `GET http://127.0.0.1:4585/api/instance/profile` both returned `{"version":"26.12.19-dev.3f0390d","commit":"3f0390d2f876fa0fb08e70809b42e5151d422dfd","demo":false,"instanceUrl":"http://127.0.0.1:4585","needsSetup":true}`; `GET http://127.0.0.1:4585/` served the full Vite HTML (`/@vite/client` + `/src/main.tsx`); Chromium on `http://127.0.0.1:4585/` redirected to `/auth/signup` and rendered `"Set up your instance"` / `"Create admin account"` with zero uncaught JS errors. SQLite database existed at `tmp/runtree/1337623e7a1d/data/memos_prod.db` (inode `1713175`).
  - `eval-wt-2` (`id: 4073768bf937`): `wt new eval-wt-2` + `start -w eval-wt-2` completed in `31.3912s`, listeners strictly on `127.0.0.1:4586` (`memos`, PID `305078`) and `127.0.0.1:4587` (Vite, runner PID `305098` / listener `305128`), `activeDeploymentCount: 2`, and `verify` passed `5/5` on **both** `main` and `eval-wt-2`.
  - Simultaneous oracle on `main` + `eval-wt-2`: `http://127.0.0.1:4585/api/instance/profile` returned `instanceUrl: "http://127.0.0.1:4585"` while `http://127.0.0.1:4587/api/instance/profile` returned `instanceUrl: "http://127.0.0.1:4587"`; Chromium rendered the React signup UI on both `:4587` and `:4585` concurrently with zero JS errors; SQLite databases lived at distinct paths and inodes (`1713175` under `main` vs `1718754` under `eval-wt-2`).
  - Git audits confirmed `HEAD` remained `3f0390d2f876fa0fb08e70809b42e5151d422dfd`, empty `git diff`, `?? runtree.yaml` only in `main`, and clean working tree in `eval-wt-2`.
- **Other workflows:** `backend=local db=sqlite` and `backend=demo db=sqlite` were verified live by Setup Agent; `db=postgres`, `db=mysql`, and `db=mariadb` were preview-verified (Docker Hub `429` blocked live pull of uncached `postgres:18`).
- **Optional scenario and teardown:** Standard scenario. `wt rm eval-wt-2 --force --json`, `stop --all --json`, and `daemon stop --json` exited cleanly (`running: false`). Post-teardown `ps`, `ss -tulpn`, and `docker ps -a` verified zero surviving PIDs, listeners (`4584`–`4587` closed), or containers; trial workspace and `RUNTREE_HOME` were removed cleanly.
- **Isolation & Sharing Observations:** Distinct run IDs (`1337623e7a1d` vs `4073768bf937`), distinct loopback ports (`4584`/`4585` vs `4586`/`4587`), distinct PIDs, distinct Vite proxy targets (`DEV_PROXY_SERVER`) and `--instance-url`, distinct per-worktree compiled Go binaries, and distinct per-run SQLite database files/inodes.

## 4. Qualitative Rubric

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Capability Decomposition | 2 | Cleanly decomposed `db` (`sqlite`, `postgres`, `mysql`, `mariadb`), `backend` (`local`, `demo` with `compatibleWith: { db: [sqlite] }`), and `web` (`dev`), with `lite` (`defaultPreset`) and `pg` presets and well-justified exclusions. |
| 2 | Non-Invasive Env & Endpoint Wiring | 2 | Zero tracked file edits; dynamic loopback ports (`--addr 127.0.0.1 --port {{ port }}`, `--host 127.0.0.1 --port {{ port }} --strictPort`), mutual `DEV_PROXY_SERVER` ↔ `--instance-url`, and `/mcp` link. |
| 3 | Worktree & State Isolation | 2 | Per-run SQLite data directories (`tmp/runtree/{{ run.id }}/data`, verified distinct inodes `1713175` vs `1718754`), per-worktree binaries under git-ignored `tmp/`, and scoped DB/container names (`memos_{{ worktree.dbSlug }}`, `{{ project }}-<engine>-{{ worktree.dbSlug }}-{{ run.id }}`). |
| 4 | Idempotent Lifecycle Tasks & Checks | 2 | `backend-build` (`10m` timeout, fast warm `568ms` Go build cache) avoids cold `go run` timeouts and stays source-consistent; `web-install` uses fast `test -f node_modules/.modules.yaml` (`2ms` skip) with availability-only limit explicitly documented. |
| 5 | Readiness & Verification Depth | 2 | Deep `5/5` verify suite covering direct `/healthz`, direct `/api/instance/profile` (`version`, `demo`, `instanceUrl`), SPA HTML (`<div id="root"`, `/src/main.tsx`, `bodyNotContains: "No embeddable frontend found."`), and Vite-proxied `/healthz` + `/api/instance/profile` matching `{{ origin }}`. |
| 6 | Docs & Diagnostic Efficiency | 2 | Only `3` CLI errors across `46` calls (`go run` timeout, `exec docker` spawn, Docker Hub `429`), recovering cleanly in 1 step each and completing both turns in `348.44s`. |

## 5. runtree Product Gaps & Improvement Ideas

- **`[diagnostic-hint]` Leading `exec ` in shell-free `command:` hits `PTY_SPAWN_FAILED`:** When an agent writes `command: exec docker run ...` without shell metacharacters, `runtree`'s direct-exec fast path tries to spawn an executable literally named `exec` (`No viable executable` — also seen in Excalidraw `a48a203e`). Treating leading shell builtins (`exec`, `export`, `cd`, `set`) as requiring `/bin/sh -c` (or stripping leading `exec ` / emitting a specific hint) would prevent this recurring friction.

## 6. Authored `runtree.yaml`

Prerequisites for replay: Go `>= 1.27.4`, Node.js `>= 22`, and `pnpm@11.0.1` (via Corepack) on `PATH`; Docker with `postgres:18` (or `mysql:8.4` / `mariadb:11.4.13`) only if invoking the optional non-SQLite database environments. No secrets or `.env` files are required for `lite`.

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: memos
defaultPreset: lite
presets:
  lite:
    backend: local
    db: sqlite
    web: dev
  pg:
    backend: local
    db: postgres
    web: dev
routing:
  mode: direct
  host: 127.0.0.1

tasks:
  backend-build:
    scope: worktree
    timeout: 10m
    command: mkdir -p tmp/runtree/bin && go build -o tmp/runtree/bin/memos ./cmd/memos

  web-install:
    scope: worktree
    dir: web
    timeout: 10m
    check: test -f node_modules/.modules.yaml
    command: pnpm install --frozen-lockfile

services:
  db:
    environments:
      sqlite:
        exports:
          driver: sqlite
          dsn: ""
      postgres:
        scope: run
        ports: [db]
        stopSignal: SIGTERM
        stopTimeout: 15s
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            hint: Start Docker before using db=postgres (uses postgres:18 from store/test/containers.go).
        command: >-
          docker run --rm
          --name {{ project }}-postgres-{{ worktree.dbSlug }}-{{ run.id }}
          -p 127.0.0.1:{{ ports.db }}:5432
          -e POSTGRES_HOST_AUTH_METHOD=trust
          -e POSTGRES_USER=memos
          -e POSTGRES_DB=memos_{{ worktree.dbSlug }}
          postgres:18
        exports:
          driver: postgres
          dsn: "postgres://memos@127.0.0.1:{{ ports.db }}/memos_{{ worktree.dbSlug }}?sslmode=disable"
        ready:
          command: >-
            docker exec {{ project }}-postgres-{{ worktree.dbSlug }}-{{ run.id }}
            pg_isready -h 127.0.0.1 -U memos -d memos_{{ worktree.dbSlug }}
          timeout: 120s
      mysql:
        scope: run
        ports: [db]
        stopSignal: SIGTERM
        stopTimeout: 15s
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            hint: Start Docker before using db=mysql (uses mysql:8.4 from store/test/containers.go).
        command: >-
          docker run --rm
          --name {{ project }}-mysql-{{ worktree.dbSlug }}-{{ run.id }}
          -p 127.0.0.1:{{ ports.db }}:3306
          -e MYSQL_ALLOW_EMPTY_PASSWORD=yes
          -e MYSQL_DATABASE=memos_{{ worktree.dbSlug }}
          mysql:8.4
        exports:
          driver: mysql
          dsn: "root@tcp(127.0.0.1:{{ ports.db }})/memos_{{ worktree.dbSlug }}?multiStatements=true"
        ready:
          command: >-
            docker exec {{ project }}-mysql-{{ worktree.dbSlug }}-{{ run.id }}
            mysqladmin ping -h 127.0.0.1 -uroot --silent
          timeout: 120s
      mariadb:
        scope: run
        ports: [db]
        stopSignal: SIGTERM
        stopTimeout: 15s
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            hint: Start Docker before using db=mariadb (uses mariadb:11.4.13 from store/test/containers.go).
        command: >-
          docker run --rm
          --name {{ project }}-mariadb-{{ worktree.dbSlug }}-{{ run.id }}
          -p 127.0.0.1:{{ ports.db }}:3306
          -e MARIADB_ALLOW_EMPTY_ROOT_PASSWORD=yes
          -e MARIADB_DATABASE=memos_{{ worktree.dbSlug }}
          mariadb:11.4.13
          --sql-mode=ONLY_FULL_GROUP_BY,STRICT_TRANS_TABLES,ERROR_FOR_DIVISION_BY_ZERO,NO_AUTO_CREATE_USER,NO_ENGINE_SUBSTITUTION
        exports:
          driver: mysql
          dsn: "root@tcp(127.0.0.1:{{ ports.db }})/memos_{{ worktree.dbSlug }}?multiStatements=true"
        ready:
          command: >-
            docker exec {{ project }}-mariadb-{{ worktree.dbSlug }}-{{ run.id }}
            mariadb-admin ping -h 127.0.0.1 -uroot --silent
          timeout: 120s

  backend:
    environments:
      local: &backend_base
        prepare: [backend-build]
        dependsOn: [db]
        command: >-
          ./tmp/runtree/bin/memos
          --addr 127.0.0.1
          --port {{ port }}
          --data tmp/runtree/{{ run.id }}/data
          --driver {{ services.db.exports.driver }}
          --instance-url {{ services.web?.origin ?? origin }}
        env:
          MEMOS_DSN: "{{ services.db.exports.dsn }}"
        route: true
        links:
          mcp: "{{ origin }}/mcp"
        stopTimeout: 10s
        ready:
          http: "{{ origin }}/healthz"
          status: 200
          bodyContains: "Service ready."
          timeout: 30s
        verify:
          healthz:
            http: "{{ origin }}/healthz"
            status: 200
            bodyContains: "Service ready."
          instance-profile:
            http: "{{ origin }}/api/instance/profile"
            status: 200
            json:
              demo: false
              version: { $nonEmpty: true }
              instanceUrl: "{{ services.web?.origin ?? origin }}"
      demo:
        <<: *backend_base
        compatibleWith:
          db: [sqlite]
        command: >-
          ./tmp/runtree/bin/memos
          --demo
          --addr 127.0.0.1
          --port {{ port }}
          --data tmp/runtree/{{ run.id }}/data
          --driver {{ services.db.exports.driver }}
          --instance-url {{ services.web?.origin ?? origin }}
        verify:
          healthz:
            http: "{{ origin }}/healthz"
            status: 200
            bodyContains: "Service ready."
          instance-profile:
            http: "{{ origin }}/api/instance/profile"
            status: 200
            json:
              demo: true
              version: { $nonEmpty: true }
              instanceUrl: "{{ services.web?.origin ?? origin }}"

  web:
    environments:
      dev:
        dir: web
        prepare: [web-install]
        dependsOn: [backend]
        command: pnpm exec vite --host 127.0.0.1 --port {{ port }} --strictPort
        env:
          DEV_PROXY_SERVER: "{{ services.backend.origin }}"
        route: true
        stopTimeout: 10s
        ready:
          http: "{{ origin }}/"
          status: 200
          bodyContains: "Memos"
          timeout: 60s
        verify:
          spa-html:
            http: "{{ origin }}/"
            status: 200
            bodyContains:
              - "<div id=\"root\""
              - "/src/main.tsx"
            bodyNotContains: "No embeddable frontend found."
          proxy-healthz:
            http: "{{ origin }}/healthz"
            status: 200
            bodyContains: "Service ready."
          proxy-instance-profile:
            http: "{{ origin }}/api/instance/profile"
            status: 200
            json:
              version: { $nonEmpty: true }
              instanceUrl: "{{ origin }}"
```
