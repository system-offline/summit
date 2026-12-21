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

    /// What the rows show besides the outline (names, counts, first tracks, mirror marks): a change redraws them.
    var stamp: Int {
        var h = Hasher()
        for p in store.playlists { h.combine(p.id); h.combine(p.name); h.combine(p.ids.count); h.combine(p.ids.first); h.combine(p.kind); h.combine(p.folder) }
        for f in store.folders { h.combine(f); }
        for r in store.rbPlaylists { h.combine(r.id); h.combine(r.ids.count); h.combine(r.total) }
        h.combine(ui.mirrorState(model.library)?.root)
        return h.finalize()
    }

    var body: some View {
        let mirroring = ui.rekordbox?.mirrorState != nil
        let rows = PlaylistLogic.outline(playlists: store.playlists, folders: store.folders, closed: ui.closed)
        let rbRows = mirroring ? [] : PlaylistLogic.rbOutline(store.rbPlaylists, closed: ui.closedRB)
        VStack(spacing: 0) {
            header
            Hairline()
            // [aklists] AppKit list (NSTableView): reused rows, native menus / rename, no SwiftUI per row.
            PlaylistTreeList(rows: rows, rbRows: rbRows, selected: selected, select: select, model: model,
                             renaming: ui.renaming, dragging: ui.dragging, stamp: stamp, showFolderHint: !store.folders.isEmpty)
            Hairline()
            RekordboxFooter(select: select)
        }
        .background(Tokens.panel)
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
