import AppKit
import SummitKit
import SummitUI
import SwiftUI

/// The side panel: Track (the open star, its neighbours) and Selection (lasso / search / playlist). Collapsible,
/// resizable, moves under the map in narrow windows.
struct MapPanel: View {
    @Bindable var m: MapModel
    let narrow: Bool

    var body: some View {
        if m.panelHidden {
            VStack {
                IconButton(narrow ? "chevron.up" : "chevron.left", size: 11, help: MapStr.panelTip) { m.panelCollapsed = false; m.panelOpened = true }
                    .padding(.top, 6)
                Spacer()
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(Tokens.panel)
        } else {
            VStack(spacing: 0) {
                HStack(spacing: Tokens.s4) {
                    tabButton(.track, MapStr.tabTrack, nil)
                    tabButton(.selection, MapStr.tabSelection, m.selection.count)
                    Spacer()
                    IconButton(narrow ? "chevron.down" : "chevron.right", size: 11, help: MapStr.panelTip) { m.panelCollapsed = true; m.panelOpened = false }
                }
                .padding(.horizontal, Tokens.s4)
                .frame(height: 36)
                Hairline()
                switch m.tab {
                case .track: MapTrackTab(m: m)
                case .selection: MapSelectionTab(m: m)
                }
            }
            .background(Tokens.panel)
        }
    }

    private func tabButton(_ t: MapTab, _ title: String, _ n: Int?) -> some View {
        let on = m.tab == t
        return Button {
            guard m.tab != t else { return }
            m.navigate { m.tab = t }
        } label: {
            HStack(spacing: 6) {
                Text(title).font(Typo.label(11)).textCase(.uppercase).tracking(1.4)
                if let n { Text(n.formatted()).font(Typo.mono(10)).foregroundStyle(on ? Tokens.tube : Tokens.faint) }
            }
            .foregroundStyle(on ? Tokens.hi : Tokens.muted)
            .frame(maxHeight: .infinity)
            .overlay(alignment: .bottom) { if on { Rectangle().fill(Tokens.sign).frame(height: 2).shadow(color: Tokens.sign, radius: 3) } }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }
}

// MARK: - Track tab

private struct MapTrackTab: View {
    @Bindable var m: MapModel
    @Environment(LibraryStore.self) private var library
    @Environment(PlayerStore.self) private var player

    var body: some View {
        if let i = m.current, let t = library.track(at: i) {
            VStack(alignment: .leading, spacing: 0) {
                header(i, t)
                    .padding(.horizontal, Tokens.s4).padding(.top, Tokens.s3)
                SectionHeader(MapStr.soundsLike) {
                    if m.loadingNeighbours { ProgressView().controlSize(.mini).tint(Tokens.sign) }
                    MapMenuButton(title: "\(m.similarN)") {
                        [10, 25, 50, 100, 250].map { n in .action(n == m.similarN ? "✓ \(n)" : "    \(n)") { m.setSimilarN(n) } }
                    }
                    .tip(MapStr.similarNTip)
                }
                .padding(.horizontal, Tokens.s4).padding(.top, Tokens.s3)
                let rows = library.tracks(indices: m.neighbours)
                if rows.isEmpty && !m.loadingNeighbours {
                    Text(MapStr.noNeighbours).font(Typo.small).foregroundStyle(Tokens.faint).padding(Tokens.s4)
                    Spacer()
                } else {
                    MapTrackList(m: m, tracks: rows, queueLabel: MapStr.similarTo(t.title), autosave: "map.nbrs")
                }
            }
        } else {
            EmptyState(MapStr.clickDot, symbol: "hand.point.up.left", message: MapStr.clickDotMore)
        }
    }

    @ViewBuilder private func header(_ i: Int, _ t: Track) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            if let sp = m.spaceData, i < sp.c.count {
                let c = sp.c[i], f = m.taxonomy.familyOf(c)
                HStack(spacing: 4) {
                    EditableName(text: m.taxonomy.familyName(f), color: mapColor(m.taxonomy.familyColor(f))) { m.rename(family: f, to: $0) }
                    if m.taxonomy.isSplit(f) {
                        Text("›").font(Typo.label(11)).foregroundStyle(Tokens.faint)
                        EditableName(text: m.taxonomy.leafName(c), color: mapColor(m.taxonomy.leafColor(c))) { m.rename(cluster: c, to: $0) }
                    }
                }
            }
            Text(t.displayTitle).font(Typo.body(17, .semibold)).foregroundStyle(Tokens.hi).lineLimit(2).textSelection(.enabled)
            Text(t.album.isEmpty ? t.artist : "\(t.artist) · \(t.album)").font(Typo.body(12.5)).foregroundStyle(Tokens.muted).lineLimit(2)
            HStack(spacing: Tokens.s3) {
                fact(t.bpm.map(String.init) ?? "—", "BPM")
                fact(t.key ?? "—", L("key"))
                fact(t.durationText, nil)
                fact(t.ext.uppercased(), nil)
            }
            .padding(.top, 2)
            actions(i, t).padding(.top, 6)
        }
    }

