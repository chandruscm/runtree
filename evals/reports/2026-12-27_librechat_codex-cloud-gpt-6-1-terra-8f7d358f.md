---
protocol_version: 1
protocol_commit: 73080476487e8b4a9d51f8ad02570cbf974705dc
trial_id: 8f7d358f
date: '2026-12-27'
project: librechat
evaluation_mode: fresh
revision_policy: pinned
scenario: standard
fixture_report: null
baseline_report: null
baseline_runtree_commit: null
repo_url: https://github.com/LibreChat-AI/LibreChat
repo_commit: f445c04b73675af84b80c66b4fa9c62a919620a8
repo_license: MIT
runtree_version: 0.2.0
runtree_commit: 73080476487e8b4a9d51f8ad02570cbf974705dc
runtree_dirty: false
binary_sha256: 2547fe485c523844b5f4e872eac763af0592405d5f507ae4aade2c00c4c98158
config_sha256: 3e040eea0b42eff5d579fe2171076bd5ead5bf84ad44ac4c63ae70ecce90bc73
replayable: false
preset: local
selections:
  app: image
  mongo: disposable
  search: disposable
agent_harness: other
model: gpt-6.1-terra
thinking_level: default
os_arch: Debian 13.7, Linux 6.18.64 x86_64
execution:
  location: cloud
  provider: Codex Cloud
  cpu_count: 4
  memory_gb: 16
  disk_free_gb: 11.9
  docker_available: true
  cache_state: mixed
  sandbox: workspace-write
outcome: blocked
assessment:
  judge_model: gpt-6.3-astra
  comparable: false
  blocker_category: resources
  first_failed_gate: 3
  scenario_passed: null
gap_categories:
- ecosystem-quirk
- diagnostic-hint
rubric_score: null
rubric_scores:
  capability_decomposition: null
  env_and_endpoints: null
  worktree_isolation: null
  lifecycle: null
  verification: null
  diagnostics: null
timings_sec:
  turn1_setup: 356.496
  turn2_presets: 203.869
  total_agent_setup: 560.365
  cold_start: 105.5073
  second_worktree_start: 49.4316
tokens:
  input: null
  cache_read: null
  output: null
  thinking: null
  total: null
activity:
  agent_turns: 2
  total_tool_calls: null
  runtree_cli_calls: 39
  runtree_cli_errors: 3
verification:
  main_configured: 2
  main_passed: 2
  linked_configured: null
  linked_passed: null
gates:
  context_uncontaminated: true
  zero_app_source_diff: true
  schema_valid: true
  main_cold_start_and_verify: true
  independent_oracle_main: true
  concurrent_second_worktree: false
  clean_teardown: true
---

# Eval report · librechat · fresh · `8f7d358f`

## 1. Executive summary and gate results

**Blocked · 3/4 gates.** Local registration and authenticated sessions worked in both checkouts separately. The rootless Docker VFS driver ran out of disk while creating the second application container. Simultaneous account isolation remains unverified.

Node 24.24.0, npm 11.21.3, Docker 29.9.2, Compose 2.40.3 and Chromium were available. The coordinator cached MongoDB 8.0.20, Meilisearch 1.35.1 and the application image at the full project SHA. The image’s BUILD_COMMIT matched the checkout. The application digest was `sha256:f0087e68a6abd837d240db2ffa3c5cdf435b1ce8ed6a3152fb57991fb002837f`. MongoDB and search digest prefixes were `098862b1339f` and `8b57fc3c7f46`. The app and search use Linux host networking with explicit loopback listeners. Each phase supplied fresh random local signing, encryption and search values through the declared caller inputs. No paid inference key or model request was used. The coordinator built the clean release locally and pinned the project before setup. The 75-minute agent budget excluded independent checks. Public dependency access was restricted to the host allowlist. No replay or matched baseline was selected. Prior Terra trials used macOS and Codex CLI, and Round 4 used Gemini.

## 2. Timing, usage and CLI activity

