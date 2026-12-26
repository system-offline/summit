import AppKit
import PerformEngine
import SwiftUI
import SummitUI
import Testing
@testable import Summit

/// [swshell] ⌘K's matching and the pre-gig check's rules: pure, no hardware, no windows.
@MainActor @Suite struct ShellCommandsTests {
    private func cmd(_ t: String, _ g: String = "View", also: String = "", typed: Bool = false, on: Bool = true) -> ShellCommand {
        ShellCommand(id: g + "/" + t, title: t, group: g, also: also, enabled: on, onlyWhenTyped: typed) {}
    }

    @Test func bestMatchComesFirst() {
        let all = [cmd("Turn Lighting On", "Live", also: "dmx"), cmd("Lighting"), cmd("Controllers"), cmd("Highlight")]
        func f(_ q: String) -> [String] { ShellCommands.filter(all, query: q, recent: []).map(\.title) }
        #expect(f("lig") == ["Lighting", "Turn Lighting On", "Highlight"])
        #expect(f("on light") == ["Turn Lighting On"], "words in any order")
        #expect(f("DMX") == ["Turn Lighting On"], "other words find it")
        #expect(f("zzz").isEmpty)
    }

    @Test func unfilteredListStartsWithRecentThenLive() {
        let all = [cmd("About", "Summit"), cmd("Map"), cmd("Undo", "Edit", on: false), cmd("Record", ShellCommands.liveGroup), cmd("My Set", "Playlists", typed: true)]
        #expect(ShellCommands.filter(all, query: "", recent: ["View/Map"]).map(\.title) == ["Map", "Record", "About"])
        #expect(ShellCommands.filter(all, query: "my s", recent: []).map(\.title) == ["My Set"])
    }

    @Test func menuItemsKeepTheirShortcuts() {
        let main = NSMenu(), top = NSMenuItem(title: "View", action: nil, keyEquivalent: ""), m = NSMenu(title: "View")
        var ran = 0
        let i = ClosureMenuItem(title: "Next", key: String(UnicodeScalar(NSRightArrowFunctionKey)!)) { ran += 1 }
        i.keyEquivalentModifierMask = [.command, .option]
        m.addItem(i); m.addItem(.separator()); m.addItem(NSMenuItem(title: "Close All", action: Selector(("closeAll:")), keyEquivalent: "w")); top.submenu = m; main.addItem(top)
        let c = ShellCommands.fromMenu(main)
        #expect(c.map(\.title) == ["Next"] && c.first?.keys == "⌥⌘→" && c.first?.group == "View")
    }

    // MARK: pre-gig check

    private func good() -> GigFacts {
        var f = GigFacts()
        f.audioOn = true; f.device = "DDJ-FLX10"; f.controllerLayout = true; f.controller = "DDJ-FLX10"; f.lights = .ok("Control One")
        f.freeBytes = 300_000_000_000; f.libraryOpen = true; f.backupDay = Date(); f.liveMode = true
        return f
    }
    private func state(_ f: GigFacts, _ id: String) -> GigItem.State? { GigCheck.items(f).first { $0.id == id }?.state }

    @Test func allGoodIsReady() {
        let v = GigCheck.verdict(GigCheck.items(good()))
        #expect(v.1 == .ok, "\(v.0)")
    }

