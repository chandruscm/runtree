---
protocol_version: 1
protocol_commit: 0f5206c6ad800cb31118b6bbcbc3ece7b007e00d
trial_id: "e92a1712"
date: "2026-12-22"
project: "excalidraw"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: null
baseline_runtree_commit: null
repo_url: "https://github.com/excalidraw/excalidraw"
repo_commit: "9743fa54f920249a594305c9306e8204b6dbeaf7"
repo_license: "MIT"

runtree_version: "0.1.0-alpha.3"
runtree_commit: "0f5206c6ad800cb31118b6bbcbc3ece7b007e00d"
runtree_dirty: false
binary_sha256: "a48962bfded870078869da78ec4081f097e5cc01ae0bd73e54876fede0d46143"
config_sha256: "3c7345053dbdd24455a6d2746840059649f1b8365ea0b7ff079e6556fdee15b6"
replayable: true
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
  disk_free_gb: 82.32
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
gap_categories: ["missing-primitive", "docs-or-prompt"]
rubric_score: 11
rubric_scores:
  capability_decomposition: 2
  env_and_endpoints: 2
  worktree_isolation: 2
  lifecycle: 2
  verification: 1
  diagnostics: 2

timings_sec:
  turn1_setup: 631.3785
  turn2_presets: 22.3528
  total_agent_setup: 653.7313
  cold_start: 4.685
  second_worktree_start: 15.173

tokens:
  input: 250901
  cache_read: 3023826
  output: 33537
  thinking: 19105
  total: 284438

activity:
  agent_turns: 2
  total_tool_calls: 80
  runtree_cli_calls: 47
  runtree_cli_errors: 3

verification:
  main_configured: 1
  main_passed: 1
  linked_configured: 1
  linked_passed: 1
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

# Eval Report: `excalidraw` — `fresh` · `e92a1712`

## 1. Executive Summary & Gate Funnel

- **Overall outcome and first failed assertion:** **Pass, 4/4 gates (`11/12` rubric).** Zero failed assertions. Both `main` and `eval-wt-2` ran concurrently on distinct loopback ports with isolated browser storage, distinct Vite `/@fs/` checkout roots, and full interactive canvas rectangle drawing and shape controls verified in Chromium.
- **Inputs:** Fresh pinned `excalidraw` (`9743fa54f920249a594305c9306e8204b6dbeaf7`, MIT), standard scenario, clean release `runtree 0.1.0-alpha.3` (`0f5206c6ad800cb31118b6bbcbc3ece7b007e00d`, `runtree_dirty: false`) built locally on the cloud VM. Phase 0 bootstrapped Node `v24.24.0` via `mise` and Corepack `pnpm@11.28.12` (Docker not required for `editor`). Public npm/GitHub access; 30m Turn 1 / 20m Turn 2 timeout budgets.
- **Replay fixture:** None (`fresh` mode).
- **Comparison baseline:** None (`baseline_report: null`). Prior trial `ed01` (`2026-12-20_excalidraw_codex-cli-gpt-6-1-terra-ed01.md`) was `blocked` on macOS with a different harness/model (`codex-cli` / `gpt-6.1-terra`) and earlier commit (`7c3cc66`).
- **What Worked Smoothly:** The Setup Agent cleanly separated `app` (`dev`, `preview`, `serve`, `docker`), `example-browser` (`dev`, `preview`), and `example-nextjs` (`dev`, `start`), dropped the redundant `pnpm install &&` from `excalidraw-app`'s start script, enforced `--strictPort --open false`, and proactively excluded the multiline `VITE_APP_PLUS_EXPORT_PUBLIC_KEY` from runtree dotenv injection so Vite loads the full RSA key directly. Turn 1 live-verified explicit combinations before Turn 2 added `editor` as `defaultPreset`. Cold start completed in `4.685s` and `eval-wt-2` hydration + start completed in `15.173s`.
- **Primary Friction / Blockers:** None blocking. The Setup Agent had to work around `runtree`'s single-line dotenv parser truncating multiline values in `.env.development` / `.env.production` via `envExclude`, and encountered minor `COOKIE_SCOPE` noise in `doctor` for direct loopback routing.

