import AppKit
import SummitKit
import SummitUI
import SwiftUI

// [tagui] The tag / BPM / group filter: a header button ("Tags ▾", with the number of active filters) that opens a
// popover (categories › tags with counts; click = include, again = exclude, again = off; Any / All; BPM range with
// ±4 / ±8 presets around a typed tempo or the playing deck, half / double time; Clear), and a row of removable
// chips for what's active. Used by the Library (every tab) and the Perform browser.

@MainActor enum TagFilterS {
    static var button: String { L("tf.button", en: "Tags") }
    static var help: String { L("tf.help", en: "Filter by tags and BPM: click a tag to include it, again to exclude it, again to clear.") }
    static var any: String { L("tf.any", en: "Any") }
    static var all: String { L("tf.all", en: "All") }
    static var clear: String { L("tf.clear", en: "Clear") }
    static var bpm: String { L("tf.bpm", en: "BPM") }
    static var halfDouble: String { L("tf.halfDouble", en: "Half / double time") }
    static var halfDoubleHelp: String { L("tf.halfDoubleHelp", en: "A 64 BPM track also matches 128 (and 128 matches 64).") }
    static var from: String { L("tf.from", en: "from") }
    static var to: String { L("tf.to", en: "to") }
    static var around: String { L("tf.around", en: "around") }
    static func not(_ t: String) -> String { L("tf.not", en: "not {t}", ["t": t]) }
    static func group(_ c: String, _ t: String) -> String { L("tf.groupChip", en: "{c}: {t}", ["c": c, "t": t]) }
    static var groupBy: String { L("tf.groupBy", en: "Group by") }
    static var matchHelp: String { L("tf.matchHelp", en: "Any: tracks with at least one of the included tags. All: tracks with every one.") }
    static var noTags: String { L("tf.noTags", en: "No tags yet. Right-click tracks › Add Tag, or select some and press ⌘T.") }
    static var filterTitle: String { L("tf.title", en: "Filter by tags") }
}

/// The header button + its popover.
struct TrackFilterButton: View {
    @Binding var filter: TrackFilter
    var compact = false
    /// The tempo the presets centre on when no BPM is typed (e.g. the deck you hear).
    var referenceBPM: Double? = nil
    @State private var open = false

    var body: some View {
        let n = filter.count
        Button { open.toggle() } label: {
            HStack(spacing: 5) {
                Image(systemName: "line.3.horizontal.decrease").font(.system(size: 10, weight: .semibold))
                if !compact { Text(TagFilterS.button).lineLimit(1).fixedSize() }
                if n > 0 { Text("\(n)").font(Typo.mono(10)).foregroundStyle(Tokens.tube) }
                Image(systemName: "chevron.down").font(.system(size: 7.5, weight: .bold)).opacity(0.7)
            }
        }
        .buttonStyle(FlatButtonStyle(.outline, active: n > 0, compact: true))
        .fixedSize()
        .tip(TagFilterS.help)
        .popover(isPresented: $open, arrowEdge: .bottom) {
            TrackFilterPopover(filter: $filter, referenceBPM: referenceBPM)
        }
    }
}

struct TrackFilterPopover: View {
    @Binding var filter: TrackFilter
    var referenceBPM: Double?
    @Environment(AppModel.self) private var app
    @State private var lo = ""
    @State private var hi = ""
    @State private var center = ""

