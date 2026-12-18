import SummitUI
import SwiftUI

// [deckstyle] Deck control styles. Three candidate directions behind a temporary switch (SUMMIT_DECK_STYLE=a|b|c);
// unset = `.classic`, today's look, so merging this changes nothing until a direction is chosen.
//
//   a  Rings   CDJ / XDJ hardware: round lit rings for PLAY and CUE, capsule toggles with an LED dot, glossy pads.
//   b  Signal  Ableton / Bitwig flat: no outlines; every control is a label over a 2 px signal bar (the app's tab
//              underline), lit = the bar glows and spills light upward; groups split by hairlines.
//   c  Rail    rekordbox 7 / Traktor + Summit's Segmented: related toggles fused into outlined rails, a lit segment
//              gets an LED edge on top; PLAY / CUE are square keys with an inset LED ring.

enum PerformDeckStyle: String {
    case classic, a, b, c

    /// Read once per launch.
    static let current: PerformDeckStyle = {
        let v = (ProcessInfo.processInfo.environment["SUMMIT_DECK_STYLE"] ?? "").lowercased()
        return PerformDeckStyle(rawValue: v) ?? .classic
    }()
}

/// What a deck button is, so a style can give it its own shape.
enum PerformDeckRole {
    /// A momentary or plain button (MEM arrows, EXIT, Prepare stems…).
    case plain
    /// An on/off feature (SYNC, KEY LOCK, SLIP, Q, MASTER, loop lengths…): gets the style's lit language.
    case toggle
    /// The hero PLAY / PAUSE key.
    case play
}

/// Shared colours for the deck controls.
enum PerformDeckInk {
    static let cue = Color(hex: PerformColors.cue)
    /// Opaque equivalents of tube outlines (rails draw dividers under their border, so these must not stack).
    static let railBorder = Color(hex: 0x2E3D57)
    static let railDivider = Color(hex: 0x1A2640)
}

/// True inside a style-C rail: the segment draws no outline of its own, only a leading divider.
private struct PerformDeckRailKey: EnvironmentKey { static let defaultValue = false }
extension EnvironmentValues {
    var performDeckRail: Bool {
        get { self[PerformDeckRailKey.self] }
        set { self[PerformDeckRailKey.self] = newValue }
    }
}

/// A group of related deck controls. Each style groups without cards:
/// classic/a: spacing only; b: a vertical hairline before the group (unless `first`); c: an outlined rail.
struct PerformDeckGroup<Content: View>: View {
    var first = false
    /// Hero groups (PLAY / CUE) never fuse into a rail.
    var hero = false
    var spacing: CGFloat = 6
    @ViewBuilder let content: Content

    var body: some View {
        switch PerformDeckStyle.current {
        case .classic, .a:
            HStack(spacing: spacing) { content }
        case .b:
            HStack(spacing: hero ? 4 : 2) { content }
                .padding(.leading, first ? 0 : 7)
                .overlay(alignment: .leading) {
                    if !first { Rectangle().fill(Tokens.line).frame(width: 1, height: 14) }
                }
        case .c:
            if hero {
                HStack(spacing: 6) { content }
            } else {
                HStack(spacing: 0) { content }
                    .environment(\.performDeckRail, true)
                    .clipShape(RoundedRectangle(cornerRadius: Tokens.radius))
                    .overlay(RoundedRectangle(cornerRadius: Tokens.radius).strokeBorder(PerformDeckInk.railBorder, lineWidth: 1))
            }
        }
    }
}

/// Re-renders its content twice a second with a phase that every blinking control shares (wall clock), so all
/// blinking keys blink in unison, like a CDJ. Costs nothing when `active` is false.
struct PerformBlink<Content: View>: View {
    let active: Bool
    @ViewBuilder let content: (Bool) -> Content

    var body: some View {
        if active && !PerformModel.isSnapshot {
            TimelineView(.periodic(from: .now, by: 0.25)) { ctx in
                content(Int(ctx.date.timeIntervalSinceReferenceDate * 2) % 2 == 0)
            }
        } else {
            // Snapshots: the "on" half of the blink, so a still shows the state.
            content(true)
        }
    }
}

/// Press feedback shared by every style: a quick squash with a spring back.
extension View {
    func performPress(_ pressed: Bool, scale: CGFloat = 0.94) -> some View {
        scaleEffect(pressed ? scale : 1)
            .animation(pressed ? .easeOut(duration: 0.06) : .spring(response: 0.25, dampingFraction: 0.55), value: pressed)
    }
}

extension PerformDeckStyle {
    /// Snapshot showcase (SUMMIT_DECK_STYLE_DEMO=1 with SUMMIT_PERFORM_DEMO=demo,paused): A playing and synced as a
    /// follower with key lock, quantize and a 4-beat loop; B paused off its cue (CUE and PLAY blink) as tempo master
    /// with slip on; C / D (4-deck) loaded at their cue.
    @MainActor static func showcase(_ model: PerformModel) async {
        guard ProcessInfo.processInfo.environment["SUMMIT_DECK_STYLE_DEMO"] != nil else { return }
        model.send(.play(deck: 0))
        model.sync(0)
        try? await Task.sleep(for: .milliseconds(150))
        model.sync(1)
        try? await Task.sleep(for: .milliseconds(150))
        model.makeMaster(1)
        model.setKeylock(0, true)
        model.setQuantize(0, true)
        model.setSlip(1, true)
        model.setPFL(0, true)
        try? await Task.sleep(for: .milliseconds(150))
        model.loop(0, beats: 4)
    }
}
