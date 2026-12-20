import PerformEngine
import SummitUI

/// Perform's strings (English / Japanese). Perform never had Japanese in the web UI; these use the usual DJ terms
/// (キュー, ホットキュー, クロスフェーダー, キーロック, シンク …). Keys are `perform.*`.
@MainActor
enum PerfS {
    private static func t(_ k: String, _ en: String, _ ja: String, _ v: [String: CustomStringConvertible] = [:]) -> String {
        L("perform." + k, en: en, ja: ja, v)
    }
    static func deck(_ d: Int) -> String { performDeckLetter(d) }

    // MARK: header / engine
    static var pageHint: String { t("hint2", "Drag tracks onto a deck or a playlist", "曲をデッキかプレイリストにドラッグ") }
    static var pageHintHelp: String { t("hint", "Drag tracks from the list onto a deck to load them, onto a playlist on the left to add them, or onto “New playlist” to start one. Hover over anything to see what it does.", "リストの曲をデッキにドラッグして読み込み、左のプレイリストにドラッグして追加、「新規プレイリスト」にドラッグして作成。どこでもカーソルを合わせると説明が出ます。") }
    static var stopAudio: String { t("stopAudio", "Stop audio", "オーディオ停止") }
    static var startAudio: String { t("startAudio", "Start audio", "オーディオ開始") }
    static var stopAudioHelp: String { t("stopAudioHelp", "Stop audio: lets go of the sound card and empties both decks (Undo brings them back)", "オーディオを停止：サウンドカードを解放し、両デッキを空にします（取り消しで元に戻せます）") }
    static var startAudioHelp: String { t("startAudioHelp", "Start the audio engine on the system output (headphones)", "システム出力（ヘッドホン）でオーディオエンジンを開始") }
    static var audioStopped: String { t("audioStopped", "Audio stopped; both decks emptied", "オーディオを停止し、両デッキを空にしました") }
    static var audioOffStatus: String { t("audioOffStatus", "Audio off: press Start audio", "オーディオ停止中：「オーディオ開始」を押してください") }
    static var audioOffHint: String { t("audioOffHint", "Audio is off: press Start audio first", "オーディオが停止中です。先に「オーディオ開始」を押してください") }
    static var audioOffLane: String { t("audioOffLane", "Audio is off. Press Start audio (top right).", "オーディオが停止中です。右上の「オーディオ開始」を押してください。") }
    static var noSoundCard: String { t("noSoundCard", "No sound card (silent)", "サウンドカードなし（無音）") }
    static var loadShort: String { t("loadShort", "load", "負荷") }
    static func outputHelp(_ dev: String, _ rate: Int, _ buf: Int?, _ load: Float, _ max: Float) -> String {
        t("outputHelp2", "Output: {dev} · {rate} kHz · buffer {buf} frames · audio thread busy {load}% (worst lately {max}%). Follows the system output: plug in headphones or connect AirPods and it switches.",
          "出力：{dev}・{rate} kHz・バッファ {buf} フレーム・オーディオスレッド負荷 {load}%（最近の最大 {max}%）。システムの出力に追従します（ヘッドホンやAirPodsに自動で切り替え）。",
          ["dev": dev, "rate": rate > 0 ? String(format: "%.1f", Double(rate) / 1000) : "—", "buf": buf.map(String.init) ?? "—",
           "load": Int((load * 100).rounded()), "max": Int((max * 100).rounded())])
    }
    /// The engine reports a missing device as nil, "" or the literal "null" (null output): all mean no sound output.
    static func deviceName(_ d: String?) -> String? {
        guard let d = d?.trimmingCharacters(in: .whitespaces), !d.isEmpty, d.lowercased() != "null" else { return nil }
        return d
    }
    static var noSoundOutput: String { t("noSoundOutput", "No sound output", "音声出力なし") }
    static func engineFailed(_ e: String) -> String { t("engineFailed", "The audio engine didn't start: {e}. Check System Settings › Sound, then press Start audio.", "オーディオエンジンを開始できませんでした：{e}。システム設定 › サウンドを確認して「オーディオ開始」を押してください。", ["e": e]) }
    static func noOutput(_ e: String) -> String { t("noOutput", "No sound card: {e}. Decks play silently. Check System Settings › Sound, then Stop audio and Start audio.", "サウンドカードがありません：{e}。デッキは無音で再生されます。システム設定 › サウンドを確認し、オーディオを停止→開始してください。", ["e": e]) }
    static var dismiss: String { t("dismiss", "Dismiss", "閉じる") }
    static var noController: String { t("noController", "No controller", "コントローラーなし") }
    static var controllerButtonHelp: String { t("controllerButtonHelp", "Show or hide the controller panel (Hercules DJControl MIX: connection, pairing, what each button did)", "コントローラーパネルの表示／非表示（Hercules DJControl MIX：接続・ペアリング・各ボタンの動作履歴）") }
    static var showPlaylists: String { t("showPlaylists", "Playlists", "プレイリスト") }
    static var hidePlaylists: String { t("hidePlaylists", "Playlists", "プレイリスト") }
    static var sidebarHelp: String { t("sidebarHelp", "Show or hide the playlists", "プレイリストの表示／非表示") }

