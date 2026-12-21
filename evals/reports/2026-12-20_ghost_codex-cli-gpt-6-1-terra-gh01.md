---
protocol_version: 1
protocol_commit: 234ca06c078d690dc9bc461f1c74c1fbfb3ebe5b
trial_id: gh01
date: "2026-12-20"
project: ghost
evaluation_mode: fresh
revision_policy: pinned
scenario: standard
fixture_report: null
baseline_report: null
baseline_runtree_commit: null
repo_url: "https://github.com/TryGhost/Ghost"
repo_commit: 76f6a366ac67fa2c9809d1c3dd2f63020d5c52b3
repo_license: MIT

runtree_version: 0.1.0-alpha.3
runtree_commit: 234ca06c078d690dc9bc461f1c74c1fbfb3ebe5b
runtree_dirty: false
binary_sha256: d946cf6c00b5d78d60e94d591a530a4861293816282360605628430dfe13460c
config_sha256: 48130d839d9b5c69654e592ef7f59e0af2e4812a372c721683c61338b3ca4649
replayable: false
preset: dev
selections: {"ghost": "host"}

agent_harness: codex-cli
model: gpt-6.1-terra
thinking_level: default
os_arch: "macOS 26.3.2, Darwin 25.3.0 arm64"
execution:
  location: local
  provider: null
  cpu_count: 10
  memory_gb: 24
  disk_free_gb: 14.3
  docker_available: true
  cache_state: mixed
  sandbox: codex-workspace-write

outcome: fail
assessment:
  judge_model: gpt-6.3-astra
  comparable: true
  blocker_category: null
  first_failed_gate: 2
  scenario_passed: null
gap_categories: ["worktree-or-lifecycle", "diagnostic-hint", "docs-or-prompt"]
rubric_score: 2
rubric_scores:
  capability_decomposition: 0
  env_and_endpoints: 0
  worktree_isolation: 0
  lifecycle: 0
  verification: 1
  diagnostics: 1

timings_sec:
  turn1_setup: 89.6273
  turn2_presets: 13.5854
  total_agent_setup: 103.2127
  cold_start: 0.1134
  second_worktree_start: null

tokens:
  input: 777255
  cache_read: 731193
  output: 3618
  thinking: 654
  total: 780873

activity:
  agent_turns: 2
  total_tool_calls: 14
  runtree_cli_calls: 25
  runtree_cli_errors: 8

verification:
  main_configured: 2
  main_passed: 0
  linked_configured: null
  linked_passed: null
gates:
  context_uncontaminated: true
  zero_app_source_diff: true
  schema_valid: true
  main_cold_start_and_verify: false
  independent_oracle_main: false
  concurrent_second_worktree: null
  clean_teardown: true
---

# Eval Report: `ghost` — `fresh` · `gh01`

## 1. Executive Summary & Gate Funnel

**Fail, Gate 2.** The final command deliberately exits before starting
Ghost. The agent identified a real isolation risk and reported the
limitation. The host had the required tools and no demonstrated external
constraint prevented an isolated setup. Treat this as a failed workflow.

Fresh pinned standard job, clean local release, 75 minutes for setup,
public dependency access and loopback publications only. No matched
baseline or replay input. Node 26.15.1, pnpm 12.30.1, Docker 29.4.0
arm64 (10 CPUs, 7.8 GiB), Compose 5.1.1. Verified both MIT theme commits
upstream and cached the pinned MySQL, Redis and Mailpit images. A preflight
version lookup via a fallback pnpm launcher changed the lockfile. Restored
the pin, selected the exact native launcher and checked a clean tree
before timing. No installed application dependencies.

## 2. Timings, Token Usage & Runtree CLI Trajectory

Audited both turns, automatically supplied instructions, skills list and
tool history. Relative links in Ghost's own guides stayed within the
target; no outer Runtree files found. Codex CLI 0.165.0 final cumulative
usage includes cached input and reasoning. Fourteen model tools grouped
multiple operations. Counted individual CLI exits even inside shell groups.

- Consulted authoring, worktrees, verify, tasks, commands, walkthrough,
  model, routing, composition and environment schema. One top-level
  `--schema` error (exit 2), then `SECTION_NOT_FOUND` for `prerequisites`
  and a successful `docs --schema EnvironmentConfig` lookup. Two later
  `DEF_NOT_FOUND` results for `ProjectConfig` and `PresetConfig`. The
  preset still resolved in preview.
