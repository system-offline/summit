import SummitKit
import SummitUI
import SwiftUI

/// Every track's light-show state: imported SoundSwitch script / generated / script available in SoundSwitch / none.
/// Bulk "Import from SoundSwitch", "Generate…" for the selection, inline progress per track.
struct LightShowsPanel: View {
    var narrow: Bool
    /// [aklight] The whole panel (SwiftUI composition) or one part of it (the AppKit panel places the table itself).
    var part: LightShowsPart = .whole
    /// [r33] The top's parts come in one per frame; nil: all there.
    var stage: LightPanelStage?
    private func at(_ k: Int) -> Bool { (stage?.n ?? .max) >= k }
    @Environment(AppModel.self) private var app
    @Environment(LibraryStore.self) private var library
    @AppStorage("light.filter") private var filter = LightShowFilter.withLights
    @Bindable private var list = LightShowsListState.shared
    @State private var tagFilter = TrackFilter()
    private var query: String { list.query }
    private var m: LightModel { LightModel.shared }

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        switch part {
        case .whole: whole
        case .top(let c): top.onChange(of: feedKey, initial: true) { feed(c) }
        case .empty:
            if list.sorting { Color.clear } else if list.isEmpty { empty } else { Color.clear }
        case .bottom: bottom
        }
    }

    /// [aklight] What the table shows changed: give it the rows (and say whether the list is empty / sorting).
    private var feedKey: Int {
        var h = Hasher()
        h.combine(filter); h.combine(query); h.combine(tagFilter); h.combine(app.tags.revision); h.combine(rowsVersion)
        h.combine(library.tracks.count); h.combine(LightShowsSort.shared.ready?.count ?? -1)
        return h.finalize()
    }
    private func feed(_ c: LightShowsTableController) {
        let r = rows
        c.app = app
        c.update(rows: r ?? [], version: rowsVersion)
        if list.sorting != (r == nil) { list.sorting = r == nil }
        if list.isEmpty != (r?.isEmpty ?? false) { list.isEmpty = r?.isEmpty ?? false }
    }

    private var top: some View {
        VStack(alignment: .leading, spacing: 0) {
            if at(1) { header } else { Color.clear.frame(height: 38) }
            Hairline(color: Tokens.lineSoft)
            if at(2) {
                listenBar
                importBar
                LightSyncBatchBar()
            }
            if at(3) { filters }
        }
    }
    private var filters: some View {
        VStack(alignment: .leading, spacing: 0) {
            Segmented(selection: $filter, options: LightShowFilter.allCases.map { ($0, $0.title(counts)) }, compact: true)
                .padding(.horizontal, Tokens.s3).padding(.top, Tokens.s2)
            HStack(spacing: Tokens.s2) {
                FlatSearchField(L("light.search", en: "Filter tracks"), text: $list.query)
                TrackFilterButton(filter: $tagFilter, compact: true)
            }
            .padding(.horizontal, Tokens.s3).padding(.vertical, Tokens.s2)
            if tagFilter.isActive {
                Hairline(color: Tokens.lineSoft)
                TrackFilterChips(filter: $tagFilter)
            }
            Hairline()
        }
    }

    private var bottom: some View {
        VStack(alignment: .leading, spacing: 0) {
            Hairline()
            LB2PerceptionTest().padding(.horizontal, Tokens.s3).padding(.vertical, Tokens.s2)
                .uiAnchor("light.perception")
        }
    }

    private var whole: some View {
        let sorting = self.rows == nil
        let rows = self.rows ?? []
        return VStack(alignment: .leading, spacing: 0) {
            header
            Hairline(color: Tokens.lineSoft)
            listenBar   // [songform2] a batch's listening pass: what it is doing, how long is left, a way out
            importBar
            LightSyncBatchBar()   // [dropsync] shows with a drop off the music, Realign shows
            filters
            if sorting {
                Color.clear.frame(maxHeight: .infinity)   // [aklight] the title sort is landing (big libraries, once)
            } else if rows.isEmpty {
                empty.frame(maxHeight: .infinity)
            } else {
                // [aklight] an NSTableView: scrolls at the display rate (no per-row SwiftUI views / hover state)
                LightShowsTable(rows: rows, version: rowsVersion)
            }
            Hairline()   // [blocks2] blocks 19–20 in the room (LightBlocks2.swift)
            LB2PerceptionTest().padding(.horizontal, Tokens.s3).padding(.vertical, Tokens.s2)
                .uiAnchor("light.perception")
        }
        .background(Tokens.panel.opacity(0.35))
    }

    /// [aklight] What the visible rows show besides their track: selection, show states, jobs, decks, import errors.
    private var rowsVersion: Int {
        var h = Hasher()
        h.combine(m.selectedID); h.combine(m.selectedIDs); h.combine(m.showsRevision); h.combine(m.shows.count); h.combine(m.ssAvailable.count)
        h.combine(m.importErrors.count); h.combine(PerformModel.shared.trackIDs)
        for (k, j) in m.jobs.sorted(by: { $0.key < $1.key }) { h.combine(k); h.combine(Int(j.progress * 1000)); h.combine(j.label) }
        return h.finalize()
    }

    private var counts: [LightShowFilter: Int] {
        let withLights = m.shows.count
        let ss = m.ssAvailable.count
        let none = max(0, library.tracks.count - withLights)
        return [.withLights: withLights, .soundswitch: ss, .none: none, .all: library.tracks.count]
    }

    private var rows: [Track]? {
        var base: [Track]
        // [aklight] filter the title-sorted library (sorted once per library, not per update: the localized sort of
        // every track ran on each job-progress tick)
        guard let sorted = LightShowsSort.sorted(library.tracks) else { return nil }
        switch filter {
        case .withLights: base = sorted.filter { m.shows[$0.id] != nil || m.jobs[$0.id] != nil }
        case .soundswitch: base = sorted.filter { m.ssAvailable.contains($0.id) }
        case .none: base = sorted.filter { m.shows[$0.id] == nil }
        case .all: base = sorted
        }
        if !query.isEmpty {
            let hits = Set(library.filter(query))
            base = base.filter { hits.contains($0.index) }
        }
        if tagFilter.isActive {
            base = app.tags.filter(base, tagFilter)
        }
        return base
    }

    private var header: some View {
        HStack(spacing: Tokens.s2) {
            Text(L("light.shows", en: "Light shows")).labelStyle(11, color: Tokens.text)
            Text("\(m.shows.count)").font(Typo.mono(10.5)).foregroundStyle(Tokens.faint)
            Spacer()
            if let g = m.generateProgress {
                let frac = m.activeGenerateFraction
                ProgressView(value: frac, total: 1).controlSize(.small).tint(Tokens.violet).frame(width: 60)
                Text(g.total == 1 ? "\(Int((frac * 100).rounded()))%" : "\(g.done)/\(g.total)")
                    .font(Typo.mono(10)).foregroundStyle(Tokens.muted).monospacedDigit()
                IconButton("xmark", size: 10, help: L("light.gen.stop", en: "Stop after this track")) { m.cancelGenerating() }
            } else {
                let sel = selectionIDs
                Button { m.askGenerate(sel) } label: {
                    Label(L("light.generate", en: "Generate…"), systemImage: "light.beacon.max")
                }
                .buttonStyle(FlatButtonStyle(.primary, compact: true))
                .disabled(sel.isEmpty)
                .fixedSize()
                .help(L("light.generate.help", en: "Make a light show for the selected track (style and options)"))
                SVPMakeButton(ids: sel)   // [video] Make show video…
            }
        }
        .padding(.horizontal, Tokens.s3)
        .frame(height: 38)
    }

    private var selectionIDs: [String] {
        guard !m.selectedIDs.isEmpty else { return [] }
        if let rows {
            return rows.map(\.id).filter { m.selectedIDs.contains($0) }
        }
        return Array(m.selectedIDs)
    }

    /// [songform2] The shows of a batch are made; the section model now listens to each track once and remakes
    /// the shows whose sections it changes. Only there while it runs.
    @ViewBuilder private var listenBar: some View {
        if let l = m.listenProgress {
            HStack(spacing: Tokens.s2) {
                Image(systemName: "ear").font(.system(size: 11)).foregroundStyle(Tokens.violet)
                VStack(alignment: .leading, spacing: 3) {
                    Text(l.line).font(Typo.small).foregroundStyle(Tokens.text).lineLimit(1).minimumScaleFactor(0.85)
                        .uiAnchor("light.listen.line")
                    ProgressView(value: Double(l.done), total: Double(max(1, l.total))).controlSize(.small).tint(Tokens.violet)
                }
                IconButton("xmark", size: 10, help: L("light.listen.stop", en: "Stop listening (the shows stay as they are)")) { m.cancelGenerating() }
                    .uiAnchor("light.listen.stop")
            }
            .padding(.horizontal, Tokens.s3).padding(.vertical, Tokens.s2)
            .help(L("light.listen.help", en: "The shows are made. The section model now listens to each track once (stems separated in memory, remembered for next time) and remakes the shows whose sections it changes. It waits while a deck plays."))
            .uiAnchor("light.listen.bar")
            Hairline(color: Tokens.lineSoft)
        }
    }

    /// SoundSwitch: how many scripts are waiting, one-click bulk import with progress.
    @ViewBuilder private var importBar: some View {
        let waiting = m.ssAvailable.filter { m.shows[$0] == nil }.count
        HStack(spacing: Tokens.s2) {
            Image(systemName: "square.and.arrow.down").font(.system(size: 11)).foregroundStyle(Tokens.cyan)
            if let p = m.importProgress {
                VStack(alignment: .leading, spacing: 3) {
                    Text(L("light.ss.importing", en: "Importing from SoundSwitch… {d} of {n}", ["d": p.done, "n": p.total]))
                        .font(Typo.small).foregroundStyle(Tokens.text).lineLimit(1)
                    ProgressView(value: Double(p.done), total: Double(max(1, p.total))).controlSize(.small).tint(Tokens.cyan)
                }
                IconButton("xmark", size: 10, help: L("light.ss.stop", en: "Stop importing")) { m.cancelImport() }
            } else if m.ssProject == nil && m.showsLoaded {
                Text(L("light.ss.noProject", en: "No SoundSwitch project found on this Mac"))
                    .font(Typo.small).foregroundStyle(Tokens.faint).lineLimit(2)
                Spacer()
            } else {
                Text(waiting > 0
                     ? L("light.ss.waiting", en: "{n} SoundSwitch scripts not imported yet", ["n": waiting])
                     : L("light.ss.all", en: "{n} SoundSwitch scripts, all imported", ["n": m.ssAvailable.count]))
                    .font(Typo.small).foregroundStyle(waiting > 0 ? Tokens.text : Tokens.muted).lineLimit(2)
                    .help(m.ssProject ?? "")
                Spacer(minLength: 4)
                if waiting > 0 {
                    Button { m.importSoundSwitch() } label: { Text(L("light.ss.import", en: "Import")) }
                        .buttonStyle(FlatButtonStyle(.outline, compact: true)).fixedSize()
                        .help(L("light.ss.import.help", en: "Copy your SoundSwitch scripts into Summit as light shows (SoundSwitch's files are only read)"))
                }
            }
        }
        .padding(.horizontal, Tokens.s3).padding(.vertical, Tokens.s2)
    }

    @ViewBuilder private var empty: some View {
        switch filter {
        case .withLights:
            EmptyState(L("light.empty.title", en: "No light shows yet"), symbol: "light.beacon.max",
                       message: m.ssAvailable.isEmpty
                        ? L("light.empty.msg", en: "Right-click any track (here, in Library or Perform) and choose Generate Light Show. It takes about a second.")
                        : L("light.empty.msgSS", en: "Import your SoundSwitch scripts above, or right-click any track and choose Generate Light Show."),
                       actionTitle: m.ssAvailable.isEmpty ? nil : L("light.ss.import", en: "Import")) { m.importSoundSwitch() }
        default:
            EmptyState(L("light.empty.none", en: "Nothing here"), symbol: "line.3.horizontal.decrease",
                       message: query.isEmpty ? "" : L("light.empty.query", en: "No track matches “{q}”.", ["q": query]))
        }
    }
}

