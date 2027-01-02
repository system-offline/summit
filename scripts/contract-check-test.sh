#!/bin/bash
set -euo pipefail

CHECKER="$(cd "$(dirname "$0")" && pwd)/contract-check.sh"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

make_fixture() {
  local root="$1"
  mkdir -p \
    "$root/docs/adr" \
    "$root/docs/contracts" \
    "$root/mac/Sources/Summit/Perform/AppKit" \
    "$root/mac/Sources/Summit/Lighting/Visualizer" \
    "$root/mac/Sources/Summit/Shell" \
    "$root/mac/Sources/Summit/Playlists" \
    "$root/mac/Sources/SummitCoreKit" \
    "$root/perform/engine/src" \
    "$root/perform/core/src" \
    "$root/perform/xdjaz/src"

  cat > "$root/docs/adr/0002-test.md" <<'EOF'
# ADR-0002: Test ADR
EOF

  cat > "$root/docs/contracts/hardware-controllers.md" <<'EOF'
# Hardware Controllers

## Scope
- `mac/Sources/Summit/Perform/AppKit/PKControls.swift`
- `mac/Sources/Summit/Perform/WaveRenderer.swift`
- `mac/Sources/Summit/Perform/PerformModel.swift`
- `mac/Sources/Summit/Lighting/Visualizer/VizStageView.swift`
- `mac/Sources/Summit/Shell/ShellWindows.swift`
- `mac/Sources/SummitCoreKit/CoreModel.swift`
- `mac/Sources/Summit/Playlists/`
- `perform/core/src/db.rs`

## Inputs
- Test

## Outputs
- Test

## Threading
- Test

## Latency Class
- `musical (<10 ms)`

## Invariants
- Test

## Fitness Test
- Test
EOF

  cat > "$root/mac/Sources/Summit/Perform/AppKit/PKControls.swift" <<'EOF'
struct PKKey {
    var onPress = true
    let timer = Timer(timeInterval: 0.1, repeats: false) { _ in } // ADR-0002
}
EOF

  cat > "$root/mac/Sources/Summit/Perform/WaveRenderer.swift" <<'EOF'
enum PerformColors {
    static let pads: Array = [
        0x111111, 0x222222, 0x333333, 0x444444,
        0x555555, 0x666666, 0x777777, 0x888888,
    ]
}
EOF

  cat > "$root/perform/engine/src/xdjaz_spec.rs" <<'EOF'
pub const SUMMIT_HOT_CUE_RGB: [u32; 8] = [
    0x111111, 0x222222, 0x333333, 0x444444,
    0x555555, 0x666666, 0x777777, 0x888888,
];
EOF

  cat > "$root/perform/engine/src/xdjaz_map.rs" <<'EOF'
pub fn handle_cc(d1: u8) -> u8 {
    match d1 {
        0x64 => { let reinit_decks = 1u8; reinit_decks }
        _ => 0,
    }
}
EOF

  cat > "$root/perform/engine/src/xdjaz.rs" <<'EOF'
pub fn poll() { let _ = take_reinit_decks(); }
EOF

  cat > "$root/perform/xdjaz/src/sim.rs" <<'EOF'
pub fn ok() {}
EOF

  cat > "$root/mac/Sources/Summit/Perform/PerformModel.swift" <<'EOF'
final class PerformModel {
    private func renderAll() {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        defer { CATransaction.commit() }
    }
}
EOF

  cat > "$root/mac/Sources/Summit/Lighting/Visualizer/VizStageView.swift" <<'EOF'
final class VizStageView {
    private func updateSize() {
        let px = MetalDrawableBudget.cappedSize(bounds: .zero, scale: 2)
        layer?.drawableSize = px
    }
}
EOF

  cat > "$root/mac/Sources/SummitCoreKit/CoreModel.swift" <<'EOF'
final class CoreModel {
    var backupInFlight = false
    public func backupIfDue(force: Bool = false) {
        if !force, backupInFlight { return }
        if !force, shouldDeferBackup?() == true { return }
        _ = try? backend.ok("db.backup", [:])
    }
}
EOF

  cat > "$root/mac/Sources/Summit/Shell/ShellWindows.swift" <<'EOF'
final class ShellWindows {
    func open() {
        enterBorderlessFullScreen(entry)
    }
}
EOF

  cat > "$root/mac/Sources/Summit/Playlists/PlaylistsView.swift" <<'EOF'
struct PlaylistsView {}
EOF

  cat > "$root/perform/core/src/db.rs" <<'EOF'
pub fn backup_to(c: &Conn) {
    let _h = c.get_interrupt_handle();
    let _ = rusqlite::backup::Backup::new(c, c);
}
pub fn cancel_backup() -> bool { false }
EOF
}