    // MARK: errors, refusals
    static func deckPlaying(_ d: Int) -> String { t("deckPlaying", "Deck {d} is playing. Pause it first, or load onto deck {o}.", "デッキ{d}は再生中です。先に一時停止するか、デッキ{o}に読み込んでください。", ["d": deck(d), "o": deck(1 - d)]) }
    static var bothPlaying: String { t("bothPlaying", "Both decks are playing. Pause one, then load onto it.", "両方のデッキが再生中です。どちらかを一時停止してから読み込んでください。") }
    static func loadFailed(_ title: String, _ d: Int, _ why: String) -> String { t("loadFailed", "Couldn't load “{t}” onto deck {d}. {why}", "「{t}」をデッキ{d}に読み込めませんでした。{why}", ["t": title, "d": deck(d), "why": why]) }
    static func fileMissing(_ p: String) -> String { t("fileMissing", "The file isn't where Summit last saw it ({p}). Reconnect the drive, or rescan the library.", "ファイルが前回の場所にありません（{p}）。ドライブを接続するか、ライブラリを再スキャンしてください。", ["p": p]) }
    static var notInLibrary: String { t("notInLibrary", "This track isn't in Summit's library any more.", "この曲はSummitのライブラリにもうありません。") }
    static var libraryLoading: String { t("libraryLoading", "Summit is still loading the library; try again in a moment.", "Summitがライブラリを読み込み中です。少し待ってから再試行してください。") }
    static func engineSays(_ e: String) -> String { t("engineSays", "The audio engine said: {e}", "オーディオエンジン：{e}", ["e": e]) }
    static var couldNotDecode: String { t("couldNotDecode", "the file couldn't be decoded", "ファイルをデコードできませんでした") }
    static var commandRefused: String { t("commandRefused", "The audio engine refused that (it may be restarting).", "オーディオエンジンが受け付けませんでした（再起動中の可能性があります）。") }
    static func cuesNotSaved(_ e: String) -> String { t("cuesNotSaved", "Cue points weren't saved: {e}", "キューポイントを保存できませんでした：{e}", ["e": e]) }
    static func midiConnectFailed(_ n: String) -> String { t("midiFail", "Couldn't open {n}: is it on and paired?", "{n} を開けませんでした。電源とペアリングを確認してください。", ["n": n]) }
    static var stillLoading: String { t("stillLoading", "Still loading…", "読み込み中…") }
    static var didntLoad: String { t("didntLoad", "This track didn't load", "この曲は読み込めませんでした") }
    static var loadFirst: String { t("loadFirst", "Load a track onto this deck first", "先にこのデッキに曲を読み込んでください") }
    static func wouldntPlay(_ e: String) -> String { t("wouldntPlay", "This file wouldn't play: {e}. Try another copy of the track.", "このファイルは再生できません：{e}。別のファイルを試してください。", ["e": e]) }

    // MARK: toasts
    static func loaded(_ title: String, _ d: Int, replaced: String) -> String { t("loaded", "Loaded “{t}” onto deck {d} (replacing “{r}”)", "「{t}」をデッキ{d}に読み込みました（「{r}」と入れ替え）", ["t": title, "d": deck(d), "r": replaced]) }
    static func ejected(_ title: String, _ d: Int) -> String { t("ejected", "Ejected “{t}” from deck {d}", "デッキ{d}から「{t}」を取り出しました", ["t": title, "d": deck(d)]) }
    static func hotcueCleared(_ n: Int) -> String { t("hotcueCleared", "Hot cue {n} cleared", "ホットキュー{n}を消去しました", ["n": n]) }
    static func createdPlaylist(_ n: Int) -> String { t("createdPlaylist", "New playlist with {n} tracks: type its name", "{n}曲の新規プレイリスト：名前を入力してください", ["n": n]) }
    static var alreadyLiked: String { t("alreadyLiked", "Already liked", "すでにお気に入りです") }
    static func likedN(_ n: Int) -> String { t("likedN", "Liked {n} tracks", "{n}曲をお気に入りにしました", ["n": n]) }

