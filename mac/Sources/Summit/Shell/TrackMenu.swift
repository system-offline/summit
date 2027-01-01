import AppKit
import SummitKit
import SummitUI
import SwiftUI

// The right-click track menu used everywhere (PARITY 1.7 / 1.8): header-less, acts on the whole selection.
// AppKit tables: `TrackTable(…, menu: { model.trackMenu($0) })`. SwiftUI rows: `.trackContextMenu([track.id])`.
//
// Router parameter conventions (screens read `router.route.param`):
//   .search    "similar:<index>"      songs that sound like a track
//   .map       "track:<index>"        centre the map on a track and open it
//   .map       "search:<q>"           run a search and highlight the results (like the top search on the Map)
//   .map       "playlist:<id>"        highlight a playlist's tracks and frame them
//   .tree      "track:<index>"        plant a tree from a track
//   .playlists "<playlistID>" | "folder:<id>"
//   .library   "artist:<name>" | "album:<artist>\u{1}<album>"
//   .sync      "device:<id>" | "playlist:<id>"   (Send to device)
//   .settings  "section:<name>"

/// [menus] How often the track menu was built (MenuSmoothnessTests: never while nothing is opened).
@MainActor enum TrackMenuProbe { static var builds = 0 }

extension AppModel {
    /// Menu items for these track ids (in display order).
    func trackMenu(_ ids: [String], leadingExtra: [TrackMenuItem] = [], extra: [TrackMenuItem] = []) -> [TrackMenuItem] {
        TrackMenuProbe.builds += 1
        guard let first = ids.first, let t = library.track(id: first) else { return [] }
        let n = ids.count
        let quickLight = LightModel.shared.quickGenerateMenuItems(ids)
        var items: [TrackMenuItem] = []
        if !leadingExtra.isEmpty {
            items += leadingExtra
            items.append(.divider)
        }
        if router.route.screen == .lighting, !quickLight.isEmpty {
            items += quickLight
            items.append(.divider)
        }
        items += [
            .action(n == 1 ? L("tm.play", en: "Play") : L("tm.playN", en: "Play {n} Tracks", ["n": n]),
                    symbol: "play.fill") { [player] in player.play(ids: ids) },
            .action(L("tm.playNext", en: "Play Next"), symbol: "text.line.first.and.arrowtriangle.forward") { [player] in player.playNext(ids) },
            .action(L("tm.addQueue", en: "Add to Queue"), symbol: "text.append") { [player] in player.addToQueue(ids) },
            .action(L("tm.audition", en: "Audition"), symbol: "ear", enabled: n == 1) { [player] in player.audition(first) },
        ]
        if router.route.screen != .perform, leadingExtra.isEmpty {
            let deckItems: [TrackMenuItem] = (0..<PerformModel.shared.deckCount).map { d in   // only decks on screen
                .action(PerfS.loadOn(d), symbol: "\(performDeckLetter(d).lowercased()).square", enabled: n == 1) { [router] in
                    PerformModel.shared.load(first, deck: d)
                    router.go(.perform)
                }
            }
            items.append(.submenu(L("tm.loadToDeck", en: "Load to Deck"), symbol: "opticaldisc", deckItems))
        }
        items += [
            .divider,
            addToPlaylistSubmenu(ids),
        ]
        items += TagsUI.shared.menuItems(ids)   // [tagui] Add Tag ▸ / Remove Tag ▸ / More Like This
        items += PairsUI.shared.menuItems(ids)   // [library] Mixes Well With… / Pairs
        items += [
            .action(t.liked ? L("tm.unlike", en: "Unlike") : L("like"), symbol: t.liked ? "heart.slash" : "heart") { [library] in
                for id in ids { library.setLiked(id, !t.liked) }
            },
            .divider,
            .action(L("tm.info", en: "Track Info"), symbol: "info.circle") { [weak self] in self?.showTrackInfo(t.index) },
            .action(GES.menuItem, symbol: "metronome", enabled: n == 1) { GridEditorWindows.shared.open(uid: first) },   // Grid editor agent
            .action(L("tm.finder", en: "Show in Finder"), symbol: "folder") { [weak self] in self?.revealInFinder(ids) },
            .action(L("tm.copy", en: "Copy"), symbol: "doc.on.doc") { [weak self] in self?.copyTracks(ids) },
            .action(L("tm.similar", en: "Similar Songs"), symbol: "waveform.path.ecg") { [router] in router.go(.search, SearchRoute.similar(t.id)) },
            // [shift-match] Tracks that fit this one when played at its tempo with keylock off (Perform browser).
            .action(PerfShiftS.find, symbol: "arrow.up.and.down.text.horizontal", enabled: n == 1 && t.key != nil) { [router] in
                PerformShiftStore.shared.pin(first)
                if router.route.screen != .perform && router.route.screen != .lighting { router.go(.perform) }
            },
            .action(L("showOnMap"), symbol: "circle.hexagongrid") { [router] in router.go(.map, "track:\(t.index)") },
            .action(L("tm.tree", en: "Explore in Tree"), symbol: "point.3.connected.trianglepath.dotted") { [router] in router.go(.tree, "track:\(t.index)") },
        ]
        var prep: [TrackMenuItem] = []
        let lightItems = LightModel.shared.menuItems(ids, includeQuickGenerate: false)
        if !lightItems.isEmpty { prep += lightItems }
        let videoItems = SVPQueue.shared.menuItems(ids)
        if !videoItems.isEmpty {
            if !prep.isEmpty { prep.append(.divider) }
            prep += videoItems
        }
        if !prep.isEmpty { prep.append(.divider) }
        prep.append(StemsQueue.shared.menuItem(ids))
        items.append(.divider)
        if router.route.screen != .lighting, !quickLight.isEmpty {
            items += quickLight
        }
        items.append(.submenu(L("tm.prepare", en: "Prepare"), symbol: "sparkles", prep))
        if !extra.isEmpty { items.append(.divider); items += extra }
        return items
    }

