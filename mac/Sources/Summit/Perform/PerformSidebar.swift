import SummitKit
import SummitUI
import SwiftUI

/// Playlists inside Perform: All tracks, Liked (drop to like), New playlist (click or drop), Summit's playlists in
/// their folders (drop to add, double-click to rename, × to delete with undo), rekordbox's own (read-only).
/// [aklower] AppKit: `PerformSidebarView` (an NSTableView); the SwiftUI list stays for before / after screenshots.
struct PerformSidebar: View {
    let state: PerformBrowserState
    let model: PerformModel
    nonisolated(unsafe) static var legacy = ProcessInfo.processInfo.environment["AKLOWER_LEGACY"] != nil

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        if Self.legacy { PerformSidebarLegacy(state: state, model: model) } else { PerformSidebarHost(state: state, model: model) }
    }

    /// New playlist (auto-named) with these tracks; starts the inline rename.
    static func createPlaylist(ids: [String], playlists: PlaylistStore, state: PerformBrowserState, toasts: ToastCenter) async {
        let base = PerfS.newPlaylistName
        let names = Set(playlists.playlists.map(\.name))
        var name = base, k = 2
        while names.contains(name) { name = "\(base) \(k)"; k += 1 }
        guard let id = await playlists.create(name: name, ids: ids, announce: false) else { return }
        state.renaming = id
        if ids.isEmpty { state.source = .playlist(id) }
        toasts.show(PerfS.createdPlaylist(ids.count), undo: { [weak playlists] in playlists?.undoManager?.undo() })
    }
}

struct PerformSidebarLegacy: View {
    @Bindable var state: PerformBrowserState
    let model: PerformModel
    @Environment(LibraryStore.self) private var library
    @Environment(PlaylistStore.self) private var playlists
    @Environment(AppModel.self) private var app
    @AppStorage("perform.closedFolders") private var closedRaw = ""
    @AppStorage("perform.rbOpen") private var rbOpen = false

