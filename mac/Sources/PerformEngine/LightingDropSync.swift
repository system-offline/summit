import CPerformEngine
import Foundation

// [dropsync] The show ↔ audio link (perform/DROPSYNC.md, perform/ffi/src/lighting_dropsync.rs).

extension Lighting {
    public struct GridFollow: Decodable, Sendable, Equatable {
        public var following: Bool
        public var beats: Int
        /// How far the grid moves the show at most, ms (0 = the show already sits on it).
        public var shift_ms: Double
        public var track_id: String?
    }

    /// The show on `deck` (0/1) follows the deck's grid as the engine has it now, or (`on: false`) its own
    /// clock. Section starts stay on their audio time; the beats in between ride the grid's.
    @discardableResult
    public func followGrid(deck: Int, on: Bool) -> GridFollow? {
        guard let p = pe_light_follow_grid(engine.h, Int32(deck), on) else { return nil }
        defer { pe_string_free(p) }
        return try? JSONDecoder().decode(GridFollow.self, from: Data(String(cString: p).utf8))
    }
}
