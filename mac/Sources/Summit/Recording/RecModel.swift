import AppKit
import AVFoundation
import Observation
import PerformEngine
import SummitKit
import SummitUI

/// Mix recording (master or the external mixer's record channels), the recordings list with tracklists and
/// playback, and the audio-health watch (device loss → toast, dropout count). One per app.
@MainActor @Observable
final class RecModel {
    static let shared = RecModel()

    // Observed.
    private(set) var status = RecStatus.idle
    private(set) var recordings: [RecordingInfo] = []
    private(set) var health: AudioHealth?
    private(set) var inputDevices: [RecInputDevice] = []
    private(set) var busy = false
    /// Playback of a recording.
    private(set) var playingPath: String?
    private(set) var playProgress = 0.0
    private(set) var playPaused = false

    var format: RecFormat {
        get { RecFormat(rawValue: UserDefaults.standard.string(forKey: "rec.format") ?? "") ?? .wav24 }
        set { UserDefaults.standard.set(newValue.rawValue, forKey: "rec.format"); bump() }
    }
    var recordCue: Bool {
        get { UserDefaults.standard.bool(forKey: "rec.cue") }
        set { UserDefaults.standard.set(newValue, forKey: "rec.cue"); bump() }
    }
    /// nil = Summit's master; else an input device name + first channel.
    var inputSource: (device: String, left: Int)? {
        get {
            guard let d = UserDefaults.standard.string(forKey: "rec.inputDevice"), !d.isEmpty else { return nil }
            return (d, UserDefaults.standard.integer(forKey: "rec.inputLeft"))
        }
        set {
            UserDefaults.standard.set(newValue?.device ?? "", forKey: "rec.inputDevice")
            UserDefaults.standard.set(newValue?.left ?? 0, forKey: "rec.inputLeft")
            bump()
        }
    }
    /// Nobody chose a source yet and an outside mixer makes the mix.
    var wantsMixer: Bool { UserDefaults.standard.object(forKey: "rec.inputDevice") == nil && PerformModel.shared.mixesOutside }
    /// The mixer's record input, when it is plain which one it is: a single stereo pair. (With more, the user picks: a
    /// wrong pair would record silence.)
    nonisolated static func mixerInput(_ l: [RecInputDevice]) -> RecInputDevice? {
        l.first { $0.name.uppercased().contains("XDJ-AZ") && $0.channels == 2 }
    }
    /// What Rec records now, for the source menu.
    var shownSource: (device: String, left: Int)? { inputSource ?? (wantsMixer ? Self.mixerInput(inputDevices).map { ($0.name, 0) } : nil) }

    /// macOS asks once whether Summit may record from an input; without a yes the file would be silent.
    nonisolated private static func mayRecordInput() async -> Bool {
        // (Asking without the reason in Info.plist, as an unbundled test build has none, ends the process.)
        guard Bundle.main.object(forInfoDictionaryKey: "NSMicrophoneUsageDescription") != nil else { return true }
        return await AVCaptureDevice.requestAccess(for: .audio)
    }

    private(set) var prefsRev = 0
    private func bump() { prefsRev += 1 }

    @ObservationIgnored private var timer: Timer?
    @ObservationIgnored private var fastUntil = 0.0
    @ObservationIgnored private var lastEventSeq: Int?
    @ObservationIgnored private var player: AVAudioPlayer?
    @ObservationIgnored private var warnedClip = false
    @ObservationIgnored private var lastError: String?
    @ObservationIgnored weak var toasts: ToastCenter?

    /// ~/Music/Summit Recordings (a new folder: never the Music/iTunes library). SUMMIT_RECORDINGS_DIR overrides (tests).
    static var folder: URL {
        if let d = ProcessInfo.processInfo.environment["SUMMIT_RECORDINGS_DIR"], !d.isEmpty { return URL(fileURLWithPath: d) }
        return FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Music/Summit Recordings", isDirectory: true)
    }

    var isRecording: Bool { status.recording }
    private var engine: Engine? { PerformModel.shared.engine }

    // MARK: polling

    /// Status 10×/s while recording or the list is open, health 1×/s while the engine runs; nothing otherwise.
    func ensurePolling() {
        // [swcpu] 10 Hz only while something fast shows; otherwise the health check's own 1 Hz (the 10 Hz timer used to
        // run for as long as the decks' audio was on, 9 of 10 ticks doing nothing).
        let every = wantsFastTick ? 0.1 : 1.0
        if let timer, timer.timeInterval == every { return }
        timer?.invalidate()
        let t = Timer(timeInterval: every, repeats: true) { [weak self] _ in MainActor.assumeIsolated { self?.tick() } }
        t.tolerance = every * 0.2
        RunLoop.main.add(t, forMode: .common)
        timer = t
    }
    private var wantsFastTick: Bool {
        status.recording || status.stopping || playingPath != nil || CACurrentMediaTime() < fastUntil
    }
    /// The poll's interval now, seconds (tests).
    var pollInterval: Double? { timer?.timeInterval }

