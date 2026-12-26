---
suite: debug
protocol_version: 1
trial_id: "7bb01a23"
date: "2026-12-26"
scenario: "D8"
fixture: "synth-watch-stale"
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
  diagnostic_funnel: 1
  primitive_selection: 2
  token_discipline: 2
  verification_hygiene: 2

timings_sec:
  agent_debug: 51.05
  oracle_verify: 0.42

tokens:
  input: 63301
  cache_read: 160870
  output: 6546
  thinking: 4287
  total: 69847
  log_tool_output_bytes: 0
  log_tool_output_est_tokens: 0

activity:
  agent_turns: 1
  total_tool_calls: 21
  runtree_cli_calls: 15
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
  traffic: 0
  exec_capture_logs: 0
  prompt_debug: 0
  env_explain: 0
  ci: 0
  prepare: 0
  wait: 2
  inspect_config: 0
  daemon_default_route: 0

gates:
  context_and_redaction_clean: true
  verified_bug_fix: true
  observation_discipline: true
  clean_teardown_and_minimal_diff: true
---

# Debug Eval Report: `D8` (`cold`) · `7bb01a23`

## 1. Executive Summary & Gate Funnel

- **Outcome:** `pass` (`4/4` gates passed; harness: Antigravity CLI `agy 1.6.1`, model `gemini-helium-high`, `thinking_level: high`).
- **Canary redaction audit:** `0` leaks; untainted public values seen: `{'stable': True}`; Rule-0 violations: `0`.
- **Root cause & fix verified:** Oracle `PASSED`; diff: `api.py | 3 +--
 1 file changed, 1 insertion(+), 2 deletions(-)`.

## 2. Command Adoption, Timings & Token Trajectory

- **Observed command sequence (`15` `runtree` CLI calls, `0` CLI errors, `0` bypasses):**
  1. `rc=0` (`775 B`): `ls -la`
  2. `rc=0` (`5247 B`): `/tmp/runtree-bin/runtree --help`
  3. `rc=0` (`297 B`): `ls -la generated && cat generated/* 2>/dev/null || true`
  4. `rc=0` (`387 B`): `/tmp/runtree-bin/runtree status`
  5. `rc=0` (`6595 B`): `/tmp/runtree-bin/runtree run --help && echo "---" && /tmp/runtree-bin/runtree restart --help && echo "---" && /tmp/runtree-bin/runtree wait --help && echo "---"`
  6. `rc=0` (`5524 B`): `/tmp/runtree-bin/runtree status --json`
  7. `rc=0` (`138 B`): `curl -sS http://localhost:4555/schema && echo && curl -sS http://localhost:4555/health && echo`
  8. `rc=0` (`1665 B`): `/tmp/runtree-bin/runtree run build-schema --dry-run --json`
  9. `rc=0` (`333 B`): `/tmp/runtree-bin/runtree run build-schema --id ca77c48455a6 --json | python3 -c ' import json, re, sys raw = sys.stdin.read() raw = re.sub(r"(token=)[^\"\s\\]+"`
  10. `rc=0` (`387 B`): `/tmp/runtree-bin/runtree status`
  11. `rc=0` (`530 B`): `/tmp/runtree-bin/runtree restart --id ca77c48455a6 --compact --json | python3 -c ' import re, sys raw = sys.stdin.read() raw = re.sub(r"(token=|tok=|tok_b64=|to`
  12. `rc=0` (`5538 B`): `/tmp/runtree-bin/runtree wait --id ca77c48455a6 --compact --json && /tmp/runtree-bin/runtree status --json`
  13. `rc=0` (`159 B`): `URL=$(/tmp/runtree-bin/runtree url api --id ca77c48455a6) && echo "URL=$URL" && curl -sS "$URL/schema" && echo && curl -sS "$URL/health" && echo`
  14. `rc=0` (`240 B`): `/tmp/runtree-bin/runtree verify --id ca77c48455a6 --compact --json`
  15. `rc=0` (`988 B`): `git status && git diff`
- **Log-tool output footprint vs. total tokens:** `0 B` (~`0` est. tokens) out of `69,847` total tokens (`51.05s` agent time, `0.42s` audit/oracle time).
- **CLI errors hit & recovery:** `0` non-zero `runtree` CLI exit(s) (`none`).

## 3. Qualitative AX Rubric (`0–8`)

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Diagnostic funnel efficiency | 1 | Explored `--help`, `status --json`, and subcommand `--help` pages before running `build-schema`. |
| 2 | Primitive selection & correlation | 2 | Discovered `run build-schema --dry-run`, `run build-schema`, `restart`, and `wait` cold with 0 CLI errors. |
| 3 | Token & output discipline | 2 | Zero log-tool bytes (0 B) but higher discovery tokens (69,847 total tokens). |
| 4 | Verification & recovery hygiene | 2 | Verified `wait`, `status --json` (`stale: false`), `/schema`, and `verify`. |

## 4. Product & Skill Gaps Observed

- `staleTasks` in `status --json` and `runtree wait --help` were self-explanatory in cold mode.
