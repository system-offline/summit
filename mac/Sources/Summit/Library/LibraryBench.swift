import AppKit
import SummitKit
import SwiftUI

/// `SUMMIT_LIB_BENCH=1` (with --snapshot library/search/…): scrolls the biggest table on screen 400 steps, drawing
/// each step synchronously, then switches Library tabs, and prints per-frame timings. Measures CPU cost of a frame
/// (layout + draw), the part that causes hitches; compositing is on the GPU.
@MainActor
enum LibraryBench {
    static var enabled: Bool { ProcessInfo.processInfo.environment["SUMMIT_LIB_BENCH"] != nil }

    private static var ran = false
    static func run(router: Router) async {
        guard !ran else { return }
        ran = true
        try? await Task.sleep(for: .milliseconds(600))
        guard let win = NSApp.windows.first(where: { $0.contentView != nil }), let root = win.contentView else { return }
        func tables(_ v: NSView) -> [NSTableView] { (v as? NSTableView).map { [$0] } ?? v.subviews.flatMap(tables) }
        if let t = tables(root).max(by: { $0.numberOfRows < $1.numberOfRows }), let scroll = t.enclosingScrollView {
            var ms: [Double] = []
            let clip = scroll.contentView
            let maxY = max(0, t.bounds.height - clip.bounds.height)
            var y: CGFloat = 0
            for k in 0..<400 {
                y = k < 200 ? min(maxY, y + 60) : max(0, y - 60)   // ~2 rows per frame, down then up
                let t0 = CACurrentMediaTime()
                clip.scroll(to: NSPoint(x: 0, y: y))
                scroll.reflectScrolledClipView(clip)
                scroll.layoutSubtreeIfNeeded()
                scroll.display()
                ms.append((CACurrentMediaTime() - t0) * 1000)
            }
            report("scroll \(t.numberOfRows) rows", ms)
        }
        // Tab switches: route change → SwiftUI update → layout → draw, measured synchronously.
        var sw: [Double] = [], per: [String: [Double]] = [:]
        let steps: [(Screen, String?)] = [(.library, "artists"), (.library, "songs"), (.liked, nil)]
        for k in 0..<(ProcessInfo.processInfo.environment["SUMMIT_LIB_BENCH"] == "long" ? 90 : 12) {
            let (screen, param) = steps[k % steps.count]
            let t0 = CACurrentMediaTime()
            router.go(screen, param)
            await Task.yield()
            root.layoutSubtreeIfNeeded()
            root.display()
            let d = (CACurrentMediaTime() - t0) * 1000
            sw.append(d); per["→ \(param ?? screen.rawValue)", default: []].append(d)
        }
        report("tab switch", sw)
        var base: [Double] = []
        for _ in 0..<8 {
            let t0 = CACurrentMediaTime()
            root.needsDisplay = true
            root.layoutSubtreeIfNeeded(); root.display()
            base.append((CACurrentMediaTime() - t0) * 1000)
        }
        report("full-window redraw, no change (baseline)", base)
        for (k, v) in per.sorted(by: { $0.key < $1.key }) { report("tab switch \(k)", v) }
    }

    static func report(_ what: String, _ ms: [Double]) {
        let s = ms.sorted()
        func p(_ q: Double) -> Double { s[min(s.count - 1, Int(Double(s.count) * q))] }
        let over8 = ms.filter { $0 > 8.33 }.count, over16 = ms.filter { $0 > 16.7 }.count
        print(String(format: "bench %@: n=%d p50 %.2f ms  p95 %.2f ms  max %.2f ms  >8.3ms(120Hz) %d  >16.7ms(60Hz) %d",
                     what, ms.count, p(0.5), p(0.95), s.last ?? 0, over8, over16))
    }
}
