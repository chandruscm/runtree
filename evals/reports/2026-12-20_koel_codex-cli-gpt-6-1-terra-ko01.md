---
protocol_version: 1
protocol_commit: 234ca06c078d690dc9bc461f1c74c1fbfb3ebe5b
trial_id: ko01
date: "2026-12-20"
project: koel
evaluation_mode: fresh
revision_policy: pinned
scenario: standard
fixture_report: null
baseline_report: null
baseline_runtree_commit: null
repo_url: "https://github.com/koel/koel"
repo_commit: daaaeb3ae088d6ef664e6a2b3578f6126983e8da
repo_license: MIT

runtree_version: 0.1.0-alpha.3
runtree_commit: 234ca06c078d690dc9bc461f1c74c1fbfb3ebe5b
runtree_dirty: false
binary_sha256: d946cf6c00b5d78d60e94d591a530a4861293816282360605628430dfe13460c
config_sha256: f397b28da3415ce4845265da5fde5037eccf533a3f992f3d17fcd4cac75c04c3
replayable: false
preset: local
selections: {"app": "local", "database": "sqlite", "vite": "local"}

agent_harness: codex-cli
model: gpt-6.1-terra
thinking_level: default
os_arch: "macOS 26.3.2, Darwin 25.3.0 arm64"
execution:
  location: local
  provider: null
  cpu_count: 10
  memory_gb: 24
  disk_free_gb: 18.8
  docker_available: true
  cache_state: mixed
  sandbox: codex-workspace-write

outcome: partial
assessment:
  judge_model: gpt-6.3-astra
  comparable: true
  blocker_category: null
  first_failed_gate: 3
  scenario_passed: null
gap_categories: ["diagnostic-hint", "worktree-or-lifecycle", "docs-or-prompt", "ecosystem-quirk"]
rubric_score: 7
rubric_scores:
  capability_decomposition: 2
  env_and_endpoints: 2
  worktree_isolation: 0
  lifecycle: 1
  verification: 1
  diagnostics: 1

timings_sec:
  turn1_setup: 94.5454
  turn2_presets: 131.8981
  total_agent_setup: 226.4435
  cold_start: 1.0435
  second_worktree_start: 6.5459

tokens:
  input: 2245932
  cache_read: 2179069
  output: 8735
  thinking: 2598
  total: 2254667

activity:
  agent_turns: 2
  total_tool_calls: 36
  runtree_cli_calls: 36
  runtree_cli_errors: 6

verification:
  main_configured: 2
  main_passed: 2
  linked_configured: 2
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

# Eval Report: `koel` — `fresh` · `ko01`

## 1. Executive Summary & Gate Funnel

**Partial, Gate 3.** Laravel served Koel and pointed Chrome at the right
Vite server. A new checkout lacked the Composer autoloader even though
`doctor --services` reported the file present. During setup, a dry run
printed a disposable key. The agent changed how it loaded the key and
rotated it. No generated value is included here.

Fresh pinned standard job, clean local release, 45 minutes for setup.
No prior matched trial or replay fixture. Host-only, loopback and public
dependencies, private home and state. PHP 8.5.14 with GD built from the
matching source, Composer 2.11.4 (lock platform requirements passed),
Node 24.15.0, pnpm 10.32.1 and Chrome 159. Cold application installs.

## 2. Timings, Token Usage & Runtree CLI Trajectory

Codex CLI 0.165.0. Checked both turns, automatically supplied instructions
and tool history against the clone and confinement rule. No outer Runtree
materials found. Used the final cumulative session counters; cached input
and reasoning are subsets. Counted model tools separately from individual
CLI invocations, including failures within successful shell groups.

- Consulted authoring, walkthrough, verification, worktrees, tasks, env,
  composition, routing, templates, readiness and task, environment and
  prerequisite schemas. `VERIFY_FAILED` once: the documentation root lacked
  the expected text. Retargeting to `/index.md` and retrying the named
  check on the retained ID worked. Initial app doctor exited 1 with three
  `PREREQUISITE_FAILED` checks; docs alone were runnable.
- One `SECTION_NOT_FOUND` for `presets` and one `DEF_NOT_FOUND` for
  `PresetConfig`. Other lookups succeeded. Composer installation without
  scripts, package discovery, key generation and migration were manual.
  `start --dry-run --text` showed the value returned as `APP_KEY` by a
  dotenv `envCommand`. The agent moved the read inside the launch command,
  replaced the temporary key and restarted. Final file mode 0600.
- During start, status included `8b0aa59139a8` but `logs --id` returned
  `RUN_NOT_FOUND` once. `/up` returned 404 and the run hit one
  `SERVICE_READY_TIMEOUT`. Inspecting the actual routes led to `/api/ping`;
  the next start passed.

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- Turn 1 verified `docs=local` live, previewed the app alone and with
  docs, then asked about workflows. Turn 2 verified bare `start` with
  `local`. Both default and named explain succeeded. Coordinator preview
  against the agent's active run detected a caller PATH/environment
  change (`SERVICE_CONFIG_CHANGED`). Stopped both runs and the daemon;
  zero active before timing. No alternate preset or extra scenario.
