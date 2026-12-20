#!/bin/sh
# UI QA: real screens hosted at exact full-screen sizes (layout, overlap, idle CPU, frame rate). See mac/TESTING.md.
# Runs on its own (not inside the plain `swift test`): it measures the app's main thread.
# scripts/uiqa.sh [--scratch-path .build-x] [--filter IdleBudgetTests]   (extra args go to swift test)
cd "$(dirname "$0")/.."
filter=UIQA
case " $* " in *" --filter "*) filter="" ;; esac
exec env SUMMIT_UIQA=1 swift test ${filter:+--filter $filter} "$@"
