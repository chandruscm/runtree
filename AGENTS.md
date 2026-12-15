# AGENTS.md — `runtree` Developer Guide

This repository is the **source code for `runtree`** — a zero-dependency, single-binary Rust CLI that orchestrates multi-service development stacks across parallel git worktrees and environments (`local`, `staging`, `production`) using built-in OS PTY split panes, a built-in HTTP/1.1 + HTTP/2 + WebSocket + local-HTTPS reverse proxy, and a 60fps interactive TUI.

> **Note:** This repo builds `runtree` itself with Cargo; it does **not** use `runtree.yaml` to run itself.

---

## Architecture (5-Crate Rust Workspace)

Dependencies flow strictly downward (`runtree-cli` → `runtree-tui` / `runtree-daemon` → `runtree-core` → `runtree-protocol`):

| Crate | Path | Responsibility |
|---|---|---|
| `runtree-protocol` | `crates/runtree-protocol/` | Strictly typed `RuntreeConfig` & validation (`RouteMode::Proxy`/`Direct`, `RouteProtocol`, `routing.shareCookies`, `worktree.clone` & `skipOnClone`, `ServiceHealthConfig`, `EnvCommandConfig`, `envJson`/`envJsonPatch`, `PrerequisiteCheckConfig`, `notes`, `OpenPreferencesConfig`, `parse_age_duration_secs`), `schemars` JSON Schema (`schema/runtree.schema.json`), semantic `ExitCode` (`0..7`), secret redaction (`redact_env_map`, `scrub_text`), NDJSON RPC frames (`EvalEnvCommand`, `PaneHealth`), and resolved status structs (`originUrl`, `allocatedPorts`, `routePort`, `cookieDomain`, `health`/`consecutiveFailures`/`lastHealthyAt`/`restartCount`, `AgentOrigin::Worktrunk`/`Clove`, `missingEnvTemplates`, etc.). |
| `runtree-core` | `crates/runtree-core/` | 4-layer config loading (`runtree.yaml` < global `~/.runtree/config.yaml` restricted to `routing`/`proxy`/`open` < out-of-tree `~/.runtree/projects/<hash>/config.yaml` < optional `runtree.local.*`), committed-config portability linter (`portabilityWarnings`), tilde `~/` expansion for TLS/proxy certs, `.env` (`required: true` + `.env.example`/`.env.sample`/`.env.template` discovery) + `parse_env_command_output` + layered `envFiles`/`envCommand`/`env:`/`envJson:`/`envJsonPatch:` (RFC 7396 merge patch) resolution (`{{ origin }}`, `{{ wsOrigin }}`, `{{ url }}`, `{{ worktree.slot % N }}`, `${VAR:-fallback}`, `${VAR:?message}`, `$${VAR}`), centralized `extract_live_allocated_ports` + pre-filtered `build_repo_status_snapshot_filtered`, per-service `envExclude`, clearable/null-deletable `serviceOverrides.<svc>.links`, `--allow-missing-env` dry-run resolution, 20+ framework/serverless CLI flag injection, pure-Rust CoW primitives (`cow.rs`: macOS `clonefile(2)`, Linux `ioctl(FICLONE)`, `st_dev` mountpoint guards, hardlink-deduped `disk_usage_bytes`), out-of-tree `flock`-locked worktree state & idempotent `hydrate_worktree` (CoW-by-default `worktree.copy:`, strict CoW `worktree.clone:` + `main`-vs-worktree lockfile-parity skip, `MOUNTED_WORKTREE_VOLUME` guard, git cleanliness/activity inspection for `wt gc --stale`), manifest-based monorepo discovery (`discover_candidate_dirs`), sectioned `docs`, strict zero-source-change `prompt setup` + `onboard`/`operate`/`debug`, and config-driven `.agents/skills/runtree/SKILL.md` (with marker preservation & config fingerprint drift check) & `AGENTS.md` generator with LCS diffs. |
| `runtree-daemon` | `crates/runtree-daemon/` | Persistent Unix-socket daemon (`~/.runtree/daemon.sock` or `--state-dir` / `RUNTREE_HOME`) with `flock` single-instance lockfile, socket-inode liveness watchdog, periodic single-flight deleted-worktree reconciler, 5-min idle auto-shutdown, RAM-only bounded `EnvCommandCache` (64 entries, zero disk secret storage), connection-scoped per-deployment `OpLockManager` (asymmetric hybrid: `start`/`restart` waits up to 30s, `stop` fails fast `exit 5` unless `--force`), `portable-pty` split-pane manager supporting both `RouteMode::Proxy` and `RouteMode::Direct` with full descendant process-tree teardown, continuous post-start `health:` monitoring (`Healthy`→`Degraded`→`Unhealthy` + optional `action: restart` recycling runner process groups without touching external services), lazy on-demand `vt100` log rendering, caller `PATH`/`env` forwarding, fail-fast boot crash detection, dual-stack loopback (`127.0.0.1` + `[::1]`) `hyper 1.x` reverse proxy with `[::1]` upstream fallback, opt-in `routing.shareCookies` `Set-Cookie` `Domain=<project>.<tld>` rewriting (skipping `__Host-`), bounded 256-entry SNI TLS cache, longest-prefix `route.paths`, cloud `Host` rewrite, `508` loop detection, atomic port allocator, rich `ready:` & post-start `verify:` probe engine, and deployment orchestrator (`beforeStart` + `afterReady`). |
| `runtree-tui` | `crates/runtree-tui/` | Full-screen 60fps dirty-paced `ratatui` + `tui-term` split-pane workspace (backoff daemon reconnect, scoped visible-pane subscriptions, `PaneHealth` live `▲ degraded`/`✖ unhealthy` badges, `[wt]`/`[cv]` origin badges, `pane_buffers` eviction, single-flight `spawn_blocking` refresh, mouse-wheel scrollback, clickable toolbar pills, `NAV`/`INPUT` modes, compare/zoom, modals with `<allocated-port>` link guard). |
| `runtree-cli` | `crates/runtree-cli/` | `clap` CLI binary (`runtree`), single-file default `init` wizard (`--gitignore`/`--agents` opt-in, dual-mode setup vs. onboard), `url`/`urls` (bare pipe-friendly URL or JSON), `exec`/`x` (ad-hoc command execution in resolved service/worktree CWD & env with passthrough stdio or captured `--json` mode), `status --compact`/`--active` (including health fields), `wt list --disk`, `wt gc --stale <AGE>`, `--refresh-env` across `start`/`restart`/`env`/`run`/`exec`, `open` live port resolution (`SERVICE_NOT_RUNNING` guard), `prompt setup`/`onboard`/`operate`/`debug`, `doctor` (declarative `prerequisites:`, wildcard `*.localhost` DNS, cookie scope advisory, `.venv` clone lint, portability lints, fresh-clone hints, Docker daemon), raw PTY attach, foreground log streaming, and end-to-end integration tests (`tests/cli_integration.rs`). |