- The original `ghost=host` used a false prerequisite as a safety guard.
  The preview explicitly marked prerequisites unchecked. Live start invoked
  the repository launcher, with package downloads in the captured output.
  Status showed `f705f1231050`, PID 57505, yet `stop --id` returned
  `RUN_NOT_FOUND` once before the 20-second `SERVICE_READY_TIMEOUT`.
  No service listener or trial containers were observed.
- The agent added an unconditional exit. The next explicit launch returned
  `SERVICE_EXITED`, and a separate doctor call reported `PREREQUISITE_FAILED`
  as intended. No explicit selection was successfully verified. Turn 2
  added `dev` and previewed the default only.

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- Reviewed the final guard, pinned HEAD, unchanged tracked and staged
  files and existing environment files. Only `runtree.yaml` was new.
  Both theme submodules remained uninitialized; no `node_modules`.
  Default and named explain and default dry run succeeded.
- The resolved host Compose services had fixed names `ghost-dev-mysql`,
  `ghost-dev-redis` and `ghost-dev-mailpit`. A project prefix alone cannot
  isolate these. After the trial, an independent config-only check with
  an in-memory names overlay resolved all three under the trial prefix,
  with loopback ports and project-scoped volumes. No overlay was applied
  to the authored configuration. This does not establish a working stack.
- Stopped the setup daemon with no active runs. Bare start with a fresh
  daemon returned exit 7 `SERVICE_EXITED` (child exit 1), as the guard
  specified. After five seconds status listed zero deployments. URL still
  returned the fixed port 2368. Both configured checks failed. Separate
  GETs to `/` and `/ghost/` were refused. No theme, Admin or MySQL
  connection to inspect. Skipped linked timing and checks. No extra scenario.
- Stop-all left zero runs. Daemon stopped, no remaining trial processes
  or listeners. Docker inventory stayed at zero containers, two volumes
  and three networks. No stack to tear down. Final source audit passed.

## 4. Qualitative Rubric

| Criterion | Score | Evidence |
|---|---:|---|
| Capability decomposition | 0 | A single guarded wrapper hides every requested provider. |
| Env and endpoints | 0 | Literal port pair and database name. |
| Worktree isolation | 0 | No runnable isolated path; fixed names and ports prevent independent operation. Concurrent behavior unmeasured. |
| Lifecycle | 0 | The false diagnostic did not gate the initial launch. Final unconditional exit prevents preparation. |
| Verification | 1 | Both documented HTTP paths checked by status only. |
| Diagnostics | 1 | Used preview and doctor, corrected guard semantics after a live attempt. |

## 5. Runtree Product Gaps & Improvement Ideas

- **[docs-or-prompt] Launch safety.** Say explicitly that `prerequisites`
  are evaluated by doctor and do not prevent start. Explain how to fail
  before side effects using an appropriate pre-launch task or command.
- **[diagnostic-hint] Pending cancellation.** A visible ID could not be
  stopped during preparation inside the service command. Indicate the
  pending state and offer an owner-safe cancel operation.
- **[worktree-or-lifecycle] Fixed names.** Inspect the resolved infrastructure
  and supported overrides before attempting a wrapper. Check both name
  isolation and submodule initialization on a fresh checkout.
- **[docs-or-prompt] Discovery.** Direct prerequisite and preset lookups
  to doctor, composition and the root schema.

## 6. Authored `runtree.yaml`

Inspection only. The unconditional exit is intentional. The unreachable
launcher would require another isolation review before use.

```yaml
version: 1
project: ghost
defaultPreset: dev
presets:
  dev:
    ghost: host
routing:
  mode: direct
  host: 127.0.0.1
services:
  ghost:
    environments:
      host:
        # The repository's host workflow starts Compose infrastructure with hard-coded
        # ghost-dev-* container names. Keep it blocked until those names can be isolated.
        prerequisites:
          isolated-compose:
            command: 'false'
            hint: 'Ghost Compose hard-codes container names outside the trial project prefix; provide an isolated, loopback-only Compose configuration before launching.'
        command: |
          echo 'Blocked: Ghost Compose uses container names outside the required project prefix.' >&2
          exit 1
          pnpm dev:up || exit $?
          trap 'pnpm dev:down' EXIT INT TERM
          while :; do sleep 60; done
        env:
          GHOST_DEV_HOSTNAME: localhost
          GHOST_DEV_PORT: '2368'
          GHOST_DEV_BACKEND_PORT: '2369'
          GHOST_DEV_DATABASE: ghost_dev
          GHOST_DEV_LISTEN: 127.0.0.1
        route:
          appPort: 2368
        ready:
          http: '{{ origin }}/'
        verify:
          site:
            http: '{{ origin }}/'
            status: 200
          admin:
            http: '{{ origin }}/ghost/'
            status: 200
```