/// [aklight] Which part of the Light shows panel a host shows (the AppKit panel: top, table, empty state, bottom).
enum LightShowsPart {
    case whole, top(LightShowsTableController), empty, bottom
}

/// [aklight] The panel's filter text and list state, shared by its parts.
@MainActor @Observable final class LightShowsListState {
    static let shared = LightShowsListState()
    var query = ""
    var sorting = false
    var isEmpty = false
}

/// [aklight] The library sorted by title, computed off the main thread once per library array (same buffer + count =
/// same list) and started when Lighting is shown, so the Light shows tab opens without sorting 100,000 titles (576 ms
/// on the main thread at 100k). nil until it lands (the list area stays empty for that moment, never a wrong order).
@MainActor @Observable final class LightShowsSort {
    static let shared = LightShowsSort()
    private(set) var ready: [Track]?
    @ObservationIgnored private var key: (UnsafeRawPointer?, Int) = (nil, -1)
    @ObservationIgnored private var gen = 0

    static func sorted(_ tracks: [Track]) -> [Track]? { shared.sorted(tracks) }

    func sorted(_ tracks: [Track]) -> [Track]? {
        prepare(tracks)
        return ready
    }

    func prepare(_ tracks: [Track]) {
        let base = tracks.withUnsafeBufferPointer { UnsafeRawPointer($0.baseAddress) }
        if base == key.0, tracks.count == key.1 { return }
        key = (base, tracks.count)
        gen &+= 1
        let g = gen
        if tracks.count < 2_000 {   // small libraries: at once
            ready = tracks.sorted { $0.title.localizedStandardCompare($1.title) == .orderedAscending }
            return
        }
        ready = nil
        let titles = tracks.map(\.title)
        Task { @MainActor [weak self] in
            let order = await Task.detached(priority: .userInitiated) {
                titles.indices.sorted { titles[$0].localizedStandardCompare(titles[$1]) == .orderedAscending }
            }.value
            guard let self, self.gen == g else { return }
            self.ready = order.map { tracks[$0] }
        }
    }
}

