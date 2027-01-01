import AppKit
import CoreAudio
import Foundation
import Observation
import PerformEngine
import SummitCoreKit
import SummitKit
import SummitUI

// [audioout] Where Perform's sound goes (device + layout) and where the normal player plays.
// Engine side: perform/engine/src/output.rs (OutputPick). Picker: AudioOutputMenu (native NSMenu).

/// The user's output choice, saved between launches.
struct AudioOutputChoice: Codable, Equatable {
    enum Mode: String, Codable { case stereo, controller }
    /// CoreAudio UID; nil = follow the system default output.
    var uid: String?
    /// The device's name when it was picked (shown while it's unplugged).
    var name: String?
    var mode: Mode = .stereo
    /// 0-based first channels of the master and phones pairs (controller mode).
    var master = 0
    var phones = 2

    /// The engine's layout: nil = stereo headphone mix on 1–2.
    var pairs: (master: Int, phones: Int)? { mode == .controller ? (master, phones) : nil }

    /// Pick `d` (nil = system default). A known controller pre-fills its pairs and turns on the
    /// controller layout; a 2-channel device is always stereo. Any other device with four outputs or more starts with the
    /// master on 1–2 and the headphones on 3–4: the headphone mix on 1–2 would play what you cue to the room.
    static func picking(_ d: OutputDeviceEntry?) -> AudioOutputChoice {
        guard let d else { return AudioOutputChoice() }
        var c = AudioOutputChoice(uid: d.uid, name: d.name)
        if let p = d.controller {
            c.mode = .controller; c.master = p.master; c.phones = p.phones
        } else if d.channels >= 4 {
            c.mode = .controller; c.master = 0; c.phones = 2
        }
        return c
    }
}

/// Pure decisions (unit-tested with fake device lists).
@MainActor
enum AudioOutputLogic {
    /// [audit] The rate a new engine would run at for this output, when that isn't the engine's now (so the sound
    /// is converted once more on the way out); nil when a new engine wouldn't help (the engine runs 44.1 to 96 kHz).
    static func betterRate(engine: Int, device: Int?, resampling: Bool, fallback: String?) -> Int? {
        guard resampling, fallback == nil, let device, (44_100...96_000).contains(device), device != engine else { return nil }
        return device
    }

    /// A known controller that just appeared in `new` (not in `old`) and isn't already the pick.
    static func autoSwitchTarget(old: [OutputDeviceEntry], new: [OutputDeviceEntry], choice: AudioOutputChoice) -> OutputDeviceEntry? {
        let before = Set(old.map(\.uid))
        return new.first { $0.controller != nil && !before.contains($0.uid) && $0.uid != choice.uid }
    }

    /// [r35] Buffers offered, frames (engine/src/buffer.rs SIZES).
    static let bufferSizes = [64, 128, 256, 512]

    /// "128 frames · 2.7 ms".
    static func bufferLabel(_ frames: Int, rate: Int) -> String {
        "\(frames) frames · " + String(format: "%.1f ms", Double(frames) * 1000 / Double(rate > 0 ? rate : 48000))
    }

    /// Stereo pairs a `channels`-channel device offers, as 0-based first channels: 0, 2, 4…
    static func pairs(channels: Int) -> [Int] { stride(from: 0, to: max(channels - 1, 0), by: 2).map { $0 } }

    /// "1–2" for pair 0.
    static func pairLabel(_ p: Int) -> String { "\(p + 1)–\(p + 2)" }

    /// What's live: "DDJ-FLX10 · master 1–2 · phones 3–4", "MacBook Pro Speakers", or the fallback.
    static func status(device: String?, masterPair: Int?, phonesPair: Int?, fallback: String?) -> String? {
        guard let d = PerfS.deviceName(device) else { return nil }
        var s = d
        if let m = masterPair { s += " · " + AudioOutS.masterPair(pairLabel(m)) }
        if let p = phonesPair, masterPair != nil { s += " · " + AudioOutS.phonesPair(pairLabel(p)) }
        if let fallback { s = warning(fallback) + " · " + s }   // first: the header cuts the end off
        return s
    }
    static func warning(_ fallback: String) -> String { fallback.contains("won't open") ? AudioOutS.wontOpenShort : AudioOutS.fallbackShort }

