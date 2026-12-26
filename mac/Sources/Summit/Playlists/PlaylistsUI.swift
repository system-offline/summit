import AppKit
import SummitKit
import SummitUI
import SwiftUI

/// What's being dragged inside the playlist tree (playlist rows and folders). Track drags come on the pasteboard
/// (TrackDrag); these are in-process, so the tree knows what's moving while it validates drop targets.
enum PlaylistDragItem: Equatable {
    case playlist(Int)
    case folder(Int)
}

/// What's being renamed inline.
enum RenameTarget: Equatable {
    case playlist(Int)
    case folder(Int)
}

/// UI state of the Playlists screen that outlives the view (switching screens keeps it): open/closed folders,
/// inline rename, drag in progress, rekordbox status and running jobs.
@MainActor @Observable
final class PlaylistsUI {
    static let shared = PlaylistsUI()

    /// Closed Summit folder ids (folders are open by default). Persisted (`summit.closedFolders`).
    var closed: Set<Int> { didSet { save() } }
    /// Closed rekordbox folder keys ("rb", "rb/Gig/Warmup").
    var closedRB: Set<String> { didSet { save() } }
    var renaming: RenameTarget? {
        didSet { if let id = headerRename, renaming != .playlist(id) { headerRename = nil } }
    }
    /// The playlist whose name is edited in the header (the pencil, the title, the … menu, or a row that isn't in the
    /// list). Any other rename is edited in the list's row. Only one of the two opens a field: when both did, the
    /// second took the keyboard from the first, which ended the rename and closed both.
    private(set) var headerRename: Int?
    func renameInHeader(_ id: Int) { headerRename = id; renaming = .playlist(id) }
    var dragging: PlaylistDragItem? { didSet { if dragging != nil { watchDragEnd() } } }
    /// rekordbox status (refreshed after export / import / mirror, and every 20 s while mirroring).
    var rekordbox: RekordboxStatus?
    var job: Job?
    /// Suggestions drawer open (Build).
    var buildOpen: Bool { didSet { LibPrefs.set(buildOpen, "summit.pl.build") } }

    enum Job: Equatable { case export, importing, mirror, unmirror, follow }

    private init() {
        // [swlib] In FastPrefs (LibPrefs reads the old standard value once): a standard write re-evaluates every @AppStorage
        // view, and selecting a playlist wrote one.
        let raw = (LibPrefs.object("summit.pl.closedFolders") ?? UserDefaults.standard.object(forKey: "summit.closedFolders")) as? [Any] ?? []
        closed = Set(raw.compactMap { $0 as? Int })
        closedRB = Set(raw.compactMap { $0 as? String })
        buildOpen = LibPrefs.object("summit.pl.build") as? Bool ?? true
    }

    private func save() {
        let all: [Any] = closed.sorted() + closedRB.sorted()
        LibPrefs.set(all, "summit.pl.closedFolders")
    }

    /// The mirror's state (nil when not mirroring), from the freshest status we have.
    func mirrorState(_ library: LibraryStore) -> MirrorState? { (rekordbox ?? library.rekordbox)?.mirrorState }

    /// A folder the rekordbox mirror made (its root or one of its subfolders).
    static func isMirrored(folder id: Int, _ m: MirrorState?) -> Bool {
        guard let m else { return false }
        return m.root == id || (m.folders ?? []).contains(id)
    }

    /// How a folder is labelled: the mirror's root reads "rekordbox (mirror)", so it never looks like the user's own.
    static func displayName(_ f: Folder, _ m: MirrorState?) -> String {
        m?.root == f.id ? Strings.mirrorFolderName : f.name
    }

    /// Show the contents of these folders (opening a playlist from elsewhere opens its ancestors).
    func open(_ folders: [Int]) { let c = closed.subtracting(folders); if c != closed { closed = c } }

    /// Selected id as the route stores it: "12" or "rb:3".
    static var savedSelection: String? {
        get { LibPrefs.string("summit.pl.sel") }
        set { LibPrefs.set(newValue, "summit.pl.sel") }
    }

    /// SwiftUI drags have no "ended" callback: clear `dragging` once the mouse is up (dropped or cancelled).
    private var dragWatch: Task<Void, Never>?
    private func watchDragEnd() {
        dragWatch?.cancel()
        dragWatch = Task { @MainActor [weak self] in
            try? await Task.sleep(for: .milliseconds(300))
            while !Task.isCancelled {
                if NSEvent.pressedMouseButtons & 1 == 0 { self?.dragging = nil; return }
                try? await Task.sleep(for: .milliseconds(150))
            }
        }
    }
}

// MARK: - Actions shared by the Playlists screen, Tree and every track menu

@MainActor
enum PlaylistActions {
    /// Perform, with its browser on this playlist.
    static func mixInPerform(_ s: ShownPlaylist, router: Router) {
        let src: PerformBrowserSource? = s.summit.map { .playlist($0.id) } ?? s.rb.map { .rekordbox($0.key) }
        if let src {
            if let browser = PerformBrowserState.current { browser.source = src } else { FastPrefs.store.set(src.key, forKey: "perform.src") }
        }
        router.go(.perform)
    }

    /// Create a playlist (optionally with tracks / in a folder), open it and start renaming it inline.
    @discardableResult
    static func newPlaylist(_ model: AppModel, ids: [String] = [], folder: Int? = nil, open: Bool = true) async -> Int? {
        let store = model.playlists
        let name = PlaylistLogic.uniqueName(L("newPlaylist"), taken: store.playlists.map(\.name))
        guard let id = await store.create(name: name, ids: ids, folder: folder) else { return nil }
        let ui = PlaylistsUI.shared
        if let folder { ui.open(PlaylistLogic.ancestors(of: folder, folders: store.folders)) }
        if open {
            ui.renaming = .playlist(id)
            model.router.go(.playlists, String(id))
        }
        return id
    }

