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
# SUMMIT_ENGINE_PROFILE: "fasttest" (default: dev/tests, no LTO, seconds) or "release" (bundle.sh: what ships).
profile="${SUMMIT_ENGINE_PROFILE:-fasttest}"
cargo build --profile "$profile" -p perform_ffi --features core --target aarch64-apple-darwin
mkdir -p "$here/Engine/lib"
src="$perform/target/aarch64-apple-darwin/$profile/libperform_ffi.a"
dst="$here/Engine/lib/libperform_ffi.a"
if ! cmp -s "$src" "$dst"; then
    cp "$src" "$dst"
fi
echo "engine: $dst ($(du -h "$dst" | cut -f1))"
# [r31] SwiftPM doesn't rebuild Swift code when the engine's C header changes: old objects then read the new structs at
# the old offsets (NaN knobs, segfaults). A changed header clears this checkout's compiled Swift, once.
now="$(shasum -a 256 "$here/Sources/CPerformEngine/include/"*.h | shasum -a 256 | cut -d' ' -f1)"
stamp="$here/Engine/lib/.header-sum"
if [ "$(cat "$stamp" 2>/dev/null || true)" != "$now" ]; then
    for d in "$here"/.build*/arm64-apple-macosx/debug "$here"/.build*/arm64-apple-macosx/release; do
        [ -d "$d" ] || continue
        echo "engine: the header changed, clearing $d"
        rm -rf "$d"
    done
    echo "$now" >"$stamp"
fi
# Stems agent: the native stems separator (perform/stems/native, built by perform/stems/build.rs and
# dlopen'd on first use) and the MLX runtime it links (perform/stems/tools/fetch-mlx.sh). bundle.sh
# puts these three in Contents/Frameworks; `swift build` runs find them at their build paths.
mlx="${SUMMIT_MLX_DIR:-$perform/target-mlx/mlx-0.32.5}/lib"
for f in "$perform/target/aarch64-apple-darwin/$profile/libsummit_htdemucs.dylib" "$mlx/libmlx.dylib" "$mlx/mlx.metallib"; do
    if [ -f "$f" ]; then
        cmp -s "$f" "$here/Engine/lib/$(basename "$f")" || cp "$f" "$here/Engine/lib/"
    else
        echo "engine: warning: $f missing (stems separation will be unavailable in the bundle)" >&2
    fi
done
