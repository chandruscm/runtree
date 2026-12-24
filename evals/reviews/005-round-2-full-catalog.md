# Review 005 · Round 2 full 16-project catalog on `4aad905`

Across all 16 pinned OSS projects evaluated fresh on `4aad905`, **11/16 (68.8%)
passed all four gates** (100% of Tier 1, 50% of Tier 2, 75% of Tier 3, 50% of
Tier 4), with zero blocked or invalid runs and 16/16 clean teardowns. On the
six matched projects repeated from [Review 004](004-cloud-antigravity-batch.md)
(`0f5206c` → `4aad905`), full pass rate tripled from **1/6 to 3/6** (Polar and
Immich flipped from fail to `12/12` pass), Gate 2 pass rate reached **6/6**,
mean gates passed climbed from `2.17/4` to `3.33/4`, and mean rubric score rose
from `7.67/12` to `11.00/12`. The highest-priority new product gap is that
`runtree inspect` does not detect `worktree.*` template interpolation inside
`scope: repository` services, allowing two Tier 4 trials to pass audit with
zero warnings before failing Gate 3 with `SERVICE_CONFIG_CHANGED`.

## Reports processed

- [a48a203e](../reports/2026-12-23_excalidraw_antigravity-gemini-helium-high-a48a203e.md) — Excalidraw, fresh, pass (`4/4`, `12/12`)
- [07aa115a](../reports/2026-12-23_memos_antigravity-gemini-helium-high-07aa115a.md) — Memos, fresh, pass (`4/4`, `12/12`)
- [e55e6ee4](../reports/2026-12-23_koel_antigravity-gemini-helium-high-e55e6ee4.md) — Koel, fresh, pass (`4/4`, `12/12`)
- [27ebedbe](../reports/2026-12-24_mosquitto_antigravity-gemini-helium-high-27ebedbe.md) — Mosquitto, fresh, pass (`4/4`, `12/12`)
- [0e257888](../reports/2026-12-24_jellyfin_antigravity-gemini-helium-high-0e257888.md) — Jellyfin, fresh, pass (`4/4`, `12/12`)
- [b5442716](../reports/2026-12-24_paperless-ngx_antigravity-gemini-helium-high-b5442716.md) — Paperless-ngx, fresh, fail at Gate 2 (`2/4`, `9/12`)
- [edbe9182](../reports/2026-12-24_mastodon_antigravity-gemini-helium-high-edbe9182.md) — Mastodon, fresh, fail at Gate 3 (`3/4`, `10/12`)
- [bed9e84a](../reports/2026-12-24_ghost_antigravity-gemini-helium-high-bed9e84a.md) — Ghost, fresh, pass (`4/4`, `12/12`)
- [4591433e](../reports/2026-12-24_kafbat_antigravity-gemini-helium-high-4591433e.md) — Kafbat, fresh, pass (`4/4`, `11/12`)
- [b3426046](../reports/2026-12-24_qdrant_antigravity-gemini-helium-high-b3426046.md) — Qdrant, fresh, pass (`4/4`, `12/12`)
- [f7faa8d7](../reports/2026-12-24_plausible_antigravity-gemini-helium-high-f7faa8d7.md) — Plausible, fresh, fail at Gate 3 (`3/4`, `11/12`)
- [274263aa](../reports/2026-12-24_polar_antigravity-gemini-helium-high-274263aa.md) — Polar, fresh, pass (`4/4`, `12/12`)
- [82cedf53](../reports/2026-12-24_langfuse_antigravity-gemini-helium-high-82cedf53.md) — Langfuse, fresh, pass (`4/4`, `11/12`)
- [e8ac57f7](../reports/2026-12-24_librechat_antigravity-gemini-helium-high-e8ac57f7.md) — LibreChat, fresh, fail at Gate 3 (`3/4`, `10/12`)
- [d136ef9c](../reports/2026-12-24_immich_antigravity-gemini-helium-high-d136ef9c.md) — Immich, fresh, pass (`4/4`, `12/12`)
- [04053aa6](../reports/2026-12-24_opentelemetry-demo_antigravity-gemini-helium-high-04053aa6.md) — OpenTelemetry Demo, fresh, fail at Gate 1 (`2/4`, `9/12`)

