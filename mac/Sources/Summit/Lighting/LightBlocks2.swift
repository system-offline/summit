import PerformEngine
import SummitKit
import SummitUI
import SwiftUI

// [blocks2] Building blocks, batch 2 (perform/LIGHTING_BLOCKS_2.md, perform/lighting/src/blocks2/):
// the Generate sheet's block toggles + parameters (`LB2GenerateSection`) and the Perception test
// (`LB2PerceptionTest`: blocks 19–20 run as a timed cue stack, so the room can judge them).

/// The engine's batch-2 catalog (`blocks2.catalog`), fetched once.
struct LB2Catalog: Decodable, Sendable {
    struct Param: Decodable, Sendable, Hashable {
        var key: String; var label: String; var label_ja: String; var kind: String
        var min: Double?; var max: Double?
    }
    struct Block: Decodable, Sendable, Identifiable {
        var id: String; var number: Int; var name: String; var name_ja: String
        var summary: String; var summary_ja: String; var params: [Param]
    }
    struct Preset: Decodable, Sendable { var emotion: Double; var blocks2: [String: [String: LightJSON]] }
    var blocks: [Block]
    var presets: [String: Preset]
    var suggested: [String: [String]]

    @MainActor static var shared: LB2Catalog? = {
        // Perform's engine when it runs, else the generation worker (works with Perform and lighting off)
        if let e = PerformModel.shared.engine, let c = try? e.lighting.call("blocks2.catalog", as: LB2Catalog.self) { return c }
        let m = LightModel.shared
        guard let w = try? m.acquireWorker() else { return nil }
        defer { m.releaseWorker() }
        return try? w.lighting.call("blocks2.catalog", as: LB2Catalog.self)
    }()
}

@MainActor private func lb2Ja() -> Bool { L("x", en: "en", ja: "ja") == "ja" }

private extension LightJSON {
    var double: Double? { if case .number(let n) = self { return n }; if case .bool(let b) = self { return b ? 1 : 0 }; return nil }
    var bool: Bool? { if case .bool(let b) = self { return b }; return nil }
}

