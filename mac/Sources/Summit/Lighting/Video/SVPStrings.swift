import Foundation
import SummitUI

/// Lighting › Videos strings (EN/JA). Keys are prefixed `video.`.
@MainActor
enum SVPS {
    static var tab: String { L("video.tab", en: "Videos", ja: "動画") }
    static var stage: String { L("video.stage", en: "Stage", ja: "ステージ") }
    static var tabHelp: String { L("video.tab.help", en: "Stage: the live lighting. Videos: show videos you've made, to send to someone planning an event.",
                                   ja: "ステージ：ライブ照明。動画：作成したショー動画（イベントを検討中の方に送れます）。") }
    static var makeMenu: String { L("video.menu.make", en: "Make Show Video…", ja: "ショー動画を作成…") }
    static var makeMenuNeedsShow: String { L("video.menu.needsShow", en: "Make Show Video… (generate a light show first)", ja: "ショー動画を作成…（先にライトショーを生成）") }
    static var makeButton: String { L("video.make", en: "Make show video…", ja: "ショー動画を作成…") }
    static var makeHelp: String { L("video.make.help", en: "Film the selected track's light show from in front of the rig, in sync with the song",
                                    ja: "選んだ曲のライトショーを、機材の正面から曲に合わせて撮影します") }
    static var open: String { L("video.open", en: "Open", ja: "開く") }
    static var reveal: String { L("video.reveal", en: "Show in Finder", ja: "Finder で表示") }
    static var copyDownloads: String { L("video.copyDl", en: "Copy to Downloads", ja: "ダウンロードにコピー") }
    static var share: String { L("video.share", en: "Share…", ja: "共有…") }
    static var delete: String { L("video.delete", en: "Delete", ja: "削除") }
    static var deleteAll: String { L("video.deleteAll", en: "Delete all…", ja: "すべて削除…") }
    static var play: String { L("video.play", en: "Play", ja: "再生") }
    static var close: String { L("video.close", en: "Close", ja: "閉じる") }
    static var cancel: String { L("video.cancel", en: "Cancel", ja: "キャンセル") }
    static var pause: String { L("video.pause", en: "Pause", ja: "一時停止") }
    static var resume: String { L("video.resume", en: "Resume", ja: "再開") }
    static var retry: String { L("video.retry", en: "Try again", ja: "再試行") }
    // [fixlight] A failed job: what went wrong in words, and Remove instead of Cancel (QA lighting.md 10).
    static var remove: String { L("video.remove", en: "Remove", ja: "削除") }
    static var removeHelp: String { L("video.remove.help", en: "Remove this job and its unfinished pieces", ja: "このジョブと途中までの動画を削除します") }
    static var retryHelp: String { L("video.retry.help", en: "Pick up where it stopped: damaged pieces are rendered again", ja: "止まったところから再開します。壊れた部分は作り直します") }
    /// The worker's error ("Mux: chunk 40 unreadable", "Encoder: …") as a sentence for people; the raw text stays
    /// in the tooltip.
    static func humanError(_ raw: String) -> String {
        let r = raw.lowercased()
        if (r.hasPrefix("mux") && r.contains("chunk")) || r.contains("encoder: chunk") {
            return L("video.err.chunk", en: "Part of the video was damaged while saving. Try again renders that part again.",
                     ja: "保存中に動画の一部が壊れました。再試行するとその部分を作り直します。")
        }
        if r.hasPrefix("audio") { return L("video.err.audio", en: "Couldn't read the track's audio file.", ja: "曲の音声ファイルを読み込めません。") }
        if r.hasPrefix("show") { return L("video.err.show", en: "Couldn't read this track's light show.", ja: "この曲のライトショーを読み込めません。") }
        if r.hasPrefix("director") || r.hasPrefix("edl") {
            return L("video.err.director", en: "Couldn't plan the camera shots for this show.", ja: "このショーのカメラ割りを作れませんでした。")
        }
        if r.hasPrefix("encoder") || r.hasPrefix("renderer") || r.hasPrefix("mux") {
            return L("video.err.encode", en: "Rendering stopped with an error. Try again picks up where it left off.",
                     ja: "レンダリング中にエラーが起きました。再試行すると続きから再開します。")
        }
        return L("video.err.other", en: "Something went wrong while making the video. Try again picks up where it left off.",
                 ja: "動画の作成中に問題が起きました。再試行すると続きから再開します。")
    }
    static var copyFailed: String { L("video.copyFailed", en: "Couldn't copy", ja: "コピーできません") }

