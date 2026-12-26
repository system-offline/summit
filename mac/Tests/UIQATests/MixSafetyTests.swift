import AppKit
import PerformEngine
import SummitKit
import SwiftUI
import Testing
@testable import Summit

/// Keys, menus and other screens can't end, cover or play over a mix, with decks really playing (null output).
extension UIQA {
@MainActor @Suite(.serialized) struct MixSafetyTests {
    static func playing(_ body: (UIHost, AppModel, PerformModel) async throws -> Void) async throws {
        try await PerformSetTests.onScreen { h, app, m in
            m.togglePlay(0); h.pump(0.3)
            try #require(m.deckPlaying)
            try await body(h, app, m)
        }
    }

    @Test func quitCloseAndSettingsAskMidMix() async throws {
        try await PerformSetTests.onScreen { h, app, m in
            #expect(MixGuard.shouldTerminate(over: nil) == .terminateNow, "nothing playing: quits at once")
            #expect(MixGuard.mayClose(h.window, toasts: app.toasts))
            m.togglePlay(0); h.pump(0.3)
            #expect(MixGuard.now == .playing)
            #expect(!MixGuard.mayClose(h.window, toasts: app.toasts) && app.toasts.current?.actionTitle != nil)
            MixGuard.openSettings(app)
            #expect(app.router.screen == .perform, "⌘, took the decks off screen")
            app.toasts.runAction()
            #expect(app.router.screen == .settings)
            app.router.go(.perform); h.pump(0.2)
        }
    }

    @Test func stopAudioFromThePaletteAsks() async throws {
        try await Self.playing { h, app, m in
            m.stopAudioAsking(); h.pump(0.1)
            #expect(m.audioOn && m.deckPlaying, "one Return stopped the music")
            #expect(app.toasts.current?.actionTitle == PerfS.stopAudio)
            app.toasts.runAction(); h.pump(0.1)
            #expect(!m.audioOn)
            m.startAudio(); h.pump(0.3)
        }
    }

    /// The real position with Perform off screen, where the model's copy stands still.
    @Test func theSessionHasTheRealPosition() async throws {
        try await Self.playing { h, app, m in
            app.router.go(.library); h.pump(0.5)
            let f = try #require(m.engine).snapshot().deck(0)
            let d = SessionGuard.Deck(trackID: "a", frame: f, side: nil)
            #expect(d.playing && abs(d.position - f.position(at: Engine.hostTime())) < 0.2 && d.rate == f.rate)
            app.router.go(.perform); h.pump(0.2)
        }
    }

    @Test func nothingElsePlaysOverTheMix() async throws {
        let wav = TestAudio.wav(seconds: 5)
        try await Self.playing { h, app, m in
            #expect(GridEditorAudition.blocked)
            let a = GridEditorAudition()
            a.play(path: wav, from: 0, beats: [], metronome: false)
            #expect(!a.playing, "the grid editor played over the mix")
            #expect(app.player.heldBack(), "the library player would start over the mix")
            m.togglePlay(0); h.pump(0.3)
            #expect(!GridEditorAudition.blocked)
        }
    }

    @Test func undoOnPerformLeavesOtherScreensAlone() async throws {
        try await PerformSetTests.onScreen { h, app, _ in
            final class Box: @unchecked Sendable { var undone = 0 }
            let box = Box()
            func step(_ um: UndoManager, _ n: String) {
                um.beginUndoGrouping()
                um.registerUndo(withTarget: box) { $0.undone += 1 }
                um.setActionName(n); um.endUndoGrouping()
            }
            app.router.go(.lighting); h.pump(0.3)
            step(app.lightUndo, "Move Light")
            app.router.go(.playlists); h.pump(0.3)
            step(app.undoManager, "Rename")
            app.router.go(.perform); h.pump(0.3)
            let um = app.undoManager(for: .perform)
            #expect(um !== app.lightUndo, "⌘Z on Perform reaches the rig")
            um.undo()
            #expect(box.undone == 0 && app.toasts.current?.message.contains("Rename") == true)
            app.toasts.runAction()
            #expect(box.undone == 1, "the message's button does it")
            app.router.go(.lighting); h.pump(0.3)
            #expect(app.undoManager(for: .lighting) === app.lightUndo)
            app.undoManager(for: .lighting).undo()
            #expect(box.undone == 2 && app.toasts.current?.message == UndoS.undone("Move Light"))
            app.undoManager.removeAllActions(); app.lightUndo.removeAllActions()
            app.router.go(.perform); h.pump(0.2)
        }
    }

