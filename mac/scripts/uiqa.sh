#!/bin/sh
# UI QA: real screens hosted at exact full-screen sizes (layout, overlap, idle CPU, frame rate). See mac/TESTING.md.
# Runs on its own (not inside the plain `swift test`): it measures the app's main thread.
# scripts/uiqa.sh [--scratch-path .build-x] [--filter IdleBudgetTests]   (extra args go to swift test)
#
# Isolation: the tests run with their own preferences (CFFIXED_USER_HOME = a fresh temp home), so several
# runs at once (agents' worktrees, the release train) can't change each other's remembered panel widths,
# tabs and toggles mid-test. Built first with the normal environment (SwiftPM's caches stay where they are).
#
# [uilint] Two test processes: the UI QA suites, then the UI lint (UILintSelfTests, UILintMatrixTests, ≤ 3 min),
# which turns the app's accessibility tree on (main-thread work the idle budgets must not count).
# With --filter: one run, both enabled.
cd "$(dirname "$0")/.."
build=""; prev=""
for a in "$@"; do [ "$prev" = "--scratch-path" ] && build="--scratch-path $a"; prev="$a"; done
swift build --build-tests $build 2>&1 | grep -E "error:|warning: unre" ; true
iso=$(mktemp -d "${TMPDIR:-/tmp}/summit-uiqa-home.XXXXXX")
mkdir -p "$iso/Library/Preferences"
trap 'rm -rf "$iso"' EXIT
run() { env SUMMIT_UIQA=1 SUMMIT_REAL_HOME="$HOME" CFFIXED_USER_HOME="$iso" "$@"; }
case " $* " in
  *" --filter "*) run SUMMIT_UILINT=1 swift test --skip-build "$@"; exit $? ;;
esac
run swift test --skip-build --filter UIQA --skip UILint "$@" || exit 1
run SUMMIT_UILINT=1 swift test --skip-build --filter UILint "$@"
