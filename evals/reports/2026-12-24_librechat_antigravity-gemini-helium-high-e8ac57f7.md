---
protocol_version: 1
protocol_commit: 4aad9050bcf03f08eb245d1edf741e80dc99aee9
trial_id: "e8ac57f7"
date: "2026-12-24"
project: "librechat"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: null
baseline_runtree_commit: null
repo_url: "https://github.com/LibreChat-AI/LibreChat"
repo_commit: "f445c04b73675af84b80c66b4fa9c62a919620a8"
repo_license: "MIT"

runtree_version: "0.1.0-alpha.3"
runtree_commit: "4aad9050bcf03f08eb245d1edf741e80dc99aee9"
runtree_dirty: false
binary_sha256: "b675c530b936d4ebd6e01128e507ca3e35c7b6ceaf54b427b2cde6b0659fd208"
config_sha256: "cc6bdf90026cefd1fe21af9473ef7ad7e78adff3db2bddca41fad9d1eff9a886"
replayable: false
preset: "local"
selections: {"api": "docker-search", "meilisearch": "docker", "mongo": "docker"}

agent_harness: antigravity
model: gemini-helium-high
thinking_level: high
os_arch: "Ubuntu 24.04.5 LTS, Linux 6.18.65 x86_64"
execution:
  location: cloud
  provider: antigravity-remote-agents
  cpu_count: 4
  memory_gb: 15.64
  disk_free_gb: 49.0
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
gap_categories: ["schema-ergonomics", "worktree-or-lifecycle"]
rubric_score: 10
rubric_scores:
  capability_decomposition: 2
  env_and_endpoints: 2
  worktree_isolation: 1
  lifecycle: 1
  verification: 2
  diagnostics: 2

timings_sec:
  turn1_setup: 893.1976
  turn2_presets: 57.705
  total_agent_setup: 950.9026
  cold_start: 9.8746
  second_worktree_start: null

tokens:
  input: 301836
  cache_read: 11453936
  output: 76122
  thinking: 34999
  total: 377958

activity:
  agent_turns: 2
  total_tool_calls: 112
  runtree_cli_calls: 110
  runtree_cli_errors: 7

verification:
  main_configured: 3
  main_passed: 3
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

# Eval Report: `librechat` — `fresh` · `e8ac57f7`

## 1. Executive Summary & Gate Funnel

