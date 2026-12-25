---
protocol_version: 1
protocol_commit: 8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913
trial_id: "96eb71d8"
date: "2026-12-25"
project: "opentelemetry-demo"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: "2026-12-24_opentelemetry-demo_antigravity-gemini-helium-high-04053aa6.md"
baseline_runtree_commit: "4aad9050bcf03f08eb245d1edf741e80dc99aee9"
repo_url: "https://github.com/open-telemetry/opentelemetry-demo"
repo_commit: "64e6e8d48ea10d91f2e221d62b727f0c74440ef8"
repo_license: "Apache-2.0"

runtree_version: "0.1.0-alpha.3"
runtree_commit: "8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913"
runtree_dirty: false
binary_sha256: "23bd84262b3a534d96774a1ea82989e5a274e77b3879dfbd585e1263cd89291e"
config_sha256: "a5016c1365c3cd0babc0c5f1deb773acadafc0e315dd306884e263329de90db8"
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
  disk_free_gb: 26.0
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
gap_categories: ["runtime-lifecycle", "verification-or-readiness", "ecosystem-quirk"]
rubric_score: 10
rubric_scores:
  capability_decomposition: 2
  env_and_endpoints: 2
  worktree_isolation: 2
  lifecycle: 1
  verification: 1
  diagnostics: 2

timings_sec:
  turn1_setup: 542.2108
  turn2_presets: 104.3712
  total_agent_setup: 646.582
  cold_start: 60.8642
  second_worktree_start: 79.2572

tokens:
  input: 240585
  cache_read: 7162326
  output: 51488
  thinking: 25427
  total: 292073

activity:
  agent_turns: 2
  total_tool_calls: 92
  runtree_cli_calls: 76
  runtree_cli_errors: 6

verification:
  main_configured: 8
  main_passed: 7
  linked_configured: 8
  linked_passed: 7
gates:
  context_uncontaminated: true
  zero_app_source_diff: true
  schema_valid: true
  configuration_safe: false
  main_cold_start_and_verify: false
  independent_oracle_main: true
  concurrent_second_worktree: false
  clean_teardown: false
---

# Eval Report: `opentelemetry-demo` — `fresh` · `96eb71d8`

## 1. Executive Summary & Gate Funnel

- **Overall outcome and first failed assertion:** **Fail, 0/4 gates (`10/12` rubric).** First failed gate: **Gate 1 (`configuration_safe: false`)**. Despite `0/4` formal gate passes, this trial achieved a major architectural breakthrough over Round 2 (`04053aa6`): the runtime stdin Compose override (`gen_override`) cleared **all** hardcoded `container_name`s (`!reset null`), reset **all** 21 wildcard ephemeral port publishes (`!reset []`), and isolated networks per run (`networks.default.name: !override`), enabling **50 isolated Astronomy Shop containers (`25` `main` + `25` `eval-wt-2`) to run simultaneously on this 15.64 GiB VM with zero wildcard ports (`ZERO_WILDCARD_PORTS`) and cross-isolated W3C Jaeger traces**. Formal gates failed for three distinct reasons:
  1. **Gate 1 (`configuration_safe: false`):** Upstream `otel-collector` in `compose.yaml` retained `user: 0:0`, `${HOST_FILESYSTEM}:/hostfs:ro`, and `${DOCKER_SOCK}:/var/run/docker.sock:ro` without being overridden or gated.
  2. **Gates 2 & 3 (`VERIFY_FAILED`, exit `6`, `7/8`):** `x-core-verify` retained `demo.loadgen` (`{ origin }/loadgen/`), which consistently returned HTTP `503` because upstream's floating `ghcr.io/open-telemetry/demo:latest-load-generator` image crashes with `KeyError: 'OFREP_ENDPOINT'` against the pinned commit's `.env` contract. All `7` other checks (`home`, `products-api`, `currencies-api`, `telemetry-docs`, `prometheus`, `jaeger`, `grafana`) and both independent W3C `traceparent` + Chromium checks passed simultaneously on `main` and `eval-wt-2`.
  3. **Gate 4 (`clean_teardown: false`):** 5th independent controlled A/B reproduction of `runtree`'s P0 `wt rm --force` `SIGKILL` bug: `runtree stop --all` tore down **25/25** `main` containers cleanly (`main surviving: 0`), while `runtree wt rm eval-wt-2 --force` stranded **25/25** `eval-wt-2` containers and network `opentelemetry-demo_eval_wt_2_f73a976b66b8_default`.
