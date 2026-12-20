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
    static var lead: String { L("light.mix.lead", en: "LEAD", ja: "リード") }
    static var blend: String { L("light.mix.blend", en: "BLEND", ja: "ブレンド") }
    static var layer: String { L("light.mix.layer", en: "LAYER", ja: "レイヤー") }
    static var hold: String { L("light.mix.hold", en: "Hold", ja: "ホールド") }
    static var held: String { L("light.mix.held", en: "HELD", ja: "固定") }
    static var auto: String { L("light.mix.role.auto", en: "Auto (worked out from the mix)", ja: "自動（ミックスから判断）") }
    static var primary: String { L("light.mix.role.primary", en: "Primary: a full track", ja: "プライマリ：フルトラック") }
    static var layerChoice: String { L("light.mix.role.layer", en: "Layer: loop, drums, samples, acapella", ja: "レイヤー：ループ、ドラム、サンプル、アカペラ") }
    static var offChoice: String { L("light.mix.role.off", en: "Off: keep this deck out of the lights", ja: "オフ：このデッキを照明に出さない") }
    static var off: String { L("light.mix.off", en: "OFF", ja: "オフ") }
    static func holdOn(_ d: Int) -> String {
        L("light.mix.holdOn", en: "Hold the lights on deck {d}", ja: "照明をデッキ{d}に固定", ["d": performDeckLetter(d)])
    }
    static var release: String { L("light.mix.release", en: "Release the hold (follow the mix)", ja: "固定を解除（ミックスに追従）") }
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
struct LightRoleTag: View {
    let deck: Int
    private var m: LightModel { LightModel.shared }

    var body: some View {
        let s = m.mix
        if m.isOn, s.mode == .auto, s.roles.indices.contains(deck) {
            let role = s.roles[deck]
            let live = role != .off
            let c = performDeckColor(deck)
            Menu {
                Section(L("light.mix.role", en: "This deck in the lights", ja: "このデッキの照明での役割")) {
                    pick(.auto, LightMixText.auto, s)
                    pick(.primary, LightMixText.primary, s)
                    pick(.layer, LightMixText.layerChoice, s)
                    pick(.off, LightMixText.offChoice, s)
                }
                Divider()
                if s.hold == deck {
                    Button(LightMixText.release) { m.setHold(nil) }
                } else {
                    Button(LightMixText.holdOn(deck)) { m.setHold(deck) }
                }
            } label: {
                HStack(spacing: 2) {
                    if s.hold == deck { Image(systemName: "pin.fill").font(.system(size: 7)) }
                    Text(LightMixText.tag(s, deck) ?? "·").font(Typo.label(8.5)).tracking(0.8).lineLimit(1)
                    if s.choices[deck] != .auto { Text("*").font(Typo.label(8.5)) }
                }
                .foregroundStyle(role == .lead ? Tokens.ink : live ? c : Tokens.faint)
                .padding(.horizontal, 4).frame(height: 13)
                .background(role == .lead ? c : .clear, in: RoundedRectangle(cornerRadius: 2))
                .overlay { if role != .lead && live { RoundedRectangle(cornerRadius: 2).strokeBorder(c.opacity(0.55), lineWidth: 1) } }
                .contentShape(Rectangle())
            }
            .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
            .help(help(s, role))
        }
    }

    private func pick(_ r: Lighting.RoleChoice, _ title: String, _ s: LightMixState) -> some View {
        Button { m.setRole(deck, r) } label: { Text(title + (s.choices[deck] == r ? "  ✓" : "")) }
    }

