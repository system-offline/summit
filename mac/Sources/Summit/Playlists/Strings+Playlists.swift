import SummitUI

/// Strings the web never had (Playlists + Tree). Web keys (i18n.js) are used directly with `L("key")`.
@MainActor
enum PLS {
    static var newPlaylistDrop: String { L("playlists.newDrop", en: "New playlist", ja: "新しいプレイリスト") }
    static var newPlaylistDropHint: String { L("playlists.newDropHint", en: "Click, or drop songs here", ja: "クリック、または曲をここにドロップ") }
    static var newPlaylistDropTip: String {
        L("playlists.newDropTip", en: "Make a new playlist. Drop songs here to start it with them.",
          ja: "新しいプレイリストを作成。曲をここにドロップすると、その曲で始まります。")
    }
    static var newFolder: String { L("playlists.newFolder", en: "New folder", ja: "新しいフォルダ") }
    static var folderButton: String { L("playlists.folderBtn", en: "Folder", ja: "フォルダ") }
    static var newFolderTip: String { L("playlists.newFolderTip", en: "New folder (⇧⌘N)", ja: "新しいフォルダ (⇧⌘N)") }
    static var newPlaylistTip: String { L("playlists.newPlTip", en: "New playlist (⌘N)", ja: "新しいプレイリスト (⌘N)") }
    static func dropOnPlaylist(_ name: String) -> String {
        L("playlists.dropOn", en: "Drop songs to add them to “{x}”", ja: "曲をドロップして「{x}」に追加", ["x": name])
    }
    static func dropOnFolder(_ name: String) -> String {
        L("playlists.dropOnFolder", en: "Drop playlists or folders to file them in “{x}”; drop songs to start a new playlist here",
          ja: "プレイリストやフォルダをドロップして「{x}」に整理。曲をドロップするとここに新しいプレイリストを作成", ["x": name])
    }
    static var rename: String { L("renameTip") }
    static var delete: String { L("playlists.delete", en: "Delete", ja: "削除") }
    static var deletePlaylistTip: String {
        L("playlists.deleteTip", en: "Delete this playlist (⌘Z undoes it)", ja: "このプレイリストを削除（⌘Z で元に戻せます）")
    }
    static var deletePlaylist: String { L("playlists.deletePlaylist", en: "Delete playlist (⌘Z undoes it)", ja: "プレイリストを削除（⌘Z で元に戻せます）") }
    static var moreTip: String { L("playlists.more", en: "More: rename, delete", ja: "その他: 名前を変更・削除") }
    static func rbSummary(_ when: String?) -> String {
        when.map { L("playlists.rbSynced", en: "rekordbox · synced {a} ago", ja: "rekordbox · {a}前に同期", ["a": $0]) }
            ?? L("playlists.rbNotSynced", en: "rekordbox · not synced yet", ja: "rekordbox · まだ同期していません")
    }
    static var rbExpandTip: String { L("playlists.rbExpand", en: "Show rekordbox export, import and mirroring", ja: "rekordbox の書き出し・読み込み・ミラーを表示") }
    static var rbMirrorExplain: String {
        L("playlists.rbMirrorExplain",
          en: "Mirroring copies rekordbox's playlists into Summit (folder “rekordbox (mirror)”) and keeps them updated from each new export.",
          ja: "ミラーは rekordbox のプレイリストを Summit（フォルダ「rekordbox（ミラー）」）にコピーし、書き出しのたびに更新します。")
    }
    static var treeShow: String { L("tree.show", en: "Show", ja: "似た曲を") }
    static var treeSimilarSuffix: String { L("tree.similarSuffix", en: "similar", ja: "曲表示") }
    static var treePlaylistToggle: String { L("tree.plToggle", en: "Playlist", ja: "プレイリスト") }
    static var treePlaylistToggleTip: String { L("tree.plToggleTip", en: "Show or hide the playlist you're building", ja: "作成中のプレイリストを表示／非表示") }
    static var moveToTop: String { L("playlists.moveTop", en: "Move to top level", ja: "最上位へ移動") }
    static var moveTo: String { L("playlists.moveTo", en: "Move to", ja: "移動先") }
    static var play: String { L("playAllShort") }
    static var shuffle: String { L("playlists.shuffle", en: "Shuffle", ja: "シャッフル") }
    static func shuffled(_ name: String) -> String { L("playlists.shuffled", en: "Shuffled · {x}", ja: "シャッフル · {x}", ["x": name]) }
    static var showOnMap: String { L("showOnMap") }
    static var addAll: String { L("playlists.addAll", en: "Add all to…", ja: "全曲を追加…") }
    static var sendToDevice: String { L("playlists.send", en: "Send to device", ja: "デバイスへ送る") }
    static var tracksWord: String { L("playlists.tracks", en: "tracks", ja: "曲") }
    static func nTracks(_ n: Int) -> String { L("playlists.nTracks", en: n == 1 ? "1 track" : "{n} tracks", ja: "{n} 曲", ["n": n.formatted()]) }
    static var bpm: String { "BPM" }
    static var readOnly: String { L("playlists.readOnly", en: "Read only", ja: "読み取り専用") }
    static var dragSongsHere: String { L("playlists.dragHere", en: "Drag songs here", ja: "ここに曲をドラッグ") }
    static var emptyHow: String {
        L("playlists.emptyHow",
          en: "Drag songs from Library, Search, Liked or the Tree onto this list, or onto the playlist's name on the left. Right-click any song › Add to playlist works too.",
          ja: "ライブラリ・検索・お気に入り・ツリーから曲をこのリスト、または左のプレイリスト名へドラッグ。曲を右クリック › プレイリストに追加 でも追加できます。")
    }
    static var noPlaylistsTitle: String { L("playlists.noneTitle", en: "No playlists yet", ja: "プレイリストはまだありません") }
    static var noPlaylistsHow: String {
        L("playlists.noneHow",
          en: "Make one with ＋ New playlist, or drag songs onto it. Tree mode grows a playlist from one song.",
          ja: "＋ 新しいプレイリスト で作成するか、曲をそこへドラッグ。ツリーモードでは 1 曲からプレイリストを育てられます。")
    }
    static var openTree: String { L("playlists.openTree", en: "Grow one in Tree", ja: "ツリーで作る") }
    static func selected(_ n: Int) -> String { L("playlists.selected", en: "{n} selected", ja: "{n} 曲を選択", ["n": n.formatted()]) }
    static func removeN(_ n: Int) -> String { L("playlists.removeN", en: "Remove {n}", ja: "{n} 曲を外す", ["n": n.formatted()]) }
    static var clear: String { L("playlists.clear", en: "Clear", ja: "解除") }
    static var addToPlaylist: String { L("playlists.addTo", en: "Add to playlist", ja: "プレイリストに追加") }
    static func addNTo(_ n: Int) -> String { L("addToN", ["n": n.formatted()]) }
    static var newPlaylistEllipsis: String { L("playlists.newPlEllipsis", en: "New playlist…", ja: "新しいプレイリスト…") }
    static var removeFromPlaylist: String { L("removeFromPl") }
    static var playNext: String { L("playlists.playNext", en: "Play next", ja: "次に再生") }
    static var addToQueue: String { L("playlists.addQueue", en: "Add to queue", ja: "キューに追加") }
    static var exploreSimilar: String { L("playlists.explore", en: "Explore similar in Tree", ja: "ツリーで似た曲をたどる") }
    static var playFromHere: String { L("playlists.playFrom", en: "Play from here", ja: "ここから再生") }
    static var like: String { L("playlists.like", en: "Like", ja: "お気に入り") }
    static var unlike: String { L("playlists.unlike", en: "Unlike", ja: "お気に入り解除") }
    static var footerHint: String {
        L("playlists.footer", en: "Drag rows to reorder · double-click or Return plays · Delete removes · ⌘A selects all",
          ja: "行をドラッグで並べ替え · ダブルクリックか Return で再生 · Delete で外す · ⌘A で全選択")
    }
    static var footerHintRO: String {
        L("playlists.footerRO", en: "Double-click or Return plays · drag songs to another playlist to copy them",
          ja: "ダブルクリックか Return で再生 · 曲を別のプレイリストへドラッグでコピー")
    }
    static var kickerRB: String { "rekordbox" }
    static var mirrored: String { L("playlists.mirrored", en: "Mirrored", ja: "ミラー") }
    static var mirroredTip: String {
        L("playlists.mirroredTip", en: "Follows rekordbox: updated by each new collection export", ja: "rekordbox に追従: 新しい書き出しごとに更新")
    }
    // Build (suggestions)
    static var build: String { L("playlists.build", en: "Songs that fit", ja: "合う曲") }
    static var buildTip: String {
        L("playlists.buildTip", en: "Suggestions that sound like this playlist: ＋ or drag to add",
          ja: "このプレイリストに似た曲の提案: ＋ かドラッグで追加")
    }
    static var buildHide: String { L("playlists.buildHide", en: "Hide suggestions", ja: "提案を隠す") }
    static var buildMore: String { L("playlists.buildMore", en: "More", ja: "さらに") }
    static var buildEmpty: String {
        L("playlists.buildEmpty", en: "Add a song first: suggestions follow what's in the playlist.",
          ja: "まず曲を追加してください: 提案はプレイリストの中身に基づきます。")
    }
    static var buildNone: String { L("playlists.buildNone", en: "No suggestions right now.", ja: "今は提案がありません。") }
    static var addThis: String { L("playlists.addThis", en: "Add to this playlist", ja: "このプレイリストに追加") }
    static var loading: String { L("playlists.loading", en: "Loading…", ja: "読み込み中…") }
    // rekordbox footer
    static var exportTip: String { L("exportHint") }
    static var exportNeed: String {
        L("playlists.exportNeed", en: "Make a playlist or like a song first", ja: "先にプレイリストを作るか、曲をお気に入りにしてください")
    }
    static var importTitle: String { L("rbImport") }
    static var importGo: String { L("playlists.importGo", en: "Read", ja: "読み込む") }
    static var cancel: String { L("playlists.cancel", en: "Cancel", ja: "キャンセル") }
    static var importTip: String {
        L("playlists.importTip",
          en: "Read rekordbox's collection export (File → Export Collection in xml format): its playlists show here read-only, and its BPMs are used",
          ja: "rekordbox のコレクション書き出し（ファイル → コレクションを xml 形式で書き出し）を読み込みます: プレイリストが読み取り専用で表示され、BPM も使われます")
    }
    static var working: String { L("playlists.working", en: "Working…", ja: "処理中…") }
    static var stopMirrorGo: String { L("rbMirrorStop") }
    static var followGo: String { L("rbMirrorFollow") }
    static func agoText(_ t: Double) -> String {
        let (n, u) = PlaylistLogicBridge.ago(t)
        switch u {
        case .min: return L("playlists.agoMin", en: n == 1 ? "1 minute" : "{n} minutes", ja: "{n} 分", ["n": n.formatted()])
        case .h: return L("playlists.agoH", en: n == 1 ? "1 hour" : "{n} hours", ja: "{n} 時間", ["n": n.formatted()])
        case .d: return L("playlists.agoD", en: n == 1 ? "1 day" : "{n} days", ja: "{n} 日", ["n": n.formatted()])
        }
    }
    /// "19 days ago" / "19 日前".
    static func agoPhrase(_ t: Double) -> String { L("playlists.agoPhrase", en: "{x} ago", ja: "{x}前", ["x": agoText(t)]) }
    static var rbSection: String { "rekordbox" }
    static var rbRowTipRO: String {
        L("playlists.rbRowTip", en: "rekordbox's playlist (read only)", ja: "rekordbox のプレイリスト（読み取り専用）")
    }
    static func couldntExport() -> String { L("playlists.exportFail", en: "Couldn't export", ja: "書き出せませんでした") }
    static func couldntImport() -> String { L("playlists.importFail", en: "Couldn't read the rekordbox export", ja: "rekordbox の書き出しを読み込めませんでした") }
    static func couldntMirror() -> String { L("playlists.mirrorFail", en: "Couldn't mirror rekordbox", ja: "rekordbox をミラーできませんでした") }
    static func couldntSuggest() -> String { L("playlists.suggestFail", en: "Couldn't get suggestions", ja: "提案を取得できませんでした") }
    static var offMapShort: String { L("playlists.offMap", en: "not on the map", ja: "マップ外") }
    static var renameFolder: String { L("playlists.renameFolder", en: "Rename folder", ja: "フォルダ名を変更") }
    static var newPlaylistInside: String { L("plInFolder") }
    static var newSubfolder: String { L("subfolder") }
    static var deleteFolderTip: String { L("deleteFolderTip") }
    static func deletedFolder(_ x: String) -> String { L("playlists.deletedFolder", en: "Deleted folder “{x}”", ja: "フォルダ「{x}」を削除しました", ["x": x]) }
    static var history: String { L("playlists.undoHint", en: "⌘Z undoes", ja: "⌘Z で元に戻す") }

