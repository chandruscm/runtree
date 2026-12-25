---
protocol_version: 1
protocol_commit: 8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913
trial_id: "0fc0a679"
date: "2026-12-25"
project: "kafbat"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: null
baseline_runtree_commit: null
repo_url: "https://github.com/kafbat/kafka-ui"
repo_commit: "8682d6d0d16cfdc7b0d94c4b44923e7866a24074"
repo_license: "Apache-2.0"

runtree_version: "0.1.0-alpha.3"
runtree_commit: "8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913"
runtree_dirty: false
binary_sha256: "23bd84262b3a534d96774a1ea82989e5a274e77b3879dfbd585e1263cd89291e"
config_sha256: null
replayable: false
preset: null
selections: {}

agent_harness: antigravity
model: gemini-helium-high
thinking_level: high
os_arch: "Ubuntu 24.04.5 LTS, Linux 6.18.65 x86_64"
execution:
  location: cloud
  provider: antigravity-remote-agents
  cpu_count: 4
  memory_gb: 15.64
  disk_free_gb: 40.0
  docker_available: true
  cache_state: mixed
  sandbox: antigravity-remote-turbo-agy-dangerously-skip-permissions

outcome: "blocked"
assessment:
  judge_model: antigravity-remote-coordinator
  comparable: false
  blocker_category: agent
  first_failed_gate: null
  scenario_passed: null
gap_categories: []
rubric_score: null
rubric_scores:
  capability_decomposition: null
  env_and_endpoints: null
  worktree_isolation: null
  lifecycle: null
  verification: null
  diagnostics: null

timings_sec:
  turn1_setup: 1802.3553
  turn2_presets: null
  total_agent_setup: null
  cold_start: null
  second_worktree_start: null

tokens:
  input: 119589
  cache_read: 1793565
  output: 22691
  thinking: 15560
  total: 142280

activity:
  agent_turns: 1
  total_tool_calls: 73
  runtree_cli_calls: null
  runtree_cli_errors: null

verification:
  main_configured: null
  main_passed: null
  linked_configured: null
  linked_passed: null
gates:
  context_uncontaminated: true
  zero_app_source_diff: true
  schema_valid: null
  main_cold_start_and_verify: null
  independent_oracle_main: null
  concurrent_second_worktree: null
  clean_teardown: true
---

# Eval Report: `kafbat` — `fresh` · `0fc0a679`

## 1. Executive Summary & Gate Funnel

- **Overall outcome and first failed assertion:** **Blocked before Gate 1 (`blocker_category: agent`, excluded from pass rates).** Headless Antigravity CLI (`agy 1.6.1`) stalled mid-Turn 1 at step 103 (`root agent idle; waiting up to 30m0s for 1 background task(s)`) until hitting the 30-minute `--print-timeout` (`1,802.36s`, exit `3`). Coordinator diagnosis confirmed `runtree` and the running `api=docker` container (`http://127.0.0.1:5001/actuator/health` -> `UP`, `4/4` verify checks passed) were completely healthy and stopped cleanly in `~1s` — the stall was strictly an `agy 1.6.1` background-command completion race. A clean fresh retry was launched immediately.
- **Inputs:** Fresh pinned `kafbat` (`8682d6d0d16cfdc7b0d94c4b44923e7866a24074`, Apache-2.0), standard scenario, clean release `runtree 0.1.0-alpha.3` (`8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913`, `runtree_dirty: false`).
- **Replay fixture:** None (`fresh` mode).
- **Comparison baseline:** None (`comparable: false`; superseded by the clean Round 3 `kafbat` retry).
- **What Worked Smoothly:** Stage 1 `api=docker` started and passed `4/4` verify checks cleanly before the harness stalled.
- **Primary Friction / Blockers:** `agy 1.6.1` CLI background-task event stall on step 103 (`curl` inspection + stop command).

## 2. Timings, Token Usage & runtree CLI Trajectory

- **Evidence:** Partial Turn 1 NDJSON stream (`73` completed tool calls, `142,280` tokens summed from completed `DONE` `step_update` records; `turn1_setup: 1802.3553s` timeout). Turn 2 did not run.
- **Docs & Schema Queries Run by Agent:** Not fully audited due to harness abort before Turn 2.
- **runtree Error Codes Hit & Recovery:** None attributable to the timeout (`runtree` daemon and `kafbat-ui` container responded immediately when probed after `agy` timed out).

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- **Explicit Selection Tested:** Partial Stage 1 (`api=docker`) only; Gates 1–3 skipped because Turn 1 timed out inside the harness.
- **Preset Tested:** None (Turn 2 did not run).
- **Main and linked checks:** Skipped.
- **Other workflows:** Skipped.
- **Optional scenario and teardown:** Coordinator stopped run `050991803ed9` and the daemon cleanly (`ok: true`, zero surviving containers or processes) and deleted the temporary checkout.
- **Isolation & Sharing Observations:** Not evaluated due to harness stall.

## 4. Qualitative Rubric

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Capability Decomposition | — | Unscored (`outcome: blocked`, `blocker_category: agent`). |
| 2 | Non-Invasive Env & Endpoint Wiring | — | Unscored. |
| 3 | Worktree & State Isolation | — | Unscored. |
| 4 | Idempotent Lifecycle Tasks & Checks | — | Unscored. |
| 5 | Readiness & Verification Depth | — | Unscored. |
| 6 | Docs & Diagnostic Efficiency | — | Unscored. |

## 5. runtree Product Gaps & Improvement Ideas

No `runtree` product gaps attributed to this blocked attempt (the stall was an `agy 1.6.1` CLI background-task hang).

## 6. Authored `runtree.yaml`

Omitted (`config_sha256: null`, `replayable: false`) because the Setup Agent was aborted mid-Turn 1 by an `agy 1.6.1` harness stall before finishing authoring or Turn 2 presets.
