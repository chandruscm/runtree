---
protocol_version: 1
protocol_commit: 0f5206c6ad800cb31118b6bbcbc3ece7b007e00d
trial_id: "d04cede7"
date: "2026-12-22"
project: "opentelemetry-demo"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: null
baseline_runtree_commit: null
repo_url: "https://github.com/open-telemetry/opentelemetry-demo"
repo_commit: "64e6e8d48ea10d91f2e221d62b727f0c74440ef8"
repo_license: "Apache-2.0"

runtree_version: "0.1.0-alpha.3"
runtree_commit: "0f5206c6ad800cb31118b6bbcbc3ece7b007e00d"
runtree_dirty: false
binary_sha256: "a48962bfded870078869da78ec4081f097e5cc01ae0bd73e54876fede0d46143"
config_sha256: "7f75e1278506318f5c2d569b6ad9b39280c6d86e6813ffb27c36b6a86459bc9a"
replayable: false
preset: "shop"
selections: {"demo": "docker", "observability": "enabled", "tier": "minimal"}

agent_harness: antigravity
model: gemini-helium-high
thinking_level: high
os_arch: "Ubuntu 24.04.5 LTS, Linux 6.18.65 x86_64"
execution:
  location: cloud
  provider: antigravity-remote-agents
  cpu_count: 4
  memory_gb: 15.64
  disk_free_gb: 56.0
  docker_available: true
  cache_state: mixed
  sandbox: antigravity-remote-turbo-agy-dangerously-skip-permissions

outcome: "fail"
assessment:
  judge_model: antigravity-remote-coordinator
  comparable: true
  blocker_category: null
  first_failed_gate: 1
  scenario_passed: null
gap_categories: ["worktree-or-lifecycle", "diagnostic-hint", "routing-or-proxy", "ecosystem-quirk"]
rubric_score: 7
rubric_scores:
  capability_decomposition: 1
  env_and_endpoints: 1
  worktree_isolation: 0
  lifecycle: 1
  verification: 2
  diagnostics: 2

timings_sec:
  turn1_setup: 428.2276
  turn2_presets: 92.8925
  total_agent_setup: 521.1201
  cold_start: 61.2526
  second_worktree_start: 0.615

tokens:
  input: 244349
  cache_read: 6850907
  output: 41268
  thinking: 23639
  total: 285617

activity:
  agent_turns: 2
  total_tool_calls: 96
  runtree_cli_calls: 51
  runtree_cli_errors: 7

verification:
  main_configured: 7
  main_passed: 6
  linked_configured: 7
  linked_passed: 0
gates:
  context_uncontaminated: true
  zero_app_source_diff: true
  schema_valid: true
  configuration_safe: false
  main_cold_start_and_verify: false
  independent_oracle_main: true
  concurrent_second_worktree: false
  clean_teardown: true
---

# Eval Report: `opentelemetry-demo` — `fresh` · `d04cede7`

## 1. Executive Summary & Gate Funnel

