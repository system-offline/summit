import AppKit
import PerformEngine
import SwiftUI
import SummitUI
import Testing
@testable import Summit

/// [fixperf] Perform and the shared track browser (Perform's lower half and the Lighting screen's right panel) at every
/// full-screen size, 2 and 4 decks (English), in the screen's default state (no controller connected, the
/// user never touched the Controller panel):
/// - nothing in the browser header truncates (list title, search placeholder, legend) and Matches / Shift match /
///   Pairs / Pair keep their labels;
/// - the list keeps at least `minRows` rows and its TIME and GENRE columns are fully visible;
/// - no deck control disappears (KEY LOCK, the RANGE picker, hot cues, loops, stems), the stems hint isn't cut, and the
///   mixer's top row keeps a gap under the zoom strip;
/// - the Lighting browser at panel widths 280, 420 (default) and 60 %: header never truncates, rows kept, TIME and
///   GENRE visible at 420 and 60 %.
extension UIQA {
@MainActor @Suite(.serialized) struct PerformLayoutTests {
    /// (5 since the effects strip has its second row: the waveforms keep their height, and folding the strip gives the
    /// rows back.)
    static let minRows = 5
    static let rowHeight: CGFloat = 28
    static let tableHeader: CGFloat = 24
    /// FlatSearchField's chrome around its text: padding 8 + magnifier ~12 + spacing 6 + padding 8, plus the text
    /// field's own inset.
    static let searchChrome: CGFloat = 38

    /// Keys this suite resets to "never touched" (restored afterwards).
    static let keys = ["perform.ctl", "perform.ctlPanel", "perform.fx.open", "perform.side", "perform.more", "perform.matches",
                       "perform.shift", "perform.next", "perform.pairs", "perform.src", "light.panelWidth"]

    static func withDefaults<T>(_ body: () async throws -> T) async rethrows -> T {
        let d = UserDefaults.standard
        let saved = Dictionary(uniqueKeysWithValues: keys.compactMap { k in d.object(forKey: k).map { (k, $0) } })
        for k in keys { d.removeObject(forKey: k) }
        FastPrefs.reset()   // [aklower] Perform's prefs live in FastPrefs now (the standard keys are only read as a fallback)
        defer { for k in keys { if let v = saved[k] { d.set(v, forKey: k) } else { d.removeObject(forKey: k) } }; FastPrefs.reset() }
        return try await body()
    }

    /// FIXPERF_SHOTS=<dir>: also save each layout as a PNG (before/after evidence).
    static func shot(_ h: UIHost, _ name: String) {
        guard let dir = ProcessInfo.processInfo.environment["FIXPERF_SHOTS"] else { return }
        try? FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
        h.savePNG("\(dir)/\(name).png")
    }

    static func load(_ decks: Int) async throws {
        let m = PerformModel.shared
        let wav = TestAudio.wav()
        m.renderSinks()   // [swcpu] the engine's decks as they are now, not as the last window saw them
        // A deck an earlier suite left loaded without a BPM (UIFuzz presses Stop / Start Audio, ejects, …) is reloaded:
        // every caller expects the 120 BPM test track.
        for d in 0..<decks where !m.decks[d].loaded || m.decks[d].effectiveBPM == nil {
            try await m.loadFileForTesting(wav, deck: d, id: "t\(d)")
        }
        for d in 0..<PerformModel.maxDecks where m.decks[d].playing { m.togglePlay(d) }
    }

    /// `clipping`: the longest readings, with samples over full scale as well.
    static func limitingLedger(clipping: Bool = false) throws -> FidelityLedger {
        var j = #"{"decks":[],"master":{"level":"info","items":[],"tp_10s":-1.2,"tp_60s":-1.2,"overs_60s":0,"lufs_m":-9,"lufs_s":-9.5,"limiter_events_60s":3,"gr_db":2.34,"gr_db_60s":3.1,"engine_rate":48000,"meters_on":true}}"#
        if clipping {
            for (a, b) in [("\"tp_10s\":-1.2", "\"tp_10s\":-11.2"), ("\"overs_60s\":0", "\"overs_60s\":128"), ("\"lufs_s\":-9.5", "\"lufs_s\":-12.5")] {
                j = j.replacingOccurrences(of: a, with: b)
            }
        }
        let d = JSONDecoder()
        d.keyDecodingStrategy = .convertFromSnakeCase
        return try d.decode(FidelityLedger.self, from: Data(j.utf8))
    }

    /// The browser's NSTableView in the window.
    static func browserTable(_ h: UIHost) -> NSTableView? {
        func find(_ v: NSView) -> NSTableView? {
            if let t = v as? PerformBrowserNSTable { return t }
            for s in v.subviews { if let t = find(s) { return t } }
            return nil
        }
        return h.window.contentView.flatMap(find)
    }

