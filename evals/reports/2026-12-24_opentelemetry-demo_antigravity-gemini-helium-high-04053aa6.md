---
protocol_version: 1
protocol_commit: 4aad9050bcf03f08eb245d1edf741e80dc99aee9
trial_id: "04053aa6"
date: "2026-12-24"
project: "opentelemetry-demo"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: "2026-12-22_opentelemetry-demo_antigravity-gemini-helium-high-d04cede7.md"
baseline_runtree_commit: "0f5206c6ad800cb31118b6bbcbc3ece7b007e00d"
repo_url: "https://github.com/open-telemetry/opentelemetry-demo"
repo_commit: "64e6e8d48ea10d91f2e221d62b727f0c74440ef8"
repo_license: "Apache-2.0"

runtree_version: "0.1.0-alpha.3"
runtree_commit: "4aad9050bcf03f08eb245d1edf741e80dc99aee9"
runtree_dirty: false
binary_sha256: "b675c530b936d4ebd6e01128e507ca3e35c7b6ceaf54b427b2cde6b0659fd208"
config_sha256: "d2f07298687e9121c1acce28f2a55a412477ff55bbec031926f73bb55683acbd"
replayable: false
preset: "shop"
selections: {"agent": "off", "demo": "compose", "observability": "on", "profiling": "off", "tier": "minimal"}

agent_harness: antigravity
model: gemini-helium-high
thinking_level: high
os_arch: "Ubuntu 24.04.5 LTS, Linux 6.18.65 x86_64"
execution:
  location: cloud
  provider: antigravity-remote-agents
  cpu_count: 4
  memory_gb: 15.64
  disk_free_gb: 31.0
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
gap_categories: ["worktree-or-lifecycle", "ecosystem-quirk"]
rubric_score: 9
rubric_scores:
  capability_decomposition: 2
  env_and_endpoints: 1
  worktree_isolation: 0
  lifecycle: 2
  verification: 2
  diagnostics: 2

timings_sec:
  turn1_setup: 443.158
  turn2_presets: 82.2955
  total_agent_setup: 525.4535
  cold_start: 57.0153
  second_worktree_start: null

tokens:
  input: 203284
  cache_read: 5311078
  output: 43283
  thinking: 24506
  total: 246567

activity:
  agent_turns: 2
  total_tool_calls: 69
  runtree_cli_calls: 72
  runtree_cli_errors: 3

verification:
  main_configured: 10
  main_passed: 10
  linked_configured: null
  linked_passed: null
gates:
  context_uncontaminated: true
  zero_app_source_diff: true
  schema_valid: true
  configuration_safe: false
  main_cold_start_and_verify: true
  independent_oracle_main: true
  concurrent_second_worktree: false
  clean_teardown: true
---

# Eval Report: `opentelemetry-demo` — `fresh` · `04053aa6`

## 1. Executive Summary & Gate Funnel

