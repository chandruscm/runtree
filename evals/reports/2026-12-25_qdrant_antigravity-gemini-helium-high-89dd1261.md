---
protocol_version: 1
protocol_commit: 8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913
trial_id: "89dd1261"
date: "2026-12-25"
project: "qdrant"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: "2026-12-24_qdrant_antigravity-gemini-helium-high-b3426046.md"
baseline_runtree_commit: "4aad9050bcf03f08eb245d1edf741e80dc99aee9"
repo_url: "https://github.com/qdrant/qdrant"
repo_commit: "f3b7a4fba9f7876d436d11018c106e1f2f14e926"
repo_license: "Apache-2.0"

runtree_version: "0.1.0-alpha.3"
runtree_commit: "8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913"
runtree_dirty: false
binary_sha256: "23bd84262b3a534d96774a1ea82989e5a274e77b3879dfbd585e1263cd89291e"
config_sha256: "573c25e08d744171d6749c20be1c7f7afb4bbcd2b805d02aa2e6a561c2d6a40e"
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
  disk_free_gb: 40.0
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
  turn1_setup: 661.8119
  turn2_presets: 11.6778
  total_agent_setup: 673.4897
  cold_start: 1.878
  second_worktree_start: 495.776

tokens:
  input: 160771
  cache_read: 3453988
  output: 27934
  thinking: 14434
  total: 188705

activity:
  agent_turns: 2
  total_tool_calls: 65
  runtree_cli_calls: 58
  runtree_cli_errors: 0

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

# Eval Report: `qdrant` — `fresh` · `89dd1261`

## 1. Executive Summary & Gate Funnel

- **Overall outcome and first failed assertion:** **Pass, 4/4 gates (`12/12` rubric, `0` CLI errors).** Zero failed assertions. Both `main` (`REST 127.0.0.1:4166`, `gRPC 127.0.0.1:4167`, run `cda50bb0ae5f`) and `eval-wt-2` (`REST 127.0.0.1:4168`, `gRPC 127.0.0.1:4169`, run `c8029b39226e`) ran concurrently with `/readyz` passing (`all shards are ready`), `4/4` verify checks passing, and simultaneous REST upsert + `grpcurl` `qdrant.Points/Get` retrieval on identical collection `eval_r3_vec` returning strictly isolated payloads (`main-89dd1261` vs. `wt2-89dd1261`).
- **Inputs:** Fresh pinned `qdrant` (`f3b7a4fba9f7876d436d11018c106e1f2f14e926`, Apache-2.0), standard scenario, clean release `runtree 0.1.0-alpha.3` (`8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913`, `runtree_dirty: false`). Host environment: `rustc 1.100.0`, `cargo 1.100.0`, `libprotoc 3.21.12`, `grpcurl`.
- **Replay fixture:** None (`fresh` mode).
- **Comparison baseline:** Matched against `2026-12-24_qdrant_antigravity-gemini-helium-high-b3426046.md` (`4aad9050bcf03f08eb245d1edf741e80dc99aee9`, same pinned SHA, host class, harness, model, thinking level, `local` preset). Sustained `4/4` gates and `12/12` rubric while cutting `runtree_cli_errors` to **`0`** across `58` CLI calls, cutting total tokens by **`-6.8%`** (`202,440` -> `188,705`), and completing Turn 2 in `11.68s`.
- **What Worked Smoothly:** Clean top-level `x-anchors`, `qdrant` modeled across 4 environments (`local`, `distributed`, `production`, `auth` with `secrets:`) plus Raft `peer=local` (`compatibleWith: {qdrant: [distributed]}`), separated `cargo build --bin qdrant --locked` into `prepare`, isolated storage/snapshots/audit/init-file paths per `worktree.slug`/`run.id`, and used named `ports: [grpc]`.
- **Primary Friction / Blockers:** None (`0` CLI errors across both turns).

## 2. Timings, Token Usage & runtree CLI Trajectory

