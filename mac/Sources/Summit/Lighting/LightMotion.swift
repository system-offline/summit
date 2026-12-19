import SummitKit
import SummitUI
import SwiftUI

// [motion] Moves across the rig (perform/lighting/src/motion/; LIGHTING_MOTION.md): sweeps, bounces, comets,
// waves… drawn on the wedges and the pixel bars as one picture. The Generate sheet's "Motion" row switches them
// (Auto / Off) and each move on its own (chips, remembered); names and lane colours for the timeline's
// `motion_<id>` lanes.

/// `GenParams.motion` (motion/gen.rs `MotionParams`).
struct LightMotionParams: Codable, Equatable, Sendable {
    /// "auto" | "off". Remembered in UserDefaults "light.motion.mode".
    var mode = LightMotionParams.rememberedMode
    /// Move ids switched off. Remembered in UserDefaults "light.motion.off".
    var off: [String] = LightMotionParams.rememberedOff

    static var rememberedMode: String {
        get { UserDefaults.standard.string(forKey: "light.motion.mode") ?? "auto" }
        set { UserDefaults.standard.set(newValue, forKey: "light.motion.mode") }
    }
    static var rememberedOff: [String] {
        get { UserDefaults.standard.stringArray(forKey: "light.motion.off") ?? [] }
        set { UserDefaults.standard.set(newValue, forKey: "light.motion.off") }
    }

    init() {}
    init(from d: Decoder) throws {
        let c = try d.container(keyedBy: CodingKeys.self)
        mode = try c.decodeIfPresent(String.self, forKey: .mode) ?? LightMotionParams.rememberedMode
        off = try c.decodeIfPresent([String].self, forKey: .off) ?? []
    }
}

/// The moves (motion/gen.rs `Move`): id, name, what it does, lane colour.
@MainActor enum LightMotionMoves {
    struct Move: Identifiable { var id: String; var name: String; var about: String; var color: Color }

    /// The families the Motion row switches as a whole: sweeps, waves, bounce.
    enum Family: String, CaseIterable, Identifiable {
        case sweeps, waves, bounce
        var id: String { rawValue }
        @MainActor var name: String {
            switch self {
            case .sweeps: return L("mo.f.sw", en: "Sweeps", ja: "スイープ")
            case .waves: return L("mo.f.wa", en: "Waves", ja: "ウェーブ")
            case .bounce: return L("mo.f.bo", en: "Bounce", ja: "バウンド")
            }
        }
        @MainActor var about: String {
            switch self {
            case .sweeps: return L("mo.f.sw.h", en: "Lights travelling across the rig: ping-pong, pincer, comet, centre out, outside in, call & response, the build roll, colour sweeps",
                                   ja: "リグを横切る光：往復、挟み込み、コメット、中央から外へ、外から中央へ、コール＆レスポンス、ビルドのロール、カラースイープ")
            case .waves: return L("mo.f.wa.h", en: "Brightness rolling across the rig, and fill & drain",
                                  ja: "リグを流れる明るさの波と満ち引き")
            case .bounce: return L("mo.f.bo.h", en: "Two balls of light bouncing symmetrically, used now and then as an answer",
                                   ja: "左右対称に弾む 2 つの光の玉（ときどき応答として）")
            }
        }
        var ids: [String] {
            switch self {
            case .sweeps: return ["ping_pong", "mirror", "comet", "centre_out", "outside_in", "answer", "roll", "colour_sweep"]
            case .waves: return ["wave", "fill"]
            case .bounce: return ["bounce"]
            }
        }
        @MainActor var moves: [Move] { ids.compactMap { id in LightMotionMoves.all.first { $0.id == id } } }
    }

