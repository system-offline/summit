import SummitKit
import SummitUI
import SwiftUI

/// Library: Artists | Songs | Liked. The sidebar's "Library" opens whichever of Artists / Songs was last open; "Liked"
/// (sidebar, with its count) is the same view on its Liked tab, so the sidebar highlight follows the tab.
/// Panes stay alive once visited (hidden, not rebuilt), so switching tabs only flips visibility: no table rebuild.
struct LibraryScreen: View {
    @Environment(Router.self) private var router
    @Environment(LibraryStore.self) private var library
    /// [aklists] Library or Liked, remembered while another screen shows: the panes below see only this, so a route
    /// change elsewhere (Perform → Playlists …) no longer re-renders the hidden Library.
    @MainActor static var lastLiked = false

    var body: some View {
        let s = router.screen
        let liked = s == .liked || (s != .library && Self.lastLiked)
        let _ = { Self.lastLiked = liked }()
        LibraryView(liked: liked).equatable()
            .onScreenShown { applyRoute(router.route) }   // [fixedlayout] kept alive: every revisit
            .onChange(of: router.route) { _, r in applyRoute(r) }
    }

    private func applyRoute(_ r: Route) {
        guard r.screen == .library else { return }
        let browse = BrowseModel.shared
        let (t, artist) = LibraryRoute.parse(r.param)
        if let t, t != .liked, browse.browseTab != t { browse.browseTab = t }
        if let artist {
            if browse.artist != artist { browse.filter = "" }
            browse.artist = browse.artist(named: artist, in: library)?.name ?? artist
            browse.revealArtistToken += 1
        }
    }
}

struct LibraryView: View, Equatable {
    /// The Liked screen (else Library), from the route: the only thing this view takes from it.
    let liked: Bool
    nonisolated static func == (a: LibraryView, b: LibraryView) -> Bool { a.liked == b.liked }
    @Environment(AppModel.self) private var model
    @Environment(LibraryStore.self) private var library
    @Environment(Router.self) private var router
    @State private var selArtists = Set<String>()
    @State private var selSongs = Set<String>()
    @State private var selLiked = Set<String>()
    @State private var sortSongs: TrackSort?
    @State private var sortLiked: TrackSort?
    @State private var visited: Set<BrowseModel.Tab> = []
    @State private var headerWidth: CGFloat = 1000
    @FocusState private var filterFocused: Bool

    private var browse: BrowseModel { BrowseModel.shared }
    private var tab: BrowseModel.Tab { liked ? .liked : browse.browseTab }
    private var actions: LibraryActions { LibraryActions(model: model) }

    var body: some View {
        let tab = tab
        @Bindable var browse = browse
        VStack(spacing: 0) {
            header
            Hairline()
            TagPanelSplit(ids: Array(currentSelection)) { listArea(tab) }   // [tagpanel]
        }
        .onAppear { visited.insert(tab) }
        .task { if LibraryBench.enabled { await LibraryBench.run(router: router) } }
        .onChange(of: tab) { _, t in
            visited.insert(t)
            // Keys (Delete, ⌘A) must never reach a hidden pane's table.
            NSApp.windows.first { $0.isKeyWindow }?.makeFirstResponder(nil)
        }
    }

    /// [tagpanel] Filter chips, More like this and the panes (the tag panel sits on their right).
    @ViewBuilder private func listArea(_ tab: BrowseModel.Tab) -> some View {
        @Bindable var browse = browse
        VStack(spacing: 0) {
        if browse.trackFilter.isActive {
            TrackFilterChips(filter: $browse.trackFilter)
            Hairline(color: Tokens.lineSoft)
        }
        if let seed = browse.likeSeed, tab == .songs {
            MoreLikeBar(seed: seed)
            Hairline(color: Tokens.lineSoft)
        }
        ZStack {
            if visited.contains(.artists) || tab == .artists {
                pane(ArtistsPane(selection: $selArtists), on: tab == .artists)
            }
            if visited.contains(.songs) || tab == .songs {
                pane(SongsPane(tab: .songs, selection: $selSongs, headerSort: $sortSongs), on: tab == .songs)
            }
            if visited.contains(.liked) || tab == .liked {
                pane(SongsPane(tab: .liked, selection: $selLiked, headerSort: $sortLiked), on: tab == .liked)
            }
        }
        .clipped()
        }
    }

