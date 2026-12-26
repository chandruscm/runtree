---
protocol_version: 1
protocol_commit: 4256e917cce4ea0ba4825e046414f85259039c70
trial_id: "ada10dfc"
date: "2026-12-26"
project: "ghost"
evaluation_mode: "fresh"
revision_policy: "pinned"
scenario: standard
fixture_report: null
baseline_report: "2026-12-25_ghost_antigravity-gemini-helium-high-fecb0d5a.md"
baseline_runtree_commit: "8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913"
repo_url: "https://github.com/TryGhost/Ghost"
repo_commit: "76f6a366ac67fa2c9809d1c3dd2f63020d5c52b3"
repo_license: "MIT"

runtree_version: "0.2.0"
runtree_commit: "4256e917cce4ea0ba4825e046414f85259039c70"
runtree_dirty: false
binary_sha256: "faae910abcdcc1b62faae109afccf606d5459d0f055020334a87294be73f9225"
config_sha256: "afcfb74b7b55444e9d5622d4e3b9e2235417e19f25433ddabca6596bce796748"
replayable: false
preset: "dev"
selections: {"admin": "local", "ghost": "mysql", "mysql": "compose"}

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
gap_categories: ["lifecycle", "observability"]
rubric_score: 12
rubric_scores:
  capability_decomposition: 2
  env_and_endpoints: 2
  worktree_isolation: 2
  lifecycle: 2
  verification: 2
  diagnostics: 2

timings_sec:
  turn1_setup: 362.6029
  turn2_presets: 500.097
  total_agent_setup: 862.6999
  cold_start: 19.1241
  second_worktree_start: 46.1

tokens:
  input: 304486
  cache_read: 11934325
  output: 57820
  thinking: 31155
  total: 362306

activity:
  agent_turns: 2
  total_tool_calls: 120
  runtree_cli_calls: 95
  runtree_cli_errors: 10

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

## 1. Trial Context & Host Baseline

- **Project:** Ghost (`https://github.com/TryGhost/Ghost` @ `76f6a366ac67fa2c9809d1c3dd2f63020d5c52b3`, MIT, Tier 2)
- **Baseline:** Round 3 [`fecb0d5a`](2026-12-25_ghost_antigravity-gemini-helium-high-fecb0d5a.md) (`8e6f94a`)
- **Host:** Ubuntu 24.04.5 LTS (`x86_64`), 4 vCPUs, 15.64 GiB RAM, 38.15 GiB free disk, Docker `29.10.0`, Compose `v5.8.0`
- **Phase 0 Bootstrap (untimed):** Node 24 + Corepack `pnpm` in `mise` PATH; pre-pulled `mysql:8.0.45` from `compose.dev.yaml`.

## 2. Setup Agent Execution & Audit

- **Harness / Model:** Antigravity CLI (`agy 1.6.1`), `gemini-helium-high` (`thinking_level: high` — Helium default).
- **Turn 1 (`362.60s`):** Authored full multi-service `runtree.yaml` (`ghost`, `admin`, `mysql`, plus optional `redis`, `mail`, `bulkEmail`, `upgrades`, `storage`, `publicApps`), ran `pnpm install`, asset builds, and live verification without pre-creating presets.
- **Turn 2 (`500.10s`):** Added `defaultPreset: dev` (`ghost=mysql`, `admin=local`, `mysql=compose`) and live-verified the MySQL-backed stack.
- **Audit (`audit_agy.py`):** Passed cleanly (`auditable: true`, `context_uncontaminated: true`, `model_pin_ok: true`, `0` violations). Cumulative `--conversation` token accounting verified against step sums: `362,306` total tokens (`304,486` input, `57,820` output, `31,155` thinking, `11,934,325` cache_read), `120` tool calls, `95` runtree CLI calls, `10` CLI errors.
- **Organic `v0.2.0` Adoption:** Used `{{ worktree.dataDir }}` for `ghost=local` SQLite path and `prepare` tasks (`deps`, `themes`, `ghost-assets`, `admin-deps-build`, `ensure-mysql-db`).

## 3. Verification Gates (Gates 1–4)

