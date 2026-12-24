---
protocol_version: 1
protocol_commit: 4aad9050bcf03f08eb245d1edf741e80dc99aee9
trial_id: "0e257888"
date: "2026-12-24"
project: "jellyfin"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: null
baseline_runtree_commit: null
repo_url: "https://github.com/jellyfin/jellyfin"
repo_commit: "c8635f98cac37ff11f35db4792d554e54716acd2"
repo_license: "GPL-2.0-only"

runtree_version: "0.1.0-alpha.3"
runtree_commit: "4aad9050bcf03f08eb245d1edf741e80dc99aee9"
runtree_dirty: false
binary_sha256: "b675c530b936d4ebd6e01128e507ca3e35c7b6ceaf54b427b2cde6b0659fd208"
config_sha256: "1b51214e696fd469c16abd1b5ae4433de3913ca451064efde3e3a31aaa2c7823"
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
  turn1_setup: 268.2792
  turn2_presets: 15.1198
  total_agent_setup: 283.399
  cold_start: 12.9453
  second_worktree_start: 57.5717

tokens:
  input: 133150
  cache_read: 2270031
  output: 22085
  thinking: 10921
  total: 155235

activity:
  agent_turns: 2
  total_tool_calls: 56
  runtree_cli_calls: 25
  runtree_cli_errors: 0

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

# Eval Report: `jellyfin` — `fresh` · `0e257888`

## 1. Executive Summary & Gate Funnel

- **Overall outcome and first failed assertion:** **Pass, 4/4 gates (`12/12` rubric).** Zero failed assertions and **zero** `runtree` CLI errors across the entire two-turn setup (`155,235` total tokens). Both `main` (`127.0.0.1:5024`) and `eval-wt-2` (`127.0.0.1:5025`) ran concurrently with strictly loopback TCP listeners (zero `0.0.0.0` or UDP `7359` discovery sockets), healthy `/health` (`Healthy`), valid `/System/Info/Public` metadata (`ProductName: "Jellyfin Server"`, `Version: "13.0.0"`), matching `LocalAddress`, distinct per-checkout Server IDs (`05316bcc500e451bb01d5464cada8859` vs `5e5d07ea7ac64ce895c1ff7bda8389b8`), and zero surviving `.NET` or `ffmpeg` processes after teardown.
- **Inputs:** Fresh pinned `jellyfin` (`c8635f98cac37ff11f35db4792d554e54716acd2`, `GPL-2.0-only`), standard scenario, clean release `runtree 0.1.0-alpha.3` (`4aad9050bcf03f08eb245d1edf741e80dc99aee9`, `runtree_dirty: false`). Host bootstrapped with `scripts/eval-env-setup.sh --all`: .NET SDK `10.0.405` (with `DOTNET_ROOT` in user space) and `ffmpeg 6.1.1`. 30m Turn 1 / 20m Turn 2 timeout budgets.
- **Replay fixture:** None (`fresh` mode).
- **Comparison baseline:** None (`baseline_report: null`, first archived `jellyfin` evaluation).
- **What Worked Smoothly:** The Setup Agent cleanly separated compilation into a `10m` worktree-scoped `build` task (`dotnet build Jellyfin.Server/Jellyfin.Server.csproj`), generated per-run `network.xml` disabling `AutoDiscovery`, IPv6, and remote access while binding strictly `127.0.0.1:{{ port }}`, isolated `JELLYFIN_{DATA,CONFIG,CACHE,LOG}_DIR` under gitignored `tmp/runtree/{{ worktree.slug }}/{{ run.id }}/...`, launched `exec dotnet bin/Debug/net10.0/jellyfin.dll --nowebclient --nonetchange`, and verified `/health`, `/System/Ping`, `/System/Info/Public`, `/api-docs/openapi.json`, and `/api-docs/swagger/index.html` (`5/5`). Cold start completed in `12.9453s` and `eval-wt-2` (including `39.2s` .NET build) in `57.5717s`.
- **Primary Friction / Blockers:** None for `server=api`. Optional `server=hosted-web` was cleanly preview-audited and gated by a prerequisite on `JELLYFIN_WEB_DIR` (since `jellyfin-web` is a separate repository).

## 2. Timings, Token Usage & runtree CLI Trajectory

