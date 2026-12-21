import AppKit
import SummitKit
import SummitUI
import SwiftUI

/// Stand-alone visualizer modes (no server, no main window):
///
///   Summit --viz-demo <outdir> [--size 1440x900] [--scale 2]   screenshots of the MAIN venue from the demo source
///   Summit --viz-bench [--size 1440x900] [--frames 600]          offscreen GPU/CPU frame times at size × 2
///   Summit --viz-live [seconds] [--size 1440x900]                a real window on screen: presented fps, then the
///                                                                zero-cost check (hidden → no frames, GPU released)
///   Summit --viz-show <frames.json> <outdir> [--views foh,top]     [blocks] a generated show sampled offline
///                                                                (perform/lighting/examples/show_frames.rs), one PNG
///                                                                per moment and view (VizShowSource)
///
/// Hooked from main.swift with `VizDemo.runIfRequested(app)`; does nothing without these flags.
@MainActor
enum VizDemo {
    static func runIfRequested(_ app: NSApplication) {
        let a = CommandLine.arguments
        guard a.contains("--viz-demo") || a.contains("--viz-bench") || a.contains("--viz-live") || a.contains("--viz-show") else { return }
        let d = VizDemoDelegate(args: a)
        app.delegate = d
        app.setActivationPolicy(a.contains("--viz-live") ? .regular : .accessory)
        app.run()
        ProcessExit.leave(0)
    }
}

@MainActor
private final class VizDemoDelegate: NSObject, NSApplicationDelegate {
    let args: [String]
    var window: NSWindow!
    init(args: [String]) { self.args = args }

    func value(_ f: String) -> String? { args.firstIndex(of: f).flatMap { $0 + 1 < args.count ? args[$0 + 1] : nil } }

    var size: CGSize {
        let p = (value("--size") ?? "1440x900").lowercased().split(separator: "x").compactMap { Double($0) }
        return p.count == 2 ? CGSize(width: p[0], height: p[1]) : CGSize(width: 1440, height: 900)
    }

    func applicationDidFinishLaunching(_ n: Notification) {
        SummitFonts.register()
        window = NSWindow(contentRect: NSRect(origin: .zero, size: size), styleMask: [.titled, .closable, .resizable, .fullSizeContentView],
                          backing: .buffered, defer: false)
        window.titlebarAppearsTransparent = true
        window.titleVisibility = .hidden
        window.appearance = NSAppearance(named: .darkAqua)
        window.backgroundColor = .black
        window.isReleasedWhenClosed = false
        if args.contains("--viz-bench") { bench(); ProcessExit.leave(0) }
        if args.contains("--viz-live") { Task { await live() }; return }
        if args.contains("--viz-show") { showShots(); ProcessExit.leave(0) }   // [blocks]
        shots()
        ProcessExit.leave(0)
    }

    // MARK: screenshots

