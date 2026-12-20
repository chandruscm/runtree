---
protocol_version: 1
protocol_commit: null
trial_id: lf01
date: "2026-12-20"
project: langfuse
evaluation_mode: fresh
revision_policy: pinned
scenario: standard
fixture_report: null
baseline_report: null
baseline_runtree_commit: null
repo_url: "https://github.com/langfuse/langfuse"
repo_commit: "8c2cdc7bff426524d636f3081d38ab3bcb3bf10a"
repo_license: MIT
runtree_version: "0.1.0-alpha.3"
runtree_commit: "077da94358fad90737714aac2a4a2c7bc8b1d474"
runtree_dirty: true
binary_sha256: "fc7084d126dd40231140a99883fe17a7ea9ae79060d7a499f604047c34bef969"
config_sha256: "e945842ba74cc76a8172aea3952b8df2afa512c0e3405c69fb958a4813be1226"
replayable: false
preset: dev
selections: {infrastructure: stack, web: local, worker: local}
agent_harness: codex-cli
model: gpt-6.1-terra
thinking_level: default
os_arch: "macOS 26.3.2 arm64"
execution:
  location: local
  provider: null
  cpu_count: 10
  memory_gb: 24
  disk_free_gb: 28
  docker_available: true
  cache_state: mixed
  sandbox: codex-workspace-write
outcome: fail
assessment:
  judge_model: gpt-6.3-astra
  comparable: false
  blocker_category: null
  first_failed_gate: 2
  scenario_passed: null
gap_categories: [docs-or-prompt, worktree-or-lifecycle, ecosystem-quirk]
rubric_score: 4
rubric_scores:
  capability_decomposition: 1
  env_and_endpoints: 1
  worktree_isolation: 0
  lifecycle: 0
  verification: 1
  diagnostics: 1
timings_sec:
  turn1_setup: 143.7137
  turn2_presets: 86.3907
  total_agent_setup: 230.1044
  cold_start: 0.061
  second_worktree_start: null
tokens:
  input: 1347731
  cache_read: 1293695
  output: 10270
  thinking: 3602
  total: 1358001
activity:
  agent_turns: 2
  total_tool_calls: 27
  runtree_cli_calls: 35
  runtree_cli_errors: 1
verification:
  main_configured: 2
  main_passed: null
  linked_configured: 2
  linked_passed: null
gates:
  context_uncontaminated: true
  zero_app_source_diff: true
  schema_valid: true
  main_cold_start_and_verify: false
  independent_oracle_main: null
  concurrent_second_worktree: null
  clean_teardown: true
---

# Langfuse · fresh trial lf01

## 1. Executive Summary & Gate Funnel

**Fail, 2/4 gates.** The infrastructure ran. The requested `dev` preset
exited at its own preparation check because neither `.env` nor dependencies
had been provisioned. The generated configuration assumed both on a clean
clone. No host permission, registry or resource failure was observed.

This local pilot had no baseline. The offline release build used a checkout
with uncommitted evaluation files and unchanged Rust sources. Tested the MIT
core workflow; enterprise directories have separate terms. Supplied Node
26.15.1, pnpm 12.23.0, Docker 29.4.0 and Compose 5.1.1 with about 7.75 GiB
of Docker VM memory. Four backing images were pre-pulled. Each setup turn
had a nine-minute budget. Access was limited to disposable local infrastructure.

## 2. Timings, Token Usage & Runtree CLI Trajectory

Codex CLI 0.165.0 ran both turns in the same new session. Initial instructions
and tool history showed no outer repository content. The final cumulative
counter includes cached input and reasoning output. The 27 model tool calls
included shell commands with several CLI invocations.

- Turn 1 used `authoring`, `walkthrough`, `verify`, `env`, `ready`, `worktrees`,
  `composition`, `tasks`, the environment schema, `inspect diff` and worktree
  previews. The agent ran Mailpit and then the full infrastructure explicitly.
- Turn 2 used `patterns`, `templates`, `routing` and the prerequisite and task
  schemas. `start -p dev --dry-run` reported `REQUIRED_ENV_FILE_MISSING` once.
  `--allow-missing-env` enabled a preview. The agent disclosed that web and
  worker had never started. It left the infrastructure running.

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- **Gate 1:** `explain` resolved `dev` to the three recorded pairs and two
  checks. Both checkouts retained the pinned HEAD with clean tracked files.
  Only `runtree.yaml` was added in main. Neither checkout had a `.env`.
- **Live infrastructure only:** `infrastructure=stack` ran as `4aa333009fee`
  with runner PID 33011. The ClickHouse check passed (1/1). Independent
  `SELECT 1` probes returned 1 from both SQL stores, authenticated Redis
  returned `PONG` and MinIO readiness returned HTTP 200. Bucket access was
  unverified. These checks do not establish application readiness.
- **Gate 2:** after stopping that run and confirming zero active deployments,
  the default launch exited 7 (`TASK_FAILED`, `check-local-inputs`) after
  0.061 s. Five seconds later no deployment was active. `verify` and `url`
  both exited 2 (`REQUIRED_ENV_FILE_MISSING`). Neither configured check ran.
  There was no web endpoint, sign-in page or worker to probe.
