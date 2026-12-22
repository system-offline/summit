import AppKit
import Foundation
import PerformEngine
import SummitKit
import SwiftUI
import Testing
@testable import Summit

/// [swperf] Playing a set on Perform: nothing cuts the music by one click, the browse knob keeps its row on screen, the
/// section countdown, Next (feeling, then groove, then tempo / key) and the played-tonight marks.
extension UIQA {
@MainActor @Suite(.serialized) struct PerformSetTests {
    static func onScreen(_ body: (UIHost, AppModel, PerformModel) async throws -> Void) async throws {
        try await SharedStateGate.run {
            try await PerformLayoutTests.withDefaults {
                UIQAEnv.setUp()
                try await PerformLayoutTests.load(2)
                let app = AppModel(route: Route(.perform), snapshot: true)
                app.library.apply(try UIQALibrary.payload(count: 200))
                let h = UIHost(size: UIHost.fullScreen1512) { RootView().environment(app) }
                defer { h.close() }
                h.pump(1)
                let m = PerformModel.shared
                defer { for d in 0..<PerformModel.maxDecks where m.decks[d].playing { m.togglePlay(d) }; h.pump(0.2) }
                try await body(h, app, m)
            }
        }
    }

    static func find<T: NSView>(_ v: NSView?, _ t: T.Type) -> [T] {
        guard let v else { return [] }
        return (v as? T).map { [$0] } ?? v.subviews.flatMap { find($0, t) }
    }

    @Test func ejectButtonAndStopAudioDontCutTheMusic() async throws {
        try await Self.onScreen { h, _, m in
            m.togglePlay(0); h.pump(0.3)
            #expect(m.decks[0].playing)
            m.ejectButton(0); h.pump(0.3)
            #expect(m.decks[0].loaded && m.decks[0].playing, "eject cut a playing deck")

            let head = try #require(Self.find(h.window.contentView, PKHeaderView.self).first)
            #expect(m.audioOn)
            head.audioPressed()
            #expect(head.stopArmed && m.audioOn && m.decks[0].playing, "one press stopped the music")
            h.pump(3.3)
            #expect(!head.stopArmed, "the question never went away")
            m.togglePlay(0); h.pump(0.3)
            m.ejectButton(0); h.pump(0.3)
            #expect(!m.decks[0].loaded, "a paused deck ejects at once")
        }
    }

    @Test func theDeckOfferedInsteadIsFree() async throws {
        try await Self.onScreen { h, _, m in
            m.togglePlay(0); h.pump(0.3)
            #expect(m.freeDeck(otherThan: 0) == 1)
            m.togglePlay(1); h.pump(0.3)
            #expect(m.freeDeck(otherThan: 0) == nil, "offered a playing deck")
            #expect(!PerfS.deckPlaying(0, free: nil).contains("onto deck"))
        }
    }

    @Test func deletedMemoryCueComesBackWithUndo() async throws {
        // Read back at 4 Hz through a main-actor hop, which a synchronous pump would hold up.
        func settle() async throws { try await Task.sleep(for: .milliseconds(900)) }
        try await Self.onScreen { _, app, m in
            m.memoryCue(0); try await settle()
            let before = m.decks[0].memoryCues
            let t = try #require(before.first)
            m.deleteMemoryCue(0, at: t); try await settle()
            #expect(m.decks[0].memoryCues.count == before.count - 1)
            #expect(app.toasts.current?.actionTitle != nil, "no Undo offered")
            app.toasts.runAction(); try await settle()
            #expect(m.decks[0].memoryCues == before)
            m.deleteMemoryCue(0, at: t); try await settle()
        }
    }

    @Test func browseKnobKeepsItsRowOnScreen() async throws {
        try await Self.onScreen { h, _, _ in
            let pane = try #require(PerformBrowserPaneView.current)
            pane.state.source = .all; h.pump(0.4)
            let t = try #require(PerformLayoutTests.browserTable(h))
            for r in [60, 61, 150, 3] {
                pane.reveal(pane.shownRowIDs[r]); h.pump(0.05)
                let vis = t.rows(in: t.visibleRect)
                #expect(NSLocationInRange(r, vis), "row \(r) is off screen (\(vis))")
            }
        }
    }

