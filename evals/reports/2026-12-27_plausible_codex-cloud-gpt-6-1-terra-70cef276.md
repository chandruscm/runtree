---
protocol_version: 1
protocol_commit: 73080476487e8b4a9d51f8ad02570cbf974705dc
trial_id: 70cef276
date: '2026-12-27'
project: plausible
evaluation_mode: fresh
revision_policy: pinned
scenario: standard
fixture_report: null
baseline_report: null
baseline_runtree_commit: null
repo_url: https://github.com/plausible/analytics
repo_commit: 5b515a28f137fd97d8dc7b3f3501f80e95645082
repo_license: AGPL-3.0-only
runtree_version: 0.2.0
runtree_commit: 73080476487e8b4a9d51f8ad02570cbf974705dc
runtree_dirty: false
binary_sha256: 2547fe485c523844b5f4e872eac763af0592405d5f507ae4aade2c00c4c98158
config_sha256: null
replayable: false
preset: local
selections:
  app: ee
  postgres: local
  clickhouse: local
agent_harness: other
model: gpt-6.1-terra
thinking_level: default
os_arch: Debian 13.7, Linux 6.18.64 x86_64
execution:
  location: cloud
  provider: Codex Cloud
  cpu_count: 4
  memory_gb: 16
  disk_free_gb: 19.1
  docker_available: true
  cache_state: mixed
  sandbox: workspace-write
outcome: blocked
assessment:
  judge_model: gpt-6.3-astra
  comparable: false
  blocker_category: network
  first_failed_gate: 2
  scenario_passed: null
gap_categories:
- ecosystem-quirk
- docs-or-prompt
rubric_score: null
rubric_scores:
  capability_decomposition: null
  env_and_endpoints: null
  worktree_isolation: null
  lifecycle: null
  verification: null
  diagnostics: null
timings_sec:
  turn1_setup: 791.544
  turn2_presets: 117.807
  total_agent_setup: 909.351
  cold_start: 40.3974
  second_worktree_start: null
tokens:
  input: null
  cache_read: null
  output: null
  thinking: null
  total: null
activity:
  agent_turns: 2
  total_tool_calls: null
  runtree_cli_calls: 52
  runtree_cli_errors: 8
verification:
  main_configured: null
  main_passed: null
  linked_configured: null
  linked_passed: null
gates:
  context_uncontaminated: true
  zero_app_source_diff: true
  schema_valid: true
  main_cold_start_and_verify: false
  independent_oracle_main: null
  concurrent_second_worktree: null
  clean_teardown: true
---

# Eval report · plausible · fresh · `70cef276`

## 1. Executive summary and gate results

**Blocked · 2/4 gates.** The browser joined a Phoenix LiveView on the agent’s temporary geolocation fixture. The formal stopped start could not fetch the required DB-IP country database. Both public download attempts returned HTTP 403.

Erlang 28.5.0.9, Elixir 1.20.5, Hex 2.8.0, Node 24.22.1 and Chromium were available. Docker 29.9.2 had PostgreSQL 18 and ClickHouse 25.11.5.8 Alpine cached, with digest prefixes `6ffe8a1f493d` and `80ab46b3af7b`. Mix and npm dependency installation ran during setup. The coordinator built the clean release locally and pinned the project before setup. The 75-minute agent budget excluded independent checks. Public dependency access was restricted to the host allowlist. No replay or matched baseline was selected. Prior Terra trials used macOS and Codex CLI, and Round 4 used Gemini.

## 2. Timing, usage and CLI activity

A fresh Codex Cloud subagent received no parent history. Its first launcher call returned the setup prompt from the candidate in the target checkout. The coordinator resumed the same agent with the catalog request. The audit covered the initial instructions, both responses and the private command record (44 launcher invocations). The agent disclosed a filtered process listing. The complete captured output showed 13 defunct runtree process names, this trial’s own commands and sandbox launch metadata. It contained no other checkout commands, source, previous conversations or evaluation materials. Wall times include dispatch and response delivery. Token counters were unavailable. Unmeasured activity is null.

The explicit EE launch failed when SWC rejected the cache parents. The retry skipped dependency preparation because the directories existed. The agent downloaded the pinned MJML native artifact to an ignored cache and checked its digest against the dependency manifest. It moved resolved values into private per-run configuration files after Ecto failed to reach PostgreSQL. Both migrations then worked. The first turn ended without live app verification because the DB-IP download failed and omitting the database caused an application exit. The CE selection was previewed only. The agent corrected comma-separated diff inputs, looked for preset documentation and recovered via composition help. In Turn 2 it compressed the repository’s small test database into the expected location, launched `-p local`, verified login and registration and observed a WebSocket upgrade. It removed the file before handoff. The tracker watcher still reported the SWC error.

## 3. Main and linked worktrees

Only the intended YAML appeared. The tracked environment files were unchanged and both explain calls succeeded.

**Diagnostic before stopping.** The app in `e949245a1418` was still running with the test database loaded (PID 185695, HTTP 5386). PostgreSQL container `ca85e9a8c558` exposed 5388 and ClickHouse `e4437b7aae57` exposed 5387. Both used anonymous volumes and loopback publications. The agent’s two configured HTTP assertions passed. The coordinator received 200 from `/api/system/health/ready` with PostgreSQL, ClickHouse, site cache and sessions all reporting `ok`. Chromium loaded `/register`, upgraded `/live/websocket` with status 101 and the page’s actual origin and cookies, received an OK LiveView join reply and observed the connected page. This only establishes the live session on the fixture.

**Formal restart.** Stop succeeded and the daemon stayed running with zero active deployments. Bare start created separate containers `209aaeef7272` and `32359b916653` on 5390 and 5389. The `country_database` task failed with HTTP 403 (`TASK_FAILED`, exit 7). The coordinator separately checked both the current and previous month’s public URLs and confirmed the denial. The five-second sample found no active deployment. Verify exited 3 without executing checks. The independent probe could not run against a cold start, and the linked checkout was skipped.

Rollback and final stop left no trial listener or live runner. Docker returned to its empty container and volume inventory and original networks. Daemon shutdown and the final Git and environment audits passed.

## 4. Qualitative rubric

Unscored. The attempt lacked sufficient evidence for a valid setup assessment.

## 5. Product findings

- **[ecosystem-quirk]** SWC rejected both the default and temporary native cache locations. Test the actual tracker build in host preparation. The revised check also looked for a tracker file already tracked at the pin, so the file could exist even after a failed deploy.
- **[docs-or-prompt]** The agent supplied comma-joined pairs on both sides of `inspect diff` and fixed them after the parser hint. Include an example with two space-separated pairs.

## 6. Authored `runtree.yaml`

Withheld the configuration and its digest because it includes literal database and application credentials.