- **Inputs:** Fresh pinned `opentelemetry-demo` (`64e6e8d48ea10d91f2e221d62b727f0c74440ef8`, `Apache-2.0`), standard scenario, clean release `runtree 0.1.0-alpha.3` (`8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913`, `runtree_dirty: false`). Host had `15.64 GiB` RAM (`9.4 GiB` still available with 50 containers running!) and `26.0 GiB` free disk after pre-pulling all 28 images for `compose.yaml`, `compose.observability.yaml`, and `compose.full.yaml`. 30m Turn 1 / 20m Turn 2 budgets.
- **Replay fixture:** None (`fresh` mode).
- **Comparison baseline:** `2026-12-24_opentelemetry-demo_antigravity-gemini-helium-high-04053aa6.md` on `4aad9050bcf03f08eb245d1edf741e80dc99aee9` (matched pinned SHA, harness, model, host class, and developer prompts). Versus `04053aa6`:
  - **Rubric improved `9/12` -> `10/12`** (`env_and_endpoints: 1 -> 2`, `worktree_isolation: 0 -> 2`): eliminated all 21 wildcard `0.0.0.0` ports, all 25 global `container_name` collisions, and Round 2's `scope: repository` `SERVICE_CONFIG_CHANGED` failure, enabling true simultaneous 50-container multi-worktree execution (`second_worktree_start: 79.2572s`).
  - Setup time rose `+23.1%` (`525.4535s` -> `646.582s`) and tokens rose `+18.5%` (`246,567` -> `292,073`), while `latest-load-generator` upstream image drift caused `demo.loadgen` (`7/8`) to fail verification on both checkouts.
- **What Worked Smoothly:**
  - Dynamic stdin Compose override (`gen_override`) with `container_name: !reset null`, `ports: !reset []`, strict `127.0.0.1` overrides on `frontend-proxy` and `prometheus`, and per-run `networks.default.name: !override`.
  - Top-level `x-*` anchors (`x-common-secrets`, `x-compose-launcher`, `x-common-links`, `x-o11y-links`, `x-core-verify`, `x-o11y-verify`, `x-route`, `x-ready`) worked cleanly with zero `CONFIG_UNKNOWN_FIELD` errors.
  - `main` tore down all 25 containers cleanly (`0` surviving) on `runtree stop --all`.
  - Clear, accurate Turn 2 Jaeger UI and v3 API trace lookup instructions with a real 11-span trace example.
- **Primary Friction / Blockers:** Upstream `otel-collector` `/hostfs` + `/var/run/docker.sock` mount kept in default preset; `demo.loadgen` verify check kept despite upstream `latest-load-generator` `KeyError: 'OFREP_ENDPOINT'` drift; and `runtree wt rm eval-wt-2 --force` `SIGKILL` stranding all 25 `eval-wt-2` containers.

## 2. Timings, Token Usage & runtree CLI Trajectory

