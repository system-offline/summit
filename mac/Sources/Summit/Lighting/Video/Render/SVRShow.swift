import CPerformEngine
import Foundation
import simd

/// Where the film's light comes from: a pure function of track time. No wall clock, no state between calls.
protocol SVRLightSource: AnyObject {
    var venue: VizVenue { get }
    /// Seconds.
    var duration: Double { get }
    var bpm: Double { get }
    var title: String { get }
    /// Fill `frame` (sized for `venue`) with every fixture's output at track time `t`.
    func sample(at t: Double, into frame: VizFrame)
    /// Track-grid beat at `t` (crowd movement).
    func beat(at t: Double) -> Double
    /// 0…1 energy of the music at `t` (crowd excitement), smooth in time.
    func energy(at t: Double) -> Float
}

/// A generated show evaluated offline through the engine's sampler (`pe_light_sample_show`): in memory, nothing sent
/// to any output, files only read.
final class SVRShow: SVRLightSource {
    struct Section: Decodable, Sendable { var kind: String; var label: String; var start_ms: Double; var end_ms: Double; var energy: Float; var why: String }
    struct Info: Decodable, Sendable {
        var track_id: String
        var title: String?
        var bpm: Double
        var beat_offset_ms: Double
        var beats_per_bar: Int
        var duration_ms: Double
        var style: String
        var fixtures: Int
        var cells: Int
        var sections: [Section]
        var venue: VizVenue
    }

    let info: Info
    let venue: VizVenue
    private let h: OpaquePointer
    private var samples: [PELightSample]
    private var cells: [PELightCellF]

    /// `path`: a show JSON file (read only). `venue`: a saved venue name or venue JSON; nil = the show's venue, else MAIN.
    init(path: String, venue: String? = nil) throws {
        guard let p = pe_light_show_sampler_new(path, venue) else {
            throw SVRError.show(String(cString: pe_last_error()))
        }
        h = p
        guard let c = pe_light_show_sampler_info_json(p) else { pe_light_show_sampler_free(p); throw SVRError.show("no info") }
        defer { pe_string_free(c) }
        do {
            info = try JSONDecoder().decode(Info.self, from: Data(String(cString: c).utf8))
        } catch {
            pe_light_show_sampler_free(p)
            throw SVRError.show("info: \(error)")
        }
        self.venue = info.venue
        samples = Array(repeating: PELightSample(), count: max(info.fixtures, 1))
        cells = Array(repeating: PELightCellF(), count: max(info.cells, 1))
    }

    deinit { pe_light_show_sampler_free(h) }

    var duration: Double { info.duration_ms / 1000 }
    var bpm: Double { info.bpm > 0 ? info.bpm : 120 }
    var title: String { info.title ?? info.track_id }

    func sample(at t: Double, into frame: VizFrame) {
        let n = Int(pe_light_sample_show(h, t, &samples, samples.count, &cells, cells.count))
        frame.time = t
        for i in 0..<frame.states.count {
            guard i < n else { frame.states[i] = VizFixtureState(); continue }
            let f = samples[i]
            var s = VizFixtureState()
            s.color = SIMD3(f.r, f.g, f.b)
            s.white = f.w; s.amber = f.a; s.uv = f.uv
            s.intensity = f.intensity
            s.pan = f.pan.isNaN ? 0 : f.pan * 270
            s.tilt = f.tilt.isNaN ? 0 : f.tilt * 135
            frame.states[i] = s
        }
        // Per-cell colours (pixel bars): level relative to the fixture's, as the stage expects.
        if cells.count == frame.cells.count {
            for i in 0..<min(frame.states.count, frame.cellStart.count) {
                let fi = frame.states[i].intensity
                let start = frame.cellStart[i]
                let end = i + 1 < frame.cellStart.count ? frame.cellStart[i + 1] : cells.count
                for k in start..<min(end, cells.count) {
                    let c = cells[k]
                    frame.cells[k] = SIMD4(c.r, c.g, c.b, fi > 0 ? min(1, c.intensity / fi) : 0)
                }
            }
        }
    }

