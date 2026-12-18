import Foundation
import SummitUI

/// Recording & Reliability strings (EN/JA). Keys are `rec.*`.
@MainActor
enum RecS {
    private static func t(_ k: String, _ en: String, _ ja: String, _ v: [String: CustomStringConvertible] = [:]) -> String {
        L("rec." + k, en: en, ja: ja, v)
    }

    // record button
    static var record: String { t("record", "Rec", "録音") }
    static var recordHelp: String { t("recordHelp", "Record the mix (the master output) to a file in Music › Summit Recordings, with an automatic tracklist. Click again to stop.", "ミックス（マスター出力）を「ミュージック › Summit Recordings」に録音し、トラックリストを自動作成します。もう一度クリックで停止。") }
    static func recordingHelp(_ path: String) -> String { t("recordingHelp", "Recording to {p}. Click to stop and save.", "{p} に録音中。クリックで停止して保存。", ["p": path]) }
    static var stopping: String { t("stopping", "Saving…", "保存中…") }
    static func started(_ name: String) -> String { t("started", "Recording “{n}”", "「{n}」を録音中", ["n": name]) }
    static func saved(_ name: String, _ n: Int, _ dur: String) -> String { t("saved", "Saved “{n}” · {d} · {c} tracks", "「{n}」を保存 · {d} · {c} 曲", ["n": name, "d": dur, "c": n]) }
    static func failed(_ e: String) -> String { t("failed", "Recording didn't start: {e}", "録音を開始できません：{e}", ["e": e]) }
    static func writeError(_ e: String) -> String { t("writeError", "Recording problem: {e}. The file so far is kept.", "録音の問題：{e}。ここまでのファイルは残ります。", ["e": e]) }
    static var clipping: String { t("clipping", "The recording is clipping: turn the master down", "録音がクリップしています。マスターを下げてください") }
    static var show: String { t("show", "Show", "表示") }
    static var recordings: String { t("recordings", "Recordings", "録音") }
    static var recordingsHelp: String { t("recordingsHelp", "Your recorded sets: tracklists, play back, show in Finder, export", "録音したセット：トラックリスト、再生、Finderで表示、書き出し") }

    // recordings list
    static var emptyTitle: String { t("emptyTitle", "No recordings yet", "まだ録音はありません") }
    static var emptyMessage: String { t("emptyMessage", "Press Rec (top right of Perform) while you mix. Summit saves the master output and writes down which track was playing when, from the faders and crossfader.", "ミックス中に「録音」（パフォーム右上）を押してください。マスター出力を保存し、フェーダーとクロスフェーダーから、いつどの曲が流れていたかを記録します。") }
    static var revealFolder: String { t("revealFolder", "Open folder", "フォルダーを開く") }
    static var reveal: String { t("reveal", "Show in Finder", "Finderで表示") }
    static var play: String { t("play", "Play", "再生") }
    static var pause: String { t("pause", "Pause", "一時停止") }
    static var export: String { t("export", "Export tracklist", "トラックリストを書き出す") }
    static var exportText: String { t("exportText", "Text (.txt)", "テキスト (.txt)") }
    static var exportCue: String { t("exportCue", "CUE sheet (.cue)", "CUEシート (.cue)") }
    static var exportJSON: String { t("exportJSON", "JSON", "JSON") }
    static var copyText: String { t("copyText", "Copy tracklist", "トラックリストをコピー") }
    static var copied: String { t("copied", "Tracklist copied", "トラックリストをコピーしました") }
    static var noTracks: String { t("noTracks", "No track was heard for 10 seconds or more.", "10秒以上聞こえた曲はありません。") }
    static var recovered: String { t("recovered", "recovered after a crash", "クラッシュ後に復元") }
    static var tracklistWhy: String { t("tracklistWhy", "A track is listed once it was heard (playing, channel fader up, crossfader on its side, master up) for 10 s in all. Its time is when it was first heard; a pause of under a minute doesn't split it.", "曲は合計10秒以上聞こえた（再生中・チャンネルフェーダーが上がり・クロスフェーダーがその側・マスターが上がっている）ときに記載されます。時刻は最初に聞こえた時点で、1分未満の中断では分かれません。") }
    static var seekHelp: String { t("seekHelp", "Click to jump", "クリックで移動") }
    static var tracksCount: String { t("tracksCount", "{n} tracks", "{n} 曲") }

