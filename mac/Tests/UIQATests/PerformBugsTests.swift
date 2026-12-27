import AppKit
import PerformEngine
import SummitKit
import Testing
@testable import Summit

/// One test per Perform bug of the 2026-12 audit: undo that hit the wrong thing, cues saved into the wrong track,
/// settings lost with the audio, and signs on a deck that said something else than what was heard.
extension UIQA {
@MainActor @Suite(.serialized) struct PerformBugsTests {
    /// A library that answers loads and keeps the cues written to it.
    final class Library: LocalRoutes, @unchecked Sendable {
        let wav = TestAudio.wav()
        private let lock = NSLock()
        private var cues: [String: PerformCues] = [:]
        private(set) var writes = 0
        subscript(_ id: String) -> PerformCues {
            get { lock.withLock { cues[id] ?? PerformCues(cuePoint: nil, hotcues: Array(repeating: nil, count: 8), memory: []) } }
            set { lock.withLock { cues[id] = newValue } }
        }
        func respond(_ method: String, _ path: String, query: [String: String], body: Data?) async throws -> Data? {
            let id = String(path.split(separator: "/").last ?? "")
            if path.contains("/perform/track/") {
                if id == "t9" { throw SummitError.http(status: 404, detail: nil) }
                let c = self[id]
                let cues = String(decoding: try JSONEncoder().encode(c.hotcues), as: UTF8.self)
                return Data(#"{"id":"\#(id)","path":"\#(wav)","exists":true,"bpm":120,"key":"8A","cue_point":\#(c.cuePoint.map { "\($0)" } ?? "null"),"hotcues":\#(cues),"memory":\#(c.memory ?? [])}"#.utf8)
            }
            if path.contains("/perform/cues/"), let body {
                let c = try JSONDecoder().decode(PerformCues.self, from: body)
                self[id] = c
                lock.withLock { writes += 1 }
                return try JSONEncoder().encode(c)
            }
            throw SummitError.http(status: 404, detail: nil)
        }
    }

    static func wait(_ h: UIHost, _ s: Double = 4, _ ok: @MainActor () -> Bool) async {
        let end = Date().addingTimeInterval(s)
        while !ok(), Date() < end { h.pump(0.02); await Task.yield(); try? await Task.sleep(for: .milliseconds(5)) }
    }

    static func withLibrary(_ body: (UIHost, AppModel, PerformModel, Library) async throws -> Void) async throws {
        try await PerformSetTests.onScreen { h, app, m in
            let lib = Library()
            app.api.install(local: lib)
            defer { app.api.install(local: nil) }
            for d in 0..<PerformModel.maxDecks where m.decks[d].loaded { m.eject(d) }
            await wait(h) { (0..<PerformModel.maxDecks).allSatisfy { !m.decks[$0].loaded } }
            m.setCrossfader(0.5)
            for d in 0..<2 { m.setVolume(d, 1) }
            app.toasts.dismiss()
            try await body(h, app, m, lib)
            for d in 0..<PerformModel.maxDecks where m.decks[d].playing { m.togglePlay(d) }
            m.deckCount = 2
        }
    }
    static func load(_ h: UIHost, _ m: PerformModel, _ id: String, _ d: Int) async {
        m.load(id, deck: d)
        await wait(h) { m.trackIDs[d] == id && m.loadingIDs[d] == nil && m.decks[d].loaded }
        await wait(h, 0.6) { false }
        #expect(m.trackIDs[d] == id && m.decks[d].loaded)
    }

    /// D10: Undo on "Ejected" or "Loaded" when another track is on the deck: that one stays, playing or not.
    @Test func undoNeverReplacesWhatIsOnTheDeckNow() async throws {
        try await Self.withLibrary { h, app, m, _ in
            await Self.load(h, m, "t0", 0)
            m.eject(0)
            await Self.wait(h) { !m.decks[0].loaded }
            #expect(app.toasts.current?.actionTitle != nil)
            m.load("t1", deck: 0, play: true, announce: false)   // the Eject message is still up
            await Self.wait(h) { m.decks[0].playing }
            #expect(m.decks[0].playing)
            app.toasts.runAction()
            await Self.wait(h, 0.8) { m.trackIDs[0] != "t1" }
            #expect(m.trackIDs[0] == "t1" && m.decks[0].playing, "Undo of an eject cut the playing track")

            m.togglePlay(0); await Self.wait(h) { !m.decks[0].playing }
            m.eject(0); await Self.wait(h) { !m.decks[0].loaded }
            app.toasts.runAction()
            await Self.wait(h) { m.trackIDs[0] == "t1" && m.decks[0].loaded }
            #expect(m.trackIDs[0] == "t1", "Undo of an eject brings the track back to the empty deck")
        }
    }

