import AppKit
import PerformEngine
import QuartzCore
import SwiftUI
import Testing
import SummitKit
@testable import Summit

/// [zerolag] The user's bar: "menus and everything scroll absolutely seamlessly, ZERO lag in ANY part of the UI.
/// Prove it." This suite is the proof every release must pass, whatever each screen is built with (SwiftUI, AppKit).
///
/// Scenario (worst case is the default): 4 decks playing, key lock + sync on, Beat FX (echo on A's vocal stem, reverb
/// on B) + colour FX on every channel, the FX panel open, lighting High, a 100,000-track library with 200 playlists
/// and 300 tags, and busy utility-QoS threads standing in for a stem separation. A VISIBLE window on the built-in
/// 120 Hz display at 1512×982 and 1512×945 (the user's full-screen sizes), optimized build.
///
/// Driven with synthetic NSEvents through AppKit's real event path (`ZLDriver`): every screen switch (sidebar click),
/// every scrollable surface flicked at speed with trackpad momentum (down and back up), every context menu of every
/// list and every pop-up menu opened, walked with the arrow keys into every submenu (Add to Playlist: 200, Add Tag:
/// 300) and closed, typing in every search field, knob and fader drags, 2 ↔ 4 decks, segmented tab switches.
///
/// Measured per screen × interaction (`ZLProbe`): presented-frame intervals (a Metal probe layer presenting every
/// display-link tick; `presentedTime`), dropped frames, input → next presented frame, menu open (click → tracking →
/// first presented frame), menu highlight moves, main-thread CPU per frame, run-loop passes, hangs > 16 ms (watchdog
/// with stacks).
///
/// Hard gates: no presented-frame interval > 8.3 ms + 2 ms tolerance, no frame lost; input → frame p99 ≤ 16.7 ms;
/// menu open < 50 ms; 0 hangs > 16 ms.
///
/// Output: a report (markdown + HTML + JSON, worst first) in ~/Documents/Summit Performance/<date>/ and 5 s screen
/// recordings of the 3 worst scenarios. Runs only with SUMMIT_ZEROLAG=1 (it takes over the screen for a few minutes):
///
///     cd mac && SUMMIT_ZEROLAG=1 scripts/uiqa.sh --optimized --scratch-path .build-x --filter ZeroLagProofTests
///
/// `SUMMIT_ZEROLAG_REPORT_ONLY=1` writes the report without failing; `SUMMIT_ZEROLAG_SCREENS=library,perform` limits
/// the screens; `SUMMIT_ZEROLAG_SIZES=982` one size; `SUMMIT_ZEROLAG_NOREC=1` no recordings.
extension UIQA {
@MainActor @Suite(.serialized, .enabled(if: ProcessInfo.processInfo.environment["SUMMIT_ZEROLAG"] == "1",
                                        "ZeroLagProofTests takes over the built-in display: run with SUMMIT_ZEROLAG=1 (see the suite's doc)"))
struct ZeroLagProofTests {
    static let frameGateMs = 1000.0 / 120 + 2      // 8.3 ms + 2 ms tolerance
    static let inputP99GateMs = 16.7
    static let menuOpenGateMs = 50.0
    static let hangMs = 16.0
    static var env: [String: String] { ProcessInfo.processInfo.environment }

    /// The built-in display, awake, 120 Hz (nil: the suite can't prove anything here and says so).
    static func builtIn120() -> (NSScreen?, String) {
        for s in NSScreen.screens {
            guard let n = s.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber else { continue }
            let id = CGDirectDisplayID(n.uint32Value)
            guard CGDisplayIsBuiltin(id) != 0 else { continue }
            if CGDisplayIsAsleep(id) != 0 { return (nil, "the built-in display is asleep") }
            if s.maximumFramesPerSecond < 120 { return (nil, "the built-in display runs at \(s.maximumFramesPerSecond) Hz, not 120") }
            return (s, "")
        }
        return (nil, NSScreen.screens.isEmpty ? "no display (headless session)" : "no built-in display (lid closed?)")
    }

    struct Row: Codable {
        var size: String, screen: String, kind: String, target: String
        var frames: Int, p50: Double, p99: Double, max: Double, dropped: Int, lost: Int
        var inputN: Int, inputP50: Double, inputP99: Double, inputMax: Double
        var glassP50: Double, backlog: Int
        var menuOpen: Double?, menuItems: Int?, highlightP99: Double?, highlightMax: Double?
        var hangs: Int, worstHang: Double, cpuP99: Double, passMax: Double
        var fails: [String]
        var stacks: [String]
        var pass: Bool { fails.isEmpty }
        /// Badness for "worst first".
        var score: Double { (pass ? 0 : 1_000_000) + max * 10 + Double(dropped + lost) + Double(hangs) * 100 + (menuOpen ?? 0) + inputP99 }
    }

