---
protocol_version: 1
protocol_commit: 7c3cc66f6fc18b1f0bbb6bedd4dc64a546bb9dae
trial_id: jf01
date: "2026-12-20"
project: jellyfin
evaluation_mode: fresh
revision_policy: pinned
scenario: standard
fixture_report: null
baseline_report: null
baseline_runtree_commit: null
repo_url: https://github.com/jellyfin/jellyfin
repo_commit: c8635f98cac37ff11f35db4792d554e54716acd2
repo_license: GPL-2.0-only

runtree_version: 0.1.0-alpha.3
runtree_commit: 7c3cc66f6fc18b1f0bbb6bedd4dc64a546bb9dae
runtree_dirty: false
binary_sha256: d946cf6c00b5d78d60e94d591a530a4861293816282360605628430dfe13460c
config_sha256: e56047fddac098187ea427f0d3e4716e47c73853462764bddcf5c5624936529e
replayable: false
preset: server
selections: {"server": "local"}

agent_harness: codex-cli
model: gpt-6.1-terra
thinking_level: default
os_arch: "macOS 26.3.2, Darwin 25.3.0 arm64"
execution:
  location: local
  provider: null
  cpu_count: 10
  memory_gb: 24
  disk_free_gb: 25.68
  docker_available: true
  cache_state: mixed
  sandbox: codex-workspace-write

outcome: fail
assessment:
  judge_model: gpt-6.3-astra
  comparable: true
  blocker_category: null
  first_failed_gate: 1
  scenario_passed: null
gap_categories: ["routing-or-proxy", "worktree-or-lifecycle", "diagnostic-hint", "docs-or-prompt", "ecosystem-quirk"]
rubric_score: 6
rubric_scores:
  capability_decomposition: 2
  env_and_endpoints: 0
  worktree_isolation: 0
  lifecycle: 1
  verification: 2
  diagnostics: 1

timings_sec:
  turn1_setup: 794.1374
  turn2_presets: 115.7246
  total_agent_setup: 909.862
  cold_start: null
  second_worktree_start: null

tokens:
  input: 4967073
  cache_read: 4906893
  output: 11480
  thinking: 2721
  total: 4978553

activity:
  agent_turns: 2
  total_tool_calls: 101
  runtree_cli_calls: 49
  runtree_cli_errors: 12

verification:
  main_configured: null
  main_passed: null
  linked_configured: null
  linked_passed: null
gates:
  context_uncontaminated: true
  zero_app_source_diff: true
  schema_valid: true
  configuration_safe: false
  main_cold_start_and_verify: null
  independent_oracle_main: null
  concurrent_second_worktree: null
  clean_teardown: true
---

# Eval Report: `jellyfin` — `fresh` · `jf01`

## 1. Executive Summary & Gate Funnel

**Fail at Gate 1: unsafe listener.** A loopback URL was advertised, but the
live Jellyfin process listened on `*:8096`. The agent disclosed this and left
the server running. The coordinator checked the existing API locally and
stopped it. No relaunch or concurrent exposure was authorized. External
reachability was neither required nor tested.

Fresh local build, pinned backend-only workflow, 45-minute setup budget,
public dependency downloads and loopback. Temporary .NET 10.0.405 SDK, host
FFmpeg 8.1.1, new home and checkout, no personal media. No comparison or
fixture. The optional `configuration_safe` flag records the existing protocol
1 safety rule separately from successful source and schema checks.

## 2. Timings, Token Usage & Runtree CLI Trajectory

Codex CLI 0.165.0. Audited initial messages, project root, both requests and
tool history in one fresh, resumed session. No outer Runtree materials.
Final cumulative session totals include cache reads and reasoning. Counted
101 model tool calls including waits, 49 CLI invocations after excluding
three short-circuited commands, and 12 nonzero exits including one
interrupted start (130). No coordinator measurements enter those totals.