    func wantFast(seconds: Double = 2) {
        fastUntil = max(fastUntil, CACurrentMediaTime() + seconds)
        ensurePolling()
    }

    /// [swperf] The list or the health panel closed: `wantFast(0)` never shortened anything, so the engine's recording
    /// status was read 10x a second for up to an hour after a look at the list.
    func stopFast() { fastUntil = 0; if timer != nil { ensurePolling() } }   // [swcpu] and back to 1 Hz at once
    var wantsFast: Bool { CACurrentMediaTime() < fastUntil }

    @ObservationIgnored private var tickN = 0
    private func tick() {
        tickN += 1
        defer { if timer != nil { ensurePolling() } }   // [swcpu] fast ⇄ slow
        guard let e = engine else {
            if status.recording, !busy { status = .idle }
            if health != nil { health = nil }
            if CACurrentMediaTime() > fastUntil && playingPath == nil { timer?.invalidate(); timer = nil }
            return
        }
        let fast = status.recording || status.stopping || CACurrentMediaTime() < fastUntil
        if fast {
            let s = e.recStatus()
            let ended = status.recording && !s.recording && !busy
            if s != status { status = s }
            if ended, let info = s.last {   // by itself: the disk is full, the input is gone (said below); what there is is kept
                arm(false)
                refreshList()
                SummitSetStore.save(info)
                SessionGuard.shared.saveSoon()
            }
            if s.maxPeak >= 0.999 && !warnedClip { warnedClip = true; toasts?.show(RecS.clipping) }
            if let err = s.error, err != lastError { lastError = err; toasts?.error(RecS.writeError(err)) }
        }
        if tickN % 10 == 0 || (timer?.timeInterval ?? 0) >= 1 { pollHealth(e) }
        if let p = player, playingPath != nil {
            let v = p.duration > 0 ? p.currentTime / p.duration : 0
            if abs(v - playProgress) > 0.0005 { playProgress = v }
            if !p.isPlaying && !playPaused { stopPlayback() }
        }
    }

    @ObservationIgnored private var reopening = false
    private func pollHealth(_ e: Engine) {
        guard let h = e.health() else { return }
        if h != health { health = h }
        defer { lastEventSeq = h.eventSeq }
        guard let seen = lastEventSeq, h.eventSeq > seen else { return }
        // newest events not yet shown (the log keeps 32)
        let fresh = h.events.suffix(min(h.eventSeq - seen, h.events.count))
        for ev in fresh {
            // [r35] The stream reopened for another buffer size: AudioOutputModel says why, nothing was lost.
            if ev.kind == "lost" { reopening = ev.message.lowercased().hasPrefix("audio buffer") }
            if reopening, ev.kind == "lost" || ev.kind == "recovered" { continue }
            switch ev.kind {
            case "lost": toasts?.error(RecS.deviceLost(ev.message))
            case "recovered":
                toasts?.show(RecS.deviceBack(ev.device ?? PerfS.noSoundOutput, Int((ev.recoveryMs ?? 0).rounded())))
            default: break // dropouts: counted in the header badge, no toast storm
            }
        }
    }

    // MARK: record

    /// [swperf] The Rec button: starting is one click; while recording the first click asks ("Stop rec?", 3 s) and the
    /// second stops. The second half of a double-click doesn't count as the answer.
    private(set) var stopArmed = false
    @ObservationIgnored private var armedAt = 0.0
    @ObservationIgnored private var disarm: Timer?

    func toggle(now: Double = ProcessInfo.processInfo.systemUptime) {
        guard isRecording else { arm(false); start(); return }
        if !stopArmed { armedAt = now; arm(true) } else if now - armedAt > max(NSEvent.doubleClickInterval, 0.3) { arm(false); stop() }
    }

    private func arm(_ on: Bool) {
        disarm?.invalidate(); disarm = nil
        if on {
            let t = Timer(timeInterval: 3, repeats: false) { [weak self] _ in MainActor.assumeIsolated { self?.arm(false) } }
            RunLoop.main.add(t, forMode: .common)
            disarm = t
        }
        if on != stopArmed { stopArmed = on }
    }

