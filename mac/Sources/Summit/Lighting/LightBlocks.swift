import PerformEngine
import SummitKit
import SummitUI
import SwiftUI

// [blocks] Lighting building blocks 11–20 (perform/LIGHTING_BLOCKS.md) in the app:
//  - `LightBlocksSection`: the Generate sheet's block toggles + parameters, built from the engine's catalog
//  - `LightBlockPads`: House Lights (releases itself at the next drop), Freeze Frame, the Slow Accretion set clock
//  - `LightBlockLane`: the timeline's Blocks lane (spans with their reasons)

/// The engine's block catalog + each style's block defaults, fetched once (on the generation worker, so it works
/// with lighting off) and cached.
@MainActor @Observable
final class LightBlockCatalog {
    static let shared = LightBlockCatalog()
    private(set) var catalog: Lighting.BlockCatalog?
    private(set) var error: String?
    private var loading = false

    func load() {
        guard catalog == nil, !loading else { return }
        loading = true
        let m = LightModel.shared
        do {
            let w = try m.acquireWorker()
            defer { m.releaseWorker() }
            catalog = try w.lighting.blockCatalog()
        } catch {
            self.error = error.localizedDescription
        }
        loading = false
    }

    func info(_ id: String) -> Lighting.BlockInfo? { catalog?.blocks.first { $0.id == id } }

    /// A style's default for `blocks[id][key]`.
    func preset(_ style: String, _ id: String, _ key: String) -> LightJSON? { catalog?.presets[style]?.blocks[id]?[key] }

    static func name(_ b: Lighting.BlockInfo) -> String { L("light.block.name", en: b.name) }
    static func summary(_ b: Lighting.BlockInfo) -> String { L("light.block.sum", en: b.summary) }
}

@MainActor
enum LightBlockLook {
    /// One hue per block (lane + toggles), muted so the show's own colours stay the loudest thing.
    static func color(_ id: String) -> Color {
        switch id {
        case "earned_colour": Color(hex: 0xE8D9B0)
        case "slow_sheet": Color(hex: 0xF0B46A)
        case "unfurl": Color(hex: 0x9FD8B8)
        case "compression": Color(hex: 0x7CC8FF)
        case "zoetrope": Color(hex: 0xFFFFFF)
        case "house": Color(hex: 0xFFC37A)
        case "single_source": Color(hex: 0xFFAA55)
        case "note_lights": Color(hex: 0xC59BFF)
        case "accretion": Color(hex: 0x6E8BFF)
        case "freeze": Color(hex: 0xFF8FA3)
        default: LightSpatialNames.color(id) ?? LightMotionMoves.color(id) ?? LightAccentLook.laneColor(id) ?? Tokens.muted   // batch 2 / unknown ([spatial] [accents] their ideas)
        }
    }

    static func choice(_ c: String) -> String {
        switch c {
        case "biggest_drop": L("light.blk.c.biggest", en: "Biggest drop")
        case "first_drop": L("light.blk.c.first", en: "First drop")
        case "last_drop": L("light.blk.c.last", en: "Last drop")
        case "never": L("light.blk.c.never", en: "Never")
        case "off": L("light.blk.c.off", en: "Off")
        case "suggest": L("light.blk.c.suggest", en: "Suggest")
        case "on": L("light.blk.c.on", en: "On")
        case "auto": L("light.blk.c.auto", en: "Auto")
        case "freeze": L("light.blk.c.freeze", en: "Freeze")
        case "cut": L("light.blk.c.cut", en: "Black")
        case "single": L("light.blk.c.single", en: "One light")
        case "alternate": L("light.blk.c.alt", en: "Every other build")
        case "all": L("light.blk.c.all", en: "Every build")
        case "ends_in": L("light.blk.c.endsin", en: "Ends → centre")
        case "centre_out": L("light.blk.c.centreout", en: "Centre → ends")
        case "forward": L("light.blk.c.fwd", en: "Left → right")
        case "backward": L("light.blk.c.back", en: "Right → left")
        case "ping_pong": L("light.blk.c.pp", en: "Back and forth")
        case "random": L("light.blk.c.random", en: "Random")
        case "pitch": L("light.blk.c.pitch", en: "By pitch")
        case "cycle": L("light.blk.c.cycle", en: "In turn")
        default: c.replacingOccurrences(of: "_", with: " ").capitalized
        }
    }
}

// MARK: - Generate sheet

