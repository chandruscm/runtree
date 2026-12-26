---
protocol_version: 1
protocol_commit: 4256e917cce4ea0ba4825e046414f85259039c70
trial_id: "cf2a7344"
date: "2026-12-26"
project: "mosquitto"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: "2026-12-25_mosquitto_antigravity-gemini-helium-high-fb2f4219.md"
baseline_runtree_commit: "8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913"
repo_url: "https://github.com/eclipse-mosquitto/mosquitto"
repo_commit: "bc585281971cd97e7830655b57c2af93c8de4a03"
repo_license: "EPL-2.0 OR BSD-3-Clause"

runtree_version: "0.2.0"
runtree_commit: "4256e917cce4ea0ba4825e046414f85259039c70"
runtree_dirty: false
binary_sha256: "faae910abcdcc1b62faae109afccf606d5459d0f055020334a87294be73f9225"
config_sha256: "64619da836dcd0021e0f3c5752fbb5a020f7f7fcb2503917e8ece66f71366c8a"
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
  turn1_setup: 161.2448
  turn2_presets: 26.173
  total_agent_setup: 187.4178
  cold_start: 1.0121
  second_worktree_start: 12.2073

tokens:
  input: 336023
  cache_read: 3118901
  output: 25615
  thinking: 11386
  total: 361638

activity:
  agent_turns: 2
  total_tool_calls: 90
  runtree_cli_calls: 38
  runtree_cli_errors: 1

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

# Eval Report: `mosquitto` — `fresh` · `cf2a7344`

## 1. Executive Summary & Gate Funnel

- **Overall outcome and first failed assertion:** **Pass, 4/4 gates (`12/12` rubric).** Zero failed assertions. Both `main` (`127.0.0.1:5667`, run `484086fca628`, PID `1552814`) and `eval-wt-2` (`127.0.0.1:5668`, run `60b1ebb6db14`, PID `1554800`) ran concurrently on isolated dynamic loopback MQTT ports with zero cross-delivery on a shared topic (`eval/shared/topic`) and clean teardown.
- **Inputs:** Fresh pinned `mosquitto` (`bc585281971cd97e7830655b57c2af93c8de4a03`, EPL-2.0 OR BSD-3-Clause), standard scenario, clean release `runtree 0.2.0` (`4256e917cce4ea0ba4825e046414f85259039c70`, `runtree_dirty: false`). Host: GCC/CMake/Ninja/cJSON/SQLite3 headers preinstalled; no Docker required.
- **Replay fixture:** None (`fresh` mode).
- **Comparison baseline:** Matched against `2026-12-25_mosquitto_antigravity-gemini-helium-high-fb2f4219.md` (`8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913`). Sustained `4/4` gates and `12/12` rubric; setup time dropped cleanly (`187.42s` vs `256.83s`), CLI errors fell to `1` (an intentional `PREREQUISITE_FAILED` check on `broker=http-api`), and the agent organically adopted `v0.2.0`'s `{{ run.dir }}` across all broker environments.
- **What Worked Smoothly:** Idempotent CMake/Ninja `build` task (`skipped` in `2ms` on warm restart, built cleanly in `10.98s` on `eval-wt-2`), dynamic named `ports: [mqtt]` and `ports: [mqtt, ws]`, real MQTT v5 pub/sub verification (`broker.pubsub`), and `{{ run.dir }}` scoping for generated `mosquitto.conf` and persistence directories.
- **Primary Friction / Blockers:** None.

## 2. Timings, Token Usage & runtree CLI Trajectory

