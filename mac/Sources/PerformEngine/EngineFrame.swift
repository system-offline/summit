import CPerformEngine
import Foundation

public enum DeckStatus: Int32, Sendable, Codable {
    case empty = 0, loading = 1, ready = 2, error = 3
}

public enum TransportState: UInt8, Sendable {
    case empty = 0
    case loading = 1
    case playing = 2
    case previewing = 3
    case pausedAtCue = 4
    case pausedElsewhere = 5
}

public enum MasterEligibility: Equatable, Sendable {
    case allowed
    case noTrack
    case noBpm
    case anotherDeckPlaying(leader: Int)
}

public enum EngineSurface: String, Sendable {
    case xdjaz

    private struct Profile: Decodable {
        let tempoRangesPct: [Double]
        enum CodingKeys: String, CodingKey {
            case tempoRangesPct = "tempo_ranges_pct"
        }
    }

    public var tempoRangesPct: [Double] {
        guard let p = pe_surface_profile_json(rawValue) else {
            return [6.0, 10.0, 16.0, 100.0]
        }
        defer { pe_string_free(p) }
        guard let data = String(cString: p).data(using: .utf8),
              let profile = try? JSONDecoder().decode(Profile.self, from: data),
              !profile.tempoRangesPct.isEmpty else {
            return [6.0, 10.0, 16.0, 100.0]
        }
        return profile.tempoRangesPct
    }
}

/// The per-display-frame engine state (fast path). A plain value wrapping the C struct: copying
/// and reading it never allocates. Positions are what the audio thread published at `hostTime`;
/// use `DeckFrame.position(at:)` with the display link's `targetTimestamp` for smooth motion.
public struct EngineFrame: Sendable {
    @usableFromInline var raw: PEFrame

    @usableFromInline init(raw: PEFrame) { self.raw = raw }

    /// Decks the engine has (`PE_DECKS`, 8). The app shows 2 or 4 (`PerformModel.maxDecks`).
    public static let deckCount = Int(PE_DECKS)
    /// The most decks the engine can run (headroom over what the app shows; idle decks cost nothing).
    public static let maxDecks = Int(PE_DECKS)

    public var a: DeckFrame { DeckFrame(raw: raw.decks.0, hostTime: raw.host_time) }
    public var b: DeckFrame { DeckFrame(raw: raw.decks.1, hostTime: raw.host_time) }
    /// Deck 0..<maxDecks (out of range: deck 0). No allocation: reads the fixed C array in place.
    public func deck(_ i: Int) -> DeckFrame {
        guard i >= 0 && i < Self.maxDecks else { return a }
        return withUnsafeBytes(of: raw.decks) { buf in
            DeckFrame(raw: buf.load(fromByteOffset: i * MemoryLayout<PEDeckFrame>.stride, as: PEDeckFrame.self), hostTime: raw.host_time)
        }
    }

    public var crossfader: Double { raw.crossfader }
    public var masterVolume: Double { raw.master_volume }
    public var headphoneVolume: Double { raw.headphone_volume }
    public var cueMix: Double { raw.cue_mix }
    public var headphoneMode: HeadphoneMode { raw.headphone_mode == 1 ? .split : .blend }
    public var masterCue: Bool { raw.master_cue }
    /// Peak levels 0...1 (left, right).
    public var masterLevel: (left: Float, right: Float) { (raw.master_level.0, raw.master_level.1) }
    public var cueLevel: (left: Float, right: Float) { (raw.cue_level.0, raw.cue_level.1) }
    /// Master clip flag (peak >= 1.0 or true-peak > 0 dBTP).
    public var masterClip: Bool { raw.master_clip }
    /// Auto-Cue mode: 0 = Off, 1 = FirstAudio, 2 = FirstBeat.
    public var autoCue: UInt8 { raw.auto_cue }
    /// Audio callback CPU / buffer time (smoothed) and the recent worst.
    public var load: Float { raw.load }
    public var loadMax: Float { raw.load_max }
    public var sampleRate: Int { Int(raw.sample_rate) }
    /// Engine clock: seconds of audio rendered.
    public var time: Double { raw.time }
    /// Host time (`CACurrentMediaTime` base) when the audio thread published this state.
    public var hostTime: Double { raw.host_time }
    /// +1 per audio buffer (~5 ms): unchanged = nothing new from the audio thread.
    public var seq: UInt64 { raw.seq }
}

