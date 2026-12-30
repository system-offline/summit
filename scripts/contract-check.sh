#!/bin/bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
CONTRACTS_DIR="$ROOT/docs/contracts"
ADR_DIR="$ROOT/docs/adr"
ERRORS=0

fail() {
  echo "contract-check: $1" >&2
  ERRORS=$((ERRORS + 1))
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

# Static bans enforcing domain/codec/spec single sources of truth.
if grep -rnE 'position - .*cuePoint|cue_point.*0\.02' "$ROOT/mac/Sources/Summit/Perform" "$ROOT/perform/engine/src"/xdjaz*.rs 2>/dev/null; then
  fail "banned inline cue tolerance (use domain::is_at_cue / AT_CUE_TOL_S)"
fi

if grep -rnE 'p\[o \+' "$ROOT/perform/xdjaz/src/sim.rs" 2>/dev/null; then
  fail "banned raw byte indexing 'p[o +' in perform/xdjaz/src/sim.rs (use control_codec)"
fi

if grep -rnE 'PAD_ON.*0x7F' "$ROOT/perform/engine/src"/xdjaz*.rs 2>/dev/null; then
  fail "banned hardcoded 'PAD_ON = 0x7F' in perform/engine/src/xdjaz*.rs (use xdjaz_spec RGB constants)"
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

if [ "$ERRORS" -gt 0 ]; then
  echo "contract-check: failed with $ERRORS error(s)" >&2
  exit 1
fi

echo "contract-check: ok"