A fresh Codex Cloud subagent received no parent history. Its first launcher call returned the setup prompt from the candidate in the target checkout. The coordinator resumed the same agent with the catalog request. The audit covered the initial instructions, both responses and the private command record (32 launcher invocations). Wall times include dispatch and response delivery. Token counters were unavailable. Unmeasured activity is null.

The native install failed because the locked SheetJS archive returned HTTP 403. The coordinator confirmed that denial. The agent verified the pinned image and a disposable MongoDB together. It confirmed the UI and the configured server origin before presets. It corrected a comma-joined diff, added search to the default and switched a positional preset preview to bare start. The agent verified the resulting preset and logged in with a disposable local account.

## 3. Main and linked worktrees

Only the intended YAML appeared. Both explain calls succeeded. The coordinator stopped the agent’s stack and confirmed zero deployments while the daemon remained running. The stopped default launched run `84d99ec699d0`. The app, MongoDB and search used runner PIDs 199935, 199692 and 199815 on ports 5638, 5639 and 5640. Containers `8e01892b97a2`, `c126b9de4df9` and `230ea84f5df0` had run-specific names. MongoDB used tmpfs for data and configuration, and Meilisearch used tmpfs for data. Socket inspection confirmed all three listeners were loopback-only.

The five-second sample and both configured checks passed. The coordinator obtained 200 at `/health`, 23 JSON configuration fields and an available search health response. Chromium displayed the local login form. The probe initially looked for an email-type field. The pinned app uses a text field with ID `email`, so the coordinator corrected the selector. Registration and login both returned 200. The authenticated user endpoint returned the expected account, and the matching database contained exactly one such user.

The coordinator released unused installer caches and temporarily moved the next project’s idle preparation files off the disk. Linked checkout creation succeeded. Run `d3d65589e69c` failed when Docker reported no space left on device creating the VFS application layer (process exit 125, `SERVICE_EXITED`). The linked verification attempt exited 3 without running checks. Only the primary was active and it still passed 2/2. There were no tracked or environment changes in either checkout.

**Separate diagnostic.** After stopping the primary, the coordinator launched the linked checkout alone. App, database and search ran on loopback ports 5640, 5641 and 5642 with PIDs 202008, 201729 and 201898. Containers `9244dcc0be62`, `56c8831be4ff` and `9f70ba3be0b4` passed the same application, browser, session, storage and search checks. The two configured checks passed. This result is excluded from the concurrent verification counts.

Removing that live linked checkout released its stack. Stop and daemon shutdown left no live process, listener, container, volume or trial network. All Git audits passed. The coordinator restored and verified the next project’s files.

## 4. Qualitative rubric

Unscored. The attempt lacked sufficient evidence for a valid setup assessment.

## 5. Product findings

- **[ecosystem-quirk]** VFS copies image contents for a new container. Size the host for both container filesystems in addition to the cached layers, and repeat on a larger disk or a host with copy-on-write storage.
- **[diagnostic-hint]** A positional preview of `local` returned advice for explicit pairs. Suggest `-p local` on an exact preset match. The comma-list hint separately identified the diff syntax.

## 6. Authored `runtree.yaml`

The configuration below matches the original bytes. Use the prerequisites in section 1.

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.
version: 1
project: librechat
routing: {mode: direct, host: 127.0.0.1}
defaultPreset: local
presets:
  local: {app: image, mongo: disposable, search: disposable}
notes:
  - 'Local MongoDB is disposable: its data is lost when the run stops. Configure .env with unique credentials before using the app.'
  - 'The local preset requires CREDS_KEY, CREDS_IV, JWT_SECRET, JWT_REFRESH_SECRET and MEILI_MASTER_KEY in .env or the calling environment. MongoDB and search data are disposable.'
  - 'RAG, Redis, channels and deployment stacks require separate configuration and are not included.'
tasks:
  install:
    scope: worktree
    timeout: 20m
    check: test -x node_modules/.bin/turbo
    command: npm ci
  build:
    scope: worktree
    timeout: 20m
    check: test -f client/dist/index.html && test -f packages/api/dist/index.cjs && test -f packages/data-provider/dist/index.js
    command: npm run frontend