- **Overall outcome and first failed assertion:** **Fail, 1/4 gates (`7/12` rubric), first failed gate: Gate 1 (`configuration_safe: false`).** Source integrity and schema validation passed, but `runtree.yaml` ran upstream `compose.yaml` + `compose.observability.yaml` verbatim without a namespace/loopback override: `otel-collector` mounted `${DOCKER_SOCK}:/var/run/docker.sock:ro`, all 25–28 services hardcoded global `container_name:` entries and the fixed `opentelemetry-demo` network, and all published ports bound wildcard `0.0.0.0` / `[::]` (`8080`, `10000`, `9090`, plus 22 ephemeral wildcard ports). Continuing safely inside the isolated cloud VM, Gate 2 cold start (`defaultPreset: shop`) ran in `61.2526s` with `6/7` verify checks passing (`demo.loadgen` failed HTTP `503` due to pre-cached `latest-load-generator` image skew against the pinned commit, leaving `main_cold_start_and_verify: false`), while the **independent oracle passed (`independent_oracle_main: true`)**: a fresh W3C `traceparent` product request through Envoy produced a full 9-span trace in Jaeger across `frontend-proxy` → `frontend` → `product-catalog` (`astronomy-db`), and Chromium verified the storefront, product detail page, and Jaeger UI (`14` services). Gate 3 failed fast (`0.615s`, `PORT_IN_USE` on fixed `appPort: 8080`, reproducing Review 003 P0 false-positive `verify -w eval-wt-2` against `main`). The `full` preset booted Kafka + `accounting` + `fraud-detection` cleanly (also `6/7` on `demo.loadgen`). Gate 4 passed cleanly after explicit `docker compose down -v --remove-orphans`.
- **Inputs:** Fresh pinned `opentelemetry-demo` (`64e6e8d48ea10d91f2e221d62b727f0c74440ef8`, Apache-2.0), standard scenario, clean release `runtree 0.1.0-alpha.3` (`0f5206c6ad800cb31118b6bbcbc3ece7b007e00d`, `runtree_dirty: false`). Host had `15.64 GiB` RAM + `8 GiB` swap and `56 GiB` free disk after pre-pulling all 28 images for `compose.yaml`, `compose.observability.yaml`, and `compose.full.yaml` (`6.98 GB` memory limit sum per `shop` copy, fitting two concurrent stacks). Public registries; 30m Turn 1 / 20m Turn 2 budgets.
- **Replay fixture:** None (`fresh` mode).
- **Comparison baseline:** None (`baseline_report: null`; first OpenTelemetry Demo evaluation in the archive).
- **What Worked Smoothly:** The Setup Agent cleanly composed Compose overlays (`tier: minimal|full`, `observability: disabled|enabled`, optional `agentic`, and `confirm: true`-gated `profiling`), avoided `runtree` `envFiles` clobbering Docker Compose `${VAR}` interpolation by passing `--env-file .env --env-file .env.override` natively, live-verified stacks across both turns, diagnosed `load-generator` image skew, and demonstrated working distributed trace retrieval via Jaeger's v3 API.
- **Primary Friction / Blockers:** Upstream `compose.yaml`'s hardcoded `container_name`, wildcard port publishes, and `${DOCKER_SOCK}:/var/run/docker.sock:ro` mount were not overridden by a per-worktree/loopback overlay (causing Gate 1 safety and Gate 3 port/name failures); upstream `ghcr.io/open-telemetry/demo:latest-load-generator` image skew (`KeyError: 'OFREP_ENDPOINT'`) broke `demo.loadgen` (`6/7`); and `runtree stop --all` left all 28 containers behind until explicit `docker compose down -v --remove-orphans`.

## 2. Timings, Token Usage & runtree CLI Trajectory

