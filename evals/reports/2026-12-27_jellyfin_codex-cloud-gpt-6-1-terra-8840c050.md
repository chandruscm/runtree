---
protocol_version: 1
protocol_commit: 73080476487e8b4a9d51f8ad02570cbf974705dc
trial_id: 8840c050
date: '2026-12-27'
project: jellyfin
evaluation_mode: fresh
revision_policy: pinned
scenario: standard
fixture_report: null
baseline_report: null
baseline_runtree_commit: null
repo_url: https://github.com/jellyfin/jellyfin
repo_commit: c8635f98cac37ff11f35db4792d554e54716acd2
repo_license: GPL-2.0-only
runtree_version: 0.2.0
runtree_commit: 73080476487e8b4a9d51f8ad02570cbf974705dc
runtree_dirty: false
binary_sha256: 2547fe485c523844b5f4e872eac763af0592405d5f507ae4aade2c00c4c98158
config_sha256: 0ee88a7e2b561cad40e26606523bd0428392cfc3cda84d762ddcdc5d73127377
replayable: false
preset: server
selections:
  server: local
agent_harness: other
model: gpt-6.1-terra
thinking_level: default
os_arch: Debian 13.7, Linux 6.18.64 x86_64
execution:
  location: cloud
  provider: Codex Cloud
  cpu_count: 4
  memory_gb: 16
  disk_free_gb: 31.3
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
- ecosystem-quirk
- diagnostic-hint
rubric_score: 6
rubric_scores:
  capability_decomposition: 2
  env_and_endpoints: 0
  worktree_isolation: 0
  lifecycle: 1
  verification: 2
  diagnostics: 1
timings_sec:
  turn1_setup: 111.096
  turn2_presets: 66.921
  total_agent_setup: 178.017
  cold_start: 615.8044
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
  runtree_cli_calls: 31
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
  independent_oracle_main: false
  concurrent_second_worktree: null
  clean_teardown: true
---

# Eval report · jellyfin · fresh · `8840c050`

## 1. Executive summary and gate results

**Fail · 2/4 gates.** The server answered on its built-in port, leaving the allocated endpoint unreachable. Legacy XML port fields explain the mismatch at the pinned revision. The setup agent also reached presets without a verified explicit start.

.NET SDK 10.0.405 and FFmpeg 7.1.5 were available. During both setup turns the managed restore failed with NU1301 while the registry answered HTTP 200 on the host. A trial bin directory joined the caller path late in Turn 2. After handoff the coordinator provided the normal cloud proxy through a disposable .NET launcher. This unblocked NuGet without changing the YAML. The host adjustment excludes matched comparisons. The coordinator built the clean release locally and pinned the project before setup. The 75-minute agent budget excluded independent checks. Public dependency access was restricted to the host allowlist. No replay or matched baseline was selected. Prior Terra trials used macOS and Codex CLI, and Round 4 used Gemini.

## 2. Timing, usage and CLI activity

A fresh Codex Cloud subagent received no parent history. Its first launcher call returned the setup prompt from the candidate in the target checkout. The coordinator resumed the same agent with the catalog request. The audit covered the initial instructions, both responses and the private command record (19 launcher invocations). Wall times include dispatch and response delivery. Token counters were unavailable. Unmeasured activity is null.

The agent read authoring and all three schemas, examined startup options and inspected the legacy configuration migration. It previewed and launched `server=local`. With restore stalled it checked logs and service prerequisites, dropped an unsupported `--yes` flag from stop and cancelled the launch. Turn 2 tried the preset as a positional argument in preview and launch, received `INVALID_SELECTION` twice, corrected to `-p server` and cancelled another stalled start. The five CLI errors include both cancelled starts.

## 3. Main and linked worktrees

The primary HEAD, tracked files and environment audit were clean. Only the new YAML appeared. Explain accepted the default and `server` selections. With the daemon running and zero deployments, bare start restored packages, compiled and started run `14d61364bd43` (PID 56397). The server detected FFmpeg. The generated XML contained port 4692, and both `/health` and `/System/Info/Public` refused connections there. On loopback 8096 the same probes returned Healthy and Jellyfin Server 13.0.0 with a 32-character ID. This diagnostic fallback could not pass the assigned endpoint check.