expect_pass() {
  local name="$1"
  shift
  if ! bash "$CHECKER" "$@" >/dev/null 2>&1; then
    echo "FAIL (expected pass): $name" >&2
    bash "$CHECKER" "$@" || true
    exit 1
  fi
  echo "PASS: $name"
}

expect_fail() {
  local name="$1"
  local want="$2"
  shift 2
  local out
  if out="$(bash "$CHECKER" "$@" 2>&1)"; then
    echo "FAIL (expected failure containing '$want'): $name" >&2
    exit 1
  fi
  if ! printf '%s\n' "$out" | grep -Fq "$want"; then
    echo "FAIL (wrong error for $name): wanted '$want', got:" >&2
    printf '%s\n' "$out" >&2
    exit 1
  fi
  echo "PASS: $name"
}

# Case 1: Clean fixture passes (including doc comments mentioning banned patterns).
c1="$TMP/c1"
make_fixture "$c1"
cat >> "$c1/perform/engine/src/xdjaz_spec.rs" <<'EOF'
// PAD_ON = 0x7F (historical doc comment)
// let cue = cue_point + 0.02
EOF
expect_pass "clean fixture and doc-comment tolerance" --root "$c1"

# Case 2: Mutated hot cue hex fails.
c2="$TMP/c2"
make_fixture "$c2"
sed -i '' 's/0x888888/0x999999/' "$c2/perform/engine/src/xdjaz_spec.rs"
expect_fail "palette hex mismatch" "hot cue palette drift" --root "$c2"

# Case 3: Empty/missing palettes fail closed.
c3="$TMP/c3"
make_fixture "$c3"
echo "pub const OTHER: u32 = 0;" > "$c3/perform/engine/src/xdjaz_spec.rs"
expect_fail "empty rust palette fails closed" "hot cue palette drift" --root "$c3"

# Case 4: Uncommented PAD_ON = 0x7F fails.
c4="$TMP/c4"
make_fixture "$c4"
echo "const PAD_ON: u8 = 0x7F;" >> "$c4/perform/engine/src/xdjaz_spec.rs"
expect_fail "uncommented PAD_ON = 0x7F" "banned hardcoded 'PAD_ON = 0x7F'" --root "$c4"

# Case 5: --diff enforces contract coupling.
c5="$TMP/c5"
make_fixture "$c5"
git -C "$c5" init -q
git -C "$c5" config user.email "test@example.com"
git -C "$c5" config user.name "Test"
git -C "$c5" add .
git -C "$c5" commit -q -m "base"
echo "// change" >> "$c5/mac/Sources/Summit/Perform/WaveRenderer.swift"
git -C "$c5" add mac/Sources/Summit/Perform/WaveRenderer.swift
git -C "$c5" commit -q -m "edit without contract update"
expect_fail "--diff catches uncontracted edit" "changed without updating docs/contracts/hardware-controllers.md" --root "$c5" --diff HEAD~1

# Case 6: Earlier [no-contract-change] commit does NOT bypass later commit.
c6="$TMP/c6"
make_fixture "$c6"
git -C "$c6" init -q
git -C "$c6" config user.email "test@example.com"
git -C "$c6" config user.name "Test"
git -C "$c6" add .
git -C "$c6" commit -q -m "base"
echo "// repro test" >> "$c6/mac/Sources/Summit/Perform/AppKit/PKControls.swift"
git -C "$c6" add mac/Sources/Summit/Perform/AppKit/PKControls.swift
git -C "$c6" commit -q -m "repro [no-contract-change]"
echo "// prod change" >> "$c6/mac/Sources/Summit/Perform/WaveRenderer.swift"
git -C "$c6" add mac/Sources/Summit/Perform/WaveRenderer.swift
git -C "$c6" commit -q -m "prod fix without contract update"
expect_fail "per-commit [no-contract-change] does not bypass subsequent commit" "WaveRenderer.swift changed without updating" --root "$c6" --diff HEAD~2

