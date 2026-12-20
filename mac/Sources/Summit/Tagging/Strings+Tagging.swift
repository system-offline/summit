import Foundation
import SummitKit
import SummitUI

/// Strings the web never had (the Tagging screen gathers what used to be four Tools parts). Existing i18n.js keys
/// (`tgs.*`, `rbl.*`, `rh.*`, `ld.*`, `rbt.*`) are used through `L("key")` directly.
@MainActor
enum TG {
    // lock
    static var unlockOnce: String { L("tagging.unlockOnce", en: "Unlock for one change") }
    static var onceState: String { L("tagging.onceState", en: "Unlocked for the next change only") }
    static var needUnlock: String { L("tagging.needUnlock", en: "Unlock above (one change is enough) to fix.") }
    /// The status chip at the top right: whether rekordbox is open, and whether Summit may write to it.
    static func statusChip(running: Bool, locked: Bool, once: Bool, short: Bool = false) -> String {
        let w = locked ? L("tagging.chip.locked", en: "writes locked")
            : once ? L("tagging.chip.once", en: "one write allowed")
            : L("tagging.chip.unlocked", en: "writes unlocked")
        let r = running ? L("tagging.chip.open", en: "rekordbox is open")
            : L("tagging.chip.closed", en: "rekordbox is closed")
        return short ? w : "\(r) · \(w)"
    }
    static func statusChipTip(running: Bool, locked: Bool, once: Bool) -> String {
        var parts: [String] = []
        if locked {
            parts.append(L("tagging.chipTip.locked", en: "Locked: Summit only reads rekordbox's library and can't change it. Reading My Tags, loudness and health still works."))
        } else if once {
            parts.append(L("tagging.chipTip.once", en: "Unlocked for one change: Summit may make the next change (after a backup), then locks again by itself."))
        } else {
            parts.append(L("tagging.chipTip.unlocked", en: "Unlocked: Summit may change rekordbox's library (fixes, restores). It backs up before every change."))
        }
        if running {
            parts.append(L("tagging.chipTip.open", en: "rekordbox is open, so changes wait until you quit it (it would overwrite them when it closes)."))
        }
        parts.append(L("tagging.chipTip.go", en: "Click to open Lock & backups."))
        return parts.joined(separator: "\n")
    }
    static var unlockOnceTip: String {
        L("tagging.unlockOnceTip", en: "Lets Summit make exactly one change (it backs up first), then locks again by itself")
    }
    static var unlockTip: String { L("tagging.unlockTip", en: "Stays unlocked until you lock it again") }
    static var lockTip: String { L("tagging.lockTip", en: "Nothing in Summit can change rekordbox while locked") }
    static var rbOpen: String { L("tagging.rbOpen", en: "rekordbox is open. Quit it before Summit changes its library (it would overwrite the change when it closes).") }
    static var quitToFix: String { L("tagging.quitToFix", en: "Quit rekordbox to fix.") }
    static var blockedEmpty: String { L("tagging.blockedEmpty", en: "Nothing was blocked. When Summit tries to change rekordbox while it's locked, the attempt is listed here instead of happening.") }
    static var backupsEmpty: String {
        L("tagging.backupsEmpty", en: "No backups yet. Summit backs up rekordbox's whole library before every change it makes (the last 10 are kept), and you can put any of them back here.")
    }
    static var backupsHint: String {
        L("tagging.backupsHint", en: "Each backup is rekordbox's whole library just before a change. Restoring backs up the current state first, so a restore can be undone the same way.")
    }
    static var restoreNeeds: String { L("tagging.restoreNeeds", en: "Unlock and quit rekordbox to restore.") }
    static var quitToRestore: String { L("tagging.quitToRestore", en: "Quit rekordbox to restore.") }
    static var newest: String { L("tagging.newest", en: "newest") }
    static var justMade: String { L("tagging.justMade", en: "taken before the last change") }
    static var seeBackups: String { L("tagging.seeBackups", en: "Backups") }
    static func backupCounts(_ c: [String: Int]) -> String {
        let order: [(String, String, String)] = [("relocated", "relocated"), ("merged", "merged"),
                                                 ("duplicates_collected", "duplicates collected"),
                                                 ("playlist_entries_moved", "playlist entries moved")]
        return order.compactMap { k, en, ja in c[k].flatMap { $0 > 0 ? "\($0) " + L("tagging.bc.\(k)", en: en) : nil } }
            .joined(separator: " · ")
    }
    static func stampLabel(_ stamp: String) -> String {
        let f = DateFormatter(); f.dateFormat = "yyyyMMdd-HHmmss"; f.locale = Locale(identifier: "en_US_POSIX")
        guard let d = f.date(from: stamp) else { return stamp }
        return d.formatted(date: .abbreviated, time: .shortened)
    }
    static var blockedWhy: String {
        L("tagging.blockedWhy", en: "These changes were asked for while rekordbox was locked, so nothing was written.")
    }

