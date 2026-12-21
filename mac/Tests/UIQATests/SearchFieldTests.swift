import AppKit
import SwiftUI
import SummitUI
import Testing
@testable import Summit

/// [aksearch] The shared AppKit search field (`FlatSearchBox` / `NativeSearchField`):
/// - a keystroke evaluates no SwiftUI body (the parent re-renders once per typing pause, not per key) and costs
///   well under a frame on the main thread;
/// - Esc clears, Return commits at once, an outside change reaches the field;
/// - looks like `FlatSearchField` (side-by-side PNG with `SUMMIT_SEARCHFIELD_SHOTS=<dir>`).
extension UIQA {
@MainActor @Suite(.serialized) struct SearchFieldTests {
    @MainActor final class Probe { var bodies = 0; var text = "" }

    struct Parent: View {
        let probe: Probe
        @State var text = ""
        let focus: SearchFocus
        var body: some View {
            let _ = { probe.bodies += 1; probe.text = text }()
            VStack(alignment: .leading, spacing: 12) {
                Text(text.isEmpty ? "empty" : "query: \(text)")   // reads the text: re-renders when the binding changes
                NativeSearchField("Search", text: $text, focus: focus).frame(width: 360).uiAnchor("sf.new")
            }
            .padding(20).frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading).background(Tokens.bg)
        }
    }

    static func find(_ v: NSView) -> FlatSearchBox? { if let b = v as? FlatSearchBox { return b }; for s in v.subviews { if let b = find(s) { return b } }; return nil }
    static func editor(_ h: UIHost) -> NSTextView? { h.window.firstResponder as? NSTextView }

    @Test func keystrokesEvaluateNoBody() async throws {
        try await SharedStateGate.run {
            let probe = Probe(), focus = SearchFocus()
            let h = UIHost(size: CGSize(width: 600, height: 200)) { Parent(probe: probe, focus: focus) }
            defer { h.close() }
            h.pump(0.2)
            focus.focus()
            h.pump(0.1)
            #expect(focus.isFocused, "SearchFocus.focus() didn't focus the field")
            guard let ed = Self.editor(h) else { Issue.record("no field editor"); return }
            ed.insertText("d", replacementRange: ed.selectedRange())   // warm-up (first use of the text system in the process)
            let b0 = probe.bodies
            var worst = 0.0
            for ch in "eep house" {
                let t0 = CACurrentMediaTime()
                ed.insertText(String(ch), replacementRange: ed.selectedRange())
                h.window.displayIfNeeded(); CATransaction.flush()
                worst = max(worst, CACurrentMediaTime() - t0)
                RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.02))   // faster than the debounce
            }
            #expect(probe.bodies == b0, "typing evaluated the parent's body \(probe.bodies - b0)× (want 0 per keystroke)")
            #expect(worst < 0.016, "a keystroke took \(Int(worst * 1000)) ms on the main thread (budget 16; real screens: topBarFieldOnScreens)")
            print("searchfield: worst keystroke \(String(format: "%.2f", worst * 1000)) ms, bodies while typing \(probe.bodies - b0)")
            h.pump(0.3)   // the pause: one commit
            #expect(probe.text == "deep house")
            #expect(probe.bodies - b0 <= 2, "the commit re-rendered the parent \(probe.bodies - b0)×")
            // Esc clears (and commits at once).
            focus.focus(); h.pump(0.05)
            if let ed = Self.editor(h) { ed.doCommand(by: #selector(NSResponder.cancelOperation(_:))) }
            h.pump(0.05)
            #expect(probe.text == "", "Esc didn't clear")
            #expect(!focus.isFocused, "Esc didn't leave the field")
        }
    }

