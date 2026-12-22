import SummitUI

// Strings for Library, Liked, Search and Discover that the web's i18n table doesn't have.
@MainActor
extension Strings {
    static var libSortAZ: String { L("sort.az", en: "A–Z") }
    static var libSortAdded: String { L("sort.added", en: "Recently added") }
    static var libSortBPM: String { L("sort.bpm", en: "BPM") }
    static var libSortTip: String { L("library.sort.tip", en: "Order of the song list") }
    static var libNewPlaylistDots: String { L("library.newPlaylist", en: "New Playlist…") }
    static func libSaveMsg(_ n: Int) -> String {
        L("library.saveMsg", en: n == 1 ? "A new playlist with this song." : "A new playlist with these {n} songs.", ["n": n.formatted()])
    }
    static var libPlayNext: String { L("library.playNext", en: "Play Next") }
    static var libAddToQueue: String { L("library.addToQueue", en: "Add to Queue") }
    static var libUnlike: String { L("library.unlike", en: "Unlike") }
    static func libGoToArtist(_ a: String) -> String { L("library.goToArtist", en: "Go to {x}", ["x": a]) }
    static var libPlayTip: String { L("library.playTip", en: "Play this list from the top") }
    static var libShuffleTip: String { L("library.shuffleTip", en: "Play this list in random order") }
    static var libFilterPrompt: String { L("library.filterPrompt", en: "Filter: words, 124-128, 8A") }
    static var libFilterTip: String {
        L("library.filterTip", en: "Type to narrow the list: every word must appear in the title, artist or album. 124-128 lists a tempo range, 8A a key. Esc clears.")
    }
    static var libFilterArtistsTip: String {
        L("library.filterArtistsTip", en: "Type to narrow the artist list. Esc clears.")
    }
    static var libArtistKicker: String { L("library.artistKicker", en: "Artist") }
    static var libRowHint: String {
        L("library.rowHint", en: "Double-click to play · drag to a playlist · right-click for more")
    }
    static var libNoLikedMsg: String {
        L("library.noLikedMsg", en: "Click the ♥ on any song (or press ⌘L while it plays) and it shows up here, newest first.")
    }
    static var libNoMatchMsg: String { L("library.noMatchMsg", en: "Try fewer or shorter words, a tempo range (124-128) or a key (8A), or clear the filter.") }
    static var libClearFilter: String { L("library.clearFilter", en: "Clear filter") }
    static var libPickArtistMsg: String { L("library.pickArtistMsg", en: "Choose a name on the left to see their songs.") }
    static var libLoading: String { L("library.loading", en: "Indexing artists…") }
    static var libJumpTip: String { L("library.jumpTip", en: "Jump to letter") }
    static var libDropLikeTip: String { L("library.dropLike", en: "Drop songs here to like them") }
    static func libLikedN(_ n: Int) -> String { L("library.likedN", en: n == 1 ? "Liked 1 song" : "Liked {n} songs", ["n": n.formatted()]) }
    static func libArtistsCount(_ n: Int) -> String { L("library.nArtists", en: n == 1 ? "1 artist" : "{n} artists", ["n": n.formatted()]) }
    static func libUnlikedN(_ n: Int) -> String {
        L("library.unlikedN", en: n == 1 ? "Removed 1 song from Liked" : "Removed {n} songs from Liked", ["n": n.formatted()])
    }
    static var libSelPlay: String { L("library.selPlay", en: "Play selection") }
    static var libSaveTip: String { L("library.saveTip", en: "Make a playlist from this list (⌘Z undoes it)") }
    static var libArtistDragTip: String { L("library.artistDragTip", en: "Drag an artist onto a playlist to add all their songs") }

    // Search
    static var searchVibeBusy: String { L("search.busy", en: "Listening for that sound…") }
    static var searchVibeEmpty: String { L("search.vibeEmpty", en: "Nothing sounds like that yet (the sound model may still be starting).") }
    static var searchShowOnMapTip: String { L("search.mapTip", en: "Open the map with this search highlighted") }
    static var searchSimilarSeedTip: String { L("search.seedTip", en: "Double-click to play") }
    static var searchSimilarHint: String {
        L("search.similarHint", en: "Right-click any song for its own similar songs, or drag it onto a playlist.")
    }
    static var searchShowFewer: String { L("search.showFewer", en: "Show fewer") }
    static var searchEnterHint: String { L("search.enterHint", en: "Names match as you type; press Return to search by sound too.") }
    static var searchArtistTip: String { L("search.artistTip", en: "Open this artist in the Library") }
    static var searchExamples: [String] { ["rainy late night", "acid", "warm dub techno", "breakbeat"] }
    static var searchTry: String { L("search.try", en: "Try") }

    // Discover
    static var discFarSub: String { L("disc.farSub", en: "Furthest from what you've been playing, from all over the map") }
    static var discNearSub: String { L("disc.nearSub", en: "In the regions you've been playing, but never played (or liked)") }
    static var discLoading: String { L("disc.loading", en: "Picking songs…") }
    static var discFreshTip: String { L("disc.freshTip", en: "Draw new picks (never repeats what's on screen)") }
    static var discWhy: String { L("disc.why", en: "Why these?") }
    static var discWhyText: String {
        L("disc.whyText",
          en: "Discover looks at what you've played in the last 30 days (recent plays count more; liked songs stand in when there are none). “Further afield” are the songs least like that, spread over the whole map. “Close to home” are the closest songs you've never played or liked. Each list samples at random, one region at a time.")
    }
    static var discErrorRetry: String { L("disc.retry", en: "Try again") }
    static var discNoneTitle: String { L("disc.noneTitle", en: "Nothing to go on yet") }
    static var discBrowse: String { L("disc.browse", en: "Open Library") }
}