    static var all: [Move] {
        [
            Move(id: "ping_pong", name: L("mo.pp", en: "Ping-pong", ja: "往復"),
                 about: L("mo.pp.h", en: "A light sweeps across the wedges and back, easing into the turns; each bar lights as it passes, bottom to top",
                          ja: "光がウェッジを端から端へ往復し、折り返しで緩む。通過に合わせて各バーが下から上へ点く"), color: Color(hex: 0xFFB37A)),
            Move(id: "bounce", name: L("mo.bo", en: "Bounce", ja: "バウンド"),
                 about: L("mo.bo.h2", en: "Two balls of light bounce symmetrically from the centre (or in from the edges), landing on the beat, each rebound lower; the bars show their height",
                          ja: "二つの光の玉が中央から左右対称に（または両端から内へ）弾み、拍に着地して次第に低くなる。バーはその高さを描く"), color: Color(hex: 0x9BE38C)),
            Move(id: "comet", name: L("mo.co", en: "Comet", ja: "コメット"),
                 about: L("mo.co.h", en: "A light crosses the stage one way with a fading tail, wedges and bars together",
                          ja: "尾を引く光がステージを一方向に横切る。ウェッジとバーが一緒に"), color: Color(hex: 0x8FD0FF)),
            Move(id: "centre_out", name: L("mo.cx", en: "Centre out", ja: "中央から外へ"),
                 about: L("mo.cx.h", en: "Two lights burst from the centre wedges to the edges; every bar opens from its middle, the centre bar first",
                          ja: "中央のウェッジから両端へ光が弾け、各バーは中央から開く（中央のバーから順に）"), color: Color(hex: 0xFFD66B)),
            Move(id: "outside_in", name: L("mo.oi", en: "Outside in", ja: "外から中央へ"),
                 about: L("mo.oi.h", en: "Two lights close in from the outer wedges onto the centre; the bars close onto their middle",
                          ja: "外側のウェッジから中央へ光が閉じ、バーも中央へ閉じる"), color: Color(hex: 0xE2A8FF)),
            Move(id: "wave", name: L("mo.wa", en: "Wave", ja: "ウェーブ"),
                 about: L("mo.wa.h", en: "A wave of brightness rolls across the wedges; the bars draw it as rising and falling levels",
                          ja: "明るさの波がウェッジを流れ、バーはそれを上下するレベルで描く"), color: Color(hex: 0x7FE3D4)),
            Move(id: "mirror", name: L("mo.mi", en: "Pincer", ja: "挟み込み"),
                 about: L("mo.mi.h", en: "Two mirrored lights sweep from the edges to the centre and back out; the bars follow",
                          ja: "鏡像の 2 つの光が端から中央へ、また外へ。バーが追う"), color: Color(hex: 0xFF9E9E)),
            Move(id: "fill", name: L("mo.fi", en: "Fill & drain", ja: "満ち引き"),
                 about: L("mo.fi.h", en: "The wedges fill up across the stage and drain again; the bars fill bottom to top with them",
                          ja: "ウェッジがステージを満たしては引き、バーも一緒に下から上へ満ちる"), color: Color(hex: 0xA9B8FF)),
            Move(id: "answer", name: L("mo.an", en: "Call & response", ja: "コール＆レスポンス"),
                 about: L("mo.an.h", en: "The wedges sweep, then the bars answer with the same sweep",
                          ja: "ウェッジがスイープし、バーが同じ動きで応える"), color: Color(hex: 0xFFC1E3)),
            Move(id: "roll", name: L("mo.ro", en: "Roll", ja: "ロール"),
                 about: L("mo.ro.h", en: "Builds: sweeps close in faster and faster (1 bar → ⅛) while the lit width opens",
                          ja: "ビルド：スイープが次第に速く（1 小節 → ⅛）閉じ、点灯幅が広がる"), color: Color(hex: 0xFFFFFF)),
            Move(id: "colour_sweep", name: L("mo.cs", en: "Colour sweep", ja: "カラースイープ"),
                 about: L("mo.cs.h", en: "The next colour wipes across the whole rig, then back",
                          ja: "次の色がリグ全体を拭うように広がり、また戻る"), color: Color(hex: 0xC8F08A)),
        ]
    }

    private static func move(lane: String) -> Move? {
        guard lane.hasPrefix("motion_") else { return nil }
        let id = String(lane.dropFirst(7))
        return all.first { $0.id == id }
    }

    /// Name of a timeline lane (`motion_<id>`).
    static func name(_ lane: String) -> String? { move(lane: lane)?.name }
    /// What a lane's move does (tooltips).
    static func about(_ lane: String) -> String? { move(lane: lane)?.about }
    static func color(_ lane: String) -> Color? { move(lane: lane)?.color }
}

/// The Generate sheet's "Motion" row: Auto / Off, one switch per family (Sweeps, Waves, Bounce; remembered),
/// and the single moves grouped by family behind a fold (click a chip = that move on / off).
struct LMotionRow: View {
    @Binding var p: LightGenParams
    @AppStorage("light.motion.open") private var open = false

