import CPerformEngine
import Foundation
import Metal
import QuartzCore
import Testing
@testable import PerformEngine
@testable import Summit

/// [zerocopy] The engine's shared frame region (`pe_shared`): the audio thread publishes the per-frame state and the
/// FX state there; Swift reads fields in place with the header's seqlock helpers (no call, no JSON).
@Suite(.serialized) struct SharedRegionTests {
    private static func playing(_ decks: Int) async throws -> Engine {
        let e = try Engine(.null)
        try e.send(.masterVolume(0))
        let wav = WaveRenderPathTests.wav()
        for d in 0..<decks { try await e.load(deck: d, path: wav) }
        for d in 0..<decks { try e.send(.play(deck: d)); try e.send(.keylock(deck: d, on: true)) }
        try await Task.sleep(for: .milliseconds(50))
        return e
    }

    @Test func layoutMatchesRust() {
        #expect(MemoryLayout<PEFxUnit>.size == 56)
        #expect(MemoryLayout<PEFxFrame>.size == 360)
        #expect(MemoryLayout<PEFrame>.size == 2528)
        #expect(MemoryLayout<PEShared>.offset(of: \PEShared.d) == 8)
        #expect(MemoryLayout<PEShared>.size == 8 + 2 * (2528 + 360 + 8))
        #expect(MemoryLayout<PESharedData>.offset(of: \PESharedData.ctl_gen) == 2528 + 360)   // [akdecks] Controllers change counter
        #expect(pe_abi_version() == 11)
        // the lighting region (Rust `PELightShared` inside a repr(C) SeqLock)
        #expect(MemoryLayout<PELightShared>.offset(of: \PELightShared.d) == 8)
        #expect(MemoryLayout<PELightSharedData>.offset(of: \PELightSharedData.fixtures) == 472)
        #expect(MemoryLayout<PELightSharedData>.size == 472 + 512 * 24)
    }

    /// The writer stopped in the middle of a publish (half of the spare slot written): the header's readers and the
    /// lighting read return the last complete values at once. A read that waited for the writer would never return here.
    @Test func aStoppedWriterNeverHoldsAReader() {
        let p = UnsafeMutablePointer<PEShared>.allocate(capacity: 1)
        let l = UnsafeMutablePointer<PELightShared>.allocate(capacity: 1)
        defer { p.deallocate(); l.deallocate() }
        memset(p, 0, MemoryLayout<PEShared>.size); memset(l, 0, MemoryLayout<PELightShared>.size)
        for v in [UInt64(6), 7] {
            p.pointee.seq = v; l.pointee.seq = v
            let good = Int(v & 1), spare = 1 - good
            withUnsafeMutableBytes(of: &p.pointee.d) { b in
                let d = b.bindMemory(to: PESharedData.self)
                d[good].frame.seq = 42; d[good].fx.colour_kind = 3
                d[spare].frame.seq = 43; d[spare].fx.colour_kind = 0
            }
            withUnsafeMutableBytes(of: &l.pointee.d) { b in
                let d = b.bindMemory(to: PELightSharedData.self)
                d[good].frame.frames = 42; d[good].fixture_count = 15
                d[spare].frame.frames = 43; d[spare].fixture_count = 0
            }
            var f = PEFrame(), fx = PEFxFrame()
            #expect(pe_shared_copy_frame(p, &f) == v && f.seq == 42)
            #expect(pe_shared_copy_fx(p, &fx) == v && fx.colour_kind == 3)
            let r = Lighting.read(l) { ($0.pointee.frame.frames, $0.pointee.fixture_count) }
            #expect(r.0 == 42 && r.1 == 15)
        }
    }

    /// The region equals what the old call returns, and FX state equals the JSON path's.
    @Test func regionMatchesTheCallPaths() async throws {
        let e = try await Self.playing(2)
        try e.send(.volume(deck: 1, value: 0.3))
        try e.send(.pitch(deck: 0, value: 0.2))
        try await Task.sleep(for: .milliseconds(40))
        let a = e.snapshot(), b = e.snapshotViaCall()
        #expect(a.b.volume == 0.3 && b.b.volume == 0.3)
        #expect(a.a.pitch == b.a.pitch && a.a.status == .ready && a.a.loadGen == b.a.loadGen)
        let p = e.playhead(deck: 0)
        #expect(p.playing && p.position > 0 && p.rate > 1)
        let fx = e.fxState(), fj = e.fxStateJSON()
        #expect(fx == fj, "region \(fx) vs JSON \(fj)")
    }

    /// Per-frame UI read < 5 µs: the in-place read of every deck's playhead and the full `snapshot()` copy, while
    /// 4 decks play with key lock. Prints the old call path for comparison.
    @Test func perFrameReadUnder5us() async throws {
        let e = try await Self.playing(4)
        let n = 50_000
        var sink = 0.0
        func time(_ body: () -> Void) -> Double {
            let t0 = CACurrentMediaTime()
            for _ in 0..<n { body() }
            return (CACurrentMediaTime() - t0) / Double(n)
        }
        let inPlace = time { for d in 0..<EngineFrame.maxDecks { let p = e.playhead(deck: d); sink += p.position * p.rate } }
        let copy = time { sink += e.snapshot().deck(3).position }
        let call = time { sink += e.snapshotViaCall().deck(3).position }
        let fx = time { sink += e.fxState().units[0].depth }
        print(String(format: "[zerocopy] per frame: in-place 8 playheads %.2f µs, snapshot() from region %.2f µs, old pe_frame call %.2f µs, fxState() %.2f µs (%d)",
                     inPlace * 1e6, copy * 1e6, call * 1e6, fx * 1e6, sink > -1 ? 1 : 0))
        #expect(inPlace < 5e-6)
        #expect(copy < 5e-6)
    }

