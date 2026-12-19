import Foundation
import QuartzCore
import simd

/// Animates a venue by itself at a fixed tempo: a rotating set of club looks (colour chase, drop pulse, breakdown
/// wash, strobe hit, pixel rainbow). Used until the Lighting Engine's frame is wired, for demos and screenshots.
/// `look` pins one look (snapshots); nil cycles every 8 bars.
final class VizDemoSource: LightingFrameSource, @unchecked Sendable {
    enum Look: String, CaseIterable, Sendable { case chase, pulse, wash, strobe, rainbow, movers }

    let venue: VizVenue
    let venueRevision = 1
    let bpm: Double
    private let lock = NSLock()
    private var _look: Look?
    private let t0: CFTimeInterval
    /// When set, `fill` ignores the display time and renders this song time (seconds) — deterministic screenshots.
    var frozenTime: Double?

    var look: Look? {
        get { lock.lock(); defer { lock.unlock() }; return _look }
        set { lock.lock(); _look = newValue; lock.unlock() }
    }

    init(venue: VizVenue = .main, bpm: Double = 126, look: Look? = nil) {
        self.venue = venue
        self.bpm = bpm
        self._look = look
        t0 = CACurrentMediaTime()
        let w = venue.indices(of: "wedges"), b = venue.indices(of: "bars")
        wedges = w
        bars = b
        others = venue.fixtures.indices.filter { !w.contains($0) && !b.contains($0) }
    }

    private let wedges: [Int], bars: [Int], others: [Int]

    // Club palette (linear-ish 0…1 DMX values).
    private static let magenta = SIMD3<Float>(1, 0, 0.55)
    private static let cyan = SIMD3<Float>(0, 0.75, 1)
    private static let blue = SIMD3<Float>(0.05, 0.12, 1)
    private static let red = SIMD3<Float>(1, 0.02, 0)
    private static let amber = SIMD3<Float>(1, 0.45, 0)
    private static let violet = SIMD3<Float>(0.45, 0, 1)
    private static let chasePalette = [magenta, cyan, amber, blue]

    func fill(_ frame: VizFrame, at t: CFTimeInterval) {
        let song = max(0, frozenTime ?? (t - t0))   // a snapshot time before t0 must not index a look at -1
        frame.time = frozenTime ?? t
        let raw = song * bpm / 60
        let beat = raw.isFinite ? min(max(raw, 0), 1e12) : 0   // [crashproof] NaN / inf / negative time or BPM must not reach Int() or index a look at -1
        let look = self.look ?? Look.allCases.filter { $0 != .movers }[Int(beat / 32) % 5]
        frame.reset()
        switch look {
        case .chase: chase(frame, beat)
        case .pulse: pulse(frame, beat)
        case .wash: wash(frame, beat)
        case .strobe: strobe(frame, beat)
        case .rainbow: rainbow(frame, beat)
        case .movers: chase(frame, beat)
        }
        movers(frame, beat, sweep: look == .movers || look == .pulse)
    }

    private func set(_ f: VizFrame, _ i: Int, _ c: SIMD3<Float>, _ k: Float, w: Float = 0, uv: Float = 0, strobe: Float = 0) {
        f.states[i].color = c
        f.states[i].intensity = k
        f.states[i].white = w
        f.states[i].uv = uv
        f.states[i].strobe = strobe
    }

    /// Wedges step through the palette one beat at a time, each wedge one step ahead of its left neighbour; bars run
    /// a single bright cell left → right on the off-beat colour.
    private func chase(_ f: VizFrame, _ beat: Double) {
        let p = Self.chasePalette
        let step = Int(floor(beat))
        let frac = Float(beat - floor(beat))
        for (j, i) in wedges.enumerated() {
            let c = p[((step + j) % p.count + p.count) % p.count]
            set(f, i, c, 0.55 + 0.45 * exp(-frac * 3))
        }
        let n = max(bars.count, 1)
        let head = Double(n) * (beat / 2).truncatingRemainder(dividingBy: 1)
        for (j, i) in bars.enumerated() {
            let d = Float(abs(Double(j) + 0.5 - head))
            let k = max(0, 1 - d * 0.9)
            set(f, i, p[(step / 2 + 1) % p.count], 0.1 + 0.9 * k)
        }
        for i in others { set(f, i, p[step % p.count], 0.9) }
    }

