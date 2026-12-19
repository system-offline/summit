import PerformEngine
import SummitKit
import SummitUI
import SwiftUI

// [accents] Accent punctuation (perform/lighting/src/accents/; LIGHTING_ACCENTS.md): the timeline's Accents lane
// (a tick per accent marker, coloured by kind; the ones that got light stand full height), the why for a picked
// section, the photosensitive-safe switch, and the hand-off of a track's accents from the analysis layer to the
// generator. There is no on/off control in Generate: "Accent punctuation" is one of the Ideas chips.

/// `GenParams.accents` (accents/mod.rs `AccentParams`); `mode` stays the engine's "auto" (the Ideas decide).
struct LightAccentParams: Codable, Equatable, Sendable {
    /// Photosensitive-safe accents: at most 2.5 flashes a second, softened, half depth. Remembered.
    var safe = LightAccentParams.rememberedSafe

    static var rememberedSafe: Bool {
        get { UserDefaults.standard.bool(forKey: "light.accents.safe") }
        set { UserDefaults.standard.set(newValue, forKey: "light.accents.safe") }
    }

    init() {}
    init(from d: Decoder) throws {
        let c = try d.container(keyedBy: CodingKeys.self)
        safe = try c.decodeIfPresent(Bool.self, forKey: .safe) ?? LightAccentParams.rememberedSafe
    }
}

/// `show.accents` (accents/gen.rs `AccentReport`).
struct LightAccentReport: Decodable, Sendable {
    struct Mark: Decodable, Sendable {
        var t: Double
        var ms: Double
        var dur: Double?
        var kind: String
        var strength: Double
        var group: Int?
        var phase: Double?
        var how: String?
        var skip: String?
        var lit: Bool { !(how ?? "").isEmpty }
    }
    struct Group: Decodable, Sendable {
        var id: Int
        var kind: String
        var count: Int
        var treated: Int
        var first_s: Double
        var how: String
        var why: String
        var why_ja: String
    }
    var source: String?
    var total: Int?
    var treated: Int?
    var safe: Bool?
    var flash_gap_ms: Double?
    var why: String?
    var why_ja: String?
    var groups: [Group]?
    var marks: [Mark]?
    var sections: [String]?
    var sections_ja: [String]?

    /// What section `i` got ("synth stab ×12 → pixel-bar dashes in amber"), or nil.
    @MainActor func line(_ i: Int) -> String? {
        guard let en = sections, en.indices.contains(i), !en[i].isEmpty else { return nil }
        let ja = (sections_ja ?? []).indices.contains(i) ? sections_ja![i] : en[i]
        return L("la.sec", en: en[i], ja: ja)
    }

    /// The section's own why with the accents part taken out (it is shown on its own).
    func stripped(_ why: String, _ i: Int?) -> String {
        guard let i, let en = sections, en.indices.contains(i), !en[i].isEmpty else { return why }
        return why.replacingOccurrences(of: "; accents: " + en[i], with: "")
    }

    /// Counts for the tooltip of a section spanning [a, b) in show units: lit, and why the others were not.
    @MainActor func tally(_ a: Double, _ b: Double) -> String {
        let ms = (marks ?? []).filter { $0.t >= a && $0.t < b }
        guard !ms.isEmpty else { return "" }
        let lit = ms.filter(\.lit).count
        var parts = [L("la.tally.lit", en: "{n} of {m} accents lit", ja: "アクセント {m} 個中 {n} 個を点灯", ["n": lit, "m": ms.count])]
        let reasons = Dictionary(grouping: ms.filter { !$0.lit }, by: { $0.skip ?? "" }).sorted { $0.value.count > $1.value.count }
        for (r, v) in reasons { parts.append("\(v.count) × " + LightAccentLook.skip(r)) }
        return parts.joined(separator: "\n")
    }
}

enum LightAccentLook {
    static let idea = "accent_punct"

    /// Tick colour per kind (accents/data.rs `legend`).
    static func color(_ kind: String) -> Color {
        switch kind {
        case "stab": Color(hex: 0x00D8FF)
        case "vocal": Color(hex: 0xFF7AB6)
        case "orch_hit": Color(hex: 0xFFC53D)
        case "roll_end": Color(hex: 0xFF8A3D)
        case "swell": Color(hex: 0xB58CFF)
        case "riser_peak": Color(hex: 0x7FB2FF)
        case "impact": Color(hex: 0xFF5A4F)
        case "sub_drop": Color(hex: 0x4F6BFF)
        case "silence": Color(hex: 0x9AA0A6)
        case "tape_stop": Color(hex: 0xC49A6C)
        case "glitch": Color(hex: 0x5BE38A)
        case "bass_out": Color(hex: 0x6E7BD9)
        case "signature": Color(hex: 0x2FD3C0)
        default: Color(hex: 0x8A8F98)
        }
    }

    @MainActor static func name(_ id: String) -> String? {
        id == idea ? L("la.idea", en: "Accent punctuation", ja: "アクセントの句読点") : nil
    }

    static func laneColor(_ id: String) -> Color? { id == idea ? Color(hex: 0x00D8FF) : nil }