    /// The normal player's CoreAudio UID for a player setting: "" = system default (nil),
    /// "perform" = Perform's device, else a UID. [sw-bugs] A device that isn't in `devices` is unplugged: nil (the
    /// system default) until it's back, as the decks do. An empty list (not read yet) counts as "don't know".
    static func playerUID(setting: String, choice: AudioOutputChoice, devices: [OutputDeviceEntry] = []) -> String? {
        let uid: String?
        switch setting {
        case "": uid = nil
        case AudioOutputModel.playerFollowsPerform: uid = choice.uid
        default: uid = setting
        }
        guard let uid, !devices.isEmpty, !devices.contains(where: { $0.uid == uid }) else { return uid }
        return nil
    }

    /// [sw-bugs] The engine knows the pick by its CoreAudio UID and says so in its messages
    /// ("AppleUSBAudioEngine:… isn't connected"): the device's name instead.
    static func named(_ message: String?, choice: AudioOutputChoice) -> String? {
        guard let message, let uid = choice.uid, let name = choice.name else { return message }
        return message.replacingOccurrences(of: uid, with: name)
    }
}

@MainActor @Observable
final class AudioOutputModel {
    static let shared = AudioOutputModel()
    static let playerFollowsPerform = "perform"

    private(set) var devices: [OutputDeviceEntry] = []
    private(set) var choice: AudioOutputChoice
    /// Switch to a known controller when it's plugged in (toast with Undo).
    var autoSwitch: Bool { didSet { prefs.set(autoSwitch, forKey: "autoSwitch") } }
    /// The master's look-ahead limiter, and tracks brought to one loudness as they load. Both on by default.
    var limiter: Bool { didSet { prefs.set(limiter, forKey: "limiter"); sendLevels() } }
    var autoGain: Bool { didSet { prefs.set(autoGain, forKey: "autoGain"); sendLevels() } }
    /// [r37] The mixer's EQ knobs all the way down: gone (isolator: three full bands), or 26 dB down and still there a
    /// little (EQ, the default; [r41] a DJ EQ: low shelf, mid bell, high shelf).
    /// The sound of every deck's FILTER knob and the color filter, 0…1 each (width 1 = open).
    var filterShape: FilterShape { didSet { if filterShape != oldValue { prefs.set([filterShape.resonance, filterShape.width, filterShape.drive], forKey: "filterShape"); sendLevels() } } }
    /// The start is the blind taste test's pick: the edge sings, some dirt.
    struct FilterShape: Equatable { var resonance = 0.9, width = 1.0, drive = 0.5 }
    /// [full] The filter's character under those three: "smooth", "classic" (as it always was), "warm", "acid".
    var filterCharacter: String { didSet { if filterCharacter != oldValue { prefs.set(filterCharacter, forKey: "filterCharacter"); sendLevels() } } }
    static let filterCharacters = ["smooth", "classic", "warm", "acid"]
    var eqIsolator: Bool { didSet { prefs.set(eqIsolator, forKey: "eqIsolator"); sendLevels() } }
    /// [sync] What SYNC matches: the tempo only (the default: nothing moves the track), or the tempo and the beat.
    var syncBeat: Bool { didSet { if syncBeat != oldValue { prefs.set(syncBeat, forKey: "syncBeat"); sendLevels() } } }
    /// What an engine took last for it (tests).
    @ObservationIgnored private(set) var syncBeatInEngine: Bool?
    /// [M3] Explicit software master bus headroom pad (dB): 0, −3, −6 (default), −9, −12.
    static let headroomOptions: [Double] = [0, -3, -6, -9, -12]
    var headroomDb: Double { didSet { if headroomDb != oldValue { prefs.set(headroomDb, forKey: "headroomDb"); sendLevels() } } }
    /// [H3] Crossfader response curve ("sharp", "constant", "smooth"), cut lag (0.01..0.05), reverse, disable (thru).
    static let crossfaderCurves = ["sharp", "constant", "smooth"]
    static let cutLagOptions: [Double] = [0.01, 0.02, 0.03, 0.05]
    var crossfaderCurve: String { didSet { if crossfaderCurve != oldValue { prefs.set(crossfaderCurve, forKey: "crossfaderCurve"); sendLevels() } } }
    var crossfaderCutLag: Double { didSet { if crossfaderCutLag != oldValue { prefs.set(crossfaderCutLag, forKey: "crossfaderCutLag"); sendLevels() } } }
    var crossfaderReverse: Bool { didSet { if crossfaderReverse != oldValue { prefs.set(crossfaderReverse, forKey: "crossfaderReverse"); sendLevels() } } }
    var crossfaderDisable: Bool { didSet { if crossfaderDisable != oldValue { prefs.set(crossfaderDisable, forKey: "crossfaderDisable"); sendLevels() } } }
    /// [M1] Channel volume fader curve ("fast", "linear", "smooth").
    static let faderCurves = ["fast", "linear", "smooth"]
    var faderCurve: String { didSet { if faderCurve != oldValue { prefs.set(faderCurve, forKey: "faderCurve"); sendLevels() } } }
    /// [r35] Device buffer in frames; nil = Summit's default (128).
    private(set) var buffer: Int?
    /// What a raised buffer said last (one toast for each raise).
    @ObservationIgnored private(set) var seenBufferNote: String?
    /// The normal player: "" = system default, "perform" = same as Perform, else a CoreAudio UID.
    var playerSetting: String { didSet { prefs.set(playerSetting, forKey: "player"); applyPlayer() } }

