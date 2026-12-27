---
protocol_version: 1
protocol_commit: 73080476487e8b4a9d51f8ad02570cbf974705dc
trial_id: ddf11f8b
date: '2026-12-27'
project: langfuse
evaluation_mode: fresh
revision_policy: pinned
scenario: standard
fixture_report: null
baseline_report: null
baseline_runtree_commit: null
repo_url: https://github.com/langfuse/langfuse
repo_commit: 8c2cdc7bff426524d636f3081d38ab3bcb3bf10a
repo_license: MIT
runtree_version: 0.2.0
runtree_commit: 73080476487e8b4a9d51f8ad02570cbf974705dc
runtree_dirty: false
binary_sha256: 2547fe485c523844b5f4e872eac763af0592405d5f507ae4aade2c00c4c98158
config_sha256: null
replayable: false
preset: dev
selections:
  web: dev
  worker: dev
  postgres: local
  clickhouse: local
  redis: local
  minio: local
agent_harness: other
model: gpt-6.1-terra
thinking_level: default
os_arch: Debian 13.7, Linux 6.18.64 x86_64
execution:
  location: cloud
  provider: Codex Cloud
  cpu_count: 4
  memory_gb: 16
  disk_free_gb: 17.4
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
- diagnostic-hint
- ecosystem-quirk
rubric_score: null
rubric_scores:
  capability_decomposition: null
  env_and_endpoints: null
  worktree_isolation: null
  lifecycle: null
  verification: null
  diagnostics: null
timings_sec:
  turn1_setup: 144.028
  turn2_presets: 134.855
  total_agent_setup: 278.883
  cold_start: 5.8956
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
  runtree_cli_calls: 34
  runtree_cli_errors: 6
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

# Eval report · langfuse · fresh · `ddf11f8b`

## 1. Executive summary and gate results

**Blocked · 2/4 gates.** The six-service default resolved. Prisma generation stopped the build before the application could launch. A separate three-store diagnostic passed SQL and Redis probes.

Node 26.15.1, pnpm 12.23.0, migrate 4.19.1, Docker 29.9.2 and Compose 2.40.3 were available. Pre-pulled images included PostgreSQL 17, ClickHouse 26.8.36.3 and Redis 7.2.4 (digest prefixes `00bac32e99d4`, `d426d2f612e1` and `5a93f6b2e391`). The stock MinIO registry returned 403. The agent knew that a different MinIO distribution and client were cached. It retained the stock reference. The coordinator built the clean release locally and pinned the project before setup. The 75-minute agent budget excluded independent checks. Public dependency access was restricted to the host allowlist. No replay or matched baseline was selected. Prior Terra trials used macOS and Codex CLI, and Round 4 used Gemini.

## 2. Timing, usage and CLI activity

A fresh Codex Cloud subagent received no parent history. Its first launcher call returned the setup prompt from the candidate in the target checkout. The coordinator resumed the same agent with the catalog request. The audit covered the initial instructions, both responses and the private command record (22 launcher invocations). When the agent asked who should expand the setup in Turn 2, the coordinator confirmed the agent should complete the request. No configuration edits were supplied. Wall times include dispatch and response delivery. Token counters were unavailable. Unmeasured activity is null.

The first explicit web start installed the workspace. Next interpreted `--hostname` as a directory because of an extra argument separator. The agent removed it and reached TCP readiness. Web verification failed with a missing shared FIPS module. A targeted retry found the service had exited. The agent added generation and a shared build but the Prisma engine download failed. In Turn 2 the agent added web, worker and four local stores. It attempted the preset and hit the same preparation error. Afterward it revised the migration inputs, protected the checkout against an existing .env overriding them, set the worker host and port and previewed the final configuration. No live application selection passed.

## 3. Main and linked worktrees

Only the intended YAML appeared. Explain accepted the default and named preset. The daemon remained running after stop with no active deployment. Bare start failed in `shared-build` with `TASK_FAILED` (exit 7). The Linux OpenSSL 3 schema engine checksum at Prisma revision `c2990dca591c` returned HTTP 403. The coordinator separately checked both the checksum and engine archive and confirmed 403 for both. The five-second sample found zero active runs. Verify exited 3 without executing checks. There was no worker, database-aware web health, sign-in or S3 bucket result. No linked launch was attempted.

Outside the timer, an explicit selection of just PostgreSQL, ClickHouse and Redis started run `db141123bd03` using the same configuration. After five seconds the coordinator independently queried both databases with `SELECT 1` and received an authenticated Redis PONG. PostgreSQL container `9baa71d1d588` published 4849, ClickHouse `6aca81cfb899` published 4847 and 4848, and Redis `10b16ddeb5c8` published 4850. All publications were loopback-only. This diagnostic did not run application migrations.

Stop removed all three runners, four listeners and trial containers. The daemon was down and Docker returned to its original networks with no containers or volumes. The final source and environment audit passed.

## 4. Qualitative rubric

Unscored. The attempt lacked sufficient evidence for a valid setup assessment.

## 5. Product findings

- **[diagnostic-hint]** After web verification failed, a targeted retry returned `SERVICE_NOT_RUNNING`. Include the runner state and a path to the exit logs when a verification retry is no longer viable.
- **[ecosystem-quirk]** The extra pnpm separator made Next interpret an option as a directory. Confirm the effective application arguments before diagnosing a readiness timeout.

## 6. Authored `runtree.yaml`

Withheld the configuration and digest because the file contains literal development credentials.
