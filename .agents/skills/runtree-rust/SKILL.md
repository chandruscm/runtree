---
name: runtree-rust
description: Use when writing, reviewing, refactoring, or auditing Rust code across runtree's workspace crates (`crates/`), Cargo manifests, async daemon/proxy/PTY code, TUI rendering, CLI commands, or FFI/unsafe blocks.
---

# Write, review, and audit Rust in runtree

This guide adapts production Rust principles from the Microsoft Pragmatic Rust
Guidelines (MIT) and Apollo GraphQL Rust Best Practices (MIT) to runtree's
five-crate workspace and [AGENTS.md](../../../AGENTS.md). Follow it when
authoring new Rust code, reviewing PRs, or refactoring existing modules.

For systematic crate-by-crate audits, also read
[references/audit-checklist.md](./references/audit-checklist.md).

## 1. Crate boundaries and compiler-enforced invariants

- Respect downward dependencies:
  `runtree-cli` -> `runtree-tui` -> `runtree-daemon` -> `runtree-core` -> `runtree-protocol`.
  Keep shared orchestration logic in `runtree-core` and `runtree-daemon` so CLI
  and TUI behave identically.
- Target **Rust Edition 2024** and **MSRV `1.88`** (`rust-version.workspace = true`).
  Prefer crates already locked in `Cargo.lock`; avoid adding dependencies when
  `std` or existing workspace crates already cover the need.
- Never write to stdout or stderr (`print!`/`println!`/`eprint!`/`eprintln!`)
  from library crates (`runtree-protocol`, `runtree-core`, `runtree-daemon`,
  `runtree-tui`; enforced by `#![warn(clippy::print_stdout, clippy::print_stderr)]`).
  Stray output corrupts CLI `--json` envelopes and TUI raw-mode screens; return
  structured diagnostics or emit through a caller-supplied progress sink instead.
- Never leave `dbg!`, `todo!`, `unimplemented!`, `std::mem::forget`, or
  `Rc<Mutex<_>>` in production code (enforced via `[workspace.lints.clippy]`).
- Fix Clippy warnings properly rather than silencing them. Use narrow
  `#[allow(...)]` only with a concrete reason (for example, clap `Subcommand`
  enums or bounded internal helpers).

## 2. Errors, panics, and secret redaction

- **Panic means stop the program; `Result` is for fallible operations.**
  Return `RuntreeResult<T>` (`Result<T, RuntreeError>`) with a stable
  `UPPER_SNAKE_CASE` error code, semantic `ExitCode`, structured details, and a
  concrete recovery hint. Never introduce `anyhow` or `thiserror`.
- **No `.unwrap()` or `.expect()` on external or runtime inputs** in production
  code — including user config, filesystem/network/IPC I/O, UTF-8/JSON parsing,
  child processes, and timestamps. Reserve `.expect("clear invariant")` strictly
  for mathematically upheld internal invariants (such as a hard-coded valid regex
  or non-empty slice just checked above).
- **Avoid lock-poisoning cascades:** Keep critical sections short and panic-free
  so `Mutex`/`RwLock` poisoning cannot occur; when recovering or handling a
  poisoned lock on daemon shutdown/cleanup paths, prefer `unwrap_or_else(|e| e.into_inner())`
  over crashing the entire daemon and orphaning managed PTYs.
- **Broken pipes:** In CLI output paths, handle `ErrorKind::BrokenPipe` cleanly
  so piping `runtree ... | head` exits without panicking.
- **Preserve secret taint everywhere:** Never format raw secrets, env command
  outputs, or unredacted commands into `RuntreeError`, logs, previews, diffs, or
  panic messages. Route user-visible diagnostics through `SensitiveValues` /
  streaming redaction.

## 3. Async Tokio, locking, and `musl` stack safety

- **Never hold `std::sync::Mutex` or `RwLock` guards across `.await`**
  (`clippy::await_holding_lock`). Scope lock guards in tight `{ ... }` blocks,
  clone only the small values needed, and drop the guard before awaiting.
- **Never block Tokio worker threads:** Do not call `std::thread::sleep`,
  blocking `std::process::Command::output`, blocking PTY reads/writes, or heavy
  filesystem walks directly inside `async fn`. Use `tokio::time::sleep`,
  `tokio::process::Command`, or `tokio::task::spawn_blocking`.
- **Keep async futures small:** runtree ships static `musl` Linux binaries
  (`x86_64-unknown-linux-musl`, `aarch64-unknown-linux-musl`), where thread
  stacks are tighter than glibc. Watch for large stack frames in `async fn`,
  box large payloads, and `Box::pin(...)` large top-level or recursive futures.
