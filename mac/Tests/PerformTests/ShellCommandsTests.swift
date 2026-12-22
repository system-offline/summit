import AppKit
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