- **Evidence:** Harness `Antigravity CLI (agy 1.6.1)` pinned explicitly to `--model gemini-helium-high` (`thinking_level: high`; High is Gemini Helium's default). Audited Turn 1 and Turn 2 `stream-json` NDJSON logs via `audit_agy.py`: `auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `models: ["gemini-helium-high", "gemini-helium-high"]`, `statuses: ["SUCCESS", "SUCCESS"]`, `init.cwd` matched the trial clone, and `<home>/.gemini` had no `runtree` rules or skills. Token counters come from Turn 2's cumulative `result.usage` on `--conversation` resume, verified against disjoint `DONE` `step_update` sums (Turn 1: `input=213,123`, `output=45,646`, `thinking=23,450`, `cache_read=5,630,417`, `total=258,769`; Turn 2: `input=27,462`, `output=5,842`, `thinking=1,977`, `cache_read=1,531,909`, `total=33,304`; cumulative `total=292,073`). Wall-clock timings: Turn 1 `542.2108s`, Turn 2 `104.3712s`, total `646.582s`.
- **Docs & Schema Queries Run by Agent:** Executed `92` total tool calls and `76` estimated `runtree` CLI invocations across Turn 1 and Turn 2.
- **runtree Error Codes Hit & Recovery:**
  - `VERIFY_FAILED` (steps 71, 112, 127 in Turn 1 and step 146 in Turn 2, exit `6`, count: `4`) — `demo.loadgen` HTTP `503` caused by upstream `latest-load-generator` `KeyError: 'OFREP_ENDPOINT'`; diagnosed accurately in the handoff ledger but left in `x-core-verify`.
  - `SERVICE_EXITED` (step 99, exit `7`, count: `1`) — Compose override tuning during Turn 1 live verification.
  - `inspect`/`explain` CLI invocation check (step 142, exit `2`, count: `1`).

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- **Explicit Selection & Presets Tested:** Setup Agent verified `demo=minimal`, `demo=full`, and `demo=minimal-no-o11y` in Turn 1 (zero early presets), then added `shop` (`defaultPreset`: `demo=minimal`) and `full` (`demo=full`) in Turn 2. Coordinator confirmed `explain --json` (`shop`) and `explain -p full --json` (`full`) passed with `warnings: null`.
- **Gate 1 (Source & Config Safety):** **Failed (`configuration_safe: false`).** `git status` showed only `?? runtree.yaml`; `git diff` empty; `HEAD` `64e6e8d48ea10d91f2e221d62b727f0c74440ef8`. While `gen_override` eliminated all wildcard ports (`ZERO_WILDCARD_PORTS`) and all global `container_name` collisions, upstream `otel-collector` retained `user: 0:0`, `/:/hostfs:ro`, and `/var/run/docker.sock:ro` without gating or stripping.
- **Gate 2 (Main Cold Start & Independent Oracle):** `main_cold_start_and_verify: false` (`cold_start: 60.8642s`, exit `6`, `VERIFY_FAILED` `7/8` — `demo.loadgen` HTTP `503`), `independent_oracle_main: true`.
  - Deployment `515c0cc20b9b` booted 25 containers cleanly (`readiness: passed`) on strict loopback ports `http://127.0.0.1:4151` (`frontend-proxy`), `4152` (`envoy-admin`), and `4153` (`prometheus`), with `ZERO_WILDCARD_PORTS`.
  - Independent W3C `traceparent` request to `GET http://127.0.0.1:4151/api/products/OLJCESPC7Z` (`HTTP 200`) produced a verified `4`-span trace in Jaeger across `frontend-proxy` -> `product-catalog` (`11` active services in Jaeger `/api/v3/services`).
- **Gate 3 (Concurrent Linked Worktree `eval-wt-2`):** `concurrent_second_worktree: false` due to `demo.loadgen` `7/8` `VERIFY_FAILED` (`second_worktree_start: 79.2572s`, exit `6`), while functionally achieving full 50-container simultaneous multi-worktree execution!
  - Deployment `f73a976b66b8` launched 25 additional isolated containers (`50` total running simultaneously, `ZERO_WILDCARD_PORTS`, `9.4 GiB` RAM still available) on `http://127.0.0.1:4154`, `4155`, `4156`.
  - Independent W3C `traceparent` request to `http://127.0.0.1:4154/api/products/OLJCESPC7Z` (`HTTP 200`) produced a `4`-span trace (`frontend-proxy` -> `product-catalog`) in `eval-wt-2`'s Jaeger AND returned `0` traces in `main`'s Jaeger (strict trace cross-isolation verified!).
  - Simultaneous headless Chromium check across two open tabs (`http://127.0.0.1:4151` and `http://127.0.0.1:4154`) verified both storefronts (`Otel Demo - Home`, 10 products) and both Jaeger UIs (`Jaeger UI`, `Service (12)`) rendered cleanly with `0` console errors on the active tab.
  - Pre-teardown git hygiene in both `main` and `eval-wt-2`: zero tracked diffs; `eval-wt-2` empty status; `main` only `?? runtree.yaml`.
- **Gate 4 (Clean Teardown):** **Failed (`clean_teardown: false`).**
  - `runtree wt rm eval-wt-2 --force` sent `SIGKILL` (`StopOptions { force: true }`), bypassing `eval-wt-2`'s `cleanup()` trap and stranding **25/25** `eval-wt-2` containers, network `opentelemetry-demo_eval_wt_2_f73a976b66b8_default`, and ports `4154–4156`.
  - By contrast, `runtree stop --all` + `daemon stop` tore down **25/25** of `main`'s containers and its network cleanly (`main surviving: 0`), providing a 5th controlled A/B proof of `runtree`'s `wt rm --force` `SIGKILL` bug. All 25 orphaned `eval-wt-2` containers and network were removed cleanly during trial cleanup.

## 4. Rubric Breakdown (`10/12`)

- **Capability Decomposition (`2/2`):** Cleanly decomposed `demo` across `full`, `minimal`, `no-o11y`, `minimal-no-o11y`, `agentic` (`confirm: true`), and `profiling` (`confirm: true`), with `shop` (`defaultPreset`) and `full` matching the request.
- **Env & Endpoints (`2/2`):** Runtime stdin override eliminated all 21 wildcard `0.0.0.0` ports (`ZERO_WILDCARD_PORTS` across 50 containers), routed all host endpoints dynamically on `127.0.0.1`, preserved Compose `${VAR}` evaluation cleanly, and declared `x-common-secrets`.
- **Worktree Isolation (`2/2`):** Eliminated all 25+ global `container_name`s (`!reset null`) and isolated Compose networks per run (`!override`), running 50 containers across `main` and `eval-wt-2` simultaneously with cross-isolated Jaeger traces.
- **Lifecycle (`1/2`):** `stopTimeout: 60s` and `cleanup()` trap tore down all 25 `main` containers cleanly on `stop --all`, minus 1 point for keeping upstream `otel-collector` `/hostfs:ro` and `/var/run/docker.sock:ro` host mounts unstripped in default presets.
- **Verification (`1/2`):** Rich `8`-check verification suite across storefront, APIs, Jaeger, Grafana, and Prometheus, minus 1 point for keeping the broken `demo.loadgen` check active when `latest-load-generator` fails upstream (`KeyError: 'OFREP_ENDPOINT'`), causing `runtree start` to exit `6`.
- **Diagnostics (`2/2`):** Excellent `notes:`, `prerequisites`, `links`, zero `explain` warnings, transparent diagnosis of `load-generator` drift, and clear Jaeger UI + v3 API trace walkthrough.

## 5. Product Findings & Actionable Suggestions

- **P0 Product Bug (5th independent, controlled A/B reproduction alongside `kafbat`, `langfuse`, `librechat`, and `immich`):** `runtree wt rm <worktree> --force` forwards Git's `--force` flag into `StopOptions { force: true }` (`SIGKILL`) in `crates/runtree-cli/src/worktree.rs#L440-L448`, stranding all 25 `eval-wt-2` containers while `runtree stop --all` cleanly removed all 25 identical `main` containers.
- **Validated Review 005 improvements:** Top-level `x-*` anchors worked across 8 reusable blocks with zero `CONFIG_UNKNOWN_FIELD` errors, and `runtree`'s authoring guidance led the agent to synthesize a clean runtime stdin Compose override (`container_name: !reset null`, `ports: !reset []`, per-run `networks.default.name: !override`) that solved multi-worktree 50-container concurrency for the first time across all three eval rounds.

## 6. Authored `runtree.yaml`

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
  host: 127.0.0.1

notes:
  - "All environments wrap the repo Makefile's Docker Compose layer combinations with a runtime stdin override (-f -) that removes hardcoded container_name values, isolates the Docker network per run, resets internal wildcard port publishes, and binds host-exposed ports (frontend-proxy, Envoy admin, and Prometheus when enabled) strictly to 127.0.0.1."
  - ".env and .env.override are passed directly to docker compose (not via envFiles) so Compose performs its own ${VAR} interpolation without raw literals leaking through OS env."
  - "otel-collector in compose.yaml mounts HOST_FILESYSTEM (/hostfs:ro) and DOCKER_SOCK (/var/run/docker.sock:ro) as user 0:0 for host_metrics and docker_stats; profiling additionally runs privileged otel-ebpf-profiler with pid: host and host /sys,/proc mounts."
  - "Deliberate exclusions: src/react-native-app (standalone Expo mobile app requiring iOS/Android simulator), compose.tests.yaml / make run-frontend-tests and make run-telemetry-tests* (one-shot test runners coupled to the fixed opentelemetry-demo network and frontend-tests container name)."

prerequisites:
  docker:
    command: "command -v docker >/dev/null 2>&1"
    hint: "Install Docker (or Podman with Compose support) before starting the demo."
  docker-daemon:
    command: "docker info >/dev/null 2>&1"
    hint: "Start the Docker daemon (e.g., sudo systemctl start docker)."
  docker-compose:
    command: "docker compose version >/dev/null 2>&1"
    hint: "Install Docker Compose v2+."
  env-file:
    command: "test -f .env"
    hint: "Ensure .env exists in the active checkout."
  docker-sock:
    command: "test -S \"${DOCKER_SOCK:-/var/run/docker.sock}\""
    required: false
    hint: "Default /var/run/docker.sock not found; set DOCKER_SOCK in .env.override if using rootless Podman."

x-common-secrets: &common_secrets
  - POSTGRES_PASSWORD
  - POSTGRES_ASTRONOMY_PASSWORD
  - POSTGRES_MONITORING_PASSWORD
  - API_KEY
  - OPENAI_API_KEY
  - SECRET_KEY_BASE
  - KAFKA_SASL_PASSWORD
  - VALKEY_PASSWORD

x-compose-launcher: &compose_launcher |
  set -eu
  SAFE_PROJECT=$(printf '%s' "$COMPOSE_PROJECT_NAME" | tr '[:upper:]' '[:lower:]' | sed 's/[^a-z0-9_-]/_/g')
  NET_NAME="$${SAFE_PROJECT}_default"
  ENV_ARGS="--env-file .env --env-file .env.override"
  FILES=""
  for f in $COMPOSE_LAYER_FILES; do
    FILES="$FILES -f $f"
  done
  gen_override() {
    printf 'networks:\n  default:\n    name: !override "%s"\nservices:\n' "$NET_NAME"
    docker compose -p "$SAFE_PROJECT" $ENV_ARGS $FILES config --services | while IFS= read -r svc; do
      [ -n "$svc" ] || continue
      printf '  %s:\n' "$svc"
      printf '    container_name: !reset null\n'
      case "$svc" in
        frontend-proxy)
          printf '    ports: !override\n'
          printf '      - "127.0.0.1:%s:$${ENVOY_PORT}"\n' "$ENVOY_HOST_PORT"
          printf '      - "127.0.0.1:%s:$${ENVOY_ADMIN_PORT}"\n' "$ENVOY_ADMIN_HOST_PORT"
          ;;
        prometheus)
          printf '    ports: !override\n'
          printf '      - "127.0.0.1:%s:$${PROMETHEUS_PORT}"\n' "$PROMETHEUS_HOST_PORT"
          ;;
        kafka)
          printf '    ports: !reset []\n'
          printf '    healthcheck:\n'
          printf '      retries: 30\n'
          ;;
        *)
          printf '    ports: !reset []\n'
          ;;
      esac
    done
  }
  log_pid=""
  cleanup() {
    rc=$?
    trap '' INT TERM EXIT
    if [ -n "$log_pid" ]; then
      kill "$log_pid" 2>/dev/null || true
      wait "$log_pid" 2>/dev/null || true
    fi
    gen_override | docker compose -p "$SAFE_PROJECT" $ENV_ARGS $FILES -f - down --timeout 1 --remove-orphans --volumes >/dev/null 2>&1 || true
    docker network rm "$NET_NAME" >/dev/null 2>&1 || true
    exit "$rc"
  }
  trap 'exit 130' INT
  trap 'exit 143' TERM
  trap cleanup EXIT
  echo "Starting Compose project $SAFE_PROJECT ($COMPOSE_LAYER_FILES) on 127.0.0.1:$ENVOY_HOST_PORT"
  gen_override | docker compose -p "$SAFE_PROJECT" $ENV_ARGS $FILES -f - up --detach --remove-orphans
  docker compose -p "$SAFE_PROJECT" $ENV_ARGS $FILES logs -f --tail=50 &
  log_pid=$!
  wait "$log_pid" || true

