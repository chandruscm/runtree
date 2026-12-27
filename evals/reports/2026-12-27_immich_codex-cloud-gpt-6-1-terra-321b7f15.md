---
protocol_version: 1
protocol_commit: 73080476487e8b4a9d51f8ad02570cbf974705dc
trial_id: 321b7f15
date: '2026-12-27'
project: immich
evaluation_mode: fresh
revision_policy: pinned
scenario: standard
fixture_report: null
baseline_report: null
baseline_runtree_commit: null
repo_url: https://github.com/immich-app/immich
repo_commit: 5b14411764a781db201da9f6ae9752f7809ae50e
repo_license: AGPL-3.0-only
runtree_version: 0.2.0
runtree_commit: 73080476487e8b4a9d51f8ad02570cbf974705dc
runtree_dirty: false
binary_sha256: 2547fe485c523844b5f4e872eac763af0592405d5f507ae4aade2c00c4c98158
config_sha256: null
replayable: false
preset: dev
selections:
  database: local
  redis: local
  ml: local
  server: dev
  web: local
agent_harness: other
model: gpt-6.1-terra
thinking_level: default
os_arch: Debian 13.7, Linux 6.18.64 x86_64
execution:
  location: cloud
  provider: Codex Cloud
  cpu_count: 4
  memory_gb: 16
  disk_free_gb: 12.8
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
- worktree-or-lifecycle
- diagnostic-hint
rubric_score: null
rubric_scores:
  capability_decomposition: null
  env_and_endpoints: null
  worktree_isolation: null
  lifecycle: null
  verification: null
  diagnostics: null
timings_sec:
  turn1_setup: 201.959
  turn2_presets: 874.87
  total_agent_setup: 1076.829
  cold_start: 0.0763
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
  runtree_cli_calls: 45
  runtree_cli_errors: 9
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

# Eval report · immich · fresh · `321b7f15`

## 1. Executive summary and gate results

**Blocked · 2/4 gates.** Both requested presets stopped while fetching GeoNames data. A standalone web listener, PostgreSQL and Valkey readiness, and an independent ML service start were observed during setup. Neither the application path nor simultaneous isolation could be verified.

The host supplied Node 26.15.1, pnpm 12.26.0, mise 2026.12.19 and Rust 1.101.0 in place of 1.100.1, with four build jobs and reduced build artifacts. Native tools included libvips 8.19.0 and NASM 2.16.03. Docker 29.9.2 with Compose 2.40.3 cached the project’s PostgreSQL 19 VectorChord 1.5.0 upgrade image, Valkey 9 and the ML image tagged with the target SHA. The respective digest prefixes were `2f889bba4bae`, `1789cb9924bd` and `c59d2539488c`. The ML label referenced an earlier build at `e0a1f805e`. The coordinator checked that its machine-learning tree and the target tree both resolved to `fae77604c040ce9d7c6c1e4689aeed5133334c9a`, consistent with upstream image reuse. The coordinator built the clean release locally and pinned the project before setup. The 75-minute agent budget excluded independent checks. Public dependency access was restricted to the host allowlist. No replay or matched baseline was selected. Prior Terra trials used macOS and Codex CLI, and Round 4 used Gemini.

## 2. Timing, usage and CLI activity

A fresh Codex Cloud subagent received no parent history. Its first launcher call returned the setup prompt from the candidate in the target checkout. The coordinator resumed the same agent with the catalog request. The audit covered the initial instructions, both responses and the private command record (57 launcher invocations). The coordinator reiterated local-only application traffic during the first install, before any hosted demo launched, and clarified in the second turn that public dataset downloads were allowed. These interventions exclude the attempt from comparisons. Wall times include dispatch and response delivery. Token counters were unavailable. Unmeasured activity is null.

Automatic tool installation failed on Rust filesystem access and Sigstore connectivity. Disabling automatic installation allowed the agent to build the SDK and open the local web UI. The UI alone expected an API on 2283. The second turn built the native addon and added the requested presets. Positional previews of both names failed, as did the first preset comparison. The agent recovered with the preset flags.

A preliminary `no-ml` run reached migrations. The metadata worker exited on a missing `geodata-date.txt` while the Nest watcher waited for changes. By ID, stop returned `DEPLOYMENT_BUSY` and the forced retry returned `RUN_NOT_FOUND`. The pending start reported `START_CANCELLED`. The agent explicitly stopped the two named database and cache containers. This sequence does not establish how long they would have remained without manual intervention.

The agent added worktree-scoped geodata preparation and pointed the server to that directory. The new task stopped on HTTP 403. The agent checked alternatives without substituting a partial dataset. The standalone ML service passed its HTTP readiness check at `/ping` and stopped cleanly. Inference with offline model loading remains untested.

## 3. Main and linked worktrees

Only `runtree.yaml` appeared. The default and both named explanations succeeded. Docker services used run-specific names and loopback port mappings. The coordinator confirmed zero active deployments before the default start. The `geodata` task for `dev` exited 22 on the first GeoNames download. runtree reported `TASK_FAILED` with exit 7 and captured the HTTP 403. After five seconds there was no active deployment and verification exited 3 without executing checks. The separate `no-ml` start returned the same error. Neither attempt created containers.

The coordinator independently confirmed proxy denials for the administrative codes and cities archive. A live API, browser path, integration with the ML endpoint and two-worktree media isolation could not be tested. The final stop and daemon shutdown left no active deployment, trial container, volume, network, live listener or linked checkout. Tracked files and existing environment files were unchanged.

## 4. Qualitative rubric

Unscored. The attempt lacked sufficient evidence for a valid setup assessment.

## 5. Product findings

- **[ecosystem-quirk]** Stage the complete GeoNames and Natural Earth datasets on a permitted host, then rerun both server modes. A watcher can survive a worker exit. Check the API through the web service as well as directly.
- **[worktree-or-lifecycle]** Recheck pending-start cancellation with external containers and record their lifetimes before manual cleanup. The commands returned conflicting signals about the pending run.
- **[diagnostic-hint]** On a positional preset match, show the working form, such as `start -p no-ml`.

## 6. Authored `runtree.yaml`

Withheld because the configuration embeds a local database password. No configuration digest or replay approval is supplied.