    @ObservationIgnored weak var engine: Engine?
    /// The last choice an engine was handed (tests).
    @ObservationIgnored private(set) var handedToEngine: AudioOutputChoice?
    @ObservationIgnored weak var toasts: ToastCenter?
    @ObservationIgnored weak var player: PlayerStore?
    @ObservationIgnored private let prefs: UserDefaults
    @ObservationIgnored private var listening = false
    @ObservationIgnored private(set) var lastSeenFallback: String?
    private static let queue = DispatchQueue(label: "summit.audio-output-devices", qos: .userInitiated)
    private static let watcher = CoreAudioDeviceWatcher(queue: queue)

    /// `prefs`: tests pass a scratch suite. The app's own suite (not .standard: no @AppStorage churn).
    init(prefs: UserDefaults? = nil) {
        let p = prefs ?? UserDefaults(suiteName: UITest.isRequested ? "summit.uitest.audioOutput" : "summit.audioOutput") ?? .standard
        self.prefs = p
        choice = (p.data(forKey: "choice")).flatMap { try? JSONDecoder().decode(AudioOutputChoice.self, from: $0) } ?? AudioOutputChoice()
        limiter = p.object(forKey: "limiter") as? Bool ?? true
        autoGain = p.object(forKey: "autoGain") as? Bool ?? true
        filterShape = (p.array(forKey: "filterShape") as? [Double]).flatMap { a in
            // (The old start, saved as it was: nobody's choice.)
            a != [0.4, 1, 0.1] && a.count == 3 && a.allSatisfy { (0...1).contains($0) } ? FilterShape(resonance: a[0], width: a[1], drive: a[2]) : nil
        } ?? FilterShape()
        filterCharacter = p.string(forKey: "filterCharacter").flatMap { Self.filterCharacters.contains($0) ? $0 : nil } ?? "classic"
        eqIsolator = p.object(forKey: "eqIsolator") as? Bool ?? false
        syncBeat = p.object(forKey: "syncBeat") as? Bool ?? false
        headroomDb = (p.object(forKey: "headroomDb") as? Double).flatMap { Self.headroomOptions.contains($0) ? $0 : nil } ?? -6.0
        crossfaderCurve = p.string(forKey: "crossfaderCurve").flatMap { Self.crossfaderCurves.contains($0) ? $0 : nil } ?? "constant"
        crossfaderCutLag = (p.object(forKey: "crossfaderCutLag") as? Double).flatMap { (0.005...0.15).contains($0) ? $0 : nil } ?? 0.02
        crossfaderReverse = p.object(forKey: "crossfaderReverse") as? Bool ?? false
        crossfaderDisable = p.object(forKey: "crossfaderDisable") as? Bool ?? false
        faderCurve = p.string(forKey: "faderCurve").flatMap { Self.faderCurves.contains($0) ? $0 : nil } ?? "smooth"
        autoSwitch = p.object(forKey: "autoSwitch") as? Bool ?? true
        buffer = (p.object(forKey: "buffer") as? Int).flatMap { AudioOutputLogic.bufferSizes.contains($0) ? $0 : nil }
        playerSetting = p.string(forKey: "player") ?? ""
    }

    // MARK: choosing

    /// The ticked one again: nothing. (It used to put the layout back to the device's own, and the headphones on the master.)
    func choose(_ d: OutputDeviceEntry?) {
        guard d?.uid != choice.uid else { return }
        set(AudioOutputChoice.picking(d))
    }

