import SummitKit
import SummitUI
import SwiftUI

/// Search: names match instantly as you type (artists + songs, local), and the server's sound ("vibe") search runs
/// a moment after you stop typing (or at once on Return). "Similar songs" mode lists a track's nearest neighbours.
/// The query field is the same text as the top bar's search box. Route params: "q:<query>", "similar:<track id>".
struct SearchScreen: View {
    @Environment(AppModel.self) private var model
    @Environment(LibraryStore.self) private var library
    @Environment(PlayerStore.self) private var player
    @Environment(Router.self) private var router
    @AppStorage("summit.space") private var storedSpace = ""

    @State private var vibe: [SearchHit] = []
    @State private var vibeBusy = false
    @State private var vibeFor = ""
    @State private var vibeOpts = ""
    @State private var seq = 0
    @State private var sim: [Int] = []
    @State private var simBusy = false
    /// The seed has no sound fingerprint yet (a new track still being analysed): say so in place and retry by itself.
    @State private var simWaiting = false
    @State private var songSel = Set<String>()
    @State private var rowSel = Set<String>()
    @State private var rowAnchor: String?
    @State private var songSort: TrackSort?
    @FocusState private var focused: Bool

    private var browse: BrowseModel { BrowseModel.shared }
    private var actions: LibraryActions { LibraryActions(model: model) }
    private var query: String { router.searchQuery.trimmingCharacters(in: .whitespacesAndNewlines) }
    private var seedIndex: Int? {
        guard let p = router.route.param, p.hasPrefix("similar:") else { return nil }
        return Int(p.dropFirst(8))
    }
    private var space: String { _ = storedSpace; return browse.space(library) }

    var body: some View {
        Group {
            if let i = seedIndex, let seed = library.track(at: i) { similarView(seed) } else { queryView }
        }
        .onScreenShown {   // [fixedlayout] kept alive: every revisit
            applyRoute(router.route.param)
            if router.route.param == nil, !query.isEmpty { router.replaceParam(SearchRoute.query(query)) }
            if query.isEmpty && seedIndex == nil { focused = true }
        }
        .onChange(of: router.route) { _, r in if r.screen == .search { applyRoute(r.param) } }
        .onChange(of: router.searchSubmitToken) { submit() }
        .onChange(of: router.focusSearchToken) { focused = true }   // ⌘F: this page's field (the top bar hides its own here)
    }

    private func applyRoute(_ p: String?) {
        if let p, p.hasPrefix("q:") {
            let q = String(p.dropFirst(2))
            if router.searchQuery != q { router.searchQuery = q }
        }
    }

    /// Return: record the query in history (Back returns to the previous one) and run the vibe search now.
    private func submit() {
        let q = query
        let param: String? = q.isEmpty ? nil : SearchRoute.query(q)
        if router.route.screen == .search, router.route.param != param {
            if router.route.param == nil || seedIndex != nil && param == nil { router.replaceParam(param) } else { router.go(.search, param) }
        }
        Task { await runVibe(q, immediate: true) }
    }

    // MARK: query mode

    /// The ⚙ next to the search box (AppModel): how many sound matches, and name / sound / both.
    private var wantNames: Bool { model.searchMode != .vibe }
    private var wantVibe: Bool { model.searchMode != .name }

    private var nameHits: (artists: [LibraryStore.Artist], songs: [Int]) {
        guard !query.isEmpty, wantNames else { return ([], []) }
        return browse.nameHits(query, library)
    }

    private func everything(_ songs: [Int]) -> [String] {
        let have = Set(songs)
        return library.tracks(indices: songs + vibe.map(\.i).filter { !have.contains($0) }).map(\.id)
    }

