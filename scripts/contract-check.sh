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
  # Strip full-line and trailing // comments (including /// and //!) while preserving line numbers.
  awk '{
    sub(/\/\/.*$/, "")
    print
  }' "$1"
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
