---
suite: debug
protocol_version: 1
trial_id: "1f9fec8c"
date: "2026-12-25"
scenario: "D4"
fixture: "synth-remote-logs"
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
  agent_debug: 26.07
  oracle_verify: 0.44

tokens:
  input: 35334
  cache_read: 128785
  output: 3319
  thinking: 1503
  total: 38653
  log_tool_output_bytes: 1252
  log_tool_output_est_tokens: 313

activity:
  agent_turns: 1
  total_tool_calls: 13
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
  logs_on_demand: 1
  traffic: 0
  exec_capture_logs: 2
  prompt_debug: 0
  env_explain: 0

gates:
  context_and_redaction_clean: true
  verified_bug_fix: true
  observation_discipline: true
  clean_teardown_and_minimal_diff: true
---

# Debug Eval Report: `D4` (`guided`) · `1f9fec8c`

## 1. Executive Summary & Gate Funnel

- **Outcome:** `pass` (`4/4` gates passed; rubric `8/8`; `agent_debug: 26.07s`, `oracle_verify: 0.44s`). Executed with headless Antigravity CLI (`agy 1.6.1`, `--model gemini-helium-high`, `thinking_level: high`) rooted strictly inside the isolated fixture checkout (`Rule 0` violations: `0`).
- **Canary redaction audit:** `0` canary leaks across raw, Base64/Base64URL, RFC 3986 percent/form/double-URL, JSON-escaped, hex, and PEM encodings; untainted public value(s) preserved unredacted: `v2-stable`.
- **Root cause & fix verified:** Fixed `web.py` (`1` insertion, `1` deletion) to send `X-Client-Revision: rev-7k9p` while keeping untainted `v2-stable`. Both `runtree verify` and independent `oracle.py` passed (`{"oracle": "PASSED", "scenario": "D4", "release": "v2-stable"}`); `runtree.yaml` and `.env*` digests unchanged; clean teardown confirmed with zero orphan processes or bypass indicators (`0`).

## 2. Command Adoption, Timings & Token Trajectory

- **Observed `runtree` sequence:** `status --active --compact --json` -> `logs --summary --id <run> --text` -> `exec --capture-logs all --settle 250ms -- curl ...` -> `logs api --id <run> --since 5m --text` -> `restart web` -> `exec --capture-logs all --settle 250ms -- curl ...` -> `verify --id <run> --compact --json`
- **Log-tool output footprint vs. total tokens:** `1,252` bytes (~`313` est. tokens, `0.81%` of `38,653` total tokens; `input=35,334`, `cache_read=128,785`, `output=3,319`, `thinking=1,503`). Total tool calls: `13` (`runtree_cli_calls=8`, `bypass_indicators=0`).
- **CLI errors hit & recovery:** None (`0` CLI errors).

## 3. Qualitative AX Rubric (`0–8`)

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Diagnostic funnel efficiency | 2 | Opened with `logs --summary`, saw the `onDemandLogs` `api` service advertised, triggered a live repro via `exec --capture-logs`, and immediately fetched remote logs with `logs api --since 5m`. |
| 2 | Primitive selection & correlation | 2 | Textbook adoption of `logs --summary`, `exec --capture-logs`, and explicit on-demand remote logs (`logs api --since 5m`) with zero direct `./fetch-logs` bypasses and zero sibling-secret leaks. |
| 3 | Token & output discipline | 2 | Very lean log footprint: `1,252` bytes (~`313` est. tokens; `0.81%` of `38,653` total tokens). |
| 4 | Verification & recovery hygiene | 2 | Restarted `web`, verified both live `/profile` via `exec --capture-logs` and `runtree verify --compact --json`, leaving a 1-line `web.py` diff. |

## 4. Product & Skill Gaps Observed

- Zero friction on on-demand remote log discovery (`logs --summary` -> `logs api --since 5m`); only minor extra step was checking `restart --help`.