    private var currentSelection: Set<String> {
        switch tab {
        case .artists: return selArtists
        case .songs: return selSongs
        case .liked: return selLiked
        }
    }

    /// A pane kept alive while hidden: moved out of the (clipped) view, not hit-testable, not in the accessibility
    /// tree. Not `opacity(0)` or a zIndex flip: those make SwiftUI take the AppKit views (the track tables) out of the
    /// window or re-render their layers, redrawing every cell; tab switches cost ~45 ms that way, ~20 ms like this
    /// (debug build, SUMMIT_LIB_BENCH).
    private func pane<V: View>(_ v: V, on: Bool) -> some View {
        v.frame(minHeight: 0, maxHeight: .infinity)
            .offset(x: on ? 0 : 20_000).allowsHitTesting(on).accessibilityHidden(!on)
            .environment(\.detachedParked, !on)   // [aklists] its track table lives outside SwiftUI: hide it too
    }

    // MARK: header

    /// Tabs | filter | Play · Save as playlist · Shuffle. Narrow windows (under ~900 pt) drop the tab counts (they move
    /// into the tabs' tooltips) and show Save / Shuffle as icons, so nothing wraps or clips at the 760 pt minimum.
    private var header: some View {
        let narrow = headerWidth < 800          // ≈ a 900 pt window: tab counts move into tooltips
        let iconsOnly = headerWidth < 1060      // Save / Shuffle as icons
        let empty = isEmpty
        return HStack(spacing: Tokens.s3) {
            HStack(spacing: 2) {
                TabButton(title: L("artists"), count: library.artists.count, showCount: !narrow,
                          tip: Strings.libArtistsCount(library.artists.count), on: tab == .artists) {
                    if tab != .artists { router.go(.library, BrowseModel.Tab.artists.rawValue) }
                }
                TabButton(title: L("lib.songsTab", en: "Songs"), count: library.tracks.count, showCount: !narrow,
                          tip: L("nTracks", ["n": library.tracks.count.formatted()]), on: tab == .songs) {
                    if tab != .songs { router.go(.library, BrowseModel.Tab.songs.rawValue) }
                }
                TabButton(title: L("tab.liked"), count: library.liked.count, showCount: !narrow,
                          tip: L("nTracks", ["n": library.liked.count.formatted()]) + " · " + Strings.libDropLikeTip, on: tab == .liked) {
                    if tab != .liked { router.go(.liked) }
                }
                .onDrop(of: [TrackDrag.utType], isTargeted: nil) { providers in
                    TrackDrag.ids(from: providers) { ids in
                        let new = ids.filter { !library.isLiked($0) }
                        guard !new.isEmpty else { return }
                        // One undo step for the whole drop.
                        model.undoManager.beginUndoGrouping()
                        for id in new { library.setLiked(id, true) }
                        model.undoManager.endUndoGrouping()
                        model.toasts.show(Strings.libLikedN(new.count), undo: { model.undoManager.undo() })
                    }
                }
            }
            .fixedSize()
            Spacer(minLength: Tokens.s2)
            FlatSearchField(L("filterPh"), text: filterBinding, focus: $filterFocused)
                .uiAnchor("lib.filter")
                .frame(minWidth: 100, idealWidth: 220, maxWidth: 240)
                .onExitCommand { filterBinding.wrappedValue = ""; filterFocused = false }
                .tip(tab == .artists ? Strings.libFilterArtistsTip : Strings.libFilterTip)
            // [tagui] Tag / BPM filter (every tab) and the Tags column.
            TrackFilterButton(filter: Binding(get: { browse.trackFilter }, set: { browse.trackFilter = $0 }), compact: iconsOnly)
                .uiAnchor("lib.tagFilter")
            IconButton("tag", size: 12, active: browse.showTags, help: TagS.columnHelp) { browse.showTags.toggle() }
                .uiAnchor("lib.tagsColumn")
            TagPanelButton()   // [tagpanel]
            HStack(spacing: Tokens.s2) {
                FlatButton(L("playAllShort"), icon: "play.fill", kind: .primary) { actions.play(currentIDs(), label: queueLabel) }
                    .disabled(empty).tip(Strings.libPlayTip)
                FlatButton(iconsOnly ? "" : L("savePlaylist"), icon: "text.badge.plus", kind: .outline) {
                    let ids = currentIDs()
                    Task { await actions.saveAsPlaylist(ids, suggested: queueLabel) }
                }
                .disabled(empty).tip(iconsOnly ? L("savePlaylist") + " · " + Strings.libSaveTip : Strings.libSaveTip)
                FlatButton(iconsOnly ? "" : L("shuffleBtn"), icon: "shuffle") { actions.shuffle(currentIDs(), label: queueLabel) }
                    .disabled(empty).tip(iconsOnly ? L("shuffleBtn") + " · " + Strings.libShuffleTip : Strings.libShuffleTip)
            }
            .fixedSize()
        }
        .padding(.horizontal, Tokens.s4)
        .frame(height: 48)
        .background(GeometryReader { g in Color.clear.onAppear { headerWidth = g.size.width }.onChange(of: g.size.width) { _, w in headerWidth = w } })
    }

