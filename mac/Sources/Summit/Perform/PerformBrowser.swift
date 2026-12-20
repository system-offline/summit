import Observation
import SummitKit
import SummitUI
import SwiftUI

/// Where the browser's tracks come from.
enum PerformBrowserSource: Hashable {
    case all, liked, playlist(Int), rekordbox(String)

    var key: String {
        switch self {
        case .all: return "all"
        case .liked: return "liked"
        case .playlist(let id): return "pl:\(id)"
        case .rekordbox(let k): return "rb:\(k)"
        }
    }
    init(key: String) {
        if key == "liked" { self = .liked }
        else if key.hasPrefix("pl:"), let id = Int(key.dropFirst(3)) { self = .playlist(id) }
        else if key.hasPrefix("rb:") { self = .rekordbox(String(key.dropFirst(3))) }
        else { self = .all }
    }
}

/// The browser's state: source, search, Matches, sort, selection; the visible rows are recomputed only when one of
/// their inputs changes (never per frame).
@MainActor @Observable
final class PerformBrowserState {
    var source: PerformBrowserSource = PerformBrowserSource(key: UserDefaults.standard.string(forKey: "perform.src") ?? "all") {
        didSet { UserDefaults.standard.set(source.key, forKey: "perform.src"); selection = [] }
    }
    var query = ""
    var appliedQuery = ""
    var onlyMatches = UserDefaults.standard.bool(forKey: "perform.matches") {
        didSet { UserDefaults.standard.set(onlyMatches, forKey: "perform.matches"); if onlyMatches { onlyShift = false } }
    }
    /// [shift-match] Only tracks that fit when played at the deck's tempo with keylock off (PerformShiftMatch.swift).
    var onlyShift = UserDefaults.standard.bool(forKey: "perform.shift")
        || (PerformShiftStore.demoRequested && ProcessInfo.processInfo.environment["SUMMIT_SHIFT_DEMO"] != "list") {
        didSet {
            if !PerformModel.isSnapshot { UserDefaults.standard.set(onlyShift, forKey: "perform.shift") }
            if onlyShift { onlyMatches = false }
        }
    }
    var sorts: [String: PerformBrowserSort] = {
        guard let d = UserDefaults.standard.data(forKey: "perform.sorts"),
              let s = try? JSONDecoder().decode([String: PerformBrowserSort].self, from: d) else { return [:] }
        return s
    }() {
        didSet { if let d = try? JSONEncoder().encode(sorts) { UserDefaults.standard.set(d, forKey: "perform.sorts") } }
    }
    var selection: Set<String> = []
    /// [library] Only tracks paired with a loaded track (PairsUI.swift).
    var onlyPairs = UserDefaults.standard.bool(forKey: "perform.pairs") {
        didSet { if !PerformModel.isSnapshot { UserDefaults.standard.set(onlyPairs, forKey: "perform.pairs") } }
    }
    /// [library] The partners of the loaded tracks and a key that changes with them.
    @ObservationIgnored var pairPartners: () -> (key: AnyHashable, ids: Set<String>) = {
        (AnyHashable([AnyHashable(PairsUI.shared.pairs?.revision ?? 0), AnyHashable(PerformModel.shared.trackIDs)]), PairsUI.shared.partnersOfLoaded())
    }
    /// [tagui] Tag / BPM filter (the header's Tags ▾), kept across launches.
    var tagFilter: TrackFilter = {
        guard let d = UserDefaults.standard.data(forKey: "perform.tagFilter"), let f = try? JSONDecoder().decode(TrackFilter.self, from: d) else { return TrackFilter() }
        return f
    }() {
        didSet { if !PerformModel.isSnapshot { UserDefaults.standard.set(try? JSONEncoder().encode(tagFilter), forKey: "perform.tagFilter") } }
    }
    @ObservationIgnored var seenPin = 0   // [shift-match]
    var renaming: Int?
    var flash: Int?

    @ObservationIgnored private var hay: [String] = []
    @ObservationIgnored private var hayRev = -1
    @ObservationIgnored private var hayGenres = -1
    @ObservationIgnored private var searchTask: Task<Void, Never>?