    @Test func everyProblemIsFoundAndHasAWayOn() {
        func with(_ e: (inout GigFacts) -> Void) -> GigFacts { var f = good(); e(&f); return f }
        #expect(state(with { $0.fallback = "Missing" }, "audio") == .fail)
        #expect(state(with { $0.audioOn = false }, "audio") == .warn)
        #expect(state(with { $0.device = nil }, "audio") == .fail)
        #expect(state(with { $0.controllerLayout = false }, "audio") == .warn, "cueing through the main speakers")
        #expect(state(with { $0.musicGone = ["USB MUSIC"] }, "music") == .fail)
        #expect(state(with { $0.missingFiles = 2 }, "music") == .warn)
        #expect(GigCheck.verdict(GigCheck.items(with { $0.missingFiles = 1 })).1 == .warn)
        #expect(state(with { $0.controller = nil }, "controller") == .warn)
        #expect(state(with { $0.lights = .noOutput }, "lights") == .warn)
        #expect(state(with { $0.lights = .failed("x") }, "lights") == .fail)
        #expect(state(with { $0.onBattery = true; $0.batteryPercent = 80 }, "power") == .warn)
        #expect(state(with { $0.onBattery = true; $0.batteryPercent = 20 }, "power") == .fail)
        #expect(state(with { $0.lowPower = true }, "power") == .warn)
        #expect(state(with { $0.freeBytes = 2_000_000_000 }, "disk") == .fail)
        #expect(state(with { $0.analysisWaiting = 3 }, "analysis") == .warn)
        #expect(state(with { $0.libraryOpen = false }, "analysis") == .fail)
        #expect(state(with { $0.backupDay = Date(timeIntervalSinceNow: -9 * 86400) }, "backup") == .warn)
        #expect(state(with { $0.liveMode = false }, "live") == .warn)
        // Anything not fine has a button, or (power, plugging in) says what to do.
        for i in GigCheck.items(GigFacts()) where i.state == .fail || i.state == .warn { #expect(i.fix != nil && i.fixTitle != nil, "\(i.id)") }
    }

    @Test func backupDayFromTheFileName() {
        let d = GigCheck.backupDay("summit-core-2026-12-20.db")
        #expect(d.map { Calendar(identifier: .gregorian).dateComponents([.year, .month, .day], from: $0) } == DateComponents(year: 2026, month: 12, day: 20))
        #expect(GigCheck.backupDay("x.db") == nil && GigCheck.backupDay(nil) == nil)
    }

    @Test func diskRowSaysSomethingSensible() {
        var f = good()
        func text() -> String { GigCheck.items(f).first { $0.id == "disk" }!.text }
        #expect(text() == "300 GB free, plenty for a night's recording.")
        f.freeBytes = 9_000_000_000
        #expect(text() == "9.0 GB free: room to record about 9 hours.")
    }

    // MARK: plurals

    @Test func oneIsSingular() {
        #expect(L("nTracks", ["n": "1"]) == "1 track" && L("nAlbums", ["n": 1]) == "1 album" && L("nTracks", ["n": "21"]) == "21 tracks")
        #expect(L("x", en: "{a} of {n} tracks · {p} playlists", ["a": 1, "n": 1, "p": 2]) == "1 of 1 track · 2 playlists")
        #expect(L("x", en: "{n} trackside", ["n": 1]) == "1 trackside", "only whole words")
    }

    // MARK: ⌘K's height

    @Test func paletteIsAsTallAsItsRows() {
        #expect(ShellPaletteView.height(rows: 2) == ShellPaletteView.chrome + 60)
        #expect(ShellPaletteView.height(rows: 60) == ShellPaletteView.size.height)
    }

    // MARK: Live mode's look-out

    @Test func watchReportsOnlyChanges() {
        let a = GigWatchState(battery: false, controller: "FLX10")
        #expect(GigWatchRules.events(a, a).isEmpty)
        #expect(GigWatchRules.events(a, GigWatchState(battery: true, controller: "FLX10")) == [.powerLost])
        #expect(GigWatchRules.events(a, GigWatchState(battery: false, controller: nil)) == [.controllerLost("FLX10")])
        #expect(GigWatchRules.events(GigWatchState(), a) == [.controllerBack("FLX10")])
        #expect(GigWatchRules.summary(GigCheck.items(good())) == nil, "all fine: no second message")
        var f = good(); f.onBattery = true; f.liveMode = false
        #expect(GigWatchRules.summary(GigCheck.items(f)) == "Live mode is on. Worth a look: power")
    }

    // MARK: Tonight's Set

    @Test func tonightListsWhatIsLeft() {
        var f = TonightFacts(total: 20, seconds: 5400)
        #expect(Tonight.verdict(f, Tonight.items(f)).1 == .ok && Tonight.items(f).allSatisfy { $0.button == nil && $0.state == .ok })
        f.missing = ["Levels"]; f.analysis = [1, 2]; f.stems = ["a", "b", "c"]; f.shows = ["a"]
        let x = Tonight.items(f)
        #expect(x.map(\.state) == [.fail, .warn, .info, .info] && x.map { $0.button != nil } == [false, true, true, true])
        #expect(x[0].text == "Can't find 1 file: Levels", "\(x[0].text)")
        #expect(x[1].text == "18 of 20 analyzed.")
        #expect(Tonight.verdict(f, x).1 == .fail)
        f.live = true   // Live mode pauses background work: no button that would do nothing
        #expect(Tonight.items(f).map { $0.button != nil } == [false, false, false, true])
        f.live = false; f.stemsBusy = 3; f.showsBusy = 1
        #expect(Tonight.items(f).map { $0.button != nil } == [false, true, false, false], "already working: not asked for twice")
    }

    @Test func noBeatGridIsNotReadyToMix() {
        var f = TonightFacts(total: 3, seconds: 600)
        f.failed = 1; f.noGrid = 1; f.stems = ["a"]
        let v = Tonight.verdict(f, Tonight.items(f))
        #expect(v.1 == .warn && !v.0.contains("Ready"), "\(v.0)")
        #expect(Tonight.items(f)[1].state == .warn)
        f.noGrid = 0
        #expect(!Tonight.verdict(f, Tonight.items(f)).0.contains("stems"), "blames the stems")
    }

    @Test func analysisStateOfATrack() {
        func a(_ s: [String: String]) -> [CoreAnalysisState] {
            s.map { try! JSONDecoder().decode(CoreAnalysisState.self, from: Data(#"{"kind":"\#($0)","version":1,"status":"\#($1)"}"#.utf8)) }
        }
        let done = Dictionary(uniqueKeysWithValues: Tonight.kinds.map { ($0, "done") })
        #expect(Tonight.analysisState(a(done)) == (false, false))
        #expect(Tonight.analysisState([]) == (true, false))
        #expect(Tonight.noGrid(a(["beatgrid": "failed"])) && Tonight.noGrid(a(["key": "failed"])) && !Tonight.noGrid(a(["structure": "failed"])))
        #expect(Tonight.analysisState(a(done.merging(["key": "failed"]) { $1 })) == (false, true), "a failed track isn't asked for for ever")
    }

    // MARK: Settings' find field

    @Test func settingsFindKnowsRows() {
        let m = SettingsIndexModel()
        #expect(m.shown == SettingsIndexModel.sections)
        m.query = "backup"; #expect(m.shown.first?.row == "row.backups")
        m.query = "bitrate"; #expect(m.shown.first?.row == "devices")
        m.query = "headphones"; #expect(m.shown.first?.section == "audio")
        m.query = "zzz"; #expect(m.shown.isEmpty)
        m.passed("tags", true); m.passed("sound", true); #expect(m.current == "sound")
        m.passed("sound", false); #expect(m.current == "tags")
    }

    /// Small print must be readable on both backgrounds (WCAG AA: 4.5:1 on the window, a little under on panels).
    @Test func smallPrintHasContrast() {
        func lum(_ c: NSColor) -> Double {
            let s = c.usingColorSpace(.sRGB)!
            func l(_ v: CGFloat) -> Double { v <= 0.03928 ? Double(v) / 12.92 : pow((Double(v) + 0.055) / 1.055, 2.4) }
            return 0.2126 * l(s.redComponent) + 0.7152 * l(s.greenComponent) + 0.0722 * l(s.blueComponent)
        }
        func ratio(_ a: NSColor, _ b: NSColor) -> Double { (max(lum(a), lum(b)) + 0.05) / (min(lum(a), lum(b)) + 0.05) }
        #expect(ratio(NSTokens.faint, NSTokens.bg) >= 4.5)
        #expect(ratio(NSTokens.faint, NSTokens.panel) >= 4.3)
        #expect(ratio(NSTokens.muted, NSTokens.faint) >= 1.7, "still clearly a step below the secondary text")
    }
}
