import AppKit
import Darwin
import PerformEngine
import SummitCoreKit
import SummitKit
import SummitUI

/// Crash recovery for live use. Every 2 s while Perform's engine runs, a small JSON (decks: track, position,
/// playing, pitch, mixer; lights on; Live mode; recording) is written atomically. A clean quit marks it closed.
/// If the app is relaunched after a crash (the file still says `running`), the decks are reloaded to where they were
/// (paused, position moved on by the time that passed at the deck's tempo), lights and Live mode come back on, an
/// interrupted recording is finished and a new one starts — then a toast offers "Resume playing". Quitting while a deck
/// plays is asked first (`QuitQuestion`) and leaves the decks restorable too, at the places they were left. A restore
/// that ends in another crash isn't repeated by itself: the next launch starts empty and offers it.
@MainActor
final class SessionGuard {
    static let shared = SessionGuard()

    struct Deck: Codable, Equatable {
        var trackID: String
        var position: Double
        var duration: Double
        var playing: Bool
        var pitch: Double
        var pitchRange: Double
        var keylock: Bool
        var volume: Double
        var eq: [Double]
        var filter: Double
        // Later additions: missing in a file an older Summit wrote.
        /// Track seconds per second (the tempo; negative in reverse).
        var rate: Double?
        var trim: Double?
        var loopStart: Double?
        var loopEnd: Double?
        var synced: Bool?
        var tempoMaster: Bool?
        /// Crossfader side: "a", "thru", "b".
        var side: String?

        init(trackID: String, position: Double, duration: Double, playing: Bool, pitch: Double = 0, pitchRange: Double = 8,
             keylock: Bool = false, volume: Double = 1, eq: [Double] = [0.5, 0.5, 0.5], filter: Double = 0.5, rate: Double? = nil,
             loopStart: Double? = nil, loopEnd: Double? = nil) {
            self.trackID = trackID; self.position = position; self.duration = duration; self.playing = playing
            self.pitch = pitch; self.pitchRange = pitchRange; self.keylock = keylock; self.volume = volume
            self.eq = eq; self.filter = filter; self.rate = rate; self.loopStart = loopStart; self.loopEnd = loopEnd
        }

        init(trackID: String, frame x: DeckFrame, side: String?) {
            self.init(trackID: trackID, position: x.position(at: Engine.hostTime()), duration: x.duration, playing: x.isPlaying, pitch: x.pitch,
                      pitchRange: x.pitchRange, keylock: x.keylock, volume: x.volume, eq: [x.eqLow, x.eqMid, x.eqHigh], filter: x.filter,
                      rate: x.reverse ? -abs(x.rate) : x.rate, loopStart: x.loop?.start, loopEnd: x.loop?.end)
            trim = x.trimDb; synced = x.synced; tempoMaster = x.isMaster; self.side = side
        }

        /// Where the deck would be `elapsed` seconds later: at its own tempo, round its loop, never past the end.
        func position(after elapsed: Double) -> Double {
            guard playing else { return position }
            var p = position + elapsed * (rate ?? 1)
            if let s = loopStart, let e = loopEnd, e > s, position < e, p >= e { p = s + (p - s).truncatingRemainder(dividingBy: e - s) }
            if duration > 0 { p = min(p, max(0, duration - 1)) }
            return max(0, p)
        }
    }

    struct Session: Codable, Equatable {
        var running: Bool
        var savedAt: Double
        var decks: [Deck?]
        var crossfader: Double
        var master: Double
        var phones: Double
        var cueMix: Double
        var lightsOn: Bool
        var liveMode: Bool
        var recording: Bool
        /// Quit on purpose while a deck played (not a crash): the decks wait where they were left.
        var quit: Bool?
        /// Restores of this session that haven't proved themselves yet.
        var restores: Int?

        var playing: Bool { decks.contains { $0?.playing == true } }

