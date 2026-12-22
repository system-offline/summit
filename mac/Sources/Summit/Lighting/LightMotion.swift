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
    var mode = "auto"
    /// Move ids switched off. Remembered in UserDefaults "light.motion.off".
    var off: [String] = []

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
        mode = try c.decodeIfPresent(String.self, forKey: .mode) ?? "auto"
        off = try c.decodeIfPresent([String].self, forKey: .off) ?? []
    }
}

/// The moves (motion/gen.rs `Move`): id, name, what it does, lane colour.
@MainActor enum LightMotionMoves {
    struct Move: Identifiable { var id: String; var name: String; var about: String; var color: Color }

    /// The families the Motion row switches as a whole: sweeps, waves, bounce, beat.
    enum Family: String, CaseIterable, Identifiable {
        case sweeps, waves, bounce, beat
        var id: String { rawValue }
        @MainActor var name: String {
            switch self {
            case .sweeps: return L("mo.f.sw", en: "Sweeps")
            case .waves: return L("mo.f.wa", en: "Waves")
            case .bounce: return L("mo.f.bo", en: "Bounce")
            case .beat: return L("mo.f.be", en: "Beat")
            }
        }
        @MainActor var about: String {
            switch self {
            case .sweeps: return L("mo.f.sw.h", en: "Lights travelling across the rig: ping-pong, pincer, comet, centre out, outside in, call & response, the build roll, colour sweeps")
            case .waves: return L("mo.f.wa.h", en: "Brightness rolling across the rig, and fill & drain")
            case .bounce: return L("mo.f.bo.h", en: "Two balls of light bouncing symmetrically, used now and then as an answer")
            case .beat: return L("mo.f.be.h", en: "Groove lock: drops where the rig plays the track's own kick and bass, and the bars answer in the gaps")
            }
        }
        var ids: [String] {
            switch self {
            case .sweeps: return ["ping_pong", "mirror", "comet", "centre_out", "outside_in", "answer", "roll", "colour_sweep"]
            case .waves: return ["wave", "fill"]
            case .bounce: return ["bounce"]
            case .beat: return ["groove"]
            }
        }
        @MainActor var moves: [Move] { ids.compactMap { id in LightMotionMoves.all.first { $0.id == id } } }
    }

    static var all: [Move] {
        [
            Move(id: "ping_pong", name: L("mo.pp", en: "Ping-pong"),
                 about: L("mo.pp.h", en: "A light sweeps across the wedges and back, easing into the turns; each bar lights as it passes, bottom to top"), color: Color(hex: 0xFFB37A)),
            Move(id: "bounce", name: L("mo.bo", en: "Bounce"),
                 about: L("mo.bo.h2", en: "Two balls of light bounce symmetrically from the centre (or in from the edges), landing on the beat, each rebound lower; the bars show their height"), color: Color(hex: 0x9BE38C)),
            Move(id: "comet", name: L("mo.co", en: "Comet"),
                 about: L("mo.co.h", en: "A light crosses the stage one way with a fading tail, wedges and bars together"), color: Color(hex: 0x8FD0FF)),
            Move(id: "centre_out", name: L("mo.cx", en: "Centre out"),
                 about: L("mo.cx.h", en: "Two lights burst from the centre wedges to the edges; every bar opens from its middle, the centre bar first"), color: Color(hex: 0xFFD66B)),
            Move(id: "outside_in", name: L("mo.oi", en: "Outside in"),
                 about: L("mo.oi.h", en: "Two lights close in from the outer wedges onto the centre; the bars close onto their middle"), color: Color(hex: 0xE2A8FF)),
            Move(id: "wave", name: L("mo.wa", en: "Wave"),
                 about: L("mo.wa.h", en: "A wave of brightness rolls across the wedges; the bars draw it as rising and falling levels"), color: Color(hex: 0x7FE3D4)),
            Move(id: "mirror", name: L("mo.mi", en: "Pincer"),
                 about: L("mo.mi.h", en: "Two mirrored lights sweep from the edges to the centre and back out; the bars follow"), color: Color(hex: 0xFF9E9E)),
            Move(id: "fill", name: L("mo.fi", en: "Fill & drain"),
                 about: L("mo.fi.h", en: "The wedges fill up across the stage and drain again; the bars fill bottom to top with them"), color: Color(hex: 0xA9B8FF)),
            Move(id: "answer", name: L("mo.an", en: "Call & response"),
                 about: L("mo.an.h", en: "The wedges sweep, then the bars answer with the same sweep"), color: Color(hex: 0xFFC1E3)),
            Move(id: "roll", name: L("mo.ro", en: "Roll"),
                 about: L("mo.ro.h", en: "Builds: sweeps close in faster and faster (1 bar → ⅛) while the lit width opens"), color: Color(hex: 0xFFFFFF)),
            Move(id: "colour_sweep", name: L("mo.cs", en: "Colour sweep"),
                 about: L("mo.cs.h", en: "The next colour wipes across the whole rig, then back"), color: Color(hex: 0xC8F08A)),
            Move(id: "groove", name: L("mo.gr", en: "Groove lock"),
                 about: L("mo.gr.h", en: "Plays the track's own kick and bass: the middle wedges hit the beats, the outer ones the notes between, the bars answer in the gaps"), color: Color(hex: 0xFF7A5C)),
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
            HStack(spacing: 4) { Text(L("mo.sheet", en: "Motion")).labelStyle(10); EGLink("settings.setting.motion") }.frame(width: 110, alignment: .leading)   // [guide]
            VStack(alignment: .leading, spacing: 6) {
                Segmented(selection: Binding(get: { p.motion.mode == "off" ? "off" : "auto" },
                                             set: { p.motion.mode = $0 }),
                          options: [("auto", L("mo.auto", en: "Auto")), ("off", L("mo.off", en: "Off"))],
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
                            Text(L("mo.moves2", en: "Single moves · {n} of {t} on",
                                   ["n": LightMotionMoves.all.count - p.motion.off.count, "t": LightMotionMoves.all.count]))
                                .font(Typo.small)
                        }
                        .foregroundStyle(Tokens.muted).contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .help(L("mo.moves.h", en: "Show the moves: click one to leave it out"))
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
            : L("mo.f.part", en: "{f} ({n} of {t})", ["f": f.name, "n": onIDs.count, "t": f.ids.count])
        return Toggle(label, isOn: Binding(
            get: { !onIDs.isEmpty },
            set: { on in
                p.motion.off.removeAll { f.ids.contains($0) }
                if !on { p.motion.off.append(contentsOf: f.ids) }
            }))
        .help(f.about)
    }

    private var help: String {
        if p.motion.mode == "off" {
            return L("mo.off.h", en: "No moves across the rig: the looks before motion (chases, pulses, alternating wedges)")
        }
        if LightMotionMoves.all.allSatisfy({ p.motion.off.contains($0.id) }) {
            return L("mo.none.h", en: "Every move is off: the looks before motion")
        }
        return p.motion.off.isEmpty
            ? L("mo.auto.h", en: "Sweeps, bounces and waves across wedges and bars as one picture, placed from the music")
            : L("mo.some.h", en: "The moves left out are covered by the others")
    }

    private func chip(_ m: LightMotionMoves.Move) -> some View {
        let out = p.motion.off.contains(m.id)
        return Button {
            if out { p.motion.off.removeAll { $0 == m.id } } else { p.motion.off.append(m.id) }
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
        .help(m.about + "\n" + (out ? L("mo.chip.on", en: "Off: click to use it again")
                                    : L("mo.chip.off", en: "Click to leave this move out")))
    }
}
