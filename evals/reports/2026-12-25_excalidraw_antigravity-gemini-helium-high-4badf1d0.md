---
protocol_version: 1
protocol_commit: 8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913
trial_id: "4badf1d0"
date: "2026-12-25"
project: "excalidraw"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: "2026-12-23_excalidraw_antigravity-gemini-helium-high-a48a203e.md"
baseline_runtree_commit: "4aad9050bcf03f08eb245d1edf741e80dc99aee9"
repo_url: "https://github.com/excalidraw/excalidraw"
repo_commit: "9743fa54f920249a594305c9306e8204b6dbeaf7"
repo_license: "MIT"

runtree_version: "0.1.0-alpha.3"
runtree_commit: "8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913"
runtree_dirty: false
binary_sha256: "23bd84262b3a534d96774a1ea82989e5a274e77b3879dfbd585e1263cd89291e"
config_sha256: "98359b3ea4c5d1e5365ba1e1ead2883eb9284c8bdb4088951b8b1bfa3ad697c3"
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
  disk_free_gb: 41.0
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
gap_categories: []
rubric_score: 12
rubric_scores:
  capability_decomposition: 2
  env_and_endpoints: 2
  worktree_isolation: 2
  lifecycle: 2
  verification: 2
  diagnostics: 2

timings_sec:
  turn1_setup: 643.0654
  turn2_presets: 24.1544
  total_agent_setup: 667.2198
  cold_start: 9.406
  second_worktree_start: 20.255

tokens:
  input: 173612
  cache_read: 3717262
  output: 30698
  thinking: 14986
  total: 204310

activity:
  agent_turns: 2
  total_tool_calls: 102
  runtree_cli_calls: 84
  runtree_cli_errors: 7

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

# Eval Report: `excalidraw` — `fresh` · `4badf1d0`

## 1. Executive Summary & Gate Funnel

- **Overall outcome and first failed assertion:** **Pass, 4/4 gates (`12/12` rubric).** Zero failed assertions. Both `main` (`127.0.0.1:5008`, run `900d80611d17`) and `eval-wt-2` (`127.0.0.1:5009`, run `2df1c9896352`) ran concurrently with isolated browser storage, distinct Vite `/@fs/` checkout paths and HMR `serverHost` endpoints, and verified interactive rectangle drawing and shape controls in Chromium.
- **Inputs:** Fresh pinned `excalidraw` (`9743fa54f920249a594305c9306e8204b6dbeaf7`, MIT), standard scenario, clean release `runtree 0.1.0-alpha.3` (`8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913`, `runtree_dirty: false`). Host environment: Node `v24.24.0`, Corepack `pnpm@11.28.12`, Docker `29.10.0`.
- **Replay fixture:** None (`fresh` mode).
- **Comparison baseline:** Matched against `2026-12-23_excalidraw_antigravity-gemini-helium-high-a48a203e.md` (`4aad9050bcf03f08eb245d1edf741e80dc99aee9`, same pinned SHA, host class, harness, model, thinking level, `editor` preset). Sustained `4/4` gates and `12/12` rubric (`total_agent_setup`: `622.54s` -> `667.22s`, `tokens`: `191,779` -> `204,310`, `cold_start`: `3.68s` -> `9.41s`, `second_worktree_start`: `15.03s` -> `20.26s`).
- **What Worked Smoothly:** Modeled all 8 environments across 3 services (`app`: `dev`, `preview`, `production`, `docker`; `example-browser`: `dev`, `preview`; `example-nextjs`: `dev`, `production`) using clean YAML anchors, `127.0.0.1` loopback binds, `--strictPort`, and safe `worktree.preRemove` cleanup. Multiline `.env.development` / `.env.production` parsed cleanly, Turn 1 deferred presets until requested, and Turn 2 added `defaultPreset: editor` in `24.15s`.
- **Primary Friction / Blockers:** None blocking. The Setup Agent resolved one unquoted YAML colon error, one `stopSignal` / `preRemove` schema error, and one `example-browser` readiness check mismatch cleanly during Turn 1.

## 2. Timings, Token Usage & runtree CLI Trajectory

