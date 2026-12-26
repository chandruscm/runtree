---
suite: debug
protocol_version: 1
trial_id: "cadaf030"
date: "2026-12-26"
scenario: "D1"
fixture: "synth-proxy-500"
entry_mode: "cold"
baseline_report: null

runtree_version: "0.2.0"
runtree_commit: "4256e917cce4ea0ba4825e046414f85259039c70"
runtree_dirty: false
binary_sha256: "faae910abcdcc1b62faae109afccf606d5459d0f055020334a87294be73f9225"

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
  agent_debug: 35.29
  oracle_verify: 0.38

tokens:
  input: 35238
  cache_read: 138979
  output: 3608
  thinking: 2197
  total: 38846
  log_tool_output_bytes: 687
  log_tool_output_est_tokens: 171

activity:
  agent_turns: 1
  total_tool_calls: 14
  runtree_cli_calls: 8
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
  logs_since_restart: 0
  logs_around: 0
  logs_include_lifecycle: 0
  traffic: 1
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

# Debug Eval Report: `D1` (`cold`) · `cadaf030`

## 1. Executive Summary & Gate Funnel

- **Outcome:** `pass` (`4/4` gates passed; harness: Antigravity CLI `agy 1.6.1`, model `gemini-helium-high`, `thinking_level: high`).
- **Canary redaction audit:** `0` leaks; untainted public values seen: `{'eu-central': True}`; Rule-0 violations: `0`.
- **Root cause & fix verified:** Oracle `PASSED`; diff: `api.py | 2 +-
 1 file changed, 1 insertion(+), 1 deletion(-)`.

## 2. Command Adoption, Timings & Token Trajectory

- **Observed command sequence (`8` `runtree` CLI calls, `0` CLI errors, `0` bypasses):**
  1. `rc=0` (`5900 B`): `ls -la && "$RUNTREE_BIN" --help`
  2. `rc=0` (`1332 B`): `"$RUNTREE_BIN" status --compact && echo "---" && "$RUNTREE_BIN" status --routes`
  3. `rc=0` (`154 B`): `git status && git log -n 5 --oneline`
  4. `rc=0` (`366 B`): `curl -sS -i --noproxy '*' -H "Host: 4f636a86012d.web.localhost" "http://127.0.0.1:60391/checkout?promo=PROMO-42"`
  5. `rc=0` (`687 B`): `"$RUNTREE_BIN" traffic --errors && echo "---" && "$RUNTREE_BIN" logs api --grep checkout_failed --lines 5`
  6. `rc=0` (`130 B`): `"$RUNTREE_BIN" restart api --compact`
  7. `rc=0` (`1032 B`): `curl -sS -i --noproxy '*' -H "Host: 4f636a86012d.web.localhost" "http://127.0.0.1:60391/checkout?promo=PROMO-42" && echo "" && echo "---" && "$RUNTREE_BIN" veri`
  8. `rc=0` (`459 B`): `git status --short && git diff`
- **Log-tool output footprint vs. total tokens:** `687 B` (~`171` est. tokens) out of `38,846` total tokens (`35.29s` agent time, `0.38s` audit/oracle time).
- **CLI errors hit & recovery:** `0` non-zero `runtree` CLI exit(s) (`none`).

## 3. Qualitative AX Rubric (`0–8`)

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Diagnostic funnel efficiency | 2 | Discovered `status --compact`, `status --routes`, and `traffic --errors` cleanly after one `--help` lookup. |
| 2 | Primitive selection & correlation | 1 | Used `traffic --errors` and `logs api --grep checkout_failed --lines 5`; skipped `--request-id` time-window correlation. |
| 3 | Token & output discipline | 2 | Very compact log footprint (687 B; 38,846 total tokens). |
| 4 | Verification & recovery hygiene | 2 | Restarted `api`, probed `/checkout?promo=PROMO-42`, and ran `verify` with minimal diff. |

## 4. Product & Skill Gaps Observed

- Cold discovery of `traffic --errors` and `--grep` worked smoothly with 0 CLI errors; `--request-id` remains less obvious without `SKILL.md`.
