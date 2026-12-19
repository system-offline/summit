// [downloads] The Downloads page's words, English and Japanese.
import Foundation
import SummitUI

@MainActor
enum DLS {
    static var title: String { L("nav.downloads", en: "Downloads", ja: "ダウンロード") }

    static func serviceName(_ s: String) -> String {
        switch s { case "soundcloud": return "SoundCloud"; case "bandcamp": return "Bandcamp"; case "beatport": return "Beatport"; default: return s.capitalized }
    }
    static func serviceTag(_ s: String) -> String {
        switch s { case "soundcloud": return "SC"; case "bandcamp": return "BC"; case "beatport": return "BP"; default: return String(s.prefix(2)).uppercased() }
    }

    // header
    static var check: String { L("dl.check", en: "Check", ja: "確認") }
    static var checkTip: String { L("dl.checkTip", en: "Look at your lists again and compare them with your library", ja: "リストを読み直してライブラリと比較します") }
    static var sync: String { L("dl.sync", en: "Sync", ja: "同期") }
    static var syncTip: String { L("dl.syncTip", en: "Read your lists again, compare them with your library, and pick up any file you saved", ja: "リストを読み直してライブラリと比較し、保存済みのファイルを取り込みます") }
    static func openAll(_ n: Int) -> String { L("dl.openAll", en: "Open all {n}", ja: "{n} 件すべて開く", ["n": n]) }
    static var openAllTip: String { L("dl.openAllTip", en: "Open each one's page in your browser. Click “download” there and save the zip: Summit unpacks it.", ja: "それぞれのページをブラウザで開きます。そこで「download」を押して zip を保存すると、Summit が展開します。") }
    static var openBoughtTip: String { L("dl.openBoughtTip", en: "Open its Bandcamp page. Click “download” there, choose ALAC and save the file to Downloads: Summit picks it up and unpacks it.", ja: "Bandcamp のページを開きます。「download」を押して ALAC を選び、「ダウンロード」フォルダに保存すると Summit が取り込んで展開します。") }
    static var boughtLine: String { L("dl.bought", en: "Bought · download on its page", ja: "購入済み · ページでダウンロード") }
    static var pastedLinks: String { L("dl.pastedLinks", en: "Pasted links", ja: "貼り付けたリンク") }
    static var pastedLinkLine: String { L("dl.pastedLine", en: "Pasted link · save the file from its page", ja: "貼り付けたリンク · ページからファイルを保存") }
    static var pastePrompt: String { L("dl.paste", en: "Paste a SoundCloud track link", ja: "SoundCloud の曲リンクを貼り付け") }
    static var pasteTip: String { L("dl.pasteTip", en: "Opens the track's page. Download it there (or through its free-download link) and save the file to Downloads: Summit picks it up.", ja: "曲のページを開きます。そこで（または無料ダウンロードのリンクから）ダウンロードして「ダウンロード」フォルダに保存すると、Summit が取り込みます。") }
    static var notATrackLink: String { L("dl.notLink", en: "That doesn't look like a SoundCloud track link (soundcloud.com/artist/track)", ja: "SoundCloud の曲リンクではないようです（soundcloud.com/アーティスト/曲）") }
    static func linkAlreadyHave(_ t: String) -> String { L("dl.linkHave", en: "Already in your library: {t}", ja: "すでにライブラリにあります: {t}", ["t": t]) }
    static var setUp: String { L("dl.setUp", en: "Set up", ja: "設定") }
    static var scNeedsSetup: String { L("dl.scNeedsSetup", en: "Needs setup: reading your likes and playlists takes your own SoundCloud app key, which SoundCloud gives to Artist Pro accounts. Until then, paste track links below.", ja: "設定が必要です：「いいね」とプレイリストの読み取りには自分の SoundCloud アプリキーが必要で、SoundCloud は Artist Pro アカウントに発行しています。それまでは下に曲のリンクを貼り付けてください。") }
    static func waitingN(_ n: Int) -> String { L("dl.waitingN", en: n == 1 ? "Waiting for 1 file you're saving" : "Waiting for {n} files you're saving", ja: "保存中のファイルを待っています（{n} 件）", ["n": n]) }
    static var waitingHow: String { L("dl.waitingHow", en: "Save to Downloads, or drop the file here.", ja: "「ダウンロード」フォルダに保存するか、ここにドロップしてください。") }
    static var searchPrompt: String { L("dl.search", en: "Filter", ja: "絞り込み") }
    static var options: String { L("dl.options", en: "Folders and options", ja: "フォルダとオプション") }
    static var neverChecked: String { L("dl.never", en: "Not checked yet", ja: "未確認") }
    static func checkedAgo(_ s: String) -> String { L("dl.checkedAgo", en: "Checked {s}", ja: "確認: {s}", ["s": s]) }
    static func libraryN(_ n: Int) -> String { L("dl.libraryN", en: "compared with {n} tracks in your library", ja: "ライブラリの {n} 曲と比較", ["n": n]) }
    static var mockBanner: String { L("dl.mock", en: "Demo lists (not your accounts). Nothing here touches SoundCloud, Bandcamp, Beatport or Apple Music.", ja: "デモ用のリストです（あなたのアカウントではありません）。SoundCloud・Bandcamp・Beatport・Apple Music には一切アクセスしません。") }