## Evidence and limits

All 16 pinned standard trials used one clean release build of `4aad905`
(`runtree 0.1.0-alpha.3`, `runtree_dirty: false`,
`binary_sha256: b675c530b936d4ebd6e01128e507ca3e35c7b6ceaf54b427b2cde6b0659fd208`),
Antigravity CLI `1.6.1`, and `gemini-helium-high` at high thinking on an
Ubuntu 24.04.5 LTS `x86_64` cloud VM (`4` vCPUs, `15.64 GiB` RAM, Docker
`29.10.0`, Compose `v5.8.0`), provisioned with `scripts/eval-env-setup.sh --all`.
Every trial ran two headless `agy` turns rooted inside a fresh clone with
isolated `RUNTREE_HOME` and `COMPOSE_PROJECT_NAME`, audited via `audit_agy.py`
for Rule-0 context-blindness (`16/16` uncontaminated), model pinning (`16/16`
`gemini-helium-high`), tool counts and cumulative token usage. Setup daemons
were stopped before Gate 2 cold-start measurements; browser oracles ran live in
Chromium against loopback endpoints (simultaneously across both checkouts in
Gate 3).

Outcome summary by tier and failure gate:

- **Tier 1 (4/4 pass):** Excalidraw (`12/12`), Memos (`12/12`), Koel (`12/12`),
  Mosquitto (`12/12`).
- **Tier 2 (2/4 pass):** Jellyfin (`12/12`, `0` CLI errors), Ghost (`12/12`);
  Paperless-ngx failed Gate 2 (`2/4`, `9/12`: Angular on `127.0.0.1` vs Django
  `localhost` CORS allowlist + fixed `appPort: 8000`/`4200`), Mastodon failed
  Gate 3 (`3/4`, `10/12`: fixed `vite` `appPort: 3036`).
- **Tier 3 (3/4 pass):** Kafbat (`11/12`, containerized `api=docker` +
  `kafka=docker` due to Maven Central HTTP `429` + missing proxy CA in JDK
  `cacerts`), Qdrant (`12/12`, after installing `libprotobuf-dev` in Phase 0),
  Polar (`12/12`); Plausible failed Gate 3 (`3/4`, `11/12`: cold Phoenix
  compilation exceeded `runtree`'s default `15s` verify timeout during timed
  `start -w eval-wt-2`, though post-warmup `5/5` verify and simultaneous
  LiveView passed).
- **Tier 4 (2/4 pass):** Langfuse (`11/12`, `golang-migrate` absent on host so
  `migrate-clickhouse` stayed optional), Immich (`12/12`, only `1` CLI error);
  LibreChat failed Gate 3 (`3/4`, `10/12`: `SERVICE_CONFIG_CHANGED` on
  `scope: repository` + `worktree.dbSlug`), OpenTelemetry Demo failed Gate 1
  (`2/4`, `9/12`: upstream `otel-collector` `/:/hostfs:ro` +
  `/var/run/docker.sock:ro` mounts, 21 wildcard-bound containers, global
  `container_name`s, and Gate 3 `SERVICE_CONFIG_CHANGED`).

Limits: each project has a single observation on `4aad905`, so treat individual
timing deltas cautiously. Only the six projects previously evaluated on
`0f5206c` in [Review 004](004-cloud-antigravity-batch.md) have matched
`runtree`-commit baselines (same harness, model, thinking level, OS, and pinned
SHAs); earlier Codex CLI reports (`077da94`, `7c3cc66`, `234ca06`) used a
different harness, model, and OS and are not directly comparable.

## Matched progression from `0f5206c` to `4aad905`

