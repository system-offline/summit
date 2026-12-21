import PerformEngine
import SummitKit
import SummitUI
import SwiftUI

// [spatial] Spatial families (perform/lighting/src/spatial/; LIGHTING_SCHEMES.md › Spatial families): the Generate
// sheet's "Pixel effects" switch (Auto / On / Off, remembered), the one-click "bars are pixel bars" fix when the rig
// still drives the bars as one colour each (8-ch), and names / lane colours for the spatial ideas.

/// `GenParams.spatial` (spatial/ideas.rs `SpatialParams`); the per-idea flags are set by Auto in the engine.
struct LightSpatial: Codable, Equatable, Sendable {
    /// "auto" | "on" | "off". [rows] Set by the Along the bars row now; "light.pixelFx" is only read by the migration.
    var pixel_fx = "auto"

    static var remembered: String {
        get { UserDefaults.standard.string(forKey: "light.pixelFx") ?? "auto" }
        set { UserDefaults.standard.set(newValue, forKey: "light.pixelFx") }
    }

    init() {}
    init(from d: Decoder) throws {
        let c = try d.container(keyedBy: CodingKeys.self)
        pixel_fx = try c.decodeIfPresent(String.self, forKey: .pixel_fx) ?? "auto"
    }
}

enum LightSpatialNames {
    /// Lane / chip names of the spatial ideas.
    @MainActor static func name(_ id: String) -> String? {
        switch id {
        case "pair_sweeps": L("sp.idea.pairs", en: "Mirror sweeps")
        case "pixel_waterfall": L("sp.idea.wf", en: "Waterfall & rise")
        case "pixel_sweeps": L("sp.idea.bs", en: "Bar sweeps")
        case "pixel_glitter": L("sp.idea.gl", en: "Glitter & level")
        default: nil
        }
    }

    static func color(_ id: String) -> Color? {
        switch id {
        case "pair_sweeps": Color(hex: 0xFF9E7A)
        case "pixel_waterfall": Color(hex: 0x7FD4FF)
        case "pixel_sweeps": Color(hex: 0xB9A4FF)
        case "pixel_glitter": Color(hex: 0xFFE08A)
        default: nil
        }
    }
}

/// The Generate sheet's top-level "Pixel effects" row.
struct LSpatialPixelRow: View {
    @Binding var p: LightGenParams
    @State private var px = LightPixelModel.shared

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        HStack(alignment: .firstTextBaseline, spacing: Tokens.s3) {
            HStack(spacing: 4) { Text(L("sp.sheet.px", en: "Pixel effects")).labelStyle(10); EGLink("pixels.setting.pixel_fx") }.frame(width: 110, alignment: .leading)   // [guide]
            VStack(alignment: .leading, spacing: 3) {
                Segmented(selection: Binding(get: { p.spatial.pixel_fx }, set: { p.spatial.pixel_fx = $0 }),
                          options: [("auto", L("sp.px.auto", en: "Auto")),
                                    ("on", L("sp.px.on", en: "On")),
                                    ("off", L("sp.px.off", en: "Off"))],
                          compact: true)
                    .fixedSize()
                Text(help).font(Typo.small).foregroundStyle(Tokens.faint).fixedSize(horizontal: false, vertical: true)
                if !px.pixelBars && p.spatial.pixel_fx != "off" { eightChannel }
            }
            Spacer(minLength: 0)
        }
    }

    private var help: String {
        switch p.spatial.pixel_fx {
        case "on": L("sp.px.on.h", en: "Every track gets one pixel language on the bars (waterfall, bar sweeps or glitter)")
        case "off": L("sp.px.off.h2", en: "No pixel patterns on the bars. Sweeps across the fixtures come from the Motif and Motion, not this switch")
        default: L("sp.px.auto.h", en: "Auto uses segment effects on the tracks that suit them")
        }
    }

    /// The rig drives the bars in 8-ch mode: pixel effects show as one colour per bar. One click switches to the
    /// "MAIN (pixel bars)" venue (MAIN itself is never changed); the bars themselves must be set to 53CH.
    private var eightChannel: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(L("sp.px.8ch", en: "Your bars run as one colour each (8-ch), so pixel effects show as a single colour per bar."))
                .font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
            Text(L("sp.px.8ch.how", en: "If the bars are set to 53CH (addresses 101 · 154 · 207 · 260 · 313), switch the rig:"))
                .font(Typo.small).foregroundStyle(Tokens.faint).fixedSize(horizontal: false, vertical: true)
            Button(L("sp.px.fix", en: "Bars are pixel bars (53-ch, 16 segments)")) {
                px.load()
                px.setPixelBars(true)
            }
            .buttonStyle(FlatButtonStyle(.outline, compact: true))
            .help(L("sp.px.fix.h", en: "Uses the “MAIN (pixel bars)” venue (MAIN stays as it is). Set each bar to 53CH in its menu, at 101, 154, 207, 260 and 313. Switch back under Lighting › Pixel bars."))
            if let e = px.planError { Text(e).font(Typo.small).foregroundStyle(Tokens.danger) }
        }
    }
}

// MARK: - stage hint (8-ch bars)

/// [spatial] Which shows contain pixel cues (`"type":"pixel"`), cached per show revision.
@MainActor enum LightPixelCues {
    private static var cache: [String: Bool] = [:]
    static func has(_ id: String) -> Bool {
        let key = "\(id)#\(LightModel.shared.showsRevision)"
        if let v = cache[key] { return v }
        let v = Lighting.showJSON(trackId: id).map { $0.replacingOccurrences(of: " ", with: "").contains("\"type\":\"pixel\"") } ?? false
        cache[key] = v
        return v
    }
}

/// [spatial] On the 3D stage: the shows in view have pixel effects but the bars run in 8-ch mode, so the stage
/// (and the real bars) show one colour per bar. Says so, with the one-click switch. Hidden on pixel bars.
struct LSpatialBarsHint: View {
    private var m: LightModel { LightModel.shared }
    @State private var px = LightPixelModel.shared

    private var visible: Bool {
        if px.pixelBars { return false }
        if m.isOn, let v = m.venue, v.fixtures.contains(where: { $0.kind == "bar" && ($0.cells ?? 1) > 1 }) { return false }
        let ids = ([m.selectedID] + PerformModel.shared.trackIDs).compactMap { $0 }
        return ids.contains { LightPixelCues.has($0) }
    }

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        if visible {
            HStack(spacing: Tokens.s2) {
                Image(systemName: "rectangle.split.1x2").font(.system(size: 11)).foregroundStyle(Tokens.cyan)
                Text(L("sp.hint.8ch", en: "Bars are in 8-ch mode: pixel effects show as one colour per bar"))
                    .font(Typo.small).foregroundStyle(Tokens.text).lineLimit(1)
                Button(L("sp.hint.switch", en: "Switch to pixel bars…")) {
                    px.load()
                    px.setPixelBars(true)
                }
                .buttonStyle(FlatButtonStyle(.outline, compact: true)).fixedSize()
                .help(L("sp.px.fix.h", en: "Uses the “MAIN (pixel bars)” venue (MAIN stays as it is). Set each bar to 53CH in its menu, at 101, 154, 207, 260 and 313. Switch back under Lighting › Pixel bars."))
            }
            .padding(.horizontal, Tokens.s3).padding(.vertical, 6)
            .background(Color.black.opacity(0.6))
        }
    }
}
