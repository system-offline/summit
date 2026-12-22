import CPerformEngine
import Foundation

/// One fixture's live output (C struct, no wrapper so a buffer of them can be filled without copying):
/// `id`, `r g b w a uv` (emitter colour at full, 0...255), `intensity` 0...1, `pan`/`tilt` (NaN = none).
public typealias LightFixture = PELightFixture

/// Lighting subsystem (Mac only) over `pe_light_*` in perform_engine.h. Contract and schemas:
/// `perform/LIGHTING.md`. Zero cost when off: nothing runs until `enable`, and `disable` joins the
/// render thread, blacks out and closes the output, and frees every show.
///
/// Same thread rules as `Engine`: callable from any thread; `frame()` and `fixtures(into:)` are the
/// per-display-frame calls (struct copies, no allocation).
public struct Lighting: @unchecked Sendable {
    let engine: Engine

    public enum Output: Sendable, Equatable {
        case none
        /// Art-Net to "host[:port]"; nil = 127.0.0.1:6454 (LightViz).
        case artNet(target: String?)
        /// Enttec DMX USB Pro (or compatible) on a serial device, carrying one venue universe.
        case enttec(port: String, universe: Int)
        /// SoundSwitch Control One / Micro DMX over USB (serial nil = first unit found). Opens the real
        /// device: only on an explicit user action. Venue universes 0/1 → DMX 1/2. Connects and
        /// reconnects on its own; problems (e.g. "quit SoundSwitch") show in `status().output_error`.
        case controlOne(serial: String?)
    }

    public enum DeckLight: Int32, Sendable {
        case none = 0, show = 1, autoloop = 2
    }

    // MARK: on / off

    /// Turn lighting on. `venue`: nil = "MAIN" (imported read-only from SoundSwitch on first use),
    /// a saved venue name, a path to a venue JSON file, or venue JSON.
    public func enable(venue: String? = nil) throws {
        let r = venue.map { pe_light_enable(engine.h, $0) } ?? pe_light_enable(engine.h, nil)
        if r != PE_OK { throw EngineError.last(r) }
    }

    public func disable() { _ = pe_light_disable(engine.h) }

    /// [rig] Take over another engine's running lighting without a restart: the DMX output stays open and sending, the
    /// venue, settings, holds and overrides stay. The lights then follow this engine's decks; load their shows again.
    public func takeOver(from other: Engine) throws {
        let r = pe_light_move(other.h, engine.h)
        if r != PE_OK { throw EngineError.last(r) }
    }

    public var isEnabled: Bool { pe_light_enabled(engine.h) }

    // MARK: shows

    /// Put a show (JSON) on a deck, bound to the track loaded there now. nil = back to the autoloop.
    public func loadShow(deck: Int, json: String?) throws {
        let r = json.map { pe_light_load_show(engine.h, Int32(deck), $0) } ?? pe_light_load_show(engine.h, Int32(deck), nil)
        if r != PE_OK { throw EngineError.last(r) }
    }

    /// Load the saved show for a track onto a deck. Returns false when the track has none (autoloop).
    @discardableResult
    public func loadSavedShow(deck: Int, trackId: String) throws -> Bool {
        let r = pe_light_load_track(engine.h, Int32(deck), trackId)
        if r < 0 { throw EngineError.last(r) }
        return r == 1
    }

    public static func hasShow(trackId: String) -> Bool { pe_light_has_show(trackId) }

    /// The saved show JSON (timeline + sections for the "why" view), nil if none.
    public static func showJSON(trackId: String) -> String? {
        guard let p = pe_light_show_json(trackId) else { return nil }
        defer { pe_string_free(p) }
        return String(cString: p)
    }

    public static func removeShow(trackId: String) throws {
        let r = pe_light_remove_show(trackId)
        if r != PE_OK { throw EngineError.last(r) }
    }

    /// Import the track's SoundSwitch script as its show (lighting must be on).
    public func importSoundSwitchShow(trackId: String, path: String, bpm: Double?) throws {
        let r = pe_light_import_soundswitch_show(engine.h, trackId, path, bpm ?? 0)
        if r != PE_OK { throw EngineError.last(r) }
    }

    // MARK: generation

    public struct Job: Sendable {
        public var progress: Float
        public var done: Bool
        public var failed: Bool
        public var elapsedMs: Double
    }

    public struct JobDetails: Decodable, Sendable {
        public var id: UInt64
        public var track_id: String
        public var progress: Float
        public var done: Bool
        public var error: String?
        public var show_path: String?
        public var elapsed_ms: Double
        /// [songform2] "analyse" | "stems" (the section model's stems are being separated) | "model" (it is
        /// listening) | "show".
        public var stage: String?
        /// Whether the section model's view went into the show's sections (nil: not a fused Sections choice).
        public var model_used: Bool?
        /// The model did not listen in this job but would in one that may separate stems.
        public var model_pending: Bool?
        public var model_note: String?
    }

