---
protocol_version: 1
protocol_commit: 73080476487e8b4a9d51f8ad02570cbf974705dc
trial_id: '40690886'
date: '2026-12-27'
project: kafbat
evaluation_mode: fresh
revision_policy: pinned
scenario: standard
fixture_report: null
baseline_report: null
baseline_runtree_commit: null
repo_url: https://github.com/kafbat/kafka-ui
repo_commit: 8682d6d0d16cfdc7b0d94c4b44923e7866a24074
repo_license: Apache-2.0
runtree_version: 0.2.0
runtree_commit: 73080476487e8b4a9d51f8ad02570cbf974705dc
runtree_dirty: false
binary_sha256: 2547fe485c523844b5f4e872eac763af0592405d5f507ae4aade2c00c4c98158
config_sha256: bcb440e5c9049d7b125f7b4535951afe8e0c1f63312e7a94ffb225e080fd7bac
replayable: false
preset: dev
selections:
  broker: local
  api: broker
  ui: local
agent_harness: other
model: gpt-6.1-terra
thinking_level: default
os_arch: Debian 13.7, Linux 6.18.64 x86_64
execution:
  location: cloud
  provider: Codex Cloud
  cpu_count: 4
  memory_gb: 16
  disk_free_gb: 14.0
  docker_available: true
  cache_state: mixed
  sandbox: workspace-write
outcome: blocked
assessment:
  judge_model: gpt-6.3-astra
  comparable: false
  blocker_category: network
  first_failed_gate: 2
  scenario_passed: null
gap_categories:
- ecosystem-quirk
- diagnostic-hint
rubric_score: null
rubric_scores:
  capability_decomposition: null
  env_and_endpoints: null
  worktree_isolation: null
  lifecycle: null
  verification: null
  diagnostics: null
timings_sec:
  turn1_setup: 423.528
  turn2_presets: null
  total_agent_setup: null
  cold_start: 53.3841
  second_worktree_start: null
tokens:
  input: null
  cache_read: null
  output: null
  thinking: null
  total: null
activity:
  agent_turns: 2
  total_tool_calls: null
  runtree_cli_calls: 47
  runtree_cli_errors: 8
verification:
  main_configured: null
  main_passed: null
  linked_configured: null
  linked_passed: null
gates:
  context_uncontaminated: true
  zero_app_source_diff: true
  schema_valid: true
  main_cold_start_and_verify: false
  independent_oracle_main: null
  concurrent_second_worktree: null
  clean_teardown: true
---

# Eval report · kafbat · fresh · `40690886`

## 1. Executive summary and gate results

**Blocked · 2/4 gates.** The broker accepted a message and exposed the seeded topic to a native client. The integrated API could not build because the network denied a pinned Maven dependency. The dashboard path remains unverified.

Temurin 25.0.5.1, Gradle 9.2.0, Node 22.24.0, pnpm 10.26.1, Docker 29.9.2 and confluent-kafka 2.16.2 were available. The Gradle distribution and Confluent Kafka 7.8.0 image were cached. After a certificate failure the coordinator configured npm in the disposable home to use the host CA bundle and verified the package lookup. The coordinator connection was interrupted while requesting network access. The archive excludes this trial from comparisons. The coordinator built the clean release locally and pinned the project before setup. The 75-minute agent budget excluded independent checks. Public dependency access was restricted to the host allowlist. No replay or matched baseline was selected. Prior Terra trials used macOS and Codex CLI, and Round 4 used Gemini.

## 2. Timing, usage and CLI activity

A fresh Codex Cloud subagent received no parent history. Its first launcher call returned the setup prompt from the candidate in the target checkout. The coordinator resumed the same agent with the catalog request. The audit covered the initial instructions, both responses and the private command record (37 launcher invocations). The same agent restated its second response after reconnection and confirmed checkout confinement. The original delivery time was unavailable, so Turn 2 and total setup time are null. Wall times include dispatch and response delivery. Token counters were unavailable. Unmeasured activity is null.

