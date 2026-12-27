---
protocol_version: 1
protocol_commit: 73080476487e8b4a9d51f8ad02570cbf974705dc
trial_id: 76cbfdf3
date: '2026-12-27'
project: polar
evaluation_mode: fresh
revision_policy: pinned
scenario: standard
fixture_report: null
baseline_report: null
baseline_runtree_commit: null
repo_url: https://github.com/polarsource/polar
repo_commit: ed009e8e55a9773e278a2a80f506f8c39dbdc8b3
repo_license: Apache-2.0
runtree_version: 0.2.0
runtree_commit: 73080476487e8b4a9d51f8ad02570cbf974705dc
runtree_dirty: false
binary_sha256: 2547fe485c523844b5f4e872eac763af0592405d5f507ae4aade2c00c4c98158
config_sha256: 77e27916bc5ecacf500e7314439e694612b356b0084f221cc5af047e1c492653
replayable: false
preset: dev
selections:
  api: local
  worker: local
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
  disk_free_gb: 18.3
  docker_available: true
  cache_state: mixed
  sandbox: workspace-write
outcome: fail
assessment:
  judge_model: gpt-6.3-astra
  comparable: false
  blocker_category: null
  first_failed_gate: 2
  scenario_passed: null
gap_categories:
- diagnostic-hint
- docs-or-prompt
rubric_score: 5
rubric_scores:
  capability_decomposition: 1
  env_and_endpoints: 1
  worktree_isolation: 0
  lifecycle: 1
  verification: 1
  diagnostics: 1
timings_sec:
  turn1_setup: 121.232
  turn2_presets: 119.624
  total_agent_setup: 240.856
  cold_start: 0.0323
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
  runtree_cli_calls: 27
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

# Eval report · polar · fresh · `76cbfdf3`

## 1. Executive summary and gate results

**Fail · 2/4 gates.** The requested preset names resolved. Both starts required a missing server environment file, and neither selection provided its local backing stores. The API, worker and web application never ran.

Python 3.14.10, uv 0.13.9, Node 24.24.0, pnpm 12.8.0, Docker 29.9.2 and Compose 2.40.3 were available. Redis, PostgreSQL 18.6, MinIO and its client were pre-pulled at the infrastructure manifest’s references. Digest prefixes were `7c001f908c1f`, `f1ea2a1a4fb7`, `4b1d8710560b` and `f6673f85a118`. No provider credentials were supplied. No observed failure required one. The coordinator built the clean release locally and pinned the project before setup. The 75-minute agent budget excluded independent checks. Public dependency access was restricted to the host allowlist. No replay or matched baseline was selected. Prior Terra trials used macOS and Codex CLI, and Round 4 used Gemini.

## 2. Timing, usage and CLI activity

A fresh Codex Cloud subagent received no parent history. Its first launcher call returned the setup prompt from the candidate in the target checkout. The coordinator resumed the same agent with the catalog request. The audit covered the initial instructions, both responses and the private command record (14 launcher invocations). The agent’s interpretation of the confinement instructions may have influenced the omitted setup steps. Exclude this trial from matched comparisons. Wall times include dispatch and response delivery. Token counters were unavailable. Unmeasured activity is null.

The agent found that the stock Compose file published MinIO on all interfaces and an optional profile mounted the Docker socket. It left infrastructure provisioning to the operator. The API preview and launch returned `REQUIRED_ENV_FILE_MISSING`. A preview allowing missing inputs succeeded. The agent corrected comma-separated diff inputs. After adding presets it tried positional names on both previews and both launches. All four failed with `INVALID_SELECTION`. Switching to `-p` resolved the names. The two live launches again stopped at the missing file. No explicit selection passed before presets.

## 3. Main and linked worktrees

Only the intended YAML appeared. Existing environment files retained their original hashes. Explain accepted the default, `dev` and `api`. The daemon was running with zero deployments after stop. Bare start returned exit 2 at `server/.env`. Five seconds later the active list was empty. Verify and URL lookup returned exit 2. The independent database and Redis health, worker, Next.js and cross-origin checks were unreachable. A separate `start -p api` failed at the same file. There was no linked start.