    /// Playlists default to their own order; other sources to artist.
    var sort: PerformBrowserSort {
        get { sorts[sortKey] ?? (isPlaylist || onlyShift ? PerformBrowserSort(column: nil) : PerformBrowserSort(column: "artist")) }
        set { sorts[sortKey] = newValue }
    }
    /// [shift-match] Shift match has its own sort; "#" (no column) = best score first.
    private var sortKey: String { onlyShift ? "shift" : isPlaylist ? "playlist" : source.key == "liked" ? "liked" : "all" }
    var isPlaylist: Bool { if case .playlist = source { return true }; if case .rekordbox = source { return true }; return false }

    func setQuery(_ q: String) {
        query = q
        searchTask?.cancel()
        searchTask = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(120))
            guard !Task.isCancelled else { return }
            self?.appliedQuery = q
        }
    }

    static func fold(_ s: String) -> String { s.folding(options: [.diacriticInsensitive, .caseInsensitive, .widthInsensitive], locale: nil) }

    private func ensureHay(_ lib: LibraryStore, _ genres: [String: String]) {
        guard hayRev != lib.revision || hayGenres != genres.count else { return }
        hayRev = lib.revision; hayGenres = genres.count
        hay = lib.tracks.map { t in Self.fold("\(t.title) \(t.artist) \(t.album) \(genres[t.id] ?? "")") }
    }

    /// The source's tracks in their own order.
    func sourceTracks(_ lib: LibraryStore, _ pl: PlaylistStore) -> [Track] {
        switch source {
        case .all: return lib.tracks
        case .liked: return lib.likedTracks
        case .playlist(let id): return lib.tracks(ids: pl.playlist(id)?.ids ?? [])
        case .rekordbox(let k): return lib.tracks(ids: pl.rbPlaylists.first { $0.key == k }?.ids ?? [])
        }
    }

    @ObservationIgnored private var memoKey: [AnyHashable] = []
    @ObservationIgnored private var memoRows: [Track] = []

    func rows(_ lib: LibraryStore, _ pl: PlaylistStore, genres: [String: String], match: PerformMatchRef?,
              shift: PerformShiftStore? = nil) -> [Track] {
        let shift = shift ?? .shared
        var srcVersion: AnyHashable = 0
        switch source {
        case .playlist(let id): srcVersion = AnyHashable(pl.playlist(id)?.ids ?? [])
        case .liked: srcVersion = AnyHashable(lib.liked)
        case .rekordbox(let k): srcVersion = AnyHashable(pl.rbPlaylists.first { $0.key == k }?.ids ?? [])
        case .all: break
        }
        let key: [AnyHashable] = [source.key, srcVersion, appliedQuery, onlyMatches, sort.column ?? "", sort.ascending,
                                  lib.revision, genres.count, onlyMatches ? AnyHashable(match?.bpm) : 0,
                                  onlyMatches ? AnyHashable(match?.key) : 0,
                                  onlyShift, onlyShift ? shift.table.version : 0,   // [shift-match]
                                  onlyPairs, onlyPairs ? pairPartners().key : 0,   // [library]
                                  tagFilter, tagFilter.isActive || sort.column == "tags" ? (TagsUI.shared.store?.revision ?? 0) : 0]   // [tagui]
        if key == memoKey { return memoRows }
        let r = computeRows(lib, pl, genres: genres, match: match, shift: shift)
        memoKey = key
        memoRows = r
        return r
    }

    private func computeRows(_ lib: LibraryStore, _ pl: PlaylistStore, genres: [String: String], match: PerformMatchRef?,
                             shift: PerformShiftStore) -> [Track] {
        var ts = sourceTracks(lib, pl)
        let words = Self.fold(appliedQuery).split(separator: " ").map(String.init)
        if !words.isEmpty {
            ensureHay(lib, genres)
            ts = ts.filter { t in t.index < hay.count && words.allSatisfy { hay[t.index].contains($0) } }
        }
        if onlyMatches, let m = match {
            ts = ts.filter { performBPMMatches($0.bpm.map(Double.init), m.bpm) && PerformCamelot.compatible($0.key, m.key) }
        }
        if tagFilter.isActive, let store = TagsUI.shared.store {   // [tagui]
            ts = store.filter(ts, tagFilter)
        }
        if onlyPairs {   // [library]
            let partners = pairPartners().ids
            ts = ts.filter { partners.contains($0.id) }
        }
        if onlyShift {   // [shift-match]
            let rank = shift.rank
            ts = ts.filter { rank[$0.id] != nil }
            if sort.column == nil { ts.sort { rank[$0.id]! < rank[$1.id]! } }
        }
        let s = sort
        if let c = s.column {
            func cmp(_ a: Track, _ b: Track) -> Bool {
                switch c {
                case "title": return a.title.localizedStandardCompare(b.title) == .orderedAscending
                case "artist":
                    let r = a.artist.localizedStandardCompare(b.artist)
                    return r == .orderedSame ? a.title.localizedStandardCompare(b.title) == .orderedAscending : r == .orderedAscending
                case "bpm": return (a.bpm ?? 0, a.index) < (b.bpm ?? 0, b.index)
                case "key": return (PerformCamelot.sortKey(a.key), a.index) < (PerformCamelot.sortKey(b.key), b.index)
                case "genre": return (genres[a.id] ?? "~").localizedStandardCompare(genres[b.id] ?? "~") == .orderedAscending
                case "time": return (a.dur, a.index) < (b.dur, b.index)
                case "tags":   // [tagui] by the first tag's name, untagged last
                    let x = TagsUI.shared.store?.display(a.id).first?.name ?? "~", y = TagsUI.shared.store?.display(b.id).first?.name ?? "~"
                    let r = x.localizedStandardCompare(y)
                    return r == .orderedSame ? a.index < b.index : r == .orderedAscending
                default: return a.index < b.index
                }
            }
            ts.sort(by: cmp)
            if !s.ascending { ts.reverse() }
        } else if !s.ascending {
            ts.reverse()
        }
        return ts
    }
}

