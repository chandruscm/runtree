---
protocol_version: 1
protocol_commit: 4256e917cce4ea0ba4825e046414f85259039c70
trial_id: "e5223d2f"
date: "2026-12-26"
project: "kafbat"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: "2026-12-25_kafbat_antigravity-gemini-helium-high-8fe767b6.md"
baseline_runtree_commit: "8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913"
repo_url: "https://github.com/kafbat/kafka-ui"
repo_commit: "8682d6d0d16cfdc7b0d94c4b44923e7866a24074"
repo_license: "Apache-2.0"

runtree_version: "0.2.0"
runtree_commit: "4256e917cce4ea0ba4825e046414f85259039c70"
runtree_dirty: false
binary_sha256: "faae910abcdcc1b62faae109afccf606d5459d0f055020334a87294be73f9225"
config_sha256: "0c40c5ec673f2033e1db4356e412a9f5cca251146ddda58bca717f75015107fa"
replayable: false
preset: "dev"
selections: {"frontend": "local", "kafbat-ui": "docker", "kafka": "local"}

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
gap_categories: ["observability"]
rubric_score: 12
rubric_scores:
  capability_decomposition: 2
  env_and_endpoints: 2
  worktree_isolation: 2
  lifecycle: 2
  verification: 2
  diagnostics: 2

timings_sec:
  turn1_setup: 431.3204
  turn2_presets: 82.1043
  total_agent_setup: 513.4247
  cold_start: 28.0579
  second_worktree_start: 41.844

tokens:
  input: 207219
  cache_read: 5467175
  output: 49367
  thinking: 26054
  total: 256586

activity:
  agent_turns: 2
  total_tool_calls: 98
  runtree_cli_calls: 50
  runtree_cli_errors: 5

verification:
  main_configured: 8
  main_passed: 8
  linked_configured: 8
  linked_passed: 8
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

- **Project:** Kafbat UI (`https://github.com/kafbat/kafka-ui` @ `8682d6d0d16cfdc7b0d94c4b44923e7866a24074`, Apache-2.0, Tier 3)
- **Baseline:** Round 3 [`8fe767b6`](2026-12-25_kafbat_antigravity-gemini-helium-high-8fe767b6.md) (`8e6f94a`, Gate 4 FAIL due to `wt rm --force` orphan containers)
- **Host:** Ubuntu 24.04.5 LTS (`x86_64`), 4 vCPUs, 15.64 GiB RAM, 37 GiB free disk, Docker `29.10.0`, Compose `v5.8.0`
- **Phase 0 Bootstrap (untimed):** OpenJDK Temurin `25.0.5.1`, Node `24.24.0`, `pnpm`; pre-pulled `confluentinc/cp-kafka:7.8.0`, `confluentinc/cp-kafka-connect:7.8.0`, `confluentinc/cp-schema-registry:7.8.0`, and `ghcr.io/kafbat/kafka-ui:latest`. (Fresh retry after blocked trial [`35986d32`](2026-12-26_kafbat_antigravity-gemini-helium-high-35986d32.md).)

## 2. Setup Agent Execution & Audit

