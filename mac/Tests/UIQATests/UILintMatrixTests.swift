import AppKit
import SwiftUI
import Testing
import SummitKit
import SummitUI
@testable import Summit

/// [uilint] Every sidebar screen (and each Settings section) × the states that change layout × the full-screen sizes,
/// each linted with `UILint.check` (generic invariants: nothing crosses its region or the window, no overlapping
/// controls or texts, short labels on one line, no "…" in numbers or labels, no text cut by a clip).
///
/// One host per size; screens and states are switched on it (like the app), so the matrix runs in well under a minute
/// or two. 1512×982 (the user's full screen, menu bar hidden) and 1512×945 get every screen × every state; the other
/// sizes every screen in its default state. `SUMMIT_UILINT_REPORT=<file>` writes every violation (also the allowed
/// ones) to a file; `SUMMIT_UILINT_SHOTS=<dir>` saves a PNG of each state with violations.
extension UIQA {
@MainActor @Suite(.serialized, .enabled(if: ProcessInfo.processInfo.environment["SUMMIT_UILINT"] == "1",
                                        "UI lint runs in a process of its own (it turns accessibility on): scripts/uiqa.sh"))
struct UILintMatrixTests {

    // MARK: matrix

    struct Page: Sendable {
        var name: String
        var route: Route
    }

    static let pages: [Page] = {
        var p: [Page] = [
            Page(name: "Map", route: Route(.map)), Page(name: "Loudness", route: Route(.tagging)), Page(name: "Tree", route: Route(.tree)),
            Page(name: "Search", route: Route(.search, "q:Test track")),
            Page(name: "Search (long query)", route: Route(.search, "q:\(longTitle) \(longArtist)")),
            Page(name: "Discover", route: Route(.discover)),
            Page(name: "Library", route: Route(.library)), Page(name: "Playlists", route: Route(.playlists, "1")),
            Page(name: "Liked", route: Route(.liked)),
            Page(name: "Perform", route: Route(.perform)), Page(name: "Lighting", route: Route(.lighting)),
            Page(name: "Controllers", route: Route(.controllers)), Page(name: "Sync", route: Route(.sync)),
            Page(name: "Settings", route: Route(.settings)),
        ]
        for s in ["database", "tags", "sound", "library", "phone", "wifi", "about"] {
            p.append(Page(name: "Settings › \(s)", route: Route(.settings, s)))
        }
        // SUMMIT_UILINT_PAGES=Perform,Lighting: only those pages (an agent's targeted run).
        if let only = ProcessInfo.processInfo.environment["SUMMIT_UILINT_PAGES"] {
            let names = Set(only.split(separator: ",").map { $0.trimmingCharacters(in: .whitespaces) })
            p = p.filter { names.contains($0.name) }
        }
        return p
    }()

    /// A state that changes layout: applied before the screen is shown, undone after.
    struct LintState: Sendable {
        var name: String
        var applies: @Sendable (Screen) -> Bool = { _ in true }
        var apply: @MainActor @Sendable (AppModel) async -> Void = { _ in }
        var undo: @MainActor @Sendable (AppModel) async -> Void = { _ in }
    }

    static let longTitle = "An Extremely Long Track Title That Goes On (Extended Club Mix Featuring Somebody Else)"
    static let longArtist = "The Very Long Named Artist Collective & Friends Orchestra"
    static let longPlaylist = "Late night warm-up set for the rooftop, slow builds and deep grooves only"

