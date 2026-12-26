---
protocol_version: 1
protocol_commit: 4256e917cce4ea0ba4825e046414f85259039c70
trial_id: "449f591f"
date: "2026-12-26"
project: "plausible"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: "2026-12-25_plausible_antigravity-gemini-helium-high-b92a1a94.md"
baseline_runtree_commit: "8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913"
repo_url: "https://github.com/plausible/analytics"
repo_commit: "5b515a28f137fd97d8dc7b3f3501f80e95645082"
repo_license: "AGPL-3.0-only"

runtree_version: "0.2.0"
runtree_commit: "4256e917cce4ea0ba4825e046414f85259039c70"
runtree_dirty: false
binary_sha256: "faae910abcdcc1b62faae109afccf606d5459d0f055020334a87294be73f9225"
config_sha256: "40197edc2d50f18d050a8a16a461d98b5436fab43735c7994efba2bef317287d"
replayable: false
preset: "local"
selections: {"clickhouse": "local", "plausible": "ee", "postgres": "local"}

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
gap_categories: ["observability"]
rubric_score: 12
rubric_scores:
  capability_decomposition: 2
  env_and_endpoints: 2
  worktree_isolation: 2
  lifecycle: 2
  verification: 2
  diagnostics: 2

timings_sec:
  turn1_setup: 1556.2268
  turn2_presets: 59.3908
  total_agent_setup: 1615.6176
  cold_start: 19.5035
  second_worktree_start: 485.4971

tokens:
  input: 249019
  cache_read: 7925322
  output: 51289
  thinking: 28034
  total: 300308

activity:
  agent_turns: 2
  total_tool_calls: 107
  runtree_cli_calls: 45
  runtree_cli_errors: 5

verification:
  main_configured: 5
  main_passed: 5
  linked_configured: 5
  linked_passed: 5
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

## 1. Trial Context & Host Baseline

- **Project:** Plausible Analytics (`https://github.com/plausible/analytics` @ `5b515a28f137fd97d8dc7b3f3501f80e95645082`, AGPL-3.0-only, Tier 3)
- **Baseline:** Round 3 [`b92a1a94`](2026-12-25_plausible_antigravity-gemini-helium-high-b92a1a94.md) (`8e6f94a`)
- **Host:** Ubuntu 24.04.5 LTS (`x86_64`), 4 vCPUs, 15.64 GiB RAM, 37 GiB free disk, Docker `29.10.0`, Compose `v5.8.0`
- **Phase 0 Bootstrap (untimed):** Erlang OTP `28`, Elixir `1.20.5`, Node `24.24.0`, Hex/Rebar; pre-pulled Postgres and ClickHouse images.

## 2. Setup Agent Execution & Audit