    /// Found by the robot DJ: MASTER on a deck that stands beside one that plays did nothing and didn't say so.
    @Test func masterOnADeckThatStandsSaysWhyNot() async throws {
        try await Self.withLibrary { h, _, m, _ in
            await Self.load(h, m, "t0", 0); await Self.load(h, m, "t1", 1)
            let deck = try #require(PerformSetTests.find(h.window.contentView, PKDeckView.self).first { $0.d == 1 && !$0.isHiddenOrVeiled })
            let key = try #require(["tMaster", "fMaster"].compactMap { RobotScreenTests.part(deck, $0, PKKey.self) }.first { $0.window != nil && !$0.isHiddenOrVeiled })
            #expect(key.reason == nil, "nothing plays: any deck can lead")
            m.togglePlay(0)
            await Self.wait(h) { m.decks[0].playing && key.reason != nil }
            #expect(key.reason == PerfS.masterStands(0))
            let shakes = m.shake[1]
            key.click()
            #expect(m.shake[1] != shakes, "a press says why not")
            m.togglePlay(1)
            await Self.wait(h) { m.decks[1].playing && key.reason == nil }
            #expect(key.reason == nil)
            key.click()
            await Self.wait(h) { m.decks[1].master }
            #expect(m.decks[1].master)
        }
    }

    /// P3: a beat jump past the end (key and pad) is ignored: the deck plays on, and the screen says why nothing happened.
    @Test func aBeatJumpPastTheEndIsIgnoredAndSaysSo() async throws {
        try await Self.withLibrary { h, app, m, _ in
            await Self.load(h, m, "t0", 0)
            let e = try #require(m.engine)
            m.togglePlay(0)
            await Self.wait(h) { m.decks[0].playing }
            for jump in [{ m.beatJump(0, 1) }, { m.padJump(0, 8) }] {
                m.jumpBeats[0] = 512
                e.trySend(.seek(deck: 0, seconds: e.snapshot().deck(0).duration - 3))
                await Self.wait(h, 0.4) { false }
                app.toasts.dismiss()
                let shakes = m.shake[0], at = e.snapshot().deck(0).position
                jump()
                await Self.wait(h, 0.4) { false }
                let now = e.snapshot().deck(0)
                #expect(now.isPlaying && now.position - at < 1, "from \(at) to \(now.position)")
                #expect(m.shake[0] == shakes + 1 && app.toasts.current?.message == PerfS.jumpPastEnd(0))
            }
            // One that fits says nothing.
            e.trySend(.seek(deck: 0, seconds: 1)); await Self.wait(h, 0.3) { false }
            app.toasts.dismiss()
            m.padJump(0, 1)
            await Self.wait(h, 0.3) { false }
            #expect(app.toasts.current == nil)
        }
    }

    /// P29: an output whose driver doesn't answer: the bar says which one, and what to do (not "no sound card").
    @Test func aSlowOutputIsNamed() {
        let c = AudioOutputChoice(uid: "usb:1", name: "DDJ-FLX10")
        let said = PerfS.noOutput(AudioOutputLogic.named("usb:1 is taking long to open", choice: c) ?? "")
        #expect(said.hasPrefix("DDJ-FLX10 is taking long to open. The decks run without sound") && said.contains("pick another output"))
        #expect(PerfS.noOutput("no default output device").hasPrefix("No sound card: no default output device."))
    }

