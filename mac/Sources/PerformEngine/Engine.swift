import CPerformEngine
import Foundation

/// The Perform DJ engine (Rust, in-process, its own audio thread) behind the C ABI in
/// `CPerformEngine/include/perform_engine.h`. Contract: `perform/DESIGN.md`.
///
/// Thread rules (why this is `@unchecked Sendable`):
/// - Every method may be called from any thread or actor, concurrently. The engine is internally
///   synchronised; nothing here ever waits on the audio thread (commands go through a lock-free
///   queue, state comes from a triple buffer).
/// - `snapshot()` is the per-display-frame call (~0.1 µs, no allocation). `state()` decodes JSON
///   and allocates: call it a few times a second at most, off the hot path.
/// - The engine stops when the last reference goes away (`deinit`). Keep one instance for the app's
///   lifetime; don't let it be released while another thread is mid-call (hold a strong reference).
public final class Engine: @unchecked Sendable {
    public enum Output: Sendable {
        /// The system default output; follows headphones / AirPods / unplugging by itself.
        case systemDefault
        /// No sound card: a clock renders at real-time pace and discards the audio (tests).
        case null
    }

    public struct Config: Sendable {
        public var output: Output
        /// nil = device rate (48000 for `.null`).
        public var sampleRate: Int?
        /// nil = 256 frames.
        public var bufferFrames: Int?
        /// Watch for a DJControl CoreMIDI port and keep reconnecting to it.
        public var midiAutoconnect: Bool

        public init(output: Output = .systemDefault, sampleRate: Int? = nil, bufferFrames: Int? = nil,
                    midiAutoconnect: Bool = true) {
            self.output = output
            self.sampleRate = sampleRate
            self.bufferFrames = bufferFrames
            self.midiAutoconnect = midiAutoconnect
        }

        /// Silent engine for tests and previews.
        public static let null = Config(output: .null, midiAutoconnect: false)
    }

    let h: OpaquePointer  // internal: Lighting.swift uses it
    /// [zerocopy] The engine's shared frame region (`pe_shared`): the audio thread publishes into it
    /// after every buffer; reads are in place (seqlock), no call into the engine. Valid until deinit.
    public let shared: UnsafePointer<PEShared>
    /// [zerocopy] JSON decodes of engine state on this engine (test hook: no periodic path may decode JSON).
    public internal(set) var jsonDecodes = 0

    /// Starts the audio output (blocks a few ms while it opens).
    public init(_ config: Config = Config()) throws {
        var c = PEConfig(
            output: config.output == .null ? 1 : 0,
            sample_rate: UInt32(config.sampleRate ?? 0),
            buffer_frames: UInt32(config.bufferFrames ?? 0),
            midi_autoconnect: config.midiAutoconnect)
        guard let h = pe_create(&c) else { throw EngineError.last(PE_ERR_ENGINE) }
        self.h = h
        guard let s = pe_shared(h) else { pe_destroy(h); throw EngineError.last(PE_ERR_ENGINE) }
        self.shared = s
    }

    deinit { pe_destroy(h) }

    public var sampleRate: Int { Int(pe_sample_rate(h)) }

    /// Host time now, in the same base as `EngineFrame.hostTime` and `CADisplayLink` timestamps.
    public static func hostTime() -> Double { pe_host_time() }
    /// Smallest device buffer the engine runs at `rate` Hz (128 frames at 88.2/96 kHz, 32 below).
    public static func minBufferFrames(rate: Int) -> Int { Int(pe_min_buffer_frames(UInt32(max(rate, 0)))) }

    // MARK: commands

    /// Send one typed command (no JSON on this path). Throws `EngineError.invalid` for bad values.
    public func send(_ command: EngineCommand) throws {
        var c = command.cValue
        let r = pe_command(h, &c)
        if r != PE_OK { throw EngineError.last(r) }
    }

