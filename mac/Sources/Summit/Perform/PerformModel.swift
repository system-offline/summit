import AppKit
import Observation
import PerformEngine
import QuartzCore
import SummitKit
import SummitUI

// MARK: - Discrete per-deck state (changes rarely: SwiftUI observes it)

/// Eight hot-cue times without allocating (NaN = empty).
struct PerformHotCues: Equatable {
    var t: (Double, Double, Double, Double, Double, Double, Double, Double) = (.nan, .nan, .nan, .nan, .nan, .nan, .nan, .nan)
    subscript(i: Int) -> Double? {
        get {
            let v: Double
            switch i { case 0: v = t.0; case 1: v = t.1; case 2: v = t.2; case 3: v = t.3; case 4: v = t.4; case 5: v = t.5; case 6: v = t.6; default: v = t.7 }
            return v.isNaN ? nil : v
        }
        set {
            let v = newValue ?? .nan
            switch i { case 0: t.0 = v; case 1: t.1 = v; case 2: t.2 = v; case 3: t.3 = v; case 4: t.4 = v; case 5: t.5 = v; case 6: t.6 = v; default: t.7 = v }
        }
    }
    static func == (a: PerformHotCues, b: PerformHotCues) -> Bool {
        (0..<8).allSatisfy { a[$0] == b[$0] }
    }
    var array: [Double?] { (0..<8).map { self[$0] } }
}

/// [perfwave] `PerformModel.decks`: an array-like view over one observable box per deck, so a change on deck A
/// re-evaluates only what reads deck A. The knobs a controller sweeps at frame rate (volume, EQ, filter, pitch) are
/// observed apart: reading `decks[d]` doesn't track them (a deck panel isn't re-evaluated while a filter sweeps);
/// a view that shows one reads it from `decks.knobs(d)` (in a Binding's get, only the knob itself re-evaluates).
struct PerformDecks: RandomAccessCollection {
    @Observable final class Box {
        /// The deck without its knob values (those stay at their defaults here).
        var value = PerformDeckUI()
        var volume = 1.0
        var eqHigh = 0.5
        var eqMid = 0.5
        var eqLow = 0.5
        var filter = 0.5
        /// [ctlview] The filter is off its center (changes rarely, so a view may follow it).
        var filterOn = false
        var trim = 0.5
        var pitch = 0.0
        var pitchOn = false
        var pitchPickup = false
        /// The part of the automatic gain that leans on the limiter (dB): observed apart, it changes only on a load.
        var leanDb = 0.0
        /// [livelayer] The tempo readouts (BPM, pitch %): they drift with sync's phase correction and move with every
        /// tempo-fader step, so they are observed apart too (a deck panel isn't re-evaluated for them); live labels
        /// read them untracked (`peekRate` / `peekBPM`).
        var rate = 1.0
        var effectiveBPM: Double?
        /// [livelayer] The tempo once it has settled (unchanged for `settleSeconds`): what Matches, Shift match and the
        /// shifted key follow, so a tempo-fader move or sync's correction recomputes them once, not per step.
        var settledRate = 1.0
        var settledBPM: Double?
        @ObservationIgnored var tempoMovedAt: Double?
        static let settleSeconds = 0.15

        /// Called every frame: publish the settled tempo once the live one has held still.
        func settle(now: Double) {
            if _rate == _settledRate && _effectiveBPM == _settledBPM { tempoMovedAt = nil; return }
            guard let t = tempoMovedAt else { tempoMovedAt = now; return }
            guard now - t >= Self.settleSeconds else { return }
            if _rate != _settledRate { settledRate = _rate }
            if _effectiveBPM != _settledBPM { settledBPM = _effectiveBPM }
            tempoMovedAt = nil
        }

        /// The full deck (tracks `value` only), knobs read without tracking.
        func read() -> PerformDeckUI {
            var v = value
            v.volume = _volume; v.eqHigh = _eqHigh; v.eqMid = _eqMid; v.eqLow = _eqLow; v.filter = _filter; v.trim = _trim; v.pitch = _pitch
            v.rate = _rate; v.effectiveBPM = _effectiveBPM
            return v
        }
        func peekRate() -> Double { _rate }
        func peekAutoGain() -> Double { _value.autoGainDb }
        func peekLean() -> Double { _leanDb }
        func peekBPM() -> Double? { _effectiveBPM }
        func peekPitchPickup() -> Bool { _pitchPickup }

        enum Knob { case volume, eqHigh, eqMid, eqLow, filter, trim, pitch }
        /// [perfwave] A knob value read without observation, for frame sinks (PerformKnobView polls it every frame).
        /// A tracked read from inside a representable's update made SwiftUI observe the knob even through a nested
        /// `withObservationTracking` (Observation merges inner accesses into the outer scope): every sweep step was a
        /// SwiftUI update and a whole-window layout (~26 / s extra while 4 decks swept).
        func peek(_ k: Knob) -> Double {
            switch k {
            case .volume: return _volume
            case .eqHigh: return _eqHigh
            case .eqMid: return _eqMid
            case .eqLow: return _eqLow
            case .filter: return _filter
            case .trim: return _trim
            case .pitch: return _pitch
            }
        }

        func write(_ n: PerformDeckUI) {
            if n.volume != _volume { volume = n.volume }
            if n.eqHigh != _eqHigh { eqHigh = n.eqHigh }
            if n.eqMid != _eqMid { eqMid = n.eqMid }
            if n.eqLow != _eqLow { eqLow = n.eqLow }
            if n.filter != _filter { filter = n.filter }
            let fon = abs(n.filter - 0.5) > 0.01
            if fon != _filterOn { filterOn = fon }
            if n.trim != _trim { trim = n.trim }
            if n.pitch != _pitch { pitch = n.pitch }
            let pon = abs(n.pitch) > 1e-4
            if pon != _pitchOn { pitchOn = pon }
            if n.rate != _rate { rate = n.rate; tempoMovedAt = nil }
            if n.effectiveBPM != _effectiveBPM { effectiveBPM = n.effectiveBPM; tempoMovedAt = nil }
            var core = n
            let d = PerformDeckUI()
            core.volume = d.volume; core.eqHigh = d.eqHigh; core.eqMid = d.eqMid; core.eqLow = d.eqLow; core.filter = d.filter; core.trim = d.trim; core.pitch = d.pitch
            core.rate = d.rate; core.effectiveBPM = d.effectiveBPM
            if core != _value { value = core }
        }
    }
    let boxes: [Box]
    init(count: Int) { boxes = (0..<count).map { _ in Box() } }
    var startIndex: Int { 0 }
    var endIndex: Int { boxes.count }
    subscript(i: Int) -> PerformDeckUI {
        get { boxes[i].read() }
        nonmutating set { boxes[i].write(newValue) }
    }
    /// The deck's knob values, tracked one by one.
    func knobs(_ d: Int) -> Box { boxes[d] }
}

struct PerformDeckUI: Equatable {
    var status: DeckStatus = .empty
    var loadGen: UInt64 = 0
    var playing = false
    var synced = false
    var pfl = false
    var keylock = false
    var atCue = false
    var transport: TransportState = .empty
    var masterEligibility: MasterEligibility = .noTrack
    var duration = 0.0
    var bpm: Double?
    /// Rounded to 0.01 (what the tempo box shows and takes) so it doesn't re-render every frame.
    var effectiveBPM: Double?
    var rate = 1.0
    var pitch = 0.0
    var pitchRange = 6.0
    var cuePoint = 0.0
    var hotcues = PerformHotCues()
    var loopBeats: Double?
    /// Beats asked for when the loop was cut short to fit before the end of the track.
    var loopAsked: Double?
    /// The loop running is the one the `beats` key starts: that key lights, and switches it off again.
    func isLooping(_ beats: Double) -> Bool { loopBeats != nil && (loopBeats == beats || loopAsked == beats) }
    var volume = 1.0
    var xfAssign: CrossfaderSide = .a
    var eqHigh = 0.5, eqMid = 0.5, eqLow = 0.5
    /// The gain knob (0.5 = automatic gain alone) and the automatic part, dB.
    var trim = 0.5
    var autoGainDb = 0.0
    var filter = 0.5
    /// XDJ-AZ additions: tempo master, slip mode, quantize, memory cues (seconds).
    var master = false
    var slip = false
    /// Where the deck lands when slip ends (seconds), while slip is on and diverted; nil otherwise.
    var slipPosition: Double?
    var quantize = false
    var memoryCues: [Double] = []
    /// [sync] Plays/syncs to its dynamic grid; the track has one; the beat here is low-confidence.
    var gridDynamic = false
    var hasDynamicGrid = false
    var gridUnsure = false
    /// KEY SHIFT and key sync: semitones on top of the track's key.
    var keyShift = 0.0

    var loaded: Bool { status == .ready }
}

struct PerformMixerUI: Equatable {
    var crossfader = 0.5
    var master = 0.8
    var phones = 0.8
    var cueMix = 0.5
    var mode: HeadphoneMode = .blend
    var masterCue = false
}

struct PerformOutputInfo: Equatable {
    var device: String?
    var sampleRate = 0
    var bufferFrames: Int?
    var deviceSampleRate: Int?
    var resampling = false
    var switches = 0
    var lastEvent: String?
    var error: String?
    var bufferNote: String?
    var load: Float = 0
    var loadMax: Float = 0
    /// [audioout] Device UID, fallback message, live pairs (0-based; master nil = stereo headphone mix).
    var uid: String?
    var fallback: String?
    var masterPair: Int?
    var phonesPair: Int?
}

struct PerformMidiInfo: Equatable {
    var connected = false
    var port: String?
    var shift = false
    var vinyl = false
    var ports: [String] = []
    /// Newest first, at most 40.
    var recent: [Entry] = []
    struct Entry: Equatable, Identifiable {
        var id: Int
        var bytes: String
        var command: String?
        var note: String?
    }
}

/// Frame-time statistics of the Perform screen's display loop.
struct PerformPerfStats: Equatable {
    var fps = 0.0
    /// Main-thread time inside the frame callback (the draw), ms.
    var avgMs = 0.0
    var maxMs = 0.0
    /// Frames the display link skipped (a vsync with no frame) since the screen opened.
    var hitches = 0
    var frames = 0
    var refreshHz = 0.0
}

/// Anything drawn every display frame (Metal waveforms, live labels, meters).
@MainActor protocol PerformFrameSink: AnyObject {
    func render(_ m: PerformModel)
}

// MARK: - The model

/// Perform: one engine for the app's lifetime, the decks' Summit track ids, cue persistence, and the state the views
/// draw. Per-frame values (playheads, levels, times) are never observed by SwiftUI: FrameSinks pull them in the
/// display-link callback. Discrete state (`decks`, `mixer`) is assigned only when it changes.
@MainActor @Observable
final class PerformModel {
    static let shared = PerformModel()

