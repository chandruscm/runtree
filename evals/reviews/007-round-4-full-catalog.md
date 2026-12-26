# Review 007 · Round 4 full 16-project catalog on `4256e91` (`v0.2.0`)

Across all 16 pinned OSS projects evaluated fresh on `4256e91` (`runtree 0.2.0`,
matched 1:1 against [Review 005](005-round-2-full-catalog.md) on `4aad905` and
[Review 006](006-round-3-full-catalog.md) on `8e6f94a` with the same harness,
model, thinking level, host class, and pinned SHAs), **formal 4/4 pass rate
reached an all-time high of 12/16 (75.0%)** — up from **9/16 (56.3%)** in
Round 3 and **11/16 (68.8%)** in Round 2 — with **12/16 scoring a perfect
`12/12` rubric** (`11.25/12` mean) and **16/16 (100.0%) passing Gate 4 clean
teardown** (up from `11/16`, `68.8%` in Round 3). Every re-tested Round 3 P0
`wt rm --force` orphan-container regression (`kafbat`, `librechat`, `langfuse`)
flipped cleanly from Gate 4 FAIL to **4/4 PASS (`12/12`)**. Organic adoption of
new `v0.2.0` primitives was strong without prompting (**12/16** used
`{{ worktree.dataDir }}` or `{{ run.dir }}`, **2/16** used `afterStop`, and
**12/14** Gate-2-passing configs passed a non-gating `runtree ci` smoke probe).
At the same time, this sweep uncovered **two high-impact `v0.2.0` product
bugs** — Linux `ProcessTreeSampler` per-TID `rssBytes` overcounting (observed on
**10/16** projects, peaking at `89.26 GB` for a single Next.js service on a
`15.64 GiB` VM) and a fixed-port `PORT_IN_USE` false positive during TCP
`TIME_WAIT` (reproduced **3 times** across `ghost` `:3306` and `paperless-ngx`
`:8000`). Alongside the 16 setup trials, Round 4 ran 20 blind Day-2 debug trials
(`D1`–`D5`, `D7`–`D11` guided + cold, **20/20** Gate 2 oracle pass, **17/20**
formal 4/4 pass), analyzed in
[Debug Review 002](../debug/reviews/002-v0.2-capabilities-and-debug.md).

## Reports processed