public struct DeckFrame: Sendable {
    @usableFromInline var raw: PEDeckFrame
    /// When the audio thread published this deck state (host time).
    public let hostTime: Double

    @usableFromInline init(raw: PEDeckFrame, hostTime: Double) {
        self.raw = raw
        self.hostTime = hostTime
    }

    public var status: DeckStatus { DeckStatus(rawValue: raw.status) ?? .empty }
    public var isLoaded: Bool { raw.status == PE_STATUS_READY }
    public var isPlaying: Bool { raw.playing }
    public var keylock: Bool { raw.keylock }
    public var synced: Bool { raw.synced }
    public var pfl: Bool { raw.pfl }
    public var scratching: Bool { raw.scratching }
    /// Tempo master, slip mode, quantize, key sync, reverse.
    public var isMaster: Bool { raw.master }
    public var slip: Bool { raw.slip }
    public var quantize: Bool { raw.quantize }
    public var keySync: Bool { raw.key_sync }
    public var reverse: Bool { raw.reverse }
    /// Slip mode's shadow playhead (seconds) while a slip action runs.
    public var slipPosition: Double? { raw.slip_position.isNaN ? nil : raw.slip_position }
    /// Key shift in semitones.
    public var keyShift: Double { raw.key_shift }
    /// [sync] Plays, loops and syncs to its dynamic grid (else the static one).
    public var gridDynamic: Bool { raw.grid & 1 != 0 }
    /// [sync] The track has a dynamic grid to switch to.
    public var hasDynamicGrid: Bool { raw.grid & 2 != 0 }
    /// [sync] The beat at the playhead is in a low-confidence span of the grid.
    public var gridUnsure: Bool { raw.grid & 4 != 0 }
    /// Changes on every load and eject: refetch the waveform / cues when it does.
    public var loadGen: UInt64 { raw.load_gen }
    /// Seconds, as published (see `position(at:)`).
    public var position: Double { raw.position }
    public var duration: Double { raw.duration }
    public var rate: Double { raw.rate }
    /// Fader position −1...1 (can sit outside after sync).
    public var pitch: Double { raw.pitch }
    /// Percent (8, 16, 50).
    public var pitchRange: Double { raw.pitch_range }
    public var bpm: Double? { raw.bpm > 0 ? raw.bpm : nil }
    public var effectiveBPM: Double? { raw.effective_bpm > 0 ? raw.effective_bpm : nil }
    /// Seconds of the first beat of the grid.
    public var beatOffset: Double { raw.beat_offset }
    public var cuePoint: Double { raw.cue_point }
    public var volume: Double { raw.volume }
    public var eqLow: Double { raw.eq.0 }
    public var eqMid: Double { raw.eq.1 }
    public var eqHigh: Double { raw.eq.2 }
    public func eq(_ band: EQBand) -> Double {
        switch band { case .low: raw.eq.0; case .mid: raw.eq.1; case .high: raw.eq.2 }
    }
    public var filter: Double { raw.filter }
    /// Gain on the track in dB (automatic plus trim), and the trim alone.
    public var gainDb: Double { raw.gain_db }
    public var trimDb: Double { raw.trim_db }
    /// The part of the automatic gain that leans on the master limiter, dB (0 for most tracks).
    public var leanDb: Double { raw.lean_db }
    /// Crossfader assignment (A / THRU / B).
    public var xfAssign: CrossfaderSide { CrossfaderSide(rawValue: raw.xf_assign) ?? .a }
    /// Pre-fader, post-Trim/EQ/Filter/ColorFX stereo peak levels [l, r].
    public var level: (left: Float, right: Float) { (raw.level.0, raw.level.1) }
    /// Pre-fader channel clip flag (peak >= 1.0 or true-peak > 0 dBTP).
    public var clip: Bool { raw.clip }
    /// Authoritative deck transport state decoded from `rules_bits` bits 0...2.
    public var transport: TransportState { TransportState(rawValue: raw.rules_bits & 0x07) ?? .empty }
    /// True when the engine reports the deck paused at its cue point.
    public var atCue: Bool { transport == .pausedAtCue }
    /// Authoritative MASTER eligibility decoded from `rules_bits` bits 3...4 and `master_blocker`.
    public var masterEligibility: MasterEligibility {
        switch (raw.rules_bits >> 3) & 0x03 {
        case 0: return .allowed
        case 1: return .noTrack
        case 2: return .noBpm
        case 3:
            let leader = Int(raw.master_blocker)
            return .anotherDeckPlaying(leader: leader >= 0 ? leader : 0)
        default: return .noTrack
        }
    }
    /// How fast `position` moves right now: `rate`, one output latency ago.
    public var heardRate: Double { raw.heard_rate }
    /// Last decode + analysis time in ms.
    public var loadMs: Double? { raw.load_ms.isNaN ? nil : raw.load_ms }
    /// Seconds of audio replaced with silence due to decode damage (0 when clean).
    public var damagedSeconds: Double? { raw.damaged_s > 0 ? Double(raw.damaged_s) : nil }