    @ViewBuilder private var queryView: some View {
        @Bindable var router = router
        let hits = nameHits
        let all = everything(hits.songs)
        VStack(spacing: 0) {
            HStack(spacing: Tokens.s3) {
                FlatSearchField(L("searchPh"), text: $router.searchQuery, focus: $focused) { router.searchSubmitToken += 1 }
                    .frame(maxWidth: 560)
                    .onExitCommand { router.searchQuery = ""; router.replaceParam(nil) }
                    .tip(Strings.searchEnterHint, key: "↩")
                Spacer(minLength: Tokens.s2)
                // Only once there's something to act on (greyed-out buttons before a search looked broken).
                if !all.isEmpty {
                    FlatButton(L("playAllShort"), icon: "play.fill", kind: .primary) { actions.play(all, label: L("search", ["x": query])) }
                        .tip(Strings.libPlayTip)
                    FlatButton(L("savePlaylist"), icon: "text.badge.plus", kind: .outline) {
                        Task { await actions.saveAsPlaylist(all, suggested: query) }
                    }
                    .tip(Strings.libSaveTip)
                    FlatButton(L("showOnMap"), icon: "circle.hexagongrid", kind: .ghost) { router.go(.map, "search:" + query) }
                        .tip(Strings.searchShowOnMapTip)
                }
            }
            .padding(.horizontal, Tokens.s4).frame(height: 52)
            Hairline()
            if query.isEmpty {
                emptyQuery
            } else {
                results(hits)
            }
        }
        .task(id: "\(query)\u{1}\(model.searchCount)\u{1}\(model.searchMode.rawValue)") {
            let opts = "\(model.searchCount):\(model.searchMode.rawValue)"
            if opts != vibeOpts { vibeOpts = opts; vibeFor = "" }   // ⚙ options changed: search again
            await runVibe(query, immediate: false)
        }
    }

