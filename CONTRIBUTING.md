# Contributing to runtree

Thanks for your interest in contributing to runtree! Bug reports, documentation improvements, tests, and focused pull requests are all welcome.

## Before You Start

- **Check existing issues and PRs** first to avoid duplicating work.
- **Discuss larger changes before coding.** For new `runtree.yaml` primitives, CLI surface changes, or architectural refactors, please open an issue first to align on the design.
- **Read the project's design principles first.** [AGENTS.md](./AGENTS.md) is the authoritative reference for runtree's product philosophy, architecture, implementation conventions, and verification expectations. Follow [.agents/skills/runtree-rust/SKILL.md](./.agents/skills/runtree-rust/SKILL.md) when writing or reviewing Rust code under `crates/`, and [.agents/skills/runtree-ux/SKILL.md](./.agents/skills/runtree-ux/SKILL.md) for user-facing CLI/TUI text, prompts, or docs.

## Repository Layout

The workspace contains five Rust crates under `crates/`, with dependencies flowing downward:

- `crates/runtree-protocol` — Config types and validation, JSON Schema generation, RPC contracts, exit codes, and redaction.
- `crates/runtree-core` — Config loading, service selection, environment/route resolution, worktree setup, and offline docs.
- `crates/runtree-daemon` — Process lifecycle and ownership, PTYs, reverse proxy, and health checks.
- `crates/runtree-tui` — Interactive TUI workspace and selection composer.
- `crates/runtree-cli` — CLI argument parsing, dispatch, targeting, and structured output.

## Development Setup

### Prerequisites

- **Rust `1.88+`** (see `rust-version` in `Cargo.toml`) with `clippy` and `rustfmt`
- macOS or Linux (the full test suite uses Unix domain sockets, PTYs, and loopback TCP)

### Build and Test

Run Cargo commands from the workspace root:

```sh
# Check formatting (rustfmt.toml)
cargo fmt --all -- --check

# Fast typecheck across workspace and tests
cargo check --locked --workspace --tests

# Lint (CI denies warnings)
cargo clippy --locked --workspace --all-targets -- -D warnings

# Unit tests for fast-iterating crates
cargo test --locked -p runtree-protocol -p runtree-core -p runtree-tui

# Full workspace suite (including CLI and daemon integration tests)
cargo test --locked --workspace

# Validate evaluation reports and review links (run in CI on Linux; required when editing evals/)
cargo run --locked -p runtree-core --example check_evals

# Verify repository secret hygiene (run in CI; confirms zero provider-shaped secrets in tracked files)
./scripts/check-secret-hygiene.sh

# Self-test day-2 debug eval harness against the built release binary (required when editing evals/debug/)
cargo build --locked --release --bin runtree
python3 evals/debug/scripts/selftest_debug_evals.py --runtree-bin "$PWD/target/release/runtree"
```

### Optional Local Git Hygiene

To catch formatting, secret hygiene, and Clippy issues before pushing — and keep `git blame` clean across bulk formatting commits — enable the repository's zero-dependency Git config once per clone:

```sh
git config core.hooksPath .githooks
git config blame.ignoreRevsFile .git-blame-ignore-revs
```

The repository also includes `.editorconfig` and `.gitattributes` to keep line endings (`LF`) and indentation consistent across editors.

### Keeping the JSON Schemas in Sync

Whenever you edit configuration types or schema definitions in `crates/runtree-protocol/src/config.rs` (or `crates/runtree-protocol/src/config/`), regenerate all three committed schemas and commit the diffs with your change:

```sh
cargo run --locked --bin runtree -- docs --schema > schema/runtree.schema.json
cargo run --locked --bin runtree -- docs --schema personal > schema/runtree.local.schema.json
cargo run --locked --bin runtree -- docs --schema machine > schema/runtree.machine.schema.json
```

CI verifies that `schema/runtree.schema.json`, `schema/runtree.local.schema.json`, and `schema/runtree.machine.schema.json` all stay in sync with `runtree docs --schema`.

## Pull Request Guidelines

- **Keep PRs focused.** Address one bug or feature per PR; separate unrelated formatting or refactoring into its own PR.
- **Include tests.** Cover new behavior and edge cases with unit tests (`runtree-protocol`, `runtree-core`, `runtree-tui`) or integration tests under `crates/runtree-cli/tests/`.
- **Update user-facing docs when behavior changes.** Keep CLI help text, offline docs (`runtree docs`), `README.md`, and generated schema/guides in sync with code changes.
- **Formatting and CI:** Run `cargo fmt --all` and confirm `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, and `cargo test --locked --workspace` pass before opening a PR. `main` uses a linear history (Squash or Rebase merges).

## AI-Assisted Contributions

Pull requests created with AI coding tools are welcome as long as they meet the same standards as human-written contributions:

- **Disclose AI assistance** briefly in your PR description.
- **Review every line yourself.** Make sure you understand the diff, why it is needed, and how it fits [AGENTS.md](./AGENTS.md).
- **Verify locally.** Run the build, linter, and test suite yourself—do not submit unverified or large, unfocused AI-generated PRs.
- **License compatibility:** Ensure all submitted code is compatible with this repository's [Apache-2.0 license](./LICENSE) and [CLA](./CLA.md).
- **Accountability:** You remain responsible for the correctness, clarity, and maintenance of your submission.

## Community & Licensing

- All participants are expected to follow our [Code of Conduct](./CODE_OF_CONDUCT.md).
- runtree is licensed under the [Apache License, Version 2.0](./LICENSE) (see [NOTICE](./NOTICE)).
- External pull requests require signing our one-time [Contributor License Agreement (CLA)](./CLA.md). When you open your first pull request, an automated check will prompt you to confirm by commenting `I have read the CLA Document and I hereby sign the CLA` on the pull request. You retain copyright ownership of your contributions.