    // MARK: deck
    static var emptyDeck: String { t("emptyDeck", "Empty deck", "空のデッキ") }
    static var emptyDeckHint: String { t("emptyDeckHint", "Drag a track here or double-click one", "曲をここにドラッグ、またはダブルクリック") }
    static var untitled: String { t("untitled", "Untitled", "無題") }
    static var loading: String { t("loading", "Loading…", "読み込み中…") }
    static var dragDeckHelp: String { t("dragDeckHelp", "Drag this track onto a playlist, or onto the other deck", "この曲をプレイリストやもう一方のデッキにドラッグできます") }
    static var bpmHelp: String { t("bpmHelp", "BPM at the current tempo (green when synced)", "現在のテンポでのBPM（シンク中は緑）") }
    static func orig(_ b: String) -> String { t("orig", "orig {b}", "元 {b}", ["b": b]) }
    static var noBPM: String { t("noBPM", "no BPM", "BPMなし") }
    static var keyLabel: String { t("keyLabel", "KEY", "キー") }
    static var keyHelp: String { t("keyHelp", "Key (PerformCamelot)", "キー（PerformCamelot）") }
    static func keyShiftHelp(_ n: Int) -> String { t("keyShift", "Key lock is off: the tempo change moves the key {n} semitones", "キーロックがオフ：テンポ変更でキーが{n}半音ずれています", ["n": String(format: "%+d", n)]) }
    static var ejectHelp: String { t("ejectHelp", "Eject this track (Undo puts it back where it was)", "この曲を取り出す（取り消しで元の位置に戻せます）") }
    static var elapsedHelp: String { t("elapsedHelp", "Time played", "経過時間") }
    static var remainingHelp: String { t("remainingHelp", "Time left at the current tempo (turns red in the last 30 seconds)", "現在のテンポでの残り時間（残り30秒で赤）") }
    static var tempoReadoutHelp: String { t("tempoReadoutHelp", "Tempo change", "テンポ変化") }
    static func looping(_ b: Double) -> String { t("looping", "Looping {n} beats", "{n}拍ループ中", ["n": b == b.rounded() ? String(Int(b)) : String(b)]) }
    static var synced: String { t("synced", "Synced", "シンク中") }
    static var cueTitle: String { t("cue", "CUE", "キュー") }
    static var cueHelp: String { t("cueHelp", "Cue: stopped → sets the cue point here (or jumps back to it); hold at the cue point to preview; while playing → back to the cue point and stop. Controller: CUE", "キュー：停止中→ここにキューポイントを設定（または戻る）。キューポイントで押し続けるとプレビュー。再生中→キューポイントに戻って停止。コントローラー：CUE") }
    static var playHelp: String { t("playHelp", "Play / pause. Controller: ▶‖", "再生／一時停止。コントローラー：▶‖") }
    static var syncTitle: String { t("sync", "SYNC", "シンク") }
    // [sync] Static / Dynamic grid toggle
    static var gridStatic: String { t("gridStatic", "STATIC", "固定") }
    static var gridDynamic: String { t("gridDynamic", "DYNAMIC", "可変") }
    static var gridHelp: String { t("gridHelp", "Grid: STATIC = one tempo for the whole track; DYNAMIC = follows the track's tempo changes beat by beat. Sync, loops, beat jumps and quantize use the one shown. Click to switch; the track remembers it.", "グリッド：固定＝曲全体で一定のテンポ、可変＝曲のテンポ変化に拍ごとに追従。シンク・ループ・ビートジャンプ・クオンタイズは表示中のグリッドを使います。クリックで切替（曲ごとに記憶）。") }
    static var gridUnsureHelp: String { t("gridUnsure", "The dynamic grid is unsure here (few clear hits): sync holds the tempo and corrects gently.", "この区間は可変グリッドの確度が低い（明確な打音が少ない）ため、シンクはテンポを保ち、緩やかに補正します。") }
    // [beatlab] conf = share of the track's beats within 10 ms of the one-tempo grid
    static func gridStaticPoor(_ conf: Double, showing: Bool) -> String {
        let c = String(format: "%.2f", conf)
        return showing
            ? t("gridStaticPoor", "Static grid fits poorly (confidence {c}): this track's tempo moves, so one tempo drifts off its beats. Click for DYNAMIC, which follows them.", "固定グリッドはこの曲に合っていません（確度 {c}）：テンポが動くため、一定テンポでは拍からずれていきます。クリックで可変に切り替えると拍に追従します。", ["c": c])
            : t("gridStaticPoorOther", "Static grid fits poorly (confidence {c}): this track's tempo moves, so DYNAMIC is the better choice here.", "固定グリッドはこの曲に合っていません（確度 {c}）：テンポが動くため、ここでは可変が適しています。", ["c": c])
    }
    static var gridNoDynamic: String { t("gridNoDynamic", "This track has no dynamic grid yet: it appears once Summit has analysed the track's tempo changes", "この曲にはまだ可変グリッドがありません（テンポ変化の解析後に使えます）") }
    static var syncHelp: String { t("syncHelp2", "Sync: match this deck's tempo (and beats) to the master deck; press again to leave sync. While synced, the master's tempo fader leads. Controller: SYNC", "シンク：このデッキのテンポ（と拍）をマスターデッキに合わせます。もう一度押すと解除。シンク中はマスターのテンポフェーダーが基準です。コントローラー：SYNC") }
    static var syncNoBPM: String { t("syncNoBPM", "This track has no BPM to sync with", "この曲にはシンクに使うBPMがありません") }
    static var syncOtherEmpty: String { t("syncOtherEmpty", "Load a track on the other deck to sync to", "シンク先として、もう一方のデッキに曲を読み込んでください") }
    static var syncOtherNoBPM: String { t("syncOtherNoBPM", "The other deck's track has no BPM", "もう一方のデッキの曲にBPMがありません") }
    static var pflHelp: String { t("pflHelp", "Cue in phones: hear this deck in your headphones before the crowd does. Controller: the headphone button", "ヘッドホンでキュー：このデッキをヘッドホンでモニター。コントローラー：ヘッドホンボタン") }
    static var keylockTitle: String { t("keylock", "KEY LOCK", "キーロック") }
    static var keylockHelp: String { t("keylockHelp", "Key lock: change the tempo without changing the pitch. Controller: SHIFT + SYNC", "キーロック：音程を変えずにテンポを変更。コントローラー：SHIFT + SYNC") }
    static var rangeTitle: String { t("rangeTitle", "RANGE", "範囲") }
    static var hotCuesTitle: String { t("hotCuesTitle", "HOT CUES", "ホット キュー") }
    static var rangeHelp: String { t("rangeHelp", "Tempo fader range", "テンポフェーダーの範囲") }
    static var moreHelp: String { t("moreHelp", "Show hot cues and loops", "ホットキューとループを表示") }
    static var lessHelp: String { t("lessHelp", "Hide hot cues and loops", "ホットキューとループを隠す") }
    static var tempoTitle: String { t("tempo", "TEMPO", "テンポ") }
    static func tempoHelp(_ range: Int) -> String { t("tempoHelp", "Tempo fader (±{r}%): down = faster, like a CDJ. Drag or scroll; double-click resets. Controller: the pitch fader", "テンポフェーダー（±{r}%）：下げると速く（CDJ式）。ドラッグまたはスクロール、ダブルクリックでリセット。コントローラー：ピッチフェーダー", ["r": range]) }
    static var loopTitle: String { t("loopTitle", "LOOP", "ループ") }
    static func loopHelp(_ n: Int) -> String { t("loopHelp", "Loop {n} beats from the nearest beat (click again to leave it). Controller: pads in Loop mode", "最寄りの拍から{n}拍ループ（もう一度クリックで解除）。コントローラー：ループモードのパッド", ["n": n]) }
    static var exitTitle: String { t("exit", "EXIT", "解除") }
    static var loopExitHelp: String { t("loopExitHelp", "Leave the loop", "ループを解除") }
    static var noLoop: String { t("noLoop", "No loop is playing", "ループ中ではありません") }
    static var loopNoBPM: String { t("loopNoBPM", "Loops are counted in beats: this track has no BPM", "ループは拍単位です。この曲にはBPMがありません") }
    static func padSetHelp(_ n: Int, _ at: String) -> String { t("padSet", "Hot cue {n} at {at}: jump there and play. Shift-click or × to clear. Controller: pad {n} in Hot Cue mode", "ホットキュー{n}（{at}）：そこへジャンプして再生。Shift+クリックまたは×で消去。コントローラー：ホットキューモードのパッド{n}", ["n": n, "at": at]) }
    static func padEmptyHelp(_ n: Int) -> String { t("padEmpty", "Hot cue {n}: click to save this spot. Controller: pad {n} in Hot Cue mode", "ホットキュー{n}：クリックで現在位置を保存。コントローラー：ホットキューモードのパッド{n}", ["n": n]) }
    static func clearPad(_ n: Int) -> String { t("clearPad", "Clear hot cue {n}", "ホットキュー{n}を消去", ["n": n]) }
    static var clearPadHelp: String { t("clearPadHelp", "Clear this hot cue (Undo brings it back)", "このホットキューを消去（取り消しで戻せます）") }
    static func padA11y(_ n: Int) -> String { t("padA11y", "Hot cue {n}", "ホットキュー{n}", ["n": n]) }
    static var overviewHelp: String { t("overviewHelp", "Whole track: click to jump (on the beat while playing), drag to scrub. Coloured flags are hot cues, the yellow triangle is the cue point.", "曲全体：クリックでジャンプ（再生中は拍に合わせて）、ドラッグでスクラブ。色付きの旗はホットキュー、黄色の三角はキューポイント。") }
    static var zoomHelp: String { t("zoomHelp", "Click to jump there (on the beat while playing), drag to scrub, scroll to zoom. Controller: jog wheel", "クリックでジャンプ（再生中は拍に合わせて）、ドラッグでスクラブ、スクロールでズーム。コントローラー：ジョグホイール") }
    static var zoomIn: String { t("zoomIn", "Zoom in", "ズームイン") }
    static var zoomOut: String { t("zoomOut", "Zoom out", "ズームアウト") }
    static func dropToLoad(_ d: Int) -> String { t("dropToLoad", "DROP TO LOAD ON DECK {d}", "ドロップしてデッキ{d}に読み込み", ["d": deck(d)]) }

