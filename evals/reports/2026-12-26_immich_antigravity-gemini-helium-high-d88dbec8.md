---
protocol_version: 1
protocol_commit: 4256e917cce4ea0ba4825e046414f85259039c70
trial_id: "d88dbec8"
date: "2026-12-26"
project: "immich"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: "2026-12-25_immich_antigravity-gemini-helium-high-9d87782e.md"
baseline_runtree_commit: "8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913"
repo_url: "https://github.com/immich-app/immich"
repo_commit: "5b14411764a781db201da9f6ae9752f7809ae50e"
repo_license: "AGPL-3.0-only"

runtree_version: "0.2.0"
runtree_commit: "4256e917cce4ea0ba4825e046414f85259039c70"
runtree_dirty: false
binary_sha256: "faae910abcdcc1b62faae109afccf606d5459d0f055020334a87294be73f9225"
config_sha256: "f5729536f59353313412efcb74fccbfc35db914b72ce0063256438dc9ac5e33a"
replayable: false
preset: "dev"
selections: {"database": "docker", "ml": "docker", "redis": "docker", "server": "local", "web": "local"}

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

outcome: "fail"
assessment:
  judge_model: antigravity-remote-coordinator
  comparable: true
  blocker_category: null
  first_failed_gate: 2
  scenario_passed: null
gap_categories: ["lifecycle", "env"]
rubric_score: 7
rubric_scores:
  capability_decomposition: 1
  env_and_endpoints: 2
  worktree_isolation: 2
  lifecycle: 0
  verification: 1
  diagnostics: 1

timings_sec:
  turn1_setup: 850.6412
  turn2_presets: 18.3085
  total_agent_setup: 868.9497
  cold_start: null
  second_worktree_start: null

tokens:
  input: 237373
  cache_read: 7327986
  output: 44923
  thinking: 25990
  total: 282296

activity:
  agent_turns: 2
  total_tool_calls: 112
  runtree_cli_calls: 80
  runtree_cli_errors: 6

verification:
  main_configured: null
  main_passed: null
  linked_configured: null
  linked_passed: null
gates:
  context_uncontaminated: true
  zero_app_source_diff: true
  schema_valid: true
  configuration_safe: true
  main_cold_start_and_verify: false
  independent_oracle_main: false
  concurrent_second_worktree: null
  clean_teardown: true
---

## 1. Trial Context & Host Baseline

- **Project:** Immich (`https://github.com/immich-app/immich` @ `5b14411764a781db201da9f6ae9752f7809ae50e`, AGPL-3.0-only, Tier 4)
- **Baseline:** Round 3 [`9d87782e`](2026-12-25_immich_antigravity-gemini-helium-high-9d87782e.md) (`8e6f94a`)
- **Host:** Ubuntu 24.04.5 LTS (`x86_64`), 4 vCPUs, 15.64 GiB RAM, 36 GiB free disk, Docker `29.10.0`, Compose `v5.8.0`
- **Phase 0 Bootstrap (untimed):** Node `24.24.0`, `pnpm 12.26.0`, Python `3.12.16`, `uv 0.13.9`; pre-pulled `ghcr.io/immich-app/postgres:19-vectorchord1.5.0`, `valkey/valkey:9`, and `ghcr.io/immich-app/immich-machine-learning:release`.

## 2. Setup Agent Execution & Audit

