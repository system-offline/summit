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
        try? FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
        let m = PerformModel.shared
        defer { m.deckCount = 2 }
        for decks in [2, 4] {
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
        ]
        for (s, f, nf, k) in cases {
            let a = sw(Text(s).font(f).tracking(k))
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