/// Batch-2 blocks in the Generate sheet: Emotion knob, a checkbox per block (with its "what it does"),
/// parameters of the block whose caret is open, and "Use suggested" for the style.
struct LB2GenerateSection: View {
    @Binding var p: LightGenParams
    @AppStorage("light.blocks2.open") private var open = false
    @State private var expanded: String?
    private let cat = LB2Catalog.shared

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: Tokens.s2) {
                Button { open.toggle() } label: {
                    HStack(spacing: 4) {
                        Image(systemName: open ? "chevron.down" : "chevron.right").font(.system(size: 9, weight: .semibold))
                        Text(L("lb2.title", en: "Dramaturgy & perception", ja: "ドラマトゥルギーと知覚")).labelStyle(10)
                    }
                }
                .buttonStyle(.plain)
                Text(summaryLine).font(Typo.small).foregroundStyle(Tokens.faint).lineLimit(1)
                Spacer(minLength: 0)
                if open, let cat, let sug = cat.suggested[p.style], !sug.isEmpty {
                    Button(L("lb2.suggested", en: "Use suggested", ja: "おすすめを使う")) { useSuggested(sug) }
                        .buttonStyle(FlatButtonStyle(.ghost, compact: true)).fixedSize()
                        .help(sug.compactMap { id in cat.blocks.first { $0.id == id }.map(name) }.joined(separator: " · "))
                }
            }
            if open {
                if let cat { content(cat) } else {
                    Text(L("lb2.noEngine", en: "The lighting engine isn't loaded.", ja: "照明エンジンが読み込まれていません。"))
                        .font(Typo.small).foregroundStyle(Tokens.muted)
                }
            }
        }
    }

    private var summaryLine: String {
        guard let cat else { return "" }
        let on = cat.blocks.filter { isOn($0.id) }.map(name)
        return on.isEmpty ? L("lb2.none", en: "none on", ja: "オフ") : on.joined(separator: " · ")
    }

    @ViewBuilder private func content(_ cat: LB2Catalog) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: Tokens.s3) {
            Text(L("lb2.emotion", en: "Emotion", ja: "感情")).labelStyle(10).frame(width: 110, alignment: .leading)
            VStack(alignment: .leading, spacing: 1) {
                HStack {
                    Slider(value: $p.emotion, in: 0...1).controlSize(.small).tint(Tokens.sign).frame(width: 240)
                    Text("\(Int((p.emotion * 100).rounded()))%").font(Typo.mono(10.5)).foregroundStyle(Tokens.muted).frame(width: 44, alignment: .trailing)
                }
                Text(L("lb2.emotion.h", en: "Minor keys cool and grey the colours, major keys warm and enrich them (12)",
                       ja: "短調は色を冷たく淡く、長調は暖かく豊かに（12）"))
                    .font(Typo.small).foregroundStyle(Tokens.faint)
            }
        }
        LazyVGrid(columns: [GridItem(.flexible(), alignment: .leading), GridItem(.flexible(), alignment: .leading)], alignment: .leading, spacing: 4) {
            ForEach(cat.blocks.filter { $0.id != "emotional_temperature" }) { b in
                HStack(spacing: 4) {
                    Toggle(isOn: Binding(get: { isOn(b.id) }, set: { set(b.id, "on", .bool($0)) })) {
                        Text("\(b.number) \(name(b))").font(Typo.small).lineLimit(1)
                    }
                    .toggleStyle(.checkbox)
                    .help(lb2Ja() ? b.summary_ja : b.summary)
                    if !b.params.isEmpty {
                        Button { expanded = expanded == b.id ? nil : b.id } label: {
                            Image(systemName: expanded == b.id ? "slider.horizontal.below.square.filled.and.square" : "slider.horizontal.3")
                                .font(.system(size: 10)).foregroundStyle(expanded == b.id ? Tokens.sign : Tokens.faint)
                        }
                        .buttonStyle(.plain)
                        .help(L("lb2.params", en: "Parameters", ja: "パラメータ"))
                    }
                }
            }
        }
        if let id = expanded, let b = cat.blocks.first(where: { $0.id == id }) {
            VStack(alignment: .leading, spacing: 3) {
                Text(lb2Ja() ? b.summary_ja : b.summary).font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
                ForEach(b.params, id: \.self) { prm in paramRow(b.id, prm) }
            }
            .padding(.leading, 14)
            .overlay(alignment: .leading) { Rectangle().fill(Tokens.line).frame(width: 1) }
        }
        if p.style != "restraint" {
            Text(L("lb2.optin", en: "19 Contrast and 20 Afterimage stay off unless you tick them: try them first with the Perception test.",
                   ja: "19 対比と 20 残像はチェックしない限りオフ。まず知覚テストで確かめてください。"))
                .font(Typo.small).foregroundStyle(Tokens.faint).fixedSize(horizontal: false, vertical: true)
        }
    }

    @ViewBuilder private func paramRow(_ id: String, _ prm: LB2Catalog.Param) -> some View {
        let label = lb2Ja() ? prm.label_ja : prm.label
        if prm.kind == "toggle" {
            Toggle(label, isOn: Binding(get: { value(id, prm.key)?.bool ?? false }, set: { set(id, prm.key, .bool($0)) }))
                .toggleStyle(.checkbox).font(Typo.small)
        } else {
            let lo = prm.min ?? 0, hi = max(lo + 0.001, prm.max ?? 1)
            let v = Binding(get: { value(id, prm.key)?.double ?? lo },
                            set: { set(id, prm.key, .number(prm.kind == "kelvin" || hi > 4 ? $0.rounded() : ($0 * 1000).rounded() / 1000)) })
            HStack(spacing: Tokens.s2) {
                Text(label).font(Typo.small).foregroundStyle(Tokens.text).frame(width: 150, alignment: .leading).lineLimit(1)
                Slider(value: v, in: lo...hi).controlSize(.mini).tint(Tokens.sign).frame(width: 170)
                Text(fmt(v.wrappedValue, hi)).font(Typo.mono(10)).foregroundStyle(Tokens.muted).frame(width: 48, alignment: .trailing)
            }
        }
    }

    private func fmt(_ v: Double, _ hi: Double) -> String {
        hi > 4 ? String(Int(v.rounded())) : (hi <= 1 ? "\(Int((v * 100).rounded()))%" : String(format: "%.2g", v))
    }

    private func name(_ b: LB2Catalog.Block) -> String { lb2Ja() ? b.name_ja : b.name }

    // Values: the user's change, else the style preset's (what the engine will merge).
    private func preset(_ id: String, _ key: String) -> LightJSON? { cat?.presets[p.style]?.blocks2[id]?[key] }
    private func value(_ id: String, _ key: String) -> LightJSON? { p.blocks2[id]?[key] ?? preset(id, key) }
    private func isOn(_ id: String) -> Bool {
        id == "emotional_temperature" ? p.emotion > 0.001 : (value(id, "on")?.bool ?? false)
    }

    private func set(_ id: String, _ key: String, _ v: LightJSON) {
        var b = p.blocks2[id] ?? [:]
        if preset(id, key) == v { b[key] = nil } else { b[key] = v }
        p.blocks2[id] = b.isEmpty ? nil : b
    }

    private func useSuggested(_ ids: [String]) {
        guard let cat else { return }
        for b in cat.blocks where b.id != "emotional_temperature" { set(b.id, "on", .bool(ids.contains(b.id))) }
        if ids.contains("emotional_temperature"), p.emotion < 0.3 { p.emotion = cat.presets["restraint"]?.emotion ?? 0.5 }
    }
}

