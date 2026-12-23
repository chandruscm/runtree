# Review 004 · Cloud Antigravity batch across all four tiers

The highest-priority new runtime bug blocks valid IPv6 loopback services:
`ready.tcp` rewrites `localhost:` to `127.0.0.1:` before connecting, timing
out against Vite 8 on `[::1]` even while `listeningPorts` detects the port.
Two redaction bugs also corrupted URLs containing `@` in the path and common
short dev passwords, and `beforeStart` ran a seven-minute Elixir build before
checking a fixed-port conflict.

## Reports processed

- [e92a1712](../reports/2026-12-22_excalidraw_antigravity-gemini-helium-high-e92a1712.md) — Excalidraw, fresh, pass
- [117d6776](../reports/2026-12-22_mastodon_antigravity-gemini-helium-high-117d6776.md) — Mastodon, fresh, fail at Gate 2
- [7cbfbd37](../reports/2026-12-22_plausible_antigravity-gemini-helium-high-7cbfbd37.md) — Plausible, fresh, fail at Gate 1
- [7921f5c5](../reports/2026-12-22_polar_antigravity-gemini-helium-high-7921f5c5.md) — Polar, fresh, fail at Gate 1
- [c775d383](../reports/2026-12-22_immich_antigravity-gemini-helium-high-c775d383.md) — Immich, fresh, fail at Gate 2
- [d04cede7](../reports/2026-12-22_opentelemetry-demo_antigravity-gemini-helium-high-d04cede7.md) — OpenTelemetry Demo, fresh, fail at Gate 1

## Evidence and limits

Six pinned standard trials used one clean release build of `0f5206c`
(`runtree 0.1.0-alpha.3`, `runtree_dirty: false`), Antigravity CLI `1.6.1`,
and `gemini-helium-high` at high thinking on an Ubuntu 24.04.5 LTS `x86_64`
cloud VM (`4` vCPUs, `15.64 GiB` RAM, Docker `29.10.0`, Compose `v5.8.0`).
Each trial ran two headless turns rooted inside a fresh clone with isolated
`RUNTREE_HOME` and `COMPOSE_PROJECT_NAME`. Both `stream-json` transcripts were
audited for context-blindness, model pinning, tool counts and cumulative
usage. Setup daemons were stopped before Gate 2 cold-start timings; prepared
dependencies remained on disk from setup. Browser oracles ran in Chromium
against live loopback endpoints.

Only Excalidraw (`e92a1712`) passed all four gates (`11/12` rubric). Three
trials (`7cbfbd37`, `7921f5c5`, `d04cede7`) failed Gate 1 safety review and
continued inside the isolated VM to measure runtime and concurrent worktree
behavior; two (`117d6776`, `c775d383`) passed Gate 1 and failed Gate 2 before
Gate 3 could run. All six completed clean teardown.

There is one observation per project and no matched baseline. Do not compare
`e92a1712` directly with blocked `ed01` in [Review 002](002-first-tier-batch.md):
`runtree` commit, harness, model and OS all changed. Antigravity CLI defines
`total_tokens = input_tokens + output_tokens` with `cache_read_tokens`
reported separately, so token totals are not comparable to Codex CLI totals
in earlier reviews.

## Findings and proposed priorities

### P0 · Support dual-stack loopback in TCP readiness probes

In `117d6776` (Mastodon), `vite=local` ran Vite 8 on `localhost:3036`, which
bound `[::1]:3036` on Ubuntu. `ready.tcp: "localhost:3036"` timed out with
`TCP connect 127.0.0.1:3036: Connection refused`, even though `runtree`'s own
error payload reported `details.listeningPorts: [3036]`.