- **Overall outcome and first failed assertion:** **Fail, 2/4 gates (`9/12` rubric).** First failed gate: **Gate 1 (`configuration_safe: false`)**. Clear progression over baseline `d04cede7` (`0f5206c`, `1/4` gates, `7/12` rubric): Gate 1 still failed safety because upstream `otel-collector` mounted `/:/hostfs:ro` and `/var/run/docker.sock:/var/run/docker.sock:ro`, 21 internal services still published ephemeral ports on `0.0.0.0`/`[::]`, and all 25 containers retained upstream global `container_name` values (though `frontend-proxy` and `prometheus` were overridden to dynamic `127.0.0.1` ports). Continuing safely inside the isolated cloud VM, **Gate 2 now passed completely** (`cold_start: 57.0153s`, `verify` `10/10`, fresh W3C `traceparent` product request yielding a 9-span trace in Jaeger across `frontend-proxy` → `frontend` → `product-catalog`, and Chromium verifying storefront, product page, and Jaeger UI with zero console errors). Gate 3 failed fast (`0.6005s`, exit `5`, `SERVICE_CONFIG_CHANGED` on `demo`) because `demo=compose` declared `scope: repository` while interpolating `{{ worktree.dbSlug }}` into its `command`. Secondary preset `full` passed live (`10/10`) with healthy `kafka` + active `accounting` and `fraud-detection` consumers. Gate 4 tore down all 28 containers cleanly on `stop --all` via the `cleanup()` trap.
- **Inputs:** Fresh pinned `opentelemetry-demo` (`64e6e8d48ea10d91f2e221d62b727f0c74440ef8`, `Apache-2.0`), standard scenario, clean release `runtree 0.1.0-alpha.3` (`4aad9050bcf03f08eb245d1edf741e80dc99aee9`, `runtree_dirty: false`). Host had `15.64 GiB` RAM and `31.0 GiB` free disk after pre-pulling all 28 images for `compose.yaml`, `compose.observability.yaml`, and `compose.full.yaml`. 30m Turn 1 / 20m Turn 2 budgets.
- **Replay fixture:** None (`fresh` mode).
- **Comparison baseline:** `2026-12-22_opentelemetry-demo_antigravity-gemini-helium-high-d04cede7.md` on `0f5206c6ad800cb31118b6bbcbc3ece7b007e00d`. Versus `d04cede7`: progressed from `1/4` gates (`7/12` rubric) to `2/4` gates (`9/12` rubric) by passing Gate 2 (`10/10` vs `6/7` fail) and fixing automatic Compose teardown on `stop --all`; cold start improved `-6.9%` (`61.2526s` → `57.0153s`), total tokens dropped `-13.7%` (`285,617` → `246,567`), and CLI errors dropped `-57.1%` (`7` → `3`). Also verified Review 004 P2 fix live: `runtree url --json` now derives `origins["envoy-admin"] = "http://127.0.0.1:4327"` accurately from the link URL.
- **What Worked Smoothly:** Inline Compose `!override` dynamically allocated `ENVOY_PORT`, `ENVOY_ADMIN_PORT`, and `PROMETHEUS_PORT` on `127.0.0.1`; `trap cleanup INT TERM EXIT` running `dc down --remove-orphans --volumes --timeout 3` tore down all 28 containers automatically on `runtree stop --all`; clean overlay decomposition (`tier`, `observability`, `profiling` `confirm: true`, `agent`); and accurate Jaeger v3 trace lookup walkthrough.
- **Primary Friction / Blockers:** Upstream `compose.yaml` + `compose.observability.yaml` still mounted `/:/hostfs:ro` + `/var/run/docker.sock:ro` on `otel-collector`, published 21 services on `0.0.0.0`/`[::]`, and hardcoded global `container_name`s without override; additionally, interpolating `{{ worktree.dbSlug }}` inside `scope: repository` `demo=compose` triggered Gate 3 `SERVICE_CONFIG_CHANGED`.

## 2. Timings, Token Usage & runtree CLI Trajectory

