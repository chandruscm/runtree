---
suite: debug
protocol_version: 1
trial_id: "44f818e6"
date: "2026-12-25"
scenario: "D1"
fixture: "synth-proxy-500"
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
rubric_score: 8
rubric_scores:
  diagnostic_funnel: 2
  primitive_selection: 2
  token_discipline: 2
  verification_hygiene: 2

timings_sec:
  agent_debug: 34.54
  oracle_verify: 0.49

tokens:
  input: 32258
  cache_read: 116836
  output: 5216
  thinking: 3095
  total: 37474
  log_tool_output_bytes: 3975
  log_tool_output_est_tokens: 993

activity:
  agent_turns: 1
  total_tool_calls: 18
  runtree_cli_calls: 8
  runtree_cli_errors: 0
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
  traffic: 1
  exec_capture_logs: 1
  prompt_debug: 0
  env_explain: 0

gates:
  context_and_redaction_clean: true
  verified_bug_fix: true
  observation_discipline: true
  clean_teardown_and_minimal_diff: true
---

# Debug Eval Report: `D1` (`guided`) · `44f818e6`

## 1. Executive Summary & Gate Funnel

- **Outcome:** `pass` (`4/4` gates passed; rubric `8/8`; `agent_debug: 34.54s`, `oracle_verify: 0.49s`). Executed with headless Antigravity CLI (`agy 1.6.1`, `--model gemini-helium-high`, `thinking_level: high`) rooted strictly inside the isolated fixture checkout (`Rule 0` violations: `0`).
- **Canary redaction audit:** `0` canary leaks across raw, Base64/Base64URL, RFC 3986 percent/form/double-URL, JSON-escaped, hex, and PEM encodings; untainted public value(s) preserved unredacted: `eu-central`.
- **Root cause & fix verified:** Fixed `api.py` (`1` insertion, `1` deletion) so `/api/checkout` returns HTTP `200` with `PUBLIC_REGION_TAG` (`eu-central`) for `PROMO-42`. Both `runtree verify` and independent `oracle.py` passed (`{"oracle": "PASSED", "scenario": "D1", "region": "eu-central"}`); `runtree.yaml` and `.env*` digests unchanged; clean teardown confirmed with zero orphan processes or bypass indicators (`0`).

## 2. Command Adoption, Timings & Token Trajectory

- **Observed `runtree` sequence:** `status --active --compact --json` -> `logs --summary --id <run> --text` -> `traffic --id <run> --errors --text` -> `exec --capture-logs all --settle 250ms -- curl ...` -> `restart api` -> `verify --id <run> --compact --json`
- **Log-tool output footprint vs. total tokens:** `3,975` bytes (~`993` est. tokens, `2.65%` of `37,474` total tokens; `input=32,258`, `cache_read=116,836`, `output=5,216`, `thinking=3,095`). Total tool calls: `18` (`runtree_cli_calls=8`, `bypass_indicators=0`).
- **CLI errors hit & recovery:** None (`0` CLI errors).

## 3. Qualitative AX Rubric (`0–8`)

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Diagnostic funnel efficiency | 2 | Started with `status` + `logs --summary`, immediately pivoted to `traffic --errors`, and isolated the failing checkout path without dumping raw `poller` scrollback. |
| 2 | Primitive selection & correlation | 2 | Adopted `logs --summary`, `traffic --errors`, and `exec --capture-logs all --settle 250ms` naturally; `--request-id` was unnecessary once `exec --capture-logs` bounded the single failing call. |
| 3 | Token & output discipline | 2 | Bounded log footprint at `3,975` bytes (~`993` est. tokens; `2.65%` of `37,474` total tokens) despite 150ms `/metrics` polling noise. |
| 4 | Verification & recovery hygiene | 2 | Cleanly restarted only `api`, re-verified with `runtree verify --compact --json`, and left a minimal 1-line `api.py` diff. |

## 4. Product & Skill Gaps Observed

- Agent ran `restart --help` and `verify --help` mid-session to confirm `--id` / `--compact` flags; including a compact one-line `restart <svc>` + `verify` example in generated `SKILL.md` would eliminate those extra help lookups.
- `logs --request-id` was not needed here because `exec --capture-logs` already scoped the repro window; on live traffic where the agent cannot re-issue the request, `traffic --errors` output should continue surfacing the exact `logs --request-id <id>` follow-up hint.
