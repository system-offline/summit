import Foundation
import SummitUI

/// Sync strings the web table doesn't carry (dynamic keys the generator skipped, and native-only text).
@MainActor
enum SyncText {
    static func deviceName(_ id: String) -> String {
        switch id {
        case "garmin": return L("sy.garmin", en: "Garmin", ja: "Garmin")
        case "fiio": return L("sync.fiioName", en: "FiiO JM21", ja: "FiiO JM21")
        default: return L("sync.phone", en: "Phone", ja: "スマホ")
        }
    }
    static func kind(_ id: String) -> String {
        switch id {
        case "garmin": return L("sy.kind.garmin", en: "Watch · the playlists you pick", ja: "ウォッチ · 選んだプレイリスト")
        case "fiio": return L("sync.kind.fiio", en: "microSD card · library + playlists", ja: "microSD · ライブラリ + プレイリスト")
        default: return L("sync.kind.phone", en: "Android · streams and syncs over Wi-Fi", ja: "Android · Wi-Fi でストリーミングと同期")
        }
    }
    static func source(_ s: String) -> String {
        switch s {
        case "all": return L("sy.src.all", en: "All", ja: "すべて")
        case "summit": return L("sy.src.summit", en: "Summit", ja: "Summit")
        case "rekordbox": return L("sy.src.rekordbox", en: "rekordbox", ja: "rekordbox")
        case "selected": return L("sync.src.selected", en: "Selected", ja: "選択中")
        default: return L("sy.src.itunes")
        }
    }
    /// "1 playlist · up to 38 tracks · 775 MB" (the web string always said "playlists").
    static func selSummary(playlists p: Int, tracks n: Int, bytes b: Double) -> String {
        L(p == 1 ? "sync.selSummary1" : "sync.selSummaryN",
          en: p == 1 ? "1 playlist · up to {n} tracks · {b}" : "{p} playlists · up to {n} tracks · {b}",
          ja: "プレイリスト {p} · 最大 {n} 曲 · {b}", ["p": p, "n": SyncFmt.num(n), "b": SyncFmt.bytes(b)])
    }
    /// The header's one line, and the details behind it (tooltip).
    static func syncable(_ n: Int?) -> String { L("sy.syncable", ["n": SyncFmt.num(n)]) }
    static func playlistsN(_ n: Int) -> String {
        L(n == 1 ? "sync.pl1" : "sync.plN", en: n == 1 ? "1 playlist" : "{n} playlists", ja: "プレイリスト {n}", ["n": n])
    }
    /// Group head for Summit's copies of rekordbox playlists (the mirror), so they don't read as the user's own.
    static var mirrorGroup: String { Strings.mirrorFolderName }
    /// The liked list's display name (the server sends the English "Liked").
    static var liked: String { L("tab.liked") }
    static var moreTip: String { L("sync.moreTip", en: "More for this device", ja: "このデバイスのその他の操作") }
    static var wipeDisabledTip: String {
        L("sync.wipeOff", en: "Connect the device to erase its music", ja: "音楽を消去するにはデバイスをつないでください")
    }

    static var scopeLibrary: String { L("sy.scope.library", en: "Whole library", ja: "ライブラリ全体") }
    static var scopePlaylists: String { L("sy.scope.playlists", en: "Only these playlists", ja: "これらのプレイリストのみ") }

    // Plain-language "what to do" lines for a device that isn't there.
    static func notConnectedHelp(_ id: String, mount: String?) -> String {
        switch id {
        case "garmin":
            return L("sync.help.garmin", en: "Watch not connected: plug it in with its USB cable. It shows up here by itself.",
                     ja: "ウォッチ未接続: USB ケーブルでつないでください。つなぐと自動で表示されます。")
        default:
            return L("sync.help.fiio", en: "Card not inserted: put the JM21's microSD card into this Mac (it should appear as {m}).",
                     ja: "カード未挿入: JM21 の microSD カードをこの Mac に挿してください（{m} として表示されるはずです）。",
                     ["m": mount ?? "/Volumes/Untitled"])
        }
    }

    static var localOnlyTitle: String { L("sync.localOnly", en: "Only on the Mac that runs Summit", ja: "Summit を動かしている Mac でのみ") }
    static func localOnlyMessage(_ host: String) -> String {
        L("sync.localOnlyMsg",
          en: "This app is connected to Summit at {h}. Devices plug into that Mac, so device sync, pairing and the service are managed in the Summit app there.",
          ja: "このアプリは {h} の Summit に接続しています。デバイスはその Mac につなぐため、同期・ペアリング・サービスの管理はそちらの Summit アプリで行います。",
          ["h": host])
    }
}

/// Byte sizes and times as the web showed them.
enum SyncFmt {
    static func bytes(_ n: Double?) -> String {
        guard let n else { return "—" }
        let u = ["B", "KB", "MB", "GB", "TB"]
        var v = n, i = 0
        while abs(v) >= 1024, i < u.count - 1 { v /= 1024; i += 1 }
        return i == 0 ? "\(Int(v)) \(u[i])" : String(format: "%.1f %@", v, u[i])
    }
    static func num(_ n: Int?) -> String { (n ?? 0).formatted(.number) }
    /// "12 min" / "3 h" / "4 d" since a unix time.
    @MainActor static func ago(_ ts: Double?) -> String {
        guard let ts, ts > 0 else { return "—" }
        let m = Int(((Date().timeIntervalSince1970 - ts) / 60).rounded())
        let ja = Localizer.shared.lang == .ja
        if m < 60 { return ja ? "\(max(m, 0)) 分" : "\(max(m, 0)) min" }
        if m < 2880 { return ja ? "\(m / 60) 時間" : "\(m / 60) h" }
        return ja ? "\(m / 1440) 日" : "\(m / 1440) d"
    }
    static func date(_ ts: Double?) -> String {
        guard let ts, ts > 0 else { return "—" }
        return Date(timeIntervalSince1970: ts).formatted(date: .abbreviated, time: .shortened)
    }
    static func home(_ p: String?) -> String {
        guard let p else { return "" }
        let h = FileManager.default.homeDirectoryForCurrentUser.path
        return p.hasPrefix(h) ? "~" + p.dropFirst(h.count) : p
    }
}