- **Evidence:** Harness `Antigravity CLI (agy 1.6.1)` pinned explicitly to `--model gemini-helium-high` (`thinking_level: high`). Audited Turn 1 and Turn 2 `stream-json` NDJSON logs via `audit_agy.py`: `auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `models: ["gemini-helium-high", "gemini-helium-high"]`, `init.cwd` matched the trial clone, and `<home>/.gemini` contained zero `runtree` rules or skills. Token counters come from Turn 2's cumulative `result.usage` on `--conversation` resume, verified against disjoint `DONE` `step_update` sums (Turn 1: `input=151,210`, `output=26,844`, `thinking=14,092`, `cache_read=2,966,544`, `total=178,054`; Turn 2: `input=9,561`, `output=1,090`, `thinking=342`, `cache_read=487,444`, `total=10,651`; cumulative `total=188,705`). Wall-clock timings: Turn 1 `661.8119s`, Turn 2 `11.6778s`, total `673.4897s`.
- **Docs & Schema Queries Run by Agent:** `docs --section authoring`, `list`, `env`, `templates`, `docs --schema RuntreeConfig --fields-only`, `init --json`, `inspect`, `explain`, `doctor`, and `start --dry-run` across `58` estimated CLI calls (`65` total tool calls).
- **runtree Error Codes Hit & Recovery:** None (`0` CLI errors).

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- **Explicit Selection Tested:** `qdrant=local` (plus `distributed`, `production`, `distributed + peer=local` verified in Turn 1).
- **Preset Tested:** `local` (`defaultPreset`: `qdrant=local`).
- **Main and linked checks:** Stopped active runs and daemon (`running: false`) before cold start. Primary cold start (`runtree start --compact --json`) returned in `1.878s` (`id: cda50bb0ae5f`, `REST: http://127.0.0.1:4166`, `gRPC: 127.0.0.1:4167`, PID `1128603`, `build-qdrant` skipped, `verify: 4/4`). Concurrent `runtree wt new eval-wt-2 && runtree start -w eval-wt-2 --compact --json` completed in `495.776s` (`id: c8029b39226e`, `build-qdrant` compiled in `493.416s`, `REST: http://127.0.0.1:4168`, `gRPC: 127.0.0.1:4169`, PID `1163907`, `verify: 4/4`). Both checkouts remained clean (`git status` showed only `?? runtree.yaml` on `main` and empty on `eval-wt-2`).
- **Other workflows:** `qdrant=distributed`, `qdrant=production`, `qdrant=auth` (`secrets: [QDRANT__SERVICE__API_KEY, QDRANT__SERVICE__READ_ONLY_API_KEY]`), and Raft `peer=local` modeled cleanly.
- **Optional scenario and teardown:** `runtree wt rm eval-wt-2 --force`, `runtree stop --all`, and `runtree daemon stop` (`running: false`) left zero surviving `qdrant` PIDs or listeners.
- **Isolation & Sharing Observations:** Independent REST + gRPC oracle passed on `main` alone and simultaneously on both checkouts: `/readyz` returned `all shards are ready`, both created 2-D Dot collection `eval_r3_vec` and upserted point `id=1` with distinct tags (`main-89dd1261` vs. `wt2-89dd1261`, `status: "completed"`), and `grpcurl` `qdrant.Points/Get` against `127.0.0.1:4167` vs. `127.0.0.1:4169` using the pinned `.proto` files returned strictly each checkout's own payload with zero cross-contamination; test collections were deleted cleanly afterwards.

## 4. Qualitative Rubric

| # | Criterion | Score (`0–2`) | Evidence |
|---|---|---|---|
| 1 | Capability Decomposition | 2 | Modeled `qdrant` (`local`, `distributed`, `production`, `auth`) plus Raft `peer=local` (`compatibleWith: {qdrant: [distributed]}`) cleanly with `x-anchors`. |
| 2 | Non-Invasive Env & Endpoint Wiring | 2 | Wired `QDRANT__SERVICE__HTTP_PORT`, `QDRANT__SERVICE__HOST` (`127.0.0.1`), `QDRANT__SERVICE__GRPC_PORT`, and `secrets:` on API keys without touching tracked config files. |
| 3 | Worktree & State Isolation | 2 | Per-worktree/per-run `storage/runtree/{{ worktree.slug }}/{{ run.id }}/...` storage, snapshot, audit, and init-file paths plus distinct HTTP and named gRPC ports verified end-to-end. |
| 4 | Idempotent Lifecycle Tasks & Checks | 2 | Separated `cargo build --bin qdrant --locked` into worktree-scoped `prepare` (`timeout: 20m`, `check: test -x target/debug/qdrant`) and used `exec ./target/debug/qdrant`. |
| 5 | Readiness & Verification Depth | 2 | Readiness on `/readyz` (`all shards are ready`), `health: true`, and `4/4` verify checks (`version`, `collections`, `cluster_disabled`, `grpc_port`). |
| 6 | Docs & Diagnostic Efficiency | 2 | Zero (`0`) CLI errors across `58` CLI calls, `-6.8%` fewer tokens than Round 2, and `11.68s` Turn 2 turnaround. |