- **Gate 1 (Source & Config Safety — PASS):** `git status --porcelain` showed only `?? runtree.yaml`; `git diff` empty; `explain --json` and `explain -p dev --json` valid; `config_sha256` `afcfb74b7b55444e9d5622d4e3b9e2235417e19f25433ddabca6596bce796748`. No secrets, unsafe host mounts, or wildcard listeners.
- **Gate 2 (Main Cold Start & Independent Oracle — PASS):** Stopped Setup Agent runs and daemon before timing. Initial start attempt ~28s after Turn 2 hit `PORT_IN_USE` on fixed port `3306` while `ss -tulpn` showed zero listeners (only `TIME-WAIT` sockets from the just-stopped MySQL container; see Section 5). Retrying after `TIME_WAIT` cleared succeeded in `19.12s` (run `b3e8ab831e8e`: `mysql` `3306` PID `1630268`, `ghost` `http://127.0.0.1:5973` PID `1630712`, `admin` `http://127.0.0.1:5974` PID `1630965`). `verify --json` passed `3/3` (`admin.admin_html`, `admin.proxied_site_api`, `ghost.site_api`). Independent oracle confirmed `GET /` HTTP 200 (`22,799 B`), `GET /ghost/` HTTP 200 (`1,799 B`), `/ghost/api/admin/site/` `url: "http://127.0.0.1:5974/"`, and MySQL `information_schema.processlist` showing active connections on `dev_main`.
- **Gate 3 (Concurrent Linked Worktree — PASS):** `wt new eval-wt-2` + `start -w eval-wt-2` succeeded in `46.1s` (run `06d4fe59eb3e`: `mysql` reused `scope: repository` PID `1630268`, `ghost` `http://127.0.0.1:5979` PID `1637199`, `admin` `http://127.0.0.1:5980` PID `1638288`). Both runs passed `verify` `3/3` simultaneously. HTTP oracle confirmed distinct site URLs (`http://127.0.0.1:5974/` vs `http://127.0.0.1:5980/`), MySQL `information_schema.processlist` showed simultaneous connections to both `dev_main` (4 conns) and `dev_eval_wt_2` (4 conns), and simultaneous browser verification (`browser` subagent `Model: flash`) rendered both Ghost storefronts and both Ghost Admin setup screens (`Welcome to Ghost.`) cleanly on `127.0.0.1:5974` and `127.0.0.1:5980`. Both checkouts remained git-clean.
- **Gate 4 (Clean Teardown — PASS):** `wt rm eval-wt-2 --force` removed the linked worktree cleanly while keeping shared `ghost-dev-mysql` alive for `main`. `stop --all` stopped `admin`, `ghost`, and `mysql` (`ghost-dev-mysql` transitioned cleanly to `Exited (0)`). `daemon stop` exited cleanly with zero surviving trial PIDs or listeners.

## 4. Non-Gating `v0.2.0` `runtree ci` Smoke Probe

- Running `runtree ci -p dev --json` immediately after Gate 4 `stop --all` failed in `175ms` (`exitCode: 5`) with `Fixed port 3306 (ports.mysql) for service "mysql" is already in use by another local process`, while `ss -tulpn` showed zero listeners on `3306` and `ss -tan` showed only `TIME-WAIT` sockets (`127.0.0.1:3306`). This cleanly reproduced the same `TIME_WAIT` fixed-port false positive observed before Gate 2.

## 5. Product Findings & Gaps

1. **Fixed-port `PORT_IN_USE` false positive during TCP `TIME_WAIT` (`lifecycle`):** Reproduced twice (Gate 2 immediate restart and post-Gate-4 `runtree ci`). Even after `ghost-dev-mysql` exited cleanly (`Exited (0)`) and `ss -tulpn` showed zero listeners on `3306`, `runtree`'s fixed-port precheck rejected startup while kernel `TIME_WAIT` sockets lingered on `127.0.0.1:3306`.
2. **Linux `ProcessTreeSampler` per-TID `rssBytes` overcount (`observability`):** `status` reported `11.68 GB` (`main` `admin`, 45 procs) and `21.92 GB` (`eval-wt-2` `admin`, 45 procs) on a `15.64 GiB` VM, confirming per-TID RSS double-counting.
3. **Strict `callerPath` check on shared `scope: repository` services:** Invoking `start -w eval-wt-2` with an extra prepended `PATH` entry (resolving the exact same binaries) initially returned `SERVICE_CONFIG_CHANGED` (`changedFields: ["callerPath"]`) on shared `mysql`, requiring exact `PATH` string parity across shells.

