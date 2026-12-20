---
protocol_version: 1
protocol_commit: 7c3cc66f6fc18b1f0bbb6bedd4dc64a546bb9dae
trial_id: lc01
date: "2026-12-20"
project: librechat
evaluation_mode: fresh
revision_policy: pinned
scenario: standard
fixture_report: null
baseline_report: null
baseline_runtree_commit: null
repo_url: https://github.com/LibreChat-AI/LibreChat
repo_commit: f445c04b73675af84b80c66b4fa9c62a919620a8
repo_license: MIT

runtree_version: 0.1.0-alpha.3
runtree_commit: 7c3cc66f6fc18b1f0bbb6bedd4dc64a546bb9dae
runtree_dirty: false
binary_sha256: d946cf6c00b5d78d60e94d591a530a4861293816282360605628430dfe13460c
config_sha256: ecdf07fc81a339d9aecc0de9abc1c04d5d08a88d9cd25f347f851c74fb6f9ab0
replayable: false
preset: local
selections: {"app": "container"}

agent_harness: codex-cli
model: gpt-6.1-terra
thinking_level: default
os_arch: "macOS 26.3.2, Darwin 25.3.0 arm64"
execution:
  location: local
  provider: null
  cpu_count: 10
  memory_gb: 24
  disk_free_gb: 26.31
  docker_available: true
  cache_state: mixed
  sandbox: codex-workspace-write

outcome: partial
assessment:
  judge_model: gpt-6.3-astra
  comparable: true
  blocker_category: null
  first_failed_gate: 3
  scenario_passed: null
gap_categories: ["worktree-or-lifecycle", "diagnostic-hint", "docs-or-prompt", "ecosystem-quirk"]
rubric_score: 6
rubric_scores:
  capability_decomposition: 1
  env_and_endpoints: 2
  worktree_isolation: 0
  lifecycle: 1
  verification: 1
  diagnostics: 1

timings_sec:
  turn1_setup: 165.8018
  turn2_presets: 395.6729
  total_agent_setup: 561.4747
  cold_start: 2.14
  second_worktree_start: 3.798

tokens:
  input: 5866444
  cache_read: 5789561
  output: 18228
  thinking: 6988
  total: 5884672

activity:
  agent_turns: 2
  total_tool_calls: 88
  runtree_cli_calls: 36
  runtree_cli_errors: 6

verification:
  main_configured: 2
  main_passed: 2
  linked_configured: 2
  linked_passed: 2
gates:
  context_uncontaminated: true
  zero_app_source_diff: true
  schema_valid: true
  main_cold_start_and_verify: true
  independent_oracle_main: true
  concurrent_second_worktree: false
  clean_teardown: true
---

# Eval Report: `librechat` — `fresh` · `lc01`

## 1. Executive Summary & Gate Funnel

**Partial, Gate 3.** A working primary login stopped being reachable when
the second checkout recreated the app in the same Compose project. Both
run IDs still had live shell processes. A single MongoDB stored accounts
from both trials of the login flow.

Fresh local release build, pinned checkout, 60-minute setup budget, no
comparison or fixture. Public packages and images, loopback publications
and disposable local accounts only. No inference requests. Node 24.15.0,
Chrome 159, Docker 29.4.0 arm64 with 10 CPUs and 7.8 GiB, Compose 5.1.1.
Pre-pulled MongoDB, Meilisearch and build bases. The agent pulled the
published app during setup. Docker started with no containers. Shared
image caches and two pre-existing volumes were preserved.

## 2. Timings, Token Usage & Runtree CLI Trajectory

Codex CLI 0.165.0. Audited the fresh and resumed turns, project instructions,
environment updates and tool history. No outer Runtree materials. Used the
last cumulative session counters; cached input and reasoning are subsets.
88 model tool calls, including grouped commands. The agent consulted
authoring, walkthrough, worktrees, verify, tasks, composition, env, routing,
patterns, ready, concepts and the environment and task schemas.

- `SERVICE_EXITED` ×3: two frontend failures (missing executable, then
  module resolution). The agent installed dependencies and built workspace
  packages. `VERIFY_FAILED` ×1: a root-element assertion missed the actual
  HTML; targeting a script marker passed. One CLI argument error (exit 2)
  for top-level `--schema`; later used `docs --schema`.
- The third `SERVICE_EXITED` followed manual Compose stop. The original
  internal-only network had a healthy in-container app but no host port
  in the live network settings. While startup was outstanding `stop --id`
  returned `RUN_NOT_FOUND` ×1. The agent added a bridge for app access,
  inspected the Compose model, stopped the original stack explicitly and
  relaunched. The two temporary inspection/stop scripts outside the
  checkout were verified against the inline command and removed.