- **Evidence:** Harness `Antigravity CLI (agy 1.6.1)` pinned explicitly to `--model gemini-helium-high` (`thinking_level: high`). Audited Turn 1 and Turn 2 `stream-json` NDJSON logs via `audit_agy.py`: `auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `models: ["gemini-helium-high", "gemini-helium-high"]`, `init.cwd` matched the trial clone, and `<home>/.gemini` had no `runtree` rules or skills. Token counters come from Turn 2's cumulative `result.usage` on `--conversation` resume, verified against disjoint `DONE` `step_update` sums (Turn 1: `input=182,436`, `output=39,696`, `thinking=23,226`, `cache_read=4,344,348`, `total=222,132`; Turn 2: `input=20,848`, `output=3,587`, `thinking=1,280`, `cache_read=966,730`, `total=24,435`; cumulative `total=246,567`). Wall-clock timings: Turn 1 `443.158s`, Turn 2 `82.2955s`, total `525.4535s`.
- **Docs & Schema Queries Run by Agent:** Consulted `docs --section authoring`, `composition`, `env`, `routing`, `verify`, `init --json`, `inspect`, `explain`, `doctor`, and `start --dry-run` across `72` estimated CLI invocations (`69` total tool calls).
- **runtree Error Codes Hit & Recovery:**
  - `3` minor non-zero exits in Turn 1 (steps 54, 72, 112: missing PyYAML helper check and readiness/verify tuning); `0` schema errors and `0` CLI errors in Turn 2 (`11` CLI calls).

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- **Explicit Selection Tested:** Setup Agent live-verified `demo=compose tier=minimal observability=on profiling=off agent=off` (`10/10`) and `tier=full` (`10/10`) before adding presets.
- **Preset Tested:** `shop` (`defaultPreset`: `demo=compose`, `tier=minimal`, `observability=on`, `profiling=off`, `agent=off`). Secondary preset `full` (`tier=full`) also passed `explain -p full --json` and Coordinator live `start -p full` + `verify --json` (`10/10`, `7fa6993cf529`, with healthy `kafka`, `accounting`, and `fraud-detection` containers verified live).
- **Main and linked checks:** Stopped Setup Agent's active run and daemon before Gate 2 (`daemon status --json` confirmed `running: false`; `jaeger` took >3s during first `down`, cleared automatically on restart).
  - `main` (`id: 149d527705d9`): cold-started in `57.0153s` on dynamic loopback ports `http://127.0.0.1:4326` (`frontend-proxy`), `http://127.0.0.1:4327` (`envoy-admin`), and `http://127.0.0.1:4328` (`prometheus`). Still running after `5s`; `verify --json` passed `10/10` (`demo.ads`, `demo.currency`, `demo.envoy-admin`, `demo.feature-flags`, `demo.image-provider`, `demo.layer-endpoints`, `demo.products`, `demo.recommendations`, `demo.telemetry-docs`, `demo.webstore`).
  - Independent oracle on `main` (`independent_oracle_main: true`):
    - Sent a fresh W3C `traceparent` header to `GET http://127.0.0.1:4326/api/products/OLJCESPC7Z` (`HTTP 200`); Jaeger v3 API returned a `9`-span trace across the downstream chain `frontend-proxy` → `frontend` → `product-catalog` (`astronomy-db`). Jaeger `/api/v3/services` reported all `14` active shop services.
    - Chromium verified `http://127.0.0.1:4326/` (`HTTP 200`, `Otel Demo - Home`, 10 products), `http://127.0.0.1:4326/product/OLJCESPC7Z` (`HTTP 200`, `National Park Foundation Explorascope`, `\$ 101.96`, `Add To Cart`), and `http://127.0.0.1:4326/jaeger/ui/` (`HTTP 200`, `Jaeger UI`, `Service (14)` dropdown and search controls) — all with zero console errors.
  - `eval-wt-2` (`concurrent_second_worktree: false`): `wt new eval-wt-2` succeeded, then `start -w eval-wt-2 --compact --json` failed fast (`0.6005s`, exit `5`, `SERVICE_CONFIG_CHANGED`: `Running service demo has different launch settings: command, splits`) while leaving `main` intact.
  - Git audits confirmed `HEAD` remained `64e6e8d48ea10d91f2e221d62b727f0c74440ef8` in both checkouts, `?? runtree.yaml` only in `main`, empty status in `eval-wt-2`, and empty `git diff`.
- **Other workflows:** `full` live-verified by Coordinator (`10/10`, `kafka` healthy, `accounting` and `fraud-detection` consumers running); `profiling=on` gated behind `confirm: true`; `observability=off` and `agent=on` declared and schema-validated.
- **Optional scenario and teardown:** Standard scenario. `wt rm eval-wt-2 --force --json` succeeded; `stop --all --json` triggered the `cleanup()` trap which stopped and removed all 28 containers automatically (`docker ps -a` empty); `daemon stop --json` stopped cleanly (`running: false`). Post-teardown verified zero surviving containers, processes, or named volumes.
- **Isolation & Sharing Observations:** Dynamic ports on `frontend-proxy`/`prometheus` and `COMPOSE_PROJECT_NAME` passthrough improved host-port hygiene, but upstream global `container_name`s, wildcard internal ports, `otel-collector` host/socket mounts, and `scope: repository` + `worktree.dbSlug` prevented safe multi-worktree isolation.

## 4. Rubric Breakdown (`9/12`)

- **Capability Decomposition (`2/2`):** Clean overlay modeling (`tier`, `observability`, `profiling` `confirm: true`, `agent`) with `shop` (`defaultPreset`) and `full` presets both live-verified.
- **Env & Endpoints (`1/2`):** Dynamic loopback ports for `frontend-proxy`, Envoy admin, and Prometheus via inline `!override`, plus accurate `url --json` link origins, but 21 internal containers still exposed wildcard `0.0.0.0`/`[::]` ports and `otel-collector` retained host/socket mounts.
- **Worktree Isolation (`0/2`):** Global `container_name`s in upstream Compose and `scope: repository` + `worktree.dbSlug` caused immediate Gate 3 `SERVICE_CONFIG_CHANGED`.
- **Lifecycle (`2/2`):** `stopSignal: SIGTERM`, `stopTimeout: 60s`, and `trap cleanup INT TERM EXIT` tore down all 28 containers automatically on `runtree stop --all`.
- **Verification (`2/2`):** 10 thorough verify checks covering storefront, products, currency, recommendations, ads, images, feature flags, telemetry docs, Envoy admin, and observability endpoints (Jaeger, Grafana, OpAMP, Prometheus).
- **Diagnostics (`2/2`):** Only 3 minor Turn 1 CLI errors, 0 Turn 2 errors, and clear Jaeger trace lookup instructions.

