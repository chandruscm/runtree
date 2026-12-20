---
protocol_version: 1
protocol_commit: 7c3cc66f6fc18b1f0bbb6bedd4dc64a546bb9dae
trial_id: qd01
date: "2026-12-20"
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

runtree_version: 0.1.0-alpha.3
runtree_commit: 7c3cc66f6fc18b1f0bbb6bedd4dc64a546bb9dae
runtree_dirty: false
binary_sha256: d946cf6c00b5d78d60e94d591a530a4861293816282360605628430dfe13460c
config_sha256: df4bf6d4c4b178ed55c063bc10056cd8426d982a16db336e16842e9d75148553
replayable: true
preset: local
selections: {"qdrant": "local"}

agent_harness: codex-cli
model: gpt-6.1-terra
thinking_level: default
os_arch: "macOS 26.3.2, Darwin 25.3.0 arm64"
execution:
  location: local
  provider: null
  cpu_count: 10
  memory_gb: 24
  disk_free_gb: 24.3
  docker_available: true
  cache_state: mixed
  sandbox: codex-workspace-write

outcome: pass
assessment:
  judge_model: gpt-6.3-astra
  comparable: true
  blocker_category: null
  first_failed_gate: null
  scenario_passed: null
gap_categories: ["diagnostic-hint", "docs-or-prompt", "worktree-or-lifecycle"]
rubric_score: 9
rubric_scores:
  capability_decomposition: 2
  env_and_endpoints: 2
  worktree_isolation: 2
  lifecycle: 1
  verification: 1
  diagnostics: 1

timings_sec:
  turn1_setup: 223.6727
  turn2_presets: 63.0194
  total_agent_setup: 286.6921
  cold_start: 8.0391
  second_worktree_start: 54.373

tokens:
  input: 1548179
  cache_read: 1513505
  output: 4974
  thinking: 607
  total: 1553153

activity:
  agent_turns: 2
  total_tool_calls: 40
  runtree_cli_calls: 34
  runtree_cli_errors: 7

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

# Eval Report: `qdrant` — `fresh` · `qd01`

## 1. Executive Summary & Gate Funnel

**Pass, 4/4.** Both single-node servers returned the right data over gRPC
after REST writes to identical collection and point keys. Each had two
loopback listeners and private data. The build directory was shared.

Fresh local release build, pinned revision, 75-minute setup limit, public
dependencies and loopback. No comparison or fixture input. New checkout,
disposable home and dependency cache, installed compiler and temporary
tools. Stopped the setup daemon before timing; the coordinator started a
fresh one with prepared artifacts retained.

## 2. Timings, Token Usage & Runtree CLI Trajectory

Codex CLI 0.165.0. Audited initial messages, root, tools and resumed request;
only target materials and binary guidance. Final cumulative session usage
includes cached input and reasoning. 37 execution and three wait calls.
Counted individual CLI commands including grouped calls; excluded a search
filter's non-match from CLI errors.

- Consulted authoring, walkthrough, verify, ready, templates, routing,
  patterns, commands and the environment schema.
- `RUN_NOT_FOUND` ×3: while explicit start was outstanding, active status
  showed PID 79334 and `fec1d5cf4a5e` before logs by ID failed. Status
  repeated the ID; logs by selection also failed. During bare start the
  same pattern affected verify by ID with PID 15794. Both starts eventually
  passed. Coordinator logs and verify by that ID worked after readiness.
- `SECTION_NOT_FOUND` ×1 for `presets`, `DEF_NOT_FOUND` ×2 for `PresetConfig`
  and `ProjectConfig`. The agent found `RuntreeConfig` on its next schema
  call. `SERVICE_CONFIG_CHANGED` ×1 on preview after adding a named port:
  the agent stopped the old run by ID and previewed successfully.

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- Turn 1 previewed and launched `qdrant=local`, verified health and read
  collections before asking for presets. gRPC was initially ephemeral. Turn 2
  added the named port and `local` default, ran bare start, checked HTTP
  and obtained `SERVING` from gRPC. No cluster requested.
