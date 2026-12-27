import AVFoundation
import Foundation
import SummitUI

/// Lighting › Videos strings (EN/JA). Keys are prefixed `video.`.
@MainActor
enum SVPS {
    static var tab: String { L("video.tab", en: "Videos") }
    static var stage: String { L("video.stage", en: "Stage") }
    static var tabHelp: String { L("video.tab.help", en: "Stage: the live lighting. Videos: show videos you've made, to send to someone planning an event.") }
    static var makeMenu: String { L("video.menu.make", en: "Make Show Video…") }
    static var makeMenuNeedsShow: String { L("video.menu.needsShow", en: "Make Show Video… (generate a light show first)") }
    static var makeButton: String { L("video.make", en: "Make show video…") }
    static var makeHelp: String { L("video.make.help", en: "Film the selected track's light show from in front of the rig, in sync with the song") }
    static var open: String { L("video.open", en: "Open") }
    static var reveal: String { L("video.reveal", en: "Show in Finder") }
    static var copyDownloads: String { L("video.copyDl", en: "Copy to Downloads") }
    static var share: String { L("video.share", en: "Share…") }
    static var delete: String { L("video.delete", en: "Delete") }
    static var deleteAll: String { L("video.deleteAll", en: "Delete all…") }
    static var play: String { L("video.play", en: "Play") }
    static var close: String { L("video.close", en: "Close") }
    static var cancel: String { L("video.cancel", en: "Cancel") }
    static var pause: String { L("video.pause", en: "Pause") }
    static var resume: String { L("video.resume", en: "Resume") }
    static var retry: String { L("video.retry", en: "Try again") }
    // [fixlight] A failed job: what went wrong in words, and Remove instead of Cancel (QA lighting.md 10).
    static var remove: String { L("video.remove", en: "Remove") }
    static var removeHelp: String { L("video.remove.help", en: "Remove this job and its unfinished pieces") }
    static var retryHelp: String { L("video.retry.help", en: "Pick up where it stopped: damaged pieces are rendered again") }
    nonisolated private static let diskFull = "[disk full]"
    /// An error of the system as the worker's raw text; a full disk is marked (its text depends on the Mac's language).
    nonisolated static func why(_ e: Error?) -> String? {
        guard let e else { return nil }
        var next: NSError? = e as NSError
        while let n = next {
            if (n.domain == AVFoundationErrorDomain && n.code == AVError.Code.diskFull.rawValue)
                || (n.domain == NSCocoaErrorDomain && n.code == NSFileWriteOutOfSpaceError)
                || (n.domain == NSPOSIXErrorDomain && (n.code == Int(ENOSPC) || n.code == Int(EDQUOT)))
                || (n.domain == NSOSStatusErrorDomain && n.code == -34) { return "\(e.localizedDescription) \(diskFull)" }
            next = n.userInfo[NSUnderlyingErrorKey] as? NSError
        }
        return e.localizedDescription
    }
    /// The worker's error ("Mux: chunk 40 unreadable", "Encoder: …") as a sentence for people; the raw text stays
    /// in the tooltip.
    static func humanError(_ raw: String) -> String {
        let r = raw.lowercased()
        if raw.contains(diskFull) || r.contains("no space left") {
            return L("video.err.diskFull", en: "The disk is full. Make room, then Try again picks up where it left off.")
        }
        if (r.hasPrefix("mux") && r.contains("chunk")) || r.contains("encoder: chunk") {
            return L("video.err.chunk", en: "Part of the video was damaged while saving. Try again renders that part again.")
        }
        if r.hasPrefix("audio") { return L("video.err.audio", en: "Couldn't read the track's audio file.") }
        if r.hasPrefix("show") { return L("video.err.show", en: "Couldn't read this track's light show.") }
        if r.hasPrefix("director") || r.hasPrefix("edl") {
            return L("video.err.director", en: "Couldn't plan the camera shots for this show.")
        }
        if r.hasPrefix("encoder") || r.hasPrefix("renderer") || r.hasPrefix("mux") {
            return L("video.err.encode", en: "Rendering stopped with an error. Try again picks up where it left off.")
        }
        return L("video.err.other", en: "Something went wrong while making the video. Try again picks up where it left off.")
    }
    static var copyFailed: String { L("video.copyFailed", en: "Couldn't copy") }

