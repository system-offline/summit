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

/// The CDJ "waiting" blink: content gets `on` from one shared 2 Hz clock (wall-clock phase), so every blinking key
/// blinks in unison. [uifix] Only the small blinking view reads the clock, so a blink re-renders that view alone; the
/// clock's timer runs only while something blinks. (The old per-key `TimelineView(.periodic(from: .now, …))` made the
/// whole window lay out every display frame while a loaded deck sat paused.)
struct PerformBlink<Content: View>: View {
    let active: Bool
    @ViewBuilder let content: (Bool) -> Content

    var body: some View {
        if active && !PerformModel.isSnapshot {
            PerformBlinking(content: content)
        } else {
            // Snapshots: the "on" half of the blink, so a still shows the state.
            content(true)
        }
    }
}

private struct PerformBlinking<Content: View>: View {
    let content: (Bool) -> Content
    var body: some View {
        content(PerformBlinkClock.shared.on)
            .transaction { $0.animation = nil }   // a blink is a hard on/off, never an animation
            .onAppear { PerformBlinkClock.shared.retain() }
            .onDisappear { PerformBlinkClock.shared.release() }
    }
}

/// [uifix] One 2 Hz clock for every blinking control. Ticks only while at least one blinker is on screen.
@MainActor @Observable
final class PerformBlinkClock {
    static let shared = PerformBlinkClock()
    private(set) var on = true
    @ObservationIgnored private(set) var users = 0
    @ObservationIgnored private var timer: Timer?
    /// Ticks so far (tests: the clock stops when nothing blinks).
    @ObservationIgnored private(set) var ticks = 0

    var isRunning: Bool { timer != nil }

    func retain() {
        users += 1
        guard timer == nil else { return }
        on = Self.phase()
        // Fire on the half-second boundaries of the wall clock, so separate windows blink together.
        let now = Date().timeIntervalSinceReferenceDate
        let next = Date(timeIntervalSinceReferenceDate: (now * 2).rounded(.down) / 2 + 0.5)
        let t = Timer(fire: next, interval: 0.5, repeats: true) { _ in
            MainActor.assumeIsolated { PerformBlinkClock.shared.tick() }
        }
        t.tolerance = 0.02
        RunLoop.main.add(t, forMode: .common)
        timer = t
    }

    func release() {
        users = max(0, users - 1)
        guard users == 0 else { return }
        timer?.invalidate()
        timer = nil
    }

    private func tick() {
        ticks += 1
        let v = Self.phase()
        if v != on { on = v }
    }

    private static func phase() -> Bool { Int(Date().timeIntervalSinceReferenceDate * 2 + 0.01) % 2 == 0 }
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
