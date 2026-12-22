import AppKit
import Observation
import PerformEngine
import SummitKit
import SummitUI

// [flash] The photosensitivity limit on the light output (perform/lighting/src/flash.rs): 3 whole-rig flashes a second,
// 5, or none. Remembered; pushed to the engine when lighting starts. The control bar's button sits next to Master.

@MainActor @Observable final class LightFlashLimit {
    static let shared = LightFlashLimit()
    static let key = "light.flashLimit"
    static let choices = [3, 5, 0]

    /// Flashes a second the rig may make; 0 = no limit.
    private(set) var perSecond: Int
    /// The engine is holding the rig back right now.
    private(set) var limiting = false

    init(_ d: UserDefaults = .standard) {
        let v = d.object(forKey: Self.key) as? Int ?? 3
        perSecond = Self.choices.contains(v) ? v : 3
    }

    func set(_ v: Int) {
        guard Self.choices.contains(v) else { return }
        perSecond = v
        UserDefaults.standard.set(v, forKey: Self.key)
        if let l = LightModel.shared.liveLighting { apply(to: l) }
    }
    func apply(to l: Lighting) { try? l.setFlashLimit(perSecond) }
    func note(limiting on: Bool) { if on != limiting { limiting = on } }

    static func title(_ v: Int) -> String {
        switch v {
        case 0: L("light.flash.none", en: "No limit")
        case 3: L("light.flash.3", en: "3 a second (recommended)")
        default: L("light.flash.n", en: "{n} a second", ["n": v])
        }
    }
    static func face(_ v: Int) -> String { v == 0 ? L("light.flash.off", en: "Flashes: any") : L("light.flash.face", en: "Flashes {n}/s", ["n": v]) }
    /// The face on a bar too narrow for the words (next to a bolt).
    static func shortFace(_ v: Int) -> String { v == 0 ? L("light.flash.offShort", en: "Any") : L("light.flash.faceShort", en: "{n}/s", ["n": v]) }
    var face: String { Self.face(perSecond) }
    var shortFace: String { Self.shortFace(perSecond) }
    var help: String {
        let now = limiting ? L("light.flash.now", en: " Holding back right now: the rig pulses on the beat.") : ""
        return L("light.flash.help", en: "Flash limit: how often the whole rig may flash, now {n}. Click to change. Flashing light can trigger seizures in people with photosensitive epilepsy.", ["n": perSecond == 0 ? L("light.flash.nowOff", en: "without a limit") : L("light.flash.nowN", en: "at most {n} times a second", ["n": perSecond])]) + now
    }

    func items() -> [NSMenuItem] {
        [LMenu.header(L("light.flash.header", en: "Flash limit, whole rig"))]
            + Self.choices.map { v in LMenu.item(Self.title(v), checked: v == perSecond) { LightFlashLimit.shared.set(v) } }
            + [LMenu.divider,
               LMenu.note(L("light.flash.note1", en: "Flashing light can trigger seizures in people with photosensitive epilepsy.")),
               LMenu.note(L("light.flash.note2", en: "Over the limit, strobes turn into a pulse on the beat. It covers shows, pads and controllers.")),
               LMenu.note(L("light.flash.note3", en: "The limit lowers the risk; it can't rule it out. Tell your audience when you use strobes."))]
    }
}