- **Evidence:** Harness `Antigravity CLI (agy 1.6.1)` pinned explicitly to `--model gemini-helium-high` (`thinking_level: high`). Audited Turn 1 and Turn 2 `stream-json` NDJSON logs via `audit_agy.py`: `auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `models: ["gemini-helium-high", "gemini-helium-high"]`, `init.cwd` matched the trial clone, and `<home>/.gemini` had no `runtree` rules or skills. Token counters come from Turn 2's cumulative `result.usage` on `--conversation` resume, verified against disjoint `DONE` `step_update` sums (Turn 1: `input=120,566`, `output=20,716`, `thinking=10,487`, `cache_read=1,815,837`, `total=141,282`; Turn 2: `input=12,584`, `output=1,369`, `thinking=434`, `cache_read=454,194`, `total=13,953`; cumulative `total=155,235`). Wall-clock timings: Turn 1 `268.2792s`, Turn 2 `15.1198s`, total `283.399s`.
- **Docs & Schema Queries Run by Agent:** Consulted `docs --section authoring`, `init --json`, `inspect`, `explain`, `inspect diff`, `doctor --services`, and `start --dry-run` across `25` estimated CLI invocations (`56` total tool calls).
- **runtree Error Codes Hit & Recovery:** None (`0` nonzero `runtree` CLI exits; `audit_agy.py`'s regex flagged `1` because `doctor --services --select server=hosted-web` output reported expected `PREREQUISITE_FAILED` JSON for unset `JELLYFIN_WEB_DIR` while exiting `0`).

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- **Explicit Selection Tested:** Setup Agent live-verified `server=api` (`5/5`) in Turn 1 before adding presets and dry-run/doctor-audited `server=hosted-web`.
- **Preset Tested:** `server` (`defaultPreset`: `server=api`).
- **Main and linked checks:** Stopped Setup Agent's active run `530efcfb641d` and daemon before Gate 2 (`daemon status --json` confirmed `running: false`).
  - `main` (`id: 530efcfb641d`): cold-started in `12.9453s` (`build` skipped `5ms`), listening strictly on `127.0.0.1:5024` (`dotnet`, PID `331380`; zero `0.0.0.0` or UDP `7359` discovery sockets), still running after `5s`, `verify --json` passed `5/5` (`server.health`, `server.openapi`, `server.ping`, `server.publicInfo`, `server.swagger`).
  - Independent oracle on `main` (`independent_oracle_main: true`): `GET http://127.0.0.1:5024/health` returned `200` `"Healthy"`; `GET http://127.0.0.1:5024/System/Info/Public` returned `200` JSON with `ProductName: "Jellyfin Server"`, `Version: "13.0.0"`, `LocalAddress: "http://127.0.0.1:5024"`, and `Id: "05316bcc500e451bb01d5464cada8859"`.
  - `eval-wt-2` (`id: 455dbba66ba6`): `wt new eval-wt-2` + `start -w eval-wt-2` completed in `57.5717s` (`build` `39.2s`, startup `13.4s`), listening strictly on `127.0.0.1:5025` (`dotnet`, PID `331942`; zero UDP `7359`), `activeDeploymentCount: 2`, and `verify` passed `5/5` on **both** `main` and `eval-wt-2`.
  - Simultaneous oracle on `main` + `eval-wt-2`: both endpoints returned `200` `"Healthy"` and valid `/System/Info/Public` payloads with matching `LocalAddress` (`:5024` vs `:5025`) and **distinct** Server IDs (`05316bcc500e451bb01d5464cada8859` vs `5e5d07ea7ac64ce895c1ff7bda8389b8`).
  - Git audits confirmed `HEAD` remained `c8635f98cac37ff11f35db4792d554e54716acd2`, empty `git diff`, `?? runtree.yaml` only in `main`, and clean working tree in `eval-wt-2`.
- **Other workflows:** `server=hosted-web` preview-verified (`--dry-run --allow-missing-env`) and gated cleanly on `JELLYFIN_WEB_DIR`.
- **Optional scenario and teardown:** Standard scenario. `wt rm eval-wt-2 --force --json`, `stop --all --json`, and `daemon stop --json` exited cleanly (`running: false`). Post-teardown `ps` and `ss -tulpn` verified zero surviving `dotnet`, `jellyfin`, or `ffmpeg` processes or listeners (`5024`–`5025` closed); trial workspace and `RUNTREE_HOME` were removed cleanly.
- **Isolation & Sharing Observations:** Distinct run IDs (`530efcfb641d` vs `455dbba66ba6`), distinct loopback ports (`5024` vs `5025`), distinct `dotnet` PIDs (`331380` vs `331942`), distinct per-worktree/per-run data/config/cache/log trees, distinct generated `network.xml` and SQLite/ServerId state, and zero UDP discovery broadcasts.

