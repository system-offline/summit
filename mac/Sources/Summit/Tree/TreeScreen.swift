import AppKit
import SummitKit
import SummitUI
import SwiftUI

/// Tree mode: grow a playlist by walking "sounds like". Left: start from a song + outline. Centre: the tree
/// (pan / zoom stage). Right: the playlist you're building. Route param "plant:<track id>" plants a new tree.
struct TreeScreen: View {
    @Environment(AppModel.self) private var model
    @Environment(LibraryStore.self) private var library
    @Environment(PlaylistStore.self) private var store
    @Environment(Router.self) private var router
    @AppStorage("summit.tree.outline") private var outlineWidth: Double = 250
    @AppStorage("summit.tree.pl") private var plWidth: Double = 340
    /// Narrow windows: is the playlist column shown (toggled from the stage's bar)?
    @AppStorage("summit.tree.plOpen") private var plOpen = false
    @State private var tree = TreeModel.shared

    /// Below this content width (≈ an 1100 pt window) the playlist column collapses to a toggle: the tree is the point.
    static let narrowWidth: CGFloat = 900

    var body: some View {
        GeometryReader { geo in
            // Keep the stage usable in small windows: side panes give way first.
            let W = geo.size.width
            let narrow = W < Self.narrowWidth
            let showPl = !narrow || plOpen
            let ow = min(min(max(outlineWidth, 180), 520), max(170, W * (narrow ? 0.24 : 0.26)))
            let pw = min(min(max(plWidth, 260), 640), max(220, W * 0.3))
            HStack(spacing: 0) {
                TreeOutline().frame(width: ow)
                PLPaneDivider(width: $outlineWidth, range: 180...520, defaultWidth: 250)
                TreeStage(playlistToggle: narrow ? $plOpen : nil).frame(maxWidth: .infinity, maxHeight: .infinity)
                if showPl {
                    PLPaneDivider(width: $plWidth, range: 260...640, defaultWidth: 340, leftPane: false)
                    TreePlaylistPane().frame(width: pw)
                        .transition(.move(edge: .trailing).combined(with: .opacity))
                }
            }
            .animation(Tokens.smooth, value: showPl)
        }
        .onScreenShown {   // [fixedlayout] kept alive: every revisit
            PlaylistsLookup.store = store
            tree.sync(with: library)
            consumeParam()
        }
        .onChange(of: library.revision) { tree.sync(with: library) }
        .onChange(of: router.route) { consumeParam() }
    }

    func consumeParam() {
        // "track:<index>" (the shell's convention) or "plant:<track id>".
        guard router.screen == .tree, let p = router.route.param else { return }
        let id: String
        if p.hasPrefix("track:"), let i = Int(p.dropFirst(6)), let t = library.track(at: i) { id = t.id }
        else if p.hasPrefix("plant:") { id = String(p.dropFirst(6)) }
        else { return }
        router.replaceParam(nil)
        tree.plant(id, library: library, api: model.api, toasts: model.toasts)
    }
}

// MARK: - helpers shared by the panes

@MainActor
enum TreeColors {
    /// Sub-cluster colour of a track in the default space (follows re-layouts).
    static func color(_ i: Int, _ library: LibraryStore) -> Color {
        guard let s = library.spaces[library.defaultSpace], s.c.indices.contains(i) else { return Tokens.faint }
        return Tokens.paletteColor(s.c[i])
    }
}

// MARK: - left: seed search + outline

struct TreeOutline: View {
    @Environment(AppModel.self) private var model
    @Environment(LibraryStore.self) private var library
    @Environment(PlaylistStore.self) private var store
    @Environment(PlayerStore.self) private var player
    @Environment(ToastCenter.self) private var toasts
    @Environment(Router.self) private var router
    @State private var tree = TreeModel.shared
    @State private var query = ""
    @State private var results: [Track] = []
    @State private var searchFocus = SearchFocus()   // [aksearch] NativeSearchField

