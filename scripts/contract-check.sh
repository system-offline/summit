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

  latency_block="$(awk '
    /^## Latency Class$/ { in_sec=1; next }
    /^## / { in_sec=0 }
    in_sec { print }
  ' "$md")"

  if printf '%s\n' "$latency_block" | grep -qi "musical"; then
    scope_files="$(awk '
      /^## Scope$/ { in_sec=1; next }
      /^## / { in_sec=0 }
      in_sec && /^- `/ {
        line=$0
        sub(/^- `/, "", line)
        sub(/`.*$/, "", line)
        print line
      }
    ' "$md")"

    while IFS= read -r rel; do
      [ -z "$rel" ] && continue
      file="$ROOT/$rel"
      if [ ! -f "$file" ]; then
        fail "$base lists missing scope file: $rel"
        continue
      fi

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
    done <<< "$scope_files"
  fi
done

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

VIZ_STAGE="$ROOT/mac/Sources/Summit/Lighting/Visualizer/VizStageView.swift"
if [ -f "$VIZ_STAGE" ]; then
  UPDATE_SIZE="$(extract_swift_func "$VIZ_STAGE" 'func[[:space:]]+updateSize\(')"
  if [ -z "$UPDATE_SIZE" ] || grep -q '__UNCLOSED_FUNC__' <<< "$UPDATE_SIZE" || ! grep -q 'cappedDrawableSize(' <<< "$UPDATE_SIZE"; then
    fail "VizStageView.updateSize() must cap live Metal drawable pixels via cappedDrawableSize (ADR-0013)"
  fi
else
  fail "missing $VIZ_STAGE for ADR-0013 cappedDrawableSize check"
fi

CORE_MODEL="$ROOT/mac/Sources/SummitCoreKit/CoreModel.swift"
if [ -f "$CORE_MODEL" ]; then
  BACKUP_FN="$(extract_swift_func "$CORE_MODEL" 'func[[:space:]]+backupIfDue\(')"
  if [ -z "$BACKUP_FN" ] || grep -q '__UNCLOSED_FUNC__' <<< "$BACKUP_FN" || ! grep -q 'shouldDeferBackup' <<< "$BACKUP_FN"; then
    fail "CoreModel.backupIfDue() must check shouldDeferBackup before running VACUUM backup (ADR-0013)"
  fi
else
  fail "missing $CORE_MODEL for ADR-0013 backup deferral check"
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
      scope_files="$(awk '
        /^## Scope$/ { in_sec=1; next }
        /^## / { in_sec=0 }
        in_sec && /^- `/ {
          line=$0
          sub(/^- `/, "", line)
          sub(/`.*$/, "", line)
          print line
        }
      ' "$md")"
      while IFS= read -r rel; do
        [ -z "$rel" ] && continue
        if printf '%s\n' "$REQUIRE_CHECK" | grep -Fxq "$rel"; then
          fail "scoped file $rel changed without updating $doc_rel (add [no-contract-change] to that commit's message to override)"
        fi
      done <<< "$scope_files"
    done
  fi
fi

if [ "$ERRORS" -gt 0 ]; then
  echo "contract-check: failed with $ERRORS error(s)" >&2
  exit 1
fi

echo "contract-check: ok"