x-common-links: &common_links
  webstore: "{{ origin }}/"
  loadgen: "{{ origin }}/loadgen/"
  feature-flags: "{{ origin }}/feature/"
  telemetry-docs: "{{ origin }}/telemetry/"
  envoy-admin: "http://127.0.0.1:{{ ports.admin }}/"

x-o11y-links: &o11y_links
  <<: *common_links
  jaeger: "{{ origin }}/jaeger/ui/"
  grafana: "{{ origin }}/grafana/"
  opamp: "{{ origin }}/opamp/"
  prometheus: "http://127.0.0.1:{{ ports.prometheus }}/"

x-core-verify: &core_verify
  home:
    description: "Astronomy Shop webstore SSR page via Envoy"
    http: "{{ origin }}/"
    status: 200
    bodyContains: ["Otel Demo - Home"]
    timeout: 60s
  products-api:
    description: "Catalog API end-to-end via frontend -> product-catalog -> astronomy-db"
    http: "{{ origin }}/api/products"
    status: 200
    bodyContains: ["OLJCESPC7Z", "National Park Foundation Explorascope"]
    timeout: 60s
  currencies-api:
    description: "Currency API end-to-end via frontend -> currency"
    http: "{{ origin }}/api/currency"
    status: 200
    bodyContains: ["USD"]
    timeout: 60s
  telemetry-docs:
    description: "Weaver-generated telemetry docs served via Envoy"
    http: "{{ origin }}/telemetry/"
    status: 200
    bodyContains: ["Telemetry"]
    timeout: 60s
  loadgen:
    description: "Locust load generator UI served via Envoy"
    http: "{{ origin }}/loadgen/"
    status: 200
    bodyContains: ["Locust"]
    timeout: 60s