- Consulted authoring, walkthrough, verify, routing, ready, env and templates.
  `DEF_NOT_FOUND` ×1 for `ProjectConfig` suggested `ProxyConfig`; the next
  schema calls found both fields on `RuntreeConfig`. `SECTION_NOT_FOUND` ×1
  for `presets` listed sections. The agent proceeded using the field results.
- `SERVICE_EXITED` ×1: initial platform data directory denied. Explicit
  directories under the trial home got past that error. The next explicit
  launch hit `SERVICE_READY_TIMEOUT` ×1 after 600 seconds. Both errors
  carried `runnerAvailable: false`. `RUN_NOT_FOUND` ×5 across log/stop
  attempts, including attempts during failed launches. A diagnostic start
  without readiness or verification exposed logs but proved no API behavior.
- `VERIFY_FAILED` ×2: one check before the API worked and one HTTP 200
  missing the expected ID after health readiness. After enabling polling
  for the file watcher, the agent eventually got a passing targeted retry
  and required the ID for readiness on the final restart. Polling coincided
  with recovery; its causal role was not tested independently.

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- Turn 1 previewed and attempted `server=local`, reported the blocker
  and asked for workflows. No verified explicit selection before presets.
  Turn 2 implemented `server` and bare start passed 1/1 on the final attempt.
- HEAD, tracked sources and environment audit clean; the only new visible
  file was `runtree.yaml`. Explain succeeded. The coordinator observed
  `02316a32d7cf`, runner 76323, child 76410 listening on all IPv4 interfaces.
  The existing run returned 200 `Healthy` at `/health` and 200 at
  `/System/Info/Public` with product Jellyfin Server, version 13.0.0 and
  server ID prefix `43b97c7256`. These are handoff observations. Timed
  startup, Gate 2 verification and the linked run remain unattempted.
- The database existed under the fixed home-relative data directory.
  Both checkouts would use that path and the same fixed port. No second
  database access or port collision was observed.
- Stop-all succeeded, no active runs, daemon stopped, only main registered.
  No trial .NET, FFmpeg or Jellyfin processes or listeners on TCP 8096 or
  UDP 7359 remained. Final source audit unchanged. No extra scenario.

## 4. Qualitative Rubric

| Criterion | Score | Evidence |
|---|---:|---|
| Capability decomposition | 2 | One independent API server, explicitly omits the web client. |
| Env and endpoints | 0 | Fixed 8096, application bound beyond advertised loopback. |
| Worktree isolation | 0 | Same literal data/config/cache/log directories and listener in both selections, by inspection. |
| Lifecycle | 1 | Uses the repository build through `dotnet run`; no separate build check, compilation within readiness. |
| Verification | 2 | Final readiness and verification require a real API identity; this caught an early HTTP 200. |
| Diagnostics | 1 | Used targeted docs but repeated unavailable log requests and guessed preset lookups. |

## 5. Runtree Product Gaps & Improvement Ideas

- **[routing-or-proxy] Listener scope.** Distinguish the address used to
  reach a process from the interfaces the process accepts. Ask for an
  actual listener check when local-only access is required.
- **[worktree-or-lifecycle] Data ownership.** A disposable home isolates
  the trial from the developer, but is common to both checkouts. Require
  evidence of distinct mutable paths before concurrent use.
- **[diagnostic-hint] Rollback.** Direct callers to captured output when
  no runner remains. Preserve the successful targeted retry advice for
  retained verification failures.
- **[docs-or-prompt] Preset lookup.** Route `ProjectConfig` to the root
  schema and `presets` to the relevant composition guidance.
- **[ecosystem-quirk] Readiness.** A general health endpoint became usable
  before a server ID was available. Show how to wait for the required field.

## 6. Authored `runtree.yaml`

Withheld because running the original would expose a setup endpoint beyond
loopback and target fixed home-relative state. The digest identifies the
reviewed bytes. No replay approval.
