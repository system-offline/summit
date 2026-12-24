import AppKit
import QuartzCore
import SwiftUI
import SummitUI
import Testing
import SummitObjC
@testable import Summit

/// [akdecks] Perform's deck panels, mixer and screen container in AppKit (user decision 2026-12-20: the hot UI is
/// AppKit + Metal/CALayer, look and behaviour identical).
/// - `shots`: PNGs of Perform at the user's full-screen sizes (1512×982, 1512×945), 2 and 4 decks loaded, one deck
///   playing and looping (`PERFORM_AK_SHOTS=<dir>`; before / after evidence, viewed at 100 %).
/// - `deckAreaHasNoSwiftUI`: with 4 decks playing and every knob / fader sweeping, no SwiftUI body in the deck / mixer
///   area (BodyProbe by file) and no deck-panel layout work per frame.
extension UIQA {
@MainActor @Suite(.serialized) struct PerformAppKitTests {
    static func decks(_ h: UIHost) -> [PKDeckView] {
        func find(_ v: NSView) -> [PKDeckView] { (v as? PKDeckView).map { [$0] } ?? v.subviews.flatMap(find) }
        return h.window.contentView.map(find) ?? []
    }
    static let sizes = [CGSize(width: 1512, height: 982), CGSize(width: 1512, height: 945)]

    @Test func shots() async throws {
        guard let dir = ProcessInfo.processInfo.environment["PERFORM_AK_SHOTS"] else { return }
        try await SharedStateGate.run {
        try await PerformLayoutTests.withDefaults {
        UIQAEnv.setUp()
            SummitFonts.register()   // the app's fonts (UIQA runs on fallbacks otherwise)
        try? FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
        let m = PerformModel.shared
        defer { m.deckCount = 2 }
        for decks in [2, 4, 6] {
            m.deckCount = decks
            try await PerformLayoutTests.load(decks)
            for size in Self.sizes {
                let app = AppModel(route: Route(.perform), snapshot: true)
                app.library.apply(try UIQALibrary.payload())
                let h = UIHost(size: size) { RootView().environment(app) }
                await Task.yield()
                h.pump(1.0)
                print("[pkstate] \(decks)d \(Int(size.height)) status \((0..<decks).map { "\(m.decks[$0].status)" }) driving \(m.isDriving) audio \(m.audioOn) runs \(PKObservation.runs) views \(Self.decks(h).map { "\($0.d):\($0.s.loaded)" })")
                h.savePNG("\(dir)/perform-\(Int(size.width))x\(Int(size.height))-\(decks)decks.png")
                let ids = ["perfmix.panel.0", "perfmix.top.0", "perfmix.panel.1", "perf.deck.0", "perf.deck.1", "perf.play.0", "perf.sync.0", "perfctl.keylock.0",
                           "perfctl.range.0", "perf.master.0", "perf.grid.0", "perf.pad.0.0", "perf.pad.0.7", "perfrow.loops.0", "perf.jump.back.0",
                           "perf.stems.0", "perf.hi.0", "perf.hi.1", "perfrow.decks.0", "perfrow.decks.1", "perf.fidelity.0", "perf.more.0", "perf.fidelity.master"]
                for id in ids { if let f = h.frame(id) { print("[pkframe] \(decks)d \(Int(size.height)) \(id) \(f.minX) \(f.minY) \(f.width) \(f.height)") } }
                h.close()
            }
        }
        }
        }
    }
}
}

