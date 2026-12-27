import Foundation
import PerformEngine
import SummitUI

/// Perform's strings (English / Japanese). Perform never had Japanese in the web UI; these use the usual DJ terms
/// (キュー, ホットキュー, クロスフェーダー, キーロック, シンク …). Keys are `perform.*`.
@MainActor
enum PerfS {
    private static func t(_ k: String, _ en: String, _ v: [String: CustomStringConvertible] = [:]) -> String {
        L("perform." + k, en: en, v)
    }
    static func deck(_ d: Int) -> String { performDeckLetter(d) }

    // MARK: header / engine
    static var pageHint: String { t("hint2", "Drag tracks onto a deck or a playlist") }
    static var pageHintHelp: String { t("hint", "Drag tracks from the list onto a deck to load them, onto a playlist on the left to add them, or onto “New playlist” to start one. Hover over anything to see what it does.") }
    static var stopAudio: String { t("stopAudio", "Stop audio") }
    static var startAudio: String { t("startAudio", "Start audio") }
    static var stopAudioHelp: String { t("stopAudioHelp", "Stop audio: lets go of the sound card and empties the decks (Undo brings them back). While a deck plays it asks first") }
    static var startAudioHelp: String { t("startAudioHelp", "Start the audio engine on the system output (headphones)") }
    static var audioStopped: String { t("audioStopped", "Audio stopped; the decks were emptied") }
    static var audioOffStatus: String { t("audioOffStatus", "Audio off: press Start audio") }
    static var audioOffHint: String { t("audioOffHint", "Audio is off: press Start audio first") }
    static var audioOffLane: String { t("audioOffLane", "Audio is off. Press Start audio (top right).") }
    static var noSoundCard: String { t("noSoundCard", "No sound card (silent)") }
    static var loadShort: String { t("loadShort", "load") }
    static func outputHelp(_ dev: String, _ rate: Int, _ buf: Int?, _ load: Float, _ max: Float) -> String {
        t("outputHelp2", "Output: {dev} · {rate} kHz · buffer {buf} frames · audio thread busy {load}% (worst lately {max}%). Click to choose the output. On System default it follows the Mac: plug in headphones or connect AirPods and it switches.",
          ["dev": dev, "rate": rate > 0 ? String(format: "%.1f", Double(rate) / 1000) : "—", "buf": buf.map(String.init) ?? "—",
           "load": Int((load * 100).rounded()), "max": Int((max * 100).rounded())])
    }
    /// The engine reports a missing device as nil, "" or the literal "null" (null output): all mean no sound output.
    static func deviceName(_ d: String?) -> String? {
        guard let d = d?.trimmingCharacters(in: .whitespaces), !d.isEmpty, d.lowercased() != "null" else { return nil }
        return d
    }
    static var noSoundOutput: String { t("noSoundOutput", "No sound output") }
    static func engineFailed(_ e: String) -> String { t("engineFailed", "The audio engine didn't start: {e}. Check System Settings › Sound, then press Start audio.", ["e": e]) }
    static func noOutput(_ e: String) -> String {
        // [stall] The engine: "X is taking long to open" (output.rs, SLOW): it goes on trying by itself.
        e.contains("taking long to open") ? t("outputSlow", "{e}. The decks run without sound until it answers. To go on now, pick another output at the top.", ["e": e])
            : t("noOutput", "No sound card: {e}. Decks play silently. Check System Settings › Sound, then Stop audio and Start audio.", ["e": e])
    }
    static var dismiss: String { t("dismiss", "Dismiss") }
    static var noController: String { t("noController", "No controller") }
    static var controllerButtonHelp: String { t("controllerButtonHelp", "Show or hide the controller panel (Hercules DJControl MIX: connection, pairing, what each button did)") }
    static var showPlaylists: String { t("showPlaylists", "Playlists") }
    static var hidePlaylists: String { t("hidePlaylists", "Playlists") }
    static var sidebarHelp: String { t("sidebarHelp", "Show or hide the playlists") }