    var body: some View {
        let s = app.tags
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: Tokens.s2) {
                Text(TagFilterS.filterTitle).labelStyle(10, color: Tokens.muted, tracking: 1.4)
                Spacer()
                Segmented(selection: $filter.mode, options: [(.any, TagFilterS.any), (.all, TagFilterS.all)], compact: true)
                    .fixedSize().tip(TagFilterS.matchHelp)
                FlatButton(TagFilterS.clear, kind: .ghost, compact: true) { filter = TrackFilter(mode: filter.mode) }
                    .disabled(!filter.isActive)
            }
            .padding(.horizontal, Tokens.s3).frame(height: 40)
            Hairline()
            bpmRow
            Hairline()
            ScrollView {
                VStack(alignment: .leading, spacing: Tokens.s3) {
                    if s.tags.isEmpty { Text(TagFilterS.noTags).font(Typo.small).foregroundStyle(Tokens.muted) }
                    ForEach(s.categories) { c in
                        let ts = s.tags(in: c.id)
                        if !ts.isEmpty {
                            VStack(alignment: .leading, spacing: 4) {
                                Text(c.name).labelStyle(9.5, color: Tokens.faint, tracking: 1.4)
                                FlowLayout(spacing: 4) {
                                    ForEach(ts) { t in tagToggle(t, s) }
                                }
                            }
                        }
                    }
                }
                .padding(Tokens.s3)
            }
            .frame(maxHeight: 420)
        }
        .frame(width: 440)
        .onAppear { syncFields() }
        .uiAnchor("tagfilter.popover")
    }

    private func tagToggle(_ t: TagInfo, _ s: TagStore) -> some View {
        let inc = filter.include.contains(t.id), exc = filter.exclude.contains(t.id)
        let n = s.count(of: t.id)
        return Button {
            if inc { filter.include.remove(t.id); filter.exclude.insert(t.id) }
            else if exc { filter.exclude.remove(t.id) }
            else { filter.include.insert(t.id) }
        } label: {
            HStack(spacing: 4) {
                if inc { Image(systemName: "checkmark").font(.system(size: 8, weight: .bold)) }
                if exc { Image(systemName: "minus.circle").font(.system(size: 9, weight: .semibold)) }
                Text(t.name).lineLimit(1)
                Text(n.formatted()).font(Typo.mono(9.5)).foregroundStyle(Tokens.faint)
            }
            .font(Typo.body(11.5))
            .foregroundStyle(inc ? Tokens.hi : exc ? Tokens.danger : Tokens.muted)
            .padding(.horizontal, 6).frame(height: 22)
            .background(inc ? Tokens.selection : exc ? Tokens.danger.opacity(0.12) : Tokens.hover)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .tip(inc ? TagFilterS.not(t.name) : exc ? TagFilterS.clear : t.name)
    }

    private var bpmRow: some View {
        HStack(spacing: Tokens.s2) {
            Text(TagFilterS.bpm).labelStyle(9.5, color: Tokens.faint, tracking: 1.4)
            Text(TagFilterS.from).font(Typo.small).foregroundStyle(Tokens.faint)
            bpmField($lo).uiAnchor("tagfilter.bpm.lo")
            Text(TagFilterS.to).font(Typo.small).foregroundStyle(Tokens.faint)
            bpmField($hi)
            Text(TagFilterS.around).font(Typo.small).foregroundStyle(Tokens.faint)
            bpmField($center, placeholder: referenceBPM.map { String(format: "%.0f", $0) } ?? "128")
            FlatButton("±4", compact: true) { preset(4) }
            FlatButton("±8", compact: true) { preset(8) }
            Toggle(isOn: Binding(get: { filter.bpm?.halfDouble ?? halfDoubleDefault },
                                 set: { v in halfDoubleDefault = v; if var b = filter.bpm { b.halfDouble = v; filter.bpm = b } })) {
                Text("½×2").font(Typo.mono(10.5))
            }
            .toggleStyle(.checkbox).tip(TagFilterS.halfDouble + ": " + TagFilterS.halfDoubleHelp)
            Spacer(minLength: 0)
        }
        .padding(.horizontal, Tokens.s3).frame(height: 40)
    }

    @AppStorage("tagfilter.halfDouble") private var halfDoubleDefault = false

    private func bpmField(_ b: Binding<String>, placeholder: String = "") -> some View {
        TextField(placeholder, text: b)
            .textFieldStyle(.plain).font(Typo.mono(11.5)).multilineTextAlignment(.trailing)
            .frame(width: 40, height: 22)
            .padding(.horizontal, 4)
            .background(Tokens.hover)
            .onSubmit(applyRange)
            .onChange(of: b.wrappedValue) { applyRange() }
    }

    private func syncFields() {
        if let b = filter.bpm {
            lo = String(format: "%g", b.min); hi = String(format: "%g", b.max)
        }
    }

    private func applyRange() {
        let a = Double(lo.trimmingCharacters(in: .whitespaces)), b = Double(hi.trimmingCharacters(in: .whitespaces))
        switch (a, b) {
        case let (a?, b?) where a > 0 && b > 0: filter.bpm = BPMRange(min: a, max: b, halfDouble: halfDoubleDefault)
        case let (a?, nil) where a > 0: filter.bpm = BPMRange(min: a, max: 999, halfDouble: halfDoubleDefault)
        case let (nil, b?) where b > 0: filter.bpm = BPMRange(min: 1, max: b, halfDouble: halfDoubleDefault)
        default: if lo.isEmpty && hi.isEmpty { filter.bpm = nil }
        }
    }

    private func preset(_ spread: Double) {
        let c = Double(center) ?? referenceBPM ?? 128
        let r = BPMRange.around(c, spread, halfDouble: halfDoubleDefault)
        filter.bpm = r
        lo = String(format: "%g", r.min); hi = String(format: "%g", r.max)
    }
}

/// Active filters as removable chips (+ Clear). Nothing when no filter is on.
struct TrackFilterChips: View {
    @Binding var filter: TrackFilter
    @Environment(AppModel.self) private var app

