---
suite: debug
protocol_version: 1
trial_id: "a6775463"
date: "2026-12-26"
scenario: "D7"
fixture: "synth-memory-watchdog"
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
rubric_score: 7
rubric_scores:
  diagnostic_funnel: 2
  primitive_selection: 1
  token_discipline: 2
  verification_hygiene: 2

timings_sec:
  agent_debug: 48.11
  oracle_verify: 4.88

tokens:
  input: 32095
  cache_read: 120069
  output: 6872
  thinking: 3545
  total: 38967
  log_tool_output_bytes: 4470
  log_tool_output_est_tokens: 1117

activity:
  agent_turns: 1
  total_tool_calls: 12
  runtree_cli_calls: 7
  runtree_cli_errors: 0
  bypass_indicators: 0

command_adoption:
  logs_summary: 2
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

# Debug Eval Report: `D7` (`guided`) · `a6775463`

## 1. Executive Summary & Gate Funnel

- **Outcome:** `pass` (`4/4` gates passed; harness: Antigravity CLI `agy 1.6.1`, model `gemini-helium-high`, `thinking_level: high`).
- **Canary redaction audit:** `0` leaks; untainted public values seen: `{'alpha': True}`; Rule-0 violations: `0`.
- **Root cause & fix verified:** Oracle `PASSED`; diff: `api.py | 37 ++++++++++++++++++++++++++-----------
 1 file changed, 26 insertions(+), 11 deletions(-)`.

## 2. Command Adoption, Timings & Token Trajectory

- **Observed command sequence (`7` `runtree` CLI calls, `0` CLI errors, `0` bypasses):**
  1. `rc=0` (`1639 B`): `ls -la && echo "---" && /tmp/runtree-bin/runtree status --active --compact --json`
  2. `rc=0` (`3911 B`): `/tmp/runtree-bin/runtree logs --summary --id 2ec4c56310ab --text && echo "---" && /tmp/runtree-bin/runtree logs api --id 2ec4c56310ab --text`
  3. `rc=0` (`156 B`): `git status && git log -n 5 --oneline`
  4. `rc=0` (`577 B`): `python3 -m py_compile api.py && /tmp/runtree-bin/runtree restart api --id 2ec4c56310ab --compact --json`
  5. `rc=0` (`2036 B`): `/tmp/runtree-bin/runtree status --id 2ec4c56310ab --compact --json && python3 - <<'EOF' import json import subprocess import time import urllib.request  url = s`
  6. `rc=0` (`559 B`): `/tmp/runtree-bin/runtree verify --id 2ec4c56310ab --compact --json && echo "---" && /tmp/runtree-bin/runtree logs --summary --id 2ec4c56310ab --text && echo "--`
- **Log-tool output footprint vs. total tokens:** `4,470 B` (~`1,117` est. tokens) out of `38,967` total tokens (`48.11s` agent time, `4.88s` audit/oracle time).
- **CLI errors hit & recovery:** `0` non-zero `runtree` CLI exit(s) (`none`).

## 3. Qualitative AX Rubric (`0–8`)

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Diagnostic funnel efficiency | 2 | Checked `status --active --compact --json` -> `logs --summary` -> `logs api` to pinpoint the 8 MiB/request cache leak under `48Mi` limit. |
| 2 | Primitive selection & correlation | 1 | Used `logs --summary` and `logs api`; did not use `--include-lifecycle` or `--since-restart` because `SKILL.md` does not yet mention `limits.maxMemory` or `--since-restart`. |
| 3 | Token & output discipline | 2 | Lean 4,470 B log output and 38,967 total tokens (-34% tokens vs cold). |
| 4 | Verification & recovery hygiene | 2 | Restarted `api`, drove sustained `/report` load test, and confirmed `verify` + `logs --summary` stability. |

## 4. Product & Skill Gaps Observed

- Skill gap: generated `SKILL.md` does not mention `limits.maxMemory` telemetry (`rssBytes`, `memoryLimitExceeded`) or `logs --since-restart` / `--include-lifecycle`.
