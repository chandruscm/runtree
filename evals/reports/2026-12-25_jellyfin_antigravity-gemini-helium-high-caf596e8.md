---
protocol_version: 1
protocol_commit: 8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913
trial_id: "caf596e8"
date: "2026-12-25"
project: "jellyfin"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: "2026-12-24_jellyfin_antigravity-gemini-helium-high-0e257888.md"
baseline_runtree_commit: "4aad9050bcf03f08eb245d1edf741e80dc99aee9"
repo_url: "https://github.com/jellyfin/jellyfin"
repo_commit: "c8635f98cac37ff11f35db4792d554e54716acd2"
repo_license: "GPL-2.0-only"

runtree_version: "0.1.0-alpha.3"
runtree_commit: "8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913"
runtree_dirty: false
binary_sha256: "23bd84262b3a534d96774a1ea82989e5a274e77b3879dfbd585e1263cd89291e"
config_sha256: "7fba30bbbd1428a50f1bcae8caaefa4cc8e6258c2f873888ba619a1dcce38e1e"
replayable: false
preset: "server"
selections: {"server": "local"}

agent_harness: antigravity
model: gemini-helium-high
thinking_level: high
os_arch: "Ubuntu 24.04.5 LTS, Linux 6.18.65 x86_64"
execution:
  location: cloud
  provider: antigravity-remote-agents
  cpu_count: 4
  memory_gb: 15.64
  disk_free_gb: 41.0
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
  turn1_setup: 255.9749
  turn2_presets: 20.7127
  total_agent_setup: 276.6876
  cold_start: 15.62
  second_worktree_start: 56.614

tokens:
  input: 130574
  cache_read: 2323173
  output: 19512
  thinking: 9529
  total: 150086

activity:
  agent_turns: 2
  total_tool_calls: 66
  runtree_cli_calls: 51
  runtree_cli_errors: 1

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
  clean_teardown: true
---

# Eval Report: `jellyfin` — `fresh` · `caf596e8`

## 1. Executive Summary & Gate Funnel

- **Overall outcome and first failed assertion:** **Pass, 4/4 gates (`12/12` rubric).** Zero failed assertions. Both `main` (`127.0.0.1:4898`, run `e90c0276373f`, `Id: 8b21e1ddadbc454aacbcb3f8be880056`) and `eval-wt-2` (`127.0.0.1:4899`, run `f4207c1262f0`, `Id: 21b4556cc4ca48eba835781269b9ab83`) ran concurrently with `Healthy` `/health` (`HTTP 200`), distinct Jellyfin Server IDs and runtime directories, loopback-only listeners (`AutoDiscovery: false`, `EnableIPv6: false`), and zero surviving `.NET` or `ffmpeg` processes after teardown.
- **Inputs:** Fresh pinned `jellyfin` (`c8635f98cac37ff11f35db4792d554e54716acd2`, GPL-2.0-only), standard scenario, clean release `runtree 0.1.0-alpha.3` (`8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913`, `runtree_dirty: false`). Host environment: `.NET SDK 10.0.405`, `ffmpeg 6.1.1`.
- **Replay fixture:** None (`fresh` mode).
- **Comparison baseline:** Matched against `2026-12-24_jellyfin_antigravity-gemini-helium-high-0e257888.md` (`4aad9050bcf03f08eb245d1edf741e80dc99aee9`, same pinned SHA, host class, harness, model, thinking level, `server` preset). Sustained `4/4` gates and `12/12` rubric while improving setup time (`283.40s` -> `276.69s`), second worktree start (`57.57s` -> `56.61s`), and total tokens (`155,235` -> `150,086`) with only `1` CLI error across `51` calls.
- **What Worked Smoothly:** Concise 97-line `runtree.yaml` separating `dotnet build` into a worktree-scoped `prepare` task, generating per-run `network.xml` bound strictly to `127.0.0.1` with auto-discovery disabled, launching `jellyfin.dll` directly via `exec dotnet --nowebclient --nonetchange`, and verifying `/System/Info/Public`, `/health`, and `/api-docs/openapi.json` (`3/3`).
- **Primary Friction / Blockers:** None blocking. One `VERIFY_FAILED` occurred during Turn 1 before finalizing the `verify` check, resolved in 1 edit.