- **Evidence:** Harness `Antigravity CLI (agy 1.6.1)` pinned explicitly to `--model gemini-helium-high` (`thinking_level: high`). Audited Turn 1 and Turn 2 `stream-json` NDJSON logs via `audit_agy.py`: `auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `models: ["gemini-helium-high", "gemini-helium-high"]`, `init.cwd` matched the trial clone, and `<home>/.gemini` contained zero `runtree` rules or skills. Token counters come from Turn 2's cumulative `result.usage` on `--conversation` resume, verified against disjoint `DONE` `step_update` sums (Turn 1: `input=154,310`, `output=29,035`, `thinking=14,487`, `cache_read=2,987,856`, `total=183,345`; Turn 2: `input=19,302`, `output=1,663`, `thinking=499`, `cache_read=729,406`, `total=20,965`; cumulative `total=204,310`). Wall-clock timings: Turn 1 `643.0654s`, Turn 2 `24.1544s`, total `667.2198s`.
- **Docs & Schema Queries Run by Agent:** `docs --section authoring`, `model`, `concepts`, `routing`, `tasks`, `verify`, `ready`, `env`, `templates`, `worktrees`, `docs --schema PresetConfig --fields-only`, and `docs --schema RuntreeConfig --field presets` / `defaultPreset` across `84` estimated CLI calls (`102` total tool calls).
- **runtree Error Codes Hit & Recovery:**
  - YAML parse error (count: `1`) — Unquoted `: ` on line 34; recovered in 1 edit using block scalar syntax.
  - `CONFIG_INVALID` (count: `4`) — Invalid `stopSignal` option and `worktree.preRemove[0]` type; fixed via `docs --schema` hints.
  - `SERVICE_READY_TIMEOUT` (count: `1`) — `example-browser` readiness check waited on wrong body token while Vite was up; fixed in 1 edit.
  - Schema lookup exit nonzero (count: `1`) — Listed available schema names while checking `PresetConfig`.

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- **Explicit Selection Tested:** `app=dev` (Turn 1)
- **Preset Tested:** `editor` (`defaultPreset`, `app=dev`)
- **Main and linked checks:** Stopped active runs and daemon (`running: false`) before cold start. Primary cold start (`runtree start --compact --json`) returned in `9.406s` (`id: 900d80611d17`, `http://127.0.0.1:5008`, PID `962159`, `install-deps` skipped, `verify: 2/2` — `app.home` and `app.entryModule`). Concurrent `runtree wt new eval-wt-2 && runtree start -w eval-wt-2 --compact --json` completed in `20.255s` (`id: 2df1c9896352`, `http://127.0.0.1:5009`, PID `964624`, `install-deps` completed in `9.308s`, `verify: 2/2`). Both checkouts remained clean (`git status` showed only `?? runtree.yaml` on `main` and empty on `eval-wt-2`).
- **Other workflows:** `app=preview`, `app=production`, `app=docker`, `example-browser=dev/preview`, and `example-nextjs=dev/production` were modeled and checked during Turn 1; `editor` (`app=dev`) was independently verified across Gates 2–3.
- **Optional scenario and teardown:** `runtree wt rm eval-wt-2 --force` ran `preRemove` cleanly, followed by `runtree stop --all` and `runtree daemon stop` (`running: false`). Zero surviving PIDs or listeners on ports `5008`/`5009`.
- **Isolation & Sharing Observations:** Distinct loopback listeners (`127.0.0.1:5008` PID `962189` vs. `127.0.0.1:5009` PID `964655`), distinct `/@vite/client` `serverHost` (`127.0.0.1:5008/` vs. `127.0.0.1:5009/`), distinct `VITE_APP_PORT` (`5008` vs. `5009`) and Vite dep hashes (`45799d52` vs. `7cbe8180`). Independent Chromium verification on `main` alone and then simultaneously on both origins confirmed both editors loaded modules from their own checkout `/@fs/` paths, `eval-wt-2` opened with a completely empty canvas (zero browser storage leakage from `:5008`), and drawing and re-selecting a rectangle on each exposed the full left shape properties panel (`Stroke`, `Background`, `Stroke width`, `Stroke style`, `Sloppiness`, `Edges`, `Opacity`, `Layers`, `Actions`) with zero JS or WebSocket exceptions.