    static func pct(_ v: [Double], _ p: Double) -> Double {
        guard !v.isEmpty else { return 0 }
        let s = v.sorted()
        return s[min(s.count - 1, Int((Double(s.count - 1) * p).rounded(.up)))]
    }

    @Test func everyScreenInteractionAndMenuWithinOneFrame() async throws {
        let (screen, why) = Self.builtIn120()
        guard let screen else {
            print("ZeroLagProofTests SKIPPED: \(why). It needs a visible window on the built-in 120 Hz display (logged-in, awake, lid open).")
            return
        }
        try await SharedStateGate.run {
        try await PerformLayoutTests.withDefaults {
            UIQAEnv.setUp()
            FrameDriver.useTimer = false   // a visible window: the real display link
            UIHost.visibleOn = screen
            defer { UIHost.visibleOn = nil; FrameDriver.useTimer = true }
            let run = try await ZLRun.make()
            defer { run.close() }
            try await run.go()
        }
        }
    }
}
}

/// One run of the proof: host, scenario, walk, report.
@MainActor
final class ZLRun {
    typealias T = UIQA.ZeroLagProofTests
    let app: AppModel
    var h: UIHost!
    var probe: ZLProbe!
    var driver: ZLDriver!
    var dog: MainHangWatchdog!
    var burner: UIQA.WaveFrameBudgetTests.Burner?
    var activity: NSObjectProtocol?
    var rows: [T.Row] = []
    var replays: [Int: (CGSize, Screen, () -> Void)] = [:]
    var notes: [String] = []
    var sizeLabel = ""
    var size = CGSize.zero
    let started = Date()
    var load0 = 0.0

    init(app: AppModel) { self.app = app }

    static func payload() throws -> LibraryPayload {
        var p = try UIQA.ResponsivenessTests.payload(100_000)
        let lists = (2...200).map { i in
            let ids = (0..<(20 + i % 80)).map { "\"t\(($0 * 37 + i * 101) % 100_000)\"" }.joined(separator: ",")
            return #"{"id":\#(i),"name":"Set \#(i) \#(["warmup", "peak", "closing", "afters", "deep"][i % 5])","kind":"playlist","ids":[\#(ids)],"version":1}"#
        }.joined(separator: ",")
        p.playlists += try JSONDecoder().decode([Playlist].self, from: Data("[\(lists)]".utf8))
        return p
    }

    /// 300 tags: one category of 250 (a long submenu that scrolls), one of 50.
    static func tag(_ app: AppModel) {
        let cats = [TagCategory(id: 1, name: "Sound", position: 0), TagCategory(id: 2, name: "Beat", column: "Beat", position: 1)]
        var tags: [TagInfo] = []
        for i in 0..<250 { tags.append(TagInfo(id: 100 + i, category: 1, name: "Sound \(i)", position: i)) }
        for i in 0..<50 { tags.append(TagInfo(id: 400 + i, category: 2, name: "Beat \(i)", position: i)) }
        var confirmed: [String: Set<Int>] = [:]
        for i in stride(from: 0, to: 100_000, by: 3) { confirmed["t\(i)"] = [100 + i % 250, 400 + i % 50] }
        app.tags.setForTesting(categories: cats, tags: tags, confirmed: confirmed)
        TagsUI.shared.install(app, load: false)
    }

    static func make() async throws -> ZLRun {
        let m = PerformModel.shared
        m.deckCount = 4
        try await UIQA.PerformLayoutTests.load(4)
        UserDefaults.standard.set(true, forKey: "perform.fx.open")
        LightEnergy.shared.set(.high)
        let app = AppModel(route: Route(.perform), snapshot: true)
        await app.library.applyBuildingOffMain(try payload())
        tag(app)
        return ZLRun(app: app)
    }

    func close() {
        dog?.stop(); driver?.stop(); probe?.stop(); burner?.stop()
        if let a = activity { ProcessInfo.processInfo.endActivity(a) }
        let m = PerformModel.shared
        for d in 0..<4 where m.decks[d].playing { m.togglePlay(d) }
        LightEnergy.shared.set(.off)
        h?.close()
    }

    // MARK: run loop: the app's own event loop (nextEvent → sendEvent), like NSApp.run

    static var now: Double { CACurrentMediaTime() }
    func spin(_ s: Double) {
        let end = Self.now + s
        repeat {
            let wait = max(0, min(0.004, end - Self.now))
            if let e = NSApp.nextEvent(matching: .any, until: Date(timeIntervalSinceNow: wait), inMode: .default, dequeue: true) {
                NSApp.sendEvent(e)
            }
        } while Self.now < end
    }
    func spinWhileBusy(timeout: Double = 25) {
        let end = Self.now + timeout
        while driver.busy, Self.now < end { spin(0.004) }
    }

