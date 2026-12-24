---
protocol_version: 1
protocol_commit: 4aad9050bcf03f08eb245d1edf741e80dc99aee9
trial_id: "a48a203e"
date: "2026-12-23"
project: "excalidraw"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: "2026-12-22_excalidraw_antigravity-gemini-helium-high-e92a1712.md"
baseline_runtree_commit: "0f5206c6ad800cb31118b6bbcbc3ece7b007e00d"
repo_url: "https://github.com/excalidraw/excalidraw"
repo_commit: "9743fa54f920249a594305c9306e8204b6dbeaf7"
repo_license: "MIT"

runtree_version: "0.1.0-alpha.3"
runtree_commit: "4aad9050bcf03f08eb245d1edf741e80dc99aee9"
runtree_dirty: false
binary_sha256: "b675c530b936d4ebd6e01128e507ca3e35c7b6ceaf54b427b2cde6b0659fd208"
config_sha256: "059bebca2abc3d5a9b296bddcd60368690ac75bd833e89e0aa84965a9d8a0ae5"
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
  disk_free_gb: 65.87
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
  turn1_setup: 597.6934
  turn2_presets: 24.842
  total_agent_setup: 622.5354
  cold_start: 3.6828
  second_worktree_start: 15.0349

tokens:
  input: 157450
  cache_read: 3138979
  output: 34329
  thinking: 18302
  total: 191779

activity:
  agent_turns: 2
  total_tool_calls: 89
  runtree_cli_calls: 43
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

# Eval Report: `excalidraw` — `fresh` · `a48a203e`

## 1. Executive Summary & Gate Funnel