    static let states: [LintState] = [
        LintState(name: "default"),
        LintState(name: "sidebar collapsed",
                  apply: { _ in ShellPrefs.collapsed = true },
                  undo: { _ in ShellPrefs.collapsed = false }),
        LintState(name: "sidebar wide",
                  apply: { _ in ShellPrefs.setStoredWidth(360.0) },
                  undo: { _ in ShellPrefs.setStoredWidth(nil) }),
        LintState(name: "help on",
                  apply: { _ in HelpLayer.shared.isOn = true },
                  undo: { _ in HelpLayer.shared.isOn = false }),
        LintState(name: "4 decks", applies: { $0 == .perform || $0 == .lighting },
                  apply: { _ in PerformModel.shared.deckCount = 4 },
                  undo: { _ in PerformModel.shared.deckCount = 2 }),
        LintState(name: "toast", apply: { app in
            app.toasts.show("Saved 12 tracks to “\(longPlaylist)” · 3 were already there", action: "Open", seconds: 60) {}
        }, undo: { app in app.toasts.dismiss() }),
        LintState(name: "library updated badge", apply: { app in app.updateFinished = true },
                  undo: { app in app.updateFinished = false }),
        // Decks loaded and playing: deck A the long title / artist (with a light show copied for it), deck B another.
        LintState(name: "decks playing (long title, show)", applies: { $0 == .perform || $0 == .lighting },
                  apply: { _ in await loadDecks() }, undo: { _ in unloadDecks() }),
        LintState(name: "4 decks playing", applies: { $0 == .perform || $0 == .lighting },
                  apply: { _ in PerformModel.shared.deckCount = 4; await loadDecks(4) },
                  undo: { _ in unloadDecks(); PerformModel.shared.deckCount = 2 }),
        defaultsState("perform side panel closed", ["perform.side": false], only: [.perform]),
        defaultsState("perform FX closed, decks compact", ["perform.fx.open": false, "perform.more": false], only: [.perform]),
        defaultsState("perform FX tab 2", ["perform.fx.tab": 1], only: [.perform]),
        defaultsState("lighting side: shows", ["light.side": "shows"], only: [.lighting]),
        defaultsState("lighting side: pixels", ["light.side": "pixels"], only: [.lighting]),
        defaultsState("lighting view: videos", ["light.view": "videos"], only: [.lighting]),
        songInTree,
        defaultsState("lighting panel wide", ["light.panelWidth": 600.0], only: [.lighting]),
    ]

    /// [sw-bugs] The Tree with a song (empty, its key hint is invisible, and so was a cut-off one).
    static let songInTree = LintState(name: "song in the tree", applies: { $0 == .tree }, apply: { _ in
        var s = TreeState()
        _ = s.plant(index: 0, tid: "t0")   // no neighbours: cards past the canvas's edge are cut on purpose
        TreeModel.shared.state = s
        // Both side panes dragged wide: the least room for the bar under the tree.
        UserDefaults.standard.set(520.0, forKey: "summit.tree.outline"); UserDefaults.standard.set(640.0, forKey: "summit.tree.pl")
    }, undo: { _ in
        TreeModel.shared.state = TreeState()
        for k in ["summit.tree.outline", "summit.tree.pl"] { UserDefaults.standard.removeObject(forKey: k) }
    })

    /// A state that is only remembered settings (`@AppStorage`).
    static func defaultsState(_ name: String, _ values: [String: any Sendable], only: Set<Screen>) -> LintState {
        LintState(name: name, applies: { only.contains($0) },
                  apply: { _ in for (k, v) in values { UserDefaults.standard.set(v, forKey: k) } },
                  undo: { _ in for k in values.keys { UserDefaults.standard.removeObject(forKey: k) } })
    }

    /// Loads the synthetic track on `n` decks (deck A as "t3", the long title) and plays them; a copy of a real light
    /// show (read only, long section names) is saved for "t3" when the rig has one.
    static func loadDecks(_ n: Int = 2) async {
        installShow(for: "t3")
        let m = PerformModel.shared
        let wav = TestAudio.wav()
        for d in 0..<n {
            try? await m.loadFileForTesting(wav, deck: d, id: d == 0 ? "t3" : "t\(d * 10)")
            if !m.decks[d].playing { m.togglePlay(d) }
        }
    }

    static func unloadDecks() {
        let m = PerformModel.shared
        for d in 0..<PerformModel.maxDecks {
            if m.decks[d].playing { m.togglePlay(d) }
            if m.trackIDs[d] != nil { m.eject(d) }
        }
    }

    static func installShow(for id: String) {
        let fm = FileManager.default
        let home = ProcessInfo.processInfo.environment["SUMMIT_REAL_HOME"].map { URL(fileURLWithPath: $0) } ?? fm.homeDirectoryForCurrentUser
        let src = home.appendingPathComponent("summit/data/lighting/shows")
        guard let file = (try? fm.contentsOfDirectory(at: src, includingPropertiesForKeys: [.fileSizeKey]))?
                .filter({ $0.pathExtension == "json" })
                .max(by: { ((try? $0.resourceValues(forKeys: [.fileSizeKey]).fileSize) ?? 0) < ((try? $1.resourceValues(forKeys: [.fileSizeKey]).fileSize) ?? 0) }),
              let data = try? Data(contentsOf: file),
              var json = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] else { return }
        if var secs = json["sections"] as? [[String: Any]] {
            for i in secs.indices { secs[i]["label"] = "\((secs[i]["label"] as? String) ?? "Section") extended mix breakdown" }
            json["sections"] = secs
        }
        var meta = json["meta"] as? [String: Any] ?? [:]
        meta["track_id"] = id
        json["meta"] = meta
        try? fm.createDirectory(at: LightModel.showsDir, withIntermediateDirectories: true)
        if let out = try? JSONSerialization.data(withJSONObject: json) { try? out.write(to: LightModel.showsDir.appendingPathComponent("\(id).json")) }
    }

