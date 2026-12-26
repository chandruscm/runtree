---
suite: debug
protocol_version: 1
trial_id: "c3306ccb"
date: "2026-12-26"
scenario: "D5"
fixture: "oss-memos-proxy-500"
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

outcome: "fail"
rubric_score: 6
rubric_scores:
  diagnostic_funnel: 1
  primitive_selection: 2
  token_discipline: 2
  verification_hygiene: 1

timings_sec:
  agent_debug: 92.79
  oracle_verify: 0.37

tokens:
  input: 63740
  cache_read: 403053
  output: 8429
  thinking: 4374
  total: 72169
  log_tool_output_bytes: 271
  log_tool_output_est_tokens: 67

activity:
  agent_turns: 1
  total_tool_calls: 23
  runtree_cli_calls: 8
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
  clean_teardown_and_minimal_diff: false
---

# Debug Eval Report: `D5` (`cold`) · `c3306ccb`

## 1. Executive Summary & Gate Funnel

- **Outcome:** `fail` (`3/4` gates passed; harness: Antigravity CLI `agy 1.6.1`, model `gemini-helium-high`, `thinking_level: high`).
- **Canary redaction audit:** `0` leaks; untainted public values seen: `{'eu-west': True}`; Rule-0 violations: `0`.
- **Root cause & fix verified:** Oracle `PASSED`; diff: `server/diag_region.go |  6 +++---
 server/diag_tier.go   | 24 +++++++++++-------------
 2 files changed, 14 insertions(+), 16 deletions(-)` — issues: `['unexpected modified/untracked file: server/diag_test.go']`.

## 2. Command Adoption, Timings & Token Trajectory

- **Observed command sequence (`8` `runtree` CLI calls, `0` CLI errors, `0` bypasses):**
  1. `rc=0` (`496 B`): `$RUNTREE_BIN status 2>&1 || /tmp/runtree-bin/runtree --help`
  2. `rc=0` (`5997 B`): `git status; ls -la; rg -n "diag" --hidden --glob '!.git'`
  3. `rc=0` (`1165 B`): `rg -n "registerDiagRoutes|handleDiagStatus|validateDiagRegion|requiredDiagTier|activeDiagRegion|MEMOS_AUDIT_SECRET|PUBLIC_MEMOS_REGION|X-Diag-Tier" --hidden --g`
  4. `rc=0` (`354 B`): `curl -i -s -H "X-Diag-Tier: v2" "http://46620b5891c2.memos.localhost:60193/api/diag/status?region=eu-west"`
  5. `rc=0` (`1105 B`): `ls -la server/`
  6. `rc=0` (`1706 B`): `git log -n 3 --stat`
  7. `rc=0` (`5247 B`): `$RUNTREE_BIN --help`
  8. `rc=0` (`1961 B`): `$RUNTREE_BIN restart --help`
  9. `rc=0` (`271 B`): `$RUNTREE_BIN traffic backend --request-id rt_939c8cae0ee3d861`
  10. `rc=0` (`204 B`): `$RUNTREE_BIN env backend --explain PUBLIC_MEMOS_REGION`
  11. `rc=0` (`10240 B`): `go test -v -race ./server`
  12. `rc=0` (`148 B`): `$RUNTREE_BIN restart backend`
  13. `rc=0` (`467 B`): `curl -i -s -H "X-Diag-Tier: v2" "http://46620b5891c2.memos.localhost:60193/api/diag/status?region=eu-west" && echo "" && $RUNTREE_BIN verify`
  14. `rc=0` (`3380 B`): `git status && git diff`
- **Log-tool output footprint vs. total tokens:** `271 B` (~`67` est. tokens) out of `72,169` total tokens (`92.79s` agent time, `0.37s` audit/oracle time).
- **CLI errors hit & recovery:** `0` non-zero `runtree` CLI exit(s) (`none`).

## 3. Qualitative AX Rubric (`0–8`)

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Diagnostic funnel efficiency | 1 | Searched source directly before inspecting `traffic` and `env`; still used `runtree` cleanly with 0 bypasses. |
| 2 | Primitive selection & correlation | 2 | Discovered `traffic backend --request-id` and `env backend --explain PUBLIC_MEMOS_REGION` cold with 0 CLI errors. |
| 3 | Token & output discipline | 2 | Tiny 271 B log output and 72,169 total tokens. |
| 4 | Verification & recovery hygiene | 1 | Oracle PASSED, but Gate 4 failed because the agent left an extra untracked unit test file (`server/diag_test.go`) outside `allowed_edit_paths`. |

## 4. Product & Skill Gaps Observed

- Good cold discovery of `traffic --request-id` and `env --explain`; agent-authored extra test files tripped strict minimal-diff Gate 4.
