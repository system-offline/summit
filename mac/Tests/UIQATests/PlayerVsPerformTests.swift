import AppKit
import SummitKit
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
    static func playsAndStays(_ r: Rig, hold: Double = 1.0) -> Bool {
        r.app.player.play(id: r.id)
        let end = Date().addingTimeInterval(5)
        while !r.app.player.isPlaying && Date() < end { r.h.pump(0.05) }
        guard r.app.player.isPlaying else { return false }
        r.h.pump(hold)
        return r.app.player.isPlaying
    }

    @Test func normalPlayerPlaysEverywhereWhilePerformAudioIsOff() async throws {
        try await SharedStateGate.run {
        try await PerformLayoutTests.withDefaults {
        let m = PerformModel.shared
        let r = try await rig()
        defer { r.app.player.pause(); r.h.close() }
        m.stopAudio()                      // the user pressed Stop Audio
        r.h.pump(0.3)
        #expect(!m.audioOn && m.engine == nil, "Stop Audio left the engine running")
        for screen in [Screen.library, .liked, .playlists, .perform, .lighting, .settings] {
            r.app.router.go(screen)
            r.h.pump(0.4)
            r.app.toasts.dismiss()
            #expect(Self.playsAndStays(r), "\(screen): the normal player was paused with Perform's audio off")
            #expect(r.app.toasts.current?.message != PerfS.playerPaused, "\(screen): showed \"\(PerfS.playerPaused)\" with Perform's audio off")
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
        let r = try await rig()
        defer { r.app.player.pause(); r.h.close(); m.stopAudio() }
        m.startAudio()
        r.h.pump(0.3)
        #expect(m.audioOn)
        r.app.router.go(.perform)
        r.h.pump(0.4)
        r.app.player.play(id: r.id)
        r.h.pump(2.0)
        #expect(!r.app.player.isPlaying, "the normal player played over live decks")
        }
        }
    }
}
}
