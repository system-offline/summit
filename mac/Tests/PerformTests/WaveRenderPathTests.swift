import Foundation
import PerformEngine
import QuartzCore
import Testing
@testable import Summit

/// [perfwave] The waveform render path: zoom levels precomputed once per load (exact column max in O(1) reads, so no
/// zoom or overview scans its bins per frame), and the per-frame path never touches anything the audio thread or a
/// worker can hold for long: the playhead comes from the lock-free frame (`Engine.snapshot()`, a triple buffer the
/// audio thread publishes) and is interpolated with host timestamps (`PlayheadSmoother`, `DeckFrame.position(at:)`).
@Suite(.serialized) struct WaveRenderPathTests {
    /// Bins of a fake track (3 bands per bin), deterministic.
    static func bins(_ count: Int, seed: UInt64 = 7) -> [UInt8] {
        var x = seed
        return (0..<(count * 3)).map { _ in
            x = x &* 6364136223846793005 &+ 1442695040888963407
            return UInt8(truncatingIfNeeded: x >> 56)
        }
    }

    @Test func zoomLevelsGiveTheExactColumnMax() {
        let count = 5003   // not a power of two: the tail of every level
        let b = Self.bins(count)
        let t = b.withUnsafeBufferPointer { PerformWaveRenderer.maxTable($0) }
        #expect(t.count == count * 3 * (PerformWaveRenderer.maxLevel + 1))
        var rng = SystemRandomNumberGenerator()
        for _ in 0..<4000 {
            let n = Int.random(in: 1...900, using: &rng)
            let b0 = Int.random(in: 0..<(count - 1), using: &rng)
            let b1 = min(count, b0 + n)
            for band in 0..<3 {
                var want: UInt8 = 0
                for i in b0..<b1 { want = max(want, b[i * 3 + band]) }
                #expect(PerformWaveRenderer.columnMax(t, count: count, band: band, b0: b0, b1: b1) == want)
            }
        }
        #expect(PerformWaveRenderer.columnMax(t, count: count, band: 0, b0: 10, b1: 10) == 0)
    }

    /// Built once per load on the render queue: a 10-minute track (90 000 bins at 150 / s).
    @Test func zoomLevelsBuildBudget() {
        let b = Self.bins(90_000)
        var best = Double.infinity
        for _ in 0..<5 {
            let t0 = CACurrentMediaTime()
            let t = b.withUnsafeBufferPointer { PerformWaveRenderer.maxTable($0) }
            best = min(best, CACurrentMediaTime() - t0)
            #expect(t.count == b.count * 7)
        }
        print("[perfwave] zoom levels for a 10 min track: \(String(format: "%.2f", best * 1000)) ms, \(b.count * 7 / 1024) KB")
        #expect(best < 0.05, "maxTable took \(best * 1000) ms (budget 50 ms, debug build)")
    }

