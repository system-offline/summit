import AppKit
import SummitKit
import SummitUI
import SwiftUI
import UniformTypeIdentifiers

/// The left pane: header (＋ playlist, ＋ folder), a "New playlist" drop target, the folder tree with drag-to-file,
/// rekordbox's read-only playlists, hints, and the rekordbox footer.
struct PlaylistTree: View {
    let selected: String?
    let select: (String) -> Void
    @Environment(AppModel.self) private var model
    @Environment(PlaylistStore.self) private var store
    @State private var ui = PlaylistsUI.shared
    @State private var topTargeted = false

    var body: some View {
        let mirroring = ui.rekordbox?.mirrorState != nil
        let rows = PlaylistLogic.outline(playlists: store.playlists, folders: store.folders, closed: ui.closed)
        let rbRows = mirroring ? [] : PlaylistLogic.rbOutline(store.rbPlaylists, closed: ui.closedRB)
        VStack(spacing: 0) {
            header
            Hairline()
            ScrollViewReader { proxy in
                ScrollView(.vertical) {
                    LazyVStack(alignment: .leading, spacing: 0) {
                        NewPlaylistDropRow().uiAnchor("pl.new")
                            .padding(.vertical, Tokens.s1)
                        ForEach(rows, id: \.self) { r in
                            PLTreeRow(row: r, selected: selected, select: select).id(rowID(r))
                        }
                        if ui.dragging != nil { topLevelStrip }
                        if !rbRows.isEmpty {
                            Hairline().padding(.vertical, Tokens.s2)
                            ForEach(rbRows, id: \.self) { r in
                                PLTreeRow(row: r, selected: selected, select: select).id(rowID(r))
                            }
                        }
                        hints
                    }
                    .padding(.bottom, Tokens.s3)
                }
                .scrollIndicators(.automatic)
                .onAppear { if let s = selected { proxy.scrollTo(s, anchor: .center) } }
            }
            Hairline()
            RekordboxFooter(select: select)
        }
        .background(Tokens.panel)
    }

    func rowID(_ r: PlaylistLogic.Row) -> String {
        switch r {
        case .folder(let id, _, _, _): return "folder:\(id)"
        case .playlist(let id, _): return String(id)
        case .rbFolder(let k, _, _, _, _): return k
        case .rbPlaylist(let id, _): return id
        }
    }

    var header: some View {
        HStack(spacing: Tokens.s2) {
            Text(L("playlists")).labelStyle(10.5, color: Tokens.muted, tracking: 1.8).lineLimit(1).fixedSize()
            Spacer(minLength: 0)
            IconButton("plus", size: 13, help: PLS.newPlaylistTip) { Task { await PlaylistActions.newPlaylist(model) } }
            IconButton("line.3.horizontal.decrease.circle", size: 13, help: SmartS.smartTip) {   // [library] new smart playlist
                Task { await PlaylistActions.newSmart(model) }
            }
            .uiAnchor("pl.newSmart")
            Button { Task { await PlaylistActions.newFolder(model) } } label: {
                Label(PLS.folderButton, systemImage: "folder.badge.plus")
            }
            .buttonStyle(FlatButtonStyle(.ghost, compact: true))
            .fixedSize()   // [library] never truncate next to the smart-playlist icon
            .tip(PLS.newFolderTip)
        }
        .padding(.horizontal, Tokens.s3).frame(height: 40)
    }

