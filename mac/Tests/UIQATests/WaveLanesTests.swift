import AppKit
import PerformEngine
import QuartzCore
import SummitKit
import SwiftUI
import Testing
@testable import Summit

/// [swcpu] One Metal layer for all zoomed lanes and still overviews: the picture is the same as each lane drawn alone, and a
/// playing frame costs one drawable, one encoder, one commit, whatever the number of decks. Then: state left by earlier
/// suites (a deck still shown as loaded), and LOAD on the controller while another screen is up.
extension UIQA {
@MainActor @Suite(.serialized) struct WaveLanesTests {
    static func rich(_ deck: Int, kind: PerformWaveView.Kind, ph: Double, zoom: Double = 8) -> WaveInput {
        let m = PerformModel.shared
        var d = m.decks[deck]
        d.hotcues[0] = ph - 1; d.hotcues[3] = ph + 0.7; d.cuePoint = ph + 1.4; d.memoryCues = [ph + 2]
        d.slipPosition = ph + 2.6
        var inp = WaveInput(kind: kind, deck: deck, d: d, ph: ph, zoom: zoom, beatOffset: m.frame?.deck(deck).beatOffset ?? 0, loop: (ph - 0.5, ph + 1.5),
                            gen: m.waveGen[deck], wave: m.waveforms[deck], hover: false, hoverX: nil, scale: 2)
        inp.vocals = [VRBand(start: ph - 3, end: ph - 1.2, rgb: SIMD3(0.4, 0.9, 0.7), alpha: 0.8, guess: false),
                      VRBand(start: ph + 1, end: ph + 3, rgb: SIMD3(0.4, 0.9, 0.7), alpha: 0.6, guess: true)]
        inp.offscreen = true
        return inp
    }
    static func waves(_ n: Int) async throws {
        let m = PerformModel.shared
        try await PerformLayoutTests.load(n)
        for _ in 0..<150 where (0..<n).contains(where: { m.waveforms[$0] == nil }) { m.renderSinks(); try await Task.sleep(for: .milliseconds(20)) }
        try #require((0..<n).allSatisfy { m.waveforms[$0] != nil })
    }

    /// Two tracks of different tempo, synced: the beats meet across the whole width of the lanes, not only at the playhead.
    @Test(arguments: [8.0, 32.0]) func syncedDecksMeetAllAlongTheirLanes(zoom: Double) async throws {
        try await SharedStateGate.run { @MainActor () async throws -> Void in
            UIQAEnv.setUp()
            let m = PerformModel.shared, was = PerformWaveZoom.seconds
            for d in 0..<2 where m.decks[d].synced { m.sync(d) }
            for d in 0..<2 where m.decks[d].playing { m.togglePlay(d) }
            try await m.loadFileForTesting(TestAudio.wav(), deck: 0, id: "slow")
            try await m.loadFileForTesting(TestAudio.wav(bpm: 126), deck: 1, id: "fast", bpm: 126)
            @MainActor func run(_ s: Double) async throws { for _ in 0..<Int(s * 50) { m.renderSinks(); try await Task.sleep(for: .milliseconds(20)) } }
            defer {
                PerformWaveZoom.seconds = was
                for d in 0..<2 { if m.decks[d].synced { m.sync(d) }; if m.decks[d].playing { m.togglePlay(d) }; m.eject(d) }
            }
            m.setPitch(0, 0); m.setPitch(1, 0)
            m.togglePlay(0); try await run(0.3)
            m.togglePlay(1); m.sync(1); try await run(3)
            let ready = m.decks[1].synced && m.syncLeader(of: 1) == 0 && m.decks[0].playing && m.decks[1].playing
            try #require(ready)
            PerformWaveZoom.seconds = zoom
            // Where each beat is on a lane 1000 wide.
            @MainActor func beats(_ d: Int) -> [Double] {
                let inp = PerformWaveView(kind: .zoom, deck: d).input(m), len = 60 / (inp.d.bpm ?? 1)
                let first: Double = ((inp.ph - inp.beatOffset) / len).rounded(.down)
                var out: [Double] = []
                for i in -60...60 {
                    let t: Double = inp.beatOffset + (first + Double(i)) * len
                    let x: Double = 500 + (t - inp.ph) / inp.zoom * 1000
                    if x > 0, x < 1000 { out.append(x) }
                }
                return out
            }
            let a = beats(0), b = beats(1)
            #expect(Double(a.count) > zoom * 1.7, "\(a.count) beats in \(zoom) s")
            for x in a where x > 30 && x < 970 {
                let off = b.map { abs($0 - x) }.min() ?? 1000
                #expect(off < 3, "the beat at \(Int(x)) is \(off) of 1000 beside deck B's")
            }
        }
    }

