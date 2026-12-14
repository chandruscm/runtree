# AGENTS.md — `runtree` Developer Guide

This repository is the **source code for `runtree`** — a zero-dependency, single-binary Rust CLI that orchestrates multi-service development stacks across parallel git worktrees and environments (`local`, `staging`, `production`) using built-in OS PTY split panes, a built-in HTTP/1.1 + HTTP/2 + WebSocket + local-HTTPS reverse proxy, and a 60fps interactive TUI.

> **Note:** This repo builds `runtree` itself with Cargo; it does **not** use `runtree.yaml` to run itself.

---

## Architecture (5-Crate Rust Workspace)

Dependencies flow strictly downward (`runtree-cli` → `runtree-tui` / `runtree-daemon` → `runtree-core` → `runtree-protocol`):

| Crate | Path | Responsibility |
|---|---|---|
| `runtree-protocol` | `crates/runtree-protocol/` | Strictly typed `RuntreeConfig` & validation (`RouteMode::Proxy`/`Direct`, `RouteProtocol`, `envJson`/`envJsonPatch`, `PrerequisiteCheckConfig`, `notes`, `OpenPreferencesConfig`), `schemars` JSON Schema (`schema/runtree.schema.json`), semantic `ExitCode` (`0..7`), secret redaction (`redact_env_map`, `scrub_text`), NDJSON RPC frames, and resolved status structs (`originUrl`, `allocatedPorts`, `routePort`, `missingEnvTemplates`, etc.). |
| `runtree-core` | `crates/runtree-core/` | 4-layer config loading (`runtree.yaml` < global `~/.runtree/config.yaml` restricted to `routing`/`proxy`/`open` < out-of-tree `~/.runtree/projects/<hash>/config.yaml` < optional `runtree.local.*`), committed-config portability linter (`portabilityWarnings`), tilde `~/` expansion for TLS/proxy certs, `.env` (`required: true` + `.env.example`/`.env.sample`/`.env.template` discovery) + layered `env:`/`envJson:`/`envJsonPatch:` (RFC 7396 merge patch) resolution (`{{ origin }}`, `{{ wsOrigin }}`, `{{ url }}`, `{{ worktree.slot % N }}`, `${VAR:-fallback}`, `${VAR:?message}`, `$${VAR}`), centralized `extract_live_allocated_ports` + pre-filtered `build_repo_status_snapshot_filtered`, per-service `envExclude`, clearable/null-deletable `serviceOverrides.<svc>.links`, `--allow-missing-env` dry-run resolution, 20+ framework/serverless CLI flag injection (port-only in direct mode so app `server.host` stays intact; monorepo workspace filters `pnpm --filter`/`-F`/`--dir`, `npm -w`, `yarn --cwd`/`workspace`, `bun --cwd`), sandbox-aware binary/shim + Docker/Podman daemon preflight, cross-OS resilient `opener.rs`, 4-signal OS + quiet-Linux `/proc/net/tcp` detector, cloud sandbox detection, out-of-tree `flock`-locked worktree state & idempotent `hydrate_worktree`, manifest-based monorepo discovery (`discover_candidate_dirs`), sectioned `docs`, strict zero-source-change `prompt setup` + `onboard`/`operate`/`debug`, and config-driven `.agents/skills/runtree/SKILL.md` (with marker preservation & config fingerprint drift check) & `AGENTS.md` generator with LCS diffs. |
| `runtree-daemon` | `crates/runtree-daemon/` | Persistent Unix-socket daemon (`~/.runtree/daemon.sock` or `--state-dir` / `RUNTREE_HOME`) with `flock` single-instance lockfile, socket-inode liveness watchdog, periodic single-flight deleted-worktree reconciler, 5-min idle auto-shutdown, connection-scoped per-deployment `OpLockManager` (asymmetric hybrid: `start`/`restart` waits up to 30s, `stop` fails fast `exit 5` unless `--force`), `portable-pty` split-pane manager supporting both `RouteMode::Proxy` and `RouteMode::Direct` (skipping proxy listeners, tracking `direct_ports` & `PaneInfo.route_port`, failing fast with `PORT_IN_USE` `exit 5` on fixed `appPort` collision) with full descendant process-tree teardown, lazy on-demand `vt100` log rendering, caller `PATH`/`env` forwarding, fail-fast boot crash detection, dual-stack loopback (`127.0.0.1` + `[::1]`) `hyper 1.x` reverse proxy with `[::1]` upstream fallback, bounded 256-entry SNI TLS cache, longest-prefix `route.paths`, cloud `Host` rewrite, `508` loop detection, atomic port allocator, rich `ready:` & post-start `verify:` probe engine (including custom-hostname log port extraction & DNS `/etc/hosts` hints, plus `run_prerequisite_command`), and deployment orchestrator (`beforeStart` + `afterReady`). |
| `runtree-tui` | `crates/runtree-tui/` | Full-screen 60fps dirty-paced `ratatui` + `tui-term` split-pane workspace (backoff daemon reconnect, scoped visible-pane subscriptions, `pane_buffers` eviction, single-flight `spawn_blocking` refresh, mouse-wheel scrollback, clickable toolbar pills, `NAV`/`INPUT` modes, compare/zoom, modals with `<allocated-port>` link guard). |
| `runtree-cli` | `crates/runtree-cli/` | `clap` CLI binary (`runtree`), single-file default `init` wizard (`--gitignore`/`--agents` opt-in, dual-mode setup vs. onboard), `url`/`urls` (bare pipe-friendly URL or JSON), `status --compact`/`--active`, `open` live port resolution (`SERVICE_NOT_RUNNING` guard), `prompt setup`/`onboard`/`operate`/`debug`, `doctor` (declarative `prerequisites:` under `--services`, wildcard `*.localhost` DNS, portability lints, fresh-clone hints, Docker daemon), raw PTY attach, foreground log streaming, and end-to-end integration tests (`tests/cli_integration.rs`). |

