#!/bin/bash
set -euo pipefail

CHECKER="$(cd "$(dirname "$0")" && pwd)/contract-check.sh"
TMP="$(mktemp -d "${TMPDIR:-/tmp}/contract-check-test.XXXXXX")"
trap 'rm -rf "$TMP"' EXIT

make_fixture() {
  local dir="$1"
  rm -rf "$dir"
  mkdir -p "$dir/docs/contracts" "$dir/docs/adr" \
    "$dir/mac/Sources/Summit/Perform/AppKit" \
    "$dir/perform/engine/src" \
    "$dir/perform/xdjaz/src"

  cat > "$dir/docs/adr/0002-test.md" <<'EOF'
# ADR-0002
EOF

  cat > "$dir/docs/contracts/hardware-controllers.md" <<'EOF'
# Hardware Controllers

## Scope
- `perform/engine/src/xdjaz_spec.rs`

## Inputs
- MIDI

## Outputs
- LEDs

## Threading
- Worker

## Latency Class
- `musical (<10 ms)`

## Invariants
- Unique LEDs.

## Fitness Test
- `scripts/contract-check.sh`
EOF

  cat > "$dir/mac/Sources/Summit/Perform/AppKit/PKControls.swift" <<'EOF'
final class PKKey {
    var onPress = true
}
EOF

  cat > "$dir/mac/Sources/Summit/Perform/WaveRenderer.swift" <<'EOF'
enum PerformColors {
    static let pads: [UInt32] = [0xE6487E, 0x32A6EA, 0x8ED628, 0x9E60EA, 0x32C458, 0xEB7C2A, 0x28C4C4, 0xE8C828]
}
EOF

  cat > "$dir/perform/engine/src/xdjaz_spec.rs" <<'EOF'
//! Doc comment mentioning PAD_ON = 0x7F must not fail.
pub const SUMMIT_HOT_CUE_RGB: [u32; 8] = [
    0xE6487E,
    0x32A6EA,
    0x8ED628,
    0x9E60EA,
    0x32C458,
    0xEB7C2A,
    0x28C4C4,
    0xE8C828,
];
EOF

  cat > "$dir/perform/xdjaz/src/sim.rs" <<'EOF'
pub fn ok() {}
EOF
}

expect_pass() {
  local label="$1"
  shift
  if ! bash "$CHECKER" "$@" > "$TMP/out.log" 2>&1; then
    echo "FAIL ($label): expected pass, got failure:" >&2
    cat "$TMP/out.log" >&2
    exit 1
  fi
  echo "PASS: $label"
}

expect_fail() {
  local label="$1"
  local needle="$2"
  shift 2
  if bash "$CHECKER" "$@" > "$TMP/out.log" 2>&1; then
    echo "FAIL ($label): expected failure containing '$needle', got pass" >&2
    cat "$TMP/out.log" >&2
    exit 1
  fi
  if ! grep -Fq "$needle" "$TMP/out.log"; then
    echo "FAIL ($label): failure output missing '$needle':" >&2
    cat "$TMP/out.log" >&2
    exit 1
  fi
  echo "PASS: $label"
}

# Case 1: clean fixture (including //! doc comment mentioning PAD_ON = 0x7F) passes.
F1="$TMP/f1"
make_fixture "$F1"
expect_pass "clean fixture and doc comment tolerance" --root "$F1"

# Case 2: mutated hex literal fails.
F2="$TMP/f2"
make_fixture "$F2"
sed -i.bak 's/0xE6487E/0x111111/' "$F2/mac/Sources/Summit/Perform/WaveRenderer.swift"
expect_fail "mutated hot cue hex fails" "hot cue palette drift" --root "$F2"

# Case 3: empty/missing PerformColors.pads AND SUMMIT_HOT_CUE_RGB fails closed.
F3="$TMP/f3"
make_fixture "$F3"
cat > "$F3/mac/Sources/Summit/Perform/WaveRenderer.swift" <<'EOF'
enum PerformColors {}
EOF
cat > "$F3/perform/engine/src/xdjaz_spec.rs" <<'EOF'
pub const OTHER: u8 = 1;
EOF
expect_fail "empty/missing palette arrays fail closed" "hot cue palette drift" --root "$F3"

# Case 4: real PAD_ON = 0x7F in code fails even after comment stripping.
F4="$TMP/f4"
make_fixture "$F4"
echo 'const PAD_ON: u8 = 0x7F;' >> "$F4/perform/engine/src/xdjaz_spec.rs"
expect_fail "uncommented PAD_ON = 0x7F fails" "banned hardcoded 'PAD_ON = 0x7F'" --root "$F4"

# Case 5: --diff enforces code-to-contract coupling unless the contract doc is updated.
F5="$TMP/f5"
make_fixture "$F5"
git -C "$F5" init -q
git -C "$F5" config user.email "test@example.com"
git -C "$F5" config user.name "Test"
git -C "$F5" add .
git -C "$F5" commit -q -m "initial"

echo '// touch' >> "$F5/perform/engine/src/xdjaz_spec.rs"
git -C "$F5" add perform/engine/src/xdjaz_spec.rs
git -C "$F5" commit -q -m "change scoped file without contract doc"
expect_fail "diff without contract doc update fails" "without updating docs/contracts/hardware-controllers.md" --root "$F5" --diff HEAD~1

echo '- Touch note.' >> "$F5/docs/contracts/hardware-controllers.md"
git -C "$F5" add docs/contracts/hardware-controllers.md
git -C "$F5" commit -q -m "update contract doc"
expect_pass "diff with contract doc update passes" --root "$F5" --diff HEAD~2

# Case 6: [no-contract-change] on an earlier commit must NOT bypass coupling checks on a later commit.
F6="$TMP/f6"
make_fixture "$F6"
git -C "$F6" init -q
git -C "$F6" config user.email "test@example.com"
git -C "$F6" config user.name "Test"
git -C "$F6" add .
git -C "$F6" commit -q -m "initial"

echo '// repro only' >> "$F6/perform/engine/src/xdjaz_spec.rs"
git -C "$F6" add perform/engine/src/xdjaz_spec.rs
git -C "$F6" commit -q -m "test: repro [no-contract-change]"
echo '// prod change' >> "$F6/perform/engine/src/xdjaz_spec.rs"
git -C "$F6" add perform/engine/src/xdjaz_spec.rs
git -C "$F6" commit -q -m "fix: prod change without contract doc"
expect_fail "earlier [no-contract-change] does not skip later commit" "without updating docs/contracts/hardware-controllers.md" --root "$F6" --diff HEAD~2

echo "contract-check-test: ok (6/6)"
