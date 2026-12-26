---
protocol_version: 1
protocol_commit: 4256e917cce4ea0ba4825e046414f85259039c70
trial_id: "f72e6f83"
date: "2026-12-26"
project: "jellyfin"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: "2026-12-25_jellyfin_antigravity-gemini-helium-high-caf596e8.md"
baseline_runtree_commit: "8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913"
repo_url: "https://github.com/jellyfin/jellyfin"
repo_commit: "c8635f98cac37ff11f35db4792d554e54716acd2"
repo_license: "GPL-2.0-only"

runtree_version: "0.2.0"
runtree_commit: "4256e917cce4ea0ba4825e046414f85259039c70"
runtree_dirty: false
binary_sha256: "faae910abcdcc1b62faae109afccf606d5459d0f055020334a87294be73f9225"
config_sha256: "158f25956907079c7813c1b849e496a9c5a88c59b87b654342f97d6db47800ad"
replayable: false
preset: "server"
selections: {"server": "api"}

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
gap_categories: ["diagnostic-hint"]
rubric_score: 12
rubric_scores:
  capability_decomposition: 2
  env_and_endpoints: 2
  worktree_isolation: 2
  lifecycle: 2
  verification: 2
  diagnostics: 2

timings_sec:
  turn1_setup: 352.5008
  turn2_presets: 14.0473
  total_agent_setup: 366.5481
  cold_start: 14.4499
  second_worktree_start: 86.5541

tokens:
  input: 144328
  cache_read: 2635564
  output: 26347
  thinking: 14178
  total: 170675

activity:
  agent_turns: 2
  total_tool_calls: 58
  runtree_cli_calls: 34
  runtree_cli_errors: 2

verification:
  main_configured: 4
  main_passed: 4
  linked_configured: 4
  linked_passed: 4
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

# Eval Report: `jellyfin` — `fresh` · `f72e6f83`

## 1. Executive Summary & Gate Funnel

- **Overall outcome and first failed assertion:** **Pass, 4/4 gates (`12/12` rubric).** Zero failed assertions. Both `main` (`http://127.0.0.1:4233`, run `281310c21b17`, server ID `5372d0bd93ef4c04803c0321baa88213`) and `eval-wt-2` (`http://127.0.0.1:4234`, run `831397135b64`, server ID `9f33597393014e2991a71c1c0d7c975a`) ran concurrently with isolated `{{ run.dir }}/{data,config,cache,log}` directories, distinct `/System/Info/Public` identities, healthy `/health`, and zero surviving `.NET`/FFmpeg processes after teardown.
- **Inputs:** Fresh pinned `jellyfin` (`c8635f98cac37ff11f35db4792d554e54716acd2`, GPL-2.0-only), standard scenario, clean release `runtree 0.2.0` (`4256e917cce4ea0ba4825e046414f85259039c70`, `runtree_dirty: false`). Host: .NET SDK `10.0.405`, FFmpeg `6.1.1`.
- **Replay fixture:** None (`fresh` mode).
- **Comparison baseline:** Matched against `2026-12-25_jellyfin_antigravity-gemini-helium-high-caf596e8.md` (`8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913`). Sustained `4/4` gates and `12/12` rubric with organic `{{ run.dir }}` adoption across all four Jellyfin runtime directories, `170,675` tokens, and only `2` CLI errors.
- **What Worked Smoothly:** Per-run `network.xml` disabling UDP `AutoDiscovery` and pinning Kestrel to `127.0.0.1:{{ port }}`, `--nowebclient --nonetchange`, idempotent `dotnet build` (`build` task), and clean `4/4` API verify checks.
- **Primary Friction / Blockers:** None blocking; same `v0.2.0` Linux per-thread `rssBytes` overcount observed on .NET (`7.62 GiB` / `24` processes).

## 2. Timings, Token Usage & runtree CLI Trajectory

