import PerformEngine
import SummitKit
import SummitUI
import SwiftUI

// [ideas] Auto building blocks (perform/lighting/src/ideas/): the Generate sheet's "Ideas" row. Auto picks 2–4
// signature ideas per track from the music (plus foundations such as Leitmotif); the row shows them as plain chips
// with their why on hover. Click a chip to drop it, "+" to add a compatible one; Boldness scales the budget.
// Every per-block setting lives behind the sheet's Advanced disclosure (touching one there switches to Manual).

/// `GenParams.ideas` (ideas/mod.rs `IdeaParams`).
struct LightIdeas: Codable, Equatable, Sendable {
    var mode = "auto"
    var boldness: Double = 0.5
    var without: [String] = []
    var with: [String] = []
    var recent: [String] = []
    /// [schemes] Schemes the set's previous tracks used (the planner varies hue and warmth over a set).
    var recent_schemes: [String] = []
    /// [motif] Motifs ("pulse/centre_out") of the set's previous tracks (the set moves on).
    var recent_motifs: [String] = []
    var isAuto: Bool { mode == "auto" }

    init() {}
    /// Tolerant: fields added later take their defaults.
    init(from d: Decoder) throws {
        let c = try d.container(keyedBy: CodingKeys.self)
        mode = try c.decodeIfPresent(String.self, forKey: .mode) ?? "auto"
        boldness = try c.decodeIfPresent(Double.self, forKey: .boldness) ?? 0.5
        without = try c.decodeIfPresent([String].self, forKey: .without) ?? []
        with = try c.decodeIfPresent([String].self, forKey: .with) ?? []
        recent = try c.decodeIfPresent([String].self, forKey: .recent) ?? []
        recent_schemes = try c.decodeIfPresent([String].self, forKey: .recent_schemes) ?? []
        recent_motifs = try c.decodeIfPresent([String].self, forKey: .recent_motifs) ?? []
    }
}

/// [motif] `show.motif` (motif/mod.rs `MotifReport`): the track's one idea and each section's variation.
struct LightMotif: Decodable, Sendable, Equatable {
    struct Variation: Decodable, Sendable, Equatable { var kind: String; var label: String; var label_ja: String }
    var id: String = ""
    var name: String
    var name_ja: String
    var why: String
    var why_ja: String
    var sections: [Variation] = []
    var contrast: String?
    var contrast_ja: String?

    @MainActor var title: String { L("light.motif.name", en: "Motif: {n}", ja: "モチーフ：{n}", ["n": L("light.motif.n", en: name, ja: name_ja)]) }
    @MainActor var explanation: String {
        let w = L("light.motif.why", en: why, ja: why_ja)
        guard let c = contrast else { return w }
        return w + "\n" + L("light.motif.contrast", en: c, ja: contrast_ja ?? c)
    }
    @MainActor func variation(_ i: Int) -> String? {
        guard sections.indices.contains(i) else { return nil }
        return L("light.motif.var", en: sections[i].label, ja: sections[i].label_ja)
    }

    /// The section's why without the variation label (shown on its own, localised).
    static func stripped(_ why: String, _ m: LightMotif?, _ i: Int?) -> String {
        guard let m, let i, m.sections.indices.contains(i) else { return why }
        let l = m.sections[i].label
        return why.replacingOccurrences(of: "; " + l, with: "").replacingOccurrences(of: l + "; ", with: "").replacingOccurrences(of: l, with: "")
    }

    /// The motif id of a saved show (set memory for the next track).
    nonisolated static func id(_ track: String) -> String? {
        struct M: Decodable { var id: String? }
        struct Doc: Decodable { var motif: M? }
        guard let d = try? Data(contentsOf: LightModel.showsDir.appendingPathComponent("\(track).json")) else { return nil }
        return (try? JSONDecoder().decode(Doc.self, from: d))?.motif?.id
    }
}