    static func noShow(_ t: String) -> String { L("video.noShow", en: "“{t}” has no light show yet. Generate one first.", ["t": t]) }
    static func noAudio(_ t: String) -> String { L("video.noAudio", en: "Couldn't find the audio file for “{t}”.", ["t": t]) }
    static func queued(_ t: String) -> String { L("video.queued", en: "Making a show video of “{t}”", ["t": t]) }
    static func done(_ t: String) -> String { L("video.done", en: "Show video of “{t}” is ready", ["t": t]) }
    static func failed(_ t: String, _ e: String) -> String { L("video.failed", en: "Show video of “{t}” failed: {e}", ["t": t, "e": e]) }
    static func copied(_ n: Int) -> String { n == 1 ? L("video.copied1", en: "Copied to Downloads") : L("video.copiedN", en: "Copied {n} videos to Downloads", ["n": n]) }
    static func deleted(_ n: Int) -> String { n == 1 ? L("video.deleted1", en: "Moved the video to the Trash") : L("video.deletedN", en: "Moved {n} videos to the Trash", ["n": n]) }
    static func deleteAction(_ n: Int) -> String { L("video.deleteAct", en: "Delete {n} Videos", ["n": n]) }
    static func deleteAllConfirm(_ n: Int, _ size: String) -> String { L("video.deleteAllQ", en: "Move all {n} show videos ({s}) to the Trash?", ["n": n, "s": size]) }
    static var deleteAllInfo: String { L("video.deleteAllInfo", en: "You can put them back from the Trash, or with Undo.") }

    static var holdLive: String { L("video.hold.live", en: "Waiting: Live mode is on") }
    static var holdDecks: String { L("video.hold.decks", en: "Waiting: a deck is playing") }

    // the list
    static var emptyTitle: String { L("video.empty.title", en: "No show videos yet") }
    static var emptyMsg: String { L("video.empty.msg", en: "Right-click any track › Make Show Video… Summit films its light show in real time from in front of the rig, cut to the music, at 120 frames a second. Send it to anyone planning an event.") }
    static var emptyAction: String { L("video.empty.action", en: "Make one for the selected track") }
    static func total(_ n: Int, _ size: String) -> String { n == 1 ? L("video.total1", en: "1 video · {s}", ["s": size]) : L("video.total", en: "{n} videos · {s}", ["n": n, "s": size]) }
    static var folderHelp: String { L("video.folder.help", en: "Open the folder (~/Documents/Summit Show Videos)") }
    static var rowHelp: String { L("video.row.help", en: "Double-click or Space to play · drag to Finder, Mail or Messages · right-click for more") }
    static var rendering: String { L("video.st.rendering", en: "Rendering") }
    static var directing: String { L("video.st.directing", en: "Planning the shots…") }
    static var finishing: String { L("video.st.finishing", en: "Adding the sound…") }
    static var queuedSt: String { L("video.st.queued", en: "Queued") }
    static var pausedSt: String { L("video.st.paused", en: "Paused") }
    static var failedSt: String { L("video.st.failed", en: "Failed") }
    static func etaLeft(_ s: String) -> String { L("video.eta", en: "{t} left", ["t": s]) }
    static func fpsText(_ f: Double) -> String { L("video.fps", en: "{f} frames/s", ["f": String(format: "%.1f", f)]) }
    static func shots(_ n: Int) -> String { L("video.shots", en: "{n} shots", ["n": n]) }
    static var whyTitle: String { L("video.why", en: "How it was made") }