    /// Before / after at 100 %: FlatSearchField (SwiftUI) over FlatSearchBox (AppKit), empty, typed, focused.
    @Test func looksLikeFlatSearchField() async throws {
        guard let dir = ProcessInfo.processInfo.environment["SUMMIT_SEARCHFIELD_SHOTS"] else { return }
        try await SharedStateGate.run {
            struct Old: View {
                @State var a = ""
                @State var b = "acid techno"
                var body: some View {
                    VStack(spacing: 16) {
                        FlatSearchField("Search a vibe or a name", text: $a).frame(width: 360)
                        FlatSearchField("Search a vibe or a name", text: $b).frame(width: 360)
                    }
                }
            }
            struct New: View {
                @State var a = ""
                @State var b = "acid techno"
                var body: some View {
                    VStack(spacing: 16) {
                        NativeSearchField("Search a vibe or a name", text: $a).frame(width: 360)
                        NativeSearchField("Search a vibe or a name", text: $b).frame(width: 360)
                    }
                }
            }
            let h = UIHost(size: CGSize(width: 820, height: 120)) {
                HStack(alignment: .top, spacing: 40) { Old(); New() }.padding(20)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading).background(Tokens.bg)
            }
            defer { h.close() }
            h.pump(0.3)
            try? FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
            h.savePNG(dir + "/field-old-left-new-right.png")
        }
    }
    /// Focusing the top bar's field and typing in it on real screens (RootView, 2 decks playing): main-thread time of
    /// the focus click and of each keystroke, SwiftUI bodies evaluated. Prints a table; gates per keystroke.
    @Test func topBarFieldOnScreens() async throws {
        try await SharedStateGate.run {
        try await PerformLayoutTests.withDefaults {
            UIQAEnv.setUp()
            KeepAlive.screens = KeepAlive.defaultScreens
            let m = PerformModel.shared
            try await PerformLayoutTests.load(2)
            let app = AppModel(route: Route(.perform), snapshot: true)
            app.library.apply(try UIQALibrary.payload())
            let h = UIHost(size: CGSize(width: 1512, height: 982)) { RootView().environment(app) }
            defer { h.close() }
            h.pump(3.0)   // past the shell's idle prebuild of AppKit screens (2 s)
            for d in 0..<2 where !m.decks[d].playing { m.togglePlay(d) }
            defer { for d in 0..<PerformModel.maxDecks where m.decks[d].playing { m.togglePlay(d) } }
            var rows: [String] = []
            var worstKey = 0.0
            let screens: [Screen] = [.map, .discover, .tree, .settings, .downloads, .controllers, .sync, .tagging]
            for s in screens {
                app.router.go(s); h.pump(0.5)
                h.window.makeFirstResponder(nil); h.pump(0.1)
                guard let box = h.window.contentView.flatMap({ Self.findAll($0) })?.first(where: { $0.frame.width > 0 && $0.window != nil && !$0.isHiddenOrHasHiddenAncestor && $0.convert($0.bounds, to: nil).maxY > 900 }) else {
                    rows.append("\(s.rawValue): no top-bar field"); continue
                }
                BodyProbe.on = true; BodyProbe.reset()
                let t0 = CACurrentMediaTime()
                h.window.makeFirstResponder(box.field)
                h.window.displayIfNeeded(); CATransaction.flush()
                let focusT = CACurrentMediaTime() - t0
                let focusBodies = BodyProbe.total
                let focusReport = BodyProbe.report(limit: 4)
                RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.05))
                BodyProbe.reset()
                var keys: [Double] = []
                if let ed = Self.editor(h) {
                    for ch in "deep house" {
                        let k0 = CACurrentMediaTime()
                        ed.insertText(String(ch), replacementRange: ed.selectedRange())
                        h.window.displayIfNeeded(); CATransaction.flush()
                        keys.append(CACurrentMediaTime() - k0)
                        RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.03))
                    }
                }
                let keyBodies = BodyProbe.total
                BodyProbe.on = false
                worstKey = max(worstKey, keys.max() ?? 0)
                #expect(focusT < 0.010, "\(s.rawValue): focusing the top-bar field took \(Int(focusT * 1000)) ms (budget 10; measured 2-4)")
                #expect(keyBodies == 0 && focusBodies == 0, "\(s.rawValue): typing / focus evaluated SwiftUI bodies")
                rows.append("\(s.rawValue): focus \(String(format: "%.1f", focusT * 1000)) ms (\(focusBodies) bodies: \(focusReport.replacingOccurrences(of: "\n", with: "; "))), keys worst \(String(format: "%.2f", (keys.max() ?? 0) * 1000)) first \(String(format: "%.2f", (keys.first ?? 0) * 1000)) ms, \(keyBodies) bodies")
                box.text = ""
                h.window.makeFirstResponder(nil); h.pump(0.1)
            }
            print("searchfield topbar:\n" + rows.joined(separator: "\n"))
            #expect(worstKey < 0.012, "a keystroke in the top-bar field took \(Int(worstKey * 1000)) ms (budget 12; measured 2-8)")
        }
        }
    }
    static func findAll(_ v: NSView) -> [FlatSearchBox] {
        (v as? FlatSearchBox).map { [$0] } ?? v.subviews.flatMap { findAll($0) }
    }
    /// Before (SwiftUI SearchScreen) / after (SearchViewController) screenshots at both 14" full-screen sizes:
    /// empty, a name query, similar songs. `SUMMIT_SEARCH_SHOTS=<dir>`.
    @Test func searchScreenBeforeAfter() async throws {
        guard let dir = ProcessInfo.processInfo.environment["SUMMIT_SEARCH_SHOTS"] else { return }
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            try? FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
            defer { SearchViewController.legacy = false; ShellScreens.registerSearch() }
            for legacy in [true, false] {
                SearchViewController.legacy = legacy; ShellScreens.registerSearch()
                for size in [CGSize(width: 1512, height: 982), CGSize(width: 1512, height: 945)] {
                    for (name, route) in [("empty", Route(.search)), ("query", Route(.search, "q:Test track")), ("similar", Route(.search, "similar:3"))] {
                        let app = try LibraryShellLayoutTests.app(route)
                        if name != "empty" { app.router.searchQuery = name == "query" ? "Test track" : "" }
                        let h = UIHost(size: size) { RootView().environment(app) }
                        await Task.yield()
                        h.pump(1.0)
                        h.window.makeFirstResponder(nil); h.pump(0.1)
                        func classes(_ v: NSView) -> [String] { [String(describing: type(of: v))] + v.subviews.flatMap(classes) }
                        let cs = classes(h.window.contentView!)
                        print("searchshot \(legacy) \(name): appkit=\(cs.contains("SearchRootView")) tables=\(cs.filter { $0.contains("Table") }) q=\(app.router.searchQuery) mode=\(app.searchMode) n=\(app.library.tracks.count) songs=\(app.library.snapshot.songs("Test track").count)")
                        h.savePNG("\(dir)/\(legacy ? "before" : "after")-\(name)-\(Int(size.height)).png")
                        h.close()
                    }
                }
            }
        }
    }
}
}
