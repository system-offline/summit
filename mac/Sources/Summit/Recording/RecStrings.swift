import Foundation
import SummitUI

/// Recording & Reliability strings (EN/JA). Keys are `rec.*`.
@MainActor
enum RecS {
    private static func t(_ k: String, _ en: String, _ v: [String: CustomStringConvertible] = [:]) -> String {
        L("rec." + k, en: en, v)
    }

    // record button
    static var record: String { t("record", "Rec") }
    static var recordHelp: String { t("recordHelp", "Record the mix (the master output) to a file in Music › Summit Recordings, with an automatic tracklist. To stop, click twice: the first click asks.") }
    static func recordingHelp(_ path: String) -> String { t("recordingHelp", "Recording to {p}. Click to stop and save; it asks first, so one stray click can't end the recording.", ["p": path]) }
    static var stopAsk: String { t("stopAsk", "Stop rec?") }
    static var stopping: String { t("stopping", "Saving…") }
    static func started(_ name: String) -> String { t("started", "Recording “{n}”", ["n": name]) }
    static func saved(_ name: String, _ n: Int, _ dur: String) -> String { t("saved", "Saved “{n}” · {d} · {c} tracks", ["n": name, "d": dur, "c": n]) }
    static func failed(_ e: String) -> String { t("failed", "Recording didn't start: {e}", ["e": e]) }
    static func writeError(_ e: String) -> String { t("writeError", "Recording stopped: {e}. The file so far is kept.", ["e": e]) }
    static var clipping: String { t("clipping", "The recording is clipping: turn the master down") }
    static var show: String { t("show", "Show") }
    static var recordings: String { t("recordings", "Recordings") }
    static var recordingsHelp: String { t("recordingsHelp", "Your recorded sets: tracklists, play back, show in Finder, export") }

    // recordings list
    static var emptyTitle: String { t("emptyTitle", "No recordings yet") }
    static var emptyMessage: String { t("emptyMessage", "Press Rec (top right of Perform) while you mix. Summit saves the master output and writes down which track was playing when, from the faders and crossfader.") }
    static var revealFolder: String { t("revealFolder", "Open folder") }
    static var reveal: String { t("reveal", "Show in Finder") }
    static var play: String { t("play", "Play") }
    static var pause: String { t("pause", "Pause") }
    static var export: String { t("export", "Export tracklist") }
    static var exportText: String { t("exportText", "Text (.txt)") }
    static var exportCue: String { t("exportCue", "CUE sheet (.cue)") }
    static var exportJSON: String { t("exportJSON", "JSON") }
    static var copyText: String { t("copyText", "Copy tracklist") }
    static var copied: String { t("copied", "Tracklist copied") }
    static var decksPlaying: String { t("decksPlaying", "A deck is playing. The recording would play over the mix, so it stays quiet.") }
    static var notTheMixer: String { t("notTheMixer", "Recording Summit's own mix, not the XDJ-AZ's: its faders and EQ aren't in it. To record the mixer, stop and choose its input next to Record in Recordings.") }
    static var noInputPermission: String { t("noInputPermission", "Recording didn't start: macOS doesn't let Summit record from an input. Allow it in System Settings › Privacy & Security › Microphone.") }
    static func exportFailed(_ f: String, _ e: String) -> String { t("exportFailed", "“{f}” wasn't saved: {e}", ["f": f, "e": e]) }
    static func noTracklist(_ n: String) -> String { t("noTracklist", "The tracklist of “{n}” can't be read", ["n": n]) }
    static var noTracks: String { t("noTracks", "No track was heard for 10 seconds or more.") }
    static var recovered: String { t("recovered", "recovered after a crash") }
    static var tracklistWhy: String { t("tracklistWhy", "A track is listed once it was heard (playing, channel fader up, crossfader on its side, master up) for 10 s in all. Its time is when it was first heard; a pause of under a minute doesn't split it.") }
    static var seekHelp: String { t("seekHelp", "Click to jump") }
    static var tracksCount: String { t("tracksCount", "{n} tracks") }

