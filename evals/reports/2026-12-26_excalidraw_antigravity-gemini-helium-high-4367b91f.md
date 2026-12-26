---
protocol_version: 1
protocol_commit: 4256e917cce4ea0ba4825e046414f85259039c70
trial_id: "4367b91f"
date: "2026-12-26"
project: "excalidraw"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: "2026-12-25_excalidraw_antigravity-gemini-helium-high-4badf1d0.md"
baseline_runtree_commit: "8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913"
repo_url: "https://github.com/excalidraw/excalidraw"
repo_commit: "9743fa54f920249a594305c9306e8204b6dbeaf7"
repo_license: "MIT"

runtree_version: "0.2.0"
runtree_commit: "4256e917cce4ea0ba4825e046414f85259039c70"
runtree_dirty: false
binary_sha256: "faae910abcdcc1b62faae109afccf606d5459d0f055020334a87294be73f9225"
config_sha256: "83181650f383708faa7e834b879f23de681f323ce4716baebc5510959453df01"
replayable: false
preset: "editor"
selections: {"app": "dev"}

agent_harness: antigravity
model: gemini-helium-high
thinking_level: high
os_arch: "Ubuntu 24.04.5 LTS, Linux 6.18.65 x86_64"
execution:
  location: cloud
  provider: antigravity-remote-agents
  cpu_count: 4
  memory_gb: 15.64
  disk_free_gb: 38.15
  docker_available: true
  cache_state: mixed
  sandbox: antigravity-remote-turbo-agy-dangerously-skip-permissions

outcome: "pass"
assessment:
  judge_model: antigravity-remote-coordinator
  comparable: true
  blocker_category: null
  first_failed_gate: null
  scenario_passed: null
gap_categories: ["diagnostic-hint"]
rubric_score: 12
rubric_scores:
  capability_decomposition: 2
  env_and_endpoints: 2
  worktree_isolation: 2
  lifecycle: 2
  verification: 2
  diagnostics: 2

timings_sec:
  turn1_setup: 494.7649
  turn2_presets: 25.8341
  total_agent_setup: 520.599
  cold_start: 10.2419
  second_worktree_start: 22.6605

tokens:
  input: 140767
  cache_read: 2500152
  output: 25420
  thinking: 12586
  total: 166187

activity:
  agent_turns: 2
  total_tool_calls: 70
  runtree_cli_calls: 53
  runtree_cli_errors: 3

verification:
  main_configured: 2
  main_passed: 2
  linked_configured: 2
  linked_passed: 2
gates:
  context_uncontaminated: true
  zero_app_source_diff: true
  schema_valid: true
  configuration_safe: true
  main_cold_start_and_verify: true
  independent_oracle_main: true
  concurrent_second_worktree: true
  clean_teardown: true
---

# Eval Report: `excalidraw` — `fresh` · `4367b91f`

## 1. Executive Summary & Gate Funnel

- **Overall outcome and first failed assertion:** **Pass, 4/4 gates (`12/12` rubric).** Zero failed assertions. Both `main` (`http://127.0.0.1:4235`, run `19a087c3878d`, PID `1562184`) and `eval-wt-2` (`http://127.0.0.1:4236`, run `aa994d088d80`, PID `1564933`) ran concurrently with isolated browser storage, distinct `/@fs/` checkout module paths, distinct Vite HMR `serverHost` endpoints, and interactive rectangle drawing with shape controls verified in Chromium.
- **Inputs:** Fresh pinned `excalidraw` (`9743fa54f920249a594305c9306e8204b6dbeaf7`, MIT), standard scenario, clean release `runtree 0.2.0` (`4256e917cce4ea0ba4825e046414f85259039c70`, `runtree_dirty: false`). Host: Node `v24.24.0`, Corepack `pnpm@11.28.12`, Docker `29.10.0`.
- **Replay fixture:** None (`fresh` mode).
- **Comparison baseline:** Matched against `2026-12-25_excalidraw_antigravity-gemini-helium-high-4badf1d0.md` (`8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913`). Sustained `4/4` gates and `12/12` rubric with clear efficiency gains: setup time dropped `-22.0%` (`667.22s` -> `520.60s`), tokens dropped `-18.7%` (`204,310` -> `166,187`), and CLI errors dropped from `7` -> `3`.
- **What Worked Smoothly:** Idempotent `install` task (`skipped` in `3ms` on warm primary start; `11.83s` on fresh `eval-wt-2`), `--strictPort` loopback Vite binding, accurate `.env.development` / `.env.production` wiring, and clean teardown.
- **Primary Friction / Blockers:** None blocking; discovered a notable `v0.2.0` Linux process-telemetry RSS overcounting bug in `status` (see Section 5).