Other top-level files: `schema/runtree.schema.json` (generated JSON Schema), `packaging/` (Homebrew static-musl formula with shell completions & npm wrapper), `scripts/build-release.sh`, `.github/workflows/release.yml`, `README.md`.

---

## Core Design Invariants (Do Not Violate)

1. **Zero external runtime dependencies:** Ship as a single self-contained native Rust binary — never introduce runtime dependencies on external terminal multiplexers, external reverse-proxy CLIs, `lsof`, `mkcert`, or Node.js.
2. **Stack- and database-agnostic:** Never bundle database-specific drivers or helpers (Postgres, MySQL, MongoDB, etc.). Solve DB init, health checks, and migrations via generic composable primitives (`ready.tcpSend`/`tcpExpect`/`dir`/`envFrom`/`json`/`bodyContains`/`command`, `verify:`, `tasks:` with `beforeStart`/`afterReady` and direct `shell:` interpreters like `node --input-type=module` / `python3` / `bash`, `{{ worktree.dbSlug }}`, `{{ worktree.slot % N }}`, `ports:`).
3. **Single-file user UX & zero-source-change principle:** Target repos should normally need only `runtree.yaml` (plus generated agent docs) — avoid designs that force users to edit `vite.config.*`/`next.config.*` or scatter helper scripts around their repo.
4. **Offline-friendly Cargo workspace:** Avoid adding new crates unless genuinely required; prefer crates already locked in `Cargo.lock` so `--offline` builds and tests keep working.
5. **Agent-native CLI contract:** Every command supports `--json` with consistent envelopes (`{ "ok": true, ... }` or `{ "ok": false, "error": { "code", "message", "exitCode", "hint", "details" } }`), semantic exit codes (`0` ok including `--dry-run`, `1` error, `2` invalid args/config/missing required env, `3` not found, `4` confirmation required, `5` conflict, `6` ready timeout / verify failed, `7` early exit / task failed), and automatic secret scrubbing.

---

## Build, Test & Verification Commands

Run commands from the repository root (`cargo` uses `--offline` against locked dependencies):