    static func noShow(_ t: String) -> String { L("video.noShow", en: "“{t}” has no light show yet. Generate one first.", ja: "「{t}」にはまだライトショーがありません。先に生成してください。", ["t": t]) }
    static func noAudio(_ t: String) -> String { L("video.noAudio", en: "Couldn't find the audio file for “{t}”.", ja: "「{t}」の音声ファイルが見つかりません。", ["t": t]) }
    static func queued(_ t: String) -> String { L("video.queued", en: "Making a show video of “{t}”", ja: "「{t}」のショー動画を作成中", ["t": t]) }
    static func done(_ t: String) -> String { L("video.done", en: "Show video of “{t}” is ready", ja: "「{t}」のショー動画ができました", ["t": t]) }
    static func failed(_ t: String, _ e: String) -> String { L("video.failed", en: "Show video of “{t}” failed: {e}", ja: "「{t}」のショー動画に失敗：{e}", ["t": t, "e": e]) }
    static func copied(_ n: Int) -> String { n == 1 ? L("video.copied1", en: "Copied to Downloads", ja: "ダウンロードにコピーしました") : L("video.copiedN", en: "Copied {n} videos to Downloads", ja: "{n} 本をダウンロードにコピーしました", ["n": n]) }
    static func deleted(_ n: Int) -> String { n == 1 ? L("video.deleted1", en: "Moved the video to the Trash", ja: "動画をゴミ箱に移しました") : L("video.deletedN", en: "Moved {n} videos to the Trash", ja: "{n} 本の動画をゴミ箱に移しました", ["n": n]) }
    static func deleteAction(_ n: Int) -> String { L("video.deleteAct", en: "Delete {n} Videos", ja: "動画 {n} 本の削除", ["n": n]) }
    static func deleteAllConfirm(_ n: Int, _ size: String) -> String { L("video.deleteAllQ", en: "Move all {n} show videos ({s}) to the Trash?", ja: "ショー動画 {n} 本（{s}）をすべてゴミ箱に移しますか？", ["n": n, "s": size]) }
    static var deleteAllInfo: String { L("video.deleteAllInfo", en: "You can put them back from the Trash, or with Undo.", ja: "ゴミ箱または取り消しで元に戻せます。") }

    static var holdLive: String { L("video.hold.live", en: "Waiting: Live mode is on", ja: "待機中：ライブモード中") }
    static var holdDecks: String { L("video.hold.decks", en: "Waiting: a deck is playing", ja: "待機中：デッキ再生中") }