    var body: some View {
        let inPl = Set(tree.state.plId.flatMap { store.playlist($0)?.ids } ?? [])
        let rows = tree.state.visible()
        VStack(alignment: .leading, spacing: 0) {
            VStack(alignment: .leading, spacing: Tokens.s2) {
                Text(L("treeSeed")).labelStyle(10, color: Tokens.muted, tracking: 1.6)
                NativeSearchField(L("treeSeedPh"), text: $query, focus: searchFocus, onSubmit: {
                    if let t = results.first { plant(t.id) }
                }, onEscape: { query = "" })
                if !query.isEmpty { resultsList }
                // Same style for both, always one row: icons only (with tooltips) when the column is narrow.
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: Tokens.s2) { nowPlaying(labels: true); clearButton(labels: true) }
                    HStack(spacing: Tokens.s2) { nowPlaying(labels: false); clearButton(labels: false) }
                }
            }
            .padding(Tokens.s3)
            Hairline()
            if rows.isEmpty {
                Text(L("treeOutlineEmpty")).font(Typo.small).foregroundStyle(Tokens.faint)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                ScrollViewReader { proxy in
                    ScrollView {
                        LazyVStack(alignment: .leading, spacing: 0) {
                            ForEach(rows, id: \.id) { n in outlineRow(n, inPl: inPl).id(n.id) }
                        }
                        .padding(.vertical, Tokens.s1)
                    }
                    .onChange(of: tree.state.focus) { _, f in if let f { withAnimation { proxy.scrollTo(f) } } }
                }
            }
        }
        .background(Tokens.panel)
        .task(id: query) { await search() }
    }

    func nowPlaying(labels: Bool) -> some View {
        let title = L("treeNowPlaying").replacingOccurrences(of: "＋", with: "").trimmingCharacters(in: .whitespaces)
        return FlatButton(labels ? title : "", icon: "plus", kind: .outline, compact: true) {
            if let id = player.currentID { plant(id) } else { toasts.show(L("treeNothingPlaying")) }
        }
        .fixedSize()
        .tip(title)
    }

    func clearButton(labels: Bool) -> some View {
        FlatButton(labels ? L("treeClear") : "", icon: "xmark", kind: .outline, compact: true) { tree.clear(toasts: toasts) }
            .fixedSize()
            .disabled(tree.state.isEmpty)
            .tip(L("treeClear") + " · " + L("treeClearConfirm"))
    }

    var resultsList: some View {
        VStack(alignment: .leading, spacing: 0) {
            if results.isEmpty {
                Text(PLS.treeNoResults).font(Typo.small).foregroundStyle(Tokens.faint).padding(Tokens.s2)
            }
            ForEach(results.prefix(15)) { t in
                Button { plant(t.id) } label: {
                    HStack(spacing: 6) {
                        Circle().fill(TreeColors.color(t.index, library)).frame(width: 6, height: 6)
                        Text("\(t.title) · \(t.artist)").font(Typo.body(11.5)).lineLimit(1)
                        Spacer(minLength: 2)
                        if let b = t.bpm { Text("\(b)").font(Typo.mono(10)).foregroundStyle(Tokens.faint) }
                    }
                    .padding(.horizontal, Tokens.s2).frame(height: 24).contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            }
        }
        .background(Tokens.menuBg)
        .overlay(Rectangle().strokeBorder(Tokens.line, lineWidth: 1))
    }

    /// Instant local matches, then the server's (name + vibe) when it answers; stale answers are dropped.
    func search() async {
        let q = query.trimmingCharacters(in: .whitespaces)
        guard !q.isEmpty else { results = []; return }
        results = Array(library.tracks(indices: Array(library.filter(q).prefix(15))))
        try? await Task.sleep(for: .milliseconds(220))
        guard !Task.isCancelled else { return }
        if let hits = try? await library.search(q, mode: .both, limit: 15), !Task.isCancelled, query.trimmingCharacters(in: .whitespaces) == q {
            let t = library.tracks(indices: hits.map(\.i))
            if !t.isEmpty { results = t }
        }
    }

    func plant(_ id: String) {
        query = ""; results = []; searchFocus.resign()
        tree.plant(id, library: library, api: model.api, toasts: toasts)
    }

    func outlineRow(_ n: TreeNode, inPl: Set<String>) -> some View {
        let t = library.track(id: n.tid)
        let on = tree.state.focus == n.id
        let added = inPl.contains(n.tid)
        return HStack(spacing: 5) {
            Text(n.kids.isEmpty ? "·" : n.open ? "▾" : "▸").font(Typo.mono(10)).foregroundStyle(Tokens.faint).frame(width: 10)
            Circle().fill(TreeColors.color(n.i, library)).frame(width: 6, height: 6)
            Text("\(t?.title ?? "?") · \(t?.artist ?? "")").font(Typo.body(11.5)).lineLimit(1)
                .foregroundStyle(added ? Tokens.faint : on ? Tokens.hi : Tokens.text)
            Spacer(minLength: 2)
            if added { Image(systemName: "checkmark").font(.system(size: 9, weight: .bold)).foregroundStyle(Tokens.green) }
        }
        .padding(.leading, Tokens.s2 + CGFloat(n.depth) * 14).padding(.trailing, Tokens.s2)
        .frame(height: 24)
        .background(on ? Tokens.sign.opacity(0.16) : .clear)
        .contentShape(Rectangle())
        .onTapGesture(count: 2) { router.go(.map, "track:\(n.i)") }
        .simultaneousGesture(TapGesture().onEnded { tree.state.focus = n.id; tree.centre(n.id) })
        .help(L("treeJumpTip"))
    }
}