    // MARK: errors, refusals
    /// [swperf] `free`: a deck on screen that isn't playing, if any.
    static func deckPlaying(_ d: Int, free: Int?) -> String {
        guard let free else { return t("deckPlayingAll", "Deck {d} is playing, and so is every other deck. Pause one, then load onto it.", ["d": deck(d)]) }
        return t("deckPlaying", "Deck {d} is playing. Pause it first, or load onto deck {o}.", ["d": deck(d), "o": deck(free)])
    }
    static var bothPlaying: String { t("allPlaying", "Every deck is playing. Pause one, then load onto it.") }
    static func ejectPlaying(_ d: Int) -> String { t("ejectPlaying", "Deck {d} is playing. Pause it first, then eject.", ["d": deck(d)]) }
    static var stopAudioSure: String { t("stopAudioSure", "Stop the music?") }
    static var audioStoppedRec: String { t("audioStoppedRec", "Audio stopped, decks emptied; the recording goes to Recordings") }
    static var stopAudioRec: String { t("stopAudioRec", "Stop audio + REC?") }
    static var stopAudioAsk: String { t("stopAudioAsk", "A deck is playing. Stop all sound?") }
    static var stopAudioAskRec: String { t("stopAudioAskRec", "Stop all sound and end the recording?") }
    static var stopAudioSureHelp: String { t("stopAudioSureHelp", "A deck is playing. Press again to stop all sound; wait a moment and nothing happens") }
    static func memoryDeleted(_ at: String) -> String { t("memoryDeleted", "Memory cue at {at} deleted", ["at": at]) }
    static func damaged(_ title: String, _ d: Int, _ secs: Double) -> String {
        t("damaged", "“{t}” on deck {d} is a damaged file: {s} s of it can't be played", ["t": title, "d": deck(d), "s": String(format: secs < 10 ? "%.1f" : "%.0f", max(secs, 0.1))])
    }
    static func loadFailed(_ title: String, _ d: Int, _ why: String) -> String { t("loadFailed", "Couldn't load “{t}” onto deck {d}. {why}", ["t": title, "d": deck(d), "why": why]) }
    static func fileMissing(_ p: String) -> String { t("fileMissing", "The file isn't where Summit last saw it ({p}). Reconnect the drive, or rescan the library.", ["p": p]) }
    static var notInLibrary: String { t("notInLibrary", "This track isn't in Summit's library any more.") }
    static var libraryLoading: String { t("libraryLoading", "Summit is still loading the library; try again in a moment.") }
    static func engineSays(_ e: String) -> String { t("engineSays", "The audio engine said: {e}", ["e": e]) }
    static var couldNotDecode: String { t("couldNotDecode", "the file couldn't be decoded") }
    static var commandRefused: String { t("commandRefused", "The audio engine refused that (it may be restarting).") }
    static func cuesNotSaved(_ e: String) -> String { t("cuesNotSaved", "Cue points weren't saved: {e}", ["e": e]) }
    static func midiConnectFailed(_ n: String) -> String { t("midiFail", "Couldn't open {n}: is it on and paired?", ["n": n]) }
    static var stillLoading: String { t("stillLoading", "Still loading…") }
    static var didntLoad: String { t("didntLoad", "This track didn't load") }
    static var loadFirst: String { t("loadFirst", "Load a track onto this deck first") }
    static func wouldntPlay(_ e: String) -> String { t("wouldntPlay", "This file wouldn't play: {e}. Try another copy of the track.", ["e": e]) }

    // MARK: toasts
    static func loaded(_ title: String, _ d: Int, replaced: String) -> String { t("loaded", "Loaded “{t}” onto deck {d} (replacing “{r}”)", ["t": title, "d": deck(d), "r": replaced]) }
    static func loadedElsewhere(_ title: String, _ d: Int) -> String { t("loadedElsewhere", "Loaded “{t}” onto deck {d}", ["t": title, "d": deck(d)]) }
    static func ejected(_ title: String, _ d: Int) -> String { t("ejected", "Ejected “{t}” from deck {d}", ["t": title, "d": deck(d)]) }
    static func undoDeckChanged(_ d: Int) -> String { t("undoDeckChanged", "Nothing undone: deck {d} has another track now", ["d": deck(d)]) }
    static func undoPadChanged(_ n: String) -> String { t("undoPadChanged", "Nothing undone: hot cue {n} or its track has changed since", ["n": n]) }
    static func hotcueCleared(_ n: String) -> String { t("hotcueCleared", "Hot cue {n} cleared", ["n": n]) }
    static func createdPlaylist(_ n: Int) -> String { t("createdPlaylist", "New playlist with {n} tracks: type its name", ["n": n]) }
    static var alreadyLiked: String { t("alreadyLiked", "Already liked") }
    static func likedN(_ n: Int) -> String { t("likedN", "Liked {n} tracks", ["n": n]) }

