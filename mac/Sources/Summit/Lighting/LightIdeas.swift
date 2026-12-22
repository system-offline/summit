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
    struct Variation: Decodable, Sendable, Equatable { var kind: String; var label: String }
    var id: String = ""
    var name: String
    var why: String
    var sections: [Variation] = []
    var contrast: String?

    @MainActor var title: String { L("light.motif.name", en: "Motif: {n}", ["n": L("light.motif.n", en: name)]) }
    @MainActor var explanation: String {
        let w = L("light.motif.why", en: why)
        guard let c = contrast else { return w }
        return w + "\n" + L("light.motif.contrast", en: c)
    }
    @MainActor func variation(_ i: Int) -> String? {
        guard sections.indices.contains(i) else { return nil }
        return L("light.motif.var", en: sections[i].label)
    }

    /// The first note, shown beside the motif, already names it (generated and saved shows alike).
    static func inNotes(_ m: LightMotif?, _ notes: [String]?) -> Bool {
        guard let m, let n = notes?.first else { return false }
        return n.hasPrefix("Motif: " + m.name)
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
        var id: String; var name: String; var why: String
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
    struct Idea: Decodable, Sendable, Identifiable { var id: String; var name: String; var signature: Bool; var opt_in: Bool }
    struct Rel: Decodable, Sendable { var a: String; var b: String; var rel: String; var why: String }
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

@MainActor private func ideaName(_ id: String, _ en: String) -> String { L("li.name", en: en) }

/// Generate sheet: Ideas (chips + "+") and Boldness.
struct LIdeasRow: View {
    @Binding var p: LightGenParams
    let ids: [String]
    @State private var report: LightIdeasReport?
    private let cat = LIdeaCatalog.shared

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        VStack(alignment: .leading, spacing: Tokens.s2) {
            HStack(alignment: .firstTextBaseline, spacing: Tokens.s3) {
                HStack(spacing: 4) { Text(L("li.title", en: "Ideas")).labelStyle(10); EGLink("settings.setting.ideas") }.frame(width: 110, alignment: .leading)   // [guide]
                // [lightfit] Both laid out, one shown: the row keeps the taller one's height when a block setting under
                // Advanced switches Ideas to manual mid-drag (the sheet used to shrink by a few points).
                ZStack(alignment: .topLeading) {
                    autoContent.opacity(p.ideas.isAuto ? 1 : 0).allowsHitTesting(p.ideas.isAuto).accessibilityHidden(!p.ideas.isAuto)
                    manualContent.opacity(p.ideas.isAuto ? 0 : 1).allowsHitTesting(!p.ideas.isAuto).accessibilityHidden(p.ideas.isAuto)
                }
                Spacer(minLength: 0)
            }
            // [lightfit] Always shown (dimmed while you pick the ideas by hand): a block setting under Advanced switches
            // Ideas to manual, and the row used to vanish mid-drag and resize the sheet.
            HStack(alignment: .firstTextBaseline, spacing: Tokens.s3) {
                Text(L("li.bold", en: "Boldness")).labelStyle(10).frame(width: 110, alignment: .leading)
                VStack(alignment: .leading, spacing: 1) {
                    HStack {
                        Slider(value: $p.ideas.boldness, in: 0...1).controlSize(.small).tint(Tokens.sign).frame(width: 240)
                        Text(boldWord).font(Typo.mono(10.5)).foregroundStyle(Tokens.muted).frame(width: 64, alignment: .trailing)
                    }
                    Text(p.ideas.isAuto
                         ? L("li.bold.h", en: "{n} signature ideas per track · subtle ones only at 0, the big gestures (Listening Dark, Zoetrope) towards 1",
                             ["n": 2 + Int((2 * p.ideas.boldness).rounded())])
                         : L("li.bold.manual", en: "Used when Auto chooses the ideas · you're picking them by hand now"))
                        .font(Typo.small).foregroundStyle(Tokens.faint).lineLimit(2, reservesSpace: true)
                }
            }
            .disabled(!p.ideas.isAuto)
            .opacity(p.ideas.isAuto ? 1 : 0.5)
        }
        .onAppear { if ids.count == 1 { report = LightIdeasReport.load(ids[0]) } }
    }

    private var boldWord: String {
        let b = p.ideas.boldness
        return b < 0.34 ? L("li.subtle", en: "subtle") : b < 0.67 ? L("li.mid", en: "balanced") : L("li.boldw", en: "bold")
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
            out.append(Chip(id: x.id, name: ideaName(x.id, x.name), why: L("li.why", en: x.why),
                            dropped: p.ideas.without.contains(x.id), added: false, foundation: !x.signature))
        }
        for id in p.ideas.with where !out.contains(where: { $0.id == id }) {
            let o = report?.offer.first { $0.id == id }
            let i = cat?.ideas.first { $0.id == id }
            out.append(Chip(id: id, name: ideaName(id, o?.name ?? i?.name ?? id),
                            why: o.map { L("li.why", en: $0.why) } ?? L("li.asked", en: "Asked for"),
                            dropped: false, added: true, foundation: !(i?.signature ?? true)))
        }
        return out
    }

    private var caption: String {
        if report == nil || ids.count != 1 {
            return ids.count == 1
                ? L("li.cap.new", en: "Auto picks ideas from this track's music when it generates; regenerate to see and change them here.")
                : L("li.cap.n", en: "Auto picks ideas per track from its music, different ones across the set. “+” adds one to every track.")
        }
        return L("li.cap", en: "What Auto picked last time: hover for why, click to drop, “+” to add one that works with these.")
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
        .help((c.dropped ? L("li.undrop", en: "Dropped: click to keep it")
                         : c.added ? "\(c.why)\n" + L("li.unadd", en: "Click to remove")
                                   : "\(c.why)\n" + L("li.drop", en: "Click to drop this idea")) + "\n" + EGStrings.about)
        // [guide] right-click: the idea's Effects Guide entry
        .contextMenu { Button(EGStrings.open1) { EGWindow.shared.open(entry: EGSource.shared?.entry(block: c.id)?.id) } }
    }

    /// "+": ideas that fit and conflict with nothing picked (from the show), else the catalog minus conflicts.
    private var addable: [(id: String, name: String, why: String)] {
        let taken = Set(chips.filter { !$0.dropped }.map(\.id))
        if let r = report, ids.count == 1 {
            return r.offer.filter { !taken.contains($0.id) }.map { ($0.id, ideaName($0.id, $0.name), L("li.why", en: $0.why)) }
        }
        guard let cat else { return [] }
        return cat.ideas.filter { i in !taken.contains(i.id) && !taken.contains { cat.conflicts($0, i.id) } }
            .map { ($0.id, ideaName($0.id, $0.name), "") }
    }

    private var addMenu: some View {
        // [aklight] native, built when it opens (the list is worked out then, not on every update)
        LNativePopUp(title: L("li.add", en: "Add an idea that works with these"), indicator: false,
                     help: L("li.add", en: "Add an idea that works with these"), symbol: "plus") { [p = $p, self] in
            let list = addable
            if list.isEmpty { return [LMenu.note(L("li.none", en: "Nothing else fits with these"))] }
            return list.map { x in
                let i = LMenu.item(x.name) { p.wrappedValue.ideas.with.append(x.id); p.wrappedValue.ideas.without.removeAll { $0 == x.id } }
                if !x.why.isEmpty { i.toolTip = x.why }
                return i
            }
        }
        .fixedSize()
    }

    // MARK: manual

    private var manualContent: some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(L("li.manual", en: "Manual: the blocks set under Advanced"))
                .font(Typo.small).foregroundStyle(Tokens.muted)
            Button(L("li.back", en: "Let Auto choose")) { p.ideas.mode = "auto" }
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
