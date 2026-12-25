---
protocol_version: 1
protocol_commit: 8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913
trial_id: "fb2f4219"
date: "2026-12-25"
project: "mosquitto"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: "2026-12-24_mosquitto_antigravity-gemini-helium-high-27ebedbe.md"
baseline_runtree_commit: "4aad9050bcf03f08eb245d1edf741e80dc99aee9"
repo_url: "https://github.com/eclipse-mosquitto/mosquitto"
repo_commit: "bc585281971cd97e7830655b57c2af93c8de4a03"
repo_license: "EPL-2.0 OR BSD-3-Clause"

runtree_version: "0.1.0-alpha.3"
runtree_commit: "8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913"
runtree_dirty: false
binary_sha256: "23bd84262b3a534d96774a1ea82989e5a274e77b3879dfbd585e1263cd89291e"
config_sha256: "8d4be8c15f509ef98d1132704ee321292869929ba870a7be92c460adaead9b49"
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
  disk_free_gb: 41.0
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
  turn1_setup: 183.0048
  turn2_presets: 23.974
  total_agent_setup: 206.9788
  cold_start: 1.038
  second_worktree_start: 13.271

tokens:
  input: 158036
  cache_read: 3178891
  output: 26625
  thinking: 12133
  total: 184661

activity:
  agent_turns: 2
  total_tool_calls: 87
  runtree_cli_calls: 68
  runtree_cli_errors: 3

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

# Eval Report: `mosquitto` — `fresh` · `fb2f4219`

## 1. Executive Summary & Gate Funnel

- **Overall outcome and first failed assertion:** **Pass, 4/4 gates (`12/12` rubric).** Zero failed assertions. Both `main` (`127.0.0.1:5741`, run `582a106f47bf`) and `eval-wt-2` (`127.0.0.1:5742`, run `866037c59126`) ran concurrently on named non-HTTP TCP MQTT ports with `SUBACK`-verified pub/sub delivery and zero cross-delivery when subscribing both brokers to the identical topic `eval/r3/shared-topic`.
- **Inputs:** Fresh pinned `mosquitto` (`bc585281971cd97e7830655b57c2af93c8de4a03`, EPL-2.0 OR BSD-3-Clause), standard scenario, clean release `runtree 0.1.0-alpha.3` (`8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913`, `runtree_dirty: false`). Host environment: CMake `3.28.3`, Ninja, GCC `13.3.0`, `libcjson`, OpenSSL, SQLite3.
- **Replay fixture:** None (`fresh` mode).
- **Comparison baseline:** Matched against `2026-12-24_mosquitto_antigravity-gemini-helium-high-27ebedbe.md` (`4aad9050bcf03f08eb245d1edf741e80dc99aee9`, same pinned SHA, host class, harness, model, thinking level, `broker` preset). Sustained `4/4` gates and `12/12` rubric with nearly identical token footprint (`183,305` -> `184,661`) and `1.038s` cold start (`13.271s` second worktree build+start), while expanding coverage to `broker=websockets` (RFC 6455 + MQTT 3.1.1 CONNACK verify), `broker=sqlite`, `broker=dynsec` (`secrets: [MOSQUITTO_DYNSEC_PASSWORD]`), `broker=http-api`, and `dashboard=local`.
- **What Worked Smoothly:** Built `mosquitto`, `mosquitto_pub`, `mosquitto_sub`, `mosquitto_persist_sqlite.so`, and `mosquitto_dynamic_security.so` cleanly via Ninja into gitignored `build/`, allocated non-HTTP `ports: [mqtt]` on `127.0.0.1`, cleaned up per-worktree state via `worktree.preRemove`, and verified `broker` (`defaultPreset`) live in Turn 2 (`23.97s`) with exact pub/sub instructions.
- **Primary Friction / Blockers:** None blocking. The Setup Agent hit `REQUIRED_ENV_MISSING` once (confirming `dynsec` fail-fast when `MOSQUITTO_DYNSEC_PASSWORD` is unset) and `VERIFY_FAILED` twice while refining non-default `websockets`/`dynsec` verification probes.

## 2. Timings, Token Usage & runtree CLI Trajectory

