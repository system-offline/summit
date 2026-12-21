import PerformEngine
import SummitKit
import SummitUI
import SwiftUI

// [mixlight] The lights follow the mix by themselves (perform/lighting/src/mix.rs): which deck leads the look, which
// one is blending in and on how much of the rig, which decks are layers. Shown on the Lighting screen (toolbar) and
// in every deck header (Perform and Lighting): a role tag with the override and "hold" one click away.

/// What the mix brain decided, as the UI needs it (from the lighting frame, 4×/s).
struct LightMixState: Equatable {
    var mode: Lighting.FollowMode = .auto
    var lead: Int?
    var second: Int?
    var pending: Int?
    var hold: Int?
    /// 0...1: how far the second primary is in (its share of the rig, of the most it gets).
    var blend: Double = 0
    var roles: [Lighting.MixRole] = Array(repeating: .off, count: Lighting.decks)
    var layer: [Bool] = Array(repeating: false, count: Lighting.decks)
    var choices: [Lighting.RoleChoice] = Array(repeating: .auto, count: Lighting.decks)

    init() {}
    init(_ f: Lighting.Frame) {
        mode = f.followMode
        lead = f.lead; second = f.second; pending = f.pending; hold = f.hold
        blend = (Double(min(1, max(0, f.share / 0.5))) * 10).rounded() / 10
        roles = (0..<Lighting.decks).map { f.role($0) }
        layer = (0..<Lighting.decks).map { f.isLayer($0) }
        choices = (0..<Lighting.decks).map { f.roleChoice($0) }
    }
}

@MainActor enum LightMixText {
    static var lead: String { L("light.mix.lead", en: "LEAD") }
    static var blend: String { L("light.mix.blend", en: "BLEND") }
    static var layer: String { L("light.mix.layer", en: "LAYER") }
    static var hold: String { L("light.mix.hold", en: "Hold") }
    static var held: String { L("light.mix.held", en: "HELD") }
    static var auto: String { L("light.mix.role.auto", en: "Auto (worked out from the mix)") }
    static var primary: String { L("light.mix.role.primary", en: "Primary: a full track") }
    static var layerChoice: String { L("light.mix.role.layer", en: "Layer: loop, drums, samples, acapella") }
    static var offChoice: String { L("light.mix.role.off", en: "Off: keep this deck out of the lights") }
    static var off: String { L("light.mix.off", en: "OFF") }
    static func holdOn(_ d: Int) -> String {
        L("light.mix.holdOn", en: "Hold the lights on deck {d}", ["d": performDeckLetter(d)])
    }
    static var release: String { L("light.mix.release", en: "Release the hold (follow the mix)") }
    static func tag(_ s: LightMixState, _ d: Int) -> String? {
        guard s.mode == .auto, s.roles.indices.contains(d) else { return nil }
        if s.hold == d { return held }
        if s.choices[d] == .off { return off }
        switch s.roles[d] {
        case .lead: return lead
        case .second: return blend
        case .layer: return layer
        case .off: return s.choices[d] == .layer || s.layer[d] ? layer : nil
        }
    }
}

/// Deck header tag: this deck's part in the lights (LEAD / BLEND / LAYER), a menu with the role override and Hold.
/// Nothing while Lighting is off or doesn't follow the mix; a quiet "·" menu for a deck that is out of the mix.
/// [perf] Reads the 4 Hz mix state here, but hands the menu only what it shows (an Equatable face): the AppKit popup
/// button under the Menu is re-measured (and the window re-laid out) only when the tag itself changes, not on every
/// blend step.
struct LightRoleTag: View {
    let deck: Int
    private var m: LightModel { LightModel.shared }

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        let s = m.mix
        if m.isOn, s.mode == .auto, s.roles.indices.contains(deck) {
            LightRoleMenu(deck: deck, face: LightRoleFace(role: s.roles[deck], tag: LightMixText.tag(s, deck), held: s.hold == deck, choice: s.choices[deck])).equatable()
        }
    }
}

/// [perf] What one deck's role tag shows.
struct LightRoleFace: Equatable, Sendable {
    var role: Lighting.MixRole
    var tag: String?
    var held: Bool
    var choice: Lighting.RoleChoice
}

struct LightRoleMenu: View, Equatable {
    let deck: Int
    let face: LightRoleFace
    private var m: LightModel { LightModel.shared }

    nonisolated static func == (a: LightRoleMenu, b: LightRoleMenu) -> Bool { a.deck == b.deck && a.face == b.face }

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        let role = face.role
        let live = role != .off
        let c = performDeckColor(deck)
        // [aklight] the chip is SwiftUI; the menu is native, built when it opens
        LMenuButton(items: {
            var r = [LMenu.header(L("light.mix.role", en: "This deck in the lights"))]
            for (c, t) in [(Lighting.RoleChoice.auto, LightMixText.auto), (.primary, LightMixText.primary), (.layer, LightMixText.layerChoice), (.off, LightMixText.offChoice)] {
                r.append(LMenu.item(t + (face.choice == c ? "  ✓" : "")) { m.setRole(deck, c) })
            }
            r.append(LMenu.divider)
            r.append(face.held ? LMenu.item(LightMixText.release) { m.setHold(nil) } : LMenu.item(LightMixText.holdOn(deck)) { m.setHold(deck) })
            return r
        }) {
            HStack(spacing: 2) {
                if face.held { Image(systemName: "pin.fill").font(.system(size: 7)) }
                Text(face.tag ?? "·").font(Typo.label(8.5)).tracking(0.8).lineLimit(1)
                if face.choice != .auto { Text("*").font(Typo.label(8.5)) }
            }
            // [aklight] drawn as the SwiftUI Menu drew it (its label flattened to tinted text: no fill, no outline)
            .foregroundStyle(Tokens.sign)
            .padding(.horizontal, 4).frame(height: 13)
            .contentShape(Rectangle())
        }
        .fixedSize()
        .help(help(role))
    }

    private func pick(_ r: Lighting.RoleChoice, _ title: String) -> some View {
        Button { m.setRole(deck, r) } label: { Text(title + (face.choice == r ? "  ✓" : "")) }
    }

    private func help(_ role: Lighting.MixRole) -> String {
        let what: String
        switch role {
        case .lead: what = L("light.mix.help.lead", en: "This deck leads the lights: its colours, sections, builds and drops.")
        case .second: what = L("light.mix.help.second", en: "Blending in: its show is on part of the rig. It takes the lead when its bass takes over.")
        case .layer: what = L("light.mix.help.layer", en: "Layer: adds pulses on top in the lead's colours, never takes the lead.")
        case .off: what = L("light.mix.help.off", en: "Not in the lights: you can't hear this deck (fader down, cut or stopped).")
        }
        return what + " " + L("light.mix.help.click", en: "Click to choose its role or hold the lights on it.")
    }
}

// [aklight2] The Lighting toolbar's follow indicator is AppKit: `LFollowChips` (LightControlBarView.swift).