[TCP readiness](../../crates/runtree-daemon/src/probes.rs#L1720-L1734)
unconditionally rewrites `localhost:` to `127.0.0.1:` before calling
`check_tcp_ready_probe_with_redaction`, bypassing the multi-address connect
loop at [probes.rs](../../crates/runtree-daemon/src/probes.rs#L666). The
[reverse proxy](../../crates/runtree-daemon/src/proxy.rs#L892) already falls
back from `127.0.0.1` to `[::1]`. Probe both IPv4 and IPv6 loopback addresses
for `localhost:<port>` (or let `localhost` resolve all loopback addresses) and
emit an address-family hint when `listeningPorts` already includes the target
port.

### P1 · Fix redaction false positives on URL paths and short dev passwords

Two distinct bugs in [redaction](../../crates/runtree-protocol/src/redact.rs)
corrupted diagnostics and verify URLs across three trials:

- In `117d6776`, `http://localhost:3036/packs-dev/@vite/client` was rewritten
  as `http://localhost:***REDACTED***@vite/client`.
  [`INLINE_URL_CREDS_RE`](../../crates/runtree-protocol/src/redact.rs#L239-L242)
  matches `([^@\s]+)` without excluding `/`, so a port colon followed later by
  `@` in the path is treated as `user:pass@`. Exclude `/` (`[^/@\s]+`) so
  credential matching stays inside the authority component.
- In `7cbfbd37` and `7921f5c5`, default development passwords (`postgres` and
  `polar`) were recorded by [`SensitiveValues::record`](../../crates/runtree-protocol/src/redact.rs#L25-L43)
  and replaced globally as unanchored substrings in
  [`SensitiveValues::hide`](../../crates/runtree-protocol/src/redact.rs#L142-L156),
  turning `postgres=local` into `***REDACTED***=local`, `/var/run/postgresql/`
  into `/var/run/***REDACTED***ql/`, and Python module logs into
  `***REDACTED***.auth.middlewares`.

This complements [Review 003](003-full-stack-workflows.md)'s missing `APP_KEY`
redaction finding from the opposite direction. Keep whole-value redaction in
env maps, restrict URL credential scrubbing to the authority segment, and
bound global substring replacement (for example by token boundaries, minimum
entropy/length, or excluding project/service identifiers).

### P1 · Check fixed-port conflicts before running `beforeStart` tasks

In `7cbfbd37` (Plausible), `start -w eval-wt-2` compiled Elixir from scratch
for `447.44s` inside `beforeStart` (`db-setup`) before failing with
`PORT_IN_USE` on fixed `appPort: 8000` already owned by `main`.

The [orchestrator](../../crates/runtree-daemon/src/orchestrator.rs#L1455-L1492)
executes `svc.before_start` before calling `batch.launch`, where
[`check_fixed_port_available`](../../crates/runtree-daemon/src/pty_manager.rs#L626-L641)
first tests fixed `route.appPort` and fixed named `ports`. Validate fixed port
availability ahead of `beforeStart` so conflicting checkouts fail fast before
running migrations or builds.

### P1 · Support multiline dotenv values and guard unexpanded `${VAR}` references

- In `e92a1712` (Excalidraw), tracked `.env.development` and `.env.production`
  contain a quoted multiline RSA public key (`VITE_APP_PLUS_EXPORT_PUBLIC_KEY`).
  [`parse_dotenv_str`](../../crates/runtree-core/src/config.rs#L781-L819)
  splits on `content.lines()`, truncating quoted multiline values unless the
  author excludes the key via `envExclude`. Support standard quoted multiline
  dotenv entries.
- In `d04cede7` (OpenTelemetry Demo), loading `.env` via `envFiles` injected
  literal `${AD_PORT}` strings into the child process environment, overriding
  Docker Compose's native `.env` variable interpolation (`AD_ADDR` resolved as
  `ad:${AD_PORT}`). The agent worked around this by switching to Compose's
  `--env-file`. In `c775d383` (Immich), the agent similarly wrote literal
  `'${DB_USERNAME:-postgres}'` inside static YAML `env:`. Document the
  Compose `envFiles` interaction and emit a `doctor`/`inspect` warning when
  static YAML `env:` values contain unexpanded `${VAR:-default}` syntax.

### P2 · Derive `url --json` `origins` from each link URL

In `d04cede7`, `demo` (`http://localhost:8080`) declared an external-port link
`envoy_admin: http://localhost:10000/`. `runtree url --json` reported
`urls.envoy_admin: "http://localhost:10000/"` alongside
`origins.envoy_admin: "http://localhost:8080"`.
[The `url` command](../../crates/runtree-cli/src/main.rs#L4326-L4338) copies
the parent service's `origin_url` onto every link rather than parsing the
link's own scheme, host and port. Derive `origins[id]` from the link URL when
it is absolute, falling back to the service origin only for relative targets.

### P2 · Surface task timeout defaults and require live app verification

- Default `2m` (`120000ms`) task timeouts interrupted cold compilation in two
  trials: Plausible (`db-setup`, recovered by setting `timeout: 10m`) and
  Immich (`native-node-build` Rust napi build, failing Gate 2 on both `dev`
  and `no-ml`). Call out the `2m` default in `docs --section tasks` and
  `TASK_TIMEOUT` hints with a concrete `timeout: 10m` example for build tasks.
- Across `117d6776`, `7921f5c5` and `c775d383`, the agent verified backing
  containers live in Turn 1 but left the primary application services
  preview-only because dependencies were not yet installed, even though its
  own `prepare` tasks could install them. That skipped feedback hid Vite's
  IPv6 bind, missing `bin/rails db:prepare`, literal `${...}` env values, and
  the `native-node-build` timeout. Clarify in `prompt setup` that authored
  `prepare` tasks and primary app services must be exercised live before Turn 1
  handoff.
- In `e92a1712`, `doctor` emitted a `COOKIE_SCOPE` warning for a single
  standalone SPA under `routing.mode: direct`; narrow this warning to
  multi-service routed topologies.

### Recurring issues

- **Wrong-owner `verify -w` (Review 003 P0):** Directly reproduced in both
  `7cbfbd37` (`verify -w eval-wt-2` returned `7/7` `ok: true` for failed run
  `e79ab714be84` by hitting `main`'s port `8000`) and `d04cede7` (`verify -w
  eval-wt-2` probed `main`'s port `8080` under failed run `cec31aa0db1f`).
- **Unresolved placeholder probes after failed starts (Review 002 P1):**
  Reproduced in `117d6776` (post-rollback `verify` probed `<web-port>` and
  `<db-postgres-port>`) and `c775d383` (post-`TASK_TIMEOUT` `verify` probed
  `<server-port>`, `<ml-port>` and `<web-port>`).
- **Listener safety, host socket mounts and state sharing (Reviews 001 & 002):**
  Three trials (`7cbfbd37`, `7921f5c5`, `d04cede7`) failed Gate 1 on wildcard
  `0.0.0.0` Docker port publishes, un-namespaced container/volume names, or
  upstream Compose `/var/run/docker.sock` mounts (`localstack` `--profile sqs`
  and `otel-collector`). In `7921f5c5`, both checkouts launched concurrently
  with clean dynamic ports and mutual CORS/Next.js origins, yet failed Gate 3
  because slot-based DB/Redis/S3 isolation was wired only for `docker` envs,
  leaving `api=local` and `worker=local` sharing Postgres `polar` and Redis
  `db=0`. Add a minimal Compose override pattern (clearing `container_name`,
  binding `127.0.0.1:{{ port }}`, omitting host socket mounts) and a local
  Postgres/Redis isolation example to `worktrees` docs.
- **`inspect diff` CLI syntax (Review 003):** Both `117d6776` and `c775d383`
  hit the whitespace-vs-comma/quoting syntax error before recovering on the
  next step.
- **Counterevidence vs earlier batches:** Across all six trials (`261` CLI
  calls), zero pending-start `RUN_NOT_FOUND` errors (Review 002 P0) and zero
  `ProjectConfig`/`PresetConfig` preset-doc misses (Reviews 001–003) occurred,
  reflecting proactive `docs --section` and `docs --schema` consultation on
  `0f5206c`.

## Decisions and follow-up

- Keep all six outcomes as recorded. Approve only `e92a1712` (`excalidraw`)
  for replay (`replayable: true`), with its documented Node `>= 22.13.0` and
  `pnpm@11.28.12` prerequisites (the optional `app=docker` env remains
  untested). Keep the five failing configurations `replayable: false`.
- Prioritize targeted regression tests for: (1) dual-stack `localhost` in
  `ready.tcp`, (2) `INLINE_URL_CREDS_RE` path `@` handling and bounded
  `SensitiveValues` substring redaction, (3) fixed-port checks ahead of
  `beforeStart`, (4) quoted multiline dotenv parsing, and (5) `url --json`
  origin derivation for external-port links. Keep runtime changes separate
  from this evaluation archive.
- After landing the P0/P1 runtime fixes and live-verification prompt guidance,
  repeat fresh trials on Mastodon, Plausible, Polar, Immich and OpenTelemetry
  Demo to verify multi-worktree isolation and end-to-end startup.
