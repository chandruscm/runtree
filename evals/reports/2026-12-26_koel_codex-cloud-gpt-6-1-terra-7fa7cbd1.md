---
protocol_version: 1
protocol_commit: 73080476487e8b4a9d51f8ad02570cbf974705dc
trial_id: 7fa7cbd1
date: '2026-12-26'
project: koel
evaluation_mode: fresh
revision_policy: pinned
scenario: standard
fixture_report: null
baseline_report: null
baseline_runtree_commit: null
repo_url: https://github.com/koel/koel
repo_commit: daaaeb3ae088d6ef664e6a2b3578f6126983e8da
repo_license: MIT
runtree_version: 0.2.0
runtree_commit: 73080476487e8b4a9d51f8ad02570cbf974705dc
runtree_dirty: false
binary_sha256: 2547fe485c523844b5f4e872eac763af0592405d5f507ae4aade2c00c4c98158
config_sha256: ef85c8f5d9c65deca2856382e9b1bf717430c96fafbd2518950d50ee46cbf32d
replayable: true
preset: local
selections:
  app: development
  database: sqlite
  vite: local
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
- ecosystem-quirk
rubric_score: 10
rubric_scores:
  capability_decomposition: 2
  env_and_endpoints: 2
  worktree_isolation: 2
  lifecycle: 1
  verification: 2
  diagnostics: 1
timings_sec:
  turn1_setup: 279.8
  turn2_presets: 311.382
  total_agent_setup: 591.182
  cold_start: 5.4563
  second_worktree_start: 15.0275
tokens:
  input: null
  cache_read: null
  output: null
  thinking: null
  total: null
activity:
  agent_turns: 2
  total_tool_calls: null
  runtree_cli_calls: 47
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
  main_cold_start_and_verify: true
  independent_oracle_main: true
  concurrent_second_worktree: true
  clean_teardown: true
---

# Eval report · koel · fresh · `7fa7cbd1`

## 1. Executive summary and gate results

**Pass · 4/4 gates.** The local default connected Laravel to the correct Vite instance in both checkouts. The final workflow uses a run-specific hot file and refuses to start over an existing checkout environment.

PHP 8.4.27, Composer 2.9.4, SQLite, Node 24.22.3 and pnpm 10.32.1 were available. During Turn 1 the coordinator fixed the disposable PHP launcher to provide its library and INI paths after the managed process could not resolve libargon2. The agent also passed the library path through. Exclude this trial from matched comparisons. The coordinator built the clean release locally and pinned the project before setup. The 75-minute agent budget excluded independent checks. Public dependency access was restricted to the host allowlist. No replay or matched baseline was selected. Prior Terra trials used macOS and Codex CLI, and Round 4 used Gemini.

## 2. Timing, usage and CLI activity

A fresh Codex Cloud subagent received no parent history. Its first launcher call returned the setup prompt from the candidate in the target checkout. The coordinator resumed the same agent with the catalog request. The audit covered the initial instructions, both responses and the private command record (31 launcher invocations). A process listing showed the host launcher name without exposing project material. Turn 2 includes a delayed handoff receipt (143 seconds from last command completion to receipt). Wall times include dispatch and response delivery. Token counters were unavailable. Unmeasured activity is null.

The first explicit app selection required a missing environment file. A disposable SQLite variant generated a new key and ran migrations. The agent recovered a docs verification error, changed the application readiness path from `/up` to `/` after a timeout, and ran the app and docs together. A build rewrote tracked `public/sw.js`. The agent restored the pinned file and switched to the narrower frontend build command. Turn 2 added separate database and Vite selections, a generated router and Vite configuration under the run directory, and live default verification.

## 3. Main and linked worktrees

Only the new YAML appeared in the primary audit. The original environment example stayed unchanged. Explain accepted the default and named preset. After all runs stopped, bare start brought up `17b1768fa25f` with Vite PID 53741 on 5517 and PHP PID 53803 on 5518. Both configured checks passed after five seconds. The root returned HTML referencing the matching Vite origin, the TypeScript entry returned 4,307 bytes, and `/api/ping` returned an empty 200.

