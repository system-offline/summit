import PerformEngine
import SummitKit
import SummitUI
import SwiftUI

// [schemes] Colour schemes (perform/LIGHTING_SCHEMES.md, perform/lighting/src/schemes/):
// the Generate sheet's Scheme picker (`LSchemePicker`), the live Scheme switch next to House /
// Freeze (`LSchemeLive`), and the scheme tag on the timeline's "why" line (`LSchemeTag`).

/// The engine's scheme library (`schemes.catalog`), fetched once.
struct LSchemeCatalog: Decodable, Sendable {
    struct Swatch: Decodable, Sendable, Hashable {
        var id: String; var name: String; var rgb: [Int]
        var color: Color { Color(red: Double(rgb[0]) / 255, green: Double(rgb[1]) / 255, blue: Double(rgb[2]) / 255) }
    }
    struct Scheme: Decodable, Sendable, Identifiable, Hashable {
        var id: String; var name: String
        var summary: String; var kind: String; var hues: Int
        var base: Swatch; var contrast: Swatch; var accent: Swatch; var punct: Swatch
        var swatches: [Swatch] {
            var out: [Swatch] = []
            for s in [base, contrast, accent, punct] where !out.contains(where: { $0.id == s.id }) { out.append(s) }
            return out
        }
    }
    var schemes: [Scheme]

    @MainActor static var shared: LSchemeCatalog? = {
        // Perform's engine when it runs, else the generation worker (works with Perform and lighting off)
        if let e = PerformModel.shared.engine, let c = try? e.lighting.call("schemes.catalog", as: LSchemeCatalog.self) { return c }
        let m = LightModel.shared
        guard let w = try? m.acquireWorker() else { return nil }
        defer { m.releaseWorker() }
        return try? w.lighting.call("schemes.catalog", as: LSchemeCatalog.self)
    }()

    func scheme(_ id: String) -> Scheme? { schemes.first { $0.id == id } }
    @MainActor static func name(_ s: Scheme) -> String { L("ls.name", en: s.name) }
    @MainActor static func summary(_ s: Scheme) -> String { L("ls.sum", en: s.summary) }
    @MainActor static func kind(_ k: String) -> String {
        switch k {
        case "monochrome": return L("ls.k.mono", en: "monochrome")
        case "complementary": return L("ls.k.comp", en: "complementary")
        case "split-complementary": return L("ls.k.split", en: "split-complementary")
        case "analogous": return L("ls.k.ana", en: "analogous")
        case "triad": return L("ls.k.triad", en: "triad")
        case "whites": return L("ls.k.whites", en: "whites")
        case "pastel": return L("ls.k.pastel", en: "pastel")
        default: return k
        }
    }
}

/// A row of colour chips (no card: flat chips on the panel, a hairline edge so whites show).
struct LSchemeSwatches: View {
    let scheme: LSchemeCatalog.Scheme
    var size: CGFloat = 11
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        HStack(spacing: 2) {
            ForEach(scheme.swatches, id: \.id) { s in
                Rectangle().fill(s.color).frame(width: size, height: size)
                    .overlay(Rectangle().stroke(Tokens.line, lineWidth: 0.5))
                    .help(L("ls.sw", en: s.name))
            }
        }
    }
}

/// Generate sheet: Auto (from the music, with the effects) · Off (classic palettes) · a scheme.
struct LSchemePicker: View {
    @Binding var p: LightGenParams
    private let cat = LSchemeCatalog.shared

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        HStack(alignment: .firstTextBaseline, spacing: Tokens.s3) {
            HStack(spacing: 4) { Text(L("ls.title", en: "Scheme")).labelStyle(10); EGLink("colour.scheme.auto") }.frame(width: 110, alignment: .leading)   // [guide]
            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: Tokens.s2) {
                    LNativePopUp(title: label) { [p = $p, cat] in   // [aklight] native, built when it opens
                        let cur = p.wrappedValue.scheme
                        var i = [LMenu.item(L("ls.auto", en: "Auto: chosen from the music"), checked: cur == "auto" || cur.isEmpty) { p.wrappedValue.scheme = "auto" },
                                 LMenu.item(L("ls.off", en: "Off: classic palettes"), checked: cur == "off") { p.wrappedValue.scheme = "off" }]
                        if let cat {
                            i.append(LMenu.divider)
                            i += cat.schemes.map { s in
                                LMenu.item("\(LSchemeCatalog.name(s))  ·  \(LSchemeCatalog.kind(s.kind))", checked: cur == s.id) { p.wrappedValue.scheme = s.id }
                            }
                        }
                        return i
                    }
                    .fixedSize()
                    if let s = cat?.scheme(p.scheme) { LSchemeSwatches(scheme: s) }
                }
                Text(help).font(Typo.small).foregroundStyle(Tokens.faint).fixedSize(horizontal: false, vertical: true).frame(width: 360, alignment: .leading)
            }
            Spacer(minLength: 0)
        }
    }

    private var label: String {
        switch p.scheme {
        case "auto", "": return L("ls.autoS", en: "Auto")
        case "off": return L("ls.offS", en: "Off")
        default: return cat?.scheme(p.scheme).map(LSchemeCatalog.name) ?? p.scheme
        }
    }

    private var help: String {
        if p.scheme == "auto" || p.scheme.isEmpty {
            return p.palette != "auto"
                ? L("ls.h.pal", en: "Auto defers to the palette you picked above; set Palette to Auto to let the music choose.")
                : L("ls.h.auto", en: "Per track (and per drop) from energy, key and mood, picked together with the effects that suit it. The timeline says why.")
        }
        if p.scheme == "off" {
            return L("ls.h.off", en: "The style's classic palette families, as before schemes.")
        }
        guard let s = cat?.scheme(p.scheme) else { return "" }
        return LSchemeCatalog.summary(s)
    }
}