    /// D11: the message says "Hot cue A cleared": its Undo brings A back, not whatever was done last.
    @Test func undoOnAClearedPadRestoresThatPad() async throws {
        try await Self.withLibrary { h, app, m, _ in
            await Self.load(h, m, "t0", 0)
            let um = UndoManager(); um.groupsByEvent = false
            let was = m.undoManager; m.undoManager = um
            defer { m.undoManager = was }
            m.send(.hotcue(deck: 0, index: 0, action: .set, seconds: 4)); m.send(.hotcue(deck: 0, index: 1, action: .set, seconds: 8))
            await Self.wait(h) { m.decks[0].hotcues[1] != nil }
            um.beginUndoGrouping(); m.clearHotcue(0, 0); um.endUndoGrouping()
            #expect(app.toasts.current?.message == "Hot cue A cleared", "it says: \(app.toasts.current?.message ?? "nothing")")
            await Self.wait(h) { m.decks[0].hotcues[0] == nil }
            var other = false
            um.beginUndoGrouping(); um.registerUndo(withTarget: m) { _ in other = true }; um.endUndoGrouping()
            app.toasts.runAction()
            await Self.wait(h) { m.decks[0].hotcues[0] != nil }
            #expect(m.decks[0].hotcues[0].map { abs($0 - 4) < 0.01 } == true && m.decks[0].hotcues[1] != nil)
            #expect(!other, "Undo took back another action")
        }
    }

    /// D12, L1, L2: pads go to the track they were set on, whatever is loaded next, and to every deck that has it.
    @Test func cuesAreSavedToTheirOwnTrack() async throws {
        try await Self.withLibrary { h, _, m, lib in
            lib["t0"] = PerformCues(cuePoint: 1, hotcues: [2, nil, nil, nil, nil, nil, nil, nil], memory: [10, 20])
            lib["t1"] = PerformCues(cuePoint: nil, hotcues: [nil, nil, 30, nil, nil, nil, nil, nil], memory: [])
            await Self.load(h, m, "t0", 0)
            #expect(m.decks[0].hotcues[0] != nil && m.decks[0].memoryCues.count == 2)
            #expect(lib.writes == 0, "loading a track wrote its cues")
            m.send(.hotcue(deck: 0, index: 3, action: .set, seconds: 12)); h.pump(0.1)
            m.load("t1", deck: 0, announce: false)   // before the save's delay is over
            await Self.wait(h) { m.trackIDs[0] == "t1" && m.loadingIDs[0] == nil && m.decks[0].loaded }
            await Self.wait(h, 2) { false }
            #expect(lib["t1"] == PerformCues(cuePoint: nil, hotcues: [nil, nil, 30, nil, nil, nil, nil, nil], memory: []), "the song before's cues: \(lib["t1"])")
            #expect(lib["t0"].memory == [10, 20] && lib["t0"].hotcues[0] == 2)
            #expect(lib["t0"].hotcues[3].map { abs($0 - 12) < 0.01 } == true, "a pad set just before a load was lost: \(lib["t0"])")

            // The same track on two decks: a pad set on either stays, and shows on both.
            await Self.load(h, m, "t0", 0); await Self.load(h, m, "t0", 1)
            m.send(.hotcue(deck: 0, index: 5, action: .set, seconds: 15))
            await Self.wait(h) { m.decks[1].hotcues[5] != nil }
            m.send(.hotcue(deck: 1, index: 6, action: .set, seconds: 16))
            await Self.wait(h) { m.decks[0].hotcues[6] != nil && lib["t0"].hotcues[6] != nil }
            #expect(lib["t0"].hotcues.filter { $0 != nil }.count == 4 && lib["t0"].memory == [10, 20], "\(lib["t0"])")
        }
    }

    @Test func mergeWritesOnlyWhatChanged() {
        func c(_ cue: Double?, _ h: [Int: Double], _ m: [Double]) -> PerformCues {
            PerformCues(cuePoint: cue, hotcues: (0..<8).map { h[$0] }, memory: m)
        }
        let saved = c(1, [0: 2, 1: 3], [10, 20])
        #expect(PerformModel.merged(saved, from: c(0, [:], []), to: c(0, [:], [])) == saved, "a deck that never got the cues clears nothing")
        #expect(PerformModel.merged(saved, from: c(0, [0: 2], [10]), to: c(0, [:], [])) == c(1, [1: 3], [20]))
        #expect(PerformModel.merged(saved, from: c(0, [:], []), to: c(5, [2: 9], [15])) == c(5, [0: 2, 1: 3, 2: 9], [10, 15, 20]))
        #expect(PerformModel.merged(saved, from: c(0, [:], []), to: c(1.0004, [0: 2.0004], [10.0005])) == saved, "the engine's rounding is no change")
    }

