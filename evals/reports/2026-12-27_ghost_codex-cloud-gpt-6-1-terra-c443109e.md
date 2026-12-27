---
protocol_version: 1
protocol_commit: 73080476487e8b4a9d51f8ad02570cbf974705dc
trial_id: c443109e
date: '2026-12-27'
project: ghost
evaluation_mode: fresh
revision_policy: pinned
scenario: standard
fixture_report: null
baseline_report: null
baseline_runtree_commit: null
repo_url: https://github.com/TryGhost/Ghost
repo_commit: 76f6a366ac67fa2c9809d1c3dd2f63020d5c52b3
repo_license: MIT
runtree_version: 0.2.0
runtree_commit: 73080476487e8b4a9d51f8ad02570cbf974705dc
runtree_dirty: false
binary_sha256: 2547fe485c523844b5f4e872eac763af0592405d5f507ae4aade2c00c4c98158
config_sha256: null
replayable: false
preset: dev
selections:
  app: local
  mailpit: local
  mysql: local
  redis: local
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
outcome: partial
assessment:
  judge_model: gpt-6.3-astra
  comparable: false
  blocker_category: null
  first_failed_gate: 3
  scenario_passed: null
gap_categories:
- ecosystem-quirk
- docs-or-prompt
rubric_score: 8
rubric_scores:
  capability_decomposition: 1
  env_and_endpoints: 2
  worktree_isolation: 0
  lifecycle: 1
  verification: 2
  diagnostics: 2
timings_sec:
  turn1_setup: 403.137
  turn2_presets: 122.801
  total_agent_setup: 525.938
  cold_start: 51.7988
  second_worktree_start: 64.4531
tokens:
  input: null
  cache_read: null
  output: null
  thinking: null
  total: null
activity:
  agent_turns: 2
  total_tool_calls: null
  runtree_cli_calls: 37
  runtree_cli_errors: 2
verification:
  main_configured: 2
  main_passed: 2
  linked_configured: null
  linked_passed: null
gates:
  context_uncontaminated: true
  zero_app_source_diff: true
  schema_valid: true
  main_cold_start_and_verify: true
  independent_oracle_main: true
  concurrent_second_worktree: false
  clean_teardown: true
---

# Eval report · ghost · fresh · `c443109e`

## 1. Executive summary and gate results

**Partial · 3/4 gates.** The primary default served the rendered theme and Admin against the trial database. The linked app exited before readiness because Nx could not open its plugin sockets. Both theme submodules were at the correct revisions.

Node 26.15.1, pnpm 12.30.1, Docker 29.9.2, MySQL 8.4.13 and Redis 7.4 were available. The coordinator pre-pulled the pinned SQL and cache images. The Mailpit image was cached during Turn 1. Its digest prefix was `1f1a10999bb1`, with `32e5836cf953` for MySQL and `6b645a37f49b` for Redis. This host rejected the usual Nx socket directories. Host-specific path constraints and the mid-turn clarification exclude matched comparisons. The coordinator built the clean release locally and pinned the project before setup. The 75-minute agent budget excluded independent checks. Public dependency access was restricted to the host allowlist. No replay or matched baseline was selected. Prior Terra trials used macOS and Codex CLI, and Round 4 used Gemini.

## 2. Timing, usage and CLI activity

A fresh Codex Cloud subagent received no parent history. Its first launcher call returned the setup prompt from the candidate in the target checkout. The coordinator resumed the same agent with the catalog request. The audit covered the initial instructions, both responses and the private command record (27 launcher invocations). The coordinator clarified that normal dependency installs and pinned submodule metadata updates were permitted. A process listing exposed defunct process names and host wrapper metadata without material from another project. Wall times include dispatch and response delivery. Token counters were unavailable. Unmeasured activity is null.

The agent found fixed Compose container names, ports and a gateway stop operation. It selected individual run-named containers and the repository’s existing external infrastructure mode. The agent repaired a missing stop task after inspection and switched from comma-separated diff inputs to separate arguments. The first explicit run passed the Admin check. It repeated the explicit run with a site-origin assertion, verified `dev` live with `-p`, and stopped the runs as instructed by the target checkout. The coordinator tested bare start.

## 3. Main and linked worktrees

Only the YAML appeared. Explain accepted the default and named preset. After confirming zero deployments with the daemon running, the coordinator started `9eab214af9c7`. After five seconds both checks passed. The app supervisor PID 92606 exposed 4533 with backend port 4539. The runner follows a log after launching the stack in the background. The independent check fetched the rendered Ghost 6.85 theme (22,570 bytes) and the Admin HTML shell (1,799 bytes). Five non-localhost sessions used `ghost_dev` and its settings table was populated.

Run-specific containers `61f513ebd22d` (MySQL 4536), `553b32152d0a` (Redis 4537) and `b89a359e2d91` (Mailpit 4531 and SMTP 4534) published on loopback. The SQL and Redis mounts were anonymous volumes. The linked checkout started with uninitialized Casper and Source submodules and hydrated them to `a3f4914` and `3755d8b`. Both tracked trees stayed clean. Separate linked containers published MySQL 4540, Redis 4541 and Mailpit 4532 with SMTP 4538. The app failed on run `edf867a18d10` with `SERVICE_EXITED` (exit 7). Its rollback removed the linked containers. Verify exited 3 without running checks. Only the primary was active, still passing both checks and both HTTP probes with four SQL sessions. The concurrency gate failed.

Outside the timer, the coordinator forwarded a short, owner-only directory using `--env-passthrough NX_SOCKET_DIR`. Nx rejected that location too because the filesystem root was owned by UID 65534. The fallback path again exceeded the socket limit. This diagnostic changed no YAML. Disk space fluctuated during these runs, with no disk error in the failure log.

The primary remained active after worktree removal. Normal stop and daemon shutdown released all runners and ports. Docker initially listed the stopped MySQL container as dead. It disappeared on its own by the next inventory, which matched the original empty container and volume lists and default networks. No manual resource removal was necessary. The final source and environment audit passed.

## 4. Qualitative rubric

| Criterion | Score | Evidence |
|---|---:|---|
| Decomposition | 1 | Core and Admin share the repository launcher. The containers have independent lifecycles. |
| Environment and endpoints | 2 | The API reported the right origin and MySQL connections confirmed the selected store. |
| Worktree isolation | 0 | The longer linked checkout path broke Nx socket creation. |
| Lifecycle | 1 | Bootstrap checks Nx and two theme files but cannot detect lock drift. |
| Verification | 2 | Readiness and verification exercise Admin and confirm the actual site URL. |
| Diagnostics | 2 | Inspection identified a missing task, guided syntax recovery and led to stronger verification before presets. |

## 5. Product findings

- **[ecosystem-quirk]** Nx rejected its usual socket locations because of parent-directory ownership. In the linked path its fallback exceeded the Unix socket length limit. Include path length and ownership in cloud preflight for Nx projects.
- **[docs-or-prompt]** The agent joined multiple pairs with commas for `inspect diff` and then consulted help. Show two separate pairs on at least one side of the setup example.

## 6. Authored `runtree.yaml`

Withheld the full configuration and digest because the file contains the disposable MySQL password.