    /// Columns that are hidden or not fully inside the visible part of the list.
    static func cutColumns(_ h: UIHost, _ ids: [String]) -> [String] {
        guard let t = browserTable(h), let clip = t.enclosingScrollView?.contentView.bounds else { return ["no table"] }
        return ids.compactMap { id in
            let i = t.column(withIdentifier: .init(id))
            guard i >= 0 else { return "\(id) missing" }
            if t.tableColumns[i].isHidden { return "\(id) hidden" }
            let r = t.rect(ofColumn: i)
            return r.minX >= clip.minX - 0.5 && r.maxX <= clip.maxX + 0.5 ? nil : "\(id) \(Int(r.minX))…\(Int(r.maxX)) of \(Int(clip.width))"
        }
    }

    /// Browser header checks shared by Perform and Lighting.
    static func checkHeader(_ h: UIHost, _ tag: String, labels: Bool) {
        let cut = h.truncated(prefix: "br.")
        #expect(cut.isEmpty, "\(tag): browser header truncates \(cut)")
        if let s = h.frame("br.search"), let p = h.ideal("br.search.prompt") {
            #expect(s.width >= p.width + searchChrome, "\(tag): search field \(Int(s.width)) pt cuts its placeholder (needs \(Int(p.width + searchChrome)))")
        } else {
            Issue.record("\(tag): search field not found")
        }
        if let hd = h.frame("br.header") {
            let items = ["br.title", "br.search", "br.next", "br.matches", "br.shift", "br.pairs", "br.pair", "br.legend"]
            let fs = Dictionary(uniqueKeysWithValues: items.compactMap { id in h.frame(id).map { (id, $0) } })
            let out = UIGeometry.outside(fs, bounds: hd)
            #expect(out.isEmpty, "\(tag): header items outside the header: \(out)")
            #expect(UIGeometry.overlaps(fs).isEmpty, "\(tag): header items overlap: \(UIGeometry.overlaps(fs))")
        }
        if labels {
            for id in ["br.matches", "br.shift", "br.pairs", "br.pair"] {
                let w = h.frame(id)?.width ?? 0
                #expect(w >= 50, "\(tag): \(id) lost its label (\(Int(w)) pt)")
            }
        }
    }

    static func checkRows(_ h: UIHost, _ tag: String) {
        guard let t = h.frame("br.table") else { Issue.record("\(tag): no browser table"); return }
        let rows = (t.height - tableHeader) / rowHeight
        #expect(rows >= CGFloat(minRows), "\(tag): browser shows \(String(format: "%.1f", rows)) rows (\(Int(t.height)) pt), want ≥ \(minRows)")
    }

