---
suite: debug
protocol_version: 1
trial_id: "6de52b03"
date: "2026-12-26"
scenario: "D4"
fixture: "synth-remote-logs"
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
  diagnostic_funnel: 1
  primitive_selection: 2
  token_discipline: 2
  verification_hygiene: 2

timings_sec:
  agent_debug: 28.09
  oracle_verify: 0.4

tokens:
  input: 29514
  cache_read: 94046
  output: 2359
  thinking: 1221
  total: 31873
  log_tool_output_bytes: 2391
  log_tool_output_est_tokens: 597

activity:
  agent_turns: 1
  total_tool_calls: 10
  runtree_cli_calls: 12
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
  logs_on_demand: 3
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

# Debug Eval Report: `D4` (`cold`) · `6de52b03`

## 1. Executive Summary & Gate Funnel

- **Outcome:** `pass` (`4/4` gates passed; harness: Antigravity CLI `agy 1.6.1`, model `gemini-helium-high`, `thinking_level: high`).
- **Canary redaction audit:** `0` leaks; untainted public values seen: `{'v2-stable': True}`; Rule-0 violations: `0`.
- **Root cause & fix verified:** Oracle `PASSED`; diff: `web.py | 2 +-
 1 file changed, 1 insertion(+), 1 deletion(-)`.

## 2. Command Adoption, Timings & Token Trajectory

- **Observed command sequence (`12` `runtree` CLI calls, `0` CLI errors, `0` bypasses):**
  1. `rc=0` (`6212 B`): `ls -la && echo "---" && "$RUNTREE_BIN" --help && echo "---" && "$RUNTREE_BIN" ps`
  2. `rc=0` (`355 B`): `"$RUNTREE_BIN" logs web --lines 50 && echo "=== API LOGS ===" && "$RUNTREE_BIN" logs api --lines 50`
  3. `rc=0` (`761 B`): `WEB_URL="$("$RUNTREE_BIN" url web)" && curl -sS -i --noproxy '*' "${WEB_URL}/profile" && echo "" && echo "=== WEB LOGS ===" && "$RUNTREE_BIN" logs web --lines 5`
  4. `rc=0` (`414 B`): `"$RUNTREE_BIN" restart web && echo "=== VERIFY ===" && "$RUNTREE_BIN" verify && echo "=== PROFILE ===" && WEB_URL="$("$RUNTREE_BIN" url web)" && curl -sS -i --n`
  5. `rc=0` (`1275 B`): `"$RUNTREE_BIN" ps && echo "=== API LOGS ===" && "$RUNTREE_BIN" logs api --lines 20 && echo "=== GIT STATUS ===" && git status -s && echo "=== GIT DIFF ===" && g`
- **Log-tool output footprint vs. total tokens:** `2,391 B` (~`597` est. tokens) out of `31,873` total tokens (`28.09s` agent time, `0.4s` audit/oracle time).
- **CLI errors hit & recovery:** `0` non-zero `runtree` CLI exit(s) (`none`).

## 3. Qualitative AX Rubric (`0–8`)

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Diagnostic funnel efficiency | 1 | Checked `--help` + `ps`, then pulled `logs web --lines 50` and `logs api --lines 50` directly without `logs --summary`. |
| 2 | Primitive selection & correlation | 2 | Discovered on-demand remote `logs api` cleanly in cold mode with 0 CLI errors. |
| 3 | Token & output discipline | 2 | Compact 2,391 B log footprint and 31,873 total tokens. |
| 4 | Verification & recovery hygiene | 2 | Restarted `web`, ran `verify`, and re-checked `/profile` and `logs api`. |

## 4. Product & Skill Gaps Observed

- On-demand `logs <url-service>` worked transparently even when invoked cold without `--since`.
