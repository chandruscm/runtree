---
protocol_version: 1
protocol_commit: 73080476487e8b4a9d51f8ad02570cbf974705dc
trial_id: 28a46e91
date: '2026-12-27'
project: opentelemetry-demo
evaluation_mode: fresh
revision_policy: pinned
scenario: standard
fixture_report: null
baseline_report: null
baseline_runtree_commit: null
repo_url: https://github.com/open-telemetry/opentelemetry-demo
repo_commit: 64e6e8d48ea10d91f2e221d62b727f0c74440ef8
repo_license: Apache-2.0
runtree_version: 0.2.0
runtree_commit: 73080476487e8b4a9d51f8ad02570cbf974705dc
runtree_dirty: false
binary_sha256: 2547fe485c523844b5f4e872eac763af0592405d5f507ae4aade2c00c4c98158
config_sha256: null
replayable: false
preset: null
selections: {}
agent_harness: null
model: null
thinking_level: null
os_arch: Debian 13.7, Linux 6.18.64 x86_64
execution:
  location: cloud
  provider: Codex Cloud
  cpu_count: 4
  memory_gb: 16
  disk_free_gb: 26.3
  docker_available: true
  cache_state: cold
  sandbox: workspace-write
outcome: blocked
assessment:
  judge_model: gpt-6.3-astra
  comparable: false
  blocker_category: resources
  first_failed_gate: null
  scenario_passed: null
gap_categories:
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
  turn1_setup: null
  turn2_presets: null
  total_agent_setup: null
  cold_start: null
  second_worktree_start: null
tokens:
  input: null
  cache_read: null
  output: null
  thinking: null
  total: null
activity:
  agent_turns: null
  total_tool_calls: null
  runtree_cli_calls: null
  runtree_cli_errors: null
verification:
  main_configured: null
  main_passed: null
  linked_configured: null
  linked_passed: null
gates:
  context_uncontaminated: null
  zero_app_source_diff: null
  schema_valid: null
  main_cold_start_and_verify: null
  independent_oracle_main: null
  concurrent_second_worktree: null
  clean_teardown: true
---

# Eval report · opentelemetry-demo · fresh · `28a46e91`

## 1. Executive summary and gate results

**Blocked · 1/4 gates.** Preflight stopped before agent dispatch. The host had 5.94 GB free after pulling 21 of 28 images. Two VFS container copies of the 20 cached services in the storefront dependency graph alone were estimated at 7.41 GB.

GNU Make 4.4.1, Docker 29.9.2 with rootless VFS, and Compose 2.40.3 were available. The coordinator verified the checkout SHA, a clean Git tree, an isolated namespace and the candidate setup prompt. All 28 manifests resolved for Linux amd64. The checkout uses floating demo tags. Pulled digest prefixes included `766b9ed43314` for the frontend proxy, `758b936207e7` for the frontend, `154b90c00820` for the product catalog and `3823829974cc` for Jaeger. Manifest availability is specific to this preflight. The coordinator built the clean release locally and pinned the project before setup. The planned 75-minute agent budget was unused. Public dependency access was restricted to the host allowlist. No replay or matched baseline was selected. Prior Terra trials used macOS and Codex CLI, and Round 4 used Gemini.

## 2. Timing, usage and CLI activity

The two-copy capacity requirement in the [project ledger](../PROJECTS.md#opentelemetry-demo) was unmet. No agent received the prompt, so the model, activity, token and setup fields are null. No preset or configuration was authored.

## 3. Main and linked worktrees

The coordinator ran `docker compose -f compose.yaml -f compose.observability.yaml config --format json` and repeated the inspection with `-f compose.full.yaml` before the observability file. The first graph had 25 services, with 24 in the required dependency closure of `frontend-proxy`, including the proxy. The full graph had 28 explicit container names. The collector configuration included a host Docker socket mount. No unmodified stack was launched. A future configuration must omit that mount, isolate the names and constrain published addresses.

The image cache started empty. Available disk fell from 26,347,024,384 to 5,939,605,504 bytes during the pulls. VFS uses deep copies for writable layers. Summing Docker’s inspected image sizes for the 20 cached storefront services gave 3,705,702,434 bytes per copy. The two-copy estimate of 7,411,404,868 bytes excludes container data, the full-only consumers and 4 outstanding storefront images, including OpenSearch, Grafana and the load generator. These capacity estimates use observed image sizes. The preflight ended before a live launch.

No application containers were started. The stop inventory was empty and the active-status query returned `CONFIG_NOT_FOUND`, as expected without a setup file. The proxy, product request, frontend and downstream spans, Kafka consumers and linked checkout were untested. The coordinator released only images acquired by the trial. The final image list was empty, the container, volume and network inventories matched the original state, and no deployment, daemon or linked worktree remained. The checkout was unchanged.

## 4. Qualitative rubric

Unscored. The attempt lacked sufficient evidence for a valid setup assessment.

## 5. Product findings

- **[ecosystem-quirk]** Size the host for both expanded stacks and the image cache. Repeat on a larger disk or a copy-on-write driver after inspecting the current image digests and Compose overlays.

## 6. Authored `runtree.yaml`

No setup ran. There is no configuration to archive or replay.
