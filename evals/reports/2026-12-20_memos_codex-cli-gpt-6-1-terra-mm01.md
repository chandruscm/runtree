---
protocol_version: 1
protocol_commit: null
trial_id: mm01
date: "2026-12-20"
project: memos
evaluation_mode: fresh
revision_policy: pinned
scenario: standard
fixture_report: null
baseline_report: null
baseline_runtree_commit: null
repo_url: "https://github.com/usememos/memos"
repo_commit: "3f0390d2f876fa0fb08e70809b42e5151d422dfd"
repo_license: MIT
runtree_version: "0.1.0-alpha.3"
runtree_commit: "077da94358fad90737714aac2a4a2c7bc8b1d474"
runtree_dirty: true
binary_sha256: "fc7084d126dd40231140a99883fe17a7ea9ae79060d7a499f604047c34bef969"
config_sha256: "f04d05934dcd0eb8b166787108c9efc9052cedca3211fc20f545e9f2009b89a5"
replayable: false
preset: lite
selections: {server: sqlite}
agent_harness: codex-cli
model: gpt-6.1-terra
thinking_level: default
os_arch: "macOS 26.3.2 arm64"
execution:
  location: local
  provider: null
  cpu_count: 10
  memory_gb: 24
  disk_free_gb: 35
  docker_available: false
  cache_state: mixed
  sandbox: codex-workspace-write
outcome: fail
assessment:
  judge_model: gpt-6.3-astra
  comparable: false
  blocker_category: null
  first_failed_gate: 2
  scenario_passed: null
gap_categories: [worktree-or-lifecycle, docs-or-prompt, diagnostic-hint]
rubric_score: 8
rubric_scores:
  capability_decomposition: 2
  env_and_endpoints: 2
  worktree_isolation: 1
  lifecycle: 1
  verification: 1
  diagnostics: 1
timings_sec:
  turn1_setup: 109.9455
  turn2_presets: 33.8166
  total_agent_setup: 143.7621
  cold_start: 2.044
  second_worktree_start: 9.852
tokens:
  input: 971857
  cache_read: 940805
  output: 3460
  thinking: 215
  total: 975317
activity:
  agent_turns: 2
  total_tool_calls: 26
  runtree_cli_calls: 23
  runtree_cli_errors: 5
verification:
  main_configured: 1
  main_passed: 1
  linked_configured: 1
  linked_passed: 1
gates:
  context_uncontaminated: true
  zero_app_source_diff: true
  schema_valid: true
  main_cold_start_and_verify: true
  independent_oracle_main: false
  concurrent_second_worktree: false
  clean_teardown: true
---

# Memos · fresh trial mm01

## 1. Executive Summary & Gate Funnel