# Case 7: Missing trailing-slash directory scope fails closed.
c7="$TMP/c7"
make_fixture "$c7"
echo '- `mac/Sources/Summit/MissingDir/`' >> "$c7/docs/contracts/hardware-controllers.md"
# Insert under Scope section properly.
python3 -c '
p = "'"$c7"'/docs/contracts/hardware-controllers.md"
t = open(p).read().replace("- `mac/Sources/Summit/MissingDir/`\n", "")
t = t.replace("## Scope\n", "## Scope\n- `mac/Sources/Summit/MissingDir/`\n", 1)
open(p, "w").write(t)
'
expect_fail "missing directory scope fails closed" "missing scope directory" --root "$c7"

# Case 8: Glob syntax in Scope fails closed.
c8="$TMP/c8"
make_fixture "$c8"
python3 -c '
p = "'"$c8"'/docs/contracts/hardware-controllers.md"
t = open(p).read().replace("## Scope\n", "## Scope\n- `mac/Sources/Summit/Playlists/*.swift`\n", 1)
open(p, "w").write(t)
'
expect_fail "glob syntax in Scope fails closed" "unsupported glob syntax" --root "$c8"

# Case 9: Trailing-slash directory scope triggers --diff coupling!
c9="$TMP/c9"
make_fixture "$c9"
git -C "$c9" init -q
git -C "$c9" config user.email "test@example.com"
git -C "$c9" config user.name "Test"
git -C "$c9" add .
git -C "$c9" commit -q -m "base"
echo "// edit inside directory scope" >> "$c9/mac/Sources/Summit/Playlists/PlaylistsView.swift"
git -C "$c9" add mac/Sources/Summit/Playlists/PlaylistsView.swift
git -C "$c9" commit -q -m "edit playlist view without contract update"
expect_fail "directory-prefix scope catches --diff change" "mac/Sources/Summit/Playlists/ changed without updating" --root "$c9" --diff HEAD~1

# Case 10: ADR-0013 renderAll missing CATransaction.commit fails closed.
c10="$TMP/c10"
make_fixture "$c10"
echo "final class PerformModel { private func renderAll() {} }" > "$c10/mac/Sources/Summit/Perform/PerformModel.swift"
expect_fail "renderAll missing CATransaction" "must wrap sink renders" --root "$c10"

# Case 11: Block-commented CATransaction.begin()/commit() fails.
c11="$TMP/c11"
make_fixture "$c11"
cat > "$c11/mac/Sources/Summit/Perform/PerformModel.swift" <<'EOF'
final class PerformModel {
    private func renderAll() {
        /* CATransaction.begin() CATransaction.commit() */
    }
}
EOF
expect_fail "block-commented CATransaction fails" "must wrap sink renders" --root "$c11"

# Case 12: Repo-wide uncontracted OS-resource file fails.
c12="$TMP/c12"
make_fixture "$c12"
mkdir -p "$c12/mac/Sources/Summit/Rogue"
echo "final class RogueView { let l = CAMetalLayer() }" > "$c12/mac/Sources/Summit/Rogue/RogueView.swift"
expect_fail "uncontracted OS-resource file fails" "not covered by any docs/contracts" --root "$c12"

# Case 13: Repo-wide uncapped drawableSize fails.
c13="$TMP/c13"
make_fixture "$c13"
echo "final class BadViz { func s() { layer?.drawableSize = CGSize(width: 4000, height: 2000) } }" > "$c13/mac/Sources/Summit/Playlists/BadViz.swift"
expect_fail "uncapped drawableSize fails repo-wide" "without MetalDrawableBudget.cappedSize" --root "$c13"

# Case 14: Repo-wide banned CATransaction.flush() fails.
c14="$TMP/c14"
make_fixture "$c14"
echo "final class BadFlush { func f() { CATransaction.flush() } }" > "$c14/mac/Sources/Summit/Playlists/BadFlush.swift"
expect_fail "CATransaction.flush fails repo-wide" "banned CATransaction.flush()" --root "$c14"

# Case 15: Repo-wide banned toggleFullScreen / .fullScreenPrimary fails.
c15="$TMP/c15"
make_fixture "$c15"
echo "final class BadFS { func f() { w.toggleFullScreen(nil) } }" > "$c15/mac/Sources/Summit/Playlists/BadFS.swift"
expect_fail "toggleFullScreen outside allowlist fails" "banned toggleFullScreen" --root "$c15"

