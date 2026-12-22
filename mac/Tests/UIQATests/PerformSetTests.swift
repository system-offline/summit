import AppKit
import AVFoundation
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

    /// SWPERF_SHOTS=<dir>: saves the states the snapshots don't show.
    static func shot(_ h: UIHost, _ name: String) {
        guard let dir = ProcessInfo.processInfo.environment["SWPERF_SHOTS"] else { return }
        h.savePNG("\(dir)/\(name).png")
    }

    /// Four-bar sections over the 90 s test track.
    static func sections() -> PerformSectionTimeline {
        PerformSectionTimeline((0..<11).map { .init(start: Double($0) * 8, end: Double($0 + 1) * 8, kind: ["intro", "build", "drop", "break"][$0 % 4]) })
    }

    // MARK: loops

    @Test func countdownHoldsWhileLoopingAndResumes() async throws {
        try await Self.onScreen { h, _, m in
            let deck = try #require(Self.find(h.window.contentView, PKDeckView.self).first { $0.d == 0 })
            m.jump(0, to: 1); h.pump(0.3)
            PerformSectionStore.shared.store("t0", Self.sections()); h.pump(0.3)
            let c = deck.countdown
            #expect(c.current.hasPrefix("INTRO · BUILD in"), "\(c.current)")
            @MainActor func live() -> String {
                let t = PerformSectionCountdown(); t.timeline = Self.sections()
                return t.text(at: m.playhead[0], bpm: m.decks[0].bpm).0
            }
            for slip in [false, true] {
                try m.engine?.send(json: #"{"type":"slip","deck":0,"on":\#(slip)}"#)
                m.jump(0, to: 1); h.pump(0.2)
                if !m.decks[0].playing { m.togglePlay(0) }
                h.pump(0.3)
                m.loop(0, beats: 4); h.pump(0.5)
                #expect(m.decks[0].loopBeats == 4)
                #expect(c.current == "INTRO", "a looping deck counted: \(c.current)")
                #expect(deck.section.textColor == PKColor.muted, "a looping deck warned")
                h.pump(2.5)
                #expect(c.current == "INTRO")
                let inLoop = m.playhead[0]
                m.loop(0, beats: 4); h.pump(0.3)   // the same key lets go
                #expect(m.decks[0].loopBeats == nil)
                if slip { #expect(m.playhead[0] > inLoop + 1, "slip goes on where the song would be") }
                #expect(c.current.contains(" in ") && c.current == live(), "\(c.current) vs \(live())")
            }
            try m.engine?.send(json: #"{"type":"slip","deck":0,"on":false}"#)
        }
    }

    // MARK: the real browse knob: MIDI bytes → mapping → engine → Perform

    @Test func browseKnobMIDIScrollsTheList() async throws {
        try await Self.onScreen { h, _, m in
            let e = try #require(m.engine)
            let pane = try #require(PerformBrowserPaneView.current)
            pane.state.source = .all; pane.state.selection = []; h.pump(0.4)
            let old = try ControllerAPI.call(e, "map.get", as: ControllerMapDoc.self)
            var map = old
            let knob = try JSONDecoder().decode(ControllerBinding.self, from: Data(#"{"midi":"BE 70","enc":"rel_twos","action":"app.browse"}"#.utf8))
            map.inputs.append(knob)
            _ = try ControllerAPI.call(e, "map.set", key: "map", value: map, as: Bool.self)
            defer { _ = try? ControllerAPI.call(e, "map.set", key: "map", value: old, as: Bool.self) }
            let t = try #require(PerformLayoutTests.browserTable(h))
            for _ in 0..<40 { e.midiIn([0xBE, 0x70, 0x01]) }
            for _ in 0..<12 { m.renderSinks(); h.pump(0.05) }
            let id = try #require(pane.state.selection.first)
            let r = try #require(pane.shownRowIDs.firstIndex(of: id))
            #expect(r == 39, "40 clicks down from nothing selected: row \(r)")
            #expect(NSLocationInRange(r, t.rows(in: t.visibleRect)), "row \(r) is off screen (\(t.rows(in: t.visibleRect)))")
            for _ in 0..<38 { e.midiIn([0xBE, 0x70, 0x7F]) }
            for _ in 0..<12 { m.renderSinks(); h.pump(0.05) }
            #expect(pane.state.selection.first == pane.shownRowIDs[1])
            #expect(NSLocationInRange(1, t.rows(in: t.visibleRect)))
        }
    }

    // MARK: drags

    static func mouse(_ t: NSEvent.EventType, _ v: NSView, _ p: CGPoint, clicks: Int = 1, mods: NSEvent.ModifierFlags = []) throws -> NSEvent {
        try #require(NSEvent.mouseEvent(with: t, location: v.convert(p, to: nil), modifierFlags: mods, timestamp: 0, windowNumber: v.window?.windowNumber ?? 0,
                                        context: nil, eventNumber: 0, clickCount: clicks, pressure: 1))
    }

    @Test func doubleClickResetSurvivesAShakyHand() throws {
        let v = PerformLiveFaderView(frame: CGRect(x: 0, y: 0, width: 26, height: 100))
        var x = 0.2
        v.get = { x }; v.set = { x = $0 }; v.defaultValue = 1
        v.mouseDown(with: try Self.mouse(.leftMouseDown, v, CGPoint(x: 13, y: 70))); v.mouseUp(with: try Self.mouse(.leftMouseUp, v, CGPoint(x: 13, y: 70)))
        v.mouseDown(with: try Self.mouse(.leftMouseDown, v, CGPoint(x: 13, y: 70), clicks: 2))
        v.mouseDragged(with: try Self.mouse(.leftMouseDragged, v, CGPoint(x: 13, y: 71), clicks: 2))
        #expect(x == 1, "the reset was undone by a 1 px move: \(x)")
    }

    @Test func shiftMidDragDoesntJumpTheKnob() throws {
        let v = PerformKnobView()
        v.frame = CGRect(x: 0, y: 0, width: 60, height: 60)
        var x = 0.5
        v.configure(label: "t", get: { x }, set: { x = $0 }, defaultValue: 0.5, size: 40, color: .white, format: { "\($0)" })
        v.mouseDown(with: try Self.mouse(.leftMouseDown, v, CGPoint(x: 20, y: 20)))
        v.mouseDragged(with: try Self.mouse(.leftMouseDragged, v, CGPoint(x: 20, y: -28)))
        let at = x
        #expect(abs(at - 0.5) > 0.2)
        v.mouseDragged(with: try Self.mouse(.leftMouseDragged, v, CGPoint(x: 20, y: -29), mods: .shift))
        #expect(abs(x - at) < 0.02, "Shift threw the knob from \(at) to \(x)")
    }

    @Test func slowScrollLeavesTheCentre() {
        var x = 0.5, s = PerformScrollTravel()
        func set(_ v: Double) { x = abs(v - 0.5) < 0.012 ? 0.5 : v }   // the EQ's detent (setEQ)
        for i in 0..<20 { set(s.next(from: x, by: 1.0 / 300, time: 10 + Double(i) * 0.03)) }
        #expect(abs(x - 0.5 - 20.0 / 300) < 1e-6, "stuck in the detent at \(x)")
        x = 0.1   // a controller moved it
        #expect(abs(s.next(from: x, by: 0.01, time: 10.7) - 0.11) < 1e-9)
    }

    // MARK: recording

    @Test func closingTheRecordingsListStopsTheFastPoll() {
        let r = RecModel.shared
        r.wantFast(seconds: 3600)
        #expect(r.wantsFast)
        r.stopFast()
        #expect(!r.wantsFast, "polled for an hour after the list closed")
    }

    @Test func stoppingTheAudioEndsARecordingOutLoud() async throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("swperf-rec-\(UUID().uuidString)")
        let old = ProcessInfo.processInfo.environment["SUMMIT_RECORDINGS_DIR"]
        setenv("SUMMIT_RECORDINGS_DIR", dir.path, 1)
        defer { if let old { setenv("SUMMIT_RECORDINGS_DIR", old, 1) } else { unsetenv("SUMMIT_RECORDINGS_DIR") }; try? FileManager.default.removeItem(at: dir) }
        try await Self.onScreen { h, app, m in
            guard RecModel.folder.path == dir.path else { Issue.record("not the test folder"); return }
            let r = RecModel.shared
            r.toasts = app.toasts
            r.start()
            for _ in 0..<40 where !r.isRecording { try await Task.sleep(for: .milliseconds(50)) }
            #expect(r.isRecording)
            let head = try #require(Self.find(h.window.contentView, PKHeaderView.self).first)
            head.audioPressed()
            #expect(head.stopArmed && m.audioOn, "one press ended the audio under a recording")
            h.pump(0.2)
            head.audioPressed()
            #expect(!m.audioOn)
            #expect(app.toasts.current?.message == PerfS.audioStoppedRec && app.toasts.current?.actionTitle != nil, "Undo went missing")
            for _ in 0..<100 where r.isRecording || r.recordings.isEmpty { try await Task.sleep(for: .milliseconds(50)) }
            #expect(r.recordings.first?.complete == true, "the file wasn't finished and listed")
            m.startAudio(); try await Task.sleep(for: .milliseconds(300))
        }
    }

    @Test func metronomeClicksPastNinetySeconds() async throws {
        let a = GridEditorAudition()
        a.play(path: TestAudio.wav(seconds: 150, bpm: 120), from: 0, beats: (0..<300).map { GEBeat(t: Double($0) / 2, b: $0 % 4 + 1) }, metronome: true)
        defer { a.stop() }
        let e = try #require(a.engine)
        let buf = try #require(AVAudioPCMBuffer(pcmFormat: e.manualRenderingFormat, frameCapacity: 4096))
        var done = 0.0
        while done < 95 {
            for _ in 0..<50 { _ = try e.renderOffline(4096, to: buf); done += 4096 / e.manualRenderingFormat.sampleRate }
            try await Task.sleep(for: .milliseconds(5))
        }
        #expect(a.clicksTo >= 120, "clicks only up to \(a.clicksTo) s")
    }

    // MARK: states to look at

    @Test func playedTickAndStopQuestion() async throws {
        try await Self.onScreen { h, _, m in
            let pane = try #require(PerformBrowserPaneView.current)
            pane.state.source = .all; h.pump(0.4)
            let ids = Array(pane.shownRowIDs[2...4])
            for _ in 0..<10 { PerformPlayed.shared.tick(ids, seconds: 4) }
            defer { PerformPlayed.shared.forgetAll() }
            m.togglePlay(0)
            h.pump(0.4)
            Self.shot(h, "stop-before")
            let head = try #require(Self.find(h.window.contentView, PKHeaderView.self).first)
            head.audioPressed(); h.pump(0.4)
            #expect(PerformPlayed.shared.tip(ids[0]) != nil)
            let bad = h.truncated(prefix: "perform.")
            #expect(bad.isEmpty, "\(bad)")
            Self.shot(h, "played-and-stop-question")
        }
    }

    // MARK: cost (optimized build: scripts/uiqa.sh --optimized)

    @Test func sectionLabelsCostNothingWithFourDecks() async throws {
        try await SharedStateGate.run {
            try await PerformLayoutTests.withDefaults {
                UIQAEnv.setUp()
                let m = PerformModel.shared
                m.deckCount = 4
                defer { for d in 0..<4 where m.decks[d].playing { m.togglePlay(d) }; m.deckCount = 2 }
                try await PerformLayoutTests.load(4)
                let app = AppModel(route: Route(.perform), snapshot: true)
                app.library.apply(try UIQALibrary.payload())
                let h = UIHost(size: UIHost.fullScreen1512) { RootView().environment(app) }
                defer { h.close() }
                h.pump(1)
                for d in 0..<4 { m.jump(d, to: 1); PerformSectionStore.shared.store("t\(d)", Self.sections()); m.send(.play(deck: d)) }
                h.pump(1)
                let decks = Self.find(h.window.contentView, PKDeckView.self).filter { !$0.isHidden }
                #expect(decks.count == 4 && decks.allSatisfy { $0.ribbon.count == 11 && !$0.countdown.current.isEmpty })
                func cpu() -> Double { var t = timespec(); clock_gettime(CLOCK_THREAD_CPUTIME_ID, &t); return Double(t.tv_sec) + Double(t.tv_nsec) / 1e9 }
                /// "Before" = the labels and strips out of the screen and the frame loop, as the code was.
                @MainActor func show(_ on: Bool) {
                    for k in decks {
                        if on { k.addSubview(k.section); k.addSubview(k.ribbon) } else { k.section.removeFromSuperview(); k.ribbon.removeFromSuperview() }
                    }
                }
                var frame: [Bool: [Double]] = [false: [], true: []], load: [Bool: [Double]] = [false: [], true: []]
                for block in 0..<16 {
                    let on = block % 2 == 1
                    show(on); h.pump(0.15)
                    let c0 = cpu(), n = 120
                    var next = CACurrentMediaTime()
                    let w0 = next
                    for _ in 0..<n {
                        next += 1.0 / 120
                        let a = cpu()
                        m.renderSinks()
                        frame[on]!.append((cpu() - a) * 1000)
                        WaveFrameBudgetTests.runLoop(until: next)
                    }
                    load[on]!.append(100 * (cpu() - c0) / (CACurrentMediaTime() - w0))
                }
                show(true)
                let off = frame[false]!, on = frame[true]!
                let mean = { (v: [Double]) in v.reduce(0, +) / Double(v.count) }
                print("[swperf-cost] frame main CPU before: mean \(String(format: "%.3f", mean(off))) \(WaveFrameBudgetTests.fmt(off))")
                print("[swperf-cost] frame main CPU after:  mean \(String(format: "%.3f", mean(on))) \(WaveFrameBudgetTests.fmt(on))")
                print("[swperf-cost] main thread before \(load[false]!.map { String(format: "%.1f", $0) }) after \(load[true]!.map { String(format: "%.1f", $0) }) %")
                #expect(mean(on) - mean(off) < 0.15, "the section countdown and strip cost \(mean(on) - mean(off)) ms a frame")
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