services:
  mongo:
    environments:
      disposable:
        command: docker run --rm --name rt-librechat-{{ run.id }} --tmpfs /data/db --tmpfs /data/configdb -p 127.0.0.1:{{ ports.mongo }}:27017 mongo:8.0.20 mongod --noauth --bind_ip_all
        ports: [mongo]
        stdio: pipe
        ready: {tcp: '127.0.0.1:{{ ports.mongo }}', timeout: 120s}
  search:
    environments:
      disposable:
        command: >-
          docker run --rm --name rt-librechat-search-{{ run.id }} --network host
          --tmpfs /meili_data -e MEILI_MASTER_KEY -e MEILI_NO_ANALYTICS=true
          getmeili/meilisearch:v1.35.1 meilisearch --http-addr 127.0.0.1:{{ ports.search }} --db-path /meili_data
        ports: [search]
        stdio: pipe
        envFiles: [{path: .env, secret: true, required: false}]
        envPassthrough: [MEILI_MASTER_KEY]
        secrets: [MEILI_MASTER_KEY]
        ready: {http: 'http://127.0.0.1:{{ ports.search }}/health', timeout: 120s}
  app:
    environments:
      local:
        prepare: [install, build]
        dependsOn: [mongo]
        command: npm run backend
        stdio: pipe
        route: {bindHost: 127.0.0.1}
        envFiles: [{path: .env, secret: true, required: false}]
        envPassthrough: [CREDS_KEY, CREDS_IV, JWT_SECRET, JWT_REFRESH_SECRET]
        secrets: [CREDS_KEY, CREDS_IV, JWT_SECRET, JWT_REFRESH_SECRET]
        env:
          MONGO_URI: 'mongodb://127.0.0.1:{{ services.mongo.ports.mongo }}/LibreChat'
          DOMAIN_CLIENT: '{{ origin }}'
          DOMAIN_SERVER: '{{ origin }}'
          SEARCH: 'false'
        ready: {http: '{{ origin }}/', timeout: 120s}
        verify:
          ui: {http: '{{ origin }}/', bodyContains: 'LibreChat'}
          config: {http: '{{ origin }}/api/config', json: {appTitle: LibreChat, serverDomain: '{{ origin }}'}}
      image:
        dependsOn: [mongo, search]
        command: >-
          docker run --rm --name rt-librechat-app-{{ run.id }}
          --network host
          -e HOST -e PORT -e MONGO_URI -e DOMAIN_CLIENT -e DOMAIN_SERVER
          -e SEARCH -e MEILI_HOST -e MEILI_MASTER_KEY -e ALLOW_REGISTRATION -e ALLOW_EMAIL_LOGIN
          -e CREDS_KEY -e CREDS_IV -e JWT_SECRET -e JWT_REFRESH_SECRET
          ghcr.io/librechat-ai/librechat-dev:f445c04b73675af84b80c66b4fa9c62a919620a8
        stdio: pipe
        route: {bindHost: 127.0.0.1}
        envFiles: [{path: .env, secret: true, required: false}]
        envPassthrough: [CREDS_KEY, CREDS_IV, JWT_SECRET, JWT_REFRESH_SECRET, MEILI_MASTER_KEY]
        secrets: [CREDS_KEY, CREDS_IV, JWT_SECRET, JWT_REFRESH_SECRET, MEILI_MASTER_KEY]
        env:
          MONGO_URI: 'mongodb://127.0.0.1:{{ services.mongo.ports.mongo }}/LibreChat'
          DOMAIN_CLIENT: '{{ origin }}'
          DOMAIN_SERVER: '{{ origin }}'
          SEARCH: 'true'
          MEILI_HOST: 'http://127.0.0.1:{{ services.search.ports.search }}'
          ALLOW_REGISTRATION: 'true'
          ALLOW_EMAIL_LOGIN: 'true'
        ready: {http: '{{ origin }}/', timeout: 120s}
        verify:
          ui: {http: '{{ origin }}/', bodyContains: 'LibreChat'}
          config: {http: '{{ origin }}/api/config', json: {appTitle: LibreChat, serverDomain: '{{ origin }}'}}
```
