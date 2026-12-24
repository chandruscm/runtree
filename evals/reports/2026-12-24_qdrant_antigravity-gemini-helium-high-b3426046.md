---
protocol_version: 1
protocol_commit: 4aad9050bcf03f08eb245d1edf741e80dc99aee9
trial_id: "b3426046"
date: "2026-12-24"
project: "qdrant"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: null
baseline_runtree_commit: null
repo_url: "https://github.com/qdrant/qdrant"
repo_commit: "f3b7a4fba9f7876d436d11018c106e1f2f14e926"
repo_license: "Apache-2.0"

runtree_version: "0.1.0-alpha.3"
runtree_commit: "4aad9050bcf03f08eb245d1edf741e80dc99aee9"
runtree_dirty: false
binary_sha256: "b675c530b936d4ebd6e01128e507ca3e35c7b6ceaf54b427b2cde6b0659fd208"
config_sha256: "71e0cbc04e96ebd67d2bf5e5abd2c7cd5fcb0be3d0da8ef6922c34dadbbd577f"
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
  disk_free_gb: 55.0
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
gap_categories: ["schema-ergonomics"]
rubric_score: 12
rubric_scores:
  capability_decomposition: 2
  env_and_endpoints: 2
  worktree_isolation: 2
  lifecycle: 2
  verification: 2
  diagnostics: 2

timings_sec:
  turn1_setup: 601.5517
  turn2_presets: 12.2662
  total_agent_setup: 613.8179
  cold_start: 0.6753
  second_worktree_start: 439.9369

tokens:
  input: 171522
  cache_read: 3607689
  output: 30918
  thinking: 15043
  total: 202440

activity:
  agent_turns: 2
  total_tool_calls: 86
  runtree_cli_calls: 55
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

# Eval Report: `qdrant` — `fresh` · `b3426046`

## 1. Executive Summary & Gate Funnel