- **Evidence:** Harness `Antigravity CLI (agy 1.6.1)` pinned explicitly to `--model gemini-helium-high` (`thinking_level: high`). Audited Turn 1 and Turn 2 `stream-json` NDJSON logs via `/tmp/audit_agy.py`: `auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `models: ["gemini-helium-high", "gemini-helium-high"]`, `init.cwd` matched the trial clone, and `<home>/.gemini` had no `runtree` rules or skills. Token counters come from Turn 2 cumulative `result.usage` on `--conversation` resume, verified against disjoint `DONE` `step_update` sums (Turn 1: `input=223,248`, `output=36,688`, `thinking=21,860`, `cache_read=5,740,824`, `total=259,936`; Turn 2: `input=21,101`, `output=4,580`, `thinking=1,779`, `cache_read=1,110,083`, `total=25,681`; cumulative `total=285,617`, where `agy` defines `total_tokens = input_tokens + output_tokens` with `cache_read_tokens` reported separately). Wall-clock timings: Turn 1 `428.2276s`, Turn 2 `92.8925s`, total `521.1201s`.
- **Docs & Schema Queries Run by Agent:** Proactively consulted `docs --section authoring`, `list`, `model`, `composition`, `concepts`, `patterns`, `env`, `ready`, `verify`, `tasks`, `worktrees`, `routing`, `templates`, `commands`, plus `docs --schema` (`EnvironmentConfig`, `PrerequisiteConfig`, `RuntreeConfig`, `VerifyCheckConfig`, `ServiceRouteObject`, `LinkTargetObject`, `TaskConfig`), `inspect config --paths`, `init --json`, `inspect`, `explain`, `inspect diff`, `wt setup --dry-run`, `doctor --services`, and `start --dry-run` across `51` estimated CLI invocations (`96` total tool calls).
- **runtree Error Codes Hit & Recovery:**
  - `CONFIG_INVALID` / draft schema errors on `start --dry-run` (step 69, exit `2`) and `inspect --text` (step 106, exit `2`) — Looked up `EnvironmentConfig` / `RuntreeConfig` schemas and fixed in 1 edit each.
  - `VERIFY_FAILED` (count: `3`, steps 83, 131, 155, exit `6`) — `demo.loadgen` returned HTTP `503` on all 3 live launches (`minimal-no-o11y`, `tier=minimal observability=enabled`, and `shop`) due to pre-cached `latest-load-generator` image skew (`KeyError: 'OFREP_ENDPOINT'`).
  - `SERVICE_EXITED` (step 119, exit `7`) — `demo=docker tier=full observability=enabled` exited when Kafka's Compose healthcheck tripped ~1s before KRaft initialized under 28-container CPU contention.
  - Remaining non-zero check in Turn 1 (`step 113`) was intentional negative `explain` / `doctor` probing (`INCOMPATIBLE_SELECTION` and missing `podman` prerequisite).

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- **Explicit Selection Tested:** Setup Agent tested `demo=minimal-no-o11y`, `demo=docker tier=full observability=enabled`, and `demo=docker tier=minimal observability=enabled` live in Turn 1 before adding presets.
- **Preset Tested:** `shop` (`defaultPreset`: `demo=docker`, `observability=enabled`, `tier=minimal`) in Gates 2 & 3; `full` (`demo=docker`, `observability=enabled`, `tier=full`) tested individually after Gate 3.
- **Main and linked checks:** Stopped Setup Agent's active `shop` run (`a51cf89c3414`) and daemon before Gate 2 (`running: false`; note `6` Compose containers were still shutting down 2s after `stop --all`).
  - `main` (`id: a51cf89c3414`, `shop`): cold start ran for `61.2526s`, exiting `6` (`VERIFY_FAILED`, run retained running): `6/7` checks passed (`demo.frontend`, `demo.products_api`, `demo.flagd_ui`, `demo.telemetry_docs`, `demo.image_provider`, `demo.observability_uis`), while `demo.loadgen` failed HTTP `503` (`load-generator` container crash-looping with `KeyError: 'OFREP_ENDPOINT'`). `status --active` after `5s` confirmed `demo` running (PID `177732`); `verify --json` confirmed `passed: 6, failed: 1` (`main_cold_start_and_verify: false`).
  - Independent oracle on `main` (`independent_oracle_main: true`):
    - Sent a fresh W3C `traceparent` header on `GET http://localhost:8080/api/products/OLJCESPC7Z` → HTTP `200` (`National Park Foundation Explorascope`), then queried `GET http://localhost:8080/jaeger/ui/api/v3/traces/<private-trace-id>` after OTel batch flush: observed **9 spans** across the full chain **`frontend-proxy`** (`GET`, `router frontend egress`) → **`frontend`** (`GET /api/products/[productId]/index`, `oteldemo.ProductCatalogService/GetProduct`) → **`product-catalog`** (`oteldemo.ProductCatalogService/GetProduct`, `astronomy-db`).
    - Chromium browser oracle verified `http://localhost:8080/` (`200`, `"Otel Demo - Home"`, 10 product cards rendered), `http://localhost:8080/product/OLJCESPC7Z` (`200`, `"Otel Demo - Product"`, description + price + `Add To Cart`), and `http://localhost:8080/jaeger/ui/` (`200`, `"Jaeger UI"`, `14` services listed including `frontend`, `frontend-proxy`, `product-catalog`).
  - `eval-wt-2` (`id: cec31aa0db1f`, `shop`): `wt new eval-wt-2` + `start -w eval-wt-2` failed fast in `0.615s` with `PORT_IN_USE` (`exitCode: 5`, fixed port `8080` already owned by `main`). `activeDeploymentCount` stayed `1` (`main` survived intact). However, `verify -w eval-wt-2 --json` dispatched all 7 checks against `main`'s port `8080` for failed run ID `cec31aa0db1f` (reporting `6/7` passed / `1/7` failed `demo.loadgen`, reproducing Review 003 P0; recorded `linked_passed: 0`).
  - Git audits in both checkouts confirmed `HEAD` remained `64e6e8d48ea10d91f2e221d62b727f0c74440ef8`, zero tracked diffs, `?? runtree.yaml` only in `main`, and clean working tree in `eval-wt-2`.