| Project | `0f5206c` (Review 004) | `4aad905` (Review 005) | Gates Delta | Rubric Delta | Cold Start (`s`) | Tokens Delta | Key Regression / Fix Signal |
|---|---|---|---|---:|---:|---:|---|
| `excalidraw` | `e92a1712` pass (`4/4`, `11/12`) | `a48a203e` pass (`4/4`, `12/12`) | `4/4 → 4/4` | `+1` | `4.69 → 3.68` | `-32.6%` | Quoted multiline dotenv parsed cleanly; zero `COOKIE_SCOPE` noise |
| `mastodon` | `117d6776` fail G2 (`2/4`, `6/12`) | `edbe9182` fail G3 (`3/4`, `10/12`) | `+1` | `+4` | `155.36 → 19.84` | `+26.6%` | Dual-stack loopback & `@vite/client` redaction fixed; G3 fixed `vite:3036` |
| `plausible` | `7cbfbd37` fail G1 (`2/4`, `8/12`) | `f7faa8d7` fail G3 (`3/4`, `11/12`) | `+1` | `+3` | `25.54 → 18.81` | `-22.3%` | Safe `127.0.0.1` + dynamic `CONFIG_DIR` port fixed G1; G3 `15s` verify timeout |
| `polar` | `7921f5c5` fail G1 (`2/4`, `8/12`) | `274263aa` pass (`4/4`, `12/12`) | `+2` | `+4` | `311.57 → 112.27` | `-15.8%` | `confirm: true` on `localstack`; full PG/Redis/MinIO/CORS isolation |
| `immich` | `c775d383` fail G2 (`2/4`, `6/12`) | `d136ef9c` pass (`4/4`, `12/12`) | `+2` | `+6` | `136.41 → 25.51` | `+6.1%` | Live Turn 1 build caught `15m` napi timeout; `10/10` verify + `no-ml` `8/8` |
| `opentelemetry-demo` | `d04cede7` fail G1 (`1/4`, `7/12`) | `04053aa6` fail G1 (`2/4`, `9/12`) | `+1` | `+2` | `61.25 → 57.02` | `-13.7%` | G2 passed (`10/10`), `url --json` link origins & `stop` trap fixed; G1 Compose mounts remain |

Verification of [Review 004](004-cloud-antigravity-batch.md) fixes on `4aad905`:

- **Confirmed fixed:** Dual-stack `localhost` readiness probes (`mastodon`
  `edbe9182`), URL path `@` & short-password redaction (`mastodon`, `polar`,
  `plausible`), quoted multiline dotenv parsing (`excalidraw` `a48a203e`),
  `url --json` external link origin derivation (`opentelemetry-demo`
  `04053aa6` derived `origins["envoy-admin"] = "http://127.0.0.1:4327"`),
  wrong-owner `verify -w` (zero false positives across all 16 trials), and
  stronger live Turn 1 app verification (`16/16` trials exercised primary app
  services live before Turn 2).
- **Partially fixed:** Fixed-port pre-checking now runs ahead of `beforeStart`
  (`orchestrator.rs#L1593-L1595`), but still runs *after* `prepare` tasks
  (see P1 below).

## Findings and proposed priorities

### P0 · Detect `worktree.*` template interpolation on `scope: repository` services in `inspect` / `doctor`

In both `e8ac57f7` (LibreChat) and `04053aa6` (OpenTelemetry Demo), the Setup
Agent declared a Docker service as `scope: repository` (`meilisearch=docker`,
`mongo=docker`, `demo=compose`) while interpolating `{{ worktree.dbSlug }}`
into its `command` and `exports`. Both configurations passed `runtree inspect`
and `runtree doctor` with zero warnings, passed Gate 2 cleanly on `main`, and
then failed Gate 3 immediately (`exitCode: 5`, `SERVICE_CONFIG_CHANGED`,
`changedFields: ["command", "splits"]`) because `eval-wt-2` expanded
`{{ worktree.dbSlug }}` to `eval_wt_2` while attempting to reuse `main`'s
repository-scoped service.