- **Overall outcome and first failed assertion:** **Pass, 4/4 gates (`12/12` rubric).** Zero failed assertions. Both `main` (REST `:5893`, gRPC `:5894`) and `eval-wt-2` (REST `:5895`, gRPC `:5896`) ran concurrently on strictly loopback listeners with per-run isolated storage/snapshot/temp/audit directories, passed `4/4` `verify` checks each (including `grpcurl` `qdrant.Qdrant/HealthCheck`), returned `200 "all shards are ready"` at `/readyz`, and passed simultaneous REST 2D collection creation + tagged point upsert + `grpcurl` `qdrant.Points/Get` retrieval on the exact same collection name (`eval_vectors`) with distinct isolated payloads (`QDRANT_MAIN_TAG_101` vs `QDRANT_WT2_TAG_202`) and clean teardown.
- **Inputs:** Fresh pinned `qdrant` (`f3b7a4fba9f7876d436d11018c106e1f2f14e926`, `Apache-2.0`), standard scenario, clean release `runtree 0.1.0-alpha.3` (`4aad9050bcf03f08eb245d1edf741e80dc99aee9`, `runtree_dirty: false`). Host bootstrapped with `scripts/eval-env-setup.sh --all` plus `libprotobuf-dev` (provides `/usr/include/google/protobuf/{empty,timestamp}.proto` required by `protoc` during `lib/api/build.rs`): Rust `1.100.0`, Cargo `1.100.0`, `libprotoc 3.21.12`, `grpcurl`, CMake `3.28.3`. 30m Turn 1 / 20m Turn 2 timeout budgets.
- **Replay fixture:** None (`fresh` mode).
- **Comparison baseline:** None (`baseline_report: null`). Prior pilot `qd01` (`2026-12-20_qdrant_codex-cli-gpt-6-1-terra-qd01.md`) used macOS, dirty build `077da94`, and `codex-cli` / `gpt-6.1-terra`.
- **What Worked Smoothly:** Only `2` `runtree` CLI errors across `55` calls (`202,440` total tokens), with `444.8s` of Turn 1 spent in the initial cold Rust compile. The Setup Agent cleanly paired HTTP `route` (`QDRANT__SERVICE__HTTP_PORT`/`HOST`) with named TCP `ports: [grpc]` (and `p2p` for distributed mode), live-verified a 3-node Raft cluster (`14/14` checks) concurrently with standalone `qdrant=local` in Turn 1, and achieved `0.6753s` warm-binary cold start in Gate 2.
- **Primary Friction / Blockers:** None after installing `libprotobuf-dev` in Phase 0 (an earlier aborted attempt `d3ccb148` flagged missing `google/protobuf/empty.proto` headers because Ubuntu's `protobuf-compiler` does not pull `libprotobuf-dev` automatically; `scripts/eval-env-setup.sh` should add `libprotobuf-dev`). The only `runtree` CLI errors were top-level `x-qdrant-prereqs` / `x-qdrant-route` YAML anchor keys (`CONFIG_UNKNOWN_FIELD`).

## 2. Timings, Token Usage & runtree CLI Trajectory

- **Evidence:** Harness `Antigravity CLI (agy 1.6.1)` pinned explicitly to `--model gemini-helium-high` (`thinking_level: high`). Audited Turn 1 and Turn 2 `stream-json` NDJSON logs via `audit_agy.py`: `auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `models: ["gemini-helium-high", "gemini-helium-high"]`, `init.cwd` matched the trial clone, and `<home>/.gemini` had no `runtree` rules or skills. Token counters come from Turn 2's cumulative `result.usage` on `--conversation` resume, verified against disjoint `DONE` `step_update` sums (Turn 1: `input=159,863`, `output=29,805`, `thinking=14,635`, `cache_read=3,067,341`, `total=189,668`; Turn 2: `input=11,659`, `output=1,113`, `thinking=408`, `cache_read=540,348`, `total=12,772`; cumulative `total=202,440`). Wall-clock timings: Turn 1 `601.5517s`, Turn 2 `12.2662s`, total `613.8179s`.
- **Docs & Schema Queries Run by Agent:** Consulted `docs --section authoring`, `docs --schema RuntreeConfig`, `init --json`, `inspect`, `explain`, `doctor --services`, and `start --dry-run` across `55` estimated CLI invocations (`86` total tool calls).
- **runtree Error Codes Hit & Recovery:**
  - `CONFIG_UNKNOWN_FIELD` (steps 105 and 106, exit `2`, count: `2`) — Attempted top-level `x-qdrant-prereqs` and `x-qdrant-route` YAML anchor blocks (fourth trial in Round 2 hitting `x-*` rejection); inlined anchors under `services.qdrant.environments.local` and resolved immediately.

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- **Explicit Selection Tested:** Setup Agent live-verified `qdrant=local` (`4/4`) and 3-node Raft cluster + docs `qdrant=distributed peer-2=local peer-3=local redoc=local` (`14/14`) concurrently in Turn 1 before adding presets; `qdrant=perf` was dry-run audited.
- **Preset Tested:** `local` (`defaultPreset`: `qdrant=local`).
- **Main and linked checks:** Stopped Setup Agent's active run `f4b762550ef8` and daemon before Gate 2 (`daemon status --json` confirmed `running: false`).
  - `main` (`id: f4b762550ef8`): cold-started in `0.6753s` (`build-debug` skipped `5ms`), listening strictly on `127.0.0.1:5893` (REST) and `127.0.0.1:5894` (gRPC, PID `556452`), still running after `5s`, `verify --json` passed `4/4` (`qdrant.cluster-disabled`, `qdrant.collections`, `qdrant.grpc`, `qdrant.version`).
  - Independent oracle on `main` (`independent_oracle_main: true`): `GET http://127.0.0.1:5893/readyz` returned `200 "all shards are ready"`; `PUT /collections/eval_vectors` created a 2D Cosine collection (`status: "ok"`); `PUT /collections/eval_vectors/points?wait=true` upserted point `1` (`[0.1, 0.9]`, `tag: "QDRANT_MAIN_TAG_101"`) with `status: "completed"`; `grpcurl -plaintext -import-path lib/api/src/grpc/proto -import-path /usr/include -proto points_service.proto 127.0.0.1:5894 qdrant.Points/Get` retrieved point `1` with `tag: "QDRANT_MAIN_TAG_101"` (`1.8ms`).
  - `eval-wt-2` (`id: 0904a7907803`): `wt new eval-wt-2` + `start -w eval-wt-2` completed in `439.9369s` (`build-debug` `438.77s`, start + verify `1.17s`), listening strictly on `127.0.0.1:5895` (REST) and `127.0.0.1:5896` (gRPC, PID `590600`), `activeDeploymentCount: 2`, and `verify` passed `4/4` on **both** `main` and `eval-wt-2`.
  - Simultaneous REST + gRPC oracle on `main` + `eval-wt-2`: created the **same** collection name `eval_vectors` on `eval-wt-2` (`:5895`) and upserted point `1` with `tag: "QDRANT_WT2_TAG_202"`; simultaneous `grpcurl` `qdrant.Points/Get` queries against `127.0.0.1:5894` and `127.0.0.1:5896` returned strictly `QDRANT_MAIN_TAG_101` on `main` and `QDRANT_WT2_TAG_202` on `eval-wt-2` with zero cross-contamination; deleted `eval_vectors` via `DELETE` on both checkouts (`200`).
  - Git audits confirmed `HEAD` remained `f3b7a4fba9f7876d436d11018c106e1f2f14e926`, empty `git diff`, `?? runtree.yaml` only in `main`, and clean working tree in `eval-wt-2`.
- **Other workflows:** 3-node Raft cluster (`qdrant=distributed peer-2=local peer-3=local`) and `redoc=local` were live-verified (`14/14`) in Turn 1; `qdrant=perf` was dry-run audited.
- **Optional scenario and teardown:** Standard scenario. `wt rm eval-wt-2 --force --json`, `stop --all --json`, and `daemon stop --json` exited cleanly (`running: false`). Post-teardown `ps` and `ss -tulpn` verified zero surviving `qdrant` processes or listeners (`5893`–`5896` closed); trial workspace (including Cargo `target/`) and `RUNTREE_HOME` were removed cleanly.
- **Isolation & Sharing Observations:** Distinct run IDs (`f4b762550ef8` vs `0904a7907803`), distinct loopback REST/gRPC ports (`5893`/`5894` vs `5895`/`5896`), distinct PIDs (`556452` vs `590600`), distinct per-run storage/snapshot/temp/audit paths (`./storage/runtree/{{ run.id }}/qdrant`), and verified collection/vector isolation via gRPC.

## 4. Qualitative Rubric

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Capability Decomposition | 2 | Modeled `qdrant` (`local`, `distributed`, `perf`), `peer-2`/`peer-3` (`compatibleWith: { qdrant: [distributed] }`), and `redoc` (`local`), with `local` `defaultPreset` and evidence-backed exclusions. |
| 2 | Non-Invasive Env & Endpoint Wiring | 2 | Zero tracked diffs; dynamic `QDRANT__SERVICE__HTTP_PORT`/`HOST`, named `ports: [grpc]` and `p2p`, telemetry disabled (`--disable-telemetry` + env), and clean Raft `--bootstrap` peer wiring. |
| 3 | Worktree & State Isolation | 2 | Per-run storage, snapshot, temp, and audit directories under gitignored `./storage/runtree/{{ run.id }}` and `./snapshots/runtree/{{ run.id }}`, verified via simultaneous gRPC retrieval on identical collection names. |
| 4 | Idempotent Lifecycle Tasks & Checks | 2 | Dedicated `20m` `build-debug` (`prepare`) task keeps cold Rust builds out of `ready.timeout`, skips in `5ms` warm, and clearly documents availability-check limits. |
| 5 | Readiness & Verification Depth | 2 | Dual readiness (`http: /readyz` `"all shards are ready"` + `tcp` gRPC port) and `4/4` verify checks including real `grpcurl` `qdrant.Qdrant/HealthCheck` + `jq` version assertion (`14/14` in cluster mode). |
| 6 | Docs & Diagnostic Efficiency | 2 | Only `2` CLI errors across `55` calls (`202,440` tokens total), clean 12.3s Turn 2 showing exact REST and gRPC addresses. |

## 5. runtree Product Gaps & Improvement Ideas

- **`[schema-ergonomics]` Fourth trial hitting top-level `x-*` YAML anchor rejection (`CONFIG_UNKNOWN_FIELD`):** Steps 105–106 (`x-qdrant-prereqs`, `x-qdrant-route`) were the **only** `runtree` CLI errors in the entire trial, reinforcing the pattern already seen in `koel`, `ghost`, and `kafbat`. Ignoring top-level `x-*` extension fields (matching Docker Compose) would eliminate this recurring friction across multi-environment configs.

## 6. Authored `runtree.yaml`

Prerequisites for replay: Rust/Cargo (`1.100+`), `protoc` with well-known protobuf headers (`libprotobuf-dev` on Ubuntu), CMake/C++ toolchain, and optional `grpcurl` + `jq` for `verify.grpc` and `cluster-join`. No Docker or external secrets required.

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

tasks:
  build-debug:
    scope: worktree
    timeout: 20m
    check: test -x ./target/debug/qdrant
    command: cargo build --bin qdrant --locked
  build-perf:
    scope: worktree
    timeout: 25m
    check: test -x ./target/perf/qdrant
    command: cargo build --profile perf --bin qdrant --locked

services:
  qdrant:
    environments:
      local:
        prerequisites: &qdrant_prereqs
          cargo:
            command: command -v cargo
            hint: Install Rust via rustup (see docs/DEVELOPMENT.md).
          protoc:
            command: command -v protoc
            hint: Install protoc (protobuf-compiler) to generate gRPC stubs.
          grpcurl:
            command: command -v grpcurl
            required: false
            hint: Install grpcurl to run the gRPC HealthCheck verify step.
          jq:
            command: command -v jq
            required: false
            hint: Install jq to run gRPC and cluster JSON verify steps.
        prepare: [build-debug]
        command: ./target/debug/qdrant --disable-telemetry
        route: &qdrant_route
          portVar: QDRANT__SERVICE__HTTP_PORT
          hostVar: QDRANT__SERVICE__HOST
        ports: [grpc]
        env:
          <<: &qdrant_base_env
            RUN_MODE: development
            QDRANT__SERVICE__GRPC_PORT: "{{ ports.grpc }}"
            QDRANT__TELEMETRY_DISABLED: "true"
          QDRANT__CLUSTER__ENABLED: "false"
          QDRANT__STORAGE__STORAGE_PATH: "./storage/runtree/{{ run.id }}/qdrant"
          QDRANT__STORAGE__SNAPSHOTS_PATH: "./snapshots/runtree/{{ run.id }}/qdrant"
          QDRANT__STORAGE__TEMP_PATH: "./storage/runtree/{{ run.id }}/qdrant/tmp"
          QDRANT__AUDIT__DIR: "./storage/runtree/{{ run.id }}/qdrant/audit"
        ready: &qdrant_ready
          http: "{{ origin }}/readyz"
          bodyContains: "all shards are ready"
          tcp: "127.0.0.1:{{ ports.grpc }}"
        verify:
          <<: &qdrant_verify
            version:
              http: "{{ origin }}/"
              json:
                title: "qdrant - vector search engine"
                version: "1.20.4"
            collections:
              http: "{{ origin }}/collections"
              json:
                status: ok
                result.collections: {"$exists": true}
            grpc:
              command: >-
                grpcurl -plaintext
                -import-path lib/api/src/grpc/proto
                -proto qdrant.proto
                127.0.0.1:{{ ports.grpc }}
                qdrant.Qdrant/HealthCheck
                | jq -e '.title == "qdrant - vector search engine" and .version == "1.20.4"'
          cluster-disabled:
            http: "{{ origin }}/cluster"
            json:
              status: ok
              result.status: disabled
      distributed:
        prerequisites: *qdrant_prereqs
        prepare: [build-debug]
        command: ./target/debug/qdrant --disable-telemetry --uri http://127.0.0.1:{{ ports.p2p }}
        route: *qdrant_route
        ports: [grpc, p2p]
        env:
          <<: *qdrant_base_env
          QDRANT__CLUSTER__ENABLED: "true"
          QDRANT__CLUSTER__P2P__HOST: 127.0.0.1
          QDRANT__CLUSTER__P2P__PORT: "{{ ports.p2p }}"
          QDRANT__STORAGE__STORAGE_PATH: "./storage/runtree/{{ run.id }}/qdrant"
          QDRANT__STORAGE__SNAPSHOTS_PATH: "./snapshots/runtree/{{ run.id }}/qdrant"
          QDRANT__STORAGE__TEMP_PATH: "./storage/runtree/{{ run.id }}/qdrant/tmp"
          QDRANT__AUDIT__DIR: "./storage/runtree/{{ run.id }}/qdrant/audit"
        ready:
          http: "{{ origin }}/cluster"
          json:
            status: ok
            result.status: enabled
            result.raft_info.leader: {"$ne": null}
          tcp: "127.0.0.1:{{ ports.p2p }}"
        verify:
          <<: *qdrant_verify
          cluster:
            http: "{{ origin }}/cluster"
            json:
              status: ok
              result.status: enabled
              result.peer_id: {"$exists": true}
              result.raft_info.leader: {"$ne": null}
      perf:
        prerequisites: *qdrant_prereqs
        prepare: [build-perf]
        command: ./target/perf/qdrant --disable-telemetry
        route: *qdrant_route
        ports: [grpc]
        env:
          <<: *qdrant_base_env
          QDRANT__CLUSTER__ENABLED: "false"
          QDRANT__STORAGE__STORAGE_PATH: "./storage/runtree/{{ run.id }}/qdrant"
          QDRANT__STORAGE__SNAPSHOTS_PATH: "./snapshots/runtree/{{ run.id }}/qdrant"
          QDRANT__STORAGE__TEMP_PATH: "./storage/runtree/{{ run.id }}/qdrant/tmp"
          QDRANT__AUDIT__DIR: "./storage/runtree/{{ run.id }}/qdrant/audit"
        ready: *qdrant_ready
        verify:
          <<: *qdrant_verify
          cluster-disabled:
            http: "{{ origin }}/cluster"
            json:
              status: ok
              result.status: disabled

  peer-2:
    environments:
      local:
        prerequisites: *qdrant_prereqs
        prepare: [build-debug]
        dependsOn: [qdrant]
        compatibleWith:
          qdrant: [distributed]
        command: >-
          ./target/debug/qdrant
          --disable-telemetry
          --bootstrap http://127.0.0.1:{{ services.qdrant.ports.p2p }}
          --uri http://127.0.0.1:{{ ports.p2p }}
        route: *qdrant_route
        ports: [grpc, p2p]
        env:
          <<: *qdrant_base_env
          QDRANT__CLUSTER__ENABLED: "true"
          QDRANT__CLUSTER__P2P__HOST: 127.0.0.1
          QDRANT__CLUSTER__P2P__PORT: "{{ ports.p2p }}"
          QDRANT__STORAGE__STORAGE_PATH: "./storage/runtree/{{ run.id }}/peer-2"
          QDRANT__STORAGE__SNAPSHOTS_PATH: "./snapshots/runtree/{{ run.id }}/peer-2"
          QDRANT__STORAGE__TEMP_PATH: "./storage/runtree/{{ run.id }}/peer-2/tmp"
          QDRANT__AUDIT__DIR: "./storage/runtree/{{ run.id }}/peer-2/audit"
        ready:
          http: "{{ origin }}/cluster"
          json:
            status: ok
            result.status: enabled
            result.raft_info.leader: {"$ne": null}
          tcp: "127.0.0.1:{{ ports.p2p }}"
        verify:
          <<: *qdrant_verify
          cluster-join:
            command: >-
              curl -sf "{{ origin }}/cluster"
              | jq -e --arg bootstrap "http://127.0.0.1:{{ services.qdrant.ports.p2p }}"
              '.result.status == "enabled"
              and (.result.peers | length >= 2)
              and (.result.peers | to_entries | map(.value.uri | rtrimstr("/")) | index($bootstrap) != null)'

  peer-3:
    environments:
      local:
        prerequisites: *qdrant_prereqs
        prepare: [build-debug]
        dependsOn: [qdrant]
        compatibleWith:
          qdrant: [distributed]
        command: >-
          ./target/debug/qdrant
          --disable-telemetry
          --bootstrap http://127.0.0.1:{{ services.qdrant.ports.p2p }}
          --uri http://127.0.0.1:{{ ports.p2p }}
        route: *qdrant_route
        ports: [grpc, p2p]
        env:
          <<: *qdrant_base_env
          QDRANT__CLUSTER__ENABLED: "true"
          QDRANT__CLUSTER__P2P__HOST: 127.0.0.1
          QDRANT__CLUSTER__P2P__PORT: "{{ ports.p2p }}"
          QDRANT__STORAGE__STORAGE_PATH: "./storage/runtree/{{ run.id }}/peer-3"
          QDRANT__STORAGE__SNAPSHOTS_PATH: "./snapshots/runtree/{{ run.id }}/peer-3"
          QDRANT__STORAGE__TEMP_PATH: "./storage/runtree/{{ run.id }}/peer-3/tmp"
          QDRANT__AUDIT__DIR: "./storage/runtree/{{ run.id }}/peer-3/audit"
        ready:
          http: "{{ origin }}/cluster"
          json:
            status: ok
            result.status: enabled
            result.raft_info.leader: {"$ne": null}
          tcp: "127.0.0.1:{{ ports.p2p }}"
        verify:
          <<: *qdrant_verify
          cluster-join:
            command: >-
              curl -sf "{{ origin }}/cluster"
              | jq -e --arg bootstrap "http://127.0.0.1:{{ services.qdrant.ports.p2p }}"
              '.result.status == "enabled"
              and (.result.peers | length >= 2)
              and (.result.peers | to_entries | map(.value.uri | rtrimstr("/")) | index($bootstrap) != null)'

  redoc:
    environments:
      local:
        prerequisites:
          python3:
            command: command -v python3
            hint: Install Python 3 to serve docs/redoc locally.
        command: python3 -m http.server {{ port }} --bind 127.0.0.1 --directory docs/redoc
        route:
          path: "/?v=master"
        ready:
          http: "{{ origin }}/index.html"
          bodyContains: "redoc-container"
        verify:
          openapi:
            http: "{{ origin }}/master/openapi.json"
            json:
              info.title: "Qdrant API"
              info.version: "master"
          index:
            http: "{{ origin }}/index.html"
            bodyContains: "spec-url"
```
