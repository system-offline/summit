#!/bin/sh
# [int] Launch + ahead-of-time (Prewarm) gate on the RELEASE app, not the test process (first-use costs differ there).
#   scripts/launch-gate.sh [--scratch-path .build-x] [--runs 3]
# Runs the optimized Summit binary in snapshot mode (invisible window) on a scratch copy of the library database with
# SUMMIT_LAUNCH_LOG=1, and fails if: launch warm-ups > 250 ms, or any Prewarm idle step > 4 ms (the worst of the runs
# after the first, cold-disk one), or any recorded launch block (Prewarm.record / .timed) > 4 ms. The shown screen's
# first build is sliced (Prewarm.content records its show like any step). Prints launch → first window / first frame and every over-budget step.
set -e
cd "$(dirname "$0")/.."
scratch=.build; runs=3
while [ $# -gt 0 ]; do case "$1" in --scratch-path) scratch=$2; shift 2 ;; --runs) runs=$2; shift 2 ;; *) echo "unknown $1"; exit 2 ;; esac; done
bin="$scratch/arm64-apple-macosx/release/Summit"
[ -x "$bin" ] || { echo "launch-gate: no release binary at $bin (swift build -c release --scratch-path $scratch)"; exit 1; }
new=$(find Sources -name '*.swift' -newer "$bin" -print 2>/dev/null | head -1)
[ -z "$new" ] || { echo "launch-gate: $bin is older than $new: build first (swift build -c release)"; exit 1; }
tmp=$(mktemp -d "${TMPDIR:-/tmp}/summit-launch-gate.XXXXXX"); trap 'rm -rf "$tmp"' EXIT
db="${SUMMIT_CORE_DB_SOURCE:-$HOME/summit/data/summit-core.db}"
sqlite3 "$db" ".backup '$tmp/summit-core.db'"   # read-only backup of the real database; the app only sees the copy
fail=0
for i in $(seq 0 "$runs"); do
  SUMMIT_CORE_DB="$tmp/summit-core.db" SUMMIT_TIMING=1 SUMMIT_LAUNCH_LOG=1 perl -e 'alarm 60; exec @ARGV' \
    "$bin" --snapshot perform --out "$tmp/shot.png" --wait 7 > "$tmp/run.log" 2>&1 || true
  [ "$i" = 0 ] && continue   # cold disk cache
  grep -aE 'timing: launch|\[launch\] (warm|first)|\[prewarm\]' "$tmp/run.log"
  w=$(grep -aoE '\[launch\] warm-ups [0-9.]+' "$tmp/run.log" | awk '{ v = $3 + 0; if (v > m) m = v } END { print m + 0 }')
  s=$(grep -aoE 'worst [0-9.]+ ms, [0-9]+ over' "$tmp/run.log" | awk '{ v = $2 + 0; if (v > m) m = v } END { print m + 0 }')   # one line per drain: the worst
  [ -n "$w" ] && [ -n "$s" ] || { echo "launch-gate: run $i printed no launch / prewarm log"; fail=1; continue; }
  awk -v w="$w" 'BEGIN { exit !(w > 250) }' && { echo "launch-gate: FAIL launch warm-ups $w ms > 250"; fail=1; }
  awk -v s="$s" 'BEGIN { exit !(s > 4) }' && { echo "launch-gate: FAIL prewarm step $s ms > 4"; fail=1; }
  # [warmups] Launch work outside the queue (Prewarm.record / Prewarm.timed), also what lands after the queue drained.
  r=$(grep -aoE '\[prewarm\] recorded .* [0-9.]+ ms' "$tmp/run.log" | awk '{ v = $(NF-1) + 0; if (v > m) m = v } END { print m + 0 }')
  awk -v r="$r" 'BEGIN { exit !(r > 4) }' && { echo "launch-gate: FAIL recorded launch step $r ms > 4"; fail=1; }
done
[ $fail = 0 ] && echo "launch-gate: passed" || echo "launch-gate: FAILED"
exit $fail
