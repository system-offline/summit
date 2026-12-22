import AppKit
import PerformEngine
import SummitKit
import Testing
@testable import Summit

/// [sw-bugs] One test per bug found in releases 24 to 31, run as the app runs (Prewarm on) where that matters: the
/// first one was invisible to every other suite because tests keep the idle builds off.
extension UIQA {
@MainActor @Suite(.serialized) struct ReleaseBugsTests {
    static func find<T: NSView>(_ v: NSView?, _ t: T.Type) -> T? {
        guard let v else { return nil }
        if let x = v as? T { return x }
        for s in v.subviews { if let x = find(s, t) { return x } }
        return nil
    }
    static func panes(_ v: NSView?) -> [PerformBrowserPaneView] {
        guard let v else { return [] }
        return ((v as? PerformBrowserPaneView).map { [$0] } ?? []) + v.subviews.flatMap { panes($0) }
    }

    /// Launched on Perform, Lighting's track list is built hidden at idle: the controller's LOAD and browse must stay
    /// on Perform's list, and follow the shown screen after that.
    @Test func controllerBrowsesTheShownList() async throws {
        try await SharedStateGate.run {
        try await PerformLayoutTests.withDefaults {
            UIQAEnv.setUp()
            try await PerformLayoutTests.load(2)
            ShellScreens.registerDefaults()
            Prewarm.reset(); Prewarm.enabled = true
            defer { Prewarm.reset() }
            let app = AppModel(route: Route(.perform), snapshot: true)
            app.library.apply(try UIQALibrary.payload())
            let h = UIHost(size: UIHost.fullScreen1512) { RootView().environment(app) }
            defer { h.close() }
            h.pump(1)
            let perform = try #require(Self.panes(h.window.contentView).first { !$0.isHiddenOrVeiled })
            var tries = 0
            while Self.panes(h.window.contentView).count < 2, tries < 30 { h.pump(0.5); tries += 1 }
            let light = try #require(Self.panes(h.window.contentView).first { $0 !== perform }, "Lighting's list wasn't built ahead")
            #expect(light.isHiddenOrVeiled)
            @MainActor func picks(_ id: String) { perform.state.selection = []; light.state.selection = []; PerformModel.shared.browserHook?.select(id) }
            picks("t3")
            #expect(perform.state.selection == ["t3"] && light.state.selection.isEmpty, "the hidden list took the controller")
            app.router.go(.lighting); h.pump(0.5)
            picks("t4")
            #expect(light.state.selection == ["t4"] && perform.state.selection.isEmpty, "Lighting shown: its list")
            app.router.go(.perform); h.pump(0.5)
            picks("t5")
            #expect(perform.state.selection == ["t5"] && light.state.selection.isEmpty, "back on Perform: its list")
        }
        }
    }

    final class KeyProbe: NSView {
        var hits = 0
        override func performKeyEquivalent(with event: NSEvent) -> Bool { hits += 1; return true }
    }