    // MARK: mixer
    static var hi: String { t("hi", "HI", "高") }
    static var mid: String { t("mid", "MID", "中") }
    static var low: String { t("low", "LOW", "低") }
    static var filter: String { t("filter", "FILTER", "フィルター") }
    static func eqHelp(_ b: EQBand, _ d: Int) -> String {
        switch b {
        case .high: return t("eqHi", "Deck {d} highs (hats, air): drag or scroll; double-click = flat; all the way down kills them", "デッキ{d} 高域（ハイハット・空気感）：ドラッグ／スクロール、ダブルクリックでフラット、左いっぱいでカット", ["d": deck(d)])
        case .mid: return t("eqMid", "Deck {d} mids (vocals, synths): drag or scroll; double-click = flat; all the way down kills them", "デッキ{d} 中域（ボーカル・シンセ）：ドラッグ／スクロール、ダブルクリックでフラット、左いっぱいでカット", ["d": deck(d)])
        case .low: return t("eqLow", "Deck {d} lows (kick, bass): drag or scroll; double-click = flat; all the way down kills them. Controller: LOW knob", "デッキ{d} 低域（キック・ベース）：ドラッグ／スクロール、ダブルクリックでフラット、左いっぱいでカット。コントローラー：LOWノブ", ["d": deck(d)])
        }
    }
    nonisolated static func eqDB(_ v: Double) -> String {
        if v < 0.02 { return "kill" }
        if abs(v - 0.5) < 0.01 { return "0 dB" }
        // 0 → kill, 0.5 → 0 dB, 1 → +6 dB (approximate readout).
        let db = v < 0.5 ? -24 * (0.5 - v) / 0.5 : 6 * (v - 0.5) / 0.5
        return String(format: db < 0 ? "−%.0f dB" : "+%.1f dB", abs(db))
    }
    static func filterHelp(_ d: Int) -> String { t("filterHelp", "Deck {d} filter: left = low-pass, right = high-pass, middle = off. Controller: FILTER knob", "デッキ{d} フィルター：左＝ローパス、右＝ハイパス、中央＝オフ。コントローラー：FILTERノブ", ["d": deck(d)]) }
    static var filterOff: String { t("filterOff", "off", "オフ") }
    nonisolated static func filterText(_ v: Double, off: String = "off") -> String {
        if abs(v - 0.5) < 0.02 { return off }
        return v < 0.5 ? String(format: "LP %.0f%%", (0.5 - v) * 200) : String(format: "HP %.0f%%", (v - 0.5) * 200)
    }
    static func volumeHelp(_ d: Int) -> String { t("volumeHelp", "Deck {d} volume: drag or scroll; double-click resets. Controller: deck {d} volume fader", "デッキ{d} 音量：ドラッグ／スクロール、ダブルクリックでリセット。コントローラー：デッキ{d}の音量フェーダー", ["d": deck(d)]) }
    static var masterMeterHelp: String { t("masterMeterHelp", "Master level (what the crowd would hear)", "マスターレベル（フロアに流れる音）") }
    static var cueMeterHelp: String { t("cueMeterHelp", "Cue level (what you hear in phones from cued decks)", "キューレベル（ヘッドホンでモニター中のデッキ）") }
    static var cueShort: String { t("cueShort2", "CUE", "CUE") }
    static var mixShort: String { t("mixShort", "MIX", "MIX") }
    static var crossfaderHelp: String { t("crossfaderHelp", "Crossfader: left = deck A, right = deck B, middle = both. Double-click centres it. Controller: crossfader", "クロスフェーダー：左＝デッキA、右＝デッキB、中央＝両方。ダブルクリックで中央。コントローラー：クロスフェーダー") }
    static func crossfaderText(_ v: Double) -> String {
        if abs(v - 0.5) < 0.02 { return "A + B" }
        return v < 0.5 ? String(format: "A %.0f%%", (0.5 - v) * 200) : String(format: "B %.0f%%", (v - 0.5) * 200)
    }
    static var master: String { t("master", "MASTER", "マスター") }
    static var phones: String { t("phones", "PHONES", "ヘッドホン") }
    static var cueMix: String { t("cueMix", "CUE MIX", "キューミックス") }
    static var masterHelp: String { t("masterHelp", "Master volume. Controller: MASTER", "マスター音量。コントローラー：MASTER") }
    static var phonesHelp: String { t("phonesHelp", "Headphone volume. Controller: headphone volume knob", "ヘッドホン音量。コントローラー：ヘッドホン音量ノブ") }
    static var cueMixHelp: String { t("cueMixHelp", "Cue mix (Blend mode): left = only the cued decks, right = only the master", "キューミックス（ブレンド時）：左＝キューのみ、右＝マスターのみ") }
    nonisolated static func cueMixText(_ v: Double) -> String { String(format: "%.0f/%.0f", (1 - v) * 100, v * 100) }
    static var phonesMode: String { t("phonesMode", "PHONES", "ヘッドホン") }
    static var blend: String { t("blend", "Blend", "ブレンド") }
    static var split: String { t("split", "Split", "スプリット") }
    static var modeHelp: String { t("modeHelp", "Headphones: Blend mixes cue and master (by Cue mix); Split puts the cue in your left ear and the master in your right. Controller: SHIFT + headphone button", "ヘッドホン：ブレンド＝キューとマスターを混ぜる（キューミックスで調整）、スプリット＝左耳にキュー、右耳にマスター。コントローラー：SHIFT + ヘッドホンボタン") }

