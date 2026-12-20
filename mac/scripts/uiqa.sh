#!/bin/sh
# UI QA: real screens hosted at exact full-screen sizes (layout, overlap, idle CPU, frame rate). See mac/TESTING.md.
# Runs on its own (not inside the plain `swift test`): it measures the app's main thread.
# scripts/uiqa.sh [--scratch-path .build-x] [--filter IdleBudgetTests]   (extra args go to swift test)
#
# Builds first, then runs the tests with --skip-build in a fresh home (CFFIXED_USER_HOME): the test runner's
# UserDefaults domain is otherwise shared by every worktree's run on the machine. SUMMIT_REAL_HOME = the real home,
# for read-only copies (the rig's venues).
#
# Two test processes: the UI QA suites, then the UI lint (UILintSelfTests + UILintMatrixTests) and the UI fuzzer
# (UIFuzzTests, fast subset; scripts/uifuzz.sh runs all of it), which turn the app's
# accessibility tree on (main-thread work the idle budgets must not count). With --filter: one run, both enabled.
cd "$(dirname "$0")/.."
build_args=""
prev=""
for a in "$@"; do
  [ "$prev" = "--scratch-path" ] && build_args="--scratch-path $a"
  prev="$a"
done
swift build --build-tests $build_args || exit 1
home=$(mktemp -d "${TMPDIR:-/tmp}/summit-uiqa-home.XXXXXX")
trap 'rm -rf "$home"' EXIT
run() { env CFFIXED_USER_HOME="$home" SUMMIT_REAL_HOME="$HOME" SUMMIT_UIQA=1 "$@"; }
case " $* " in
  *" --filter "*) run SUMMIT_UILINT=1 swift test --skip-build "$@"; exit $? ;;
esac
run swift test --skip-build --filter UIQA --skip UILint --skip UIFuzz "$@" || exit 1
run SUMMIT_UILINT=1 swift test --skip-build --filter UILint --filter UIFuzz "$@"