- **Other workflows:**
  - `full` preset (`id: 7e5c18ea77c6`, `demo=docker observability=enabled tier=full`): tested live after stopping `shop`. All 28 containers booted including `kafka` (`Up (healthy)`), `accounting` (connected to Kafka broker and subscribed to topic `orders`), and `fraud-detection` (JVM + OTel Java agent `2.34.0` initialized); `verify` passed `6/7` with the same `demo.loadgen` HTTP `503` image-skew failure.
  - `agentic=enabled`, `profiling=enabled`, and `demo=podman` were preview-only (images not cached / Podman not installed).
- **Optional scenario and teardown:** Standard scenario. `stop --all --json` and `daemon stop` exited cleanly (`running: false`), but `28` containers remained present after `runtree stop --all` (since `docker compose up` stops rather than removes containers on SIGINT). Running explicit `docker compose -p rt_eval_d04cede7 --env-file .env --env-file .env.override -f compose.yaml -f compose.observability.yaml -f compose.full.yaml -f compose.extras.yaml down -v --remove-orphans` removed all 28 containers, 2 volumes (`rt_eval_d04cede7_valkey-data`, `rt_eval_d04cede7_otel-collector-data`), and the `opentelemetry-demo` network cleanly. Hook-free `git worktree remove --force` removed `eval-wt-2`. Verified zero surviving containers, volumes, networks, PIDs, or listeners.
- **Isolation & Sharing Observations:** All 25–28 containers ran under one supervised Compose process with fixed global `container_name`s, fixed `opentelemetry-demo` network, and fixed/wildcard ports (`0.0.0.0:8080`, `10000`, `9090`), preventing concurrent worktrees from running together.

## 4. Qualitative Rubric

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Capability Decomposition | 1 | Clean overlay modeling via config-only services (`tier`, `observability`, `agentic`, `confirm: true`-gated `profiling`, `demo: docker|podman`), though all 25–28 containers remain supervised under one Compose command. |
| 2 | Non-Invasive Env & Endpoint Wiring | 1 | Zero tracked file edits; avoided `runtree` `envFiles` clobbering Compose `${VAR}` interpolation via `--env-file`; forwarded `COMPOSE_PROJECT_NAME`/`DOCKER_HOST`/`DOCKER_CONTEXT`; however left fixed ports (`8080`, `10000`, `9090`) and wildcard `0.0.0.0` bindings un-overridden. |
| 3 | Worktree & State Isolation | 0 | Failed Gate 3 (`PORT_IN_USE` on fixed `appPort: 8080` in `0.615s`) and left upstream fixed `container_name` entries and global `opentelemetry-demo` network un-overridden across checkouts. |
| 4 | Idempotent Lifecycle Tasks & Checks | 1 | Added `check-compose-files` `prepare` task (lacking a `check:` guard and image/source consistency check) and graceful `SIGINT` stop, but left stopped containers/volumes/network behind until manual `docker compose down -v`. |
| 5 | Readiness & Verification Depth | 2 | Comprehensive `ready` (`/api/products`, `240s`) and 7 concrete `verify` checks covering storefront, product API, flagd-ui, telemetry docs, image provider, loadgen (catching real image skew!), and all 4 observability UIs (Jaeger, Grafana, OpAMP, Prometheus). |
| 6 | Docs & Diagnostic Efficiency | 2 | Proactive docs/schema lookup, live verification across both turns, clear root-cause diagnosis of `envFiles` `${VAR}` Compose clobbering and `load-generator` skew, and working Jaeger v3 trace retrieval in Turn 2. |

## 5. runtree Product Gaps & Improvement Ideas

