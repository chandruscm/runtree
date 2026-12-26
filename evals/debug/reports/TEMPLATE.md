---
suite: debug
protocol_version: 1
trial_id: "<8-hex-id>"
date: "YYYY-MM-DD"
scenario: "D1"
fixture: "synth-proxy-500"
entry_mode: "guided" # guided | cold
baseline_report: null

runtree_version: "0.2.0"
runtree_commit: "<full-40-char-sha>"
runtree_dirty: false
binary_sha256: "<sha256>"

agent_harness: "antigravity"
model: "<exact-model>"
thinking_level: "high"
os_arch: "<os-arch>"

outcome: "pass" # pass | fail | partial | blocked | invalid
rubric_score: 8 # 0..8 or null
rubric_scores:
  diagnostic_funnel: 2
  primitive_selection: 2
  token_discipline: 2
  verification_hygiene: 2

timings_sec:
  agent_debug: 0.0
  oracle_verify: 0.0

tokens:
  input: null
  cache_read: null
  output: null
  thinking: null
  total: null
  log_tool_output_bytes: 0
  log_tool_output_est_tokens: 0

activity:
  agent_turns: 1
  total_tool_calls: 0
  runtree_cli_calls: 0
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

# Debug Eval Report: `<scenario>` (`<entry_mode>`) · `<trial_id>`

## 1. Executive Summary & Gate Funnel

- **Outcome:**
- **Canary redaction audit:** (`0` leaks; untainted public values preserved)
- **Root cause & fix verified:** (`runtree verify` + `oracle.py`)

## 2. Command Adoption, Timings & Token Trajectory

- **Observed `runtree` sequence:**
- **Log-tool output footprint vs. total tokens:**
- **CLI errors hit & recovery:**

## 3. Qualitative AX Rubric (`0–8`)

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Diagnostic funnel efficiency | | |
| 2 | Primitive selection & correlation | | |
| 3 | Token & output discipline | | |
| 4 | Verification & recovery hygiene | | |

## 4. Product & Skill Gaps Observed

- Document concrete gaps in CLI `--help`, error hints, `SKILL.md`, `AGENTS.md`, or `prompt debug`.