- [cf2a7344](../reports/2026-12-26_mosquitto_antigravity-gemini-helium-high-cf2a7344.md) — Mosquitto, fresh, pass (`4/4`, `12/12`, `replayable: true`)
- [4367b91f](../reports/2026-12-26_excalidraw_antigravity-gemini-helium-high-4367b91f.md) — Excalidraw, fresh, pass (`4/4`, `12/12`, `replayable: true`)
- [1b312bd9](../reports/2026-12-26_memos_antigravity-gemini-helium-high-1b312bd9.md) — Memos, fresh, pass (`4/4`, `12/12`, `replayable: true`)
- [7d5b7707](../reports/2026-12-26_koel_antigravity-gemini-helium-high-7d5b7707.md) — Koel, fresh, pass (`4/4`, `12/12`, `replayable: true`)
- [f72e6f83](../reports/2026-12-26_jellyfin_antigravity-gemini-helium-high-f72e6f83.md) — Jellyfin, fresh, pass (`4/4`, `12/12`, `replayable: true`)
- [ada10dfc](../reports/2026-12-26_ghost_antigravity-gemini-helium-high-ada10dfc.md) — Ghost, fresh, pass (`4/4`, `12/12`, `replayable: true`)
- [81ce3abb](../reports/2026-12-26_mastodon_antigravity-gemini-helium-high-81ce3abb.md) — Mastodon, fresh, fail at Gate 3 (`3/4`, `10/12`)
- [e6461e48](../reports/2026-12-26_paperless-ngx_antigravity-gemini-helium-high-e6461e48.md) — Paperless-ngx, fresh, fail at Gate 3 (`3/4`, `11/12`)
- [35986d32](../reports/2026-12-26_kafbat_antigravity-gemini-helium-high-35986d32.md) — Kafbat, fresh, blocked (`blocker_category: agent`, `1/4`, excluded from pass rates; superseded by `e5223d2f`)
- [e5223d2f](../reports/2026-12-26_kafbat_antigravity-gemini-helium-high-e5223d2f.md) — Kafbat, fresh, pass (`4/4`, `12/12`, `replayable: true`)
- [d50eda44](../reports/2026-12-26_qdrant_antigravity-gemini-helium-high-d50eda44.md) — Qdrant, fresh, pass (`4/4`, `12/12`, `replayable: true`)
- [449f591f](../reports/2026-12-26_plausible_antigravity-gemini-helium-high-449f591f.md) — Plausible, fresh, pass (`4/4`, `12/12`, `replayable: true`)
- [6b192e6a](../reports/2026-12-26_polar_antigravity-gemini-helium-high-6b192e6a.md) — Polar, fresh, pass (`4/4`, `12/12`, `replayable: true`)
- [a118712b](../reports/2026-12-26_librechat_antigravity-gemini-helium-high-a118712b.md) — LibreChat, fresh, pass (`4/4`, `12/12`, `replayable: true`)
- [cd06c246](../reports/2026-12-26_langfuse_antigravity-gemini-helium-high-cd06c246.md) — Langfuse, fresh, pass (`4/4`, `12/12`, `replayable: true`)
- [d88dbec8](../reports/2026-12-26_immich_antigravity-gemini-helium-high-d88dbec8.md) — Immich, fresh, fail at Gate 2 (`2/4`, `7/12`)
- [7facf319](../reports/2026-12-26_opentelemetry-demo_antigravity-gemini-helium-high-7facf319.md) — OpenTelemetry Demo, fresh, fail at Gate 2 (`2/4`, `8/12`)

## Evidence and limits

All 16 comparable trials (plus 1 transparently archived `blocked` agent-harness
retry, `35986d32`, where a background `GradleDaemon 8.8` held `agy`'s
`run_command` stdout pipe open until `--print-timeout 30m`) ran against one
clean release build of `4256e917cce4ea0ba4825e046414f85259039c70`
(`runtree 0.2.0`, `runtree_dirty: false`,
`binary_sha256: faae910abcdcc1b62faae109afccf606d5459d0f055020334a87294be73f9225`),
Antigravity CLI `1.6.1`, and `gemini-helium-high` (`thinking_level: high`) on
Ubuntu 24.04.5 LTS `x86_64` (`4` vCPUs, `15.64 GiB` RAM, Docker `29.10.0`,
Compose `v5.8.0`). Every comparable trial ran two headless `agy` turns rooted
inside a fresh pinned checkout with isolated `RUNTREE_HOME` and
`COMPOSE_PROJECT_NAME`, audited via `audit_agy.py` (`16/16` uncontaminated; note
`memos` `1b312bd9` step 49 triggered a confirmed false positive on Memos's own
in-repo `server/mcp/evals/README.md`). Every web UI and LiveView oracle ran live
in Chromium via the `browser` subagent (`Model: flash`), simultaneously across
both worktrees in Gate 3.

## Longitudinal comparison (`4aad905` → `8e6f94a` → `4256e91`)

