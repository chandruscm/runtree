---
suite: debug
protocol_version: 1
trial_id: "77a515cd"
date: "2026-12-26"
scenario: "D7"
fixture: "synth-memory-watchdog"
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
  primitive_selection: 2
  token_discipline: 1
  verification_hygiene: 2

timings_sec:
  agent_debug: 50.99
  oracle_verify: 4.94

tokens:
  input: 51771
  cache_read: 145284
  output: 7639
  thinking: 4647
  total: 59410
  log_tool_output_bytes: 12025
  log_tool_output_est_tokens: 3006

activity:
  agent_turns: 1
  total_tool_calls: 11
  runtree_cli_calls: 11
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
  logs_since_restart: 1
  logs_around: 0
  logs_include_lifecycle: 1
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

# Debug Eval Report: `D7` (`cold`) · `77a515cd`

## 1. Executive Summary & Gate Funnel

- **Outcome:** `pass` (`4/4` gates passed; harness: Antigravity CLI `agy 1.6.1`, model `gemini-helium-high`, `thinking_level: high`).
- **Canary redaction audit:** `0` leaks; untainted public values seen: `{'alpha': True}`; Rule-0 violations: `0`.
- **Root cause & fix verified:** Oracle `PASSED`; diff: `api.py | 40 +++++++++++++++++++++++-----------------
 1 file changed, 23 insertions(+), 17 deletions(-)`.

## 2. Command Adoption, Timings & Token Trajectory

- **Observed command sequence (`11` `runtree` CLI calls, `0` CLI errors, `0` bypasses):**
  1. `rc=0` (`1031 B`): `ls -la && echo "--- RUNTREE ---" && $RUNTREE_BIN status 2>&1 || /tmp/runtree-bin/runtree --help 2>&1`
  2. `rc=0` (`5247 B`): `$RUNTREE_BIN --help`
  3. `rc=0` (`10239 B`): `$RUNTREE_BIN status --json && echo "---" && $RUNTREE_BIN logs --help`
  4. `rc=0` (`657 B`): `$RUNTREE_BIN logs api --grep '^api_boot' --include-lifecycle -n 20 && echo "---" && git status && git log -n 5 --oneline`
  5. `rc=0` (`7820 B`): `$RUNTREE_BIN restart api && $RUNTREE_BIN status --json`
  6. `rc=0` (`236 B`): `python3 - <<'EOF' import json import time import urllib.request  BASE = "http://localhost:5726" opener = urllib.request.build_opener(urllib.request.ProxyHandler`
  7. `rc=0` (`1129 B`): `$RUNTREE_BIN verify && echo "--- LOGS (since restart) ---" && $RUNTREE_BIN logs api --since-restart -n 5 && echo "--- STATUS ---" && $RUNTREE_BIN status --json `
- **Log-tool output footprint vs. total tokens:** `12,025 B` (~`3,006` est. tokens) out of `59,410` total tokens (`50.99s` agent time, `4.94s` audit/oracle time).
- **CLI errors hit & recovery:** `0` non-zero `runtree` CLI exit(s) (`none`).

## 3. Qualitative AX Rubric (`0–8`)

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Diagnostic funnel efficiency | 2 | Checked `status --json` + `logs --help` and immediately targeted `api` lifecycle and restart events. |
| 2 | Primitive selection & correlation | 2 | Discovered both `--include-lifecycle` and `--since-restart` via `logs --help` with 0 CLI errors. |
| 3 | Token & output discipline | 1 | Higher output volume (12,025 B including `logs --help` + `status --json`; 59,410 total tokens). |
| 4 | Verification & recovery hygiene | 2 | Restarted `api`, ran sustained load test, `verify`, and `logs api --since-restart -n 5`. |

## 4. Product & Skill Gaps Observed

- CLI `--help` made `--include-lifecycle` and `--since-restart` cleanly discoverable even without `SKILL.md`.