    func shots() {
        guard let dir = value("--viz-demo") else { print("--viz-demo <outdir>"); ProcessExit.leave(2) }
        try? FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
        let scale = CGFloat(value("--scale").flatMap(Double.init) ?? 2)
        window.alphaValue = 0
        window.ignoresMouseEvents = true
        window.setFrameOrigin(NSPoint(x: -30000, y: -30000))
        window.orderFrontRegardless()
        let venue = VizVenue.main
        print("venue \(venue.name): \(venue.fixtures.count) fixtures (\(venue.source ?? "?"))")
        // (name, preset, look, song time)
        let list: [(String, VizPreset, VizDemoSource.Look, Double)] = [
            ("front-chase", .foh, .chase, 3.33),
            ("top-chase", .top, .chase, 3.33),
            ("front-strobe", .foh, .strobe, 10.0),
            ("top-strobe", .top, .strobe, 10.0),
            ("plan-chase", .plan, .chase, 3.33),
            ("dj-pulse", .dj, .pulse, 4.77),
            ("side-wash", .side, .wash, 6.0),
            ("front-rainbow", .foh, .rainbow, 2.0),
        ]
        let only = value("--only")
        for (name, preset, look, t) in list where only == nil || name.contains(only!) {
            let src = VizDemoSource(venue: venue, look: look)
            src.frozenTime = t
            let host = NSHostingView(rootView: VizStageScreen(source: src, offscreen: true, initialPreset: preset))
            host.frame = NSRect(origin: .zero, size: size)
            window.contentView = host
            host.layoutSubtreeIfNeeded()
            // Find the stage view and render it at the snapshot scale.
            func find(_ v: NSView) -> VizStageView? {
                if let s = v as? VizStageView { return s }
                for c in v.subviews { if let s = find(c) { return s } }
                return nil
            }
            RunLoop.current.run(until: Date().addingTimeInterval(0.15))
            host.layoutSubtreeIfNeeded()
            if let s = find(host) { s.snapshotScale = scale; s.refreshSnapshot() }
            host.displayIfNeeded()
            let b = host.bounds
            guard let rep = host.bitmapImageRepForCachingDisplay(in: b) else { continue }
            host.cacheDisplay(in: b, to: rep)
            let w = Int(b.width * scale), h = Int(b.height * scale)
            guard let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: 0,
                                      space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue),
                  let cg = rep.cgImage else { continue }
            ctx.setFillColor(NSColor.black.cgColor)
            ctx.fill(CGRect(x: 0, y: 0, width: w, height: h))
            ctx.interpolationQuality = .high
            ctx.draw(cg, in: CGRect(x: 0, y: 0, width: w, height: h))
            guard let out = ctx.makeImage(), let png = NSBitmapImageRep(cgImage: out).representation(using: .png, properties: [:]) else { continue }
            let path = (dir as NSString).appendingPathComponent("\(name).png")
            try? png.write(to: URL(fileURLWithPath: path))
            print("wrote \(path)")
        }
    }

    // MARK: [blocks] a sampled show (VizShowSource)

    func showShots() {
        guard let i = args.firstIndex(of: "--viz-show"), i + 2 < args.count else { print("--viz-show <frames.json> <outdir>"); ProcessExit.leave(2) }
        let (file, dir) = (args[i + 1], args[i + 2])
        try? FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
        let scale = CGFloat(value("--scale").flatMap(Double.init) ?? 2)
        window.alphaValue = 0
        window.ignoresMouseEvents = true
        window.setFrameOrigin(NSPoint(x: -30000, y: -30000))
        window.orderFrontRegardless()
        let src: VizShowSource
        do { src = try VizShowSource.load(file) } catch { print("\(file): \(error)"); ProcessExit.leave(1) }   // [spatial] the frames' venue
        let venue = src.venue
        let views: [(String, VizPreset)] = (value("--views") ?? "foh").split(separator: ",").compactMap {
            switch $0 { case "foh": ("front", .foh); case "top": ("top", .top); case "dj": ("dj", .dj); case "side": ("side", .side); case "plan": ("plan", .plan); default: nil }
        }
        print("\(src.doc.title ?? src.doc.track ?? "show"): \(src.doc.frames.count) moments on \(venue.name)")
        for (k, f) in src.doc.frames.enumerated() {
            src.index = k
            for (vn, preset) in views {
                let host = NSHostingView(rootView: VizStageScreen(source: src, offscreen: true, initialPreset: preset))
                host.frame = NSRect(origin: .zero, size: size)
                window.contentView = host
                host.layoutSubtreeIfNeeded()
                func find(_ v: NSView) -> VizStageView? {
                    if let s = v as? VizStageView { return s }
                    for c in v.subviews { if let s = find(c) { return s } }
                    return nil
                }
                RunLoop.current.run(until: Date().addingTimeInterval(0.15))
                host.layoutSubtreeIfNeeded()
                if let s = find(host) { s.snapshotScale = scale; s.refreshSnapshot() }
                host.displayIfNeeded()
                let b = host.bounds
                guard let rep = host.bitmapImageRepForCachingDisplay(in: b) else { continue }
                host.cacheDisplay(in: b, to: rep)
                guard let cg = rep.cgImage, let png = NSBitmapImageRep(cgImage: cg).representation(using: .png, properties: [:]) else { continue }
                let path = (dir as NSString).appendingPathComponent("\(f.name)-\(vn).png")
                try? png.write(to: URL(fileURLWithPath: path))
                print("wrote \(path)  \(f.why?.prefix(90) ?? "")")
            }
        }
    }

    // MARK: offscreen benchmark

    func bench() {
        guard let r = VizRenderer() else { print("no Metal"); ProcessExit.leave(1) }
        let src = VizDemoSource(venue: .main, look: nil)
        r.setSource(src)
        r.setCamera(.frontOfHouse, tau: 0)
        let frames = Int(value("--frames") ?? "") ?? 600
        let w = Int(size.width * 2), h = Int(size.height * 2)
        print(String(format: "shader compile %.0f ms; venue %d fixtures", r.compileMs, src.venue.fixtures.count))
        for (label, pose, haze) in [("front, medium haze", VizCameraPose.frontOfHouse, Float(1)),
                                    ("top, thick haze", VizCameraPose.top, Float(1.7)),
                                    ("front, haze off", VizCameraPose.frontOfHouse, Float(0)),
                                    ("plan", VizCameraPose.planView, Float(1))] {
            r.setCamera(pose, tau: 0)
            r.setHaze(haze)
            _ = r.benchmark(width: w, height: h, frames: 30)   // warm up
            let b = r.benchmark(width: w, height: h, frames: frames)
            // Serial GPU cost: one frame at a time (gpuStart…gpuEnd overlaps when frames are pipelined).
            var serial: [Double] = []
            for _ in 0..<60 { r.stats.reset(); _ = r.benchmark(width: w, height: h, frames: 1); serial += r.stats.gpuSamples() }
            func pct(_ a: [Double], _ p: Double) -> Double { let s = a.sorted(); return s.isEmpty ? 0 : s[min(s.count - 1, Int(Double(s.count) * p))] }
            print(String(format: "  serial GPU per frame: median %.2f ms, p95 %.2f ms", pct(serial, 0.5), pct(serial, 0.95)))
            print(String(format: "%@ %dx%d: GPU median %.2f ms p95 %.2f ms max %.2f · CPU encode median %.3f ms p95 %.3f · throughput %.0f fps (%d frames in %.2f s)",
                         label, w, h, pct(b.gpu, 0.5), pct(b.gpu, 0.95), b.gpu.max() ?? 0, pct(b.cpu, 0.5), pct(b.cpu, 0.95),
                         Double(frames) / b.wall, frames, b.wall))
        }
        print(String(format: "targets held: %.1f MB", Double(r.targetBytes) / 1_048_576))
        r.release()
        print(String(format: "after release: %.1f MB", Double(r.targetBytes) / 1_048_576))
    }

    // MARK: live on-screen run

    func live() async {
        let secs = Double(args.firstIndex(of: "--viz-live").flatMap { $0 + 1 < args.count ? Double(args[$0 + 1]) : nil } ?? 5)
        let src = VizDemoSource(venue: .main, look: nil)
        let handle = VizStageHandle()
        let root = VizLiveRoot(source: src, handle: handle)
        window.contentView = NSHostingView(rootView: root)
        window.setContentSize(size)
        window.center()
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        try? await Task.sleep(for: .seconds(1))
        guard let view = handle.view, let r = view.renderer else { print("no stage view"); ProcessExit.leave(1) }
        r.stats.reset()
        // orbit slowly while measuring so the camera path is exercised too
        let t0 = Date()
        while Date().timeIntervalSince(t0) < secs {
            r.updateCamera { $0.yaw += 0.01 }
            try? await Task.sleep(for: .milliseconds(16))
        }
        let s = r.stats.summary()
        print(String(format: "live %.0fx%.0f @%.0fx on %@: %.1f fps presented (p95 interval %.2f ms), GPU median %.2f ms p95 %.2f ms, CPU encode %.3f ms",
                     size.width, size.height, window.backingScaleFactor, window.screen?.localizedName ?? "?",
                     s.fps, s.p95Interval, s.gpu, s.gpuP95, s.cpu))
        print(String(format: "GPU targets while visible: %.1f MB", Double(r.targetBytes) / 1_048_576))
        // zero-cost: hide the view
        view.isHidden = true
        try? await Task.sleep(for: .milliseconds(400))
        let n0 = r.stats.encodedCount
        try? await Task.sleep(for: .seconds(1))
        let n1 = r.stats.encodedCount
        print(String(format: "hidden: %d frames encoded in 1 s, GPU targets %.1f MB", n1 - n0, Double(r.targetBytes) / 1_048_576))
        view.isHidden = false
        try? await Task.sleep(for: .milliseconds(500))
        print("unhidden: rendering again: \(r.stats.encodedCount > n1)")
        // detach: renderer released
        window.contentView = nil
        try? await Task.sleep(for: .milliseconds(300))
        print("detached: renderer \(view.renderer == nil ? "released" : "still held")")
        ProcessExit.leave(0)
    }
}

private struct VizLiveRoot: View {
    let source: LightingFrameSource
    let handle: VizStageHandle
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        VizStageScreenHandleProbe(source: source, handle: handle)
    }
}

/// VizStageScreen variant that exposes its handle (for the live measurement).
private struct VizStageScreenHandleProbe: View {
    let source: LightingFrameSource
    let handle: VizStageHandle
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        VizStageCanvas(source: source, preset: .foh, haze: .medium, handle: handle)
    }
}