/// Perception test (blocks 19 Simultaneous Contrast and 20 Afterimage, plus the bar-white match and
/// low-level smoothness): runs a built-in timed cue stack on the rig and says what to look for.
struct LB2PerceptionTest: View {
    @State private var running: String?
    @State private var started = Date()
    @State private var duration: Double = 1
    @State private var error: String?
    /// [fixlight] Folded by default (a test tool, not part of playing): one line under the shows list, so the list
    /// keeps its room (QA lighting.md 6). Remembered.
    @AppStorage("light.perception.open") private var open = false
    private var m: LightModel { LightModel.shared }

    private static let tests: [(String, String, String)] = [
        ("afterimage", "Afterimage", "残像"), ("contrast", "Contrast", "対比"), ("white", "White match", "白の一致"), ("all", "All", "すべて"),
    ]

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: Tokens.s2) {
                Button { open.toggle() } label: {
                    HStack(spacing: 4) {
                        Image(systemName: "chevron.right").font(.system(size: 9, weight: .semibold))
                            .rotationEffect(.degrees(open || running != nil ? 90 : 0)).foregroundStyle(Tokens.muted)
                        Text(L("lb2.pt.title", en: "Perception test", ja: "知覚テスト")).labelStyle(10.5, color: Tokens.text)
                    }
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .help(open ? L("lb2.pt.fold", en: "Hide the perception test", ja: "知覚テストを隠す")
                           : L("lb2.pt.unfold", en: "Show the perception test (blocks 19–20 on the rig)", ja: "知覚テストを表示（リグでブロック 19–20）"))
                .uiAnchor("light.perception.header")
                Spacer(minLength: 0)
                if running != nil {
                    Button(L("lb2.pt.stop", en: "Stop", ja: "停止")) { stop() }.buttonStyle(FlatButtonStyle(.outline, compact: true)).fixedSize()
                }
            }
            if open || running != nil {
            HStack(spacing: 2) {
                ForEach(Self.tests, id: \.0) { t in
                    Button(lb2Ja() ? t.2 : t.1) { start(t.0) }
                        .buttonStyle(FlatButtonStyle(running == t.0 ? .primary : .ghost, compact: true)).fixedSize()
                        .disabled(!m.isOn)
                }
            }
            if let running {
                TimelineView(.periodic(from: .now, by: 0.5)) { _ in
                    let st = m.liveLighting.flatMap { try? $0.liveStatus() }?.stack
                    let el = Date().timeIntervalSince(started)
                    VStack(alignment: .leading, spacing: 3) {
                        ProgressView(value: min(1, el / duration)).controlSize(.small).tint(Tokens.sign)
                        HStack(spacing: Tokens.s2) {
                            Text(st?.current.isEmpty == false ? st!.current : running).font(Typo.body(11.5, .medium)).foregroundStyle(Tokens.hi).lineLimit(1)
                            if let f = st?.follow_in_s { Text(String(format: "%.0f s", f)).font(Typo.mono(10)).foregroundStyle(Tokens.muted) }
                            Spacer(minLength: 0)
                            if let n = st?.next, !n.isEmpty {
                                Text(L("lb2.pt.next", en: "next: {n}", ja: "次：{n}", ["n": n])).font(Typo.small).foregroundStyle(Tokens.faint).lineLimit(1)
                            }
                        }
                    }
                }
            } else {
                Text(m.isOn
                     ? L("lb2.pt.hint", en: "Plays on the rig: stare at a colour, then judge the white; grey bars beside coloured wedges. Takes over from the show until Stop.",
                         ja: "リグで再生：色を見つめてから白を判断、色付きウェッジ横のグレーのバー。停止するまでショーより優先。")
                     : L("lb2.pt.off", en: "Turn lighting on to run the perception test.", ja: "知覚テストには照明をオンにしてください。"))
                    .font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
            }
            }
            if let error { Text(error).font(Typo.small).foregroundStyle(Tokens.danger) }
        }
    }

    private func start(_ test: String) {
        guard let l = m.liveLighting else { return }
        do {
            let r = try l.call("perception.start", ["test": .string(test)])
            duration = max(1, (r["duration_ms"].flatMap { if case .number(let n) = $0 { n } else { nil } } ?? 60_000) / 1000)
            started = Date(); running = test; error = nil
        } catch { self.error = error.localizedDescription }
    }

    private func stop() {
        try? m.liveLighting?.releaseCueStack(fadeMs: 1500)
        running = nil
    }
}
