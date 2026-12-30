#!/bin/bash
# UI QA: real screens hosted at exact full-screen sizes (layout, overlap, idle CPU, frame rate). See mac/TESTING.md.
# Runs on its own (not inside the plain `swift test`): it measures the app's main thread.
#   scripts/uiqa.sh [--scratch-path .build-x] [--filter Suite|Other] [--skip Suite] [--optimized]
#
# --optimized (or SUMMIT_UIQA_OPT=1): build the app and the tests with the release configuration (-O, whole module)
# plus -enable-testing so @testable imports still work, as the timing gates must (perf gates run on the optimized
# build, not debug). Same scratch path: the release objects live next to the debug ones (.build-x/…/release).
#
# Build once, then run the suites in several test processes at once (shards), and the CPU / frame-rate suite
# (IdleBudgetTests) alone afterwards, so it measures an otherwise idle machine. With --filter / --skip: one process.
# SUMMIT_UIQA_SHARDS=1 runs everything in one process (the old way, lint included).
# [uilint] The UI lint (UILintSelfTests, UILintMatrixTests) turns accessibility on process-wide: it always runs in a
# shard of its own (SUMMIT_UILINT=1), never in the process that measures idle CPU.
#
# Isolation: each process gets a preferences domain of its own. UserDefaults ignore CFFIXED_USER_HOME (cfprefsd keeps
# the real ~/Library/Preferences), and every `swift test` on the machine shares the `swiftpm-testing-helper` domain,
# so agents' runs and the release train used to change each other's remembered sidebar / panel widths mid-test.
# The test helper is started through a uniquely named symlink: the domain is the process name. Removed afterwards.
cd "$(dirname "$0")/.." || exit 1
scratch=(); scratch_dir=".build"; sel=(); skips=(); extra=(); conf=()
[ "${SUMMIT_UIQA_OPT:-}" = 1 ] && conf=(-c release -Xswiftc -enable-testing)
while [ $# -gt 0 ]; do
  case "$1" in
    --scratch-path) scratch=(--scratch-path "$2"); scratch_dir="$2"; shift 2 ;;
    --scratch-path=*) scratch=(--scratch-path "${1#*=}"); scratch_dir="${1#*=}"; shift ;;
    --filter) sel+=("$1" "$2"); shift 2 ;;
    --skip) skips+=("$1" "$2"); shift 2 ;;   # applies to every shard (the release train skips known-flaky tests)
    --optimized) conf=(-c release -Xswiftc -enable-testing); shift ;;
    --app-path) export SUMMIT_UIQA_APP=1; shift ;;   # [sw-bugs] with --filter: as the app runs (see UIQAEnv.appPath)
    --parallel|--no-parallel) shift ;;   # each process runs its suites one at a time anyway (UIQA is .serialized)
    *) extra+=("$1"); shift ;;
  esac
done

mkdir -p "$scratch_dir"
blog="$scratch_dir/uiqa-build.log"
echo "uiqa: build log at $blog"
if ! swift build --build-tests "${conf[@]}" "${scratch[@]}" > "$blog" 2>&1; then
  grep -E "error:" "$blog" | head -40
  echo "uiqa: build failed (see $blog)" >&2; exit 1
fi
bin="$(swift build --show-bin-path "${conf[@]}" "${scratch[@]}")/SummitPackageTests.xctest/Contents/MacOS/SummitPackageTests"
helper="$(dirname "$(xcrun --find swift)")/../libexec/swift/pm/swiftpm-testing-helper"
[ -x "$bin" ] && [ -x "$helper" ] || { echo "uiqa: no test bundle ($bin) or testing helper ($helper)" >&2; exit 1; }

