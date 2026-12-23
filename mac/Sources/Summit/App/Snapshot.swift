import AppKit
import SummitKit
import SummitUI
import SwiftUI

/// `--snapshot <screen> [--size WxH] [--out path.png] [--wait seconds] [--param value]`
struct SnapshotOptions {
    var screen: Screen
    var size = CGSize(width: 1440, height: 900)
    var out = "snapshot.png"
    var wait: Double = 0.8
    var param: String?
    var scale: CGFloat = 2
    /// "scroll": scroll the first table top to bottom and report per-frame render times instead of a PNG.
    var bench: String?

    static func parse(_ args: [String]) -> SnapshotOptions? {
        guard let k = args.firstIndex(of: "--snapshot"), k + 1 < args.count else { return nil }
        guard let screen = Screen(rawValue: args[k + 1].lowercased()) else {
            FileHandle.standardError.write("unknown screen \(args[k + 1]); one of: \(Screen.allCases.map(\.rawValue).joined(separator: ", "))\n".data(using: .utf8)!)
            ProcessExit.leave(2)
        }
        var o = SnapshotOptions(screen: screen)
        func value(_ flag: String) -> String? { args.firstIndex(of: flag).flatMap { $0 + 1 < args.count ? args[$0 + 1] : nil } }
        if let s = value("--size") {
            let p = s.lowercased().split(separator: "x").compactMap { Double($0) }
            if p.count == 2 { o.size = CGSize(width: p[0], height: p[1]) }
        }
        if let s = value("--out") { o.out = s }
        if let s = value("--wait").flatMap(Double.init) { o.wait = s }
        if let s = value("--scale").flatMap(Double.init) { o.scale = s }
        o.param = value("--param")
        o.bench = value("--bench")
        return o
    }
}