    func beat(at t: Double) -> Double { pe_light_show_sampler_beat(h, t) }

    /// Ask the Director (perform/video/director, through `pe_video_direct`) for this show's EDL as JSON.
    /// `analysis` nil = the track's stored analysis if there is one. Deterministic for a given style and seed.
    static func direct(showPath: String, venue: String? = nil, analysis: String? = nil, style: String = "festival", seed: UInt64 = 1,
                       highlightSeconds: Double? = nil, overlays: Bool = true, aspect: Double = 16.0 / 9.0) throws -> Data {
        var o: [String: Any] = ["style": style, "seed": seed, "overlays": overlays, "aspect": aspect]
        if let h = highlightSeconds { o["cut"] = h }
        let opts = String(data: try JSONSerialization.data(withJSONObject: o), encoding: .utf8)!
        guard let c = pe_video_direct(showPath, venue, analysis, opts) else { throw SVRError.edl(String(cString: pe_last_error())) }
        defer { pe_string_free(c) }
        return Data(String(cString: c).utf8)
    }

    func energy(at t: Double) -> Float {
        // Section energies, cross-faded over 1.5 s around each boundary.
        let ms = t * 1000
        guard !info.sections.isEmpty else { return 0.5 }
        func e(_ s: Section) -> Float {
            let boost: Float = s.kind.lowercased().contains("drop") || s.kind.lowercased().contains("chorus") ? 0.15 : 0
            return min(1, s.energy + boost)
        }
        var acc: Float = 0, wsum: Float = 0
        for s in info.sections {
            let fade = 1500.0
            let a = smooth((ms - (s.start_ms - fade / 2)) / fade), b = 1 - smooth((ms - (s.end_ms - fade / 2)) / fade)
            let w = Float(a * b)
            acc += e(s) * w; wsum += w
        }
        return wsum > 1e-4 ? acc / wsum : e(ms < info.sections[0].start_ms ? info.sections[0] : info.sections[info.sections.count - 1]) * 0.6
    }

    private func smooth(_ x: Double) -> Double { let c = min(max(x, 0), 1); return c * c * (3 - 2 * c) }
}

/// The visualizer's demo looks as a film source (tests and stills without a show file). Deterministic.
final class SVRDemoShow: SVRLightSource {
    let venue: VizVenue
    let duration: Double
    let bpm: Double
    let title = "Demo"
    private let src: VizDemoSource

    init(venue: VizVenue = .builtinMain, look: VizDemoSource.Look? = nil, duration: Double = 60, bpm: Double = 126) {
        self.venue = venue
        self.duration = duration
        self.bpm = bpm
        src = VizDemoSource(venue: venue, bpm: bpm, look: look)
    }

    func sample(at t: Double, into frame: VizFrame) {
        src.frozenTime = max(t, 0)
        src.fill(frame, at: t)
        // The demo marks strobes with a rate; bake them like the engine does.
        for i in frame.states.indices where frame.states[i].strobe > 0 {
            frame.states[i].intensity *= VizRenderer.strobeGate(frame.states[i], t)
            frame.states[i].strobe = 0
        }
    }

    func beat(at t: Double) -> Double { t * bpm / 60 }
    func energy(at t: Double) -> Float { 0.55 + 0.35 * Float(sin(t * 0.21)) }
}

/// Strobe safety. Scans the show once (240 samples per second of the range to render), finds where a fixture, or
/// the rig as a whole, flashes faster than the cap, and there replaces the flashing with the same envelope gated at
/// the cap rate. Everything is a table lookup by track time afterwards, so frames stay order-independent.
///
/// Photosensitive-safe mode: the cap is 2.5 flashes per second and the gate is a raised cosine of half depth instead
/// of a hard on/off, which keeps the output within the "three flashes per second" guideline (WCAG 2.3.1).
final class SVRStrobeGuard {
    static let rate = 240.0
    let capHz: Double
    let safe: Bool
    let t0: Double
    private let n: Int
    private let fixtures: Int
    /// Per fixture × sample: how much of the output is replaced (0…1) and the envelope to gate.
    private var weight: [Float]
    private var envelope: [Float]
    private var depth: [Float]
    /// Flash rate found per sample, per fixture (reporting).
    private(set) var peakRateHz: Double = 0
    private(set) var limitedSeconds: Double = 0

