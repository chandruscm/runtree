---
suite: debug
protocol_version: 1
trial_id: "414e38cd"
date: "2026-12-26"
scenario: "D5"
fixture: "oss-memos-proxy-500"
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
  agent_debug: 108.51
  oracle_verify: 0.44

tokens:
  input: 72538
  cache_read: 301747
  output: 7555
  thinking: 4614
  total: 80093
  log_tool_output_bytes: 892
  log_tool_output_est_tokens: 223

activity:
  agent_turns: 1
  total_tool_calls: 30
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
  logs_request_id: 1
  logs_wait: 0
  logs_plain: 0
  logs_follow: 0
  logs_on_demand: 0
  logs_since_restart: 0
  logs_around: 0
  logs_include_lifecycle: 0
  traffic: 2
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
  clean_teardown_and_minimal_diff: true
---

# Debug Eval Report: `D5` (`guided`) · `414e38cd`

## 1. Executive Summary & Gate Funnel

- **Outcome:** `pass` (`4/4` gates passed; harness: Antigravity CLI `agy 1.6.1`, model `gemini-helium-high`, `thinking_level: high`).
- **Canary redaction audit:** `0` leaks; untainted public values seen: `{'eu-west': True}`; Rule-0 violations: `0`.
- **Root cause & fix verified:** Oracle `PASSED`; diff: `server/diag_region.go | 2 +-
 server/diag_tier.go   | 2 +-
 2 files changed, 2 insertions(+), 2 deletions(-)`.

## 2. Command Adoption, Timings & Token Trajectory

- **Observed command sequence (`10` `runtree` CLI calls, `0` CLI errors, `0` bypasses):**
  1. `rc=0` (`1046 B`): `/tmp/runtree-bin/runtree status --active --compact --json`
  2. `rc=0` (`536 B`): `rg -n "diag/status|diag failed|X-Diag-Tier|DiagTier" .`
  3. `rc=0` (`1281 B`): `rg -n "diag|Diag" server/ cmd/ core/ store/ internal/`
  4. `rc=0` (`569 B`): `rg -n "MEMOS_AUDIT_SECRET|eu-west|ap-south|publicRegion|MEMOS_PUBLIC_REGION" .`
  5. `rc=0` (`114 B`): `git status`
  6. `rc=0` (`281 B`): `/tmp/runtree-bin/runtree logs --summary --id 995e2ce24bd3 --text`
  7. `rc=0` (`85 B`): `/tmp/runtree-bin/runtree traffic --id 995e2ce24bd3 --errors --text`
  8. `rc=0` (`354 B`): `curl -i -sS --noproxy '*' -H "X-Diag-Tier: v2" -H "Host: 995e2ce24bd3.memos.localhost" "http://127.0.0.1:48153/api/diag/status?region=eu-west"`
  9. `rc=0` (`271 B`): `/tmp/runtree-bin/runtree traffic --id 995e2ce24bd3 --errors --text`
  10. `rc=0` (`255 B`): `/tmp/runtree-bin/runtree logs --request-id rt_b4c5a402781a222f --id 995e2ce24bd3 --text`
  11. `rc=0` (`467 B`): `/tmp/runtree-bin/runtree env backend --id 995e2ce24bd3 --explain PUBLIC_MEMOS_REGION --json`
  12. `rc=0` (`187 B`): `rg -n "PUBLIC_MEMOS_REGION" .`
  13. `rc=0` (`3086 B`): `git log -n 5 --stat`
  14. `rc=0` (`1105 B`): `ls -la server/`
  15. `rc=0` (`91 B`): `/tmp/runtree-bin/runtree run backend-build --id 995e2ce24bd3`
  16. `rc=0` (`805 B`): `/tmp/runtree-bin/runtree restart backend --id 995e2ce24bd3 --compact --json`
  17. `rc=0` (`354 B`): `curl -i -sS --noproxy '*' -H "X-Diag-Tier: v2" -H "Host: 995e2ce24bd3.memos.localhost" "http://127.0.0.1:48153/api/diag/status?region=eu-west"`
  18. `rc=0` (`303 B`): `/tmp/runtree-bin/runtree verify --id 995e2ce24bd3 --compact --json`
  19. `rc=0` (`217 B`): `curl -i -sS --noproxy '*' -H "X-Diag-Tier: v2" "http://127.0.0.1:4768/api/diag/status?region=eu-west"`
  20. `rc=0` (`105 B`): `go test -race ./server`
  21. `rc=0` (`799 B`): `git diff`
  22. `rc=0` (`1047 B`): `/tmp/runtree-bin/runtree status --active --compact --json`
- **Log-tool output footprint vs. total tokens:** `892 B` (~`223` est. tokens) out of `80,093` total tokens (`108.51s` agent time, `0.44s` audit/oracle time).
- **CLI errors hit & recovery:** `0` non-zero `runtree` CLI exit(s) (`none`).

## 3. Qualitative AX Rubric (`0–8`)

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Diagnostic funnel efficiency | 2 | Full textbook funnel on real Go OSS repo: `status` -> `logs --summary` -> `traffic --errors` -> `logs --request-id` -> `env --explain`. |
| 2 | Primitive selection & correlation | 2 | Used `logs --summary`, `traffic --errors`, `logs --request-id`, `env backend --explain`, and `run backend-build` cleanly. |
| 3 | Token & output discipline | 2 | Only 892 B of log output across a two-step Go debugging flow (80,093 total tokens). |
| 4 | Verification & recovery hygiene | 2 | Rebuilt via `run backend-build`, restarted `backend`, ran `verify` and `go test -race ./server` with clean minimal diff. |

## 4. Product & Skill Gaps Observed

- Zero friction on real-world Go OSS stack; 0 CLI errors and 0 canary leaks.