    static var stepLists: String { L("dl.stepLists", en: "Reading your lists…", ja: "リストを読み込み中…") }
    static func stepReading(_ name: String, _ k: Int, _ n: Int) -> String { L("dl.stepReading", en: "Reading {name} ({k} of {n})…", ja: "{name} を読み込み中（{k} / {n}）…", ["name": name, "k": k, "n": n]) }
    static var stepMatching: String { L("dl.stepMatching", en: "Comparing with your library…", ja: "ライブラリと比較中…") }

    // groups
    static func group(_ g: DLGroup) -> String {
        switch g {
        case .staged: return L("dl.g.staged", en: "Downloaded · clean up", ja: "ダウンロード済み · 整理")
        case .syncing: return L("dl.g.syncing", en: "Downloading", ja: "ダウンロード中")
        case .handed: return L("dl.g.handed", en: "Sent to Apple Music", ja: "Apple Music に送信済み")
        case .ready: return L("dl.g.ready", en: "Bought · get the files", ja: "購入済み · ファイルを取得")
        case .needsYou: return L("dl.g.needsYou", en: "Needs you", ja: "あなたの操作が必要")
        case .unavailable: return L("dl.g.unavailable", en: "Not available", ja: "ダウンロード不可")
        case .toBuy: return L("dl.g.toBuy", en: "To buy", ja: "未購入")
        case .have: return L("dl.g.have", en: "Already have", ja: "所有済み")
        case .ignored: return L("dl.g.ignored", en: "Ignored", ja: "無視")
        }
    }
    static func groupHelp(_ g: DLGroup) -> String {
        switch g {
        case .staged: return L("dl.h.staged", en: "Fix names and playlists, then send. Only these new files are changed.", ja: "名前とプレイリストを整えて送信。変更されるのはこの新しいファイルだけです。")
        case .syncing: return ""
        case .handed: return L("dl.h.handed", en: "Apple Music is importing these. Summit adds them to playlists and analyses them when they arrive.", ja: "Apple Music が取り込み中です。届いたらプレイリストに追加して解析します。")
        case .ready: return L("dl.h.ready", en: "Bought on Bandcamp, not in your library. Open, click “download” there, save the zip: Summit unpacks it.", ja: "Bandcamp で購入済みでライブラリにない曲。開いて「download」を押し、zip を保存すると Summit が展開します。")
        case .needsYou: return L("dl.h.needsYou", en: "Free downloads only you can click. Open one, save the file to Downloads (or drop it here): Summit picks it up.", ja: "あなたのクリックが必要な無料ダウンロード。開いて「ダウンロード」フォルダに保存する（またはここにドロップする）と、Summit が取り込みます。")
        case .unavailable: return L("dl.h.unavailable", en: "Streaming only. Find them on Bandcamp (add to your wishlist) or search Beatport.", ja: "ストリーミングのみ。Bandcamp で探してウィッシュリストに追加するか、Beatport で検索できます。")
        case .toBuy: return L("dl.h.toBuy", en: "On your wishlist. Once bought, they move up to Bought.", ja: "ウィッシュリストにあります。購入すると「購入済み」に移ります。")
        case .have: return L("dl.h.have", en: "Matched to tracks in your library. Wrong match? Say it's a different version.", ja: "ライブラリの曲と一致しました。違う場合は「別バージョン」を押してください。")
        case .ignored: return L("dl.h.ignored", en: "Hidden on your request. Restore brings them back.", ja: "非表示にした曲。「戻す」で元に戻ります。")
        }
    }

