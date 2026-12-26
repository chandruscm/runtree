# runtree

runtree is a single-binary Rust CLI and TUI for orchestrating local and remote
development services across Git worktrees.

This repository builds runtree itself. Run Cargo commands from the workspace
root. You don't need a `runtree.yaml` to work on runtree.

## Product philosophy

runtree is agent-first. runtree understands infrastructure. Coding agents
understand applications. Users define workflows.

- Authoring a repository or personal config is usually a one-time investment, revisited when
  infrastructure changes. Optimize setup for coding agents and everyday CLI
  and TUI operation for both people and agents. Keep YAML easy to inspect,
  review and edit without an agent.
- Preserve composable primitives that solve distinct problems. Address
  authoring complexity with precise offline documentation, schemas, prompts,
  actionable diagnostics and feedback that lets agents recover independently.
  Judge setups by correctness, reproducibility, flexibility and maintainability,
  rather than file length, setup time or tool calls.
- Teach agents to investigate what each provider supplies and consumes.
  Distinguish independent decisions from derived values. Review repetition
  for decisions encoded more than once. Require evidence for compatibility
  constraints. Keep setup guidance neutral: don't prescribe a decomposition,
  naming scheme, dependency graph or preferred workflow.

## Architecture

The workspace has five crates under `crates/`. Dependencies flow from the CLI
through the TUI, daemon and core to the protocol layer.

- `runtree-protocol` — Configuration types and validation, template expression parser (`template.rs`), JSON Schema, RPC contracts, exit codes and redaction.
- `runtree-core` — Configuration loading, service selection (`composition.rs`), shared contexts (`contexts.rs`), whole-config design audit (`inspect.rs`), selection diffing (`diff.rs`), environment and route resolution (`resolver.rs`), worktree setup and offline docs.
- `runtree-daemon` — Process lifecycle and ownership (`orchestrator.rs`, `stop.rs`), PTYs, reverse proxy and health checks.
- `runtree-tui` — Interactive workspace and the composer shared by TUI Start and `runtree start -i`.
- `runtree-cli` — Arguments and dispatch, active-run targeting (`target.rs`) and structured output (`output.rs`).

Share orchestration logic between the CLI and TUI. Keep blocking work off the TUI render loop.

## Design principles

- Before writing, reviewing, refactoring or auditing Rust code under `crates/`,
  follow [runtree-rust](.agents/skills/runtree-rust/SKILL.md).
- Before changing or reviewing security boundaries, template/secret handling,
  policy enforcement, proxy/TLS/IPC, process signaling, FFI or release
  workflows, follow [runtree-security](.agents/skills/runtree-security/SKILL.md).
- Before adding, changing or reviewing user-facing text, interactive sequences,
  keyboard controls, terminal layouts or rendering, follow
  [runtree-ux](.agents/skills/runtree-ux/SKILL.md). Check the affected CLI,
  TUI, documentation, prompts and generated guides for consistent wording.
- Always spell `runtree` in lowercase in user-facing text, including headings and sentence starts. Preserve technical identifiers.

- Keep application, framework, package manager and provider decisions in project YAML.
  Never infer behavior from tool names, manifests or repository layout, or rewrite commands for a particular stack.
  Keep documentation, examples, prompts, help and diagnostics technology-agnostic.
  Use generic executables to demonstrate runtree behavior. Leave application-specific instructions to the application.
  Before adding a primitive, try the existing ones and explain how an unrelated application would use it.
- Teach the smallest useful example first. Give each concept one authoritative explanation
  and point to it when more detail is needed. Review everyday commands: what capability
  or independent choice does each selection provide? Distinguish repeated literals,
  derived values and decisions the operator has to make twice.
- One config file should normally suffice. Pass values through process environments without rewriting application sources or `.env` files.
  Support inline commands, checks and multiline scripts; reuse existing scripts without requiring runtree-specific files.
  Keep runtime state and personal presets outside the checkout. Ship one native binary with no external runtime dependencies.
- Use `ConfigPaths` for repository and personal discovery, plus machine-wide config (`~/.runtree/config.yaml` and optional `/etc/runtree/config.yaml`) for machine-only boundaries (`policy`, `limits`, `runtime`, `worktree.baseDir`) and user defaults (`open`, `proxy`, machine `routing` listener defaults). A personal config belongs to a local clone, including its linked worktrees.
  Keep personal and machine settings out of repository YAML and repository guides. Preserve `--config` as an exclusive project-file selection (never bypassing machine boundaries).
- **Stateless between runs.** Observe the current filesystem, live processes and explicitly configured checks.
  Never persist input fingerprints, task completion records or historical timestamps to decide whether preparation is needed.
  Active orchestration and cleanup may require bookkeeping. Clearing caches after stopping all runs must not affect startup correctness.
- Respect work performed outside runtree by developers, agents, IDEs, Git hooks and other tools. Recheck current conditions regardless of who produced them.
- **Observe, don't infer.** Report process lifecycle events, exit codes, infrastructure conditions and explicitly configured checks.
  Logs provide context for people and agents. Never classify application success or failure from log content or arbitrary startup delays.
- Prefer existing repository tooling for application repairs. Automate recurring work with tasks where useful; avoid steering authors toward custom dependency validators.
- Services provide capabilities; tasks perform work. Scopes define ownership and triggers define when to evaluate a task.
  Keep advanced configuration optional so simple applications stay simple.
- A **service** is a capability. Each **environment** fully defines how to provide it.
  A **preset** selects environments. Never inherit runtime settings or infer behavior from names.