The first explicit API start failed during Gradle pnpm setup. The agent excluded that task to use installed pnpm and avoided copying generated API output into source. The build then encountered HTTP 403. The agent prepared the standalone frontend and retried verification after startup failed. Vite exited with `ESLINT_INVALID_OPTIONS`. The two subsequent targeted checks reported `SERVICE_NOT_RUNNING`. The agent also corrected a comma-joined diff request. In Turn 2 the agent added a broker, startup topic and `dev` preset. It confirmed the leader and replica for `runtree-demo` with the container CLI before API failure rolled back the run. Neither an explicit full selection nor the dashboard passed.

## 3. Main and linked worktrees

The source and environment audit passed with only the intended YAML. Explain accepted the default and named preset. After stop and an empty active list, bare start launched run `254a6fcb3fff`. Container `ca57569a8650` (image digest prefix `adc392d28a1e`) published 4150 on loopback. It used the bridge and two anonymous volumes. An independent native client observed the same advertised address, found the seed topic, created a separate disposable topic, received an acknowledgement for a fresh marker and deleted that topic.

Gradle failed resolving `org.apache.kafka:kafka-clients:7.9.10-ccs` for the serde module. The Confluent repository returned 403 again on the independent run. A separate retry was refused and Maven Central returned 404 for this version. API startup returned `SERVICE_EXITED` (exit 7). The five-second sample found zero active deployments. Verify exited 3 without executing checks. The integrated UI, API health and browser marker check could not run. No linked launch was attempted.

Rollback removed the container. Stop and daemon shutdown left no live process or listener. Docker returned to its original container, network and volume inventory, and the final Git audit passed.

## 4. Qualitative rubric

Unscored. The attempt lacked sufficient evidence for a valid setup assessment.

## 5. Product findings

- **[ecosystem-quirk]** The standalone frontend exited when its checker rejected ESLint options. Retrying verification confirmed the process had exited. Confirm the Vite checker and ESLint combination in an isolated frontend start once API dependencies are accessible.
- **[diagnostic-hint]** After Vite exited, the verification retry reported that the service was gone. When suggesting verification retries, distinguish a live runner from an exited runner and surface the restart path.

## 6. Authored `runtree.yaml`

The configuration below matches the original bytes. Use the prerequisites in section 1.

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: kafbat
routing: {mode: direct, host: 127.0.0.1}
prerequisites:
  java: {command: 'java -version', hint: 'Install Java 25.'}
  node: {command: 'node --version', hint: 'Install Node 22.'}
  pnpm: {command: 'pnpm --version', hint: 'Install pnpm 10.26.1.'}
presets:
  dev: {broker: local, api: broker, ui: local}