    // row actions
    static var download: String { L("dl.download", en: "Download", ja: "ダウンロード") }
    static func downloadAll(_ n: Int) -> String { L("dl.downloadAll", en: "Download all {n}", ja: "{n} 曲すべてダウンロード", ["n": n]) }
    static var openPage: String { L("dl.open", en: "Open", ja: "開く") }
    static var openPageTip: String { L("dl.openTip", en: "Open the download page in your browser. Save the file to Downloads and Summit picks it up.", ja: "ブラウザでダウンロードページを開きます。「ダウンロード」フォルダに保存すると Summit が取り込みます。") }
    static var waitingFile: String { L("dl.waitingFile", en: "Waiting for the file…", ja: "ファイルを待っています…") }
    static func freeVia(_ gate: String) -> String { L("dl.freeVia", en: "Free via {g}", ja: "{g} で無料", ["g": gate]) }
    static var freeOnPage: String { L("dl.freeOnPage", en: "Free on the track's page", ja: "曲のページで無料") }
    static var find: String { L("dl.find", en: "Find…", ja: "探す…") }
    static var findTip: String { L("dl.findTip", en: "Search Bandcamp and Beatport for this track", ja: "Bandcamp と Beatport でこの曲を探します") }
    static func inCart(_ s: String) -> String { L("dl.inCart", en: "Saved on {s}", ja: "{s} に保存済み", ["s": s]) }
    static func wishlisted(_ s: String) -> String { L("dl.wishlisted", en: "On your {s} wishlist", ja: "{s} のウィッシュリストに追加済み", ["s": s]) }
    static var openCart: String { L("dl.openCart", en: "Open it", ja: "開く") }
    static func artistLinks(_ s: String) -> String { L("dl.artistLinks", en: "The artist links {s}", ja: "アーティストが {s} へリンク", ["s": s]) }
    static var buyPage: String { L("dl.buyPage", en: "Open store page", ja: "ストアを開く") }
    static var ignore: String { L("dl.ignore", en: "Ignore", ja: "無視") }
    static var ignoreTip: String { L("dl.ignoreTip", en: "Hide this track from the list (you can bring it back)", ja: "この曲をリストから隠します（あとで戻せます）") }
    static var restore: String { L("dl.restore", en: "Restore", ja: "戻す") }
    static var different: String { L("dl.different", en: "Different version", ja: "別バージョン") }
    static var differentTip: String { L("dl.differentTip", en: "That's not the same track: stop matching it to this one", ja: "同じ曲ではありません：この曲との一致を解除します") }
    static var sameTrack: String { L("dl.same", en: "Same track", ja: "同じ曲") }
    static var sameTip: String { L("dl.sameTip", en: "I already have this: it's that track", ja: "すでに持っています：その曲です") }
    static var retry: String { L("dl.retry", en: "Try again", ja: "再試行") }
    static var stop: String { L("dl.stop", en: "Stop", ja: "停止") }
    static var showInLibrary: String { L("dl.showInLibrary", en: "Show in library", ja: "ライブラリで表示") }
    static var openSourcePage: String { L("dl.openSource", en: "Open its page", ja: "ページを開く") }
    static var queued: String { L("dl.queued", en: "Queued", ja: "待機中") }
    static var downloadFailed: String { L("dl.failed", en: "The download didn't finish", ja: "ダウンロードが完了しませんでした") }
    static var inWishlist: String { L("dl.inWishlist", en: "Not bought yet", ja: "未購入") }
    static var waitingMusic: String { L("dl.waitingMusic", en: "Waiting for Apple Music", ja: "Apple Music を待っています") }