- **Overall outcome and first failed assertion:** **Fail, 3/4 gates (`10/12` rubric).** First failed gate: **Gate 3 (`concurrent_second_worktree: false`)**. Gate 1 passed (`?? runtree.yaml` only, strictly `127.0.0.1` dynamic port bindings across all containers, `--rm --init` shutdown traps, zero host socket mounts or hardcoded secrets). Gate 2 passed cleanly (`cold_start: 9.8746s`, `verify` `3/3`, `/health` `200 OK`, `/api/config` JSON matching `http://127.0.0.1:4706`, Meilisearch `/health` `{"status":"available"}`, disposable local user registration + Bearer login verified in `LibreChat_main` MongoDB without paid inference keys, and Chromium `/login` rendering cleanly with zero console errors). Gate 3 failed fast (`exitCode: 5`, `SERVICE_CONFIG_CHANGED` on `meilisearch`) because `meilisearch=docker` and `mongo=docker` declared `scope: repository` while interpolating `{{ worktree.dbSlug }}` into their container/volume/network names, so `eval-wt-2` computed a different `command` than `main`'s running repository-scoped container. Gate 4 tore down cleanly with zero leftovers.
- **Inputs:** Fresh pinned `librechat` (`f445c04b73675af84b80c66b4fa9c62a919620a8`, `MIT` core, `package.json` `v0.8.9`), standard scenario, clean release `runtree 0.1.0-alpha.3` (`4aad9050bcf03f08eb245d1edf741e80dc99aee9`, `runtree_dirty: false`). Phase 0 verified Node `v24.24.0` / npm `11.21.3` and pre-pulled `docker.io/library/mongo:8.0.20`, `docker.io/getmeili/meilisearch:v1.35.1`, `docker.io/library/redis:7.4-alpine`, `docker.io/pgvector/pgvector:0.8.0-pg15-trixie`, `registry.librechat.ai/librechat-ai/librechat-dev:latest` (`sha256:f0087e68a6abd837d240db2ffa3c5cdf435b1ce8ed6a3152fb57991fb002837f`), `librechat-dev-api:latest`, `librechat-rag-api-dev-lite:latest`, `librechat-admin-panel:latest`, and `node:24.24.0-alpine`. 30m Turn 1 / 20m Turn 2 budgets.
- **Replay fixture:** None (`fresh` mode).
- **Comparison baseline:** None (`baseline_report: null`; earlier `lc01` used `7c3cc66` and Codex CLI and is incomparable).
- **What Worked Smoothly:** Clean decomposition of 11 services (`mongo`, `redis`, `meilisearch`, `vectordb`, `rag`, `api`, `client`, `admin`, `discord-worker`, `channel-gateway`, `exhibit`), zero-key local login/registration flow using LibreChat's ephemeral `LIBRECHAT_TEMP_CREDENTIALS_PATH`, per-worktree MongoDB DB naming (`LibreChat_{{ worktree.dbSlug }}`), and automatic container cleanup on `stop --all` via `trap cleanup INT TERM HUP EXIT`. Note on image correspondence: `api=docker-search` uses upstream's `registry.librechat.ai/librechat-ai/librechat-dev:latest` floating image (matching LibreChat's own `docker-compose.yml`), while source-built `api=local`/`dev` environments were also modeled for code-level changes.
- **Primary Friction / Blockers:** Interpolating `{{ worktree.dbSlug }}` inside `scope: repository` services (`mongo=docker`, `meilisearch=docker`, `redis=docker`, `vectordb=docker`) caused Gate 3 `SERVICE_CONFIG_CHANGED` (`changedFields: ["command", "splits"]`) when starting `eval-wt-2` concurrently; `runtree inspect` and `runtree doctor` reported `0` warnings for this guaranteed linked-worktree failure.

## 2. Timings, Token Usage & runtree CLI Trajectory

- **Evidence:** Harness `Antigravity CLI (agy 1.6.1)` pinned explicitly to `--model gemini-helium-high` (`thinking_level: high`). Audited Turn 1 and Turn 2 `stream-json` NDJSON logs via `audit_agy.py`: `auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `models: ["gemini-helium-high", "gemini-helium-high"]`, `init.cwd` matched the trial clone, and `<home>/.gemini` had no `runtree` rules or skills. Token counters come from Turn 2's cumulative `result.usage` on `--conversation` resume, verified against disjoint `DONE` `step_update` sums (Turn 1: `input=273,236`, `output=69,142`, `thinking=32,355`, `cache_read=9,162,659`, `total=342,378`; Turn 2: `input=28,600`, `output=6,980`, `thinking=2,644`, `cache_read=2,291,277`, `total=35,580`; cumulative `total=377,958`). Wall-clock timings: Turn 1 `893.1976s`, Turn 2 `57.705s`, total `950.9026s`.
- **Docs & Schema Queries Run by Agent:** Consulted `docs --section authoring`, `composition`, `env`, `routing`, `tasks`, `worktrees`, `verify`, `docs --schema EnvironmentConfig --fields-only`, `init --json`, `inspect`, `explain`, `doctor`, and `start --dry-run` across `110` estimated CLI invocations (`112` total tool calls).
- **runtree Error Codes Hit & Recovery:**
  - `CONFIG_INVALID` (step 99, exit `2`, count: `1`) — Wrote `channel-gateway.environments.local.prerequisites` as a YAML array instead of a keyed map; immediately converted to a map.
  - Container network/peer debugging (steps 111, 133, 147, count: `3`) — Fixed `USE_REDIS`/`REDIS_URI` when `redis` was omitted and wired `docker-full` vs `docker-search` `dependsOn` cleanly.
  - Expected prerequisite gating checks on optional `admin`, `rag`, and `channel-gateway` (steps 113, 163, 173, count: `3`) — confirmed `doctor` and prerequisite hints guard missing secrets/API keys cleanly.
  - Turn 2 (`16` CLI calls): `0` CLI errors.

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- **Explicit Selection Tested:** Setup Agent live-verified `api=docker-search mongo=docker meilisearch=docker` plus `mongo=docker-replica`, `redis=docker`, `redis=single`, `vectordb=docker`, and negative prerequisite checks in Turn 1 before adding presets.
- **Preset Tested:** `local` (`defaultPreset`: `api=docker-search`, `mongo=docker`, `meilisearch=docker`).
- **Main and linked checks:** Stopped Setup Agent's daemon before Gate 2 (`daemon status --json` confirmed `running: false`, `docker ps -a` empty).
  - `main` (`id: 8f6e0bf81eb5`): cold-started in `9.8746s`, launching `rt-librechat-main-mongo` (`127.0.0.1:4708`), `rt-librechat-main-meili` (`127.0.0.1:4707`), and `rt-librechat-8f6e0bf81eb5-api` (`http://127.0.0.1:4706`). Still running after `5s`; `verify --json` passed `3/3` (`api.config`, `api.shell`, `mongo.ping`).
  - Independent oracle on `main` (`independent_oracle_main: true`):
    - `GET http://127.0.0.1:4706/health` → `200 OK`.
    - `GET http://127.0.0.1:4706/api/config` → `200` JSON with `appTitle: "LibreChat"`, `serverDomain: "http://127.0.0.1:4706"`, `emailLoginEnabled: true`, `registrationEnabled: true`.
    - `GET http://127.0.0.1:4707/health` (Meilisearch) → `200` `{"status":"available"}`.
    - Disposable local account flow without paid inference keys: `POST /api/auth/register` (`200`), `POST /api/auth/login` (`200`, token issued), `GET /api/user` (`200`, `role: "ADMIN"`, `provider: "local"`), and `mongosh` confirmed the user record persisted inside `LibreChat_main.users` in `rt-librechat-main-mongo`.
    - Chromium on `http://127.0.0.1:4706/login` returned `HTTP 200`, title `LibreChat`, heading `Welcome back`, Email/Password inputs, `Continue` button, `Sign up` link, and zero console errors.
  - `eval-wt-2` (`concurrent_second_worktree: false`): `wt new eval-wt-2` succeeded, then `start -w eval-wt-2 --compact --json` failed fast with exit `5` (`SERVICE_CONFIG_CHANGED`: `Running service meilisearch has different launch settings: command, splits`) while leaving `main` intact.
  - Git audits confirmed `HEAD` remained `f445c04b73675af84b80c66b4fa9c62a919620a8` in both checkouts, `?? runtree.yaml` only in `main`, empty status in `eval-wt-2`, and empty `git diff`.
- **Other workflows:** `mongo=docker-replica`, `redis=docker`, `redis=single`, `vectordb=docker`, `api=local`/`dev`/`experimental`, `client=dev`, `admin=docker`, `rag=docker`, `discord-worker=local`, `channel-gateway=local`, and `exhibit=local` declared and schema-validated.
- **Optional scenario and teardown:** Standard scenario. `wt rm eval-wt-2 --force --json` ran `preRemove`, `stop --all --json` stopped all 3 containers cleanly via trap + `--rm`, and `daemon stop --json` stopped cleanly (`running: false`). Coordinator removed `rt-librechat-main-*` named volumes and `rt-librechat-main-net` bridge network. Post-teardown `ps`, `ss -tulpn`, `docker ps -a`, and `docker volume ls` verified zero surviving processes, listeners, containers, networks, or volumes.
- **Isolation & Sharing Observations:** `api` properly isolated MongoDB DB (`LibreChat_{{ worktree.dbSlug }}`) and container name (`rt-librechat-{{ run.id }}-api`), but placing `{{ worktree.dbSlug }}` inside `scope: repository` datastore commands broke repository-level sharing across linked worktrees.

## 4. Rubric Breakdown (`10/12`)

- **Capability Decomposition (`2/2`):** Modeled all 11 repository services and 20 environments with clear `compatibleWith` rules, optional credential prerequisites, and `defaultPreset: local`.
- **Env & Endpoints (`2/2`):** Dynamic loopback ports, `DOMAIN_CLIENT`/`DOMAIN_SERVER` origin alignment, ephemeral `LIBRECHAT_TEMP_CREDENTIALS_PATH`, and conditional peer exports.
- **Worktree Isolation (`1/2`):** Correctly parameterized `MONGO_URI` per worktree (`LibreChat_{{ worktree.dbSlug }}`) and `api` container per run (`{{ run.id }}`), but interpolated `{{ worktree.dbSlug }}` inside `scope: repository` `mongo`/`meilisearch` commands, triggering `SERVICE_CONFIG_CHANGED` on `eval-wt-2`.
- **Lifecycle (`1/2`):** Clean `--rm --init` shutdown traps and `worktree.preRemove`, but `scope: repository` vs `worktree.dbSlug` mismatch blocked linked-worktree reuse and `rt-librechat-main-net` survived `stop --all` on `main`.
- **Verification (`2/2`):** Meaningful `api.config` (verifying `serverDomain`, `emailLoginEnabled`, `registrationEnabled`), `api.shell`, and `mongo.ping` checks.
- **Diagnostics (`2/2`):** Fast error recovery across 7 Turn 1 CLI errors, 0 Turn 2 errors, and clean `doctor` health checks.

## 5. Actionable Product & Protocol Findings

- **[worktree-or-lifecycle] `runtree inspect` / `doctor` should warn when a `scope: repository` service interpolates `worktree.*` template variables:** Interpolating `{{ worktree.dbSlug }}` (or `worktree.slug`/`worktree.slot`/`worktree.path`) inside `command`, `env`, or `exports` of a `scope: repository` service guarantees `SERVICE_CONFIG_CHANGED` when any linked worktree attempts to reuse that repository-scoped service. A static lint check in `inspect`/`doctor` would catch this immediately during Turn 1 authoring.
- **[schema-ergonomics] `prerequisites` array-vs-map error recurs (`CONFIG_INVALID: expected object, got array`):** Hit in step 99 (`channel-gateway.environments.local.prerequisites`), matching the same authoring pitfall seen in `mosquitto`, `paperless-ngx`, and `mastodon`.

## 6. Generated `runtree.yaml` (Verbatim)

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: librechat
defaultPreset: local
presets:
  local:
    api: docker-search
    mongo: docker
    meilisearch: docker
routing:
  mode: direct
  host: 127.0.0.1

worktree:
  preRemove:
    - |
      set -eu
      PREFIX="rt-{{ project }}-{{ worktree.dbSlug }}"
      for c in $(docker ps -aq --filter "name=^/$PREFIX-" 2>/dev/null || true); do
        docker rm -f "$c" >/dev/null 2>&1 || true
      done
      NET="$PREFIX-net"
      if docker network inspect "$NET" >/dev/null 2>&1; then
        docker network rm "$NET" >/dev/null 2>&1 || true
      fi

tasks:
  deps:
    scope: worktree
    timeout: 15m
    check: test -d node_modules && test -f node_modules/.package-lock.json
    command: npm ci

  build-packages:
    scope: worktree
    timeout: 15m
    check: |
      test -f packages/data-provider/dist/index.js &&
      test -f packages/data-schemas/dist/index.cjs &&
      test -f packages/api/dist/index.cjs &&
      test -f packages/client/dist/index.cjs &&
      test -f packages/chat/dist/index.cjs
    command: npm run build:packages

  build-client:
    scope: worktree
    timeout: 15m
    check: test -f client/dist/index.html
    command: npm run build:client

  build-channel-gateway:
    scope: worktree
    timeout: 5m
    check: test -f packages/channel-gateway/dist/main.cjs
    command: npm --workspace @librechat/channel-gateway run build

services:
  mongo:
    environments:
      docker:
        scope: repository
        ports:
          mongo: auto
        command: |
          set -eu
          NAME="rt-{{ project }}-{{ worktree.dbSlug }}-mongo"
          VOL="rt-{{ project }}-{{ worktree.dbSlug }}-mongo-data"
          NET="rt-{{ project }}-{{ worktree.dbSlug }}-net"
          cleanup() { docker stop -t 10 "$NAME" >/dev/null 2>&1 || true; }
          trap cleanup INT TERM HUP EXIT
          docker network inspect "$NET" >/dev/null 2>&1 || docker network create "$NET" >/dev/null 2>&1 || true
          docker network inspect "$NET" >/dev/null
          docker rm -f "$NAME" >/dev/null 2>&1 || true
          docker run --rm --init \
            --name "$NAME" \
            --network "$NET" \
            --network-alias mongo \
            -p "127.0.0.1:{{ ports.mongo }}:27017" \
            -v "$VOL:/data/db" \
            docker.io/library/mongo:8.0.20 \
            mongod --noauth &
          PID=$!
          wait "$PID"
        exports:
          uri: "mongodb://127.0.0.1:{{ ports.mongo }}"
          uriParams: ""
          dockerUri: "mongodb://mongo:27017"
          dockerUriParams: ""
          dockerNetwork: "rt-{{ project }}-{{ worktree.dbSlug }}-net"
        ready:
          tcp: "127.0.0.1:{{ ports.mongo }}"
          timeout: 60s
        verify:
          ping:
            command: |
              docker exec "rt-{{ project }}-{{ worktree.dbSlug }}-mongo" \
                mongosh --quiet --eval "const r = db.adminCommand({ ping: 1 }); if (r.ok !== 1) quit(1); print('ok')"
            timeout: 15s

      docker-replica:
        scope: repository
        ports:
          mongo: auto
        command: |
          set -eu
          NAME="rt-{{ project }}-{{ worktree.dbSlug }}-mongo-rs"
          VOL="rt-{{ project }}-{{ worktree.dbSlug }}-mongo-rs-data"
          NET="rt-{{ project }}-{{ worktree.dbSlug }}-net"
          cleanup() { docker stop -t 10 "$NAME" >/dev/null 2>&1 || true; }
          trap cleanup INT TERM HUP EXIT
          docker network inspect "$NET" >/dev/null 2>&1 || docker network create "$NET" >/dev/null 2>&1 || true
          docker network inspect "$NET" >/dev/null
          docker rm -f "$NAME" >/dev/null 2>&1 || true
          docker run --rm --init \
            --name "$NAME" \
            --network "$NET" \
            --network-alias mongo-rs \
            -p "127.0.0.1:{{ ports.mongo }}:27017" \
            -v "$VOL:/data/db" \
            docker.io/library/mongo:8.0.20 \
            mongod --replSet rs0 --bind_ip_all --noauth &
          PID=$!
          for _ in $(seq 1 60); do
            if docker exec "$NAME" mongosh --quiet --eval "quit(db.adminCommand({ping:1}).ok ? 0 : 1)" >/dev/null 2>&1; then
              break
            fi
            sleep 1
          done
          docker exec "$NAME" mongosh --quiet --eval "
            let cfg;
            try { cfg = rs.conf(); } catch (e) {
              if (e.code !== 94) throw e;
              const r = rs.initiate({ _id: 'rs0', members: [{ _id: 0, host: 'mongo-rs:27017' }] });
              if (r.ok !== 1) throw new Error('rs.initiate failed');
              cfg = rs.conf();
            }
            const end = Date.now() + 30000;
            while (!db.hello().isWritablePrimary) {
              if (Date.now() >= end) throw new Error('MongoDB did not become primary');
              sleep(500);
            }
          "
          wait "$PID"
        exports:
          uri: "mongodb://127.0.0.1:{{ ports.mongo }}"
          uriParams: "?replicaSet=rs0&directConnection=true"
          dockerUri: "mongodb://mongo-rs:27017"
          dockerUriParams: "?replicaSet=rs0"
          dockerNetwork: "rt-{{ project }}-{{ worktree.dbSlug }}-net"
        ready:
          command: |
            docker exec "rt-{{ project }}-{{ worktree.dbSlug }}-mongo-rs" \
              mongosh --quiet --eval "quit(db.hello().isWritablePrimary ? 0 : 1)"
          timeout: 90s
        verify:
          primary:
            command: |
              docker exec "rt-{{ project }}-{{ worktree.dbSlug }}-mongo-rs" \
                mongosh --quiet --eval "const h = db.hello(); if (!h.isWritablePrimary || h.setName !== 'rs0') quit(1); print(h.setName)"
            timeout: 15s

      external:
        exports:
          uri: "mongodb://127.0.0.1:27017"
          uriParams: ""

  redis:
    environments:
      docker:
        scope: repository
        ports:
          redis: auto
        command: |
          set -eu
          NAME="rt-{{ project }}-{{ worktree.dbSlug }}-redis"
          NET="rt-{{ project }}-{{ worktree.dbSlug }}-net"
          cleanup() { docker stop -t 10 "$NAME" >/dev/null 2>&1 || true; }
          trap cleanup INT TERM HUP EXIT
          docker network inspect "$NET" >/dev/null 2>&1 || docker network create "$NET" >/dev/null 2>&1 || true
          docker network inspect "$NET" >/dev/null
          docker rm -f "$NAME" >/dev/null 2>&1 || true
          docker run --rm --init \
            --name "$NAME" \
            --network "$NET" \
            --network-alias redis \
            -p "127.0.0.1:{{ ports.redis }}:6379" \
            docker.io/library/redis:7.4-alpine \
            redis-server --save "" --appendonly no &
          PID=$!
          wait "$PID"
        exports:
          enabled: "true"
          cluster: "false"
          singleProcess: "false"
          uri: "redis://127.0.0.1:{{ ports.redis }}"
          dockerUri: "redis://redis:6379"
        ready:
          tcp: "127.0.0.1:{{ ports.redis }}"
          tcpSend: "PING\r\n"
          tcpExpect: "+PONG"
          timeout: 30s

      single:
        scope: worktree
        ports:
          redis: auto
        command: |
          set -eu
          set +u
          BASE_TMP="$TMPDIR"
          set -u
          if [ -n "$BASE_TMP" ]; then
            DIR="$BASE_TMP/rt-{{ project }}-{{ worktree.dbSlug }}-redis-{{ ports.redis }}"
          else
            DIR="/tmp/rt-{{ project }}-{{ worktree.dbSlug }}-redis-{{ ports.redis }}"
          fi
          mkdir -p "$DIR"
          exec redis-server \
            --bind 127.0.0.1 \
            --port "{{ ports.redis }}" \
            --dir "$DIR" \
            --save "" \
            --appendonly no
        exports:
          enabled: "true"
          cluster: "false"
          singleProcess: "false"
          uri: "redis://127.0.0.1:{{ ports.redis }}"
        prerequisites:
          redis-server:
            command: command -v redis-server
            hint: "Install redis-server (e.g. apt install redis-server) or use redis=docker."
        ready:
          tcp: "127.0.0.1:{{ ports.redis }}"
          tcpSend: "PING\r\n"
          tcpExpect: "+PONG"
          timeout: 20s

      cluster:
        scope: repository
        ports:
          node1: 7001
          node2: 7002
          node3: 7003
        command: |
          set -eu
          DIR="/tmp/rt-{{ project }}-redis-cluster"
          cleanup() { bash scripts/redis-mode.sh stop >/dev/null 2>&1 || true; }
          trap cleanup INT TERM
          REDIS_CLUSTER_RUNTIME_DIR="$DIR" bash scripts/redis-mode.sh cluster
          while redis-cli -p 7001 ping >/dev/null 2>&1 &&
                redis-cli -p 7002 ping >/dev/null 2>&1 &&
                redis-cli -p 7003 ping >/dev/null 2>&1; do
            sleep 2
          done
        exports:
          enabled: "true"
          cluster: "true"
          singleProcess: "false"
          uri: "redis://127.0.0.1:7001,redis://127.0.0.1:7002,redis://127.0.0.1:7003"
        prerequisites:
          redis-cluster:
            command: command -v redis-server && command -v redis-cli
            hint: "Install redis-server and redis-tools for local 3-node cluster mode."
        ready:
          command: |
            redis-cli -p 7001 cluster info 2>/dev/null | grep -q "cluster_state:ok"
          timeout: 60s

  meilisearch:
    environments:
      docker:
        scope: repository
        ports:
          http: auto
        command: |
          set -eu
          NAME="rt-{{ project }}-{{ worktree.dbSlug }}-meili"
          VOL="rt-{{ project }}-{{ worktree.dbSlug }}-meili-data"
          NET="rt-{{ project }}-{{ worktree.dbSlug }}-net"
          cleanup() { docker stop -t 10 "$NAME" >/dev/null 2>&1 || true; }
          trap cleanup INT TERM HUP EXIT
          docker network inspect "$NET" >/dev/null 2>&1 || docker network create "$NET" >/dev/null 2>&1 || true
          docker network inspect "$NET" >/dev/null
          docker rm -f "$NAME" >/dev/null 2>&1 || true
          docker run --rm --init \
            --name "$NAME" \
            --network "$NET" \
            --network-alias meilisearch \
            -p "127.0.0.1:{{ ports.http }}:7700" \
            -e "MEILI_ENV=development" \
            -e "MEILI_NO_ANALYTICS=true" \
            -v "$VOL:/meili_data" \
            docker.io/getmeili/meilisearch:v1.35.1 &
          PID=$!
          wait "$PID"
        exports:
          enabled: "true"
          url: "http://127.0.0.1:{{ ports.http }}"
          dockerUrl: "http://meilisearch:7700"
        ready:
          http: "http://127.0.0.1:{{ ports.http }}/health"
          status: 200
          json:
            status: available
          timeout: 45s

  vectordb:
    environments:
      docker:
        scope: repository
        ports:
          pg: auto
        command: |
          set -eu
          NAME="rt-{{ project }}-{{ worktree.dbSlug }}-vectordb"
          VOL="rt-{{ project }}-{{ worktree.dbSlug }}-pgdata"
          NET="rt-{{ project }}-{{ worktree.dbSlug }}-net"
          cleanup() { docker stop -t 10 "$NAME" >/dev/null 2>&1 || true; }
          trap cleanup INT TERM HUP EXIT
          docker network inspect "$NET" >/dev/null 2>&1 || docker network create "$NET" >/dev/null 2>&1 || true
          docker network inspect "$NET" >/dev/null
          docker rm -f "$NAME" >/dev/null 2>&1 || true
          docker run --rm --init \
            --name "$NAME" \
            --network "$NET" \
            --network-alias vectordb \
            -p "127.0.0.1:{{ ports.pg }}:5432" \
            -e "POSTGRES_DB=mydatabase" \
            -e "POSTGRES_USER=myuser" \
            -e "POSTGRES_HOST_AUTH_METHOD=trust" \
            -v "$VOL:/var/lib/postgresql/data" \
            docker.io/pgvector/pgvector:0.8.0-pg15-trixie &
          PID=$!
          wait "$PID"
        exports:
          dockerHost: vectordb
          dockerPort: "5432"
          dockerNetwork: "rt-{{ project }}-{{ worktree.dbSlug }}-net"
          db: mydatabase
          user: myuser
          uri: "postgresql://myuser@127.0.0.1:{{ ports.pg }}/mydatabase"
        ready:
          command: |
            docker exec "rt-{{ project }}-{{ worktree.dbSlug }}-vectordb" \
              pg_isready -U myuser -d mydatabase
          timeout: 60s

  rag:
    environments:
      docker:
        route: true
        dependsOn: [vectordb]
        compatibleWith:
          vectordb: [docker]
        envFiles:
          - path: .env
            required: false
        envPassthrough: [OPENAI_API_KEY, RAG_OPENAI_API_KEY, EMBEDDINGS_PROVIDER]
        prerequisites:
          embeddings-key:
            command: |
              set +u
              test -n "$OPENAI_API_KEY" -o -n "$RAG_OPENAI_API_KEY" || { test -f .env && grep -qE '^(OPENAI_API_KEY|RAG_OPENAI_API_KEY)=.+' .env; }
            hint: "Set OPENAI_API_KEY or RAG_OPENAI_API_KEY (or configure another EMBEDDINGS_PROVIDER) before starting rag=docker."
        command: |
          set -eu
          NAME="rt-{{ project }}-{{ run.id }}-rag"
          NET="{{ services.vectordb.exports.dockerNetwork }}"
          cleanup() { docker stop -t 10 "$NAME" >/dev/null 2>&1 || true; }
          trap cleanup INT TERM HUP EXIT
          docker network inspect "$NET" >/dev/null 2>&1 || docker network create "$NET" >/dev/null 2>&1 || true
          docker network inspect "$NET" >/dev/null
          docker rm -f "$NAME" >/dev/null 2>&1 || true
          set -- \
            -e "DB_HOST={{ services.vectordb.exports.dockerHost }}" \
            -e "DB_PORT={{ services.vectordb.exports.dockerPort }}" \
            -e "POSTGRES_DB={{ services.vectordb.exports.db }}" \
            -e "POSTGRES_USER={{ services.vectordb.exports.user }}" \
            -e "POSTGRES_PASSWORD=" \
            -e "RAG_PORT={{ port }}" \
            -e "RAG_HOST=0.0.0.0"
          set +u
          [ -n "$OPENAI_API_KEY" ] && set -- "$@" -e OPENAI_API_KEY
          [ -n "$RAG_OPENAI_API_KEY" ] && set -- "$@" -e RAG_OPENAI_API_KEY
          [ -n "$EMBEDDINGS_PROVIDER" ] && set -- "$@" -e EMBEDDINGS_PROVIDER
          set -u
          docker run --rm --init \
            --name "$NAME" \
            --network "$NET" \
            --network-alias "$NAME" \
            -p "127.0.0.1:{{ port }}:{{ port }}" \
            "$@" \
            registry.librechat.ai/librechat-ai/librechat-rag-api-dev-lite:latest &
          PID=$!
          wait "$PID"
        exports:
          dockerUrl: "http://rt-{{ project }}-{{ run.id }}-rag:{{ port }}"
          dockerPort: "{{ port }}"
        ready:
          http: "{{ origin }}/health"
          status: 200
          timeout: 90s

  api:
    environments:
      docker: &api_docker_base
        route: true
        stopTimeout: 20s
        dependsOn: [mongo]
        compatibleWith:
          mongo: [docker, docker-replica]
          redis: [docker]
          meilisearch: [docker]
          rag: [docker]
        envFiles:
          - path: .env
            required: false
        envPassthrough: [OPENAI_API_KEY, ANTHROPIC_API_KEY, GOOGLE_KEY, MEILI_MASTER_KEY]
        env:
          DOCKER_NET: "{{ services.mongo.exports.dockerNetwork }}"
          MONGO_URI: "{{ services.mongo.exports.dockerUri }}/LibreChat_{{ worktree.dbSlug }}{{ services.mongo.exports.dockerUriParams }}"
          USE_REDIS: "{{ services.redis?.exports.enabled ?? 'false' }}"
          USE_REDIS_CLUSTER: "{{ services.redis?.exports.cluster ?? 'false' }}"
          USE_REDIS_STREAMS: "{{ services.redis?.exports.enabled ?? 'false' }}"
          SCHEDULES_SINGLE_PROCESS: "{{ services.redis?.exports.singleProcess ?? 'true' }}"
          REDIS_URI: "{{ services.redis?.exports.dockerUri ?? null }}"
          SEARCH: "{{ services.meilisearch?.exports.enabled ?? 'false' }}"
          MEILI_HOST: "{{ services.meilisearch?.exports.dockerUrl ?? null }}"
          RAG_API_URL: "{{ services.rag?.exports.dockerUrl ?? null }}"
          RAG_PORT: "{{ services.rag?.exports.dockerPort ?? null }}"
          ADMIN_PANEL_URL: "{{ services.admin?.origin ?? null }}"
        command: |
          set -eu
          NAME="rt-{{ project }}-{{ run.id }}-api"
          cleanup() { docker stop -t 10 "$NAME" >/dev/null 2>&1 || true; }
          trap cleanup INT TERM HUP EXIT
          docker network inspect "$DOCKER_NET" >/dev/null 2>&1 || docker network create "$DOCKER_NET" >/dev/null 2>&1 || true
          docker network inspect "$DOCKER_NET" >/dev/null
          docker rm -f "$NAME" >/dev/null 2>&1 || true
          set -- \
            -e "HOST=0.0.0.0" \
            -e "PORT={{ port }}" \
            -e "TRUST_PROXY=0" \
            -e "DOMAIN_CLIENT={{ origin }}" \
            -e "DOMAIN_SERVER={{ origin }}" \
            -e MONGO_URI \
            -e "LIBRECHAT_TEMP_CREDENTIALS_PATH=/app/data/.env.temp" \
            -e "ALLOW_REGISTRATION=true" \
            -e "ALLOW_EMAIL_LOGIN=true" \
            -e "NO_INDEX=true" \
            -e USE_REDIS \
            -e USE_REDIS_CLUSTER \
            -e USE_REDIS_STREAMS \
            -e SCHEDULES_SINGLE_PROCESS \
            -e SEARCH
          set +u
          [ -n "$REDIS_URI" ] && set -- "$@" -e REDIS_URI
          [ -n "$MEILI_HOST" ] && set -- "$@" -e MEILI_HOST
          [ -n "$MEILI_MASTER_KEY" ] && set -- "$@" -e MEILI_MASTER_KEY
          [ -n "$RAG_API_URL" ] && set -- "$@" -e RAG_API_URL
          [ -n "$RAG_PORT" ] && set -- "$@" -e RAG_PORT
          [ -n "$ADMIN_PANEL_URL" ] && set -- "$@" -e ADMIN_PANEL_URL
          [ -n "$OPENAI_API_KEY" ] && set -- "$@" -e OPENAI_API_KEY
          [ -n "$ANTHROPIC_API_KEY" ] && set -- "$@" -e ANTHROPIC_API_KEY
          [ -n "$GOOGLE_KEY" ] && set -- "$@" -e GOOGLE_KEY
          set -u
          docker run --rm --init \
            --name "$NAME" \
            --network "$DOCKER_NET" \
            --network-alias "$NAME" \
            -p "127.0.0.1:{{ port }}:{{ port }}" \
            "$@" \
            -v "rt-{{ project }}-{{ worktree.dbSlug }}-api-data:/app/data" \
            registry.librechat.ai/librechat-ai/librechat-dev:latest &
          PID=$!
          wait "$PID"
        exports:
          dockerUrl: "http://rt-{{ project }}-{{ run.id }}-api:{{ port }}"
          dockerNetwork: "{{ services.mongo.exports.dockerNetwork }}"
        ready:
          http: "{{ origin }}/readyz"
          status: 200
          bodyContains: OK
          timeout: 120s
        verify:
          config:
            http: "{{ origin }}/api/config"
            status: 200
            json:
              serverDomain: "{{ origin }}"
              appTitle: LibreChat
              emailLoginEnabled: true
              registrationEnabled: true
          shell:
            http: "{{ origin }}/"
            status: 200
            bodyContains: "LibreChat"

      docker-search:
        <<: *api_docker_base
        dependsOn: [mongo, meilisearch]

      docker-full:
        <<: *api_docker_base
        dependsOn: [mongo, redis, meilisearch]

      local: &api_host_base
        route:
          host: 127.0.0.1
          bindHost: 127.0.0.1
        prepare: [deps, build-packages, build-client]
        dependsOn: [mongo]
        envFiles:
          - path: .env
            required: false
        env:
          NODE_ENV: production
          HOST: 127.0.0.1
          TRUST_PROXY: "0"
          DOMAIN_CLIENT: "{{ origin }}"
          DOMAIN_SERVER: "{{ origin }}"
          MONGO_URI: "{{ services.mongo.exports.uri }}/LibreChat_{{ worktree.dbSlug }}{{ services.mongo.exports.uriParams }}"
          LIBRECHAT_TEMP_CREDENTIALS_PATH: "api/data/rt-{{ worktree.slug }}/.env.temp"
          ALLOW_REGISTRATION: "true"
          ALLOW_EMAIL_LOGIN: "true"
          NO_INDEX: "true"
          USE_REDIS: "{{ services.redis?.exports.enabled ?? 'false' }}"
          USE_REDIS_CLUSTER: "{{ services.redis?.exports.cluster ?? 'false' }}"
          USE_REDIS_STREAMS: "{{ services.redis?.exports.enabled ?? 'false' }}"
          SCHEDULES_SINGLE_PROCESS: "{{ services.redis?.exports.singleProcess ?? 'true' }}"
          REDIS_URI: "{{ services.redis?.exports.uri ?? null }}"
          SEARCH: "{{ services.meilisearch?.exports.enabled ?? 'false' }}"
          MEILI_HOST: "{{ services.meilisearch?.exports.url ?? null }}"
          RAG_API_URL: "{{ services.rag?.origin ?? null }}"
          RAG_PORT: "{{ services.rag?.port ?? null }}"
          ADMIN_PANEL_URL: "{{ services.admin?.origin ?? null }}"
        command: node api/server/index.js
        ready:
          http: "{{ origin }}/readyz"
          status: 200
          bodyContains: OK
          timeout: 120s
        verify:
          config:
            http: "{{ origin }}/api/config"
            status: 200
            json:
              serverDomain: "{{ origin }}"
              appTitle: LibreChat
              emailLoginEnabled: true
              registrationEnabled: true
          shell:
            http: "{{ origin }}/"
            status: 200
            bodyContains: "LibreChat"

      dev:
        <<: *api_host_base
        env:
          NODE_ENV: development
          HOST: 127.0.0.1
          TRUST_PROXY: "0"
          DOMAIN_CLIENT: "{{ origin }}"
          DOMAIN_SERVER: "{{ origin }}"
          MONGO_URI: "{{ services.mongo.exports.uri }}/LibreChat_{{ worktree.dbSlug }}{{ services.mongo.exports.uriParams }}"
          LIBRECHAT_TEMP_CREDENTIALS_PATH: "api/data/rt-{{ worktree.slug }}/.env.temp"
          ALLOW_REGISTRATION: "true"
          ALLOW_EMAIL_LOGIN: "true"
          NO_INDEX: "true"
          USE_REDIS: "{{ services.redis?.exports.enabled ?? 'false' }}"
          USE_REDIS_CLUSTER: "{{ services.redis?.exports.cluster ?? 'false' }}"
          USE_REDIS_STREAMS: "{{ services.redis?.exports.enabled ?? 'false' }}"
          SCHEDULES_SINGLE_PROCESS: "{{ services.redis?.exports.singleProcess ?? 'true' }}"
          REDIS_URI: "{{ services.redis?.exports.uri ?? null }}"
          SEARCH: "{{ services.meilisearch?.exports.enabled ?? 'false' }}"
          MEILI_HOST: "{{ services.meilisearch?.exports.url ?? null }}"
          RAG_API_URL: "{{ services.rag?.origin ?? null }}"
          RAG_PORT: "{{ services.rag?.port ?? null }}"
          ADMIN_PANEL_URL: "{{ services.admin?.origin ?? null }}"
        command: npx nodemon api/server/index.js

      experimental:
        <<: *api_host_base
        command: node api/server/experimental.js
        env:
          NODE_ENV: production
          HOST: 127.0.0.1
          TRUST_PROXY: "0"
          CLUSTER_WORKERS: "2"
          DOMAIN_CLIENT: "{{ origin }}"
          DOMAIN_SERVER: "{{ origin }}"
          MONGO_URI: "{{ services.mongo.exports.uri }}/LibreChat_{{ worktree.dbSlug }}{{ services.mongo.exports.uriParams }}"
          LIBRECHAT_TEMP_CREDENTIALS_PATH: "api/data/rt-{{ worktree.slug }}/.env.temp"
          ALLOW_REGISTRATION: "true"
          ALLOW_EMAIL_LOGIN: "true"
          NO_INDEX: "true"
          USE_REDIS: "{{ services.redis?.exports.enabled ?? 'false' }}"
          USE_REDIS_CLUSTER: "{{ services.redis?.exports.cluster ?? 'false' }}"
          USE_REDIS_STREAMS: "{{ services.redis?.exports.enabled ?? 'false' }}"
          SCHEDULES_SINGLE_PROCESS: "{{ services.redis?.exports.singleProcess ?? 'true' }}"
          REDIS_URI: "{{ services.redis?.exports.uri ?? null }}"
          SEARCH: "{{ services.meilisearch?.exports.enabled ?? 'false' }}"
          MEILI_HOST: "{{ services.meilisearch?.exports.url ?? null }}"
          RAG_API_URL: "{{ services.rag?.origin ?? null }}"
          RAG_PORT: "{{ services.rag?.port ?? null }}"
          ADMIN_PANEL_URL: "{{ services.admin?.origin ?? null }}"

  client:
    environments:
      dev:
        dir: client
        route:
          host: 127.0.0.1
          bindHost: 127.0.0.1
        prepare: [deps, build-packages]
        requires: [api]
        env:
          HOST: 127.0.0.1
          BACKEND_PORT: "{{ services.api.port }}"
        command: npx vite --host 127.0.0.1 --port {{ port }} --strictPort
        ready:
          http: "{{ origin }}/"
          status: 200
          bodyContains: "LibreChat"
          timeout: 60s
        verify:
          proxy-config:
            http: "{{ origin }}/api/config"
            status: 200
            json:
              appTitle: LibreChat
              serverDomain: "{{ services.api.origin }}"

  admin:
    environments:
      docker:
        route: true
        dependsOn: [api]
        compatibleWith:
          api: [docker, docker-search, docker-full]
        envFiles:
          - path: .env
            required: false
        envPassthrough: [ADMIN_PANEL_SESSION_SECRET, ADMIN_PANEL_SESSION_COOKIE_SECURE]
        prerequisites:
          session-secret:
            command: |
              set +u
              test -n "$ADMIN_PANEL_SESSION_SECRET" || { test -f .env && grep -qE '^ADMIN_PANEL_SESSION_SECRET=.+' .env; }
            hint: "Set ADMIN_PANEL_SESSION_SECRET in .env or caller env; admin-panel refuses to start without SESSION_SECRET."
        command: |
          set -eu
          set +u
          SECRET="$ADMIN_PANEL_SESSION_SECRET"
          COOKIE_SECURE="$ADMIN_PANEL_SESSION_COOKIE_SECURE"
          set -u
          if [ -z "$SECRET" ]; then
            echo "ADMIN_PANEL_SESSION_SECRET is required (set in .env or caller env)" >&2
            exit 1
          fi
          export SESSION_SECRET="$SECRET"
          if [ -n "$COOKIE_SECURE" ]; then
            export SESSION_COOKIE_SECURE="$COOKIE_SECURE"
          else
            export SESSION_COOKIE_SECURE="false"
          fi
          NAME="rt-{{ project }}-{{ run.id }}-admin"
          NET="{{ services.api.exports.dockerNetwork }}"
          cleanup() { docker stop -t 10 "$NAME" >/dev/null 2>&1 || true; }
          trap cleanup INT TERM HUP EXIT
          docker rm -f "$NAME" >/dev/null 2>&1 || true
          docker run --rm --init \
            --name "$NAME" \
            --network "$NET" \
            -p "127.0.0.1:{{ port }}:3000" \
            -e "PORT=3000" \
            -e SESSION_SECRET \
            -e "API_SERVER_URL={{ services.api.exports.dockerUrl }}" \
            -e "VITE_API_BASE_URL={{ services.api.origin }}" \
            -e SESSION_COOKIE_SECURE \
            registry.librechat.ai/librechat-ai/librechat-admin-panel:latest &
          PID=$!
          wait "$PID"
        ready:
          http: "{{ origin }}/"
          status: 200
          timeout: 60s

  discord-worker:
    environments:
      local:
        prepare: [deps, build-packages]
        dependsOn: [mongo, redis, api]
        compatibleWith:
          redis: [single, docker, cluster]
        envFiles:
          - path: .env
            required: false
        env:
          NODE_ENV: production
          MONGO_URI: "{{ services.mongo.exports.uri }}/LibreChat_{{ worktree.dbSlug }}{{ services.mongo.exports.uriParams }}"
          USE_REDIS: "true"
          USE_REDIS_STREAMS: "true"
          USE_REDIS_CLUSTER: "{{ services.redis.exports.cluster }}"
          REDIS_URI: "{{ services.redis.exports.uri }}"
          AGENT_TRIGGERS_SELF_URL: "{{ services.api.origin }}"
          PORT: "{{ services.api.port }}"
        command: node api/server/discord-worker.js

  channel-gateway:
    environments:
      local:
        dir: packages/channel-gateway
        route:
          host: 127.0.0.1
          bindHost: 127.0.0.1
        prepare: [deps, build-packages, build-channel-gateway]
        requires: [api]
        compatibleWith:
          api: [docker, docker-search, docker-full, local, dev, experimental]
        envFiles:
          - path: .env
            required: false
        envPassthrough:
          - CHANNEL_SERVICE_TOKEN
          - CHANNEL_TENANT_ID
          - CHANNEL_ID
          - SLACK_APP_TOKEN
          - DISCORD_SERVICE_TOKEN
          - CHANNEL_PROVIDER
          - METRICS_SECRET
        prerequisites:
          channel-token:
            command: |
              set +u
              test -n "$CHANNEL_SERVICE_TOKEN" -o -n "$DISCORD_SERVICE_TOKEN"
            hint: "Set CHANNEL_SERVICE_TOKEN (Slack) or DISCORD_SERVICE_TOKEN (Discord) to run the channel gateway."
        env:
          LIBRECHAT_INTERNAL_URL: "{{ services.api.origin }}"
        command: node dist/main.cjs

  exhibit:
    environments:
      local:
        route:
          host: 127.0.0.1
          bindHost: 127.0.0.1
        prepare: [deps, build-packages]
        env:
          EXHIBIT_PORT: "{{ port }}"
        command: node e2e/exhibit/serve.mts
        ready:
          http: "{{ origin }}/panel/"
          status: 200
          timeout: 30s
```