    init(source: SVRLightSource, range: ClosedRange<Double>, capHz: Double, safe: Bool) {
        self.capHz = max(capHz, 0.5)
        self.safe = safe
        t0 = range.lowerBound - 1
        let count = Int(((range.upperBound + 1) - t0) * Self.rate) + 1
        n = count
        let venue = source.venue
        let nf = venue.fixtures.count
        fixtures = nf
        let frame = VizFrame(venue: venue)
        // rows: fixtures, then one row for the whole rig
        var level = [Float](repeating: 0, count: (nf + 1) * count)
        for k in 0..<count {
            source.sample(at: t0 + Double(k) / Self.rate, into: frame)
            var total: Float = 0
            for f in 0..<nf {
                let s = frame.states[f]
                let l = s.intensity * min(1, simd_reduce_max(VizRenderer.displayColor(s)))
                level[f * count + k] = l
                total += l
            }
            level[nf * count + k] = total
        }
        weight = [Float](repeating: 0, count: nf * count)
        envelope = [Float](repeating: 0, count: nf * count)
        depth = [Float](repeating: 1, count: nf * count)
        let half = Int(Self.rate / 2)                 // ±0.5 s window for the flash count
        let envHalf = max(2, Int(Self.rate * 0.5 / self.capHz))
        var rigWeight = [Float](repeating: 0, count: count)
        var limited = 0
        var peak = 0.0
        var edges = [Int32](repeating: 0, count: count + 1)
        var lmax = [Float](repeating: 0, count: count)
        for row in stride(from: nf, through: 0, by: -1) {     // rig first, then fixtures
            let base = row * count
            Self.slidingMax(level, base, count, Int(Self.rate / 4), &lmax)
            // A flash = a pair of opposing changes of at least 15 % of the local peak (so a shimmer between 60 % and
            // 100 % counts, not only full on/off). Count the upward turns.
            edges[0] = 0
            var ext = level[base], dir = 0
            for k in 0..<count {
                let m = lmax[k], v = level[base + k]
                var rise: Int32 = 0
                if m > (row == nf ? 0.15 : 0.04) {
                    let d = 0.15 * m
                    if dir >= 0 {
                        if v > ext { ext = v } else if ext - v >= d { dir = -1; ext = v }
                    }
                    if dir <= 0 {
                        if v < ext { ext = v } else if v - ext >= d { dir = 1; ext = v; rise = 1 }
                    }
                } else { ext = v; dir = 0 }
                edges[k + 1] = edges[k] + rise
            }
            var w = [Float](repeating: 0, count: count)
            for k in 0..<count {
                let lo = max(0, k - half), hi = min(count, k + half)
                let hz = Double(edges[hi] - edges[lo]) * Self.rate / Double(hi - lo)
                if hz > peak { peak = hz }
                let x = Float((hz - self.capHz) / (self.capHz * 0.2))
                let c = min(max(x, 0), 1)
                w[k] = c * c * (3 - 2 * c)
            }
            // widen and soften so the hand-over is not itself a flash
            var wide = [Float](repeating: 0, count: count)
            Self.slidingMax(w, 0, count, Int(Self.rate * 0.12), &wide)
            Self.boxBlur(&wide, Int(Self.rate * 0.08))
            if row == nf { rigWeight = wide; continue }
            var env = [Float](repeating: 0, count: count)
            Self.slidingMax(level, base, count, envHalf, &env)
            Self.boxBlur(&env, max(1, envHalf / 2))
            // how deep the show's own flashing is here: the re-timed flash is no deeper
            var neg = [Float](repeating: 0, count: count), nmax = [Float](repeating: 0, count: count)
            for k in 0..<count { neg[k] = -level[base + k] }
            Self.slidingMax(neg, 0, count, envHalf, &nmax)
            Self.boxBlur(&nmax, max(1, envHalf / 2))
            for k in 0..<count {
                let ww = max(wide[k], rigWeight[k])
                weight[base + k] = ww
                // envelope as an intensity: undo the colour factor
                envelope[base + k] = env[k]
                depth[base + k] = env[k] > 1e-4 ? min(max((env[k] + nmax[k]) / env[k], 0), 1) : 1
                if ww > 0.5 { limited += 1 }
            }
        }
        peakRateHz = peak
        limitedSeconds = nf > 0 ? Double(limited) / Double(nf) / Self.rate : 0
    }

