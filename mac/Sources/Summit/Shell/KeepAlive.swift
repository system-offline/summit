import SwiftUI

/// [perfui] Screens kept alive across route switches: built once, then hidden (opacity 0, no hit testing, hidden from
/// accessibility, anchors off) instead of torn down, so coming back costs no rebuild and no full re-measure (Perform:
/// 409–884 ms per revisit before). A kept screen reads `@Environment(\.screenActive)` and must stop its own work while
/// false: display-link sinks (`PerformModel.setSink(_:suspended:)`), timers, keyboard shortcuts (a hidden button's
/// shortcut still fires: build shortcut buttons only while active), appear-time setup (run it on becoming active too).
enum KeepAlive {
    /// The screens ScreenHost keeps alive once visited. Add a screen here only after it honours `screenActive`.
    nonisolated(unsafe) static var screens: Set<Screen> = ProcessInfo.processInfo.environment["SUMMIT_NO_KEEPALIVE"] != nil ? [] : [.perform]
}

extension EnvironmentValues {
    /// [perfui] false while a kept-alive screen is hidden (KeepAlive). Every other view sees true.
    var screenActive: Bool {
        get { self[ScreenActiveKey.self] }
        set { self[ScreenActiveKey.self] = newValue }
    }
}

private struct ScreenActiveKey: EnvironmentKey { static let defaultValue = true }

/// The kept-alive screens visited so far (in visit order) plus the current one, stacked; only the current one shows.
struct KeepAliveStack<Content: View>: View {
    let current: Screen
    @ViewBuilder let content: (Screen) -> Content
    @State private var kept: [Screen] = []

    var body: some View {
        let shown = kept + (KeepAlive.screens.contains(current) && !kept.contains(current) ? [current] : [])
        ScreenStackLayout {
            ForEach(shown, id: \.self) { s in
                let on = s == current
                KeptScreen(screen: s) { content(s) }.equatable()
                    .opacity(on ? 1 : 0)
                    .allowsHitTesting(on)
                    .accessibilityElement(children: on ? .contain : .ignore)   // hidden: one empty element, no controls (accessibilityHidden(false) re-exposed hidden children)
                    .environment(\.screenActive, on)
                    .environment(\.uiAnchorsOff, !on)
                    .zIndex(on ? 1 : 0)
                    .layoutValue(key: ScreenShownKey.self, value: on)
            }
            if !KeepAlive.screens.contains(current) { content(current).zIndex(1) }
        }
        .onChange(of: current, initial: true) { _, s in
            if KeepAlive.screens.contains(s), !kept.contains(s) { kept.append(s) }
        }
    }
}

/// [perfui] A zero-size leaf that reports `screenActive` (on appear, on change, and `false` on disappear). Use it
/// instead of reading `screenActive` in a big view's body: an environment read there re-evaluates the whole view (and
/// re-measures its subtree) on every switch.
struct ScreenActiveHook: View {
    let onChange: (Bool) -> Void
    @Environment(\.screenActive) private var active
    var body: some View {
        Color.clear.frame(width: 0, height: 0)
            .onAppear { onChange(active) }
            .onDisappear { onChange(false) }
            .onChange(of: active) { _, on in onChange(on) }
    }
}

/// [perfui] Shows `content` only while the screen is active (keyboard shortcuts of a hidden kept-alive screen).
struct WhenScreenActive<Content: View>: View {
    @ViewBuilder let content: () -> Content
    @Environment(\.screenActive) private var active
    var body: some View { if active { content() } }
}

/// [perfui] Stacks the screens like a ZStack that fills the space offered, but a hidden kept-alive screen is always
/// laid out at the last real size. The window's hosting view probes the whole tree at degenerate sizes (0×0, w×0, 0×h)
/// for its min / max sizes on every update; a hidden Perform laid out at each probe was re-measured from scratch on
/// every route switch (~100-150 ms). The shown screen gets exactly what a ZStack would give it.
struct ScreenStackLayout: Layout {
    struct Cache { var last: CGSize? }
    func makeCache(subviews: Subviews) -> Cache { Cache() }
    func updateCache(_ cache: inout Cache, subviews: Subviews) {}   // keep the last real size across updates

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout Cache) -> CGSize {
        var size = CGSize.zero
        for v in subviews where v[ScreenShownKey.self] {
            let s = v.sizeThatFits(proposal)
            size = CGSize(width: max(size.width, s.width), height: max(size.height, s.height))
        }
        return size
    }

    /// No alignment guides from the screens: the shell's stacks would otherwise lay every screen out (hidden ones too)
    /// at each probe size just to read a guide nobody aligns to.
    func explicitAlignment(of guide: HorizontalAlignment, in bounds: CGRect, proposal: ProposedViewSize,
                           subviews: Subviews, cache: inout Cache) -> CGFloat? { nil }
    func explicitAlignment(of guide: VerticalAlignment, in bounds: CGRect, proposal: ProposedViewSize,
                           subviews: Subviews, cache: inout Cache) -> CGFloat? { nil }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout Cache) {
        if bounds.width >= 1, bounds.height >= 1 { cache.last = bounds.size }
        for v in subviews {
            if v[ScreenShownKey.self] {
                v.place(at: CGPoint(x: bounds.midX, y: bounds.midY), anchor: .center, proposal: ProposedViewSize(bounds.size))
            } else {
                v.place(at: bounds.origin, anchor: .topLeading, proposal: ProposedViewSize(cache.last ?? bounds.size))
            }
        }
    }
}

/// Whether a ScreenStackLayout child is the screen shown.
struct ScreenShownKey: LayoutValueKey { static let defaultValue = true }

/// [perfui] A kept screen, equal while it is the same screen: a route switch re-runs the stack's body, and without this
/// every kept screen's root view (PerformScreen) was rebuilt and re-evaluated (its whole deck tree) on every switch.
struct KeptScreen<Content: View>: View, Equatable {
    let screen: Screen
    @ViewBuilder let content: () -> Content
    nonisolated static func == (a: Self, b: Self) -> Bool { a.screen == b.screen }
    var body: some View { content() }
}
