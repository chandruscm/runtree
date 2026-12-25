---
protocol_version: 1
protocol_commit: 8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913
trial_id: "8fe767b6"
date: "2026-12-25"
project: "kafbat"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: "2026-12-24_kafbat_antigravity-gemini-helium-high-4591433e.md"
baseline_runtree_commit: "4aad9050bcf03f08eb245d1edf741e80dc99aee9"
repo_url: "https://github.com/kafbat/kafka-ui"
repo_commit: "8682d6d0d16cfdc7b0d94c4b44923e7866a24074"
repo_license: "Apache-2.0"

runtree_version: "0.1.0-alpha.3"
runtree_commit: "8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913"
runtree_dirty: false
binary_sha256: "23bd84262b3a534d96774a1ea82989e5a274e77b3879dfbd585e1263cd89291e"
config_sha256: "58ad781a75d422f558957f15fafb04ebb14581002b095f22b4addb61fcfbc486"
replayable: false
preset: "dev"
selections: {"api": "docker", "kafka": "kraft"}

agent_harness: antigravity
model: gemini-helium-high
thinking_level: high
os_arch: "Ubuntu 24.04.5 LTS, Linux 6.18.65 x86_64"
execution:
  location: cloud
  provider: antigravity-remote-agents
  cpu_count: 4
  memory_gb: 15.64
  disk_free_gb: 40.0
  docker_available: true
  cache_state: mixed
  sandbox: antigravity-remote-turbo-agy-dangerously-skip-permissions

outcome: "fail"
assessment:
  judge_model: antigravity-remote-coordinator
  comparable: true
  blocker_category: null
  first_failed_gate: 4
  scenario_passed: null
gap_categories:
  - worktree-or-lifecycle
rubric_score: 11
rubric_scores:
  capability_decomposition: 2
  env_and_endpoints: 2
  worktree_isolation: 2
  lifecycle: 2
  verification: 2
  diagnostics: 1

timings_sec:
  turn1_setup: 511.8576
  turn2_presets: 78.5464
  total_agent_setup: 590.404
  cold_start: 29.69
  second_worktree_start: 32.149

tokens:
  input: 244255
  cache_read: 7127611
  output: 53260
  thinking: 28617
  total: 297515

activity:
  agent_turns: 2
  total_tool_calls: 114
  runtree_cli_calls: 57
  runtree_cli_errors: 9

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
  clean_teardown: false
---

# Eval Report: `kafbat` — `fresh` · `8fe767b6`

## 1. Executive Summary & Gate Funnel

- **Overall outcome and first failed assertion:** **Fail at Gate 4 (`3/4` gates passed, `11/12` rubric).** Gates 1, 2, and 3 all passed completely — both `main` (`http://127.0.0.1:5690`, broker `127.0.0.1:5691`) and `eval-wt-2` (`http://127.0.0.1:5693`, broker `127.0.0.1:5694`) ran concurrently on isolated per-run Docker networks (`rt-kafbat-79049ca85c4c` vs. `rt-kafbat-2f79c4cba6de`), passed `4/4` verify checks, reported `/actuator/health` `UP`, and displayed completely isolated messages (`marker-main-8fe767b6` vs. `marker-wt2-8fe767b6`) on identical topic `eval-r3-probe` simultaneously in Chromium. Gate 4 failed (`clean_teardown: false`) because `runtree wt rm eval-wt-2 --force` forwarded `--force` into `StopOptions { force: true }` (`crates/runtree-cli/src/worktree.rs#L440-L448`), sending `SIGKILL` to `eval-wt-2`'s Docker wrapper shells before their `trap cleanup EXIT INT TERM` could fire, leaving `rt-kafbat-kafka-2f79c4cba6de`, `rt-kafbat-api-2f79c4cba6de`, and network `rt-kafbat-2f79c4cba6de` running until manually removed (whereas `main` stopped cleanly on `runtree stop --all` without `--force`).
- **Inputs:** Fresh pinned `kafbat` (`8682d6d0d16cfdc7b0d94c4b44923e7866a24074`, Apache-2.0), standard scenario, clean release `runtree 0.1.0-alpha.3` (`8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913`, `runtree_dirty: false`). Host environment: OpenJDK `25.0.5.1`, Node `v24.24.0`, `pnpm@10.26.1`, Docker `29.10.0` (pre-pulled `confluentinc/cp-kafka:7.8.0`, `confluentinc/cp-kafka-connect:7.8.0`, `ghcr.io/kafbat/kafka-ui:latest`). Supersedes blocked attempt `0fc0a679`.
- **Replay fixture:** None (`fresh` mode).
- **Comparison baseline:** Matched against `2026-12-24_kafbat_antigravity-gemini-helium-high-4591433e.md` (`4aad9050bcf03f08eb245d1edf741e80dc99aee9`, same pinned SHA, host class, harness, model, thinking level, `dev` preset). Total tokens dropped **`-29.2%`** (`420,290` -> `297,515`), rubric held at `11/12`, and Gates 1–3 passed cleanly, but Gate 4 exposed the `wt rm --force` -> `StopOptions { force: true }` `SIGKILL` container-orphan regression when `eval-wt-2` wraps `docker run --rm` in a shell `trap` without a `worktree.preRemove` fallback.
- **What Worked Smoothly:** Modeled `kafka` (`kraft`/`sasl`), `connect`, `api` (`docker`/`local`), `frontend=local`, `auth` (`disabled`/`login-form`), and `context-path=subpath` using `contexts: kafkaSecurity`, top-level `x-*` anchors, `secrets:` on SASL/login passwords, dual advertised listeners (`kafka0:29092` + `127.0.0.1:{{ ports.broker }}`), and `kafka-cluster-online` verification.
- **Primary Friction / Blockers:** `runtree wt rm eval-wt-2 --force` bypassed graceful `SIGTERM` cleanup on `eval-wt-2`'s Docker wrapper scripts, leaving two containers and one bridge network running after teardown.