    /// Fire-and-forget variant for gesture handlers (faders, jog): returns false if refused.
    @discardableResult
    public func trySend(_ command: EngineCommand) -> Bool {
        var c = command.cValue
        return pe_command(h, &c) == PE_OK
    }

    /// Send a raw JSON command (DESIGN.md table), e.g. `{"type":"play","deck":0}`.
    public func send(json: String) throws {
        let r = pe_command_json(h, json)
        if r != PE_OK { throw EngineError.last(r) }
    }

    // MARK: loading

    /// Start decoding `path` into `deck` (0/1) and return the load generation. The deck shows
    /// `.loading` until `snapshot().deck(deck).loadGen == gen` with status `.ready` / `.error`.
    /// The file is opened read-only. `bpm` nil = unknown (loops assume 120, no sync phase).
    @discardableResult
    public func startLoad(deck: Int, path: String, bpm: Double? = nil, lufs: Double? = nil, truePeakDb: Double? = nil, hasGrid: Bool = false) throws -> UInt64 {
        var gen: UInt64 = 0
        let r = pe_load_levelled_v2(h, Int32(deck), path, bpm ?? .nan, lufs ?? .nan, truePeakDb ?? .nan, hasGrid, &gen)
        if r != PE_OK { throw EngineError.last(r) }
        return gen
    }

    /// Wait for an already-started load `gen` on `deck` to reach `.ready` (returns its frame).
    @discardableResult
    public func waitForLoad(deck: Int, gen: UInt64, path: String, timeout: Duration = .seconds(60)) async throws -> DeckFrame {
        let clock = ContinuousClock()
        let deadline = clock.now.advanced(by: timeout)
        while true {
            let d = snapshot().deck(deck)
            if d.loadGen > gen { throw EngineError.superseded }
            if d.loadGen == gen {
                switch d.status {
                case .ready: return d
                case .error:
                    let msg = (try? state().decks).flatMap { $0.indices.contains(deck) ? $0[deck].error : nil }
                    throw EngineError.loadFailed(msg ?? "could not load \(path)")
                case .empty: throw EngineError.superseded
                case .loading: break
                }
            }
            if clock.now >= deadline { throw EngineError.loadFailed("timed out loading \(path)") }
            try await Task.sleep(for: .milliseconds(1))
        }
    }

    /// Load and wait until the track is decoded and live on the deck.
    @discardableResult
    public func load(deck: Int, path: String, bpm: Double? = nil, lufs: Double? = nil, truePeakDb: Double? = nil, hasGrid: Bool = false, timeout: Duration = .seconds(60)) async throws -> DeckFrame {
        let gen = try startLoad(deck: deck, path: path, bpm: bpm, lufs: lufs, truePeakDb: truePeakDb, hasGrid: hasGrid)
        return try await waitForLoad(deck: deck, gen: gen, path: path, timeout: timeout)
    }

    /// [sync] The track's static and dynamic grids for load `gen` (JSON from the library's
    /// perform_track `grids`; perform/engine/src/grid.rs). Replaces the grid estimated at load.
    public func setGrids(deck: Int, gen: UInt64, json: String) throws {
        let r = pe_set_grids(h, Int32(deck), gen, json)
        if r != PE_OK { throw EngineError.last(r) }
    }

    /// [sync] Beats of the deck's selected grid in [from, to) seconds (waveform beat lines), into
    /// `out` (cleared; capacity kept, so no allocation per frame).
    public func gridBeats(deck: Int, from: Double, to: Double, into out: inout [GridBeat]) {
        out.removeAll(keepingCapacity: true)
        withUnsafeTemporaryAllocation(of: PEBeat.self, capacity: 2048) { buf in
            let n = Int(pe_grid_beats(h, Int32(deck), from, to, buf.baseAddress, buf.count))
            for i in 0..<max(0, n) { out.append(GridBeat(time: buf[i].time, inBar: Int(buf[i].beat_in_bar), unsure: buf[i].unsure)) }
        }
    }

