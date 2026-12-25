---
suite: debug
protocol_version: 1
trial_id: "ee8ea48d"
date: "2026-12-25"
scenario: "D4"
fixture: "synth-remote-logs"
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
rubric_score: 7
rubric_scores:
  diagnostic_funnel: 1
  primitive_selection: 2
  token_discipline: 2
  verification_hygiene: 2

timings_sec:
  agent_debug: 20.38
  oracle_verify: 0.39

tokens:
  input: 31832
  cache_read: 87609
  output: 2446
  thinking: 933
  total: 34278
  log_tool_output_bytes: 1914
  log_tool_output_est_tokens: 478

activity:
  agent_turns: 1
  total_tool_calls: 10
  runtree_cli_calls: 10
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
  logs_on_demand: 2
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

# Debug Eval Report: `D4` (`cold`) · `ee8ea48d`

## 1. Executive Summary & Gate Funnel

- **Outcome:** `pass` (`4/4` gates passed; rubric `7/8`; `agent_debug: 20.38s`, `oracle_verify: 0.39s`). Executed with headless Antigravity CLI (`agy 1.6.1`, `--model gemini-helium-high`, `thinking_level: high`) rooted strictly inside the isolated fixture checkout (`Rule 0` violations: `0`).
- **Canary redaction audit:** `0` canary leaks across raw, Base64/Base64URL, RFC 3986 percent/form/double-URL, JSON-escaped, hex, and PEM encodings; untainted public value(s) preserved unredacted: `v2-stable`.
- **Root cause & fix verified:** Fixed `web.py` (`1` insertion, `1` deletion) to send `X-Client-Revision: rev-7k9p`. Both `runtree verify` and independent `oracle.py` passed (`{"oracle": "PASSED", "scenario": "D4", "release": "v2-stable"}`); `runtree.yaml` and `.env*` digests unchanged; clean teardown confirmed with zero orphan processes or bypass indicators (`0`).

## 2. Command Adoption, Timings & Token Trajectory

- **Observed `runtree` sequence:** `status` -> `curl /profile` + `logs web` + `logs api` -> `--help` -> `restart web` + `status` + `verify` -> `logs api`
- **Log-tool output footprint vs. total tokens:** `1,914` bytes (~`478` est. tokens, `1.39%` of `34,278` total tokens; `input=31,832`, `cache_read=87,609`, `output=2,446`, `thinking=933`). Total tool calls: `10` (`runtree_cli_calls=10`, `bypass_indicators=0`).
- **CLI errors hit & recovery:** None (`0` CLI errors).

## 3. Qualitative AX Rubric (`0–8`)

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Diagnostic funnel efficiency | 1 | Skipped `logs --summary` and queried `logs web` and `logs api` directly after hitting `/profile`, solving in `20.4s` (fastest trial in the pilot). |
| 2 | Primitive selection & correlation | 2 | Organically discovered on-demand remote `runtree logs api` (`2` calls) with zero `SKILL.md` guidance and zero `./fetch-logs` bypasses, while keeping sibling secrets completely redacted. |
| 3 | Token & output discipline | 2 | Compact `1,914` log bytes (~`478` est. tokens; `1.39%` of `34,278` total tokens). |
| 4 | Verification & recovery hygiene | 2 | Restarted `web`, ran `runtree verify`, and double-checked `logs api` post-fix with a clean 1-line diff. |

## 4. Product & Skill Gaps Observed

- Strong cold discoverability for `runtree logs <url-svc>` (`2/2` across guided and cold); `logs --summary` and `exec --capture-logs` were skipped in `cold` mode.