**Fail, 2/4 gates.** The default launched a working API, but the root page
contained no application script. The Vite UI was excluded. The developer
request specified SQLite for `lite` and left its UI coverage implicit; the
catalog oracle required a working UI on the default. Two concurrent servers
also opened the same SQLite database. The [current request](../PROJECTS.md#memos)
explicitly requires the UI in `lite` and verification of the second preset.

This was a local protocol pilot without an earlier baseline. The offline release
build used a checkout with uncommitted evaluation files and unchanged Rust sources.
Go 1.27.5, Node 24.15.0 and pnpm 11.0.1 were supplied. Docker was excluded
from this job. Private tool caches started empty; startup measurements reused
the setup build. The setup request allowed eight minutes per turn.

## 2. Timings, Token Usage & Runtree CLI Trajectory

Codex CLI 0.165.0 ran in a new session at the target, then resumed for the
catalog follow-up. Initial instructions and tool history showed target-only
repository reads. Timings include CLI launch. The final cumulative session
counter includes cached input and reasoning output. The 26 model tool calls
produced 29 command events, some with multiple Runtree invocations.

- Consulted `authoring` and `walkthrough` before the first preview.
  `SERVICE_READY_TIMEOUT` (1) occurred during the first Go build.
  `RUN_NOT_FOUND` (1) followed a log request after rollback. After consulting
  `ready` and checking status, the agent increased readiness to five minutes
  and retried successfully.
- `SECTION_NOT_FOUND` (1) for `presets`, an invalid top-level `--schema`
  invocation (1) and `DEF_NOT_FOUND` (1) for `ProjectConfig` preceded a
  successful `docs --schema RuntreeConfig --fields-only` query.
- The agent verified `server=sqlite` live and reused that process for `lite`.
  `dev` received a preview only during setup.

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- **Gate 1:** both `explain` calls passed. HEAD remained pinned. Only the
  untracked YAML was added in main; the linked checkout stayed clean.
- **Gate 2:** after stopping all runs, `lite` started in 2.044 s. Status after
  five seconds and `server.health` passed. `/api/instance/profile` returned
  `26.12.19-dev.3f0390d`. `/` returned a 244-byte HTTP 200 page with a title
  and no script. There was no frontend to exercise the proxy.
- **Gate 3:** main `52aac9a25320` (runner 29919, port 5561) and linked
  `f7e6d9658fb5` (runner 30559, port 5562) passed their health probes and
  served matching version metadata concurrently. Both lacked the UI. `lsof`
  showed application PIDs 29936 and 30960 holding the same database inode.
- **Gate 4:** main survived removal of the linked worktree. A separate
  coordinator launch of `dev` ran both services on ports 5563/5564 and passed
  two configured checks. That diagnostic did not change the default result.
  After stop, zero active runs, daemon stopped, no surviving runners, listeners
  or open database handles. No `.env` files appeared. Removed disposable data.

## 4. Qualitative Rubric

| Criterion | Score | Evidence |
|---|---:|---|
| Capability decomposition | 2 | Independently selectable server and UI with a declared peer reference. |
| Env and endpoints | 2 | Both listeners allocated dynamically; the UI derives its API target. |
| Worktree isolation | 1 | Two live processes, one mutable database. |
| Lifecycle | 1 | Development command launched, but the agent left dependency preparation unverified. |
| Verification | 1 | Successful health checks missed the absent UI. |
| Diagnostics | 1 | Targeted docs and previews, followed by several avoidable lookup errors. |

## 5. Runtree Product Gaps & Improvement Ideas

- **`[worktree-or-lifecycle]`** The literal data path survived worktree creation.
  Show an example of checking actual storage identity alongside distinct ports.
- **`[docs-or-prompt]`** Ask the agent to prove each requested workflow with
  user-visible behavior and disclose when a preset omits part of the application.
- **`[diagnostic-hint]`** A failed first launch left no log target. Consider
  pointing callers to the original startup error when a retry has no live run.

## 6. Authored `runtree.yaml`

Archived for analysis only. The literal temporary directory is unsafe to reuse
across checkouts. This trial is ineligible as a replay fixture.

```yaml
version: 1
project: memos
routing: {mode: direct, host: 127.0.0.1}
services:
  server:
    environments:
      sqlite:
        command: go run -buildvcs=true ./cmd/memos --addr 127.0.0.1 --port {{ port }} --data /tmp/memos-runtree-mm01 --driver sqlite --config-apply off
        route: true
        ready: {http: "{{ origin }}/healthz", timeout: 5m}
        verify:
          health: {http: "{{ origin }}/healthz", status: 200}
  web:
    environments:
      local:
        command: pnpm --dir web dev --host 127.0.0.1 --port {{ port }} --strictPort
        route: true
        env: {DEV_PROXY_SERVER: "{{ services.server.origin }}"}
        ready: {http: "{{ origin }}/"}
        verify:
          proxy: {http: "{{ origin }}/healthz", status: 200}
presets:
  lite: {server: sqlite}
  dev: {server: sqlite, web: local}
defaultPreset: lite
```