[`shared_launch_variance_fields`](../../crates/runtree-core/src/inspect.rs#L225-L268)
and its caller at
[`inspect.rs`](../../crates/runtree-core/src/inspect.rs#L906-L927) flag
`sharedIdentityHazard` when launch inputs vary by context records or peer
selections, but never check whether a `scope: repository` service reads
worktree-scoped template variables (`worktree.slug`, `worktree.dbSlug`,
`worktree.slot`, `worktree.branch`, `worktree.path`). Extend
`sharedIdentityHazard` (and surface it in `doctor`) to flag any `worktree.*`
reference inside launch-affecting fields of a `scope: repository` service,
recommending either switching to `scope: worktree` or removing worktree-varying
names from repository-shared commands.

### P1 · Check fixed-port conflicts before running `prepare` tasks

In `edbe9182` (Mastodon), `start -w eval-wt-2` executed worktree `prepare`
tasks (`js-deps`, `vite-build`) for `77.94s` before failing with `PORT_IN_USE`
on `vite=local`'s fixed `route.appPort: 3036` already owned by `main`.

While Review 004's fix placed
[`check_service_fixed_ports_available`](../../crates/runtree-daemon/src/orchestrator.rs#L2430-L2463)
ahead of `beforeStart` at
[`orchestrator.rs`](../../crates/runtree-daemon/src/orchestrator.rs#L1593-L1595),
worktree `prepare` tasks still execute earlier at
[`orchestrator.rs`](../../crates/runtree-daemon/src/orchestrator.rs#L519-L529).
Run a preflight fixed-port conflict pass across all non-reused selected
services before invoking `prepare` so colliding checkouts fail in `<1s`.
Additionally, consider elevating `fixedPortWorktreeHazard`
([`inspect.rs`](../../crates/runtree-core/src/inspect.rs#L897-L904)) into
`doctor` output whenever `defaultPreset` contains a fixed-port service (seen in
both `b5442716` Paperless-ngx and `edbe9182` Mastodon).

### P1 · Schema ergonomics: top-level `x-*` YAML anchor extensions, `prerequisites`/`links` map errors, and `TaskConfig.envPassthrough`

Three schema patterns caused repeated Turn 1 `CONFIG_UNKNOWN_FIELD` /
`CONFIG_INVALID` retries across nearly half the catalog:

- **Top-level `x-*` YAML anchor extensions (`5/16` trials):** `e55e6ee4`
  (Koel), `bed9e84a` (Ghost), `4591433e` (Kafbat), `b3426046` (Qdrant — its
  *only* two CLI errors), and `274263aa` (Polar) tried Docker Compose-style
  top-level extension keys (`x-*`) for reusable YAML anchors and hit
  `CONFIG_UNKNOWN_FIELD` from `deny_unknown_fields` on
  [`RuntreeConfig`](../../crates/runtree-protocol/src/config.rs#L1347-L1349).
  Ignoring top-level `x-*` keys (standard Compose convention) or explicitly
  allowing them in `RuntreeConfig` would eliminate this recurring mistake.
- **`prerequisites` / `links` array-vs-map (`5/16` trials):** `27ebedbe`
  (Mosquitto), `b5442716` (Paperless-ngx), `edbe9182` (Mastodon), and
  `e8ac57f7` (LibreChat) wrote `prerequisites:` as a YAML sequence instead of a
  keyed map on
  [`EnvironmentConfig`](../../crates/runtree-protocol/src/config.rs#L869-L871);
  `82cedf53` (Langfuse) hit the same array-vs-map error on `links:`. Add a
  compact YAML map snippet to the `CONFIG_INVALID` hint when `prerequisites` or
  `links` receives a sequence.
- **`TaskConfig.envPassthrough` (`1/16` trials):** `274263aa` (Polar) tried
  passing `COMPOSE_PROJECT_NAME` directly on a task (`minio-bootstrap`),
  hitting `CONFIG_UNKNOWN_FIELD` on
  [`TaskConfig`](../../crates/runtree-protocol/src/config.rs#L1070-L1072).
  Supporting `envPassthrough` on `TaskConfig` would make standalone tasks
  consistent with services.

### P1 · Tune default HTTP readiness/verify timeouts for cold-compiling dev servers

- In `f7faa8d7` (Plausible), `start -w eval-wt-2` succeeded on `app.ready`
  (`/api/system/health/ready`) and immediately ran `app.verify` HTTP checks
  using [`default_verify_timeout`](../../crates/runtree-protocol/src/config.rs#L273-L275)
  (`15s`), failing Gate 3 (`VERIFY_FAILED`, `4/5`) when `app.register-liveview`
  hit `15002ms` TTFB during Phoenix's first-request compilation of 284 `.ex`
  files (passing `5/5` in `60–127ms` seconds later). Mastodon (`edbe9182`)
  similarly hit `15s` verify timeouts on cold Rails boot in Turn 1 before
  bumping `timeout: 30s`.
- In `bed9e84a` (Ghost), `ready.http` per-probe timeout is bounded by
  `ctx.ready.interval_ms.max(1500)` at
  [`probes.rs`](../../crates/runtree-daemon/src/probes.rs#L1348), causing
  transient probe timeouts while Ember/Vite compiled on first request.
- Document explicit `verify.<id>.timeout` and `ready.interval` guidance for
  cold-compiling frameworks (Phoenix, Rails, Next.js, Ember/Vite), and consider
  allowing a higher per-probe HTTP cap or optional retry-on-timeout in `verify`.

### P2 · Detect leading `exec ` in shell-free `command:` strings

In both `a48a203e` (Excalidraw) and `07aa115a` (Memos), the agent wrote a
single-line `command: exec ...` without shell metacharacters, which parsed as
`LaunchCommand::Direct(["exec", ...])` and failed at
[`pty_manager.rs`](../../crates/runtree-daemon/src/pty_manager.rs#L154-L199)
with `PTY_SPAWN_FAILED` (`No such file or directory`). Either route commands
whose first token is a POSIX shell builtin (`exec`, `export`, `cd`, `.`)
through `LaunchCommand::Shell`, or emit an actionable hint on `PTY_SPAWN_FAILED`
when `argv[0] == "exec"`.

### P2 · Lifecycle ergonomics: `afterStop` cleanup for `main` and benign `callerPath` restarts

- **Auxiliary Docker resources on `main` (`4/16` trials):** `kafbat`
  (`4591433e`), `polar` (`274263aa`), `langfuse` (`82cedf53`), and `librechat`
  (`e8ac57f7`) cleaned linked worktrees via `worktree.preRemove`, but `main`
  has no `afterStop` hook to remove per-run bridge networks or Compose stacks
  when a session ends. Supporting an optional `afterStop` (or service-level
  cleanup hook) would make `stop --all` self-contained without shell `trap`
  boilerplate.
- **Benign `callerPath` `SERVICE_CONFIG_CHANGED` (`2/16` trials):** Both
  `langfuse` (`82cedf53`) and `immich` (`d136ef9c`) hit
  `SERVICE_CONFIG_CHANGED` (`callerPath`) at
  [`pty_manager.rs`](../../crates/runtree-daemon/src/pty_manager.rs#L67) and
  [`pty_manager.rs`](../../crates/runtree-daemon/src/pty_manager.rs#L532-L538)
  when resuming an active run in Turn 2 across minor `PATH` differences even
  though resolved binaries were unchanged.

### P2 · Host evaluation environment follow-up (`scripts/eval-env-setup.sh`)

Three VM-provisioning items surfaced across the full 16-project run and should
be addressed in a separate non-archive PR to `scripts/eval-env-setup.sh`:

1. Add **`libprotobuf-dev`** to the `apt-get` base package list: Ubuntu's
   `protobuf-compiler` omits `/usr/include/google/protobuf/*.proto`, blocking
   `qdrant` builds (`d3ccb148` aborted; succeeded `12/12` in `b3426046` once
   `libprotobuf-dev` was installed).
2. Add **`golang-migrate`** (with ClickHouse driver) so `langfuse`'s
   `migrate-clickhouse` task can run automatically rather than falling back to
   `required: false`.
3. Document cloud-VM egress caveats encountered in `kafbat` (`4591433e`): Maven
   Central HTTP `429` rate-limiting and Temurin JDK `cacerts` not importing the
   VM's proxy root CA automatically.

### Recurring issues

- **Multi-service upstream Compose sanitization (Reviews 002 & 004):**
  `opentelemetry-demo` (`04053aa6`) improved Gate 2 (`10/10`) and teardown, but
  partial `!override` still left 21 wildcard-bound containers, global
  `container_name`s, and `otel-collector` `/:/hostfs:ro` +
  `/var/run/docker.sock:ro` mounts active.
- **Loopback host consistency (`127.0.0.1` vs `localhost`):** In `b5442716`
  (Paperless-ngx), running Angular on `127.0.0.1` while Django's CORS allowlist
  only trusted `localhost` broke browser settings loading despite passing API
  health checks.

## Decisions and follow-up

- Keep all 16 outcomes as recorded (`11` pass, `5` fail).
- Approve **`replayable: true`** for all **11 passing** Round 2 reports
  (verified safe YAML, exact `config_sha256` matches, clean teardown, zero
  personal paths or leftovers):
  - Tier 1: `a48a203e` (`excalidraw`: Node 24, `pnpm@11.28.12`), `07aa115a`
    (`memos`: Go 1.25+, Node 24, pnpm), `e55e6ee4` (`koel`: PHP 8.4+, Composer,
    Node 24, pnpm), `27ebedbe` (`mosquitto`: CMake, C/C++ toolchain,
    `mosquitto` client tools).
  - Tier 2: `0e257888` (`jellyfin`: .NET 10 SDK, Node 24, npm), `bed9e84a`
    (`ghost`: Node 22/24, Yarn, Docker with MySQL/Redis).
  - Tier 3: `4591433e` (`kafbat`: Docker with Kafka + Kafbat API image; source
    Gradle build skipped under Maven Central `429`), `b3426046` (`qdrant`:
    Rust/Cargo, `protoc`, `libprotobuf-dev`, `grpcurl`), `274263aa` (`polar`:
    Python 3.14/`uv`, Node 24, `pnpm@12.25.1`, Docker with Postgres 18, Redis,
    MinIO, Tinybird; `localstack` stays gated behind `confirm: true`).
  - Tier 4: `82cedf53` (`langfuse`: Node 26, `pnpm@12.23.0`, Docker with
    Postgres 17, ClickHouse, Redis, MinIO, Mailpit; `worker-tests`/`azure` stay
    gated behind `confirm: true`; `migrate-clickhouse` requires optional
    `golang-migrate`), `d136ef9c` (`immich`: Node 24, `pnpm@12.26.0`, Rust,
    `mise trust`, Docker with VectorChord Postgres 19, Valkey 9, CPU ML).
- Keep the five failing reports (`b5442716`, `edbe9182`, `f7faa8d7`,
  `e8ac57f7`, `04053aa6`) `replayable: false`.
- Prioritize targeted product PRs (separate from this archive PR) for:
  1. `sharedIdentityHazard` check for `worktree.*` interpolation inside
     `scope: repository` services (`inspect.rs` + `doctor`),
  2. Preflight fixed-port conflict validation before `prepare` tasks
     (`orchestrator.rs`),
  3. Top-level `x-*` YAML extension support, clearer `prerequisites`/`links`
     map hints, and `TaskConfig.envPassthrough` (`config.rs`),
  4. Cold-compile `verify` / `ready.http` timeout guidance and defaults,
  5. Shell builtin (`exec`) detection in `LaunchCommand::Direct`, and
  6. `libprotobuf-dev` + `golang-migrate` additions to
     `scripts/eval-env-setup.sh`.
