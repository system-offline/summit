import AppKit
import SummitKit
import SummitUI
import SwiftUI

/// What the right pane shows: a Summit playlist or one of rekordbox's (read only).
struct ShownPlaylist {
    var key: String
    var name: String
    var ids: [String]
    var summit: Playlist?
    var rb: RBPlaylist?
    var mirror: PlaylistLogic.Mirror?
    var editable: Bool { summit?.kind == "playlist" }
    var isFlow: Bool { summit?.kind == "flow" }
}

/// The right pane: cover, kicker, inline-renamable title, stats, actions, hints, the track table (reorder by drag,
/// drop songs in, Delete removes, right-click menu) and the "Songs that fit" drawer for building the playlist.
struct PlaylistDetail: View {
    let shown: ShownPlaylist
    @Environment(AppModel.self) private var model
    @Environment(LibraryStore.self) private var library
    @Environment(PlaylistStore.self) private var store
    @Environment(PlayerStore.self) private var player
    @Environment(ToastCenter.self) private var toasts
    @Environment(Router.self) private var router
    @State private var ui = PlaylistsUI.shared
    @State private var selection = Set<String>()
    @State private var sort: TrackSort?
    @State private var emptyTargeted = false
    @State private var smart = SmartEditorModel.shared   // [library]
    @State private var practiceMode = PracticeMode.shared.enabled

    /// [library] While its rules are being edited, a smart playlist shows what the draft matches.
    var editingSmart: Bool { smart.isEditing(shown.summit?.id) }
    var shownIDs: [String] { editingSmart ? (smart.preview?.ids ?? shown.ids) : shown.ids }
    var isSmart: Bool { shown.summit?.isSmart == true }

    var body: some View {
        let tracks = library.tracks(ids: shownIDs)
        let offMap = shownIDs.count - tracks.count
        TagPanelSplit(ids: Array(selection)) {   // [tagpanel]
        GeometryReader { geo in
        let short = geo.size.height < 620
        VStack(spacing: 0) {
            header(tracks)
            if editingSmart {   // [library]
                Hairline()
                SmartRuleEditor(m: smart, short: short).fixedSize(horizontal: false, vertical: true)
            } else {
                hints(offMap: offMap, short: short)
            }
            Hairline()
            if isSmart && tracks.isEmpty {
                EmptyState(SmartS.emptyTitle, symbol: "line.3.horizontal.decrease.circle", message: SmartS.emptyHow,
                           actionTitle: editingSmart ? nil : SmartS.editRules) { if let p = shown.summit { smart.open(p, app: model) } }
            } else if shown.ids.isEmpty || tracks.isEmpty && offMap == 0 {
                emptyDrop
            } else {
                table(tracks)
                if !selection.isEmpty { selectionBar(tracks) }
                footer
            }
            if shown.editable && ui.buildOpen, let p = shown.summit {
                Hairline()
                // Short windows: the drawer gives the table room (it never takes more than a third).
                PLBuildDrawer(playlist: p, compact: short).frame(height: short ? 150 : min(214, geo.size.height / 3))
            }
        }
        }
        }
        .onChange(of: shown.key) {
            selection = []; sort = nil
            if smart.playlistID != nil && !editingSmart { smart.close() }   // [library]
        }
        .onChange(of: selection) { if editingSmart { smart.explain(selection.count == 1 ? selection.first : nil) } }
        .task(id: shown.key) {
            guard isSmart else { return }
            await store.refreshSmart()
            // Snapshots: SUMMIT_SNAPSHOT_SMART=edit opens the rule editor, =why also selects the first match.
            if let mode = ProcessInfo.processInfo.environment["SUMMIT_SNAPSHOT_SMART"], let p = shown.summit {
                smart.open(p, app: model)
                if mode == "why" {
                    try? await Task.sleep(for: .milliseconds(400))
                    if let first = smart.preview?.ids.dropFirst(2).first { selection = [first] }
                }
            }
        }
        .onExitCommand { selection = [] }
        .onReceive(NotificationCenter.default.publisher(for: PracticeMode.changedNotification)) { _ in
            practiceMode = PracticeMode.shared.enabled
        }
    }

