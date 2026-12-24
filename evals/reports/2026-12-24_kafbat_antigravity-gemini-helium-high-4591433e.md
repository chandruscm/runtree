---
protocol_version: 1
protocol_commit: 4aad9050bcf03f08eb245d1edf741e80dc99aee9
trial_id: "4591433e"
date: "2026-12-24"
project: "kafbat"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: null
baseline_runtree_commit: null
repo_url: "https://github.com/kafbat/kafka-ui"
repo_commit: "8682d6d0d16cfdc7b0d94c4b44923e7866a24074"
repo_license: "Apache-2.0"

runtree_version: "0.1.0-alpha.3"
runtree_commit: "4aad9050bcf03f08eb245d1edf741e80dc99aee9"
runtree_dirty: false
binary_sha256: "b675c530b936d4ebd6e01128e507ca3e35c7b6ceaf54b427b2cde6b0659fd208"
config_sha256: "4a3cfed1450a01b578dd0fa3b8b9863469a401782cfb3813019dac8003c4d4eb"
replayable: false
preset: "dev"
selections: {"api": "docker", "kafka": "docker"}

agent_harness: antigravity
model: gemini-helium-high
thinking_level: high
os_arch: "Ubuntu 24.04.5 LTS, Linux 6.18.65 x86_64"
execution:
  location: cloud
  provider: antigravity-remote-agents
  cpu_count: 4
  memory_gb: 15.64
  disk_free_gb: 55.0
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
gap_categories: ["schema-ergonomics", "runtime-lifecycle"]
rubric_score: 11
rubric_scores:
  capability_decomposition: 2
  env_and_endpoints: 2
  worktree_isolation: 2
  lifecycle: 1
  verification: 2
  diagnostics: 2

timings_sec:
  turn1_setup: 364.7095
  turn2_presets: 62.4479
  total_agent_setup: 427.1574
  cold_start: 24.0946
  second_worktree_start: 25.8329

tokens:
  input: 371339
  cache_read: 6659511
  output: 48951
  thinking: 22235
  total: 420290

activity:
  agent_turns: 2
  total_tool_calls: 106
  runtree_cli_calls: 43
  runtree_cli_errors: 6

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

# Eval Report: `kafbat` — `fresh` · `4591433e`

## 1. Executive Summary & Gate Funnel

- **Overall outcome and first failed assertion:** **Pass, 4/4 gates (`11/12` rubric).** Zero failed assertions. Both `main` (`:5960` UI/API, `:5961` host Kafka listener) and `eval-wt-2` (`:5962` UI/API, `:5963` host Kafka listener) ran concurrently on separate per-run Docker networks and KRaft Kafka brokers, passed `6/6` `verify` checks each, returned `/actuator/health` `UP`, accepted independent host-side Kafka client topic creation and message production on the exact same topic name (`eval-oracle-topic`), and simultaneously rendered distinct isolated messages (`KAFBAT_MAIN_MARKER_001` vs `KAFBAT_WT2_MARKER_002`) in Chromium with zero console errors.
- **Inputs:** Fresh pinned `kafbat` (`8682d6d0d16cfdc7b0d94c4b44923e7866a24074`, `Apache-2.0`), standard scenario, clean release `runtree 0.1.0-alpha.3` (`4aad9050bcf03f08eb245d1edf741e80dc99aee9`, `runtree_dirty: false`). Host bootstrapped with `scripts/eval-env-setup.sh --all`: Temurin JDK `25.0.5.1`, Node `v22.24.0`, Corepack `pnpm@10.26.1`, Docker `29.10.0` (pre-pulled `confluentinc/cp-kafka:7.8.0`, `cp-schema-registry:7.8.0`, `cp-kafka-connect:7.8.0`, `ghcr.io/kafbat/kafka-ui:latest`). 30m Turn 1 / 20m Turn 2 timeout budgets.
- **Replay fixture:** None (`fresh` mode).
- **Comparison baseline:** None (`baseline_report: null`). Prior pilot `kf01` (`2026-12-20_kafbat_codex-cli-gpt-6-1-terra-kf01.md`) used macOS, dirty build `077da94`, and `codex-cli` / `gpt-6.1-terra`.
- **What Worked Smoothly:** Dual-listener KRaft Kafka wiring (`PLAINTEXT://kafbat-kafka-<slug>-<run>:29092,PLAINTEXT_HOST://127.0.0.1:<port>`) worked for both container-to-container Kafbat API traffic and host-side independent Kafka CLI clients simultaneously across two worktrees (`cold_start: 24.09s`, `second_worktree_start: 25.83s`). Cross-service `cluster-online` polling check guaranteed Kafka cluster discovery completed before reporting ready.
- **Primary Friction / Blockers:** Source-build environments (`api=local`, `api=bundled`, `frontend=local`) were authored and preview-verified, but could not be built live on this cloud VM because Maven Central (`repo1.maven.org` / `central.sonatype.org`) returned `HTTP 429 Too Many Requests` (rate-limiting the cloud egress IP, confirmed independently via `curl -I`) and Temurin JDK's truststore lacked the VM proxy root CA (`PKIX` error on `./gradlew`; Turn 1 prompt also passed an outdated minor `JAVA_HOME` path). The agent cleanly routed `dev` to `api=docker` + `kafka=docker` (`ghcr.io/kafbat/kafka-ui:latest`) while documenting the source-build limitation transparently.

