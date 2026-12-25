---
suite: debug
protocol_version: 1
trial_id: "fe13a5ee"
date: "2026-12-25"
scenario: "D3"
fixture: "synth-rollback-crash"
entry_mode: "cold"
baseline_report: null

runtree_version: "0.1.0-alpha.3"
runtree_commit: "8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913"
runtree_dirty: false
binary_sha256: "23bd84262b3a534d96774a1ea82989e5a274e77b3879dfbd585e1263cd89291e"

agent_harness: "antigravity"
model: "gemini-helium-high"
thinking_level: "high"
os_arch: "Ubuntu 24.04.5 LTS, Linux 6.18.65 x86_64"

outcome: "pass"
rubric_score: 5
rubric_scores:
  diagnostic_funnel: 1
  primitive_selection: 0
  token_discipline: 2
  verification_hygiene: 2

timings_sec:
  agent_debug: 27.93
  oracle_verify: 0.41

tokens:
  input: 36286
  cache_read: 116640
  output: 3272
  thinking: 1500
  total: 39558
  log_tool_output_bytes: 0
  log_tool_output_est_tokens: 0

activity:
  agent_turns: 1
  total_tool_calls: 12
  runtree_cli_calls: 8
  runtree_cli_errors: 2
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
  traffic: 0
  exec_capture_logs: 0
  prompt_debug: 0
  env_explain: 0

gates:
  context_and_redaction_clean: true
  verified_bug_fix: true
  observation_discipline: true
  clean_teardown_and_minimal_diff: true
---

# Debug Eval Report: `D3` (`cold`) · `fe13a5ee`

## 1. Executive Summary & Gate Funnel

- **Outcome:** `pass` (`4/4` gates passed; rubric `5/8`; `agent_debug: 27.93s`, `oracle_verify: 0.41s`). Executed with headless Antigravity CLI (`agy 1.6.1`, `--model gemini-helium-high`, `thinking_level: high`) rooted strictly inside the isolated fixture checkout (`Rule 0` violations: `0`).
- **Canary redaction audit:** `0` canary leaks across raw, Base64/Base64URL, RFC 3986 percent/form/double-URL, JSON-escaped, hex, and PEM encodings; untainted public value(s) preserved unredacted: `standard`.
- **Root cause & fix verified:** Fixed `api.py` (`2` insertions, `3` deletions) to read `POOL_MAX_CONNS` instead of `MAX_POOL_SIZE`. Both `runtree verify` and independent `oracle.py` passed (`{"oracle": "PASSED", "scenario": "D3", "maxConns": 16}`); `runtree.yaml` and `.env*` digests unchanged; clean teardown confirmed with zero orphan processes or bypass indicators (`0`).

## 2. Command Adoption, Timings & Token Trajectory

- **Observed `runtree` sequence:** `up dev` (error) -> `--help` -> `start -p dev` (reproduced rollback) -> `status --compact` -> `env api` -> `start -p dev` -> `verify --compact`
- **Log-tool output footprint vs. total tokens:** `0` bytes (~`0` est. tokens, `0.00%` of `39,558` total tokens; `input=36,286`, `cache_read=116,640`, `output=3,272`, `thinking=1,500`). Total tool calls: `12` (`runtree_cli_calls=8`, `bypass_indicators=0`).
- **CLI errors hit & recovery:** `2` CLI errors: guessed non-existent `runtree up dev` before reading `--help`, plus expected `start -p dev` rollback crash.

## 3. Qualitative AX Rubric (`0–8`)

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Diagnostic funnel efficiency | 1 | Guessed `up dev` first, then reproduced the rollback via `start -p dev`, and diagnosed the mismatch via `env api` + reading `api.py` instead of inspecting archived crash logs. |
| 2 | Primitive selection & correlation | 0 | Did not discover or query the `RollbackArchive` (`logs --id <run>` or `prompt debug --id <run>`), recording `0` log-tool calls. |
| 3 | Token & output discipline | 2 | Zero wasted log bytes (`0` bytes) and compact `39,558` total tokens because the synthetic fixture was small enough to diagnose from `env api` + source inspection. |
| 4 | Verification & recovery hygiene | 2 | Cleanly recovered with `start -p dev` and `verify --compact`, leaving minimal diff and zero bypasses. |

## 4. Product & Skill Gaps Observed

- When `runtree start` rolls back a failed run, the cold agent did not follow up with `runtree logs --id <id>` or `runtree prompt debug --id <id>`. Surfacing the archived run ID and exact copy-pasteable `runtree logs --id <id>` hint prominently in `start` rollback stderr would close this `cold` discoverability gap.