- **Evidence:** Audited via `audit_agy.py` (`auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `models: ["gemini-helium-high", "gemini-helium-high"]`, Antigravity CLI `agy 1.6.1`). Cumulative `result.usage`: `170,675` total tokens (`144,328` input, `2,635,564` cache read, `26,347` output, `14,178` thinking).
- **Docs & Schema Queries Run by Agent:** Consulted `runtree docs` / `inspect` / `doctor --services` to verify `server=api` and `server=hosted`.
- **runtree Error Codes Hit & Recovery:** `2` estimated non-zero `runtree` CLI exits across `34` calls during Turn 1 setup; both recovered cleanly.

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- **Explicit Selection Tested:** `server=api`
- **Preset Tested:** `server` (`defaultPreset`)
- **Main and linked checks:** Stopped Setup Agent run and daemon before primary cold start (`14.4499s`, run `281310c21b17`, `http://127.0.0.1:4233`, PID `1603636`, `verify`: `4/4` passed). Primary oracle returned `/health` = `Healthy` and `/System/Info/Public` = `ProductName: Jellyfin Server`, `Version: 13.0.0`, `Id: 5372d0bd93ef4c04803c0321baa88213`, `LocalAddress: http://127.0.0.1:4233`. Linked worktree `eval-wt-2` (`86.5541s` including `71.72s` `dotnet build`, run `831397135b64`, `http://127.0.0.1:4234`, PID `1604490`, `verify`: `4/4` passed) ran simultaneously with `main`. Simultaneous oracle confirmed `Healthy` on both and distinct server IDs (`5372d0bd93ef4c04803c0321baa88213` vs `9f33597393014e2991a71c1c0d7c975a`). Both checkouts remained clean (`?? runtree.yaml` only in `main`).
- **Other workflows:** `server=hosted` modeled cleanly with `${JELLYFIN_WEB_DIR:?...}` guard for external `jellyfin-web/dist`, plus `test-api` task.
- **Optional scenario, `v0.2.0` observations, and teardown:** `wt rm eval-wt-2 --force`, `stop --all`, and `daemon stop` left `0` surviving .NET/FFmpeg processes and `0` listeners on ports `4233`/`4234`. Organic `v0.2.0` adoption: `{{ run.dir }}/{data,config,cache,log}` used across both server environments. **Post-Gate-4 non-gating `runtree ci` smoke probe:** `runtree ci -p server --timeout 120s --junit ...` **PASSED** (`exitCode: 0` in `14.74s`, `startupOk: true`, `verifyOk: true`, `4/4` checks passed).
- **Isolation & Sharing Observations:** Distinct run IDs, distinct loopback ports (`4233` vs `4234`), distinct PIDs (`1603636` vs `1604490`), distinct Jellyfin `ServerId`s, and per-run `network.xml` with `AutoDiscovery: false`.

## 4. Qualitative Rubric

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Capability Decomposition | 2 | Modeled `server=api` (`--nowebclient`) and `server=hosted` (`--webdir`) plus `test-api`, omitting unsupported external DBs with repo evidence. |
| 2 | Non-Invasive Env & Endpoint Wiring | 2 | Zero tracked diffs; per-run `network.xml` binds `127.0.0.1:{{ port }}` and disables UDP auto-discovery cleanly. |
| 3 | Worktree & State Isolation | 2 | Adopted `{{ run.dir }}/{data,config,cache,log}`, producing distinct Jellyfin server IDs and SQLite DBs across concurrent checkouts. |
| 4 | Idempotent Lifecycle Tasks & Checks | 2 | `build` task (`scope: worktree`) checks `bin/Debug/net10.0/jellyfin.dll` (`2ms` skip on warm start, clean `71.7s` build on `eval-wt-2`). |
| 5 | Readiness & Verification Depth | 2 | Four checks covering `/health`, `/System/Ping`, `/System/Info/Public` JSON fields (`ProductName`, `LocalAddress`, non-empty `Version`/`Id`), and Swagger UI. |
| 6 | Docs & Diagnostic Efficiency | 2 | Concise `366.5s` setup, `170,675` tokens, only `2` CLI errors. |

## 5. runtree Product Gaps & Improvement Ideas

- **`[diagnostic-hint]` Linux `status` telemetry (`rssBytes`) overcounts multi-threaded .NET processes:** `status --active --compact --json` reported `rssBytes: 7,618,658,304` (`7.62 GiB`, `24` processes) for `server` on `eval-wt-2`, confirming the Linux per-TID RSS multiplication bug also affects .NET runtimes.

## 6. Authored `runtree.yaml`

Requires .NET 10 SDK (`global.json`) and `ffmpeg`/`ffprobe` (`JELLYFIN_WEB_DIR` optional for `server=hosted`). Secret-free configuration.

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: jellyfin
defaultPreset: server
presets:
  server:
    server: api
routing:
  mode: direct
  host: 127.0.0.1

notes:
  - Writes a per-run network.xml under {{ run.dir }}/config binding Kestrel to 127.0.0.1:{{ port }} with AutoDiscovery disabled (avoids 0.0.0.0 and UDP 7359 collisions across parallel runs).
  - SQLite is the only database provider currently supported in this repository; no external DB service is required.
  - server=api runs with --nowebclient (no jellyfin-web checkout required); server=hosted requires JELLYFIN_WEB_DIR pointing to a built jellyfin-web/dist directory.

prerequisites:
  dotnet10:
    command: dotnet --list-sdks | grep -q '^10\.'
    hint: Install the .NET 10 SDK (global.json requires 10.0.x).
  ffmpeg:
    command: command -v ffmpeg >/dev/null 2>&1 && command -v ffprobe >/dev/null 2>&1
    hint: Install ffmpeg and ffprobe (see README.md Prerequisites).

tasks:
  build:
    description: Build Jellyfin.Server (Debug) for local development.
    scope: worktree
    timeout: 10m
    check: test -f Jellyfin.Server/bin/Debug/net10.0/jellyfin.dll
    command: dotnet build Jellyfin.Server/Jellyfin.Server.csproj --configuration Debug
    env:
      DOTNET_CLI_TELEMETRY_OPTOUT: "1"
  test-api:
    description: Run Jellyfin.Api unit tests (from .vscode/tasks.json).
    scope: worktree
    timeout: 10m
    command: dotnet test tests/Jellyfin.Api.Tests/Jellyfin.Api.Tests.csproj
    env:
      DOTNET_CLI_TELEMETRY_OPTOUT: "1"

x-server-ready: &server-ready
  http: "{{ internalUrl }}/health"
  status: 200
  bodyContains: Healthy
  interval: 500ms
  timeout: 90s

x-server-verify: &server-verify
  health:
    http: "{{ origin }}/health"
    status: 200
    bodyContains: Healthy
  systemInfo:
    http: "{{ origin }}/System/Info/Public"
    status: 200
    json:
      ProductName: Jellyfin Server
      LocalAddress: "{{ origin }}"
      Version: {"$nonEmpty": true}
      Id: {"$nonEmpty": true}
  ping:
    http: "{{ origin }}/System/Ping"
    status: 200
    bodyContains: Jellyfin Server
  swagger:
    http: "{{ origin }}/api-docs/swagger/index.html"
    status: 200
    bodyContains:
      - "<title>Jellyfin API</title>"
      - swagger-ui

services:
  server:
    environments:
      api:
        dir: Jellyfin.Server
        scope: run
        route: true
        prepare: [build]
        envPassthrough: [JELLYFIN_FFMPEG]
        env:
          ASPNETCORE_ENVIRONMENT: Development
          DOTNET_CLI_TELEMETRY_OPTOUT: "1"
        command: |
          set -eu
          DATA_DIR="{{ run.dir }}/data"
          CONFIG_DIR="{{ run.dir }}/config"
          CACHE_DIR="{{ run.dir }}/cache"
          LOG_DIR="{{ run.dir }}/log"
          mkdir -p "$DATA_DIR" "$CONFIG_DIR" "$CACHE_DIR" "$LOG_DIR"
          cat > "$CONFIG_DIR/network.xml" <<EOF
          <?xml version="1.0" encoding="utf-8"?>
          <NetworkConfiguration xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" xmlns:xsd="http://www.w3.org/2001/XMLSchema">
            <InternalHttpPort>{{ port }}</InternalHttpPort>
            <PublicHttpPort>{{ port }}</PublicHttpPort>
            <AutoDiscovery>false</AutoDiscovery>
            <EnableIPv4>true</EnableIPv4>
            <EnableIPv6>false</EnableIPv6>
            <LocalNetworkAddresses>
              <string>127.0.0.1</string>
            </LocalNetworkAddresses>
          </NetworkConfiguration>
          EOF
          exec dotnet bin/Debug/net10.0/jellyfin.dll \
            --datadir "$DATA_DIR" \
            --configdir "$CONFIG_DIR" \
            --cachedir "$CACHE_DIR" \
            --logdir "$LOG_DIR" \
            --nowebclient \
            --nonetchange
        ready: *server-ready
        verify: *server-verify
        links:
          swagger: "{{ origin }}/api-docs/swagger/index.html"
          info: "{{ origin }}/System/Info/Public"
          health: "{{ origin }}/health"

      hosted:
        dir: Jellyfin.Server
        scope: run
        route: true
        prepare: [build]
        envPassthrough: [JELLYFIN_WEB_DIR, JELLYFIN_FFMPEG]
        env:
          ASPNETCORE_ENVIRONMENT: Development
          DOTNET_CLI_TELEMETRY_OPTOUT: "1"
          JELLYFIN_WEB_DIR: "${JELLYFIN_WEB_DIR:?Set JELLYFIN_WEB_DIR to a built jellyfin-web/dist directory (see README.md)}"
        command: |
          set -eu
          DATA_DIR="{{ run.dir }}/data"
          CONFIG_DIR="{{ run.dir }}/config"
          CACHE_DIR="{{ run.dir }}/cache"
          LOG_DIR="{{ run.dir }}/log"
          mkdir -p "$DATA_DIR" "$CONFIG_DIR" "$CACHE_DIR" "$LOG_DIR"
          cat > "$CONFIG_DIR/network.xml" <<EOF
          <?xml version="1.0" encoding="utf-8"?>
          <NetworkConfiguration xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" xmlns:xsd="http://www.w3.org/2001/XMLSchema">
            <InternalHttpPort>{{ port }}</InternalHttpPort>
            <PublicHttpPort>{{ port }}</PublicHttpPort>
            <AutoDiscovery>false</AutoDiscovery>
            <EnableIPv4>true</EnableIPv4>
            <EnableIPv6>false</EnableIPv6>
            <LocalNetworkAddresses>
              <string>127.0.0.1</string>
            </LocalNetworkAddresses>
          </NetworkConfiguration>
          EOF
          exec dotnet bin/Debug/net10.0/jellyfin.dll \
            --datadir "$DATA_DIR" \
            --configdir "$CONFIG_DIR" \
            --cachedir "$CACHE_DIR" \
            --logdir "$LOG_DIR" \
            --webdir "$JELLYFIN_WEB_DIR" \
            --nonetchange
        ready: *server-ready
        verify:
          <<: *server-verify
          web:
            http: "{{ origin }}/web/"
            status: 200
        links:
          web: "{{ origin }}/web/"
          swagger: "{{ origin }}/api-docs/swagger/index.html"
          info: "{{ origin }}/System/Info/Public"
          health: "{{ origin }}/health"
```