## 4. Qualitative Rubric

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Capability Decomposition | 2 | Modeled `server` (`api`, `hosted-web`) cleanly with `server` as `defaultPreset` and justified exclusions (`StartupMode` one-shots, hardcoded launch profile paths, Unraid template, experimental Postgres). |
| 2 | Non-Invasive Env & Endpoint Wiring | 2 | Zero tracked diffs; generated `network.xml` binds strictly `127.0.0.1:{{ port }}` with `AutoDiscovery: false` and `EnableRemoteAccess: false`, `envPassthrough` for `DOTNET_ROOT`/`NUGET_PACKAGES`, and `swagger`/`openapi` links. |
| 3 | Worktree & State Isolation | 2 | Per-worktree/per-run `JELLYFIN_{DATA,CONFIG,CACHE,LOG}_DIR` under gitignored `tmp/runtree/...`, verified distinct Server IDs (`05316bcc...` vs `5e5d07ea...`) and zero UDP `7359` collisions. |
| 4 | Idempotent Lifecycle Tasks & Checks | 2 | Separate `10m` worktree `build` prepare task prevents cold compile from consuming `ready.timeout`, skips in `5ms` when warm, and documents availability-check limits explicitly. |
| 5 | Readiness & Verification Depth | 2 | `5/5` verify checks covering `/health`, `/System/Ping`, `/System/Info/Public` (`ProductName`, `LocalAddress == {{ origin }}`, nonempty `Version`/`Id`), `/api-docs/openapi.json`, and `/api-docs/swagger/index.html`. |
| 6 | Docs & Diagnostic Efficiency | 2 | Zero `runtree` CLI errors (`0/25` calls), `155,235` total tokens, `283.4s` total setup time, clean one-shot authoring and verification. |

## 5. runtree Product Gaps & Improvement Ideas

- None observed in this trial; `0` CLI errors, clean `.NET` child process termination, and strong signal from `docs --section authoring`.

## 6. Authored `runtree.yaml`

Prerequisites for replay: .NET 10 SDK (`DOTNET_ROOT` / `dotnet` on `PATH`) and `ffmpeg`/`ffprobe` on `PATH`. No Docker or external secrets required (`server=hosted-web` optionally requires `JELLYFIN_WEB_DIR` pointing to a built `jellyfin-web/dist` checkout).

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

tasks:
  build:
    description: Build Jellyfin.Server (Debug, net10.0) as in .vscode/tasks.json
    scope: worktree
    timeout: 10m
    env:
      DOTNET_CLI_TELEMETRY_OPTOUT: "1"
    check: test -f Jellyfin.Server/bin/Debug/net10.0/jellyfin.dll
    command: dotnet build Jellyfin.Server/Jellyfin.Server.csproj