        /// `restoring`: Summit is left before these decks were back, so they still wait to be.
        mutating func closeForQuit(playing: Bool, restoring: Bool, now: Double) {
            if !restoring {
                running = playing
                quit = playing ? true : nil
                savedAt = now
            }
            recording = false   // finished by the quit
            restores = nil
        }

        /// Seconds the decks went on without Summit.
        func elapsed(now: Double) -> Double { quit == true ? 0 : max(0, now - savedAt) }
    }

    enum Launch: Equatable { case nothing, restore, offer }
    /// What a launch does with the session it finds. A restore that crashed Summit (a song it can't take, say) would
    /// crash every launch after it.
    nonisolated static func launchPlan(_ s: Session?, now: Double) -> Launch {
        guard let s, s.running, now - s.savedAt < 6 * 3600 else { return .nothing }
        return (s.restores ?? 0) > 0 ? .offer : .restore
    }

    /// Measured after a restore: process start → decks loaded and positioned (ms).
    private(set) var lastRestoreMs: Double?
    private var timer: Timer?
    private var lastWritten: Data?
    private var pending: Session?
    /// True while a crash-recovery launch still intends to restore Live Mode before playback finishes coming back.
    var hasPendingLiveModeRestore: Bool { pending?.liveMode == true }
    func setPendingLiveModeForTests(_ on: Bool) {
        if on {
            pending = Session(
                running: true,
                savedAt: Date().timeIntervalSince1970,
                decks: [nil, nil, nil, nil],
                crossfader: 0,
                master: 1,
                phones: 0,
                cueMix: 0,
                lightsOn: false,
                liveMode: true,
                recording: false
            )
        } else {
            pending = nil
        }
    }
    private weak var app: AppModel?
    var coreModel: CoreModel? { app?.core }
    private var enabled = false