    // MARK: deck
    static var emptyDeck: String { t("emptyDeck", "Empty deck") }
    static var emptyDeckHint: String { t("emptyDeckHint", "Drag a track here or double-click one") }
    static var emptyDeckHintShort: String { t("emptyDeckHintShort", "Drag a track here") }   // [uilint] narrow decks
    static var untitled: String { t("untitled", "Untitled") }
    static var loading: String { t("loading", "Loading…") }
    static var dragDeckHelp: String { t("dragDeckHelp", "Drag this track onto a playlist, or onto the other deck") }
    static var bpmHelp: String { t("bpmHelp", "BPM at the current tempo (green when synced)") }
    static func orig(_ b: String) -> String { t("orig", "orig {b}", ["b": b]) }
    static var noBPM: String { t("noBPM", "no BPM") }
    static var keyLabel: String { t("keyLabel", "KEY") }
    static var keyHelp: String { t("keyHelp", "Key (Camelot). Neighbors on the wheel mix cleanly: the same number, or one up or down with the same letter") }
    static func keyShiftHelp(_ n: Int) -> String { t("keyShift", "Key lock is off: the tempo change moves the key {n} semitones", ["n": String(format: "%+d", n)]) }
    static func keyMovedHelp(_ n: Int) -> String { t("keyMoved", "Shifted by {n} semitones (KEY SHIFT or key sync)", ["n": String(format: "%+d", n)]) }
    static var ejectHelp: String { t("ejectHelp", "Eject this track (Undo puts it back where it was). A playing deck has to be paused first") }
    static var elapsedHelp: String { t("elapsedHelp", "Time played") }
    static var remainingHelp: String { t("remainingHelp", "Time left at the current tempo (turns red in the last 30 seconds)") }
    static var tempoReadoutHelp: String { t("tempoReadoutHelp", "Tempo change") }
    static func looping(_ b: Double) -> String { t("looping", "Looping {n} beats", ["n": b == b.rounded() ? String(Int(b)) : String(b)]) }
    static var synced: String { t("synced", "Synced") }
    static var cueTitle: String { t("cue", "CUE") }
    static var cueHelp: String { t("cueHelp", "Cue: stopped → sets the cue point here (or jumps back to it); hold at the cue point to preview; while playing → back to the cue point and stop. Controller: CUE") }
    static var playHelp: String { t("playHelp", "Play / pause. Controller: ▶‖") }
    static var syncTitle: String { t("sync", "SYNC") }
    // [sync] Static / Dynamic grid toggle
    static var gridStatic: String { t("gridStatic", "STATIC") }
    static var gridDynamic: String { t("gridDynamic", "DYNAMIC") }
    static var gridHelp: String { t("gridHelp", "Grid: STATIC = one tempo for the whole track; DYNAMIC = follows the track's tempo changes beat by beat. Sync, loops, beat jumps and quantize use the one shown. Click to switch; the track remembers it.") }
    static var gridUnsureHelp: String { t("gridUnsure", "The dynamic grid is unsure here (few clear hits): sync holds the tempo and corrects gently.") }
    /// [onebar] The deck's grid was not confirmed (`PerformModel.gridCheck`).
    static func gridNotChecked(_ why: String) -> String {
        let r: String
        switch why {
        case "tempo": r = t("gridCheckTempo", "the measured tempo and the known BPM disagree; the measured one is playing")
        case "octave": r = t("gridCheckOctave", "the analysis counts at double or half the known BPM; the beats play at the known BPM")
        case "no_beat1": r = t("gridCheckNone", "only the BPM is known, so the beats simply start at 0:00")
        default: r = t("gridCheckUnsure", "few clear beats to measure")
        }
        return t("gridCheckHead", "Grid not checked") + ": " + r + ". " + t("gridCheckDo", "File › Beat 1 Checks settles it in a few seconds.")
    }
    // [beatlab] conf = share of the track's beats within 10 ms of the one-tempo grid
    static func gridStaticPoor(_ conf: Double, showing: Bool) -> String {
        let c = String(format: "%.2f", conf)
        return showing
            ? t("gridStaticPoor", "Static grid fits poorly (confidence {c}): this track's tempo moves, so one tempo drifts off its beats. Click for DYNAMIC, which follows them.", ["c": c])
            : t("gridStaticPoorOther", "Static grid fits poorly (confidence {c}): this track's tempo moves, so DYNAMIC is the better choice here.", ["c": c])
    }
    static var gridNoDynamic: String { t("gridNoDynamic", "This track has no dynamic grid yet: it appears once Summit has analyzed the track's tempo changes") }
    static var syncHelp: String { syncHelp(beat: AudioOutputModel.shared.syncBeat) }
    static func syncHelp(beat: Bool) -> String {
        beat ? t("syncHelpBeat", "Sync: matches this deck's tempo and beats to the master. Press again to leave sync. While synced, the master's tempo fader leads. Settings › Perform screen › Sync matches. Controller: SYNC")
             : t("syncHelpTempo", "Sync: matches this deck's tempo to the master. It does not move the track. Press again to leave sync. While synced, the master's tempo fader leads. Settings › Perform screen › Sync matches. Controller: SYNC")
    }
    static var syncNoBPM: String { t("syncNoBPM", "This track has no BPM to sync with") }
    static func masterStands(_ playing: Int) -> String { t("masterStands", "Deck {d} is playing: start this deck to make it the MASTER", ["d": deck(playing)]) }
    static var syncOtherEmpty: String { t("syncOtherEmpty", "Load a track on the other deck to sync to") }
    static var syncOtherNoBPM: String { t("syncOtherNoBPM", "The other deck's track has no BPM") }
    static var pflHelp: String { t("pflHelp", "Cue in phones: hear this deck in your headphones before the crowd does. Controller: the headphone button") }
    static var keylockTitle: String { t("keylock", "KEY LOCK") }
    static var keylockHelp: String { t("keylockHelp", "Key lock: change the tempo without changing the pitch. Controller: SHIFT + SYNC") }
    static var rangeTitle: String { t("rangeTitle", "RANGE") }
    static var hotCuesTitle: String { t("hotCuesTitle", "HOT CUES") }
    static var rangeHelp: String { t("rangeHelp", "Tempo fader range") }
    static var moreHelp: String { t("moreHelp", "Show hot cues and loops") }
    static var lessHelp: String { t("lessHelp", "Hide hot cues and loops") }
    static var tempoTitle: String { t("tempo", "TEMPO") }
    static func tempoHelp(_ range: Int) -> String {
        let r = range >= 100 ? "WIDE (±100%)" : "±\(range)%"
        return t("tempoHelp2", "Tempo fader ({r}): down = faster, like a CDJ. Drag or scroll; double-click resets. Controller: the pitch fader", ["r": r])
    }
    static var tempoResetTitle: String { t("tempoReset", "RST") }
    static var tempoResetHelp: String { t("tempoResetHelp", "Tempo reset: returns tempo to 0% (original BPM) and turns off sync. Drag the tempo fader back through 0% to pick up again.") }
    static var loopTitle: String { t("loopTitle", "LOOP") }
    static func loopHelp(_ n: Int) -> String { t("loopHelp", "Loop {n} beats (snapped to the beat when Quantize is on; click again to leave). Right-click for Active Loop. Controller: pads in Loop mode", ["n": n]) }
    static var loopHalveTitle: String { t("loopHalve", "½×") }
    static var loopDoubleTitle: String { t("loopDouble", "2×") }
    static var loopHalveHelp: String { t("loopHalveHelp", "Halve the active loop length (½×). Controller: LOOP ½× / CUE/LOOP CALL ◄") }
    static var loopDoubleHelp: String { t("loopDoubleHelp", "Double the active loop length (2×). Controller: LOOP 2× / CUE/LOOP CALL ►") }
    static var activeLoopSet: String { t("activeLoopSet", "Set as Active Loop") }
    static var activeLoopClear: String { t("activeLoopClear", "Clear Active Loop") }
    static var exitTitle: String { t("exit", "EXIT") }
    static func loopExitKey(_ beats: String) -> String { t("loopExitKey", "LOOP {n} · EXIT", ["n": beats]) }
    static var loopExitHelp: String { t("loopExitHelp", "Leave the loop. Right-click to set or clear Active Loop. Controller: RELOOP/EXIT") }
    static var noLoop: String { t("noLoop", "No loop is playing") }
    static var loopNoBPM: String { t("loopNoBPM", "Loops are counted in beats: this track has no BPM") }
    static func padSetHelp(_ n: String, _ at: String) -> String { t("padSet", "Hot cue {n} at {at}: jump and play (or hold to gate-play while paused). Shift-click or right-click to clear. Controller: pad {n} in Hot Cue mode", ["n": n, "at": at]) }
    static func padEmptyHelp(_ n: String) -> String { t("padEmpty", "Hot cue {n}: click to save this spot. Controller: pad {n} in Hot Cue mode", ["n": n]) }
    static func clearPad(_ n: String) -> String { t("clearPad", "Clear hot cue {n}", ["n": n]) }
    static var clearPadHelp: String { t("clearPadHelp", "Clear this hot cue (Undo brings it back)") }
    static func padA11y(_ n: String) -> String { t("padA11y", "Hot cue {n}", ["n": n]) }
    static var overviewHelp: String { t("overviewHelp", "Whole track: click to jump (on the beat while playing), drag to scrub. Colored flags are hot cues, the yellow triangle is the cue point.") }
    static var zoomHelp: String { t("zoomHelp", "Click to jump there (on the beat while playing), drag to scrub, scroll to zoom. Controller: jog wheel") }
    static var zoomIn: String { t("zoomIn", "Zoom in") }
    static var zoomOut: String { t("zoomOut", "Zoom out") }
    static func dropToLoad(_ d: Int) -> String { t("dropToLoad", "DROP TO LOAD ON DECK {d}", ["d": deck(d)]) }