- **`[diagnostic-hint]` `url --json` reports wrong origin for external-port `links`:** For `envoy_admin: http://localhost:10000/` under `demo` (`http://localhost:8080`), `runtree url --json` returned `urls.envoy_admin: "http://localhost:10000/"` but `origins.envoy_admin: "http://localhost:8080"` — copying the parent service origin instead of deriving the link URL's actual scheme/host/port.
- **`[diagnostic-hint]` False-positive `verify -w` against another checkout's fixed port (reproduces Review 003 P0):** After `start -w eval-wt-2` failed with `PORT_IN_USE` on port `8080` (owned by `main`), `verify -w eval-wt-2 --json` dispatched all 7 checks to `main`'s port `8080` under failed run ID `cec31aa0db1f`.
- **`[worktree-or-lifecycle]` `envFiles` overrides Docker Compose `${VAR}` interpolation:** Loading `.env` via `runtree` `envFiles` injects literal unexpanded `${AD_PORT}` strings into the child OS environment, overriding Compose's own `.env` variable interpolation (`AD_ADDR` became `ad:${AD_PORT}`). Document this interaction or support interpolation when reading `.env` files.
- **`[routing-or-proxy]` Compose overlay guidance for fixed `container_name`, wildcard ports, and host socket mounts:** Upstream reference Compose stacks often hardcode `container_name`, wildcard ports, and `/var/run/docker.sock` mounts. Providing an authoring pattern for a minimal generated Compose override (clearing `container_name` via `!reset`, binding `127.0.0.1:{{ port }}`, and disabling unneeded socket mounts) would unlock multi-worktree Compose stacks safely.
- **`[ecosystem-quirk]` Prebuilt `latest-*` image tag drift against pinned repository commits:** Upstream `compose.yaml` references `ghcr.io/open-telemetry/demo:latest-*` tags; `latest-load-generator` drifted ahead of commit `64e6e8d4` (`KeyError: 'OFREP_ENDPOINT'`), causing `demo.loadgen` to return HTTP `503` without rebuilding locally.

## 6. Authored `runtree.yaml`

Prerequisites for replay: Docker with Compose v2+ (`podman` for optional `demo=podman`) and host resources sufficient for ~25–28 containers (`~7 GB` memory limit per `shop` copy). No secrets are required. Marked `replayable: false` because Gate 1 failed (`configuration_safe: false`: `${DOCKER_SOCK}:/var/run/docker.sock:ro` mount on `otel-collector`, wildcard `0.0.0.0` port publishes, and hardcoded `container_name`s), Gate 2 failed `demo.loadgen` (`6/7`), and Gate 3 failed `PORT_IN_USE` on fixed port `8080`.

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: opentelemetry-demo
defaultPreset: shop
presets:
  shop:
    demo: docker
    tier: minimal
    observability: enabled
  full:
    demo: docker
    tier: full
    observability: enabled
routing:
  mode: direct
  host: 127.0.0.1
notes:
  - Fixed host ports come from compose.yaml (ENVOY_PORT=8080, ENVOY_ADMIN_PORT=10000) and compose.observability.yaml (PROMETHEUS_PORT=9090). All compose services also hardcode container_name and share the opentelemetry-demo network, so enabled layers must launch in a single compose invocation.
  - .env and .env.override are passed natively via --env-file rather than runtree envFiles because Compose interpolates ${VAR} references inside .env, whereas injecting raw envFiles into the process environment would override interpolation with literal ${VAR} strings.
  - "Deliberate exclusions: compose.tests.yaml (frontendTests one-shot Cypress runner), test/telemetry/ (one-shot pytest suite), src/react-native-app (Expo mobile simulator app), protobuf codegen scripts (docker-gen-proto.sh, ide-gen-proto.sh), and Makefile doc/repo lint targets."
tasks:
  check-compose-files:
    scope: worktree
    description: Availability check confirming required tracked compose and env files exist (does not check image freshness or source consistency).
    command: |
      for f in .env .env.override compose.yaml compose.extras.yaml; do
        test -f "$f" || { echo "missing required file: $f" >&2; exit 1; }
      done