// MARK: - right: the playlist being built

struct TreePlaylistPane: View {
    @Environment(AppModel.self) private var model
    @Environment(LibraryStore.self) private var library
    @Environment(PlaylistStore.self) private var store
    @Environment(PlayerStore.self) private var player
    @Environment(ToastCenter.self) private var toasts
    @State private var tree = TreeModel.shared
    @State private var selection = Set<String>()
    @State private var targeted = false
    @State private var tagFilter = TrackFilter()

    var body: some View {
        let p = tree.state.plId.flatMap { store.playlist($0) }
        let rawTracks = p.map { library.tracks(ids: $0.ids) } ?? []
        let tracks = tagFilter.isActive ? model.tags.filter(rawTracks, tagFilter) : rawTracks
        let playIDs = tagFilter.isActive ? tracks.map(\.id) : (p?.ids ?? [])
        VStack(alignment: .leading, spacing: 0) {
            VStack(alignment: .leading, spacing: Tokens.s2) {
                HStack {
                    Text(L("treePlaylist")).labelStyle(10, color: Tokens.muted, tracking: 1.6)
                    Spacer()
                    TrackFilterButton(filter: $tagFilter, compact: true)
                }
                picker(p)
                if let p {
                    let st = PlaylistLogic.stats(tracks)
                    HStack(spacing: Tokens.s2) {
                        Text(PLS.nTracks(st.count))
                        if st.seconds > 0 { Text(PlaylistLogic.duration(st.seconds)) }
                        if let b = tracks.compactMap(\.bpm).min(), let c = tracks.compactMap(\.bpm).max() { Text("\(b)–\(c) BPM") }
                        Spacer()
                        ViewThatFits(in: .horizontal) {
                            FlatButton(PLS.play, icon: "play.fill", kind: .primary, compact: true) {
                                player.play(ids: playIDs, startAt: 0, label: p.name)
                            }.fixedSize()
                            IconButton("play.fill", size: 11, help: L("playAll")) { player.play(ids: playIDs, startAt: 0, label: p.name) }
                        }
                        .disabled(playIDs.isEmpty).tip(L("playAll"))
                    }
                    .font(Typo.mono(10.5)).foregroundStyle(Tokens.muted)
                }
            }
            .padding(Tokens.s3)
            Hairline()
            if tagFilter.isActive {
                TrackFilterChips(filter: $tagFilter)
                Hairline(color: Tokens.lineSoft)
            }
            Group {
                if p == nil {
                    note(L("treeNoPl"))
                } else if rawTracks.isEmpty {
                    note(L("treePlEmpty"))
                } else if let p {
                    table(p, tracks)
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(targeted ? Tokens.sign.opacity(0.08) : .clear)
            .overlay(Rectangle().strokeBorder(targeted ? Tokens.sign : .clear, lineWidth: 1))
            .onDrop(of: [TrackDrag.utType], delegate: PLDrop(targeted: $targeted, accepts: { $0.hasTracks && (p == nil || rawTracks.isEmpty) },
                                                            perform: { info in info.trackIDs { ids in add(ids) } }))
        }
        .background(Tokens.panel)
        .onChange(of: selection) { _, s in
            // Clicking a row that's in the tree finds it there.
            guard s.count == 1, let id = s.first, let n = tree.state.visible().first(where: { $0.tid == id }) else { return }
            tree.state.focus = n.id
            tree.centre(n.id, minScale: tree.state.cam.s)
        }
    }

    func note(_ s: String) -> some View {
        VStack(spacing: Tokens.s2) {
            Image(systemName: "arrow.down.circle").font(.system(size: 26, weight: .light)).foregroundStyle(targeted ? Tokens.sign : Tokens.faint)
            Text(s).font(Typo.body(11.5)).foregroundStyle(Tokens.muted).multilineTextAlignment(.center)
        }
        .padding(Tokens.s4)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    func picker(_ p: Playlist?) -> some View {
        Button {
            var items: [TrackMenuItem] = [.action(PLS.treeNewPlaylist, symbol: "plus") { Task { await newPlaylist([]) } }, .divider]
            items += Self.pickerItems(store, folder: nil)
            PopupMenu.show(items)
        } label: {
            HStack {
                Text(p.map { PlaylistActions.label($0, store) } ?? L("treePickPl")).lineLimit(1).truncationMode(.middle)
                Spacer(minLength: 0)
                Image(systemName: "chevron.up.chevron.down").font(.system(size: 9))
            }
            .font(Typo.body(12)).foregroundStyle(p == nil ? Tokens.muted : Tokens.text)
            .padding(.horizontal, Tokens.s2).frame(height: 26)
            .overlay(RoundedRectangle(cornerRadius: Tokens.radius).strokeBorder(Tokens.line))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .tip(L("treePickPl"))
    }

    /// Every editable playlist, nested by folder, for the target picker.
    static func pickerItems(_ store: PlaylistStore, folder: Int?) -> [TrackMenuItem] {
        var out: [TrackMenuItem] = []
        for f in store.folders(in: folder) {
            let sub = pickerItems(store, folder: f.id)
            if !sub.isEmpty { out.append(.submenu(f.name, symbol: "folder", sub)) }
        }
        let cur = TreeModel.shared.state.plId
        for p in store.playlists(in: folder) where p.kind == "playlist" {
            out.append(.action("\(p.name)  (\(p.ids.count))", symbol: p.id == cur ? "checkmark" : nil) { TreeModel.shared.state.plId = p.id })
        }
        return out
    }

    func table(_ p: Playlist, _ tracks: [Track]) -> some View {
        let visible: (String) -> Bool = { library.index(of: $0) != nil }
        return TrackTable(
            tracks: tracks, columns: [.index, .title, .artist, .bpm, .liked],
            selection: $selection, playingID: player.currentID, autosaveName: "tree.playlist",
            onActivate: { t, list in player.play(ids: list.map(\.id), startAt: list.firstIndex(where: { $0.id == t.id }) ?? 0, label: p.name) },
            onToggleLike: { library.toggleLike($0.id) },
            onDelete: { ids in store.remove(trackIDs: ids, from: p.id); selection = [] },
            menu: { ids in model.trackMenu(ids, extra: [
                .action(PLS.removeFromPlaylist, symbol: "minus.circle") { store.remove(trackIDs: Set(ids), from: p.id) },
            ]) },
            onReorder: tagFilter.isActive ? nil : { from, to in
                guard let cur = store.playlist(p.id) else { return }
                store.setTracks(p.id, PlaylistLogic.reorder(cur.ids, visible: visible, positions: from, to: to), action: "Reorder Playlist")
            },
            onDropIDs: tagFilter.isActive ? nil : { ids, row in
                guard let cur = store.playlist(p.id) else { return }
                if ids.count == 1 {
                    store.setTracks(p.id, PlaylistLogic.place(ids[0], in: cur.ids, visible: visible, at: row), action: "Add to Playlist")
                } else if let new = PlaylistLogic.insert(ids, into: cur.ids, visible: visible, at: row) {
                    store.setTracks(p.id, new, action: "Add to Playlist")
                }
            })
    }

    func add(_ ids: [String]) {
        if let pid = tree.state.plId, store.playlist(pid) != nil {
            PlaylistActions.add(ids, to: pid, store: store, toasts: toasts)
        } else {
            Task { await newPlaylist(ids) }
        }
    }

    func newPlaylist(_ ids: [String]) async {
        if let id = await PlaylistActions.newPlaylist(model, ids: ids, open: false) { tree.state.plId = id }
    }
}

// MARK: - tree actions used by cards + keys

@MainActor
enum TreeActions {
    /// ＋ / ✓ on a card: add to the chosen playlist (or start a new one), or take it out again.
    static func toggleAdd(_ n: TreeNode, model: AppModel) {
        let tree = TreeModel.shared, store = model.playlists
        if let pid = tree.state.plId, let p = store.playlist(pid) {
            if p.ids.contains(n.tid) { store.remove(trackIDs: [n.tid], from: pid) }
            else { store.add([n.tid], to: pid) }
        } else {
            Task {
                if let id = await PlaylistActions.newPlaylist(model, ids: [n.tid], open: false) { tree.state.plId = id }
            }
        }
    }

    /// Click on a card: focus it and play it with its level as the queue.
    static func play(_ n: TreeNode, model: AppModel) {
        let tree = TreeModel.shared
        tree.state.focus = n.id
        let sib = tree.state.siblings(n.id).compactMap { tree.state.nodes[$0]?.tid }
        let label = n.parent.flatMap { tree.state.nodes[$0] }.flatMap { model.library.track(id: $0.tid) }.map { PLS.treeSimilarTo($0.title) } ?? PLS.treeLevel
        model.player.play(ids: sib, startAt: sib.firstIndex(of: n.tid) ?? 0, label: label)
    }
}
