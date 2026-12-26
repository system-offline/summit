import SummitUI

/// Strings the web never had (Playlists + Tree). Web keys (i18n.js) are used directly with `L("key")`.
@MainActor
enum PLS {
    static var mixInPerform: String { L("pl.mixInPerform", en: "Mix in Perform") }
    static var mixInPerformTip: String { L("pl.mixInPerformTip", en: "Open this playlist in Perform") }
    static var newPlaylistDrop: String { L("playlists.newDrop", en: "New playlist") }
    static var newPlaylistDropHint: String { L("playlists.newDropHint", en: "Click, or drop songs here") }
    static var newPlaylistDropTip: String {
        L("playlists.newDropTip", en: "Make a new playlist. Drop songs here to start it with them.")
    }
    static var newFolder: String { L("playlists.newFolder", en: "New folder") }
    static var folderButton: String { L("playlists.folderBtn", en: "Folder") }
    static var newFolderTip: String { L("playlists.newFolderTip", en: "New folder (⌥⌘N)") }
    static var newPlaylistTip: String { L("playlists.newPlTip", en: "New playlist (⌘N)") }
    static func dropOnPlaylist(_ name: String) -> String {
        L("playlists.dropOn", en: "Drop songs to add them to “{x}”", ["x": name])
    }
    static func dropOnFolder(_ name: String) -> String {
        L("playlists.dropOnFolder", en: "Drop playlists or folders to file them in “{x}”; drop songs to start a new playlist here", ["x": name])
    }
    static var rename: String { L("renameTip") }
    static var delete: String { L("playlists.delete", en: "Delete") }
    static var deletePlaylistTip: String {
        L("playlists.deleteTip", en: "Delete this playlist (⌘Z undoes it)")
    }
    static var deletePlaylist: String { L("playlists.deletePlaylist", en: "Delete playlist (⌘Z undoes it)") }
    static var moreTip: String { L("playlists.more", en: "More: rename, delete") }
    static func rbSummary(_ when: String?) -> String {
        when.map { L("playlists.rbSynced", en: "rekordbox · synced {a} ago", ["a": $0]) }
            ?? L("playlists.rbNotSynced", en: "rekordbox · not synced yet")
    }
    static var rbExpandTip: String { L("playlists.rbExpand", en: "Show rekordbox export, import and mirroring") }
    static var rbMirrorExplain: String {
        L("playlists.rbMirrorExplain",
          en: "Mirroring copies rekordbox's playlists into Summit (folder “rekordbox (mirror)”) and keeps them updated from each new export.")
    }
    static var treeShow: String { L("tree.show", en: "Show") }
    static var treeSimilarSuffix: String { L("tree.similarSuffix", en: "similar") }
    static var treePlaylistToggle: String { L("tree.plToggle", en: "Playlist") }
    static var treePlaylistToggleTip: String { L("tree.plToggleTip", en: "Show or hide the playlist you're building") }
    static var moveToTop: String { L("playlists.moveTop", en: "Move to top level") }
    static var moveTo: String { L("playlists.moveTo", en: "Move to") }
    static var play: String { L("playAllShort") }
    static var shuffle: String { L("playlists.shuffle", en: "Shuffle") }
    static func shuffled(_ name: String) -> String { L("playlists.shuffled", en: "Shuffled · {x}", ["x": name]) }
    static var showOnMap: String { L("showOnMap") }
    static var addAll: String { L("playlists.addAll", en: "Add all to…") }
    static var sendToDevice: String { L("playlists.send", en: "Send to device") }
    static var tracksWord: String { L("playlists.tracks", en: "tracks") }
    static func nTracks(_ n: Int) -> String { L("playlists.nTracks", en: n == 1 ? "1 track" : "{n} tracks", ["n": n.formatted()]) }
    static var bpm: String { "BPM" }
    static var readOnly: String { L("playlists.readOnly", en: "Read only") }
    static var dragSongsHere: String { L("playlists.dragHere", en: "Drag songs here") }
    static var emptyHow: String {
        L("playlists.emptyHow",
          en: "Drag songs from Library, Search, Liked or the Tree onto this list, or onto the playlist's name on the left. Right-click any song › Add to playlist works too.")
    }
    static var noPlaylistsTitle: String { L("playlists.noneTitle", en: "No playlists yet") }
    static var noPlaylistsHow: String {
        L("playlists.noneHow",
          en: "Click New playlist, drop songs on it, or save songs you lasso on the Map.")
    }
    static var openTree: String { L("playlists.openTree", en: "Grow one in Tree") }
    static func selected(_ n: Int) -> String { L("playlists.selected", en: "{n} selected", ["n": n.formatted()]) }
    static func removeN(_ n: Int) -> String { L("playlists.removeN", en: "Remove {n}", ["n": n.formatted()]) }
    static var clear: String { L("playlists.clear", en: "Clear") }
    static var addToPlaylist: String { L("playlists.addTo", en: "Add to playlist") }
    static func addNTo(_ n: Int) -> String { L("addToN", ["n": n.formatted()]) }
    static var newPlaylistEllipsis: String { L("playlists.newPlEllipsis", en: "New playlist…") }
    static var removeFromPlaylist: String { L("removeFromPl") }
    static var playNext: String { L("playlists.playNext", en: "Play next") }
    static var addToQueue: String { L("playlists.addQueue", en: "Add to queue") }
    static var exploreSimilar: String { L("playlists.explore", en: "Explore similar in Tree") }
    static var playFromHere: String { L("playlists.playFrom", en: "Play from here") }
    static var like: String { L("playlists.like", en: "Like") }
    static var unlike: String { L("playlists.unlike", en: "Unlike") }
    static var footerHint: String {
        L("playlists.footer", en: "Drag rows to reorder · double-click or Return plays · Delete removes · ⌘A selects all")
    }
    static var footerHintRO: String {
        L("playlists.footerRO", en: "Double-click or Return plays · drag songs to another playlist to copy them")
    }
    static var kickerRB: String { "rekordbox" }
    static var mirrored: String { L("playlists.mirrored", en: "Mirrored") }
    static var mirroredTip: String {
        L("playlists.mirroredTip", en: "Follows rekordbox: updated by each new collection export")
    }
    // Build (suggestions)
    static var build: String { L("playlists.build", en: "Songs that fit") }
    static var buildTip: String {
        L("playlists.buildTip", en: "Suggestions that sound like this playlist: ＋ or drag to add")
    }
    static var buildHide: String { L("playlists.buildHide", en: "Hide suggestions") }
    static var buildMore: String { L("playlists.buildMore", en: "More") }
    static var buildEmpty: String {
        L("playlists.buildEmpty", en: "Add a song first: suggestions follow what's in the playlist.")
    }
    static var buildNone: String { L("playlists.buildNone", en: "No suggestions right now.") }
    static var addThis: String { L("playlists.addThis", en: "Add to this playlist") }
    static var loading: String { L("playlists.loading", en: "Loading…") }
    // rekordbox footer
    static var exportTip: String { L("exportHint") }
    static var exportNeed: String {
        L("playlists.exportNeed", en: "Make a playlist or like a song first")
    }
    static var importTitle: String { L("rbImport") }
    static var importGo: String { L("playlists.importGo", en: "Read") }
    static var cancel: String { L("playlists.cancel", en: "Cancel") }
    static var importTip: String {
        L("playlists.importTip",
          en: "Read rekordbox's collection export (File → Export Collection in xml format): its playlists show here read-only, and its BPMs are used")
    }
    static var working: String { L("playlists.working", en: "Working…") }
    static var stopMirrorGo: String { L("rbMirrorStop") }
    static var followGo: String { L("rbMirrorFollow") }
    static func agoText(_ t: Double) -> String {
        let (n, u) = PlaylistLogicBridge.ago(t)
        switch u {
        case .min: return L("playlists.agoMin", en: n == 1 ? "1 minute" : "{n} minutes", ["n": n.formatted()])
        case .h: return L("playlists.agoH", en: n == 1 ? "1 hour" : "{n} hours", ["n": n.formatted()])
        case .d: return L("playlists.agoD", en: n == 1 ? "1 day" : "{n} days", ["n": n.formatted()])
        }
    }
    /// "19 days ago" / "19 日前".
    static func agoPhrase(_ t: Double) -> String { L("playlists.agoPhrase", en: "{x} ago", ["x": agoText(t)]) }
    static var rbSection: String { "rekordbox" }
    static var rbRowTipRO: String {
        L("playlists.rbRowTip", en: "rekordbox's playlist (read only)")
    }
    static func couldntExport() -> String { L("playlists.exportFail", en: "Couldn't export") }
    static func couldntImport() -> String { L("playlists.importFail", en: "Couldn't read the rekordbox export") }
    static func couldntMirror() -> String { L("playlists.mirrorFail", en: "Couldn't mirror rekordbox") }
    static func couldntSuggest() -> String { L("playlists.suggestFail", en: "Couldn't get suggestions") }
    static var offMapShort: String { L("playlists.offMap", en: "not on the map") }
    static var renameFolder: String { L("playlists.renameFolder", en: "Rename folder") }
    static var newPlaylistInside: String { L("plInFolder") }
    static var newSubfolder: String { L("subfolder") }
    static var deleteFolderTip: String { L("deleteFolderTip") }
    static func deletedFolder(_ x: String) -> String { L("playlists.deletedFolder", en: "Deleted folder “{x}”", ["x": x]) }
    static var history: String { L("playlists.undoHint", en: "⌘Z undoes") }

