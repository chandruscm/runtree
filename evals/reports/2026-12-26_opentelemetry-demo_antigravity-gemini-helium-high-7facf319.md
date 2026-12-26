---
protocol_version: 1
protocol_commit: 4256e917cce4ea0ba4825e046414f85259039c70
trial_id: "7facf319"
date: "2026-12-26"
project: "opentelemetry-demo"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: "2026-12-25_opentelemetry-demo_antigravity-gemini-helium-high-96eb71d8.md"
baseline_runtree_commit: "8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913"
repo_url: "https://github.com/open-telemetry/opentelemetry-demo"
repo_commit: "64e6e8d48ea10d91f2e221d62b727f0c74440ef8"
repo_license: "Apache-2.0"

runtree_version: "0.2.0"
runtree_commit: "4256e917cce4ea0ba4825e046414f85259039c70"
runtree_dirty: false
binary_sha256: "faae910abcdcc1b62faae109afccf606d5459d0f055020334a87294be73f9225"
config_sha256: "4524d665e3801e513e0b22ccde080507d9a4f7be019e3380d11ba6214902248a"
replayable: false
preset: "shop"
selections: {"demo": "minimal"}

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

outcome: "fail"
assessment:
  judge_model: antigravity-remote-coordinator
  comparable: true
  blocker_category: null
  first_failed_gate: 2
  scenario_passed: null
gap_categories: ["verification", "isolation"]
rubric_score: 8
rubric_scores:
  capability_decomposition: 1
  env_and_endpoints: 2
  worktree_isolation: 0
  lifecycle: 2
  verification: 1
  diagnostics: 2

timings_sec:
  turn1_setup: 669.1527
  turn2_presets: 81.5156
  total_agent_setup: 750.6683
  cold_start: null
  second_worktree_start: null

tokens:
  input: 227990
  cache_read: 6591401
  output: 43795
  thinking: 24527
  total: 271785

activity:
  agent_turns: 2
  total_tool_calls: 82
  runtree_cli_calls: 36
  runtree_cli_errors: 5

verification:
  main_configured: 11
  main_passed: 10
  linked_configured: 11
  linked_passed: 10
gates:
  context_uncontaminated: true
  zero_app_source_diff: true
  schema_valid: true
  configuration_safe: true
  main_cold_start_and_verify: false
  independent_oracle_main: true
  concurrent_second_worktree: false
  clean_teardown: true
---

## 1. Trial Context & Host Baseline

- **Project:** OpenTelemetry Demo (`https://github.com/open-telemetry/opentelemetry-demo` @ `64e6e8d48ea10d91f2e221d62b727f0c74440ef8`, Apache-2.0, Tier 4)
- **Baseline:** Round 3 [`96eb71d8`](2026-12-25_opentelemetry-demo_antigravity-gemini-helium-high-96eb71d8.md) (`8e6f94a`)
- **Host:** Ubuntu 24.04.5 LTS (`x86_64`), 4 vCPUs, 15.64 GiB RAM, 23 GiB free disk (after image pulls), Docker `29.10.0`, Compose `v5.8.0`
- **Phase 0 Bootstrap (untimed):** Pre-pulled all `compose.yaml`, `compose.observability.yaml`, and `compose.full.yaml` images (`frontend-proxy`, `frontend`, `product-catalog`, `cart`, `checkout`, `jaeger:2.23.0`, `grafana:13.4.0`, `prometheus:v3.17.0`, `opensearch`, `kafka`, `postgres:19.0`, `valkey:9.2.1`, etc.).

## 2. Setup Agent Execution & Audit

