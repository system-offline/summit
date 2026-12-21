import AppKit
import CoreAudio
@testable import SummitKit
import SwiftUI
import Testing
@testable import Summit

/// Release 26 bug: Perform is kept alive behind other screens (KeepAlive), and its "the decks win" hook paused the
/// normal player even with Perform's audio OFF, so pressing play anywhere was paused at once ("The decks are live, so
/// the normal player was paused") and the user couldn't play music at all. The rule: the normal player is paused only
/// while Perform's audio is on. Real app window, real player (muted), real KeepAlive.
extension UIQA {
@MainActor @Suite(.serialized) struct PlayerVsPerformTests {
    struct Rig { let app: AppModel; let h: UIHost; let id: String }

    static func rig() async throws -> Rig {
        UIQAEnv.setUp()
        let app = AppModel(route: Route(.perform), snapshot: true)
        app.library.apply(try UIQALibrary.payload())
        let id = try #require(app.library.tracks.first?.id)
        app.player.outputMuted = true
        app.player.publishesNowPlaying = false
        app.player.useFileForTesting(TestAudio.wav(seconds: 30), id: id)
        let h = UIHost(size: CGSize(width: 1512, height: 982)) { RootView().environment(app) }
        await Task.yield()
        h.pump(0.8)   // Perform appears (kept alive from here on)
        return Rig(app: app, h: h, id: id)
    }

    /// Wait up to `seconds` for the player to report playing, then hold for `hold` seconds to catch a late pause.
    static func playsAndStays(_ r: Rig, hold: Double = 1.0) async -> Bool {
        r.app.player.play(id: r.id)
        let end = Date().addingTimeInterval(5)
        while !r.app.player.isPlaying && Date() < end { await Self.wait(0.05, r) }
        guard r.app.player.isPlaying else {
            let ap = r.app.player.player
            print("pvp: never started (src \(r.app.player.source ?? "nil"), err \(r.app.player.lastError ?? "-"), tcs \(ap.timeControlStatus.rawValue), rate \(ap.rate), item \(ap.currentItem?.status.rawValue ?? -1) \(ap.currentItem?.error.map { "\($0)" } ?? ""), wait \(ap.reasonForWaitingToPlay?.rawValue ?? "-"), toast \(r.app.toasts.current?.message ?? "none"))")
            return false
        }
        await Self.wait(hold, r)
        if !r.app.player.isPlaying { print("pvp: started then paused (toast \(r.app.toasts.current?.message ?? "none"))") }
        return r.app.player.isPlaying
    }

    /// Lets main-actor tasks (the player's load and status hops) run: a nested run loop inside this test doesn't.
    static func wait(_ seconds: Double, _ r: Rig) async {
        let end = Date().addingTimeInterval(seconds)
        repeat { try? await Task.sleep(for: .milliseconds(20)); r.h.pump(0.005) } while Date() < end
    }

    /// Whether this process has the audio hardware running for output right now (CoreAudio's own process object).
    static func processIsRunningOutput() -> Bool {
        var pid = getpid()
        var obj = AudioObjectID(kAudioObjectUnknown)
        var size = UInt32(MemoryLayout<AudioObjectID>.size)
        var addr = AudioObjectPropertyAddress(mSelector: kAudioHardwarePropertyTranslatePIDToProcessObject,
                                              mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
        guard AudioObjectGetPropertyData(AudioObjectID(kAudioObjectSystemObject), &addr, UInt32(MemoryLayout<pid_t>.size), &pid, &size, &obj) == noErr,
              obj != kAudioObjectUnknown else { return false }
        var running: UInt32 = 0
        size = UInt32(MemoryLayout<UInt32>.size)
        addr.mSelector = kAudioProcessPropertyIsRunningOutput
        guard AudioObjectGetPropertyData(obj, &addr, 0, nil, &size, &running) == noErr else { return false }
        return running != 0
    }

    @Test func normalPlayerPlaysEverywhereWhilePerformAudioIsOff() async throws {
        try await SharedStateGate.run {
        try await PerformLayoutTests.withDefaults {
        let m = PerformModel.shared
        let r = try await Self.rig()
        defer { r.app.player.pause(); r.h.close() }
        m.stopAudio()                      // the user pressed Stop Audio
        r.h.pump(0.3)
        #expect(!m.audioOn && m.engine == nil, "Stop Audio left the engine running")
        for screen in [Screen.library, .liked, .playlists, .perform, .lighting, .settings] {
            r.app.router.go(screen)
            r.h.pump(0.4)
            r.app.toasts.dismiss()
            #expect(await Self.playsAndStays(r), "\(screen): the normal player was paused with Perform's audio off")
            #expect(r.app.toasts.current?.message != PerfS.playerPaused, "\(screen): showed \"\(PerfS.playerPaused)\" with Perform's audio off")
            #expect(!Self.processIsRunningOutput(), "\(screen): a UI test started the real audio output (it can pop on the user's speakers)")
            r.app.player.pause()
            r.h.pump(0.2)
        }
        }
        }
    }

    /// The other half of the rule still holds: with the decks' audio on, the normal player is paused (one audio path).
    @Test func normalPlayerIsPausedWhilePerformAudioIsOn() async throws {
        try await SharedStateGate.run {
        try await PerformLayoutTests.withDefaults {
        let m = PerformModel.shared
        let r = try await Self.rig()
        defer { r.app.player.pause(); r.h.close(); m.stopAudio() }
        m.startAudio()
        r.h.pump(0.3)
        #expect(m.audioOn)
        r.app.router.go(.perform)
        r.h.pump(0.4)
        r.app.player.play(id: r.id)
        await Self.wait(2.0, r)
        #expect(r.app.player.source != nil, "the player never loaded: this check would pass vacuously")
        #expect(!r.app.player.isPlaying, "the normal player played over live decks")
        #expect(!Self.processIsRunningOutput(), "Perform's audio under UI tests must be the null engine, never the real output")
        }
        }
    }
}
}