- **Verify cancellation safety in `tokio::select!`:** Every branch inside a loop
  `select!` must tolerate being dropped mid-await without losing buffered data
  or leaving shared state inconsistent.
- **Bound all memory and queues:** Cap ring buffers, caches (such as SNI certs),
  log/traffic history, and HTTP response bodies so long-running daemons and noisy
  processes cannot leak unbounded RAM.

## 4. TUI render-loop isolation (`runtree-tui`)

- Keep the 60fps draw and input loop strictly non-blocking: zero daemon RPCs,
  filesystem checks, or process probes on the render thread. Offload I/O to
  background tasks communicating via coalesced/debounced channels.
- Guarantee terminal cleanup (disable raw mode, mouse capture, bracketed paste,
  leave alternate screen, restore cursor) across normal exit, errors, and
  partial initialization failures.

## 5. OS resources, PTYs, and process ownership

- **Explicit file open options and permissions:** Pass `.truncate(false)` or
  `.truncate(true)` explicitly whenever `.create(true)` is used with `.write(true)`.
  Protect state directories (`0o700`), sockets, lockfiles, and local CA private
  keys (`0o600`).
- **Process groups and reaping:** Managed runners and hook commands own process
  groups; stop them by terminating the full process group and reaping child
  handles so no zombie or grandchild processes survive. Never stop external
  processes (`reuseExternal`), even with `--force`.
- **RAII cleanup:** Wrap locks, temporary files, rollback claims, and test
  daemons in drop guards. Declare `DaemonGuard` after `TempDir` in tests so the
  daemon stops before the temp directory is removed.

## 6. FFI and `unsafe` soundness

- Minimize `unsafe` scope and wrap it inside a safe abstraction whose callers
  cannot trigger undefined behavior.
- Every `unsafe` block **must** carry a `// SAFETY:` comment explaining why each
  precondition holds (enforced by `clippy::undocumented_unsafe_blocks`).
- Inside `CommandExt::pre_exec` (between `fork` and `exec`), call **only**
  async-signal-safe syscalls — never allocate, log, lock a mutex, or format
  strings.
- Across C FFI (`crates/runtree-core/src/macos_socket.c`, `cow.rs`,
  `process_probe.rs`) and unchecked UTF-8 slicing (`redact.rs`), verify buffer
  sizes, null pointers, and UTF-8 char boundaries explicitly before entering
  `unsafe`.

## 7. Ownership, allocations, and module hygiene

- **Borrow by default:** Accept `&str`, `&Path`, and `&[T]` instead of `&String`,
  `&PathBuf`, and `&Vec<T>`. Use `Cow<'_, str>` or in-place buffer reuse in hot
  proxy, PTY framing, and streaming redaction paths. Avoid cloning large structs
  when a reference or small ID suffices.
- **Size-smart types:** Box large enum variants and large `Err` types so common
  variants and `Result` stack frames stay small. Note that `Box<T>` preserves
  `serde` JSON wire format and `schemars` JSON Schema output.
- **Keep modules navigable:** Keep subcommands, resolution stages, TUI handlers,
  and integration tests in focused domain modules (such as
  `crates/runtree-cli/src/*.rs`, `crates/runtree-core/src/resolver/*.rs`,
  `crates/runtree-tui/src/app/*.rs`, and `crates/runtree-cli/tests/*.rs`). Avoid
  growing large monoliths (such as `crates/runtree-daemon/src/probes.rs`) and
  replace 8+ argument functions with small typed parameter structs when touching
  those areas.
- **Exhaustive matching:** Prefer explicit enum variants over catch-all `_` arms
  when adding a new variant should trigger a compile error to review every
  call site.

## 8. Testing and verification

- Cover resolution, cycles, interpolation, and redaction deterministically in
  `runtree-protocol` and `runtree-core` unit tests; use arbitrary executable
  names so behavior stays stack-agnostic.
- In integration tests, bind ephemeral free ports, pass `.no_proxy()` on local
  `reqwest` clients, wait on explicit readiness/events instead of fixed sleeps,
  and guard external fixtures with `ChildGuard`.
- Before finishing any Rust change, run the full sequence from
  [AGENTS.md](../../../AGENTS.md#build-and-test), including
  `cargo fmt --all -- --check`,
  `cargo clippy --locked --offline --workspace --all-targets -- -D warnings`,
  `cargo test --locked --offline --workspace`, release build, and JSON Schema
  `cmp` verification.
