import Foundation
import PerformEngine
import Testing
@testable import Summit

/// Lighting bug round (the D / L rows): logic that needs no window and no device.
@MainActor @Suite struct LightingBugTests {
    // D140
    @Test func aBuildKeepsWhatTheInspectorDoesNotShow() throws {
        let raw = #"{"intensity":1,"strobe":0.5,"movement":0.5,"tension":false,"desaturate":0.5,"release":"hit","fog":false,"ramp":[0,0.25,1],"style":3,"held_back":true}"#
        var p = try JSONDecoder().decode(Lighting.BuildParams.self, from: Data(raw.utf8))
        p.strobe = 0.9
        let back = try #require(try JSONSerialization.jsonObject(with: JSONEncoder().encode(p)) as? [String: Any])
        #expect(back["style"] as? Int == 3 && back["held_back"] as? Bool == true)
        #expect((back["ramp"] as? [Double]) == [0, 0.25, 1])
    }

    // D141
    @Test func aMessagesUndoUndoesOnlyItsOwnAction() {
        let um = UndoManager()
        um.groupsByEvent = false
        final class Box { var log: [String] = [] }
        let b = Box(), other = NSObject()
        um.beginUndoGrouping()
        let undo = LightUndoStep.add(to: um, name: "Light") { b.log.append($0 == .message ? "light by message" : "light by command") }
        um.endUndoGrouping()
        um.beginUndoGrouping()
        um.registerUndo(withTarget: other) { _ in b.log.append("other") }
        um.endUndoGrouping()
        undo()
        #expect(b.log == ["light by message"], "the latest action elsewhere was undone")
        undo()
        #expect(b.log.count == 1, "used twice")
        um.undo()
        #expect(b.log == ["light by message", "other"], "the other action's undo is still there")
        #expect(!um.canUndo, "the light step is used up")
    }

    // D138
    @Test func aPlayerOnTheLinkCountsAsMusic() {
        #expect(LightModel.linkPlaying(source: .prodjlink, following: .prodjlink, clockDeck: 1))
        #expect(!LightModel.linkPlaying(source: .prodjlink, following: .prodjlink, clockDeck: nil))
        #expect(!LightModel.linkPlaying(source: .engine, following: .engine, clockDeck: 0), "Summit's decks say themselves whether they play")
        #expect(!LightModel.linkPlaying(source: .prodjlink, following: .engine, clockDeck: 0))
    }

    // D56
    @Test func theDarkCheckSeesEveryLight() {
        #expect(LightModel.fixtureRoom(80) == 80 && LightModel.fixtureRoom(15) == 32)
    }

    // L21, D174
    @Test func filmsAreQuietInASetAndACancelIsNoError() {
        #expect(SVPPlayerPane.mustHush(live: true, playing: false) && SVPPlayerPane.mustHush(live: false, playing: true))
        #expect(!SVPPlayerPane.mustHush(live: false, playing: false))
        guard case .stopped(.cancel) = SVPWorker.muxError("cancelled", stop: .cancel) else { Issue.record("a cancel became an error"); return }
        guard case .failed = SVPWorker.muxError("x", stop: nil) else { Issue.record("an error became a cancel"); return }
    }

    // MARK: palette (D53, D55, D142)

    private func palette(_ body: (LColorSets, UserDefaults) -> Void) {
        let name = "summit-lightbugs-\(UUID().uuidString)"
        let d = UserDefaults(suiteName: name)!
        defer { d.removePersistentDomain(forName: name) }
        let cs = LColorSets(defaults: d)
        let t = { (id: String, c: [Int]) in Lighting.ColorTheme(id: id, name: id, colors: [c, [255, 255, 255]]) }
        cs.inject([Lighting.ColorSet(id: "a", name: "A", themes: [t("one", [255, 0, 0]), t("two", [0, 255, 0]), t("three", [0, 0, 255])])], set: "a", theme: "one")
        body(cs, d)
    }

    @Test func themeShortcutsWorkAfterNewPairAndWithOverrideOff() {
        palette { cs, _ in
            cs.generateNewPair()
            cs.pick(index: 1)
            #expect(cs.activeTheme == "two" && !cs.isLivePairActive)
            cs.setOverrideEnabled(false)
            cs.pick(index: 2)
            #expect(cs.activeTheme == "three" && cs.overrideEnabled)
        }
    }

    @Test func aNewPairIsStillThereAfterARelaunch() {
        palette { cs, d in
            let pair = cs.generateNewPair()
            let again = LColorSets(defaults: d)
            #expect(again.isLivePairActive && again.livePair == pair)
            cs.setOverrideEnabled(false)
            let off = LColorSets(defaults: d)
            #expect(!off.overrideEnabled, "Override off stays off")
            cs.setOverrideEnabled(true)
            #expect(LColorSets(defaults: d).livePair == pair)
            cs.selectSlot(at: 0)
            let slot = LColorSets(defaults: d)
            #expect(slot.livePair == nil && slot.activeTheme == "one")
        }
    }

    @Test func removingTheSlotInUseKeepsItsColors() {
        palette { cs, _ in
            cs.selectSlot(at: 1)
            cs.removePaletteSlot(at: 1)
            #expect(cs.paletteSlots.map(\.id) == ["one", "three"])
            #expect(cs.activePairColors?.main == [0, 255, 0], "the rig went to slot 1's colors")
            cs.selectSlot(at: 0)
            cs.removePaletteSlot(at: 1)
            #expect(cs.activeTheme == "one", "removing another slot changes nothing")
        }
    }
}