| Metric (16 comparable trials) | Round 2 (`4aad905`) | Round 3 (`8e6f94a`) | Round 4 (`4256e91`, `v0.2.0`) | R3 → R4 Delta |
| --- | --- | --- | --- | --- |
| Formal 4/4 pass rate | `11/16` (`68.8%`) | `9/16` (`56.3%`) | **`12/16` (`75.0%`)** | **`+3` (`+18.7 pp`)** |
| Gate 4 clean teardown | `16/16` (`100%`) | `11/16` (`68.8%`) | **`16/16` (`100.0%`)** | **`+5` (`+31.2 pp`)** |
| Perfect `12/12` rubric count | `10/16` | `10/16` | **`12/16` (`75.0%`)** | **`+2`** |
| Mean rubric score | `11.19 / 12` | `11.44 / 12` | `11.25 / 12` (`180/192`) | `-0.19` |
| Total `runtree` CLI errors | `92` (`5.75`/trial) | `57` (`3.56`/trial) | `62` (`3.88`/trial; `862` calls) | `+5` (`-32.6%` vs R2) |
| Total agent setup time | `11,121.5s` | `9,633.4s` | `10,393.9s` (`649.6s` mean) | `+7.9%` (`-6.5%` vs R2) |
| Total tokens | `4,493,898` | `4,259,228` | `4,673,505` (`292,094` mean) | `+9.7%` |

### Per-project trajectory (Round 2 → Round 3 → Round 4)

| Project | Tier | Round 2 (`4aad905`) | Round 3 (`8e6f94a`) | Round 4 (`4256e91`) | R4 `runtree ci` Probe | R4 Organic `v0.2.0` Features |
| --- | --- | --- | --- | --- | --- | --- |
| `mosquitto` | 1 | `4/4` (`12/12`) | `4/4` (`12/12`) | **`4/4` (`12/12`)** | PASS (`0.86s`) | `{{ run.dir }}` |
| `excalidraw` | 1 | `4/4` (`12/12`) | `4/4` (`12/12`) | **`4/4` (`12/12`)** | PASS (`13.81s`) | `prepare` |
| `memos` | 1 | `4/4` (`12/12`) | `4/4` (`12/12`) | **`4/4` (`12/12`)** | PASS (`6.80s`) | `{{ run.dir }}` |
| `koel` | 1 | `4/4` (`12/12`) | `4/4` (`12/12`) | **`4/4` (`12/12`)** | PASS (`15.25s`) | `{{ worktree.dataDir }}`, `afterStop` |
| `jellyfin` | 2 | `4/4` (`12/12`) | `4/4` (`12/12`) | **`4/4` (`12/12`)** | PASS (`14.74s`) | `{{ run.dir }}` |
| `ghost` | 2 | `4/4` (`12/12`) | `4/4` (`12/12`) | **`4/4` (`12/12`)** | FAIL (`TIME_WAIT` `:3306`) | `{{ worktree.dataDir }}` |
| `mastodon` | 2 | `3/4` (G3) | `3/4` (G3) | `3/4` (G3 fixed Vite `:3036`) | PASS (`27.52s`) | `prepare` |
| `paperless-ngx` | 2 | `4/4` (`11/12`) | `3/4` (G3) | `3/4` (G3 fixed `:8000`/`:4200`) | FAIL (`TIME_WAIT` `:8000`) | `{{ worktree.dataDir }}`, `OPTIONS` verify |
| `kafbat` | 3 | `4/4` (`12/12`) | `3/4` (G4 P0) | **`4/4` (`12/12`)** | PASS (`34.40s`) | `{{ run.dir }}` |
| `qdrant` | 3 | `4/4` (`12/12`) | `4/4` (`12/12`) | **`4/4` (`12/12`)** | PASS (`1.50s`) | `{{ worktree.dataDir }}`, `{{ run.dir }}` |
| `plausible` | 3 | `3/4` (G3) | `4/4` (`12/12`) | **`4/4` (`12/12`)** | PASS (`24.67s`) | `{{ run.dir }}` |
| `polar` | 3 | `4/4` (`12/12`) | `4/4` (`11/12`) | **`4/4` (`12/12`)** | PASS (`81.97s`) | `{{ run.dir }}` |
| `librechat` | 4 | `3/4` (G2) | `3/4` (G4 P0) | **`4/4` (`12/12`)** | PASS (`28.88s`) | `{{ worktree.dataDir }}` |
| `langfuse` | 4 | `3/4` (G3) | `3/4` (G4 P0) | **`4/4` (`12/12`)** | PASS (`62.47s`) | `prepare` |
| `immich` | 4 | `4/4` (`12/12`) | `3/4` (G4 P0) | `2/4` (G2 `mise` PTY + `libvips`) | *(skipped)* | `{{ worktree.dataDir }}` |
| `opentelemetry-demo` | 4 | `3/4` (G3) | `0/4` (G1/G4) | `2/4` (G2 `loadgen` 503; G3 shared) | *(skipped)* | **`afterStop`** (`stop-compose`) |