    /// Same menu from track indices (`Track.index`, what search / map / discover use).
    func trackMenu(indices: [Int], leadingExtra: [TrackMenuItem] = [], extra: [TrackMenuItem] = []) -> [TrackMenuItem] {
        trackMenu(library.tracks(indices: indices).map(\.id), leadingExtra: leadingExtra, extra: extra)
    }

    /// Select the tracks' files in Finder (paths from /api/track/info; files are only read).
    func revealInFinder(_ ids: [String]) {
        let idx = ids.prefix(50).compactMap { library.index(of: $0) }
        Task {
            var urls: [URL] = []
            for i in idx { if let f = try? await api.trackInfo(index: i).track.file { urls.append(URL(fileURLWithPath: f)) } }
            if urls.isEmpty { toasts.error(L("tm.noFile", en: "Couldn't find the file for this track.")) }
            else { NSWorkspace.shared.activateFileViewerSelecting(urls) }
        }
    }

    /// "Artist – Title" per line on the clipboard (plus the track ids for pasting into Summit views).
    func copyTracks(_ ids: [String]) {
        let ts = library.tracks(ids: ids)
        let pb = NSPasteboard.general
        pb.clearContents()
        pb.writeObjects([TrackDrag.pasteboardItem(ids: ts.map(\.id), titles: ts.map { "\($0.artist) – \($0.title)" }.joined(separator: "\n"))])
        toasts.show(L("tm.copied", en: "Copied {n}", ["n": ts.count]))
    }

    /// "Add {n} to…": every playlist (with its folder path, ✓ when all already in it) and "New playlist…".
    func addToPlaylistSubmenu(_ ids: [String]) -> TrackMenuItem {
        let set = Set(ids)
        var items: [TrackMenuItem] = [
            .action(L("newPlaylistDots"), symbol: "plus") { [weak self] in Task { await self?.newPlaylist(ids: ids, name: L("newPlaylist")) } },
            .divider,
        ]
        // [aklib] The playlists sorted by folder path (and each one's id set), made once per playlists change, not on
        // every right-click (89 paths sorted with localizedStandardCompare + a linear `contains` per id per playlist).
        if AddToPlaylistCache.revision != playlists.revision || AddToPlaylistCache.store !== playlists {
            AddToPlaylistCache.store = playlists
            AddToPlaylistCache.revision = playlists.revision
            AddToPlaylistCache.sorted = playlists.playlists.filter { $0.kind == "playlist" }
                .map { p in (p, (playlists.path(of: p.folder) + [p.name]).joined(separator: " › ")) }
                .sorted { $0.1.localizedStandardCompare($1.1) == .orderedAscending }
            AddToPlaylistCache.idSets = [:]
        }
        for (p, label) in AddToPlaylistCache.sorted {
            let all: Bool
            if set.count == 1, let only = set.first, p.ids.count <= 64 { all = p.ids.contains(only) }
            else { all = set.isSubset(of: AddToPlaylistCache.ids(p)) }
            items.append(.action("\(label)  (\(p.ids.count))", symbol: all ? "checkmark" : nil) { [playlists] in playlists.add(ids, to: p.id) })
        }
        return .submenu(L("addToN", ["n": ids.count]).replacingOccurrences(of: "＋ ", with: ""), symbol: "text.badge.plus", items)
    }
}

