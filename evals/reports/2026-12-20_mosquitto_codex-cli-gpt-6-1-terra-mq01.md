---
protocol_version: 1
protocol_commit: null
trial_id: mq01
date: "2026-12-20"
project: mosquitto
evaluation_mode: fresh
revision_policy: pinned
scenario: standard
fixture_report: null
baseline_report: null
baseline_runtree_commit: null
repo_url: "https://github.com/eclipse-mosquitto/mosquitto"
repo_commit: "bc585281971cd97e7830655b57c2af93c8de4a03"
repo_license: "EPL-2.0 OR BSD-3-Clause"
runtree_version: "0.1.0-alpha.3"
runtree_commit: "077da94358fad90737714aac2a4a2c7bc8b1d474"
runtree_dirty: true
binary_sha256: "fc7084d126dd40231140a99883fe17a7ea9ae79060d7a499f604047c34bef969"
config_sha256: "6cc91627fd96f7212fda25880c986e41d46b175a90b110472d47703c141ddcc4"
replayable: true
preset: broker
selections: {broker: local}
agent_harness: codex-cli
model: gpt-6.1-terra
thinking_level: default
os_arch: "macOS 26.3.2 arm64"
execution:
  location: local
  provider: null
  cpu_count: 10
  memory_gb: 24
  disk_free_gb: 28
  docker_available: false
  cache_state: mixed
  sandbox: codex-workspace-write
outcome: pass
assessment:
  judge_model: gpt-6.3-astra
  comparable: false
  blocker_category: null
  first_failed_gate: null
  scenario_passed: null
gap_categories: [diagnostic-hint, worktree-or-lifecycle, routing-or-proxy]
rubric_score: 10
rubric_scores:
  capability_decomposition: 2
  env_and_endpoints: 2
  worktree_isolation: 2
  lifecycle: 1
  verification: 2
  diagnostics: 1
timings_sec:
  turn1_setup: 65.4897
  turn2_presets: 30.2271
  total_agent_setup: 95.7168
  cold_start: 0.3008
  second_worktree_start: 0.5342
tokens:
  input: 599084
  cache_read: 571143
  output: 3393
  thinking: 266
  total: 602477
activity:
  agent_turns: 2
  total_tool_calls: 16
  runtree_cli_calls: 16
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
  main_cold_start_and_verify: true
  independent_oracle_main: true
  concurrent_second_worktree: true
  clean_teardown: true
---

# Mosquitto · fresh trial mq01

## 1. Executive Summary & Gate Funnel

**Pass, 4/4 gates.** Two local brokers delivered different messages on the
same topic without cross-delivery. This protocol pilot had no baseline. The
offline release build used unchanged Rust sources and uncommitted evaluation
files. The YAML is usable as a functional replay fixture under the exclusive
build-path condition in section 6. Exclude these pilot timings from trends.

Supplied Apple Clang 21, CMake 4.5.2, cJSON 1.7.19 (static) and OpenSSL
3.6.2. The agent had six minutes per turn, loopback only for services and
no Docker. It compiled the broker and clients during Turn 1. The coordinator
reused those executables for the stopped start and the second checkout.

## 2. Timings, Token Usage & Runtree CLI Trajectory

Codex CLI 0.165.0 used a new session and resumed it for the developer request.
The initial context and tool history showed no outer Runtree materials. The
final session total includes cached input and reasoning output. Sixteen model
tool calls generated 23 command events. A search with no matching lines after
a successful docs query was excluded from CLI errors.

- Consulted `authoring`, `walkthrough`, `verify`, `ready` and `tasks`.
  The first preview hit `CONFIG_INVALID` (1): prerequisites were a sequence.
  After querying `EnvironmentConfig` the agent used a mapping, previewed
  `broker=local` again and verified it live.
- `SECTION_NOT_FOUND` (1) for `presets` and `DEF_NOT_FOUND` (1) for
  `ProjectConfig` preceded the successful `RuntreeConfig` query. The agent
  added the requested default, verified a bare start and demonstrated MQTT.

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- **Gate 1:** default and named `explain` agreed on `broker=local`. HEAD
  matched the pin in both checkouts. No staged, tracked or `.env` changes;
  only the authored YAML appeared in the primary checkout.
