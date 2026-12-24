import CPerformEngine
import Foundation

// [sampler] Four banks of 16 slots (perform/engine/src/sampler.rs). Playing goes through JSON commands (`sampler_pad`,
// `sampler_stop`, `sampler_mode`, `sampler_level`, `sampler_volume`, `sampler_cue`, `sampler_bank`).

/// What the engine knows about a slot's sound.
public struct SamplerSound: Decodable, Equatable, Sendable {
    public enum Status: String, Decodable, Sendable { case empty, loading, ready, error }
    public var status: Status = .empty
    public var path: String?
    public var error: String?
    public var seconds: Double?
    public var beats: Double?
    public init() {}
}

/// The sampler now (a bit per slot).
public struct SamplerNow: Equatable, Sendable {
    public var gen: UInt64 = 0
    public var playing: UInt64 = 0
    public var waiting: UInt64 = 0
    public var volume = 0.8
    public var bank = 0
    public var cue = false
    public init() {}
}

extension Engine {
    public static let samplerBanks = 4, samplerSlots = 64

    /// The state for this frame; `progress` (0..1 of each sound) for `slots` is handed to `each`.
    public func samplerNow(_ slots: Range<Int> = 0..<0, each: (Int, Float) -> Void = { _, _ in }) -> SamplerNow {
        var c = PESampler()
        guard pe_sampler_now(h, &c) == PE_OK else { return SamplerNow() }
        if !slots.isEmpty {
            withUnsafeBytes(of: &c.progress) { p in
                let f = p.bindMemory(to: Float.self)
                for i in slots where f.indices.contains(i) { each(i, f[i]) }
            }
        }
        var n = SamplerNow()
        n.gen = c.gen; n.playing = c.playing; n.waiting = c.waiting
        n.volume = c.volume; n.bank = Int(c.bank); n.cue = c.cue
        return n
    }

    /// Fill a slot from a file (opened read-only, decoded on a thread of its own). `beats` nil = worked out.
    public func samplerLoad(_ slot: Int, path: String, bpm: Double?, beats: Double?, mode: Int, level: Double) throws {
        let r = pe_sampler_load(h, Int32(slot), path, bpm ?? .nan, beats ?? .nan, Int32(mode), level)
        if r != PE_OK { throw EngineError.last(r) }
    }

    public func samplerClear(_ slot: Int) { _ = pe_sampler_clear(h, Int32(slot)) }

    /// Cut the running loop of `deck` into a new WAV at `path` (refused when that file exists). Writes a file: not on main.
    public func samplerCapture(deck: Int, path: String) throws -> (beats: Double, seconds: Double) {
        var b = 0.0, s = 0.0
        let r = pe_sampler_capture(h, Int32(deck), path, &b, &s)
        if r != PE_OK { throw EngineError.last(r) }
        return (b, s)
    }

    /// Every slot's sound (JSON: only when `samplerNow().gen` moved).
    public func samplerSounds() -> [SamplerSound] {
        guard let c = pe_sampler_json(h) else { return [] }
        defer { pe_string_free(c) }
        return (try? JSONDecoder().decode([SamplerSound].self, from: Data(String(cString: c).utf8))) ?? []
    }
}