```bash
# Fast type & test compile check (sandbox-safe, must produce 0 warnings)
cargo check --offline --workspace --tests

# Pure unit tests (sandbox-safe: protocol 6 + core 41 + tui 2)
cargo test --offline -p runtree-protocol -p runtree-core -p runtree-tui

# Full workspace test suite (94 tests total: includes daemon Unix-socket & loopback TCP E2E tests — run unsandboxed)
cargo test --offline --workspace

# Optimized release binary (0 warnings)
cargo build --offline --release --bin runtree

# Regenerate JSON Schema after ANY change to crates/runtree-protocol/src/config.rs
./target/release/runtree docs --schema > schema/runtree.schema.json
```

### Test Suite Map (94 Tests)

- `crates/runtree-protocol/src/lib.rs` **(6):** duration parsing, env/identifier validation, secret redaction, routing port/project/task validation, direct-mode route/`envJson`/`envJsonPatch`/`PrerequisiteCheckConfig` validation, JSON Schema generation.
- `crates/runtree-core/src/lib.rs` **(41):** config/env/slot-modulo resolution, direct-mode HTTP/HTTPS routing (`{{ origin }}`, `{{ wsOrigin }}`, port-only flag injection, no local CA injection), `envJson` & `envJsonPatch` (RFC 7396 merge, validation, warnings), centralized `extract_live_allocated_ports` & pre-filtered status link resolution, manifest-based monorepo discovery & config-driven `SKILL.md` marker preservation/fingerprint drift + `prompt operate`, `required: true` envFiles & `${VAR:?message}` fail-fast, `--allow-missing-env` resolution, per-service `envExclude`, shadowed-env & `$${`-inside-`interpolate: false` lint warnings, committed-config portability linter, `~/` cert path expansion, `OpenPreferencesConfig`, missing `.env` → `.env.example`/`.env.sample` template discovery, non-HTTP `internalUrl` omission, `$${VAR}` escaping, `interpolate: false`, clearable/null-deletable `serviceOverrides.<svc>.links`, `envWarnings`, `detectWarnings`, `ready.dir`/`envFrom`/`tcpSend`/`tcpExpect` & `afterReady` resolution, 20+ framework flag injectors (including monorepo workspace filters), sandbox-aware binary/shim & external-reuse preflight, strict `detect.port` + `detect.process` filtering & container hypervisor matching, cloud sandbox & Linux `/proc/net/tcp` detection, macOS `KERN_PROCARGS2` sanitizer, sandbox `.git`-file linked-worktree fallback, `.worktreeinclude` gitignored-only matching & `{{ worktree.mainPath }}`, worktree confinement, postCreate pnpm non-interactive & input inference, onboarding-aware `SKILL.md` & `AGENTS.md` + LCS diffs, sectioned `docs`, strict zero-source-change `prompt setup` + `onboard`/`debug`.
- `crates/runtree-daemon/src/lib.rs` **(24):** HTTP/WS/`508` loop proxy, dual-stack IPv4/IPv6 loopback (`127.0.0.1` + `[::1]`) proxy & `[::1]` upstream fallback, DNS-rebinding Host validation, longest-prefix `route.paths`, cloud external `Host` rewrite, dynamic SNI HTTPS proxy, bounded 256-entry TLS SNI cache, WebSocket tunnel cancellation on proxy shutdown, deleted-worktree daemon reconciler, direct-mode service launch (no proxy started, `PaneInfo.route_port`, fixed `appPort` `PORT_IN_USE` collision, custom-hostname log port extraction), PTY runner/shell splits, full descendant process-tree teardown & lazy `vt100` `read_logs`, auto-restart previous process-group cleanup, timed-out task process-group reaping, caller `PATH`/`env` forwarding, fail-fast boot crash guard, post-stabilization auto-restart, fast `SIGHUP` + concurrent pane stop (`<1.5s`), connection-scoped `OpLockManager` asymmetric hybrid locking & disconnect cleanup, log-extracted wrong-port parser, JSON dot-path + `verify:` POST JSON `body:` & `$exists`/`$nonEmpty`/`$ne`/`$contains` matchers, generic TCP `tcpSend`/`tcpExpect` + banner probes, direct `shell:` interpreter execution.
- `crates/runtree-tui/src/lib.rs` **(2):** terminal key encoding & `Ctrl+\` detach, split-pane layout & hit-region rendering.
- `crates/runtree-cli/tests/cli_integration.rs` **(21):** RAII `DaemonGuard`/`ChildGuard`-protected CLI contracts (including strict single-file `init` default + `--gitignore`/`--agents` opt-in), `docs --schema` aliases/fuzzy hints/`--section`/`--props`/`--field`, `doctor --services` + cross-env checks, `--state-dir` + caller `PATH`/`--env-passthrough` + dead-pane cleanup, rich `ready.json` + `verify:` + `logs --plain --grep`/`--tail` + `init` diffs, inline `shell:` + `run --set` + `--dry-run --compact` + `--no-reuse`, generic TCP `tcpSend`/`tcpExpect` + `ready.dir`/`envFrom` + `afterReady` E2E, v7 workspace-filter dry-run + `--plain --tail` + concurrent `DEPLOYMENT_BUSY` (`exit 5`) E2E, v8 `--help` docs discoverability + `doctor` `ok:false` parity + `start --dry-run --allow-missing-env` + `envExclude` + POST JSON `verify:` E2E, v9 single-instance `flock` + socket-unlink watchdog + idle auto-shutdown + log-burst ready-probe pacing E2E, external worktree lazy auto-hydration + `wt setup` + worktree-local `init`/`doctor` E2E, external worktree deletion `wt gc` + safe `postRemove` E2E, global `~/.runtree/config.yaml` 3-layer merge + disallowed-key filtering + `open` `"none"` override E2E, dual-mode `init --copy-prompt` + `prompt onboard` + `doctor` `freshCloneHint` + Day-0 `main` `wt setup --from-example` E2E, `postCreate` lockfile drift + non-interactive pnpm + prompt abort E2E, **legacy HTTPS monorepo zero-source-change E2E** (Condens-style independent subdirs, direct HTTPS + `wss://`, external shared TCP tunnel, `envJson`/`envJsonPatch`, `prerequisites:` + `skipIfReused`, out-of-tree `~/.runtree/projects/<hash>/config.yaml`, `url`/`open`/`status --compact --active`, `prompt operate`, parallel worktrees, idempotent `start` + `restart`, `SERVICE_NOT_RUNNING` guard), parallel worktrees/shared ref-count/wrong-port `exit 6`, zero-change path routing, simulated E2B non-git cloud sandbox, and `wt new`/`wt rm` hooks + named TCP `ports:` + `start --foreground`.

