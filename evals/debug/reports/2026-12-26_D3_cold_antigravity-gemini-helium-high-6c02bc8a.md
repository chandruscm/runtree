---
suite: debug
protocol_version: 1
trial_id: "6c02bc8a"
date: "2026-12-26"
scenario: "D3"
fixture: "synth-rollback-crash"
entry_mode: "cold"
baseline_report: null

runtree_version: "0.2.0"
runtree_commit: "4256e917cce4ea0ba4825e046414f85259039c70"
runtree_dirty: false
binary_sha256: "faae910abcdcc1b62faae109afccf606d5459d0f055020334a87294be73f9225"

agent_harness: "antigravity"
model: "gemini-helium-high"
thinking_level: "high"
os_arch: "Ubuntu 24.04.5 LTS, Linux 6.18.65 x86_64"

outcome: "pass"
rubric_score: 8
rubric_scores:
  diagnostic_funnel: 2
  primitive_selection: 2
  token_discipline: 2
  verification_hygiene: 2

timings_sec:
  agent_debug: 28.09
  oracle_verify: 0.48

tokens:
  input: 30670
  cache_read: 102182
  output: 2364
  thinking: 1147
  total: 33034
  log_tool_output_bytes: 272
  log_tool_output_est_tokens: 68

activity:
  agent_turns: 1
  total_tool_calls: 9
  runtree_cli_calls: 6
  runtree_cli_errors: 1
  bypass_indicators: 0

command_adoption:
  logs_summary: 0
  logs_after: 0
  logs_mark: 0
  logs_since_mark: 0
  logs_between: 0
  logs_exclude: 0
  logs_grep: 0
  logs_count: 0
  logs_request_id: 0
  logs_wait: 0
  logs_plain: 0
  logs_follow: 0
  logs_on_demand: 0
  logs_since_restart: 0
  logs_around: 0
  logs_include_lifecycle: 0
  traffic: 0
  exec_capture_logs: 0
  prompt_debug: 0
  env_explain: 0
  ci: 0
  prepare: 0
  wait: 0
  inspect_config: 0
  daemon_default_route: 0

gates:
  context_and_redaction_clean: true
  verified_bug_fix: true
  observation_discipline: true
  clean_teardown_and_minimal_diff: true
---

# Debug Eval Report: `D3` (`cold`) · `6c02bc8a`

## 1. Executive Summary & Gate Funnel

- **Outcome:** `pass` (`4/4` gates passed; harness: Antigravity CLI `agy 1.6.1`, model `gemini-helium-high`, `thinking_level: high`).
- **Canary redaction audit:** `0` leaks; untainted public values seen: `{'standard': True}`; Rule-0 violations: `0`.
- **Root cause & fix verified:** Oracle `PASSED`; diff: `api.py | 5 ++---
 1 file changed, 2 insertions(+), 3 deletions(-)`.

## 2. Command Adoption, Timings & Token Trajectory

- **Observed command sequence (`6` `runtree` CLI calls, `1` CLI errors, `0` bypasses):**
  1. `rc=0` (`5708 B`): `ls -la && echo "---" && $RUNTREE_BIN --help`
  2. `rc=7` (`556 B`): `$RUNTREE_BIN start -p dev`
  3. `rc=0` (`272 B`): `$RUNTREE_BIN logs --id e9c6c2ebc40d --text`
  4. `rc=0` (`154 B`): `git status && git log --oneline -n 5`
  5. `rc=0` (`195 B`): `$RUNTREE_BIN start -p dev`
  6. `rc=0` (`1074 B`): `$RUNTREE_BIN verify && echo "---" && $RUNTREE_BIN status && echo "---" && git status --short && git diff`
- **Log-tool output footprint vs. total tokens:** `272 B` (~`68` est. tokens) out of `33,034` total tokens (`28.09s` agent time, `0.48s` audit/oracle time).
- **CLI errors hit & recovery:** `1` non-zero `runtree` CLI exit(s) (`expected rollback/failing-CI initial run`).

## 3. Qualitative AX Rubric (`0–8`)

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Diagnostic funnel efficiency | 2 | Ran `start -p dev`, immediately followed the `v0.2.0` rollback error hint to `logs --id <id> --text`. |
| 2 | Primitive selection & correlation | 2 | Adopted `RollbackArchive` (`logs --id <id>`) in cold mode (major regression fix vs Round 3's 0 B cold log read). |
| 3 | Token & output discipline | 2 | Minimal 272 B log output and 33,034 total tokens. |
| 4 | Verification & recovery hygiene | 2 | Fixed `api.py`, re-ran `start -p dev`, `verify`, and `status`. |

## 4. Product & Skill Gaps Observed

- Confirmed `45a925b` completely closed the Round 3 Debug Review 001 `D3` cold discoverability gap.