    @Test(arguments: [2, 4])
    func performKeepsEveryControlAndTheBrowser(_ decks: Int) async throws {
        try await SharedStateGate.run {
        try await Self.withDefaults {
        UIQAEnv.setUp()
        SummitFonts.register()   // widths are only true with the app's own fonts
        defer { PerformModel.shared.deckCount = 2 }
        PerformModel.shared.deckCount = decks
        try await Self.load(decks)
        for d in 0..<decks { PerformModel.shared.setTrim(d, [0.18, 0.5, 0.9, 0.0][d]) }   // the widest readouts
        defer { for d in 0..<decks { PerformModel.shared.setTrim(d, 0.5) } }
        FidelityModel.shared.setLedgerForTesting(try Self.limitingLedger())
        defer { FidelityModel.shared.setLedgerForTesting(nil) }
        for size in UIHost.fullScreenSizes {
            let app = AppModel(route: Route(.perform), snapshot: true)
            app.library.apply(try UIQALibrary.payload())
            let h = UIHost(size: size) { RootView().environment(app) }
            await Task.yield()
            h.pump(0.8)
            let tag = "Perform \(Int(size.width))×\(Int(size.height)) \(decks) decks"
            #expect(h.actualSize == size)
            Self.shot(h, "perform-\(Int(size.width))x\(Int(size.height))-\(decks)decks")
            Self.checkHeader(h, tag, labels: true)
            Self.checkRows(h, tag)
            let cols = Self.cutColumns(h, ["genre", "time", "bpm", "key"])
            #expect(cols.isEmpty, "\(tag): columns cut: \(cols)")
            for d in 0..<decks {
                guard let deck = h.frame("perf.deck.\(d)") else { Issue.record("\(tag): deck \(d) missing"); continue }
                if let row = h.frame("perfrow.decks.\(d / 2)") {
                    #expect(row.insetBy(dx: -0.5, dy: -0.5).contains(deck), "\(tag): deck \(d) \(deck) spills out of its row \(row) (into the strip above / below)")
                }
                var want = ["perfctl.keylock.\(d)", "perfrow.loops.\(d)"] + (0..<8).map { "perf.pad.\(d).\($0)" }
                if decks == 2 { want += ["perfctl.range.\(d)", "perf.stems.\(d)"] }
                for id in want {
                    guard let f = h.frame(id), f.width > 0 else { Issue.record("\(tag): \(id) is gone"); continue }
                    #expect(deck.insetBy(dx: -0.5, dy: -0.5).contains(f), "\(tag): \(id) \(f) leaves deck \(d) \(deck)")
                }
            }
            let cut = h.truncated(prefix: "perfrow.")
            #expect(cut.isEmpty, "\(tag): deck hints truncated: \(cut)")
            // [sw-audio] TRIM: on screen inside its mixer, clear of every other control there.
            for d in 0..<decks {
                guard let t = h.frame("perf.trim.\(d)"), let mix = h.frame("perfmix.panel.\(d / 2)") else { Issue.record("\(tag): TRIM \(d) is gone"); continue }
                #expect(t.minY >= mix.minY - 0.5 && t.maxY <= mix.maxY + 0.5 && t.minX >= mix.minX - 0.5 && t.maxX <= mix.maxX + 0.5, "\(tag): TRIM \(d) \(t) leaves its mixer \(mix)")
                for id in ["perf.hi.\(d)", "perf.fidelity.master", "perf.trim.\(d ^ 1)", "perf.deck.\(d)"] {
                    if let o = h.frame(id) { #expect(!t.insetBy(dx: 0.5, dy: 0.5).intersects(o), "\(tag): TRIM \(d) \(t) covers \(id) \(o)") }
                }
            }
            // The mixer with the master line's longest reading, too.
            FidelityModel.shared.setLedgerForTesting(try Self.limitingLedger(clipping: true))
            h.pump(0.3)
            defer { FidelityModel.shared.setLedgerForTesting(try? Self.limitingLedger()) }
            Self.shot(h, "perform-\(Int(size.width))x\(Int(size.height))-\(decks)decks-clipping")
            for pair in 0..<(decks == 4 ? 2 : 1) {
                if let row = h.frame("perfrow.decks.\(pair)"), let top = h.frame("perfmix.top.\(pair)"), let panel = h.frame("perfmix.panel.\(pair)") {
                    #expect(top.minY >= row.minY + 3, "\(tag): mixer \(pair) top row \(top.minY) hard against the strip above (\(row.minY))")
                    #expect(panel.maxY <= row.maxY + 0.5, "\(tag): mixer \(pair) runs below its row: \(panel) / \(row)")
                    // [r31] Content wider than the column spills over the decks beside it.
                    if let l = h.frame("perf.deck.\(2 * pair)"), let r = h.frame("perf.deck.\(2 * pair + 1)") {
                        #expect(panel.minX >= l.maxX - 0.5 && panel.maxX <= r.minX + 0.5, "\(tag): mixer \(pair) \(panel) spills over its decks \(l) / \(r)")
                    }
                } else {
                    Issue.record("\(tag): mixer \(pair) anchors missing")
                }
            }
            h.close()
        }
        }
        }
    }

    @Test(arguments: [2, 4])
    func lightingBrowserFitsItsPanel(_ decks: Int) async throws {
        try await SharedStateGate.run {
        try await Self.withDefaults {
        UIQAEnv.setUp()
        defer { PerformModel.shared.deckCount = 2 }
        PerformModel.shared.deckCount = decks
        try await Self.load(decks)
        for size in UIHost.fullScreenSizes {
            let app = AppModel(route: Route(.lighting), snapshot: true)
            app.library.apply(try UIQALibrary.payload())
            let h = UIHost(size: size) { RootView().environment(app) }
            for (name, w) in [("280", 280.0), ("420", 420.0), ("60%", Double(size.width) * 0.6)] {
                UserDefaults.standard.set(w, forKey: "light.panelWidth")
                await Task.yield()
                h.pump(0.6)
                let tag = "Lighting \(Int(size.width))×\(Int(size.height)) \(decks) decks panel \(name)"
                Self.shot(h, "lighting-\(Int(size.width))x\(Int(size.height))-\(decks)decks-panel\(name.replacingOccurrences(of: "%", with: "pct"))")
                Self.checkHeader(h, tag, labels: false)
                Self.checkRows(h, tag)
                if name != "280" {
                    let cols = Self.cutColumns(h, ["genre", "time"])
                    #expect(cols.isEmpty, "\(tag): columns cut: \(cols)")
                }
            }
            h.close()
        }
        }
        }
    }
}
}