    // the list
    static var emptyTitle: String { L("video.empty.title", en: "No show videos yet", ja: "ショー動画はまだありません") }
    static var emptyMsg: String { L("video.empty.msg", en: "Right-click any track › Make Show Video… Summit films its light show in real time from in front of the rig, cut to the music, at 120 frames a second. Send it to anyone planning an event.",
                                    ja: "曲を右クリック ›「ショー動画を作成…」。ライトショーを機材の正面から実時間のまま撮影し、曲に合わせて編集します（毎秒 120 コマ）。イベントを検討中の方に送れます。") }
    static var emptyAction: String { L("video.empty.action", en: "Make one for the selected track", ja: "選んだ曲で作成") }
    static func total(_ n: Int, _ size: String) -> String { n == 1 ? L("video.total1", en: "1 video · {s}", ja: "動画 1 本・{s}", ["s": size]) : L("video.total", en: "{n} videos · {s}", ja: "動画 {n} 本・{s}", ["n": n, "s": size]) }
    static var folderHelp: String { L("video.folder.help", en: "Open the folder (~/Documents/Summit Show Videos)", ja: "フォルダを開く（~/Documents/Summit Show Videos）") }
    static var rowHelp: String { L("video.row.help", en: "Double-click or Space to play · drag to Finder, Mail or Messages · right-click for more",
                                   ja: "ダブルクリックまたはスペースで再生・Finder／メール／メッセージへドラッグ・右クリックでその他") }
    static var rendering: String { L("video.st.rendering", en: "Rendering", ja: "レンダリング中") }
    static var directing: String { L("video.st.directing", en: "Planning the shots…", ja: "ショットを計画中…") }
    static var finishing: String { L("video.st.finishing", en: "Adding the sound…", ja: "音声を合成中…") }
    static var queuedSt: String { L("video.st.queued", en: "Queued", ja: "待機中") }
    static var pausedSt: String { L("video.st.paused", en: "Paused", ja: "一時停止中") }
    static var failedSt: String { L("video.st.failed", en: "Failed", ja: "失敗") }
    static func etaLeft(_ s: String) -> String { L("video.eta", en: "{t} left", ja: "残り {t}", ["t": s]) }
    static func fpsText(_ f: Double) -> String { L("video.fps", en: "{f} frames/s", ja: "毎秒 {f} コマ", ["f": String(format: "%.1f", f)]) }
    static func shots(_ n: Int) -> String { L("video.shots", en: "{n} shots", ja: "{n} ショット", ["n": n]) }
    static var whyTitle: String { L("video.why", en: "How it was made", ja: "作り方") }

    // the sheet
    static var sheetTitle: String { L("video.sheet.title", en: "Make show video", ja: "ショー動画を作成") }
    static var sheetIntro: String { L("video.sheet.intro", en: "The song plays through in real time with its light show, filmed from in front of the rig: a slow push-in through each build, then a hard cut back out, low and wide, on the drop. No people, just the lighting.",
                                      ja: "曲をそのままの速さで流し、ライトショーを機材の正面から撮ります。ビルドではゆっくり寄り、ドロップで低く広い画に切り替えます。人は映さず、照明だけ。") }
    static var style: String { L("video.sheet.style", en: "Style", ja: "スタイル") }
    static var length: String { L("video.sheet.length", en: "Length", ja: "長さ") }
    static var quality: String { L("video.sheet.quality", en: "Quality", ja: "画質") }
    static var titles: String { L("video.sheet.titles", en: "Titles (track name, rig, end card)", ja: "タイトル（曲名・機材・エンドカード）") }
    static var make: String { L("video.sheet.make", en: "Make video", ja: "作成") }
    static func estimate(_ time: String, _ size: String) -> String { L("video.sheet.est", en: "About {t} to make · about {s}", ja: "作成に約 {t}・約 {s}", ["t": time, "s": size]) }
    static var estimateShort: String { L("video.sheet.estShort", en: "Runs in the background; pauses for Live mode and playing decks, resumes after a quit.",
                                         ja: "バックグラウンドで動作。ライブモードやデッキ再生中は一時停止、終了後も再開します。") }
    static var estimateWhy: String { L("video.sheet.estWhy", en: "Rendering is offline: every frame gets motion blur, haze and depth of field, so it takes longer than the song. It pauses while Live mode is on or a deck plays, and picks up where it left off after a quit.",
                                       ja: "オフライン描画です。各コマにモーションブラー・ヘイズ・被写界深度をかけるため曲より長くかかります。ライブモード中やデッキ再生中は一時停止し、終了しても続きから再開します。") }
    static func styleName(_ s: SVPStyle) -> String {
        switch s {
        case .showcase: L("video.style.showcase", en: "Showcase", ja: "ショーケース")
        case .minimal: L("video.style.minimal", en: "Minimal", ja: "ミニマル")
        }
    }
    static func styleDesc(_ s: SVPStyle) -> String {
        switch s {
        case .showcase: L("video.style.showcase.d", en: "The whole rig, framed from the front: trucks, cranes and slow push-ins, cut on the phrase.",
                          ja: "機材全体を正面から。横移動・クレーン・ゆっくりした寄りを、フレーズの頭でカット。")
        case .minimal: L("video.style.minimal.d", en: "Mostly locked-off wide frames: fewer, longer shots joined by dissolves.",
                         ja: "固定のワイドが中心。少なく長いショットをディゾルブでつなぎます。")
        }
    }
    static func lengthName(_ l: SVPLength) -> String {
        switch l {
        case .full: L("video.len.full", en: "Full track", ja: "曲全体")
        case .s60: L("video.len.60", en: "60 s highlight", ja: "60 秒ハイライト")
        case .s30: L("video.len.30", en: "30 s highlight", ja: "30 秒ハイライト")
        }
    }
    static func qualityName(_ q: SVPQuality) -> String { q.label }
    static func qualityDesc(_ q: SVPQuality) -> String {
        let mb = Int(SVPEstimate.mbPerMinute(q).rounded())
        switch q {
        case .p1080_120: return L("video.q.1080_120", en: "Smoothest motion, takes twice as long · {m} MB/min", ja: "最も滑らか・描画は 2 倍の時間・{m} MB/分", ["m": mb])
        case .p1080_60: return L("video.q.1080_60", en: "Smooth, quickest to make · {m} MB/min", ja: "滑らか・最も速い・{m} MB/分", ["m": mb])
        case .p2160_60: return L("video.q.4k", en: "Sharpest, slow to render · {m} MB/min", ja: "最も精細・描画に時間・{m} MB/分", ["m": mb])
        }
    }