    // Tree
    static var treeZoomIn: String { L("tree.zoomIn", en: "Zoom in (⌘+scroll or pinch)") }
    static var treeZoomOut: String { L("tree.zoomOut", en: "Zoom out") }
    static var treeFitTip: String { L("tree.fitTip", en: "Fit the whole tree in view") }
    static var treeClearUndo: String { L("tree.cleared", en: "Cleared the tree") }
    static var treeUndo: String { L("tree.undo", en: "Undo") }
    static var treeNewPlaylist: String { L("tree.newPl", en: "New playlist…") }
    static func treeRemoved(_ x: String) -> String { L("tree.removed", en: "Removed “{x}” from the tree", ["x": x]) }
    static var treeLevel: String { L("tree.level", en: "Tree") }
    static func treeSimilarTo(_ x: String) -> String { L("similarTo", ["x": x]) }
    static var treeNoNeighbours: String { L("tree.noNb", en: "No more similar songs for this one") }
    static func treeNbFail() -> String { L("tree.nbFail", en: "Couldn't find similar songs") }
    static var treeNoResults: String { L("tree.noResults", en: "No songs match") }
    static var treeInTree: String { L("tree.inTree", en: "In the tree") }
    static var treeKeysShort: String { L("tree.keysShort", en: "↑↓ → ← move · Return add · P play") }
    static var treeKeys: String {
        L("tree.keys", en: "↑↓ siblings · → open · ← close · Return add · P play")
    }
    static var treeHelpPlain: String {
        L("tree.helpPlain",
          en: "Click a song to play it; ＋ adds it to the playlist (added songs gray out); › opens its similar songs. Drag the background or scroll to pan, pinch or ⌘+scroll to zoom.")
    }
    static var treeCreated: String { L("tree.created", en: "Started a new playlist") }
    static var treeAddedTip: String { L("tree.addedTip", en: "In the playlist: click to remove") }
}

/// PlaylistLogic lives in SummitKit (nonisolated); this keeps the call sites short.
enum PlaylistLogicBridge {
    static func ago(_ t: Double) -> (Int, SummitKit.PlaylistLogic.AgoUnit) { SummitKit.PlaylistLogic.ago(t) }
}

import SummitKit
