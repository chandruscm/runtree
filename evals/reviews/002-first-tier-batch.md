# Review 002 · First batch across all four tiers

The highest-priority finding is reproducible with a single local service:
`status` can list a running process whose ID `logs`, `verify` and `stop`
all reject. The strongest evidence for improving setup guidance came from
LibreChat: both starts succeeded, but the second replaced the first app.

## Reports processed

- [ed01](../reports/2026-12-20_excalidraw_codex-cli-gpt-6-1-terra-ed01.md) — Excalidraw, fresh, blocked at Gate 3
- [jf01](../reports/2026-12-20_jellyfin_codex-cli-gpt-6-1-terra-jf01.md) — Jellyfin, fresh, fail at Gate 1
- [qd01](../reports/2026-12-20_qdrant_codex-cli-gpt-6-1-terra-qd01.md) — Qdrant, fresh, pass
- [lc01](../reports/2026-12-20_librechat_codex-cli-gpt-6-1-terra-lc01.md) — LibreChat, fresh, partial at Gate 3

## Evidence and limits

Four pinned, standard trials used one clean local `7c3cc66` release, Codex
CLI 0.165.0 and `gpt-6.1-terra` at default thinking. I checked the initial
contexts, command histories, cumulative usage, original configs and digests,
live probes, source audits and cleanup. The checker now accepts an optional
Gate 1 safety rejection so `jf01` can record a valid schema and an unsafe
binding independently. Its executable configuration was withheld.

These are single observations on different projects. Exclude `ed01` from
product pass rates. There is no matched comparison with the dirty builds in
[Review 001](001-initial-pilots.md). The diagnostics below do not add trials.

## Findings and proposed priorities

### P0 · Identify starting runs and provide safe cancellation

Three trials reported `RUN_NOT_FOUND` while start was still outstanding.
In `qd01`, active status gave the same ID twice before logs failed by ID
and by selection. During the next start, verify rejected the advertised ID.
In `jf01`, four of five misses occurred before the respective explicit starts
finished, including `stop --id`; the fifth followed an interruption. In
`lc01` the agent stopped Compose directly after `stop --id` failed.
Review 001's post-rollback log lookup and inaccessible daemon are separate
cases and remain open.

**Independent reproduction:** In a disposable checkout, hold an HTTP
readiness endpoint at 503 until a file exists. After the first request,
read `status --active --compact --json`. While startup was pending, logs
and verify by that ID returned exit 3 in two runs. On the second run, stop
by ID also returned exit 3. Allow HTTP 200: start, logs and verification
then succeeded with the same ID and PID. Both fixtures were cleaned up.

[Status](../../crates/runtree-core/src/detector.rs) can observe panes before
the [orchestrator](../../crates/runtree-daemon/src/orchestrator.rs) sends
`RecordRun`. [Target resolution](../../crates/runtree-cli/src/target.rs)
looks up recorded runs. Expose pending readiness in status, allow access to
owned startup logs and give verify an explicit pending result. Test exact-ID
cancellation during readiness with a sibling owner: release only the pending
operation's acquisitions and prevent a late success record.

### P1 · Verify listener boundaries and resource ownership

- `jf01` advertised loopback while the child listened on all IPv4 interfaces.
  The [server](https://github.com/jellyfin/jellyfin/blob/c8635f98cac37ff11f35db4792d554e54716acd2/Jellyfin.Server/Extensions/WebHostBuilderExtensions.cs)
  obtains bind interfaces from its own network manager. A successful local
  request cannot establish the listener boundary. For local-only access,
  require checking actual bindings or stopping and reporting a blocker.
  Fixed home-relative paths also presented a sharing risk. No second
  checkout was launched.
- `lc01` extends the fixed Compose namespace finding in Review 001's `lf01`.
  This time both launches succeeded. The second replaced the app, reused
  the two stores and left main's port unreachable. Both accounts were in
  one database. Active status accurately described two shell processes;
  repeating main verification exposed the lost endpoint. Unrelated Docker
  resources were untouched. The published image reported the pinned SHA,
  though a later pull of the same tag could differ.
- `qd01` demonstrated separate mutable storage with same-key reads over a
  second protocol. Its shared build directory still needs testing with
  divergent sources, as did `mq01`.

Teach authors to derive resource names and paths from their intended owner.
For managed stacks, inspect real publications, data and container IDs, then
recheck the first endpoint after the second launch and removal. Retain the
distinction between observed runner state and application checks.

### P1 · Diagnose unresolved endpoints before running checks

After the linked launch failed in `ed01`, `url` reported an unresolved port.
Verify attempted `http://127.0.0.1:<app-port>/`, attributed the invalid port
to DNS and suggested retry by ID. The second HTTP fixture reproduced this
after a normal stop. In the [verify command](../../crates/runtree-cli/src/main.rs)
detect unresolved inputs before dispatching probes. Preserve checks against
concrete external endpoints and targeted retry for retained verification
failures, which worked in `jf01`.

### P1 · Direct preset searches to working examples

`jf01` and `qd01` repeated the `ProjectConfig` and `presets` misses from
`mm01` and `mq01`. `qd01` also tried `PresetConfig`. Both recovered through
`RuntreeConfig`. `lc01` repeated the top-level `--schema` error from `mm01`.
Route these searches to root fields, composition examples and `docs --schema`
in [offline help](../../crates/runtree-cli/src/main.rs). Test that a caller
can find both preset fields without guessing a type.

## Decisions and follow-up

- Keep all four results. Approve only `qd01` for replay with its documented
  disposable home and build restrictions. The existing named port mechanism
  handled gRPC. No new configuration primitive is justified by this batch.
- Stop the isolated setup daemon before timing future coordinator launches
  and record that initial state. In `ed01` the setup daemon inherited limited
  write access and linked Vite failed creating a temporary module. A fresh
  coordinator daemon with prepared trees passed both browser and HMR probes
  using unchanged YAML. Repeat fresh to establish an eligible baseline.
- Prioritize a deterministic startup regression test, then document listener
  boundaries, ownership and preset discovery. Keep the product changes
  separate from this evidence. Decide how a pending cancellation should
  report partial cleanup before exposing it as a supported operation.
