import AppKit
import PerformEngine
import SummitKit
import SummitUI
import UniformTypeIdentifiers

// [sampler] The app's side of the sampler: which sound is on which pad, kept in Summit's own data folder
// (sampler/sampler.json next to the database, loops cut from a deck as new WAVs beside it). Sounds are referred to by
// path and only ever read: no music file is copied, moved or changed.

struct SamplerPad: Codable, Equatable {
    enum Mode: String, Codable, CaseIterable { case oneShot = "one_shot", hold, loop
        var index: Int { Self.allCases.firstIndex(of: self) ?? 0 }
    }
    var path: String
    var name: String
    var mode = Mode.oneShot
    var level = 1.0
    /// How many beats the sound is (nil: worked out from its length and `bpm`).
    var beats: Double?
    var bpm: Double?
}
extension SamplerPad {
    /// Only the path has to be there: what is missing or unknown (a newer version's mode) gets its standard value.
    init(from d: Decoder) throws {
        let c = try d.container(keyedBy: CodingKeys.self)
        let path = try c.decode(String.self, forKey: .path)
        self.init(path: path, name: (try? c.decode(String.self, forKey: .name)) ?? URL(fileURLWithPath: path).deletingPathExtension().lastPathComponent,
                  mode: (try? c.decode(Mode.self, forKey: .mode)) ?? .oneShot, level: (try? c.decode(Double.self, forKey: .level)) ?? 1,
                  beats: try? c.decode(Double.self, forKey: .beats), bpm: try? c.decode(Double.self, forKey: .bpm))
    }
}

@MainActor @Observable final class SamplerModel {
    static let shared = SamplerModel()
    static let banks = Engine.samplerBanks, perBank = 16

    private struct File: Codable {
        var version = 1; var pads: [String: SamplerPad] = [:]; var bank = 0; var volume = 0.8
        init() {}
        /// Each part by itself: one that can't be read doesn't take the others with it.
        init(from d: Decoder) throws {
            struct Pad: Decodable { let pad: SamplerPad?; init(from d: Decoder) { pad = try? SamplerPad(from: d) } }
            let c = try d.container(keyedBy: CodingKeys.self)
            pads = ((try? c.decode([String: Pad].self, forKey: .pads)) ?? [:]).compactMapValues(\.pad)
            bank = (try? c.decode(Int.self, forKey: .bank)) ?? 0
            volume = (try? c.decode(Double.self, forKey: .volume)) ?? 0.8
        }
    }
    /// sampler.json holds something this version can't write back (damaged, or from a newer version): it is moved aside
    /// before the first save, never written over.
    @ObservationIgnored private var setAside = false

    private(set) var pads: [SamplerPad?] = Array(repeating: nil, count: Engine.samplerSlots)
    private(set) var sounds: [SamplerSound] = Array(repeating: SamplerSound(), count: Engine.samplerSlots)
    private(set) var bank = 0
    private(set) var cue = false
    /// Something sounds or waits for its beat (the header shows it while the strip is closed).
    private(set) var sounding = false
    @ObservationIgnored private(set) var volume = 0.8
    @ObservationIgnored private weak var engine: Engine?
    @ObservationIgnored private var gen: UInt64 = .max
    @ObservationIgnored private(set) var folder: URL?
    @ObservationIgnored private var saveTimer: Timer?
    private var toasts: ToastCenter? { PerformModel.shared.toasts }

    // MARK: kept

    /// Summit's data folder; tests and snapshots get a folder of their own that no launch shares.
    func open(data: URL?) {
        let test = PerformModel.nullOutput
        let env = ProcessInfo.processInfo.environment["SUMMIT_SAMPLER_DIR"].map { URL(fileURLWithPath: $0) }
        let scratch = FileManager.default.temporaryDirectory.appendingPathComponent("summit-sampler-\(ProcessInfo.processInfo.processIdentifier)")
        open(folder: test ? env ?? scratch : data?.appendingPathComponent("sampler") ?? scratch)
    }

    func open(folder f: URL) {
        guard f != folder else { return }
        saveNow()
        folder = f
        let url = f.appendingPathComponent("sampler.json"), data = try? Data(contentsOf: url)
        let kept = data.flatMap { try? JSONDecoder().decode(File.self, from: $0) } ?? File()
        for i in pads.indices { pads[i] = kept.pads[String(i)] }
        bank = min(max(kept.bank, 0), Self.banks - 1)
        volume = min(max(kept.volume, 0), 1)
        func object(_ d: Data?) -> NSDictionary? { d.flatMap { try? JSONSerialization.jsonObject(with: $0) } as? NSDictionary }
        setAside = FileManager.default.fileExists(atPath: url.path) && (object(data) == nil || object(data) != object(try? JSONEncoder().encode(now)))
        fillEngine()
    }

