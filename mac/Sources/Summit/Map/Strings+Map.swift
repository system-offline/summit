import SummitUI

/// Map strings. Web keys (`L("clickDot")`) where the web had them; new ones prefixed `map.` with Japanese.
@MainActor
enum MapStr {
    // tabs, panel
    static var tabTrack: String { L("map.tabTrack", en: "Track") }
    static var tabSelection: String { L("tab.selection") }
    static var panelTip: String { L("panelTip") }
    static var clickDot: String { L("map.clickStar", en: "Click a star on the map") }
    static var clickDotMore: String {
        L("map.clickDotMore", en: "Every star is a track, placed by how it sounds: neighbours sound alike. Click one to play it and see what's near it.")
    }
    static var lassoOrSearch: String { L("lassoOrSearch") }
    static var lassoOrSearchMore: String {
        L("map.lassoMore", en: "Hold ⌃ and drag around some stars (or turn on the lasso tool), or describe a sound in the search box at the top.")
    }
    static var soundsLike: String { L("soundsLike") }
    static var similarNTip: String { L("similarNTip") }
    static func similarTo(_ t: String) -> String { L("similarTo", ["x": t]) }
    static var play: String { L("map.play", en: "Play") }
    static var pause: String { L("map.pause", en: "Pause") }
    static var addToPlaylist: String { L("map.addToPl", en: "Add to playlist") }
    static var newPlaylist: String { L("newPlaylist") }
    static var newPlaylistEllipsis: String { L("map.newPlaylistDots", en: "New playlist…") }
    static var explore: String { L("map.openInTree", en: "Open in Tree") }
    static var exploreTip: String { L("exploreTip") }
    static var like: String { L("like") }
    static var unlike: String { L("map.unlike", en: "Unlike") }
    static var savePlaylist: String { L("savePlaylist") }
    static var playlistName: String { L("playlistName") }
    static func saved(_ x: String) -> String { L("saved", ["x": x]) }
    static var clear: String { L("clear") }
    static var clusters: String { L("map.subgenresHead", en: "Subgenres") }
    /// Unnamed regions without genre data: "Region 3", "Region 3.2".
    static var region: String { L("map.region", en: "Region") }
    static var tracks: String { L("tracks") }
    static func andMore(_ n: Int) -> String { L("andMore", ["n": n]) }
    static var lasso: String { L("lasso") }
    static func search(_ q: String) -> String { L("search", ["x": q]) }
    static var familyRenamed: String { L("familyRenamed") }
    static var groupRenamed: String { L("groupRenamed") }
    static var dragToReorder: String { L("dragToReorder") }
    static var removeFromPlaylist: String { L("removeFromPl") }
    static var save: String { L("save") }
    static var cancel: String { L("cancel") }
    static var playAll: String { L("map.playAll", en: "Play all") }
    static var frameSelection: String { L("map.frameSel", en: "Zoom to these") }
    static var frameSelectionTip: String { L("map.frameSelTip", en: "Zoom the map to fit the selection") }
    static func dragOut(_ n: Int) -> String { L("map.dragOut", en: "Drag {n} tracks to a playlist", ["n": n.formatted()]) }
    static var dragOutTip: String {
        L("map.dragOutTip", en: "Drag onto a playlist, the Perform decks, or anywhere tracks can be dropped")
    }
    static func trackCount(_ n: Int) -> String { L("map.nTracks", en: "{n} tracks", ["n": n.formatted()]) }
    static var bpmRange: String { L("map.bpmRange", en: "BPM (10–90%)") }
    static var renameTip: String { L("map.renameTip", en: "Click to rename") }
    static var playlistOnMap: String { L("map.playlistOnMap", en: "Playlist") }
    static var rbReadOnly: String { L("map.rbReadOnly", en: "rekordbox playlist · read only") }
    static var noNeighbours: String { L("map.noNbrs", en: "No similar tracks found") }
    static var finding: String { L("map.finding", en: "Finding similar tracks…") }

