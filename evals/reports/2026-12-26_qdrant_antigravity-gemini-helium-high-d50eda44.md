---
protocol_version: 1
protocol_commit: 4256e917cce4ea0ba4825e046414f85259039c70
trial_id: "d50eda44"
date: "2026-12-26"
project: "qdrant"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: "2026-12-25_qdrant_antigravity-gemini-helium-high-89dd1261.md"
baseline_runtree_commit: "8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913"
repo_url: "https://github.com/qdrant/qdrant"
repo_commit: "f3b7a4fba9f7876d436d11018c106e1f2f14e926"
repo_license: "Apache-2.0"

runtree_version: "0.2.0"
runtree_commit: "4256e917cce4ea0ba4825e046414f85259039c70"
runtree_dirty: false
binary_sha256: "faae910abcdcc1b62faae109afccf606d5459d0f055020334a87294be73f9225"
config_sha256: "aaced56589fdea6dfec02d343ed58a9289590c37d6798d88a0e3f1771c753a4a"
replayable: false
preset: "local"
selections: {"qdrant": "local"}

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
  turn1_setup: 656.9509
  turn2_presets: 10.9204
  total_agent_setup: 667.8713
  cold_start: 0.9613
  second_worktree_start: 494.6894

tokens:
  input: 178969
  cache_read: 4157593
  output: 32345
  thinking: 16627
  total: 211314

activity:
  agent_turns: 2
  total_tool_calls: 85
  runtree_cli_calls: 35
  runtree_cli_errors: 2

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

- **Project:** Qdrant (`https://github.com/qdrant/qdrant` @ `f3b7a4fba9f7876d436d11018c106e1f2f14e926`, Apache-2.0, Tier 3)
- **Baseline:** Round 3 [`89dd1261`](2026-12-25_qdrant_antigravity-gemini-helium-high-89dd1261.md) (`8e6f94a`)
- **Host:** Ubuntu 24.04.5 LTS (`x86_64`), 4 vCPUs, 15.64 GiB RAM, 37 GiB free disk, Rust `1.100.0`, `libprotoc 3.21.12`
- **Phase 0 Bootstrap (untimed):** Preinstalled Rust `1.100.0`, Cargo, `protoc`, and `grpcurl`; Docker not required.

## 2. Setup Agent Execution & Audit

