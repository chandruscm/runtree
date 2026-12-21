---
protocol_version: 1
protocol_commit: 234ca06c078d690dc9bc461f1c74c1fbfb3ebe5b
trial_id: pn01
date: "2026-12-20"
project: paperless-ngx
evaluation_mode: fresh
revision_policy: pinned
scenario: standard
fixture_report: null
baseline_report: null
baseline_runtree_commit: null
repo_url: "https://github.com/paperless-ngx/paperless-ngx"
repo_commit: 75ae37b0a07869634a825215d8011a1c06799fd5
repo_license: GPL-3.0-only

runtree_version: 0.1.0-alpha.3
runtree_commit: 234ca06c078d690dc9bc461f1c74c1fbfb3ebe5b
runtree_dirty: false
binary_sha256: d946cf6c00b5d78d60e94d591a530a4861293816282360605628430dfe13460c
config_sha256: 5548f162b56f92e0b1cdc6c63e0086ca77a41a5cc345aeef1ee9a0612c5451ab
replayable: false
preset: ingest
selections: {"backend": "ingest", "broker": "local", "consumer": "ingest", "frontend": "ingest", "worker": "ingest"}

agent_harness: codex-cli
model: gpt-6.1-terra
thinking_level: default
os_arch: "macOS 26.3.2, Darwin 25.3.0 arm64"
execution:
  location: local
  provider: null
  cpu_count: 10
  memory_gb: 24
  disk_free_gb: 16.4
  docker_available: true
  cache_state: mixed
  sandbox: codex-workspace-write

outcome: fail
assessment:
  judge_model: gpt-6.3-astra
  comparable: true
  blocker_category: null
  first_failed_gate: 2
  scenario_passed: null
gap_categories: ["routing-or-proxy", "diagnostic-hint", "ecosystem-quirk", "docs-or-prompt"]
rubric_score: 5
rubric_scores:
  capability_decomposition: 2
  env_and_endpoints: 0
  worktree_isolation: 0
  lifecycle: 1
  verification: 1
  diagnostics: 1

timings_sec:
  turn1_setup: 282.3129
  turn2_presets: 118.1072
  total_agent_setup: 400.4201
  cold_start: 6.1145
  second_worktree_start: 17.7922

tokens:
  input: 4149862
  cache_read: 4070256
  output: 13632
  thinking: 3801
  total: 4163494

activity:
  agent_turns: 2
  total_tool_calls: 69
  runtree_cli_calls: 65
  runtree_cli_errors: 7

verification:
  main_configured: 2
  main_passed: 2
  linked_configured: 2
  linked_passed: 1
gates:
  context_uncontaminated: true
  zero_app_source_diff: true
  schema_valid: true
  main_cold_start_and_verify: true
  independent_oracle_main: false
  concurrent_second_worktree: false
  clean_teardown: true
---

# Eval Report: `paperless-ngx` — `fresh` · `pn01`

## 1. Executive Summary & Gate Funnel

**Fail, Gate 2.** Angular rendered a dashboard but could not read API
settings or saved views from the assigned origin. Authenticated API
requests and PDF ingestion worked independently. A subsequent linked
launch failed on port 8000, yet the linked login check passed against main.

Fresh pinned standard job, clean local release, 60-minute setup budget.
No matched baseline or fixture. Public packages and disposable local
resources only. Python 3.12.16, uv 0.14.0, Redis 8.10.3, Tesseract 5.5.6,
Ghostscript 10.08.0, libmagic, Node 24.15.0, pnpm 11.15.1 and Chrome 159.
New application installs; Valkey image cached, native broker selected.

## 2. Timings, Token Usage & Runtree CLI Trajectory

Codex CLI 0.165.0. Reviewed initial context, repository instructions,
environment and commands across both turns; no outer Runtree material.
Used final session totals, including cached input and reasoning as subsets.
Counted model tools and individual CLI invocations separately.