    // matching, explained
    static func why(_ w: DLWhy, imported: Bool) -> String {
        if imported { return L("dl.why.imported", en: "added by Summit", ja: "Summit が追加") }
        if w.user { return L("dl.why.user", en: "you said it's this track", ja: "あなたが同じ曲と指定") }
        if w.isrc { return L("dl.why.isrc", en: "same ISRC", ja: "ISRC が同じ") }
        var parts: [String] = []
        let t = w.title == "exact" ? L("dl.why.title", en: "same title", ja: "タイトル一致") : L("dl.why.titleFuzzy", en: "title nearly the same", ja: "タイトルがほぼ一致")
        switch w.artist {
        case "same": parts.append(L("dl.why.artist", en: "{t} + artist", ja: "{t} + アーティスト一致", ["t": t]))
        case "partial": parts.append(L("dl.why.artistPartial", en: "{t} + one of the artists", ja: "{t} + アーティストの一部が一致", ["t": t]))
        case "remixer": parts.append(L("dl.why.remixer", en: "{t} + remixer", ja: "{t} + リミキサー一致", ["t": t]))
        default: parts.append(L("dl.why.noArtist", en: "{t}, artist unknown", ja: "{t}、アーティスト不明", ["t": t]))
        }
        if w.version == "cut" { parts.append(L("dl.why.cut", en: "another cut", ja: "別の尺")) }
        if w.version == "different" { parts.append(L("dl.why.otherVersion", en: "another version", ja: "別バージョン")) }
        if let a = w.remoteMs, let b = w.localMs, a > 0, b > 0 { parts.append("\(dlDuration(a)) vs \(dlDuration(b))") }
        return parts.joined(separator: ", ")
    }
    static func matched(_ s: String) -> String { L("dl.matched", en: "matched: {s}", ja: "一致: {s}", ["s": s]) }
    static func similar(_ s: String) -> String { L("dl.similar", en: "In your library: {s}", ja: "ライブラリ内: {s}", ["s": s]) }
    static func moreSimilar(_ n: Int) -> String { L("dl.moreSimilar", en: "+{n} similar", ja: "類似 +{n}", ["n": n]) }
    static var similarTitle: String { L("dl.similarTitle", en: "Similar tracks in your library", ja: "ライブラリ内の類似曲") }

    // toasts
    static func ignoredToast(_ n: Int) -> String { L("dl.t.ignored", en: n == 1 ? "Ignored" : "Ignored {n} tracks", ja: "{n} 曲を無視しました", ["n": n]) }
    static func restoredToast(_ n: Int) -> String { L("dl.t.restored", en: n == 1 ? "Restored" : "Restored {n} tracks", ja: "{n} 曲を戻しました", ["n": n]) }
    static func droppedToast(_ n: Int, _ matched: Int) -> String {
        matched > 0 ? L("dl.t.dropped", en: "{m} matched to tracks waiting for a file", ja: "{m} 件を待機中の曲に割り当てました", ["m": matched])
            : L("dl.t.droppedNone", en: "{n} added to the inbox; none matched a track that's waiting yet", ja: "{n} 件を受信フォルダに追加しました（待機中の曲には一致しませんでした）", ["n": n])
    }
    static var differentToast: String { L("dl.t.different", en: "Marked as a different version. Summit will remember.", ja: "別バージョンとして記憶しました。") }
    static var sameToast: String { L("dl.t.same", en: "Marked as already in your library. Summit will remember.", ja: "所有済みとして記憶しました。") }
    static func discardedToast(_ n: Int) -> String { L("dl.t.discarded", en: n == 1 ? "Download discarded" : "{n} downloads discarded", ja: "{n} 件のダウンロードを破棄しました", ["n": n]) }
    static func cartToast(_ result: String, _ store: String) -> String {
        switch result {
        case "added": return L("dl.t.cart", en: "Saved on {s}", ja: "{s} に保存しました", ["s": store])
        case "already_in_cart": return L("dl.t.cartAlready", en: "Already saved on {s}", ja: "すでに {s} に保存済みです", ["s": store])
        case "wishlisted": return L("dl.t.wishlisted", en: "Added to your {s} wishlist", ja: "{s} のウィッシュリストに追加しました", ["s": store])
        default: return L("dl.t.cartOpen", en: "Opened the {s} page: click Buy there", ja: "{s} のページを開きました。そこで購入してください", ["s": store])
        }
    }

