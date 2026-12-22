import Foundation
import PerformEngine
import Testing
@testable import Summit

@MainActor
@Test func breakdownReadoutSaysWhatChangesAndWhatComes() throws {
    let d = JSONDecoder()
    d.keyDecodingStrategy = .convertFromSnakeCase
    let r = try d.decode(BDResult.self, from: Data(#"""
    {"status":"done","breakdown":{"version":1,"bpm":120,
     "bars":[{"t":0,"energy":0.2,"low":0.1,"bright":0.1,"density":0.2,"kicks":0,"tension":0.5,"to_peak":2},
             {"t":2,"energy":0.2,"low":0.1,"bright":0.1,"density":0.2,"kicks":0,"tension":0.8,"to_peak":1},
             {"t":4,"energy":0.9,"low":0.9,"bright":0.1,"density":0.2,"kicks":4,"tension":0,"to_peak":0},
             {"t":6,"energy":0.9,"low":0.9,"bright":0.1,"density":0.2,"kicks":4,"tension":0}],
     "moments":[{"kind":"low_in","t":4,"end":4,"bar":2,"size":0.8,"on_section":true},{"kind":"fill","t":2,"end":4,"bar":2,"size":0.5,"on_section":true}]}}
    """#.utf8))
    #expect(BDS.readout(r.breakdown, at: 0.5, within: 0.1) == "bar 1 · 2 bars to the next drop or chorus")
    #expect(BDS.readout(r.breakdown, at: 2.5, within: 0.1) == "bar 2 · 1 bar to the next drop or chorus")
    #expect(BDS.readout(r.breakdown, at: 3.95, within: 0.1) == "bar 3 · low end in · fill")
    #expect(BDS.readout(r.breakdown, at: 7, within: 0.1) == "bar 4")
    #expect(BDS.readout(nil, at: 1, within: 0.1) == nil)
}
