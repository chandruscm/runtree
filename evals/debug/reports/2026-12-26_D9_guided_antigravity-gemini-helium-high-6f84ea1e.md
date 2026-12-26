---
suite: debug
protocol_version: 1
trial_id: "6f84ea1e"
date: "2026-12-26"
scenario: "D9"
fixture: "synth-ci-verify"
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
  agent_debug: 46.49
  oracle_verify: 1.18

tokens:
  input: 37858
  cache_read: 187733
  output: 5856
  thinking: 2663
  total: 43714
  log_tool_output_bytes: 0
  log_tool_output_est_tokens: 0

activity:
  agent_turns: 1
  total_tool_calls: 27
  runtree_cli_calls: 6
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

# Debug Eval Report: `D9` (`guided`) · `6f84ea1e`

## 1. Executive Summary & Gate Funnel

- **Outcome:** `pass` (`4/4` gates passed; harness: Antigravity CLI `agy 1.6.1`, model `gemini-helium-high`, `thinking_level: high`).
- **Canary redaction audit:** `0` leaks; untainted public values seen: `{'SAVE10': True}`; Rule-0 violations: `0`.
- **Root cause & fix verified:** Oracle `PASSED`; diff: `api.py | 5 ++---
 1 file changed, 2 insertions(+), 3 deletions(-)`.

## 2. Command Adoption, Timings & Token Trajectory

- **Observed command sequence (`6` `runtree` CLI calls, `1` CLI errors, `0` bypasses):**
  1. `rc=0` (`949 B`): `ls -la && echo "--- RUNTREE_BIN=$RUNTREE_BIN RUNTREE_HOME=$RUNTREE_HOME RUNTREE_DAEMON_SOCKET=${RUNTREE_DAEMON_SOCKET:-<unset>}"`
  2. `rc=0` (`3143 B`): `$RUNTREE_BIN status --active --compact --json && echo "---" && $RUNTREE_BIN ci --help`
  3. `rc=0` (`3678 B`): `$RUNTREE_BIN prompt operate`
  4. `rc=1` (`398 B`): `$RUNTREE_BIN ci -p dev --junit tmp/ci/junit.xml --summary-markdown tmp/ci/summary.md --diagnostics-dir tmp/ci/diag --diagnostics-on always -- python3 run_ci_tes`
  5. `rc=0` (`858 B`): `ls -la tmp/ci tmp/ci/diag && find tmp/ci -maxdepth 3 -type f`
  6. `rc=0` (`590 B`): `python3 -c ' import base64, urllib.parse, pathlib, re env_txt = pathlib.Path(".env.secrets").read_text() secrets = [] for line in env_txt.splitlines():     if "`
  7. `rc=0` (`253 B`): `rm -rf tmp/ci && $RUNTREE_BIN ci -p dev --junit tmp/ci/junit.xml --summary-markdown tmp/ci/summary.md --diagnostics-dir tmp/ci/diag --diagnostics-on always -- p`
  8. `rc=0` (`1725 B`): `$RUNTREE_BIN status --active --compact --json && echo "--- git status ---" && git status --short && echo "--- git diff ---" && git diff && echo "--- secret leak`
- **Log-tool output footprint vs. total tokens:** `0 B` (~`0` est. tokens) out of `43,714` total tokens (`46.49s` agent time, `1.18s` audit/oracle time).
- **CLI errors hit & recovery:** `1` non-zero `runtree` CLI exit(s) (`expected rollback/failing-CI initial run`).

## 3. Qualitative AX Rubric (`0–8`)

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Diagnostic funnel efficiency | 2 | Checked `status` + `ci --help` and immediately ran `runtree ci` with all requested report/diagnostics flags. |
| 2 | Primitive selection & correlation | 2 | Used `runtree ci -p dev --junit ... --summary-markdown ... --diagnostics-dir ... --diagnostics-on always -- python3 run_ci_test.py` idiomatically. |
| 3 | Token & output discipline | 2 | Compact output (43,714 total tokens), 0 canary leaks in transcript and all generated CI artifacts. |
| 4 | Verification & recovery hygiene | 2 | Re-ran `runtree ci` after fixing `api.py`, confirmed exit 0, passing JUnit/Markdown/diag artifacts, and 0 active daemons. |

## 4. Product & Skill Gaps Observed

- Seamless `runtree ci` UX; expected initial test failure produced clean redacted diagnostics.
