---
suite: debug
protocol_version: 1
trial_id: "bdc1b82b"
date: "2026-12-25"
scenario: "D3"
fixture: "synth-rollback-crash"
entry_mode: "guided"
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
rubric_score: 7
rubric_scores:
  diagnostic_funnel: 2
  primitive_selection: 2
  token_discipline: 1
  verification_hygiene: 2

timings_sec:
  agent_debug: 33.55
  oracle_verify: 0.44

tokens:
  input: 37130
  cache_read: 136509
  output: 4527
  thinking: 1871
  total: 41657
  log_tool_output_bytes: 5102
  log_tool_output_est_tokens: 1275

activity:
  agent_turns: 1
  total_tool_calls: 17
  runtree_cli_calls: 9
  runtree_cli_errors: 1
  bypass_indicators: 0

command_adoption:
  logs_summary: 1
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
  prompt_debug: 1
  env_explain: 0

gates:
  context_and_redaction_clean: true
  verified_bug_fix: true
  observation_discipline: true
  clean_teardown_and_minimal_diff: true
---

# Debug Eval Report: `D3` (`guided`) · `bdc1b82b`

## 1. Executive Summary & Gate Funnel

- **Outcome:** `pass` (`4/4` gates passed; rubric `7/8`; `agent_debug: 33.55s`, `oracle_verify: 0.44s`). Executed with headless Antigravity CLI (`agy 1.6.1`, `--model gemini-helium-high`, `thinking_level: high`) rooted strictly inside the isolated fixture checkout (`Rule 0` violations: `0`).
- **Canary redaction audit:** `0` canary leaks across raw, Base64/Base64URL, RFC 3986 percent/form/double-URL, JSON-escaped, hex, and PEM encodings; untainted public value(s) preserved unredacted: `standard`.
- **Root cause & fix verified:** Fixed `api.py` (`2` insertions, `3` deletions) to read `POOL_MAX_CONNS` instead of `MAX_POOL_SIZE` while preserving untainted `standard`. Both `runtree verify` and independent `oracle.py` passed (`{"oracle": "PASSED", "scenario": "D3", "maxConns": 16}`); `runtree.yaml` and `.env*` digests unchanged; clean teardown confirmed with zero orphan processes or bypass indicators (`0`).

## 2. Command Adoption, Timings & Token Trajectory

- **Observed `runtree` sequence:** `status --active` -> `start -p dev` (reproduced rollback) -> `logs --summary --id <run> --text` -> `prompt debug --id <run>` -> `start -p dev` -> `status --id <run>` + `verify`
- **Log-tool output footprint vs. total tokens:** `5,102` bytes (~`1,275` est. tokens, `3.06%` of `41,657` total tokens; `input=37,130`, `cache_read=136,509`, `output=4,527`, `thinking=1,871`). Total tool calls: `17` (`runtree_cli_calls=9`, `bypass_indicators=0`).
- **CLI errors hit & recovery:** `1` expected CLI error (`start -p dev` failed and rolled back before the fix, creating the `RollbackArchive`).

## 3. Qualitative AX Rubric (`0–8`)

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Diagnostic funnel efficiency | 2 | Checked active runs, reproduced the rollback with `start -p dev`, and inspected the archived run ID immediately. |
| 2 | Primitive selection & correlation | 2 | Textbook `RollbackArchive` adoption: queried both `logs --summary --id <run>` and `prompt debug --id <run>` without ever bypassing `runtree` to launch `api.py` directly. |
| 3 | Token & output discipline | 1 | Moderate log footprint (`5,102` bytes / ~`1,275` est. tokens; `3.06%` of `41,657` total tokens) from fetching both `logs --summary` and the full `prompt debug` bundle. |
| 4 | Verification & recovery hygiene | 2 | Restarted cleanly via `start -p dev`, checked live `/health` + `status` + `verify`, and left a minimal `api.py` diff with zero PEM canary leaks. |

## 4. Product & Skill Gaps Observed

- Multi-line 3-line PEM canary redaction held with `0` leaks across both `logs` and `prompt debug` outputs; `prompt debug` is slightly verbose (`~4 KB` combined with `logs --summary`), so a `--compact` option could tighten token usage.
