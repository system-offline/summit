#!/bin/sh
# Scripted-input UI tests for the Mac app (in-process; see Sources/Summit/UITest/).
#   mac/UITests/run.sh [flows] [--release] [--keep]
#   flows: all (default) or a comma list: library,playlists,perform,map,tree,tabs
# Makes a fresh copy of ~/summit/data/summit.db, serves it on a private port (never the live 8766), runs the app
# with SUMMIT_UITEST against it (invisible window, null audio output), prints every check and exits non-zero on a
# failure. Results: $OUT/report.json, screenshots per flow: $OUT/uitest-<flow>.png. The copy is deleted afterwards
# unless --keep.
set -e
cd "$(dirname "$0")/.."
FLOWS=all; CONF=debug; KEEP=
for a in "$@"; do
  case "$a" in --release) CONF=release ;; --keep) KEEP=1 ;; *) FLOWS=$a ;; esac
done
PORT=${SUMMIT_UITEST_PORT:-8829}
[ "$PORT" = 8766 ] && { echo "refusing the live port 8766"; exit 2; }
BUILD=${SUMMIT_BUILD_DIR:-.build}
OUT=${SUMMIT_UITEST_DIR:-${TMPDIR:-/tmp}/summit-uitest}
rm -rf "$OUT"; mkdir -p "$OUT"
sqlite3 "$HOME/summit/data/summit.db" ".backup '$OUT/summit.db'"
cp UITests/serve.py "$OUT/serve.py"
# The project's venv as is (no `uv run` sync: never rebuild the user's environment just to test).
PY="$(cd .. && pwd)/.venv/bin/python"; [ -x "$PY" ] || PY="uv run --no-sync python"
(cd .. && nohup $PY "$OUT/serve.py" "$PORT" > "$OUT/server.log" 2>&1 &)
for i in $(seq 1 60); do curl -sf "http://127.0.0.1:$PORT/api/version" >/dev/null && break; sleep 0.5; done
stop() { pkill -f "$OUT/serve.py" 2>/dev/null || true; [ -n "$KEEP" ] || rm -f "$OUT/summit.db" "$OUT/summit.db-wal" "$OUT/summit.db-shm"; }
trap stop EXIT
if [ -z "$SUMMIT_UITEST_NOBUILD" ]; then
  scripts/build-engine.sh >/dev/null
  if [ "$CONF" = release ]; then swift build -c release --build-path "$BUILD" -q; else swift build --build-path "$BUILD" -q; fi
fi
set +e
SUMMIT_SERVER="http://127.0.0.1:$PORT/" SUMMIT_UITEST="$FLOWS" SUMMIT_UITEST_OUT="$OUT/report.json" SUMMIT_UITEST_SHOTS="$OUT" \
  SUMMIT_PERFORM_OUTPUT=null "$BUILD/$CONF/Summit" &
APP=$!
# Watchdog: a stuck run fails instead of hanging (SUMMIT_UITEST_TIMEOUT seconds, default 600).
( sleep "${SUMMIT_UITEST_TIMEOUT:-600}"; kill $APP 2>/dev/null && echo "UI tests: timed out" ) &
DOG=$!
wait $APP; rc=$?
kill $DOG 2>/dev/null; wait $DOG 2>/dev/null
echo "report: $OUT/report.json"
exit $rc