## Verified `v0.2.0` wins

1. **Round 3 P0 `wt rm --force` orphan-container bug is FIXED (`16/16` Gate 4 pass):**
   `kafbat` (`e5223d2f`), `librechat` (`a118712b`), `langfuse` (`cd06c246`), and
   `polar` (`6b192e6a`) all stopped and removed their linked-worktree Docker
   containers cleanly during `wt rm eval-wt-2 --force` while keeping `main`'s
   containers intact. `kafbat`, `librechat`, and `langfuse` all flipped from
   Round 3 Gate 4 FAIL to Round 4 **4/4 PASS (`12/12`)**.
2. **High organic adoption of `v0.2.0` path templates and lifecycle hooks:**
   Without any hints, **12/16** Setup Agents adopted `{{ worktree.dataDir }}`
   (`6/16`) or `{{ run.dir }}` (`7/16`; `qdrant` used both), **2/16** adopted
   `afterStop` (`koel` for `clean-vite-hot`, `opentelemetry-demo` for
   `stop-compose` which tore down all 25 Compose containers cleanly on
   `stop --all`), and `paperless-ngx` adopted `verify` `OPTIONS` CORS preflight.
3. **`runtree ci` works out-of-the-box on complex real-world OSS stacks:**
   **12/14** Gate-2-passing configs passed a non-gating `runtree ci --json`
   smoke probe from `0.86s` (`mosquitto`) up to 7-service `polar` (`81.97s`,
   `12/12` checks) and 6-service `langfuse` (`62.47s`, `7/7` checks), leaving
   zero surviving containers after exit.

## Actionable `v0.2.0` product defects & gaps

### P1 — Linux `ProcessTreeSampler` sums full-process RSS per thread (TID)
- **Evidence:** Observed across **10/16** multi-threaded services on a `15.64 GiB`
  VM: `langfuse` (`89.26 GB` on `eval-wt-2` `web` across `129` threads; `>174 GB`
  combined across two runs — `>11×` physical RAM), `excalidraw` (`49.57 GiB`),
  `memos` (`44.80 GiB`), `paperless-ngx` (`40.87 GB`), `polar` (`30.50 GB`),
  `plausible` (`23.90 GB`), `ghost` (`21.92 GB`), `koel` (`15.87 GiB`),
  `mastodon` (`10.21 GB`), and `jellyfin` (`7.62 GiB`).
- **Impact:** In addition to misleading `status` telemetry, any Linux user
  enabling `v0.2.0`'s new `limits.maxMemory` guard on Node, BEAM, Go, Python, or
  JVM services will hit immediate false-positive OOM restarts.
- **Recommended fix:** Deduplicate Linux `/proc` process-tree entries by `TGID`
  (reading `/proc/<pid>/status` once per process rather than summing every
  `/proc/<pid>/task/<tid>` thread entry).