    @Test(arguments: [2, 4, 6]) func lanesTogetherLookLikeEachAlone(n: Int) async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            try await Self.waves(4)
            let r = try #require(PerformWaveRenderer.shared)
            let w = 1490, lh = 118, gap = 1
            var lanes: [WaveLane] = [], alone: [Data] = []
            for i in 0..<n {
                let inp = Self.rich(i % 4, kind: .zoom, ph: 9.137 + Double(i) * 3.31, zoom: i % 2 == 0 ? 8 : 5)
                lanes.append(WaveLane(input: inp, y: Float(i * (lh + gap)), height: Float(lh)))
                alone.append(try #require(PerformWaveView.pixels(r, [WaveLane(input: inp, y: 0, height: Float(lh))], width: w, height: lh)))
            }
            let H = n * (lh + gap) - gap
            let all = try #require(PerformWaveView.pixels(r, lanes, width: w, height: H))
            for i in 0..<n {
                let from = i * (lh + gap) * w * 4
                let part = all[from..<(from + lh * w * 4)]
                let diff = zip(part, alone[i]).reduce(0) { $0 + ($1.0 == $1.1 ? 0 : 1) }
                let most = zip(part, alone[i]).map { abs(Int($0) - Int($1)) }.max() ?? 0
                #expect(most <= 1 && diff < 100, "lane \(i) of \(n): \(diff) bytes differ, by up to \(most)")
                if i > 0 {
                    let g = all[(from - 4 * w)..<(from - 4 * w + 3)]
                    #expect(Array(g) == [0x0F, 0x06, 0x03], "the line between lanes is \(Array(g))")
                }
            }
        }
    }

