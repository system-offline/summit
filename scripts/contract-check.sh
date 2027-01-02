#!/bin/bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
DIFF_REF=""
CHECK_STAGED=0

while [ $# -gt 0 ]; do
  case "$1" in
    --root)
      [ $# -ge 2 ] || { echo "contract-check: --root requires a directory" >&2; exit 2; }
      ROOT="$2"
      shift 2
      ;;
    --diff)
      [ $# -ge 2 ] || { echo "contract-check: --diff requires a git ref" >&2; exit 2; }
      DIFF_REF="$2"
      shift 2
      ;;
    --staged)
      CHECK_STAGED=1
      shift
      ;;
    *)
      echo "usage: contract-check.sh [--root <dir>] [--diff <git-ref> | --staged]" >&2
      exit 2
      ;;
  esac
done

CONTRACTS_DIR="$ROOT/docs/contracts"
ADR_DIR="$ROOT/docs/adr"
ERRORS=0

fail() {
  echo "contract-check: $1" >&2
  ERRORS=$((ERRORS + 1))
}

strip_code_comments() {
  # Strip // and /* ... */ comments while leaving string literals intact and preserving line numbers.
  awk '
    {
      out=""
      n=length($0)
      i=1
      while (i <= n) {
        c=substr($0, i, 1)
        nx=(i < n) ? substr($0, i + 1, 1) : ""
        if (in_block) {
          if (c == "*" && nx == "/") { in_block=0; i+=2; continue }
          i++; continue
        }
        if (in_str) {
          out=out c
          if (c == "\\" && i < n) { out=out nx; i+=2; continue }
          if (c == "\"") { in_str=0 }
          i++; continue
        }
        if (c == "\"") { in_str=1; out=out c; i++; continue }
        if (c == "/" && nx == "/") { break }
        if (c == "/" && nx == "*") { in_block=1; i+=2; continue }
        out=out c
        i++
      }
      print out
    }
  ' "$1"
}