    // MARK: browser
    static var colTitle: String { t("colTitle", "Title", "タイトル") }
    static var colArtist: String { t("colArtist", "Artist", "アーティスト") }
    static var colKey: String { t("colKey", "Key", "キー") }
    static var colGenre: String { t("colGenre", "Genre", "ジャンル") }
    static var colTime: String { t("colTime", "Time", "時間") }
    static var colLoad: String { t("colLoad", "Load", "読込") }
    static func loadOnHelp(_ d: Int) -> String { t("loadOnHelp", "Load onto deck {d}", "デッキ{d}に読み込む", ["d": deck(d)]) }
    static func loadOn(_ d: Int) -> String { loadOnHelp(d) }
    static func dragGhost(_ n: Int, _ title: String) -> String { t("dragGhost", "{n} tracks · {t} and {m} more", "{n}曲・{t} ほか{m}曲", ["n": n, "t": title, "m": n - 1]) }
    static var allTracks: String { t("allTracks", "All tracks", "すべての曲") }
    static var liked: String { t("liked", "Liked", "お気に入り") }
    static var searchShort: String { t("searchShort", "Search", "検索") }   // [fixperf] narrow browser
    static var searchPrompt: String { t("search", "Search title, artist, genre", "タイトル・アーティスト・ジャンルを検索") }
    static var matchesTitle: String { t("matches", "Matches", "相性") }
    static var matchesHelp: String { t("matchesHelp", "Show only tracks that fit the deck you're hearing (BPM within 6%, key the same or a neighbour)", "聴いているデッキに合う曲だけを表示（BPM±6%、同じキーか隣のキー）") }
    static var matchesNoDeck: String { t("matchesNoDeck", "Load a track onto a deck first: Matches compares with it", "先にデッキに曲を読み込んでください（相性はその曲と比較します）") }
    static func greenFits(_ d: Int) -> String { t("greenFits", "Green = fits deck {d}", "緑＝デッキ{d}に合う", ["d": deck(d)]) }
    static func refDetail(_ bpm: Double?, _ key: String?) -> String {
        t("refDetail", "(BPM {b} ±6%, key {k} or a neighbour)", "（BPM {b} ±6%、キー {k} または隣）", ["b": bpm.map { String(format: "%.1f", $0) } ?? "—", "k": key ?? "—"])
    }
    static var matchRowHelp: String { t("matchRowHelp", "Green BPM / key fit the deck you're hearing; a green row fits both", "緑のBPM・キーは聴いているデッキに合います。行全体が緑なら両方合います") }
    static func nSelected(_ n: Int) -> String { t("nSelected", "{n} selected: drag them together", "{n}曲を選択中：まとめてドラッグできます", ["n": n]) }
    static var newFromThese: String { t("newFromThese", "New playlist", "新規プレイリスト") }
    static var clear: String { t("clear", "Clear", "解除") }
    static func nTracks(_ n: Int) -> String { t("nTracks", "{n} tracks", "{n}曲", ["n": n.formatted(.number.grouping(.automatic))]) }
    static var dragReorder: String { t("dragReorder", "drag rows to reorder", "行をドラッグして並べ替え") }
    static var sortToReorder: String { t("sortToReorder", "sort by # to reorder", "#で並べると並べ替えできます") }
    static var readOnly: String { t("readOnly", "read-only", "読み取り専用") }
    static var footerHint: String { t("footerHint", "Click to pick · ⌘/Shift-click for several · double-click to load", "クリックで選択・⌘／Shift+クリックで複数・ダブルクリックで読み込み") }
    static var noMatchTitle: String { t("noMatchTitle", "No match", "一致なし") }
    static func noMatch(_ q: String, _ src: String) -> String { t("noMatch", "No tracks match “{q}” in {s}.", "{s}に「{q}」に一致する曲はありません。", ["q": q, "s": src]) }
    static var searchAll: String { t("searchAll", "Search all tracks", "すべての曲を検索") }
    static var noFitsTitle: String { t("noFitsTitle", "Nothing fits", "合う曲なし") }
    static var noFits: String { t("noFits", "No track here fits the deck you're hearing. Turn off Matches to see everything.", "聴いているデッキに合う曲がありません。「相性」をオフにするとすべて表示されます。") }
    static var matchesOff: String { t("matchesOff", "Turn off Matches", "相性をオフ") }
    static var emptyPlaylistTitle: String { t("emptyPlaylistTitle", "Empty playlist", "空のプレイリスト") }
    static var emptyPlaylist: String { t("emptyPlaylist", "Drag tracks here from All tracks, or onto this playlist on the left.", "「すべての曲」から曲をここ、または左のこのプレイリストにドラッグしてください。") }
    static var noLikedTitle: String { t("noLikedTitle", "No liked tracks", "お気に入りなし") }
    static var noLiked: String { t("noLiked", "Drag tracks onto ♥ Liked on the left.", "左の「お気に入り」に曲をドラッグしてください。") }
    static var nothingHere: String { t("nothingHere", "Nothing here.", "何もありません。") }
    static var newPlaylistDots: String { t("newPlaylistDots", "New playlist…", "新規プレイリスト…") }
    static var addToPlaylist: String { t("addTo", "Add to playlist", "プレイリストに追加") }
    static func newFromSelection(_ n: Int) -> String { t("newFromSel", "New playlist from {n} tracks", "{n}曲から新規プレイリスト", ["n": n]) }
    static var like: String { t("like", "Like", "お気に入り") }
    static var unlike: String { t("unlike", "Unlike", "お気に入り解除") }
    static func removeFrom(_ p: String) -> String { t("removeFrom", "Remove from “{p}”", "「{p}」から削除", ["p": p]) }

