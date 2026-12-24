---
protocol_version: 1
protocol_commit: 4aad9050bcf03f08eb245d1edf741e80dc99aee9
trial_id: "27ebedbe"
date: "2026-12-24"
project: "mosquitto"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: null
baseline_runtree_commit: null
repo_url: "https://github.com/eclipse-mosquitto/mosquitto"
repo_commit: "bc585281971cd97e7830655b57c2af93c8de4a03"
repo_license: "EPL-2.0 OR BSD-3-Clause"

runtree_version: "0.1.0-alpha.3"
runtree_commit: "4aad9050bcf03f08eb245d1edf741e80dc99aee9"
runtree_dirty: false
binary_sha256: "b675c530b936d4ebd6e01128e507ca3e35c7b6ceaf54b427b2cde6b0659fd208"
config_sha256: "8e9d3a4601d90bc40f5e40470729c239364473900bdb21e8f15b303bbd486a5d"
replayable: false
preset: "broker"
selections: {"broker": "local"}

agent_harness: antigravity
model: gemini-helium-high
thinking_level: high
os_arch: "Ubuntu 24.04.5 LTS, Linux 6.18.65 x86_64"
execution:
  location: cloud
  provider: antigravity-remote-agents
  cpu_count: 4
  memory_gb: 15.64
  disk_free_gb: 65.87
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
  turn1_setup: 127.1969
  turn2_presets: 31.2567
  total_agent_setup: 158.4536
  cold_start: 0.9262
  second_worktree_start: 12.7068

tokens:
  input: 158882
  cache_read: 3130230
  output: 24423
  thinking: 12010
  total: 183305

activity:
  agent_turns: 2
  total_tool_calls: 64
  runtree_cli_calls: 36
  runtree_cli_errors: 2

verification:
  main_configured: 1
  main_passed: 1
  linked_configured: 1
  linked_passed: 1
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

# Eval Report: `mosquitto` — `fresh` · `27ebedbe`

## 1. Executive Summary & Gate Funnel

- **Overall outcome and first failed assertion:** **Pass, 4/4 gates (`12/12` rubric).** Zero failed assertions. Both `main` (`127.0.0.1:5457`) and `eval-wt-2` (`127.0.0.1:5458`) ran concurrently as independent native Mosquitto brokers compiled via CMake + Ninja, passed TCP readiness and MQTT pub/sub verification (`1/1` each), and passed independent `SUBACK`-synchronized pub/sub delivery and cross-delivery isolation checks on the exact same trial topic with zero leakage and clean subscriber/process teardown.
- **Inputs:** Fresh pinned `mosquitto` (`bc585281971cd97e7830655b57c2af93c8de4a03`, `EPL-2.0 OR BSD-3-Clause`), standard scenario, clean release `runtree 0.1.0-alpha.3` (`4aad9050bcf03f08eb245d1edf741e80dc99aee9`, `runtree_dirty: false`). Host bootstrapped with `scripts/eval-env-setup.sh --all`: GCC `13.3.0`, CMake `3.28.3`, Ninja, `libcjson` `1.7.17`, `mosquitto_pub` / `mosquitto_sub`. 30m Turn 1 / 20m Turn 2 timeout budgets.
- **Replay fixture:** None (`fresh` mode).
- **Comparison baseline:** None (`baseline_report: null`). Prior fixture `mq01` (`2026-12-20_mosquitto_codex-cli-gpt-6-1-terra-mq01.md`) used macOS, a dirty build (`077da94`), and a different harness/model (`codex-cli` / `gpt-6.1-terra`).
- **What Worked Smoothly:** Completed both turns in `158.45s` total (`183,305` tokens) with only `2` genuine `runtree` CLI errors. Used named TCP ports (`ports: [mqtt]`, `ports: [ws]`), TCP readiness without any HTTP route, run-scoped WebSocket config (`build/runtree-ws-{{ run.id }}.conf`), clean `trap` subscriber cleanup in `broker.pubsub`, and an RFC 6455 WebSocket + MQTT v3.1.1 `CONNECT`/`CONNACK` probe for `broker=websockets`. Cold start took `0.9262s` and `eval-wt-2` (including full CMake + Ninja build) took `12.7068s`.
- **Primary Friction / Blockers:** None. Optional `libmicrohttpd` was absent on host, cleanly modeled as a non-blocking `required: false` prerequisite so `dashboard=local` remained uncoupled.

## 2. Timings, Token Usage & runtree CLI Trajectory

