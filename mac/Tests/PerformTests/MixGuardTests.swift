import AppKit
import PerformEngine
import SummitKit
import Testing
@testable import Summit

/// Nothing ends a set by one key press, and what does end it can be brought back as it was.
@Suite(.serialized) @MainActor struct MixGuardTests {
    // MARK: quitting

    @Test func quittingAsksOnlyDuringASet() {
        #expect(MixGuard.reason(playing: false, recording: false) == nil)
        #expect(MixGuard.reason(playing: true, recording: false) == .playing)
        #expect(MixGuard.reason(playing: false, recording: true) == .recording)
        #expect(MixGuard.reason(playing: true, recording: true) == .both)
        for r in [MixGuard.Reason.playing, .recording, .both] {
            let b = MixGuard.alert(r).buttons
            #expect(b.count == 2 && b[0].keyEquivalent == "\r" && b[0].title.hasPrefix("Keep"), "Return must not quit")
            #expect(b[1].title == "Quit" && b[1].keyEquivalent.isEmpty)
        }
    }

    @Test func loggingOutIsNotHeldUp() {
        func quit(_ why: OSType?) -> NSAppleEventDescriptor {
            let e = NSAppleEventDescriptor(eventClass: kCoreEventClass, eventID: kAEQuitApplication, targetDescriptor: nil,
                                           returnID: AEReturnID(kAutoGenerateReturnID), transactionID: AETransactionID(kAnyTransactionID))
            if let why { e.setAttribute(NSAppleEventDescriptor(enumCode: why), forKeyword: AEKeyword(kAEQuitReason)) }
            return e
        }
        #expect(MixGuard.systemIsQuitting(quit(kAEReallyLogOut)) && MixGuard.systemIsQuitting(quit(kAEShutDown)))
        #expect(!MixGuard.systemIsQuitting(quit(nil)), "the Dock's Quit asks too")
        #expect(!MixGuard.systemIsQuitting(nil))
    }

    // MARK: the session file

    typealias Deck = SessionGuard.Deck
    private func session(_ d: [Deck?]) -> SessionGuard.Session {
        .init(running: true, savedAt: 1000, decks: d, crossfader: 0.5, master: 0.8, phones: 0.8, cueMix: 0.5, lightsOn: true, liveMode: false, recording: true)
    }

    @Test func positionsMoveOnAtTheDecksTempo() {
        func d(_ rate: Double?, playing: Bool = true, loop: (Double, Double)? = nil) -> Deck {
            Deck(trackID: "a", position: 100, duration: 300, playing: playing, rate: rate, loopStart: loop?.0, loopEnd: loop?.1)
        }
        #expect(d(1.06).position(after: 10) == 110.6)
        #expect(d(nil).position(after: 10) == 110, "a file from before")
        #expect(d(1.06, playing: false).position(after: 10) == 100)
        #expect(d(1).position(after: 1000) == 299)
        #expect(d(-1).position(after: 1000) == 0)
        #expect(d(1, loop: (98, 102)).position(after: 11) == 99, "round the loop: 111 is 13 past 98, 1 into the fourth pass")
    }

    @Test func quittingMidMixKeepsTheDecks() {
        let playing = Deck(trackID: "a", position: 100, duration: 300, playing: true, rate: 1.06)
        var s = session([playing, nil])
        s.closeForQuit(playing: true, restoring: false, now: 2000)
        #expect(s.running && s.quit == true && !s.recording)
        #expect(s.elapsed(now: 9000) == 0, "the music stopped when Summit did")
        #expect(SessionGuard.launchPlan(s, now: 2100) == .restore)
        s = session([playing, nil])
        s.closeForQuit(playing: false, restoring: false, now: 2000)
        #expect(!s.running && SessionGuard.launchPlan(s, now: 2100) == .nothing)
        s = session([playing, nil]); s.restores = 1
        s.closeForQuit(playing: false, restoring: true, now: 2000)
        #expect(s.running && s.restores == nil, "left before they were back: still waiting")
    }

    @Test func aRestoreThatCrashedIsOnlyOffered() {
        var s = session([nil])
        #expect(SessionGuard.launchPlan(s, now: 1010) == .restore)
        s.restores = 1
        #expect(SessionGuard.launchPlan(s, now: 1010) == .offer)
        #expect(SessionGuard.launchPlan(s, now: 1000 + 7 * 3600) == .nothing)
        #expect(SessionGuard.launchPlan(nil, now: 0) == .nothing)
    }

    @Test func readsASessionFromBefore() throws {
        let old = #"{"running":true,"savedAt":1,"decks":[{"trackID":"a","position":3,"duration":9,"playing":true,"pitch":0,"pitchRange":8,"keylock":true,"volume":1,"eq":[0.5,0.5,0.5],"filter":0.5},null],"crossfader":0.5,"master":0.8,"phones":0.8,"cueMix":0.5,"lightsOn":false,"liveMode":false,"recording":false}"#
        let s = try JSONDecoder().decode(SessionGuard.Session.self, from: Data(old.utf8))
        #expect(s.decks[0]?.position(after: 2) == 5 && s.quit == nil)
    }

