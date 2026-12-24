# runtree Rust codebase audit checklist

Use this playbook when performing a full-workspace or per-crate Rust audit.
Audit crates in dependency order so lower-layer fixes inform upper layers:

1. `crates/runtree-protocol`
2. `crates/runtree-core`
3. `crates/runtree-daemon`
4. `crates/runtree-tui`
5. `crates/runtree-cli`

Always report findings by severity before applying large refactors, and keep
behavioral fixes separate from structural refactors.

## 1. Automated diagnostic sweeps

Run these read-only checks from the workspace root to collect objective signals:

```sh
# Baseline CI lint check (must be 0 warnings)
cargo clippy --locked --offline --workspace --all-targets -- -D warnings

# Deep audit pass: stack-heavy futures, suspicious patterns, panic/allocation smells
cargo clippy --locked --offline --workspace --all-targets --message-format=short -- \
  -W clippy::large_futures \
  -W clippy::await_holding_lock \
  -W clippy::unwrap_used \
  -W clippy::expect_used \
  -W clippy::inefficient_to_string \
  -W clippy::needless_pass_by_value \
  -W clippy::cloned_instead_of_copied \
  -W clippy::manual_assert \
  -W clippy::exit

# Library stderr audit (check for prints that could corrupt TUI raw mode or --json)
cargo clippy --locked --offline \
  -p runtree-protocol -p runtree-core -p runtree-daemon -p runtree-tui \
  --lib --message-format=short -- -W clippy::print_stderr
```

Run targeted pattern scans over production code (`src/`, excluding `#[cfg(test)]`):

- **Blocking inside async code:** `thread::sleep`, `std::fs::`, `std::process::Command`
  inside `async fn` in `runtree-daemon` and `runtree-tui`.
- **Lock panics:** `.lock().unwrap()`, `.lock().expect(`, `.read().unwrap()`,
  `.write().unwrap()` in `runtree-daemon` (evaluate poison recovery vs. panic).
- **Unbounded growth:** `mpsc::unbounded_channel`, unbounded `Vec` / `HashMap` /
  `VecDeque` accumulation on long-lived daemon or proxy connections.
- **Cancellation safety:** `tokio::select!` inside loops with stateful futures
  (e.g., `read_line`, `write_all`, multi-step RPC calls).
- **`unsafe` review:** Re-verify every `unsafe` block and `// SAFETY:` comment
  against actual runtime invariants (especially `macos_socket.c`, `cow.rs`,
  `process_probe.rs`, `client.rs::pre_exec`, and `redact.rs`).
- **Monolith hotspots:** Flag files > 2,000 LOC and functions with
  `#[allow(clippy::too_many_arguments)]` for incremental extraction when touched.

## 2. Crate-specific audit focus

- **`runtree-protocol`:** Schema fidelity (`runtree docs --schema`), serde wire
  compatibility, DFA redaction bounds/UTF-8 safety, zero external runtime I/O.
- **`runtree-core`:** Statelessness between runs (no cached history/fingerprints),
  taint propagation through every export/patch/env layer, symlink/CoW/worktree
  path safety, zero stdout/stderr leaks.
- **`runtree-daemon`:** Lock scope vs. `.await`, `musl`-safe future sizes,
  rollback atomicity on start failure, PGID cleanup and external-process safety,
  reverse proxy header/cookie/DNS-rebinding isolation, CA/socket permissions
  (`0o600`/`0o700`), bounded PTY & traffic ring buffers.
- **`runtree-tui`:** Strict non-blocking 60fps render loop, terminal restoration
  on all exit/error paths, large future boxing on spawned background tasks.
- **`runtree-cli`:** Clean `BrokenPipe` handling, `--json` stdout purity,
  `--text` / `--compact` / exit code consistency, `Box::pin` on large top-level
  command futures, opportunities to extract self-contained subcommands out of
  `src/main.rs`.

## 3. Severity rubric

- **P0 — Soundness, security, deadlock, or data loss:** UB in `unsafe`/FFI,
  secret redaction leak, trust-boundary bypass, lock held across `.await`,
  unbounded daemon crash/OOM on untrusted input, accidental kill of external
  processes.
- **P1 — Correctness, crash, stack overflow, or resource leak:** Production
  `.unwrap()`/`.expect()` on fallible runtime data, large futures risking stack
  overflow on `musl`, blocking Tokio workers, leaked child processes/FDs,
  library stderr corrupting TUI/JSON output, cancellation-unsafe `select!`.
- **P2 — Maintainability, modularity, or hot-path performance:** Redundant
  allocations/clones in proxy/PTY/redaction loops, monolithic modules or
  8+ argument helpers hindering contributor changes, duplicated orchestration
  between CLI and TUI.
- **P3 — Idioms and polish:** Minor signature improvements (`&Path`, `&str`),
  non-exhaustive matches, test determinism.

## 4. Audit report structure

When reporting an audit, group findings by severity (`P0` -> `P3`), and for each
finding include:

1. **Exact file and line range** (`path:line`).
2. **Concrete failure mode** (what breaks, under what condition).
3. **Minimal recommended fix** (and whether it can be compiler-enforced afterward).
4. **Suggested commit grouping** (keep behavioral fixes separate from refactors).