    private var queueLabel: String { LibraryQueue.label(tab) }

    private var filterBinding: Binding<String> {
        Binding(get: { liked ? browse.likedFilter : browse.filter },
                set: { if liked { browse.likedFilter = $0 } else { browse.filter = $0 } })
    }

    private var isEmpty: Bool {
        switch tab {
        case .artists: return browse.artist.flatMap { browse.artist(named: $0, in: library) } == nil
        case .songs, .liked: return LibraryQueue.indices(tab, library).isEmpty
        }
    }

    /// What Play / Shuffle play: the list on show, in its shown order.
    private func currentIDs() -> [String] {
        switch tab {
        case .artists:
            return browse.artist.flatMap { browse.artist(named: $0, in: library) }.map { library.tracks(indices: $0.tracks).map(\.id) } ?? []
        case .songs, .liked:
            let t = browse.list(tab, library).tracks
            let sort = tab == .songs ? sortSongs : sortLiked
            return (sort?.apply(t) ?? t).map(\.id)
        }
    }
}

/// The lists each tab shows, and their queue names.
@MainActor
enum LibraryQueue {
    static func label(_ tab: BrowseModel.Tab) -> String {
        switch tab {
        case .artists: return BrowseModel.shared.artist ?? L("artists")
        case .songs: return L("lib.songsTab", en: "Songs")
        case .liked: return L("tab.liked")
        }
    }

    static func indices(_ tab: BrowseModel.Tab, _ library: LibraryStore) -> [Int] { BrowseModel.shared.list(tab, library).indices }
}

/// Songs or Liked: summary line (count · duration, Save as playlist, sort), the track table, A–Z jump strip.
struct SongsPane: View {
    let tab: BrowseModel.Tab
    @Binding var selection: Set<String>
    @Binding var headerSort: TrackSort?
    @Environment(AppModel.self) private var model
    @Environment(LibraryStore.self) private var library
    @Environment(PlayerStore.self) private var player
    @Environment(Router.self) private var router
    @State private var reveal: String?

    private var browse: BrowseModel { BrowseModel.shared }
    private var actions: LibraryActions { LibraryActions(model: model) }

    var body: some View {
        @Bindable var browse = browse
        let listed = browse.listResult(tab, library)
        let tracks = listed.tracks
        let filtering = !(tab == .liked ? browse.likedFilter : browse.filter).isEmpty
        VStack(spacing: 0) {
            HStack(spacing: Tokens.s3) {
                Text(L("nTracks", ["n": tracks.count.formatted()]) + " · " + Track.format(seconds: Double(listed.seconds)))
                    .font(Typo.small).foregroundStyle(Tokens.muted).monospacedDigit()
                Spacer()
                if tab == .songs {
                    Segmented(selection: Binding(get: { browse.songSort }, set: { browse.songSort = $0; headerSort = nil; if $0 != .grouped { browse.trackFilter.group = nil } }),
                              options: BrowseModel.SongSort.allCases.map { ($0, $0.title) }, compact: true)
                        .tip(Strings.libSortTip)
                }
            }
            .padding(.horizontal, Tokens.s4).frame(height: 34)
            Hairline(color: Tokens.lineSoft)
            if tab == .songs && browse.songSort == .grouped {   // [tagui] the Grouped view's groups
                TagGroupStrip(filter: $browse.trackFilter)
                Hairline(color: Tokens.lineSoft)
            }
            if tracks.isEmpty {
                if tab == .liked && !filtering {
                    EmptyState(L("noLiked"), symbol: "heart", message: Strings.libNoLikedMsg,
                               actionTitle: L("lib.songsTab", en: "Songs")) { router.go(.library, BrowseModel.Tab.songs.rawValue) }
                } else {
                    EmptyState(L("noMatches"), symbol: "line.3.horizontal.decrease", message: Strings.libNoMatchMsg,
                               actionTitle: Strings.libClearFilter) {
                        if tab == .liked { browse.likedFilter = "" } else { browse.filter = "" }
                        browse.trackFilter = TrackFilter(mode: browse.trackFilter.mode)   // [tagui]
                    }
                }
            } else {
                HStack(spacing: 0) {
                    table(tracks)
                    // [perf100k] The plain A–Z Songs list carries its strip (computed with the list, off the main thread).
                    if headerSort == nil, let firsts = listed.firsts {
                        LetterStrip(firsts: firsts) { id in jump(to: id, in: tracks) }
                    }
                }
            }
            if selection.count > 1 { SelectionBar(ids: selectedInOrder(tracks), selection: $selection) }
        }
        .onChange(of: browse.filter) {
            guard !selection.isEmpty else { return }
            let rows = browse.rows(tab, tracks)
            selection = selection.filter { rows[$0] != nil }
        }
    }

