#!/usr/bin/env sh
set -eu

CARGO_VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)"
VERSION="${1:-$CARGO_VERSION}"
TARGET="${2:-$(rustc -vV | sed -n 's/host: //p')}"
OUT_DIR="dist-release"

if ! printf '%s' "$VERSION" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$'; then
  echo "Invalid semver version: $VERSION" >&2
  exit 1
fi

if [ "$VERSION" != "$CARGO_VERSION" ]; then
  echo "Version mismatch: release version '$VERSION' does not match Cargo.toml version '$CARGO_VERSION'" >&2
  exit 1
fi

mkdir -p "$OUT_DIR"
cargo build --release --locked --bin runtree --target "$TARGET"

STAGE="$OUT_DIR/stage-$TARGET"
rm -rf "$STAGE"
mkdir -p "$STAGE"
cp "target/$TARGET/release/runtree" "$STAGE/runtree"
chmod +x "$STAGE/runtree"
cp LICENSE-APACHE LICENSE-MIT "$STAGE/"

ARCHIVE="$OUT_DIR/runtree-v${VERSION}-${TARGET}.tar.gz"
tar -czf "$ARCHIVE" -C "$STAGE" runtree LICENSE-APACHE LICENSE-MIT

if command -v shasum >/dev/null 2>&1; then
  shasum -a 256 "$ARCHIVE" > "${ARCHIVE}.sha256"
elif command -v sha256sum >/dev/null 2>&1; then
  sha256sum "$ARCHIVE" > "${ARCHIVE}.sha256"
else
  echo "Neither shasum nor sha256sum found" >&2
  exit 1
fi

echo "Built $ARCHIVE"
cat "${ARCHIVE}.sha256"
