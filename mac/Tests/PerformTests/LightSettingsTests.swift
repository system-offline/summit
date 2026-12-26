import Foundation
import SummitUI
import Testing
@testable import Summit

/// [rows] The lighting settings redesign: old params onto the new controls, the one remembering rule (opening the
/// sheet or Cancel never changes the defaults; the tick does), and the one-time, reversible reset of the remembered
/// settings. Every test runs on a scratch UserDefaults suite, never the app's own.
@MainActor @Suite struct LightSettingsTests {
    private func scratch() -> UserDefaults {
        let name = "summit.lightux.test.\(UUID().uuidString)"
        let d = UserDefaults(suiteName: name)!
        d.removePersistentDomain(forName: name)
        return d
    }

    private func json(_ o: [String: Any]) -> Data { try! JSONSerialization.data(withJSONObject: o) }

    // MARK: old params

    @Test func oldParamsMapOntoTheNewControls() {
        // the user's Somebody To Love settings: Cool palette, Pixel effects Off, moves switched off, hand-picked ideas
        let old: [String: Any] = [
            "style": "club", "palette": "cool", "scheme": "auto", "movement": 0.9,
            "spatial": ["pixel_fx": "off"], "motion": ["mode": "auto", "off": ["wave", "comet", "bounce"]],
            "ideas": ["mode": "manual", "boldness": 0.5], "blocks": ["zoetrope": ["on": true]],
        ]
        let p = LightGenParams.restore(json(old))!
        let r = p.rows!
        #expect(p.colours == "palette:cool" && p.scheme == "off", "the palette is the visible Colours choice")
        #expect(r.bars == "off", "Pixel effects Off → Along the bars Off")
        #expect(r.moves == "auto" && p.motion.off == ["wave", "comet", "bounce"], "the switched-off moves carry over")
        #expect(r.moments == "hand" && p.usesHandPicked, "hand-picked blocks open in Expert, with the banner")
        #expect(p.movement == 0.9)
        #expect(r.accents == "off")
    }

    @Test func oldParamsWithoutHandPicksGoBackToAuto() {
        let old: [String: Any] = ["style": "party", "pixels": ["amount": 0.0, "variety": -1.0], "build_drama": 0.0,
                                  "blackout_before_drop": false, "motion": ["mode": "off"],
                                  "ideas": ["mode": "auto", "boldness": 0.8], "movement": 0.5]
        let p = LightGenParams.restore(json(old))!
        let r = p.rows!
        #expect(r.bars == "off", "a pixel amount of 0 → Along the bars Off")
        #expect(r.builds == "off" && r.moves == "off")
        #expect(r.blackout == "off", "club blacks out before drops; this one didn't")
        #expect(p.style == "club", "a retired style loads as club")
        #expect(r.moments == "auto" && p.ideas.mode == "auto")
        #expect(p.movement == 0.8, "Busy takes the higher of Movement and Boldness")
        #expect(p.pixels.amount < 0, "the pixel amount comes from Busy now")
    }

    @Test func newParamsRoundTripUnchanged() throws {
        var p = LightGenParams.fresh("club")
        p.rows?.chases = "on"; p.rows?.bars = "off"; p.colours = "scheme:blood_red"
        let back = LightGenParams.restore(try JSONEncoder().encode(p))!
        #expect(back == p)
    }

    @Test func coloursIsOnePicker() {
        var p = LightGenParams.fresh()
        p.colours = "palette:neon"
        #expect(p.palette == "neon" && p.scheme == "off")
        p.colours = "scheme:blood_red"
        #expect(p.palette == "auto" && p.scheme == "blood_red", "a scheme clears the palette: nothing cancels silently")
        p.colours = "auto"
        #expect(p.palette == "auto" && p.scheme == "auto")
    }

    @Test func feelShowsWhatChanged() {
        var p = LightGenParams.fresh("club")
        #expect(p.feelChanges.isEmpty)
        p.movement = 0.9; p.rows?.bars = "off"
        #expect(Set(p.feelChanges) == ["busy", "bars"])
        let q = p.withFeel("party")
        #expect(q.style == "club" && q.rows?.bars == "off", "a retired feel maps to club and keeps the Effects rows")
        #expect(q.movement == LightGenParams.preset("club").movement)
        #expect(LightGenParams.styles == ["club"])
    }