    private var closed: Set<Int> { Set(closedRaw.split(separator: ",").compactMap { Int($0) }) }
    private func toggle(_ f: Int) {
        var c = closed
        if c.contains(f) { c.remove(f) } else { c.insert(f) }
        closedRaw = c.sorted().map(String.init).joined(separator: ",")
    }

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        VStack(spacing: 0) {
            HStack {
                Text(PerfS.playlistsTitle).labelStyle(10, color: Tokens.sign, tracking: 2)
                Spacer()
                IconButton("plus", size: 11, help: PerfS.newPlaylistHelp) { create(state.selection.isEmpty ? [] : orderedSelection()) }
            }
            .padding(.leading, Tokens.s3).padding(.trailing, Tokens.s1)
            .frame(height: 38)
            Hairline()
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    PerformSourceRow(icon: "square.stack", name: PerfS.allTracks, count: library.tracks.count,
                              selected: state.source == .all, help: PerfS.allTracksHelp) { state.source = .all }
                    PerformSourceRow(icon: "heart", name: PerfS.liked, count: library.liked.count, selected: state.source == .liked,
                              help: PerfS.likedHelp, onDropIDs: { like($0) }) { state.source = .liked }
                    PerformSourceRow(icon: "plus.rectangle.on.rectangle", name: PerfS.newPlaylist, count: nil, selected: false,
                              accent: true, forceTarget: model.demoDrag, help: PerfS.newPlaylistDropHelp,
                              onDropIDs: { create($0) }) { create(state.selection.isEmpty ? [] : orderedSelection()) }
                    Hairline(color: Tokens.lineSoft).padding(.vertical, 4)
                    // [menus] One flat, lazy row list (was a recursive AnyView tree: every row of every folder built at
                    // once and rebuilt on any change, O(folders × playlists) filters per render).
                    ForEach(PlaylistLogic.outline(playlists: playlists.playlists, folders: playlists.folders, closed: closed), id: \.self) { r in
                        row(r)
                    }
                    if showRekordbox && !playlists.rbPlaylists.isEmpty {
                        Hairline(color: Tokens.lineSoft).padding(.vertical, 4)
                        Button { rbOpen.toggle() } label: {
                            HStack(spacing: 6) {
                                Image(systemName: rbOpen ? "chevron.down" : "chevron.right").font(.system(size: 8, weight: .bold))
                                Text(PerfS.rekordboxRO).labelStyle(9, tracking: 1.2)
                                Spacer()
                            }
                            .padding(.horizontal, Tokens.s3).frame(height: 24).contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        if rbOpen {
                            ForEach(playlists.rbPlaylists) { p in
                                PerformSourceRow(icon: "lock", name: p.name, count: p.ids.count, selected: state.source == .rekordbox(p.key),
                                          depth: 1, help: (p.folders + [p.name]).joined(separator: " › ")) {
                                    state.source = .rekordbox(p.key)
                                }
                            }
                        }
                    }
                }
                .padding(.vertical, 4)
            }
        }
        .onChange(of: playlists.playlists.map(\.id)) { _, ids in
            if case .playlist(let id) = state.source, !ids.contains(id) { state.source = .all }
        }
    }

    /// Folders the rekordbox mirror made (its root gets the "rekordbox (mirror)" name and the mirror icon).
    private var mirror: MirrorState? { library.rekordbox?.mirrorState }

    private var showRekordbox: Bool { (library.rekordbox?.mirror).map { $0.isNull } ?? true }

    private func orderedSelection() -> [String] {
        state.sourceTracks(library, playlists).map(\.id).filter { state.selection.contains($0) }
    }

    @ViewBuilder private func row(_ r: PlaylistLogic.Row) -> some View {
        switch r {
        case let .folder(id, depth, count, open):
            if let f = playlists.folder(id) { folderRow(f, depth: depth, open: open, empty: count == 0 && playlists.folders(in: id).isEmpty) }
        case let .playlist(id, depth):
            if let p = playlists.playlist(id) { PerformPlaylistRow(p: p, depth: depth, state: state, model: model) }
        case .rbFolder, .rbPlaylist:
            EmptyView()
        }
    }

    @ViewBuilder private func folderRow(_ f: Folder, depth: Int, open: Bool, empty: Bool) -> some View {
        let mirror = mirror
        let mirrored = f.id == mirror?.root || (mirror?.folders ?? []).contains(f.id)
        Button { toggle(f.id) } label: {
            HStack(spacing: 6) {
                Image(systemName: open ? "chevron.down" : "chevron.right").font(.system(size: 8, weight: .bold))
                    .foregroundStyle(Tokens.faint).frame(width: 10)
                Image(systemName: mirrored ? MirrorIcon.folder : "folder").font(.system(size: 10.5)).foregroundStyle(Tokens.muted)
                Text(f.id == mirror?.root ? Strings.mirrorFolderName : f.name).font(Typo.body(12)).foregroundStyle(Tokens.muted).lineLimit(1)
                if mirrored { MirrorMark() }
                Spacer()
            }
            .padding(.leading, Tokens.s3 + CGFloat(depth) * 12).padding(.trailing, Tokens.s2)
            .frame(height: 24).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .help(mirrored ? Strings.mirrorTip + " · " + PerfS.folderHelp : PerfS.folderHelp)
        if open && empty {
            Text(PerfS.emptyFolder).font(Typo.body(11)).foregroundStyle(Tokens.faint)
                .padding(.leading, Tokens.s3 + CGFloat(depth + 1) * 12 + 16).frame(height: 20)
        }
    }

    private func create(_ ids: [String]) {
        Task { await PerformSidebar.createPlaylist(ids: ids, playlists: playlists, state: state, toasts: app.toasts) }
    }

    private func like(_ ids: [String]) {
        let new = ids.filter { !library.isLiked($0) }
        guard !new.isEmpty else { app.toasts.show(PerfS.alreadyLiked); return }
        for id in new { library.setLiked(id, true, undoable: false) }
        let lib = library
        app.undoManager.registerUndo(withTarget: lib) { l in MainActor.assumeIsolated { for id in new { l.setLiked(id, false, undoable: false) } } }
        app.undoManager.setActionName(PerfS.like)
        app.toasts.show(PerfS.likedN(new.count), undo: { [weak app] in app?.undoManager.undo() })
    }
}

/// One source row; a drop target when `onDropIDs` is set (lights up while tracks hover over it).
struct PerformSourceRow: View {
    let icon: String
    let name: String
    let count: Int?
    let selected: Bool
    var depth = 0
    var accent = false
    var forceTarget = false
    var help: String
    var onDropIDs: (([String]) -> Void)?
    let action: () -> Void
    @State private var hover = false
    @State private var targeted = false

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        let lit = targeted || forceTarget
        HStack(spacing: 7) {
            Image(systemName: icon).font(.system(size: 10.5)).foregroundStyle(accent || lit ? Tokens.sign : selected ? Tokens.hi : Tokens.muted)
                .frame(width: 14)
            Text(name).font(Typo.body(12.5, selected ? .semibold : .regular))
                .foregroundStyle(lit ? Tokens.hi : selected ? Tokens.hi : accent ? Tokens.tube : Tokens.text).lineLimit(1)
            Spacer(minLength: 4)
            if let count { Text("\(count)").font(Typo.mono(10)).foregroundStyle(Tokens.faint) }
        }
        .padding(.leading, Tokens.s3 + CGFloat(depth) * 12).padding(.trailing, Tokens.s2)
        .frame(height: 26)
        .background(lit ? Tokens.sign.opacity(0.28) : selected ? Tokens.selection : hover ? Tokens.hover : .clear)
        .overlay(alignment: .leading) { if selected || lit { Rectangle().fill(Tokens.sign).frame(width: 2) } }
        .contentShape(Rectangle())
        .onHover { hover = $0 }
        .onTapGesture(perform: action)
        .help(help)
        .modifier(PerformDropIDs(targeted: $targeted, onDropIDs: onDropIDs))
    }
}