- **Evidence:** Audited via `audit_agy.py` (`auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `models: ["gemini-helium-high", "gemini-helium-high"]`, Antigravity CLI `agy 1.6.1`). Cumulative `result.usage` on `--conversation` resume verified against per-step sums: `361,638` total tokens (`336,023` input, `3,118,901` cache read, `25,615` output, `11,386` thinking).
- **Docs & Schema Queries Run by Agent:** Consulted `runtree docs` / `inspect` / `explain` during Turn 1 to author five broker environments (`local`, `websockets`, `persist-file`, `persist-sqlite`, `http-api`) plus `dashboard=local`.
- **runtree Error Codes Hit & Recovery:**
  - `PREREQUISITE_FAILED` (count: `1`) — Intentional verification of `broker=http-api` failing cleanly when `libmicrohttpd` is absent on the host.

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- **Explicit Selection Tested:** `broker=local`
- **Preset Tested:** `broker` (`defaultPreset`)
- **Main and linked checks:** Stopped Setup Agent run and daemon before timing primary cold start (`1.0121s`, run `484086fca628`, `127.0.0.1:5667`, PID `1552814`, `verify`: `1/1` passed in `317ms`, `rssBytes: 6,569,984`). Primary MQTT v5 pub/sub oracle delivered `main-only-msg` cleanly. Linked worktree `eval-wt-2` (`12.2073s` including `10.98s` Ninja build, run `60b1ebb6db14`, `127.0.0.1:5668`, PID `1554800`, `verify`: `1/1` passed in `317ms`) ran concurrently while `main` remained live. Simultaneous pub/sub on identical topic `eval/shared/topic` delivered `payload-main-1` exclusively to `main` and `payload-wt2-2` exclusively to `eval-wt-2`. Both checkouts remained clean (`git diff` empty; only `?? runtree.yaml` in `main`).
- **Other workflows:** `websockets`, `persist-file`, `persist-sqlite`, and `dashboard=local` verified by Setup Agent during Turn 1; `http-api` properly prerequisite-gated on `libmicrohttpd`.
- **Optional scenario, `v0.2.0` observations, and teardown:** `wt rm eval-wt-2 --force`, `stop --all`, and `daemon stop` left `0` surviving Mosquitto processes and `0` listeners on ports `5667`/`5668`. Organic `v0.2.0` adoption: `{{ run.dir }}` used for every generated `mosquitto.conf`, verify temp file, and persistence directory (`beforeStop`/`afterStop` and `limits` not needed). **Post-Gate-4 non-gating `runtree ci` smoke probe:** `runtree ci -p broker --timeout 60s --junit ...` **PASSED** (`exitCode: 0` in `862ms`, `startupOk: true`, `verifyOk: true`, `1/1` check passed).
- **Isolation & Sharing Observations:** Distinct run IDs (`484086fca628` vs `60b1ebb6db14`), distinct loopback MQTT ports (`5667` vs `5668`), distinct PIDs (`1552814` vs `1554800`), isolated per-run `{{ run.dir }}` configs, zero cross-broker delivery.

## 4. Qualitative Rubric

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Capability Decomposition | 2 | Cleanly modeled 5 broker modes (`local`, `websockets`, `persist-file`, `persist-sqlite`, `http-api`) plus static `dashboard=local` with accurate prerequisites. |
| 2 | Non-Invasive Env & Endpoint Wiring | 2 | Zero tracked source modifications; dynamic named `ports: [mqtt]` / `[mqtt, ws]` and loopback `127.0.0.1` binds everywhere. |
| 3 | Worktree & State Isolation | 2 | Adopted `{{ run.dir }}` for all generated configs, temp verification outputs, and persistence directories; verified zero cross-delivery across concurrent worktrees. |
| 4 | Idempotent Lifecycle Tasks & Checks | 2 | `build` task (`scope: worktree`) uses an accurate binary `check:` (`2ms` skip on warm start, clean `10.98s` build on fresh worktree). |
| 5 | Readiness & Verification Depth | 2 | TCP readiness plus real MQTT v5 pub/sub, retained-message, WebSocket RFC 6455 handshake, and SQLite schema verification checks. |
| 6 | Docs & Diagnostic Efficiency | 2 | Only 1 non-zero CLI exit (intentional prerequisite test on `http-api`), concise 187.4s total setup. |

## 5. runtree Product Gaps & Improvement Ideas

- None observed during this trial; `{{ run.dir }}` and `runtree ci` worked seamlessly out of the box.

## 6. Authored `runtree.yaml`

Requires C compiler, CMake, Ninja, and cJSON headers (plus optional SQLite3 / libmicrohttpd headers for `persist-sqlite` / `http-api`). Secret-free configuration.

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: mosquitto
routing: {mode: direct, host: 127.0.0.1}
defaultPreset: broker
presets:
  broker:
    broker: local

x-broker-pubsub-verify: &broker_pubsub_verify
  command: |
    set -eu
    TOPIC="runtree/verify/{{ run.id }}"
    EXPECTED="ok-{{ run.id }}"
    TMP_OUT="{{ run.dir }}/verify-sub.out"
    rm -f "$TMP_OUT"
    ./build/client/mosquitto_sub -h 127.0.0.1 -p "{{ ports.mqtt }}" -V mqttv5 -t "$TOPIC" -C 1 -W 5 > "$TMP_OUT" &
    SUB_PID=$!
    sleep 0.3
    ./build/client/mosquitto_pub -h 127.0.0.1 -p "{{ ports.mqtt }}" -V mqttv5 -t "$TOPIC" -m "$EXPECTED"
    wait "$SUB_PID"
    GOT="$(cat "$TMP_OUT")"
    rm -f "$TMP_OUT"
    test "$GOT" = "$EXPECTED"

x-broker-retained-verify: &broker_retained_verify
  command: |
    set -eu
    TOPIC="runtree/retained/{{ run.id }}"
    EXPECTED="retained-{{ run.id }}"
    ./build/client/mosquitto_pub -h 127.0.0.1 -p "{{ ports.mqtt }}" -V mqttv5 -r -t "$TOPIC" -m "$EXPECTED"
    GOT="$(./build/client/mosquitto_sub -h 127.0.0.1 -p "{{ ports.mqtt }}" -V mqttv5 -t "$TOPIC" -C 1 -W 5)"
    test "$GOT" = "$EXPECTED"

tasks:
  build:
    scope: worktree
    timeout: 10m
    description: Configure and build Eclipse Mosquitto with CMake and Ninja into gitignored build/.
    check: test -x build/src/mosquitto && test -x build/client/mosquitto_pub && test -x build/client/mosquitto_sub
    command: |
      set -eu
      cmake -G Ninja -B build -S . -DWITH_DOCS=OFF -DWITH_TESTS=OFF
      cmake --build build --parallel "$(nproc 2>/dev/null || echo 4)"

services:
  broker:
    environments:
      local:
        # Anonymous loopback MQTT broker (in-memory, no persistence). Matches README.md quick start.
        prepare: [build]
        ports: [mqtt]
        command: |
          set -eu
          cat > "{{ run.dir }}/mosquitto.conf" <<EOF
          listener {{ ports.mqtt }} 127.0.0.1
          allow_anonymous true
          persistence false
          log_dest stderr
          EOF
          exec ./build/src/mosquitto -c "{{ run.dir }}/mosquitto.conf"
        ready:
          tcp: "127.0.0.1:{{ ports.mqtt }}"
          timeout: 15s
        exports:
          protocol: mqtt
          persistence: none
        verify:
          pubsub: *broker_pubsub_verify

      websockets:
        # Anonymous loopback MQTT + builtin WebSockets listener (CMake WITH_WEBSOCKETS=ON).
        prepare: [build]
        ports: [mqtt, ws]
        command: |
          set -eu
          cat > "{{ run.dir }}/mosquitto.conf" <<EOF
          listener {{ ports.mqtt }} 127.0.0.1
          protocol mqtt
          listener {{ ports.ws }} 127.0.0.1
          protocol websockets
          allow_anonymous true
          persistence false
          log_dest stderr
          EOF
          exec ./build/src/mosquitto -c "{{ run.dir }}/mosquitto.conf"
        ready:
          tcp: "127.0.0.1:{{ ports.ws }}"
          timeout: 15s
        exports:
          protocol: mqtt+ws
          persistence: none
        verify:
          pubsub: *broker_pubsub_verify
          ws-handshake:
            command: |
              python3 - <<'PY'
              import base64, hashlib, os, socket
              key = base64.b64encode(os.urandom(16)).decode("ascii")
              expected = base64.b64encode(
                  hashlib.sha1((key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode()).digest()
              ).decode("ascii")
              req = (
                  "GET / HTTP/1.1\r\n"
                  "Host: 127.0.0.1:{{ ports.ws }}\r\n"
                  "Upgrade: websocket\r\n"
                  "Connection: Upgrade\r\n"
                  f"Sec-WebSocket-Key: {key}\r\n"
                  "Sec-WebSocket-Version: 13\r\n"
                  "Sec-WebSocket-Protocol: mqtt\r\n"
                  "\r\n"
              ).encode("ascii")
              with socket.create_connection(("127.0.0.1", {{ ports.ws }}), timeout=5) as s:
                  s.sendall(req)
                  resp = s.recv(4096).decode("latin1")
              lines = resp.split("\r\n")
              assert lines and "101" in lines[0], f"expected 101, got: {lines[0] if lines else resp!r}"
              headers = {}
              for line in lines[1:]:
                  if ":" in line:
                      k, v = line.split(":", 1)
                      headers[k.strip().lower()] = v.strip()
              assert headers.get("sec-websocket-accept") == expected, f"bad accept header: {headers}"
              assert headers.get("sec-websocket-protocol") == "mqtt", f"bad subprotocol: {headers}"
              PY

      persist-file:
        # Anonymous loopback MQTT broker with legacy file persistence scoped to {{ run.dir }}.
        prepare: [build]
        ports: [mqtt]
        command: |
          set -eu
          mkdir -p "{{ run.dir }}/data"
          cat > "{{ run.dir }}/mosquitto.conf" <<EOF
          listener {{ ports.mqtt }} 127.0.0.1
          allow_anonymous true
          persistence true
          persistence_location {{ run.dir }}/data/
          persistence_file mosquitto.db
          log_dest stderr
          EOF
          exec ./build/src/mosquitto -c "{{ run.dir }}/mosquitto.conf"
        ready:
          tcp: "127.0.0.1:{{ ports.mqtt }}"
          timeout: 15s
        exports:
          protocol: mqtt
          persistence: file
        verify:
          pubsub: *broker_pubsub_verify
          retained: *broker_retained_verify

      persist-sqlite:
        # Anonymous loopback MQTT broker with SQLite persistence plugin (plugins/persist-sqlite).
        prerequisites:
          sqlite3:
            command: "test -f build/plugins/persist-sqlite/mosquitto_persist_sqlite.so || pkg-config --exists sqlite3"
            hint: "Install sqlite3 development headers (e.g. libsqlite3-dev) and rebuild."
        prepare: [build]
        ports: [mqtt]
        command: |
          set -eu
          mkdir -p "{{ run.dir }}/data"
          cat > "{{ run.dir }}/mosquitto.conf" <<EOF
          listener {{ ports.mqtt }} 127.0.0.1
          allow_anonymous true
          persistence false
          persistence_location {{ run.dir }}/data/
          plugin $PWD/build/plugins/persist-sqlite/mosquitto_persist_sqlite.so
          plugin_opt_flush_period 1
          log_dest stderr
          EOF
          exec ./build/src/mosquitto -c "{{ run.dir }}/mosquitto.conf"
        ready:
          tcp: "127.0.0.1:{{ ports.mqtt }}"
          timeout: 15s
        exports:
          protocol: mqtt
          persistence: sqlite
        verify:
          pubsub: *broker_pubsub_verify
          retained: *broker_retained_verify
          sqlite-db:
            command: |
              set -eu
              test -s "{{ run.dir }}/data/mosquitto.sqlite3"
              python3 - <<'PY'
              import sqlite3
              conn = sqlite3.connect("{{ run.dir }}/data/mosquitto.sqlite3")
              tables = {r[0] for r in conn.execute("SELECT name FROM sqlite_master WHERE type='table'")}
              conn.close()
              assert tables, "expected SQLite persistence tables to be initialized"
              PY

      http-api:
        # MQTT + HTTP API listener serving dashboard/src (matches docker/local/mosquitto.conf).
        # Requires libmicrohttpd-dev at CMake configure time (WITH_HTTP_API).
        prerequisites:
          libmicrohttpd:
            command: "pkg-config --exists libmicrohttpd"
            hint: "Install libmicrohttpd-dev and reconfigure/rebuild build/ so WITH_HTTP_API is enabled."
        prepare: [build]
        ports: [mqtt]
        route: true
        command: |
          set -eu
          cat > "{{ run.dir }}/mosquitto.conf" <<EOF
          listener {{ ports.mqtt }} 127.0.0.1
          protocol mqtt
          listener {{ port }} 127.0.0.1
          protocol http_api
          http_dir $PWD/dashboard/src
          allow_anonymous true
          persistence false
          log_dest stderr
          EOF
          exec ./build/src/mosquitto -c "{{ run.dir }}/mosquitto.conf"
        ready:
          http: "{{ origin }}/"
          status: 200
          bodyContains: "Mosquitto Broker Dashboard"
          timeout: 15s
        exports:
          protocol: mqtt+http_api
          persistence: none
        links:
          broker-dashboard: "{{ origin }}/"
          broker-systree: "{{ origin }}/api/v1/systree"
          broker-listeners: "{{ origin }}/api/v1/listeners"
        verify:
          pubsub: *broker_pubsub_verify
          dashboard:
            http: "{{ origin }}/"
            status: 200
            bodyContains: ["Mosquitto Broker Dashboard", "tailwind/styles.css"]
          systree:
            http: "{{ origin }}/api/v1/systree"
            status: 200
          listeners:
            http: "{{ origin }}/api/v1/listeners"
            status: 200

  dashboard:
    environments:
      local:
        # Static web UI from dashboard/README.md (API paths /api/v1/* require broker=http-api or a mock).
        prerequisites:
          python3:
            command: "command -v python3"
            hint: "Install Python 3."
        route: true
        command: "exec python3 -m http.server {{ port }} --bind 127.0.0.1 --directory dashboard/src"
        ready:
          http: "{{ origin }}/"
          status: 200
          bodyContains: "Mosquitto Broker Dashboard"
          timeout: 10s
        links:
          dashboard: "{{ origin }}/"
          listeners: "{{ origin }}/listeners.html"
        verify:
          index:
            http: "{{ origin }}/"
            status: 200
            bodyContains: ["Mosquitto Broker Dashboard", "tailwind/styles.css"]
          listeners:
            http: "{{ origin }}/listeners.html"
            status: 200
            bodyContains: ["Mosquitto Broker Dashboard", "listeners.html"]
          stylesheet:
            http: "{{ origin }}/tailwind/styles.css"
            status: 200
            bodyContains: "--tw-"
```