/// Block toggles and their parameters. Values not changed from the style's preset are not stored, so switching
/// style resets them and "Reset to …" works.
struct LightBlocksSection: View {
    @Binding var p: LightGenParams
    @AppStorage("light.blocks.open") private var open = false   // [lightfit] remembered, like Dramaturgy & perception
    private var cat: LightBlockCatalog { LightBlockCatalog.shared }

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: Tokens.s2) {
                Button { open.toggle() } label: {
                    HStack(spacing: 4) {
                        Image(systemName: open ? "chevron.down" : "chevron.right").font(.system(size: 9, weight: .semibold))
                        Text(L("light.blk.title", en: "Building blocks")).labelStyle(10)
                    }
                }
                .buttonStyle(.plain)
                Text(summary).font(Typo.small).foregroundStyle(Tokens.faint).lineLimit(1)
                Spacer(minLength: 0)
            }
            if open {
                restraintRow
                if let c = cat.catalog {
                    ScrollView {
                        VStack(alignment: .leading, spacing: 8) {
                            ForEach(c.blocks) { b in blockRow(b) }
                        }
                        .padding(.vertical, 2)
                    }
                    .frame(maxHeight: 260)
                } else {
                    Text(cat.error.map { L("light.blk.err", en: "Blocks unavailable: {e}", ["e": $0]) }
                         ?? L("light.blk.loading", en: "Loading…"))
                        .font(Typo.small).foregroundStyle(Tokens.faint)
                }
            }
        }
        .onAppear { cat.load() }
    }

    private var summary: String {
        guard let c = cat.catalog else { return "" }
        let on = c.blocks.filter { isOn($0.id) }.map { LightBlockCatalog.name($0) }
        return on.isEmpty ? L("light.blk.none", en: "none on") : on.joined(separator: " · ")
    }

    private var restraintRow: some View {
        HStack(spacing: Tokens.s2) {
            Text(L("light.blk.restraint", en: "Restraint")).font(Typo.small).foregroundStyle(Tokens.muted)
                .frame(width: 110, alignment: .leading)
            Slider(value: $p.restraint, in: 0...1).controlSize(.small).tint(Tokens.sign).frame(width: 200)
            Text("\(Int((p.restraint * 100).rounded()))%").font(Typo.mono(10.5)).foregroundStyle(Tokens.muted).frame(width: 36, alignment: .trailing)
        }
        .help(L("light.blk.restraint.h", en: "How much the show holds back: drops keep most of their level, everything else dims. 0 = off."))
    }

    // MARK: values

    private func value(_ id: String, _ key: String) -> LightJSON? { p.blocks[id]?[key] ?? cat.preset(p.style, id, key) }

    private func set(_ id: String, _ key: String, _ v: LightJSON) {
        var b = p.blocks[id] ?? [:]
        if cat.preset(p.style, id, key) == v { b[key] = nil } else { b[key] = v }
        p.blocks[id] = b.isEmpty ? nil : b
    }

    private func isOn(_ id: String) -> Bool {
        if id == "house" { if case .string(let s) = value(id, "mode") { return s != "off" } ; return false }
        if case .bool(let b) = value(id, "on") { return b }
        return false
    }

    private func num(_ id: String, _ key: String) -> Double { if case .number(let n) = value(id, key) { return n }; return 0 }

    // MARK: rows

    @ViewBuilder private func blockRow(_ b: Lighting.BlockInfo) -> some View {
        let on = isOn(b.id)
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 6) {
                if b.id == "house" {
                    // House has a mode instead of on/off (suggest = a note in the show; the live pad is always there)
                    Text("\(b.number)").font(Typo.mono(10)).foregroundStyle(Tokens.faint).frame(width: 18, alignment: .trailing)
                    Text(LightBlockCatalog.name(b)).font(Typo.small).foregroundStyle(on ? Tokens.hi : Tokens.text)
                } else {
                    Toggle(isOn: Binding(get: { on }, set: { set(b.id, "on", .bool($0)) })) {
                        HStack(spacing: 6) {
                            Text("\(b.number)").font(Typo.mono(10)).foregroundStyle(Tokens.faint)
                            Text(LightBlockCatalog.name(b)).font(Typo.small).foregroundStyle(on ? Tokens.hi : Tokens.text)
                        }
                    }
                    .toggleStyle(.checkbox)
                }
                Rectangle().fill(LightBlockLook.color(b.id).opacity(on ? 0.9 : 0.25)).frame(width: 10, height: 2)
                if b.surfaces.contains("live") || b.surfaces.contains("set") {
                    Text(b.surfaces.contains("set") ? L("light.blk.set", en: "set clock") : L("light.blk.live", en: "+ live pad"))
                        .font(Typo.label(8.5)).foregroundStyle(Tokens.faint)
                }
            }
            Text(LightBlockCatalog.summary(b)).font(Typo.small).foregroundStyle(Tokens.faint)
                .fixedSize(horizontal: false, vertical: true).padding(.leading, 22)
            if on || b.id == "house" {
                VStack(alignment: .leading, spacing: 3) {
                    ForEach(b.params.filter { $0.kind != "color" }, id: \.key) { s in param(b.id, s) }
                }
                .padding(.leading, 22)
            }
        }
        .help(LightBlockCatalog.summary(b))
    }

    @ViewBuilder private func param(_ id: String, _ s: Lighting.BlockParamSpec) -> some View {
        let label = L("light.blk.p", en: s.label)
        HStack(spacing: Tokens.s2) {
            Text(label).font(Typo.small).foregroundStyle(Tokens.muted).lineLimit(1).frame(width: 150, alignment: .leading)
            switch s.kind {
            case "toggle":
                Toggle("", isOn: Binding(get: { if case .bool(let b) = value(id, s.key) { return b }; return false },
                                         set: { set(id, s.key, .bool($0)) }))
                    .toggleStyle(.checkbox).labelsHidden()
            case "choice":
                let cur: String = { if case .string(let v) = value(id, s.key) { return v }; return s.choices.first ?? "" }()
                LNativePopUp(title: LightBlockLook.choice(cur), font: .systemFont(ofSize: NSFont.smallSystemFontSize), color: NSTokens.text, bordered: true, controlSize: .small) {   // [aklight] native
                    s.choices.map { c in LMenu.item(LightBlockLook.choice(c), checked: c == cur) { set(id, s.key, .string(c)) } }
                }
                .frame(width: 160, alignment: .leading)
            default:
                let lo = s.min ?? 0, hi = max(s.max ?? 1, lo + 0.001)
                Slider(value: Binding(get: { min(hi, max(lo, num(id, s.key))) },
                                      set: { set(id, s.key, .number(s.kind == "kelvin" ? ($0 / 100).rounded() * 100 : ($0 * 100).rounded() / 100)) }),
                       in: lo...hi)
                    .controlSize(.small).tint(Tokens.sign).frame(width: 140)
                Text(format(num(id, s.key), s)).font(Typo.mono(10)).foregroundStyle(Tokens.muted).frame(width: 52, alignment: .trailing)
            }
        }
    }

    private func format(_ v: Double, _ s: Lighting.BlockParamSpec) -> String {
        if s.kind == "kelvin" { return "\(Int(v)) K" }
        if (s.max ?? 1) <= 1 { return "\(Int((v * 100).rounded()))%" }
        return v.rounded() == v ? "\(Int(v))" : String(format: "%.2g", v)
    }
}