    static func maskBPM(in text: String) -> String {
        text.replacingOccurrences(of: #"BPM\s+(?:[≥≤]\s*)?\d+(?:\.\d+)?(?:–\d+(?:\.\d+)?)?"#,
                                    with: "BPM \(PracticeMode.placeholder)", options: .regularExpression)
    }

    // MARK: header

    func header(_ tracks: [Track]) -> some View {
        let st = PlaylistLogic.stats(tracks)
        return HStack(alignment: .top, spacing: Tokens.s4) {
            PLCoverMosaic(ids: shown.ids, size: 92)
            VStack(alignment: .leading, spacing: 6) {
                Text(kicker).labelStyle(10, color: Tokens.faint, tracking: 1.6).lineLimit(1)
                HStack(spacing: Tokens.s2) {
                    if let p = shown.summit, ui.renaming == .playlist(p.id) {
                        PLInlineName(initial: p.name) { store.rename(p.id, to: $0) } done: { ui.renaming = nil }
                            .frame(maxWidth: 420)
                    } else {
                        Text(shown.name).titleStyle(19).lineLimit(1).truncationMode(.tail)
                            .onTapGesture(count: 2) { if let p = shown.summit { ui.renaming = .playlist(p.id) } }
                        if let p = shown.summit {
                            IconButton("pencil", size: 11, help: PLS.rename) { ui.renaming = .playlist(p.id) }
                        } else {
                            Image(systemName: "lock").font(.system(size: 10)).foregroundStyle(Tokens.faint).help(PLS.readOnly)
                        }
                    }
                }
                HStack(spacing: Tokens.s3) {
                    Text(PLS.nTracks(st.count))
                    if st.seconds > 0 { Text(PlaylistLogic.duration(st.seconds)) }
                    if let b = st.bpm { Text(practiceMode ? "\(PracticeMode.placeholder) BPM" : (b.lowerBound == b.upperBound ? "\(b.lowerBound) BPM" : "\(b.lowerBound)–\(b.upperBound) BPM")) }
                }
                .font(Typo.mono(11)).foregroundStyle(Tokens.muted)
                actions(tracks).padding(.top, 2)
            }
            Spacer(minLength: Tokens.s6)
            TagPanelButton()   // [tagpanel]
            if let p = shown.summit { moreMenu(p) }
        }
        .padding(.horizontal, Tokens.s4).padding(.vertical, Tokens.s3)
    }

    var kicker: String {
        if let rb = shown.rb { return ([PLS.kickerRB] + rb.folders).joined(separator: " › ") }
        var path = store.path(of: shown.summit?.folder)
        // The mirror's root folder reads "rekordbox (mirror)" here too.
        if let m = PlaylistsUI.shared.mirrorState(library), let root = m.root, let f = store.folder(root),
           PlaylistLogic.ancestors(of: shown.summit?.folder, folders: store.folders).last == root, !path.isEmpty, path[0] == f.name {
            path[0] = Strings.mirrorFolderName
        }
        let k = path.isEmpty ? L("topLevelShort") : path.joined(separator: " › ")
        if isSmart { return SmartS.kicker + " · " + k }   // [library]
        return shown.isFlow ? k + " · flow" : k
    }

    /// The action row: full labels when there's room, icons (with tooltips) when the window is narrow.
    func actions(_ tracks: [Track]) -> some View {
        ViewThatFits(in: .horizontal) {
            actionRow(tracks, labels: true)
            actionRow(tracks, labels: false)
        }
    }

    func act(_ title: String, _ icon: String, _ kind: FlatKind = .outline, active: Bool = false, labels: Bool,
             tip: String? = nil, _ run: @escaping () -> Void) -> some View {
        Button(action: run) {
            if labels { Label(title, systemImage: icon) } else { Image(systemName: icon) }
        }
        .buttonStyle(FlatButtonStyle(kind, active: active, compact: true))
        .fixedSize()
        .tip(tip ?? title)
    }