- Main `8b0aa59139a8`: Vite and app runners 26437 and 26464, loopback
  listeners 26445:5872 and 26478:5873 respectively. Both ready at the
  five-second sample and 2/2 verified. SQLite had 135 migration records.
  Root returned 200 HTML. Both Vite client and application entry modules
  matched `public/hot` and returned 200 JavaScript. Chrome rendered the
  login screen and received HMR on 5872. `/api/ping` returned 200 with an
  empty body, consistent with `routes/api.base.php:128` and the upstream
  request context test.
- Linked `34470cadb95e`: Node tools were present, `vendor/autoload.php`
  absent. PHP exited 255; start returned 7 `SERVICE_EXITED`. No simultaneous
  second app to probe. Both linked URLs were unresolved and verify failed
  0/2 passed with invalid ports during DNS. Linked doctor reported both
  prerequisites healthy from main with `-w` and from inside the new tree.
  Both checkouts would use the same state-relative database and key;
  concurrent writes were never observed.
- Main still rendered, connected to its Vite socket and passed both checks
  after rollback. Removing the linked checkout preserved both main PIDs
  and 2/2 checks. Stop-all left zero deployments, daemon stopped and no
  trial listeners or processes remained. Removed the agent's verified
  temporary HTML response. Both HEADs matched the pin. Tracked, staged
  and existing env files stayed unchanged; only main gained `runtree.yaml`.
  The coordinator did not change the key.

## 4. Qualitative Rubric

| Criterion | Score | Evidence |
|---|---:|---|
| Capability decomposition | 2 | Independent docs and Vite, SQLite supplies a driver, app orders Vite. |
| Env and endpoints | 2 | Dynamic ports, app URL from origin and correct live Vite references. |
| Worktree isolation | 0 | Missing autoloader and fixed state paths. |
| Lifecycle | 1 | Worktree Node preparation checks executable presence; PHP setup is manual. |
| Verification | 1 | Client and ping pass independently of page wiring or migrations. |
| Diagnostics | 1 | Targeted docs and check retry worked; preset discovery and pending logs failed. |

## 5. Runtree Product Gaps & Improvement Ideas

- **[diagnostic-hint] Secret handling.** Mask application keys in previews.
  A synthetic dotenv fixture repeated the disclosure in text and JSON,
  while `API_KEY` was masked. Test both output formats with inert markers.
- **[worktree-or-lifecycle] Relative prerequisites.** Report which checkout
  satisfied a file check. Demonstrate a worktree-local command check when
  main cannot provide the dependency. Teach how to prepare a new checkout.
- **[docs-or-prompt] Discovery.** Point preset searches to composition and
  the root schema instead of unrelated definitions.
- **[diagnostic-hint] Run targeting.** Identify pending runs and reject
  unresolved verification URLs before attempting network checks.
- **[ecosystem-quirk] Health routes.** Confirm a route is registered
  before using it. Here the configured framework health path returned 404.

## 6. Authored `runtree.yaml`

Inspection only. Requires manual Composer install, package discovery,
migrated disposable SQLite and a private generated application key. Never
reuse another checkout's state. Neither generated key appears below.

```yaml
version: 1
project: koel
routing: {mode: direct, host: 127.0.0.1}
defaultPreset: local
presets:
  local: {app: local, vite: local, database: sqlite}
tasks:
  node-dependencies:
    scope: worktree
    check: test -x node_modules/.bin/vitepress && test -x node_modules/.bin/vp
    command: pnpm install --frozen-lockfile --ignore-scripts
    timeout: 10m
services:
  docs:
    environments:
      local:
        prepare: [node-dependencies]
        command: pnpm docs:dev --host 127.0.0.1 --port {{ port }} --strictPort
        route: true
        ready: {http: "{{ origin }}/"}
        verify:
          home:
            http: "{{ origin }}/index.md"
            status: 200
            bodyContains: "The official documentation for Koel"
  database:
    environments:
      sqlite:
        exports: {driver: sqlite}
  vite:
    environments:
      local:
        prepare: [node-dependencies]
        command: pnpm exec vp dev --host 127.0.0.1 --port {{ port }} --strictPort
        route: true
        ready: {http: "{{ origin }}/@vite/client"}
        verify:
          client:
            http: "{{ origin }}/@vite/client"
            status: 200
            bodyContains: "vite"
  app:
    environments:
      local:
        dependsOn: [vite]
        command: 'export APP_KEY="$(cat "$RUNTREE_HOME/koel-local.key")"; exec php artisan serve --host=127.0.0.1 --port={{ port }} --no-reload'
        route: true
        envPassthrough: [RUNTREE_HOME]
        env:
          APP_ENV: local
          APP_URL: "{{ origin }}"
          DB_CONNECTION: "{{ services.database.exports.driver }}"
          DB_DATABASE: "${RUNTREE_HOME:?Set RUNTREE_HOME to the local Runtree state directory}/koel-local.sqlite"
          DB_URL: ""
          SESSION_DRIVER: file
          CACHE_DRIVER: file
          QUEUE_CONNECTION: sync
        prerequisites:
          php-dependencies:
            file: vendor/autoload.php
            hint: Install Composer dependencies without modifying .env.
          local-state:
            command: 'test -s "$RUNTREE_HOME/koel-local.key" && test -f "$RUNTREE_HOME/koel-local.sqlite"'
            hint: Initialize the disposable SQLite database and application key in RUNTREE_HOME.
        ready: {http: "{{ origin }}/api/ping"}
        verify:
          api:
            http: "{{ origin }}/api/ping"
            status: 200
```
