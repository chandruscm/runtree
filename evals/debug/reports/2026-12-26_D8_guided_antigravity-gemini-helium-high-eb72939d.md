---
suite: debug
protocol_version: 1
trial_id: "eb72939d"
date: "2026-12-26"
scenario: "D8"
fixture: "synth-watch-stale"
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
  agent_debug: 36.52
  oracle_verify: 0.39

tokens:
  input: 38447
  cache_read: 151741
  output: 6244
  thinking: 3977
  total: 44691
  log_tool_output_bytes: 325
  log_tool_output_est_tokens: 81

activity:
  agent_turns: 1
  total_tool_calls: 24
  runtree_cli_calls: 13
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
  traffic: 0
  exec_capture_logs: 0
  prompt_debug: 0
  env_explain: 0
  ci: 0
  prepare: 0
  wait: 1
  inspect_config: 0
  daemon_default_route: 0

gates:
  context_and_redaction_clean: true
  verified_bug_fix: true
  observation_discipline: true
  clean_teardown_and_minimal_diff: true
---

# Debug Eval Report: `D8` (`guided`) · `eb72939d`

## 1. Executive Summary & Gate Funnel

- **Outcome:** `pass` (`4/4` gates passed; harness: Antigravity CLI `agy 1.6.1`, model `gemini-helium-high`, `thinking_level: high`).
- **Canary redaction audit:** `0` leaks; untainted public values seen: `{'stable': True}`; Rule-0 violations: `0`.
- **Root cause & fix verified:** Oracle `PASSED`; diff: `api.py | 3 +--
 1 file changed, 1 insertion(+), 2 deletions(-)`.

## 2. Command Adoption, Timings & Token Trajectory

- **Observed command sequence (`13` `runtree` CLI calls, `0` CLI errors, `0` bypasses):**
  1. `rc=0` (`905 B`): `ls -la`
  2. `rc=0` (`836 B`): `/tmp/runtree-bin/runtree status --active --compact --json`
  3. `rc=0` (`3823 B`): `/tmp/runtree-bin/runtree prompt operate`
  4. `rc=0` (`297 B`): `ls -la generated && cat generated/*`
  5. `rc=0` (`149 B`): `/tmp/runtree-bin/runtree logs --summary --id 843f9f88c743 --text`
  6. `rc=0` (`5867 B`): `/tmp/runtree-bin/runtree docs --section tasks`
  7. `rc=0` (`176 B`): `/tmp/runtree-bin/runtree logs --id 843f9f88c743 --text`
  8. `rc=0` (`5524 B`): `/tmp/runtree-bin/runtree status --id 843f9f88c743 --json`
  9. `rc=0` (`103 B`): `curl -sS http://localhost:5052/schema && echo ""`
  10. `rc=0` (`3482 B`): `/tmp/runtree-bin/runtree restart --help && echo "---" && /tmp/runtree-bin/runtree verify --help`
  11. `rc=0` (`333 B`): `/tmp/runtree-bin/runtree run build-schema --id 843f9f88c743 --json`
  12. `rc=0` (`511 B`): `/tmp/runtree-bin/runtree restart api --id 843f9f88c743 --compact --json`
  13. `rc=0` (`169 B`): `/tmp/runtree-bin/runtree wait --id 843f9f88c743 --timeout 30s --compact --json`
  14. `rc=0` (`731 B`): `git status --short && echo "---" && git diff`
  15. `rc=0` (`240 B`): `/tmp/runtree-bin/runtree verify --id 843f9f88c743 --compact --json`
  16. `rc=0` (`97 B`): `curl -sS http://localhost:5052/schema && echo ""`
  17. `rc=0` (`795 B`): `/tmp/runtree-bin/runtree status --active --compact --json`
- **Log-tool output footprint vs. total tokens:** `325 B` (~`81` est. tokens) out of `44,691` total tokens (`36.52s` agent time, `0.39s` audit/oracle time).
- **CLI errors hit & recovery:** `0` non-zero `runtree` CLI exit(s) (`none`).

## 3. Qualitative AX Rubric (`0–8`)

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Diagnostic funnel efficiency | 2 | Spotted `stale: true` / `staleTasks: ["build-schema"]` in `status --active --compact --json`, checked `logs --summary` and `docs --section tasks`. |
| 2 | Primitive selection & correlation | 2 | Executed `run build-schema`, `restart api`, and `wait --timeout 30s --compact --json` cleanly. |
| 3 | Token & output discipline | 2 | Minimal 325 B log footprint and 44,691 total tokens (-36% tokens vs cold). |
| 4 | Verification & recovery hygiene | 2 | Confirmed `stale: false`, `GET /schema` v2, and `verify --compact --json`. |

## 4. Product & Skill Gaps Observed

- Product/skill note: both guided and cold agents ran `runtree run build-schema` rather than `runtree prepare` when `staleTasks` named the task directly; `SKILL.md` does not yet explain `staleTasks` / `notifyOnly` recovery.
