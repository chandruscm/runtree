---
protocol_version: 1
protocol_commit: 73080476487e8b4a9d51f8ad02570cbf974705dc
trial_id: 2b8e7b1e
date: '2026-12-27'
project: mastodon
evaluation_mode: fresh
revision_policy: pinned
scenario: standard
fixture_report: null
baseline_report: null
baseline_runtree_commit: null
repo_url: https://github.com/mastodon/mastodon
repo_commit: 404178eb7d9a31ea55464c1811dff2eb26fcafe5
repo_license: AGPL-3.0-only
runtree_version: 0.2.0
runtree_commit: 73080476487e8b4a9d51f8ad02570cbf974705dc
runtree_dirty: false
binary_sha256: 2547fe485c523844b5f4e872eac763af0592405d5f507ae4aade2c00c4c98158
config_sha256: 38cd667c6e81f7768c57dda90e78e7f64b34b5031baba9b328cb01cf2abeb723
replayable: false
preset: null
selections: {}
agent_harness: other
model: gpt-6.1-terra
thinking_level: default
os_arch: Debian 13.7, Linux 6.18.64 x86_64
execution:
  location: cloud
  provider: Codex Cloud
  cpu_count: 4
  memory_gb: 16
  disk_free_gb: 16.1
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
- ecosystem-quirk
rubric_score: 8
rubric_scores:
  capability_decomposition: 1
  env_and_endpoints: 2
  worktree_isolation: 1
  lifecycle: 1
  verification: 2
  diagnostics: 1
timings_sec:
  turn1_setup: 584.903
  turn2_presets: 43.178
  total_agent_setup: 628.081
  cold_start: 0.0118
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
  runtree_cli_calls: 50
  runtree_cli_errors: 5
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

# Eval report · mastodon · fresh · `2b8e7b1e`

## 1. Executive summary and gate results

**Fail · 2/4 gates.** The requested `full` preset and default were missing. Bare start selected no services. The named `web-only` workflow rendered the app with working assets and a correctly advertised streaming server.

Ruby 4.0.10, Bundler 4.1.1, libvips 8.16.1, Node 26.15.1, Yarn 4.19.0, Docker 29.9.2, PostgreSQL 14 Alpine and native Redis 8.0.2 were available. The PostgreSQL and Redis images were pre-pulled. RubyGems denied access to the index host. The coordinator cached 346 locked gems from the public package origin, verified the registry checksums and configured a local file mirror. A host connection interruption during Turn 1 excludes matched timing comparisons. The coordinator built the clean release locally and pinned the project before setup. The 75-minute agent budget excluded independent checks. Public dependency access was restricted to the host allowlist. No replay or matched baseline was selected. Prior Terra trials used macOS and Codex CLI, and Round 4 used Gemini.

## 2. Timing, usage and CLI activity

A fresh Codex Cloud subagent received no parent history. Its first launcher call returned the setup prompt from the candidate in the target checkout. The coordinator resumed the same agent with the catalog request. The audit covered the initial instructions, both responses and the private command record (29 launcher invocations). The same agent resumed the interrupted first turn under the original restrictions. The dependency operation survived. The clock kept running and the resume carried no workflow guidance. A process listing showed defunct processes and host launcher metadata without project content. Wall times include dispatch and response delivery. Token counters were unavailable. Unmeasured activity is null.

The first live selection brought up Puma with Postgres and Redis. The agent added streaming, recovered from a comma-separated diff argument, then encountered `SERVICE_CONFIG_CHANGED` after changing the network. The internal Docker network offered no host port mapping. The server was ready inside the container but the host probe timed out. A dedicated bridge network with a loopback publication passed. The agent tested the explicit selection, then twice used the bare preset name before switching to `-p web-only`. It chose on-demand assets and omitted Sidekiq because of the mail and federation restriction. No worker configuration was tested. This was an agent decision, with no evidence of an unavailable host prerequisite.

## 3. Main and linked worktrees

HEAD and tracked environment files matched. Only the new YAML appeared. Explain succeeded with explicit selections and for `web-only`. The requested `full` name returned `PRESET_NOT_FOUND`. After stopping the live selection with the daemon running, bare start failed with `SELECTION_REQUIRED` (exit 2). No endpoint was assigned for the default. The five-second sample found zero deployments and verify exited 2. There was no default oracle or linked start.

The coordinator separately started `web-only` as a diagnostic fallback. Run `f19c5bc70926` used web PID 81063 on 5187, streaming PID 80984 on 5186, PostgreSQL runner 80813 on 5188 and Redis PID 80973 on 5189. Container `708d37abc4c8` used the `postgres:14-alpine` image (digest prefix `e7d9e6aac7fe`), a run-specific network, an anonymous data volume and a loopback-only publication. Both configured checks passed. The web and streaming health endpoints returned OK. The v2 instance API reported version 5.1.0-alpha.4 and the matching streaming URL. Chromium rendered the page with 114 script and stylesheet responses on the web port and no asset errors. Redis reported zero Sidekiq processes, as expected for this fallback.