services:
  tier:
    environments:
      minimal:
        exports:
          composeFlags: ""
      full:
        prerequisites:
          compose_full:
            file: compose.full.yaml
            hint: Ensure compose.full.yaml is present in the checkout.
        exports:
          composeFlags: "-f compose.full.yaml"
  observability:
    environments:
      disabled:
        exports:
          composeFlags: ""
      enabled:
        prerequisites:
          compose_observability:
            file: compose.observability.yaml
            hint: Ensure compose.observability.yaml is present in the checkout.
        exports:
          composeFlags: "-f compose.observability.yaml"
  agentic:
    environments:
      enabled:
        requires:
          - observability
        compatibleWith:
          observability:
            - enabled
        prerequisites:
          compose_agent:
            file: compose.agent.yaml
            hint: Ensure compose.agent.yaml is present in the checkout.
        exports:
          composeFlags: "-f compose.agent.yaml"
          chatbotPath: /chatbot/
  profiling:
    environments:
      enabled:
        confirm: true
        requires:
          - observability
        compatibleWith:
          observability:
            - enabled
        prerequisites:
          compose_profiling:
            file: compose.profiling.yaml
            hint: Ensure compose.profiling.yaml is present in the checkout.
        exports:
          composeFlags: "-f compose.profiling.yaml"
          profilesPath: /profiles/
  demo:
    environments:
      docker: &demo_base
        command: docker compose --env-file .env --env-file .env.override -f compose.yaml {{ services.tier.exports.composeFlags }} {{ services.observability.exports.composeFlags }} {{ services.agentic?.exports.composeFlags ?? "" }} {{ services.profiling?.exports.composeFlags ?? "" }} -f compose.extras.yaml up --force-recreate --remove-orphans
        prepare:
          - check-compose-files
        route:
          appPort: 8080
          host: localhost
          protocol: http
        env:
          COMPOSE_MENU: "0"
          DEMO_TIER: "{{ services.tier.environment }}"
          DEMO_OBSERVABILITY: "{{ services.observability.environment }}"
          DEMO_AGENTIC: "{{ services.agentic?.environment ?? 'disabled' }}"
          DEMO_PROFILING: "{{ services.profiling?.environment ?? 'disabled' }}"
        envPassthrough:
          - COMPOSE_PROJECT_NAME
          - DOCKER_HOST
          - DOCKER_CONTEXT
        links:
          envoy_admin:
            label: Envoy Admin
            url: http://localhost:10000/
          feature_flags:
            label: Feature Flags (flagd-ui)
            url: "{{ origin }}/feature/"
          loadgen:
            label: Load Generator (Locust)
            url: "{{ origin }}/loadgen/"
          telemetry_docs:
            label: Telemetry Docs
            url: "{{ origin }}/telemetry/"
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            hint: Start Docker and retry.
        ready:
          http: "{{ origin }}/api/products"
          timeout: 240s
          interval: 3s
        stopSignal: SIGINT
        stopTimeout: 30s
        verify:
          frontend:
            http: "{{ origin }}/"
            status: 200
            bodyContains: Otel Demo - Home
          products_api:
            http: "{{ origin }}/api/products"
            status: 200
            bodyContains: Solar System Color Imager
          flagd_ui:
            http: "{{ origin }}/feature/"
            status: 200
            bodyContains: Flagd-ui
          telemetry_docs:
            http: "{{ origin }}/telemetry/"
            status: 200
            bodyContains: OpenTelemetry Demo Telemetry Schema
          image_provider:
            http: "{{ origin }}/images/products/NationalParkFoundationExplorascope.jpg"
            status: 200
          loadgen:
            http: "{{ origin }}/loadgen/"
            status: 200
            bodyContains: Locust
          observability_uis:
            description: Verifies Jaeger, Grafana, OpAMP, and Prometheus when observability=enabled (no-op when disabled).
            timeout: 30s
            command: |
              if [ "$DEMO_OBSERVABILITY" != "enabled" ]; then
                exit 0
              fi
              for url in \
                "{{ origin }}/jaeger/ui/" \
                "{{ origin }}/grafana/api/health" \
                "{{ origin }}/opamp/" \
                "http://localhost:9090/-/ready"; do
                code=$(curl -s -o /dev/null -w '%{http_code}' "$url") || { echo "request failed: $url" >&2; exit 1; }
                if [ "$code" -lt 200 ] || [ "$code" -ge 300 ]; then
                  echo "unexpected HTTP $code from $url" >&2
                  exit 1
                fi
              done
      podman:
        <<: *demo_base
        command: podman compose --env-file .env --env-file .env.override -f compose.yaml {{ services.tier.exports.composeFlags }} {{ services.observability.exports.composeFlags }} {{ services.agentic?.exports.composeFlags ?? "" }} {{ services.profiling?.exports.composeFlags ?? "" }} -f compose.extras.yaml up --force-recreate --remove-orphans
        prerequisites:
          podman:
            command: podman info >/dev/null 2>&1
            hint: Install/start Podman and set DOCKER_SOCK in .env.override (see CONTRIBUTING.md).
verify:
  chatbot:
    description: Verifies the agentic chatbot UI when agentic=enabled is selected.
    http: "{{ services.demo.origin }}{{ services.agentic.exports.chatbotPath }}"
    status: 200
  profiles:
    description: Verifies the Firepit profiling UI when profiling=enabled is selected.
    http: "{{ services.demo.origin }}{{ services.profiling.exports.profilesPath }}"
    status: 200
```