parse_scope_entries() {
  awk '
    /^## Scope$/ { in_sec=1; next }
    /^## / { in_sec=0 }
    in_sec && /^- `/ {
      line=$0
      sub(/^- `/, "", line)
      sub(/`.*$/, "", line)
      print line
    }
  ' "$1"
}

# BSD-safe prefix check (drains stdin without early exit to avoid SIGPIPE under pipefail).
list_matches_scope() {
  local rel="$1"
  local list="$2"
  if [[ "$rel" == */ ]]; then
    PFX="$rel" awk 'BEGIN { pfx = ENVIRON["PFX"]; found = 0 } index($0, pfx) == 1 { found = 1 } END { exit !found }' <<< "$list"
  else
    NEEDLE="$rel" awk 'BEGIN { needle = ENVIRON["NEEDLE"]; found = 0 } $0 == needle { found = 1 } END { exit !found }' <<< "$list"
  fi
}

[ -d "$CONTRACTS_DIR" ] || { fail "missing $CONTRACTS_DIR"; exit 1; }
[ -d "$ADR_DIR" ] || { fail "missing $ADR_DIR"; exit 1; }

REQUIRED_HEADINGS=(
  "## Scope"
  "## Inputs"
  "## Outputs"
  "## Threading"
  "## Latency Class"
  "## Invariants"
  "## Fitness Test"
)

ALL_SCOPED_FILES=""
ALL_SCOPED_DIRS=""

for md in "$CONTRACTS_DIR"/*.md; do
  [ -e "$md" ] || continue
  base="$(basename "$md")"
  if [ "$base" = "README.md" ] || [ "$base" = "ROLLOUT_QUEUE.md" ]; then
    continue
  fi

  for heading in "${REQUIRED_HEADINGS[@]}"; do
    if ! grep -Fqx "$heading" "$md"; then
      fail "$base missing required heading: $heading"
    fi
  done

  scope_entries="$(parse_scope_entries "$md")"
  while IFS= read -r rel; do
    [ -z "$rel" ] && continue
    case "$rel" in
      *\**|*\?*|*\[*)
        fail "$base contains unsupported glob syntax in Scope: $rel"
        continue
        ;;
    esac
    if [[ "$rel" == */ ]]; then
      if [ ! -d "$ROOT/$rel" ]; then
        fail "$base lists missing scope directory: $rel"
      else
        ALL_SCOPED_DIRS="${ALL_SCOPED_DIRS}${rel}"$'\n'
      fi
    else
      if [ ! -f "$ROOT/$rel" ]; then
        fail "$base lists missing scope file: $rel"
      else
        ALL_SCOPED_FILES="${ALL_SCOPED_FILES}${rel}"$'\n'
      fi
    fi
  done <<< "$scope_entries"

  latency_block="$(awk '
    /^## Latency Class$/ { in_sec=1; next }
    /^## / { in_sec=0 }
    in_sec { print }
  ' "$md")"

  if printf '%s\n' "$latency_block" | grep -qi "musical"; then
    expanded_files=""
    while IFS= read -r rel; do
      [ -z "$rel" ] && continue
      if [[ "$rel" == */ ]]; then
        [ -d "$ROOT/$rel" ] || continue
        while IFS= read -r fpath; do
          [ -z "$fpath" ] && continue
          expanded_files="${expanded_files}${fpath#"$ROOT/"}"$'\n'
        done < <(find "$ROOT/$rel" -type f \( -name '*.swift' -o -name '*.rs' -o -name '*.m' \) | sort)
      else
        [ -f "$ROOT/$rel" ] && expanded_files="${expanded_files}${rel}"$'\n'
      fi
    done <<< "$scope_entries"

    while IFS= read -r rel; do
      [ -z "$rel" ] && continue
      file="$ROOT/$rel"
      [ -f "$file" ] || continue

      while IFS= read -r hit; do
        [ -z "$hit" ] && continue
        lineno="${hit%%:*}"
        text="${hit#*:}"
        case "$text" in
          [[:space:]]*//*) continue ;;
        esac
        if ! printf '%s' "$text" | grep -qE 'ADR-[0-9]{4}'; then
          fail "$rel:$lineno uses timer/delay without ADR-NNNN citation: $text"
          continue
        fi
        for adr_id in $(printf '%s' "$text" | grep -oE 'ADR-[0-9]{4}' | sort -u); do
          num="${adr_id#ADR-}"
          if ! ls "$ADR_DIR/${num}-"*.md >/dev/null 2>&1; then
            fail "$rel:$lineno references missing ADR file for $adr_id in $ADR_DIR"
          fi
        done
      done < <(grep -nE '\b(Timer\(|Timer\.scheduledTimer|Task\.sleep|asyncAfter|ShellRunLoop\.after)' "$file" || true)
    done <<< "$expanded_files"
  fi
done

is_contracted() {
  local rel="$1"
  if [ -n "$ALL_SCOPED_FILES" ] && list_matches_scope "$rel" "$ALL_SCOPED_FILES"; then
    return 0
  fi
  if [ -n "$ALL_SCOPED_DIRS" ]; then
    local dir
    while IFS= read -r dir; do
      [ -z "$dir" ] && continue
      case "$rel" in
        "$dir"*) return 0 ;;
      esac
    done <<< "$ALL_SCOPED_DIRS"
  fi
  return 1
}

PK_CONTROLS="$ROOT/mac/Sources/Summit/Perform/AppKit/PKControls.swift"
if [ -f "$PK_CONTROLS" ]; then
  if ! grep -qE '^[[:space:]]*var[[:space:]]+onPress[[:space:]]*=[[:space:]]*true\b' "$PK_CONTROLS"; then
    fail "PKControls.swift must default PKKey.onPress to true (ADR-0002)"
  fi
else
  fail "missing $PK_CONTROLS"
fi

# Static bans enforcing domain/codec/spec single sources of truth (comments stripped so docs never false-positive).
check_ban() {
  local pattern="$1"
  local msg="$2"
  shift 2
  local f
  for f in "$@"; do
    [ -f "$f" ] || continue
    local hits
    hits="$(strip_code_comments "$f" | grep -nE "$pattern" || true)"
    if [ -n "$hits" ]; then
      printf '%s\n' "$hits" | sed "s|^|$f:|" >&2
      fail "$msg"
    fi
  done
}

shopt -s nullglob
PERFORM_SWIFT=("$ROOT/mac/Sources/Summit/Perform"/*.swift "$ROOT/mac/Sources/Summit/Perform"/*/*.swift "$ROOT/mac/Sources/Summit/Perform"/*/*/*.swift)
XDJAZ_RS=("$ROOT/perform/engine/src"/xdjaz*.rs)
shopt -u nullglob

check_ban 'position - .*cuePoint|cue_point.*0\.02' \
  "banned inline cue tolerance (use domain::is_at_cue / AT_CUE_TOL_S)" \
  "${PERFORM_SWIFT[@]}" "${XDJAZ_RS[@]}"

check_ban 'p\[o \+' \
  "banned raw byte indexing 'p[o +' in perform/xdjaz/src/sim.rs (use control_codec)" \
  "$ROOT/perform/xdjaz/src/sim.rs"

check_ban 'PAD_ON.*0x7F' \
  "banned hardcoded 'PAD_ON = 0x7F' in perform/engine/src/xdjaz*.rs (use xdjaz_spec RGB constants)" \
  "${XDJAZ_RS[@]}"

# Ensure XDJ-AZ Bn 64 deck Software Control attach re-init stays wired across mapper and thread.
XDJAZ_MAP="$ROOT/perform/engine/src/xdjaz_map.rs"
XDJAZ_RS_MAIN="$ROOT/perform/engine/src/xdjaz.rs"
if [ -f "$XDJAZ_MAP" ] && [ -f "$XDJAZ_RS_MAIN" ]; then
  MAP_CLEAN="$(strip_code_comments "$XDJAZ_MAP")"
  MAIN_CLEAN="$(strip_code_comments "$XDJAZ_RS_MAIN")"
  if ! grep -q '0x64 =>' <<< "$MAP_CLEAN" || ! grep -q 'reinit_decks' <<< "$MAP_CLEAN"; then
    fail "perform/engine/src/xdjaz_map.rs must handle CC 0x64 deck Software Control attach via reinit_decks"
  fi
  if ! grep -q 'take_reinit_decks' <<< "$MAIN_CLEAN"; then
    fail "perform/engine/src/xdjaz.rs must consume take_reinit_decks() to resync deck displays and LEDs after Bn 64 attach"
  fi
else
  fail "missing $XDJAZ_MAP or $XDJAZ_RS_MAIN for XDJ-AZ Bn 64 attach resync check"
fi

# Verify Swift PerformColors.pads and Rust xdjaz_spec::SUMMIT_HOT_CUE_RGB match.
WAVE_RENDERER="$ROOT/mac/Sources/Summit/Perform/WaveRenderer.swift"
XDJAZ_SPEC="$ROOT/perform/engine/src/xdjaz_spec.rs"
if [ -f "$WAVE_RENDERER" ] && [ -f "$XDJAZ_SPEC" ]; then
  SWIFT_PADS="$(awk '/enum PerformColors/,/^}/' "$WAVE_RENDERER" | awk '/static let pads:/,/]/' | grep -oE '0x[0-9A-Fa-f]{6}' | tr 'a-f' 'A-F' | paste -sd, - || true)"
  RUST_PADS="$(awk '/pub const SUMMIT_HOT_CUE_RGB/,/];/' "$XDJAZ_SPEC" | grep -oE '0x[0-9A-Fa-f]{6}' | tr 'a-f' 'A-F' | paste -sd, - || true)"
  SWIFT_COUNT="$(awk -F, 'END { print (NF && $1 != "" ? NF : 0) }' <<< "$SWIFT_PADS")"
  RUST_COUNT="$(awk -F, 'END { print (NF && $1 != "" ? NF : 0) }' <<< "$RUST_PADS")"
  if [ "${SWIFT_COUNT:-0}" -ne 8 ] || [ "${RUST_COUNT:-0}" -ne 8 ] || [ "$SWIFT_PADS" != "$RUST_PADS" ]; then
    fail "hot cue palette drift between WaveRenderer.swift ($SWIFT_PADS) and xdjaz_spec.rs ($RUST_PADS)"
  fi
else
  fail "missing $WAVE_RENDERER or $XDJAZ_SPEC for hot cue palette sync check"
fi

# Extract a Swift function body starting at a regex signature line (brace-balanced, comments stripped).
# Drains full stdin without early exit so large files never trigger SIGPIPE under set -euo pipefail.
extract_swift_func() {
  local file="$1"
  local sig="$2"
  strip_code_comments "$file" | SIG="$sig" awk '
    BEGIN { sig = ENVIRON["SIG"]; found=0; in_fn=0; started=0; depth=0; closed=0; in_str=0 }
    !found && $0 ~ sig { found=1; in_fn=1 }
    in_fn {
      print
      line=$0
      n=length(line)
      i=1
      while (i <= n) {
        c=substr(line, i, 1)
        if (in_str) {
          if (c == "\\" && i < n) { i+=2; continue }
          if (c == "\"") { in_str=0 }
          i++; continue
        }
        if (c == "\"") { in_str=1; i++; continue }
        if (c == "{") { depth++; started=1 }
        else if (c == "}") { depth-- }
        i++
      }
      if (started && depth <= 0) { in_fn=0; closed=1 }
    }
    END { if (found && !closed) print "__UNCLOSED_FUNC__" }
  '
}

# ADR-0013 structural checks (fail closed if file or function is missing, empty, or unclosed).
PERFORM_MODEL="$ROOT/mac/Sources/Summit/Perform/PerformModel.swift"
if [ -f "$PERFORM_MODEL" ]; then
  RENDER_ALL="$(extract_swift_func "$PERFORM_MODEL" 'func[[:space:]]+renderAll\(')"
  if [ -z "$RENDER_ALL" ] || grep -q '__UNCLOSED_FUNC__' <<< "$RENDER_ALL" || ! grep -q 'CATransaction\.begin()' <<< "$RENDER_ALL" || ! grep -q 'CATransaction\.commit()' <<< "$RENDER_ALL"; then
    fail "PerformModel.renderAll() must wrap sink renders in CATransaction.begin()/commit() (ADR-0013)"
  fi
else
  fail "missing $PERFORM_MODEL for ADR-0013 renderAll check"
fi

CORE_MODEL="$ROOT/mac/Sources/SummitCoreKit/CoreModel.swift"
if [ -f "$CORE_MODEL" ]; then
  BACKUP_FN="$(extract_swift_func "$CORE_MODEL" 'func[[:space:]]+backupIfDue\(')"
  if [ -z "$BACKUP_FN" ] || grep -q '__UNCLOSED_FUNC__' <<< "$BACKUP_FN" || ! grep -q 'shouldDeferBackup' <<< "$BACKUP_FN"; then
    fail "CoreModel.backupIfDue() must check shouldDeferBackup before running backup (ADR-0013)"
  fi
  if [ -n "$BACKUP_FN" ] && ! grep -q 'backupInFlight' <<< "$BACKUP_FN"; then
    fail "CoreModel.backupIfDue() must check backupInFlight re-entry guard (ADR-0014)"
  fi
else
  fail "missing $CORE_MODEL for ADR-0013/0014 backup deferral check"
fi

ROW_STAGE="$ROOT/mac/Sources/SummitUI/RowStage.swift"
if [ -f "$ROW_STAGE" ]; then
  RS_STRIPPED="$(strip_code_comments "$ROW_STAGE")"
  if ! grep -q 'isLiveHeld' <<< "$RS_STRIPPED" || ! grep -q 'maxHoldDuration' <<< "$RS_STRIPPED"; then
    fail "RowStage.swift must enforce isLiveHeld and maxHoldDuration deadline (ADR-0014)"
  fi
fi

MEM_PRESSURE="$ROOT/mac/Sources/Summit/App/MemoryPressureController.swift"
if [ -f "$MEM_PRESSURE" ]; then
  MP_STRIPPED="$(strip_code_comments "$MEM_PRESSURE")"
  if ! grep -q 'makeMemoryPressureSource' <<< "$MP_STRIPPED"; then
    fail "MemoryPressureController.swift must register makeMemoryPressureSource (ADR-0014)"
  fi
fi

CORE_DB_RS="$ROOT/perform/core/src/db.rs"
if [ -f "$CORE_DB_RS" ]; then
  DB_STRIPPED="$(strip_code_comments "$CORE_DB_RS")"
  if grep -qE 'VACUUM[[:space:]]+INTO' <<< "$DB_STRIPPED"; then
    fail "perform/core/src/db.rs must use incremental rusqlite::backup::Backup instead of VACUUM INTO (ADR-0014)"
  fi
  if ! grep -q 'rusqlite::backup::Backup' <<< "$DB_STRIPPED" || ! grep -q 'cancel_backup' <<< "$DB_STRIPPED"; then
    fail "perform/core/src/db.rs must use rusqlite::backup::Backup with cancel_backup (ADR-0014)"
  fi
fi

SHELL_WINDOWS="$ROOT/mac/Sources/Summit/Shell/ShellWindows.swift"
if [ -f "$SHELL_WINDOWS" ]; then
  SW_OPEN="$(extract_swift_func "$SHELL_WINDOWS" 'func[[:space:]]+open\(')"
  if [ -z "$SW_OPEN" ] || grep -q '__UNCLOSED_FUNC__' <<< "$SW_OPEN"; then
    fail "ShellWindows.open() missing for ADR-0013 full-screen check"
  elif grep -qE 'toggleFullScreen[[:space:]]*\(' <<< "$SW_OPEN"; then
    fail "ShellWindows.open() must not call toggleFullScreen() on restore; use enterBorderlessFullScreen (ADR-0013)"
  elif ! grep -q 'enterBorderlessFullScreen(' <<< "$SW_OPEN"; then
    fail "ShellWindows.open() must restore detached visualizer full screen via enterBorderlessFullScreen (ADR-0013)"
  fi
else
  fail "missing $SHELL_WINDOWS for ADR-0013 full-screen check"
fi

# Repo-wide OS-resource ownership + allowlisted ADR-0013 hazard scans (comment-stripped).
PROD_FILES=()
if [ -d "$ROOT/mac/Sources" ]; then
  while IFS= read -r f; do
    [ -z "$f" ] && continue
    PROD_FILES+=("$f")
  done < <(find "$ROOT/mac/Sources" -type f \( -name '*.swift' -o -name '*.m' \) | sort)
fi
if [ -d "$ROOT/perform" ]; then
  while IFS= read -r f; do
    [ -z "$f" ] && continue
    PROD_FILES+=("$f")
  done < <(find "$ROOT/perform" -path '*/target/*' -prune -o -path '*/src/*.rs' -type f -print | sort)
fi

if [ "${#PROD_FILES[@]}" -gt 0 ]; then
  HAZARD_RE='CAMetalLayer|CAMetalDisplayLink|CADisplayLink|CATransaction\.flush|toggleFullScreen|fullScreenPrimary|method_exchangeImplementations|method_setImplementation|VACUUM[[:space:]]+INTO|\.drawableSize[[:space:]]*=|displayLink\(target:|"db\.backup"'
  for abs in "${PROD_FILES[@]}"; do
    rel="${abs#"$ROOT/"}"
    case "$rel" in
      */Tests/*|*/UITest/*|mac/Sources/Summit/App/Snapshot.swift) continue ;;
    esac
    # Fast raw pre-filter avoids spawning awk on unrelated files.
    if ! grep -qE "$HAZARD_RE" "$abs"; then
      continue
    fi
    stripped="$(strip_code_comments "$abs")"

    # Gap #2: any production file touching sensitive OS resources must belong to a contract scope.
    if grep -qE 'CAMetalLayer|CAMetalDisplayLink|CADisplayLink|CATransaction\.flush|toggleFullScreen|fullScreenPrimary|method_exchangeImplementations|method_setImplementation|VACUUM[[:space:]]+INTO' <<< "$stripped"; then
      if ! is_contracted "$rel"; then
        fail "OS-resource file $rel is not covered by any docs/contracts/*.md Scope (ADR-0013)"
      fi
    fi

    # Gap #3a: live Metal drawableSize assignments must route through a pixel-cap helper.
    if grep -qE '\.drawableSize[[:space:]]*=' <<< "$stripped"; then
      if ! grep -qE '(MetalDrawableBudget\.cappedSize|cappedDrawableSize)\(' <<< "$stripped"; then
        fail "$rel assigns .drawableSize without MetalDrawableBudget.cappedSize / cappedDrawableSize (ADR-0013)"
      fi
    fi

    # Gap #3b: ban toggleFullScreen( and .fullScreenPrimary outside explicit allowlist (delegating via ShellWindows.shared?.toggleFullScreen is allowed).
    fs_hits="$(grep -E 'toggleFullScreen[[:space:]]*\(|\.fullScreenPrimary\b' <<< "$stripped" | grep -vF 'ShellWindows.shared?.toggleFullScreen(' || true)"
    if [ -n "$fs_hits" ]; then
      case "$rel" in
        mac/Sources/Summit/App/AppDelegate.swift|\
        mac/Sources/Summit/App/MainMenu.swift|\
        mac/Sources/Summit/Shell/ShellWindows.swift) ;;
        *) fail "$rel uses banned toggleFullScreen( or .fullScreenPrimary outside windowing allowlist (ADR-0013)" ;;
      esac
    fi

    # Gap #3c: ban CATransaction.flush() in production UI outside Snapshot/UITest allowlist.
    if grep -qE 'CATransaction\.flush[[:space:]]*\(' <<< "$stripped"; then
      case "$rel" in
        mac/Sources/Summit/App/Snapshot.swift|\
        mac/Sources/Summit/UITest/UITestFlows.swift) ;;
        *) fail "$rel calls banned CATransaction.flush() in production UI (ADR-0013)" ;;
      esac
    fi

    # Gap #3d: every file creating a CAMetalDisplayLink or CADisplayLink must wire watchdog probes.
    if grep -qE 'CAMetalDisplayLink\(|displayLink\(target:' <<< "$stripped"; then
      if ! grep -qE 'RuntimeWatchdog|onLinkState|onHidden' <<< "$stripped"; then
        fail "$rel creates a display link without RuntimeWatchdog / onLinkState / onHidden probe (ADR-0013)"
      fi
    fi

    # Gap #3e: VACUUM INTO in Rust must wire get_interrupt_handle / cancel_backup.
    if [[ "$rel" == perform/*.rs ]] && grep -qE 'VACUUM[[:space:]]+INTO' <<< "$stripped"; then
      if ! grep -qE 'get_interrupt_handle|cancel_backup' <<< "$stripped"; then
        fail "$rel runs VACUUM INTO without get_interrupt_handle / cancel_backup cancellation (ADR-0013)"
      fi
    fi

    # Gap #3f: "db.backup" calls in Swift are allowed only in CoreModel.swift.
    if [[ "$rel" == mac/Sources/*.swift ]] && grep -qE '"db\.backup"' <<< "$stripped"; then
      case "$rel" in
        mac/Sources/SummitCoreKit/CoreModel.swift) ;;
        *) fail "$rel calls db.backup outside CoreModel.swift live-gated owner (ADR-0013)" ;;
      esac
    fi
  done
fi

# Wave 3 structural guards (ADR-0015).
VIZ_RENDERER="$ROOT/mac/Sources/Summit/Lighting/Visualizer/VizRenderer.swift"
if [ -f "$VIZ_RENDERER" ]; then
  VR_STRIPPED="$(strip_code_comments "$VIZ_RENDERER")"
  if grep -qE 'inflight\.wait\([[:space:]]*\)' <<< "$VR_STRIPPED"; then
    fail "VizRenderer.swift must use bounded inflight.wait(timeout:) instead of unbounded wait() (ADR-0015)"
  fi
fi

MAP_ENGINE="$ROOT/mac/Sources/Summit/Map/MapEngine.swift"
if [ -f "$MAP_ENGINE" ]; then
  ME_STRIPPED="$(strip_code_comments "$MAP_ENGINE")"
  if grep -qE 'inflight\.wait\([[:space:]]*\)' <<< "$ME_STRIPPED"; then
    fail "MapEngine.swift must use bounded inflight.wait(timeout:) instead of unbounded wait() (ADR-0015)"
  fi
fi

LIGHT_SYS="$ROOT/perform/lighting/src/system.rs"
if [ -f "$LIGHT_SYS" ]; then
  LS_STRIPPED="$(strip_code_comments "$LIGHT_SYS")"
  if grep -qE 'old\.blackout\(' <<< "$LS_STRIPPED"; then
    fail "perform/lighting/src/system.rs must offload old.blackout() to summit-dmx-reaper instead of calling it on RT thread (ADR-0015)"
  fi
fi

CODEC_SYM="$ROOT/perform/codec/src/sym.rs"
if [ -f "$CODEC_SYM" ]; then
  CS_STRIPPED="$(strip_code_comments "$CODEC_SYM")"
  if grep -qE 'out\.reserve\(' <<< "$CS_STRIPPED"; then
    fail "perform/codec/src/sym.rs must use capped try_reserve() instead of unbounded out.reserve() (ADR-0015)"
  fi
fi

CODEC_AT="$ROOT/perform/codec/src/at.rs"
if [ -f "$CODEC_AT" ]; then
  CA_STRIPPED="$(strip_code_comments "$CODEC_AT")"
  if grep -qE 'Vec::with_capacity\(\(total' <<< "$CA_STRIPPED"; then
    fail "perform/codec/src/at.rs must use capped try_reserve() instead of unbounded Vec::with_capacity(total) (ADR-0015)"
  fi
fi

# Veil & AppKit display-invalidation invariants (prevent invisible/missing buttons on reveal & resize).
KEPT_HOST="$ROOT/mac/Sources/Summit/Shell/KeptScreensHost.swift"
if [ -f "$KEPT_HOST" ]; then
  KH_STRIPPED="$(strip_code_comments "$KEPT_HOST")"
  if grep -qE 'SummitVeilWalkSet\(v,[[:space:]]*on\)' <<< "$KH_STRIPPED"; then
    fail "KeptScreensHost.swift must split unveil/veil in NSView.veiled so v.layer?.isHidden = false precedes SummitVeilWalkSet(v, false)"
  fi
  if grep -qE 'SummitVeilWalkSet\(v,[[:space:]]*false\)' <<< "$KH_STRIPPED"; then
    unhide_line="$(grep -nE 'v\.layer\?\.isHidden[[:space:]]*=[[:space:]]*false' <<< "$KH_STRIPPED" | head -n1 | cut -d: -f1 || true)"
    walk_false_line="$(grep -nE 'SummitVeilWalkSet\(v,[[:space:]]*false\)' <<< "$KH_STRIPPED" | head -n1 | cut -d: -f1 || true)"
    if [ -z "$unhide_line" ] || [ "$unhide_line" -gt "$walk_false_line" ]; then
      fail "KeptScreensHost.swift must unhide v.layer?.isHidden = false before calling SummitVeilWalkSet(v, false)"
    fi
  fi
fi

SUMMIT_OBJC="$ROOT/mac/Sources/SummitObjC/SummitObjC.m"
if [ -f "$SUMMIT_OBJC" ]; then
  SO_STRIPPED="$(strip_code_comments "$SUMMIT_OBJC")"
  if grep -qE '\bshownLast\b' <<< "$SO_STRIPPED"; then
    fail "SummitObjC.m must not reference shownLast in wholeInVeiled/veilVisibleRect (never suppress visibleRect changes on unveiled screens)"
  fi
fi

PKIT_SWIFT="$ROOT/mac/Sources/Summit/Perform/AppKit/PKit.swift"
if [ -f "$PKIT_SWIFT" ]; then
  PK_STRIPPED="$(strip_code_comments "$PKIT_SWIFT")"
  if grep -qE 'if[[:space:]]+changed,[[:space:]]*keepsContents[[:space:]]*\{[[:space:]]*needsDisplay[[:space:]]*=[[:space:]]*true' <<< "$PK_STRIPPED"; then
    fail "PKit.swift PKView.setFrameSize must invalidate custom-drawn .onSetNeedsDisplay views, not only keepsContents"
  fi
fi

# Optional code-to-contract coupling check (--diff <ref> or --staged).
if [ -n "$DIFF_REF" ] || [ "$CHECK_STAGED" -eq 1 ]; then
  REQUIRE_CHECK=""
  CHANGED=""
  if [ -n "$DIFF_REF" ]; then
    if ! CHANGED="$(git -C "$ROOT" diff --name-only "$DIFF_REF")"; then
      fail "invalid --diff ref: $DIFF_REF"
      CHANGED=""
    else
      # Evaluate [no-contract-change] per commit so an exempt repro commit never
      # silently bypasses coupling verification for subsequent production commits.
      while IFS= read -r sha; do
        [ -z "$sha" ] && continue
        if git -C "$ROOT" show -s --format=%B "$sha" 2>/dev/null | grep -Fq '[no-contract-change]'; then
          continue
        fi
        cfiles="$(git -C "$ROOT" diff-tree -m --first-parent --no-commit-id --name-only -r "$sha" 2>/dev/null || true)"
        if [ -n "$cfiles" ]; then
          REQUIRE_CHECK="${REQUIRE_CHECK}"$'\n'"${cfiles}"
        fi
      done <<EOF
$(git -C "$ROOT" rev-list --reverse "${DIFF_REF}..HEAD" 2>/dev/null || true)
EOF
      wt_files="$(git -C "$ROOT" diff --name-only HEAD 2>/dev/null || true)"
      if [ -n "$wt_files" ]; then
        REQUIRE_CHECK="${REQUIRE_CHECK}"$'\n'"${wt_files}"
      fi
      # Intersect with net CHANGED files so edits reverted in a later commit do not falsely fail.
      REQUIRE_CHECK="$(printf '%s\n' "$REQUIRE_CHECK" | awk 'NF && !seen[$0]++' | grep -Fxf <(printf '%s\n' "$CHANGED") 2>/dev/null || true)"
    fi
  else
    CHANGED="$(git -C "$ROOT" diff --cached --name-only || true)"
    REQUIRE_CHECK="$CHANGED"
  fi

  if [ -n "$REQUIRE_CHECK" ]; then
    for md in "$CONTRACTS_DIR"/*.md; do
      [ -e "$md" ] || continue
      base="$(basename "$md")"
      if [ "$base" = "README.md" ] || [ "$base" = "ROLLOUT_QUEUE.md" ]; then
        continue
      fi
      doc_rel="docs/contracts/$base"
      if printf '%s\n' "$CHANGED" | grep -Fxq "$doc_rel"; then
        continue
      fi
      scope_entries="$(parse_scope_entries "$md")"
      while IFS= read -r rel; do
        [ -z "$rel" ] && continue
        if list_matches_scope "$rel" "$REQUIRE_CHECK"; then
          fail "scoped file $rel changed without updating $doc_rel (add [no-contract-change] to that commit's message to override)"
        fi
      done <<< "$scope_entries"
    done
  fi
fi

if [ "$ERRORS" -gt 0 ]; then
  echo "contract-check: failed with $ERRORS error(s)" >&2
  exit 1
fi

echo "contract-check: ok"