Linked run `2ffab28af40e` used Vite PID 54455 on 5519 and PHP PID 54536 on 5520. Both deployments passed 2/2 concurrently and repeated the independent probes. The hot files matched their respective live origins and the migrated SQLite files had separate inodes (1610364 and 1610383). Both tracked trees stayed clean.

Removing the linked worktree left the primary active. Final stop and daemon shutdown released all four listeners and managed processes. No container or source cleanup was needed during the gates.

## 4. Qualitative rubric

| Criterion | Score | Evidence |
|---|---:|---|
| Decomposition | 2 | The database exports its path and the app orders startup against Vite. |
| Environment and endpoints | 2 | The final preset derives both origins, including the CORS response, without a tracked edit. |
| Worktree isolation | 2 | The router, hot file, storage and SQLite file live under the run directory. |
| Lifecycle | 1 | Install checks test file existence. Every app start runs migration discovery. |
| Verification | 2 | Home verification checks the expected Vite client URL and the client check requires the correct CORS header. |
| Diagnostics | 1 | Targeted documentation and inspection helped, but reaching the first working app took repeated attempts. |

## 5. Product findings

- **[ecosystem-quirk]** The normal build changed a tracked service worker. Explicitly checking Git status immediately after the first build would catch this before extra variants are tested. The agent restored the file before handoff.

## 6. Authored `runtree.yaml`

The configuration below matches the original bytes. Use the prerequisites in section 1.

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: koel
routing: {mode: direct, host: 127.0.0.1}
defaultPreset: local
presets:
  local: {app: development, vite: local, database: sqlite}
tasks:
  composer-install:
    scope: worktree
    timeout: 15m
    check: test -f vendor/autoload.php
    command: composer install --no-interaction --no-scripts
  frontend-install:
    scope: worktree
    timeout: 15m
    check: test -x node_modules/.bin/vitepress
    command: pnpm install --frozen-lockfile
  frontend-build:
    scope: worktree
    timeout: 15m
    check: test -f public/build/manifest.json
    command: pnpm install --frozen-lockfile && pnpm exec vp build
