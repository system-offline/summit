import SummitKit
import SummitUI
import SwiftUI

/// Playlists: the folder tree on the left (resizable 240–560), the chosen playlist on the right.
/// Route param: a playlist id ("12"), a rekordbox one ("rb:3"), or "folder:<id>" (File › New Folder: open + rename).
struct PlaylistsScreen: View {
    @Environment(Router.self) private var router
    /// [aklists] The route's playlist param, remembered while another screen shows: the content sees only this, so a
    /// route change elsewhere no longer re-renders the hidden Playlists screen.
    @MainActor static var lastParam: String?

    var body: some View {
        let param = router.screen == .playlists ? router.route.param : Self.lastParam
        let _ = { Self.lastParam = param }()
        PlaylistsContent(param: param).equatable()
    }
}

struct PlaylistsContent: View, Equatable {
    let param: String?
    nonisolated static func == (a: PlaylistsContent, b: PlaylistsContent) -> Bool { a.param == b.param }
    @Environment(AppModel.self) private var model
    @Environment(PlaylistStore.self) private var store
    @Environment(Router.self) private var router
    @AppStorage("summit.pl.tree") private var treeWidth: Double = 280
    @State private var ui = PlaylistsUI.shared

    var body: some View {
        let sel = resolvedSelection
        HStack(spacing: 0) {
            PlaylistTree(selected: sel, select: select)
                .frame(width: min(max(treeWidth, 240), 560))
            PLPaneDivider(width: $treeWidth, range: 240...560, defaultWidth: 280)
            detail(sel)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .onScreenShown(consumeParam)   // [fixedlayout] kept alive: every revisit
        .onChange(of: param) { consumeParam() }
        .onChange(of: sel) { _, s in if let s { PlaylistsUI.savedSelection = s } }
    }

    @ViewBuilder func detail(_ sel: String?) -> some View {
        if let sel, let shown = shown(sel) {
            PlaylistDetail(shown: shown)
        } else if store.playlists.isEmpty && store.rbPlaylists.isEmpty {
            EmptyState(PLS.noPlaylistsTitle, symbol: "music.note.list", message: PLS.noPlaylistsHow + "\n\n" + L("noPlaylists"),
                       actionTitle: L("newPlaylist")) { Task { await PlaylistActions.newPlaylist(model) } }
        } else {
            EmptyState(L("plPick"), symbol: "sidebar.left", message: PLS.newPlaylistDropTip)
        }
    }

    /// The route's id if it names something that exists, else the last one shown, else the first playlist.
    var resolvedSelection: String? {
        func valid(_ s: String?) -> String? {
            guard let s else { return nil }
            if let id = Int(s) { return store.playlist(id) != nil ? s : nil }
            if s.hasPrefix("rb:") { return store.rbPlaylists.contains { $0.id == s } ? s : nil }
            return nil
        }
        if let s = valid(param) { return s }
        if let s = valid(PlaylistsUI.savedSelection) { return s }
        let first = PlaylistLogic.outline(playlists: store.playlists, folders: store.folders, closed: [])
            .first { if case .playlist = $0 { return true } else { return false } }
        if case .playlist(let id, _)? = first { return String(id) }
        return nil
    }

    func shown(_ key: String) -> ShownPlaylist? {
        if let id = Int(key), let p = store.playlist(id) {
            return ShownPlaylist(key: key, name: p.name, ids: p.ids, summit: p, rb: nil,
                                 mirror: PlaylistLogic.mirror(of: p, rb: store.rbPlaylists))
        }
        if let rb = store.rbPlaylists.first(where: { $0.id == key }) {
            return ShownPlaylist(key: key, name: rb.name, ids: rb.ids, summit: nil, rb: rb, mirror: nil)
        }
        return nil
    }

    /// Selecting another playlist is a navigation step (Back returns to the previous one).
    func select(_ key: String) {
        guard key != resolvedSelection || router.route.param != key else { return }
        if router.route.param == nil { router.replaceParam(key) } else { router.go(.playlists, key) }
    }

    /// Open a playlist's folders when it's shown from elsewhere; "folder:<id>" starts renaming a new folder.
    func consumeParam() {
        guard router.screen == .playlists, let p = param else { return }
        if p.hasPrefix("folder:"), let id = Int(p.dropFirst(7)) {
            ui.open(PlaylistLogic.ancestors(of: store.folder(id)?.parent, folders: store.folders))
            ui.renaming = .folder(id)
            router.replaceParam(PlaylistsUI.savedSelection)
        } else if let id = Int(p), let pl = store.playlist(id) {
            ui.open(PlaylistLogic.ancestors(of: pl.folder, folders: store.folders))
        } else if p.hasPrefix("rb:"), let rb = store.rbPlaylists.first(where: { $0.id == p }) {
            var key = "rb", keys = ["rb"]
            for f in rb.folders { key += "/" + f; keys.append(key) }
            ui.closedRB.subtract(keys)
        }
    }
}

/// A 1 px divider you drag to resize the pane on its left (double-click resets).
struct PLPaneDivider: View {
    @Binding var width: Double
    var range: ClosedRange<Double>
    var defaultWidth: Double
    /// Dragging right makes the pane bigger (pane on the left); false for a pane on the right.
    var leftPane = true
    @State private var start: Double?
    @State private var hover = false

    var body: some View {
        Rectangle().fill(hover || start != nil ? Tokens.sign.opacity(0.6) : Tokens.line)
            .frame(width: 1)
            .overlay(Color.clear.frame(width: 7).contentShape(Rectangle())
                .onHover { h in hover = h; if h { NSCursor.resizeLeftRight.push() } else { NSCursor.pop() } }
                .gesture(DragGesture(minimumDistance: 1, coordinateSpace: .global)
                    .onChanged { g in
                        if start == nil { start = width }
                        let d = leftPane ? g.translation.width : -g.translation.width
                        width = min(max((start ?? width) + d, range.lowerBound), range.upperBound)
                    }
                    .onEnded { _ in start = nil })
                .onTapGesture(count: 2) { width = defaultWidth })
    }
}