extension UIQA.PerformAppKitTests {
    /// Calibration aid: SwiftUI Text sizes vs the AppKit kit's measurements (prints only).
    @Test func textMetrics() async throws {
        guard ProcessInfo.processInfo.environment["PK_METRICS"] != nil else { return }
        UIQAEnv.setUp()
        SummitFonts.register()
        func sw(_ t: some View) -> CGSize { NSHostingView(rootView: t.fixedSize()).fittingSize }
        let cases: [(String, Font, NSFont, CGFloat)] = [
            ("BLEND", Typo.label(10), PKFont.label(10), 1.2), ("SYNC", Typo.label(10), PKFont.label(10), 1),
            ("KEY LOCK", Typo.label(10), PKFont.label(10), 1), ("HOT CUES", Typo.label(9), PKFont.label(9), 1.2),
            ("Test track 0", Typo.body(13, .semibold), PKFont.body(13, .semibold), 0), ("Artist 0", Typo.body(11.5), PKFont.body(11.5), 0),
            ("1A", Typo.mono(13), PKFont.mono(13), 0), ("A", Typo.display(15), PKFont.display(15), 0), ("HI", Typo.label(9), PKFont.label(9), 1),
            ("Maps you learn or import are saved here. Drop", Typo.body(10.5), PKFont.body(10.5), 0),
            ("Hercules DJControl MIX", Typo.body(11.5, .medium), PKFont.body(11.5, .medium), 0),
            ("No MIDI controller found. Plug one in over USB,", Typo.body(11), PKFont.body(11), 0),
            ("MASTER", Typo.label(9), PKFont.label(9), 1), ("PHONES", Typo.label(9), PKFont.label(9), 1), ("CUE MIX", Typo.label(9), PKFont.label(9), 1),
        ]
        let probe = "Maps you learn or import are saved here. Drop"
        for sz in [8.5, 9, 9.25, 9.5, 9.75, 10, 10.5, 11.5, 12.5, 13.5, 14.5] as [CGFloat] {
            let sb = sw(Text(probe).font(Typo.body(sz))).width, sl = sw(Text(probe).font(Typo.label(sz))).width, sm = sw(Text(probe).font(Typo.mono(sz))).width
            let kb = PKFont.width(probe, PKFont.body(sz)), kl = PKFont.width(probe, PKFont.label(sz)), km = PKFont.width(probe, PKFont.mono(sz))
            print("[pkmetrics] size \(sz): body swiftui \(sb) kit \(kb) · label \(sl) kit \(kl) · mono \(sm) kit \(km)")
        }
        for (s, f, nf, k) in cases {
            let a = sw(Text(s).font(f).tracking(k))
            for key in [NSAttributedString.Key.kern, .tracking] where k != 0 {
                let tf = NSTextField(labelWithAttributedString: NSAttributedString(string: s, attributes: [.font: nf, key: k]))
                let img = NSImage(size: NSSize(width: 200, height: 30), flipped: false) { r in
                    NSAttributedString(string: s, attributes: [.font: nf, key: k, .foregroundColor: NSColor.white]).draw(at: .zero); return true }
                _ = img
                print("[pkmetrics]   \(key.rawValue): field \(tf.fittingSize.width) cell \(tf.cell!.cellSize.width) attr \(NSAttributedString(string: s, attributes: [.font: nf, key: k]).size().width)")
            }
            print("[pkmetrics] \(s): swiftui \(a.width)×\(a.height) kit \(PKFont.width(s, nf, kern: k))×\(PKFont.lineHeight(nf)) font \(nf.fontName) \(nf.fontDescriptor.object(forKey: .variation) ?? "-")")
        }
    }
}

extension UIQA.PerformAppKitTests {
    @Test func observationRefreshes() async throws {
        try await SharedStateGate.run {
            let m = PerformModel.shared
            var seen: [Int] = []
            let o = PKObservation { seen.append(m.deckCount) }
            for _ in 0..<5 { RunLoop.main.run(until: Date().addingTimeInterval(0.02)) }
            m.deckCount = 4
            for _ in 0..<5 { RunLoop.main.run(until: Date().addingTimeInterval(0.02)) }
            m.deckCount = 2
            for _ in 0..<5 { RunLoop.main.run(until: Date().addingTimeInterval(0.02)) }
            print("[pkobs] \(seen)")
            #expect(seen == [2, 4, 2])
            o.cancel()
        }
    }
}

extension UIQA.PerformAppKitTests {
    /// Diagnostic (PK_SWITCH_DIAG=1): what showing Perform (from Library) costs, and which SwiftUI bodies run.
    @Test func screenSwitchDiag() async throws {
        guard ProcessInfo.processInfo.environment["PK_SWITCH_DIAG"] != nil else { return }
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let a = AppModel(route: Route(.perform), snapshot: true)
            a.library.apply(try UIQALibrary.payload())
            let h = UIHost(size: UIHost.fullScreen1512) { RootView().environment(a) }
            defer { h.close() }
            h.pump(1.5)
            // PK_SWITCH_TO=<screen> (default perform)
            let to = ProcessInfo.processInfo.environment["PK_SWITCH_TO"].flatMap { Screen(rawValue: $0) } ?? .perform
            a.router.go(to); h.pump(1.0)
            if let out = ProcessInfo.processInfo.environment["PK_SWITCH_SAMPLE"] {
                let p = Process()
                p.executableURL = URL(fileURLWithPath: "/usr/bin/sample")
                p.arguments = ["\(getpid())", "6", "-f", out]
                try p.run()
                let end = Date().addingTimeInterval(7)
                while Date() < end { a.router.go(.settings); h.pump(0.05); a.router.go(to); h.pump(0.05) }
            }
            for _ in 0..<3 {
                a.router.go(.settings); h.pump(0.8)
                BodyProbe.on = true; BodyProbe.reset()
                let t0 = CACurrentMediaTime()
                a.router.go(to)
                var parts: [String] = []
                var t = CACurrentMediaTime()
                func lap(_ n: String) { let x = CACurrentMediaTime(); parts.append("\(n) \(String(format: "%.1f", (x - t) * 1000))"); t = x }
                lap("go")
                for _ in 0..<3 {
                    RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.001)); lap("run")
                    h.host.layoutSubtreeIfNeeded(); lap("layout")
                    h.window.displayIfNeeded(); lap("display")
                    CATransaction.flush(); lap("flush")
                }
                let ms = (CACurrentMediaTime() - t0) * 1000
                print("[pkswitch] parts: \(parts.joined(separator: ", ")) | PKScreen layout \(PKScreenView.lastLayoutMs) ms")
                BodyProbe.on = false
                print("[pkswitch] \(Int(ms)) ms, \(BodyProbe.total) bodies\n\(BodyProbe.report(limit: 25))")
                h.pump(0.8)
            }
        }
    }
}

