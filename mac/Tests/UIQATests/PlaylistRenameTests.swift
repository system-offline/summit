import AppKit
import SummitKit
import SwiftUI
import Testing
@testable import Summit
@testable import SummitUI

/// Renaming on the Playlists screen: the field stays open until Return / Esc / a click away, whatever started it and
/// whatever the library does meanwhile, and what was typed is saved.
extension UIQA {
@MainActor @Suite(.serialized) struct PlaylistRenameTests {
    enum Start: String, CaseIterable { case pencil, shownRow, otherRow, folder }

    static func setUp() throws -> (AppModel, UIHost, PlaylistsRootView) {
        UIQAEnv.setUp()
        PlaylistsUI.shared.renaming = nil
        let app = AppModel(route: Route(.playlists, "1"), snapshot: true)
        let json = #"{"tracks":[],"spaces":{},"clusters":{},"families":{},"spaceList":[],"defaultSpace":"","playlists":[{"id":1,"name":"Warm-up","kind":"playlist","ids":[],"version":1},{"id":2,"name":"Peak","kind":"playlist","ids":[],"version":1}],"folders":[{"id":7,"name":"Gigs"}],"liked":[],"rbPlaylists":[],"rekordbox":{}}"#
        let p = try JSONDecoder().decode(LibraryPayload.self, from: Data(json.utf8))
        app.library.apply(p); app.playlists.apply(p)
        let h = UIHost(size: UIHost.fullScreen1512) { RootView().environment(app) }
        h.pump(1)
        return (app, h, try #require(PlaylistRowsDrawnTests.root(h.host)))
    }
    /// Main-queue blocks run between awaits, not inside a pump.
    static func settle(_ h: UIHost) async throws {
        for _ in 0..<4 { h.pump(0.05); try await Task.sleep(for: .milliseconds(60)) }
    }
    static func editor(_ h: UIHost) -> NSTextView? {
        guard let t = h.window.firstResponder as? NSTextView, t.isFieldEditor, t.window != nil else { return nil }
        return t
    }
    static func begin(_ s: Start, _ r: PlaylistsRootView) {
        switch s {
        case .pencil: r.detail.beginRename()
        case .shownRow: PlaylistsUI.shared.renaming = .playlist(1)
        case .otherRow: PlaylistsUI.shared.renaming = .playlist(2)
        case .folder: PlaylistsUI.shared.renaming = .folder(7)
        }
    }
    static func name(_ s: Start, _ app: AppModel) -> String? {
        switch s {
        case .pencil, .shownRow: app.playlists.playlist(1)?.name
        case .otherRow: app.playlists.playlist(2)?.name
        case .folder: app.playlists.folder(7)?.name
        }
    }

    @Test(arguments: Start.allCases)
    func staysOpenAndSaves(_ s: Start) async throws {
        try await SharedStateGate.run {
            let (app, h, r) = try Self.setUp()
            defer { h.close(); PlaylistsUI.shared.renaming = nil }
            Self.begin(s, r)
            try await Self.settle(h)
            let ed = try #require(Self.editor(h), "\(s): no text field has the keyboard (first responder \(String(describing: h.window.firstResponder)), renaming \(String(describing: PlaylistsUI.shared.renaming)))")
            ed.selectAll(nil)
            ed.insertText("Typed", replacementRange: ed.selectedRange())
            ed.doCommand(by: #selector(NSResponder.insertNewline(_:)))
            // At once: there is no database here, so the store takes the name back when its write fails.
            #expect(Self.name(s, app) == "Typed", "\(s): saved \(Self.name(s, app) ?? "-")")
            try await Self.settle(h)
            #expect(PlaylistsUI.shared.renaming == nil)
        }
    }

    /// A download landing (another playlist's count changes) or the mouse passing over the row while typing.
    @Test(arguments: Start.allCases)
    func survivesARefresh(_ s: Start) async throws {
        try await SharedStateGate.run {
            let (app, h, r) = try Self.setUp()
            defer { h.close(); PlaylistsUI.shared.renaming = nil }
            Self.begin(s, r)
            try await Self.settle(h)
            let ed = try #require(Self.editor(h), "\(s): no text field has the keyboard")
            ed.selectAll(nil)
            ed.insertText("Half", replacementRange: ed.selectedRange())
            let c = r.treeCoordinator
            if s == .folder, let row = c.row(forKey: "folder:7") { c.hover(row, true); c.hover(row, false) }
            else { app.playlists.add(["zz"], to: s == .otherRow ? 1 : 2) }
            try await Self.settle(h)
            #expect(Self.editor(h)?.string == "Half", "\(s): the field closed while typing (name now \(Self.name(s, app) ?? "-"))")
        }
    }

    /// Smart rules: after a rule above is removed, the menus of the ones below still change their own rule.
    @Test func ruleMenusFollowTheirRule() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let app = AppModel(route: Route(.playlists), snapshot: true)
            let m = SmartEditorModel.shared
            defer { m.close() }
            m.draft = .group(any: false, [.rule(.bpm), .rule(.title), .rule(.artist)])
            let v = PLSmartEditorView(app: app, model: m)
            v.frame = NSRect(x: 0, y: 0, width: 900, height: 300)
            v.refresh()
            m.remove([0])          // BPM goes: title is now rule 0, artist rule 1
            v.refresh()
            @MainActor func popUps(_ r: NSView) -> [PLPopUp] { r.subviews.flatMap { ($0 as? PLPopUp).map { [$0] } ?? popUps($0) } }
            let pop = try #require(popUps(v).first)
            pop.selectItem(at: 1)
            pop.sendAction(pop.action, to: pop.target)
            #expect(m.draft.children.map(\.op) == ["is", "contains"], "the first line's menu changed \(m.draft.children.map { "\($0.field.rawValue) \($0.op)" })")
        }
    }

