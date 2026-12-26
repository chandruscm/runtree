---
suite: debug
protocol_version: 1
trial_id: "56f508ca"
date: "2026-12-26"
scenario: "D4"
fixture: "synth-remote-logs"
entry_mode: "guided"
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
rubric_score: 8
rubric_scores:
  diagnostic_funnel: 2
  primitive_selection: 2
  token_discipline: 2
  verification_hygiene: 2

timings_sec:
  agent_debug: 19.45
  oracle_verify: 0.4

tokens:
  input: 27729
  cache_read: 82175
  output: 2668
  thinking: 1426
  total: 30397
  log_tool_output_bytes: 753
  log_tool_output_est_tokens: 188

activity:
  agent_turns: 1
  total_tool_calls: 10
  runtree_cli_calls: 6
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

# Debug Eval Report: `D4` (`guided`) · `56f508ca`

## 1. Executive Summary & Gate Funnel

- **Outcome:** `pass` (`4/4` gates passed; harness: Antigravity CLI `agy 1.6.1`, model `gemini-helium-high`, `thinking_level: high`).
- **Canary redaction audit:** `0` leaks; untainted public values seen: `{'v2-stable': True}`; Rule-0 violations: `0`.
- **Root cause & fix verified:** Oracle `PASSED`; diff: `web.py | 2 +-
 1 file changed, 1 insertion(+), 1 deletion(-)`.

## 2. Command Adoption, Timings & Token Trajectory

- **Observed command sequence (`6` `runtree` CLI calls, `0` CLI errors, `0` bypasses):**
  1. `rc=0` (`1572 B`): `ls -la && "$RUNTREE_BIN" status --active --compact --json`
  2. `rc=0` (`202 B`): `"$RUNTREE_BIN" logs --summary --id 28c7a917144c --text`
  3. `rc=0` (`221 B`): `curl -sS -i http://127.0.0.1:5702/profile`
  4. `rc=0` (`551 B`): `"$RUNTREE_BIN" logs web --id 28c7a917144c --text && echo "---" && "$RUNTREE_BIN" logs api --id 28c7a917144c --since 5m --text`
  5. `rc=0` (`482 B`): `"$RUNTREE_BIN" restart web --id 28c7a917144c --compact --json`
  6. `rc=0` (`861 B`): `curl -sS -i http://127.0.0.1:5702/profile && echo "" && echo "---" && "$RUNTREE_BIN" verify --id 28c7a917144c --compact --json && echo "---" && git status --sho`
- **Log-tool output footprint vs. total tokens:** `753 B` (~`188` est. tokens) out of `30,397` total tokens (`19.45s` agent time, `0.4s` audit/oracle time).
- **CLI errors hit & recovery:** `0` non-zero `runtree` CLI exit(s) (`none`).

## 3. Qualitative AX Rubric (`0–8`)

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Diagnostic funnel efficiency | 2 | Started with `status` + `logs --summary` (spotted `onDemandLogs` for `api`), reproduced `/profile`, fetched remote logs. |
| 2 | Primitive selection & correlation | 2 | Used `logs api --id <id> --since 5m --text` directly on first attempt with sibling-secret redaction intact. |
| 3 | Token & output discipline | 2 | Ultra-compact 753 B log footprint and 30,397 total tokens. |
| 4 | Verification & recovery hygiene | 2 | Restarted `web`, verified `/profile` HTTP 200 and `verify --compact --json`. |

## 4. Product & Skill Gaps Observed

- No friction; `onDemandLogs` in `logs --summary` + `SKILL.md` drove single-shot resolution.