    // MARK: mixer
    static var hi: String { t("hi", "HI") }
    static var mid: String { t("mid", "MID") }
    static var low: String { t("low", "LOW") }
    static var filter: String { t("filter", "FILTER") }
    static func eqHelp(_ b: EQBand, _ d: Int) -> String {
        switch b {
        case .high: return t("eqHi", "Deck {d} highs (hats, air): drag or scroll; double-click = flat; right-click: DJ EQ (cuts to −26 dB) or isolator (cuts to silence)", ["d": deck(d)])
        case .mid: return t("eqMid", "Deck {d} mids (vocals, synths): drag or scroll; double-click = flat; right-click: DJ EQ (cuts to −26 dB) or isolator (cuts to silence)", ["d": deck(d)])
        case .low: return t("eqLow", "Deck {d} lows (kick, bass): drag or scroll; double-click = flat; right-click: DJ EQ (cuts to −26 dB) or isolator (cuts to silence). Controller: LOW knob", ["d": deck(d)])
        }
    }
    nonisolated static func eqDB(_ v: Double) -> String { eqDB(v, isolator: true) }
    /// The engine's gain at this knob position (dsp.rs `eq_gain_in`).
    nonisolated static func eqDB(_ v: Double, isolator: Bool) -> String {
        if isolator, v < 0.02 { return "kill" }
        if abs(v - 0.5) < 0.01 { return "0 dB" }
        let db = v >= 0.5 ? 6 * (v - 0.5) / 0.5 : isolator ? 40 * log10(2 * v) : -26 * (0.5 - max(v, 0)) / 0.5
        return String(format: db < 0 ? "−%.0f dB" : "+%.1f dB", abs(db))
    }
    static func filterHelp(_ d: Int) -> String { t("filterHelp", "Deck {d} filter: left = low-pass, right = high-pass, middle = off. Click its name for resonance, width and drive. Controller: FILTER knob", ["d": deck(d)]) }
    static var trim: String { t("trim", "Trim") }
    static func trimHelp(_ d: Int) -> String { t("trimHelp", "Deck {d} gain (−∞ to +9 dB): chosen automatically so every track is equally loud. Drag to change it for this track; double-click goes back to automatic. Controller: TRIM or GAIN knob", ["d": deck(d)]) }
    /// The trim's help for a track whose automatic gain goes past what its peaks allow.
    static func trimHelp(_ d: Int, lean: Double) -> String {
        lean < 0.05 ? trimHelp(d) : trimHelp(d) + "\n" + t("trimLean", "This track is dynamic: {n} dB of its gain leans on the limiter, which takes its loudest peaks.", ["n": String(format: "%.1f", lean)])
    }
    /// Matches perform/engine/src/dsp.rs `trim_from_knob`: 0 → −60 dB (mute), 0.5 → 0 dB, 1 → +9 dB.
    nonisolated static func trimFromKnob(_ v: Double) -> Double {
        let x = min(max(v, 0), 1)
        if x >= 0.5 { return (x - 0.5) * 18.0 }
        if x >= 0.1 { return -36.0 * (0.5 - x) / 0.4 }
        return -36.0 - 24.0 * (0.1 - x) / 0.1
    }
    /// Inverse of `trimFromKnob`: dB → knob 0...1.
    nonisolated static func trimToKnob(_ db: Double) -> Double {
        if !db.isFinite && db < 0 || db <= -60.0 { return 0.0 }
        if db >= 0.0 { return min(max(0.5 + db / 18.0, 0.5), 1.0) }
        if db >= -36.0 { return min(max(0.5 + (db / 36.0) * 0.4, 0.1), 0.5) }
        return min(max(0.1 * (1.0 - (-36.0 - db) / 24.0), 0.0), 0.1)
    }
    /// The track's whole gain: the automatic part plus the knob's (or −∞ at bottom).
    nonisolated static func trimReadout(autoDb: Double, knob: Double) -> String {
        if knob <= 0.005 { return "−∞" }
        return gainDB(autoDb + trimFromKnob(knob))
    }
    /// The track's whole gain: the automatic part plus the knob's.
    nonisolated static func gainDB(_ db: Double) -> String {
        let r = (db * 10).rounded() / 10
        return r == 0 ? "0 dB" : String(format: r < 0 ? "−%.1f dB" : "+%.1f dB", abs(r))
    }
    static var filterSound: String { t("filterSound", "FILTER SOUND") }
    static var filterSoundHelp: String { t("filterSoundHelp", "For every deck's FILTER knob and the color filter.") }
    static var resonance: String { t("resonance", "Resonance") }
    static var resonanceHelp: String { t("resonanceHelp", "How much the filter sings at its edge") }
    static var width: String { t("filterWidth", "Width") }
    static var widthHelp: String { t("filterWidthHelp", "All the way up: a plain low-pass or high-pass. Lower: only a band around the edge is left") }
    static var drive: String { t("filterDrive", "Drive") }
    static var driveHelp: String { t("filterDriveHelp", "Warm distortion while the filter is on") }
    static var filterReset: String { t("filterReset", "Reset") }
    static func filterCharacter(_ c: String) -> String {
        switch c {
        case "smooth": return t("fcSmooth", "SMOOTH")
        case "warm": return t("fcWarm", "WARM")
        case "acid": return t("fcAcid", "ACID")
        default: return t("fcClassic", "CLASSIC")
        }
    }
    static func filterCharacterHelp(_ c: String) -> String {
        switch c {
        case "smooth": return t("fcSmoothHelp", "Closes softly and nothing sings. Good for long, quiet blends")
        case "warm": return t("fcWarmHelp", "A gentle slope with a little drive: more of the music stays through the sweep. Good when the filter sounds thin")
        case "acid": return t("fcAcidHelp", "A strong resonance with growl. Good for build-ups you want people to notice")
        default: return t("fcClassicHelp", "The steep filter as it always was. Good for clean cuts")
        }
    }
    static var filterOff: String { t("filterOff", "off") }
    nonisolated static func filterText(_ v: Double, off: String = "off") -> String {
        if abs(v - 0.5) < 0.02 { return off }
        return v < 0.5 ? String(format: "LP %.0f%%", (0.5 - v) * 200) : String(format: "HP %.0f%%", (v - 0.5) * 200)
    }
    static func volumeHelp(_ d: Int) -> String { t("volumeHelp", "Deck {d} volume: drag or scroll; double-click resets to unity (100%); right-click for fader curve. Controller: deck {d} channel fader", ["d": deck(d)]) }
    static func xfAssignHelp(_ d: Int) -> String { t("xfAssignHelp", "Crossfader assign for deck {d}: A = left side, T = thru (bypasses crossfader), B = right side. Controller: crossfader assign switch", ["d": deck(d)]) }
    static func channelMeterHelp(_ d: Int) -> String { t("channelMeterHelp", "Deck {d} level (pre-fader, post-Trim/EQ/Filter/Color FX). Click CLIP LED to clear", ["d": deck(d)]) }
    static var masterMeterHelp: String { t("masterMeterHelp", "Master level (what the crowd would hear). Click CLIP LED to clear") }
    static var cueMeterHelp: String { t("cueMeterHelp", "Cue level (what you hear in phones from cued decks)") }
    static var cueShort: String { t("cueShort2", "CUE") }
    static var mixShort: String { t("mixShort", "MIX") }
    static var crossfaderHelp: String { t("crossfaderHelp", "Crossfader: left = side A, right = side B, middle = both. Double-click centers it; right-click for curve, reverse, or thru. Controller: crossfader") }
    static func crossfaderText(_ v: Double) -> String {
        let a = performDeckLetter(0), b = performDeckLetter(1)
        if abs(v - 0.5) < 0.02 { return "\(a) + \(b)" }
        return v < 0.5 ? String(format: "%@ %.0f%%", a, (0.5 - v) * 200) : String(format: "%@ %.0f%%", b, (v - 0.5) * 200)
    }
    static var master: String { t("master", "MASTER") }
    static var phones: String { t("phones", "PHONES") }
    static var cueMix: String { t("cueMix", "CUE MIX") }
    static var masterCue: String { t("masterCue", "M.CUE") }
    static var masterCueHelp: String { t("masterCueHelp", "Master cue: route the pre-volume master bus into your headphone cue. Controller: MASTER CUE") }
    static var masterHelp: String { t("masterHelp", "Master volume (speakers / recording; headphone master stays at full level). Controller: MASTER") }
    static var phonesHelp: String { t("phonesHelp", "Headphone volume. Controller: headphone volume knob") }
    static var cueMixHelp: String { t("cueMixHelp", "Cue mix: balances cue and master in your headphones (works in both Blend and Split Mono). Controller: MIXING knob") }
    nonisolated static func cueMixText(_ v: Double) -> String { String(format: "%.0f/%.0f", (1 - v) * 100, v * 100) }
    static var phonesMode: String { t("phonesMode", "PHONES") }
    static var blend: String { t("blend", "Blend") }
    static var split: String { t("split", "Split") }
    static var modeHelp: String { t("modeHelp", "Headphones: Blend mixes cue and master (constant-power); Split puts cue in your left ear and master in your right (balanced by Cue mix). Controller: SHIFT + headphone button") }