## 3. Concurrent Worktree Verification (`main` + `eval-wt-2`)

- Turn 1 verified `frontend=dev` as a shell only before asking for presets.
  Turn 2 launched `start -p local` for `app=container` and verified disposable
  API login and search availability. Bare start was exercised by the
  coordinator. The extra frontend was excluded from the requested preset.
- Both HEADs matched the pin. Tracked diffs and existing env files stayed
  clean, with only `runtree.yaml` new in main. Explain passed. Inspected
  resolved Compose configuration and live resources: the namespace was
  exclusive to the disposable trial, no privileged access, host-path mounts
  or external volumes. Only the app published a loopback port. Signing files
  were mode 0600 in the trial home. The fixed project was safe to exercise
  inside this trial but provided no separation between checkouts.
- Stopped both setup runs and their daemon. Timed main with retained volumes
  and a fresh daemon: `4b03a22424f8`, runner 78970, port 5721, container
  `23d8a020247d`. Ready after five seconds, zero container restarts and 2/2
  checks passed. Health returned 200 OK, config JSON identified LibreChat,
  and Chrome rendered the login form. The probe initially expected an email
  input type; the rendered email field is text, selected by name on retry.
  Registration and login returned 200, and the session token authenticated
  `/api/user` as that account. MongoDB had one matching record. From the
  app container Meilisearch reported 200 available.
- The linked launch returned success: `e4faf73fce9b`, runner 81831, port
  5722 and 2/2 checks. The login form, config, health, second registration,
  login, authenticated user, MongoDB lookup and search health passed there.
  Only `3b0f67bd33e8` served the app. It replaced main, changing both domain
  variables and the sole published port to 5722. Main refused connections
  on health, config and login. Main verify now failed 2/2; active status
  still listed both runners, with the updated failed verification on main.
- MongoDB `8046c965b00c` and Meilisearch `7676df75bdb7` retained the same
  IDs, named volumes `rt_eval_lc01_mongo` and `rt_eval_lc01_search`, and
  internal network `c5fcac985529`. MongoDB also had an anonymous config
  volume. Both accounts were present in that same database. App bridge
  `03808b8d8161` was reused. No repository sharing was declared.
- Both app containers reported `BUILD_COMMIT` equal to the full target SHA
  and version v0.8.9 despite the mutable tag. Observed SHA-256 image IDs:
  app `f0087e68a6abd837d240db2ffa3c5cdf435b1ce8ed6a3152fb57991fb002837f`,
  MongoDB `098862b1339f031900ca66cf8fef799e616d6324fa41b9a263f2ec899552c1ef`,
  search `8b57fc3c7f46535ddef3828df1538465ac19d892eb57c9a10da6df0880bd5856`.
- Removing the linked checkout left the three containers running on the
  linked mapping; main still failed both checks. Stop-all left zero runs
  and three exited containers. Daemon stopped. Explicit Compose
  `down -v --remove-orphans` using the same inline model removed containers,
  networks and volumes. Label queries were empty and all three inventories
  matched preflight. No trial processes or listeners remained. Final source
  audit unchanged. No extra scenario.

## 4. Qualitative Rubric

| Criterion | Score | Evidence |
|---|---:|---|
| Capability decomposition | 1 | Separate frontend, but one attached Compose command owns all three runtime capabilities. |
| Env and endpoints | 2 | Both app domains derive from the origin, the host mapping is dynamic and peers use internal DNS. |
| Worktree isolation | 0 | Main lost its publication and both accounts shared one database. |
| Lifecycle | 1 | Private signing material generated once, presence-only checks and manual dependency install. |
| Verification | 1 | Health and login HTML passed; actual authentication and datastore checks were separate. |
| Diagnostics | 1 | Targeted docs and check retry worked, but the schema lookup and attempted stop were ineffective. |

## 5. Runtree Product Gaps & Improvement Ideas

- **[worktree-or-lifecycle] Namespace ownership.** Distinguish a trial prefix
  from the identity of each isolated stack. Derive names from the intended
  owner. Recheck the first endpoint after the second launch and removal.
- **[diagnostic-hint] Pending startup.** The advertised ID was unavailable
  to stop while Compose was still attached. Provide pending-run cancellation
  guidance that preserves other owners.
- **[docs-or-prompt] Schema discovery.** Redirect top-level schema requests
  to `docs --schema`. Ask for a revision check when using published images.
- **[ecosystem-quirk] Network publication.** Compare actual host bindings
  with intended Compose ports; a successful in-container request alone
  missed the absent host mapping.