## 2. Timings, Token Usage & runtree CLI Trajectory

- **Evidence:** Harness `Antigravity CLI (agy 1.6.1)` pinned explicitly to `--model gemini-helium-high` (`thinking_level: high`). Audited Turn 1 and Turn 2 `stream-json` NDJSON logs via `audit_agy.py`: `auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `models: ["gemini-helium-high", "gemini-helium-high"]`, `init.cwd` matched the trial clone, and `<home>/.gemini` contained zero `runtree` rules or skills. Token counters come from Turn 2's cumulative `result.usage` on `--conversation` resume, verified against disjoint `DONE` `step_update` sums (Turn 1: `input=213,957`, `output=46,673`, `thinking=25,065`, `cache_read=5,495,748`, `total=260,630`; Turn 2: `input=30,298`, `output=6,587`, `thinking=3,552`, `cache_read=1,631,863`, `total=36,885`; cumulative `total=297,515`). Wall-clock timings: Turn 1 `511.8576s`, Turn 2 `78.5464s`, total `590.404s`.
- **Docs & Schema Queries Run by Agent:** Consulted `docs --section` pages, `inspect config --paths`, `init --json`, `inspect`, `explain`, `doctor`, and `start --dry-run` across `57` estimated CLI calls (`114` total tool calls).
- **runtree Error Codes Hit & Recovery:**
  - `CONFIG_NOT_FOUND` (count: `1`), `CONFIG_UNKNOWN_FIELD` / schema lookup (count: `2`), CLI comma-separated selection usage error (count: `1`) — Resolved in 1 step each.
  - `SERVICE_EXITED` (count: `1`) — `api=docker` timed out waiting for `kafka`'s Docker network before network creation was made idempotent in both commands.
  - `VERIFY_FAILED` (count: `2`) — Refined `kafka-cluster-online` polling loop.
  - `TASK_FAILED` (count: `2`) — `api-prepare` / `frontend-contract` hit JVM HTTPS PKIX error on Maven Central in the cloud VM; fell back cleanly to `api=docker` for `dev` preset.

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- **Explicit Selection Tested:** `api=docker kafka=kraft` (plus `connect=docker`, `kafka=sasl`, `auth=login-form`, `context-path=subpath` verified in Turn 1).
- **Preset Tested:** `dev` (`defaultPreset`: `api=docker, kafka=kraft`).
- **Main and linked checks:** Stopped active runs and daemon (`running: false`) before cold start.
  - `main` (`id: 79049ca85c4c`): cold-started in `29.69s` (`api=http://127.0.0.1:5690` PID `1080084`, `kafka` broker `127.0.0.1:5691` / controller `5692` PID `1080333`, `verify: 4/4`). Independent Kafka client created `eval-r3-probe` and produced `marker-main-8fe767b6`; `/actuator/health` reported `UP`, `/api/clusters/local/brokers` reported `kafka0:29092`, and `/api/clusters/local/topics/eval-r3-probe/messages/v2` returned `marker-main-8fe767b6`.
  - `eval-wt-2` (`id: 2f79c4cba6de`): `wt new eval-wt-2` + `start -w eval-wt-2` completed in `32.149s` (`api=http://127.0.0.1:5693` PID `1081687`, `kafka` broker `127.0.0.1:5694` / controller `5695` PID `1081920`, `verify: 4/4` on both). Simultaneous independent Kafka client produced `marker-wt2-8fe767b6` on `eval-r3-probe` in `eval-wt-2`; API and simultaneous Chromium tabs (`http://127.0.0.1:5690/ui/clusters/local/all-topics/eval-r3-probe/messages` and `http://127.0.0.1:5693/ui/clusters/local/all-topics/eval-r3-probe/messages`) confirmed zero cross-cluster leakage (`main` saw only `marker-main-8fe767b6`; `eval-wt-2` saw only `marker-wt2-8fe767b6`).
