## Summary

<!-- Describe what this PR changes and why. -->

## Related Issue

<!-- Link any related issue, e.g. Fixes #123 -->

## Verification

<!-- Describe how you tested these changes (commands run, live/PTY checks, edge cases). -->

## AI Assistance

<!-- If you used AI coding tools, briefly note how they were used and confirm you reviewed and tested all changes. -->

## Checklist

- [ ] `cargo fmt --all -- --check` passes
- [ ] `cargo clippy --locked --workspace --all-targets -- -D warnings` passes cleanly
- [ ] `cargo test --locked --workspace` passes
- [ ] Regenerated `schema/runtree.schema.json`, `schema/runtree.local.schema.json`, and `schema/runtree.machine.schema.json` (if `crates/runtree-protocol/src/config.rs` or `crates/runtree-protocol/src/config/` changed)
- [ ] Changes align with the design principles in `AGENTS.md`
- [ ] First-time external contributors: ready to sign the [CLA](./CLA.md) via the automated PR comment check