Other top-level files: `schema/runtree.schema.json` (generated JSON Schema), `packaging/` (Homebrew static-musl formula with shell completions & npm wrapper), `scripts/build-release.sh`, `scripts/stage-npm.mjs`, `.github/workflows/release.yml`, `README.md`.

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

# Pure unit tests (sandbox-safe: protocol 6 + core 47 + tui 2)
cargo test --offline -p runtree-protocol -p runtree-core -p runtree-tui

# Full workspace test suite (107 tests total: includes daemon Unix-socket & loopback TCP E2E tests — run unsandboxed)
cargo test --offline --workspace

# Optimized release binary (0 warnings)
cargo build --offline --release --bin runtree

# Regenerate JSON Schema after ANY change to crates/runtree-protocol/src/config.rs
./target/release/runtree docs --schema > schema/runtree.schema.json
```

### Test Suite Map (107 Tests)

- `crates/runtree-protocol/src/lib.rs` **(6):** duration & age-duration parsing, env/identifier validation, secret redaction, routing port/project/task validation, direct-mode route/`envJson`/`envJsonPatch`/`PrerequisiteCheckConfig`/`worktree.clone`/`ServiceHealthConfig`/`EnvCommandConfig` validation, JSON Schema generation.
- `crates/runtree-core/src/lib.rs` **(47):** config/env/slot-modulo resolution, `resolve_exec_target` (service vs. deployment CWD/env/`--cwd`/`--set`/`confirm`), direct-mode HTTP/HTTPS routing, `envJson` & `envJsonPatch`, CoW `clonefile`/`FICLONE` & `main`-vs-worktree lockfile-parity skip, `AgentOrigin::Worktrunk`/`Clove` & git cleanliness/activity inspection, continuous `health:` resolution/inheritance/detector mapping, `envCommand:` parsing/precedence/`envJsonPatch`/redaction, `routing.shareCookies` cookie domain & operating notes, centralized `extract_live_allocated_ports` & pre-filtered status link resolution, manifest-based monorepo discovery & config-driven `SKILL.md` marker preservation/fingerprint drift + `prompt operate`, `required: true` envFiles & `${VAR:?message}` fail-fast, `--allow-missing-env`, `envExclude`, portability linter, `~/` cert expansion, `OpenPreferencesConfig`, missing `.env` template discovery, 20+ framework flag injectors, sandbox-aware binary/shim preflight, strict `detect.port` + `detect.process` filtering, cloud sandbox & Linux `/proc/net/tcp` detection, `.worktreeinclude`, worktree confinement, postCreate pnpm non-interactive & input inference, sectioned `docs`, strict zero-source-change `prompt setup` + `onboard`/`debug`.
- `crates/runtree-daemon/src/lib.rs` **(28):** HTTP/WS/`508` loop proxy, dual-stack IPv4/IPv6 loopback proxy & `[::1]` upstream fallback, DNS-rebinding Host validation, longest-prefix `route.paths`, cloud external `Host` rewrite, dynamic SNI HTTPS proxy, bounded 256-entry TLS SNI cache, WebSocket tunnel cancellation, deleted-worktree daemon reconciler, direct-mode service launch (`PORT_IN_USE` collision, custom-hostname log port extraction), PTY runner/shell splits, continuous `health:` monitor (`Healthy`→`Degraded`→`Unhealthy` `warn` + `action: restart` auto-recovery), RAM-only `EnvCommandCache` & zero-stdout-leak direct eval, `routing.shareCookies` `Set-Cookie` rewriting + live proxy round-trip, ad-hoc `execute_adhoc_passthrough` & `execute_adhoc_captured` (exit codes, scrubbing, timeout PG reaping), full descendant process-tree teardown & lazy `vt100` `read_logs`, auto-restart process-group cleanup, timed-out task reaping, caller `PATH`/`env` forwarding, fail-fast boot crash guard, fast `SIGHUP` + concurrent pane stop, connection-scoped `OpLockManager`, JSON dot-path + `verify:` POST JSON matchers, generic TCP `tcpSend`/`tcpExpect`, direct `shell:` interpreter execution.
- `crates/runtree-tui/src/lib.rs` **(2):** terminal key encoding & `Ctrl+\` detach, split-pane layout & hit-region rendering.
- `crates/runtree-cli/tests/cli_integration.rs` **(24):** RAII `DaemonGuard`/`ChildGuard`-protected CLI contracts (single-file `init` default + `--gitignore`/`--agents`), `docs --schema` aliases/fuzzy hints/`--section`/`--props`/`--field`, `doctor --services` + cross-env checks + cookie scope advisory, `--state-dir` + caller `PATH`/`--env-passthrough`, rich `ready.json` + `verify:` + `logs --plain --grep`/`--tail`, inline `shell:` + `run --set` + `--dry-run --compact` + `--no-reuse`, generic TCP `tcpSend`/`tcpExpect` + `ready.dir`/`envFrom` + `afterReady`, workspace-filter dry-run + concurrent `DEPLOYMENT_BUSY`, `--allow-missing-env` + `envExclude` + POST JSON `verify:`, daemon `flock` + socket-unlink watchdog + idle auto-shutdown + log-burst probe pacing, external worktree auto-hydration + `wt setup` + `wt gc` + `postRemove`, global `~/.runtree/config.yaml` 3-layer merge, dual-mode `init` + `prompt onboard` + Day-0 `wt setup --from-example`, `postCreate` lockfile drift + non-interactive pnpm, legacy HTTPS monorepo zero-source-change E2E, roadmap CoW `worktree.clone:` + lockfile-parity skip + `wt list --disk` + `wt gc --stale` E2E, roadmap continuous `health:` recovery + RAM-cached `envCommand:`/`--refresh-env` + `routing.shareCookies` live proxy E2E, **ad-hoc `runtree exec` / `x` (service vs. deployment env, passthrough exit code, `--shell`, `--json` scrubbing, `confirm: true`, `--timeout`) E2E**, parallel worktrees/shared ref-count/wrong-port `exit 6`, zero-change path routing, simulated E2B non-git cloud sandbox, and `wt new`/`wt rm` hooks + named TCP `ports:` + `start --foreground`.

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
- **Releases, Homebrew tap & npm:** Pushing a `v*` tag (matching `[workspace.package] version` in `Cargo.toml`) triggers `.github/workflows/release.yml` to build all 4 targets, publish the GitHub Release, update `Formula/runtree.rb` in `chandruscm/homebrew-tap`, and (when `NPM_PUBLISH_ENABLED=true` for OIDC Trusted Publishing or `NPM_TOKEN` is configured) stage via `scripts/stage-npm.mjs` and publish `@runtree/cli` + `@runtree/*` to npm with SLSA provenance.