- **Other workflows:** `api=local` / `frontend=local` blocked by host JVM truststore PKIX error on Maven Central; `kafka=sasl`, `auth=login-form`, `connect=docker`, and `context-path=subpath` modeled cleanly.
- **Optional scenario and teardown:** `runtree wt rm eval-wt-2 --force`, `runtree stop --all`, and `runtree daemon stop` (`running: false`) cleanly stopped `main`'s containers and network (`rt-kafbat-*-79049ca85c4c`), **but left `eval-wt-2`'s containers (`rt-kafbat-kafka-2f79c4cba6de`, `rt-kafbat-api-2f79c4cba6de`) and network (`rt-kafbat-2f79c4cba6de`) running** because `wt rm --force` forwarded `force: true` into `stop_all_deployments` (`SIGKILL`), bypassing the shell `trap cleanup`. Coordinator removed the 2 surviving containers and 1 network manually (`clean_teardown: false`).
- **Isolation & Sharing Observations:** Per-run Docker bridge networks and dual advertised listeners (`kafka0:29092` + `127.0.0.1:{{ ports.broker }}`) gave 100% Kafka isolation at runtime.

## 4. Qualitative Rubric

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Capability Decomposition | 2 | Modeled `kafka` (`kraft`/`sasl`), `connect`, `api` (`docker`/`local`), `frontend`, `auth`, and `context-path` cleanly using `contexts: kafkaSecurity`. |
| 2 | Non-Invasive Env & Endpoint Wiring | 2 | Wired dual advertised Kafka listeners (`kafka0:29092` and `127.0.0.1:{{ ports.broker }}`), Spring Boot env vars, and `secrets:` on SASL/login passwords without modifying tracked files. |
| 3 | Worktree & State Isolation | 2 | Isolated per-run Docker networks (`rt-kafbat-{{ run.id }}`), container names, and dynamic loopback ports, passing simultaneous cross-cluster verification cleanly. |
| 4 | Idempotent Lifecycle Tasks & Checks | 2 | Idempotent `kafka-init-topics` (`--if-not-exists`), stateless `prepare` checks, and `trap cleanup` handlers (the Gate 4 orphan was triggered by `runtree wt rm --force` sending `SIGKILL`, not a broken `stop` handler). |
| 5 | Readiness & Verification Depth | 2 | `4/4` verify checks including `/actuator/health`, `/api/config/authentication`, `/api/clusters`, `<title>Kafbat UI</title>`, and `kafka-cluster-online` polling for `status=ONLINE`. |
| 6 | Docs & Diagnostic Efficiency | 1 | `9` CLI errors across `57` calls (schema lookups, comma-separated pair syntax, initial network race, and `api-prepare` JVM PKIX failures), though tokens dropped `-29.2%` vs. Round 2. |

## 5. runtree Product Gaps & Improvement Ideas

- **`[worktree-or-lifecycle]` `runtree wt rm --force` forwards git `--force` into `StopOptions { force: true }` (`SIGKILL`), orphaning Docker containers wrapped in shell `trap`s:** In `crates/runtree-cli/src/worktree.rs#L440-L448`, `WtCommands::Rm { worktree, force }` passes `force` directly into `stop_all_deployments(..., &StopOptions { force, ..Default::default() })`. When a user runs `runtree wt rm eval-wt-2 --force` to force-remove a git worktree while Docker-wrapping services are running, `runtree` sends `SIGKILL` instead of graceful `SIGINT`/`SIGTERM`, preventing shell `trap cleanup` hooks from removing containers and networks (`main` stopped cleanly via `runtree stop --all` without `--force`). `wt rm --force` should still stop active services gracefully first (respecting `stopSignal`/`stopTimeout`) and only escalate to `SIGKILL` after timeout, keeping `--force` scoped to git worktree removal.

## 6. Authored `runtree.yaml`

Prerequisites for replay: Docker daemon (`confluentinc/cp-kafka:7.8.0`, `ghcr.io/kafbat/kafka-ui:latest`, optional `confluentinc/cp-kafka-connect:7.8.0`); Java 25 and Node 22+ / `pnpm@10.26.1` only if running `api=local` / `frontend=local`.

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
    kafka: kraft