    /// While dragging a playlist or folder: drop here to move it to the top level.
    var topLevelStrip: some View {
        Text(L("topLevel"))
            .font(Typo.small).foregroundStyle(topTargeted ? Tokens.tube : Tokens.muted)
            .frame(maxWidth: .infinity).frame(height: 34)
            .background(topTargeted ? Tokens.sign.opacity(0.16) : .clear)
            .overlay(RoundedRectangle(cornerRadius: Tokens.radius)
                .strokeBorder(topTargeted ? Tokens.sign : Tokens.line, style: StrokeStyle(lineWidth: 1, dash: [4, 3])))
            .padding(.horizontal, Tokens.s2).padding(.top, Tokens.s2)
            .onDrop(of: [.plainText], delegate: PLDrop(
                targeted: $topTargeted,
                accepts: { _ in
                    switch ui.dragging {
                    case .playlist(let id): return store.playlist(id)?.folder != nil
                    case .folder(let id): return PlaylistLogic.canMove(folder: id, into: nil, folders: store.folders)
                    case nil: return false
                    }
                },
                perform: { _ in
                    switch ui.dragging {
                    case .playlist(let id): store.move(playlist: id, toFolder: nil)
                    case .folder(let id): store.moveFolder(id, to: nil)
                    case nil: return false
                    }
                    ui.dragging = nil
                    return true
                }))
            .transition(.opacity)
    }

    @ViewBuilder var hints: some View {
        VStack(alignment: .leading, spacing: Tokens.s2) {
            if !store.folders.isEmpty { Text(L("dragToFolder")) }
            Text(L("exportHint"))
        }
        .font(Typo.body(10.5)).foregroundStyle(Tokens.faint)
        .fixedSize(horizontal: false, vertical: true)
        .padding(.horizontal, Tokens.s3).padding(.top, Tokens.s4)
    }
}

// MARK: - drop delegate

/// A drop target that lights up only for what it accepts (validated while hovering, so folders never highlight
/// when you drag a folder over its own subfolders).
struct PLDrop: DropDelegate {
    @Binding var targeted: Bool
    let accepts: (DropInfo) -> Bool
    let perform: (DropInfo) -> Bool

    func validateDrop(info: DropInfo) -> Bool { accepts(info) }
    func dropEntered(info: DropInfo) { targeted = accepts(info) }
    func dropExited(info: DropInfo) { targeted = false }
    func dropUpdated(info: DropInfo) -> DropProposal? { accepts(info) ? DropProposal(operation: .move) : DropProposal(operation: .forbidden) }
    func performDrop(info: DropInfo) -> Bool { targeted = false; return accepts(info) && perform(info) }
}

extension DropInfo {
    var hasTracks: Bool { hasItemsConforming(to: [TrackDrag.utType]) }
    /// Read the dragged track ids (async; calls back on the main actor).
    func trackIDs(_ done: @escaping @MainActor ([String]) -> Void) -> Bool {
        TrackDrag.ids(from: itemProviders(for: [TrackDrag.utType]), done)
    }
}

// MARK: - "New playlist" drop target

/// Always visible at the top of the tree: click for an empty playlist, or drop songs to start one with them.
struct NewPlaylistDropRow: View {
    @Environment(AppModel.self) private var model
    @State private var targeted = false
    @State private var hover = false

    var body: some View {
        Button { Task { await PlaylistActions.newPlaylist(model) } } label: {
            HStack(spacing: Tokens.s2) {
                Image(systemName: "plus").font(.system(size: 11, weight: .semibold))
                VStack(alignment: .leading, spacing: 1) {
                    Text(PLS.newPlaylistDrop).font(Typo.body(12, .medium))
                    Text(PLS.newPlaylistDropHint).font(Typo.body(10.5)).foregroundStyle(targeted ? Tokens.tube : Tokens.faint)
                }
                Spacer(minLength: 0)
            }
            .foregroundStyle(targeted ? Tokens.hi : hover ? Tokens.text : Tokens.muted)
            .padding(.horizontal, Tokens.s3).frame(height: 40)
            // A ghost row: no box; tinted only while hovered or while songs are dragged over it.
            .background(targeted ? Tokens.sign.opacity(0.2) : hover ? Tokens.tint(0.04) : .clear)
            .overlay(alignment: .leading) { if targeted { Rectangle().fill(Tokens.sign).frame(width: 2) } }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hover = $0 }
        .tip(PLS.newPlaylistDropTip, key: "⌘N")
        .onDrop(of: [TrackDrag.utType], delegate: PLDrop(targeted: $targeted, accepts: { $0.hasTracks }, perform: { info in
            info.trackIDs { ids in Task { await PlaylistActions.newPlaylist(model, ids: ids) } }
        }))
        .animation(Tokens.quick, value: targeted)
    }
}

