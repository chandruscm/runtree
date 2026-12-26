---
protocol_version: 1
protocol_commit: 4256e917cce4ea0ba4825e046414f85259039c70
trial_id: "a118712b"
date: "2026-12-26"
project: "librechat"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: "2026-12-25_librechat_antigravity-gemini-helium-high-55787c36.md"
baseline_runtree_commit: "8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913"
repo_url: "https://github.com/LibreChat-AI/LibreChat"
repo_commit: "f445c04b73675af84b80c66b4fa9c62a919620a8"
repo_license: "MIT"

runtree_version: "0.2.0"
runtree_commit: "4256e917cce4ea0ba4825e046414f85259039c70"
runtree_dirty: false
binary_sha256: "faae910abcdcc1b62faae109afccf606d5459d0f055020334a87294be73f9225"
config_sha256: "4e5c0045304534ab4d8637a27b5dfaf170460329be41e97e2ff90c632374fdd7"
replayable: false
preset: "local"
selections: {"api": "docker", "meili": "docker", "mongo": "docker", "redis": "off"}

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
  turn1_setup: 695.8948
  turn2_presets: 49.7407
  total_agent_setup: 745.6355
  cold_start: 13.7591
  second_worktree_start: 25.2279

tokens:
  input: 524455
  cache_read: 12920061
  output: 70888
  thinking: 32497
  total: 595343

activity:
  agent_turns: 2
  total_tool_calls: 101
  runtree_cli_calls: 110
  runtree_cli_errors: 6

verification:
  main_configured: 4
  main_passed: 4
  linked_configured: 4
  linked_passed: 4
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

## 1. Trial Context & Host Baseline

- **Project:** LibreChat (`https://github.com/LibreChat-AI/LibreChat` @ `f445c04b73675af84b80c66b4fa9c62a919620a8`, MIT, Tier 4)
- **Baseline:** Round 3 [`55787c36`](2026-12-25_librechat_antigravity-gemini-helium-high-55787c36.md) (`8e6f94a`, Gate 4 FAIL due to `wt rm --force` orphan containers)
- **Host:** Ubuntu 24.04.5 LTS (`x86_64`), 4 vCPUs, 15.64 GiB RAM, 36 GiB free disk, Docker `29.10.0`, Compose `v5.8.0`
- **Phase 0 Bootstrap (untimed):** Node `24.24.0`, `npm 11.21.3`; pre-pulled `mongo:8.0.20`, `meilisearch:v1.35.1`, `redis:7.4-alpine`, `pgvector:0.8.0-pg15-trixie`, and `registry.librechat.ai/librechat-ai/librechat-dev:latest`.

## 2. Setup Agent Execution & Audit