    /// Drop: everything red/magenta, hitting on every beat and decaying; bars flash white on the 2 and 4.
    private func pulse(_ f: VizFrame, _ beat: Double) {
        let frac = Float(beat - floor(beat))
        let hit = exp(-frac * 5)
        let bar = Int(floor(beat)) % 4
        for (j, i) in wedges.enumerated() {
            set(f, i, j % 2 == 0 ? Self.red : Self.magenta, 0.25 + 0.75 * hit)
        }
        for i in bars {
            if bar % 2 == 1 { set(f, i, SIMD3(1, 1, 1), hit, w: hit) } else { set(f, i, Self.red, 0.3 + 0.5 * hit) }
        }
        for i in others { set(f, i, Self.magenta, hit) }
    }

    /// Breakdown: slow deep-blue wash breathing over 8 beats, UV on the bars.
    private func wash(_ f: VizFrame, _ beat: Double) {
        for (j, i) in wedges.enumerated() {
            let ph = beat / 8 * 2 * .pi + Double(j) * 0.45
            let k = Float(0.45 + 0.35 * sin(ph))
            let mix = Float(0.5 + 0.5 * sin(ph * 0.5))
            set(f, i, simd_mix(Self.blue, Self.violet, SIMD3(repeating: mix)), k)
        }
        for i in bars { set(f, i, SIMD3(0.12, 0, 0.5), 0.55, uv: 0.9) }
        for i in others { set(f, i, Self.blue, 0.5) }
    }

    /// Strobe hit: every fixture full white strobing at 12 Hz.
    private func strobe(_ f: VizFrame, _ beat: Double) {
        for i in f.states.indices { set(f, i, SIMD3(1, 1, 1), 1, w: 1, strobe: 12) }
    }

    /// Pixel rainbow: hue rolls across the room over 4 beats.
    private func rainbow(_ f: VizFrame, _ beat: Double) {
        let all = wedges + bars + others
        let n = Double(max(all.count, 1))
        for i in all {
            let x = Double(f.states.indices.contains(i) ? venue.fixtures[i].pos.x : 0)
            let h = (beat / 4 + x / 12).truncatingRemainder(dividingBy: 1)
            set(f, i, Self.hue(h), 0.9)
        }
        for i in bars where venue.fixtures[i].cellCount > 1 {
            let c = venue.fixtures[i].cellCount, s = f.cellStart[i]
            for k in 0..<c {
                let h = (beat / 4 + Double(k) / Double(c) * 0.5 + Double(i) / n).truncatingRemainder(dividingBy: 1)
                f.cells[s + k] = SIMD4(Self.hue(h), 1)
            }
        }
    }

    /// Moving heads (if the venue has any): figure-eight sweep, or slow pan when `sweep` is false.
    private func movers(_ f: VizFrame, _ beat: Double, sweep: Bool) {
        for (j, i) in venue.fixtures.indices.filter({ venue.fixtures[$0].hasPanTilt }).enumerated() {
            let ph = beat / 8 * 2 * .pi + Double(j) * .pi / 3
            f.states[i].pan = Float(sweep ? 60 * sin(ph) : 25 * sin(ph * 0.5))
            f.states[i].tilt = Float(sweep ? 35 + 25 * sin(ph * 2) : 30)
            if f.states[i].intensity == 0 { set(f, i, Self.cyan, 1) }
        }
    }

    static func hue(_ h: Double) -> SIMD3<Float> {
        let x = h * 6
        let r = Float(min(max(abs(x - 3) - 1, 0), 1))
        let g = Float(min(max(2 - abs(x - 2), 0), 1))
        let b = Float(min(max(2 - abs(x - 4), 0), 1))
        return SIMD3(r, g, b)
    }
}