    // MARK: sidebar
    static var playlistsTitle: String { t("playlistsTitle", "PLAYLISTS", "プレイリスト") }
    static var newPlaylist: String { t("newPlaylist", "New playlist", "新規プレイリスト") }
    static var newPlaylistName: String { t("newPlaylistName", "New playlist", "新規プレイリスト") }
    static var newPlaylistHelp: String { t("newPlaylistHelp", "New playlist (with the selected tracks, if any)", "新規プレイリスト（選択中の曲があれば含めます）") }
    static var newPlaylistDropHelp: String { t("newPlaylistDropHelp", "Click for a new playlist, or drop tracks here to start one with them", "クリックで新規プレイリスト、曲をドロップするとその曲で作成") }
    static var allTracksHelp: String { t("allTracksHelp", "Every track in Summit", "Summitのすべての曲") }
    static var likedHelp: String { t("likedHelp", "Your liked tracks; drop tracks here to like them", "お気に入りの曲。曲をドロップするとお気に入りに追加") }
    static var rekordboxRO: String { t("rekordboxRO", "REKORDBOX (READ-ONLY)", "REKORDBOX（読み取り専用）") }
    static var folderHelp: String { t("folderHelp", "Open or close this folder", "フォルダを開閉") }
    static var emptyFolder: String { t("emptyFolder", "Empty folder", "空のフォルダ") }
    static var mirrorHelp: String { t("mirrorHelp", "Follows rekordbox: read-only here", "rekordboxに追従：ここでは読み取り専用") }
    static var playlistRowHelp: String { t("playlistRowHelp", "Click to open · drop tracks to add · double-click to rename · × to delete (Undo brings it back)", "クリックで開く・曲をドロップで追加・ダブルクリックで名前変更・×で削除（取り消し可）") }
    static var deletePlaylistHelp: String { t("deletePlaylist", "Delete this playlist (Undo brings it back)", "このプレイリストを削除（取り消しで戻せます）") }
    static var open: String { t("open", "Open", "開く") }
    static var rename: String { t("rename", "Rename", "名前を変更") }
    static var delete: String { t("delete", "Delete", "削除") }