### P1 — Fixed-port `PORT_IN_USE` false positive during TCP `TIME_WAIT`
- **Evidence:** Reproduced **3 times across 2 projects** (both Docker and native
  processes):
  1. `ghost` (`ada10dfc`) Gate 2 immediate restart (`~28s` after Turn 2 stopped
     `ghost-dev-mysql`): failed with `PORT_IN_USE` on `3306` while `ss -tulpn`
     showed zero listeners and `ss -tan` showed only `TIME-WAIT` sockets; retry
     25s later succeeded cleanly.
  2. `ghost` (`ada10dfc`) post-Gate-4 `runtree ci -p dev`: failed in `54ms`
     (`exitCode: 5`) on `3306` immediately after `stop --all` with only
     `TIME-WAIT` sockets present.
  3. `paperless-ngx` (`e6461e48`) post-Gate-4 `runtree ci`: failed in `88ms`
     (`exitCode: 5`) on native Python/Django fixed port `8000` immediately after
     `stop --all` with zero listeners (`ss -tulpn` empty).
- **Impact:** Breaks back-to-back `stop` → `start` and `stop` → `ci` workflows
  for any service using fixed `ports:` or `route.appPort`.
- **Recommended fix:** Set `SO_REUSEADDR` (or inspect active `LISTEN` sockets
  instead of a bare `TcpListener::bind`) in the fixed-port pre-flight check so
  kernel `TIME_WAIT` sockets do not trigger `PORT_IN_USE`.

### P2 — Default `stdio: pty` allows interactive prompts to hang until `SERVICE_READY_TIMEOUT`
- **Evidence:** On `immich` (`d88dbec8`) Gate 2, `server=local` invoked a `mise`
  shim inside an untrusted checkout; because services default to a PTY, `mise`
  printed `mise config files in ... are not trusted. Trust them? Yes No All` and
  blocked for `180s` until `SERVICE_READY_TIMEOUT`. (Positively, `runtree`'s
  rollback tore down all 3 started containers and surfaced the exact prompt in
  `error.details.recentLogs`.)
- **Recommended fix:** Consider documenting `stdio: pipe` in `prompt setup` for
  non-interactive server commands and/or advising Setup Agents not to leave
  known-unstartable `local` environments as `defaultPreset` when a containerized
  alternative exists.

### P2 — Strict `callerPath` string equality on shared `scope: repository` services
- **Evidence:** On `ghost` (`ada10dfc`) Gate 3, running `start -w eval-wt-2`
  from a shell with an extra prepended duplicate `PATH` segment returned
  `SERVICE_CONFIG_CHANGED` (`changedFields: ["callerPath"]`) on shared `mysql`,
  even though every binary resolved identically.
- **Recommended fix:** Normalize/deduplicate `PATH` segments before comparing
  `callerPath` on shared services (or compare resolved command binary paths).

### P2 — `{{ worktree.dataDir }}` bind-mount UID ownership on Linux Docker
- **Evidence:** On `immich` (`d88dbec8`), bind-mounting `{{ worktree.dataDir }}`
  into a Postgres container (UID `999`) created host-unremovable files inside
  `$RUNTREE_HOME/worktree-data/...` for the unprivileged host user.
- **Recommended fix:** Warn in `prompt setup` / `doctor` when bind-mounting
  `{{ worktree.dataDir }}` directly into Docker database containers on Linux
  (prefer named Docker volumes + `worktree.preRemove` cleanup, or pass
  `--user $(id -u):$(id -g)`).

## Replay approvals

All **12 clean `4/4` passes** from Round 4 (`mosquitto` `cf2a7344`, `excalidraw`
`4367b91f`, `memos` `1b312bd9`, `koel` `7d5b7707`, `jellyfin` `f72e6f83`,
`ghost` `ada10dfc`, `kafbat` `e5223d2f`, `qdrant` `d50eda44`, `plausible`
`449f591f`, `polar` `6b192e6a`, `librechat` `a118712b`, and `langfuse`
`cd06c246`) have verified secret-free archived `runtree.yaml` files matching
`config_sha256` and are promoted to `replayable: true`. The 4 failing trials
(`mastodon`, `paperless-ngx`, `immich`, `opentelemetry-demo`) and 1 blocked
retry (`kafbat` `35986d32`) remain `replayable: false`.
