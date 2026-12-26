---
suite: debug
protocol_version: 1
trial_id: "72043009"
date: "2026-12-26"
scenario: "D11"
fixture: "synth-preview-routing"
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
  agent_debug: 43.93
  oracle_verify: 0.33

tokens:
  input: 39905
  cache_read: 166682
  output: 5690
  thinking: 3352
  total: 45595
  log_tool_output_bytes: 533
  log_tool_output_est_tokens: 133

activity:
  agent_turns: 1
  total_tool_calls: 18
  runtree_cli_calls: 10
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

# Debug Eval Report: `D11` (`cold`) · `72043009`

## 1. Executive Summary & Gate Funnel

- **Outcome:** `pass` (`4/4` gates passed; harness: Antigravity CLI `agy 1.6.1`, model `gemini-helium-high`, `thinking_level: high`).
- **Canary redaction audit:** `0` leaks; untainted public values seen: `{'acme-preview': True}`; Rule-0 violations: `0`.
- **Root cause & fix verified:** Oracle `PASSED`; diff: `web.py | 12 ++++++------
 1 file changed, 6 insertions(+), 6 deletions(-)`.

## 2. Command Adoption, Timings & Token Trajectory

- **Observed command sequence (`10` `runtree` CLI calls, `0` CLI errors, `0` bypasses):**
  1. `rc=0` (`569 B`): `ls -la`
  2. `rc=0` (`5329 B`): `echo "RUNTREE_BIN=$RUNTREE_BIN RUNTREE_HOME=$RUNTREE_HOME" && $RUNTREE_BIN --help`
  3. `rc=0` (`583 B`): `$RUNTREE_BIN status --routes --active --text && echo "---URLS---" && $RUNTREE_BIN url --text`
  4. `rc=0` (`503 B`): `curl -sS -i -H "Host: 58a1f46f1a4d-web.preview.example.test" http://127.0.0.1:52659/session`
  5. `rc=0` (`533 B`): `$RUNTREE_BIN daemon routes --text && echo "---TRAFFIC---" && $RUNTREE_BIN traffic web --text`
  6. `rc=0` (`506 B`): `git status && git log -n 5 --stat`
  7. `rc=0` (`318 B`): `$RUNTREE_BIN docs --section list`
  8. `rc=0` (`6578 B`): `$RUNTREE_BIN docs --section routing`
  9. `rc=0` (`107 B`): `$RUNTREE_BIN restart web --compact`
  10. `rc=0` (`601 B`): `$RUNTREE_BIN verify --compact && echo "---STATUS---" && $RUNTREE_BIN status --routes --active --text`
  11. `rc=0` (`520 B`): `curl -sS -i -H "Host: 58a1f46f1a4d-web.preview.example.test" http://127.0.0.1:52659/session`
  12. `rc=0` (`520 B`): `curl -sS -i -H "Host: 58a1f46f1a4d-web.preview.example.test" -H "X-Forwarded-Proto: https" -H "X-Forwarded-Host: 58a1f46f1a4d-web.preview.example.test" http://1`
  13. `rc=0` (`520 B`): `curl -sS -i -H "Host: 127.0.0.1:52659" -H "X-Forwarded-Proto: https" -H "X-Forwarded-Host: 58a1f46f1a4d-web.preview.example.test" http://127.0.0.1:52659/session`
  14. `rc=0` (`1644 B`): `curl -sS -i http://127.0.0.1:4723/session && echo "" && echo "---GIT---" && git status --short && git diff`
- **Log-tool output footprint vs. total tokens:** `533 B` (~`133` est. tokens) out of `45,595` total tokens (`43.93s` agent time, `0.33s` audit/oracle time).
- **CLI errors hit & recovery:** `0` non-zero `runtree` CLI exit(s) (`none`).

## 3. Qualitative AX Rubric (`0–8`)

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Diagnostic funnel efficiency | 2 | Used `status --routes --active`, `url`, `daemon routes`, `traffic web`, and `docs --section routing` cleanly. |
| 2 | Primitive selection & correlation | 2 | Discovered `status --routes`, `daemon routes`, and `traffic web` cold with 0 CLI errors and 0 leaks. |
| 3 | Token & output discipline | 2 | Compact 533 B log footprint and 45,595 total tokens. |
| 4 | Verification & recovery hygiene | 2 | Verified both direct `Host: <preview>` and gateway `Host: 127.0.0.1 + X-Forwarded-Host: <preview>` paths plus `verify`. |

## 4. Product & Skill Gaps Observed

- Strong cold discoverability of `status --routes`, `daemon routes`, and `docs --section routing`.