extension UIQA.PerformAppKitTests {
    /// Diagnostic (PK_DS_DIAG=1, PK_DS_SAMPLE=<file>): 2 ⇄ 4 decks with ZeroLagProofTests' 100k-track library.
    @Test func deckSwitchBigDiag() async throws {
        guard ProcessInfo.processInfo.environment["PK_DS_DIAG"] != nil else { return }
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            PerformModel.shared.deckCount = 4
            try await UIQA.PerformLayoutTests.load(4)
            UserDefaults.standard.set(true, forKey: "perform.fx.open")
            if ProcessInfo.processInfo.environment["PK_DS_LIGHTS"] != nil { LightEnergy.shared.set(.high) }
            defer { LightEnergy.shared.set(.off) }
            let a = AppModel(route: Route(.perform), snapshot: true)
            await a.library.applyBuildingOffMain(try ZLRun.payload())
            let h = UIHost(size: UIHost.fullScreen1512) { RootView().environment(a) }
            defer { h.close(); PerformModel.shared.deckCount = 2 }
            h.pump(2)
            let m = PerformModel.shared
            m.startAudio()
            for d in 0..<4 where !m.decks[d].playing { m.send(.play(deck: d)) }
            defer { for d in 0..<4 where m.decks[d].playing { m.togglePlay(d) } }
            h.pump(1)
            if let v = ProcessInfo.processInfo.environment["PK_DS_VISIT"] {   // screens kept alive behind Perform
                for s in v.split(separator: ",") { if let sc = Screen(rawValue: String(s)) { a.router.go(sc); h.pump(1) } }
                a.router.go(.perform); h.pump(1)
            }
            if let out = ProcessInfo.processInfo.environment["PK_DS_SAMPLE"] {
                let pr = Process()
                pr.executableURL = URL(fileURLWithPath: "/usr/bin/sample")
                pr.arguments = ["\(getpid())", "6", "-f", out]
                try pr.run()
                let end = Date().addingTimeInterval(7)
                var n = 4
                while Date() < end { _ = UIQA.DeckSwitchTests.switchTime(h, to: n); n = 6 - n; h.pump(0.02) }
            }
            var t: [Int] = []
            for n in [4, 2, 4, 2] {
                BodyProbe.on = true; BodyProbe.reset()
                t.append(Int(UIQA.DeckSwitchTests.switchTime(h, to: n) * 1000))
                BodyProbe.on = false
                print("[pkds] →\(n) \(t.last!) ms, \(BodyProbe.total) bodies\n\(BodyProbe.report(limit: 20))")
                h.pump(0.4)
            }
            print("[pkds] big library: \(t) ms")
            _ = m
        }
    }
}

extension UIQA.PerformAppKitTests {
    /// [akdecks] `Typo.swiftUISize` is the size SwiftUI's `.custom(_:size:)` really draws at: measured here against
    /// SwiftUI Text for x.25 / x.5 / x.75 sizes (a size that lands on a whole point draws exactly as that point size).
    @Test func swiftUISizeMatchesSwiftUIText() async throws {
        UIQAEnv.setUp()
        SummitFonts.register()
        let probe = "Maps you learn or import are saved here. Drop 0123456789"
        func w(_ f: Font) -> CGFloat { NSHostingView(rootView: Text(probe).font(f).fixedSize()).fittingSize.width }
        var rows: [String] = []
        for base in 8...15 {
            for frac in [0.25, 0.5, 0.75] as [CGFloat] {
                let s = CGFloat(base) + frac
                for (family, font) in [("Inter", { (x: CGFloat) in Font.custom("Inter", size: x) }), ("Exo 2", { (x: CGFloat) in Font.custom("Exo 2", size: x) })] {
                    let ws = w(font(s)), lo = w(font(floor(s))), hi = w(font(ceil(s)))
                    let snapped: CGFloat? = abs(ws - lo) < 0.01 ? floor(s) : abs(ws - hi) < 0.01 ? ceil(s) : nil
                    rows.append("\(family) \(s) → \(snapped.map { "\($0)" } ?? "not snapped") (\(ws) vs \(lo) / \(hi))")
                    if let snapped { #expect(Typo.swiftUISize(s) == snapped, "\(family) \(s): SwiftUI draws at \(snapped), Typo says \(Typo.swiftUISize(s))") }
                }
            }
        }
        print("[swiftuisize]\n" + rows.joined(separator: "\n"))
    }
}
