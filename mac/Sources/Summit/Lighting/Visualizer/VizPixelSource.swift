import AppKit
import Foundation
import PerformEngine
import QuartzCore
import SummitUI
import SwiftUI

/// [pixels] The Pixel bars gallery on the 3D stage: plays `preview` (an offline `Lighting.PixelPreview`, nothing sent
/// to any output) on the MAIN rig with 16 cells per bar, looping a 16-beat cue at 126 BPM.
final class VizPixelSource: LightingFrameSource, @unchecked Sendable {
    let venue: VizVenue
    let venueRevision = 7_000_001
    let bpm = 126.0
    private let lock = NSLock()
    private var _preview: Lighting.PixelPreview?
    private var t0 = CACurrentMediaTime()
    private var buf: [LightCell] = []
    /// Deterministic snapshots: render this beat instead of the clock.
    var frozenBeat: Double?

    var preview: Lighting.PixelPreview? {
        get { lock.lock(); defer { lock.unlock() }; return _preview }
        set { lock.lock(); _preview = newValue; t0 = CACurrentMediaTime(); lock.unlock() }
    }

    init() {
        var v = VizVenue.main
        // the pixel venue's cells: bars → 16
        for i in v.fixtures.indices where v.fixtures[i].kind == "bar" { v.fixtures[i].cells = 16 }
        venue = v
    }

    func fill(_ frame: VizFrame, at t: CFTimeInterval) {
        lock.lock(); defer { lock.unlock() }
        frame.time = t
        frame.reset()
        guard let pv = _preview else { return }
        let beat = frozenBeat ?? (t - t0) * bpm / 60
        let n = pv.render(beat: beat.truncatingRemainder(dividingBy: 16), len: 16, into: &buf)
        let slots = pv.layout
        var k = 0
        for s in slots {
            defer { k += s.cells }
            guard let fi = venue.fixtures.firstIndex(where: { $0.id == s.id }), k + s.cells <= n else { continue }
            var mx: Float = 0, acc = SIMD3<Float>(0, 0, 0), w: Float = 0
            for c in 0..<s.cells {
                let cl = buf[k + c]
                let rgb = SIMD3(Float(cl.r), Float(cl.g), Float(cl.b)) / 255
                mx = max(mx, cl.intensity)
                acc += rgb * cl.intensity
                w += cl.intensity
            }
            var st = VizFixtureState()
            st.color = w > 0 ? acc / w : .zero
            st.intensity = mx
            frame.states[fi] = st
            let start = frame.cellStart[fi], cc = venue.fixtures[fi].cellCount
            if cc == s.cells {
                for c in 0..<cc {
                    let cl = buf[k + c]
                    frame.cells[start + c] = SIMD4(Float(cl.r) / 255, Float(cl.g) / 255, Float(cl.b) / 255, max(1e-6, mx > 0 ? cl.intensity / mx : 0))   // > 0: a dark cell stays dark (0 = "use the fixture colour")
                }
            }
        }
    }
}

/// `Summit --viz-pixels <outdir> [--only name] [--size WxH] [--scale 2]`: front-of-house stills of every pixel pattern on
/// the 3D stage (beats 2, 5, 9 of a 16-beat cue) plus the Pixel bars panel. Offline; no lighting system, no output.
@MainActor
enum VizPixelSnap {
    static func runIfRequested(_ app: NSApplication) {
        let a = CommandLine.arguments
        guard let i = a.firstIndex(of: "--viz-pixels"), i + 1 < a.count else { return }
        let dir = a[i + 1]
        let value = { (f: String) in a.firstIndex(of: f).flatMap { $0 + 1 < a.count ? a[$0 + 1] : nil } }
        app.setActivationPolicy(.accessory)
        SummitFonts.register()
        try? FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
        let size: CGSize = {
            let p = (value("--size") ?? "1280x720").split(separator: "x").compactMap { Double($0) }
            return p.count == 2 ? CGSize(width: p[0], height: p[1]) : CGSize(width: 1280, height: 720)
        }()
        let scale = CGFloat(value("--scale").flatMap(Double.init) ?? 1)
        let window = NSWindow(contentRect: NSRect(origin: .zero, size: size), styleMask: [.borderless], backing: .buffered, defer: false)
        window.appearance = NSAppearance(named: .darkAqua)
        window.alphaValue = 0
        window.setFrameOrigin(NSPoint(x: -30000, y: -30000))
        window.orderFrontRegardless()
        let info = Lighting.pixelInfo()
        let names = (info?.catalog.map(\.pattern) ?? ["waterfall"]).filter { value("--only") == nil || $0.contains(value("--only")!) }

        func shoot(_ view: NSView, _ name: String, _ sz: CGSize, _ stage: Bool) {
            view.frame = NSRect(origin: .zero, size: sz)
            window.setContentSize(sz)
            window.contentView = view
            view.layoutSubtreeIfNeeded()
            RunLoop.current.run(until: Date().addingTimeInterval(0.2))
            if stage, let s = find(view) { s.snapshotScale = scale; s.refreshSnapshot() }
            view.displayIfNeeded()
            let b = view.bounds
            guard let rep = view.bitmapImageRepForCachingDisplay(in: b) else { return }
            view.cacheDisplay(in: b, to: rep)
            guard let png = rep.representation(using: .png, properties: [:]) else { return }
            let path = (dir as NSString).appendingPathComponent("\(name).png")
            try? png.write(to: URL(fileURLWithPath: path))
            print("wrote \(path)")
        }
        func find(_ v: NSView) -> VizStageView? {
            if let s = v as? VizStageView { return s }
            for c in v.subviews { if let s = find(c) { return s } }
            return nil
        }
        // [spatial] `--beats a:b:step` for clips (frames named <pattern>-f000.png …); default: beats 2, 5, 9
        let clip: [Double]? = value("--beats").flatMap { s in
            let p = s.split(separator: ":").compactMap { Double($0) }
            guard p.count == 3, p[2] > 0 else { return nil }
            return Array(stride(from: p[0], to: p[1], by: p[2]))
        }
        for n in names {
            for (k, beat) in (clip ?? [2.0, 5.0, 9.0]).enumerated() {
                let src = VizPixelSource()
                src.preview = Lighting.PixelPreview(fx: n)
                src.frozenBeat = beat
                let host = NSHostingView(rootView: VizStageScreen(source: src, offscreen: true, snapshotTime: 1, initialPreset: .foh, showStats: false))
                shoot(host, clip == nil ? "\(n)-b\(Int(beat))" : String(format: "%@-f%03d", n, k), size, true)
            }
        }
        if value("--only") == nil || value("--only") == "panel" {
            let m = LightPixelModel.shared
            m.load()
            let panel = NSHostingView(rootView: LightPixelPanel().frame(width: 420, height: 1100).background(Tokens.bg))
            shoot(panel, "panel", CGSize(width: 420, height: 1100), false)
        }
        ProcessExit.leave(0)
    }
}