    func actionRow(_ tracks: [Track], labels: Bool) -> some View {
        let ids = tracks.map(\.id)
        return HStack(spacing: Tokens.s2) {
            act(PLS.play, "play.fill", .primary, labels: labels) { player.play(ids: shown.ids, startAt: 0, label: shown.name) }
                .disabled(shown.ids.isEmpty)
            act(PLS.shuffle, "shuffle", .ghost, labels: labels) {
                player.play(ids: shown.ids.shuffled(), startAt: 0, label: PLS.shuffled(shown.name))
            }
            .disabled(shown.ids.count < 2)
            act(PLS.mixInPerform, "headphones", .outline, labels: labels, tip: PLS.mixInPerformTip) {
                PlaylistActions.mixInPerform(shown, router: router)
            }
            .disabled(shown.ids.isEmpty)
            act(PLS.showOnMap, "circle.hexagongrid", .ghost, labels: labels) {
                router.go(.map, shown.summit.map { "playlist:\($0.id)" } ?? "ids:" + ids.joined(separator: ","))
            }
            .disabled(ids.isEmpty)
            PlaylistsAddButton(ids: shown.ids, title: labels ? PLS.addAll : "", kind: .ghost, exclude: shown.summit?.id)
                .tip(PLS.addAll)
            if let p = shown.summit {
                if model.syncAvailable {
                    act(PLS.sendToDevice, "arrow.triangle.2.circlepath", .ghost, labels: labels, tip: L("sendToDeviceTip")) {
                        router.go(.sync, "playlist:\(p.id)")
                    }
                }
                if p.isSmart {   // [library]
                    act(SmartS.editRules, "line.3.horizontal.decrease.circle", .outline, active: editingSmart, labels: labels, tip: SmartS.editRulesTip) {
                        if editingSmart { smart.close() } else { smart.open(p, app: model) }
                    }
                    .uiAnchor("smart.edit")
                    act(SmartS.convert, "square.on.square", .ghost, labels: labels, tip: SmartS.convertTip) {
                        Task { if let n = await store.snapshot(p.id) { router.go(.playlists, String(n)) } }
                    }
                    .disabled(p.ids.isEmpty)
                }
                if p.kind == "playlist" {
                    act(PLS.build, "sparkles", .ghost, active: ui.buildOpen, labels: labels, tip: ui.buildOpen ? PLS.buildHide : PLS.buildTip) {
                        withAnimation(Tokens.smooth) { ui.buildOpen.toggle() }
                    }
                }
            }
        }
    }

    /// "…" at the far right of the header: Rename, Delete (undoable). Kept out of the action row so a stray click
    /// never lands on Delete.
    func moreMenu(_ p: Playlist) -> some View {
        IconButton("ellipsis", size: 13, help: PLS.moreTip) {
            PopupMenu.show([
                .action(PLS.rename, symbol: "pencil") { ui.renaming = .playlist(p.id) },
            ] + (p.isSmart ? [   // [library]
                .action(SmartS.editRules, symbol: "line.3.horizontal.decrease.circle") { smart.open(p, app: model) },
                .action(SmartS.convert, symbol: "square.on.square") { Task { if let n = await store.snapshot(p.id) { router.go(.playlists, String(n)) } } },
            ] : []) + [
                .divider,
                .action(PLS.deletePlaylist, symbol: "trash") { store.delete(p.id) },
            ])
        }
        .padding(.top, 2)
    }

    // MARK: hints