    /// Why an accent got no light (accents/select.rs `Skip`).
    @MainActor static func skip(_ id: String) -> String {
        switch id {
        case "weak": L("la.skip.weak", en: "too weak or uncertain", ja: "弱い・不確か")
        case "outside": L("la.skip.outside", en: "outside the music", ja: "音楽の外")
        case "not_signature": L("la.skip.notsig", en: "a recurring sound that isn't this track's signature light", ja: "この曲のシグネチャーではない繰り返し音")
        case "density": L("la.skip.density", en: "over the per-bar cap", ja: "1 小節あたりの上限超過")
        case "budget": L("la.skip.budget", en: "over the one-off budget", ja: "単発の予算超過")
        case "marked": L("la.skip.marked", en: "the show already marks this moment (drop hit, strobe, build)", ja: "ショーが既にこの瞬間を示している（ドロップヒット・ストロボ・ビルド）")
        case "flash_rate": L("la.skip.flash", en: "too close to another flash (flash-rate limit)", ja: "他のフラッシュに近すぎる（フラッシュ頻度の上限）")
        case "safe": L("la.skip.safe", en: "left out in photosensitive-safe mode", ja: "光過敏セーフモードでは省略")
        default: L("la.skip.other", en: "not selected", ja: "未選択")
        }
    }
}

enum LightAccentLane {
    /// A tick per accent at its exact time: lit ones full height in the kind's colour (signature hits carry a
    /// cap), the rest short and dim. Long accents (gaps, swells) get a faint span.
    static func draw(_ ctx: GraphicsContext, report: LightAccentReport, seconds: (Double) -> Double, y: CGFloat, h: CGFloat, w: CGFloat, dur: Double) {
        ctx.fill(Path(CGRect(x: 0, y: y, width: w, height: h)), with: .color(Color.black.opacity(0.35)))
        let marks = report.marks ?? []
        for m in marks where !m.lit {
            let x = CGFloat(seconds(m.t) / dur) * w
            ctx.fill(Path(CGRect(x: x - 0.5, y: y + h * 0.62, width: 1, height: h * 0.38)), with: .color(LightAccentLook.color(m.kind).opacity(0.38)))
        }
        for m in marks where m.lit {
            let x = CGFloat(seconds(m.t) / dur) * w
            let c = LightAccentLook.color(m.kind)
            if let d = m.dur, d > 0 {
                let x1 = CGFloat(seconds(m.t + d) / dur) * w
                if x1 - x > 2 { ctx.fill(Path(CGRect(x: x, y: y + 1, width: x1 - x, height: h - 2)), with: .color(c.opacity(0.22))) }
            }
            ctx.fill(Path(CGRect(x: x - 0.75, y: y + 1, width: 1.5, height: h - 2)), with: .color(c))
            if (m.group ?? -1) >= 0 {
                ctx.fill(Path(CGRect(x: x - 1.5, y: y + 1, width: 3, height: 2)), with: .color(c))
            }
        }
    }
}

/// The picked section's accents in the why line: what they got, in the first lit kind's colour.
struct LAccentWhy: View {
    var report: LightAccentReport
    var index: Int
    var start: Double
    var end: Double

    var body: some View {
        if let line = report.line(index) {
            let kind = (report.marks ?? []).first { $0.lit && $0.t >= start && $0.t < end }?.kind ?? "stab"
            Text(L("la.why", en: "Accents: {l}", ja: "アクセント：{l}", ["l": line]))
                .font(Typo.small.weight(.medium)).foregroundStyle(LightAccentLook.color(kind)).lineLimit(1)
                .help(report.tally(start, end))
        }
    }
}

/// Generate sheet › Advanced: the one accent setting that isn't an Idea chip.
struct LAccentSafeRow: View {
    @Binding var p: LightGenParams

    var body: some View {
        Toggle(L("la.safe", en: "Photosensitive-safe accents (at most 2.5 flashes a second, softened)", ja: "光過敏に配慮したアクセント（毎秒 2.5 回まで・やわらかく）"),
               isOn: Binding(get: { p.accents.safe }, set: { p.accents.safe = $0; LightAccentParams.rememberedSafe = $0 }))
            .help(L("la.safe.h", en: "Accent punctuation never flashes faster than 8 times a second. This lowers it to 2.5, halves the depth and softens the edges; glitch stutters are left out.",
                    ja: "アクセントの句読点は毎秒 8 回より速く光りません。これをオンにすると 2.5 回まで・深さ半分・立ち上がりをやわらかくし、グリッチのスタッターは省きます。"))
    }
}

enum LightAccentBridge {
    /// Before generating: hand the track's accent markers to the lighting generator. The library core's
    /// `accents.get {uid}` is lazy (the first read analyses the track, about a quarter of a second, so this runs
    /// off the main thread); the result goes to the generator's sidecar with `accents.put`. A track the core has
    /// no markers for loses its sidecar, so a show never uses stale ones.
    @discardableResult
    static func sync(id: String, core: SummitCore?, lighting: Lighting) -> String {
        guard let core else { return "no core" }
        func get(_ params: String) -> LightJSON? {
            guard let d = try? core.callRaw("accents.get", params), let j = try? JSONDecoder().decode(LightJSON.self, from: d) else { return nil }
            return j["ok"] ?? j
        }
        let quoted = "\"\(id.replacingOccurrences(of: "\\", with: "").replacingOccurrences(of: "\"", with: ""))\""
        // lighting ids are library uids; an old numeric id still works
        guard let body = get("{\"uid\":\(quoted)}") ?? Int64(id).flatMap({ get("{\"id\":\($0)}") }) else { return "unavailable" }
        guard let acc = body["accents"], case .object = acc else {
            _ = try? lighting.call("accents.remove", ["track_id": .string(id)])
            return "none"
        }
        _ = try? lighting.call("accents.put", ["track_id": .string(id), "accents": acc])
        return "ok"
    }
}