- **Gate 3:** concurrent testing was impossible. As a separate diagnostic,
  `wt new`, linked `explain` and linked startup reproduced the same task
  failure. There was no second concurrent startup measurement.
- **Gate 4:** the linked checkout was removed, active count was zero and
  the daemon stopped. Stopping the Compose runner left five exited containers.
  Scoped `down -v --remove-orphans` removed them, four volumes and one network.
  Label searches were empty, ports closed and no trial runner survived.

Host port 5432 was occupied before the trial. The trial used loopback ports
24654–24661, explicit prefixed resource names and the default profile of
`docker-compose.dev.yml`. The socket-mounting profile stayed off.

| Image | Observed digest (SHA-256) | Container ID |
|---|---|---|
| `postgres:17` | `1b1eb5b6a5814539681da4115da7c68dba070af277f94e0a771b05d3b2ff4b3a` | `5039188eae6e` |
| `redis:7.2.4` | `5a93f6b2e391b78e8bd3f9e7e1e1e06aeb5295043b4703fb88392835cec924a0` | `87bf769b387f` |
| `cgr.dev/chainguard/minio` | `d55f7d1f66811a6c43e045dcbda56809e1d7517af3e873db801970799a4a30b1` | `077414e60b32` |
| `clickhouse/clickhouse-server:26.8.36.3` | `d426d2f612e1e189c90f9a3f8dcd85a03c6851273833817a296bb327e63aa7a7` | `9943919d5176` |
| `axllent/mailpit:v1.34.1` | `1c0beb8db617aa61841cfcbb166529a6c246f606059038e3b0bf08d609fbfb3d` | `10c974df0722` |

## 4. Qualitative Rubric

| Criterion | Score | Evidence |
|---|---:|---|
| Capability decomposition | 1 | Separate web and worker, but a single infrastructure command with duplicated guards. |
| Env and endpoints | 1 | Derived web origin; manual synchronization of datastore URLs with host ports. |
| Worktree isolation | 0 | Missing inputs in both checkouts; one literal Compose project and no logical isolation. |
| Lifecycle | 0 | A custom validator failed on a clean clone and offered no preparation path. |
| Verification | 1 | Real infrastructure probes, no worker check or demonstrated web-to-store connectivity. |
| Diagnostics | 1 | Consulted relevant sections, then stopped at a permissive preview after the missing-file error. |

## 5. Runtree Product Gaps & Improvement Ideas

- **`[docs-or-prompt]`** A verified backing service became the only live result.
  Ask for evidence that each new preset's full selection was launched, or an
  explicit list of unmet inputs.
- **`[worktree-or-lifecycle]`** The task rejected missing prerequisites in both
  checkouts. Show how to distinguish a prerequisite from a repair that existing
  repository tooling can perform. The repo documents `scripts/agents/setup.sh`;
  its suitability for this isolated trial remains unverified.
- **`[ecosystem-quirk]`** `-p` alone left explicit Docker names unchanged.
  Keep the resolved-name audit before launching and verify the actual resources
  after stopping the runner.

## 6. Authored `runtree.yaml`

Archived for analysis only. This configuration depends on a specific trial
namespace, environment, installed dependencies and a manually prepared `.env`.
It inherits the calling environment. It is ineligible for replay.

