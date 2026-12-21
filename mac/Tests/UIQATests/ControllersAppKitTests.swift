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
        try await PerformLayoutTests.withDefaults {
            UIQAEnv.setUp()
            try await PerformLayoutTests.load(2)   // audio on: the map header, monitor and function table are shown
            ShellScreens.registerDefaults()
            CKViewController.stepMs = []; CKViewController.stepLog = []
            Prewarm.reset(); Prewarm.enabled = true
            defer { Prewarm.reset() }
            let a = AppModel(route: Route(.library), snapshot: true)
            a.library.apply(try UIQALibrary.payload())
            let h = UIHost(size: UIHost.fullScreen1512) { RootView().environment(a) }
            defer { h.close() }
            h.pump(4.0)   // the shell prebuilds AppKit screens from 2 s; Controllers then builds in idle steps
            let steps = CKViewController.stepMs
            print("[ckprebuild] steps \(CKViewController.stepLog)")
            #expect(steps.count >= 7, "Controllers wasn't prebuilt at idle")
            #if !DEBUG
            // Target 4 ms per step; the worst (first draw of the function table's head) measures 3.6-4.6 ms on a loaded
            // machine, so the gate is 5 ms (Prewarm.overruns lists anything over 4 ms in the app).
            #expect((steps.max() ?? 0) <= 5, "an idle build step over 5 ms: \(steps)")
            #endif
            let root = try #require(h.window.contentView.flatMap { Self.find($0, CKRootView.self) })
            #expect(root.isHiddenOrHasHiddenAncestor)

            CKViewController.showMs = []
            // Which layers get new contents (a draw) or are new on the first show: all of it should be done at idle.
            func layers() -> [ObjectIdentifier: (String, ObjectIdentifier?)] {
                var out: [ObjectIdentifier: (String, ObjectIdentifier?)] = [:]
                func walk(_ l: CALayer) {
                    var who = l.delegate.map { String(describing: type(of: $0)) } ?? String(describing: type(of: l))
                    if l.delegate == nil {   // a sublayer of a view's layer: name the view
                        var p = l.superlayer
                        while let q = p, q.delegate == nil { p = q.superlayer }
                        if let d = p?.delegate { who += "<" + String(describing: type(of: d)) + (( d as? NSView)?.superview.map { "<" + String(describing: type(of: $0)) } ?? "") }
                    }
                    out[ObjectIdentifier(l)] = (who, l.contents.map { ObjectIdentifier($0 as AnyObject) })
                    l.sublayers?.forEach(walk)
                }
                if let l = h.window.contentView?.superview?.layer ?? h.window.contentView?.layer { walk(l) }
                return out
            }
            let before = layers()
            let kept0 = PKKeptDraw.count
            BodyProbe.on = true; BodyProbe.reset()
            defer { BodyProbe.on = false }
            let t0 = CACurrentMediaTime()
            a.router.go(.controllers)
            var parts: [String] = []
            var t = CACurrentMediaTime()
            func lap(_ n: String) { let x = CACurrentMediaTime(); parts.append("\(n) \(String(format: "%.1f", (x - t) * 1000))"); t = x }
            var frames: [Double] = []
            var f0 = t0
            for _ in 0..<3 {
                RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.001)); lap("run")
                h.window.contentView?.layoutSubtreeIfNeeded(); lap("layout")
                h.window.displayIfNeeded(); lap("display")
                CATransaction.flush(); lap("flush")
                frames.append((CACurrentMediaTime() - f0) * 1000); f0 = CACurrentMediaTime()
            }
            let after = layers()
            var redrawn: [String: Int] = [:], added: [String: Int] = [:]
            for (k, v) in after {
                if let o = before[k] { if o.1 != v.1, v.1 != nil { redrawn[v.0, default: 0] += 1 } } else { added[v.0, default: 0] += 1 }
            }
            print("[ckshow] kept renders on show \(PKKeptDraw.count - kept0)")
            // Everything was drawn at idle: the show only unhides (no row / button drawn, no layer made).
            #expect(PKKeptDraw.count - kept0 == 0)
            print("[ckshow] redrawn \(redrawn.sorted { $0.value > $1.value }), new layers \(added.sorted { $0.value > $1.value })")
            // the worst main-thread turn (one frame's work) of the first show
            let ms = frames.max() ?? 0
            print("[ckshow] parts \(parts.joined(separator: ", ")); didShow \(CKViewController.showMs)")
            h.pump(0.5)
            let bodies = BodyProbe.counts.filter { $0.key.contains("Controllers") }
            print("[ckshow] first show, worst turn \(String(format: "%.2f", ms)) ms (turns \(frames.map { String(format: "%.1f", $0) })), controllers bodies \(bodies)")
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
}