    var body: some View {
        if filter.isActive {
            let s = app.tags
            HStack(spacing: Tokens.s2) {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 6) {
                        ForEach(Array(filter.include).sorted(), id: \.self) { id in
                            chip(s.tag(id)?.name ?? "?", color: Tokens.text) { filter.include.remove(id) }
                        }
                        if filter.include.count > 1 {
                            Text(filter.mode == .all ? TagFilterS.all : TagFilterS.any).font(Typo.label(9)).foregroundStyle(Tokens.faint)
                        }
                        ForEach(Array(filter.exclude).sorted(), id: \.self) { id in
                            chip(TagFilterS.not(s.tag(id)?.name ?? "?"), color: Tokens.danger) { filter.exclude.remove(id) }
                        }
                        if let b = filter.bpm { chip(b.label, color: Tokens.tube) { filter.bpm = nil } }
                        if let g = filter.group {
                            chip(TagFilterS.group(filter.groupCategory.flatMap { s.category($0)?.name } ?? "", g), color: Tokens.cyan) { filter.group = nil }
                        }
                    }
                }
                Spacer(minLength: 0)
                FlatButton(TagFilterS.clear, kind: .ghost, compact: true) { filter = TrackFilter(mode: filter.mode) }
                    .uiAnchor("tagfilter.clear")
            }
            .padding(.horizontal, Tokens.s4).frame(height: 30)
            .uiAnchor("tagfilter.chips")
        }
    }

    private func chip(_ text: String, color: Color, remove: @escaping () -> Void) -> some View {
        Button(action: remove) {
            HStack(spacing: 4) {
                Text(text).lineLimit(1).fixedSize()
                Image(systemName: "xmark").font(.system(size: 7.5, weight: .bold)).opacity(0.7)
            }
            .font(Typo.body(11)).foregroundStyle(color)
            .padding(.horizontal, 6).frame(height: 20)
            .background(Tokens.hover)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }
}

/// Wraps its children onto as many lines as they need.
struct FlowLayout: Layout {
    var spacing: CGFloat = 4
    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let w = proposal.width ?? 400
        var x: CGFloat = 0, y: CGFloat = 0, line: CGFloat = 0, maxX: CGFloat = 0
        for s in subviews {
            let z = s.sizeThatFits(.unspecified)
            if x > 0 && x + z.width > w { x = 0; y += line + spacing; line = 0 }
            x += z.width + spacing; line = max(line, z.height); maxX = max(maxX, x)
        }
        return CGSize(width: min(w, maxX), height: y + line)
    }
    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        var x = bounds.minX, y = bounds.minY, line: CGFloat = 0
        for s in subviews {
            let z = s.sizeThatFits(.unspecified)
            if x > bounds.minX && x + z.width > bounds.maxX { x = bounds.minX; y += line + spacing; line = 0 }
            s.place(at: CGPoint(x: x, y: y), proposal: ProposedViewSize(z))
            x += z.width + spacing; line = max(line, z.height)
        }
    }
}

/// The Grouped view's groups: the tracks' tags in one category ("Driving (312)", "Driving + Tight (40)", "— (900)").
/// Click one to show only it; the menu on the left picks the category.
struct TagGroupStrip: View {
    let tracks: [Track]
    @Binding var filter: TrackFilter
    @Environment(AppModel.self) private var app

    var body: some View {
        let s = app.tags
        let b = BrowseModel.shared
        let cat = b.groupCat(s)
        HStack(spacing: Tokens.s2) {
            Menu {
                ForEach(s.categories) { c in
                    Button(c.name) { b.groupCategory = c.id }
                }
            } label: {
                Text(TagFilterS.groupBy + ": " + (cat.flatMap { s.category($0)?.name } ?? "—")).font(Typo.body(11))
            }
            .menuStyle(.borderlessButton).fixedSize()
            .uiAnchor("lib.groupBy")
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 6) {
                    if let cat {
                        ForEach(s.groups(tracks, in: cat).prefix(60), id: \.group) { g in
                            let on = filter.group == g.group.key && filter.groupCategory == cat
                            Button { filter.groupCategory = cat; filter.group = on ? nil : g.group.key } label: {
                                HStack(spacing: 4) {
                                    Text(g.group.label).lineLimit(1).fixedSize()
                                    Text("\(g.count)").font(Typo.mono(9.5)).foregroundStyle(Tokens.faint)
                                }
                                .font(Typo.body(11)).foregroundStyle(on ? Tokens.hi : Tokens.muted)
                                .padding(.horizontal, 6).frame(height: 22)
                                .background(on ? Tokens.selection : Tokens.hover)
                                .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                        }
                    }
                }
            }
        }
        .padding(.horizontal, Tokens.s4)
        .frame(height: 32)
        .uiAnchor("lib.groups")
    }
}