    // health
    static var healthHeader: String { L("part.rbh") }
    static var checking: String { L("tagging.checking", en: "Checking rekordbox…") }
    /// What Fix will do, in plain words, only naming the parts that apply.
    static func fixPlan(_ r: Int, _ m: Int, _ c: Int) -> String {
        var parts: [String] = []
        if r > 0 { parts.append(L("tagging.fp.r", en: "{n} entries are pointed at the files they moved to", ["n": r])) }
        if m > 0 { parts.append(L("tagging.fp.m", en: "{n} are joined with the other entry for the same file", ["n": m])) }
        if c > 0 { parts.append(L("tagging.fp.c", en: "{n} duplicate entries go into the playlist “Duplicates – remove” (their playlists move to the entry that stays)", ["n": c])) }
        let what = parts.isEmpty ? L("rh.nothing") : L("tagging.fp.what", en: "What happens: ") + parts.joined(separator: L("tagging.fp.sep", en: "; ")) + L("tagging.fp.end", en: ".")
        return what + " " + L("tagging.fp.safe", en: "Cues, playlists and play counts stay. Nothing is deleted, rating and color are never touched, and rekordbox's whole library is backed up first (restore it from Lock & backups).")
    }
    static var fixTitle: String { L("tagging.fixTitle", en: "Fix rekordbox's library?") }
    static var fixGo: String { L("tagging.fixGo", en: "Back up and fix") }
    static var fixTick: String { L("tagging.fixTick", en: "Include in the fix") }
    static var allGood: String { L("tagging.allGood", en: "rekordbox finds every file, and no file has two entries.") }
    static var candidates: String { L("tagging.candidates", en: "Possible files (closest first)") }
    static var keepWhy: String {
        L("tagging.keepWhy", en: "Kept: the entry with the most cues, then playlists, then plays (one already queued for removal is never kept).")
    }
    static var lostWhy: String {
        L("tagging.lostWhy", en: "Summit looked for a file with the same name (also without track numbers and “Artist - ”) and a length within 3 s, in the Music library, and found none. Relocate it in rekordbox by hand, or ignore it.")
    }
    static var absentPlay: String { L("tagging.absentPlay", en: "Click to play") }
    static var noneMissing: String { L("tagging.noneMissing", en: "None: rekordbox finds every file.") }
    static var noneDups: String { L("tagging.noneDups", en: "None: every file has one entry.") }
    static var noneAbsent: String { L("tagging.noneAbsent", en: "None: rekordbox has every Summit track.") }

    static var absentTitle: String { L("tagging.absentTitle", en: "Summit tracks not in rekordbox") }
    static var absentHint: String {
        L("tagging.absentHint", en: "rekordbox has no entry with these files' paths. Import them in rekordbox (drag the files into its Collection) if you want to DJ or tag them there.")
    }
    static var tickAll: String { L("tagging.tickAll", en: "Include all") }
    static var whyShort: String { L("tagging.whyShort", en: "Why?") }
    static var whyTip: String { L("tagging.whyTip", en: "Show how Summit matched this entry") }
    static var pickWhy: String {
        L("tagging.pickWhy", en: "Matched by file name (also without track numbers and “Artist - ”) with a length within 3 s of rekordbox's. The closest length wins, then the same folder, then the shorter path; paths with “[do not use]” come last.")
    }

    // my tags
    /// "Files" / "Streaming" (the web built these keys dynamically, so they aren't in the generated table).
    static func src(_ key: String) -> String {
        key == "local" ? L("tgs.src.local", en: "Files") : L("tgs.src.streaming", en: "Streaming")
    }
    static var openInRekordbox: String { L("tagging.revealTip", en: "Show the file in Finder") }
    static var showFinder: String { L("tagging.showFinder", en: "Show in Finder") }
    static var copyTitle: String { L("tagging.copyTitle", en: "Copy title · artist") }
    static var newPlaylist: String { L("tagging.newPl", en: "New playlist…") }
    static var save: String { L("tagging.save", en: "Save") }
    static var notPlayable: String { L("tagging.notPlayable", en: "Not in Summit's library, so it can't be played here") }

    // loudness
    static var loudDone: String { L("tagging.loudDone", en: "Measured. Lists and the median are up to date.") }
    static var loudFailed: String { L("tagging.loudFailed", en: "Measuring stopped with an error (see the log below).") }
    static func loudStopped(_ n: Int) -> String { L("tagging.loudStopped", en: "Stopped. {n} still to measure; Measure picks up where it stopped.", ["n": n]) }
    static var loudEmpty: String {
        L("tagging.loudEmpty", en: "Nothing measured yet. Background analysis measures every track (Settings › Library database); files are only read.")
    }
    static var allMeasured: String { L("tagging.allMeasured", en: "Every track is measured") }
    static var measuring: String { L("tagging.measuring", en: "Measuring") }
    static var stopTip: String { L("tagging.stopTip", en: "Stop measuring; what's measured is kept, and Measure continues later") }
    static var whyTitle: String { L("tagging.whyTitle", en: "Why this trim") }
    static var whyPick: String { L("tagging.whyPick", en: "Click a track to see how its trim is worked out.") }
    static func whyMath(_ m: String, _ l: String, _ t: String) -> String {
        L("tagging.whyMath", en: "Library median {m} LUFS − this track {l} LUFS = trim {t} dB", ["m": m, "l": l, "t": t])
    }
    static var whyNoClip: String { L("tagging.whyNoClip", en: "Turning it by this much stays under 0 dBTP.") }
    static var whyDown: String { L("tagging.whyDown", en: "Louder than your library's typical level: turn the trim down.") }
    static var lufsAxis: String { L("tagging.lufsAxis", en: "LUFS (louder →)") }
    static func histBar(_ b: Int, _ n: Int) -> String { "\(b)…\(b + 1) LUFS: \(n)" }
    static var median: String { L("tagging.medianShort", en: "median") }
    static var log: String { L("tagging.log", en: "Log") }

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
