---
protocol_version: 1
protocol_commit: null               # Full SHA containing these instructions, null for unpublished drafts
trial_id: "<unique-id>"
date: "YYYY-MM-DD"
project: "<project-id>"
evaluation_mode: "<fresh | replay>"
revision_policy: "<pinned | latest>"
scenario: standard
fixture_report: null                # YAML source filename for replay; null for fresh
baseline_report: null               # Optional same-mode comparison filename
baseline_runtree_commit: null       # Comparison build SHA; null without a baseline
repo_url: "https://github.com/<org>/<repo>"
repo_commit: "<40-char-git-sha>"
repo_license: "<SPDX-id>"

runtree_version: "<x.y.z>"
runtree_commit: "<40-char-git-sha>"
runtree_dirty: null                 # Boolean at build time
binary_sha256: null
config_sha256: null                 # Exact UTF-8 bytes in section 6, including trailing LF
replayable: false                   # True only after review of a passing trial
preset: null
selections: {}                      # Actual service: environment pairs used for the gates

agent_harness: null                 # Setup only: antigravity, claude-code, codex-cli, gemini-cli, other
model: null                         # Exact model ID when available
thinking_level: null                # low, medium, high, xhigh, default, none
os_arch: "<OS version and CPU arch, e.g. macOS arm64 or Linux x86_64>"
execution:
  location: null                    # local | cloud
  provider: null
  cpu_count: null
  memory_gb: null
  disk_free_gb: null
  docker_available: null
  cache_state: null                 # cold | warm | mixed
  sandbox: null

outcome: "<pass | partial | fail | blocked | invalid>"
assessment:
  judge_model: null
  comparable: false
  blocker_category: null            # tooling | network | permissions | resources | budget | fixture | baseline | agent
  first_failed_gate: null           # 1..4; use null if none ran or failed
  scenario_passed: null             # Boolean for an extra scenario
gap_categories: []                  # Unique taxonomy keys from section 5
rubric_score: null                  # Integer 0..12 for scored fresh trials
rubric_scores:
  capability_decomposition: null
  env_and_endpoints: null
  worktree_isolation: null
  lifecycle: null
  verification: null
  diagnostics: null

timings_sec:
  turn1_setup: null                 # Prompt setup -> explicit selections
  turn2_presets: null               # Developer request -> preset results
  total_agent_setup: null           # turn1_setup + turn2_presets
  cold_start: null                  # Stopped primary checkout -> start returns
  second_worktree_start: null       # wt new + start -w eval-wt-2

tokens:
  input: null                       # Integer or null if harness does not expose tokens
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
  main_configured: null
  main_passed: null
  linked_configured: null
  linked_passed: null
gates:
  context_uncontaminated: null       # Audited fresh context; null for replay
  zero_app_source_diff: null
  schema_valid: null
  # Optional: add configuration_safe: false here for a Gate 1 safety rejection.
  main_cold_start_and_verify: null
  independent_oracle_main: null
  concurrent_second_worktree: null
  clean_teardown: null
---

# Eval Report: `<project>` — `<mode>` · `<trial_id>`

> **Hygiene Reminder:** Do not paste blocks of third-party application source code (link to paths/commits instead), and ensure all secrets, generated `.env` tokens, and local user paths are redacted.

## 1. Executive Summary & Gate Funnel

- **Overall outcome and first failed assertion:** ...
- **Inputs:** requested job, pin, candidate build source, prerequisites, network limits and budgets.
- **Replay fixture:** link the input report and confirm its checkout, YAML digest and selection.
- **Comparison baseline:** linked report, eligibility, matched controls, observed differences and caveats.
- **What Worked Smoothly:** ...
- **Primary Friction / Blockers:** ...

## 2. Timings, Token Usage & runtree CLI Trajectory

- **Evidence:** isolation audit, harness version, token source and counting convention; identify missing or skipped measurements.
- **Docs & Schema Queries Run by Agent:** (e.g. `docs --section composition`, `docs --schema EnvironmentConfig --fields-only`)
- **runtree Error Codes Hit & Recovery:**
  - `<ERROR_CODE>` (count: `N`) — What triggered it and how many steps the agent needed to recover.

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- **Explicit Selection Tested:** `...`
- **Preset Tested:** `...`
- **Main and linked checks:** initial daemon state, run IDs and counts, oracle results, checkout diffs and actual state boundaries.
- **Other workflows:** live, preview-only, failed or skipped; cite evidence for each.
- **Optional scenario and teardown:** observed actions and results, including any leftovers.
- **Isolation & Sharing Observations:** (Allocated ports, distinct runner PIDs, shared `scope: repository` services, per-worktree DB/slot isolation, CoW `worktree.clone` behavior, and simultaneous oracle responses.)

## 4. Qualitative Rubric

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Capability Decomposition | — | ... |
| 2 | Non-Invasive Env & Endpoint Wiring | — | ... |
| 3 | Worktree & State Isolation | — | ... |
| 4 | Idempotent Lifecycle Tasks & Checks | — | ... |
| 5 | Readiness & Verification Depth | — | ... |
| 6 | Docs & Diagnostic Efficiency | — | ... |

## 5. runtree Product Gaps & Improvement Ideas

List concrete findings tagged by category (`missing-primitive`, `docs-or-prompt`, `diagnostic-hint`, `worktree-or-lifecycle`, `routing-or-proxy`, `ecosystem-quirk`):

- **`[<category>]` <Short Title>:** Detailed observation from the trajectory and actionable idea for improving runtree.

## 6. Authored `runtree.yaml`

Describe prerequisites needed for replay without values of secrets. If no safe
configuration exists, remove the block, explain why and leave `replayable: false`.

```yaml
# Paste the final secret-free runtree.yaml produced during the evaluation
```