    /// Torn-read stress from Swift: 8 decks play while pitch moves on every deck and a loader keeps loading; every
    /// in-place read sees one publish (effective BPM = BPM × rate on every deck, the audio seq never goes back).
    @Test func inPlaceReadsNeverTornWhilePitchMoves() async throws {
        let e = try await Self.playing(EngineFrame.maxDecks)
        nonisolated(unsafe) let le = e
        let stop = UnsafeMutablePointer<Bool>.allocate(capacity: 1); stop.pointee = false
        defer { stop.deallocate() }
        let mover = Thread {
            var k = 0.0
            while !stop.pointee {
                for d in 0..<EngineFrame.maxDecks { try? le.send(.pitch(deck: d, value: sin(k + Double(d)))) }
                k += 0.01; usleep(200)
            }
        }
        mover.start()
        var reads = 0, lastSeq: UInt64 = 0
        let end = CACurrentMediaTime() + 2
        while CACurrentMediaTime() < end {
            let (seq, ok) = e.readShared { d -> (UInt64, Bool) in
                var ok = true
                withUnsafeBytes(of: d.pointee.frame.decks) { buf in
                    for i in 0..<EngineFrame.maxDecks {
                        let dk = buf.load(fromByteOffset: i * MemoryLayout<PEDeckFrame>.stride, as: PEDeckFrame.self)
                        if dk.bpm > 0 && dk.effective_bpm != dk.bpm * dk.rate { ok = false }
                    }
                }
                return (d.pointee.frame.seq, ok)
            }
            #expect(ok, "torn read at seq \(seq)")
            #expect(seq >= lastSeq)
            lastSeq = seq; reads += 1
        }
        stop.pointee = true
        print("[zerocopy] Swift torn-read stress: \(reads) in-place reads over 2 s, 8 decks, pitch moving")
        #expect(reads > 10_000)
    }

    /// No periodic engine path decodes JSON: 5 s of 4 decks playing with the frame loop (120 Hz snapshot +
    /// playheads), the FX strip's 10 Hz poll and the controller-event poll (every 3rd frame).
    @Test func noJSONOnThePeriodicPaths() async throws {
        let e = try await Self.playing(4)
        let before = e.jsonDecodes
        let end = CACurrentMediaTime() + 5
        var frame = 0, sink = 0.0
        while CACurrentMediaTime() < end {
            frame += 1
            sink += e.snapshot().deck(0).position
            for d in 0..<4 { sink += e.playhead(deck: d).position }
            if frame % 3 == 0 { sink += Double(e.takeControllerEvents().count) }
            if frame % 12 == 0 { sink += e.fxState().units[1].depth }
            try await Task.sleep(for: .milliseconds(8))
        }
        let decodes = e.jsonDecodes - before
        print("[zerocopy] \(frame) frames over 5 s: \(decodes) JSON decodes (\(sink > -1))")
        #expect(decodes == 0)
    }

    /// [zerocopy] The zoom-level table goes to Metal without an upload copy: built in page-aligned memory wrapped by
    /// `makeBuffer(bytesNoCopy:)`, same bytes as the array path. Prints the time and transient memory saved per track.
    @Test func waveTableBytesNoCopy() throws {
        guard let dev = MTLCreateSystemDefaultDevice() else { return }
        let bins = (0..<(6 * 60 * 150 * 3)).map { UInt8(truncatingIfNeeded: $0 &* 2654435761 >> 7) }   // a 6-minute track
        let ref = bins.withUnsafeBufferPointer { PerformWaveRenderer.maxTable($0) }
        let b = try #require(bins.withUnsafeBufferPointer { PerformWaveRenderer.tableBuffer(dev, $0) })
        #expect(Int(bitPattern: b.contents()) % Int(getpagesize()) == 0)
        #expect(memcmp(b.contents(), ref, ref.count) == 0)
        func best(_ body: () -> Void) -> Double {
            (0..<5).map { _ in let t = CACurrentMediaTime(); body(); return CACurrentMediaTime() - t }.min()!
        }
        let old = best { _ = bins.withUnsafeBufferPointer { p -> MTLBuffer? in
            let t = PerformWaveRenderer.maxTable(p)
            return t.withUnsafeBytes { dev.makeBuffer(bytes: $0.baseAddress!, length: $0.count, options: .storageModeShared) } } }
        let new = best { _ = bins.withUnsafeBufferPointer { PerformWaveRenderer.tableBuffer(dev, $0) } }
        print(String(format: "[zerocopy] wave table, 6 min track (%d KB): array + makeBuffer(bytes:) %.2f ms, bytesNoCopy %.2f ms; transient copy avoided %d KB",
                     ref.count / 1024, old * 1e3, new * 1e3, ref.count / 1024))
    }
}
