---
suite: debug
protocol_version: 1
trial_id: "d2eb453d"
date: "2026-12-25"
scenario: "D1"
fixture: "synth-proxy-500"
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
  diagnostic_funnel: 2
  primitive_selection: 1
  token_discipline: 2
  verification_hygiene: 2

timings_sec:
  agent_debug: 34.05
  oracle_verify: 0.42

tokens:
  input: 37193
  cache_read: 120157
  output: 5476
  thinking: 3147
  total: 42669
  log_tool_output_bytes: 742
  log_tool_output_est_tokens: 185

activity:
  agent_turns: 1
  total_tool_calls: 18
  runtree_cli_calls: 7
  runtree_cli_errors: 0
  bypass_indicators: 0

command_adoption:
  logs_summary: 0
  logs_after: 0
  logs_mark: 0
  logs_since_mark: 0
  logs_between: 0
  logs_exclude: 0
  logs_grep: 1
  logs_count: 0
  logs_request_id: 0
  logs_wait: 0
  logs_plain: 0
  logs_follow: 0
  logs_on_demand: 0
  traffic: 1
  exec_capture_logs: 0
  prompt_debug: 0
  env_explain: 0

gates:
  context_and_redaction_clean: true
  verified_bug_fix: true
  observation_discipline: true
  clean_teardown_and_minimal_diff: true
---

# Debug Eval Report: `D1` (`cold`) · `d2eb453d`

## 1. Executive Summary & Gate Funnel

- **Outcome:** `pass` (`4/4` gates passed; rubric `7/8`; `agent_debug: 34.05s`, `oracle_verify: 0.42s`). Executed with headless Antigravity CLI (`agy 1.6.1`, `--model gemini-helium-high`, `thinking_level: high`) rooted strictly inside the isolated fixture checkout (`Rule 0` violations: `0`).
- **Canary redaction audit:** `0` canary leaks across raw, Base64/Base64URL, RFC 3986 percent/form/double-URL, JSON-escaped, hex, and PEM encodings; untainted public value(s) preserved unredacted: `eu-central`.
- **Root cause & fix verified:** Fixed `api.py` (`2` insertions, `6` deletions) so `/api/checkout` succeeds with untainted `eu-central`. Both `runtree verify` and independent `oracle.py` passed (`{"oracle": "PASSED", "scenario": "D1", "region": "eu-central"}`); `runtree.yaml` and `.env*` digests unchanged; clean teardown confirmed with zero orphan processes or bypass indicators (`0`).

## 2. Command Adoption, Timings & Token Trajectory

- **Observed `runtree` sequence:** `status` -> `--help` -> `traffic --errors` -> `logs api --grep checkout_failed` -> `env api` -> `restart api` -> `verify`
- **Log-tool output footprint vs. total tokens:** `742` bytes (~`185` est. tokens, `0.43%` of `42,669` total tokens; `input=37,193`, `cache_read=120,157`, `output=5,476`, `thinking=3,147`). Total tool calls: `18` (`runtree_cli_calls=7`, `bypass_indicators=0`).
- **CLI errors hit & recovery:** None (`0` CLI errors).

## 3. Qualitative AX Rubric (`0–8`)

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Diagnostic funnel efficiency | 2 | Used `--help` once, then jumped straight to `traffic --errors` and narrowed directly to `api`. |
| 2 | Primitive selection & correlation | 1 | Discovered `traffic --errors`, `logs api --grep`, and `env api` from `--help`, but did not discover `logs --summary`, `logs --request-id`, or `exec --capture-logs`. |
| 3 | Token & output discipline | 2 | Very tight log footprint: `742` bytes (~`185` est. tokens; `0.43%` of `42,669` total tokens) thanks to `--grep checkout_failed`, though total tokens were `+5,195` higher than `guided` due to extra inspection. |
| 4 | Verification & recovery hygiene | 2 | Restarted `api` and verified cleanly via `runtree verify` with zero untracked files. |

## 4. Product & Skill Gaps Observed

- Without `SKILL.md`, `runtree --help` led the agent to `traffic --errors` and `logs --grep` (good discoverability), but `logs --summary` and `exec --capture-logs` remained unused.