- **Overall outcome and first failed assertion:** **Pass, 4/4 gates (`12/12` rubric).** Zero failed assertions. Both `main` and `eval-wt-2` ran concurrently on distinct loopback ports (`127.0.0.1:4511` and `127.0.0.1:4512`) with isolated browser storage, distinct Vite `/@fs/` checkout paths, matching `directSocketHost` HMR endpoints, and verified interactive rectangle drawing and shape controls in Chromium.
- **Inputs:** Fresh pinned `excalidraw` (`9743fa54f920249a594305c9306e8204b6dbeaf7`, MIT), standard scenario, clean release `runtree 0.1.0-alpha.3` (`4aad9050bcf03f08eb245d1edf741e80dc99aee9`, `runtree_dirty: false`) built locally on the cloud VM. Host bootstrapped with `scripts/eval-env-setup.sh --all`: Node `v24.24.0`, Corepack `pnpm@11.28.12`, Docker `29.10.0` + Compose `v5.8.0`. Public registries; 30m Turn 1 / 20m Turn 2 timeout budgets.
- **Replay fixture:** None (`fresh` mode).
- **Comparison baseline:** Matched against `2026-12-22_excalidraw_antigravity-gemini-helium-high-e92a1712.md` (`0f5206c6ad800cb31118b6bbcbc3ece7b007e00d`, same pinned SHA, host class, harness `Antigravity CLI 1.6.1`, model `gemini-helium-high`, thinking `high`, `editor` preset). Improvements over `e92a1712`: rubric rose from `11/12` to **`12/12`** (`app=dev` now verifies both `index.html` `/@vite/client` and transformed `/index.tsx` module), multiline `.env.development` / `.env.production` loaded cleanly without requiring an `envExclude` workaround (directly validating `c656e42`'s multiline dotenv fix), `app=docker` was also live-verified in Turn 1, setup time dropped (`653.73s` → `622.54s`), cold start dropped (`4.685s` → `3.6828s`), and total tokens dropped `32.6%` (`284,438` → `191,779`).
- **What Worked Smoothly:** All 8 environments across 3 services (`app`: `dev`, `preview`, `production`, `docker`; `example`: `dev`, `preview`; `nextjs`: `dev`, `production`) were verified live in Turn 1 before adding `defaultPreset: editor` in Turn 2. Multiline RSA key parsing in `.env.development` / `.env.production` succeeded natively without `envExclude`, and `worktree.preRemove` cleaned up worktree-scoped Docker images safely.
- **Primary Friction / Blockers:** None blocking. The Setup Agent briefly hit a YAML quoting syntax error on the `pnpm` prerequisite awk command and an `ExcalidrawLib` substring mismatch on `example=dev`, recovering in 1 edit cycle each.

## 2. Timings, Token Usage & runtree CLI Trajectory

- **Evidence:** Harness `Antigravity CLI (agy 1.6.1)` pinned explicitly to `--model gemini-helium-high` (`thinking_level: high`). Audited Turn 1 and Turn 2 `stream-json` NDJSON logs via `audit_agy.py`: `auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `models: ["gemini-helium-high", "gemini-helium-high"]`, `init.cwd` matched the trial clone, and `<home>/.gemini` contained no `runtree` rules or skills. Token counters come from Turn 2's cumulative `result.usage` on `--conversation` resume, verified against disjoint `DONE` `step_update` sums (Turn 1: `input=143,555`, `output=32,349`, `thinking=17,611`, `cache_read=2,604,611`, `total=175,904`; Turn 2: `input=13,895`, `output=1,980`, `thinking=691`, `cache_read=534,368`, `total=15,875`; cumulative `total=191,779`, where `agy` defines `total_tokens = input_tokens + output_tokens` with `cache_read_tokens` reported separately). Wall-clock timings: Turn 1 `597.6934s`, Turn 2 `24.842s`, total `622.5354s`.
- **Docs & Schema Queries Run by Agent:** Consulted `docs --section authoring`, `docs --schema` (`WorktreeHooksConfig`, `preRemove`), `inspect config --paths`, `init --json`, `inspect`, `explain`, `inspect diff`, `wt setup --dry-run`, `doctor --services`, and `start --dry-run` across `43` estimated CLI invocations (`89` total tool calls).
- **runtree Error Codes Hit & Recovery:**
  - Schema lookup exit `3` (step 79, count: `1`) — Queried `WorktreeHooksConfig` field schema; recovered immediately.
  - `CONFIG_PARSE_ERROR` (steps 87–90, exit `2`, count: `4` chained inspect/preview commands in one batch) — Unquoted `: ` inside inline `awk` command on line 14; quoted the YAML string cleanly on the next edit.
  - `VERIFY_FAILED` (step 99, exit `6`, count: `1`) — `example=dev` checked for `ExcalidrawLib` in `/`, which Vite rewrites to an `html-proxy` module URL; switched assertions to `/@vite/client`, `EXCALIDRAW_ASSET_PATH`, and transformed `/index.tsx` and passed live.
  - `app=docker` wrapper exit `1` (step 114, count: `1`) — Removed leading `exec ` prefix in `app=docker` command so `runtree` spawned `docker run` directly and verified green.

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- **Explicit Selection Tested:** Setup Agent live-verified `app=dev`, `app=preview`, `app=production`, `app=docker`, `example=dev`, `example=preview`, `nextjs=dev`, and `nextjs=production` in Turn 1 before adding presets.
- **Preset Tested:** `editor` (`defaultPreset`, resolving to `app=dev`).
- **Main and linked checks:** Stopped Setup Agent daemon before Gate 2 (`daemon status --json` confirmed `running: false`).
  - `main` (`id: 77ac4cdbf16b`): cold-started in `3.6828s` (`install` skipped in `5ms`), bound strictly to `127.0.0.1:4511` (runner PID `289775`, Vite PID `289805`), still running after `5s`, `verify --json` passed `2/2` (`app.html`, `app.entry`), and `/@vite/client` reported `directSocketHost = "127.0.0.1:4511/"`. Browser oracle on `http://127.0.0.1:4511/` loaded HTTP `200` (`"Excalidraw Whiteboard"`), confirmed Vite module paths under `/@fs/tmp/eval-work/a48a203e/excalidraw/`, drew a rectangle on an empty canvas, verified all shape controls on selection (`Stroke`, `Background`, `Stroke width`, `Stroke style`, `Sloppiness`, `Edges`, `Opacity`, `Layers`, `Actions`), and confirmed persistence across reload.
  - `eval-wt-2` (`id: f708194aa24a`): `wt new eval-wt-2` + `start -w eval-wt-2` completed in `15.0349s` (`install` ran in `5.714s`), bound strictly to `127.0.0.1:4512` (runner PID `292339`, Vite PID `292369`), `verify -w eval-wt-2 --json` passed `2/2`, and `/@vite/client` reported `directSocketHost = "127.0.0.1:4512/"`.
  - Simultaneous browser oracle while both checkouts ran (`activeDeploymentCount: 2`): `http://127.0.0.1:4512/` loaded a clean welcome screen (zero storage leakage from `:4511`), served modules from `/@fs/tmp/eval-work/a48a203e/excalidraw-worktrees/eval-wt-2/`, drew a rectangle, and exposed all shape controls. Concurrently, `http://127.0.0.1:4511/` served `/@fs/tmp/eval-work/a48a203e/excalidraw/`, did not show `:4512`'s rectangle, and accepted a new rectangle with all shape controls; reloading `:4512` confirmed only its own rectangle persisted.
  - Git audits before removal confirmed `HEAD` remained `9743fa54f920249a594305c9306e8204b6dbeaf7`, empty `git diff`, `?? runtree.yaml` only in `main`, and clean working tree in `eval-wt-2`.
- **Other workflows:** All 8 declared environments across `app`, `example`, and `nextjs` were verified live by the Setup Agent during Turn 1.
- **Optional scenario and teardown:** Standard scenario. `wt rm eval-wt-2 --force --json` executed `preRemove` cleanly, `stop --all --json` stopped `77ac4cdbf16b`, and `daemon stop --json` exited cleanly (`running: false`). Coordinator also removed the Turn 1 `rt-excalidraw-main:latest` Docker image. Post-teardown `ps`, `ss -tulpn`, `docker ps -a`, and `docker images` confirmed zero surviving PIDs, listeners (`4511`/`4512` closed), containers, or images; trial workspace and `RUNTREE_HOME` were removed cleanly.
- **Isolation & Sharing Observations:** Distinct run IDs (`77ac4cdbf16b` vs `f708194aa24a`), distinct loopback ports (`4511` vs `4512`), distinct PIDs, distinct `/@fs/` checkout paths, independent `node_modules`, and origin-isolated browser storage.

## 4. Qualitative Rubric

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Capability Decomposition | 2 | Cleanly modeled all 8 environments across `app`, `example`, and `nextjs` with YAML verify anchor reuse, minimal `editor` preset (`app: dev`), and clear evidence for excluding deprecated `dev-docs` and external backends. |
| 2 | Non-Invasive Env & Endpoint Wiring | 2 | Zero tracked file edits; all services bind `127.0.0.1` on dynamic ports (`--strictPort --no-open`, `BROWSER=none`); `.env.development` / `.env.production` loaded cleanly via `envFiles` without needing `envExclude` for the multiline RSA key. |
| 3 | Worktree & State Isolation | 2 | Concurrent `main` and `eval-wt-2` verified simultaneously with distinct ports, PIDs, `/@fs/` roots, HMR hosts, and browser storage; `app=docker` scopes both image (`rt-{{ project }}-{{ worktree.slug }}`) and container (`...-{{ run.id }}`) with `preRemove` cleanup. |
| 4 | Idempotent Lifecycle Tasks & Checks | 2 | Checked `prepare` tasks (`install` skipped in `5ms` on cold start, `5.7s` in `eval-wt-2`) with generous build timeouts (`5m`–`15m`), explicit availability-only limits documented, and zero destructive resets or sleeps. |
| 5 | Readiness & Verification Depth | 2 | `app=dev` verifies both HTML (`<title>Excalidraw Whiteboard</title>`, `/@vite/client`) and transformed `/index.tsx` module (`excalidraw`, `createRoot`); built variants check `/assets/`, `bodyNotContains: /@vite/client`, and `/version.json` JSON `$nonEmpty`. |
| 6 | Docs & Diagnostic Efficiency | 2 | Proactive `docs`/`inspect`/`doctor`/`--dry-run` usage; recovered cleanly from YAML quoting and `example=dev` verify mismatches and live-verified every declared environment across 2 turns. |

## 5. runtree Product Gaps & Improvement Ideas

No new product gaps surfaced in this trial. Both gaps noted in Round 1 (`e92a1712`) — multiline `.env` value truncation on `VITE_APP_PLUS_EXPORT_PUBLIC_KEY` and `COOKIE_SCOPE` warning noise on single-service direct routing — were resolved in `4aad905`.

## 6. Authored `runtree.yaml`

Prerequisites for replay: Node.js `>= 22.13.0` and `pnpm@11.28.12` (via Corepack) on `PATH`; Docker only if invoking `app=docker`. No secrets or untracked `.env` files are required.

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: excalidraw
defaultPreset: editor
routing:
  mode: direct
  host: 127.0.0.1

presets:
  editor:
    app: dev

prerequisites:
  node:
    description: Node.js >=22.13.0 (from package.json engines)
    command: 'node -e "const [maj,min]=process.versions.node.split(''.'').map(Number); process.exit(maj>22 || (maj===22 && min>=13) ? 0 : 1)"'
    hint: Install Node.js >=22.13.0 (e.g. via mise/nvm/corepack).
  pnpm:
    description: pnpm >=11.0.0 (packageManager pnpm@11.28.12)
    command: "command -v pnpm >/dev/null 2>&1 && pnpm -v | awk -F. '{exit ($1>=11 ? 0 : 1)}'"
    hint: Run `corepack enable` or install pnpm >=11.0.0.

worktree:
  preRemove:
    - if command -v docker >/dev/null 2>&1; then docker image rm -f rt-{{ project }}-{{ worktree.slug }} >/dev/null 2>&1 || true; fi

tasks:
  install:
    description: Install monorepo workspace dependencies with pnpm
    scope: worktree
    timeout: 10m
    # Availability check only; re-run `pnpm install --frozen-lockfile` after lockfile changes.
    check: test -f node_modules/.modules.yaml && test -d excalidraw-app/node_modules
    command: pnpm install --frozen-lockfile

  build-packages:
    description: Build workspace packages (dist/ and types/) for example apps
    scope: worktree
    timeout: 10m
    # Availability check only; re-run `pnpm build:packages` after editing packages/* source.
    check: test -f packages/excalidraw/dist/prod/index.js && test -f packages/excalidraw/dist/prod/index.css && test -d packages/excalidraw/dist/prod/fonts
    command: pnpm build:packages

  build-app:
    description: Build excalidraw-app production bundle and version.json
    scope: worktree
    timeout: 10m
    dir: excalidraw-app
    # Availability check only; re-run `pnpm build` after source or .env.production changes.
    check: test -f build/index.html && test -f build/version.json
    command: pnpm build

  build-example:
    description: Build examples/with-script-in-browser production bundle
    scope: worktree
    timeout: 5m
    dir: examples/with-script-in-browser
    # Availability check only; re-run `pnpm --dir examples/with-script-in-browser build` after edits.
    check: test -f dist/index.html
    command: pnpm build

  copy-nextjs-assets:
    description: Copy @excalidraw/excalidraw font assets into examples/with-nextjs/public
    scope: worktree
    timeout: 2m
    dir: examples/with-nextjs
    # Availability check only; re-run `pnpm --dir examples/with-nextjs copy:assets` after rebuilding packages.
    check: test -d public/fonts
    command: pnpm copy:assets

  build-nextjs:
    description: Build examples/with-nextjs production bundle (distDir=build)
    scope: worktree
    timeout: 10m
    dir: examples/with-nextjs
    # Availability check only; re-run `pnpm --dir examples/with-nextjs exec next build` after edits.
    check: test -f build/BUILD_ID
    command: pnpm exec next build

  build-docker:
    description: Build worktree-scoped Docker nginx image from Dockerfile
    scope: worktree
    timeout: 15m
    command: docker build -t rt-{{ project }}-{{ worktree.slug }} .

services:
  app:
    environments:
      dev:
        dir: excalidraw-app
        prepare: [install]
        envFiles:
          - path: .env.development
            required: true
        env:
          BROWSER: "none"
        command: pnpm exec vite --host 127.0.0.1 --port {{ port }} --strictPort --no-open --mode development
        route: true
        ready:
          http: "{{ origin }}/"
          timeout: 2m
        verify:
          html:
            http: "{{ origin }}/"
            status: 200
            bodyContains:
              - "<title>Excalidraw Whiteboard</title>"
              - "/@vite/client"
          entry:
            http: "{{ origin }}/index.tsx"
            status: 200
            bodyContains:
              - "excalidraw"
              - "createRoot"

      preview:
        dir: excalidraw-app
        prepare: [install, build-app]
        envFiles:
          - path: .env.production
            required: true
        command: pnpm exec vite preview --host 127.0.0.1 --port {{ port }} --strictPort
        route: true
        ready:
          http: "{{ origin }}/"
          timeout: 1m
        verify: &app_built_verify
          html:
            http: "{{ origin }}/"
            status: 200
            bodyContains:
              - "<title>Excalidraw Whiteboard</title>"
              - "/assets/"
            bodyNotContains:
              - "/@vite/client"
          version:
            http: "{{ origin }}/version.json"
            status: 200
            json:
              version:
                $nonEmpty: true

      production:
        dir: excalidraw-app
        prepare: [install, build-app]
        envFiles:
          - path: .env.production
            required: true
        command: pnpm exec http-server build -a 127.0.0.1 -p {{ port }} -c-1
        route: true
        ready:
          http: "{{ origin }}/"
          timeout: 1m
        verify: *app_built_verify

      docker:
        prerequisites:
          docker:
            description: Docker CLI and daemon reachable
            command: command -v docker >/dev/null 2>&1 && docker info >/dev/null 2>&1
            hint: Install Docker and ensure the daemon is running.
        prepare: [build-docker]
        command: docker run --rm --name rt-{{ project }}-{{ worktree.slug }}-{{ run.id }} -p 127.0.0.1:{{ port }}:80 rt-{{ project }}-{{ worktree.slug }}
        route: true
        ready:
          http: "{{ origin }}/"
          timeout: 1m
        verify:
          html:
            http: "{{ origin }}/"
            status: 200
            bodyContains:
              - "<title>Excalidraw Whiteboard</title>"
              - "/assets/"
            bodyNotContains:
              - "/@vite/client"

  example:
    environments:
      dev:
        dir: examples/with-script-in-browser
        prepare: [install, build-packages]
        env:
          BROWSER: "none"
        command: pnpm exec vite --host 127.0.0.1 --port {{ port }} --strictPort --no-open
        route: true
        ready:
          http: "{{ origin }}/"
          timeout: 1m
        verify:
          html:
            http: "{{ origin }}/"
            status: 200
            bodyContains:
              - "/@vite/client"
              - "EXCALIDRAW_ASSET_PATH"
              - "index.tsx"
          entry:
            http: "{{ origin }}/index.tsx"
            status: 200
            bodyContains:
              - "Excalidraw Example"

      preview:
        dir: examples/with-script-in-browser
        prepare: [install, build-packages, build-example]
        command: pnpm exec vite preview --host 127.0.0.1 --port {{ port }} --strictPort
        route: true
        ready:
          http: "{{ origin }}/"
          timeout: 1m
        verify:
          html:
            http: "{{ origin }}/"
            status: 200
            bodyContains:
              - "<title>React App</title>"
              - "/assets/"
            bodyNotContains:
              - "/@vite/client"

  nextjs:
    environments:
      dev:
        dir: examples/with-nextjs
        prepare: [install, build-packages, copy-nextjs-assets]
        command: pnpm exec next dev -H 127.0.0.1 -p {{ port }}
        route: true
        ready:
          http: "{{ origin }}/"
          timeout: 2m
        verify:
          html:
            http: "{{ origin }}/"
            status: 200
            bodyContains:
              - "App Router"
              - "/excalidraw-in-pages"

      production:
        dir: examples/with-nextjs
        prepare: [install, build-packages, copy-nextjs-assets, build-nextjs]
        command: pnpm exec next start -H 127.0.0.1 -p {{ port }}
        route: true
        ready:
          http: "{{ origin }}/"
          timeout: 1m
        verify:
          html:
            http: "{{ origin }}/"
            status: 200
            bodyContains:
              - "App Router"
              - "/excalidraw-in-pages"
```