    // MARK: remembering

    @Test func openingAndCancelNeverChangeTheDefaults() throws {
        let d = scratch()
        let store = LightSettingsStore(d)
        var defaults = LightGenParams.fresh()
        defaults.movement = 0.3
        defaults.rows?.accents = "on"
        store.save(defaults)
        let before = d.data(forKey: LightSettingsStore.key)
        // a show made with other settings: the sheet opens with them…
        var showP = LightGenParams.fresh()
        showP.rows?.bars = "off"
        let st = LightStoredVariation(params: showP, seed: 4242, motifID: nil, motifName: nil, sectionSchemes: [])
        let start = store.sheetStart(stored: st, defaults: store.load(), generatedStyle: "club")
        #expect(start.movement == showP.movement && start.rows?.bars == "off" && start.seed == 4242)
        // …and opening it, or pressing Cancel, wrote nothing
        #expect(d.data(forKey: LightSettingsStore.key) == before)
        #expect(store.load().movement == 0.3 && store.load().rows?.accents == "on")
        // a new show (no stored show) starts from the defaults
        #expect(store.sheetStart(stored: nil, defaults: store.load(), generatedStyle: nil).movement == 0.3)
    }

    @Test func theTickChangesTheDefaults() {
        let d = scratch()
        let store = LightSettingsStore(d)
        store.save(.fresh())
        var p = LightGenParams.fresh()
        p.movement = 0.9
        p.rows?.pulses = "off"
        p.ideas.with = ["zoetrope"]; p.ideas.without = ["listening_dark"]
        p.locks.seed = true
        store.save(p)   // "Use these for every new show"
        let got = store.load()
        #expect(got.movement == 0.9 && got.rows?.pulses == "off")
        #expect(got.ideas.with.isEmpty, "an idea added once is not remembered")
        #expect(got.ideas.without == ["listening_dark"], "'Never use it' is remembered")
        #expect(!got.locks.seed, "locks belong to the show")
    }

    @Test func neverUseItAppliesToTheDefaults() {
        var p = LightGenParams.fresh()
        LightWhyChange.move("comet").apply(&p)
        LightWhyChange.row(.bars).apply(&p)
        LightWhyChange.idea("zoetrope").apply(&p)
        #expect(p.motion.off == ["comet"] && p.rows?.bars == "off" && p.ideas.without == ["zoetrope"])
    }

    // MARK: migration

    @Test func migrationResetsOnceAndIsReversible() {
        let d = scratch()
        let old: [String: Any] = ["style": "club", "palette": "cool", "ideas": ["mode": "manual"],
                                  "blocks": ["zoetrope": ["on": true]], "blocks2": ["data_scroll": ["on": true]]]
        let oldData = json(old)
        d.set(oldData, forKey: "light.params")
        d.set("off", forKey: "light.pixelFx")
        d.set(["wave"], forKey: "light.motion.off")
        d.set(true, forKey: "light.accents.safe")
        #expect(LightSettingsMigration.run(d))
        let now = LightSettingsStore(d).load()
        #expect(now.style == "club" && now.rows == LightEffectRows() && now.colours == "auto", "back to Club, every row Auto")
        #expect(now.accents.safe, "photosensitive-safe stays on")
        #expect(d.string(forKey: "light.pixelFx") == nil && d.object(forKey: "light.motion.off") == nil)
        #expect(LightSettingsMigration.summary(d)?.contains("Cool") == true)
        #expect(LightSettingsMigration.takeToast(d) && !LightSettingsMigration.takeToast(d), "the toast shows once")
        // once only
        #expect(!LightSettingsMigration.run(d))
        #expect(LightSettingsStore(d).load().colours == "auto")
        // Undo: the old values back exactly, read through the new controls
        LightSettingsMigration.undo(d)
        #expect(d.data(forKey: "light.params") == oldData)
        #expect(d.string(forKey: "light.pixelFx") == "off")
        let back = LightSettingsStore(d).load()
        #expect(back.colours == "palette:cool" && back.usesHandPicked)
    }

    @Test func aFreshInstallHasNothingToReset() {
        let d = scratch()
        #expect(!LightSettingsMigration.run(d))
        #expect(!LightSettingsMigration.takeToast(d))
        #expect(LightSettingsStore(d).load() == .fresh())
    }