    private func table(_ tracks: [Track]) -> some View {
        var cols: [TrackColumn] = [.index, .liked, .title, .artist, .album]
        if browse.showTags { cols.append(.tags) }   // [tagui]
        cols += [.bpm, .key, .time]
        if tab == .songs && browse.songSort == .added { cols.append(.added) }
        let name = "library.\(tab.rawValue)" + (cols.contains(.added) ? ".added" : "") + (cols.contains(.tags) ? ".tags" : "") 
        let label = LibraryQueue.label(tab)
        return TrackTable(tracks: tracks, columns: cols, selection: $selection, sort: $headerSort, playingID: player.currentID,
                          revealID: reveal, autosaveName: name,
                          onActivate: { t, list in actions.play(t, in: list, label: label) },
                          onToggleLike: { library.toggleLike($0.id) },
                          onDelete: tab == .liked ? { ids in unlike(ids) } : nil,   // Songs: Delete beeps (nothing to delete)
                          menu: { ids in actions.menu(ids) })
            .id(name)
    }

    /// [perf100k] The selected ids in the list's order, from the list's row map (not a scan of every row).
    private func selectedInOrder(_ tracks: [Track]) -> [String] {
        let rows = browse.rows(tab, tracks)
        return selection.compactMap { id in rows[id].map { ($0, id) } }.sorted { $0.0 < $1.0 }.map(\.1)
    }

    /// Liked › Delete: unlike the selected songs, as one undo step, with a toast that undoes it.
    private func unlike(_ ids: Set<String>) {
        let gone = ids.filter { library.isLiked($0) }
        guard !gone.isEmpty else { return }
        let um = model.undoManager
        um.beginUndoGrouping()
        for id in gone { library.setLiked(id, false) }
        um.endUndoGrouping()
        um.setActionName(Strings.libUnlike)
        selection = []
        model.toasts.show(Strings.libUnlikedN(gone.count), undo: { um.undo() })
    }

    /// Bring a row to the top of the table: reveal it, then a row a screen further down.
    private func jump(to id: String, in tracks: [Track]) {
        guard let k = tracks.firstIndex(where: { $0.id == id }) else { return }
        reveal = id
        let below = tracks[min(k + 18, tracks.count - 1)].id
        DispatchQueue.main.async { reveal = below }
    }
}

// MARK: - pieces