    /// [library] A new smart playlist (starts as "all tracks"): open it with the rule editor showing.
    @discardableResult
    static func newSmart(_ model: AppModel, folder: Int? = nil, rules: SmartNode = .group(any: false, [.rule(.tag)])) async -> Int? {
        let store = model.playlists
        let name = PlaylistLogic.uniqueName(SmartS.newSmart, taken: store.playlists.map(\.name))
        guard let id = await store.createSmart(name: name, rules: rules, folder: folder) else { return nil }
        if let p = store.playlist(id) { SmartEditorModel.shared.open(p, app: model) }
        model.router.go(.playlists, String(id))
        return id
    }

    @discardableResult
    static func newFolder(_ model: AppModel, parent: Int? = nil) async -> Int? {
        let store = model.playlists
        let name = PlaylistLogic.uniqueName(PLS.newFolder, taken: store.folders.filter { $0.parent == parent }.map(\.name))
        guard let id = await store.createFolder(name: name, parent: parent) else { return nil }
        PlaylistsUI.shared.open(PlaylistLogic.ancestors(of: parent, folders: store.folders))
        PlaylistsUI.shared.renaming = .folder(id)
        return id
    }

    /// Add tracks to a playlist with the web's toasts ("Added n to x" / "Already in x").
    static func add(_ ids: [String], to pid: Int, at index: Int? = nil, store: PlaylistStore, toasts: ToastCenter) {
        guard let p = store.playlist(pid) else { return }
        let have = Set(p.ids)
        let new = ids.filter { !have.contains($0) }
        if new.isEmpty { toasts.show(L("alreadyIn", ["x": p.name])); return }
        store.add(new, to: pid, at: index)
    }

    /// "path › name" for pickers.
    static func label(_ p: Playlist, _ store: PlaylistStore) -> String {
        (store.path(of: p.folder) + [p.name]).joined(separator: " › ")
    }

    /// Plant a tree from a track (Tree mode), from any screen.
    static func explore(_ trackID: String, model: AppModel) {
        if let i = model.library.index(of: trackID) { model.router.go(.tree, "track:\(i)") }
    }
}

// MARK: - "Add to playlist" menus (AppKit for TrackTable, SwiftUI for buttons)

@MainActor
enum PlaylistMenus {
    /// Right-click submenu: "Add n to…" with New playlist…, then every editable playlist nested by folder.
    /// ✓ marks playlists that already hold all of them. Use in any TrackTable `menu:`.
    static func addTo(_ ids: [String], model: AppModel, exclude: Int? = nil) -> TrackMenuItem {
        let store = model.playlists
        let want = Set(ids)
        func items(in folder: Int?) -> [TrackMenuItem] {
            var out: [TrackMenuItem] = []
            for f in store.folders(in: folder) {
                let sub = items(in: f.id)
                if !sub.isEmpty { out.append(.submenu(f.name, symbol: "folder", sub)) }
            }
            for p in store.playlists(in: folder) where p.kind == "playlist" && p.id != exclude {
                let has = want.isSubset(of: Set(p.ids))
                out.append(.action("\(p.name)  (\(p.ids.count))", symbol: has ? "checkmark" : nil, enabled: !has) {
                    PlaylistActions.add(ids, to: p.id, store: store, toasts: model.toasts)
                })
            }
            return out
        }
        // Folders whose ids are gone still show their playlists at the top level.
        let known = Set(store.folders.map(\.id))
        var top = items(in: nil)
        for p in store.playlists where p.kind == "playlist" && p.folder != nil && !known.contains(p.folder!) {
            top.append(.action("\(p.name)  (\(p.ids.count))") { PlaylistActions.add(ids, to: p.id, store: store, toasts: model.toasts) })
        }
        return .submenu(PLS.addNTo(ids.count), symbol: "text.badge.plus",
                        [.action(PLS.newPlaylistEllipsis, symbol: "plus") { Task { await PlaylistActions.newPlaylist(model, ids: ids) } },
                         .divider] + top)
    }
}

/// "Add to playlist" as a flat button that opens the nested picker (New playlist…, folders, playlists) as a native
/// menu at the pointer. Used by "Add all to…" and the selection bar.
struct PlaylistsAddButton: View {
    let ids: [String]
    var title: String
    var icon: String = "text.badge.plus"
    var compact = true
    var kind: FlatKind = .outline
    var exclude: Int?
    @Environment(AppModel.self) private var model

    var body: some View {
        Button {
            guard case let .submenu(_, _, items) = PlaylistMenus.addTo(ids, model: model, exclude: exclude) else { return }
            PopupMenu.show(items)
        } label: {
            if title.isEmpty { Image(systemName: icon) } else { Label(title, systemImage: icon) }
        }
        .buttonStyle(FlatButtonStyle(kind, compact: compact))
        .fixedSize()
        .disabled(ids.isEmpty)
    }
}

/// Pop up a native menu of TrackMenuItems at the mouse pointer.
@MainActor
enum PopupMenu {
    static func show(_ items: [TrackMenuItem]) {
        let m = NSMenu()
        m.autoenablesItems = false
        for i in items { m.addItem(item(i)) }
        m.popUp(positioning: nil, at: NSEvent.mouseLocation, in: nil)
    }

    static func item(_ i: TrackMenuItem) -> NSMenuItem { TrackMenuItem.nsMenuItem(i) }   // [menus] lazy submenus, cached symbols
}