    func setMode(_ m: AudioOutputChoice.Mode) {
        var c = choice; c.mode = m; set(c)
    }

    func setPairs(master: Int? = nil, phones: Int? = nil) {
        var c = choice
        if let master { c.master = master }
        if let phones { c.phones = phones }
        if c.mode != .controller { c.mode = .controller }
        set(c)
    }

    func set(_ c: AudioOutputChoice) {
        guard c != choice else { return }
        choice = c
        if let data = try? JSONEncoder().encode(c) { prefs.set(data, forKey: "choice") }
        apply()
    }

    func setBuffer(_ frames: Int?) {
        buffer = frames
        prefs.set(frames, forKey: "buffer")
        engine?.setOutputBuffer(frames)
    }

    /// The picked device's entry (nil when following the system default or unplugged).
    var pickedDevice: OutputDeviceEntry? { choice.uid.flatMap { u in devices.first { $0.uid == u } } }

    // MARK: engine + player

    /// Hand the choice to the engine (returns at once; the output thread reopens) and the player.
    func apply() {
        if let engine {
            engine.setOutputPick(device: choice.uid, pairs: choice.pairs)
            handedToEngine = choice
        }
        applyPlayer()
    }

    func attach(engine: Engine) {
        self.engine = engine
        sendLevels()
        apply()
    }

