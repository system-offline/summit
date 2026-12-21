import AppKit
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
        let _ = BodyProbe.hit(#fileID, #line)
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

/// The CDJ "waiting" blink at 2 Hz on the wall-clock phase, so every blinking key blinks in unison. [uifix] Blinked by
/// Core Animation (see `PerformBlinking`): the old per-key `TimelineView(.periodic(from: .now, …))` made the whole
/// window lay out every display frame while a loaded deck sat paused.
struct PerformBlink<Content: View>: View {
    let active: Bool
    @ViewBuilder let content: (Bool) -> Content

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        if active && !PerformModel.isSnapshot {
            PerformBlinking(content: content)
        } else {
            // Snapshots: the "on" half of the blink, so a still shows the state.
            content(true)
        }
    }
}

/// [uifix] A blink costs the app nothing: the "off" half is the SwiftUI view, the "on" half is drawn once into a
/// layer over it, and Core Animation (in the render server) switches that layer on and off at 2 Hz. No SwiftUI state
/// changes, so no view update and no window layout per blink. (A SwiftUI clock or TimelineView re-laid out the whole
/// window on every tick: 20-50 % of a core with two paused decks.)
private struct PerformBlinking<Content: View>: View {
    let content: (Bool) -> Content
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        content(false)
            .overlay { PerformBlinkLayer(on: AnyView(content(true))).allowsHitTesting(false) }
    }
}

private struct PerformBlinkLayer: NSViewRepresentable {
    let on: AnyView
    func makeNSView(context: Context) -> PerformBlinkView {
        let v = PerformBlinkView()
        v.set(AnyView(on.environment(\.self, context.environment)))
        return v
    }
    func updateNSView(_ v: PerformBlinkView, context: Context) {
        v.set(AnyView(on.environment(\.self, context.environment)))
    }
}

/// The "on" half of a blinking control, blinked by a Core Animation keyframe animation on the wall-clock half
/// second (so every blinker on screen, in any window, blinks together).
/// [livelayer] The "on" half is a picture in a plain layer (rendered once per change of the key with ImageRenderer),
/// not a live NSHostingView per key: each blinking key's hosting view was rebuilt (DynamicContainerInfo.updateItems)
/// whenever a deck value changed, up to ~65 ms on the Lighting screen's mini decks.
final class PerformBlinkView: NSView {
    /// Blinkers currently in a window (tests: nothing blinks while every deck plays).
    @MainActor static var live: Int { all.allObjects.filter { $0.window != nil }.count + PKBlinkLayer.live }   // [akdecks] + AppKit keys
    /// Of those, how many have their blink animation attached (tests).
    @MainActor static var blinking: Int {
        all.allObjects.filter { $0.window != nil && $0.layer?.animation(forKey: "blink") != nil }.count + PKBlinkLayer.blinking
    }
    @MainActor private static let all = NSHashTable<PerformBlinkView>.weakObjects()
    private var content: AnyView?
    private var renderedFor: (CGSize, CGFloat)?

    init() {
        super.init(frame: .zero)
        wantsLayer = true
        layerContentsRedrawPolicy = .never
        layer?.contentsGravity = .resize
        MainActor.assumeIsolated { _ = Self.all.add(self) }
    }
    required init?(coder: NSCoder) { fatalError() }

    override var isFlipped: Bool { true }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
    override var intrinsicContentSize: NSSize { NSSize(width: NSView.noIntrinsicMetric, height: NSView.noIntrinsicMetric) }

    /// New "on" content: re-rendered now if the view has a size (else at layout).
    @MainActor func set(_ v: AnyView) { content = v; renderedFor = nil; renderImage() }

    override func layout() { super.layout(); MainActor.assumeIsolated { renderImage() } }

    @MainActor private func renderImage() {
        guard let content, bounds.width > 0, bounds.height > 0 else { return }
        let scale = window?.backingScaleFactor ?? NSScreen.main?.backingScaleFactor ?? 2
        if let r = renderedFor, r.0 == bounds.size, r.1 == scale { return }
        renderedFor = (bounds.size, scale)
        let r = ImageRenderer(content: content.frame(width: bounds.width, height: bounds.height))
        r.scale = scale
        r.isOpaque = false
        CATransaction.begin(); CATransaction.setDisableActions(true)
        layer?.contents = r.cgImage
        CATransaction.commit()
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        guard let layer, window != nil else { return }
        MainActor.assumeIsolated { renderedFor = nil; renderImage() }
        let a = CAKeyframeAnimation(keyPath: "opacity")
        a.values = [1, 0]
        a.keyTimes = [0, 0.5, 1]
        a.calculationMode = .discrete
        a.duration = 1
        a.repeatCount = .infinity
        a.isRemovedOnCompletion = false
        a.beginTime = layer.convertTime(CACurrentMediaTime(), from: nil) - Date().timeIntervalSince1970.truncatingRemainder(dividingBy: 1)
        layer.add(a, forKey: "blink")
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