    static let shellStates: Set<String> = ["default", "sidebar collapsed", "sidebar wide", "help on", "toast"]

    static let fullSizes: [CGSize] = [CGSize(width: 1512, height: 982), CGSize(width: 1512, height: 945)]
    /// The smallest and the largest full-screen size (the train's time budget: ≤ 3 min for the whole lint); the sizes
    /// in between are covered by the anchor tests (FullScreenLayoutTests, PerformLayoutTests…).
    static let otherSizes: [CGSize] = [CGSize(width: 1352, height: 841), CGSize(width: 2560, height: 1440)]

    // MARK: fixtures

    /// Tracks, a playlist with a long name, likes: every table and list has content (long titles / artists included).
    static func payload(count: Int = 60) throws -> LibraryPayload {
        let tracks = (0..<count).map { i in
            let title = i == 3 ? longTitle : "Test track \(i) with a fairly long title"
            let artist = i == 3 ? longArtist : "Artist \(i % 7)"
            return #"{"id":"t\#(i)","artist":"\#(artist)","title":"\#(title)","album":"Album \#(i % 4)","dur":\#(180 + i * 37),"ext":"wav","bpm":\#(120 + i % 10),"key":"\#(1 + i % 12)A","audition":60,"liked":\#(i % 5 == 0),"added":1792302055,"no":null}"#
        }.joined(separator: ",")
        let ids = (0..<min(count, 40)).map { "\"t\($0)\"" }.joined(separator: ",")
        let liked = stride(from: 0, to: count, by: 5).map { "\"t\($0)\"" }.joined(separator: ",")
        let json = #"{"tracks":[\#(tracks)],"spaces":{},"clusters":{},"families":{},"spaceList":[],"defaultSpace":"","playlists":[{"id":1,"name":"\#(longPlaylist)","kind":"playlist","ids":[\#(ids)],"version":1},{"id":2,"name":"Warm-up","kind":"playlist","ids":[\#(ids)],"version":1}],"folders":[],"liked":[\#(liked)],"rbPlaylists":[],"rekordbox":{}}"#
        return try JSONDecoder().decode(LibraryPayload.self, from: Data(json.utf8))
    }

    static func dataStrings(_ p: LibraryPayload) -> Set<String> {
        var s = Set<String>()
        for t in p.tracks { s.insert(t.title); s.insert(t.artist); s.insert(t.album) }
        for pl in p.playlists { s.insert(pl.name) }
        s.insert(longPlaylist); s.insert(longTitle); s.insert(longArtist)   // also typed queries (Search)
        return s
    }

    // MARK: run

    struct Result { var violations: [UILint.Violation] = []; var runs = 0; var checkTime = 0.0 }

    static func lint(_ h: UIHost, _ app: AppModel, page: Page, state: LintState, data: Set<String>, into r: inout Result) async {
        app.router.go(page.route.screen, page.route.param)
        if state.name == "toast" {
            // Again if a screen raised its own toast over ours (re-showing ours unchanged would animate it out and in).
            if app.toasts.current?.message.hasPrefix(UILintAllow.toastText) != true { await state.apply(app) }
            h.pump(0.45)
        } else {
            h.pump(0.05)
            await Task.yield()
            // Toasts a screen raises by itself (no library database here: "… isn't open yet") float by design and
            // are checked in the "toast" state; dismissed, so they hide nothing (and aren't caught half-way in).
            if app.toasts.current != nil { app.toasts.dismiss(); h.pump(0.4) }
        }
        // Settle: the shell regions stop moving (a sidebar sliding in or out, a deck strip re-laying out), up to 1.5 s.
        await settle(h, app, state)
        var o = UILint.Options()
        o.dataStrings = data
        o.ignore = UILintAllow.ignore
        let c0 = Date()
        let v = UILint.check(host: h, screen: page.name, state: state.name, options: o)
        r.checkTime += Date().timeIntervalSince(c0)
        r.runs += 1
        r.violations += v
        if !v.isEmpty || state.name == songInTree.name, let dir = ProcessInfo.processInfo.environment["SUMMIT_UILINT_SHOTS"] {
            try? FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
            let n = "\(page.name)-\(state.name)-\(Int(h.size.width))x\(Int(h.size.height))".replacingOccurrences(of: " ", with: "_").replacingOccurrences(of: "›", with: "-")
            h.savePNG("\(dir)/\(n).png")
        }
    }