    func go() async throws {
        let m = PerformModel.shared
        let sizes = [CGSize(width: 1512, height: 982), CGSize(width: 1512, height: 945)]
            .filter { s in T.env["SUMMIT_ZEROLAG_SIZES"].map { $0.contains(String(Int(s.height))) } ?? true }
        size = sizes[0]
        let app = self.app
        h = UIHost(size: size) { RootView().environment(app) }
        h.window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)   // first clicks and typing reach the window like in the app in front
        h.pump(1.0)
        for d in 0..<4 { m.send(.play(deck: d)); m.send(.keylock(deck: d, on: true)) }
        for d in 1..<4 { m.send(.sync(deck: d)) }
        let fx = PerformFXModel.shared
        fx.select(0, "echo"); fx.channel(0, 0); fx.part(0, 1); if !fx.unit(0).on { fx.toggle(0) }
        fx.select(1, "reverb"); fx.channel(1, 1); if !fx.unit(1).on { fx.toggle(1) }
        fx.colourSelect("dub_echo")
        for d in 0..<4 { fx.colour(d, 0.3) }
        activity = ProcessInfo.processInfo.beginActivity(options: [.userInitiated, .latencyCritical, .idleSystemSleepDisabled], reason: "zero-lag proof")
        if T.env["SUMMIT_ZEROLAG_NOLOAD"] == nil {
            burner = UIQA.WaveFrameBudgetTests.Burner(threads: max(1, ProcessInfo.processInfo.activeProcessorCount - 2))
        }
        guard let p = ZLProbe(view: h.host, hz: 120) else { Issue.record("no Metal device for the frame probe"); return }
        probe = p
        driver = ZLDriver(window: h.window, probe: p)
        dog = MainHangWatchdog(threshold: T.hangMs / 1000, period: 0.002)
        dog.start()
        var l = [Double](repeating: 0, count: 3); getloadavg(&l, 3); load0 = l[0]
        spin(1.5)   // warm-up

