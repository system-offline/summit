#!/bin/bash
# Fetch the prebuilt MLX runtime (libmlx.dylib + mlx.metallib + C++ headers) that the native stems
# separator (perform/stems/native) is compiled and linked against. Build time only; no Python.
#
# Source: Apple's official `mlx-metal` wheel on PyPI (MIT), pinned by version and SHA-256. A wheel is
# a zip, so curl + unzip is enough. We use the macOS 14 build (the app's deployment target).
#
# Why prebuilt: building MLX from source needs Apple's Metal compiler (`xcrun metal`, Xcode only),
# which the Command Line Tools don't have. The wheel ships the compiled kernels (mlx.metallib).
#
# Usage: fetch-mlx.sh [DEST]   (default: perform/target-mlx/mlx-$VERSION; gitignored)
# build.rs runs this automatically when the directory is missing.
set -euo pipefail
VERSION=0.32.5
WHEEL=mlx_metal-$VERSION-py3-none-macosx_14_0_arm64.whl
URL=https://files.pythonhosted.org/packages/82/9f/de0f97f5f59cef6335c5a22ce9f262da0f1743f70e7ab080286f5fb3bdee/$WHEEL
SHA256=c662c3543b9c5da2cbe121269cdf099d14447a48dac2d4d3e96965df3629c787
here="$(cd "$(dirname "$0")/../.." && pwd)"   # perform/
dest="${1:-$here/target-mlx/mlx-$VERSION}"
if [ -f "$dest/lib/libmlx.dylib" ] && [ -f "$dest/lib/mlx.metallib" ] && [ -f "$dest/include/mlx/mlx.h" ]; then
    echo "mlx: $dest (present)"
    exit 0
fi
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
echo "mlx: downloading $WHEEL"
curl -fsSL --retry 3 -o "$tmp/$WHEEL" "$URL"
got="$(shasum -a 256 "$tmp/$WHEEL" | cut -d' ' -f1)"
if [ "$got" != "$SHA256" ]; then
    echo "mlx: SHA-256 mismatch for $WHEEL: $got" >&2
    exit 1
fi
mkdir -p "$tmp/x"
unzip -q "$tmp/$WHEEL" 'mlx/include/*' 'mlx/lib/libmlx.dylib' 'mlx/lib/mlx.metallib' -d "$tmp/x"
mkdir -p "$(dirname "$dest")"
rm -rf "$dest.partial"
mkdir -p "$dest.partial"
mv "$tmp/x/mlx/include" "$tmp/x/mlx/lib" "$dest.partial/"
echo "$VERSION $SHA256 $URL" > "$dest.partial/SOURCE"
rm -rf "$dest"
mv "$dest.partial" "$dest"
echo "mlx: $dest"