    // MARK: Phase 3 — Show Palette, Live Pair & Lounge/Peak

    @Test func showPaletteOverrideAndLivePairLifecycle() {
        let cs = LColorSets.shared
        defer { cs.inject([], set: "", theme: "") }
        let base = LColorSets.defaultShowPalette()
        cs.inject([base], set: "", theme: "")

        #expect(!cs.overrideEnabled, "starts with override off (song colors)")
        #expect(cs.paletteSlots.count == 6)

        // Turning Override ON activates Slot 1
        cs.setOverrideEnabled(true)
        #expect(cs.overrideEnabled)
        #expect(cs.activeSlotIndex == 0)

        // Switching to Slot 3
        cs.selectSlot(at: 2)
        #expect(cs.activeSlotIndex == 2)
        #expect(cs.activeDisplayName == base.themes[2].name)

        // Toggling Override OFF -> ON remembers Slot 3
        cs.setOverrideEnabled(false)
        #expect(!cs.overrideEnabled && cs.activeSet.isEmpty)
        cs.setOverrideEnabled(true)
        #expect(cs.overrideEnabled && cs.activeSlotIndex == 2, "restores remembered slot")

        // Live "New Pair" applies ephemeral pair avoiding previous main colour
        let firstLive = cs.generateNewPair()
        #expect(cs.overrideEnabled && cs.isLivePairActive)
        #expect(cs.activeSet == "live" && cs.livePair == firstLive)
        let secondLive = cs.generateNewPair()
        #expect(secondLive.main.id != firstLive.main.id, "consecutive New Pair avoids previous main")

        // Toggling Override OFF -> ON remembers the ephemeral live pair
        cs.setOverrideEnabled(false)
        #expect(!cs.overrideEnabled && cs.livePair == nil)
        cs.setOverrideEnabled(true)
        #expect(cs.overrideEnabled && cs.isLivePairActive && cs.livePair == secondLive)

        // Save live pair to next open slot (slot 7, index 6) and activate it
        cs.saveLivePairToSlot(nil)
        #expect(!cs.isLivePairActive && cs.overrideEnabled)
        #expect(cs.paletteSlots.count == 7)
        #expect(cs.activeSlotIndex == 6)
        #expect(cs.paletteSlots[6].colors == [secondLive.main.rgb, secondLive.secondary.rgb])

        // Fill to 8 slots, then overwrite a chosen slot (slot 2, index 1)
        let thirdLive = cs.generateNewPair()
        cs.saveLivePairToSlot(nil)
        #expect(cs.paletteSlots.count == LColorSets.maxSlots)
        let fourthLive = cs.generateNewPair()
        cs.saveLivePairToSlot(1)
        #expect(cs.paletteSlots.count == LColorSets.maxSlots)
        #expect(cs.activeSlotIndex == 1)
        #expect(cs.paletteSlots[1].colors == [fourthLive.main.rgb, fourthLive.secondary.rgb])
        _ = thirdLive
    }

    @Test func controlBarFitsWithinThresholdsAndFullScreen() {
        SummitFonts.register()
        let cs = LColorSets.shared
        defer { cs.inject([], set: "", theme: "") }
        cs.inject([LColorSets.defaultShowPalette()], set: "", theme: "")
        let bar = LightControlBarView(ctx: LightRegionContext(app: nil, router: nil))
        for fit in LightControlBar.Fit.allCases {
            let w = bar.rowWidth(fit)
            let need = LightControlBar.needs[fit] ?? 0
            print("[bar-width] \(fit): width=\(Int(w)) need=\(Int(need)) [\(bar.rowReport(fit))]")
            #expect(w <= need, "\(fit) row width \(w) exceeds LightControlBar.needs[\(fit)]=\(need) (\(bar.rowReport(fit)))")
        }
        // Also verify 1512 px full-screen width with an active override pair
        cs.selectSlot(at: 0)
        bar.frame = CGRect(x: 0, y: 0, width: 1512, height: 40)
        bar.layoutSubtreeIfNeeded()
        let fullW = bar.rowWidth(.full)
        #expect(fullW <= 1512 - 32, "1512 full-screen row width \(fullW) must fit inside 1480 pt")
    }
}
