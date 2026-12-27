import Foundation
import SummitKit
import SummitUI

/// Sync strings the web table doesn't carry (dynamic keys the generator skipped, and native-only text).
@MainActor
enum SyncText {
    static func deviceName(_ id: String) -> String {
        switch id {
        case "garmin": return L("sy.garmin", en: "Garmin")
        case "fiio": return L("sync.fiioName", en: "FiiO JM21")
        default: return L("sync.fiioWifi", en: "FiiO over Wi-Fi")
        }
    }
    static func kind(_ id: String) -> String {
        switch id {
        case "garmin": return L("sy.kind.garmin", en: "Watch · the playlists you pick")
        case "fiio": return L("sync.kind.fiio", en: "microSD card · library + playlists")
        default: return L("sync.kind.fiioWifi", en: "JM21 · pairing and Wi-Fi sync")
        }
    }
    static func source(_ s: String) -> String {
        switch s {
        case "all": return L("sy.src.all", en: "All")
        case "summit": return L("sy.src.summit", en: "Summit")
        case "rekordbox": return L("sy.src.rekordbox", en: "rekordbox")
        case "selected": return L("sync.src.selected", en: "Selected")
        default: return L("sy.src.itunes")
        }
    }
    /// "1 playlist · up to 38 tracks · 775 MB" (the web string always said "playlists").
    static func selSummary(playlists p: Int, tracks n: Int, bytes b: Double) -> String {
        L(p == 1 ? "sync.selSummary1" : "sync.selSummaryN",
          en: p == 1 ? "1 playlist · up to {n} tracks · {b}" : "{p} playlists · up to {n} tracks · {b}", ["p": p, "n": SyncFmt.num(n), "b": SyncFmt.bytes(b)])
    }
    /// The header's one line, and the details behind it (tooltip).
    static func syncable(_ n: Int?) -> String { L("sy.syncable", ["n": SyncFmt.num(n)]) }
    static func playlistsN(_ n: Int) -> String {
        L(n == 1 ? "sync.pl1" : "sync.plN", en: n == 1 ? "1 playlist" : "{n} playlists", ["n": n])
    }
    /// Group head for Summit's copies of rekordbox playlists (the mirror), so they don't read as the user's own.
    static var mirrorGroup: String { Strings.mirrorFolderName }
    /// The liked list's display name (the server sends the English "Liked").
    static var liked: String { L("tab.liked") }
    static var moreTip: String { L("sync.moreTip", en: "More for this device") }
    static var wipeDisabledTip: String {
        L("sync.wipeOff", en: "Connect the device to erase its music")
    }

    /// What a wipe will and won't delete, naming the drive.
    static func wipe(_ d: SyncDeviceStatus) -> String {
        if d.id == "garmin" {
            guard d.mode == "volume" else { return L("sy.wipeGarmin") }
            return L("sync.wipeGarminDrive", en: "Deletes the songs and playlists Summit put on {p}. Any other music on it stays. This cannot be undone.", ["p": d.mount ?? "—"])
        }
        return L("sync.wipeFiio", en: "Deletes the songs and playlists Summit put on this card. Any other music on it stays. This cannot be undone.")
    }
    /// "/Volumes/Untitled · 512 GB, 100 GB free"
    static func drive(_ path: String?, capacity: Double?, free: Double?) -> String {
        L("sync.drive", en: "{p} · {c}, {f} free", ["p": path ?? "—", "c": SyncFmt.bytes(capacity), "f": SyncFmt.bytes(free)])
    }
    static var neverSynced: String { L("sync.wipeNever", en: "Summit has never put music on this drive, so there is nothing here for it to delete.") }
    static var newDrive: String {
        L("sync.newDrive", en: "Summit has never synced this drive. Check that it is the JM21's card. Files already on it are not changed or deleted.")
    }
    static func left(_ n: Int?) -> String {
        guard let n, n > 0 else { return "" }
        return " " + L("sync.left", en: "{n} not from Summit left alone.", ["n": SyncFmt.num(n)])
    }

    static var scopeLibrary: String { L("sy.scope.library", en: "Whole library") }
    static var scopePlaylists: String { L("sy.scope.playlists", en: "Only these playlists") }

    // Plain-language "what to do" lines for a device that isn't there.
    static func notConnectedHelp(_ id: String, mount: String?) -> String {
        switch id {
        case "garmin":
            return L("sync.help.garmin", en: "Watch not connected: plug it in with its USB cable. It shows up here by itself.")
        default:
            return L("sync.help.fiio", en: "Card not inserted: put the JM21's microSD card into this Mac (it should appear as {m}).",
                     ["m": mount ?? "/Volumes/Untitled"])
        }
    }

    static var localOnlyTitle: String { L("sync.localOnly", en: "Only on the Mac that runs Summit") }
    static func localOnlyMessage(_ host: String) -> String {
        L("sync.localOnlyMsg",
          en: "This app is connected to Summit at {h}. Devices plug into that Mac, so device sync, pairing and the service are managed in the Summit app there.",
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
        if m < 60 { return "\(max(m, 0)) min" }
        if m < 2880 { return "\(m / 60) h" }
        return "\(m / 1440) d"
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