    // pipeline strip
    static func downloadingN(_ done: Int, _ n: Int) -> String { L("dl.p.downloading", en: "Downloading {d} of {n}", ja: "ダウンロード中 {d} / {n}", ["d": done, "n": n]) }
    static func stagedN(_ n: Int) -> String { L("dl.p.staged", en: n == 1 ? "1 download ready to clean up" : "{n} downloads ready to clean up", ja: "{n} 件のダウンロードを整理できます", ["n": n]) }
    static func sendN(_ n: Int) -> String { L("dl.p.send", en: "Send {n} to Apple Music", ja: "{n} 曲を Apple Music に送る", ["n": n]) }
    static var sendTip: String { L("dl.p.sendTip", en: "Write the names into the new files and hand them to Apple Music. Summit then adds them to playlists and analyses them.", ja: "名前を新しいファイルに書き込み、Apple Music に渡します。その後プレイリストに追加して解析します。") }
    static func sendSelected(_ n: Int) -> String { L("dl.p.sendSel", en: "Send selected ({n})", ja: "選択した {n} 曲を送る", ["n": n]) }
    static func importing(_ d: Int, _ n: Int) -> String { L("dl.p.importing", en: "Apple Music is importing: {d} of {n} in your library", ja: "Apple Music が取り込み中: {d} / {n} がライブラリに追加", ["d": d, "n": n]) }
    static var musicClosed: String { L("dl.p.musicClosed", en: "Music isn't open, so the files are waiting.", ja: "ミュージックが起動していないため、ファイルは待機中です。") }
    static var openMusic: String { L("dl.p.openMusic", en: "Open Music", ja: "ミュージックを開く") }
    static func added(_ n: Int) -> String { L("dl.p.added", en: "{n} added", ja: "{n} 曲を追加", ["n": n]) }
    static func analysing(_ d: Int, _ n: Int) -> String { L("dl.p.analysing", en: "analysing {d}/{n}", ja: "解析中 {d}/{n}", ["d": d, "n": n]) }
    static var analysed: String { L("dl.p.analysed", en: "analysed", ja: "解析済み") }
    static func inPlaylists(_ s: String) -> String { L("dl.p.inPlaylists", en: "in {s}", ja: "プレイリスト: {s}", ["s": s]) }
    static func notAdded(_ n: Int) -> String { L("dl.p.notAdded", en: "{n} not added", ja: "{n} 曲は追加できませんでした", ["n": n]) }
    static var dismiss: String { L("dl.dismiss", en: "Hide", ja: "隠す") }

    // rekordbox
    static var rbQuestion: String { L("dl.rb.q", en: "And rekordbox?", ja: "rekordbox では？") }
    static var rbTitle: String { L("dl.rb.title", en: "How new tracks reach rekordbox", ja: "新しい曲が rekordbox に届くまで") }
    static var rbBody: String {
        L("dl.rb.body",
          en: "Summit never touches rekordbox's database. New tracks get there the same way your library always has:\n1. Apple Music imports the files, so they appear in rekordbox's iTunes view: press the refresh arrow at the top of that view (or restart rekordbox). With “Add to Apple Music playlists” on, they are in their playlists there too.\n2. Or export from Summit: playlists with grids and cues, to a USB stick for CDJ / XDJ or as a rekordbox XML.",
          ja: "Summit は rekordbox のデータベースには一切触れません。新しい曲はこれまでと同じ経路で届きます：\n1. Apple Music がファイルを取り込むので、rekordbox の iTunes ビューに表示されます。ビュー上部の更新ボタンを押す（または rekordbox を再起動）。「Apple Music のプレイリストに追加」がオンなら、プレイリストにも入っています。\n2. または Summit から書き出し：グリッドとキュー付きのプレイリストを CDJ / XDJ 用 USB、または rekordbox XML として。")
    }

    // sources column
    static var allLists: String { L("dl.allLists", en: "All lists", ja: "すべてのリスト") }
    static func newN(_ n: Int) -> String { L("dl.newN", en: "{n} new", ja: "新着 {n}", ["n": n]) }
    static var connect: String { L("dl.connect", en: "Connect", ja: "接続") }
    static var signOut: String { L("dl.signOut", en: "Sign out", ja: "サインアウト") }
    static var signInAgain: String { L("dl.signInAgain", en: "Sign in again", ja: "再サインイン") }
    static func connectedAs(_ u: String) -> String { L("dl.connectedAs", en: "connected as {u}", ja: "{u} として接続中", ["u": u]) }
    static var searchOnly: String { L("dl.searchOnly", en: "store search, no sign-in needed", ja: "ストア検索のみ（サインイン不要）") }
    static var notConnected: String { L("dl.notConnected", en: "not connected", ja: "未接続") }
    static var followTip: String { L("dl.followTip", en: "Follow this list: its tracks are compared with your library", ja: "このリストを追跡：ライブラリと比較します") }
    static func listKind(_ k: String) -> String {
        switch k {
        case "likes": return L("dl.k.likes", en: "Likes", ja: "いいね")
        case "purchases", "collection": return L("dl.k.purchases", en: "Purchases", ja: "購入済み")
        case "wishlist": return L("dl.k.wishlist", en: "Wishlist", ja: "ウィッシュリスト")
        case "links": return pastedLinks
        default: return k
        }
    }
    static func goesTo(_ p: String) -> String { L("dl.goesTo", en: "New tracks go to the playlist “{p}”", ja: "新しい曲はプレイリスト「{p}」に入ります", ["p": p]) }
    static var playlistFor: String { L("dl.playlistFor", en: "Playlist for new tracks", ja: "新しい曲を入れるプレイリスト") }
    static var noPlaylist: String { L("dl.noPlaylist", en: "No playlist", ja: "プレイリストなし") }