- **Evidence:** Harness `Antigravity CLI (agy 1.6.1)` pinned explicitly to `--model gemini-helium-high` (`thinking_level: high`). Audited Turn 1 and Turn 2 `stream-json` NDJSON logs via `audit_agy.py`: `auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `models: ["gemini-helium-high", "gemini-helium-high"]`, `init.cwd` matched the trial clone, and `<home>/.gemini` contained zero `runtree` rules or skills. Token counters come from Turn 2's cumulative `result.usage` on `--conversation` resume, verified against disjoint `DONE` `step_update` sums (Turn 1: `input=142,966`, `output=24,399`, `thinking=11,393`, `cache_read=2,485,112`, `total=167,365`; Turn 2: `input=15,070`, `output=2,226`, `thinking=740`, `cache_read=693,779`, `total=17,296`; cumulative `total=184,661`). Wall-clock timings: Turn 1 `183.0048s`, Turn 2 `23.974s`, total `206.9788s`.
- **Docs & Schema Queries Run by Agent:** Consulted `docs --section authoring` and related sections, `init --json`, `inspect`, `explain`, `doctor`, and `start --dry-run` across `68` estimated CLI calls (`87` total tool calls).
- **runtree Error Codes Hit & Recovery:**
  - `REQUIRED_ENV_MISSING` (count: `1`) — Expected fail-fast check on `broker=dynsec` before supplying `MOSQUITTO_DYNSEC_PASSWORD`.
  - `VERIFY_FAILED` (count: `2`) — Refined non-default `broker=websockets` / `broker=dynsec` verification commands; recovered cleanly.

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- **Explicit Selection Tested:** `broker=local` (plus `websockets`, `sqlite`, `dynsec`, and `dashboard=local` verified in Turn 1).
- **Preset Tested:** `broker` (`defaultPreset`: `broker=local`).
- **Main and linked checks:** Stopped active runs and daemon (`running: false`) before cold start. Primary cold start (`runtree start --compact --json`) returned in `1.038s` (`id: 582a106f47bf`, `127.0.0.1:5741`, PID `1004198`, `build` skipped in `2ms`, `verify: 1/1` — `broker.mqtt-roundtrip`). Concurrent `runtree wt new eval-wt-2 && runtree start -w eval-wt-2 --compact --json` completed in `13.271s` (`id: 866037c59126`, `127.0.0.1:5742`, PID `1006187`, `build` completed in `11.994s`, `verify: 1/1`). Both checkouts remained clean (`git status` showed only `?? runtree.yaml` on `main` and empty on `eval-wt-2`).
- **Other workflows:** `broker=websockets`, `broker=sqlite`, `broker=dynsec`, `broker=http-api` (requires `libmicrohttpd-dev`), and `dashboard=local` modeled cleanly.
- **Optional scenario and teardown:** `runtree wt rm eval-wt-2 --force` ran `preRemove` (`rm -rf "build/runtree/eval-wt-2"`), followed by `runtree stop --all` and `runtree daemon stop` (`running: false`). Zero surviving `mosquitto` PIDs or listeners on ports `5741`/`5742`.
- **Isolation & Sharing Observations:** Independent MQTT oracle passed on `main` alone (`SUBACK` confirmed before publishing `main-only-fb2f4219` on `eval/r3/probe`) and simultaneously on both active brokers using identical topic `eval/r3/shared-topic`: `main` (`127.0.0.1:5741`) received only `msg-for-main-fb2f4219` and `eval-wt-2` (`127.0.0.1:5742`) received only `msg-for-wt2-fb2f4219` with zero cross-delivery and bounded `-W 3` subscriber exit.

## 4. Qualitative Rubric

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Capability Decomposition | 2 | Modeled `broker` across 5 environments (`local`, `websockets`, `sqlite`, `dynsec`, `http-api`) plus static `dashboard=local`, with clear exclusions for Docker/tests/docs. |
| 2 | Non-Invasive Env & Endpoint Wiring | 2 | Used non-HTTP named `ports: [mqtt]`, generated per-run `mosquitto.conf` bound strictly to `127.0.0.1`, and declared `secrets: [MOSQUITTO_DYNSEC_PASSWORD]` with fail-fast `${VAR:?...}` validation. |
| 3 | Worktree & State Isolation | 2 | Per-worktree/per-run state under gitignored `build/runtree/{{ worktree.slug }}/{{ run.id }}`, distinct TCP ports, `worktree.preRemove` cleanup, and verified zero MQTT cross-delivery. |
| 4 | Idempotent Lifecycle Tasks & Checks | 2 | Stateless `build` check covering broker, CLI clients, and both plugin `.so` files (`2ms` skip on `main`, `11.99s` Ninja build on `eval-wt-2`). |
| 5 | Readiness & Verification Depth | 2 | TCP readiness plus live `mosquitto_sub`/`mosquitto_pub` roundtrip verify on `local`, RFC 6455 + MQTT 3.1.1 CONNACK verify on `websockets`, retained SQLite verify on `sqlite`, and anonymous-rejection verify on `dynsec`. |
| 6 | Docs & Diagnostic Efficiency | 2 | Only `3` CLI errors across `68` calls, `206.98s` total setup time, and concise `23.97s` Turn 2 handoff with live pub/sub instructions. |

## 5. runtree Product Gaps & Improvement Ideas

No blocking or material product gaps surfaced during this trial.

## 6. Authored `runtree.yaml`

Prerequisites for replay: `cmake >= 3.24`, `ninja`, C compiler (`gcc`/`cc`), `libcjson-dev`; optional `libssl-dev` (WebSockets/TLS), `libsqlite3-dev` (`broker=sqlite`), `libmicrohttpd-dev` (`broker=http-api`), and `python3` (`dashboard=local`).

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

worktree:
  preRemove:
    - rm -rf "build/runtree/{{ worktree.slug }}"

prerequisites:
  cmake:
    command: command -v cmake
    hint: Install cmake (>= 3.24).
  ninja:
    command: command -v ninja
    hint: Install ninja-build.
  c-compiler:
    command: command -v gcc || command -v cc
    hint: Install a C compiler (gcc or clang).
  libcjson:
    command: pkg-config --exists libcjson
    hint: Install libcjson-dev (required by CMakeLists.txt).
  openssl:
    command: pkg-config --exists openssl
    hint: Install libssl-dev (required when WITH_TLS=ON / builtin WebSockets).
    required: false
  sqlite3:
    command: pkg-config --exists sqlite3
    hint: Install libsqlite3-dev (required by plugins/persist-sqlite).
    required: false

tasks:
  build:
    scope: worktree
    timeout: 10m
    # Availability check only: confirms compiled broker and plugin binaries exist.
    # Re-run `runtree run build` or `cmake --build build` after editing C sources.
    check: |
      test -x build/src/mosquitto \
        && test -f build/client/mosquitto_pub \
        && test -f build/client/mosquitto_sub \
        && test -f build/plugins/persist-sqlite/mosquitto_persist_sqlite.so \
        && test -f build/plugins/dynamic-security/mosquitto_dynamic_security.so
    command: |
      set -eu
      cmake -G Ninja \
        -DCMAKE_BUILD_TYPE=Debug \
        -DWITH_DOCS=OFF \
        -DWITH_TESTS=OFF \
        -DWITH_LTO=OFF \
        -B build \
        -S .
      cmake --build build --parallel "$(nproc 2>/dev/null || echo 4)"

services:
  broker:
    environments:
      local:
        prepare: [build]
        ports: [mqtt]
        command: |
          set -eu
          state_dir="$PWD/build/runtree/{{ worktree.slug }}/{{ run.id }}"
          mkdir -p "$state_dir"
          cat > "$state_dir/mosquitto.conf" <<EOF
          listener {{ ports.mqtt }} 127.0.0.1
          allow_anonymous true
          persistence false
          EOF
          exec ./build/src/mosquitto -c "$state_dir/mosquitto.conf" -v
        ready:
          tcp: "127.0.0.1:{{ ports.mqtt }}"
          timeout: 15s
        verify:
          mqtt-roundtrip:
            command: |
              set -eu
              topic="runtree/verify/{{ run.id }}"
              msg="ok-{{ run.id }}"
              out_file="$(mktemp)"
              trap 'rm -f "$out_file"' EXIT
              ./build/client/mosquitto_sub -h 127.0.0.1 -p {{ ports.mqtt }} -t "$topic" -C 1 -W 5 > "$out_file" &
              sub_pid=$!
              sleep 0.3
              ./build/client/mosquitto_pub -h 127.0.0.1 -p {{ ports.mqtt }} -t "$topic" -m "$msg"
              wait "$sub_pid"
              got="$(cat "$out_file")"
              test "$got" = "$msg"

      websockets:
        prepare: [build]
        route:
          link: false
        command: |
          set -eu
          state_dir="$PWD/build/runtree/{{ worktree.slug }}/{{ run.id }}"
          mkdir -p "$state_dir"
          cat > "$state_dir/mosquitto.conf" <<EOF
          listener {{ port }} 127.0.0.1
          protocol websockets
          allow_anonymous true
          persistence false
          EOF
          exec ./build/src/mosquitto -c "$state_dir/mosquitto.conf" -v
        ready:
          tcp: "127.0.0.1:{{ port }}"
          timeout: 15s
        verify:
          ws-mqtt-connack:
            command: |
              python3 - <<'PY'
              import base64, hashlib, os, socket, struct

              port = int("{{ port }}")
              key = base64.b64encode(os.urandom(16)).decode("ascii")
              expected = base64.b64encode(
                  hashlib.sha1((key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode()).digest()
              ).decode("ascii")

              with socket.create_connection(("127.0.0.1", port), timeout=5) as s:
                  req = (
                      f"GET /mqtt HTTP/1.1\r\n"
                      f"Host: 127.0.0.1:{port}\r\n"
                      f"Upgrade: websocket\r\n"
                      f"Connection: Upgrade\r\n"
                      f"Sec-WebSocket-Key: {key}\r\n"
                      f"Sec-WebSocket-Version: 13\r\n"
                      f"Sec-WebSocket-Protocol: mqtt\r\n\r\n"
                  )
                  s.sendall(req.encode("ascii"))
                  resp = b""
                  while b"\r\n\r\n" not in resp:
                      chunk = s.recv(4096)
                      if not chunk:
                          raise SystemExit("EOF during WebSocket handshake")
                      resp += chunk
                  head, rest = resp.split(b"\r\n\r\n", 1)
                  lines = head.decode("latin1").split("\r\n")
                  assert "101" in lines[0], f"Expected 101, got {lines[0]}"
                  hdrs = {k.strip().lower(): v.strip() for k, v in (l.split(":", 1) for l in lines[1:] if ":" in l)}
                  assert hdrs.get("sec-websocket-accept") == expected, f"Bad accept header: {hdrs}"
                  assert hdrs.get("sec-websocket-protocol") == "mqtt", f"Bad subprotocol: {hdrs}"

                  # MQTT 3.1.1 CONNECT packet with client_id "rt-ws"
                  cid = b"rt-ws"
                  vh = b"\x00\x04MQTT\x04\x02\x00\x3c"
                  payload = struct.pack("!H", len(cid)) + cid
                  body = vh + payload
                  pkt = bytes([0x10, len(body)]) + body

                  # Masked binary WebSocket frame (FIN=1, opcode=2)
                  mask = os.urandom(4)
                  masked = bytes(b ^ mask[i % 4] for i, b in enumerate(pkt))
                  frame = bytes([0x82, 0x80 | len(pkt)]) + mask + masked
                  s.sendall(frame)

                  data = rest
                  while len(data) < 6:
                      chunk = s.recv(4096)
                      if not chunk:
                          raise SystemExit("EOF waiting for MQTT CONNACK")
                      data += chunk
                  assert data[0] == 0x82, f"Expected binary WS frame, got 0x{data[0]:02x}"
                  plen = data[1] & 0x7F
                  mqtt = data[2:2 + plen]
                  assert mqtt == b"\x20\x02\x00\x00", f"Unexpected CONNACK: {mqtt!r}"
              print("ws-mqtt-connack ok")
              PY

      sqlite:
        prepare: [build]
        ports: [mqtt]
        command: |
          set -eu
          state_dir="$PWD/build/runtree/{{ worktree.slug }}/{{ run.id }}"
          mkdir -p "$state_dir"
          cat > "$state_dir/mosquitto.conf" <<EOF
          listener {{ ports.mqtt }} 127.0.0.1
          allow_anonymous true
          persistence_location $state_dir
          plugin $PWD/build/plugins/persist-sqlite/mosquitto_persist_sqlite.so
          plugin_opt_page_size 4096
          plugin_opt_flush_period 5
          EOF
          exec ./build/src/mosquitto -c "$state_dir/mosquitto.conf" -v
        ready:
          tcp: "127.0.0.1:{{ ports.mqtt }}"
          timeout: 15s
        verify:
          mqtt-sqlite-retained:
            command: |
              set -eu
              state_dir="$PWD/build/runtree/{{ worktree.slug }}/{{ run.id }}"
              topic="runtree/sqlite/{{ run.id }}"
              msg="sqlite-ok-{{ run.id }}"
              ./build/client/mosquitto_pub -h 127.0.0.1 -p {{ ports.mqtt }} -t "$topic" -m "$msg" -r
              got="$(./build/client/mosquitto_sub -h 127.0.0.1 -p {{ ports.mqtt }} -t "$topic" -C 1 -W 5)"
              test "$got" = "$msg"
              ls "$state_dir"/*.db >/dev/null 2>&1 || ls "$state_dir"/*.sqlite* >/dev/null 2>&1

      dynsec:
        prepare: [build]
        ports: [mqtt]
        secrets: [MOSQUITTO_DYNSEC_PASSWORD]
        envPassthrough: [MOSQUITTO_DYNSEC_PASSWORD]
        env:
          MOSQUITTO_DYNSEC_PASSWORD: "${MOSQUITTO_DYNSEC_PASSWORD:?Set MOSQUITTO_DYNSEC_PASSWORD (at least 12 characters) before starting broker=dynsec}"
        command: |
          set -eu
          state_dir="$PWD/build/runtree/{{ worktree.slug }}/{{ run.id }}"
          mkdir -p "$state_dir"
          cat > "$state_dir/mosquitto.conf" <<EOF
          listener {{ ports.mqtt }} 127.0.0.1
          persistence false
          plugin $PWD/build/plugins/dynamic-security/mosquitto_dynamic_security.so
          plugin_opt_config_file $state_dir/dynsec.json
          enable_control_api true
          EOF
          exec ./build/src/mosquitto -c "$state_dir/mosquitto.conf" -v
        ready:
          tcp: "127.0.0.1:{{ ports.mqtt }}"
          timeout: 15s
        verify:
          dynsec-auth:
            command: |
              set -eu
              # Anonymous publish must be rejected
              if ./build/client/mosquitto_pub -h 127.0.0.1 -p {{ ports.mqtt }} -t "runtree/dynsec/anon" -m "nope" >/dev/null 2>&1; then
                echo "Expected anonymous publish to fail under dynsec" >&2
                exit 1
              fi
              # Admin control API roundtrip using MOSQUITTO_DYNSEC_PASSWORD must succeed
              out_file="$(mktemp)"
              trap 'rm -f "$out_file"' EXIT
              ./build/client/mosquitto_sub -h 127.0.0.1 -p {{ ports.mqtt }} -u admin -P "$MOSQUITTO_DYNSEC_PASSWORD" -t '$CONTROL/dynamic-security/v1/response' -C 1 -W 5 > "$out_file" &
              sub_pid=$!
              sleep 0.3
              ./build/client/mosquitto_pub -h 127.0.0.1 -p {{ ports.mqtt }} -u admin -P "$MOSQUITTO_DYNSEC_PASSWORD" -t '$CONTROL/dynamic-security/v1' -m '{"commands":[{"command":"getDefaultACLAccess"}]}'
              wait "$sub_pid"
              grep -q 'getDefaultACLAccess' "$out_file"

      http-api:
        prepare: [build]
        route: true
        ports: [mqtt]
        prerequisites:
          libmicrohttpd:
            command: pkg-config --exists libmicrohttpd
            hint: Install libmicrohttpd-dev and rebuild build/ with CMake to enable WITH_HTTP_API.
        links:
          dashboard: "{{ origin }}/"
          systree: "{{ origin }}/api/v1/systree"
          listeners: "{{ origin }}/api/v1/listeners"
        command: |
          set -eu
          state_dir="$PWD/build/runtree/{{ worktree.slug }}/{{ run.id }}"
          mkdir -p "$state_dir"
          cat > "$state_dir/mosquitto.conf" <<EOF
          listener {{ ports.mqtt }} 127.0.0.1
          allow_anonymous true
          persistence false

          listener {{ port }} 127.0.0.1
          protocol http_api
          http_dir $PWD/dashboard/src
          EOF
          exec ./build/src/mosquitto -c "$state_dir/mosquitto.conf" -v
        ready:
          http: "{{ origin }}/api/v1/systree"
          timeout: 15s
        verify:
          systree:
            http: "{{ origin }}/api/v1/systree"
            status: 200
            json:
              version: { $nonEmpty: true }
          listeners:
            http: "{{ origin }}/api/v1/listeners"
            status: 200
          dashboard:
            http: "{{ origin }}/"
            status: 200
            bodyContains: "Mosquitto Broker Dashboard"

  dashboard:
    environments:
      local:
        dir: dashboard/src
        route: true
        prerequisites:
          python3:
            command: command -v python3
            hint: Install Python 3 to serve dashboard/src locally.
        command: python3 -m http.server {{ port }} --bind 127.0.0.1
        ready:
          http: "{{ origin }}/"
          timeout: 10s
        verify:
          index:
            http: "{{ origin }}/"
            status: 200
            bodyContains: "Mosquitto Broker Dashboard"
          listeners-page:
            http: "{{ origin }}/listeners.html"
            status: 200
            bodyContains: "listeners.html"
```
