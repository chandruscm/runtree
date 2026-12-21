---
protocol_version: 1
protocol_commit: 234ca06c078d690dc9bc461f1c74c1fbfb3ebe5b
trial_id: kf01
date: "2026-12-20"
project: kafbat
evaluation_mode: fresh
revision_policy: pinned
scenario: standard
fixture_report: null
baseline_report: null
baseline_runtree_commit: null
repo_url: "https://github.com/kafbat/kafka-ui"
repo_commit: 8682d6d0d16cfdc7b0d94c4b44923e7866a24074
repo_license: Apache-2.0

runtree_version: 0.1.0-alpha.3
runtree_commit: 234ca06c078d690dc9bc461f1c74c1fbfb3ebe5b
runtree_dirty: false
binary_sha256: d946cf6c00b5d78d60e94d591a530a4861293816282360605628430dfe13460c
config_sha256: 4643e9bec7354c22a8d48546141379624bb7086292906a75f78853e36506eca3
replayable: false
preset: dev
selections: {"api": "broker", "broker": "local", "frontend": "local"}

agent_harness: codex-cli
model: gpt-6.1-terra
thinking_level: default
os_arch: "macOS 26.3.2, Darwin 25.3.0 arm64"
execution:
  location: local
  provider: null
  cpu_count: 10
  memory_gb: 24
  disk_free_gb: 15.3
  docker_available: true
  cache_state: mixed
  sandbox: codex-workspace-write

outcome: fail
assessment:
  judge_model: gpt-6.3-astra
  comparable: true
  blocker_category: null
  first_failed_gate: 2
  scenario_passed: null
gap_categories: ["worktree-or-lifecycle", "diagnostic-hint", "docs-or-prompt", "ecosystem-quirk"]
rubric_score: 6
rubric_scores:
  capability_decomposition: 2
  env_and_endpoints: 1
  worktree_isolation: 0
  lifecycle: 1
  verification: 1
  diagnostics: 1

timings_sec:
  turn1_setup: 218.1417
  turn2_presets: 197.5103
  total_agent_setup: 415.652
  cold_start: 11.2378
  second_worktree_start: 4.3016

tokens:
  input: 4302318
  cache_read: 4227657
  output: 14135
  thinking: 4830
  total: 4316453

activity:
  agent_turns: 2
  total_tool_calls: 67
  runtree_cli_calls: 55
  runtree_cli_errors: 10

verification:
  main_configured: 3
  main_passed: 2
  linked_configured: 3
  linked_passed: 0
gates:
  context_uncontaminated: true
  zero_app_source_diff: true
  schema_valid: true
  main_cold_start_and_verify: false
  independent_oracle_main: false
  concurrent_second_worktree: false
  clean_teardown: true
---

# Eval Report: `kafbat` — `fresh` · `kf01`

## 1. Executive Summary & Gate Funnel

**Fail, Gate 2.** An independent Kafka client published a message that
the Kafbat API returned exactly. The dashboard exited, so a developer
could not inspect it there. The second checkout contested the broker port.

Fresh pinned standard job, clean local release, 60 minutes for setup.
No prior matched report or replay. Public packages, disposable local
resources, loopback only. Reserved 8080 for an unrelated listener.
Temurin 25.0.5.1, Gradle 9.2.0 wrapper, Node 22.22.2, pnpm 10.26.1,
Chrome 159 and confluent-kafka 2.16.2. Docker 29.4.0 arm64 with 10 CPUs,
7.8 GiB and Compose 5.1.1. Pre-pulled `confluentinc/cp-kafka:7.8.0`;
fresh application and Gradle caches.

## 2. Timings, Token Usage & Runtree CLI Trajectory

Codex CLI 0.165.0. Reviewed initial context, environment, both turns and
command history. Relative frontend links were internal to the checkout.
No outer Runtree files found. Used final cumulative counters; cached
input and reasoning included. Counted model tools separately from CLI
invocations and included individual failures within shell groups.

- Consulted authoring, walkthrough, worktrees, verify, tasks, env,
  composition, patterns, routing and environment, prerequisite, readiness,
  task and root schemas. `INVALID_SELECTION` once in `inspect diff`;
  after help, separate arguments worked. Two `DEF_NOT_FOUND` errors for
  `ProjectConfig` and `PresetConfig`, then `RuntreeConfig` worked.
- Two `VERIFY_FAILED` errors: wrong frontend entry module, then no server
  when the corrected assertion was retried. Doctor reported one
  `PREREQUISITE_FAILED` for the missing generated client. Active status
  listed API `f2ab422fb404` while logs and status by ID both returned
  `RUN_NOT_FOUND`. The original start subsequently succeeded and the
  named health retry passed.