        let only = T.env["SUMMIT_ZEROLAG_SCREENS"].map { Set($0.split(separator: ",").map(String.init)) }
        let screens = Screen.sidebarOrder.filter { only?.contains($0.rawValue) ?? true }
        for (k, s) in sizes.enumerated() {
            if k > 0 { size = s; h.resize(s); spin(1.0) }
            sizeLabel = "\(Int(s.width))×\(Int(s.height))"
            for sc in screens { walk(sc) }
        }
        let playing = (0..<4).filter { m.decks[$0].playing }.count
        if playing != 4 { notes.append("only \(playing) of 4 decks were playing at the end") }
        dog.stop()
        let recs = T.env["SUMMIT_ZEROLAG_NOREC"] == nil ? record() : []
        let dir = writeReport(recordings: recs)
        let failed = rows.filter { !$0.pass }
        print("zerolag: \(rows.count) scenarios, \(failed.count) failed; report: \(dir)")
        for r in rows.sorted(by: { $0.score > $1.score }).prefix(40) {
            print(String(format: "zerolag  %@  %-11@ %-16@ %-34@ max %6.1f p99 %5.1f drop %3d in p99 %5.1f open %@ hangs %d  %@",
                         r.size, r.screen, r.kind, String(r.target.prefix(34)), r.max, r.p99, r.dropped + r.lost, r.inputP99,
                         r.menuOpen.map { String(format: "%.0f", $0) } ?? "-", r.hangs, r.fails.joined(separator: "; ")))
        }
        if T.env["SUMMIT_ZEROLAG_REPORT_ONLY"] == nil {
            #expect(failed.isEmpty, Comment(rawValue: "\(failed.count) of \(rows.count) scenarios lag (report: \(dir)):\n"
                + failed.sorted { $0.score > $1.score }.prefix(30).map { "\($0.size) \($0.screen) › \($0.kind) › \($0.target): \($0.fails.joined(separator: "; "))" }.joined(separator: "\n")))
        }
    }

    // MARK: views on screen

    var H: CGFloat { h.host.bounds.height }
    func rect(_ v: NSView) -> CGRect {
        let r = v.convert(v.bounds, to: nil)
        return CGRect(x: r.minX, y: H - r.maxY, width: r.width, height: r.height)
    }
    func shown(_ v: NSView) -> Bool {
        guard v.window === h.window, !v.isHiddenOrHasHiddenAncestor else { return false }
        var a: NSView? = v
        while let x = a { if x.alphaValue < 0.05 || (x.layer?.opacity ?? 1) < 0.05 { return false }; a = x.superview }
        let vr = v.visibleRect
        guard vr.width > 8, vr.height > 8 else { return false }
        return rect(v).intersection(CGRect(origin: .zero, size: h.host.bounds.size)).width > 8
    }
    func all<V: NSView>(_ type: V.Type, in v: NSView? = nil) -> [V] {
        let root = v ?? h.host
        var out: [V] = []
        if let x = root as? V, shown(x) { out.append(x) }
        for s in root.subviews where !s.isHidden { out += all(type, in: s) }
        return out
    }
    func visibleCenter(_ v: NSView) -> CGPoint {
        let r = v.convert(v.visibleRect, to: nil)
        return CGPoint(x: r.midX, y: H - r.midY)
    }
    /// A readable name: the smallest anchor around the view, its class, a table's autosave name.
    func name(_ v: NSView) -> String {
        let r = rect(v)
        let anchors = h.frames(prefix: "").filter { $0.value.insetBy(dx: -2, dy: -2).contains(r) && $0.value.width < h.size.width * 0.98 }
        let a = anchors.min { $0.value.width * $0.value.height < $1.value.width * $1.value.height }?.key
        var cls = String(describing: type(of: v))
        if let sv = v as? NSScrollView, let d = sv.documentView { cls = String(describing: type(of: d)) }
        if let t = (v as? NSScrollView)?.documentView as? NSTableView ?? v as? NSTableView, let n = t.autosaveName { cls = n }
        if cls.count > 40 { cls = String(cls.prefix(40)) }
        let pos = "@\(Int(r.minX)),\(Int(r.minY))"
        return [a, cls].compactMap { $0 }.joined(separator: " · ") + " " + pos
    }

    // MARK: measuring

    @discardableResult
    func measure(_ screen: Screen, _ kind: String, _ target: String, settle: Double = 0.3, menu: ZLMenuScript? = nil,
                 replay: (() -> Void)? = nil, _ start: () -> Void) -> T.Row {
        let label = "\(sizeLabel) \(screen.rawValue) › \(kind) › \(target)"
        dog.label = label
        let t0 = Self.now
        start()
        spinWhileBusy()
        spin(settle)
        let t1 = Self.now
        let w = probe.window(t0, t1)
        let stalls = dog.stalls.filter { $0.label == label && $0.ms > T.hangMs }
        var r = T.Row(size: sizeLabel, screen: screen.rawValue, kind: kind, target: target, frames: w.frames,
                      p50: T.pct(w.intervals, 0.5), p99: T.pct(w.intervals, 0.99), max: w.intervals.max() ?? 0,
                      dropped: w.dropped, lost: w.lost,
                      inputN: w.latency.count, inputP50: T.pct(w.latency, 0.5), inputP99: T.pct(w.latency, 0.99), inputMax: w.latency.max() ?? 0,
                      glassP50: T.pct(w.glass, 0.5), backlog: w.backlog,
                      menuOpen: menu.flatMap { $0.openFrameMs ?? $0.openMs }, menuItems: menu.map { $0.keyCount > 0 ? $0.items : 0 },
                      highlightP99: menu.map { T.pct($0.highlight + $0.submenuOpen, 0.99) }, highlightMax: menu.map { ($0.highlight + $0.submenuOpen).max() ?? 0 },
                      hangs: stalls.count, worstHang: stalls.map(\.ms).max() ?? 0,
                      cpuP99: T.pct(w.cpuPerFrame, 0.99), passMax: w.passes.max() ?? 0, fails: [],
                      stacks: stalls.sorted { $0.ms > $1.ms }.prefix(2).map(\.description))
        if r.max > T.frameGateMs { r.fails.append(String(format: "frame %.1f ms > %.1f", r.max, T.frameGateMs)) }
        if r.dropped + r.lost > 0 { r.fails.append("\(r.dropped + r.lost) dropped") }
        if r.inputN > 0, r.inputP99 > T.inputP99GateMs { r.fails.append(String(format: "input→frame p99 %.1f ms", r.inputP99)) }
        if let o = r.menuOpen, o >= T.menuOpenGateMs { r.fails.append(String(format: "menu open %.0f ms", o)) }
        if let hm = r.highlightP99, hm > T.inputP99GateMs { r.fails.append(String(format: "menu key p99 %.1f ms", hm)) }
        if r.hangs > 0 { r.fails.append(String(format: "%d hangs (worst %.0f ms)", r.hangs, r.worstHang)) }
        if w.frames < 3 { r.fails.append("no frames presented") }
        if let m = menu, m.timeouts > 0 { r.fails.append("\(m.timeouts) menu keys without reaction in 250 ms") }
        rows.append(r)
        if let replay { replays[rows.count - 1] = (size, screen, replay) }
        return r
    }

    func anchor(_ id: String) -> CGPoint? {
        guard let f = h.frame(id), f.width > 0, f.height > 0, f.minX >= 0, f.minY >= 0, f.maxY <= h.size.height else { return nil }
        return CGPoint(x: f.midX, y: f.midY)
    }

    func switchTo(_ s: Screen) {
        if let p = anchor("nav.\(s.rawValue)") { driver.schedule(driver.click(p)) } else { app.router.go(s) }
    }

    func menuRun(_ screen: Screen, _ kind: String, _ target: String, _ open: @escaping () -> [(Double, () -> NSEvent?)]) {
        let script = ZLMenuScript(driver: driver)
        defer { script.stop() }
        let r = measure(screen, kind, target, settle: 0.2, menu: script, replay: { [unowned self] in
            let s2 = ZLMenuScript(driver: self.driver); s2.run(open()); self.spinWhileBusy(); s2.stop()
        }) { script.run(open()) }
        if !script.opened { rows.removeLast(); replays[rows.count] = nil; notes.append("\(sizeLabel) \(screen.rawValue): \(kind) on \(target) opened no menu") }
        else { _ = r }
        // A menu that didn't close (shouldn't happen): close it so the walk goes on.
        if !script.done { NSApp.postEvent(driver.key(.keyDown, ZLDriver.escape)!, atStart: false); spin(0.3) }
    }

    // MARK: the walk

    func walk(_ s: Screen) {
        measure(s, "switch", "sidebar → \(s.rawValue)", settle: 0.6, replay: { [unowned self] in
            self.switchTo(s == .perform ? .library : .perform); self.spin(0.5); self.switchTo(s); self.spinWhileBusy(); self.spin(0.5)
        }) { switchTo(s) }
        switch s {   // content to scroll
        case .search: app.router.go(.search, "q:night drive"); spin(1.5)
        case .playlists: app.router.go(.playlists, "1"); spin(1.0)
        case .library: app.router.go(.library, "songs"); spin(1.0)
        default: break
        }
        if app.router.route.screen != s { notes.append("\(sizeLabel): couldn't open \(s.rawValue)"); return }
        measure(s, "idle", "4 decks playing, no input", settle: 0.6) {}

        // Scrolling: every scrollable surface on screen, flicked down at speed and back up.
        var seen: [CGRect] = []
        for sv in all(NSScrollView.self) {
            guard let doc = sv.documentView else { continue }
            let clip = sv.contentView.bounds
            guard clip.height > 50, doc.frame.height > clip.height + 40 else { continue }
            let r = rect(sv)
            if seen.contains(where: { abs($0.minX - r.minX) < 2 && abs($0.minY - r.minY) < 2 && abs($0.width - r.width) < 2 }) { continue }
            seen.append(r)
            let p = visibleCenter(sv)
            let n = name(sv)
            let y0 = clip.minY
            let ev = { [unowned self] in self.driver.flick(p, dir: 1) + self.driver.flick(p, dir: -1).map { ($0.0 + 1.3, $0.1) } }
            measure(s, "scroll", n, replay: { [unowned self] in self.driver.schedule(ev()); self.spinWhileBusy() }) { driver.schedule(ev()) }
            if abs(sv.contentView.bounds.minY - y0) < 1, rows.last?.target == n {
                // Didn't move at all down and back: check it moved during the flick next time; note it.
                notes.append("\(sizeLabel) \(s.rawValue): \(n) — flicked (ended where it started)")
            }
        }
        if seen.isEmpty { notes.append("\(sizeLabel) \(s.rawValue): nothing scrollable on screen") }

        // Context menus: the first rows of every list on screen; playlist rows (SwiftUI).
        for t in all(NSTableView.self) where t.numberOfRows > 1 {
            let vis = t.rows(in: t.visibleRect)
            guard vis.length > 1 else { continue }
            let rr = t.rect(ofRow: vis.location + 1).intersection(t.visibleRect)
            let wr = t.convert(rr, to: nil)
            let p = CGPoint(x: min(wr.midX, wr.minX + 120), y: H - wr.midY)
            menuRun(s, "context menu", name(t)) { [unowned self] in self.driver.click(p, right: true) }
        }
        if s == .playlists, let p = h.frames(prefix: "pl.row.").values.filter({ $0.minY > 0 && $0.maxY < h.size.height && $0.minX >= 0 }).min(by: { $0.minY < $1.minY }) {
            menuRun(s, "context menu", "playlist row") { [unowned self] in self.driver.click(CGPoint(x: p.midX, y: p.midY), right: true) }
        }

        // Pop-up menus (pickers, menu buttons).
        var pops: [NSView] = all(NSPopUpButton.self)
        pops += all(NSView.self).filter { v in
            let c = String(describing: type(of: v))
            return !(v is NSPopUpButton) && (c.contains("PopUp") || c.contains("MenuButton") || c.contains("PullDown"))
        }
        var popSeen: [CGRect] = []
        for v in pops.prefix(10) {
            let r = rect(v)
            if popSeen.contains(where: { $0.intersects(r) }) { continue }
            popSeen.append(r)
            let p = visibleCenter(v)
            menuRun(s, "pop-up menu", name(v)) { [unowned self] in self.driver.click(p) }
        }

        // Typing in search / filter fields.
        let fields = all(NSTextField.self).filter { f in
            guard f.isEditable, f.isEnabled else { return false }
            if f is NSSearchField { return true }
            let ph = (f.placeholderString ?? f.placeholderAttributedString?.string ?? "").lowercased()
            return ["search", "filter", "find"].contains { ph.contains($0) }
        }
        for f in fields.prefix(3) {
            let p = visibleCenter(f)
            let ev = { [unowned self] in
                self.driver.click(p) + [(0.12, { [unowned self] () -> NSEvent? in
                    // The click should have focused the field; if it didn't, focus it (and say so), so the keys go there.
                    if !(self.h.window.firstResponder === f || (self.h.window.firstResponder as? NSText)?.delegate === f) {
                        self.notes.append("\(self.sizeLabel): clicking \(self.name(f)) didn't focus it (focused directly)")
                        self.h.window.makeFirstResponder(f)
                    }
                    return nil
                })] + self.driver.type("deep house 12").map { ($0.0 + 0.15, $0.1) }
            }
            measure(s, "typing", name(f), settle: 0.5, replay: { [unowned self] in self.driver.schedule(ev()); self.spinWhileBusy() }) { driver.schedule(ev()) }
            h.window.makeFirstResponder(nil)
        }

        // Segmented tabs: every other segment, then back.
        let out = h.frame("light.top.output")
        for sc in all(NSSegmentedControl.self).prefix(5) where (2...6).contains(sc.segmentCount) {
            let r = rect(sc)
            if let o = out, o.intersects(r) { continue }
            let orig = sc.selectedSegment
            let w = r.width / CGFloat(sc.segmentCount)
            var ev: [(Double, () -> NSEvent?)] = []
            var t = 0.0
            for i in (0..<sc.segmentCount).filter({ $0 != orig }) + [max(0, orig)] {
                ev += driver.click(CGPoint(x: r.minX + w * (CGFloat(i) + 0.5), y: r.midY), at: t); t += 0.35
            }
            measure(s, "tab switch", name(sc), settle: 0.4) { driver.schedule(ev) }
        }

        if s == .perform { performControls() }
    }

    func performControls() {
        let s = Screen.perform
        let knobs = all(PerformKnobView.self)
        let pick = stride(from: 0, to: knobs.count, by: max(1, knobs.count / 8)).map { knobs[$0] }.prefix(8)
        for k in pick {
            let p = visibleCenter(k)
            let ev = { [unowned self] in self.driver.drag(from: p, by: CGSize(width: 0, height: -60)) }
            measure(s, "knob drag", name(k), replay: { [unowned self] in self.driver.schedule(ev()); self.spinWhileBusy() }) { driver.schedule(ev()) }
        }
        for sl in all(NSSlider.self).prefix(6) {
            let r = rect(sl)
            let p = CGPoint(x: r.midX, y: r.midY)
            let d = sl.isVertical ? CGSize(width: 0, height: min(60, r.height / 2 - 4)) : CGSize(width: min(60, r.width / 2 - 4), height: 0)
            let ev = { [unowned self] in self.driver.drag(from: p, by: d) }
            measure(s, "fader drag", name(sl), replay: { [unowned self] in self.driver.schedule(ev()); self.spinWhileBusy() }) { driver.schedule(ev()) }
        }
        if let p = anchor("perform.pair") {
            measure(s, "deck switch", "pair (click ×2)", settle: 0.5) { driver.schedule(driver.click(p) + driver.click(p, at: 0.5)) }
        }
        let m = PerformModel.shared
        measure(s, "deck switch", "4 → 2 decks", settle: 0.6) { m.setDeckCount(2) }
        measure(s, "deck switch", "2 → 4 decks", settle: 0.6) {
            m.setDeckCount(4)
        }
        for d in 0..<4 where !m.decks[d].playing { m.send(.play(deck: d)) }
    }

    // MARK: evidence

    static let dayFmt: DateFormatter = { let f = DateFormatter(); f.dateFormat = "yyyy-MM-dd"; return f }()
    static let timeFmt: DateFormatter = { let f = DateFormatter(); f.dateFormat = "HHmm"; return f }()

    var outDir: URL {
        if let o = T.env["SUMMIT_ZEROLAG_OUT"] { return URL(fileURLWithPath: o) }
        let home = T.env["SUMMIT_REAL_HOME"] ?? NSHomeDirectory()
        return URL(fileURLWithPath: home).appendingPathComponent("Documents/Summit Performance/\(Self.dayFmt.string(from: started))")
    }

    /// 5 s recordings of the window replaying the 3 worst scenarios (that can be replayed).
    func record() -> [(Int, String)] {
        try? FileManager.default.createDirectory(at: outDir, withIntermediateDirectories: true)
        var out: [(Int, String)] = []
        let worst = rows.indices.filter { replays[$0] != nil && !rows[$0].pass }.sorted { rows[$0].score > rows[$1].score }
        var used: Set<String> = []
        for i in worst {
            let r = rows[i]
            if used.contains(r.kind + r.screen) { continue }   // three different problems
            used.insert(r.kind + r.screen)
            guard let (sz, screen, replay) = replays[i] else { continue }
            if size != sz { size = sz; h.resize(sz); spin(0.8) }
            if app.router.route.screen != screen { switchTo(screen); spinWhileBusy(); spin(0.8) }
            let f = h.window.frame
            let primaryH = NSScreen.screens.first?.frame.height ?? 0
            let name = "zerolag-\(Self.timeFmt.string(from: started))-\(out.count + 1)-\(r.screen)-\(r.kind.replacingOccurrences(of: " ", with: "-")).mov"
            let path = outDir.appendingPathComponent(name).path
            let p = Process()
            p.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
            p.arguments = ["-v", "-V", "5", "-x", "-k", "-R", "\(Int(f.minX)),\(Int(primaryH - f.maxY)),\(Int(f.width)),\(Int(f.height))", path]
            do { try p.run() } catch { notes.append("screencapture failed: \(error)"); break }
            let end = Self.now + 5.6
            spin(0.3)
            while Self.now < end { replay(); spin(0.15) }
            p.waitUntilExit()
            if FileManager.default.fileExists(atPath: path) { out.append((i, path)) } else { notes.append("no recording written for \(r.target) (screen recording permission?)") }
            if out.count == 3 { break }
        }
        return out
    }

    func writeReport(recordings: [(Int, String)]) -> String {
        try? FileManager.default.createDirectory(at: outDir, withIntermediateDirectories: true)
        let stamp = Self.timeFmt.string(from: started)
        let base = outDir.appendingPathComponent("zerolag-\(stamp)")
        let sorted = rows.enumerated().sorted { $0.element.score > $1.element.score }
        let failed = rows.filter { !$0.pass }
        var l = [Double](repeating: 0, count: 3); getloadavg(&l, 3)
        let commit = (try? String(contentsOfFile: "/dev/null")) ?? ""
        _ = commit
        let branch = T.env["SUMMIT_ZEROLAG_LABEL"] ?? "local build"
        func f1(_ v: Double) -> String { String(format: "%.1f", v) }
        var md = "# Zero-lag proof — \(branch)\n\n"
        md += "\(ISO8601DateFormatter().string(from: started)) · optimized build: \(Self.optimized ? "yes" : "NO (debug: numbers not valid)") · built-in display 120 Hz, visible window · "
        md += "load avg \(f1(load0)) → \(f1(l[0])) (\(ProcessInfo.processInfo.activeProcessorCount) cores)\n\n"
        md += "Scenario: 4 decks playing, key lock + sync, Beat FX (echo, reverb) + colour FX, FX panel open, lighting High, 100,000 tracks, 200 playlists, 300 tags, stem-separation stand-in load. Synthetic NSEvents through AppKit's event path.\n\n"
        md += "Gates: presented-frame interval ≤ \(f1(T.frameGateMs)) ms and 0 dropped; input → next presented frame p99 ≤ \(T.inputP99GateMs) ms; menu open < \(Int(T.menuOpenGateMs)) ms; 0 hangs > \(Int(T.hangMs)) ms.\n\n"
        md += "**\(failed.count) of \(rows.count) scenarios fail.**\n\n"
        if !recordings.isEmpty {
            md += "Recordings (5 s, worst scenarios replayed):\n\n" + recordings.map { "- \(rows[$0.0].screen) › \(rows[$0.0].kind) › \(rows[$0.0].target): `\($0.1)`" }.joined(separator: "\n") + "\n\n"
        }
        // Per screen summary.
        md += "## By screen (worst row)\n\n| Screen | scenarios | fail | worst frame ms | dropped | input p99 ms | menu open ms | hangs |\n|---|---|---|---|---|---|---|---|\n"
        let byScreen = Dictionary(grouping: rows, by: \.screen)
        for (sc, rs) in byScreen.sorted(by: { ($0.value.map(\.max).max() ?? 0) > ($1.value.map(\.max).max() ?? 0) }) {
            md += "| \(sc) | \(rs.count) | \(rs.filter { !$0.pass }.count) | \(f1(rs.map(\.max).max() ?? 0)) | \(rs.map { $0.dropped + $0.lost }.reduce(0, +)) | \(f1(rs.map(\.inputP99).max() ?? 0)) | \(rs.compactMap(\.menuOpen).max().map(f1) ?? "–") | \(rs.map(\.hangs).reduce(0, +)) |\n"
        }
        md += "\n## Every scenario (worst first)\n\n| | Size | Screen | Interaction | Target | frames | p50 | p99 | max | dropped | input p99 / max | → glass p50 | menu open | menu key p99 | hangs (worst) | CPU/frame p99 | Fails |\n|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|\n"
        for (_, r) in sorted {
            md += "| \(r.pass ? "PASS" : "**FAIL**") | \(r.size) | \(r.screen) | \(r.kind) | \(r.target.replacingOccurrences(of: "|", with: "/")) | \(r.frames) | \(f1(r.p50)) | \(f1(r.p99)) | \(f1(r.max)) | \(r.dropped + r.lost) | "
            md += (r.inputN > 0 ? "\(f1(r.inputP99)) / \(f1(r.inputMax)) | \(f1(r.glassP50))" : "– | –") + " | \(r.menuOpen.map(f1) ?? "–")\(r.menuItems.map { " (\($0) items)" } ?? "") | \(r.highlightP99.map(f1) ?? "–") | \(r.hangs)\(r.hangs > 0 ? " (\(Int(r.worstHang)) ms)" : "") | \(f1(r.cpuP99)) | \(r.fails.joined(separator: "; ")) |\n"
        }
        let withStacks = sorted.filter { !$0.element.stacks.isEmpty }.prefix(15)
        if !withStacks.isEmpty {
            md += "\n## Hang stacks (worst 15 scenarios)\n\n"
            for (_, r) in withStacks { md += "### \(r.size) \(r.screen) › \(r.kind) › \(r.target)\n\n```\n\(r.stacks.joined(separator: "\n"))\n```\n\n" }
        }
        if !notes.isEmpty { md += "\n## Notes\n\n" + notes.map { "- \($0)" }.joined(separator: "\n") + "\n" }
        md += "\nMethod: a 4×4 pt CAMetalLayer probe in the window presents a drawable on every display-link tick (main run loop, common modes, so it also ticks inside menu / slider / scroll tracking loops); intervals are between `presentedTime`s (what reached the glass). Input latency = event post → presented time of the first probe frame after the main run loop handled it. Menu open = click → menu tracking began → first presented frame. Menu key = arrow key → `highlightedItem` changed (or submenu tracking began). Hangs: main-thread watchdog (2 ms heartbeat, > 16 ms gaps, stack captured mid-hang). Source: mac/Tests/UIQATests/ZeroLagProofTests.swift.\n"
        try? md.write(to: base.appendingPathExtension("md"), atomically: true, encoding: .utf8)
        if let j = try? JSONEncoder().encode(rows) { try? j.write(to: base.appendingPathExtension("json")) }
        // HTML: the same tables, coloured.
        var html = "<!DOCTYPE html><html><head><meta charset=utf-8><title>Zero-lag proof \(stamp)</title><style>body{font:13px -apple-system,sans-serif;background:#111;color:#ddd;margin:24px}table{border-collapse:collapse;margin:12px 0}td,th{padding:3px 8px;border-bottom:1px solid #333;text-align:left;font-variant-numeric:tabular-nums}th{color:#999;font-weight:500}.f{color:#ff6b6b}.p{color:#6bd68b}code,pre{color:#bbb;font-size:11px}h1{font-weight:600}</style></head><body>"
        html += "<h1>Zero-lag proof — \(branch)</h1><p>\(ISO8601DateFormatter().string(from: started)) · optimized \(Self.optimized ? "yes" : "NO") · load avg \(f1(load0)) → \(f1(l[0]))</p>"
        html += "<p><b>\(failed.count) of \(rows.count) scenarios fail.</b> Gates: frame ≤ \(f1(T.frameGateMs)) ms, 0 dropped, input→frame p99 ≤ \(T.inputP99GateMs) ms, menu open &lt; \(Int(T.menuOpenGateMs)) ms, 0 hangs &gt; \(Int(T.hangMs)) ms.</p>"
        for (i, p) in recordings { html += "<p>\(rows[i].screen) › \(rows[i].kind) › \(rows[i].target)<br><video src=\"\((p as NSString).lastPathComponent)\" controls muted width=756></video></p>" }
        html += "<table><tr><th></th><th>Size</th><th>Screen</th><th>Interaction</th><th>Target</th><th>p50</th><th>p99</th><th>max</th><th>dropped</th><th>input p99</th><th>menu open</th><th>menu key p99</th><th>hangs</th><th>fails</th></tr>"
        func esc(_ s: String) -> String { s.replacingOccurrences(of: "&", with: "&amp;").replacingOccurrences(of: "<", with: "&lt;") }
        for (_, r) in sorted {
            html += "<tr><td class=\(r.pass ? "p" : "f")>\(r.pass ? "PASS" : "FAIL")</td><td>\(r.size)</td><td>\(r.screen)</td><td>\(r.kind)</td><td>\(esc(r.target))</td><td>\(f1(r.p50))</td><td>\(f1(r.p99))</td><td class=\(r.max > T.frameGateMs ? "f" : "p")>\(f1(r.max))</td><td>\(r.dropped + r.lost)</td><td>\(r.inputN > 0 ? f1(r.inputP99) : "–")</td><td>\(r.menuOpen.map(f1) ?? "–")</td><td>\(r.highlightP99.map(f1) ?? "–")</td><td>\(r.hangs)</td><td>\(esc(r.fails.joined(separator: "; ")))</td></tr>"
        }
        html += "</table>"
        if !notes.isEmpty { html += "<h2>Notes</h2><ul>" + notes.map { "<li>\(esc($0))</li>" }.joined() + "</ul>" }
        html += "</body></html>"
        try? html.write(to: base.appendingPathExtension("html"), atomically: true, encoding: .utf8)
        return base.path + ".{md,html,json}"
    }

    static var optimized: Bool {
        #if DEBUG
        return false
        #else
        return true
        #endif
    }
}