    // settings in the popover
    static var format: String { t("format", "Format") }
    static var source: String { t("source", "Record") }
    static var sourceMaster: String { t("sourceMaster", "Summit's master") }
    static func sourceInput(_ d: String, _ a: Int) -> String { t("sourceInput", "{d} in {a}–{b}", ["d": d, "a": a + 1, "b": a + 2]) }
    static var sourceHelp: String { t("sourceHelp", "Summit's master = the mix Summit makes. With an external mixer (XDJ-AZ), record the mixer's own master/record channels instead.") }
    static var cueToo: String { t("cueToo", "Also record the headphone cue") }
    static var folderLabel: String { t("folder", "Folder") }

    // live mode
    static var live: String { t("live", "LIVE") }
    static var liveMode: String { t("liveMode", "Live mode") }
    static var liveHelp: String { t("liveHelp", "Live mode: pauses library scanning, background analysis and batch stem separation, keeps the Mac awake, and watches the audio device. Turn on before a gig.") }
    static var liveOn: String { t("liveOn", "Live mode on: background work paused, sleep off") }
    static var liveOff: String { t("liveOff", "Live mode off: background work resumed") }
    static var livePaused: String { t("livePaused", "Paused while live") }
    static var liveWhy: String { t("liveWhy", "What Live mode does") }
    static var liveItems: [String] {
        [t("li1", "Library folder watching and scans: paused"),
         t("li2", "Background analysis (BPM, key, waveforms): paused"),
         t("li3b", "Batch stem separation: paused (stems a deck asks for still run)"),
         t("li4", "Display and system sleep: prevented"),
         t("li5", "App Nap and timer coalescing: off (latency-critical)"),
         t("li6", "Audio runs on its own real-time thread, lights on their own thread: a frozen window doesn't stop either")]
    }

    // health
    static var health: String { t("health", "Audio health") }
    static func dropouts(_ n: Int) -> String { t("dropouts", "{n} dropouts", ["n": n]) }
    static var dropoutsLabel: String { t("dropoutsLabel", "Dropouts") }
    static var noDropouts: String { t("noDropouts", "No dropouts") }
    static func deviceLost(_ why: String) -> String { t("deviceLost", "Audio device lost ({w}). Reconnecting; the decks keep their place.", ["w": why]) }
    static func deviceBack(_ dev: String, _ ms: Int) -> String { t("deviceBack", "Audio back on {d} after {ms} ms. Decks kept their place.", ["d": dev, "ms": ms]) }
    static var resetCounters: String { t("resetCounters", "Reset") }
    static var lastRecovery: String { t("lastRecovery", "Last recovery") }
    static var overruns: String { t("overruns", "Slow buffers") }
    static var diagnosticsTitle: String { t("diagnostics", "Diagnostics") }
    static var diagnosticsHelp: String { t("diagnosticsHelp", "Stress tests for audio and lighting recovery. Disabled while Live mode is on or a deck is playing.") }
    static var diagnosticsBlocked: String { t("diagnosticsBlocked", "Pause all decks and turn off Live mode to run stress tests.") }
    static var safetyTest: String { t("safetyTest", "Test: freeze the window for 5 s") }
    static var safetyTestHelp: String { t("safetyTestHelp", "Freezes this window for 5 seconds (as a hung UI would) and measures whether audio and lights kept going.") }
    static var deviceTest: String { t("deviceTest", "Test: drop the audio device") }
    static var deviceTestHelp: String { t("deviceTestHelp", "Simulates the sound card going away and measures how fast audio comes back.") }

    // crash recovery
    enum RestoredLights { case off, on, noOutput }
    static func restored(quit: Bool, lights: RestoredLights) -> String {
        let head = quit ? t("restoredQuit", "Welcome back.") : t("restoredCrash", "Summit quit unexpectedly.")
        let tail = switch lights {
        case .off: t("restoredDecks", "Decks and cues are back where they were.")
        case .on: t("restoredAll", "Decks, cues and lights are back where they were.")
        case .noOutput: t("restoredNoOutput", "Decks and cues are back, but no lights are connected: choose the output again in Lighting.")
        }
        return head + " " + tail
    }
    static var restoreCrashed: String { t("restoreCrashed", "Summit closed while it brought your decks back, so it started without them.") }
    static var restoreAgain: String { t("restoreAgain", "Try again") }
    static var resume: String { t("resume", "Resume playing") }
    static func repaired(_ n: Int) -> String { t("repaired", "{n} interrupted recording(s) finished and saved", ["n": n]) }
}
