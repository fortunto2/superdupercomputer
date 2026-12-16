#!/bin/sh
# Release builds of `j13` (J13.md). macOS arm64 here: deployment target 12.0, boost static from Homebrew,
# copied to ~/.cache/j13-dist/j13-macos-arm64.
set -eu
cd "$(dirname "$0")/.."
export MACOSX_DEPLOYMENT_TARGET=12.0
cargo build --release -F native --bin j13 -j "${JOBS:-2}"
out="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')/release/j13"
dist="${J13_DIST:-$HOME/.cache/j13-dist}"
mkdir -p "$dist"
cp "$out" "$dist/j13-macos-arm64"
strip -x "$dist/j13-macos-arm64" 2>/dev/null || true
codesign -f -s - "$dist/j13-macos-arm64"
otool -L "$dist/j13-macos-arm64"
ls -la "$dist/j13-macos-arm64"; shasum -a 256 "$dist/j13-macos-arm64"
"$dist/j13-macos-arm64" info