    func start(announce: Bool = true) {
        guard !busy, !isRecording else { return }
        let perf = PerformModel.shared
        if let e = perf.engine {
            startWithEngine(e, announce: announce)
            return
        }
        busy = true
        Task { @MainActor [weak self] in
            guard let self else { return }
            guard let e = await perf.ensureEngine() else {
                self.busy = false
                self.toasts?.error(RecS.failed(perf.engineError ?? "no audio engine"))
                return
            }
            self.busy = false
            self.startWithEngine(e, announce: announce)
        }
    }

    private func startWithEngine(_ e: Engine, announce: Bool) {
        let fmt = DateFormatter()
        fmt.dateFormat = "yyyy-MM-dd HH.mm"
        let name = "Summit set " + fmt.string(from: Date())
        let chosen: RecSource = inputSource.map { .input(device: $0.device, left: $0.left) } ?? .master
        let mixer = wantsMixer, cue = recordCue, format = format, dir = Self.folder.path
        busy = true
        warnedClip = false
        lastError = nil
        Task.detached(priority: .userInitiated) {
            var source = chosen
            if mixer, let d = Self.mixerInput(Engine.recInputDevices()) { source = .input(device: d.name, left: 0) }
            let master = source == .master
            guard master ? true : await Self.mayRecordInput() else {
                await MainActor.run { self.busy = false; self.toasts?.error(RecS.noInputPermission) }
                return
            }
            let opts = RecOptions(dir: dir, name: name, format: format, cue: cue && master, source: source)
            let r: Result<Void, Error> = Result { try e.recStart(opts) }
            await MainActor.run {
                self.busy = false
                switch r {
                case .success:
                    self.status = e.recStatus()
                    if mixer, master { self.toasts?.show(RecS.notTheMixer, seconds: 12) }
                    else if announce { self.toasts?.show(RecS.started(name)) }   // [crashproof] a restore keeps its Resume toast
                    self.ensurePolling()
                    SessionGuard.shared.saveSoon()
                case .failure(let err):
                    self.toasts?.error(RecS.failed(err.localizedDescription))
                }
            }
        }
    }

    /// [swperf] Stop audio under a recording: finish it as the REC button does (file, list, toast, set history). It used
    /// to end without a word when the engine went away.
    func audioEnding(_ e: Engine) { if isRecording { stop(e, announce: false) } }

    func stop() { if let e = engine { stop(e) } }
    private func stop(_ e: Engine, announce: Bool = true) {
        guard !busy, isRecording else { return }
        busy = true
        Task.detached(priority: .userInitiated) {
            let r: Result<RecordingInfo, Error> = Result { try e.recStop() }
            await MainActor.run {
                self.busy = false
                self.status = e.recStatus()
                switch r {
                case .success(let info):
                    self.refreshList()
                    if announce { self.toasts?.show(RecS.saved(info.name, info.tracks.count, Self.duration(info.seconds)), action: RecS.show) {
                        NSWorkspace.shared.activateFileViewerSelecting([info.url])
                    } }
                    if let err = info.error, err != self.lastError { self.lastError = err; self.toasts?.error(RecS.writeError(err)) }
                    SummitSetStore.save(info)
                case .failure(let err):
                    self.toasts?.error(RecS.writeError(err.localizedDescription))
                }
                SessionGuard.shared.saveSoon()
            }
        }
    }

    /// Summit is quitting: the file is finished and the set is in the set history before the process ends.
    func finishForQuit() {
        guard isRecording, let info = try? engine?.recStop() else { return }
        SummitSetStore.save(info, wait: 2)
    }

    /// The tracklist's name for a file: called by Perform when a deck loads it.
    func label(path: String, trackID: String) {
        let t = PerformModel.shared.library?.track(id: trackID)
        engine?.recLabel(path: path, trackID: trackID, title: t?.title, artist: t?.artist)
    }

    // MARK: list

    func refreshList() {
        let dir = Self.folder.path
        Task.detached(priority: .utility) {
            let list = Engine.recList(dir: dir)
            let inputs = Engine.recInputDevices()
            await MainActor.run {
                if list != self.recordings { self.recordings = list }
                if inputs != self.inputDevices { self.inputDevices = inputs }
            }
        }
    }

    func revealFolder() {
        try? FileManager.default.createDirectory(at: Self.folder, withIntermediateDirectories: true)
        NSWorkspace.shared.open(Self.folder)
    }