/// Live: switch the whole rig's palette to a scheme mid-show; effects, levels and timing stay.
struct LSchemeLive: View {
    var template = false   // [fixlight] toolbar sizing template: no polling
    private var m: LightModel { LightModel.shared }
    private let cat = LSchemeCatalog.shared
    @State private var active: String?

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        // [aklight] native menu, built when it opens (the label keeps its swatches)
        LMenuButton(items: {
            var r: [NSMenuItem] = []
            if active != nil { r += [LMenu.item(L("ls.live.off", en: "Back to the show's colours")) { set(nil) }, LMenu.divider] }
            for s in cat?.schemes ?? [] { r.append(LMenu.item(LSchemeCatalog.name(s) + (active == s.id ? "  ✓" : "")) { set(s.id) }) }
            return r
        }) {
            HStack(spacing: 4) {
                if let a = active, let s = cat?.scheme(a) {
                    LSchemeSwatches(scheme: s, size: 8)
                    Text(LSchemeCatalog.name(s)).lineLimit(1)
                } else {
                    Text(L("ls.live", en: "Scheme"))
                }
                Image(systemName: "chevron.down").font(.system(size: 9, weight: .semibold))   // the pop-up's indicator
            }
            // [aklight] as the SwiftUI Menu drew it: system font, the app's tint
            .font(.system(size: NSFont.systemFontSize))
            .foregroundStyle(Tokens.sign)
        }
        .fixedSize()
        .help(L("ls.live.help", en: "Switch every fixture to a colour scheme now: the show keeps its patterns, levels and strobes; only the colours change. Choose again to go back."))
        .opacity(m.isOn ? 1 : 0.4)
        .allowsHitTesting(m.isOn)
        .task(id: m.isOn) {
            guard m.isOn, !template else { active = nil; return }
            while !Task.isCancelled {
                if let st = try? m.liveLighting?.liveStatus() {
                    let on = st.overrides.contains { $0.id == "scheme" && !$0.releasing }
                    if !on, active != nil { active = nil }
                }
                try? await Task.sleep(for: .milliseconds(700))
            }
        }
    }

    private func set(_ id: String?) {
        guard let l = m.liveLighting else { return }
        if let id, id != active {
            _ = try? l.call("override.press", ["override": ["id": "scheme", "latched": true, "fade_in_ms": 400, "fade_out_ms": 400,
                                                             "kind": ["type": "scheme", "scheme": .string(id)]]])
            active = id
        } else {
            try? l.release(override: "scheme")
            active = nil
        }
    }
}

/// Timeline: the section's scheme (chips + name; tooltip = why it was chosen).
struct LSchemeTag: View {
    let span: LightShowDoc.SchemeSpan
    private let cat = LSchemeCatalog.shared
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        if let s = cat?.scheme(span.scheme) {
            HStack(spacing: 4) {
                LSchemeSwatches(scheme: s, size: 8)
                Text(LSchemeCatalog.name(s)).font(Typo.label(9)).foregroundStyle(Tokens.text).lineLimit(1)
            }
            .fixedSize()
            .help(span.why)
        }
    }

    /// The section's why without the leading "Scheme · …" part (shown by the tag instead).
    static func stripped(_ why: String) -> String {
        guard why.hasPrefix("Scheme · ") else { return why }
        let rest = why.dropFirst("Scheme · ".count)
        guard let r = rest.range(of: " · ") else { return String(rest) }
        return String(rest[r.upperBound...])
    }
}
