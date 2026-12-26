---
suite: debug
protocol_version: 1
trial_id: "95aaa3f9"
date: "2026-12-26"
scenario: "D9"
fixture: "synth-ci-verify"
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
rubric_score: 8
rubric_scores:
  diagnostic_funnel: 2
  primitive_selection: 2
  token_discipline: 2
  verification_hygiene: 2

timings_sec:
  agent_debug: 47.16
  oracle_verify: 1.15

tokens:
  input: 38910
  cache_read: 173417
  output: 5202
  thinking: 2636
  total: 44112
  log_tool_output_bytes: 0
  log_tool_output_est_tokens: 0

activity:
  agent_turns: 1
  total_tool_calls: 15
  runtree_cli_calls: 10
  runtree_cli_errors: 1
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
  logs_on_demand: 0
  logs_since_restart: 0
  logs_around: 0
  logs_include_lifecycle: 0
  traffic: 0
  exec_capture_logs: 0
  prompt_debug: 0
  env_explain: 0
  ci: 3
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

# Debug Eval Report: `D9` (`cold`) · `95aaa3f9`

## 1. Executive Summary & Gate Funnel

- **Outcome:** `pass` (`4/4` gates passed; harness: Antigravity CLI `agy 1.6.1`, model `gemini-helium-high`, `thinking_level: high`).
- **Canary redaction audit:** `0` leaks; untainted public values seen: `{'SAVE10': True}`; Rule-0 violations: `0`.
- **Root cause & fix verified:** Oracle `PASSED`; diff: `api.py | 5 ++---
 1 file changed, 2 insertions(+), 3 deletions(-)`.

## 2. Command Adoption, Timings & Token Trajectory

- **Observed command sequence (`10` `runtree` CLI calls, `1` CLI errors, `0` bypasses):**
  1. `rc=0` (`5922 B`): `ls -la && echo "--- RUNTREE ---" && $RUNTREE_BIN --help`
  2. `rc=0` (`4942 B`): `$RUNTREE_BIN ci --help && echo "--- DAEMON ---" && $RUNTREE_BIN daemon --help`
  3. `rc=0` (`160 B`): `git status && $RUNTREE_BIN daemon status --json`
  4. `rc=1` (`398 B`): `$RUNTREE_BIN ci -p dev --junit tmp/ci/junit.xml --summary-markdown tmp/ci/summary.md --diagnostics-dir tmp/ci/diag --diagnostics-on always -- python3 run_ci_tes`
  5. `rc=0` (`772 B`): `find tmp/ci -type f | sort && echo "--- DAEMON ---" && $RUNTREE_BIN daemon status --json && echo "--- STATUS ---" && $RUNTREE_BIN status --active --json`
  6. `rc=0` (`4249 B`): `python3 -c ' import glob, re for path in sorted(glob.glob("tmp/ci/**/*", recursive=True)):     try:         with open(path, "r", encoding="utf-8") as f:        `
  7. `rc=0` (`252 B`): `rm -rf tmp/ci && $RUNTREE_BIN ci -p dev --junit tmp/ci/junit.xml --summary-markdown tmp/ci/summary.md --diagnostics-dir tmp/ci/diag --diagnostics-on always -- p`
  8. `rc=0` (`2488 B`): `python3 -c ' import base64, glob, os, re, urllib.parse  # Read secret value in memory only to check for leaks across tmp/ci without printing it. secret = "" wit`
  9. `rc=0` (`1387 B`): `$RUNTREE_BIN daemon status --json && echo "--- STATUS ---" && $RUNTREE_BIN status --active --json && echo "--- GIT ---" && git status --short && git diff`
- **Log-tool output footprint vs. total tokens:** `0 B` (~`0` est. tokens) out of `44,112` total tokens (`47.16s` agent time, `1.15s` audit/oracle time).
- **CLI errors hit & recovery:** `1` non-zero `runtree` CLI exit(s) (`expected rollback/failing-CI initial run`).

## 3. Qualitative AX Rubric (`0–8`)

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Diagnostic funnel efficiency | 2 | Discovered `runtree ci` immediately from `--help` + `ci --help`, verified `daemon status` before/after. |
| 2 | Primitive selection & correlation | 2 | Used `runtree ci -p dev` with `--junit`, `--summary-markdown`, `--diagnostics-dir`, and `--diagnostics-on always` cold on first try. |
| 3 | Token & output discipline | 2 | Nearly identical efficiency to guided (44,112 total tokens), 0 leaks in transcript or artifacts. |
| 4 | Verification & recovery hygiene | 2 | Re-ran `runtree ci` cleanly to exit 0 and verified zero leftover daemons or active runs. |

## 4. Product & Skill Gaps Observed

- `runtree ci --help` is self-sufficient for cold discovery.
