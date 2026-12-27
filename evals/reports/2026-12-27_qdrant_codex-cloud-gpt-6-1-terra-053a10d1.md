---
protocol_version: 1
protocol_commit: 73080476487e8b4a9d51f8ad02570cbf974705dc
trial_id: 053a10d1
date: '2026-12-27'
project: qdrant
evaluation_mode: fresh
revision_policy: pinned
scenario: standard
fixture_report: null
baseline_report: null
baseline_runtree_commit: null
repo_url: https://github.com/qdrant/qdrant
repo_commit: f3b7a4fba9f7876d436d11018c106e1f2f14e926
repo_license: Apache-2.0
runtree_version: 0.2.0
runtree_commit: 73080476487e8b4a9d51f8ad02570cbf974705dc
runtree_dirty: false
binary_sha256: 2547fe485c523844b5f4e872eac763af0592405d5f507ae4aade2c00c4c98158
config_sha256: d314c6626f2704586d7c24b46e0eb06cea1019fb98a70add5190f4893afcc015
replayable: true
preset: local
selections:
  qdrant: local
agent_harness: other
model: gpt-6.1-terra
thinking_level: default
os_arch: Debian 13.7, Linux 6.18.64 x86_64
execution:
  location: cloud
  provider: Codex Cloud
  cpu_count: 4
  memory_gb: 16
  disk_free_gb: 13.0
  docker_available: true
  cache_state: mixed
  sandbox: workspace-write
outcome: pass
assessment:
  judge_model: gpt-6.3-astra
  comparable: true
  blocker_category: null
  first_failed_gate: null
  scenario_passed: null
gap_categories: []
rubric_score: 11
rubric_scores:
  capability_decomposition: 2
  env_and_endpoints: 2
  worktree_isolation: 2
  lifecycle: 2
  verification: 1
  diagnostics: 2
timings_sec:
  turn1_setup: 655.929
  turn2_presets: 15.494
  total_agent_setup: 671.423
  cold_start: 66.606
  second_worktree_start: 451.9538
tokens:
  input: null
  cache_read: null
  output: null
  thinking: null
  total: null
activity:
  agent_turns: 2
  total_tool_calls: null
  runtree_cli_calls: 29
  runtree_cli_errors: 0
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

# Eval report · qdrant · fresh · `053a10d1`

## 1. Executive summary and gate results

**Pass · 4/4 gates.** The single-node default passed in both checkouts. Distinct markers in identically named collections crossed the REST and gRPC boundary in both directions. Each server returned only its own values.

Rust 1.101.0, libclang 19, protoc 3.21.12 and grpcurl 1.9.3 were available. Cargo had fetched locked dependencies before the timer. Neither checkout had a target directory at creation. The trial Cargo launcher used four build jobs, no incremental compilation and no dev debug symbols. The protocol definitions came from the pinned checkout. The coordinator built the clean release locally and pinned the project before setup. The 75-minute agent budget excluded independent checks. Public dependency access was restricted to the host allowlist. No replay or matched baseline was selected. Prior Terra trials used macOS and Codex CLI, and Round 4 used Gemini.

## 2. Timing, usage and CLI activity

A fresh Codex Cloud subagent received no parent history. Its first launcher call returned the setup prompt from the candidate in the target checkout. The coordinator resumed the same agent with the catalog request. The audit covered the initial instructions, both responses and the private command record (22 launcher invocations). Wall times include dispatch and response delivery. Token counters were unavailable. Unmeasured activity is null.

The agent read the schemas, authoring, routing and readiness documentation, inspected the application settings, previewed the explicit selection and read logs by ID while it compiled. The initial start took about 509 seconds. A default application telemetry request through the proxy failed. The agent disabled telemetry and started the explicit selection again. It changed an empty-collection equality test to a field presence check and verified it live. Bare start with the new default reused the active explicit run, passed verification and supplied both addresses.

## 3. Main and linked worktrees

Only the intended YAML appeared. Explain accepted the default and named preset. The daemon remained running with zero deployments after stop. Bare start recompiled the top-level crate. Run `9005060b6e33` had PID 139842, HTTP 4837 and gRPC 4838 on loopback. The five-second sample and configured collections check passed. The coordinator received 200 from `/readyz`, created a two-dimensional collection and upserted a tagged point over REST with `wait=true`. The server reported completion. A plaintext gRPC `Points/Get` using the pinned proto returned its marker. A second point written with gRPC `Points/Upsert` was readable over REST.

Linked run `9aaae05afa70` built in its own target directory and exposed HTTP 4839 and gRPC 4840 under PID 140085. Both deployments stayed live. Each passed its configured check. The coordinator repeated the two-way probe with the same collection name and point IDs in both checkouts, writing different payloads before reading them back. Both returned the correct values. Each configured check also passed with the collection present. The coordinator deleted the trial collections. Separate run directories contained storage and snapshots. Both HEADs and source checks matched the pin.

Removing the linked worktree left the primary running. Stopping the last run and daemon released both PIDs and all four ports. No container was needed. The final source and environment audit passed.

## 4. Qualitative rubric

| Criterion | Score | Evidence |
|---|---:|---|
| Decomposition | 2 | One local service supplies both protocols without a duplicate selection. |
| Environment and endpoints | 2 | The application binds loopback and takes both listener ports from runtree. |
| Worktree isolation | 2 | Independent directories and paired reads isolated writes in the same logical collection. |
| Lifecycle | 2 | Cargo uses the lock and its own dependency checks. The readiness budget accommodated a second full build. |
| Verification | 1 | The readiness and collections checks handle populated stores. Only the independent probe exercised gRPC. |
| Diagnostics | 2 | The agent used schema, dry run and inspect before launching. Pending logs by ID revealed progress and the telemetry request. |

## 5. Product findings

No product gap established in this attempt.

## 6. Authored `runtree.yaml`

The configuration below matches the original bytes. Use the prerequisites in section 1.

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: qdrant
presets:
  local: {qdrant: local}
defaultPreset: local
routing: {mode: direct, host: 127.0.0.1}
prerequisites:
  cargo: {command: 'command -v cargo', hint: 'Install the Rust toolchain.'}
  protoc: {command: 'command -v protoc', hint: 'Install the Protocol Buffers compiler.'}
services:
  qdrant:
    environments:
      local:
        command: cargo run --locked --bin qdrant -- --disable-telemetry
        stdio: pipe
        route: true
        ports: [grpc]
        env:
          QDRANT__SERVICE__HOST: 127.0.0.1
          QDRANT__SERVICE__HTTP_PORT: '{{ port }}'
          QDRANT__SERVICE__GRPC_PORT: '{{ ports.grpc }}'
          QDRANT__STORAGE__STORAGE_PATH: '{{ run.dir }}/storage'
          QDRANT__STORAGE__SNAPSHOTS_PATH: '{{ run.dir }}/snapshots'
        ready: {http: '{{ origin }}/readyz', timeout: 30m}
        verify:
          collections:
            http: '{{ origin }}/collections'
            json: {status: ok, result.collections: {"$exists": true}}
```
