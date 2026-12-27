---
protocol_version: 1
protocol_commit: 73080476487e8b4a9d51f8ad02570cbf974705dc
trial_id: 70368fb7
date: '2026-12-26'
project: memos
evaluation_mode: fresh
revision_policy: pinned
scenario: standard
fixture_report: null
baseline_report: null
baseline_runtree_commit: null
repo_url: https://github.com/usememos/memos
repo_commit: 3f0390d2f876fa0fb08e70809b42e5151d422dfd
repo_license: MIT
runtree_version: 0.2.0
runtree_commit: 73080476487e8b4a9d51f8ad02570cbf974705dc
runtree_dirty: false
binary_sha256: 2547fe485c523844b5f4e872eac763af0592405d5f507ae4aade2c00c4c98158
config_sha256: 9d7a996ed61c095740212e603a9d45e1d0e15e61c38ae6b4ceb8d42ced3c6aa9
replayable: true
preset: lite
selections:
  app: local
  web: dev
agent_harness: other
model: gpt-6.1-terra
thinking_level: default
os_arch: Debian 13.7, Linux 6.18.64 x86_64
execution:
  location: cloud
  provider: Codex Cloud
  cpu_count: 4
  memory_gb: 16
  disk_free_gb: 31.4
  docker_available: true
  cache_state: mixed
  sandbox: workspace-write
outcome: pass
assessment:
  judge_model: gpt-6.3-astra
  comparable: false
  blocker_category: null
  first_failed_gate: null
  scenario_passed: null
gap_categories:
- diagnostic-hint
rubric_score: 10
rubric_scores:
  capability_decomposition: 1
  env_and_endpoints: 2
  worktree_isolation: 2
  lifecycle: 1
  verification: 2
  diagnostics: 2
timings_sec:
  turn1_setup: 287.331
  turn2_presets: 29.315
  total_agent_setup: 316.646
  cold_start: 2.3015
  second_worktree_start: 25.4513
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
  runtree_cli_errors: 2
verification:
  main_configured: 4
  main_passed: 4
  linked_configured: 4
  linked_passed: 4
gates:
  context_uncontaminated: true
  zero_app_source_diff: true
  schema_valid: true
  main_cold_start_and_verify: true
  independent_oracle_main: true
  concurrent_second_worktree: true
  clean_teardown: true
---

# Eval report · memos · fresh · `70368fb7`

## 1. Executive summary and gate results

**Pass · 4/4 gates.** Both requested names started a working SQLite API and Vite frontend. The browser reached the real setup page in both checkouts. The two names resolve to the same selection.

Go 1.27.5, Node 24.22.3, pnpm 11.0.1 and Chromium were available. The Go proxy redirected five large modules to a denied host. The coordinator prepared a local cache from the exact upstream tags using the Go module zip library. The project checksums and offline module verification passed. A host toolchain build competed for CPU during initial compilation. The coordinator built the clean release locally and pinned the project before setup. The 75-minute agent budget excluded independent checks. Public dependency access was restricted to the host allowlist. No replay or matched baseline was selected. Prior Terra trials used macOS and Codex CLI, and Round 4 used Gemini.

## 2. Timing, usage and CLI activity

A fresh Codex Cloud subagent received no parent history. Its first launcher call returned the setup prompt from the candidate in the target checkout. The coordinator resumed the same agent with the catalog request. The audit covered the initial instructions, both responses and the private command record (24 launcher invocations). The process listing exposed two defunct process names only. Shared build load precludes a matched timing comparison. Wall times include dispatch and response delivery. Token counters were unavailable. Unmeasured activity is null.

The agent read authoring, task, readiness and verification guidance plus all three schemas. It started the API alone and the paired UI with explicit selections, with 2/2 and 4/4 checks respectively. `INVALID_SELECTION` occurred twice. The agent consulted help and split a comma-joined diff selection into two arguments. After `start dev` failed, it inspected the config and used `start --preset dev`. Bare start and the named command both succeeded.

## 3. Main and linked worktrees

Only the intended YAML appeared. Both presets passed explain. The coordinator stopped the two active selections, kept the daemon running and started the default `lite` (`app=local web=dev`). Five seconds later, `a35d98828615` had API PID 31131 on 4841 and web PID 31261 on 4842. All four checks passed. Direct and proxied instance profiles returned version `26.12.19-dev.3f0390d`. Chromium loaded the JS entry point and rendered the administrator setup form.

Linked run `c68a322afb5b` had API PID 31951 on 4843 and web PID 32603 on 4844. Both checkouts passed 4/4 concurrently. The browser and profile checks passed again on each. Vite reported the corresponding API port in each checkout. The profile's `instanceUrl` was empty, so it could not establish routing by itself. SQLite files had distinct inodes (269613 and 317199) under their respective run directories. The coordinator also verified `dev` live with 4/4 checks on the same primary run. Neither preset requested Postgres because the agent had not modeled it.

Removing the linked worktree left the primary running. Stopping the final owner and daemon released all four ports and processes. Both Git audits stayed clean apart from the new YAML. No containers remained.

## 4. Qualitative rubric

| Criterion | Score | Evidence |
|---|---:|---|
| Decomposition | 1 | The API and UI are independent services. The two requested preset names duplicate one selection. |
| Environment and endpoints | 2 | The Vite target derives from the selected API origin. |
| Worktree isolation | 2 | Each run used a separate database and listener pair. |
| Lifecycle | 1 | The Vite existence check misses dependency drift. |
| Verification | 2 | Health, profile and UI checks exercise the proxy and reject the placeholder frontend. |
| Diagnostics | 2 | The agent used preview and documentation and recovered both selection errors. |

## 5. Product findings

- **[diagnostic-hint]** The comma-separated selection error explains the correct syntax. For a bare argument matching a known preset, suggest `start -p NAME` in the same way.

## 6. Authored `runtree.yaml`

The configuration below matches the original bytes. Use the prerequisites in section 1.

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: memos
routing: {mode: direct, host: 127.0.0.1}
services:
  app:
    environments:
      local:
        command: go run -buildvcs=true ./cmd/memos --addr 127.0.0.1 --port {{ port }} --data '{{ run.dir }}/data'
        route: true
        ready: {http: "{{ origin }}/healthz", timeout: 5m}
        verify:
          health: {http: "{{ origin }}/healthz", bodyContains: "Service ready."}
          profile: {http: "{{ origin }}/api/instance/profile", status: 200}
  web:
    environments:
      dev:
        dir: web
        command: pnpm dev --host 127.0.0.1 --port {{ port }} --strictPort
        stdio: pipe
        route: true
        env:
          DEV_PROXY_SERVER: "{{ services.app.origin }}"
        dependsOn: [app]
        prepare: [web-install]
        ready: {tcp: "127.0.0.1:{{ port }}", timeout: 2m}
        verify:
          page: {http: "{{ origin }}/", bodyContains: '/src/main.tsx'}
          proxy: {http: "{{ origin }}/healthz", bodyContains: "Service ready."}
tasks:
  web-install:
    dir: web
    scope: worktree
    timeout: 10m
    check: test -x node_modules/.bin/vite
    command: pnpm install --frozen-lockfile
presets:
  lite: {app: local, web: dev}
  dev: {app: local, web: dev}
defaultPreset: lite
```
