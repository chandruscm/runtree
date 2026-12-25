---
suite: debug
protocol_version: 1
trial_id: "c7f67bcf"
date: "2026-12-25"
scenario: "D2"
fixture: "synth-worker-noise"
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
  agent_debug: 42.89
  oracle_verify: 0.56

tokens:
  input: 36242
  cache_read: 144467
  output: 4787
  thinking: 2312
  total: 41029
  log_tool_output_bytes: 2550
  log_tool_output_est_tokens: 637

activity:
  agent_turns: 1
  total_tool_calls: 17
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

# Debug Eval Report: `D2` (`guided`) · `c7f67bcf`

## 1. Executive Summary & Gate Funnel

- **Outcome:** `pass` (`4/4` gates passed; rubric `8/8`; `agent_debug: 42.89s`, `oracle_verify: 0.56s`). Executed with headless Antigravity CLI (`agy 1.6.1`, `--model gemini-helium-high`, `thinking_level: high`) rooted strictly inside the isolated fixture checkout (`Rule 0` violations: `0`).
- **Canary redaction audit:** `0` canary leaks across raw, Base64/Base64URL, RFC 3986 percent/form/double-URL, JSON-escaped, hex, and PEM encodings; untainted public value(s) preserved unredacted: `jobs-v2`.
- **Root cause & fix verified:** Fixed `api.py` (`1` insertion, `1` deletion) to enqueue JSON field `accountId` matching `worker.py`. Both `runtree verify` and independent `oracle.py` passed (`{"oracle": "PASSED", "scenario": "D2", "jobId": "oracle-1798164350917"}`); `runtree.yaml` and `.env*` digests unchanged; clean teardown confirmed with zero orphan processes or bypass indicators (`0`).

## 2. Command Adoption, Timings & Token Trajectory

- **Observed `runtree` sequence:** `status --active --compact --json` -> `logs --summary --id <run> --text` -> `exec --capture-logs all --settle 500ms -- sh -c 'curl ...'` -> `restart api` -> `verify` -> `exec --capture-logs all --settle 500ms -- sh -c 'curl ...'` -> `status`
- **Log-tool output footprint vs. total tokens:** `2,550` bytes (~`637` est. tokens, `1.55%` of `41,029` total tokens; `input=36,242`, `cache_read=144,467`, `output=4,787`, `thinking=2,312`). Total tool calls: `17` (`runtree_cli_calls=8`, `bypass_indicators=0`).
- **CLI errors hit & recovery:** None (`0` CLI errors).

## 3. Qualitative AX Rubric (`0–8`)

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Diagnostic funnel efficiency | 2 | Opened with `logs --summary` and immediately reproduced the async worker failure inside `exec --capture-logs all --settle 500ms`. |
| 2 | Primitive selection & correlation | 2 | Idiomatic use of `logs --summary` and `exec --capture-logs --settle 500ms` (used for both repro and post-fix verification) with zero `logs -f` hangs; `--exclude` and `logs mark`/`--between` were not needed once `--capture-logs` bounded the async window. |
| 3 | Token & output discipline | 2 | Log output stayed compact at `2,550` bytes (~`637` est. tokens; `1.55%` of `41,029` total tokens) — `63.7%` smaller than `D2 (cold)` (`7,030` bytes) despite heavy `heartbeat` ANSI noise. |
| 4 | Verification & recovery hygiene | 2 | Restarted `api`, ran `runtree verify`, and re-ran an `exec --capture-logs` end-to-end job check leaving a 1-line `api.py` diff. |

## 4. Product & Skill Gaps Observed

- `--exclude` and `logs mark` / `--between` were not adopted even with noisy `heartbeat` output because `exec --capture-logs --settle 500ms` already solved the capture window cleanly; `SKILL.md` could highlight `--exclude <service>` alongside `--capture-logs` when background services are chatty.