    // MARK: browser
    static var colTitle: String { t("colTitle", "Title") }
    static var colArtist: String { t("colArtist", "Artist") }
    static var colKey: String { t("colKey", "Key") }
    static var colGenre: String { t("colGenre", "Genre") }
    static var colTime: String { t("colTime", "Time") }
    static var colLoad: String { t("colLoad", "Load") }
    static func loadOnHelp(_ d: Int) -> String { t("loadOnHelp", "Load onto deck {d}", ["d": deck(d)]) }
    static func loadOn(_ d: Int) -> String { loadOnHelp(d) }
    static func dragGhost(_ n: Int, _ title: String) -> String { t("dragGhost", "{n} tracks · {t} and {m} more", ["n": n, "t": title, "m": n - 1]) }
    static var allTracks: String { t("allTracks", "All tracks") }
    static var liked: String { t("liked", "Liked") }
    static var searchShort: String { t("searchShort", "Search") }   // [fixperf] narrow browser
    static var searchPrompt: String { t("search", "Search title, artist, genre") }
    static var matchesTitle: String { t("matches", "Matches") }
    static var matchesHelp: String { t("matchesHelp", "Show only tracks that fit the deck you're hearing (BPM within 6%, key the same or a neighbor)") }
    static var matchesNoDeck: String { t("matchesNoDeck", "Load a track onto a deck first: Matches compares with it") }
    static func greenFits(_ d: Int) -> String { t("greenFits", "Green = fits deck {d}", ["d": deck(d)]) }
    static func refDetail(_ bpm: Double?, _ key: String?) -> String {
        t("refDetail", "(BPM {b} ±6%, key {k} or a neighbor)", ["b": bpm.map { String(format: "%.1f", $0) } ?? "—", "k": key ?? "—"])
    }
    static var matchRowHelp: String { t("matchRowHelp", "Green BPM / key fit the deck you're hearing; a green row fits both") }
    static func nSelected(_ n: Int) -> String { t("nSelected", "{n} selected: drag them together", ["n": n]) }
    static var newFromThese: String { t("newFromThese", "New playlist") }
    static var clear: String { t("clear", "Clear") }
    static func nTracks(_ n: Int) -> String { t("nTracks", "{n} tracks", ["n": n.formatted(.number.grouping(.automatic))]) }
    static var dragReorder: String { t("dragReorder", "drag rows to reorder") }
    static var sortToReorder: String { t("sortToReorder", "sort by # to reorder") }
    static var readOnly: String { t("readOnly", "read-only") }
    static var footerHint: String { t("footerHint", "Click to pick · ⌘/Shift-click for several · double-click or Return to load") }
    static var footerHintShort: String { t("footerHintShort", "Double-click to load") }   // [uilint] narrow browsers
    static var noMatchTitle: String { t("noMatchTitle", "No match") }
    static func noMatch(_ q: String, _ src: String) -> String { t("noMatch", "No tracks match “{q}” in {s}.", ["q": q, "s": src]) }
    static var searchAll: String { t("searchAll", "Search all tracks") }
    static var noFitsTitle: String { t("noFitsTitle", "Nothing fits") }
    static var noFits: String { t("noFits", "No track here fits the deck you're hearing. Turn off Matches to see everything.") }
    static var matchesOff: String { t("matchesOff", "Turn off Matches") }
    static var emptyPlaylistTitle: String { t("emptyPlaylistTitle", "Empty playlist") }
    static var emptyPlaylist: String { t("emptyPlaylist", "Drag tracks here from All tracks, or onto this playlist on the left.") }
    static var noLikedTitle: String { t("noLikedTitle", "No liked tracks") }
    static var noLiked: String { t("noLiked", "Drag tracks onto ♥ Liked on the left.") }
    static var nothingHere: String { t("nothingHere", "Nothing here.") }
    static var newPlaylistDots: String { t("newPlaylistDots", "New playlist…") }
    static var addToPlaylist: String { t("addTo", "Add to playlist") }
    static func newFromSelection(_ n: Int) -> String { t("newFromSel", "New playlist from {n} tracks", ["n": n]) }
    static var like: String { t("like", "Like") }
    static var unlike: String { t("unlike", "Unlike") }
    static func removeFrom(_ p: String) -> String { t("removeFrom", "Remove from “{p}”", ["p": p]) }