/// `show.ideas` (ideas/mod.rs `IdeasReport`).
struct LightIdeasReport: Decodable, Sendable, Equatable {
    struct Pick: Decodable, Sendable, Equatable, Identifiable {
        var id: String; var name: String; var name_ja: String; var why: String; var why_ja: String
        var at: Double = 0; var signature: Bool = true; var forced: Bool? = nil
    }
    var boldness: Double = 0.5
    var budget: Int = 3
    var picked: [Pick] = []
    var offer: [Pick] = []
    var notes: [String] = []

    /// The scheme ids a saved show uses (set memory for the next track).
    nonisolated static func schemes(_ id: String) -> [String] {
        struct Span: Decodable { var scheme: String }
        struct Doc: Decodable { var schemes: [Span]? }
        guard let d = try? Data(contentsOf: LightModel.showsDir.appendingPathComponent("\(id).json")) else { return [] }
        return (try? JSONDecoder().decode(Doc.self, from: d))?.schemes?.map(\.scheme) ?? []
    }

    /// The `ideas` part of a saved show (nil: generated before ideas, or manual).
    nonisolated static func load(_ id: String) -> LightIdeasReport? {
        struct Doc: Decodable { var ideas: LightIdeasReport? }
        guard let d = try? Data(contentsOf: LightModel.showsDir.appendingPathComponent("\(id).json")) else { return nil }
        return (try? JSONDecoder().decode(Doc.self, from: d))?.ideas
    }
}

/// The engine's idea list (`ideas.catalog`), fetched once: names for "+" when there's no show yet.
struct LIdeaCatalog: Decodable, Sendable {
    struct Idea: Decodable, Sendable, Identifiable { var id: String; var name: String; var name_ja: String; var signature: Bool; var opt_in: Bool }
    struct Rel: Decodable, Sendable { var a: String; var b: String; var rel: String; var why: String; var why_ja: String }
    var ideas: [Idea]
    var compat: [Rel]

    @MainActor static var shared: LIdeaCatalog? = {
        // Perform's engine when it runs, else the generation worker (works with Perform and lighting off)
        if let e = PerformModel.shared.engine, let c = try? e.lighting.call("ideas.catalog", as: LIdeaCatalog.self) { return c }
        let m = LightModel.shared
        guard let w = try? m.acquireWorker() else { return nil }
        defer { m.releaseWorker() }
        return try? w.lighting.call("ideas.catalog", as: LIdeaCatalog.self)
    }()

    func conflicts(_ a: String, _ b: String) -> Bool {
        compat.contains { ($0.a == a && $0.b == b || $0.a == b && $0.b == a) && $0.rel == "conflict" }
    }
}

@MainActor private func ideaName(_ id: String, _ en: String, _ ja: String) -> String { L("li.name", en: en, ja: ja) }

