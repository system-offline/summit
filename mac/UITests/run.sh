#!/bin/sh
# Scripted-input UI tests for the Mac app (in-process; see Sources/Summit/UITest/).
#   mac/UITests/run.sh [flows] [--release] [--keep]
#   flows: all (default) or a comma list: library,playlists,perform,map,tree,tabs
# Makes a fresh copy of Summit's library database (~/summit/data/summit-core.db, read through SQLite's backup, never
# written) in $OUT/core and runs the app with SUMMIT_UITEST on it (invisible window, null audio output, no phone
# listener, analysis off), prints every check and exits non-zero on a failure. No server, no Python. Results:
# $OUT/report.json, screenshots per flow: $OUT/uitest-<flow>.png. The copy is deleted afterwards unless --keep.
set -e
cd "$(dirname "$0")/.."
FLOWS=all; CONF=debug; KEEP=
for a in "$@"; do
  case "$a" in --release) CONF=release ;; --keep) KEEP=1 ;; *) FLOWS=$a ;; esac
done
BUILD=${SUMMIT_BUILD_DIR:-.build}
OUT=${SUMMIT_UITEST_DIR:-${TMPDIR:-/tmp}/summit-uitest}
rm -rf "$OUT"; mkdir -p "$OUT/core"
sqlite3 "$HOME/summit/data/summit-core.db" ".backup '$OUT/core/summit-core.db'"
stop() { [ -n "$KEEP" ] || rm -rf "$OUT/core"; }
trap stop EXIT
if [ -z "$SUMMIT_UITEST_NOBUILD" ]; then
  scripts/build-engine.sh >/dev/null
  if [ "$CONF" = release ]; then swift build -c release --build-path "$BUILD" -q; else swift build --build-path "$BUILD" -q; fi
fi
set +e
# Analysis stays off in tests (it would read the whole music library); scanning is read-only.
env SUMMIT_CORE_DB="$OUT/core/summit-core.db" SUMMIT_LEGACY_DB="$OUT/core/no-legacy.db" SUMMIT_CORE_ANALYSIS=0 \
  SUMMIT_UITEST="$FLOWS" SUMMIT_UITEST_OUT="$OUT/report.json" SUMMIT_UITEST_SHOTS="$OUT" \
  SUMMIT_PERFORM_OUTPUT=null "$BUILD/$CONF/Summit" &
APP=$!
# Watchdog: a stuck run fails instead of hanging (SUMMIT_UITEST_TIMEOUT seconds, default 600).
( sleep "${SUMMIT_UITEST_TIMEOUT:-600}"; kill $APP 2>/dev/null && echo "UI tests: timed out" ) &
DOG=$!
wait $APP; rc=$?
kill $DOG 2>/dev/null; wait $DOG 2>/dev/null
echo "report: $OUT/report.json"
exit $rc