    @Test func theDisplayStaysAwakeWhileADeckPlays() async throws {
        let hold = PerformBackgroundHold.shared
        try await Self.playing { h, _, _ in
            hold.playbackChanged(anyPlaying: true); h.pump(0.2)
            #expect(hold.awake != nil)
        }
    }

    /// AppKit calls it at the end of every drag; NSTableView has no such method, so passing it on raised.
    @Test func aDropOnTheSidebarsEndsCleanly() async throws {
        try await PerformSetTests.onScreen { h, _, _ in
            let info = SamplerTests.Drag(tracks: ["t1"])
            var n = 0
            func walk(_ v: NSView) {
                if v is NSTableView, v.responds(to: #selector(NSDraggingDestination.draggingEnded(_:))) { v.draggingEnded(info); n += 1 }
                v.subviews.forEach(walk)
            }
            walk(try #require(h.window.contentView))
            #expect(n > 0)
        }
    }

    @Test func loadToDeckOffersTheDecksOnScreen() async throws {
        try await PerformSetTests.onScreen { _, app, m in
            app.router.go(.library)
            let menu = String(describing: app.trackMenu(["t1"]))
            #expect((0..<PerformModel.maxDecks).filter { menu.contains(PerfS.loadOn($0)) }.count == m.deckCount)
            app.router.go(.perform)
        }
    }

    @Test func theFirstLetterTypedInTheTagPanelCounts() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let was = TagPanelPrefs.state.open
            defer { TagPanelPrefs.state.open = was; TagPanelModel.shared.query = ""; TagsUITests.reset() }
            TagPanelPrefs.state.open = true
            let app = try TagsUITests.app(Route(.library))
            let h = UIHost(size: UIHost.fullScreen1512) { RootView().environment(app) }
            defer { h.close() }
            await Task.yield(); h.pump(0.7)
            let p = try #require(PerformSetTests.find(h.window.contentView, TagPanelView.self).first)
            p.typed("d"); h.pump(0.1)
            #expect(TagPanelModel.shared.query == "d")
            #expect((h.window.firstResponder as? NSTextView)?.string == "d")
        }
    }

    // MARK: controller maps

    @Test func controllerMapsAreNeverOverwritten() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            // Only ever in this process's scratch folder, and only the maps made here are removed.
            let scratch = FileManager.default.temporaryDirectory.appendingPathComponent("summit-uiqa-\(getpid())").standardizedFileURL.path
            try #require(CtlModel.dir.standardizedFileURL.path.hasPrefix(scratch + "/"), "not a scratch folder")
            let c = CtlModel.shared, was = c.toasts, t = ToastCenter(), id = "user-mixsafety-\(getpid())"
            @MainActor func mine() -> [ControllerMapDoc] { c.saved.filter { $0.id.hasPrefix(id) } }
            c.toasts = t
            defer { for s in mine() { c.deleteSaved(s) }; c.toasts = was }
            func doc(_ note: Int) throws -> ControllerMapDoc {
                var d = ControllerMapDoc(id: id, name: "Mine", ports: ["Mix Safety Test"])
                d.inputs = try JSONDecoder().decode([ControllerBinding].self, from: Data(#"[{"midi":"90 0\#(note)","action":"play","deck":0}]"#.utf8))
                return d
            }
            c.save(try doc(1))
            c.keepAside(before: try doc(1))
            #expect(mine().count == 1, "the same bindings: nothing to keep")
            c.keepAside(before: try doc(2))
            c.save(try doc(2))
            #expect(mine().count == 2)
            let old = try #require(mine().first { $0.id != id })
            #expect(old.inputs == (try doc(1)).inputs && old.ports?.isEmpty != false, "it would fight for the controller")
            c.deleteSaved(old)
            #expect(mine().count == 1 && t.current?.actionTitle != nil)
            t.runAction()
            #expect(mine().count == 2, "Undo brings the map back")
        }
    }
}
}