    /// D15, D114: Stop and Start Audio, and a restart for a setting, keep the decks' settings.
    @Test func settingsSurviveANewEngine() async throws {
        try await Self.withLibrary { h, _, m, _ in
            m.setVolume(0, 0.4); m.setFilter(1, 0.7); m.setCrossfader(0.2)
            m.send(.pitchRange(deck: 0, percent: 16)); m.setPitch(0, 0.25)
            let lock = !m.decks[0].keylock
            m.send(.keylock(deck: 0, on: lock)); m.send(.pfl(deck: 1, on: true))
            h.pump(0.4)
            @MainActor func check(_ what: String) {
                let f = m.engine!.snapshot()
                #expect(abs(f.deck(0).volume - 0.4) < 0.01 && abs(f.deck(1).filter - 0.7) < 0.01 && abs(f.crossfader - 0.2) < 0.01, "\(what): faders")
                #expect(f.deck(0).pitchRange == 16 && abs(f.deck(0).pitch - 0.25) < 0.01, "\(what): tempo \(f.deck(0).pitch) of \(f.deck(0).pitchRange)")
                #expect(f.deck(0).keylock == lock && f.deck(1).pfl, "\(what): keys")
            }
            check("before")
            m.stopAudio(); h.pump(0.3)
            #expect(!m.audioOn)
            m.startAudio(); await Self.wait(h, 1) { false }
            check("Stop and Start Audio")
            m.restartEngine(); await Self.wait(h, 1) { false }
            check("restart")
            m.setPitch(0, 0); m.send(.pitchRange(deck: 0, percent: 8)); m.send(.keylock(deck: 0, on: !lock)); m.send(.pfl(deck: 1, on: false))
            m.setFilter(1, 0.5); m.setCrossfader(0.5); m.setVolume(0, 1); h.pump(0.3)
        }
    }