    @Test func theMessageOnlyClaimsWhatIsBack() {
        #expect(!RecS.restored(quit: false, lights: .noOutput).contains("lights are back"))
        #expect(RecS.restored(quit: false, lights: .noOutput).contains("no lights are connected"))
        #expect(RecS.restored(quit: false, lights: .on).contains("lights are back"))
        #expect(!RecS.restored(quit: true, lights: .off).contains("unexpectedly"))
    }

    /// Two engines, the first one "crashed": loop, trim, tempo, SYNC, tempo master and crossfader side come back.
    @Test func decksComeBackAsTheyWere() async throws {
        let wav = WaveRenderPathTests.wav()
        let a = try Engine(.null)
        for d in 0..<2 { _ = try await a.load(deck: d, path: wav, bpm: 120) }
        a.trySend(.pitch(deck: 0, value: 0.5)); a.trySend(.trim(deck: 1, db: -3))
        try a.send(json: #"{"type":"master","deck":0}"#)
        try a.send(json: #"{"type":"sync_mode","deck":1,"on":true}"#)
        try a.send(json: #"{"type":"crossfader_assign","deck":1,"side":"thru"}"#)
        try a.send(json: #"{"type":"quantize","deck":0,"on":false}"#)
        a.trySend(.seek(deck: 0, seconds: 1.03)); try a.send(json: #"{"type":"loop_in","deck":0}"#)
        a.trySend(.seek(deck: 0, seconds: 2.51)); try a.send(json: #"{"type":"loop_out","deck":0}"#)
        a.trySend(.seek(deck: 0, seconds: 1.7)); a.trySend(.seek(deck: 1, seconds: 2.2))
        try await Task.sleep(for: .milliseconds(200))
        let f = a.snapshot(), sides = try a.state().decks.map(\.crossfaderAssign)
        try #require(f.deck(0).loop != nil && f.deck(1).synced)
        let s = session((0..<2).map { Deck(trackID: "t\($0)", frame: f.deck($0), side: sides[$0]) })

        let b = try Engine(.null)
        for d in 0..<2 {
            _ = try await b.load(deck: d, path: wav, bpm: 120)
            b.trySend(.pitch(deck: d, value: s.decks[d]!.pitch))
        }
        SessionGuard.finish(s, elapsed: 0, on: b)
        try await Task.sleep(for: .milliseconds(200))
        let g = b.snapshot()
        for d in 0..<2 {
            #expect(abs(g.deck(d).position - f.deck(d).position) < 0.002, "deck \(d): \(g.deck(d).position) for \(f.deck(d).position)")
            #expect(abs(g.deck(d).rate - f.deck(d).rate) < 1e-6)
            #expect(g.deck(d).synced == f.deck(d).synced && g.deck(d).isMaster == f.deck(d).isMaster)
            #expect(abs(g.deck(d).trimDb - f.deck(d).trimDb) < 0.01)
        }
        let l = try #require(g.deck(0).loop), was = try #require(f.deck(0).loop)
        #expect(abs(l.start - was.start) < 0.001 && abs(l.end - was.end) < 0.001)
        #expect(try b.state().decks[1].crossfaderAssign == "thru")
        #expect(!g.deck(0).isPlaying && !g.deck(1).isPlaying)
    }

    // MARK: recording

    @Test func aTracklistThatCantBeWrittenSaysSo() throws {
        let t = ToastCenter(), rec = RecModel.shared, was = rec.toasts
        rec.toasts = t
        defer { rec.toasts = was }
        rec.write(tracklist: "x", to: URL(fileURLWithPath: "/nonexistent-\(UUID().uuidString)/set.txt"))
        #expect(t.current?.isError == true && t.current?.message.contains("set.txt") == true)
    }

    @Test func theMixersInputOnlyWhenItIsPlain() throws {
        func dev(_ n: String, _ c: Int) throws -> RecInputDevice {
            let d = JSONDecoder(); d.keyDecodingStrategy = .convertFromSnakeCase
            return try d.decode(RecInputDevice.self, from: Data(#"{"name":"\#(n)","channels":\#(c),"sample_rate":44100,"sample_format":"i24"}"#.utf8))
        }
        #expect(RecModel.mixerInput([try dev("MacBook Pro Microphone", 1), try dev("XDJ-AZ", 2)])?.name == "XDJ-AZ")
        #expect(RecModel.mixerInput([try dev("XDJ-AZ", 6)]) == nil, "which pair it is can't be told")
        #expect(RecModel.mixerInput([try dev("BlackHole 2ch", 2)]) == nil)
    }

    // MARK: windows

    @Test func fullScreenOnlyOnItsOwnDisplay() {
        let s = ShellWindowState(kind: .visualizer, param: nil, frame: nil, display: 7, displayName: "Projector", fullScreen: true)
        #expect(ShellWindows.fullScreenAgain(s, displays: [1, 7]))
        #expect(!ShellWindows.fullScreenAgain(s, displays: [1]), "it would cover the laptop")
    }

    // MARK: controller maps

    @Test func onlyAnEditIsSaved() {
        var a = ControllerMapDoc(id: "flx10", name: "FLX10", ports: ["DDJ-FLX10"])
        #expect(!CtlModel.edited(a, a), "connecting counts a revision too")
        #expect(!CtlModel.edited(ControllerMapDoc(id: "djmix", name: "Mix", ports: []), a), "another map was chosen")
        #expect(!CtlModel.edited(nil, a))
        let old = a
        a.ports = ["x"]; #expect(!CtlModel.edited(old, a))
    }
}