    private func help(_ s: LightMixState, _ role: Lighting.MixRole) -> String {
        let what: String
        switch role {
        case .lead: what = L("light.mix.help.lead", en: "This deck leads the lights: its colours, sections, builds and drops.",
                             ja: "このデッキが照明をリード：色、セクション、ビルド、ドロップ。")
        case .second: what = L("light.mix.help.second", en: "Blending in: its show is on part of the rig. It takes the lead when its bass takes over.",
                               ja: "ブレンド中：このショーはリグの一部に出ています。低音が入れ替わるとリードになります。")
        case .layer: what = L("light.mix.help.layer", en: "Layer: adds pulses on top in the lead's colours, never takes the lead.",
                              ja: "レイヤー：リードの色でパルスを重ねます。リードは取りません。")
        case .off: what = L("light.mix.help.off", en: "Not in the lights: you can't hear this deck (fader down, cut or stopped).",
                            ja: "照明に出ていません：このデッキは聞こえていません（フェーダーが下がっている、カット、または停止）。")
        }
        return what + " " + L("light.mix.help.click", en: "Click to choose its role or hold the lights on it.", ja: "クリックで役割の変更や固定ができます。")
    }
}

/// Lighting toolbar: who leads, who is blending in and how far, the layers; Hold pins the lead where it is.
struct LightFollowIndicator: View {
    /// [fixlight] Narrow toolbars: Hold as a pin icon (its tooltip says what it does).
    var holdIconOnly = false
    private var m: LightModel { LightModel.shared }
    private var perf: PerformModel { PerformModel.shared }

    var body: some View {
        let s = m.mix
        HStack(spacing: 5) {
            // [fixlight] Room for every deck's chip whatever the deck count, so Hold and what follows it stay put
            // when you switch between 2 and 4 decks.
            HStack(spacing: 5) {
                ForEach(0..<max(2, min(perf.deckCount, Lighting.decks)), id: \.self) { d in chip(d, s) }
            }
            .frame(width: CGFloat(Lighting.decks) * 25 - 5, alignment: .leading)
            Button { m.setHold(s.hold == nil ? s.lead : nil) } label: {
                if holdIconOnly { Image(systemName: s.hold == nil ? "pin" : "pin.fill") }
                else { Label(LightMixText.hold, systemImage: s.hold == nil ? "pin" : "pin.fill") }
            }
            .buttonStyle(FlatButtonStyle(.outline, active: s.hold != nil, compact: true))
            .fixedSize()
            .disabled(!m.isOn || (s.hold == nil && s.lead == nil))
            .help(L("light.mix.hold.help", en: "Hold: keep the lights on the deck that leads now, whatever the mixer does. Press again to follow the mix.",
                    ja: "ホールド：ミキサーの操作にかかわらず、今リードしているデッキに照明を固定。もう一度押すとミックスに追従します。"))
        }
        .help(L("light.mix.help", en: "The lights follow the mix by themselves. Filled = the deck leading the look; the bar = how far the next track's show is in; a dot = a layer on top. The lead moves when the bass does.",
                ja: "照明は自動でミックスに追従します。塗り＝リード中のデッキ、バー＝次の曲のショーがどこまで入っているか、点＝上に重なるレイヤー。低音が入れ替わるとリードも移ります。"))
    }

    @ViewBuilder private func chip(_ d: Int, _ s: LightMixState) -> some View {
        let role = m.isOn ? s.roles[d] : .off
        let c = performDeckColor(d)
        ZStack(alignment: .bottomLeading) {
            RoundedRectangle(cornerRadius: 2).fill(role == .lead ? c : .clear)
            RoundedRectangle(cornerRadius: 2).strokeBorder(role == .off ? Tokens.lineSoft : c.opacity(role == .lead ? 1 : 0.6), lineWidth: 1)
            if role == .second {
                // how far its show is in: fills up to half the rig, then the bass swap hands it the lead
                Rectangle().fill(c.opacity(0.8)).frame(width: 20 * s.blend, height: 3)
            }
            Text(performDeckLetter(d)).font(Typo.label(10))
                .foregroundStyle(role == .lead ? Tokens.ink : role == .off ? Tokens.faint : c)
                .frame(width: 20, height: 18)
            if role == .layer { Circle().fill(c).frame(width: 4, height: 4).offset(x: 14, y: -12) }
            if s.pending == d { RoundedRectangle(cornerRadius: 2).strokeBorder(Tokens.hi.opacity(0.9), lineWidth: 1) }
        }
        .frame(width: 20, height: 18)
        .accessibilityLabel(performDeckLetter(d) + " " + (LightMixText.tag(s, d) ?? ""))
    }
}
