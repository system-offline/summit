import Foundation
import PerformEngine
import Testing

/// [perf] A MIDI event delivered from Swift with its host time lands on its sample: the deck starts
/// exactly one buffer after the event, whatever the event's age. Without the time (stamped on
/// arrival) the start follows the arrival instead.
@Suite(.serialized) struct ControllerTimingTests {
    /// Seconds between the event and the deck's start, for an event `age` seconds before sending.
    static func startDelay(_ e: Engine, age: Double, timed: Bool) throws -> Double {
        try e.send(.pause(deck: 0))
        try e.send(.seek(deck: 0, seconds: 0))
        usleep(30_000)
        let te = Engine.hostTime() - age
        let play: [UInt8] = [0x91, 0x07, 0x7F, 0x91, 0x07, 0x00] // DJControl MIX: play A
        if timed { e.midiIn(play, hostTime: te) } else { e.midiIn(play) }
        usleep(60_000)
        let f = e.snapshot()
        // Engine (audio) time of the start, minus the event's host time: constant for constant
        // latency (the audio clock and host clock differ by a fixed offset over a test).
        return (f.time - f.deck(0).position) - te
    }

    @Test func swiftTimestampedMidiLandsOnItsSample() async throws {
        let e = try Engine(.null)
        try await e.load(deck: 0, path: WaveRenderPathTests.wav())
        var timed: [Double] = [], edge: [Double] = []
        for i in 0..<12 {
            let age = 0.0002 + 0.0001 * Double(i)   // 0.2 … 1.3 ms: inside one buffer period
            timed.append(try Self.startDelay(e, age: age, timed: true))
            edge.append(try Self.startDelay(e, age: age, timed: false))
        }
        let spread = { (v: [Double]) in (v.max()! - v.min()!) * 1000 }
        print("[perf] timed", timed.map { String(format: "%.3f", ($0 - timed[0]) * 1000) }, "edge", edge.map { String(format: "%.3f", ($0 - edge[0]) * 1000) })
        print("[perf] Swift MIDI with host time: spread \(String(format: "%.3f", spread(timed))) ms; without: spread \(String(format: "%.3f", spread(edge))) ms")
        // With the time passed through, start − event is constant whatever the event's age; stamped
        // on arrival instead, it would follow the age (0.2 … 1.3 ms). The null output's silent clock
        // renders in 2 ms bursts, so allow one or two outliers: ≥ 10 of 12 within 0.05 ms (2.4
        // samples) of the median.
        let med = timed.sorted()[6]
        let near = timed.filter { abs($0 - med) < 0.05e-3 }.count
        #expect(near >= 10, "only \(near) of 12 timed starts within 0.05 ms of the median")
        #expect(spread(edge) > 0.8, "control: arrival-stamped starts should follow the event age")
    }
}
