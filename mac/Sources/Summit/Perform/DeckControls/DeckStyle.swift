import SummitUI
import SwiftUI

// [deckstyle] Deck controls in the "Rail" style (chosen 2026-12-18 over Rings and Signal): related toggles fuse into
// one outlined rail like Summit's Segmented control; a lit segment gets a tinted fill and a glowing LED edge on top;
// PLAY and CUE are square keys with an inset LED ring that lights (and blinks, CDJ-style, while waiting).

/// What a deck button is, so the style can give it its own shape.
enum PerformDeckRole {
    /// A momentary or plain button (MEM arrows, EXIT, Prepare stems…).
    case plain
    /// An on/off feature (SYNC, KEY LOCK, SLIP, Q, MASTER, loop lengths…).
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
    /// [beatlab] A choice that works but is a poor one right now (the app's warning amber).
    static let caution = Color(hex: 0xFFC46B)
}

/// True inside a rail: a segment draws no outline of its own, only a leading divider.
private struct PerformDeckRailKey: EnvironmentKey { static let defaultValue = false }
extension EnvironmentValues {
    var performDeckRail: Bool {
        get { self[PerformDeckRailKey.self] }
        set { self[PerformDeckRailKey.self] = newValue }
    }
}

/// A group of related deck controls fused into one outlined rail (no card: it is a control, like Segmented).
/// `hero` groups (PLAY / CUE) stay separate keys.
struct PerformDeckGroup<Content: View>: View {
    var hero = false
    @ViewBuilder let content: Content

    var body: some View {
        if hero {
            HStack(spacing: 6) { content }
        } else {
            HStack(spacing: 0) { content }
                .environment(\.performDeckRail, true)
                .clipShape(RoundedRectangle(cornerRadius: Tokens.radius))
                .overlay(RoundedRectangle(cornerRadius: Tokens.radius).strokeBorder(PerformDeckInk.railBorder, lineWidth: 1))
                .fixedSize(horizontal: false, vertical: true)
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

/// Press feedback: a quick squash with a spring back.
extension View {
    func performPress(_ pressed: Bool, scale: CGFloat = 0.94) -> some View {
        scaleEffect(pressed ? scale : 1)
            .animation(pressed ? .easeOut(duration: 0.06) : .spring(response: 0.25, dampingFraction: 0.55), value: pressed)
    }
}

enum PerformDeckShowcase {
    /// Snapshot showcase (SUMMIT_DECK_STYLE_DEMO=1 with SUMMIT_PERFORM_DEMO=demo,paused): A playing and synced with
    /// key lock, quantize and a 4-beat loop; B paused off its cue (CUE and PLAY blink) with slip on.
    @MainActor static func run(_ model: PerformModel) async {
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