The checkout contains `server/.env.template`, and the CLI identified it. The agent treated preserving environment files as prohibiting creation of an absent ignored file. Its setup tasks only install dependencies. They neither hydrate that input nor supply PostgreSQL, Redis and MinIO. The primary composition also requires a web environment file. This is a setup failure on an available local stack. The effect of any optional provider keys or missing generated web asset remains untested.

Stop and daemon shutdown left no active run, listener or container. No network or volume appeared. The final source and environment audit passed.

## 4. Qualitative rubric

| Criterion | Score | Evidence |
|---|---:|---|
| Decomposition | 1 | API, worker and web are separate, but the stores are outside both workflows. |
| Environment and endpoints | 1 | The frontend follows the API origin. The API falls back to a fixed frontend origin and requires an absent file. |
| Worktree isolation | 0 | No mechanism provisions isolated mutable stores or the required ignored files in a clean checkout. |
| Lifecycle | 1 | The tasks sample executables and install dependencies. Neither handles the other required inputs. |
| Verification | 1 | The API asserts a meaningful health payload. Web checks only status and the worker has no readiness check. |
| Diagnostics | 1 | The agent read the schemas and identified unsafe defaults. Repeated positional starts missed the preset syntax. |

## 5. Product findings

- **[diagnostic-hint]** Both valid preset names repeatedly produced advice for service pairs. Suggest `start -p NAME` on an exact preset match. The separate missing-file diagnostic correctly identified the example file and explained how to preview.
- **[docs-or-prompt]** The agent explicitly treated the one-file authoring rule as precluding ignored local inputs. Distinguish hydrating missing ignored files from overwriting existing environment values. Show one multi-pair diff example.

## 6. Authored `runtree.yaml`

The configuration below matches the original bytes. Use the prerequisites in section 1.

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: polar
routing: {mode: direct, host: 127.0.0.1}
defaultPreset: dev
presets:
  dev: {api: local, web: local, worker: local}
  api: {api: local}
notes:
  - Run ./dev/setup-environment and provision local infrastructure as described in DEVELOPMENT.md before starting the API or worker.
  - The repository Compose infrastructure publishes MinIO on all interfaces and the sqs profile mounts the Docker socket; audit and adapt it before use.
tasks:
  server-deps:
    scope: worktree
    dir: server
    check: test -x .venv/bin/uvicorn
    command: uv sync
    timeout: 15m
  web-deps:
    scope: worktree
    dir: clients
    check: test -x apps/web/node_modules/.bin/next
    command: pnpm install --frozen-lockfile
    timeout: 20m
services:
  api:
    environments:
      local:
        dir: server
        prepare: [server-deps]
        envFiles:
          - {path: .env, required: true, secret: true}
        env:
          AUTHLIB_INSECURE_TRANSPORT: 'true'
          POLAR_BASE_URL: '{{ origin }}'
          POLAR_FRONTEND_BASE_URL: '{{ services.web?.origin ?? "http://127.0.0.1:3000" }}'
          POLAR_CORS_ORIGINS: '["{{ services.web?.origin ?? "http://127.0.0.1:3000" }}"]'
        command: uv run uvicorn polar.app:app --reload --workers 1 --host 127.0.0.1 --port {{ port }}
        route: true
        ready: {http: '{{ origin }}/healthz', timeout: 120s}
        verify:
          health: {http: '{{ origin }}/healthz', json: {status: ok}}
  worker:
    environments:
      local:
        dir: server
        prepare: [server-deps]
        envFiles:
          - {path: .env, required: true, secret: true}
        command: uv run task worker
        stdio: pipe
  web:
    environments:
      local:
        dir: clients/apps/web
        prepare: [web-deps]
        envFiles:
          - {path: .env.local, required: true, secret: true}
        env:
          NEXT_PUBLIC_API_URL: '{{ services.api.origin }}'
          POLAR_API_URL: '{{ services.api.origin }}'
          NEXT_PUBLIC_FRONTEND_BASE_URL: '{{ origin }}'
        command: pnpm exec next dev --turbopack --hostname 127.0.0.1 --port {{ port }}
        route: true
        ready: {http: '{{ origin }}/auth', timeout: 180s}
        verify:
          auth: {http: '{{ origin }}/auth', status: 200, timeout: 120s}
```
