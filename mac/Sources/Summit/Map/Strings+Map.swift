import SummitUI

/// Map strings. Web keys (`L("clickDot")`) where the web had them; new ones prefixed `map.` with Japanese.
@MainActor
enum MapStr {
    // tabs, panel
    static var tabTrack: String { L("map.tabTrack", en: "Track", ja: "曲の詳細") }
    static var tabSelection: String { L("tab.selection") }
    static var panelTip: String { L("panelTip") }
    static var clickDot: String { L("map.clickStar", en: "Click a star on the map", ja: "マップ上の星をクリック") }
    static var clickDotMore: String {
        L("map.clickDotMore", en: "Every star is a track, placed by how it sounds: neighbours sound alike. Click one to play it and see what's near it.",
          ja: "星はそれぞれ1曲で、音の似ている曲ほど近くに並んでいます。星をクリックすると再生し、近くの曲を表示します。")
    }
    static var lassoOrSearch: String { L("lassoOrSearch") }
    static var lassoOrSearchMore: String {
        L("map.lassoMore", en: "Hold ⌃ and drag around some stars (or turn on the lasso tool), or describe a sound in the search box at the top.",
          ja: "⌃ を押しながら星を囲むようにドラッグ（または投げ縄ツールをオン）するか、上の検索欄に音の雰囲気を入力してください。")
    }
    static var soundsLike: String { L("soundsLike") }
    static var similarNTip: String { L("similarNTip") }
    static func similarTo(_ t: String) -> String { L("similarTo", ["x": t]) }
    static var play: String { L("map.play", en: "Play", ja: "再生") }
    static var pause: String { L("map.pause", en: "Pause", ja: "一時停止") }
    static var addToPlaylist: String { L("map.addToPl", en: "Add to playlist", ja: "プレイリストに追加") }
    static var newPlaylist: String { L("newPlaylist") }
    static var newPlaylistEllipsis: String { L("map.newPlaylistDots", en: "New playlist…", ja: "新しいプレイリスト…") }
    static var explore: String { L("map.openInTree", en: "Open in Tree", ja: "ツリーで開く") }
    static var exploreTip: String { L("exploreTip") }
    static var like: String { L("like") }
    static var unlike: String { L("map.unlike", en: "Unlike", ja: "お気に入りから外す") }
    static var savePlaylist: String { L("savePlaylist") }
    static var playlistName: String { L("playlistName") }
    static func saved(_ x: String) -> String { L("saved", ["x": x]) }
    static var clear: String { L("clear") }
    static var clusters: String { L("map.subgenresHead", en: "Subgenres", ja: "サブジャンル") }
    /// Unnamed regions without genre data: "Region 3", "Region 3.2".
    static var region: String { L("map.region", en: "Region", ja: "エリア") }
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
    static var playAll: String { L("map.playAll", en: "Play all", ja: "すべて再生") }
    static var frameSelection: String { L("map.frameSel", en: "Zoom to these", ja: "この範囲にズーム") }
    static var frameSelectionTip: String { L("map.frameSelTip", en: "Zoom the map to fit the selection", ja: "選択した曲が収まるようにズーム") }
    static func dragOut(_ n: Int) -> String { L("map.dragOut", en: "Drag {n} tracks to a playlist", ja: "{n} 曲をプレイリストへドラッグ", ["n": n.formatted()]) }
    static var dragOutTip: String {
        L("map.dragOutTip", en: "Drag onto a playlist, the Perform decks, or anywhere tracks can be dropped",
          ja: "プレイリストやパフォームのデッキなど、曲をドロップできる場所へドラッグ")
    }
    static func trackCount(_ n: Int) -> String { L("map.nTracks", en: "{n} tracks", ja: "{n} 曲", ["n": n.formatted()]) }
    static var bpmRange: String { L("map.bpmRange", en: "BPM (10–90%)", ja: "BPM（10〜90%）") }
    static var renameTip: String { L("map.renameTip", en: "Click to rename", ja: "クリックで名前を変更") }
    static var playlistOnMap: String { L("map.playlistOnMap", en: "Playlist", ja: "プレイリスト") }
    static var rbReadOnly: String { L("map.rbReadOnly", en: "rekordbox playlist · read only", ja: "rekordbox のプレイリスト · 読み取り専用") }
    static var noNeighbours: String { L("map.noNbrs", en: "No similar tracks found", ja: "似た曲が見つかりません") }
    static var finding: String { L("map.finding", en: "Finding similar tracks…", ja: "似た曲を探しています…") }

