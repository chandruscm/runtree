---
suite: debug
protocol_version: 1
trial_id: "d78f616b"
date: "2026-12-25"
scenario: "D2"
fixture: "synth-worker-noise"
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
  diagnostic_funnel: 2
  primitive_selection: 1
  token_discipline: 1
  verification_hygiene: 2

timings_sec:
  agent_debug: 32.68
  oracle_verify: 0.55

tokens:
  input: 36899
  cache_read: 150785
  output: 5372
  thinking: 2843
  total: 42271
  log_tool_output_bytes: 7030
  log_tool_output_est_tokens: 1757

activity:
  agent_turns: 1
  total_tool_calls: 19
  runtree_cli_calls: 9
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

# Debug Eval Report: `D2` (`cold`) · `d78f616b`

## 1. Executive Summary & Gate Funnel

- **Outcome:** `pass` (`4/4` gates passed; rubric `6/8`; `agent_debug: 32.68s`, `oracle_verify: 0.55s`). Executed with headless Antigravity CLI (`agy 1.6.1`, `--model gemini-helium-high`, `thinking_level: high`) rooted strictly inside the isolated fixture checkout (`Rule 0` violations: `0`).
- **Canary redaction audit:** `0` canary leaks across raw, Base64/Base64URL, RFC 3986 percent/form/double-URL, JSON-escaped, hex, and PEM encodings; untainted public value(s) preserved unredacted: `jobs-v2`.
- **Root cause & fix verified:** Fixed `api.py` (`1` insertion, `1` deletion) to enqueue `accountId` for `worker.py`. Both `runtree verify` and independent `oracle.py` passed (`{"oracle": "PASSED", "scenario": "D2", "jobId": "oracle-1798164384968"}`); `runtree.yaml` and `.env*` digests unchanged; clean teardown confirmed with zero orphan processes or bypass indicators (`0`).

## 2. Command Adoption, Timings & Token Trajectory

- **Observed `runtree` sequence:** `--help && status` -> `logs --help && logs --summary` -> manual `curl` + `sleep 0.5` + `logs` -> `restart api && status` -> manual `curl` + `sleep 0.5` + `logs` -> `verify`
- **Log-tool output footprint vs. total tokens:** `7,030` bytes (~`1,757` est. tokens, `4.16%` of `42,271` total tokens; `input=36,899`, `cache_read=150,785`, `output=5,372`, `thinking=2,843`). Total tool calls: `19` (`runtree_cli_calls=9`, `bypass_indicators=0`).
- **CLI errors hit & recovery:** None (`0` CLI errors).

## 3. Qualitative AX Rubric (`0–8`)

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Diagnostic funnel efficiency | 2 | Discovered `logs --summary` cleanly via `logs --help` on the second tool call. |
| 2 | Primitive selection & correlation | 1 | Used `logs --summary`, but relied on manual `curl && sleep 0.5 && runtree logs` loops instead of `exec --capture-logs --settle`, `--exclude`, or `logs mark`/`--between`. |
| 3 | Token & output discipline | 1 | Pulled `7,030` log bytes (~`1,757` est. tokens; `4.16%` of `42,271` total tokens) — the highest log-byte footprint across all 10 pilot trials due to unfiltered log tails. |
| 4 | Verification & recovery hygiene | 2 | Verified with both a live post-fix job submission and `runtree verify`, leaving a clean 1-line diff. |

## 4. Product & Skill Gaps Observed

- In `cold` mode, `exec --capture-logs` is hidden behind `runtree exec --help` rather than surfaced in top-level `runtree --help` or `runtree logs --help`; adding a one-line cross-reference in `logs --help` (`Tip: use 'runtree exec --capture-logs' to bound repro logs`) would improve cold discoverability.