    // the sheet
    static var sheetTitle: String { L("video.sheet.title", en: "Make show video") }
    static var sheetIntro: String { L("video.sheet.intro", en: "The song plays through in real time with its light show, filmed from in front of the rig: a slow push-in through each build, then a hard cut back out, low and wide, on the drop. No people, just the lighting.") }
    static var style: String { L("video.sheet.style", en: "Style") }
    static var length: String { L("video.sheet.length", en: "Length") }
    static var quality: String { L("video.sheet.quality", en: "Quality") }
    static var titles: String { L("video.sheet.titles", en: "Titles (track name, rig, end card)") }
    static var make: String { L("video.sheet.make", en: "Make video") }
    static func estimate(_ time: String, _ size: String) -> String { L("video.sheet.est", en: "About {t} to make · about {s}", ["t": time, "s": size]) }
    static var estimateShort: String { L("video.sheet.estShort", en: "Runs in the background; pauses for Live mode and playing decks, resumes after a quit.") }
    static var estimateWhy: String { L("video.sheet.estWhy", en: "Rendering is offline: every frame gets motion blur, haze and depth of field, so it takes longer than the song. It pauses while Live mode is on or a deck plays, and picks up where it left off after a quit.") }
    static func styleName(_ s: SVPStyle) -> String {
        switch s {
        case .showcase: L("video.style.showcase", en: "Showcase")
        case .minimal: L("video.style.minimal", en: "Minimal")
        }
    }
    static func styleDesc(_ s: SVPStyle) -> String {
        switch s {
        case .showcase: L("video.style.showcase.d", en: "The whole rig, framed from the front: trucks, cranes and slow push-ins, cut on the phrase.")
        case .minimal: L("video.style.minimal.d", en: "Mostly locked-off wide frames: fewer, longer shots joined by dissolves.")
        }
    }
    static func lengthName(_ l: SVPLength) -> String {
        switch l {
        case .full: L("video.len.full", en: "Full track")
        case .s60: L("video.len.60", en: "60 s highlight")
        case .s30: L("video.len.30", en: "30 s highlight")
        }
    }
    static func qualityName(_ q: SVPQuality) -> String { q.label }
    static func qualityDesc(_ q: SVPQuality) -> String {
        let mb = Int(SVPEstimate.mbPerMinute(q).rounded())
        switch q {
        case .p1080_120: return L("video.q.1080_120", en: "Smoothest motion, takes twice as long · {m} MB/min", ["m": mb])
        case .p1080_60: return L("video.q.1080_60", en: "Smooth, quickest to make · {m} MB/min", ["m": mb])
        case .p2160_60: return L("video.q.4k", en: "Sharpest, slow to render · {m} MB/min", ["m": mb])
        }
    }

    /// Overlay text, for the job to keep.
    static func overlayStrings() -> SVPOverlayStrings {
        var s = SVPOverlayStrings()
        s.titleSub = L("video.ov.titleSub", en: "{artist} · Light show · {venue}")
        s.rigSub = L("video.ov.rigSub", en: "{venue} rig")
        s.autoTitle = L("video.ov.auto", en: "Auto-generated by Summit")
        s.autoSub = L("video.ov.autoSub", en: "Cut to the music · {bpm} BPM · {n} shots")
        s.endTitle = "Summit Lighting"
        return s
    }

    static func duration(_ s: Double) -> String {
        let t = Int(s.rounded())
        return t >= 3600 ? String(format: "%d:%02d:%02d", t / 3600, t / 60 % 60, t % 60) : String(format: "%d:%02d", t / 60, t % 60)
    }
    /// "3 h 10 min", "12 min", "40 s".
    static func span(_ s: Double) -> String {
        if s >= 3600 { return L("video.span.h", en: "{h} h {m} min", ["h": Int(s) / 3600, "m": Int(s) / 60 % 60]) }
        if s >= 90 { return L("video.span.m", en: "{m} min", ["m": Int((s / 60).rounded())]) }
        return L("video.span.s", en: "{s} s", ["s": max(1, Int(s.rounded()))])
    }
    static func bytes(_ b: Int64) -> String { ByteCountFormatter.string(fromByteCount: b, countStyle: .file) }
}