    // toolbar
    static var space: String { L("map.arrangeBy", en: "Arrange by", ja: "配置") }
    static var spaceTip: String {
        L("map.spaceTip", en: "How the map arranges tracks: by how they sound, by musical style, or both",
          ja: "マップの曲の並べ方: 音の響き、音楽のスタイル、またはその両方")
    }
    /// Plain names for the embedding spaces (the server's labels are model names).
    static func spaceName(_ key: String, fallback: String) -> String {
        switch key {
        case "clap": return L("map.space.clap", en: "Sound", ja: "サウンド")
        case "effnet": return L("map.space.effnet", en: "Style", ja: "スタイル")
        case "combined": return L("map.space.combined", en: "Both", ja: "両方")
        default: return fallback
        }
    }
    static func spaceTip(_ key: String) -> String {
        switch key {
        case "clap": return L("map.space.clapTip", en: "Arranged by how tracks sound (CLAP model)", ja: "曲の音の響きで配置（CLAP モデル）")
        case "effnet": return L("map.space.effnetTip", en: "Arranged by musical style (EffNet model)", ja: "音楽のスタイルで配置（EffNet モデル）")
        case "combined": return L("map.space.combinedTip", en: "Both combined: sound and style (CLAP + EffNet)", ja: "両方を組み合わせて配置（CLAP + EffNet）")
        default: return spaceTip
        }
    }
    static var threeD: String { L("map.3d", en: "3D", ja: "3D") }
    static var threeDTip: String {
        L("map.3dTip", en: "3D map: drag to move, right-drag, ⌥-scroll or rotate with two fingers to turn, pinch to zoom",
          ja: "3D マップ: ドラッグで移動、右ドラッグ・⌥+スクロール・2本指の回転で向きを変え、ピンチでズーム")
    }
    static var no3D: String { L("map.no3d", en: "No 3D layout for this space yet (run an update)", ja: "この空間の 3D 配置はまだありません（更新を実行してください）") }
    static var color: String { L("color") }
    static var colorTip: String { L("map.colorTip", en: "What the star colours show", ja: "星の色が示すもの") }
    /// The colour menu's button: "Colour by: Subgenre".
    static func colorBy(_ m: MapColorMode) -> String { L("map.colorBy", en: "Colour by: {x}", ja: "色分け: {x}", ["x": colorMode(m)]) }
    static func colorMode(_ m: MapColorMode) -> String {
        switch m {
        case .cluster: return L("map.color.cluster", en: "Subgenre", ja: "サブジャンル")
        case .family: return L("map.color.family", en: "Genre", ja: "ジャンル")
        case .bpm: return L("color.bpm")
        }
    }
    static var labels: String { L("map.labels", en: "Labels", ja: "ラベル") }
    static var genres: String { L("genres") }
    static var subgenres: String { L("subgenres") }
    static var genresTip: String {
        L("map.genresTip2", en: "Show the big regions' names (named after their most common genre; click a name in the panel to rename)",
          ja: "大きなエリアの名前を表示（いちばん多いジャンルから命名。パネルの名前をクリックで変更）")
    }
    static var subgenresTip: String {
        L("map.subgenresTip2", en: "Show the smaller regions' names inside them (zoom in to see them when both are on)",
          ja: "エリア内の小さなエリアの名前を表示（両方オンのときはズームすると表示）")
    }
    static func onOff(_ on: Bool) -> String { on ? L("map.on", en: "on", ja: "オン") : L("map.off", en: "off", ja: "オフ") }
    static var lassoTool: String { L("map.lassoTool", en: "Lasso", ja: "投げ縄") }
    static var lassoToolTip: String {
        L("map.lassoToolTip", en: "Lasso tool: drag around stars to select them (⇧ adds). Without it, hold ⌃ while dragging.",
          ja: "投げ縄ツール: 星を囲むようにドラッグして選択（⇧ で追加）。オフのときは ⌃ を押しながらドラッグ。")
    }
    static var wholeMap: String { L("map.whole", en: "Whole map", ja: "全体を表示") }
    static var wholeMapTip: String { L("map.wholeTip", en: "Back to the overview (double-click empty space, or press 0)", ja: "全体表示に戻る（何もない所をダブルクリック、または 0 キー）") }
    static var zoomIn: String { L("map.zoomIn", en: "Zoom in", ja: "ズームイン") }
    static var zoomOut: String { L("map.zoomOut", en: "Zoom out", ja: "ズームアウト") }
    static var searchOptions: String { L("map.searchOpts", en: "Search options", ja: "検索オプション") }
    static var searchOptionsTip: String {
        L("map.searchOptsTip", en: "How many results the top search shows on the map, and what it matches", ja: "上の検索でマップに表示する件数と、一致の対象")
    }
    static var results: String { L("map.results", en: "Results", ja: "件数") }
    static var match: String { L("map.match", en: "Match", ja: "一致") }
    static func searchMode(_ m: String) -> String {
        switch m {
        case "vibe": return L("map.mode.vibe", en: "Sound", ja: "音")
        case "name": return L("map.mode.name", en: "Name", ja: "名前")
        default: return L("map.mode.both", en: "Both", ja: "両方")
        }
    }
    static var searching: String { L("map.searching", en: "Searching…", ja: "検索中…") }
    static var noResults: String { L("map.noResults", en: "Nothing matched", ja: "一致する曲がありません") }