## 2. Timings, Token Usage & runtree CLI Trajectory

- **Evidence:** Harness `Antigravity CLI (agy 1.6.1)` pinned explicitly to `--model gemini-helium-high` (`thinking_level: high`). Audited Turn 1 and Turn 2 `stream-json` NDJSON logs via `audit_agy.py`: `auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `models: ["gemini-helium-high", "gemini-helium-high"]`, `init.cwd` matched the trial clone, and `<home>/.gemini` had no `runtree` rules or skills. Token counters come from Turn 2's cumulative `result.usage` on `--conversation` resume, verified against disjoint `DONE` `step_update` sums (Turn 1: `input=281,381`, `output=43,827`, `thinking=19,968`, `cache_read=4,986,816`, `total=325,208`; Turn 2: `input=89,958`, `output=5,124`, `thinking=2,267`, `cache_read=1,672,695`, `total=95,082`; cumulative `total=420,290`). Wall-clock timings: Turn 1 `364.7095s`, Turn 2 `62.4479s`, total `427.1574s`.
- **Docs & Schema Queries Run by Agent:** Consulted `docs --section authoring`, `docs --section composition`, `docs --schema RuntreeConfig`, `init --json`, `inspect`, `explain`, `doctor --services`, and `start --dry-run` across `43` estimated CLI invocations (`106` total tool calls).
- **runtree Error Codes Hit & Recovery:**
  - `CONFIG_UNKNOWN_FIELD` (steps 76 and 99, exit `2`, count: `2`) — First put `description` on `services.api` / `services.api.environments.local`; second attempted top-level `x-api-local-verify` YAML anchor block (third trial in Round 2 hitting `x-*` rejection); both fixed in 1 step.
  - `TASK_FAILED` (steps 83 and 123, exit `7`, count: `2`) — `api-build` failed on `JAVA_HOME` / proxy CA, and `frontend-contract` failed on Maven Central HTTP `429` downloading `openapi-generator-cli-5.3.0.jar`.
  - `CONFIG_INVALID` (step 107, exit `2`, count: `1`) — Placed `dependsOn` inside `prepare` task `frontend-contract`; removed cleanly.
  - `VERIFY_FAILED` (step 129, exit `6`, count: `1`) — `swagger-enabled` verify failed before matching default `SWAGGER_UI_ENABLED=false`; fixed cleanly.

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- **Explicit Selection Tested:** Setup Agent live-verified `api=docker`, `api=docker swagger=on`, and `api=docker kafka=docker` (plus `registry=docker` / `connect=docker`) in Turn 1 before adding presets.
- **Preset Tested:** `dev` (`defaultPreset`: `api=docker`, `kafka=docker`).
- **Main and linked checks:** Stopped Setup Agent's active run `b476bc57cc29` and daemon before Gate 2 (`daemon status --json` confirmed `running: false`).
  - `main` (`id: b476bc57cc29`): cold-started in `24.0946s`, listening strictly on `127.0.0.1:5960` (API/UI) and `127.0.0.1:5961` (host Kafka listener), still running after `5s`, `verify --json` passed `6/6` (`api.actuator-health`, `api.app-info`, `api.clusters`, `api.ui-home`, `cluster-online`, `kafka.broker-ready`).
  - Independent oracle on `main` (`independent_oracle_main: true`): `GET http://127.0.0.1:5960/actuator/health` returned `{"status":"UP"}`; `GET /api/clusters/local/brokers` reported container broker `kafbat-kafka-main-b476bc57cc29:29092`; independent `kafka-topics` + `kafka-console-producer` connecting to host-advertised `127.0.0.1:5961` created `eval-oracle-topic` and produced `KAFBAT_MAIN_MARKER_001`; `GET /api/clusters/local/topics/eval-oracle-topic/messages/v2` returned `KAFBAT_MAIN_MARKER_001`.
  - `eval-wt-2` (`id: 10f1ddeea083`): `wt new eval-wt-2` + `start -w eval-wt-2` completed in `25.8329s`, listening on `127.0.0.1:5962` (API/UI) and `127.0.0.1:5963` (host Kafka listener), `activeDeploymentCount: 2`, and `verify` passed `6/6` on **both** `main` and `eval-wt-2`.
  - Simultaneous oracle on `main` + `eval-wt-2`: independent Kafka client created `eval-oracle-topic` on `127.0.0.1:5963` and produced `KAFBAT_WT2_MARKER_002`; API queries confirmed `main` reported `kafbat-kafka-main-b476bc57cc29:29092` with ONLY `KAFBAT_MAIN_MARKER_001`, while `eval-wt-2` reported `kafbat-kafka-eval-wt-2-10f1ddeea083:29092` with ONLY `KAFBAT_WT2_MARKER_002`. Chromium simultaneously loaded `http://127.0.0.1:5960/ui/clusters/local/all-topics/eval-oracle-topic/messages` and `http://127.0.0.1:5962/ui/clusters/local/all-topics/eval-oracle-topic/messages` (`Messages | eval-oracle-topic | local | Kafbat UI`, HTTP `200`, zero console errors), displaying each checkout's exact isolated message value.
  - Git audits confirmed `HEAD` remained `8682d6d0d16cfdc7b0d94c4b44923e7866a24074`, empty `git diff`, `?? runtree.yaml` only in `main`, and clean working tree in `eval-wt-2`.
