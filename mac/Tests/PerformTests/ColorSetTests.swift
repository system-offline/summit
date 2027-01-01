import Foundation
import PerformEngine
import Testing
@testable import Summit

/// [colorsets] Colour sets through the engine (a scratch lighting folder, null audio): the example set when there is
/// no file, saving fills in ids, the rig recipes use the real emitters, the night's theme is accepted only for a set
/// that exists; and the app model's choice (a set, its themes by position, none).
@MainActor @Suite(.serialized) struct ColorSetTests {
    static func engine() throws -> Engine {
        if ProcessInfo.processInfo.environment["SUMMIT_LIGHTING_DIR"] == nil || !(ProcessInfo.processInfo.environment["SUMMIT_LIGHTING_DIR"] ?? "").contains("colorset-tests") {
            let dir = FileManager.default.temporaryDirectory.appendingPathComponent("colorset-tests-\(getpid())")
            try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
            // a read-only copy of the rig: other suites in this process (show videos) read the venue from here too
            let venues = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("summit/data/lighting/venues")
            if FileManager.default.fileExists(atPath: venues.path) {
                try? FileManager.default.copyItem(at: venues, to: dir.appendingPathComponent("venues"))
            }
            setenv("SUMMIT_LIGHTING_DIR", dir.path, 1)
        }
        return try Engine(.null)
    }

    @Test func setsRoundTripThroughTheEngine() throws {
        let e = try Self.engine()
        let l = e.lighting
        try? FileManager.default.removeItem(atPath: (ProcessInfo.processInfo.environment["SUMMIT_LIGHTING_DIR"] ?? "") + "/colorsets.json")
        let first = try #require(l.colorSets())
        #expect(first.sets.map(\.id) == ["club_palette"], "no file yet: the Club Palette set")
        #expect(first.sets[0].themes.map(\.name) == [
            "Crimson + White",
            "Gold + Warm White",
            "Acid Green + White",
            "Electric Cobalt + Ice",
            "Deep Red + Amber",
            "UV Violet + Cyan",
        ])
        var mine = first.sets
        mine.append(Lighting.ColorSet(name: "Saturday club", themes: [Lighting.ColorTheme(name: "Gold", colors: [[255, 190, 0], [255, 255, 255]])]))
        let saved = try l.saveColorSets(mine)
        #expect(saved.count == 2 && saved[1].id == "saturday_club" && saved[1].themes[0].id == "gold")
        #expect(l.colorSets()?.sets == saved, "saved sets read back the same")
        // deleting the example sticks
        _ = try l.saveColorSets([saved[1]])
        #expect(l.colorSets()?.sets.map(\.id) == ["saturday_club"])
        // the night's theme: a set that exists, or none
        try l.setColorSet("saturday_club", theme: "gold")
        #expect(throws: (any Error).self) { try l.setColorSet("nope", theme: "x") }
        try l.setColorSet("", theme: "")
    }

    @Test func recipesUseTheRealEmitters() throws {
        let e = try Self.engine()
        let inks = try #require(e.lighting.colorInks([[255, 190, 0], [130, 0, 255], [255, 255, 255], [0, 255, 60]]))
        #expect(inks.colors.count == 4)
        #expect(inks.colors[0].wedge[4] > 100, "gold from the amber die: \(inks.colors[0].wedge)")
        #expect(inks.colors[1].wedge[5] > 50, "purple with UV: \(inks.colors[1].wedge)")
        #expect(inks.colors[2].white && inks.colors[2].wedge[3] > 200, "white from the white die")
        #expect(inks.colors.allSatisfy { $0.bar.count == 3 }, "bars are RGB")
        #expect(inks.hues == 3 && !inks.white_added)
    }

    @Test func theNightsChoice() {
        let cs = LColorSets.shared
        defer { cs.inject([], set: "", theme: "") }
        let t = { (id: String) in Lighting.ColorTheme(id: id, name: id.capitalized, colors: [[255, 0, 0]]) }
        cs.inject([Lighting.ColorSet(id: "a", name: "A", themes: [t("one"), t("two"), t("three")])], set: "", theme: "")
        cs.choose("a")
        #expect(cs.activeSet == "a" && cs.activeTheme == "one", "a set starts on its first theme")
        cs.pick(index: 2)
        #expect(cs.activeTheme == "three")
        cs.pick(index: 5)
        #expect(cs.activeTheme == "three", "no sixth theme: nothing changes")
        cs.pick("missing")
        #expect(cs.activeTheme == "three")
        cs.choose(nil)
        #expect(cs.activeSet.isEmpty && cs.activeTheme.isEmpty && cs.currentSet == nil)
    }
}