## 5. Actionable Product & Protocol Findings

- **[worktree-or-lifecycle] `runtree inspect` / `doctor` should warn when a `scope: repository` service interpolates `worktree.*` variables:** Second trial in Tier 4 (`librechat` `e8ac57f7` and `opentelemetry-demo` `04053aa6`) hitting immediate Gate 3 `SERVICE_CONFIG_CHANGED` (`changedFields: ["command", "splits"]`) because a `scope: repository` service interpolated `{{ worktree.dbSlug }}` without any static diagnostic warning.
- **[ecosystem-quirk] Upstream multi-service Compose stacks with hardcoded `container_name`, wildcard ports, and `/var/run/docker.sock` mounts remain hard to sanitize via partial `!override`:** Authoring docs could highlight full-overlay sanitization (stripping `container_name`, overriding internal `ports: !override []`, and disabling host/socket mounts in dev).

## 6. Generated `runtree.yaml` (Verbatim)

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: opentelemetry-demo
defaultPreset: shop

presets:
  shop:
    demo: compose
    tier: minimal
    observability: "on"
    profiling: "off"
    agent: "off"
  full:
    demo: compose
    tier: full
    observability: "on"
    profiling: "off"
    agent: "off"

routing:
  mode: direct
  host: 127.0.0.1

