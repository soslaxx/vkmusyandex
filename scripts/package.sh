#!/bin/sh
set -eu
SPOTIYA_ROOT=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
cd "$SPOTIYA_ROOT"
binary=${1:-"${CARGO_TARGET_DIR:-target}/armv7-unknown-linux-gnueabihf/release/vkstation"}
[ -f "$binary" ] || { echo "Binary not found: $binary" >&2; exit 1; }
mkdir -p dist
stage=$(mktemp -d "$SPOTIYA_ROOT/dist/package.XXXXXX")
trap 'rm -rf "$stage"' EXIT HUP INT TERM
mkdir -p "$stage/vkstation/packaging" "$stage/vkstation/scripts" "$stage/vkstation/bin"
mkdir -p "$stage/vkstation/profiles"
cp profiles/*.json "$stage/vkstation/profiles/"
cp "$binary" "$stage/vkstation/vkstation"
cp README.md LICENSE "$stage/vkstation/"
cp packaging/* "$stage/vkstation/packaging/"
cp scripts/install.sh "$stage/vkstation/scripts/"
cp bin/vkstation "$stage/vkstation/bin/"
tar -czf dist/vkstation-armv7-linux-gnueabihf.tar.gz -C "$stage" vkstation
cp install.sh dist/install.sh
cd dist
sha256sum install.sh > INSTALL_SHA256SUMS
sha256sum vkstation-armv7-linux-gnueabihf.tar.gz > SHA256SUMS