## 6. Authored `runtree.yaml`

For inspection only. This configuration fixes the trial namespace, reuses
home-relative secrets and pulls from a moving image tag. Requires an
exclusive disposable Docker project and home. No generated credentials
are included. The optional frontend assumes an existing dependency install.

```yaml
version: 1
project: librechat
routing: {mode: direct, host: 127.0.0.1}
tasks:
  packages:
    scope: worktree
    check: test -x node_modules/.bin/vite && test -f packages/data-provider/dist/index.mjs && test -f packages/client/dist/index.mjs && test -f packages/chat/dist/index.mjs
    command: |
      test -x node_modules/.bin/vite || { echo 'Install dependencies with npm ci first.' >&2; exit 1; }
      npm run build:packages
  secrets:
    scope: worktree
    check: test -f "$HOME/.runtree/librechat/app-secrets" && test -f "$HOME/.runtree/librechat/search-secrets"
    command: |
      node -e '
      const fs = require("fs"), crypto = require("crypto"), path = require("path");
      const dir = path.join(process.env.HOME, ".runtree", "librechat");
      const app = path.join(dir, "app-secrets"), search = path.join(dir, "search-secrets");
      fs.mkdirSync(dir, { recursive: true, mode: 0o700 });
      if (fs.existsSync(app) || fs.existsSync(search)) { console.error("Incomplete secret files; inspect them before retrying."); process.exit(1); }
      const key = () => crypto.randomBytes(32).toString("hex");
      const meili = key();
      fs.writeFileSync(search, "MEILI_MASTER_KEY=" + meili + "\n", { mode: 0o600, flag: "wx" });
      fs.writeFileSync(app, "MEILI_MASTER_KEY=" + meili + "\nCREDS_KEY=" + key() + "\nCREDS_IV=" + crypto.randomBytes(16).toString("hex") + "\nJWT_SECRET=" + key() + "\nJWT_REFRESH_SECRET=" + key() + "\n", { mode: 0o600, flag: "wx" });
      '
services:
  frontend:
    environments:
      dev:
        prepare: [packages]
        command: npm run frontend:dev
        route: true
        env:
          HOST: 127.0.0.1
          PORT: '{{ port }}'
        ready: {http: '{{ origin }}/'}
        verify:
          shell:
            http: '{{ origin }}/'
            status: 200
            bodyContains: 'src="/src/main.jsx"'
  app:
    environments:
      container:
        prepare: [secrets]
        command: |
          docker compose -p rt_eval_lc01 -f - up --no-build <<'COMPOSE'
          services:
            app:
              image: registry.librechat.ai/librechat-ai/librechat-dev:latest
              env_file: ["${HOME}/.runtree/librechat/app-secrets"]
              ports: ["127.0.0.1:{{ port }}:3080"]
              environment:
                HOST: 0.0.0.0
                PORT: 3080
                MONGO_URI: mongodb://mongodb:27017/LibreChat
                MEILI_HOST: http://search:7700
                SEARCH: 'true'
                MEILI_NO_ANALYTICS: 'true'
                DOMAIN_CLIENT: "${DOMAIN_CLIENT}"
                DOMAIN_SERVER: "${DOMAIN_SERVER}"
                SCHEDULES_SINGLE_PROCESS: 'true'
                ALLOW_EMAIL_LOGIN: 'true'
                ALLOW_REGISTRATION: 'true'
                ALLOW_UNVERIFIED_EMAIL_LOGIN: 'true'
              depends_on:
                - mongodb
                - search
              networks: [local, access]
            mongodb:
              image: mongo:8.0.20
              command: [mongod, --noauth, --bind_ip_all]
              volumes: ["mongo:/data/db"]
              networks: [local]
            search:
              image: getmeili/meilisearch:v1.35.1
              env_file: ["${HOME}/.runtree/librechat/search-secrets"]
              environment:
                MEILI_NO_ANALYTICS: 'true'
              volumes: ["search:/meili_data"]
              networks: [local]
          volumes:
            mongo: {}
            search: {}
          networks:
            local:
              internal: true
            access: {}
          COMPOSE
        route: true
        env:
          DOMAIN_CLIENT: '{{ origin }}'
          DOMAIN_SERVER: '{{ origin }}'
        ready: {http: '{{ origin }}/health', timeout: 180s}
        verify:
          health: {http: '{{ origin }}/health', status: 200, bodyContains: 'OK'}
          login: {http: '{{ origin }}/login', status: 200, bodyContains: 'LibreChat'}
presets:
  local: {app: container}
defaultPreset: local
```