    private var now: File {
        var f = File(); f.bank = bank; f.volume = volume
        for (i, p) in pads.enumerated() { if let p { f.pads[String(i)] = p } }
        return f
    }

    private init() {
        // A change just before quitting is kept too.
        NotificationCenter.default.addObserver(forName: NSApplication.willTerminateNotification, object: nil, queue: .main) { _ in
            MainActor.assumeIsolated { SamplerModel.shared.saveNow() }
        }
    }

    private func save() {
        saveTimer?.invalidate()
        let t = Timer(timeInterval: 0.5, repeats: false) { [weak self] _ in MainActor.assumeIsolated { self?.saveNow() } }
        RunLoop.main.add(t, forMode: .common)
        saveTimer = t
    }
    func saveNow() {
        guard saveTimer != nil, let folder else { return }
        saveTimer?.invalidate(); saveTimer = nil
        do {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            let e = JSONEncoder(); e.outputFormatting = [.prettyPrinted, .sortedKeys]
            let url = folder.appendingPathComponent("sampler.json"), data = try e.encode(now)
            if setAside {
                // (moveItem never replaces a file: without room for the old one nothing is saved.)
                try FileManager.default.moveItem(at: url, to: folder.appendingPathComponent("sampler kept \(UUID().uuidString.prefix(8)).json"))
                setAside = false
            }
            try data.write(to: url, options: .atomic)
        } catch { toasts?.error(SamplerS.notSaved) }
    }

    // MARK: engine

    func engineStarted(_ e: Engine) {
        engine = e
        gen = .max
        fillEngine()
    }