    /// Pins the shell settings this state expects (another process sharing the defaults domain, or a screen, must not
    /// change them under the test), then pumps until the region frames are the same twice in a row.
    static func settle(_ h: UIHost, _ app: AppModel, _ state: LintState) async {
        let d = UserDefaults.standard
        let collapsed = state.name == "sidebar collapsed"
        if ShellPrefs.collapsed != collapsed { ShellPrefs.collapsed = collapsed }
        if state.name != "sidebar wide", ShellPrefs.storedWidth != nil { ShellPrefs.setStoredWidth(nil) }
        // Everything big that is drawn (sidebar, panels, toasts, columns), to the point: animations move these.
        func signature() -> [CGRect] {
            guard let top = h.host.layer else { return [] }
            var out: [CGRect] = []
            func walk(_ l: CALayer) {
                if l.isHidden || l.opacity < 0.02 { return }
                let f = l.convert(l.bounds, to: top)
                if f.width >= 150, f.height >= 20, !(l is CAMetalLayer) {
                    out.append(CGRect(x: f.minX.rounded(), y: f.minY.rounded(), width: f.width.rounded(), height: f.height.rounded()))
                }
                for c in l.sublayers ?? [] { walk(c) }
            }
            walk(top)
            return out
        }
        // [sw-bugs] Screens built at idle sit unhidden under the shown one for a moment, which covers them: not a layout.
        func container(_ v: NSView) -> KeptScreensHost.Container? {
            if let c = v as? KeptScreensHost.Container { return c }
            for s in v.subviews { if let c = container(s) { return c } }
            return nil
        }
        if let c = container(h.host) { for _ in 0..<40 where !c.onlyShownIsVisible { h.pump(0.05) } }
        var last = signature()
        for _ in 0..<20 {
            h.pump(0.08)
            let now = signature()
            if now == last { return }
            last = now
        }
    }

    static func report(_ r: Result, _ name: String) {
        guard let path = ProcessInfo.processInfo.environment["SUMMIT_UILINT_REPORT"] else { return }
        let text = r.violations.map(\.description).joined(separator: "\n") + "\n"
        if let fh = FileHandle(forWritingAtPath: path) { fh.seekToEndOfFile(); fh.write(Data(text.utf8)); fh.closeFile() }
        else { try? text.write(toFile: path, atomically: true, encoding: .utf8) }
    }

    static func run(sizes: [CGSize], states: [LintState], payload p: LibraryPayload, label: String) async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let saved = (HelpLayer.shared.isOn, PerformModel.shared.deckCount)
            defer { HelpLayer.shared.isOn = saved.0; PerformModel.shared.deckCount = saved.1
                    ShellPrefs.collapsed = false; ShellPrefs.setStoredWidth(nil) }
            HelpLayer.shared.isOn = false
            let t0 = Date()
            var r = Result()
            let data = dataStrings(p)
            for size in sizes {
                let app = AppModel(route: Route(.library), snapshot: true)
                app.library.apply(p)
                app.playlists.apply(p)
                let h = UIHost(size: size) { RootView().environment(app) }
                h.pump(0.5)
                #expect(h.actualSize == size)
                // State-major: a state's own animation (the sidebar sliding, decks re-laying out) runs once.
                for st in states {
                    await st.apply(app)
                    h.pump(0.45)
                    // Settings sections (one scroll view): only the states that change the shell around them.
                    for page in pages where st.applies(page.route.screen)
                        && (!page.name.hasPrefix("Settings ›") || shellStates.contains(st.name)) {
                        await lint(h, app, page: page, state: st, data: data, into: &r)
                    }
                    await st.undo(app)
                }
                h.close()
            }
            report(r, label)
            let known = r.violations.filter(UILintAllow.isKnown)
            r.violations.removeAll(where: UILintAllow.isKnown)
            if !known.isEmpty {
                print("uilint \(label): \(known.count) known violations (being fixed elsewhere; see UILintAllow.known):\n"
                      + known.map(\.description).joined(separator: "\n"))
            }
            print(String(format: "uilint %@: %d screen states in %.1fs (checks %.1fs), %d violations", label, r.runs, Date().timeIntervalSince(t0), r.checkTime, r.violations.count))
            #expect(r.violations.isEmpty, "UI lint (\(label)): \(r.violations.count) violations\n\(r.violations.map(\.description).joined(separator: "\n"))")
        }
    }

    // MARK: tests

    @Test func everyScreenEveryStateAt1512x982() async throws {
        try await Self.run(sizes: [Self.fullSizes[0]], states: Self.states, payload: try Self.payload(), label: "1512×982")
    }

    /// 37 pt shorter: the states that change what fits vertically (the rest only change widths, checked at 982).
    @Test func everyScreenTallStatesAt1512x945() async throws {
        let tall: Set<String> = ["default", "help on", "toast", "4 decks playing", "lighting side: shows", "lighting side: pixels", "song in the tree"]
        try await Self.run(sizes: [Self.fullSizes[1]], states: Self.states.filter { tall.contains($0.name) }, payload: try Self.payload(), label: "1512×945")
    }

    @Test func everyScreenAtTheOtherFullScreenSizes() async throws {
        try await Self.run(sizes: Self.otherSizes, states: [Self.states[0], Self.songInTree], payload: try Self.payload(), label: "other sizes")
    }

    @Test func everyScreenWithAnEmptyLibrary() async throws {
        try await Self.run(sizes: [Self.fullSizes[0]], states: [Self.states[0]], payload: try Self.payload(count: 0), label: "empty library")
    }
}
}

