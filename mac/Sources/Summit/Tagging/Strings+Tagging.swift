import Foundation
import SummitKit
import SummitUI

/// Strings the web never had (the Tagging screen gathers what used to be four Tools parts). Existing i18n.js keys
/// (`tgs.*`, `rbl.*`, `rh.*`, `ld.*`, `rbt.*`) are used through `L("key")` directly.
@MainActor
enum TG {
    // sections
    /// The tab lists played tracks with no My Tag; its badge is how many (QA P1-4: "My Tags 1,870" read as "1,870 tags").
    static var secMyTags: String { L("tagging.sec.untagged", en: "Untagged", ja: "タグなし") }
    static var secLoudness: String { L("part.loud") }
    static var secHealth: String { L("tagging.sec.health", en: "Library health", ja: "ライブラリの状態") }
    static var secLock: String { L("tagging.sec.lock", en: "Lock & backups", ja: "ロックとバックアップ") }
    static func secTip(_ s: TaggingSection) -> String {
        switch s {
        case .mytags: return L("tagging.tip.untagged", en: "Tracks you've played in rekordbox that have no My Tag yet (the number), and how many are tagged. Read only: you tag them in rekordbox",
                               ja: "rekordbox で再生したのにマイタグがまだ無い曲 (数字) と、タグ付け済みの割合。読み取りのみ: タグ付けは rekordbox で")
        case .loudness: return L("part.loud.sub")
        case .health: return L("part.rbh.sub")
        case .lock: return L("tagging.tip.lock", en: "The switch that decides whether Summit may change rekordbox, and the backups taken before each change",
                             ja: "Summit が rekordbox を変更できるかを決めるスイッチと、変更前のバックアップ")
        }
    }