    @ViewBuilder func hints(offMap: Int, short: Bool) -> some View {
        let lines: [String] = {
            var out: [String] = []
            if let rb = shown.rb { out.append(L("rbPlHint", ["n": rb.ids.count.formatted(), "t": rb.total.formatted()])) }
            if let m = shown.mirror {
                if m.following { out.append(L("rbMirrorHint", ["n": shown.ids.count.formatted(), "t": (m.total ?? shown.ids.count).formatted()])) }
                else { out.append(L("rbMirrorChanged", ["x": m.path.joined(separator: " › ")]) + (m.rbID == nil ? L("rbMirrorGone") : "")) }
            }
            if offMap > 0 { out.append(L("plOffMap", ["n": offMap.formatted()])) }
            if let p = shown.summit, p.isSmart {   // [library] the rules as a sentence, and what smart means
                let sentence = p.smartRules.sentence(title: { library.track(id: $0)?.title })
                out.insert(practiceMode ? Self.maskBPM(in: sentence) : sentence, at: 0)
                out.append(SmartS.hint)
            }
            return out
        }()
        if !lines.isEmpty {
            VStack(alignment: .leading, spacing: 4) {
                ForEach(lines, id: \.self) { l in
                    HStack(alignment: .top, spacing: 6) {
                        Image(systemName: "info.circle").font(.system(size: 10)).foregroundStyle(Tokens.cyan).padding(.top, 1)
                        Text(l).font(Typo.body(11)).foregroundStyle(Tokens.muted)
                            .lineLimit(short ? 2 : nil).truncationMode(.tail)
                            .fixedSize(horizontal: false, vertical: true)
                            .help(l)
                    }
                }
            }
            .padding(.horizontal, Tokens.s4).padding(.bottom, Tokens.s3)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    // MARK: table

    func table(_ tracks: [Track]) -> some View {
        let pid = shown.summit?.id
        let editable = shown.editable
        let visible: (String) -> Bool = { library.index(of: $0) != nil }
        return TrackTable(
            tracks: tracks, columns: [.index, .liked, .title, .artist, .bpm, .key, .time],   // no Tags column in playlists (user: adds no information)
            selection: $selection, sort: $sort, playingID: player.currentID, autosaveName: "playlist",
            onActivate: { t, list in
                player.play(ids: list.map(\.id), startAt: list.firstIndex(where: { $0.id == t.id }) ?? 0, label: shown.name)
            },
            onToggleLike: { library.toggleLike($0.id) },
            onDelete: editable ? { ids in if let pid { store.remove(trackIDs: ids, from: pid); selection = [] } } : nil,
            menu: { ids in
                var extra: [TrackMenuItem] = [
                    .action(PLS.playFromHere, symbol: "play") {
                        let all = tracks.map(\.id)
                        player.play(ids: all, startAt: all.firstIndex(of: ids[0]) ?? 0, label: shown.name)
                    },
                ]
                if editable, let pid {
                    extra.append(.action(PLS.removeFromPlaylist, symbol: "minus.circle", key: "\u{8}") {
                        store.remove(trackIDs: Set(ids), from: pid); selection = []
                    })
                }
                return model.trackMenu(ids, extra: extra)
            },
            onReorder: editable ? { from, to in
                guard let pid, let p = store.playlist(pid) else { return }
                store.setTracks(pid, PlaylistLogic.reorder(p.ids, visible: visible, positions: from, to: to), action: "Reorder Playlist")
            } : nil,
            onDropIDs: editable ? { ids, row in
                guard let pid, let p = store.playlist(pid) else { return }
                if let new = PlaylistLogic.insert(ids, into: p.ids, visible: visible, at: row) {
                    let n = new.count - p.ids.count
                    store.setTracks(pid, new, action: "Add to Playlist", toast: L("addedTo", ["n": n.formatted(), "x": p.name]))
                } else {
                    toasts.show(L("alreadyIn", ["x": p.name]))
                }
            } : nil)
            .id(BrowseModel.shared.showTags)   // [tagui] the Tags column on / off
    }

    func selectionBar(_ tracks: [Track]) -> some View {
        let ids = tracks.map(\.id).filter(selection.contains)
        return VStack(spacing: 0) {
            Hairline()
            HStack(spacing: Tokens.s2) {
                Text(PLS.selected(selection.count)).font(Typo.body(12, .medium)).foregroundStyle(Tokens.tube)
                Spacer()
                PlaylistsAddButton(ids: ids, title: PLS.addToPlaylist, exclude: shown.summit?.id)
                if shown.editable, let pid = shown.summit?.id {
                    FlatButton(PLS.removeN(selection.count), icon: "minus.circle", kind: .danger, compact: true) {
                        store.remove(trackIDs: selection, from: pid); selection = []
                    }
                    .tip(PLS.removeFromPlaylist, key: "⌫")
                }
                FlatButton(PLS.clear, kind: .ghost, compact: true) { selection = [] }.tip(PLS.clear, key: "Esc")
            }
            .padding(.horizontal, Tokens.s4).frame(height: 36)
            .background(Tokens.sign.opacity(0.08))
        }
    }

    var footer: some View {
        VStack(spacing: 0) {
            Hairline(color: Tokens.lineSoft)
            Text(shown.editable ? PLS.footerHint : PLS.footerHintRO)
                .font(Typo.body(10.5)).foregroundStyle(Tokens.faint).lineLimit(1).truncationMode(.tail)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, Tokens.s4).frame(height: 24)
        }
    }

    /// An empty playlist: a big drop zone that says what to do.
    var emptyDrop: some View {
        VStack(spacing: Tokens.s3) {
            Image(systemName: emptyTargeted ? "arrow.down.circle.fill" : "arrow.down.circle")
                .font(.system(size: 34, weight: .light))
                .foregroundStyle(emptyTargeted ? Tokens.sign : Tokens.faint)
                .shadow(color: emptyTargeted ? Tokens.sign : .clear, radius: 8)
            Text(shown.editable ? PLS.dragSongsHere : PLS.readOnly).titleStyle(13)
            Text(shown.editable ? PLS.emptyHow : L("plEmpty"))
                .font(Typo.body(12)).foregroundStyle(Tokens.muted).multilineTextAlignment(.center)
                .frame(maxWidth: 420)
            if shown.editable {
                HStack(spacing: Tokens.s2) {
                    FlatButton(L("library"), icon: "books.vertical", compact: true) { router.go(.library) }
                    FlatButton(PLS.openTree, icon: "point.3.connected.trianglepath.dotted", compact: true) { router.go(.tree) }
                }
                .padding(.top, Tokens.s1)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(emptyTargeted ? Tokens.sign.opacity(0.08) : .clear)
        .overlay(RoundedRectangle(cornerRadius: Tokens.radius)
            .strokeBorder(emptyTargeted ? Tokens.sign : Tokens.line.opacity(0.6), style: StrokeStyle(lineWidth: 1, dash: [5, 4]))
            .padding(Tokens.s4))
        .onDrop(of: [TrackDrag.utType], delegate: PLDrop(
            targeted: $emptyTargeted,
            accepts: { shown.editable && $0.hasTracks },
            perform: { info in
                guard let pid = shown.summit?.id else { return false }
                return info.trackIDs { ids in PlaylistActions.add(ids, to: pid, store: store, toasts: toasts) }
            }))
        .animation(Tokens.quick, value: emptyTargeted)
    }
}

// MARK: - cover

/// A 2×2 mosaic of the first four different covers (one cover when fewer). Art is decoded off main and cached.
struct PLCoverMosaic: View {
    let ids: [String]
    let size: CGFloat
    var body: some View {
        let distinct = Array(NSOrderedSet(array: ids).array.prefix(4)) as? [String] ?? []
        Group {
            if distinct.count >= 4 {
                let h = size / 2
                VStack(spacing: 0) {
                    HStack(spacing: 0) { Art(id: distinct[0], size: h); Art(id: distinct[1], size: h) }
                    HStack(spacing: 0) { Art(id: distinct[2], size: h); Art(id: distinct[3], size: h) }
                }
            } else if let first = distinct.first {
                Art(id: first, size: size)
            } else {
                Image(systemName: "music.note.list").font(.system(size: size * 0.32, weight: .light))
                    .foregroundStyle(Tokens.faint).frame(width: size, height: size)
                    .overlay(Rectangle().strokeBorder(Tokens.line, lineWidth: 1))
            }
        }
        .frame(width: size, height: size)
        .clipShape(RoundedRectangle(cornerRadius: Tokens.radius))
    }
}

// MARK: - Build: songs that fit

/// Suggestions that sound like the playlist (`/api/suggest`), refreshed as it changes. ＋ adds, drag adds at a spot,
/// double-click previews.
struct PLBuildDrawer: View {
    let playlist: Playlist
    var compact = false
    @Environment(AppModel.self) private var model
    @Environment(LibraryStore.self) private var library
    @Environment(PlayerStore.self) private var player
    @Environment(PlaylistStore.self) private var store
    @Environment(ToastCenter.self) private var toasts
    @State private var hits: [Track] = []
    @State private var loading = false
    @State private var k = 24
    @State private var failed: String?

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: Tokens.s2) {
                Image(systemName: "sparkles").font(.system(size: 11)).foregroundStyle(Tokens.cyan)
                Text(PLS.build).labelStyle(10.5, color: Tokens.muted, tracking: 1.6)
                Text(PLS.buildTip).font(Typo.body(10.5)).foregroundStyle(Tokens.faint).lineLimit(1)
                Spacer()
                if loading { ProgressView().controlSize(.mini) }
                IconButton("arrow.clockwise", size: 11, help: PLS.buildMore) { k += 12 }
                IconButton("xmark", size: 11, help: PLS.buildHide) { withAnimation(Tokens.smooth) { PlaylistsUI.shared.buildOpen = false } }
            }
            .padding(.horizontal, Tokens.s4).frame(height: 30)
            if playlist.ids.isEmpty {
                note(PLS.buildEmpty)
            } else if let failed {
                note(failed)
            } else if hits.isEmpty && !loading {
                note(PLS.buildNone)
            } else {
                ScrollView(.horizontal, showsIndicators: true) {
                    LazyHStack(spacing: Tokens.s3) {
                        ForEach(hits) { t in PLSuggestionCard(track: t, playlist: playlist, size: compact ? 64 : 104) }
                    }
                    .padding(.horizontal, Tokens.s4).padding(.bottom, Tokens.s2)
                }
            }
        }
        .task(id: "\(playlist.id):\(playlist.version):\(k):\(library.revision)") { await load() }
    }