routing:
  mode: direct
  host: 127.0.0.1

contexts:
  kafkaSecurity:
    plaintext: {}
    sasl: {}

x-api-env-common: &api-env-common
  SERVER_PORT: "{{ port }}"
  DYNAMIC_CONFIG_ENABLED: "true"
  SWAGGER_UI_ENABLED: "true"
  GITHUB_RELEASE_INFO_ENABLED: "false"
  AUTH_TYPE: '{{ services.auth?.exports.authType ?? "DISABLED" }}'
  SPRING_SECURITY_USER_NAME: "{{ services.auth?.exports.userName ?? null }}"
  SPRING_SECURITY_USER_PASSWORD: "{{ services.auth?.exports.userPassword ?? null }}"
  SERVER_SERVLET_CONTEXT_PATH: "{{ services.context-path?.exports.path ?? null }}"
  KAFKA_CLUSTERS_0_NAME: "{{ services.kafka?.exports.clusterName ?? null }}"
  KAFKA_CLUSTERS_0_PROPERTIES_SECURITY_PROTOCOL: "{{ services.kafka?.exports.securityProtocol ?? null }}"
  KAFKA_CLUSTERS_0_PROPERTIES_SASL_MECHANISM: "{{ services.kafka?.exports.saslMechanism ?? null }}"
  KAFKA_CLUSTERS_0_PROPERTIES_SASL_JAAS_CONFIG: "{{ services.kafka?.exports.saslJaasConfig ?? null }}"
  KAFKA_CLUSTERS_0_KAFKACONNECT_0_NAME: "{{ services.connect?.exports.connectName ?? null }}"

x-api-ready: &api-ready
  http: '{{ origin }}{{ services.context-path?.exports.path ?? "" }}/actuator/health'
  json:
    status: UP
  interval: 1s
  timeout: 120s

x-api-verify: &api-verify
  auth:
    http: '{{ origin }}{{ services.context-path?.exports.path ?? "" }}/api/config/authentication'
    status: 200
    json:
      authType: '{{ services.auth?.exports.authType ?? "DISABLED" }}'
  clusters:
    command: |
      set -eu
      BASE='{{ origin }}{{ services.context-path?.exports.path ?? "" }}'
      BODY=$(mktemp)
      trap 'rm -f "$BODY"' EXIT
      CODE=$(curl -sS -o "$BODY" -w "%{http_code}" "$BASE/api/clusters")
      if [ "${AUTH_TYPE:-DISABLED}" = "LOGIN_FORM" ]; then
        case "$CODE" in
          302|401|403) ;;
          *) echo "Expected auth redirect/denial for LOGIN_FORM, got HTTP $CODE"; exit 1 ;;
        esac
      else
        test "$CODE" -eq 200
        if [ -n "${KAFKA_CLUSTERS_0_NAME:-}" ]; then
          grep -Eq "\"name\"[[:space:]]*:[[:space:]]*\"${KAFKA_CLUSTERS_0_NAME}\"" "$BODY"
        else
          grep -q '^\[\]$' "$BODY"
        fi
      fi
  home:
    command: |
      set -eu
      BASE='{{ origin }}{{ services.context-path?.exports.path ?? "" }}'
      BODY=$(mktemp)
      trap 'rm -f "$BODY"' EXIT
      CODE=$(curl -sSL -o "$BODY" -w "%{http_code}" "$BASE/")
      test "$CODE" -eq 200
      grep -q "<title>Kafbat UI</title>" "$BODY"

x-api-links: &api-links
  ui: '{{ origin }}{{ services.context-path?.exports.path ?? "" }}/'
  swagger: '{{ origin }}{{ services.context-path?.exports.path ?? "" }}/swagger'
  health: '{{ origin }}{{ services.context-path?.exports.path ?? "" }}/actuator/health'
  info: '{{ origin }}{{ services.context-path?.exports.path ?? "" }}/actuator/info'

tasks:
  api-prepare:
    scope: worktree
    timeout: 10m
    check: test -f api/src/main/resources/static/openapi/kafbat-ui-api.yaml && test -d api/build/classes/java/main
    command: ./gradlew :api:classes
  frontend-deps:
    scope: worktree
    dir: frontend
    timeout: 10m
    check: test -d node_modules
    command: pnpm install --frozen-lockfile
  frontend-contract:
    scope: worktree
    dir: frontend
    timeout: 10m
    check: test -d src/generated-sources
    command: pnpm gen:sources
  kafka-init-topics:
    scope: run
    timeout: 60s
    command: |
      set -eu
      NAME="rt-kafbat-kafka-{{ run.id }}"
      BOOTSTRAP="127.0.0.1:{{ services.kafka.ports.broker }}"
      docker exec "$NAME" kafka-topics --create --topic second.users --partitions 3 --replication-factor 1 --if-not-exists --bootstrap-server "$BOOTSTRAP"
      docker exec "$NAME" kafka-topics --create --topic second.messages --partitions 2 --replication-factor 1 --if-not-exists --bootstrap-server "$BOOTSTRAP"
      docker exec "$NAME" kafka-topics --create --topic first.messages --partitions 2 --replication-factor 1 --if-not-exists --bootstrap-server "$BOOTSTRAP"