    // lock
    static var unlockOnce: String { L("tagging.unlockOnce", en: "Unlock for one change", ja: "1 回だけ解除") }
    static var onceState: String { L("tagging.onceState", en: "Unlocked for the next change only", ja: "次の変更 1 回だけ解除中") }
    static var needUnlock: String { L("tagging.needUnlock", en: "Unlock above (one change is enough) to fix.", ja: "修正するには上でロックを解除してください (1 回だけで十分)。") }
    /// The status chip at the top right: whether rekordbox is open, and whether Summit may write to it.
    static func statusChip(running: Bool, locked: Bool, once: Bool, short: Bool = false) -> String {
        let w = locked ? L("tagging.chip.locked", en: "writes locked", ja: "書き込みロック中")
            : once ? L("tagging.chip.once", en: "one write allowed", ja: "書き込み 1 回だけ可")
            : L("tagging.chip.unlocked", en: "writes unlocked", ja: "書き込み可")
        let r = running ? L("tagging.chip.open", en: "rekordbox is open", ja: "rekordbox 起動中")
            : L("tagging.chip.closed", en: "rekordbox is closed", ja: "rekordbox 未起動")
        return short ? w : "\(r) · \(w)"
    }
    static func statusChipTip(running: Bool, locked: Bool, once: Bool) -> String {
        var parts: [String] = []
        if locked {
            parts.append(L("tagging.chipTip.locked", en: "Locked: Summit only reads rekordbox's library and can't change it. Reading My Tags, loudness and health still works.",
                           ja: "ロック中: Summit は rekordbox のライブラリを読むだけで、変更できません。マイタグ・ラウドネス・状態の確認はそのまま使えます。"))
        } else if once {
            parts.append(L("tagging.chipTip.once", en: "Unlocked for one change: Summit may make the next change (after a backup), then locks again by itself.",
                           ja: "1 回だけ解除中: Summit は次の変更を 1 回だけ (バックアップ後に) 行い、その後自動でロックに戻ります。"))
        } else {
            parts.append(L("tagging.chipTip.unlocked", en: "Unlocked: Summit may change rekordbox's library (fixes, restores). It backs up before every change.",
                           ja: "解除中: Summit は rekordbox のライブラリを変更できます (修正・復元)。変更の前に毎回バックアップします。"))
        }
        if running {
            parts.append(L("tagging.chipTip.open", en: "rekordbox is open, so changes wait until you quit it (it would overwrite them when it closes).",
                           ja: "rekordbox が起動中のため、変更は終了するまで待ちます (終了時に上書きされるため)。"))
        }
        parts.append(L("tagging.chipTip.go", en: "Click to open Lock & backups.", ja: "クリックでロックとバックアップを開きます。"))
        return parts.joined(separator: "\n")
    }
    static var unlockOnceTip: String {
        L("tagging.unlockOnceTip", en: "Lets Summit make exactly one change (it backs up first), then locks again by itself",
          ja: "Summit が変更を 1 回だけ行えるようにします (先にバックアップ)。その後は自動でロックに戻ります")
    }
    static var unlockTip: String { L("tagging.unlockTip", en: "Stays unlocked until you lock it again", ja: "再びロックするまで解除したままにします") }
    static var lockTip: String { L("tagging.lockTip", en: "Nothing in Summit can change rekordbox while locked", ja: "ロック中は Summit から rekordbox を変更できません") }
    static var rbOpen: String { L("tagging.rbOpen", en: "rekordbox is open. Quit it before Summit changes its library (it would overwrite the change when it closes).",
                                  ja: "rekordbox が起動中です。Summit がライブラリを変更する前に終了してください (終了時に変更が上書きされるため)。") }
    static var quitToFix: String { L("tagging.quitToFix", en: "Quit rekordbox to fix.", ja: "修正するには rekordbox を終了してください。") }
    static var blockedEmpty: String { L("tagging.blockedEmpty", en: "Nothing was blocked. When Summit tries to change rekordbox while it's locked, the attempt is listed here instead of happening.",
                                        ja: "阻止された操作はありません。ロック中に Summit が rekordbox を変更しようとすると、実行されずにここに記録されます。") }
    static var backupsEmpty: String {
        L("tagging.backupsEmpty", en: "No backups yet. Summit backs up rekordbox's whole library before every change it makes (the last 10 are kept), and you can put any of them back here.",
          ja: "まだバックアップはありません。Summit は rekordbox を変更する前に毎回ライブラリ全体をバックアップし (最新 10 件を保持)、ここから戻せます。")
    }
    static var backupsHint: String {
        L("tagging.backupsHint", en: "Each backup is rekordbox's whole library just before a change. Restoring backs up the current state first, so a restore can be undone the same way.",
          ja: "各バックアップは変更直前の rekordbox ライブラリ全体です。復元の前に現在の状態もバックアップするため、復元も同じ方法で元に戻せます。")
    }
    static var restoreNeeds: String { L("tagging.restoreNeeds", en: "Unlock and quit rekordbox to restore.", ja: "復元するにはロックを解除し rekordbox を終了してください。") }
    static var quitToRestore: String { L("tagging.quitToRestore", en: "Quit rekordbox to restore.", ja: "復元するには rekordbox を終了してください。") }
    static var newest: String { L("tagging.newest", en: "newest", ja: "最新") }
    static var justMade: String { L("tagging.justMade", en: "taken before the last change", ja: "直前の変更の前に取得") }
    static var seeBackups: String { L("tagging.seeBackups", en: "Backups", ja: "バックアップ") }
    static func backupCounts(_ c: [String: Int]) -> String {
        let order: [(String, String, String)] = [("relocated", "relocated", "場所を更新"), ("merged", "merged", "統合"),
                                                 ("duplicates_collected", "duplicates collected", "重複を収集"),
                                                 ("playlist_entries_moved", "playlist entries moved", "プレイリスト項目を移動")]
        return order.compactMap { k, en, ja in c[k].flatMap { $0 > 0 ? "\($0) " + L("tagging.bc.\(k)", en: en, ja: ja) : nil } }
            .joined(separator: " · ")
    }
    static func stampLabel(_ stamp: String) -> String {
        let f = DateFormatter(); f.dateFormat = "yyyyMMdd-HHmmss"; f.locale = Locale(identifier: "en_US_POSIX")
        guard let d = f.date(from: stamp) else { return stamp }
        return d.formatted(date: .abbreviated, time: .shortened)
    }
    static var blockedWhy: String {
        L("tagging.blockedWhy", en: "These changes were asked for while rekordbox was locked, so nothing was written.",
          ja: "これらはロック中に要求されたため、何も書き込まれていません。")
    }

