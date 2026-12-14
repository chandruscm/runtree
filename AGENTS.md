# AGENTS.md — `runtree` Developer Guide

This repository is the **source code for `runtree`** — a zero-dependency, single-binary Rust CLI that orchestrates multi-service development stacks across parallel git worktrees and environments (`local`, `staging`, `production`) using built-in OS PTY split panes, a built-in HTTP/1.1 + HTTP/2 + WebSocket + local-HTTPS reverse proxy, and a 60fps interactive TUI.

> **Note:** This repo builds `runtree` itself with Cargo; it does **not** use `runtree.yaml` to run itself.

---

## Architecture (5-Crate Rust Workspace)

Dependencies flow strictly downward (`runtree-cli` → `runtree-tui` / `runtree-daemon` → `runtree-core` → `runtree-protocol`):

| Crate | Path | Responsibility |
|---|---|---|
| `runtree-protocol` | `crates/runtree-protocol/` | Strictly typed `RuntreeConfig` & validation (including `OpenPreferencesConfig`), `schemars` JSON Schema (`schema/runtree.schema.json`), semantic `ExitCode` (`0..7`), secret redaction (`redact_env_map`, `scrub_text`), NDJSON RPC frames, and resolved status structs (`missingEnvTemplates`, etc.). |
| `runtree-core` | `crates/runtree-core/` | 3-layer config loading (`runtree.yaml` < global `~/.runtree/config.yaml` restricted to `routing`/`proxy`/`open` < gitignored `runtree.local.*`), committed-config portability linter (`portabilityWarnings`), tilde `~/` expansion for TLS/proxy certs, `.env` (`required: true` + `.env.example`/`.env.sample`/`.env.template` discovery) + layered `env:` resolution (`{{ ... }}`, `{{ worktree.slot % N }}`, `${VAR:-fallback}`, `${VAR:?message}`, `$${VAR}`), per-service `envExclude`, clearable/null-deletable `serviceOverrides.<svc>.links`, `$${`-inside-`interpolate: false` and shadowed-env lint warnings, `--allow-missing-env` dry-run resolution, 20+ framework/serverless CLI flag injection (including monorepo workspace filters `pnpm --filter`/`-F`/`--dir`, `npm -w`, `yarn --cwd`/`workspace`, `bun --cwd`), sandbox-aware binary/shim + Docker/Podman daemon preflight (`doctor --services` with external-reuse awareness), cross-OS resilient `opener.rs` (`open.schemes`/`open.apps`/`"none"`, macOS/Linux/WSL2 graceful fallback) & WSL2 `clip.exe` clipboard, 4-signal OS + quiet-Linux `/proc/net/tcp` detector, cloud sandbox detection (Codespaces/E2B/Daytona/Gitpod/Fly/Modal), sandbox `.git`-file worktree fallback, out-of-tree `flock`-locked worktree state (`worktree_state.rs`) & idempotent `hydrate_worktree` (Day-0 `main` bootstrap + `--from-example`, `.worktreeinclude` read-only fallback, `COREPACK_ENABLE_AUTO_PIN=0`, `setupTimeout` process-group reaping, `postRemove`), broadened `frontend/`/`backend/` + lockfile scaffolder, sectioned `docs`, `prompt setup`/`onboard`/`debug`, and onboarding-aware `.agents/skills/runtree/SKILL.md` & `AGENTS.md` generator with LCS diffs. |
| `runtree-daemon` | `crates/runtree-daemon/` | Persistent Unix-socket daemon (`~/.runtree/daemon.sock` or `--state-dir` / `RUNTREE_HOME`) with `flock` single-instance lockfile, socket-inode liveness watchdog, periodic single-flight deleted-worktree reconciler (`reconcile_deleted_worktrees`, `RUNTREE_DAEMON_RECONCILE_MS`), 5-min idle auto-shutdown (`RUNTREE_DAEMON_IDLE_TIMEOUT_SECS`), connection-scoped per-deployment `OpLockManager` (asymmetric hybrid: `start`/`restart` waits up to 30s, `stop` fails fast `exit 5` unless `--force`), `portable-pty` split-pane manager with full descendant process-tree teardown on stop & auto-restart, lazy on-demand `vt100` log rendering, zero-subscriber broadcast skip, caller `PATH`/`env` forwarding, fail-fast boot crash detection under `restart: on-failure`, and fast `SIGHUP` + concurrent wave teardown, dual-stack loopback (`127.0.0.1` + `[::1]`) `hyper 1.x` reverse proxy with `[::1]` upstream fallback (`TCP_NODELAY`, connect/TLS/header timeouts, `Connection: close` upstream cleanup, WebSocket shutdown cancellation, bounded 256-entry SNI TLS cache, longest-prefix `route.paths`, cloud `Host` rewrite, `508` loop detection), atomic port allocator, rich `ready:` (status-only pinned wait loop, `process_group(0)` + `kill_on_drop` timeout process-group reaping, HTTP/JSON matchers `$exists`/`$nonEmpty`/`$ne`/`$contains`/body, generic TCP `tcpSend`/`tcpExpect`, `dir`/`envFrom`, log-assisted wrong-port hints) & post-start `verify:` probe engine, and deployment orchestrator (`beforeStart` + `afterReady`). |
| `runtree-tui` | `crates/runtree-tui/` | Full-screen 60fps dirty-paced `ratatui` + `tui-term` split-pane workspace (backoff daemon reconnect, scoped visible-pane subscriptions, `pane_buffers` eviction, single-flight `spawn_blocking` refresh, mouse-wheel scrollback, clickable toolbar pills, `NAV`/`INPUT` modes, compare/zoom, modals). |
| `runtree-cli` | `crates/runtree-cli/` | `clap` CLI binary (`runtree`), dual-mode interactive `init` wizard (repo author vs. teammate onboarding), `prompt onboard`/`setup`/`debug`, `doctor` (wildcard `*.localhost` DNS, portability lints, fresh-clone hints, Docker daemon), raw PTY attach, foreground log streaming, and end-to-end integration tests (`tests/cli_integration.rs`). |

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