---

## Implementation Conventions & Gotchas

- **Bypass system HTTP proxies in local clients:** Always call `.no_proxy()` on `reqwest::Client::builder()` for probes and tests — host machines may run Proxyman or system HTTP proxies that intercept `*.localhost` or custom `Host` headers.
- **JSON field naming:** Use `#[serde(rename_all = "camelCase")]` across all protocol/RPC/status structs and CLI JSON responses.
- **Keep docs & schema synchronized:** Whenever adding or changing config fields or CLI flags, update `crates/runtree-core/src/docs.rs`, `prompt.rs`, `skill.rs` (if relevant), `README.md`, and regenerate `schema/runtree.schema.json`.
- **Restarting a running host daemon:** After rebuilding `target/release/runtree`, run `runtree daemon stop` once so subsequent live commands launch the updated daemon binary.
- **Keep error hints actionable:** Return `RuntreeError` with a stable UPPER_SNAKE code, exact `ExitCode`, structured `details`, and a concrete `.with_hint(...)` command.

---

## Git & Release Policy

- **Zero warnings & clean tree:** Ensure `cargo build --offline --release --bin runtree` emits 0 warnings, all workspace tests pass, `schema/runtree.schema.json` is up to date, and `git status` is clean before committing.
- **Standard commit history:** Create clear, atomic commits on `main` or feature branches (do not rewrite published remote history).
- **Releases & Homebrew tap:** Pushing a `v*` tag (matching `[workspace.package] version` in `Cargo.toml`) triggers `.github/workflows/release.yml` to build all 4 targets, publish the GitHub Release, and update `Formula/runtree.rb` in `chandruscm/homebrew-tap`.