/// Loads data like a normal launch, waits for it, renders the whole window (including the title-bar area) into a
/// bitmap with cacheDisplay, writes a PNG and exits. No screen recording permission; the window stays invisible.
@MainActor
enum SnapshotRunner {
    static func run(_ o: SnapshotOptions, window: NSWindow, model: AppModel) async {
        let t0 = Date()
        window.alphaValue = 0
        window.ignoresMouseEvents = true   // invisible but on screen: never take the user's real clicks (Map agent)
        window.setFrameOrigin(NSPoint(x: -30000, y: -30000))
        window.orderFrontRegardless()
        window.makeFirstResponder(nil)   // as at launch
        await model.start()
        let loaded = Date()
        try? await Task.sleep(for: .seconds(o.wait))
        // Grid editor agent: SUMMIT_SNAPSHOT_GRIDEDIT=<track uid> renders the grid & cue editor as the window's content.
        if let uid = ProcessInfo.processInfo.environment["SUMMIT_SNAPSHOT_GRIDEDIT"], let core = model.core.core {
            let host = NSHostingView(rootView: GridEditorWindows.snapshotView(uid: uid, core: core))
            host.sizingOptions = []   // keep the snapshot size
            window.contentView = host
            try? await Task.sleep(for: .seconds(o.wait))
        }
        // [library] SUMMIT_SNAPSHOT_PAIRS=sheet:<uid> renders the "Mixes well with" sheet as the window's content.
        if let v = ProcessInfo.processInfo.environment["SUMMIT_SNAPSHOT_PAIRS"], v.hasPrefix("sheet:") {
            let host = NSHostingView(rootView: PairSheet(uid: String(v.dropFirst(6)), done: {})
                .environment(model).environment(model.library).environment(model.toasts))
            host.sizingOptions = []
            window.contentView = host
            try? await Task.sleep(for: .seconds(o.wait))
        }
        // [guide] SUMMIT_SNAPSHOT_EFFECTS=<entry id | "all">: the Effects Guide as the content (at that entry);
        // =sheet:<track uid>: the Generate sheet with its guide links
        if let v = ProcessInfo.processInfo.environment["SUMMIT_SNAPSHOT_EFFECTS"] {
            let root: AnyView = v.hasPrefix("sheet:")
                ? AnyView(LightGenerateSheet(ids: [String(v.dropFirst(6))]).environment(model).environment(model.library).environment(model.toasts))
                : AnyView(EGView(model: EGViewModel(focus: v == "all" ? nil : v)))
            let host = NSHostingView(rootView: root)
            host.sizingOptions = []
            window.contentView = host
            try? await Task.sleep(for: .seconds(0.8))
        }
        // [changelog] SUMMIT_SNAPSHOT_CHANGELOG=window: the What's New window as the content; =toast: the update toast
        // over the screen (Release = the running one, SUMMIT_BUILD_COMMIT stands in for the bundle's commit).
        switch ProcessInfo.processInfo.environment["SUMMIT_SNAPSHOT_CHANGELOG"] {
        case "window":
            let host = NSHostingView(rootView: CLGView(model: CLGViewModel()))
            host.sizingOptions = []
            window.contentView = host
            try? await Task.sleep(for: .seconds(0.4))
        case "toast":
            let n = CLGSource.load().flatMap { CLGBuild.current.running(in: $0.releases) ?? $0.releases.first }?.number ?? 0
            CLGWindow.toast(model.toasts, release: n)
            try? await Task.sleep(for: .seconds(0.6))
        default: break
        }
        // [akplaylists] SUMMIT_SNAPSHOT_SMART=1: Playlists with the rule editor open on the first smart playlist.
        // No smart playlist in the database: the editor opens on a plain one with sample rules (in memory, never saved).
        if ProcessInfo.processInfo.environment["SUMMIT_SNAPSHOT_SMART"] != nil,
           let p = model.playlists.playlists.first(where: { $0.isSmart }) ?? model.playlists.playlists.first(where: { $0.kind == "playlist" }) {
            model.router.go(.playlists, String(p.id))
            try? await Task.sleep(for: .seconds(0.5))
            let m = SmartEditorModel.shared
            m.open(p, app: model)
            if !p.isSmart {
                var tag = SmartNode.rule(.tag); tag.value = "Genre:House"
                var bpm = SmartNode.rule(.bpm); bpm.min = 122; bpm.max = 128
                var key = SmartNode.rule(.key); key.values = ["8a", "9a"]
                var artist = SmartNode.rule(.artist); artist.value = "Fred"
                var last = SmartNode.rule(.lastPlayed); last.days = 30
                m.draft = .group(any: false, [tag, bpm, key, .group(any: true, [artist, last]), .rule(.liked, not: true)])
                m.changed()
            }
            try? await Task.sleep(for: .seconds(1.2))
        }
        // [swshell] SUMMIT_SNAPSHOT_PALETTE=<query> / SUMMIT_SNAPSHOT_GIG=1: the ⌘K list / the pre-gig check over the screen
        // (their panels are windows of their own, which cacheDisplay can't capture: same views, same place).
        func over<V: View>(_ v: V, _ s: CGSize) { let h = NSHostingView(rootView: v); h.sizingOptions = []; over(view: h, s) }
        func over(view h: NSView, _ s: CGSize) {
            let c = window.contentView!
            h.frame = CGRect(x: ((c.bounds.width - s.width) / 2).rounded(), y: c.isFlipped ? 120 : c.bounds.height - 120 - s.height, width: s.width, height: s.height)
            c.addSubview(h)
        }
        if let q = ProcessInfo.processInfo.environment["SUMMIT_SNAPSHOT_PALETTE"] {
            let m = ShellPalette.makeModel(model); m.query = q
            over(view: ShellPaletteView(m: m, run: { _ in }), ShellPaletteView.size)
            try? await Task.sleep(for: .seconds(0.5))
        } else if ProcessInfo.processInfo.environment["SUMMIT_SNAPSHOT_GIG"] != nil {
            let m = GigCheckModel(model); await m.read()
            if let x = ProcessInfo.processInfo.environment["SUMMIT_SNAPSHOT_SET"] {   // [swshell] Tonight's Set: a playlist's name
                let t = TonightModel(model); t.pick(model.playlists.playlists.first { $0.name == x }?.id, save: false); await t.read()
                over(TonightView(m: t, close: {}), TonightView.size)
            } else {
            over(GigCheckView(m: m, close: {}), GigCheckView.size)
            }
            try? await Task.sleep(for: .seconds(0.5))
        }
        // [swlib] SUMMIT_SNAPSHOT_SETCHECK=list|bridge: Playlists with the Set check's content where its popover opens
        // (a popover is a window of its own, which a snapshot can't hold); bridge = the first tempo jump's songs.
        if let v = ProcessInfo.processInfo.environment["SUMMIT_SNAPSHOT_SETCHECK"], let c = window.contentView,
           let p = (o.param.flatMap(Int.init)).flatMap(model.playlists.playlist) ?? model.playlists.playlists.first(where: { $0.ids.count > 10 }) {
            let tracks = model.library.tracks(ids: p.ids)
            let jump = SetCheck.items(tracks, PLSetCheckPrefs.options).first { if case .tempo = $0.note { return true }; return false }
            let t0 = CACurrentMediaTime()
            let s = PLSetCheckView(app: model, tracks: tracks, playlist: p.id, bridge: v == "bridge" ? jump?.row : nil)
            while v == "bridge", jump != nil, s.found.isEmpty, CACurrentMediaTime() - t0 < 8 { try? await Task.sleep(for: .milliseconds(5)) }
            print(String(format: "set check: %d tracks, %d notes, ready in %.0f ms", tracks.count, s.items.count, (CACurrentMediaTime() - t0) * 1000))
            s.wantsLayer = true
            s.layer?.backgroundColor = NSTokens.panel.cgColor
            s.setFrameOrigin(NSPoint(x: 900, y: c.isFlipped ? 200 : c.bounds.height - 200 - s.frame.height))
            c.addSubview(s)
        }
        let view = window.contentView!.superview ?? window.contentView!
        if o.bench == "scroll" { benchScroll(view, model: model); ProcessExit.leave(0) }
        if SnapshotMenu.rows != nil { SnapshotMenu.select(view); try? await Task.sleep(for: .seconds(0.5)) }   // Stems menu agent
        let shotMenu = SnapshotMenu.menu(view)
        // [swlib] Lists still filling: wait for their rows. Kept screens and panes that are veiled (layer hidden) aren't on
        // screen, but cacheDisplay draws them: hidden for the picture.
        func find(_ v: NSView) -> PlaylistsRootView? {
            if let p = v as? PlaylistsRootView { return p }
            for s in v.subviews { if let p = find(s) { return p } }
            return nil
        }
        if let p = find(view), p.active {
            let t = Date()
            while p.growLimit != nil, Date().timeIntervalSince(t) < 5 { try? await Task.sleep(for: .milliseconds(10)) }
            if p.growLimit != nil { fail("the playlist lists didn't fill") }
        }
        for v in NSView.veiledViews { v.isHidden = true }
        view.layoutSubtreeIfNeeded()
        view.displayIfNeeded()
        let bounds = view.bounds
        guard let rep = view.bitmapImageRepForCachingDisplay(in: bounds) else { fail("no bitmap") }
        // [swshell] cacheDisplay draws the views, also the kept screens hidden by their layer: the picture showed what
        // the app doesn't. Hidden for the picture.
        NSView.veiledViews.forEach { $0.isHidden = true }
        view.cacheDisplay(in: bounds, to: rep)
        // Composite onto the window background (cacheDisplay leaves transparent areas transparent).
        let w = Int(bounds.width * o.scale), h = Int(bounds.height * o.scale)
        guard let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: 0,
                                  space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue),
              let cg = rep.cgImage else { fail("no context") }
        ctx.setFillColor(NSTokens.bg.cgColor)
        ctx.fill(CGRect(x: 0, y: 0, width: w, height: h))
        ctx.interpolationQuality = .high
        if ProcessInfo.processInfo.environment["SUMMIT_SNAPSHOT_LAYERS"] != nil, let layer = view.layer {
            // [aklib] What the layers hold (contents set by updateLayer included), not a fresh draw of the views.
            CATransaction.flush()
            ctx.saveGState(); ctx.scaleBy(x: o.scale, y: o.scale)
            if layer.isGeometryFlipped || view.isFlipped { ctx.translateBy(x: 0, y: bounds.height); ctx.scaleBy(x: 1, y: -1) }
            layer.render(in: ctx)
            ctx.restoreGState()
        } else {
            ctx.draw(cg, in: CGRect(x: 0, y: 0, width: w, height: h))
        }
        if let (m, at) = shotMenu { SnapshotMenu.draw(m, at: at, in: ctx, size: bounds.size, scale: o.scale) }
        guard let out = ctx.makeImage(), let png = NSBitmapImageRep(cgImage: out).representation(using: .png, properties: [:]) else { fail("encode") }
        do { try png.write(to: URL(fileURLWithPath: o.out)) } catch { fail("write \(o.out): \(error)") }
        let lib = model.library
        print(String(format: "snapshot %@ %dx%d → %@  (database %@, library %@ %d tracks in %.2fs; total %.2fs)",
                     o.screen.rawValue, Int(o.size.width), Int(o.size.height), o.out,
                     "\(model.core.phase)", "\(lib.state)", lib.tracks.count,
                     loaded.timeIntervalSince(t0), Date().timeIntervalSince(t0)))
        ProcessExit.leave(0)
    }

    /// Scrolls the first NSTableView in steps of 3 rows (a fast trackpad flick at 120 Hz), forcing a full layout +
    /// draw per step, and reports the main-thread cost per frame. Budget: 8.3 ms (120 Hz), 16.7 ms (60 Hz).
    static func benchScroll(_ root: NSView, model: AppModel) {
        func find(_ v: NSView) -> NSTableView? {
            if let t = v as? NSTableView { return t }
            for s in v.subviews { if let t = find(s) { return t } }
            return nil
        }
        guard let table = find(root), let clip = table.enclosingScrollView?.contentView else { fail("no table on this screen") }
        let step = table.rowHeight * 3
        let maxY = max(0, table.bounds.height - clip.bounds.height)
        var times: [Double] = []
        var y: CGFloat = 0
        root.displayIfNeeded()
        while y < maxY {
            y = min(maxY, y + step)
            let t0 = CACurrentMediaTime()
            clip.scroll(to: NSPoint(x: 0, y: y))
            table.enclosingScrollView?.reflectScrolledClipView(clip)
            root.layoutSubtreeIfNeeded()
            root.displayIfNeeded()
            CATransaction.flush()
            times.append((CACurrentMediaTime() - t0) * 1000)
        }
        let s = times.sorted()
        func pct(_ p: Double) -> Double { s.isEmpty ? 0 : s[min(s.count - 1, Int(Double(s.count) * p))] }
        print(String(format: "bench scroll: %d rows, %d frames; median %.2f ms, p95 %.2f ms, p99 %.2f ms, max %.2f ms; over 8.3 ms: %d, over 16.7 ms: %d",
                     table.numberOfRows, times.count, pct(0.5), pct(0.95), pct(0.99), s.last ?? 0,
                     times.filter { $0 > 8.33 }.count, times.filter { $0 > 16.7 }.count))
    }

    static func fail(_ msg: String) -> Never {
        FileHandle.standardError.write("snapshot failed: \(msg)\n".data(using: .utf8)!)
        ProcessExit.leave(1)
    }
}