- **Gate 2:** stopped the setup run on port 4667 and confirmed zero active
  deployments. After the measured start and five-second sample, run
  `672464ff4dc7` had one running process and `broker.mqtt` passed (1/1).
  An independent client received SUBACK and the exact non-retained payload.
  An initial coordinator capture lost PTY output on close; keeping the PTY
  open through the read confirmed delivery with a new payload.
- **Gate 3:** primary PID 53090 on 4668 and linked run `8b2c78f8304d`, PID
  54058 on 4669, listened on IPv4 and IPv6 loopback only. Both passed
  `broker.mqtt`. After both subscriptions were acknowledged, two interleaved
  publishes per broker on one common topic reached only the intended subscriber.
  No mutable persistence was configured. Both used the same pinned build.
- **Gate 4:** after linked removal the primary PID survived and verification
  still passed. Stop left zero active deployments. The daemon, both brokers,
  subscribers and listeners exited. Removed the private build and checkouts.

## 4. Qualitative Rubric

| Criterion | Score | Evidence |
|---|---:|---|
| Capability decomposition | 2 | One independent broker; short-lived clients run only for checks. |
| Env and endpoints | 2 | Listener and both clients derive one dynamic port without source changes. |
| Worktree isolation | 2 | Separate listeners and message delivery, no shared mutable broker state. |
| Lifecycle | 1 | Checks executable presence but cannot detect stale builds after edits. |
| Verification | 2 | TCP readiness followed by an exact MQTT round trip and retained-message cleanup. |
| Diagnostics | 1 | Recovered from a mapping error and two missed documentation lookups. |

## 5. Runtree Product Gaps & Improvement Ideas

- **`[diagnostic-hint]`** A second coordinator status check using a 106-byte
  socket path containing `..` returned zero runs while both brokers were live.
  The equivalent normalized 85-byte path showed both. Surface socket connection
  errors separately from an absent daemon.
- **`[worktree-or-lifecycle]`** A fixed build directory works for identical
  sources. Document checking the provenance of shared artifacts before using
  them with diverging worktree revisions.
- **`[routing-or-proxy]`** `route: true` exposed an HTTP-shaped origin for MQTT.
  Show how to discover and use a named TCP port in protocol-client examples.

## 6. Authored `runtree.yaml`

**Replay condition:** dedicate an isolated host or filesystem to this trial.
Reserve `/tmp/runtree-mq01-mosquitto-build` with an exclusive `mkdir -m 700`.
If it exists, even as a symlink, stop as blocked. Never adopt an existing build.
With the toolchain above on PATH and cJSON and OpenSSL discoverable via
`CMAKE_PREFIX_PATH`, run these commands from the fresh pinned clone before
timing. Remove only the directory acquired by this trial after stopping.

```sh
build=/tmp/runtree-mq01-mosquitto-build
mkdir -m 700 "$build" || exit 1
cmake -S . -B "$build" -DWITH_DOCS=OFF -DWITH_TESTS=OFF -DWITH_PLUGINS=OFF -DWITH_APPS=OFF -DWITH_CTRL_SHELL=OFF
cmake --build "$build" --target mosquitto mosquitto_pub mosquitto_sub -j 4
```

```yaml
version: 1
project: mosquitto
defaultPreset: broker
presets:
  broker:
    broker: local
routing: {mode: direct, host: 127.0.0.1}
services:
  broker:
    environments:
      local:
        command: /tmp/runtree-mq01-mosquitto-build/src/mosquitto -p {{ port }}
        route: true
        ready: {tcp: '127.0.0.1:{{ port }}'}
        prerequisites:
          built:
            command: test -x /tmp/runtree-mq01-mosquitto-build/src/mosquitto && test -x /tmp/runtree-mq01-mosquitto-build/client/mosquitto_pub && test -x /tmp/runtree-mq01-mosquitto-build/client/mosquitto_sub
            hint: Build the broker and clients with CMake in /tmp/runtree-mq01-mosquitto-build.
        verify:
          mqtt:
            command: |
              set -e
              bin=/tmp/runtree-mq01-mosquitto-build/client
              "$bin/mosquitto_pub" -h 127.0.0.1 -p {{ port }} -q 1 -t runtree/check -m runtree-ok -r
              result=$("$bin/mosquitto_sub" -h 127.0.0.1 -p {{ port }} -t runtree/check -C 1 -W 5)
              "$bin/mosquitto_pub" -h 127.0.0.1 -p {{ port }} -q 1 -t runtree/check -n -r
              test "$result" = runtree-ok
            timeout: 10s
```