    /// Code check: the per-frame entry points of every frame sink (and the waveform's input / signature) read only
    /// the published frame and the model's mirrors; never the engine's slow paths (JSON state, FX / stems state),
    /// never a wait on the main queue or the GPU.
    @Test func renderPathsCallNoSlowOrBlockingEngineAPI() throws {
        let root = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        let files = ["Sources/Summit/Perform/WaveView.swift", "Sources/Summit/Perform/LiveViews.swift",
                     "Sources/Summit/Lighting/LightDeckStrip.swift"]
        let forbidden = [".state()", "stateJSON", "fxState(", "stemsState(", "DispatchQueue.main.sync", "waitUntilCompleted",
                         ".lock()", "pe_", "Thread.sleep", "usleep(", "core.call", "waveform(deck"]
        var bodies = 0
        for f in files {
            let src = try String(contentsOf: root.appendingPathComponent(f), encoding: .utf8)
            for name in ["func render(_ m: PerformModel)", "private func input(_ m: PerformModel)", "private func signature(_ m: PerformModel)"] {
                var rest = src[...]
                while let r = rest.range(of: name) {
                    let body = Self.body(rest[r.upperBound...])
                    bodies += 1
                    for bad in forbidden { #expect(!body.contains(bad), "\(f): \(name) calls \(bad)") }
                    rest = rest[r.upperBound...]
                }
            }
        }
        #expect(bodies >= 5, "found \(bodies) render paths")
    }

    /// The `{ … }` block that follows.
    static func body(_ s: Substring) -> Substring {
        guard let open = s.firstIndex(of: "{") else { return "" }
        var depth = 0, i = open
        while i < s.endIndex {
            if s[i] == "{" { depth += 1 } else if s[i] == "}" { depth -= 1; if depth == 0 { return s[open...i] } }
            i = s.index(after: i)
        }
        return s[open...]
    }

    /// The display's frame read never waits: `snapshot()` while all 8 engine decks play and decode threads keep
    /// loading (they take the engine's `meta` mutex, which the audio thread never touches). Worst call ≪ one frame.
    @Test func frameReadNeverWaitsWhileDecksPlayAndLoad() async throws {
        let e = try Engine(.null)
        let wav = Self.wav()
        let decks = EngineFrame.deckCount
        for d in 0..<decks { try await e.load(deck: d, path: wav) }
        for d in 0..<decks { try e.send(.play(deck: d)); try e.send(.keylock(deck: d, on: true)) }
        let stop = Atomic(false)
        nonisolated(unsafe) let le = e
        let loader = Thread {
            var k = 0
            while !stop.value { _ = try? le.startLoad(deck: k % 2 + decks - 2, path: wav); k += 1; usleep(useconds_t(ProcessInfo.processInfo.environment["PERFWAVE_LOAD_US"].flatMap { Int($0) } ?? 100_000)) }
        }
        loader.start()
        defer { stop.value = true }
        var worst = 0.0, sum = 0.0, over1ms = 0, worstCPU = 0.0
        var smoother = PlayheadSmoother()
        var sink = 0.0
        var n = 0
        let end = CACurrentMediaTime() + 3   // ~30 loads at one per 100 ms (a DJ hammering LOAD)
        while CACurrentMediaTime() < end {
            n += 1
            let t0 = CACurrentMediaTime(), c0 = clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID)
            let f = e.snapshot()
            sink += smoother.position(f.deck(0), at: Engine.hostTime())
            let dt = CACurrentMediaTime() - t0
            let cpu = Double(clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID) - c0) * 1e-9
            worst = max(worst, dt); sum += dt; worstCPU = max(worstCPU, cpu)
            if dt > 1e-3 { over1ms += 1 }
        }
        stop.value = true
        print("[perfwave] snapshot + smoothed playhead, 8 decks playing + loads: avg \(String(format: "%.2f", sum / Double(n) * 1e6)) µs, worst \(String(format: "%.1f", worst * 1e6)) µs, \(over1ms) calls > 1 ms (\(sink > -1))")
        #expect(sum / Double(n) < 50e-6)
        // The engine publishes the snapshot and deck metadata through seqlocks (perfaudio): a frame read takes no lock,
        // so a load (decode, track swap, freeing the old track) can't block it; a seqlock reader that kept retrying
        // would show up as CPU time. Hard gate on the read's own CPU time: load-independent.
        print("[perfwave] worst frame read CPU time \(String(format: "%.1f", worstCPU * 1e6)) µs")
        #expect(worstCPU < 1e-3, "a frame read used \(worstCPU * 1000) ms of CPU (seqlock retries?)")
        // Wall time also counts the OS pausing this thread; on a loaded machine (other builds/tests) that is noise.
        var la = [0.0, 0.0, 0.0]; getloadavg(&la, 3)
        let busy = la[0] > Double(ProcessInfo.processInfo.activeProcessorCount) / 2
        withKnownIssue("wall-clock frame reads on a loaded machine (load \(la[0]))", isIntermittent: true) {
            #expect(over1ms == 0, "\(over1ms) of \(n) frame reads took > 1 ms")
            #expect(worst < 1e-3, "a frame read took \(worst * 1000) ms")
        } when: { busy }
    }

    @Test func practiceModeHidesZoomedWaveformOnlyAndKeepsOverview() throws {
        let r = try #require(PerformWaveRenderer.shared)
        let w = 240, h = 64
        let loudBins = Data(repeating: 220, count: 150 * 20 * 3)
        let wave = Waveform(binsPerSecond: 150, bytes: loudBins)
        var d = PerformDeckUI()
        d.status = .ready
        d.duration = 20.0
        d.bpm = 128.0
        d.cuePoint = 10.0
        d.hotcues[0] = 10.5

        func nonClearCount(_ data: Data, hex: UInt32, skipY: ClosedRange<Int>) -> Int {
            let b0 = UInt8(hex & 0xFF), g0 = UInt8((hex >> 8) & 0xFF), r0 = UInt8((hex >> 16) & 0xFF)
            var count = 0
            data.withUnsafeBytes { raw in
                let p = raw.bindMemory(to: UInt8.self)
                for y in 0..<h where !skipY.contains(y) {
                    for x in 0..<w {
                        let o = (y * w + x) * 4
                        if p[o] != b0 || p[o + 1] != g0 || p[o + 2] != r0 { count += 1 }
                    }
                }
            }
            return count
        }

        // Zoomed lane: normal shows waveform/grid/cues/playhead; Practice Mode hides everything except the center axis.
        var zoomInp = WaveInput(kind: .zoom, deck: 0, d: d, ph: 10.0, zoom: 8.0, beatOffset: 0.0,
                                loop: (8.0, 12.0), gen: 999_001, wave: wave, hover: false, hoverX: nil, scale: 1)
        zoomInp.offscreen = true
        zoomInp.colours = .blended
        let zoomNormal = try #require(PerformWaveView.pixels(r, [WaveLane(input: zoomInp, y: 0, height: Float(h))], width: w, height: h))
        zoomInp.hideWaveform = true
        let zoomHidden = try #require(PerformWaveView.pixels(r, [WaveLane(input: zoomInp, y: 0, height: Float(h))], width: w, height: h))
        #expect(nonClearCount(zoomNormal, hex: PerformColors.lane, skipY: 30...34) > 100, "zoom normal expected waveform/grid pixels")
        #expect(nonClearCount(zoomHidden, hex: PerformColors.lane, skipY: 30...34) == 0, "zoom Practice Mode expected blank lane")

        // Overview lane: stays visible and normal in Practice Mode (hideWaveform is false for .overview).
        var ovInp = WaveInput(kind: .overview, deck: 0, d: d, ph: 10.0, zoom: 8.0, beatOffset: 0.0,
                              loop: nil, gen: 999_001, wave: wave, hover: false, hoverX: nil, scale: 1)
        ovInp.offscreen = true
        ovInp.colours = .blended
        let ovNormal = try #require(PerformWaveView.pixels(r, [WaveLane(input: ovInp, y: 0, height: Float(h))], width: w, height: h))
        #expect(nonClearCount(ovNormal, hex: PerformColors.bg, skipY: (h - 4)...(h - 1)) > 100, "overview stays visible in Practice Mode")
    }

    static func wav() -> String {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("perfwave-\(getpid()).wav")
        if FileManager.default.fileExists(atPath: url.path) { return url.path }
        let sr = 44100, n = sr * 20
        var pcm = Data(capacity: n * 4)
        for i in 0..<n {
            let v = Int16(sin(Double(i) * 2 * .pi * 110 / Double(sr)) * 8000)
            withUnsafeBytes(of: v.littleEndian) { pcm.append(contentsOf: $0); pcm.append(contentsOf: $0) }
        }
        var h = Data()
        func u32(_ x: UInt32) { withUnsafeBytes(of: x.littleEndian) { h.append(contentsOf: $0) } }
        func u16(_ x: UInt16) { withUnsafeBytes(of: x.littleEndian) { h.append(contentsOf: $0) } }
        h.append(contentsOf: Array("RIFF".utf8)); u32(UInt32(36 + pcm.count)); h.append(contentsOf: Array("WAVE".utf8))
        h.append(contentsOf: Array("fmt ".utf8)); u32(16); u16(1); u16(2); u32(UInt32(sr)); u32(UInt32(sr * 4)); u16(4); u16(16)
        h.append(contentsOf: Array("data".utf8)); u32(UInt32(pcm.count))
        try? (h + pcm).write(to: url)
        return url.path
    }
}

private final class Atomic<T>: @unchecked Sendable {
    private let l = NSLock()
    private var v: T
    init(_ v: T) { self.v = v }
    var value: T {
        get { l.lock(); defer { l.unlock() }; return v }
        set { l.lock(); v = newValue; l.unlock() }
    }
}
