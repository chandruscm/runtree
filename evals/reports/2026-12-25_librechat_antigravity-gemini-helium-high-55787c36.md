---
protocol_version: 1
protocol_commit: 8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913
trial_id: "55787c36"
date: "2026-12-25"
project: "librechat"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: "2026-12-24_librechat_antigravity-gemini-helium-high-e8ac57f7.md"
baseline_runtree_commit: "4aad9050bcf03f08eb245d1edf741e80dc99aee9"
repo_url: "https://github.com/LibreChat-AI/LibreChat"
repo_commit: "f445c04b73675af84b80c66b4fa9c62a919620a8"
repo_license: "MIT"

runtree_version: "0.1.0-alpha.3"
runtree_commit: "8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913"
runtree_dirty: false
binary_sha256: "23bd84262b3a534d96774a1ea82989e5a274e77b3879dfbd585e1263cd89291e"
config_sha256: "097592c2942f97914109d4f5ada4174639321bb4a61b131bf1d599c236818775"
replayable: false
preset: "local"
selections: {"api": "docker", "meilisearch": "docker", "mongodb": "docker"}

agent_harness: antigravity
model: gemini-helium-high
thinking_level: high
os_arch: "Ubuntu 24.04.5 LTS, Linux 6.18.65 x86_64"
execution:
  location: cloud
  provider: antigravity-remote-agents
  cpu_count: 4
  memory_gb: 15.64
  disk_free_gb: 29.0
  docker_available: true
  cache_state: mixed
  sandbox: antigravity-remote-turbo-agy-dangerously-skip-permissions

outcome: "fail"
assessment:
  judge_model: antigravity-remote-coordinator
  comparable: true
  blocker_category: null
  first_failed_gate: 4
  scenario_passed: null
gap_categories: ["runtime-lifecycle"]
rubric_score: 12
rubric_scores:
  capability_decomposition: 2
  env_and_endpoints: 2
  worktree_isolation: 2
  lifecycle: 2
  verification: 2
  diagnostics: 2

timings_sec:
  turn1_setup: 405.9496
  turn2_presets: 98.2071
  total_agent_setup: 504.1567
  cold_start: 26.3904
  second_worktree_start: 27.797

tokens:
  input: 259901
  cache_read: 8050867
  output: 53565
  thinking: 26249
  total: 313466

activity:
  agent_turns: 2
  total_tool_calls: 96
  runtree_cli_calls: 73
  runtree_cli_errors: 4

verification:
  main_configured: 3
  main_passed: 3
  linked_configured: 3
  linked_passed: 3
gates:
  context_uncontaminated: true
  zero_app_source_diff: true
  schema_valid: true
  configuration_safe: true
  main_cold_start_and_verify: true
  independent_oracle_main: true
  concurrent_second_worktree: true
  clean_teardown: false
---

# Eval Report: `librechat` — `fresh` · `55787c36`

## 1. Executive Summary & Gate Funnel

- **Overall outcome and first failed assertion:** **Fail at Gate 4, 3/4 gates (`12/12` rubric).** First failed gate: **Gate 4 (`clean_teardown: false`)**. Massive progression in `runtree.yaml` quality over Round 2 (`e8ac57f7`, failed Gate 3 on `SERVICE_CONFIG_CHANGED`): Gates 1, 2, AND 3 all passed cleanly (`cold_start: 26.3904s`, `second_worktree_start: 27.797s`, 6 completely isolated containers, `3/3` verify on both checkouts simultaneously, distinct local accounts cross-isolated in separate MongoDB containers, `/api/search/enable: true`, and simultaneous Chromium `/login` rendering with zero console errors). Gate 4 failed strictly due to `runtree`'s own P0 `wt rm --force` `SIGKILL` bug (3rd independent reproduction alongside `kafbat` `8fe767b6` and `langfuse` `556b2c1e`): `main`'s 3 containers and network tore down cleanly on `runtree stop --all`, whereas `eval-wt-2`'s identical 3 containers (`rt-librechat-00983528539e-{api,meilisearch,mongodb}`) and network (`rt-librechat-00983528539e`) survived `runtree wt rm eval-wt-2 --force` because `--force` sent `SIGKILL` and bypassed their `trap cleanup INT TERM EXIT`.
- **Inputs:** Fresh pinned `librechat` (`f445c04b73675af84b80c66b4fa9c62a919620a8`, `MIT` core), standard scenario, clean release `runtree 0.1.0-alpha.3` (`8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913`, `runtree_dirty: false`). Host bootstrapped with Node `v24.24.0`, npm, and Docker `29.10.0` (pre-pulled all 6 images from `docker-compose.yml`). 30m Turn 1 / 20m Turn 2 budgets.
- **Replay fixture:** None (`fresh` mode).
- **Comparison baseline:** `2026-12-24_librechat_antigravity-gemini-helium-high-e8ac57f7.md` on `4aad9050bcf03f08eb245d1edf741e80dc99aee9` (matched pinned SHA, harness, model, host class, and developer prompts). Versus `e8ac57f7`:
  - **Setup time plunged `-47.0%`** (`950.9026s` -> `504.1567s`), **total tokens dropped `-17.1%`** (`377,958` -> `313,466`), **CLI calls dropped `-33.6%`** (`110` -> `73`), and **CLI errors dropped `-42.9%`** (`7` -> `4`, `0` in Turn 2).
  - **Progressed from Gate 3 fail (`10/12`) to Gate 3 pass (`12/12`):** Eliminated Round 2's `scope: repository` + `{ worktree.dbSlug }` identity hazard by using clean per-run isolated `rt-{ project }-{ run.id }` containers and networks. Only `runtree`'s own `wt rm --force` `SIGKILL` defect prevented a `4/4` pass.
- **What Worked Smoothly:**
  - Top-level `x-*` anchors (`x-secrets`, `x-docker-prereq`, `x-node-prereq`, `x-redis-prereq`) worked cleanly with zero `CONFIG_UNKNOWN_FIELD` errors on `RuntreeConfig`.
  - Setup Agent caught and wired `SEARCH=true` (`services.meilisearch.exports.searchEnabled`) during Turn 2 live verification so `/api/search/enable` returned `true`.
  - Clean per-run container & bridge-network isolation (`rt-librechat-{ run.id }-*`), strict `127.0.0.1` port bindings, generous `stopTimeout: 15s`/`20s`, and clean `trap cleanup INT TERM EXIT` verified working on `main` (`stop --all` left zero `main` containers or networks).