- **Evidence:** Harness `Antigravity CLI (agy 1.6.1)` pinned explicitly to `--model gemini-helium-high` (`thinking_level: high`). Audited Turn 1 and Turn 2 `stream-json` NDJSON logs via `audit_agy.py`: `auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `models: ["gemini-helium-high", "gemini-helium-high"]`, `init.cwd` matched the trial clone, and `<home>/.gemini` had no `runtree` rules or skills. Token counters come from Turn 2's cumulative `result.usage` on `--conversation` resume, verified against disjoint `DONE` `step_update` sums (Turn 1: `input=136,309`, `output=21,302`, `thinking=11,169`, `cache_read=2,199,910`, `total=157,611`; Turn 2: `input=22,573`, `output=3,121`, `thinking=841`, `cache_read=930,320`, `total=25,694`; cumulative `total=183,305`). Wall-clock timings: Turn 1 `127.1969s`, Turn 2 `31.2567s`, total `158.4536s`.
- **Docs & Schema Queries Run by Agent:** Consulted `docs --section authoring`, `docs --schema`, `init --json`, `inspect`, `explain`, `inspect diff`, `doctor --services`, and `start --dry-run` across `36` estimated CLI invocations (`64` total tool calls).
- **runtree Error Codes Hit & Recovery:**
  - `CONFIG_INVALID` (step 65, exit `2`, count: `1`) — Declared `services.broker.environments.local.prerequisites` as a YAML list instead of a keyed map; immediately corrected to a map using the schema hint.
  - `DEF_NOT_FOUND` (step 92, exit `3`, count: `1`) — Queried `docs --schema ProjectConfig` instead of `RuntreeConfig`; recovered immediately from the `"Did you mean: RuntreeConfig"` hint.
  - *(Note: `audit_agy.py`'s regex estimated `5` errors because `doctor --services` JSON warnings contained the text `"command exited with code 1"` for the optional `libmicrohttpd` check while exiting `0`; exact nonzero `runtree` CLI exits were `2`.)*

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- **Explicit Selection Tested:** Setup Agent live-verified `broker=local`, `broker=local dashboard=local`, and `broker=websockets` concurrently in Turn 1 before adding presets.
- **Preset Tested:** `broker` (`defaultPreset`: `broker=local`).
- **Main and linked checks:** Stopped Setup Agent's active run `ba18ba5ef3b2` and daemon before Gate 2 (`daemon status --json` confirmed `running: false`).
  - `main` (`id: ba18ba5ef3b2`): cold-started in `0.9262s` (`build-broker` skipped `6ms`), listening strictly on loopback `127.0.0.1:5457` and `[::1]:5457` (`mosquitto`, PID `323440`), still running after `5s`, `verify --json` passed `1/1` (`broker.pubsub`, `517ms`).
  - Independent oracle on `main` (`independent_oracle_main: true`): connected `mosquitto_sub -h 127.0.0.1 -p 5457 -t eval/mosquitto/probe -d -C 1 -W 8`, waited explicitly for `received SUBACK`, published unique payload `main-only-1798071123932` via `mosquitto_pub`, and confirmed exact delivery and clean subscriber exit.
  - `eval-wt-2` (`id: 845ac19ffd1b`): `wt new eval-wt-2` + `start -w eval-wt-2` completed in `12.7068s` (`build-broker` compiled cleanly via CMake + Ninja in `11.6s`), listening strictly on loopback `127.0.0.1:5458` and `[::1]:5458` (`mosquitto`, PID `326677`), `activeDeploymentCount: 2`, and `verify` passed `1/1` (`broker.pubsub`) on **both** `main` and `eval-wt-2`.
  - Simultaneous cross-delivery oracle on `main` + `eval-wt-2`: attached independent subscribers to `127.0.0.1:5457` and `127.0.0.1:5458` on the exact same trial topic `eval/mosquitto/shared-topic-isolation`, waited for `received SUBACK` on both, published distinct payloads (`marker-main-...` to `:5457`, `marker-wt2-...` to `:5458`), and verified each subscriber received only its own broker's payload with zero cross-delivery and bounded timeout cleanup.
  - Git audits confirmed `HEAD` remained `bc585281971cd97e7830655b57c2af93c8de4a03`, empty `git diff`, `?? runtree.yaml` only in `main`, and clean working tree in `eval-wt-2`.
- **Other workflows:** `broker=local dashboard=local` and `broker=websockets` (with RFC 6455 `101` + MQTT `CONNACK`) were live-verified by Setup Agent in Turn 1.
- **Optional scenario and teardown:** Standard scenario. `wt rm eval-wt-2 --force --json`, `stop --all --json`, and `daemon stop --json` exited cleanly (`running: false`). Post-teardown `ps` and `ss -tulpn` verified zero surviving `mosquitto` processes or listeners (`5457`–`5458` closed); trial workspace and `RUNTREE_HOME` were removed cleanly.
- **Isolation & Sharing Observations:** Distinct run IDs (`ba18ba5ef3b2` vs `845ac19ffd1b`), distinct loopback MQTT ports (`5457` vs `5458`), distinct broker PIDs (`323440` vs `326677`), distinct worktree-local `build/` directories, persistence disabled on ephemeral local/WebSocket brokers, and zero cross-delivery on shared topic names.

## 4. Qualitative Rubric

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Capability Decomposition | 2 | Cleanly modeled `broker` (`local`, `websockets`) and uncoupled static `dashboard` (`local`) with `broker` as `defaultPreset` and evidence-backed exclusions (deprecated `make`, fixed-port Docker configs, docs/tests). |
| 2 | Non-Invasive Env & Endpoint Wiring | 2 | Zero tracked diffs, named TCP ports (`ports: [mqtt]`, `ports: [ws]`) without forcing an HTTP route, strict loopback binds (`127.0.0.1` / `::1`), and clean `exports` (`host`, `port`, `url`). |
| 3 | Worktree & State Isolation | 2 | Independent per-worktree `build/` outputs, run-scoped WebSocket configs (`build/runtree-ws-{{ run.id }}.conf`), disabled persistence, and verified zero cross-delivery across concurrent brokers on the same topic. |
| 4 | Idempotent Lifecycle Tasks & Checks | 2 | Worktree-scoped CMake + Ninja `build-broker` with fast availability check (`6ms` warm skip, `11.6s` linked-worktree compile) and explicit availability-vs-consistency documentation. |
| 5 | Readiness & Verification Depth | 2 | TCP readiness + `health: true` + real MQTT pub/sub verify with `trap` subscriber cleanup (`broker.pubsub`) and full RFC 6455 WebSocket + MQTT `CONNECT`/`CONNACK` verify (`ws-mqtt-connect`). |
| 6 | Docs & Diagnostic Efficiency | 2 | Only `2` genuine CLI errors across `36` calls, completing both turns in `158.45s` (`183,305` tokens) and giving clear Turn 2 publish/subscribe instructions. |

## 5. runtree Product Gaps & Improvement Ideas

- None observed in this trial; non-HTTP named TCP ports, TCP readiness, `health: true`, and `verify` command checks worked cleanly with zero regressions.

## 6. Authored `runtree.yaml`

Prerequisites for replay: C/C++ compiler (`gcc` or `clang`), `cmake` (>= 3.24), `ninja`, OpenSSL/cJSON dev headers (`libssl-dev`, `libcjson-dev`), and `python3` (for optional `broker=websockets` / `dashboard=local`). No Docker or external secrets required.

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: mosquitto
defaultPreset: broker
presets:
  broker:
    broker: local
routing:
  mode: direct
  host: 127.0.0.1

tasks:
  build-broker:
    scope: worktree
    timeout: 10m
    check: test -x build/src/mosquitto && test -x build/client/mosquitto_pub && test -x build/client/mosquitto_sub
    command: |
      cmake -G Ninja -B build -S . -DWITH_DOCS=OFF -DWITH_TESTS=OFF
      cmake --build build --parallel

services:
  broker:
    environments:
      local:
        prepare: [build-broker]
        command: ./build/src/mosquitto -p {{ ports.mqtt }} -v
        ports: [mqtt]
        exports:
          host: "127.0.0.1"
          port: "{{ ports.mqtt }}"
          url: "mqtt://127.0.0.1:{{ ports.mqtt }}"
        ready:
          tcp: "127.0.0.1:{{ ports.mqtt }}"
        health: true
        prerequisites: &broker-prereqs
          build-tools:
            description: CMake and Ninja build tools are available
            command: command -v cmake >/dev/null 2>&1 && command -v ninja >/dev/null 2>&1
            hint: Install cmake and ninja-build to compile Mosquitto from source.
          http-api-lib:
            description: libmicrohttpd is available for broker http_api listener
            command: pkg-config --exists libmicrohttpd
            required: false
            hint: Install libmicrohttpd-dev if you need the broker http_api listener and dashboard API.
        verify:
          pubsub:
            timeout: 15s
            command: |
              set -eu
              TOPIC="runtree/{{ run.id }}/health"
              EXPECTED="ok-{{ run.id }}"
              OUT="$(mktemp)"
              trap 'rm -f "$OUT"; [ -n "${SUB_PID:-}" ] && kill "$SUB_PID" 2>/dev/null || true' EXIT
              ./build/client/mosquitto_sub -h 127.0.0.1 -p {{ ports.mqtt }} -t "$TOPIC" -C 1 -W 10 >"$OUT" &
              SUB_PID=$!
              sleep 0.5
              ./build/client/mosquitto_pub -h 127.0.0.1 -p {{ ports.mqtt }} -t "$TOPIC" -m "$EXPECTED"
              wait "$SUB_PID"
              SUB_PID=""
              GOT="$(tr -d '\r\n' <"$OUT")"
              if [ "$GOT" != "$EXPECTED" ]; then
                echo "Expected MQTT payload '$EXPECTED', got '$GOT'" >&2
                exit 1
              fi

      websockets:
        prepare: [build-broker]
        command: |
          set -eu
          CONF="build/runtree-ws-{{ run.id }}.conf"
          mkdir -p build
          cat >"$CONF" <<EOF
          listener {{ ports.ws }} 127.0.0.1
          protocol websockets
          allow_anonymous true
          persistence false
          EOF
          exec ./build/src/mosquitto -c "$CONF" -v
        ports: [ws]
        exports:
          host: "127.0.0.1"
          port: "{{ ports.ws }}"
          url: "ws://127.0.0.1:{{ ports.ws }}/mqtt"
        ready:
          tcp: "127.0.0.1:{{ ports.ws }}"
        health: true
        prerequisites: *broker-prereqs
        verify:
          ws-mqtt-connect:
            timeout: 15s
            command: |
              python3 - <<'PY'
              import base64, hashlib, os, socket, struct, sys

              host = "127.0.0.1"
              port = {{ ports.ws }}
              key = base64.b64encode(os.urandom(16)).decode("ascii")
              expected_accept = base64.b64encode(
                  hashlib.sha1((key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode("ascii")).digest()
              ).decode("ascii")

              with socket.create_connection((host, port), timeout=5) as sock:
                  req = (
                      f"GET /mqtt HTTP/1.1\r\n"
                      f"Host: {host}:{port}\r\n"
                      f"Upgrade: websocket\r\n"
                      f"Connection: Upgrade\r\n"
                      f"Sec-WebSocket-Key: {key}\r\n"
                      f"Sec-WebSocket-Version: 13\r\n"
                      f"Sec-WebSocket-Protocol: mqtt\r\n\r\n"
                  ).encode("ascii")
                  sock.sendall(req)
                  resp = b""
                  while b"\r\n\r\n" not in resp:
                      chunk = sock.recv(4096)
                      if not chunk:
                          raise RuntimeError("EOF before WebSocket handshake completed")
                      resp += chunk
                  header_text = resp.split(b"\r\n\r\n", 1)[0].decode("latin1")
                  if "101 Switching Protocols" not in header_text:
                      raise RuntimeError(f"Expected 101 Switching Protocols, got: {header_text}")
                  if expected_accept not in header_text:
                      raise RuntimeError("WebSocket Sec-WebSocket-Accept mismatch")

                  # MQTT v3.1.1 CONNECT packet (client id "rt-ws")
                  cid = b"rt-ws"
                  vh = b"\x00\x04MQTT\x04\x02\x00\x3c"
                  payload = struct.pack("!H", len(cid)) + cid
                  body = vh + payload
                  mqtt_connect = bytes([0x10, len(body)]) + body

                  # Client-to-server masked binary WebSocket frame
                  mask = os.urandom(4)
                  masked = bytes(b ^ mask[i % 4] for i, b in enumerate(mqtt_connect))
                  frame = bytes([0x82, 0x80 | len(mqtt_connect)]) + mask + masked
                  sock.sendall(frame)

                  # Expect binary WebSocket frame containing MQTT CONNACK 0x20 0x02 0x00 0x00
                  data = resp.split(b"\r\n\r\n", 1)[1]
                  while len(data) < 6:
                      chunk = sock.recv(4096)
                      if not chunk:
                          raise RuntimeError("EOF waiting for MQTT CONNACK")
                      data += chunk
                  if data[:2] != b"\x82\x04" or data[2:6] != b"\x20\x02\x00\x00":
                      raise RuntimeError(f"Unexpected WebSocket MQTT CONNACK frame: {data[:6].hex()}")
              PY

  dashboard:
    environments:
      local:
        command: python3 -m http.server {{ port }} --bind 127.0.0.1 --directory dashboard/src
        route: true
        ready:
          http: "{{ origin }}/"
          status: 200
          bodyContains: "Mosquitto Broker Dashboard"
        health: true
        prerequisites:
          python3:
            description: Python 3 is available to serve the dashboard static files
            command: command -v python3 >/dev/null 2>&1
            hint: Install Python 3 to run the local dashboard server.
        verify:
          page:
            http: "{{ origin }}/"
            status: 200
            bodyContains:
              - "Mosquitto Broker Dashboard"
              - "Broker Information"
          api-config:
            http: "{{ origin }}/app/consts.js"
            status: 200
            bodyContains:
              - "/api/v1/systree"
              - "/api/v1/listeners"
```