defaultPreset: dev
services:
  broker:
    environments:
      local:
        ports: [kafka]
        stdio: pipe
        command: >-
          docker run --rm --name ${COMPOSE_PROJECT_NAME:-runtree-kafbat}-{{ run.id }}
          -p 127.0.0.1:{{ ports.kafka }}:9092
          -e CLUSTER_ID=MkU3OEVBNTcwNTJENDM2Qk
          -e KAFKA_NODE_ID=1 -e KAFKA_PROCESS_ROLES=broker,controller
          -e KAFKA_CONTROLLER_QUORUM_VOTERS=1@localhost:29093
          -e KAFKA_CONTROLLER_LISTENER_NAMES=CONTROLLER
          -e KAFKA_LISTENER_SECURITY_PROTOCOL_MAP=INTERNAL:PLAINTEXT,EXTERNAL:PLAINTEXT,CONTROLLER:PLAINTEXT
          -e KAFKA_LISTENERS=INTERNAL://0.0.0.0:29092,EXTERNAL://0.0.0.0:9092,CONTROLLER://0.0.0.0:29093
          -e KAFKA_ADVERTISED_LISTENERS=INTERNAL://localhost:29092,EXTERNAL://127.0.0.1:{{ ports.kafka }}
          -e KAFKA_INTER_BROKER_LISTENER_NAME=INTERNAL
          -e KAFKA_OFFSETS_TOPIC_REPLICATION_FACTOR=1
          -e KAFKA_TRANSACTION_STATE_LOG_MIN_ISR=1 -e KAFKA_TRANSACTION_STATE_LOG_REPLICATION_FACTOR=1
          -e KAFKA_GROUP_INITIAL_REBALANCE_DELAY_MS=0
          confluentinc/cp-kafka:7.8.0
        ready:
          command: 'docker exec ${COMPOSE_PROJECT_NAME:-runtree-kafbat}-{{ run.id }} cub kafka-ready -b localhost:29092 1 2'
          timeout: 3m
        afterReady: [seed-topic]
        beforeStop: [stop-broker]
  api:
    environments:
      local: &api-local
        command: ./gradlew :api:bootRun -x :api:copyOpenApiSpecForSwagger -x :contract-typespec:pnpmSetup -Plocal_node=true --no-daemon
        env:
          SERVER_ADDRESS: 127.0.0.1
          SERVER_PORT: '{{ port }}'
        stdio: pipe
        route: true
        ready: {http: '{{ origin }}/actuator/health', timeout: 15m}
        verify:
          health: {http: '{{ origin }}/actuator/health', json: {status: UP}}
      broker:
        <<: *api-local
        dependsOn: [broker]
        requires: [ui]
        compatibleWith: {ui: local}
        env:
          SERVER_ADDRESS: 127.0.0.1
          SERVER_PORT: '{{ port }}'
          KAFKA_CLUSTERS_0_NAME: local
          KAFKA_CLUSTERS_0_BOOTSTRAPSERVERS: '127.0.0.1:{{ services.broker.ports.kafka }}'
        verify:
          health: {http: '{{ origin }}/actuator/health', json: {status: UP}}
          topic: {http: '{{ services.ui.origin }}/api/clusters/local/topics/runtree-demo', bodyContains: runtree-demo, timeout: 2m}
  ui:
    environments:
      local: &ui-local
        dir: frontend
        prepare: [frontend-deps, frontend-client]
        dependsOn: [api]
        command: pnpm dev --host 127.0.0.1 --port {{ port }} --strictPort
        env:
          VITE_DEV_PROXY: '{{ services.api.origin }}'
          BROWSER: none
        stdio: pipe
        route: true
        ready: {http: '{{ origin }}/', timeout: 2m}
        verify:
          home: {http: '{{ origin }}/', bodyContains: '<div id="root">'}
          proxy:
            command: 'test "$(curl -fsS {{ services.ui.origin }}/actuator/info)" = "$(curl -fsS {{ services.api.origin }}/actuator/info)"'
      standalone:
        <<: *ui-local
        dependsOn: []
        env: {BROWSER: none}
        verify:
          home: {http: '{{ origin }}/', bodyContains: '<div id="root">'}
tasks:
  seed-topic:
    command: 'docker exec ${COMPOSE_PROJECT_NAME:-runtree-kafbat}-{{ run.id }} kafka-topics --bootstrap-server localhost:29092 --create --if-not-exists --topic runtree-demo --partitions 1 --replication-factor 1'
    timeout: 2m
  stop-broker:
    command: 'docker stop ${COMPOSE_PROJECT_NAME:-runtree-kafbat}-{{ run.id }}'
    timeout: 1m
  frontend-deps:
    dir: frontend
    scope: worktree
    timeout: 15m
    check: test -x node_modules/.bin/vite
    command: pnpm install --frozen-lockfile
  frontend-client:
    dir: frontend
    scope: worktree
    timeout: 15m
    check: test -d src/generated-sources
    command: pnpm gen:sources
```
