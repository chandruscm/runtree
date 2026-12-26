---
name: runtree-security
description: Use when auditing, designing, changing, or reviewing security-sensitive code in runtree across template resolution, secret redaction, machine policy enforcement, reverse proxy, TLS/CA handling, Unix IPC, process signaling, path confinement, FFI, or release workflows.
---

# Review and preserve security boundaries in runtree

Follow this guide whenever modifying or reviewing code that touches runtree's
trust boundaries in [SECURITY.md](../../../SECURITY.md), or when performing a
differential security review of a branch or pull request.

For concrete per-crate audit probes and grep sweeps, read
[references/security-audit-checklist.md](./references/security-audit-checklist.md).

## 1. Trust model and security boundaries

runtree intentionally runs commands, scripts, `envCommand` hooks, checks, and
on-demand `logs:` commands declared by the active project's `runtree.yaml` or
personal `runtree.local.yaml`. Security reviews focus on preserving the
boundaries that **must not** be weakened by repository YAML, CLI flags, HTTP
clients, local peers, or untrusted runtime output:

1. **Machine-policy dominance:** `/etc/runtree/config.yaml` and
   `~/.runtree/config.yaml` define machine-only boundaries (`policy.confirmMode`,
   `limits`, `runtime.allowExternalReuse`, `worktree.baseDir`) and out-of-tree
   opener allowances (`open.trustedSchemes`, `open.schemes`, `open.apps`).
   Repository YAML, personal overlays, `--config`, and `--state-dir` must never
   weaken or bypass them.
2. **Pre-execution confirmation gating:** Whenever a selection, context binding,
   or task carries `confirm: true`, enforce `policy.confirmMode` (`allow-yes`,
   `tty-only`, `deny-all`) **before** resolving `envCommand`, executing hooks,
   revealing secrets, opening shells, or probing remote services.
3. **Secret redaction integrity:** Values from `envCommand`, `envFiles` marked
   `secret: true`, `secrets:` patterns, and tainted exports must remain redacted
   across managed and on-demand logs, proxy traffic records, `--json` output,
   dry-run previews, diffs, and errors — including renamed exports and encoded
   variants. Only explicit `runtree env --reveal` (subject to `confirmMode`) and
   raw interactive PTY passthrough (`attach --raw`, embedded TUI pane) carry
   unredacted terminal or variable output.
4. **Network, TLS, and proxy isolation:** Remote HTTPS probes must verify TLS
   certificates against system roots plus runtree's local CA; reverse-proxy
   parsing must reject request smuggling, host confusion, scheme downgrades, and
   non-loopback route disclosure; local CA keys and bundles must stay isolated.
5. **Filesystem, IPC, and process ownership isolation:** Checkout paths stay
   confined inside the worktree without writing into `.git`; personal/state
   files use `O_NOFOLLOW` + `fstat` and strict `0o700`/`0o600` modes; daemon IPC
   verifies same-UID peer credentials; process signaling never targets PIDs
   `<= 1`, overflowing `u32 -> i32` values, recycled PIDs, or external
   (`reuseExternal`) processes.

## 2. Mandatory invariants by subsystem

### Template evaluation and JSON composition (`runtree-protocol`, `runtree-core`)

- **Single-pass interpolation only:** Expand `{{ ... }}` and `${VAR}` against
  the authored template text in one pass. Never re-scan substituted runtime
  values (from `envFiles`, `envCommand`, exports, or host env) for template or
  `${VAR}` syntax, and cap expanded output bytes and nesting depth.
- **Bounded structured nesting:** Cap `envJson` / `envJsonPatch` / `ExportTaint`
  nesting depth (`MAX_COMPOSED_JSON_DEPTH`) and drop recursive trees iteratively
  so deeply nested payloads cannot trigger stack overflow.

### Path confinement and file security (`runtree-protocol`, `runtree-core`, `runtree-cli`)

- **Validate relative paths by component:** Check `dir`, `logs.dir`, and
  `worktree.clone` / `worktree.copy` / `worktree.symlink` targets via
  `Path::components()` (case-insensitively blocking `.git` and rejecting `..`
  or absolute escapes). Verify canonical parent paths before copying or linking.
- **No symlink-following on privileged reads/writes:** Open out-of-tree personal
  configs, CA private keys, and generated guide updates with `O_NOFOLLOW` +
  `fstat` regular-file/owner/mode checks, and write via atomic temp files in the
  same directory.
- **Fail closed on permission hardening:** Never discard `set_permissions`
  errors (`let _ = ...`) on state directories (`0o700`), sockets, lockfiles,
  state files, or TLS private keys (`0o600`). Re-verify ownership and mode after
  creating or opening directories (`ensure_secure_dir`).
- **Opener safety:** Validate macOS `links.<id>.app` identifiers so repository
  YAML cannot pass filesystem paths (such as `./evil.app` or `/path/to/app`)
  outside personal `open.apps` authorization.

### Reverse proxy, TLS, and probes (`runtree-daemon`)

- **Verified TLS for remote peers:** Never disable certificate verification for
  non-loopback peers in HTTP/HTTPS probes (`probes.rs`). Only loopback targets
  may accept self-signed local dev certificates, and even loopback verifiers
  must cryptographically verify TLS 1.2/1.3 handshake signatures.