    // health
    static var healthHeader: String { L("part.rbh") }
    static var checking: String { L("tagging.checking", en: "Checking rekordbox…", ja: "rekordbox をチェック中…") }
    /// What Fix will do, in plain words, only naming the parts that apply.
    static func fixPlan(_ r: Int, _ m: Int, _ c: Int) -> String {
        var parts: [String] = []
        if r > 0 { parts.append(L("tagging.fp.r", en: "{n} entries are pointed at the files they moved to", ja: "{n} 件を移動先のファイルに向け直します", ["n": r])) }
        if m > 0 { parts.append(L("tagging.fp.m", en: "{n} are joined with the other entry for the same file", ja: "{n} 件を同じファイルのもう一方の項目と統合します", ["n": m])) }
        if c > 0 { parts.append(L("tagging.fp.c", en: "{n} duplicate entries go into the playlist “Duplicates – remove” (their playlists move to the entry that stays)", ja: "重複 {n} 件をプレイリスト「Duplicates – remove」に入れます (プレイリストは残す項目に移ります)", ["n": c])) }
        let what = parts.isEmpty ? L("rh.nothing") : L("tagging.fp.what", en: "What happens: ", ja: "内容: ") + parts.joined(separator: L("tagging.fp.sep", en: "; ", ja: "、")) + L("tagging.fp.end", en: ".", ja: "。")
        return what + " " + L("tagging.fp.safe", en: "Cues, playlists and play counts stay. Nothing is deleted, rating and colour are never touched, and rekordbox's whole library is backed up first (restore it from Lock & backups).",
                              ja: "キュー・プレイリスト・再生回数はそのまま。何も削除せず、レーティングとカラーには触れません。先に rekordbox ライブラリ全体をバックアップします (ロックとバックアップから復元できます)。")
    }
    static var fixTitle: String { L("tagging.fixTitle", en: "Fix rekordbox's library?", ja: "rekordbox ライブラリを修正しますか？") }
    static var fixGo: String { L("tagging.fixGo", en: "Back up and fix", ja: "バックアップして修正") }
    static var fixTick: String { L("tagging.fixTick", en: "Include in the fix", ja: "修正に含める") }
    static var allGood: String { L("tagging.allGood", en: "rekordbox finds every file, and no file has two entries.", ja: "rekordbox はすべてのファイルを見つけられ、重複もありません。") }
    static var candidates: String { L("tagging.candidates", en: "Possible files (closest first)", ja: "候補のファイル (近い順)") }
    static var keepWhy: String {
        L("tagging.keepWhy", en: "Kept: the entry with the most cues, then playlists, then plays (one already queued for removal is never kept).",
          ja: "残す項目: キューが最も多いもの、次にプレイリスト、再生回数の順 (削除待ちの項目は残しません)。")
    }
    static var lostWhy: String {
        L("tagging.lostWhy", en: "Summit looked for a file with the same name (also without track numbers and “Artist - ”) and a length within 3 s, in the Music library, and found none. Relocate it in rekordbox by hand, or ignore it.",
          ja: "Music ライブラリで同じ名前 (トラック番号や「アーティスト - 」を除いた名前も) で長さが 3 秒以内のファイルを探しましたが、見つかりませんでした。rekordbox で手動で再設定するか、無視してください。")
    }
    static var absentPlay: String { L("tagging.absentPlay", en: "Click to play", ja: "クリックで再生") }
    static var noneMissing: String { L("tagging.noneMissing", en: "None: rekordbox finds every file.", ja: "なし: rekordbox はすべてのファイルを見つけられます。") }
    static var noneDups: String { L("tagging.noneDups", en: "None: every file has one entry.", ja: "なし: どのファイルも 1 件だけです。") }
    static var noneAbsent: String { L("tagging.noneAbsent", en: "None: rekordbox has every Summit track.", ja: "なし: Summit の全曲が rekordbox にあります。") }

    static var absentTitle: String { L("tagging.absentTitle", en: "Summit tracks not in rekordbox", ja: "rekordbox に無い Summit の曲") }
    static var absentHint: String {
        L("tagging.absentHint", en: "rekordbox has no entry with these files' paths. Import them in rekordbox (drag the files into its Collection) if you want to DJ or tag them there.",
          ja: "rekordbox にこのパスの項目がありません。rekordbox で使う・タグ付けするなら、ファイルをコレクションにドラッグして読み込んでください。")
    }
    static var tickAll: String { L("tagging.tickAll", en: "Include all", ja: "すべて含める") }
    static var whyShort: String { L("tagging.whyShort", en: "Why?", ja: "理由") }
    static var whyTip: String { L("tagging.whyTip", en: "Show how Summit matched this entry", ja: "この項目をどう照合したかを表示") }
    static var pickWhy: String {
        L("tagging.pickWhy", en: "Matched by file name (also without track numbers and “Artist - ”) with a length within 3 s of rekordbox's. The closest length wins, then the same folder, then the shorter path; paths with “[do not use]” come last.",
          ja: "ファイル名 (トラック番号や「アーティスト - 」を除いた名前も) と、rekordbox の長さとの差 3 秒以内で照合。長さが最も近いもの、次に同じフォルダ、短いパスの順。「[do not use]」を含むパスは最後。")
    }