    private func fact(_ v: String, _ unit: String?) -> some View {
        HStack(spacing: 3) {
            Text(v).font(Typo.mono(12)).foregroundStyle(Tokens.text)
            if let unit { Text(unit).labelStyle(9, color: Tokens.faint, tracking: 1) }
        }
    }

    @ViewBuilder private func actions(_ i: Int, _ t: Track) -> some View {
        let playing = player.currentID == t.id && player.isPlaying
        let play = FlatButton(playing ? MapStr.pause : MapStr.play, icon: playing ? "pause.fill" : "play.fill", kind: .primary, compact: true) { m.playCurrent() }
            .tip(playing ? MapStr.pause : MapStr.play, key: player.currentID == t.id ? "Space" : nil)
        let heart = IconButton(t.liked ? "heart.fill" : "heart", size: 13, active: t.liked, help: t.liked ? MapStr.unlike : MapStr.like) { library.toggleLike(t.id) }
        ViewThatFits(in: .horizontal) {
            HStack(spacing: Tokens.s2) {
                play
                MapAddToPlaylistMenu(m: m, ids: [t.id])
                FlatButton(MapStr.explore, icon: "point.3.connected.trianglepath.dotted", compact: true) { m.explore(i) }.tip(MapStr.exploreTip)
                heart
            }
            HStack(spacing: Tokens.s2) {
                play
                MapAddToPlaylistMenu(m: m, ids: [t.id], iconOnly: true)
                FlatButton(MapStr.explore, icon: "point.3.connected.trianglepath.dotted", compact: true) { m.explore(i) }.tip(MapStr.exploreTip)
                heart
            }
            HStack(spacing: Tokens.s2) {
                play
                MapAddToPlaylistMenu(m: m, ids: [t.id], iconOnly: true)
                IconButton("point.3.connected.trianglepath.dotted", size: 12, help: MapStr.explore) { m.explore(i) }
                heart
            }
        }
    }
}

/// The ＋ Add to playlist menu (flat outline button; the shell's playlist submenu with folders and ✓ marks).
struct MapAddToPlaylistMenu: View {
    let m: MapModel
    let ids: [String]
    var iconOnly = false
    var body: some View {
        MapMenuButton(title: iconOnly ? "" : MapStr.addToPlaylist, icon: "plus") {
            if case let .submenu(_, _, children) = m.app.addToPlaylistSubmenu(ids) { return children }
            return []
        }
        .tip(MapStr.addToPlaylist)
    }
}

/// A flat button that opens a menu under itself (SwiftUI `Menu` ignores custom button styles on macOS).
struct MapMenuButton: View {
    let title: String
    var icon: String?
    var active = false
    let items: () -> [TrackMenuItem]
    @State private var anchor = LMenuAnchor.Box()
    var body: some View {
        Button {
            guard let v = anchor.view else { return }
            let menu = NSMenu(); menu.autoenablesItems = false
            MapMenu.append(items(), to: menu)
            menu.popUp(positioning: nil, at: NSPoint(x: 0, y: v.bounds.height + 2), in: v)
        } label: {
            HStack(spacing: 5) {
                if let icon { Image(systemName: icon).font(.system(size: 9, weight: .bold)) }
                if !title.isEmpty { Text(title) }
                Image(systemName: "chevron.down").font(.system(size: 7, weight: .bold)).opacity(0.7)
            }
        }
        .buttonStyle(FlatButtonStyle(.outline, active: active, compact: true))
        .background(LMenuAnchor(box: anchor))
        .fixedSize()
    }
}

/// Click a name to rename it (Enter or clicking away saves, Esc cancels).
private struct EditableName: View {
    let text: String
    let color: Color
    let onCommit: (String) -> Void
    @State private var editing = false
    @State private var draft = ""
    @State private var hover = false
    @FocusState private var focused: Bool