services:
  app:
    environments:
      local:
        prepare: [composer-install, frontend-build]
        stdio: pipe
        envPassthrough: [LD_LIBRARY_PATH]
        command: php artisan serve --host=127.0.0.1 --port={{ port }} --no-interaction
        route: true
        envFiles:
          - {path: .env, required: true, secret: true}
        env:
          APP_URL: "{{ origin }}"
        ready: {http: "{{ origin }}/", timeout: 60s}
        verify:
          home: {http: "{{ origin }}/", status: 200, bodyContains: ["<title>Koel</title>", "{{ origin }}/manifest.json"]}
      development:
        prepare: [composer-install, frontend-install]
        dependsOn: [vite]
        stdio: pipe
        envPassthrough: [LD_LIBRARY_PATH]
        command: |
          test ! -f .env || { echo 'development requires a checkout without .env' >&2; exit 1; }
          mkdir -p "{{ run.dir }}/storage/framework/cache/data" "{{ run.dir }}/storage/framework/sessions" "{{ run.dir }}/storage/framework/views" "{{ run.dir }}/storage/logs"
          touch "{{ services.database.exports.path }}"
          export APP_KEY="base64:$(php -r 'echo base64_encode(random_bytes(32));')"
          php -d display_errors=1 artisan migrate --force --no-interaction || exit $?
          cat > "{{ run.dir }}/router.php" <<'PHP'
          <?php
          $path = parse_url($_SERVER['REQUEST_URI'], PHP_URL_PATH);
          if ($path !== '/' && is_file(getcwd() . '/public' . $path)) { return false; }
          define('LARAVEL_START', microtime(true));
          require getcwd() . '/bootstrap/autoload.php';
          $app = require getcwd() . '/bootstrap/app.php';
          $app->booted(function ($app) { $app->make(\Illuminate\Foundation\Vite::class)->useHotFile(getenv('RUNTREE_HOT_FILE')); });
          $kernel = $app->make(\Illuminate\Contracts\Http\Kernel::class);
          $response = $kernel->handle($request = \Illuminate\Http\Request::capture());
          $response->send();
          $kernel->terminate($request, $response);
          PHP
          exec php -S 127.0.0.1:{{ port }} -t public "{{ run.dir }}/router.php"
        route: true
        env:
          APP_ENV: local
          APP_DEBUG: 'false'
          APP_URL: "{{ origin }}"
          DB_CONNECTION: sqlite-persistent
          DB_DATABASE: "{{ services.database.exports.path }}"
          LARAVEL_STORAGE_PATH: "{{ run.dir }}/storage"
          RUNTREE_HOT_FILE: "{{ run.dir }}/hot"
          CACHE_STORE: array
          SESSION_DRIVER: array
          QUEUE_CONNECTION: sync
          BROADCAST_CONNECTION: 'null'
        secrets: [APP_KEY]
        ready: {http: "{{ origin }}/", timeout: 60s}
        verify:
          home: {http: "{{ origin }}/", status: 200, bodyContains: ["<title>Koel</title>", "{{ services.vite.origin }}/@vite/client"]}
      trial:
        prepare: [composer-install, frontend-build]
        stdio: pipe
        envPassthrough: [LD_LIBRARY_PATH]
        command: |
          test ! -f .env || { echo 'trial requires a checkout without .env' >&2; exit 1; }
          mkdir -p "{{ run.dir }}/storage/framework/cache/data" "{{ run.dir }}/storage/framework/sessions" "{{ run.dir }}/storage/framework/views" "{{ run.dir }}/storage/logs"
          touch "{{ run.dir }}/koel.sqlite"
          export APP_KEY="base64:$(php -r 'echo base64_encode(random_bytes(32));')"
          php -d display_errors=1 -d error_reporting=-1 artisan migrate --force --no-interaction || exit $?
          exec php artisan serve --host=127.0.0.1 --port={{ port }} --no-interaction
        route: true
        env:
          APP_ENV: local
          APP_DEBUG: 'false'
          APP_URL: "{{ origin }}"
          DB_CONNECTION: sqlite-persistent
          DB_DATABASE: "{{ run.dir }}/koel.sqlite"
          LARAVEL_STORAGE_PATH: "{{ run.dir }}/storage"
          CACHE_STORE: array
          SESSION_DRIVER: array
          QUEUE_CONNECTION: sync
          BROADCAST_CONNECTION: 'null'
        secrets: [APP_KEY]
        ready: {http: "{{ origin }}/", timeout: 60s}
        verify:
          home: {http: "{{ origin }}/", status: 200, bodyContains: ["<title>Koel</title>", "{{ origin }}/manifest.json"]}
  database:
    environments:
      sqlite:
        exports: {path: "{{ run.dir }}/koel.sqlite"}
  vite:
    environments:
      local:
        prepare: [frontend-install]
        stdio: pipe
        command: |
          test ! -f .env || { echo 'development requires a checkout without .env' >&2; exit 1; }
          cat > "{{ run.dir }}/vite.config.mjs" <<'JS'
          import config from '{{ worktree.path }}/vite.config.ts'
          import laravel from '{{ worktree.path }}/node_modules/laravel-vite-plugin/dist/index.js'
          export default {
            ...config,
            plugins: [...config.plugins.flat(Infinity).filter(plugin => !plugin.name?.startsWith('laravel')), ...laravel({ input: ['resources/assets/js/app.ts', 'resources/assets/js/remote/app.ts'], refresh: true, hotFile: '{{ run.dir }}/hot' })],
            server: { ...config.server, cors: { origin: '{{ services.app.origin }}' } },
          }
          JS
          exec pnpm exec vp dev --config "{{ run.dir }}/vite.config.mjs" --host 127.0.0.1 --port {{ port }} --strictPort
        route: true
        ready: {http: "{{ origin }}/@vite/client", timeout: 60s}
        verify:
          client: {http: "{{ origin }}/@vite/client", status: 200, headers: {Origin: "{{ services.app.origin }}"}, responseHeaders: {Access-Control-Allow-Origin: "{{ services.app.origin }}"}}
  docs:
    environments:
      local:
        prepare: [frontend-install]
        stdio: pipe
        envPassthrough: [LD_LIBRARY_PATH]
        command: pnpm exec vitepress dev docs --host 127.0.0.1 --port {{ port }} --strictPort
        route: true
        ready: {http: "{{ origin }}/", timeout: 60s}
        verify:
          home: {http: "{{ origin }}/index.md", status: 200, bodyContains: "official documentation for Koel"}
```