- **Harness / Model:** Antigravity CLI (`agy 1.6.1`), `gemini-helium-high` (`thinking_level: high`).
- **Turn 1 (`695.89s`):** Authored `runtree.yaml` modeling containerized and source `api`/`client`, `mongo` (`docker`/`replica`), `meili`, `redis` (`off`/`local`/`docker`/`cluster`), `rag`, and `admin`, resolved Meilisearch `nofile` limits, verified live, cleaned active runs (`docker ps -a` empty), and deferred presets.
- **Turn 2 (`49.74s`):** Added `defaultPreset: local` (`api=docker`, `meili=docker`, `mongo=docker`, `redis=off`), verified `4/4` checks, proved local email registration + login + `/api/user` + logout without any paid inference key, deleted synthetic test user, and stopped all containers.
- **Audit (`audit_agy.py`):** Passed cleanly (`auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `0` violations). Cumulative `--conversation` token accounting: `595,343` total tokens (`524,455` input, `70,888` output, `32,497` thinking, `12,920,061` cache_read), `101` tool calls, `110` runtree CLI calls, `6` CLI errors.
- **Organic `v0.2.0` Adoption:** Used `{{ worktree.dataDir }}` and `prepare` tasks.

## 3. Verification Gates (Gates 1–4)

- **Gate 1 (Source & Config Safety — PASS):** `git status --porcelain` showed only `?? runtree.yaml`; `git diff` empty; `explain --json` valid; `config_sha256` `4e5c0045304534ab4d8637a27b5dfaf170460329be41e97e2ff90c632374fdd7`.
- **Gate 2 (Main Cold Start & Independent Oracle — PASS):** After `stop --all` and `daemon stop`, cold start succeeded in `13.76s` (run `1c7286b97478`: `api` `http://127.0.0.1:4286`, `meili` `http://127.0.0.1:4285`, `mongo` `4287`). `verify --json` passed `4/4` (`api.config`, `api.health`, `api.html`, `meili.health`). Independent oracle confirmed `/health` HTTP 200, `/api/config` (`emailLoginEnabled: true`, `registrationEnabled: true`), Meilisearch `{"status":"available"}`, and full disposable local account registration (`main@eval.local`), login, and `/api/user`.
- **Gate 3 (Concurrent Linked Worktree — PASS):** `wt new eval-wt-2` + `start -w eval-wt-2` succeeded in `25.23s` (run `def82d61b8f5`: `api` `http://127.0.0.1:4289`, `meili` `http://127.0.0.1:4288`, `mongo` `4290`). Both stacks passed `4/4` verify checks simultaneously. Registered `wt2@eval.local` on `eval-wt-2`, confirmed cross-worktree login with `main@eval.local` on `eval-wt-2` returned HTTP `404`, and verified direct `mongosh` queries returned only `[ { email: 'main@eval.local' } ]` on port `4287` and `[ { email: 'wt2@eval.local' } ]` on port `4290`. Simultaneous browser verification (`browser` subagent `Model: flash`) rendered `Sign in to LibreChat` cleanly on both `127.0.0.1:4286/login` and `127.0.0.1:4289/login` with zero console errors. Both checkouts remained git-clean.
- **Gate 4 (Clean Teardown — PASS; Round 3 P0 Fix Verified):** `wt rm eval-wt-2 --force` immediately stopped and removed all 3 `eval-wt-2` containers (`rt-librechat-def82d61b8f5-api`, `rt-librechat-eval-wt-2-mongo`, `rt-librechat-eval-wt-2-meili`) while keeping `main`'s 3 containers alive — confirming the `v0.2.0` fix for Round 3's Gate 4 failure (`55787c36`). `stop --all` and `daemon stop` left zero surviving containers, PIDs, or listeners.

## 4. Non-Gating `v0.2.0` `runtree ci` Smoke Probe

- `runtree ci --json` passed in `28.88s` (`exitCode: 0`, `startupDurationMs: 22492`, `verifyDurationMs: 29`, `4/4` checks passed, zero leftover containers).

## 5. Product Findings & Gaps

1. **Round 3 `wt rm --force` orphan-container P0 FIXED (`v0.2.0` win):** Second confirmed flip from Round 3 Gate 4 FAIL to Round 4 4/4 PASS (`wt rm --force` stopped all linked-worktree Docker containers cleanly before directory removal).

### Rubric Justification (12/12)
- **Capability decomposition (2/2):** Full LibreChat stack (containerized + source modes, optional Redis/RAG/admin) with `defaultPreset: local`.
- **Env & endpoints (2/2):** Dynamic loopback ports with local auth enabled out of the box and zero paid API keys required.
- **Worktree isolation (2/2):** Per-worktree `{{ worktree.dataDir }}`, MongoDB, and Meilisearch containers proven via cross-worktree auth 404 and direct `mongosh` inspection.
- **Lifecycle (2/2):** Zero-orphan `wt rm --force` + `stop --all` + passing `runtree ci`.
- **Verification (2/2):** 4 substantive checks including `emailLoginEnabled` JSON assertion and Meilisearch health.
- **Diagnostics (2/2):** Complete URLs, readiness probes, and structured logs.

## 6. Authored `runtree.yaml`

Verbatim secret-free `runtree.yaml` authored by the Setup Agent (SHA-256 verified against `config_sha256`). Replay requires Docker (`librechat-dev:latest`, `mongo:8.0.20`, `meilisearch:v1.35.1`).

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: librechat

routing:
  mode: direct
  host: 127.0.0.1

notes:
  - Primary live-ready stack uses pre-pulled Docker images (`api=docker mongo=docker`) with dynamic loopback ports and data isolated under `{{ worktree.dataDir }}`.
  - Source-based environments (`api=local`, `api=dev`, `api=experimental`, `client=dev`) run host Node.js scripts and auto-prepare `node_modules` and `dist` bundles via `tasks.deps` and `tasks.build-frontend` (availability checks only).
  - "`docker-compose.yml` is not wrapped directly because it hardcodes `container_name`, binds `${PORT}:${PORT}` on `0.0.0.0`, and mounts `./.env` and repo-local data directories."
  - "Excluded variants: `deploy-compose.yml` (fixed ports 80/443, nginx ingress, unpulled `librechat-dev-api` image), `docker-compose.channels.yml` / `docker-compose.slack-workspaces.yml` (requires public HTTPS origins, Slack tokens, unpulled gateway image), `docker-compose.discord.yml` / `npm run discord:worker` (requires Discord Developer Portal app, `DISCORD_SERVICE_TOKEN` >= 32 chars, unpulled gateway image), `docker-compose.langfuse-fanout.yml` (requires `LANGFUSE_FANOUT_CENTRAL_AUTH_HEADER` and unpulled collector image / local build), and `redis-config/start-redis-tls.sh` (hardcoded author macOS path)."
  - "`redis=off` and `meili=off` are configuration-only environments required in `api`'s `dependsOn: [mongo, redis, meili]` so `redis` and `meili` always start before `api` on a cold start (runtree's current DFS `startupOrder` otherwise starts unrelated optional roots after `api` passes readiness, causing `waitForKeyvRedisClient()` to time out and `indexSync` to miss Meilisearch)."
  - "`rag=docker` requires embeddings credentials (e.g. `OPENAI_API_KEY` or `RAG_OPENAI_API_KEY` for default `EMBEDDINGS_PROVIDER=openai`, or another configured provider) in `.env` or the caller environment."

prerequisites:
  docker:
    environments: [docker, replica]
    command: docker info >/dev/null 2>&1
    hint: Start Docker Engine before launching containerized services.
  node:
    environments: [local, dev, experimental]
    command: command -v node >/dev/null 2>&1 && command -v npm >/dev/null 2>&1
    hint: Install Node.js 24+ and npm for host-based API/client environments.
  redis:
    environments: [local, cluster]
    command: command -v redis-server >/dev/null 2>&1 && command -v redis-cli >/dev/null 2>&1
    hint: Install redis-server and redis-cli (or select `redis=docker`).

x-env-file: &env_file
  - path: .env
    required: false
    secret: true

x-api-secrets: &api_secrets
  - CREDS_KEY
  - CREDS_IV
  - JWT_SECRET
  - JWT_REFRESH_SECRET
  - MEILI_MASTER_KEY
  - OPENAI_API_KEY
  - RAG_OPENAI_API_KEY
  - REDIS_PASSWORD

x-api-env: &api_env
  HOST: "127.0.0.1"
  TRUST_PROXY: "0"
  MONGO_URI: "{{ services.mongo.exports.uri }}"
  DOMAIN_CLIENT: "{{ services.client?.origin ?? origin }}"
  DOMAIN_SERVER: "{{ origin }}"
  LIBRECHAT_TEMP_CREDENTIALS_PATH: "{{ worktree.dataDir }}/api/.env.temp"
  SEARCH: "{{ services.meili.exports.search }}"
  MEILI_HOST: "{{ services.meili.exports.host ?? null }}"
  USE_REDIS: "{{ services.redis.exports.useRedis ?? null }}"
  USE_REDIS_CLUSTER: "{{ services.redis.exports.cluster ?? null }}"
  REDIS_URI: "{{ services.redis.exports.uri ?? null }}"
  SCHEDULES_SINGLE_PROCESS: "{{ services.redis.exports.singleProcess }}"
  RAG_API_URL: "{{ services.rag?.origin ?? null }}"
  ADMIN_PANEL_URL: "{{ services.admin?.origin ?? null }}"
  ALLOW_EMAIL_LOGIN: "${ALLOW_EMAIL_LOGIN:-true}"
  ALLOW_REGISTRATION: "${ALLOW_REGISTRATION:-true}"
  ALLOW_UNVERIFIED_EMAIL_LOGIN: "${ALLOW_UNVERIFIED_EMAIL_LOGIN:-true}"

x-api-verify: &api_verify
  health:
    http: "{{ origin }}/health"
    status: 200
    bodyContains: "OK"
  config:
    http: "{{ origin }}/api/config"
    status: 200
    json:
      appTitle:
        $nonEmpty: true
      emailLoginEnabled: true
  html:
    http: "{{ origin }}/"
    status: 200
    bodyContains: "<div id=\"root\">"

x-api-ready: &api_ready
  http: "{{ internalUrl }}/readyz"
  status: 200
  timeout: 60s
  interval: 1s

tasks:
  deps:
    scope: worktree
    timeout: 10m
    check: test -d node_modules
    command: npm ci --no-audit
  build-frontend:
    scope: worktree
    timeout: 10m
    check: test -f client/dist/index.html -a -d packages/data-provider/dist -a -d packages/data-schemas/dist -a -d packages/api/dist -a -d packages/client/dist -a -d packages/chat/dist
    command: npm run frontend
  meili-key:
    scope: worktree
    timeout: 30s
    check: test -s "{{ worktree.dataDir }}/meili/master-key"
    command: |
      set -eu
      key_file="{{ worktree.dataDir }}/meili/master-key"
      mkdir -p "$(dirname "$key_file")"
      umask 077
      node -e "console.log(require('crypto').randomBytes(24).toString('hex'))" > "$key_file"

defaultPreset: local

presets:
  local:
    api: docker
    mongo: docker
    meili: docker
    redis: off

services:
  mongo:
    environments:
      docker:
        scope: worktree
        ports: [mongo]
        exports:
          uri: "mongodb://127.0.0.1:{{ ports.mongo }}/LibreChat"
        command: |
          set -eu
          name="rt-{{ project }}-{{ worktree.slug }}-mongo"
          data="{{ worktree.dataDir }}/mongo"
          mkdir -p "$data"
          cleanup() { docker stop -t 10 "$name" >/dev/null 2>&1 || true; }
          trap cleanup INT TERM EXIT
          docker rm -f "$name" >/dev/null 2>&1 || true
          docker run --rm --name "$name" --network host \
            --ulimit nofile=65536:65536 \
            --user "$(id -u):$(id -g)" \
            --label "com.runtree.project={{ project }}" \
            --label "com.runtree.worktree={{ worktree.slug }}" \
            -v "$data:/data/db" \
            docker.io/library/mongo:8.0.20 \
            mongod --noauth --bind_ip 127.0.0.1 --port "{{ ports.mongo }}" &
          pid=$!
          wait "$pid"
        ready:
          command: |
            docker exec "rt-{{ project }}-{{ worktree.slug }}-mongo" \
              mongosh --quiet --host 127.0.0.1 --port "{{ ports.mongo }}" \
              --eval "quit(db.adminCommand({ping:1}).ok ? 0 : 1)"
          timeout: 30s
          interval: 500ms

      replica:
        scope: worktree
        ports: [mongo]
        exports:
          uri: "mongodb://127.0.0.1:{{ ports.mongo }}/LibreChat?replicaSet=rs0"
        command: |
          set -eu
          name="rt-{{ project }}-{{ worktree.slug }}-mongo-rs"
          data="{{ worktree.dataDir }}/mongo-replica"
          mkdir -p "$data"
          cleanup() { docker stop -t 10 "$name" >/dev/null 2>&1 || true; }
          trap cleanup INT TERM EXIT
          docker rm -f "$name" >/dev/null 2>&1 || true
          docker run --rm --name "$name" --network host \
            --ulimit nofile=65536:65536 \
            --user "$(id -u):$(id -g)" \
            --label "com.runtree.project={{ project }}" \
            --label "com.runtree.worktree={{ worktree.slug }}" \
            -v "$data:/data/db" \
            docker.io/library/mongo:8.0.20 \
            mongod --noauth --replSet rs0 --bind_ip 127.0.0.1 --port "{{ ports.mongo }}" &
          pid=$!
          # Wait briefly for mongod, then idempotently initialize single-node rs0 on the dynamic port.
          i=0
          while [ "$i" -lt 60 ]; do
            if docker exec "$name" mongosh --quiet --host 127.0.0.1 --port "{{ ports.mongo }}" \
              --eval "quit(db.adminCommand({ping:1}).ok ? 0 : 1)" >/dev/null 2>&1; then
              docker exec "$name" mongosh --quiet --host 127.0.0.1 --port "{{ ports.mongo }}" \
                --eval "try { rs.conf(); } catch (e) { if (e.code !== 94) throw e; rs.initiate({_id:'rs0',members:[{_id:0,host:'127.0.0.1:{{ ports.mongo }}'}]}); }" >/dev/null
              break
            fi
            kill -0 "$pid" 2>/dev/null || break
            i=$((i + 1))
            sleep 0.5
          done
          wait "$pid"
        ready:
          command: |
            docker exec "rt-{{ project }}-{{ worktree.slug }}-mongo-rs" \
              mongosh --quiet --host 127.0.0.1 --port "{{ ports.mongo }}" \
              --eval "quit(db.hello().isWritablePrimary ? 0 : 1)"
          timeout: 45s
          interval: 500ms

      external:
        envFiles: *env_file
        secrets: [MONGO_URI]
        exports:
          uri: "${MONGO_URI:-mongodb://127.0.0.1:27017/LibreChat}"

  redis:
    environments:
      off:
        exports:
          useRedis: null
          cluster: null
          uri: null
          host: null
          port: null
          singleProcess: "true"

      local:
        scope: worktree
        ports: [redis]
        exports:
          uri: "redis://127.0.0.1:{{ ports.redis }}"
          host: "127.0.0.1"
          port: "{{ ports.redis }}"
          useRedis: "true"
          cluster: "false"
          singleProcess: "false"
        command: |
          set -eu
          data="{{ worktree.dataDir }}/redis"
          mkdir -p "$data"
          exec redis-server --bind 127.0.0.1 --port "{{ ports.redis }}" --dir "$data" --save "" --appendonly no
        ready:
          tcp: "127.0.0.1:{{ ports.redis }}"
          tcpSend: "PING\r\n"
          tcpExpect: "+PONG"
          timeout: 15s
          interval: 250ms

      docker:
        scope: worktree
        ports: [redis]
        exports:
          uri: "redis://127.0.0.1:{{ ports.redis }}"
          host: "127.0.0.1"
          port: "{{ ports.redis }}"
          useRedis: "true"
          cluster: "false"
          singleProcess: "false"
        command: |
          set -eu
          name="rt-{{ project }}-{{ worktree.slug }}-redis"
          cleanup() { docker stop -t 5 "$name" >/dev/null 2>&1 || true; }
          trap cleanup INT TERM EXIT
          docker rm -f "$name" >/dev/null 2>&1 || true
          docker run --rm --name "$name" --network host \
            --user "$(id -u):$(id -g)" \
            --label "com.runtree.project={{ project }}" \
            --label "com.runtree.worktree={{ worktree.slug }}" \
            docker.io/library/redis:7.4-alpine \
            redis-server --bind 127.0.0.1 --port "{{ ports.redis }}" --save "" --appendonly no &
          pid=$!
          wait "$pid"
        ready:
          tcp: "127.0.0.1:{{ ports.redis }}"
          tcpSend: "PING\r\n"
          tcpExpect: "+PONG"
          timeout: 20s
          interval: 500ms

      cluster:
        scope: worktree
        ports: [node1, node2, node3, bus1, bus2, bus3]
        exports:
          uri: "redis://127.0.0.1:{{ ports.node1 }},redis://127.0.0.1:{{ ports.node2 }},redis://127.0.0.1:{{ ports.node3 }}"
          host: "127.0.0.1"
          port: "{{ ports.node1 }}"
          useRedis: "true"
          cluster: "true"
          singleProcess: "false"
        command: |
          set -eu
          base="{{ worktree.dataDir }}/redis-cluster"
          mkdir -p "$base/n1" "$base/n2" "$base/n3"
          rm -f "$base/n1/nodes.conf" "$base/n2/nodes.conf" "$base/n3/nodes.conf"
          cleanup() {
            for p in "{{ ports.node1 }}" "{{ ports.node2 }}" "{{ ports.node3 }}"; do
              redis-cli -h 127.0.0.1 -p "$p" SHUTDOWN NOSAVE >/dev/null 2>&1 || true
            done
          }
          trap cleanup INT TERM EXIT
          redis-server --bind 127.0.0.1 --port "{{ ports.node1 }}" --cluster-port "{{ ports.bus1 }}" \
            --cluster-enabled yes --cluster-config-file nodes.conf --cluster-node-timeout 15000 \
            --dir "$base/n1" --save "" --appendonly no --protected-mode no --maxmemory 256mb --maxmemory-policy allkeys-lru &
          p1=$!
          redis-server --bind 127.0.0.1 --port "{{ ports.node2 }}" --cluster-port "{{ ports.bus2 }}" \
            --cluster-enabled yes --cluster-config-file nodes.conf --cluster-node-timeout 15000 \
            --dir "$base/n2" --save "" --appendonly no --protected-mode no --maxmemory 256mb --maxmemory-policy allkeys-lru &
          p2=$!
          redis-server --bind 127.0.0.1 --port "{{ ports.node3 }}" --cluster-port "{{ ports.bus3 }}" \
            --cluster-enabled yes --cluster-config-file nodes.conf --cluster-node-timeout 15000 \
            --dir "$base/n3" --save "" --appendonly no --protected-mode no --maxmemory 256mb --maxmemory-policy allkeys-lru &
          p3=$!
          for p in "{{ ports.node1 }}" "{{ ports.node2 }}" "{{ ports.node3 }}"; do
            i=0
            until redis-cli -h 127.0.0.1 -p "$p" ping >/dev/null 2>&1; do
              i=$((i + 1))
              [ "$i" -lt 40 ] || exit 1
              sleep 0.25
            done
          done
          yes yes | redis-cli --cluster create \
            "127.0.0.1:{{ ports.node1 }}" \
            "127.0.0.1:{{ ports.node2 }}" \
            "127.0.0.1:{{ ports.node3 }}" \
            --cluster-replicas 0 >/dev/null
          wait "$p1" "$p2" "$p3"
        ready:
          command: |
            redis-cli -h 127.0.0.1 -p "{{ ports.node1 }}" cluster info | grep -q "cluster_state:ok"
          timeout: 30s
          interval: 500ms

  meili:
    environments:
      off:
        exports:
          search: "false"
          host: null

      docker:
        scope: worktree
        route: true
        prepare: [meili-key]
        envFiles: *env_file
        secrets: [MEILI_MASTER_KEY]
        exports:
          search: "true"
          host: "{{ origin }}"
        env:
          MEILI_NO_ANALYTICS: "true"
        command: |
          set -eu
          name="rt-{{ project }}-{{ worktree.slug }}-meili"
          data="{{ worktree.dataDir }}/meili/data"
          key_file="{{ worktree.dataDir }}/meili/master-key"
          mkdir -p "$data"
          if [ -z "$${MEILI_MASTER_KEY:-}" ]; then
            MEILI_MASTER_KEY="$(cat "$key_file")"
            export MEILI_MASTER_KEY
          fi
          cleanup() { docker stop -t 10 "$name" >/dev/null 2>&1 || true; }
          trap cleanup INT TERM EXIT
          docker rm -f "$name" >/dev/null 2>&1 || true
          docker run --rm --name "$name" --network host \
            --user "$(id -u):$(id -g)" \
            --label "com.runtree.project={{ project }}" \
            --label "com.runtree.worktree={{ worktree.slug }}" \
            -e MEILI_NO_ANALYTICS \
            -e MEILI_MASTER_KEY \
            -v "$data:/meili_data" \
            docker.io/getmeili/meilisearch:v1.35.1 \
            meilisearch --http-addr "127.0.0.1:{{ port }}" --db-path /meili_data &
          pid=$!
          wait "$pid"
        ready:
          http: "{{ internalUrl }}/health"
          status: 200
          json:
            status: available
          timeout: 30s
          interval: 500ms
        verify:
          health:
            http: "{{ origin }}/health"
            status: 200
            json:
              status: available

  vectordb:
    environments:
      docker:
        scope: worktree
        ports: [pg]
        envFiles: *env_file
        secrets: [POSTGRES_PASSWORD]
        env:
          POSTGRES_DB: "${POSTGRES_DB:-mydatabase}"
          POSTGRES_USER: "${POSTGRES_USER:-myuser}"
          POSTGRES_PASSWORD: "${POSTGRES_PASSWORD:-mypassword}"
        command: |
          set -eu
          name="rt-{{ project }}-{{ worktree.slug }}-vectordb"
          data="{{ worktree.dataDir }}/pgdata"
          mkdir -p "$data"
          cleanup() { docker stop -t 10 "$name" >/dev/null 2>&1 || true; }
          trap cleanup INT TERM EXIT
          docker rm -f "$name" >/dev/null 2>&1 || true
          docker run --rm --name "$name" --network host \
            --user "$(id -u):$(id -g)" \
            --label "com.runtree.project={{ project }}" \
            --label "com.runtree.worktree={{ worktree.slug }}" \
            -e POSTGRES_DB \
            -e POSTGRES_USER \
            -e POSTGRES_PASSWORD \
            -e PGDATA=/var/lib/postgresql/data/pgdata \
            -v "$data:/var/lib/postgresql/data" \
            docker.io/pgvector/pgvector:0.8.0-pg15-trixie \
            postgres -c listen_addresses=127.0.0.1 -c port="{{ ports.pg }}" &
          pid=$!
          wait "$pid"
        ready:
          command: |
            docker exec "rt-{{ project }}-{{ worktree.slug }}-vectordb" \
              pg_isready -h 127.0.0.1 -p "{{ ports.pg }}" -U "$POSTGRES_USER" -d "$POSTGRES_DB"
          timeout: 45s
          interval: 500ms

  rag:
    environments:
      docker:
        scope: run
        route:
          portVar: RAG_PORT
        dependsOn: [vectordb]
        envFiles: *env_file
        secrets:
          - POSTGRES_PASSWORD
          - OPENAI_API_KEY
          - RAG_OPENAI_API_KEY
          - RAG_AZURE_OPENAI_API_KEY
          - RAG_GOOGLE_API_KEY
          - JWT_SECRET
        envPassthrough:
          - OPENAI_API_KEY
          - RAG_OPENAI_API_KEY
          - RAG_OPENAI_BASEURL
          - RAG_AZURE_OPENAI_API_KEY
          - RAG_GOOGLE_API_KEY
          - EMBEDDINGS_PROVIDER
          - EMBEDDINGS_MODEL
        env:
          RAG_HOST: "127.0.0.1"
          DB_HOST: "127.0.0.1"
          DB_PORT: "{{ services.vectordb.ports.pg }}"
          POSTGRES_DB: "${POSTGRES_DB:-mydatabase}"
          POSTGRES_USER: "${POSTGRES_USER:-myuser}"
          POSTGRES_PASSWORD: "${POSTGRES_PASSWORD:-mypassword}"
        command: |
          set -eu
          name="rt-{{ project }}-{{ run.id }}-rag"
          cleanup() { docker stop -t 10 "$name" >/dev/null 2>&1 || true; }
          trap cleanup INT TERM EXIT
          docker rm -f "$name" >/dev/null 2>&1 || true
          set -- docker run --rm --name "$name" --network host \
            --label "com.runtree.project={{ project }}" \
            --label "com.runtree.run={{ run.id }}" \
            -e RAG_HOST \
            -e RAG_PORT \
            -e DB_HOST \
            -e DB_PORT \
            -e POSTGRES_DB \
            -e POSTGRES_USER \
            -e POSTGRES_PASSWORD
          for k in OPENAI_API_KEY RAG_OPENAI_API_KEY RAG_OPENAI_BASEURL RAG_AZURE_OPENAI_API_KEY RAG_GOOGLE_API_KEY EMBEDDINGS_PROVIDER EMBEDDINGS_MODEL JWT_SECRET; do
            eval "val=\$${$k:-}"
            if [ -n "$val" ]; then
              set -- "$@" -e "$k"
            fi
          done
          "$@" registry.librechat.ai/librechat-ai/librechat-rag-api-dev-lite:latest &
          pid=$!
          wait "$pid"
        ready:
          http: "{{ internalUrl }}/health"
          status: 200
          timeout: 60s
          interval: 1s
        verify:
          health:
            http: "{{ origin }}/health"
            status: 200

  api:
    environments:
      docker:
        scope: run
        route: true
        dependsOn: [mongo, redis, meili]
        envFiles: *env_file
        secrets: *api_secrets
        env:
          <<: *api_env
          NODE_ENV: production
          LIBRECHAT_TEMP_CREDENTIALS_PATH: /app/data/.env.temp
        command: |
          set -eu
          name="rt-{{ project }}-{{ run.id }}-api"
          base="{{ worktree.dataDir }}/api"
          mkdir -p "$base/uploads" "$base/logs" "$base/images" "$base/data"
          if [ -n "$${MEILI_HOST:-}" ] && [ -z "$${MEILI_MASTER_KEY:-}" ]; then
            key_file="{{ worktree.dataDir }}/meili/master-key"
            if [ -s "$key_file" ]; then
              MEILI_MASTER_KEY="$(cat "$key_file")"
              export MEILI_MASTER_KEY
            fi
          fi
          cleanup() { docker stop -t 15 "$name" >/dev/null 2>&1 || true; }
          trap cleanup INT TERM EXIT
          docker rm -f "$name" >/dev/null 2>&1 || true
          set -- docker run --rm --name "$name" --network host \
            --ulimit nofile=65536:65536 \
            --user "$(id -u):$(id -g)" \
            --label "com.runtree.project={{ project }}" \
            --label "com.runtree.run={{ run.id }}" \
            -e NODE_ENV \
            -e HOST \
            -e PORT \
            -e TRUST_PROXY \
            -e MONGO_URI \
            -e DOMAIN_CLIENT \
            -e DOMAIN_SERVER \
            -e LIBRECHAT_TEMP_CREDENTIALS_PATH \
            -e SEARCH \
            -e SCHEDULES_SINGLE_PROCESS \
            -e ALLOW_EMAIL_LOGIN \
            -e ALLOW_REGISTRATION \
            -e ALLOW_UNVERIFIED_EMAIL_LOGIN \
            -v "$base/uploads:/app/uploads" \
            -v "$base/logs:/app/logs" \
            -v "$base/images:/app/client/public/images" \
            -v "$base/data:/app/data"
          for k in MEILI_HOST MEILI_MASTER_KEY USE_REDIS USE_REDIS_CLUSTER REDIS_URI REDIS_PASSWORD RAG_API_URL ADMIN_PANEL_URL CREDS_KEY CREDS_IV JWT_SECRET JWT_REFRESH_SECRET OPENAI_API_KEY; do
            eval "val=\$${$k:-}"
            if [ -n "$val" ]; then
              set -- "$@" -e "$k"
            fi
          done
          "$@" registry.librechat.ai/librechat-ai/librechat-dev:latest &
          pid=$!
          wait "$pid"
        ready: *api_ready
        health: true
        verify: *api_verify

      local:
        scope: run
        route: true
        dependsOn: [mongo, redis, meili]
        prepare: [deps, build-frontend]
        envFiles: *env_file
        secrets: *api_secrets
        env:
          <<: *api_env
          NODE_ENV: production
        command: |
          set -eu
          if [ -n "$${MEILI_HOST:-}" ] && [ -z "$${MEILI_MASTER_KEY:-}" ] && [ -s "{{ worktree.dataDir }}/meili/master-key" ]; then
            MEILI_MASTER_KEY="$(cat "{{ worktree.dataDir }}/meili/master-key")"
            export MEILI_MASTER_KEY
          fi
          exec npm run backend
        ready: *api_ready
        health: true
        verify: *api_verify

      dev:
        scope: run
        route: true
        dependsOn: [mongo, redis, meili]
        prepare: [deps, build-frontend]
        envFiles: *env_file
        secrets: *api_secrets
        env:
          <<: *api_env
          NODE_ENV: development
        command: |
          set -eu
          if [ -n "$${MEILI_HOST:-}" ] && [ -z "$${MEILI_MASTER_KEY:-}" ] && [ -s "{{ worktree.dataDir }}/meili/master-key" ]; then
            MEILI_MASTER_KEY="$(cat "{{ worktree.dataDir }}/meili/master-key")"
            export MEILI_MASTER_KEY
          fi
          exec npm run backend:dev
        ready: *api_ready
        health: true
        verify: *api_verify

      experimental:
        scope: run
        route: true
        dependsOn: [mongo, redis, meili]
        prepare: [deps, build-frontend]
        envFiles: *env_file
        secrets: *api_secrets
        env:
          <<: *api_env
          NODE_ENV: production
          REDIS_HOST: "{{ services.redis.exports.host ?? null }}"
          REDIS_PORT: "{{ services.redis.exports.port ?? null }}"
        command: |
          set -eu
          if [ -n "$${MEILI_HOST:-}" ] && [ -z "$${MEILI_MASTER_KEY:-}" ] && [ -s "{{ worktree.dataDir }}/meili/master-key" ]; then
            MEILI_MASTER_KEY="$(cat "{{ worktree.dataDir }}/meili/master-key")"
            export MEILI_MASTER_KEY
          fi
          exec npm run backend:experimental
        ready: *api_ready
        health: true
        verify: *api_verify

  client:
    environments:
      dev:
        scope: run
        route: true
        requires: [api]
        prepare: [deps, build-frontend]
        envFiles: *env_file
        env:
          HOST: "127.0.0.1"
          BACKEND_PORT: "{{ services.api.port }}"
        command: npm run frontend:dev
        ready:
          http: "{{ internalUrl }}/"
          status: 200
          bodyContains: "<div id=\"root\">"
          timeout: 45s
          interval: 500ms
        verify:
          html:
            http: "{{ origin }}/"
            status: 200
            bodyContains: "<div id=\"root\">"
          proxy:
            http: "{{ origin }}/api/config"
            status: 200
            json:
              appTitle:
                $nonEmpty: true

  admin:
    environments:
      docker:
        scope: run
        route: true
        dependsOn: [api]
        envFiles: *env_file
        secrets: [ADMIN_PANEL_SESSION_SECRET]
        env:
          API_SERVER_URL: "{{ services.api.internalUrl }}"
          VITE_API_BASE_URL: "{{ services.api.origin }}"
          SESSION_COOKIE_SECURE: "false"
        command: |
          set -eu
          name="rt-{{ project }}-{{ run.id }}-admin"
          dir="{{ worktree.dataDir }}/admin"
          mkdir -p "$dir"
          if [ -z "$${ADMIN_PANEL_SESSION_SECRET:-}" ]; then
            secret_file="$dir/session-secret"
            if [ ! -s "$secret_file" ]; then
              umask 077
              node -e "console.log(require('crypto').randomBytes(32).toString('hex'))" > "$secret_file"
            fi
            SESSION_SECRET="$(cat "$secret_file")"
            export SESSION_SECRET
          else
            SESSION_SECRET="$ADMIN_PANEL_SESSION_SECRET"
            export SESSION_SECRET
          fi
          cleanup() { docker stop -t 10 "$name" >/dev/null 2>&1 || true; }
          trap cleanup INT TERM EXIT
          docker rm -f "$name" >/dev/null 2>&1 || true
          docker run --rm --name "$name" --network host \
            --label "com.runtree.project={{ project }}" \
            --label "com.runtree.run={{ run.id }}" \
            -e PORT \
            -e SESSION_SECRET \
            -e API_SERVER_URL \
            -e VITE_API_BASE_URL \
            -e SESSION_COOKIE_SECURE \
            registry.librechat.ai/librechat-ai/librechat-admin-panel:latest \
            bun -e "const o = Bun.serve.bind(Bun); Bun.serve = (opts) => o({ ...opts, hostname: '127.0.0.1' }); await import('./server.ts');" &
          pid=$!
          wait "$pid"
        ready:
          http: "{{ internalUrl }}/health"
          status: 200
          bodyContains: "ok"
          timeout: 30s
          interval: 500ms
        verify:
          health:
            http: "{{ origin }}/health"
            status: 200
            bodyContains: "ok"
          home:
            http: "{{ origin }}/"
            status: 200
```