    // help note
    static var help: String {
        L("map.help", en: "Click a star to play it · double-click to zoom to it · drag or two-finger scroll to move · pinch to zoom · ⌃-drag to lasso (⇧ adds) · right-click for more · esc clears",
          ja: "星をクリックで再生 · ダブルクリックでその曲へズーム · ドラッグか2本指スクロールで移動 · ピンチでズーム · ⌃+ドラッグで投げ縄（⇧ で追加）· 右クリックでメニュー · esc で解除")
    }
    static var dismiss: String { L("map.dismiss", en: "Hide this hint", ja: "このヒントを隠す") }

    // menus
    static var playNext: String { L("map.playNext", en: "Play next", ja: "次に再生") }
    static var addToQueue: String { L("map.addToQueue", en: "Add to queue", ja: "キューに追加") }
    static var showDetails: String { L("map.details", en: "Show details", ja: "詳細を表示") }
    static var goTo: String { L("map.goTo", en: "Zoom to it", ja: "この曲へズーム") }
    static var exploreTree: String { L("map.exploreTree", en: "Explore in Tree", ja: "ツリーでたどる") }
    static var selectGroup: String { L("map.selectGroup", en: "Select its group", ja: "このグループを選択") }
    static func renameNamed(_ x: String) -> String { L("map.renameNamed", en: "Rename “{x}”…", ja: "「{x}」の名前を変更…", ["x": x]) }
    static var renameTitle: String { L("map.renameTitle", en: "Rename", ja: "名前を変更") }
    static var renameFamilyInfo: String { L("map.renameFamilyInfo", en: "Names stay when the map is re-laid out.", ja: "名前はマップを再配置しても残ります。") }
    static var clearSelection: String { L("map.clearSel", en: "Clear selection", ja: "選択を解除") }
    static var frameTimes: String { L("map.frameTimes", en: "Show frame times", ja: "フレーム時間を表示") }
    static func nTracksMenu(_ n: Int) -> String { L("map.nTracksMenu", en: "{n} selected tracks", ja: "選択中の {n} 曲", ["n": n.formatted()]) }
    static var holdToDrag: String { L("map.holdDrag", en: "hold to drag", ja: "長押しでドラッグ") }

    // states
    static var noTracks: String { L("map.noTracks", en: "No tracks yet", ja: "まだ曲がありません") }
    static var noTracksMore: String {
        L("map.noTracksMore", en: "Add music to your library folder and run an update; the map fills in as tracks are analysed.",
          ja: "ライブラリのフォルダに音楽を追加して更新を実行すると、解析が済んだ曲からマップに現れます。")
    }
    static var noLayout: String { L("map.noLayout", en: "The map isn't laid out yet", ja: "マップはまだ配置されていません") }
    static var noLayoutMore: String {
        L("map.noLayoutMore", en: "Every track needs its sound analysed before the map can be drawn. Run an update (analyse + layout), then reload with ⌘R.",
          ja: "マップを描くにはすべての曲の音の解析が必要です。更新（解析 + 配置）を実行してから ⌘R で再読み込みしてください。")
    }
    static var noMetal: String { L("map.noMetal", en: "This Mac can't draw the map", ja: "この Mac ではマップを描画できません") }
    static var noMetalMore: String { L("map.noMetalMore", en: "Metal isn't available. The other screens still work.", ja: "Metal が使えません。他の画面は使えます。") }
    static var couldntRename: String { L("map.couldntRename", en: "Couldn't rename", ja: "名前を変更できませんでした") }
    static var couldntSearch: String { L("map.couldntSearch", en: "Search failed", ja: "検索に失敗しました") }
    static var couldntNeighbours: String { L("map.couldntNbrs", en: "Couldn't find similar tracks", ja: "似た曲を取得できませんでした") }
}