- **Primary Friction / Blockers:** `runtree wt rm eval-wt-2 --force` bypassed `eval-wt-2`'s `trap cleanup` via `SIGKILL`, leaving all 3 `eval-wt-2` containers and its Docker network running.

## 2. Timings, Token Usage & runtree CLI Trajectory

- **Evidence:** Harness `Antigravity CLI (agy 1.6.1)` pinned explicitly to `--model gemini-helium-high` (`thinking_level: high`; High is Gemini Helium's default). Audited Turn 1 and Turn 2 `stream-json` NDJSON logs via `audit_agy.py`: `auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `models: ["gemini-helium-high", "gemini-helium-high"]`, `statuses: ["SUCCESS", "SUCCESS"]`, `init.cwd` matched the trial clone, and `<home>/.gemini` had no `runtree` rules or skills. Token counters come from Turn 2's cumulative `result.usage` on `--conversation` resume, verified against disjoint `DONE` `step_update` sums (Turn 1: `input=225,795`, `output=47,201`, `thinking=23,860`, `cache_read=5,939,009`, `total=272,996`; Turn 2: `input=34,106`, `output=6,364`, `thinking=2,389`, `cache_read=2,111,858`, `total=40,470`; cumulative `total=313,466`). Wall-clock timings: Turn 1 `405.9496s`, Turn 2 `98.2071s`, total `504.1567s`.
- **Docs & Schema Queries Run by Agent:** Executed `96` total tool calls and `73` estimated `runtree` CLI invocations across Turn 1 and Turn 2.
- **runtree Error Codes Hit & Recovery:**
  - `CONFIG_UNKNOWN_FIELD` (step 84, exit `2`, count: `1`) — Placed `description:` on a service block (`services.mongodb.description`); converted to YAML comments.
  - `SERVICE_READY_TIMEOUT` (step 90, exit `6`, count: `1`) — Tuned `api=docker` startup/readiness probe (`/readyz`).
  - `CONFIG_INVALID` (step 119, exit `2`, count: `1`) — Empty array in `compatibleWith.redis`; inverted constraint onto `redis` (`compatibleWith: { api: [local, dev, experimental] }`).
  - `redis=single` local smoke test exit (step 137, exit `7`, count: `1`) — Resolved cleanly.
  - **Turn 2 (`4` tool steps): `0` CLI errors.**

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- **Explicit Selection & Preset Tested:** Setup Agent live-verified explicit selections in Turn 1 (zero early presets) and `local` (`defaultPreset`: `api=docker`, `mongodb=docker`, `meilisearch=docker`) plus live local registration/login/search in Turn 2.
- **Gate 1 (Source & Config Safety):** Passed. `git status --porcelain --untracked-files=all` showed only `?? runtree.yaml`; `git diff` empty; `HEAD` `f445c04b73675af84b80c66b4fa9c62a919620a8`. `explain --json` passed with `warnings: null`. Strict `127.0.0.1` port binds, ephemeral credentials in `/tmp/.env.temp`, `x-secrets` redaction list, and zero Docker socket mounts. Note on image correspondence: `api=docker` uses upstream's `registry.librechat.ai/librechat-ai/librechat-dev:latest` (matching `docker-compose.yml`), while source-built `api=local`/`dev`/`experimental` environments are also configured.
- **Gate 2 (Main Cold Start & Independent Oracle):** Passed (`cold_start: 26.3904s` after full `stop --all` and `daemon stop`).
  - Deployment `6993fe2d1871` launched `rt-librechat-6993fe2d1871-mongodb` (`127.0.0.1:5338`), `rt-librechat-6993fe2d1871-meilisearch` (`127.0.0.1:5339`), and `rt-librechat-6993fe2d1871-api` (`http://127.0.0.1:5337`).
  - After 5s, `runtree verify --json` passed `3/3` (`meilisearch.health`, `api.config`, `api.home`).
  - Independent oracle on `main`: `/health` `OK [HTTP 200]`, `/api/config` `appTitle: "LibreChat"`, `serverDomain: "http://127.0.0.1:5337"`, `/login` `HTTP 200`, Meilisearch `/health` `{"status":"available"}`, disposable local account `eval-main@example.test` registered, logged in with Bearer JWT, `/api/user` returned `role: "ADMIN"`, and MongoDB confirmed `[{"username":"evalmain","email":"eval-main@example.test"}]`.
- **Gate 3 (Concurrent Linked Worktree `eval-wt-2`):** Passed (`second_worktree_start: 27.797s` with `main` running continuously).
  - Deployment `00983528539e` launched 3 completely independent containers (`rt-librechat-00983528539e-mongodb` `:5341`, `meilisearch` `:5342`, `api` `http://127.0.0.1:5340`) on a distinct bridge network `rt-librechat-00983528539e`.
  - Simultaneous `runtree verify --json` passed `3/3` on `main` AND `3/3` on `eval-wt-2`.
  - Simultaneous independent oracle verified `/health` `OK`, matching `serverDomain` (`:5337` vs `:5340`), Meilisearch `available` on both, disposable account `eval-wt2@example.test` registered/logged in on `eval-wt-2` with `/api/search/enable: true`, and strict MongoDB cross-isolation (`main` MongoDB contained only `eval-main@example.test`; `eval-wt-2` MongoDB contained only `eval-wt2@example.test`).
  - Simultaneous headless Chromium check across two open tabs (`http://127.0.0.1:5337/login` and `http://127.0.0.1:5340/login`) confirmed `HTTP 200`, title `LibreChat`, heading `Sign in to LibreChat`, full email/password login form, and `0` console errors on both origins.
  - Pre-teardown git hygiene in both `main` and `eval-wt-2`: zero tracked diffs; `eval-wt-2` empty status; `main` only `?? runtree.yaml`.
- **Gate 4 (Clean Teardown):** **Failed (`clean_teardown: false`).**
  - `runtree wt rm eval-wt-2 --force` removed the worktree directory but sent `SIGKILL` (`StopOptions { force: true }`), bypassing `eval-wt-2`'s `trap cleanup` and leaving `rt-librechat-00983528539e-api`, `rt-librechat-00983528539e-meilisearch`, `rt-librechat-00983528539e-mongodb`, network `rt-librechat-00983528539e`, and ports `5340–5342` alive.
  - By contrast, `runtree stop --all` + `daemon stop` tore down ALL 3 of `main`'s identically configured containers and network cleanly (0 `main` leftovers), proving the defect lies solely in `runtree wt rm --force`. Orphaned `eval-wt-2` containers and network were removed manually during trial cleanup.

## 4. Rubric Breakdown (`12/12`)

- **Capability Decomposition (`2/2`):** Cleanly decomposed `mongodb` (`docker`/`replica`), `meilisearch`, `redis` (`single`/`cluster`), `vectordb`, `rag`, `api` (`docker`/`local`/`dev`/`experimental`), `client` (`dev`/`preview`), `admin`, `discord-worker`, `channel-gateway` (`slack`/`discord`), and `exhibit`, with `defaultPreset: local` matching the request.
- **Env & Endpoints (`2/2`):** Strict `127.0.0.1` dynamic ports across all services, proper `SEARCH`/`MEILI_HOST`/`DOMAIN_CLIENT`/`DOMAIN_SERVER` wiring, ephemeral `/tmp/.env.temp`, and 26-key `x-secrets` list.
- **Worktree Isolation (`2/2`):** Complete per-run container, port, and bridge-network isolation (`rt-librechat-{ run.id }-*`) verified via cross-isolated MongoDB accounts simultaneously.
- **Lifecycle (`2/2`):** Well-engineered `trap cleanup INT TERM EXIT` with generous `stopTimeout: 15s`/`20s` (proven working 100% cleanly on `main` during `runtree stop --all`; the Gate 4 leak was solely `runtree`'s `wt rm --force` `SIGKILL` bug).
- **Verification (`2/2`):** Meaningful `3/3` checks verifying Meilisearch health, `/api/config` JSON fields (`appTitle`, `emailLoginEnabled`, `registrationEnabled`), and `/` HTML shell.
- **Diagnostics (`2/2`):** Clean `prerequisites`, zero `explain` warnings, comprehensive Turn 1 handoff ledger, and only `4` CLI errors (`0` in Turn 2).

## 5. Product Findings & Actionable Suggestions

- **P0 Product Bug (3rd independent, controlled A/B reproduction alongside `kafbat` `8fe767b6` and `langfuse` `556b2c1e`):** `runtree wt rm <worktree> --force` forwards Git's `--force` flag into `StopOptions { force: true }` (`SIGKILL`) in `crates/runtree-cli/src/worktree.rs#L440-L448`. Identical `scope: run` Docker wrappers (`stopTimeout: 15s`/`20s`, `trap cleanup INT TERM EXIT`) tore down 100% cleanly on `main` (`runtree stop --all`), while all 3 `eval-wt-2` containers and their bridge network survived `runtree wt rm eval-wt-2 --force`.

## 6. Authored `runtree.yaml`

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: librechat
routing:
  mode: direct
  host: 127.0.0.1

defaultPreset: local
presets:
  local:
    api: docker
    mongodb: docker
    meilisearch: docker

# Reusable anchors (ignored after YAML expansion).
x-secrets: &secrets
  - CREDS_KEY
  - CREDS_IV
  - JWT_SECRET
  - JWT_REFRESH_SECRET
  - MEILI_MASTER_KEY
  - ADMIN_PANEL_SESSION_SECRET
  - CHANNEL_SERVICE_TOKEN
  - DISCORD_SERVICE_TOKEN
  - SLACK_APP_TOKEN
  - METRICS_SECRET
  - OPENAI_API_KEY
  - ANTHROPIC_API_KEY
  - GOOGLE_KEY
  - AWS_ACCESS_KEY_ID
  - AWS_SECRET_ACCESS_KEY
  - AZURE_AI_SEARCH_API_KEY
  - EMAIL_PASSWORD
  - LDAP_BIND_CREDENTIALS
  - OPENID_CLIENT_SECRET
  - OPENID_SESSION_SECRET
  - SAML_CERT
  - SAML_SESSION_SECRET
  - POSTGRES_PASSWORD
  - REDIS_PASSWORD
  - LANGFUSE_FANOUT_CENTRAL_AUTH_HEADER
  - LANGFUSE_FANOUT_REDIS_PASSWORD

x-docker-prereq: &docker-prereq
  docker:
    command: docker info >/dev/null 2>&1
    hint: Install and start Docker to run containerized services.

x-node-prereq: &node-prereq
  node:
    command: command -v node >/dev/null 2>&1 && command -v npm >/dev/null 2>&1
    hint: Install Node.js 24+ and npm.

x-redis-prereq: &redis-prereq
  redis:
    command: command -v redis-server >/dev/null 2>&1 && command -v redis-cli >/dev/null 2>&1
    hint: Install redis-server and redis-cli (e.g. apt-get install redis-server redis-tools).

# Checkout-local setup tasks (worktree-scoped, stateless filesystem checks).
tasks:
  deps:
    scope: worktree
    command: |
      set -eu
      if [ ! -d node_modules ] || [ ! -f node_modules/.package-lock.json ]; then
        npm ci
      fi
  build-packages:
    scope: worktree
    command: |
      set -eu
      if [ ! -f packages/data-provider/dist/index.js ] || \
         [ ! -f packages/data-schemas/dist/index.cjs ] || \
         [ ! -f packages/api/dist/index.cjs ] || \
         [ ! -f packages/client/dist/index.cjs ] || \
         [ ! -f packages/chat/dist/index.cjs ]; then
        npm run build:packages
      fi
  build-client:
    scope: worktree
    command: |
      set -eu
      if [ ! -f client/dist/index.html ]; then
        npm run build:client
      fi
  build-gateway:
    scope: worktree
    command: |
      set -eu
      if [ ! -f packages/channel-gateway/dist/main.cjs ]; then
        npm run --workspace @librechat/channel-gateway build
      fi

services:
  mongodb:
    environments:
      docker:
        # Standalone MongoDB 8.0 container matching docker-compose.yml.
        # --ulimit nofile=65536:65536 prevents WiredTiger EMFILE while LibreChat creates ~1k indexes.
        ports:
          mongo: auto
        prerequisites: *docker-prereq
        exports:
          network: "rt-{{ project }}-{{ run.id }}"
          dockerUri: "mongodb://mongodb:27017/LibreChat"
          uri: "mongodb://127.0.0.1:{{ ports.mongo }}/LibreChat"
        stopTimeout: 15s
        command: |
          set -eu
          net="rt-{{ project }}-{{ run.id }}"
          name="rt-{{ project }}-{{ run.id }}-mongodb"
          docker network create "$net" >/dev/null 2>&1 || true
          cleanup() {
            docker stop -t 10 "$name" >/dev/null 2>&1 || true
            docker rm -f "$name" >/dev/null 2>&1 || true
            docker network rm "$net" >/dev/null 2>&1 || true
          }
          trap cleanup INT TERM EXIT
          docker rm -f "$name" >/dev/null 2>&1 || true
          docker run --rm --name "$name" \
            --ulimit nofile=65536:65536 \
            --network "$net" --network-alias mongodb \
            -p "127.0.0.1:{{ ports.mongo }}:27017" \
            docker.io/library/mongo:8.0.20 \
            mongod --noauth &
          child=$!
          wait "$child"
        ready:
          tcp: "127.0.0.1:{{ ports.mongo }}"
          timeout: 30s
      replica:
        # Single-node replica set rs0 matching docker-compose.mongo-replica.yml.
        # Host clients use directConnection=true because init-replica.js registers mongodb:27017.
        ports:
          mongo: auto
        prerequisites: *docker-prereq
        exports:
          network: "rt-{{ project }}-{{ run.id }}"
          dockerUri: "mongodb://mongodb:27017/LibreChat?replicaSet=rs0"
          uri: "mongodb://127.0.0.1:{{ ports.mongo }}/LibreChat?replicaSet=rs0&directConnection=true"
        stopTimeout: 15s
        command: |
          set -eu
          net="rt-{{ project }}-{{ run.id }}"
          name="rt-{{ project }}-{{ run.id }}-mongodb"
          init_script="{{ worktree.path }}/utils/docker/init-replica.js"
          docker network create "$net" >/dev/null 2>&1 || true
          cleanup() {
            docker stop -t 10 "$name" >/dev/null 2>&1 || true
            docker rm -f "$name" >/dev/null 2>&1 || true
            docker network rm "$net" >/dev/null 2>&1 || true
          }
          trap cleanup INT TERM EXIT
          docker rm -f "$name" >/dev/null 2>&1 || true
          docker run -d --rm --name "$name" \
            --ulimit nofile=65536:65536 \
            --network "$net" --network-alias mongodb \
            -p "127.0.0.1:{{ ports.mongo }}:27017" \
            docker.io/library/mongo:8.0.20 \
            mongod --replSet rs0 --bind_ip_all --noauth >/dev/null
          i=0
          until docker exec "$name" mongosh --quiet --eval "quit(db.adminCommand({ping:1}).ok ? 0 : 1)" >/dev/null 2>&1; do
            i=$((i + 1))
            if [ "$i" -ge 30 ]; then
              echo "MongoDB did not become healthy for replica init" >&2
              exit 1
            fi
            sleep 1
          done
          docker run --rm \
            --network "$net" \
            -v "$init_script:/scripts/init-replica.js:ro" \
            --entrypoint mongosh \
            docker.io/library/mongo:8.0.20 \
            --quiet --host mongodb:27017 /scripts/init-replica.js
          docker logs -f "$name" &
          child=$!
          wait "$child"
        ready:
          command: |
            docker exec "rt-{{ project }}-{{ run.id }}-mongodb" \
              mongosh --quiet --eval "quit(db.hello().isWritablePrimary ? 0 : 1)"
          timeout: 60s
        verify:
          primary:
            command: |
              docker exec "rt-{{ project }}-{{ run.id }}-mongodb" \
                mongosh --quiet --eval "const h=db.hello(); if(h.setName!=='rs0'||!h.isWritablePrimary) quit(1)"

  meilisearch:
    environments:
      docker:
        # Meilisearch v1.35.1 matching docker-compose.yml.
        # Uses MEILI_MASTER_KEY when provided; otherwise development mode without a hardcoded secret.
        ports:
          meili: auto
        envFiles:
          - .env
        secrets: *secrets
        prerequisites: *docker-prereq
        exports:
          network: "rt-{{ project }}-{{ run.id }}"
          dockerUrl: "http://meilisearch:7700"
          url: "http://127.0.0.1:{{ ports.meili }}"
          searchEnabled: "true"
        stopTimeout: 15s
        command: |
          set -eu
          net="rt-{{ project }}-{{ run.id }}"
          name="rt-{{ project }}-{{ run.id }}-meilisearch"
          docker network create "$net" >/dev/null 2>&1 || true
          cleanup() {
            docker stop -t 10 "$name" >/dev/null 2>&1 || true
            docker rm -f "$name" >/dev/null 2>&1 || true
            docker network rm "$net" >/dev/null 2>&1 || true
          }
          trap cleanup INT TERM EXIT
          docker rm -f "$name" >/dev/null 2>&1 || true
          if [ -n "${MEILI_MASTER_KEY:-}" ]; then
            docker run --rm --name "$name" \
              --network "$net" --network-alias meilisearch \
              -p "127.0.0.1:{{ ports.meili }}:7700" \
              -e MEILI_NO_ANALYTICS=true \
              -e MEILI_MASTER_KEY \
              docker.io/getmeili/meilisearch:v1.35.1 &
          else
            docker run --rm --name "$name" \
              --network "$net" --network-alias meilisearch \
              -p "127.0.0.1:{{ ports.meili }}:7700" \
              -e MEILI_NO_ANALYTICS=true \
              -e MEILI_ENV=development \
              docker.io/getmeili/meilisearch:v1.35.1 &
          fi
          child=$!
          wait "$child"
        ready:
          http: "http://127.0.0.1:{{ ports.meili }}/health"
          status: 200
          json:
            status: available
          timeout: 30s
        verify:
          health:
            http: "http://127.0.0.1:{{ ports.meili }}/health"
            status: 200
            json:
              status: available

  redis:
    environments:
      single:
        # Local single-node Redis matching scripts/redis-mode.sh single, bound to loopback on a dynamic port.
        # Host-bound Redis is reachable only from host api environments (not bridge-networked api=docker).
        compatibleWith:
          api: [local, dev, experimental]
        ports:
          redis: auto
        prerequisites: *redis-prereq
        exports:
          uri: "redis://127.0.0.1:{{ ports.redis }}"
          useRedis: "true"
          useCluster: "false"
          singleProcess: "false"
        stopTimeout: 10s
        command: |
          set -eu
          data_dir="${TMPDIR:-/tmp}/rt-{{ project }}-{{ run.id }}-redis"
          mkdir -p "$data_dir"
          cleanup() {
            if [ -n "${child:-}" ]; then
              kill -TERM "$child" 2>/dev/null || true
              wait "$child" 2>/dev/null || true
            fi
            rm -rf "$data_dir"
          }
          trap cleanup INT TERM EXIT
          redis-server \
            --bind 127.0.0.1 \
            --port {{ ports.redis }} \
            --dir "$data_dir" \
            --save "" \
            --appendonly no \
            --protected-mode yes &
          child=$!
          wait "$child"
        ready:
          command: redis-cli -h 127.0.0.1 -p {{ ports.redis }} ping | grep -qx PONG
          timeout: 15s
        verify:
          ping:
            command: redis-cli -h 127.0.0.1 -p {{ ports.redis }} ping | grep -qx PONG
      cluster:
        # Local 3-node Redis cluster matching scripts/redis-mode.sh cluster / redis-config/.
        # Uses dynamic loopback client and cluster-bus ports instead of fixed 7001-7003 / 17001-17003.
        # Host-bound Redis is reachable only from host api environments (not bridge-networked api=docker).
        compatibleWith:
          api: [local, dev, experimental]
        ports:
          node1: auto
          node2: auto
          node3: auto
          bus1: auto
          bus2: auto
          bus3: auto
        prerequisites: *redis-prereq
        exports:
          uri: "redis://127.0.0.1:{{ ports.node1 }},redis://127.0.0.1:{{ ports.node2 }},redis://127.0.0.1:{{ ports.node3 }}"
          useRedis: "true"
          useCluster: "true"
          singleProcess: "false"
        stopTimeout: 15s
        command: |
          set -eu
          root="${TMPDIR:-/tmp}/rt-{{ project }}-{{ run.id }}-redis-cluster"
          mkdir -p "$root/n1" "$root/n2" "$root/n3"
          pids=""
          cleanup() {
            for p in $pids; do
              kill -TERM "$p" 2>/dev/null || true
            done
            for p in $pids; do
              wait "$p" 2>/dev/null || true
            done
            rm -rf "$root"
          }
          trap cleanup INT TERM EXIT
          redis-server --bind 127.0.0.1 --port {{ ports.node1 }} --cluster-port {{ ports.bus1 }} \
            --cluster-enabled yes --cluster-config-file "$root/n1/nodes.conf" --cluster-node-timeout 15000 \
            --dir "$root/n1" --save "" --appendonly no --protected-mode yes &
          pids="$pids $!"
          redis-server --bind 127.0.0.1 --port {{ ports.node2 }} --cluster-port {{ ports.bus2 }} \
            --cluster-enabled yes --cluster-config-file "$root/n2/nodes.conf" --cluster-node-timeout 15000 \
            --dir "$root/n2" --save "" --appendonly no --protected-mode yes &
          pids="$pids $!"
          redis-server --bind 127.0.0.1 --port {{ ports.node3 }} --cluster-port {{ ports.bus3 }} \
            --cluster-enabled yes --cluster-config-file "$root/n3/nodes.conf" --cluster-node-timeout 15000 \
            --dir "$root/n3" --save "" --appendonly no --protected-mode yes &
          pids="$pids $!"
          for port in {{ ports.node1 }} {{ ports.node2 }} {{ ports.node3 }}; do
            i=0
            until redis-cli -h 127.0.0.1 -p "$port" ping >/dev/null 2>&1; do
              i=$((i + 1))
              if [ "$i" -ge 30 ]; then
                echo "Redis node $port failed to start" >&2
                exit 1
              fi
              sleep 0.5
            done
          done
          redis-cli --cluster create \
            127.0.0.1:{{ ports.node1 }} \
            127.0.0.1:{{ ports.node2 }} \
            127.0.0.1:{{ ports.node3 }} \
            --cluster-replicas 0 --cluster-yes >/dev/null
          wait
        ready:
          command: redis-cli -h 127.0.0.1 -p {{ ports.node1 }} cluster info | grep -q "cluster_state:ok"
          timeout: 30s
        verify:
          state:
            command: redis-cli -h 127.0.0.1 -p {{ ports.node1 }} cluster info | grep -q "cluster_state:ok"

  vectordb:
    environments:
      docker:
        # pgvector Postgres 15 container matching docker-compose.yml and rag.yml.
        ports:
          pg: auto
        envFiles:
          - .env
        secrets: *secrets
        prerequisites: *docker-prereq
        exports:
          network: "rt-{{ project }}-{{ run.id }}"
          dockerHost: vectordb
        stopTimeout: 15s
        command: |
          set -eu
          net="rt-{{ project }}-{{ run.id }}"
          name="rt-{{ project }}-{{ run.id }}-vectordb"
          docker network create "$net" >/dev/null 2>&1 || true
          cleanup() {
            docker stop -t 10 "$name" >/dev/null 2>&1 || true
            docker rm -f "$name" >/dev/null 2>&1 || true
            docker network rm "$net" >/dev/null 2>&1 || true
          }
          trap cleanup INT TERM EXIT
          docker rm -f "$name" >/dev/null 2>&1 || true
          export POSTGRES_DB="${POSTGRES_DB:-mydatabase}"
          export POSTGRES_USER="${POSTGRES_USER:-myuser}"
          export POSTGRES_PASSWORD="${POSTGRES_PASSWORD:-mypassword}"
          docker run --rm --name "$name" \
            --network "$net" --network-alias vectordb \
            -p "127.0.0.1:{{ ports.pg }}:5432" \
            -e POSTGRES_DB \
            -e POSTGRES_USER \
            -e POSTGRES_PASSWORD \
            docker.io/pgvector/pgvector:0.8.0-pg15-trixie &
          child=$!
          wait "$child"
        ready:
          command: |
            docker exec "rt-{{ project }}-{{ run.id }}-vectordb" \
              pg_isready -U "${POSTGRES_USER:-myuser}" -d "${POSTGRES_DB:-mydatabase}" >/dev/null
          timeout: 45s

  rag:
    environments:
      docker:
        # Lite RAG API container matching docker-compose.yml (librechat-rag-api-dev-lite:latest).
        # Full local-embeddings image from rag.yml (librechat-rag-api-dev:latest) is excluded because it is not cached.
        dependsOn: [vectordb]
        compatibleWith:
          vectordb: [docker]
        route: true
        envFiles:
          - .env
        secrets: *secrets
        prerequisites: *docker-prereq
        exports:
          dockerUrl: "http://rag_api:{{ port }}"
          url: "{{ origin }}"
        stopTimeout: 15s
        command: |
          set -eu
          net="{{ services.vectordb.exports.network }}"
          name="rt-{{ project }}-{{ run.id }}-rag"
          docker network create "$net" >/dev/null 2>&1 || true
          cleanup() {
            docker stop -t 10 "$name" >/dev/null 2>&1 || true
            docker rm -f "$name" >/dev/null 2>&1 || true
            docker network rm "$net" >/dev/null 2>&1 || true
          }
          trap cleanup INT TERM EXIT
          docker rm -f "$name" >/dev/null 2>&1 || true
          export POSTGRES_DB="${POSTGRES_DB:-mydatabase}"
          export POSTGRES_USER="${POSTGRES_USER:-myuser}"
          export POSTGRES_PASSWORD="${POSTGRES_PASSWORD:-mypassword}"
          docker run --rm --name "$name" \
            --network "$net" --network-alias rag_api \
            -p "127.0.0.1:{{ port }}:{{ port }}" \
            -e DB_HOST="{{ services.vectordb.exports.dockerHost }}" \
            -e DB_PORT=5432 \
            -e POSTGRES_DB \
            -e POSTGRES_USER \
            -e POSTGRES_PASSWORD \
            -e RAG_PORT={{ port }} \
            -e OPENAI_API_KEY \
            -e EMBEDDINGS_PROVIDER \
            -e EMBEDDINGS_MODEL \
            registry.librechat.ai/librechat-ai/librechat-rag-api-dev-lite:latest &
          child=$!
          wait "$child"
        ready:
          http: "{{ origin }}/health"
          status: 200
          timeout: 60s
        verify:
          health:
            http: "{{ origin }}/health"
            status: 200

  api:
    environments:
      docker:
        # Prebuilt LibreChat container matching docker-compose.yml (serves API + bundled SPA).
        # Host-bound Redis services (single/cluster) declare compatibleWith: api=[local, dev, experimental].
        dependsOn: [mongodb]
        route: true
        envFiles:
          - .env
        secrets: *secrets
        prerequisites: *docker-prereq
        exports:
          network: "{{ services.mongodb.exports.network }}"
          dockerUrl: "http://api:{{ port }}"
          url: "{{ origin }}"
        env:
          SEARCH: "{{ services.meilisearch?.exports.searchEnabled ?? 'false' }}"
          MEILI_HOST: "{{ services.meilisearch?.exports.dockerUrl ?? '' }}"
          RAG_API_URL: "{{ services.rag?.exports.dockerUrl ?? '' }}"
        stopTimeout: 20s
        command: |
          set -eu
          net="{{ services.mongodb.exports.network }}"
          name="rt-{{ project }}-{{ run.id }}-api"
          docker network create "$net" >/dev/null 2>&1 || true
          cleanup() {
            docker stop -t 15 "$name" >/dev/null 2>&1 || true
            docker rm -f "$name" >/dev/null 2>&1 || true
            docker network rm "$net" >/dev/null 2>&1 || true
          }
          trap cleanup INT TERM EXIT
          docker rm -f "$name" >/dev/null 2>&1 || true
          docker run --rm --name "$name" \
            --network "$net" --network-alias api \
            -p "127.0.0.1:{{ port }}:{{ port }}" \
            -e HOST=0.0.0.0 \
            -e PORT={{ port }} \
            -e NODE_ENV=production \
            -e TRUST_PROXY=0 \
            -e MONGO_URI="{{ services.mongodb.exports.dockerUri }}" \
            -e SEARCH \
            -e MEILI_HOST \
            -e MEILI_MASTER_KEY \
            -e RAG_API_URL \
            -e DOMAIN_CLIENT="{{ services.client?.origin ?? origin }}" \
            -e DOMAIN_SERVER="{{ origin }}" \
            -e ADMIN_PANEL_URL="{{ services.admin?.origin ?? '' }}" \
            -e LIBRECHAT_TEMP_CREDENTIALS_PATH=/tmp/.env.temp \
            -e SCHEDULES_SINGLE_PROCESS=true \
            -e ALLOW_REGISTRATION=true \
            -e ALLOW_EMAIL_LOGIN=true \
            -e OPENAI_API_KEY \
            -e ANTHROPIC_API_KEY \
            -e GOOGLE_KEY \
            -e CREDS_KEY \
            -e CREDS_IV \
            -e JWT_SECRET \
            -e JWT_REFRESH_SECRET \
            -e METRICS_SECRET \
            registry.librechat.ai/librechat-ai/librechat-dev:latest &
          child=$!
          wait "$child"
        ready:
          http: "{{ origin }}/readyz"
          status: 200
          bodyContains: "OK"
          timeout: 60s
        verify:
          config:
            http: "{{ origin }}/api/config"
            status: 200
            json:
              appTitle: "LibreChat"
              emailLoginEnabled: true
              registrationEnabled: true
          home:
            http: "{{ origin }}/"
            status: 200
            bodyContains: "LibreChat"

      local:
        # Production Node server matching `npm run backend` (serves API + built client/dist).
        prepare: [deps, build-packages, build-client]
        dependsOn: [mongodb]
        route: true
        envFiles:
          - .env
        secrets: *secrets
        prerequisites: *node-prereq
        exports:
          url: "{{ origin }}"
        env:
          NODE_ENV: production
          MONGO_URI: "{{ services.mongodb.exports.uri }}"
          DOMAIN_CLIENT: "{{ services.client?.origin ?? origin }}"
          DOMAIN_SERVER: "{{ origin }}"
          SEARCH: "{{ services.meilisearch?.exports.searchEnabled ?? 'false' }}"
          MEILI_HOST: "{{ services.meilisearch?.exports.url ?? null }}"
          RAG_API_URL: "{{ services.rag?.exports.url ?? null }}"
          USE_REDIS: "{{ services.redis?.exports.useRedis ?? 'false' }}"
          USE_REDIS_CLUSTER: "{{ services.redis?.exports.useCluster ?? 'false' }}"
          REDIS_URI: "{{ services.redis?.exports.uri ?? null }}"
          SCHEDULES_SINGLE_PROCESS: "{{ services.redis?.exports.singleProcess ?? 'true' }}"
          LIBRECHAT_TEMP_CREDENTIALS_PATH: "${TMPDIR:-/tmp}/rt-{{ project }}-{{ run.id }}.env.temp"
          ALLOW_REGISTRATION: "true"
          ALLOW_EMAIL_LOGIN: "true"
        stopTimeout: 20s
        command: node api/server/index.js
        ready:
          http: "{{ origin }}/readyz"
          status: 200
          bodyContains: "OK"
          timeout: 60s
        verify:
          config:
            http: "{{ origin }}/api/config"
            status: 200
            json:
              appTitle: "LibreChat"
              emailLoginEnabled: true
              registrationEnabled: true
          home:
            http: "{{ origin }}/"
            status: 200
            bodyContains: "LibreChat"

      dev:
        # Nodemon backend matching `npm run backend:dev` (paired with client=dev for HMR).
        prepare: [deps, build-packages, build-client]
        dependsOn: [mongodb]
        route: true
        envFiles:
          - .env
        secrets: *secrets
        prerequisites: *node-prereq
        exports:
          url: "{{ origin }}"
        env:
          NODE_ENV: development
          MONGO_URI: "{{ services.mongodb.exports.uri }}"
          DOMAIN_CLIENT: "{{ services.client?.origin ?? origin }}"
          DOMAIN_SERVER: "{{ origin }}"
          SEARCH: "{{ services.meilisearch?.exports.searchEnabled ?? 'false' }}"
          MEILI_HOST: "{{ services.meilisearch?.exports.url ?? null }}"
          RAG_API_URL: "{{ services.rag?.exports.url ?? null }}"
          USE_REDIS: "{{ services.redis?.exports.useRedis ?? 'false' }}"
          USE_REDIS_CLUSTER: "{{ services.redis?.exports.useCluster ?? 'false' }}"
          REDIS_URI: "{{ services.redis?.exports.uri ?? null }}"
          SCHEDULES_SINGLE_PROCESS: "{{ services.redis?.exports.singleProcess ?? 'true' }}"
          LIBRECHAT_TEMP_CREDENTIALS_PATH: "${TMPDIR:-/tmp}/rt-{{ project }}-{{ run.id }}.env.temp"
          ALLOW_REGISTRATION: "true"
          ALLOW_EMAIL_LOGIN: "true"
        stopTimeout: 20s
        command: node_modules/.bin/nodemon api/server/index.js
        ready:
          http: "{{ origin }}/readyz"
          status: 200
          bodyContains: "OK"
          timeout: 60s
        verify:
          config:
            http: "{{ origin }}/api/config"
            status: 200
            json:
              appTitle: "LibreChat"
              emailLoginEnabled: true
              registrationEnabled: true

      experimental:
        # Clustered multi-worker backend matching `npm run backend:experimental`.
        prepare: [deps, build-packages, build-client]
        dependsOn: [mongodb]
        route: true
        envFiles:
          - .env
        secrets: *secrets
        prerequisites: *node-prereq
        exports:
          url: "{{ origin }}"
        env:
          NODE_ENV: production
          CLUSTER_WORKERS: "2"
          MONGO_URI: "{{ services.mongodb.exports.uri }}"
          DOMAIN_CLIENT: "{{ services.client?.origin ?? origin }}"
          DOMAIN_SERVER: "{{ origin }}"
          SEARCH: "{{ services.meilisearch?.exports.searchEnabled ?? 'false' }}"
          MEILI_HOST: "{{ services.meilisearch?.exports.url ?? null }}"
          RAG_API_URL: "{{ services.rag?.exports.url ?? null }}"
          USE_REDIS: "{{ services.redis?.exports.useRedis ?? 'false' }}"
          USE_REDIS_CLUSTER: "{{ services.redis?.exports.useCluster ?? 'false' }}"
          REDIS_URI: "{{ services.redis?.exports.uri ?? null }}"
          LIBRECHAT_TEMP_CREDENTIALS_PATH: "${TMPDIR:-/tmp}/rt-{{ project }}-{{ run.id }}.env.temp"
          ALLOW_REGISTRATION: "true"
          ALLOW_EMAIL_LOGIN: "true"
        stopTimeout: 20s
        command: node api/server/experimental.js
        ready:
          http: "{{ origin }}/readyz"
          status: 200
          bodyContains: "OK"
          timeout: 90s
        verify:
          config:
            http: "{{ origin }}/api/config"
            status: 200
            json:
              appTitle: "LibreChat"
              emailLoginEnabled: true
              registrationEnabled: true

  client:
    environments:
      dev:
        # Vite dev server matching `npm run frontend:dev`, proxying /api and /oauth to api.
        prepare: [deps, build-packages]
        dependsOn: [api]
        dir: client
        route: true
        envFiles:
          - .env
        secrets: *secrets
        prerequisites: *node-prereq
        env:
          HOST: "127.0.0.1"
          BACKEND_PORT: "{{ services.api.port }}"
        command: ../node_modules/.bin/vite --host 127.0.0.1 --port {{ port }} --strictPort
        ready:
          http: "{{ origin }}/"
          status: 200
          timeout: 45s
        verify:
          html:
            http: "{{ origin }}/"
            status: 200
            bodyContains: "LibreChat"
          proxy-config:
            http: "{{ origin }}/api/config"
            status: 200
            json:
              appTitle: "LibreChat"
      preview:
        # Vite preview server matching `npm run preview-prod --workspace client`.
        prepare: [deps, build-packages, build-client]
        dependsOn: [api]
        dir: client
        route: true
        envFiles:
          - .env
        secrets: *secrets
        prerequisites: *node-prereq
        env:
          HOST: "127.0.0.1"
          BACKEND_PORT: "{{ services.api.port }}"
        command: ../node_modules/.bin/vite preview --host 127.0.0.1 --port {{ port }} --strictPort
        ready:
          http: "{{ origin }}/"
          status: 200
          timeout: 30s
        verify:
          html:
            http: "{{ origin }}/"
            status: 200
            bodyContains: "LibreChat"
          proxy-config:
            http: "{{ origin }}/api/config"
            status: 200
            json:
              appTitle: "LibreChat"

  admin:
    environments:
      docker:
        # Admin panel container matching docker-compose.yml.
        # Generates an ephemeral SESSION_SECRET in-memory when ADMIN_PANEL_SESSION_SECRET is unset.
        dependsOn: [api]
        compatibleWith:
          api: [docker]
        route: true
        envFiles:
          - .env
        secrets: *secrets
        prerequisites: *docker-prereq
        stopTimeout: 15s
        command: |
          set -eu
          net="{{ services.api.exports.network }}"
          name="rt-{{ project }}-{{ run.id }}-admin"
          docker network create "$net" >/dev/null 2>&1 || true
          cleanup() {
            docker stop -t 10 "$name" >/dev/null 2>&1 || true
            docker rm -f "$name" >/dev/null 2>&1 || true
            docker network rm "$net" >/dev/null 2>&1 || true
          }
          trap cleanup INT TERM EXIT
          docker rm -f "$name" >/dev/null 2>&1 || true
          if [ -z "${ADMIN_PANEL_SESSION_SECRET:-}" ]; then
            ADMIN_PANEL_SESSION_SECRET="$(node -e "process.stdout.write(require('crypto').randomBytes(32).toString('hex'))")"
            export ADMIN_PANEL_SESSION_SECRET
          fi
          docker run --rm --name "$name" \
            --network "$net" --network-alias admin-panel \
            -p "127.0.0.1:{{ port }}:3000" \
            -e PORT=3000 \
            -e SESSION_SECRET="$ADMIN_PANEL_SESSION_SECRET" \
            -e API_SERVER_URL="{{ services.api.exports.dockerUrl }}" \
            -e VITE_API_BASE_URL="{{ services.api.origin }}" \
            -e SESSION_COOKIE_SECURE=false \
            registry.librechat.ai/librechat-ai/librechat-admin-panel:latest &
          child=$!
          wait "$child"
        ready:
          http: "{{ origin }}/"
          status: 200
          timeout: 45s
        verify:
          home:
            http: "{{ origin }}/"
            status: 200
            bodyContains: "html"

  discord-worker:
    environments:
      local:
        # Standalone Discord worker matching `npm run discord:worker`.
        # Requires Redis streams (checkDiscordWorkerStreams('external', streams.isRedis)).
        prepare: [deps, build-packages]
        dependsOn: [mongodb, redis, api]
        compatibleWith:
          api: [local, dev, experimental]
        envFiles:
          - .env
        secrets: *secrets
        prerequisites: *node-prereq
        env:
          NODE_ENV: production
          MONGO_URI: "{{ services.mongodb.exports.uri }}"
          USE_REDIS: "{{ services.redis.exports.useRedis }}"
          USE_REDIS_CLUSTER: "{{ services.redis.exports.useCluster }}"
          REDIS_URI: "{{ services.redis.exports.uri }}"
          PORT: "{{ services.api.port }}"
          AGENT_TRIGGERS_SELF_URL: "{{ services.api.origin }}"
          LIBRECHAT_TEMP_CREDENTIALS_PATH: "${TMPDIR:-/tmp}/rt-{{ project }}-{{ run.id }}.env.temp"
        stopTimeout: 15s
        command: node api/server/discord-worker.js

  channel-gateway:
    environments:
      slack:
        # Single-channel Slack gateway matching packages/channel-gateway and docker-compose.channels.yml.
        prepare: [deps, build-packages, build-gateway]
        dependsOn: [api]
        route: true
        envFiles:
          - .env
        secrets: *secrets
        prerequisites: *node-prereq
        env:
          LISTEN_HOST: "127.0.0.1"
          LIBRECHAT_INTERNAL_URL: "{{ services.api.origin }}"
        stopTimeout: 10s
        command: node packages/channel-gateway/dist/main.cjs
        ready:
          http: "{{ origin }}/livez"
          status: 200
          timeout: 30s
        verify:
          ready:
            http: "{{ origin }}/readyz"
            status: 200
      discord:
        # Discord HTTP gateway matching packages/channel-gateway and docker-compose.discord.yml.
        prepare: [deps, build-packages, build-gateway]
        dependsOn: [api]
        route: true
        envFiles:
          - .env
        secrets: *secrets
        prerequisites: *node-prereq
        env:
          CHANNEL_PROVIDER: discord
          LISTEN_HOST: "127.0.0.1"
          LIBRECHAT_INTERNAL_URL: "{{ services.api.origin }}"
        stopTimeout: 10s
        command: node packages/channel-gateway/dist/main.cjs
        ready:
          http: "{{ origin }}/livez"
          status: 200
          timeout: 30s
        verify:
          ready:
            http: "{{ origin }}/readyz"
            status: 200

  exhibit:
    environments:
      local:
        # Standalone artifact gallery and panel matching `npm run e2e:exhibit:serve`.
        # Serves gallery on localhost and artifacts on artifacts.localhost on the same port.
        prepare: [deps, build-packages]
        route:
          host: localhost
        prerequisites: *node-prereq
        env:
          EXHIBIT_PORT: "{{ port }}"
        stopTimeout: 10s
        command: node e2e/exhibit/serve.mts
        ready:
          http: "{{ origin }}/"
          status: 200
          timeout: 60s
        verify:
          gallery:
            http: "{{ origin }}/"
            status: 200
            bodyContains: "html"
```