/// [aklib] See addToPlaylistSubmenu.
@MainActor enum AddToPlaylistCache {
    static weak var store: PlaylistStore?
    static var revision = -1
    static var sorted: [(Playlist, String)] = []
    static var idSets: [Int: Set<String>] = [:]
    static func ids(_ p: Playlist) -> Set<String> {
        if let s = idSets[p.id] { return s }
        let s = Set(p.ids)
        idSets[p.id] = s
        return s
    }
}

extension AppModel {
    /// Tracks dropped on the sidebar's Playlists item: a menu right there — the last playlist used first, then
    /// "New Playlist with n songs", then every playlist (folder paths).
    func dropOnPlaylistsMenu(_ ids: [String]) -> [TrackMenuItem] {
        var items: [TrackMenuItem] = []
        if let last = playlists.lastAddedTo, let p = playlists.playlist(last) {
            items.append(.action(L("shell.addToLast", en: "Add to “{name}”", ["name": p.name]), symbol: "clock.arrow.circlepath") { [playlists] in
                playlists.add(ids, to: last)
            })
        }
        items.append(.action(L("shell.newWithN", en: "New Playlist with {n} Songs", ["n": ids.count]), symbol: "plus") { [weak self] in
            Task { await self?.newPlaylist(ids: ids, name: L("newPlaylist")) }
        })
        items.append(.divider)
        if case let .submenu(_, _, all) = addToPlaylistSubmenu(ids) { items += all.dropFirst(2) }
        return items
    }

    /// Pops up a menu at the pointer (window coordinates, bottom-left origin). UI tests replace it to pick an item.
    static var presentMenu: @MainActor (_ items: [TrackMenuItem], _ at: NSPoint, _ window: NSWindow?) -> Void = { items, at, window in
        let m = NSMenu()
        for i in items { m.addItem(TrackMenuItem.nsMenuItem(i)) }
        m.popUp(positioning: nil, at: at, in: window?.contentView)
    }
}

/// SwiftUI version of a TrackMenuItem list.
struct MenuItemsView: View {
    let items: [TrackMenuItem]
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        ForEach(Array(items.enumerated()), id: \.offset) { _, item in
            switch item {
            case .divider: Divider()
            case let .action(title, symbol, _, enabled, run):
                Button { run() } label: { if let symbol { Label(title, systemImage: symbol) } else { Text(title) } }.disabled(!enabled)
            case let .submenu(title, symbol, sub):
                Menu { MenuItemsView(items: sub) } label: { if let symbol { Label(title, systemImage: symbol) } else { Text(title) } }
            }
        }
    }
}

extension View {
    /// Right-click menu for tracks in SwiftUI views.
    func trackContextMenu(_ ids: [String]) -> some View { modifier(TrackContextMenu(ids: ids)) }
    /// Same, from track indices.
    func trackContextMenu(indices: [Int]) -> some View { modifier(TrackContextMenu(ids: nil, indices: indices)) }
}

private struct TrackContextMenu: ViewModifier {
    var ids: [String]?
    var indices: [Int] = []
    @Environment(AppModel.self) private var model
    func body(content: Content) -> some View {
        let _ = BodyProbe.hit(#fileID, #line)
        content.contextMenu { MenuItemsView(items: ids.map { model.trackMenu($0) } ?? model.trackMenu(indices: indices)) }
    }
}
