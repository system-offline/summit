import Foundation
import Testing
@testable import SummitKit

/// [crashaudit] Numbers from outside (JSON, the engine, the grid editor) that used to reach `Int(_:)` unchecked.
@MainActor @Suite struct TrapFreeDataTests {
    /// A u64 hash / id serialised as a JSON number (≥ 2^63) trapped `JSONValue.int`.
    @Test func hugeJSONNumberIsNotAnInt() throws {
        let v = try JSONDecoder().decode(JSONValue.self, from: Data("18446744073709551615".utf8))
        #expect(v.int != nil)                              // clamped, no trap
        #expect(JSONValue.number(.infinity).int == nil)
        #expect(JSONValue.number(42).int == 42)
    }

    /// A degenerate grid edit patched an infinite BPM into the library row: `Int(inf.rounded())` trapped.
    @Test func infiniteBPMPatchDoesNotTrap() {
        let s = LibraryStore(api: APIClient())
        s.apply(LibraryPayload(tracks: [Track(id: "t0", artist: "A", title: "T", album: "", bpm: 120, added: 0, index: 0)]))
        #expect(s.patchTrack(id: "t0", bpm: .infinity, key: "1A"))
        #expect(s.tracks[0].bpm == nil)
        s.patchTrack(id: "t0", bpm: .nan, key: "1A")
        #expect(s.tracks[0].bpm == nil)
    }
}