    /// Start generating a show (works with lighting on or off). Returns the job id.
    public func generate(trackId: String, path: String, bpm: Double?, beatOffset: Double?, duration: Double?,
                         style: String? = nil) throws -> UInt64 {
        var job: UInt64 = 0
        let r: Int32
        if let style {
            r = pe_light_generate(engine.h, trackId, path, bpm ?? .nan, beatOffset ?? 0, duration ?? 0, style, &job)
        } else {
            r = pe_light_generate(engine.h, trackId, path, bpm ?? .nan, beatOffset ?? 0, duration ?? 0, nil, &job)
        }
        if r != PE_OK { throw EngineError.last(r) }
        return job
    }

    public func job(_ id: UInt64) -> Job? {
        var j = PELightJob()
        guard pe_light_job(engine.h, id, &j) == PE_OK else { return nil }
        return Job(progress: j.progress, done: j.done, failed: j.failed, elapsedMs: j.elapsed_ms)
    }

    public func jobDetails(_ id: UInt64) -> JobDetails? {
        guard let p = pe_light_job_json(engine.h, id) else { return nil }
        defer { pe_string_free(p) }
        return try? JSONDecoder().decode(JobDetails.self, from: Data(String(cString: p).utf8))
    }

    public func cancel(job id: UInt64) { _ = pe_light_job_cancel(engine.h, id) }

    /// Generate and wait; `progress` is called with 0...1. Returns the saved show's path.
    public func generateAndWait(trackId: String, path: String, bpm: Double?, beatOffset: Double?, duration: Double?,
                                style: String? = nil, progress: (@Sendable (Float) -> Void)? = nil) async throws -> String {
        let id = try generate(trackId: trackId, path: path, bpm: bpm, beatOffset: beatOffset, duration: duration, style: style)
        while true {
            if Task.isCancelled { cancel(job: id); throw CancellationError() }
            if let j = job(id) {
                progress?(j.progress)
                if j.done {
                    let d = jobDetails(id)
                    if j.failed { throw EngineError.engine(d?.error ?? "light show generation failed") }
                    return d?.show_path ?? ""
                }
            }
            try await Task.sleep(for: .milliseconds(30))
        }
    }

    /// [songform2] Generate and wait, with the job's stage beside its progress; returns the finished job's
    /// details (the show's path, whether the section model listened).
    public func generateJob(trackId: String, path: String, bpm: Double?, beatOffset: Double?, duration: Double?,
                            style: String? = nil, progress: (@Sendable (Float, String) -> Void)? = nil) async throws -> JobDetails {
        let id = try generate(trackId: trackId, path: path, bpm: bpm, beatOffset: beatOffset, duration: duration, style: style)
        var polls = 0
        var stage = "analyse"
        while true {
            if Task.isCancelled { cancel(job: id); throw CancellationError() }
            if let j = job(id) {
                if polls % 5 == 0 || j.done, let d = jobDetails(id) {
                    stage = d.stage ?? stage
                    if j.done {
                        if j.failed { throw EngineError.engine(d.error ?? "light show generation failed") }
                        progress?(1, stage)
                        return d
                    }
                }
                progress?(j.progress, stage)
            }
            polls += 1
            try await Task.sleep(for: .milliseconds(30))
        }
    }

    // MARK: output and controls

    public func setOutput(_ o: Output) throws {
        let r: Int32
        switch o {
        case .none: r = pe_light_set_output(engine.h, PE_LIGHT_OUTPUT_NONE, nil, 0)
        case .artNet(let t):
            r = t.map { pe_light_set_output(engine.h, PE_LIGHT_OUTPUT_ARTNET, $0, 0) }
                ?? pe_light_set_output(engine.h, PE_LIGHT_OUTPUT_ARTNET, nil, 0)
        case .enttec(let port, let u): r = pe_light_set_output(engine.h, PE_LIGHT_OUTPUT_ENTTEC, port, Int32(u))
        case .controlOne(let serial):
            r = serial.map { pe_light_set_output(engine.h, PE_LIGHT_OUTPUT_CONTROL_ONE, $0, 0) }
                ?? pe_light_set_output(engine.h, PE_LIGHT_OUTPUT_CONTROL_ONE, nil, 0)
        }
        if r != PE_OK { throw EngineError.last(r) }
    }