    func note(_ s: String) -> some View {
        Text(s).font(Typo.small).foregroundStyle(Tokens.faint).frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    func load() async {
        guard !playlist.ids.isEmpty else { hits = []; return }
        // Debounce bursts of edits (drag-reorders, several adds).
        try? await Task.sleep(for: .milliseconds(250))
        guard !Task.isCancelled else { return }
        loading = true
        defer { loading = false }
        do {
            let seeds = Array(playlist.ids.suffix(200))
            let idx = try await model.api.suggest(ids: seeds, k: k, space: library.defaultSpace)
            guard !Task.isCancelled else { return }
            let have = Set(playlist.ids)
            hits = library.tracks(indices: idx).filter { !have.contains($0.id) }
            failed = nil
        } catch {
            if !Task.isCancelled { failed = PLS.couldntSuggest() + ": " + error.summitMessage }
        }
    }
}

struct PLSuggestionCard: View {
    let track: Track
    let playlist: Playlist
    var size: CGFloat = 104
    @Environment(AppModel.self) private var model
    @Environment(PlayerStore.self) private var player
    @State private var hover = false

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            ZStack(alignment: .bottomTrailing) {
                Art(id: track.id, size: size)
                if hover {
                    Button {
                        PlaylistActions.add([track.id], to: playlist.id, store: model.playlists, toasts: model.toasts)
                    } label: {
                        Image(systemName: "plus").font(.system(size: 12, weight: .bold)).foregroundStyle(Tokens.ink)
                            .frame(width: 24, height: 24).background(Circle().fill(Tokens.tube))
                    }
                    .buttonStyle(.plain).padding(5)
                    .help(PLS.addThis)
                }
            }
            Text(track.title).font(Typo.body(11.5, .medium)).foregroundStyle(player.currentID == track.id ? Tokens.hi : Tokens.text).lineLimit(1)
            Text(track.artist).font(Typo.body(10.5)).foregroundStyle(Tokens.muted).lineLimit(1)
        }
        .frame(width: size)
        .contentShape(Rectangle())
        .onHover { hover = $0 }
        .onTapGesture(count: 2) { player.play(id: track.id) }
        .onDrag { TrackDrag.provider(ids: [track.id]) }
        .help("\(track.artist) – \(track.title)\n" + L("rowTip"))
        .contextMenu {
            Button(PLS.addThis) { PlaylistActions.add([track.id], to: playlist.id, store: model.playlists, toasts: model.toasts) }
            Button(PLS.playNext) { player.playNext([track.id]) }
            Button(PLS.exploreSimilar) { PlaylistActions.explore(track.id, model: model) }
        }
    }
}