// MARK: - one row

struct PLTreeRow: View {
    let row: PlaylistLogic.Row
    let selected: String?
    let select: (String) -> Void
    @Environment(AppModel.self) private var model
    @Environment(PlaylistStore.self) private var store
    @Environment(LibraryStore.self) private var library
    @State private var ui = PlaylistsUI.shared
    @State private var hover = false
    @State private var targeted = false

    static let indent: CGFloat = 16

    var body: some View {
        switch row {
        case let .folder(id, depth, count, open): folderRow(id, depth, count, open)
        case let .playlist(id, depth): playlistRow(id, depth)
        case let .rbFolder(key, name, depth, count, open): rbFolderRow(key, name, depth, count, open)
        case let .rbPlaylist(id, depth): rbPlaylistRow(id, depth)
        }
    }

    // MARK: folder

    @ViewBuilder func folderRow(_ id: Int, _ depth: Int, _ count: Int, _ open: Bool) -> some View {
        folderRowBody(id, depth, count, open).uiAnchor("pl.folder.\(id)")
    }

    @ViewBuilder func folderRowBody(_ id: Int, _ depth: Int, _ count: Int, _ open: Bool) -> some View {
        if let f = store.folder(id) {
            let dimmed = ui.dragging == .folder(id)
            let ms = ui.mirrorState(library)
            let mirrored = PlaylistsUI.isMirrored(folder: id, ms)
            HStack(spacing: 6) {
                Image(systemName: open ? "chevron.down" : "chevron.right")
                    .font(.system(size: 8.5, weight: .bold)).foregroundStyle(Tokens.faint).frame(width: 10)
                Image(systemName: mirrored ? MirrorIcon.folder : open ? "folder" : "folder.fill")
                    .font(.system(size: 11)).foregroundStyle(mirrored ? Tokens.tube.opacity(0.8) : Tokens.cyan.opacity(0.85))
                if ui.renaming == .folder(id) {
                    PLInlineName(initial: f.name) { store.renameFolder(id, to: $0) } done: { ui.renaming = nil }
                } else {
                    Text(PlaylistsUI.displayName(f, ms)).font(Typo.body(12.5, .semibold))
                        .foregroundStyle(mirrored ? Tokens.muted : Tokens.text).lineLimit(1).truncationMode(.tail)
                        .layoutPriority(1)
                    Text("· \(count.formatted())").font(Typo.mono(10.5)).foregroundStyle(Tokens.faint).lineLimit(1).fixedSize()
                        .help(L("nPlaylists", ["n": count.formatted()]))
                    if mirrored && ms?.root == id { MirrorMark() }   // subfolders: the icon is enough
                }
                Spacer(minLength: 0)
                if hover && ui.renaming != .folder(id) && ui.dragging == nil {
                    HStack(spacing: 2) {
                        IconButton("plus", size: 11, help: PLS.newPlaylistInside) {
                            Task { await PlaylistActions.newPlaylist(model, folder: id) }
                        }
                        IconButton("folder.badge.plus", size: 11, help: PLS.newSubfolder) {
                            Task { await PlaylistActions.newFolder(model, parent: id) }
                        }
                        IconButton("pencil", size: 11, help: PLS.rename) { ui.renaming = .folder(id) }
                        IconButton("xmark", size: 11, help: PLS.deleteFolderTip) { store.deleteFolder(id) }
                    }
                }
            }
            .padding(.leading, Tokens.s3 + CGFloat(depth) * Self.indent).padding(.trailing, Tokens.s2)
            .frame(height: 28)
            .background(targeted ? Tokens.sign.opacity(0.2) : hover ? Tokens.tint(0.035) : .clear)
            .overlay(RoundedRectangle(cornerRadius: Tokens.radius).strokeBorder(targeted ? Tokens.sign : .clear, lineWidth: 1))
            .opacity(dimmed ? 0.4 : 1)
            .contentShape(Rectangle())
            .onHover { hover = $0 }
            .onTapGesture {
                guard ui.renaming != .folder(id) else { return }
                if open { ui.closed.insert(id) } else { ui.closed.remove(id) }
            }
            .help(PLS.dropOnFolder(f.name))
            .contextMenu {
                Button(PLS.newPlaylistInside) { Task { await PlaylistActions.newPlaylist(model, folder: id) } }
                Button(PLS.newSubfolder) { Task { await PlaylistActions.newFolder(model, parent: id) } }
                Divider()
                Button(PLS.renameFolder) { ui.renaming = .folder(id) }
                if f.parent != nil { Button(PLS.moveToTop) { store.moveFolder(id, to: nil) } }
                Divider()
                Button(PLS.deleteFolderTip) { store.deleteFolder(id) }
            }
            .onDrag {
                ui.dragging = .folder(id)
                return NSItemProvider(object: "summit-folder:\(id)" as NSString)
            }
            .onDrop(of: [.plainText, TrackDrag.utType], delegate: PLDrop(
                targeted: $targeted,
                accepts: { info in
                    switch ui.dragging {
                    case .playlist(let p): return store.playlist(p)?.folder != id
                    case .folder(let g): return PlaylistLogic.canMove(folder: g, into: id, folders: store.folders)
                    case nil: return info.hasTracks
                    }
                },
                perform: { info in
                    switch ui.dragging {
                    case .playlist(let p): store.move(playlist: p, toFolder: id)
                    case .folder(let g): store.moveFolder(g, to: id)
                    case nil:
                        // Songs dropped on a folder start a new playlist inside it.
                        return info.trackIDs { ids in Task { await PlaylistActions.newPlaylist(model, ids: ids, folder: id) } }
                    }
                    ui.dragging = nil
                    ui.open([id])
                    return true
                }))
        }
    }