    /// The signal in deck 0..<`into.count`'s channel now, before its fader (peak, 0...1+). No allocation.
    public func deckLevels(into out: inout [Float]) {
        out.withUnsafeMutableBufferPointer { b in _ = b.baseAddress.map { pe_deck_levels(h, $0, b.count) } }
    }

    // MARK: state

    /// Per-frame state (fast path): [zerocopy] copied straight out of the shared region the audio
    /// thread publishes (inlined seqlock read: no call into the engine, no resolve, no allocation,
    /// never waits on the audio thread). Leaf views that draw a few fields: `readShared`.
    @inline(__always)
    public func snapshot() -> EngineFrame {
        var f = PEFrame()
        _ = pe_shared_copy_frame(shared, &f)
        return EngineFrame(raw: f)
    }

    /// [zerocopy] Read fields IN PLACE from the shared region: `body` runs between the seqlock's
    /// begin / validate and is retried if the audio thread published meanwhile, so it must only
    /// read (no side effects) and be short. No copy of the whole frame, no call into the engine.
    @inline(__always)
    public func readShared<T>(_ body: (UnsafePointer<PESharedData>) -> T) -> T {
        let seq = UnsafeRawPointer(shared).assumingMemoryBound(to: UInt64.self)
        let slots = (UnsafeRawPointer(shared) + Engine.sharedDataOffset).assumingMemoryBound(to: PESharedData.self)
        while true {
            let v = pe_seq_begin(seq)
            let r = body(slots + Int(v & 1))   // the latest complete slot: never waits for a write under way
            if pe_seq_valid(seq, v) { return r }
        }
    }
    /// [akdecks] The Controllers change counter (`PESharedData.ctl_gen`), read in place: the Controllers screen
    /// calls the controller API only when it moved.
    public var controllerGen: UInt64 { readShared { $0.pointee.ctl_gen } }
    @usableFromInline static let sharedDataOffset = MemoryLayout<PEShared>.offset(of: \PEShared.d)!
    @usableFromInline static let decksOffset = MemoryLayout<PESharedData>.offset(of: \PESharedData.frame.decks)!
    @usableFromInline static let hostTimeOffset = MemoryLayout<PESharedData>.offset(of: \PESharedData.frame.host_time)!

    /// [zerocopy] What a playhead draws for `deck`, read in place (no frame copy).
    @inline(__always)
    public func playhead(deck: Int) -> (position: Double, rate: Double, playing: Bool, hostTime: Double) {
        let i = max(0, min(EngineFrame.maxDecks - 1, deck))
        return readShared { d in
            let raw = UnsafeRawPointer(d)
            let dk = raw + Engine.decksOffset + i * MemoryLayout<PEDeckFrame>.stride
            return (dk.load(fromByteOffset: MemoryLayout<PEDeckFrame>.offset(of: \PEDeckFrame.position)!, as: Double.self),
                    dk.load(fromByteOffset: MemoryLayout<PEDeckFrame>.offset(of: \PEDeckFrame.heard_rate)!, as: Double.self),
                    dk.load(fromByteOffset: MemoryLayout<PEDeckFrame>.offset(of: \PEDeckFrame.playing)!, as: Bool.self),
                    raw.load(fromByteOffset: Engine.hostTimeOffset, as: Double.self))
        }
    }

    /// [zerocopy] The old per-frame path (a call into the engine that resolves + copies). Kept for
    /// comparison tests; the app reads the shared region.
    public func snapshotViaCall() -> EngineFrame {
        var f = PEFrame()
        _ = pe_frame(h, &f)
        return EngineFrame(raw: f)
    }