# Pure unit tests (sandbox-safe: protocol 5 + core 35 + tui 2)
cargo test --offline -p runtree-protocol -p runtree-core -p runtree-tui

# Full workspace test suite (84 tests total: includes daemon Unix-socket & loopback TCP E2E tests — run unsandboxed)
cargo test --offline --workspace

# Optimized release binary (0 warnings)
cargo build --offline --release --bin runtree

# Regenerate JSON Schema after ANY change to crates/runtree-protocol/src/config.rs
./target/release/runtree docs --schema > schema/runtree.schema.json
```

### Test Suite Map (80 Tests)

- `crates/runtree-protocol/src/lib.rs` **(4):** duration parsing, env/identifier validation, secret redaction, JSON Schema generation.
- `crates/runtree-core/src/lib.rs` **(34):** config/env/slot-modulo resolution, `required: true` envFiles & `${VAR:?message}` fail-fast, `--allow-missing-env` resolution, per-service `envExclude`, shadowed-env & `$${`-inside-`interpolate: false` lint warnings, committed-config portability linter, `~/` cert path expansion, `OpenPreferencesConfig` (`open.schemes`/`open.apps`/`"none"`), missing `.env` → `.env.example`/`.env.sample` template discovery, non-HTTP `internalUrl` omission, `$${VAR}` escaping, `interpolate: false`, clearable/null-deletable `serviceOverrides.<svc>.links`, `envWarnings`, `detectWarnings`, `ready.dir`/`envFrom`/`tcpSend`/`tcpExpect` & `afterReady` resolution, 20+ framework flag injectors (including monorepo workspace filters `pnpm --filter`/`-F`/`--dir`, `npm -w`, `yarn --cwd`/`workspace`, `bun --cwd`), sandbox-aware binary/shim & external-reuse preflight (`Corepack`/`EROFS`/`.nvm`/`.volta`, symlink `PermissionDenied`, quote-aware command parsing), strict `detect.port` + `detect.process` filtering & container hypervisor matching, cloud sandbox & Linux `/proc/net/tcp` detection, macOS `KERN_PROCARGS2` sanitizer, sandbox `.git`-file linked-worktree fallback, `.worktreeinclude` gitignored-only matching & `{{ worktree.mainPath }}`, worktree confinement, onboarding-aware `SKILL.md` & `AGENTS.md` + LCS diffs, sectioned `docs`, repo-aware `prompt setup`/`onboard`/`debug`, `frontend/`/`backend/` + lockfile scaffolder.
- `crates/runtree-daemon/src/lib.rs` **(22):** HTTP/WS/`508` loop proxy, dual-stack IPv4/IPv6 loopback (`127.0.0.1` + `[::1]`) proxy & `[::1]` upstream fallback, longest-prefix `route.paths`, cloud external `Host` rewrite, dynamic SNI HTTPS proxy, bounded 256-entry TLS SNI cache, WebSocket tunnel cancellation on proxy shutdown, deleted-worktree daemon reconciler, PTY runner/shell splits, full descendant process-tree teardown & lazy `vt100` `read_logs`, auto-restart previous process-group cleanup, timed-out task process-group reaping, caller `PATH`/`env` forwarding, fail-fast boot crash guard, post-stabilization auto-restart, fast `SIGHUP` + concurrent pane stop (`<1.5s`), connection-scoped `OpLockManager` asymmetric hybrid locking & disconnect cleanup, log-extracted wrong-port parser, JSON dot-path + `verify:` POST JSON `body:` & `$exists`/`$nonEmpty`/`$ne`/`$contains` matchers, generic TCP `tcpSend`/`tcpExpect` + banner probes, direct `shell:` interpreter execution.
- `crates/runtree-tui/src/lib.rs` **(2):** terminal key encoding & `Ctrl+\` detach, split-pane layout & hit-region rendering.
- `crates/runtree-cli/tests/cli_integration.rs` **(18):** RAII `DaemonGuard`/`ChildGuard`-protected CLI contracts, `docs --schema` aliases/fuzzy hints/`--section`/`--props`/`--field`, `doctor --services` + cross-env `missingEnvFilesByEnv`/`unconfiguredEnvs`/`envErrorsByEnv`/`configWarnings` + `ok`/`healthy` parity, `--state-dir` + caller `PATH`/`--env-passthrough` + dead-pane cleanup, rich `ready.json` + `verify:` + `logs --plain --grep`/`--tail` (true plain text in pipes!) + `init` diffs, inline `shell:` + `run --set` + `--dry-run --compact` (exit `0`, top-level `runtreeEnv`, `wouldReuse`, flag-injection notes) + `--no-reuse`, generic TCP `tcpSend`/`tcpExpect` + `ready.dir`/`envFrom` + `afterReady` E2E, v7 workspace-filter dry-run + `--plain --tail` + concurrent `DEPLOYMENT_BUSY` (`exit 5`) E2E, v8 `--help` docs discoverability + `doctor` `ok:false` parity + `start --dry-run --allow-missing-env` + `envExclude` + shadowed-env/`$${` lints + POST JSON `body:`/`$exists`/`$nonEmpty`/`$contains`/`$ne` live `verify:` E2E, v9 single-instance `flock` + socket-unlink watchdog + idle auto-shutdown + log-burst ready-probe pacing E2E, external worktree lazy auto-hydration on `start` + `wt setup` + skip-existing/`--force` + worktree-local `init`/`doctor` E2E, external worktree deletion `wt gc` + safe `postRemove` E2E, global `~/.runtree/config.yaml` 3-layer merge + disallowed-key filtering + `open` `"none"` override E2E, dual-mode `init --copy-prompt` (`setup` → `onboard`) + `prompt onboard` + `doctor` `freshCloneHint` + Day-0 `main` `wt setup --from-example` (never overwriting existing `.env`) E2E, parallel worktrees/shared ref-count/wrong-port `exit 6`, zero-change path routing, simulated E2B non-git cloud sandbox, and `wt new`/`wt rm` hooks + named TCP `ports:` + `start --foreground`.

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