    // empty states
    static var emptyTitle: String { L("dl.e.title", en: "What have you liked or bought that you never downloaded?", ja: "「いいね」や購入をしたまま、ダウンロードしていない曲は？") }
    static var emptySC: String { L("dl.e.sc", en: "Likes and playlists need your own SoundCloud app key (Artist Pro accounts). Without one, paste track links below.", ja: "「いいね」とプレイリストには自分の SoundCloud アプリキー（Artist Pro アカウント）が必要です。なければ下に曲のリンクを貼り付けてください。") }
    static var emptyBC: String { L("dl.e.bc", en: "Connect Bandcamp to see what you've bought that isn't in your library, and get it in with a couple of clicks.", ja: "Bandcamp を接続すると、購入済みでライブラリにない曲が分かり、数クリックで取り込めます。") }
    static var emptyBP: String { L("dl.e.bp", en: "For tracks with no download, Summit opens the right Beatport search in your browser.", ja: "ダウンロードできない曲は、Beatport の検索結果をブラウザで直接開けます。") }
    static var emptyHow: String { L("dl.e.how", en: "Sync shows what's missing. You save the files in your browser; Summit picks them up, you tidy the names here, and it hands them to Apple Music, adds them to playlists and analyses them.", ja: "「同期」で足りない曲が分かります。ブラウザでファイルを保存すると Summit が取り込み、ここで名前を整えたあと Apple Music に渡し、プレイリストに追加して解析します。") }
    static var pickTitle: String { L("dl.e.pick", en: "Tick the lists to follow", ja: "追跡するリストにチェックを入れてください") }
    static var pickMsg: String { L("dl.e.pickMsg", en: "On the left: your likes, playlists, purchases and wishlist. Summit compares each ticked list with your library and shows what's missing.", ja: "左側に「いいね」・プレイリスト・購入済み・ウィッシュリストがあります。チェックしたリストをライブラリと比較し、足りない曲を表示します。") }
    static var allHaveTitle: String { L("dl.e.allHave", en: "You're up to date", ja: "すべて揃っています") }
    static var allHaveMsg: String { L("dl.e.allHaveMsg", en: "Everything in the lists you follow is already in your library.", ja: "追跡中のリストの曲は、すべてライブラリにあります。") }
    static var noServiceTitle: String { L("dl.e.noService", en: "Downloads aren't part of this build yet", ja: "このビルドにはダウンロード機能がまだ含まれていません") }
    static var noServiceMsg: String { L("dl.e.noServiceMsg", en: "The SoundCloud / Bandcamp / Beatport connection isn't in this version of Summit's engine.", ja: "このバージョンのエンジンには SoundCloud / Bandcamp / Beatport との接続が含まれていません。") }
    static var nothingMatches: String { L("dl.e.filter", en: "Nothing matches the filter", ja: "絞り込みに一致する曲はありません") }

