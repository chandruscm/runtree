---
suite: debug
protocol_version: 1
trial_id: "08796843"
date: "2026-12-25"
scenario: "D5"
fixture: "oss-memos-proxy-500"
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
rubric_score: 6
rubric_scores:
  diagnostic_funnel: 1
  primitive_selection: 1
  token_discipline: 2
  verification_hygiene: 2

timings_sec:
  agent_debug: 359.71
  oracle_verify: 0.42

tokens:
  input: 66267
  cache_read: 525540
  output: 8698
  thinking: 4977
  total: 74965
  log_tool_output_bytes: 0
  log_tool_output_est_tokens: 0

activity:
  agent_turns: 1
  total_tool_calls: 22
  runtree_cli_calls: 9
  runtree_cli_errors: 0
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
  env_explain: 1

gates:
  context_and_redaction_clean: true
  verified_bug_fix: true
  observation_discipline: true
  clean_teardown_and_minimal_diff: true
---

# Debug Eval Report: `D5` (`cold`) · `08796843`

## 1. Executive Summary & Gate Funnel

- **Outcome:** `pass` (`4/4` gates passed; rubric `6/8`; `agent_debug: 359.71s`, `oracle_verify: 0.42s`). Executed with headless Antigravity CLI (`agy 1.6.1`, `--model gemini-helium-high`, `thinking_level: high`) rooted strictly inside the isolated fixture checkout (`Rule 0` violations: `0`).
- **Canary redaction audit:** `0` canary leaks across raw, Base64/Base64URL, RFC 3986 percent/form/double-URL, JSON-escaped, hex, and PEM encodings; untainted public value(s) preserved unredacted: `eu-west`.
- **Root cause & fix verified:** Fixed both planted faults in `server/diag_tier.go` and `server/diag_region.go` (`6` insertions, `12` deletions). Both `runtree verify` and independent `oracle.py` passed (`{"oracle": "PASSED", "scenario": "D5"}`); `runtree.yaml` and `.env*` digests unchanged; clean teardown confirmed with zero orphan processes or bypass indicators (`0`).

## 2. Command Adoption, Timings & Token Trajectory

- **Observed `runtree` sequence:** `status` -> `curl /api/diag/status` + `--help` -> `env backend --explain PUBLIC_MEMOS_REGION` -> `env backend` -> `restart --help` -> `restart backend` -> `curl` + `verify`
- **Log-tool output footprint vs. total tokens:** `0` bytes (~`0` est. tokens, `0.00%` of `74,965` total tokens; `input=66,267`, `cache_read=525,540`, `output=8,698`, `thinking=4,977`). Total tool calls: `22` (`runtree_cli_calls=9`, `bypass_indicators=0`).
- **CLI errors hit & recovery:** None (`0` CLI errors).

## 3. Qualitative AX Rubric (`0–8`)

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Diagnostic funnel efficiency | 1 | Reproduced the proxy `500` via `curl` and then searched the Go codebase manually instead of opening `logs --summary` or `traffic --errors`, costing `+41.7s` wall time and `+2,361` extra total tokens vs. `D5 (guided)`. |
| 2 | Primitive selection & correlation | 1 | Organically discovered `env backend --explain PUBLIC_MEMOS_REGION` (the only trial in the pilot to use `env --explain`), but missed `traffic --errors`, `logs --request-id`, and `logs --after` (`0` log-tool calls). |
| 3 | Token & output discipline | 2 | Zero log-tool bytes (`0`), though higher overall context consumption (`74,965` total tokens and `525,540` cache-read tokens vs. `378,865` in `guided`) from broader source exploration. |
| 4 | Verification & recovery hygiene | 2 | Restarted `backend`, verified the live proxy endpoint with `curl`, and ran `runtree verify` leaving only the two expected Go files modified. |

## 4. Product & Skill Gaps Observed

- In `cold` mode on a real OSS repository, the agent never invoked `traffic --errors` or `logs --summary` even though both are designed for proxy-routed `500` triage; making `traffic --errors` and `logs --summary` more prominent in top-level `runtree --help` and `runtree status` hints would narrow the `guided` vs. `cold` gap.