- Explain passed. After zero active runs and daemon shutdown, main started
  as `fec1d5cf4a5e`, PID 16983, REST 4461 and gRPC 4462. The delayed sample
  was ready and verification passed 1/1. `/readyz` returned 200. Created a
  two-dimensional collection `rt_eval_qd01` and upserted point 11 with
  `wait=true`. REST reported `completed`; gRPC `qdrant.Points/Get` returned
  `primary` and `[1, 0]` using the pinned protocol files.
- The linked checkout started as `95631aba1338`, PID 17690, REST 4463 and
  gRPC 4464. Both remained ready, 1/1 each. `lsof` matched all four loopback
  listeners. Both `/readyz` calls returned 200. Rewrote the main point and
  created the same collection and ID in the linked server. Both operations
  completed. After both writes, gRPC returned `primary` / `[1, 0]` on 4462
  and `linked` / `[0, 1]` on 4464. Open files were under distinct run IDs;
  each also had its own snapshot directory. No shared service.
- Both HEADs matched the pin. With the disposable Git environment, tracked
  diffs and env audits were clean; only main gained `runtree.yaml`. A check
  using host Git settings requested an unavailable LFS filter; repeated the
  diff with the trial home. Linked removal left main running. Stop-all
  left zero runs, daemon stopped and no remaining PIDs or listeners. Final
  source audit unchanged. No extra scenario.

## 4. Qualitative Rubric

| Criterion | Score | Evidence |
|---|---:|---|
| Capability decomposition | 2 | One server owns both protocols. |
| Env and endpoints | 2 | Injected both allocated ports, explicit loopback bind and no source edits. |
| Worktree isolation | 2 | Separate paths, listeners and independent marker reads. |
| Lifecycle | 1 | Locked Cargo build checks inputs, but both checkouts build into one target inside the readiness deadline. |
| Verification | 1 | Configured health checks cover HTTP only. The agent probed gRPC manually. |
| Diagnostics | 1 | Proactive docs and previews, three failed preset lookups and repeated attempts to target starting runs. |

## 5. Runtree Product Gaps & Improvement Ideas

- **[diagnostic-hint] Starting runs.** Active status advertised IDs that
  targeting rejected, then suggested listing active IDs. Distinguish a
  pending start from absence and expose available startup output.
- **[docs-or-prompt] Preset guidance.** Point preset searches to the root
  fields and composition examples. The named listener worked as documented.
- **[worktree-or-lifecycle] Build paths.** Both executable mappings used
  the same Cargo target path. Ask which checkout owns build outputs and test
  diverging revisions separately. No wrong binary was demonstrated here.

## 6. Authored `runtree.yaml`

Reviewed for replay with a fresh disposable home exclusive to the trial,
including the shared build directory. Use Rust/Cargo 1.100.1, Apple clang
21, CMake 4.5.2, protoc 37.1 and grpcurl 1.9.4. The trial Cargo home set
four jobs, dev debug level 0 and incremental compilation off to limit disk
use. Allow package and Git downloads for the locked build. Do not rely on
outputs from this run. Use the same pin for both checkouts.

```yaml
version: 1
project: qdrant
routing: {mode: direct, host: 127.0.0.1}
defaultPreset: local
presets:
  local: {qdrant: local}
services:
  qdrant:
    environments:
      local:
        command: cargo run --locked --bin qdrant
        route: true
        ports: [grpc]
        env:
          CARGO_TARGET_DIR: ${HOME}/.cache/runtree/qdrant-target
          QDRANT__SERVICE__HOST: 127.0.0.1
          QDRANT__SERVICE__HTTP_PORT: "{{ port }}"
          QDRANT__SERVICE__GRPC_PORT: "{{ ports.grpc }}"
          QDRANT__STORAGE__STORAGE_PATH: ${HOME}/.local/share/runtree/qdrant/{{ run.id }}/storage
          QDRANT__STORAGE__SNAPSHOTS_PATH: ${HOME}/.local/share/runtree/qdrant/{{ run.id }}/snapshots
          QDRANT__TELEMETRY_DISABLED: "true"
        ready:
          http: "{{ origin }}/readyz"
          timeout: 30m
        verify:
          health:
            http: "{{ origin }}/healthz"
            status: 200
            bodyContains: healthz check passed
```