    // MARK: playlist

    @ViewBuilder func playlistRow(_ id: Int, _ depth: Int) -> some View {
        playlistRowBody(id, depth).uiAnchor("pl.row.\(id)")
    }

    @ViewBuilder func playlistRowBody(_ id: Int, _ depth: Int) -> some View {
        if let p = store.playlist(id) {
            let on = selected == String(id)
            let mirror = PlaylistLogic.mirror(of: p, rb: store.rbPlaylists)
            let short = mirror.map { $0.following && ($0.total ?? 0) > p.ids.count } ?? false
            HStack(spacing: 7) {
                Color.clear.frame(width: 10)
                if p.isSmart {   // [library] smart playlists: their own icon
                    Image(systemName: "line.3.horizontal.decrease.circle").font(.system(size: 13, weight: .medium))
                        .foregroundStyle(Tokens.cyan).frame(width: 18, height: 18)
                } else {
                    Art(id: p.ids.first, size: 18)
                }
                if ui.renaming == .playlist(id) {
                    PLInlineName(initial: p.name) { store.rename(id, to: $0) } done: { ui.renaming = nil }
                } else {
                    Text(p.name).font(Typo.body(12.5, on ? .medium : .regular))
                        .foregroundStyle(on ? Tokens.hi : Tokens.text).lineLimit(1).truncationMode(.tail)
                    if p.kind == "flow" { Text("· flow").font(Typo.small).foregroundStyle(Tokens.faint) }
                    if mirror?.following == true { MirrorMark() }
                }
                Spacer(minLength: 4)
                Text(short ? "\(p.ids.count.formatted())/\((mirror?.total ?? 0).formatted())" : p.ids.count.formatted())
                    .font(Typo.mono(10.5)).foregroundStyle(on ? Tokens.tube : Tokens.faint)
                    .help(short ? L("rbPlTip", ["n": p.ids.count.formatted(), "t": (mirror?.total ?? 0).formatted()]) : PLS.nTracks(p.ids.count))
            }
            .padding(.leading, Tokens.s3 + CGFloat(depth) * Self.indent).padding(.trailing, Tokens.s3)
            .frame(height: 28)
            .background(targeted ? Tokens.sign.opacity(0.22) : on ? Tokens.sign.opacity(0.14) : hover ? Tokens.tint(0.035) : .clear)
            .overlay(alignment: .leading) { if on { Rectangle().fill(Tokens.sign).frame(width: 2).shadow(color: Tokens.sign, radius: 4) } }
            .overlay(RoundedRectangle(cornerRadius: Tokens.radius).strokeBorder(targeted ? Tokens.sign : .clear, lineWidth: 1))
            .shadow(color: targeted ? Tokens.sign.opacity(0.5) : .clear, radius: 5)
            .opacity(ui.dragging == .playlist(id) ? 0.4 : 1)
            .contentShape(Rectangle())
            .onHover { hover = $0 }
            .onTapGesture(count: 2) { ui.renaming = .playlist(id) }
            .simultaneousGesture(TapGesture().onEnded { if ui.renaming != .playlist(id) { select(String(id)) } })
            .help(ui.dragging == nil ? PLS.dropOnPlaylist(p.name) : "")
            .contextMenu {
                Button(PLS.play) { model.player.play(ids: p.ids, startAt: 0, label: p.name) }
                Button(PLS.shuffle) { model.player.play(ids: p.ids.shuffled(), startAt: 0, label: PLS.shuffled(p.name)) }
                Divider()
                Button(PLS.rename) { ui.renaming = .playlist(id) }
                if p.isSmart {   // [library]
                    Button(SmartS.editRules) { SmartEditorModel.shared.open(p, app: model); select(String(id)) }
                    Button(SmartS.convert) { Task { if let n = await store.snapshot(id) { select(String(n)) } } }
                }
                Menu(PLS.moveTo) {
                    Button(L("topLevelShort")) { store.move(playlist: id, toFolder: nil) }.disabled(p.folder == nil)
                    FolderMenuLevel(parent: nil) { store.move(playlist: id, toFolder: $0) }
                }
                Divider()
                Button(PLS.delete) { store.delete(id) }
            }
            .onDrag {
                ui.dragging = .playlist(id)
                return NSItemProvider(object: "summit-playlist:\(id)" as NSString)
            }
            .onDrop(of: [TrackDrag.utType], delegate: PLDrop(
                targeted: $targeted,
                accepts: { info in ui.dragging == nil && info.hasTracks && p.kind == "playlist" },
                perform: { info in
                    info.trackIDs { ids in PlaylistActions.add(ids, to: id, store: store, toasts: model.toasts) }
                }))
            .animation(Tokens.quick, value: targeted)
        }
    }