## 2. Timings, Token Usage & runtree CLI Trajectory

- **Evidence:** Harness `Antigravity CLI (agy 1.6.1)` pinned explicitly to `--model gemini-helium-high` (`thinking_level: high`, Helium's default high tier). Audited both Turn 1 and Turn 2 `stream-json` NDJSON logs with `/tmp/audit_agy.py`: `auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `models: ["gemini-helium-high", "gemini-helium-high"]`, `init.cwd` matched the trial clone, and `<home>/.gemini` contained no `runtree` rules or skills. Token counters are taken from Turn 2's cumulative `result.usage` on `--conversation` resume, verified against disjoint `DONE` `step_update` sums (Turn 1: `input=239,105`, `output=31,925`, `thinking=18,668`, `cache_read=2,593,215`, `total=271,030`; Turn 2: `input=11,796`, `output=1,612`, `thinking=437`, `cache_read=430,611`, `total=13,408`; cumulative `total=284,438` where `agy` defines `total_tokens = input_tokens + output_tokens`, with `cache_read_tokens` reported separately and `thinking_tokens` reported alongside output). Wall-clock timings: Turn 1 `631.3785s` (including workspace install and building/verifying `preview`, `serve`, and both example apps), Turn 2 `22.3528s`, total `653.7313s`.
- **Docs & Schema Queries Run by Agent:** Consulted `runtree docs`, `inspect config --paths`, `init --json`, `explain`, `inspect`, `inspect design`, `doctor`, and `start --dry-run` proactively during authoring across `47` estimated CLI invocations (`80` total tool calls across `2` turns).
- **runtree Error Codes Hit & Recovery:**
  - `CONFIG_INVALID` (count: `1` tool step with `2` diagnostics, exit `2`) — Initial schema validation error on draft `runtree.yaml`; recovered in 1 edit step.
  - CLI usage error (count: `1`, exit `2`) — Nonzero exit on a CLI invocation during Turn 1; recovered immediately on the next step.
  - `VERIFY_FAILED` (count: `1`, exit `6`) — `example-browser=dev` initially checked for `ExcalidrawLib` in `/`, which Vite rewrote to an `html-proxy` module URL; agent updated the assertion to `EXCALIDRAW_ASSET_PATH` and re-verified green in 1 step.

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- **Explicit Selection Tested:** `app=dev` (verified live by Setup Agent in Turn 1 along with `app=dev example-browser=dev example-nextjs=dev`, `app=preview example-browser=preview example-nextjs=start`, and `app=serve`).
- **Preset Tested:** `editor` (`defaultPreset`, resolving to `app=dev`).
- **Main and linked checks:** Stopped Setup Agent daemon before Gate 2 (`daemon status --json` confirmed `running: false`).
  - `main` (`id: c827fb6f8986`): cold-started in `4.685s` (`install` skipped in `5ms`), bound strictly to `127.0.0.1:5678` (runner PID `19299`, Vite listener PID `19331`), still running after `5s`, `verify --json` passed `1/1` (`app.html`, HTTP `200`). Browser oracle on `http://127.0.0.1:5678/` loaded HTTP `200` (`"Excalidraw Whiteboard"`), drew a rectangle on an empty canvas, persisted it across reload, exposed full shape controls on selection (`Stroke`, `Background`, `Stroke width`, `Stroke style`, `Sloppiness`, `Edges`, `Opacity`, `Layers`, `Actions`), and served `/@vite/client` (`directSocketHost: "127.0.0.1:5678/"`) and `/@fs/<trial>/excalidraw/...`.
  - `eval-wt-2` (`id: 108c958f0651`): `wt new eval-wt-2` + `start -w eval-wt-2` completed in `15.173s` (`install` task ran in `7.834s`), bound strictly to `127.0.0.1:5679` (runner PID `22018`, Vite listener PID `22067`), `verify -w eval-wt-2 --json` passed `1/1` (`app.html`, HTTP `200`).
  - Simultaneous browser oracle while both checkouts ran (`activeDeploymentCount: 2`): `http://127.0.0.1:5679/` opened with a clean welcome screen (confirming zero browser storage leakage from `:5678`), served `/@fs/<trial>/excalidraw-worktrees/eval-wt-2/packages/common/src/utils.ts` and `/@vite/client` with `directSocketHost: "127.0.0.1:5679/"`, drew a rectangle, and exposed all shape controls. Concurrently, `http://127.0.0.1:5678/` served `/@fs/<trial>/excalidraw/packages/common/src/utils.ts`, kept its own independent drawings, and accepted a second drawn rectangle with full shape controls; reloading `:5679` confirmed only its own rectangle persisted.
  - Git audits before removal confirmed `HEAD` remained `9743fa54f920249a594305c9306e8204b6dbeaf7`, empty `git diff`, `?? runtree.yaml` only in `main`, and clean working tree in `eval-wt-2`.
- **Other workflows:** `app=dev example-browser=dev example-nextjs=dev`, `app=preview example-browser=preview example-nextjs=start`, and `app=serve` were verified live by the Setup Agent during Turn 1; `app=docker` was preview-only (`--dry-run` and `doctor` passed; image build skipped to avoid a multi-stage Docker build). Coordinator Gate 2/3 tested the requested default preset `editor` (`app=dev`).
- **Optional scenario and teardown:** Standard scenario. `wt rm eval-wt-2 --force`, `stop --all --json`, and `daemon stop` exited cleanly. Post-teardown `ps` and `ss -tulpn` verified zero surviving trial PIDs, listeners (`5678`/`5679` closed), or daemon processes; trial clone, linked worktree, and `RUNTREE_HOME` were removed cleanly.
- **Isolation & Sharing Observations:** Distinct run IDs (`c827fb6f8986` vs `108c958f0651`), distinct loopback ports (`5678` vs `5679`), distinct runner/listener PIDs, independent `node_modules` hydrated via pnpm's content-addressable store, distinct `/@fs/` module paths, and strict origin-isolated browser `localStorage`.

## 4. Qualitative Rubric

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Capability Decomposition | 2 | Cleanly modeled `app` (`dev`/`preview`/`serve`/`docker`), `example-browser`, and `example-nextjs` without an opaque wrapper; dropped redundant `pnpm install &&` from `start`; kept `editor` preset minimal (`app: dev`) and excluded deprecated `dev-docs/` and external backends with clear evidence. |
| 2 | Non-Invasive Env & Endpoint Wiring | 2 | Zero edits to tracked files or `.env.*`; injected `--host 127.0.0.1 --port {{ port }} --strictPort --open false`, `route.portVar: VITE_APP_PORT`, `BROWSER: none`, and `envExclude: [VITE_APP_PLUS_EXPORT_PUBLIC_KEY]` so Vite loads the multiline PEM key intact. |
| 3 | Worktree & State Isolation | 2 | Both checkouts launched simultaneously with distinct ports, PIDs, `/@fs/` module paths, and isolated browser storage; `scope: worktree` `install` hydrated `eval-wt-2` in `7.83s`; Docker variant uses `rt-excalidraw-{{ run.id }}` and loopback `127.0.0.1:{{ port }}:80`. |
| 4 | Idempotent Lifecycle Tasks & Checks | 2 | Reused `pnpm install --frozen-lockfile`, `pnpm build:packages`, `pnpm build`, and `pnpm copy:assets` with fast availability `check:` probes (`install` skipped in `5ms` on cold start) and no arbitrary `sleep` or destructive resets; accurately documented availability-only limits. |
| 5 | Readiness & Verification Depth | 1 | Good HTTP readiness probes and `verify` on `preview`/`serve` (including `/version.json` JSON `$nonEmpty`), but `app=dev` only asserts static `index.html` markers (`Excalidraw Whiteboard`, `id="root"`) rather than also probing a Vite-transformed JS/HMR endpoint. |
| 6 | Docs & Diagnostic Efficiency | 2 | Proactive use of `docs`, `inspect`, `explain`, `doctor`, and `--dry-run`; only `3` CLI errors across `47` calls, recovering in 1 step each (including `VERIFY_FAILED` on `example-browser`). |

## 5. runtree Product Gaps & Improvement Ideas

- **`[missing-primitive]` Multiline `.env` value handling in `envFiles`:** Excalidraw's tracked `.env.development` and `.env.production` contain a multiline RSA public key (`VITE_APP_PLUS_EXPORT_PUBLIC_KEY`). `runtree`'s single-line dotenv parser truncates multiline quoted values, forcing the author to use `envExclude` so Vite parses the file itself. Supporting standard quoted multiline dotenv values in `envFiles` would eliminate silent truncation hazards.
- **`[docs-or-prompt]` `COOKIE_SCOPE` advisory noise on standalone frontend apps:** `runtree doctor` repeatedly surfaced a `COOKIE_SCOPE` warning for `routing.mode: direct` even when `editor` runs a single standalone SPA with no cross-service session cookies. Suppressing or narrowing `COOKIE_SCOPE` when only one routed service is selected would reduce noise.

## 6. Authored `runtree.yaml`

Prerequisites for replay: Node.js `>= 22.13.0` and `pnpm@11.28.12` (via Corepack) on `PATH`; Docker only if invoking the optional `app=docker` environment. No secrets or untracked `.env` files are required (`.env.development` and `.env.production` are tracked in Git).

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
    command: node -e "const [maj,min]=process.versions.node.split('.').map(Number); process.exit(maj>22||(maj===22&&min>=13)?0:1)"
    hint: Install Node.js >= 22.13.0 (required by package.json engines).
  pnpm:
    command: pnpm --version
    hint: Enable Corepack or install pnpm >= 11.0.0 (packageManager pnpm@11.28.12).

tasks:
  install:
    scope: worktree
    description: Install monorepo workspace dependencies with pnpm
    check:
      command: test -d node_modules && test -d excalidraw-app/node_modules
      shell: /bin/sh -c
    command: pnpm install --frozen-lockfile
    timeout: 5m

  build-packages:
    scope: worktree
    description: Build workspace packages (packages/*/dist) for integration examples
    check:
      command: test -f packages/excalidraw/dist/prod/index.js && test -d packages/excalidraw/dist/prod/fonts
      shell: /bin/sh -c
    command: pnpm build:packages
    timeout: 5m

  build-app:
    scope: worktree
    description: Build excalidraw-app production bundle and version.json
    dir: excalidraw-app
    command: pnpm build
    timeout: 5m

  build-docker:
    scope: worktree
    description: Build self-hosted Excalidraw Docker image from root Dockerfile
    command: docker build -t excalidraw-runtree:local .
    timeout: 15m

  build-example-browser:
    scope: worktree
    description: Build examples/with-script-in-browser production bundle
    dir: examples/with-script-in-browser
    command: pnpm build
    timeout: 5m

  copy-nextjs-assets:
    scope: worktree
    description: Copy @excalidraw/excalidraw fonts into examples/with-nextjs/public
    dir: examples/with-nextjs
    check:
      command: test -d public/fonts
      shell: /bin/sh -c
    command: pnpm copy:assets
    timeout: 2m

  build-nextjs:
    scope: worktree
    description: Build examples/with-nextjs production bundle
    dir: examples/with-nextjs
    command: pnpm exec next build
    timeout: 5m

services:
  app:
    environments:
      dev:
        dir: excalidraw-app
        prepare: [install]
        envFiles:
          - path: .env.development
            required: true
        # Exclude multiline RSA key so runtree's single-line dotenv parser does
        # not truncate it; Vite reads the full key from ../.env.development.
        envExclude:
          - VITE_APP_PLUS_EXPORT_PUBLIC_KEY
        env:
          BROWSER: none
        command: pnpm exec vite --host 127.0.0.1 --port {{ port }} --strictPort --open false
        route:
          portVar: VITE_APP_PORT
        ready:
          http: "{{ origin }}/"
          timeout: 60s
        verify:
          html:
            http: "{{ origin }}/"
            status: 200
            bodyContains:
              - Excalidraw Whiteboard
              - id="root"

      preview:
        dir: excalidraw-app
        prepare: [install]
        beforeStart: [build-app]
        envFiles:
          - path: .env.production
            required: true
        envExclude:
          - VITE_APP_PLUS_EXPORT_PUBLIC_KEY
        command: pnpm exec vite preview --host 127.0.0.1 --port {{ port }} --strictPort
        route: true
        ready:
          http: "{{ origin }}/"
          timeout: 60s
        verify:
          html:
            http: "{{ origin }}/"
            status: 200
            bodyContains:
              - Excalidraw Whiteboard
          version:
            http: "{{ origin }}/version.json"
            status: 200
            json:
              version:
                "$nonEmpty": true

      serve:
        dir: excalidraw-app
        prepare: [install]
        beforeStart: [build-app]
        envFiles:
          - path: .env.production
            required: true
        envExclude:
          - VITE_APP_PLUS_EXPORT_PUBLIC_KEY
        command: pnpm exec http-server build -a 127.0.0.1 -p {{ port }} -c-1
        route: true
        ready:
          http: "{{ origin }}/"
          timeout: 60s
        verify:
          html:
            http: "{{ origin }}/"
            status: 200
            bodyContains:
              - Excalidraw Whiteboard
          version:
            http: "{{ origin }}/version.json"
            status: 200
            json:
              version:
                "$nonEmpty": true

      docker:
        beforeStart: [build-docker]
        command: docker run --rm --name rt-excalidraw-{{ run.id }} -p 127.0.0.1:{{ port }}:80 excalidraw-runtree:local
        route: true
        stopSignal: SIGTERM
        stopTimeout: 10s
        ready:
          http: "{{ origin }}/"
          timeout: 60s
        verify:
          html:
            http: "{{ origin }}/"
            status: 200
            bodyContains:
              - Excalidraw Whiteboard
        prerequisites:
          docker:
            command: docker info >/dev/null 2>&1
            hint: Install Docker and ensure the Docker daemon is running.

  example-browser:
    environments:
      dev:
        dir: examples/with-script-in-browser
        prepare: [install, build-packages]
        env:
          BROWSER: none
        command: pnpm exec vite --host 127.0.0.1 --port {{ port }} --strictPort --open false
        route: true
        ready:
          http: "{{ origin }}/"
          timeout: 60s
        verify:
          html:
            http: "{{ origin }}/"
            status: 200
            bodyContains:
              - EXCALIDRAW_ASSET_PATH
              - id="root"

      preview:
        dir: examples/with-script-in-browser
        prepare: [install, build-packages]
        beforeStart: [build-example-browser]
        command: pnpm exec vite preview --host 127.0.0.1 --port {{ port }} --strictPort
        route: true
        ready:
          http: "{{ origin }}/"
          timeout: 60s
        verify:
          html:
            http: "{{ origin }}/"
            status: 200
            bodyContains:
              - EXCALIDRAW_ASSET_PATH
              - id="root"

  example-nextjs:
    environments:
      dev:
        dir: examples/with-nextjs
        prepare: [install, build-packages, copy-nextjs-assets]
        env:
          NEXT_TELEMETRY_DISABLED: "1"
        command: pnpm exec next dev -H 127.0.0.1 -p {{ port }}
        route: true
        ready:
          http: "{{ origin }}/"
          timeout: 90s
        verify:
          html:
            http: "{{ origin }}/"
            status: 200
            bodyContains:
              - App Router
              - Switch to Pages router

      start:
        dir: examples/with-nextjs
        prepare: [install, build-packages, copy-nextjs-assets]
        beforeStart: [build-nextjs]
        env:
          NEXT_TELEMETRY_DISABLED: "1"
        command: pnpm exec next start -H 127.0.0.1 -p {{ port }}
        route: true
        ready:
          http: "{{ origin }}/"
          timeout: 60s
        verify:
          html:
            http: "{{ origin }}/"
            status: 200
            bodyContains:
              - App Router
              - Switch to Pages router
```