struct PerformDropIDs: ViewModifier {
    @Binding var targeted: Bool
    let onDropIDs: (([String]) -> Void)?
    func body(content: Content) -> some View {
        let _ = BodyProbe.hit(#fileID, #line)
        if let onDropIDs {
            content.onDrop(of: [TrackDrag.utType], isTargeted: $targeted) { providers in
                TrackDrag.ids(from: providers) { ids in if !ids.isEmpty { onDropIDs(ids) } }
            }
        } else {
            content
        }
    }
}

struct PerformPlaylistRow: View {
    let p: Playlist
    let depth: Int
    @Bindable var state: PerformBrowserState
    let model: PerformModel
    @Environment(PlaylistStore.self) private var playlists
    @State private var hover = false
    @State private var targeted = false
    @State private var draft = ""
    @FocusState private var focus: Bool

    private var readOnly: Bool { p.isRekordboxMirror }
    private var selected: Bool { state.source == .playlist(p.id) }

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        HStack(spacing: 7) {
            Image(systemName: p.isSmart ? "line.3.horizontal.decrease.circle" : "music.note.list")   // [library] smart icon
                .font(.system(size: 10.5)).foregroundStyle(selected || targeted ? Tokens.hi : p.isSmart ? Tokens.cyan : Tokens.muted)
                .frame(width: 14)
            if state.renaming == p.id {
                TextField("", text: $draft)
                    .textFieldStyle(.plain).font(Typo.body(12.5)).foregroundStyle(Tokens.hi)
                    .focused($focus)
                    .onAppear { draft = p.name; DispatchQueue.main.async { focus = true } }
                    .onSubmit { commit() }
                    .onExitCommand { state.renaming = nil }
                    .onChange(of: focus) { _, f in if !f && state.renaming == p.id { commit() } }
                    .overlay(alignment: .bottom) { Rectangle().fill(Tokens.sign).frame(height: 1).offset(y: 3) }
            } else {
                Text(p.name).font(Typo.body(12.5, selected ? .semibold : .regular))
                    .foregroundStyle(selected || targeted ? Tokens.hi : Tokens.text).lineLimit(1)
            }
            if readOnly {
                MirrorMark()
            }
            Spacer(minLength: 4)
            if hover && !readOnly && state.renaming != p.id {
                Image(systemName: "xmark").font(.system(size: 8.5, weight: .bold)).foregroundStyle(Tokens.muted)
                    .frame(width: 16, height: 16).contentShape(Rectangle())
                    .onTapGesture { delete() }
                    .help(PerfS.deletePlaylistHelp)
            } else {
                Text("\(p.ids.count)").font(Typo.mono(10)).foregroundStyle(Tokens.faint)
            }
        }
        .padding(.leading, Tokens.s3 + CGFloat(depth) * 12).padding(.trailing, Tokens.s2)
        .frame(height: 26)
        .background(targeted ? Tokens.sign.opacity(0.28) : state.flash == p.id ? Tokens.green.opacity(0.2) : selected ? Tokens.selection : hover ? Tokens.hover : .clear)
        .overlay(alignment: .leading) { if selected || targeted { Rectangle().fill(Tokens.sign).frame(width: 2) } }
        .contentShape(Rectangle())
        .onHover { hover = $0 }
        .onTapGesture(count: 2) { if !readOnly { state.renaming = p.id } }
        .simultaneousGesture(TapGesture().onEnded { state.source = .playlist(p.id) })
        .help(readOnly ? Strings.mirrorTip : p.isSmart ? p.smartRules.sentence() : PerfS.playlistRowHelp)
        .contextMenu {
            Button(PerfS.open) { state.source = .playlist(p.id) }
            if !readOnly {
                Button(PerfS.rename) { state.renaming = p.id }
                Button(PerfS.delete) { delete() }
            }
        }
        .modifier(PerformDropIDs(targeted: $targeted, onDropIDs: readOnly || p.isSmart ? nil : { ids in   // [library] smart: rules decide
            playlists.add(ids, to: p.id)
            state.flash = p.id
            Task { try? await Task.sleep(for: .milliseconds(600)); if state.flash == p.id { state.flash = nil } }
        }))
        .animation(Tokens.quick, value: state.flash)
    }

    private func commit() {
        let n = draft.trimmingCharacters(in: .whitespaces)
        state.renaming = nil
        if !n.isEmpty && n != p.name { playlists.rename(p.id, to: n) }
    }

    private func delete() {
        if selected { state.source = .all }
        playlists.delete(p.id)
    }
}