/// The browser pane: header (source, search, Matches, reference line), the list, a footer.
struct PerformBrowserPane: View {
    let model: PerformModel
    @Bindable var state: PerformBrowserState
    /// Double-click also starts playback when no deck is playing (the Lighting screen; Perform only cues).
    var playOnActivate = false
    /// [fixperf] false in the Lighting panel: its own source menu above names the list.
    var showTitle = true
    @Environment(LibraryStore.self) private var library
    @Environment(PlaylistStore.self) private var playlists
    @Environment(AppModel.self) private var app
    @FocusState private var searchFocus: Bool

    private var match: PerformMatchRef? {
        model.matchReference.map { PerformMatchRef(bpm: $0.bpm.map { ($0 * 2).rounded() / 2 }, key: $0.key) }
    }
    private var shift: PerformShiftStore { .shared }   // [shift-match]
    private var editablePlaylist: Playlist? {
        if case .playlist(let id) = state.source, let p = playlists.playlist(id), !p.isRekordboxMirror, !p.isSmart { return p }   // [library] smart: rules decide
        return nil
    }

    var body: some View {
        let _ = { if PerfDebug.on { Self._printChanges() } }()
        let rows = state.rows(library, playlists, genres: model.genres, match: match)
        let editable = editablePlaylist
        let canReorder = editable != nil && state.sort.column == nil && state.sort.ascending && state.appliedQuery.isEmpty && !state.onlyMatches
            && !state.onlyShift
        let shiftRef = shift.reference(model, library)   // [shift-match]
        VStack(spacing: 0) {
            header(shiftRef)
            PerformShiftBar(model: model, state: state)   // [shift-match] pinned track / "Match tempo, keylock off"
            if state.tagFilter.isActive {   // [tagui] active tag / BPM filters
                Hairline(color: Tokens.lineSoft)
                TrackFilterChips(filter: $state.tagFilter)
            }
            Hairline()
            ZStack {
                PerformBrowserTable(rows: rows, showIndex: state.isPlaylist || state.onlyShift, reorderable: canReorder, acceptsDrops: editable != nil,
                             selection: $state.selection, sort: $state.sort, match: match, onDeck: model.trackIDs,
                             genres: model.genres,
                             onActivate: { model.loadToFreeDeck($0.id, play: playOnActivate) },
                             onLoad: { t, d in model.load(t.id, deck: d) },
                             onReorder: { from, to in
                                 guard let p = editable else { return }
                                 // Rows are the playlist in order here (reorder only when unsorted / unfiltered).
                                 playlists.move(from, to: to, in: p.id)
                             },
                             onDropIDs: { ids, row in
                                 guard let p = editable else { return }
                                 let at = row < rows.count ? (p.ids.firstIndex(of: rows[row].id) ?? p.ids.count) : p.ids.count
                                 playlists.add(ids, to: p.id, at: at)
                             },
                             onDelete: { ids in
                                 if let p = editable { playlists.remove(trackIDs: ids, from: p.id) }
                             },
                             menu: { ids in menuItems(ids, editable: editable) }, decks: model.deckCount,
                             shift: shift.table, shiftColumn: state.onlyShift,
                             pairsRev: app.pairs.revision,   // [library]
                             showTags: BrowseModel.shared.showTags)   // [tagui]
                if rows.isEmpty { emptyState(editable: editable) }
            }
            .uiAnchor("br.table")
            Hairline()
            footer(rows.count, editable: editable, canReorder: canReorder)
        }
        .onAppear(perform: installHook)   // [xdjaz]
        // [shift-match] Recompute shift matches when the reference, the options or the library change.
        .task(id: shiftRef.map { shift.query(for: $0, revision: library.revision) }) {
            try? await Task.sleep(for: .milliseconds(60))
            guard !Task.isCancelled else { return }
            await shift.refresh(shiftRef, revision: library.revision, core: app.core.core)
        }
        .onChange(of: shift.pinRequest, initial: true) {   // "Find Shift Matches" (track menu) turns Shift match on
            if shift.pinRequest != state.seenPin { state.seenPin = shift.pinRequest; state.onlyShift = true }
        }
    }