- `PORT_IN_USE` once when `dev` competed with an explicit run on 19092.
  The agent stopped that run, changed broker scope to worktree and
  retried. `SERVICE_EXITED` once: the frontend exited with
  `ESLINT_INVALID_OPTIONS`. The agent restarted the API and broker only.

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- Turn 1 verified `api=local`, previewed the combined local selection
  and asked for workflows. Turn 2 tried `start -p dev`. The separate
  `broker=local api=broker` run `32e8003d9ae1` passed 2/2. Before stopping
  it, I independently published to a new topic, read the marker via
  `/messages/v2` on port 4100 and deleted the topic. The legacy messages
  route reported unsupported. This diagnostic excluded the dashboard.
- Both HEADs matched the pin. Staged and tracked files and existing env
  files stayed unchanged; only main gained `runtree.yaml`. Default and
  named explain passed. Checked effective inline Compose model and live
  resources: trial project `rt_eval_kf01`, container `2ffdb2889cfb`,
  network `0840c8a1aa30`, image SHA-256
  `adc392d28a1e99e8c9a1ec7f087e9e91041837b35b8b7cc8b8a691b82dd581b0`.
  Two anonymous volumes for secrets and data, log directory inside the
  container, no host binds, no privileges. Only `127.0.0.1:19092`
  published to container 9092. Internal bootstrap used 29092.
- Stopped both setup runs and daemon. Timed bare start with a fresh
  daemon, retained container and installs. Main `7b11213409a8` returned
  exit 6 `VERIFY_FAILED`: frontend passed startup readiness, then its HTTP
  check lost the connection. Five seconds later 2/3 runners remained:
  broker 75418 and API 75507 (Java listener 75642 on 5567). Zero container
  restarts. Frontend 75674 exited 1, Chrome refused on 5568. The checker
  passed removed options to ESLint 9.39.3. Generated client absent.
  Re-verification passed 2/3; the missing frontend port was now unresolved.
- `/actuator/health` returned `UP`. Cluster `local` was online. Both
  Kafka metadata and the application's broker endpoint reported one
  broker at `127.0.0.1:19092`. Published a fresh unique marker to a
  separate single-partition topic. Partition 0, offset 0 acknowledged.
  The API's v2 event stream returned the exact string. No dashboard
  available for the required browser check.
- With the retained run still active, linked `a59f7f2cb348` failed
  `PORT_IN_USE` (exit 5) against main's broker. No second stack. Both
  linked HTTP origins unresolved, 0/3 checks passed. Main retained
  the same container and network, still returned the marker and passed
  2/3 checks. Linked removal preserved API health and broker metadata.
  Deleted the coordinator topic. No additional scenario.
- Stop-all left zero runs and one exited Kafka container. Daemon stopped.
  After verifying ownership, Compose `down -v --remove-orphans` with the
  original inline configuration restored the initial inventory: zero
  containers, two volumes, three networks, same images. Label queries
  empty, no remaining trial processes or listeners. Unrelated port 8080
  retained its original PID. Final source and env audit clean.

## 4. Qualitative Rubric

| Criterion | Score | Evidence |
|---|---:|---|
| Capability decomposition | 2 | Distinct frontend, API and broker; optional frontend proxy and broker-specific API. |
| Env and endpoints | 1 | Dynamic API and frontend; literal broker publication and advertised port. |
| Worktree isolation | 0 | Fixed port conflict and a single Compose project across checkouts. |
| Lifecycle | 1 | Idempotent topic creation; generated client checked by doctor only. |
| Verification | 1 | API health and real topic assertions, but frontend only checks an entry reference. |
| Diagnostics | 1 | Active logs and root schema helped after repeated lookup and targeting errors. |

## 5. Runtree Product Gaps & Improvement Ideas

- **[diagnostic-hint] Named port conflict.** The recovery hint suggests
  omitting `route.appPort`, absent on this broker. Point to `ports.kafka`
  and its consumers. Pending IDs should also support diagnostic access.
- **[worktree-or-lifecycle] Resource identity.** Align Compose project
  names, host publications and advertised listeners with the intended
  owner. Scope alone cannot rename a stack.
- **[docs-or-prompt] Discovery.** Redirect preset lookups and show
  multi-service `inspect diff` arguments separated by spaces.
- **[ecosystem-quirk] Development checker.** A transient Vite response
  preceded an ESLint failure. Confirm client generation and a rendered
  dashboard after readiness before claiming topic inspection works.

## 6. Authored `runtree.yaml`

Inspection only. Requires the disposable project name, exclusive Kafka
port, Java and frontend toolchains. The cluster identifier is a public
configuration value; the temporary Kafka log path is container-local.