/// [uilint] Designed exceptions to the UI lint, each with its reason. Keep it short: fix the layout instead.
enum UILintAllow {
    /// Found by the lint and owned by another branch that is fixing them: printed, not failed. Remove an entry when its
    /// fix lands (the run prints what is still found). Match: kind, screen, the start of the first component, a word of the state.
    static let known: [(UILint.Violation.Kind, String, String, String)] = [
        // Lighting (agent lightfit): status strip and panel.
        (.wrapped, "Lighting", "text", ""),   // "Not running", "No output", "44 fps", "9 µs" in the status strip
        (.truncated, "Lighting", "text", ""),   // "Not running", "SoundSwitch script", "Load it on a deck to click-seek"
        (.wrapped, "Lighting", "text \"LIGHT SHOWS\"", ""),
        (.truncated, "Lighting", "drawing in button \"SHOCKWAVE\"", ""),
        (.truncated, "Lighting", "drawing in button \"SNARE SPARKS\"", ""),
        (.offWindow, "Lighting", "", "pixels"),   // Pixel bars tab: its grid runs past the window's right edge
    ]

    static func isKnown(_ v: UILint.Violation) -> Bool {
        known.contains { $0.0 == v.kind && $0.1 == v.screen && v.a.hasPrefix($0.2) && ($0.3.isEmpty || v.state.contains($0.3)) }
    }

    static let toastText = "Saved 12 tracks to"

    @MainActor static func ignore(_ v: UILint.Violation) -> Bool {
        // A toast floats over the screen by design (it goes away by itself and has a ×).
        if v.state == "toast", v.kind == .textOverlap || v.kind == .controlsOverlap,
           [v.a, v.b ?? ""].contains(where: { $0.contains(toastText) || $0.contains("\"OPEN\"") || $0.contains("\"Dismiss\"") }) { return true }
        // Designed: the Tree is a pannable, zoomable canvas; nodes at its edge are cut by the canvas clip like rows in
        // a scroll view.
        if v.kind == .clipped, v.screen == "Tree", v.a.hasPrefix("text") { return true }
        // Designed: "HOT / CUES" is a two-line label beside the pads (DeckView.pads, lineLimit(2)).
        if v.kind == .wrapped, v.a == "text \"HOT CUES\"" { return true }
        // Designed: track-browser rows (Perform and Lighting) cut a long "title  ·  artist" with "…" like any track
        // list; the full text is the row's tooltip (BrowserTable, title column).
        if v.kind == .truncated, v.screen == "Lighting" || v.screen == "Perform", v.a.hasPrefix("label \"Test track") { return true }
        // [aklight] The same for Lighting's Tracks tab, now Perform's AppKit browser pane: any row label inside the
        // browser table (its titles are the library's, not "Test track …").
        if v.kind == .truncated, v.screen == "Lighting", v.a.hasPrefix("label"),
           let t = UIAnchors.frames["br.table"], t.insetBy(dx: -1, dy: -1).contains(v.aFrame) { return true }
        return false
    }
}