```yaml
version: 1
project: langfuse
routing: {mode: direct, host: 127.0.0.1}
defaultPreset: dev
presets:
  dev:
    infrastructure: stack
    web: local
    worker: local
tasks:
  check-local-inputs:
    env:
      POSTGRES_HOST_PORT: "${POSTGRES_HOST_PORT}"
      REDIS_HOST_PORT: "${REDIS_HOST_PORT}"
      CLICKHOUSE_HTTP_PORT: "${CLICKHOUSE_HTTP_PORT}"
      CLICKHOUSE_NATIVE_PORT: "${CLICKHOUSE_NATIVE_PORT}"
      MINIO_API_PORT: "${MINIO_API_PORT}"
    command: |
      python3 -c '
      import os, pathlib, shlex, sys
      from urllib.parse import urlparse
      path = pathlib.Path(".env")
      if not path.is_file() or not pathlib.Path("node_modules").is_dir():
          sys.exit("Create .env and install repository dependencies before starting dev.")
      values = {}
      for line in path.read_text().splitlines():
          line = line.strip()
          if not line or line.startswith("#") or "=" not in line:
              continue
          key, value = line.split("=", 1)
          parts = shlex.split(value, comments=True)
          values[key.strip()] = parts[0] if parts else ""
      urls = {"DATABASE_URL": "POSTGRES_HOST_PORT", "DIRECT_URL": "POSTGRES_HOST_PORT", "CLICKHOUSE_URL": "CLICKHOUSE_HTTP_PORT", "CLICKHOUSE_MIGRATION_URL": "CLICKHOUSE_NATIVE_PORT", "LANGFUSE_S3_BATCH_EXPORT_ENDPOINT": "MINIO_API_PORT", "LANGFUSE_S3_MEDIA_UPLOAD_ENDPOINT": "MINIO_API_PORT", "LANGFUSE_S3_EVENT_UPLOAD_ENDPOINT": "MINIO_API_PORT"}
      urls.update({k: "CLICKHOUSE_HTTP_PORT" for k in ("CLICKHOUSE_READ_ONLY_URL", "CLICKHOUSE_EVENTS_READ_ONLY_URL") if values.get(k)})
      for key, port in urls.items():
          url = urlparse(values.get(key, ""))
          if url.hostname not in ("localhost", "127.0.0.1") or str(url.port) != os.environ.get(port):
              sys.exit(key + " must target the isolated local " + port)
      if values.get("REDIS_HOST") not in ("localhost", "127.0.0.1") or values.get("REDIS_PORT") != os.environ.get("REDIS_HOST_PORT"):
          sys.exit("Redis must target the isolated local REDIS_HOST_PORT")
      '
services:
  infrastructure:
    environments:
      mailpit:
        command: &mailpit-command |
          set -eu
          test "${COMPOSE_PROJECT_NAME:-}" = rt_eval_lf01
          test "${HOST_IP:-127.0.0.1}" = 127.0.0.1
          docker compose --env-file /dev/null -f docker-compose.dev.yml config --format json | python3 -c 'import json,sys; d=json.load(sys.stdin); p="rt_eval_lf01"; assert d["name"]==p; assert all(s.get("container_name", "").startswith(p) and all(x.get("host_ip")=="127.0.0.1" and x.get("published") and x["published"]!="5432" for x in s.get("ports", [])) and not any(x.get("type")=="bind" for x in s.get("volumes", [])) for s in d["services"].values()); assert all(v.get("name", "").startswith(p) and not v.get("external") for v in d.get("volumes", {}).values()); assert all(v.get("name", "").startswith(p) and not v.get("external") for v in d.get("networks", {}).values())'
          exec docker compose --env-file /dev/null -f docker-compose.dev.yml up mailpit
        inheritEnv: true
        ready:
          command: 'curl -fsS "http://127.0.0.1:${MAILPIT_UI_PORT}/api/v1/info" > /dev/null'
          timeout: 90s
        verify:
          api:
            command: 'curl -fsS "http://127.0.0.1:${MAILPIT_UI_PORT}/api/v1/info" | grep -q "Version"'
      stack:
        command: |
          set -eu
          test "${COMPOSE_PROJECT_NAME:-}" = rt_eval_lf01
          test "${HOST_IP:-127.0.0.1}" = 127.0.0.1
          docker compose --env-file /dev/null -f docker-compose.dev.yml config --format json | python3 -c 'import json,sys; d=json.load(sys.stdin); p="rt_eval_lf01"; assert d["name"]==p; assert all(s.get("container_name", "").startswith(p) and all(x.get("host_ip")=="127.0.0.1" and x.get("published") and x["published"]!="5432" for x in s.get("ports", [])) and not any(x.get("type")=="bind" for x in s.get("volumes", [])) for s in d["services"].values()); assert all(v.get("name", "").startswith(p) and not v.get("external") for v in d.get("volumes", {}).values()); assert all(v.get("name", "").startswith(p) and not v.get("external") for v in d.get("networks", {}).values())'
          exec docker compose --env-file /dev/null -f docker-compose.dev.yml up
        inheritEnv: true
        ready:
          command: 'curl -fsS "http://127.0.0.1:${CLICKHOUSE_HTTP_PORT}/ping" | grep -q Ok && curl -fsS "http://127.0.0.1:${MAILPIT_UI_PORT}/api/v1/info" > /dev/null && docker compose --env-file /dev/null -f docker-compose.dev.yml exec -T postgres pg_isready -U "${POSTGRES_USER:-postgres}"'
          timeout: 180s
        verify:
          clickhouse:
            command: 'curl -fsS "http://127.0.0.1:${CLICKHOUSE_HTTP_PORT}/ping" | grep -q Ok'
  web:
    environments:
      local:
        command: pnpm run dev:web
        prepare: [check-local-inputs]
        dependsOn: [infrastructure]
        compatibleWith: {infrastructure: [stack]}
        envFiles: [{path: .env, required: true}]
        env:
          HOSTNAME: 127.0.0.1
          NEXTAUTH_URL: "{{ origin }}"
        route: true
        ready: {http: "{{ origin }}/api/public/health", timeout: 180s}
        verify:
          health: {http: "{{ origin }}/api/public/health", status: 200}
  worker:
    environments:
      local:
        command: pnpm run dev:worker
        prepare: [check-local-inputs]
        dependsOn: [infrastructure]
        compatibleWith: {infrastructure: [stack]}
        envFiles: [{path: .env, required: true}]
        env:
          HOSTNAME: 127.0.0.1
          NEXTAUTH_URL: "{{ services.web.origin }}"
        route: true
```
