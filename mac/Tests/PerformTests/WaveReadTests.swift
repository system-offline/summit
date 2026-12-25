import Foundation
import PerformEngine
import Testing
@testable import Summit

/// [waveread] Waveforms that read at a glance: a colour per band, a zoom out to 256 s, a beat grid in three weights
/// that thins out by spacing, hot-cue flags at the top of the scrolling lanes, and decks that aren't heard dimmed.
@Suite(.serialized) struct WaveReadTests {
    // MARK: zoom

    @Test func zoomReachesTwoHundredFiftySixSecondsAndOldZoomsLoad() {
        #expect(PerformWaveZoom.range == 2.0...256.0)
        for old in [2.0, 8, 64, 128] { #expect(PerformWaveZoom.loaded(old) == old, "a zoom saved before (\(old) s) loads as it is") }
        #expect(PerformWaveZoom.loaded(256) == 256)
        #expect(PerformWaveZoom.loaded(300) == 8)
        #expect(PerformWaveZoom.loaded(0) == 8)
        #expect(PerformWaveZoom.loaded(nil) == 8)
    }

    /// At 256 s every column's max is still exact and at most two reads of the zoom levels made at load, on the widest
    /// lane (3024 px) and a narrow one: no more levels are needed.
    @Test func widestZoomStillReadsTwoBinsAColumn() {
        let bps = 150.0, count = 90_000   // a 10-minute track
        let b = WaveRenderPathTests.bins(count)
        let t = b.withUnsafeBufferPointer { PerformWaveRenderer.maxTable($0) }
        for width in [1200.0, 2000, 3024] {
            let perCol = Int((256 / width * bps).rounded(.up))
            #expect(perCol < 2 << PerformWaveRenderer.maxLevel, "\(perCol) bins a column at \(width) px: more than two reads")
            for col in [0, 17, 400, count / perCol - 1] {
                let b0 = col * perCol, b1 = min(count, b0 + perCol)
                for band in 0..<3 {
                    var want: UInt8 = 0
                    for i in b0..<b1 { want = max(want, b[i * 3 + band]) }
                    #expect(PerformWaveRenderer.columnMax(t, count: count, band: band, b0: b0, b1: b1) == want)
                }
            }
        }
    }

    // MARK: grid

    @Test func gridThinsOutBySpacingWithoutPopping() {
        // 8 s across 1400 pt at 125 BPM: a beat every 84 pt. Everything.
        #expect(WaveGrid.levels(beatPt: 84) == .init(beat: 1, bar: 1, phrase: 1, step: 1))
        // 64 s: beats 10.5 pt apart are on their way out, bars (42 pt) full.
        let mid = WaveGrid.levels(beatPt: 10.5)
        #expect(mid.beat > 0.5 && mid.beat < 1 && mid.bar == 1 && mid.step == 1)
        // 128 s: no beats, bars (21 pt) full.
        #expect(WaveGrid.levels(beatPt: 5) == .init(beat: 0, bar: 1, phrase: 1, step: 4))
        // 256 s: bars 10.5 pt apart are all but gone (under 2 % opacity on screen), phrase lines (42 pt) stand.
        let far = WaveGrid.levels(beatPt: 2.625)
        #expect(far.beat == 0 && far.bar < 0.06 && far.phrase > 0.3 && far.phrase < 0.5)
        // Closer still (a narrow lane, a fast track): bars gone, every fourth a plain line, every sixteenth bold.
        #expect(WaveGrid.levels(beatPt: 1.8) == .init(beat: 0, bar: 0, phrase: 0, step: 16))
        // No pop: a tenth of a point never changes a weight by more than 2 %.
        var last = WaveGrid.levels(beatPt: 1)
        for k in 10...400 {
            let now = WaveGrid.levels(beatPt: Double(k) / 10)
            #expect(abs(now.beat - last.beat) <= 0.02 && abs(now.bar - last.bar) <= 0.045 && abs(now.phrase - last.phrase) <= 0.06, "at \(Double(k) / 10) pt")
            #expect(now.beat >= last.beat && now.bar >= last.bar)
            // a kind of line is left out only once it is invisible
            if now.step > 1 { #expect(now.beat == 0) }
            if now.step > 4 { #expect(now.bar == 0) }
            last = now
        }
    }

    @Test func barsAndPhrasesCountFromTheFirstDownbeat() {
        #expect((0..<17).map(WaveGrid.weight) == [3, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 2])
        #expect(WaveGrid.weight(beat: 64) == 3 && WaveGrid.weight(beat: 48) == 2)
        #expect(WaveGrid.weight(beat: -4) == 1 && WaveGrid.weight(beat: -16) == 2 && WaveGrid.weight(beat: -64) == 3 && WaveGrid.weight(beat: -3) == 0)
        #expect(WaveGrid.barNumber(beat: 0) == 1)
        #expect(WaveGrid.barNumber(beat: 16) == 5)
        #expect(WaveGrid.barNumber(beat: 1584) == 397)
        #expect(WaveGrid.barNumber(beat: 4) == nil)
        #expect(WaveGrid.barNumber(beat: -16) == nil)
        #expect([1, 9, 10, 99, 100, 397, 1000].map(WaveGrid.digitCount) == [1, 1, 2, 2, 3, 3, 4])
        // every digit has its own cell of the atlas
        let cells = Set((0...9).map { Int(PerformWaveRenderer.digitUV($0).x * Float(PerformWaveRenderer.atlasCells)) })
        #expect(cells.count == 10 && !cells.contains(8))   // 8 is the cue point's "C"
    }

    // MARK: dimming

    @Test func onlyDecksThatArentHeardAreDimmed() {
        #expect(PerformWaveLook.isLive(playing: true, volume: 0.8))
        #expect(!PerformWaveLook.isLive(playing: true, volume: 0))       // fader down
        #expect(!PerformWaveLook.isLive(playing: true, volume: 0.01))
        #expect(!PerformWaveLook.isLive(playing: false, volume: 1))      // paused
        // A plays, B doesn't.
        #expect(PerformWaveLook.brightness(dimIdle: true, live: 0b01, deck: 0) == 1)
        #expect(PerformWaveLook.brightness(dimIdle: true, live: 0b01, deck: 1) == 0.5)
        // Nothing is heard yet: nothing is dimmed. Setting off: never.
        #expect(PerformWaveLook.brightness(dimIdle: true, live: 0, deck: 1) == 1)
        #expect(PerformWaveLook.brightness(dimIdle: false, live: 0b01, deck: 1) == 1)
        // The fade: 150 ms from full to dimmed at 120 Hz, in even steps, and it ends exactly there.
        var v: Float = 1, frames = 0, biggest: Float = 0
        while v != 0.5, frames < 100 {
            let n = PerformWaveLook.step(v, to: 0.5, dt: 1.0 / 120)
            biggest = max(biggest, v - n); v = n; frames += 1
        }
        #expect(frames == 18, "\(frames) frames")
        #expect(biggest < 0.03)
        #expect(PerformWaveLook.step(0.5, to: 1, dt: 1.0 / 120) > 0.5)
        #expect(PerformWaveLook.step(.nan, to: 0.5, dt: 0) == 0.5)   // the first frame of a lane: no fade
    }

    // MARK: pixels

    static func deck(_ cues: [Int: Double] = [:]) -> PerformDeckUI {
        var d = PerformDeckUI()
        d.status = .ready; d.duration = 120; d.cuePoint = 2
        for (i, t) in cues { d.hotcues[i] = t }
        return d
    }
    /// One zoomed lane 1200 x 100 px, 8 s across, the playhead at 30 s. BGRA.
    static func lane(_ d: PerformDeckUI, band: Int? = nil, gen: UInt64 = 0, kind: PerformWaveView.Kind = .zoom, _ change: (inout WaveInput) -> Void = { _ in }) throws -> [UInt8] {
        let r = try #require(PerformWaveRenderer.shared)
        var wave: Waveform?
        if let band {
            var bytes = Data(count: 150 * 120 * 3)
            for i in 0..<(150 * 120) { bytes[i * 3 + band] = 255 }
            wave = Waveform(binsPerSecond: 150, bytes: bytes)
        }
        var inp = WaveInput(kind: kind, deck: 5, d: d, ph: 30, zoom: 8, beatOffset: 0, loop: nil, gen: 0xEAD0000 + gen, wave: wave, hover: false, hoverX: nil, scale: 2)
        inp.offscreen = true
        change(&inp)
        return [UInt8](try #require(PerformWaveView.pixels(r, [WaveLane(input: inp, y: 0, height: 100)], width: 1200, height: 100)))
    }
    static func rgb(_ px: [UInt8], _ x: Int, _ y: Int) -> SIMD3<Float> {
        let at = (y * 1200 + x) * 4
        return SIMD3(Float(px[at + 2]), Float(px[at + 1]), Float(px[at])) / 255
    }
    static func near(_ a: SIMD3<Float>, _ b: SIMD3<Float>, _ tol: Float = 0.03) -> Bool { abs(a.x - b.x) <= tol && abs(a.y - b.y) <= tol && abs(a.z - b.z) <= tol }

    /// Bass, mids and highs each in their own colour (ahead of the playhead; behind it the same, dimmed), and the
    /// setting brings the three blues back.
    @Test func eachBandHasItsOwnColour() throws {
        let want = PerformWaveRenderer.bandRGB
        #expect(want[0].z > 0.9 && want[0].x < 0.2)                       // bass: blue
        #expect(want[1].x > 0.9 && want[1].z < 0.2 && want[1].y > 0.4)    // mids: amber
        #expect(want[2] == SIMD3(1, 1, 1))                                // highs: white
        for band in 0..<3 {
            let px = try Self.lane(Self.deck(), band: band, gen: UInt64(band))
            let ahead = Self.rgb(px, 900, 40), behind = Self.rgb(px, 300, 40)
            #expect(Self.near(ahead, want[band]), "band \(band) is \(ahead)")
            #expect(Self.near(behind, want[band] * (band == 2 ? 0.33 : 0.55)), "band \(band), played, is \(behind)")
        }
        let blue = try Self.lane(Self.deck(), band: 1, gen: 1) { $0.colours = .blue }
        #expect(Self.near(Self.rgb(blue, 900, 40), SIMD3(0.486, 0.784, 1.0)))
    }

    /// [waveblend] Blended: one shape, its colour mixed from the bands. Bass alone, mids alone and highs alone land on
    /// their own hues (red-orange, green, blue); bass with mids is between the two; a saved choice loads; the default.
    @Test func blendedColoursFollowWhatSounds() throws {
        let hue = PerformWaveRenderer.blendRGB
        #expect(hue[0].x == 1 && hue[0].y < 0.4 && hue[0].z < 0.4)   // bass: red-orange
        #expect(hue[1].y > 0.8 && hue[1].x < 0.4 && hue[1].z < 0.4)  // mids: green
        #expect(hue[2].z == 1 && hue[2].x < 0.3 && hue[2].y < 0.5)   // highs: blue
        for band in 0..<3 {
            let px = try Self.lane(Self.deck(), band: band, gen: 10 + UInt64(band)) { $0.colours = .blended }
            let want = Self.hue(hue[band])
            for y in [50, 40, 30] {   // the centre too: no other band's layer lies on it
                let c = Self.rgb(px, 900, y)
                #expect(abs(Self.hue(c) - want) < 8, "band \(band) at y \(y) is \(c), hue \(Self.hue(c)), not \(want)")
                #expect(c.max() > 0.88 && c.max() < 0.96 && c.min() < 0.12, "deep and bright, not pastel: \(c)")
            }
            #expect(Self.near(Self.rgb(px, 300, 40), Self.rgb(px, 900, 40) * 0.55), "played: dimmed")
        }
        #expect(abs(Self.hue(hue[0]) - 5) < 6 && abs(Self.hue(hue[1]) - 139) < 6 && abs(Self.hue(hue[2]) - 213) < 6)
        // Bass and mids together: between red-orange and green, neither of them, and no blue.
        let r = try #require(PerformWaveRenderer.shared)
        var bytes = Data(count: 150 * 120 * 3)
        for i in 0..<(150 * 120) { bytes[i * 3] = 255; bytes[i * 3 + 1] = 255 }
        var inp = WaveInput(kind: .zoom, deck: 5, d: Self.deck(), ph: 30, zoom: 8, beatOffset: 0, loop: nil, gen: 0xEAD0020,
                            wave: Waveform(binsPerSecond: 150, bytes: bytes), hover: false, hoverX: nil, scale: 2)
        inp.offscreen = true; inp.colours = .blended
        let px = [UInt8](try #require(PerformWaveView.pixels(r, [WaveLane(input: inp, y: 0, height: 100)], width: 1200, height: 100)))
        let mix = Self.rgb(px, 900, 40)
        #expect(Self.hue(mix) > 20 && Self.hue(mix) < 110 && mix.z < 0.2, "bass + mids is \(mix), hue \(Self.hue(mix))")
        // The choice: Blended unless something else was chosen (the earlier Blue switch counts).
        #expect(PerformWaveLook.loadedColours(saved: nil, oldBlue: nil) == .blended)
        #expect(PerformWaveLook.loadedColours(saved: nil, oldBlue: true) == .blue)
        #expect(PerformWaveLook.loadedColours(saved: 0, oldBlue: true) == .bands)
        #expect(PerformWaveLook.loadedColours(saved: 2, oldBlue: nil) == .blended)
        #expect(PerformWaveLook.loadedColours(saved: 7, oldBlue: false) == .blended)
    }

    /// Hue in degrees.
    static func hue(_ c: SIMD3<Float>) -> Float {
        let mx = c.max(), d = mx - c.min()
        guard d > 0 else { return 0 }
        let h = mx == c.x ? (c.y - c.z) / d : mx == c.y ? 2 + (c.z - c.x) / d : 4 + (c.x - c.y) / d
        return (h * 60 + 360).truncatingRemainder(dividingBy: 360)
    }

    /// [wavehalf] An overview is the top half of the waveform standing on its bottom edge (in every colour mode); a
    /// scrolling lane stays mirrored about its middle.
    @Test func overviewsStandOnTheBottomEdge() throws {
        let r = try #require(PerformWaveRenderer.shared)
        var bytes = Data(count: 150 * 120 * 3)
        for i in 0..<(150 * 120) { bytes[i * 3] = 128 }   // half-level bass: a column about half the lane's height
        for (k, colours) in PerformWaveLook.Colours.allCases.enumerated() {
            func lit(_ kind: PerformWaveView.Kind, _ y: Int) throws -> Bool {
                var inp = WaveInput(kind: kind, deck: 5, d: Self.deck(), ph: 30, zoom: 8, beatOffset: 0, loop: nil, gen: 0xEAD0030 + UInt64(k),
                                    wave: Waveform(binsPerSecond: 150, bytes: bytes), hover: false, hoverX: nil, scale: 2)
                inp.offscreen = true; inp.colours = colours
                let px = [UInt8](try #require(PerformWaveView.pixels(r, [WaveLane(input: inp, y: 0, height: 100)], width: 1200, height: 100)))
                return Self.rgb(px, 905, y).max() > 0.3
            }
            // Overview: lit from the bottom edge up to about half way, dark above.
            #expect(try lit(.overview, 92) && lit(.overview, 75) && lit(.overview, 58), "\(colours)")
            #expect(try !lit(.overview, 40) && !lit(.overview, 15), "\(colours)")
            // Scrolling lane: about its middle, dark at both edges.
            #expect(try lit(.zoom, 50) && lit(.zoom, 35) && lit(.zoom, 65), "\(colours)")
            #expect(try !lit(.zoom, 92) && !lit(.zoom, 8), "\(colours)")
        }
    }

    /// A dimmed lane: the waveform at half brightness, a hot cue on it as bright as ever.
    @Test func aDimmedLaneKeepsItsCuesBright() throws {
        let d = Self.deck([2: 32])
        let px = try Self.lane(d, band: 0) { $0.bright = 0.5 }
        #expect(Self.near(Self.rgb(px, 700, 40), PerformWaveRenderer.bandRGB[0] * 0.5))
        let pad = PerformColors.pads[2]
        let c = SIMD3(Float(pad >> 16 & 255), Float(pad >> 8 & 255), Float(pad & 255)) / 255
        #expect(Self.near(Self.rgb(px, 900, 60), c), "the cue's line is \(Self.rgb(px, 900, 60))")
    }

    /// A hot cue on a scrolling lane: its flag hangs from the top edge, in the pad's colour inside a dark edge, drawn
    /// over a full-height white waveform; in the overview it stands on the bottom edge.
    @Test func hotCueFlagsHangFromTheTopOfAScrollingLane() throws {
        let f = WaveGrid.cueFlag(x: 900, laneHeight: 100, flagHeight: 34, line: 2.5, top: true)
        #expect(f.x == 897.5 && f.y == 0)
        #expect(WaveGrid.cueFlag(x: 900, laneHeight: 100, flagHeight: 24, line: 1.5, top: false).y == 76)
        let pad = PerformColors.pads[2]
        let c = SIMD3(Float(pad >> 16 & 255), Float(pad >> 8 & 255), Float(pad & 255)) / 255
        let px = try Self.lane(Self.deck([2: 32]), band: 2, gen: 2)   // cue 3 at 32 s: x = 900
        #expect(Self.near(Self.rgb(px, 901, 10), c), "the flag is \(Self.rgb(px, 901, 10))")
        #expect(Self.near(Self.rgb(px, 901, 30), c))
        #expect(Self.near(Self.rgb(px, 915, 36), SIMD3(0.008, 0.031, 0.078), 0.02), "under the flag: its dark edge, \(Self.rgb(px, 915, 36))")
        #expect(!Self.near(Self.rgb(px, 915, 90), c, 0.1), "no flag at the bottom of a scrolling lane")
        #expect(Self.near(Self.rgb(px, 900, 90), c), "the line runs the whole height")
    }
}