    /// Overlay text in the current language, for the job to keep.
    static func overlayStrings() -> SVPOverlayStrings {
        var s = SVPOverlayStrings()
        s.titleSub = L("video.ov.titleSub", en: "{artist} · Light show · {venue}", ja: "{artist}・ライトショー・{venue}")
        s.rigSub = L("video.ov.rigSub", en: "{venue} rig", ja: "{venue} の照明")
        s.autoTitle = L("video.ov.auto", en: "Auto-generated by Summit", ja: "Summit が自動生成")
        s.autoSub = L("video.ov.autoSub", en: "Cut to the music · {bpm} BPM · {n} shots", ja: "音楽に合わせた編集・{bpm} BPM・{n} ショット")
        s.endTitle = "Summit Lighting"
        if Localizer.shared.lang == .ja {
            s.kinds = ["wedge": L("light.kind.wedge", en: "{n} wedges", ja: "ウェッジ {n}"), "bar": L("light.kind.bar", en: "{n} bars", ja: "バー {n}"),
                       "par": L("light.kind.par", en: "{n} pars", ja: "パー {n}"), "mover": L("light.kind.mover", en: "{n} moving heads", ja: "ムービング {n}")]
        }
        return s
    }

    static func duration(_ s: Double) -> String {
        let t = Int(s.rounded())
        return t >= 3600 ? String(format: "%d:%02d:%02d", t / 3600, t / 60 % 60, t % 60) : String(format: "%d:%02d", t / 60, t % 60)
    }
    /// "3 h 10 min", "12 min", "40 s".
    static func span(_ s: Double) -> String {
        if s >= 3600 { return L("video.span.h", en: "{h} h {m} min", ja: "{h} 時間 {m} 分", ["h": Int(s) / 3600, "m": Int(s) / 60 % 60]) }
        if s >= 90 { return L("video.span.m", en: "{m} min", ja: "{m} 分", ["m": Int((s / 60).rounded())]) }
        return L("video.span.s", en: "{s} s", ja: "{s} 秒", ["s": max(1, Int(s.rounded()))])
    }
    static func bytes(_ b: Int64) -> String { ByteCountFormatter.string(fromByteCount: b, countStyle: .file) }
}