    static var file: URL {
        if let f = ProcessInfo.processInfo.environment["SUMMIT_SESSION_FILE"], !f.isEmpty { return URL(fileURLWithPath: f) }
        let dir = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0].appendingPathComponent("Summit", isDirectory: true)
        return dir.appendingPathComponent("perform-session.json")
    }

    /// App launch (not snapshots / UI tests): look for a crashed session, start saving.
    func launch(_ app: AppModel) {
        self.app = app
        enabled = true
        RecModel.shared.toasts = app.toasts
        LiveMode.shared.attach(core: app.core, toasts: app.toasts)
        GigWatch.shared.app = app   // [swshell]
        NotificationCenter.default.addObserver(forName: NSApplication.willTerminateNotification, object: nil, queue: .main) { _ in
            MainActor.assumeIsolated { SessionGuard.shared.cleanExit() }
        }
        PerformBackgroundHold.shared.installQuitGuard()   // [crashproof] after cleanExit: quit can't crash in ONNX teardown
        let found = (try? Data(contentsOf: Self.file)).flatMap { try? JSONDecoder().decode(Session.self, from: $0) }
        switch Self.launchPlan(found, now: Date().timeIntervalSince1970) {
        case .nothing: break
        case .restore:
            let s = found!
            if s.liveMode {
                // Engage Live Mode & gate synchronously BEFORE AppDelegate calls model.start()
                // so cold-launch scan/watch/services/analysis never fire mid-recovery.
                LiveActivityGate.shared.setLiveMode(true)
                LiveMode.shared.set(true, announce: false)
            }
            begin(s)
        case .offer:
            let s = found!
            app.toasts.show(RecS.restoreCrashed, action: RecS.restoreAgain, seconds: 60) { [weak self] in self?.begin(s) }
        }
        // An interrupted recording from any earlier run (crash, power loss) is finished either way.
        let dir = RecModel.folder.path
        Task.detached(priority: .utility) {
            guard FileManager.default.fileExists(atPath: dir) else { return }
            let fixed = Engine.recList(dir: dir).filter { !$0.complete }
            guard !fixed.isEmpty else { return }
            // repair needs no engine for files nobody is writing
            let n = Self.repairWithoutEngine(dir)
            await MainActor.run { if n > 0 { app.toasts.show(RecS.repaired(n)); RecModel.shared.refreshList() } }
        }
        let t = Timer(timeInterval: 2, repeats: true) { _ in MainActor.assumeIsolated { SessionGuard.shared.save() } }
        t.tolerance = 0.4   // [swcpu] wake with the other pollers
        RunLoop.main.add(t, forMode: .common)
        timer = t
    }

    /// Restore `s`, counted on disk first: if this ends in a crash, the next launch asks.
    private func begin(_ s: Session) {
        guard pending == nil else { return }
        var s = s
        s.restores = (s.restores ?? 0) + 1
        pending = s
        restores = s.restores
        write(s)
        restoreWhenReady()
    }
    /// The count that goes on being saved until the restored decks have lasted a minute.
    private var restores: Int?

    nonisolated private static func repairWithoutEngine(_ dir: String) -> Int { Engine.recRepair(dir: dir).count }

    func saveSoon() {
        guard enabled else { return }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.3) { SessionGuard.shared.save() }
    }

    /// Snapshot the decks (cheap: a few hundred bytes, written only when it changed).
    func save() {
        guard enabled, pending == nil else { return }
        guard let s = current() else { return }
        // Compare without the timestamp: write only on change, but at least every 10 s (fresh positions).
        var cmp = s
        cmp.savedAt = 0
        let key = try? JSONEncoder().encode(cmp)
        if key == lastWritten, let last = lastSavedAt, Date().timeIntervalSince(last) < 10 { return }
        lastWritten = key
        lastSavedAt = Date()
        write(s)
    }

    private var lastSavedAt: Date?

    /// The decks as the engine has them now. (Not Perform's own playheads: they stand still while another screen shows.)
    func current() -> Session? {
        let p = PerformModel.shared
        guard let e = p.engine else { return nil }
        let f = e.snapshot()
        var s = Session(running: true, savedAt: Date().timeIntervalSince1970, decks: [], crossfader: f.crossfader,
                        master: f.masterVolume, phones: f.headphoneVolume, cueMix: f.cueMix,
                        lightsOn: LightModel.shared.isOn, liveMode: LiveMode.shared.isOn, recording: RecModel.shared.isRecording)
        s.restores = restores
        for d in 0..<p.decks.count {
            let x = f.deck(d)
            s.decks.append(p.trackIDs[d].flatMap { x.isLoaded ? Deck(trackID: $0, frame: x, side: x.xfAssign.jsonName) : nil })
        }
        return s
    }

    private let writeQueue = DispatchQueue(label: "summit.session-guard.io", qos: .utility)

    private func write(_ s: Session) {
        guard let d = try? JSONEncoder().encode(s) else { return }
        let url = Self.file
        writeQueue.async {
            try? FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
            try? d.write(to: url, options: .atomic)
        }
    }

    private func writeSync(_ s: Session) {
        guard let d = try? JSONEncoder().encode(s) else { return }
        let url = Self.file
        writeQueue.sync {
            try? FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
            try? d.write(to: url, options: .atomic)
        }
    }

    /// Quitting. A deck still playing (the question was answered with Quit, or the Mac is logging out) leaves the session
    /// restorable; otherwise it is closed. The recording is finished into the set history, and the lights go dark.
    func cleanExit() {
        guard enabled else { return }
        let old = pending ?? (try? Data(contentsOf: Self.file)).flatMap { try? JSONDecoder().decode(Session.self, from: $0) }
        let now = pending == nil ? current() : nil   // (nil: Perform's audio is off, nothing plays)
        var s = now ?? old
            ?? Session(running: false, savedAt: 0, decks: [], crossfader: 0.5, master: 0.8, phones: 0.8, cueMix: 0.5,
                       lightsOn: false, liveMode: false, recording: false)
        s.closeForQuit(playing: now?.playing ?? false, restoring: pending != nil, now: Date().timeIntervalSince1970)
        writeSync(s)
        RecModel.shared.finishForQuit()
        LightModel.shared.goDarkForQuit()
    }

    // MARK: restore

    /// Pure readiness check for crash-recovery: requires local routes installed and core open, aborts if core failed.
    enum RestoreReadiness: Equatable { case waiting, ready, failed }
    static func restoreReadiness(hasLocalRoutes: Bool, coreIsOn: Bool, coreFailed: Bool) -> RestoreReadiness {
        if coreFailed { return .failed }
        return (hasLocalRoutes && coreIsOn) ? .ready : .waiting
    }

    private func restoreWhenReady() {
        guard let app, let s = pending else { return }
        if s.decks.contains(where: { $0 != nil }) || s.lightsOn { app.router.go(.perform) }
        Task { @MainActor in
            // Wait until both local routes and the database are open (not just `api != nil`, or `performTrack` throws notReady).
            var ready = false
            for _ in 0..<600 {
                switch Self.restoreReadiness(
                    hasLocalRoutes: PerformModel.shared.api?.local != nil,
                    coreIsOn: app.core.isOn,
                    coreFailed: app.coreFailed
                ) {
                case .ready: ready = true
                case .failed: pending = nil; restores = nil; return
                case .waiting: try? await Task.sleep(for: .milliseconds(50))
                }
                if ready { break }
            }
            guard ready else { pending = nil; restores = nil; return }
            await self.restore(s)
        }
    }

    private func restore(_ s: Session) async {
        let p = PerformModel.shared
        guard let e = await p.ensureEngine() else { pending = nil; restores = nil; return }
        if s.liveMode { LiveMode.shared.set(true, announce: false) }
        if s.lightsOn { LightModel.shared.turnOn() }
        let elapsed = s.elapsed(now: Date().timeIntervalSince1970)
        var wasPlaying: [Int] = []
        for (d, deck) in s.decks.enumerated() {
            guard let deck, d < p.decks.count else { continue }
            if deck.playing { wasPlaying.append(d) }
            p.load(deck.trackID, deck: d, force: true, seekTo: deck.position(after: elapsed), play: false, announce: false)
            e.trySend(.pitchRange(deck: d, percent: deck.pitchRange))
            e.trySend(.pitch(deck: d, value: deck.pitch))
            e.trySend(.keylock(deck: d, on: deck.keylock))
            e.trySend(.volume(deck: d, value: deck.volume))
            for (i, b) in [EQBand.low, .mid, .high].enumerated() where i < deck.eq.count { e.trySend(.eq(deck: d, band: b, value: deck.eq[i])) }
            e.trySend(.filter(deck: d, value: deck.filter))
        }
        e.trySend(.crossfader(s.crossfader))
        e.trySend(.cueMix(s.cueMix))
        if PerformModel.volumeCap == nil {
            e.trySend(.masterVolume(s.master))
            e.trySend(.headphoneVolume(s.phones))
        }
        // Wait until every deck finishes loading (loaded or failed), bounded at 30 s so slow decodes complete without hanging.
        let want = s.decks.enumerated().compactMap { $0.element == nil ? nil : $0.offset }
        for _ in 0..<3000 {
            if want.allSatisfy({ p.loadingIDs[$0] == nil }) { break }
            try? await Task.sleep(for: .milliseconds(10))
        }
        let unfinished = want.filter { !p.decks[$0].loaded }
        if !unfinished.isEmpty {
            RuntimeWatchdog.shared.logEvent("session restore incomplete decks: \(unfinished.map { $0 + 1 })")
        }
        Self.finish(s, elapsed: elapsed, on: e)
        lastRestoreMs = Date().timeIntervalSince(processStart()) * 1000
        if ProcessInfo.processInfo.environment["SUMMIT_PERF"] != nil || ProcessInfo.processInfo.environment["SUMMIT_TIMING"] != nil {
            FileHandle.standardError.write(String(format: "timing: crash restore, process start → decks ready %.0f ms\n", lastRestoreMs ?? 0).data(using: .utf8)!)
        }
        if ProcessInfo.processInfo.environment["SUMMIT_TIMING"] != nil {
            let now = Date().timeIntervalSince1970
            let got = (0..<p.decks.count).map { String(format: "%.2f", p.engine?.snapshot().deck($0).position ?? -1) }
            let want = s.decks.map { $0.map { String(format: "%.2f", $0.position + ($0.playing ? s.elapsed(now: now) : 0)) } ?? "-" }
            FileHandle.standardError.write("timing: restored decks \(s.decks.map { $0?.trackID ?? "-" }) positions \(got) (saved+elapsed \(want)); lights \(LightModel.shared.isOn); live \(LiveMode.shared.isOn); recording restarts \(s.recording)\n".data(using: .utf8)!)
        }
        pending = nil
        if s.recording { RecModel.shared.start(announce: false) }   // [crashproof] its toast hid "Resume playing"
        let light = LightModel.shared
        let text = RecS.restored(quit: s.quit == true, lights: !s.lightsOn ? .off : !light.isOn || light.output == .none ? .noOutput : .on)
        if wasPlaying.isEmpty { app?.toasts.show(text) } else {
            app?.toasts.show(text, action: RecS.resume, seconds: 20) { for d in wasPlaying { e.trySend(.play(deck: d)) } }
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + 60) { [weak self] in self?.restores = nil }
        RecoveryShot.captureIfRequested()   // [crashproof] verification screenshot (env-gated)
        save()
    }

    /// What a load resets or needs a loaded deck for: crossfader side, trim, loop, tempo master and SYNC. The place comes
    /// last, so a loop or SYNC can't leave the deck somewhere else.
    static func finish(_ s: Session, elapsed: Double, on e: Engine) {
        let f = e.snapshot()
        func json(_ type: String, _ d: Int, _ more: String = "") { try? e.send(json: #"{"type":"\#(type)","deck":\#(d)\#(more)}"#) }
        let decks = s.decks.enumerated().compactMap { d, x in x.map { (d, $0) } }.filter { $0.0 < EngineFrame.deckCount && f.deck($0.0).isLoaded }
        for (d, x) in decks {
            if let side = x.side, ["a", "thru", "b"].contains(side) { json("crossfader_assign", d, #","side":"\#(side)""#) }
            if let t = x.trim { e.trySend(.trim(deck: d, db: t)) }
            if let a = x.loopStart, let b = x.loopEnd, b > a {
                // Exactly these two places: Quantize would move them to the beat.
                let q = f.deck(d).quantize
                if q { json("quantize", d, #","on":false"#) }
                e.trySend(.seek(deck: d, seconds: a)); json("loop_in", d)
                e.trySend(.seek(deck: d, seconds: b)); json("loop_out", d)
                if q { json("quantize", d, #","on":true"#) }
            }
        }
        for (d, x) in decks where x.tempoMaster == true { json("master", d) }
        for (d, x) in decks where x.synced == true { json("sync_mode", d, #","on":true"#) }
        for (d, x) in decks { e.trySend(.seek(deck: d, seconds: x.position(after: elapsed))) }
    }
}

/// When this process started (kinfo_proc), for cold-start and restore timings.
func processStart() -> Date {
    var kinfo = kinfo_proc()
    var size = MemoryLayout<kinfo_proc>.stride
    var mib: [Int32] = [CTL_KERN, KERN_PROC, KERN_PROC_PID, getpid()]
    guard sysctl(&mib, 4, &kinfo, &size, nil, 0) == 0 else { return Date() }
    let tv = kinfo.kp_proc.p_un.__p_starttime
    return Date(timeIntervalSince1970: Double(tv.tv_sec) + Double(tv.tv_usec) / 1e6)
}
