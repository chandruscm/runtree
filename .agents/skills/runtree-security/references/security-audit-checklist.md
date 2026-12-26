# runtree security audit checklist

Use this reference alongside [SKILL.md](../SKILL.md) when reviewing pull
requests or auditing runtree crates for regressions in security invariants.

## 1. Fast automated sweeps over a branch diff

Run from the repository root against the base branch (`main`):

```sh
# 1. Secret hygiene script (repo-wide)
./scripts/check-secret-hygiene.sh

# 2. New panics, unsafe blocks, raw PID casts, unchecked deadlines, or ignored permissions
git diff main..HEAD -- 'crates/*/src/*.rs' 'crates/*/src/**/*.rs' ':!*tests*' \
  | rg '^\+[^+]' \
  | rg -n '\.unwrap\(|\.expect\(|panic!\(|unsafe\b|as i32|Instant::now\(\)\s*\+|let _ = .*set_permissions'

# 3. Verify no unguarded TLS verification bypasses exist outside loopback
rg -n 'dangerous\(\)|NoCertVerify|danger_accept_invalid' crates/*/src/

# 4. Verify every resolve_service_context caller in CLI/TUI checks confirmMode when applicable
rg -n 'resolve_service_context|resolve_verify_context' crates/runtree-cli/src/ crates/runtree-tui/src/

# 5. Verify no raw kill/killpg uses unchecked `as i32` casts
rg -n 'kill\(|killpg\(|Pid::from_raw' crates/*/src/

# 6. Verify all unsafe blocks carry SAFETY comments and runtree-tui stays unsafe-free
rg -n 'unsafe\s*(\{|fn|extern)' crates/*/src/
rg -n 'forbid\(unsafe_code\)' crates/runtree-tui/src/lib.rs
```

## 2. Per-crate security probes

### `runtree-protocol`
- **Validation (`config/validate.rs`, `config/primitives.rs`):**
  - Are relative directories (`dir`, `logs.dir`, worktree file setup entries)
    validated via `Path::components()` against `..`, root/prefix, and
    case-insensitive `.git`?
  - Are parsed durations capped against overflow (`<= 365d`) and checked for
    zero where zero would cause a tight spin loop?
- **Redaction (`redact.rs`):**
  - Does `ExportTaint` / composed JSON drop iteratively and enforce a depth cap?
  - Are renamed exports, JSON/URL/base64 variants, and `RuntreeError` details
    all scrubbed before emission?

### `runtree-core`
- **Template engine (`resolver/template_eval.rs`, `composition/endpoint.rs`, `composition/fields.rs`):**
  - Is interpolation strictly single-pass so runtime values containing
    `{{ ... }}` or `${VAR}` are never re-evaluated?
  - Are expanded output size and evaluation recursion depth bounded?
  - Are origin comparisons case-insensitive for scheme and host?
- **Filesystem & discovery (`paths.rs`, `config/discovery.rs`, `skill.rs`, `worktrees.rs`, `state.rs`, `worktree_state.rs`):**
  - Do out-of-tree personal configs and guide updates use `O_NOFOLLOW` + `fstat`
    (regular file, owner, mode) and atomic temp-file renames?
  - Does `ensure_secure_dir` re-verify directory type, owner, and `0o700` mode
    after creation?
  - Are all `set_permissions` errors propagated rather than ignored?
  - Does `copy_recursive` verify canonical parent confinement inside the
    worktree before copying?
- **Opener & FFI (`opener.rs`, `macos_socket.c`, `process_probe.rs`, `cow.rs`):**
  - Does macOS `open -a` reject path-like app names unless explicitly authorized
    in personal/machine `open.apps`?
  - Are C structs zero-initialized before syscalls, and are `pid`/`fd` bounds
    checked via `i32::try_from` before crossing FFI?

### `runtree-daemon`
- **Probes & TLS (`probes.rs`, `tls.rs`):**
  - Do non-loopback HTTPS probes strictly verify certificates against OS roots +
    local CA?
  - Do custom `routing.cert` bundles stay isolated from shared `ca-bundle.pem`?
  - Is the local CA constrained (`BasicConstraints::Constrained(0)`), is its key
    opened with `O_NOFOLLOW` and verified `0o600`, is SNI signing restricted to
    allowed hostnames with a bounded cache, and are `OsStr` paths passed without
    shell interpolation?
- **Reverse proxy (`proxy.rs`):**
  - Are `Upgrade:` tunnels restricted to HTTP/1.1 `GET` WebSocket upgrades with
    zero body, and are hop-by-hop + `Connection`-nominated headers stripped on
    both requests and responses?
  - Are duplicate `Host` headers, `@` userinfo, and `Host`/`:authority`
    mismatches rejected?
  - Is `X-Forwarded-Proto` prevented from downgrading incoming HTTPS or being
    trusted on local loopback fallback?
  - Is the 404 route table gated on loopback listeners and peers, is
    `TrafficRecord.path` bounded, and is `Set-Cookie` `Domain=` deduplicated?
- **IPC, limits, and lifecycle (`server.rs`, `orchestrator.rs`, `pty_manager.rs`, `stop.rs`, `triggers.rs`, `observation/query.rs`):**
  - Does the daemon verify `SO_PEERCRED` UID and cap concurrent IPC connections?
  - Do `BeginStart` and `RecordRun` both enforce `limits.maxActiveRuns` for new
    runs and validate that `scopes`/`origins` keys belong to `selections`?
  - Are task locks released before rollback or teardown paths that can acquire
    shared task locks?
  - Does `pty_manager.rs` clean up reaped PGIDs immediately before restart
    backoff via `killpg` only, and never signal individual reaped PIDs?
  - Are regex counts, `.gitignore` reads, glob matching, and context-window
    queries bounded to linear time and bounded memory?

### `runtree-cli`, `runtree-tui`, and CI/packaging
- **Confirmation policy (`cli_args.rs`, `lifecycle.rs`, `exec.rs`, `observe.rs`, `remote_logs.rs`, `runtree-tui/src/app/actions.rs`):**
  - Do `start`, `restart`, `prepare`, `run`, `exec`, `shell`, `env`, `verify`,
    `logs <remote>`, `open`, `url`, `ci`, and TUI `Task`/`Split` actions enforce
    `policy.confirmMode` **before** executing `envCommand` or protected actions?
- **Environment isolation (`observe.rs`, `exec.rs`, `ci/exec.rs`, `pty_manager.rs`):**
  - Does every spawned service/shell/exec process remove inherited host
    variables matching `envExclude`?
- **Signals & workflows (`lifecycle.rs`, `.github/workflows/release.yml`):**
  - Are SIGINT/SIGTERM streams registered outside `loop { select! }` with
    `biased;`?
  - Are CI tokens passed via ephemeral headers or secret env vars, never
    embedded in remote URLs or `.git/config`?

## 3. Severity triage rubric

- **HIGH:** Direct bypass of a documented `SECURITY.md` boundary (TLS MITM on
  remote hosts, `policy.confirmMode` / `limits.maxActiveRuns` bypass, secret
  redaction leak, second-order template injection, shared CA poisoning, proxy
  request smuggling, PID-reuse collateral kill, path escape into `.git`).
- **MEDIUM:** Defense-in-depth weakness, local DoS (stack overflow, panic on
  malformed input, quadratic/exponential matcher, unbounded connections), file
  mode/TOCTOU race, host/header parsing edge case, or daemon self-deadlock.
- **LOW:** Hardening hygiene, C/FFI defensive checks, missing `// SAFETY:` or
  `#![forbid(unsafe_code)]`, CI credential-handling improvements, or boundary
  documentation clarity.
