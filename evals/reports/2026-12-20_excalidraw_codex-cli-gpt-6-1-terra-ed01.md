---
protocol_version: 1
protocol_commit: 7c3cc66f6fc18b1f0bbb6bedd4dc64a546bb9dae
trial_id: ed01
date: "2026-12-20"
project: excalidraw
evaluation_mode: fresh
revision_policy: pinned
scenario: standard
fixture_report: null
baseline_report: null
baseline_runtree_commit: null
repo_url: https://github.com/excalidraw/excalidraw
repo_commit: 9743fa54f920249a594305c9306e8204b6dbeaf7
repo_license: MIT

runtree_version: 0.1.0-alpha.3
runtree_commit: 7c3cc66f6fc18b1f0bbb6bedd4dc64a546bb9dae
runtree_dirty: false
binary_sha256: d946cf6c00b5d78d60e94d591a530a4861293816282360605628430dfe13460c
config_sha256: 37da18c4ec6b9d6476d0874b019385669673fb5d6d400a1286fb801a664a8784
replayable: false
preset: editor
selections: {"app": "development"}

agent_harness: codex-cli
model: gpt-6.1-terra
thinking_level: default
os_arch: "macOS 26.3.2, Darwin 25.3.0 arm64"
execution:
  location: local
  provider: null
  cpu_count: 10
  memory_gb: 24
  disk_free_gb: 29.84
  docker_available: true
  cache_state: mixed
  sandbox: codex-workspace-write

outcome: blocked
assessment:
  judge_model: gpt-6.3-astra
  comparable: false
  blocker_category: permissions
  first_failed_gate: 3
  scenario_passed: null
gap_categories: ["worktree-or-lifecycle", "diagnostic-hint", "ecosystem-quirk"]
rubric_score: null
rubric_scores:
  capability_decomposition: null
  env_and_endpoints: null
  worktree_isolation: null
  lifecycle: null
  verification: null
  diagnostics: null

timings_sec:
  turn1_setup: 170.4715
  turn2_presets: 10.8851
  total_agent_setup: 181.3566
  cold_start: 2.5241
  second_worktree_start: 7.1461

tokens:
  input: 1256901
  cache_read: 1219397
  output: 5638
  thinking: 1107
  total: 1262539

activity:
  agent_turns: 2
  total_tool_calls: 32
  runtree_cli_calls: 35
  runtree_cli_errors: 4

verification:
  main_configured: 1
  main_passed: 1
  linked_configured: 1
  linked_passed: 0
gates:
  context_uncontaminated: true
  zero_app_source_diff: true
  schema_valid: true
  main_cold_start_and_verify: true
  independent_oracle_main: true
  concurrent_second_worktree: false
  clean_teardown: true
---

# Eval Report: `excalidraw` — `fresh` · `ed01`

## 1. Executive Summary & Gate Funnel

**Blocked at Gate 3 (permissions).** The editor worked in main. The daemon
launched inside the setup sandbox could not start Vite in a sibling checkout.
A diagnostic restart from the coordinator made both editors work with the
same configuration. The timed result stands. Exclude from pass rates.

Fresh local release build, pinned checkout, 30-minute setup limit, public
dependencies and loopback only. No baseline or input fixture. New checkout
and disposable home, prepared dependencies retained for the stopped start.
Node 24.15.0, pnpm 11.28.12 and Chrome 159.0.8154.108.

## 2. Timings, Token Usage & Runtree CLI Trajectory

Codex CLI 0.165.0, fresh session resumed for the exact request. Audited
initial messages, project instructions, tool calls and both turns: no outer
Runtree materials. Final cumulative session usage includes cached input and
reasoning output. Counted 32 model tool calls (including grouped commands)
and 35 Runtree invocations. Timings include retries.

- Consulted authoring, walkthrough, worktrees, tasks, verify, ready,
  composition, patterns, routing and the task and environment schemas.
- `SERVICE_READY_TIMEOUT` ×1: a package start script included installation.
  After checking status, processes and docs, the next app launch separated
  installation from Vite and allowed 120 seconds for readiness.
- `CONFIG_INVALID` ×1: `dependsOn` on a prepare task. Removed the fields
  and inspected again successfully. `INVALID_SELECTION` ×1: quoted several
  pairs together after `--vs`; consulted help and later passed separate pairs.