# Case 16: Repo-wide unwatched display link fails.
c16="$TMP/c16"
make_fixture "$c16"
echo "final class BadLink { func f() { _ = view.displayLink(target: self, selector: #selector(t)) } }" > "$c16/mac/Sources/Summit/Playlists/BadLink.swift"
expect_fail "unwatched display link fails" "without RuntimeWatchdog" --root "$c16"

# Case 17: Rust VACUUM INTO in db.rs is banned (ADR-0014: must use incremental Backup).
c17="$TMP/c17"
make_fixture "$c17"
cat > "$c17/perform/core/src/db.rs" <<'EOF'
pub fn backup_to(c: &Conn) {
    let _ = c.execute("VACUUM INTO ?1", []);
}
EOF
expect_fail "VACUUM INTO in db.rs fails" "instead of VACUUM INTO" --root "$c17"

# Case 18: BSD awk safety — large >256 KB Swift file after renderAll() passes with zero SIGPIPE (141).
c18="$TMP/c18"
make_fixture "$c18"
python3 -c '
p = "'"$c18"'/mac/Sources/Summit/Perform/PerformModel.swift"
pad = "".join(f"// filler line {i} padding padding padding padding padding padding padding\n" for i in range(4500))
with open(p, "a") as f:
    f.write(pad)
'
expect_pass "large >256KB file avoids BSD awk SIGPIPE" --root "$c18"

# Case 19: Nested Rust module (> maxdepth 3) running VACUUM INTO without interrupt handle fails.
c19="$TMP/c19"
make_fixture "$c19"
mkdir -p "$c19/perform/core/src/nested/deep"
cat > "$c19/perform/core/src/nested/deep/bad_backup.rs" <<'EOF'
pub fn bad(c: &Conn) { let _ = c.execute("VACUUM INTO ?1", []); }
EOF
expect_fail "nested Rust VACUUM INTO without interrupt handle fails" "bad_backup.rs is not covered" --root "$c19"

# Case 20: db.backup outside CoreModel.swift fails.
c20="$TMP/c20"
make_fixture "$c20"
echo 'func rogue() { _ = backend.ok("db.backup", [:]) }' > "$c20/mac/Sources/Summit/Playlists/RogueBackup.swift"
expect_fail "db.backup outside CoreModel.swift fails" "outside CoreModel.swift" --root "$c20"

# Case 21: ShellWindows.open() missing or using toggleFullScreen() fails.
c21="$TMP/c21"
make_fixture "$c21"
echo 'final class ShellWindows { func open() { w.toggleFullScreen(nil) } }' > "$c21/mac/Sources/Summit/Shell/ShellWindows.swift"
expect_fail "ShellWindows.open() using toggleFullScreen fails" "must not call toggleFullScreen" --root "$c21"

# Case 22: CoreModel.backupIfDue missing backupInFlight fails (ADR-0014).
c22="$TMP/c22"
make_fixture "$c22"
cat > "$c22/mac/Sources/SummitCoreKit/CoreModel.swift" <<'EOF'
final class CoreModel {
    public func backupIfDue(force: Bool = false) {
        if !force, shouldDeferBackup?() == true { return }
        _ = try? backend.ok("db.backup", [:])
    }
}
EOF
expect_fail "backupIfDue missing backupInFlight fails" "must check backupInFlight" --root "$c22"

# Case 23: RowStage missing isLiveHeld or maxHoldDuration fails (ADR-0014).
c23="$TMP/c23"
make_fixture "$c23"
mkdir -p "$c23/mac/Sources/SummitUI"
echo 'final class RowStage { func begin() {} }' > "$c23/mac/Sources/SummitUI/RowStage.swift"
expect_fail "RowStage missing isLiveHeld/maxHoldDuration fails" "must enforce isLiveHeld" --root "$c23"

# Case 24: MemoryPressureController missing makeMemoryPressureSource fails (ADR-0014).
c24="$TMP/c24"
make_fixture "$c24"
mkdir -p "$c24/mac/Sources/Summit/App"
echo 'final class MemoryPressureController { func attach() {} }' > "$c24/mac/Sources/Summit/App/MemoryPressureController.swift"
expect_fail "MemoryPressureController missing pressure source fails" "must register makeMemoryPressureSource" --root "$c24"