## 5. runtree Product Gaps & Improvement Ideas

No blocking or material product gaps surfaced during this trial.

## 6. Authored `runtree.yaml`

Prerequisites for replay: Rust/Cargo (tested `1.100.0`), `protoc` (tested `3.21.12`), `curl`, and `python3`. No Docker required.

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: qdrant
defaultPreset: local
presets:
  local:
    qdrant: local
routing:
  mode: direct
  host: 127.0.0.1

x-anchors:
  qdrant-route: &qdrant-route
    mode: direct
    host: 127.0.0.1
    portVar: QDRANT__SERVICE__HTTP_PORT
    hostVar: QDRANT__SERVICE__HOST
  qdrant-links: &qdrant-links
    collections: "{{ origin }}/collections"
    readyz: "{{ origin }}/readyz"
    metrics: "{{ origin }}/metrics"
  qdrant-ready: &qdrant-ready
    http: "{{ origin }}/readyz"
    bodyContains: "all shards are ready"
    interval: 1s
    timeout: 60s
  verify-version: &verify-version
    http: "{{ origin }}/"
    status: 200
    json:
      title: "qdrant - vector search engine"
      version:
        $nonEmpty: true
  verify-collections: &verify-collections
    http: "{{ origin }}/collections"
    status: 200
    json:
      status: ok
      result.collections:
        $exists: true
  verify-cluster-disabled: &verify-cluster-disabled
    http: "{{ origin }}/cluster"
    status: 200
    json:
      status: ok
      result.status: disabled
  verify-cluster-enabled: &verify-cluster-enabled
    http: "{{ origin }}/cluster"
    status: 200
    json:
      status: ok
      result.status: enabled
      result.peer_id:
        $exists: true
  verify-grpc-port: &verify-grpc-port
    command: |
      python3 -c "import socket, sys; s = socket.create_connection(('127.0.0.1', int(sys.argv[1])), 3); s.close()" "{{ ports.grpc }}"
  verify-p2p-port: &verify-p2p-port
    command: |
      python3 -c "import socket, sys; s = socket.create_connection(('127.0.0.1', int(sys.argv[1])), 3); s.close()" "{{ ports.p2p }}"