- **Harness / Model:** Antigravity CLI (`agy 1.6.1`), `gemini-helium-high` (`thinking_level: high`).
- **Turn 1 (`1556.23s`):** Authored full `runtree.yaml` modeling `plausible` (`ee`/`ce`), `postgres`, `clickhouse`, `tracker`, plus optional `minio` and `browserless`, compiled Elixir + Rust NIFs + tracker/assets, live-verified, cleaned active runs (`docker ps -a` empty), and deferred presets.
- **Turn 2 (`59.39s`):** Added `defaultPreset: local` (`clickhouse=local`, `plausible=ee`, `postgres=local`), live-verified `5/5` including LiveView WebSocket upgrade (`101 Switching Protocols` for matching origin, `403` for cross-origin).
- **Audit (`audit_agy.py`):** Passed cleanly (`auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `0` violations). Cumulative `--conversation` token accounting: `300,308` total tokens (`249,019` input, `51,289` output, `28,034` thinking, `7,925,322` cache_read), `107` tool calls, `45` runtree CLI calls, `5` CLI errors.
- **Organic `v0.2.0` Adoption:** Used `{{ run.dir }}` and `prepare` tasks.

## 3. Verification Gates (Gates 1–4)

- **Gate 1 (Source & Config Safety — PASS):** `git status --porcelain` showed only `?? runtree.yaml`; `git diff` empty; `explain --json` valid; `config_sha256` `40197edc2d50f18d050a8a16a461d98b5436fab43735c7994efba2bef317287d`.
- **Gate 2 (Main Cold Start & Independent Oracle — PASS):** After `stop --all` and `daemon stop`, cold start succeeded in `19.50s` (run `094282248b53`: `plausible` `http://127.0.0.1:4408`, `clickhouse` `4409`/`4410`, `postgres` `4411`). `verify --json` passed `5/5` (`liveview-ws`, `login-page`, `readiness`, `register-liveview`, `system-info`). Independent oracle confirmed `/api/system/health/ready` HTTP 200 (`{"sessions":"ok","postgres":"ok","clickhouse":"ok","sites_cache":"ok"}`), `/register` HTTP 200, and `/login` HTTP 200.
- **Gate 3 (Concurrent Linked Worktree — PASS):** `wt new eval-wt-2` + `start -w eval-wt-2` succeeded in `485.50s` (run `8f10c61f6b88`: reused shared `scope: repository` `postgres` and `clickhouse` containers; started `plausible` at `http://127.0.0.1:4412`). Both runs passed `5/5` verify checks and `/api/system/health/ready` simultaneously. Database inspection confirmed isolated Postgres databases (`plausible_main_dev` and `plausible_eval_wt_2_dev`) and isolated ClickHouse databases (`plausible_main_events_db` and `plausible_eval_wt_2_events_db`). Simultaneous browser verification (`browser` subagent `Model: flash`) loaded `/register` on both `127.0.0.1:4408` and `127.0.0.1:4412` and confirmed Phoenix LiveView mounted and connected (`class="phx-connected"`, `.phx-error` count `0`, zero WebSocket/origin errors). Both checkouts remained git-clean.
- **Gate 4 (Clean Teardown — PASS):** `wt rm eval-wt-2 --force` ran `preRemove` cleanly while preserving shared `plausible_rt_pg_4411` and `plausible_rt_ch_4409` for `main`; `stop --all` and `daemon stop` left zero surviving containers, PIDs, or listeners.

## 4. Non-Gating `v0.2.0` `runtree ci` Smoke Probe

- `runtree ci --json` passed in `24.67s` (`exitCode: 0`, `startupDurationMs: 19245`, `verifyDurationMs: 1688`, `5/5` checks including `plausible.liveview-ws`, zero leftover containers).

## 5. Product Findings & Gaps

1. **Linux `ProcessTreeSampler` per-TID `rssBytes` overcount (`observability`):** `status` reported `17.31 GB` (`main`, 73 BEAM threads) and `23.90 GB` (`eval-wt-2`, 79 BEAM threads) simultaneously on a `15.64 GiB` VM.

### Rubric Justification (12/12)
- **Capability decomposition (2/2):** Full Plausible stack (`ee`/`ce`, `postgres`, `clickhouse`, `tracker`, optional `minio`/`browserless`) with `defaultPreset: local`.
- **Env & endpoints (2/2):** Dynamic port allocation with accurate LiveView `check_origin` wiring.
- **Worktree isolation (2/2):** Shared repository-scoped DB engines with distinct per-worktree Postgres and ClickHouse databases verified live.
- **Lifecycle (2/2):** Clean `prepare` tasks, `preRemove` hook, zero-orphan teardown, and passing `runtree ci`.
- **Verification (2/2):** 5 substantive checks including LiveView WebSocket `101` upgrade.
- **Diagnostics (2/2):** Clean URLs, readiness probes, and structured logs.

## 6. Authored `runtree.yaml`

Verbatim secret-free `runtree.yaml` authored by the Setup Agent (SHA-256 verified against `config_sha256`). Replay requires Erlang/OTP 28, Elixir 1.20, Node 24, and Docker (`postgres:16-alpine`, `clickhouse/clickhouse-server:25.11.5.8-alpine`).

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: plausible
defaultPreset: local
presets:
  local:
    plausible: ee
    postgres: local
    clickhouse: local
routing:
  mode: direct
  host: 127.0.0.1

worktree:
  preRemove:
    - |
      set -u
      if command -v psql >/dev/null 2>&1; then
        PGPASSWORD="${POSTGRES_PASSWORD:-postgres}" psql -h 127.0.0.1 -p "${POSTGRES_PORT:-5432}" -U postgres -d postgres -v ON_ERROR_STOP=0 -c "DROP DATABASE IF EXISTS \"plausible_{{ worktree.dbSlug }}_dev\"; DROP DATABASE IF EXISTS \"plausible_{{ worktree.dbSlug }}_ce_dev\"; DROP DATABASE IF EXISTS \"plausible_{{ worktree.dbSlug }}_e2e\";" >/dev/null 2>&1 || true
      fi

tasks:
  elixir-deps:
    scope: worktree
    timeout: 10m
    check:
      command: |
        set -eu
        test -d deps
        out="$(mix deps)"
        ! printf '%s\n' "$out" | grep -qE "not available|out of date|lock mismatch|is not locked"
    command: mix deps.get

  assets-deps:
    scope: worktree
    timeout: 10m
    check:
      command: test -d assets/node_modules
    command: npm --prefix assets install

  tracker-deps:
    scope: worktree
    timeout: 10m
    check:
      command: test -d tracker/node_modules
    command: npm --prefix tracker install

  tracker-build:
    scope: worktree
    timeout: 5m
    check:
      command: test -f priv/tracker/js/plausible-web.js && test -f priv/tracker/installation_support/verifier.js
    command: npm --prefix tracker run deploy

  geodb:
    scope: worktree
    timeout: 15m
    check:
      command: test -f priv/geodb/dbip-country.mmdb.gz
    command: mix download_country_database

  assets-build:
    scope: worktree
    timeout: 10m
    check:
      command: test -f priv/static/css/app.css && test -f priv/static/js/app.js && test -f priv/static/cache_manifest.json
    command: mix assets.deploy

  db-setup:
    scope: worktree
    timeout: 10m
    envFrom: plausible
    command: |
      set -eu
      mkdir -p "$CONFIG_DIR"
      printf '%s\n' "$BASE_URL" > "$CONFIG_DIR/BASE_URL"
      printf '%s\n' "$DATABASE_URL" > "$CONFIG_DIR/DATABASE_URL"
      printf '%s\n' "$CLICKHOUSE_DATABASE_URL" > "$CONFIG_DIR/CLICKHOUSE_DATABASE_URL"
      printf '%s\n' "$S3_DISABLED" > "$CONFIG_DIR/S3_DISABLED"
      if [ "$S3_DISABLED" = "false" ] && [ -n "${S3_ENDPOINT:-}" ]; then
        printf '%s\n' "$S3_ENDPOINT" > "$CONFIG_DIR/S3_ENDPOINT"
      else
        rm -f "$CONFIG_DIR/S3_ENDPOINT"
      fi
      if [ -n "${BROWSERLESS_ENDPOINT:-}" ]; then
        printf '%s\n' "$BROWSERLESS_ENDPOINT" > "$CONFIG_DIR/BROWSERLESS_ENDPOINT"
      else
        rm -f "$CONFIG_DIR/BROWSERLESS_ENDPOINT"
      fi
      mix ecto.create && mix ecto.migrate

  minio-buckets:
    scope: repository
    timeout: 2m
    envFrom: minio
    command: |
      set -eu
      CID="plausible_rt_minio_${MINIO_PORT}"
      i=0
      until docker exec "$CID" mc alias set local http://127.0.0.1:10000 "${MINIO_ROOT_USER:-minioadmin}" "${MINIO_ROOT_PASSWORD:-minioadmin}" >/dev/null 2>&1; do
        i=$((i + 1))
        if [ "$i" -ge 30 ]; then
          echo "Timed out waiting for mc alias set on $CID" >&2
          exit 1
        fi
        sleep 1
      done
      for bucket in dev-exports dev-imports test-exports test-imports; do
        docker exec "$CID" mc mb --ignore-existing "local/$bucket"
        docker exec "$CID" mc ilm add --expiry-days 7 "local/$bucket" >/dev/null 2>&1 || true
      done

services:
  postgres:
    environments:
      local: &postgres_local
        scope: repository
        ports: [pg]
        env:
          POSTGRES_PASSWORD: "${POSTGRES_PASSWORD:-postgres}"
          POSTGRES_IMAGE: "${POSTGRES_IMAGE:-postgres:16-alpine}"
        secrets: [POSTGRES_PASSWORD]
        prerequisites:
          docker:
            command: command -v docker && docker info >/dev/null 2>&1
            hint: "Install and start Docker to run the local Postgres container."
        command: |
          set -eu
          NAME="plausible_rt_pg_{{ ports.pg }}"
          trap 'docker stop "$NAME" >/dev/null 2>&1 || true; wait "$child" 2>/dev/null || true' INT TERM
          docker rm -f "$NAME" >/dev/null 2>&1 || true
          docker run --rm --name "$NAME" \
            -e POSTGRES_PASSWORD="$POSTGRES_PASSWORD" \
            -p "127.0.0.1:{{ ports.pg }}:5432" \
            -v plausible_rt_pg_data:/var/lib/postgresql/data \
            "$POSTGRES_IMAGE" &
          child=$!
          wait "$child"
        exports:
          host: "127.0.0.1"
          port: "{{ ports.pg }}"
        ready:
          timeout: 60s
          interval: 1s
          command: "docker exec plausible_rt_pg_{{ ports.pg }} pg_isready -h 127.0.0.1 -U postgres -q"
        health: true

      prod-image:
        <<: *postgres_local
        env:
          POSTGRES_PASSWORD: "${POSTGRES_PASSWORD:-postgres}"
          POSTGRES_IMAGE: "postgres:18"
        command: |
          set -eu
          NAME="plausible_rt_pg_{{ ports.pg }}"
          trap 'docker stop "$NAME" >/dev/null 2>&1 || true; wait "$child" 2>/dev/null || true' INT TERM
          docker rm -f "$NAME" >/dev/null 2>&1 || true
          docker run --rm --name "$NAME" \
            -e POSTGRES_PASSWORD="$POSTGRES_PASSWORD" \
            -p "127.0.0.1:{{ ports.pg }}:5432" \
            -v plausible_rt_pg18_data:/var/lib/postgresql/docker \
            "$POSTGRES_IMAGE" &
          child=$!
          wait "$child"

      external:
        exports:
          host: "127.0.0.1"
          port: "5432"
        prerequisites:
          postgres:
            command: pg_isready -h 127.0.0.1 -p 5432 -q
            hint: "Start Postgres on 127.0.0.1:5432 (for example `make postgres`)."

  clickhouse:
    environments:
      local:
        scope: repository
        ports: [http, native]
        env:
          CLICKHOUSE_IMAGE: "${CLICKHOUSE_IMAGE:-clickhouse/clickhouse-server:25.11.5.8-alpine}"
        prerequisites:
          docker:
            command: command -v docker && docker info >/dev/null 2>&1
            hint: "Install and start Docker to run the local ClickHouse container."
        command: |
          set -eu
          NAME="plausible_rt_ch_{{ ports.http }}"
          trap 'docker stop "$NAME" >/dev/null 2>&1 || true; wait "$child" 2>/dev/null || true' INT TERM
          docker rm -f "$NAME" >/dev/null 2>&1 || true
          docker run --rm --name "$NAME" \
            --ulimit nofile=262144:262144 \
            -e CLICKHOUSE_SKIP_USER_SETUP=1 \
            -p "127.0.0.1:{{ ports.http }}:8123" \
            -p "127.0.0.1:{{ ports.native }}:9000" \
            -v plausible_rt_ch_data:/var/lib/clickhouse \
            "$CLICKHOUSE_IMAGE" &
          child=$!
          wait "$child"
        exports:
          host: "127.0.0.1"
          httpPort: "{{ ports.http }}"
          nativePort: "{{ ports.native }}"
        ready:
          timeout: 60s
          interval: 1s
          http: "http://127.0.0.1:{{ ports.http }}/ping"
        health: true

      external:
        exports:
          host: "127.0.0.1"
          httpPort: "8123"
          nativePort: "9000"
        prerequisites:
          clickhouse:
            command: command -v curl >/dev/null 2>&1 && curl -sf http://127.0.0.1:8123/ping >/dev/null
            hint: "Start ClickHouse on 127.0.0.1:8123 (for example `make clickhouse`)."

  minio:
    environments:
      local:
        scope: repository
        route:
          mode: direct
          host: 127.0.0.1
        ports: [console]
        env:
          MINIO_ROOT_USER: "${MINIO_ROOT_USER:-minioadmin}"
          MINIO_ROOT_PASSWORD: "${MINIO_ROOT_PASSWORD:-minioadmin}"
          MINIO_PORT: "{{ port }}"
        secrets: [MINIO_ROOT_PASSWORD]
        prerequisites:
          docker:
            command: command -v docker && docker info >/dev/null 2>&1
            hint: "Install and start Docker to run the local MinIO container."
        command: |
          set -eu
          NAME="plausible_rt_minio_{{ port }}"
          trap 'docker stop "$NAME" >/dev/null 2>&1 || true; wait "$child" 2>/dev/null || true' INT TERM
          docker rm -f "$NAME" >/dev/null 2>&1 || true
          docker run --rm --name "$NAME" \
            -e MINIO_ROOT_USER="$MINIO_ROOT_USER" \
            -e MINIO_ROOT_PASSWORD="$MINIO_ROOT_PASSWORD" \
            -p "127.0.0.1:{{ port }}:10000" \
            -p "127.0.0.1:{{ ports.console }}:10001" \
            pgsty/minio:RELEASE.2026-08-04T00-00-00Z@sha256:b6bfe7239bfc83fb90d31612d9704d86039dd714f7904b3f1ad68f211e602372 \
            server /data --address ":10000" --console-address ":10001" &
          child=$!
          wait "$child"
        exports:
          s3Disabled: "false"
        links:
          console: "http://127.0.0.1:{{ ports.console }}"
        ready:
          timeout: 60s
          interval: 1s
          http: "{{ origin }}/minio/health/live"
        afterReady: [minio-buckets]
        health: true

  browserless:
    environments:
      local:
        scope: repository
        route:
          mode: direct
          host: 127.0.0.1
        env:
          TOKEN: "${BROWSERLESS_TOKEN:-dummy_token}"
        secrets: [TOKEN]
        prerequisites:
          docker:
            command: command -v docker && docker info >/dev/null 2>&1
            hint: "Install and start Docker to run Browserless Chromium."
        command: |
          set -eu
          NAME="plausible_rt_browserless_{{ port }}"
          trap 'docker stop "$NAME" >/dev/null 2>&1 || true; wait "$child" 2>/dev/null || true' INT TERM
          docker rm -f "$NAME" >/dev/null 2>&1 || true
          docker run --rm --name "$NAME" \
            -e TOKEN="$TOKEN" \
            -p "127.0.0.1:{{ port }}:3000" \
            ghcr.io/browserless/chromium &
          child=$!
          wait "$child"
        ready:
          timeout: 60s
          interval: 1s
          tcp: "127.0.0.1:{{ port }}"
        health: true

  plausible:
    environments:
      ee: &plausible_base
        envFiles:
          - path: config/.env.dev
            required: true
        secrets:
          - SECRET_KEY_BASE
          - TOTP_VAULT_KEY
          - PADDLE_VENDOR_AUTH_CODE
          - PADDLE_BILLING_API_KEY
          - PADDLE_BILLING_WEBHOOK_SECRET
          - GOOGLE_CLIENT_SECRET
          - S3_ACCESS_KEY_ID
          - S3_SECRET_ACCESS_KEY
          - HELP_SCOUT_APP_SECRET
          - HELP_SCOUT_SIGNATURE_KEY
          - HELP_SCOUT_VAULT_KEY
          - POSTMARK_WEBHOOK_PASSWORD
          - FRIENDLY_CAPTCHA_API_KEY
          - LICENSE_KEY
          - NOLT_SSO_SECRET
          - BUNNY_API_KEY
          - POSTMARK_API_KEY
          - MAILGUN_API_KEY
          - MANDRILL_API_KEY
          - SENDGRID_API_KEY
          - SMTP_USER_PWD
          - MAXMIND_LICENSE_KEY
          - SENTRY_DSN
        route:
          mode: direct
          host: 127.0.0.1
          portVar: HTTP_PORT
          hostVar: LISTEN_IP
        dependsOn: [postgres, clickhouse]
        prepare: [elixir-deps, assets-deps, tracker-deps, tracker-build, geodb]
        beforeStart: [db-setup]
        prerequisites:
          elixir:
            command: command -v elixir >/dev/null 2>&1 && command -v mix >/dev/null 2>&1
            hint: "Install Erlang/OTP and Elixir matching .tool-versions."
          node:
            command: command -v node >/dev/null 2>&1 && command -v npm >/dev/null 2>&1
            hint: "Install Node.js matching .tool-versions."
        env:
          MIX_ENV: dev
          CONFIG_DIR: "{{ run.dir }}/config"
          BASE_URL: "{{ origin }}"
          DATABASE_URL: "postgres://postgres:postgres@{{ services.postgres.exports.host }}:{{ services.postgres.exports.port }}/plausible_{{ worktree.dbSlug }}_dev"
          CLICKHOUSE_DATABASE_URL: "http://{{ services.clickhouse.exports.host }}:{{ services.clickhouse.exports.httpPort }}/plausible_{{ worktree.dbSlug }}_events_db"
          S3_DISABLED: "{{ services.minio?.exports.s3Disabled ?? 'true' }}"
          S3_ENDPOINT: "{{ services.minio?.origin ?? null }}"
          BROWSERLESS_ENDPOINT: "{{ services.browserless?.origin ?? null }}"
        command: |
          set -eu
          mkdir -p "$CONFIG_DIR"
          printf '%s\n' "$BASE_URL" > "$CONFIG_DIR/BASE_URL"
          printf '%s\n' "$DATABASE_URL" > "$CONFIG_DIR/DATABASE_URL"
          printf '%s\n' "$CLICKHOUSE_DATABASE_URL" > "$CONFIG_DIR/CLICKHOUSE_DATABASE_URL"
          printf '%s\n' "$S3_DISABLED" > "$CONFIG_DIR/S3_DISABLED"
          printf '%s\n' "$HTTP_PORT" > "$CONFIG_DIR/HTTP_PORT"
          printf '%s\n' "$LISTEN_IP" > "$CONFIG_DIR/LISTEN_IP"
          if [ "$S3_DISABLED" = "false" ] && [ -n "${S3_ENDPOINT:-}" ]; then
            printf '%s\n' "$S3_ENDPOINT" > "$CONFIG_DIR/S3_ENDPOINT"
          else
            rm -f "$CONFIG_DIR/S3_ENDPOINT"
          fi
          if [ -n "${BROWSERLESS_ENDPOINT:-}" ]; then
            printf '%s\n' "$BROWSERLESS_ENDPOINT" > "$CONFIG_DIR/BROWSERLESS_ENDPOINT"
          else
            rm -f "$CONFIG_DIR/BROWSERLESS_ENDPOINT"
          fi
          exec mix phx.server
        ready:
          timeout: 300s
          interval: 2s
          http: "{{ origin }}/api/system/health/ready"
        health: true
        verify:
          readiness:
            http: "{{ origin }}/api/system/health/ready"
            status: 200
            json:
              postgres: "ok"
              clickhouse: "ok"
              sites_cache: "ok"
              sessions: "ok"
          system-info:
            http: "{{ origin }}/api/system"
            status: 200
            json:
              geo_database: {"$nonEmpty": true}
              build: {"$exists": true}
          login-page:
            http: "{{ origin }}/login"
            status: 200
            bodyContains: "Plausible"
          register-liveview:
            http: "{{ origin }}/register"
            status: 200
            bodyContains:
              - "data-phx-main"
              - "data-phx-session"
          liveview-ws:
            command: |
              node -e '
                const http = require("node:http");
                const origin = process.env.BASE_URL;
                const u = new URL(origin);
                const req = http.request({
                  host: u.hostname,
                  port: u.port,
                  path: "/live/websocket?vsn=2.0.0",
                  headers: {
                    Connection: "Upgrade",
                    Upgrade: "websocket",
                    "Sec-WebSocket-Version": "13",
                    "Sec-WebSocket-Key": "dGhlIHNhbXBsZSBub25jZQ==",
                    Origin: origin
                  }
                });
                req.on("upgrade", (res, socket) => {
                  socket.destroy();
                  if (res.statusCode !== 101) process.exit(1);
                  process.exit(0);
                });
                req.on("response", (res) => {
                  console.error("Unexpected HTTP status:", res.statusCode);
                  process.exit(1);
                });
                req.on("error", (err) => {
                  console.error(err.message);
                  process.exit(1);
                });
                req.end();
              '

      ce:
        <<: *plausible_base
        envFiles:
          - path: config/.env.dev
            required: true
          - path: config/.env.ce_dev
            required: true
        env:
          MIX_ENV: ce_dev
          CONFIG_DIR: "{{ run.dir }}/config"
          BASE_URL: "{{ origin }}"
          DATABASE_URL: "postgres://postgres:postgres@{{ services.postgres.exports.host }}:{{ services.postgres.exports.port }}/plausible_{{ worktree.dbSlug }}_ce_dev"
          CLICKHOUSE_DATABASE_URL: "http://{{ services.clickhouse.exports.host }}:{{ services.clickhouse.exports.httpPort }}/plausible_{{ worktree.dbSlug }}_ce_events_db"
          S3_DISABLED: "{{ services.minio?.exports.s3Disabled ?? 'true' }}"
          S3_ENDPOINT: "{{ services.minio?.origin ?? null }}"
          BROWSERLESS_ENDPOINT: "{{ services.browserless?.origin ?? null }}"

      e2e:
        <<: *plausible_base
        envFiles:
          - path: config/.env.e2e_test
            required: true
        prepare: [elixir-deps, assets-deps, tracker-deps, tracker-build, geodb, assets-build]
        env:
          MIX_ENV: e2e_test
          CONFIG_DIR: "{{ run.dir }}/config"
          BASE_URL: "{{ origin }}"
          DATABASE_URL: "postgres://postgres:postgres@{{ services.postgres.exports.host }}:{{ services.postgres.exports.port }}/plausible_{{ worktree.dbSlug }}_e2e"
          CLICKHOUSE_DATABASE_URL: "http://{{ services.clickhouse.exports.host }}:{{ services.clickhouse.exports.httpPort }}/plausible_{{ worktree.dbSlug }}_e2e"
          S3_DISABLED: "{{ services.minio?.exports.s3Disabled ?? 'true' }}"
          S3_ENDPOINT: "{{ services.minio?.origin ?? null }}"
          BROWSERLESS_ENDPOINT: "{{ services.browserless?.origin ?? null }}"

  tracker:
    environments:
      local:
        scope: repository
        dir: tracker
        prepare: [tracker-deps]
        prerequisites:
          node:
            command: command -v node >/dev/null 2>&1 && command -v npm >/dev/null 2>&1
            hint: "Install Node.js matching .tool-versions."
        command: npm run start
        route:
          mode: direct
          host: 127.0.0.1
          appPort: 3000
        ready:
          timeout: 30s
          interval: 1s
          tcp: "127.0.0.1:3000"
        health: true
        verify:
          tracker-bundle:
            http: "http://127.0.0.1:3000/tracker/js/plausible-web.js?script_config=%7B%7D"
            status: 200
            responseHeaders:
              content-type: "application/javascript; charset=utf-8"
```