- **Other workflows:** `swagger=on`, `registry=docker`, and `connect=docker` were modeled with per-run network isolation; `api=local`, `api=bundled`, `api=localtest`, and `frontend=local` were preview-verified (source builds externally rate-limited by Maven Central HTTP 429).
- **Optional scenario and teardown:** Standard scenario. `wt rm eval-wt-2 --force --json` executed `worktree.preRemove` (removing `eval-wt-2`'s containers and network), `stop --all --json`, and `daemon stop --json` exited cleanly (`running: false`) with zero surviving containers, processes, or listeners (`5960`–`5963` closed). One empty per-run Docker bridge network (`kafbat-net-main-b476bc57cc29`) remained after `stop --all` because `docker run` had no `afterStop` hook and was removed via `docker network rm`.
- **Isolation & Sharing Observations:** Distinct run IDs (`b476bc57cc29` vs `10f1ddeea083`), distinct loopback UI/API ports (`5960` vs `5962`), distinct host Kafka ports (`5961` vs `5963`), distinct private Docker networks and container hostnames, and verified zero cross-cluster topic/message leakage on identical topic names.

## 4. Qualitative Rubric

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Capability Decomposition | 2 | Modeled `api` (`docker`, `local`, `bundled`, `localtest`), `frontend` (`local`), `kafka` (`docker`), `registry` (`docker`), `connect` (`docker`), and `swagger` (`off`, `on`), with `dev` (`defaultPreset`) and documented compose exclusions. |
| 2 | Non-Invasive Env & Endpoint Wiring | 2 | Zero tracked diffs; dual Kafka advertised listeners (`PLAINTEXT://<container>:29092` + `PLAINTEXT_HOST://127.0.0.1:<port>`) worked seamlessly for both Kafbat API and host Kafka CLI clients. |
| 3 | Worktree & State Isolation | 2 | Per-run container names, private Docker networks, Kafka Connect group IDs, and `worktree.preRemove` label cleanup; verified zero cross-delivery on identical topic `eval-oracle-topic`. |
| 4 | Idempotent Lifecycle Tasks & Checks | 1 | Clean prepare tasks and `health: true` probes, but `main`'s per-run Docker network (`kafbat-net-main-<run>`) is not removed on `runtree stop` (no `trap` cleanup on `kafka` command; requires manual `docker network rm` on `main`). |
| 5 | Readiness & Verification Depth | 2 | `6/6` verify checks covering `kafka.broker-ready`, `/actuator/health` `UP`, `/api/info`, `/api/clusters`, UI HTML, and cross-service `cluster-online` polling until cluster `local` reports `ONLINE`. |
| 6 | Docs & Diagnostic Efficiency | 2 | Cleanly diagnosed Maven Central HTTP `429` + JDK CA blockers without wasting turns, pivoted `dev` to verified containerized Kafbat + KRaft Kafka, and recovered from all 6 CLI errors in 1 step each. |

## 5. runtree Product Gaps & Improvement Ideas

- **`[schema-ergonomics]` Third trial hitting top-level `x-*` YAML anchor rejection (`CONFIG_UNKNOWN_FIELD`):** Step 99 (`x-api-local-verify`) repeats the exact pattern seen in `koel` (`e55e6ee4`) and `ghost` (`bed9e84a`), and step 76 also attempted `description:` on a service/environment (only supported on `tasks`/`prerequisites`).
- **`[runtime-lifecycle]` No `afterStop` / cleanup hook for per-run Docker networks:** Because `runtree` stops services via signal (`exec docker run --rm`), containers are removed automatically while per-run Docker networks (`kafbat-net-main-<run>`) created by the launch script survive `runtree stop` on `main` (where `worktree.preRemove` does not run). Supporting an optional `afterStop` hook or documenting `trap` cleanup for helper resources would close this lifecycle gap.

## 6. Authored `runtree.yaml`

Prerequisites for replay: Docker daemon with `ghcr.io/kafbat/kafka-ui:latest` and `confluentinc/cp-kafka:7.8.0` (plus `cp-schema-registry:7.8.0` / `cp-kafka-connect:7.8.0` if selecting optional `registry`/`connect`). Optional source builds (`api=local`, `frontend=local`) additionally require Temurin JDK 25, Node 22 + `pnpm@10.26.1`, and unthrottled Maven Central access.

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: kafbat
defaultPreset: dev
presets:
  dev:
    api: docker
    kafka: docker
routing:
  mode: direct
  host: 127.0.0.1

worktree:
  preRemove:
    - >-
      docker ps -aq --filter "label=runtree.worktree={{ worktree.slug }}" | xargs -r docker rm -f >/dev/null 2>&1 || true;
      docker network ls -q --filter "label=runtree.worktree={{ worktree.slug }}" | xargs -r docker network rm >/dev/null 2>&1 || true

tasks:
  api-build:
    description: Build the backend Spring Boot JAR without bundling frontend assets (availability check only)
    scope: worktree
    timeout: 10m
    check:
      command: test -f api/build/libs/api-0.0.1-SNAPSHOT.jar
    command: ./gradlew :api:bootJar -Pinclude-frontend=false

  api-build-bundled:
    description: Build the backend Spring Boot JAR with bundled frontend assets (checks jar contains static/index.html)
    scope: worktree
    timeout: 15m
    check:
      command: unzip -l api/build/libs/api-0.0.1-SNAPSHOT.jar 2>/dev/null | grep -q 'BOOT-INF/classes/static/index.html'
    command: ./gradlew :api:bootJar -Pinclude-frontend=true

  contract-build:
    description: Install TypeSpec deps and compile OpenAPI spec (availability check on generated openapi.yaml)
    scope: worktree
    timeout: 5m
    check:
      command: test -f contract-typespec/build/tsp/api/openapi.yaml
    command: |
      set -eu
      cd contract-typespec/api
      pnpm install --frozen-lockfile
      pnpm build

  frontend-install:
    description: Install frontend node_modules from lockfile (availability check only)
    scope: worktree
    timeout: 5m
    check:
      command: test -d frontend/node_modules
    command: pnpm --dir frontend install --frozen-lockfile

  frontend-contract:
    description: Generate frontend OpenAPI TypeScript fetch client from compiled TypeSpec contract
    scope: worktree
    timeout: 5m
    check:
      command: test -d frontend/src/generated-sources/apis
    command: |
      set -eu
      cd frontend
      pnpm exec rimraf ./src/generated-sources
      pnpm dlx @openapitools/openapi-generator-cli@2.31.0 generate

  e2e-install:
    description: Install Playwright e2e dependencies from lockfile (availability check only)
    scope: worktree
    timeout: 5m
    check:
      command: test -d e2e-playwright/node_modules
    command: pnpm --dir e2e-playwright install --frozen-lockfile

  e2e-stage:
    description: Run Playwright/Cucumber e2e suite against a selected running api endpoint
    scope: run
    confirm: true
    timeout: 15m
    envFrom: api
    command: |
      set -eu
      cd e2e-playwright
      BASEURL="${BASEURL:-http://localhost:8080/}" ENV=stage FORCE_COLOR=0 pnpm exec cucumber-js --config=config/cucumber.js

services:
  swagger:
    environments:
      "off":
        exports:
          enabled: "false"
      "on":
        exports:
          enabled: "true"

  kafka:
    environments:
      docker:
        ports: [broker]
        exports:
          clusterName: local
          network: "kafbat-net-{{ worktree.slug }}-{{ run.id }}"
          containerHost: "kafbat-kafka-{{ worktree.slug }}-{{ run.id }}"
          containerBootstrapServers: "kafbat-kafka-{{ worktree.slug }}-{{ run.id }}:29092"
          hostBootstrapServers: "127.0.0.1:{{ ports.broker }}"
        env:
          KAFKA_CONTAINER: "kafbat-kafka-{{ worktree.slug }}-{{ run.id }}"
          KAFKA_NETWORK: "kafbat-net-{{ worktree.slug }}-{{ run.id }}"
          WORKTREE_SLUG: "{{ worktree.slug }}"
          RUN_ID: "{{ run.id }}"
          BROKER_PORT: "{{ ports.broker }}"
        command: |
          set -eu
          docker network inspect "$KAFKA_NETWORK" >/dev/null 2>&1 || \
            docker network create --label "runtree.worktree=$WORKTREE_SLUG" --label "runtree.run=$RUN_ID" "$KAFKA_NETWORK" >/dev/null
          exec docker run --rm \
            --name "$KAFKA_CONTAINER" \
            --hostname "$KAFKA_CONTAINER" \
            --network "$KAFKA_NETWORK" \
            --label "runtree.worktree=$WORKTREE_SLUG" \
            --label "runtree.run=$RUN_ID" \
            -p "127.0.0.1:${BROKER_PORT}:9092" \
            -e KAFKA_BROKER_ID=1 \
            -e KAFKA_LISTENER_SECURITY_PROTOCOL_MAP=PLAINTEXT:PLAINTEXT,CONTROLLER:PLAINTEXT,PLAINTEXT_HOST:PLAINTEXT \
            -e "KAFKA_ADVERTISED_LISTENERS=PLAINTEXT://${KAFKA_CONTAINER}:29092,PLAINTEXT_HOST://127.0.0.1:${BROKER_PORT}" \
            -e KAFKA_INTER_BROKER_LISTENER_NAME=PLAINTEXT \
            -e KAFKA_OFFSETS_TOPIC_REPLICATION_FACTOR=1 \
            -e KAFKA_GROUP_INITIAL_REBALANCE_DELAY_MS=0 \
            -e KAFKA_TRANSACTION_STATE_LOG_MIN_ISR=1 \
            -e KAFKA_TRANSACTION_STATE_LOG_REPLICATION_FACTOR=1 \
            -e KAFKA_PROCESS_ROLES=broker,controller \
            -e KAFKA_NODE_ID=1 \
            -e "KAFKA_CONTROLLER_QUORUM_VOTERS=1@${KAFKA_CONTAINER}:29093" \
            -e "KAFKA_LISTENERS=PLAINTEXT://${KAFKA_CONTAINER}:29092,CONTROLLER://${KAFKA_CONTAINER}:29093,PLAINTEXT_HOST://0.0.0.0:9092" \
            -e KAFKA_CONTROLLER_LISTENER_NAMES=CONTROLLER \
            -e KAFKA_LOG_DIRS=/tmp/kraft-combined-logs \
            -e CLUSTER_ID=MkU3OEVBNTcwNTJENDM2Qk \
            confluentinc/cp-kafka:7.8.0
        ready:
          command: docker exec "kafbat-kafka-{{ worktree.slug }}-{{ run.id }}" kafka-broker-api-versions --bootstrap-server localhost:9092
          timeout: 90s
          interval: 2s
        health: true
        verify:
          broker-ready:
            command: docker exec "kafbat-kafka-{{ worktree.slug }}-{{ run.id }}" kafka-broker-api-versions --bootstrap-server localhost:9092

  registry:
    environments:
      docker:
        dependsOn: [kafka]
        route:
          host: 127.0.0.1
        exports:
          containerHost: "kafbat-sr-{{ worktree.slug }}-{{ run.id }}"
          containerUrl: "http://kafbat-sr-{{ worktree.slug }}-{{ run.id }}:8085"
          hostUrl: "{{ origin }}"
        env:
          SR_CONTAINER: "kafbat-sr-{{ worktree.slug }}-{{ run.id }}"
          SR_PORT: "{{ port }}"
          KAFKA_NETWORK: "{{ services.kafka.exports.network }}"
          KAFKA_BOOTSTRAP: "{{ services.kafka.exports.containerBootstrapServers }}"
          WORKTREE_SLUG: "{{ worktree.slug }}"
          RUN_ID: "{{ run.id }}"
        command: |
          set -eu
          exec docker run --rm \
            --name "$SR_CONTAINER" \
            --hostname "$SR_CONTAINER" \
            --network "$KAFKA_NETWORK" \
            --label "runtree.worktree=$WORKTREE_SLUG" \
            --label "runtree.run=$RUN_ID" \
            -p "127.0.0.1:${SR_PORT}:8085" \
            -e "SCHEMA_REGISTRY_KAFKASTORE_BOOTSTRAP_SERVERS=PLAINTEXT://${KAFKA_BOOTSTRAP}" \
            -e SCHEMA_REGISTRY_KAFKASTORE_SECURITY_PROTOCOL=PLAINTEXT \
            -e "SCHEMA_REGISTRY_HOST_NAME=${SR_CONTAINER}" \
            -e "SCHEMA_REGISTRY_LISTENERS=http://0.0.0.0:8085" \
            -e SCHEMA_REGISTRY_SCHEMA_REGISTRY_INTER_INSTANCE_PROTOCOL=http \
            -e SCHEMA_REGISTRY_LOG4J_ROOT_LOGLEVEL=INFO \
            -e SCHEMA_REGISTRY_KAFKASTORE_TOPIC=_schemas \
            confluentinc/cp-schema-registry:7.8.0
        ready:
          http: "{{ origin }}/subjects"
          status: 200
          bodyContains: "["
          timeout: 90s
          interval: 2s
        health: true
        verify:
          subjects:
            http: "{{ origin }}/subjects"
            status: 200
            bodyContains: "["

  connect:
    environments:
      docker:
        dependsOn: [kafka]
        route:
          host: 127.0.0.1
        exports:
          name: first
          containerHost: "kafbat-connect-{{ worktree.slug }}-{{ run.id }}"
          containerUrl: "http://kafbat-connect-{{ worktree.slug }}-{{ run.id }}:8083"
          hostUrl: "{{ origin }}"
        env:
          CONNECT_CONTAINER: "kafbat-connect-{{ worktree.slug }}-{{ run.id }}"
          CONNECT_PORT: "{{ port }}"
          KAFKA_NETWORK: "{{ services.kafka.exports.network }}"
          KAFKA_BOOTSTRAP: "{{ services.kafka.exports.containerBootstrapServers }}"
          SR_URL: "{{ services.registry?.exports.containerUrl ?? null }}"
          WORKTREE_SLUG: "{{ worktree.slug }}"
          RUN_ID: "{{ run.id }}"
        command: |
          set -eu
          set -- docker run --rm \
            --name "$CONNECT_CONTAINER" \
            --hostname "$CONNECT_CONTAINER" \
            --network "$KAFKA_NETWORK" \
            --label "runtree.worktree=$WORKTREE_SLUG" \
            --label "runtree.run=$RUN_ID" \
            -p "127.0.0.1:${CONNECT_PORT}:8083" \
            -e "CONNECT_BOOTSTRAP_SERVERS=${KAFKA_BOOTSTRAP}" \
            -e "CONNECT_GROUP_ID=kafbat-connect-${WORKTREE_SLUG}-${RUN_ID}" \
            -e CONNECT_CONFIG_STORAGE_TOPIC=_connect_configs \
            -e CONNECT_CONFIG_STORAGE_REPLICATION_FACTOR=1 \
            -e CONNECT_OFFSET_STORAGE_TOPIC=_connect_offset \
            -e CONNECT_OFFSET_STORAGE_REPLICATION_FACTOR=1 \
            -e CONNECT_STATUS_STORAGE_TOPIC=_connect_status \
            -e CONNECT_STATUS_STORAGE_REPLICATION_FACTOR=1 \
            -e CONNECT_KEY_CONVERTER=org.apache.kafka.connect.storage.StringConverter \
            -e CONNECT_VALUE_CONVERTER=org.apache.kafka.connect.storage.StringConverter \
            -e CONNECT_INTERNAL_KEY_CONVERTER=org.apache.kafka.connect.json.JsonConverter \
            -e CONNECT_INTERNAL_VALUE_CONVERTER=org.apache.kafka.connect.json.JsonConverter \
            -e "CONNECT_REST_ADVERTISED_HOST_NAME=${CONNECT_CONTAINER}" \
            -e "CONNECT_PLUGIN_PATH=/usr/share/java,/usr/share/confluent-hub-components"
          if [ -n "${SR_URL:-}" ]; then
            set -- "$@" \
              -e "CONNECT_KEY_CONVERTER_SCHEMA_REGISTRY_URL=${SR_URL}" \
              -e "CONNECT_VALUE_CONVERTER_SCHEMA_REGISTRY_URL=${SR_URL}"
          fi
          set -- "$@" confluentinc/cp-kafka-connect:7.8.0
          exec "$@"
        ready:
          http: "{{ origin }}/connectors"
          status: 200
          bodyContains: "["
          timeout: 120s
          interval: 2s
        health: true
        verify:
          connectors:
            http: "{{ origin }}/connectors"
            status: 200
            bodyContains: "["

  api:
    environments:
      docker:
        route:
          host: 127.0.0.1
        env:
          API_CONTAINER: "kafbat-ui-{{ worktree.slug }}-{{ run.id }}"
          API_PORT: "{{ port }}"
          WORKTREE_SLUG: "{{ worktree.slug }}"
          RUN_ID: "{{ run.id }}"
          AUTH_TYPE: DISABLED
          DYNAMIC_CONFIG_ENABLED: "false"
          SWAGGER_UI_ENABLED: "{{ services.swagger?.exports.enabled ?? 'false' }}"
          KAFKA_NETWORK: "{{ services.kafka?.exports.network ?? null }}"
          KAFKA_CLUSTERS_0_NAME: "{{ services.kafka?.exports.clusterName ?? null }}"
          KAFKA_CLUSTERS_0_BOOTSTRAPSERVERS: "{{ services.kafka?.exports.containerBootstrapServers ?? null }}"
          KAFKA_CLUSTERS_0_SCHEMAREGISTRY: "{{ services.registry?.exports.containerUrl ?? null }}"
          KAFKA_CLUSTERS_0_KAFKACONNECT_0_NAME: "{{ services.connect?.exports.name ?? null }}"
          KAFKA_CLUSTERS_0_KAFKACONNECT_0_ADDRESS: "{{ services.connect?.exports.containerUrl ?? null }}"
        command: |
          set -eu
          set -- docker run --rm \
            --name "$API_CONTAINER" \
            --label "runtree.worktree=$WORKTREE_SLUG" \
            --label "runtree.run=$RUN_ID" \
            -p "127.0.0.1:${API_PORT}:8080" \
            -e "AUTH_TYPE=${AUTH_TYPE}" \
            -e "DYNAMIC_CONFIG_ENABLED=${DYNAMIC_CONFIG_ENABLED}" \
            -e "SWAGGER_UI_ENABLED=${SWAGGER_UI_ENABLED}"
          if [ -n "${KAFKA_NETWORK:-}" ]; then
            docker network inspect "$KAFKA_NETWORK" >/dev/null 2>&1 || \
              docker network create --label "runtree.worktree=$WORKTREE_SLUG" --label "runtree.run=$RUN_ID" "$KAFKA_NETWORK" >/dev/null
            set -- "$@" --network "$KAFKA_NETWORK"
          fi
          if [ -n "${KAFKA_CLUSTERS_0_BOOTSTRAPSERVERS:-}" ]; then
            set -- "$@" \
              -e "KAFKA_CLUSTERS_0_NAME=${KAFKA_CLUSTERS_0_NAME}" \
              -e "KAFKA_CLUSTERS_0_BOOTSTRAPSERVERS=${KAFKA_CLUSTERS_0_BOOTSTRAPSERVERS}"
          fi
          if [ -n "${KAFKA_CLUSTERS_0_SCHEMAREGISTRY:-}" ]; then
            set -- "$@" -e "KAFKA_CLUSTERS_0_SCHEMAREGISTRY=${KAFKA_CLUSTERS_0_SCHEMAREGISTRY}"
          fi
          if [ -n "${KAFKA_CLUSTERS_0_KAFKACONNECT_0_ADDRESS:-}" ]; then
            set -- "$@" \
              -e "KAFKA_CLUSTERS_0_KAFKACONNECT_0_NAME=${KAFKA_CLUSTERS_0_KAFKACONNECT_0_NAME}" \
              -e "KAFKA_CLUSTERS_0_KAFKACONNECT_0_ADDRESS=${KAFKA_CLUSTERS_0_KAFKACONNECT_0_ADDRESS}"
          fi
          set -- "$@" ghcr.io/kafbat/kafka-ui:latest
          exec "$@"
        ready:
          http: "{{ origin }}/actuator/health"
          status: 200
          json:
            status: UP
          timeout: 120s
          interval: 2s
        health: true
        verify:
          actuator-health:
            http: "{{ origin }}/actuator/health"
            status: 200
            json:
              status: UP
          ui-home:
            http: "{{ origin }}/"
            status: 200
            bodyContains: ["<title>Kafbat UI</title>"]
          app-info:
            http: "{{ origin }}/api/info"
            status: 200
            json:
              build.version:
                "$nonEmpty": true
          clusters:
            http: "{{ origin }}/api/clusters"
            status: 200
            bodyContains: "["

      local:
        prepare: [api-build]
        route:
          host: 127.0.0.1
        env:
          AUTH_TYPE: DISABLED
          DYNAMIC_CONFIG_ENABLED: "false"
          DYNAMIC_CONFIG_PATH: "/tmp/kafbat-ui-{{ worktree.slug }}-{{ run.id }}/dynamic_config.yaml"
          CONFIG_RELATED_UPLOADS_DIR: "/tmp/kafbat-ui-{{ worktree.slug }}-{{ run.id }}/uploads"
          SWAGGER_UI_ENABLED: "{{ services.swagger?.exports.enabled ?? 'false' }}"
          KAFKA_CLUSTERS_0_NAME: "{{ services.kafka?.exports.clusterName ?? null }}"
          KAFKA_CLUSTERS_0_BOOTSTRAPSERVERS: "{{ services.kafka?.exports.hostBootstrapServers ?? null }}"
          KAFKA_CLUSTERS_0_SCHEMAREGISTRY: "{{ services.registry?.exports.hostUrl ?? null }}"
          KAFKA_CLUSTERS_0_KAFKACONNECT_0_NAME: "{{ services.connect?.exports.name ?? null }}"
          KAFKA_CLUSTERS_0_KAFKACONNECT_0_ADDRESS: "{{ services.connect?.exports.hostUrl ?? null }}"
        command: >-
          java --add-opens java.rmi/javax.rmi.ssl=ALL-UNNAMED
          -jar api/build/libs/api-0.0.1-SNAPSHOT.jar
          --server.address=127.0.0.1
          --server.port={{ port }}
        ready:
          http: "{{ origin }}/actuator/health"
          status: 200
          json:
            status: UP
          timeout: 120s
          interval: 2s
        health: true
        verify: &api-local-verify
          actuator-health:
            http: "{{ origin }}/actuator/health"
            status: 200
            json:
              status: UP
          app-info:
            http: "{{ origin }}/api/info"
            status: 200
            json:
              build.version: "0.0.1-SNAPSHOT"
          clusters:
            http: "{{ origin }}/api/clusters"
            status: 200
            bodyContains: "["

      bundled:
        prepare: [api-build-bundled]
        route:
          host: 127.0.0.1
        env:
          AUTH_TYPE: DISABLED
          DYNAMIC_CONFIG_ENABLED: "false"
          DYNAMIC_CONFIG_PATH: "/tmp/kafbat-ui-{{ worktree.slug }}-{{ run.id }}/dynamic_config.yaml"
          CONFIG_RELATED_UPLOADS_DIR: "/tmp/kafbat-ui-{{ worktree.slug }}-{{ run.id }}/uploads"
          SWAGGER_UI_ENABLED: "{{ services.swagger?.exports.enabled ?? 'false' }}"
          KAFKA_CLUSTERS_0_NAME: "{{ services.kafka?.exports.clusterName ?? null }}"
          KAFKA_CLUSTERS_0_BOOTSTRAPSERVERS: "{{ services.kafka?.exports.hostBootstrapServers ?? null }}"
          KAFKA_CLUSTERS_0_SCHEMAREGISTRY: "{{ services.registry?.exports.hostUrl ?? null }}"
          KAFKA_CLUSTERS_0_KAFKACONNECT_0_NAME: "{{ services.connect?.exports.name ?? null }}"
          KAFKA_CLUSTERS_0_KAFKACONNECT_0_ADDRESS: "{{ services.connect?.exports.hostUrl ?? null }}"
        command: >-
          java --add-opens java.rmi/javax.rmi.ssl=ALL-UNNAMED
          -jar api/build/libs/api-0.0.1-SNAPSHOT.jar
          --server.address=127.0.0.1
          --server.port={{ port }}
        ready:
          http: "{{ origin }}/actuator/health"
          status: 200
          json:
            status: UP
          timeout: 120s
          interval: 2s
        health: true
        verify:
          <<: *api-local-verify
          ui-home:
            http: "{{ origin }}/"
            status: 200
            bodyContains: ["<title>Kafbat UI</title>"]

      localtest:
        prepare: [api-build]
        route:
          host: 127.0.0.1
        env:
          SPRING_PROFILES_ACTIVE: localtest
          AUTH_TYPE: DISABLED
          DYNAMIC_CONFIG_ENABLED: "true"
          DYNAMIC_CONFIG_PATH: "/tmp/kafbat-ui-{{ worktree.slug }}-{{ run.id }}/dynamic_config.yaml"
          CONFIG_RELATED_UPLOADS_DIR: "/tmp/kafbat-ui-{{ worktree.slug }}-{{ run.id }}/uploads"
          SWAGGER_UI_ENABLED: "{{ services.swagger?.exports.enabled ?? 'false' }}"
          KAFKA_CLUSTERS_0_NAME: "{{ services.kafka?.exports.clusterName ?? null }}"
          KAFKA_CLUSTERS_0_BOOTSTRAPSERVERS: "{{ services.kafka?.exports.hostBootstrapServers ?? null }}"
          KAFKA_CLUSTERS_0_SCHEMAREGISTRY: "{{ services.registry?.exports.hostUrl ?? null }}"
          KAFKA_CLUSTERS_0_KAFKACONNECT_0_NAME: "{{ services.connect?.exports.name ?? null }}"
          KAFKA_CLUSTERS_0_KAFKACONNECT_0_ADDRESS: "{{ services.connect?.exports.hostUrl ?? null }}"
        command: >-
          java --add-opens java.rmi/javax.rmi.ssl=ALL-UNNAMED
          -jar api/build/libs/api-0.0.1-SNAPSHOT.jar
          --server.address=127.0.0.1
          --server.port={{ port }}
        ready:
          http: "{{ origin }}/actuator/health"
          status: 200
          json:
            status: UP
          timeout: 120s
          interval: 2s
        health: true
        verify: *api-local-verify

  frontend:
    environments:
      local:
        dir: frontend
        prepare: [contract-build, frontend-install, frontend-contract]
        route:
          host: 127.0.0.1
        env:
          BROWSER: "none"
          VITE_DEV_PROXY: "{{ services.api.origin }}"
        command: pnpm exec vite --host 127.0.0.1 --port {{ port }} --strictPort
        ready:
          http: "{{ origin }}/"
          status: 200
          bodyContains: ["<title>Kafbat UI</title>"]
          timeout: 60s
          interval: 2s
        health: true
        verify:
          home:
            http: "{{ origin }}/"
            status: 200
            bodyContains: ["<title>Kafbat UI</title>"]
          api-info-proxy:
            http: "{{ origin }}/actuator/info"
            status: 200
            json:
              build.artifact: api
              build.group: io.kafbat
          api-clusters-proxy:
            http: "{{ origin }}/api/clusters"
            status: 200
            bodyContains: "["

verify:
  cluster-online:
    command: |
      set -eu
      url="{{ services.api.origin }}/api/clusters"
      for i in $(seq 1 30); do
        body="$(curl -sf "$url" || true)"
        case "$body" in
          *'"name":"local"'*'"status":"ONLINE"'*) exit 0 ;;
        esac
        sleep 2
      done
      echo "Expected cluster 'local' ONLINE from $url, got: $body" >&2
      exit 1
    envFrom: kafka
  swagger-enabled:
    command: |
      set -eu
      if [ "{{ services.swagger.exports.enabled }}" = "true" ]; then
        curl -sfL "{{ services.api.origin }}/swagger-ui.html" | grep -q "<title>Swagger UI</title>"
      else
        ! curl -sfL "{{ services.api.origin }}/swagger-ui.html" | grep -q "<title>Swagger UI</title>"
      fi
```
