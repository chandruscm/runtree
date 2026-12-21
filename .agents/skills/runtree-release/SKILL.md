---
name: runtree-release
description: Use when preparing or reviewing runtree versions, release archives, GitHub Actions, Homebrew or npm packaging and publication.
---

# Package and release runtree

Use `.github/workflows/release.yml` at the repository root as the source of truth. Version bumps, tags, pushes and publication require an explicit request. Both a `v*` tag push and manual workflow dispatch can publish a release.

## Prepare locally

1. Follow [Build and test](../../../AGENTS.md#build-and-test) and [Verification](../../../AGENTS.md#verification). Check for a clean tree, a matching schema and a warning-free build before release.
2. Match the release version to `[workspace.package].version` in `Cargo.toml` and the workspace crates in `Cargo.lock`. Keep package, config and protocol versions independent.
3. Run `./scripts/build-release.sh` from the repository root for a host archive and SHA-256 file in `dist-release/`. Inspect the archive and check the extracted binary's `--version`.
4. For a local npm smoke test, run `node scripts/stage-npm.mjs --binary target/release/runtree --platform <platform>` with the matching `darwin-arm64`, `darwin-x64`, `linux-arm64` or `linux-x64` key. Inspect the staged wrapper and platform package in `dist-npm/`.

## Verify an authorized release

- Match the intended commit and `v<version>` tag. Manual dispatch takes `version` without `v` and an optional `npm_tag`. Check the intended npm channel, especially for prereleases.
- **GitHub:** verify archives and checksums for macOS and Linux musl on both ARM64 and x86_64. Confirm the rendered `runtree.rb` uses all four real checksums from the release.
- **Homebrew:** the workflow renders `packaging/homebrew/runtree.rb` and updates `Formula/runtree.rb` in `chandruscm/homebrew-tap` when `HOMEBREW_TAP_GITHUB_TOKEN` is configured.
- **npm:** `NPM_TOKEN` takes precedence; otherwise `NPM_PUBLISH_ENABLED=true` enables OIDC Trusted Publishing. Check `dist-npm/publish-order.txt`, platform packages, `@runtree/cli`, provenance and the final dist-tag. Report skipped channels separately.
