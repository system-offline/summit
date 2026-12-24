import AppKit
import ObjectiveC
import PerformEngine
import SummitUI
import SwiftUI
import Testing
@testable import Summit

/// Fresh eyes over the whole Perform screen: every control that shows, found by what it is (a view that takes the mouse),
/// not from a list. A press at its middle and just inside each corner reaches it, it isn't cut off, and no two controls
/// share a place. `SWEEP_SHOTS=<dir>`: pictures of every state.
extension UIQA {
@MainActor @Suite(.serialized) struct PerformSweepTests {
    static let base = class_getMethodImplementation(NSView.self, #selector(NSView.mouseDown(with:)))
    /// Views that take a press, but as a surface: other controls lie on them by design.
    static let surfaces = ["PKZoomLane", "PerformWaveView"]
    static func takesMouse(_ v: NSView) -> Bool {
        if v is NSTextField { return (v as! NSTextField).isEditable }
        if v is NSImageView || v is NSScrollView || v is NSClipView || v is NSScroller || v is NSTableView || v is NSTableRowView || v is NSTableCellView { return false }
        return class_getMethodImplementation(type(of: v), #selector(NSView.mouseDown(with:))) != base
    }
    static func controls(_ root: NSView) -> [NSView] {
        var out: [NSView] = []
        func walk(_ v: NSView) {
            if v.isHidden || v.alphaValue < 0.05 || NSView.isVeiled(v) { return }
            if v is NSTableView { return }
            if takesMouse(v), v.bounds.width > 0, v.bounds.height > 0 { out.append(v) }
            if v is NSHostingView<AnyView> { return }
            v.subviews.forEach(walk)
        }
        walk(root)
        return out
    }
    static func name(_ v: NSView) -> String {
        let r = v.convert(v.bounds, to: nil), H = v.window?.contentView?.bounds.height ?? 0
        let l = v.accessibilityLabel() ?? (v as? RailKey)?.face.title ?? ""
        return "\(type(of: v)) “\(l)” [\(Int(r.minX)),\(Int(H - r.maxY)) \(Int(r.width))x\(Int(r.height))]"
    }
    /// What shows of a view: `visibleRect` reaches beyond the bounds of one that doesn't clip.
    static func shows(_ v: NSView) -> CGRect { v.visibleRect.intersection(v.bounds) }
    /// What is wrong on the screen now, each once.
    static func problems(_ h: UIHost) -> [String] {
        let root = h.window.contentView!
        var out: [String] = []
        let all = controls(root)
        func hit(_ v: NSView, _ p: CGPoint) -> NSView? { let q = v.convert(p, to: nil); return root.hitTest(root.superview?.convert(q, from: nil) ?? q) }
        for v in all {
            let b = v.bounds, vis = shows(v)
            if vis.isNull || vis.isEmpty || vis.width < b.width - 1 || vis.height < b.height - 1 { out.append("CUT \(name(v)): shows \(vis.isNull ? 0 : Int(vis.width))x\(vis.isNull ? 0 : Int(vis.height))") }
            if vis.isEmpty || hit(v, CGPoint(x: b.midX, y: b.midY)) == nil { out.append("DEAD \(name(v))"); continue }
            let dx = min(3, b.width / 4), dy = min(3, b.height / 4)
            let points = [("middle", CGPoint(x: b.midX, y: b.midY)), ("top left", CGPoint(x: b.minX + dx, y: v.isFlipped ? b.minY + dy : b.maxY - dy)),
                          ("top right", CGPoint(x: b.maxX - dx, y: v.isFlipped ? b.minY + dy : b.maxY - dy)),
                          ("bottom left", CGPoint(x: b.minX + dx, y: v.isFlipped ? b.maxY - dy : b.minY + dy)),
                          ("bottom right", CGPoint(x: b.maxX - dx, y: v.isFlipped ? b.maxY - dy : b.minY + dy))]
            var bad: [String: [String]] = [:]
            for (n, p) in points {
                let got = hit(v, p)
                if got === v || got?.isDescendant(of: v) == true { continue }
                if surfaces.contains("\(type(of: v))"), let got, takesMouse(got) || got is NSProgressIndicator { continue }   // (its "loading" wheel)
                if got is SidebarDividerView, n.hasSuffix("right") { continue }   // the sidebar's edge takes its last few points
                bad[got.map(name) ?? "nothing", default: []].append(n)
            }
            for (g, ns) in bad { out.append("COVERED \(name(v)) at \(ns.joined(separator: ", ")) by \(g)") }
        }
        for (i, a) in all.enumerated() where !surfaces.contains("\(type(of: a))") {
            let ra = a.convert(shows(a), to: nil)
            for b in all[(i + 1)...] where !surfaces.contains("\(type(of: b))") && !b.isDescendant(of: a) && !a.isDescendant(of: b) {
                if a is SidebarDividerView || b is SidebarDividerView { continue }   // it straddles its line by 3 pt, by design
                let r = ra.intersection(b.convert(shows(b), to: nil))
                if !r.isNull, r.width > 1, r.height > 1 { out.append("OVERLAP \(name(a)) and \(name(b)): \(Int(r.width))x\(Int(r.height))") }
            }
        }
        return out
    }

    @Test(arguments: [2, 4, 6]) func everyControlIsReached(_ decks: Int) async throws {
        ControllerViewTests.reset(); defer { ControllerViewTests.reset() }
        let dir = ProcessInfo.processInfo.environment["SWEEP_SHOTS"]
        if let dir { try FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true) }
        try await PerformDragTests.perform(decks) { h, hand, m in
            defer { PKPrefs.shared.sampler = false; PKPrefs.shared.fxOpen = true; ShellPrefs.collapsed = false }
            var seen: [String: [String]] = [:], n = 0
            for view in ["full", "DDJ-FLX10", "XDJ-AZ", "DDJ-FLX4"] {
                if view != "full" {
                    CtlView.shared.pretend = view; CtlView.shared.reload(); h.pump(0.2)
                    try ControllerViewTests.switchView(FXStripTests.Hand(h: h), 0)
                    m.setDeckCount(decks); h.pump(0.6)
                }
                for size in FXStripTests.sizes where decks < 6 || size.height > 900 {   // six decks don't fit 1440 × 869: the browser runs out of the window
                    h.resize(size)
                    for (fx, smp, side) in [(true, false, false), (true, true, false), (false, false, false), (false, true, false), (true, true, true), (true, false, true)] {
                        PKPrefs.shared.fxOpen = fx; PKPrefs.shared.sampler = smp; ShellPrefs.collapsed = side
                        h.pump(0.7)
                        let state = "\(view) \(decks)d \(Int(size.width))x\(Int(size.height)) fx:\(fx) smp:\(smp) side:\(!side)"
                        n = max(n, Self.controls(h.window.contentView!).count)
                        for p in Self.problems(h) { seen[p, default: []].append(state) }
                        if let dir { h.savePNG("\(dir)/\(state.replacingOccurrences(of: " ", with: "_").replacingOccurrences(of: ":", with: "-")).png") }
                    }
                }
            }
            print("[sweep] \(decks) decks: up to \(n) controls")
            for (p, s) in seen.sorted(by: { $0.key < $1.key }) { print("[sweep] \(p)  — \(s.count)x, e.g. \(s[0])") }
            #expect(n > 100 && seen.isEmpty, "\(seen.count) problems")
        }
    }
}
}