/// [fixperf] Snapshots must not change the user's settings (a `ctl` snapshot used to leave the Controller panel open for
/// every later snapshot and launch). Snapshot params set state in memory; this guard is the backstop for anything
/// else a screen writes while it renders (@AppStorage, column autosave, window frames): at exit, every key the
/// snapshot changed goes back to its value at launch (keys it didn't touch are left alone, so concurrent runs don't
/// clobber each other).
enum SnapshotDefaultsGuard {
    nonisolated(unsafe) private static var saved: [String: Any]?
    nonisolated(unsafe) private static var defaults = UserDefaults.standard
    nonisolated(unsafe) private static var domain = ""

    static func begin(_ d: UserDefaults = .standard, domain name: String = Bundle.main.bundleIdentifier ?? ProcessInfo.processInfo.processName) {
        defaults = d
        domain = name
        saved = d.persistentDomain(forName: name) ?? [:]
        atexit { SnapshotDefaultsGuard.restore() }
    }

    /// Puts back every key that changed since `begin` (removing keys that didn't exist then).
    static func restore() {
        guard let saved else { return }
        let now = defaults.persistentDomain(forName: domain) ?? [:]
        for k in Set(saved.keys).union(now.keys) {
            let a = saved[k], b = now[k]
            if let a, let b, (a as AnyObject).isEqual(b) { continue }
            if a == nil && b == nil { continue }
            if let a { defaults.set(a, forKey: k) } else { defaults.removeObject(forKey: k) }
        }
        defaults.synchronize()
        self.saved = nil
    }
}