    private func fillEngine() {
        guard let engine else { return }
        for i in pads.indices { if pads[i] != nil { fill(i) } else { engine.samplerClear(i) } }
        send(#"{"type":"sampler_bank","bank":\#(bank)}"#)
        send(#"{"type":"sampler_volume","value":\#(volume)}"#)
    }
    private func fill(_ i: Int) {
        guard let engine, let p = pads[i] else { return }
        try? engine.samplerLoad(i, path: p.path, bpm: p.bpm, beats: p.beats, mode: p.mode.index, level: p.level)
    }
    @discardableResult private func send(_ json: String) -> Bool {
        guard let engine else { return false }
        return (try? engine.send(json: json)) != nil
    }

    /// This frame's state: what the controller changed is taken over.
    func poll(_ each: (Int, Float) -> Void) -> SamplerNow {
        guard let engine else { if sounding { sounding = false }; return SamplerNow() }
        let n = engine.samplerNow((bank * Self.perBank)..<((bank + 1) * Self.perBank), each: each)
        let on = n.playing | n.waiting != 0
        if on != sounding { sounding = on }
        if n.gen != gen {
            gen = n.gen
            let s = engine.samplerSounds()
            if s.count == sounds.count, s != sounds { sounds = s }
        }
        // Just changed here: the engine's next state may still be the old one.
        guard CACurrentMediaTime() > ownUntil else { return n }
        if n.bank != bank, (0..<Self.banks).contains(n.bank) { bank = n.bank; save() }
        if n.cue != cue { cue = n.cue }
        if abs(n.volume - volume) > 1e-4 { volume = n.volume; save() }
        return n
    }

    // MARK: playing

    func press(_ i: Int, _ down: Bool) {
        guard engine != nil else { if down { toasts?.show(PerfS.audioOffHint) }; return }
        send(#"{"type":"sampler_pad","slot":\#(i),"down":\#(down)}"#)
        PerformModel.shared.wake()
    }
    func stop(_ i: Int) { send(#"{"type":"sampler_stop","slot":\#(i)}"#) }
    func stopAll() { send(#"{"type":"sampler_stop","slot":255}"#) }
    @ObservationIgnored private var ownUntil = 0.0
    private func mine() { ownUntil = CACurrentMediaTime() + 0.15 }
    func setBank(_ b: Int) { mine(); bank = b; send(#"{"type":"sampler_bank","bank":\#(b)}"#); save() }
    func setVolume(_ v: Double) { mine(); volume = min(max(v, 0), 1); send(#"{"type":"sampler_volume","value":\#(volume)}"#); save() }
    func toggleCue() { send(#"{"type":"sampler_cue","on":\#(!cue)}"#) }

    // MARK: filling

    /// `undo`: say what happened, with a way back.
    func set(_ i: Int, _ p: SamplerPad?, say: String? = nil) {
        guard pads.indices.contains(i) else { return }
        let was = pads[i]
        guard was != p else { return }
        pads[i] = p
        if p == nil {
            engine?.samplerClear(i)
        } else {
            var a = was, b = p   // only mode or level: the sound keeps playing
            a?.mode = .oneShot; b?.mode = .oneShot; a?.level = 1; b?.level = 1
            if a == b, let p {
                send(#"{"type":"sampler_mode","slot":\#(i),"mode":"\#(p.mode.rawValue)"}"#)
                send(#"{"type":"sampler_level","slot":\#(i),"value":\#(p.level)}"#)
            } else { fill(i) }
        }
        save()
        if let say { toasts?.show(say, undo: { [weak self] in self?.set(i, was) }) }
    }

    static let audioTypes: [UTType] = [.audio]
    static func isAudio(_ u: URL) -> Bool {
        (UTType(filenameExtension: u.pathExtension)).map { $0.conforms(to: .audio) } ?? false
    }

    /// Files dropped on (or picked for) pad `i`: the first there, more on the empty pads after it.
    func drop(files: [URL], on i: Int) {
        let ok = files.filter(Self.isAudio)
        guard !ok.isEmpty else { toasts?.show(SamplerS.notAudio); return }
        put(ok.map { SamplerPad(path: $0.path, name: $0.deletingPathExtension().lastPathComponent) }, from: i)
    }

    func drop(tracks ids: [String], on i: Int) {
        let pm = PerformModel.shared
        guard let api = pm.api, !ids.isEmpty else { return }
        Task { [weak self] in
            var new: [SamplerPad] = []
            for id in ids.prefix(Self.perBank) {
                guard let info = try? await api.performTrack(id), info.exists else { continue }
                let title = pm.library?.track(id: id)?.title ?? URL(fileURLWithPath: info.path).deletingPathExtension().lastPathComponent
                new.append(SamplerPad(path: info.path, name: title, bpm: info.bpm))
            }
            guard let self else { return }
            if new.isEmpty { self.toasts?.show(SamplerS.trackMissing) } else { self.put(new, from: i) }
        }
    }

    private func put(_ new: [SamplerPad], from i: Int) {
        let end = (i / Self.perBank + 1) * Self.perBank
        let at = [i] + ((i + 1)..<max(end, i + 1)).filter { pads[$0] == nil }
        let was = zip(at, new).map { ($0.0, pads[$0.0]) }
        for (s, p) in zip(at, new) { set(s, p) }
        toasts?.show(new.count == 1 ? SamplerS.filled(new[0].name, i) : SamplerS.filledMany(was.count), undo: { [weak self] in
            for (s, p) in was { self?.set(s, p) }
        })
    }

    /// The running loop of a deck, as a new file of Summit's own.
    func capture(deck d: Int, to i: Int) {
        guard let engine, let folder else { toasts?.show(PerfS.audioOffHint); return }
        let pm = PerformModel.shared
        let title = pm.trackIDs[d].flatMap { pm.library?.track(id: $0)?.title } ?? SamplerS.deckLoop(d)
        let f = DateFormatter(); f.locale = Locale(identifier: "en_US_POSIX"); f.dateFormat = "yyyy-MM-dd HH-mm-ss-SSS"
        let url = folder.appendingPathComponent("Loop \(f.string(from: Date())).wav")
        Task { [weak self] in
            let r = await Task.detached { () -> Result<(beats: Double, seconds: Double), Error> in
                Result {
                    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
                    return try engine.samplerCapture(deck: d, path: url.path)
                }
            }.value
            switch r {
            case .success(let c):
                self?.set(i, SamplerPad(path: url.path, name: title, mode: .loop, beats: c.beats.isFinite && c.beats > 0 ? c.beats : nil), say: SamplerS.captured(d, i))
            case .failure: self?.toasts?.show(SamplerS.captureFailed(d))
            }
        }
    }

    func choose(for i: Int, in window: NSWindow?) {
        let p = NSOpenPanel()
        p.allowedContentTypes = Self.audioTypes
        p.allowsMultipleSelection = true
        p.message = SamplerS.chooseMessage
        let done: (NSApplication.ModalResponse) -> Void = { [weak self] r in if r == .OK { self?.drop(files: p.urls, on: i) } }
        if let window { p.beginSheetModal(for: window, completionHandler: done) } else { p.begin(completionHandler: done) }
    }
}

@MainActor enum SamplerS {
    private static func t(_ k: String, _ en: String, _ v: [String: CustomStringConvertible] = [:]) -> String { L("perform.sampler." + k, en: en, v) }
    static func pad(_ i: Int) -> Int { i % 16 + 1 }
    static var title: String { t("title", "Sampler") }
    static var buttonHelp: String { t("buttonHelp", "Show or hide the sampler: 16 pads for your own sounds (horns, shouts, drops, loops). On a controller: the SAMPLER pad mode") }
    static var bankHelp: String { t("bankHelp", "Four banks of 16 pads. DDJ-FLX10: the PAGE buttons. The left deck's pads play 1–8, the right deck's 9–16") }
    static var level: String { t("level", "Level") }
    static var cue: String { t("cue", "Cue") }
    static var cueHelp: String { t("cueHelp", "Hear the sampler in the headphones") }
    static var stop: String { t("stop", "Stop") }
    static var stopClosed: String { t("stopClosed", "Stop sampler") }
    static var stopHelp: String { t("stopHelp", "Stop every sound of the sampler") }
    static var empty: String { t("empty", "Drop a sound") }
    static var emptyHelp: String { t("emptyHelp", "Drop an audio file from Finder or a track from the list here, or click to choose one or to keep a deck's running loop. The sounds are your own files (any sample pack you have): Summit only reads them") }
    static func padHelp(_ p: SamplerPad, _ s: SamplerSound) -> String {
        if let e = s.error, s.status == .error { return t("padError", "{n} can't be played: {e}\n{p}", ["n": p.name, "e": e, "p": p.path]) }
        let sec = s.seconds.map { String(format: "%.1f s", $0) } ?? ""
        return t("padHelp", "{n} · {m} {s}\n{h}. Right-click for mode, level and Remove", ["n": p.name, "m": mode(p.mode), "s": sec, "h": modeHelp(p.mode)])
    }
    static func mode(_ m: SamplerPad.Mode) -> String {
        switch m { case .oneShot: t("oneShot", "One-shot"); case .hold: t("hold", "Hold"); case .loop: t("loop", "Loop") }
    }
    static func modeHelp(_ m: SamplerPad.Mode) -> String {
        switch m {
        case .oneShot: t("oneShotHelp", "Plays to the end; press again to start over")
        case .hold: t("holdHelp", "Plays while you hold the pad")
        case .loop: t("loopHelp", "Repeats in the master tempo, from the next beat; press again to stop")
        }
    }
    static func modeItem(_ m: SamplerPad.Mode) -> String {
        switch m {
        case .oneShot: t("oneShotItem", "One-shot: plays to the end")
        case .hold: t("holdItem", "Hold: plays while pressed")
        case .loop: t("loopItem", "Loop: repeats in the master tempo")
        }
    }
    static var modeButton: String { t("modeButton", "Mode, level, remove") }
    static var length: String { t("length", "Length of the sound") }
    static func beats(_ b: Double) -> String { let n = b == b.rounded() ? String(Int(b)) : String(format: "%.2g", b); return b == 1 ? t("beat1", "1 beat") : t("beats", "{n} beats", ["n": n]) }
    static var lengthAuto: String { t("lengthAuto", "Work it out") }
    static var choose: String { t("choose", "Choose a sound…") }
    static var replace: String { t("replace", "Replace the sound…") }
    static var chooseMessage: String { t("chooseMessage", "Pick one or more sounds. More than one fill the empty pads after this one. The files stay where they are.") }
    static func capture(_ d: Int) -> String { t("capture", "Keep the loop of deck {d}", ["d": performDeckLetter(d)]) }
    static var captureNone: String { t("captureNone", "Keep a deck's loop (none is running)") }
    static var remove: String { t("remove", "Remove from the pad") }
    static var finder: String { t("finder", "Show in Finder") }
    static func removed(_ n: String, _ i: Int) -> String { t("removed", "{n} removed from pad {i}", ["n": n, "i": pad(i)]) }
    static func filled(_ n: String, _ i: Int) -> String { t("filled", "{n} on pad {i}", ["n": n, "i": pad(i)]) }
    static func filledMany(_ n: Int) -> String { t("filledMany", "{n} pads filled", ["n": n]) }
    static func modeSet(_ n: String, _ m: SamplerPad.Mode) -> String { t("modeSet", "{n}: {m}", ["n": n, "m": mode(m)]) }
    static func lengthSet(_ n: String, _ b: Double?) -> String { t("lengthSet", "{n}: {b}", ["n": n, "b": b.map(beats) ?? lengthAuto]) }
    static func deckLoop(_ d: Int) -> String { t("deckLoop", "Loop from deck {d}", ["d": performDeckLetter(d)]) }
    static func captured(_ d: Int, _ i: Int) -> String { t("captured", "Loop of deck {d} on pad {i}", ["d": performDeckLetter(d), "i": pad(i)]) }
    static func captureFailed(_ d: Int) -> String { t("captureFailed", "Couldn't keep the loop: start a loop on deck {d} first", ["d": performDeckLetter(d)]) }
    static var notAudio: String { t("notAudio", "That isn't an audio file") }
    static var trackMissing: String { t("trackMissing", "The track's file wasn't found") }
    static var notSaved: String { t("notSaved", "The sampler couldn't be saved") }
}
