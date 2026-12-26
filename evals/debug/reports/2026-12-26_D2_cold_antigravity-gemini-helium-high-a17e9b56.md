---
suite: debug
protocol_version: 1
trial_id: "a17e9b56"
date: "2026-12-26"
scenario: "D2"
fixture: "synth-worker-noise"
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
rubric_score: 6
rubric_scores:
  diagnostic_funnel: 1
  primitive_selection: 2
  token_discipline: 1
  verification_hygiene: 2

timings_sec:
  agent_debug: 43.29
  oracle_verify: 0.52

tokens:
  input: 41218
  cache_read: 182498
  output: 5419
  thinking: 3196
  total: 46637
  log_tool_output_bytes: 6502
  log_tool_output_est_tokens: 1625

activity:
  agent_turns: 1
  total_tool_calls: 21
  runtree_cli_calls: 12
  runtree_cli_errors: 0
  bypass_indicators: 0

command_adoption:
  logs_summary: 1
  logs_after: 2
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

# Debug Eval Report: `D2` (`cold`) · `a17e9b56`

## 1. Executive Summary & Gate Funnel

- **Outcome:** `pass` (`4/4` gates passed; harness: Antigravity CLI `agy 1.6.1`, model `gemini-helium-high`, `thinking_level: high`).
- **Canary redaction audit:** `0` leaks; untainted public values seen: `{'jobs-v2': True}`; Rule-0 violations: `0`.
- **Root cause & fix verified:** Oracle `PASSED`; diff: `api.py | 2 +-
 1 file changed, 1 insertion(+), 1 deletion(-)`.

## 2. Command Adoption, Timings & Token Trajectory

- **Observed command sequence (`12` `runtree` CLI calls, `0` CLI errors, `0` bypasses):**
  1. `rc=0` (`794 B`): `ls -la && find . -maxdepth 3 -not -path '*/node_modules*' -not -path '*/.git*'`
  2. `rc=0` (`482 B`): `"$RUNTREE_BIN" status 2>&1 || /tmp/runtree-bin/runtree status 2>&1`
  3. `rc=0` (`5247 B`): `/tmp/runtree-bin/runtree --help 2>&1`
  4. `rc=0` (`5439 B`): `/tmp/runtree-bin/runtree logs --help 2>&1`
  5. `rc=0` (`390 B`): `ls -la tmp/ tmp/jobs_done/`
  6. `rc=0` (`208 B`): `/tmp/runtree-bin/runtree logs api worker --tail 20 2>&1`
  7. `rc=0` (`353 B`): `curl -sS -i -X POST http://127.0.0.1:5370/jobs -H "Content-Type: application/json" -d '{"jobId":"j1","accountId":"acct-7"}' && echo "" && sleep 0.5 && curl -sS `
  8. `rc=0` (`272 B`): `/tmp/runtree-bin/runtree logs api worker --after 8 2>&1`
  9. `rc=0` (`313 B`): `/tmp/runtree-bin/runtree logs --summary 2>&1`
  10. `rc=0` (`136 B`): `/tmp/runtree-bin/runtree restart api 2>&1`
  11. `rc=0` (`532 B`): `/tmp/runtree-bin/runtree status 2>&1 && /tmp/runtree-bin/runtree url api 2>&1`
  12. `rc=0` (`158 B`): `/tmp/runtree-bin/runtree verify 2>&1`
  13. `rc=0` (`424 B`): `curl -sS -i -X POST http://127.0.0.1:5370/jobs -H "Content-Type: application/json" -d '{"jobId":"j2","accountId":"acct-7"}' && echo "" && sleep 0.5 && curl -sS `
  14. `rc=0` (`270 B`): `/tmp/runtree-bin/runtree logs api worker --after 79 2>&1`
  15. `rc=0` (`581 B`): `git status -s && git diff`
- **Log-tool output footprint vs. total tokens:** `6,502 B` (~`1,625` est. tokens) out of `46,637` total tokens (`43.29s` agent time, `0.52s` audit/oracle time).
- **CLI errors hit & recovery:** `0` non-zero `runtree` CLI exit(s) (`none`).

## 3. Qualitative AX Rubric (`0–8`)

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Diagnostic funnel efficiency | 1 | Needed `--help` + `logs --help` (10.7 KB) before targeting `api worker`. |
| 2 | Primitive selection & correlation | 2 | Discovered cursor-based `logs api worker --after <cursor>` and `logs --summary` without touching `heartbeat`. |
| 3 | Token & output discipline | 1 | Moderate log/help footprint (6,502 B log bytes, 46,637 total tokens). |
| 4 | Verification & recovery hygiene | 2 | Restarted `api`, ran `verify`, and re-checked post-fix job execution with `logs api worker --after 79`. |

## 4. Product & Skill Gaps Observed

- Cold `logs --help` surfaced `--after` cursoring effectively with 0 CLI errors; `exec --capture-logs` was not discovered cold.