    /// D100, D163, D17: ON AIR is a deck the room hears; the channel's meter shows its real signal.
    @Test func onAirMeansHeard() async throws {
        try await Self.withLibrary { h, _, m, _ in
            await Self.load(h, m, "t0", 0)
            #expect(m.channelLevel(0) < 0.02)
            m.togglePlay(0)
            await Self.wait(h) { m.onAir[0] }
            #expect(m.onAir[0])
            await Self.wait(h) { m.channelLevel(0) > 0.1 }
            #expect(m.channelLevel(0) > 0.1 && m.channelLevel(1) < 0.02)
            m.setCrossfader(1); await Self.wait(h) { !m.onAir[0] }
            #expect(!m.onAir[0] && m.decks[0].playing, "crossfaded away")
            try m.engine?.send(json: #"{"type":"crossfader_assign","deck":0,"side":"b"}"#)
            await Self.wait(h) { m.onAir[0] }
            #expect(m.onAir[0], "on the crossfader's B side")
            m.setVolume(0, 0); await Self.wait(h) { !m.onAir[0] }
            #expect(!m.onAir[0], "fader down")
            try m.engine?.send(json: #"{"type":"crossfader_assign","deck":0,"side":"a"}"#)
            await Self.wait(h) { m.crossSide[0] == .a }
            m.setCrossfader(0.5); m.setVolume(0, 1)
        }
    }

    /// D113: PLAY on the controller's deck C or D brings the 4-deck screen.
    @Test func aHiddenDeckThatPlaysIsShown() async throws {
        try await Self.withLibrary { h, _, m, _ in
            m.deckCount = 4
            await Self.load(h, m, "t2", 2)
            m.deckCount = 2; h.pump(0.3)
            #expect(m.deckCount == 2)
            m.send(.play(deck: 2))
            await Self.wait(h) { m.deckCount == 4 }
            #expect(m.deckCount == 4, "deck C plays and isn't on screen")
        }
    }

    /// D72, D16: the tempo fader's reset is off / leaves sync alone, and Return in the tempo box changes nothing.
    @Test func tempoIsShownAsItIs() async throws {
        try await Self.withLibrary { h, _, m, _ in
            await Self.load(h, m, "t0", 0)
            m.setPitch(0, 0.123); h.pump(0.3)
            let real = try #require(m.engine?.snapshot().deck(0).effectiveBPM), shown = try #require(m.decks[0].effectiveBPM)
            #expect(abs(real - shown) <= 0.0051, "\(shown) is shown for \(real)")
            m.centerTempoFader(0); h.pump(0.3)
            #expect(abs(m.decks[0].pitch) < 0.0001)
        }
    }

    /// D13: KEY SHIFT shows in the key.
    @Test func keyShiftMovesTheKeyShown() async throws {
        try await Self.withLibrary { h, app, m, _ in
            await Self.load(h, m, "t0", 0)
            #expect(m.shiftHeard(0) == 0)
            try m.engine?.send(json: #"{"type":"key_shift","deck":0,"semitones":2}"#)
            await Self.wait(h) { m.decks[0].keyShift == 2 }
            #expect(m.decks[0].keyShift == 2 && m.shiftHeard(0) == 2)
            try m.engine?.send(json: #"{"type":"key_shift","deck":0,"semitones":0}"#); h.pump(0.2)
            _ = app
        }
    }

    /// D98: a track that doesn't load says so over the screen; the decks stay where they are.
    @Test func aFailedLoadMovesNothing() async throws {
        try await Self.withLibrary { h, app, m, _ in
            await Self.load(h, m, "t0", 0)
            let was = try #require(h.frame("perf.deck.0"))
            m.load("t9", deck: 1)
            await Self.wait(h) { app.toasts.current?.isError == true }
            h.pump(0.4)
            #expect(app.toasts.current?.isError == true)
            #expect(h.frame("perf.deck.0") == was, "the decks moved")
        }
    }

    /// D178: a row dragged in a playlist with a missing song.
    @Test func reorderingCountsTheMissingSongs() async throws {
        try await Self.withLibrary { h, app, _, _ in
            app.playlists.replace(playlists: [Playlist(id: 7, name: "Set", ids: ["t0", "gone", "t1", "t2", "t3"])], folders: [])
            let pane = try #require(PerformBrowserPaneView.current)
            pane.state.source = .playlist(7); h.pump(0.6)
            let c = try #require(PerformLayoutTests.browserTable(h)?.dataSource as? PerformBrowserTable.Coordinator)
            #expect(c.p.rows.count == 4, "\(c.p.rows.count) rows")
            c.p.onReorder(IndexSet(integer: 3), 1)   // t3 above t1
            #expect(app.playlists.playlist(7)?.ids.filter { $0 != "gone" } == ["t0", "t3", "t1", "t2"], "\(app.playlists.playlist(7)?.ids ?? [])")
            #expect(app.playlists.playlist(7)?.ids.contains("gone") == true)
            pane.state.source = .all
        }
    }

    /// D28, D29: the controller never loads a selected song a search hides, and walks past a song that is listed twice.
    @Test func theControllerPicksWhatIsInTheList() async throws {
        try await Self.withLibrary { h, app, m, _ in
            app.playlists.replace(playlists: [Playlist(id: 7, name: "Set", ids: ["t0", "t1", "t0", "t2", "t3"])], folders: [])
            let pane = try #require(PerformBrowserPaneView.current)
            pane.state.source = .playlist(7); h.pump(0.6)
            let hook = try #require(m.browserHook)
            #expect(hook.rows() == ["t0", "t1", "t0", "t2", "t3"])
            pane.state.selection = []
            var seen: [String] = []
            for _ in 0..<5 { m.handle(.browse(delta: 1)); h.pump(0.05); seen += pane.state.selection }
            #expect(seen == ["t0", "t1", "t0", "t2", "t3"], "the knob stuck: \(seen)")
            pane.state.source = .all; pane.state.setQuery("zzzz"); await Self.wait(h) { m.browserHook?.rows().isEmpty == true }
            #expect(m.browserHook?.rows().count == 0)
            m.handle(.load(deck: 1)); h.pump(0.3)
            #expect(m.loadingIDs[1] == nil && m.trackIDs[1] == nil, "a hidden song was loaded")
            m.handle(.back); h.pump(0.3)
            await Self.wait(h) { m.browserHook?.rows().isEmpty == false }
            #expect(pane.state.query.isEmpty && m.browserHook?.rows().isEmpty == false)
        }
    }

    /// D14: beat jump on a grid that isn't even lands as far into the beat as it left.
    @Test func beatJumpFollowsAMovingGrid() async throws {
        try await Self.withLibrary { h, _, m, _ in
            await Self.load(h, m, "t0", 0)
            let e = try #require(m.engine)
            // Beats that get slower: 0.45 s to 0.62 s apart.
            var t = 0.1, beats: [Double] = []
            while t < 88 { beats.append((t * 10000).rounded() / 10000); t += 0.45 + 0.17 * t / 88 }
            let marks = beats.indices.dropLast().map { #"{"time":\#(beats[$0]),"bpm":\#(60 / (beats[$0 + 1] - beats[$0])),"beat_in_bar":\#($0 % 4 + 1)}"# }
            let grid = #"{"dynamic":{"bpm":115,"markers":["# + marks.joined(separator: ",") + "]}}"
            try e.setGrids(deck: 0, gen: e.snapshot().deck(0).loadGen, json: grid)
            try e.send(json: #"{"type":"sync_grid","deck":0,"mode":"dynamic"}"#)
            await Self.wait(h) { m.decks[0].gridDynamic }
            #expect(m.decks[0].gridDynamic)
            m.send(.seek(deck: 0, seconds: 30)); h.pump(0.2)
            m.togglePlay(0); await Self.wait(h) { m.decks[0].playing && m.playhead[0] > 30.3 }
            func into(_ t: Double) -> Double {
                let i = beats.lastIndex { $0 <= t }!
                return (t - beats[i]) / (beats[i + 1] - beats[i])
            }
            for to in [12.0, 47.3, 71.9] {
                let from = m.playhead[0], target = m.jumpTarget(0, to: to)
                let off = abs(into(target) - into(from))
                #expect(min(off, 1 - off) < 0.03, "left \(into(from)) into the beat, landed \(into(target)) (\(to))")
                #expect(abs(target - to) < 0.7)
            }
        }
    }

    /// D97, L41: the "fits when sped up" offer comes by itself, so no row moves; never for a deck the room hears.
    @Test func offersMoveNoRowAndSpareAPlayingDeck() async throws {
        try await Self.withLibrary { h, _, m, _ in
            await Self.load(h, m, "t0", 0); await Self.load(h, m, "t1", 1)
            let store = PerformShiftStore.shared
            defer { store.set([], ref: nil); PerformFocus.shared.hideOverride = nil }
            PerformFocus.shared.hideOverride = true; h.pump(0.6)
            let table = try #require(PerformLayoutTests.browserTable(h)), pane = try #require(PerformBrowserPaneView.current)
            func top() -> CGFloat { table.convert(table.rect(ofRow: 0), to: nil).maxY }
            let was = top()
            #expect(pane.offersBar == nil)
            m.setPitch(0, 0.5)
            let hit = try JSONDecoder().decode(PerformShiftHit.self, from: Data(#"{"uid":"t1","bpm":120,"ratio":1.04,"tempoPct":4,"timeMult":1,"semitones":0.68,"transpose":1,"cents":68,"centsOff":32,"key":"8A","effectiveKey":"3A","refKey":"3A","relation":"same","score":0.9}"#.utf8))
            store.set([hit], ref: PerformShiftRef(deck: 0, uid: "t0", bpm: 124.8, key: "8A", pitch: 0, heardKey: nil, title: "t0"))
            await Self.wait(h, 2) { pane.offersBar != nil }
            #expect(store.offers(m).map(\.deck) == [1] && pane.offersBar != nil)
            h.pump(0.3)
            #expect(top() == was, "the rows moved by \(top() - was)")
            let bar = try #require(pane.offersBar).frame
            #expect(bar.height > 10 && pane.bounds.contains(bar) && bar.width == table.enclosingScrollView?.frame.width)
            if let dir = ProcessInfo.processInfo.environment["FIXPERF_SHOTS"] { h.savePNG("\(dir)/offers.png") }

            m.togglePlay(1); await Self.wait(h) { m.onAir[1] }
            #expect(store.offers(m).isEmpty)
            store.apply(1, m, toasts: nil); h.pump(0.3)
            #expect(abs(m.decks[1].pitch) < 0.001, "the tempo of a deck on air moved")
            m.setPitch(0, 0); h.pump(0.2)
        }
    }

    /// D21: an instant double shows its stems like the deck it came from.
    @Test func aDoubleHasItsStemsRow() async throws {
        try await Self.withLibrary { h, _, m, _ in
            await Self.load(h, m, "t0", 0)
            m.instantDouble(1, from: 0)
            await Self.wait(h) { m.decks[1].loaded && PerformStemsModel.shared.paths[1] != nil }
            #expect(m.trackIDs[1] == "t0")
            #expect(PerformStemsModel.shared.paths[1] == PerformStemsModel.shared.paths[0])
            m.eject(1); await Self.wait(h) { !m.decks[1].loaded }
            #expect(PerformStemsModel.shared.paths[1] == nil, "ejected")
        }
    }
}
}