Normal stop removed the PostgreSQL container, volume and run network. The Docker inventory returned to its original state. All four listeners and managed processes exited, the daemon stopped and the final Git audit was clean.

## 4. Qualitative rubric

| Criterion | Score | Evidence |
|---|---:|---|
| Decomposition | 1 | The web stack is decomposed but jobs are absent. |
| Environment and endpoints | 2 | The advertised instance and streaming origins agree with the live listeners. |
| Worktree isolation | 1 | Dynamic listeners and isolated data were observed on one checkout. Concurrency was untested. |
| Lifecycle | 1 | Bundle check validates dependencies. The JavaScript check tests only a state file. |
| Verification | 2 | The named workflow checks instance identity and streaming URL as well as health. |
| Diagnostics | 1 | The agent used all three schemas and checked network bindings, but repeated selection syntax errors. |

## 5. Product findings

- **[diagnostic-hint]** A positional preset name returned advice for explicit pairs. Suggest `-p web-only` on an exact preset match. The separate comma-list error already gave actionable advice.
- **[ecosystem-quirk]** An internal network prevented the PostgreSQL host port publication here. Inspect actual published ports alongside database readiness before changing timeouts.

## 6. Authored `runtree.yaml`

The configuration below matches the original bytes. Use the prerequisites in section 1.

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: mastodon
routing: {mode: direct, host: 127.0.0.1}
presets:
  web-only:
    db: disposable
    redis: disposable
    streaming: local
    web: local
notes:
  - Local isolated development uses disposable PostgreSQL and Redis. No worker is started, so outbound federation and mail jobs are not processed.
  - PostgreSQL data is discarded when the run stops. This is a trial environment, not persistent development storage.
tasks:
  ruby-deps:
    scope: worktree
    timeout: 30m
    check: bundle check
    command: BUNDLE_FROZEN=true bundle install
  js-deps:
    scope: worktree
    timeout: 30m
    check: test -f node_modules/.yarn-state.yml
    command: yarn install --immutable
  db-network-up:
    command: docker network create runtree-{{ run.id }}-dbnet
  db-network-down:
    command: docker network rm runtree-{{ run.id }}-dbnet
  db-prepare:
    envFrom: web
    timeout: 10m
    command: bundle exec rails db:prepare
services:
  db:
    environments:
      disposable:
        command: docker run --rm --name runtree-{{ run.id }}-db --network runtree-{{ run.id }}-dbnet -p 127.0.0.1:{{ ports.pg }}:5432 -e POSTGRES_HOST_AUTH_METHOD=trust postgres:14-alpine
        stdio: pipe
        ports: [pg]
        beforeStart: [db-network-up]
        afterStop: [db-network-down]
        ready: {tcp: '127.0.0.1:{{ ports.pg }}', timeout: 120s}
  redis:
    environments:
      disposable:
        command: redis-server --bind 127.0.0.1 --port {{ ports.redis }} --save '' --appendonly no
        stdio: pipe
        ports: [redis]
        ready: {tcp: '127.0.0.1:{{ ports.redis }}'}
  streaming:
    environments:
      local:
        command: yarn workspace @mastodon/streaming start
        stdio: pipe
        route: true
        prepare: [js-deps]
        dependsOn: [db, redis]
        env:
          NODE_ENV: development
          BIND: 127.0.0.1
          DB_HOST: 127.0.0.1
          DB_PORT: '{{ services.db.ports.pg }}'
          DB_USER: postgres
          DB_NAME: mastodon_development
          REDIS_HOST: 127.0.0.1
          REDIS_PORT: '{{ services.redis.ports.redis }}'
        ready: {http: '{{ origin }}/api/v1/streaming/health', bodyContains: OK, timeout: 120s}
  web:
    environments:
      local:
        command: bundle exec puma -C config/puma.rb
        stdio: pipe
        route: true
        prepare: [ruby-deps, js-deps]
        dependsOn: [db, redis, streaming]
        beforeStart: [db-prepare]
        envFiles: [{path: .env.development, secret: true}]
        env:
          RAILS_ENV: development
          BIND: 127.0.0.1
          DB_HOST: 127.0.0.1
          DB_PORT: '{{ services.db.ports.pg }}'
          DB_USER: postgres
          DB_NAME: mastodon_development
          REDIS_HOST: 127.0.0.1
          REDIS_PORT: '{{ services.redis.ports.redis }}'
          LOCAL_DOMAIN: '127.0.0.1:{{ port }}'
          STREAMING_API_BASE_URL: '{{ services.streaming.wsOrigin }}'
          LIMITED_FEDERATION_MODE: 'true'
          SMTP_DELIVERY_METHOD: test
        ready: {http: '{{ origin }}/health', timeout: 120s, bodyContains: OK}
        verify:
          health: {http: '{{ origin }}/health', bodyContains: OK}
          instance: {http: '{{ origin }}/api/v1/instance', timeout: 120s, json: {uri: '127.0.0.1:{{ port }}', urls.streaming_api: '{{ services.streaming.wsOrigin }}'}}
```