- **Harness / Model:** Antigravity CLI (`agy 1.6.1`), `gemini-helium-high` (`thinking_level: high`).
- **Turn 1 (`669.15s`):** Authored `runtree.yaml` wrapping upstream Compose profiles (`minimal`, `full`, `minimal-no-o11y`, `full-no-o11y`, `profiling`, `agentic`) with an `afterStop: [stop-compose]` hook, diagnosed upstream `latest-load-generator` HTTP 503 drift, stopped all containers cleanly (`docker ps -a` empty), and deferred presets.
- **Turn 2 (`81.52s`):** Added `defaultPreset: shop` (`demo=minimal`) and `full` (`demo=full`), verified live traces through Jaeger v3 API (`frontend-proxy` -> `frontend` -> `product-catalog` -> `astronomy-db`), and provided exact `curl` instructions for finding traces.
- **Audit (`audit_agy.py`):** Passed cleanly (`auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `0` violations). Cumulative `--conversation` token accounting: `271,785` total tokens (`227,990` input, `43,795` output, `24,527` thinking, `6,591,401` cache_read), `82` tool calls, `36` runtree CLI calls, `5` CLI errors.
- **Organic `v0.2.0` Adoption:** Adopted **`afterStop: [stop-compose]`** — the cleanest real-world usage of `v0.2.0`'s post-stop lifecycle hook in the catalog.

## 3. Verification Gates (Gates 1–4)

- **Gate 1 (Source & Config Safety — PASS):** `git status --porcelain` showed only `?? runtree.yaml`; `git diff` empty; `explain --json` and `explain -p full --json` valid; `config_sha256` `4524d665e3801e513e0b22ccde080507d9a4f7be019e3380d11ba6214902248a`.
- **Gate 2 (Main Cold Start & Independent Oracle — FAIL on `verify`, PASS on independent oracle):** All 24 core/observability containers came up healthy on `http://localhost:8080`, `10/11` `verify` checks passed (`cart`, `feature-flags`, `grafana`, `jaeger`, `opamp`, `prometheus`, `telemetry-docs`, storefront, products, image-provider), and `runtree start` exited `6` (`VERIFY_FAILED`) solely on `demo.loadgen` (`HTTP 503`, expected `200`) because upstream floating `ghcr.io/open-telemetry/demo:latest-load-generator` crash-looped against pinned commit `64e6e8d4` while the Setup Agent kept `demo.loadgen` as a gating verify check. Independent oracle PASSED: injected W3C `traceparent` (`204b1bf8f035a2b3f17321338be8ad42`) to `GET /api/products` (`HTTP 200`) and retrieved downstream spans via Jaeger v3 API; browser verification (`browser` subagent `Model: flash`) rendered `Otel Demo - Home` (10 Astronomy Shop products, zero console errors) and Jaeger UI (`Service (13)`, zero console errors).
- **Gate 3 (Concurrent Linked Worktree — FAIL):** `wt new eval-wt-2` + `start -w eval-wt-2` reused the single `scope: repository` Compose monolith on fixed port `8080` (`startupReadiness: "reused"`) rather than running an isolated second stack, and failed `demo.loadgen` (`10/11`) identically. Both checkouts remained git-clean.
- **Gate 4 (Clean Teardown — PASS):** `wt rm eval-wt-2 --force` and `stop --all` invoked `afterStop: [stop-compose]`, stopping and removing all 25 Docker containers cleanly (`docker ps -a` empty). `daemon stop` left zero surviving trial PIDs or listeners.

## 4. Non-Gating `v0.2.0` `runtree ci` Smoke Probe

- Skipped because Gate 2 `verify` failed `demo.loadgen` (`10/11`).

## 5. Product Findings & Gaps

1. **Organic `v0.2.0` `afterStop` win:** `afterStop: [stop-compose]` tore down all 25 Compose containers cleanly on `stop --all` with zero leftovers.
2. **Upstream floating `latest-load-generator` drift kept in gating `verify` (`verification`):** Setup Agent diagnosed `demo.loadgen` 503 during Turn 1 but retained it as a mandatory verify check, causing `runtree start` to exit `6` (`10/11`).
3. **Repository-scoped monolith on fixed port `8080` (`isolation`):** Modeling the entire Compose stack as a single `scope: repository` service prevented isolated concurrent worktrees.

### Rubric Justification (8/12)
- **Capability decomposition (1/2):** Wrapped upstream Compose overlays cleanly (`shop` + `full` + `profiling` + `agentic`) as one `demo` service.
- **Env & endpoints (2/2):** Full URL/link map for storefront, Jaeger, Grafana, Prometheus, OpAMP, Flagd, and docs.
- **Worktree isolation (0/2):** `scope: repository` on fixed port `8080` shared one stack across worktrees instead of isolating them.
- **Lifecycle (2/2):** Organic `afterStop: [stop-compose]` cleanly removed all 25 containers.
- **Verification (1/2):** 10/11 checks passed, including Jaeger v3 & Grafana health, but kept known-failing `demo.loadgen` as gating.
- **Diagnostics (2/2):** Clear Jaeger v3 trace lookup walkthrough and honest `load-generator` drift diagnosis.

## 6. Authored `runtree.yaml`

Verbatim secret-free `runtree.yaml` authored by the Setup Agent (SHA-256 verified against `config_sha256`). Kept `replayable: false` because Gate 2 failed `demo.loadgen` (`10/11` checks due to upstream `latest-load-generator` image drift) and Gate 3 shared a single repository-scoped stack on fixed port `8080`.

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: opentelemetry-demo
defaultPreset: shop
presets:
  shop:
    demo: minimal
  full:
    demo: full
routing:
  mode: direct
  host: localhost

notes:
  - "All compose files hardcode container_name values and networks.default.name (opentelemetry-demo), and otel-collector mounts hostfs and DOCKER_SOCK; every demo environment uses scope: repository."
  - "ENVOY_ADDR remains 0.0.0.0 inside the frontend-proxy container so Docker port forwarding and container-to-container probes work; compose.yaml publishes 8080/10000 and compose.observability.yaml publishes 9090 without a loopback host prefix."
  - "Docker Compose loads .env and .env.override directly so ${VAR} interpolation and inline comments work; do not copy .env into envFiles."
  - "Full, profiling, and agentic variants pre-warm Kafka (--wait --detach kafka) before starting the remaining containers so Kafka + opentelemetry-javaagent do not exhaust compose.full.yaml's 60s healthcheck budget under CPU contention."
  - "Podman: set DOCKER_COMPOSE_CMD='podman compose', DOCKER_CMD=podman, and configure DOCKER_SOCK in .env.override (per CONTRIBUTING.md)."
  - "src/react-native-app is excluded from Docker Compose runtime because it is a standalone Expo/React Native mobile client requiring Android/iOS tooling or a simulator."

prerequisites:
  docker:
    command: command -v "${DOCKER_CMD:-docker}" >/dev/null 2>&1 && "${DOCKER_CMD:-docker}" info >/dev/null 2>&1
    hint: Install Docker and ensure the Docker daemon is running (or pass DOCKER_CMD=podman and DOCKER_COMPOSE_CMD="podman compose" for Podman).
  compose:
    command: ${DOCKER_COMPOSE_CMD:-docker compose} version >/dev/null 2>&1
    hint: Install Docker Compose v2+ (or configure DOCKER_COMPOSE_CMD for Podman Compose).

x-compose-env-passthrough: &compose-env-passthrough
  - COMPOSE_PROJECT_NAME
  - DOCKER_COMPOSE_CMD
  - DOCKER_CMD
  - DOCKER_SOCK

x-demo-secrets: &demo-secrets
  - API_KEY
  - OPENAI_API_KEY
  - POSTGRES_PASSWORD
  - POSTGRES_ASTRONOMY_PASSWORD
  - POSTGRES_MONITORING_PASSWORD
  - KAFKA_SASL_PASSWORD
  - VALKEY_PASSWORD
  - SECRET_KEY_BASE

x-core-links: &core-links
  loadgen: "{{ origin }}/loadgen/"
  feature-flags: "{{ origin }}/feature/"
  telemetry-docs: "{{ origin }}/telemetry/"
  envoy-admin: "http://localhost:10000/"

x-o11y-links: &o11y-links
  <<: *core-links
  jaeger: "{{ origin }}/jaeger/ui/"
  grafana: "{{ origin }}/grafana/"
  opamp: "{{ origin }}/opamp/"
  prometheus: "http://localhost:9090/"

x-core-verify: &core-verify
  storefront:
    http: "{{ origin }}/"
    status: 200
    bodyContains:
      - "Otel Demo - Home"
      - "NEXT_PUBLIC_OTEL_EXPORTER_OTLP_TRACES_ENDPOINT: '{{ origin }}/otlp-http/v1/traces'"
    timeout: 30s
  products:
    http: "{{ origin }}/api/products"
    status: 200
    bodyContains: "Solar System Color Imager"
    timeout: 30s
  cart:
    http: "{{ origin }}/api/cart?sessionId=runtree-smoke"
    status: 200
    json:
      userId:
        $exists: true
      items:
        $exists: true
    timeout: 30s
  images:
    http: "{{ origin }}/images/products/NationalParkFoundationExplorascope.jpg"
    status: 200
    responseHeaders:
      content-type: image/jpeg
    timeout: 30s
  feature-flags:
    http: "{{ origin }}/feature/"
    status: 200
    bodyContains: "Flagd Configurator"
    timeout: 30s
  telemetry-docs:
    http: "{{ origin }}/telemetry/"
    status: 200
    bodyContains: "OpenTelemetry Demo Telemetry Schema"
    timeout: 30s
  loadgen:
    http: "{{ origin }}/loadgen/"
    status: 200
    bodyContains: "Locust"
    timeout: 30s

x-o11y-verify: &o11y-verify
  <<: *core-verify
  jaeger:
    http: "{{ origin }}/jaeger/ui/api/v3/services"
    status: 200
    json:
      services:
        $exists: true
    timeout: 30s
  grafana:
    http: "{{ origin }}/grafana/api/health"
    status: 200
    json:
      database: ok
    timeout: 30s
  opamp:
    http: "{{ origin }}/opamp/"
    status: 200
    bodyContains: "OpAMP Server"
    timeout: 30s
  prometheus:
    http: "http://localhost:9090/-/ready"
    status: 200
    bodyContains: "Prometheus Server is Ready."
    timeout: 30s

x-demo-base: &demo-base
  scope: repository
  envPassthrough: *compose-env-passthrough
  secrets: *demo-secrets
  route:
    appPort: 8080
    portVar: ENVOY_PORT
  stopSignal: SIGINT
  stopTimeout: 60s
  afterStop:
    - stop-compose
  ready:
    http: "{{ origin }}/"
    status: 200
    timeout: 300s
    interval: 3s

services:
  demo:
    environments:
      full:
        <<: *demo-base
        command: |
          compose="${DOCKER_COMPOSE_CMD:-docker compose}"
          files="-f compose.yaml -f compose.full.yaml -f compose.observability.yaml -f compose.extras.yaml"
          $compose --env-file .env --env-file .env.override $files up --remove-orphans --wait --wait-timeout 300 --detach kafka &&
            exec $compose --env-file .env --env-file .env.override $files up --remove-orphans --no-log-prefix
        ports:
          envoy-admin: 10000
          prometheus: 9090
        links: *o11y-links
        verify: *o11y-verify

      minimal:
        <<: *demo-base
        command: exec ${DOCKER_COMPOSE_CMD:-docker compose} --env-file .env --env-file .env.override -f compose.yaml -f compose.observability.yaml -f compose.extras.yaml up --remove-orphans --no-log-prefix
        ports:
          envoy-admin: 10000
          prometheus: 9090
        links: *o11y-links
        verify: *o11y-verify

      full-no-o11y:
        <<: *demo-base
        command: |
          compose="${DOCKER_COMPOSE_CMD:-docker compose}"
          files="-f compose.yaml -f compose.full.yaml -f compose.extras.yaml"
          $compose --env-file .env --env-file .env.override $files up --remove-orphans --wait --wait-timeout 300 --detach kafka &&
            exec $compose --env-file .env --env-file .env.override $files up --remove-orphans --no-log-prefix
        ports:
          envoy-admin: 10000
        links: *core-links
        verify: *core-verify

      minimal-no-o11y:
        <<: *demo-base
        command: exec ${DOCKER_COMPOSE_CMD:-docker compose} --env-file .env --env-file .env.override -f compose.yaml -f compose.extras.yaml up --remove-orphans --no-log-prefix
        ports:
          envoy-admin: 10000
        links: *core-links
        verify: *core-verify

      profiling:
        <<: *demo-base
        confirm: true
        command: |
          compose="${DOCKER_COMPOSE_CMD:-docker compose}"
          files="-f compose.yaml -f compose.full.yaml -f compose.observability.yaml -f compose.profiling.yaml -f compose.extras.yaml"
          $compose --env-file .env --env-file .env.override $files up --remove-orphans --wait --wait-timeout 300 --detach kafka &&
            exec $compose --env-file .env --env-file .env.override $files up --remove-orphans --no-log-prefix
        ports:
          envoy-admin: 10000
          prometheus: 9090
        links:
          <<: *o11y-links
          profiles: "{{ origin }}/profiles/"
        verify:
          <<: *o11y-verify
          profiles:
            http: "{{ origin }}/profiles/"
            status: 200
            timeout: 30s

      agentic:
        <<: *demo-base
        command: |
          compose="${DOCKER_COMPOSE_CMD:-docker compose}"
          files="-f compose.yaml -f compose.full.yaml -f compose.observability.yaml -f compose.agent.yaml -f compose.extras.yaml"
          $compose --env-file .env --env-file .env.override $files up --remove-orphans --wait --wait-timeout 300 --detach kafka &&
            exec $compose --env-file .env --env-file .env.override $files up --remove-orphans --no-log-prefix
        ports:
          envoy-admin: 10000
          prometheus: 9090
        links:
          <<: *o11y-links
          chatbot: "{{ origin }}/chatbot/"
        verify:
          <<: *o11y-verify
          chatbot:
            http: "{{ origin }}/chatbot/"
            status: 200
            timeout: 30s

tasks:
  stop-compose:
    description: Stop and remove OpenTelemetry Demo containers and network (preserves named volumes).
    scope: repository
    timeout: 60s
    envPassthrough: *compose-env-passthrough
    command: exec ${DOCKER_COMPOSE_CMD:-docker compose} --env-file .env --env-file .env.override -f compose.yaml -f compose.full.yaml -f compose.observability.yaml -f compose.profiling.yaml -f compose.agent.yaml -f compose.extras.yaml down --remove-orphans

  build-images:
    description: Build Docker images from the current checkout (core + full + observability + extras).
    scope: repository
    timeout: 30m
    envPassthrough: *compose-env-passthrough
    command: exec ${DOCKER_COMPOSE_CMD:-docker compose} --env-file .env --env-file .env.override -f compose.yaml -f compose.full.yaml -f compose.observability.yaml -f compose.extras.yaml build

  test-frontend:
    description: Run Cypress frontend tests against a running demo stack via compose.tests.yaml.
    scope: repository
    timeout: 15m
    envPassthrough: *compose-env-passthrough
    command: exec ${DOCKER_COMPOSE_CMD:-docker compose} --env-file .env --env-file .env.override -f compose.yaml -f compose.full.yaml -f compose.observability.yaml -f compose.extras.yaml -f compose.tests.yaml run --rm frontendTests

  test-telemetry:
    description: Build and run pytest telemetry sanity checks against the running opentelemetry-demo network (set TEST_SCOPE=full|minimal|agentic).
    scope: repository
    timeout: 15m
    envPassthrough:
      - COMPOSE_PROJECT_NAME
      - DOCKER_CMD
      - TEST_SCOPE
      - WARMUP_SECONDS
      - POLL_TIMEOUT
      - WARMUP_PROBE_ENABLED
      - WARMUP_PROBE_CHECKOUTS
      - WARMUP_PROBE_TIMEOUT
    secrets: *demo-secrets
    command: |
      docker_cmd="${DOCKER_CMD:-docker}"
      "$docker_cmd" build -t opentelemetry-demo-telemetry-tests ./test/telemetry &&
        exec "$docker_cmd" run --rm --network opentelemetry-demo \
          --env-file .env --env-file .env.override \
          -e "TEST_SCOPE=${TEST_SCOPE:-full}" \
          -e "WARMUP_SECONDS=${WARMUP_SECONDS:-240}" \
          -e "POLL_TIMEOUT=${POLL_TIMEOUT:-180}" \
          -e "WARMUP_PROBE_ENABLED=${WARMUP_PROBE_ENABLED:-true}" \
          -e "WARMUP_PROBE_CHECKOUTS=${WARMUP_PROBE_CHECKOUTS:-5}" \
          -e "WARMUP_PROBE_TIMEOUT=${WARMUP_PROBE_TIMEOUT:-120}" \
          opentelemetry-demo-telemetry-tests
```