### Rubric Justification (12/12)
- **Capability decomposition (2/2):** Cleanly decomposed `ghost` (`mysql`/`local`), `admin`, `mysql` (`scope: repository`), and optional infra services with `defaultPreset: dev`.
- **Env & endpoints (2/2):** Accurate dynamic URL/proxy wiring (`url: {{ services.admin?.origin ?? origin }}/`) and per-worktree DB naming.
- **Worktree isolation (2/2):** Per-worktree `dev_{{ worktree.dbSlug }}` MySQL databases and `{{ worktree.dataDir }}` SQLite isolation.
- **Lifecycle (2/2):** Trap-based `docker compose stop` teardown left zero orphan containers after `wt rm --force` + `stop --all`.
- **Verification (2/2):** 3 substantive HTTP checks covering Admin HTML, proxied site API, and backend site API.
- **Diagnostics (2/2):** Complete links, readiness checks, and structured logging.

## 6. Authored `runtree.yaml`

Verbatim secret-free `runtree.yaml` authored by the Setup Agent (SHA-256 verified against `config_sha256`). Replay requires Node 24, `pnpm` via Corepack, and Docker Compose (`mysql:8.0.45` in `compose.dev.yaml`).

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/chandruscm/runtree/main/schema/runtree.schema.json
# Primary runtree configuration for this repository.
# This file is intended to be committed to Git.

version: 1
project: ghost
defaultPreset: dev
presets:
  dev:
    ghost: mysql
    admin: local
    mysql: compose
routing:
  mode: direct
  host: 127.0.0.1

