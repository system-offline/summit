#!/bin/sh
# Headless screenshot of one screen: scripts/snap.sh <screen> <out.png> [--size 1440x900] [--wait 0.8] [--param x] [--scale 2] [--lang ja]
# Screens: map tagging tree search discover library playlists liked perform sync settings
# Server: SUMMIT_SERVER (default http://127.0.0.1:8766/; use your agent's test server, e.g. http://127.0.0.1:8820/).
# Build dir: SUMMIT_BUILD_DIR (default .build) so agents can build in parallel without waiting on each other's lock.
# SNAP_NOBUILD=1 skips the build.
set -e
cd "$(dirname "$0")/.."
[ $# -ge 2 ] || { sed -n 2,6p "$0"; exit 2; }
SCREEN=$1; OUT=$2; shift 2
case "$OUT" in /*) ;; *) OUT="$PWD/$OUT" ;; esac
BUILD=${SUMMIT_BUILD_DIR:-.build}
if [ -z "$SNAP_NOBUILD" ]; then
  scripts/build-engine.sh >/dev/null
  swift build --scratch-path "$BUILD" -q 2>&1 | grep -E "error|warning: unre" || true
fi
BIN="$BUILD/debug/Summit"
[ -x "$BIN" ] || { echo "no binary at $BIN (build failed?)"; exit 1; }
exec "$BIN" --snapshot "$SCREEN" --out "$OUT" "$@"