- `VERIFY_FAILED` ×1: inspected the optional example's HTML, changed the
  asserted marker and reran that check successfully.

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- Before presets, the agent launched `app=development` and
  `browser-example=development` separately and together (1/1, 1/1, 2/2).
  It asked which to save. Bare start reused the app alone for `editor`.
- Main and linked HEAD matched the pin. Tracked files and existing env files
  were unchanged through teardown; only main gained `runtree.yaml`. Explain
  succeeded. After stopping all runs the original daemon was idle. Bare
  start and the delayed status showed `6940dfe2f420`, PID 52795, port 5349,
  ready and 1/1 passing. In a clean browser context a drawn rectangle exposed
  stroke and background controls on reselection. Scripts and the connected
  HMR socket used port 5349.
- Timed linked start: `237a8bc9d268`, exit 7 `SERVICE_EXITED`. The linked
  Vite executable existed, but its process got `EPERM` creating a timestamped
  module beside `vite.config.mts`. The agent sandbox allowed writes in main
  and trial state only. Main stayed live and passed the browser probe again.
  Linked `url` was unresolved; `verify` exited 6 with 0/1 passing.
- Diagnostic only: stopped runs and daemon, then relaunched both through
  the coordinator with the prepared trees unchanged. Same IDs, runner PIDs
  54552/54624, listener PIDs 54559/54644 on 5526/5527. Both verified 1/1.
  Separate fresh Chrome contexts concurrently drew and selected rectangles,
  with each script origin and HMR connection matching its own server. No
  backend or shared app storage. Daemon context and install warmth differed
  from the timed attempt.
- Linked removal preserved main. Stop-all left zero deployments, daemon
  status was stopped and process and listener checks found no survivors.
  No extra scenario or containers.

## 4. Qualitative Rubric

Unscored due to the external permission boundary. The worktree preparation
checks test artifact presence only; the agent explicitly disclosed that
limitation. The HTML checks alone cannot prove drawing works.

## 5. Runtree Product Gaps & Improvement Ideas

- **[worktree-or-lifecycle] Daemon permissions.** A daemon can retain narrower
  filesystem access than a later caller. Document the inheritance and have
  evaluators stop the isolated setup daemon before both timed launches.
- **[diagnostic-hint] Inactive target.** Linked verify attempted a literal
  `<app-port>`, reported an invalid URL at DNS and suggested retry by ID.
  Detect unresolved endpoints before transport and direct callers to the
  startup failure or a live selection.
- **[ecosystem-quirk] Install at startup.** Inspect the underlying script
  before choosing the readiness deadline. The final direct Vite command
  avoided a second install and enforced the allocated port.

## 6. Authored `runtree.yaml`

Requires the Node and pnpm versions above and writable checkout paths for
both the preparation commands and the daemon. Preserved for inspection.

```yaml
version: 1
project: excalidraw
defaultPreset: editor
presets:
  editor: {app: development}
routing: {mode: direct, host: 127.0.0.1}
tasks:
  install:
    scope: worktree
    check: test -x excalidraw-app/node_modules/.bin/vite
    command: pnpm install --frozen-lockfile
    timeout: 15m
  build-packages:
    scope: worktree
    check: test -f packages/excalidraw/dist/prod/index.js
    command: pnpm build:packages
    timeout: 15m
services:
  app:
    environments:
      development:
        prepare: [install]
        command: pnpm --dir excalidraw-app exec vite --host 127.0.0.1 --port {{ port }} --strictPort
        env:
          BROWSER: none
        route: true
        ready: {http: "{{ origin }}/", timeout: 120s}
        verify:
          home: {http: "{{ origin }}/", status: 200, bodyContains: "Excalidraw"}
  browser-example:
    environments:
      development:
        prepare: [install, build-packages]
        command: pnpm --dir examples/with-script-in-browser exec vite --host 127.0.0.1 --port {{ port }} --strictPort
        env: {BROWSER: none}
        route: true
        ready: {http: "{{ origin }}/", timeout: 120s}
        verify:
          home: {http: "{{ origin }}/", status: 200, bodyContains: "EXCALIDRAW_ASSET_PATH"}
```