    @Test func headerFitsWithNext() async throws {
        for size in [UIHost.fullScreen1512, CGSize(width: 1512, height: 945)] {
            try await SharedStateGate.run {
                try await PerformLayoutTests.withDefaults {
                    UIQAEnv.setUp()
                    try await PerformLayoutTests.load(2)
                    let app = AppModel(route: Route(.perform), snapshot: true)
                    app.library.apply(try UIQALibrary.payload())
                    let h = UIHost(size: size) { RootView().environment(app) }
                    defer { h.close() }
                    h.pump(1)
                    PerformLayoutTests.checkHeader(h, "next \(size)", labels: true)
                    #expect((h.frame("br.next")?.width ?? 0) >= 50)
                }
            }
        }
    }

    // MARK: rules

    @Test func countdownCountsBarsThenBeatsAndIsCheap() {
        let t = PerformSectionTimeline([.init(start: 0, end: 16, kind: "intro"), .init(start: 16, end: 32, kind: "break"),
                                        .init(start: 32, end: 48, kind: "break"), .init(start: 48, end: 80, kind: "drop")])
        #expect(t.sections.count == 3, "neighbours of one kind are one section")
        let c = PerformSectionCountdown(); c.timeline = t
        #expect(c.text(at: 32, bpm: 120).0 == "BREAK · DROP in 8 bars")
        #expect(c.text(at: 46.5, bpm: 120).0 == "BREAK · DROP in 3 beats")
        #expect(c.text(at: 47.6, bpm: 120).0 == "BREAK · DROP in 1 beat")
        #expect(c.text(at: 48, bpm: 120).0 == "DROP · ends in 16 bars")
        #expect(c.text(at: .nan, bpm: 120).0.isEmpty && c.text(at: 10, bpm: nil).0.isEmpty)

        // 32 s at 120 Hz: a string a bar (and a beat in the last bar), not a string a frame.
        let run = PerformSectionCountdown(); run.timeline = t
        let t0 = CFAbsoluteTimeGetCurrent()
        for f in 0..<3840 { _ = run.text(at: 16 + Double(f) / 120, bpm: 120) }
        let us = (CFAbsoluteTimeGetCurrent() - t0) / 3840 * 1e6
        print("[swperf] countdown \(String(format: "%.2f", us)) us a frame, \(run.builds) strings in 3840 frames")
        #expect(run.builds <= 20)
        #expect(us < 20)
    }

    @Test func nextRanksFeelingThenGrooveThenTempo() throws {
        let cats = [TagCategory(id: 1, name: "Sound"), TagCategory(id: 2, name: "Groove"), TagCategory(id: 3, name: "Genre")]
        let info = [10: TagInfo(id: 10, category: 1, name: "Blue"), 20: TagInfo(id: 20, category: 2, name: "Driving"), 30: TagInfo(id: 30, category: 3, name: "House")]
        let snap = TagSnapshot(confirmed: ["t0": [10, 20, 30], "t1": [20], "t2": [10], "t3": [30], "t4": [10, 20], "t5": [10, 20]], byID: info, categories: cats)
        let ts = try UIQALibrary.payload().tracks
        let q = PerformNextQuery(refID: "t0", refTitle: "", match: nil, tags: snap, partners: ["t9"], skip: ["t5"])
        // Paired, both, feeling, groove. Genre alone (t3), untagged tracks, the track itself and a played one stay out.
        #expect(PerformNextRank.rank(ts, q).map(\.id) == ["t9", "t4", "t2", "t1"])
    }

    @Test func playedAfterThirtySecondsHeard() {
        var now = 1000.0
        let p = PerformPlayed(persists: false, clock: { now })
        for _ in 0..<116 { p.tick(["a"], seconds: 0.25) }
        #expect(p.at.isEmpty, "29 s is a preview")
        for _ in 0..<4 { p.tick(["a"], seconds: 0.25) }
        p.tick(["b"], seconds: 4000)   // the Mac slept
        #expect(Set(p.at.keys) == ["a"])
        now = 2000
        p.forget(["a"])
        #expect(p.at.isEmpty)
    }

    @Test func fxFreeTimeKeepsTheBeatLength() {
        var s = FXUnitState.off   // off: the engine reports 0 ms
        #expect(PerformFXModel.freeMs(s, heard: 124) == 250, "1/2 beat at the unit's 120 BPM")
        s.bpm = 0
        #expect(PerformFXModel.freeMs(s, heard: 125) == 240)
        s.time_ms = 333.4
        #expect(PerformFXModel.freeMs(s, heard: 125) == 333)
        #expect(!PerformFXS.clock(120, 0, false).contains("no beat grid"))
    }
}
}