    // toolbar
    static var space: String { L("map.arrangeBy", en: "Arrange by") }
    static var spaceTip: String {
        L("map.spaceTip", en: "How the map arranges tracks: by how they sound, by musical style, or both")
    }
    /// Plain names for the embedding spaces (the server's labels are model names).
    static func spaceName(_ key: String, fallback: String) -> String {
        switch key {
        case "clap": return L("map.space.clap", en: "Sound")
        case "effnet": return L("map.space.effnet", en: "Style")
        case "combined": return L("map.space.combined", en: "Both")
        default: return fallback
        }
    }
    static func spaceTip(_ key: String) -> String {
        switch key {
        case "clap": return L("map.space.clapTip", en: "Arranged by how tracks sound (CLAP model)")
        case "effnet": return L("map.space.effnetTip", en: "Arranged by musical style (EffNet model)")
        case "combined": return L("map.space.combinedTip", en: "Both combined: sound and style (CLAP + EffNet)")
        default: return spaceTip
        }
    }
    static var threeD: String { L("map.3d", en: "3D") }
    static var threeDTip: String {
        L("map.3dTip", en: "3D map: drag to move, right-drag, ⌥-scroll or rotate with two fingers to turn, pinch to zoom")
    }
    static var no3D: String { L("map.no3d", en: "No 3D layout for this space yet (run an update)") }
    static var color: String { L("color") }
    static var colorTip: String { L("map.colorTip", en: "What the star colors show") }
    /// The colour menu's button: "Colour by: Subgenre".
    static func colorBy(_ m: MapColorMode) -> String { L("map.colorBy", en: "Color by: {x}", ["x": colorMode(m)]) }
    static func colorMode(_ m: MapColorMode) -> String {
        switch m {
        case .cluster: return L("map.color.cluster", en: "Subgenre")
        case .family: return L("map.color.family", en: "Genre")
        case .bpm: return L("color.bpm")
        }
    }
    static var labels: String { L("map.labels", en: "Labels") }
    static var genres: String { L("genres") }
    static var subgenres: String { L("subgenres") }
    static var genresTip: String {
        L("map.genresTip2", en: "Show the big regions' names (named after their most common genre; click a name in the panel to rename)")
    }
    static var subgenresTip: String {
        L("map.subgenresTip2", en: "Show the smaller regions' names inside them (zoom in to see them when both are on)")
    }
    static func onOff(_ on: Bool) -> String { on ? L("map.on", en: "on") : L("map.off", en: "off") }
    static var lassoTool: String { L("map.lassoTool", en: "Lasso") }
    static var lassoToolTip: String {
        L("map.lassoToolTip", en: "Lasso tool: drag around stars to select them (⇧ adds). Without it, hold ⌃ while dragging.")
    }
    static var wholeMap: String { L("map.whole", en: "Whole map") }
    static var wholeMapTip: String { L("map.wholeTip", en: "Back to the overview (double-click empty space, or press 0)") }
    static var zoomIn: String { L("map.zoomIn", en: "Zoom in") }
    static var zoomOut: String { L("map.zoomOut", en: "Zoom out") }
    static var searchOptions: String { L("map.searchOpts", en: "Search options") }
    static var searchOptionsTip: String {
        L("map.searchOptsTip", en: "How many results the top search shows on the map, and what it matches")
    }
    static var results: String { L("map.results", en: "Results") }
    static var match: String { L("map.match", en: "Match") }
    static func searchMode(_ m: String) -> String {
        switch m {
        case "vibe": return L("map.mode.vibe", en: "Sound")
        case "name": return L("map.mode.name", en: "Name")
        default: return L("map.mode.both", en: "Both")
        }
    }
    static var searching: String { L("map.searching", en: "Searching…") }
    static var noResults: String { L("map.noResults", en: "Nothing matched") }

    // help note
    static var help: String {
        L("map.help", en: "Click a star to play it · double-click to zoom to it · drag or two-finger scroll to move · pinch to zoom · ⌃-drag to lasso (⇧ adds) · right-click for more · esc clears")
    }
    static var dismiss: String { L("map.dismiss", en: "Hide this hint") }

    // menus
    static var playNext: String { L("map.playNext", en: "Play next") }
    static var addToQueue: String { L("map.addToQueue", en: "Add to queue") }
    static var showDetails: String { L("map.details", en: "Show details") }
    static var goTo: String { L("map.goTo", en: "Zoom to it") }
    static var exploreTree: String { L("map.exploreTree", en: "Explore in Tree") }
    static var selectGroup: String { L("map.selectGroup", en: "Select its group") }
    static func renameNamed(_ x: String) -> String { L("map.renameNamed", en: "Rename “{x}”…", ["x": x]) }
    static var renameTitle: String { L("map.renameTitle", en: "Rename") }
    static var renameFamilyInfo: String { L("map.renameFamilyInfo", en: "Names stay when the map is re-laid out.") }
    static var clearSelection: String { L("map.clearSel", en: "Clear selection") }
    static var frameTimes: String { L("map.frameTimes", en: "Show frame times") }
    static func nTracksMenu(_ n: Int) -> String { L("map.nTracksMenu", en: "{n} selected tracks", ["n": n.formatted()]) }
    static var holdToDrag: String { L("map.holdDrag", en: "hold to drag") }

    // states
    static var noTracks: String { L("map.noTracks", en: "No tracks yet") }
    static var noTracksMore: String {
        L("map.noTracksMore", en: "Add music to your library folder and run an update; the map fills in as tracks are analyzed.")
    }
    static var noLayout: String { L("map.noLayout", en: "The map isn't laid out yet") }
    static var noLayoutMore: String {
        L("map.noLayoutMore", en: "Every track needs its sound analyzed before the map can be drawn. Run an update (analyze + layout), then reload with ⌘R.")
    }
    static var noMetal: String { L("map.noMetal", en: "This Mac can't draw the map") }
    static var noMetalMore: String { L("map.noMetalMore", en: "Metal isn't available. The other screens still work.") }
    static var couldntRename: String { L("map.couldntRename", en: "Couldn't rename") }
    static var couldntSearch: String { L("map.couldntSearch", en: "Search failed") }
    static var couldntNeighbours: String { L("map.couldntNbrs", en: "Couldn't find similar tracks") }
}
