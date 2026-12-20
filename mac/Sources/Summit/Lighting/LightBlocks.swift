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

    static func name(_ b: Lighting.BlockInfo) -> String { L("light.block.name", en: b.name, ja: b.name_ja) }
    static func summary(_ b: Lighting.BlockInfo) -> String { L("light.block.sum", en: b.summary, ja: b.summary_ja) }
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
        case "biggest_drop": L("light.blk.c.biggest", en: "Biggest drop", ja: "最大のドロップ")
        case "first_drop": L("light.blk.c.first", en: "First drop", ja: "最初のドロップ")
        case "last_drop": L("light.blk.c.last", en: "Last drop", ja: "最後のドロップ")
        case "never": L("light.blk.c.never", en: "Never", ja: "なし")
        case "off": L("light.blk.c.off", en: "Off", ja: "オフ")
        case "suggest": L("light.blk.c.suggest", en: "Suggest", ja: "提案のみ")
        case "on": L("light.blk.c.on", en: "On", ja: "オン")
        case "auto": L("light.blk.c.auto", en: "Auto", ja: "自動")
        case "freeze": L("light.blk.c.freeze", en: "Freeze", ja: "静止")
        case "cut": L("light.blk.c.cut", en: "Black", ja: "暗転")
        case "single": L("light.blk.c.single", en: "One light", ja: "1 灯")
        case "alternate": L("light.blk.c.alt", en: "Every other build", ja: "ビルド 1 つおき")
        case "all": L("light.blk.c.all", en: "Every build", ja: "すべてのビルド")
        case "ends_in": L("light.blk.c.endsin", en: "Ends → centre", ja: "両端 → 中央")
        case "centre_out": L("light.blk.c.centreout", en: "Centre → ends", ja: "中央 → 両端")
        case "forward": L("light.blk.c.fwd", en: "Left → right", ja: "左 → 右")
        case "backward": L("light.blk.c.back", en: "Right → left", ja: "右 → 左")
        case "ping_pong": L("light.blk.c.pp", en: "Back and forth", ja: "往復")
        case "random": L("light.blk.c.random", en: "Random", ja: "ランダム")
        case "pitch": L("light.blk.c.pitch", en: "By pitch", ja: "音高")
        case "cycle": L("light.blk.c.cycle", en: "In turn", ja: "順番")
        default: c.replacingOccurrences(of: "_", with: " ").capitalized
        }
    }
}

// MARK: - Generate sheet

