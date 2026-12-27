---
protocol_version: 1
protocol_commit: 73080476487e8b4a9d51f8ad02570cbf974705dc
trial_id: c5b884f5
date: '2026-12-26'
project: mosquitto
evaluation_mode: fresh
revision_policy: pinned
scenario: standard
fixture_report: null
baseline_report: null
baseline_runtree_commit: null
repo_url: https://github.com/eclipse-mosquitto/mosquitto
repo_commit: bc585281971cd97e7830655b57c2af93c8de4a03
repo_license: EPL-2.0 OR BSD-3-Clause
runtree_version: 0.2.0
runtree_commit: 73080476487e8b4a9d51f8ad02570cbf974705dc
runtree_dirty: false
binary_sha256: 2547fe485c523844b5f4e872eac763af0592405d5f507ae4aade2c00c4c98158
config_sha256: fec8d54917b66ec06a1f753e5a01880f7e005ea5f75c49e731bbc49271ad07ba
replayable: true
preset: broker
selections:
  broker: local
agent_harness: other
model: gpt-6.1-terra
thinking_level: default
os_arch: Debian 13.7, Linux 6.18.64 x86_64
execution:
  location: cloud
  provider: Codex Cloud
  cpu_count: 4
  memory_gb: 16
  disk_free_gb: 31.4
  docker_available: true
  cache_state: mixed
  sandbox: workspace-write
outcome: pass
assessment:
  judge_model: gpt-6.3-astra
  comparable: false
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
  turn1_setup: 72.201
  turn2_presets: 29.38
  total_agent_setup: 101.581
  cold_start: 1.4561
  second_worktree_start: 10.4889
tokens:
  input: null
  cache_read: null
  output: null
  thinking: null
  total: null
activity:
  agent_turns: 2
  total_tool_calls: null
  runtree_cli_calls: 15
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
  main_cold_start_and_verify: true
  independent_oracle_main: true
  concurrent_second_worktree: true
  clean_teardown: true
---

# Eval report · mosquitto · fresh · `c5b884f5`

## 1. Executive summary and gate results

**Pass · 4/4 gates.** The default broker passed real MQTT delivery before and during a concurrent second checkout. A PATH change affected the first preset launch.

CMake 3.31.6, GCC 14, cJSON 1.7.18, OpenSSL and Mosquitto clients 2.0.21 were available. The coordinator built the clean release locally and pinned the project before setup. The 75-minute agent budget excluded independent checks. Public dependency access was restricted to the host allowlist. No replay or matched baseline was selected. Prior Terra trials used macOS and Codex CLI, and Round 4 used Gemini.

## 2. Timing, usage and CLI activity

A fresh Codex Cloud subagent received no parent history. Its first launcher call returned the setup prompt from the candidate in the target checkout. The coordinator resumed the same agent with the catalog request. The audit covered the initial instructions, both responses and the private command record (9 launcher invocations). A change to the host PATH excludes this trial from matched comparisons. Wall times include dispatch and response delivery. Token counters were unavailable. Unmeasured activity is null.

The agent checked task, routing, verification and readiness documentation, then previewed and launched `broker=local`. The built clients verified a retained message and removed it. After adding `broker`, bare start returned `SERVICE_CONFIG_CHANGED` once with `callerPath`. The host added a toolchain directory to PATH between calls. The agent followed the hint, stopped the run by ID and restarted successfully. It supplied separate subscriber and publisher commands. Treat the extra retry as a host effect.

## 3. Main and linked worktrees

HEAD and tracked files stayed intact. Only the repository YAML was added. Explain passed for both default and named selections. With the daemon running and no active runs, the primary start rebuilt incrementally. Run `c131daddf69d` (PID 11247, port 4731) passed 1/1 checks after five seconds. A separate MQTT 3.1.1 client waited for SUBACK and received a fresh exact payload.

Run `4be91400e9b0` (PID 18728, port 4732) compiled in a separate worktree data directory. Both runs passed 1/1. Each independent subscriber acknowledged the same topic before publication. Distinct markers arrived only on their intended broker, with no cross-delivery during bounded observations. Linked removal left main running. The final stop released both listeners, runs and daemon. No container or linked checkout remained.

## 4. Qualitative rubric

| Criterion | Score | Evidence |
|---|---:|---|
| Decomposition | 2 | One broker exposes a named MQTT port. |
| Environment and endpoints | 2 | Clients use the allocated port on loopback. |
| Worktree isolation | 2 | Independent worktree builds and broker state prevented cross-delivery. |
| Lifecycle | 2 | CMake incrementally evaluates source dependencies on each start. |
| Verification | 2 | A retained message round trip includes explicit cleanup. |
| Diagnostics | 2 | The agent resolved the PATH mismatch on the next stop/start sequence. |

## 5. Product findings

No product gap established in this attempt.

## 6. Authored `runtree.yaml`

The configuration below matches the original bytes. Use the prerequisites in section 1.

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: mosquitto
defaultPreset: broker
presets:
  broker: {broker: local}
routing: {enabled: false}
tasks:
  build:
    scope: worktree
    timeout: 10m
    command: |
      cmake -S . -B "{{ worktree.dataDir }}/build" -DWITH_TESTS=OFF -DWITH_DOCS=OFF -DWITH_CTRL_SHELL=OFF
      cmake --build "{{ worktree.dataDir }}/build" --target mosquitto mosquitto_pub mosquitto_sub -j 2
services:
  broker:
    environments:
      local:
        prepare: [build]
        ports: [mqtt]
        command: '"{{ worktree.dataDir }}/build/src/mosquitto" -p {{ ports.mqtt }} -v'
        ready: {tcp: '127.0.0.1:{{ ports.mqtt }}'}
        verify:
          mqtt:
            timeout: 15s
            command: |
              set -e
              topic='runtree/{{ run.id }}/verify'
              pub='{{ worktree.dataDir }}/build/client/mosquitto_pub'
              sub='{{ worktree.dataDir }}/build/client/mosquitto_sub'
              "$pub" -h 127.0.0.1 -p {{ ports.mqtt }} -t "$topic" -m runtree-ok -r
              trap '"$pub" -h 127.0.0.1 -p {{ ports.mqtt }} -t "$topic" -n -r' EXIT
              test "$("$sub" -h 127.0.0.1 -p {{ ports.mqtt }} -t "$topic" -C 1 -W 5)" = runtree-ok
```