    // MARK: sidebar
    static var playlistsTitle: String { t("playlistsTitle", "PLAYLISTS") }
    static var newPlaylist: String { t("newPlaylist", "New playlist") }
    static var newPlaylistName: String { t("newPlaylistName", "New playlist") }
    static var newPlaylistHelp: String { t("newPlaylistHelp", "New playlist (with the selected tracks, if any)") }
    static var newPlaylistDropHelp: String { t("newPlaylistDropHelp", "Click for a new playlist, or drop tracks here to start one with them") }
    static var allTracksHelp: String { t("allTracksHelp", "Every track in Summit") }
    static var likedHelp: String { t("likedHelp", "Your liked tracks; drop tracks here to like them") }
    static var rekordboxRO: String { t("rekordboxRO", "REKORDBOX (READ-ONLY)") }
    static var folderHelp: String { t("folderHelp", "Open or close this folder") }
    static var emptyFolder: String { t("emptyFolder", "Empty folder") }
    static var mirrorHelp: String { t("mirrorHelp", "Follows rekordbox: read-only here") }
    static var playlistRowHelp: String { t("playlistRowHelp", "Click to open · drop tracks to add · double-click to rename · × to delete (Undo brings it back)") }
    static var deletePlaylistHelp: String { t("deletePlaylist", "Delete this playlist (Undo brings it back)") }
    static var open: String { t("open", "Open") }
    static var rename: String { t("rename", "Rename") }
    static var delete: String { t("delete", "Delete") }