    private static func slidingMax(_ a: [Float], _ base: Int, _ n: Int, _ half: Int, _ out: inout [Float]) {
        // monotonic deque
        var dq = [Int](); dq.reserveCapacity(2 * half + 2)
        var head = 0
        var r = 0
        for k in 0..<n {
            let hi = min(n - 1, k + half)
            while r <= hi {
                while dq.count > head, a[base + dq[dq.count - 1]] <= a[base + r] { dq.removeLast() }
                dq.append(r); r += 1
            }
            while dq[head] < k - half { head += 1 }
            out[k] = a[base + dq[head]]
            if head > 4096 { dq.removeFirst(head); head = 0 }
        }
    }

    private static func boxBlur(_ a: inout [Float], _ half: Int) {
        guard half > 0, a.count > 1 else { return }
        var pre = [Double](repeating: 0, count: a.count + 1)
        for k in 0..<a.count { pre[k + 1] = pre[k] + Double(a[k]) }
        for k in 0..<a.count {
            let lo = max(0, k - half), hi = min(a.count, k + half + 1)
            a[k] = Float((pre[hi] - pre[lo]) / Double(hi - lo))
        }
    }

    /// The gate at the cap rate, 0…1, common to every fixture so re-timed strobes stay in unison.
    /// `t` = program time (what the viewer's eye integrates).
    func gate(at t: Double) -> Float {
        let ph = (t * capHz).truncatingRemainder(dividingBy: 1)
        if safe { return 0.5 + 0.5 * Float(cos(2 * Double.pi * ph)) }
        return ph < 0.3 ? 1 : 0
    }

    /// Rewrite `frame` (sampled at show time `t`, shown at `programTime`) where the show flashes faster than the cap.
    /// `speed` = show seconds per film second: in a hyperlapse every chase would become a strobe, so there the
    /// fixtures hold their envelope instead (a time-lapse glow); in slow motion flashes only get slower.
    func apply(to frame: VizFrame, at t: Double, programTime: Double, speed: Double = 1) {
        let x = (t - t0) * Self.rate
        guard x >= 0, n > 1 else { return }
        let k = min(Int(x), n - 2)
        let f = Float(min(x - Double(k), 1))
        let g = gate(at: programTime)
        let hx = Float(min(max((speed - 1.25) / 0.75, 0), 1))
        let hyper = hx * hx * (3 - 2 * hx)
        for i in 0..<min(fixtures, frame.states.count) {
            let b = i * n + k
            let w = weight[b] + (weight[b + 1] - weight[b]) * f
            guard w > 0.001 || hyper > 0.001 else { continue }
            let env = envelope[b] + (envelope[b + 1] - envelope[b]) * f
            var s = frame.states[i]
            let cmax = min(1, simd_reduce_max(VizRenderer.displayColor(s)))
            // `env` is a level (intensity × colour peak); turn it back into an intensity for this colour.
            let dp = min(depth[b], 1) * (safe ? 0.5 : 1)
            let target = (cmax > 0.02 ? min(1, env / cmax) : 0) * (1 - dp * (1 - g))
            s.intensity += (target - s.intensity) * w
            if hyper > 0 { s.intensity += ((cmax > 0.02 ? min(1, env / cmax) : 0) * 0.85 - s.intensity) * hyper }
            frame.states[i] = s
        }
    }
}