    public static func serialPorts() -> [String] {
        guard let p = pe_light_serial_ports_json() else { return [] }
        defer { pe_string_free(p) }
        return (try? JSONDecoder().decode([String].self, from: Data(String(cString: p).utf8))) ?? []
    }

    public struct USBDevice: Decodable, Sendable {
        public var model: String
        public var vendor_id: UInt16
        public var product_id: UInt16
        public var serial: String?
        public var location_id: UInt32
        public var device_version: UInt16
    }

    /// Control One / Micro DMX units on the bus (read-only enumeration; nothing is opened).
    public static func usbDevices() -> [USBDevice] {
        guard let p = pe_light_usb_devices_json() else { return [] }
        defer { pe_string_free(p) }
        return (try? JSONDecoder().decode([USBDevice].self, from: Data(String(cString: p).utf8))) ?? []
    }

    private func command(_ json: String) throws {
        let r = pe_light_command(engine.h, json)
        if r != PE_OK { throw EngineError.last(r) }
    }

    public func setBlackout(_ on: Bool) throws { try command(#"{"type":"blackout","on":\#(on)}"#) }
    /// Master dimmer 0...1.
    public func setMaster(_ v: Double) throws { try command(#"{"type":"master","value":\#(max(0, min(1, v)))}"#) }
    /// [flash] Most whole-rig flashes a second at the output: 3, 5 or 0 (no limit).
    public func setFlashLimit(_ perSecond: Int) throws { try command(#"{"type":"flash_limit","per_s":\#(perSecond)}"#) }
    // [mixlight] How the lights follow the decks: by themselves (auto), by the faders, or the loudest deck only.
    public enum FollowMode: UInt8, Sendable, CaseIterable {
        case auto = 0, faders = 1, loudest = 2
        public var name: String { ["auto", "faders", "loudest"][Int(rawValue)] }
    }
    /// A deck's part in the light mix right now.
    public enum MixRole: UInt8, Sendable { case off = 0, lead = 1, second = 2, layer = 3 }
    /// The user's say on a deck's role (auto = inferred).
    public enum RoleChoice: UInt8, Sendable, CaseIterable {
        case auto = 0, primary = 1, layer = 2, off = 3
        public var name: String { ["auto", "primary", "layer", "off"][Int(rawValue)] }
    }
    public static let decks = Int(PE_LIGHT_DECKS)
    public func setFollow(_ mode: FollowMode) throws { try command(#"{"type":"follow","mode":"\#(mode.name)"}"#) }
    /// Pin the lead to a deck (nil = let the mix decide).
    public func setHold(deck: Int?) throws { try command(#"{"type":"hold","deck":\#(deck.map(String.init) ?? "null")}"#) }
    public func setRole(deck: Int, _ role: RoleChoice) throws { try command(#"{"type":"role","deck":\#(deck),"role":"\#(role.name)"}"#) }
    /// Autoloop for decks without a show ("dynamic", "upbeat", "smooth", "random"); nil = dark.
    public func setAutoloop(_ name: String?) throws {
        try command(name.map { #"{"type":"autoloop","name":"\#($0)"}"# } ?? #"{"type":"autoloop","name":null}"#)
    }

    // MARK: state

    /// Per-frame lighting state (fast path).
    public struct Frame: Sendable {
        public let raw: PELightFrame
        public var enabled: Bool { raw.enabled }
        public var running: Bool { raw.running }
        public var blackout: Bool { raw.blackout }
        public var followMaster: Bool { raw.follow_master }
        public var outputOK: Bool { raw.output_ok }
        public var fixtureCount: Int { Int(raw.fixture_count) }
        public var fps: Float { raw.fps }
        public var renderMicros: Float { raw.render_us }
        public var master: Float { raw.master }
        public var frames: UInt64 { raw.frames }
        /// [flash] The flash limit is holding the rig back right now.
        public var flashLimiting: Bool { raw.flash_limiting != 0 }
        private static func at<T, E>(_ tuple: T, _ d: Int, _ zero: E) -> E {
            guard d >= 0, d < Lighting.decks else { return zero }
            return withUnsafeBytes(of: tuple) { $0.load(fromByteOffset: d * MemoryLayout<E>.stride, as: E.self) }
        }
        public func deckLight(_ d: Int) -> DeckLight { DeckLight(rawValue: Self.at(raw.deck_light, d, Int32(0))) ?? .none }
        public func weight(_ d: Int) -> Float { Self.at(raw.weights, d, Float(0)) }
        public func position(_ d: Int) -> Double { Self.at(raw.positions, d, Double(0)) }
        // [mixlight]
        public var followMode: FollowMode { FollowMode(rawValue: raw.follow_mode) ?? .auto }
        /// Leading deck / the other primary in the blend / the deck a handover waits for (nil = none).
        public var lead: Int? { raw.lead >= 0 ? Int(raw.lead) : nil }
        public var second: Int? { raw.second >= 0 ? Int(raw.second) : nil }
        public var pending: Int? { raw.pending >= 0 ? Int(raw.pending) : nil }
        public var hold: Int? { raw.hold >= 0 ? Int(raw.hold) : nil }
        /// Share of the fixtures the second primary's show is on, 0...0.5.
        public var share: Float { raw.share }
        public func role(_ d: Int) -> MixRole { MixRole(rawValue: Self.at(raw.roles, d, UInt8(0))) ?? .off }
        /// Inferred (or chosen) kind: a layer (loop, sample, acapella) rather than a full track.
        public func isLayer(_ d: Int) -> Bool { Self.at(raw.layer, d, UInt8(0)) != 0 }
        public func roleChoice(_ d: Int) -> RoleChoice { RoleChoice(rawValue: Self.at(raw.role_choice, d, UInt8(0))) ?? .auto }
        public var jobsRunning: Int { Int(raw.jobs_running) }
    }

    /// [zerocopy] From the render thread's region (no lighting mutex); while off, the call (remembered settings).
    public func frame() -> Frame {
        if Self.regionReads, let s = shared {
            let f = Self.read(s) { $0.pointee.frame }
            if f.enabled { return Frame(raw: f) }
        }
        var f = PELightFrame()
        _ = pe_light_frame(engine.h, &f)
        return Frame(raw: f)
    }

    /// [zerocopy] Per-frame `frame()` / `fixtures(into:)` from the region (on; `SUMMIT_LIGHT_REGION=0` or
    /// `SUMMIT_ZEROCOPY_OFF=1` turns it off, back to the locking calls).
    static let regionReads = !JSONGate.bypass && ProcessInfo.processInfo.environment["SUMMIT_LIGHT_REGION"] != "0"

    /// [zerocopy] The lighting region (`pe_light_shared`), nil for a NULL engine.
    var shared: UnsafePointer<PELightShared>? { pe_light_shared(engine.h) }

    /// Seqlock read in place: `body` only reads, retried if the render thread published meanwhile.
    @inline(__always)
    static func read<T>(_ s: UnsafePointer<PELightShared>, _ body: (UnsafePointer<PELightSharedData>) -> T) -> T {
        let seq = UnsafeRawPointer(s).assumingMemoryBound(to: UInt64.self)
        let slots = (UnsafeRawPointer(s) + MemoryLayout<PELightShared>.offset(of: \PELightShared.d)!).assumingMemoryBound(to: PELightSharedData.self)
        while true {
            let v = pe_seq_begin(seq)
            let r = body(slots + Int(v & 1))
            if pe_seq_valid(seq, v) { return r }
        }
    }

    /// [zerocopy] The output's name and error from the region (no JSON, no lock); nil while lighting is off.
    /// `rev` changes when either changes: compare it before building strings.
    public func outputStatus() -> (output: String?, error: String?, rev: UInt32)? {
        guard !JSONGate.bypass, let s = shared else { return nil }
        let r: (Bool, UInt32, [CChar], [CChar]) = Self.read(s) { d in
            let raw = UnsafeRawPointer(d)
            let o = raw + MemoryLayout<PELightSharedData>.offset(of: \PELightSharedData.output)!
            let e = raw + MemoryLayout<PELightSharedData>.offset(of: \PELightSharedData.output_error)!
            return (d.pointee.frame.enabled, d.pointee.output_rev,
                    Array(UnsafeBufferPointer(start: o.assumingMemoryBound(to: CChar.self), count: 64)),
                    Array(UnsafeBufferPointer(start: e.assumingMemoryBound(to: CChar.self), count: 192)))
        }
        guard r.0 else { return nil }
        func str(_ a: [CChar]) -> String? { let s = a.withUnsafeBufferPointer { String(cString: $0.baseAddress!) }; return s.isEmpty ? nil : s }
        return (str(r.2), str(r.3), r.1)
    }

    /// Live per-fixture output (venue order) into `buffer` (resized to the fixture count if needed;
    /// reuse the array across frames to avoid allocation). Returns the fixture count (0 when off).
    /// Fields: id, r g b w a uv (emitter colour at full), intensity 0...1, pan/tilt (NaN = none).
    @discardableResult
    public func fixtures(into buffer: inout [LightFixture]) -> Int {
        // [zerocopy] from the render thread's region (no lighting mutex) when the venue fits in it
        if Self.regionReads, let s = shared {
            let done: Int? = Self.read(s) { d -> Int? in
                guard d.pointee.frame.enabled else { return nil }
                let n = Int(d.pointee.fixture_count)
                guard n <= Int(PE_LIGHT_SHARED_FIXTURES) else { return nil }
                if buffer.count < n { buffer = Array(repeating: LightFixture(), count: n) }
                let src = (UnsafeRawPointer(d) + MemoryLayout<PELightSharedData>.offset(of: \PELightSharedData.fixtures)!)
                    .assumingMemoryBound(to: PELightFixture.self)
                buffer.withUnsafeMutableBufferPointer { $0.baseAddress!.update(from: src, count: n) }
                return n
            }
            if let done { return done }
        }
        let n = Int(buffer.withUnsafeMutableBufferPointer { pe_light_fixtures(engine.h, $0.baseAddress, $0.count) })
        if n > buffer.count {
            buffer = Array(repeating: LightFixture(), count: n)
            _ = buffer.withUnsafeMutableBufferPointer { pe_light_fixtures(engine.h, $0.baseAddress, $0.count) }
        }
        return max(0, n)
    }

    /// The 512 DMX slots last rendered for a venue universe (DMX monitor), nil if not in the venue.
    public func dmx(universe: Int) -> [UInt8]? {
        var out = [UInt8](repeating: 0, count: 512)
        let r = out.withUnsafeMutableBufferPointer { pe_light_dmx(engine.h, Int32(universe), $0.baseAddress) }
        return r == PE_OK ? out : nil
    }

    public struct Venue: Decodable, Sendable {
        public struct Channel: Decodable, Sendable {
            public var offset: Int
            public var kind: String
            public var name: String?
        }
        public struct Fixture: Decodable, Sendable {
            public var id: UInt32
            public var name: String
            public var kind: String
            public var profile: String?
            public var mode: String?
            public var universe: Int
            public var address: Int
            public var channels: [Channel]
            /// Metres: x right, y up, z towards the audience.
            public var position: [Float]?
            public var beam_angle: Float?
            /// Colour cells (pixel bars: 16); nil / 1 = one colour. [pixels]
            public var cells: Int?
            /// [rig] Beam direction at rest (unit vector) and "floor" | "truss" | "wall".
            public var aim: [Float]?
            public var mount: String?
        }
        public struct Group: Decodable, Sendable {
            public var name: String
            public var fixtures: [UInt32]
        }
        public var name: String
        public var source: String?
        public var fixtures: [Fixture]
        public var groups: [Group]
        public var notes: [String]?
    }

    /// The running venue (fixture order = `fixtures(into:)` order), nil when off.
    public func venue() -> Venue? {
        guard let p = pe_light_venue_json(engine.h) else { return nil }
        defer { pe_string_free(p) }
        return try? JSONDecoder().decode(Venue.self, from: Data(String(cString: p).utf8))
    }

    public struct Status: Decodable, Sendable {
        public struct Settings: Decodable, Sendable {
            public var master: Float
            public var blackout: Bool
            public var follow_master: Bool
            public var autoloop: String?
        }
        public var enabled: Bool
        public var venue: String?
        public var output: String?
        public var output_error: String?
        public var show_ids: [String]
        public var fps: Float?
        public var settings: Settings
        public var styles: [String]
        public var autoloops: [String]
        public var jobs_running: Int
    }

    /// Slow path: output name/error, show ids per deck, settings, available styles and autoloops.
    public func status() -> Status? {
        guard let p = pe_light_status_json(engine.h) else { return nil }
        defer { pe_string_free(p) }
        return JSONGate.decode("light.status", p, as: Status.self)   // [zerocopy] decode on change
    }

    public struct Venues: Decodable, Sendable {
        public var saved: [String]
        public var soundswitch: [String]
        public var soundswitch_project: String?
    }

    public static func venues() -> Venues? {
        guard let p = pe_light_venues_json() else { return nil }
        defer { pe_string_free(p) }
        return try? JSONDecoder().decode(Venues.self, from: Data(String(cString: p).utf8))
    }

    /// (Re-)import a venue from the active SoundSwitch project (read-only) and save it.
    @discardableResult
    public static func importVenue(_ name: String = "MAIN") throws -> Venue {
        guard let p = pe_light_import_venue(name) else { throw EngineError.last(PE_ERR_ENGINE) }
        defer { pe_string_free(p) }
        return try JSONDecoder().decode(Venue.self, from: Data(String(cString: p).utf8))
    }
}

extension Engine {
    /// The lighting subsystem of this engine (off until `lighting.enable()`).
    public var lighting: Lighting { Lighting(engine: self) }
}
