import AppKit
import Darwin
import PerformEngine
import SummitCoreKit
import SummitKit
import SummitUI

/// Crash recovery for live use. Every 2 s while Perform's engine runs, a small JSON (decks: track, position,
/// playing, pitch, mixer; lights on; Live mode; recording) is written atomically. A clean quit marks it closed.
/// If the app is relaunched after a crash (the file still says `running`), the decks are reloaded to where they were
/// (paused, position moved on by the time that passed), lights and Live mode come back on, an interrupted recording
/// is finished and a new one starts — then a toast offers "Resume playing".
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
    }

    /// Measured after a restore: process start → decks loaded and positioned (ms).
    private(set) var lastRestoreMs: Double?
    private var timer: Timer?
    private var lastWritten: Data?
    private var pending: Session?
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
        if let d = try? Data(contentsOf: Self.file), let s = try? JSONDecoder().decode(Session.self, from: d), s.running,
           Date().timeIntervalSince1970 - s.savedAt < 6 * 3600 {
            pending = s
            restoreWhenReady()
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

    nonisolated private static func repairWithoutEngine(_ dir: String) -> Int { Engine.recRepair(dir: dir).count }

    func saveSoon() {
        guard enabled else { return }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.3) { SessionGuard.shared.save() }
    }

    /// Snapshot the decks (cheap: a few hundred bytes, written only when it changed).
    func save() {
        guard enabled, pending == nil else { return }
        let p = PerformModel.shared
        guard p.engine != nil else { return }
        var s = Session(running: true, savedAt: Date().timeIntervalSince1970, decks: [], crossfader: p.mixerNow.crossfader,
                        master: p.mixerNow.master, phones: p.mixerNow.phones, cueMix: p.mixerNow.cueMix,
                        lightsOn: LightModel.shared.isOn, liveMode: LiveMode.shared.isOn, recording: RecModel.shared.isRecording)
        for d in 0..<p.decks.count {
            let x = p.decks[d]
            if let id = p.trackIDs[d], x.loaded {
                s.decks.append(Deck(trackID: id, position: p.playhead[d], duration: x.duration, playing: x.playing, pitch: x.pitch,
                                    pitchRange: x.pitchRange, keylock: x.keylock, volume: x.volume,
                                    eq: [x.eqLow, x.eqMid, x.eqHigh], filter: x.filter))
            } else {
                s.decks.append(nil)
            }
        }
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

    private func write(_ s: Session) {
        guard let d = try? JSONEncoder().encode(s) else { return }
        let url = Self.file
        try? FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
        try? d.write(to: url, options: .atomic)
    }

    func cleanExit() {
        guard enabled else { return }
        if RecModel.shared.isRecording, let e = PerformModel.shared.engine { _ = try? e.recStop() }
        var s = (try? Data(contentsOf: Self.file)).flatMap { try? JSONDecoder().decode(Session.self, from: $0) }
            ?? Session(running: false, savedAt: 0, decks: [], crossfader: 0.5, master: 0.8, phones: 0.8, cueMix: 0.5,
                       lightsOn: false, liveMode: false, recording: false)
        s.running = false
        s.savedAt = Date().timeIntervalSince1970
        write(s)
    }

    // MARK: restore

    private func restoreWhenReady() {
        guard let app, let s = pending else { return }
        if s.decks.contains(where: { $0 != nil }) || s.lightsOn { app.router.go(.perform) }
        Task { @MainActor in
            // Perform attaches its services when its screen appears (a moment after launch).
            for _ in 0..<600 where PerformModel.shared.api == nil { try? await Task.sleep(for: .milliseconds(50)) }
            await self.restore(s)
        }
    }

    private func restore(_ s: Session) async {
        let p = PerformModel.shared
        p.startAudio()
        guard let e = p.engine else { pending = nil; return }
        if s.liveMode { LiveMode.shared.set(true, announce: false) }
        if s.lightsOn { LightModel.shared.turnOn() }
        let elapsed = max(0, Date().timeIntervalSince1970 - s.savedAt)
        var wasPlaying: [Int] = []
        for (d, deck) in s.decks.enumerated() {
            guard let deck, d < p.decks.count else { continue }
            var pos = deck.position + (deck.playing ? elapsed : 0)
            if deck.duration > 0 { pos = min(pos, max(0, deck.duration - 1)) }
            if deck.playing { wasPlaying.append(d) }
            p.load(deck.trackID, deck: d, force: true, seekTo: pos, play: false, announce: false)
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
        // Wait until every deck is live (decoded) to measure; the loads run in parallel.
        let want = s.decks.enumerated().compactMap { $0.element == nil ? nil : $0.offset }
        for _ in 0..<400 {
            if want.allSatisfy({ p.decks[$0].loaded && p.loadingIDs[$0] == nil }) { break }
            try? await Task.sleep(for: .milliseconds(10))
        }
        lastRestoreMs = Date().timeIntervalSince(processStart()) * 1000
        if ProcessInfo.processInfo.environment["SUMMIT_PERF"] != nil || ProcessInfo.processInfo.environment["SUMMIT_TIMING"] != nil {
            FileHandle.standardError.write(String(format: "timing: crash restore, process start → decks ready %.0f ms\n", lastRestoreMs ?? 0).data(using: .utf8)!)
        }
        if ProcessInfo.processInfo.environment["SUMMIT_TIMING"] != nil {
            let now = Date().timeIntervalSince1970
            let got = (0..<p.decks.count).map { String(format: "%.2f", p.engine?.snapshot().deck($0).position ?? -1) }
            let want = s.decks.map { $0.map { String(format: "%.2f", $0.position + ($0.playing ? now - s.savedAt : 0)) } ?? "-" }
            FileHandle.standardError.write("timing: restored decks \(s.decks.map { $0?.trackID ?? "-" }) positions \(got) (saved+elapsed \(want)); lights \(LightModel.shared.isOn); live \(LiveMode.shared.isOn); recording restarts \(s.recording)\n".data(using: .utf8)!)
        }
        pending = nil
        if s.recording { RecModel.shared.start(announce: false) }   // [crashproof] its toast hid "Resume playing"
        app?.toasts.show(RecS.restored, action: RecS.resume, seconds: 20) {
            for d in wasPlaying { e.trySend(.play(deck: d)) }
        }
        RecoveryShot.captureIfRequested()   // [crashproof] verification screenshot (env-gated)
        save()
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