    // MARK: controller panel
    // [xdjaz] XDJ-AZ, 4 decks, slip / memory cues / instant doubles
    static var selectToLoad: String { t("selectToLoad", "Select a track in the list, then press LOAD", "リストで曲を選んでからLOADを押してください") }
    static var endOfList: String { t("endOfList", "No next track: this is the end of the list", "次の曲がありません（リストの最後です）") }
    static func doubled(_ from: Int, _ to: Int) -> String {
        t("doubled", "Deck {to} now plays deck {from}'s track, in step", "デッキ{to}がデッキ{from}の曲を同じ位置で再生中", ["from": deck(from), "to": deck(to)])
    }
    static var cdPlaying: String { t("cdPlaying", "Deck C or D is playing: stop it before going back to 2 decks", "デッキCかDが再生中です。2デッキに戻す前に停止してください") }
    static var decksHelp: String { t("decksHelp", "Show 2 or 4 decks. Decks C and D sit under A and B; on the mixer C is on the crossfader's A side and D on B.", "2デッキ／4デッキ表示。CとDはAとBの下に並び、ミキサーではCはクロスフェーダーのA側、DはB側です。") }
    static var slipTitle: String { t("slipTitle", "SLIP", "スリップ") }
    static var slipHelp: String { t("slipHelp", "Slip: scratch, loop, reverse or pause, and when you let go the track carries on where it would have been", "スリップ：スクラッチ・ループ・リバース・一時停止の後、本来の位置から再生を続けます") }
    static var quantizeTitle: String { t("quantizeTitle", "Q", "Q") }
    static var quantizeHelp: String { t("quantizeHelp", "Quantize: hot cues, memory cues and loop points snap to the nearest beat", "クオンタイズ：ホットキュー・メモリーキュー・ループ位置を最寄りの拍に合わせます") }
    static var masterTitle: String { t("masterTitle", "MASTER", "マスター") }
    static var masterDeckHelp: String { t("masterDeckHelp", "Tempo master: synced decks follow this deck's tempo. Without one, the playing deck leads.", "テンポマスター：シンクしたデッキはこのデッキのテンポに合わせます。指定がなければ再生中のデッキが基準になります。") }
    static var memoryTitle: String { t("memoryTitle", "MEM", "メモリー") }
    static var memoryHelp: String { t("memoryHelp", "Memory cue: store the cue point (or here, while playing). ◀ ▶ call the previous / next one and stop there. Right-click a memory cue to delete it.", "メモリーキュー：キューポイント（再生中は現在位置）を保存。◀ ▶ で前後のメモリーキューを呼び出して停止します。右クリックで削除。") }
    static func memoryCount(_ n: Int) -> String { t("memoryCount", "{n} saved", "{n}件", ["n": n]) }
    static func deleteMemory(_ at: String) -> String { t("deleteMemory", "Delete memory cue at {at}", "{at} のメモリーキューを削除", ["at": at]) }
    static func doubleFrom(_ from: Int) -> String { t("doubleFrom", "Instant double from deck {d}", "デッキ{d}からインスタントダブル", ["d": deck(from)]) }
    static var azTitle: String { t("azTitle", "XDJ-AZ", "XDJ-AZ") }
    static var azSearching: String { t("azSearching", "Not found. On the unit: SOURCE › SOFTWARE CONTROL, USB-C to this Mac.", "見つかりません。本体で SOURCE › SOFTWARE CONTROL を選び、USB-Cでこの Mac に接続してください。") }
    static var azLive: String { t("azLive", "Connected: screens, lights and audio are Summit's", "接続中：画面・ライト・音声は Summit が担当") }
    static var azNotLive: String { t("azNotLive", "Found, waiting for the unit to answer (SOFTWARE CONTROL)", "検出、本体の応答待ち（SOFTWARE CONTROL）") }
    static func azAudio(_ on: Bool) -> String { on ? t("azAudioOn", "Audio: each deck on its own AZ channel (external mixer)", "音声：各デッキをAZの各チャンネルへ（外部ミキサー）") : t("azAudioOff", "Audio: this Mac's output", "音声：この Mac の出力") }
    static func azTiming(_ hz: Double, _ jitter: Double) -> String { t("azTiming", "Screen updates {hz}/s · jitter {j} ms", "画面更新 {hz}/秒・ゆらぎ {j} ms", ["hz": Int(hz.rounded()), "j": String(format: "%.1f", jitter)]) }
    static var azCheckHelp: String { t("azCheckHelp", "Controller check: press any control on the unit and see what it did here", "コントローラーチェック：本体のコントロールを押すと、ここに動作が表示されます") }
    static var azRelease: String { t("azRelease", "Release", "解放") }
    static var azUse: String { t("azUse", "Use XDJ-AZ", "XDJ-AZを使う") }

