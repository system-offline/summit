#!/bin/sh
# The full UI fuzz (opt-in, ~20 min): every control on every screen at 1512×982 and 1512×945, every menu item,
# 8 seeded random walks of 120 steps. scripts/uiqa.sh runs a fixed fast subset of the same suite. See mac/TESTING.md.
# scripts/uifuzz.sh [--scratch-path .build-x] [--filter seededRandomWalks]
#   UIFUZZ_SCREENS=lighting,perform   only these screens        UIFUZZ_SEEDS=a11ce,7357   replay these walks (hex)
#   UIFUZZ_VERBOSE=1                  print every step
# Isolated like uiqa.sh: built first, then run with a fresh temp home (CFFIXED_USER_HOME) so the preferences the fuzzer
# flips (sidebar, help layer, panel widths) never reach another run's or the user's; SUMMIT_REAL_HOME points the
# read-only venue copy at the real home.
cd "$(dirname "$0")/.."
filter=UIFuzzTests
case " $* " in *" --filter "*) filter="" ;; esac
# swift build takes --scratch-path but not swift test's --filter: pass it the scratch path only.
build_args=""
prev=""
for a in "$@"; do
  [ "$prev" = "--scratch-path" ] && build_args="--scratch-path $a"
  prev=$a
done
swift build --build-tests $build_args || exit 1
home=$(mktemp -d "${TMPDIR:-/tmp}/summit-uifuzz-home.XXXXXX")
trap 'rm -rf "$home"' EXIT
env SUMMIT_UIQA=1 SUMMIT_UILINT=1 UIFUZZ_FULL=1 SUMMIT_REAL_HOME="$HOME" CFFIXED_USER_HOME="$home" \
  swift test --skip-build ${filter:+--filter $filter} "$@"
