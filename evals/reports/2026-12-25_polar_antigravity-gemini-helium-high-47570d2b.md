---
protocol_version: 1
protocol_commit: 8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913
trial_id: "47570d2b"
date: "2026-12-25"
project: "polar"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: null
baseline_runtree_commit: null
repo_url: "https://github.com/polarsource/polar"
repo_commit: "ed009e8e55a9773e278a2a80f506f8c39dbdc8b3"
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
  disk_free_gb: 25.0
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
  turn1_setup: 660.0
  turn2_presets: null
  total_agent_setup: null
  cold_start: null
  second_worktree_start: null

tokens:
  input: 121631
  cache_read: 1630262
  output: 15454
  thinking: 9554
  total: 137085

activity:
  agent_turns: 1
  total_tool_calls: 68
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

# Eval Report: `polar` — `fresh` · `47570d2b`

## 1. Executive Summary & Gate Funnel

- **Overall outcome and first failed assertion:** **Blocked before Gate 1 (`blocker_category: agent`, excluded from pass rates).** During Turn 1 investigation (step 91), the Setup Agent ran `docker compose -p "$COMPOSE_PROJECT_NAME" -f docker/compose.infra.yml -f - config` without providing a heredoc or stdin redirection on the second command in the shell block. Because `agy 1.6.1`'s headless `run_command` allocates an open PTY (`/dev/pts/0`) without closing stdin and blocks the headless runner (`root agent idle; waiting up to 30m0s for 1 background task(s)`) without waking the agent to cancel a hung command, `docker compose` deadlocked indefinitely on PTY stdin for >9 minutes with zero writer. Terminated cleanly after diagnosing the deadlock and launched a fresh retry immediately.
- **Inputs:** Fresh pinned `polar` (`ed009e8e55a9773e278a2a80f506f8c39dbdc8b3`, Apache-2.0), standard scenario, clean release `runtree 0.1.0-alpha.3` (`8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913`, `runtree_dirty: false`).
- **Replay fixture:** None (`fresh` mode).
- **Comparison baseline:** None (`comparable: false`; superseded by the clean Round 3 `polar` retry).
- **What Worked Smoothly:** Initial repository discovery and `runtree init --json` ran cleanly with zero tracked source edits before the step 91 PTY stdin deadlock.
- **Primary Friction / Blockers:** `agy 1.6.1` headless runner (`-p`) has no wake-up mechanism when a backgrounded `run_command` blocks reading open PTY stdin (`docker compose ... -f - config` missing heredoc).

## 2. Timings, Token Usage & runtree CLI Trajectory

- **Evidence:** Partial Turn 1 NDJSON stream (`68` completed tool calls, `137,085` tokens summed from completed `DONE` `step_update` records: `input=121,631`, `output=15,454`, `thinking=9,554`, `cache_read=1,630,262`; terminated at `~660s` after diagnosing the unrecoverable `/dev/pts/0` stdin deadlock). Turn 2 did not run.

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- Not reached (`blocked` during Turn 1 before `runtree.yaml` authoring).
- **Gate 4 cleanup:** Terminated deadlocked `agy` process tree cleanly, verified zero surviving containers, zero surviving processes, `git diff` empty, only `?? runtree.yaml` (`runtree init` stub), and removed trial clone and `RUNTREE_HOME`.

## 4. Rubric Breakdown

- Not scored (`outcome: blocked`, `comparable: false`).

## 5. Product Findings & Actionable Suggestions

- No `runtree` product defect observed; `blocker_category: agent` due to missing heredoc on `docker compose -f -` combined with `agy 1.6.1` headless PTY stdin deadlock.

## 6. Authored `runtree.yaml`

Not archived (`outcome: blocked` before authoring completed; only the initial `runtree init` stub existed).
