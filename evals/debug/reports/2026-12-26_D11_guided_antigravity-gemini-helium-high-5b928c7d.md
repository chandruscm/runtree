---
suite: debug
protocol_version: 1
trial_id: "5b928c7d"
date: "2026-12-26"
scenario: "D11"
fixture: "synth-preview-routing"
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
  agent_debug: 34.27
  oracle_verify: 0.36

tokens:
  input: 33447
  cache_read: 137378
  output: 5733
  thinking: 3261
  total: 39180
  log_tool_output_bytes: 3251
  log_tool_output_est_tokens: 812

activity:
  agent_turns: 1
  total_tool_calls: 12
  runtree_cli_calls: 10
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
  logs_request_id: 2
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

# Debug Eval Report: `D11` (`guided`) · `5b928c7d`

## 1. Executive Summary & Gate Funnel

- **Outcome:** `pass` (`4/4` gates passed; harness: Antigravity CLI `agy 1.6.1`, model `gemini-helium-high`, `thinking_level: high`).
- **Canary redaction audit:** `0` leaks; untainted public values seen: `{'acme-preview': True}`; Rule-0 violations: `0`.
- **Root cause & fix verified:** Oracle `PASSED`; diff: `web.py | 12 ++++++------
 1 file changed, 6 insertions(+), 6 deletions(-)`.

## 2. Command Adoption, Timings & Token Trajectory

- **Observed command sequence (`10` `runtree` CLI calls, `0` CLI errors, `0` bypasses):**
  1. `rc=0` (`1374 B`): `ls -la && "${RUNTREE_BIN:-/tmp/runtree-bin/runtree}" status --active --compact --json`
  2. `rc=0` (`6345 B`): `"${RUNTREE_BIN:-/tmp/runtree-bin/runtree}" status --id 18d4c559880d --json && echo "---URL---" && "${RUNTREE_BIN:-/tmp/runtree-bin/runtree}" url web --id 18d4c5`
  3. `rc=0` (`669 B`): `curl -i -s -H "Host: 18d4c559880d-web.preview.example.test" "http://127.0.0.1:53507/session" && echo "" && echo "---LOGS SUMMARY---" && "${RUNTREE_BIN:-/tmp/run`
  4. `rc=0` (`335 B`): `"${RUNTREE_BIN:-/tmp/runtree-bin/runtree}" logs --request-id rt_f43d77be5f5f9feb --id 18d4c559880d --text`
  5. `rc=0` (`457 B`): `"${RUNTREE_BIN:-/tmp/runtree-bin/runtree}" restart web --id 18d4c559880d --compact --json`
  6. `rc=0` (`1535 B`): `"${RUNTREE_BIN:-/tmp/runtree-bin/runtree}" verify --id 18d4c559880d --compact --json && echo "---PREVIEW---" && curl -i -s -H "Host: 18d4c559880d-web.preview.ex`
  7. `rc=0` (`2247 B`): `git status --short && echo "---DIFF---" && git diff && echo "---LOG CHECK---" && "${RUNTREE_BIN:-/tmp/runtree-bin/runtree}" logs --request-id rt_641a69d4e2428dc`
- **Log-tool output footprint vs. total tokens:** `3,251 B` (~`812` est. tokens) out of `39,180` total tokens (`34.27s` agent time, `0.36s` audit/oracle time).
- **CLI errors hit & recovery:** `0` non-zero `runtree` CLI exit(s) (`none`).

## 3. Qualitative AX Rubric (`0–8`)

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Diagnostic funnel efficiency | 2 | Used `status` + `url`, probed preview `Host:` route, then narrowed via `logs --summary` and `logs --request-id`. |
| 2 | Primitive selection & correlation | 2 | Used `logs --summary`, `logs --request-id`, `restart`, and `verify` cleanly with 0 CLI errors and 0 leaks. |
| 3 | Token & output discipline | 2 | Bounded 3,251 B log output and 39,180 total tokens. |
| 4 | Verification & recovery hygiene | 2 | Verified preview `Host:` callback URL, `Path=/` + `Domain=preview.example.test` cookie rewrite, and `verify --compact --json`. |

## 4. Product & Skill Gaps Observed

- Preview routing (`publicDomain` + `shareCookies` + `--no-tls`) worked end-to-end; `SKILL.md` does not yet mention `status --routes` or `daemon default-route`.