    // my tags
    /// "Files" / "Streaming" (the web built these keys dynamically, so they aren't in the generated table).
    static func src(_ key: String) -> String {
        key == "local" ? L("tgs.src.local", en: "Files", ja: "ファイル") : L("tgs.src.streaming", en: "Streaming", ja: "ストリーミング")
    }
    static var openInRekordbox: String { L("tagging.revealTip", en: "Show the file in Finder", ja: "Finder でファイルを表示") }
    static var showFinder: String { L("tagging.showFinder", en: "Show in Finder", ja: "Finder で表示") }
    static var copyTitle: String { L("tagging.copyTitle", en: "Copy title · artist", ja: "タイトル · アーティストをコピー") }
    static var newPlaylist: String { L("tagging.newPl", en: "New playlist…", ja: "新しいプレイリスト…") }
    static var save: String { L("tagging.save", en: "Save", ja: "保存") }
    static var notPlayable: String { L("tagging.notPlayable", en: "Not in Summit's library, so it can't be played here", ja: "Summit のライブラリに無いため、ここでは再生できません") }

    // loudness
    static var loudDone: String { L("tagging.loudDone", en: "Measured. Lists and the median are up to date.", ja: "測定しました。リストと中央値は最新です。") }
    static var loudFailed: String { L("tagging.loudFailed", en: "Measuring stopped with an error (see the log below).", ja: "エラーで測定が止まりました (下のログを参照)。") }
    static func loudStopped(_ n: Int) -> String { L("tagging.loudStopped", en: "Stopped. {n} still to measure; Measure picks up where it stopped.", ja: "停止しました。残り {n} 曲。測定は続きから再開します。", ["n": n]) }
    static var loudEmpty: String {
        L("tagging.loudEmpty", en: "Nothing measured yet. Measure reads every file once with ffmpeg (about a second per track) and never changes it.",
          ja: "まだ測定していません。測定は ffmpeg で各ファイルを一度読み (1 曲約 1 秒)、ファイルは変更しません。")
    }
    static var allMeasured: String { L("tagging.allMeasured", en: "Every track is measured", ja: "全曲測定済み") }
    static var measuring: String { L("tagging.measuring", en: "Measuring", ja: "測定中") }
    static var stopTip: String { L("tagging.stopTip", en: "Stop measuring; what's measured is kept, and Measure continues later", ja: "測定を止めます。測定済みの分は残り、後で続きから測定します") }
    static var whyTitle: String { L("tagging.whyTitle", en: "Why this trim", ja: "このトリムの理由") }
    static var whyPick: String { L("tagging.whyPick", en: "Click a track to see how its trim is worked out.", ja: "曲をクリックすると、トリムの求め方を表示します。") }
    static func whyMath(_ m: String, _ l: String, _ t: String) -> String {
        L("tagging.whyMath", en: "Library median {m} LUFS − this track {l} LUFS = trim {t} dB", ja: "ライブラリの中央値 {m} LUFS − この曲 {l} LUFS = トリム {t} dB", ["m": m, "l": l, "t": t])
    }
    static var whyNoClip: String { L("tagging.whyNoClip", en: "Turning it by this much stays under 0 dBTP.", ja: "この量なら 0 dBTP を超えません。") }
    static var whyDown: String { L("tagging.whyDown", en: "Louder than your library's typical level: turn the trim down.", ja: "ライブラリの標準より大きいため、トリムを下げます。") }
    static var lufsAxis: String { L("tagging.lufsAxis", en: "LUFS (louder →)", ja: "LUFS (右ほど大きい)") }
    static func histBar(_ b: Int, _ n: Int) -> String { "\(b)…\(b + 1) LUFS: \(n)" }
    static var median: String { L("tagging.medianShort", en: "median", ja: "中央値") }
    static var log: String { L("tagging.log", en: "Log", ja: "ログ") }

    // errors
    /// 423 (rekordbox open) → the plain sentence the web used; others unchanged.
    static func mapWriteError(_ e: Error) -> String {
        if case .http(let status, _)? = e as? SummitError, status == 423 { return rbOpen }
        return e.summitMessage
    }

    // shared
    static func readAt(_ at: Double) -> String {
        L("tgs.when", ["t": Date(timeIntervalSince1970: at).formatted(date: .omitted, time: .shortened)])
    }
    static func checkedAt(_ at: Double) -> String {
        L("rh.checked", ["t": Date(timeIntervalSince1970: at).formatted(date: .omitted, time: .shortened)])
    }
    static var checkAgain: String { L("rh.check") }
}

extension Int {
    /// "1,234"
    var grouped: String { formatted(.number) }
}

/// "34.2%" / "—"
func pctText(_ n: Int, _ of: Int) -> String { of > 0 ? String(format: "%.1f%%", 100 * Double(n) / Double(of)) : "—" }
func frac(_ n: Int, _ of: Int) -> Double { of > 0 ? min(1, Double(n) / Double(of)) : 0 }
/// "+4.2" / "−3.0"
func signedDb(_ v: Double) -> String { (v > 0 ? "+" : v < 0 ? "−" : "±") + String(format: "%.1f", abs(v)) }
