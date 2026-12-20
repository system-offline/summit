import SummitUI

/// Controllers screen strings (EN/JA).
@MainActor
enum CtlS {
    static var title: String { L("ctl.title", en: "Controllers", ja: "コントローラー") }
    static var tabMidi: String { L("ctl.tab.midi", en: "MIDI controllers", ja: "MIDI コントローラー") }
    static var tabLink: String { L("ctl.tab.link", en: "Pro DJ Link", ja: "Pro DJ Link") }
    static var devices: String { L("ctl.devices", en: "Detected", ja: "検出済み") }
    static var noPorts: String { L("ctl.noports", en: "No MIDI controller found. Plug one in over USB, or pair a Bluetooth one in Audio MIDI Setup › MIDI Studio.", ja: "MIDI コントローラーが見つかりません。USB で接続するか、Audio MIDI 設定 › MIDI スタジオで Bluetooth 機器をペアリングしてください。") }
    static var connect: String { L("ctl.connect", en: "Connect", ja: "接続") }
    static var connected: String { L("ctl.connected", en: "Connected", ja: "接続中") }
    static var azNote: String { L("ctl.az", en: "Handled by the XDJ-AZ integration (Perform)", ja: "XDJ-AZ 連携が担当（パフォーム）") }
    static var audioOffShort: String { L("ctl.audiooff.short", en: "Audio is off: nothing connected.", ja: "オーディオ停止中：接続なし") }   // [fixlight]
    static var needsAudio: String { L("ctl.needsaudio", en: "Controllers run inside Perform's engine. Start audio to connect one, watch its messages and learn controls.", ja: "コントローラーはパフォームのエンジン内で動きます。接続・モニター・ラーンにはオーディオを開始してください。") }
    static var startAudio: String { L("ctl.startaudio", en: "Start audio", ja: "オーディオ開始") }
    static var maps: String { L("ctl.maps", en: "Mappings", ja: "マッピング") }
    static var builtinMaps: String { L("ctl.builtin", en: "Built in", ja: "内蔵") }
    static var savedMaps: String { L("ctl.saved", en: "Yours", ja: "保存済み") }
    static var noSaved: String { L("ctl.nosaved", en: "Maps you learn or import are saved here. Drop a .json map on this window to import it.", ja: "ラーン・インポートしたマップはここに保存されます。.json マップをこのウィンドウにドロップしてインポートできます。") }
    static var use: String { L("ctl.use", en: "Use", ja: "使う") }
    static var importFile: String { L("ctl.importfile", en: "Import…", ja: "インポート…") }
    static var export: String { L("ctl.export", en: "Export…", ja: "エクスポート…") }
    static var undo: String { L("ctl.undo", en: "Undo", ja: "取り消し") }
    static var rekordbox: String { L("ctl.rb", en: "From rekordbox", ja: "rekordbox から") }
    static var rekordboxHelp: String { L("ctl.rbhelp", en: "rekordbox's own maps for Pioneer DJ controllers, read from its app (read-only). Pick yours to get a first map, then fix anything with learn.", ja: "rekordbox アプリ内の Pioneer DJ コントローラー用マップ（読み取りのみ）。選ぶと最初のマップができ、ラーンで調整できます。") }
    static var rekordboxMissing: String { L("ctl.rbmissing", en: "rekordbox 7 isn't installed, so its maps aren't available.", ja: "rekordbox 7 がインストールされていないため、マップを読めません。") }
    static var filter: String { L("ctl.filter", en: "Filter", ja: "絞り込み") }
    static var monitor: String { L("ctl.monitor", en: "Press a control to see what it does", ja: "操作すると、その動作を表示します") }
    static var monitorEmpty: String { L("ctl.monitorempty", en: "Nothing yet. Move any knob, fader or button on the controller.", ja: "まだ何もありません。コントローラーのノブ・フェーダー・ボタンを動かしてください。") }
    static var functions: String { L("ctl.functions", en: "Summit functions", ja: "Summit の機能") }
    static var functionsHelp: String { L("ctl.functionshelp", en: "Click a cell, then move a control to assign it. Esc cancels. × removes a control. Changes are saved as you go.", ja: "セルをクリックしてからコントロールを動かすと割り当てます。Esc で取り消し、× で解除。変更は自動保存されます。") }
    static var learnArmed: String { L("ctl.armed", en: "Move a control on the controller…", ja: "コントローラーのコントロールを動かしてください…") }
    static var cancel: String { L("ctl.cancel", en: "Cancel", ja: "キャンセル") }
    static var noMap: String { L("ctl.nomap", en: "No mapping active", ja: "マッピングなし") }
    static var unmappedTitle: String { L("ctl.unmapped", en: "Not mapped", ja: "未対応") }
    static var global: String { L("ctl.global", en: "Global", ja: "共通") }
    static var shift: String { L("ctl.shift", en: "Shift", ja: "シフト") }
    static var noCommand: String { L("ctl.nocommand", en: "no command", ja: "コマンドなし") }
    static var linkHelp: String { L("ctl.linkhelp", en: "Follow CDJs and XDJs on the network so the lights can follow another DJ. Summit only listens: it never announces itself or sends anything to the players.", ja: "ネットワーク上の CDJ/XDJ を追従し、他の DJ に照明を合わせます。Summit は受信のみで、自身を告知したりプレーヤーに送信したりしません。") }
    static var listen: String { L("ctl.listen", en: "Listen", ja: "受信開始") }
    static var simulate: String { L("ctl.simulate", en: "Simulate players", ja: "プレーヤーを模擬") }
    static var stop: String { L("ctl.stop", en: "Stop", ja: "停止") }
    static var noPlayers: String { L("ctl.noplayers", en: "No players heard yet. Connect this Mac to the same network (or switch) as the CDJs. Players send beats only while a track plays.", ja: "まだプレーヤーを受信していません。CDJ と同じネットワーク（スイッチ）にこの Mac を接続してください。ビートは再生中のみ送信されます。") }
    static var linkOff: String { L("ctl.linkoff", en: "Not listening.", ja: "受信していません。") }
    static var encryption: String { L("ctl.encryption", en: "Players updated to AlphaTheta's 2026 security firmware (CDJ-3000 3.64+, CDJ-3000X) may encrypt Pro DJ Link. If packets arrive but can't be read, they are counted under \"unreadable\".", ja: "AlphaTheta の 2026 年セキュリティ更新（CDJ-3000 3.64 以降、CDJ-3000X）を適用したプレーヤーは Pro DJ Link を暗号化する場合があります。読めないパケットは「読めない」に数えます。") }
    static var players: String { L("ctl.players", en: "Players", ja: "プレーヤー") }
    static var devicesOnLink: String { L("ctl.linkdevices", en: "Devices", ja: "デバイス") }
    static var lightingDecks: String { L("ctl.lightdecks", en: "Lighting follows", ja: "照明が追従") }
    static var auto: String { L("ctl.auto", en: "Auto", ja: "自動") }
    static var match: String { L("ctl.match", en: "Find in library", ja: "ライブラリで探す") }
    static var packets: String { L("ctl.packets", en: "Packets", ja: "パケット") }
    static var onAir: String { L("ctl.onair", en: "on air", ja: "オンエア") }
    static var offAir: String { L("ctl.offair", en: "off air", ja: "オフエア") }
    static var playing: String { L("ctl.playing", en: "playing", ja: "再生中") }
    static var stopped: String { L("ctl.stopped", en: "stopped", ja: "停止") }
    static var adopt: String { L("ctl.adopt", en: "Use this map", ja: "このマップを使う") }
    static var close: String { L("ctl.close", en: "Close", ja: "閉じる") }
    static func connectedWith(_ p: String, _ m: String) -> String { L("ctl.connwith", en: "{p} connected with \"{m}\"", ja: "{p} を「{m}」で接続", ["p": p, "m": m]) }
    static func using(_ m: String) -> String { L("ctl.using", en: "Using \"{m}\"", ja: "「{m}」を使用中", ["m": m]) }
    static func myCopy(_ m: String) -> String { L("ctl.mycopy", en: "{m} (mine)", ja: "{m}（自分用）", ["m": m]) }
    static func exported(_ f: String) -> String { L("ctl.exported", en: "Exported {f}", ja: "{f} を書き出しました", ["f": f]) }
    static func imported(_ m: String) -> String { L("ctl.imported", en: "Imported \"{m}\"", ja: "「{m}」をインポートしました", ["m": m]) }
    static func importFailed(_ e: String) -> String { L("ctl.importfailed", en: "Couldn't import: {e}", ja: "インポートできません: {e}", ["e": e]) }
    static func importSummary(_ a: Int, _ l: Int, _ u: Int) -> String {
        L("ctl.importsum", en: "{a} controls and {l} lights mapped; {u} rekordbox functions have no Summit equivalent.", ja: "{a} 個のコントロールと {l} 個のライトを割り当て。{u} 個の rekordbox 機能は Summit に対応がありません。", ["a": a, "l": l, "u": u])
    }
    static func mapInfo(_ n: Int, _ o: Int) -> String { L("ctl.mapinfo", en: "{n} controls · {o} lights", ja: "{n} コントロール · {o} ライト", ["n": n, "o": o]) }
}
