import SummitUI

// Strings for Library, Liked, Search and Discover that the web's i18n table doesn't have.
@MainActor
extension Strings {
    static var libSortAZ: String { L("sort.az", en: "A–Z", ja: "A–Z") }
    static var libSortAdded: String { L("sort.added", en: "Recently added", ja: "最近追加") }
    static var libSortBPM: String { L("sort.bpm", en: "BPM", ja: "BPM") }
    static var libSortTip: String { L("library.sort.tip", en: "Order of the song list", ja: "曲リストの並び順") }
    static var libNewPlaylistDots: String { L("library.newPlaylist", en: "New Playlist…", ja: "新しいプレイリスト…") }
    static func libSaveMsg(_ n: Int) -> String {
        L("library.saveMsg", en: n == 1 ? "A new playlist with this song." : "A new playlist with these {n} songs.",
          ja: "この {n} 曲で新しいプレイリストを作ります。", ["n": n.formatted()])
    }
    static var libPlayNext: String { L("library.playNext", en: "Play Next", ja: "次に再生") }
    static var libAddToQueue: String { L("library.addToQueue", en: "Add to Queue", ja: "キューに追加") }
    static var libUnlike: String { L("library.unlike", en: "Unlike", ja: "お気に入りから外す") }
    static func libGoToArtist(_ a: String) -> String { L("library.goToArtist", en: "Go to {x}", ja: "{x} へ移動", ["x": a]) }
    static var libPlayTip: String { L("library.playTip", en: "Play this list from the top", ja: "このリストを最初から再生") }
    static var libShuffleTip: String { L("library.shuffleTip", en: "Play this list in random order", ja: "このリストをランダムに再生") }
    static var libFilterTip: String {
        L("library.filterTip", en: "Type to narrow the list: every word must appear in the title, artist or album. Esc clears.",
          ja: "入力して絞り込み: すべての語がタイトル・アーティスト・アルバムのどこかに含まれる曲。Esc で解除。")
    }
    static var libFilterArtistsTip: String {
        L("library.filterArtistsTip", en: "Type to narrow the artist list. Esc clears.", ja: "入力してアーティストを絞り込み。Esc で解除。")
    }
    static var libArtistKicker: String { L("library.artistKicker", en: "Artist", ja: "アーティスト") }
    static var libRowHint: String {
        L("library.rowHint", en: "Double-click to play · drag to a playlist · right-click for more",
          ja: "ダブルクリックで再生 · プレイリストへドラッグ · 右クリックでその他")
    }
    static var libNoLikedMsg: String {
        L("library.noLikedMsg", en: "Click the ♥ on any song (or press ⌘L while it plays) and it shows up here, newest first.",
          ja: "曲の ♥ をクリック（再生中なら ⌘L）すると、新しい順にここに並びます。")
    }
    static var libNoMatchMsg: String { L("library.noMatchMsg", en: "Try fewer or shorter words, or clear the filter.", ja: "語を減らすか短くするか、絞り込みを解除してください。") }
    static var libClearFilter: String { L("library.clearFilter", en: "Clear filter", ja: "絞り込みを解除") }
    static var libPickArtistMsg: String { L("library.pickArtistMsg", en: "Choose a name on the left to see their songs.", ja: "左の名前を選ぶと曲が表示されます。") }
    static var libLoading: String { L("library.loading", en: "Indexing artists…", ja: "アーティストを索引中…") }
    static var libJumpTip: String { L("library.jumpTip", en: "Jump to letter", ja: "その文字へ移動") }
    static var libDropLikeTip: String { L("library.dropLike", en: "Drop songs here to like them", ja: "ここに曲をドロップしてお気に入りに") }
    static func libLikedN(_ n: Int) -> String { L("library.likedN", en: n == 1 ? "Liked 1 song" : "Liked {n} songs", ja: "{n} 曲をお気に入りにしました", ["n": n.formatted()]) }
    static func libArtistsCount(_ n: Int) -> String { L("library.nArtists", en: n == 1 ? "1 artist" : "{n} artists", ja: "{n} 人のアーティスト", ["n": n.formatted()]) }
    static func libUnlikedN(_ n: Int) -> String {
        L("library.unlikedN", en: n == 1 ? "Removed 1 song from Liked" : "Removed {n} songs from Liked", ja: "{n} 曲をお気に入りから外しました", ["n": n.formatted()])
    }
    static var libSelPlay: String { L("library.selPlay", en: "Play selection", ja: "選択を再生") }
    static var libSaveTip: String { L("library.saveTip", en: "Make a playlist from this list (⌘Z undoes it)", ja: "このリストからプレイリストを作成（⌘Z で取り消し）") }
    static var libArtistDragTip: String { L("library.artistDragTip", en: "Drag an artist onto a playlist to add all their songs", ja: "アーティストをプレイリストへドラッグすると全曲を追加") }