    // MARK: rekordbox (read only)

    func rbFolderRow(_ key: String, _ name: String, _ depth: Int, _ count: Int, _ open: Bool) -> some View {
        HStack(spacing: 6) {
            Image(systemName: open ? "chevron.down" : "chevron.right")
                .font(.system(size: 8.5, weight: .bold)).foregroundStyle(Tokens.faint).frame(width: 10)
            Image(systemName: depth == 0 ? "opticaldiscdrive" : "folder").font(.system(size: 11)).foregroundStyle(Tokens.faint)
            Text(name).font(Typo.body(12.5, .semibold)).foregroundStyle(Tokens.muted).lineLimit(1)
            Text("· \(depth == 0 ? L("nPlaylists", ["n": count]) : String(count))").font(Typo.mono(10.5)).foregroundStyle(Tokens.faint)
                .lineLimit(1).fixedSize()
            Spacer(minLength: 0)
            if depth == 0 { Image(systemName: "lock").font(.system(size: 9)).foregroundStyle(Tokens.faint).help(PLS.readOnly) }
        }
        .padding(.leading, Tokens.s3 + CGFloat(depth) * Self.indent).padding(.trailing, Tokens.s3)
        .frame(height: 28)
        .background(hover ? Tokens.tint(0.035) : .clear)
        .contentShape(Rectangle())
        .onHover { hover = $0 }
        .onTapGesture { if open { ui.closedRB.insert(key) } else { ui.closedRB.remove(key) } }
    }