    // MARK: controller panel
    // [xdjaz] XDJ-AZ, 4 decks, slip / memory cues / instant doubles
    static var selectToLoad: String { t("selectToLoad", "Select a track in the list, then press LOAD") }
    static var endOfList: String { t("endOfList", "No next track: this is the end of the list") }
    static func doubled(_ from: Int, _ to: Int) -> String {
        t("doubled", "Deck {to} now plays deck {from}'s track, in step", ["from": deck(from), "to": deck(to)])
    }
    static func deckStillPlaying(_ d: Int, _ n: Int) -> String { "Deck \(performDeckLetter(d)) is playing: stop it before going to \(n) decks" }
    static var decksHelp: String { t("decksHelp", "Show 2 or 4 decks. Decks 3 and 4 sit under 1 and 2; on the mixer, deck 3 is on the left side of the crossfader and deck 4 on the right.") }
    static var slipTitle: String { t("slipTitle", "SLIP") }
    static var slipHelp: String { t("slipHelp", "Slip: scratch, loop, reverse or pause, and when you let go the track carries on where it would have been") }
    static var quantizeTitle: String { t("quantizeTitle", "Q") }
    static var quantizeHelp: String { t("quantizeHelp", "Quantize: hot cues, memory cues and loop points snap to the nearest beat") }
    static var masterTitle: String { t("masterTitle", "MASTER") }
    static var masterDeckHelp: String { t("masterDeckHelp", "Tempo master: synced decks follow this deck's tempo. Without one, the playing deck leads.") }
    static var memoryTitle: String { t("memoryTitle", "MEM") }
    static var memoryHelp: String { t("memoryHelp", "Memory cue: store the cue point (or here, while playing). ◀ ▶ call the previous / next one and stop there. Right-click a memory cue to delete it.") }
    static func memoryCount(_ n: Int) -> String { t("memoryCount", "{n} saved", ["n": n]) }
    static func deleteMemory(_ at: String) -> String { t("deleteMemory", "Delete memory cue at {at}", ["at": at]) }
    static func doubleFrom(_ from: Int) -> String { t("doubleFrom", "Instant double from deck {d}", ["d": deck(from)]) }
    static var azTitle: String { t("azTitle", "XDJ-AZ") }
    static var azSearching: String { t("azSearching", "Not found. On the unit: SOURCE › SOFTWARE CONTROL, USB-C to this Mac.") }
    static var azLive: String { t("azLive", "Connected: screens, lights and audio are Summit's") }
    static var azNotLive: String { t("azNotLive", "Found, waiting for the unit to answer (SOFTWARE CONTROL)") }
    static func azAudio(_ on: Bool) -> String { on ? t("azAudioOn", "Audio: each deck on its own AZ channel (external mixer)") : t("azAudioOff", "Audio: this Mac's output") }
    static func azTiming(_ hz: Double, _ jitter: Double) -> String { t("azTiming", "Screen updates {hz}/s · jitter {j} ms", ["hz": Int(hz.rounded()), "j": String(format: "%.1f", jitter)]) }
    static var azCheckHelp: String { t("azCheckHelp", "Controller check: press any control on the unit and see what it did here") }
    static var azRelease: String { t("azRelease", "Release") }
    static var azUse: String { t("azUse", "Use XDJ-AZ") }