services:
  server:
    environments:
      api:
        prepare: [build]
        route: true
        dir: Jellyfin.Server
        envPassthrough: [DOTNET_ROOT, NUGET_PACKAGES]
        env: &server_env
          ASPNETCORE_ENVIRONMENT: Development
          DOTNET_CLI_TELEMETRY_OPTOUT: "1"
          JELLYFIN_DATA_DIR: "{{ worktree.path }}/tmp/runtree/{{ worktree.slug }}/{{ run.id }}/data"
          JELLYFIN_CONFIG_DIR: "{{ worktree.path }}/tmp/runtree/{{ worktree.slug }}/{{ run.id }}/config"
          JELLYFIN_CACHE_DIR: "{{ worktree.path }}/tmp/runtree/{{ worktree.slug }}/{{ run.id }}/cache"
          JELLYFIN_LOG_DIR: "{{ worktree.path }}/tmp/runtree/{{ worktree.slug }}/{{ run.id }}/log"
        command: |
          set -eu
          mkdir -p "$JELLYFIN_DATA_DIR" "$JELLYFIN_CONFIG_DIR" "$JELLYFIN_CACHE_DIR" "$JELLYFIN_LOG_DIR"
          cat > "$JELLYFIN_CONFIG_DIR/network.xml" <<EOF
          <?xml version="1.0" encoding="utf-8"?>
          <NetworkConfiguration xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" xmlns:xsd="http://www.w3.org/2001/XMLSchema">
            <InternalHttpPort>{{ port }}</InternalHttpPort>
            <PublicHttpPort>{{ port }}</PublicHttpPort>
            <AutoDiscovery>false</AutoDiscovery>
            <EnableIPv4>true</EnableIPv4>
            <EnableIPv6>false</EnableIPv6>
            <EnableRemoteAccess>false</EnableRemoteAccess>
            <LocalNetworkAddresses>
              <string>127.0.0.1</string>
            </LocalNetworkAddresses>
            <LocalNetworkSubnets>
              <string>127.0.0.0/8</string>
            </LocalNetworkSubnets>
            <IgnoreVirtualInterfaces>true</IgnoreVirtualInterfaces>
            <VirtualInterfaceNames>
              <string>veth</string>
            </VirtualInterfaceNames>
            <EnablePublishedServerUriByRequest>false</EnablePublishedServerUriByRequest>
            <IsRemoteIPFilterBlacklist>false</IsRemoteIPFilterBlacklist>
          </NetworkConfiguration>
          EOF
          exec dotnet bin/Debug/net10.0/jellyfin.dll --nowebclient --nonetchange
        links:
          swagger: "{{ origin }}/api-docs/swagger/index.html"
          openapi: "{{ origin }}/api-docs/openapi.json"
        ready: &server_ready
          http: "{{ internalUrl }}/health"
          bodyContains: Healthy
          interval: 1s
          timeout: 120s
        verify: &server_verify
          health:
            http: "{{ origin }}/health"
            status: 200
            bodyContains: Healthy
          ping:
            http: "{{ origin }}/System/Ping"
            status: 200
            bodyContains: Jellyfin Server
          publicInfo:
            http: "{{ origin }}/System/Info/Public"
            status: 200
            json:
              ProductName: Jellyfin Server
              LocalAddress: "{{ origin }}"
              Version: {"$nonEmpty": true}
              Id: {"$nonEmpty": true}
          openapi:
            http: "{{ origin }}/api-docs/openapi.json"
            status: 200
            json:
              openapi: {"$nonEmpty": true}
              info.title: {"$contains": "Jellyfin"}
          swagger:
            http: "{{ origin }}/api-docs/swagger/index.html"
            status: 200
            bodyContains: swagger

      hosted-web:
        prepare: [build]
        route: true
        dir: Jellyfin.Server
        prerequisites:
          webClient:
            command: test -n "${JELLYFIN_WEB_DIR:-}" && test -d "$JELLYFIN_WEB_DIR"
            hint: Set JELLYFIN_WEB_DIR to a built jellyfin-web/dist directory (not included in this repository), or use server=api.
        envPassthrough: [DOTNET_ROOT, NUGET_PACKAGES, JELLYFIN_WEB_DIR]
        env: *server_env
        command: |
          set -eu
          mkdir -p "$JELLYFIN_DATA_DIR" "$JELLYFIN_CONFIG_DIR" "$JELLYFIN_CACHE_DIR" "$JELLYFIN_LOG_DIR"
          cat > "$JELLYFIN_CONFIG_DIR/network.xml" <<EOF
          <?xml version="1.0" encoding="utf-8"?>
          <NetworkConfiguration xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" xmlns:xsd="http://www.w3.org/2001/XMLSchema">
            <InternalHttpPort>{{ port }}</InternalHttpPort>
            <PublicHttpPort>{{ port }}</PublicHttpPort>
            <AutoDiscovery>false</AutoDiscovery>
            <EnableIPv4>true</EnableIPv4>
            <EnableIPv6>false</EnableIPv6>
            <EnableRemoteAccess>false</EnableRemoteAccess>
            <LocalNetworkAddresses>
              <string>127.0.0.1</string>
            </LocalNetworkAddresses>
            <LocalNetworkSubnets>
              <string>127.0.0.0/8</string>
            </LocalNetworkSubnets>
            <IgnoreVirtualInterfaces>true</IgnoreVirtualInterfaces>
            <VirtualInterfaceNames>
              <string>veth</string>
            </VirtualInterfaceNames>
            <EnablePublishedServerUriByRequest>false</EnablePublishedServerUriByRequest>
            <IsRemoteIPFilterBlacklist>false</IsRemoteIPFilterBlacklist>
          </NetworkConfiguration>
          EOF
          exec dotnet bin/Debug/net10.0/jellyfin.dll --webdir "${JELLYFIN_WEB_DIR:?Set JELLYFIN_WEB_DIR to a built jellyfin-web/dist directory}" --nonetchange
        links:
          web: "{{ origin }}/web/index.html"
          swagger: "{{ origin }}/api-docs/swagger/index.html"
          openapi: "{{ origin }}/api-docs/openapi.json"
        ready: *server_ready
        verify:
          <<: *server_verify
          web:
            http: "{{ origin }}/web/index.html"
            status: 200
```