    @ViewBuilder func rbPlaylistRow(_ id: String, _ depth: Int) -> some View {
        if let p = store.rbPlaylists.first(where: { $0.id == id }) {
            let on = selected == id
            HStack(spacing: 7) {
                Color.clear.frame(width: 10)
                Text(p.name).font(Typo.body(12.5)).foregroundStyle(on ? Tokens.hi : Tokens.muted).lineLimit(1)
                Spacer(minLength: 4)
                Text(p.ids.count < p.total ? "\(p.ids.count.formatted())/\(p.total.formatted())" : p.ids.count.formatted())
                    .font(Typo.mono(10.5)).foregroundStyle(on ? Tokens.tube : Tokens.faint)
            }
            .padding(.leading, Tokens.s3 + CGFloat(depth) * Self.indent).padding(.trailing, Tokens.s3)
            .frame(height: 28)
            .background(on ? Tokens.sign.opacity(0.14) : hover ? Tokens.tint(0.035) : .clear)
            .overlay(alignment: .leading) { if on { Rectangle().fill(Tokens.sign).frame(width: 2) } }
            .contentShape(Rectangle())
            .onHover { hover = $0 }
            .onTapGesture { select(id) }
            .help(PLS.rbRowTipRO + " · " + L("rbPlTip", ["n": p.ids.count.formatted(), "t": p.total.formatted()]))
        }
    }
}

/// "Move to" submenu: every folder, nested.
struct FolderMenuLevel: View {
    let parent: Int?
    let pick: (Int) -> Void
    @Environment(PlaylistStore.self) private var store
    var body: some View {
        ForEach(store.folders(in: parent)) { f in
            if store.folders(in: f.id).isEmpty {
                Button(f.name) { pick(f.id) }
            } else {
                Menu(f.name) {
                    Button(f.name) { pick(f.id) }
                    Divider()
                    FolderMenuLevel(parent: f.id, pick: pick)
                }
            }
        }
    }
}

/// A text field that renames in place: Return or clicking away commits, Esc cancels. Focused and selected at once.
struct PLInlineName: View {
    let initial: String
    let commit: (String) -> Void
    let done: () -> Void
    @State private var text = ""
    @FocusState private var focused: Bool
    @State private var finished = false

    var body: some View {
        TextField("", text: $text)
            .textFieldStyle(.plain)
            .font(Typo.body(12.5, .medium))
            .foregroundStyle(Tokens.hi)
            .padding(.horizontal, 4).frame(height: 20)
            .background(Tokens.ink)
            .overlay(RoundedRectangle(cornerRadius: Tokens.radius).strokeBorder(Tokens.sign, lineWidth: 1))
            .focused($focused)
            .onAppear {
                text = initial
                DispatchQueue.main.async {
                    focused = true
                    // Select all so typing replaces the placeholder name.
                    DispatchQueue.main.async { NSApp.windows.first { $0.isKeyWindow }?.firstResponder.flatMap { $0 as? NSTextView }?.selectAll(nil) }
                }
            }
            .onSubmit { finish(true) }
            .onExitCommand { finish(false) }
            .onChange(of: focused) { _, f in if !f { finish(true) } }
    }

    func finish(_ save: Bool) {
        guard !finished else { return }
        finished = true
        let t = text.trimmingCharacters(in: .whitespacesAndNewlines)
        if save, !t.isEmpty, t != initial { commit(t) }
        done()
    }
}