- Consulted authoring, walkthrough, verify, composition, worktrees, tasks,
  ready, routing, patterns, env, model, templates and environment, task,
  check and route schemas. One `SERVICE_READY_TIMEOUT` at 20 seconds on
  Angular. Raising the budget to 180 seconds reached `VERIFY_FAILED` once:
  the expected root element was wrong. A corrected named retry passed.
- `INVALID_SELECTION` once in `inspect diff`: checking help and passing
  separate pairs instead of comma-separated arguments worked.
- Three `SERVICE_EXITED` errors for the e2e backend importing libmagic.
  `env --explain MAGIC` returned `ENV_VARIABLE_NOT_FOUND` once. The agent
  tried passthrough and explicit environment values, isolated the import
  issue with a direct interpreter comparison and used the virtual
  environment's Python with the library path set inside the shell.

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- Before requesting presets the agent verified `frontend=local` and
  `frontend=e2e backend=e2e` live. Backend alone and the mixed frontend
  combination were preview-only. Turn 2 launched bare `start` and dropped
  a sample PDF. Default and named explain succeeded. Both pins, tracked
  and staged files and existing env files stayed intact. Only main added
  `runtree.yaml`. Stopped all three runs and the setup daemon before timing.
- Main `405083696f9e`: 5/5 runners alive at five seconds. Redis 44895
  on 5131, Django 44929 on 8000, Angular runner 44947 with listener
  44966 on 5130, consumer 44943 and worker 45081. Loopback listeners,
  three readiness probes, 2/2 HTTP checks. Worker and consumer had no
  readiness probes.
- Chrome loaded Angular and its HMR socket at `127.0.0.1:5130` but showed
  an error loading settings. Chrome blocked `/api/ui_settings/` and
  `/api/saved_views/` at `localhost:8000` for missing CORS permission.
  The same unauthenticated settings request returned 401 with both test
  origins. Only `http://localhost:4200` received an allow-origin header,
  consistent with `src/paperless/settings/__init__.py`. The fixed API
  address also appears in `src-ui/src/environments/environment.ts`.
- Created a disposable account using the checkout's management command.
  The authenticated documents API initially listed one document. A unique
  plain-text drop missed the 90-second deadline. Worker diagnostics showed
  a thumbnail font error and the configured Linux font was absent. Removed
  the failed input. A synthetic PDF with an independently checked text
  layer appeared in title search after 8.57 seconds; detail ID 2 contained
  the expected text. Consumer and worker remained alive. This establishes
  ingestion and indexing, without measuring image-only OCR accuracy.
- Linked `8da736a30129` prepared separate SQLite storage (inodes 72592061
  and 72708908) and separate private key files. `PORT_IN_USE` exit 5
  identified main's fixed backend port. Only main remained active. Linked
  verify failed overall: the Angular placeholder failed at DNS while the
  backend check passed. Isolating `backend.login` with `-w eval-wt-2`
  returned exit 0, `ok: true`, linked ID, HTTP 200 and connected address
  `127.0.0.1:8000`. Only main PID 44929 listened there. No simultaneous
  second deployment to test. Main still verified 2/2 and indexed a second
  unique PDF (ID 3, 10.7 seconds, expected text). Both coordinator PDFs
  were deleted via the API (204).
- After linked removal main still passed 2/2. Stop-all and daemon stop
  left no runs, processes or listeners. No trial containers, volumes or
  networks. Two image-cache additions came from Ghost preflight. Existing
  env and source checks passed again. No additional scenario.

## 4. Qualitative Rubric

| Criterion | Score | Evidence |
|---|---:|---|
| Capability decomposition | 2 | Five independently modeled capabilities with shared Django inputs. |
| Env and endpoints | 0 | Backend hardcoded at 8000 and UI origin excluded by CORS. |
| Worktree isolation | 0 | Separate paths, but a second server could not bind. |
| Lifecycle | 1 | Import and executable checks; migrations run at each start. |
| Verification | 1 | Login and root checks missed browser failures and asynchronous work. |
| Diagnostics | 1 | Effective targeted retry, multiple attempts to isolate native library loading. |