    // MARK: header

    private var sourceName: String {
        switch state.source {
        case .all: return PerfS.allTracks
        case .liked: return PerfS.liked
        case .playlist(let id): return playlists.playlist(id)?.name ?? PerfS.allTracks
        case .rekordbox(let k): return playlists.rbPlaylists.first { $0.key == k }?.name ?? "rekordbox"
        }
    }

    /// [fixperf] The header never truncates its own labels: it picks the widest layout that fits, dropping in order
    /// the legend, then the buttons' words (icons with tooltips), then the long search prompt, then going to two rows
    /// (search above the buttons: the Lighting panel at its narrowest).
    private func header(_ shiftRef: PerformShiftRef?) -> some View {
        ViewThatFits(in: .horizontal) {
            headerRow(shiftRef, labels: true, legend: true, shortPrompt: false)
            headerRow(shiftRef, labels: true, legend: false, shortPrompt: false)
            headerRow(shiftRef, labels: false, legend: false, shortPrompt: false)
            headerRow(shiftRef, labels: false, legend: false, shortPrompt: true)
            headerTwoRows(shiftRef, shortPrompt: false)
            headerTwoRows(shiftRef, shortPrompt: true)
        }
        .padding(.horizontal, Tokens.s3)
        .frame(maxWidth: .infinity, minHeight: 38, alignment: .leading)
        .uiAnchor("br.header")
    }

    private func headerRow(_ shiftRef: PerformShiftRef?, labels: Bool, legend: Bool, shortPrompt: Bool) -> some View {
        HStack(spacing: labels ? Tokens.s3 : Tokens.s2) {
            if showTitle { titleLabel }
            searchField(short: shortPrompt).layoutPriority(1)
            headerButtons(shiftRef, labels: labels)
            if legend { legendLabel }
            Spacer(minLength: 0)
        }
    }