    // settings in the popover
    static var format: String { t("format", "Format", "形式") }
    static var source: String { t("source", "Record", "録音元") }
    static var sourceMaster: String { t("sourceMaster", "Summit's master", "Summitのマスター") }
    static func sourceInput(_ d: String, _ a: Int) -> String { t("sourceInput", "{d} in {a}–{b}", "{d} 入力 {a}–{b}", ["d": d, "a": a + 1, "b": a + 2]) }
    static var sourceHelp: String { t("sourceHelp", "Summit's master = the mix Summit makes. With an external mixer (XDJ-AZ), record the mixer's own master/record channels instead.", "Summitのマスター＝Summitが作るミックス。外部ミキサー（XDJ-AZ）使用時は、ミキサー自身のマスター／録音チャンネルを録音します。") }
    static var cueToo: String { t("cueToo", "Also record the headphone cue", "ヘッドホンのキューも録音") }
    static var folderLabel: String { t("folder", "Folder", "フォルダー") }

    // live mode
    static var live: String { t("live", "LIVE", "LIVE") }
    static var liveMode: String { t("liveMode", "Live mode", "ライブモード") }
    static var liveHelp: String { t("liveHelp", "Live mode: pauses library scanning, background analysis and batch stem separation, keeps the Mac awake, and watches the audio device. Turn on before a gig.", "ライブモード：ライブラリのスキャン、バックグラウンド解析、ステムの一括分離を一時停止し、Macをスリープさせず、オーディオデバイスを監視します。本番前にオンに。") }
    static var liveOn: String { t("liveOn", "Live mode on: background work paused, sleep off", "ライブモード オン：バックグラウンド処理を停止、スリープ無効") }
    static var liveOff: String { t("liveOff", "Live mode off: background work resumed", "ライブモード オフ：バックグラウンド処理を再開") }
    static var livePaused: String { t("livePaused", "Paused while live", "ライブ中は停止") }
    static var liveWhy: String { t("liveWhy", "What Live mode does", "ライブモードの内容") }
    static var liveItems: [String] {
        [t("li1", "Library folder watching and scans: paused", "ライブラリフォルダーの監視とスキャン：停止"),
         t("li2", "Background analysis (BPM, key, waveforms): paused", "バックグラウンド解析（BPM・キー・波形）：停止"),
         t("li3b", "Batch stem separation: paused (stems a deck asks for still run)", "ステム分離の一括処理：停止（デッキが要求する分は実行）"),
         t("li4", "Display and system sleep: prevented", "ディスプレイとシステムのスリープ：防止"),
         t("li5", "App Nap and timer coalescing: off (latency-critical)", "App Nap とタイマー統合：オフ（低遅延優先）"),
         t("li6", "Audio runs on its own real-time thread, lights on their own thread: a frozen window doesn't stop either", "音声は専用のリアルタイムスレッド、照明も専用スレッド：画面が固まっても止まりません")]
    }

    // health
    static var health: String { t("health", "Audio health", "オーディオの状態") }
    static func dropouts(_ n: Int) -> String { t("dropouts", "{n} dropouts", "途切れ {n} 回", ["n": n]) }
    static var dropoutsLabel: String { t("dropoutsLabel", "Dropouts", "途切れ") }
    static var noDropouts: String { t("noDropouts", "No dropouts", "途切れなし") }
    static func deviceLost(_ why: String) -> String { t("deviceLost", "Audio device lost ({w}). Reconnecting; the decks keep their place.", "オーディオデバイスが失われました（{w}）。再接続中。デッキの位置は保たれます。", ["w": why]) }
    static func deviceBack(_ dev: String, _ ms: Int) -> String { t("deviceBack", "Audio back on {d} after {ms} ms. Decks kept their place.", "{ms} ms で {d} に復帰しました。デッキの位置はそのままです。", ["d": dev, "ms": ms]) }
    static var resetCounters: String { t("resetCounters", "Reset", "リセット") }
    static var lastRecovery: String { t("lastRecovery", "Last recovery", "直近の復帰") }
    static var overruns: String { t("overruns", "Slow buffers", "処理遅れ") }
    static var safetyTest: String { t("safetyTest", "Test: freeze the window for 5 s", "テスト：画面を5秒止める") }
    static var safetyTestHelp: String { t("safetyTestHelp", "Freezes this window for 5 seconds (as a hung UI would) and measures whether audio and lights kept going.", "このウィンドウを5秒間止め（UIのフリーズを再現）、音声と照明が止まらなかったか測定します。") }
    static var deviceTest: String { t("deviceTest", "Test: drop the audio device", "テスト：オーディオデバイスを外す") }
    static var deviceTestHelp: String { t("deviceTestHelp", "Simulates the sound card going away and measures how fast audio comes back.", "サウンドカードが外れた状態を再現し、復帰までの時間を測定します。") }

    // crash recovery
    static var restored: String { t("restored", "Summit quit unexpectedly. Decks, cues and lights are back where they were.", "Summitが予期せず終了しました。デッキ・キュー・照明を元の状態に戻しました。") }
    static var resume: String { t("resume", "Resume playing", "再生を再開") }
    static func repaired(_ n: Int) -> String { t("repaired", "{n} interrupted recording(s) finished and saved", "中断された録音 {n} 件を保存しました", ["n": n]) }
}