    // Observed, changes rarely.
    private(set) var audioOn = false
    private(set) var engineError: String?
    // [decks] The engine has 8 decks; the screen shows 2, 4 or 6 (`deckCount`). Arrays are always 6 long.
    static let maxDecks = 6
    /// [r36] The deck counts the screen can show (4 channels max), and the smallest one that shows deck `d`.
    static let deckCounts = [2, 4]
    static func countShowing(_ d: Int) -> Int { deckCounts.first { $0 > d } ?? (deckCounts.last ?? maxDecks) }
    /// [crashproof] A deck index every per-deck array can take (UI, controller maps, engine events, undo).
    static func isDeck(_ d: Int) -> Bool { (0..<maxDecks).contains(d) }
    /// [crashproof] A hot-cue pad index (8 pads).
    nonisolated static func isPad(_ i: Int) -> Bool { (0..<8).contains(i) }
    /// [perfwave] One observation scope per deck: a knob turned on deck A (EQ / filter sweeps from a controller, a
    /// synced deck's pitch) re-evaluates only the views that read deck A, not every deck and the mixer.
    let decks = PerformDecks(count: PerformModel.maxDecks)
    /// The mixer as SwiftUI observes it: [livelayer] its levels (crossfader, master, phones, cue mix) stay at their
    /// defaults here (a sweep is drawn by the live faders / knobs, not SwiftUI); `mixerNow` has the current values.
    private(set) var mixer = PerformMixerUI()
    /// [livelayer] The current mixer, read without observation (frame sinks, commands).
    @ObservationIgnored private(set) var mixerNow = PerformMixerUI()
    private func publishMixer(_ m: PerformMixerUI) {
        mixerNow = m
        var core = m
        let d = PerformMixerUI()
        core.crossfader = d.crossfader; core.master = d.master; core.phones = d.phones; core.cueMix = d.cueMix
        if core != mixer { mixer = core }
    }
    private(set) var trackIDs: [String?] = Array(repeating: nil, count: PerformModel.maxDecks)
    private(set) var loadingIDs: [String?] = Array(repeating: nil, count: PerformModel.maxDecks)
    private(set) var deckErrors: [String?] = Array(repeating: nil, count: PerformModel.maxDecks)
    /// [beatlab] Per deck: the loaded track's static-grid fit when it is poor (STATIC is dimmed, with the number in
    /// its tooltip); nil = fine, a constant track, or nothing loaded.
    var poorStaticFit: [Double?] = Array(repeating: nil, count: PerformModel.maxDecks)
    /// [onebar] Per deck: why the loaded track's grid still needs checking (`CorePlayedGrid.why`); nil = it doesn't.
    var gridCheck: [String?] = Array(repeating: nil, count: PerformModel.maxDecks)
    /// Decks on screen: 2 or 4 (remembered). Bundled app defaults to 4-channel mixing; bare test runs keep 2.
    /// [akdecks] Remembered in `FastPrefs` (a write to `UserDefaults.standard` re-renders every `@AppStorage` view in
    /// the window: a 2 ⇄ 4 switch laid the whole window out twice); the old standard key is read once.
    static let defaultDeckCount = Bundle.main.bundleURL.pathExtension == "app" ? 4 : 2
    var deckCount: Int = {
        let n = (FastPrefs.store.object(forKey: "perform.decks") as? Int) ?? UserDefaults.standard.integer(forKey: "perform.decks")
        if PerformModel.deckCounts.contains(n) { return n }
        if n > 4 { return 4 }
        return PerformModel.defaultDeckCount
    }() {
        didSet {
            guard deckCount != oldValue else { return }
            if !Self.isSnapshot { FastPrefs.store.set(deckCount, forKey: "perform.decks") }
            updateReference()
        }
    }
    /// [xdjaz] XDJ-AZ status and its controller-check log (refreshed while telemetry shows).
    private(set) var az: XdjAzState?
    private(set) var output = PerformOutputInfo()
    private(set) var midi = PerformMidiInfo()
    private(set) var perf = PerformPerfStats()
    /// The deck you're hearing (for "Matches"): playing and loudest, else the last loaded.
    private(set) var reference: Int?
    /// Which side of the crossfader each deck is on (a controller can change it).
    enum CrossSide: String { case a, thru, b }
    @ObservationIgnored private(set) var crossSide: [CrossSide] = (0..<PerformModel.maxDecks).map { $0 % 2 == 0 ? .a : .b }
    /// Playing with its fader and the crossfader letting it through: the room can hear it.
    private(set) var onAir = Array(repeating: false, count: PerformModel.maxDecks)
    var dismissedEngineError: String?
    /// Bumped to shake a deck / control that refused an action.
    private(set) var shake = Array(repeating: 0, count: PerformModel.maxDecks)
    /// [fourdeck] Beat jump size per deck, in beats (the ◀ n ▶ control; cycles through `jumpSizes`).
    var jumpBeats = Array(repeating: 4.0, count: PerformModel.maxDecks)
    static let jumpSizes: [Double] = [1.0 / 16, 1.0 / 8, 1.0 / 4, 1.0 / 2, 1, 2, 4, 8, 16, 32, 64]
    @ObservationIgnored private var faderRefusedAt = Array(repeating: 0.0, count: PerformModel.maxDecks)
    /// Software tempo-fader soft-takeover (pickup) state per deck.
    @ObservationIgnored var pitchFaderPos = Array(repeating: 0.0, count: PerformModel.maxDecks)
    @ObservationIgnored var pitchNeedsPickup = Array(repeating: false, count: PerformModel.maxDecks)
    @ObservationIgnored private var pitchSyncPendingUntil = Array(repeating: 0.0, count: PerformModel.maxDecks)
    var genres: [String: String] = [:]
    /// Snapshot "mid-drag" rendering.
    var demoDrag = false
    var telemetryVisible = false
    @ObservationIgnored nonisolated(unsafe) private var practiceObserver: NSObjectProtocol?

    init() {
        practiceObserver = NotificationCenter.default.addObserver(
            forName: PracticeMode.changedNotification,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated {
                self?.engine?.setXdjAzPracticeMode(PracticeMode.shared.enabled)
            }
        }
    }

    deinit {
        if let practiceObserver {
            NotificationCenter.default.removeObserver(practiceObserver)
        }
    }

    // Per frame (not observed).
    @ObservationIgnored private(set) var engine: Engine?
    /// [sync] For waveform beat lines (read-only use from the wave views).
    var engineForGrid: Engine? { engine }
    @ObservationIgnored private(set) var frame: EngineFrame?
    @ObservationIgnored private(set) var time: Double = 0
    @ObservationIgnored private(set) var playhead = Array(repeating: 0.0, count: PerformModel.maxDecks)
    @ObservationIgnored private(set) var waveforms: [Waveform?] = Array(repeating: nil, count: PerformModel.maxDecks)
    @ObservationIgnored private(set) var waveGen: [UInt64] = Array(repeating: 0, count: PerformModel.maxDecks)
    @ObservationIgnored private var smoothers = Array(repeating: PlayheadSmoother(), count: PerformModel.maxDecks)
    /// [xdjaz] Registered browser panes in MRU order (Perform + Lighting windows/tabs can coexist).
    @ObservationIgnored var browserHooks: [PerformBrowserHook] = []
    /// Active browser hook for LOAD, TRACK SEARCH, and browse (compat wrapper over `browserHooks`).
    var browserHook: PerformBrowserHook? {
        get { activeBrowserHook() }
        set {
            if let h = newValue {
                registerBrowserHook(h, claim: true)
            } else {
                browserHooks.removeAll()
            }
        }
    }
    @ObservationIgnored private var sinks: [PerformWeakSink] = []
    @ObservationIgnored private var driver: FrameDriver?
    @ObservationIgnored private var slowTimer: Timer?
    @ObservationIgnored private var controllerTimer: Timer?
    @ObservationIgnored private var slowBusy = false
    /// Automatic `.latencyCritical` playback activity held while any deck is playing.
    @ObservationIgnored private var playbackActivity: NSObjectProtocol?
    /// [swcpu] Perform is the screen on show (`PKScreenView.setActive`).
    @ObservationIgnored var screenShown = false
    @ObservationIgnored private var holds: [String: Double] = [:]
    @ObservationIgnored private var lastLoaded: Int?
    /// The library's cues of each deck's track, as last read or written (nil while restoring: no saves).
    @ObservationIgnored private var savedCues: [PerformCues?] = Array(repeating: nil, count: PerformModel.maxDecks)
    /// What the deck itself held when they were last compared: only what changed since is written.
    @ObservationIgnored private var cueBase: [PerformCues?] = Array(repeating: nil, count: PerformModel.maxDecks)
    /// The engine's load the deck's track came with (`DeckFrame.loadGen`): another track's cues are never saved under it.
    @ObservationIgnored private var trackGen: [UInt64] = Array(repeating: 0, count: PerformModel.maxDecks)
    /// Decks doubled from another one since their last load.
    @ObservationIgnored private var doubledFrom: [Int?] = Array(repeating: nil, count: PerformModel.maxDecks)
    @ObservationIgnored private var cueWrite: Task<Void, Never>?
    @ObservationIgnored private var cueSaveTask: [Task<Void, Never>?] = Array(repeating: nil, count: PerformModel.maxDecks)
    @ObservationIgnored private var loadTokens = Array(repeating: 0, count: PerformModel.maxDecks)
    /// Which load of deck `d` counts (tests).
    func loadToken(_ d: Int) -> Int { loadTokens[d] }
    @ObservationIgnored private var midiLogSeq = 0
    @ObservationIgnored private var lastMidiKey = ""
    @ObservationIgnored private var sentHotcueGate: Bool?
    @ObservationIgnored private var sentAutoCue: PerformFocus.AutoCue?
    @ObservationIgnored private var sentVinylBrake: Double?
    @ObservationIgnored private var sentVinylStart: Double?
    @ObservationIgnored private var lastEngineAutoCue: PerformFocus.AutoCue?

    // Stats.
    @ObservationIgnored private var statFrames = 0
    @ObservationIgnored private var statSum = 0.0
    @ObservationIgnored private var statMax = 0.0
    @ObservationIgnored private var statStart = 0.0
    @ObservationIgnored private var lastTarget = 0.0
    @ObservationIgnored private var prevInterval = 0.0
    @ObservationIgnored private var lastDriverRate: FrameDriver.Rate?
    @ObservationIgnored private var hitchCount = 0
    @ObservationIgnored private var totalFrames = 0
    @ObservationIgnored private var lastInterval = 1.0 / 60
    @ObservationIgnored private var perfLog = ProcessInfo.processInfo.environment["SUMMIT_PERF"] != nil
    @ObservationIgnored private var perfLogAt = 0.0

    // App services (attached by the screen).
    @ObservationIgnored var api: APIClient?
    @ObservationIgnored weak var library: LibraryStore?
    @ObservationIgnored weak var playlists: PlaylistStore?
    @ObservationIgnored weak var player: PlayerStore?
    @ObservationIgnored weak var toasts: ToastCenter?
    @ObservationIgnored weak var undoManager: UndoManager?

    static let isSnapshot = CommandLine.arguments.contains("--snapshot")
    /// SUMMIT_PERFORM_VOLUME caps master and headphone volume (testing: ≤ 0.05).
    static let volumeCap: Double? = ProcessInfo.processInfo.environment["SUMMIT_PERFORM_VOLUME"].flatMap(Double.init)

    var audioOffPref: Bool {
        get { UserDefaults.standard.bool(forKey: "perform.audioOff") }
        set { UserDefaults.standard.set(newValue, forKey: "perform.audioOff") }
    }

    func attach(api: APIClient, library: LibraryStore, playlists: PlaylistStore, player: PlayerStore, toasts: ToastCenter,
                undo: UndoManager) {
        self.api = api; self.library = library; self.playlists = playlists; self.player = player
        self.toasts = toasts; undoManager = undo
        let out = AudioOutputModel.shared   // [audioout] device list, auto-switch, the normal player's device
        out.toasts = toasts; out.player = player
        out.apply()
        out.startListening()
        if genres.isEmpty {
            Task { [weak self] in
                if let g = try? await api.performGenres() { self?.genres = g }
            }
        }
    }

    // MARK: engine lifecycle

    /// Start the engine if it isn't running (first visit; Start audio; loading a track). It doesn't wait for the sound
    /// device: one that takes longer than a moment is opened while the decks run without sound, and `output.error` says so.
    func startAudio() {
        guard engine == nil else { return }
        if let p = pendingEngine {   // [warmups] a background start is under way: wait briefly, never wedge @MainActor
            if p.done.wait(timeout: .now() + .milliseconds(500)) == .success {
                pendingEngine = nil
                adopt(p.result)
            } else {
                RuntimeWatchdog.shared.logEvent("startAudio deferred: background Engine init still running")
            }
            return
        }
        startAudioInBackground()
    }

    /// Asynchronously ensures the audio engine is created/adopted off `@MainActor` without aborting on slow USB drivers.
    func ensureEngine() async -> Engine? {
        if let engine { return engine }
        if pendingEngine == nil { startAudioInBackground() }
        guard let p = pendingEngine else { return engine }
        let res = await withCheckedContinuation { (cont: CheckedContinuation<Result<Engine, Error>, Never>) in
            DispatchQueue.global(qos: .userInitiated).async {
                p.waitForCompletion()
                cont.resume(returning: p.result)
            }
        }
        if let engine { return engine }
        if pendingEngine === p {
            pendingEngine = nil
            adopt(res)
        }
        return engine
    }

    /// [warmups] Perform's first show: the engine is made off the main thread (`Engine` may be created on any thread;
    /// 4 ms with the null output, more opening a device), then adopted on main. A `startAudio()` meanwhile waits
    /// for it instead of opening a second one.
    func startAudioInBackground() {
        guard engine == nil, pendingEngine == nil else { return }
        let cfg = engineConfig()
        let p = PendingEngine()
        pendingEngine = p
        DispatchQueue.global(qos: .userInitiated).async {
            p.result = Result { try Engine(cfg) }
            p.markFinished()
            onMainLoop { [weak self] in
                guard let self, self.pendingEngine === p else { return }   // ensureEngine()/startAudio() took it already
                self.pendingEngine = nil
                self.adopt(p.result)
            }
        }
    }
    private final class PendingEngine: @unchecked Sendable {
        var result: Result<Engine, Error> = .failure(CancellationError())
        let done = DispatchSemaphore(value: 0)
        private let lock = NSLock()
        private var finished = false
        private var waiters: [DispatchSemaphore] = []
        func markFinished() {
            lock.lock()
            finished = true
            let list = waiters
            waiters.removeAll()
            lock.unlock()
            done.signal()
            for w in list { w.signal() }
        }
        func waitForCompletion() {
            let sem = DispatchSemaphore(value: 0)
            lock.lock()
            if finished { lock.unlock(); return }
            waiters.append(sem)
            lock.unlock()
            sem.wait()
        }
    }
    @ObservationIgnored private var pendingEngine: PendingEngine?

    /// UI tests never open the real output, however they were launched (uiqa.sh, a debugger, a bare test binary).
    /// [ctlview] A test or a snapshot: no sound device, and no controller of the Mac's is looked for.
    static var nullOutput: Bool {
        let env = ProcessInfo.processInfo.environment
        return isSnapshot || env["SUMMIT_PERFORM_OUTPUT"] == "null" || env["SUMMIT_UIQA"] != nil
    }

    /// The engine's config, with the picked output handed over before its first open.
    private func engineConfig() -> Engine.Config {
        let null = Self.nullOutput
        let out = AudioOutputModel.shared   // [audioout] first open already on the picked device
        if !null {
            Engine.setInitialOutputPick(device: out.choice.uid, pairs: out.choice.pairs)
            Engine.setInitialOutputRate(out.rememberedRate)   // [audit] the controller isn't plugged in yet: its rate
        }
        return null ? .null : Engine.Config(bufferFrames: out.buffer)   // [r35] nil = the engine's default
    }