    @ViewBuilder var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: Tokens.s3) {
            Text(L("mo.sheet", en: "Motion", ja: "モーション")).labelStyle(10).frame(width: 110, alignment: .leading)
            VStack(alignment: .leading, spacing: 6) {
                Segmented(selection: Binding(get: { p.motion.mode == "off" ? "off" : "auto" },
                                             set: { p.motion.mode = $0; LightMotionParams.rememberedMode = $0 }),
                          options: [("auto", L("mo.auto", en: "Auto", ja: "自動")), ("off", L("mo.off", en: "Off", ja: "オフ"))],
                          compact: true)
                    .fixedSize()
                if p.motion.mode != "off" {
                    HStack(spacing: Tokens.s4) {
                        ForEach(LightMotionMoves.Family.allCases) { family($0) }
                    }
                    .toggleStyle(.checkbox).font(Typo.small)
                    // the single moves fold away (remembered) so the sheet stays short
                    Button { open.toggle() } label: {
                        HStack(spacing: 4) {
                            Image(systemName: open ? "chevron.down" : "chevron.right").font(.system(size: 8, weight: .semibold))
                            Text(L("mo.moves2", en: "Single moves · {n} of {t} on", ja: "個別の動き・{t} 中 {n} がオン",
                                   ["n": LightMotionMoves.all.count - p.motion.off.count, "t": LightMotionMoves.all.count]))
                                .font(Typo.small)
                        }
                        .foregroundStyle(Tokens.muted).contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .help(L("mo.moves.h", en: "Show the moves: click one to leave it out", ja: "動きを表示：クリックで外す"))
                }
                if !chipsShown {
                    Text(help).font(Typo.small).foregroundStyle(Tokens.faint).fixedSize(horizontal: false, vertical: true)
                }
            }
            Spacer(minLength: 0)
        }
        if chipsShown {
            VStack(alignment: .leading, spacing: 5) {
                ForEach(LightMotionMoves.Family.allCases) { f in
                    HStack(alignment: .firstTextBaseline, spacing: Tokens.s3) {
                        Text(f.name).font(Typo.small).foregroundStyle(Tokens.faint).frame(width: 110, alignment: .leading)
                        Flow(spacing: 4) { ForEach(f.moves) { chip($0) } }
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }
                }
            }
        }
    }

    private var chipsShown: Bool { p.motion.mode != "off" && open }

    /// A family's switch: on = every move of it on; off = all left out. Partly on shows "n of t".
    private func family(_ f: LightMotionMoves.Family) -> some View {
        let onIDs = f.ids.filter { !p.motion.off.contains($0) }
        let label = onIDs.count == 0 || onIDs.count == f.ids.count ? f.name
            : L("mo.f.part", en: "{f} ({n} of {t})", ja: "{f}（{t} 中 {n}）", ["f": f.name, "n": onIDs.count, "t": f.ids.count])
        return Toggle(label, isOn: Binding(
            get: { !onIDs.isEmpty },
            set: { on in
                p.motion.off.removeAll { f.ids.contains($0) }
                if !on { p.motion.off.append(contentsOf: f.ids) }
                LightMotionParams.rememberedOff = p.motion.off
            }))
        .help(f.about)
    }

    private var help: String {
        if p.motion.mode == "off" {
            return L("mo.off.h", en: "No moves across the rig: the looks before motion (chases, pulses, alternating wedges)",
                     ja: "リグを横切る動きなし：以前のルック（チェイス、パルス、交互点灯）")
        }
        if LightMotionMoves.all.allSatisfy({ p.motion.off.contains($0.id) }) {
            return L("mo.none.h", en: "Every move is off: the looks before motion", ja: "すべての動きがオフ：以前のルック")
        }
        return p.motion.off.isEmpty
            ? L("mo.auto.h", en: "Sweeps, bounces and waves across wedges and bars as one picture, placed from the music",
                ja: "スイープ・バウンド・ウェーブをウェッジとバーで一つの絵に。音楽に合わせて配置")
            : L("mo.some.h", en: "The moves left out are covered by the others",
                ja: "外した動きは他の動きが補います")
    }

    private func chip(_ m: LightMotionMoves.Move) -> some View {
        let out = p.motion.off.contains(m.id)
        return Button {
            if out { p.motion.off.removeAll { $0 == m.id } } else { p.motion.off.append(m.id) }
            LightMotionParams.rememberedOff = p.motion.off
        } label: {
            HStack(spacing: 4) {
                Circle().fill(out ? Tokens.line : m.color.opacity(0.85)).frame(width: 5, height: 5)
                Text(m.name).font(Typo.small).strikethrough(out)
            }
            .padding(.horizontal, 7).padding(.vertical, 2)
            .foregroundStyle(out ? Tokens.faint : Tokens.hi)
            .overlay(Capsule().stroke(out ? Tokens.line : Tokens.muted.opacity(0.6), lineWidth: 0.5))
            .contentShape(Capsule())
        }
        .buttonStyle(.plain)
        .help(m.about + "\n" + (out ? L("mo.chip.on", en: "Off: click to use it again", ja: "オフ：クリックで再び使う")
                                    : L("mo.chip.off", en: "Click to leave this move out", ja: "クリックでこの動きを外す")))
    }
}