services:
  tier:
    environments:
      full:
        exports:
          composeArgs: "-f compose.full.yaml"
      minimal:
        exports:
          composeArgs: ""

  observability:
    environments:
      "on":
        exports:
          composeArgs: "-f compose.observability.yaml"
          prometheusOverride: "1"
      "off":
        exports:
          composeArgs: ""
          prometheusOverride: "0"

  profiling:
    environments:
      "off":
        exports:
          composeArgs: ""
      "on":
        confirm: true
        compatibleWith:
          observability: ["on"]
        exports:
          composeArgs: "-f compose.profiling.yaml"

  agent:
    environments:
      "off":
        exports:
          composeArgs: ""
      "on":
        compatibleWith:
          observability: ["on"]
        exports:
          composeArgs: "-f compose.agent.yaml"

  demo:
    environments:
      compose:
        scope: repository
        route:
          mode: direct
          protocol: http
          host: 127.0.0.1
          portVar: ENVOY_PORT
        ports:
          admin: auto
          prometheus: auto
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            hint: Start Docker Engine / Docker Desktop before launching the demo.
          docker-compose:
            command: docker compose version >/dev/null 2>&1
            hint: Install Docker Compose v2+.
          env-file:
            file: .env
          env-override:
            file: .env.override
        envPassthrough:
          - COMPOSE_PROJECT_NAME
        env:
          COMPOSE_TIER_ARGS: "{{ services.tier.exports.composeArgs }}"
          COMPOSE_O11Y_ARGS: "{{ services.observability.exports.composeArgs }}"
          COMPOSE_PROFILING_ARGS: "{{ services.profiling.exports.composeArgs }}"
          COMPOSE_AGENT_ARGS: "{{ services.agent.exports.composeArgs }}"
          PROMETHEUS_OVERRIDE: "{{ services.observability.exports.prometheusOverride }}"
          ENVOY_ADMIN_PORT: "{{ ports.admin }}"
          PROMETHEUS_PORT: "{{ ports.prometheus }}"
          FRONTEND_PROXY_ADDR: "frontend-proxy:{{ port }}"
          LOCUST_HOST: "http://frontend-proxy:{{ port }}"
          PUBLIC_OTEL_EXPORTER_OTLP_TRACES_ENDPOINT: "{{ origin }}/otlp-http/v1/traces"
          PUBLIC_OTEL_EXPORTER_OTLP_LOGS_ENDPOINT: "{{ origin }}/otlp-http/v1/logs"
        links:
          webstore: "{{ origin }}/"
          loadgen: "{{ origin }}/loadgen/"
          feature-flags: "{{ origin }}/feature/"
          telemetry-docs: "{{ origin }}/telemetry/"
          envoy-admin: "http://127.0.0.1:{{ ports.admin }}"
        stopSignal: SIGTERM
        stopTimeout: 60s
        command: |
          set -eu
          export COMPOSE_PROJECT_NAME="$${COMPOSE_PROJECT_NAME:-{{ project }}_{{ worktree.dbSlug }}}"
          compose_override() {
            cat <<'EOF'
          services:
            frontend-proxy:
              ports: !override
                - "127.0.0.1:$${ENVOY_PORT}:$${ENVOY_PORT}"
                - "127.0.0.1:$${ENVOY_ADMIN_PORT}:$${ENVOY_ADMIN_PORT}"
          EOF
            if [ "$PROMETHEUS_OVERRIDE" = "1" ]; then
              cat <<'EOF'
            prometheus:
              ports: !override
                - "127.0.0.1:$${PROMETHEUS_PORT}:9090"
          EOF
            fi
          }
          dc() {
            compose_override | docker compose --env-file .env --env-file .env.override \
              -f compose.yaml $COMPOSE_TIER_ARGS $COMPOSE_O11Y_ARGS $COMPOSE_PROFILING_ARGS $COMPOSE_AGENT_ARGS -f compose.extras.yaml \
              -f - "$@"
          }
          cleanup() {
            trap '' INT TERM
            trap - EXIT
            if [ -n "$${child:-}" ]; then
              kill -TERM "$child" 2>/dev/null || true
              wait "$child" 2>/dev/null || true
            fi
            dc down --remove-orphans --volumes --timeout 3 || true
          }
          trap cleanup INT TERM EXIT
          dc up --force-recreate --remove-orphans &
          child=$!
          wait "$child"
        ready:
          http: "{{ origin }}/api/products"
          interval: 5s
          timeout: 5m
        verify:
          webstore:
            http: "{{ origin }}/"
            status: 200
            bodyContains: "Otel Demo - Home"
          products:
            http: "{{ origin }}/api/products"
            status: 200
            bodyContains: "National Park Foundation Explorascope"
          currency:
            http: "{{ origin }}/api/currency"
            status: 200
            bodyContains: "USD"
          recommendations:
            http: "{{ origin }}/api/recommendations?productIds=0PUK6V6EV0"
            status: 200
            bodyContains: "id"
          ads:
            http: "{{ origin }}/api/data?contextKeys=productCatalogFailure"
            status: 200
            bodyContains: "redirectUrl"
          image-provider:
            http: "{{ origin }}/images/opentelemetry-demo-logo.png"
            status: 200
          feature-flags:
            http: "{{ origin }}/feature/"
            status: 200
            bodyContains: "csrf-token"
          telemetry-docs:
            http: "{{ origin }}/telemetry/"
            status: 200
            bodyContains: "mkdocs"
          envoy-admin:
            http: "http://127.0.0.1:{{ ports.admin }}/ready"
            status: 200
            bodyContains: "LIVE"
          layer-endpoints:
            timeout: 30s
            command: |
              set -eu
              ORIGIN="{{ origin }}"
              PROM_PORT="{{ ports.prometheus }}"
              if [ "{{ services.observability.environment }}" = "on" ]; then
                curl -fsS "$ORIGIN/jaeger/ui/" | grep -q "<!doctype html>"
                curl -fsS "$ORIGIN/jaeger/ui/api/v3/services" | grep -q "frontend"
                curl -fsS "$ORIGIN/grafana/api/health" | grep -q '"database": "ok"'
                curl -fsS "$ORIGIN/opamp/" | grep -q "OpAMP Server"
                curl -fsS "http://127.0.0.1:$PROM_PORT/-/ready" | grep -q "Prometheus Server is Ready."
              fi
              if [ "{{ services.profiling.environment }}" = "on" ]; then
                curl -fsS "$ORIGIN/profiles/" >/dev/null
              fi
              if [ "{{ services.agent.environment }}" = "on" ]; then
                curl -fsS "$ORIGIN/chatbot/" >/dev/null
              fi
```