tmp=$(mktemp -d "${TMPDIR:-/tmp}/summit-uiqa.XXXXXX")
names=()
cleanup() {
  for n in "${names[@]}"; do defaults delete "$n" > /dev/null 2>&1; rm -f "$HOME/Library/Preferences/$n.plist"; done
  rm -rf "$tmp"
}
trap cleanup EXIT
trap 'kill $(jobs -p) 2> /dev/null; pkill -f "$tmp/summit-uiqa-" 2> /dev/null; exit 130' INT TERM
# Domains of runs that were killed before their cleanup.
for f in "$HOME"/Library/Preferences/summit-uiqa-*.plist; do
  [ -e "$f" ] || continue
  n=$(basename "$f" .plist); p=${n#summit-uiqa-}; p=${p%%-*}
  kill -0 "$p" 2> /dev/null || { defaults delete "$n" > /dev/null 2>&1; rm -f "$f"; }
done

# run_shard <name> <swift-testing args…>: one test process, own preferences domain, output in $tmp/<name>.log.
run_shard() {
  local name="summit-uiqa-$$-$1"; shift
  ln -s "$helper" "$tmp/$name"
  env ${LINT:+SUMMIT_UILINT=1} ${APPPATH:+SUMMIT_UIQA_APP=1} SUMMIT_UIQA=1 SUMMIT_PERFORM_OUTPUT=null SUMMIT_PERFORM_VOLUME=0 SUMMIT_UIQA_PRIVATE_PREFS=1 SUMMIT_REAL_HOME="$HOME" \
    "$tmp/$name" --test-bundle-path "$bin" "$@" "${skips[@]}" "${extra[@]}" "$bin" --testing-library swift-testing > "$tmp/${name#summit-uiqa-$$-}.log" 2>&1
  local rc=$? log="$tmp/${name#summit-uiqa-$$-}.log"
  # [int] A test process that exits early (a stray event quitting the app: exit 0 mid-run) must not read as passed:
  # require swift-testing's final summary and a result for every test that started.
  local started finished
  started=$(grep -acE '^. Test .* started\.' "$log"); finished=$(grep -acE '^. Test .* (passed|failed|skipped)' "$log")
  # [int] A test process that started the audio hardware fails the run (a device start / stop pops on the speakers).
  if grep -aqE 'uiqa: (audio hardware used: yes|AUDIO HARDWARE STARTED)' "$log"; then
    echo "uiqa: a test process started the audio hardware (see \"audio hardware\" in the log)" | tee -a "$log" >&2
    rc=1
  fi
  if ! grep -aqE 'Test run with [0-9]+ tests? (passed|failed)' "$log"; then
    echo "uiqa: the test process ended (status $rc) before the run's final summary: $started tests started, $finished finished" | tee -a "$log" >&2
    return 1
  fi
  if [ "$finished" -lt "$started" ]; then
    echo "uiqa: $started tests started but only $finished finished" | tee -a "$log" >&2
    return 1
  fi
  return $rc
}

t0=$(date +%s)
status=0
if [ ${#sel[@]} -gt 0 ] || [ "${SUMMIT_UIQA_SHARDS:-}" = 1 ]; then
  [ ${#sel[@]} -gt 0 ] || sel=(--filter UIQA)
  case " ${sel[*]} " in *" --filter "*) ;; *) sel=(--filter UIQA "${sel[@]}") ;; esac
  names+=("summit-uiqa-$$-all")
  LINT=1 run_shard all "${sel[@]}" || status=1
  cat "$tmp/all.log"
else
  # Shards, balanced by measured suite time (single process, Dec 2026: Downloads 128 s, LibraryShell 109, Idle 107,
  # Lighting* 115, FullScreen 70, Perform 58, Stress 51, Tags 45). Suites not named here (new ones) run in "rest".
  shardA='LibraryShellLayoutTests|TagsUITests|TagsShots'
  shardB='LightingLayoutTests|LightingPanelTests|LightingListenBarTests|LightingShots|FullScreenLayoutTests'
  shardC='PerformLayoutTests|ScreenStressTests'
  # Timing / CPU budgets run alone after the shards, on an otherwise idle machine.
  alone='IdleBudgetTests|ResponsivenessTests|LightingBudgetTests|DeckSwitchTests|WaveFrameBudgetTests|ZeroLagProofTests|ListsZeroLagTests|FootprintTests'
  # Counts the whole process's instructions against a budget set for the optimized app (debug code takes ~1.9x): a
  # process of its own, in --optimized batches; the release train runs it optimized with the timing suites.
  work='FootprintWorkTests'; last=(idle)
  case " ${conf[*]:-} " in *" release "*) last+=(work) ;; *) echo "uiqa: $work left out (needs --optimized)" ;; esac
  lint='UILint|UIFuzz'   # both turn accessibility on process-wide
  # [sw-bugs] The suites where hidden screens, prewarmed views and late results meet, again as the app runs them:
  # idle builds on, rows off main, engine started in the background (UIQAEnv.appPath). Null audio like the rest.
  appSuites='ReleaseBugsTests|MemoryLevelsOffTests|ControllersAppKitTests|PerformAppKitTests|PerformLowerTests|PerformLayoutTests|KeptScreenLifecycleTests|VeiledFocusTests|SearchFieldTests|PlayerVsPerformTests|LightingPanelTests|ScreenStressTests'
  pids=(); shards=(a b c rest lint app)
  for s in "${shards[@]}"; do names+=("summit-uiqa-$$-$s"); done
  names+=("summit-uiqa-$$-idle" "summit-uiqa-$$-work")
  run_shard a --filter "($shardA)" & pids+=($!)
  run_shard b --filter "($shardB)" & pids+=($!)
  run_shard c --filter "($shardC)" & pids+=($!)
  run_shard rest --filter UIQA --skip "($shardA|$shardB|$shardC|$alone|$work|$lint|MemoryLevelsOffTests)" & pids+=($!)
  LINT=1 run_shard lint --filter "$lint" & pids+=($!)
  APPPATH=1 run_shard app --filter "($appSuites)" & pids+=($!)
  for i in "${!pids[@]}"; do wait "${pids[$i]}" || { status=1; failed+=" ${shards[$i]}"; }; done
  # The CPU / frame-rate budgets: alone, on a machine the other shards no longer load.
  run_shard idle --filter "($alone)" || { status=1; failed+=" idle"; }
  [ ${#last[@]} = 1 ] || run_shard work --filter "($work)" || { status=1; failed+=" work"; }
  for s in "${shards[@]}" "${last[@]}"; do echo "──── uiqa shard $s"; cat "$tmp/$s.log"; done
  echo "──── uiqa shards:"
  for s in "${shards[@]}" "${last[@]}"; do printf '  %-5s %s\n' "$s" "$(grep -aE 'Test run with' "$tmp/$s.log" | tail -1 | sed 's/\x1b\[[0-9;]*m//g')"; done
  [ -n "${failed:-}" ] && echo "  failed:$failed"
fi
echo "uiqa: $( [ $status = 0 ] && echo passed || echo FAILED ) in $(( $(date +%s) - t0 )) s (tests; build excluded)"
exit $status