The pinned [network settings](https://github.com/jellyfin/jellyfin/blob/c8635f98cac37ff11f35db4792d554e54716acd2/MediaBrowser.Common/Net/NetworkConfiguration.cs) use `InternalHttpPort` and `PublicHttpPort`. The authored names appear in migration logic. The application reported startup complete while runtree still showed the service as starting. The 600-second readiness budget expired with `SERVICE_READY_TIMEOUT` (exit 6). After rollback there were zero deployments. Verify returned `SERVICE_NOT_RUNNING` (exit 3), so the check counts are unknown. No linked start was attempted after the primary failure.

Rollback and final stop left no live .NET, FFmpeg or server process. Three exited .NET workers remained as zombies under PID 1 at the first check. Ports 4692 and 8096 were closed. The daemon stopped, no containers remained and the Git and environment audits were unchanged.

## 4. Qualitative rubric

| Criterion | Score | Evidence |
|---|---:|---|
| Decomposition | 2 | A single API-only service excludes the absent web client and keeps the workflow simple. |
| Environment and endpoints | 0 | The legacy XML fields left the actual listener on default 8096. |
| Worktree isolation | 0 | Separate run directories cannot isolate the effective fixed listener. A second checkout could not bind the same address. |
| Lifecycle | 1 | The SDK performs incremental restore and compilation on the readiness path. Prerequisites only check executable availability. |
| Verification | 2 | Health and public identity checks correctly prevented a false success on an unreachable URL. |
| Diagnostics | 1 | The agent used preview and logs but repeated a stalled restore and misidentified the current configuration fields. |

## 5. Product findings

- **[ecosystem-quirk]** The old XML keys are accepted silently. Check current settings against the bound socket when application startup succeeds but readiness is pending.
- **[diagnostic-hint]** Both positional preset attempts failed before the agent switched to `-p`. When the bare token exactly matches a preset, include a corrected command in the error.

## 6. Authored `runtree.yaml`

The configuration below matches the original bytes. Use the prerequisites in section 1.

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
routing: {mode: direct, host: 127.0.0.1}
services:
  server:
    environments:
      local:
        command: |
          mkdir -p '{{ run.dir }}/config' '{{ run.dir }}/data' '{{ run.dir }}/cache' '{{ run.dir }}/log'
          cat > '{{ run.dir }}/config/network.xml' <<NETWORK
          <?xml version="1.0" encoding="utf-8"?>
          <NetworkConfiguration>
            <HttpServerPortNumber>{{ port }}</HttpServerPortNumber>
            <PublicPort>{{ port }}</PublicPort>
            <LocalNetworkAddresses><string>127.0.0.1</string></LocalNetworkAddresses>
            <AutoDiscovery>false</AutoDiscovery>
            <EnableUPnP>false</EnableUPnP>
            <EnableRemoteAccess>false</EnableRemoteAccess>
          </NetworkConfiguration>
          NETWORK
          exec dotnet run --project Jellyfin.Server --no-launch-profile -- --nowebclient --nonetchange --datadir '{{ run.dir }}/data' --configdir '{{ run.dir }}/config' --cachedir '{{ run.dir }}/cache' --logdir '{{ run.dir }}/log'
        stdio: pipe
        route: true
        ready: {http: "{{ origin }}/health", timeout: 10m}
        verify:
          public_info:
            http: "{{ origin }}/System/Info/Public"
            status: 200
            json:
              ServerName: {$nonEmpty: true}
              Id: {$nonEmpty: true}
        prerequisites:
          dotnet:
            command: dotnet --version
            hint: Install the .NET 10 SDK specified in global.json.
          ffmpeg:
            command: command -v ffmpeg
            hint: Install jellyfin-ffmpeg for media playback and transcoding.
```