x-o11y-verify: &o11y_verify
  <<: *core_verify
  prometheus:
    description: "Prometheus readiness endpoint on loopback"
    http: "http://127.0.0.1:{{ ports.prometheus }}/-/ready"
    status: 200
    bodyContains: ["Prometheus Server is Ready"]
    timeout: 60s
  jaeger:
    description: "Jaeger UI served via Envoy"
    http: "{{ origin }}/jaeger/ui/"
    status: 200
    bodyContains: ["Jaeger"]
    timeout: 60s
  grafana:
    description: "Grafana API health served via Envoy"
    http: "{{ origin }}/grafana/api/health"
    status: 200
    json:
      database: "ok"
    timeout: 60s

x-route: &demo_route
  mode: direct
  host: 127.0.0.1
  portVar: ENVOY_HOST_PORT
  hostVar: ENVOY_BIND_HOST

x-ready: &demo_ready
  http: "{{ origin }}/"
  status: 200
  bodyContains: ["Otel Demo - Home"]
  interval: 2s
  timeout: 300s

services:
  demo:
    environments:
      full:
        command: *compose_launcher
        route: *demo_route
        ports: [admin, prometheus]
        secrets: *common_secrets
        stopSignal: SIGTERM
        stopTimeout: 60s
        env:
          COMPOSE_PROJECT_NAME: "{{ project }}_{{ worktree.dbSlug }}_{{ run.id }}"
          COMPOSE_LAYER_FILES: "compose.yaml compose.full.yaml compose.observability.yaml compose.extras.yaml"
          ENVOY_ADMIN_HOST_PORT: "{{ ports.admin }}"
          PROMETHEUS_HOST_PORT: "{{ ports.prometheus }}"
          PUBLIC_OTEL_EXPORTER_OTLP_TRACES_ENDPOINT: "{{ origin }}/otlp-http/v1/traces"
          PUBLIC_OTEL_EXPORTER_OTLP_LOGS_ENDPOINT: "{{ origin }}/otlp-http/v1/logs"
        ready: *demo_ready
        verify: *o11y_verify
        links: *o11y_links
      minimal:
        command: *compose_launcher
        route: *demo_route
        ports: [admin, prometheus]
        secrets: *common_secrets
        stopSignal: SIGTERM
        stopTimeout: 60s
        env:
          COMPOSE_PROJECT_NAME: "{{ project }}_{{ worktree.dbSlug }}_{{ run.id }}"
          COMPOSE_LAYER_FILES: "compose.yaml compose.observability.yaml compose.extras.yaml"
          ENVOY_ADMIN_HOST_PORT: "{{ ports.admin }}"
          PROMETHEUS_HOST_PORT: "{{ ports.prometheus }}"
          PUBLIC_OTEL_EXPORTER_OTLP_TRACES_ENDPOINT: "{{ origin }}/otlp-http/v1/traces"
          PUBLIC_OTEL_EXPORTER_OTLP_LOGS_ENDPOINT: "{{ origin }}/otlp-http/v1/logs"
        ready: *demo_ready
        verify: *o11y_verify
        links: *o11y_links
      no-o11y:
        command: *compose_launcher
        route: *demo_route
        ports: [admin]
        secrets: *common_secrets
        stopSignal: SIGTERM
        stopTimeout: 60s
        env:
          COMPOSE_PROJECT_NAME: "{{ project }}_{{ worktree.dbSlug }}_{{ run.id }}"
          COMPOSE_LAYER_FILES: "compose.yaml compose.full.yaml compose.extras.yaml"
          ENVOY_ADMIN_HOST_PORT: "{{ ports.admin }}"
          PUBLIC_OTEL_EXPORTER_OTLP_TRACES_ENDPOINT: "{{ origin }}/otlp-http/v1/traces"
          PUBLIC_OTEL_EXPORTER_OTLP_LOGS_ENDPOINT: "{{ origin }}/otlp-http/v1/logs"
        ready: *demo_ready
        verify: *core_verify
        links: *common_links
      minimal-no-o11y:
        command: *compose_launcher
        route: *demo_route
        ports: [admin]
        secrets: *common_secrets
        stopSignal: SIGTERM
        stopTimeout: 60s
        env:
          COMPOSE_PROJECT_NAME: "{{ project }}_{{ worktree.dbSlug }}_{{ run.id }}"
          COMPOSE_LAYER_FILES: "compose.yaml compose.extras.yaml"
          ENVOY_ADMIN_HOST_PORT: "{{ ports.admin }}"
          PUBLIC_OTEL_EXPORTER_OTLP_TRACES_ENDPOINT: "{{ origin }}/otlp-http/v1/traces"
          PUBLIC_OTEL_EXPORTER_OTLP_LOGS_ENDPOINT: "{{ origin }}/otlp-http/v1/logs"
        ready: *demo_ready
        verify: *core_verify
        links: *common_links
      agentic:
        confirm: true
        command: *compose_launcher
        route: *demo_route
        ports: [admin, prometheus]
        secrets: *common_secrets
        stopSignal: SIGTERM
        stopTimeout: 60s
        env:
          COMPOSE_PROJECT_NAME: "{{ project }}_{{ worktree.dbSlug }}_{{ run.id }}"
          COMPOSE_LAYER_FILES: "compose.yaml compose.full.yaml compose.observability.yaml compose.agent.yaml compose.extras.yaml"
          ENVOY_ADMIN_HOST_PORT: "{{ ports.admin }}"
          PROMETHEUS_HOST_PORT: "{{ ports.prometheus }}"
          PUBLIC_OTEL_EXPORTER_OTLP_TRACES_ENDPOINT: "{{ origin }}/otlp-http/v1/traces"
          PUBLIC_OTEL_EXPORTER_OTLP_LOGS_ENDPOINT: "{{ origin }}/otlp-http/v1/logs"
        ready: *demo_ready
        verify:
          <<: *o11y_verify
          chatbot:
            description: "Agentic chatbot UI served via Envoy"
            http: "{{ origin }}/chatbot/"
            status: 200
            timeout: 60s
        links:
          <<: *o11y_links
          chatbot: "{{ origin }}/chatbot/"
      profiling:
        confirm: true
        command: *compose_launcher
        route: *demo_route
        ports: [admin, prometheus]
        secrets: *common_secrets
        stopSignal: SIGTERM
        stopTimeout: 60s
        env:
          COMPOSE_PROJECT_NAME: "{{ project }}_{{ worktree.dbSlug }}_{{ run.id }}"
          COMPOSE_LAYER_FILES: "compose.yaml compose.full.yaml compose.observability.yaml compose.profiling.yaml compose.extras.yaml"
          ENVOY_ADMIN_HOST_PORT: "{{ ports.admin }}"
          PROMETHEUS_HOST_PORT: "{{ ports.prometheus }}"
          PUBLIC_OTEL_EXPORTER_OTLP_TRACES_ENDPOINT: "{{ origin }}/otlp-http/v1/traces"
          PUBLIC_OTEL_EXPORTER_OTLP_LOGS_ENDPOINT: "{{ origin }}/otlp-http/v1/logs"
        ready: *demo_ready
        verify:
          <<: *o11y_verify
          profiles:
            description: "Firepit continuous profiling UI served via Envoy"
            http: "{{ origin }}/profiles/"
            status: 200
            timeout: 60s
        links:
          <<: *o11y_links
          profiles: "{{ origin }}/profiles/"
```