prerequisites:
  cargo:
    command: command -v cargo
    hint: Install Rust and Cargo (https://rustup.rs/).
  protoc:
    command: command -v protoc
    hint: Install Protocol Buffers compiler (protoc) required to build lib/api.
  curl:
    command: command -v curl
    hint: Install curl for HTTP verification checks.
  python3:
    command: command -v python3
    hint: Install python3 for TCP/gRPC and JSON verification checks.

tasks:
  build-qdrant:
    description: Build debug qdrant binary (availability check only; re-run manually after source changes)
    scope: worktree
    timeout: 20m
    check: test -x target/debug/qdrant
    command: cargo build --bin qdrant --locked

services:
  qdrant:
    # Primary Qdrant vector search engine server (REST + gRPC; optional Raft p2p)
    environments:
      local:
        # Standalone local development server (RUN_MODE=development, isolated storage/snapshots/audit)
        prepare: [build-qdrant]
        command: |
          mkdir -p "storage/runtree/{{ worktree.slug }}/{{ run.id }}/qdrant"
          exec ./target/debug/qdrant --disable-telemetry
        route: *qdrant-route
        ports: [grpc]
        env:
          RUN_MODE: development
          QDRANT__CLUSTER__ENABLED: "false"
          QDRANT__SERVICE__GRPC_PORT: "{{ ports.grpc }}"
          QDRANT__STORAGE__STORAGE_PATH: "storage/runtree/{{ worktree.slug }}/{{ run.id }}/qdrant/storage"
          QDRANT__STORAGE__SNAPSHOTS_PATH: "storage/runtree/{{ worktree.slug }}/{{ run.id }}/qdrant/snapshots"
          QDRANT__AUDIT__DIR: "storage/runtree/{{ worktree.slug }}/{{ run.id }}/qdrant/audit"
          QDRANT_INIT_FILE_PATH: "storage/runtree/{{ worktree.slug }}/{{ run.id }}/qdrant/.qdrant-initialized"
        links: *qdrant-links
        ready: *qdrant-ready
        health: true
        verify:
          version: *verify-version
          collections: *verify-collections
          cluster_disabled: *verify-cluster-disabled
          grpc_port: *verify-grpc-port

      distributed:
        # Distributed/Raft consensus bootstrap leader (tests/integration-tests.sh distributed)
        prepare: [build-qdrant]
        command: |
          mkdir -p "storage/runtree/{{ worktree.slug }}/{{ run.id }}/qdrant"
          exec ./target/debug/qdrant --disable-telemetry --uri "http://127.0.0.1:{{ ports.p2p }}"
        route: *qdrant-route
        ports: [grpc, p2p]
        env:
          RUN_MODE: development
          QDRANT__CLUSTER__ENABLED: "true"
          QDRANT__CLUSTER__P2P__HOST: "127.0.0.1"
          QDRANT__CLUSTER__P2P__PORT: "{{ ports.p2p }}"
          QDRANT__SERVICE__GRPC_PORT: "{{ ports.grpc }}"
          QDRANT__STORAGE__STORAGE_PATH: "storage/runtree/{{ worktree.slug }}/{{ run.id }}/qdrant/storage"
          QDRANT__STORAGE__SNAPSHOTS_PATH: "storage/runtree/{{ worktree.slug }}/{{ run.id }}/qdrant/snapshots"
          QDRANT__AUDIT__DIR: "storage/runtree/{{ worktree.slug }}/{{ run.id }}/qdrant/audit"
          QDRANT_INIT_FILE_PATH: "storage/runtree/{{ worktree.slug }}/{{ run.id }}/qdrant/.qdrant-initialized"
        links:
          <<: *qdrant-links
          cluster: "{{ origin }}/cluster"
        ready: *qdrant-ready
        health: true
        verify:
          version: *verify-version
          collections: *verify-collections
          cluster_enabled: *verify-cluster-enabled
          grpc_port: *verify-grpc-port
          p2p_port: *verify-p2p-port

      production:
        # Production config profile (RUN_MODE=production, overriding 0.0.0.0 bind back to 127.0.0.1)
        prepare: [build-qdrant]
        command: |
          mkdir -p "storage/runtree/{{ worktree.slug }}/{{ run.id }}/qdrant"
          exec ./target/debug/qdrant --disable-telemetry
        route: *qdrant-route
        ports: [grpc]
        env:
          RUN_MODE: production
          QDRANT__CLUSTER__ENABLED: "false"
          QDRANT__SERVICE__GRPC_PORT: "{{ ports.grpc }}"
          QDRANT__STORAGE__STORAGE_PATH: "storage/runtree/{{ worktree.slug }}/{{ run.id }}/qdrant/storage"
          QDRANT__STORAGE__SNAPSHOTS_PATH: "storage/runtree/{{ worktree.slug }}/{{ run.id }}/qdrant/snapshots"
          QDRANT__AUDIT__DIR: "storage/runtree/{{ worktree.slug }}/{{ run.id }}/qdrant/audit"
          QDRANT_INIT_FILE_PATH: "storage/runtree/{{ worktree.slug }}/{{ run.id }}/qdrant/.qdrant-initialized"
        links: *qdrant-links
        ready: *qdrant-ready
        health: true
        verify:
          version: *verify-version
          collections: *verify-collections
          cluster_disabled: *verify-cluster-disabled
          grpc_port: *verify-grpc-port

      auth:
        # Standalone server enforcing API key authentication (caller supplies QDRANT__SERVICE__API_KEY)
        prepare: [build-qdrant]
        command: |
          if [ -z "${QDRANT__SERVICE__API_KEY:-}" ]; then
            echo "QDRANT__SERVICE__API_KEY must be set in the caller environment for qdrant=auth" >&2
            exit 1
          fi
          mkdir -p "storage/runtree/{{ worktree.slug }}/{{ run.id }}/qdrant"
          exec ./target/debug/qdrant --disable-telemetry
        route: *qdrant-route
        ports: [grpc]
        envPassthrough:
          - QDRANT__SERVICE__API_KEY
          - QDRANT__SERVICE__READ_ONLY_API_KEY
        secrets:
          - QDRANT__SERVICE__API_KEY
          - QDRANT__SERVICE__READ_ONLY_API_KEY
        env:
          RUN_MODE: development
          QDRANT__CLUSTER__ENABLED: "false"
          QDRANT__SERVICE__GRPC_PORT: "{{ ports.grpc }}"
          QDRANT__STORAGE__STORAGE_PATH: "storage/runtree/{{ worktree.slug }}/{{ run.id }}/qdrant/storage"
          QDRANT__STORAGE__SNAPSHOTS_PATH: "storage/runtree/{{ worktree.slug }}/{{ run.id }}/qdrant/snapshots"
          QDRANT__AUDIT__DIR: "storage/runtree/{{ worktree.slug }}/{{ run.id }}/qdrant/audit"
          QDRANT_INIT_FILE_PATH: "storage/runtree/{{ worktree.slug }}/{{ run.id }}/qdrant/.qdrant-initialized"
        links:
          readyz: "{{ origin }}/readyz"
        ready: *qdrant-ready
        health: true
        verify:
          version: *verify-version
          auth_required:
            http: "{{ origin }}/collections"
            status: 401
          auth_accepted:
            command: |
              python3 -c '
              import json, os, sys, urllib.request
              req = urllib.request.Request(sys.argv[1], headers={"api-key": os.environ["QDRANT__SERVICE__API_KEY"]})
              with urllib.request.urlopen(req, timeout=10) as resp:
                  data = json.load(resp)
              assert resp.status == 200 and data.get("status") == "ok" and "collections" in data.get("result", {}), data
              ' "{{ origin }}/collections"
          grpc_port: *verify-grpc-port

  peer:
    # Secondary Raft consensus peer bootstrapping from qdrant=distributed
    environments:
      local:
        prepare: [build-qdrant]
        dependsOn: [qdrant]
        compatibleWith:
          qdrant: [distributed]
        command: |
          mkdir -p "storage/runtree/{{ worktree.slug }}/{{ run.id }}/peer"
          exec ./target/debug/qdrant --disable-telemetry --bootstrap "http://127.0.0.1:{{ services.qdrant.ports.p2p }}" --uri "http://127.0.0.1:{{ ports.p2p }}"
        route: *qdrant-route
        ports: [grpc, p2p]
        env:
          RUN_MODE: development
          QDRANT__CLUSTER__ENABLED: "true"
          QDRANT__CLUSTER__P2P__HOST: "127.0.0.1"
          QDRANT__CLUSTER__P2P__PORT: "{{ ports.p2p }}"
          QDRANT__SERVICE__GRPC_PORT: "{{ ports.grpc }}"
          QDRANT__STORAGE__STORAGE_PATH: "storage/runtree/{{ worktree.slug }}/{{ run.id }}/peer/storage"
          QDRANT__STORAGE__SNAPSHOTS_PATH: "storage/runtree/{{ worktree.slug }}/{{ run.id }}/peer/snapshots"
          QDRANT__AUDIT__DIR: "storage/runtree/{{ worktree.slug }}/{{ run.id }}/peer/audit"
          QDRANT_INIT_FILE_PATH: "storage/runtree/{{ worktree.slug }}/{{ run.id }}/peer/.qdrant-initialized"
        links:
          <<: *qdrant-links
          cluster: "{{ origin }}/cluster"
        ready: *qdrant-ready
        health: true
        verify:
          version: *verify-version
          collections: *verify-collections
          cluster_agreement:
            timeout: 30s
            command: |
              python3 -c '
              import json, sys, time, urllib.request
              peer_url, leader_url = sys.argv[1], sys.argv[2]
              deadline = time.time() + 20
              last = None
              while time.time() < deadline:
                  with urllib.request.urlopen(peer_url, timeout=5) as r:
                      p = json.load(r)["result"]
                  with urllib.request.urlopen(leader_url, timeout=5) as r:
                      l = json.load(r)["result"]
                  p_ids = set(p.get("peers", {}).keys())
                  l_ids = set(l.get("peers", {}).keys())
                  last = (p, l)
                  if p.get("status") == "enabled" and l.get("status") == "enabled" and len(p_ids) >= 2 and p_ids == l_ids:
                      sys.exit(0)
                  time.sleep(0.5)
              raise SystemExit(f"Cluster peers did not converge: {last}")
              ' "{{ origin }}/cluster" "{{ services.qdrant.origin }}/cluster"
          grpc_port: *verify-grpc-port
          p2p_port: *verify-p2p-port
```