    // cleanup
    static var fTitle: String { L("dl.c.title", en: "Title", ja: "タイトル") }
    static var fMix: String { L("dl.c.mix", en: "Mix name", ja: "ミックス名") }
    static var fArtist: String { L("dl.c.artist", en: "Artist", ja: "アーティスト") }
    static var addPlaylist: String { L("dl.c.addPlaylist", en: "Add to a playlist", ja: "プレイリストに追加") }
    static var newPlaylist: String { L("dl.c.newPlaylist", en: "New playlist…", ja: "新規プレイリスト…") }
    static var newPlaylistPrompt: String { L("dl.c.newPlaylistPrompt", en: "Playlist name", ja: "プレイリスト名") }
    static var discard: String { L("dl.c.discard", en: "Discard this download", ja: "このダウンロードを破棄") }
    static var resetNames: String { L("dl.c.reset", en: "Use the source's names", ja: "元の名前に戻す") }
    static var dropArt: String { L("dl.c.dropArt", en: "Drop an image here to change the cover", ja: "画像をドロップしてカバーを変更") }
    static func bulk(_ n: Int) -> String { L("dl.c.bulk", en: "{n} selected", ja: "{n} 曲を選択中", ["n": n]) }
    static var keys: String { L("dl.c.keys", en: "↑↓ move · ⇧ select more · Return send · ⌫ discard · Tab next field", ja: "↑↓ 移動 · ⇧ 複数選択 · Return 送信 · ⌫ 破棄 · Tab 次の欄") }
    static var listKeys: String { L("dl.keys", en: "↑↓ move · Return does the row's action · I ignore · ⌘A all", ja: "↑↓ 移動 · Return 行の操作 · I 無視 · ⌘A すべて") }

    // find sheet
    static func findTitle(_ t: String) -> String { L("dl.f.title", en: "Find “{t}”", ja: "「{t}」を探す", ["t": t]) }
    static var findSearching: String { L("dl.f.searching", en: "Searching Bandcamp…", ja: "Bandcamp を検索中…") }
    static var findNone: String { L("dl.f.none", en: "Bandcamp doesn't have it under this name. Try the stores' own search below.", ja: "Bandcamp にはこの名前で見つかりませんでした。下のストア検索も試せます。") }
    static func saveToBuy(_ service: String) -> String {
        service == "bandcamp" ? L("dl.f.wish", en: "Add to wishlist", ja: "ウィッシュリストに追加") : L("dl.f.add", en: "Save to buy", ja: "購入用に保存")
    }
    static var inCartShort: String { L("dl.f.inCart", en: "Saved", ja: "追加済み") }
    static var bestMatch: String { L("dl.f.best", en: "best match", ja: "最有力") }
    static var likelyOther: String { L("dl.f.other", en: "probably something else", ja: "別の曲の可能性") }
    static func searchOn(_ s: String) -> String { L("dl.f.searchOn", en: "Search on {s}", ja: "{s} で検索", ["s": s]) }
    static var close: String { L("dl.close", en: "Close", ja: "閉じる") }
    static var looking: String { L("dl.f.looking", en: "Looking for", ja: "探している曲") }

    // connect sheet
    static func connectTitle(_ s: String) -> String { L("dl.cn.title", en: "Connect {s}", ja: "{s} を接続", ["s": s]) }
    static var scSetup: String { L("dl.cn.scSetup", en: "SoundCloud gives each app its own key. Register an app at soundcloud.com/you/apps (SoundCloud currently asks for an Artist Pro plan for this), then paste its Client ID and Client Secret here. They are kept in your Mac's Keychain. Summit only reads your likes and playlists: SoundCloud's terms don't let an app download, so free downloads open in your browser.", ja: "SoundCloud はアプリごとにキーを発行します。soundcloud.com/you/apps でアプリを登録し（現在は Artist Pro プランが必要です）、Client ID と Client Secret をここに貼り付けてください。Mac のキーチェーンに保存されます。Summit が行うのは「いいね」とプレイリストの読み取りだけです。SoundCloud の規約によりアプリからのダウンロードはできないため、無料ダウンロードはブラウザで開きます。") }
    static var scRedirect: String { L("dl.cn.scRedirect", en: "When SoundCloud asks for a redirect address, use:", ja: "リダイレクト先を聞かれたら、次を入力：") }
    static var clientID: String { L("dl.cn.clientID", en: "Client ID", ja: "Client ID") }
    static var clientSecret: String { L("dl.cn.clientSecret", en: "Client Secret", ja: "Client Secret") }
    static var saveKey: String { L("dl.cn.save", en: "Save and continue", ja: "保存して続ける") }
    static var scOpen: String { L("dl.cn.scOpen", en: "Sign in with SoundCloud", ja: "SoundCloud でサインイン") }
    static var scOpenHelp: String { L("dl.cn.scOpenHelp", en: "Your browser opens SoundCloud. Allow Summit there and you come back here by yourself.", ja: "ブラウザで SoundCloud が開きます。許可すると自動的にここに戻ります。") }
    static var scPaste: String { L("dl.cn.scPaste", en: "Didn't come back? Paste the address your browser ended on:", ja: "戻らない場合は、ブラウザに表示されたアドレスを貼り付け：") }
    static var finish: String { L("dl.cn.finish", en: "Finish", ja: "完了") }
    static var bcHelp: String { L("dl.cn.bcHelp", en: "Sign in to Bandcamp below. Summit keeps only the session (in your Keychain), never your password.", ja: "下で Bandcamp にサインインしてください。保存するのはセッションのみ（キーチェーン内）で、パスワードは保存しません。") }
    static var waitingSignIn: String { L("dl.cn.waiting", en: "Waiting for you to sign in…", ja: "サインインを待っています…") }
    static var connectedDone: String { L("dl.cn.done", en: "Connected", ja: "接続しました") }

