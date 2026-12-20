---
protocol_version: 1
protocol_commit: null
trial_id: mq02
date: "2026-12-20"
project: mosquitto
evaluation_mode: replay
revision_policy: pinned
scenario: standard
fixture_report: "2026-12-20_mosquitto_codex-cli-gpt-6-1-terra-mq01.md"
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
replayable: false
preset: broker
selections: {broker: local}
agent_harness: null
model: null
thinking_level: null
os_arch: "macOS 26.3.2 arm64"
execution:
  location: local
  provider: null
  cpu_count: 10
  memory_gb: 24
  disk_free_gb: 32
  docker_available: false
  cache_state: mixed
  sandbox: local
outcome: pass
assessment:
  judge_model: gpt-6.3-astra
  comparable: false
  blocker_category: null
  first_failed_gate: null
  scenario_passed: null
gap_categories: [routing-or-proxy]
rubric_score: null
rubric_scores:
  capability_decomposition: null
  env_and_endpoints: null
  worktree_isolation: null
  lifecycle: null
  verification: null
  diagnostics: null
timings_sec:
  turn1_setup: null
  turn2_presets: null
  total_agent_setup: null
  cold_start: 1.4355
  second_worktree_start: 0.5237
tokens:
  input: null
  cache_read: null
  output: null
  thinking: null
  total: null
activity:
  agent_turns: null
  total_tool_calls: null
  runtree_cli_calls: null
  runtree_cli_errors: null
verification:
  main_configured: 1
  main_passed: 1
  linked_configured: 1
  linked_passed: 1
gates:
  context_uncontaminated: null
  zero_app_source_diff: true
  schema_valid: true
  main_cold_start_and_verify: true
  independent_oracle_main: true
  concurrent_second_worktree: true
  clean_teardown: true
---

# Mosquitto · replay mq02

## 1. Executive Summary & Gate Funnel

**Pass, 4/4 gates.** Repeated [mq01](2026-12-20_mosquitto_codex-cli-gpt-6-1-terra-mq01.md)
on the same local release binary. The source checkout had uncommitted evaluation
files and unchanged Rust sources. All gate outcomes matched. This was the
first replay of this fixture, so there was no earlier replay for comparison.

## 2. Timings, Token Usage & Runtree CLI Trajectory

No Setup Agent. Restored a clean, detached checkout at the recorded SHA and
used the protocol's extraction command. The archived YAML digest matched before
execution and after both launches. Rebuilt the three executables from scratch
with the fixture's toolchain in a newly reserved directory. The upstream build
finished with compiler and duplicate-library linker warnings. Build and preview
were untimed. The new state directory had no running daemon. The original
fresh trial already had a daemon when the stopped start was timed.

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- **Gate 1:** default and named `explain`, `broker=local` and `-p broker`
  previews resolved the same selection and ID. Both checkouts retained the
  pinned HEAD. No tracked changes or `.env` files; the primary added only YAML.
- **Gate 2:** zero active runs before start. After five seconds, `4bd64d05bc77`
  was running on port 5048 (PID 60142). `broker.mqtt` passed (1/1). A separate
  subscription received both non-retained messages after acknowledgement.
- **Gate 3:** linked run `1c3f87e118a0` used port 5049 (PID 60372).
  Both listeners were loopback-only. Both configured checks passed, one per
  checkout. Each independent subscriber received exactly its two messages
  during interleaved publishes to one topic. No cross-delivery was observed.
- **Gate 4:** the primary kept PID 60142 and passed verification after linked
  removal. Stop left zero deployments, no daemon, no listeners and no surviving
  trial PIDs. Released the checkout, build, temporary tools and state.

## 4. Qualitative Rubric

Inapplicable to replay. The original onboarding assessment remains in mq01.

## 5. Runtree Product Gaps & Improvement Ideas

- **`[routing-or-proxy]`** Reproduced the HTTP-shaped origin for MQTT. The
  independent checks used the actual TCP ports from `status`. A named-port
  example could make this distinction clearer.

## 6. Authored `runtree.yaml`

Unchanged from [mq01](2026-12-20_mosquitto_codex-cli-gpt-6-1-terra-mq01.md).
Use that report for future replays, including its exclusive path requirement
and build commands. This report is a consumer of that fixture.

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
