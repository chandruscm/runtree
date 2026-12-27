---
protocol_version: 1
protocol_commit: 73080476487e8b4a9d51f8ad02570cbf974705dc
trial_id: 51932d24
date: '2026-12-27'
project: paperless-ngx
evaluation_mode: fresh
revision_policy: pinned
scenario: standard
fixture_report: null
baseline_report: null
baseline_runtree_commit: null
repo_url: https://github.com/paperless-ngx/paperless-ngx
repo_commit: 75ae37b0a07869634a825215d8011a1c06799fd5
repo_license: GPL-3.0-only
runtree_version: 0.2.0
runtree_commit: 73080476487e8b4a9d51f8ad02570cbf974705dc
runtree_dirty: false
binary_sha256: 2547fe485c523844b5f4e872eac763af0592405d5f507ae4aade2c00c4c98158
config_sha256: null
replayable: false
preset: ingest
selections:
  app: local
  broker: local
  consumer: local
  ui: local
  worker: local
agent_harness: other
model: gpt-6.1-terra
thinking_level: default
os_arch: Debian 13.7, Linux 6.18.64 x86_64
execution:
  location: cloud
  provider: Codex Cloud
  cpu_count: 4
  memory_gb: 16
  disk_free_gb: 31.3
  docker_available: true
  cache_state: mixed
  sandbox: workspace-write
outcome: pass
assessment:
  judge_model: gpt-6.3-astra
  comparable: true
  blocker_category: null
  first_failed_gate: null
  scenario_passed: null
gap_categories:
- diagnostic-hint
- ecosystem-quirk
rubric_score: 10
rubric_scores:
  capability_decomposition: 2
  env_and_endpoints: 2
  worktree_isolation: 2
  lifecycle: 1
  verification: 1
  diagnostics: 2
timings_sec:
  turn1_setup: 147.536
  turn2_presets: 172.874
  total_agent_setup: 320.41
  cold_start: 34.9675
  second_worktree_start: 43.6946
tokens:
  input: null
  cache_read: null
  output: null
  thinking: null
  total: null
activity:
  agent_turns: 2
  total_tool_calls: null
  runtree_cli_calls: 32
  runtree_cli_errors: 4
verification:
  main_configured: 2
  main_passed: 2
  linked_configured: 2
  linked_passed: 2
gates:
  context_uncontaminated: true
  zero_app_source_diff: true
  schema_valid: true
  main_cold_start_and_verify: true
  independent_oracle_main: true
  concurrent_second_worktree: true
  clean_teardown: true
---

# Eval report · paperless-ngx · fresh · `51932d24`

## 1. Executive summary and gate results

**Pass · 4/4 gates.** The ingest preset started five services. An authenticated browser loaded Angular and the document search API found the expected text through both the direct and proxied endpoints. The configuration is withheld because it includes literal signing material.

Python 3.12.14, uv 0.13.9, Node 24.22.3, pnpm 11.15.1, Redis 8.0.2, SQLite, Tesseract, Ghostscript, FFmpeg and Chromium were available. Package tools used the cloud proxy. This test covered plain text, without OCR or an external provider. The coordinator built the clean release locally and pinned the project before setup. The 75-minute agent budget excluded independent checks. Public dependency access was restricted to the host allowlist. No replay or matched baseline was selected. Prior Terra trials used macOS and Codex CLI, and Round 4 used Gemini.

## 2. Timing, usage and CLI activity

A fresh Codex Cloud subagent received no parent history. Its first launcher call returned the setup prompt from the candidate in the target checkout. The coordinator resumed the same agent with the catalog request. The audit covered the initial instructions, both responses and the private command record (25 launcher invocations). A post-handoff context check confirmed that the parent message supplied only launcher and confinement instructions. The only other user context was the host environment description. Wall times include dispatch and response delivery. Token counters were unavailable. Unmeasured activity is null.

After initializing the file and reviewing the schemas, the agent followed the unknown-field hint to move `dir` under the environment. It corrected comma-separated diff inputs using the error hint. Both the API and broker pair and the four-service selection with a worker and consumer ran live. The second turn used the Angular production environment with a runtime proxy to avoid the fixed development backend on port 8000. The first UI probe expected the wrong root element. The agent inspected the entry HTML, changed the probe, requested a forced stop and retried after cancellation. Bare start passed. The handoff identified the correct per-run consumption directory.

## 3. Main and linked worktrees

Both tracked environment files matched their original hashes. The primary checkout had only the new YAML. Both explain calls succeeded. The coordinator stopped three active selections, kept the daemon running and started the default. Run `9cc48b70e55b` had Redis PID 60353 on 4428, Django PID 60421 on 4430, UI PID 60435 on 4431, consumer PID 60432 and worker PID 60529. The API and proxy checks both passed. Chromium loaded Angular 22.3.0 with a disposable authenticated session and requested the API on the UI origin. A unique text file dropped into the consumption directory appeared with the expected title and content in the search index, directly and through the UI.

Linked run `cb03330b0d78` used Redis PID 60914 on 4429, Django PID 60947 on 4432, UI PID 60961 on 4433, consumer PID 60958 and worker PID 61097. Each checkout passed 2/2 while both were running. Chromium reached the corresponding API through each UI origin. Separate SQLite inodes (434615 and 456140) and fresh markers confirmed isolation. Each API and UI proxy found its own new document and neither API search returned the other marker. All ten processes were running after ingestion. The coordinator deleted the trial documents through the API and removed the local accounts.

Removal of the linked worktree left the primary running. Stopping the last run and daemon released all ten managed processes and six listeners. Git and environment hashes stayed clean in both checkouts. No Docker resources were used.

## 4. Qualitative rubric

| Criterion | Score | Evidence |
|---|---:|---|
| Decomposition | 2 | Django, Redis, UI, consumer and worker have separate entries with shared backend settings. |
| Environment and endpoints | 2 | The generated proxy targets the selected backend and the browser used that proxy. |
| Worktree isolation | 2 | Distinct data directories, queues and search results isolated the checkouts. |
| Lifecycle | 1 | The dependency checks only sample installed executables. Migrations run at each start. |
| Verification | 1 | API and proxy checks passed but neither background process has a readiness or ingestion assertion. |
| Diagnostics | 2 | The agent used both field placement and diff hints immediately, then inspected the actual HTML to fix readiness. |

## 5. Product findings

- **[diagnostic-hint]** A forced stop returned `DEPLOYMENT_BUSY` after 10.05 seconds and recommended passing `--force` despite that flag already being present. Start returned `START_CANCELLED` about six seconds later. The retry succeeded. Report cancellation in progress and suggest a status check when rollback outlasts the lock wait.
- **[ecosystem-quirk]** The Angular development environment hardcodes the backend. The production environment with a per-run development proxy reached the selected API. Verify the proxy with a real request and match the actual root element.

## 6. Authored `runtree.yaml`

Withheld the entire file and digest. The AI-authored configuration contains a fixed development signing value used by the live Django processes. No reusable credential or partial YAML is published.