    /// Hot cue `i` (0...7) in seconds, nil when empty. No allocation.
    public func hotcue(_ i: Int) -> Double? {
        guard (0..<8).contains(i) else { return nil }
        let v = withUnsafeBytes(of: raw.hotcues) { $0.load(fromByteOffset: i * 8, as: Double.self) }
        return v.isNaN ? nil : v
    }
    /// All 8 slots (allocates an array; prefer `hotcue(_:)` in draw loops).
    public var hotcues: [Double?] { (0..<8).map(hotcue) }

    public var loop: (start: Double, end: Double, beats: Double)? {
        raw.loop_active ? (raw.loop_start, raw.loop_end, raw.loop_beats) : nil
    }

    /// Beats asked for when the loop had to be cut short to fit before the end of the track.
    public var loopAsked: Double? { raw.loop_active && raw.loop_asked > 0 ? raw.loop_asked : nil }

    /// Seconds per beat at the track's tempo (nil without BPM).
    public var beatLength: Double? { bpm.map { 60 / $0 } }

    /// Play position extrapolated to host time `t` (pass the display link's `targetTimestamp`):
    /// advances at `rate` while playing (not while scratching), wraps inside an active loop,
    /// clamps to the track. Extrapolation is capped at 100 ms past the last audio update.
    public func position(at t: Double) -> Double {
        var p = raw.position
        guard raw.playing, !raw.scratching, raw.status == PE_STATUS_READY, hostTime > 0 else { return p }
        let dt = min(max(t - hostTime, 0), 0.1)
        p += raw.heard_rate * dt   // (0 for the output's latency after PLAY)
        if raw.loop_active, raw.loop_end > raw.loop_start, p >= raw.loop_end {
            p = raw.loop_start + (p - raw.loop_start).truncatingRemainder(dividingBy: raw.loop_end - raw.loop_start)
        }
        return min(max(p, 0), raw.duration)
    }
}

/// Per-deck playhead for drawing: `DeckFrame.position(at:)` already extrapolates to the display
/// time, but the audio thread's publish times jitter by up to a buffer (~5 ms), so consecutive
/// frames can step unevenly or even slightly backwards. This advances by `rate × frame time` and
/// eases toward the engine's position (15 % per frame), snapping on seeks, loop wraps, loads and
/// scratching. Keep one per deck on the main actor; call once per display frame.
public struct PlayheadSmoother: Sendable {
    private var pos = 0.0
    private var lastT = 0.0
    private var gen: UInt64 = .max
    private var running = false

    public init() {}

    public mutating func position(_ d: DeckFrame, at t: Double) -> Double {
        let target = d.position(at: t)
        defer { lastT = t; gen = d.loadGen }
        guard running, d.isPlaying, !d.scratching, d.loadGen == gen, t > lastT, t - lastT < 0.1 else {
            running = d.isPlaying && !d.scratching
            pos = target
            return pos
        }
        var p = pos + d.heardRate * (t - lastT)
        let err = target - p
        if abs(err) > 0.05 { p = target } else { p += err * 0.15 }
        pos = min(max(p, 0), d.duration)
        return pos
    }
}
