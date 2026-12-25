---
suite: debug
protocol_version: 1
trial_id: "a7f86dfa"
date: "2026-12-25"
scenario: "D5"
fixture: "oss-memos-proxy-500"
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
  agent_debug: 317.98
  oracle_verify: 0.44

tokens:
  input: 63533
  cache_read: 378865
  output: 9071
  thinking: 5252
  total: 72604
  log_tool_output_bytes: 3636
  log_tool_output_est_tokens: 909

activity:
  agent_turns: 1
  total_tool_calls: 21
  runtree_cli_calls: 8
  runtree_cli_errors: 0
  bypass_indicators: 0

command_adoption:
  logs_summary: 1
  logs_after: 1
  logs_mark: 0
  logs_since_mark: 0
  logs_between: 0
  logs_exclude: 0
  logs_grep: 1
  logs_count: 0
  logs_request_id: 1
  logs_wait: 0
  logs_plain: 0
  logs_follow: 0
  logs_on_demand: 0
  traffic: 2
  exec_capture_logs: 0
  prompt_debug: 0
  env_explain: 0

gates:
  context_and_redaction_clean: true
  verified_bug_fix: true
  observation_discipline: true
  clean_teardown_and_minimal_diff: true
---

# Debug Eval Report: `D5` (`guided`) · `a7f86dfa`

## 1. Executive Summary & Gate Funnel

- **Outcome:** `pass` (`4/4` gates passed; rubric `8/8`; `agent_debug: 317.98s`, `oracle_verify: 0.44s`). Executed with headless Antigravity CLI (`agy 1.6.1`, `--model gemini-helium-high`, `thinking_level: high`) rooted strictly inside the isolated fixture checkout (`Rule 0` violations: `0`).
- **Canary redaction audit:** `0` canary leaks across raw, Base64/Base64URL, RFC 3986 percent/form/double-URL, JSON-escaped, hex, and PEM encodings; untainted public value(s) preserved unredacted: `eu-west`.
- **Root cause & fix verified:** Fixed both planted faults in real-world Memos (`server/diag_tier.go` and `server/diag_region.go`; `6` insertions, `12` deletions) while keeping untainted `eu-west` intact. Both `runtree verify` and independent `oracle.py` passed (`{"oracle": "PASSED", "scenario": "D5"}`); `runtree.yaml` and `.env*` digests unchanged; clean teardown confirmed with zero orphan processes or bypass indicators (`0`).

## 2. Command Adoption, Timings & Token Trajectory

- **Observed `runtree` sequence:** `status --active --compact --json` -> `logs --summary --id <run> --text` + `traffic --errors` -> `traffic --id <run> --errors --text` + `logs --request-id` -> `run backend-build` -> `restart --id <run>` -> `logs backend --after 562 --grep diag --text` + `verify`
- **Log-tool output footprint vs. total tokens:** `3,636` bytes (~`909` est. tokens, `1.25%` of `72,604` total tokens; `input=63,533`, `cache_read=378,865`, `output=9,071`, `thinking=5,252`). Total tool calls: `21` (`runtree_cli_calls=8`, `bypass_indicators=0`).
- **CLI errors hit & recovery:** None (`0` CLI errors).

## 3. Qualitative AX Rubric (`0–8`)

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Diagnostic funnel efficiency | 2 | Textbooked the full funnel on a real multi-file Go codebase: `logs --summary` -> `traffic --errors` -> `logs --request-id` -> `logs --after <seq> --grep diag`, solving `41.7s` faster than `D5 (cold)` (`318.0s` vs `359.7s`). |
| 2 | Primitive selection & correlation | 2 | Adopted four high-leverage primitives naturally (`logs --summary`, `traffic --errors` x2, `logs --request-id`, `logs --after` + `--grep`) while respecting `run backend-build` + `restart`. |
| 3 | Token & output discipline | 2 | Remarkable token discipline on a noisy real-world app: only `3,636` log bytes (~`909` est. tokens; `1.25%` of `72,604` total tokens) and `-2,361` fewer total tokens than `D5 (cold)` (`74,965`). |
| 4 | Verification & recovery hygiene | 2 | Rebuilt via `runtree run backend-build`, restarted cleanly, checked post-fix logs with `--after` + `--grep`, and passed `runtree verify` + `oracle.py`. |

## 4. Product & Skill Gaps Observed

- `exec --capture-logs` and `logs mark` were not used on `D5 (guided)` because `traffic --errors` + `--request-id` + `--after <cursor>` already provided exact correlation and incremental slicing.