    private func sendLevels() {
        try? engine?.send(json: #"{"type":"limiter","on":\#(limiter)}"#)
        try? engine?.send(json: #"{"type":"auto_gain","on":\#(autoGain)}"#)
        PerformFXModel.shared.sendExtras()
        try? engine?.send(json: #"{"type":"filter_shape","resonance":\#(filterShape.resonance),"width":\#(filterShape.width),"drive":\#(filterShape.drive)}"#)
        try? engine?.send(json: #"{"type":"filter_character","character":"\#(filterCharacter)"}"#)
        try? engine?.send(json: #"{"type":"eq_isolator","on":\#(eqIsolator)}"#)
        if let engine, (try? engine.send(json: #"{"type":"sync_phase","on":\#(syncBeat)}"#)) != nil { syncBeatInEngine = syncBeat }
        try? engine?.send(json: #"{"type":"headroom","db":\#(headroomDb)}"#)
        try? engine?.send(json: #"{"type":"crossfader_curve","curve":"\#(crossfaderCurve)","cut_lag":\#(crossfaderCutLag),"reverse":\#(crossfaderReverse),"disable":\#(crossfaderDisable)}"#)
        try? engine?.send(json: #"{"type":"fader_curve","curve":"\#(faderCurve)"}"#)
        syncPlayerLevels()
    }

    private func syncPlayerLevels() {
        player?.headroomDb = headroomDb
        player?.autoGain = autoGain
    }

    private func applyPlayer() {
        player?.setOutputDevice(uid: AudioOutputLogic.playerUID(setting: playerSetting, choice: choice, devices: devices))
        syncPlayerLevels()
    }

    /// [audit] The picked device is live: its rate is kept with the pick, for a start without it (the engine then
    /// starts at that rate, and plugging the device in needs no second conversion).
    func rememberRate(_ o: PerformOutputInfo) {
        guard let uid = choice.uid, o.uid == uid, o.fallback == nil, let r = o.deviceSampleRate, r > 0 else { return }
        if let last = lastRate, last == (uid, r) { return }
        lastRate = (uid, r)
        var all = prefs.dictionary(forKey: "rates") as? [String: Int] ?? [:]
        if all[uid] != r { all[uid] = r; prefs.set(all, forKey: "rates") }
    }
    /// The picked device's rate as last seen live (0 = never, or the system default is picked).
    var rememberedRate: Int { choice.uid.flatMap { (prefs.dictionary(forKey: "rates") as? [String: Int])?[$0] } ?? 0 }
    @ObservationIgnored private var lastRate: (String, Int)?

    /// The engine's live output changed: tell the user once when the pick went missing.
    func outputChanged(_ o: PerformOutputInfo) {
        if o.bufferNote != seenBufferNote {
            seenBufferNote = o.bufferNote
            if let n = o.bufferNote { toasts?.show(n) }
        }
        guard o.fallback != lastSeenFallback else { return }
        lastSeenFallback = o.fallback
        if let f = o.fallback { toasts?.show(f) }
    }

    // MARK: device list

    /// Start watching CoreAudio for devices coming and going (read-only). No-op in UI tests
    /// (they inject a fake list with `devicesChanged`).
    func startListening() {
        guard !listening else { return }
        listening = true
        if UITest.isRequested || ProcessInfo.processInfo.environment["SUMMIT_UIQA"] != nil { return }
        // [warmups] Registered on the device queue, not main (the first CoreAudio call loads the HAL: 17 ms on main in
        // Perform's first show), then the first list: same serial queue, so no change between the two is missed.
        Self.queue.async {
            Self.watcher.start()
        }
        refresh(initial: true)
    }

    /// Enumerate off the main thread, then publish.
    func refresh(initial: Bool) {
        Self.queue.async {
            let list = OutputDevices.list()
            Task { @MainActor in AudioOutputModel.shared.devicesChanged(list, initial: initial) }
        }
    }

    /// A new device list (from CoreAudio, or a test). Auto-switches to a newly plugged-in known
    /// controller (toast with Undo).
    func devicesChanged(_ list: [OutputDeviceEntry], initial: Bool = false) {
        let old = devices
        guard list != old else { return }
        devices = list
        applyPlayer()   // [sw-bugs] its device may have gone (or come back)
        guard autoSwitch, !initial, !LiveActivityGate.shared.isActive,
              let target = AudioOutputLogic.autoSwitchTarget(old: old, new: list, choice: choice) else { return }
        let before = choice
        choose(target)
        toasts?.show(AudioOutS.switched(target.name, AudioOutputLogic.status(device: target.name, masterPair: choice.pairs?.master,
                                                                             phonesPair: choice.pairs?.phones, fallback: nil) ?? target.name),
                     undo: { [weak self] in self?.set(before) })
    }
}

/// Watches CoreAudio system and per-device properties on a dedicated serial queue so Bluetooth
/// handshakes (0→2 channels, late names) and wired jack changes refresh the device list.
private final class CoreAudioDeviceWatcher: @unchecked Sendable {
    private static let deviceProperties: [AudioObjectPropertyAddress] = [
        AudioObjectPropertyAddress(
            mSelector: kAudioDevicePropertyStreamConfiguration,
            mScope: kAudioDevicePropertyScopeOutput,
            mElement: kAudioObjectPropertyElementMain
        ),
        AudioObjectPropertyAddress(
            mSelector: kAudioDevicePropertyDataSource,
            mScope: kAudioDevicePropertyScopeOutput,
            mElement: kAudioObjectPropertyElementMain
        ),
        AudioObjectPropertyAddress(
            mSelector: kAudioDevicePropertyJackIsConnected,
            mScope: kAudioDevicePropertyScopeOutput,
            mElement: kAudioObjectPropertyElementMain
        ),
        AudioObjectPropertyAddress(
            mSelector: kAudioObjectPropertyName,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain
        ),
    ]

    private let queue: DispatchQueue
    private var deviceBlock: AudioObjectPropertyListenerBlock?
    private var watchedDevices: [AudioDeviceID: [AudioObjectPropertyAddress]] = [:]
    private var followUps: [DispatchWorkItem] = []
    private var pendingRefresh: DispatchWorkItem?

    init(queue: DispatchQueue) {
        self.queue = queue
    }

    func start() {
        let onDeviceChange: AudioObjectPropertyListenerBlock = { [weak self] _, _ in
            self?.scheduleDebouncedRefresh()
        }
        deviceBlock = onDeviceChange

        let onDevicesChanged: AudioObjectPropertyListenerBlock = { [weak self] _, _ in
            guard let self else { return }
            self.syncDeviceListeners()
            self.publishRefresh(initial: false)
            self.scheduleFollowUps()
        }
        var addr = AudioObjectPropertyAddress(
            mSelector: kAudioHardwarePropertyDevices,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain
        )
        AudioObjectAddPropertyListenerBlock(AudioObjectID(kAudioObjectSystemObject), &addr, queue, onDevicesChanged)

        let onDefaultChanged: AudioObjectPropertyListenerBlock = { [weak self] _, _ in
            self?.publishRefresh(initial: false)
        }
        addr.mSelector = kAudioHardwarePropertyDefaultOutputDevice
        AudioObjectAddPropertyListenerBlock(AudioObjectID(kAudioObjectSystemObject), &addr, queue, onDefaultChanged)

        syncDeviceListeners()
    }

    private func currentDeviceIDs() -> Set<AudioDeviceID> {
        var addr = AudioObjectPropertyAddress(
            mSelector: kAudioHardwarePropertyDevices,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain
        )
        var size: UInt32 = 0
        guard AudioObjectGetPropertyDataSize(AudioObjectID(kAudioObjectSystemObject), &addr, 0, nil, &size) == noErr,
              size > 0 else { return [] }
        let count = Int(size) / MemoryLayout<AudioDeviceID>.stride
        var ids = [AudioDeviceID](repeating: 0, count: count)
        guard AudioObjectGetPropertyData(AudioObjectID(kAudioObjectSystemObject), &addr, 0, nil, &size, &ids) == noErr else {
            return []
        }
        return Set(ids)
    }

    private func syncDeviceListeners() {
        guard let block = deviceBlock else { return }
        let current = currentDeviceIDs()
        for (id, addrs) in watchedDevices where !current.contains(id) {
            for var addr in addrs {
                AudioObjectRemovePropertyListenerBlock(id, &addr, queue, block)
            }
            watchedDevices.removeValue(forKey: id)
        }
        for id in current where watchedDevices[id] == nil {
            var added: [AudioObjectPropertyAddress] = []
            for var addr in Self.deviceProperties {
                if AudioObjectAddPropertyListenerBlock(id, &addr, queue, block) == noErr {
                    added.append(addr)
                }
            }
            watchedDevices[id] = added
        }
    }

    private func scheduleFollowUps() {
        for item in followUps { item.cancel() }
        followUps.removeAll()
        for delay in [0.5, 1.5] {
            let item = DispatchWorkItem { [weak self] in
                guard let self else { return }
                self.syncDeviceListeners()
                self.publishRefresh(initial: false)
            }
            followUps.append(item)
            queue.asyncAfter(deadline: .now() + delay, execute: item) // ADR-0008
        }
    }

    private func scheduleDebouncedRefresh() {
        pendingRefresh?.cancel()
        let item = DispatchWorkItem { [weak self] in
            guard let self else { return }
            self.pendingRefresh = nil
            self.publishRefresh(initial: false)
        }
        pendingRefresh = item
        queue.asyncAfter(deadline: .now() + 0.15, execute: item) // ADR-0008
    }

    private func publishRefresh(initial: Bool) {
        pendingRefresh?.cancel()
        pendingRefresh = nil
        let list = OutputDevices.list()
        Task { @MainActor in AudioOutputModel.shared.devicesChanged(list, initial: initial) }
    }
}

/// Strings (English, US spelling).
@MainActor
enum AudioOutS {
    private static func t(_ k: String, _ en: String, _ v: [String: CustomStringConvertible] = [:]) -> String {
        L("audioOut." + k, en: en, v)
    }
    static var title: String { t("title", "Audio output") }
    static var systemDefault: String { t("systemDefault", "System default") }
    static func systemDefaultNow(_ n: String) -> String { t("systemDefaultNow", "System default ({n})", ["n": n]) }
    static var devicesHeader: String { t("devices", "Device") }
    static var layoutHeader: String { t("layout", "Layout") }
    static var stereo: String { t("stereo", "Headphone mix on 1–2 (Mac headphones or speakers)") }
    static var controller: String { t("controller", "Controller: master and phones on their own outputs") }
    static var masterHeader: String { t("masterHeader", "Master on") }
    static var phonesHeader: String { t("phonesHeader", "Phones on") }
    static func masterPair(_ p: String) -> String { t("masterPair", "master {p}", ["p": p]) }
    static func phonesPair(_ p: String) -> String { t("phonesPair", "phones {p}", ["p": p]) }
    static func channels(_ n: Int) -> String { t("channels", "{n} ch", ["n": n]) }
    static var knownController: String { t("knownController", "controller") }
    /// [audit] The output runs at another rate than the engine. `soon`: it changes over once nothing is loaded.
    static func converting(engine: Int, device: Int, soon: Bool) -> String {
        let s = t("converting", "Summit runs at {e} kHz and this output at {d} kHz, so the sound is converted on the way out.", ["e": FidS.khz(Double(engine)), "d": FidS.khz(Double(device))])
        return soon ? s + " " + t("convertingSoon", "It changes over by itself once the decks are empty and nothing is recording.") : s
    }
    static func notConnected(_ n: String) -> String { t("notConnected", "{n} (not connected)", ["n": n]) }
    static var fallbackShort: String { t("fallbackShort", "picked device missing") }
    /// [sw-bugs] The engine: "X won't open: playing on Y until it does".
    static var wontOpenShort: String { t("wontOpenShort", "picked device won't open") }
    static var autoSwitch: String { t("autoSwitch", "Switch to a controller when it's plugged in") }
    static var buffer: String { t("buffer", "Buffer") }
    static var bufferDefault: String { t("bufferDefault", "recommended") }
    static var bufferHelp: String { t("bufferHelp", "Smaller is quicker under your hands. If sound drops out, Summit moves to the next size by itself and tells you.") }
    static var limiter: String { t("limiter", "Limit the master so loud mixes never clip") }
    static var syncMatches: String { t("syncMatches", "Sync matches") }
    static var syncTempo: String { t("syncTempo", "Tempo only") }
    static var syncTempoBeat: String { t("syncTempoBeat", "Tempo and beat") }
    static func syncMatchesHelp(beat: Bool) -> String {
        beat ? t("syncMatchesHelpBeat", "SYNC matches the deck's tempo to the master and keeps its beats on the master's beats: the track is moved onto the beat when you press SYNC, start it, jump to a cue or let go of the jog.")
             : t("syncMatchesHelpTempo", "SYNC matches the deck's tempo to the master and keeps following it. It does not move the track: wherever you start, search, cue or nudge it, it stays there.")
    }
    static var autoGain: String { t("autoGain", "Match track loudness on load") }
    static var autoGainHelp: String { t("autoGainHelp", "Applies to the next track you load. A track already on a deck keeps its level.") }
    static var eqTitle: String { t("eqTitle", "EQ knobs all the way down") }
    static var eqMode: String { t("eqMode", "DJ EQ (−26 dB)") }
    static var isolatorMode: String { t("isolatorMode", "Isolator (silence)") }
    static var eqModeHelp: String { t("eqModeHelp", "DJ EQ: low shelf, mid bell, high shelf, cuts to −26 dB, like a club mixer. Isolator: three full bands, cuts to silence. Also in the right-click menu of the mixer's HI, MID and LOW knobs.") }
    static var headroomTitle: String { t("headroomTitle", "Master headroom") }
    static func headroomLabel(_ db: Double) -> String { db == 0 ? "0 dB" : "−\(Int(abs(db))) dB" }
    static var headroomHelp: String { t("headroomHelp", "Internal gain pad before Master Volume and the limiter so 2–4 stacked tracks stay clean even with Master at 100%.") }
    static var xfCurveTitle: String { t("xfCurveTitle", "Crossfader curve") }
    static var xfSharp: String { t("xfSharp", "Sharp (Cut)") }
    static var xfConstant: String { t("xfConstant", "Constant") }
    static var xfSmooth: String { t("xfSmooth", "Smooth") }
    static var xfCutLag: String { t("xfCutLag", "Cut lag") }
    static func cutLagLabel(_ v: Double) -> String { "\(Int((v * 100).rounded()))%" }
    static var xfReverse: String { t("xfReverse", "Reverse crossfader (Hamster)") }
    static var xfDisable: String { t("xfDisable", "Disable crossfader (Thru)") }
    static var xfCurveHelp: String { t("xfCurveHelp", "Sharp opens right off the edge for scratching and slam cuts; Constant holds both full in the middle; Smooth blends across the full travel. Also in the crossfader's right-click menu.") }
    static var faderCurveTitle: String { t("faderCurveTitle", "Channel fader curve") }
    static var faderFast: String { t("faderFast", "Fast") }
    static var faderLinear: String { t("faderLinear", "Linear") }
    static var faderSmooth: String { t("faderSmooth", "Smooth") }
    static var faderCurveHelp: String { t("faderCurveHelp", "Fast opens early for quick drops; Linear rises evenly; Smooth gives finer control near 100% for long blends. Also in each channel fader's right-click menu.") }
    static func switched(_ n: String, _ s: String) -> String { t("switched", "{n} plugged in: playing on {s}", ["n": n, "s": s]) }
    static var playerTitle: String { t("playerTitle", "Normal player output") }
    static var playerSame: String { t("playerSame", "Same as Perform") }
    static var playerNote: String { t("playerNote", "The normal player plays on channels 1–2 of its device (on a DDJ-FLX10 that's the master out).") }
    static var help: String { t("help", "Choose where Perform plays: the Mac's headphones/speakers, or a controller with master and phones on their own outputs.") }
}