## 2. Timings, Token Usage & runtree CLI Trajectory

- **Evidence:** Audited via `audit_agy.py` (`auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `models: ["gemini-helium-high", "gemini-helium-high"]`, Antigravity CLI `agy 1.6.1`). Cumulative `result.usage` verified against per-step sums: `166,187` total tokens (`140,767` input, `2,500,152` cache read, `25,420` output, `12,586` thinking).
- **Docs & Schema Queries Run by Agent:** Consulted `runtree docs` / `inspect` / `doctor --services` to verify workspace variants (`app`, `example-script`, `example-nextjs`).
- **runtree Error Codes Hit & Recovery:**
  - `CONFIG_PARSE_ERROR` (count: `1`) — Transient YAML syntax issue during Turn 1 drafting; fixed immediately.
  - `VERIFY_FAILED` (count: `1`) — Refined verify substring match on first live smoke test and passed.

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- **Explicit Selection Tested:** `app=dev`
- **Preset Tested:** `editor` (`defaultPreset`)
- **Main and linked checks:** Stopped agent daemon before primary cold start (`10.2419s`, run `19a087c3878d`, `http://127.0.0.1:4235`, PID `1562184`, `verify`: `2/2` passed — `app.html` `389ms`, `app.entry` `153ms`). Gate 2 Chromium oracle loaded `Excalidraw Whiteboard`, drew a rectangle, confirmed full shape property controls (Stroke, Background, Stroke width/style, Sloppiness, Edges, Opacity, Layers, Actions), and confirmed `/@fs/` modules from `<main>`. Linked worktree `eval-wt-2` (`22.6605s`, run `aa994d088d80`, `http://127.0.0.1:4236`, PID `1564933`, `verify`: `2/2` passed) ran simultaneously with `main`. `/@vite/client` reported distinct `serverHost` values (`"127.0.0.1:4235/"` vs `"127.0.0.1:4236/"`). Gate 3 simultaneous Chromium oracle confirmed isolated empty canvas on `4236`, interactive rectangle drawing + shape controls on both origins, and distinct `/@fs/` module paths (`excalidraw/` vs `excalidraw-worktrees/eval-wt-2/`). Both checkouts remained clean (`?? runtree.yaml` only in `main`).
- **Other workflows:** `app=preview`, `app=production`, `app=docker`, `example-script=dev|preview`, and `example-nextjs=dev|production` modeled with idempotent build tasks.
- **Optional scenario, `v0.2.0` observations, and teardown:** `wt rm eval-wt-2 --force`, `stop --all`, and `daemon stop` left `0` surviving processes and `0` listeners on ports `4235`/`4236`. **Post-Gate-4 non-gating `runtree ci` smoke probe:** `runtree ci -p editor --timeout 120s --junit ...` **PASSED** (`exitCode: 0` in `13.81s`, `startupOk: true`, `verifyOk: true`, `2/2` checks passed).
- **Isolation & Sharing Observations:** Distinct run IDs (`19a087c3878d` vs `aa994d088d80`), distinct loopback ports (`4235` vs `4236`), distinct PIDs (`1562184` vs `1564933`), origin-isolated browser storage, and separate `/@fs/` checkout roots.

## 4. Qualitative Rubric

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Capability Decomposition | 2 | Cleanly modeled `app` (`dev`/`preview`/`production`/`docker`) plus `example-script` and `example-nextjs` while keeping `editor` minimal (`app=dev`). |
| 2 | Non-Invasive Env & Endpoint Wiring | 2 | Zero source changes; uses `VITE_APP_PORT`, `--host {{ hostname }} --port {{ port }} --strictPort`, and non-secret `.env.development`/`.env.production`. |
| 3 | Worktree & State Isolation | 2 | Independent `node_modules`, distinct ports and Vite HMR `serverHost`, isolated browser storage, and per-run Docker container naming (`excalidraw-rt-{{ run.id }}`). |
| 4 | Idempotent Lifecycle Tasks & Checks | 2 | `install` and build tasks all have accurate `check:` guards (`3ms` skip on warm start). |
| 5 | Readiness & Verification Depth | 2 | Verifies both HTML shell (`Excalidraw Whiteboard`, `id="root"`) and live TypeScript module entrypoint (`/index.tsx`). |
| 6 | Docs & Diagnostic Efficiency | 2 | `520.6s` total setup, `166,187` tokens, only `3` CLI errors (down from `7` in Round 3). |

## 5. runtree Product Gaps & Improvement Ideas

- **`[diagnostic-hint]` Linux `status` telemetry (`rssBytes`) overcounts multi-threaded Node/Vite RSS by thread count:** During Gate 2 and Gate 3 `runtree status --active --compact --json`, `app` reported `rssBytes: 49,570,775,040` (`49.57 GiB`) and `processCount: 32` on a `15.64 GiB` RAM VM (`26.05 GiB` / `40` processes on `eval-wt-2`). On Linux, `sysinfo` / `/proc` process trees include kernel threads (TIDs) that each share the full process RSS; summing RSS per thread multiplies actual RSS by thread count, which will falsely trip `limits.maxMemory` watchdogs on multi-threaded Node, Go, Rust, or JVM services unless deduplicated by TGID (`thread_kind().is_none()`).

## 6. Authored `runtree.yaml`

Requires Node.js >= 22.13.0 and pnpm >= 11.0.0 (Docker optional for `app=docker`). Secret-free configuration.

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: excalidraw
defaultPreset: editor
presets:
  editor:
    app: dev
routing:
  mode: direct
  host: 127.0.0.1

prerequisites:
  node:
    command: |
      node -e "const [maj,min] = process.versions.node.split('.').map(Number); process.exit(maj > 22 || (maj === 22 && min >= 13) ? 0 : 1)"
    hint: "Install Node.js >= 22.13.0 (package.json engines.node)."
  pnpm:
    command: command -v pnpm
    hint: "Install pnpm >= 11.0.0 (package.json packageManager)."

tasks:
  install:
    scope: worktree
    description: Install pnpm workspace dependencies when node_modules is missing.
    timeout: 10m
    check: test -d node_modules -a -d excalidraw-app/node_modules
    command: pnpm install --frozen-lockfile

  build-app:
    scope: worktree
    description: Build excalidraw-app production bundle and version.json into excalidraw-app/build.
    timeout: 10m
    check: test -f excalidraw-app/build/index.html -a -f excalidraw-app/build/version.json
    command: pnpm --dir excalidraw-app build

  build-packages:
    scope: worktree
    description: Build workspace packages (ESM + prod assets) required by integration examples.
    timeout: 10m
    check: test -d packages/excalidraw/dist/prod/fonts -a -f packages/excalidraw/dist/prod/index.js
    command: pnpm build:packages

  build-example-script:
    scope: worktree
    description: Build examples/with-script-in-browser static bundle.
    timeout: 5m
    check: test -f examples/with-script-in-browser/dist/index.html
    command: pnpm --dir examples/with-script-in-browser build

  copy-nextjs-assets:
    scope: worktree
    description: Copy Excalidraw font assets into examples/with-nextjs/public.
    timeout: 2m
    check: test -d examples/with-nextjs/public/fonts
    command: pnpm --dir examples/with-nextjs copy:assets

  build-example-nextjs:
    scope: worktree
    description: Build examples/with-nextjs production bundle into examples/with-nextjs/build.
    timeout: 10m
    check: test -f examples/with-nextjs/build/BUILD_ID
    command: pnpm --dir examples/with-nextjs exec next build

services:
  app:
    environments:
      dev:
        prepare: [install]
        envFiles:
          - path: .env.development
            required: true
        env:
          BROWSER: "none"
        command: pnpm --dir excalidraw-app exec vite --host {{ hostname }} --port {{ port }} --strictPort --open false
        route:
          portVar: VITE_APP_PORT
        ready:
          http: "{{ origin }}/"
          timeout: 120s
        verify:
          html:
            http: "{{ origin }}/"
            status: 200
            bodyContains:
              - "<title>Excalidraw Whiteboard</title>"
              - 'id="root"'
          entry:
            http: "{{ origin }}/index.tsx"
            status: 200
            bodyContains:
              - "Excalidraw"

      preview:
        prepare: [install, build-app]
        envFiles:
          - path: .env.production
            required: true
        command: pnpm --dir excalidraw-app exec vite preview --host {{ hostname }} --port {{ port }} --strictPort
        route: true
        ready:
          http: "{{ origin }}/"
          timeout: 30s
        verify:
          html:
            http: "{{ origin }}/"
            status: 200
            bodyContains:
              - "<title>Excalidraw Whiteboard</title>"
              - 'id="root"'
          version:
            http: "{{ origin }}/version.json"
            status: 200
            json:
              version:
                "$nonEmpty": true

      production:
        prepare: [install, build-app]
        envFiles:
          - path: .env.production
            required: true
        command: pnpm --dir excalidraw-app exec http-server build -a {{ hostname }} -p {{ port }}
        route: true
        ready:
          http: "{{ origin }}/"
          timeout: 30s
        verify:
          html:
            http: "{{ origin }}/"
            status: 200
            bodyContains:
              - "<title>Excalidraw Whiteboard</title>"
              - 'id="root"'
          version:
            http: "{{ origin }}/version.json"
            status: 200
            json:
              version:
                "$nonEmpty": true

      docker:
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            hint: "Ensure Docker Engine is installed and running."
        stopSignal: SIGTERM
        stopTimeout: 30s
        command: |
          set -eu
          IMAGE="excalidraw-rt-{{ worktree.slug }}"
          NAME="excalidraw-rt-{{ run.id }}"
          cleanup() { docker rm -f "$NAME" >/dev/null 2>&1 || true; }
          trap cleanup EXIT INT TERM
          docker build --build-arg NODE_ENV=production -t "$IMAGE" .
          docker run --rm --name "$NAME" -p "{{ hostname }}:{{ port }}:80" "$IMAGE"
        route: true
        ready:
          http: "{{ origin }}/"
          timeout: 600s
        verify:
          html:
            http: "{{ origin }}/"
            status: 200
            bodyContains:
              - "<title>Excalidraw Whiteboard</title>"
              - 'id="root"'

  example-script:
    environments:
      dev:
        prepare: [install, build-packages]
        env:
          BROWSER: "none"
        command: pnpm --dir examples/with-script-in-browser exec vite --host {{ hostname }} --port {{ port }} --strictPort --open false
        route: true
        ready:
          http: "{{ origin }}/"
          timeout: 60s
        verify:
          html:
            http: "{{ origin }}/"
            status: 200
            bodyContains:
              - "EXCALIDRAW_ASSET_PATH"
              - "html-proxy&index=0.js"
          entry:
            http: "{{ origin }}/index.tsx"
            status: 200
            bodyContains:
              - "App"

      preview:
        prepare: [install, build-packages, build-example-script]
        command: pnpm --dir examples/with-script-in-browser exec vite preview --host {{ hostname }} --port {{ port }} --strictPort
        route: true
        ready:
          http: "{{ origin }}/"
          timeout: 30s
        verify:
          html:
            http: "{{ origin }}/"
            status: 200
            bodyContains:
              - "EXCALIDRAW_ASSET_PATH"

  example-nextjs:
    environments:
      dev:
        prepare: [install, build-packages, copy-nextjs-assets]
        command: pnpm --dir examples/with-nextjs exec next dev -H {{ hostname }} -p {{ port }}
        route: true
        ready:
          http: "{{ origin }}/"
          timeout: 120s
        verify:
          html:
            http: "{{ origin }}/"
            status: 200
            bodyContains:
              - "Switch to Pages router"
              - "App Router"

      production:
        prepare: [install, build-packages, copy-nextjs-assets, build-example-nextjs]
        command: pnpm --dir examples/with-nextjs exec next start -H {{ hostname }} -p {{ port }}
        route: true
        ready:
          http: "{{ origin }}/"
          timeout: 30s
        verify:
          html:
            http: "{{ origin }}/"
            status: 200
            bodyContains:
              - "Switch to Pages router"
              - "App Router"
```
