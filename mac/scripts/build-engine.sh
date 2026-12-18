#!/bin/bash
# Build the Rust Perform engine (perform/ffi) as a release static library for arm64 macOS and put it
# where SwiftPM links it: mac/Engine/lib/libperform_ffi.a. Run before `swift build` (bundle.sh calls
# it). Fast no-op when nothing changed.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
perform="$here/../perform"
export PATH="$HOME/.cargo/bin:$PATH"
export MACOSX_DEPLOYMENT_TARGET=14.0
cd "$perform"
# --features core: Summit's own library database (perform/core) + analyzers, the app's source of truth.
cargo build --release -p perform_ffi --features core --target aarch64-apple-darwin
mkdir -p "$here/Engine/lib"
src="$perform/target/aarch64-apple-darwin/release/libperform_ffi.a"
dst="$here/Engine/lib/libperform_ffi.a"
if ! cmp -s "$src" "$dst"; then
    cp "$src" "$dst"
fi
echo "engine: $dst ($(du -h "$dst" | cut -f1))"