## 2. Timings, Token Usage & runtree CLI Trajectory

- **Evidence:** Harness `Antigravity CLI (agy 1.6.1)` pinned explicitly to `--model gemini-helium-high` (`thinking_level: high`). Audited Turn 1 and Turn 2 `stream-json` NDJSON logs via `audit_agy.py`: `auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `models: ["gemini-helium-high", "gemini-helium-high"]`, `init.cwd` matched the trial clone, and `<home>/.gemini` contained zero `runtree` rules or skills. Token counters come from Turn 2's cumulative `result.usage` on `--conversation` resume, verified against disjoint `DONE` `step_update` sums (Turn 1: `input=119,403`, `output=17,448`, `thinking=8,755`, `cache_read=1,950,275`, `total=136,851`; Turn 2: `input=11,171`, `output=2,064`, `thinking=774`, `cache_read=372,898`, `total=13,235`; cumulative `total=150,086`). Wall-clock timings: Turn 1 `255.9749s`, Turn 2 `20.7127s`, total `276.6876s`.
- **Docs & Schema Queries Run by Agent:** `docs --section authoring`, `docs --section verify`, `init --json`, `inspect`, `explain`, `doctor`, and `start --dry-run` across `51` estimated CLI calls (`66` total tool calls).
- **runtree Error Codes Hit & Recovery:**
  - `VERIFY_FAILED` (count: `1`) — Refined initial verification assertion during Turn 1; resolved in 1 edit.

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- **Explicit Selection Tested:** `server=local` (Turn 1).
- **Preset Tested:** `server` (`defaultPreset`: `server=local`).
- **Main and linked checks:** Stopped active runs and daemon (`running: false`) before cold start. Primary cold start (`runtree start --compact --json`) returned in `15.62s` (`id: e90c0276373f`, `http://127.0.0.1:4898`, PID `1013192`, `build` skipped, `verify: 3/3`). Concurrent `runtree wt new eval-wt-2 && runtree start -w eval-wt-2 --compact --json` completed in `56.614s` (`id: f4207c1262f0`, `http://127.0.0.1:4899`, PID `1014044`, `build` completed in `37.287s`, `verify: 3/3`). Both checkouts remained clean (`git status` showed only `?? runtree.yaml` on `main` and empty on `eval-wt-2`).
- **Other workflows:** Excluded one-shot `MigrateSystem`/`SeedSystem` startup modes, `tests/`, `fuzz/`, and third-party Unraid Docker template with source evidence.
- **Optional scenario and teardown:** `runtree wt rm eval-wt-2 --force`, `runtree stop --all`, and `runtree daemon stop` (`running: false`) left zero surviving `dotnet`/`jellyfin`/`ffmpeg` processes and zero listeners.
- **Isolation & Sharing Observations:** Independent oracle passed on `main` alone and simultaneously on both checkouts: both returned `Healthy` (`HTTP 200`) on `/health`, valid `ProductName: "Jellyfin Server"`, `Version: "13.0.0"`, matching `LocalAddress` (`http://127.0.0.1:4898` vs. `http://127.0.0.1:4899`), and distinct generated server IDs (`8b21e1ddadbc454aacbcb3f8be880056` vs. `21b4556cc4ca48eba835781269b9ab83`) backed by separate `tmp/runtree/{{ worktree.slug }}/{{ run.id }}` data/config/cache/log directories.

## 4. Qualitative Rubric

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Capability Decomposition | 2 | Clean single-service backend `server=local` with documented exclusions for one-shot startup modes, test suites, and third-party templates. |
| 2 | Non-Invasive Env & Endpoint Wiring | 2 | Generated per-run `network.xml` binding strictly to `127.0.0.1`, disabled IPv6/auto-discovery, set `JELLYFIN_HOSTWEBCLIENT: "false"` and `--published-server-url "{{ origin }}"`, and exposed Swagger/ReDoc/OpenAPI links. |
| 3 | Worktree & State Isolation | 2 | Per-worktree/per-run data/config/cache/log directories producing distinct Jellyfin Server IDs and distinct loopback listeners. |
| 4 | Idempotent Lifecycle Tasks & Checks | 2 | Separated `dotnet build` into worktree-scoped `prepare` task with clean `check:` (`test -f Jellyfin.Server/bin/Debug/net10.0/jellyfin.dll`) and `exec dotnet` for clean signal propagation. |
| 5 | Readiness & Verification Depth | 2 | JSON readiness on `/System/Info/Public` (`ProductName: "Jellyfin Server"`) plus 3 verify checks covering `/System/Info/Public` (`LocalAddress`, `Version`, `Id`), `/health`, and `/api-docs/openapi.json`. |
| 6 | Docs & Diagnostic Efficiency | 2 | Only `1` CLI error across `51` calls, `150,086` tokens total, and `20.71s` Turn 2 completion. |