- **Harness / Model:** Antigravity CLI (`agy 1.6.1`), `gemini-helium-high` (`thinking_level: high`).
- **Turn 1 (`850.64s`):** Authored `runtree.yaml` with `database`, `redis`, `ml`, `server` (`local`/`demo`), `web`, and `docs`. Identified that Ubuntu 24.04 `libvips 8.15.1` lacks `vips_unlimited_set` required by Immich's native addon and noted untrusted `mise.toml`, but did not add a containerized `server=docker` environment.
- **Turn 2 (`18.31s`):** Added `defaultPreset: dev` and `no-ml` using `server: local` without live-verifying either preset (relying on dry-run and earlier component checks).
- **Audit (`audit_agy.py`):** Passed cleanly (`auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `0` violations). Cumulative `--conversation` token accounting: `282,296` total tokens (`237,373` input, `44,923` output, `25,990` thinking, `7,327,986` cache_read), `112` tool calls, `80` runtree CLI calls, `6` CLI errors.
- **Organic `v0.2.0` Adoption:** Used `{{ worktree.dataDir }}` (`server-dirs` for `library` and `build`) and `prepare` tasks.

## 3. Verification Gates (Gates 1–4)

- **Gate 1 (Source & Config Safety — PASS):** `git status --porcelain` showed only `?? runtree.yaml`; `git diff` empty; `explain --json` and `explain -p no-ml --json` valid; `config_sha256` `f5729536f59353313412efcb74fccbfc35db914b72ce0063256438dc9ac5e33a`.
- **Gate 2 (Main Cold Start & Independent Oracle — FAIL):** `runtree start --compact --json` exited `6` (`SERVICE_READY_TIMEOUT`) after `187.92s` on `server`: because `server` ran in a PTY (`stdio: pty` default) and invoked `mise` shims inside a directory with an untrusted `mise.toml`, `mise` blocked waiting for interactive trust confirmation (`mise config files in /tmp/eval-work/d88dbec8/immich are not trusted. Trust them?`). Even with `mise.toml` trusted, `server=local` cannot compile/run against Ubuntu 24.04 `libvips 8.15.1` (`vips_unlimited_set` missing), and the Setup Agent did not model a containerized `server` fallback in `dev`/`no-ml`.
- **Gate 3 (Concurrent Linked Worktree — Skipped):** Not run after Gate 2 failure.
- **Gate 4 (Clean Teardown — PASS):** `runtree`'s automatic rollback cleanly tore down all 3 started Docker containers (`database`, `redis`, `ml`) on `SERVICE_READY_TIMEOUT` and surfaced the exact `mise` prompt in `error.details.recentLogs` alongside the `RollbackArchive` hint. `stop --all` and `daemon stop` left zero surviving containers or PIDs.

## 4. Non-Gating `v0.2.0` `runtree ci` Smoke Probe

- Skipped because Gate 2 `dev` startup failed.

## 5. Product Findings & Gaps

1. **Interactive PTY prompt hang (`lifecycle`):** Default `stdio: pty` caused `mise` to emit an interactive trust prompt on `server=local` and block until the 180s readiness timeout, instead of failing fast in non-interactive `pipe` mode. (`runtree`'s rollback + `recentLogs` capture worked excellently, immediately surfacing the exact prompt and leaving zero orphan containers.)
2. **Setup Agent omitted containerized `server` fallback (`env`):** Despite discovering `libvips 8.15.1` incompatibility during Turn 1, the Setup Agent left `dev` and `no-ml` pointing at `server=local` rather than adding a containerized `server` environment.

### Rubric Justification (7/12)
- **Capability decomposition (1/2):** Modeled all core services and `dev`/`no-ml` presets, but omitted a working containerized `server` environment.
- **Env & endpoints (2/2):** Clean dynamic ports and `IMMICH_CONFIG_MACHINE_LEARNING_ENABLED` toggling between `dev` and `no-ml`.
- **Worktree isolation (2/2):** Per-worktree `{{ worktree.dataDir }}` library/build directories and worktree-scoped Docker services.
- **Lifecycle (0/2):** `dev` preset hung 180s on interactive `mise` prompt and failed to start live.
- **Verification (1/2):** Well-structured `ping`/`discovery`/`version` checks defined, but never verified live on `dev`/`no-ml`.
- **Diagnostics (1/2):** Clear hints (`mise-trust`, `libvips-unlimited`), though `mise-trust` was marked non-blocking while still hanging `server`.

## 6. Authored `runtree.yaml`

Verbatim secret-free `runtree.yaml` authored by the Setup Agent (SHA-256 verified against `config_sha256`). Kept `replayable: false` because Gate 2 failed (`server=local` hung on an interactive `mise` trust prompt and lacked a containerized server fallback for host `libvips 8.15.1`).

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: immich
routing:
  mode: direct
  host: 127.0.0.1
defaultPreset: dev
presets:
  dev:
    database: docker
    redis: docker
    ml: docker
    server: local
    web: local
  no-ml:
    database: docker
    redis: docker
    ml: disabled
    server: local
    web: local

x-pnpm-prereqs: &pnpm_prereqs
  pnpm:
    command: command -v pnpm
    hint: Install mise and run `mise trust && mise install` from the repository root, or install pnpm 12.x.
  mise-trust:
    required: false
    command: "! command -v mise >/dev/null 2>&1 || ! mise trust --show 2>/dev/null | grep -q untrusted"
    hint: Run `mise trust` from the repository root so mise shims (node/pnpm/nasm) do not prompt or fail.

x-docker-prereq: &docker_prereq
  docker:
    command: docker info >/dev/null 2>&1
    hint: Start Docker so the local container service can run.

x-server-verify: &server_verify
  ping:
    http: "{{ origin }}/api/server/ping"
    status: 200
    json:
      res: pong
  discovery:
    http: "{{ origin }}/.well-known/immich"
    status: 200
    json:
      api.endpoint: /api
  version:
    http: "{{ origin }}/api/server/version"
    status: 200
    json:
      major: { $exists: true }
      minor: { $exists: true }

x-web-verify: &web_verify
  html:
    http: "{{ origin }}/"
    status: 200
    timeout: 60s
    bodyContains: immich-ui-theme
  proxyPing:
    http: "{{ origin }}/api/server/ping"
    status: 200
    timeout: 30s
    json:
      res: pong
  proxyDiscovery:
    http: "{{ origin }}/.well-known/immich"
    status: 200
    timeout: 30s
    json:
      api.endpoint: /api

tasks:
  web-deps:
    scope: worktree
    timeout: 10m
    check: test -d web/node_modules && test -f packages/sdk/build/index.js
    command: |
      set -eu
      pnpm install --filter immich-web --filter @immich/sdk --frozen-lockfile
      pnpm --filter @immich/sdk build
  web-build:
    scope: worktree
    timeout: 10m
    check: test -f web/build/index.html
    command: |
      set -eu
      pnpm --filter immich-web build
  server-deps:
    scope: worktree
    timeout: 15m
    check: test -d server/node_modules && test -f packages/plugin-sdk/dist/index.js && test -f native/crates/native_core_node/dist/index.js
    command: |
      set -eu
      pnpm install --filter @immich/sdk --filter @immich/plugin-sdk --filter @immich/native-core --filter immich --frozen-lockfile
      pnpm --filter @immich/sdk build
      pnpm --filter @immich/plugin-sdk build
      pnpm --filter @immich/native-core build
  docs-deps:
    scope: worktree
    timeout: 10m
    check: test -d docs/node_modules
    command: pnpm install --filter documentation --frozen-lockfile
  server-dirs:
    scope: worktree
    command: mkdir -p "{{ worktree.dataDir }}/library" "{{ worktree.dataDir }}/build"

services:
  database:
    environments:
      docker:
        scope: worktree
        ports: [pg]
        envFiles:
          - { path: docker/.env, required: false, secret: true }
        secrets: [DB_PASSWORD]
        env:
          DB_USERNAME: "${DB_USERNAME:-postgres}"
          DB_PASSWORD: "${DB_PASSWORD:-postgres}"
          DB_DATABASE_NAME: "${DB_DATABASE_NAME:-immich}"
        exports:
          host: 127.0.0.1
          port: "{{ ports.pg }}"
          username: "${DB_USERNAME:-postgres}"
          database: "${DB_DATABASE_NAME:-immich}"
        command: |
          set -eu
          NAME="immich-pg-{{ worktree.slug }}"
          cleanup() {
            docker stop -t 5 "$NAME" >/dev/null 2>&1 || true
            docker rm -f "$NAME" >/dev/null 2>&1 || true
          }
          trap 'cleanup; exit 0' INT TERM
          cleanup
          mkdir -p "{{ worktree.dataDir }}/postgres"
          docker run --rm --name "$NAME" \
            --shm-size 128m \
            -p "127.0.0.1:{{ ports.pg }}:5432" \
            -v "{{ worktree.dataDir }}/postgres:/var/lib/postgresql/19/docker" \
            -e "POSTGRES_USER=${DB_USERNAME}" \
            -e "POSTGRES_PASSWORD=${DB_PASSWORD}" \
            -e "POSTGRES_DB=${DB_DATABASE_NAME}" \
            -e "POSTGRES_INITDB_ARGS=--data-checksums" \
            -e "IGNORE_DATABASE_FSTYPE=true" \
            ghcr.io/immich-app/postgres:19-vectorchord1.5.0-upgrade \
            -c fsync=off -c shared_preload_libraries=vchord.so &
          PID=$!
          wait "$PID"
        prerequisites: *docker_prereq
        ready:
          timeout: 90s
          command: docker exec "immich-pg-{{ worktree.slug }}" pg_isready -U "${DB_USERNAME}" -d "${DB_DATABASE_NAME}"
        verify:
          ready:
            command: docker exec "immich-pg-{{ worktree.slug }}" pg_isready -U "${DB_USERNAME}" -d "${DB_DATABASE_NAME}"

  redis:
    environments:
      docker:
        scope: worktree
        ports: [redis]
        exports:
          host: 127.0.0.1
          port: "{{ ports.redis }}"
        command: |
          set -eu
          NAME="immich-redis-{{ worktree.slug }}"
          cleanup() {
            docker stop -t 5 "$NAME" >/dev/null 2>&1 || true
            docker rm -f "$NAME" >/dev/null 2>&1 || true
          }
          trap 'cleanup; exit 0' INT TERM
          cleanup
          docker run --rm --name "$NAME" \
            -p "127.0.0.1:{{ ports.redis }}:6379" \
            ghcr.io/valkey-io/valkey@sha256:1789cb9924bde095461d6d1f4543deefa5929aaff7808a86f4b8f0f275a60b91 &
          PID=$!
          wait "$PID"
        prerequisites: *docker_prereq
        ready:
          tcp: "127.0.0.1:{{ ports.redis }}"
          timeout: 30s
        verify:
          ping:
            command: docker exec "immich-redis-{{ worktree.slug }}" valkey-cli ping | grep -q PONG

  ml:
    environments:
      docker:
        scope: worktree
        route:
          host: 127.0.0.1
        exports:
          enabled: "true"
          urls:
            - "{{ origin }}"
        command: |
          set -eu
          NAME="immich-ml-{{ worktree.slug }}"
          cleanup() {
            docker stop -t 5 "$NAME" >/dev/null 2>&1 || true
            docker rm -f "$NAME" >/dev/null 2>&1 || true
          }
          trap 'cleanup; exit 0' INT TERM
          cleanup
          mkdir -p "{{ worktree.dataDir }}/ml-cache"
          docker run --rm --name "$NAME" \
            -p "127.0.0.1:{{ port }}:3003" \
            -v "{{ worktree.dataDir }}/ml-cache:/cache" \
            -e "IMMICH_HOST=0.0.0.0" \
            -e "IMMICH_PORT=3003" \
            ghcr.io/immich-app/immich-machine-learning:release &
          PID=$!
          wait "$PID"
        prerequisites: *docker_prereq
        ready:
          http: "{{ origin }}/ping"
          timeout: 90s
        verify:
          ping:
            http: "{{ origin }}/ping"
            status: 200
            bodyContains: pong
          root:
            http: "{{ origin }}/"
            status: 200
            json:
              message: Immich ML
      disabled:
        exports:
          enabled: "false"
          urls: []

  server:
    environments:
      demo:
        url: https://demo.immich.app
        verify: *server_verify
      local:
        dir: server
        command: pnpm exec nest start --watch
        route:
          host: 127.0.0.1
          portVar: IMMICH_PORT
          hostVar: IMMICH_HOST
        dependsOn: [database, redis]
        prepare: [server-deps]
        beforeStart: [server-dirs]
        envFiles:
          - { path: docker/.env, required: false, secret: true }
        secrets: [DB_PASSWORD, REDIS_PASSWORD]
        env:
          IMMICH_ENV: development
          DB_HOSTNAME: "{{ services.database.exports.host }}"
          DB_PORT: "{{ services.database.exports.port }}"
          DB_USERNAME: "${DB_USERNAME:-postgres}"
          DB_PASSWORD: "${DB_PASSWORD:-postgres}"
          DB_DATABASE_NAME: "${DB_DATABASE_NAME:-immich}"
          REDIS_HOSTNAME: "{{ services.redis.exports.host }}"
          REDIS_PORT: "{{ services.redis.exports.port }}"
          IMMICH_CONFIG_MACHINE_LEARNING_ENABLED: "{{ services.ml.exports.enabled }}"
          IMMICH_CONFIG_MACHINE_LEARNING_URLS: "{{ services.ml.exports.urls }}"
          IMMICH_MEDIA_LOCATION: "{{ worktree.dataDir }}/library"
          IMMICH_BUILD_DATA: "{{ worktree.dataDir }}/build"
          IMMICH_IGNORE_MOUNT_CHECK_ERRORS: "true"
        prerequisites:
          <<: *pnpm_prereqs
          libvips-unlimited:
            command: test "$(uname -s)" != "Linux" || python3 -c "import ctypes; ctypes.CDLL('libvips.so.42').vips_unlimited_set" >/dev/null 2>&1
            hint: Install a newer libvips exporting vips_unlimited_set (required by native/crates/native_core/src/vips.rs) or run the server inside server/Dockerfile.dev.
        ready:
          http: "{{ origin }}/api/server/ping"
          timeout: 180s
        verify: *server_verify

  web:
    environments:
      local:
        dir: web
        command: pnpm exec vite dev --host 127.0.0.1 --port {{ port }}
        route:
          host: 127.0.0.1
        prepare: [web-deps]
        env:
          IMMICH_SERVER_URL: "{{ services.server.origin }}"
        prerequisites: *pnpm_prereqs
        ready:
          http: "{{ origin }}/"
          timeout: 60s
        verify: *web_verify
      preview:
        dir: web
        command: pnpm exec vite preview --host 127.0.0.1 --port {{ port }}
        route:
          host: 127.0.0.1
        prepare: [web-deps, web-build]
        env:
          IMMICH_SERVER_URL: "{{ services.server.origin }}"
        prerequisites: *pnpm_prereqs
        ready:
          http: "{{ origin }}/"
          timeout: 60s
        verify: *web_verify

  docs:
    environments:
      local:
        dir: docs
        command: pnpm exec docusaurus start --host 127.0.0.1 --port {{ port }} --no-open
        route:
          host: 127.0.0.1
        prepare: [docs-deps]
        prerequisites: *pnpm_prereqs
        ready:
          http: "{{ origin }}/"
          timeout: 120s
        verify:
          home:
            http: "{{ origin }}/"
            status: 200
            timeout: 60s
            bodyContains: Immich
```