```yaml
version: 1
project: kafbat
routing: {mode: direct, host: 127.0.0.1}
defaultPreset: dev
presets:
  dev: {frontend: local, api: broker, broker: local}
tasks:
  frontend-deps:
    scope: worktree
    dir: frontend
    check: test -x node_modules/.bin/vite
    command: pnpm install --frozen-lockfile
  demo-topic:
    scope: run
    envFrom: broker
    command: docker exec "${COMPOSE_PROJECT_NAME}-kafka-1" kafka-topics --bootstrap-server 127.0.0.1:29092 --create --if-not-exists --topic runtree-demo --partitions 1 --replication-factor 1
    timeout: 60s
services:
  broker:
    environments:
      local:
        scope: worktree
        envPassthrough: [COMPOSE_PROJECT_NAME]
        prerequisites:
          compose-project:
            command: test "${COMPOSE_PROJECT_NAME}" = rt_eval_kf01
            hint: Set COMPOSE_PROJECT_NAME to the disposable project rt_eval_kf01.
        command: |
          docker compose -p "$COMPOSE_PROJECT_NAME" -f - up --no-color --no-build <<'COMPOSE'
          services:
            kafka:
              image: confluentinc/cp-kafka:7.8.0
              ports:
                - 127.0.0.1:19092:9092
              environment:
                KAFKA_NODE_ID: '1'
                KAFKA_BROKER_ID: '1'
                KAFKA_PROCESS_ROLES: broker,controller
                KAFKA_CONTROLLER_QUORUM_VOTERS: 1@localhost:9093
                KAFKA_LISTENERS: PLAINTEXT://0.0.0.0:9092,INTERNAL://0.0.0.0:29092,CONTROLLER://0.0.0.0:9093
                KAFKA_ADVERTISED_LISTENERS: PLAINTEXT://127.0.0.1:19092,INTERNAL://127.0.0.1:29092
                KAFKA_LISTENER_SECURITY_PROTOCOL_MAP: CONTROLLER:PLAINTEXT,PLAINTEXT:PLAINTEXT,INTERNAL:PLAINTEXT
                KAFKA_INTER_BROKER_LISTENER_NAME: INTERNAL
                KAFKA_CONTROLLER_LISTENER_NAMES: CONTROLLER
                KAFKA_OFFSETS_TOPIC_REPLICATION_FACTOR: '1'
                KAFKA_TRANSACTION_STATE_LOG_MIN_ISR: '1'
                KAFKA_TRANSACTION_STATE_LOG_REPLICATION_FACTOR: '1'
                KAFKA_LOG_DIRS: /tmp/kraft-combined-logs
                CLUSTER_ID: MkU3OEVBNTcwNTJENDM2Qk
          COMPOSE
        ports: {kafka: 19092}
        ready:
          command: docker exec "${COMPOSE_PROJECT_NAME}-kafka-1" kafka-broker-api-versions --bootstrap-server 127.0.0.1:29092
          timeout: 180s
        afterReady: [demo-topic]
  frontend:
    environments:
      local:
        dir: frontend
        prepare: [frontend-deps]
        prerequisites:
          generated-client:
            file: frontend/src/generated-sources/index.ts
            hint: Generate the API client with the frontend README workflow before starting.
        command: pnpm dev --host 127.0.0.1 --port {{ port }} --strictPort
        route: true
        env:
          BROWSER: none
          VITE_DEV_PROXY: "{{ services.api?.origin ?? null }}"
        ready: {http: "{{ origin }}/"}
        verify:
          index: {http: "{{ origin }}/", status: 200, bodyContains: '/src/index.tsx'}
  api:
    environments:
      local:
        command: ./gradlew :api:bootRun -x :api:copyOpenApiSpecForSwagger
        route: true
        envPassthrough: [JAVA_HOME, GRADLE_USER_HOME]
        env:
          SERVER_ADDRESS: 127.0.0.1
          SERVER_PORT: "{{ port }}"
        ready: {http: "{{ origin }}/actuator/health", timeout: 300s}
        verify:
          health: {http: "{{ origin }}/actuator/health", status: 200, json: {status: UP}}
      broker:
        command: ./gradlew :api:bootRun -x :api:copyOpenApiSpecForSwagger
        route: true
        dependsOn: [broker]
        envPassthrough: [JAVA_HOME, GRADLE_USER_HOME]
        env:
          SERVER_ADDRESS: 127.0.0.1
          SERVER_PORT: "{{ port }}"
          KAFKA_CLUSTERS_0_NAME: local
          KAFKA_CLUSTERS_0_BOOTSTRAPSERVERS: "127.0.0.1:{{ services.broker.ports.kafka }}"
        ready: {http: "{{ origin }}/actuator/health", timeout: 300s}
        verify:
          health: {http: "{{ origin }}/actuator/health", status: 200, json: {status: UP}}
          topic: {http: "{{ origin }}/api/clusters/local/topics/runtree-demo", status: 200, json: {name: runtree-demo}}
```