/// A header tab: label + live count, sign-blue underline when on. Never wraps; narrow windows hide the count
/// (it stays in the tooltip).
struct TabButton: View {
    let title: String
    let count: Int
    var showCount = true
    var tip: String? = nil
    let on: Bool
    let action: () -> Void
    @State private var hover = false
    var body: some View {
        Button(action: action) {
            HStack(spacing: 6) {
                Text(title).font(Typo.label(11.5)).textCase(.uppercase).tracking(1.4).lineLimit(1).fixedSize()
                if showCount {
                    Text(count.formatted()).font(Typo.mono(10.5)).foregroundStyle(on ? Tokens.tube : Tokens.faint).lineLimit(1).fixedSize()
                }
            }
            .foregroundStyle(on ? Tokens.hi : hover ? Tokens.text : Tokens.muted)
            .padding(.horizontal, 10).frame(height: 48)
            .overlay(alignment: .bottom) { if on { Rectangle().fill(Tokens.sign).frame(height: 2).shadow(color: Tokens.sign, radius: 4) } }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .fixedSize()
        .onHover { hover = $0 }
        .animation(Tokens.quick, value: on)
        .tip(tip ?? title)
    }
}

/// A–Z jump strip beside the A–Z song list (the web's letter separator rows, made clickable). Short windows show
/// every other (or every third…) letter so the strip never pushes the pane taller than the window.
struct LetterStrip: View {
    let firsts: [(String, Int)]
    let jump: (String) -> Void
    @Environment(LibraryStore.self) private var library
    var body: some View {
        return GeometryReader { g in
            let fit = max(1, Int((g.size.height - 8) / 16))
            let step = max(1, Int((Double(firsts.count) / Double(fit)).rounded(.up)))
            let shown = firsts.enumerated().filter { $0.offset % step == 0 }.map(\.element)
            VStack(spacing: 0) {
                ForEach(shown, id: \.0) { l, i in
                    Button { if let t = library.track(at: i) { jump(t.id) } } label: {
                        Text(l).font(Typo.label(9.5)).foregroundStyle(Tokens.muted)
                            .frame(width: 18, height: 16).contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .tip(Strings.libJumpTip)
                }
            }
            .frame(width: 18, height: g.size.height)
        }
        .frame(width: 18)
        .frame(minHeight: 0, maxHeight: .infinity)
        .padding(.vertical, Tokens.s1)
        .overlay(alignment: .leading) { Hairline(.vertical, color: Tokens.lineSoft) }
    }
}

/// Shown when several rows are selected: count, play, add to playlist, clear (Esc).
struct SelectionBar: View {
    let ids: [String]
    @Binding var selection: Set<String>
    @Environment(AppModel.self) private var model
    var body: some View {
        VStack(spacing: 0) {
            Hairline()
            HStack(spacing: Tokens.s3) {
                Text(L("nSelected", ["n": ids.count.formatted()])).font(Typo.label(11)).textCase(.uppercase).tracking(1.2).foregroundStyle(Tokens.tube)
                Spacer()
                FlatButton(Strings.libSelPlay, icon: "play.fill", compact: true) { LibraryActions(model: model).play(ids) }
                FlatButton(L("tag.selTag", en: "Tag…"), icon: "tag", compact: true) { TagsUI.shared.openPalette(ids) }   // [tagui]
                    .tip(L("tag.selTagTip", en: "Add or remove tags on these tracks"), key: "⌘T")
                Menu {
                    LazyMenuItems { LibraryActions(model: model).addToPlaylistItems(ids) }
                } label: {
                    Text(L("ctx.addpl"))
                }
                .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
                .buttonStyle(FlatButtonStyle(.primary, compact: true))
                FlatButton(L("clearSel"), kind: .ghost, compact: true) { selection = [] }
                    .screenShortcut(.cancelAction).tip(L("clearSel"), key: "Esc")   // [fixedlayout] not while hidden
            }
            .padding(.horizontal, Tokens.s4).frame(height: 38)
        }
        .transition(.move(edge: .bottom).combined(with: .opacity))
    }
}


/// [tagui] "More like <track>": the Songs list is ranked by sound; × goes back to the whole list.
struct MoreLikeBar: View {
    let seed: String
    @Environment(LibraryStore.self) private var library
    var body: some View {
        HStack(spacing: Tokens.s2) {
            Image(systemName: "square.stack.3d.down.right").font(.system(size: 10)).foregroundStyle(Tokens.sign)
            Text(L("tag.moreLikeBar", en: "More like “{t}”: the tracks sharing the most tags with it first",
                   ["t": library.track(id: seed)?.title ?? ""]))
                .font(Typo.small).foregroundStyle(Tokens.muted).lineLimit(1).truncationMode(.tail)
            Spacer(minLength: 0)
            FlatButton(L("tag.moreLikeClose", en: "Show All"), kind: .ghost, compact: true) { BrowseModel.shared.likeSeed = nil }
                .uiAnchor("lib.moreLike.close")
        }
        .padding(.horizontal, Tokens.s4).frame(height: 30)
    }
}
