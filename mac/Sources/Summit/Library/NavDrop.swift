import SummitKit
import SummitUI
import SwiftUI

// Dragging tracks over the sidebar (Library agent; used by Shell/Sidebar.swift NavItem via `.navTrackDrop(screen)`):
// - Liked: drop to like them (undoable).
// - Playlists, Perform, Tree: hold the drag over the item for a moment and that screen opens under the pointer
//   (spring-loading, like Finder folders), so the songs can be dropped on a playlist / a deck there.
// - Playlists: dropping right on the item opens a menu at the pointer: the last playlist used, a new playlist, or any.

extension View {
    func navTrackDrop(_ screen: Screen) -> some View { modifier(NavTrackDrop(screen: screen)) }
}

private struct NavTrackDrop: ViewModifier {
    let screen: Screen
    @Environment(AppModel.self) private var model
    @State private var targeted = false

    func body(content: Content) -> some View {
        if [.liked, .playlists, .perform, .tree].contains(screen) {
            content
                .overlay { if targeted { Rectangle().strokeBorder(Tokens.sign, lineWidth: 1).allowsHitTesting(false) } }
                .onDrop(of: [TrackDrag.utType], delegate: NavDropDelegate(screen: screen, model: model, targeted: $targeted))
        } else {
            content
        }
    }
}

@MainActor
private struct NavDropDelegate: DropDelegate {
    let screen: Screen
    let model: AppModel
    @Binding var targeted: Bool

    func validateDrop(info: DropInfo) -> Bool { info.hasItemsConforming(to: [TrackDrag.utType]) }

    func dropEntered(info: DropInfo) {
        targeted = true
        guard screen != .liked else { return }
        let s = screen
        Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(550))
            if targeted, model.router.screen != s { model.router.go(s) }
        }
    }

    func dropExited(info: DropInfo) { targeted = false }

    func dropUpdated(info: DropInfo) -> DropProposal? { DropProposal(operation: [.liked, .playlists].contains(screen) ? .copy : .forbidden) }

    func performDrop(info: DropInfo) -> Bool {
        targeted = false
        if screen == .playlists {
            // Dropped right on "Playlists": choose where they go, at the pointer (last used first, or a new one).
            return TrackDrag.ids(from: info.itemProviders(for: [TrackDrag.utType])) { ids in
                guard !ids.isEmpty, let w = model.window else { return }
                let at = w.mouseLocationOutsideOfEventStream
                AppModel.presentMenu(model.dropOnPlaylistsMenu(ids), at, w)
            }
        }
        guard screen == .liked else { return false }
        return TrackDrag.ids(from: info.itemProviders(for: [TrackDrag.utType])) { ids in
            let new = ids.filter { !model.library.isLiked($0) }
            for id in new { model.library.setLiked(id, true) }
            if !new.isEmpty { model.toasts.show(Strings.libLikedN(new.count), undo: { model.undoManager.undo() }) }
        }
    }
}
