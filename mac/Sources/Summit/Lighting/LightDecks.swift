import PerformEngine
import SummitKit
import SummitUI
import SwiftUI

// Playback on the Lighting screen: the same decks as Perform (PerformModel.shared, one engine, one audio path), in a
// compact row (2 or 4 decks), plus a track browser (Perform's browser table with a playlist menu). Every moving part is
// Perform's own (PerformWaveLane, PerformLiveText) driven by the display link this screen hosts.

/// All decks side by side (2) or in a 2×2 grid (4), crossfader on the right. [aklight2] AppKit
/// (`LightDeckRowView`, LightDeckRowView.swift); this is its SwiftUI face for the SwiftUI composition (`LightScreen`).
struct LightDeckRow: NSViewRepresentable {
    var compact: Bool
    @Environment(AppModel.self) private var app
    @Environment(Router.self) private var router

    /// [fixlight] The crossfader column's fixed width (it used to follow its contents, so the decks resized when the
    /// "Audio off" line came and went).
    static func xfWidth(_ compact: Bool) -> CGFloat { LightDeckRowView.xfWidth(compact) }

    func makeNSView(context: Context) -> LightDeckRowView { LightDeckRowView(ctx: LightRegionContext(app: app, router: router)) }
    func updateNSView(_ v: LightDeckRowView, context: Context) {
        v.compact = compact
        v.setActive(context.environment.screenActive)
    }
}

/// Drives Perform's display link from the Lighting screen without stealing it: attaches only when nothing drives it
/// (e.g. Perform isn't on screen), detaches only what it attached, and re-attaches if another screen let go (Lighting
/// in a detached window while Perform closes in the main one).
struct LightDisplayLinkHost: NSViewRepresentable {
    func makeNSView(context: Context) -> HostView { HostView() }
    /// [fixedlayout] Lighting kept alive behind another screen: no 4 Hz claim timer, and the link let go.
    func updateNSView(_ v: HostView, context: Context) { v.setActive(context.environment.screenActive) }

    final class HostView: NSView {
        private var attached = false
        private var timer: Timer?
        private var active = true
        func setActive(_ on: Bool) {
            guard on != active else { return }
            active = on
            MainActor.assumeIsolated { reconcile() }
        }
        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            MainActor.assumeIsolated { reconcile() }
        }
        @MainActor private func reconcile() {
            timer?.invalidate(); timer = nil
            if window != nil && active {
                claimIfFree()
                let t = Timer(timeInterval: 0.25, repeats: true) { [weak self] _ in MainActor.assumeIsolated { self?.claimIfFree() } }
                t.tolerance = 0.05   // [swcpu] wake with the other pollers
                RunLoop.main.add(t, forMode: .common)
                timer = t
            } else if attached {
                attached = false
                // Only let go of the link if it's still ours (Perform may have taken it in its own window).
                if PerformModel.shared.drivingView === self { PerformModel.shared.detachDisplay() }
            }
        }
        @MainActor private func claimIfFree() {
            let m = PerformModel.shared
            guard window != nil, active, m.engine != nil,
                  window?.occlusionState.contains(.visible) == true || FrameDriver.useTimer else { return }
            guard !m.isDrivingVisibly || m.drivingView == nil else { return }
            m.attachDisplay(self)
            attached = true
        }
        override func hitTest(_ point: NSPoint) -> NSView? { nil }
    }
}