    /// Key equivalents reach the shown screen only (⌘↩ saved and closed a smart playlist editor left open on Playlists).
    @Test func veiledScreensTakeNoKeyEquivalents() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let app = AppModel(route: Route(.playlists), snapshot: true)
            app.library.apply(try UIQALibrary.payload())
            let h = UIHost(size: UIHost.fullScreen1512) { RootView().environment(app) }
            defer { h.close() }
            h.pump(0.5)
            let kept = try #require(Self.find(h.window.contentView, KeptScreensHost.Container.self))
            let screen = try #require(kept.subviews.first { !$0.isHidden && !NSView.isVeiled($0) })
            let probe = KeyProbe()
            screen.addSubview(probe)
            let e = try #require(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: .command, timestamp: 0,
                                                  windowNumber: h.window.windowNumber, context: nil, characters: "\r",
                                                  charactersIgnoringModifiers: "\r", isARepeat: false, keyCode: 36))
            _ = kept.performKeyEquivalent(with: e)
            #expect(probe.hits == 1, "the shown screen gets them")
            app.router.go(.library); h.pump(0.5)
            #expect(NSView.isVeiled(screen) || screen.isHidden)
            _ = kept.performKeyEquivalent(with: e)
            #expect(probe.hits == 1, "a screen that isn't shown took a key equivalent")
        }
    }

    /// Perform visited before its idle slices were done: the slices must not go on after leaving it.
    @Test func aVisitEndsTheSlicedBuild() async throws {
        try await SharedStateGate.run {
        try await PerformLayoutTests.withDefaults {
            UIQAEnv.setUp()
            ShellScreens.registerDefaults()
            let app = AppModel(route: Route(.library), snapshot: true)
            app.library.apply(try UIQALibrary.payload())
            let h = UIHost(size: UIHost.fullScreen1512) { RootView().environment(app) }
            defer { h.close() }
            h.pump(0.5)
            let kept = try #require(Self.find(h.window.contentView, KeptScreensHost.Container.self))
            var n = 0
            while kept.buildSlice(.perform), KeptScreensHost.Container.sliceLabel != "layout frames", n < 200 { n += 1 }
            #expect(KeptScreensHost.Container.sliceLabel == "layout frames")
            app.router.go(.perform); h.pump(0.5)
            app.router.go(.library); h.pump(0.3)
            #expect(!kept.canSlice(.perform), "the first layout starts again on a screen that was already used")
        }
        }
    }

    /// The output picked while the engine is made in the background reaches that engine.
    @Test func outputPickedDuringTheStartIsUsed() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let out = AudioOutputModel.shared, before = out.choice, m = PerformModel()
            defer { out.set(before); m.stopAudio(); out.engine = PerformModel.shared.engine }
            out.engine = nil
            m.startAudioInBackground()
            out.choose(OutputDeviceEntry(uid: "test-uid", name: "Test interface", channels: 4))
            m.startAudio()   // takes the pending engine
            #expect(m.engine != nil && out.engine === m.engine)
            #expect(out.handedToEngine?.uid == "test-uid", "the engine still has the output from before")
        }
    }

    /// A background read of the controller's map taken before an edit lands after it: the edit stays (on screen and on
    /// disk). And after audio stops and starts, the monitor shows the new engine's messages.
    @Test func controllerEditsAndMonitorSurviveLateReads() async throws {
        try await SharedStateGate.run {
        try await PerformLayoutTests.withDefaults {
            UIQAEnv.setUp()
            let m = PerformModel.shared, c = CtlModel.shared
            m.startAudio()
            let h = UIHost(size: UIHost.fullScreen1512) { NSViewHolder() }
            defer { h.close() }
            c.appear(); h.pump(0.5); c.disappear()
            c.pollQueue.sync {}; h.pump(0.1)
            c.appear(); c.pollQueue.sync {}; h.pump(0.3)
            let map = try #require(c.map)
            let gone = try #require(map.inputs.first), other = try #require(map.inputs.last)
            #expect(gone != other)
            c.remove(gone)
            c.pollQueue.sync {}; h.pump(0.3)
            // A change the poll sees (a message in), read in the background but not landed yet; then an edit on main.
            m.engine?.midiIn([0x96, 0x00, 0x7F])
            _ = try ControllerAPI.call(try #require(m.engine), "map.set_inputs", key: "inputs", value: map.inputs, as: Bool.self)
            c.forgetPoll()
            c.pollInBackground(); c.pollQueue.sync {}
            c.remove(other)
            let edited = try #require(c.map).inputs
            #expect(!edited.contains(other))
            h.pump(0.05)
            #expect(c.map?.inputs == edited, "a read from before the edit replaced it")
            #expect(c.saved.first { $0.id == c.map?.id }?.inputs == edited, "and was saved to disk")

            for _ in 0..<20 { m.engine?.midiIn([0x96, 0x00, 0x7F, 0x96, 0x00, 0x00]) }
            c.poll()
            #expect((c.monitor.last?.seq ?? 0) > 20)
            m.stopAudio(); m.startAudio()
            m.engine?.midiIn([0x96, 0x01, 0x7F])
            c.poll()
            #expect(c.monitor.count == 1, "the new engine's messages aren't shown (\(c.monitor.count))")
            c.disappear()
        }
        }
    }

    /// Stop audio while a track is loading: the load must not mark a deck of the stopped audio as loaded.
    @Test func stoppingAudioDropsALoadUnderWay() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let m = PerformModel.shared
            m.startAudio()
            let before = m.loadToken(0)
            m.stopAudio()
            #expect(m.loadToken(0) > before, "a load under way still counts as current")
            m.startAudio()
        }
    }

    /// Pause (or removing the last track) while a track is still loading: it stays silent when it's ready.
    @Test func pauseWhileLoadingIsKept() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let wav = TestAudio.wav()
            let api = APIClient()
            let p = PlayerStore(api: api, library: LibraryStore(api: api))
            p.publishesNowPlaying = false
            p.useFileForTesting(wav, id: "a")
            p.play(ids: ["a"])
            try await Task.sleep(for: .milliseconds(200))
            #expect(p.isPlaying, "plays when loaded")
            p.play(ids: ["a"]); p.pause()
            try await Task.sleep(for: .milliseconds(200))
            #expect(!p.isPlaying, "it started after Pause")
            p.play(ids: ["a"]); p.removeFromQueue(at: [0])
            try await Task.sleep(for: .milliseconds(200))
            #expect(!p.isPlaying && p.position == nil, "it started with an empty queue")
        }
    }

    /// Esc while renaming a playlist in Perform's sidebar: the old name back, and the row is a label again.
    @Test func escapeEndsASidebarRename() async throws {
        try await SharedStateGate.run {
        try await PerformLayoutTests.withDefaults {
            UIQAEnv.setUp()
            let app = AppModel(route: Route(.perform), snapshot: true)
            let json = #"{"tracks":[],"spaces":{},"clusters":{},"families":{},"spaceList":[],"defaultSpace":"","playlists":[{"id":1,"name":"Warm-up","kind":"playlist","ids":[],"version":1}],"folders":[],"liked":[],"rbPlaylists":[],"rekordbox":{}}"#
            app.library.apply(try JSONDecoder().decode(LibraryPayload.self, from: Data(json.utf8)))
            let h = UIHost(size: UIHost.fullScreen1512) { RootView().environment(app) }
            defer { h.close() }
            h.pump(1)
            let pane = try #require(PerformBrowserPaneView.current)
            let side = try #require(Self.find(pane, PerformSidebarView.self))
            #expect(app.playlists.playlists.count == 1)
            pane.state.renaming = 1
            h.pump(0.3)
            try await Task.sleep(for: .milliseconds(200))   // the edit starts in a main-queue block: not in a pump
            let cell = try #require((0..<side.table.numberOfRows).lazy.compactMap {
                side.table.view(atColumn: 0, row: $0, makeIfNecessary: true) as? SidebarCell }.first { $0.name.isEditable })
            let ed = try #require(cell.name.currentEditor() as? NSTextView)
            ed.string = "Typed"
            ed.doCommand(by: #selector(NSResponder.cancelOperation(_:)))
            h.pump(0.3)
            #expect(!cell.name.isEditable && cell.name.stringValue == "Warm-up", "still a field: \(cell.name.stringValue)")
            #expect(app.playlists.playlist(1)?.name == "Warm-up")
        }
        }
    }
}
}

import SwiftUI
private struct NSViewHolder: View { var body: some View { Color.black } }