    private var emptyQuery: some View {
        VStack(spacing: Tokens.s4) {
            EmptyState(L("nav.search"), symbol: "magnifyingglass", message: L("searchEmpty"))
                .frame(maxHeight: 260)
            HStack(spacing: Tokens.s1) {
                Text(Strings.searchTry).labelStyle(10).padding(.trailing, Tokens.s1)
                ForEach(Strings.searchExamples, id: \.self) { ex in
                    SearchExampleButton(text: ex) { router.searchQuery = ex; router.searchSubmitToken += 1 }
                }
            }
            Spacer()
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private func results(_ hits: (artists: [LibraryStore.Artist], songs: [Int])) -> some View {
        VStack(spacing: 0) {
            if !hits.artists.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: Tokens.s4) {
                        Text(L("artists")).labelStyle(10, color: Tokens.sign, tracking: 2)
                        ForEach(hits.artists) { a in ArtistTile(artist: a) }
                    }
                    .padding(.horizontal, Tokens.s4).padding(.vertical, Tokens.s3)
                }
                Hairline()
            }
            GeometryReader { geo in
                let wide = geo.size.width >= 1000
                let layout = wide ? AnyLayout(HStackLayout(spacing: 0)) : AnyLayout(VStackLayout(spacing: 0))
                if hits.songs.isEmpty || !wantVibe {
                    if wantVibe { vibeColumn } else { songsColumn(hits.songs) }   // one column gets the whole width
                } else {
                    layout {
                        songsColumn(hits.songs)
                        if wide { Hairline(.vertical) } else { Hairline() }
                        vibeColumn
                    }
                }
            }
        }
    }

    private func columnHead(_ title: String, count: Int?) -> some View {
        HStack(spacing: Tokens.s2) {
            Text(title).labelStyle(10.5, color: Tokens.sign, tracking: 2).lineLimit(1)
            if let count { Text(count.formatted()).font(Typo.mono(10.5)).foregroundStyle(Tokens.faint) }
            Spacer()
        }
        .padding(.horizontal, Tokens.s4).frame(height: 32)
    }

    private func songsColumn(_ songs: [Int]) -> some View {
        let tracks = library.tracks(indices: songs)
        return VStack(spacing: 0) {
            columnHead(L("songs"), count: tracks.count)
            Hairline(color: Tokens.lineSoft)
            if tracks.isEmpty {
                Text(L("noNameMatches")).font(Typo.small).foregroundStyle(Tokens.muted)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                TrackTable(tracks: tracks, columns: BrowseModel.shared.showTags ? [.liked, .title, .artist, .tags, .bpm, .time] : [.liked, .title, .artist, .bpm, .time],   // [tagui]
                           selection: $songSel, sort: $songSort,
                           playingID: player.currentID, autosaveName: BrowseModel.shared.showTags ? "search.songs.tags" : "search.songs",
                           onActivate: { t, list in actions.play(t, in: list, label: L("search", ["x": query])) },
                           onToggleLike: { library.toggleLike($0.id) },
                           menu: { ids in actions.menu(ids) })
                    .id(BrowseModel.shared.showTags)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private var vibeColumn: some View {
        let scores = Dictionary(vibe.map { ($0.i, $0.score) }, uniquingKeysWith: { a, _ in a })
        return VStack(spacing: 0) {
            columnHead(L("soundsLikeQ", ["x": query]), count: vibeBusy ? nil : vibe.count)
            Hairline(color: Tokens.lineSoft)
            ZStack(alignment: .top) {
                if vibe.isEmpty && !vibeBusy {
                    Text(vibeFor == query ? Strings.searchVibeEmpty : "—").font(Typo.small).foregroundStyle(Tokens.muted)
                        .multilineTextAlignment(.center).padding(Tokens.s6)
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                } else {
                    ScrollView {
                        TrackRowList(indices: vibe.map(\.i), scores: scores, space: space, label: L("search", ["x": query]), selection: $rowSel, anchor: $rowAnchor)
                    }
                    .opacity(vibeBusy ? 0.45 : 1)
                }
                if vibeBusy { IndeterminateBar().tip(Strings.searchVibeBusy) }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    /// The sound search. While typing it waits 350 ms for a pause; Return runs at once. Older answers are dropped.
    private func runVibe(_ q: String, immediate: Bool) async {
        guard !q.isEmpty, wantVibe else { vibe = []; vibeBusy = false; vibeFor = ""; return }
        if !immediate {
            try? await Task.sleep(for: .milliseconds(350))
            if Task.isCancelled { return }
        }
        if vibeFor == q && !vibeBusy { return }
        seq += 1
        let my = seq
        vibeBusy = true
        let names = wantNames ? await BrowseModel.songs(q, library.snapshot) : []   // [perf100k] off the main thread
        let have = Set(names)
        let n = model.searchCount
        do {
            let r = try await model.api.search(q, n: n + min(have.count, 200), mode: .vibe)
            guard my == seq else { return }
            vibe = Array(r.filter { !have.contains($0.i) }.prefix(n))
            vibeFor = q
        } catch {
            guard my == seq else { return }
            if !((error as? SummitError) == .cancelled || error is CancellationError) {
                model.toasts.error(error, prefix: L("soundsLikeQ", ["x": q]))
            }
        }
        if my == seq { vibeBusy = false }
    }

    // MARK: similar mode

    private func similarView(_ seed: Track) -> some View {
        @Bindable var browse = browse
        let list = [seed.id] + library.tracks(indices: sim).map(\.id)
        let regions = browse.regions(library, space: space)
        let c = library.spaces[space].flatMap { $0.c.indices.contains(seed.index) ? $0.c[seed.index] : nil }
        let color = c.map { Tokens.paletteColor(regions.slot(cluster: $0)) } ?? Tokens.faint
        return VStack(spacing: 0) {
            HStack(spacing: Tokens.s3) {
                Text(L("ctx.similar")).labelStyle(11, color: Tokens.tube, tracking: 2)
                Spacer()
                FlatButton(L("playAllShort"), icon: "play.fill", kind: .primary) { actions.play(list, label: L("similarTo", ["x": seed.title])) }.tip(Strings.libPlayTip)
                FlatButton(L("savePlaylist"), icon: "text.badge.plus", kind: .outline) {
                    Task { await actions.saveAsPlaylist(list, suggested: L("similarTo", ["x": seed.title])) }
                }
                .tip(Strings.libSaveTip)
                FlatButton(L("showOnMap"), icon: "circle.hexagongrid", kind: .ghost) { actions.showOnMap(seed.id) }.tip(Strings.searchShowOnMapTip)
            }
            .padding(.horizontal, Tokens.s4).frame(height: 52)
            Hairline()
            HStack(spacing: Tokens.s4) {
                Art(id: seed.id, size: 64)
                    .overlay(alignment: .bottomLeading) { Rectangle().fill(color).frame(height: 3) }
                    .onDrag { TrackDrag.provider(ids: [seed.id]) }
                VStack(alignment: .leading, spacing: 4) {
                    Text(L("similarHead")).labelStyle(9.5, color: Tokens.sign, tracking: 2)
                    Text(seed.title).font(Typo.body(16, .semibold)).foregroundStyle(Tokens.hi).lineLimit(1)
                    Text("\(seed.artist) · \(seed.bpm.map { "\($0) BPM" } ?? "— BPM") · \(seed.key ?? "—")")
                        .font(Typo.small).foregroundStyle(Tokens.muted).lineLimit(1)
                }
                Button { library.toggleLike(seed.id) } label: {
                    Image(systemName: seed.liked ? "heart.fill" : "heart").font(.system(size: 14, weight: .semibold))
                        .foregroundStyle(seed.liked ? Tokens.sign : Tokens.muted)
                }
                .buttonStyle(.plain).tip(seed.liked ? Strings.libUnlike : L("like"), key: "⌘L")
                Spacer()
            }
            .padding(.horizontal, Tokens.s6).padding(.vertical, Tokens.s4)
            .contentShape(Rectangle())
            .onTapGesture(count: 2) { actions.play(list, label: L("similarTo", ["x": seed.title])) }
            .contextMenu { LazyMenuItems { actions.menu([seed.id]) } }
            .help(Strings.searchSimilarSeedTip)
            Hairline()
            HStack(spacing: Tokens.s3) {
                Text(L("soundsLike")).labelStyle(10.5, color: Tokens.sign, tracking: 2)
                Segmented(selection: $browse.similarN, options: [10, 25, 50, 100, 250].map { ($0, "\($0)") }, compact: true)
                    .tip(L("similarNTip"))
                Spacer()
                Text(Strings.searchSimilarHint).font(Typo.small).foregroundStyle(Tokens.faint).lineLimit(1)
            }
            .padding(.horizontal, Tokens.s4).frame(height: 36)
            Hairline(color: Tokens.lineSoft)
            ZStack(alignment: .top) {
                ScrollView {
                    TrackRowList(indices: sim, showRegion: true, space: space, label: L("similarTo", ["x": seed.title]), selection: $rowSel, anchor: $rowAnchor)
                }
                .opacity(simBusy ? 0.45 : 1)
                if simBusy || simWaiting { IndeterminateBar() }
                if simWaiting {
                    VStack(spacing: Tokens.s2) {
                        Text(L("search.simWaitHead", en: "Summit is still listening to this track"))
                            .font(Typo.body(14, .semibold)).foregroundStyle(Tokens.text)
                        Text(L("search.simWaitBody", en: "New tracks are analyzed in the background, usually within a few minutes. Its similar songs appear here by themselves."))
                            .font(Typo.small).foregroundStyle(Tokens.muted).multilineTextAlignment(.center).frame(maxWidth: 420)
                    }
                    .padding(.top, Tokens.s6 * 2)
                    .uiAnchor("search.simWaiting")
                }
            }
        }
        .task(id: "\(seed.index):\(browse.similarN):\(space)") { await loadSimilar(seed.index) }
    }

    private func loadSimilar(_ i: Int) async {
        seq += 1
        let my = seq
        simBusy = true
        simWaiting = false
        // A new track has no sound fingerprint until background analysis reaches it: wait in place (retrying every
        // few seconds while this view is open) instead of an error toast. Other errors still toast.
        for _ in 0..<240 {
            do {
                let r = try await browse.neighbors(api: model.api, of: i, k: browse.similarN, space: space)
                guard my == seq else { return }
                sim = r
                simWaiting = false
                break
            } catch {
                guard my == seq else { return }
                guard "\(error) \(error.localizedDescription)".contains("no sound fingerprint yet") else {
                    model.toasts.error(error, prefix: L("ctx.similar"))
                    break
                }
                sim = []
                simWaiting = true
                simBusy = false
                try? await Task.sleep(for: .seconds(5))
                if Task.isCancelled || my != seq { return }
            }
        }
        if my == seq { simBusy = false }
    }
}

/// An artist found by name: cover, name, track count. Click opens it in the Library; drag adds all their songs.
struct ArtistTile: View {
    let artist: LibraryStore.Artist
    @Environment(AppModel.self) private var model
    @Environment(LibraryStore.self) private var library
    @State private var hover = false
    var body: some View {
        let ids = library.tracks(indices: artist.tracks).map(\.id)
        Button { LibraryActions(model: model).goToArtist(artist.name) } label: {
            HStack(spacing: Tokens.s2) {
                Art(id: ids.first, size: 40)
                VStack(alignment: .leading, spacing: 2) {
                    Text(artist.name).font(Typo.body(12.5, .semibold)).foregroundStyle(hover ? Tokens.hi : Tokens.text).lineLimit(1)
                    Text(L("nTracks", ["n": artist.tracks.count.formatted()])).font(Typo.small).foregroundStyle(Tokens.muted)
                }
                .frame(maxWidth: 160, alignment: .leading)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hover = $0 }
        .onDrag { TrackDrag.provider(ids: ids) }
        .contextMenu {
            Button { LibraryActions(model: model).play(ids) } label: { Label(L("ctx.play"), systemImage: "play.fill") }
            Menu { LazyMenuItems { LibraryActions(model: model).addToPlaylistItems(ids) } } label: { Label(L("ctx.addpl"), systemImage: "text.badge.plus") }
            MenuItemsView(items: TagsUI.shared.menuItems(ids, surface: "search.artist"))   // [tagui] tag all the artist's tracks
        }
        .tip(Strings.searchArtistTip)
    }
}

/// An example query under the empty Search: plain text that lights up on hover (no box).
struct SearchExampleButton: View {
    let text: String
    let action: () -> Void
    @State private var hover = false
    var body: some View {
        Button(action: action) {
            Text(text).font(Typo.body(12)).foregroundStyle(hover ? Tokens.hi : Tokens.tube)
                .underline(hover, color: Tokens.tube.opacity(0.6))
                .padding(.horizontal, 6).frame(height: 22).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hover = $0 }
        .tip(L("searchPh"))
    }
}

/// A thin indeterminate progress line (sign-blue sweep).
struct IndeterminateBar: View {
    @Environment(\.screenActive) private var active
    // [aksearch] The sweep exists only while the screen is shown: a repeatForever animation outlives a later
    // non-animated write, so the old gate (phase reset on hide) kept Discover re-laid out at 60 Hz behind Settings.
    var body: some View {
        Group { if active { IndeterminateSweep() } else { Color.clear } }
            .frame(height: 2)
            .clipped()
    }
}

private struct IndeterminateSweep: View {
    @State private var phase: CGFloat = -0.3
    var body: some View {
        GeometryReader { g in
            Rectangle().fill(Tokens.sign).frame(width: g.size.width * 0.3, height: 2)
                .shadow(color: Tokens.sign, radius: 3)
                .offset(x: phase * g.size.width)
        }
        .onAppear { withAnimation(.linear(duration: 1.1).repeatForever(autoreverses: false)) { phase = 1 } }
    }
}
