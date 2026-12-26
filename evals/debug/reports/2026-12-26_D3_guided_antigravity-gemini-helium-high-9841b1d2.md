---
suite: debug
protocol_version: 1
trial_id: "9841b1d2"
date: "2026-12-26"
scenario: "D3"
fixture: "synth-rollback-crash"
entry_mode: "guided"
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
  agent_debug: 21.17
  oracle_verify: 0.39

tokens:
  input: 27390
  cache_read: 80438
  output: 2538
  thinking: 1255
  total: 29928
  log_tool_output_bytes: 272
  log_tool_output_est_tokens: 68

activity:
  agent_turns: 1
  total_tool_calls: 10
  runtree_cli_calls: 7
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

# Debug Eval Report: `D3` (`guided`) · `9841b1d2`

## 1. Executive Summary & Gate Funnel

- **Outcome:** `pass` (`4/4` gates passed; harness: Antigravity CLI `agy 1.6.1`, model `gemini-helium-high`, `thinking_level: high`).
- **Canary redaction audit:** `0` leaks; untainted public values seen: `{'standard': True}`; Rule-0 violations: `0`.
- **Root cause & fix verified:** Oracle `PASSED`; diff: `api.py | 5 ++---
 1 file changed, 2 insertions(+), 3 deletions(-)`.

## 2. Command Adoption, Timings & Token Trajectory

- **Observed command sequence (`7` `runtree` CLI calls, `1` CLI errors, `0` bypasses):**
  1. `rc=0` (`651 B`): `ls -la && echo "---" && "$RUNTREE_BIN" --version 2>&1 || /tmp/runtree-bin/runtree --version 2>&1`
  2. `rc=0` (`171 B`): `/tmp/runtree-bin/runtree status --active --compact --json`
  3. `rc=7` (`973 B`): `/tmp/runtree-bin/runtree start -p dev --compact --json`
  4. `rc=0` (`272 B`): `/tmp/runtree-bin/runtree logs --id d297219dc0e7 --text`
  5. `rc=0` (`761 B`): `/tmp/runtree-bin/runtree start -p dev --compact --json`
  6. `rc=0` (`1350 B`): `/tmp/runtree-bin/runtree status --id d297219dc0e7 --compact --json && echo "---" && git status -s && echo "---" && git diff`
- **Log-tool output footprint vs. total tokens:** `272 B` (~`68` est. tokens) out of `29,928` total tokens (`21.17s` agent time, `0.39s` audit/oracle time).
- **CLI errors hit & recovery:** `1` non-zero `runtree` CLI exit(s) (`expected rollback/failing-CI initial run`).

## 3. Qualitative AX Rubric (`0–8`)

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Diagnostic funnel efficiency | 2 | Ran `start -p dev --compact --json`, received rollback ID, and immediately inspected `RollbackArchive`. |
| 2 | Primitive selection & correlation | 2 | Followed the `v0.2.0` rollback hint directly with `logs --id <id> --text` (multi-line PEM redacted, `standard` preserved). |
| 3 | Token & output discipline | 2 | Minimal 272 B log output and 29,928 total tokens. |
| 4 | Verification & recovery hygiene | 2 | Fixed `api.py`, verified clean `start`, and checked `status` + `git diff`. |

## 4. Product & Skill Gaps Observed

- `45a925b` rollback error hint worked cleanly on first try.