tasks:
  deps:
    scope: worktree
    timeout: 15m
    check:
      command: test -d node_modules && test -e ghost/node_modules/nodemon && test -e clients/admin/node_modules/vite
    command: pnpm install --frozen-lockfile
  themes:
    scope: worktree
    timeout: 5m
    check:
      command: test -f ghost/content/themes/casper/package.json && test -f ghost/content/themes/source/package.json
    command: bash tools/scripts/init-submodules.sh ghost/content/themes/casper ghost/content/themes/source
  ghost-assets:
    scope: worktree
    timeout: 5m
    check:
      command: test -f ghost/core/frontend/public/cards.manifest.json && test -f ghost/core/frontend/public/ghost.min.css
    command: pnpm nx run ghost:build:assets
  admin-deps-build:
    scope: worktree
    timeout: 10m
    check:
      command: test -f koenig/kg-unsplash-selector/dist/index.es.js && test -f koenig/koenig-lexical/dist/koenig-lexical.js
    command: pnpm nx run @tryghost/admin:build:dev
  public-apps-build:
    scope: worktree
    timeout: 10m
    check:
      command: |
        test -f clients/portal/umd/portal.min.js &&
        test -f clients/comments-ui/umd/comments-ui.min.js &&
        test -f clients/signup-form/umd/signup-form.min.js &&
        test -f clients/sodo-search/umd/sodo-search.min.js &&
        test -f clients/sodo-search/umd/main.css &&
        test -f clients/announcement-bar/umd/announcement-bar.min.js &&
        test -f clients/admin-toolbar/umd/admin-toolbar.min.js
    command: pnpm nx run-many -t build --projects=@tryghost/portal,@tryghost/comments-ui,@tryghost/signup-form,@tryghost/sodo-search,@tryghost/announcement-bar,@tryghost/admin-toolbar
  ensure-mysql-db:
    scope: run
    dir: ghost
    envFrom: ghost
    timeout: 30s
    command: |
      node -e '
      const mysql = require("mysql2/promise");
      (async () => {
        const db = process.env.database__connection__database;
        if (!db) throw new Error("database__connection__database is not set");
        const conn = await mysql.createConnection({
          host: process.env.database__connection__host,
          port: Number(process.env.database__connection__port),
          user: process.env.database__connection__user,
          password: process.env.database__connection__password,
        });
        await conn.query("CREATE DATABASE IF NOT EXISTS `" + db.replace(/`/g, "``") + "`");
        await conn.end();
      })().catch((err) => { console.error(err); process.exit(1); });
      '

x-ghost-common-env: &ghost-common-env
  NODE_ENV: development
  url: "{{ services.admin?.origin ?? origin }}/"
  queryParameterFiltering__enabled: "true"
  # Optional Redis cache (used when redis=compose is selected)
  adapters__cache__Redis__host: "{{ services.redis?.exports.host ?? null }}"
  adapters__cache__Redis__port: "{{ services.redis?.ports.redis ?? null }}"
  # Shared public caches across primary and secondary Ghosts (pnpm dev:multi)
  adapters__cache__postsPublic__adapter: "{{ services.ghostSecondary?.exports.cacheAdapter ?? null }}"
  adapters__cache__postsPublic__keyPrefix: "{{ services.ghostSecondary?.exports.postsPublicPrefix ?? null }}"
  adapters__cache__postsPublic__ttl: "{{ services.ghostSecondary?.exports.cacheTtl ?? null }}"
  hostSettings__postsPublicCache__enabled: "{{ services.ghostSecondary?.exports.cacheEnabled ?? null }}"
  adapters__cache__tagsPublic__adapter: "{{ services.ghostSecondary?.exports.cacheAdapter ?? null }}"
  adapters__cache__tagsPublic__keyPrefix: "{{ services.ghostSecondary?.exports.tagsPublicPrefix ?? null }}"
  adapters__cache__tagsPublic__ttl: "{{ services.ghostSecondary?.exports.cacheTtl ?? null }}"
  hostSettings__tagsPublicCache__enabled: "{{ services.ghostSecondary?.exports.cacheEnabled ?? null }}"
  adapters__cache__imageSizes__adapter: "{{ services.ghostSecondary?.exports.cacheAdapter ?? null }}"
  adapters__cache__imageSizes__keyPrefix: "{{ services.ghostSecondary?.exports.imageSizesPrefix ?? null }}"
  adapters__cache__imageSizes__ttl: "{{ services.ghostSecondary?.exports.cacheTtl ?? null }}"
  # Optional Mailpit SMTP (when mail=mailpit is selected)
  mail__transport: "{{ services.mail?.exports.transport ?? null }}"
  mail__options__host: "{{ services.mail?.exports.host ?? null }}"
  mail__options__port: "{{ services.mail?.ports.smtp ?? null }}"
  mail__options__auth__user: "{{ services.mail?.exports.authUser ?? null }}"
  mail__options__auth__pass: "{{ services.mail?.exports.authPass ?? null }}"
  # Optional fake Mailgun bulk email (when bulkEmail=fake-mailgun is selected)
  bulkEmail__mailgun__apiKey: "{{ services.bulkEmail?.exports.apiKey ?? null }}"
  bulkEmail__mailgun__domain: "{{ services.bulkEmail?.exports.domain ?? null }}"
  bulkEmail__mailgun__baseUrl: "{{ services.bulkEmail?.exports.baseUrl ?? null }}"
  # Optional local public app UMD bundles (when publicApps=built|watch is selected)
  portal__url: "{{ services.publicApps?.exports.portalUrl ?? null }}"
  comments__url: "{{ services.publicApps?.exports.commentsUrl ?? null }}"
  sodoSearch__url: "{{ services.publicApps?.exports.sodoSearchUrl ?? null }}"
  sodoSearch__styles: "{{ services.publicApps?.exports.sodoSearchStyles ?? null }}"
  signupForm__url: "{{ services.publicApps?.exports.signupFormUrl ?? null }}"
  announcementBar__url: "{{ services.publicApps?.exports.announcementBarUrl ?? null }}"
  adminToolbar__url: "{{ services.publicApps?.exports.adminToolbarUrl ?? null }}"
  # Optional VersityGW S3 storage (when storage=versitygw is selected)
  storage__media__adapter: "{{ services.storage?.exports.adapter ?? null }}"
  storage__media__staticFileURLPrefix: "{{ services.storage?.exports.mediaPrefix ?? null }}"
  storage__files__adapter: "{{ services.storage?.exports.adapter ?? null }}"
  storage__files__staticFileURLPrefix: "{{ services.storage?.exports.filesPrefix ?? null }}"
  storage__S3Storage__bucket: "{{ services.storage?.exports.bucket ?? null }}"
  storage__S3Storage__region: "{{ services.storage?.exports.region ?? null }}"
  storage__S3Storage__tenantPrefix: "{{ services.storage?.exports.tenantPrefix ?? null }}"
  storage__S3Storage__forcePathStyle: "{{ services.storage?.exports.forcePathStyle ?? null }}"
  storage__S3Storage__cdnUrl: "{{ services.storage?.exports.cdnUrl ?? null }}"
  storage__S3Storage__staticFileURLPrefix: "{{ services.storage?.exports.imagesPrefix ?? null }}"
  storage__S3Storage__endpoint: "{{ services.storage?.exports.endpoint ?? null }}"
  storage__S3Storage__accessKeyId: "{{ services.storage?.exports.accessKeyId ?? null }}"
  storage__S3Storage__secretAccessKey: "{{ services.storage?.exports.secretAccessKey ?? null }}"
  storage__S3Storage__multipartUploadThresholdBytes: "{{ services.storage?.exports.multipartBytes ?? null }}"
  storage__S3Storage__multipartChunkSizeBytes: "{{ services.storage?.exports.multipartBytes ?? null }}"
  urls__media: "{{ services.storage?.exports.mediaUrl ?? null }}"
  urls__files: "{{ services.storage?.exports.filesUrl ?? null }}"
  # Optional fake upgrade host (when upgrades=fake is selected)
  adapters__upgrade__active: "{{ services.upgrades?.exports.adapter ?? null }}"
  adapters__upgrade__HttpUpgradeAdapter__url: "{{ services.upgrades?.exports.url ?? null }}"

x-docker-prereq: &docker-prereq
  docker:
    command: command -v docker >/dev/null 2>&1 && docker info >/dev/null 2>&1
    hint: Install and start Docker with Compose v2.

verify:
  public_apps_served:
    http: "{{ services.admin.origin }}{{ services.publicApps.exports.portalUrl }}"
    method: HEAD
    status: 200
    responseHeaders:
      content-type: text/javascript
  public_apps_css:
    http: "{{ services.admin.origin }}{{ services.publicApps.exports.sodoSearchStyles }}"
    status: 200
    responseHeaders:
      content-type: text/css

services:
  ghost:
    environments:
      local: &ghost-base
        dir: ghost
        command: pnpm exec nodemon index.js
        prepare: [deps, themes, ghost-assets]
        secrets: [storage__S3Storage__secretAccessKey]
        route:
          mode: direct
          host: 127.0.0.1
          portVar: server__port
          hostVar: server__host
        env:
          <<: *ghost-common-env
          database__client: better-sqlite3
          database__connection__filename: "{{ worktree.dataDir }}/ghost-dev.db"
        ready:
          http: "{{ origin }}/ghost/api/admin/site/"
          status: 200
          interval: 1s
          timeout: 120s
        verify:
          site_api:
            http: "{{ origin }}/ghost/api/admin/site/"
            status: 200
            json:
              site.url: "{{ services.admin?.origin ?? origin }}/"
              site.version: {"$nonEmpty": true}
              site.site_uuid: {"$nonEmpty": true}
        links:
          ghost_site: "{{ origin }}/"
          ghost_site_api: "{{ origin }}/ghost/api/admin/site/"
      mysql:
        <<: *ghost-base
        requires: [mysql]
        dependsOn: [mysql]
        beforeStart: [ensure-mysql-db]
        env:
          <<: *ghost-common-env
          database__client: mysql2
          database__connection__host: "{{ services.mysql.exports.host }}"
          database__connection__port: "{{ services.mysql.ports.mysql }}"
          database__connection__user: "{{ services.mysql.exports.user }}"
          database__connection__password: "{{ services.mysql.exports.password }}"
          database__connection__database: "dev_{{ worktree.dbSlug }}"

  ghostSecondary:
    environments:
      local:
        dir: ghost
        command: pnpm exec nodemon index.js
        prepare: [deps, themes, ghost-assets]
        requires: [ghost, admin, redis]
        dependsOn: [ghost, redis]
        compatibleWith:
          ghost: [local]
        route:
          mode: direct
          host: 127.0.0.1
          portVar: server__port
          hostVar: server__host
        env:
          <<: *ghost-common-env
          database__client: better-sqlite3
          database__connection__filename: "{{ worktree.dataDir }}/ghost-dev.db"
          adapters__cache__postsPublic__adapter: Redis
          adapters__cache__postsPublic__keyPrefix: "{{ worktree.slug }}:posts-public:"
          adapters__cache__postsPublic__ttl: "300"
          hostSettings__postsPublicCache__enabled: "true"
          adapters__cache__tagsPublic__adapter: Redis
          adapters__cache__tagsPublic__keyPrefix: "{{ worktree.slug }}:tags-public:"
          adapters__cache__tagsPublic__ttl: "300"
          hostSettings__tagsPublicCache__enabled: "true"
          adapters__cache__imageSizes__adapter: Redis
          adapters__cache__imageSizes__keyPrefix: "{{ worktree.slug }}:image-sizes:"
          adapters__cache__imageSizes__ttl: "300"
        exports:
          cacheAdapter: Redis
          cacheTtl: "300"
          cacheEnabled: "true"
          postsPublicPrefix: "{{ worktree.slug }}:posts-public:"
          tagsPublicPrefix: "{{ worktree.slug }}:tags-public:"
          imageSizesPrefix: "{{ worktree.slug }}:image-sizes:"
        ready:
          http: "{{ origin }}/ghost/api/admin/site/"
          status: 200
          interval: 1s
          timeout: 120s
        verify:
          secondary_site_api:
            http: "{{ origin }}/ghost/api/admin/site/"
            status: 200
            json:
              site.url: "{{ services.admin.origin }}/"
              site.version: {"$nonEmpty": true}
      mysql:
        dir: ghost
        command: pnpm exec nodemon index.js
        prepare: [deps, themes, ghost-assets]
        requires: [ghost, admin, mysql, redis]
        dependsOn: [ghost, mysql, redis]
        compatibleWith:
          ghost: [mysql]
        route:
          mode: direct
          host: 127.0.0.1
          portVar: server__port
          hostVar: server__host
        env:
          <<: *ghost-common-env
          database__client: mysql2
          database__connection__host: "{{ services.mysql.exports.host }}"
          database__connection__port: "{{ services.mysql.ports.mysql }}"
          database__connection__user: "{{ services.mysql.exports.user }}"
          database__connection__password: "{{ services.mysql.exports.password }}"
          database__connection__database: "dev_{{ worktree.dbSlug }}"
          adapters__cache__postsPublic__adapter: Redis
          adapters__cache__postsPublic__keyPrefix: "{{ worktree.slug }}:posts-public:"
          adapters__cache__postsPublic__ttl: "300"
          hostSettings__postsPublicCache__enabled: "true"
          adapters__cache__tagsPublic__adapter: Redis
          adapters__cache__tagsPublic__keyPrefix: "{{ worktree.slug }}:tags-public:"
          adapters__cache__tagsPublic__ttl: "300"
          hostSettings__tagsPublicCache__enabled: "true"
          adapters__cache__imageSizes__adapter: Redis
          adapters__cache__imageSizes__keyPrefix: "{{ worktree.slug }}:image-sizes:"
          adapters__cache__imageSizes__ttl: "300"
        exports:
          cacheAdapter: Redis
          cacheTtl: "300"
          cacheEnabled: "true"
          postsPublicPrefix: "{{ worktree.slug }}:posts-public:"
          tagsPublicPrefix: "{{ worktree.slug }}:tags-public:"
          imageSizesPrefix: "{{ worktree.slug }}:image-sizes:"
        ready:
          http: "{{ origin }}/ghost/api/admin/site/"
          status: 200
          interval: 1s
          timeout: 120s
        verify:
          secondary_site_api:
            http: "{{ origin }}/ghost/api/admin/site/"
            status: 200
            json:
              site.url: "{{ services.admin.origin }}/"
              site.version: {"$nonEmpty": true}

  admin:
    environments:
      local:
        dir: clients/admin
        command: pnpm exec vite optimize --logLevel error && pnpm exec vite
        prepare: [deps, admin-deps-build]
        dependsOn: [ghost]
        route:
          mode: direct
          host: 127.0.0.1
          portVar: GHOST_DEV_PORT
          hostVar: GHOST_DEV_LISTEN
        env:
          GHOST_DEV_HOSTNAME: 127.0.0.1
          GHOST_DEV_BACKEND_PORT: "{{ services.ghost.port }}"
          GHOST_DEV_BACKEND_PORT_2: "{{ services.ghostSecondary?.port ?? null }}"
          GHOST_DEV_KOENIG_WATCH: "{{ services.lexical?.exports.watch ?? null }}"
          GHOST_URL: "{{ origin }}/"
          ANALYTICS_PROXY_TARGET: "{{ services.analytics?.exports.proxyTarget ?? null }}"
        ready:
          http: "{{ origin }}/ghost/"
          status: 200
          interval: 1s
          timeout: 120s
        verify:
          admin_html:
            http: "{{ origin }}/ghost/"
            status: 200
            bodyContains: "__admin-dev__"
          proxied_site_api:
            http: "{{ origin }}/ghost/api/admin/site/"
            status: 200
            json:
              site.url: "{{ origin }}/"
              site.version: {"$nonEmpty": true}
        links:
          admin: "{{ origin }}/ghost/"
          site: "{{ origin }}/"

  publicApps:
    environments:
      built:
        prepare: [deps, public-apps-build]
        exports: &public-apps-exports
          portalUrl: /ghost/assets/portal/portal.min.js
          commentsUrl: /ghost/assets/comments-ui/comments-ui.min.js
          sodoSearchUrl: /ghost/assets/sodo-search/sodo-search.min.js
          sodoSearchStyles: /ghost/assets/sodo-search/main.css
          signupFormUrl: /ghost/assets/signup-form/signup-form.min.js
          announcementBarUrl: /ghost/assets/announcement-bar/announcement-bar.min.js
          adminToolbarUrl: /ghost/assets/admin-toolbar/admin-toolbar.min.js
      watch:
        command: pnpm nx run-many -t dev --projects=@tryghost/portal,@tryghost/comments-ui,@tryghost/signup-form,@tryghost/sodo-search,@tryghost/announcement-bar,@tryghost/admin-toolbar
        prepare: [deps]
        exports: *public-apps-exports

  lexical:
    environments:
      watch:
        command: pnpm nx run @tryghost/koenig-lexical:dev:integrated
        prepare: [deps, admin-deps-build]
        requires: [admin]
        exports:
          watch: "1"

  analytics:
    environments:
      local:
        exports:
          proxyTarget: 127.0.0.1:3000

  mysql:
    environments:
      compose:
        scope: repository
        command: |
          set -eu
          cleanup() { docker compose -f compose.dev.yaml stop mysql >/dev/null 2>&1 || true; }
          trap cleanup INT TERM
          docker compose -f compose.dev.yaml up -d --no-recreate --wait --quiet-pull mysql
          docker compose -f compose.dev.yaml logs -f --no-log-prefix mysql &
          child=$!
          wait "$child"
        stopSignal: SIGTERM
        stopTimeout: 35s
        ports:
          mysql: 3306
        reuseExternal:
          port: 3306
        ready:
          command: docker exec -e MYSQL_PWD=root ghost-dev-mysql mysql -h 127.0.0.1 -uroot -e "SELECT 1" >/dev/null 2>&1
          interval: 1s
          timeout: 120s
        prerequisites: *docker-prereq
        exports:
          client: mysql2
          host: 127.0.0.1
          user: root
          password: root

  redis:
    environments:
      compose:
        scope: repository
        command: |
          set -eu
          cleanup() { docker compose -f compose.dev.yaml stop redis >/dev/null 2>&1 || true; }
          trap cleanup INT TERM
          docker compose -f compose.dev.yaml up -d --no-recreate --wait --quiet-pull redis
          docker compose -f compose.dev.yaml logs -f --no-log-prefix redis &
          child=$!
          wait "$child"
        stopSignal: SIGTERM
        stopTimeout: 30s
        ports:
          redis: 6379
        reuseExternal:
          port: 6379
        ready:
          tcp: 127.0.0.1:6379
          interval: 1s
          timeout: 120s
        prerequisites: *docker-prereq
        exports:
          host: 127.0.0.1

  mail:
    environments:
      mailpit:
        scope: repository
        command: |
          set -eu
          cleanup() { docker compose -f compose.dev.yaml stop mailpit >/dev/null 2>&1 || true; }
          trap cleanup INT TERM
          docker compose -f compose.dev.yaml up -d --no-recreate --wait --quiet-pull mailpit
          docker compose -f compose.dev.yaml logs -f --no-log-prefix mailpit &
          child=$!
          wait "$child"
        stopSignal: SIGTERM
        stopTimeout: 30s
        ports:
          smtp: 1025
          ui: 8025
          e2e_ui: 8026
        reuseExternal:
          port: 1025
        ready:
          http: http://127.0.0.1:8025/
          status: 200
          interval: 1s
          timeout: 60s
        prerequisites: *docker-prereq
        exports:
          transport: SMTP
          host: 127.0.0.1
          authUser: dev
          authPass: dev
        links:
          mailpit: http://127.0.0.1:8025/

  bulkEmail:
    environments:
      fake-mailgun:
        scope: repository
        command: |
          set -eu
          cleanup() { docker compose -f compose.dev.yaml -f compose.dev.fake-mailgun.yaml stop fake-mailgun >/dev/null 2>&1 || true; }
          trap cleanup INT TERM
          docker compose -f compose.dev.yaml -f compose.dev.fake-mailgun.yaml up -d --build --no-recreate --wait --quiet-pull fake-mailgun
          docker compose -f compose.dev.yaml -f compose.dev.fake-mailgun.yaml logs -f --no-log-prefix fake-mailgun &
          child=$!
          wait "$child"
        stopSignal: SIGTERM
        stopTimeout: 30s
        requires: [mail]
        dependsOn: [mail]
        ports:
          api: 4010
        reuseExternal:
          port: 4010
        ready:
          http: http://127.0.0.1:4010/v3/fake.mailgun.test/events
          status: 200
          interval: 1s
          timeout: 120s
        prerequisites: *docker-prereq
        exports:
          apiKey: fake-mailgun-api-key
          domain: fake.mailgun.test
          baseUrl: http://127.0.0.1:4010/v3

  upgrades:
    environments:
      fake:
        scope: repository
        command: |
          set -eu
          cleanup() { docker compose -f compose.dev.yaml -f compose.dev.fake-upgrades.yaml stop fake-upgrades >/dev/null 2>&1 || true; }
          trap cleanup INT TERM
          docker compose -f compose.dev.yaml -f compose.dev.fake-upgrades.yaml up -d --build --no-recreate --wait --quiet-pull fake-upgrades
          docker compose -f compose.dev.yaml -f compose.dev.fake-upgrades.yaml logs -f --no-log-prefix fake-upgrades &
          child=$!
          wait "$child"
        stopSignal: SIGTERM
        stopTimeout: 30s
        ports:
          api: 4011
        reuseExternal:
          port: 4011
        ready:
          http: http://127.0.0.1:4011/v1
          status: 200
          interval: 1s
          timeout: 120s
        prerequisites: *docker-prereq
        exports:
          adapter: HttpUpgradeAdapter
          url: http://127.0.0.1:4011

  storage:
    environments:
      versitygw:
        scope: repository
        command: |
          set -eu
          cleanup() { docker compose -f compose.dev.yaml -f compose.dev.storage.yaml stop versitygw >/dev/null 2>&1 || true; }
          trap cleanup INT TERM
          docker compose -f compose.dev.yaml -f compose.dev.storage.yaml up -d --no-recreate --wait --quiet-pull --no-deps versitygw
          docker compose -f compose.dev.yaml -f compose.dev.storage.yaml up --no-recreate --no-deps --exit-code-from versitygw-setup versitygw-setup
          docker compose -f compose.dev.yaml -f compose.dev.storage.yaml logs -f --no-log-prefix versitygw &
          child=$!
          wait "$child"
        stopSignal: SIGTERM
        stopTimeout: 30s
        ports:
          s3: 9000
          ui: 9001
          admin: 9002
        reuseExternal:
          port: 9000
        ready:
          tcp: 127.0.0.1:9000
          interval: 1s
          timeout: 120s
        prerequisites: *docker-prereq
        exports:
          adapter: S3Storage
          mediaPrefix: content/media
          filesPrefix: content/files
          bucket: ghost-dev
          region: us-east-1
          tenantPrefix: ab/ab1234567890abcdef1234567890abcd
          forcePathStyle: "true"
          cdnUrl: http://127.0.0.1:9000/ghost-dev
          imagesPrefix: content/images
          endpoint: http://127.0.0.1:9000
          accessKeyId: s3-user
          secretAccessKey: s3-pass
          multipartBytes: "10485760"
          mediaUrl: http://127.0.0.1:9000/ghost-dev/ab/ab1234567890abcdef1234567890abcd
          filesUrl: http://127.0.0.1:9000/ghost-dev/ab/ab1234567890abcdef1234567890abcd
        links:
          versitygw_ui: http://127.0.0.1:9001/
```