- **Harness / Model:** Antigravity CLI (`agy 1.6.1`), `gemini-helium-high` (`thinking_level: high`).
- **Turn 1 (`656.95s`):** Authored `runtree.yaml` modeling `qdrant` (`local`, `distributed`, `production`) and `peer`, compiled Qdrant via Cargo, verified REST and gRPC live, cleaned active runs, and deferred presets.
- **Turn 2 (`10.92s`):** Added `defaultPreset: local` (`qdrant=local`), started it live, and displayed both REST and gRPC addresses.
- **Audit (`audit_agy.py`):** Passed cleanly (`auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `0` violations). Cumulative `--conversation` token accounting: `211,314` total tokens (`178,969` input, `32,345` output, `16,627` thinking, `4,157,593` cache_read), `85` tool calls, `35` runtree CLI calls, only `2` CLI errors.
- **Organic `v0.2.0` Adoption:** Adopted BOTH `{{ worktree.dataDir }}` and `{{ run.dir }}` alongside `prepare` tasks.

## 3. Verification Gates (Gates 1–4)

- **Gate 1 (Source & Config Safety — PASS):** `git status --porcelain` showed only `?? runtree.yaml`; `git diff` empty; `explain --json` valid; `config_sha256` `aaced56589fdea6dfec02d343ed58a9289590c37d6798d88a0e3f1771c753a4a`.
- **Gate 2 (Main Cold Start & Independent Oracle — PASS):** After `stop --all` and `daemon stop`, cold start succeeded in `0.9613s` (run `639012cc4106`: REST `http://127.0.0.1:5856`, gRPC `127.0.0.1:5857`, PID `1734348`). `verify --json` passed `5/5` including `qdrant.grpc-health`. Independent oracle confirmed `/readyz` HTTP 200, created 2D Cosine collection `eval_col`, upserted point `id: 1` via REST (`tag: MAIN_POINT_d50eda44`), and retrieved it over gRPC via `grpcurl`.
- **Gate 3 (Concurrent Linked Worktree — PASS):** `wt new eval-wt-2` + `start -w eval-wt-2` compiled Qdrant in `eval-wt-2` and started cleanly in `494.6894s` (run `bbd1df4da3e3`: REST `http://127.0.0.1:5858`, gRPC `127.0.0.1:5859`, PID `1770231`). Both runs passed `5/5` verify checks simultaneously. Created the **same** collection name `eval_col` in `eval-wt-2` with `tag: WT2_POINT_d50eda44` and verified simultaneous gRPC retrieval returned `MAIN_POINT_d50eda44` on `5857` and `WT2_POINT_d50eda44` on `5859`. Both checkouts remained git-clean.
- **Gate 4 (Clean Teardown — PASS):** `wt rm eval-wt-2 --force`, `stop --all`, and `daemon stop` left zero surviving trial PIDs or listeners.

## 4. Non-Gating `v0.2.0` `runtree ci` Smoke Probe

- `runtree ci --json` passed in `1.50s` (`exitCode: 0`, `startupDurationMs: 633`, `verifyDurationMs: 35`, `5/5` checks including `qdrant.grpc-health`).

## 5. Product Findings & Gaps

1. **Strong `v0.2.0` organic adoption:** Setup Agent naturally combined `{{ worktree.dataDir }}` and `{{ run.dir }}` with only `2` CLI errors and `1.50s` `runtree ci` verification.
2. **Linux `ProcessTreeSampler` per-TID `rssBytes` overcount (`observability`):** `status` reported `3.22 GB` (`main`, 23 procs) and `2.55 GB` (`eval-wt-2`, 22 procs) for idle single-node Qdrant processes.

### Rubric Justification (12/12)
- **Capability decomposition (2/2):** Modeled `qdrant` (`local`/`distributed`/`production`), `peer`, and `defaultPreset: local`.
- **Env & endpoints (2/2):** Dynamic REST + gRPC port pairs cleanly exported and surfaced.
- **Worktree isolation (2/2):** Complete storage isolation verified via identical collection names over simultaneous gRPC queries.
- **Lifecycle (2/2):** Clean Cargo build task, clean teardown, and `1.50s` `runtree ci`.
- **Verification (2/2):** 5 checks spanning REST readiness, collections, cluster state, and gRPC health.
- **Diagnostics (2/2):** Clear links, readiness probes, and structured logs.

## 6. Authored `runtree.yaml`

Verbatim secret-free `runtree.yaml` authored by the Setup Agent (SHA-256 verified against `config_sha256`). Replay requires Rust/Cargo, `protoc`, and optional `grpcurl`.

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: qdrant

routing:
  mode: direct
  host: 127.0.0.1

defaultPreset: local

presets:
  local:
    qdrant: local

notes:
  - Build task `build-qdrant` compiles the debug binary (`cargo build --bin qdrant`), matching CLAUDE.md guidance to avoid slow fat-LTO `--release` builds locally.
  - Docker Compose clusters (`tools/compose/docker-compose.yaml`, `tests/consensus_tests/docker-compose.yaml`, `tests/e2e_tests/test_data/tls-compose.yaml`) are not wrapped because they rely on prebuilt/unpulled images, fixed host ports (6333-6534), container `0.0.0.0` binds, or external TLS cert generation. Use `qdrant=distributed peer=local` for an isolated local 2-node Raft cluster.
  - Qdrant Web UI (`./static`) is absent until fetched from the separate `qdrant-web-ui` repo via `./tools/sync-web-ui.sh`; qdrant logs a warning and serves the REST/gRPC APIs normally without it.
  - Qdrant Edge (`lib/edge`) is an embeddable library with no server process.
  - Distributed Raft nodes (`qdrant=distributed`, `peer=local`) store state under `{{ run.dir }}` so persisted consensus peer URIs never collide with newly allocated dynamic p2p ports across runs.

prerequisites:
  cargo:
    command: command -v cargo
    hint: Install the Rust toolchain via rustup (see docs/DEVELOPMENT.md).
  protoc:
    command: command -v protoc
    hint: Install Protocol Buffers compiler `protoc` (required by lib/api build.rs; see docs/DEVELOPMENT.md).
  grpcurl:
    command: command -v grpcurl
    required: false
    hint: Optional tool used by the `grpc-health` verify check to probe `grpc.health.v1.Health/Check`.

tasks:
  build-qdrant:
    scope: worktree
    timeout: 20m
    check:
      command: test -x ./target/debug/qdrant
    command: cargo build --bin qdrant

x-qdrant-common-verify: &qdrant-common-verify
  root:
    http: "{{ origin }}/"
    status: 200
    json:
      title: "qdrant - vector search engine"
      version: {"$nonEmpty": true}
  readyz:
    http: "{{ origin }}/readyz"
    status: 200
    bodyContains: "all shards are ready"
  grpc-health:
    command: grpcurl -plaintext 127.0.0.1:{{ ports.grpc }} grpc.health.v1.Health/Check
    timeout: 15s

x-qdrant-open-verify: &qdrant-open-verify
  <<: *qdrant-common-verify
  collections:
    http: "{{ origin }}/collections"
    status: 200
    json:
      status: "ok"
      result.collections: {"$exists": true}
  cluster-disabled:
    http: "{{ origin }}/cluster"
    status: 200
    json:
      status: "ok"
      result.status: "disabled"

services:
  qdrant:
    environments:
      local:
        prepare: [build-qdrant]
        command: ./target/debug/qdrant --disable-telemetry
        route: true
        ports: [grpc]
        env:
          RUN_MODE: development
          QDRANT__SERVICE__HOST: "127.0.0.1"
          QDRANT__SERVICE__HTTP_PORT: "{{ port }}"
          QDRANT__SERVICE__GRPC_PORT: "{{ ports.grpc }}"
          QDRANT__STORAGE__STORAGE_PATH: "{{ worktree.dataDir }}/qdrant-local/storage"
          QDRANT__STORAGE__SNAPSHOTS_PATH: "{{ worktree.dataDir }}/qdrant-local/snapshots"
          QDRANT__AUDIT__DIR: "{{ worktree.dataDir }}/qdrant-local/audit"
          QDRANT_INIT_FILE_PATH: "{{ worktree.dataDir }}/qdrant-local.initialized"
          QDRANT__TELEMETRY_DISABLED: "true"
        ready:
          http: "{{ origin }}/readyz"
          timeout: 60s
        links:
          collections: "{{ origin }}/collections"
          metrics: "{{ origin }}/metrics"
        verify: *qdrant-open-verify

      distributed:
        prepare: [build-qdrant]
        command: ./target/debug/qdrant --disable-telemetry --uri "http://127.0.0.1:{{ ports.p2p }}"
        route: true
        ports: [grpc, p2p]
        env:
          RUN_MODE: development
          QDRANT__SERVICE__HOST: "127.0.0.1"
          QDRANT__SERVICE__HTTP_PORT: "{{ port }}"
          QDRANT__SERVICE__GRPC_PORT: "{{ ports.grpc }}"
          QDRANT__CLUSTER__ENABLED: "true"
          QDRANT__CLUSTER__P2P__HOST: "127.0.0.1"
          QDRANT__CLUSTER__P2P__PORT: "{{ ports.p2p }}"
          QDRANT__STORAGE__STORAGE_PATH: "{{ run.dir }}/qdrant-distributed/storage"
          QDRANT__STORAGE__SNAPSHOTS_PATH: "{{ run.dir }}/qdrant-distributed/snapshots"
          QDRANT__AUDIT__DIR: "{{ run.dir }}/qdrant-distributed/audit"
          QDRANT_INIT_FILE_PATH: "{{ run.dir }}/qdrant-distributed.initialized"
          QDRANT__TELEMETRY_DISABLED: "true"
        ready:
          http: "{{ origin }}/readyz"
          timeout: 60s
        links:
          cluster: "{{ origin }}/cluster"
          collections: "{{ origin }}/collections"
          metrics: "{{ origin }}/metrics"
        verify:
          <<: *qdrant-common-verify
          collections:
            http: "{{ origin }}/collections"
            status: 200
            json:
              status: "ok"
              result.collections: {"$exists": true}
          cluster-enabled:
            http: "{{ origin }}/cluster"
            status: 200
            json:
              status: "ok"
              result.status: "enabled"
              result.raft_info.is_voter: true
              result.raft_info.leader: {"$ne": null}

      production:
        prepare: [build-qdrant]
        command: ./target/debug/qdrant --disable-telemetry
        route: true
        ports: [grpc]
        env:
          RUN_MODE: production
          QDRANT__SERVICE__HOST: "127.0.0.1"
          QDRANT__SERVICE__HTTP_PORT: "{{ port }}"
          QDRANT__SERVICE__GRPC_PORT: "{{ ports.grpc }}"
          QDRANT__STORAGE__STORAGE_PATH: "{{ worktree.dataDir }}/qdrant-production/storage"
          QDRANT__STORAGE__SNAPSHOTS_PATH: "{{ worktree.dataDir }}/qdrant-production/snapshots"
          QDRANT_INIT_FILE_PATH: "{{ worktree.dataDir }}/qdrant-production.initialized"
          QDRANT__TELEMETRY_DISABLED: "true"
        ready:
          http: "{{ origin }}/readyz"
          timeout: 60s
        links:
          collections: "{{ origin }}/collections"
          metrics: "{{ origin }}/metrics"
        verify: *qdrant-open-verify

      api-key:
        prepare: [build-qdrant]
        command: ./target/debug/qdrant --disable-telemetry
        route: true
        ports: [grpc]
        envPassthrough:
          - QDRANT__SERVICE__API_KEY
          - QDRANT__SERVICE__READ_ONLY_API_KEY
        secrets:
          - QDRANT__SERVICE__API_KEY
          - QDRANT__SERVICE__READ_ONLY_API_KEY
        env:
          RUN_MODE: development
          QDRANT__SERVICE__HOST: "127.0.0.1"
          QDRANT__SERVICE__HTTP_PORT: "{{ port }}"
          QDRANT__SERVICE__GRPC_PORT: "{{ ports.grpc }}"
          QDRANT__SERVICE__API_KEY: "${QDRANT__SERVICE__API_KEY:?Set QDRANT__SERVICE__API_KEY before starting qdrant=api-key}"
          QDRANT__STORAGE__STORAGE_PATH: "{{ worktree.dataDir }}/qdrant-api-key/storage"
          QDRANT__STORAGE__SNAPSHOTS_PATH: "{{ worktree.dataDir }}/qdrant-api-key/snapshots"
          QDRANT__AUDIT__DIR: "{{ worktree.dataDir }}/qdrant-api-key/audit"
          QDRANT_INIT_FILE_PATH: "{{ worktree.dataDir }}/qdrant-api-key.initialized"
          QDRANT__TELEMETRY_DISABLED: "true"
        ready:
          http: "{{ origin }}/readyz"
          timeout: 60s
        links:
          collections: "{{ origin }}/collections"
          metrics: "{{ origin }}/metrics"
        verify:
          <<: *qdrant-common-verify
          grpc-health:
            command: |
              grpcurl -plaintext -expand-headers -H 'api-key: $${QDRANT__SERVICE__API_KEY}' 127.0.0.1:{{ ports.grpc }} grpc.health.v1.Health/Check
            timeout: 15s
          auth-required:
            http: "{{ origin }}/collections"
            status: 401
          collections-authenticated:
            http: "{{ origin }}/collections"
            headers:
              api-key: "{{ env.QDRANT__SERVICE__API_KEY }}"
            status: 200
            json:
              status: "ok"
              result.collections: {"$exists": true}

  peer:
    environments:
      local:
        prepare: [build-qdrant]
        dependsOn: [qdrant]
        compatibleWith:
          qdrant: [distributed]
        command: ./target/debug/qdrant --disable-telemetry --bootstrap "http://127.0.0.1:{{ services.qdrant.ports.p2p }}" --uri "http://127.0.0.1:{{ ports.p2p }}"
        route: true
        ports: [grpc, p2p]
        env:
          RUN_MODE: development
          QDRANT__SERVICE__HOST: "127.0.0.1"
          QDRANT__SERVICE__HTTP_PORT: "{{ port }}"
          QDRANT__SERVICE__GRPC_PORT: "{{ ports.grpc }}"
          QDRANT__CLUSTER__ENABLED: "true"
          QDRANT__CLUSTER__P2P__HOST: "127.0.0.1"
          QDRANT__CLUSTER__P2P__PORT: "{{ ports.p2p }}"
          QDRANT__STORAGE__STORAGE_PATH: "{{ run.dir }}/qdrant-peer/storage"
          QDRANT__STORAGE__SNAPSHOTS_PATH: "{{ run.dir }}/qdrant-peer/snapshots"
          QDRANT__AUDIT__DIR: "{{ run.dir }}/qdrant-peer/audit"
          QDRANT_INIT_FILE_PATH: "{{ run.dir }}/qdrant-peer.initialized"
          QDRANT__TELEMETRY_DISABLED: "true"
        ready:
          http: "{{ origin }}/readyz"
          timeout: 60s
        links:
          cluster: "{{ origin }}/cluster"
          collections: "{{ origin }}/collections"
        verify:
          <<: *qdrant-common-verify
          cluster-enabled:
            http: "{{ origin }}/cluster"
            status: 200
            json:
              status: "ok"
              result.status: "enabled"
              result.raft_info.is_voter: true
              result.raft_info.leader: {"$ne": null}

verify:
  cluster-peers:
    timeout: 30s
    command: |
      python3 - <<'PY'
      import json, sys, urllib.request
      leader_url = "{{ services.qdrant.origin }}/cluster"
      peer_url = "{{ services.peer.origin }}/cluster"
      a = json.load(urllib.request.urlopen(leader_url))["result"]
      b = json.load(urllib.request.urlopen(peer_url))["result"]
      assert a["status"] == "enabled" and b["status"] == "enabled", (a, b)
      assert len(a["peers"]) == 2 and len(b["peers"]) == 2, (a["peers"], b["peers"])
      assert set(a["peers"].keys()) == set(b["peers"].keys()), (a["peers"], b["peers"])
      assert a["raft_info"]["leader"] == b["raft_info"]["leader"], (a["raft_info"], b["raft_info"])
      PY
```