    // options
    static var optTitle: String { L("dl.o.title", en: "Downloads", ja: "ダウンロード") }
    static var optHandoff: String { L("dl.o.handoff", en: "Hand new files to Apple Music through", ja: "新しいファイルを Apple Music に渡すフォルダ") }
    static var optHandoffHelp: String { L("dl.o.handoffHelp", en: "Music's “Automatically Add to Music” folder. Summit only ever moves its own new downloads into it; nothing already in your library is touched.", ja: "ミュージックの「“ミュージック”に自動的に追加」フォルダ。Summit が入れるのは新しくダウンロードしたファイルだけで、既存のライブラリには触れません。") }
    static var choose: String { L("dl.o.choose", en: "Choose…", ja: "選択…") }
    static var reset: String { L("dl.o.reset", en: "Use Music's folder", ja: "ミュージックのフォルダに戻す") }
    static var optMusicPlaylists: String { L("dl.o.musicPlaylists", en: "Add new tracks to Apple Music playlists", ja: "新しい曲を Apple Music のプレイリストに追加") }
    static var optMusicPlaylistsHelp: String { L("dl.o.musicPlaylistsHelp", en: "After Music imports them, the new tracks are added to playlists of the same names there (made if missing), so rekordbox's iTunes view shows them in playlists. Only these new tracks are added; nothing is removed or reordered. macOS asks once to let Summit control Music.", ja: "ミュージックが取り込んだあと、同じ名前のプレイリスト（なければ作成）に新しい曲を追加します。rekordbox の iTunes ビューでもプレイリストに表示されます。追加するのは新しい曲だけで、削除や並べ替えはしません。初回に macOS が「ミュージック」の制御許可を求めます。") }
    static var optWatchDownloads: String { L("dl.o.watchDownloads", en: "Pick up free downloads saved to my Downloads folder", ja: "「ダウンロード」フォルダに保存した無料ダウンロードを取り込む") }
    static var optWatchDownloadsHelp: String { L("dl.o.watchDownloadsHelp", en: "Only files that match a track you opened from here are copied. The original stays where you saved it.", ja: "ここから開いた曲に一致するファイルだけをコピーします。元のファイルは保存先に残ります。") }
    static var optStaging: String { L("dl.o.staging", en: "Downloads wait here until you send them", ja: "送信するまでダウンロードを置く場所") }
    static var reveal: String { L("dl.o.reveal", en: "Show in Finder", ja: "Finder で表示") }
    static var scratchNote: String { L("dl.o.scratch", en: "Test run: a scratch folder and a stand-in for Music are used. Apple Music is not involved.", ja: "テスト実行：一時フォルダと代役のミュージックを使用中。Apple Music は関与しません。") }
    static var handoffScratchRefused: String { L("dl.o.scratchRefused", en: "A test run can't hand files to the real Music folder.", ja: "テスト実行では実際のミュージックフォルダに渡せません。") }
    static func handoffMissing(_ p: String) -> String { L("dl.o.missing", en: "The folder “{p}” doesn't exist. Open Music once, or choose the folder in Folders and options.", ja: "フォルダ「{p}」がありません。ミュージックを一度開くか、「フォルダとオプション」で選択してください。", ["p": p]) }
    static func musicPlaylistProblem(_ e: String) -> String { L("dl.o.musicProblem", en: "Apple Music playlists: {e}", ja: "Apple Music のプレイリスト: {e}", ["e": e]) }
}
