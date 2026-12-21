import AppKit
import SwiftUI
import SummitUI
import Testing
@testable import Summit

/// [akdecks] Controllers in AppKit (`CKViewController`):
/// - built hidden at idle after launch, in steps that each stay under 4 ms (optimized builds), before the first visit;
/// - the first show after that runs no SwiftUI body in the screen and takes under a frame;
/// - anchors / accessibility kept; the rekordbox filter hides rows without a reload, well under a frame per keystroke.
extension UIQA {
@MainActor @Suite(.serialized) struct ControllersAppKitTests {
    static func find<T: NSView>(_ v: NSView, _ t: T.Type) -> T? {
        if let x = v as? T { return x }
        for s in v.subviews { if let x = find(s, t) { return x } }
        return nil
    }

    @Test func prebuiltThenShown() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            ShellScreens.registerDefaults()
            CKViewController.stepMs = []
            let a = AppModel(route: Route(.library), snapshot: true)
            a.library.apply(try UIQALibrary.payload())
            let h = UIHost(size: UIHost.fullScreen1512) { RootView().environment(a) }
            defer { h.close() }
            h.pump(4.0)   // the shell prebuilds AppKit screens from 2 s; Controllers then builds in idle steps
            let steps = CKViewController.stepMs
            print("[ckprebuild] steps \(steps.map { String(format: "%.2f", $0) })")
            #expect(steps.count >= 7, "Controllers wasn't prebuilt at idle")
            #if !DEBUG
            #expect((steps.max() ?? 0) <= 4, "an idle build step over 4 ms: \(steps)")
            #endif
            let root = try #require(h.window.contentView.flatMap { Self.find($0, CKRootView.self) })
            #expect(root.isHiddenOrHasHiddenAncestor)

            BodyProbe.on = true; BodyProbe.reset()
            defer { BodyProbe.on = false }
            let t0 = CACurrentMediaTime()
            a.router.go(.controllers)
            h.window.contentView?.layoutSubtreeIfNeeded()
            h.window.displayIfNeeded()
            let ms = (CACurrentMediaTime() - t0) * 1000
            h.pump(0.5)
            let bodies = BodyProbe.counts.filter { $0.key.contains("Controllers") }
            print("[ckshow] first show \(String(format: "%.2f", ms)) ms, controllers bodies \(bodies)")
            #expect(bodies.isEmpty)
            #if !DEBUG
            #expect(ms <= 16.7)
            #endif
            #expect(!root.isHiddenOrHasHiddenAncestor)
            for id in ["ctl.screen", "ctl.tabs"] { #expect(h.frame(id) != nil, "anchor \(id) missing") }

            // The filter: hide rows in place.
            let side = try #require(Self.find(root, CKSideView.self))
            let rows = { side.subviews.compactMap { $0 as? CKFileRow }.filter { !$0.isHidden }.count }
            let all = rows()
            let t1 = CACurrentMediaTime()
            side.filter.onTextChange("flx")
            let fms = (CACurrentMediaTime() - t1) * 1000
            h.pump(0.1)
            print("[ckfilter] rows \(all) → \(rows()) in \(String(format: "%.2f", fms)) ms")
            if all > 0 { #expect(rows() < all) }
            #expect(fms < 8)
            side.filter.onTextChange("")
            #expect(rows() == all)
            a.router.go(.library)
            h.pump(0.2)
        }
    }
}
}