    /// Hot cues at the closest, usual and widest zoom, and in the overview: every one in view shows its color on a dark edge.
    @Test func hotCuesStandOutAtEveryZoom() async throws {
        try await SharedStateGate.run { () async throws -> Void in
            UIQAEnv.setUp()
            try await Self.waves(2)
            let r = try #require(PerformWaveRenderer.shared), m = PerformModel.shared
            let w = 2660, zooms: [Double] = [8, 32, 128, 0], lh = 98
            var lanes: [WaveLane] = []
            for (k, z) in zooms.enumerated() {
                var d = m.decks[0]
                for i in 0..<8 { d.hotcues[i] = 4 + Double(i) * 6.5 }
                var inp = WaveInput(kind: z > 0 ? .zoom : .overview, deck: 0, d: d, ph: 30, zoom: max(z, 8), beatOffset: 0, loop: nil,
                                    gen: m.waveGen[0], wave: m.waveforms[0], hover: false, hoverX: nil, scale: 2)
                inp.offscreen = true
                lanes.append(WaveLane(input: inp, y: Float(k * (lh + 2)), height: Float(lh)))
            }
            let H = zooms.count * (lh + 2) - 2
            let px = [UInt8](try #require(PerformWaveView.pixels(r, lanes, width: w, height: H)))
            if let dir = ProcessInfo.processInfo.environment["SUMMIT_UIQA_SHOTS"],
               let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: w, pixelsHigh: H, bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
                                          colorSpaceName: .deviceRGB, bytesPerRow: w * 4, bitsPerPixel: 32), let to = rep.bitmapData {
                for i in 0..<(w * H) { let b = i * 4; to[b] = px[b + 2]; to[b + 1] = px[b + 1]; to[b + 2] = px[b]; to[b + 3] = 255 }
                try FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
                try rep.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: dir).appendingPathComponent("hot-cues.png"))
            }
            let dur = m.decks[0].duration
            for (k, z) in zooms.enumerated() {
                for i in 0..<8 {
                    let t: Double = 4 + Double(i) * 6.5, W = Double(w)
                    let x: Double = z > 0 ? W / 2 + (t - 30) / z * W : t / dur * W
                    guard x > 20, x < Double(w) - 60, abs(t - 30) > 0.5 else { continue }
                    let c = PerformColors.pads[i], row: Int = k * (lh + 2) + lh / 4, at: Int = (row * w + Int(x)) * 4   // on the line, above the flag
                    let red: Int = abs(Int(px[at + 2]) - Int(c >> 16 & 255)), green: Int = abs(Int(px[at + 1]) - Int(c >> 8 & 255)), blue: Int = abs(Int(px[at]) - Int(c & 255))
                    let off = red + green + blue
                    #expect(off < 40, "cue \(i + 1) at \(z) s: its line isn't its color (off by \(off))")
                }
            }
        }
    }

    @Test func aChangedLaneIsRedrawnAndAStillOneKept() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            try await Self.waves(2)
            let r = try #require(PerformWaveRenderer.shared)
            let w = 800, h = 201
            let td = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: PerformWaveRenderer.pixelFormat, width: w, height: h, mipmapped: false)
            td.usage = [.renderTarget]; td.storageMode = .shared
            let tex = try #require(r.device.makeTexture(descriptor: td)), st = try #require(WaveRenderState(r.device, lanes: 2, buffers: 3))
            func draw(_ l: [WaveLane]) throws -> [UInt8] {
                let cb = try #require(r.queue.makeCommandBuffer())
                PerformWaveView.encode(r, l, st, cb: cb, target: tex, size: CGSize(width: w, height: h))
                cb.commit(); cb.waitUntilCompleted()
                var b = [UInt8](repeating: 0, count: w * h * 4)
                tex.getBytes(&b, bytesPerRow: w * 4, from: MTLRegionMake2D(0, 0, w, h), mipmapLevel: 0)
                return b
            }
            let a = Self.rich(0, kind: .zoom, ph: 9)
            var frame: [[UInt8]] = []
            for k in 0..<5 {   // lane A paused (version 1), lane B playing
                let b = Self.rich(1, kind: .zoom, ph: 20 + Double(k) * 0.01)
                let kept = [WaveLane(input: a, y: 0, height: 100, version: 1), WaveLane(input: b, y: 101, height: 100)]
                let got = try draw(kept)
                let want = [UInt8](try #require(PerformWaveView.pixels(r, [WaveLane(input: a, y: 0, height: 100), WaveLane(input: b, y: 101, height: 100)], width: w, height: h)))
                #expect(got == want, "frame \(k) differs from a fresh drawing")
                frame.append(got)
            }
            #expect(frame[0] != frame[4], "the playing lane stood still")
        }
    }

    @Test func overviewLayersLookLikeOnePass() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            try await Self.waves(1)
            let r = try #require(PerformWaveRenderer.shared), srgb = CGColorSpace(name: CGColorSpace.sRGB)!
            let pt = CGSize(width: 560, height: 44), w = 1120, h = 88
            var inp = Self.rich(0, kind: .overview, ph: 41.3)
            inp.loop = (50, 58); inp.d.hotcues[0] = 12; inp.d.hotcues[3] = 70; inp.d.cuePoint = 4; inp.d.slipPosition = 63
            let per = Double(w) / inp.d.duration
            let want = [UInt8](try #require(PerformWaveView.pixels(r, [WaveLane(input: inp, y: 0, height: Float(h))], width: w, height: h)))
            let o = OverviewLayers(deck: 0)
            o.setColors(srgb)
            o.set(PerformWaveView.picture(r, inp, .unplayed, CGSize(width: w, height: h), srgb), PerformWaveView.picture(r, inp, .played, CGSize(width: w, height: h), srgb))
            o.move(playhead: 41.3 * per, slip: 63 * per, hover: nil, size: pt, scale: 2)
            var got = [UInt8](repeating: 0, count: w * h * 4)
            let info = CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue
            got.withUnsafeMutableBytes { b in
                let c = CGContext(data: b.baseAddress, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4, space: srgb, bitmapInfo: info)!
                let host = CALayer(); host.isGeometryFlipped = true; host.frame = CGRect(origin: .zero, size: pt)
                host.addSublayer(o.root)
                c.translateBy(x: 0, y: CGFloat(h)); c.scaleBy(x: 2, y: -2)   // render(in:) draws a flipped host upside down
                host.render(in: c)
            }
            FootprintTests.save(want, w: w, h: h, "overview-one-pass"); FootprintTests.save(got, w: w, h: h, "overview-layers")
            var far = 0, most = 0, cols = Set<Int>()
            for i in 0..<(w * h) {
                let d = (0..<3).map { abs(Int(got[i * 4 + $0]) - Int(want[i * 4 + $0])) }.max()!
                if d > 4 { far += 1; cols.insert(i % w); most = max(most, d) }
            }
            #expect(far == 0, "\(far) pixels differ by more than 4/255 (up to \(most)), in columns \(cols.sorted().prefix(12))")
        }
    }

    /// Four decks playing on the full Perform screen: what a frame costs in commits, encoders and bytes.
    @Test func aPlayingFrameIsOneCommit() async throws {
        try await PerformSetTests.onScreen { h, _, m in
            let zoom = PerformWaveZoom.seconds   // an earlier suite may have left 64 s (more beat lines)
            PerformWaveZoom.seconds = 8; defer { PerformWaveZoom.seconds = zoom }
            m.deckCount = 4
            try await PerformLayoutTests.load(4)
            h.pump(1.5)
            let lanes = try #require(PerformSetTests.find(h.window.contentView, PerformWaveLanesView.self).first)
            let views = PerformSetTests.find(h.window.contentView, PerformWaveView.self)
            #expect(lanes.layer is CAMetalLayer && !views.contains { $0.layer is CAMetalLayer }, "a lane or an overview still has a Metal layer of its own")
            #expect(views.count == 2 * PerformModel.maxDecks)
            for d in 0..<4 { m.togglePlay(d) }
            h.pump(1)
            let stills = views.map(\.stillsMade).reduce(0, +), inputs = lanes.inputsMade
            let sink = CountingSink(); m.addSink(sink)
            let stats = PerformWaveStats(); PerformWaveStats.active = stats
            h.pump(3)
            PerformWaveStats.active = nil; m.removeSink(sink)
            let f = stats.read().frames
            let bytes = f.map(\.bytes).reduce(0, +) / max(f.count, 1)
            let made = lanes.inputsMade - inputs
            print("[lanes] 4 decks playing, 3 s: \(sink.frames) frames, \(f.count) commits (each 1 drawable, 1 encoder, 1 present), lanes \(Set(f.map(\.lanes))), \(bytes) bytes uploaded a frame, \(made) lane inputs built, \(views.map(\.stillsMade).reduce(0, +) - stills) overview pictures")
            #expect(f.count > 60, "only \(f.count) frames drawn")
            #expect(f.count <= sink.frames + 1, "\(f.count) commits for \(sink.frames) frames")
            #expect(f.allSatisfy { $0.lanes == 4 })
            #expect(bytes < 24_000)
            #expect(made <= 4 * 5 * 3, "\(made) lane inputs in 3 s")
            #expect(views.map(\.stillsMade).reduce(0, +) == stills, "overviews were drawn again while playing")
            m.deckCount = 2; h.pump(0.3)
        }
    }

    // MARK: state between suites

    /// The release gate's flaky failure: a suite left four decks loaded, `reset` ejected them, but `decks` went on showing
    /// them as loaded, so the next suite loaded nothing and pressed Play on empty decks ("playing → 0").
    @Test func resetReallyEmptiesTheDecks() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            let m = PerformModel.shared
            m.deckCount = 4
            try await PerformLayoutTests.load(4)
            for d in 0..<4 { m.send(.play(deck: d)) }
            m.renderSinks()
            #expect((0..<4).allSatisfy { m.decks[$0].loaded })
            // What a suite that pumps leaves: the 4 Hz tick waits for a status reply the held main queue can't deliver.
            RunLoop.main.run(until: Date().addingTimeInterval(0.7))
            let t0 = Date()
            UIQAState.reset()
            #expect(Date().timeIntervalSince(t0) < 1.5, "reset waited out its time limit")
            let f = try #require(m.engine).snapshot()
            for d in 0..<4 { #expect(m.decks[d].loaded == (f.deck(d).status == .ready), "deck \(d) is shown \(m.decks[d].status), the engine says \(f.deck(d).status)") }
            #expect((0..<4).allSatisfy { !m.decks[$0].loaded })
            m.deckCount = 4
            try await PerformLayoutTests.load(4)
            for d in 0..<4 { m.send(.play(deck: d)) }
            for _ in 0..<30 { m.renderSinks(); try await Task.sleep(for: .milliseconds(10)) }
            #expect((0..<4).filter { m.decks[$0].playing }.count == 4)
            for d in 0..<4 { m.togglePlay(d) }
            m.deckCount = 2
        }
    }

    // MARK: controller LOAD while another screen is up

    struct Library: LocalRoutes {
        let wav: String
        func respond(_ method: String, _ path: String, query: [String: String], body: Data?) async throws -> Data? {
            guard path.contains("/perform/track/"), let id = path.split(separator: "/").last else { throw SummitError.http(status: 404, detail: nil) }
            return Data(#"{"id":"\#(id)","path":"\#(wav)","exists":true,"bpm":120,"key":"8A","cue_point":0,"hotcues":[null,null,null,null,null,null,null,null]}"#.utf8)
        }
    }

    @Test func controllerLoadWorksFromAnotherScreen() async throws {
        try await PerformSetTests.onScreen { h, app, m in
            app.api.install(local: Library(wav: TestAudio.wav()))
            defer { app.api.install(local: nil) }
            m.eject(0); m.eject(1); h.pump(0.3)
            let e = try #require(m.engine)
            let old = try ControllerAPI.call(e, "map.get", as: ControllerMapDoc.self)
            var map = old
            for (d, note) in ["70", "71"].enumerated() {
                map.inputs.append(try JSONDecoder().decode(ControllerBinding.self, from: Data(#"{"midi":"9E \#(note)","action":"app.load","deck":\#(d)}"#.utf8)))
            }
            _ = try ControllerAPI.call(e, "map.set", key: "map", value: map, as: Bool.self)
            defer { _ = try? ControllerAPI.call(e, "map.set", key: "map", value: old, as: Bool.self) }
            let pane = try #require(PerformBrowserPaneView.current)
            pane.state.source = .all; h.pump(0.3)
            pane.state.selection = ["t5"]
            func press(_ note: UInt8) { e.midiIn([0x9E, note, 0x7F]); e.midiIn([0x9E, note, 0x00]) }
            @MainActor func wait(_ s: Double = 3, _ ok: @MainActor () -> Bool) async { let end = Date().addingTimeInterval(s); while !ok(), Date() < end { h.pump(0.02); await Task.yield(); try? await Task.sleep(for: .milliseconds(5)) } }

            app.router.go(.library); h.pump(0.6)
            #expect(!m.screenShown)
            app.toasts.dismiss()
            press(0x70)
            await wait { m.decks[0].loaded && app.toasts.current != nil }
            #expect(m.trackIDs[0] == "t5" && m.decks[0].loaded, "deck A holds \(m.trackIDs[0] ?? "nothing")")
            let title = try #require(app.library.track(id: "t5")?.title)
            let msg = app.toasts.current?.message ?? "nothing"
            #expect(msg.contains(title) && msg.contains("deck A"), "the Library screen says: \(msg)")
            #expect(app.router.route.screen == .library, "LOAD changed the screen")

            // A playing deck stays as it is, and the refusal is said here too.
            m.send(.play(deck: 0))
            await wait { m.decks[0].playing }
            #expect(m.decks[0].playing)
            pane.state.selection = ["t6"]
            app.toasts.dismiss()
            press(0x70)
            await wait { app.toasts.current != nil }
            #expect(m.trackIDs[0] == "t5" && m.decks[0].playing, "LOAD replaced a playing deck")
            #expect(app.toasts.current?.message.contains("is playing") == true, "it says: \(app.toasts.current?.message ?? "nothing")")
            press(0x71)
            await wait { m.decks[1].loaded }
            #expect(m.trackIDs[1] == "t6" && m.decks[1].loaded)
        }
    }
}
}