    private func adopt(_ r: Result<Engine, Error>) {
        guard engine == nil else { return }
        do {
            let e = try r.get()
            let out = AudioOutputModel.shared
            engine = e
            if !Self.nullOutput {   // what went wrong with the sound in a real set, readable afterwards
                e.healthLog(to: FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Library/Logs/Summit.log"))
            }
            // [sw-bugs] Not just `engine`: the output picked while this engine was being made (in the background) reaches it.
            out.attach(engine: e)
            e.setXdjAzPracticeMode(PracticeMode.shared.enabled)
            sentHotcueGate = nil; sentAutoCue = nil; sentVinylBrake = nil; sentVinylStart = nil; lastEngineAutoCue = nil
            sendDeckPrefs()
            audioOn = true
            SamplerModel.shared.engineStarted(e)   // [sampler]
            CtlModel.shared.engineStarted(e)   // Controllers agent: the user's saved controller map
            engineError = nil
            audioOffPref = false
            if let cap = Self.volumeCap {
                e.trySend(.masterVolume(min(mixerNow.master, cap)))
                e.trySend(.headphoneVolume(min(mixerNow.phones, cap)))
            }
            if bringSettingsBack { bringSettingsBack = false; sendSettings(e) }
            startSlowTimer()
            makeDriver()
            pausePlayer()
        } catch {
            engineError = PerfS.engineFailed(error.localizedDescription)
            audioOn = false
        }
    }

    /// Never two audio paths: the normal player pauses while the decks' audio is on (QA P1-1). With Perform's audio
    /// off (Stop Audio, or never started) the normal player plays freely, on every screen: Perform stays alive behind
    /// other screens (KeepAlive), so its "pause on play" hook must not fire then.
    func pausePlayer() {
        guard audioOn, engine != nil, let player, player.isPlaying else { return }
        player.pause()
        toasts?.show(PerfS.playerPaused)
    }

    /// The decks go out one by one and an outside mixer mixes them (XDJ-AZ): Summit's own master isn't what the room hears.
    var mixesOutside: Bool { az?.live == true && az?.audio == true }

    /// A deck is playing now (asked of the engine: `decks` is up to 0.3 s behind while another screen shows).
    var deckPlaying: Bool {
        guard let f = engine?.snapshot() else { return false }
        return (0..<Self.maxDecks).contains { f.deck($0).isPlaying }
    }

    /// [audit] Nothing is loaded, loading, sounding or recording: safe to swap the engine for one at another rate.
    var idleForNewEngine: Bool {
        guard engine != nil, pendingEngine == nil, !RecModel.shared.isRecording else { return false }
        guard trackIDs.allSatisfy({ $0 == nil }), loadingIDs.allSatisfy({ $0 == nil }) else { return false }
        let l = frame?.masterLevel ?? (left: 0, right: 0)
        return max(l.left, l.right) < 1e-4   // (a sampler pad or a tail still sounding)
    }

    /// [audit] The output runs at another rate than the engine and nothing is loaded: a new engine at the output's
    /// rate, so nothing is converted twice. Never while anything is loaded, sounding or recording. Tried once for
    /// each output and rate.
    func matchOutputRateIfIdle(_ out: PerformOutputInfo) {
        guard let rate = AudioOutputLogic.betterRate(engine: out.sampleRate, device: out.deviceSampleRate, resampling: out.resampling, fallback: out.fallback) else {
            if !out.resampling { rateTried = nil }
            return
        }
        let key = "\(out.uid ?? "")|\(rate)"
        guard rateTried != key, idleForNewEngine else { return }
        rateTried = key
        restartEngine()
    }
    @ObservationIgnored private var rateTried: String?

    /// A new engine in place of the running one, quietly (the caller made sure nothing is loaded or sounding).
    func restartEngine() {
        guard engine != nil, pendingEngine == nil else { return }
        // The mixer and the decks' settings as they stand go to the new engine.
        if let f = engine?.snapshot() { sync(f) }
        bringSettingsBack = true
        driver?.stop()
        driver = nil
        engine = nil
        frame = nil
        az = nil
        slowTimer?.invalidate(); slowTimer = nil
        controllerTimer?.invalidate(); controllerTimer = nil
        startAudio()
    }

    /// A new engine starts at its own defaults: the next one gets what the screen shows (`mixerNow`, `decks`).
    @ObservationIgnored private var bringSettingsBack = false
    private func sendSettings(_ e: Engine) {
        let cap = Self.volumeCap ?? 1, m = mixerNow
        e.trySend(.masterVolume(min(m.master, cap))); hold("master")
        e.trySend(.headphoneVolume(min(m.phones, cap))); hold("phones")
        e.trySend(.cueMix(m.cueMix)); hold("cuemix")
        e.trySend(.crossfader(m.crossfader)); hold("xf")
        e.trySend(.headphoneMode(m.mode))
        for d in 0..<Self.maxDecks {
            let x = decks[d]
            e.trySend(.volume(deck: d, value: x.volume)); hold("vol\(d)")
            for (band, v, k) in [(EQBand.low, x.eqLow, "low"), (.mid, x.eqMid, "mid"), (.high, x.eqHigh, "hi")] {
                e.trySend(.eq(deck: d, band: band, value: v)); hold("\(k)\(d)")
            }
            e.trySend(.filter(deck: d, value: x.filter)); hold("flt\(d)")
            e.trySend(.pitchRange(deck: d, percent: x.pitchRange))
            e.trySend(.pitch(deck: d, value: x.pitch)); hold("pitch\(d)")
            e.trySend(.keylock(deck: d, on: x.keylock))
            e.trySend(.pfl(deck: d, on: x.pfl))
            for json in [#"{"type":"slip","deck":\#(d),"on":\#(x.slip)}"#, #"{"type":"quantize","deck":\#(d),"on":\#(x.quantize)}"#,
                         #"{"type":"crossfader_assign","deck":\#(d),"side":"\#(crossSide[d].rawValue)"}"#] { try? e.send(json: json) }
        }
    }
    /// What stays set on a deck when its track goes with the audio.
    private static func settings(of x: PerformDeckUI) -> PerformDeckUI {
        var n = PerformDeckUI()
        n.volume = x.volume; n.eqLow = x.eqLow; n.eqMid = x.eqMid; n.eqHigh = x.eqHigh; n.filter = x.filter
        n.pitchRange = x.pitchRange; n.keylock = x.keylock; n.pfl = x.pfl; n.slip = x.slip; n.quantize = x.quantize
        if !x.synced, abs(x.pitch) <= 1 { n.pitch = x.pitch; n.rate = 1 + x.pitch * x.pitchRange / 100 }   // (a synced deck's tempo was another deck's)
        return n
    }

    /// Stop audio from somewhere without the header's two-step button (⌘K): while a deck plays or a recording runs it
    /// takes a second, deliberate click.
    func stopAudioAsking() {
        guard deckPlaying || RecModel.shared.isRecording else { stopAudio(); return }
        toasts?.show(RecModel.shared.isRecording ? PerfS.stopAudioAskRec : PerfS.stopAudioAsk, action: PerfS.stopAudio) { [weak self] in self?.stopAudio() }
    }

    /// Stop audio: drop the engine (frees the sound card, empties both decks). Undo starts it again and reloads.
    func stopAudio() {
        pendingEngine = nil   // [warmups] a background start still under way is dropped when it lands
        guard let e = engine else { return }
        let now = e.snapshot()   // (`playhead` stands still while another screen shows)
        let restore = (0..<Self.maxDecks).compactMap { d -> (Int, String, Double)? in
            trackIDs[d].map { (d, $0, now.deck(d).position(at: Engine.hostTime())) }
        }
        for d in 0..<Self.maxDecks { saveCuesNow(d) }
        sync(e.snapshot())
        bringSettingsBack = true
        driver?.stop()
        driver = nil
        let wasRecording = RecModel.shared.isRecording
        if wasRecording { RecModel.shared.audioEnding(e) }
        engine = nil
        frame = nil
        audioOn = false
        audioOffPref = true
        let n = Self.maxDecks
        trackIDs = Array(repeating: nil, count: n); loadingIDs = Array(repeating: nil, count: n)
        deckErrors = Array(repeating: nil, count: n)
        for d in 0..<n { forgetCues(d); PerformStemsModel.shared.deckEjected(d) }
        trackGen = Array(repeating: 0, count: n)   // (the next engine counts its loads from the start)
        waveforms = Array(repeating: nil, count: n)
        waveGen = Array(repeating: 0, count: n)
        for d in decks.indices {
            decks[d] = Self.settings(of: decks[d])
            clearPitchPickup(d, pos: decks[d].pitch)
        }
        onAir = Array(repeating: false, count: n)
        for d in loadTokens.indices { loadTokens[d] += 1 }   // [sw-bugs] a load still under way must not fill a deck of the stopped audio
        az = nil
        slowTimer?.invalidate(); slowTimer = nil
        controllerTimer?.invalidate(); controllerTimer = nil
        updatePlaybackActivity(anyPlaying: false)
        renderSinks()
        if !restore.isEmpty {
            toasts?.show(wasRecording ? PerfS.audioStoppedRec : PerfS.audioStopped, undo: { [weak self] in
                guard let self else { return }
                self.startAudio()
                for (d, id, pos) in restore where self.trackIDs[d] == nil && self.loadingIDs[d] == nil { self.load(id, deck: d, seekTo: pos, play: false) }
            })
        }
    }

    // MARK: frame loop

    /// The screen's host view appeared: drive frames from its display.
    func attachDisplay(_ view: NSView) {
        displayView = view
        makeDriver()
    }

    func detachDisplay() {
        displayView = nil
        driver?.stop()
        driver = nil
        RuntimeWatchdog.shared.notePerformFrame(playing: false, visible: false)
    }

    @ObservationIgnored private weak var displayView: NSView?
    /// The view whose display drives frames now (Lighting agent: other screens' hosts only detach their own).
    var drivingView: NSView? { displayView }

    private func makeDriver() {
        driver?.stop()
        driver = nil
        guard let engine, let view = displayView, !Self.isSnapshot else { return }
        let d = FrameDriver(engine: engine, view: view) { [weak self] f, t in self?.onFrame(f, t) }
        d.onShown = { [weak self] in
            self?.resetFrameIntervalState()
            self?.wake()
        }
        d.onHidden = { [weak self] in
            self?.resetFrameIntervalState()
            PerformWaveClock.shared.release()
            RuntimeWatchdog.shared.notePerformFrame(playing: false, visible: false)
        }
        driver = d
        resetStats()
        d.start()
    }

    var isDriving: Bool { driver?.isRunning == true }
    var isDrivingVisibly: Bool { driver?.isRunning == true && driver?.hidden == false }

    func addSink(_ s: PerformFrameSink) {
        sinks.removeAll { $0.value == nil || $0.value === s }
        sinks.append(PerformWeakSink(value: s))
    }

    /// [perfui] Sinks on a kept-alive screen that is hidden (KeepAlive) are skipped by the frame loop.
    @ObservationIgnored private var suspendedSinks = Set<ObjectIdentifier>()

    func setSink(_ s: PerformFrameSink, suspended: Bool) {
        let id = ObjectIdentifier(s)
        if suspended { suspendedSinks.insert(id) } else if !suspendedSinks.isEmpty, !heldSinks.contains(id) { suspendedSinks.remove(id) }
    }
    /// [akdecks] Sinks of a hidden AppKit screen's SwiftUI islands: suspended until released, whatever the islands'
    /// own updates ask (their `screenActive` no longer flips on a hide).
    @ObservationIgnored private var heldSinks = Set<ObjectIdentifier>()
    func holdSinks(_ ss: [PerformFrameSink], suspended: Bool) {
        for s in ss {
            let id = ObjectIdentifier(s)
            if suspended { heldSinks.insert(id); suspendedSinks.insert(id) } else { heldSinks.remove(id); suspendedSinks.remove(id) }
        }
    }

    @inline(__always) private func renderAll() {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        defer { CATransaction.commit() }
        if suspendedSinks.isEmpty {
            for s in sinks { s.value?.render(self) }
        } else {
            for s in sinks { if let v = s.value, !suspendedSinks.contains(ObjectIdentifier(v)) { v.render(self) } }
        }
    }

    func removeSink(_ s: PerformFrameSink) {
        sinks.removeAll { $0.value == nil || $0.value === s }
        suspendedSinks.remove(ObjectIdentifier(s)); heldSinks.remove(ObjectIdentifier(s))
    }

    private func onFrame(_ f: EngineFrame, _ t: Double) {
        let t0 = CACurrentMediaTime()
        lastFrameAt = t0
        frame = f
        time = t
        for d in 0..<Self.maxDecks { playhead[d] = smoothers[d].position(f.deck(d), at: t) }
        sync(f)
        var anyPlaying = false
        for d in 0..<Self.maxDecks where f.deck(d).isPlaying { anyPlaying = true; break }
        RuntimeWatchdog.shared.notePerformFrame(playing: anyPlaying, visible: isDrivingVisibly, now: t0)
        // [xdjaz] Poll controller requests on every frame (pe_controller_events_pending is ~100 ns).
        pollControllerEvents()
        renderAll()
        updateIdle(f)
        record(t0: t0, target: t)
    }

    // MARK: idle frame rate [uifix]

    @ObservationIgnored private var activeUntil = 0.0
    /// [swcpu] `sync` published a deck or mixer change since the last `updateIdle`.
    @ObservationIgnored private var discreteChanged = false
    @ObservationIgnored private var lastFrameAt = 0.0
    @ObservationIgnored private var lastPositions = Array(repeating: Double.nan, count: PerformModel.maxDecks)

    /// Something moved or the user touched a moving part (waveform scrub / zoom, a deck command): full frame rate now,
    /// for at least 1.5 s.
    func wake() {
        activeUntil = max(activeUntil, CACurrentMediaTime() + 1.5)
        if let driver, driver.rate != .full { driver.rate = .full }
    }

    /// [swcpu] Tests: the window can't be seen (what the driver does on an occlusion change in the app).
    func setWindowHiddenForTesting(_ on: Bool) { driver?.setHidden(on) }
    /// The frame loop's rate now (tests).
    var frameRate: FrameDriver.Rate? { driver?.rate }

    /// Is the frame driver in its idle rate (tests)?
    var isIdleRate: Bool { driver?.idle == true }

    /// Nothing moving (no deck playing, no playhead moving, meters at rest, lighting off): drop the display loop to
    /// FrameDriver.idleHz. Anything moving brings it straight back.
    private func updateIdle(_ f: EngineFrame) {
        let now = CACurrentMediaTime()
        var moving = false
        for d in 0..<Self.maxDecks {
            let x = f.deck(d)
            if x.isPlaying { moving = true }
            if max(x.level.left, x.level.right) > 0.0005 { moving = true }
            let p = x.position
            if !(abs(p - lastPositions[d]) <= 1e-4) && !(p.isNaN && lastPositions[d].isNaN) { moving = true }
            lastPositions[d] = p
        }
        let lv = f.masterLevel, cl = f.cueLevel
        if max(lv.left, lv.right, cl.left, cl.right) > 0.0005 { moving = true }
        if discreteChanged { moving = true; discreteChanged = false }   // [swcpu] a knob or fader turned on the controller
        if moving { activeUntil = now + 1.5 }
        // [swcpu] Lights over paused decks: only the rig strips move, at 30 Hz (this held the whole loop at 120).
        let rate: FrameDriver.Rate = now <= activeUntil ? .full : LightModel.shared.isOn ? .ambient : .idle
        if let driver, driver.rate != rate { driver.rate = rate }
    }

    /// One frame on demand (snapshots, or when the engine is stopped).
    func renderSinks() {
        if let engine {
            let t = Engine.hostTime()
            let f = engine.snapshot()
            frame = f; time = t
            for d in 0..<Self.maxDecks { playhead[d] = smoothers[d].position(f.deck(d), at: t) }
            sync(f)
        }
        renderAll()
    }

    private func resetFrameIntervalState(now: Double = CACurrentMediaTime()) {
        statFrames = 0; statSum = 0; statMax = 0; statStart = now
        lastTarget = 0; prevInterval = 0
    }

    private func resetStats() {
        resetFrameIntervalState()
        lastDriverRate = nil
        hitchCount = 0; totalFrames = 0
    }

    /// [uifix] The latest one-second frame statistics, whether or not the controller panel shows them (tests, logs).
    @ObservationIgnored private(set) var lastPerf = PerformPerfStats()

    /// Update dropped-frame and FPS counters without counting occlusion pauses, sleep discontinuities,
    /// or `FrameDriver.Rate` transitions (idle 8 Hz <-> full 120 Hz) as dropped frames.
    @discardableResult
    func recordFrameTiming(drawMs: Double, target: Double, interval: Double, rate: FrameDriver.Rate, now: Double) -> PerformPerfStats? {
        if lastDriverRate != rate {
            lastDriverRate = rate
            lastTarget = target
            prevInterval = interval
            lastInterval = interval
            statFrames = 0; statSum = 0; statMax = 0; statStart = now
            return nil
        }
        statFrames += 1
        statSum += drawMs; statMax = max(statMax, drawMs)
        let expected = prevInterval > 0 ? prevInterval : interval
        if lastTarget > 0 {
            let gap = target - lastTarget
            // Gaps above 5 s represent sleep/occlusion discontinuities, not dropped frames; real live stalls
            // over 2 s are already recorded by RuntimeWatchdog.
            if expected > 0, gap.isFinite, gap > 5.0 {
                lastTarget = target
                prevInterval = interval
                lastInterval = interval
                statFrames = 0; statSum = 0; statMax = 0; statStart = now
                return nil
            }
            if expected > 0, gap.isFinite, gap > expected * 1.5, gap / expected < 1e6 {
                hitchCount += Int((gap / expected).rounded()) - 1
            }
        }
        totalFrames += 1
        lastTarget = target
        prevInterval = interval
        lastInterval = interval
        if now - statStart >= 1 {
            let p = PerformPerfStats(fps: Double(statFrames) / (now - statStart), avgMs: statSum / Double(max(statFrames, 1)),
                                     maxMs: statMax, hitches: hitchCount, frames: totalFrames, refreshHz: interval > 0 ? 1 / interval : 0)
            lastPerf = p
            statFrames = 0; statSum = 0; statMax = 0; statStart = now
            return p
        }
        return nil
    }

    private func record(t0: Double, target: Double) {
        let now = CACurrentMediaTime()
        let ms = (now - t0) * 1000
        let interval = driver?.frameInterval ?? lastInterval
        let rate = driver?.rate ?? .full
        guard let p = recordFrameTiming(drawMs: ms, target: target, interval: interval, rate: rate, now: now) else { return }
        // [uifix] Only telemetry shows it (no 1 Hz re-render otherwise), and at the idle rate it is
        // shown once ("idle") rather than every second: each update re-lays out the window.
        let idleNow = driver?.idle == true
        if telemetryVisible, !idleNow || abs(perf.refreshHz - p.refreshHz) > 0.5 { perf = p }
        if perfLog {
            FileHandle.standardError.write(String(format: "perf: %.1f fps (display %.0f Hz) frame cb avg %.3f ms max %.3f ms, hitches %d / %d frames, audio load %.1f%%\n",
                                                  p.fps, p.refreshHz, p.avgMs, p.maxMs, p.hitches, p.frames, Double(output.load) * 100).data(using: .utf8)!)
        }
    }

    // MARK: discrete state from the frame

    private func held(_ k: String) -> Bool { (holds[k] ?? 0) > CACurrentMediaTime() }
    private func hold(_ k: String) { holds[k] = CACurrentMediaTime() + 0.45 }

    private func sync(_ f: EngineFrame) {
        for d in 0..<Self.maxDecks {
            let x = f.deck(d)
            let old = decks[d]
            var n = PerformDeckUI()
            n.status = x.status
            n.loadGen = x.loadGen
            n.playing = x.isPlaying
            n.synced = x.synced
            n.gridDynamic = x.gridDynamic       // [sync]
            n.hasDynamicGrid = x.hasDynamicGrid
            n.gridUnsure = x.gridUnsure
            n.pfl = x.pfl
            n.keylock = x.keylock
            n.duration = x.duration
            n.bpm = x.bpm
            n.effectiveBPM = x.effectiveBPM.map { ($0 * 100).rounded() / 100 }
            n.keyShift = (x.keyShift * 100).rounded() / 100
            n.rate = (x.rate * 10000).rounded() / 10000
            n.pitchRange = x.pitchRange
            // [perfwave] quantised like rate: a synced deck's pitch jitters by ~1e-9 every frame (phase correction),
            // which republished `decks` (and re-laid out the whole window) on every frame
            n.pitch = held("pitch\(d)") ? old.pitch : (x.pitch * 1e6).rounded() / 1e6
            let nowTime = CACurrentMediaTime()
            let syncActive = x.synced || pitchSyncPendingUntil[d] > nowTime
            if x.synced { pitchSyncPendingUntil[d] = 0 }
            if !pitchNeedsPickup[d] {
                if syncActive && !held("pitch\(d)") && abs(n.pitch - pitchFaderPos[d]) > 0.025 {
                    setPitchNeedsPickup(d, true)
                } else if !held("pitch\(d)") {
                    pitchFaderPos[d] = n.pitch
                }
            } else if !held("pitch\(d)") && abs(n.pitch - pitchFaderPos[d]) <= 0.015 {
                setPitchNeedsPickup(d, false)
                pitchFaderPos[d] = n.pitch
            }
            n.cuePoint = x.cuePoint
            n.transport = x.transport
            n.atCue = x.atCue
            n.masterEligibility = x.masterEligibility
            for i in 0..<8 { n.hotcues[i] = x.hotcue(i) }
            n.loopBeats = x.loop.map { l in
                if l.beats > 0 { return l.beats }
                if let b = x.beatLength { return ((l.end - l.start) / b).rounded() }
                return 0
            }
            n.loopAsked = x.loopAsked
            n.volume = held("vol\(d)") ? old.volume : x.volume
            n.xfAssign = held("xfa\(d)") ? old.xfAssign : x.xfAssign
            n.eqHigh = held("hi\(d)") ? old.eqHigh : x.eqHigh
            n.eqMid = held("mid\(d)") ? old.eqMid : x.eqMid
            n.eqLow = held("low\(d)") ? old.eqLow : x.eqLow
            n.filter = held("flt\(d)") ? old.filter : x.filter
            n.trim = held("trim\(d)") ? old.trim : (PerfS.trimToKnob(x.trimDb) * 1e6).rounded() / 1e6
            n.autoGainDb = ((x.gainDb - x.trimDb) * 100).rounded() / 100
            let lean = (x.leanDb * 10).rounded() / 10
            if decks.knobs(d).peekLean() != lean { decks.knobs(d).leanDb = lean }
            n.master = x.isMaster
            n.slip = x.slip
            n.slipPosition = x.slip ? x.slipPosition : nil
            n.quantize = x.quantize
            n.memoryCues = old.memoryCues   // from the 4 Hz state (applySlow)
            if n != old {
                decks[d] = n
                discreteChanged = true
                deckChanged(d, old: old, new: n)
            }
        }
        let now = CACurrentMediaTime()
        for d in 0..<Self.maxDecks { decks.knobs(d).settle(now: now) }   // [livelayer]
        var m = PerformMixerUI()
        m.crossfader = held("xf") ? mixerNow.crossfader : f.crossfader
        m.master = held("master") ? mixerNow.master : f.masterVolume
        m.phones = held("phones") ? mixerNow.phones : f.headphoneVolume
        m.cueMix = held("cuemix") ? mixerNow.cueMix : f.cueMix
        m.mode = f.headphoneMode
        m.masterCue = held("mcue") ? mixerNow.masterCue : f.masterCue
        if m != mixerNow { publishMixer(m); updateReference(); discreteChanged = true }
        if !held("autoCue") {
            let engineAutoCue: PerformFocus.AutoCue = switch f.autoCue {
            case 1: .firstAudio
            case 2: .firstBeat
            default: .off
            }
            if engineAutoCue != lastEngineAutoCue {
                lastEngineAutoCue = engineAutoCue
                if PerformFocus.shared.autoCue != engineAutoCue {
                    sentAutoCue = engineAutoCue
                    PerformFocus.shared.autoCue = engineAutoCue
                }
            }
        }
        updateOnAir()
    }

    private func updatePlaybackActivity(anyPlaying: Bool) {
        if anyPlaying, playbackActivity == nil {
            playbackActivity = ProcessInfo.processInfo.beginActivity(
                options: [.userInitiated, .latencyCritical],
                reason: "Summit audio playback"
            )
        } else if !anyPlaying, let token = playbackActivity {
            ProcessInfo.processInfo.endActivity(token)
            playbackActivity = nil
        }
    }

    private func deckChanged(_ d: Int, old: PerformDeckUI, new: PerformDeckUI) {
        // A new track is live: fetch its waveform (zero-copy).
        if new.status == .ready, waveGen[d] != new.loadGen || waveforms[d] == nil {
            waveforms[d] = engine?.waveform(deck: d)
            waveGen[d] = new.loadGen
        } else if new.status == .empty {
            waveforms[d] = nil
            waveGen[d] = new.loadGen
        }
        if new.loadGen != old.loadGen { saveCuesNow(d, of: old) }   // (a double from the controller: the last edits of the track before it)
        if new.playing && !old.playing {
            player?.pause(); GridEditorAudition.deckStarted(); RecModel.shared.deckStarted()
            if d >= deckCount, Self.countShowing(d) > deckCount { deckCount = Self.countShowing(d) }   // started from the controller: never without its keys on screen
        }
        if new.playing != old.playing {
            let anyPlaying = decks.contains { $0.playing }
            updatePlaybackActivity(anyPlaying: anyPlaying)
            PerformBackgroundHold.shared.playbackChanged(anyPlaying: anyPlaying) // [crashproof] no analysis mid-mix
        }
        if new.status == .empty && old.status != .empty && loadingIDs[d] == nil {
            // Ejected (UI or controller): forget the track so no stale cue saves.
            trackIDs[d] = nil
            forgetCues(d)
            PerformStemsModel.shared.deckEjected(d)
            poorStaticFit[d] = nil   // [beatlab]
            gridCheck[d] = nil   // [onebar]
            clearPitchPickup(d)
        } else if new.status == .ready && new.loadGen != old.loadGen {
            clearPitchPickup(d, pos: new.pitch)
        }
        if let p = doubled[d], new.status == .ready, new.loadGen != trackGen[d] { adoptDoubled(d, p, gen: new.loadGen) }
        if new.hotcues != old.hotcues || new.cuePoint != old.cuePoint { scheduleCueSave(d) }
        if new.playing != old.playing || new.volume != old.volume || new.status != old.status || new.xfAssign != old.xfAssign { updateReference() }
    }

    /// Effective crossfader gain for deck `d`, honoring its `xfAssign` (A / THRU / B) plus reverse / disable.
    private func crossfaderGain(for d: Int) -> Double {
        let ao = AudioOutputModel.shared
        let side = decks[d].xfAssign
        if ao.crossfaderDisable || side == .thru { return 1.0 }
        let raw = min(max(mixerNow.crossfader, 0), 1)
        let x = ao.crossfaderReverse ? 1.0 - raw : raw
        switch side {
        case .thru: return 1.0
        case .a: return x <= 0.5 ? 1.0 : max(cos((x - 0.5) * .pi), 0)
        case .b: return x >= 0.5 ? 1.0 : max(cos((0.5 - x) * .pi), 0)
        }
    }

    /// How much of deck `d` its fader and the crossfader let through, 0...1. With the XDJ-AZ mixing, its faders decide and
    /// Summit isn't told where they stand: all of it.
    func heardGain(_ d: Int) -> Double {
        guard Self.isDeck(d) else { return 0 }
        if let az, az.live, az.audio { return 1 }
        let x = mixerNow.crossfader
        let xf: Double = switch crossSide[d] {
        case .a: x <= 0.5 ? 1 : cos((x - 0.5) * .pi)
        case .b: x >= 0.5 ? 1 : cos((0.5 - x) * .pi)
        case .thru: 1
        }
        return decks.knobs(d).peek(.volume) * xf
    }

    /// The signal in deck `d`'s channel now, before its fader, 0...1+ (read from the engine once per frame for all decks).
    func channelLevel(_ d: Int) -> Double {
        guard let engine, levels.indices.contains(d) else { return 0 }
        if levelsAt != time { levelsAt = time; engine.deckLevels(into: &levels) }
        return Double(levels[d])
    }
    @ObservationIgnored private var levels = [Float](repeating: 0, count: PerformModel.maxDecks)
    @ObservationIgnored private var levelsAt = -1.0

    private func updateOnAir() {
        for d in 0..<Self.maxDecks {
            let on = decks[d].playing && heardGain(d) > 0.02
            if on != onAir[d] { onAir[d] = on }
        }
    }

    private func updateReference() {
        var best: Int?
        var bestGain = 0.0
        // Only decks on screen: "Green = fits deck D" beside A and B alone says nothing.
        for d in 0..<deckCount where decks[d].playing && decks[d].loaded {
            let xf = crossfaderGain(for: d)
            let g = decks.knobs(d).peek(.volume) * decks.knobs(d).peek(.volume) * xf
            if best == nil || g > bestGain { best = d; bestGain = g }
        }
        if best == nil, let l = lastLoaded, l < deckCount, decks[l].loaded { best = l }
        if best == nil { best = (0..<deckCount).first { decks[$0].loaded } }
        if best != reference { reference = best }
    }

    // MARK: slow path (4 Hz, off main): output device, MIDI log, errors

    private func startSlowTimer() {
        slowTimer?.invalidate()
        let t = Timer(timeInterval: 0.25, repeats: true) { [weak self] _ in // ADR-0004
            MainActor.assumeIsolated { self?.slowTick() }
        }
        t.tolerance = 0.05   // [swcpu] wake with the other pollers
        RunLoop.main.add(t, forMode: .common)
        slowTimer = t
        controllerTimer?.invalidate()
        let ct = Timer(timeInterval: 1.0 / 60.0, repeats: true) { [weak self] _ in // ADR-0009
            MainActor.assumeIsolated { self?.pollControllerIfIdle() }
        }
        ct.tolerance = 0.004
        RunLoop.main.add(ct, forMode: .common)
        controllerTimer = ct
    }

    /// Lightweight 60 Hz poll active only while a controller is connected and the frame loop is idle/hidden.
    private func pollControllerIfIdle() {
        guard let engine, (az?.live == true || midi.connected) else { return }
        if !isDrivingVisibly || driver?.rate != .full {
            if engine.controllerEventsPending() {
                pollControllerEvents()
            }
        }
    }

    @ObservationIgnored private var lastHeard = 0.0
    /// [swperf] The decks the room hears: playing with the fader up and the crossfader not fully away.
    func audibleDecks() -> [Int] {
        return (0..<Self.maxDecks).filter { d in
            guard decks[d].playing, trackIDs[d] != nil else { return false }
            if mixesOutside { return true }
            let xf = crossfaderGain(for: d)
            return decks.knobs(d).peek(.volume) * xf > 0.1
        }
    }

    func slowTick() {
        let now = CACurrentMediaTime()   // [swperf] tracks heard tonight
        if lastHeard > 0 { PerformPlayed.shared.tick(audibleDecks().compactMap { trackIDs[$0] }, seconds: now - lastHeard) }
        lastHeard = now
        guard let engine else { return }
        // [swcpu] No frames are coming (another screen, or the window can't be seen: a paused display link still counts as
        // running): keep the decks' discrete state and the controller's requests going from here. Before, LOAD pressed
        // on the controller waited until Perform was shown again, then loaded.
        if now - lastFrameAt > 0.3 { renderSinksIfIdle(); if !Self.isSnapshot { pollControllerEvents() } }
        guard !slowBusy else { return }   // the status read below is still under way
        slowBusy = true
        let wantAz = true   // [xdjaz] status for the header button ([zerocopy] decoded only when it changed)
        let recent = telemetryVisible
        let gens = (0..<Self.maxDecks).map { loadingIDs[$0] == nil && doubled[$0] == nil ? trackGen[$0] : nil }   // whose memory cues this read can hold
        Task.detached(priority: .utility) { [engine] in
            let st = engine.status(recent: recent)   // [zerocopy] slim status, decoded only on a change
            let az = wantAz ? engine.xdjAzState(includeTelemetry: recent) : nil
            await MainActor.run { [weak self] in
                guard let self else { return }
                // [sw-bugs] Audio stopped (or restarted) while this was read: another engine's status, dropped.
                guard self.engine === engine else { self.slowBusy = false; return }
                self.applySlow(st, gens: gens)
                if let az, self.az != az {
                    let becameLive = az.live && self.az?.live != true
                    self.az = az
                    if az.live { CtlPads.shared.follow(az: az.padMode) }
                    if becameLive {
                        if self.deckCount < 4 { self.deckCount = 4 }
                        self.activeBrowserHook()?.onAzLive()
                    }
                }
            }
        }
    }

    /// While the Perform screen isn't showing, keep discrete state (cue saving, player pause) up to date.
    private func renderSinksIfIdle() {
        guard let engine else { return }
        if Self.isSnapshot { renderSinks(); return }
        let f = engine.snapshot()
        frame = f
        sync(f)
    }

    private func applySlow(_ st: EngineStatus?, gens: [UInt64?]) {
        slowBusy = false
        guard let st, engine != nil else { return }
        let o = st.output
        let out = PerformOutputInfo(device: o.device, sampleRate: st.sampleRate, bufferFrames: o.bufferFrames,
                             deviceSampleRate: o.deviceSampleRate, resampling: o.resampling, switches: o.switches,
                             lastEvent: AudioOutputLogic.named(o.lastEvent, choice: AudioOutputModel.shared.choice),
                             error: AudioOutputLogic.named(o.error, choice: AudioOutputModel.shared.choice), bufferNote: o.bufferNote,
                             load: ((frame?.load ?? 0) * 100).rounded() / 100, loadMax: ((frame?.loadMax ?? 0) * 100).rounded() / 100,   // [zerocopy] from the frame
                             uid: o.uid, fallback: AudioOutputLogic.named(o.fallback, choice: AudioOutputModel.shared.choice), masterPair: o.masterPair, phonesPair: o.phonesPair)   // [audioout]
        // [uifix] Publish only a real change: the load jitters around a rounding step 4× a second, which re-rendered the
        // header (and with it the window) for nothing. A load change counts from 2 points.
        var same = out; same.load = output.load; same.loadMax = output.loadMax
        if same != output || abs(out.load - output.load) >= 0.02 || abs(out.loadMax - output.loadMax) >= 0.02 { output = out }
        AudioOutputModel.shared.rememberRate(out)   // [audit]
        if out.resampling || rateTried != nil {   // (after this pass: it may swap the engine)
            onMainLoop { [weak self] in self?.matchOutputRateIfIdle(out) }
        }
        if out.fallback != AudioOutputModel.shared.lastSeenFallback || out.bufferNote != AudioOutputModel.shared.seenBufferNote { AudioOutputModel.shared.outputChanged(out) }   // [audioout]
        var m = midi
        m.connected = st.midi.connected
        m.port = st.midi.port
        m.shift = st.midi.shift
        m.vinyl = st.midi.vinyl
        if telemetryVisible {
            let rec = st.midi.recent
            let key = "\(rec.count)|\(rec.last?.bytes ?? "")|\(rec.last?.command ?? "")|\(rec.first?.bytes ?? "")"
            if key != lastMidiKey {
                lastMidiKey = key
                m.recent = rec.suffix(40).reversed().enumerated().map { k, e in
                    PerformMidiInfo.Entry(id: k, bytes: e.bytes, command: e.command, note: e.note)
                }
            }
        }
        if m != midi { midi = m }
        for d in 0..<min(st.decks.count, Self.maxDecks) {
            let err = st.decks[d].status == "error" ? (st.decks[d].error ?? PerfS.couldNotDecode) : nil
            if err != deckErrors[d] { deckErrors[d] = err }
            if let side = st.decks[d].crossfaderAssign.flatMap(CrossSide.init), side != crossSide[d] { crossSide[d] = side; updateReference(); updateOnAir() }
            // Read before this track was on the deck: the song before's memory cues, which would be saved into this one.
            guard trackIDs[d] == nil || gens[d] == trackGen[d] && doubled[d] == nil else { continue }
            let mem = st.decks[d].memoryCues ?? []
            if mem != decks[d].memoryCues { decks[d].memoryCues = mem; scheduleCueSave(d) }   // [xdjaz] saved with the cues
        }
    }

    // MARK: loading

    /// Load a Summit track onto a deck. Refuses to replace a playing deck unless `force`.
    func load(_ id: String, deck d: Int, force: Bool = false, seekTo: Double? = nil, play: Bool = false, announce: Bool = true) {
        guard Self.isDeck(d) else { return }   // [crashproof] deck index from UI, controller or engine
        guard let api else { return }
        let title = library?.track(id: id)?.title ?? id
        if decks[d].playing && !force {
            refuse(d, PerfS.deckPlaying(d, free: freeDeck(otherThan: d)))
            return
        }
        let previous: (String, Double)? = trackIDs[d].map { ($0, playhead[d]) }
        for o in 0..<Self.maxDecks where o == d || trackIDs[o] == id { saveCuesNow(o) }
        let hadPendingLoad = decks[d].status == .loading
        loadTokens[d] += 1
        let token = loadTokens[d]
        loadingIDs[d] = id
        doubledFrom[d] = nil
        deckErrors[d] = nil
        clearPitchPickup(d)
        wake()
        Task { [weak self] in
            guard let self else { return }
            guard let engine = await self.ensureEngine() else {
                guard self.loadTokens[d] == token else { return }
                self.loadingIDs[d] = nil
                self.deckErrors[d] = self.engineError ?? "no audio engine"
                return
            }
            var startedGen: UInt64?
            do {
                let info = try await api.performTrack(id)
                guard self.loadTokens[d] == token else { return }
                guard info.exists else { throw LoadError.missing(info.path) }
                self.trackIDs[d] = id
                self.forgetCues(d)
                // Start decode and immediately publish grids + track info so XDJ-AZ uploads once
                // instead of uploading blank metadata and re-uploading 5–10 ms later.
                let gen = try engine.startLoad(deck: d, path: info.path, bpm: info.bpm, lufs: info.lufs, truePeakDb: info.truePeakDb, hasGrid: info.grids != nil)
                startedGen = gen
                Self.sendGrids(engine, d, gen: gen, info.grids)   // [sync] static + dynamic grids
                self.sendTrackInfo(d, id: id, key: info.key, gen: gen)   // [xdjaz] titles, artwork and key for the AZ screens / key sync
                RecModel.shared.label(path: info.path, trackID: id) // [rec] names the file in the recording's tracklist
                let ready = try await engine.waitForLoad(deck: d, gen: gen, path: info.path)
                guard self.loadTokens[d] == token else { self.holdDouble(d); return }
                self.poorStaticFit[d] = info.poorStaticGridFit   // [beatlab]
                self.gridCheck[d] = info.gridCheck   // [onebar]
                self.lastLoaded = d
                self.loadingIDs[d] = nil
                self.wake()
                PerformStemsModel.shared.deckLoaded(d, path: info.path, gen: ready.loadGen)   // Stems: attach when ready
                FidelityModel.shared.deckLoaded(d, id: id, gen: ready.loadGen)   // [fidelity] source analysis → the ledger
                LightModel.shared.deckLoaded(d, trackID: id)   // Lighting: bind the track's show to the deck
                SecfuseDeckLoad.loaded(id)   // [fuse] sections: the structure model listens to a loaded track (held while a deck plays)
                if GridEditRefresh.gridsAreUsers(info.grids) { LightModel.shared.followDeckGrid(d, trackID: id) }   // [cuesgrid] show clock on the user's grid
                // Restore saved cues. Another deck with this track has the latest ones.
                let other = (0..<Self.maxDecks).first { $0 != d && self.trackIDs[$0] == id && self.savedCues[$0] != nil }
                let saved = other.flatMap { self.savedCues[$0] } ?? Self.rounded(PerformCues(cuePoint: info.cuePoint, hotcues: info.hotcues, memory: info.memory))
                for at in saved.memory ?? [] {   // [xdjaz] memory cues from the library (they never move the playhead)
                    try? engine.send(json: #"{"type":"memory_cue","deck":\#(d),"action":"set","seconds":\#(at)}"#)
                }
                for (i, at) in saved.hotcues.enumerated() where i < 8 {   // (they never move the playhead)
                    if let at { engine.trySend(.hotcue(deck: d, index: i, action: .set, seconds: at)) }
                }
                // Not while it's already playing (PLAY pressed as it landed): the track would stop or jump back.
                if !ready.isPlaying, !engine.snapshot().deck(d).isPlaying {
                    // (Exactly where it was saved, whatever Quantize says; the deck goes there.)
                    if let cue = saved.cuePoint { try? engine.send(json: #"{"type":"set_cue","deck":\#(d),"seconds":\#(cue)}"#) }
                    if let at = seekTo ?? saved.cuePoint { engine.trySend(.seek(deck: d, seconds: at)) }
                    if play { engine.trySend(.play(deck: d)) }
                }
                self.savedCues[d] = saved
                self.cueBase[d] = Self.rounded(PerformCues(cuePoint: ready.cuePoint, hotcues: ready.hotcues, memory: []))
                self.decks[d].memoryCues = []   // (the song before's; the engine's list follows)
                self.trackGen[d] = ready.loadGen
                self.doubled[d] = nil
                self.updateReference()
                if let lost = ready.damagedSeconds {
                    self.toasts?.error(PerfS.damaged(title, d, lost))
                }
                if announce, let previous, previous.0 != id {
                    let prevTitle = self.library?.track(id: previous.0)?.title ?? previous.0
                    self.toasts?.show(PerfS.loaded(title, d, replaced: prevTitle), undo: { [weak self] in
                        guard let self else { return }
                        guard self.trackIDs[d] == id, self.loadingIDs[d] == nil else { self.refuse(d, PerfS.undoDeckChanged(d)); return }
                        self.load(previous.0, deck: d, force: false, seekTo: previous.1, announce: false)
                    })
                } else if announce, !self.screenShown {
                    // [swcpu] Loaded from the controller while another screen is up: Perform's deck can't show it, so say it.
                    self.toasts?.show(PerfS.loadedElsewhere(title, d))
                }
            } catch EngineError.superseded {
                return
            } catch {
                guard self.loadTokens[d] == token else { return }
                self.loadingIDs[d] = nil
                if startedGen == nil, hadPendingLoad, !self.decks[d].playing {
                    // Eject so a previously superseded in-flight decode cannot land a mismatched track in Rust.
                    engine.trySend(.eject(deck: d))
                }
                if self.decks[d].status != .ready { self.trackIDs[d] = nil }
                self.shake[d] += 1
                self.toasts?.error(PerfS.loadFailed(title, d, self.plain(error)))   // (over the screen: nothing moves under the hand)
            }
        }
    }

    enum LoadError: Error { case missing(String) }

    /// [uifix] UI tests: load an audio file straight onto a deck as track `id` (no library lookup, no cues).
    func loadFileForTesting(_ path: String, deck d: Int, id: String, bpm: Double = 120) async throws {
        guard Self.isDeck(d) else { return }
        guard let engine = await ensureEngine() else { return }
        trackIDs[d] = id
        trackGen[d] = try await engine.load(deck: d, path: path, bpm: bpm).loadGen
        lastLoaded = d
        updateReference()
    }


    /// Double-click / Return in the browser: load onto the deck that isn't playing (an empty one first).
    /// `play`: start it once loaded, but only if nothing else is playing (never interrupt a mix).
    func loadToFreeDeck(_ id: String, play: Bool = false) {
        let free = (0..<deckCount).filter { !decks[$0].playing && loadingIDs[$0] == nil }
        if let d = free.first(where: { decks[$0].status == .empty }) ?? free.first {
            load(id, deck: d, play: play && !(0..<deckCount).contains { decks[$0].playing })
        } else {
            refuse(nil, PerfS.bothPlaying)
        }
    }

    /// [xdjaz] Deck `d` was instant-doubled from another deck showing `id` (PerformModel+Controller).
    func setDoubled(_ d: Int, from: Int, id: String) {
        guard Self.isDeck(d), Self.isDeck(from), d != from else { return }   // [crashproof] deck index from UI, controller or engine
        saveCuesNow(d)
        saveCuesNow(from)
        doubledFrom[d] = from
        loadTokens[d] += 1
        cueSaveTask[d]?.cancel()
        cueBase[d] = nil
        poorStaticFit[d] = trackIDs.firstIndex(of: id).flatMap { $0 == d ? nil : poorStaticFit[$0] }   // [beatlab] the same track
        gridCheck[d] = trackIDs.firstIndex(of: id).flatMap { $0 == d ? nil : gridCheck[$0] }
        trackIDs[d] = id
        loadingIDs[d] = nil
        deckErrors[d] = nil
        savedCues[d] = savedCues[from]
        decks[d].memoryCues = decks[from].memoryCues
        lastLoaded = d
        // The engine's copy shows in a frame of its own load: now already, or in the next one (`deckChanged`).
        expectDouble(d, from: from)
        updateReference()
    }
    private struct Doubled { var path: String?; var base: PerformCues? }
    @ObservationIgnored private var doubled: [Doubled?] = Array(repeating: nil, count: PerformModel.maxDecks)
    private func expectDouble(_ d: Int, from: Int) {
        doubled[d] = Doubled(path: PerformStemsModel.shared.paths[from], base: cueBase[from])
        if let x = engine?.snapshot().deck(d), x.status == .ready, x.loadGen != trackGen[d], let p = doubled[d] { adoptDoubled(d, p, gen: x.loadGen) }
    }
    private func adoptDoubled(_ d: Int, _ p: Doubled, gen: UInt64) {
        doubled[d] = nil
        trackGen[d] = gen
        cueBase[d] = p.base
        if let path = p.path { PerformStemsModel.shared.deckDoubled(d, path: path, gen: gen) }
    }

    /// A deck the controller doubled holds the other deck's track. The load its first press of LOAD asked for may still
    /// have reached the engine after that: the double is made again, so the screen and the sound are the same track.
    func holdDouble(_ d: Int) {
        guard Self.isDeck(d), let from = doubledFrom[d], trackIDs[d] == trackIDs[from], let engine,
              let st = try? engine.state().decks, st.indices.contains(d), st.indices.contains(from), st[d].path != st[from].path else { return }
        // What is there now is the load that came late: not the double, whose own load follows (`expectDouble`).
        cueSaveTask[d]?.cancel()
        cueBase[d] = nil; doubled[d] = nil
        trackGen[d] = engine.snapshot().deck(d).loadGen
        do { try engine.instantDouble(deck: d, from: from) } catch { refuse(d, plain(error)); return }
        expectDouble(d, from: from)
    }

    /// [swperf] A deck on screen that isn't playing (an empty one first), for "load onto deck X instead".
    func freeDeck(otherThan d: Int) -> Int? {
        let free = (0..<deckCount).filter { $0 != d && !decks[$0].playing }
        return free.first { decks[$0].status == .empty } ?? free.first
    }

    /// [swperf] The eject button: a playing deck isn't cut off by one click (as loading onto it is refused).
    func ejectButton(_ d: Int) {
        guard Self.isDeck(d) else { return }
        if decks[d].playing { refuse(d, PerfS.ejectPlaying(d)); return }
        eject(d)
    }

    func eject(_ d: Int) {
        guard Self.isDeck(d) else { return }   // [crashproof] deck index from UI, controller or engine
        guard let engine, let id = trackIDs[d] else { return }
        let pos = playhead[d], wasPlaying = decks[d].playing
        saveCuesNow(d)
        loadTokens[d] += 1
        engine.trySend(.eject(deck: d))
        trackIDs[d] = nil
        loadingIDs[d] = nil
        forgetCues(d)
        clearPitchPickup(d)
        let title = library?.track(id: id)?.title ?? id
        toasts?.show(PerfS.ejected(title, d), undo: { [weak self] in
            guard let self else { return }
            // Something else is on the deck by now, perhaps playing: it stays.
            guard self.trackIDs[d] == nil, self.loadingIDs[d] == nil, !self.decks[d].playing else { self.refuse(d, PerfS.undoDeckChanged(d)); return }
            self.load(id, deck: d, seekTo: pos, play: wasPlaying, announce: false)
        })
    }

    func refuse(_ d: Int?, _ message: String) {
        if let d, Self.isDeck(d) { shake[d] += 1 }
        if !audioOn { Beep.play("refused") }   // (the Mac's alert sound goes to the speakers; the message and the shake say it)
        toasts?.show(message)
    }

    func plain(_ error: Error) -> String {
        if case LoadError.missing(let p) = error { return PerfS.fileMissing(p) }
        if let e = error as? SummitError {
            if case .http(404, let detail) = e, detail?.contains("no track") == true { return PerfS.notInLibrary }
            if case .http(503, _) = e { return PerfS.libraryLoading }
            return e.message
        }
        if let e = error as? EngineError { return PerfS.engineSays(e.localizedDescription) }
        return error.localizedDescription
    }

    // MARK: cues persistence

    static func rounded(_ c: PerformCues) -> PerformCues {
        func r(_ v: Double?) -> Double? { v.map { ($0 * 1000).rounded() / 1000 } }
        var h = c.hotcues.map(r)
        if h.count < 8 { h += Array(repeating: nil, count: 8 - h.count) }
        return PerformCues(cuePoint: r(c.cuePoint), hotcues: Array(h.prefix(8)), memory: c.memory.map { $0.compactMap(r) })
    }

    /// [gridcues] The Grid & Cues editor saved this track's cues: every deck holding it takes the pads and memory
    /// cues (nothing reloads, the position stays), and they count as saved so the deck never writes its older copy back.
    func applyEditedCues(uid: String, hot: [Double?], memory: [Double]) {
        guard let engine else { return }
        for d in 0..<PerformModel.maxDecks where trackIDs[d] == uid && decks[d].loaded && loadingIDs[d] == nil {
            for i in 0..<8 {
                let want = i < hot.count ? hot[i] : nil
                let have = decks[d].hotcues[i]
                if let want {
                    if have.map({ abs($0 - want) > 0.0005 }) ?? true { engine.trySend(.hotcue(deck: d, index: i, action: .set, seconds: want)) }
                } else if have != nil {
                    engine.trySend(.hotcue(deck: d, index: i, action: .clear))
                }
            }
            let old = decks[d].memoryCues
            for t in old where !memory.contains(where: { abs($0 - t) < 0.02 }) {
                try? engine.send(json: #"{"type":"memory_cue","deck":\#(d),"action":"delete","seconds":\#(t)}"#)
            }
            for t in memory where !old.contains(where: { abs($0 - t) < 0.02 }) {
                try? engine.send(json: #"{"type":"memory_cue","deck":\#(d),"action":"set","seconds":\#(t)}"#)
            }
            cueSaveTask[d]?.cancel()
            savedCues[d] = Self.rounded(PerformCues(cuePoint: savedCues[d]?.cuePoint ?? decks[d].cuePoint, hotcues: hot, memory: memory))
        }
    }

    /// What deck `d` holds now, straight from the engine; nil while it doesn't show `d`'s track yet.
    private func currentCues(_ d: Int) -> PerformCues? {
        guard let x = engine?.snapshot().deck(d), x.status == .ready, x.loadGen == trackGen[d] else { return nil }
        return Self.rounded(PerformCues(cuePoint: x.cuePoint, hotcues: x.hotcues, memory: decks[d].memoryCues))
    }

    /// The same from what the screen last showed, if that was still `d`'s track.
    private func currentCues(_ d: Int, on u: PerformDeckUI) -> PerformCues? {
        guard u.loaded, u.loadGen == trackGen[d] else { return nil }
        return Self.rounded(PerformCues(cuePoint: u.cuePoint, hotcues: u.hotcues.array, memory: u.memoryCues))
    }

    /// `saved` with what changed on one deck between `a` and `b`. Only the changes: the track can be on another deck with
    /// newer cues, and a pad the deck never had back isn't one the user cleared.
    static func merged(_ saved: PerformCues, from a: PerformCues, to b: PerformCues) -> PerformCues {
        var out = rounded(saved)
        let a = rounded(a), b = rounded(b)
        func differ(_ x: Double?, _ y: Double?) -> Bool {
            guard let x, let y else { return x != nil || y != nil }
            return abs(x - y) > 0.0015
        }
        if differ(a.cuePoint, b.cuePoint), differ(out.cuePoint, b.cuePoint) { out.cuePoint = b.cuePoint }
        for i in 0..<8 where differ(a.hotcues[i], b.hotcues[i]) && differ(out.hotcues[i], b.hotcues[i]) { out.hotcues[i] = b.hotcues[i] }
        let am = a.memory ?? [], bm = b.memory ?? []
        let gone = am.filter { t in !bm.contains { !differ($0, t) } }, new = bm.filter { t in !am.contains { !differ($0, t) } }
        if !gone.isEmpty || !new.isEmpty {
            var m = (out.memory ?? []).filter { t in !gone.contains { !differ($0, t) } }
            m += new.filter { t in !m.contains { !differ($0, t) } }
            if m.sorted() != (out.memory ?? []) { out.memory = m.sorted() }
        }
        return out
    }

    private func forgetCues(_ d: Int) {
        cueSaveTask[d]?.cancel()
        savedCues[d] = nil; cueBase[d] = nil; doubled[d] = nil; doubledFrom[d] = nil
    }

    private func scheduleCueSave(_ d: Int) {
        guard savedCues[d] != nil, trackIDs[d] != nil, decks[d].loaded else { return }
        cueSaveTask[d]?.cancel()
        cueSaveTask[d] = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(400)) // ADR-0004
            guard !Task.isCancelled else { return }
            self?.saveCuesNow(d)
        }
    }

    /// `shown`: the deck as it was a moment ago, when another track has just taken its place in the engine.
    private func saveCuesNow(_ d: Int, of shown: PerformDeckUI? = nil) {
        guard let api, let id = trackIDs[d], let saved = savedCues[d], let base = cueBase[d],
              let cur = (shown == nil ? currentCues(d) : nil) ?? currentCues(d, on: shown ?? decks[d]), cur != base else { return }
        cueBase[d] = cur
        let all = Self.merged(saved, from: base, to: cur)
        guard all != saved else { return }
        savedCues[d] = all
        showCues(id, all, was: saved, from: d)
        let before = cueWrite
        cueWrite = Task { [weak self] in
            await before?.value   // in order: each one is the track's whole set
            do {
                _ = try await api.savePerformCues(id, all)
                NotificationCenter.default.post(name: .summitDeckCuesSaved, object: nil, userInfo: ["uid": id])   // [gridcues] an open editor re-reads
            } catch {
                self?.toasts?.error(PerfS.cuesNotSaved(self?.plain(error) ?? error.localizedDescription))
            }
        }
    }

    /// The other decks with this track take the pads and memory cues that changed (as an edit in Grid & Cues does), so a
    /// pad set on one deck is there on the other too. Nothing moves their playheads.
    private func showCues(_ id: String, _ c: PerformCues, was: PerformCues, from: Int) {
        guard let engine else { return }
        for d in 0..<Self.maxDecks where d != from && trackIDs[d] == id && savedCues[d] != nil && loadingIDs[d] == nil {
            savedCues[d] = c
            for i in 0..<8 where c.hotcues[i] != was.hotcues[i] {
                if let at = c.hotcues[i] { engine.trySend(.hotcue(deck: d, index: i, action: .set, seconds: at)) }
                else { engine.trySend(.hotcue(deck: d, index: i, action: .clear)) }
            }
            let old = was.memory ?? [], new = c.memory ?? []
            for t in old where !new.contains(t) { try? engine.send(json: #"{"type":"memory_cue","deck":\#(d),"action":"delete","seconds":\#(t)}"#) }
            for t in new where !old.contains(t) { try? engine.send(json: #"{"type":"memory_cue","deck":\#(d),"action":"set","seconds":\#(t)}"#) }
        }
    }

    // MARK: commands (UI)

    func send(_ c: EngineCommand) {
        guard let engine else { refuse(nil, PerfS.audioOffHint); return }
        wake()   // [uifix] the screen answers at full frame rate
        if !engine.trySend(c) { toasts?.error(PerfS.commandRefused) }
    }

    func togglePlay(_ d: Int) { guard Self.isDeck(d) else { return }; send(.togglePlay(deck: d)) }
    func cue(_ d: Int, down: Bool) { guard Self.isDeck(d) else { return }; send(.cue(deck: d, down: down)) }
    func nudgeJog(_ d: Int, delta: Double) {
        guard Self.isDeck(d), delta.isFinite else { return }
        guard let engine, decks[d].loaded else { return }
        engine.trySend(.jog(deck: d, delta: delta, mode: .nudge))
    }
    func sync(_ d: Int) {
        guard Self.isDeck(d) else { return }
        if !decks[d].synced {
            pitchFaderPos[d] = pitchDisplayPos(d)
            pitchSyncPendingUntil[d] = CACurrentMediaTime() + 0.5
        }
        send(.sync(deck: d))
    }

    private func setPitchNeedsPickup(_ d: Int, _ on: Bool) {
        pitchNeedsPickup[d] = on
        if decks.knobs(d).peekPitchPickup() != on { decks.knobs(d).pitchPickup = on }
    }

    private func clearPitchPickup(_ d: Int, pos: Double = 0) {
        pitchFaderPos[d] = pos
        pitchSyncPendingUntil[d] = 0
        setPitchNeedsPickup(d, false)
    }

    func pitchDisplayPos(_ d: Int) -> Double {
        guard Self.isDeck(d) else { return 0 }
        return pitchNeedsPickup[d] ? pitchFaderPos[d] : decks.knobs(d).peek(.pitch)
    }

    func pitchPickupTarget(_ d: Int) -> Double? {
        guard Self.isDeck(d), pitchNeedsPickup[d] else { return nil }
        return decks.knobs(d).peek(.pitch)
    }

    func resetTempo(_ d: Int) {
        guard Self.isDeck(d) else { return }
        guard audioOn else { refuse(d, PerfS.audioOffHint); return }
        wake()
        let prev = pitchDisplayPos(d)
        if decks[d].synced {
            send(.sync(deck: d))
        }
        decks[d].pitch = 0; hold("pitch\(d)")
        engine?.trySend(.pitch(deck: d, value: 0))
        if let orig = decks[d].bpm {
            decks[d].rate = 1.0
            decks[d].effectiveBPM = orig
        }
        if abs(prev) > 0.025 {
            pitchFaderPos[d] = prev
            setPitchNeedsPickup(d, true)
        } else {
            clearPitchPickup(d)
        }
    }

    /// A double click on the on-screen tempo fader: the tempo itself goes back to 0 %, also while the fader waits to
    /// take over (then only its cap moved).
    func centerTempoFader(_ d: Int) {
        guard Self.isDeck(d) else { return }
        guard audioOn, syncLeader(of: d) == nil else { setPitchFromFader(d, 0); return }   // (a synced deck's fader says why not)
        clearPitchPickup(d)
        setPitch(d, 0)
    }

    func setTargetBPM(_ d: Int, bpm: Double) {
        guard Self.isDeck(d) else { return }
        guard audioOn else { refuse(d, PerfS.audioOffHint); return }
        guard let orig = decks[d].bpm, orig > 0, bpm.isFinite, bpm >= 20, bpm <= 300 else { return }
        if let m = syncLeader(of: d) {
            refuse(d, PerfS.syncedFader(m))
            return
        }
        wake()
        let pct = (bpm / orig - 1.0) * 100.0
        var range = decks[d].pitchRange
        if abs(pct) > range {
            let candidates: [Double] = [6.0, 10.0, 16.0, 100.0]
            range = candidates.first(where: { $0 >= abs(pct) }) ?? 100.0
            setPitchRange(d, range)
            decks[d].pitchRange = range
        }
        let pitch = range > 0 ? min(max(pct / range, -1.0), 1.0) : 0.0
        let prev = pitchDisplayPos(d)
        if abs(pitch) < 0.015 && abs(bpm - orig) >= 0.005 {
            decks[d].pitch = pitch; hold("pitch\(d)")
            engine?.trySend(.pitch(deck: d, value: pitch))
        } else {
            setPitch(d, pitch)
        }
        let actualRate = 1.0 + (decks.knobs(d).peek(.pitch) * range) / 100.0
        decks[d].rate = actualRate
        decks[d].effectiveBPM = orig * actualRate
        if abs(prev - pitch) > 0.025 {
            pitchFaderPos[d] = prev
            setPitchNeedsPickup(d, true)
        }
    }

    func nudgeBPM(_ d: Int, delta: Double) {
        guard Self.isDeck(d), let orig = decks[d].bpm, orig > 0 else { return }
        let current = orig * decks.knobs(d).peekRate()
        setTargetBPM(d, bpm: current + delta)
    }

    func setPitchFromFader(_ d: Int, _ v: Double) {
        guard Self.isDeck(d) else { return }
        if let m = syncLeader(of: d) {
            let now = CACurrentMediaTime()
            if now - faderRefusedAt[d] > 2 { faderRefusedAt[d] = now; refuse(d, PerfS.syncedFader(m)) }
            return
        }
        let clamped = abs(v) < 0.015 ? 0 : min(max(v, -1), 1)
        if pitchNeedsPickup[d] {
            let prev = pitchFaderPos[d]
            let target = decks.knobs(d).peek(.pitch)
            pitchFaderPos[d] = clamped
            let near = abs(clamped - target) <= 0.025
            let crossed = abs(prev - target) > 1e-6 && (prev - target) * (clamped - target) <= 0
            if near || crossed {
                setPitchNeedsPickup(d, false)
                setPitch(d, clamped)
            }
        } else {
            pitchFaderPos[d] = clamped
            setPitch(d, clamped)
        }
    }

    /// [fourdeck] The deck a synced deck follows (nil when it isn't synced or is the master itself).
    func syncLeader(of d: Int) -> Int? {
        guard Self.isDeck(d) else { return nil }   // [crashproof] deck index from UI, controller or engine
        // (Without a beat grid nothing leads it: its fader works, as the engine has it.)
        guard decks[d].synced, !decks[d].master, decks[d].bpm != nil else { return nil }
        if let m = (0..<Self.maxDecks).first(where: { $0 != d && decks[$0].master }) { return m }
        return (0..<Self.maxDecks).first { $0 != d && decks[$0].loaded && decks[$0].bpm != nil }
    }

    /// [fourdeck] Beat jump by the deck's jump size (direction ±1). Whole beats, so the phase stays on the grid.
    func beatJump(_ d: Int, _ direction: Double) {
        guard Self.isDeck(d) else { return }   // [crashproof] deck index from UI, controller or engine
        guard let engine else { refuse(d, PerfS.audioOffHint); return }
        let beats = direction * jumpBeats[d], past = jumpsPastEnd(engine.snapshot().deck(d), beats)
        do { try engine.send(json: #"{"type":"beat_jump","deck":\#(d),"beats":\#(beats)}"#) }
        catch { toasts?.error(PerfS.commandRefused); return }
        if past { refuse(d, PerfS.jumpPastEnd(d)) }
    }

    /// The engine ignores a beat jump (or a loop moved) past the end of the track: this one is such a jump.
    func jumpsPastEnd(_ f: DeckFrame, _ beats: Double) -> Bool {
        guard f.isLoaded, beats > 0, f.duration > 0 else { return false }
        let by = beats * (f.beatLength ?? 0.5), at = f.position(at: Engine.hostTime())
        if let l = f.loop, at >= l.start, at < l.end { return l.end + by > f.duration }
        return max(at, f.slipPosition ?? 0) + by >= f.duration - 0.01
    }

    func cycleJump(_ d: Int) {
        guard Self.isDeck(d) else { return }   // [crashproof] deck index from UI, controller or engine
        let i = Self.jumpSizes.firstIndex { abs($0 - jumpBeats[d]) < 1e-6 } ?? 6
        jumpBeats[d] = Self.jumpSizes[(i + 1) % Self.jumpSizes.count]
    }
    func sendDeckPrefs() {
        guard let engine else { return }
        let f = PerformFocus.shared
        if sentHotcueGate != f.hotcueGate {
            sentHotcueGate = f.hotcueGate
            try? engine.send(json: #"{"type":"hotcue_gate","on":\#(f.hotcueGate)}"#)
        }
        if sentAutoCue != f.autoCue {
            sentAutoCue = f.autoCue
            lastEngineAutoCue = f.autoCue
            hold("autoCue")
            try? engine.send(json: #"{"type":"auto_cue","mode":"\#(f.autoCue.rawValue)"}"#)
        }
        if sentVinylBrake != f.vinylBrake || sentVinylStart != f.vinylStart {
            sentVinylBrake = f.vinylBrake
            sentVinylStart = f.vinylStart
            for d in 0..<8 {
                try? engine.send(json: #"{"type":"vinyl_times","deck":\#(d),"touch":\#(f.vinylBrake),"release":\#(f.vinylStart),"brake":\#(f.vinylBrake),"start":\#(f.vinylStart)}"#)
            }
        }
    }
    func setPFL(_ d: Int, _ on: Bool) { guard Self.isDeck(d) else { return }; send(.pfl(deck: d, on: on)) }
    func setKeylock(_ d: Int, _ on: Bool) { guard Self.isDeck(d) else { return }; send(.keylock(deck: d, on: on)) }

    // [sync] Static / Dynamic grid per deck: the engine switches now, the track remembers it.
    func setSyncGrid(_ d: Int, dynamic: Bool) {
        guard Self.isDeck(d) else { return }   // [crashproof] deck index from UI, controller or engine
        guard let engine else { refuse(d, PerfS.audioOffHint); return }
        do { try engine.send(json: #"{"type":"sync_grid","deck":\#(d),"mode":"\#(dynamic ? "dynamic" : "static")"}"#) }
        catch { toasts?.error(PerfS.commandRefused); return }
        guard let api, let id = trackIDs[d] else { return }
        Task { try? await api.setPerformSyncGrid(id, dynamic ? "dynamic" : "static") }
    }

    /// [sync] Hand the library's grids to the engine for this load (no-op without any).
    /// [swperf] What each deck's load was last given (`analysisChanged` sends only a real change).
    static var sentGrids: [Int: (gen: UInt64, grids: JSONValue)] = [:]
    static func sendGrids(_ engine: Engine, _ d: Int, gen: UInt64, _ grids: JSONValue?) {
        guard let grids, grids != .null, let data = try? JSONEncoder().encode(grids),
              let json = String(data: data, encoding: .utf8) else { return }
        sentGrids[d] = (gen, grids)
        try? engine.setGrids(deck: d, gen: gen, json: json)
    }
    func setPitchRange(_ d: Int, _ p: Double) { guard Self.isDeck(d) else { return }; send(.pitchRange(deck: d, percent: p)) }

    func loop(_ d: Int, beats: Double) {
        guard Self.isDeck(d) else { return }   // [crashproof] deck index from UI, controller or engine
        send(.loop(deck: d, beats: decks[d].isLooping(beats) ? 0 : beats))
    }

    func halveLoop(_ d: Int) {
        guard Self.isDeck(d), let b = decks[d].loopBeats, b > 0 else { return }
        send(.loop(deck: d, beats: max(b / 2, 1.0 / 64.0)))
    }

    func doubleLoop(_ d: Int) {
        guard Self.isDeck(d), let b = decks[d].loopBeats, b > 0 else { return }
        send(.loop(deck: d, beats: min(b * 2, 64.0)))
    }

    func setActiveLoop(_ d: Int, on: Bool) {
        guard Self.isDeck(d), let engine else { return }
        try? engine.send(json: #"{"type":"active_loop","deck":\#(d),"on":\#(on)}"#)
    }

    func hotcue(_ d: Int, _ i: Int) {
        guard Self.isDeck(d), Self.isPad(i) else { return }   // [crashproof] deck index from UI, controller or engine
        let wasEmpty = decks[d].hotcues[i] == nil && decks[d].loaded
        send(.hotcue(deck: d, index: i, action: .trigger))
        if !wasEmpty { player?.pause() }
        // Setting a pad is undoable (⌘Z clears it again; redo sets it back where it was).
        if wasEmpty { registerHotcueUndo(d, i, restore: nil) }
    }

    func releaseHotcue(_ d: Int, _ i: Int) {
        guard Self.isDeck(d), Self.isPad(i) else { return }
        send(.hotcue(deck: d, index: i, action: .release))
    }

    func clearHotcue(_ d: Int, _ i: Int) {
        guard Self.isDeck(d), Self.isPad(i) else { return }   // [crashproof] deck index from UI, controller or engine
        guard let at = decks[d].hotcues[i] else { return }
        send(.hotcue(deck: d, index: i, action: .clear))
        let step = registerHotcueUndo(d, i, restore: at)
        let id = trackIDs[d]
        toasts?.show(PerfS.hotcueCleared(performPadLetter(i)), undo: { [weak self] in
            guard let self else { return }
            // This pad on this track, whatever was done since; ⌘Z then goes on with what is left.
            guard self.trackIDs[d] == id, self.decks[d].hotcues[i] == nil else { self.refuse(d, PerfS.undoPadChanged(performPadLetter(i))); return }
            if let step { self.undoManager?.removeAllActions(withTarget: step) }
            self.send(.hotcue(deck: d, index: i, action: .set, seconds: at))
        })
    }

    /// One pad's undo step, so that it can be taken back out of the undo list by itself.
    private final class PadUndo {}

    /// Undo for a pad: `restore` = the time to put back (nil = clear it). Registers its own inverse, so redo works.
    @discardableResult
    private func registerHotcueUndo(_ d: Int, _ i: Int, restore: Double?) -> AnyObject? {
        guard let um = undoManager else { return nil }
        let token = trackIDs[d]
        let step = PadUndo()
        um.registerUndo(withTarget: step) { [weak self, step] _ in   // (`step`: the undo list holds its target only here)
            MainActor.assumeIsolated {
                _ = step
                guard let m = self, m.trackIDs[d] == token else { return }   // another track is on the deck now
                let now = m.decks[d].hotcues[i]
                if let restore { m.send(.hotcue(deck: d, index: i, action: .set, seconds: restore)) }
                else { m.send(.hotcue(deck: d, index: i, action: .clear)) }
                m.registerHotcueUndo(d, i, restore: now)
            }
        }
        um.setActionName(restore == nil ? PerfS.undoSetPad(performPadLetter(i)) : PerfS.undoClearPad(performPadLetter(i)))
        return step
    }

    /// Jump to `t` (seconds). While playing with a beat grid it lands on the nearest beat, keeping the phase.
    func jump(_ d: Int, to t: Double, quantize: Bool = true) {
        guard Self.isDeck(d), t.isFinite else { return }   // [crashproof] deck index from UI, controller or engine
        guard let engine, decks[d].loaded else { return }
        engine.trySend(.seek(deck: d, seconds: jumpTarget(d, to: t, quantize: quantize)))
    }

    /// Where a jump to `t` lands: on a playing deck, as far into the beat nearest `t` as the deck is into its beat now.
    func jumpTarget(_ d: Int, to t: Double, quantize: Bool = true) -> Double {
        var target = t
        if quantize, decks[d].playing, decks[d].gridDynamic, let engine {   // the beats are not evenly spaced: as far into the beat there as here
            func beat(near t: Double, nearest: Bool) -> (at: Double, len: Double)? {
                var b: [GridBeat] = []
                engine.gridBeats(deck: d, from: t - 4, to: t + 4, into: &b)
                guard b.count > 1 else { return nil }
                let i = nearest ? b.indices.min { abs(b[$0].time - t) < abs(b[$1].time - t) }! : (b.lastIndex { $0.time <= t } ?? 0)
                let j = min(i, b.count - 2)
                return (b[i].time, b[j + 1].time - b[j].time)
            }
            if let here = beat(near: playhead[d], nearest: false), let there = beat(near: t, nearest: true), here.len > 0 {
                target = there.at + (playhead[d] - here.at) / here.len * there.len
            }
        } else if quantize, decks[d].playing, let bpm = decks[d].bpm, let f = frame {
            let len = 60 / bpm
            let off = f.deck(d).beatOffset
            let pos = playhead[d]
            var phase = (pos - off).truncatingRemainder(dividingBy: len)
            if phase < 0 { phase += len }
            let beat = off + ((t - off) / len).rounded() * len
            target = beat + phase
        }
        return min(max(target, 0), max(decks[d].duration - 0.01, 0))
    }

    func scrub(_ d: Int, to t: Double) {
        guard Self.isDeck(d), t.isFinite else { return }   // [crashproof] deck index from UI, controller or engine
        guard let engine, decks[d].loaded else { return }
        engine.trySend(.seek(deck: d, seconds: min(max(t, 0), decks[d].duration)))
    }

    // Continuous controls: held locally for 450 ms so the engine's echo doesn't jitter them.
    func setPitch(_ d: Int, _ v: Double) {
        guard Self.isDeck(d) else { return }   // [crashproof] deck index from UI, controller or engine
        // [fourdeck] CDJ: a synced follower's fader is ignored (the engine does too); say how to lead instead.
        if let m = syncLeader(of: d) {
            let now = CACurrentMediaTime()
            if now - faderRefusedAt[d] > 2 { faderRefusedAt[d] = now; refuse(d, PerfS.syncedFader(m)) }
            return
        }
        let x = abs(v) < 0.015 ? 0 : min(max(v, -1), 1)
        decks[d].pitch = x; hold("pitch\(d)")
        engine?.trySend(.pitch(deck: d, value: x))
    }
    func setVolume(_ d: Int, _ v: Double) { guard Self.isDeck(d) else { return }; decks[d].volume = v; hold("vol\(d)"); engine?.trySend(.volume(deck: d, value: v)) }
    func setEQ(_ d: Int, _ band: EQBand, _ v: Double) {
        guard Self.isDeck(d) else { return }   // [crashproof] deck index from UI, controller or engine
        let x = abs(v - 0.5) < 0.012 ? 0.5 : v
        switch band {
        case .high: decks[d].eqHigh = x; hold("hi\(d)")
        case .mid: decks[d].eqMid = x; hold("mid\(d)")
        case .low: decks[d].eqLow = x; hold("low\(d)")
        }
        engine?.trySend(.eq(deck: d, band: band, value: x))
    }
    func setFilter(_ d: Int, _ v: Double) {
        guard Self.isDeck(d) else { return }   // [crashproof] deck index from UI, controller or engine
        let x = abs(v - 0.5) < 0.012 ? 0.5 : v
        decks[d].filter = x; hold("flt\(d)"); engine?.trySend(.filter(deck: d, value: x))
    }
    /// The gain knob: −∞ .. +9 dB on top of the automatic gain; the middle (0.5) is automatic (0 dB).
    func setTrim(_ d: Int, _ v: Double) {
        guard Self.isDeck(d) else { return }
        let x = abs(v - 0.5) < 0.012 ? 0.5 : v
        decks[d].trim = x; hold("trim\(d)"); engine?.trySend(.trim(deck: d, db: PerfS.trimFromKnob(x)))
    }
    func setCrossfaderAssign(_ d: Int, _ side: CrossfaderSide) {
        guard Self.isDeck(d) else { return }
        decks[d].xfAssign = side; hold("xfa\(d)")
        try? engine?.send(json: #"{"type":"crossfader_assign","deck":\#(d),"side":"\#(side.jsonName)"}"#)
        updateReference()
    }
    func setMasterCue(_ on: Bool) {
        var m = mixerNow; m.masterCue = on; publishMixer(m); hold("mcue")
        engine?.trySend(.masterCue(on))
    }
    func setCrossfader(_ v: Double) {
        let x = abs(v - 0.5) < 0.012 ? 0.5 : v
        var m = mixerNow; m.crossfader = x; publishMixer(m); hold("xf"); engine?.trySend(.crossfader(x)); updateReference()
    }
    func setMaster(_ v: Double) {
        let x = Self.volumeCap.map { min(v, $0) } ?? v
        var m = mixerNow; m.master = x; publishMixer(m); hold("master"); engine?.trySend(.masterVolume(x))
    }
    func setPhones(_ v: Double) {
        let x = Self.volumeCap.map { min(v, $0) } ?? v
        var m = mixerNow; m.phones = x; publishMixer(m); hold("phones"); engine?.trySend(.headphoneVolume(x))
    }
    func setCueMix(_ v: Double) { var m = mixerNow; m.cueMix = v; publishMixer(m); hold("cuemix"); engine?.trySend(.cueMix(v)) }
    func setHeadphoneMode(_ m: HeadphoneMode) { send(.headphoneMode(m)) }

    @discardableResult
    func connectMIDI(_ name: String?) -> Bool {
        guard let engine else { refuse(nil, PerfS.audioOffHint); return false }
        let ok = engine.connectMIDI(name)
        if !ok { toasts?.error(PerfS.midiConnectFailed(name ?? "DJControl")) }
        return ok
    }

    // MARK: derived

    /// How far from its own key deck `d` sounds, in semitones: KEY SHIFT / key sync, or the tempo with key lock off (a
    /// shifted deck holds its key whatever the tempo, as the engine does).
    func shiftHeard(_ d: Int) -> Double {
        guard Self.isDeck(d) else { return 0 }
        let deck = decks[d]
        if deck.keyShift != 0 { return deck.keyShift }
        guard !deck.keylock else { return 0 }
        let rate = decks.knobs(d).settledRate   // [livelayer] tracked, settled: the shifted key follows the tempo (key lock off only)
        return rate > 0 ? 12 * log2(rate) : 0
    }

    /// PerformCamelot key of a deck's track, and as heard when that is another one.
    func key(of d: Int) -> (key: String?, shifted: String?, semitones: Double) {
        guard Self.isDeck(d) else { return (nil, nil, 0) }   // [crashproof] deck index from UI, controller or engine
        let k = trackIDs[d].flatMap { library?.track(id: $0)?.key }
        let semis = shiftHeard(d)
        guard semis.isFinite, abs(semis) >= 0.5, abs(semis) < 1000, let k else { return (k, nil, semis) }
        return (k, PerformCamelot.shift(k, semitones: Int(semis.rounded())), semis)
    }

    /// Reference for Matches: (bpm at the current tempo, key as heard).
    var matchReference: (deck: Int, bpm: Double?, key: String?)? {
        guard let d = reference else { return nil }
        let k = key(of: d)
        return (d, decks.knobs(d).settledBPM ?? decks[d].bpm, k.shifted ?? k.key)
    }
}

private struct PerformWeakSink { weak var value: PerformFrameSink? }

// MARK: - PerformCamelot

enum PerformCamelot {
    static func parse(_ k: String) -> (Int, Character)? {
        let s = k.trimmingCharacters(in: .whitespaces).uppercased()
        guard let l = s.last, l == "A" || l == "B", let n = Int(s.dropLast()), (1...12).contains(n) else { return nil }
        return (n, l)
    }

    /// Each semitone up moves 7 steps round the wheel.
    static func shift(_ k: String, semitones: Int) -> String? {
        guard let (n, l) = parse(k) else { return nil }
        let m = ((n - 1 + 7 * semitones) % 12 + 12) % 12 + 1
        return "\(m)\(l)"
    }

    /// Same number (either letter) or same letter ±1.
    static func compatible(_ a: String?, _ b: String?) -> Bool {
        guard let a, let b, let (n1, l1) = parse(a), let (n2, l2) = parse(b) else { return false }
        if n1 == n2 { return true }
        let d = abs(n1 - n2)
        return l1 == l2 && (d == 1 || d == 11)
    }

    static func sortKey(_ k: String?) -> Int {
        guard let k, let (n, l) = parse(k) else { return 99 }
        return n * 2 + (l == "B" ? 1 : 0)
    }
}

/// BPM within 6 % (also at double / half time).
func performBPMMatches(_ a: Double?, _ b: Double?) -> Bool {
    guard let a, let b, a > 0, b > 0 else { return false }
    for m in [1.0, 2.0, 0.5] where abs(a * m - b) / b <= 0.06 { return true }
    return false
}