## 4. Qualitative Rubric

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Capability Decomposition | 2 | Modeled `app` (`dev`, `preview`, `production`, `docker`), `example-browser` (`dev`, `preview`), and `example-nextjs` (`dev`, `production`) cleanly with documented exclusions for deprecated `dev-docs/` and external backends. |
| 2 | Non-Invasive Env & Endpoint Wiring | 2 | Preserved tracked `.env.development`/`.env.production` untouched, injected `VITE_APP_PORT: "{{ port }}"` and `BROWSER: "none"`, and bound strictly to `127.0.0.1` with `--strictPort`. |
| 3 | Worktree & State Isolation | 2 | Distinct ports, Vite dep caches, `/@fs/` checkout roots, and per-worktree Docker image tags cleaned up via `worktree.preRemove`. |
| 4 | Idempotent Lifecycle Tasks & Checks | 2 | Stateless `check:` commands on all 6 `prepare` tasks (`install-deps` skipped in `2ms` on `main` and completed in `9.3s` on `eval-wt-2`). |
| 5 | Readiness & Verification Depth | 2 | Real content checks (`<title>Excalidraw Whiteboard</title>`, `id="root"`, transformed `/index.tsx` containing `createRoot`) rather than bare HTTP 200. |
| 6 | Docs & Diagnostic Efficiency | 2 | Recovered cleanly from minor YAML/schema errors via `docs --schema` and completed Turn 2 in `24.15s`. |

## 5. runtree Product Gaps & Improvement Ideas

No blocking or material product gaps surfaced during this trial.

## 6. Authored `runtree.yaml`

Prerequisites for replay: Node.js `>=22.13.0` (tested `v24.24.0`), `pnpm >=11.0.0` (tested `11.28.12`), and Docker only if selecting `app=docker`.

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

worktree:
  preRemove:
    - 'command -v docker >/dev/null 2>&1 && docker image rm -f "excalidraw-rt-{{ worktree.slug }}" >/dev/null 2>&1 || true'

x-node-prereqs: &node-prereqs
  node:
    command: |
      node -e "const [maj, min] = process.versions.node.split('.').map(Number); process.exit(maj > 22 || (maj === 22 && min >= 13) ? 0 : 1)"
    hint: Install Node.js >=22.13.0 (see package.json engines).
  pnpm:
    command: |
      pnpm --version | awk -F. '{ exit ($1 >= 11 ? 0 : 1) }'
    hint: Enable Corepack or install pnpm >=11.0.0 (see package.json engines).

x-app-home-verify: &app-home-verify
  http: "{{ origin }}/"
  status: 200
  bodyContains:
    - "<title>Excalidraw Whiteboard</title>"
    - 'id="root"'

x-app-version-verify: &app-version-verify
  http: "{{ origin }}/version.json"
  status: 200
  json:
    version:
      $nonEmpty: true

x-nextjs-verify: &nextjs-verify
  appRouter:
    http: "{{ origin }}/"
    status: 200
    timeout: 90s
    bodyContains:
      - "App Router"
      - "Switch to Pages router"
  pagesRouter:
    http: "{{ origin }}/excalidraw-in-pages"
    status: 200
    timeout: 90s
    bodyContains:
      - "Pages Router"
      - "Switch to App router"

tasks:
  install-deps:
    scope: worktree
    timeout: 10m
    check: test -d node_modules/.pnpm && test -d excalidraw-app/node_modules
    command: pnpm install --frozen-lockfile

  build-packages:
    scope: worktree
    timeout: 10m
    check: test -f packages/excalidraw/dist/prod/index.js && test -d packages/excalidraw/dist/prod/fonts
    command: pnpm build:packages

  build-app:
    scope: worktree
    timeout: 10m
    check: test -f excalidraw-app/build/index.html && test -f excalidraw-app/build/version.json
    command: pnpm build

  build-example-browser:
    scope: worktree
    timeout: 5m
    check: test -f examples/with-script-in-browser/dist/index.html
    command: pnpm --dir examples/with-script-in-browser build

  copy-nextjs-assets:
    scope: worktree
    timeout: 2m
    check: test -d examples/with-nextjs/public/fonts
    command: pnpm --dir examples/with-nextjs copy:assets

  build-example-nextjs:
    scope: worktree
    timeout: 10m
    check: test -f examples/with-nextjs/build/BUILD_ID
    command: pnpm --dir examples/with-nextjs exec next build