    var body: some View {
        if editing {
            TextField("", text: $draft)
                .textFieldStyle(.plain).font(Typo.label(11)).foregroundStyle(Tokens.hi)
                .focused($focused)
                .frame(minWidth: 80, maxWidth: 200)
                .overlay(alignment: .bottom) { Rectangle().fill(Tokens.sign).frame(height: 1).offset(y: 2) }
                .onSubmit { commit() }
                .onExitCommand { editing = false }
                .onChange(of: focused) { if !focused && editing { commit() } }
                .onAppear { focused = true }
        } else {
            Button { draft = text; editing = true } label: {
                HStack(spacing: 4) {
                    Text(text).font(Typo.label(11)).textCase(.uppercase).tracking(1.2).foregroundStyle(color).lineLimit(1)
                    Image(systemName: "pencil").font(.system(size: 8.5, weight: .semibold)).foregroundStyle(Tokens.faint).opacity(hover ? 1 : 0)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .onHover { hover = $0 }
            .tip(MapStr.renameTip)
        }
    }

    private func commit() {
        editing = false
        let n = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        if !n.isEmpty && n != text { onCommit(n) }
    }
}

// MARK: - Selection tab

private struct MapSelectionTab: View {
    @Bindable var m: MapModel
    @Environment(LibraryStore.self) private var library

    var body: some View {
        if m.selection.isEmpty {
            EmptyState(m.selKind == .search ? MapStr.noResults : MapStr.lassoOrSearch, symbol: "lasso", message: MapStr.lassoOrSearchMore)
        } else {
            let tracks = library.tracks(indices: m.selection)
            VStack(alignment: .leading, spacing: 0) {
                VStack(alignment: .leading, spacing: 8) {
                    HStack(spacing: 6) {
                        Text(m.selectionLabel).font(Typo.label(11)).textCase(.uppercase).tracking(1.2).foregroundStyle(Color(hex: 0xFFD84D)).lineLimit(1)
                        if m.selKind == .playlist && m.editablePlaylist == nil { Text(MapStr.rbReadOnly).font(Typo.small).foregroundStyle(Tokens.faint).lineLimit(1) }
                    }
                    HStack(alignment: .firstTextBaseline, spacing: Tokens.s6) {
                        stat(tracks.count.formatted(), MapStr.tracks)
                        if let r = MapGeometry.bpmRange(tracks.compactMap(\.bpm)) { stat("\(r.0)–\(r.1)", MapStr.bpmRange) }
                    }
                    ViewThatFits(in: .horizontal) {
                        HStack(spacing: Tokens.s2) { actionButtons(tracks) }
                        VStack(alignment: .leading, spacing: Tokens.s2) {
                            HStack(spacing: Tokens.s2) { primaryButtons(tracks) }
                            HStack(spacing: Tokens.s2) { secondaryButtons() }
                        }
                    }
                    dragHandle(tracks.map(\.id))
                }
                .padding(.horizontal, Tokens.s4).padding(.top, Tokens.s3)
                clusters
                SectionHeader(MapStr.tracks) {
                    if m.editablePlaylist != nil { Text(MapStr.dragToReorder).font(Typo.small).foregroundStyle(Tokens.faint) }
                }
                .padding(.horizontal, Tokens.s4).padding(.top, Tokens.s2)
                MapTrackList(m: m, tracks: tracks, queueLabel: m.selectionLabel, autosave: "map.sel",
                             editable: m.editablePlaylist != nil)
            }
        }
    }

    @ViewBuilder private func actionButtons(_ tracks: [Track]) -> some View {
        primaryButtons(tracks)
        secondaryButtons()
    }

    @ViewBuilder private func primaryButtons(_ tracks: [Track]) -> some View {
        FlatButton(MapStr.savePlaylist, icon: "square.and.arrow.down", kind: .primary, compact: true) { m.saveSelectionAsPlaylist() }
        MapAddToPlaylistMenu(m: m, ids: tracks.map(\.id))
    }

    @ViewBuilder private func secondaryButtons() -> some View {
        IconButton("play.fill", size: 11, help: MapStr.playAll) { m.app.player.play(ids: m.selectionIDs, label: m.selectionLabel) }
        IconButton("viewfinder", size: 12, help: MapStr.frameSelectionTip) { m.frameSelection() }
        FlatButton(MapStr.clear, kind: .ghost, compact: true) { m.clearSelection() }.tip(MapStr.clearSelection, key: "esc")
    }

    private func stat(_ v: String, _ label: String) -> some View {
        VStack(alignment: .leading, spacing: 1) {
            Text(v).font(Typo.mono(17)).foregroundStyle(Tokens.hi)
            Text(label).labelStyle(9, color: Tokens.faint, tracking: 1)
        }
    }

    private func dragHandle(_ ids: [String]) -> some View {
        HStack(spacing: 6) {
            Image(systemName: "line.3.horizontal").font(.system(size: 10, weight: .semibold))
            Text(MapStr.dragOut(ids.count)).font(Typo.small)
        }
        .foregroundStyle(Tokens.muted)
        .contentShape(Rectangle())
        .onDrag { TrackDrag.provider(ids: ids) }
        .tip(MapStr.dragOutTip)
    }

    /// Share of the selection per sub-cluster (top 6).
    @ViewBuilder private var clusters: some View {
        if m.spaceData != nil {
            let counts = m.selectionClusters
            let total = max(m.selection.count, 1)
            VStack(alignment: .leading, spacing: 5) {
                SectionHeader(MapStr.clusters)
                ForEach(counts.prefix(6), id: \.c) { c, n in
                    HStack(spacing: 8) {
                        Text(m.taxonomy.clusterName(c)).font(Typo.small).foregroundStyle(Tokens.text).lineLimit(1)
                            .frame(width: 150, alignment: .leading)
                        GeometryReader { g in
                            ZStack(alignment: .leading) {
                                Rectangle().fill(Tokens.tint(0.06))
                                Rectangle().fill(mapColor(m.taxonomy.leafColor(c))).frame(width: g.size.width * CGFloat(n) / CGFloat(total))
                            }
                        }
                        .frame(height: 3)
                        Text(n.formatted()).font(Typo.mono(10)).foregroundStyle(Tokens.muted).frame(width: 40, alignment: .trailing)
                    }
                }
                if counts.count > 6 { Text(MapStr.andMore(counts.count - 6)).font(Typo.small).foregroundStyle(Tokens.faint) }
            }
            .padding(.horizontal, Tokens.s4).padding(.top, Tokens.s2)
        }
    }
}

// MARK: - track list

/// The panel's track table: double-click / Return plays with the list queued, rows drag out to playlists, selected
/// rows are marked yellow on the map, right-click for more.
private struct MapTrackList: View {
    @Bindable var m: MapModel
    let tracks: [Track]
    let queueLabel: String
    let autosave: String
    var editable = false
    @Environment(AppModel.self) private var app
    @Environment(PlayerStore.self) private var player
    @Environment(LibraryStore.self) private var library
    @State private var tagFilter = TrackFilter()

    var body: some View {
        let displayed = tagFilter.isActive ? app.tags.filter(tracks, tagFilter) : tracks
        VStack(spacing: 0) {
            HStack(spacing: Tokens.s2) {
                TrackFilterButton(filter: $tagFilter, compact: true)
                if tagFilter.isActive {
                    Text("\(displayed.count) / \(tracks.count)").font(Typo.mono(10)).foregroundStyle(Tokens.faint)
                }
                Spacer()
            }
            .padding(.horizontal, Tokens.s4).padding(.vertical, Tokens.s1)
            if tagFilter.isActive {
                TrackFilterChips(filter: $tagFilter)
                Hairline(color: Tokens.lineSoft)
            }
            TrackTable(tracks: displayed, columns: [.liked, .title, .artist, .bpm, .key],
                       selection: $m.panelRows, playingID: player.currentID, autosaveName: autosave,
                       onActivate: { t, list in
                           let ids = list.map(\.id)
                           player.play(ids: ids, startAt: ids.firstIndex(of: t.id) ?? 0, label: queueLabel)
                       },
                       onToggleLike: { library.toggleLike($0.id) },
                       onDelete: editable ? { m.removeFromPlaylist($0) } : nil,
                       menu: { ids in menu(ids) },
                       onReorder: editable && !tagFilter.isActive ? { from, to in m.reorderPlaylist(from, to) } : nil)
        }
    }

    private func menu(_ ids: [String]) -> [TrackMenuItem] {
        var extra: [TrackMenuItem] = []
        if ids.count == 1, let i = library.index(of: ids[0]) { extra.append(.action(MapStr.goTo, symbol: "scope") { m.goTo(i) }) }
        if editable { extra.append(.action(MapStr.removeFromPlaylist, symbol: "minus.circle") { m.removeFromPlaylist(Set(ids)) }) }
        return m.app.trackMenu(ids, extra: extra)
    }
}