    static var controllerTitle: String { t("controllerTitle", "CONTROLLER") }
    static var hidePanel: String { t("hidePanel", "Hide the controller panel") }
    static var audioIsOff: String { t("audioIsOff", "Audio is off") }
    static func connectedTo(_ p: String) -> String { t("connectedTo", "Connected: {p}", ["p": p]) }
    static var notConnected: String { t("notConnected", "Not connected") }
    static func shiftVinyl(_ shift: Bool, _ vinyl: Bool) -> String {
        t("shiftVinyl", "Shift {s} · Vinyl (scratch) mode {v}",
          ["s": shift ? t("held", "held") : t("up", "up"), "v": vinyl ? t("on", "on") : t("off", "off")])
    }
    static var pairingHelp: String { t("pairing", "Hercules DJControl MIX. USB: just plug it in. Bluetooth: open Audio MIDI Setup › Window › Show MIDI Studio › Bluetooth, and Connect it once; after that it reconnects by itself.") }
    static var noMidiYet: String { t("noMidiYet", "No MIDI devices found yet.") }
    static var connect: String { t("connect", "Connect") }
    static var whyTitle: String { t("whyTitle", "WHAT THE CONTROLLER DID") }
    static var whyHelp: String { t("whyHelp", "Each message from the controller and the command it became, newest first.") }
    static var whyEmpty: String { t("whyEmpty", "When a controller is connected, every button and knob you touch shows up here.") }
    static var whyEmptyConnected: String { t("whyEmptyConnected", "Touch a button or knob on the controller.") }
    static var noCommand: String { t("noCommand", "no command") }
    static var outputTitle: String { t("outputTitle", "SOUND OUTPUT") }
    static var stripHelp: String { t("stripHelp", "On Perform only the decks play: the normal player stays paused here so the two never play over each other.") }
    static var stripLive: String { t("stripLive", "Decks are live: the normal player is paused") }
    static var stripOff: String { t("stripOff", "Perform audio is off") }
    static var playerPaused: String { t("playerPaused", "The decks are live, so the normal player was paused") }
    static var device: String { t("device", "Device") }
    static var sampleRate: String { t("sampleRate", "Sample rate") }
    static var buffer: String { t("buffer", "Buffer") }
    static var audioLoad: String { t("audioLoad", "Audio load") }
    static var worst: String { t("worst", "worst") }
    static var resampling: String { t("resampling", "Resampling") }
    static var yes: String { t("yes", "yes") }
    static var switches: String { t("switches", "Device switches") }
    static var lastEvent: String { t("lastEvent", "Last switch") }
    static var displayTitle: String { t("displayTitle", "DISPLAY") }
    static var frameRate: String { t("frameRate", "Frame rate") }
    static var drawTime: String { t("drawTime", "Draw time") }
    static var hitches: String { t("hitches", "Dropped frames") }
    static var perfHelp: String { t("perfHelp", "How smoothly the decks are drawn: frames per second, main-thread time per frame, and frames the display skipped since Perform opened") }
    static var idleNote: String { t("perfIdle", " · idle: nothing moves, so the decks redraw slowly") }

    // Undo menu names for hot cues (integration).
    @MainActor static func undoSetPad(_ n: String) -> String { L("perform.undoSetPad", en: "Set Hot Cue {n}", ["n": n]) }
    @MainActor static func undoClearPad(_ n: String) -> String { L("perform.undoClearPad", en: "Clear Hot Cue {n}", ["n": n]) }

    // MARK: [fourdeck] master, beat jump, 4-deck overflow, zoom
    static func syncedFader(_ m: Int) -> String { t("syncedFader", "Synced to deck {d}: press MASTER here to lead, or SYNC to leave sync", ["d": deck(m)]) }
    static var masterBadgeHelp: String { t("masterBadgeHelp", "This deck is the tempo master: synced decks follow its tempo fader") }
    static var jumpTitle: String { t("jumpTitle", "JUMP") }
    static func jumpBackHelp(_ n: String) -> String { t("jumpBackHelp", "Beat jump back {n} beats (stays on the beat). Controller: ◀◀ / pads in Beat Jump mode", ["n": n]) }
    static func jumpPastEnd(_ d: Int) -> String { t("jumpPastEnd", "Deck {d}: jump ignored, it would go past the end of the track", ["d": deck(d)]) }
    static func jumpFwdHelp(_ n: String) -> String { t("jumpFwdHelp", "Beat jump forward {n} beats (stays on the beat). Controller: ▶▶ / pads in Beat Jump mode", ["n": n]) }
    static var jumpSizeHelp: String { t("jumpSizeHelp", "Beat jump size in beats: click to change, right-click to pick") }
    static func jumpBeats(_ n: String) -> String { t("jumpBeats", "{n} beats", ["n": n]) }
    static var moreDeckHelp: String { t("moreDeckHelp", "More for this deck: stems, slip, quantize, memory cues") }
    static var zoomHelp2: String { t("zoomHelp2", "Click to jump there (on the beat while playing), drag to scrub. Zoom: scroll or pinch here, ⌘= / ⌘−, or the magnifiers. Controller: jog wheel") }
    static var zoomInHelp: String { t("zoomInHelp", "Zoom in (⌘=, or pinch out on the waveforms)") }
    static var zoomOutHelp: String { t("zoomOutHelp", "Zoom out (⌘−, or pinch in on the waveforms)") }
}