    static var controllerTitle: String { t("controllerTitle", "CONTROLLER", "コントローラー") }
    static var hidePanel: String { t("hidePanel", "Hide the controller panel", "コントローラーパネルを隠す") }
    static var audioIsOff: String { t("audioIsOff", "Audio is off", "オーディオ停止中") }
    static func connectedTo(_ p: String) -> String { t("connectedTo", "Connected: {p}", "接続中：{p}", ["p": p]) }
    static var notConnected: String { t("notConnected", "Not connected", "未接続") }
    static func shiftVinyl(_ shift: Bool, _ vinyl: Bool) -> String {
        t("shiftVinyl", "Shift {s} · Vinyl (scratch) mode {v}", "Shift {s}・Vinyl（スクラッチ）モード {v}",
          ["s": shift ? t("held", "held", "押下中") : t("up", "up", "離す"), "v": vinyl ? t("on", "on", "オン") : t("off", "off", "オフ")])
    }
    static var pairingHelp: String { t("pairing", "Hercules DJControl MIX. USB: just plug it in. Bluetooth: open Audio MIDI Setup › Window › Show MIDI Studio › Bluetooth, and Connect it once; after that it reconnects by itself.", "Hercules DJControl MIX。USB：接続するだけ。Bluetooth：Audio MIDI設定 › ウインドウ › MIDIスタジオを表示 › Bluetooth で一度「接続」。以降は自動で再接続します。") }
    static var noMidiYet: String { t("noMidiYet", "No MIDI devices found yet.", "MIDIデバイスがまだ見つかりません。") }
    static var connect: String { t("connect", "Connect", "接続") }
    static var whyTitle: String { t("whyTitle", "WHAT THE CONTROLLER DID", "コントローラーの動作履歴") }
    static var whyHelp: String { t("whyHelp", "Each message from the controller and the command it became, newest first.", "コントローラーからのメッセージと、それが何のコマンドになったか（新しい順）。") }
    static var whyEmpty: String { t("whyEmpty", "When a controller is connected, every button and knob you touch shows up here.", "コントローラーを接続すると、触ったボタンやノブがここに表示されます。") }
    static var whyEmptyConnected: String { t("whyEmptyConnected", "Touch a button or knob on the controller.", "コントローラーのボタンやノブを触ってみてください。") }
    static var noCommand: String { t("noCommand", "no command", "コマンドなし") }
    static var outputTitle: String { t("outputTitle", "SOUND OUTPUT", "サウンド出力") }
    static var stripHelp: String { t("stripHelp", "On Perform only the decks play: the normal player stays paused here so the two never play over each other.", "パフォームではデッキだけが鳴ります。2つの音が重ならないよう、ここでは通常のプレーヤーを一時停止します。") }
    static var stripLive: String { t("stripLive", "Decks are live: the normal player is paused", "デッキ使用中：通常のプレーヤーは一時停止") }
    static var stripOff: String { t("stripOff", "Perform audio is off", "パフォームのオーディオは停止中") }
    static var playerPaused: String { t("playerPaused", "The decks are live, so the normal player was paused", "デッキ使用中のため、通常のプレーヤーを一時停止しました") }
    static var device: String { t("device", "Device", "デバイス") }
    static var sampleRate: String { t("sampleRate", "Sample rate", "サンプルレート") }
    static var buffer: String { t("buffer", "Buffer", "バッファ") }
    static var audioLoad: String { t("audioLoad", "Audio load", "オーディオ負荷") }
    static var worst: String { t("worst", "worst", "最大") }
    static var resampling: String { t("resampling", "Resampling", "リサンプリング") }
    static var yes: String { t("yes", "yes", "あり") }
    static var switches: String { t("switches", "Device switches", "デバイス切替") }
    static var lastEvent: String { t("lastEvent", "Last switch", "最後の切替") }
    static var displayTitle: String { t("displayTitle", "DISPLAY", "表示") }
    static var frameRate: String { t("frameRate", "Frame rate", "フレームレート") }
    static var drawTime: String { t("drawTime", "Draw time", "描画時間") }
    static var hitches: String { t("hitches", "Dropped frames", "フレーム落ち") }
    static var perfHelp: String { t("perfHelp", "How smoothly the decks are drawn: frames per second, main-thread time per frame, and frames the display skipped since Perform opened", "デッキ描画の滑らかさ：毎秒フレーム数、1フレームあたりのメインスレッド時間、Perform表示以降のフレーム落ち") }
    static var idleNote: String { t("perfIdle", " · idle: nothing moves, so the decks redraw slowly", " · 待機中：動きがないので描画を減らしています") }

    // Undo menu names for hot cues (integration).
    @MainActor static func undoSetPad(_ n: Int) -> String { L("perform.undoSetPad", en: "Set Hot Cue {n}", ja: "ホットキュー {n} の設定", ["n": n]) }
    @MainActor static func undoClearPad(_ n: Int) -> String { L("perform.undoClearPad", en: "Clear Hot Cue {n}", ja: "ホットキュー {n} の消去", ["n": n]) }

    // MARK: [fourdeck] master, beat jump, 4-deck overflow, zoom
    static func syncedFader(_ m: Int) -> String { t("syncedFader", "Synced to deck {d}: press MASTER here to lead, or SYNC to leave sync", "デッキ{d}にシンク中：このデッキでMASTERを押すと基準になります。SYNCで解除", ["d": deck(m)]) }
    static var masterBadgeHelp: String { t("masterBadgeHelp", "This deck is the tempo master: synced decks follow its tempo fader", "このデッキがテンポマスターです。シンクしたデッキはこのテンポフェーダーに合わせます") }
    static var jumpTitle: String { t("jumpTitle", "JUMP", "ジャンプ") }
    static func jumpBackHelp(_ n: String) -> String { t("jumpBackHelp", "Beat jump back {n} beats (stays on the beat). Controller: ◀◀ / pads in Beat Jump mode", "{n}拍戻る（拍はそのまま）。コントローラー：◀◀ / ビートジャンプモードのパッド", ["n": n]) }
    static func jumpFwdHelp(_ n: String) -> String { t("jumpFwdHelp", "Beat jump forward {n} beats (stays on the beat). Controller: ▶▶ / pads in Beat Jump mode", "{n}拍進む（拍はそのまま）。コントローラー：▶▶ / ビートジャンプモードのパッド", ["n": n]) }
    static var jumpSizeHelp: String { t("jumpSizeHelp", "Beat jump size in beats: click to change, right-click to pick", "ビートジャンプの拍数：クリックで変更、右クリックで選択") }
    static func jumpBeats(_ n: String) -> String { t("jumpBeats", "{n} beats", "{n}拍", ["n": n]) }
    static var moreDeckHelp: String { t("moreDeckHelp", "More for this deck: stems, slip, quantize, memory cues", "このデッキのその他：ステム、スリップ、クオンタイズ、メモリーキュー") }
    static var zoomHelp2: String { t("zoomHelp2", "Click to jump there (on the beat while playing), drag to scrub. Zoom: scroll or pinch here, ⌘= / ⌘−, or the magnifiers. Controller: jog wheel", "クリックでジャンプ（再生中は拍に合わせて）、ドラッグでスクラブ。ズーム：ここでスクロールかピンチ、⌘= / ⌘−、または虫眼鏡ボタン。コントローラー：ジョグホイール") }
    static var zoomInHelp: String { t("zoomInHelp", "Zoom in (⌘=, or pinch out on the waveforms)", "ズームイン（⌘=、または波形上でピンチアウト）") }
    static var zoomOutHelp: String { t("zoomOutHelp", "Zoom out (⌘−, or pinch in on the waveforms)", "ズームアウト（⌘−、または波形上でピンチイン）") }
}
