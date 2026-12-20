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
            Page(name: "Search", route: Route(.search, "q:Test track")), Page(name: "Discover", route: Route(.discover)),
            Page(name: "Library", route: Route(.library)), Page(name: "Playlists", route: Route(.playlists, "1")),
            Page(name: "Liked", route: Route(.liked)), Page(name: "Downloads", route: Route(.downloads)),
            Page(name: "Perform", route: Route(.perform)), Page(name: "Lighting", route: Route(.lighting)),
            Page(name: "Controllers", route: Route(.controllers)), Page(name: "Sync", route: Route(.sync)),
            Page(name: "Settings", route: Route(.settings)),
        ]
        for s in ["database", "tags", "sound", "library", "downloads", "phone", "wifi", "about"] {
            p.append(Page(name: "Settings › \(s)", route: Route(.settings, s)))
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
                  apply: { _ in UserDefaults.standard.set(true, forKey: "sidebar.collapsed") },
                  undo: { _ in UserDefaults.standard.removeObject(forKey: "sidebar.collapsed") }),
        LintState(name: "sidebar wide",
                  apply: { _ in UserDefaults.standard.set(360.0, forKey: "sidebar.width") },
                  undo: { _ in UserDefaults.standard.removeObject(forKey: "sidebar.width") }),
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
    ]

    static let fullSizes: [CGSize] = [CGSize(width: 1512, height: 982), CGSize(width: 1512, height: 945)]
    static let otherSizes: [CGSize] = [CGSize(width: 1352, height: 841), CGSize(width: 1800, height: 1132),
                                       CGSize(width: 1920, height: 1080), CGSize(width: 2560, height: 1440)]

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
        s.insert(longPlaylist)
        return s
    }

    // MARK: run

    struct Result { var violations: [UILint.Violation] = []; var runs = 0; var checkTime = 0.0 }

    static func lint(_ h: UIHost, _ app: AppModel, page: Page, state: LintState, data: Set<String>, into r: inout Result) async {
        app.router.go(page.route.screen, page.route.param)
        if state.name == "toast" {
            await state.apply(app)   // again: a screen may have raised its own toast over ours
            h.pump(0.45)
        } else {
            h.pump(0.2)
            await Task.yield()
            // Toasts a screen raises by itself (no library database here: "… isn't open yet") float by design and
            // are checked in the "toast" state; dismissed, so they hide nothing (and aren't caught half-way in).
            if app.toasts.current != nil { app.toasts.dismiss(); h.pump(0.4) }
        }
        h.pump(0.1)
        var o = UILint.Options()
        o.dataStrings = data
        o.ignore = UILintAllow.ignore
        let c0 = Date()
        let v = UILint.check(host: h, screen: page.name, state: state.name, options: o)
        r.checkTime += Date().timeIntervalSince(c0)
        r.runs += 1
        r.violations += v
        if !v.isEmpty, let dir = ProcessInfo.processInfo.environment["SUMMIT_UILINT_SHOTS"] {
            try? FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
            let n = "\(page.name)-\(state.name)-\(Int(h.size.width))x\(Int(h.size.height))".replacingOccurrences(of: " ", with: "_").replacingOccurrences(of: "›", with: "-")
            h.savePNG("\(dir)/\(n).png")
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
                    UserDefaults.standard.removeObject(forKey: "sidebar.collapsed"); UserDefaults.standard.removeObject(forKey: "sidebar.width") }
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
                    for page in pages where st.applies(page.route.screen) {
                        await lint(h, app, page: page, state: st, data: data, into: &r)
                    }
                    await st.undo(app)
                }
                h.close()
            }
            report(r, label)
            print(String(format: "uilint %@: %d screen states in %.1fs (checks %.1fs), %d violations", label, r.runs, Date().timeIntervalSince(t0), r.checkTime, r.violations.count))
            #expect(r.violations.isEmpty, "UI lint (\(label)): \(r.violations.count) violations\n\(r.violations.map(\.description).joined(separator: "\n"))")
        }
    }

    // MARK: tests

    @Test func everyScreenEveryStateAt1512x982() async throws {
        try await Self.run(sizes: [Self.fullSizes[0]], states: Self.states, payload: try Self.payload(), label: "1512×982")
    }

    @Test func everyScreenEveryStateAt1512x945() async throws {
        try await Self.run(sizes: [Self.fullSizes[1]], states: Self.states, payload: try Self.payload(), label: "1512×945")
    }

    @Test func everyScreenAtTheOtherFullScreenSizes() async throws {
        try await Self.run(sizes: Self.otherSizes, states: [Self.states[0]], payload: try Self.payload(), label: "other sizes")
    }

    @Test func everyScreenWithAnEmptyLibrary() async throws {
        try await Self.run(sizes: [Self.fullSizes[0]], states: [Self.states[0]], payload: try Self.payload(count: 0), label: "empty library")
    }
}
}

/// [uilint] Designed exceptions to the UI lint, each with its reason. Keep it short: fix the layout instead.
enum UILintAllow {
    static let toastText = "Saved 12 tracks to"

    @MainActor static func ignore(_ v: UILint.Violation) -> Bool {
        // A toast floats over the screen by design (it goes away by itself and has a ×).
        if v.state == "toast", v.kind == .textOverlap || v.kind == .controlsOverlap,
           [v.a, v.b ?? ""].contains(where: { $0.contains(toastText) || $0.contains("\"OPEN\"") || $0.contains("\"Dismiss\"") }) { return true }
        // Designed: "HOT / CUES" is a two-line label beside the pads (DeckView.pads, lineLimit(2)).
        if v.kind == .wrapped, v.a == "text \"HOT CUES\"" { return true }
        return false
    }
}