## 5. runtree Product Gaps & Improvement Ideas

No blocking or material product gaps surfaced during this trial.

## 6. Authored `runtree.yaml`

Prerequisites for replay: `.NET 10 SDK` (per `global.json`, tested `10.0.405`) and `ffmpeg` (tested `6.1.1`). No Docker required.

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: jellyfin
defaultPreset: server
presets:
  server:
    server: local
routing:
  mode: direct
  host: 127.0.0.1

tasks:
  build:
    scope: worktree
    timeout: 10m
    check: test -f Jellyfin.Server/bin/Debug/net10.0/jellyfin.dll
    command: dotnet build Jellyfin.Server/Jellyfin.Server.csproj
    env:
      DOTNET_CLI_TELEMETRY_OPTOUT: "1"

services:
  server:
    environments:
      local:
        prepare: [build]
        route: true
        prerequisites:
          dotnet:
            command: command -v dotnet
            hint: Install the .NET 10 SDK (see global.json and README.md).
          ffmpeg:
            command: command -v ffmpeg
            hint: Install ffmpeg or jellyfin-ffmpeg (see README.md and .devcontainer/install-ffmpeg.sh).
        env:
          ASPNETCORE_ENVIRONMENT: Development
          DOTNET_CLI_TELEMETRY_OPTOUT: "1"
          JELLYFIN_HOSTWEBCLIENT: "false"
        command: |
          set -eu
          base="$PWD/tmp/runtree/{{ worktree.slug }}/{{ run.id }}"
          mkdir -p "$base/data" "$base/config" "$base/cache" "$base/log"
          cat > "$base/config/network.xml" <<EOF
          <?xml version="1.0" encoding="utf-8"?>
          <NetworkConfiguration xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" xmlns:xsd="http://www.w3.org/2001/XMLSchema">
            <InternalHttpPort>{{ port }}</InternalHttpPort>
            <PublicHttpPort>{{ port }}</PublicHttpPort>
            <EnableIPv4>true</EnableIPv4>
            <EnableIPv6>false</EnableIPv6>
            <EnableHttps>false</EnableHttps>
            <AutoDiscovery>false</AutoDiscovery>
            <LocalNetworkAddresses>
              <string>127.0.0.1</string>
            </LocalNetworkAddresses>
          </NetworkConfiguration>
          EOF
          exec dotnet "$PWD/Jellyfin.Server/bin/Debug/net10.0/jellyfin.dll" \
            --nowebclient \
            --nonetchange \
            --datadir "$base/data" \
            --configdir "$base/config" \
            --cachedir "$base/cache" \
            --logdir "$base/log" \
            --published-server-url "{{ origin }}"
        links:
          swagger: "{{ origin }}/api-docs/swagger/index.html"
          redoc: "{{ origin }}/api-docs/redoc/index.html"
          openapi: "{{ origin }}/api-docs/openapi.json"
        ready:
          http: "{{ origin }}/System/Info/Public"
          json:
            ProductName: "Jellyfin Server"
          timeout: 120s
        verify:
          public-info:
            http: "{{ origin }}/System/Info/Public"
            status: 200
            json:
              LocalAddress: "{{ origin }}"
              ProductName: "Jellyfin Server"
              Version:
                $nonEmpty: true
              Id:
                $nonEmpty: true
          health:
            http: "{{ origin }}/health"
            status: 200
            bodyContains: "Healthy"
          openapi:
            http: "{{ origin }}/api-docs/openapi.json"
            status: 200
            json:
              info.title: "Jellyfin API"
              openapi:
                $nonEmpty: true
```
