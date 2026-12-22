import AppKit
import SummitKit
import SummitUI
import SwiftUI

/// What Library, Liked, Search and Discover do with tracks: the shared right-click menu (Shell/TrackMenu.swift) plus
/// "Go to <artist>", the shared Add-to-playlist items, Save as playlist, play / shuffle with a queue, go to artist / map / similar.
@MainActor
struct LibraryActions {
    let model: AppModel
    var library: LibraryStore { model.library }
    var playlists: PlaylistStore { model.playlists }
    var player: PlayerStore { model.player }
    var router: Router { model.router }
    var toasts: ToastCenter { model.toasts }

    // MARK: play

    /// Play a list as the queue; `label` names it in the player bar ("Liked", the artist, "Search: …").
    func play(_ ids: [String], startAt k: Int = 0, label: String? = nil) {
        guard !ids.isEmpty else { return }
        player.play(ids: ids, startAt: min(max(k, 0), ids.count - 1), label: label)
    }
    func play(_ t: Track, in list: [Track], label: String? = nil) {
        play(list.map(\.id), startAt: list.firstIndex { $0.id == t.id } ?? 0, label: label)
    }
    func shuffle(_ ids: [String], label: String? = nil) {
        guard !ids.isEmpty else { return }
        player.play(ids: ids, label: label, shuffle: true)
    }

    // MARK: navigation

    func goToArtist(_ credit: String) {
        let b = BrowseModel.shared
        let name = b.artist(named: credit, in: library)?.name ?? credit
        b.filter = ""
        b.artist = name
        b.browseTab = .artists
        b.revealArtistToken += 1
        router.go(.library, LibraryRoute.artist(name))
    }
    /// The track on the Map (shared convention "track:<index>").
    func showOnMap(_ id: String) { if let i = library.index(of: id) { router.go(.map, "track:\(i)") } }
    /// Search › Similar songs for this track.
    func similar(_ id: String) { if library.index(of: id) != nil { router.go(.search, SearchRoute.similar(id)) } }

    // MARK: playlists

    /// The shared "Add {n} to…" items (New playlist…, then every playlist with ✓ when all are in it).
    func addToPlaylistItems(_ ids: [String]) -> [TrackMenuItem] {
        if case let .submenu(_, _, items) = model.addToPlaylistSubmenu(ids) { return items }
        return []
    }

    /// Ask for a name, then create a playlist with these tracks (Undo deletes it).
    func saveAsPlaylist(_ ids: [String], suggested: String?) async {
        guard !ids.isEmpty else { return }
        guard let name = await NamePrompt.ask(title: L("playlistName"), message: Strings.libSaveMsg(ids.count),
                                              defaultName: suggested ?? L("newPlaylist")) else { return }
        await playlists.create(name: name, ids: ids)
    }

    // MARK: the right-click menu

    /// The shared track menu (Shell/TrackMenu.swift) plus "Go to <artist>" for one track.
    func menu(_ ids: [String], extra: [TrackMenuItem] = []) -> [TrackMenuItem] {
        var more = extra
        if ids.count == 1, let t = library.track(id: ids[0]) {
            more.insert(.action(Strings.libGoToArtist(t.artist), symbol: "person") { goToArtist(t.artist) }, at: 0)
        }
        return model.trackMenu(ids, extra: more)
    }
}

/// Library route params: "artists", "songs", "artist:<name>", "album:<artist>\u{1}<album>" (opens the album's artist).
enum LibraryRoute {
    static func artist(_ name: String) -> String { "artist:" + name }
    static func parse(_ p: String?) -> (BrowseModel.Tab?, String?) {
        guard let p else { return (nil, nil) }
        if p.hasPrefix("artist:") { return (.artists, String(p.dropFirst(7))) }
        if p.hasPrefix("album:") { return (.artists, String(p.dropFirst(6).split(separator: "\u{1}").first ?? "")) }
        return (BrowseModel.Tab(rawValue: p), nil)
    }
}

/// Search route params: "q:<query>", "similar:<track id>" (shared convention, Shell/TrackMenu.swift).
enum SearchRoute {
    static func query(_ q: String) -> String { "q:" + q }
    /// [swlib] By track id: a row number names another song once the library reloads.
    static func similar(_ id: String) -> String { "similar:" + id }
    static func seed(_ param: String?) -> String? { param.flatMap { $0.hasPrefix("similar:") ? String($0.dropFirst(8)) : nil } }
}

/// A small native name prompt (sheet on the key window; plain modal otherwise).
@MainActor
enum NamePrompt {
    static func ask(title: String, message: String = "", defaultName: String) async -> String? {
        let alert = NSAlert()
        alert.messageText = title
        alert.informativeText = message
        alert.addButton(withTitle: L("save"))
        alert.addButton(withTitle: L("cancel"))
        let field = NSTextField(string: defaultName)
        field.frame = NSRect(x: 0, y: 0, width: 280, height: 24)
        alert.accessoryView = field
        alert.window.initialFirstResponder = field
        let r: NSApplication.ModalResponse
        if let w = NSApp.keyWindow ?? NSApp.mainWindow {
            r = await withCheckedContinuation { c in alert.beginSheetModal(for: w) { c.resume(returning: $0) } }
        } else {
            r = alert.runModal()
        }
        let name = field.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        return r == .alertFirstButtonReturn && !name.isEmpty ? name : nil
    }
}

/// "＋" button that opens the Add-to-playlist menu for some tracks.
struct AddToPlaylistButton: View {
    let ids: () -> [String]
    var compact = true
    var title: String? = nil
    @Environment(AppModel.self) private var model
    var body: some View {
        Menu {
            LazyMenuItems { LibraryActions(model: model).addToPlaylistItems(ids()) }
        } label: {
            if let title { Text(title) } else { Image(systemName: "plus") }
        }
        .menuStyle(.borderlessButton)
        .menuIndicator(.hidden)
        .fixedSize()
        .tip(L("addToPl").replacingOccurrences(of: "＋ ", with: ""))
    }
}

/// Menu content built only when the menu opens (a row's body never pays for the playlist list).
struct LazyMenuItems: View {
    let build: () -> [TrackMenuItem]
    var body: some View { MenuItemsView(items: build()) }
}