# Case 25: Unbounded inflight.wait() in VizRenderer.swift fails (ADR-0015).
c25="$TMP/c25"
make_fixture "$c25"
echo 'final class VizRenderer { func f() { inflight.wait() } }' > "$c25/mac/Sources/Summit/Lighting/Visualizer/VizRenderer.swift"
expect_fail "unbounded inflight.wait() in VizRenderer fails" "must use bounded inflight.wait(timeout:)" --root "$c25"

# Case 26: Direct old.blackout() in lighting system.rs fails (ADR-0015).
c26="$TMP/c26"
make_fixture "$c26"
mkdir -p "$c26/perform/lighting/src"
echo 'fn run() { old.blackout(&[]); }' > "$c26/perform/lighting/src/system.rs"
expect_fail "direct old.blackout() in lighting system.rs fails" "must offload old.blackout()" --root "$c26"

# Case 27: Unbounded out.reserve() in codec sym.rs fails (ADR-0015).
c27="$TMP/c27"
make_fixture "$c27"
mkdir -p "$c27/perform/codec/src"
echo 'fn f(out: &mut Vec<f32>) { out.reserve(100); }' > "$c27/perform/codec/src/sym.rs"
expect_fail "unbounded out.reserve() in sym.rs fails" "must use capped try_reserve()" --root "$c27"

# Case 28: Missing Bn 64 attach handling in xdjaz_map.rs fails closed.
c28="$TMP/c28"
make_fixture "$c28"
echo "pub fn handle_cc(_d1: u8) -> u8 { 0 }" > "$c28/perform/engine/src/xdjaz_map.rs"
expect_fail "missing Bn 64 in xdjaz_map.rs fails closed" "must handle CC 0x64" --root "$c28"

# Case 29: Missing take_reinit_decks in xdjaz.rs fails closed.
c29="$TMP/c29"
make_fixture "$c29"
echo "pub fn poll() {}" > "$c29/perform/engine/src/xdjaz.rs"
expect_fail "missing take_reinit_decks in xdjaz.rs fails closed" "must consume take_reinit_decks()" --root "$c29"

# Case 30: KeptScreensHost calling SummitVeilWalkSet(v, on) before unhide fails.
c30="$TMP/c30"
make_fixture "$c30"
cat > "$c30/mac/Sources/Summit/Shell/KeptScreensHost.swift" <<'EOF'
extension NSView {
    static func veiled(_ v: NSView, _ on: Bool) {
        SummitVeilWalkSet(v, on)
        v.layer?.isHidden = on
    }
}
EOF
expect_fail "KeptScreensHost calling SummitVeilWalkSet(v, on) fails" "must split unveil/veil" --root "$c30"

# Case 31: SummitObjC referencing shownLast fails.
c31="$TMP/c31"
make_fixture "$c31"
mkdir -p "$c31/mac/Sources/SummitObjC"
echo "static BOOL wholeInVeiled(NSView *v) { return v == shownLast; }" > "$c31/mac/Sources/SummitObjC/SummitObjC.m"
expect_fail "SummitObjC referencing shownLast fails" "must not reference shownLast" --root "$c31"

# Case 32: PKit.swift gating setFrameSize invalidation solely on keepsContents fails.
c32="$TMP/c32"
make_fixture "$c32"
cat > "$c32/mac/Sources/Summit/Perform/AppKit/PKit.swift" <<'EOF'
class PKView: NSView {
    override func setFrameSize(_ s: NSSize) {
        let changed = s != frame.size
        super.setFrameSize(s)
        if changed, keepsContents { needsDisplay = true }
    }
}
EOF
expect_fail "PKit setFrameSize gated solely on keepsContents fails" "must invalidate custom-drawn" --root "$c32"

# Case 33: KeptScreensHost calling SummitVeilWalkSet(v, false) before v.layer?.isHidden = false fails.
c33="$TMP/c33"
make_fixture "$c33"
cat > "$c33/mac/Sources/Summit/Shell/KeptScreensHost.swift" <<'EOF'
extension NSView {
    static func veiled(_ v: NSView, _ on: Bool) {
        if on {
            SummitVeilWalkSet(v, true)
            v.layer?.isHidden = true
        } else {
            SummitVeilWalkSet(v, false)
            v.layer?.isHidden = false
        }
    }
}
EOF
expect_fail "KeptScreensHost calling SummitVeilWalkSet(v, false) before unhide fails" "must unhide v.layer?.isHidden = false before" --root "$c33"

echo "contract-check-test: all 33 cases passed"
