// [energy] Energy levels of the light show (perform/LIGHTING_ENERGY.md, perform/ffi/src/lighting_energy.rs).
import CPerformEngine
import Foundation

extension Lighting {
    /// The level the lights play at while on. High = the show as generated; Low = the same show turned down
    /// (generated together with it). Off is `disable()`: nothing runs.
    public enum Energy: String, Sendable, CaseIterable { case low, high }

    /// Set the global level: every deck crossfades to that variant of its show over two beats. Accepted while
    /// lighting is off (the next `enable` plays it).
    public func setEnergy(_ level: Energy) throws {
        let r = pe_light_command(engine.h, #"{"type":"energy","level":"\#(level.rawValue)"}"#)
        if r != PE_OK { throw EngineError.last(r) }
    }

    /// What the level is doing: per deck, how far it is into its Low variant (0 = High … 1 = Low) and where that
    /// Low came from ("stored" with the show, "generated" now, "derived" from an edited / imported show, "pending").
    public struct EnergyStatus: Decodable, Sendable {
        public struct Deck: Decodable, Sendable { public var mix: Double; public var source: String }
        public var level: String
        public var decks: [Deck]
    }

    public func energyStatus() -> EnergyStatus? { try? call("energy.status", [:], as: EnergyStatus.self) }

    /// The Low variant of a track's saved show as show JSON (made now when it is not stored): for the show video.
    public func lowShowJSON(trackId: String) -> String? {
        guard let v = try? call("energy.low", ["track_id": .string(trackId)]), case .object(let o) = v, let show = o["show"],
              let d = try? JSONEncoder().encode(show) else { return nil }
        return String(decoding: d, as: UTF8.self)
    }
}