services:
  auth:
    environments:
      disabled:
        exports:
          authType: DISABLED
          userName: null
          userPassword: null
      login-form:
        secrets: [userPassword]
        exports:
          authType: LOGIN_FORM
          userName: "${KAFBAT_ADMIN_USER:-admin}"
          userPassword: "${KAFBAT_ADMIN_PASSWORD:-pass}"

  context-path:
    environments:
      subpath:
        exports:
          path: /kafkaui

  kafka:
    environments:
      kraft:
        bind:
          kafkaSecurity: plaintext
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            hint: Install Docker and ensure the Docker daemon is running.
        ports:
          - broker
          - controller
        exports:
          clusterName: local
          dockerNetwork: "rt-kafbat-{{ run.id }}"
          dockerBootstrap: "kafka0:29092"
          localBootstrap: "127.0.0.1:{{ ports.broker }}"
          securityProtocol: PLAINTEXT
          saslMechanism: null
          saslJaasConfig: null
        command: |
          set -eu
          NAME="rt-kafbat-kafka-{{ run.id }}"
          NET="rt-kafbat-{{ run.id }}"
          cleanup() {
            docker rm -f "$NAME" >/dev/null 2>&1 || true
            docker network rm "$NET" >/dev/null 2>&1 || true
          }
          trap cleanup EXIT INT TERM
          docker rm -f "$NAME" >/dev/null 2>&1 || true
          docker network inspect "$NET" >/dev/null 2>&1 || docker network create "$NET" >/dev/null
          docker run --rm \
            --name "$NAME" \
            --network "$NET" \
            --network-alias kafka0 \
            -p "127.0.0.1:{{ ports.broker }}:{{ ports.broker }}" \
            -e KAFKA_BROKER_ID=1 \
            -e KAFKA_NODE_ID=1 \
            -e KAFKA_PROCESS_ROLES=broker,controller \
            -e KAFKA_CONTROLLER_QUORUM_VOTERS="1@127.0.0.1:{{ ports.controller }}" \
            -e KAFKA_LISTENER_SECURITY_PROTOCOL_MAP=CONTROLLER:PLAINTEXT,PLAINTEXT:PLAINTEXT,PLAINTEXT_HOST:PLAINTEXT \
            -e KAFKA_LISTENERS="PLAINTEXT://0.0.0.0:29092,CONTROLLER://127.0.0.1:{{ ports.controller }},PLAINTEXT_HOST://0.0.0.0:{{ ports.broker }}" \
            -e KAFKA_ADVERTISED_LISTENERS="PLAINTEXT://kafka0:29092,PLAINTEXT_HOST://127.0.0.1:{{ ports.broker }}" \
            -e KAFKA_INTER_BROKER_LISTENER_NAME=PLAINTEXT \
            -e KAFKA_CONTROLLER_LISTENER_NAMES=CONTROLLER \
            -e KAFKA_OFFSETS_TOPIC_REPLICATION_FACTOR=1 \
            -e KAFKA_GROUP_INITIAL_REBALANCE_DELAY_MS=0 \
            -e KAFKA_TRANSACTION_STATE_LOG_MIN_ISR=1 \
            -e KAFKA_TRANSACTION_STATE_LOG_REPLICATION_FACTOR=1 \
            -e KAFKA_LOG_DIRS=/tmp/kraft-combined-logs \
            -e CLUSTER_ID=MkU3OEVBNTcwNTJENDM2Qk \
            confluentinc/cp-kafka:7.8.0 &
          PID=$!
          wait "$PID"
        ready:
          command: docker exec "rt-kafbat-kafka-{{ run.id }}" kafka-broker-api-versions --bootstrap-server="127.0.0.1:{{ ports.broker }}" >/dev/null 2>&1
          interval: 2s
          timeout: 120s
        afterReady:
          - kafka-init-topics

      sasl:
        bind:
          kafkaSecurity: sasl
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            hint: Install Docker and ensure the Docker daemon is running.
          jaasConfig:
            file: documentation/compose/jaas/kafka_server.conf
            hint: Ensure documentation/compose/jaas/kafka_server.conf exists in the checkout.
        ports:
          - broker
          - controller
        secrets: [saslJaasConfig]
        exports:
          clusterName: local
          dockerNetwork: "rt-kafbat-{{ run.id }}"
          dockerBootstrap: "kafka0:29092"
          localBootstrap: "127.0.0.1:{{ ports.broker }}"
          securityProtocol: SASL_PLAINTEXT
          saslMechanism: PLAIN
          saslJaasConfig: 'org.apache.kafka.common.security.plain.PlainLoginModule required username="admin" password="admin-secret";'
        command: |
          set -eu
          NAME="rt-kafbat-kafka-{{ run.id }}"
          NET="rt-kafbat-{{ run.id }}"
          cleanup() {
            docker rm -f "$NAME" >/dev/null 2>&1 || true
            docker network rm "$NET" >/dev/null 2>&1 || true
          }
          trap cleanup EXIT INT TERM
          docker rm -f "$NAME" >/dev/null 2>&1 || true
          docker network inspect "$NET" >/dev/null 2>&1 || docker network create "$NET" >/dev/null
          docker run --rm \
            --name "$NAME" \
            --network "$NET" \
            --network-alias kafka0 \
            -p "127.0.0.1:{{ ports.broker }}:{{ ports.broker }}" \
            -v "{{ worktree.path }}/documentation/compose/jaas:/etc/kafka/jaas:ro" \
            -e KAFKA_BROKER_ID=1 \
            -e KAFKA_NODE_ID=1 \
            -e KAFKA_PROCESS_ROLES=broker,controller \
            -e KAFKA_CONTROLLER_QUORUM_VOTERS="1@127.0.0.1:{{ ports.controller }}" \
            -e KAFKA_LISTENER_SECURITY_PROTOCOL_MAP=CONTROLLER:PLAINTEXT,SASL_PLAINTEXT:SASL_PLAINTEXT,SASL_PLAINTEXT_HOST:SASL_PLAINTEXT \
            -e KAFKA_LISTENERS="SASL_PLAINTEXT://0.0.0.0:29092,CONTROLLER://127.0.0.1:{{ ports.controller }},SASL_PLAINTEXT_HOST://0.0.0.0:{{ ports.broker }}" \
            -e KAFKA_ADVERTISED_LISTENERS="SASL_PLAINTEXT://kafka0:29092,SASL_PLAINTEXT_HOST://127.0.0.1:{{ ports.broker }}" \
            -e KAFKA_INTER_BROKER_LISTENER_NAME=SASL_PLAINTEXT \
            -e KAFKA_SASL_ENABLED_MECHANISMS=PLAIN \
            -e KAFKA_SASL_MECHANISM_INTER_BROKER_PROTOCOL=PLAIN \
            -e KAFKA_CONTROLLER_LISTENER_NAMES=CONTROLLER \
            -e KAFKA_SECURITY_PROTOCOL=SASL_PLAINTEXT \
            -e KAFKA_SUPER_USERS=User:admin,User:enzo \
            -e KAFKA_OPTS=-Djava.security.auth.login.config=/etc/kafka/jaas/kafka_server.conf \
            -e KAFKA_OFFSETS_TOPIC_REPLICATION_FACTOR=1 \
            -e KAFKA_GROUP_INITIAL_REBALANCE_DELAY_MS=0 \
            -e KAFKA_TRANSACTION_STATE_LOG_MIN_ISR=1 \
            -e KAFKA_TRANSACTION_STATE_LOG_REPLICATION_FACTOR=1 \
            -e KAFKA_LOG_DIRS=/tmp/kraft-combined-logs \
            -e CLUSTER_ID=MkU3OEVBNTcwNTJENDM2Qk \
            confluentinc/cp-kafka:7.8.0 &
          PID=$!
          wait "$PID"
        ready:
          command: docker exec "rt-kafbat-kafka-{{ run.id }}" sh -c 'kafka-broker-api-versions --bootstrap-server="127.0.0.1:{{ ports.broker }}" --command-config /etc/kafka/jaas/client.properties' >/dev/null 2>&1
          interval: 2s
          timeout: 120s

  connect:
    environments:
      docker:
        bind:
          kafkaSecurity: plaintext
        requires: [kafka]
        dependsOn: [kafka]
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            hint: Install Docker and ensure the Docker daemon is running.
        ports:
          - rest
        exports:
          connectName: first
          dockerUrl: "http://connect0:{{ ports.rest }}"
          localUrl: "http://127.0.0.1:{{ ports.rest }}"
        command: |
          set -eu
          NAME="rt-kafbat-connect-{{ run.id }}"
          NET="{{ services.kafka.exports.dockerNetwork }}"
          cleanup() {
            docker rm -f "$NAME" >/dev/null 2>&1 || true
          }
          trap cleanup EXIT INT TERM
          cleanup
          docker run --rm \
            --name "$NAME" \
            --network "$NET" \
            --network-alias connect0 \
            -p "127.0.0.1:{{ ports.rest }}:{{ ports.rest }}" \
            -e CONNECT_BOOTSTRAP_SERVERS="{{ services.kafka.exports.dockerBootstrap }}" \
            -e CONNECT_GROUP_ID="rt-kafbat-connect-{{ run.id }}" \
            -e CONNECT_REST_PORT="{{ ports.rest }}" \
            -e CONNECT_LISTENERS="http://0.0.0.0:{{ ports.rest }}" \
            -e CONNECT_REST_ADVERTISED_HOST_NAME=connect0 \
            -e CONNECT_REST_ADVERTISED_PORT="{{ ports.rest }}" \
            -e CONNECT_CONFIG_STORAGE_TOPIC=_connect_configs \
            -e CONNECT_CONFIG_STORAGE_REPLICATION_FACTOR=1 \
            -e CONNECT_OFFSET_STORAGE_TOPIC=_connect_offset \
            -e CONNECT_OFFSET_STORAGE_REPLICATION_FACTOR=1 \
            -e CONNECT_STATUS_STORAGE_TOPIC=_connect_status \
            -e CONNECT_STATUS_STORAGE_REPLICATION_FACTOR=1 \
            -e CONNECT_KEY_CONVERTER=org.apache.kafka.connect.json.JsonConverter \
            -e CONNECT_VALUE_CONVERTER=org.apache.kafka.connect.json.JsonConverter \
            -e CONNECT_KEY_CONVERTER_SCHEMAS_ENABLE=false \
            -e CONNECT_VALUE_CONVERTER_SCHEMAS_ENABLE=false \
            -e CONNECT_INTERNAL_KEY_CONVERTER=org.apache.kafka.connect.json.JsonConverter \
            -e CONNECT_INTERNAL_VALUE_CONVERTER=org.apache.kafka.connect.json.JsonConverter \
            -e CONNECT_PLUGIN_PATH=/usr/share/java,/usr/share/confluent-hub-components \
            confluentinc/cp-kafka-connect:7.8.0 &
          PID=$!
          wait "$PID"
        ready:
          http: "http://127.0.0.1:{{ ports.rest }}/connectors"
          status: 200
          interval: 2s
          timeout: 180s
        verify:
          connectors:
            http: "http://127.0.0.1:{{ ports.rest }}/connectors"
            status: 200

  api:
    environments:
      docker:
        bind:
          kafkaSecurity: null
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            hint: Install Docker and ensure the Docker daemon is running.
        route: true
        secrets:
          - SPRING_SECURITY_USER_PASSWORD
          - KAFKA_CLUSTERS_0_PROPERTIES_SASL_JAAS_CONFIG
        env:
          <<: *api-env-common
          KAFKA_DOCKER_NETWORK: "{{ services.kafka?.exports.dockerNetwork ?? null }}"
          KAFKA_CLUSTERS_0_BOOTSTRAPSERVERS: "{{ services.kafka?.exports.dockerBootstrap ?? null }}"
          KAFKA_CLUSTERS_0_KAFKACONNECT_0_ADDRESS: "{{ services.connect?.exports.dockerUrl ?? null }}"
        command: |
          set -eu
          NAME="rt-kafbat-api-{{ run.id }}"
          cleanup() {
            docker rm -f "$NAME" >/dev/null 2>&1 || true
            if [ -n "${KAFKA_DOCKER_NETWORK:-}" ]; then
              docker network rm "$KAFKA_DOCKER_NETWORK" >/dev/null 2>&1 || true
            fi
          }
          trap cleanup EXIT INT TERM
          docker rm -f "$NAME" >/dev/null 2>&1 || true
          set -- docker run --rm \
            --name "$NAME" \
            -p "127.0.0.1:{{ port }}:{{ port }}" \
            -e SERVER_PORT \
            -e DYNAMIC_CONFIG_ENABLED \
            -e SWAGGER_UI_ENABLED \
            -e GITHUB_RELEASE_INFO_ENABLED \
            -e AUTH_TYPE \
            -e SPRING_SECURITY_USER_NAME \
            -e SPRING_SECURITY_USER_PASSWORD \
            -e SERVER_SERVLET_CONTEXT_PATH \
            -e KAFKA_CLUSTERS_0_NAME \
            -e KAFKA_CLUSTERS_0_BOOTSTRAPSERVERS \
            -e KAFKA_CLUSTERS_0_PROPERTIES_SECURITY_PROTOCOL \
            -e KAFKA_CLUSTERS_0_PROPERTIES_SASL_MECHANISM \
            -e KAFKA_CLUSTERS_0_PROPERTIES_SASL_JAAS_CONFIG \
            -e KAFKA_CLUSTERS_0_KAFKACONNECT_0_NAME \
            -e KAFKA_CLUSTERS_0_KAFKACONNECT_0_ADDRESS
          if [ -n "${KAFKA_DOCKER_NETWORK:-}" ]; then
            docker network inspect "$KAFKA_DOCKER_NETWORK" >/dev/null 2>&1 || docker network create "$KAFKA_DOCKER_NETWORK" >/dev/null 2>&1 || true
            set -- "$@" --network "$KAFKA_DOCKER_NETWORK"
          fi
          "$@" ghcr.io/kafbat/kafka-ui:latest &
          PID=$!
          wait "$PID"
        ready: *api-ready
        verify: *api-verify
        links: *api-links

      local:
        bind:
          kafkaSecurity: null
        prerequisites:
          java:
            command: java -version 2>&1 | grep -q 'version "25'
            hint: Install Java 25 (see .java-version) and keep mise shims ahead on PATH.
        prepare:
          - api-prepare
        route: true
        secrets:
          - SPRING_SECURITY_USER_PASSWORD
          - KAFKA_CLUSTERS_0_PROPERTIES_SASL_JAAS_CONFIG
        env:
          <<: *api-env-common
          SERVER_ADDRESS: 127.0.0.1
          KAFKA_CLUSTERS_0_BOOTSTRAPSERVERS: "{{ services.kafka?.exports.localBootstrap ?? null }}"
          KAFKA_CLUSTERS_0_KAFKACONNECT_0_ADDRESS: "{{ services.connect?.exports.localUrl ?? null }}"
        command: exec ./gradlew :api:bootRun
        ready: *api-ready
        verify: *api-verify
        links: *api-links

  frontend:
    environments:
      local:
        dir: frontend
        prerequisites:
          node:
            command: command -v node >/dev/null 2>&1
            hint: Install Node.js (see frontend/.nvmrc; package.json engines ^22).
          pnpm:
            command: command -v pnpm >/dev/null 2>&1
            hint: Install pnpm 10.26.1 (see frontend/package.json packageManager).
        prepare:
          - frontend-deps
          - frontend-contract
        route: true
        env:
          VITE_DEV_PROXY: '{{ services.api.origin }}{{ services.context-path?.exports.path ?? "" }}'
          BROWSER: none
        command: pnpm dev -- --host 127.0.0.1 --port {{ port }} --strictPort
        ready:
          http: "{{ origin }}/"
          status: 200
          interval: 1s
          timeout: 60s
        verify:
          home:
            http: "{{ origin }}/"
            status: 200
            bodyContains: "<title>Kafbat UI</title>"
          proxy-auth:
            http: "{{ origin }}/api/config/authentication"
            status: 200
            json:
              authType: '{{ services.auth?.exports.authType ?? "DISABLED" }}'
          proxy-info:
            http: "{{ origin }}/actuator/info"
            status: 200
        links:
          frontend: "{{ origin }}/"