// MARK: - live pads

// [aklight2] House · Freeze · set clock · live scheme in the control bar: `LPadsBox` (LightControlBarView.swift).

// MARK: - timeline lane

struct LightBlockSpan: Decodable, Sendable {
    var start: Double
    var end: Double
    var block: String
    var why: String
}

@MainActor
enum LightBlockLane {
    /// Spans stacked in up to 3 rows where they overlap; labelled where wide enough.
    static func draw(_ ctx: GraphicsContext, spans: [LightBlockSpan], seconds: (Double) -> Double, y: CGFloat, h: CGFloat, w: CGFloat, dur: Double) {
        ctx.fill(Path(CGRect(x: 0, y: y, width: w, height: h)), with: .color(Color.black.opacity(0.35)))
        let rows = layout(spans)
        let n = CGFloat(max(1, (rows.max() ?? 0) + 1))
        let rh = h / n
        for (i, s) in spans.enumerated() {
            let x0 = CGFloat(seconds(s.start) / dur) * w, x1 = CGFloat(seconds(s.end) / dur) * w
            let ry = y + CGFloat(rows[i]) * rh
            let c = LightBlockLook.color(s.block)
            let rect = CGRect(x: x0, y: ry + 1, width: max(2, x1 - x0 - 1), height: max(2, rh - 2))
            ctx.fill(Path(rect), with: .color(c.opacity(0.22)))
            ctx.fill(Path(CGRect(x: rect.minX, y: rect.minY, width: rect.width, height: 1.5)), with: .color(c.opacity(0.9)))
            if rect.width > 46, rh >= 10 {
                let name = LightBlockCatalog.shared.info(s.block).map(LightBlockCatalog.name) ?? LightSpatialNames.name(s.block) ?? LightMotionMoves.name(s.block) ?? LightAccentLook.name(s.block) ?? s.block.replacingOccurrences(of: "_", with: " ")
                let t = ctx.resolve(Text(name).font(Typo.label(8.5)).foregroundColor(Tokens.hi))
                var cx = ctx
                cx.clip(to: Path(rect))
                cx.draw(t, at: CGPoint(x: rect.minX + 3, y: rect.midY), anchor: .leading)
            }
        }
    }

    /// Row per span: the first row whose last span ended before this one starts (max 3).
    static func layout(_ spans: [LightBlockSpan]) -> [Int] {
        var ends: [Double] = []
        return spans.map { s in
            if let r = ends.firstIndex(where: { $0 <= s.start + 1e-6 }) { ends[r] = s.end; return r }
            if ends.count < 3 { ends.append(s.end); return ends.count - 1 }
            let r = ends.indices.min { ends[$0] < ends[$1] }!
            ends[r] = max(ends[r], s.end)
            return r
        }
    }

    /// Spans overlapping [start, end) (show units).
    static func within(_ spans: [LightBlockSpan], _ start: Double, _ end: Double) -> [LightBlockSpan] {
        spans.filter { $0.start < end && $0.end > start }
    }
}
