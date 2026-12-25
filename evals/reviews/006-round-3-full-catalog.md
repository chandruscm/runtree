# Review 006 · Round 3 full 16-project catalog on `8e6f94a`

Across all 16 pinned OSS projects evaluated fresh on `8e6f94a` (matched 1:1
against [Review 005](005-round-2-full-catalog.md) on `4aad905` with the same
harness, model, thinking level, host class, and pinned SHAs), **13/16 (81.3%)
passed Gates 1–3** (up from **11/16, 68.8%** on `4aad905`), mean rubric rose
from **`11.19/12` to `11.44/12`** (`10/16` perfect `12/12`), total `runtree`
CLI errors plunged **`-38.0%`** (`92 → 57`), total setup time dropped
**`-13.4%`** (`11,121.5s → 9,633.4s`), and total tokens fell **`-5.2%`**
(`4,493,898 → 4,259,228`). However, formal 4/4 pass rate dipped from `11/16` to
**`9/16` (56.3%)** because **five consecutive trials with worktree/run-scoped
Docker wrappers** (`kafbat`, `langfuse`, `librechat`, `immich`, and
`opentelemetry-demo`) exposed a **P0 `runtree` product bug**:
`runtree wt rm <worktree> --force` forwards Git's `--force` flag into
`StopOptions { force: true }` (`SIGKILL`) at
[`worktree.rs#L440-L448`](../../crates/runtree-cli/src/worktree.rs#L440-L448),
bypassing shell `trap` cleanup handlers and stranding `eval-wt-2` containers
while identically configured `main` containers tore down 100% cleanly on
`runtree stop --all`. Alongside this suite, Round 3 also executed the inaugural
10-trial Day-2 Debug Pilot (`D1`–`D5` guided + cold, **10/10 pass**,
`7.8/8` guided vs `6.2/8` cold), documented in
[Debug Review 001](../debug/reviews/001-logging-adoption-pilot.md).

## Reports processed

- [4badf1d0](../reports/2026-12-25_excalidraw_antigravity-gemini-helium-high-4badf1d0.md) — Excalidraw, fresh, pass (`4/4`, `12/12`)
- [5a9e7e32](../reports/2026-12-25_memos_antigravity-gemini-helium-high-5a9e7e32.md) — Memos, fresh, pass (`4/4`, `12/12`)
- [23450dd9](../reports/2026-12-25_koel_antigravity-gemini-helium-high-23450dd9.md) — Koel, fresh, pass (`4/4`, `12/12`)
- [fb2f4219](../reports/2026-12-25_mosquitto_antigravity-gemini-helium-high-fb2f4219.md) — Mosquitto, fresh, pass (`4/4`, `12/12`)
- [caf596e8](../reports/2026-12-25_jellyfin_antigravity-gemini-helium-high-caf596e8.md) — Jellyfin, fresh, pass (`4/4`, `12/12`)
- [38478378](../reports/2026-12-25_paperless-ngx_antigravity-gemini-helium-high-38478378.md) — Paperless-ngx, fresh, fail at Gate 3 (`3/4`, `10/12`)
- [96ea12e3](../reports/2026-12-25_mastodon_antigravity-gemini-helium-high-96ea12e3.md) — Mastodon, fresh, fail at Gate 3 (`3/4`, `10/12`)
- [fecb0d5a](../reports/2026-12-25_ghost_antigravity-gemini-helium-high-fecb0d5a.md) — Ghost, fresh, pass (`4/4`, `12/12`)
- [0fc0a679](../reports/2026-12-25_kafbat_antigravity-gemini-helium-high-0fc0a679.md) — Kafbat, fresh, blocked (`blocker_category: agent`, `1/4`, excluded from pass rates; superseded by `8fe767b6`)
- [8fe767b6](../reports/2026-12-25_kafbat_antigravity-gemini-helium-high-8fe767b6.md) — Kafbat, fresh, fail at Gate 4 (`3/4`, `11/12`)
- [89dd1261](../reports/2026-12-25_qdrant_antigravity-gemini-helium-high-89dd1261.md) — Qdrant, fresh, pass (`4/4`, `12/12`, `0` CLI errors)
- [b92a1a94](../reports/2026-12-25_plausible_antigravity-gemini-helium-high-b92a1a94.md) — Plausible, fresh, pass (`4/4`, `12/12`)
- [47570d2b](../reports/2026-12-25_polar_antigravity-gemini-helium-high-47570d2b.md) — Polar, fresh, blocked (`blocker_category: agent`, `1/4`, excluded from pass rates; superseded by `ab3ec9a5`)
- [ab3ec9a5](../reports/2026-12-25_polar_antigravity-gemini-helium-high-ab3ec9a5.md) — Polar, fresh, pass (`4/4`, `11/12`, `1` CLI error)
- [556b2c1e](../reports/2026-12-25_langfuse_antigravity-gemini-helium-high-556b2c1e.md) — Langfuse, fresh, fail at Gate 4 (`3/4`, `11/12`)
- [55787c36](../reports/2026-12-25_librechat_antigravity-gemini-helium-high-55787c36.md) — LibreChat, fresh, fail at Gate 4 (`3/4`, `12/12`)
- [9d87782e](../reports/2026-12-25_immich_antigravity-gemini-helium-high-9d87782e.md) — Immich, fresh, fail at Gate 4 (`3/4`, `12/12`)
- [96eb71d8](../reports/2026-12-25_opentelemetry-demo_antigravity-gemini-helium-high-96eb71d8.md) — OpenTelemetry Demo, fresh, fail at Gate 1 (`0/4`, `10/12`)

## Evidence and limits

All 16 comparable trials (plus 2 transparently archived `blocked` retries,
`0fc0a679` and `47570d2b`) ran against one clean release build of
`8e6f94a7af98f0dd87d2b8ff1b63d5bb480f9913` (`runtree 0.1.0-alpha.3`,
`runtree_dirty: false`,
`binary_sha256: 23bd84262b3a534d96774a1ea82989e5a274e77b3879dfbd585e1263cd89291e`),
Antigravity CLI `1.6.1`, and `gemini-helium-high` at high thinking on the same
Ubuntu 24.04.5 LTS `x86_64` cloud VM class (`4` vCPUs, `15.64 GiB` RAM, Docker
`29.10.0`, Compose `v5.8.0`), provisioned via `scripts/eval-env-setup.sh --all`
(now including `libprotobuf-dev` and `golang-migrate`). Every comparable trial
ran two headless `agy` turns rooted inside a fresh pinned clone with isolated
`RUNTREE_HOME` and `COMPOSE_PROJECT_NAME`, audited via `audit_agy.py`
(`16/16` uncontaminated, `16/16` `gemini-helium-high` model pin verified). All
setup daemons were stopped before Gate 2 cold-start measurements, and every web
UI oracle ran live in Chromium (simultaneously across both checkouts in Gate 3).

Two blocked attempts (`blocker_category: agent`, excluded from pass rates per
protocol) occurred during Turn 1 due to `agy 1.6.1` headless background-command
waiting (`root agent idle; waiting up to 30m0s for 1 background task(s)`):
- `0fc0a679` (Kafbat): `agy` background-task event stall on step 103 until the
  30m timeout; retried cleanly as `8fe767b6`.
- `47570d2b` (Polar): Setup Agent omitted the heredoc on a second
  `docker compose -f - config` call at step 91, deadlocking on open PTY stdin
  with no headless wake-up mechanism; retried cleanly as `ab3ec9a5`.

Outcome summary by tier (`16` comparable trials):

- **Tier 1 (4/4 pass, 48/48 rubric):** Excalidraw (`12/12`), Memos (`12/12`),
  Koel (`12/12`), Mosquitto (`12/12`).
- **Tier 2 (2/4 pass, 44/48 rubric):** Jellyfin (`12/12`), Ghost (`12/12`,
  `-47.7%` faster setup); Paperless-ngx progressed from Gate 2 fail to Gate 3
  fail (`3/4`, `10/12`, live CORS + doc ingestion passed; fixed `backend:8000`
  failed fast in `0.868s`), Mastodon held at Gate 3 fail (`3/4`, `10/12`,
  fixed `vite:3036` failed fast in `1.54s`, `-21.3%` fewer tokens).
- **Tier 3 (3/4 pass, 46/48 rubric):** Qdrant (`12/12`, **`0` CLI errors**),
  Plausible (**flipped fail → `4/4` pass, `12/12`**, CLI errors `12 → 2`),
  Polar (`11/12`, **`1` CLI error**, `-19.3%` setup time, `-35.0%` cold start);
  Kafbat passed Gates 1–3 cleanly (`11/12`, `-29.2%` tokens) before failing
  Gate 4 on `wt rm --force` `SIGKILL`.
- **Tier 4 (0/4 formal pass; 3/4 passed Gates 1–3, 45/48 rubric):** Langfuse
  (`11/12`, `-27.7%` setup time, both Prisma `539` + ClickHouse `24` migrations
  passed on both checkouts), LibreChat (**flipped Gate 3 fail → Gate 3 pass,
  `12/12`**, `-47.0%` setup time, `-17.1%` tokens), and Immich (`12/12`,
  `-16.8%` setup time, `-25.2%` cold start, `2` CLI errors) all passed Gates
  1–3 cleanly and failed **only Gate 4** due to `wt rm --force` `SIGKILL` (plus
  `5s` default `stopTimeout` on `langfuse` `main`). OpenTelemetry Demo improved
  to `10/12` rubric by running **50 simultaneous containers** with zero
  wildcard ports and cross-isolated Jaeger traces, while failing Gate 1
  (`otel-collector` `/hostfs` + `/var/run/docker.sock`), Gates 2–3 (`demo.loadgen`
  upstream image drift `7/8`), and Gate 4 (`wt rm --force` `SIGKILL`).

Limits: each project has a single comparable observation per commit, so
individual timing swings reflect run-to-run variance; focus on cross-catalog
aggregates, gate transitions, and repeated structural failures.

## Matched 16-project progression (`4aad905` → `8e6f94a`)

| Project | Round 2 (`4aad905`) | Round 3 (`8e6f94a`) | Gates | G1–3 | Rubric | Setup (`s`) | Cold (`s`) | Tokens | CLI Errs | Key Delta / Signal |
|---|---|---|---|---|---:|---:|---:|---:|---:|---|
| `excalidraw` | `a48a203e` pass | `4badf1d0` pass | `4/4→4/4` | `3/3→3/3` | `12→12` | `622.5→667.2` (`+7.2%`) | `3.7→9.4` | `191,779→204,310` (`+6.5%`) | `7→7` | Stable `12/12` pass |
| `memos` | `07aa115a` pass | `5a9e7e32` pass | `4/4→4/4` | `3/3→3/3` | `12→12` | `348.4→323.4` (`-7.2%`) | `3.3→4.7` | `201,919→194,250` (`-3.8%`) | `3→2` | Clean `x-*` anchors; faster setup |
| `koel` | `e55e6ee4` pass | `23450dd9` pass | `4/4→4/4` | `3/3→3/3` | `12→12` | `465.9→496.0` (`+6.5%`) | `7.3→6.4` | `343,855→279,143` (`-18.8%`) | `8→1` | `x-*` anchors cut CLI errors `8→1` |
| `mosquitto` | `27ebedbe` pass | `fb2f4219` pass | `4/4→4/4` | `3/3→3/3` | `12→12` | `158.5→207.0` (`+30.6%`) | `0.9→1.0` | `183,305→184,661` (`+0.7%`) | `2→3` | Stable `12/12` pass |
| `jellyfin` | `0e257888` pass | `caf596e8` pass | `4/4→4/4` | `3/3→3/3` | `12→12` | `283.4→276.7` (`-2.4%`) | `12.9→15.6` | `155,235→150,086` (`-3.3%`) | `0→1` | Stable `12/12` pass |
| `paperless-ngx` | `b5442716` fail G2 | `38478378` fail G3 | `2/4→3/4` | `1/3→2/3` | `9→10` | `619.8→439.9` (`-29.0%`) | `33.1→24.1` | `324,589→279,669` (`-13.8%`) | `7→5` | G2 fixed; G3 failed fast (`0.868s`) pre-`prepare` |
| `mastodon` | `edbe9182` fail G3 | `96ea12e3` fail G3 | `3/4→3/4` | `2/3→2/3` | `10→10` | `414.6→352.9` (`-14.9%`) | `19.8→25.0` | `264,560→208,222` (`-21.3%`) | `5→3` | G3 failed fast (`1.54s` vs `77.94s`) pre-`prepare` |
| `ghost` | `bed9e84a` pass | `fecb0d5a` pass | `4/4→4/4` | `3/3→3/3` | `12→12` | `1232.8→644.3` (`-47.7%`) | `20.9→21.4` | `358,065→344,345` (`-3.8%`) | `12→4` | `-47.7%` setup time, CLI errors `12→4` |
| `kafbat` | `4591433e` pass | `8fe767b6` fail G4 | `4/4→3/4` | `3/3→3/3` | `11→11` | `427.2→590.4` (`+38.2%`) | `24.1→29.7` | `420,290→297,515` (`-29.2%`) | `6→9` | G1–3 pass; G4 `wt rm --force` `SIGKILL` (2 containers) |
| `qdrant` | `b3426046` pass | `89dd1261` pass | `4/4→4/4` | `3/3→3/3` | `12→12` | `613.8→673.5` (`+9.7%`) | `0.7→1.9` | `202,440→188,705` (`-6.8%`) | `2→0` | `0` CLI errors (`x-*` anchor fix validated) |
| `plausible` | `f7faa8d7` fail G3 | `b92a1a94` pass | `3/4→4/4` | `2/3→3/3` | `11→12` | `1376.1→1408.1` (`+2.3%`) | `18.8→24.8` | `317,104→260,883` (`-17.7%`) | `12→2` | **Flipped fail → pass** (`7/7` verify, CLI errors `12→2`) |
| `polar` | `274263aa` pass | `ab3ec9a5` pass | `4/4→4/4` | `3/3→3/3` | `12→11` | `1073.2→866.4` (`-19.3%`) | `112.3→73.0` | `342,512→514,906` (`+50.3%`) | `8→1` | `0` Turn 1 errors; `-35.0%` cold start |
| `langfuse` | `82cedf53` pass | `556b2c1e` fail G4 | `4/4→3/4` | `3/3→3/3` | `11→11` | `1235.2→892.9` (`-27.7%`) | `39.6→37.2` | `286,341→278,953` (`-2.6%`) | `9→7` | Dual PG+CH migrations pass; G4 `wt rm --force` + `5s` timeout |
| `librechat` | `e8ac57f7` fail G3 | `55787c36` fail G4 | `3/4→3/4` | `2/3→3/3` | `10→12` | `950.9→504.2` (`-47.0%`) | `9.9→26.4` | `377,958→313,466` (`-17.1%`) | `7→4` | **G3 flipped fail → pass** (`12/12`); G4 `wt rm --force` `SIGKILL` |
| `immich` | `d136ef9c` pass | `9d87782e` fail G4 | `4/4→3/4` | `3/3→3/3` | `12→12` | `773.7→643.9` (`-16.8%`) | `25.5→19.1` | `277,379→268,041` (`-3.4%`) | `1→2` | G1–3 pass (`-25.2%` cold start); G4 `wt rm --force` `SIGKILL` |
| `opentelemetry-demo` | `04053aa6` fail G1 | `96eb71d8` fail G1 | `2/4→0/4` | `1/3→0/3` | `9→10` | `525.5→646.6` (`+23.1%`) | `57.0→60.9` | `246,567→292,073` (`+18.5%`) | `3→6` | **50 concurrent containers, 0 wildcard ports**; G1 mounts, `loadgen` drift, G4 `SIGKILL` |
| **16-Project Total / Mean** | **11/16 pass** | **9/16 pass (13/16 G1–3)** | `3.56→3.38` | **`2.56→2.69`** | **`11.19→11.44`** | **`11121.5→9633.4` (`-13.4%`)** | — | **`4,493,898→4,259,228` (`-5.2%`)** | **`92→57` (`-38.0%`)** | Review 005 fixes validated; P0 `wt rm --force` `SIGKILL` masked +2 pass gain |

### Verification of [Review 005](005-round-2-full-catalog.md) fixes on `8e6f94a`

- **Confirmed fixed — `sharedIdentityHazard` for `worktree.*` on `scope: repository` (Review 005 P0):** Zero `SERVICE_CONFIG_CHANGED` Gate 3 failures across all 16 trials (down from `2/16` in Round 2: both `librechat` `55787c36` and `opentelemetry-demo` `96eb71d8` switched cleanly to `scope: run` per-run isolated containers/networks!).
- **Confirmed fixed — Pre-`prepare` fixed-port fail-fast (Review 005 P1):** Both `paperless-ngx` (`38478378`: `0.868s`) and `mastodon` (`96ea12e3`: `1.54s`, down from `77.94s` in Round 2) failed immediately with `PORT_IN_USE` before wasting minutes running worktree `prepare` tasks.
- **Confirmed fixed — Top-level `x-*` YAML anchor extensions (Review 005 P1):** Adopted across `koel`, `memos`, `ghost`, `qdrant`, `plausible`, `polar`, `langfuse`, `librechat`, `immich`, and `opentelemetry-demo` with **zero** `CONFIG_UNKNOWN_FIELD` errors on `RuntreeConfig`, driving the `-38.0%` catalog-wide drop in CLI errors (`92 → 57`, with `qdrant` hitting `0` CLI errors and `koel`/`polar` hitting `1`).
- **Confirmed fixed — Leading `exec ` in shell-free `command:` strings (Review 005 P2):** Zero `PTY_SPAWN_FAILED` errors on `exec ...` across all 16 trials.
- **Confirmed fixed — Host env updates (`libprotobuf-dev`, `golang-migrate`):** `qdrant` (`89dd1261`) built cleanly without ad-hoc apt installs, and `langfuse` (`556b2c1e`) ran both `migrate-postgres` (`539` migrations) and `migrate-clickhouse` (`24` tables) cleanly on both checkouts.

## Findings and proposed priorities

### P0 · `runtree wt rm <worktree> --force` sends `SIGKILL` (`StopOptions { force: true }`), stranding Docker containers (`5/5` controlled A/B reproductions)

Every single Round 3 trial where `eval-wt-2` owned a `scope: run` or `scope: worktree` Docker/Compose wrapper with a shell `trap` cleanup handler failed Gate 4 teardown — **5 out of 5** (`kafbat` `8fe767b6`: `2` containers + network; `langfuse` `556b2c1e`: `5` containers + network; `librechat` `55787c36`: `3` containers + network; `immich` `9d87782e`: `3` containers; `opentelemetry-demo` `96eb71d8`: `25` containers + network).

Four of those five (`kafbat`, `librechat`, `immich`, `opentelemetry-demo`) provided a **100% controlled A/B proof**: `runtree stop --all` (without `--force`) stopped and removed **100% of `main`'s identically configured containers (`33/33` containers across those 4 trials, `0` leftovers)**, while `runtree wt rm eval-wt-2 --force` stranded **100% of `eval-wt-2`'s identical containers (`33/33` surviving)**! (By contrast, `plausible` and `polar` passed Gate 4 only because their Docker containers were `scope: repository` owned by `main`, so `wt rm --force` did not kill them and `stop --all` later stopped them gracefully.)

**Root cause:** In [`crates/runtree-cli/src/worktree.rs#L436-L448`](../../crates/runtree-cli/src/worktree.rs#L436-L448), `WtCommands::Rm { worktree, force }` passes Git's `--force` worktree-removal flag straight into `stop_all_deployments`:

```rust
stop_all_deployments(
    ctx,
    Some(&target.path),
    &StopOptions {
        force,
        ..Default::default()
    },
)
```

In `runtree-daemon`, `StopOptions { force: true }` sends `SIGKILL` immediately instead of graceful `SIGINT`/`SIGTERM` + `stopTimeout`, which makes it impossible for any shell `trap cleanup INT TERM EXIT` (or child `docker compose down` / `docker rm -f`) to run.

**Proposed fix:** Decouple Git's `--force` worktree-removal flag from `StopOptions.force`. `wt rm --force` should always attempt a graceful stop (`force: false`, honoring each service's `stopSignal` and `stopTimeout`) first, escalating to `SIGKILL` only after `stopTimeout` expires (or if a separate explicit `--kill` flag is requested). Add a daemon integration test asserting that `wt rm <wt> --force` delivers `SIGTERM` to a running child with a `trap` handler before removing the worktree.

### P1 · Default `stopTimeout: 5s` truncates multi-container `docker compose down` traps

In `langfuse` (`556b2c1e`), even on `main` during graceful `runtree stop --all`, `langfuse-main-postgres` and `langfuse-main-clickhouse` survived teardown because `infra=dev` omitted `stopTimeout:`, inheriting [`default_stop_timeout()`](../../crates/runtree-protocol/src/config/primitives.rs#L203-L205) (`"5s"`). Stopping a 5-container Compose stack (`redis`, `minio`, `mailpit`, `postgres`, `clickhouse`) took `>5s`, so the daemon sent `SIGKILL` to `cleanup()` after 3 containers stopped.

**Proposed fix:** Raise `default_stop_timeout()` to `"15s"` (or `"10s"`), and/or emit a `doctor` warning when a service whose `command` invokes `docker compose` or `docker run` omits an explicit `stopTimeout` (recommended `>= 15s`–`30s`).

### P1 · Recurring fixed `appPort` rationalization on frontend-configured dev servers (`paperless-ngx`, `mastodon`)

Both Tier 2 failures (`paperless-ngx` `38478378` on `backend=local` `appPort: 8000` and `mastodon` `96ea12e3` on `vite=local` `appPort: 3036`) repeated Round 2's pattern: when upstream config files declare a literal default port (`environment.ts` `http://localhost:8000`, `config/vite.yml` `port: 3036`), the Setup Agent accepts a fixed `appPort` even though both frameworks support dynamic port overrides (`PROXY_TARGET` / `ng serve --proxy-config`, `VITE_RUBY_PORT`). Both failed fast at Gate 3 (`0.868s` and `1.54s`), proving the pre-`prepare` check works, yet `defaultPreset` still contained a fixed-port service that cannot run concurrently in a second worktree.

**Proposed fix:** Surface `fixedPortWorktreeHazard` prominently in `runtree doctor` (and `runtree inspect --text`) whenever a `defaultPreset` service pins `route.appPort` or a numeric `ports.<name>`, and strengthen `runtree prompt setup` guidance to treat hardcoded frontend/config dev ports as overridable (proxy config, env var, or runtime wrapper) rather than immutable fixed-port justifications.

### P2 · Allow `OPTIONS` in `verify.<check>.method` for CORS preflight verification

In `paperless-ngx` (`38478378`), the Setup Agent attempted a true CORS preflight verification check (`method: OPTIONS`) and hit `CONFIG_INVALID` because [`validate.rs#L1298-L1309`](../../crates/runtree-protocol/src/config/validate.rs#L1298-L1309) restricts HTTP methods to `"GET" | "HEAD" | "POST" | "PUT" | "PATCH" | "DELETE"`. Adding `"OPTIONS"` to that allowlist enables declarative CORS preflight verification (`Access-Control-Allow-Origin` / `Access-Control-Allow-Methods`) without shelling out to `curl`.

### P2 · Harness reliability observation (`agy 1.6.1` headless background-command stalls)

Two Turn 1 attempts (`0fc0a679` Kafbat and `47570d2b` Polar) stalled under `agy 1.6.1` headless `-p` mode (`root agent idle; waiting up to 30m0s for 1 background task(s)`), where a backgrounded shell command had no wake-up or timeout callback to let the agent cancel or recover. This is an external harness limitation (recorded transparently as `blocker_category: agent`, `comparable: false`), not a `runtree` defect.

### Recurring issues

- **Upstream Compose host-socket / `/hostfs` mounts (`opentelemetry-demo` `96eb71d8`, Reviews 004 & 005):** Round 3 achieved a major milestone by clearing all 25+ global `container_name`s (`!reset null`) and all 21 wildcard ports (`!reset []`) via stdin Compose override — running 50 simultaneous containers cleanly — but `otel-collector` still kept `/:/hostfs:ro` and `/var/run/docker.sock:ro` without stripping or gating behind `confirm: true`.

## Cross-reference: Day-2 Debug Pilot

Round 3 also introduced the 10-trial Day-2 Debug Pilot (`evals/debug/reports/`,
analyzed in [Debug Review 001](../debug/reviews/001-logging-adoption-pilot.md)),
testing `runtree logs` / `runtree status` / `runtree verify` adoption across 5
controlled fault scenarios (`D1`–`D5`) in paired `guided` vs `cold` modes:
- **10/10 PASS** (`40/40` gates, `0` canary leaks).
- `guided` scored **`7.8/8`** mean rubric vs **`6.2/8`** `cold` (`+25.8%`),
  with `guided` achieving `100%` `runtree`-first log inspection and `6.0%` fewer
  tokens (`80,104` vs `85,200` mean), while exposing a minor P2 `--tail`
  truncation UX quirk in `runtree logs`.

## Decisions and fixture approvals

All **9 newly passing safe Round 3 reports** have been audited for secret
hygiene, zero personal paths, exact `config_sha256` match, reproducible
prerequisites, and clean 4/4 gate verification, and are approved as
`replayable: true` fixtures on `8e6f94a`:

- `4badf1d0` (`excalidraw`, `12/12`)
- `5a9e7e32` (`memos`, `12/12`)
- `23450dd9` (`koel`, `12/12`)
- `fb2f4219` (`mosquitto`, `12/12`)
- `caf596e8` (`jellyfin`, `12/12`)
- `fecb0d5a` (`ghost`, `12/12`)
- `89dd1261` (`qdrant`, `12/12`)
- `b92a1a94` (`plausible`, `12/12` — **first replayable Plausible fixture in the archive!**)
- `ab3ec9a5` (`polar`, `11/12`)

**Recommended immediate follow-up before Round 4:** Fix the P0 `wt rm --force`
`SIGKILL` bug in [`worktree.rs#L440-L448`](../../crates/runtree-cli/src/worktree.rs#L440-L448),
bump `default_stop_timeout()` in
[`primitives.rs#L203-L205`](../../crates/runtree-protocol/src/config/primitives.rs#L203-L205),
and allow `OPTIONS` in
[`validate.rs#L1301`](../../crates/runtree-protocol/src/config/validate.rs#L1301).
Once `wt rm --force` stops containers gracefully, `kafbat`, `langfuse`,
`librechat`, and `immich` are all expected to convert directly from Gate 4
failures back to `4/4` passes (pushing the catalog pass rate to `13/16` / `81.3%`).