    // Search
    static var searchVibeBusy: String { L("search.busy", en: "Listening for that sound…", ja: "その音を探しています…") }
    static var searchVibeEmpty: String { L("search.vibeEmpty", en: "Nothing sounds like that yet (the sound model may still be starting).", ja: "まだ見つかりません（音のモデルが起動中かもしれません）。") }
    static var searchShowOnMapTip: String { L("search.mapTip", en: "Open the map with this search highlighted", ja: "この検索をマップで表示") }
    static var searchSimilarSeedTip: String { L("search.seedTip", en: "Double-click to play", ja: "ダブルクリックで再生") }
    static var searchSimilarHint: String {
        L("search.similarHint", en: "Right-click any song for its own similar songs, or drag it onto a playlist.",
          ja: "曲を右クリックするとその曲に似た曲を開けます。プレイリストへドラッグして追加も。")
    }
    static var searchShowFewer: String { L("search.showFewer", en: "Show fewer", ja: "少なく表示") }
    static var searchEnterHint: String { L("search.enterHint", en: "Names match as you type; press Return to search by sound too.", ja: "名前は入力中に一致します。Return で音でも検索。") }
    static var searchArtistTip: String { L("search.artistTip", en: "Open this artist in the Library", ja: "このアーティストをライブラリで開く") }
    static var searchExamples: [String] { ["rainy late night", "acid", "warm dub techno", "breakbeat"] }
    static var searchTry: String { L("search.try", en: "Try", ja: "例") }

    // Discover
    static var discFarSub: String { L("disc.farSub", en: "Furthest from what you've been playing, from all over the map", ja: "最近聴いている曲から最も遠い曲。マップのあちこちから") }
    static var discNearSub: String { L("disc.nearSub", en: "In the regions you've been playing, but never played (or liked)", ja: "最近聴いている領域にあるが、まだ再生（お気に入り）していない曲") }
    static var discLoading: String { L("disc.loading", en: "Picking songs…", ja: "曲を選んでいます…") }
    static var discFreshTip: String { L("disc.freshTip", en: "Draw new picks (never repeats what's on screen)", ja: "選び直す（表示中の曲は除く）") }
    static var discWhy: String { L("disc.why", en: "Why these?", ja: "なぜこの曲？") }
    static var discWhyText: String {
        L("disc.whyText",
          en: "Discover looks at what you've played in the last 30 days (recent plays count more; liked songs stand in when there are none). “Further afield” are the songs least like that, spread over the whole map. “Close to home” are the closest songs you've never played or liked. Each list samples at random, one region at a time.",
          ja: "過去 30 日間の再生（最近ほど重く、なければお気に入り）をもとにします。「遠くの曲」はそれに最も似ていない曲をマップ全体から、「近くの未再生曲」は最も近いのに再生もお気に入りもしていない曲を選びます。各リストは地域ごとにランダムに選ばれます。")
    }
    static var discErrorRetry: String { L("disc.retry", en: "Try again", ja: "再試行") }
    static var discNoneTitle: String { L("disc.noneTitle", en: "Nothing to go on yet", ja: "まだ手がかりがありません") }
    static var discBrowse: String { L("disc.browse", en: "Open Library", ja: "ライブラリを開く") }
}