services:
  app:
    environments:
      dev:
        prepare: [install-deps]
        dir: excalidraw-app
        command: pnpm exec vite --host 127.0.0.1 --port {{ port }} --strictPort --open false
        route: true
        envFiles:
          - path: .env.development
            required: true
        env:
          VITE_APP_PORT: "{{ port }}"
          BROWSER: "none"
        prerequisites: *node-prereqs
        ready:
          http: "{{ origin }}/"
          status: 200
          bodyContains: "Excalidraw"
          timeout: 60s
        verify:
          home: *app-home-verify
          entryModule:
            http: "{{ origin }}/index.tsx"
            status: 200
            bodyContains: "createRoot"

      preview:
        prepare: [install-deps, build-app]
        dir: excalidraw-app
        command: pnpm exec vite preview --host 127.0.0.1 --port {{ port }} --strictPort
        route: true
        envFiles:
          - path: .env.production
            required: true
        prerequisites: *node-prereqs
        ready:
          http: "{{ origin }}/"
          status: 200
          bodyContains: "Excalidraw"
          timeout: 60s
        verify:
          home: *app-home-verify
          version: *app-version-verify

      production:
        prepare: [install-deps, build-app]
        dir: excalidraw-app
        command: pnpm exec http-server build -a 127.0.0.1 -p {{ port }} -s
        route: true
        envFiles:
          - path: .env.production
            required: true
        prerequisites: *node-prereqs
        ready:
          http: "{{ origin }}/"
          status: 200
          bodyContains: "Excalidraw"
          timeout: 60s
        verify:
          home: *app-home-verify
          version: *app-version-verify

      docker:
        command: |
          set -eu
          image="excalidraw-rt-{{ worktree.slug }}"
          name="excalidraw-{{ run.id }}"
          docker build -t "$image" .
          cleanup() {
            docker rm -f "$name" >/dev/null 2>&1 || true
          }
          trap cleanup INT TERM EXIT
          docker run --rm --name "$name" -p "127.0.0.1:{{ port }}:80" "$image" &
          child=$!
          wait "$child"
        route: true
        stopSignal: SIGTERM
        stopTimeout: 30s
        prerequisites:
          docker:
            command: command -v docker >/dev/null 2>&1 && docker info >/dev/null 2>&1
            hint: Install Docker and ensure the Docker daemon is running.
        ready:
          http: "{{ origin }}/"
          status: 200
          bodyContains: "Excalidraw"
          timeout: 10m
        verify:
          home: *app-home-verify
          favicon:
            http: "{{ origin }}/favicon-32x32.png"
            status: 200
            responseHeaders:
              content-type: image/png

  example-browser:
    environments:
      dev:
        prepare: [install-deps, build-packages]
        dir: examples/with-script-in-browser
        command: pnpm exec vite --host 127.0.0.1 --port {{ port }} --strictPort --open false
        route: true
        prerequisites: *node-prereqs
        ready:
          http: "{{ origin }}/"
          status: 200
          bodyContains: "EXCALIDRAW_ASSET_PATH"
          timeout: 60s
        verify:
          home:
            http: "{{ origin }}/"
            status: 200
            bodyContains:
              - "<title>React App</title>"
              - 'id="root"'
              - "EXCALIDRAW_ASSET_PATH"
          entryModule:
            http: "{{ origin }}/index.tsx"
            status: 200
            bodyContains: "Excalidraw Example"

      preview:
        prepare: [install-deps, build-packages, build-example-browser]
        dir: examples/with-script-in-browser
        command: pnpm exec vite preview --host 127.0.0.1 --port {{ port }} --strictPort
        route: true
        prerequisites: *node-prereqs
        ready:
          http: "{{ origin }}/"
          status: 200
          bodyContains: "EXCALIDRAW_ASSET_PATH"
          timeout: 60s
        verify:
          home:
            http: "{{ origin }}/"
            status: 200
            bodyContains:
              - "<title>React App</title>"
              - 'id="root"'
              - "EXCALIDRAW_ASSET_PATH"

  example-nextjs:
    environments:
      dev:
        prepare: [install-deps, build-packages, copy-nextjs-assets]
        dir: examples/with-nextjs
        command: pnpm exec next dev -H 127.0.0.1 -p {{ port }}
        route: true
        prerequisites: *node-prereqs
        ready:
          tcp: "127.0.0.1:{{ port }}"
          timeout: 60s
        verify: *nextjs-verify

      production:
        prepare: [install-deps, build-packages, copy-nextjs-assets, build-example-nextjs]
        dir: examples/with-nextjs
        command: pnpm exec next start -H 127.0.0.1 -p {{ port }}
        route: true
        prerequisites: *node-prereqs
        ready:
          tcp: "127.0.0.1:{{ port }}"
          timeout: 60s
        verify: *nextjs-verify
```