/// Block toggles and their parameters. Values not changed from the style's preset are not stored, so switching
/// style resets them and "Reset to …" works.
struct LightBlocksSection: View {
    @Binding var p: LightGenParams
    @State private var open = false
    private var cat: LightBlockCatalog { LightBlockCatalog.shared }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: Tokens.s2) {
                Button { open.toggle() } label: {
                    HStack(spacing: 4) {
                        Image(systemName: open ? "chevron.down" : "chevron.right").font(.system(size: 9, weight: .semibold))
                        Text(L("light.blk.title", en: "Building blocks", ja: "ビルディングブロック")).labelStyle(10)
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
                    Text(cat.error.map { L("light.blk.err", en: "Blocks unavailable: {e}", ja: "ブロックを読み込めません：{e}", ["e": $0]) }
                         ?? L("light.blk.loading", en: "Loading…", ja: "読み込み中…"))
                        .font(Typo.small).foregroundStyle(Tokens.faint)
                }
            }
        }
        .onAppear { cat.load() }
    }

    private var summary: String {
        guard let c = cat.catalog else { return "" }
        let on = c.blocks.filter { isOn($0.id) }.map { LightBlockCatalog.name($0) }
        return on.isEmpty ? L("light.blk.none", en: "none on", ja: "なし") : on.joined(separator: " · ")
    }

    private var restraintRow: some View {
        HStack(spacing: Tokens.s2) {
            Text(L("light.blk.restraint", en: "Restraint", ja: "抑制")).font(Typo.small).foregroundStyle(Tokens.muted)
                .frame(width: 110, alignment: .leading)
            Slider(value: $p.restraint, in: 0...1).controlSize(.small).tint(Tokens.sign).frame(width: 200)
            Text("\(Int((p.restraint * 100).rounded()))%").font(Typo.mono(10.5)).foregroundStyle(Tokens.muted).frame(width: 36, alignment: .trailing)
        }
        .help(L("light.blk.restraint.h", en: "How much the show holds back: drops keep most of their level, everything else dims. 0 = off.",
                ja: "ショーをどれだけ抑えるか：ドロップはほぼそのまま、それ以外を暗く。0＝オフ"))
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
                    Text(b.surfaces.contains("set") ? L("light.blk.set", en: "set clock", ja: "セットクロック") : L("light.blk.live", en: "+ live pad", ja: "＋ライブパッド"))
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
        let label = L("light.blk.p", en: s.label, ja: s.label_ja)
        HStack(spacing: Tokens.s2) {
            Text(label).font(Typo.small).foregroundStyle(Tokens.muted).lineLimit(1).frame(width: 150, alignment: .leading)
            switch s.kind {
            case "toggle":
                Toggle("", isOn: Binding(get: { if case .bool(let b) = value(id, s.key) { return b }; return false },
                                         set: { set(id, s.key, .bool($0)) }))
                    .toggleStyle(.checkbox).labelsHidden()
            case "choice":
                Picker("", selection: Binding(get: { if case .string(let v) = value(id, s.key) { return v }; return s.choices.first ?? "" },
                                              set: { set(id, s.key, .string($0)) })) {
                    ForEach(s.choices, id: \.self) { Text(LightBlockLook.choice($0)).tag($0) }
                }
                .labelsHidden().controlSize(.small).frame(width: 160)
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

/// House Lights, Freeze Frame and the Slow Accretion set clock, next to Build in the control bar. Polls the live
/// status twice a second only while shown and lighting is on.
struct LightBlockPads: View {
    /// [fixlight] Narrow toolbars: House / Freeze / set clock as icons (their live text still shows while active).
    var iconOnly = false
    /// [fixlight] The toolbar's sizing template: idle labels, no polling.
    var template = false
    private var m: LightModel { LightModel.shared }
    @State private var house: Lighting.OverrideStatus?
    @State private var frozen = false
    @State private var freezeMode: Lighting.FreezeFrameMode = .freeze
    @State private var clock: Lighting.AccretionStatus?
    @State private var hover: String?

    var body: some View {
        HStack(spacing: Tokens.s2) {
            pad("house", icon: "lamp.ceiling", on: house != nil,
                text: house.map { h in
                    h.beats_left.map { L("light.house.left", en: "House · drop in {n}", ja: "ハウス・あと{n}拍", ["n": $0.rounded(.up).trapFreeInt()]) }
                        ?? L("light.house.on", en: "House · until released", ja: "ハウス・解除まで")
                } ?? L("light.house", en: "House", ja: "ハウス")) { toggleHouse() }
                .help(L("light.house.help", en: "Flat warm room light. Releases itself at the leading deck's next drop (show sections), or when you click again.",
                        ja: "部屋を暖かく均一に照らします。リードデッキの次のドロップで自動解除（ショーのセクションから）、もう一度クリックでも解除。"))
            pad("freeze", icon: "pause.rectangle", on: frozen,
                text: frozen ? LightBlockLook.choice(freezeMode.rawValue) : L("light.ff", en: "Freeze", ja: "フリーズ")) { toggleFreeze() }
                .contextMenu {
                    ForEach(Lighting.FreezeFrameMode.allCases, id: \.self) { md in
                        Button(LightBlockLook.choice(md.rawValue) + (freezeMode == md ? "  ✓" : "")) { freezeMode = md }
                    }
                }
                .help(L("light.ff.help", en: "Freeze Frame: hold the look, cut to black or keep one light (right-click to choose). Click again to let go.",
                        ja: "フリーズフレーム：ルックを静止／暗転／1 灯だけ残す（右クリックで選択）。もう一度クリックで解除。"))
            clockMenu
            LSchemeLive(template: template)   // [schemes] live scheme switch (LightSchemes.swift)
        }
        .opacity(m.isOn ? 1 : 0.4)
        .allowsHitTesting(m.isOn)
        .task(id: m.isOn) {
            guard m.isOn, !template else { house = nil; frozen = false; clock = nil; return }
            while !Task.isCancelled {
                refresh()
                try? await Task.sleep(for: .milliseconds(500))
            }
        }
    }

    private func refresh() {
        guard let l = m.liveLighting else { return }
        if let st = try? l.liveStatus() {
            let h = st.overrides.first { $0.kind == "house" && !$0.releasing }
            if h?.beats_left != house?.beats_left || (h == nil) != (house == nil) { house = h }
            let f = st.overrides.contains { $0.kind == "freeze_frame" && !$0.releasing }
            if f != frozen { frozen = f }
        }
        let c = try? l.accretionStatus()
        if c != clock { clock = c }
    }

    private func toggleHouse() {
        guard let l = m.liveLighting else { return }
        if house != nil { try? l.release(override: "house") } else { try? l.pressHouse() }
        refresh()
    }

    private func toggleFreeze() {
        guard let l = m.liveLighting else { return }
        if frozen { try? l.release(override: "freeze_frame") } else { try? l.pressFreezeFrame(mode: freezeMode) }
        refresh()
    }

    private var clockMenu: some View {
        Menu {
            if clock?.armed == true {
                Button(L("light.acc.disarm", en: "Disarm (everything allowed)", ja: "解除（すべて許可）")) { try? m.liveLighting?.disarmAccretion(); refresh() }
                Button(L("light.acc.skip", en: "Skip ahead 10 minutes", ja: "10 分進める")) {
                    try? m.liveLighting?.armAccretion(offsetMin: (clock?.minutes ?? 0) + 10); refresh()
                }
            } else {
                Button(L("light.acc.arm", en: "Arm: start with washes only", ja: "開始：ウォッシュのみから")) { try? m.liveLighting?.armAccretion(); refresh() }
            }
            Divider()
            ForEach(schedule, id: \.self) { s in
                Text(L("light.acc.step", en: "{l} from {m} min", ja: "{m} 分から{l}", ["l": layerName(s.layer), "m": Int(s.at_min)]))
            }
        } label: {
            if iconOnly && clock?.armed != true {
                Image(systemName: "clock").font(Typo.small).foregroundStyle(Tokens.muted)
            } else {
                Text(clockText).font(Typo.small).monospacedDigit()
                    .foregroundStyle(clock?.armed == true ? LightBlockLook.color("accretion") : Tokens.muted)
            }
        }
        .menuStyle(.borderlessButton).fixedSize()
        .help(L("light.acc.help", en: "Slow Accretion: the night starts with washes only; pulses, movement, strobe and colour join at set times. Generated shows degrade to what's allowed so far.",
                ja: "スロー・アクリーション：夜はウォッシュだけで始まり、パルス・動き・ストロボ・色が決まった時刻に加わります。ショーは今許可されている要素だけで表示されます。"))
    }

    private var schedule: [Lighting.AccretionStep] {
        clock?.settings?.schedule ?? [.init(layer: "pulse", at_min: 20), .init(layer: "movement", at_min: 40),
                                      .init(layer: "strobe", at_min: 70), .init(layer: "colour", at_min: 90)]
    }

    private var clockText: String {
        guard let c = clock, c.armed else { return L("light.acc", en: "Set clock", ja: "セットクロック") }
        if c.waiting { return L("light.acc.waiting", en: "Set clock · waiting for play", ja: "セットクロック・再生待ち") }
        let next = c.next.map { n in c.next_in_min.map { " · " + L("light.acc.next", en: "{l} in {m}′", ja: "{m} 分後に{l}", ["l": layerName(n), "m": $0.rounded(.up).trapFreeInt()]) } ?? "" } ?? ""
        return L("light.acc.on", en: "Set clock {m}′", ja: "セットクロック {m} 分", ["m": Int(c.minutes)]) + next
    }

    private func layerName(_ l: String) -> String {
        switch l {
        case "wash": L("light.layer.wash", en: "washes", ja: "ウォッシュ")
        case "pulse": L("light.layer.pulse", en: "pulses", ja: "パルス")
        case "movement": L("light.layer.movement", en: "movement", ja: "動き")
        case "strobe": L("light.layer.strobe", en: "strobe", ja: "ストロボ")
        case "colour": L("light.layer.colour", en: "colour", ja: "色")
        case "accent": L("light.layer.accent", en: "accents", ja: "アクセント")
        default: l
        }
    }

    private func pad(_ id: String, icon: String, on: Bool, text: String, action: @escaping () -> Void) -> some View {
        let c = LightBlockLook.color(id)
        return Button(action: action) {
            HStack(spacing: 5) {
                Image(systemName: icon)
                if !iconOnly || on { Text(text).monospacedDigit() }
            }
            .font(Typo.label(10)).textCase(.uppercase).tracking(1.0).lineLimit(1)
            .padding(.horizontal, 8).frame(height: 22)
            .foregroundStyle(on || hover == id ? Tokens.hi : Tokens.tube)
            .background(RoundedRectangle(cornerRadius: Tokens.radius).fill(c.opacity(on ? 0.28 : 0)))
            .overlay(RoundedRectangle(cornerRadius: Tokens.radius).strokeBorder(on ? c : Tokens.tube.opacity(hover == id ? 0.6 : 0.32), lineWidth: 1))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hover = $0 ? id : (hover == id ? nil : hover) }
        .fixedSize()
    }
}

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