    /// Full state (slow path): MIDI log, output device, errors, paths.
    public func state() throws -> EngineState {
        jsonDecodes &+= 1; JSONGate.countUngated(#function)
        let json = stateJSON()
        return try EngineState.decoder.decode(EngineState.self, from: Data(json.utf8))
    }

    /// The raw state JSON (DESIGN.md).
    public func stateJSON() -> String {
        guard let p = pe_state_json(h) else { return "{}" }
        defer { pe_string_free(p) }
        return String(cString: p)
    }

    /// The deck's waveform, or nil if no track is loaded. Zero-copy: the bytes stay in Rust's
    /// buffer until the `Waveform` is released. Refetch when `DeckFrame.loadGen` changes.
    public func waveform(deck: Int) -> Waveform? {
        var bps: UInt32 = 0
        var len = 0
        guard let p = pe_waveform(h, Int32(deck), &bps, &len), len > 0 else { return nil }
        let data = Data(bytesNoCopy: p, count: len, deallocator: .custom { ptr, n in
            pe_bytes_free(ptr.assumingMemoryBound(to: UInt8.self), n)
        })
        return Waveform(binsPerSecond: Int(bps), bytes: data)
    }

    // MARK: MIDI

    /// `midiIn` counts as a connected controller until this says it is gone.
    public func midiExternal(_ on: Bool) { _ = pe_midi_external_connected(h, on) }
    /// The engine owns CoreMIDI and connects to the DJControl by itself; this feeds bytes by hand
    /// (tests, other transports).
    public func midiIn(_ bytes: [UInt8]) {
        bytes.withUnsafeBufferPointer { b in _ = pe_midi_in(h, b.baseAddress, b.count) }
    }

    /// Bytes with the time they happened (`Engine.hostTime()` base, e.g. a CoreMIDI packet's
    /// `timeStamp` through `Engine.hostSeconds(_:)`): the engine applies their commands at the
    /// matching sample, a constant one buffer later, instead of at the next buffer edge.
    public func midiIn(_ bytes: [UInt8], hostTime: Double) {
        bytes.withUnsafeBufferPointer { b in _ = pe_midi_in_at(h, b.baseAddress, b.count, hostTime) }
    }

    /// A mach host-time value (CoreMIDI `MIDITimeStamp`, `mach_absolute_time`) in seconds, the
    /// `Engine.hostTime()` base.
    public static func hostSeconds(_ ticks: UInt64) -> Double {
        var tb = mach_timebase_info_data_t()
        mach_timebase_info(&tb)
        return Double(ticks) * Double(tb.numer) / Double(tb.denom) * 1e-9
    }

    public func midiPorts() -> [String] {
        guard let p = pe_midi_ports_json(h) else { return [] }
        defer { pe_string_free(p) }
        return (try? JSONDecoder().decode([String].self, from: Data(String(cString: p).utf8))) ?? []
    }

    /// Connect to a port (nil = first containing "DJControl"). True if connected now; either way
    /// the engine keeps reconnecting when the port appears.
    @discardableResult
    public func connectMIDI(_ name: String? = nil) -> Bool {
        if let name { return pe_connect_midi(h, name) == PE_OK }
        return pe_connect_midi(h, nil) == PE_OK
    }
}

public enum EngineError: Error, LocalizedError, Equatable {
    case invalid(String)
    case engine(String)
    case loadFailed(String)
    case superseded

    static func last(_ code: Int32) -> EngineError {
        let msg = String(cString: pe_last_error())
        switch code {
        case PE_ERR_ARG: return .invalid(msg)
        default: return .engine(msg.isEmpty ? "engine error \(code)" : msg)
        }
    }

    public var errorDescription: String? {
        switch self {
        case .invalid(let m), .engine(let m), .loadFailed(let m): return m
        case .superseded: return "another track was loaded on this deck first"
        }
    }
}

/// [sync] One beat of a deck's grid: seconds, 1-based place in the bar, low confidence.
public struct GridBeat: Sendable, Equatable {
    public var time: Double
    public var inBar: Int
    public var unsure: Bool
}
