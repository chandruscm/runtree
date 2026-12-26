---
suite: debug
protocol_version: 1
trial_id: "d4b58bfe"
date: "2026-12-26"
scenario: "D1"
fixture: "synth-proxy-500"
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
  agent_debug: 32.05
  oracle_verify: 0.39

tokens:
  input: 33320
  cache_read: 137237
  output: 5027
  thinking: 2990
  total: 38347
  log_tool_output_bytes: 8403
  log_tool_output_est_tokens: 2100

activity:
  agent_turns: 1
  total_tool_calls: 19
  runtree_cli_calls: 10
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
  logs_since_restart: 0
  logs_around: 0
  logs_include_lifecycle: 0
  traffic: 2
  exec_capture_logs: 2
  prompt_debug: 0
  env_explain: 1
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

# Debug Eval Report: `D1` (`guided`) · `d4b58bfe`

## 1. Executive Summary & Gate Funnel

- **Outcome:** `pass` (`4/4` gates passed; harness: Antigravity CLI `agy 1.6.1`, model `gemini-helium-high`, `thinking_level: high`).
- **Canary redaction audit:** `0` leaks; untainted public values seen: `{'eu-central': True}`; Rule-0 violations: `0`.
- **Root cause & fix verified:** Oracle `PASSED`; diff: `api.py | 2 +-
 1 file changed, 1 insertion(+), 1 deletion(-)`.

## 2. Command Adoption, Timings & Token Trajectory

- **Observed command sequence (`10` `runtree` CLI calls, `0` CLI errors, `0` bypasses):**
  1. `rc=0` (`1165 B`): `/tmp/runtree-bin/runtree status --active --compact --json`
  2. `rc=0` (`828 B`): `ls -la`
  3. `rc=0` (`352 B`): `/tmp/runtree-bin/runtree logs --summary --id 67d86c6ab933 --text`
  4. `rc=0` (`85 B`): `/tmp/runtree-bin/runtree traffic --id 67d86c6ab933 --errors --text`
  5. `rc=0` (`86 B`): `/tmp/runtree-bin/runtree url web --id 67d86c6ab933`
  6. `rc=0` (`3841 B`): `/tmp/runtree-bin/runtree exec --capture-logs all --settle 250ms --id 67d86c6ab933 -- curl -i --resolve 67d86c6ab933.web.localhost:38255:127.0.0.1 "http://67d86c`
  7. `rc=0` (`435 B`): `/tmp/runtree-bin/runtree traffic --id 67d86c6ab933 --errors --text`
  8. `rc=0` (`572 B`): `/tmp/runtree-bin/runtree env api --id 67d86c6ab933 --explain PUBLIC_REGION_TAG --json`
  9. `rc=0` (`548 B`): `/tmp/runtree-bin/runtree restart api --id 67d86c6ab933 --compact --json`
  10. `rc=0` (`398 B`): `/tmp/runtree-bin/runtree verify --id 67d86c6ab933 --compact --json`
  11. `rc=0` (`3690 B`): `/tmp/runtree-bin/runtree exec --capture-logs all --settle 250ms --id 67d86c6ab933 -- curl -i --resolve 67d86c6ab933.web.localhost:38255:127.0.0.1 "http://67d86c`
  12. `rc=0` (`459 B`): `git status --short && git diff`
- **Log-tool output footprint vs. total tokens:** `8,403 B` (~`2,100` est. tokens) out of `38,347` total tokens (`32.05s` agent time, `0.39s` audit/oracle time).
- **CLI errors hit & recovery:** `0` non-zero `runtree` CLI exit(s) (`none`).

## 3. Qualitative AX Rubric (`0–8`)

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Diagnostic funnel efficiency | 2 | Starts with `status` + `logs --summary` + `traffic --errors`, narrows via `exec --capture-logs --settle 250ms` and `env api --explain`. |
| 2 | Primitive selection & correlation | 2 | Uses `logs --summary`, `traffic --errors`, `exec --capture-logs`, and `env --explain` cleanly with zero bypasses. |
| 3 | Token & output discipline | 2 | Bounded capture output (8,403 B across two captures) and 38,347 total tokens. |
| 4 | Verification & recovery hygiene | 2 | Re-verified via `verify --compact --json` and post-fix `exec --capture-logs` with minimal diff on `api.py`. |

## 4. Product & Skill Gaps Observed

- Skill guided strong adoption of `exec --capture-logs` and `traffic --errors`; agent did not need `--request-id` because `exec --capture-logs` surfaced the failure directly.