/// Generate sheet: Ideas (chips + "+") and Boldness.
struct LIdeasRow: View {
    @Binding var p: LightGenParams
    let ids: [String]
    @State private var report: LightIdeasReport?
    private let cat = LIdeaCatalog.shared

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.s2) {
            HStack(alignment: .firstTextBaseline, spacing: Tokens.s3) {
                Text(L("li.title", en: "Ideas", ja: "アイデア")).labelStyle(10).frame(width: 110, alignment: .leading)
                if p.ideas.isAuto { autoContent } else { manualContent }
                Spacer(minLength: 0)
            }
            if p.ideas.isAuto {
                HStack(alignment: .firstTextBaseline, spacing: Tokens.s3) {
                    Text(L("li.bold", en: "Boldness", ja: "大胆さ")).labelStyle(10).frame(width: 110, alignment: .leading)
                    VStack(alignment: .leading, spacing: 1) {
                        HStack {
                            Slider(value: $p.ideas.boldness, in: 0...1).controlSize(.small).tint(Tokens.sign).frame(width: 240)
                            Text(boldWord).font(Typo.mono(10.5)).foregroundStyle(Tokens.muted).frame(width: 64, alignment: .trailing)
                        }
                        Text(L("li.bold.h", en: "{n} signature ideas per track · subtle ones only at 0, the big gestures (Listening Dark, Zoetrope) towards 1",
                               ja: "1 曲あたり {n} 個のシグネチャー・0 では控えめなものだけ、1 に近いほど大きな演出（聴くための暗闇、ゾートロープ）",
                               ["n": 2 + Int((2 * p.ideas.boldness).rounded())]))
                            .font(Typo.small).foregroundStyle(Tokens.faint).fixedSize(horizontal: false, vertical: true)
                    }
                }
            }
        }
        .onAppear { if ids.count == 1 { report = LightIdeasReport.load(ids[0]) } }
    }

    private var boldWord: String {
        let b = p.ideas.boldness
        return b < 0.34 ? L("li.subtle", en: "subtle", ja: "控えめ") : b < 0.67 ? L("li.mid", en: "balanced", ja: "標準") : L("li.boldw", en: "bold", ja: "大胆")
    }

    // MARK: auto

    @ViewBuilder private var autoContent: some View {
        VStack(alignment: .leading, spacing: 4) {
            Flow(spacing: 4) {
                ForEach(chips, id: \.id) { c in chip(c) }
                addMenu
            }
            Text(caption).font(Typo.small).foregroundStyle(Tokens.faint).fixedSize(horizontal: false, vertical: true)
        }
        .frame(maxWidth: 380, alignment: .leading)
    }

    private struct Chip { var id: String; var name: String; var why: String; var dropped: Bool; var added: Bool; var foundation: Bool }

    /// The last generation's picks (single track), plus ideas asked for with "+", minus dropped ones (struck through).
    private var chips: [Chip] {
        var out: [Chip] = []
        for x in report?.picked ?? [] {
            out.append(Chip(id: x.id, name: ideaName(x.id, x.name, x.name_ja), why: L("li.why", en: x.why, ja: x.why_ja),
                            dropped: p.ideas.without.contains(x.id), added: false, foundation: !x.signature))
        }
        for id in p.ideas.with where !out.contains(where: { $0.id == id }) {
            let o = report?.offer.first { $0.id == id }
            let i = cat?.ideas.first { $0.id == id }
            out.append(Chip(id: id, name: ideaName(id, o?.name ?? i?.name ?? id, o?.name_ja ?? i?.name_ja ?? id),
                            why: o.map { L("li.why", en: $0.why, ja: $0.why_ja) } ?? L("li.asked", en: "Asked for", ja: "指定"),
                            dropped: false, added: true, foundation: !(i?.signature ?? true)))
        }
        return out
    }

    private var caption: String {
        if report == nil || ids.count != 1 {
            return ids.count == 1
                ? L("li.cap.new", en: "Auto picks ideas from this track's music when it generates; regenerate to see and change them here.",
                    ja: "生成時に曲の音楽からアイデアを自動で選びます。再生成のときにここで確認・変更できます。")
                : L("li.cap.n", en: "Auto picks ideas per track from its music, different ones across the set. “+” adds one to every track.",
                    ja: "曲ごとに音楽からアイデアを自動で選び、セットの中で変化させます。「+」はすべての曲に追加します。")
        }
        return L("li.cap", en: "What Auto picked last time: hover for why, click to drop, “+” to add one that works with these.",
                 ja: "前回自動で選んだもの：ポイントで理由、クリックで外す、「+」で相性のよいものを追加。")
    }

    private func chip(_ c: Chip) -> some View {
        Button {
            if c.added { p.ideas.with.removeAll { $0 == c.id } }
            else if c.dropped { p.ideas.without.removeAll { $0 == c.id } }
            else { p.ideas.without.append(c.id) }
        } label: {
            HStack(spacing: 3) {
                if c.added { Image(systemName: "plus").font(.system(size: 8, weight: .semibold)) }
                Text(c.name).font(Typo.small).strikethrough(c.dropped)
            }
            .padding(.horizontal, 7).padding(.vertical, 2)
            .foregroundStyle(c.dropped ? Tokens.faint : c.foundation ? Tokens.muted : Tokens.hi)
            .overlay(Capsule().stroke(c.dropped ? Tokens.line : c.foundation ? Tokens.line : Tokens.muted.opacity(0.6), lineWidth: 0.5))
            .contentShape(Capsule())
        }
        .buttonStyle(.plain)
        .help(c.dropped ? L("li.undrop", en: "Dropped: click to keep it", ja: "外しました：クリックで戻す")
                        : c.added ? "\(c.why)\n" + L("li.unadd", en: "Click to remove", ja: "クリックで外す")
                                  : "\(c.why)\n" + L("li.drop", en: "Click to drop this idea", ja: "クリックでこのアイデアを外す"))
    }

    /// "+": ideas that fit and conflict with nothing picked (from the show), else the catalog minus conflicts.
    private var addable: [(id: String, name: String, why: String)] {
        let taken = Set(chips.filter { !$0.dropped }.map(\.id))
        if let r = report, ids.count == 1 {
            return r.offer.filter { !taken.contains($0.id) }.map { ($0.id, ideaName($0.id, $0.name, $0.name_ja), L("li.why", en: $0.why, ja: $0.why_ja)) }
        }
        guard let cat else { return [] }
        return cat.ideas.filter { i in !taken.contains(i.id) && !taken.contains { cat.conflicts($0, i.id) } }
            .map { ($0.id, ideaName($0.id, $0.name, $0.name_ja), "") }
    }

    private var addMenu: some View {
        Menu {
            let list = addable
            if list.isEmpty {
                Text(L("li.none", en: "Nothing else fits with these", ja: "これらと合うものは他にありません"))
            }
            ForEach(list, id: \.id) { x in
                Button(x.name) { p.ideas.with.append(x.id); p.ideas.without.removeAll { $0 == x.id } }
                    .help(x.why)
            }
        } label: {
            Image(systemName: "plus").font(.system(size: 9, weight: .semibold)).foregroundStyle(Tokens.muted)
                .padding(.horizontal, 7).padding(.vertical, 3)
                .overlay(Capsule().stroke(Tokens.line, lineWidth: 0.5))
        }
        .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
        .help(L("li.add", en: "Add an idea that works with these", ja: "これらと相性のよいアイデアを追加"))
    }

    // MARK: manual

    private var manualContent: some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(L("li.manual", en: "Manual: the blocks set under Advanced", ja: "手動：詳細設定のブロックを使用"))
                .font(Typo.small).foregroundStyle(Tokens.muted)
            Button(L("li.back", en: "Let Auto choose", ja: "自動に戻す")) { p.ideas.mode = "auto" }
                .buttonStyle(FlatButtonStyle(.ghost, compact: true)).fixedSize()
        }
    }
}

/// A minimal wrapping row (chips).
struct Flow: Layout {
    var spacing: CGFloat = 4
    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let w = proposal.width ?? 380
        var x: CGFloat = 0, y: CGFloat = 0, row: CGFloat = 0, maxX: CGFloat = 0
        for s in subviews {
            let z = s.sizeThatFits(.unspecified)
            if x > 0, x + z.width > w { x = 0; y += row + spacing; row = 0 }
            x += z.width + spacing; row = max(row, z.height); maxX = max(maxX, x)
        }
        return CGSize(width: min(w, maxX), height: y + row)
    }
    func placeSubviews(in b: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        var x = b.minX, y = b.minY, row: CGFloat = 0
        for s in subviews {
            let z = s.sizeThatFits(.unspecified)
            if x > b.minX, x + z.width > b.maxX { x = b.minX; y += row + spacing; row = 0 }
            s.place(at: CGPoint(x: x, y: y), proposal: ProposedViewSize(z))
            x += z.width + spacing; row = max(row, z.height)
        }
    }
}