    func export(_ r: RecordingInfo, kind: String) {
        guard let text = Engine.recExport(path: r.path, kind: kind) else { toasts?.error(RecS.noTracklist(r.name)); return }
        let panel = NSSavePanel()
        panel.nameFieldStringValue = r.name + "." + (kind == "json" ? "tracklist.json" : kind)
        panel.directoryURL = r.url.deletingLastPathComponent()
        if panel.runModal() == .OK, let u = panel.url { write(tracklist: text, to: u) }
    }

    func write(tracklist text: String, to u: URL) {
        do { try text.write(to: u, atomically: true, encoding: .utf8) } catch { toasts?.error(RecS.exportFailed(u.lastPathComponent, error.localizedDescription)) }
    }

    func copyTracklist(_ r: RecordingInfo) {
        guard let text = Engine.recExport(path: r.path, kind: "txt") else { toasts?.error(RecS.noTracklist(r.name)); return }
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
        toasts?.show(RecS.copied)
    }

    // MARK: playback

    private static let uiqa = ProcessInfo.processInfo.environment["SUMMIT_UIQA"] != nil

    /// A recording plays on the Mac's own output: never over a mix.
    private func blockedByDecks() -> Bool {
        guard PerformModel.shared.deckPlaying else { return false }
        toasts?.show(RecS.decksPlaying)
        return true
    }
    /// A deck started: a recording being listened to pauses.
    func deckStarted() { if let p = player, playingPath != nil, !playPaused { p.pause(); playPaused = true } }

    func togglePlay(_ r: RecordingInfo) {
        if playingPath == r.path, let p = player {
            if p.isPlaying { p.pause(); playPaused = true } else if !blockedByDecks() { if !Self.uiqa { p.play() }; playPaused = false }
            return
        }
        guard !blockedByDecks() else { return }
        stopPlayback()
        guard let p = try? AVAudioPlayer(contentsOf: r.url) else { toasts?.error(RecS.failed(r.path)); return }
        PerformModel.shared.player?.pause()
        if Self.uiqa { p.volume = 0 }
        player = p
        playingPath = r.path
        playPaused = false
        if !Self.uiqa { p.play() }   // [int] UI QA never starts the audio hardware (the state still says playing)
        ensurePolling()
    }

    func seek(_ r: RecordingInfo, to fraction: Double) {
        if playingPath != r.path { togglePlay(r) }
        guard let p = player else { return }
        p.currentTime = max(0, min(1, fraction)) * p.duration
        playProgress = fraction
    }

    func seek(_ r: RecordingInfo, seconds: Double) {
        if playingPath != r.path { togglePlay(r) }
        guard let p = player, p.duration > 0 else { return }
        seek(r, to: seconds / p.duration)
    }

    func stopPlayback() {
        player?.stop()
        player = nil
        playingPath = nil
        playProgress = 0
        playPaused = false
    }

    static func duration(_ s: Double) -> String {
        let t = Int(s.rounded(.down))
        return t >= 3600 ? String(format: "%d:%02d:%02d", t / 3600, t / 60 % 60, t % 60) : String(format: "%d:%02d", t / 60, t % 60)
    }
}

/// Saves a finished recording as a "set" in Summit's own database (perform/core `sets.save`: a `sets` row and one
/// `plays` row per tracklist entry, context "deck") when the core is on. The sidecar JSON next to the audio is kept
/// either way.
@MainActor
enum SummitSetStore {
    /// `wait`: seconds to wait until it is stored (quitting); 0 = in the background.
    static func save(_ info: RecordingInfo, wait: Double = 0) {
        guard let core = SessionGuard.shared.coreModel?.core else { return }
        let plays: [[String: Any]] = info.tracks.compactMap { e in
            guard let uid = e.trackId else { return nil }
            return ["uid": uid, "at": info.startedAt + Int64(e.start * 1000), "secs": e.audible, "deck": e.deck]
        }
        var p: [String: Any] = ["kind": "set", "name": info.name, "started_at": info.startedAt, "notes": info.path, "plays": plays]
        if let end = info.endedAt { p["ended_at"] = end }
        guard let d = try? JSONSerialization.data(withJSONObject: p) else { return }
        let js = String(decoding: d, as: UTF8.self)
        guard wait > 0 else { Task.detached(priority: .utility) { _ = try? core.callRaw("sets.save", js) }; return }
        let done = DispatchSemaphore(value: 0)
        DispatchQueue.global(qos: .userInitiated).async { _ = try? core.callRaw("sets.save", js); done.signal() }
        _ = done.wait(timeout: .now() + wait)
    }
}