enum LightShowFilter: String, CaseIterable {
    case withLights, soundswitch, none, all
    @MainActor func title(_ c: [LightShowFilter: Int]) -> String {
        let n = c[self].map { " \($0)" } ?? ""
        switch self {
        case .withLights: return L("light.f.with", en: "Shows") + n
        case .soundswitch: return "SoundSwitch" + n
        case .none: return L("light.f.none", en: "None")
        case .all: return L("light.f.all", en: "All")
        }
    }
}

/// One track: state mark, title / artist, state, inline progress. Click selects (timeline), double-click loads it on a
/// free deck, right-click = the track menu (with the Lighting items), drag to a deck or playlist.
struct LightShowRow: View {
    let track: Track
    let selected: Bool
    @Environment(AppModel.self) private var app
    @State private var hover = false
    private var m: LightModel { LightModel.shared }

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        let state = m.shows[track.id]
        let avail = m.ssAvailable.contains(track.id)
        let job = m.jobs[track.id]
        HStack(spacing: Tokens.s2) {
            mark(state, avail: avail)
                .frame(width: 16)
            VStack(alignment: .leading, spacing: 1) {
                Text(track.title).font(Typo.body(12.5, selected ? .semibold : .regular))
                    .foregroundStyle(selected ? Tokens.hi : Tokens.text).lineLimit(1)
                Text(track.artist).font(Typo.small).foregroundStyle(Tokens.muted).lineLimit(1)
            }
            Spacer(minLength: Tokens.s1)
            if let d = PerformModel.shared.trackIDs.firstIndex(of: track.id) {
                Text(performDeckLetter(d)).font(Typo.label(9)).foregroundStyle(performDeckColor(d))
                    .help(L("light.onDeck", en: "On deck {d}", ["d": performDeckLetter(d)]))
            }
            if let job {
                Text("\(Int((job.progress * 100).rounded()))%").font(Typo.mono(10)).foregroundStyle(Tokens.violet)
                    .help(job.label)   // [songform2] what the job is doing (separating stems, the section model listening)
            } else {
                if state == nil, let e = m.importErrors[track.id] {
                    Text(L("light.st.failed", en: "Import failed")).font(Typo.small)
                        .foregroundStyle(Tokens.danger).lineLimit(1).help(e)
                } else {
                    Text(LightNames.state(state, available: avail)).font(Typo.small)
                        .foregroundStyle(state == nil ? Tokens.faint : Tokens.muted).lineLimit(1)
                }
            }
        }
        .padding(.horizontal, Tokens.s3)
        .frame(height: 38)
        .background(selected ? Tokens.selection : hover ? Tokens.tint(0.04) : .clear)
        .overlay(alignment: .bottom) {
            if let job {
                GeometryReader { g in
                    Rectangle().fill(Tokens.violet).frame(width: g.size.width * job.progress, height: 2)
                }
                .frame(height: 2)
            } else {
                Hairline(color: Tokens.lineSoft)
            }
        }
        .contentShape(Rectangle())
        .onHover { hover = $0 }
        .onTapGesture(count: 2) { PerformModel.shared.loadToFreeDeck(track.id, play: true) }
        .simultaneousGesture(TapGesture().onEnded { m.selectedID = track.id })
        .onDrag { TrackDrag.provider(ids: [track.id]) }
        .trackContextMenu([track.id])
        .help(L("light.row.help", en: "Click to see its show · double-click to load it on a free deck · right-click to generate"))
    }

    @ViewBuilder private func mark(_ s: LightShowState?, avail: Bool) -> some View {
        switch s {
        case .soundswitch:
            Image(systemName: "light.beacon.max.fill").font(.system(size: 11)).foregroundStyle(Tokens.cyan)
                .help(L("light.st.ss", en: "SoundSwitch script"))
        case .generated, .other:
            Image(systemName: "light.beacon.max.fill").font(.system(size: 11)).foregroundStyle(Tokens.violet)
                .help(L("light.st.genHelp", en: "Generated by Summit"))
        case nil:
            if avail {
                Image(systemName: "square.and.arrow.down").font(.system(size: 10)).foregroundStyle(Tokens.faint)
                    .help(L("light.st.avail", en: "Script in SoundSwitch"))
            } else {
                Circle().stroke(Tokens.faint, lineWidth: 1).frame(width: 6, height: 6)
            }
        }
    }
}