- **Harness / Model:** Antigravity CLI (`agy 1.6.1`), `gemini-helium-high` (`thinking_level: high`).
- **Turn 1 (`431.32s`):** Authored `runtree.yaml` modeling `kafka`, `kafbat-ui`, `frontend`, plus optional `schema-registry` and `kafka-connect`, verified live, cleaned up active runs, and deferred presets.
- **Turn 2 (`82.10s`):** Added `defaultPreset: dev` (`frontend=local`, `kafbat-ui=docker`, `kafka=local`), verified live, created `demo.orders`, and proved SSE message inspection through the Vite dashboard proxy.
- **Audit (`audit_agy.py`):** Passed cleanly (`auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `0` violations). Cumulative `--conversation` token accounting: `256,586` total tokens (`207,219` input, `49,367` output, `26,054` thinking, `5,467,175` cache_read), `98` tool calls, `50` runtree CLI calls, `5` CLI errors.
- **Organic `v0.2.0` Adoption:** Used `{{ run.dir }}` and `prepare` tasks.

## 3. Verification Gates (Gates 1–4)

- **Gate 1 (Source & Config Safety — PASS):** `git status --porcelain` showed only `?? runtree.yaml`; `git diff` empty; `explain --json` valid; `config_sha256` `0c40c5ec673f2033e1db4356e412a9f5cca251146ddda58bca717f75015107fa`.
- **Gate 2 (Main Cold Start & Independent Oracle — PASS):** After `stop --all` and `daemon stop`, cold start succeeded in `28.06s` (run `581281683579`: `kafbat-ui` `http://127.0.0.1:4757`, `frontend` `http://127.0.0.1:4758`, `kafka` `4760`/`4759`). `verify --json` passed `8/8` (`cluster-connected`, `frontend.actuator-proxy`, `frontend.api-proxy`, `frontend.home`, `kafbat-ui.health`, `kafbat-ui.home`, `kafbat-ui.info`, `kafka.broker-api`). Independent oracle confirmed `/actuator/health` `UP`, cluster `local` `ONLINE`, created `eval.main.topic`, produced `MAIN_MARKER_e5223d2f`, and read it back via SSE.
- **Gate 3 (Concurrent Linked Worktree — PASS):** `wt new eval-wt-2` + `start -w eval-wt-2` succeeded in `41.84s` (run `55029e11aa0e`: `kafbat-ui` `http://127.0.0.1:4761`, `frontend` `http://127.0.0.1:4762`, `kafka` `4764`/`4763`). Both runs passed `8/8` verify checks simultaneously. Created `eval.wt2.topic` with `WT2_MARKER_e5223d2f` and proved strict cross-broker isolation (`MAIN_TOPICS=["eval.main.topic"]`, `WT2_TOPICS=["eval.wt2.topic"]`). Simultaneous browser verification (`browser` subagent `Model: flash`) rendered both dashboards cleanly with zero console errors, displaying only `eval.main.topic` on `127.0.0.1:4758` and only `eval.wt2.topic` on `127.0.0.1:4762`. Both checkouts remained git-clean.
- **Gate 4 (Clean Teardown — PASS; Round 3 P0 Fix Verified):** `wt rm eval-wt-2 --force` immediately stopped and removed `eval-wt-2`'s `55029e11aa0e` Kafka and Kafbat-UI containers while leaving `main`'s `581281683579` containers running — directly confirming the `v0.2.0` fix for Round 3's `wt rm --force` orphan-container regression (`8fe767b6`). `stop --all` and `daemon stop` left zero surviving containers, networks, PIDs, or listeners.

## 4. Non-Gating `v0.2.0` `runtree ci` Smoke Probe

- `runtree ci --json` passed in `34.40s` (`exitCode: 0`, `startupDurationMs: 25078`, `verifyDurationMs: 2977`, `8/8` checks passed) and left zero running containers after exit.

## 5. Product Findings & Gaps

1. **Round 3 `wt rm --force` orphan-container P0 FIXED (`v0.2.0` win):** `wt rm eval-wt-2 --force` tore down all linked-worktree Docker containers cleanly before directory removal, flipping Kafbat from Round 3 Gate 4 FAIL to Round 4 4/4 PASS.
2. **Linux `ProcessTreeSampler` per-TID `rssBytes` overcount (`observability`):** `status` reported `4.07 GB` (`main` `frontend`, 34 procs) and `6.23 GB` (`eval-wt-2` `frontend`, 36 procs).

### Rubric Justification (12/12)
- **Capability decomposition (2/2):** Full Kafbat stack (`kafka`, `kafbat-ui`, `frontend`, plus optional SR/Connect) with `defaultPreset: dev`.
- **Env & endpoints (2/2):** Dynamic ports across UI, API, and Kafka broker with clean Vite proxying.
- **Worktree isolation (2/2):** Fully isolated per-run Docker containers and Kafka brokers verified simultaneously via API and browser.
- **Lifecycle (2/2):** Zero-orphan `wt rm --force` + `stop --all` + passing `runtree ci`.
- **Verification (2/2):** 8 substantive checks spanning broker API, Spring actuator, cluster online check, and Vite proxy.
- **Diagnostics (2/2):** Full URLs, readiness probes, and structured logs.

## 6. Authored `runtree.yaml`

Verbatim secret-free `runtree.yaml` authored by the Setup Agent (SHA-256 verified against `config_sha256`). Replay requires Docker (`confluentinc/cp-kafka:7.8.0`, `ghcr.io/kafbat/kafka-ui:latest`), Node 24, and `pnpm`.

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: kafbat
routing:
  mode: direct
  host: 127.0.0.1

defaultPreset: dev
presets:
  dev:
    frontend: local
    kafbat-ui: docker
    kafka: local

x-docker-prereq: &docker_prereq
  docker:
    command: command -v docker && docker info >/dev/null 2>&1
    hint: Install Docker and ensure the Docker daemon is running.

x-kafbat-docker-env: &kafbat_docker_env
  DYNAMIC_CONFIG_ENABLED: "true"
  SWAGGER_UI_ENABLED: "true"
  SERVER_PORT: "{{ port }}"
  KAFKA_NETWORK: "{{ services.kafka?.exports.network ?? null }}"
  KAFKA_BOOTSTRAP: "{{ services.kafka?.exports.internalBootstrapServers ?? null }}"
  KAFKA_JMX_PORT: "{{ services.kafka?.exports.jmxPort ?? null }}"
  SR_URL: "{{ services.schema-registry?.exports.internalUrl ?? null }}"
  CONNECT_URL: "{{ services.kafka-connect?.exports.internalUrl ?? null }}"

tasks:
  backend-resources:
    description: Generate OpenAPI spec from TypeSpec and process API resources.
    scope: worktree
    timeout: 10m
    check: test -f contract-typespec/build/tsp/api/openapi.yaml && test -f api/src/main/resources/static/openapi/kafbat-ui-api.yaml
    command: ./gradlew :api:processResources

  frontend-deps:
    description: Install frontend dependencies from pnpm-lock.yaml.
    scope: worktree
    dir: frontend
    timeout: 10m
    check: test -d node_modules
    command: pnpm install --frozen-lockfile

  frontend-codegen:
    description: Generate TypeScript API client from contract-typespec OpenAPI spec.
    scope: worktree
    dir: frontend
    timeout: 10m
    check: test -d src/generated-sources && test -f ../contract-typespec/build/tsp/api/openapi.yaml
    command: pnpm gen:sources

services:
  kafbat-ui:
    environments:
      docker:
        prerequisites: *docker_prereq
        env: *kafbat_docker_env
        command: |
          name="rt-${COMPOSE_PROJECT_NAME:-kafbat}-kafbat-ui-{{ run.id }}"
          docker rm -f "$name" >/dev/null 2>&1 || true
          set -- run --rm --name "$name" \
            -p "127.0.0.1:{{ port }}:{{ port }}" \
            -e "SERVER_PORT={{ port }}" \
            -e "DYNAMIC_CONFIG_ENABLED=${DYNAMIC_CONFIG_ENABLED}" \
            -e "SWAGGER_UI_ENABLED=${SWAGGER_UI_ENABLED}"
          if [ -n "${KAFKA_NETWORK:-}" ]; then
            docker network inspect "${KAFKA_NETWORK}" >/dev/null 2>&1 || docker network create "${KAFKA_NETWORK}" >/dev/null
            set -- "$@" --network "${KAFKA_NETWORK}"
          fi
          if [ -n "${KAFKA_BOOTSTRAP:-}" ]; then
            set -- "$@" \
              -e "KAFKA_CLUSTERS_0_NAME=local" \
              -e "KAFKA_CLUSTERS_0_BOOTSTRAPSERVERS=${KAFKA_BOOTSTRAP}" \
              -e "KAFKA_CLUSTERS_0_METRICS_PORT=${KAFKA_JMX_PORT}" \
              -e "KAFKA_CLUSTERS_0_METRICS_TYPE=JMX"
          fi
          if [ -n "${SR_URL:-}" ]; then
            set -- "$@" -e "KAFKA_CLUSTERS_0_SCHEMAREGISTRY=${SR_URL}"
          fi
          if [ -n "${CONNECT_URL:-}" ]; then
            set -- "$@" \
              -e "KAFKA_CLUSTERS_0_KAFKACONNECT_0_NAME=first" \
              -e "KAFKA_CLUSTERS_0_KAFKACONNECT_0_ADDRESS=${CONNECT_URL}"
          fi
          docker "$@" ghcr.io/kafbat/kafka-ui:latest &
          child=$!
          cleanup() {
            docker stop -t 5 "$name" >/dev/null 2>&1 || docker rm -f "$name" >/dev/null 2>&1 || true
            if [ -n "${KAFKA_NETWORK:-}" ]; then
              docker network rm "${KAFKA_NETWORK}" >/dev/null 2>&1 || true
            fi
            wait "$child" 2>/dev/null || true
          }
          trap cleanup INT TERM
          wait "$child"
        route: true
        stopSignal: SIGTERM
        stopTimeout: 20s
        ready:
          http: "{{ origin }}/actuator/health"
          timeout: 60s
        links:
          swagger: "{{ origin }}/swagger-ui.html"
          health: "{{ origin }}/actuator/health"
          info: "{{ origin }}/api/info"
          clusters: "{{ origin }}/api/clusters"
        verify:
          health:
            http: "{{ origin }}/actuator/health"
            status: 200
            json:
              status: UP
          info:
            http: "{{ origin }}/api/info"
            status: 200
            json:
              enabledFeatures:
                $contains: DYNAMIC_CONFIG
          home:
            http: "{{ origin }}/"
            status: 200
            bodyContains: Kafbat UI

      docker-auth:
        prerequisites: *docker_prereq
        env:
          <<: *kafbat_docker_env
          AUTH_TYPE: LOGIN_FORM
          SERVER_SERVLET_CONTEXT_PATH: /kafkaui
          SPRING_SECURITY_USER_NAME: ${KAFBAT_UI_AUTH_USER:-admin}
          SPRING_SECURITY_USER_PASSWORD: ${KAFBAT_UI_AUTH_PASSWORD:-pass}
        secrets: [SPRING_SECURITY_USER_PASSWORD]
        command: |
          name="rt-${COMPOSE_PROJECT_NAME:-kafbat}-kafbat-ui-{{ run.id }}"
          docker rm -f "$name" >/dev/null 2>&1 || true
          set -- run --rm --name "$name" \
            -p "127.0.0.1:{{ port }}:{{ port }}" \
            -e "SERVER_PORT={{ port }}" \
            -e "SERVER_SERVLET_CONTEXT_PATH=${SERVER_SERVLET_CONTEXT_PATH}" \
            -e "AUTH_TYPE=${AUTH_TYPE}" \
            -e "SPRING_SECURITY_USER_NAME=${SPRING_SECURITY_USER_NAME}" \
            -e "SPRING_SECURITY_USER_PASSWORD=${SPRING_SECURITY_USER_PASSWORD}" \
            -e "DYNAMIC_CONFIG_ENABLED=${DYNAMIC_CONFIG_ENABLED}" \
            -e "SWAGGER_UI_ENABLED=${SWAGGER_UI_ENABLED}"
          if [ -n "${KAFKA_NETWORK:-}" ]; then
            docker network inspect "${KAFKA_NETWORK}" >/dev/null 2>&1 || docker network create "${KAFKA_NETWORK}" >/dev/null
            set -- "$@" --network "${KAFKA_NETWORK}"
          fi
          if [ -n "${KAFKA_BOOTSTRAP:-}" ]; then
            set -- "$@" \
              -e "KAFKA_CLUSTERS_0_NAME=local" \
              -e "KAFKA_CLUSTERS_0_BOOTSTRAPSERVERS=${KAFKA_BOOTSTRAP}" \
              -e "KAFKA_CLUSTERS_0_METRICS_PORT=${KAFKA_JMX_PORT}" \
              -e "KAFKA_CLUSTERS_0_METRICS_TYPE=JMX"
          fi
          if [ -n "${SR_URL:-}" ]; then
            set -- "$@" -e "KAFKA_CLUSTERS_0_SCHEMAREGISTRY=${SR_URL}"
          fi
          if [ -n "${CONNECT_URL:-}" ]; then
            set -- "$@" \
              -e "KAFKA_CLUSTERS_0_KAFKACONNECT_0_NAME=first" \
              -e "KAFKA_CLUSTERS_0_KAFKACONNECT_0_ADDRESS=${CONNECT_URL}"
          fi
          docker "$@" ghcr.io/kafbat/kafka-ui:latest &
          child=$!
          cleanup() {
            docker stop -t 5 "$name" >/dev/null 2>&1 || docker rm -f "$name" >/dev/null 2>&1 || true
            if [ -n "${KAFKA_NETWORK:-}" ]; then
              docker network rm "${KAFKA_NETWORK}" >/dev/null 2>&1 || true
            fi
            wait "$child" 2>/dev/null || true
          }
          trap cleanup INT TERM
          wait "$child"
        route: true
        stopSignal: SIGTERM
        stopTimeout: 20s
        ready:
          http: "{{ origin }}/kafkaui/actuator/health"
          timeout: 60s
        links:
          app: "{{ origin }}/kafkaui"
          health: "{{ origin }}/kafkaui/actuator/health"
          auth: "{{ origin }}/kafkaui/api/config/authentication"
        verify:
          health:
            http: "{{ origin }}/kafkaui/actuator/health"
            status: 200
            json:
              status: UP
          auth:
            http: "{{ origin }}/kafkaui/api/config/authentication"
            status: 200
            json:
              authType: LOGIN_FORM

      local:
        prerequisites:
          java:
            command: command -v java && java -version 2>&1 | grep -q 'version "25'
            hint: Install JDK 25 (see .java-version).
        prepare: [backend-resources]
        env:
          SERVER_ADDRESS: 127.0.0.1
          SERVER_PORT: "{{ port }}"
          DYNAMIC_CONFIG_ENABLED: "true"
          SWAGGER_UI_ENABLED: "true"
          KAFKA_BOOTSTRAP: "{{ services.kafka?.exports.bootstrapServers ?? null }}"
          KAFKA_CLUSTERS_0_BOOTSTRAPSERVERS: "{{ services.kafka?.exports.bootstrapServers ?? null }}"
          KAFKA_CLUSTERS_0_SCHEMAREGISTRY: "{{ services.schema-registry?.origin ?? null }}"
          CONNECT_URL: "{{ services.kafka-connect?.origin ?? null }}"
          KAFKA_CLUSTERS_0_KAFKACONNECT_0_ADDRESS: "{{ services.kafka-connect?.origin ?? null }}"
        command: |
          if [ -n "${KAFKA_BOOTSTRAP:-}" ]; then
            export KAFKA_CLUSTERS_0_NAME=local
          fi
          if [ -n "${CONNECT_URL:-}" ]; then
            export KAFKA_CLUSTERS_0_KAFKACONNECT_0_NAME=first
          fi
          exec ./gradlew :api:bootRun --args="--server.address=127.0.0.1 --server.port={{ port }}"
        route: true
        ready:
          http: "{{ origin }}/actuator/health"
          timeout: 120s
        links:
          swagger: "{{ origin }}/swagger-ui.html"
          health: "{{ origin }}/actuator/health"
          info: "{{ origin }}/api/info"
          clusters: "{{ origin }}/api/clusters"
        verify:
          health:
            http: "{{ origin }}/actuator/health"
            status: 200
            json:
              status: UP
          info:
            http: "{{ origin }}/api/info"
            status: 200
            json:
              enabledFeatures:
                $contains: DYNAMIC_CONFIG
          clusters:
            http: "{{ origin }}/api/clusters"
            status: 200
            bodyContains: "["

  frontend:
    environments:
      local:
        prerequisites:
          node:
            command: command -v node
            hint: Install Node.js 22+ (see frontend/.nvmrc and frontend/package.json).
          pnpm:
            command: command -v pnpm
            hint: Install pnpm 10+ (packageManager in frontend/package.json).
        dir: frontend
        prepare: [frontend-deps, frontend-codegen]
        dependsOn: [kafbat-ui]
        env:
          VITE_DEV_PROXY: "{{ services.kafbat-ui.origin }}"
          BROWSER: none
        command: |
          cfg="{{ run.dir }}/vite.config.mjs"
          cat > "$cfg" <<'EOF'
          import { resolve } from 'node:path';
          import { pathToFileURL } from 'node:url';

          export default async (env) => {
            const vitePath = resolve(process.cwd(), 'node_modules/vite/dist/node/index.js');
            const { loadConfigFromFile } = await import(pathToFileURL(vitePath).href);
            const loaded = await loadConfigFromFile(env, resolve(process.cwd(), 'vite.config.ts'));
            const config = loaded?.config ?? {};
            config.plugins = (config.plugins ?? []).flat().filter((p) => p?.name !== 'vite-plugin-checker');
            return config;
          };
          EOF
          exec pnpm dev --config "$cfg" --host 127.0.0.1 --port {{ port }} --strictPort --open false
        route: true
        ready:
          http: "{{ origin }}/"
          timeout: 60s
        verify:
          home:
            http: "{{ origin }}/"
            status: 200
            bodyContains: Kafbat UI
          api-proxy:
            http: "{{ origin }}/api/info"
            status: 200
            json:
              enabledFeatures:
                $contains: DYNAMIC_CONFIG
          actuator-proxy:
            http: "{{ origin }}/actuator/info"
            status: 200

  kafka:
    environments:
      local:
        prerequisites: *docker_prereq
        ports: [kafka, jmx]
        exports:
          bootstrapServers: "127.0.0.1:{{ ports.kafka }}"
          internalBootstrapServers: "kafka:29092"
          jmxPort: "{{ ports.jmx }}"
          network: "rt-${COMPOSE_PROJECT_NAME:-kafbat}-{{ run.id }}"
        command: |
          name="rt-${COMPOSE_PROJECT_NAME:-kafbat}-kafka-{{ run.id }}"
          net="rt-${COMPOSE_PROJECT_NAME:-kafbat}-{{ run.id }}"
          docker rm -f "$name" >/dev/null 2>&1 || true
          docker network inspect "$net" >/dev/null 2>&1 || docker network create "$net" >/dev/null
          docker run --rm --name "$name" \
            --network "$net" \
            --network-alias kafka \
            -p "127.0.0.1:{{ ports.kafka }}:{{ ports.kafka }}" \
            -p "127.0.0.1:{{ ports.jmx }}:{{ ports.jmx }}" \
            -e KAFKA_BROKER_ID=1 \
            -e KAFKA_PROCESS_ROLES=broker,controller \
            -e KAFKA_NODE_ID=1 \
            -e KAFKA_CONTROLLER_QUORUM_VOTERS="1@kafka:29093" \
            -e KAFKA_LISTENER_SECURITY_PROTOCOL_MAP="CONTROLLER:PLAINTEXT,INTERNAL:PLAINTEXT,EXTERNAL:PLAINTEXT" \
            -e KAFKA_LISTENERS="INTERNAL://0.0.0.0:29092,CONTROLLER://0.0.0.0:29093,EXTERNAL://0.0.0.0:{{ ports.kafka }}" \
            -e KAFKA_ADVERTISED_LISTENERS="INTERNAL://kafka:29092,EXTERNAL://127.0.0.1:{{ ports.kafka }}" \
            -e KAFKA_INTER_BROKER_LISTENER_NAME=INTERNAL \
            -e KAFKA_CONTROLLER_LISTENER_NAMES=CONTROLLER \
            -e KAFKA_OFFSETS_TOPIC_REPLICATION_FACTOR=1 \
            -e KAFKA_GROUP_INITIAL_REBALANCE_DELAY_MS=0 \
            -e KAFKA_TRANSACTION_STATE_LOG_MIN_ISR=1 \
            -e KAFKA_TRANSACTION_STATE_LOG_REPLICATION_FACTOR=1 \
            -e KAFKA_LOG_DIRS=/tmp/kraft-combined-logs \
            -e KAFKA_JMX_PORT={{ ports.jmx }} \
            -e KAFKA_JMX_HOSTNAME=kafka \
            -e "KAFKA_JMX_OPTS=-Dcom.sun.management.jmxremote -Dcom.sun.management.jmxremote.authenticate=false -Dcom.sun.management.jmxremote.ssl=false -Djava.rmi.server.hostname=kafka -Dcom.sun.management.jmxremote.rmi.port={{ ports.jmx }}" \
            -e CLUSTER_ID=MkU3OEVBNTcwNTJENDM2Qk \
            confluentinc/cp-kafka:7.8.0 &
          child=$!
          cleanup() {
            docker stop -t 5 "$name" >/dev/null 2>&1 || docker rm -f "$name" >/dev/null 2>&1 || true
            docker network rm "$net" >/dev/null 2>&1 || true
            wait "$child" 2>/dev/null || true
          }
          trap cleanup INT TERM
          wait "$child"
        stopSignal: SIGTERM
        stopTimeout: 25s
        ready:
          command: |
            name="rt-${COMPOSE_PROJECT_NAME:-kafbat}-kafka-{{ run.id }}"
            docker exec "$name" sh -c 'unset JMX_PORT; kafka-broker-api-versions --bootstrap-server 127.0.0.1:{{ ports.kafka }} >/dev/null 2>&1'
          timeout: 90s
          interval: 2s
        verify:
          broker-api:
            command: |
              name="rt-${COMPOSE_PROJECT_NAME:-kafbat}-kafka-{{ run.id }}"
              docker exec "$name" sh -c 'unset JMX_PORT; kafka-broker-api-versions --bootstrap-server 127.0.0.1:{{ ports.kafka }}' | grep -q 'ApiVersion'

  schema-registry:
    environments:
      local:
        prerequisites: *docker_prereq
        dependsOn: [kafka]
        exports:
          internalUrl: "http://schema-registry:{{ port }}"
        command: |
          name="rt-${COMPOSE_PROJECT_NAME:-kafbat}-schema-registry-{{ run.id }}"
          net="{{ services.kafka.exports.network }}"
          docker rm -f "$name" >/dev/null 2>&1 || true
          docker run --rm --name "$name" \
            --network "$net" \
            --network-alias schema-registry \
            -p "127.0.0.1:{{ port }}:{{ port }}" \
            -e SCHEMA_REGISTRY_KAFKASTORE_BOOTSTRAP_SERVERS="PLAINTEXT://{{ services.kafka.exports.internalBootstrapServers }}" \
            -e SCHEMA_REGISTRY_KAFKASTORE_SECURITY_PROTOCOL=PLAINTEXT \
            -e SCHEMA_REGISTRY_HOST_NAME=schema-registry \
            -e SCHEMA_REGISTRY_LISTENERS="http://0.0.0.0:{{ port }}" \
            -e SCHEMA_REGISTRY_SCHEMA_REGISTRY_INTER_INSTANCE_PROTOCOL=http \
            -e SCHEMA_REGISTRY_LOG4J_ROOT_LOGLEVEL=INFO \
            -e SCHEMA_REGISTRY_KAFKASTORE_TOPIC=_schemas \
            confluentinc/cp-schema-registry:7.8.0 &
          child=$!
          cleanup() {
            docker stop -t 5 "$name" >/dev/null 2>&1 || docker rm -f "$name" >/dev/null 2>&1 || true
            docker network rm "$net" >/dev/null 2>&1 || true
            wait "$child" 2>/dev/null || true
          }
          trap cleanup INT TERM
          wait "$child"
        route: true
        stopSignal: SIGTERM
        stopTimeout: 25s
        ready:
          http: "{{ origin }}/subjects"
          timeout: 90s
          interval: 2s
        verify:
          subjects:
            http: "{{ origin }}/subjects"
            status: 200
            bodyContains: "["

  kafka-connect:
    environments:
      local:
        prerequisites: *docker_prereq
        dependsOn: [kafka, schema-registry]
        exports:
          internalUrl: "http://kafka-connect:{{ port }}"
        command: |
          name="rt-${COMPOSE_PROJECT_NAME:-kafbat}-kafka-connect-{{ run.id }}"
          net="{{ services.kafka.exports.network }}"
          docker rm -f "$name" >/dev/null 2>&1 || true
          docker run --rm --name "$name" \
            --network "$net" \
            --network-alias kafka-connect \
            -p "127.0.0.1:{{ port }}:{{ port }}" \
            -e CONNECT_BOOTSTRAP_SERVERS="{{ services.kafka.exports.internalBootstrapServers }}" \
            -e CONNECT_GROUP_ID="rt-{{ run.id }}-connect-group" \
            -e CONNECT_CONFIG_STORAGE_TOPIC=_connect_configs \
            -e CONNECT_CONFIG_STORAGE_REPLICATION_FACTOR=1 \
            -e CONNECT_OFFSET_STORAGE_TOPIC=_connect_offset \
            -e CONNECT_OFFSET_STORAGE_REPLICATION_FACTOR=1 \
            -e CONNECT_STATUS_STORAGE_TOPIC=_connect_status \
            -e CONNECT_STATUS_STORAGE_REPLICATION_FACTOR=1 \
            -e CONNECT_KEY_CONVERTER=org.apache.kafka.connect.storage.StringConverter \
            -e CONNECT_KEY_CONVERTER_SCHEMA_REGISTRY_URL="{{ services.schema-registry.exports.internalUrl }}" \
            -e CONNECT_VALUE_CONVERTER=org.apache.kafka.connect.storage.StringConverter \
            -e CONNECT_VALUE_CONVERTER_SCHEMA_REGISTRY_URL="{{ services.schema-registry.exports.internalUrl }}" \
            -e CONNECT_INTERNAL_KEY_CONVERTER=org.apache.kafka.connect.json.JsonConverter \
            -e CONNECT_INTERNAL_VALUE_CONVERTER=org.apache.kafka.connect.json.JsonConverter \
            -e CONNECT_LISTENERS="http://0.0.0.0:{{ port }}" \
            -e CONNECT_REST_ADVERTISED_HOST_NAME=kafka-connect \
            -e CONNECT_REST_ADVERTISED_PORT={{ port }} \
            -e CONNECT_PLUGIN_PATH="/usr/share/java,/usr/share/confluent-hub-components,/usr/local/share/kafka/plugins,/usr/share/filestream-connectors" \
            confluentinc/cp-kafka-connect:7.8.0 &
          child=$!
          cleanup() {
            docker stop -t 5 "$name" >/dev/null 2>&1 || docker rm -f "$name" >/dev/null 2>&1 || true
            docker network rm "$net" >/dev/null 2>&1 || true
            wait "$child" 2>/dev/null || true
          }
          trap cleanup INT TERM
          wait "$child"
        route: true
        stopSignal: SIGTERM
        stopTimeout: 30s
        ready:
          http: "{{ origin }}/"
          timeout: 120s
          interval: 2s
        verify:
          root:
            http: "{{ origin }}/"
            status: 200
            json:
              kafka_cluster_id:
                $nonEmpty: true
          connectors:
            http: "{{ origin }}/connectors"
            status: 200
            bodyContains: "["

verify:
  cluster-connected:
    description: Confirm kafbat-ui reports the local Kafka cluster as online when both are selected.
    command: |
      ui="{{ services.kafbat-ui.origin }}"
      env_name="{{ services.kafbat-ui.environment }}"
      kafka_addr="{{ services.kafka.exports.bootstrapServers }}"
      if [ "$env_name" = "docker-auth" ]; then
        echo "skipping unauthenticated /api/clusters check for docker-auth (kafka at $kafka_addr)"
        exit 0
      fi
      # Trigger cluster status refresh check (bounded wait up to 45s)
      for i in $(seq 1 45); do
        body="$(curl -sf "$ui/api/clusters" || true)"
        if echo "$body" | grep -q '"name":"local"' && echo "$body" | grep -q '"status":"ONLINE"'; then
          exit 0
        fi
        sleep 1
      done
      echo "Timed out waiting for cluster 'local' to report online at $ui/api/clusters (kafka at $kafka_addr)" >&2
      curl -sS "$ui/api/clusters" >&2 || true
      exit 1
    timeout: 60s
```