    // Tree
    static var treeZoomIn: String { L("tree.zoomIn", en: "Zoom in (⌘+scroll or pinch)", ja: "拡大（⌘+スクロールかピンチ）") }
    static var treeZoomOut: String { L("tree.zoomOut", en: "Zoom out", ja: "縮小") }
    static var treeFitTip: String { L("tree.fitTip", en: "Fit the whole tree in view", ja: "ツリー全体を表示") }
    static var treeClearUndo: String { L("tree.cleared", en: "Cleared the tree", ja: "ツリーをクリアしました") }
    static var treeUndo: String { L("tree.undo", en: "Undo", ja: "元に戻す") }
    static var treeNewPlaylist: String { L("tree.newPl", en: "New playlist…", ja: "新しいプレイリスト…") }
    static func treeRemoved(_ x: String) -> String { L("tree.removed", en: "Removed “{x}” from the tree", ja: "「{x}」をツリーから外しました", ["x": x]) }
    static var treeLevel: String { L("tree.level", en: "Tree", ja: "ツリー") }
    static func treeSimilarTo(_ x: String) -> String { L("similarTo", ["x": x]) }
    static var treeNoNeighbours: String { L("tree.noNb", en: "No more similar songs for this one", ja: "この曲に似た曲はもうありません") }
    static func treeNbFail() -> String { L("tree.nbFail", en: "Couldn't find similar songs", ja: "似た曲を取得できませんでした") }
    static var treeNoResults: String { L("tree.noResults", en: "No songs match", ja: "一致する曲がありません") }
    static var treeInTree: String { L("tree.inTree", en: "In the tree", ja: "ツリー内") }
    static var treeKeys: String {
        L("tree.keys", en: "↑↓ siblings · → open · ← close · Return add · P play",
          ja: "↑↓ 兄弟 · → 開く · ← 閉じる · Return 追加 · P 再生")
    }
    static var treeHelpPlain: String {
        L("tree.helpPlain",
          en: "Click a song to play it; ＋ adds it to the playlist (added songs grey out); › opens its similar songs. Drag the background or scroll to pan, pinch or ⌘+scroll to zoom.",
          ja: "曲をクリックで再生。＋ でプレイリストに追加（追加した曲は薄く表示）。› で似た曲を開きます。背景をドラッグかスクロールで移動、ピンチか ⌘+スクロールで拡大縮小。")
    }
    static var treeCreated: String { L("tree.created", en: "Started a new playlist", ja: "新しいプレイリストを作成しました") }
    static var treeAddedTip: String { L("tree.addedTip", en: "In the playlist: click to remove", ja: "プレイリスト内: クリックで外す") }
}

/// PlaylistLogic lives in SummitKit (nonisolated); this keeps the call sites short.
enum PlaylistLogicBridge {
    static func ago(_ t: Double) -> (Int, SummitKit.PlaylistLogic.AgoUnit) { SummitKit.PlaylistLogic.ago(t) }
}

import SummitKit