- **Isolated custom CA bundles:** Keep runtree's shared local CA bundle
  (`ca-bundle.pem`) isolated from repository-supplied `routing.cert` files;
  write merged custom bundles to content-addressed paths.
- **Constrained local CA & SNI allowlist:** Issue the local CA with
  `BasicConstraints::Constrained(0)`, validate key file mode (`0o600`) with
  `O_NOFOLLOW`, bound SNI certificate generation to allowed local/configured
  hostnames with a bounded cache, and never interpolate `OsStr` certificate
  paths through shell strings or `to_string_lossy`.
- **Strict HTTP/1.1 parsing and headers:** Restrict proxy `Upgrade:` tunneling
  strictly to valid `GET` WebSocket upgrades with zero request body, strip all
  hop-by-hop and `Connection`-nominated headers in both directions, reject
  duplicate `Host` headers or `Host`/`:authority` mismatches, never downgrade an
  incoming HTTPS connection via `X-Forwarded-Proto`, deduplicate `Domain=` when
  rewriting `Set-Cookie`, gate 404 route-table listings on loopback listeners
  and peers, and bound stored `TrafficRecord.path` length.

### Daemon IPC, limits, concurrency, and process lifecycle (`runtree-daemon`)

- **Authenticated, bounded IPC:** Verify same-UID `SO_PEERCRED` on every Unix
  socket connection, enforce `0o600` on socket/lock/metadata files, and cap
  concurrent IPC connections.
- **Server-side limit enforcement:** Enforce `limits.maxActiveRuns` inside the
  daemon on every new run registration (`BeginStart` and `RecordRun`, including
  targeted `restart`), and validate that `run.scopes` and `run.origins` only
  reference services present in `run.selections`.
- **PID-reuse-safe signaling:** Convert `u32` PIDs with `i32::try_from` and
  reject `<= 1` (`to_valid_pid`). Never probe or signal a reaped child's PID as
  an individual process; clean up surviving process-group members with `killpg`
  immediately upon reaping and before any restart backoff sleep.
- **Lock ordering, cancellation safety, and bounded work:** Never hold
  `OpLockManager` task locks while invoking rollback or teardown paths that
  acquire nested locks; recover lock poisoning on daemon cleanup paths; use
  `biased;` on shutdown-priority `tokio::select!` loops; register signal streams
  outside loops; clamp all user/config deadlines with `checked_add`; reject
  zero intervals; bound regex counts and use linear-time algorithms for glob
  matching and log context windowing.

### CLI, TUI, and release workflows (`runtree-cli`, `runtree-tui`, `.github/`)

- **Consistent confirmation enforcement:** Every command that evaluates
  `envCommand`, reveals secrets, spawns a shell/exec/task/remote-log hook, or
  runs unstarted verification checks against a `confirm: true` target must
  enforce `policy.confirmMode` prior to `resolve_service_context`.
- **Consistent `envExclude` enforcement:** Any command that spawns a child
  process with a service's environment (`start`, `exec`, `shell`, `ci`) must
  strip inherited host variables matching `svc.env_exclude`.
- **Zero `unsafe` in TUI & safe FFI in core:** Keep `#![forbid(unsafe_code)]`
  in `runtree-tui`. Every `unsafe` block and C helper (`macos_socket.c`,
  `cow.rs`, `process_probe.rs`, `redact.rs`) must zero-initialize output
  structs, range-check integer conversions, and carry explicit `// SAFETY:`
  rationale.
- **CI and release hygiene:** Never embed tokens in git remote URLs or
  `.git/config`; pass ephemeral `http.extraheader` credentials and keep secret
  hygiene checks green.

## 3. Differential security review workflow for PRs

Before merging any non-trivial change:

1. **Map changed files to trust boundaries:** Inspect `git diff --stat main..HEAD`
   and identify every touched boundary (config/template, filesystem/paths,
   redaction, proxy/TLS/probes, daemon IPC/limits/PIDs, CLI/TUI policy, FFI, CI).
2. **Trace untrusted inputs to sinks:** For each changed hunk, check what
   untrusted input (repo YAML, runtime env/output, HTTP headers, IPC payloads,
   symlinked paths) reaches a sensitive sink (shell execution, file write,
   `kill`/`killpg`, TLS verifier, log/JSON output, or policy gate).
3. **Check invariants against the checklist:** Run the targeted sweeps in
   [references/security-audit-checklist.md](./references/security-audit-checklist.md)
   on the diff (`git diff main..HEAD`). Verify zero new `.unwrap()`/`.expect()`
   on runtime data, zero discarded `set_permissions`, zero unbounded durations,
   and zero unguarded `confirmMode` paths.
4. **Require a regression test per security fix:** Every security fix must ship
   with a deterministic unit or CLI integration test that fails without the fix
   and passes with it.
5. **Run the full verification gate:**

```sh
./scripts/check-secret-hygiene.sh
cargo fmt --all -- --check
cargo clippy --locked --offline --workspace --all-targets -- -D warnings
cargo test --locked --offline --workspace
cargo build --locked --offline --release --bin runtree
./target/release/runtree docs --schema | cmp - schema/runtree.schema.json
./target/release/runtree docs --schema personal | cmp - schema/runtree.local.schema.json
./target/release/runtree docs --schema machine | cmp - schema/runtree.machine.schema.json
```