    private func headerTwoRows(_ shiftRef: PerformShiftRef?, shortPrompt: Bool) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: Tokens.s2) {
                if showTitle { titleLabel }
                searchField(short: shortPrompt).layoutPriority(1)
                Spacer(minLength: 0)
            }
            HStack(spacing: Tokens.s2) {
                headerButtons(shiftRef, labels: false)
                Spacer(minLength: 0)
            }
        }
        .padding(.vertical, 6)
    }

    private var titleLabel: some View {
        Text(sourceName).font(Typo.body(13, .semibold)).foregroundStyle(Tokens.hi).lineLimit(1)
            .uiFitAnchor("br.title")
            .frame(maxWidth: 220, alignment: .leading)
            .layoutPriority(2)
    }

    /// Never narrower than its placeholder: a hidden copy of the prompt (plus the field's magnifier and padding)
    /// sizes it; it grows to 300 pt when there's room.
    private func searchField(short: Bool) -> some View {
        let prompt = short ? PerfS.searchShort : PerfS.searchPrompt
        return Text(prompt).font(Typo.body(12.5)).lineLimit(1).fixedSize().hidden()
            .uiIdeal("br.search.prompt")
            .padding(.leading, 30).padding(.trailing, 12)
            .frame(maxWidth: 300, alignment: .leading)
            .overlay {
                FlatSearchField(prompt, text: Binding(get: { state.query }, set: { state.setQuery($0) }), focus: $searchFocus)
                    .onExitCommand { state.setQuery("") }
            }
            .uiAnchor("br.search")
    }

    /// Matches / Shift match / Pairs / Pair: with their words, or icons only (`labels: false`; tooltips say what).
    @ViewBuilder private func headerButtons(_ shiftRef: PerformShiftRef?, labels: Bool) -> some View {
        let compact = !labels
        PerformDeckButton(title: compact ? "" : PerfS.matchesTitle, icon: "checkmark.seal", lit: state.onlyMatches, color: Tokens.green,
                   reason: match == nil ? PerfS.matchesNoDeck : nil, help: PerfS.matchesHelp, height: 24,
                   onRefuse: { model.refuse(nil, $0) }) { state.onlyMatches.toggle() }
            .fixedSize()
            .uiAnchor("br.matches")
        PerformShiftControls(model: model, state: state, reference: shiftRef, compact: compact)   // [shift-match]
            .fixedSize()
            .uiAnchor("br.shift")
        PerformPairsFilter(model: model, state: state, compact: compact)   // [library]
            .fixedSize()
            .uiAnchor("br.pairs")
        if showTitle {   // [tagui] tag + BPM filter (not in the narrow Lighting browser: active filters still show as chips)
            TrackFilterButton(filter: $state.tagFilter, compact: compact, referenceBPM: model.matchReference?.bpm)
                .fixedSize()
                .uiAnchor("perf.tagFilter")
        }
        PerformPairButton(model: model, compact: compact)
            .fixedSize()
            .uiAnchor("br.pair")
    }

    /// "Green = fits deck A" / the Shift match legend; shown only where it fits whole (the rows' colours and the
    /// buttons' tooltips say the same).
    @ViewBuilder private var legendLabel: some View {
        if state.onlyShift, let r = shift.ref {
            Text(PerfShiftS.legend(r)).foregroundStyle(PerformShiftColor.color)
                .font(Typo.body(11)).lineLimit(1).fixedSize()
                .uiFitAnchor("br.legend")
                .help(PerfShiftS.legendHelp(r))
        } else if let m = model.matchReference {
            Text(PerfS.greenFits(m.deck)).foregroundStyle(Tokens.green)
                .font(Typo.body(11)).lineLimit(1).fixedSize()
                .uiFitAnchor("br.legend")
                .help(PerfS.greenFits(m.deck) + " " + PerfS.refDetail(m.bpm, m.key) + ". " + PerfS.matchRowHelp)
        }
    }

    private func footer(_ n: Int, editable: Playlist?, canReorder: Bool) -> some View {
        HStack(spacing: Tokens.s3) {
            if state.selection.count >= 2 {
                Text(PerfS.nSelected(state.selection.count)).foregroundStyle(Tokens.tube)
                FlatButton(PerfS.newFromThese, icon: "plus", compact: true) { newPlaylist(Array(orderedSelection())) }
                FlatButton(L("tag.selTag", en: "Tag…"), icon: "tag", compact: true) { TagsUI.shared.openPalette(orderedSelection()) }   // [tagui]
                    .tip(L("tag.selTagTip", en: "Add or remove tags on these tracks"), key: "⌘T")
                FlatButton(PerfS.clear, kind: .ghost, compact: true) { state.selection = [] }
            } else {
                Text(PerfS.nTracks(n)).foregroundStyle(Tokens.muted)
                if editable != nil {
                    Text(canReorder ? PerfS.dragReorder : PerfS.sortToReorder).foregroundStyle(Tokens.faint)
                } else if state.isPlaylist {
                    Text(PerfS.readOnly).foregroundStyle(Tokens.faint)
                }
            }
            Spacer(minLength: 0)
            // [uilint] A shorter hint, or none, where the full one would end in "…" (the Lighting browser is narrow).
            ViewThatFits(in: .horizontal) {
                Text(PerfS.footerHint).lineLimit(1)
                Text(PerfS.footerHintShort).lineLimit(1)
                Color.clear.frame(width: 0, height: 0)
            }
            .foregroundStyle(Tokens.faint)
        }
        .font(Typo.body(11))
        .padding(.horizontal, Tokens.s3)
        .frame(height: 26)
    }

    /// [xdjaz] Lets the controller's LOAD / TRACK SEARCH / browse use this list.
    private func installHook() {
        model.browserHook = PerformBrowserHook(
            rows: { [state, library, playlists, model] in
                let m = model.matchReference.map { PerformMatchRef(bpm: $0.bpm.map { ($0 * 2).rounded() / 2 }, key: $0.key) }
                return state.rows(library, playlists, genres: model.genres, match: m).map(\.id)
            },
            selection: { [state] in state.selection },
            select: { [state] id in state.selection = [id] })
    }

    private func orderedSelection() -> [String] {
        let rows = state.rows(library, playlists, genres: model.genres, match: match)
        return rows.map(\.id).filter { state.selection.contains($0) }
    }

    @ViewBuilder private func emptyState(editable: Playlist?) -> some View {
        if !state.appliedQuery.isEmpty {
            EmptyState(PerfS.noMatchTitle, symbol: "magnifyingglass", message: PerfS.noMatch(state.appliedQuery, sourceName),
                       actionTitle: state.source == .all ? nil : PerfS.searchAll) {
                state.source = .all
            }
        } else if state.tagFilter.isActive {   // [tagui]
            EmptyState(L("tf.noMatchTitle", en: "No tracks with these tags"), symbol: "line.3.horizontal.decrease",
                       message: L("tf.noMatchMsg", en: "Nothing in this list matches the tag / BPM filter."),
                       actionTitle: TagFilterS.clear) { state.tagFilter = TrackFilter(mode: state.tagFilter.mode) }
        } else if state.onlyPairs {   // [library]
            EmptyState(PairS.noPairsTitle, symbol: "link", message: model.trackIDs.contains { $0 != nil } ? PairS.noPairsLoaded : PairS.filterNoDeck,
                       actionTitle: PairS.filterOff) { state.onlyPairs = false }
        } else if state.onlyShift {   // [shift-match]
            EmptyState(PerfShiftS.noFitsTitle, symbol: "arrow.up.and.down.text.horizontal", message: shift.ref == nil ? PerfShiftS.noDeck : PerfShiftS.noFits,
                       actionTitle: PerfShiftS.off) { state.onlyShift = false }
        } else if state.onlyMatches {
            EmptyState(PerfS.noFitsTitle, symbol: "checkmark.seal", message: PerfS.noFits, actionTitle: PerfS.matchesOff) { state.onlyMatches = false }
        } else if editable != nil {
            EmptyState(PerfS.emptyPlaylistTitle, symbol: "music.note.list", message: PerfS.emptyPlaylist)
        } else if state.source == .liked {
            EmptyState(PerfS.noLikedTitle, symbol: "heart", message: PerfS.noLiked)
        } else {
            EmptyState(PerfS.nothingHere, symbol: "tray")
        }
    }

    // MARK: menu

    private func menuItems(_ ids: [String], editable: Playlist?) -> [TrackMenuItem] {
        var extra: [TrackMenuItem] = []
        if let first = ids.first {
            extra.append(.action(PerfS.loadOn(0), symbol: "a.square") { model.load(first, deck: 0) })
            extra.append(.action(PerfS.loadOn(1), symbol: "b.square") { model.load(first, deck: 1) })
            if model.deckCount == 4 {   // [xdjaz]
                extra.append(.action(PerfS.loadOn(2), symbol: "c.square") { model.load(first, deck: 2) })
                extra.append(.action(PerfS.loadOn(3), symbol: "d.square") { model.load(first, deck: 3) })
            }
            extra.append(.action(PerfS.newFromSelection(ids.count), symbol: "plus.rectangle.on.rectangle") { newPlaylist(ids) })
        }
        if let p = editable {
            extra.append(.action(PerfS.removeFrom(p.name), symbol: "minus.circle", key: "⌫") {
                playlists.remove(trackIDs: Set(ids), from: p.id)
            })
        }
        return app.trackMenu(ids, extra: extra)
    }

    private func newPlaylist(_ ids: [String]) {
        Task { await PerformSidebar.createPlaylist(ids: ids, playlists: playlists, state: state, toasts: app.toasts) }
    }
}