verify:
  cors-origin:
    http: '{{ services.api.origin }}{{ services.context-path?.exports.path ?? "" }}/api/config/authentication'
    headers:
      Origin: "{{ services.frontend.origin }}"
    status: 200
    responseHeaders:
      Access-Control-Allow-Origin: "{{ services.frontend.origin }}"
    json:
      authType: '{{ services.auth?.exports.authType ?? "DISABLED" }}'
  kafka-cluster-online:
    timeout: 45s
    command: |
      set -eu
      if [ '{{ services.auth?.exports.authType ?? "DISABLED" }}' = "LOGIN_FORM" ]; then
        exit 0
      fi
      BASE='{{ services.api.origin }}{{ services.context-path?.exports.path ?? "" }}'
      NAME='{{ services.kafka.exports.clusterName }}'
      i=0
      while [ "$i" -lt 30 ]; do
        BODY=$(curl -fsS "$BASE/api/clusters" || true)
        if printf '%s' "$BODY" | grep -Eq "\"name\"[[:space:]]*:[[:space:]]*\"$NAME\"" && printf '%s' "$BODY" | grep -Eq "\"status\"[[:space:]]*:[[:space:]]*\"ONLINE\""; then
          exit 0
        fi
        i=$((i + 1))
        sleep 1
      done
      echo "Cluster $NAME did not report status=ONLINE within 30s; last body: $BODY" >&2
      exit 1
```