- Start a complete preset **or** explicit `service=environment` pairs. `requires`, template references and `dependsOn` validate selections without adding services (`requires` enforces selection without startup ordering; `dependsOn` orders startup and readiness). Use `contexts`/`bind` when multiple providers establish shared public settings and must agree, and optional peer references (`{{ services.<id>?.<prop> ?? <fallback> }}`) when a consumer should use a peer only if selected.
  Apply the same rules to previews and execution. Editing a preset in the composer creates a custom copy.
- Verify new setups with explicit selections, including providers with only one environment.
  Ask users which workflows they want before creating presets. Omit `presets` and `defaultPreset` unless requested.
- Identify runs by repository, exact worktree path and resolved selections, independent of argument order or preset name.
  Require `--id` when an active target is ambiguous.
- Isolate resources by run by default. Share compatible resources within an exact worktree or repository only when explicitly scoped.
  Stop a shared process only when its last owner leaves. External reuse is opt-in; never stop external processes, even with `--force`.

## Build and test

Start with the affected crate or integration test. For code changes, finish with
the full workspace suite and a warning-free release build. The full suite needs
Unix sockets, PTYs and loopback TCP.

```sh
cargo fmt --all -- --check
cargo check --locked --offline --workspace --tests
cargo test --locked --offline -p runtree-protocol -p runtree-core -p runtree-tui
cargo clippy --locked --offline --workspace --all-targets -- -D warnings
cargo test --locked --offline --workspace
cargo build --locked --offline --release --bin runtree
./target/release/runtree docs --schema | cmp - schema/runtree.schema.json
./target/release/runtree docs --schema personal | cmp - schema/runtree.local.schema.json
./target/release/runtree docs --schema machine | cmp - schema/runtree.machine.schema.json
```

After editing `crates/runtree-protocol/src/config.rs` (or `crates/runtree-protocol/src/config/`), rebuild the release binary,
then regenerate all three schemas:
- `./target/release/runtree docs --schema > schema/runtree.schema.json`
- `./target/release/runtree docs --schema personal > schema/runtree.local.schema.json`
- `./target/release/runtree docs --schema machine > schema/runtree.machine.schema.json`
Review and commit all three generated diffs with the configuration change.

## Implementation conventions

- Under `services.<id>.environments.<name>`, `command` starts a managed process, `url` declares an existing endpoint and `exports` alone supplies values.
  Only managed processes own PTYs. Keep `reuseExternal` distinct from declared URLs and honor both CLI and machine reuse restrictions.
- Allow mutual endpoint references. Resolve exports before launch and detect export cycles separately from `dependsOn` readiness cycles.
  Expose only declared values to consumers, never a provider's entire environment.
- Resolve `envFiles`, `envCommand`, `env`, `envJson` and `envJsonPatch` in that order.
  Preserve redaction through renamed exports, JSON, previews, logs and errors. Passive status must never execute secret commands.
- Use daemon-recorded owners and dependencies for teardown even if configuration disappears.
  On failure, roll back only resources acquired by that operation.
- Provide non-interactive equivalents for interactive actions. Use camelCase JSON and the existing `ok` envelopes, supporting `--compact` for concise single-line JSON and global `--text` for human-readable output in non-TTY pipes (mutually exclusive with `--json`).
  Return a stable `UPPER_SNAKE_CASE` error code, semantic `ExitCode`, structured details and a concrete recovery hint.
- For config or flag changes, update CLI help, offline docs, prompts, starter examples and generated guides as applicable.
  `crates/runtree-core/src/skill.rs` discovers and updates application guides (default `.agents/skills/runtree/` and `AGENTS.md`). Keep personal presets out of committed guides.
- When changing build/test commands, workspace layout, security boundaries, supported versions or repository workflows, review `CONTRIBUTING.md`, `SECURITY.md` and `.github/` templates/release settings and update them as needed.
- Prefer dependencies already locked in `Cargo.lock`. Keep config and protocol versions at `1` unless explicitly directed otherwise.

## Verification

- **Resolution:** Test invalid selections, ordering, cycles, interpolation and redaction in protocol and core.
  Compare `start --dry-run --json` with live selections, allowing for dynamic ports. Use arbitrary executable names to catch tool-specific behavior.
- **CLI and daemon:** Cover exit codes and JSON on success and failure in the domain test binaries under `crates/runtree-cli/tests/` (sharing harness helpers in `crates/runtree-cli/tests/common/mod.rs`).
  Use free ports and `.no_proxy()` on local `reqwest` clients. Declare `DaemonGuard` after `TempDir` so it drops first. Use `ChildGuard` for external fixtures.
- **Ownership:** Run two selections in one checkout and repeat in a linked worktree. Check distinct run IDs, ports and PIDs for isolated processes,
  shared PID reuse, exact `stop --id` targeting, last-owner cleanup and external process survival after forced stops.
- **Interactive changes:** Use a real PTY. Compare `start -i`, TUI Start and explicit arguments for equivalent selections, confirmations and run IDs.
  Exercise cancellation and invalid choices.

For live tests, use a disposable checkout, the absolute path to the candidate binary
and a dedicated `--state-dir` for every command in the session. Clear inherited `RUNTREE_DAEMON_SOCKET`.
After rebuilding, stop the test daemon once so the next start loads the new binary.

Check `status --active --compact --json`, configured `verify` checks and an independent endpoint or process observation.
Stop the fixture's runs and daemon, then confirm application sources and `.env` files are unchanged.
Report dry-run coverage separately from live results.

## Git and releases

- Make focused, independently buildable commits with subject-only messages. Never rewrite published history.
- For packaging, versioning or publication, follow [runtree-release](.agents/skills/runtree-release/SKILL.md).
  Version bumps, tags, pushes and publication require an explicit request.