    // MARK: Perform's sidebar

    static func sidebar(_ app: AppModel, _ h: UIHost) throws -> (PerformBrowserPaneView, PerformSidebarView) {
        let pane = try #require(PerformBrowserPaneView.onScreen)
        return (pane, try #require(ReleaseBugsTests.find(pane, PerformSidebarView.self)))
    }
    static func performApp() throws -> (AppModel, UIHost) {
        UIQAEnv.setUp()
        let app = AppModel(route: Route(.perform), snapshot: true)
        let json = #"{"tracks":[],"spaces":{},"clusters":{},"families":{},"spaceList":[],"defaultSpace":"","playlists":[{"id":1,"name":"Warm-up","kind":"playlist","ids":[],"version":1},{"id":2,"name":"Peak","kind":"playlist","ids":[],"version":1}],"folders":[],"liked":[],"rbPlaylists":[],"rekordbox":{}}"#
        app.library.apply(try JSONDecoder().decode(LibraryPayload.self, from: Data(json.utf8)))
        let h = UIHost(size: UIHost.fullScreen1512) { RootView().environment(app) }
        h.pump(1)
        return (app, h)
    }
    static func rowOf(_ name: String, _ side: PerformSidebarView) -> Int? {
        (0..<side.table.numberOfRows).first {
            (side.table.view(atColumn: 0, row: $0, makeIfNecessary: true) as? SidebarCell)?.face.name == name }
    }

    /// A real double-click (press, release, press, release) on the row, as its tooltip says.
    @Test func doubleClickRenamesInPerform() async throws {
        try await SharedStateGate.run {
        try await PerformLayoutTests.withDefaults {
            let (app, h) = try Self.performApp()
            defer { h.close() }
            let (pane, side) = try Self.sidebar(app, h)
            let row = try #require(Self.rowOf("Warm-up", side))
            let r = side.table.rect(ofRow: row)
            let p = side.table.convert(NSPoint(x: r.minX + 70, y: r.midY), to: nil)
            @MainActor func ev(_ t: NSEvent.EventType, _ n: Int) -> NSEvent {
                NSEvent.mouseEvent(with: t, location: p, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                   windowNumber: h.window.windowNumber, context: nil, eventNumber: n, clickCount: n, pressure: t == .leftMouseDown ? 1 : 0)!
            }
            for n in 1...2 {
                UIQAEvents.post(ev(.leftMouseUp, n))   // waiting for the table's tracking loop
                h.window.sendEvent(ev(.leftMouseDown, n))
            }
            #expect(pane.state.source == .playlist(1), "control: the clicks reached the row (\(pane.state.source))")
            #expect(pane.state.renaming == 1, "the double-click started no rename")
        }
        }
    }

    /// Rename on a second playlist while the first is being typed: each keeps its own name.
    @Test func secondRenameKeepsNamesApart() async throws {
        try await SharedStateGate.run {
        try await PerformLayoutTests.withDefaults {
            let (app, h) = try Self.performApp()
            defer { h.close() }
            let (pane, _) = try Self.sidebar(app, h)
            pane.state.renaming = 1
            try await Self.settle(h)
            let ed = try #require(Self.editor(h), "control: the first rename opened")
            ed.selectAll(nil)
            ed.insertText("Typed", replacementRange: ed.selectedRange())
            var names: Set<String> = []
            pane.state.renaming = 2
            for _ in 0..<20 {
                h.pump(0.01); try await Task.sleep(for: .milliseconds(5))
                names.insert(app.playlists.playlist(2)?.name ?? "-")
            }
            #expect(names == ["Peak"], "the second playlist was called \(names)")
        }
        }
    }

    /// Clicks on the Playlists list: a playlist row (control) and "New playlist" (no database here: a try shows an error toast).
    @Test func clicksInTheList() async throws {
        try await SharedStateGate.run {
            let (app, h, r) = try Self.setUp()
            defer { h.close(); PlaylistsUI.shared.renaming = nil }
            let t = r.treeScroll.documentView as! NSTableView
            @MainActor func click(_ row: Int) {
                let b = t.rect(ofRow: row), p = t.convert(NSPoint(x: b.midX, y: b.midY), to: nil)
                @MainActor func ev(_ k: NSEvent.EventType) -> NSEvent {
                    NSEvent.mouseEvent(with: k, location: p, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                       windowNumber: h.window.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: k == .leftMouseDown ? 1 : 0)!
                }
                UIQAEvents.post(ev(.leftMouseUp)); h.window.sendEvent(ev(.leftMouseDown))
            }
            click(try #require(r.treeCoordinator.row(forKey: "2")))
            try await Self.settle(h)
            #expect(app.router.route.param == "2", "control: a playlist row opens it (\(app.router.route.param ?? "-"))")
            let before = app.toasts.history.count
            click(0)
            try await Self.settle(h)
            #expect(app.toasts.history.count > before, "New playlist: nothing was tried")
            print("DIAG toasts \(app.toasts.history)")
        }
    }

    /// A second rename while the first field is open on the Playlists screen: both keep their own names.
    @Test func secondRenameInTheList() async throws {
        try await SharedStateGate.run {
            let (app, h, r) = try Self.setUp()
            defer { h.close(); PlaylistsUI.shared.renaming = nil }
            for first in [Start.pencil, .otherRow] {
                Self.begin(first, r)
                try await Self.settle(h)
                let ed = try #require(Self.editor(h), "\(first): opened")
                ed.selectAll(nil); ed.insertText("Typed", replacementRange: ed.selectedRange())
                PlaylistsUI.shared.renaming = .folder(7)
                var folder: Set<String> = []; let saved: Bool
                for _ in 0..<20 {
                    h.pump(0.01); try await Task.sleep(for: .milliseconds(5))
                    folder.insert(app.playlists.folder(7)?.name ?? "-")
                }
                // The name itself is taken back at once here (no database): the message says which name was saved.
                saved = app.toasts.history.contains { $0.contains("Typed") && !$0.contains("Couldn") } || Self.name(first, app) == "Typed"
                #expect(folder == ["Gigs"] && saved, "\(first): folder \(folder), saved \(saved)")
                #expect(Self.editor(h)?.string == "Gigs", "\(first): the second field is open (\(Self.editor(h)?.string ?? "none"))")
                Self.editor(h)?.doCommand(by: #selector(NSResponder.cancelOperation(_:)))
                try await Self.settle(h)
            }
        }
    }

    /// "Replace it" belongs to the stick it was ticked for (scratch paths; nothing is exported).
    @Test func replaceItIsPerStick() throws {
        let m = ExpModel(core: nil)
        m.usbPath = "/scratch/A"; m.replaceForeign = true
        m.usbPath = "/scratch/A"
        #expect(m.replaceForeign, "the same stick keeps it")
        m.usbPath = "/scratch/B"
        #expect(!m.replaceForeign, "another stick asks again")
        m.replaceForeign = true
        m.volumesChanged()
        #expect(!m.replaceForeign, "a stick that was pulled out asks again")
    }

    /// Lighting's names are saved when the field is left without Return: here the whole editor closes.
    @Test func paletteNameIsSavedOnClose() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let cs = LColorSets.shared
            cs.ensureLoaded()
            let set = try #require(cs.sets.first)
            defer { cs.save([set] + cs.sets.dropFirst(), undoable: false) }
            @MainActor final class Shown: ObservableObject { @Published var on = true }
            struct Host: View { @ObservedObject var s: Shown; var body: some View { if s.on { LColorSetEditor() } else { Color.clear } } }
            let shown = Shown()
            let h = UIHost(size: UIHost.fullScreen1512) { Host(s: shown) }
            defer { h.close() }
            h.pump(0.5)
            @MainActor func fields(_ v: NSView) -> [NSTextField] { v.subviews.flatMap { (($0 as? NSTextField).map { [$0] } ?? []) + fields($0) } }
            let f = try #require(fields(h.host).first { $0.isEditable && $0.stringValue == set.name }, "the set's name field")
            h.window.makeFirstResponder(f)
            let ed = try #require(f.currentEditor() as? NSTextView)
            ed.selectAll(nil); ed.insertText("Typed set", replacementRange: ed.selectedRange())
            h.pump(0.2)
            shown.on = false
            h.pump(0.3)
            #expect(cs.sets.first?.name == "Typed set", "saved \(cs.sets.first?.name ?? "-")")
        }
    }

    /// Grid editor: the new tempo marker's BPM field and a memory cue's name field take the keyboard when they open.
    @Test func gridEditorFieldsTakeTheKeys() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let (core, uid, dir) = try GridCuesTests.makeTrack(kinds: ["beatgrid", "waveform"])
            defer { try? FileManager.default.removeItem(at: dir) }
            let m = GridEditorModel(uid: uid, core: core)
            let h = GridCuesTests.host(m, UIHost.fullScreen1512)
            defer { h.close() }
            h.pump(2)
            m.seek(10); m.addMarkerHere()
            try await Self.settle(h)
            let bpm = try #require(Self.editor(h), "the marker's BPM field is not focused")
            #expect(Double(bpm.string) != nil, "it holds the BPM (\(bpm.string))")
            for (c, code) in [("1", UInt16(18)), ("2", 19), ("8", 28)] {
                let e = try #require(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                    windowNumber: h.window.windowNumber, context: nil, characters: c, charactersIgnoringModifiers: c, isARepeat: false, keyCode: code))
                h.window.sendEvent(e)
                h.pump(0.03)
            }
            #expect((0..<8).allSatisfy { m.hotCue($0) == nil }, "typing a BPM set hot cues")
            #expect(Self.editor(h)?.string.hasSuffix("128") == true || Self.editor(h)?.string == "128", "typed: \(Self.editor(h)?.string ?? "no field")")
            m.pendingMarker = nil
            try await Self.settle(h)
        }
    }
}
}