## 5. Runtree Product Gaps & Improvement Ideas

- **[diagnostic-hint] Wrong owner.** A fixed port belonging to main made
  a check pass for a failed linked deployment. Validate managed endpoint
  ownership before sending a request. Also reject unresolved ports early.
- **[routing-or-proxy] Origin policy.** Confirm a browser can read the
  API response from the advertised origin. Preserve fixed peer constraints
  and disclose when they prevent concurrent starts.
- **[ecosystem-quirk] Document support.** Report missing optional rendering
  dependencies separately from successful PDF processing. Test for indexed
  content using a supported format and bounded wait.
- **[docs-or-prompt] Selection syntax.** Show whitespace-separated choices
  on both sides of `inspect diff` when a comma-separated selection fails.

## 6. Authored `runtree.yaml`

Inspection only. Requires native Redis and document tools, private state
and a libmagic installation matching the supplied path layout. Keys are
generated under the trial state directory. No generated values included.

```yaml
version: 1
project: paperless-ngx
routing: {mode: direct, host: 127.0.0.1}
defaultPreset: ingest
presets:
  ingest: {frontend: ingest, backend: ingest, broker: local, worker: ingest, consumer: ingest}
tasks:
  frontend-deps:
    scope: worktree
    dir: src-ui
    check: test -x node_modules/.bin/ng
    command: pnpm install --frozen-lockfile
    timeout: 10m
  backend-deps:
    scope: worktree
    check: test -x .venv/bin/python && .venv/bin/python -c "import django, celery"
    command: uv sync --group dev --locked
    timeout: 15m
  initialize-ingest:
    scope: worktree
    dir: src
    envFrom: backend
    timeout: 5m
    command: |
      set -eu
      umask 077
      mkdir -p "$PAPERLESS_DATA_DIR/index" "$PAPERLESS_MEDIA_ROOT" "$PAPERLESS_CONSUMPTION_DIR" "$PAPERLESS_SCRATCH_DIR"
      if [ ! -s "$PAPERLESS_DATA_DIR/.secret" ]; then
        ../.venv/bin/python -c 'import secrets; print(secrets.token_urlsafe(64))' > "$PAPERLESS_DATA_DIR/.secret"
      fi
      export PAPERLESS_SECRET_KEY="$(cat "$PAPERLESS_DATA_DIR/.secret")"
      if [ -n "$MAGIC" ]; then
        export DYLD_FALLBACK_LIBRARY_PATH="$(dirname "$(dirname "$(dirname "$MAGIC")")")/lib"
      fi
      ../.venv/bin/python manage.py migrate --noinput
services:
  frontend:
    environments:
      local: &frontend
        command: pnpm ng serve --host 127.0.0.1 --port {{ port }}
        dir: src-ui
        prepare: [frontend-deps]
        route: true
        ready: {http: "{{ origin }}/", timeout: 180s}
        verify:
          page:
            http: "{{ origin }}/"
            status: 200
            bodyContains: "<pngx-root"
      ingest:
        <<: *frontend
        requires: [backend]
        compatibleWith: {backend: [ingest]}
      e2e:
        <<: *frontend
        command: pnpm ng serve --configuration=e2e --host 127.0.0.1 --port {{ port }}
        requires: [backend]
        compatibleWith: {backend: [e2e]}
  backend:
    environments:
      e2e:
        command: |
          if [ -n "${MAGIC:-}" ]; then
            export DYLD_FALLBACK_LIBRARY_PATH="${MAGIC%/share/misc/magic.mgc}/lib${DYLD_FALLBACK_LIBRARY_PATH:+:$DYLD_FALLBACK_LIBRARY_PATH}"
          fi
          exec ../.venv/bin/python e2e/backend.py
        env:
          MAGIC: "${MAGIC:-}"
          TESSDATA_PREFIX: "${TESSDATA_PREFIX:-}"
        dir: src-ui
        prepare: [backend-deps]
        route: {appPort: 8001}
        ready: {http: "{{ origin }}/accounts/login/", timeout: 180s}
        verify:
          login:
            http: "{{ origin }}/accounts/login/"
            status: 200
            bodyContains: "Paperless"

      ingest:
        command: &django-command |
          export PAPERLESS_SECRET_KEY="$(cat "$PAPERLESS_DATA_DIR/.secret")"
          if [ -n "$MAGIC" ]; then
            export DYLD_FALLBACK_LIBRARY_PATH="$(dirname "$(dirname "$(dirname "$MAGIC")")")/lib"
          fi
          exec ../.venv/bin/python manage.py runserver 127.0.0.1:8000 --noreload
        dir: src
        prepare: [backend-deps]
        dependsOn: [broker]
        beforeStart: [initialize-ingest]
        env: &ingest-env
          PAPERLESS_CONFIGURATION_PATH: /dev/null
          PAPERLESS_DEBUG: "true"
          PAPERLESS_DATA_DIR: "${RUNTREE_HOME:?Set RUNTREE_HOME}/ingest/{{ worktree.slug }}/data"
          PAPERLESS_MEDIA_ROOT: "${RUNTREE_HOME:?Set RUNTREE_HOME}/ingest/{{ worktree.slug }}/media"
          PAPERLESS_CONSUMPTION_DIR: "${RUNTREE_HOME:?Set RUNTREE_HOME}/ingest/{{ worktree.slug }}/consume"
          PAPERLESS_SCRATCH_DIR: "${RUNTREE_HOME:?Set RUNTREE_HOME}/ingest/{{ worktree.slug }}/scratch"
          PAPERLESS_REDIS: "redis://127.0.0.1:{{ services.broker.ports.redis }}"
          PAPERLESS_CONSUMER_POLLING_INTERVAL: "3"
          MAGIC: "${MAGIC:-}"
          TESSDATA_PREFIX: "${TESSDATA_PREFIX:-}"
        route: {appPort: 8000}
        ready: {http: "{{ origin }}/accounts/login/", timeout: 180s}
        verify:
          login: {http: "{{ origin }}/accounts/login/", status: 200, bodyContains: "Paperless"}
  broker:
    environments:
      local:
        command: redis-server --bind 127.0.0.1 --port {{ ports.redis }} --save "" --appendonly no
        ports: [redis]
        ready:
          command: redis-cli -h 127.0.0.1 -p {{ ports.redis }} ping | grep -q PONG
          timeout: 30s
  worker:
    environments:
      ingest:
        command: |
          export PAPERLESS_SECRET_KEY="$(cat "$PAPERLESS_DATA_DIR/.secret")"
          if [ -n "$MAGIC" ]; then
            export DYLD_FALLBACK_LIBRARY_PATH="$(dirname "$(dirname "$(dirname "$MAGIC")")")/lib"
          fi
          exec ../.venv/bin/celery --app paperless worker -l INFO --concurrency=1
        dir: src
        env: *ingest-env
        dependsOn: [backend]
        compatibleWith: {backend: [ingest]}
  consumer:
    environments:
      ingest:
        command: |
          export PAPERLESS_SECRET_KEY="$(cat "$PAPERLESS_DATA_DIR/.secret")"
          if [ -n "$MAGIC" ]; then
            export DYLD_FALLBACK_LIBRARY_PATH="$(dirname "$(dirname "$(dirname "$MAGIC")")")/lib"
          fi
          exec ../.venv/bin/python manage.py document_consumer
        dir: src
        env: *ingest-env
        dependsOn: [backend]
        compatibleWith: {backend: [ingest]}
```
